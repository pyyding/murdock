//! Where an open pull request goes is the host's word, and a push touches none below what it is of
//! (`docs/stacking-model.md`, decision 38).

use std::path::Path;

use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::{Forge, PrState, ProviderKind};
use murdock_core::git::journal::Recording;
use murdock_core::stack::{
    Store, branch_states, decline, fold, merge, plan, rename, resubmit, retarget, submit_stack, sync, tidy,
    track, track_known,
};

mod support;
use support::*;

const HOST: ProviderKind = ProviderKind::Bitbucket;

/// `branch` on `on` with a commit of its own, tracked there.
fn cut(work: &Path, git: &Recording, branch: &str, on: &str) {
    sh(work, &["checkout", "-q", "-b", branch, on]);
    adds(work, branch);
    track(git, branch, on).unwrap();
}

/// `branch` on origin with an open pull request onto `onto`.
fn open(work: &Path, forge: &FakeForge, branch: &str, onto: &str) -> u64 {
    sh(work, &["push", "-q", "origin", branch]);
    let id = forge.create_pr(&opens(branch, onto)).unwrap().id;
    forge.set_source_commit(branch, &sh(work, &["rev-parse", branch]));
    id
}

/// main ← low (#1) ← mid, which was never pushed ← top, whose pull request #2 was opened onto low before mid was put
/// between them. A sync has seen it all.
fn owners() -> (tempfile::TempDir, std::path::PathBuf, Recording, FakeForge) {
    let (t, work, git) = repo();
    let forge = FakeForge::new(HOST);
    cut(&work, &git, "low", "main");
    open(&work, &forge, "low", "main");
    cut(&work, &git, "mid", "low");
    cut(&work, &git, "top", "mid");
    open(&work, &forge, "top", "low");
    sync(&git, &forge).unwrap();
    (t, work, git, forge)
}

fn parent(git: &Recording, b: &str) -> String {
    Store::load(git).unwrap().get(b).unwrap().parent.clone()
}

/// Where each open pull request goes on the host.
fn goes(forge: &FakeForge) -> Vec<(String, String)> {
    let mut all: Vec<_> =
        forge.list_open_prs().unwrap().into_iter().map(|p| (p.source_branch, p.destination_branch)).collect();
    all.sort();
    all
}

fn pairs(of: &[(&str, &str)]) -> Vec<(String, String)> {
    of.iter().map(|(b, on)| (b.to_string(), on.to_string())).collect()
}

/// A push of `next`, new on `on`, opens that alone: no other pull request is opened or goes elsewhere.
fn next_goes_alone(work: &Path, git: &Recording, forge: &FakeForge, on: &str) {
    let mut want = goes(forge);
    cut(work, git, "next", on);
    let p = plan::push_stack(git, forge, "next").unwrap();
    let steps = ["Push next to origin".to_string(), format!("Open the pull request from next onto {on}")];
    assert_eq!((p.blocked.as_deref(), &p.steps[..]), (None, &steps[..]), "{:?}", p.notes);
    submit_stack(git, forge, "next", false, &p.asks).unwrap();
    want.push(("next".into(), on.into()));
    want.sort();
    assert_eq!(goes(forge), want);
}

const FOLLOWED: &str = "#2 goes onto main on the host, so feat-b sits on main here now";

/// feat-b holds the commits of the declined one, and a push of what is on it was refused for that.
#[test]
fn a_parent_declined_here_is_not_opened_again_by_a_push() {
    let (_t, work, git, forge) = pushed(HOST);
    let plan = decline::plan(Some(&git), &forge, 1, &[]).unwrap();
    decline::run(Some(&git), &forge, &plan, true, &[]).unwrap();
    assert_eq!(parent(&git, "feat-b"), "main");
    next_goes_alone(&work, &git, &forge, "feat-b");
    assert_eq!(forge.pr("feat-a").state, PrState::Declined);
}

