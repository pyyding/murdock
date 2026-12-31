//! Submit and push: getting a branch and the stack above it onto the host.

use std::path::Path;
use std::sync::Arc;

use murdock_core::config::RepoRef;
use murdock_core::forge::cache::Cached;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::fake::opens;
use murdock_core::forge::{Forge, PrState, ProviderKind, stack_order};
use murdock_core::git::Git;
use murdock_core::git::journal::{self, By, Recording};
use murdock_core::stack::{
    Action, BranchState, PrField, branch_states, fold, local_prs, offers, plan, pr_text, pull_remote, rename,
    resubmit, set_pr_text, submit_local, sync, untrack,
};
use murdock_core::stack::{
    Restacked, Store, Submitted, Yes, push_branch_with, push_over_seen, said::push_sentence, submit_stack,
    track,
};

mod support;
use support::*;

/// Somebody else pushes a commit that changes no file to feat-b. Says which it is.
fn theirs_on_b(work: &Path) -> String {
    mates_commit(&work.with_file_name("origin.git"), "feat-b", "theirs", &[])
}

/// The audit's: a teammate restacked it by hand, or took an undo back, and the host was named for it.
#[test]
fn a_restack_by_a_teammate_is_not_said_to_be_the_hosts() {
    let (t, work, git, forge) = support::pushed(ProviderKind::Bitbucket);
    let mate = t.path().join("mate");
    sh(t.path(), &["clone", "-q", "-b", "feat-b", "origin.git", "mate"]);
    let theirs = |args: &[&str]| {
        sh(&mate, &[&["-c", "user.name=Mate", "-c", "user.email=mate@example.com"], args].concat())
    };
    theirs(&["checkout", "-q", "main"]);
    theirs(&["commit", "-q", "--allow-empty", "-m", "elsewhere"]);
    theirs(&["checkout", "-q", "feat-b"]);
    theirs(&["rebase", "-q", "--onto", "main", "origin/feat-a"]);
    theirs(&["push", "-q", "-f", "origin", "feat-b"]);
    let why = format!("{:#}", push_branch(&git, "feat-b").unwrap_err());
    let to = "Pull feat-b to take that, or force push it to put yours there";
    assert_eq!(why, format!("origin has feat-b with the same commits on another base. {to}"));
    pull_remote(&git, "feat-b").unwrap();
    assert_eq!(sh(&work, &["rev-parse", "feat-b"]), theirs(&["rev-parse", "feat-b"]));

    // Nor where trunk itself once merged into another.
    forge.create_pr(&opens("main", "release")).unwrap();
    forge.set_state("main", PrState::Merged);
    theirs(&["fetch", "-q"]);
    theirs(&["checkout", "-q", "feat-a"]);
    theirs(&["rebase", "-q", "--onto", "main", "feat-a~1"]);
    theirs(&["push", "-q", "-f", "origin", "feat-a"]);
    let pushed = push_branch_with(&git, Some(&forge), "feat-a", &Yes::default());
    let why = format!("{:#}", pushed.unwrap_err());
    assert!(why.contains("origin has feat-a with the same commits on another base"), "{why}");
}

#[test]
fn a_push_opens_only_the_pull_request_it_was_asked_for_and_leaves_an_open_parent_alone() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(ProviderKind::Bitbucket);

    // feat-b sits on feat-a, which the host has never seen. Opening feat-a's pull request on
    // feat-b's behalf would send up a title and description nobody read, so the push stops
    // before anything leaves the machine and names the branch to push first.
    let err = submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap_err();
    let says = format!("{err:#}");
    assert!(says.contains("feat-a has no pull request yet"), "{says}");
    assert!(forge.list_open_prs().unwrap().is_empty(), "a pull request was opened anyway");
    assert!(git.remote_tip("origin", "feat-a").is_none(), "feat-a reached origin anyway");
    assert!(git.remote_tip("origin", "feat-b").is_none(), "feat-b reached origin anyway");

    sh(&work, &["checkout", "-q", "feat-a"]);
    let bottom = submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    assert_eq!(bottom.len(), 1);
    assert!(matches!(bottom[0], Submitted::Created(_)));
    assert_eq!(bottom[0].pr().unwrap().destination_branch, "main");
    assert_eq!(bottom[0].pr().unwrap().title, "a: add two");

    sh(&work, &["checkout", "-q", "feat-b"]);
    let out = submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    assert_eq!(out.len(), 1, "feat-a has a pull request, and nobody named it");
    assert!(matches!(out[0], Submitted::Created(_)));
    assert_eq!(out[0].pr().unwrap().source_branch, "feat-b");
    assert_eq!(out[0].pr().unwrap().destination_branch, "feat-a");
    assert_eq!(sh(&work, &["rev-parse", "origin/feat-b"]), sh(&work, &["rev-parse", "feat-b"]));

    let again = submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    assert!(again.iter().all(|s| matches!(s, Submitted::Open { sent: false, .. })));

    // An untracked branch still gets a single PR onto trunk.
    sh(&work, &["checkout", "-q", "-b", "loose", "main"]);
    commit(&work, "d.txt", "dee\n", "loose: add dee");
    let one = submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].pr().unwrap().destination_branch, "main");
    assert_eq!(stack_order(&forge.list_open_prs().unwrap()).len(), 3);
}

/// A fresh clone: `develop` is on origin alone, so no sync tracks the branch, and its push took it to trunk.
#[test]
fn a_push_of_an_untracked_branch_leaves_its_pull_request_where_it_goes() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "develop"]);
    commit(&work, "d.txt", "d\n", "develop: one");
    sh(&work, &["checkout", "-q", "-b", "fix"]);
    commit(&work, "f.txt", "f\n", "fix: one");
    sh(&work, &["push", "-q", "origin", "develop", "fix"]);
    submit_local(&git, &forge, "fix", "develop", false, &asks_nobody(&git)).unwrap();
    sh(&work, &["branch", "-q", "-D", "develop"]);
    murdock_core::stack::untrack(&git, "fix").ok();
    commit(&work, "g.txt", "g\n", "fix: two");

    let out = submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    assert!(matches!(out[0], Submitted::Open { sent: true, .. }), "{out:?}");
    assert_eq!(forge.pr("fix").destination_branch, "develop");
    assert_eq!(forge.calls("update_pr_destination"), 0);
}

/// "#523 already open" after a push read as an attempt to open it again.
#[test]
fn a_push_to_an_open_pull_request_asks_the_host_to_open_nothing_and_says_what_went() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    let asked = || {
        let writes = ["create_pr", "update_pr_destination", "update_pr_text"];
        writes.map(|call| forge.calls(call))
    };
    let before = asked();
    let says = |done: &[Submitted]| push_sentence(done);
    let notes = || plan::push(&git, &forge, "feat-b", None).unwrap().notes;
    let steps = || plan::push(&git, &forge, "feat-b", None).unwrap().steps;

    // Only the top has something new.
    commit(&work, "b2.txt", "more\n", "b: second commit");
    assert_eq!(notes(), ["#2 gets your new commit: b: second commit"]);
    assert_eq!(steps(), ["Push feat-b to origin"]);
    let top = resubmit(&git, &forge, "feat-b", false, &asks_nobody(&git)).unwrap();
    assert_eq!(says(&top).as_deref(), Some("Pushed #2"));
    assert!(matches!(top[..], [Submitted::Open { sent: true, .. }]));

    // Nothing has.
    assert_eq!((notes(), steps()), (vec!["Nothing new to push".to_string()], Vec::<String>::new()));
    assert_eq!(says(&resubmit(&git, &forge, "feat-b", false, &asks_nobody(&git)).unwrap()), None);

    // Both have, the top by a rewrite.
    sh(&work, &["checkout", "-q", "feat-a"]);
    commit(&work, "a2.txt", "more\n", "a: second commit");
    assert!(matches!(restack(&git, "feat-b").unwrap(), Restacked::Done(_)));
    let rewritten = "Force push: origin/feat-b is rewritten with the commits here";
    let along = "#2 takes along 1 commit of feat-a that is not pushed: a: second commit. Push feat-a first to keep it \
                 out of #2";
    assert_eq!(notes(), [along, rewritten]);
    let both = submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    assert_eq!(says(&both).as_deref(), Some("Pushed #1 and #2"));

    assert_eq!(asked(), before, "the host was asked to open or change a pull request");
}

/// Origin with no code host to open a pull request on (a folder, or a host no account reaches):
/// Push sends the stack to origin, opens nothing, and every local pull request stays local. The
/// plan says so before, and opens nothing in its steps.
#[test]
fn with_no_host_a_push_goes_to_origin_and_the_pull_requests_stay_local() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = murdock_core::forge::local::LocalForge::default();

    let plan = murdock_core::stack::plan::push(&git, &forge, "feat-b", Some("feat-a")).unwrap();
    assert_eq!(plan.blocked, None);
    assert_eq!(plan.steps, ["Push feat-a, feat-b to origin"]);
    assert!(
        plan.notes.iter().any(|n| n.starts_with("No pull request is opened") && n.contains("feat-a, feat-b")),
        "{:?}",
        plan.notes
    );

    let out = submit_local(&git, &forge, "feat-b", "feat-a", false, &asks_nobody(&git)).unwrap();
    assert!(!out.is_partial(), "{out:?}");
    let kept: Vec<(&str, &str)> = out
        .iter()
        .map(|s| match s {
            Submitted::Kept { branch, destination, sent: true } => (branch.as_str(), destination.as_str()),
            other => panic!("opened on no host: {other:?}"),
        })
        .collect();
    assert_eq!(kept, [("feat-a", "main"), ("feat-b", "feat-a")]);
    for b in ["feat-a", "feat-b"] {
        assert_eq!(git.remote_tip("origin", b), Some(sh(&work, &["rev-parse", b])), "{b} is not on origin");
    }
    let local: Vec<String> =
        local_prs(&git, &forge, &Store::load(&git).unwrap()).unwrap().into_iter().map(|l| l.branch).collect();
    assert_eq!(local, ["feat-a", "feat-b"], "the local pull requests are still local");
}

