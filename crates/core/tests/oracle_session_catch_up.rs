//! Law: after one refresh the rows say what they would after a `git fetch` of everything: a teammate's push to a branch
//! of mine, to what it sits on or to trunk is on them at once. Origin is asked one question, and one more where
//! something moved, and the tidying beside the rows asks it nothing. One that is slow is not waited for.
//!
//! Source: the third walk, number 2 (2026-12-23); `docs/ui-flow.md`, "A refresh".
//! Domain: main ← a ← b, and main ← r ← c, where r is on origin alone and only the commits of c and its pull request
//! say so. Each is on origin, with a pull request or without, and c with up to two. Before each of up to four refreshes
//! a teammate does up to three things: puts a commit on one of them or on main, takes its newest off, deletes it, or
//! pushes a branch nobody here has. The branch checked out is any that is here.
//! Reference: git's own fetch of all of origin, then the same read.
//! Production path: `Session::{catch_up, tidy, branch_states_over, branch_status_over}` over a real origin.
//! Prove it rejects: with no branch in `told_by_origin`, trunk alone, or without what a pull request goes to, it goes
//! red; so does `one_question` where `tidy` asks by itself.

mod oracle;
mod support;

use murdock_core::forge::fake::opens;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use murdock_core::forge::cache::Cached;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{CreatePr, Forge, ProviderKind};
use murdock_core::session::Session;
use murdock_core::stack::{BranchState, track};
use proptest::prelude::*;
use support::*;

/// `r` is on origin alone.
const BRANCHES: [&str; 5] = ["main", "a", "b", "c", "r"];
/// Each branch, how it stands, and what origin alone has of it.
type Rows = Vec<(String, BranchState, Vec<String>)>;

const PATIENT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy)]
enum Does {
    PutsOn(usize),
    TakesOff(usize),
    Deletes(usize),
    PushesNew,
}

struct World {
    tmp: tempfile::TempDir,
    work: std::path::PathBuf,
    session: Arc<Session>,
    fake: Arc<FakeForge>,
}

fn mine(branch: &str, into: &str) -> CreatePr {
    opens(branch, into)
}

fn world(open: [bool; 5], on: usize) -> World {
    static MADE: Made = Made::new();
    let (tmp, work, git) = MADE.repo(|work, git| {
        for (b, under) in [("a", "main"), ("b", "a"), ("r", "main"), ("c", "r")] {
            sh(work, &["checkout", "-q", "-b", b, under]);
            for n in 0..2 {
                commit(work, &format!("{b}{n}"), "x\n", &format!("{b}{n}"));
            }
            sh(work, &["push", "-q", "-u", "origin", b]);
        }
        sh(work, &["checkout", "-q", "main"]);
        sh(work, &["branch", "-q", "-D", "r"]);
        track(git, "a", "main").unwrap();
        track(git, "b", "a").unwrap();
    });
    sh(&work, &["checkout", "-q", BRANCHES[on]]);
    let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
    for (b, into) in [(1, "main"), (2, "a"), (3, "r")] {
        if open[b] {
            fake.create_pr(&mine(BRANCHES[b], into)).unwrap();
        }
    }
    let forge = Arc::new(Cached::new(fake.clone()));
    let session = Arc::new(Session::over((*git).clone(), forge).unwrap());
    World { tmp, work, session, fake }
}

impl World {
    fn origin(&self) -> std::path::PathBuf {
        self.tmp.path().join("origin.git")
    }

    fn teammate(&self, nth: usize, does: Does) {
        let at = self.origin();
        let there = sh(&at, &["for-each-ref", "refs/heads", "--format=%(refname:lstrip=2) %(objectname)"]);
        let tip = |b: usize| {
            there.lines().find_map(|l| l.strip_prefix(BRANCHES[b])?.strip_prefix(' ')).map(str::to_string)
        };
        let put = |b: &str, sha: &str| drop(sh(&at, &["update-ref", &format!("refs/heads/{b}"), sha]));
        let on = |parent: &str| {
            let says = format!("theirs {nth}");
            sh(&at, &["commit-tree", &format!("{parent}^{{tree}}"), "-p", parent, "-m", &says])
        };
        match does {
            Does::PutsOn(b) => tip(b).iter().for_each(|was| put(BRANCHES[b], &on(was))),
            Does::TakesOff(b) if b > 0 && tip(b).is_some() => {
                // Nothing is under the first commit of all.
                let under = sh(&at, &["rev-list", "--max-count=2", &tip(b).unwrap()]);
                under.lines().nth(1).iter().for_each(|to| put(BRANCHES[b], to));
            }
            Does::Deletes(b) if b > 0 && tip(b).is_some() => {
                sh(&at, &["update-ref", "-d", &format!("refs/heads/{}", BRANCHES[b])]);
            }
            Does::PushesNew => put(&format!("new{nth}"), &on(&tip(0).unwrap())),
            Does::TakesOff(_) | Does::Deletes(_) => {}
        }
    }

