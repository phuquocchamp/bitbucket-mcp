use bitbucket_core::model::*;
use rmcp::{Json, handler::server::wrapper::Parameters, tool, tool_router};

use crate::{error::ToolFailure, server::BitbucketServer};

#[tool_router(router = read_router, vis = "pub(crate)")]
impl BitbucketServer {
    #[tool(
        description = "Check the connection: the user the token authenticates as, the Bitbucket version, the server's tier, repo allowlist and single-repo lock.",
        annotations(
            title = "Who am I",
            read_only_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn whoami(&self) -> Result<Json<WhoamiOut>, ToolFailure> {
        Ok(Json(self.core.whoami().await?))
    }

    #[tool(
        description = "Discover repositories the server may reach (allowlist applied): PROJECT/repo ids, names, project, public flag. Filter by project key or name.",
        annotations(
            title = "List repositories",
            read_only_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn repo_list(
        &self,
        Parameters(p): Parameters<RepoListIn>,
    ) -> Result<Json<RepoListOut>, ToolFailure> {
        Ok(Json(self.core.repo_list(&p).await?))
    }

    #[tool(
        description = "List branches of a repository, most recently changed first, with head commit and the default branch flag.",
        annotations(
            title = "List branches",
            read_only_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn branch_list(
        &self,
        Parameters(p): Parameters<BranchListIn>,
    ) -> Result<Json<BranchListOut>, ToolFailure> {
        Ok(Json(self.core.branch_list(&p).await?))
    }

    #[tool(
        description = "Read a file of a repository at a branch, tag or commit (default branch if omitted). Content is capped to the output budget.",
        annotations(
            title = "Get file",
            read_only_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn file_get(
        &self,
        Parameters(p): Parameters<FileGetIn>,
    ) -> Result<Json<FileOut>, ToolFailure> {
        Ok(Json(self.core.file_get(&p).await?))
    }

    #[tool(
        description = "List pull requests of a repository by state, or without repo your own dashboard (role reviewer, author or participant) across allowed repos.",
        annotations(
            title = "List pull requests",
            read_only_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn pr_list(
        &self,
        Parameters(p): Parameters<PrListIn>,
    ) -> Result<Json<PrListOut>, ToolFailure> {
        Ok(Json(self.core.pr_list(&p).await?))
    }

    #[tool(
        description = "Get one pull request: title, description, branches, head commit (expected_head for approve/merge), reviewers and their status, task counts.",
        annotations(
            title = "Get pull request",
            read_only_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn pr_get(&self, Parameters(p): Parameters<PrIn>) -> Result<Json<Pr>, ToolFailure> {
        Ok(Json(self.core.pr_get(&p).await?))
    }

    #[tool(
        description = "Diff of a pull request with line numbers (`OLD NEW M text`). Without path: all files within the output budget (lock/vendor files excluded); with path: one file.",
        annotations(
            title = "Pull request diff",
            read_only_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn pr_diff(
        &self,
        Parameters(p): Parameters<PrDiffIn>,
    ) -> Result<Json<PrDiffOut>, ToolFailure> {
        Ok(Json(self.core.pr_diff(&p).await?))
    }

    #[tool(
        description = "Open review threads and tasks of a pull request with replies, file/line anchors and an outdated flag; include_resolved=true adds resolved ones.",
        annotations(
            title = "Pull request comments",
            read_only_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn pr_comments(
        &self,
        Parameters(p): Parameters<PrCommentsIn>,
    ) -> Result<Json<PrCommentsOut>, ToolFailure> {
        Ok(Json(self.core.pr_comments(&p).await?))
    }

    #[tool(
        description = "Start here to review a pull request: one call returns the PR, changed files, diffs within the output budget, open threads, CI status and merge readiness, plus `next` hints.",
        annotations(
            title = "Review bundle",
            read_only_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn pr_review_bundle(
        &self,
        Parameters(p): Parameters<PrIn>,
    ) -> Result<Json<ReviewBundle>, ToolFailure> {
        Ok(Json(self.core.pr_review_bundle(&p).await?))
    }

    #[tool(
        description = "Can this PR merge? Combines Bitbucket's merge check (vetoes, conflicts), approvals, needs-work, open tasks and build status into `ready` and a plain list of blockers.",
        annotations(
            title = "Merge readiness",
            read_only_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn pr_readiness(
        &self,
        Parameters(p): Parameters<PrIn>,
    ) -> Result<Json<Readiness>, ToolFailure> {
        Ok(Json(self.core.pr_readiness(&p).await?))
    }

    #[tool(
        description = "Build statuses reported on a PR's head commit (or a given commit): overall success/failed/in_progress. Failed builds carry their URL in `next` (for a Jenkins build: build_diagnose of a Jenkins MCP server, if connected).",
        annotations(
            title = "CI status",
            read_only_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn ci_status(
        &self,
        Parameters(p): Parameters<CiStatusIn>,
    ) -> Result<Json<CiStatusOut>, ToolFailure> {
        Ok(Json(self.core.ci_status(&p).await?))
    }
}
