//! The host misbehaving halfway through a flow (`docs/robustness.md`, T2 and T3).
//!
//! Each flow is asked to fail at step *k* of *n* and has to say two things: what landed before
//! it stopped, and exactly where it stopped. Then the same flow is run again from the state the
//! stop left behind and has to finish — idempotence, which is the whole recovery story.

use murdock_core::flow::Next;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{PrState, ProviderKind};
use murdock_core::stack::merge::{plan, run};
use murdock_core::stack::{
    BranchState, Store, Submitted, resubmit, said::push_sentence, submit_all, submit_current_branch, sync,
    update,
};

mod support;
use support::*;

#[test]
fn a_push_refused_on_the_third_pull_request_names_the_two_it_opened_and_finishes_when_run_again() {
    let (_t, work, git) = repo();
    greek(&work, &git, true);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.fail_next("create_pr", 3, "the host said no");

    let report = submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    let opened: Vec<&str> = report.iter().map(|s| s.pr().unwrap().source_branch.as_str()).collect();
    assert_eq!(opened, ["feat-a", "feat-b"], "the two the host took are in the report");
    assert!(report.iter().all(|s| matches!(s, Submitted::Created(_))));
    let stopped = report.stopped.as_ref().expect("stopped at the third");
    assert_eq!(stopped.at.as_deref(), Some("feat-c"));
    assert!(stopped.reason.contains("the host said no"), "{stopped:?}");
    assert_eq!(stopped.next, Next::Again);
    assert_eq!(
        sh(&work, &["rev-parse", "origin/feat-c"]),
        sh(&work, &["rev-parse", "feat-c"]),
        "uploaded before the host was asked"
    );

    let again = submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    assert!(!again.is_partial(), "{again:?}");
    let kinds: Vec<&str> = again
        .iter()
        .map(|s| match s {
            Submitted::Created(_) => "created",
            Submitted::Open { .. } => "open",
            Submitted::Retargeted { .. } => "retargeted",
            Submitted::Kept { .. } => "kept",
            Submitted::Linked { .. } => "linked",
            Submitted::Words(_) => "words",
        })
        .collect();
    assert_eq!(kinds, ["open", "open", "created"], "the two already open are found, the third is made");
    assert_eq!(forge.calls("create_pr"), 4, "three that landed and the one refused");
}

#[test]
fn a_push_that_stops_says_what_went_up_above_the_stop() {
    let (_t, work, git) = repo();
    greek(&work, &git, true);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    forge.set_state("feat-b", PrState::Declined);
    for b in ["feat-b", "feat-c"] {
        sh(&work, &["checkout", "-q", b]);
        commit(&work, &format!("{b}-2.txt"), "more\n", "more");
    }
    forge.fail_next("create_pr", 1, "the host said no");

    let report = submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    assert_eq!(report.stopped.as_ref().and_then(|s| s.at.as_deref()), Some("feat-b"));
    assert_eq!(push_sentence(&report).as_deref(), Some("Pushed #3"), "{report:?}");
}

#[test]
fn push_all_stops_where_the_host_refuses_and_the_rest_goes_up_on_the_next_run() {
    let (_t, work, git) = repo();
    greek(&work, &git, true);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.fail_next("create_pr", 2, "the host said no");

    let report = submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    assert_eq!(report.len(), 1);
    assert_eq!(report.stopped.as_ref().and_then(|s| s.at.as_deref()), Some("feat-b"));

    let again = submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    assert!(!again.is_partial());
    assert_eq!(again.len(), 3);
    assert!(forge.pr("feat-c").state == PrState::Open);
}

#[test]
fn a_sync_the_host_stops_mid_retarget_reports_where_and_finishes_when_run_again() {
    let (t, _work, git, forge) = pushed(ProviderKind::Bitbucket);
    merges(&t.path().join("origin.git"), &forge, "feat-a");
    forge.fail_next("update_pr_destination", 1, "the host said no");

    let report = sync(&git, &forge).unwrap();
    let stopped = report.stopped.as_ref().expect("the retarget is refused");
    assert_eq!(stopped.at.as_deref(), Some("feat-b"));
    assert!(stopped.reason.contains("retargeting #2"), "{stopped:?}");
    assert_eq!(stopped.next, Next::Again);
    // Nothing the host did not confirm is believed: feat-a stays, feat-b still points at it.
    assert!(git.branch_exists("feat-a"));
    assert_eq!(Store::load(&git).unwrap().get("feat-b").unwrap().parent, "feat-a");
    assert_eq!(forge.pr("feat-b").destination_branch, "feat-a");

    let again = sync(&git, &forge).unwrap();
    assert!(!again.is_partial(), "{again:?}");
    assert!(again.iter().any(|l| l.contains("feat-b: destination feat-a → main")), "{again:?}");
    assert!(again.iter().any(|l| l == "feat-a: merged, branch deleted"), "{again:?}");
    assert!(again.iter().any(|l| l == "#2 feat-b: restacked and pushed"), "{again:?}");
    assert!(!git.branch_exists("feat-a"));
    assert_eq!(Store::load(&git).unwrap().get("feat-b").unwrap().parent, "main");
    assert_eq!(forge.pr("feat-b").destination_branch, "main");
}

