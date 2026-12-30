//! Law: an undo puts every branch the write moved, origin's copy of it, the stack store and the
//! checkout, what is staged in it included, back exactly as they were before the write, or, when
//! anything of that moved since, changes nothing at all. What somebody else moved meanwhile stays.
//!
//! Source: the Undo on a stack write's toast (`stacking-model.md` 30, 2026-12-07): "anything it
//! would put back that moved since refuses it: a later write is not its to throw away".
//! Domain: maybe a file staged in the checkout, then one to five writes from it on `a`, or on the commit of
//! `a` with no branch, over branches `a`, `b`, `c` — commit, amend, commit what is staged (what create does
//! to the checkout, 2026-12-15), push (forced), create, delete, switch, track or untrack — with now
//! and then a write by somebody else in between, from a worktree and a thread of their own: a commit, a
//! push, a branch made or deleted, a record in the store, or a commit on one of `a`, `b`, `c` — then maybe a
//! commit nobody undoes, then the undo. The writes are one command's, and none deletes a branch it
//! made, so `c` is not deleted. Trunk on origin is held apart: no undo is offered over it.
//! A branch that is hidden and then gone is forgotten in the store by the next untrack of anybody's. Where that comes
//! after the command, its record has moved since, and the undo is refused (2026-12-29).
//! Reference: `for-each-ref` over the clone, `ls-remote` over origin, `branch --show-current`,
//! `rev-parse HEAD`, `write-tree` and `status`, read with plain git, before the writes and after the undo.
//! Now and then git's reflogs are emptied and all it can clean up is gone before the undo.
//! Production path: `journal::recorded` → `Undo::apply`, what the toast's Undo
//! (`desktop/src/app/undo.rs`) and `murdock undo` run.
//!
//! Third law: an undo leaves in the index and the files exactly what was there before the write, byte for
//! byte, with what was staged or edited after it kept; or, where an edit since is in the way, changes nothing
//! (2026-12-18). Domain: a modified (CRLF, trailing blanks, Latin-1, a blank last line), deleted, binary, added
//! and a both-staged-and-not file, in any mix, under `diff.noprefix` and `color.ui=always`; a commit, maybe on
//! a new branch, maybe one that puts a file back; then maybe edits staged or left in the files.
//!
//! Second law: an undo never takes a teammate's commit off origin (2026-12-12). A write that
//! fetched while it ran moved origin's copies of branches it never pushed, and putting those back
//! pushed the teammate's commits away under a lease that held.
//! Prove it rejects: `the_check_sees_a_branch_left_moved`.
//!
//! Fourth law: an undo of a push never leaves a branch on origin on commits that it took off another there
//! (2026-12-23): it is refused, before it is pressed too, exactly where a branch that another command pushed is
//! stacked on one of its own. Domain: two to four branches, each on trunk or an earlier one, pushed or not, in
//! one command with the one before or in its own. Reference: the tree of the case.

mod oracle;
mod support;

use std::collections::BTreeSet;
use std::path::Path;

use murdock_core::brand::DATA_REF;
use murdock_core::forge::cache::Cached;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, MergeRequest, ProviderKind};
use murdock_core::git::journal::{self, By, Journal, Recording, Way};
use murdock_core::git::{Git, Move, Send};
use murdock_core::stack::{self, Store, track, untrack};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy)]
enum Write {
    Commit(usize),
    Amend(usize),
    Push(usize),
    Create(usize),
    Delete(usize),
    Switch(usize),
    /// What is staged, committed on the branch checked out.
    Staged,
    /// Its record in the stack store, made or taken out.
    Track(usize),
    /// One git refuses, as the branch is not where it was told.
    Refused(usize),
}

const NAMES: [&str; 3] = ["a", "b", "c"];
/// Where somebody else works: `t` is checked out in a worktree of their own, `u` nowhere.
const THEIRS: [&str; 2] = ["t", "u"];

type World = (Refs, Refs, [String; 4]);

/// Every ref the law speaks of, and the checkout's index and files, read with plain git.
fn world(work: &Path, origin: &Path) -> World {
    let checkout = [
        &["branch", "--show-current"][..],
        &["rev-parse", "HEAD"],
        &["write-tree"],
        &["status", "--porcelain"],
    ];
    (
        refs(work, &["refs/heads", "refs/murdock"]),
        refs(origin, &["refs/heads"]),
        checkout.map(|args| sh(work, args)),
    )
}

type Refs = std::collections::BTreeMap<String, String>;

fn refs(at: &Path, under: &[&str]) -> Refs {
    let out = sh(at, &[&["for-each-ref", "--format=%(refname) %(objectname)"], under].concat());
    let all = out.lines().map(|l| l.split_once(' ').unwrap()).map(|(n, at)| (n.into(), at.into()));
    all.filter(|(n, _): &(String, String)| !n.starts_with(HELD)).collect()
}

/// What holds the records themselves, which the law looks at by itself.
const HELD: &str = "refs/murdock/undo/";

fn held(work: &Path) -> String {
    sh(work, &["for-each-ref", "--format=%(refname)", HELD])
}

fn exists(work: &Path, b: &str) -> bool {
    !sh(work, &["branch", "--list", b]).is_empty()
}