/// The push of next opened feat-a again, though feat-b went onto it all along.
#[test]
fn a_parent_declined_on_the_host_is_not_opened_again_by_a_push() {
    for synced in [false, true] {
        let (_t, work, git, forge) = pushed(HOST);
        forge.set_state("feat-a", PrState::Declined);
        if synced {
            sync(&git, &forge).unwrap();
        }
        next_goes_alone(&work, &git, &forge, "feat-b");
    }
}

/// The push of next pointed #2 back at feat-a, which is what a reviewer then read.
#[test]
fn a_pull_request_moved_on_the_host_takes_its_branch_along() {
    for (declined, how) in [(false, "push"), (true, "push"), (false, "sync"), (true, "sync"), (true, "tidy")]
    {
        let (_t, work, git, forge) = pushed(HOST);
        sync(&git, &forge).unwrap();
        let was = git.rev_parse("feat-b").unwrap();
        if declined {
            forge.set_state("feat-a", PrState::Declined);
        }
        forge.set_destination("feat-b", "main");
        let said = match how {
            "push" => {
                let p = plan::push_stack(&git, &forge, "feat-b").unwrap();
                assert_eq!((p.blocked.as_ref(), p.steps.len()), (None, 0), "{p:?}");
                assert_eq!(parent(&git, "feat-b"), "feat-a", "a plan writes nothing");
                p.pin.unwrap().check(&git).unwrap();
                submit_stack(&git, &forge, "feat-b", false, &p.asks).unwrap();
                p.notes
            }
            "sync" => sync(&git, &forge).unwrap().done,
            _ => tidy(&git, &forge).unwrap().done,
        };
        assert_eq!(said.iter().filter(|l| *l == FOLLOWED).count(), 1, "{how}: {said:?}");
        let t = Store::load(&git).unwrap().get("feat-b").unwrap().clone();
        assert_eq!((t.parent.as_str(), &t.base), ("main", &git.rev_parse("main").unwrap()));
        assert_eq!(git.rev_parse("feat-b").unwrap(), was, "{how}");
        assert_eq!(goes(&forge).last().unwrap().1, "main");
        next_goes_alone(&work, &git, &forge, "feat-b");
    }
}

/// top was put on mid here, and went onto main as low was declined.
#[test]
fn both_moved_is_a_question_with_two_answers() {
    for keeps in [false, true] {
        let (_t, work, git, forge) = owners();
        let plan = decline::plan(Some(&git), &forge, 1, &[]).unwrap();
        decline::run(Some(&git), &forge, &plan, true, &[]).unwrap();
        let asks = "#2 goes to main on the host, and top sits on mid here. `murdock track main` with top checked out \
                    follows the host, and `murdock track mid` keeps it on mid, so that its next push moves #2 there";
        let before = goes(&forge);
        let said = sync(&git, &forge).unwrap();
        assert_eq!(said.left.iter().map(|l| l.typed()).collect::<Vec<_>>(), [asks]);
        // A window has the answers as its buttons, and names no command.
        let plain = "#2 goes to main on the host, and top sits on mid here";
        assert!(said.told().contains(plain) && !said.told().contains('`'), "{said:?}");
        let p = plan::push_stack(&git, &forge, "top").unwrap();
        let q = p.question.unwrap();
        assert_eq!((p.blocked.as_deref(), q.asks()), (Some(asks), format!("{plain}. Which one is right?")));
        let answers = [("mid", "Keep it on mid"), ("main", "Follow the host: main")];
        assert_eq!(q.answers(), answers.map(|(on, says)| (on.into(), says.into())));
        let asked = |git: &Recording| {
            let rows = branch_states(git, &forge, &Store::load(git).unwrap(), &[]).unwrap();
            rows.into_iter().filter_map(|r| r.facts.question).collect::<Vec<_>>()
        };
        assert_eq!(asked(&git), [q], "its page knows before a push does");
        assert!(submit_stack(&git, &forge, "top", false, &asks_nobody(&git)).is_err());
        assert_eq!((goes(&forge), parent(&git, "top")), (before, "mid".into()));

        track_known(&git, Some(&forge), "top", if keeps { "mid" } else { "main" }).unwrap();
        let p = plan::push_stack(&git, &forge, "top").unwrap();
        let points = p.steps.iter().any(|s| s == "Point #2 at mid");
        assert_eq!((p.blocked, points), (None, keeps), "{:?}", p.steps);
        assert_eq!(asked(&git), []);
        next_goes_alone(&work, &git, &forge, "top");
    }
}

