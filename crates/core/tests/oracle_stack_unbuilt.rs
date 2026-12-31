//! Law: a pull request that was built before, however that ended, and whose newest commit was not, with nobody meaning that, does not merge
//! for three minutes after the push, by a plan or alone: it says "No build yet for the newest commit". After three
//! minutes, or where the builds cannot be read, it says which of the two it is and merges only for a person who read
//! that. One whose newest commit passed, was meant to have no build (it says so in words its host reads, or has the
//! files of a commit that passed) or that never had one merges as it did, with nothing said. The run a person said yes
//! to waits for no build it was shown is missing, and stops where one has begun since.
//!
//! Source: `docs/stack-merge.md`, "No build yet" (decided 2026-12-27: a merge stops where the newest
//! commit has no build yet, and goes on by a person's word where a host is slow to start one).
//! Domain: Bitbucket, GitHub and GitLab; a stack of 1–3, squashed or every commit; one of it gets a push, and those on
//! it are restacked and pushed with it; the push has other files, the same files under other words, or the words of
//! one of the hosts that skip CI; it is up to seven minutes old, or nothing says how old and it was first seen then;
//! its builds passed, never begin or cannot be read; those of the commit before passed, failed or still run. Held
//! apart: a build of the newest commit that fails or runs (`stack_merge.rs`), and
//! what a run pushes itself (`oracle_stack_carry.rs`).
//! Reference: `ends`, written from that decision.
//! Production path: `stack::merge::plan_as` and `run`, which the window, the phone and the command line merge a stack
//! by, and `stack::merge::one`, by which the first two merge one alone, all through `forge::unbuilt::look`.
//! Prove it rejects: `an_older_pass_taken_for_the_newest_is_seen`.

mod oracle;
mod support;

use murdock_core::config::Commits;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::rules::Merge;
use murdock_core::forge::unbuilt::{self, Newest, Told, Unbuilt};
use murdock_core::forge::{BuildState, Forge, MergeRequest, MergeStrategy, ProviderKind, RanOn};
use murdock_core::git::journal::Recording;
use murdock_core::stack::merge::{Plan, one, plan_as, run_as};
use murdock_core::stack::track;
use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use support::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Push {
    OtherFiles,
    /// The same files, under other words.
    OtherWords,
    Skips(&'static str),
}

/// What the host has of the builds of what was pushed.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Builds {
    Passed,
    NeverBegin,
    Unread,
    /// GitHub alone lists the head's alone, and is asked for the ones before.
    BeforeUnread,
}

#[derive(Debug, Clone)]
struct Case {
    host: ProviderKind,
    every: bool,
    /// How many there are, and which of them gets the push.
    n: usize,
    at: usize,
    built_before: bool,
    /// How the build of the commit before stands, where it had one.
    before: BuildState,
    push: Push,
    builds: Builds,
    minutes: u64,
    /// Whether git here knows when origin got it.
    dated: bool,
}

/// How a pull request ends: written from the decision, not from the code.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Ends {
    Merges,
    Stops,
    /// Only for a person who read why.
    Asks(Unbuilt),
}

fn ends(c: &Case, j: usize) -> Ends {
    let head_alone = c.host == ProviderKind::GitHub;
    let says_skip = |words: &str| match c.host {
        ProviderKind::Bitbucket => ["[skip ci]", "[ci skip]"].contains(&words),
        ProviderKind::GitLab => ["[skip ci]", "[ci skip]", "[Skip CI]"].contains(&words),
        _ => ["[skip ci]", "[ci skip]", "[no ci]"].contains(&words),
    };
    let meant = match c.push {
        Push::OtherFiles => false,
        // Those on it are restacked onto it, to the files they had. Which commit had them only git's record says.
        Push::OtherWords => c.built_before && c.dated && c.before == BuildState::Passed,
        Push::Skips(words) => j == c.at && says_skip(words),
    };
    match c.builds {
        Builds::Unread => Ends::Asks(Unbuilt::Unread),
        // Nothing of those under it moved: the host lists their pass, where they had one.
        _ if j < c.at && (c.built_before || c.builds != Builds::BeforeUnread) => Ends::Merges,
        Builds::Passed => Ends::Merges,
        Builds::BeforeUnread if head_alone => Ends::Asks(Unbuilt::Unread),
        _ if !c.built_before || meant => Ends::Merges,
        _ if c.minutes < 3 => Ends::Stops,
        _ => Ends::Asks(Unbuilt::Quiet),
    }
}

