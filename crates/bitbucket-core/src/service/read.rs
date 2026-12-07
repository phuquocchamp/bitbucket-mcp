//! Read tools: whoami, repos, branches, files, PR list/get, comments.

use super::{pr_out, pr_summary, threads};
use crate::{
    Core, CoreError, Tier,
    model::*,
    text::{cut, sanitize},
};

impl Core {
    pub async fn whoami(&self) -> Result<WhoamiOut, CoreError> {
        let me = self.me().await?;
        Ok(WhoamiOut {
            url: self.client.base().to_owned(),
            flavor: "datacenter".into(),
            version: me.version.clone(),
            user: me.name.clone(),
            display_name: me.display_name.clone(),
            tier: self.tier().to_string(),
            allowed_repos: self.cfg.allow_repos.clone(),
            denied_repos: self.cfg.deny_repos.clone(),
            single_repo: self.cfg.single_repo,
            locked_repo: self.guard.locked_repo(),
        })
    }

    pub async fn repo_list(&self, input: &RepoListIn) -> Result<RepoListOut, CoreError> {
        self.guard.check_tier(Tier::Read)?;
        let limit = Self::limit(input.limit, 50, 500);
        if let Some(p) = &input.project
            && !self.guard.project_visible(p)
        {
            return Err(
                CoreError::denied(format!("project '{p}' has no allowed repository"))
                    .hint("BITBUCKET_ALLOWED_REPOS excludes it"),
            );
        }
        // Without a project, list the allowlist's projects; a wildcard project
        // falls back to all repos, fetched wide because the allowlist filters afterwards.
        let projects: Vec<Option<String>> = match (&input.project, self.guard.literal_projects()) {
            (Some(p), _) => vec![Some(p.clone())],
            (None, Some(ps)) => ps.into_iter().map(Some).collect(),
            (None, None) => vec![None],
        };
        let window = if projects == [None] {
            1000
        } else {
            (limit * 2).min(1000)
        };
        let (mut raw, mut more) = (vec![], false);
        for p in &projects {
            let (r, m) = self
                .client
                .repos(p.as_deref(), input.query.as_deref(), window)
                .await?;
            raw.extend(r);
            more |= m;
        }
        let total = raw.len();
        let mut repos: Vec<RepoSummary> = raw
            .into_iter()
            .filter(|r| self.guard.allowed(&format!("{}/{}", r.project.key, r.slug)))
            .map(|r| RepoSummary {
                repo: format!("{}/{}", r.project.key, r.slug),
                name: r.name,
                project_name: r.project.name,
                public: r.public,
                url: r.links.url(),
            })
            .collect();
        let hidden = total - repos.len();
        let truncated = more || repos.len() > limit;
        repos.truncate(limit);
        Ok(RepoListOut {
            repos,
            hidden,
            truncated,
        })
    }

    pub async fn branch_list(&self, input: &BranchListIn) -> Result<BranchListOut, CoreError> {
        let (r, _) = self.target(Tier::Read, &input.repo)?;
        let limit = Self::limit(input.limit, 50, 500);
        let (raw, truncated) = self
            .client
            .branches(&r, input.filter.as_deref(), limit)
            .await?;
        Ok(BranchListOut {
            repo: r.full(),
            branches: raw
                .into_iter()
                .map(|b| Branch {
                    name: b.display_id,
                    latest_commit: b.latest_commit,
                    is_default: b.is_default,
                })
                .collect(),
            truncated,
        })
    }

