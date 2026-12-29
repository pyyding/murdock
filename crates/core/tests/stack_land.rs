//! Landing a branch straight on trunk, and deleting the branches whose work is done.

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, PrState, ProviderKind};
use murdock_core::git::Rebase;
use murdock_core::stack::{
    Action, BranchState, Op, Store, branch_states, branch_status, clean_up, delete_branch, land,
    land_by_default, plan, residue, submit_current_branch, track, untrack,
};

mod support;
use support::*;

fn infos(
    git: &murdock_core::git::journal::Recording,
    forge: &FakeForge,
    live: &[&str],
) -> Vec<murdock_core::stack::BranchInfo> {
    let live: Vec<String> = live.iter().map(|s| s.to_string()).collect();
    branch_states(git, forge, &Store::load(git).unwrap(), &live).unwrap()
}

#[test]
fn a_branch_on_trunks_tip_lands_by_fast_forward_and_goes() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "fix"]);
    commit(&work, "f.txt", "fix\n", "fix: the thing");
    let tip = sh(&work, &["rev-parse", "fix"]);

    let p = plan::land(&git, &murdock_core::forge::local::LocalForge::default(), "fix").unwrap();
    assert!(p.blocked.is_none(), "{p:?}");
    assert!(p.steps.iter().any(|s| s == "Push main to origin, fast-forward only"), "{p:?}");
    assert!(
        !p.steps.iter().any(|s| s.starts_with("Rebase") || s.starts_with("Replay")),
        "nothing to rebase: {p:?}"
    );

    let report = land(&git, &murdock_core::forge::local::LocalForge::default(), "fix").unwrap();
    assert!(report.stopped.is_none(), "{report:?}");
    assert_eq!(sh(&work, &["rev-parse", "origin/main"]), tip);
    assert_eq!(sh(&work, &["rev-parse", "main"]), tip, "local trunk follows origin");
    assert_eq!(sh(&work, &["branch", "--show-current"]), "main");
    assert!(!git.branch_exists("fix"));
}

#[test]
fn a_branch_behind_trunk_is_rebased_first_and_trunk_is_never_forced() {
    let (t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "fix"]);
    commit(&work, "f.txt", "fix\n", "fix: the thing");
    sh(&work, &["checkout", "-q", "main"]);
    // Someone else moves origin's trunk.
    let theirs = mate_pushes(&t.path().join("origin.git"), "main", ("o.txt", "other\n"), "theirs");

    let report = land(&git, &murdock_core::forge::local::LocalForge::default(), "fix").unwrap();
    assert!(report.stopped.is_none(), "{report:?}");
    let landed = sh(&work, &["rev-parse", "origin/main"]);
    assert_eq!(sh(&work, &["rev-parse", &format!("{landed}~1")]), theirs, "on top of theirs, not over it");
    assert_eq!(sh(&work, &["log", "-1", "--format=%s", &landed]), "fix: the thing");
    assert_eq!(sh(&work, &["rev-parse", "main"]), landed);
    assert!(!git.branch_exists("fix"));
}

#[test]
fn a_conflict_stops_before_anything_is_pushed() {
    let (t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "fix"]);
    commit(&work, "a.txt", "mine\n", "fix: mine");
    let before = sh(&work, &["rev-parse", "fix"]);
    sh(&work, &["checkout", "-q", "main"]);
    let theirs = mate_pushes(&t.path().join("origin.git"), "main", ("a.txt", "theirs\n"), "theirs");

    let report = land(&git, &murdock_core::forge::local::LocalForge::default(), "fix").unwrap();
    let stop = report.stopped.expect("stops on the conflict");
    assert!(stop.reason.contains("conflicts with origin/main"), "{}", stop.reason);
    assert_eq!(sh(&work, &["rev-parse", "origin/main"]), theirs, "nothing pushed");
    assert_eq!(sh(&work, &["rev-parse", "fix"]), before, "the branch is as it was");
    assert!(!git.rebase_in_progress());
    assert_eq!(sh(&work, &["branch", "--show-current"]), "main");
}

#[test]
fn trunk_with_commits_of_its_own_is_refused() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "fix"]);
    commit(&work, "f.txt", "fix\n", "fix");
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "m.txt", "m\n", "on main");
    let err = land(&git, &murdock_core::forge::local::LocalForge::default(), "fix").unwrap_err();
    assert!(format!("{err:#}").contains("main has 1 commit origin/main does not"), "{err:#}");
    assert!(
        plan::land(&git, &murdock_core::forge::local::LocalForge::default(), "fix")
            .unwrap()
            .blocked
            .is_some()
    );
}