#[test]
fn local_prs_are_tracked_branches_without_an_open_pr() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    commit(&work, "b2.txt", "more\n", "b: second commit");
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let store = Store::load(&git).unwrap();

    let local = local_prs(&git, &forge, &store).unwrap();
    assert_eq!(local.iter().map(|l| l.branch.as_str()).collect::<Vec<_>>(), vec!["feat-a", "feat-b"]);
    assert_eq!(local[0].title, "a: add two");
    assert_eq!(local[0].commits, 1);
    assert_eq!(local[1].parent.as_deref(), Some("feat-a"));
    assert_eq!(local[1].commits, 2);
    assert_eq!(local[1].title, "b: add bee", "oldest commit names a multi-commit PR");
    assert!(
        local[1].description.contains("- b: add bee") && local[1].description.contains("- b: second commit")
    );
    assert!(!local[0].needs_restack);
    let order: Vec<(usize, &str)> =
        stack_order(&local).iter().map(|(d, l)| (*d, l.branch.as_str())).collect();
    assert_eq!(order, vec![(0, "feat-a"), (1, "feat-b")]);

    let out = submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    assert_eq!(out.len(), 2);
    assert_eq!(out[1].pr().unwrap().title, "b: add bee");
    assert!(out[1].pr().unwrap().description.contains("- b: second commit"));
    assert!(local_prs(&git, &forge, &store).unwrap().is_empty(), "submitted PRs are no longer local");

    forge.set_state("feat-a", PrState::Declined);
    let again = local_prs(&git, &forge, &store).unwrap();
    assert_eq!(again.len(), 1, "a declined PR makes the branch local again");
    let store = Store::load(&git).unwrap();
    assert_eq!(pr_text(&git, &store, "feat-a", Some("main")).unwrap().1, 1);
    sh(&work, &["checkout", "-q", "-b", "empty", "feat-b"]);
    let (msg, n) = pr_text(&git, &store, "empty", Some("feat-b")).unwrap();
    assert_eq!(n, 0);
    assert!(msg.subject.contains("no commits yet"), "{}", msg.subject);
}

#[test]
fn a_new_branch_on_trunk_has_no_commits_yet_and_a_landed_one_is_merged() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let title = |b: &str| pr_text(&git, &Store::load(&git).unwrap(), b, Some("main")).unwrap().0.subject;

    // Made from trunk and tracked: trunk holds its tip, and it has had nothing of its own.
    sh(&work, &["checkout", "-q", "-b", "task", "main"]);
    track(&git, "task", "main").unwrap();
    assert_eq!(title("task"), "task (no commits yet)");
    // Untracked, the same.
    sh(&work, &["checkout", "-q", "-b", "loose", "main"]);
    assert_eq!(title("loose"), "loose (no commits yet)");

    // Its one commit reached trunk: that is merged.
    sh(&work, &["checkout", "-q", "task"]);
    commit(&work, "t.txt", "tee\n", "task: add tee");
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["merge", "-q", "--ff-only", "task"]);
    sh(&work, &["push", "-q", "origin", "main"]);
    assert_eq!(title("task"), "task (merged into main)");

    // Made from this trunk while origin's has moved on: still nothing of its own.
    sh(&work, &["checkout", "-q", "-b", "fresh", "main"]);
    sh(&work, &["checkout", "-q", "-b", "ahead", "main"]);
    commit(&work, "o.txt", "oh\n", "on origin");
    sh(&work, &["push", "-q", "origin", "ahead:main"]);
    sh(&work, &["fetch", "-q", "origin"]);
    assert_eq!(title("fresh"), "fresh (no commits yet)");
}

#[test]
fn push_refuses_to_overwrite_a_branch_someone_else_moved() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);

    let theirs = theirs_on_b(&work);

    sh(&work, &["commit", "-q", "--allow-empty", "-m", "b: amend"]);
    let err = submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap_err();
    assert!(
        format!("{err:#}").contains("1 commit feat-b here does not: theirs. Pull feat-b first"),
        "{err:#}"
    );
    assert_eq!(sh(&work, &["ls-remote", "origin", "refs/heads/feat-b"]), theirs + "\trefs/heads/feat-b");
}

/// What sits on a stack that merged is rebased by GitHub itself. A push says so and sends nothing, and Sync
/// takes all of it, whatever landed on trunk since, and though an earlier Sync restacked it too.
#[test]
fn sync_takes_the_stack_the_host_rebased_after_a_merge() {
    for (later, synced) in [(false, false), (true, false), (false, true)] {
        let (_t, work, git) = repo();
        two_level(&work, &git);
        sh(&work, &["checkout", "-q", "-b", "feat-c"]);
        commit(&work, "c.txt", "sea\n", "c: add sea");
        track(&git, "feat-c", "feat-b").unwrap();
        let forge = FakeForge::new(ProviderKind::GitHub);
        submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
        let was = sh(&work, &["rev-parse", "feat-a"]);
        forge.set_source_commit("feat-a", &was);

        let host = work.parent().unwrap().join("host");
        sh(work.parent().unwrap(), &["clone", "-q", "origin.git", "host"]);
        let on_host = |args: &[&str]| sh(&host, args);
        on_host(&["merge", "-q", "--squash", "origin/feat-a"]);
        on_host(&["commit", "-q", "-m", "a: add two (#1)"]);
        on_host(&["push", "-q", "origin", "main"]);
        forge.set_state("feat-a", PrState::Merged);
        forge.set_destination("feat-b", "main");
        if synced {
            sync(&git, &forge).unwrap();
        }
        for (b, under, base) in [("feat-b", &*was, "main"), ("feat-c", "origin/feat-b", "feat-b")] {
            let under = if synced { format!("origin/{b}^") } else { under.to_string() };
            on_host(&["fetch", "-q", "origin"]);
            on_host(&["checkout", "-q", "-B", b, &format!("origin/{b}")]);
            on_host(&["-c", "user.name=Host", "rebase", "-q", "--force-rebase", "--onto", base, &under]);
        }
        on_host(&["push", "-q", "-f", "origin", "feat-b", "feat-c"]);
        let theirs = on_host(&["rev-parse", "feat-b", "feat-c"]);
        if later {
            on_host(&["checkout", "-q", "main"]);
            commit(&host, "later.txt", "later\n", "somebody else's");
            on_host(&["push", "-q", "origin", "main"]);
        }

        let pushed = push_branch_with(&git, Some(&forge), "feat-b", &Yes::default());
        let why = format!("{:#}", pushed.unwrap_err());
        // Once a sync took feat-a away, nothing here says that a merge was why.
        let told = match synced {
            false => "the host rebased feat-b on origin",
            true => "origin has feat-b with the same commits on another base. Pull feat-b to take that",
        };
        assert!(why.contains(told) && (synced || why.contains("sync` takes its copy")), "{why}");
        let report = sync(&git, &forge).unwrap();
        assert_eq!(report.stopped, None, "{later} {synced}");
        let heads = sh(&work, &["rev-parse", "feat-b", "feat-c"]);
        assert_eq!(sh(&work, &["ls-remote", "origin", "feat-b", "feat-c"]).lines().count(), 2);
        assert_eq!(sh(&work, &["rev-parse", "origin/feat-b", "origin/feat-c"]), heads);
        assert_eq!(heads == theirs, !later, "the host's own commits, where nothing landed after them");
        let own = sh(&work, &["log", "--format=%s", "main..feat-c"]);
        assert_eq!(own, "c: add sea\nb: add bee");
        assert!(push_branch(&git, "feat-c").is_ok());
    }
}

/// With a commit more here it is no copy of the host's, and Pull puts that on top of what the host made.
#[test]
fn a_branch_that_grew_here_is_pulled_after_the_host_rebased_it() {
    let (_t, work, git, forge) = pushed(ProviderKind::GitHub);
    let was = sh(&work, &["rev-parse", "feat-a"]);
    forge.set_source_commit("feat-a", &was);
    commit(&work, "b2.txt", "more\n", "b: more");
    let host = work.parent().unwrap().join("host");
    sh(work.parent().unwrap(), &["clone", "-q", "origin.git", "host"]);
    sh(&host, &["merge", "-q", "--squash", "origin/feat-a"]);
    sh(&host, &["commit", "-q", "-m", "a: add two (#1)"]);
    sh(&host, &["checkout", "-q", "feat-b"]);
    sh(&host, &["rebase", "-q", "--onto", "main", &was]);
    sh(&host, &["push", "-q", "-f", "origin", "main", "feat-b"]);
    forge.set_state("feat-a", PrState::Merged);
    forge.set_destination("feat-b", "main");

    let stopped = sync(&git, &forge).unwrap().stopped.unwrap();
    assert!(stopped.reason.contains("Pull feat-b first, then run `"), "{}", stopped.reason);
    pull_remote(&git, "feat-b").unwrap();
    assert_eq!(sync(&git, &forge).unwrap().stopped, None);
    assert_eq!(sh(&work, &["log", "--format=%s", "main..feat-b"]), "b: more\nb: add bee");
    push_branch(&git, "feat-b").unwrap();
    assert_eq!(git.rev_parse("origin/feat-b").unwrap(), git.rev_parse("feat-b").unwrap());
}

/// A commit whose author alone was set right is the same work to nobody but a comparison: the one here goes.
#[test]
fn a_corrected_author_is_pushed_though_the_reflog_is_gone() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    push_branch(&git, "feat-a").unwrap();
    push_branch(&git, "feat-b").unwrap();
    sh(&work, &["commit", "-q", "--amend", "--no-edit", "--author=Right One <right@example.com>"]);
    let mine = git.rev_parse("feat-b").unwrap();
    sh(&work, &["reflog", "expire", "--expire=now", "--all"]);
    push_branch(&git, "feat-b").unwrap();
    assert_eq!(git.rev_parse("feat-b").unwrap(), mine);
    assert!(sh(&work, &["ls-remote", "origin", "feat-b"]).starts_with(&mine));
}

/// It is the address a push goes to that says where its branches are.
#[test]
fn a_push_address_of_its_own_is_the_one_looked_at() {
    let (t, work, git) = repo();
    sh(t.path(), &["init", "-q", "--bare", "fork.git"]);
    let fork = t.path().join("fork.git");
    sh(&work, &["config", "remote.origin.pushurl", fork.to_str().unwrap()]);
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    let mut last = None;
    for n in ["1", "2", "3"] {
        commit(&work, "f.txt", n, n);
        let (_, record) = journal::recorded(&Git::open(&work).unwrap(), By::Command, "push", |git| {
            push_branch(git, "feat")
        })
        .unwrap();
        assert_eq!(sh(&fork, &["rev-parse", "feat"]), git.rev_parse("feat").unwrap());
        last = record.entry;
    }
    journal::undo(&git, &last.unwrap()).unwrap();
    assert_eq!(sh(&fork, &["log", "-1", "--format=%s", "feat"]), "2");
    // Somebody else's commit there is found there.
    let theirs = sh(&fork, &["commit-tree", "feat^{tree}", "-p", "feat", "-m", "theirs"]);
    sh(&fork, &["update-ref", "refs/heads/feat", &theirs]);
    let why = format!("{:#}", push_branch(&git, "feat").unwrap_err());
    assert!(why.contains("1 commit feat here does not: theirs"), "{why}");
}

