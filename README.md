[![Release](https://img.shields.io/github/v/release/phuquocchamp/bitbucket-mcp?logo=github)](https://github.com/phuquocchamp/bitbucket-mcp/releases)
[![CI](https://github.com/phuquocchamp/bitbucket-mcp/actions/workflows/ci.yml/badge.svg)](https://github.com/phuquocchamp/bitbucket-mcp/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-1.91+_·_2024_edition-CE422B?logo=rust&logoColor=white)](https://www.rust-lang.org)
[![MCP](https://img.shields.io/badge/MCP-rmcp_3.x_·_stdio-6E56CF)](https://modelcontextprotocol.io)
[![Claude Code](https://img.shields.io/badge/Claude_Code-plugin-D97757?logo=anthropic&logoColor=white)](https://code.claude.com)
[![Bitbucket](https://img.shields.io/badge/Bitbucket-Data_Center-0052CC?logo=bitbucket&logoColor=white)](https://www.atlassian.com/software/bitbucket/enterprise)

<a id="readme-top"></a>

<div align="center">

# bitbucket-mcp

**Bitbucket Data Center for AI agents: review, check, merge, safely.**

Ask Claude *"review PR 252"* and get the PR, the changed files, the diffs, the open threads, the CI result and what blocks the merge, in one call.

[**Install**](#-installation) · [**Tools**](#%EF%B8%8F-tools) · [**Permissions**](#-permissions) · [**Release**](#release)

</div>

---

<details>
  <summary>Table of Contents</summary>
  <ol>
    <li>
      <a href="#-about-the-project">About The Project</a>
      <ul>
        <li><a href="#-the-problem">The Problem</a></li>
        <li><a href="#-the-approach">The Approach</a></li>
        <li><a href="#%EF%B8%8F-architecture">Architecture</a></li>
        <li><a href="#-built-with">Built With</a></li>
      </ul>
    </li>
    <li><a href="#%EF%B8%8F-project-structure">Project Structure</a></li>
    <li>
      <a href="#-getting-started">Getting Started</a>
      <ul>
        <li><a href="#-prerequisites">Prerequisites</a></li>
        <li><a href="#-installation">Installation</a></li>
        <li><a href="#%EF%B8%8F-configuration">Configuration</a></li>
        <li><a href="#-other-ways-to-install">Other Ways To Install</a></li>
      </ul>
    </li>
    <li><a href="#-usage">Usage</a></li>
    <li><a href="#%EF%B8%8F-tools">Tools</a></li>
    <li><a href="#-permissions">Permissions</a></li>
    <li><a href="#-development">Development</a></li>
    <li><a href="#%EF%B8%8F-roadmap">Roadmap</a></li>
    <li><a href="#-contact">Contact</a></li>
  </ol>
</details>

## 📖 About The Project

`bitbucket-mcp` is a Rust [MCP](https://modelcontextprotocol.io) server plus a Claude skill (`bitbucket-mcp`), shipped together as a Claude Code plugin. It targets **Bitbucket Data Center** (tested on 10.2).

### 🧩 The Problem

Reviewing a pull request through a raw REST API takes a dozen calls: the PR, its changes, a diff per file, the activity stream, the merge check, the build statuses. Each answer is large, and a big PR overflows the model's context. An agent with a plain token can also comment in the wrong place, post a secret it read, approve its own PR, or merge after new commits arrived. Text in a PR description can try to steer it into doing so.

### 🧭 The Approach

- **One call to review.** `pr_review_bundle` returns the PR, changed files, diffs within an output budget, open threads, CI status and merge readiness. Files that do not fit are listed, to read one by one.
- **Readiness in plain words.** `pr_readiness` turns Bitbucket's merge check (vetoes, conflicts), approvals, needs-work, open tasks and builds into `ready` and a list of blockers.
- **The server waits, not the model.** `pr_watch` polls the PR, sends MCP progress, and returns when builds finish, the PR can merge, or a build fails.
- **Tiers.** `BITBUCKET_TIER=read` (default) registers only read tools; `write` adds comments and PR edits; `danger` adds approve, merge and decline. Tools above the tier do not exist for the model.
- **Human confirmation.** Approve, merge and decline ask the person through an MCP elicitation dialog, fail closed, and run only on the head commit that was shown.
- **Scoped.** `BITBUCKET_ALLOWED_REPOS` (required) takes globs with `!` denies, checked before any request is sent. An optional lock keeps a session on one repo.
- **Small output.** Every result stays under 48,000 characters, below the size at which Claude Code moves a result to a file.
- **No ports, no daemon.** Claude Code starts the server as a child process over stdio. Settings come from environment variables only; the token never appears in output or logs.

### 🏗️ Architecture

```mermaid
flowchart LR
    U([You]) -->|question| C[Claude Code]
    S["skill: bitbucket-mcp<br/>review, fix comments,<br/>get it merged"] -.->|guides| C
    C <-->|"JSON-RPC over stdio<br/>progress · elicitation"| M["bitbucket-mcp<br/>rmcp 3.x, 20 tools"]
    M -->|calls| K["bitbucket-core<br/>config · tier + repo guard ·<br/>bundle · readiness · watch"]
    K -->|"HTTPS + Bearer (HTTP access token)"| B[(Bitbucket Data Center<br/>REST API)]
```

A `pr_review_bundle` call runs through these steps:

1. The guard checks the tier and the repo allowlist before any request.
2. The PR, merge check, build statuses, changed files and activity stream are fetched in parallel.
3. Per-file diffs are fetched with bounded concurrency and rendered as `OLD NEW M text`, so inline comments use the right line numbers.
4. Text from people (title, description, comments, diffs) is cleaned of hidden characters and labelled as data.
5. Diffs fill the space left in the output budget; the rest are listed in `diff_omitted`.

### 🧱 Built With

| Layer | Choice |
|---|---|
| MCP server | Rust 2024 edition, [`rmcp`](https://crates.io/crates/rmcp) 3.x over stdio, `tokio` |
| Bitbucket client | `reqwest` with rustls, `serde`; no MCP dependency, so a CLI can reuse it |
| Bitbucket API | Data Center REST `/rest/api/latest`, build status `/rest/build-status/latest` |
| Agent guidance | Claude skill `bitbucket-mcp` (review flow, comment anchors, safety rules) |
| Distribution | Claude Code plugin + marketplace, POSIX launcher, GitHub Releases |
| Tests | Unit tests, [`wiremock`](https://crates.io/crates/wiremock) HTTP mocks, stdio smoke and elicitation scripts |
| CI | GitHub Actions: fmt, clippy, tests, shellcheck; builds for macOS, Linux (musl) and Windows on each `v*` tag |

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## 🗂️ Project Structure

```
bitbucket-mcp/
├── .claude-plugin/
│   ├── plugin.json            # Plugin manifest: version, MCP server registration
│   └── marketplace.json       # Lets `claude plugin marketplace add phuquocchamp/bitbucket-mcp` find the plugin
├── crates/
│   ├── bitbucket-mcp/         # Thin MCP adapter: tools, progress, elicitation, error mapping; logs to stderr only
│   └── bitbucket-core/        # All Bitbucket logic: env config, guard, REST client, diffs, bundle, readiness, watch
├── launcher/
│   └── bitbucket-mcp-launch   # Plugin entry point: finds or downloads the release binary, verifies sha256
├── skills/
│   └── bitbucket-mcp/         # Claude skill: which tools to call, comment anchors, safety rules
├── scripts/
│   ├── mcp_smoke.py           # Handshake and tool list per tier over stdio
│   └── elicit_test.py         # pr_merge confirmation round trip against a stub Bitbucket
├── .github/workflows/         # ci.yml (fmt, clippy, tests, scripts, shellcheck), release.yml (tag → binaries)
└── CHANGELOG.md
```

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## 🚀 Getting Started

### ✅ Prerequisites

* [Claude Code](https://code.claude.com)
* A Bitbucket Data Center personal HTTP access token (*avatar → Manage account → HTTP access tokens → Create token*):
  * read tier: **Project read** + **Repository read**
  * write and danger tiers: **Repository write**
* macOS or Linux for the one-step plugin install. On Windows, see [Other Ways To Install](#-other-ways-to-install).
* While the repository is private: the [GitHub CLI](https://cli.github.com) logged in (`gh auth login`) with access to it. The launcher uses it to download the release binary.

### 📦 Installation

1. Set your settings, e.g. in `~/.zshrc.local`, then open a new terminal:
   ```sh
   export BITBUCKET_URL=https://bitbucket.example.com   # instance root
   export BITBUCKET_TOKEN=...                           # your own HTTP access token
   export BITBUCKET_ALLOWED_REPOS='PROJ/*'              # required: PROJECT/repo globs, ! denies, */* = all
   export BITBUCKET_TIER=read                           # optional: read | write | danger
   ```

2. Install the plugin. It brings the `bitbucket` server and the `bitbucket-mcp` skill:
   ```sh
   claude plugin marketplace add phuquocchamp/bitbucket-mcp
   claude plugin install bitbucket-mcp@bitbucket-mcp --scope user    # or --scope project
   ```
   Inside a session, `/plugin install bitbucket-mcp --marketplace phuquocchamp/bitbucket-mcp` does both steps (Claude Code 2.1.275 or later).

3. Start `claude` from a terminal that has `BITBUCKET_*` set, and check the connection:
   ```sh
   claude mcp list
   # plugin:bitbucket-mcp:bitbucket: … ✔ Connected
   ```

The first start downloads the server binary that matches the plugin version from [GitHub Releases](https://github.com/phuquocchamp/bitbucket-mcp/releases), checks its sha256, and caches it in `~/.cache/bitbucket-mcp/<version>/`. This takes a few seconds, once.

**Update:** `claude plugin update bitbucket-mcp@bitbucket-mcp`. A new plugin version fetches its matching binary.

**Troubleshoot:** if the server does not connect, read its log in `/mcp`. Settings and token problems show there, for example `BITBUCKET_ALLOWED_REPOS is not set or empty` or `UNAUTHORIZED`. Outside Claude, `bitbucket-mcp --check` prints the user, Bitbucket version, tier, repo globs and tools.

### ⚙️ Configuration

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `BITBUCKET_URL` | yes | | Instance root, https (http only for localhost); a pasted `/rest/...` suffix is cut |
| `BITBUCKET_TOKEN` | yes* | | HTTP access token, sent as Bearer; never logged or returned |
| `BITBUCKET_USERNAME` / `BITBUCKET_PASSWORD` | | | *Basic auth instead of the token (not both) |
| `BITBUCKET_ALLOWED_REPOS` | yes | | Repo globs `PROJECT/repo`, `!` denies, e.g. `PROJ/*,!PROJ/infra`; `*/*` allows all |
| `BITBUCKET_TIER` | no | `read` | `read`, `write` (+ comment, create, update, resolve, review status), `danger` (+ approve, merge, decline) |
| `BITBUCKET_SINGLE_REPO` | no | off | `1` locks the session to the first repo it touches |
| `BITBUCKET_MAX_OUTPUT_CHARS` | no | `48000` | Output budget per tool result, at most 65536 |
| `BITBUCKET_DIFF_MAX_LINES_PER_FILE` | no | `400` | Diff lines per file in bundles and full diffs |
| `BITBUCKET_DIFF_EXCLUDE` | no | lock, vendor, minified, svg | Globs left out of diffs (still readable with `pr_diff path=`) |
| `BITBUCKET_TIMEOUT_SECS` | no | `30` | HTTP timeout per request |
| `BITBUCKET_WATCH_MAX_SECS` | no | `1800` | Longest single `pr_watch` call |
| `BITBUCKET_AUDIT_FILE` | no | stderr | JSONL audit of every write and danger operation |
| `BITBUCKET_CA_BUNDLE` | no | | PEM file with an internal CA |
| `RUST_LOG` | no | `bitbucket_mcp=info,bitbucket_core=info,audit=info` | Log filter; logs go to stderr |
| `BITBUCKET_MCP_BIN` | no | | Plugin only: run this binary instead of the release download |

Settings reach the server through `${...}` expansion in [`plugin.json`](.claude-plugin/plugin.json). A missing required `${VAR}` shows as `Missing environment variables` in `claude mcp list`. No secret is stored in the plugin. Its `timeout` (one hour) lets a `pr_watch` call run to its limit.

The plugin starts the server through [`launcher/bitbucket-mcp-launch`](launcher/bitbucket-mcp-launch), which picks the binary in this order:

1. `$BITBUCKET_MCP_BIN`, if set.
2. The cached release binary for this plugin version, downloaded first if it is missing: with `curl`, or with `gh release download` when the repository is private. Builds exist for macOS (arm64, x64) and Linux (x64, arm64, static musl).
3. `bitbucket-mcp` on `PATH`, only if the download fails or there is no build for the platform.

To keep the token out of dotfiles on macOS, store it in the Keychain:

```sh
security add-generic-password -a "$USER" -s bitbucket-token -w   # prompts for the token
# in ~/.zshrc.local
export BITBUCKET_TOKEN="$(security find-generic-password -a "$USER" -s bitbucket-token -w 2>/dev/null)"
```

### 🧰 Other Ways To Install

**Without the plugin.** Install the binary yourself, from a [release asset](https://github.com/phuquocchamp/bitbucket-mcp/releases) or from source with Rust (`rustup`), then register it:

```sh
cargo install --git https://github.com/phuquocchamp/bitbucket-mcp bitbucket-mcp   # → ~/.cargo/bin/bitbucket-mcp
bitbucket-mcp --check
# ok: https://bitbucket.example.com (Bitbucket 10.2.9) as your.id (Your Name)
# tier: read
# repos: PROJ/*
# tools: branch_list, ci_status, file_get, pr_comments, pr_diff, pr_get, pr_list, pr_readiness, pr_review_bundle, pr_watch, repo_list, whoami
claude mcp add --scope user bitbucket \
  -e 'BITBUCKET_URL=${BITBUCKET_URL}' -e 'BITBUCKET_TOKEN=${BITBUCKET_TOKEN}' \
  -e 'BITBUCKET_ALLOWED_REPOS=${BITBUCKET_ALLOWED_REPOS}' -e 'BITBUCKET_TIER=${BITBUCKET_TIER:-read}' \
  -- bitbucket-mcp
```

To get the skill as well, copy [`skills/bitbucket-mcp/`](skills/bitbucket-mcp) into `~/.claude/skills/`.

**Windows.** Claude Code cannot run the shell launcher there. Download `bitbucket-mcp-x86_64-pc-windows-msvc.exe` from the release, then register it and copy the skill as above.

**Claude Desktop / Cursor.** Apps opened from the Dock do not read your shell profile, so `${...}` has nothing to expand and `PATH` has no `~/.cargo/bin`. Give them the absolute binary path and the values directly, e.g. in `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "bitbucket": {
      "command": "/Users/YOU/.cargo/bin/bitbucket-mcp",
      "env": {
        "BITBUCKET_URL": "https://bitbucket.example.com",
        "BITBUCKET_TOKEN": "YOUR_TOKEN",
        "BITBUCKET_ALLOWED_REPOS": "PROJ/*",
        "BITBUCKET_TIER": "read"
      }
    }
  }
}
```

This file then holds your token: keep it out of git and readable only by you.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## 🧑‍💻 Usage

Ask in plain language, or paste a PR, repo or clone URL. The skill tells Claude which tools to call:

- *"Review https://bitbucket.example.com/projects/PROJ/repos/app/pull-requests/252"*
- *"Which PRs am I reviewing?"*
- *"Can PR 252 merge? What blocks it?"*
- *"Wait for the builds on PR 252 and tell me the result"*
- *"Post your findings as inline comments and mark it needs work"* (tier `write`)
- *"Fix the open review comments on my PR, then resolve them"* (tier `write`)
- *"Merge PR 252"* (tier `danger`; you confirm in a dialog)

A typical review gives what the PR does, real problems with file and line, open questions, and whether it can merge.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## 🛠️ Tools

| Tool | Tier | What it does |
|---|---|---|
| `whoami` | read | Token user, Bitbucket version, tier, repo globs (connection check) |
| `repo_list` | read | Repos the allowlist lets through, by project or name |
| `branch_list` | read | Branches, most recently changed first, with head commit |
| `file_get` | read | A file at a branch, tag or commit |
| `pr_list` | read | PRs of a repo by state, or your dashboard (reviewer, author, participant) |
| `pr_get` | read | One PR: branches, head commit, reviewers and status, task counts |
| `pr_diff` | read | Diff with line numbers; all files within budget, or one file |
| `pr_comments` | read | Open threads and tasks with replies, anchors and an outdated flag |
| `pr_review_bundle` | read | PR + files + diffs + open threads + CI + readiness, in one call |
| `pr_readiness` | read | `ready` and plain-language blockers from merge checks, reviews, tasks and builds |
| `ci_status` | read | Build statuses of the PR head; failed builds carry their URL in `next` |
| `pr_watch` | read | Server-side wait until builds finish, the PR can merge, or it closes |
| `pr_comment` | write | General, file, inline, reply or task; anchor checked against the diff; never posted twice; secrets refused |
| `pr_create` | write | Open a PR; returns the existing open PR for the same branches |
| `pr_update` | write | Title, description, add or remove reviewers |
| `pr_thread_resolve` | write | Resolve or reopen a task or comment thread |
| `pr_review_status` | write | `needs_work` (request changes) or clear your status |
| `pr_approve` | danger | Approve after confirmation; needs the reviewed head commit; never the token user's own PR |
| `pr_merge` | danger | Merge after confirmation; needs the head commit; refused while merge checks veto |
| `pr_decline` | danger | Decline after confirmation |

A repo is `PROJECT/repo` (`~user/repo` for personal repos) or a pasted Bitbucket URL: browse, PR (which also gives the PR id) or clone URL.

Every tool returns structured JSON. Errors come back as tool errors the model can read: `{code, message, hint, retryable}` with codes `CONFIG`, `USAGE`, `POLICY_DENIED`, `NEEDS_CONFIRMATION`, `NOT_FOUND`, `UNAUTHORIZED`, `FORBIDDEN`, `CONFLICT`, `UPSTREAM`, `CANCELLED`.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## 🔐 Permissions

Seven checks stand between the model and a change in Bitbucket:

1. **Tier.** Tools above `BITBUCKET_TIER` are not registered, so the model never sees them.
2. **Allowlist.** `BITBUCKET_ALLOWED_REPOS` is required and checked before any request leaves the process.
3. **Single-repo lock.** With `BITBUCKET_SINGLE_REPO=1` the session stays on the first repo it touches, which blocks cross-repo leaks driven by injected PR text.
4. **Untrusted text.** Titles, descriptions, comments, diffs and files are cleaned of ANSI codes and zero-width, bidi and tag characters, and labelled as data.
5. **Outbound secret scan.** Comments, PR text and merge messages that carry credentials (private keys, cloud and Git tokens, the server's own token) are refused.
6. **Confirmation.** Approve, merge and decline ask the person in a dialog, even when the model passes `confirm=true`. Without dialog support they return `NEEDS_CONFIRMATION` with the plan; `confirm=true` works only after the person agreed. A broken dialog fails closed.
7. **Head check.** The plan is fixed to the PR's head commit and checked again just before the request; if new commits arrived, the call is refused. Every write and danger operation goes to the audit log.

The server negotiates MCP protocol 2025-11-25 at most, because rmcp does not send server-to-client requests (elicitation) on 2026-07-28.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## 🔧 Development

### Run from a clone

```sh
git clone https://github.com/phuquocchamp/bitbucket-mcp.git && cd bitbucket-mcp
cargo build --release
BITBUCKET_MCP_BIN=$PWD/target/release/bitbucket-mcp claude --plugin-dir .   # load this checkout as the plugin
```

`--plugin-dir .` loads the server and skill from this folder for one session.

### Test

```sh
cargo test --workspace                          # unit + mock-HTTP tests
python3 scripts/mcp_smoke.py                    # handshake + tool list per tier, no Bitbucket needed
python3 scripts/elicit_test.py                  # pr_merge confirmation round trip against a stub Bitbucket
target/release/bitbucket-mcp --check            # live: your BITBUCKET_* settings and token
claude plugin validate .                        # plugin and marketplace manifests
```

### Release

1. Set the same version in `Cargo.toml` (`[workspace.package]`) and `.claude-plugin/plugin.json`, add the changes to `CHANGELOG.md`, and commit.
2. Tag and push: `git tag v0.2.0 && git push origin v0.2.0`.
3. [`release.yml`](.github/workflows/release.yml) checks that the versions match the tag, runs the tests, builds every target, and publishes `bitbucket-mcp-<target>[.exe]` with a `.sha256` for each.

Users get the new binary when they update the plugin. Push the tag before they update: until the release exists, the launcher falls back to `bitbucket-mcp` on `PATH`.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## 🗺️ Roadmap

- [x] Read tools: repos, branches, files, PRs, diffs, comments
- [x] One-call review bundle, merge readiness, CI status, server-side `pr_watch`
- [x] Write tools: anchored comments, tasks, create, update, resolve, review status
- [x] Tiers, repo allowlist, single-repo lock, secret scan, human confirmation for approve, merge and decline
- [x] Claude Code plugin with a one-step install and prebuilt binaries
- [ ] Code Insights reports and annotations
- [ ] Bitbucket Cloud backend
- [ ] Local diffs from a git checkout (`gix`) to save API calls, and symbol-aware hunks (tree-sitter)
- [ ] One-step plugin install on Windows

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## 📬 Contact

Project maintainer: [@phuquocchamp](https://github.com/phuquocchamp)

Project Link: [https://github.com/phuquocchamp/bitbucket-mcp](https://github.com/phuquocchamp/bitbucket-mcp)

<p align="right">(<a href="#readme-top">back to top</a>)</p>
