use bitbucket_core::model::*;
use rmcp::{Json, handler::server::wrapper::Parameters, tool, tool_router};

use crate::{error::ToolFailure, server::BitbucketServer};

#[tool_router(router = write_router, vis = "pub(crate)")]
impl BitbucketServer {
    #[tool(
        description = "Comment on a pull request: general, file (path), inline (path + line + line_type from pr_diff), reply (reply_to) or task (task=true). Inline anchors are checked against the diff; an identical comment of yours is returned instead of posted twice; text with secrets is refused. Supports dry_run.",
        annotations(
            title = "Comment on PR",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn pr_comment(
        &self,
        Parameters(p): Parameters<PrCommentIn>,
    ) -> Result<Json<CommentOut>, ToolFailure> {
        Ok(Json(self.core.pr_comment(&p).await?))
    }

    #[tool(
        description = "Open a pull request from a branch (target: default branch if omitted) with optional reviewers. If an open PR for the same branches exists it is returned (existing=true). Supports dry_run. Returns `next`: pr_watch.",
        annotations(
            title = "Create PR",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn pr_create(
        &self,
        Parameters(p): Parameters<PrCreateIn>,
    ) -> Result<Json<PrCreateOut>, ToolFailure> {
        Ok(Json(self.core.pr_create(&p).await?))
    }

    #[tool(
        description = "Edit an open pull request: title, description (replaces it), add_reviewers / remove_reviewers. Fixed to the version just read; no-op when nothing changes. Supports dry_run.",
        annotations(
            title = "Update PR",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn pr_update(
        &self,
        Parameters(p): Parameters<PrUpdateIn>,
    ) -> Result<Json<WriteOut>, ToolFailure> {
        Ok(Json(self.core.pr_update(&p).await?))
    }

    #[tool(
        description = "Resolve (or reopen=true) a task or a comment thread by its root comment id from pr_comments. Use after the requested change is pushed.",
        annotations(
            title = "Resolve thread",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn pr_thread_resolve(
        &self,
        Parameters(p): Parameters<PrThreadResolveIn>,
    ) -> Result<Json<WriteOut>, ToolFailure> {
        Ok(Json(self.core.pr_thread_resolve(&p).await?))
    }

    #[tool(
        description = "Set your review status on a PR: needs_work (request changes, blocks merge) or unapproved (clear it). Approving is pr_approve (danger tier).",
        annotations(
            title = "Review status",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn pr_review_status(
        &self,
        Parameters(p): Parameters<PrReviewStatusIn>,
    ) -> Result<Json<WriteOut>, ToolFailure> {
        Ok(Json(self.core.pr_review_status(&p).await?))
    }
}