/// They sit on another branch because a person put them there, and the host has heard nothing of it.
#[test]
fn a_move_made_here_goes_up_with_its_own_push_alone() {
    let (_t, work, git, forge) = pushed(HOST);
    cut(&work, &git, "other", "main");
    open(&work, &forge, "other", "main");
    sync(&git, &forge).unwrap();
    sh(&work, &["checkout", "-q", "feat-b"]);
    sh(&work, &["rebase", "-q", "--onto", "other", "feat-a", "feat-b"]);
    track_known(&git, Some(&forge), "feat-b", "other").unwrap();
    assert!(!sync(&git, &forge).unwrap().done.iter().any(|l| l.contains("sits on feat-a here now")));
    assert_eq!(parent(&git, "feat-b"), "other", "a sync does not take it back");

    next_goes_alone(&work, &git, &forge, "feat-b");
    assert!(goes(&forge).contains(&("feat-b".into(), "feat-a".into())));
    let p = plan::push(&git, &forge, "feat-b", None).unwrap();
    assert!(p.steps.contains(&"Point #2 at other".to_string()), "{p:?}");
    resubmit(&git, &forge, "feat-b", false, &p.asks).unwrap();
    assert!(goes(&forge).contains(&("feat-b".into(), "other".into())));
    assert_eq!(plan::push(&git, &forge, "feat-b", None).unwrap().steps, Vec::<String>::new());
}

#[test]
fn a_push_opens_what_is_between_it_and_the_first_open_one() {
    let (_t, work, git, forge) = pushed(HOST);
    adds(&work, "feat-b");
    cut(&work, &git, "mid", "feat-b");
    cut(&work, &git, "top", "mid");
    let had = git.remote_tip("origin", "feat-b");
    let p = plan::push_stack(&git, &forge, "top").unwrap();
    let steps = [
        "Push mid, top to origin",
        "Open the pull request from mid onto feat-b",
        "Open the pull request from top onto mid",
    ];
    assert_eq!(p.steps, steps);
    let along = p.notes.iter().find(|n| n.contains("takes along"));
    assert!(along.is_some_and(|n| n.contains("1 commit of feat-b that is not pushed")), "{:?}", p.notes);
    submit_stack(&git, &forge, "top", false, &p.asks).unwrap();
    assert_eq!(git.remote_tip("origin", "feat-b"), had);
    assert_eq!(
        goes(&forge),
        pairs(&[("feat-a", "main"), ("feat-b", "feat-a"), ("mid", "feat-b"), ("top", "mid")])
    );

    // Everything is a person naming them all.
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    assert_eq!(git.remote_tip("origin", "feat-b"), git.rev_parse("feat-b").ok());
}

#[test]
fn every_plan_has_the_same_parent() {
    let (_t, work, git, forge) = pushed(HOST);
    sync(&git, &forge).unwrap();
    forge.set_destination("feat-b", "main");

    let rows = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
    let row = rows.iter().find(|r| r.branch == "feat-b").unwrap();
    assert_eq!(row.parent.as_deref(), Some("main"));
    let lands = merge::plan(&git, &forge, &rows, "feat-b").unwrap();
    assert_eq!(lands.steps.iter().map(|s| (&*s.branch, &*s.onto)).collect::<Vec<_>>(), [("feat-b", "main")]);
    let e = fold::plan(&git, &forge, "feat-b").unwrap_err();
    assert!(format!("{e:#}").contains("main"), "{e:#}");
    assert_eq!(parent(&git, "feat-b"), "feat-a", "none of them wrote it down");

    // The commits it had of feat-a are its own now, and a restack of it leaves feat-a alone.
    sh(&work, &["checkout", "-q", "main"]);
    adds(&work, "main");
    let was = git.rev_parse("feat-a").unwrap();
    let p = plan::restack(&git, &forge, "feat-b").unwrap();
    assert_eq!(p.notes.first().map(String::as_str), Some(FOLLOWED));
    let r = update(&git, &forge, "feat-b").unwrap();
    assert_eq!(r.done.first().map(String::as_str), Some(FOLLOWED), "{r:?}");
    assert!(git.is_ancestor("main", "feat-b"));
    assert_eq!(git.subjects("main", "feat-b").unwrap().len(), 2, "both of its own by now");
    assert_eq!(git.rev_parse("feat-a").unwrap(), was);
}