fn case() -> impl Strategy<Value = Case> {
    let words = prop::sample::select(vec!["[skip ci]", "[ci skip]", "[Skip CI]", "[no ci]", "skip ci"]);
    (
        prop::sample::select(ProviderKind::ALL.to_vec()),
        any::<bool>(),
        (1usize..=3).prop_flat_map(|n| (Just(n), 0..n)),
        (
            prop::bool::weighted(0.8),
            prop::sample::select(vec![BuildState::Passed, BuildState::Failed, BuildState::Running]),
        ),
        prop_oneof![3 => Just(Push::OtherFiles), 2 => Just(Push::OtherWords), 3 => words.prop_map(Push::Skips)],
        prop_oneof![
            1 => Just(Builds::Passed), 5 => Just(Builds::NeverBegin),
            1 => Just(Builds::Unread), 1 => Just(Builds::BeforeUnread),
        ],
        0u64..=7,
        prop::bool::weighted(0.7),
    )
        .prop_map(|(host, every, (n, at), (built_before, before), push, builds, minutes, dated)| Case {
            host,
            every,
            n,
            at,
            built_before,
            before,
            push,
            builds,
            minutes,
            dated,
        })
}

struct World {
    _t: tempfile::TempDir,
    work: std::path::PathBuf,
    git: Recording,
    forge: FakeForge,
    names: Vec<String>,
}

/// The stack of `c`, pushed, and then the push.
fn world(c: &Case) -> World {
    world_of(c, 0)
}

/// The same, on a CI that passes `takes` calls to the host after it begins.
fn world_of(c: &Case, takes: u32) -> World {
    own_home_that_waits_for_no_build();
    let (t, work, git) = repo();
    let names: Vec<String> = (0..c.n).map(|j| format!("b{j}")).collect();
    for (j, b) in names.iter().enumerate() {
        sh(&work, &["checkout", "-q", "-b", b]);
        commit(&work, &format!("{b}.txt"), "one\n", &format!("{b}: first"));
        track(&git, b, if j == 0 { "main" } else { &names[j - 1] }).unwrap();
    }
    let forge = FakeForge::new(c.host);
    forge.set_strategies(&[MergeStrategy::Squash, MergeStrategy::FastForward]);
    forge.moves_refs(&t.path().join("origin.git"));
    forge.ci_per_commit(takes);
    if !c.built_before {
        forge.builds_start_late(u32::MAX / 2);
    }
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    settle(&forge, &names, takes);
    for b in names[c.at..].iter().filter(|_| c.before != BuildState::Passed) {
        forge.build_ran_again(&sh(&work, &["rev-parse", b]), c.before);
    }
    forge.builds_start_late(if c.builds == Builds::Passed { 0 } else { u32::MAX / 2 });
    let b = &names[c.at];
    sh(&work, &["checkout", "-q", b]);
    match c.push {
        Push::OtherFiles => commit(&work, "more.txt", "more\n", "more"),
        Push::OtherWords => drop(sh(&work, &["commit", "-q", "--amend", "-m", "said better"])),
        Push::Skips(words) => commit(&work, "docs.txt", "words\n", &format!("docs\n\n{words}")),
    }
    restack(&git, b).unwrap();
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    if c.builds == Builds::Passed {
        settle(&forge, &names, takes);
    }
    let w = World { _t: t, work, git, forge, names };
    for b in &w.names[c.at..] {
        match c.dated {
            true => pushed_ago(&w.work, b, c.minutes),
            false => std::fs::remove_file(w.work.join(".git/logs/refs/remotes/origin").join(b)).unwrap(),
        }
    }
    if !c.dated {
        // The first look, that many minutes ago.
        for b in &w.names[c.at..] {
            let pr = w.forge.pr(b);
            let tip = sh(&w.work, &["rev-parse", b]);
            unbuilt::look(Some(&w.git), &w.forge, &pr, &tip);
        }
        let seen = murdock_core::brand::repo_dir(&w.work.join(".git")).join("unbuilt-seen.json");
        if let Ok(noted) = std::fs::read(&seen) {
            let mut all: Vec<(String, u64)> = serde_json::from_slice(&noted).unwrap();
            all.iter_mut().for_each(|(_, at)| *at -= c.minutes * 60);
            std::fs::write(&seen, serde_json::to_vec(&all).unwrap()).unwrap();
        }
    }
    let call = match c.builds {
        Builds::Unread => "builds",
        Builds::BeforeUnread => "built_before",
        _ => return w,
    };
    (1..=60).for_each(|nth| w.forge.fail_next(call, nth, "503 the host is down"));
    w
}