/// What a checkout of `HEAD` is asked by: the branch, or the commit where there is none.
fn here(work: &Path) -> String {
    match sh(work, &["branch", "--show-current"]) {
        none if none.is_empty() => sh(work, &["rev-parse", "HEAD"]),
        branch => branch,
    }
}

/// A commit of `at`'s files with `file` as `content`, made beside the checkout as a restack makes one.
fn made(work: &Path, at: &str, file: &str, content: &str, on: &[&str], message: &str) -> String {
    let beside = work.with_extension("made");
    std::fs::write(&beside, content).unwrap();
    let blob = sh(work, &["hash-object", "-w", beside.to_str().unwrap()]);
    let listed = sh(work, &["ls-tree", at]);
    let kept = listed.lines().filter(|l| !l.ends_with(&format!("\t{file}")));
    let all = kept.map(String::from).chain([format!("100644 blob {blob}\t{file}")]);
    std::fs::write(&beside, all.map(|l| l + "\n").collect::<String>()).unwrap();
    let out = std::process::Command::new("git")
        .arg("mktree")
        .current_dir(work)
        .stdin(std::fs::File::open(&beside).unwrap())
        .output();
    let tree = String::from_utf8(out.unwrap().stdout).unwrap().trim().to_string();
    let on = on.iter().flat_map(|p| ["-p", p]);
    sh(work, &["commit-tree", &tree].into_iter().chain(on).chain(["-m", message]).collect::<Vec<_>>())
}

fn any_staged(work: &Path) -> bool {
    !sh(work, &["diff", "--cached", "--name-only"]).is_empty()
}

fn push(work: &Path, git: &Git, branch: &str) {
    let on_origin = sh(work, &["ls-remote", "origin", &format!("refs/heads/{branch}")]);
    let over = on_origin.split_whitespace().next().map(String::from);
    let refused =
        git.upload("origin", &[Send { branch, commit: git.rev_parse(branch).unwrap(), over }]).unwrap();
    assert!(refused.is_empty(), "{refused:?}");
}

/// The refs and the checkout move through the app's own git, as a command's do.
fn run(work: &Path, git: &Recording, w: Write, n: &mut usize) {
    *n += 1;
    let was_on = here(work);
    let rewrite = |i: usize, amend: bool| {
        git.checkout(NAMES[i]).unwrap();
        if any_staged(work) {
            git.commit(&format!("staged {n}")).unwrap();
        }
        let from = sh(work, &["rev-parse", "HEAD"]);
        let first = sh(work, &["rev-list", "--count", "HEAD"]) == "1";
        let on = [if amend { "HEAD^" } else { "HEAD" }];
        let on = if amend && first { &[][..] } else { &on };
        let to = made(work, "HEAD", "w.txt", &format!("{n}\n"), on, &format!("w{n}"));
        git.move_branches(&[Move { branch: NAMES[i].into(), from, to }]).unwrap();
        git.checkout(&was_on).unwrap();
    };
    match w {
        Write::Commit(i) | Write::Amend(i) | Write::Push(i) | Write::Track(i) if !exists(work, NAMES[i]) => {}
        Write::Commit(i) => rewrite(i, false),
        Write::Amend(i) => rewrite(i, true),
        Write::Push(i) => push(work, git, NAMES[i]),
        Write::Create(i) if !exists(work, NAMES[i]) => {
            git.update_branch(NAMES[i], &sh(work, &["rev-parse", "main"]), "").unwrap();
        }
        Write::Create(_) => {}
        Write::Delete(i) if NAMES[i] != was_on && exists(work, NAMES[i]) => {
            git.delete_branch(NAMES[i], &git.rev_parse(NAMES[i]).unwrap()).unwrap();
        }
        Write::Delete(_) => {}
        Write::Switch(i) if exists(work, NAMES[i]) => git.checkout(NAMES[i]).unwrap(),
        Write::Switch(_) => {}
        Write::Staged if any_staged(work) => {
            git.commit(&format!("staged {n}")).unwrap();
        }
        Write::Staged => {}
        Write::Track(i) => toggle(git, NAMES[i]),
        Write::Refused(i) => {
            git.update_branch(NAMES[i], &sh(work, &["rev-parse", "main"]), &"1".repeat(40)).unwrap_err();
        }
    }
}

/// Where its place in the stack allows it.
fn toggle(git: &Recording, branch: &str) {
    match Store::load(git).unwrap().is_tracked(branch) {
        true => untrack(git, branch).ok(),
        false => track(git, branch, "main").map(drop).ok(),
    };
}

fn write() -> impl Strategy<Value = Write> {
    let i = 0usize..3;
    prop_oneof![
        i.clone().prop_map(Write::Commit),
        i.clone().prop_map(Write::Amend),
        i.clone().prop_map(Write::Push),
        i.clone().prop_map(Write::Create),
        (0usize..2).prop_map(Write::Delete),
        i.clone().prop_map(Write::Switch),
        Just(Write::Staged),
        i.clone().prop_map(Write::Track),
        i.prop_map(Write::Refused),
    ]
}

/// What somebody else does in the same repository while the command runs.
#[derive(Debug, Clone, Copy)]
enum Other {
    Commit,
    Push,
    /// `u`, made or deleted.
    Branch,
    Track(usize),
    /// A commit on one of the command's own branches.
    Onto(usize),
}

