//! Bitbucket Data Center REST client: auth, error mapping, paging and the raw API types.

use std::time::Duration;

use reqwest::{
    Client, RequestBuilder, Response, StatusCode, Url,
    header::{ACCEPT, CONTENT_TYPE},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    Code, Config, CoreError,
    config::Auth,
    repo::{RepoRef, file_path, seg},
    text::sanitize,
};

const MAYBE_APPLIED: &str =
    "the request may already have been applied; read the PR again before retrying";
const PAGE: usize = 100;

// ------------------------------------------------------------ raw API types

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiUser {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub display_name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct ApiProject {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct Links {
    #[serde(default, rename = "self")]
    pub self_: Vec<Href>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct Href {
    #[serde(default)]
    pub href: String,
}

impl Links {
    pub fn url(&self) -> String {
        self.self_
            .first()
            .map(|h| h.href.clone())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct ApiRepo {
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub project: ApiProject,
    #[serde(default)]
    pub public: bool,
    #[serde(default)]
    pub links: Links,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiRef {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub display_id: String,
    #[serde(default)]
    pub latest_commit: String,
    #[serde(default)]
    pub repository: ApiRepo,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct ApiParticipant {
    #[serde(default)]
    pub user: ApiUser,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub approved: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiPrProps {
    #[serde(default)]
    pub open_task_count: u64,
    #[serde(default)]
    pub resolved_task_count: u64,
    #[serde(default)]
    pub comment_count: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiPr {
    pub id: u64,
    #[serde(default)]
    pub version: i64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub created_date: i64,
    #[serde(default)]
    pub updated_date: i64,
    #[serde(default)]
    pub from_ref: ApiRef,
    #[serde(default)]
    pub to_ref: ApiRef,
    #[serde(default)]
    pub author: ApiParticipant,
    #[serde(default)]
    pub reviewers: Vec<ApiParticipant>,
    #[serde(default)]
    pub properties: ApiPrProps,
    #[serde(default)]
    pub links: Links,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PathObj {
    #[serde(default, rename = "toString")]
    pub to_string: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiChange {
    #[serde(default)]
    pub path: PathObj,
    #[serde(default)]
    pub src_path: Option<PathObj>,
    #[serde(default, rename = "type")]
    pub kind: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct ApiDiffs {
    #[serde(default)]
    pub diffs: Vec<ApiDiff>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct ApiDiff {
    #[serde(default)]
    pub hunks: Vec<ApiHunk>,
    #[serde(default)]
    pub binary: bool,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiHunk {
    #[serde(default)]
    pub source_line: u32,
    #[serde(default)]
    pub source_span: u32,
    #[serde(default)]
    pub destination_line: u32,
    #[serde(default)]
    pub destination_span: u32,
    #[serde(default)]
    pub segments: Vec<ApiSegment>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct ApiSegment {
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub lines: Vec<ApiLine>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct ApiLine {
    #[serde(default)]
    pub source: u32,
    #[serde(default)]
    pub destination: u32,
    #[serde(default)]
    pub line: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiComment {
    pub id: u64,
    #[serde(default)]
    pub version: i64,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub author: ApiUser,
    #[serde(default)]
    pub created_date: i64,
    #[serde(default)]
    pub severity: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub thread_resolved: bool,
    #[serde(default)]
    pub comments: Vec<ApiComment>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiAnchor {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub line_type: Option<String>,
    #[serde(default)]
    pub orphaned: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiActivity {
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub comment_action: String,
    #[serde(default)]
    pub comment: Option<ApiComment>,
    #[serde(default)]
    pub comment_anchor: Option<ApiAnchor>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiVeto {
    #[serde(default)]
    pub summary_message: String,
    #[serde(default)]
    pub detailed_message: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiMergeCheck {
    #[serde(default)]
    pub can_merge: bool,
    #[serde(default)]
    pub conflicted: bool,
    #[serde(default)]
    pub vetoes: Vec<ApiVeto>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiBuild {
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub date_added: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiBranch {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub display_id: String,
    #[serde(default)]
    pub latest_commit: String,
    #[serde(default)]
    pub is_default: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Paged<T> {
    #[serde(default = "Vec::new")]
    values: Vec<T>,
    #[serde(default = "yes")]
    is_last_page: bool,
    #[serde(default)]
    next_page_start: Option<usize>,
}

fn yes() -> bool {
    true
}

// ------------------------------------------------------------ client

#[derive(Debug)]
pub(crate) struct DcClient {
    http: Client,
    base: String,
    auth: Auth,
    timeout: Duration,
}

impl DcClient {
    pub fn new(cfg: &Config) -> Result<Self, CoreError> {
        let mut b = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .user_agent(concat!("bitbucket-mcp/", env!("CARGO_PKG_VERSION")));
        if let Some(p) = &cfg.ca_bundle {
            let pem = std::fs::read(p).map_err(|e| {
                CoreError::config(format!(
                    "cannot read BITBUCKET_CA_BUNDLE {}: {e}",
                    p.display()
                ))
            })?;
            for cert in reqwest::Certificate::from_pem_bundle(&pem)
                .map_err(|e| CoreError::config(format!("invalid BITBUCKET_CA_BUNDLE: {e}")))?
            {
                b = b.add_root_certificate(cert);
            }
        }
        Ok(Self {
            http: b
                .build()
                .map_err(|e| CoreError::config(format!("cannot build HTTP client: {e}")))?,
            base: cfg.base_url.as_str().trim_end_matches('/').to_owned(),
            auth: cfg.auth.clone(),
            timeout: cfg.timeout,
        })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    fn url(&self, path: &str, query: &[(&str, String)]) -> Result<Url, CoreError> {
        let mut u = Url::parse(&format!("{}{path}", self.base))
            .map_err(|e| CoreError::usage(format!("invalid request URL: {e}")))?;
        if !query.is_empty() {
            u.query_pairs_mut()
                .extend_pairs(query.iter().map(|(k, v)| (*k, v.as_str())));
        }
        Ok(u)
    }

    fn authed(&self, rb: RequestBuilder) -> RequestBuilder {
        match &self.auth {
            Auth::Bearer(t) => rb.bearer_auth(t.expose()),
            Auth::Basic { user, password } => rb.basic_auth(user, Some(password.expose())),
        }
    }

    async fn send(&self, rb: RequestBuilder, what: &str) -> Result<Response, CoreError> {
        let resp = self
            .authed(rb)
            .timeout(self.timeout)
            .send()
            .await
            .map_err(|e| transport(what, &e))?;
        tracing::debug!(what, status = resp.status().as_u16(), "bitbucket request");
        if resp.status().is_client_error() || resp.status().is_server_error() {
            return Err(status_error(resp, what).await);
        }
        Ok(resp)
    }

    pub async fn get_resp(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<Response, CoreError> {
        let what = format!("GET {path}");
        self.send(
            self.http
                .get(self.url(path, query)?)
                .header(ACCEPT, "application/json"),
            &what,
        )
        .await
    }

    pub async fn get_json<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, CoreError> {
        let what = format!("GET {path}");
        let resp = self.get_resp(path, query).await?;
        let bytes = resp.bytes().await.map_err(|e| transport(&what, &e))?;
        serde_json::from_slice(&bytes).map_err(|e| {
            CoreError::upstream(format!(
                "{what}: unexpected response (not Bitbucket JSON): {e}"
            ))
            .hint("check BITBUCKET_URL; a login or proxy page may have been returned")
        })
    }

    /// Reads pages until `limit` items or the last page. Returns items and whether more existed.
    pub async fn paged<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
        limit: usize,
    ) -> Result<(Vec<T>, bool), CoreError> {
        let mut out = Vec::new();
        let mut start = 0usize;
        loop {
            let mut q = query.to_vec();
            q.push(("start", start.to_string()));
            q.push(("limit", PAGE.min(limit - out.len()).max(1).to_string()));
            let page: Paged<T> = self.get_json(path, &q).await?;
            out.extend(page.values);
            if out.len() >= limit {
                let more = !page.is_last_page;
                out.truncate(limit);
                return Ok((out, more));
            }
            match (page.is_last_page, page.next_page_start) {
                (false, Some(n)) if n > start => start = n,
                _ => return Ok((out, false)),
            }
        }
    }

    /// Text body, cut at `max_bytes`.
    pub async fn get_text(
        &self,
        path: &str,
        query: &[(&str, String)],
        max_bytes: usize,
    ) -> Result<(String, bool), CoreError> {
        let what = format!("GET {path}");
        let mut resp = self
            .send(self.http.get(self.url(path, query)?), &what)
            .await?;
        let mut buf: Vec<u8> = Vec::new();
        let mut cut = false;
        while let Some(chunk) = resp.chunk().await.map_err(|e| transport(&what, &e))? {
            let room = max_bytes.saturating_sub(buf.len());
            if chunk.len() > room {
                buf.extend_from_slice(&chunk[..room]);
                cut = true;
                break;
            }
            buf.extend_from_slice(&chunk);
        }
        Ok((String::from_utf8_lossy(&buf).into_owned(), cut))
    }

    /// POST or PUT JSON. With `idempotent=false`, a failure after the request
    /// may have reached Bitbucket is not retryable.
    pub async fn send_json<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        query: &[(&str, String)],
        body: &Value,
        idempotent: bool,
    ) -> Result<T, CoreError> {
        let what = format!("{method} {path}");
        let url = self.url(path, query)?;
        let rb = match method {
            "PUT" => self.http.put(url),
            "DELETE" => self.http.delete(url),
            _ => self.http.post(url),
        }
        .header(ACCEPT, "application/json")
        .header(CONTENT_TYPE, "application/json")
        // Bitbucket's XSRF check for non-browser clients.
        .header("X-Atlassian-Token", "no-check")
        .json(body);
        let resp = self.send(rb, &what).await.map_err(|e| {
            if idempotent || !e.retryable {
                e
            } else {
                e.retryable(false).hint(MAYBE_APPLIED)
            }
        })?;
        let bytes = resp.bytes().await.map_err(|e| transport(&what, &e))?;
        let bytes = if bytes.is_empty() {
            &b"null"[..]
        } else {
            &bytes[..]
        };
        serde_json::from_slice(bytes)
            .map_err(|e| CoreError::upstream(format!("{what}: unexpected response: {e}")))
    }

    // ------------------------------------------------------------ API

    /// (user name from X-AUSERNAME, version)
    pub async fn whoami(&self) -> Result<(String, String), CoreError> {
        #[derive(Deserialize)]
        struct Props {
            #[serde(default)]
            version: String,
        }
        let path = "/rest/api/latest/application-properties";
        let resp = self.get_resp(path, &[]).await?;
        let user = resp
            .headers()
            .get("X-AUSERNAME")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned();
        let props: Props = resp
            .json()
            .await
            .map_err(|e| CoreError::upstream(format!("GET {path}: {e}")))?;
        if user.is_empty() {
            return Err(CoreError::new(Code::Unauthorized, "Bitbucket did not identify the token's user (no X-AUSERNAME)")
                .hint("the token may be a project or repository token, or anonymous access answered; use a personal HTTP access token"));
        }
        Ok((user, props.version))
    }

    pub async fn user(&self, name: &str) -> Result<ApiUser, CoreError> {
        self.get_json(&format!("/rest/api/latest/users/{}", seg(name)), &[])
            .await
    }

    pub async fn repos(
        &self,
        project: Option<&str>,
        query: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<ApiRepo>, bool), CoreError> {
        let mut q = vec![];
        if let Some(n) = query {
            q.push(("name", n.to_owned()));
        }
        match project {
            Some(p) => {
                self.paged(
                    &format!("/rest/api/latest/projects/{}/repos", seg(p)),
                    &q,
                    limit,
                )
                .await
            }
            None => self.paged("/rest/api/latest/repos", &q, limit).await,
        }
    }

    pub async fn branches(
        &self,
        r: &RepoRef,
        filter: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<ApiBranch>, bool), CoreError> {
        let mut q = vec![("orderBy", "MODIFICATION".to_owned())];
        if let Some(f) = filter {
            q.push(("filterText", f.to_owned()));
        }
        self.paged(&format!("{}/branches", r.api()), &q, limit)
            .await
    }

    pub async fn default_branch(&self, r: &RepoRef) -> Result<ApiBranch, CoreError> {
        match self
            .get_json(&format!("{}/default-branch", r.api()), &[])
            .await
        {
            Err(e) if e.is(Code::NotFound) => {
                self.get_json(&format!("{}/branches/default", r.api()), &[])
                    .await
            }
            other => other,
        }
    }

    pub async fn raw_file(
        &self,
        r: &RepoRef,
        path: &str,
        at: Option<&str>,
        max_bytes: usize,
    ) -> Result<(String, bool), CoreError> {
        let q: Vec<(&str, String)> = at.map(|a| ("at", a.to_owned())).into_iter().collect();
        self.get_text(
            &format!("{}/raw/{}", r.api(), file_path(path)),
            &q,
            max_bytes,
        )
        .await
        .map_err(|e| {
            e.hint_if_none(
                Code::NotFound,
                "the file or ref does not exist; check the path and `at`",
            )
        })
    }

    pub async fn prs(
        &self,
        r: &RepoRef,
        state: &str,
        extra: &[(&str, String)],
        limit: usize,
    ) -> Result<(Vec<ApiPr>, bool), CoreError> {
        let mut q = vec![("state", state.to_owned()), ("order", "NEWEST".to_owned())];
        q.extend_from_slice(extra);
        self.paged(&format!("{}/pull-requests", r.api()), &q, limit)
            .await
    }

    pub async fn dashboard_prs(
        &self,
        state: &str,
        role: &str,
        limit: usize,
    ) -> Result<(Vec<ApiPr>, bool), CoreError> {
        let q = vec![
            ("state", state.to_owned()),
            ("role", role.to_owned()),
            ("order", "NEWEST".to_owned()),
        ];
        self.paged("/rest/api/latest/dashboard/pull-requests", &q, limit)
            .await
    }

    fn pr_path(r: &RepoRef, id: u64) -> String {
        format!("{}/pull-requests/{id}", r.api())
    }

    pub async fn pr(&self, r: &RepoRef, id: u64) -> Result<ApiPr, CoreError> {
        self.get_json(&Self::pr_path(r, id), &[])
            .await
            .map_err(|e| {
                e.hint_if_none(
                    Code::NotFound,
                    "no such pull request in this repository; pr_list shows open ones",
                )
            })
    }

    pub async fn changes(&self, r: &RepoRef, id: u64) -> Result<(Vec<ApiChange>, bool), CoreError> {
        self.paged(&format!("{}/changes", Self::pr_path(r, id)), &[], 1000)
            .await
    }

    pub async fn diff(
        &self,
        r: &RepoRef,
        id: u64,
        path: &str,
        context: u32,
    ) -> Result<ApiDiffs, CoreError> {
        self.get_json(
            &format!("{}/diff/{}", Self::pr_path(r, id), file_path(path)),
            &[
                ("contextLines", context.to_string()),
                ("withComments", "false".to_owned()),
            ],
        )
        .await
    }

    pub async fn activities(&self, r: &RepoRef, id: u64) -> Result<Vec<ApiActivity>, CoreError> {
        Ok(self
            .paged(&format!("{}/activities", Self::pr_path(r, id)), &[], 2000)
            .await?
            .0)
    }

    pub async fn merge_check(&self, r: &RepoRef, id: u64) -> Result<ApiMergeCheck, CoreError> {
        self.get_json(&format!("{}/merge", Self::pr_path(r, id)), &[])
            .await
    }

    /// All build statuses of a commit. The repo-scoped `/commits/{id}/builds`
    /// of newer versions needs a build key, so the list comes from build-status.
    pub async fn builds(&self, commit: &str) -> Result<Vec<ApiBuild>, CoreError> {
        Ok(self
            .paged(
                &format!("/rest/build-status/latest/commits/{}", seg(commit)),
                &[],
                200,
            )
            .await?
            .0)
    }

    pub async fn post_comment(
        &self,
        r: &RepoRef,
        id: u64,
        body: &Value,
    ) -> Result<ApiComment, CoreError> {
        self.send_json(
            "POST",
            &format!("{}/comments", Self::pr_path(r, id)),
            &[],
            body,
            false,
        )
        .await
    }

    pub async fn create_pr(&self, r: &RepoRef, body: &Value) -> Result<ApiPr, CoreError> {
        self.send_json(
            "POST",
            &format!("{}/pull-requests", r.api()),
            &[],
            body,
            false,
        )
        .await
    }

    pub async fn set_status(
        &self,
        r: &RepoRef,
        id: u64,
        user_slug: &str,
        status: &str,
    ) -> Result<Value, CoreError> {
        let body = serde_json::json!({"user": {"name": user_slug}, "status": status});
        self.send_json(
            "PUT",
            &format!("{}/participants/{}", Self::pr_path(r, id), seg(user_slug)),
            &[],
            &body,
            true,
        )
        .await
    }

    pub async fn comment(&self, r: &RepoRef, id: u64, cid: u64) -> Result<ApiComment, CoreError> {
        self.get_json(&format!("{}/comments/{cid}", Self::pr_path(r, id)), &[])
            .await
            .map_err(|e| {
                e.hint_if_none(
                    Code::NotFound,
                    "no such comment on this PR; pr_comments lists ids",
                )
            })
    }

    pub async fn update_comment(
        &self,
        r: &RepoRef,
        id: u64,
        cid: u64,
        body: &Value,
    ) -> Result<ApiComment, CoreError> {
        self.send_json(
            "PUT",
            &format!("{}/comments/{cid}", Self::pr_path(r, id)),
            &[],
            body,
            true,
        )
        .await
    }

    pub async fn update_pr(&self, r: &RepoRef, id: u64, body: &Value) -> Result<ApiPr, CoreError> {
        self.send_json("PUT", &Self::pr_path(r, id), &[], body, true)
            .await
    }

    pub async fn approve(&self, r: &RepoRef, id: u64, user_slug: &str) -> Result<Value, CoreError> {
        let body = serde_json::json!({"user": {"name": user_slug}, "approved": true, "status": "APPROVED"});
        self.send_json(
            "PUT",
            &format!("{}/participants/{}", Self::pr_path(r, id), seg(user_slug)),
            &[],
            &body,
            true,
        )
        .await
    }

    pub async fn merge(
        &self,
        r: &RepoRef,
        id: u64,
        version: i64,
        body: &Value,
    ) -> Result<ApiPr, CoreError> {
        self.send_json(
            "POST",
            &format!("{}/merge", Self::pr_path(r, id)),
            &[("version", version.to_string())],
            body,
            false,
        )
        .await
    }

    pub async fn decline(&self, r: &RepoRef, id: u64, version: i64) -> Result<ApiPr, CoreError> {
        self.send_json(
            "POST",
            &format!("{}/decline", Self::pr_path(r, id)),
            &[("version", version.to_string())],
            &serde_json::json!({}),
            false,
        )
        .await
    }
}

fn transport(what: &str, e: &reqwest::Error) -> CoreError {
    if e.is_timeout() {
        CoreError::upstream(format!("{what}: request timed out")).retryable(true)
    } else {
        CoreError::upstream(format!("{what}: {e}"))
            .retryable(true)
            .hint("check BITBUCKET_URL, VPN, and BITBUCKET_CA_BUNDLE for an internal CA")
    }
}

/// Maps a status to a code and keeps Bitbucket's first error message (sanitised, short).
async fn status_error(resp: Response, what: &str) -> CoreError {
    #[derive(Deserialize, Default)]
    struct Errs {
        #[serde(default)]
        errors: Vec<ErrItem>,
    }
    #[derive(Deserialize, Default)]
    #[serde(rename_all = "camelCase")]
    struct ErrItem {
        #[serde(default)]
        message: String,
        #[serde(default)]
        exception_name: String,
        #[serde(default)]
        vetoes: Vec<ApiVeto>,
    }
    let status = resp.status();
    let body: Errs = resp.json().await.unwrap_or_default();
    let first = body.errors.first();
    let detail = first
        .map(|e| sanitize(&e.message).chars().take(400).collect::<String>())
        .filter(|m| !m.is_empty());
    let vetoes: Vec<String> = body
        .errors
        .iter()
        .flat_map(|e| e.vetoes.iter().map(|v| v.summary_message.clone()))
        .collect();
    let msg = match &detail {
        Some(d) => format!("{what}: HTTP {status}: {d}"),
        None => format!("{what}: HTTP {status}"),
    };
    let exception = first.map(|e| e.exception_name.as_str()).unwrap_or("");
    let e = match status {
        StatusCode::UNAUTHORIZED => CoreError::new(Code::Unauthorized, msg)
            .hint("BITBUCKET_TOKEN was rejected or expired; create a new HTTP access token (avatar > Manage account > HTTP access tokens)"),
        StatusCode::FORBIDDEN => CoreError::new(Code::Forbidden, msg)
            .hint("the token lacks the permission (repository read/write, or project admin) for this action"),
        StatusCode::NOT_FOUND => CoreError::not_found(msg),
        StatusCode::CONFLICT => {
            let hint = if exception.contains("OutOfDate") || exception.contains("Version") {
                "the PR changed since it was read (stale version); read it again, re-check, then retry"
            } else {
                "Bitbucket refused the change in its current state; read the PR and pr_readiness"
            };
            CoreError::new(Code::Conflict, msg).hint(hint)
        }
        StatusCode::TOO_MANY_REQUESTS => CoreError::upstream(msg)
            .retryable(true)
            .hint("rate limited by Bitbucket; wait before retrying"),
        s if s.is_server_error() => CoreError::upstream(msg).retryable(true),
        _ => CoreError::usage(msg),
    };
    if vetoes.is_empty() {
        e
    } else {
        e.details(serde_json::json!({ "vetoes": vetoes }))
    }
}
