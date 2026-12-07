# bitbucket-mcp

MCP server (stdio, Rust) that gives Claude Code safe access to **Bitbucket Data Center**:
one-call PR review bundles, merge readiness with plain-language blockers, CI status with a
handoff to [jenkins-mcp](../jenkins-mcp), anchored review comments, and human-confirmed
approve / merge / decline.

Same layout as jenkins-mcp: `bitbucket-core` (config, guard, client, services; no MCP types)
and a thin `bitbucket-mcp` adapter (rmcp). Design and research: [docs/research.html](docs/research.html).

## Tools

| Tier | Tool | What it does |
|---|---|---|
| read | `whoami` | token user, Bitbucket version, tier, allowlist |
| read | `repo_list`, `branch_list`, `file_get` | discover repos and branches, read a file at a ref |
| read | `pr_list` | PRs of a repo, or your dashboard (reviewer/author/participant) |
| read | `pr_get`, `pr_diff`, `pr_comments` | one PR; diff with line numbers; open threads and tasks |
| read | **`pr_review_bundle`** | PR + files + diffs within budget + threads + CI + readiness, in one call |
| read | **`pr_readiness`** | merge check vetoes, conflicts, approvals, tasks, builds → `ready` + `blockers` |
| read | `ci_status` | build statuses of the PR head; failed Jenkins builds → `next: jenkins build_diagnose` |
| read | `pr_watch` | waits on the server until builds finish / mergeable / closed, with progress |
| write | `pr_comment` | general, file, inline, reply or task; anchor checked; de-duplicated; secret scan |
| write | `pr_create` | idempotent: returns the open PR for the same branches if one exists |
| write | `pr_update` | title, description, add/remove reviewers; fixed to the version read |
| write | `pr_thread_resolve` | resolve or reopen a task or comment thread |
| write | `pr_review_status` | needs_work (request changes) or clear; approval stays in danger |
| danger | `pr_approve`, `pr_merge`, `pr_decline` | dialog (elicitation) or NEEDS_CONFIRMATION; fixed to the head commit |

## Permissions

1. **Tier** (`BITBUCKET_TIER`): tools above it are not registered, so the model never sees them.
2. **Allowlist** (`BITBUCKET_ALLOWED_REPOS`, required): `PROJ/*,!PROJ/infra`. Checked before any
   request leaves the process. `*/*` allows all.
3. **Single-repo lock** (`BITBUCKET_SINGLE_REPO=1`): the session stays on the first repo it touches,
   which blocks cross-repo leaks driven by injected PR text.
4. **Untrusted text**: titles, descriptions, comments, diffs and files are sanitised (ANSI,
   zero-width, bidi, tag characters) and labelled as data.
5. **Outbound secret scan**: comments, PR text and merge messages carrying credentials are refused.
6. **Danger confirmation**: the human confirms in a dialog; without dialog support the call returns
   NEEDS_CONFIRMATION and only `confirm=true` after the user agreed runs it. A failed dialog fails
   closed. The plan is fixed to the PR head commit and re-checked right before the request.
7. **Guards**: approve needs `expected_head` and refuses the token user's own PR; merge needs
   `expected_head` and Bitbucket's merge checks to pass. Writes go to a JSONL audit log.

## Setup

```bash
# ~/.zshrc.local
export BITBUCKET_URL="https://bitbucket.example.com"   # instance root
export BITBUCKET_TOKEN="..."                            # avatar > Manage account > HTTP access tokens
export BITBUCKET_ALLOWED_REPOS="PROJ/*"
# export BITBUCKET_TIER="write"                         # comment / create PR
```

Personal HTTP access token permissions: *Project read* + *Repository read* for the read tier,
*Repository write* for write and danger.

Build and check:

```bash
cargo build --release
target/release/bitbucket-mcp --check      # validates env + token, lists tools
claude mcp add bitbucket -- "$PWD/target/release/bitbucket-mcp"
```

Or install as a Claude Code plugin (server + skill) from this repo's marketplace; the launcher
downloads the release binary and verifies its sha256 (`BITBUCKET_MCP_BIN` overrides it).

## Environment

| Variable | Default | |
|---|---|---|
| `BITBUCKET_URL` | required | instance root; a pasted `/rest/...` suffix is cut |
| `BITBUCKET_TOKEN` | required* | HTTP access token, sent as Bearer |
| `BITBUCKET_USERNAME` / `_PASSWORD` | | *instead of the token (Basic) |
| `BITBUCKET_ALLOWED_REPOS` | required | repo globs, `!` denies |
| `BITBUCKET_TIER` | `read` | `read`, `write`, `danger` |
| `BITBUCKET_SINGLE_REPO` | off | `1` locks the session to one repo |
| `BITBUCKET_MAX_OUTPUT_CHARS` | 48000 | per result (Claude Code spills >50k to a file); max 65536 |
| `BITBUCKET_DIFF_MAX_LINES_PER_FILE` | 400 | |
| `BITBUCKET_DIFF_EXCLUDE` | lock, vendor, minified, svg | globs left out of diffs |
| `BITBUCKET_TIMEOUT_SECS` / `_WATCH_MAX_SECS` | 30 / 1800 | |
| `BITBUCKET_AUDIT_FILE` | stderr | JSONL audit of writes |
| `BITBUCKET_CA_BUNDLE` | | PEM for an internal CA |

## Development

```bash
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace                       # unit + wiremock API tests
cargo build --release
python3 scripts/mcp_smoke.py                 # handshake + tool list per tier
python3 scripts/elicit_test.py               # merge confirmation round trip on a stub
```

## Not yet

Bitbucket Cloud backend, Code Insights reports, branch delete, local `gix` diffs and
tree-sitter symbol mapping (roadmap phase 2/4 in the research doc).