fn other() -> impl Strategy<Value = Other> {
    prop_oneof![
        3 => Just(Other::Commit),
        2 => Just(Other::Push),
        2 => Just(Other::Branch),
        2 => (0usize..2).prop_map(Other::Track),
        1 => (0usize..3).prop_map(Other::Onto),
    ]
}

type Step = (Write, Option<Other>);

/// Any writes; or first one of ours, theirs on the very same and ours again, which chance seldom draws.
fn steps() -> impl Strategy<Value = Vec<Step>> {
    let any =
        |n: std::ops::Range<usize>| prop::collection::vec((write(), prop::option::weighted(0.3, other())), n);
    let on = || prop::sample::select(vec![Write::Commit(1), Write::Amend(1)]);
    let branch = (on(), on()).prop_map(|(x, y)| [(x, Some(Other::Onto(1))), (y, None)]);
    let store = (0usize..2, 0usize..2, 0usize..2)
        .prop_map(|(x, theirs, y)| [(Write::Track(x), Some(Other::Track(theirs))), (Write::Track(y), None)]);
    let between = prop_oneof![branch, store];
    prop_oneof![
        3 => any(1..6),
        1 => (between, any(0..3)).prop_map(|(first, then)| first.into_iter().chain(then).collect()),
    ]
}

/// Theirs go through the app's git too, on a thread of their own, as a second command of the app's would.
fn meanwhile(theirs: &Path, w: Other, n: &mut usize) {
    *n += 1;
    let n = *n;
    murdock_core::work::run(move || {
        let git = Recording::unkept(Git::open(theirs).unwrap());
        match w {
            Other::Commit => {
                stage(theirs, "t.txt", &format!("{n}\n"));
                git.commit(&format!("t{n}")).unwrap();
            }
            Other::Push => push(theirs, &git, "t"),
            Other::Branch if exists(theirs, "u") => {
                git.delete_branch("u", &git.rev_parse("u").unwrap()).unwrap()
            }
            Other::Branch => git.update_branch("u", &sh(theirs, &["rev-parse", "t"]), "").unwrap(),
            Other::Track(i) if exists(theirs, THEIRS[i]) => toggle(&git, THEIRS[i]),
            Other::Track(_) => {}
            Other::Onto(i) => {
                let out = sh(theirs, &["worktree", "list", "--porcelain"]);
                if exists(theirs, NAMES[i]) && !out.contains(&format!("refs/heads/{}\n", NAMES[i])) {
                    let at = sh(theirs, &["rev-parse", NAMES[i]]);
                    let made = made(theirs, &at, "o.txt", &format!("{n}\n"), &[&at], &format!("onto {n}"));
                    git.update_branch(NAMES[i], &made, &at).unwrap();
                }
            }
        }
    });
}

fn hidden_in(git: &Git) -> Vec<String> {
    Store::load(git).unwrap().dismissed.into_keys().collect()
}

