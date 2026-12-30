//! Law: a push sends the commits it was asked to send over the tips origin had when it was asked, or
//! nothing. It asks origin once for each stack, and a stack goes whole or not at all. Where origin refuses
//! one, that says which branch, what was restacked stays so here, and the other stacks go. What is written
//! down of it is what origin has, so undo puts back the tips origin really had. No commit of a teammate
//! leaves origin by it, and one that is not in the result is named with its branch.
//!
//! Source: `docs/stacking-model.md` decision 7 ("A push is exact", 2026-12-19).
//! Domain: a stack of two and a branch beside it, each with a pull request of mine, on origin or not yet;
//! trunk ahead, so that a restack moves them. Then a restack of the stack, in the window or on the command
//! line, a push of it, a push that opens what is under it too, a push of all, a push of one branch, or a fold of the two into one. Somebody pushed
//! to a branch and nobody here fetched it, and it may be pulled here right after the look. Or after the
//! look, or just before a step, somebody pushes onto a branch, puts it back by one, deletes it, or makes it;
//! or a commit is made on it here. Or the answer to the push is cut off, says nothing of the branches, or
//! is an error after origin took it.
//! Held apart: every other way a branch stands before the press (`oracle_stack_push`), trunk
//! (`oracle_stack_rewrite`).
//! Reference: origin's refs before the press, as the other person left them, and the tips here as the push
//! began; the pushes git was asked for; the other person's commits, by name.
//! Production path: `stack::{update, restack_seen, submit_up_to, submit_stack, submit_all, push_branch, fold::run}`, in
//! `journal::recorded`.
//! Prove it rejects: `each_way_a_race_goes_comes_up`, and `main` of 2026-12-19, which fails it each way. It
//! fails with the guard gone, with the guard asking a branch by its name, with a restack that does not look,
//! with a fold that looks at the parent alone, and with a lost answer read as a refusal.
//!
//! And: a push of one branch, or a restack that stays here, with the cast of `world/` about, passes both of its judges, and so does the
//! clean-up after it (`docs/oracle.md`, "Other people and clutter").

mod oracle;
mod support;
mod world;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{CreatePr, Forge, ProviderKind};
use murdock_core::git::Git;
use murdock_core::git::fault::{self, Fate};
use murdock_core::git::journal::{self, By};
use murdock_core::stack::plan::Pin;
use murdock_core::stack::{self, Restacked, Store, fold, left_reason, track};
use proptest::prelude::*;
use support::*;

const ALL: [&str; 3] = ["a", "b", "x"];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Press {
    Restack,
    RestackHere,
    Push,
    /// `a` has no pull request yet, and is opened with it.
    PushNew,
    PushAll,
    PushOne,
    Fold,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Race {
    Nobody,
    /// Before the press, and nobody here fetched it.
    Pushed,
    /// The same, and pulled here right after the look.
    PushedAndPulled,
    Pushes,
    Rewinds,
    Deletes,
    CommitsHere,
    /// Origin takes the push, and its answer never comes, leaves out the branches, or is an error.
    Cut,
    Silent,
    Error,
}

impl Race {
    fn answer(self) -> Option<&'static str> {
        match self {
            Race::Cut => Some("cut"),
            Race::Silent => Some("silent"),
            Race::Error => Some("error"),
            _ => None,
        }
    }

    fn before_the_press(self) -> bool {
        matches!(self, Race::Pushed | Race::PushedAndPulled)
    }
}

/// Right after a look, before the first step that changes something, or before this one of the pushes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum When {
    Looked,
    First,
    Push(usize),
}

#[derive(Debug, Clone)]
struct Case {
    host: ProviderKind,
    press: Press,
    race: Race,
    /// Which branch it is about.
    of: usize,
    when: When,
    on_origin: [bool; 3],
}

