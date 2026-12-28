//! The subtraction is the product: a repository's standing findings are not this change's
//! fault, and a finding that merely moved down the file is not a new one.
//!
//! The "analyser" here is `grep -n`, so these tests need nothing installed.

mod support;

use murdock_core::check::{self, Checker, Format};
use support::{commit, repo, sh};

fn grep_todo() -> Checker {
    // `grep -Hn` prints `path:line:text`, which is the `lines` format every compiler speaks.
    // `-H` because grep omits the filename when handed exactly one file, and it exits 1 when
    // it finds nothing, which must not read as a failure.
    Checker { command: "grep -Hn TODO {files} || true".into(), format: Format::Lines }
}

#[test]
fn only_what_the_change_introduced_is_reported() {
    let (_tmp, work, git) = repo();
    commit(&work, "a.txt", "one\n// TODO already here\ntwo\n", "base");
    let base = git.rev_parse("HEAD").unwrap();
    commit(&work, "a.txt", "one\n// TODO already here\ntwo\n// TODO brand new\n", "head");

    let diff = git.diff_target(&format!("{base}..HEAD")).unwrap();
    let report = check::run(&git, "todo", &grep_todo(), &diff, &base, Some("HEAD")).unwrap();

    assert_eq!(report.base_total, 1, "the standing finding is counted");
    assert_eq!(report.head_total, 2);
    assert_eq!(report.introduced.len(), 1, "{:?}", report.introduced);
    assert!(report.introduced[0].finding.message.contains("brand new"));
    assert_eq!(report.introduced[0].finding.line, 4);
    assert_eq!(report.fixed, 0);
    assert!(report.failed.is_none());
}

#[test]
fn a_finding_that_only_moved_down_the_file_is_not_a_new_one() {
    let (_tmp, work, git) = repo();
    commit(&work, "a.txt", "// TODO the same one\nbody\n", "base");
    let base = git.rev_parse("HEAD").unwrap();
    // Twenty lines inserted above it: same finding, twenty-first line.
    let pushed = format!("{}// TODO the same one\nbody\n", "filler\n".repeat(20));
    commit(&work, "a.txt", &pushed, "head");

    let diff = git.diff_target(&format!("{base}..HEAD")).unwrap();
    let report = check::run(&git, "todo", &grep_todo(), &diff, &base, Some("HEAD")).unwrap();
    assert!(
        report.introduced.is_empty(),
        "a warning that moved is the same warning: {:?}",
        report.introduced
    );
    assert_eq!(report.head_total, 1);
}

#[test]
fn a_finding_removed_by_the_change_is_counted_not_complained_about() {
    let (_tmp, work, git) = repo();
    commit(&work, "a.txt", "// TODO one\n// TODO two\n", "base");
    let base = git.rev_parse("HEAD").unwrap();
    commit(&work, "a.txt", "// TODO one\nfixed\n", "head");

    let diff = git.diff_target(&format!("{base}..HEAD")).unwrap();
    let report = check::run(&git, "todo", &grep_todo(), &diff, &base, Some("HEAD")).unwrap();
    assert!(report.introduced.is_empty());
    assert_eq!(report.fixed, 1);
}

#[test]
fn a_third_copy_of_a_finding_that_already_appeared_twice_is_still_new() {
    let (_tmp, work, git) = repo();
    commit(&work, "a.txt", "// TODO same\n// TODO same\n", "base");
    let base = git.rev_parse("HEAD").unwrap();
    commit(&work, "a.txt", "// TODO same\n// TODO same\n// TODO same\n", "head");

    let diff = git.diff_target(&format!("{base}..HEAD")).unwrap();
    let report = check::run(&git, "todo", &grep_todo(), &diff, &base, Some("HEAD")).unwrap();
    assert_eq!(report.introduced.len(), 1, "identity is a multiset, not a set");
}

#[test]
fn the_working_tree_can_be_the_head_and_findings_anchor_to_hunks() {
    let (_tmp, work, git) = repo();
    commit(&work, "a.txt", "one\ntwo\nthree\n", "base");
    std::fs::write(work.join("a.txt"), "one\ntwo\n// TODO uncommitted\nthree\n").unwrap();
    sh(&work, &["add", "-A"]);

    let diff = git.diff_staged().unwrap();
    let base = git.rev_parse("HEAD").unwrap();
    let report = check::run(&git, "todo", &grep_todo(), &diff, &base, None).unwrap();

    assert_eq!(report.introduced.len(), 1);
    let found = &report.introduced[0];
    assert_eq!(found.finding.line, 3);
    assert!(found.hunk.is_some(), "a finding on a changed line names the hunk it sits in");
    assert!(found.hunk.as_ref().unwrap().contains("a.txt"));
}

