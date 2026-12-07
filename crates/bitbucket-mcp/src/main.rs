//! `bitbucket-mcp`: MCP server over stdio for Bitbucket Data Center.
//!
//! stdout carries JSON-RPC only; all logs go to stderr.

mod error;
mod server;
mod tools;

use std::{process::ExitCode, sync::Arc};

use bitbucket_core::{Config, Core};
use rmcp::{ServiceExt, transport::stdio};
use tracing_subscriber::EnvFilter;

const HELP: &str = "bitbucket-mcp: MCP server (stdio) for Bitbucket Data Center

USAGE:
    bitbucket-mcp            serve MCP over stdin/stdout
    bitbucket-mcp --check    validate BITBUCKET_* env and the token, list the tools, then exit
    bitbucket-mcp --version

ENV:
    BITBUCKET_URL                   instance root, e.g. https://bitbucket.example.com     (required)
    BITBUCKET_TOKEN                 personal HTTP access token (Bearer)                   (required, or:)
    BITBUCKET_USERNAME / _PASSWORD  Basic auth instead of a token
    BITBUCKET_ALLOWED_REPOS         repo globs PROJECT/repo, ! denies, e.g. PROJ/*,!PROJ/infra; */* = all (required)
    BITBUCKET_TIER                  read | write | danger, default read
    BITBUCKET_SINGLE_REPO           1 = lock the session to the first repo it touches
    BITBUCKET_MAX_OUTPUT_CHARS      output budget per tool result, default 48000, max 65536
    BITBUCKET_DIFF_MAX_LINES_PER_FILE  default 400
    BITBUCKET_DIFF_EXCLUDE          globs left out of diffs, default lock/vendor/minified files
    BITBUCKET_TIMEOUT_SECS          HTTP timeout per request, default 30
    BITBUCKET_WATCH_MAX_SECS        longest pr_watch call, default 1800
    BITBUCKET_AUDIT_FILE            JSONL audit of writes (default: stderr)
    BITBUCKET_CA_BUNDLE             PEM file with an internal CA
    RUST_LOG                        log filter (stderr), default bitbucket_mcp=info,bitbucket_core=info,audit=info";

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| {
            EnvFilter::new("bitbucket_mcp=info,bitbucket_core=info,audit=info")
        }))
        .init();

    let arg = std::env::args().nth(1);
    match arg.as_deref() {
        Some("-h" | "--help") => {
            eprintln!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Some("-V" | "--version") => {
            eprintln!("bitbucket-mcp {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some("--check") | None => {}
        Some(other) => {
            eprintln!("unknown argument '{other}'\n\n{HELP}");
            return ExitCode::from(2);
        }
    }

    let core = match Config::from_env().and_then(Core::new) {
        Ok(c) => Arc::new(c),
        Err(e) => {
            eprintln!(
                "bitbucket-mcp: {e}\nRun `bitbucket-mcp --help` for the environment variables."
            );
            return ExitCode::FAILURE;
        }
    };
    let server = server::BitbucketServer::new(core.clone());

    if arg.as_deref() == Some("--check") {
        return match core.whoami().await {
            Ok(w) => {
                let deny = if w.denied_repos.is_empty() {
                    String::new()
                } else {
                    format!(" (deny {})", w.denied_repos.join(", "))
                };
                eprintln!(
                    "ok: {} (Bitbucket {}) as {} ({})\ntier: {}\nrepos: {}{deny}\ntools: {}",
                    w.url,
                    w.version,
                    w.user,
                    w.display_name,
                    w.tier,
                    w.allowed_repos.join(", "),
                    server.tool_names().join(", ")
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("bitbucket-mcp: {e}");
                ExitCode::FAILURE
            }
        };
    }

    tracing::info!(url = %core.config().base_url, tier = %core.tier(), "starting bitbucket-mcp on stdio");
    let service = match server.serve(stdio()).await {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("MCP initialisation failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    match service.waiting().await {
        Ok(reason) => {
            tracing::info!(?reason, "bitbucket-mcp stopped");
            ExitCode::SUCCESS
        }
        Err(e) => {
            tracing::error!("bitbucket-mcp stopped with error: {e}");
            ExitCode::FAILURE
        }
    }
}