/// What is not at the push address may well be where origin fetches from.
#[test]
fn a_push_address_of_its_own_says_nothing_of_where_origin_has_a_branch() {
    let (t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "f.txt", "f\n", "feat: one");
    track(&git, "feat", "main").unwrap();
    push_branch(&git, "feat").unwrap();
    sh(t.path(), &["init", "-q", "--bare", "fork.git"]);
    sh(&work, &["config", "remote.origin.pushurl", t.path().join("fork.git").to_str().unwrap()]);
    assert_eq!(sync(&git, &FakeForge::new(ProviderKind::Bitbucket)).unwrap().stopped, None);
    assert_eq!(git.rev_parse("origin/feat").unwrap(), git.rev_parse("feat").unwrap());
}

#[test]
fn a_login_in_the_push_address_is_not_said() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    sh(&work, &["config", "remote.origin.pushurl", "http://me:hidden@127.0.0.1:1/fork.git"]);
    let why = format!("{:#}", push_branch(&git, "feat").unwrap_err());
    assert!(why.contains("127.0.0.1:1/fork.git") && !why.contains("hidden"), "{why}");
}

/// `git ls-remote` takes a name for the end of one. Git itself pushes no `feat` beside that one.
#[test]
fn a_branch_whose_name_ends_in_this_ones_is_another() {
    let (_t, work, git) = repo();
    sh(&work, &["push", "-q", "origin", "main:refs/heads/refs/heads/feat"]);
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "f.txt", "f\n", "feat: one");
    track(&git, "feat", "main").unwrap();
    assert_eq!(restack(&git, "feat").unwrap(), Restacked::Done(Vec::new()));
}

/// Looking again shows what stopped it, so the second try can go.
#[test]
fn a_push_over_that_was_stopped_is_planned_anew_on_what_origin_has() {
    let (t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "f.txt", "f\n", "feat: one");
    push_branch(&git, "feat").unwrap();
    let origin = t.path().join("origin.git");
    let theirs = sh(&origin, &["commit-tree", "feat^{tree}", "-p", "feat", "-m", "theirs"]);
    sh(&origin, &["update-ref", "refs/heads/feat", &theirs]);
    commit(&work, "g.txt", "g\n", "feat: two");
    let shown = git.rev_parse("origin/feat").unwrap();
    let why = push_over_seen(&git, None, "feat", &shown, &Yes::default()).unwrap_err().to_string();
    assert!(why.contains("Look again"), "{why}");
    let shown = git.rev_parse("origin/feat").unwrap();
    assert_eq!(shown, theirs);
    push_over_seen(&git, None, "feat", &shown, &Yes::default()).unwrap();
}

/// Origin had `team` once and has `team/one` now, which cannot be noted here beside it.
#[test]
fn a_name_from_before_keeps_no_push_back() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["push", "-q", "origin", "main:team"]);
    let origin = work.parent().unwrap().join("origin.git");
    sh(&origin, &["update-ref", "-d", "refs/heads/team"]);
    for b in ["team/one", "other"] {
        sh(&work, &["checkout", "-q", "-b", b, "main"]);
        commit(&work, "f.txt", b, "first");
        sh(&origin, &["fetch", "-q", work.to_str().unwrap(), &format!("{b}:{b}")]);
        commit(&work, "f.txt", &format!("{b} more"), "second");
        track(&git, b, "main").unwrap();
    }
    assert_eq!(submit_all(&git, &forge, &asks_nobody(&git)).unwrap().stopped, None);
    for b in ["team/one", "other"] {
        assert_eq!(sh(&origin, &["rev-parse", b]), git.rev_parse(b).unwrap());
    }
    // And somebody else's commit on it is still found.
    let theirs = sh(&origin, &["commit-tree", "team/one^{tree}", "-p", "team/one", "-m", "theirs"]);
    sh(&origin, &["update-ref", "refs/heads/team/one", &theirs]);
    let why = format!("{:#}", push_branch(&git, "team/one").unwrap_err());
    assert!(why.contains("1 commit team/one here does not: theirs"), "{why}");
}

#[test]
fn a_push_sends_no_tag_nobody_named() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["config", "push.followTags", "true"]);
    sh(&work, &["tag", "-a", "v1", "-m", "v1", "feat-a"]);
    push_branch(&git, "feat-b").unwrap();
    assert_eq!(sh(&work, &["ls-remote", "--tags", "origin"]), "");
}

#[test]
fn a_push_of_all_names_the_stack_that_is_behind_and_plans_the_rest() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "-b", "other", "main"]);
    commit(&work, "o.txt", "oh\n", "o: add oh");
    track(&git, "other", "main").unwrap();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    commit(&work, "o.txt", "oh oh\n", "o: more");
    let origin = work.parent().unwrap().join("origin.git");
    let theirs = sh(&origin, &["commit-tree", "feat-b^{tree}", "-p", "feat-b", "-m", "theirs"]);
    sh(&origin, &["update-ref", "refs/heads/feat-b", &theirs]);
    sh(&work, &["fetch", "-q"]);

    let plan = murdock_core::stack::plan::push_all(&git, &forge).unwrap();
    assert_eq!((plan.blocked, plan.steps), (None, vec!["Push other to origin".to_string()]));
    let says = "origin/feat-b has 1 commit feat-b here does not: theirs. Pull feat-b first";
    assert!(plan.notes.contains(&format!("feat-a, feat-b stay: {says}")), "{:?}", plan.notes);
    let report = submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    assert!(report.stopped.unwrap().describe().contains(says));
    assert_eq!(sh(&origin, &["rev-parse", "other"]), git.rev_parse("other").unwrap());
    assert_eq!(sh(&origin, &["rev-parse", "feat-b"]), theirs);

    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["branch", "-q", "-D", "other"]);
    assert_eq!(murdock_core::stack::plan::push_all(&git, &forge).unwrap().blocked.as_deref(), Some(says));
}

#[test]
fn a_pr_with_unverified_author_can_receive_an_exact_head_fast_forward() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feature"]);
    commit(&work, "feature.txt", "one\n", "feature: start");
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    forge.set_author("feature", "alice");
    forge.set_source_commit("feature", &git.rev_parse("origin/feature").unwrap());
    commit(&work, "feature.txt", "one\ntwo\n", "feature: more");

    let infos = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
    let row = infos.iter().find(|i| i.branch == "feature").unwrap();
    assert_eq!(row.state, BranchState::Unpushed { ahead: 1 });
    resubmit(&git, &forge, "feature", false, &asks_nobody(&git)).unwrap();
    assert_eq!(git.rev_parse("origin/feature").unwrap(), git.rev_parse("feature").unwrap());
}

#[test]
fn an_unverified_authors_pr_cannot_be_rewritten_or_retargeted() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    let host_head = git.rev_parse("origin/feat-b").unwrap();
    forge.set_author("feat-b", "alice");
    forge.set_source_commit("feat-b", &host_head);
    sh(&work, &["reset", "--hard", "feat-a"]);
    commit(&work, "b2.txt", "different\n", "b: rewritten");

    let err = resubmit(&git, &forge, "feat-b", false, &asks_nobody(&git)).unwrap_err();
    assert!(format!("{err:#}").contains("not pushing over someone else's branch"), "{err:#}");
    assert_eq!(git.rev_parse("origin/feat-b").unwrap(), host_head);
}

#[test]
fn an_unverified_authors_pr_gets_its_own_fast_forward_and_nothing_below_it() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    let a_on_origin = sh(&work, &["rev-parse", "origin/feat-a"]);
    forge.set_author("feat-b", "alice");
    forge.set_source_commit("feat-b", &sh(&work, &["rev-parse", "origin/feat-b"]));
    sh(&work, &["checkout", "-q", "feat-a"]);
    commit(&work, "a2.txt", "a2\n", "a: more");
    sh(&work, &["checkout", "-q", "feat-b"]);
    commit(&work, "b2.txt", "b2\n", "b: more");

    resubmit(&git, &forge, "feat-b", false, &asks_nobody(&git)).unwrap();
    assert_eq!(sh(&work, &["rev-parse", "origin/feat-b"]), sh(&work, &["rev-parse", "feat-b"]));
    assert_eq!(sh(&work, &["rev-parse", "origin/feat-a"]), a_on_origin);
}

#[test]
fn an_unverified_authors_pr_is_pushed_only_from_the_hosts_head_and_never_retargeted() {
    let (_t, work, git) = repo();
    sh(&work, &["push", "-q", "origin", "main:develop"]);
    sh(&work, &["fetch", "-q", "origin"]);
    sh(&work, &["checkout", "-q", "-b", "feature"]);
    commit(&work, "f.txt", "one\n", "feature: start");
    let first = sh(&work, &["rev-parse", "feature"]);
    commit(&work, "f.txt", "one\ntwo\n", "feature: more");
    sh(&work, &["push", "-q", "origin", "feature"]);
    sh(&work, &["fetch", "-q", "origin"]);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.create_pr(&opens("feature", "main")).unwrap();
    track(&git, "feature", "develop").unwrap();
    forge.set_author("feature", "alice");
    commit(&work, "f.txt", "one\ntwo\nthree\n", "feature: three");
    let on_origin = sh(&work, &["rev-parse", "origin/feature"]);

    forge.set_source_commit("feature", &first);
    let err = resubmit(&git, &forge, "feature", false, &asks_nobody(&git)).unwrap_err();
    assert!(format!("{err:#}").contains("differs from the pull request head"), "{err:#}");
    assert_eq!(sh(&work, &["rev-parse", "origin/feature"]), on_origin);

    forge.set_source_commit("feature", &on_origin);
    resubmit(&git, &forge, "feature", false, &asks_nobody(&git)).unwrap();
    assert_eq!(sh(&work, &["rev-parse", "origin/feature"]), sh(&work, &["rev-parse", "feature"]));
    assert_eq!(forge.pr("feature").destination_branch, "main");
}

#[test]
fn trunk_is_judged_against_what_origin_holds_now_not_a_stale_tracking_ref() {
    let (_t, work, git) = repo();
    let other = work.parent().unwrap().join("other");
    sh(work.parent().unwrap(), &["clone", "-q", "origin.git", "other"]);
    let start = sh(&work, &["rev-parse", "main"]);

    commit(&other, "t.txt", "theirs\n", "theirs");
    sh(&other, &["push", "-q", "origin", "main"]);
    commit(&work, "m.txt", "mine\n", "mine");
    let err = push_branch(&git, "main").unwrap_err();
    assert!(err.downcast_ref::<murdock_core::stack::RewritesShared>().is_some(), "{err:#}");

    sh(&other, &["push", "-q", "--force", "origin", &format!("{start}:main")]);
    sh(&work, &["reset", "-q", "--hard", &start]);
    sh(&work, &["update-ref", "refs/remotes/origin/main", &sh(&other, &["rev-parse", "main"])]);
    commit(&work, "m.txt", "mine\n", "mine");
    push_branch(&git, "main").unwrap();
    assert_eq!(sh(&work, &["rev-parse", "origin/main"]), sh(&work, &["rev-parse", "main"]));
}

