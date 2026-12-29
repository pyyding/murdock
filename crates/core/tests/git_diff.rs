//! What git reads out of a real repository, where a diff's own two sides come from.

mod support;

use murdock_core as _;
use support::*;

#[test]
fn the_old_side_of_a_real_diff_is_the_file_git_had() {
    let (_t, work, git) = repo();
    let before = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\n";
    commit(&work, "f.txt", before, "before");
    // A rewrite near the top, a deletion in the middle, an insertion at the end.
    let after = "one\nTWO\nthree\nfour\nsix\nseven\neight\nnine\nten\neleven\n";
    commit(&work, "f.txt", after, "after");
    let diff = git.diff_commit(&sh(&work, &["rev-parse", "HEAD"])).unwrap();
    let file = &diff.files[0];
    let new_side: Vec<&str> = after.lines().collect();
    assert_eq!(file.old_side(&new_side).join("\n") + "\n", before);

    // A file added by the commit has no old side; a deleted one is entirely its hunks.
    commit(&work, "g.txt", "added\n", "add g");
    let added = git.diff_commit(&sh(&work, &["rev-parse", "HEAD"])).unwrap();
    assert!(added.files[0].old_side(&["added"]).is_empty());
    std::fs::remove_file(work.join("g.txt")).unwrap();
    sh(&work, &["commit", "-q", "-am", "drop g"]);
    let dropped = git.diff_commit(&sh(&work, &["rev-parse", "HEAD"])).unwrap();
    assert_eq!(dropped.files[0].old_side(&[]), vec!["added"]);
}
