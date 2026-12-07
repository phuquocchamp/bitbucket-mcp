//! Text handling: sanitising untrusted text, cutting to budgets, outbound secret scan.

use std::sync::LazyLock;

use regex::Regex;

static ANSI: LazyLock<Regex> = LazyLock::new(|| Regex::new("\x1b\\[[0-9;?]*[ -/]*[@-~]").unwrap());

/// Secret shapes that must never be written to Bitbucket by the agent.
static SECRETS: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    [
        ("private key", r"-----BEGIN (?:[A-Z]+ )?PRIVATE KEY-----"),
        ("AWS access key", r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
        ("GitHub token", r"\bgh[pousr]_[A-Za-z0-9]{36,}\b"),
        ("GitLab token", r"\bglpat-[A-Za-z0-9_\-]{20,}\b"),
        ("Slack token", r"\bxox[abprs]-[A-Za-z0-9-]{10,}\b"),
        ("Atlassian API token", r"\bATATT[A-Za-z0-9_\-=]{20,}\b"),
        (
            "Bitbucket HTTP access token",
            r"\bBBDC-[A-Za-z0-9+/=_\-]{20,}\b",
        ),
        (
            "JWT",
            r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b",
        ),
        (
            "password assignment",
            r#"(?i)\b(?:password|passwd|secret|api[_-]?key)\s*[:=]\s*["'][^"'\s]{8,}["']"#,
        ),
    ]
    .into_iter()
    .map(|(n, r)| (n, Regex::new(r).unwrap()))
    .collect()
});

/// Removes ANSI codes and invisible characters that can hide instructions
/// (zero-width, bidi overrides, tag characters). Keeps newlines and tabs.
pub(crate) fn sanitize(s: &str) -> String {
    let s = ANSI.replace_all(s, "");
    s.chars()
        .filter(|&c| {
            !matches!(c,
                '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
                | '\u{E0000}'..='\u{E007F}')
                && (!c.is_control() || c == '\n' || c == '\t')
        })
        .collect()
}

/// Cuts to at most `max` chars, marking the cut. Returns whether it cut.
pub(crate) fn cut(s: &str, max: usize) -> (String, bool) {
    match s.char_indices().nth(max) {
        Some((i, _)) => (format!("{}\n…[truncated]", &s[..i]), true),
        None => (s.to_owned(), false),
    }
}

/// Names of the secret shapes found in `s`; `own` (the server's token) counts too.
pub(crate) fn find_secrets(s: &str, own: Option<&str>) -> Vec<&'static str> {
    let mut found: Vec<&'static str> = SECRETS
        .iter()
        .filter(|(_, r)| r.is_match(s))
        .map(|(n, _)| *n)
        .collect();
    if own.is_some_and(|t| t.len() >= 8 && s.contains(t)) {
        found.push("this server's own credential");
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizing() {
        let s = "ok\u{200B}\u{202E}hidden\x1b[31m red\x1b[0m\n\tline\u{E0041}";
        assert_eq!(sanitize(s), "okhidden red\n\tline");
    }

    #[test]
    fn cutting() {
        assert_eq!(cut("héllo", 2).0, "hé\n…[truncated]");
        assert_eq!(cut("hi", 2), ("hi".into(), false));
    }

    #[test]
    fn secrets() {
        assert!(find_secrets("key AKIAABCDEFGHIJKLMNOP here", None).contains(&"AWS access key"));
        assert!(find_secrets("-----BEGIN RSA PRIVATE KEY-----", None).contains(&"private key"));
        assert!(find_secrets("password = \"hunter2hunter2\"", None).len() == 1);
        assert!(find_secrets("uses tok-123456789", Some("tok-123456789")).len() == 1);
        assert!(find_secrets("Looks good, ship it", Some("tok-123456789")).is_empty());
    }
}
