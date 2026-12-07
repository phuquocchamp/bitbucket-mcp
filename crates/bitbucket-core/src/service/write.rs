//! Write tools: comment (anchor-checked, de-duplicated, secret-scanned) and create PR (idempotent).

use serde_json::{Value, json};

use super::{own_comments, threads};
use crate::{Core, CoreError, Tier, client::ApiPr, model::*, repo::RepoRef, text::find_secrets};

const MAX_TEXT: usize = 32_000;

impl Core {
    /// Refuses text that carries a credential: an agent must not leak secrets into a PR.
    pub(crate) fn check_outbound(&self, what: &str, text: &str) -> Result<(), CoreError> {
        let found = find_secrets(text, self.own_secret());
        if found.is_empty() {
            return Ok(());
        }
        Err(CoreError::denied(format!(
            "the {what} looks like it contains a secret ({})",
            found.join(", ")
        ))
        .hint("remove the credential from the text; never post secrets to Bitbucket"))
    }

    pub async fn pr_comment(&self, input: &PrCommentIn) -> Result<CommentOut, CoreError> {
        let (r, id) = self.target_pr(Tier::Write, &input.repo, input.pr)?;
        let text = input.text.trim();
        if text.is_empty() {
            return Err(CoreError::usage("text is empty"));
        }
        if text.chars().count() > MAX_TEXT {
            return Err(CoreError::usage(format!(
                "text is longer than {MAX_TEXT} chars"
            )));
        }
        self.check_outbound("comment", text)?;

        let mut body = json!({ "text": text });
        if input.task {
            body["severity"] = json!("BLOCKER");
        }
        match (&input.path, input.line, input.reply_to) {
            (_, _, Some(parent)) => {
                if input.path.is_some() || input.line.is_some() {
                    return Err(CoreError::usage(
                        "reply_to cannot be combined with path/line",
                    ));
                }
                body["parent"] = json!({ "id": parent });
            }
            (Some(path), line, None) => {
                let path = path.trim_matches('/');
                let mut anchor = json!({ "path": path, "diffType": "EFFECTIVE" });
                if let Some(line) = line {
                    let lt = match input
                        .line_type
                        .as_deref()
                        .map(str::to_ascii_lowercase)
                        .as_deref()
                    {
                        None | Some("added") => "ADDED",
                        Some("context") => "CONTEXT",
                        Some("removed") => "REMOVED",
                        Some(o) => {
                            return Err(CoreError::usage(format!("unknown line_type '{o}'"))
                                .hint("use added, context or removed"));
                        }
                    };
                    if !self.anchor_exists(&r, id, path, line, lt).await? {
                        return Err(CoreError::usage(format!(
                            "line {line} ({}) is not in the diff of '{path}'",
                            lt.to_lowercase()
                        ))
                        .hint("take the number from pr_diff: NEW for + and context lines, OLD for - lines; or omit line for a file comment"));
                    }
                    anchor["line"] = json!(line);
                    anchor["lineType"] = json!(lt);
                    anchor["fileType"] = json!(if lt == "REMOVED" { "FROM" } else { "TO" });
                }
                body["anchor"] = anchor;
            }
            (None, Some(_), None) => {
                return Err(CoreError::usage("line needs path"));
            }
            (None, None, None) => {}
        }
        let plan = Plan {
            method: "POST".into(),
            path: format!("{}/pull-requests/{id}/comments", r.api()),
            body: body.clone(),
        };
        let mut out = CommentOut {
            repo: r.full(),
            pr: id,
            dry_run: input.dry_run,
            plan,
            id: None,
            created: false,
        };
        if input.dry_run {
            return Ok(out);
        }

        // Idempotent: an identical comment of ours (e.g. a retried call) is returned, not duplicated.
        let me = self.me().await?;
        let mut mine = vec![];
        own_comments(
            &threads(self.client.activities(&r, id).await?),
            &me.name,
            &mut mine,
        );
        if let Some((cid, _)) = mine
            .iter()
            .find(|(_, t)| t.trim() == crate::text::sanitize(text).trim())
        {
            out.id = Some(*cid);
            self.audit(
                "pr_comment",
                &r.full(),
                Some(id),
                "deduplicated",
                json!({"comment": cid}),
            );
            return Ok(out);
        }
        let c = self.client.post_comment(&r, id, &body).await?;
        out.id = Some(c.id);
        out.created = true;
        self.audit(
            "pr_comment",
            &r.full(),
            Some(id),
            "created",
            json!({"comment": c.id, "task": input.task}),
        );
        Ok(out)
    }