    pub async fn file_get(&self, input: &FileGetIn) -> Result<FileOut, CoreError> {
        let (r, _) = self.target(Tier::Read, &input.repo)?;
        if input.path.trim().is_empty() || input.path.split('/').any(|s| s == "..") {
            return Err(CoreError::usage("path is empty or contains '..'"));
        }
        let max = self.cfg.max_output;
        let (body, cut_bytes) = self
            .client
            .raw_file(&r, &input.path, input.at.as_deref(), max * 4)
            .await?;
        let (content, cut_chars) = cut(&sanitize(&body), max - 1000);
        Ok(FileOut {
            repo: r.full(),
            path: input.path.trim_matches('/').to_owned(),
            at: input.at.clone().unwrap_or_else(|| "default branch".into()),
            content,
            truncated: cut_bytes || cut_chars,
            note: UNTRUSTED_NOTE.into(),
        })
    }

    pub async fn pr_list(&self, input: &PrListIn) -> Result<PrListOut, CoreError> {
        self.guard.check_tier(Tier::Read)?;
        let limit = Self::limit(input.limit, 25, 200);
        let state = match input
            .state
            .as_deref()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            None | Some("open") => "OPEN",
            Some("merged") => "MERGED",
            Some("declined") => "DECLINED",
            Some("all") => "ALL",
            Some(s) => {
                return Err(CoreError::usage(format!("unknown state '{s}'"))
                    .hint("use open, merged, declined or all"));
            }
        };
        let (raw, more) = match &input.repo {
            Some(repo) => {
                let (r, _) = self.target(Tier::Read, repo)?;
                self.client.prs(&r, state, &[], limit).await?
            }
            None => {
                let role = match input
                    .role
                    .as_deref()
                    .map(str::to_ascii_lowercase)
                    .as_deref()
                {
                    None | Some("reviewer") => "REVIEWER",
                    Some("author") => "AUTHOR",
                    Some("participant") => "PARTICIPANT",
                    Some(s) => {
                        return Err(CoreError::usage(format!("unknown role '{s}'"))
                            .hint("use reviewer, author or participant"));
                    }
                };
                self.client
                    .dashboard_prs(state, role, (limit * 2).min(400))
                    .await?
            }
        };
        let total = raw.len();
        let mut prs: Vec<PrSummary> = raw
            .into_iter()
            .map(pr_summary)
            .filter(|p| self.guard.allowed(&p.repo))
            .collect();
        let hidden = total - prs.len();
        let truncated = more || prs.len() > limit;
        prs.truncate(limit);
        Ok(PrListOut {
            prs,
            hidden,
            truncated,
        })
    }

    pub async fn pr_get(&self, input: &PrIn) -> Result<Pr, CoreError> {
        let (r, id) = self.target_pr(Tier::Read, &input.repo, input.pr)?;
        let p = self.client.pr(&r, id).await?;
        let mut out = pr_out(&r, p);
        out.description = cut(&out.description, 8000).0;
        Ok(out)
    }

    pub async fn pr_comments(&self, input: &PrCommentsIn) -> Result<PrCommentsOut, CoreError> {
        let (r, id) = self.target_pr(Tier::Read, &input.repo, input.pr)?;
        let all = threads(self.client.activities(&r, id).await?);
        let total = all.len();
        let mut threads: Vec<Comment> = all
            .into_iter()
            .filter(|c| input.include_resolved || c.state == "OPEN")
            .collect();
        let resolved_hidden = total - threads.len();
        self.fit_comments(&mut threads, self.cfg.max_output - 2000);
        Ok(PrCommentsOut {
            repo: r.full(),
            pr: id,
            threads,
            resolved_hidden,
            note: UNTRUSTED_NOTE.into(),
        })
    }

    /// Cuts long texts, then drops the oldest threads until the JSON fits `budget`.
    pub(crate) fn fit_comments(&self, threads: &mut Vec<Comment>, budget: usize) {
        fn shorten(c: &mut Comment) {
            c.text = cut(&c.text, 2000).0;
            c.replies.iter_mut().for_each(shorten);
        }
        threads.iter_mut().for_each(shorten);
        while !threads.is_empty()
            && serde_json::to_string(&threads).map_or(0, |s| s.chars().count()) > budget
        {
            threads.pop();
        }
    }
}
