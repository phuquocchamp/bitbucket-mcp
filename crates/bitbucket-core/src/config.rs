//! Configuration from environment variables, read once at start-up.

use std::{fmt, path::PathBuf, time::Duration};

use reqwest::Url;

use crate::{CoreError, guard::Tier};

pub const ENV_URL: &str = "BITBUCKET_URL";
pub const ENV_FLAVOR: &str = "BITBUCKET_FLAVOR";
pub const ENV_TOKEN: &str = "BITBUCKET_TOKEN";
pub const ENV_USERNAME: &str = "BITBUCKET_USERNAME";
pub const ENV_PASSWORD: &str = "BITBUCKET_PASSWORD";
pub const ENV_TIER: &str = "BITBUCKET_TIER";
pub const ENV_ALLOWED_REPOS: &str = "BITBUCKET_ALLOWED_REPOS";
pub const ENV_SINGLE_REPO: &str = "BITBUCKET_SINGLE_REPO";
pub const ENV_MAX_OUTPUT: &str = "BITBUCKET_MAX_OUTPUT_CHARS";
pub const ENV_DIFF_MAX_LINES: &str = "BITBUCKET_DIFF_MAX_LINES_PER_FILE";
pub const ENV_DIFF_EXCLUDE: &str = "BITBUCKET_DIFF_EXCLUDE";
pub const ENV_TIMEOUT: &str = "BITBUCKET_TIMEOUT_SECS";
pub const ENV_WATCH_MAX: &str = "BITBUCKET_WATCH_MAX_SECS";
pub const ENV_AUDIT_FILE: &str = "BITBUCKET_AUDIT_FILE";
pub const ENV_CA_BUNDLE: &str = "BITBUCKET_CA_BUNDLE";

const DEFAULT_TIMEOUT_SECS: u64 = 30;
const DEFAULT_WATCH_MAX_SECS: u64 = 1800;
/// Claude Code moves tool results over 50,000 chars to a file; stay below it.
const DEFAULT_MAX_OUTPUT: usize = 48_000;
const MAX_OUTPUT_CEILING: usize = 65_536;
const DEFAULT_DIFF_MAX_LINES: usize = 400;
const DEFAULT_DIFF_EXCLUDE: &str = "**/*.lock,**/package-lock.json,**/pnpm-lock.yaml,**/go.sum,**/vendor/**,**/node_modules/**,**/*.min.js,**/*.min.css,**/*.svg";

/// A value that must never appear in logs or debug output.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// How requests authenticate.
#[derive(Debug, Clone)]
pub enum Auth {
    /// HTTP access token (personal, project or repository), sent as Bearer.
    Bearer(Secret),
    /// Username and password or personal token, sent as Basic.
    Basic { user: String, password: Secret },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    DataCenter,
    Cloud,
}

#[derive(Debug, Clone)]
pub struct Config {
    /// Instance root without trailing slash, context path kept: `https://host/bitbucket`.
    pub base_url: Url,
    pub auth: Auth,
    pub tier: Tier,
    /// Repo globs `PROJECT/repo`; a leading `!` makes a deny glob.
    pub allow_repos: Vec<String>,
    pub deny_repos: Vec<String>,
    pub single_repo: bool,
    pub max_output: usize,
    pub diff_max_lines: usize,
    pub diff_exclude: Vec<String>,
    pub timeout: Duration,
    pub watch_max: Duration,
    pub audit_file: Option<PathBuf>,
    pub ca_bundle: Option<PathBuf>,
}

