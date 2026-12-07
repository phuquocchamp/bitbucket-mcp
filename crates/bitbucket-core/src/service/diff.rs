//! PR diffs: changed files, per-file rendering with line numbers, budgeted fan-out.

use futures_util::{StreamExt, stream};

use crate::{
    Core, CoreError, Tier,
    client::{ApiChange, ApiDiffs},
    guard::glob,
    model::*,
    repo::RepoRef,
    text::sanitize,
};

/// Paths listed in an `omitted` field; the rest are counted.
pub(crate) const MAX_LISTED: usize = 40;

/// Parallel per-file diff requests (Bitbucket rate-limits per user; stay modest).
const DIFF_CONCURRENCY: usize = 6;

/// One rendered line: `OLD NEW M text`.
fn render(d: &ApiDiffs, max_lines: usize) -> (String, usize, bool, bool) {
    let mut out = String::new();
    let (mut n, mut truncated, mut binary) = (0usize, false, false);
    for diff in &d.diffs {
        binary |= diff.binary;
        truncated |= diff.truncated;
        for h in &diff.hunks {
            if n < max_lines {
                out.push_str(&format!(
                    "@@ -{},{} +{},{} @@\n",
                    h.source_line, h.source_span, h.destination_line, h.destination_span
                ));
            }
            for s in &h.segments {
                let (m, old, new) = match s.kind.as_str() {
                    "ADDED" => ('+', false, true),
                    "REMOVED" => ('-', true, false),
                    _ => (' ', true, true),
                };
                for l in &s.lines {
                    n += 1;
                    if n > max_lines {
                        truncated = true;
                        continue;
                    }
                    let o = if old {
                        l.source.to_string()
                    } else {
                        String::new()
                    };
                    let w = if new {
                        l.destination.to_string()
                    } else {
                        String::new()
                    };
                    out.push_str(&format!("{o:>5} {w:>5} {m} {}\n", sanitize(&l.line)));
                }
            }
        }
    }
    (out, n, truncated, binary)
}

pub(crate) fn changed(c: ApiChange, exclude: &[String]) -> ChangedFile {
    let path = c.path.to_string;
    let lower = path.to_lowercase();
    ChangedFile {
        excluded: exclude.iter().any(|g| glob(&g.to_lowercase(), &lower)),
        src_path: c
            .src_path
            .map(|p| p.to_string)
            .filter(|p| !p.is_empty() && *p != path),
        change: c.kind,
        path,
    }
}

impl Core {
    pub(crate) async fn changed_files(
        &self,
        r: &RepoRef,
        id: u64,
    ) -> Result<(Vec<ChangedFile>, bool), CoreError> {
        let (raw, more) = self.client.changes(r, id).await?;
        Ok((
            raw.into_iter()
                .map(|c| changed(c, &self.cfg.diff_exclude))
                .collect(),
            more,
        ))
    }

    pub(crate) async fn file_diff(
        &self,
        r: &RepoRef,
        id: u64,
        f: &ChangedFile,
        context: u32,
        max_lines: usize,
    ) -> Result<FileDiff, CoreError> {
        let d = self.client.diff(r, id, &f.path, context).await?;
        let (diff, lines_total, truncated, binary) = render(&d, max_lines);
        Ok(FileDiff {
            path: f.path.clone(),
            change: f.change.clone(),
            lines_total,
            truncated,
            binary,
            diff,
        })
    }