#[test]
fn push_over_a_remote_tip_our_branch_already_contains_is_a_fast_forward() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(ProviderKind::Bitbucket);

    // Origin has the branch, Murdock's store has no upstream for it, and there is no tracking
    // ref for the lease to read: the host refuses. That says nothing about whose commit is
    // there — this one is the commit under ours, so nothing can be lost by pushing over it.
    sh(&work, &["push", "-q", "origin", "feat-b"]);
    sh(&work, &["update-ref", "-d", "refs/remotes/origin/feat-b"]);
    sh(&work, &["commit", "-q", "--allow-empty", "-m", "b: on top of what I pushed"]);

    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    assert_eq!(sh(&work, &["rev-parse", "origin/feat-b"]), sh(&work, &["rev-parse", "feat-b"]));
}

#[test]
fn push_after_the_host_deleted_the_branch_starts_it_again() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);

    // Somebody deleted feat-b; our tracking ref still holds the old tip, so a lease on it would
    // fail with "stale info".
    let old = sh(&work, &["rev-parse", "feat-b"]);
    sh(&work, &["push", "-q", "origin", "--delete", "feat-b"]);
    sh(&work, &["update-ref", "refs/remotes/origin/feat-b", &old]);

    sh(&work, &["commit", "-q", "--allow-empty", "-m", "b: second life"]);
    let untold = submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap_err();
    assert!(format!("{untold:#}").contains("somebody deleted feat-b"), "{untold:#}");
    let p = plan::push(&git, &forge, "feat-b", None).unwrap();
    let says = "Puts feat-b back on origin, where somebody deleted it";
    assert!(p.notes.iter().any(|n| n == says), "{:?}", p.notes);
    submit_current_branch(&git, &forge, None, false, &p.asks).unwrap();
    assert_eq!(sh(&work, &["rev-parse", "origin/feat-b"]), sh(&work, &["rev-parse", "feat-b"]));
    let pushed = Store::load(&git).unwrap().get("feat-b").unwrap().upstream.clone().unwrap().head;
    assert_eq!(pushed, sh(&work, &["rev-parse", "feat-b"]));
}

/// A plan that says so where origin was heard of last, and not where it is, hides a rewrite or makes one up.
#[test]
fn a_push_says_it_rewrites_where_origin_is_now_and_not_where_it_was_heard_of() {
    let (t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    let origin = t.path().join("origin.git");
    let on_origin = |at: &str| sh(&origin, &["update-ref", "refs/heads/feat-b", at]);
    let says = || {
        let plans = [
            plan::push(&git, &forge, "feat-b", None),
            plan::push_stack(&git, &forge, "feat-b"),
            plan::push_all(&git, &forge),
        ];
        plans.map(|p| p.unwrap().notes.iter().any(|n| plan::rewrites(n)))
    };
    let first = sh(&work, &["rev-parse", "feat-b"]);
    sh(&work, &["commit", "-q", "--amend", "-m", "b: said better"]);
    assert_eq!(says(), [true; 3]);

    on_origin("feat-a");
    assert_eq!(git.remote_tip("origin", "feat-b"), Some(first.clone()), "nothing fetched it");
    assert_eq!(says(), [false; 3], "a fast-forward");

    on_origin(&first);
    sh(&work, &["push", "-q", "-f", "origin", "feat-b"]);
    on_origin(&first);
    assert_eq!(says(), [true; 3], "{first} goes");
}

#[test]
fn submit_all_leaves_a_branch_with_no_destination_alone() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat-a"]);
    commit(&work, "a.txt", "a\n", "a: base");
    sh(&work, &["checkout", "-q", "-b", "feat-b"]);
    commit(&work, "b.txt", "b\n", "b: on top");
    let forge = FakeForge::new(ProviderKind::Bitbucket);

    // Nothing here has been given a destination, so Push all has nothing to push: Murdock
    // does not invent one (`docs/stacking-model.md` decision 19).
    assert!(submit_all(&git, &forge, &asks_nobody(&git)).unwrap().is_empty());
    assert!(Store::load(&git).unwrap().branches.is_empty());

    track(&git, "feat-a", "main").unwrap();
    track(&git, "feat-b", "feat-a").unwrap();
    let out = submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    assert_eq!(out.len(), 2, "{out:?}");
    assert_eq!(forge.pr("feat-a").destination_branch, "main");
    assert_eq!(forge.pr("feat-b").destination_branch, "feat-a");
}

#[test]
fn a_branch_has_no_destination_until_one_is_chosen_and_then_submits_onto_it() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "feat-c", "feat-b"]);
    commit(&work, "c.txt", "sea\n", "c: add sea");
    sh(&work, &["checkout", "-q", "-b", "loose", "main"]);
    commit(&work, "l.txt", "loose\n", "loose: add");
    sh(&work, &["checkout", "-q", "-b", "noop", "main"]);
    sh(&work, &["checkout", "-q", "feat-c"]);

    let infos = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
    let find = |b: &str| infos.iter().find(|i| i.branch == b);
    assert_eq!(find("feat-c").unwrap().parent, None, "nothing is read out of the history");
    assert_eq!(find("feat-c").unwrap().state, BranchState::Branch { commits: 1 });
    assert_eq!(find("feat-c").unwrap().state.action(), Some(Action::NewPr));
    assert_eq!(find("loose").unwrap().parent, None);
    assert!(find("noop").is_none(), "a branch with no commits of its own is not shown");
    // Decision 19 has the user pick, so the row carries the candidates to pick from: the
    // branch it was cut from leads. Trunk is not one: a push would refuse it, as feat-c has feat-b's commits.
    assert_eq!(find("feat-c").unwrap().destinations, vec!["feat-b"]);
    // Cut from trunk's tip, so every branch cut from it since contains it too — nearest first.
    assert_eq!(find("loose").unwrap().destinations, vec!["main", "noop", "feat-a", "feat-b", "feat-c"]);
    assert!(!find("loose").unwrap().facts.on_origin);

    // Pushed by hand, it is still a branch with no destination, but one already on origin: the
    // page offers the pull request on the host rather than a local one.
    sh(&work, &["push", "-q", "origin", "loose"]);
    let infos = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
    let loose = infos.iter().find(|i| i.branch == "loose").unwrap();
    assert_eq!(loose.state, BranchState::Branch { commits: 1 });
    assert!(loose.facts.on_origin);

    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    let submitted = submit_local(&git, &forge, "feat-c", "feat-b", false, &asks_nobody(&git)).unwrap();
    assert_eq!(submitted.len(), 1, "the open ones below stay as they are");
    assert_eq!(Store::load(&git).unwrap().get("feat-c").unwrap().parent, "feat-b");
    assert_eq!(forge.pr("feat-c").destination_branch, "feat-b");
}

#[test]
fn a_branch_someone_else_pushed_to_is_pulled_or_pushed_over() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);

    let other = work.parent().unwrap().join("other");
    sh(work.parent().unwrap(), &["clone", "-q", "-b", "feat-b", "origin.git", "other"]);
    std::fs::write(other.join("theirs.txt"), "theirs\n").unwrap();
    sh(&other, &["add", "theirs.txt"]);
    sh(&other, &["commit", "-q", "-m", "theirs"]);
    sh(&other, &["push", "-q", "origin", "feat-b"]);
    commit(&work, "mine.txt", "mine\n", "b: mine");
    sh(&work, &["fetch", "-q", "origin"]);

    let by_branch = |b: &str| states(&git, &forge).into_iter().find(|x| x.0 == b).unwrap().2;
    assert_eq!(by_branch("feat-b"), BranchState::RemoteChanged);
    assert_eq!(BranchState::RemoteChanged.action(), Some(Action::Pull));

    let msg = pull_remote(&git, "feat-b").unwrap();
    assert!(msg.contains("got t’s commit"), "{msg}");
    let subjects = git.subjects("feat-a", "feat-b").unwrap();
    assert_eq!(subjects, vec!["b: mine", "theirs", "b: add bee"]);
    assert_eq!(by_branch("feat-b"), BranchState::Unpushed { ahead: 1 });
    submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    assert_eq!(by_branch("feat-b"), BranchState::Open { approved: false, draft: false });

    sh(&other, &["commit", "-q", "--allow-empty", "-m", "theirs again"]);
    sh(&other, &["push", "-q", "--force", "origin", "feat-b"]);
    sh(&work, &["fetch", "-q", "origin"]);
    assert_eq!(by_branch("feat-b"), BranchState::RemoteChanged);
    let mine = push_over(&git, "feat-b").unwrap_err().to_string();
    assert!(mine.contains("\"b: mine\""), "{mine}");
    let told = plan::back_by(&git, None, "feat-b").unwrap();
    push_over_seen(
        &git,
        None,
        "feat-b",
        &origin_at(&git, "feat-b"),
        &Yes { puts_back: &told, ..Yes::default() },
    )
    .unwrap();
    assert_eq!(sh(&work, &["rev-parse", "origin/feat-b"]), sh(&work, &["rev-parse", "feat-b"]));
    assert_eq!(by_branch("feat-b"), BranchState::Open { approved: false, draft: false });
}

#[test]
fn a_fetched_commit_of_someone_elses_is_not_forced_over_when_nothing_is_stored() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    let mut store = Store::load(&git).unwrap();
    store.branches.get_mut("feat-b").unwrap().upstream = None;
    store.save(&git, "as adoption leaves it").unwrap();

    let theirs = theirs_on_b(&work);
    sh(&work, &["fetch", "-q", "origin"]);
    commit(&work, "mine.txt", "mine\n", "b: mine");

    let e = submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap_err();
    assert!(format!("{e:#}").contains("1 commit feat-b here does not: theirs. Pull feat-b first"), "{e:#}");
    assert_eq!(sh(&work, &["ls-remote", "origin", "refs/heads/feat-b"]).split('\t').next(), Some(&*theirs));
    // The row says the same, and offers the way past it, tracked or not.
    let state = || states(&git, &forge).into_iter().find(|x| x.0 == "feat-b").unwrap().2;
    assert_eq!(state(), BranchState::RemoteChanged);
    untrack(&git, "feat-b").unwrap();
    assert_eq!(state(), BranchState::RemoteChanged);
    assert_eq!(murdock_core::stack::plan::push_over(&git, None, "feat-b").unwrap().blocked, None);
    push_over(&git, "feat-b").unwrap();
    assert_eq!(sh(&work, &["rev-parse", "origin/feat-b"]), sh(&work, &["rev-parse", "feat-b"]));
}

