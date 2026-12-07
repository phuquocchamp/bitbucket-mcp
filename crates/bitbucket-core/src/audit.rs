//! Audit log of write and danger operations: one JSON line each, to
//! BITBUCKET_AUDIT_FILE or, by default, to stderr through tracing.

use std::{
    io::Write,
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

use crate::Core;

impl Core {
    pub(crate) fn audit(&self, op: &str, repo: &str, pr: Option<u64>, outcome: &str, extra: Value) {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or_default();
        let line = json!({
            "ts_ms": ts,
            "op": op,
            "repo": repo,
            "pr": pr,
            "outcome": outcome,
            "user": self.me.get().map(|m| m.name.clone()),
            "extra": extra,
        })
        .to_string();
        match &self.cfg.audit_file {
            Some(p) => {
                let res = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(p)
                    .and_then(|mut f| writeln!(f, "{line}"));
                if let Err(e) = res {
                    tracing::warn!(target: "audit", "cannot write audit file {}: {e}; {line}", p.display());
                }
            }
            None => tracing::info!(target: "audit", "{line}"),
        }
    }
}