fn records(git: &Git, of: &[&str]) -> Vec<String> {
    let store = Store::load(git).unwrap();
    of.iter().map(|b| format!("{b}: {:?}", store.get(b))).collect()
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn an_undo_puts_everything_back_or_nothing(
        writes in steps(),
        later in any::<bool>(),
        staged in any::<bool>(),
        detached in prop::bool::weighted(0.25),
        cleaned in prop::bool::weighted(0.25),
    ) {
        let (t, work, git) = repo();
        let origin = t.path().join("origin.git");
        sh(&work, &["checkout", "-q", "-b", "a"]);
        commit(&work, "a.txt", "a\n", "a1");
        sh(&work, &["push", "-q", "origin", "a"]);
        sh(&work, &["branch", "b"]);
        let theirs = t.path().join("theirs");
        sh(&work, &["worktree", "add", "-q", "-b", "t", theirs.to_str().unwrap(), "main"]);
        if detached {
            sh(&work, &["checkout", "-q", "--detach"]);
        }
        if staged {
            stage(&work, "s.txt", "staged\n");
        }

        let (start, start_records) = (world(&work, &origin), records(&git, &NAMES));
        let mut n = 0;
        // Where each branch was, here or on origin, when the command first moved it, and whether somebody
        // else has moved one of those since, or the branch the checkout was on, from where that has gone.
        let (mut ours, mut crossed) = (std::collections::BTreeMap::new(), false);
        // The branches that its last write to the store left hidden.
        let mut hidden = Vec::new();
        let (was_on, mut was_on_moved) = (format!("refs/heads/{}", start.2[0]), false);
        journal::recorded(&git, By::Command, "a command", |git| {
            for (w, o) in &writes {
                let was = world(&work, &origin);
                run(&work, git, *w, &mut n);
                let mid = world(&work, &origin);
                if was.0.get(DATA_REF) != mid.0.get(DATA_REF) {
                    hidden = hidden_in(git);
                }
                for r in moved(&was, &mid) {
                    let from = at(&was, &r).cloned();
                    ours.entry(r).or_insert(from);
                }
                if let Some(o) = o {
                    meanwhile(&theirs, *o, &mut n);
                    let by_them = moved(&mid, &world(&work, &origin));
                    crossed |= by_them.iter().any(|r| ours.contains_key(r));
                    was_on_moved |= by_them.contains(&was_on);
                }
            }
        })
        .unwrap();
        let now_hidden = hidden_in(&git);
        crossed |= hidden.iter().any(|b| !now_hidden.contains(b));
        let mid = world(&work, &origin);
        crossed |= was_on_moved && (&mid.2[0], &mid.2[2]) != (&start.2[0], &start.2[2]);
        let journal = Journal::of(&git).unwrap();
        let entry = journal.newest(git.root()).unwrap();
        let Some(Way::Back(undo)) = entry.as_ref().map(|e| e.way.clone()) else {
            prop_assert!(entry.is_some() || held(&work).is_empty(), "held with no record");
            let same = ours.iter().all(|(r, from)| at(&mid, r) == from.as_ref()) && mid.2 == start.2;
            prop_assert!(crossed || same, "no undo offered, yet something moved ({:?})", writes);
            return Ok(());
        };
        // A commit after the write, on a branch it moved: the undo must leave it.
        let changed = undo.changes.iter().find_map(|c| c.name.strip_prefix("refs/heads/").filter(|_| c.after.is_some()).map(String::from));
        let interfered = later && changed.is_some();
        if let (true, Some(b)) = (later, &changed) {
            let was_on = here(&work);
            sh(&work, &["checkout", "-q", b]);
            commit(&work, "later.txt", "later\n", "later");
            sh(&work, &["checkout", "-q", &was_on]);
        }
        if cleaned {
            sh(&work, &["reflog", "expire", "--expire=now", "--expire-unreachable=now", "--all"]);
            sh(&work, &["gc", "-q", "--prune=now"]);
        }
        let mid = world(&work, &origin);
        let (mid_theirs, result) = (records(&git, &THEIRS), journal::undo(&git, entry.as_ref().unwrap()));
        let end = world(&work, &origin);
        if interfered || crossed {
            prop_assert!(result.is_err(), "undid over a later commit ({:?})", writes);
            prop_assert_eq!(end, mid, "a refused undo changed something ({:?})", writes);
            return Ok(());
        }
        prop_assert!(result.is_ok(), "{:?} ({:?})", result, writes);
        prop_assert_eq!(journal.newest(git.root()).unwrap(), None, "said after it was undone");
        if writes.iter().all(|(_, o)| o.is_none()) {
            prop_assert_eq!(end, start, "not everything came back ({:?})", writes);
            return Ok(());
        }
        prop_assert_eq!(&end.2, &start.2, "the checkout did not come back ({:?})", writes);
        prop_assert_eq!(records(&git, &NAMES), start_records, "the store did not come back ({:?})", writes);
        prop_assert_eq!(records(&git, &THEIRS), mid_theirs, "their record went ({:?})", writes);
        for r in moved(&start, &mid).iter().chain(&moved(&mid, &end)) {
            let want = ours.get(r).map_or_else(|| at(&mid, r), Option::as_ref);
            prop_assert_eq!(at(&end, r), want, "{} ({:?})", r, writes);
        }
    }
}

/// Where a branch is, here or on `origin:`.
fn at<'a>(w: &'a World, r: &str) -> Option<&'a String> {
    r.strip_prefix("origin:").map_or_else(|| w.0.get(r), |r| w.1.get(r))
}

/// The branches that are not where they were. The store is read by its records.
fn moved(was: &World, now: &World) -> Vec<String> {
    let names = |w: &World| -> Vec<String> {
        let here = w.0.keys().filter(|r| r.starts_with("refs/heads/")).cloned();
        here.chain(w.1.keys().map(|r| format!("origin:{r}"))).collect()
    };
    let all: BTreeSet<String> = names(was).into_iter().chain(names(now)).collect();
    all.into_iter().filter(|r| at(was, r) != at(now, r)).collect()
}

/// Untracked, then deleted: to undo the first would write down the parent of a branch that is not there.
#[test]
fn an_undo_gives_a_branch_that_is_gone_no_parent() {
    let (_t, work, git) = repo();
    sh(&work, &["branch", "a"]);
    track(&git, "a", "main").unwrap();
    let (_, record) =
        journal::recorded(&git, By::Command, "untrack a", |git| untrack(git, "a").unwrap()).unwrap();
    let host = FakeForge::new(ProviderKind::Bitbucket);
    stack::delete_branch(&git, &host, "a").unwrap();
    let was = sh(&work, &["rev-parse", DATA_REF]);
    let why = journal::undo(&git, &record.entry.unwrap()).unwrap_err().to_string();
    assert_eq!(why, "the stack's own record of it has moved since; nothing was undone");
    assert_eq!(sh(&work, &["rev-parse", DATA_REF]), was);
}

/// The case that looked like a loss (2026-12-17), when the law above took three commands for one.
#[test]
fn staged_work_committed_on_a_branch_then_deleted_comes_back_command_by_command() {
    let (t, work, git) = repo();
    let origin = t.path().join("origin.git");
    stage(&work, "s.txt", "staged\n");
    let mut undos = Vec::new();
    for w in [Write::Create(2), Write::Commit(2), Write::Delete(2)] {
        let (start, before) = (world(&work, &origin), git.tips());
        run(&work, &git, w, &mut 0);
        undos.push((
            start,
            git.written_since(&before, &["main".into()]).unwrap().undo.expect("a branch moved"),
        ));
    }
    for (start, undo) in undos.iter().rev() {
        undo.apply(&git).unwrap();
        assert_eq!(world(&work, &origin), *start);
    }
}

