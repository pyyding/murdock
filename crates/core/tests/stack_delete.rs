//! Deleting the branches whose work is done.

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, PrState, ProviderKind};
use murdock_core::git::Rebase;
use murdock_core::stack::{
    Action, BranchState, Store, branch_states, branch_status, clean_up, delete_branch, plan, residue,
    submit_current_branch, track, untrack,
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
fn a_clean_up_keeps_the_only_copy_and_a_dirty_worktree() {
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
    assert_eq!(report.done.len(), 1, "{report:?}");
    assert!(report.stopped.is_some(), "the dirty worktree is named");
    let at = sh(&work, &["rev-parse", "--short=7", "pushed"]);
    let why = format!(
        "pushed is kept: 1 commit on it is nowhere else: {at} “pushed”. Push pushed, or delete it if nobody needs it"
    );
    assert_eq!(report.left.iter().map(|l| l.typed()).collect::<Vec<_>>(), [why]);
    assert!(git.branch_exists("pushed") && !git.branch_exists("clean"));
    assert!(git.branch_exists("dirty") && dirty.exists());
    assert!(!clean.exists());
}

/// The one between has its work in trunk, so by itself it takes nothing along.
#[test]
fn a_clean_up_of_two_leaves_the_work_of_the_lower_to_what_stays() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    for (b, on) in [("low", "main"), ("mid", "low"), ("top", "mid")] {
        sh(&work, &["checkout", "-q", "-b", b, on]);
        commit(&work, b, b, b);
        track(&git, b, on).unwrap();
    }
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["cherry-pick", "mid"]);
    for go in [["low", "mid"], ["mid", "low"]] {
        let go = go.map(String::from);
        let plan = plan::clean_up(&git, &forge, &go).unwrap();
        let along: Vec<&String> = plan.notes.iter().filter(|n| n.contains("keeps the commits")).collect();
        assert_eq!(along, ["top keeps the commits of low"], "{plan:?}");
    }
    let report = clean_up(&git, &forge, &["low".into(), "mid".into()]).unwrap();
    assert_eq!(report.done.len(), 2, "{report:?}");
    murdock_core::stack::sync(&git, &forge).unwrap();
    let has = sh(&work, &["ls-tree", "--name-only", "top"]);
    assert!(["low", "mid", "top"].iter().all(|f| has.lines().any(|l| l == *f)), "{has}");
}

#[test]
fn a_clean_up_that_hears_nothing_from_origin_does_not_say_that_work_is_nowhere_else() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "pushed"]);
    commit(&work, "p.txt", "p\n", "pushed");
    sh(&work, &["push", "-q", "origin", "pushed"]);
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["remote", "set-url", "origin", "/nowhere/at/all.git"]);
    let report = clean_up(&git, &forge, &["pushed".into()]).unwrap();
    let why = "pushed is kept: origin did not answer, so nobody can tell that its work is elsewhere. Try again once it does";
    assert_eq!(report.left.iter().map(|l| l.says.as_str()).collect::<Vec<_>>(), [why]);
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
fn a_commit_made_meanwhile_keeps_the_branch_that_would_go() {
    let (_t, work, git) = repo();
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

/// What the host protects is not deleted by cleaning up after its merge.
#[test]
fn a_base_stays_once_it_merged() {
    own_home();
    let (_t, work, git) = repo();
    let forge = murdock_core::forge::fake::FakeForge::new(murdock_core::forge::ProviderKind::Bitbucket);
    forge.set_shared(&["dev*"]);
    let says = "develop stays, because others build on it".to_string();
    sh(&work, &["checkout", "-qb", "develop"]);
    commit(&work, "d.txt", "d\n", "d");
    sh(&work, &["push", "-q", "origin", "develop"]);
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