impl Config {
    pub fn from_env() -> Result<Self, CoreError> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// Reads the configuration through `lookup` (used by tests).
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, CoreError> {
        let get = |k: &str| {
            lookup(k)
                .map(|v| v.trim().to_owned())
                // Claude Code passes `${VAR}` through literally when VAR is unset.
                .filter(|v| !v.is_empty() && !is_unexpanded(v))
        };
        let missing = |k: &str| CoreError::config(format!("{k} is not set or empty"));

        let base_url = parse_base_url(&get(ENV_URL).ok_or_else(|| missing(ENV_URL))?)?;
        let flavor = match get(ENV_FLAVOR).map(|v| v.to_ascii_lowercase()) {
            None if base_url.host_str() == Some("api.bitbucket.org")
                || base_url.host_str() == Some("bitbucket.org") =>
            {
                Flavor::Cloud
            }
            None => Flavor::DataCenter,
            Some(v) if v == "dc" || v == "server" || v == "datacenter" => Flavor::DataCenter,
            Some(v) if v == "cloud" => Flavor::Cloud,
            Some(v) => {
                return Err(CoreError::config(format!(
                    "{ENV_FLAVOR} must be dc or cloud, got '{v}'"
                )));
            }
        };
        if flavor == Flavor::Cloud {
            return Err(CoreError::config(
                "Bitbucket Cloud is not supported yet; this build serves Bitbucket Data Center",
            )
            .hint(format!("set {ENV_URL} to your Data Center instance root")));
        }

        let auth = match (get(ENV_TOKEN), get(ENV_USERNAME), get(ENV_PASSWORD)) {
            (Some(_), Some(_), _) | (Some(_), _, Some(_)) => {
                return Err(CoreError::config(format!(
                    "set either {ENV_TOKEN} or {ENV_USERNAME} + {ENV_PASSWORD}, not both"
                )));
            }
            (Some(t), None, None) => Auth::Bearer(Secret::new(t)),
            (None, Some(user), Some(p)) => Auth::Basic {
                user,
                password: Secret::new(p),
            },
            (None, Some(_), None) => return Err(missing(ENV_PASSWORD)),
            (None, None, Some(_)) => return Err(missing(ENV_USERNAME)),
            (None, None, None) => {
                return Err(CoreError::config(format!(
                    "{ENV_TOKEN} is not set (or set {ENV_USERNAME} + {ENV_PASSWORD})"
                ))
                .hint("create a personal HTTP access token: avatar > Manage account > HTTP access tokens"));
            }
        };

        let tier = match get(ENV_TIER) {
            None => Tier::Read,
            Some(v) => v.parse().map_err(|_| {
                CoreError::config(format!(
                    "{ENV_TIER} must be read, write or danger, got '{v}'"
                ))
            })?,
        };

        let raw_repos = get(ENV_ALLOWED_REPOS).ok_or_else(|| {
            missing(ENV_ALLOWED_REPOS)
                .hint("list the repos the agent may reach, e.g. \"PROJ/*\" or \"PROJ/*,!PROJ/infra\"; \"*/*\" allows all")
        })?;
        let (allow_repos, deny_repos) = split_globs(&raw_repos);
        if allow_repos.is_empty() {
            return Err(CoreError::config(format!(
                "{ENV_ALLOWED_REPOS} has no allow glob (only ! deny globs)"
            )));
        }
        for g in allow_repos.iter().chain(&deny_repos) {
            if g.split('/').count() != 2 && g != "**" {
                return Err(CoreError::config(format!(
                    "{ENV_ALLOWED_REPOS}: '{g}' must look like PROJECT/repo (globs * and ? allowed)"
                )));
            }
        }

        let max_output = parse_num(get(ENV_MAX_OUTPUT), ENV_MAX_OUTPUT, DEFAULT_MAX_OUTPUT)?;
        if max_output > MAX_OUTPUT_CEILING {
            return Err(CoreError::config(format!(
                "{ENV_MAX_OUTPUT} must be at most {MAX_OUTPUT_CEILING}"
            )));
        }

        Ok(Self {
            base_url,
            auth,
            tier,
            allow_repos,
            deny_repos,
            single_repo: matches!(get(ENV_SINGLE_REPO).as_deref(), Some("1" | "true" | "yes")),
            max_output,
            diff_max_lines: parse_num(
                get(ENV_DIFF_MAX_LINES),
                ENV_DIFF_MAX_LINES,
                DEFAULT_DIFF_MAX_LINES,
            )?,
            diff_exclude: get(ENV_DIFF_EXCLUDE)
                .unwrap_or_else(|| DEFAULT_DIFF_EXCLUDE.to_owned())
                .split(',')
                .map(|g| g.trim().to_owned())
                .filter(|g| !g.is_empty())
                .collect(),
            timeout: Duration::from_secs(parse_num(
                get(ENV_TIMEOUT),
                ENV_TIMEOUT,
                DEFAULT_TIMEOUT_SECS,
            )?),
            watch_max: Duration::from_secs(parse_num(
                get(ENV_WATCH_MAX),
                ENV_WATCH_MAX,
                DEFAULT_WATCH_MAX_SECS,
            )?),
            audit_file: get(ENV_AUDIT_FILE).map(PathBuf::from),
            ca_bundle: get(ENV_CA_BUNDLE).map(PathBuf::from),
        })
    }

    /// The user name from Basic auth, if any.
    pub fn basic_user(&self) -> Option<&str> {
        match &self.auth {
            Auth::Basic { user, .. } => Some(user),
            Auth::Bearer(_) => None,
        }
    }
}

fn split_globs(raw: &str) -> (Vec<String>, Vec<String>) {
    let (mut allow, mut deny) = (Vec::new(), Vec::new());
    for g in raw.split(',') {
        let g = g.trim().trim_matches('/');
        match g.strip_prefix('!') {
            _ if g.is_empty() => {}
            Some(d) => deny.push(d.trim().trim_matches('/').to_owned()),
            None if g == "*" => allow.push("*/*".to_owned()),
            None => allow.push(g.to_owned()),
        }
    }
    (allow, deny)
}

fn is_unexpanded(v: &str) -> bool {
    v.starts_with("${") && v.ends_with('}')
}

fn parse_num<T: std::str::FromStr + PartialOrd + From<u8>>(
    raw: Option<String>,
    key: &str,
    default: T,
) -> Result<T, CoreError> {
    match raw {
        None => Ok(default),
        Some(v) => match v.parse::<T>() {
            Ok(n) if n > T::from(0) => Ok(n),
            _ => Err(CoreError::config(format!(
                "{key} must be a positive integer, got '{v}'"
            ))),
        },
    }
}

