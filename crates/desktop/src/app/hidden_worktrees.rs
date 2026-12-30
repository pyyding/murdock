//! A worktree in a hidden folder, where no look through the computer comes, is as good as any other.

use super::code::Strikes;
use super::detail::read::follows_writes::page_up;
use super::line_written_on::{commits, git};
use super::{Load, Main};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The page of `feat`, a pull request of mine, with `main` in the clone and `feat` in a worktree: outside the clone, or
/// in a hidden folder of it.
fn mine_in_a_hidden_worktree(
    cx: &mut TestAppContext,
    inside: bool,
) -> (Entity<Main>, &mut VisualTestContext, PathBuf, [tempfile::TempDir; 2]) {
    let (main, cx, _fake, _id, dir) = page_up(cx);
    let away = tempfile::tempdir().unwrap();
    let tree = |text: &str| BTreeMap::from([("a.rs".to_string(), text.to_string())]);
    commits(dir.path(), &[("refs/heads/main", "", tree("one\n")), ("refs/heads/feat", "", tree("two\n"))]);
    let under = if inside { dir.path() } else { away.path() };
    let at = under.canonicalize().unwrap().join(".agent/worktrees/feat");
    git(dir.path(), &["worktree", "add", "-q", at.to_str().unwrap(), "feat"], "");
    main.update(cx, |m, _| {
        m.settings = None;
        m.home.list.settle(Load::Ready(Default::default()));
    });
    (main, cx, at, [dir, away])
}

#[gpui::test]
fn lines_of_my_pull_request_are_struck_out_there(cx: &mut TestAppContext) {
    let (main, cx, at, _dirs) = mine_in_a_hidden_worktree(cx, false);
    let strikes = |cx: &mut VisualTestContext| {
        main.update(cx, |m, _| {
            if let Some(Load::Ready(c)) = m.reading.detail_mut() {
                c.pr.as_mut().unwrap().author_is_me = true;
            }
            m.aim_strikes();
            m.code.strikes.clone()
        })
    };
    assert_eq!(strikes(cx), Some((0, "feat".into(), Strikes::Amend)));
    std::fs::remove_dir_all(&at).unwrap();
    assert_eq!(strikes(cx), None, "its folder is gone");
}

#[gpui::test]
fn a_link_opens_the_branch_of_the_nearest_checkout(cx: &mut TestAppContext) {
    for inside in [false, true] {
        let (main, cx, at, dirs) = mine_in_a_hidden_worktree(cx, inside);
        let clone = dirs[0].path().canonicalize().unwrap();
        let found = |cx: &mut VisualTestContext, path: PathBuf| {
            let (repo, at) = main.update(cx, |m, _| m.repos.checkout_at(&path)).unwrap();
            (repo, murdock_core::git::scan::branch_at(&at), at)
        };
        assert_eq!(found(cx, clone.join("a.rs")), (0, Some("main".into()), clone.clone()));
        assert_eq!(found(cx, at.join("a.rs")), (0, Some("feat".into()), at.clone()), "inside: {inside}");
        git(&at, &["checkout", "-q", "--detach"], "");
        assert_eq!(found(cx, at.join("a.rs")), (0, None, at.clone()), "on no branch, inside: {inside}");
    }
}

/// The clone may have the same lines, and what is struck out there is another branch's work.
#[gpui::test]
fn nothing_is_struck_out_of_the_clone_once_the_worktree_is_gone(cx: &mut TestAppContext) {
    let (main, cx, at, dirs) = mine_in_a_hidden_worktree(cx, false);
    let (theirs, text) = (dirs[0].path().join("a.rs"), "two\nthree\n");
    git(dirs[0].path(), &["reset", "-q", "--hard", "feat"], "");
    for file in [&theirs, &at.join("a.rs")] {
        std::fs::write(file, text).unwrap();
    }
    main.update(cx, |m, cx| m.open_uncommitted(0, "feat".into(), cx));
    cx.run_until_parked();
    main.update(cx, |m, cx| {
        let Some(Load::Ready(c)) = m.reading.detail() else { panic!("it is read") };
        let row = c.rows.iter().position(|r| crate::change::row_text(r).is_some_and(|t| t.contains("three")));
        let row = row.unwrap();
        m.strike_lines(row, row, cx);
        assert_eq!(m.reading.detail_view.struck.len(), 1);
        std::fs::remove_dir_all(&at).unwrap();
        m.apply_strikes(cx);
    });
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&theirs).unwrap(), text);
}

#[gpui::test]
fn the_page_of_work_reads_one_folder_in_the_middle_of_a_rebase(cx: &mut TestAppContext) {
    let (main, cx, at, _dirs) = mine_in_a_hidden_worktree(cx, false);
    let stops = "sequence.editor=sed -i.was s/^pick/edit/";
    let who = ["-c", "user.name=a", "-c", "user.email=a@example.invalid"];
    git(&at, &[&who[..], &["-c", stops, "rebase", "-q", "-i", "--root"]].concat(), "");
    assert_eq!(murdock_core::git::scan::head_of(&at), None, "it stopped");
    main.update(cx, |m, _| {
        let session = &m.repos[0].session;
        let page = super::tabs::DetailKey::Uncommitted { repo: 0, branch: "feat".into() };
        assert_eq!(session.load_uncommitted("feat").unwrap().root, at);
        assert_eq!(page.git(session).unwrap().root(), at);
    });
}
