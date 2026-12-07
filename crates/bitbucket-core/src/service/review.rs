//! Composite reads: CI status, merge readiness and the one-call review bundle.

use serde_json::json;

use super::{pr_out, threads};
use crate::{
    Core, CoreError, Tier,
    client::{ApiBuild, ApiMergeCheck, ApiPr},
    model::*,
    repo::RepoRef,
    text::sanitize,
};

fn overall(builds: &[BuildStatus]) -> &'static str {
    if builds.is_empty() {
        "none"
    } else if builds.iter().any(|b| b.state == "FAILED") {
        "failed"
    } else if builds.iter().any(|b| b.state == "INPROGRESS") {
        "in_progress"
    } else {
        "success"
    }
}

/// Newest status per build key (Bitbucket keeps one per key, but be safe).
fn build_out(mut raw: Vec<ApiBuild>) -> Vec<BuildStatus> {
    raw.sort_by_key(|b| std::cmp::Reverse(b.date_added));
    let mut seen = std::collections::HashSet::new();
    raw.into_iter()
        .filter(|b| seen.insert(b.key.clone()))
        .map(|b| BuildStatus {
            key: b.key,
            name: sanitize(&b.name),
            state: b.state,
            url: b.url,
            description: sanitize(&b.description).chars().take(300).collect(),
            date_ms: b.date_added,
        })
        .collect()
}

/// Failed Jenkins builds point to `build_diagnose` of a Jenkins MCP server, if one is connected.
fn ci_next(builds: &[BuildStatus]) -> Vec<Next> {
    builds
        .iter()
        .filter(|b| b.state == "FAILED")
        .map(|b| {
            if b.url.contains("/job/") {
                Next {
                    server: Some("jenkins".into()),
                    tool: "build_diagnose".into(),
                    // Jenkins build-status links end in display/redirect (Blue Ocean); Jenkins tools want the build URL.
                    args: json!({"job": b.url.trim_end_matches("display/redirect").trim_end_matches("/").to_owned() + "/"}),
                    why: format!(
                        "build '{}' failed on Jenkins: get the failing stage and log",
                        b.name
                    ),
                }
            } else {
                Next {
                    server: None,
                    tool: "open_url".into(),
                    args: json!({"url": b.url}),
                    why: format!(
                        "build '{}' failed; its CI is not Jenkins, open the link",
                        b.name
                    ),
                }
            }
        })
        .collect()
}

impl Core {
    async fn ci_for(&self, r: &RepoRef, commit: &str) -> Result<CiStatusOut, CoreError> {
        let builds = build_out(self.client.builds(commit).await?);
        Ok(CiStatusOut {
            repo: r.full(),
            commit: commit.to_owned(),
            overall: overall(&builds).into(),
            next: ci_next(&builds),
            builds,
        })
    }

    pub async fn ci_status(&self, input: &CiStatusIn) -> Result<CiStatusOut, CoreError> {
        let (r, url_pr) = self.target(Tier::Read, &input.repo)?;
        let commit = match (&input.commit, input.pr.or(url_pr)) {
            (Some(c), _) if !c.trim().is_empty() => c.trim().to_owned(),
            (_, Some(id)) => self.client.pr(&r, id).await?.from_ref.latest_commit,
            _ => {
                return Err(CoreError::usage("pass pr or commit")
                    .hint("ci_status needs a pull request id (or PR URL) or a commit id"));
            }
        };
        self.ci_for(&r, &commit).await
    }

    pub(crate) fn readiness_of(
        r: &RepoRef,
        pr: &ApiPr,
        mc: &ApiMergeCheck,
        ci: &CiStatusOut,
    ) -> Readiness {
        let approvals: Vec<String> = pr
            .reviewers
            .iter()
            .filter(|x| x.status == "APPROVED" || x.approved)
            .map(|x| x.user.name.clone())
            .collect();
        let needs_work: Vec<String> = pr
            .reviewers
            .iter()
            .filter(|x| x.status == "NEEDS_WORK")
            .map(|x| x.user.name.clone())
            .collect();
        let vetoes: Vec<String> = mc
            .vetoes
            .iter()
            .map(|v| {
                let s = sanitize(&v.summary_message);
                let d = sanitize(&v.detailed_message);
                if d.is_empty() || d == s {
                    s
                } else {
                    format!("{s}: {d}")
                }
            })
            .collect();
        let mut blockers = vec![];
        if pr.state != "OPEN" {
            blockers.push(format!("the PR is {}", pr.state.to_lowercase()));
        }
        if pr.draft {
            blockers.push("the PR is a draft".into());
        }
        if mc.conflicted {
            blockers.push("merge conflicts with the target branch".into());
        }
        if !needs_work.is_empty() {
            blockers.push(format!("marked needs work by {}", needs_work.join(", ")));
        }
        if pr.properties.open_task_count > 0 {
            blockers.push(format!("{} open task(s)", pr.properties.open_task_count));
        }
        match ci.overall.as_str() {
            "failed" => blockers.push("a build failed".into()),
            "in_progress" => blockers.push("builds are still running".into()),
            _ => {}
        }
        blockers.extend(vetoes.iter().cloned());
        blockers.dedup();
        let ready = pr.state == "OPEN"
            && mc.can_merge
            && !mc.conflicted
            && ci.overall != "failed"
            && ci.overall != "in_progress";
        let pr_args = json!({"repo": r.full(), "pr": pr.id});
        let mut next = ci.next.clone();
        if ci.overall == "in_progress" {
            next.push(Next {
                server: None,
                tool: "pr_watch".into(),
                args: pr_args.clone(),
                why: "wait on the server until the builds finish".into(),
            });
        }
        if pr.properties.open_task_count > 0 || mc.conflicted || !needs_work.is_empty() {
            next.push(Next {
                server: None,
                tool: "pr_comments".into(),
                args: pr_args.clone(),
                why: "read the open tasks and review threads to fix".into(),
            });
        }
        if ready {
            next.push(Next {
                server: None,
                tool: "pr_merge".into(),
                args: json!({"repo": r.full(), "pr": pr.id, "expected_head": pr.from_ref.latest_commit}),
                why: "ready to merge (danger tier, asks the human)".into(),
            });
        }
        Readiness {
            repo: r.full(),
            pr: pr.id,
            version: pr.version,
            from_commit: pr.from_ref.latest_commit.clone(),
            state: pr.state.clone(),
            ready,
            can_merge: mc.can_merge,
            conflicted: mc.conflicted,
            vetoes,
            approvals,
            needs_work,
            open_tasks: pr.properties.open_task_count,
            ci: ci.overall.clone(),
            blockers,
            next,
        }
    }

