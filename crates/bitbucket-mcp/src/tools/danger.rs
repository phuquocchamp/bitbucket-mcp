//! Danger tools. Each plans first, asks the human, then runs only a `Confirmed` plan.

use bitbucket_core::{Confirmed, CoreError, DangerPlan, model::*, needs_confirmation};
use rmcp::{
    Json, RoleServer,
    handler::server::wrapper::Parameters,
    service::{ElicitationError, RequestContext},
    tool, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;

use super::can_elicit;
use crate::{error::ToolFailure, server::BitbucketServer};

#[derive(Debug, Deserialize, JsonSchema)]
struct Confirm {
    /// Approve this action.
    confirm: bool,
}

rmcp::elicit_safe!(Confirm);

/// The human is asked even when confirm=true: an agent must not approve its own action.
/// A broken dialog fails closed and never falls back to the agent's flag.
async fn confirm(
    ctx: &RequestContext<RoleServer>,
    plan: DangerPlan,
    flag: bool,
) -> Result<Confirmed<DangerPlan>, CoreError> {
    if can_elicit(ctx) {
        match ctx.peer.elicit::<Confirm>(plan.prompt()).await {
            Ok(Some(Confirm { confirm: true })) => Ok(Confirmed::by_dialog(plan)),
            Ok(_) | Err(ElicitationError::UserDeclined | ElicitationError::UserCancelled) => {
                Err(CoreError::denied(format!(
                    "the user declined to {} PR {} in {}",
                    plan.action.name(),
                    plan.pr,
                    plan.repo
                ))
                .hint("do not retry; ask the user what to do instead"))
            }
            Err(e) => Err(needs_confirmation(
                &plan,
                &format!("the dialog failed: {e}"),
            )),
        }
    } else if flag {
        Ok(Confirmed::by_flag(plan))
    } else {
        Err(needs_confirmation(
            &plan,
            "the client cannot show a confirmation dialog",
        ))
    }
}

#[tool_router(router = danger_router, vis = "pub(crate)")]
impl BitbucketServer {
    #[tool(
        description = "Approve a pull request you reviewed. expected_head (the head commit you reviewed) is required; refused if the PR moved, or if the token's user authored it. The human confirms in a dialog; otherwise NEEDS_CONFIRMATION returns the plan and confirm=true may be passed only after the user approved.",
        annotations(
            title = "Approve PR",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn pr_approve(
        &self,
        Parameters(p): Parameters<PrApproveIn>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<Json<DangerOut>, ToolFailure> {
        let plan = self.core.plan_approve(&p).await?;
        let ok = confirm(&ctx, plan, p.confirm).await?;
        Ok(Json(self.core.execute(ok).await?))
    }

    #[tool(
        description = "Merge a pull request. expected_head (from pr_readiness) is required; refused if the PR moved or Bitbucket's merge checks veto it. The human confirms in a dialog; otherwise NEEDS_CONFIRMATION returns the plan and confirm=true may be passed only after the user approved.",
        annotations(
            title = "Merge PR",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    async fn pr_merge(
        &self,
        Parameters(p): Parameters<PrMergeIn>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<Json<DangerOut>, ToolFailure> {
        let plan = self.core.plan_merge(&p).await?;
        let ok = confirm(&ctx, plan, p.confirm).await?;
        Ok(Json(self.core.execute(ok).await?))
    }

    #[tool(
        description = "Decline (close without merging) a pull request. The human confirms in a dialog; otherwise NEEDS_CONFIRMATION returns the plan and confirm=true may be passed only after the user approved.",
        annotations(
            title = "Decline PR",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn pr_decline(
        &self,
        Parameters(p): Parameters<PrDeclineIn>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<Json<DangerOut>, ToolFailure> {
        let plan = self.core.plan_decline(&p).await?;
        let ok = confirm(&ctx, plan, p.confirm).await?;
        Ok(Json(self.core.execute(ok).await?))
    }
}