#[test]
fn a_stack_merge_the_host_stops_at_the_second_names_the_first_and_the_rest_lands_after_a_sync() {
    let (_t, work, git) = repo();
    greek(&work, &git, true);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    forge.fail_next("merge", 2, "the host said no");

    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();
    assert_eq!(p.steps.len(), 3);
    let report = run(&git, &forge, &p).unwrap();
    assert_eq!(p.landed(&report), 1, "one merged before the refusal: {report:?}");
    assert!(report[0].starts_with("merged #1 feat-a → main"), "{report:?}");
    assert_eq!(report[1..], ["#2 feat-b: destination feat-a → main"], "what it moved on the host is said");
    let stopped = report.stopped.as_ref().expect("stopped at the second");
    assert_eq!(stopped.at.as_deref(), Some("feat-b"));
    assert!(stopped.reason.contains("the host said no"), "{stopped:?}");
    assert_eq!(forge.pr("feat-a").state, PrState::Merged);
    assert_eq!(forge.pr("feat-b").state, PrState::Open);

    // The host fast-forwarded trunk to feat-a; the sync that follows a merge retires feat-a and
    // points feat-b at main, which is what makes the next plan's first step feat-b → main.
    sh(&work, &["push", "-q", "origin", "feat-a:main"]);
    let synced = sync(&git, &forge).unwrap();
    assert!(!synced.is_partial(), "{synced:?}");
    assert_eq!(forge.pr("feat-b").destination_branch, "main");

    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();
    let steps: Vec<(&str, &str)> = p.steps.iter().map(|s| (s.branch.as_str(), s.onto.as_str())).collect();
    assert_eq!(steps, [("feat-b", "main"), ("feat-c", "feat-b")], "stop: {:?}", p.stop);
    let again = run(&git, &forge, &p).unwrap();
    assert!(!again.is_partial(), "{again:?}");
    assert_eq!(p.landed(&again), 2);
    for b in ["feat-a", "feat-b", "feat-c"] {
        assert_eq!(forge.pr(b).state, PrState::Merged, "{b} landed");
    }
}

/// Nobody fetched it, and it is found before anything moves: the restack asks origin as it begins.
#[test]
fn a_restack_finds_what_a_teammate_pushed_since_the_last_fetch() {
    let (t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    mate_pushes(&t.path().join("origin.git"), "feat-a", ("theirs.txt", "theirs\n"), "a: theirs");
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "m.txt", "m\n", "main: moves on");
    let at = || sh(&t.path().join("origin.git"), &["for-each-ref"]);
    let was = (at(), git.rev_parse("feat-a").unwrap(), git.rev_parse("feat-b").unwrap());

    let report = update(&git, &forge, "feat-a").unwrap();
    assert!(report.done.is_empty(), "{report:?}");
    let why = &report.stopped.as_ref().unwrap().reason;
    assert!(why.contains("origin/feat-a has 1 commit feat-a here does not: a: theirs"), "{why}");
    assert_eq!((at(), git.rev_parse("feat-a").unwrap(), git.rev_parse("feat-b").unwrap()), was);
}