#[test]
fn a_tool_that_cannot_run_says_so_rather_than_reporting_a_clean_change() {
    let (_tmp, work, git) = repo();
    // Not `a.txt` with "one\n": the fixture already committed exactly that, and git refuses
    // an empty commit.
    commit(&work, "b.txt", "before\n", "base");
    let base = git.rev_parse("HEAD").unwrap();
    commit(&work, "b.txt", "after\n", "head");

    let broken =
        Checker { command: "definitely-not-a-real-tool-here {files}".into(), format: Format::Semgrep };
    let diff = git.diff_target(&format!("{base}..HEAD")).unwrap();
    let report = check::run(&git, "broken", &broken, &diff, &base, Some("HEAD")).unwrap();
    assert!(report.introduced.is_empty());
    assert!(report.failed.is_some(), "silence from a broken tool must not read as a clean change");
}

#[test]
fn the_base_worktree_is_cleaned_up_and_the_users_own_checkout_is_untouched() {
    let (_tmp, work, git) = repo();
    commit(&work, "a.txt", "// TODO one\n", "base");
    let base = git.rev_parse("HEAD").unwrap();
    commit(&work, "a.txt", "// TODO one\n// TODO two\n", "head");
    std::fs::write(work.join("dirty.txt"), "unstaged work\n").unwrap();

    let head = git.rev_parse("HEAD").unwrap();
    let diff = git.diff_target(&format!("{base}..HEAD")).unwrap();
    check::run(&git, "todo", &grep_todo(), &diff, &base, Some("HEAD")).unwrap();

    let worktrees = sh(&work, &["worktree", "list"]);
    assert_eq!(worktrees.lines().count(), 1, "the temporary worktree is gone: {worktrees}");
    assert_eq!(std::fs::read_to_string(work.join("dirty.txt")).unwrap(), "unstaged work\n");
    assert_eq!(git.rev_parse("HEAD").unwrap(), head, "checking the base did not move HEAD");
}

#[test]
fn a_tool_that_failed_and_said_nothing_readable_is_not_a_clean_report() {
    let (_tmp, work, git) = repo();
    commit(&work, "b.txt", "one\n", "base");
    let base = git.rev_parse("HEAD").unwrap();
    commit(&work, "b.txt", "one\ntwo\n", "head");
    let diff = git.diff_target(&format!("{base}..HEAD")).unwrap();
    let says = |command: &str| {
        let checker = Checker { command: command.into(), format: Format::Lines };
        check::run(&git, "types", &checker, &diff, &base, Some("HEAD")).unwrap().failed
    };
    let gone = says("no-such-tool-here {files}").expect("a tool that is not installed");
    assert!(gone.contains("127") && gone.contains("no-such-tool-here"), "{gone}");
    let words = says("echo 'config is broken'; exit 2").expect("words of no known shape");
    assert!(words.contains("config is broken"), "{words}");
    assert_eq!(says("true"), None);
    assert_eq!(says("echo 'b.txt:1: error: x'; exit 1"), None, "a linter exits so when it found something");
}

#[test]
fn a_renamed_files_standing_findings_are_not_new() {
    let (_tmp, work, git) = repo();
    let body = "a line\n".repeat(20);
    commit(&work, "old.txt", &format!("// TODO already here\n{body}"), "base");
    let base = git.rev_parse("HEAD").unwrap();
    sh(&work, &["mv", "old.txt", "new.txt"]);
    commit(&work, "new.txt", &format!("// TODO already here\n{body}// TODO brand new\n"), "head");

    let diff = git.diff_target(&format!("{base}..HEAD")).unwrap();
    let report = check::run(&git, "todo", &grep_todo(), &diff, &base, Some("HEAD")).unwrap();
    assert_eq!(report.introduced.len(), 1, "{:?}", report.introduced);
    assert!(report.introduced[0].finding.message.contains("brand new"));
    assert_eq!(report.fixed, 0);
}