/// No fetch since somebody made the branch it goes onto now.
#[test]
fn a_place_that_is_not_here_yet_is_asked_about_and_then_followed() {
    let (t, work, git, forge) = pushed(HOST);
    sync(&git, &forge).unwrap();
    sh(&t.path().join("origin.git"), &["branch", "release", "main"]);
    forge.set_destination("feat-b", "release");
    let blocked = plan::push_stack(&git, &forge, "feat-b").unwrap().blocked.unwrap();
    assert!(blocked.contains("to release on the host, which is not here yet"), "{blocked}");
    sh(&work, &["fetch", "-q"]);
    let p = plan::push_stack(&git, &forge, "feat-b").unwrap();
    assert_eq!((p.blocked.as_ref(), p.steps.len()), (None, 0), "{p:?}");
    assert!(p.notes[0].contains("so feat-b sits on release here now"), "{p:?}");
}

#[test]
fn a_host_that_does_not_answer_stops_a_push_and_no_restack() {
    let (_t, _work, git, forge) = pushed(HOST);
    forge.refuse_next("prs_for_branches", 1, "timeout");
    assert!(plan::push_stack(&git, &forge, "feat-b").unwrap().blocked.is_some());
    forge.refuse_next("prs_for_branches", 1, "timeout");
    assert_eq!(plan::restack(&git, &forge, "feat-b").unwrap().blocked, None);
}

/// Its new pull request goes where the old one went, and the host moves it as any other.
#[test]
fn a_renamed_branch_follows_its_new_pull_request() {
    let (_t, _work, git, forge) = pushed(HOST);
    sync(&git, &forge).unwrap();
    let p = rename::plan(&git, Some(&forge), "feat-b", "feat-c").unwrap();
    rename::run(&git, Some(&forge), &p, true).unwrap();
    forge.set_destination("feat-c", "main");
    let p = plan::push_stack(&git, &forge, "feat-c").unwrap();
    assert_eq!((p.blocked.as_ref(), p.steps.len()), (None, 0), "{p:?}");
    assert!(p.notes[0].contains("so feat-c sits on main here now"), "{p:?}");
}

/// The host has it there already, so nothing of it goes up.
#[test]
fn a_branch_goes_where_its_pull_request_is_though_that_left_origin() {
    let (_t, work, git, forge) = pushed(HOST);
    cut(&work, &git, "other", "main");
    forge.set_destination("feat-b", "other");
    assert!(
        retarget(&git, &forge, "feat-a", "other", &goes_now(&forge, "feat-a")).is_err(),
        "the host has no such branch"
    );
    retarget(&git, &forge, "feat-b", "other", &goes_now(&forge, "feat-b")).unwrap();
    assert_eq!(parent(&git, "feat-b"), "other");
}

/// top went from mid onto low, so it is folded into low, and that is said before and after.
#[test]
fn a_fold_says_first_that_the_branch_sits_elsewhere_now() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(HOST);
    for (b, on) in [("low", "main"), ("mid", "low"), ("top", "mid")] {
        cut(&work, &git, b, on);
        open(&work, &forge, b, on);
    }
    sync(&git, &forge).unwrap();
    forge.set_destination("top", "low");
    let says = "#3 goes onto low on the host, so top sits on low here now";
    let p = fold::plan(&git, &forge, "top").unwrap();
    assert_eq!((p.parent.as_str(), p.costs()[0].as_str()), ("low", says));
    assert_eq!(p.plain()[0], format!("{says}."));
    assert_eq!(parent(&git, "top"), "mid", "a plan writes nothing");
    let ran = fold::run(&git, &forge, &p, None).unwrap();
    assert!(ran.stopped.is_none() && ran.done[0] == says, "{ran:?}");
}

