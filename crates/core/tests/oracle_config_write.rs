//! Law: a save changes only its own settings, reads back, and commits all or nothing.
//! Source: config::edit_config, the field docs and the two_saves_at_once_both_land test.
//! Domain: a private temporary file, ordinary and inline tables, quoted keys and values.
//! Reference: parse the saved file as the app does and compare untouched text to the input.
//! Production path: the path-taking writers behind Settings and the CLI.
//! Prove it rejects: dropping a comment fails the text check even with identical settings.

mod oracle;
use murdock_core::config::*;
use murdock_core::review::settings::Order;
use proptest::prelude::*;
use std::fs;
use std::path::Path;

fn read(path: &Path) -> Config {
    Config::parse(&fs::read_to_string(path).unwrap()).unwrap()
}

fn kept(before: &str, after: &str) -> bool {
    let mut lines = after.lines();
    before.lines().all(|l| lines.any(|line| line == l))
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 12, ..oracle::config() })]

    #[test]
    fn settings(inline in any::<bool>(), name in "[a-z][ .'\"a-z]{0,8}", width in 1..2048u32, listed in proptest::option::of(1..2048u32)) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let ui = if inline {
            "ui = { future = 'x', theme = 'old' }"
        } else {
            "[ui]\nfuture = 'x'\ntheme = 'old'"
        };
        let tail = "# my connection\n[[connections]]\nprovider = 'github'\ntracker = { provider = 'jira', future = 3 }\n\n[[repos]]\nrepo = 'r'\nworkspace = 'w'\nstack_merge = { future = 4 }\nmerge_picks = { future = 5 }\n";
        fs::write(&path, format!("# first\n\n{ui}\n{tail}")).unwrap();
        let original = read(&path);
        let repo = &original.repos[0].repo;
        write_theme_to(&path, &name).unwrap();
        write_editor_to(&path, "custom", Some("run")).unwrap();
        write_layout_to(&path, Some(width), width).unwrap();
        write_layout_to(&path, listed, width).unwrap();
        write_artifacts_panel_to(&path, Some(true), Some(width)).unwrap();
        write_suggestion_to(&path, "branches", true).unwrap();
        write_suggestion_to(&path, "pull_requests", false).unwrap();
        write_favourites_to(&path, std::slice::from_ref(repo)).unwrap();
        write_review_to(&path, "order", Some("path".into())).unwrap();
        write_land_to(&path, repo, Land::Trunk).unwrap();
        write_sync_to(&path, repo, SyncHow::Merge).unwrap();
        edit_bases_to(&path, repo, |bases| *bases = vec![name.clone()]).unwrap();
        let asked = [DefaultReviewer { id: "{t1}".into(), name: name.clone() }];
        write_repo_reviewers_to(&path, repo, &asked).unwrap();
        let prefs = StackMergePrefs { on: true, ..Default::default() };
        write_stack_merge_to(&path, repo, &prefs).unwrap();
        let picks = MergePicks { remove_worktree: Some(true), ..Default::default() };
        write_merge_picks_to(&path, repo, &picks).unwrap();
        let mut connection = original.connections[0].clone();
        connection.workspaces = vec![name.clone()];
        update_connection_to(&path, "github", &connection, &|_, _| Ok(())).unwrap();
        let c = read(&path);
        let r = &c.repos[0];
        prop_assert_eq!(c.ui.theme.as_ref(), Some(&name));
        prop_assert_eq!(c.ui.editor_command.as_deref(), Some("run"));
        prop_assert_eq!((c.ui.artifacts_open, c.ui.artifacts_width), (Some(true), Some(width)));
        prop_assert_eq!(c.ui.file_list_width, listed, "none is the width of its own");
        prop_assert_eq!(c.ui.editor_width, Some(width));
        prop_assert_eq!(c.review.order, Some(Order::Path));
        prop_assert_eq!((c.ui.suggestions.branches, c.ui.suggestions.pull_requests), (true, false));
        prop_assert!(!c.ui.suggestions.remove_worktrees, "what nobody switched on is off");
        prop_assert!(c.ui.favourites[0].same(repo));
        prop_assert_eq!(r.land, Some(Land::Trunk));
        prop_assert_eq!(r.sync, Some(SyncHow::Merge));
        prop_assert_eq!(&r.bases, &connection.workspaces);
        prop_assert_eq!(&r.default_reviewers, &asked);
        prop_assert_eq!(r.stack_merge.as_ref(), Some(&prefs));
        prop_assert_eq!(r.merge_picks.as_ref(), Some(&picks));
        prop_assert_eq!(&c.connections[0].workspaces, &connection.workspaces);
        let after = fs::read_to_string(&path).unwrap();
        prop_assert!(kept("# first\n\n# my connection\n[[connections]]\nprovider = 'github'\n\n[[repos]]\nrepo = 'r'\nworkspace = 'w'", &after), "{}", after);
        for fragment in ["future = 'x'", "future = 3", "future = 4", "future = 5", "order = \"path\""] {
            prop_assert!(after.contains(fragment), "{}", after);
        }
    }
}

#[test]
fn rejects_a_lost_comment() {
    assert!(!kept("# mine\n[ui]", "[ui]"));
}

#[test]
fn a_failed_edit_leaves_every_byte() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let before = "# mine\n[ui]\ntheme = 'old'\n";
    fs::write(&path, before).unwrap();
    assert!(
        edit_config(&path, |doc| {
            doc["ui"]["theme"] = toml_edit::value("new");
            anyhow::bail!("interrupted")
        })
        .is_err()
    );
    assert_eq!(fs::read_to_string(path).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn two_names_for_one_file_share_a_turn() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let alias = dir.path().join("other.toml");
    fs::write(&path, "[ui]\n").unwrap();
    std::os::unix::fs::symlink(&path, &alias).unwrap();
    std::thread::scope(|s| {
        let (tx, rx) = std::sync::mpsc::channel();
        let target = &path;
        murdock_core::work::spawn_scoped(s, "oracle_config_write", move || {
            edit_config(target, |doc| {
                doc["ui"]["theme"] = toml_edit::value("blue");
                tx.send(()).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(50));
                Ok(())
            })
            .unwrap()
        });
        rx.recv().unwrap();
        write_suggestion_to(&alias, "branches", true).unwrap();
    });
    let ui = read(&path).ui;
    assert_eq!(ui.theme.as_deref(), Some("blue"));
    assert!(ui.suggestions.branches);
}

#[test]
fn an_unreadable_result_is_never_committed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let before = "# mine\n[review]\norder = \"path\"\n";
    fs::write(&path, before).unwrap();
    assert!(write_review_to(&path, "order", Some("many".into())).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), before);
}