fn case() -> impl Strategy<Value = Case> {
    use {Press::*, Race::*};
    let press = prop::sample::select(vec![Restack, RestackHere, Push, PushNew, PushAll, PushOne, Fold]);
    let race = prop::sample::select(vec![
        Nobody,
        Pushed,
        Pushed,
        PushedAndPulled,
        PushedAndPulled,
        Pushes,
        Pushes,
        Rewinds,
        Deletes,
        CommitsHere,
        Cut,
        Silent,
        Error,
    ]);
    let when =
        prop::sample::select(vec![When::Looked, When::First, When::Push(0), When::Push(0), When::Push(1)]);
    let there = || prop::bool::weighted(0.75);
    let host = prop::sample::select(ProviderKind::ALL.to_vec());
    (host, press, race, 0..3usize, when, (there(), there(), there())).prop_map(
        |(host, press, race, of, when, (a, b, x))| Case { host, press, race, of, when, on_origin: [a, b, x] },
    )
}

/// The other person's commits in `of`.
fn mates(dir: &Path, of: &str) -> Vec<String> {
    let all = sh(dir, &["log", "--format=%H %s", of]);
    all.lines().filter_map(|l| l.split_once(" mate: ")).map(|(id, _)| id.to_string()).collect()
}

/// A commit on top of `tip` that nobody has made before.
fn on_top(dir: &Path, tip: &str, says: &str) -> String {
    sh(dir, &["commit-tree", &format!("{tip}^{{tree}}"), "-p", tip, "-m", says])
}

/// What the other person does on origin, or somebody here.
fn act(race: Race, b: &str, origin: &Path, work: &Path) {
    let at = tips(origin).get(b).cloned();
    let put = |dir: &Path, to: &str| sh(dir, &["update-ref", &format!("refs/heads/{b}"), to]);
    match (race, at) {
        (Race::Pushes | Race::Pushed, at) => {
            let on = at.unwrap_or_else(|| sh(origin, &["rev-parse", "main"]));
            put(origin, &on_top(origin, &on, "mate: theirs"));
        }
        (Race::PushedAndPulled, Some(at)) => {
            sh(work, &["fetch", "-q", "origin"]);
            let (here, under) = (sh(work, &["rev-parse", b]), sh(work, &["merge-base", b, &at]));
            let pulled = if here == under { at } else { on_top(work, &at, "mine, on theirs") };
            put(work, &pulled);
        }
        (Race::Rewinds, Some(at)) => drop(put(origin, &sh(origin, &["rev-parse", &format!("{at}^")]))),
        (Race::Deletes, Some(_)) => drop(sh(origin, &["update-ref", "-d", &format!("refs/heads/{b}")])),
        (Race::CommitsHere, _) => drop(put(work, &on_top(work, b, "a later one"))),
        _ => {}
    }
}

/// Runs what it said brings it level: what stands between two backticks.
fn does_as_told(work: &Path, git: &journal::Recording, said: &str) {
    for told in said.split('`').skip(1).step_by(2) {
        let words: Vec<&str> = told.split(' ').skip(1).collect();
        match words[..] {
            ["restack", b] => {
                let done = stack::restack(git, b).unwrap();
                assert!(matches!(done, Restacked::Done(_)), "{told}: {done:?}");
            }
            _ => drop(sh(work, &words)),
        }
    }
}

