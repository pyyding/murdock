//! Law: what somebody took off or rewrote on the branch mine sits on is named on every door exactly where my pull
//! request shows it still: the row of mine ends with the step, the row of theirs has Pull, and a push of mine names each
//! such commit, asked of origin then. That step takes them out of mine and nothing else.
//!
//! Source: `docs/stacking-model.md` decision 7, "Taken off under mine", 2026-12-31.
//! Domain: theirs of one to three commits with a pull request of a teammate's or of mine, tracked or not, checked out
//! here; mine of one or two on it, with a commit more to push. Somebody takes nothing to all but one of theirs off,
//! amends the newest, puts one on, or restacks theirs onto a trunk that moved; fetched here before a push or not.
//! Held apart: theirs with commits of my own that were never sent; a branch between the two.
//! Reference: each commit is a file of its own, so the trees say which of theirs mine has and origin's does not.
//! Production path: `branch_states`, `plan::push_stack`, `offers::first`, then `stack::{pull_remote, restack_seen}`.
//! Prove it rejects: `the_reference_tells_what_is_shown_from_what_is_not`.

mod oracle;
mod support;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use murdock_core::config::SyncHow;
use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::{Forge, ProviderKind};
use murdock_core::git::journal::Recording;
use murdock_core::stack::{Action, offers, plan, pull_remote, track};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Does {
    TakesOff(usize),
    Amends,
    PutsOn,
    Restacks,
}

#[derive(Debug, Clone)]
struct Case {
    host: ProviderKind,
    under: usize,
    own: usize,
    /// Whether the one it sits on is a teammate's.
    a_mates: bool,
    tracked: bool,
    does: Does,
    fetched: bool,
}

fn case() -> impl Strategy<Value = Case> {
    let does = prop_oneof![
        5 => (0..=2usize).prop_map(Does::TakesOff),
        2 => Just(Does::Amends),
        1 => Just(Does::PutsOn),
        1 => Just(Does::Restacks),
    ];
    let host = prop::sample::select(ProviderKind::ALL.to_vec());
    (host, 1..=3usize, 1..=2usize, any::<[bool; 3]>(), does).prop_map(
        |(host, under, own, [a_mates, tracked, fetched], does)| Case {
            host,
            under,
            own,
            a_mates,
            tracked: tracked || !a_mates,
            does: match does {
                Does::TakesOff(n) => Does::TakesOff(n.min(under - 1)),
                does => does,
            },
            fetched,
        },
    )
}

struct World {
    _t: tempfile::TempDir,
    work: PathBuf,
    origin: PathBuf,
    git: Recording,
    forge: FakeForge,
}

const MATE: [&str; 4] = ["-c", "user.name=Mate", "-c", "user.email=mate@example.com"];

fn made(c: &Case) -> World {
    let (t, work, git) = repo();
    let forge = FakeForge::new(c.host);
    sh(&work, &["checkout", "-q", "-b", "theirs"]);
    for n in 0..c.under {
        stage(&work, &format!("under-{n}"), "under");
        let subject = format!("under-{n}");
        let who: &[&str] = if c.a_mates { &MATE } else { &[] };
        sh(&work, &[who, &["commit", "-q", "-m", &subject]].concat());
    }
    sh(&work, &["push", "-q", "origin", "main"]);
    if c.tracked {
        track(&git, "theirs", "main").unwrap();
    }
    match c.a_mates {
        true => {
            sh(&work, &["push", "-q", "origin", "theirs"]);
            let id = forge.open_as("Mate", "theirs", "main");
            forge.set_head(id, &sh(&work, &["rev-parse", "theirs"]));
        }
        false => {
            push_branch(&git, "theirs").unwrap();
            forge.create_pr(&opens("theirs", "main")).unwrap();
        }
    }
    sh(&work, &["checkout", "-q", "-b", "mine"]);
    (0..c.own).for_each(|n| adds(&work, &format!("own-{n}")));
    track(&git, "mine", "theirs").unwrap();
    push_branch(&git, "mine").unwrap();
    forge.create_pr(&opens("mine", "theirs")).unwrap();
    adds(&work, "own-more");

    let origin = work.with_file_name("origin.git");
    let mate = clone_at(&origin, "mate", "theirs");
    let does = |args: &[&str]| sh(&mate, &[&MATE[..], args].concat());
    match c.does {
        Does::TakesOff(n) => drop(does(&["reset", "-q", "--hard", &format!("HEAD~{n}")])),
        Does::Amends => {
            does(&["mv", &format!("under-{}", c.under - 1), "in-its-place"]);
            does(&["commit", "-q", "--amend", "-m", "in its place"]);
        }
        Does::PutsOn => {
            stage(&mate, "put-on", "put on");
            does(&["commit", "-q", "-m", "put on"]);
        }
        Does::Restacks => {
            does(&["checkout", "-q", "main"]);
            adds(&mate, "elsewhere");
            does(&["push", "-q", "origin", "main"]);
            does(&["rebase", "-q", "main", "theirs"]);
        }
    }
    does(&["push", "-q", "-f", "origin", "theirs"]);
    if c.fetched {
        sh(&work, &["fetch", "-q"]);
    }
    World { _t: t, work, origin, git, forge }
}