    pub async fn pr_create(&self, input: &PrCreateIn) -> Result<PrCreateOut, CoreError> {
        let (r, _) = self.target(Tier::Write, &input.repo)?;
        let title = input.title.trim();
        if title.is_empty() {
            return Err(CoreError::usage("title is empty"));
        }
        let description = input.description.as_deref().unwrap_or("").trim();
        self.check_outbound("title", title)?;
        self.check_outbound("description", description)?;
        let from = branch_ref(&input.from_branch)?;
        let to = match input
            .to_branch
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(b) => branch_ref(b)?,
            None => self.client.default_branch(&r).await?.id,
        };
        if from == to {
            return Err(CoreError::usage("source and target branch are the same"));
        }
        let repo_obj = json!({"slug": r.slug, "project": {"key": r.project}});
        let body = json!({
            "title": title,
            "description": description,
            "fromRef": {"id": from, "repository": repo_obj},
            "toRef": {"id": to, "repository": repo_obj},
            "reviewers": input.reviewers.iter().filter(|u| !u.trim().is_empty())
                .map(|u| json!({"user": {"name": u.trim()}})).collect::<Vec<Value>>(),
        });
        let plan = Plan {
            method: "POST".into(),
            path: format!("{}/pull-requests", r.api()),
            body: body.clone(),
        };
        let mut out = PrCreateOut {
            repo: r.full(),
            dry_run: input.dry_run,
            plan,
            id: None,
            url: None,
            existing: false,
            next: vec![],
        };
        if input.dry_run {
            return Ok(out);
        }
        // Idempotent: an open PR for the same branches is returned instead of failing with 409.
        let existing = self.open_pr_between(&r, &from, &to).await?;
        let pr = match existing {
            Some(p) => {
                out.existing = true;
                p
            }
            None => self.client.create_pr(&r, &body).await?,
        };
        out.id = Some(pr.id);
        out.url = Some(pr.links.url());
        out.next.push(Next {
            server: None,
            tool: "pr_watch".into(),
            args: json!({"repo": r.full(), "pr": pr.id}),
            why: "wait for the builds on the new PR".into(),
        });
        self.audit(
            "pr_create",
            &r.full(),
            Some(pr.id),
            if out.existing { "existing" } else { "created" },
            json!({"from": from, "to": to}),
        );
        Ok(out)
    }

    async fn open_pr_between(
        &self,
        r: &RepoRef,
        from: &str,
        to: &str,
    ) -> Result<Option<ApiPr>, CoreError> {
        let (prs, _) = self
            .client
            .prs(
                r,
                "OPEN",
                &[
                    ("at", from.to_owned()),
                    ("direction", "OUTGOING".to_owned()),
                ],
                50,
            )
            .await?;
        Ok(prs
            .into_iter()
            .find(|p| p.to_ref.id == to && p.from_ref.id == from))
    }
}