#[derive(Debug, Clone, Copy)]
enum Shared {
    /// A teammate commits on origin's tip of the branch and pushes.
    Theirs(usize),
    Fetch,
    Pull(usize),
    /// Ours, rewritten and forced over whatever is there.
    Force(usize),
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    /// Reference: origin's tips before the write, with the teammate's commits added by hand as
    /// they are pushed. Whatever of theirs origin held just before our own push, or holds now, is
    /// there after the undo.
    #[test]
    fn an_undo_never_takes_a_teammates_commit_off_origin(
        steps in prop::collection::vec(
            prop_oneof![
                (0usize..2).prop_map(Shared::Theirs),
                Just(Shared::Fetch),
                (0usize..2).prop_map(Shared::Pull),
                (0usize..2).prop_map(Shared::Force),
            ],
            1..8,
        ),
    ) {
        let (t, work, git) = repo();
        let origin = t.path().join("origin.git");
        for b in ["a", "b"] {
            sh(&work, &["checkout", "-q", "-b", b, "main"]);
            commit(&work, &format!("{b}.txt"), "1\n", &format!("{b}1"));
            sh(&work, &["push", "-q", "origin", b]);
        }
        let theirs = t.path().join("theirs");
        sh(t.path(), &["clone", "-q", origin.to_str().unwrap(), "theirs"]);

        let before = git.tips();
        // Per branch, the teammate's newest commit nobody has pushed over.
        let mut standing: [Option<String>; 2] = [None, None];
        // And the one our first push since went over, which the undo puts back.
        let mut covered: [Option<String>; 2] = [None, None];
        for (n, s) in steps.iter().enumerate() {
            match *s {
                Shared::Theirs(i) => {
                    sh(&theirs, &["fetch", "-q", "origin"]);
                    sh(&theirs, &["checkout", "-q", "--detach", &format!("origin/{}", NAMES[i])]);
                    commit(&theirs, &format!("t{n}.txt"), "t\n", &format!("t{n}"));
                    sh(&theirs, &["push", "-q", "origin", &format!("HEAD:refs/heads/{}", NAMES[i])]);
                    standing[i] = Some(sh(&theirs, &["rev-parse", "HEAD"]));
                    covered[i] = None;
                }
                Shared::Fetch => {
                    sh(&work, &["fetch", "-q", "origin"]);
                }
                Shared::Pull(i) => {
                    sh(&work, &["fetch", "-q", "origin"]);
                    git.checkout(NAMES[i]).unwrap();
                    let [from, to] = [NAMES[i].to_string(), format!("origin/{}", NAMES[i])]
                        .map(|r| sh(&work, &["rev-parse", &r]));
                    git.move_branches(&[Move { branch: NAMES[i].into(), from, to }]).unwrap();
                }
                Shared::Force(i) => {
                    git.checkout(NAMES[i]).unwrap();
                    let from = sh(&work, &["rev-parse", "HEAD"]);
                    let to = made(&work, "HEAD", "f.txt", &format!("{n}\n"), &["HEAD"], &format!("f{n}"));
                    git.move_branches(&[Move { branch: NAMES[i].into(), from, to }]).unwrap();
                    sh(&work, &["fetch", "-q", "origin"]);
                    push(&work, &git, NAMES[i]);
                    if let Some(c) = standing[i].take() {
                        covered[i] = Some(c);
                    }
                }
            }
        }
        sh(&work, &["fetch", "-q", "origin"]);
        if let Some(undo) = git.written_since(&before, &["main".into()]).unwrap().undo {
            undo.apply(&git).unwrap();
        }
        for i in 0..2 {
            for c in [&standing[i], &covered[i]].into_iter().flatten() {
                let held = sh(&origin, &["branch", "--contains", c, "--format=%(refname:short)"]);
                prop_assert!(held.lines().any(|b| b == NAMES[i]), "{} lost a teammate's commit ({:?})", NAMES[i], steps);
            }
        }
    }
}

/// The files the staging law stages, by what is done to them.
const STAGEABLE: [&str; 6] = ["m.txt", "d.txt", "bin.dat", "n.txt", "mm.txt", "o.txt"];

/// What is in each file, byte for byte; `None` for one that is not there.
fn bytes(work: &Path) -> Vec<Option<Vec<u8>>> {
    STAGEABLE.iter().map(|f| std::fs::read(work.join(f)).ok()).collect()
}

