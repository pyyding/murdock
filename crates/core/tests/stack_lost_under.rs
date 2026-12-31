//! A teammate takes a commit off the branch mine sits on, which I have checked out: every door says so and ends with
//! the step that takes it out of my pull request. Over every order of it the law is `oracle_stack_lost_under`.

mod support;

use std::path::PathBuf;

use murdock_core::config::SyncHow;
use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::{Forge, ProviderKind};
use murdock_core::git::journal::Recording;
use murdock_core::stack::{Action, Op, offers, plan, pull_remote, sync, track};
use support::*;

struct World {
    _t: tempfile::TempDir,
    work: PathBuf,
    git: Recording,
    forge: FakeForge,
}

/// Mate's "theirs" of two commits with pull request #1, here too, and mine on it with #2.
fn on_theirs() -> World {
    let (t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::GitHub);
    sh(&work, &["checkout", "-q", "-b", "theirs", "main"]);
    let mate = ["-c", "user.name=Mate", "-c", "user.email=mate@example.com"];
    for name in ["kept", "takenoff"] {
        stage(&work, name, name);
        sh(&work, &[&mate[..], &["commit", "-q", "-m", name]].concat());
    }
    sh(&work, &["push", "-q", "origin", "main", "theirs"]);
    forge.open_as("Mate", "theirs", "main");
    sh(&work, &["checkout", "-q", "-b", "mine"]);
    adds(&work, "mine");
    track(&git, "mine", "theirs").unwrap();
    push_branch(&git, "mine").unwrap();
    forge.create_pr(&opens("mine", "theirs")).unwrap();
    World { _t: t, work, git, forge }
}

#[test]
fn a_commit_taken_off_under_mine_is_said_on_every_door() {
    let w = on_theirs();
    let (work, git, forge) = (&w.work, &w.git, &w.forge);
    takes_off(&work.with_file_name("origin.git"), "theirs");
    adds(work, "more");

    let named = "#2 shows 1 commit that is not on theirs any more on origin: “takenoff”. \
                 Pull theirs, then restack mine, to keep it out";
    let asked = plan::push_stack(git, forge, "mine").unwrap();
    assert!(asked.notes.iter().any(|n| n == named), "origin is asked, with no fetch: {:?}", asked.notes);
    let chain = [("mine".to_string(), "theirs".to_string())];
    let store = murdock_core::stack::Store::load(git).unwrap();
    assert_eq!(plan::push_takes_along(git, forge, &store, &chain).unwrap(), [named]);

    let said = sync(git, forge).unwrap().done;
    let ends =
        |l: &String| l.starts_with("#2 goes to theirs") && l.ends_with(". Pull theirs, then restack mine");
    assert!(said.iter().any(ends), "{said:?}");
    push_branch(git, "mine").unwrap();
    let rows = infos(git, forge);
    let of = |b: &str| rows.iter().find(|i| i.branch == b).unwrap();
    let (mine, theirs) = (of("mine"), of("theirs"));
    assert_eq!(mine.says(), "open · waiting for review · theirs changed on origin");
    assert_eq!(mine.next_step(SyncHow::Rebase).as_deref(), Some("Pull theirs, then restack mine"));
    assert_eq!(theirs.says(), "changed on origin");
    assert_eq!((theirs.action(), theirs.state.mine()), (Some(Action::Pull), false));
    assert_eq!(theirs.pull_says().as_deref(), Some("Take off 1 commit that origin has no more"));
    let all: Vec<_> = rows.iter().collect();
    let first = |i| offers::first(&all, i, false, false);
    assert_eq!(first(mine), Some(offers::First::Below("theirs".into())));
    assert_eq!(first(theirs), Some(offers::First::Own(Op::Pull { branch: "theirs".into() })));

    pull_remote(git, "theirs").unwrap();
    restack(git, "mine").unwrap();
    assert_eq!(sh(work, &["log", "--format=%s", "origin/theirs..mine"]), "more\nmine");
    let mine = row(git, forge, "mine").unwrap();
    assert_eq!((mine.facts.lost_under, mine.facts.rewrites), (0, true), "{}", mine.says());
}

/// Mine is on origin as it is already: only its pull request is new.
#[test]
fn one_that_is_only_opened_says_what_it_would_show() {
    let w = on_theirs();
    let (work, git, forge) = (&w.work, &w.git, &w.forge);
    sh(work, &["checkout", "-q", "-b", "new", "theirs"]);
    adds(work, "new");
    track(git, "new", "theirs").unwrap();
    push_branch(git, "new").unwrap();
    takes_off(&work.with_file_name("origin.git"), "theirs");
    let asked = plan::push_stack(git, forge, "new").unwrap();
    let says = |n: &String| n.contains("shows 1 commit that is not on theirs any more on origin: “takenoff”");
    assert!(asked.notes.iter().any(says), "{:?}", asked.notes);
}

/// An ordinary push of theirs is no such thing: a restack goes onto what origin has.
#[test]
fn more_on_theirs_leaves_their_row_and_mine_as_they_were() {
    let w = on_theirs();
    mates_commit(&w.work.with_file_name("origin.git"), "theirs", "another", &[]);
    sh(&w.work, &["fetch", "-q"]);
    let (mine, theirs) = (row(&w.git, &w.forge, "mine").unwrap(), row(&w.git, &w.forge, "theirs").unwrap());
    assert_eq!((mine.facts.lost_under, mine.action()), (0, Some(Action::Sync)));
    assert_eq!((theirs.says().as_str(), theirs.action()), ("open", Some(Action::Review)));
}