    /// Diffs of the non-excluded files, in PR order, until `budget` chars are used.
    pub(crate) async fn diffs_within(
        &self,
        r: &RepoRef,
        id: u64,
        files: &[ChangedFile],
        context: u32,
        budget: usize,
    ) -> Result<(Vec<FileDiff>, Vec<String>), CoreError> {
        let wanted: Vec<&ChangedFile> = files
            .iter()
            .filter(|f| !f.excluded && f.change != "DELETE")
            .collect();
        let max_lines = self.cfg.diff_max_lines;
        // Owned items: borrowed ones trip the Send check of the MCP tool futures.
        let owned: Vec<ChangedFile> = wanted.iter().map(|f| (*f).clone()).collect();
        let results: Vec<Result<FileDiff, CoreError>> = stream::iter(owned)
            .map(|f| async move { self.file_diff(r, id, &f, context, max_lines).await })
            .buffered(DIFF_CONCURRENCY)
            .collect()
            .await;
        let mut used = 0usize;
        let (mut shown, mut omitted) = (vec![], vec![]);
        for (f, res) in wanted.iter().zip(results) {
            let d = res?;
            let size = serde_json::to_string(&d).map_or(usize::MAX, |j| j.chars().count());
            if used + size > budget {
                omitted.push(f.path.clone());
                continue;
            }
            used += size;
            shown.push(d);
        }
        omitted.extend(
            files
                .iter()
                .filter(|f| f.excluded || f.change == "DELETE")
                .map(|f| f.path.clone()),
        );
        Ok((shown, omitted))
    }

    pub async fn pr_diff(&self, input: &PrDiffIn) -> Result<PrDiffOut, CoreError> {
        let (r, id) = self.target_pr(Tier::Read, &input.repo, input.pr)?;
        let context = input.context_lines.unwrap_or(3).min(50);
        let (pr, (files, _)) =
            tokio::try_join!(self.client.pr(&r, id), self.changed_files(&r, id))?;
        let (files, omitted) = match input.path.as_deref().map(|p| p.trim_matches('/')) {
            Some(p) if !p.is_empty() => {
                let f = files.into_iter().find(|f| f.path == p).ok_or_else(|| {
                    CoreError::not_found(format!("'{p}' is not changed in PR {id}"))
                        .hint("pr_review_bundle or pr_diff without path lists the changed files")
                })?;
                // An explicit file ignores the exclude globs, but still respects the output cap.
                let max_lines = (self.cfg.max_output / 60).max(self.cfg.diff_max_lines);
                (
                    vec![self.file_diff(&r, id, &f, context, max_lines).await?],
                    vec![],
                )
            }
            _ => {
                self.diffs_within(&r, id, &files, context, self.cfg.max_output - 5000)
                    .await?
            }
        };
        let omitted_total = omitted.len();
        let mut omitted = omitted;
        omitted.truncate(MAX_LISTED);
        Ok(PrDiffOut {
            repo: r.full(),
            pr: id,
            from_commit: pr.from_ref.latest_commit,
            files,
            omitted,
            omitted_total,
            note: format!("lines read `OLD NEW M text`; {UNTRUSTED_NOTE}"),
        })
    }

    /// True when `line` of `line_type` exists in the PR's diff of `path`.
    pub(crate) async fn anchor_exists(
        &self,
        r: &RepoRef,
        id: u64,
        path: &str,
        line: u32,
        line_type: &str,
    ) -> Result<bool, CoreError> {
        let d = self.client.diff(r, id, path, 10).await?;
        Ok(d.diffs
            .iter()
            .flat_map(|x| &x.hunks)
            .flat_map(|h| &h.segments)
            .any(|s| {
                s.kind == line_type
                    && s.lines.iter().any(|l| {
                        if line_type == "REMOVED" {
                            l.source == line
                        } else {
                            l.destination == line
                        }
                    })
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn renders_numbers_and_markers() {
        let d: ApiDiffs = serde_json::from_value(json!({"diffs": [{"hunks": [{
        "sourceLine": 1, "sourceSpan": 2, "destinationLine": 1, "destinationSpan": 2,
        "segments": [
            {"type": "CONTEXT", "lines": [{"source": 1, "destination": 1, "line": "a"}]},
            {"type": "REMOVED", "lines": [{"source": 2, "destination": 2, "line": "b"}]},
            {"type": "ADDED", "lines": [{"source": 3, "destination": 2, "line": "c"}]}
        ]}]}]}))
        .unwrap();
        let (s, n, cut, _) = render(&d, 100);
        assert_eq!(n, 3);
        assert!(!cut);
        assert_eq!(
            s,
            "@@ -1,2 +1,2 @@\n    1     1   a\n    2       - b\n          2 + c\n"
        );
        let (s, _, cut, _) = render(&d, 1);
        assert!(cut && s.lines().count() == 2);
    }
}
