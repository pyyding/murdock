//! Law: the question for exact clicks comes by itself for a repository only while its person said neither yes nor no there,
//! nor no for one that it lies in, and at most twice where nobody answers. "Not now" and a yes that was taken back are a no,
//! kept for every worktree of the clone, and a later yes ends it. A no takes no yes back, and none of this gives one.
//! It does not come in a file whose language has no tool there.
//!
//! Source: decided 2026-12-26: it is asked when code of the repository is first opened; "Not
//! now" never again for that project, ignored asked once more; `docs/code-intelligence.md`, "One yes for a repository".
//! Domain: a clone, one in its checkout and one beside, each from one of two places and made again from either; a worktree of
//! each; yes, no, taking back and leaving it unanswered in any order, in the clone or its worktree; a file of a language
//! whose tool is there, of one whose tool is not, and of none.
//! Held apart: which tool is there, and that nothing is opened to see it (`oracle_intel_own_first.rs`), what a yes lets run
//! (`oracle_intel_asks.rs`), how long it has to be up to count, and where it stands (the window's own tests).
//! Reference: a list of what was said, by folder and place. An answer for a clone ends those for others that were in its folder.
//! Production path: `exact::{is_worth_asking, is_open, allow, not_now, was_asked, take_back, may}`.
//! Prove it rejects: `the_check_sees_a_question_after_a_no`.

mod oracle;
mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use murdock_core::intel::exact;
use proptest::collection::vec;
use proptest::prelude::*;
use support::tool::files_of;
use support::{sh, write_program};

const PLACES: [&str; 2] = ["git@host.example:acme/one.git", "git@host.example:acme/two.git"];
/// The one that lies in the checkout of the first. Its worktree does not.
const INNER: usize = 1;
const FOLDERS: usize = 3;
/// A file of each kind, and whether its tool is there.
const FILES: [(&str, bool); 3] = [("a.py", true), ("a.hs", false), ("notes.txt", false)];

#[derive(Debug, Clone, Copy)]
enum Op {
    /// In this folder there is another clone from now on, from that place.
    Clone(usize, usize),
    Yes(usize, bool),
    NotNow(usize, bool),
    TakeBack(usize, bool),
    /// It was up, and nobody answered.
    LeaveIt(usize, bool),
}