#[test]
fn pull_after_a_teammate_forced_over_my_push_replays_only_what_came_after_it() {
    let (_t, work, git, _forge) = pushed(ProviderKind::Bitbucket);

    let other = work.parent().unwrap().join("other");
    sh(work.parent().unwrap(), &["clone", "-q", "-b", "feat-b", "origin.git", "other"]);
    sh(&other, &["reset", "-q", "--hard", "origin/feat-a"]);
    std::fs::write(other.join("their-bee.txt"), "theirs\n").unwrap();
    sh(&other, &["add", "their-bee.txt"]);
    sh(&other, &["commit", "-q", "-m", "mate: bee their way"]);
    sh(&other, &["push", "-q", "--force", "origin", "feat-b"]);
    commit(&work, "mine.txt", "mine\n", "b: mine");
    sh(&work, &["fetch", "-q", "origin"]);

    pull_remote(&git, "feat-b").unwrap();
    assert_eq!(git.subjects("feat-a", "feat-b").unwrap(), vec!["b: mine", "mate: bee their way"]);
}

#[test]
fn a_branch_only_behind_origin_says_so_and_offers_pull() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    theirs_on_b(&work);
    sh(&work, &["fetch", "-q", "origin"]);

    let row = || row(&git, &forge, "feat-b").unwrap();
    // With what was pushed from here on record, and without it, as adoption leaves it.
    for known in [true, false] {
        if !known {
            let mut store = Store::load(&git).unwrap();
            store.branches.get_mut("feat-b").unwrap().upstream = None;
            store.save(&git, "as adoption leaves it").unwrap();
        }
        let b = row();
        assert_eq!(b.state, BranchState::Behind { by: 1 });
        assert_eq!(
            (b.action(), b.action_label(murdock_core::config::SyncHow::Rebase)),
            (Some(Action::Pull), Some("Pull".into()))
        );
        assert_eq!((b.facts.unpushed, b.facts.rewrites, b.facts.ahead), (false, false, 0));
        let on_top: Vec<_> = b.origin_only.iter().map(|c| c.message.subject.as_str()).collect();
        assert_eq!(on_top, ["theirs"]);
        // A push over it could only take their commit off.
        let offered = offers::offers(&[&b], &b, &offers::Around { git: true, ..Default::default() });
        assert!(!offered.contains(&offers::Offer::PushOver), "{offered:?}");
        let there = sh(&work, &["ls-remote", "origin"]);
        let why = plan::push_over(&git, None, "feat-b").unwrap().blocked.expect("nothing of mine goes up");
        assert_eq!(
            why,
            "feat-b has nothing of its own to push: origin has 1 commit on top of it. Pull feat-b to take it in"
        );
        assert_eq!(push_over(&git, "feat-b").unwrap_err().to_string(), why);
        assert_eq!(sh(&work, &["ls-remote", "origin"]), there);
    }
    pull_remote(&git, "feat-b").unwrap();
    assert_eq!(row().state, BranchState::Open { approved: false, draft: false });
}

#[test]
fn a_name_the_host_dropped_is_pushed_again_over_a_stale_tracking_ref() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let other = work.parent().unwrap().join("other");
    sh(work.parent().unwrap(), &["clone", "-q", "origin.git", "other"]);
    sh(&other, &["checkout", "-q", "-b", "feat-b"]);
    sh(&other, &["commit", "-q", "--allow-empty", "-m", "an earlier life"]);
    sh(&other, &["push", "-q", "origin", "feat-b"]);
    sh(&work, &["fetch", "-q", "origin"]);
    sh(&other, &["push", "-q", "origin", "--delete", "feat-b"]);

    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    assert_eq!(sh(&work, &["rev-parse", "origin/feat-b"]), sh(&work, &["rev-parse", "feat-b"]));
}

/// The earlier life landed, so every new branch has its commit.
#[test]
fn a_name_that_merged_and_went_is_free_for_another_branch() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "fix"]);
    commit(&work, "one.txt", "one", "one");
    sh(&work, &["push", "-q", "origin", "fix", "fix:main"]);
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["pull", "-q", "origin", "main"]);
    sh(&work, &["branch", "-q", "-D", "fix"]);
    sh(&work.parent().unwrap().join("origin.git"), &["branch", "-q", "-D", "fix"]);
    sh(&work, &["checkout", "-q", "-b", "fix"]);
    commit(&work, "two.txt", "two", "two");
    track(&git, "fix", "main").unwrap();
    push_branch(&git, "fix").unwrap();
}

#[test]
fn a_branch_pushed_outside_murdock_after_a_rebase_is_pushed_not_pulled() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    let saved = Store::load(&git).unwrap().get("feat-b").unwrap().upstream.clone().unwrap().head;

    // Rewrite feat-b and push it with plain git: the saved head A is no longer in it.
    sh(&work, &["checkout", "-q", "feat-b"]);
    sh(&work, &["commit", "-q", "--amend", "-m", "b: add bee, reworded"]);
    sh(&work, &["push", "-q", "--force", "origin", "feat-b"]);
    let by_branch = |b: &str| states(&git, &forge).into_iter().find(|x| x.0 == b).unwrap().2;
    assert!(!git.is_ancestor(&saved, "feat-b"));

    // b) local is exactly origin: nothing to pull.
    assert_ne!(by_branch("feat-b"), BranchState::RemoteChanged);

    // a) one more commit locally: one to push, plainly.
    commit(&work, "more.txt", "more\n", "b: more");
    let tip = sh(&work, &["rev-parse", "feat-b"]);
    assert_eq!(by_branch("feat-b"), BranchState::Unpushed { ahead: 1 });
    assert_eq!(BranchState::Unpushed { ahead: 1 }.action(), Some(Action::Push));
    let infos = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
    assert!(!infos.iter().find(|i| i.branch == "feat-b").unwrap().facts.rewrites);

    // Pull with the stale saved head: no rebase, and the saved head catches up.
    let msg = pull_remote(&git, "feat-b").unwrap();
    assert!(msg.contains("origin has nothing new"), "{msg}");
    assert_eq!(sh(&work, &["rev-parse", "feat-b"]), tip);
    let origin = sh(&work, &["rev-parse", "origin/feat-b"]);
    assert_eq!(Store::load(&git).unwrap().get("feat-b").unwrap().upstream.clone().unwrap().head, origin);

    // And the push goes through on a lease of origin's own tip.
    submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    assert_eq!(sh(&work, &["rev-parse", "origin/feat-b"]), tip);
}

#[test]
fn typed_pr_text_overrides_the_commits_until_push_writes_it_to_the_host() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(ProviderKind::Bitbucket);

    let store = Store::load(&git).unwrap();
    assert_eq!(pr_text(&git, &store, "feat-a", Some("main")).unwrap().0.subject, "a: add two");
    set_pr_text(&git, "feat-a", "main", PrField::Title, "  Add two  ").unwrap();
    set_pr_text(&git, "feat-a", "main", PrField::Description, "Why two.").unwrap();
    let store = Store::load(&git).unwrap();
    let (msg, n) = pr_text(&git, &store, "feat-a", Some("main")).unwrap();
    assert_eq!((msg.subject.as_str(), msg.body.as_str(), n), ("Add two", "Why two.", 1));
    assert_eq!(local_prs(&git, &forge, &store).unwrap()[0].title, "Add two");
    let states = branch_states(&git, &forge, &store, &[]).unwrap();
    assert_eq!(states.iter().find(|i| i.branch == "feat-a").unwrap().title, "Add two");
    assert_eq!(Store::history(&git, 1).unwrap()[0].1, "pr description of feat-a: set");

    // Empty text is the commits again; only the field it names.
    set_pr_text(&git, "feat-a", "main", PrField::Description, "").unwrap();
    let store = Store::load(&git).unwrap();
    let (msg, _) = pr_text(&git, &store, "feat-a", Some("main")).unwrap();
    assert_eq!((msg.subject.as_str(), msg.body.as_str()), ("Add two", ""));

    // An adopted draft gets tracked by the edit, as Push would track it.
    sh(&work, &["checkout", "-q", "-b", "loose", "main"]);
    commit(&work, "d.txt", "dee\n", "loose: add dee");
    set_pr_text(&git, "loose", "main", PrField::Title, "Loose end").unwrap();
    let store = Store::load(&git).unwrap();
    assert_eq!(store.get("loose").unwrap().parent, "main");
    assert_eq!(pr_text(&git, &store, "loose", Some("main")).unwrap().0.subject, "Loose end");

    // Push creates the PR with the typed text and drops it from the store.
    sh(&work, &["checkout", "-q", "feat-a"]);
    submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    sh(&work, &["checkout", "-q", "feat-b"]);
    let out = submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    assert_eq!((forge.pr("feat-a").title, forge.pr("feat-a").description), ("Add two".into(), String::new()));
    assert_eq!(out[0].pr().unwrap().title, "b: add bee");
    let store = Store::load(&git).unwrap();
    assert_eq!(store.get("feat-a").unwrap().title, None);
    assert!(Store::history(&git, 6).unwrap().iter().any(|(_, m)| m == "pr text of feat-a: written to #1"));
}

#[test]
fn submitting_a_stack_uploads_only_the_branches_the_host_does_not_already_have() {
    let (tmp, work, git) = repo();
    let origin = tmp.path().join("origin.git");
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "-b", "feat-c"]);
    commit(&work, "c.txt", "sea\n", "c: add sea");
    track(&git, "feat-c", "feat-b").unwrap();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    assert_eq!(submit_all(&git, &forge, &asks_nobody(&git)).unwrap().len(), 3);

    // Nothing changed since the push above, so a second submit of the whole stack has
    // nothing to upload and must not try.
    refuse_pushes(&origin);
    let again = submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    assert!(again.iter().all(|s| matches!(s, Submitted::Open { sent: false, .. })), "{again:?}");

    // And it skips only what the host has: one new commit on top is a real push, which the
    // hook now refuses — so the skip cannot be hiding a push that was needed.
    commit(&work, "c.txt", "sea\nmore\n", "c: more sea");
    let err = submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap_err();
    assert!(format!("{err:#}").contains("feat-c"), "{err:#}");
}

#[test]
fn the_host_is_asked_about_a_whole_stack_in_one_call() {
    let (_t, work, git, _forge) = pushed(ProviderKind::Bitbucket);

    let heads = git.remote_heads("origin", &["main", "feat-a", "feat-b"]).unwrap();
    assert_eq!(heads.len(), 3);
    for b in ["main", "feat-a", "feat-b"] {
        assert_eq!(heads.get(b), Some(&sh(&work, &["rev-parse", b])), "{b}");
    }
    // A branch the host does not have is absent rather than an error, which is what tells
    // `upload` this is the branch's first push.
    let partial = git.remote_heads("origin", &["feat-a", "never-pushed"]).unwrap();
    assert_eq!(partial.len(), 1);
    assert!(!partial.contains_key("never-pushed"));
    assert!(git.remote_heads("origin", &[]).unwrap().is_empty());
}

