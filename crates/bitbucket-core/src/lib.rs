//! Bitbucket core: configuration, guard, REST client and the services the MCP
//! server (and later a CLI) call. It knows nothing about MCP or CLI types.

mod audit;
mod client;
pub mod config;
pub mod error;
pub mod guard;
pub mod model;
pub mod repo;
mod service;
mod text;

pub use config::{Config, Secret};
pub use error::{Code, CoreError};
pub use guard::Tier;
pub use model::*;
pub use service::danger::{Confirmed, DangerAction, DangerPlan, needs_confirmation};
pub use service::watch::WatchUntil;

use client::DcClient;
use guard::Guard;
use repo::{RepoRef, parse_repo};
use tokio::sync::OnceCell;

/// The token's user, resolved once.
#[derive(Debug, Clone)]
pub(crate) struct Me {
    pub name: String,
    pub slug: String,
    pub display_name: String,
    pub version: String,
}

/// Entry point for all operations. Cheap to share behind an `Arc`.
#[derive(Debug)]
pub struct Core {
    cfg: Config,
    guard: Guard,
    client: DcClient,
    me: OnceCell<Me>,
}

impl Core {
    pub fn new(cfg: Config) -> Result<Self, CoreError> {
        Ok(Self {
            guard: Guard::new(&cfg),
            client: DcClient::new(&cfg)?,
            cfg,
            me: OnceCell::new(),
        })
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    pub fn tier(&self) -> Tier {
        self.guard.tier()
    }

    fn host(&self) -> &str {
        self.cfg.base_url.host_str().unwrap_or("")
    }

    /// Tier check, repo parsing, allowlist and single-repo lock.
    fn target(&self, tier: Tier, repo: &str) -> Result<(RepoRef, Option<u64>), CoreError> {
        self.guard.check_tier(tier)?;
        let (r, pr) = parse_repo(repo, self.host())?;
        self.guard.check_repo(&r.project, &r.slug)?;
        Ok((r, pr))
    }

    /// `target` plus the PR id, from the argument or the pasted URL.
    fn target_pr(
        &self,
        tier: Tier,
        repo: &str,
        pr: Option<u64>,
    ) -> Result<(RepoRef, u64), CoreError> {
        let (r, url_pr) = self.target(tier, repo)?;
        let id = pr.or(url_pr).ok_or_else(|| {
            CoreError::usage("pull request id is missing")
                .hint("pass pr=<id> or paste the pull request URL as repo")
        })?;
        Ok((r, id))
    }

    pub(crate) async fn me(&self) -> Result<&Me, CoreError> {
        self.me
            .get_or_try_init(|| async {
                let (name, version) = self.client.whoami().await?;
                let u = self.client.user(&name).await.unwrap_or_default();
                Ok(Me {
                    slug: if u.slug.is_empty() {
                        name.to_lowercase()
                    } else {
                        u.slug
                    },
                    display_name: if u.display_name.is_empty() {
                        name.clone()
                    } else {
                        u.display_name
                    },
                    name,
                    version,
                })
            })
            .await
    }

    fn own_secret(&self) -> Option<&str> {
        match &self.cfg.auth {
            config::Auth::Bearer(t) => Some(t.expose()),
            config::Auth::Basic { password, .. } => Some(password.expose()),
        }
    }

    fn limit(requested: Option<usize>, default: usize, max: usize) -> usize {
        requested.filter(|&n| n > 0).unwrap_or(default).min(max)
    }
}
