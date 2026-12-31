//! Deleting the branches whose work is done.

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, PrState, ProviderKind};
use murdock_core::git::Rebase;
use murdock_core::git::fault::{Fate, during};
use murdock_core::stack::{
    Action, BranchState, Store, branch_states, branch_status, clean_up, clean_up_shown,
    cleanup::{Hold, Why, survey},
    delete_seen, plan, residue, submit_current_branch, track, untrack,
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

    let msg = deletes_here(&git, &forge, "done").unwrap();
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
    assert!(p.steps.is_empty(), "{p:?}");
    let all = ["pushed".into(), "clean".into(), "dirty".into()];
    let report = clean_up(&git, &forge, &all).unwrap();
    assert!(report.done.is_empty() && report.left.len() == 3, "no folder was named: {report:?}");
    assert!(clean.exists() && git.branch_exists("clean"));
    let seen = survey(&git, &forge, &all, Vec::new()).unwrap();
    let mut shown = seen.shown(&|_| true);
    assert_eq!(shown.trees.keys().collect::<Vec<_>>(), ["clean"], "the dirty one is not offered");
    for b in ["pushed", "dirty"] {
        shown.tips.insert(b.into(), git.rev_parse(b).unwrap());
    }
    shown.trees.insert("dirty".into(), git.worktree_of("dirty").unwrap().unwrap());
    let report = clean_up_shown(&git, &forge, &shown).unwrap();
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
    assert!(deletes_here(&git, &forge, "open").unwrap_err().to_string().contains("still open"));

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
        deletes_here(&git, &forge, branch).unwrap();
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
        assert!(deletes_here(&git, &forge, "under").is_err());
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
    let said = deletes_here(&git, &forge, "feat-a").unwrap_err().to_string();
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

/// It merged, and somebody took that off trunk again, so that its row still says merged.
#[test]
fn a_worktree_stays_with_the_only_copy() {
    own_home();
    let (t, work, git) = repo();
    let (origin, forge) = (t.path().join("origin.git"), FakeForge::new(ProviderKind::Bitbucket));
    sh(&work, &["branch", "feat"]);
    let at = t.path().join("tree");
    sh(&work, &["worktree", "add", "-q", at.to_str().unwrap(), "feat"]);
    adds(&at, "feat-1");
    track(&git, "feat", "main").unwrap();
    sh(&work, &["push", "-q", "origin", "feat"]);
    forge.create_pr(&murdock_core::forge::fake::opens("feat", "main")).unwrap();
    merges(&origin, &forge, "feat");
    sh(&origin, &["update-ref", "refs/heads/main", "main^"]);
    sh(&origin, &["update-ref", "-d", "refs/heads/feat"]);
    let seen = git.rev_parse("feat").unwrap();
    let why = murdock_core::stack::retire_worktree(&git, &forge, "feat", &seen).unwrap_err().to_string();
    assert!(why.contains("feat is kept") && why.contains("its work is nowhere else"), "{why}");
    assert!(git.branch_exists("feat") && at.exists());
}

/// A line that says what keeps the work of a branch is of all that it has, also of a commit since.
#[test]
fn what_sits_on_a_branch_is_not_said_to_keep_a_commit_it_lacks() {
    let (t, work, git) = repo();
    let (origin, forge) = (t.path().join("origin.git"), FakeForge::new(ProviderKind::Bitbucket));
    for (b, on) in [("low", "main"), ("high", "low")] {
        sh(&work, &["checkout", "-qb", b, on]);
        adds(&work, &format!("{b}-1"));
        track(&git, b, on).unwrap();
        sh(&work, &["push", "-q", "origin", b]);
        forge.create_pr(&murdock_core::forge::fake::opens(b, on)).unwrap();
    }
    merges(&origin, &forge, "low");
    sh(&origin, &["update-ref", "refs/heads/main", "main^"]);
    sh(&origin, &["update-ref", "-d", "refs/heads/low"]);
    sh(&origin, &["update-ref", "-d", "refs/heads/high"]);
    sh(&work, &["checkout", "-q", "low"]);
    adds(&work, "since");
    sh(&work, &["checkout", "-q", "main"]);
    let log = murdock_core::stack::sync(&git, &forge).unwrap();
    let said: Vec<String> = log.left.iter().filter(|l| l.branch == "low").map(|l| l.typed()).collect();
    assert!(said.len() == 1 && said[0].contains("its work is nowhere else"), "{log:?}");
}

/// Trunk moved on since the merge. The plan said that it is kept then, and that the checkout goes to trunk.
#[test]
fn leaving_a_merged_branch_goes_to_trunk_also_where_the_branch_stays() {
    own_home();
    let (t, work, git) = repo();
    let (origin, forge) = (t.path().join("origin.git"), FakeForge::new(ProviderKind::Bitbucket));
    sh(&work, &["checkout", "-qb", "feat"]);
    adds(&work, "feat-1");
    track(&git, "feat", "main").unwrap();
    sh(&work, &["push", "-q", "origin", "feat"]);
    forge.create_pr(&murdock_core::forge::fake::opens("feat", "main")).unwrap();
    merges(&origin, &forge, "feat");
    puts_on(&origin, "main", "later");
    let status = branch_status(&git, &forge).unwrap();
    let said = murdock_core::stack::cleanup_merged_branch(&git, &status).unwrap();
    let want = "on main; feat stays, as its files are not the same as main's. A sync deletes it if main has its work";
    assert_eq!(said, want);
    assert!(git.branch_exists("feat") && git.current_branch().unwrap() == "main");
    assert_eq!(git.rev_parse("main").unwrap(), sh(&origin, &["rev-parse", "main"]));
    let log = murdock_core::stack::sync(&git, &forge).unwrap();
    assert!(!git.branch_exists("feat"), "{log:?}");
}

/// What the window and the command say before anybody presses, of one branch of each kind.
#[test]
fn a_survey_says_why_each_may_go_and_where_its_work_is() {
    let (t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let made = |b: &str, on: &str| {
        sh(&work, &["checkout", "-q", "-b", b, on]);
        commit(&work, &format!("{b}.txt"), "x\n", b);
        track(&git, b, on).unwrap();
    };
    for b in ["squashed", "declined", "alone", "dirty"] {
        made(b, "main");
        submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    }
    made("plain", "main");
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["merge", "-q", "--ff-only", "plain"]);
    for b in ["squashed", "dirty"] {
        sh(&work, &["merge", "-q", "--squash", b]);
        sh(&work, &["commit", "-qm", b]);
        forge.set_merge_commit(b, &sh(&work, &["rev-parse", "HEAD"]));
        forge.set_state(b, PrState::Merged);
    }
    sh(&work, &["push", "-q", "origin", "main"]);
    forge.set_state("declined", PrState::Declined);
    forge.set_state("alone", PrState::Declined);
    sh(&work, &["push", "-q", "origin", "--delete", "alone"]);
    let dirty = t.path().join("wt-dirty");
    sh(&work, &["worktree", "add", "-q", dirty.to_str().unwrap(), "dirty"]);
    std::fs::write(dirty.join("scratch.txt"), "wip").unwrap();

    let names = ["alone", "declined", "dirty", "plain", "squashed"].map(String::from);
    let all = survey(&git, &forge, &names, Vec::new()).unwrap();
    let goes: Vec<_> = all.goes.iter().map(|g| (&*g.branch, g.why, g.kept_in.as_deref())).collect();
    let (main, there) = (Some("main"), Some("origin/declined"));
    let want =
        [("squashed", Why::Merged, main), ("plain", Why::OnTrunk, main), ("declined", Why::Declined, there)];
    assert_eq!(goes, want, "{all:?}");
    let mut stays: Vec<_> = all.stays.iter().map(|s| (&*s.branch, s.hold)).collect();
    stays.sort();
    assert_eq!(stays, [("alone", Hold::OnlyCopy), ("dirty", Hold::Uncommitted)], "{all:?}");
    let [touches, first, left] = all.says(&|g| g.why.picked());
    assert_eq!(touches, "Only branches on this computer go. Nothing on the host changes.");
    assert_eq!(first, "1 branch goes. Its work is on main.");
    let why = "1 may have the only copy of its work and 1 has changes that are not committed";
    assert_eq!(left, format!("2 finished ones stay: {why}."));
    assert_eq!(all.says(&|_| true)[1], "3 branches go. Their work is on main and origin/declined.");

    // Only what was picked goes, and one that moved since it was shown stays.
    let shown = all.shown(&|g| g.why != Why::Declined);
    sh(&work, &["checkout", "-q", "plain"]);
    commit(&work, "more.txt", "more\n", "more");
    sh(&work, &["checkout", "-q", "main"]);
    let report = clean_up_shown(&git, &forge, &shown).unwrap();
    assert_eq!(report.done.len(), 1, "{report:?}");
    assert!(report.left[0].says.starts_with("plain is kept: it has moved"), "{report:?}");
    assert!(!git.branch_exists("squashed"));
    assert!(names.iter().filter(|b| *b != "squashed").all(|b| git.branch_exists(b)));
}

/// Between the last look and git's own delete, `does` once.
fn as_it_goes<T>(does: impl Fn() + 'static, run: impl FnOnce() -> T) -> T {
    let mut done = false;
    let fate = move |step: &str| {
        if !done && step.contains("feat") && (step.contains("branch -D") || step.contains("update-ref -d")) {
            done = true;
            does();
        }
        Fate::Go
    };
    during(fate, run).unwrap()
}

#[test]
fn a_branch_that_got_a_commit_or_a_checkout_as_it_was_deleted_stays() {
    for late in ["commit", "worktree", "nothing"] {
        let (t, work, git) = repo();
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        sh(&work, &["checkout", "-q", "-b", "feat"]);
        adds(&work, "f.txt");
        track(&git, "feat", "main").unwrap();
        murdock_core::stack::submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
        sh(&work, &["checkout", "-q", "main"]);
        merges(&t.path().join("origin.git"), &forge, "feat");
        let (at, side) = (work.clone(), t.path().join("side"));
        let does = move || match late {
            "commit" => {
                let made = sh(&at, &["commit-tree", "feat^{tree}", "-p", "feat", "-m", "late"]);
                sh(&at, &["update-ref", "refs/heads/feat", &made]);
            }
            "worktree" => drop(sh(&at, &["worktree", "add", "-q", side.to_str().unwrap(), "feat"])),
            _ => {}
        };
        let said = as_it_goes(does, || murdock_core::stack::sync(&git, &forge)).unwrap();
        let said = format!("{said:?}");
        assert_eq!(git.branch_exists("feat"), late != "nothing", "{late}: {said}");
        if late == "nothing" {
            assert!(
                !git_ok(&work, &["config", "--get-regexp", "^branch\\.feat\\."]),
                "it follows origin still"
            );
        } else {
            assert!(said.contains("feat stays"), "{late}: {said}");
        }
    }
}

#[test]
fn a_delete_names_the_commit_that_was_shown() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    adds(&work, "f.txt");
    let shown = plan::delete(&git, &forge, "feat").unwrap().pin.unwrap();
    adds(&work, "late");
    let said = delete_seen(&git, &forge, "feat", shown.here("feat").unwrap()).unwrap_err().to_string();
    assert_eq!(said, "feat has a commit since. Try again");
    assert_eq!(sh(&work, &["log", "-1", "--format=%s", "feat"]), "late");
}

/// A name that stands for another branch goes by itself.
#[test]
fn deleting_a_name_for_another_branch_leaves_that_branch() {
    let (_t, work, git) = repo();
    sh(&work, &["branch", "real"]);
    sh(&work, &["symbolic-ref", "refs/heads/alias", "refs/heads/real"]);
    git.delete_branch("alias", &git.rev_parse("alias").unwrap()).unwrap();
    assert!(git.branch_exists("real") && !git.branch_exists("alias"));
}

/// Another git holds the name.
#[test]
fn a_locked_branch_stays_in_words_that_are_not_only_gits() {
    let (_t, work, git) = repo();
    sh(&work, &["branch", "feat"]);
    let tables = work.join(".git/reftable");
    let lock = if tables.is_dir() { tables.join("tables.list") } else { work.join(".git/refs/heads/feat") };
    std::fs::write(lock.with_added_extension("lock"), "").unwrap();
    let said = format!("{:#}", git.delete_branch("feat", &git.rev_parse("feat").unwrap()).unwrap_err());
    assert!(git.branch_exists("feat"));
    assert!(said.starts_with("git update-ref failed: "), "{said}");
    assert_ne!(murdock_core::notice::plain(&said), said);
}