    /// Every row by its branch, and the branch checked out.
    fn says(&self) -> (Rows, (usize, usize)) {
        let refs = self.session.refs().unwrap();
        let (rows, down) = self.session.branch_states_over(Some(&refs)).unwrap();
        assert!(down.is_none());
        let theirs = |r: &murdock_core::stack::BranchInfo| {
            r.origin_only.iter().map(|c| c.message.subject.clone()).collect()
        };
        let mut rows: Vec<_> = rows.iter().map(|r| (r.branch.clone(), r.state.clone(), theirs(r))).collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        let (st, _) = self.session.branch_status_over(&refs).unwrap();
        (rows, (st.trunk_behind, st.trunk_unpushed.len()))
    }
}

/// A commit taken off comes as often as one put on: one bug showed there alone.
fn does() -> impl Strategy<Value = Does> {
    prop_oneof![
        3 => (0..BRANCHES.len()).prop_map(Does::PutsOn),
        3 => (1..BRANCHES.len()).prop_map(Does::TakesOff),
        1 => (1..BRANCHES.len()).prop_map(Does::Deletes),
        1 => Just(Does::PushesNew),
    ]
}

/// What a teammate does before each of a few refreshes.
fn rounds() -> impl Strategy<Value = Vec<Vec<Does>>> {
    prop::collection::vec(prop::collection::vec(does(), 1..4), 1..5)
}

fn each_refresh_says_what_a_fetch_would(w: &World, rounds: &[Vec<Does>]) {
    w.says();
    let mut nth = 0..;
    for does in rounds {
        does.iter().zip(&mut nth).for_each(|(d, nth)| w.teammate(nth, *d));
        w.session.catch_up(Instant::now(), PATIENT);
        let once = w.says();
        sh(&w.work, &["fetch", "-q", "origin"]);
        assert_eq!(once, w.says());
    }
}

// Side by side, as a repository for each case is slow: what `c` sits on is told by its pull request, or by its commits.
proptest! {
    #![proptest_config(ProptestConfig { cases: oracle::config().cases / 128, ..oracle::config() })]

    #[test]
    fn one_refresh_says_what_a_fetch_would_of_a_pull_request(
        [a, b, two] in any::<[bool; 3]>(), on in 0..BRANCHES.len() - 1, rounds in rounds(),
    ) {
        let w = world([false, a, b, true, false], on);
        if two {
            w.fake.open_as("ann", "c", "main");
        }
        each_refresh_says_what_a_fetch_would(&w, &rounds);
    }

    #[test]
    fn one_refresh_says_what_a_fetch_would_of_commits_alone(
        [a, b] in any::<[bool; 2]>(), on in 0..BRANCHES.len() - 1, rounds in rounds(),
    ) {
        each_refresh_says_what_a_fetch_would(&world([false, a, b, false, false], on), &rounds);
    }
}

/// `says` before each answer of origin, and a line for each question.
fn listens(w: &World, says: &str) -> impl Fn() -> usize + use<> {
    let (asked, script) = (w.tmp.path().join("asked"), w.tmp.path().join("upload-pack"));
    let lines = format!("#!/bin/sh\necho >>'{}'\n{says}\nexec git-upload-pack \"$@\"\n", asked.display());
    std::fs::write(&script, lines).unwrap();
    sh(&w.work, &["config", "remote.origin.uploadpack", &format!("sh '{}'", script.display())]);
    move || std::fs::read_to_string(&asked).unwrap_or_default().lines().count()
}