/// The index, path by path: mode and blob.
fn entries(work: &Path, tree: Option<&str>) -> std::collections::BTreeMap<String, String> {
    let listed = match tree {
        Some(t) => sh(work, &["ls-tree", "-r", t]),
        None => sh(work, &["ls-files", "-s"]),
    };
    listed
        .lines()
        .filter_map(|l| {
            let (meta, path) = l.split_once('\t')?;
            let mut w = meta.split(' ');
            let mode = w.next()?;
            // `ls-tree` says the type between the mode and the blob; `ls-files` the stage after it.
            let blob = if tree.is_some() { w.nth(1)? } else { w.next()? };
            Some((path.to_string(), format!("{mode} {blob}")))
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
enum Later {
    /// `o.txt` changed and staged after the write.
    Stage,
    /// A file changed and left unstaged after the write.
    Touch(usize),
}

/// What somebody else does that leaves no undo to make.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Meddle {
    /// Stages `o.txt` between two of the command's gits.
    Between,
    /// Commits on the branch the command left.
    OnTheBranchLeft,
    /// Pushes over what the command pushed, which is seen only once the local half is undone.
    OnOrigin,
}

fn meddle() -> impl Strategy<Value = Option<Meddle>> {
    use Meddle::*;
    prop::option::weighted(0.4, prop::sample::select(vec![Between, OnTheBranchLeft, OnOrigin]))
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 64, ..oracle::config() })]

    #[test]
    fn an_undo_leaves_the_index_and_the_files_as_they_were(
        staged in prop::collection::vec(any::<bool>(), 5),
        create in any::<bool>(),
        put_back in any::<bool>(),
        later in prop::collection::vec(prop_oneof![Just(Later::Stage), (0usize..6).prop_map(Later::Touch)], 0..3),
        meddle in meddle(),
    ) {
        let (t, work, git) = repo();
        let origin = t.path().join("origin.git");
        for (k, v) in [("diff.noprefix", "true"), ("color.ui", "always"), ("core.autocrlf", "false")] {
            sh(&work, &["config", k, v]);
        }
        sh(&work, &["checkout", "-q", "-b", "a"]);
        for (f, b) in [("m.txt", &b"m\n"[..]), ("d.txt", b"d\n"), ("bin.dat", b"\0\x01\x02\0\xff"), ("mm.txt", b"mm\n"), ("o.txt", b"o\n")] {
            std::fs::write(work.join(f), b).unwrap();
        }
        sh(&work, &["add", "-A"]);
        sh(&work, &["commit", "-q", "-m", "files"]);
        let put = |f: &str, b: &[u8]| std::fs::write(work.join(f), b).unwrap();
        if staged[0] {
            put("m.txt", b"m\r\ntrailing  \n\xe9t\xe9\n\n");
            sh(&work, &["add", "m.txt"]);
        }
        if staged[1] {
            sh(&work, &["rm", "-q", "d.txt"]);
        }
        if staged[2] {
            put("bin.dat", b"\0\x09\x09\0\xfe\n");
            sh(&work, &["add", "bin.dat"]);
        }
        if staged[3] {
            put("n.txt", b"new\n");
            sh(&work, &["add", "n.txt"]);
        }
        if staged[4] {
            put("mm.txt", b"mm staged\n");
            sh(&work, &["add", "mm.txt"]);
            put("mm.txt", b"mm staged\nand not\n");
        }
        let start = (sh(&work, &["write-tree"]), bytes(&work));
        let refs = |work: &Path| sh(work, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads"]);
        let start_refs = (refs(&work), sh(&work, &["branch", "--show-current"]));

        let before = git.tips();
        if create {
            git.checkout_new("c").unwrap();
        }
        let between = meddle == Some(Meddle::Between) && create && any_staged(&work);
        if between {
            stage(&work, "o.txt", "theirs\n");
        }
        if any_staged(&work) {
            git.commit("committed").unwrap();
        }
        // A commit that puts what was staged in `m.txt` back as it was.
        let put_back = put_back && staged[0];
        if put_back {
            let [branch, from] = [["branch", "--show-current"], ["rev-parse", "HEAD"]].map(|a| sh(&work, &a));
            let to = made(&work, "HEAD", "m.txt", "m\n", &["HEAD"], "m as it was");
            git.move_branches(&[Move { branch, from, to }]).unwrap();
        }
        let branch = sh(&work, &["branch", "--show-current"]);
        let pushed = meddle == Some(Meddle::OnOrigin) && (create || staged.contains(&true));
        if pushed {
            push(&work, &git, &branch);
        }
        let wrote = git.written_since(&before, &["main".into()]).unwrap();
        prop_assert_eq!(!wrote.stays.is_empty(), between, "{:?}", wrote.stays);
        if between {
            return Ok(());
        }
        let Some(undo) = wrote.undo else {
            prop_assert!(!create && !staged.contains(&true), "no undo offered");
            return Ok(());
        };

        let mut touched = vec![false; STAGEABLE.len()];
        let mut staged_later = false;
        for (n, l) in later.iter().enumerate() {
            match *l {
                Later::Stage => {
                    put("o.txt", format!("o staged later {n}\n").as_bytes());
                    sh(&work, &["add", "o.txt"]);
                    staged_later = true;
                    touched[5] = true;
                }
                Later::Touch(i) => {
                    put(STAGEABLE[i], format!("touched {n}\n").as_bytes());
                    touched[i] = true;
                }
            }
        }
        let left = meddle == Some(Meddle::OnTheBranchLeft) && create;
        for (at, branch) in [(left, (&work, "a")), (pushed, (&origin, &*branch))].into_iter().filter(|m| m.0).map(|m| m.1) {
            let theirs = sh(at, &["commit-tree", &format!("{branch}^{{tree}}"), "-p", branch, "-m", "theirs"]);
            sh(at, &["update-ref", &format!("refs/heads/{branch}"), &theirs]);
        }
        let mid = (refs(&work), sh(&work, &["branch", "--show-current"]), sh(&work, &["write-tree"]), bytes(&work));
        let mid_index = entries(&work, None);

        let result = undo.apply(&git);
        let after = (refs(&work), sh(&work, &["branch", "--show-current"]), sh(&work, &["write-tree"]), bytes(&work));
        let in_the_way = put_back && touched[0] || left || pushed;
        prop_assert_eq!(result.is_err(), in_the_way, "{:?}", result);
        let Ok(said) = result else {
            prop_assert_eq!(after, mid, "a refused undo changed something");
            return Ok(());
        };
        prop_assert_eq!((&after.0, &after.1), (&start_refs.0, &start_refs.1), "the branches did not come back");
        // Staged again: each entry as it was before the write, but for one staged since.
        let mut want = entries(&work, Some(&start.0));
        if staged_later {
            want.insert("o.txt".into(), mid_index["o.txt"].clone());
        }
        prop_assert_eq!(entries(&work, None), want, "the index is not what was staged ({:?})", said);
        if later.is_empty() {
            prop_assert_eq!(&after.2, &start.0, "the index tree differs");
        }
        for (i, f) in STAGEABLE.iter().enumerate() {
            let want = if touched[i] { &mid.3[i] } else { &start.1[i] };
            prop_assert_eq!(&after.3[i], want, "{} is not what it was", f);
        }
    }
}

