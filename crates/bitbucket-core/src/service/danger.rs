//! Danger tools: approve, merge, decline. Each is planned first (a fixed PR
//! version and head commit shown to the human), then run only as `Confirmed`.

use serde_json::json;

use crate::{Code, Core, CoreError, Tier, model::*, repo::RepoRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DangerAction {
    Approve,
    Merge,
    Decline,
}

impl DangerAction {
    pub fn name(self) -> &'static str {
        match self {
            Self::Approve => "approve",
            Self::Merge => "merge",
            Self::Decline => "decline",
        }
    }
}

/// A danger operation fixed to one PR version and head commit.
#[derive(Debug, Clone)]
pub struct DangerPlan {
    pub action: DangerAction,
    pub repo: String,
    pub pr: u64,
    pub title: String,
    pub from_branch: String,
    pub to_branch: String,
    pub version: i64,
    pub head: String,
    pub message: Option<String>,
    pub strategy: Option<String>,
    /// Warnings shown with the prompt (e.g. builds still running).
    pub warnings: Vec<String>,
    r: RepoRef,
}

impl DangerPlan {
    pub fn prompt(&self) -> String {
        let mut s = format!(
            "{} pull request #{} in {}?\n\n\"{}\"\n{} → {}\nhead {}",
            match self.action {
                DangerAction::Approve => "Approve",
                DangerAction::Merge => "Merge",
                DangerAction::Decline => "Decline",
            },
            self.pr,
            self.repo,
            self.title,
            self.from_branch,
            self.to_branch,
            &self.head[..self.head.len().min(12)],
        );
        if let Some(st) = &self.strategy {
            s.push_str(&format!("\nstrategy {st}"));
        }
        for w in &self.warnings {
            s.push_str(&format!("\n⚠ {w}"));
        }
        s
    }
}

/// Proof that a human approved the plan. The MCP adapter builds it after an
/// accepted dialog, or after `confirm=true` when no dialog is possible; the
/// core runs nothing dangerous without one.
#[derive(Debug)]
pub struct Confirmed<T>(T);

impl Confirmed<DangerPlan> {
    /// The human accepted the elicitation dialog.
    pub fn by_dialog(plan: DangerPlan) -> Self {
        Self(plan)
    }
    /// The client cannot show a dialog and the agent passed confirm=true after
    /// the user approved the NEEDS_CONFIRMATION plan in chat.
    pub fn by_flag(plan: DangerPlan) -> Self {
        Self(plan)
    }
    pub fn plan(&self) -> &DangerPlan {
        &self.0
    }
}

/// NEEDS_CONFIRMATION carrying the plan.
pub fn needs_confirmation(plan: &DangerPlan, why: &str) -> CoreError {
    CoreError::new(
        Code::NeedsConfirmation,
        format!("{} of PR {} in {} needs confirmation ({why})", plan.action.name(), plan.pr, plan.repo),
    )
    .hint(format!(
        "show the plan to the user; only after they approve, call again with expected_head={} and confirm=true",
        plan.head
    ))
    .details(json!({
        "action": plan.action.name(),
        "repo": plan.repo,
        "pr": plan.pr,
        "title": plan.title,
        "from": plan.from_branch,
        "to": plan.to_branch,
        "head": plan.head,
        "warnings": plan.warnings,
    }))
}

fn stale(expected: &str, actual: &str, pr: u64) -> CoreError {
    CoreError::new(
        Code::Conflict,
        format!("PR {pr} moved: head is {actual}, expected {expected}"),
    )
    .hint(
        "new commits arrived since the review; review the new changes before approving or merging",
    )
}