fn trunk_here(at: &Path) -> String {
    sh(at, &["rev-parse", "refs/heads/main"])
}

#[test]
fn one_question_of_origin_does_for_the_rows_and_the_tidying() {
    let w = world([true; 5], 1);
    let asked = listens(&w, "");
    let refresh = || {
        let (since, before) = (Instant::now(), asked());
        w.session.catch_up(since, PATIENT);
        w.session.tidy(since).unwrap();
        asked() - before
    };
    assert_eq!(refresh(), 1, "nothing moved");
    w.teammate(0, Does::PutsOn(2));
    w.teammate(1, Does::PutsOn(0));
    assert_eq!(refresh(), 2, "both that moved come with one fetch");
    assert_eq!(trunk_here(&w.work), trunk_here(&w.origin()), "and trunk here goes on to it");
    let rows = w.says().0;
    let b = rows.iter().find(|(b, ..)| b == "b").unwrap();
    assert_eq!((&b.1, b.2.as_slice()), (&BranchState::Behind { by: 1 }, &["theirs 0".to_string()][..]));
    w.teammate(2, Does::PushesNew);
    assert_eq!(refresh(), 1, "a branch nobody here has is not fetched");
}

#[test]
fn an_origin_that_is_slow_or_away_holds_up_no_row() {
    let w = world([true; 5], 1);
    let _asked = listens(&w, "sleep 1");
    w.teammate(0, Does::PutsOn(1));
    let start = Instant::now();
    w.session.catch_up(start, Duration::ZERO);
    assert!(start.elapsed() < Duration::from_millis(700), "{:?}", start.elapsed());
    let theirs = sh(&w.origin(), &["rev-parse", "refs/heads/a"]);
    let git = w.session.git.as_ref().unwrap();
    while git.remote_tip("origin", "a").as_ref() != Some(&theirs) {
        assert!(start.elapsed() < Duration::from_secs(20), "its answer comes all the same");
        std::thread::sleep(Duration::from_millis(20));
    }
    sh(&w.work, &["remote", "set-url", "origin", "/nowhere/at/all"]);
    w.session.catch_up(Instant::now(), PATIENT);
    assert!(!w.says().0.is_empty());
}

/// With no pull request its commits alone say that `c` sits on `r`: one taken off there is one of its own.
#[test]
fn what_a_branch_with_no_pull_request_sits_on_is_heard_too() {
    let w = world([false; 5], 0);
    let c = |w: &World| w.says().0.into_iter().find(|(b, ..)| b == "c").unwrap().1;
    assert_eq!(c(&w), BranchState::Branch { commits: 2 });
    w.teammate(0, Does::TakesOff(4));
    w.session.catch_up(Instant::now(), PATIENT);
    assert_eq!(c(&w), BranchState::Branch { commits: 3 });
}

/// While somebody's commit waits for it on origin, no row says what `c` sits on.
#[test]
fn what_a_branch_that_is_behind_sits_on_is_still_heard() {
    let w = world([false; 5], 0);
    let c = |w: &World| w.says().0.into_iter().find(|(b, ..)| b == "c").unwrap().1;
    c(&w);
    w.teammate(0, Does::PutsOn(3));
    w.session.catch_up(Instant::now(), PATIENT);
    w.says();
    w.teammate(1, Does::TakesOff(3));
    w.teammate(2, Does::TakesOff(4));
    w.session.catch_up(Instant::now(), PATIENT);
    assert_eq!(c(&w), BranchState::Branch { commits: 3 });
}

/// What a pull request goes to is on origin alone, and a push there is on the row of the branch all the same.
#[test]
fn a_push_to_what_a_pull_request_goes_to_is_on_its_row() {
    let w = world([true; 5], 0);
    let c = |w: &World| w.says().0.into_iter().find(|(b, ..)| b == "c").unwrap().1;
    assert!(matches!(c(&w), BranchState::Open { .. }), "{:?}", c(&w));
    w.teammate(0, Does::PutsOn(4));
    w.session.catch_up(Instant::now(), PATIENT);
    assert_eq!(c(&w), BranchState::Outdated { onto: "r".into(), ahead: 0, draft: false, new: Some(1) });
}
