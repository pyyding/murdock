//! Law: a commit body loses exactly the trailer block git sees (`git::strip_trailers`).
//!
//! Source: `docs/oracle.md` 2026-12-05 (Decided) — trailers are for tools, not for the person
//! reading the description, and git decides what a trailer is (`git interpret-trailers`).
//! Domain: a prose paragraph or none, then a last paragraph of one to eight lines drawn from
//! trailers (`Key: value`, `Key : value`, `Key:value`), git's own lines (`Signed-off-by`,
//! `(cherry picked from commit …)`), indented continuations, and prose that looks like a
//! trailer (`Reviewed by: A`, a url with a colon, `Fixes #12`).
//! Reference: `git interpret-trailers --trailer` on the same message: git appends a new trailer
//! to the last paragraph exactly when that paragraph is a trailer block, and as a paragraph of
//! its own when it is not. (`--parse` would not do: it never prints a
//! `(cherry picked from commit …)` line, though git counts one toward a block.)
//! Production path: `murdock_core::git::strip_trailers`, behind a local pull request's
//! description and the change page's.
//! Prove it rejects: `git_and_the_reference_agree_on_the_known_cases`.

mod oracle;

use std::io::Write;
use std::process::{Command, Stdio};

use murdock_core::git::strip_trailers;
use proptest::prelude::*;

const LINES: [&str; 12] = [
    "Signed-off-by: Ada <ada@example.com>",
    "Co-Authored-By: Bo <bo@example.com>",
    "Change-Id: I1234",
    "Key : value",
    "Acked-by:Cy",
    "(cherry picked from commit 0123abc)",
    "  continued on the next line",
    "Reviewed by: Dee",
    "http://example.com: a link",
    "Fixes #12",
    "Note: this matters",
    "because of that.",
];

/// Whether git reads the body's last paragraph as a trailer block: a trailer it adds lands
/// right under it, not after a blank line.
fn git_block(body: &str) -> bool {
    let out = git(&["interpret-trailers", "--trailer", "Zz-Probe: 1"], body);
    !out.contains("\n\nZz-Probe: 1")
}

fn git(args: &[&str], body: &str) -> String {
    let mut c = Command::new("git").args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(format!("Subject\n\n{body}\n").as_bytes()).unwrap();
    String::from_utf8(c.wait_with_output().unwrap().stdout).unwrap()
}

fn body(prose: bool, last: &[usize]) -> String {
    let last: Vec<&str> = last.iter().map(|&i| LINES[i]).collect();
    let last = last.join("\n");
    if prose { format!("Why it changed.\n\n{last}") } else { last }
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 512, ..oracle::config() })]

    #[test]
    fn a_body_loses_exactly_the_trailer_block_git_sees(
        prose in any::<bool>(),
        last in prop::collection::vec(0..LINES.len(), 1..=8),
    ) {
        let body = body(prose, &last);
        let stripped = strip_trailers(&body) != body;
        prop_assert_eq!(stripped, git_block(&body), "{:?}", body);
    }
}

#[test]
fn git_and_the_reference_agree_on_the_known_cases() {
    assert!(git_block("Why.\n\n(cherry picked from commit abc)"));
    assert!(!git_block("Why.\n\nFixes #12"));
    assert_eq!(strip_trailers("Why.\n\nFixes #12\nSigned-off-by: A <a@x>"), "Why.");
}