/// `s1` to `s5`, each on the one before it, on a host as a command that starts now holds it.
fn stack_of_five() -> (tempfile::TempDir, std::path::PathBuf, Recording, Arc<FakeForge>, Cached) {
    let (t, work, git) = repo();
    for (b, on) in [("s1", "main"), ("s2", "s1"), ("s3", "s2"), ("s4", "s3"), ("s5", "s4")] {
        sh(&work, &["checkout", "-q", "-b", b]);
        commit(&work, b, "x\n", b);
        track(&git, b, on).unwrap();
    }
    let host = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
    let cached = Cached::new(host.clone());
    (t, work, git, host, cached)
}

fn asked_about_branches(host: &FakeForge) -> (usize, usize) {
    (host.calls("prs_for_branches"), host.calls("pr_for_branch"))
}

#[test]
fn the_pull_requests_of_a_whole_stack_are_one_question() {
    let (_t, _work, git, host, cached) = stack_of_five();
    let store = Store::load(&git).unwrap();
    assert_eq!(local_prs(&git, &cached, &store).unwrap().len(), 5);
    assert_eq!(asked_about_branches(&host), (1, 0), "the local ones");

    for all in [false, true] {
        let (host, cached) = (host.clone(), Cached::new(host.clone()));
        let before = asked_about_branches(&host).0;
        let plan = if all { plan::push_all(&git, &cached) } else { plan::push_stack(&git, &cached, "s5") };
        assert_eq!(plan.unwrap().blocked, None);
        assert_eq!(asked_about_branches(&host), (before + 1, 0), "a plan, all: {all}");
    }
    let before = asked_about_branches(&host).0;
    let done = submit_stack(&git, &Cached::new(host.clone()), "s5", false, &asks_nobody(&git)).unwrap();
    assert_eq!(done.len(), 5);
    assert_eq!(asked_about_branches(&host), (before + 1, 0), "the push");
}

/// The lowest that may not be pushed gives its reason, though all were asked about at once.
#[test]
fn a_stack_is_refused_for_its_lowest_branch_that_may_not_go() {
    let (_t, work, git, host, cached) = stack_of_five();
    submit_stack(&git, &cached, "s4", false, &asks_nobody(&git)).unwrap();
    let refused = |top: &str| {
        let now = Cached::new(host.clone());
        format!("{:#}", submit_stack(&git, &now, top, false, &asks_nobody(&git)).unwrap_err())
    };
    host.set_author("s4", "ada");
    assert!(refused("s4").contains("from s4 was opened by ada"), "{}", refused("s4"));
    for b in ["s3", "s2"] {
        host.ended(host.pr(b).id, PrState::Merged, &sh(&work, &["rev-parse", b]));
    }
    assert!(refused("s3").contains("from s2 is already merged; run `"), "{}", refused("s3"));
}

/// What the run before this one left on disk says that both are open.
#[test]
fn a_push_goes_by_what_the_host_says_in_this_run() {
    own_home();
    let (_t, work, git, host, _) = stack_of_five();
    let run = || {
        let at = RepoRef {
            provider: Some(ProviderKind::Bitbucket),
            workspace: "acme".into(),
            repo: "this-run".into(),
        };
        Cached::new(host.clone()).for_connection("this-run".into(), &at)
    };
    submit_stack(&git, &run(), "s5", false, &asks_nobody(&git)).unwrap();
    run().list_open_prs().unwrap();
    host.ended(host.pr("s4").id, PrState::Merged, &sh(&work, &["rev-parse", "s4"]));
    let now = run();
    let kept = now.last_rows().expect("kept by the run before");
    assert!(kept.open.iter().any(|p| p.is_of("s4")), "it says that s4 is open");

    let blocked = plan::push_stack(&git, &now, "s5").unwrap().blocked.unwrap();
    assert!(blocked.contains("from s4 is already merged"), "{blocked}");
    let e = submit_stack(&git, &run(), "s5", false, &asks_nobody(&git)).unwrap_err();
    assert!(format!("{e:#}").contains("from s4 is already merged"), "{e:#}");
}

#[test]
fn a_host_that_fails_stops_a_push_and_is_asked_once() {
    let (t, _work, git, host, cached) = stack_of_five();
    let origin = || sh(&t.path().join("origin.git"), &["for-each-ref", "refs/heads"]);
    let before = origin();
    host.refuse_next("prs_for_branches", 1, "timeout");

    let blocked = plan::push_stack(&git, &cached, "s5").unwrap().blocked.unwrap();
    assert!(blocked.contains("no answer from the host in time"), "{blocked}");
    let e = submit_stack(&git, &cached, "s5", false, &asks_nobody(&git)).unwrap_err();
    assert!(format!("{e:#}").contains("no answer from the host in time"), "{e:#}");
    let e = submit_all(&git, &cached, &asks_nobody(&git)).unwrap_err();
    assert!(format!("{e:#}").contains("no answer from the host in time"), "{e:#}");
    assert!(local_prs(&git, &cached, &Store::load(&git).unwrap()).is_err());
    assert_eq!(asked_about_branches(&host), (1, 0));
    assert_eq!(origin(), before, "something was pushed");
}

#[test]
fn a_stack_goes_up_in_one_operation_so_the_pre_push_hook_runs_once_over_every_ref() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "-b", "feat-c"]);
    commit(&work, "c.txt", "sea\n", "c: add sea");
    track(&git, "feat-c", "feat-b").unwrap();
    let log = record_pre_push(&work);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    assert_eq!(submit_stack(&git, &forge, "feat-c", false, &asks_nobody(&git)).unwrap().len(), 3);

    let seen = std::fs::read_to_string(&log).unwrap();
    // A repository whose hook lints or tests what is being pushed pays that cost once per
    // invocation, so three branches in one operation is the difference between one run and
    // three. Every ref is still offered to it: git writes them all to the one stdin.
    assert_eq!(seen.matches("== run").count(), 1, "the hook ran more than once:\n{seen}");
    for b in ["feat-a", "feat-b", "feat-c"] {
        assert!(seen.contains(&format!("refs/heads/{b}")), "{b} was not offered to the hook:\n{seen}");
    }
}

#[test]
fn a_pre_push_hook_that_says_no_stops_the_submit_and_says_why() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    reject_in_pre_push(&work);
    let forge = FakeForge::new(ProviderKind::Bitbucket);

    let err = submit_all(&git, &forge, &asks_nobody(&git)).unwrap_err();
    let text = format!("{err:#}");
    // The hook's own words are all the user has to go on, so they have to survive.
    assert!(text.contains("eslint failed"), "{text}");
    assert!(text.contains(": not pushed. "), "{text}");
    assert!(!text.contains("may still") && !text.contains("origin said"), "nothing was sent: {text}");
    assert!(forge.list_open_prs().unwrap().is_empty(), "a pull request was opened anyway");
    assert!(git.remote_tip("origin", "feat-a").is_none(), "feat-a reached origin anyway");
}

#[test]
fn a_branch_murdock_must_not_touch_stops_the_stack_before_anything_leaves_the_machine() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);

    // Someone else took over the branch underneath ours, and both have moved on since. Theirs is left alone, so its
    // new commit would go up in ours: a push of everything is what stops.
    forge.set_author("feat-a", "ada");
    sh(&work, &["checkout", "-q", "feat-a"]);
    commit(&work, "a.txt", "one\ntwo\nthree\n", "a: add three");
    sh(&work, &["checkout", "-q", "feat-b"]);
    sh(&work, &["rebase", "-q", "feat-a"]);
    commit(&work, "b.txt", "bee\nbuzz\n", "b: add buzz");
    let before = sh(&work, &["rev-parse", "origin/feat-a"]);

    let err = submit_all(&git, &forge, &asks_nobody(&git)).unwrap_err();
    assert!(format!("{err:#}").contains("opened by ada"), "{err:#}");
    assert_eq!(sh(&work, &["rev-parse", "origin/feat-a"]), before, "feat-a moved on origin");
    assert_ne!(
        sh(&work, &["rev-parse", "origin/feat-b"]),
        sh(&work, &["rev-parse", "feat-b"]),
        "feat-b was uploaded although the stack below it was refused"
    );
}

#[test]
fn a_destination_the_host_does_not_have_stops_the_push_before_it_writes() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "sibling", "main"]);
    commit(&work, "s.txt", "ess\n", "sibling: add ess");
    sh(&work, &["checkout", "-q", "-b", "mine", "sibling"]);
    commit(&work, "m.txt", "em\n", "mine: add em");

    let err = submit_local(&git, &forge, "mine", "sibling", false, &asks_nobody(&git)).unwrap_err();
    let says = format!("{err:#}");
    assert!(says.contains("origin has no sibling"), "{says}");
    assert!(says.contains("push sibling first"), "{says}");
    assert!(forge.list_open_prs().unwrap().is_empty(), "no pull request was opened");
    assert!(
        sh(&work, &["ls-remote", "--heads", "origin", "mine"]).trim().is_empty(),
        "nothing was uploaded: the chain is cleared before the push"
    );

    track(&git, "mine", "main").unwrap();
    let out = submit_local(&git, &forge, "mine", "main", false, &asks_nobody(&git)).unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].pr().unwrap().destination_branch, "main");
}

#[test]
fn a_push_refuses_a_destination_that_would_swallow_another_pull_requests_commits() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "feat-b"]);

    // An explicit destination is not tracked through the store, so it is checked at the push.
    let err = submit_current_branch(&git, &forge, Some("main"), false, &asks_nobody(&git)).unwrap_err();
    let says = format!("{err:#}");
    assert!(says.contains("feat-b holds feat-a's commits"), "{says}");

    // A store written past `track`, by hand, meets the same wall before anything leaves the machine.
    let mut store = Store::load(&git).unwrap();
    store.branches.get_mut("feat-b").unwrap().parent = "main".to_string();
    store.save(&git, "by hand").unwrap();
    let err = submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap_err();
    let says = format!("{err:#}");
    assert!(says.contains("feat-b holds feat-a's commits"), "{says}");
    assert!(forge.list_open_prs().unwrap().is_empty(), "a pull request was opened anyway");
    assert!(git.remote_tip("origin", "feat-b").is_none(), "feat-b reached origin anyway");
}