/// Each write to the host that a stack operation makes: told, it leaves no way back, with what was told and what a person can
/// do; refused, it leaves what there was. `a` is moved besides, so that there is something to take back.
#[test]
fn what_the_host_was_told_is_taken_back_by_hand() {
    type Tell = fn(&dyn Forge) -> anyhow::Result<()>;
    let all: [(&'static str, &str, Tell); 5] = [
        ("update_pr_destination", "retargeted #1 from main to b", |f| {
            f.update_pr_destination(1, "b").map(drop)
        }),
        ("update_pr_text", "changed the text of #1", |f| f.update_pr_text(1, Some("new"), None).map(drop)),
        ("set_draft", "marked #1 a draft", |f| f.set_draft(1, true).map(drop)),
        ("decline", "declined #1", |f| f.decline(1, None).map(drop)),
        ("merge", "merged #1", |f| f.merge(1, &MergeRequest::default()).map(drop)),
    ];
    for (call, says, tell) in all {
        for refused in [false, true] {
            let (_t, work, git) = repo();
            sh(&work, &["branch", "a"]);
            let fake = std::sync::Arc::new(FakeForge::new(ProviderKind::Bitbucket));
            fake.open_as("me", "a", "main");
            if refused {
                fake.refuse_next(call, 1, "403 no");
            }
            let host = Cached::new(fake);
            host.get_pr(1).unwrap();
            let (out, record) = journal::recorded(&git, By::Command, "a command", |git| {
                git.update_branch("b", &sh(&work, &["rev-parse", "a"]), "").unwrap();
                tell(&host)
            })
            .unwrap();
            assert_eq!(out.is_err(), refused, "{call}: {out:?}");
            match record.entry.unwrap().way {
                Way::Back(_) => assert!(refused, "{call} told the host and can still be undone"),
                Way::None(told) => {
                    assert!(!refused, "{call} was refused, and no undo is offered: {told:?}");
                    let [told] = &told[..] else { panic!("{call}: {told:?}") };
                    assert_eq!(
                        told.what,
                        format!(
                            "it {says}{}",
                            if call == "update_pr_destination" { " on the host" } else { "" }
                        )
                    );
                    assert!(!told.by_hand.is_empty(), "{call}");
                }
            }
        }
    }
}

/// What git ignores in a worktree goes with it and no undo has it: the plan names it before, and the
/// undo says after that the worktree is not made again.
#[test]
fn a_worktrees_ignored_files_are_named_before_they_go() {
    let (t, work, git) = repo();
    commit(&work, ".gitignore", "target/\n.env\n", "ignore");
    let tree = t.path().join("tree");
    sh(&work, &["worktree", "add", "-q", "-b", "a", tree.to_str().unwrap()]);
    std::fs::create_dir(tree.join("target")).unwrap();
    std::fs::write(tree.join("target/out"), "built").unwrap();
    std::fs::write(tree.join(".env"), "mine").unwrap();
    let host = FakeForge::new(ProviderKind::Bitbucket);
    let plan = stack::plan::delete(&git, &host, "a").unwrap();
    assert!(plan.notes.iter().any(|n| n.contains(".env, target/")), "{:?}", plan.notes);
    let deleted = |git: &Recording| stack::delete_branch(git, &host, "a");
    let (out, record) = journal::recorded(&git, By::Command, "delete a", deleted).unwrap();
    out.unwrap();
    let Way::Back(undo) = record.entry.unwrap().way else { panic!("no way back") };
    let gone = format!("the worktree at {} is not made again", tree.display());
    assert!(undo.says(&git).iter().any(|l| l.starts_with(&gone)), "{:?}", undo.says(&git));
    undo.apply(&git).unwrap();
    assert!(exists(&work, "a") && !tree.exists());
}

#[test]
fn the_check_sees_a_branch_left_moved() {
    let (t, work, _git) = repo();
    let origin = t.path().join("origin.git");
    let start = world(&work, &origin);
    commit(&work, "x.txt", "x\n", "x");
    assert_ne!(world(&work, &origin), start, "a moved branch reads as a different world");
}

/// A push of `a`, then `b` built on it and pushed: to take only the first back would leave `b` on origin with what
/// `a` lost there. Refused before anything is written, and said to be so before it is pressed.
#[test]
fn an_undo_that_would_put_back_half_a_stack_on_origin_is_refused() {
    let (_t, work, git) = repo();
    let on_origin = || sh(&work, &["ls-remote", "origin"]);
    let commit = |b: &str, on: &str| {
        sh(&work, &["checkout", "-q", "-B", b, on]);
        std::fs::write(work.join(b), "x").unwrap();
        sh(&work, &["add", "."]);
        sh(&work, &["commit", "-q", "-m", &format!("work on {b}")]);
        track(&git, b, on).unwrap();
    };
    let pushed = |b: &str| {
        let (_, record) = journal::recorded(&git, By::Command, "push", |git| push(&work, git, b)).unwrap();
        record.entry.unwrap()
    };
    commit("a", "main");
    let first = pushed("a");
    assert_eq!(journal::overtaken(&git, &first), None);
    std::fs::write(work.join("a"), "edited").unwrap();
    assert_eq!(journal::overtaken(&git, &first), None, "an edit may go again");
    sh(&work, &["checkout", "-q", "."]);
    commit("b", "a");
    assert_eq!(journal::overtaken(&git, &first), None, "b is only here");
    let second = pushed("b");
    let was = on_origin();
    let why = "b on origin is built on what this pushed to a, and only a would go back; nothing was undone";
    assert_eq!(journal::overtaken(&git, &first).as_deref(), Some(why));
    assert_eq!(journal::undo(&git, &first).unwrap_err().to_string(), why);
    assert_eq!(on_origin(), was);
    // From the top down each fits.
    journal::undo(&git, &second).unwrap();
    assert!(journal::overtaken(&git, &second).is_some(), "it was undone");
    journal::undo(&git, &first).unwrap();
    assert!(!on_origin().contains("refs/heads/a"));
}

/// The branches it moves and the commits it goes to are told by their titles.
#[test]
fn an_undo_names_no_commit() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "a"]);
    track(&git, "a", "main").unwrap();
    let mut n = 0;
    let (_, record) = journal::recorded(&git, By::Command, "commit", |git| {
        run(&work, git, Write::Commit(0), &mut n);
        run(&work, git, Write::Push(0), &mut n);
        run(&work, git, Write::Track(0), &mut n);
    })
    .unwrap();
    let said = record.entry.unwrap().says(&git);
    let commit = |w: &str| w.len() >= 7 && w.bytes().all(|b| b.is_ascii_hexdigit());
    let named = said.iter().flat_map(|l| l.split(|c: char| !c.is_alphanumeric())).any(commit);
    assert!(!said.is_empty() && !named, "{said:?}");
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 16, ..oracle::config() })]

    #[test]
    fn an_undo_leaves_no_half_of_a_stack_on_origin(
        branches in prop::collection::vec((any::<prop::sample::Index>(), prop::bool::weighted(0.8), any::<bool>()), 2..=4),
        which in any::<prop::sample::Index>(),
    ) {
        let (_t, work, git) = repo();
        let name = |i: usize| format!("c{i}");
        // What each sits on, none for trunk, and the commands that push, each with its branches.
        let on: Vec<Option<usize>> = branches.iter().enumerate().map(|(i, b)| b.0.index(i + 1).checked_sub(1)).collect();
        let mut pushes: Vec<Vec<usize>> = Vec::new();
        for (i, (_, pushed, joins)) in branches.iter().enumerate() {
            let under = on[i].map_or("main".to_string(), name);
            sh(&work, &["checkout", "-q", "-b", &name(i), &under]);
            commit(&work, &name(i), "x\n", &name(i));
            track(&git, &name(i), &under).unwrap();
            match pushes.last_mut() {
                _ if !pushed => {}
                Some(last) if *joins => last.push(i),
                _ => pushes.push(vec![i]),
            }
        }
        prop_assume!(!pushes.is_empty());
        let mut entries = Vec::new();
        for of in &pushes {
            let push = |git: &Recording| of.iter().for_each(|i| push(&work, git, &name(*i)));
            entries.push(journal::recorded(&git, By::Command, "push", push).unwrap().1.entry.unwrap());
        }
        let at = which.index(pushes.len());
        let built_on = |b: usize| std::iter::successors(on[b], |under| on[*under]).collect::<Vec<_>>();
        let others = pushes.iter().enumerate().filter(|(i, _)| *i != at).flat_map(|(_, of)| of);
        let half = others.clone().any(|b| built_on(*b).iter().any(|under| pushes[at].contains(under)));
        let there = || sh(&work, &["ls-remote", "--heads", "origin"]);
        let was = there();
        prop_assert_eq!(journal::overtaken(&git, &entries[at]).is_some(), half);
        let out = journal::undo(&git, &entries[at]);
        prop_assert_eq!(out.is_err(), half, "{:?}", out);
        match half {
            true => prop_assert_eq!(there(), was),
            false => for (i, _) in branches.iter().enumerate() {
                let stays = others.clone().any(|b| *b == i);
                prop_assert_eq!(there().lines().any(|l| l.ends_with(&format!("refs/heads/{}", name(i)))), stays);
            }
        }
    }
}