impl Op {
    fn at(self) -> (usize, bool) {
        match self {
            Op::Clone(folder, _) => (folder, false),
            Op::Yes(folder, tree) | Op::NotNow(folder, tree) => (folder, tree),
            Op::TakeBack(folder, tree) | Op::LeaveIt(folder, tree) => (folder, tree),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Said {
    yes: bool,
    no: bool,
    asked: usize,
}

#[derive(Default)]
struct Model {
    places: [usize; FOLDERS],
    said: BTreeMap<(usize, usize), Said>,
}

impl Model {
    /// Its own first, then the one it lies in.
    fn all_at(&self, folder: usize, in_worktree: bool) -> Vec<(usize, usize)> {
        let outer = (folder == INNER && !in_worktree).then_some(0);
        std::iter::once(folder).chain(outer).map(|at| (at, self.places[at])).collect()
    }

    fn of(&self, at: &(usize, usize)) -> Said {
        self.said.get(at).copied().unwrap_or_default()
    }

    fn may(&self, folder: usize, in_worktree: bool) -> bool {
        self.all_at(folder, in_worktree).iter().all(|at| self.of(at).yes)
    }

    fn is_open(&self, folder: usize, in_worktree: bool) -> bool {
        let all = self.all_at(folder, in_worktree);
        !self.may(folder, in_worktree) && !all.iter().any(|at| self.of(at).no) && self.of(&all[0]).asked < 2
    }

    fn hears(&mut self, op: Op) {
        match op {
            Op::Clone(folder, place) => self.places[folder] = place,
            Op::Yes(folder, in_worktree) => {
                self.all_at(folder, in_worktree).iter().for_each(|at| self.answered(*at, true));
            }
            Op::NotNow(folder, _) => {
                let at = (folder, self.places[folder]);
                let has_a_yes = self.of(&at).yes;
                self.of_folder(folder).for_each(|said| said.no = false);
                let said = self.said.entry(at).or_default();
                (said.yes, said.no) = (has_a_yes, true);
            }
            Op::TakeBack(folder, _) => self.answered((folder, self.places[folder]), false),
            Op::LeaveIt(folder, _) => {
                self.said.entry((folder, self.places[folder])).or_default().asked += 1;
            }
        }
    }

    /// What was said of the other clones that were in the folder is over then.
    fn answered(&mut self, at: (usize, usize), yes: bool) {
        self.of_folder(at.0).for_each(|said| (said.yes, said.no) = (false, false));
        let said = self.said.entry(at).or_default();
        (said.yes, said.no) = (yes, !yes);
    }

    fn of_folder(&mut self, folder: usize) -> impl Iterator<Item = &mut Said> {
        self.said.iter_mut().filter(move |(at, _)| at.0 == folder).map(|(_, said)| said)
    }
}

struct Disk(tempfile::TempDir);

impl Disk {
    fn root(&self, folder: usize, in_worktree: bool) -> PathBuf {
        let within = if folder == INNER && !in_worktree { "0/" } else { "" };
        self.0.path().join(format!("{within}{folder}{}", if in_worktree { "-tree" } else { "" }))
    }

    fn clone(&self, folder: usize, place: usize) {
        let (root, tree) = (self.root(folder, false), self.root(folder, true));
        let is_from = |url: &str| std::fs::read_to_string(root.join(".git/config")).unwrap().contains(url);
        match root.is_dir() {
            true if is_from(PLACES[place]) => {}
            true => drop(sh(&root, &["remote", "set-url", "origin", PLACES[place]])),
            false => {
                std::fs::create_dir(&root).unwrap();
                sh(&root, &["init", "-q", "-b", "main"]);
                sh(&root, &["remote", "add", "origin", PLACES[place]]);
                files_of(&root, &FILES.map(|(name, _)| (name, "one\n")));
                sh(&root, &["add", "-A"]);
                sh(&root, &["-c", "user.name=T", "-c", "user.email=t@example.com", "commit", "-qm", "x"]);
                sh(&root, &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()]);
            }
        }
    }

    fn hears(&self, op: Op) -> anyhow::Result<()> {
        match op {
            Op::Clone(folder, place) => self.clone(folder, place),
            Op::Yes(folder, tree) => drop(support::allow(&self.root(folder, tree))?),
            Op::NotNow(folder, tree) => exact::not_now(&self.root(folder, tree))?,
            Op::TakeBack(folder, tree) => {
                exact::take_back(&exact::repository_of(&self.root(folder, tree)).unwrap())?
            }
            Op::LeaveIt(folder, tree) => exact::was_asked(&self.root(folder, tree))?,
        }
        Ok(())
    }
}

/// What is seen of one checkout: whether tools may run, whether the question may come, and in which of the files it does.
type Seen = (bool, bool, Option<[bool; FILES.len()]>);

fn check(model: &Model, folder: usize, in_worktree: bool, seen: Seen) -> Result<(), String> {
    let is_open = model.is_open(folder, in_worktree);
    let in_files = seen.2.map(|_| FILES.map(|(_, has_a_tool)| is_open && has_a_tool));
    let right = (model.may(folder, in_worktree), is_open, in_files);
    match seen == right {
        true => Ok(()),
        false => Err(format!("folder {folder}, worktree {in_worktree}: {seen:?}, and not {right:?}")),
    }
}

fn run(disk: &Disk, home: &Path, ops: &[Op]) -> Result<(), String> {
    let mut model = Model::default();
    (0..FOLDERS).for_each(|folder| disk.clone(folder, 0));
    let _ = std::fs::remove_dir_all(home.join(".config"));
    let _ = std::fs::remove_dir_all(home.join(".cache"));
    for op in std::iter::once(None).chain(ops.iter().copied().map(Some)) {
        if let Some(op) = op {
            disk.hears(op).map_err(|e| format!("{op:?}: {e:#}"))?;
            model.hears(op);
        }
        for (folder, tree) in (0..FOLDERS).flat_map(|folder| [(folder, false), (folder, true)]) {
            let root = disk.root(folder, tree);
            // The files are looked at where something was said.
            let is_there = op.is_none_or(|op| op.at() == (folder, tree));
            let in_files = is_there.then(|| FILES.map(|(name, _)| exact::is_worth_asking(&root, name)));
            let seen = (exact::may(&root), exact::is_open(&root), in_files);
            check(&model, folder, tree, seen).map_err(|e| format!("after {op:?}: {e}"))?;
        }
    }
    Ok(())
}

fn op() -> impl Strategy<Value = Op> {
    let at = || (0..FOLDERS, any::<bool>());
    prop_oneof![
        1 => (0..FOLDERS, 0..PLACES.len()).prop_map(|(folder, place)| Op::Clone(folder, place)),
        2 => at().prop_map(|(folder, tree)| Op::Yes(folder, tree)),
        2 => at().prop_map(|(folder, tree)| Op::NotNow(folder, tree)),
        1 => at().prop_map(|(folder, tree)| Op::TakeBack(folder, tree)),
        3 => at().prop_map(|(folder, tree)| Op::LeaveIt(folder, tree)),
    ]
}

/// One test, as it has a home of its own.
#[test]
fn it_comes_only_until_it_is_answered_and_twice_at_most() {
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    // It would fail the law if it ran: nothing here lets it.
    write_program(&bin.join("ty"), &format!("#!/bin/sh\n: > '{}/ran'\n", home.path().display()));
    // SAFETY: nothing else runs in this process yet.
    unsafe {
        std::env::set_var("SHELL", "/bin/sh");
        std::env::set_var("HOME", home.path());
        std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
    }
    let disk = Disk(tempfile::tempdir().unwrap());
    let config = ProptestConfig { cases: oracle::config().cases / 8, ..oracle::config() };
    let mut runner = proptest::test_runner::TestRunner::new(config);
    let done =
        runner.run(&vec(op(), 1..12), |ops| run(&disk, home.path(), &ops).map_err(TestCaseError::fail));
    if let Err(e) = done {
        panic!("{e}");
    }
    assert!(!home.path().join("ran").exists(), "a look started it");
}

#[test]
fn the_check_sees_a_question_after_a_no() {
    let mut model = Model::default();
    let up = (false, true, Some([true, false, false]));
    assert!(check(&model, 0, false, up).is_ok());
    assert!(
        check(&model, 0, false, (false, true, Some([true, true, false]))).is_err(),
        "a yes gets nothing there"
    );
    model.hears(Op::NotNow(0, true));
    assert!(check(&model, 0, false, up).is_err(), "they had said no in its worktree");
    assert!(check(&model, INNER, false, up).is_err() && check(&model, INNER, true, up).is_ok());
    model.hears(Op::LeaveIt(2, false));
    assert!(check(&model, 2, false, up).is_ok(), "once more");
    model.hears(Op::LeaveIt(2, false));
    assert!(check(&model, 2, false, up).is_err(), "a third time");
}

#[test]
fn the_short_words_keep_what_the_yes_gives_away() {
    for around in [vec![], vec!["shop".to_string()]] {
        let says = exact::asks_in_short("This", &around);
        for part in [
            "run the project’s code",
            "later pull requests",
            "may download a tool",
            "Only for projects you trust",
        ] {
            assert!(says.contains(part), "{says}");
        }
        assert!(around.iter().all(|name| says.contains(name)), "{says}");
        let all = [says, exact::asks("This.", &around, None), exact::asks_where_on("This")];
        assert!(all.iter().all(|says| says.contains("write files into the project")), "{all:?}");
    }
}
