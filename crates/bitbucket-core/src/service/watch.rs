//! pr_watch: poll a PR on the server until a condition holds, with progress events.

use std::time::{Duration, Instant};

use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

use crate::{Code, Core, CoreError, Tier, model::*};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchUntil {
    Builds,
    Mergeable,
    Closed,
}

impl WatchUntil {
    fn parse(s: Option<&str>) -> Result<Self, CoreError> {
        match s.map(str::to_ascii_lowercase).as_deref() {
            None | Some("builds") => Ok(Self::Builds),
            Some("mergeable") => Ok(Self::Mergeable),
            Some("closed") => Ok(Self::Closed),
            Some(o) => Err(CoreError::usage(format!("unknown until '{o}'"))
                .hint("use builds, mergeable or closed")),
        }
    }
}

impl Core {
    pub fn watch_limit(&self, requested_secs: Option<u64>) -> Duration {
        let max = self.cfg.watch_max;
        requested_secs
            .filter(|&s| s > 0)
            .map_or(max, |s| Duration::from_secs(s).min(max))
    }

    pub async fn pr_watch(
        &self,
        input: &PrWatchIn,
        poll: Duration,
        cancel: &CancellationToken,
        events: UnboundedSender<String>,
    ) -> Result<WatchOut, CoreError> {
        let (r, id) = self.target_pr(Tier::Read, &input.repo, input.pr)?;
        let until = WatchUntil::parse(input.until.as_deref())?;
        let max = self.watch_limit(input.timeout_seconds);
        let t0 = Instant::now();
        let mut last = String::new();
        loop {
            let (_, rd, ci) = self.readiness_snapshot(&r, id).await?;
            let summary = format!(
                "PR {id}: {} · ci {} ({} build(s)) · {}",
                rd.state.to_lowercase(),
                rd.ci,
                ci.builds.len(),
                if rd.ready {
                    "ready".to_owned()
                } else {
                    format!("{} blocker(s)", rd.blockers.len())
                }
            );
            if summary != last {
                let _ = events.send(summary.clone());
                last = summary;
            }
            let status = match (rd.state.as_str(), until) {
                ("MERGED", _) => Some("merged"),
                ("DECLINED", _) => Some("declined"),
                (_, WatchUntil::Closed) => None,
                _ if rd.ci == "failed" => Some("build_failed"),
                (_, WatchUntil::Builds) if rd.ci != "in_progress" => Some("builds_done"),
                (_, WatchUntil::Mergeable) if rd.ready => Some("mergeable"),
                _ => None,
            };
            let waited = t0.elapsed();
            let timed_out = waited + poll > max;
            if let Some(s) = status.or(timed_out.then_some("timed_out")) {
                let mut next = rd.next.clone();
                if s == "timed_out" {
                    next.insert(0, Next {
                        server: None,
                        tool: "pr_watch".into(),
                        args: serde_json::json!({"repo": r.full(), "pr": id, "until": input.until}),
                        why: "still waiting; call again to keep watching".into(),
                    });
                }
                return Ok(WatchOut {
                    status: s.into(),
                    waited_secs: waited.as_secs(),
                    readiness: rd,
                    next,
                });
            }
            tokio::select! {
                _ = cancel.cancelled() => {
                    return Err(CoreError::new(Code::Cancelled, "pr_watch was cancelled"));
                }
                _ = tokio::time::sleep(poll) => {}
            }
        }
    }
}
