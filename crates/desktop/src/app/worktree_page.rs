//! A page of uncommitted work looks for everything in the worktree it is read from, never in the main checkout.

use super::detail::read::follows_writes::page_up;
use super::line_written_on::{commits, git};
use super::{Load, Main};
use crate::app::Pane;
use crate::change::row_text;
use gpui::{Entity, TestAppContext, VisualTestContext, point, px};
use std::collections::BTreeMap;
use std::path::PathBuf;

const PAGE: &str = "// see lib/here.rs\nfn feat() { 2 }\n";

/// The page of the work on `feat`, whose worktree has files that the main checkout does not.
fn page_in_worktree(
    cx: &mut TestAppContext,
) -> (Entity<Main>, &mut VisualTestContext, PathBuf, [tempfile::TempDir; 2]) {
    let (main, cx, _fake, _id, dir) = page_up(cx);
    let away = tempfile::tempdir().unwrap();
    let tree = |text: &str| BTreeMap::from([("a.rs".to_string(), text.to_string())]);
    commits(dir.path(), &[("refs/heads/feat", "", tree("// see lib/here.rs\nfn feat() {}\n"))]);
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/main_only.rs"), "fn main_only() {}\n").unwrap();
    let at = away.path().canonicalize().unwrap().join("feat");
    git(dir.path(), &["worktree", "add", "-q", at.to_str().unwrap(), "feat"], "");
    std::fs::create_dir_all(at.join("lib")).unwrap();
    std::fs::write(at.join("a.rs"), PAGE).unwrap();
    std::fs::write(
        at.join("lib/here.rs"),
        (1..=300).map(|n| format!("fn here_{n}() {{}}\n")).collect::<String>(),
    )
    .unwrap();
    git(&at, &["add", "-N", "a.rs"], "");
    std::fs::write(at.join(".gitignore"), "").unwrap();
    main.update_in(cx, |m, _, cx| {
        m.settings = None;
        m.open_uncommitted(0, "feat".into(), cx);
    });
    cx.run_until_parked();
    main.update_in(cx, |m, _, cx| {
        m.reading.set_pane(Pane::Files);
        m.reading.open_files(cx);
        crate::frames::notify(cx);
    });
    cx.run_until_parked();
    (main, cx, at, [dir, away])
}

#[test]
fn colours_files_paths_and_look_ups_are_those_of_the_worktree() {
    super::keyboard::tests::as_the_window(|cx| {
        let (main, cx, at, _dirs) = page_in_worktree(cx);
        let row = main.update(cx, |m, _| {
            let Some(Load::Ready(c)) = m.reading.detail() else { panic!("it is read") };
            let file = c.file_list.iter().position(|f| f.path == "a.rs").unwrap();
            let row = c.rows.iter().position(|r| row_text(r).is_some_and(|t| t.contains("see"))).unwrap();
            assert!(
                c.highlights
                    .get(&file)
                    .is_some_and(|h| h.new.get(1).is_some_and(|line| !line.spans.is_empty())),
                "its code has colours"
            );
            assert_eq!(m.page_branch().as_deref(), Some("feat"));
            assert_eq!(m.local_file("lib/here.rs"), Some(at.join("lib/here.rs")));
            row
        });
        main.update_in(cx, |m, window, cx| m.toggle_palette(window, cx));
        cx.run_until_parked();
        main.update(cx, |m, cx| {
            let listed = m.files_to_go_to();
            assert!(
                listed.contains(&"lib/here.rs".to_string())
                    && !listed.contains(&"src/main_only.rs".to_string()),
                "{listed:?}"
            );
            m.close_palette(cx);
        });
        main.update(cx, |m, cx| m.open_peek(row, 7..10, point(px(0.), px(0.)), cx));
        cx.run_until_parked();
        main.update(cx, |m, _| {
            let (c, _) = m.reading.front().unwrap();
            assert!(
                c.file_list.iter().any(|f| f.path == "lib/here.rs"),
                "the path in the code opens its file"
            );
        });
        main.update_in(cx, |m, _, cx| {
            m.peek_name(crate::peek::Asked::of("here_7"), point(px(0.), px(0.)), cx)
        });
        cx.run_until_parked();
        main.update(cx, |m, _| {
            assert_eq!(m.peeking.peek.get().unwrap().git.as_ref().map(|g| g.root()), Some(at.as_path()))
        });
    });
}

/// The page of uncommitted work has no commit to ask what the file was: the line is found by what was shown.
#[test]
fn a_closed_file_that_was_edited_comes_back_at_the_line_it_was_read_to() {
    super::keyboard::tests::as_the_window(|cx| {
        let (main, cx, at, _dirs) = page_in_worktree(cx);
        main.update_in(cx, |m, _, cx| m.open_path("lib/here.rs".into(), Some(200), cx));
        cx.run_until_parked();
        main.update_in(cx, |_, _, cx| crate::frames::notify(cx));
        cx.run_until_parked();
        main.update_in(cx, |m, _, cx| m.ide_tabs(None, cx));
        let was = std::fs::read_to_string(at.join("lib/here.rs")).unwrap();
        std::fs::write(at.join("lib/here.rs"), format!("{}{was}", "// new\n".repeat(50))).unwrap();
        main.update_in(cx, |m, _, _| {
            let Some(super::tabs::Closed::File { file, .. }) = m.history.closed.iter().last() else {
                panic!("it is kept")
            };
            let line = file.line.clone().unwrap();
            let git = m.page_git().unwrap()().unwrap();
            let now = line.at("lib/here.rs", &git, None, "lib/here.rs");
            assert_eq!(now, line.no + 50);
            assert!(line.no > 100, "it was read down to {}", line.no);
        });
    });
}

#[test]
fn a_look_up_whose_file_is_gone_says_so_in_plain_words() {
    super::keyboard::tests::as_the_window(|cx| {
        let (main, cx, _at, _dirs) = page_in_worktree(cx);
        main.update_in(cx, |m, _, cx| m.open_path("src/main_only.rs".into(), Some(1), cx));
        cx.run_until_parked();
        let says = "src/main_only.rs is not in the repository";
        assert!(main.read_with(cx, |m, _| m.notices.toasts.told(says, |_| ()).is_some()));
    });
}
