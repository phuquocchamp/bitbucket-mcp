//! Repository references: `PROJECT/repo`, `~user/repo`, or a pasted Bitbucket URL
//! (browse, pull request, `/scm/` clone or ssh clone URL).

use reqwest::Url;

use crate::CoreError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRef {
    pub project: String,
    pub slug: String,
}

impl RepoRef {
    pub fn full(&self) -> String {
        format!("{}/{}", self.project, self.slug)
    }

    /// `/rest/api/latest/projects/{key}/repos/{slug}`
    pub fn api(&self) -> String {
        format!(
            "/rest/api/latest/projects/{}/repos/{}",
            seg(&self.project),
            seg(&self.slug)
        )
    }
}

/// Parses a repo input and the PR id a pasted PR URL carries.
/// `base_host` is the configured instance host: URLs of other hosts are refused.
pub fn parse_repo(input: &str, base_host: &str) -> Result<(RepoRef, Option<u64>), CoreError> {
    let s = input.trim();
    if s.is_empty() {
        return Err(CoreError::usage("repo is empty").hint("pass PROJECT/repo"));
    }
    if let Some(rest) = s.strip_prefix("ssh://") {
        // ssh://git@host:7999/proj/repo.git
        let after_at = rest.rsplit_once('@').map_or(rest, |(_, h)| h);
        let (hostport, path) = after_at.split_once('/').unwrap_or((after_at, ""));
        let host = hostport.split(':').next().unwrap_or("");
        same_host(host, base_host, s)?;
        return two_segments(path.trim_end_matches(".git"), s).map(|r| (r, None));
    }
    if s.contains("://") {
        let url = Url::parse(s).map_err(|e| CoreError::usage(format!("invalid URL '{s}': {e}")))?;
        same_host(url.host_str().unwrap_or(""), base_host, s)?;
        let segs: Vec<String> = url
            .path_segments()
            .map(|p| p.map(decode).collect())
            .unwrap_or_default();
        return from_url_segments(&segs, s);
    }
    two_segments(s, s).map(|r| (r, None))
}

fn from_url_segments(segs: &[String], raw: &str) -> Result<(RepoRef, Option<u64>), CoreError> {
    let pos = |name: &str| segs.iter().position(|x| x == name);
    let repo = if let Some(i) =
        pos("projects").filter(|&i| segs.get(i + 2).map(String::as_str) == Some("repos"))
    {
        segs.get(i + 1)
            .zip(segs.get(i + 3))
            .map(|(p, r)| (p.clone(), r.clone(), i + 4))
    } else if let Some(i) =
        pos("users").filter(|&i| segs.get(i + 2).map(String::as_str) == Some("repos"))
    {
        segs.get(i + 1)
            .zip(segs.get(i + 3))
            .map(|(u, r)| (format!("~{u}"), r.clone(), i + 4))
    } else if let Some(i) = pos("scm") {
        segs.get(i + 1)
            .zip(segs.get(i + 2))
            .map(|(p, r)| (p.clone(), r.trim_end_matches(".git").to_owned(), i + 3))
    } else {
        None
    };
    let Some((project, slug, rest)) = repo else {
        return Err(CoreError::usage(format!("cannot find a repository in URL '{raw}'"))
            .hint("paste a URL like https://host/projects/PROJ/repos/app/pull-requests/12, or pass PROJECT/repo"));
    };
    let pr = (segs.get(rest).map(String::as_str) == Some("pull-requests"))
        .then(|| segs.get(rest + 1).and_then(|n| n.parse().ok()))
        .flatten();
    Ok((RepoRef { project, slug }, pr))
}

fn two_segments(s: &str, raw: &str) -> Result<RepoRef, CoreError> {
    let parts: Vec<&str> = s.trim_matches('/').split('/').collect();
    match parts.as_slice() {
        [p, r] if !p.is_empty() && !r.is_empty() => Ok(RepoRef {
            project: (*p).to_owned(),
            slug: (*r).to_owned(),
        }),
        _ => Err(CoreError::usage(format!("'{raw}' is not PROJECT/repo"))
            .hint("use the project key and repo slug, e.g. PROJ/app (repo_list shows them)")),
    }
}

fn same_host(host: &str, base: &str, raw: &str) -> Result<(), CoreError> {
    if host.eq_ignore_ascii_case(base) {
        Ok(())
    } else {
        Err(
            CoreError::usage(format!("'{raw}' belongs to another Bitbucket host"))
                .hint(format!("this server is connected to {base}")),
        )
    }
}

fn decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .into_owned()
}

/// Escapes one path segment.
pub(crate) fn seg(s: &str) -> String {
    use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
    const SEG: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'.')
        .remove(b'_')
        .remove(b'~');
    utf8_percent_encode(s, SEG).to_string()
}

/// Escapes a file path segment by segment, keeping `/`.
pub(crate) fn file_path(p: &str) -> String {
    p.trim_matches('/')
        .split('/')
        .map(seg)
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: &str = "git.example.com";

    fn p(s: &str) -> (String, Option<u64>) {
        let (r, pr) = parse_repo(s, H).unwrap();
        (r.full(), pr)
    }

    #[test]
    fn plain_and_personal() {
        assert_eq!(p("PROJ/app"), ("PROJ/app".into(), None));
        assert_eq!(p("~jane/dots"), ("~jane/dots".into(), None));
        assert!(parse_repo("app", H).is_err());
        assert!(parse_repo("a/b/c", H).is_err());
    }

    #[test]
    fn urls() {
        assert_eq!(
            p("https://git.example.com/bb/projects/PROJ/repos/app/pull-requests/12/overview"),
            ("PROJ/app".into(), Some(12))
        );
        assert_eq!(
            p("https://git.example.com/users/jane/repos/dots/browse"),
            ("~jane/dots".into(), None)
        );
        assert_eq!(
            p("https://git.example.com/scm/proj/app.git"),
            ("proj/app".into(), None)
        );
        assert_eq!(
            p("ssh://git@git.example.com:7999/proj/app.git"),
            ("proj/app".into(), None)
        );
        assert!(parse_repo("https://evil.example.org/projects/P/repos/a", H).is_err());
    }

    #[test]
    fn escaping() {
        assert_eq!(seg("~jane"), "~jane");
        assert_eq!(file_path("/src/a b.rs"), "src/a%20b.rs");
        assert_eq!(
            RepoRef {
                project: "~jane".into(),
                slug: "dots".into()
            }
            .api(),
            "/rest/api/latest/projects/~jane/repos/dots"
        );
    }
}
