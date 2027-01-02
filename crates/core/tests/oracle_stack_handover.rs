//! Law: I hand a branch over and a teammate takes off, rewrites, squashes, reorders or adds on it, and force-pushes.
//! After a Pull no commit is back that was on origin and is gone there. Where every commit here was on origin, the branch
//! is exactly what origin has, the row asks for no push and a push has nothing to send. A commit that was never there is
//! still here, or the plan named it before it left. What the plan opens with goes through. Origin does not move by a pull. What sits on the branch goes onto their version with its own commits,
//! and brings no old one along. A press that is refused changes nothing.
//! Where the record of what was on origin is lost, the plan is as right as with it, or it picks nothing and a plain pull
//! moves nothing. A push of mine that a person kept then asks. What a push asks about, Pull offers to take off.
//!
//! Source: `docs/stacking-model.md` decision 7, "What was on origin once is not mine to bring back", 2026-12-30.
//! Domain: a branch of one to three commits, sent by the app, by plain git, by both, restacked first, from another
//! clone of mine, or found there by a fresh clone. One to three things a teammate does, sent at once or each by itself,
//! heard of in between or not. Here since then nothing, up to two commits, one that clashes with theirs, or the newest
//! changed or said in other words, or all of it on a newer trunk. Git's record of origin's branch is whole, expired, gone with a branch that was deleted
//! and made again, or was never kept. My newest is sometimes dropped, pushed over by plain git, and brought back. A branch on it or none, cut before those or after, in a stack or not. What the plan opens with is taken, or one of its two ways.
//! Held apart: a lost record where origin has nothing that is not here, as there is nothing to pull then, or where
//! an older note says that what I then pushed over by plain git was there; merges and what Pull does where nobody took anything off (`oracle_stack_pull`, `stack_pull`), and what a
//! push from here took off by itself, which is mine to put back (`stack_pull`).
//! Reference: the subjects of the commits, each of its own, as plain git reads them, and what the test itself sent.
//! Production path: `stack::{pull_as, push_branch, restack}`, `plan::pull_as` and `branch_states`.
//! Prove it rejects: before the rule all of it went red but the law of the origin.

mod oracle;
mod support;

use std::collections::BTreeSet;
use std::path::Path;