/// Origin takes what is sent, and answers so: not at all, with no word of any branch, or with an error for each.
const ANSWERS: &str = r#"#!/bin/sh
git receive-pack --advertise-refs "$2"
git receive-pack --stateless-rpc "$2" > /dev/null
[ "$1" = cut ] && exit 1
line() { printf '%04x%s\n' $((${#1} + 5)) "$1"; }
{
    line "unpack ok"
    [ "$1" = error ] && for b in a b x; do line "ng refs/heads/$b Internal Server Error"; done
    printf 0000
} > "$0.out"
printf '%04x\001' $(($(wc -c < "$0.out") + 5))
cat "$0.out"
printf 0000
"#;

#[derive(Debug, Default)]
struct Seen {
    pushes: Vec<String>,
    looked: bool,
    came: Option<Came>,
}

/// Somebody else, before this many of the pushes: origin as they found it, and as they left it.
#[derive(Debug)]
struct Came {
    pushes: usize,
    found: BTreeMap<String, String>,
    left: BTreeMap<String, String>,
}

/// What came of it, for `each_way_a_race_goes_comes_up`.
#[derive(Debug, Default, PartialEq)]
struct Was {
    refused: bool,
    another_went: bool,
    undone: bool,
}

fn runs(c: &Case) -> Result<Was, TestCaseError> {
    static MADE: Made = Made::new();
    let (t, work, git) = MADE.repo(|work, git| {
        for (b, on) in [("a", "main"), ("b", "a"), ("x", "main")] {
            sh(work, &["checkout", "-q", "-b", b, on]);
            commit(work, b, "1\n", &format!("{b}: one"));
            track(git, b, on).unwrap();
        }
    });
    let origin = t.path().join("origin.git");
    let host = FakeForge::new(c.host);
    for (i, (b, on)) in [("a", "main"), ("b", "a"), ("x", "main")].into_iter().enumerate() {
        if c.on_origin[i] {
            stack::push_branch(&git, b).unwrap();
        }
        if c.press == Press::PushNew && b == "a" {
            continue;
        }
        let (source_branch, destination_branch) = (b.to_string(), on.to_string());
        let (title, description) = (b.to_string(), String::new());
        host.create_pr(&CreatePr {
            source_branch,
            destination_branch,
            title,
            description,
            draft: false,
            stays: false,
        })
        .unwrap();
    }
    let restacks = matches!(c.press, Press::Restack | Press::RestackHere);
    // Something to send in each: a restack moves them, and a push has a commit more.
    if restacks {
        sh(&work, &["checkout", "-q", "main"]);
        commit(&work, "m", "2\n", "main: two");
    } else {
        for b in ALL {
            let more = on_top(&work, b, &format!("{b}: two"));
            sh(&work, &["checkout", "-q", "main"]);
            sh(&work, &["update-ref", &format!("refs/heads/{b}"), &more]);
        }
        // `b` sits on `a` as it is now.
        stack::restack(&git, "a").unwrap();
    }
    let of = ALL[c.of];
    // Shown before any of it, and agreed to after: the plan asks origin too, and this law is of the press.
    let shown = (c.press == Press::Fold).then(|| fold::plan(&git, &host, "b").unwrap());
    if c.race.before_the_press() {
        act(Race::Pushed, of, &origin, &work);
    }
    if c.race == Race::Pushed && shown.is_some() {
        let again = fold::plan(&git, &host, "b").err().map(|e| e.to_string());
        prop_assert_eq!(again.is_some(), of != "x", "{:?}", again);
        let names = again.iter().all(|e| e.contains(&format!("origin/{of} has ")));
        prop_assert!(names, "it does not name {}: {:?}", of, again);
    }
    if let Some(how) = c.race.answer() {
        let at = t.path().join("answers");
        std::fs::write(&at, ANSWERS).unwrap();
        sh(&work, &["config", "remote.origin.receivepack", &format!("sh {} {how}", at.display())]);
    }

    let (was, here) = (tips(&origin), tips(&work));
    let seen = Rc::new(RefCell::new(Seen::default()));
    let fate = {
        let (c, seen) = (c.clone(), seen.clone());
        let (origin, work): (PathBuf, PathBuf) = (origin.clone(), work.clone());
        move |step: &str| {
            let mut seen = seen.borrow_mut();
            let (push, looked) = (step.split(' ').nth(3) == Some("push"), step == "looked");
            let when = if c.race == Race::PushedAndPulled { When::Looked } else { c.when };
            let now = match when {
                When::Looked => looked,
                When::First => !looked && seen.looked,
                When::Push(n) => push && n == seen.pushes.len(),
            };
            seen.looked |= looked;
            if now && seen.came.is_none() && c.race != Race::Pushed {
                let found = tips(&origin);
                act(c.race, ALL[c.of], &origin, &work);
                seen.came = Some(Came { pushes: seen.pushes.len(), found, left: tips(&origin) });
            }
            if push {
                seen.pushes.push(step.to_string());
            }
            Fate::Go
        }
    };
    let press = |git: &journal::Recording| match c.press {
        Press::Restack => stack::update(git, &host, "a").map(|r| r.stopped.map(|s| s.reason)),
        Press::RestackHere => {
            stack::restack_seen(git, Some(&host), "a", &Pin::of(git, "a", None)?).map(|(r, _)| match r {
                Restacked::Done(_) => None,
                Restacked::Left { left, .. } => Some(left_reason(&left, "restack")),
                Restacked::Busy { branch, why } => Some(format!("{branch} {why}; nothing was changed")),
                other => Some(format!("{other:?}")),
            })
        }
        Press::Push => stack::submit_up_to(git, &host, "b", false, &asks_nobody(git))
            .map(|r| r.stopped.map(|s| s.reason)),
        Press::PushNew => stack::submit_stack(git, &host, "b", false, &asks_nobody(git))
            .map(|r| r.stopped.map(|s| s.reason)),
        Press::PushAll => {
            stack::submit_all(git, &host, &asks_nobody(git)).map(|r| r.stopped.map(|s| s.reason))
        }
        Press::PushOne => stack::push_branch(git, "b").map(|_| None),
        Press::Fold => {
            let shown = shown.as_ref().expect("a fold was planned");
            fold::run(git, &host, shown, None).map(|r| r.stopped.map(|s| s.reason))
        }
    };
    let plain = Git::open(&work).unwrap();
    let (said, record) =
        fault::during(fate, || journal::recorded(&plain, By::Command, "it", press)).unwrap().unwrap();
    let said = said.unwrap_or_else(|e| Some(format!("{e:#}")));
    let seen = Rc::try_unwrap(seen).unwrap().into_inner();
    let (there, after) = (tips(&origin), tips(&work));

    let stacks: &[&[&str]] = match c.press {
        Press::Restack | Press::PushNew => &[&["a", "b"]],
        Press::RestackHere | Press::Fold => &[],
        Press::PushAll => &[&["a", "b"], &["x"]],
        // A push stops at the open pull request under it.
        Press::Push | Press::PushOne => &[&["b"]],
    };
    let came = seen.came.as_ref().filter(|came| came.found != came.left);
    // What they did last is theirs to do. What is there then stays.
    let theirs = came.map_or(&was, |came| &came.left);
    let gone: Vec<String> = {
        let kept = mates(&origin, "--branches");
        let on = theirs.values().flat_map(|at| mates(&origin, at));
        on.filter(|id| !kept.contains(id)).collect()
    };
    prop_assert!(gone.is_empty(), "the other person's {gone:?} left origin; it said {said:?}");
    // Those a restack leaves where they are, and those of a push that is refused whole.
    let behind = |b: &str| {
        let above = |b: &str| restacks && of == "a" && b == "b";
        let with = |b: &str| stacks.iter().any(|s| !restacks && s.contains(&b) && s.contains(&of));
        c.race.before_the_press() && (b == of || above(b) || with(b))
    };
    let names = |said: &Option<String>| {
        let said = said.clone().unwrap_or_default();
        prop_assert!(said.contains(of), "{said:?} does not name {of}");
        Ok(said)
    };
    let mut out = Was::default();

    if c.press == Press::Fold {
        prop_assert!(seen.pushes.len() <= 1, "pushed more than once: {:#?}", seen.pushes);
        let late = c.race == Race::CommitsHere && seen.came.is_some();
        let refused = match c.race {
            Race::Pushed | Race::PushedAndPulled => of != "x",
            // Read again just before the push.
            Race::CommitsHere => of != "x" && c.when == When::Looked,
            // The folded one is sent nowhere, and the push goes only while origin has it as it was.
            _ => came.is_some_and(|came| {
                came.pushes == 0 && (of == "a" || of == "b" && came.found.contains_key(of))
            }),
        };
        if refused {
            let said = names(&said)?;
            prop_assert!(!said.contains("ay still land"), "{said:?}");
            prop_assert_eq!(&there, theirs, "refused, and origin moved");
            if !matches!(c.race, Race::CommitsHere | Race::PushedAndPulled) {
                prop_assert_eq!(&after, &here, "refused, and it moved here");
            }
            out.refused = true;
        } else {
            let theirs = c.race == Race::Pushes && of == "b" && came.is_some();
            let goes = late && of == "a";
            prop_assert_eq!(said.is_some(), theirs || goes, "{:?}", said);
            if said.is_some() {
                names(&said)?;
            }
            prop_assert_eq!(after.contains_key("b"), theirs || late && of != "x", "{:?}", said);
            prop_assert_eq!(host.declined().is_empty(), theirs, "{:?}", said);
            if goes {
                // It stays here, and what was told brings it level with both on it.
                prop_assert_eq!(sh(&work, &["log", "-1", "--format=%s", "a", "--"]), "a later one");
                prop_assert!(stack::push_branch(&git, "a").is_err(), "a push takes the fold back");
                does_as_told(&work, &git, &said.clone().unwrap());
                prop_assert_eq!(sh(&work, &["log", "-1", "--format=%s", "a", "--"]), "a later one");
                prop_assert_eq!(&sh(&work, &["rev-parse", "a^"]), &there["a"]);
                stack::push_branch(&git, "a").unwrap();
            } else {
                prop_assert_eq!(there.get("a"), after.get("a"), "a is not on origin as it is here");
            }
        }
    }
    if c.press == Press::RestackHere {
        prop_assert!(seen.pushes.is_empty());
        prop_assert_eq!(&there, theirs);
        // What it was shown moved here under it, and it moves nothing.
        let under = c.race == Race::CommitsHere && !matches!(c.when, When::Push(_));
        let cut = of != "x" && (under || c.race == Race::PushedAndPulled);
        for b in ["a", "b"] {
            let holds = sh(&work, &["log", "--format=%s", b]).lines().any(|l| l == "main: two");
            prop_assert_eq!(holds, !cut && !behind(b), "{} was restacked: {}; it said {:?}", b, holds, said);
        }
        if cut {
            let said = said.clone().unwrap_or_default();
            prop_assert!(said.contains("othing was"), "{said:?}");
        } else if behind(of) && of != "x" {
            names(&said)?;
        }
        out.refused = said.is_some();
    }
    if c.press == Press::Restack && c.race == Race::CommitsHere && c.when == When::First && of != "x" {
        // It came under the restack, which then moves nothing.
        let said = said.unwrap_or_default();
        prop_assert!(said.contains("The restack changed nothing"), "{said:?}");
        prop_assert_eq!((there, seen.pushes.len()), (was, 0));
        return Ok(Was::default());
    }

    for stack in stacks {
        let asked = |p: &&String| stack.iter().any(|b| p.contains(&format!(":refs/heads/{b}")));
        let times = seen.pushes.iter().filter(asked).count();
        prop_assert!(times <= 1, "{stack:?} was pushed {times} times: {:#?}", seen.pushes);
        let came = came.filter(|_| stack.contains(&of));
        let too_late = came.is_some_and(|came| seen.pushes[..came.pushes].iter().any(|p| asked(&p)));
        let refused = came.filter(|_| !too_late);
        for b in *stack {
            let kept = Store::load(&plain).unwrap().get(b).and_then(|t| t.upstream.clone()).map(|u| u.head);
            if refused.is_some() || behind(b) {
                prop_assert_eq!(there.get(*b), theirs.get(*b), "{} was refused and moved on origin", b);
                let sent = kept.as_ref().filter(|at| *at != &here[*b]);
                prop_assert_ne!(sent, after.get(*b), "{} is kept as pushed", b);
                if behind(b) && c.race == Race::Pushed {
                    prop_assert_eq!(after.get(*b), here.get(*b), "{} was held back and moved here", b);
                }
                continue;
            }
            // As it was here when the push began: a restack moved it since, and a later commit waits.
            let mut sent = if c.press == Press::Restack { after[*b].clone() } else { here[*b].clone() };
            let later = c.race == Race::CommitsHere && *b == of && matches!(c.when, When::Push(_));
            if later && c.press == Press::Restack {
                let on = sh(&work, &["log", "-1", "--format=%s", b]);
                if on == "a later one" {
                    sent = sh(&work, &["rev-parse", &format!("{b}^")]);
                }
            }
            if !too_late || *b != of {
                prop_assert_eq!(there.get(*b), Some(&sent), "{} on origin is not what was sent", b);
            }
            prop_assert_eq!(kept, Some(sent), "{} is not kept as it was sent", b);
            let follows = sh(&work, &["rev-parse", "--abbrev-ref", &format!("{b}@{{upstream}}")]);
            prop_assert_eq!(follows, format!("origin/{b}"));
        }
        if refused.is_some() || stack.contains(&of) && behind(of) {
            let said = names(&said)?;
            if c.press == Press::Restack && refused.is_some() {
                prop_assert_ne!(&after["a"], &here["a"], "the restack was taken back");
                prop_assert!(said.contains("kept"), "{said:?} does not say the restack is kept");
            }
            out.refused = true;
        }
    }
    out.another_went = out.refused && &there != theirs;
    if !out.refused && c.press != Press::Fold {
        prop_assert_eq!(&said, &None);
    }

    git_ok(&work, &["config", "--unset", "remote.origin.receivepack"]);
    let here_too = matches!(c.race, Race::CommitsHere | Race::PushedAndPulled);
    if let Some(entry) = record.entry.filter(|_| came.is_none() && !here_too) {
        prop_assert!(journal::undo(&plain, &entry).is_ok(), "no undo");
        prop_assert_eq!(tips(&origin), was, "undo puts origin back as it was");
        prop_assert_eq!(tips(&work), here, "undo puts the branches back as they were");
        out.undone = true;
    }
    Ok(out)
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn a_push_sends_what_was_asked_over_what_origin_had_or_nothing(c in case()) {
        runs(&c)?;
    }
}

/// Every press with every race, on a stack that is on origin and one that is not.
fn each_way(of: usize) {
    use {Press::*, Race::*};
    let (mut all, mut broken) = (Vec::new(), Vec::new());
    for press in [Restack, RestackHere, Push, PushAll, PushOne, Fold] {
        for race in [Pushed, PushedAndPulled, Pushes, Rewinds, Deletes, CommitsHere, Cut, Silent, Error] {
            if press == RestackHere && race.answer().is_some() {
                continue;
            }
            let nothing_there = !matches!(race, Pushes | CommitsHere | Cut);
            for there in [true, false].into_iter().filter(|there| *there || !nothing_there) {
                // For a commit here before the restack moves anything too.
                let when = [When::Push(0), When::First, When::Looked];
                for when in when.into_iter().take(1 + 2 * (race == CommitsHere && there) as usize) {
                    let host = ProviderKind::ALL[(all.len() + broken.len() + of) % 3];
                    match runs(&Case { host, press, race, of, when, on_origin: [there; 3] }) {
                        Ok(was) => all.push(was),
                        Err(e) => broken.push(format!("{press:?} {race:?} {of} {when:?} {there}: {e}")),
                    }
                }
            }
        }
    }
    assert!(broken.is_empty(), "{} broken:\n{}", broken.len(), broken.join("\n"));
    assert!(all.iter().any(|w| w.refused && w.another_went), "a stack goes where another is refused");
    assert!(all.iter().any(|w| w.undone), "one is undone");
}

#[test]
fn each_way_a_race_goes_comes_up() {
    each_way(0);
}

#[test]
fn each_way_a_race_goes_comes_up_on_the_branch_above() {
    each_way(1);
}

fn around() -> BoxedStrategy<(ProviderKind, bool, world::Cast)> {
    (prop::sample::select(ProviderKind::ALL.to_vec()), any::<bool>(), world::cast()).boxed()
}

/// A push of one branch, or a restack that sends nothing.
fn with_others((host, pushes, others): (ProviderKind, bool, world::Cast)) -> world::campaign::Judged {
    let w = world::World::new(host);
    let names = w.line(&["a", "b", "c"], &[]);
    let (work, git, forge) = (&w.work, &w.git, &*w.forge);
    let on = if pushes { "b" } else { "main" };
    sh(work, &["checkout", "-q", on]);
    adds(work, "more");
    sh(work, &["checkout", "-q", "main"]);
    world::press::pressed(
        &w,
        &names,
        &others,
        || Ok(()),
        |()| {
            if pushes {
                return stack::push_branch(git, "b").map(|said| murdock_core::flow::Report::ok(vec![said]));
            }
            let (went, _) = stack::restack_seen(git, Some(forge), "a", &Pin::of(git, "a", None)?)?;
            let said = match went {
                Restacked::Left { left, .. } => left_reason(&left, "restack"),
                other => format!("{other:?}"),
            };
            Ok(murdock_core::flow::Report::ok(vec![said]))
        },
    )
}

/// `just others`.
#[test]
fn others_around_an_exact_push() {
    world::campaign::campaign(around, with_others);
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 12, ..oracle::config() })]

    /// Any of the shared cast around a push of one branch or a restack here, for the two judges of `world/judge.rs`.
    #[test]
    fn an_exact_push_with_others_about_loses_nothing_and_says_what_stays(c in around()) {
        world::campaign::holds(with_others(c))?;
    }
}