#[test]
fn landing_from_a_worktree_removes_it_and_its_children_move_to_trunk() {
    let (t, work, git) = repo();
    let wt = t.path().join("wt-fix");
    sh(&work, &["worktree", "add", "-q", "-b", "fix", wt.to_str().unwrap()]);
    commit(&wt, "f.txt", "fix\n", "fix");
    sh(&work, &["branch", "above", "fix"]);
    track(&git, "fix", "main").unwrap();
    track(&git, "above", "fix").unwrap();

    let report = land(&git, &murdock_core::forge::local::LocalForge::default(), "fix").unwrap();
    assert!(report.stopped.is_none(), "{report:?}");
    assert!(!wt.exists(), "the clean worktree went with the branch");
    assert!(!git.branch_exists("fix"));
    assert_eq!(Store::load(&git).unwrap().get("above").unwrap().parent, "main");
}

#[test]
fn landing_on_by_default_makes_it_the_rows_one_action() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "fix"]);
    commit(&work, "f.txt", "fix\n", "fix");
    let mut rows = infos(&git, &forge, &["fix"]);
    let fix = rows.iter().find(|i| i.branch == "fix").unwrap();
    assert_eq!(fix.action(), Some(Action::NewPr));
    assert!(fix.can_land("main"));
    land_by_default(&mut rows, "main");
    let fix = rows.iter().find(|i| i.branch == "fix").unwrap();
    assert_eq!(fix.action(), Some(Action::Land));
    assert_eq!(
        fix.action_label(murdock_core::config::SyncHow::Rebase).as_deref(),
        Some("Merge into main & push")
    );
    assert_eq!(fix.op(), Some(Op::Land { branch: "fix".into() }));
}

#[test]
fn a_branch_trunk_holds_whole_reads_as_merged_with_delete_its_only_action() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "done"]);
    commit(&work, "d.txt", "d\n", "done");
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["merge", "-q", "--ff-only", "done"]);
    sh(&work, &["push", "-q", "origin", "main"]);
    track(&git, "done", "main").unwrap();
    sh(&work, &["checkout", "-q", "done"]);

    let rows = infos(&git, &forge, &["done"]);
    let done = rows.iter().find(|i| i.branch == "done").unwrap();
    assert_eq!(done.state, BranchState::Merged);
    assert!(done.facts.landed);
    assert_eq!(done.action(), Some(Action::Delete));
    assert_eq!(done.action_label(murdock_core::config::SyncHow::Rebase).as_deref(), Some("Delete branch"));
    assert!(!done.can_land("main"));
    assert!(done.can_delete());
    assert_eq!(residue(&rows, None).goes, vec!["done".to_string()]);

    // Clean up says that it touches nothing on the host, so a teammate's that goes there keeps it.
    sh(&work, &["checkout", "-q", "-b", "theirs"]);
    commit(&work, "t.txt", "t\n", "theirs");
    sh(&work, &["checkout", "-q", "done"]);
    track(&git, "theirs", "done").unwrap();
    forge.open_as("alice", "theirs", "done");
    let rows = infos(&git, &forge, &["done", "theirs"]);
    let left = residue(&rows, Some(&branch_status(&git, &forge).unwrap()));
    assert!(left.goes.is_empty());
    assert_eq!((&*left.kept[0].0, &*left.kept[0].1.source_branch), ("done", "theirs"));
    untrack(&git, "theirs").unwrap();

    let msg = delete_branch(&git, &forge, "done").unwrap();
    assert!(msg.contains("Deleted done"), "{msg}");
    assert_eq!(sh(&work, &["branch", "--show-current"]), "main");
}

#[test]
fn a_declined_pull_request_on_an_untracked_branch_is_kept_declined() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "nope"]);
    commit(&work, "n.txt", "n\n", "nope");
    submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    murdock_core::stack::untrack(&git, "nope").ok();
    forge.set_state("nope", PrState::Declined);
    let rows = infos(&git, &forge, &["nope"]);
    let nope = rows.iter().find(|i| i.branch == "nope").unwrap();
    assert_eq!(nope.state, BranchState::Declined);
    assert_eq!(nope.action(), Some(Action::Delete));
    assert!(nope.can_delete());
}