/// A record from before the host's word was kept: nothing says which of the two moved.
#[test]
fn an_old_record_asks_until_it_is_answered() {
    let (_t, _work, git, forge) = pushed(HOST);
    sync(&git, &forge).unwrap();
    let mut store = Store::load(&git).unwrap();
    store.branches.get_mut("feat-b").unwrap().on_host = None;
    store.save(&git, "as before the change").unwrap();
    forge.set_destination("feat-b", "main");
    for round in 0..3 {
        let left = sync(&git, &forge).unwrap().left;
        assert_eq!(left.iter().filter(|l| l.branch == "feat-b").count(), 1, "{round}: {left:?}");
        assert_eq!((parent(&git, "feat-b"), goes(&forge).remove(1).1), ("feat-a".into(), "main".into()));
    }
    track_known(&git, Some(&forge), "feat-b", "feat-a").unwrap();
    assert_eq!(sync(&git, &forge).unwrap().left, []);
}

/// feat-a is squashed on the host, which points #2 at main. The sync that takes feat-a away moves feat-b off its commit,
/// and no answer that is missing may move it before.
#[test]
fn a_failed_answer_about_the_parent_follows_nothing() {
    for (fails, fetched) in [(false, false), (true, false), (true, true)] {
        let (t, work, git, forge) = pushed(HOST);
        let origin = t.path().join("origin.git");
        sync(&git, &forge).unwrap();
        merges(&origin, &forge, "feat-a");
        forge.set_destination("feat-b", "main");
        if fetched {
            sh(&work, &["fetch", "-q"]);
        }
        let was = Store::load(&git).unwrap().get("feat-b").cloned();
        let fail = || {
            forge.forget_failures();
            fails.then(|| forge.refuse_next("prs_for_branches", 2, "timeout"));
        };
        fail();
        let p = plan::push_stack(&git, &forge, "feat-b").unwrap();
        assert!(p.blocked.is_some() && p.question.is_none(), "{fails} {fetched}: {p:?}");
        fail();
        assert!(submit_stack(&git, &forge, "feat-b", false, &p.asks).is_err());
        fail();
        let ran = update(&git, &forge, "feat-b").map(|r| r.done);
        let now = Store::load(&git).unwrap().get("feat-b").cloned();
        assert_eq!(now, was, "{fails} {fetched}: {ran:?}");
        forge.forget_failures();
        sh(&work, &["fetch", "-q"]);
        let ran = sync(&git, &forge).unwrap();
        let own = git.subjects("origin/main", "feat-b").unwrap();
        assert_eq!((own.len(), ran.stopped), (1, None), "{fails} {fetched}: {own:?}");
    }
}

#[test]
#[ignore = "docs/oracle.md, Open: One that the host moved and merged before a sync heard of it"]
fn what_sat_on_one_the_host_moved_and_merged_follows_it() {
    let (t, work, git) = repo();
    let origin = t.path().join("origin.git");
    let forge = FakeForge::new(ProviderKind::GitLab);
    for (b, on) in [("base", "main"), ("low", "base"), ("mid", "low"), ("top", "mid")] {
        cut(&work, &git, b, on);
        open(&work, &forge, b, on);
    }
    sh(&work, &["checkout", "-q", "main"]);
    sync(&git, &forge).unwrap();
    forge.set_destination("mid", "base");
    let made = sh(&origin, &["commit-tree", "mid^{tree}", "-p", "base", "-m", "Merged mid"]);
    sh(&origin, &["update-ref", "refs/heads/base", &made]);
    forge.set_state("mid", PrState::Merged);
    forge.set_destination("top", "base");
    let ran = sync(&git, &forge).unwrap();
    assert_eq!((parent(&git, "top").as_str(), ran.left), ("base", Vec::new()));
}