/// CI has looked at every head, and passed on those it begins at all.
fn settle(forge: &FakeForge, names: &[String], takes: u32) {
    for _ in 0..takes + 2 {
        names.iter().for_each(|b| drop(forge.builds(forge.pr(b).id).unwrap()));
    }
}

fn planned(w: &World, c: &Case) -> Plan {
    let ways = if c.every { Commits::Every } else { Commits::One };
    let top = w.names.last().unwrap();
    plan_as(&w.git, &w.forge, &infos(&w.git, &w.forge), top, ways).unwrap()
}

const SOON: &str = "No build yet for the newest commit";

fn said(ends: Ends) -> Newest {
    match ends {
        Ends::Asks(why) => Newest::Without(why),
        _ => Newest::Own,
    }
}

fn law(c: &Case) -> Result<(), TestCaseError> {
    judged(c, c)
}

/// What comes of the world of `there`, held to what `c` asks for.
fn judged(there: &Case, c: &Case) -> Result<(), TestCaseError> {
    let want: Vec<Ends> = (0..c.n).map(|j| ends(c, j)).collect();
    let lands = want.iter().position(|e| *e == Ends::Stops).unwrap_or(c.n);

    // The plan of the stack: the first that stops, and what a person reads of each under it.
    let w = world(there);
    let p = planned(&w, c);
    prop_assert_eq!(p.steps.len(), lands, "{:?}: {:?}", &want, p.stop);
    let stop = p.stop.as_ref().map(|s| (s.branch.clone(), s.reason()));
    prop_assert_eq!(stop, w.names.get(lands).map(|b| (b.clone(), SOON.to_string())));
    for (step, want) in p.steps.iter().zip(&want) {
        prop_assert_eq!(step.newest.without(), said(*want).without(), "{}", step.branch);
    }
    let asks = want[..lands].iter().any(|e| matches!(e, Ends::Asks(_)));
    prop_assert_eq!(p.unbuilt_said().is_some(), asks);

    // The page of each says what the card would, and lists no build of a commit before.
    for b in &w.names {
        let (pr, tip) = (w.forge.pr(b), sh(&w.work, &["rev-parse", b]));
        let (_, card) = unbuilt::look(Some(&w.git), &w.forge, &pr, &tip);
        let before = || w.forge.built_before(pr.id, &tip);
        let (own, page) = unbuilt::on_page(Some(&w.git), &w.forge, &pr, &tip, w.forge.builds(pr.id), before)
            .unwrap_or((Vec::new(), Some(Unbuilt::Unread)));
        prop_assert_eq!(page, card.without(), "{}", b);
        prop_assert!(own.iter().all(|x| x.ran_on == Some(RanOn::Commit(tip.clone()))), "{}: {:?}", b, own);
    }

    // One yes merges all it names, waiting for nothing.
    let begun = std::time::Instant::now();
    let report = run_as(&w.git, &w.forge, &p, false).unwrap();
    let merged = if lands == 0 {
        0
    } else if p.one_request {
        1
    } else {
        lands
    };
    prop_assert_eq!(w.forge.merges().len(), merged, "{:?}", report.lines());
    prop_assert!(begun.elapsed().as_secs() < 60);

    // The one that was pushed, alone: untold it merges only where nothing is to be said.
    let w = world(there);
    let pr = w.forge.pr(&w.names[c.at]);
    let into = pr.destination_branch.clone();
    let tip = sh(&w.work, &["rev-parse", &w.names[c.at]]);
    let (_, newest) = unbuilt::look(Some(&w.git), &w.forge, &pr, &tip);
    prop_assert_eq!(newest.without().is_some(), want[c.at] != Ends::Merges);
    let ask = |told| {
        let request = MergeRequest { head: Some(tip.clone()), told, ..MergeRequest::default() };
        one(Some(&w.git), &w.forge, (pr.id, &into), &request, None, false)
    };
    let untold = ask(Told::Nothing);
    if want[c.at] == Ends::Merges {
        prop_assert!(matches!(untold, Merge::Landed(_)), "{:?}", untold);
        return Ok(());
    }
    let Merge::Refused { why, .. } = untold else { panic!("{untold:?}") };
    prop_assert!(why.to_string().starts_with(newest.without().unwrap().says()), "{}", why);
    prop_assert!(w.forge.merges().is_empty());
    let read = ask(Told::of(newest));
    prop_assert_eq!(matches!(read, Merge::Landed(_)), want[c.at] != Ends::Stops, "{:?}", read);
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 24, ..oracle::config() })]

    #[test]
    fn nothing_merges_on_an_older_commits_pass_unread_on_bitbucket(c in case()) {
        law(&Case { host: ProviderKind::Bitbucket, ..c })?;
    }

    #[test]
    fn nothing_merges_on_an_older_commits_pass_unread_on_github(c in case()) {
        law(&Case { host: ProviderKind::GitHub, ..c })?;
    }

    #[test]
    fn nothing_merges_on_an_older_commits_pass_unread_on_gitlab(c in case()) {
        law(&Case { host: ProviderKind::GitLab, ..c })?;
    }
}