/// `https` only; plain `http` is allowed for localhost (tests, local instances).
/// A trailing `/rest/...` is cut, so a pasted API URL works too.
fn parse_base_url(raw: &str) -> Result<Url, CoreError> {
    let mut url = Url::parse(raw)
        .map_err(|e| CoreError::config(format!("{ENV_URL} is not a valid URL: {e}")))?;
    let local = matches!(
        url.host_str(),
        Some("localhost" | "127.0.0.1" | "::1" | "[::1]")
    );
    match url.scheme() {
        "https" => {}
        "http" if local => {}
        s => {
            return Err(CoreError::config(format!(
                "{ENV_URL} must use https (got {s})"
            )));
        }
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(CoreError::config(format!(
            "{ENV_URL} must not contain a query or fragment"
        )));
    }
    let mut path = url.path().trim_end_matches('/').to_owned();
    if let Some(i) = path.find("/rest/") {
        path.truncate(i);
    } else if path.ends_with("/rest") {
        path.truncate(path.len() - 5);
    }
    url.set_path(&path);
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cfg(pairs: &[(&str, &str)]) -> Result<Config, CoreError> {
        let m: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Config::from_lookup(|k| m.get(k).cloned())
    }

    const OK: [(&str, &str); 3] = [
        (ENV_URL, "https://git.example.com/bitbucket/"),
        (ENV_TOKEN, "secret-token"),
        (ENV_ALLOWED_REPOS, "PROJ/*"),
    ];

    #[test]
    fn defaults_and_normalisation() {
        let c = cfg(&OK).unwrap();
        assert_eq!(c.base_url.as_str(), "https://git.example.com/bitbucket");
        assert_eq!(c.tier, Tier::Read);
        assert_eq!(c.allow_repos, ["PROJ/*"]);
        assert_eq!(c.max_output, 48_000);
        assert!(matches!(c.auth, Auth::Bearer(_)));
        assert!(!c.single_repo);
    }

    #[test]
    fn api_suffix_is_cut() {
        let mut p = OK.to_vec();
        p[0] = (ENV_URL, "https://git.example.com/rest/api/latest");
        assert_eq!(
            cfg(&p).unwrap().base_url.as_str(),
            "https://git.example.com/"
        );
    }

    #[test]
    fn token_is_redacted() {
        let dbg = format!("{:?}", cfg(&OK).unwrap());
        assert!(
            !dbg.contains("secret-token") && dbg.contains("***"),
            "{dbg}"
        );
    }

    #[test]
    fn allowed_repos_is_required() {
        let e = cfg(&OK[..2]).unwrap_err().to_string();
        assert!(e.contains(ENV_ALLOWED_REPOS), "{e}");
        let mut p = OK.to_vec();
        p[2] = (ENV_ALLOWED_REPOS, "!PROJ/infra");
        assert!(cfg(&p).is_err());
        p[2] = (ENV_ALLOWED_REPOS, "PROJ");
        assert!(cfg(&p).is_err());
        p[2] = (ENV_ALLOWED_REPOS, "*");
        assert_eq!(cfg(&p).unwrap().allow_repos, ["*/*"]);
    }

    #[test]
    fn auth_choices() {
        let mut p = OK.to_vec();
        p.push((ENV_USERNAME, "jane"));
        assert!(cfg(&p).is_err(), "token and username together");
        p.remove(1);
        assert!(cfg(&p).unwrap_err().to_string().contains(ENV_PASSWORD));
        p.push((ENV_PASSWORD, "pw"));
        assert_eq!(cfg(&p).unwrap().basic_user(), Some("jane"));
        let none = [OK[0], OK[2]];
        assert!(cfg(&none).unwrap_err().to_string().contains(ENV_TOKEN));
    }

    #[test]
    fn cloud_is_refused_for_now() {
        let mut p = OK.to_vec();
        p[0] = (ENV_URL, "https://api.bitbucket.org/2.0");
        assert!(cfg(&p).unwrap_err().to_string().contains("Cloud"));
    }

    #[test]
    fn tier_globs_and_http() {
        let mut p = OK.to_vec();
        p.push((ENV_TIER, "Write"));
        p[2] = (ENV_ALLOWED_REPOS, " PROJ/* , !PROJ/infra ,, TEAM/app");
        let c = cfg(&p).unwrap();
        assert_eq!(c.tier, Tier::Write);
        assert_eq!(c.allow_repos, ["PROJ/*", "TEAM/app"]);
        assert_eq!(c.deny_repos, ["PROJ/infra"]);
        p[0] = (ENV_URL, "http://git.example.com");
        assert!(cfg(&p).is_err());
        p[0] = (ENV_URL, "http://localhost:7990");
        assert!(cfg(&p).is_ok());
        p[3] = (ENV_TIER, "admin");
        assert!(cfg(&p).is_err());
    }
}