#[test]
fn a_branch_cut_from_an_integration_branch_is_offered_onto_it_first() {
    // A repository whose feature branches go to `test`, which only origin has, while trunk is
    // main. Teammates' branches cut from `test` since are nearer by distance than `test` is.
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "test", "main"]);
    for i in 0..3 {
        commit(&work, &format!("t{i}.txt"), "t\n", &format!("test {i}"));
    }
    sh(&work, &["push", "-q", "origin", "test"]);
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["branch", "-q", "-D", "test"]);
    sh(&work, &["checkout", "-q", "-b", "mate", "origin/test"]);
    commit(&work, "m.txt", "m\n", "mate: work");

    // Cut with `checkout -b feat origin/test`: git records origin/test as what it follows.
    sh(&work, &["checkout", "-q", "-b", "feat", "--track", "origin/test"]);
    commit(&work, "f.txt", "f\n", "feat: work");
    let dest = murdock_core::stack::destinations(&git, "feat").unwrap();
    assert_eq!(dest.first().map(String::as_str), Some("test"), "{dest:?}");
    // Only origin has `test`, and that is enough to open onto it.
    track(&git, "feat", "test").unwrap();

    // Cut with no upstream: the destination the repository last opened onto leads.
    sh(&work, &["checkout", "-q", "--no-track", "-b", "feat2", "mate"]);
    commit(&work, "g.txt", "g\n", "feat2: work");
    let dest = murdock_core::stack::destinations(&git, "feat2").unwrap();
    assert_eq!(dest.first().map(String::as_str), Some("mate"), "its own fork point is mate's tip");
    sh(&work, &["checkout", "-q", "--no-track", "-b", "feat3", "origin/test"]);
    commit(&work, "h.txt", "h\n", "feat3: work");
    let dest = murdock_core::stack::destinations(&git, "feat3").unwrap();
    assert_eq!(dest.first().map(String::as_str), Some("test"), "{dest:?}");
}

#[test]
fn my_own_push_from_a_terminal_then_an_amend_is_a_force_push_not_a_pull() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "feat-b"]);

    // Amended and pushed by hand: Murdock's record of the last push is now behind origin.
    sh(
        &work,
        &["-c", "user.email=t@e.c", "-c", "user.name=t", "commit", "-q", "--amend", "-m", "b: amended"],
    );
    sh(&work, &["push", "-q", "--force", "origin", "feat-b"]);
    // Amended again here: origin holds a commit the branch is no longer on.
    sh(
        &work,
        &["-c", "user.email=t@e.c", "-c", "user.name=t", "commit", "-q", "--amend", "-m", "b: amended twice"],
    );
    sh(&work, &["fetch", "-q", "origin"]);

    let state = states(&git, &forge).into_iter().find(|x| x.0 == "feat-b").unwrap().2;
    assert_ne!(state, BranchState::RemoteChanged, "origin is this branch's own earlier version");
    assert!(matches!(state, BranchState::Unpushed { .. }), "{state:?}");

    // And the push goes through: the lease on Murdock's stale record is refused, and the retry
    // forces over what this branch itself once was.
    push_branch(&git, "feat-b").unwrap();
    sh(&work, &["fetch", "-q", "origin"]);
    assert_eq!(git.rev_parse("origin/feat-b").unwrap(), git.rev_parse("feat-b").unwrap());
}

#[test]
fn a_push_from_a_detached_head_of_this_repository_then_an_amend_is_a_force_push() {
    // An agent's worktree or a detached head: the branch's own reflog never held the commit,
    // but the push moved origin/<branch> with `update by push` — this repository's own push.
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);

    sh(&work, &["checkout", "-q", "--detach", "feat-b"]);
    sh(&work, &["commit", "-q", "--amend", "--no-edit", "--allow-empty", "--date=2001-01-01T00:00:00"]);
    sh(&work, &["push", "-q", "-f", "origin", "HEAD:feat-b"]);

    sh(&work, &["checkout", "-q", "feat-b"]);
    sh(&work, &["commit", "-q", "--amend", "--no-edit", "--allow-empty", "--date=2002-02-02T00:00:00"]);
    sh(&work, &["fetch", "-q", "origin"]);

    let state = states(&git, &forge).into_iter().find(|x| x.0 == "feat-b").unwrap().2;
    assert!(matches!(state, BranchState::Unpushed { .. }), "{state:?}");
    push_branch(&git, "feat-b").unwrap();
    sh(&work, &["fetch", "-q", "origin"]);
    assert_eq!(git.rev_parse("origin/feat-b").unwrap(), git.rev_parse("feat-b").unwrap());
}

#[test]
fn an_amend_pushed_from_another_clone_is_not_guessed_mine_and_its_commits_are_listed() {
    // Another clone left no record here: whose it is is not known, so the row says origin
    // changed and carries the commits for the page to show, with Force push beside Pull.
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);

    let other = work.parent().unwrap().join("other");
    sh(work.parent().unwrap(), &["clone", "-q", "-b", "feat-b", "origin.git", "other"]);
    sh(&other, &["commit", "-q", "--amend", "--allow-empty", "-m", "b: from the laptop"]);
    sh(&other, &["push", "-q", "-f", "origin", "feat-b"]);

    sh(&work, &["checkout", "-q", "feat-b"]);
    sh(&work, &["commit", "-q", "--amend", "--allow-empty", "-m", "b: here"]);
    sh(&work, &["fetch", "-q", "origin"]);

    let info = murdock_core::stack::branch_states(&git, &forge, &Store::load(&git).unwrap(), &[])
        .unwrap()
        .into_iter()
        .find(|i| i.branch == "feat-b")
        .unwrap();
    assert_eq!(info.state, BranchState::RemoteChanged);
    let subjects: Vec<_> = info.origin_only.iter().map(|c| c.message.subject.clone()).collect();
    assert_eq!(subjects, vec!["b: from the laptop".to_string()]);
}

#[test]
fn a_teammates_commit_on_origin_is_still_a_pull_after_an_amend_here() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);

    theirs_on_b(&work);

    sh(&work, &["checkout", "-q", "feat-b"]);
    sh(&work, &["commit", "-q", "--amend", "--no-edit", "--date=2001-01-01T00:00:00"]);
    sh(&work, &["fetch", "-q", "origin"]);

    let state = states(&git, &forge).into_iter().find(|x| x.0 == "feat-b").unwrap().2;
    assert_eq!(state, BranchState::RemoteChanged);
}

/// Two stacks of two on a host that merges a stack as one, each with its pull requests open and not one there yet:
/// #1 and #2, #3 and #4. The second got a commit since.
fn two_stacks() -> (tempfile::TempDir, std::path::PathBuf, Recording, FakeForge) {
    let (t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::GitHub);
    for (b, on) in [("a1", "main"), ("a2", "a1"), ("b1", "main"), ("b2", "b1")] {
        sh(&work, &["checkout", "-q", "-b", b, on]);
        commit(&work, b, "x\n", b);
        track(&git, b, on).unwrap();
        submit_current_branch(&git, &forge, Some(on), false, &asks_nobody(&git)).unwrap();
    }
    forge.links_stacks();
    commit(&work, "more", "x\n", "more");
    (t, work, git, forge)
}

fn linked(forge: &FakeForge, branches: &[&str]) -> Vec<bool> {
    branches.iter().map(|b| forge.pr(b).stack.is_some()).collect()
}

/// The link is on the plan before it happens, with the pull requests by number, and once it is there no plan has it.
#[test]
fn a_push_names_the_stack_it_links_on_the_host() {
    let (_t, work, git, forge) = two_stacks();
    let p = plan::push(&git, &forge, "b2", None).unwrap();
    assert_eq!(p.steps, ["Push b2 to origin", "Link #3 and #4 as one stack"]);
    let done = submit_current_branch(&git, &forge, None, false, &p.asks).unwrap();
    assert_eq!(push_sentence(&done).unwrap(), "Pushed #4, and linked #3 and #4 as one stack");
    assert_eq!(linked(&forge, &["a1", "a2", "b1", "b2"]), [false, false, true, true]);

    commit(&work, "again", "x\n", "again");
    assert_eq!(plan::push(&git, &forge, "b2", None).unwrap().steps, ["Push b2 to origin"]);

    sh(&work, &["checkout", "-q", "-b", "b3"]);
    commit(&work, "b3", "x\n", "b3");
    let p = plan::push(&git, &forge, "b3", Some("b2")).unwrap();
    assert_eq!(p.steps.last().unwrap(), "Link #3, #4 and b3's new pull request as one stack");
    submit_current_branch(&git, &forge, Some("b2"), false, &p.asks).unwrap();
    assert_eq!(forge.pr("b3").stack.unwrap().number, forge.pr("b1").stack.unwrap().number);
}

/// What is open onto a branch that others build on is a stack of its own there.
#[test]
fn a_stack_on_a_shared_base_is_linked_onto_that() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::GitHub);
    forge.set_shared(&["test"]);
    for (b, on) in [("test", "main"), ("c1", "test"), ("c2", "c1")] {
        sh(&work, &["checkout", "-q", "-b", b, on]);
        commit(&work, b, "x\n", b);
        track(&git, b, on).unwrap();
        submit_current_branch(&git, &forge, Some(on), false, &asks_nobody(&git)).unwrap();
    }
    forge.links_stacks();
    commit(&work, "more", "x\n", "more");
    let p = plan::push(&git, &forge, "c2", None).unwrap();
    assert_eq!(p.steps, ["Push c2 to origin", "Link #2 and #3 as one stack"]);
    submit_current_branch(&git, &forge, None, false, &p.asks).unwrap();
    assert_eq!(linked(&forge, &["test", "c1", "c2"]), [false, true, true]);
    assert_eq!(forge.pr("c1").stack.unwrap().base, "test");
}

/// A host's stack is one line, so a second branch on the same parent cannot join it, and no push says it will.
#[test]
fn a_branch_beside_a_linked_one_is_not_linked() {
    let (_t, work, git, forge) = two_stacks();
    let ids = ["b1", "b2"].map(|b| forge.pr(b).id);
    forge.link_stack(&ids, "main").unwrap();
    sh(&work, &["checkout", "-q", "-b", "beside", "b1"]);
    commit(&work, "beside", "x\n", "beside");
    let p = plan::push(&git, &forge, "beside", Some("b1")).unwrap();
    assert!(!p.steps.iter().any(|s| s.starts_with("Link")), "{p:?}");
    let done = submit_current_branch(&git, &forge, Some("b1"), false, &p.asks).unwrap();
    assert_eq!(push_sentence(&done).unwrap(), "Opened #5");
}

