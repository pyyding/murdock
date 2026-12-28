//! Law: what a hunk says it hides is what there is to show: lines over it, lines under it.
//!
//! Source: decided 2026-12-22: a new file has no way to show more lines, nor has any file with none hidden.
//! Domain: files of up to 40 lines, new, deleted, emptied and changed in up to four places, with and without a
//! newline at the end, each hunk of git's own diff. Held apart: a last change just three lines before the end,
//! which git draws the same whether or not more follows, until the file was read.
//! Reference: `FileDiff::expand`, which has the whole file in hand and shows a line or finds none.
//! Production path: `FileDiff::hides`, by which `desktop/src/change.rs` offers more lines on a hunk.
//! Prove it rejects: `the_check_sees_a_wrong_answer`.

mod oracle;
mod support;
use support::*;

use murdock_core::review::{FileDiff, FileStatus, LineKind};
use proptest::prelude::*;

/// A file before and after, none where it is not there.
type Sides = (Option<String>, Option<String>);

fn sides() -> impl Strategy<Value = Sides> {
    let edits = prop::collection::vec((0..40usize, 0..3u8), 1..5);
    (0..40usize, edits, any::<(bool, bool)>(), 0..8u8).prop_map(|(n, edits, ends, kind)| {
        let old: Vec<String> = (0..n).map(|i| format!("line {i}")).collect();
        let mut new = old.clone();
        for (at, what) in edits {
            match (what, at < new.len()) {
                (0, true) => new[at].push_str(" changed"),
                (1, true) => drop(new.remove(at)),
                _ => new.insert(at.min(new.len()), format!("added at {at}")),
            }
        }
        let text = |lines: Vec<String>, ends: bool| match (lines.is_empty(), ends) {
            (true, _) => String::new(),
            (_, true) => lines.join("\n") + "\n",
            (_, false) => lines.join("\n"),
        };
        let (old, new) = (text(old, ends.0), text(new, ends.1));
        match kind {
            0 => (None, Some(new)),
            1 => (Some(old), None),
            _ => (Some(old), Some(new)),
        }
    })
}

/// Git's diff of each file that changed, and its new side.
fn diffed(files: &[Sides]) -> Vec<(FileDiff, String)> {
    let (_t, work, git) = repo();
    let write = |side: fn(&Sides) -> &Option<String>, says: &str| {
        for (i, f) in files.iter().enumerate() {
            let at = work.join(format!("f{i}.txt"));
            match side(f) {
                Some(text) => std::fs::write(at, text).unwrap(),
                None => drop(std::fs::remove_file(at)),
            }
        }
        sh(&work, &["add", "-A"]);
        sh(&work, &["commit", "-q", "--allow-empty", "-m", says]);
    };
    write(|f| &f.0, "before");
    write(|f| &f.1, "after");
    let diff = git.diff_commit(&sh(&work, &["rev-parse", "HEAD"])).unwrap();
    let new_side = |f: &FileDiff| std::fs::read_to_string(work.join(&f.path)).unwrap_or_default();
    diff.files.into_iter().map(|f| (f.clone(), new_side(&f))).collect()
}

/// What there is over and under each hunk, by showing it.
fn there_is(f: &FileDiff, text: &str, h: usize) -> (bool, bool) {
    let lines: Vec<&str> = text.lines().collect();
    if f.status == FileStatus::Deleted {
        return (false, false);
    }
    let shows = |over| f.clone().expand(h, over, 1, &lines);
    (shows(true), shows(false))
}

fn judge(
    f: &FileDiff,
    text: &str,
    says: impl Fn(&FileDiff, usize, Option<usize>) -> (bool, bool),
) -> Result<(), String> {
    for h in 0..f.hunks.len() {
        let is = there_is(f, text, h);
        let read = says(f, h, Some(text.lines().count()));
        if read != is {
            return Err(format!("hunk {h} of {f:?}: there is {is:?}, and it says {read:?}"));
        }
        let unread = says(f, h, None);
        let after = f.hunks[h].lines.iter().rev().take_while(|l| l.kind == LineKind::Context).count();
        let cannot_know = after == 3 && !is.1 && h + 1 == f.hunks.len();
        if unread.0 != is.0 || (unread.1 != is.1 && !cannot_know) {
            return Err(format!("hunk {h} of {f:?}, not read: there is {is:?}, and it says {unread:?}"));
        }
    }
    Ok(())
}

proptest! {
    // Each case is 40 files in one repository.
    #![proptest_config(ProptestConfig { cases: 24, ..oracle::config() })]
    #[test]
    fn a_hunk_offers_the_lines_there_are(files in prop::collection::vec(sides(), 40), more in any::<(u8, bool)>()) {
        for (mut f, text) in diffed(&files) {
            judge(&f, &text, FileDiff::hides).map_err(TestCaseError::fail)?;
            let lines: Vec<&str> = text.lines().collect();
            if f.status == FileStatus::Modified && !f.hunks.is_empty() {
                let h = usize::from(more.0) % f.hunks.len();
                f.expand(h, more.1, 4, &lines);
                for h in 0..f.hunks.len() {
                    prop_assert_eq!(f.hides(h, Some(lines.len())), there_is(&f, &text, h), "{:?}", f);
                }
            }
        }
    }
}

#[test]
fn the_check_sees_a_wrong_answer() {
    let text = |n: usize| (0..n).map(|i| format!("line {i}\n")).collect::<String>();
    let changed = (Some(text(30)), Some(text(30).replace("line 15\n", "other\n")));
    let new = (None, Some(text(5)));
    let of = |file: Sides| diffed(&[file]).remove(0);
    let ((c, c_text), (n, n_text)) = (of(changed), of(new));
    assert!(judge(&c, &c_text, FileDiff::hides).is_ok() && judge(&n, &n_text, FileDiff::hides).is_ok());
    assert!(judge(&c, &c_text, |_, _, _| (false, true)).is_err());
    assert!(judge(&c, &c_text, |_, _, _| (true, false)).is_err());
    assert!(judge(&n, &n_text, |_, h, _| (h > 0, true)).is_err(), "what the window did before");
}