    /// PR, merge check and builds, fetched in parallel.
    pub(crate) async fn readiness_snapshot(
        &self,
        r: &RepoRef,
        id: u64,
    ) -> Result<(ApiPr, Readiness, CiStatusOut), CoreError> {
        let pr = self.client.pr(r, id).await?;
        let open = pr.state == "OPEN";
        let (mc, ci) = tokio::try_join!(
            async {
                if open {
                    self.client.merge_check(r, id).await
                } else {
                    Ok(ApiMergeCheck::default())
                }
            },
            self.ci_for(r, &pr.from_ref.latest_commit)
        )?;
        let rd = Self::readiness_of(r, &pr, &mc, &ci);
        Ok((pr, rd, ci))
    }

    pub async fn pr_readiness(&self, input: &PrIn) -> Result<Readiness, CoreError> {
        let (r, id) = self.target_pr(Tier::Read, &input.repo, input.pr)?;
        Ok(self.readiness_snapshot(&r, id).await?.1)
    }

    /// Everything a reviewer needs in one call, within the output budget:
    /// PR, changed files, diffs, open threads, CI and readiness.
    pub async fn pr_review_bundle(&self, input: &PrIn) -> Result<ReviewBundle, CoreError> {
        let (r, id) = self.target_pr(Tier::Read, &input.repo, input.pr)?;
        let budget = self.cfg.max_output - 2000;
        let ((pr_raw, readiness, ci), (files, _), acts) = tokio::try_join!(
            self.readiness_snapshot(&r, id),
            self.changed_files(&r, id),
            self.client.activities(&r, id),
        )?;
        let mut pr = pr_out(&r, pr_raw);
        pr.description = crate::text::cut(&pr.description, 4000).0;
        let mut open_threads: Vec<Comment> = threads(acts)
            .into_iter()
            .filter(|c| c.state == "OPEN")
            .collect();
        self.fit_comments(&mut open_threads, budget / 5);

        let files_total = files.len();
        let mut listed: Vec<ChangedFile> = files.iter().filter(|f| !f.excluded).cloned().collect();
        listed.extend(files.iter().filter(|f| f.excluded).cloned());
        listed.truncate(150);
        let fixed = serde_json::to_string(&(&pr, &listed, &open_threads, &ci, &readiness))
            .map_or(0, |s| s.chars().count());
        let diff_budget = budget.saturating_sub(fixed + 4000);
        let (diff, mut diff_omitted) = self.diffs_within(&r, id, &files, 3, diff_budget).await?;
        let diff_omitted_total = diff_omitted.len();

        let mut next = readiness.next.clone();
        if let Some(first) = diff_omitted.first() {
            next.push(Next {
                server: None,
                tool: "pr_diff".into(),
                args: json!({"repo": r.full(), "pr": id, "path": first}),
                why: format!(
                    "{} file(s) did not fit; read them one by one",
                    diff_omitted_total
                ),
            });
        }
        Ok(ReviewBundle {
            pr,
            files: listed,
            files_total,
            diff,
            diff_omitted: {
                diff_omitted.truncate(super::diff::MAX_LISTED);
                diff_omitted
            },
            diff_omitted_total,
            open_threads,
            ci,
            readiness,
            budget_chars: self.cfg.max_output,
            note: format!(
                "diff lines read `OLD NEW M text`; inline comments use NEW for +/space lines and OLD for - lines; {UNTRUSTED_NOTE}"
            ),
            next,
        })
    }
}