fn pushed(host: ProviderKind, minutes: u64) -> Case {
    Case {
        host,
        every: false,
        n: 2,
        at: 1,
        built_before: true,
        before: BuildState::Passed,
        push: Push::OtherFiles,
        builds: Builds::NeverBegin,
        minutes,
        dated: true,
    }
}

/// A build that begins between the plan and the press is one nobody was shown.
#[test]
fn a_build_that_began_since_the_yes_stops_the_merge() {
    for host in ProviderKind::ALL {
        let c = pushed(host, 5);
        let w = world_of(&c, 60);
        let p = planned(&w, &c);
        assert_eq!(p.unbuilt_said().unwrap(), format!("#2: {SOON}, 3 minutes after the push"));
        w.forge.builds_start_late(0);
        let report = run_as(&w.git, &w.forge, &p, false).unwrap();
        let why = report.plan_again().unwrap_or_default();
        assert!(why.contains("#2's newest commit began meanwhile: 1 build running"), "{host:?}: {report:?}");
        assert!(w.forge.merges().is_empty());
    }
}

/// The same yes, and then nobody can read whether one began: that is another thing than what was read.
#[test]
fn builds_that_cannot_be_read_since_the_yes_stop_the_merge() {
    let c = pushed(ProviderKind::Bitbucket, 5);
    let w = world(&c);
    let p = planned(&w, &c);
    assert!(p.unbuilt_said().is_some());
    (1..=2).for_each(|n| w.forge.fail_next("builds", n, "503 Service Unavailable"));
    let report = run_as(&w.git, &w.forge, &p, false).unwrap();
    assert!(report.plan_again().unwrap_or_default().contains("could not be read"), "{report:?}");
    assert!(w.forge.merges().is_empty());
}

/// Taking an older commit's pass for the newest's looks as if the newest had passed. The law refuses that.
#[test]
fn an_older_pass_taken_for_the_newest_is_seen() {
    for host in ProviderKind::ALL {
        for minutes in [0, 5] {
            let c = pushed(host, minutes);
            law(&c).unwrap();
            assert!(judged(&Case { builds: Builds::Passed, ..c.clone() }, &c).is_err(), "{host:?} {minutes}");
        }
    }
}

/// What an earlier commit's build came to stops nothing and is not said, of one that waits in a stack either.
#[test]
fn an_older_failure_counts_as_little_as_a_pass() {
    for host in ProviderKind::ALL {
        for before in [BuildState::Failed, BuildState::Running] {
            let c = Case { at: 0, before, ..pushed(host, 0) };
            law(&c).unwrap();
            law(&Case { minutes: 5, ..c.clone() }).unwrap();
            let p = planned(&world(&c), &c);
            assert_eq!(p.waiting[0].why.as_ref().map(|w| w.describe()).as_deref(), Some(SOON), "{host:?}");
        }
    }
}
