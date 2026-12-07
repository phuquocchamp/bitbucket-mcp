# Changelog

## 0.1.0 (2026-12-07)

First version, Bitbucket Data Center only (Cloud is refused at start-up with a clear error).

- Read: `whoami`, `repo_list`, `branch_list`, `file_get`, `pr_list`, `pr_get`, `pr_diff`,
  `pr_comments`, `pr_review_bundle`, `pr_readiness`, `ci_status`, `pr_watch`.
- Write: `pr_comment` (anchor validated against the diff, de-duplicated, secret scan), `pr_create`
  (idempotent), `pr_update`, `pr_thread_resolve`, `pr_review_status` (needs work / clear).
- Danger: `pr_approve` (expected_head required, self-approval refused), `pr_merge`, `pr_decline`,
  confirmed by elicitation or NEEDS_CONFIRMATION + `confirm=true`, re-checked against the PR head.
- Guard: tiers at registration, required repo allowlist with deny globs, single-repo lock,
  sanitised untrusted text, 48k output budget, JSONL audit of writes.
