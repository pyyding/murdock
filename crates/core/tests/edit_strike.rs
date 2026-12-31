//! Striking lines out end to end, against real git: the patch `review::edit` builds from a
//! diff has to apply to the tree that diff was read from, and take nothing with it.

mod support;

use murdock_core::review::edit::{Pick, delete_patch};
use support::{amend_here, commit, repo, sh};

const WITH_NOTES: &str = "\
fn main() {
    // say hello
    // then leave
    println!(\"hi\");
    // done
}
";

const WITHOUT_NOTES: &str = "\
fn main() {
    println!(\"hi\");
}
";

fn picks(path: &str, nos: &[u32]) -> Vec<Pick> {
    nos.iter().map(|no| Pick { path: path.to_string(), new_no: *no }).collect()
}

/// Of what is checked out.
#[test]
fn the_struck_lines_leave_the_file_and_the_branchs_last_commit_takes_them() {
    let (_tmp, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "src.rs", WITH_NOTES, "add main");
    let before = sh(&work, &["rev-list", "--count", "main..feat"]);

    let diff = git.diff_range("main", "feat").unwrap();
    let patch = delete_patch(&diff, &picks("src.rs", &[2, 3, 5])).unwrap();
    amend_here(&git, &patch).unwrap();

    assert_eq!(std::fs::read_to_string(work.join("src.rs")).unwrap(), WITHOUT_NOTES);
    assert_eq!(sh(&work, &["rev-list", "--count", "main..feat"]), before, "amended, not added to");
    assert_eq!(sh(&work, &["status", "--porcelain"]), "", "and nothing is left in the tree");
}

#[test]
fn work_that_is_not_committed_yet_only_loses_the_lines() {
    let (_tmp, work, git) = repo();
    std::fs::write(work.join("src.rs"), WITH_NOTES).unwrap();
    sh(&work, &["add", "src.rs"]);
    let head = sh(&work, &["rev-parse", "HEAD"]);

    let diff = git.diff_uncommitted().unwrap();
    let patch = delete_patch(&diff, &picks("src.rs", &[2, 3, 5])).unwrap();
    git.apply_worktree(&patch).unwrap();

    assert_eq!(std::fs::read_to_string(work.join("src.rs")).unwrap(), WITHOUT_NOTES);
    assert_eq!(sh(&work, &["rev-parse", "HEAD"]), head, "nothing was committed");
}

/// The patch is built against the diff on screen, so a file the agent has rewritten since is
/// the case that must fail rather than be reconciled.
#[test]
fn a_file_that_moved_under_the_reader_fails_and_leaves_the_commit_alone() {
    let (_tmp, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "src.rs", WITH_NOTES, "add main");
    let head = sh(&work, &["rev-parse", "HEAD"]);

    let diff = git.diff_range("main", "feat").unwrap();
    let patch = delete_patch(&diff, &picks("src.rs", &[2, 3, 5])).unwrap();
    commit(&work, "src.rs", "fn main() {}\n", "rewrite it");

    assert!(amend_here(&git, &patch).is_err());
    assert_eq!(sh(&work, &["rev-parse", "HEAD^"]), head, "the commit it would have folded into");
    assert_eq!(std::fs::read_to_string(work.join("src.rs")).unwrap(), "fn main() {}\n");
}

/// An amend commits the index, so anything else sitting in it would ride along.
#[test]
fn nothing_is_amended_while_something_else_is_staged() {
    let (_tmp, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "src.rs", WITH_NOTES, "add main");
    let head = sh(&work, &["rev-parse", "HEAD"]);

    let diff = git.diff_range("main", "feat").unwrap();
    let patch = delete_patch(&diff, &picks("src.rs", &[2])).unwrap();
    commit(&work, "other.txt", "x\n", "unrelated");
    std::fs::write(work.join("other.txt"), "y\n").unwrap();
    sh(&work, &["add", "other.txt"]);

    let err = amend_here(&git, &patch).unwrap_err().to_string();
    assert!(err.contains("staged already"), "{err}");
    assert_eq!(sh(&work, &["rev-parse", "HEAD^"]), head, "and the amend never ran");
    assert_eq!(std::fs::read_to_string(work.join("src.rs")).unwrap(), WITH_NOTES);
}

#[test]
fn an_amend_a_hook_refuses_puts_the_struck_lines_back() {
    let (_tmp, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "src.rs", WITH_NOTES, "add main");
    let diff = git.diff_range("main", "feat").unwrap();
    let patch = delete_patch(&diff, &picks("src.rs", &[2])).unwrap();
    let hook = work.join(".git/hooks/pre-commit");
    support::write_program(&hook, "#!/bin/sh\necho no; exit 1\n");

    assert!(amend_here(&git, &patch).is_err());
    assert_eq!(sh(&work, &["status", "--porcelain"]), "", "the files and the index are the commit's");
    assert_eq!(std::fs::read_to_string(work.join("src.rs")).unwrap(), WITH_NOTES);
}

/// `apply.whitespace=fix` would put a line back without the blanks at its end, and `error` not at all.
#[test]
fn a_struck_line_that_ends_in_blanks_is_put_back_with_them() {
    let notes = WITH_NOTES.replacen('\n', "\n    // a note with blanks at its end  \n", 1);
    for whitespace in ["fix", "error"] {
        let (_tmp, work, git) = repo();
        sh(&work, &["config", "apply.whitespace", whitespace]);
        sh(&work, &["checkout", "-q", "-b", "feat"]);
        commit(&work, "src.rs", &notes, "add main");
        let patch = delete_patch(&git.diff_range("main", "feat").unwrap(), &picks("src.rs", &[2])).unwrap();
        let hook = work.join(".git/hooks/pre-commit");
        support::write_program(&hook, "#!/bin/sh\nexit 1\n");

        assert!(amend_here(&git, &patch).is_err());
        assert_eq!(std::fs::read_to_string(work.join("src.rs")).unwrap(), notes, "{whitespace}");
        assert_eq!(sh(&work, &["status", "--porcelain"]), "", "{whitespace}");
    }
}

/// Two hunks rather than one: the second is numbered for what the first took out, which only
/// real `git apply` can say is right.
#[test]
fn runs_too_far_apart_to_share_context_still_apply_together() {
    let (_tmp, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    let mut with = String::from("// top note\n");
    for n in 1..=9 {
        with.push_str(&format!("fn f{n}() {{}}\n"));
    }
    with.push_str("// bottom note\nfn ten() {}\n");
    commit(&work, "src.rs", &with, "add them");

    let diff = git.diff_range("main", "feat").unwrap();
    let patch = delete_patch(&diff, &picks("src.rs", &[1, 11])).unwrap();
    assert_eq!(patch.matches("@@ -").count(), 2, "two hunks:\n{patch}");
    amend_here(&git, &patch).unwrap();

    let left = std::fs::read_to_string(work.join("src.rs")).unwrap();
    assert!(!left.contains("note"), "{left}");
    assert_eq!(left.lines().count(), 10);
}

#[test]
fn a_line_the_change_did_not_touch_can_go_too() {
    let (_tmp, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "src.rs", WITH_NOTES, "add main");

    let diff = git.diff_range("main", "feat").unwrap();
    let patch = delete_patch(&diff, &picks("src.rs", &[4])).unwrap();
    amend_here(&git, &patch).unwrap();

    let left = std::fs::read_to_string(work.join("src.rs")).unwrap();
    assert!(!left.contains("println!"), "{left}");
    assert!(left.contains("// say hello"), "and the rest is untouched:\n{left}");
}