use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::local::LocalForge;
use murdock_core::git::journal::Recording;
use murdock_core::stack::plan::pull_as as plan;
use murdock_core::stack::{BranchState, Restacked, Take, Unpicked, pull_as, pull_remote, tidy, track};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Sent {
    App,
    Git,
    AppThenGit,
    RestackedThenApp,
    OtherClone,
    FreshClone,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mate {
    TakesOff,
    TakesOffAll,
    Rewords,
    Squashes,
    Reorders,
    Adds,
    Rebases,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mine {
    Commit,
    Clash,
    Reword,
    /// The same change under other words.
    Words,
    /// All of it goes onto a newer trunk.
    Rebase,
}

/// How git's own record of where origin had it goes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Lost {
    No,
    Expired,
    DeletedAndMadeAgain,
    NeverKept,
}

#[derive(Debug, Clone)]
struct Case {
    commits: usize,
    sent: Sent,
    mate: Vec<Mate>,
    /// Each thing they do goes up by itself.
    each: bool,
    heard: bool,
    mine: Vec<Mine>,
    tracked: bool,
    child: bool,
    /// It was cut after what was never sent.
    late: bool,
    picked: Option<Take>,
    lost: Lost,
    /// I drop my newest, push over it by plain git, and bring it back here.
    again: bool,
}

fn case(lost: impl Strategy<Value = Lost>) -> impl Strategy<Value = Case> {
    use Mate::*;
    let sent = prop::sample::select(vec![
        Sent::App,
        Sent::Git,
        Sent::AppThenGit,
        Sent::RestackedThenApp,
        Sent::OtherClone,
        Sent::FreshClone,
    ]);
    let mate = prop::sample::select(vec![TakesOff, TakesOffAll, Rewords, Squashes, Reorders, Adds, Rebases]);
    let mine = prop_oneof![2 => Just(Mine::Commit), 1 => Just(Mine::Clash), 1 => Just(Mine::Reword), 2 => Just(Mine::Words), 1 => Just(Mine::Rebase)];
    let mine = prop_oneof![1 => Just(vec![]), 1 => prop::collection::vec(mine, 1..=2)];
    let flags = (any::<bool>(), any::<bool>(), prop::bool::weighted(0.8), any::<bool>(), any::<bool>());
    let picked = prop::sample::select(vec![None, Some(Take::Theirs), Some(Take::Both)]);
    (
        1..=3usize,
        sent,
        prop::collection::vec(mate, 1..=3),
        mine,
        flags,
        (picked, lost, prop::bool::weighted(0.25)),
    )
        .prop_map(
            |(commits, sent, mate, mine, (each, heard, tracked, child, late), (picked, lost, again))| {
                let child = child && tracked;
                Case { commits, sent, mate, each, heard, mine, tracked, child, late, picked, lost, again }
            },
        )
}

fn subjects(dir: &Path, range: &str) -> BTreeSet<String> {
    sh(dir, &["log", "--format=%s", range]).lines().map(str::to_string).collect()
}

const MATE: [&str; 4] = ["-c", "user.name=Carla", "-c", "user.email=carla@example.com"];

fn mate_does(mate: &Path, does: Mate, n: usize) {
    let by = |args: &[&str]| sh(mate, &[&MATE, args].concat());
    let adds = |file: &str, says: &str| {
        stage(mate, file, &format!("{says}\n"));
        by(&["commit", "-q", "-m", says]);
    };
    let own: usize = sh(mate, &["rev-list", "--count", "origin/main..HEAD"]).parse().unwrap();
    match does {
        Mate::TakesOff if own > 1 => drop(sh(mate, &["reset", "-q", "--hard", "HEAD~1"])),
        Mate::TakesOffAll => {
            sh(mate, &["reset", "-q", "--hard", "origin/main"]);
            adds("same.txt", &format!("carla: her way {n}"));
        }
        Mate::Rewords if own > 0 => {
            stage(mate, &format!("more-{n}"), "more\n");
            by(&["commit", "-q", "--amend", "-m", &format!("carla: reworded {n}")]);
        }
        Mate::Squashes if own > 1 => {
            sh(mate, &["reset", "-q", "--soft", "HEAD~2"]);
            by(&["commit", "-q", "-m", &format!("carla: squashed {n}")]);
        }
        Mate::Reorders if own > 1 => {
            let [last, before] = ["HEAD", "HEAD~1"].map(|r| sh(mate, &["rev-parse", r]));
            // Two that touch the same file stay as they are.
            sh(mate, &["checkout", "-q", "-b", "turned", "HEAD~2"]);
            let turned = git_ok(mate, &["cherry-pick", &last]) && git_ok(mate, &["cherry-pick", &before]);
            if !turned {
                git_ok(mate, &["cherry-pick", "--abort"]);
            }
            let to = if turned { sh(mate, &["rev-parse", "HEAD"]) } else { last };
            sh(mate, &["checkout", "-q", "feat"]);
            sh(mate, &["branch", "-q", "-D", "turned"]);
            sh(mate, &["reset", "-q", "--hard", &to]);
        }
        Mate::Rebases => {
            sh(mate, &["checkout", "-q", "main"]);
            adds(&format!("trunk-{n}"), &format!("main: moved {n}"));
            sh(mate, &["push", "-q", "origin", "main"]);
            sh(mate, &["checkout", "-q", "feat"]);
            by(&["rebase", "-q", "main"]);
        }
        _ => adds(&format!("carla-{n}"), &format!("carla: adds {n}")),
    }
}

/// `work` with feat sent as `sent` says.
fn sends(work: &Path, git: &Recording, origin: &Path, case: &Case) {
    sh(work, &["checkout", "-q", "-b", "feat"]);
    for n in 0..case.commits {
        commit(work, &format!("mine-{n}"), &format!("mine {n}\n"), &format!("me: {n}"));
    }
    if case.tracked {
        track(git, "feat", "main").unwrap();
    }
    match case.sent {
        Sent::App => drop(push_branch(git, "feat").unwrap()),
        Sent::Git | Sent::FreshClone => drop(sh(work, &["push", "-q", "-u", "origin", "feat"])),
        Sent::AppThenGit => {
            push_branch(git, "feat").unwrap();
            commit(work, "agent", "agent\n", "me: by an agent");
            sh(work, &["push", "-q", "origin", "feat"]);
        }
        Sent::RestackedThenApp => {
            push_branch(git, "feat").unwrap();
            sh(work, &["checkout", "-q", "main"]);
            commit(work, "trunk", "trunk\n", "main: moved");
            sh(work, &["push", "-q", "origin", "main"]);
            sh(work, &["checkout", "-q", "feat"]);
            match case.tracked {
                true => drop(restack(git, "feat").unwrap()),
                false => drop(sh(work, &["rebase", "-q", "main"])),
            }
            // With no record at all a push does not know my own old ones from a teammate's.
            match !case.tracked && case.lost == Lost::NeverKept {
                true => drop(sh(work, &["push", "-q", "-f", "origin", "feat"])),
                false => drop(push_branch(git, "feat").unwrap()),
            }
        }
        Sent::OtherClone => {
            sh(work, &["push", "-q", "-u", "origin", "feat"]);
            let other = clone_at(origin, "other", "feat");
            commit(&other, "other", "other\n", "me: from my other computer");
            sh(&other, &["push", "-q", "origin", "feat"]);
            sh(work, &["pull", "-q", "--ff-only", "origin", "feat"]);
        }
    }
}

fn holds(case: &Case) -> Result<(), TestCaseError> {
    let (t, mut work, mut git) = repo();
    let origin = t.path().join("origin.git");
    if case.lost == Lost::NeverKept {
        sh(&work, &["config", "core.logAllRefUpdates", "false"]);
    }
    sends(&work, &git, &origin, case);
    if case.sent == Sent::FreshClone {
        work = clone_at(&origin, "fresh", "feat");
        git = unkept(&work);
        sh(&work, &["branch", "-q", "main", "origin/main"]);
        if case.tracked {
            track(&git, "feat", "main").unwrap();
        }
    }
    // With no record, the app's note of its own push or the branch's of where it was made says that it was there.
    let by_note = match case.sent {
        Sent::App | Sent::RestackedThenApp => case.tracked && case.lost != Lost::No,
        Sent::FreshClone => case.lost == Lost::DeletedAndMadeAgain,
        _ => false,
    };
    let dropped = (case.again && !by_note).then(|| {
        let at = ["%H", "%s"].map(|f| sh(&work, &["log", "-1", &format!("--format={f}")]));
        refreshes(&git);
        sh(&work, &["reset", "-q", "--hard", "HEAD~1"]);
        commit(&work, "instead", "instead\n", "me: instead");
        sh(&work, &["push", "-q", "-f", "origin", "feat"]);
        refreshes(&git);
        at
    });
    let once = subjects(&work, "origin/main..feat");
    if case.child && !case.late {
        stacks(&work, &git);
    }

    let mate = clone_at(&origin, "mate", "feat");
    let mut ever = once.clone();
    for (n, does) in case.mate.iter().enumerate() {
        mate_does(&mate, *does, n);
        let last = n + 1 == case.mate.len();
        if last && case.lost == Lost::DeletedAndMadeAgain {
            sh(&mate, &["push", "-q", "origin", ":feat"]);
            sh(&work, &["fetch", "-q", "--prune"]);
        }
        if case.each || last {
            sh(&mate, &["push", "-q", "-f", "origin", "feat"]);
            if case.heard {
                sh(&work, &["fetch", "-q"]);
                ever.extend(subjects(&work, "origin/main..origin/feat"));
            }
        }
    }
    let (mut unsent, mut words, mut changed) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    if let Some([at, says]) = dropped {
        sh(&work, &["cherry-pick", &at]);
        unsent.insert(says);
    }
    for (n, does) in case.mine.iter().enumerate() {
        let says = format!("me: unsent {n}");
        match does {
            Mine::Rebase => {
                sh(&work, &["fetch", "-q", "origin", "main"]);
                sh(&work, &["checkout", "-q", "-b", &format!("trunk-{n}"), "origin/main"]);
                commit(&work, &format!("base-{n}"), "base\n", &format!("main: mine {n}"));
                sh(&work, &["push", "-q", "origin", "HEAD:main"]);
                sh(&work, &["rebase", "-q", "origin/main", "feat"]);
                continue;
            }
            Mine::Commit => commit(&work, &format!("unsent-{n}"), "unsent\n", &says),
            Mine::Clash => commit(&work, "same.txt", &format!("mine {n}\n"), &says),
            Mine::Reword | Mine::Words => {
                unsent.remove(&sh(&work, &["log", "-1", "--format=%s"]));
                if *does == Mine::Reword {
                    stage(&work, &format!("reworded-{n}"), "reworded\n");
                }
                sh(&work, &["commit", "-q", "--amend", "-m", &says]);
            }
        }
        if matches!(does, Mine::Reword | Mine::Words) {
            changed.insert(says.clone());
        }
        if *does == Mine::Words {
            words.insert(says.clone());
        }
        unsent.insert(says);
    }

    if case.child && case.late {
        stacks(&work, &git);
    }

    sh(&work, &["fetch", "-q"]);
    if case.lost == Lost::Expired {
        sh(&work, &["reflog", "expire", "--expire=now", "--expire-unreachable=now", "--all"]);
    }
    let there = subjects(&work, "origin/main..origin/feat");
    let gone: BTreeSet<String> = ever.difference(&there).cloned().collect();
    let (was, was_there) = (heads(&work), heads(&origin));
    let old = sh(&work, &["log", "--graph", "--format=%h %s%d", "feat", "origin/feat"]);
    let opens = plan(&git, &LocalForge::default(), "feat", None).unwrap();
    let unknown = opens.keeps.is_some_and(|k| k.take.is_none());
    if unknown {
        prop_assert!(case.lost != Lost::No, "the record is all there: {:?}\n{old}", opens.blocked);
        prop_assert!(opens.blocked.is_some() && opens.steps.is_empty(), "it chose: {opens:?}");
        let why = pull_remote(&git, "feat").unwrap_err();
        prop_assert!(why.is::<Unpicked>(), "{why:#}\n{old}");
        prop_assert_eq!(heads(&work), was.clone(), "it moved something and nobody picked");
    }
    let shown = plan(&git, &LocalForge::default(), "feat", case.picked).unwrap();
    if unknown && case.picked.is_none() {
        return Ok(());
    }
    let take = case.picked.or(shown.keeps.and_then(|k| k.take)).unwrap_or(Take::Both);
    let pin = shown.pin.clone().unwrap_or_else(|| pin_of(&git, "feat"));
    let pulled = pull_as(&git, "feat", Some(take), &pin);
    let said = pulled.as_ref().map_or_else(|e| format!("{e:#}"), Clone::clone);
    let told = format!(
        "{:?} {:?}\n{said}\n{old}\nthen\n{}",
        shown.steps,
        shown.notes,
        sh(&work, &["log", "--graph", "--format=%h %s%d", "feat"])
    );
    prop_assert_eq!(heads(&origin), was_there.clone(), "a pull moved origin: {}", &told);
    let has = subjects(&work, "origin/main..feat");
    let nothing = said.starts_with("Nothing to pull");
    prop_assert_eq!(pulled.is_err() || nothing, shown.blocked.is_some(), "{:?}: {}", shown.blocked, &told);
    if pulled.is_err() {
        prop_assert_eq!(case.picked, Some(Take::Both), "what it opens with stopped: {}", &told);
        prop_assert_eq!(heads(&work), was, "it was refused and moved something: {}", &told);
        prop_assert!(unknown || !unsent.is_empty(), "nothing of mine was in the way: {told}");
        return Ok(());
    }
    let back: Vec<_> = has.intersection(&gone).collect();
    if case.lost != Lost::No && nothing && !back.is_empty() {
        // Origin has nothing new: an ordinary push of what is on top, or the way to take it off is named.
        let on_top = git_ok(&work, &["merge-base", "--is-ancestor", "origin/feat", "feat"]);
        // So it is with all of it on a newer trunk, where the app's own note is older than what plain git pushed after it.
        let rebased = case.tracked && case.sent == Sent::AppThenGit && case.mine.contains(&Mine::Rebase);
        let rebased = rebased && there.is_subset(&has);
        prop_assert!(on_top || rebased || said.contains("--theirs"), "{told}");
        prop_assert_eq!(heads(&work), was, "it said nothing and moved something: {}", &told);
        if rebased && !on_top {
            let why = push_branch(&git, "feat").map_or_else(|e| format!("{e:#}"), |_| String::new());
            prop_assert!(!why.contains("off origin/"), "nothing to pull, and a push says {why}: {told}");
        }
        return Ok(());
    }
    let asked = unknown && take == Take::Both;
    prop_assert!(asked || back.is_empty(), "{back:?} is back: {told}");
    if asked && !unsent.union(&gone).all(|c| !has.contains(c)) {
        let why = push_branch(&git, "feat").map_err(|e| format!("{e:#}"));
        prop_assert!(
            why.as_ref().is_err_and(|e| e.contains("may have taken")),
            "a push asked nothing: {why:?}\n{told}"
        );
        prop_assert_eq!(heads(&origin), was_there, "a push that asked moved origin: {}", &told);
        return Ok(());
    }
    if opens.blocked.is_some() && !unknown {
        let why = push_branch(&git, "feat").map_or_else(|e| format!("{e:#}"), |_| String::new());
        prop_assert!(!why.contains("off origin/"), "nothing to pull, and a push says {why}: {told}");
        return Ok(());
    }
    let names = shown.notes.join("\n");
    let left: Vec<_> = unsent.difference(&has).collect();
    // One that has what they took off in it goes with that, and is named.
    prop_assert!(
        take == Take::Theirs || left.iter().all(|c| changed.contains(*c)),
        "{left:?} is lost: {told}"
    );
    prop_assert!(left.iter().all(|c| names.contains(*c)), "{left:?} left and was not named: {told}");
    let missing: Vec<_> = there.difference(&has).filter(|s| s.starts_with("carla: ")).collect();
    prop_assert!(missing.is_empty(), "{missing:?} did not come: {told}");
    if unsent.is_empty() || (take == Take::Theirs && left.len() == unsent.len()) {
        level(&work, &git, &told)?;
        prop_assert_eq!(heads(&origin), was_there, "a push after it moved origin: {}", &told);
    } else {
        prop_assert!(!said.contains("rebase"), "{told}");
    }
    if case.child {
        // What left the branch is still on the one that was cut from it.
        let own = if case.late { unsent } else { BTreeSet::new() };
        let clashes = case.late && take == Take::Theirs && case.mine.contains(&Mine::Clash);
        let under = has.union(&own).cloned().collect();
        // Nobody can say that they are old, so they go on in what sits on it as what was never sent does.
        let none = BTreeSet::new();
        let unsure = names.contains("may have been on origin");
        let (may_ride, gone) = if unsure { (&gone, &none) } else { (&none, &gone) };
        rides(&work, &git, (gone, &under, &words, may_ride), clashes, &told)?;
    }
    Ok(())
}

fn refreshes(git: &Recording) {
    tidy(git, &FakeForge::new(ProviderKind::GitHub)).unwrap();
}

/// `top` on feat, sent by plain git.
fn stacks(work: &Path, git: &Recording) {
    sh(work, &["checkout", "-q", "-b", "top"]);
    commit(work, "top", "top\n", "me: on top");
    track(git, "top", "feat").unwrap();
    sh(work, &["push", "-q", "-u", "origin", "top"]);
    sh(work, &["checkout", "-q", "feat"]);
}

/// feat is where origin has it, nothing asks for a push of it, and one sends nothing.
fn level(work: &Path, git: &Recording, told: &str) -> Result<(), TestCaseError> {
    let at = |r: &str| sh(work, &["rev-parse", r]);
    prop_assert_eq!(at("feat"), at("origin/feat"), "not as on origin: {}", told);
    prop_assert!(!told.contains("Push when ready"), "there is nothing to push: {told}");
    let row = row(git, &FakeForge::new(ProviderKind::GitHub), "feat");
    let asks = row.as_ref().is_some_and(|r| {
        matches!(r.state, BranchState::Unpushed { .. } | BranchState::RemoteChanged | BranchState::Diverged)
    });
    prop_assert!(!asks, "{:?}: {told}", row.map(|r| r.state));
    let again = pull_remote(git, "feat").unwrap();
    prop_assert!(again.starts_with("Nothing to pull"), "{again}: {told}");
    drop(push_branch(git, "feat"));
    Ok(())
}

/// What sits on it goes onto their version, with its own commit and none of my old ones under it.
fn rides(
    work: &Path,
    git: &Recording,
    (gone, under, words, may_ride): (
        &BTreeSet<String>,
        &BTreeSet<String>,
        &BTreeSet<String>,
        &BTreeSet<String>,
    ),
    clashes: bool,
    told: &str,
) -> Result<(), TestCaseError> {
    let went = restack(git, "top");
    // Mine that clashes with theirs clashes there as well, and is a person's to solve.
    if clashes && matches!(went, Ok(Restacked::Conflict(_))) {
        return Ok(());
    }
    prop_assert!(matches!(went, Ok(Restacked::Done(_))), "{went:?}: {told}");
    let has = subjects(work, "origin/main..top");
    let mut meant = under.clone();
    meant.insert("me: on top".into());
    prop_assert!(has.is_disjoint(gone), "old ones came along on top, {has:?}: {told}");
    // Where theirs has the change already, a restack leaves out mine that only says it in other words.
    let left: BTreeSet<_> = meant.difference(&has).cloned().collect();
    let more: BTreeSet<_> = has.difference(&meant).cloned().collect();
    prop_assert!(more.is_subset(may_ride) && left.is_subset(words), "{has:?}, not {meant:?}: {told}");
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 64, ..oracle::config() })]

    #[test]
    fn a_pull_after_a_hand_over_gets_their_changes(case in case(Just(Lost::No))) {
        holds(&case)?;
    }

    #[test]
    fn a_pull_that_cannot_tell_picks_nothing(
        case in case(prop::sample::select(vec![Lost::Expired, Lost::DeletedAndMadeAgain, Lost::NeverKept]))
    ) {
        holds(&case)?;
    }
}

