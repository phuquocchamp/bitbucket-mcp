//! Services: one module per concern. Conversions from raw API types live here.

pub(crate) mod danger;
mod diff;
mod read;
mod review;
pub(crate) mod watch;
mod write;

use crate::{
    client::{ApiActivity, ApiComment, ApiPr},
    model::*,
    repo::RepoRef,
    text::sanitize,
};

pub(crate) fn pr_out(r: &RepoRef, p: ApiPr) -> Pr {
    Pr {
        repo: r.full(),
        id: p.id,
        version: p.version,
        title: sanitize(&p.title),
        description: sanitize(&p.description),
        state: p.state,
        draft: p.draft,
        author: p.author.user.name,
        author_name: p.author.user.display_name,
        from_branch: p.from_ref.display_id,
        to_branch: p.to_ref.display_id,
        from_commit: p.from_ref.latest_commit,
        to_commit: p.to_ref.latest_commit,
        reviewers: p
            .reviewers
            .into_iter()
            .map(|x| Reviewer {
                user: x.user.name,
                display_name: x.user.display_name,
                status: x.status,
            })
            .collect(),
        open_tasks: p.properties.open_task_count,
        resolved_tasks: p.properties.resolved_task_count,
        comment_count: p.properties.comment_count,
        created_ms: p.created_date,
        updated_ms: p.updated_date,
        url: p.links.url(),
    }
}

pub(crate) fn pr_summary(p: ApiPr) -> PrSummary {
    let repo = format!(
        "{}/{}",
        p.to_ref.repository.project.key, p.to_ref.repository.slug
    );
    PrSummary {
        repo,
        id: p.id,
        title: sanitize(&p.title),
        state: p.state,
        author: p.author.user.name,
        from_branch: p.from_ref.display_id,
        to_branch: p.to_ref.display_id,
        approvals: p.reviewers.iter().filter(|r| r.approved).count(),
        updated_ms: p.updated_date,
        url: p.links.url(),
    }
}

fn comment_out(c: ApiComment, anchor: Option<&crate::client::ApiAnchor>) -> Comment {
    let resolved = c.state == "RESOLVED" || c.thread_resolved;
    Comment {
        id: c.id,
        version: c.version,
        author: c.author.name,
        text: sanitize(&c.text),
        created_ms: c.created_date,
        task: c.severity == "BLOCKER",
        state: if resolved {
            "RESOLVED".into()
        } else {
            "OPEN".into()
        },
        path: anchor.map(|a| a.path.clone()).filter(|p| !p.is_empty()),
        line: anchor.and_then(|a| a.line),
        line_type: anchor
            .and_then(|a| a.line_type.clone())
            .map(|t| t.to_lowercase()),
        outdated: anchor.is_some_and(|a| a.orphaned),
        replies: c
            .comments
            .into_iter()
            .map(|r| comment_out(r, None))
            .collect(),
    }
}

/// Root comment threads from the activity stream, newest first, with replies.
/// The stream also carries edits and replies; only COMMENTED/ADDED roots count.
pub(crate) fn threads(acts: Vec<ApiActivity>) -> Vec<Comment> {
    let mut seen = std::collections::HashSet::new();
    acts.into_iter()
        .filter(|a| a.action == "COMMENTED" && a.comment_action == "ADDED")
        .filter_map(|a| {
            let c = a.comment?;
            seen.insert(c.id)
                .then(|| comment_out(c, a.comment_anchor.as_ref()))
        })
        .collect()
}

/// All comment ids and texts by `user`, replies included (for de-duplication).
pub(crate) fn own_comments(threads: &[Comment], user: &str, out: &mut Vec<(u64, String)>) {
    for c in threads {
        if c.author.eq_ignore_ascii_case(user) {
            out.push((c.id, c.text.clone()));
        }
        own_comments(&c.replies, user, out);
    }
}
