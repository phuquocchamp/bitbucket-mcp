use std::time::{Duration, Instant};

use bitbucket_core::model::*;
use rmcp::{
    Json, RoleServer, handler::server::wrapper::Parameters, model::ProgressNotificationParam,
    service::RequestContext, tool, tool_router,
};

use crate::{error::ToolFailure, server::BitbucketServer};

/// Poll interval; Bitbucket DC rate-limits per user, and each poll costs 3 requests.
const POLL: Duration = Duration::from_secs(15);

#[tool_router(router = watch_router, vis = "pub(crate)")]
impl BitbucketServer {
    #[tool(
        description = "Wait on the server for a pull request: until=builds (default, no build in progress), mergeable (ready or a build failed) or closed (merged/declined). Sends progress and returns early on a failed build, with readiness and `next` hints. On timed_out, call again with `next`. Long calls move to the background in Claude Code.",
        annotations(
            title = "Watch PR",
            read_only_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn pr_watch(
        &self,
        Parameters(p): Parameters<PrWatchIn>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<Json<WatchOut>, ToolFailure> {
        let max = self.core.watch_limit(p.timeout_seconds);
        // One drain task, so progress values reach the client in order.
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let (peer, token, t0) = (
            ctx.peer.clone(),
            ctx.meta.get_progress_token(),
            Instant::now(),
        );
        let drain = tokio::spawn(async move {
            while let Some(msg) = rx.recv().await {
                if let Some(tok) = &token {
                    let param =
                        ProgressNotificationParam::new(tok.clone(), t0.elapsed().as_secs_f64())
                            .with_total(max.as_secs_f64())
                            .with_message(msg);
                    let _ = peer.notify_progress(param).await;
                }
            }
        });
        let res = self.core.pr_watch(&p, POLL, &ctx.ct, tx).await;
        let _ = drain.await;
        Ok(Json(res?))
    }
}