#[test]
fn a_branch_whose_remote_was_deleted_is_gone_and_cleaned_up_with_a_clean_worktree_kept_if_dirty() {
    let (t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "pushed"]);
    commit(&work, "p.txt", "p\n", "pushed");
    sh(&work, &["push", "-q", "-u", "origin", "pushed"]);
    sh(&work, &["push", "-q", "origin", "--delete", "pushed"]);
    sh(&work, &["fetch", "-q", "--prune", "origin"]);
    sh(&work, &["checkout", "-q", "main"]);
    let clean = t.path().join("wt-clean");
    let dirty = t.path().join("wt-dirty");
    sh(&work, &["worktree", "add", "-q", "-b", "clean", clean.to_str().unwrap()]);
    sh(&work, &["worktree", "add", "-q", "-b", "dirty", dirty.to_str().unwrap()]);
    std::fs::write(dirty.join("scratch.txt"), "wip").unwrap();

    let rows = infos(&git, &forge, &["pushed", "clean", "dirty"]);
    let pushed = rows.iter().find(|i| i.branch == "pushed").unwrap();
    assert!(pushed.facts.gone, "{pushed:?}");
    assert!(pushed.can_delete());
    let status = branch_status(&git, &forge).unwrap();
    assert!(status.merged_away.contains(&"clean".to_string()), "{:?}", status.merged_away);
    assert!(!status.merged_away.contains(&"main".to_string()));

    let p = plan::clean_up(&git, &forge, &["pushed".into(), "clean".into(), "dirty".into()]).unwrap();
    assert!(p.notes.iter().any(|n| n.starts_with("dirty is kept")), "{p:?}");
    let report = clean_up(&git, &forge, &["pushed".into(), "clean".into(), "dirty".into()]).unwrap();
    assert_eq!(report.done.len(), 2, "{report:?}");
    assert!(report.stopped.is_some(), "the dirty worktree is named");
    assert!(!git.branch_exists("pushed") && !git.branch_exists("clean"));
    assert!(git.branch_exists("dirty") && dirty.exists());
    assert!(!clean.exists());
}

#[test]
fn delete_branch_refuses_an_open_pull_request_and_plans_what_it_would_lose() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "open"]);
    commit(&work, "o.txt", "o\n", "open");
    submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    assert!(forge.list_open_prs().unwrap().iter().any(|p| p.source_branch == "open"));
    assert!(delete_branch(&git, &forge, "open").unwrap_err().to_string().contains("still open"));

    sh(&work, &["checkout", "-q", "-b", "local", "main"]);
    commit(&work, "l.txt", "l\n", "only here");
    sh(&work, &["checkout", "-q", "main"]);
    let p = plan::delete(&git, &forge, "local").unwrap();
    assert!(p.notes.iter().any(|n| n.contains("1 commit on local is on no remote")), "{p:?}");
}

#[test]
fn another_branch_can_be_deleted_from_a_detached_head_and_during_a_rebase() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    for branch in ["busy", "other", "last"] {
        sh(&work, &["checkout", "-q", "-b", branch, "main"]);
        commit(&work, "a.txt", branch, branch);
    }
    sh(&work, &["checkout", "-q", "--detach", "main"]);
    let deletes = |branch: &str| {
        let shown = plan::delete(&git, &forge, branch).unwrap();
        assert!(shown.blocked.is_none(), "{shown:?}");
        delete_branch(&git, &forge, branch).unwrap();
        assert!(!git.branch_exists(branch));
    };
    deletes("other");
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "a.txt", "main", "main moved");
    assert!(git.rebase_onto("main", "main~1", "busy").is_ok_and(|r| r != Rebase::Done));
    deletes("last");
    let shown = plan::delete(&git, &forge, "busy").unwrap();
    assert!(shown.blocked.is_some_and(|why| why.contains("rebase")), "the one that is rebased stays");
}

/// Git keeps the branch a bisect goes back to, and those a rebase takes along.
#[test]
fn a_branch_git_would_not_delete_is_refused_before_anything_moves() {
    for bisects in [true, false] {
        let (_t, work, git) = repo();
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        for (branch, parent) in [("under", "main"), ("over", "under")] {
            sh(&work, &["checkout", "-q", "-b", branch]);
            commit(&work, "a.txt", branch, branch);
            track(&git, branch, parent).unwrap();
        }
        if bisects {
            sh(&work, &["checkout", "-q", "under"]);
            sh(&work, &["bisect", "start"]);
            sh(&work, &["checkout", "-q", "--detach"]);
        } else {
            sh(&work, &["checkout", "-q", "main"]);
            commit(&work, "b.txt", "b", "main moved");
            sh(&work, &["checkout", "-q", "over"]);
            let stops = std::process::Command::new("git")
                .arg("-C")
                .arg(&work)
                .args(["rebase", "-q", "--update-refs", "--exec", "false", "main"])
                .output();
            assert!(!stops.unwrap().status.success());
        }
        let shown = plan::delete(&git, &forge, "under").unwrap();
        assert!(shown.blocked.is_some(), "{shown:?}");
        assert!(delete_branch(&git, &forge, "under").is_err());
        assert_eq!(Store::load(&git).unwrap().get("over").unwrap().parent, "under");
    }
}