/// What the owner met: they started over on it, and Pull put my old commits back on top.
#[test]
fn a_branch_that_was_started_over_by_a_teammate_is_theirs_after_a_pull() {
    let case = |sent, child| Case {
        commits: 2,
        sent,
        mate: vec![Mate::TakesOffAll],
        each: false,
        heard: true,
        mine: Vec::new(),
        tracked: true,
        child,
        late: false,
        picked: None,
        lost: Lost::No,
        again: false,
    };
    for sent in [Sent::Git, Sent::App, Sent::AppThenGit, Sent::RestackedThenApp, Sent::OtherClone] {
        holds(&case(sent, true)).unwrap();
        holds(&case(sent, false)).unwrap();
    }
}

/// What was found before, and one where only a note with the stack says that the last commit was there.
#[test]
fn what_went_wrong_once_holds() {
    let case = |commits, sent, mate: &[Mate], lost| Case {
        commits,
        sent,
        mate: mate.to_vec(),
        each: false,
        heard: false,
        mine: Vec::new(),
        tracked: true,
        child: true,
        late: false,
        picked: None,
        lost,
        again: false,
    };
    let both = [Mate::TakesOff, Mate::TakesOffAll];
    holds(&Case { tracked: false, child: false, ..case(1, Sent::App, &both, Lost::No) }).unwrap();
    holds(&case(3, Sent::App, &[Mate::TakesOff], Lost::No)).unwrap();
    let clash = case(1, Sent::App, &[Mate::TakesOffAll], Lost::No);
    holds(&Case { mine: vec![Mine::Clash], late: true, ..clash }).unwrap();
    holds(&case(2, Sent::RestackedThenApp, &[Mate::TakesOff], Lost::Expired)).unwrap();
    let rebased = case(3, Sent::Git, &[Mate::TakesOff], Lost::DeletedAndMadeAgain);
    let picked = Some(Take::Both);
    holds(&Case { mine: vec![Mine::Rebase], tracked: false, child: false, picked, ..rebased }).unwrap();
    // The change is there still, under their words or under mine from before.
    let added = case(1, Sent::App, &[Mate::Adds], Lost::Expired);
    holds(&Case { mine: vec![Mine::Words], child: false, picked, ..added }).unwrap();
}