fn under(at: &Path, rev: &str) -> BTreeSet<String> {
    let all = sh(at, &["ls-tree", "--name-only", rev]);
    all.lines().filter(|f| f.starts_with("under-")).map(str::to_string).collect()
}

impl World {
    /// Those of theirs that mine has and origin's has no more.
    fn shown(&self) -> BTreeSet<String> {
        &under(&self.work, "mine") - &under(&self.origin, "theirs")
    }
}

fn holds(c: &Case) -> Result<(), TestCaseError> {
    let w = made(c);
    let (git, forge) = (&w.git, &w.forge);
    let shown = w.shown();
    let planned = plan::push_stack(git, forge, "mine").unwrap();
    let note: Vec<&String> =
        planned.notes.iter().filter(|n| n.contains("not on theirs any more on origin")).collect();
    prop_assert_eq!(note.len(), usize::from(!shown.is_empty()), "{:?}", planned);
    for n in 0..c.under {
        let commit = format!("under-{n}");
        let named = note.first().is_some_and(|note| note.contains(&format!("“{commit}”")));
        prop_assert_eq!(named, shown.contains(&commit), "{} in {:?}", commit, planned.notes);
    }
    prop_assert!(!planned.notes.iter().any(|n| n.contains("Push theirs first")), "{:?}", planned.notes);

    sh(&w.work, &["fetch", "-q"]);
    let rows = infos(git, forge);
    let of = |b: &str| rows.iter().find(|i| i.branch == b).unwrap();
    let (mine, theirs) = (of("mine"), of("theirs"));
    let step = mine.next_step(SyncHow::Rebase);
    let is_said = step.as_deref() == Some("Pull theirs, then restack mine");
    prop_assert_eq!(is_said, !shown.is_empty(), "{:?}", step);
    prop_assert_eq!(
        mine.says().ends_with(" · theirs changed on origin"),
        !shown.is_empty(),
        "{}",
        mine.says()
    );
    if shown.is_empty() {
        return Ok(());
    }
    prop_assert_eq!(theirs.action(), Some(Action::Pull), "{}", theirs.says());
    let all: Vec<_> = rows.iter().collect();
    let first = offers::first(&all, theirs, false, false);
    prop_assert!(
        matches!(first, Some(offers::First::Own(murdock_core::stack::Op::Pull { .. }))),
        "{first:?}"
    );

    pull_remote(git, "theirs").unwrap();
    restack(git, "mine").unwrap();
    prop_assert_eq!(w.shown(), BTreeSet::new());
    let own = sh(&w.work, &["log", "--format=%s", "origin/theirs..mine"]);
    let mut made: Vec<String> = (0..c.own).map(|n| format!("own-{n}")).collect();
    made.push("own-more".into());
    prop_assert_eq!(own.lines().rev().collect::<Vec<_>>(), made);
    let mine = row(git, forge, "mine").unwrap();
    prop_assert_eq!(mine.facts.lost_under, 0);
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 64, ..oracle::config() })]

    #[test]
    fn what_was_taken_off_under_mine_is_named_where_mine_shows_it(c in case()) {
        holds(&c)?;
    }
}

#[test]
fn the_reference_tells_what_is_shown_from_what_is_not() {
    let of = |does| {
        let host = ProviderKind::GitHub;
        made(&Case { host, under: 2, own: 1, a_mates: true, tracked: false, does, fetched: true })
            .shown()
            .len()
    };
    let all = [Does::TakesOff(0), Does::TakesOff(1), Does::Amends, Does::PutsOn, Does::Restacks];
    assert_eq!(all.map(of), [0, 1, 1, 0, 0]);
}