impl Core {
    async fn plan(
        &self,
        action: DangerAction,
        repo: &str,
        pr: Option<u64>,
        expected_head: Option<&str>,
    ) -> Result<DangerPlan, CoreError> {
        let (r, id) = self.target_pr(Tier::Danger, repo, pr)?;
        let (p, rd, _) = self.readiness_snapshot(&r, id).await?;
        if p.state != "OPEN" {
            return Err(CoreError::new(
                Code::Conflict,
                format!("PR {id} is {}", p.state.to_lowercase()),
            ));
        }
        let head = p.from_ref.latest_commit.clone();
        if let Some(e) = expected_head.map(str::trim).filter(|e| !e.is_empty())
            && !head.starts_with(e)
        {
            return Err(stale(e, &head, id));
        }
        let mut warnings = vec![];
        match action {
            DangerAction::Approve => {
                let me = self.me().await?;
                if p.author.user.name.eq_ignore_ascii_case(&me.name) {
                    return Err(CoreError::denied(format!(
                        "PR {id} was authored by {}, the token's own user",
                        me.name
                    ))
                    .hint("an agent must not approve its own pull request; ask a human reviewer"));
                }
                if expected_head.is_none() {
                    return Err(CoreError::usage("expected_head is required to approve")
                        .hint(format!("pass the head commit you reviewed (from pr_get or pr_review_bundle), currently {head}")));
                }
                if rd.ci == "failed" {
                    warnings.push("a build failed on this commit".into());
                }
            }
            DangerAction::Merge => {
                if !rd.can_merge || rd.conflicted {
                    return Err(CoreError::new(
                        Code::Conflict,
                        format!("PR {id} cannot be merged now"),
                    )
                    .hint("pr_readiness lists the blockers")
                    .details(json!({"blockers": rd.blockers})));
                }
                if rd.ci == "in_progress" {
                    warnings.push("builds are still running".into());
                }
                if rd.ci == "failed" {
                    warnings.push("a build failed".into());
                }
                if expected_head.is_none() {
                    return Err(CoreError::usage("expected_head is required to merge").hint(
                        format!("pass the head commit from pr_readiness, currently {head}"),
                    ));
                }
            }
            DangerAction::Decline => {}
        }
        Ok(DangerPlan {
            action,
            repo: r.full(),
            pr: id,
            title: crate::text::sanitize(&p.title),
            from_branch: p.from_ref.display_id,
            to_branch: p.to_ref.display_id,
            version: p.version,
            head,
            message: None,
            strategy: None,
            warnings,
            r,
        })
    }

    pub async fn plan_approve(&self, input: &PrApproveIn) -> Result<DangerPlan, CoreError> {
        self.plan(
            DangerAction::Approve,
            &input.repo,
            input.pr,
            input.expected_head.as_deref(),
        )
        .await
    }

    pub async fn plan_merge(&self, input: &PrMergeIn) -> Result<DangerPlan, CoreError> {
        let mut p = self
            .plan(
                DangerAction::Merge,
                &input.repo,
                input.pr,
                input.expected_head.as_deref(),
            )
            .await?;
        if let Some(m) = input
            .message
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
        {
            self.check_outbound("merge message", m)?;
            p.message = Some(m.to_owned());
        }
        p.strategy = input
            .strategy
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        Ok(p)
    }

    pub async fn plan_decline(&self, input: &PrDeclineIn) -> Result<DangerPlan, CoreError> {
        self.plan(DangerAction::Decline, &input.repo, input.pr, None)
            .await
    }

    /// Runs a confirmed plan, after checking the PR did not move since it was shown.
    pub async fn execute(&self, c: Confirmed<DangerPlan>) -> Result<DangerOut, CoreError> {
        let plan = c.0;
        self.guard.check_tier(Tier::Danger)?;
        self.guard.check_repo(&plan.r.project, &plan.r.slug)?;
        let now = self.client.pr(&plan.r, plan.pr).await?;
        if now.from_ref.latest_commit != plan.head {
            return Err(stale(&plan.head, &now.from_ref.latest_commit, plan.pr));
        }
        let res = match plan.action {
            DangerAction::Approve => {
                let me = self.me().await?;
                self.client
                    .approve(&plan.r, plan.pr, &me.slug)
                    .await
                    .map(|_| DangerOut {
                        repo: plan.repo.clone(),
                        pr: plan.pr,
                        action: "approve".into(),
                        done: true,
                        state: now.state.clone(),
                        merge_commit: None,
                    })
            }
            DangerAction::Merge => {
                let mut body = json!({});
                if let Some(m) = &plan.message {
                    body["message"] = json!(m);
                }
                if let Some(s) = &plan.strategy {
                    body["strategyId"] = json!(s);
                }
                self.client
                    .merge(&plan.r, plan.pr, now.version, &body)
                    .await
                    .map(|p| DangerOut {
                        repo: plan.repo.clone(),
                        pr: plan.pr,
                        action: "merge".into(),
                        done: p.state == "MERGED",
                        state: p.state,
                        merge_commit: None,
                    })
            }
            DangerAction::Decline => self
                .client
                .decline(&plan.r, plan.pr, now.version)
                .await
                .map(|p| DangerOut {
                    repo: plan.repo.clone(),
                    pr: plan.pr,
                    action: "decline".into(),
                    done: p.state == "DECLINED",
                    state: p.state,
                    merge_commit: None,
                }),
        };
        self.audit(
            &format!("pr_{}", plan.action.name()),
            &plan.repo,
            Some(plan.pr),
            match &res {
                Ok(_) => "done",
                Err(_) => "failed",
            },
            json!({"head": plan.head, "error": res.as_ref().err().map(|e| e.message.clone())}),
        );
        res
    }
}
