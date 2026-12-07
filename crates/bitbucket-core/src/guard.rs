//! Tier, repo allow/deny and single-repo lock, applied before any request leaves the process.

use std::{fmt, str::FromStr, sync::Mutex};

use crate::{CoreError, config::Config};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    Read = 1,
    Write = 2,
    Danger = 3,
}

impl FromStr for Tier {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, ()> {
        match s.to_ascii_lowercase().as_str() {
            "read" => Ok(Self::Read),
            "write" => Ok(Self::Write),
            "danger" => Ok(Self::Danger),
            _ => Err(()),
        }
    }
}

impl fmt::Display for Tier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Danger => "danger",
        })
    }
}

#[derive(Debug)]
pub struct Guard {
    tier: Tier,
    allow: Vec<String>,
    deny: Vec<String>,
    single_repo: bool,
    /// The first repo touched when `single_repo` is on.
    locked: Mutex<Option<String>>,
}

impl Guard {
    pub fn new(cfg: &Config) -> Self {
        Self {
            tier: cfg.tier,
            allow: cfg.allow_repos.iter().map(|g| fold(g)).collect(),
            deny: cfg.deny_repos.iter().map(|g| fold(g)).collect(),
            single_repo: cfg.single_repo,
            locked: Mutex::new(None),
        }
    }

    pub fn tier(&self) -> Tier {
        self.tier
    }

    pub fn locked_repo(&self) -> Option<String> {
        self.locked.lock().ok().and_then(|g| g.clone())
    }

    pub fn check_tier(&self, need: Tier) -> Result<(), CoreError> {
        if need > self.tier {
            return Err(CoreError::denied(format!(
                "operation requires tier {need}, the server runs with tier {}",
                self.tier
            ))
            .hint("a human must raise BITBUCKET_TIER in the MCP server config"));
        }
        Ok(())
    }

    /// Allow/deny, then the single-repo lock (which the first allowed repo sets).
    pub fn check_repo(&self, project: &str, slug: &str) -> Result<(), CoreError> {
        let full = format!("{project}/{slug}");
        if !self.allowed(&full) {
            return Err(
                CoreError::denied(format!("repository '{full}' is not allowed")).hint(
                    "BITBUCKET_ALLOWED_REPOS excludes it; ask the user to change the server config",
                ),
            );
        }
        if self.single_repo {
            let mut l = self
                .locked
                .lock()
                .map_err(|_| CoreError::config("guard lock poisoned"))?;
            match l.as_deref() {
                None => *l = Some(fold(&full)),
                Some(r) if r == fold(&full) => {}
                Some(r) => {
                    return Err(CoreError::denied(format!(
                        "this session is locked to repository '{r}'; '{full}' is refused"
                    ))
                    .hint("BITBUCKET_SINGLE_REPO=1 keeps one session on one repo (prevents cross-repo data leaks); start a new session for another repo"));
                }
            }
        }
        Ok(())
    }

    /// Deny wins. Project keys and slugs compare case-insensitively.
    pub fn allowed(&self, full: &str) -> bool {
        let t = fold(full);
        if self.deny.iter().any(|g| glob(g, &t)) {
            return false;
        }
        self.allow.iter().any(|g| glob(g, &t))
    }

    /// Project keys of the allow globs, when none has a wildcard in its project part.
    pub fn literal_projects(&self) -> Option<Vec<String>> {
        let mut out: Vec<String> = vec![];
        for g in &self.allow {
            let p = g.split('/').next().unwrap_or("");
            if p.contains(['*', '?']) || g == "**" {
                return None;
            }
            if !out.iter().any(|x| x == p) {
                out.push(p.to_owned());
            }
        }
        Some(out)
    }

    /// True when some repo of `project` may be allowed (for listing only).
    pub fn project_visible(&self, project: &str) -> bool {
        let p = fold(project);
        self.allow
            .iter()
            .any(|g| g == "**" || g.split('/').next().is_some_and(|gp| wildcard(gp, &p)))
    }
}

fn fold(s: &str) -> String {
    s.to_lowercase()
}

/// Path glob: `*` and `?` within one segment, `**` for any number of segments.
pub(crate) fn glob(pattern: &str, path: &str) -> bool {
    let p: Vec<&str> = pattern.split('/').collect();
    let t: Vec<&str> = if path.is_empty() {
        vec![]
    } else {
        path.split('/').collect()
    };
    segs(&p, &t)
}

fn segs(p: &[&str], t: &[&str]) -> bool {
    match p.first() {
        None => t.is_empty(),
        Some(&"**") => (0..=t.len()).any(|i| segs(&p[1..], &t[i..])),
        Some(seg) => !t.is_empty() && wildcard(seg, t[0]) && segs(&p[1..], &t[1..]),
    }
}

fn wildcard(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard(allow: &[&str], deny: &[&str], single: bool) -> Guard {
        Guard {
            tier: Tier::Write,
            allow: allow.iter().map(|g| fold(g)).collect(),
            deny: deny.iter().map(|g| fold(g)).collect(),
            single_repo: single,
            locked: Mutex::new(None),
        }
    }

    #[test]
    fn globs() {
        assert!(glob("proj/**", "proj/app"));
        assert!(glob("*/app", "x/app"));
        assert!(!glob("*/app", "x/y/app"));
        assert!(glob("lib?/x", "lib1/x"));
        assert!(glob("**/*.lock", "a/b/Cargo.lock"));
        assert!(glob("**/*.lock", "yarn.lock"));
    }

    #[test]
    fn allow_deny_and_case() {
        let g = guard(&["PROJ/*"], &["PROJ/infra"], false);
        assert!(g.check_repo("proj", "App").is_ok());
        assert!(g.check_repo("PROJ", "infra").is_err());
        assert!(g.check_repo("TEAM", "app").is_err());
        assert!(g.project_visible("proj"));
        assert!(!g.project_visible("team"));
    }

    #[test]
    fn single_repo_lock() {
        let g = guard(&["*/*"], &[], true);
        assert!(g.check_repo("P", "a").is_ok());
        assert!(g.check_repo("p", "A").is_ok());
        let e = g.check_repo("P", "b").unwrap_err();
        assert!(e.message.contains("locked"), "{e}");
        assert_eq!(g.locked_repo().as_deref(), Some("p/a"));
    }

    #[test]
    fn tiers() {
        let g = guard(&["*/*"], &[], false);
        assert!(g.check_tier(Tier::Write).is_ok());
        assert!(g.check_tier(Tier::Danger).is_err());
    }
}