/// To send the lowest elsewhere takes the stack apart, and the one that was in it is linked again.
#[test]
fn a_push_that_sends_one_elsewhere_links_the_ones_it_was_linked_with() {
    let (_t, work, git, forge) = two_stacks();
    sh(&work, &["checkout", "-q", "-b", "a0", "b1"]);
    commit(&work, "a0", "x\n", "a0");
    track(&git, "a0", "b1").unwrap();
    submit_current_branch(&git, &forge, Some("b1"), false, &asks_nobody(&git)).unwrap();
    forge.link_stack(&["b1", "b2"].map(|b| forge.pr(b).id), "main").unwrap();
    sh(&work, &["checkout", "-q", "b1"]);
    sh(&work, &["rebase", "-q", "--onto", "a1", "main", "b1"]);
    track(&git, "b1", "a1").unwrap();
    let p = plan::push(&git, &forge, "b1", None).unwrap();
    assert_eq!(p.steps.last().unwrap(), "Link #1, #3 and #4 as one stack", "{p:?}");
    submit_current_branch(&git, &forge, None, false, &p.asks).unwrap();
    assert_eq!(linked(&forge, &["a1", "b1", "b2", "a0"]), [true, true, true, false]);
}

/// Sent to another branch than its plan was read for, it is not what a person saw: nothing goes up, moves or is linked.
#[test]
fn a_push_onto_another_branch_than_its_plans_sends_nothing() {
    let (_t, work, git, forge) = two_stacks();
    let p = plan::push(&git, &forge, "b2", None).unwrap();
    sh(&work, &["rebase", "-q", "--onto", "main", "b1", "b2"]);
    let was = (sh(&work, &["ls-remote", "origin"]), forge.pr("b2").destination_branch);
    let stops = submit_current_branch(&git, &forge, Some("main"), false, &p.asks).unwrap_err();
    assert!(stops.is::<plan::Moved>(), "{stops:#}");
    assert_eq!((sh(&work, &["ls-remote", "origin"]), forge.pr("b2").destination_branch), was);
}

/// The push stands where the host refuses the link, and the no is told.
#[test]
fn a_link_that_the_host_refuses_is_told() {
    let (_t, _work, git, forge) = two_stacks();
    let p = plan::push(&git, &forge, "b2", None).unwrap();
    forge.fail_next("link_stack", 1, "422 not a stack");
    let done = submit_current_branch(&git, &forge, None, false, &p.asks).unwrap();
    let said = push_sentence(&done).unwrap();
    assert!(said.starts_with("Pushed #4. The host did not link #3 and #4 as one stack: "), "{said}");
    assert!(done.stopped.is_none());
}

/// A stack with nothing new to push is not touched by a push of all.
#[test]
fn a_push_of_all_links_only_the_stacks_it_pushes_something_of() {
    let (_t, _work, git, forge) = two_stacks();
    let p = plan::push_all(&git, &forge).unwrap();
    assert_eq!(p.steps, ["Push b2 to origin", "Link #3 and #4 as one stack"]);
    submit_all(&git, &forge, &p.asks).unwrap();
    assert_eq!(linked(&forge, &["a1", "a2", "b1", "b2"]), [false, false, true, true]);
}

/// Somebody else's pull request is linked only by a push whose plan named it.
#[test]
fn somebody_elses_pull_request_is_linked_only_where_the_plan_named_it() {
    let (_t, work, git, forge) = two_stacks();
    ["a2", "a1"].iter().for_each(|b| untrack(&git, b).unwrap());
    forge.set_author("a1", "Astrid");
    sh(&work, &["checkout", "-q", "a2"]);
    track(&git, "a2", "a1").unwrap();
    commit(&work, "mine", "x\n", "mine");
    let p = plan::push(&git, &forge, "a2", None).unwrap();
    assert_eq!(p.steps, ["Push a2 to origin", "Link Astrid's #1 and #2 as one stack"]);
    submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    assert_eq!(linked(&forge, &["a1", "a2"]), [false, false], "nobody was told of it");
    commit(&work, "mine too", "x\n", "mine too");
    let p = plan::push(&git, &forge, "a2", None).unwrap();
    submit_current_branch(&git, &forge, None, false, &p.asks).unwrap();
    assert_eq!(linked(&forge, &["a1", "a2"]), [true, true]);
}

fn commits_named(said: &str) -> bool {
    said.split(|c: char| !c.is_alphanumeric())
        .any(|w| w.len() >= 7 && w.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Its plan has the link, with the pull request that takes the old one's place, and its answer says what came of it.
#[test]
fn a_rename_links_only_the_stack_its_plan_names() {
    let (_t, _work, git, forge) = two_stacks();
    let p = rename::plan(&git, Some(&forge), "b1", "c1").unwrap();
    let link = "Link c1's new pull request and #4 as one stack";
    assert_eq!((p.does().last().unwrap(), p.steps().last().unwrap()), (&link.to_string(), &link.to_string()));
    let ran = rename::run(&git, Some(&forge), &p, true).unwrap();
    let said = p.told(ran).told();
    assert_eq!(
        said,
        "Renamed b1 to c1: #5 takes the place of #3, which is declined. #4 now targets c1. \
         Linked #5 and #4 as one stack"
    );
    assert_eq!(linked(&forge, &["a1", "a2", "c1", "b2"]), [false, false, true, true]);

    let p = rename::plan(&git, Some(&forge), "b2", "c2").unwrap();
    assert_eq!(p.does().last().unwrap(), "Link #5 and c2's new pull request as one stack");
    let ran = rename::run(&git, Some(&forge), &p, true).unwrap();
    assert!(ran.done.last().unwrap().starts_with("Linked #5 and #6"), "{ran:?}");
    assert_eq!(forge.pr("c1").stack.unwrap().number, forge.pr("c2").stack.unwrap().number);

    forge.set_author("a1", "Astrid");
    untrack(&git, "a2").unwrap();
    untrack(&git, "a1").unwrap();
    track(&git, "a2", "a1").unwrap();
    let p = rename::plan(&git, Some(&forge), "a2", "z2").unwrap();
    assert_eq!(p.does().last().unwrap(), "Link Astrid's #1 and z2's new pull request as one stack");
    forge.fail_next("link_stack", 1, "422 not a stack");
    let ran = rename::run(&git, Some(&forge), &p, true).unwrap();
    let said = p.told(ran).told();
    assert!(said.contains("The host did not link Astrid's #1 and #7 as one stack: "), "{said}");
}

/// Where it stopped, each thing that it did is said, and no commit.
#[test]
fn a_rename_that_stopped_says_what_it_did() {
    let (_t, _work, git, forge) = two_stacks();
    let p = rename::plan(&git, Some(&forge), "b2", "c2").unwrap();
    forge.fail_next("decline", 1, "500 not now");
    let ran = rename::run(&git, Some(&forge), &p, true).unwrap();
    assert!(ran.is_partial());
    let said = p.told(ran).told();
    assert!(said.starts_with("Pushed c2. Opened #5 from c2") && !said.contains("Renamed"), "{said}");
    assert!(!commits_named(&said), "{said}");
    let p = rename::plan(&git, Some(&forge), "b2", "c2").unwrap();
    let ran = rename::run(&git, Some(&forge), &p, true).unwrap();
    let said = p.told(ran).told();
    assert!(said.starts_with("Renamed b2 to c2: #5 takes the place of #4, which is declined"), "{said}");
}

/// What is left of the stack is linked, as the plan has it, and nothing where that is one there already.
#[test]
fn a_fold_links_only_the_stack_its_plan_names() {
    for before in [false, true] {
        let (_t, work, git, forge) = two_stacks();
        sh(&work, &["checkout", "-q", "-b", "b3"]);
        commit(&work, "b3", "x\n", "b3");
        track(&git, "b3", "b2").unwrap();
        submit_current_branch(&git, &forge, Some("b2"), false, &asks_nobody(&git)).unwrap();
        if before {
            forge.link_stack(&[3, 4, 5], "main").unwrap();
        }
        sh(&work, &["checkout", "-q", "b2"]);
        let p = fold::plan(&git, &forge, "b2").unwrap();
        let link = "Link #3 and #5 as one stack".to_string();
        assert!(p.steps().last() == Some(&link) && p.costs().contains(&link), "{p:?}");
        assert!(p.plain().contains(&"The host links #3 and #5 as one stack.".to_string()), "{p:?}");
        let ran = fold::run(&git, &forge, &p, None).unwrap();
        assert_eq!(ran.done.last().unwrap(), "Linked #3 and #5 as one stack");
        assert_eq!(linked(&forge, &["a1", "a2", "b1", "b3"]), [false, false, true, true]);
        sh(&work, &["checkout", "-q", "b3"]);
        assert_eq!(fold::plan(&git, &forge, "b3").unwrap().link, None);
    }
}

/// One that is on the newest of its parent has nothing done to it, and its plan says no more than that.
#[test]
fn a_sync_with_nothing_to_catch_up_promises_nothing() {
    use murdock_core::config::SyncHow;
    for how in [SyncHow::Rebase, SyncHow::Merge] {
        let (_t, work, git) = repo();
        two_level(&work, &git);
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
        let was = sh(&work, &["for-each-ref", "refs/heads", "refs/remotes"]);
        let p = plan::sync_pr(&git, &forge, "feat-a", how).unwrap();
        assert!(p.steps.is_empty() && p.blocked.is_none(), "{p:?}");
        assert_eq!(p.notes, ["feat-a has all of main already, so nothing changes"]);
        let ran = murdock_core::stack::sync_pr(&git, &forge, "feat-a", how, p.shown().unwrap()).unwrap();
        assert!(ran.is_nothing(), "{ran:?}");
        assert_eq!(sh(&work, &["for-each-ref", "refs/heads", "refs/remotes"]), was);

        // By hand onto what trunk got, and on origin so.
        sh(&work, &["checkout", "-q", "main"]);
        commit(&work, "m.txt", "m\n", "trunk moves on");
        sh(&work, &["push", "-q", "origin", "main"]);
        sh(&work, &["rebase", "-q", "main", "feat-a"]);
        sh(&work, &["push", "-q", "-f", "origin", "feat-a"]);
        untrack(&git, "feat-b").unwrap();
        let p = plan::sync_pr(&git, &forge, "feat-a", how).unwrap();
        assert!(p.steps.is_empty(), "{p:?}");
        let ran = murdock_core::stack::sync_pr(&git, &forge, "feat-a", how, p.shown().unwrap()).unwrap();
        assert!(ran.is_nothing(), "{ran:?}");

        // And once more, not sent yet: that replaces what origin has.
        sh(&work, &["checkout", "-q", "main"]);
        commit(&work, "m2.txt", "m\n", "trunk moves on again");
        sh(&work, &["push", "-q", "origin", "main"]);
        sh(&work, &["rebase", "-q", "main", "feat-a"]);
        let p = plan::sync_pr(&git, &forge, "feat-a", how).unwrap();
        assert_eq!(p.steps, ["Force push feat-a to origin"], "{p:?}");
        assert!(p.notes.iter().any(|n| plan::rewrites(n)), "{p:?}");
    }
}