/// Whether there is a pull request for it or not, and for a fold as for a restack.
#[test]
fn a_commit_on_a_branch_of_no_pull_request_is_found_too() {
    use murdock_core::stack::fold;
    let (t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    for b in ["feat-a", "feat-b"] {
        murdock_core::stack::push_branch(&git, b).unwrap();
    }
    sh(&work, &["checkout", "-q", "main"]);
    let plan = fold::plan(&git, &forge, "feat-b").unwrap();
    let origin = t.path().join("origin.git");
    mates_commit(&origin, "feat-b", "theirs", &[]);
    let was = sh(&work, &["rev-parse", "feat-a", "feat-b"]);
    let says = "origin/feat-b has 1 commit feat-b here does not: theirs";

    for e in
        [fold::run(&git, &forge, &plan, None).unwrap_err(), fold::plan(&git, &forge, "feat-b").unwrap_err()]
    {
        assert!(format!("{e:#}").contains(says), "{e:#}");
    }
    assert_eq!(sh(&work, &["rev-parse", "feat-a", "feat-b"]), was);

    commit(&work, "m.txt", "m\n", "main: moves on");
    let report = update(&git, &forge, "feat-a").unwrap();
    assert_eq!(report.done, ["feat-a: restacked"]);
    assert!(report.stopped.unwrap().reason.contains(says));
    assert_eq!(git.rev_parse("feat-b").unwrap(), was.lines().nth(1).unwrap());
}

/// A restack here needs no origin, and one that does not answer is named.
#[test]
fn a_restack_goes_on_where_origin_cannot_be_asked_and_says_so() {
    use murdock_core::stack::{plan::Pin, restack_seen};
    let (_t, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "m.txt", "m\n", "main: moves on");
    sh(&work, &["remote", "set-url", "origin", "/nowhere/origin.git"]);
    let seen = Pin::of(&git, "feat-a", None).unwrap();
    let (went, unasked) = restack_seen(&git, None, "feat-a", &seen).unwrap();
    assert!(matches!(went, murdock_core::stack::Restacked::Done(done) if done == ["feat-a", "feat-b"]));
    assert!(unasked.unwrap().starts_with("asking origin where its branches are: "));
}

/// Once it is known here that a branch lacks a teammate's commit, its push would be refused: the plan
/// stops there and says whose commit, and a run moves and sends nothing of it or of what is on it.
#[test]
fn a_restack_stops_at_a_branch_that_lacks_what_origin_has() {
    use murdock_core::config::SyncHow;
    use murdock_core::stack::{plan as flow_plan, pull_remote, sync_pr};
    let (t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    mate_pushes(&t.path().join("origin.git"), "feat-a", ("theirs.txt", "theirs\n"), "a: theirs");
    sh(&work, &["fetch", "-q"]);
    let refs =
        || sh(&work, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads", "refs/remotes"]);
    // Only behind it, and then with a commit of its own beside it.
    for amended in [false, true] {
        sh(&work, &["checkout", "-q", if amended { "feat-a" } else { "main" }]);
        commit(&work, if amended { "a-more.txt" } else { "m.txt" }, "more\n", "moves on");
        sh(&work, &["checkout", "-q", "main"]);
        let was = refs();
        let says = "feat-a is not restacked: origin/feat-a has 1 commit feat-a here does not: a: theirs. It \
                    stays where it was with feat-b, which stacks on it. Pull feat-a first, then Restack again";
        let plan = murdock_core::stack::plan::restack(&git, &forge, "feat-a").unwrap();
        assert_eq!((plan.steps.len(), plan.blocked.as_deref()), (0, Some(says)));
        let report = update(&git, &forge, "feat-a").unwrap();
        assert_eq!((report.done.len(), report.stopped.unwrap().reason.as_str()), (0, says));
        for how in [SyncHow::Rebase, SyncHow::Merge] {
            let plan = flow_plan::sync_pr(&git, &forge, "feat-a", how).unwrap();
            assert!(plan.blocked.is_some_and(|w| w.contains("Pull feat-a first")), "{how:?}");
            match sync_pr(&git, &forge, "feat-a", how, None) {
                Ok(r) => assert!(r.stopped.unwrap().reason.contains("Pull feat-a first")),
                Err(e) => assert!(format!("{e:#}").contains("Pull feat-a first"), "{e:#}"),
            }
        }
        for plan in [
            flow_plan::push(&git, &forge, "feat-b", None).unwrap(),
            flow_plan::push_stack(&git, &forge, "feat-b").unwrap(),
        ] {
            assert!(plan.blocked.is_some_and(|w| w.contains("Pull feat-a first")));
        }
        assert!(submit_all(&git, &forge, &asks_nobody(&git)).is_err());
        assert_eq!(refs(), was, "refused, and something moved");
    }
    pull_remote(&git, "feat-a").unwrap();
    let report = update(&git, &forge, "feat-a").unwrap();
    assert!(!report.is_partial(), "{report:?}");
    assert!(git.subjects("main", "origin/feat-b").unwrap().contains(&"a: theirs".to_string()));
}

#[test]
fn a_restack_whose_push_is_refused_keeps_the_restack_and_says_the_branches_wait_for_push() {
    let (t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "m.txt", "m\n", "main: moves on");
    sh(&work, &["checkout", "-q", "feat-b"]);
    refuse_pushes(&t.path().join("origin.git"));

    let report = update(&git, &forge, "feat-a").unwrap();
    assert_eq!(report.done, ["#1 feat-a: restacked, not pushed", "#2 feat-b: restacked, not pushed"]);
    let told = report.told();
    assert!(told.starts_with("Restacked #1 and #2, not pushed: "), "said once, with why: {told}");
    assert!(told.ends_with(". They are kept here. A push sends them"), "{told}");
    let stopped = report.stopped.as_ref().expect("the push is refused");
    assert!(stopped.reason.contains("origin refused"), "{stopped:?}");
    assert_eq!(stopped.next, Next::Push, "the restack is done; what is left is a push");
    for i in infos(&git, &forge) {
        if i.branch != "main" {
            assert!(matches!(i.state, BranchState::Unpushed { .. }), "{}: {:?}", i.branch, i.state);
        }
    }

    // origin lets pushes through again: Push on the row is the flow that finishes it.
    std::fs::remove_file(t.path().join("origin.git/hooks/pre-receive")).unwrap();
    let pushed = resubmit(&git, &forge, "feat-b", false, &asks_nobody(&git)).unwrap();
    assert!(!pushed.is_partial());
    assert_eq!(sh(&work, &["rev-parse", "origin/feat-b"]), sh(&work, &["rev-parse", "feat-b"]));
}

/// What the card said it would leave is left: the rest is done, and nothing stopped.
#[test]
fn a_restack_that_leaves_what_it_said_it_would_is_done() {
    let (t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    puts_on(&t.path().join("origin.git"), "feat-b", "theirs");
    sh(&work, &["fetch", "-q"]);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "m.txt", "m\n", "main: moves on");

    let shown = murdock_core::stack::plan::restack(&git, &forge, "feat-a").unwrap().notes;
    let report = update(&git, &forge, "feat-a").unwrap();
    assert!(report.clone().as_shown(&[]).is_partial(), "nobody was told");
    let report = report.as_shown(&shown);
    assert!(!report.is_partial(), "{shown:?} {report:?}");
    let told = report.told();
    assert!(
        told.starts_with("Restacked and pushed #1. ") && told.contains("\nfeat-b is not restacked: "),
        "{told}"
    );
    assert!(told.ends_with("Pull feat-b first, then Restack again"), "{told}");
}

/// Git's own words are for who copies them, and what is said holds what became of the work.
#[test]
fn origin_away_halfway_is_said_without_git() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "m.txt", "m\n", "main: moves on");
    sh(&work, &["remote", "set-url", "origin", "/nowhere/at/all.git"]);
    let why = update(&git, &forge, "feat-a").unwrap().told();
    let told = murdock_core::notice::plain(&why);
    let says = "Restacked #1 and #2, not pushed: origin does not answer. They are kept here, push them when origin is back";
    assert_eq!(told, says);
    assert!(!told.contains("git ") && !told.contains("fatal"), "{told}");
    assert!(
        why.contains("'/nowhere/at/all.git' does not appear to be a git repository"),
        "a copy has it: {why}"
    );
}

/// Pull requests by number and branches by name, with no hash; and where origin moved on, that it did.
#[test]
fn an_undo_says_what_is_as_it_was_and_who_is_in_its_way() {
    use murdock_core::git::journal::{self, By, Way};
    for moved in [false, true] {
        let (t, work, git) = repo();
        two_level(&work, &git);
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
        sh(&work, &["checkout", "-q", "main"]);
        commit(&work, "m.txt", "m\n", "main: moves on");
        let ran = journal::recorded(&git, By::Window, "restack feat-a", |git| update(git, &forge, "feat-a"));
        let (out, record) = ran.unwrap();
        assert!(!out.unwrap().is_partial());
        let entry = record.back().unwrap();
        assert!(matches!(entry.way, Way::Back(_)));
        let named = |b: &str| if b == "feat-a" { "#1".to_string() } else { b.to_string() };
        assert_eq!(entry.undone(named), "#1 and feat-b are as they were before the restack");
        if !moved {
            journal::undo(&git, &entry).unwrap();
            continue;
        }
        puts_on(&t.path().join("origin.git"), "feat-b", "theirs");
        let was = sh(&work, &["for-each-ref"]);
        let e = format!("{:#}", journal::undo(&git, &entry).unwrap_err());
        let said = murdock_core::notice::plain(&e);
        assert_eq!(said, "origin/feat-b has moved since; nothing was undone, and nothing is lost");
        assert!(e.contains("git push"), "git's own words are kept: {e}");
        assert_eq!(was, sh(&work, &["for-each-ref"]));
    }
}