#[test]
fn a_refused_push_lands_nothing_and_moves_nothing_here() {
    let (t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "fix"]);
    commit(&work, "f.txt", "fix\n", "fix: the thing");
    let (main, fix) = (sh(&work, &["rev-parse", "main"]), sh(&work, &["rev-parse", "fix"]));
    refuse_pushes(&t.path().join("origin.git"));

    assert!(land(&git, &murdock_core::forge::local::LocalForge::default(), "fix").is_err());
    assert_eq!(sh(&work, &["rev-parse", "main"]), main);
    assert_eq!(sh(&work, &["rev-parse", "fix"]), fix);
    assert_eq!(sh(&work, &["branch", "--show-current"]), "fix");
}

#[test]
fn a_trunk_checked_out_with_an_edit_the_landing_changes_stays_where_it_is() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "fix"]);
    commit(&work, "a.txt", "fixed\n", "fix: a");
    sh(&work, &["checkout", "-q", "main"]);
    std::fs::write(work.join("a.txt"), "mine, not committed\n").unwrap();
    let (main, fix) = (sh(&work, &["rev-parse", "main"]), sh(&work, &["rev-parse", "fix"]));

    let report = land(&git, &murdock_core::forge::local::LocalForge::default(), "fix").unwrap();
    assert_eq!(sh(&work, &["rev-parse", "origin/main"]), fix);
    assert_eq!(sh(&work, &["rev-parse", "main"]), main);
    assert_eq!(std::fs::read_to_string(work.join("a.txt")).unwrap(), "mine, not committed\n");
    assert!(
        report.left[0].says.starts_with("main was not updated: you have uncommitted changes in a.txt"),
        "{report:?}"
    );
}

#[test]
fn a_commit_made_meanwhile_keeps_the_branch_that_would_go() {
    let (t, work, git) = repo();
    let wt = t.path().join("wt-fix");
    sh(&work, &["worktree", "add", "-q", "-b", "fix", wt.to_str().unwrap()]);
    commit(&wt, "f.txt", "fix\n", "fix");
    track(&git, "fix", "main").unwrap();
    commits_while_it_pushes(&work, &wt);
    let report = land(&git, &murdock_core::forge::local::LocalForge::default(), "fix").unwrap();
    assert!(report.stopped.is_some_and(|s| s.reason.contains("fix was kept")), "landed, and it says so");
    assert_eq!(git.subjects("main", "fix").unwrap(), vec!["late"]);
    assert!(wt.exists(), "nobody took the checkout it is being worked on in");

    std::fs::remove_file(work.join(".git/hooks/pre-push")).unwrap();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    two_level(&work, &git);
    murdock_core::stack::submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    forge.set_state("feat-a", PrState::Declined);
    sh(&work, &["checkout", "-q", "main"]);
    let (git_, work_) = (unkept(&work), work.clone());
    forge.before_next("update_pr_destination", 1, move || {
        let made = git_.commit_tree("feat-a^{tree}", "feat-a", "late").unwrap();
        sh(&work_, &["update-ref", "refs/heads/feat-a", &made]);
    });
    let said = delete_branch(&git, &forge, "feat-a").unwrap_err().to_string();
    assert!(said.contains("feat-a was kept") && said.contains("feat-b now stacks on main"), "{said}");
    assert_eq!(Store::load(&git).unwrap().get("feat-b").unwrap().parent, "main", "as the host has it");
    assert_eq!(git.subjects("main", "feat-a").unwrap()[0], "late");
}

/// What the host protects is not deleted by landing it, nor by cleaning up after its merge.
#[test]
fn a_base_stays_once_it_landed_or_merged() {
    own_home();
    let (_t, work, git) = repo();
    let forge = murdock_core::forge::fake::FakeForge::new(murdock_core::forge::ProviderKind::Bitbucket);
    forge.set_shared(&["dev*"]);
    let says = "develop stays, because others build on it".to_string();
    sh(&work, &["checkout", "-qb", "develop"]);
    commit(&work, "d.txt", "d\n", "d");
    let p = plan::land(&git, &forge, "develop").unwrap();
    assert!(p.notes.contains(&says) && !p.steps.iter().any(|s| s.contains("Delete")), "{p:?}");
    let done = land(&git, &forge, "develop").unwrap();
    assert!(done.left.iter().any(|l| l.says == says) && git.branch_exists("develop"), "{done:?}");
    let on_origin = sh(&work, &["ls-remote", "origin", "refs/heads/main"]);
    assert!(on_origin.starts_with(&git.rev_parse("develop").unwrap()), "it landed");

    forge.create_pr(&murdock_core::forge::fake::opens("develop", "main")).unwrap();
    forge.set_state("develop", murdock_core::forge::PrState::Merged);
    let status = branch_status(&git, &forge).unwrap();
    assert!(
        status.keeps.as_ref() == Some(&says)
            && !plan::cleanup(&status).steps.iter().any(|s| s.contains("Delete"))
    );
    murdock_core::stack::cleanup_merged_branch(&git, &status).unwrap();
    assert!(git.branch_exists("develop") && git.current_branch().unwrap() == "main");
}
