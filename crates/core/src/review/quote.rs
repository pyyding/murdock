use crate::{
    forge::{Comment, InlineAnchor, PullRequest},
    review::{Diff, Line, LineKind, ahead::Ahead},
};
use std::fmt::Write;

#[derive(Clone, Copy)]
pub struct Page<'a> {
    pub pr: &'a PullRequest,
    pub diff: &'a Diff,
    pub ahead: Option<&'a Ahead>,
}

pub fn markdown<'a>(
    page: Page<'_>,
    on: Option<&InlineAnchor>,
    comments: impl IntoIterator<Item = (&'a Comment, String)>,
) -> String {
    let mut out = format!("Comment on pull request #{}: {}\n", page.pr.id, page.pr.title.trim());
    if let Some(url) = &page.pr.url {
        let _ = writeln!(out, "{url}");
    }
    if let Some(on) = on {
        out.push_str(&place(page, on));
    }
    for (c, says) in comments {
        let _ = write!(out, "\n{} wrote:\n\n", c.author);
        for line in says.trim().lines() {
            out.push_str(if line.is_empty() { ">" } else { "> " });
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn place(page: Page<'_>, on: &InlineAnchor) -> String {
    let here = match page.ahead {
        Some(ahead) => ahead.to_local(on),
        None => Some(on.clone()),
    };
    let a = here.as_ref().unwrap_or(on);
    let Some(last) = a.to.or(a.from) else { return format!("\n`{}`\n", a.path) };
    let old = if a.to.is_none() { "old " } else { "" };
    let lines = match (a.range(), a.start_from.filter(|_| a.to.is_some())) {
        (_, Some(first)) => format!("old line {first} to line {last}"),
        (Some((first, _)), _) => format!("{old}lines {first}-{last}"),
        _ => format!("{old}line {last}"),
    };
    let code = here.as_ref().map(|a| code(page.diff, a)).unwrap_or_default();
    if code.is_empty() {
        return format!("\n`{}`, {lines} (not in the diff)\n", a.path);
    }
    // A fence is longer than any run of backticks it holds.
    let fence = "`".repeat(code.split(|c| c != '`').map(str::len).max().unwrap_or(0).max(2) + 1);
    format!("\n`{}`, {lines}:\n\n{fence}diff\n{code}{fence}\n", a.path)
}

fn code(diff: &Diff, a: &InlineAnchor) -> String {
    let files = diff.files.iter().filter(|f| f.path == a.path);
    let all: Vec<&Line> = files.flat_map(|f| &f.hunks).flat_map(|h| &h.lines).collect();
    let at = |new: Option<u32>, old: Option<u32>| {
        all.iter().position(|l| (new.is_some() && l.new_no == new) || (old.is_some() && l.old_no == old))
    };
    let Some(last) = at(a.to, a.from.filter(|_| a.to.is_none())) else { return String::new() };
    let first = at(a.start_to, a.start_from.filter(|_| a.start_to.is_none())).filter(|f| *f <= last);
    all[first.unwrap_or(last)..=last]
        .iter()
        .map(|l| {
            let sign = match l.kind {
                LineKind::Added => '+',
                LineKind::Removed => '-',
                LineKind::Context => ' ',
            };
            format!("{sign}{}\n", l.text)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::{Scope, parse};

    const DIFF: &str = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -4,4 +4,5 @@ fn total() {\n one\n-two\n-three\n+deux\n+trois\n+// ```\n four\n";

    fn said(id: u64, author: &str, body: &str) -> Comment {
        serde_json::from_value(serde_json::json!({
            "id": id, "author": author, "author_is_me": false, "body": body, "created_on": "", "parent": null,
            "deleted": false, "inline": null, "kept": false, "edited": false, "pending": false,
            "resolved": false,
        }))
        .unwrap()
    }

    fn copied(on: Option<InlineAnchor>, comments: &[Comment]) -> String {
        let pr: PullRequest = serde_json::from_value(serde_json::json!({
            "id": 12, "title": "Count in French", "description": "", "state": "Open", "author": "Ada",
            "author_is_me": false, "source_branch": "fr", "source_commit": null, "from_fork": false, "partial": false, "draft": false, "destination_branch": "main",
            "comment_count": 0, "approvals": 0, "reviewer_is_me": false, "reviewers": [], "created_on": "",
            "updated_on": "", "url": "https://host.test/pr/12",
        }))
        .unwrap();
        let diff = parse(DIFF, Scope::PullRequest(12));
        let page = Page { pr: &pr, diff: &diff, ahead: None };
        markdown(page, on.as_ref(), comments.iter().map(|c| (c, c.body.clone())))
    }

    #[test]
    fn a_thread_has_all_it_takes_to_answer_it() {
        let on = InlineAnchor { start_to: Some(5), ..InlineAnchor::line("src/a.rs", Some(6), None) };
        let thread = [said(1, "Bea", "Why French?\n\nAnd why here?"), said(2, "Ada", "It was asked for.")];
        assert_eq!(
            copied(Some(on), &thread),
            "Comment on pull request #12: Count in French\nhttps://host.test/pr/12\n\n\
             `src/a.rs`, lines 5-6:\n\n```diff\n+deux\n+trois\n```\n\n\
             Bea wrote:\n\n> Why French?\n>\n> And why here?\n\nAda wrote:\n\n> It was asked for.\n"
        );
    }

    #[test]
    fn the_code_is_every_line_the_comment_runs_over() {
        let on = |a: InlineAnchor| copied(Some(a), &[said(1, "Bea", "Hm")]);
        let line = |to, from| InlineAnchor::line("src/a.rs", to, from);
        let old = on(InlineAnchor { start_from: Some(5), ..line(None, Some(6)) });
        assert!(old.contains("old lines 5-6:\n\n```diff\n-two\n-three\n```\n"), "{old}");
        let across = on(InlineAnchor { start_from: Some(6), ..line(Some(5), None) });
        assert!(across.contains("old line 6 to line 5:\n\n```diff\n-three\n+deux\n```\n"), "{across}");
        assert!(on(line(Some(7), None)).contains("````diff\n+// ```\n````\n"));
        let gone = on(line(Some(90), None));
        assert!(gone.contains("`src/a.rs`, line 90 (not in the diff)\n"), "{gone}");
        assert!(on(line(None, None)).contains("\n`src/a.rs`\n"));
        assert!(!copied(None, &[said(1, "Bea", "Hm")]).contains('`'));
    }
}