impl Core {
    /// Title, description and reviewers, fixed to the PR version that was read.
    pub async fn pr_update(&self, input: &PrUpdateIn) -> Result<WriteOut, CoreError> {
        let (r, id) = self.target_pr(Tier::Write, &input.repo, input.pr)?;
        let p = self.client.pr(&r, id).await?;
        if p.state != "OPEN" {
            return Err(CoreError::new(
                crate::Code::Conflict,
                format!("PR {id} is {}", p.state.to_lowercase()),
            ));
        }
        let title = input
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty());
        let description = input.description.as_deref().map(str::trim);
        if let Some(t) = title {
            self.check_outbound("title", t)?;
        }
        if let Some(d) = description {
            self.check_outbound("description", d)?;
        }
        let norm = |v: &[String]| -> Vec<String> {
            v.iter()
                .map(|u| u.trim().to_owned())
                .filter(|u| !u.is_empty())
                .collect()
        };
        let (add, remove) = (norm(&input.add_reviewers), norm(&input.remove_reviewers));
        // Bitbucket replaces the reviewer list on update, so send the full new list.
        let mut reviewers: Vec<String> = p
            .reviewers
            .iter()
            .map(|x| x.user.name.clone())
            .filter(|u| !remove.iter().any(|x| x.eq_ignore_ascii_case(u)))
            .collect();
        for u in &add {
            if !reviewers.iter().any(|x| x.eq_ignore_ascii_case(u)) {
                reviewers.push(u.clone());
            }
        }
        let new_title = title.unwrap_or(&p.title).to_owned();
        let new_desc = description
            .map(str::to_owned)
            .unwrap_or_else(|| p.description.clone());
        let old_reviewers: Vec<&String> = p.reviewers.iter().map(|x| &x.user.name).collect();
        let changed = new_title != p.title
            || new_desc != p.description
            || reviewers.len() != old_reviewers.len()
            || reviewers.iter().zip(&old_reviewers).any(|(a, b)| a != *b);
        let body = json!({
            "version": p.version,
            "title": new_title,
            "description": new_desc,
            "reviewers": reviewers.iter().map(|u| json!({"user": {"name": u}})).collect::<Vec<Value>>(),
        });
        let mut out = WriteOut {
            repo: r.full(),
            pr: id,
            action: "update".into(),
            dry_run: input.dry_run,
            plan: Plan {
                method: "PUT".into(),
                path: format!("{}/pull-requests/{id}", r.api()),
                body: body.clone(),
            },
            changed,
        };
        if input.dry_run || !changed {
            return Ok(out);
        }
        self.client.update_pr(&r, id, &body).await?;
        out.changed = true;
        self.audit(
            "pr_update",
            &r.full(),
            Some(id),
            "updated",
            json!({"reviewers": reviewers}),
        );
        Ok(out)
    }

    /// Resolves (or reopens) a task or a comment thread.
    pub async fn pr_thread_resolve(
        &self,
        input: &PrThreadResolveIn,
    ) -> Result<WriteOut, CoreError> {
        let (r, id) = self.target_pr(Tier::Write, &input.repo, input.pr)?;
        let c = self.client.comment(&r, id, input.comment_id).await?;
        let task = c.severity == "BLOCKER";
        let resolved_now = if task {
            c.state == "RESOLVED"
        } else {
            c.thread_resolved
        };
        let want = !input.reopen;
        // Tasks carry state; normal threads carry threadResolved (Bitbucket 8.9+).
        let body = if task {
            json!({"version": c.version, "state": if want { "RESOLVED" } else { "OPEN" }})
        } else {
            json!({"version": c.version, "threadResolved": want})
        };
        let out = WriteOut {
            repo: r.full(),
            pr: id,
            action: if want {
                "resolve".into()
            } else {
                "reopen".into()
            },
            dry_run: false,
            plan: Plan {
                method: "PUT".into(),
                path: format!(
                    "{}/pull-requests/{id}/comments/{}",
                    r.api(),
                    input.comment_id
                ),
                body: body.clone(),
            },
            changed: resolved_now != want,
        };
        if !out.changed {
            return Ok(out);
        }
        self.client
            .update_comment(&r, id, input.comment_id, &body)
            .await?;
        self.audit(
            "pr_thread_resolve",
            &r.full(),
            Some(id),
            &out.action,
            json!({"comment": input.comment_id, "task": task}),
        );
        Ok(out)
    }

    /// Marks the PR as needing work, or clears your review status. Approval is a danger tool.
    pub async fn pr_review_status(&self, input: &PrReviewStatusIn) -> Result<WriteOut, CoreError> {
        let (r, id) = self.target_pr(Tier::Write, &input.repo, input.pr)?;
        let status = match input
            .status
            .trim()
            .to_ascii_lowercase()
            .replace('-', "_")
            .as_str()
        {
            "needs_work" | "request_changes" => "NEEDS_WORK",
            "unapproved" | "clear" => "UNAPPROVED",
            "approved" | "approve" => {
                return Err(CoreError::usage("approving goes through pr_approve")
                    .hint("pr_approve needs the danger tier and the human's confirmation"));
            }
            o => {
                return Err(CoreError::usage(format!("unknown status '{o}'"))
                    .hint("use needs_work or unapproved"));
            }
        };
        let me = self.me().await?;
        let p = self.client.pr(&r, id).await?;
        if p.author.user.name.eq_ignore_ascii_case(&me.name) {
            return Err(CoreError::usage(
                "the PR author cannot set a review status on their own PR",
            ));
        }
        let current = p
            .reviewers
            .iter()
            .find(|x| x.user.name.eq_ignore_ascii_case(&me.name))
            .map(|x| x.status.as_str())
            .unwrap_or("UNAPPROVED");
        let out = WriteOut {
            repo: r.full(),
            pr: id,
            action: status.to_lowercase(),
            dry_run: false,
            plan: Plan {
                method: "PUT".into(),
                path: format!("{}/pull-requests/{id}/participants/{}", r.api(), me.slug),
                body: json!({"user": {"name": me.slug}, "status": status}),
            },
            changed: current != status,
        };
        if !out.changed {
            return Ok(out);
        }
        self.client.set_status(&r, id, &me.slug, status).await?;
        self.audit("pr_review_status", &r.full(), Some(id), status, json!({}));
        Ok(out)
    }
}

fn branch_ref(b: &str) -> Result<String, CoreError> {
    let b = b.trim();
    if b.is_empty() || b.contains("..") || b.contains(' ') {
        return Err(CoreError::usage(format!("invalid branch name '{b}'")));
    }
    Ok(if b.starts_with("refs/") {
        b.to_owned()
    } else {
        format!("refs/heads/{b}")
    })
}
