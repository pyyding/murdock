//! Law, stop anywhere: a command or an undo that is killed, or has a write fail, before any step of it leaves
//! nothing lost and nothing unsaid. Every tip the person had is reachable from a ref, what moved is in a
//! record the next command is told of, and undoing that, over again where the undo was cut off too, gives back
//! what was there before.
//!
//! Law, staged since: what a person stages between the cut and the undo is as they left it after that, in the index
//! and in the folder, whether the undo went through or was refused. One that is refused changed nothing, and one where
//! nothing it moves was staged is not. What was staged is no sign that a command did something.
//!
//! Law, one checkout a branch: no command, from either checkout, and no undo of it ends with a branch checked out
//! in two places, where a commit in one would take back what was committed in the other.
//!
//! Law, two at once: a command started while another runs ends as if it had been started after it.
//!
//! Law, a read writes nothing: `list`, `cut_off` and `named` leave every file under `.git` as it was, whatever
//! was cut off, and what they name is what the undo then takes. So a reader beside a command changes nothing of
//! it: each index in its record is one its own checkout had.
//!
//! Law, a spoiled journal: a record file cut short at any byte, written by another version, or gone is never
//! read as nothing. Every ID said before is still listed, a new one is none of them, the refs that hold commits
//! stay, and the other records still take back what they did.
//!
//! Law, a power cut: the lines of a record do not wait for the disk, so they may be cut at any byte or be zeros, and
//! what git did may be lost beside them. Undoing it then gives back all there was or changes nothing, its ID is not
//! given again, the next command and its undo work, and so do a fetch and git's own clean-up.
//!
//! Law, not begun: a command that a power cut stopped before its first step is not listed, whatever is left of its
//! record.
//!
//! Law, one session: an undo that was cut off and is run again since the computer started does the same, whether its
//! command ran before that start or after it: a branch that the person or another command moved meanwhile stays.
//!
//! Law, hooks: an undo of a commit changes no file, whatever the person's hooks staged, wrote or moved; the index
//! is what it was before the command; or it is refused and changes nothing.
//!
//! Source: round 7 of the reading of this code (2026-12-18); `stacking-model.md` 30.
//! Domain: any command of the stack over a trunk that moved, three branches on each other, one that merged, one
//! origin is ahead of and a worktree on any of them; files staged, edited and untracked; any step of either.
//! Reference: plain git over the repository, its worktree and its origin, before and after.
//! Production path: `journal::recorded` around the operations of `stack`, and `journal::undo`.

mod oracle;
mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::Result;
use murdock_core::brand::{DATA_REF, ID, UNDO_REFS};
use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::git::Git;
use murdock_core::git::fault::{self, Fate};
use murdock_core::git::journal::{self, By, Entry, Journal, Recording, State, Way};
use murdock_core::review::edit::{Pick, delete_patch};
use murdock_core::stack::{self, Store};
use proptest::prelude::*;
use support::*;

const NAMES: [&str; 5] = ["a", "b", "c", "m", "p"];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Cmd {
    Restack(usize),
    Create,
    Delete(usize),
    Rename(usize),
    Untrack(usize),
    Push(usize),
    Pull,
    CleanUp,
    Fold(usize),
    Switch(usize),
    Trunk,
    Sync,
    Track(usize),
    /// The first line of each file that the last commit changed is taken out of it.
    Strike,
}

fn cmd() -> impl Strategy<Value = Cmd> {
    let i = 0usize..5;
    prop_oneof![
        3 => (0usize..3).prop_map(Cmd::Restack),
        2 => Just(Cmd::Create),
        2 => i.clone().prop_map(Cmd::Delete),
        2 => i.clone().prop_map(Cmd::Rename),
        1 => i.clone().prop_map(Cmd::Untrack),
        3 => i.clone().prop_map(Cmd::Push),
        2 => Just(Cmd::Pull),
        1 => Just(Cmd::CleanUp),
        2 => (1usize..3).prop_map(Cmd::Fold),
        2 => i.prop_map(Cmd::Switch),
        1 => Just(Cmd::Trunk),
        1 => Just(Cmd::Sync),
    ]
}

/// With those that only the law of one checkout asks for.
fn any_cmd() -> impl Strategy<Value = Cmd> {
    prop_oneof![
        12 => cmd(),
        6 => (1usize..3).prop_map(Cmd::Fold),
        1 => (0usize..5).prop_map(Cmd::Track),
    ]
}

fn act(git: &Recording, c: Cmd) -> Result<()> {
    let host = FakeForge::new(ProviderKind::Bitbucket);
    match c {
        Cmd::Restack(i) => restack(git, NAMES[i]).map(drop),
        Cmd::Create => {
            let staged = git.staged_files()? > 0;
            stack::hop::create(git, "n", staged.then_some("made")).map(drop)
        }
        Cmd::Delete(i) => deletes_here(git, &host, NAMES[i]).map(drop),
        Cmd::Rename(i) => {
            let plan = stack::rename::plan(git, None, NAMES[i], "r")?;
            stack::rename::run(git, None, &plan, false).map(drop)
        }
        Cmd::Untrack(i) => stack::untrack(git, NAMES[i]),
        Cmd::Push(i) => push_branch(git, NAMES[i]).map(drop),
        Cmd::Pull => stack::pull_remote(git, "p").map(drop),
        Cmd::CleanUp => stack::clean_up(git, &host, &["m".into(), "c".into()]).map(drop),
        Cmd::Fold(i) => {
            let plan = stack::fold::plan(git, &host, NAMES[i])?;
            stack::fold::run(git, &host, &plan, None).map(drop)
        }
        Cmd::Switch(i) => stack::hop::go(git, NAMES[i]),
        Cmd::Trunk => stack::pull_trunk(git, "main"),
        Cmd::Sync => stack::sync(git, &host).map(drop),
        Cmd::Track(i) => stack::track(git, NAMES[i], "main").map(drop),
        Cmd::Strike => {
            let diff = git.diff_range("HEAD~1", "HEAD")?;
            let picks: Vec<Pick> =
                diff.files.iter().map(|f| Pick { path: f.path.clone(), new_no: 1 }).collect();
            amend_here(git, &delete_patch(&diff, &picks)?).map(drop)
        }
    }
}

fn recorded(at: &Path, c: Cmd) -> Result<()> {
    journal::recorded(&Git::open(at)?, By::Command, format!("{c:?}"), |git| act(git, c))?.0
}

/// Where the person is, what they have not committed, and what the worktree beside it has checked out.
#[derive(Debug, Clone)]
struct At {
    on: usize,
    staged: bool,
    edited: bool,
    loose: bool,
    beside: usize,
}

fn at() -> impl Strategy<Value = At> {
    let tidy = || prop::bool::weighted(0.2);
    (0usize..6, tidy(), tidy(), tidy(), 0usize..6).prop_map(|(on, staged, edited, loose, beside)| At {
        on,
        staged,
        edited,
        loose,
        beside,
    })
}

fn copy_under(from: &Path, to: &Path) {
    let all = format!("{}/.", from.display());
    let mut cp = Command::new("cp");
    cp.arg("-a");
    if cfg!(target_os = "linux") {
        cp.arg("--reflink=auto");
    }
    assert!(cp.arg(&all).arg(to).status().unwrap().success());
}

struct World {
    tmp: tempfile::TempDir,
    work: PathBuf,
    beside: PathBuf,
}

fn name(i: usize) -> &'static str {
    NAMES.get(i).copied().unwrap_or("main")
}

impl World {
    fn new(at: &At) -> Self {
        static MADE: Made = Made::new();
        let (tmp, work, _) = MADE.repo(|work, git| {
            for (b, on) in [("a", "main"), ("b", "a"), ("c", "b"), ("m", "main"), ("p", "main")] {
                sh(work, &["checkout", "-q", "-b", b, on]);
                commit(work, &format!("{b}.txt"), &format!("{b}\n"), &format!("{b}: one"));
                stack::track(git, b, on).unwrap();
            }
            sh(work, &["push", "-q", "-u", "origin", "a", "b", "p"]);
            sh(work, &["checkout", "-q", "-b", "theirs", "p"]);
            commit(work, "theirs.txt", "theirs\n", "p: theirs");
            sh(work, &["push", "-q", "origin", "theirs:p"]);
            // `b` is behind its parent, as `a` is behind trunk.
            sh(work, &["checkout", "-q", "a"]);
            commit(work, "a2.txt", "a2\n", "a: two");
            sh(work, &["checkout", "-q", "main"]);
            sh(work, &["branch", "-q", "-D", "theirs"]);
            commit(work, "shared.txt", "shared\n", "main: two");
            sh(work, &["merge", "-q", "--no-ff", "-m", "main: m merged", "m"]);
            sh(work, &["push", "-q", "origin", "main"]);
            sh(work, &["reset", "-q", "--hard", "HEAD~1"]);
            sh(work, &["fetch", "-q", "origin"]);
            // What a person kept of `p` since, so that a pull replays it.
            sh(work, &["checkout", "-q", "p"]);
            commit(work, "p2.txt", "mine\n", "p: mine");
            sh(work, &["checkout", "-q", "main"]);
        });
        let w = World { beside: tmp.path().join("beside"), tmp, work };
        if at.on < 5 {
            sh(&w.work, &["checkout", "-q", name(at.on)]);
        }
        if at.beside != at.on {
            sh(&w.work, &["worktree", "add", "-q", w.beside.to_str().unwrap(), name(at.beside)]);
        }
        if at.staged {
            stage(&w.work, "staged.txt", "staged\n");
        }
        if at.edited {
            std::fs::write(w.work.join("a.txt"), "one\nedited\n").unwrap();
        }
        if at.loose {
            std::fs::write(w.work.join("loose.txt"), "loose\n").unwrap();
        }
        w
    }

    /// A copy of all of it, and all of it back where it was: a record knows a checkout by its path.
    fn kept(&self) -> tempfile::TempDir {
        let kept = tempfile::tempdir().unwrap();
        copy_under(self.tmp.path(), kept.path());
        kept
    }

    fn again(&self, kept: &tempfile::TempDir) {
        for part in std::fs::read_dir(self.tmp.path()).unwrap() {
            std::fs::remove_dir_all(part.unwrap().path()).unwrap();
        }
        copy_under(kept.path(), self.tmp.path());
        for dir in [&self.work, &self.beside].into_iter().filter(|d| d.exists()) {
            // The index knows each file by its inode and times, which are new.
            Command::new("git").current_dir(dir).args(["update-index", "-q", "--refresh"]).output().unwrap();
        }
    }

    fn git(&self) -> Git {
        Git::open(&self.work).unwrap()
    }

    /// Everything a person would miss, as plain git says it.
    fn look(&self) -> BTreeMap<String, String> {
        let mut all = BTreeMap::new();
        let mut refs = |of: &str, at: &Path, under: &str| {
            for l in sh(at, &["for-each-ref", "--format=%(refname) %(objectname)", under]).lines() {
                let (name, tip) = l.split_once(' ').unwrap();
                all.insert(format!("{of} {name}"), tip.to_string());
            }
        };
        refs("here", &self.work, "refs/heads");
        refs("seen", &self.work, "refs/remotes");
        refs("origin", &self.tmp.path().join("origin.git"), "refs/heads");
        for dir in [&self.work, &self.beside].into_iter().filter(|d| d.exists()) {
            let at = dir.file_name().unwrap().to_str().unwrap();
            for of in [
                &["symbolic-ref", "HEAD"][..],
                &["write-tree"],
                &["status", "--porcelain"],
                &["diff"],
                &["stash", "list"],
            ] {
                all.insert(format!("{at} {}", of[0]), sh(dir, of));
            }
        }
        let store = Store::load(&self.git()).unwrap();
        for (b, t) in &store.branches {
            // Where a refresh found it on origin is nobody's act, and no undo takes that back.
            let acts = murdock_core::stack::Tracked { seen: Vec::new(), ..t.clone() };
            all.insert(format!("store {b}"), format!("{acts:?}"));
        }
        all
    }

    /// The same, without what comes out another way each time: a commit by what it holds, not by its time.
    fn gist(&self) -> BTreeMap<String, String> {
        let origin = self.tmp.path().join("origin.git");
        let said = |at: &Path, tip: &str| sh(at, &["log", "-6", "--format=%s %T", tip]);
        let mut all = self.look();
        all.retain(|name, _| !name.starts_with("store "));
        for (name, tip) in &mut all {
            if name.starts_with("here ") || name.starts_with("seen ") {
                *tip = said(&self.work, tip);
            } else if name.starts_with("origin ") {
                *tip = said(&origin, tip);
            }
        }
        for (b, t) in &Store::load(&self.git()).unwrap().branches {
            all.insert(format!("store {b}"), format!("{} {}", t.parent, said(&self.work, &t.base)));
        }
        all
    }

    /// The commits a person could get at, none of which a command may lose.
    fn tips(&self) -> Vec<String> {
        let out = sh(&self.work, &["for-each-ref", "--format=%(objectname)", "refs/heads", "refs/remotes"]);
        out.lines().map(String::from).collect()
    }

    /// The branch that both checkouts are on.
    fn on_both(&self) -> Option<String> {
        let on = |dir: &Path| Git::open(dir).ok()?.current_branch().ok();
        on(&self.work).filter(|b| on(&self.beside).as_ref() == Some(b))
    }

    fn lost<'a>(&self, tips: &'a [String]) -> Option<&'a String> {
        tips.iter().find(|t| sh(&self.work, &["for-each-ref", "--contains", t, "--count=1"]).is_empty())
    }

    /// Files this app makes for itself and takes away again.
    fn litter(&self) -> Vec<String> {
        let names =
            |dir: PathBuf| std::fs::read_dir(dir).into_iter().flatten().map(|e| e.unwrap().file_name());
        let git = self.work.join(".git");
        names(git.clone())
            .chain(names(git.join("murdock")))
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| n.starts_with("index") && n != "index" || n.ends_with(".tmp"))
            .collect()
    }
}

fn newest(git: &Git) -> Option<Entry> {
    Journal::of(git).unwrap().newest(git.root()).unwrap()
}

/// What the next start of the command or the window says was cut off.
fn cut_off(git: &Git) -> Option<Entry> {
    Journal::of(git).unwrap().cut_off().unwrap().into_iter().rfind(|e| e.root == git.root())
}

fn listed(git: &Git) -> Vec<Entry> {
    Journal::of(git).unwrap().list().unwrap()
}

fn record_files(git: &Git) -> Vec<PathBuf> {
    let dir = git.git_common_dir().join("murdock/undo");
    let mut all: Vec<PathBuf> =
        std::fs::read_dir(dir).into_iter().flatten().map(|e| e.unwrap().path()).collect();
    all.sort();
    all
}

/// What stops a step: the app is killed before it, or with git halfway through the files it writes, or it fails,
/// and every later write to the record with it.
#[derive(Debug, Clone, Copy)]
struct Cut {
    /// Of the kinds of step there are, and of those of that kind: most are writes to the record.
    kind: prop::sample::Index,
    nth: prop::sample::Index,
    fails: bool,
    /// Of the files git was to write.
    written: prop::sample::Index,
}

fn cut() -> impl Strategy<Value = Cut> {
    let of = any::<prop::sample::Index>;
    (of(), of(), prop::bool::weighted(0.35), of()).prop_map(|(kind, nth, fails, written)| Cut {
        kind,
        nth,
        fails,
        written,
    })
}

impl Cut {
    fn among(&self, steps: &[String]) -> usize {
        let mut kinds: Vec<&String> = steps.iter().collect();
        kinds.sort();
        kinds.dedup();
        let kind = kinds[self.kind.index(kinds.len())];
        let like: Vec<usize> = (0..steps.len()).filter(|n| steps[*n] == *kind).collect();
        like[self.nth.index(like.len())]
    }
}

/// Runs it whole, and says of what kind each step was: the git command, or the record.
fn steps_of<T>(work: impl FnOnce() -> T) -> (T, Vec<String>) {
    let steps = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let all = steps.clone();
    let note = move |what: &str| {
        let plain = |w: &&str| !w.starts_with('-') && !w.contains(['/', '=']) && *w != "git";
        all.borrow_mut().push(what.split(' ').find(plain).unwrap_or_default().to_string());
        Fate::Go
    };
    let out = fault::during(note, work).unwrap();
    (out, steps.take())
}

/// The files as a git of these words leaves them when it is killed: its index is written last, and the last
/// file it had begun is empty.
fn write_some(words: &str, written: prop::sample::Index) {
    let words: Vec<&str> = words.split(' ').collect();
    let (dir, from, to) = match words[..] {
        ["git", "-C", dir, "read-tree", "-m", "-u", from, to] => (dir, from.to_string(), to),
        ["git", "-C", dir, "checkout", "--quiet", "--detach", to]
        | ["git", "-C", dir, "checkout", "--quiet", to, "--"]
        | ["git", "-C", dir, "merge", "--ff-only", "-q", to] => (dir, "HEAD".to_string(), to),
        _ => return,
    };
    let dir = Path::new(dir);
    let names = sh(dir, &["diff", "--name-only", "--no-renames", &from, to, "--"]);
    let names: Vec<&str> = names.lines().collect();
    let mine = |n: &&str| {
        let of = |args: &[&str]| !sh(dir, &[args, &["--", n]].concat()).is_empty();
        of(&["diff", "--name-only"]) || of(&["ls-files", "--others"])
    };
    if names.is_empty() || names.iter().any(mine) {
        return;
    }
    let some = &names[..=written.index(names.len())];
    for (n, name) in some.iter().enumerate() {
        let at = dir.join(name);
        match sh(dir, &["ls-tree", "--name-only", to, "--", name]).is_empty() {
            true => std::fs::remove_file(at).unwrap(),
            false if n + 1 == some.len() => std::fs::write(at, "").unwrap(),
            false => std::fs::write(at, sh(dir, &["show", &format!("{to}:{name}")]) + "\n").unwrap(),
        }
    }
}

/// `None` where it was killed.
fn cut_at<T>(at: usize, cut: Cut, work: impl FnOnce() -> T) -> Option<T> {
    let mut n = 0;
    let mut full = false;
    let fate = move |what: &str| {
        n += 1;
        match n == at + 1 {
            true if cut.fails => {
                full = what == "record";
                Fate::Fail
            }
            true => {
                write_some(what, cut.written);
                Fate::Stop
            }
            false if full && what == "record" => Fate::Fail,
            false => Fate::Go,
        }
    };
    fault::during(fate, work)
}

fn differ(a: &BTreeMap<String, String>, b: &BTreeMap<String, String>) -> Vec<String> {
    let names: std::collections::BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    names
        .into_iter()
        .filter(|n| a.get(*n) != b.get(*n))
        .map(|n| format!("{n}: {:?} / {:?}", a.get(n), b.get(n)))
        .collect()
}

/// Undoes it to the end, however often that is stopped on the way, and looks whether all is as it was.
fn undone(
    w: &World,
    entry: &Entry,
    start: &BTreeMap<String, String>,
    tips: &[String],
    undos: &[(usize, Cut)],
) -> Result<(), TestCaseError> {
    for (at, cut) in undos {
        let before = w.look();
        match cut_at(*at, *cut, || journal::undo(&w.git(), entry)) {
            Some(Ok(_)) => break,
            Some(Err(e)) => {
                let said = format!("{e:#}");
                let half = w.look() != before;
                prop_assert!(!half || said.contains(&entry.id()), "half undone, and it says {}", said);
            }
            None => {}
        }
        prop_assert_eq!(w.lost(tips), None, "a commit nothing reaches after an undo");
    }
    if let Some(entry) = newest(&w.git()).filter(|e| e.id() == entry.id()) {
        let out = journal::undo(&w.git(), &entry);
        prop_assert!(out.is_ok(), "{:?}", out);
    }
    let (mut start, end) = (start.clone(), w.look());
    if !w.beside.exists() && start.contains_key("beside status") {
        // The one thing it says it does not do.
        prop_assert!(
            entry.says(&w.git()).iter().any(|l| l.contains("is not made again")),
            "{:?}",
            entry.says(&w.git())
        );
        start.retain(|name, _| !name.starts_with("beside "));
    }
    prop_assert!(end == start, "not what it was: {:#?}", differ(&start, &end));
    prop_assert!(w.litter().is_empty(), "{:?}", w.litter());
    Ok(())
}

fn stop_a_command(at: At, c: Cmd, cuts: Vec<Cut>) -> Result<(), TestCaseError> {
    let w = World::new(&at);
    let (start, tips, kept) = (w.look(), w.tips(), w.kept());
    let (_, steps) = steps_of(|| recorded(&w.work, c));
    for cut in cuts.iter().filter(|_| !steps.is_empty()) {
        w.again(&kept);
        let out = cut_at(cut.among(&steps), *cut, || recorded(&w.work, c));
        prop_assert_eq!(w.lost(&tips), None, "a commit nothing reaches ({:?})", out);
        prop_assert!(w.litter().is_empty(), "{:?}", w.litter());
        let named = match out {
            // Killed once its end was written down, it is whole.
            None => cut_off(&w.git()).or_else(|| newest(&w.git()).filter(|e| e.state == State::Done)),
            Some(_) => newest(&w.git()),
        };
        let Some(entry) = named else {
            let moved = differ(&start, &w.look());
            prop_assert!(moved.is_empty(), "no record of {:#?} ({:?})", moved, out);
            continue;
        };
        if matches!(entry.way, Way::Back(_)) {
            undone(&w, &entry, &start, &tips, &[])?;
        }
    }
    Ok(())
}

fn stop_an_undo(at: At, c: Cmd, cuts: Vec<(Cut, Cut)>) -> Result<(), TestCaseError> {
    let w = World::new(&at);
    let (start, tips) = (w.look(), w.tips());
    recorded(&w.work, c).ok();
    let Some(entry) = newest(&w.git()).filter(|e| matches!(e.way, Way::Back(_))) else { return Ok(()) };
    let kept = w.kept();
    let (out, steps) = steps_of(|| journal::undo(&w.git(), &entry));
    prop_assert!(out.is_ok(), "{:?}", out);
    for (first, second) in &cuts {
        w.again(&kept);
        let cuts = [(first.among(&steps), *first), (second.among(&steps), *second)];
        undone(&w, &entry, &start, &tips, &cuts)?;
    }
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 24, ..oracle::config() })]

    #[test]
    fn a_command_stopped_anywhere_is_named_and_put_back(
        at in at(), c in cmd(), cuts in prop::collection::vec(cut(), 3),
    ) {
        stop_a_command(at, c, cuts)?;
    }

    #[test]
    fn an_undo_stopped_anywhere_is_finished_by_itself_run_again(
        at in at(), c in cmd(), cuts in prop::collection::vec((cut(), cut()), 3),
    ) {
        stop_an_undo(at, c, cuts)?;
    }
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 24, ..oracle::config() })]

    #[test]
    fn one_started_while_another_runs_comes_after_it(
        at in at(), one in cmd(), other in prop::option::weighted(0.7, cmd()), when in 0usize..12, from_beside in any::<bool>(),
    ) {
        let undo_newest = |dir: &Path| -> Result<()> {
            let git = Git::open(dir)?;
            let _lock = journal::lock(git.git_common_dir(), "undo")?;
            let newest = Journal::of(&git)?.newest(git.root())?;
            journal::undo(&git, &newest.ok_or_else(|| anyhow::anyhow!("nothing to undo"))?).map(drop)
        };
        let run = move |dir: &Path, c: Option<Cmd>| match c {
            Some(c) => recorded(dir, c).is_ok(),
            None => undo_newest(dir).is_ok(),
        };
        let from = |w: &World| if from_beside && w.beside.exists() { w.beside.clone() } else { w.work.clone() };
        let apart = World::new(&at);
        let dir = from(&apart);
        let want = (run(&apart.work, Some(one)), run(&dir, other), apart.gist());

        let w = World::new(&at);
        let dir = from(&w);
        let (at_once, second) = (dir.clone(), std::rc::Rc::new(std::cell::RefCell::new(None)));
        let (started, mut n) = (second.clone(), 0);
        let fate = move |_: &str| {
            if n == when {
                let (dir, (said, hear)) = (at_once.clone(), std::sync::mpsc::channel());
                let both = murdock_core::work::spawn("test", move || {
                    let ok = run(&dir, other);
                    said.send(()).ok();
                    ok
                });
                hear.recv_timeout(std::time::Duration::from_millis(60)).ok();
                *started.borrow_mut() = Some(both);
            }
            n += 1;
            Fate::Go
        };
        let first = fault::during(fate, || recorded(&w.work, one)).unwrap().is_ok();
        let started = second.take();
        let second = match started {
            Some(second) => second.join().unwrap(),
            None => run(&dir, other),
        };
        let end = w.gist();
        prop_assert_eq!((first, second), (want.0, want.1));
        prop_assert!(end == want.2, "not one after the other: {:#?}", differ(&want.2, &end));
    }
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 100, ..oracle::config() })]

    #[test]
    fn no_command_leaves_a_branch_checked_out_twice(
        at in at(), next_to in prop::bool::weighted(0.75), c in any_cmd(), own in any::<bool>(),
        from_beside in prop::bool::weighted(0.3),
    ) {
        // The one that is checked out, as the command line folds it.
        let c = match c {
            Cmd::Fold(_) if own && [1, 2].contains(&at.on) => Cmd::Fold(at.on),
            c => c,
        };
        // Often on what a fold, a delete or a clean-up would go on to.
        let beside = if next_to { [5, 0, 1, 5, 5, 0][at.on] } else { at.beside };
        let w = World::new(&At { beside, ..at });
        prop_assume!(w.beside.exists());
        let from = if from_beside { &w.beside } else { &w.work };
        let out = recorded(from, c);
        prop_assert_eq!(w.on_both(), None, "after it: {:?}", out);
        if !from.exists() {
            return Ok(());
        }
        if let Some(entry) = newest(&Git::open(from).unwrap()).filter(|e| matches!(e.way, Way::Back(_))) {
            let out = journal::undo(&Git::open(from).unwrap(), &entry);
            prop_assert_eq!(w.on_both(), None, "after its undo: {:?}", out);
        }
    }
}

/// Every file under a folder with what is in it, and when each folder last changed: that a file came and went.
fn files_under(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let (mut all, mut left) = (BTreeMap::new(), vec![dir.to_path_buf()]);
    while let Some(dir) = left.pop() {
        let changed = std::fs::metadata(&dir).unwrap().modified().unwrap();
        all.insert(dir.clone(), format!("{changed:?}").into_bytes());
        for at in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
            match at.is_dir() {
                true => left.push(at),
                false => drop(all.insert(at.clone(), std::fs::read(&at).unwrap())),
            }
        }
    }
    all
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 24, ..oracle::config() })]

    #[test]
    fn a_read_writes_nothing(at in at(), c in cmd(), cut in cut()) {
        let w = World::new(&at);
        let kept = w.kept();
        let (_, steps) = steps_of(|| recorded(&w.work, c));
        prop_assume!(!steps.is_empty());
        w.again(&kept);
        cut_at(cut.among(&steps), cut, || recorded(&w.work, c));
        let before = files_under(&w.work.join(".git"));
        let journal = Journal::of(&w.git()).unwrap();
        let (listed, named) = (journal.list().unwrap(), journal.cut_off().unwrap());
        for e in &listed {
            let named = journal.named(&e.id()).unwrap();
            prop_assert_eq!(named.as_ref(), Some(e));
        }
        let after = files_under(&w.work.join(".git"));
        let wrote: Vec<_> = after.iter().filter(|(at, is)| before.get(*at) != Some(is)).map(|(at, _)| at).collect();
        prop_assert!(wrote.is_empty() && after.len() == before.len(), "a read wrote {:?}", wrote);
        // Read again with the repository to itself, it is the same one.
        let _lock = journal::lock(w.git().git_common_dir(), "a test").unwrap();
        for e in &named {
            let again = journal.named(&e.id()).unwrap();
            prop_assert_eq!(again.as_ref().map(|a| (a.state, a.says(&w.git()))), Some((e.state, e.says(&w.git()))));
        }
    }

    #[test]
    fn a_reader_beside_a_command_leaves_its_record_alone(at in at(), c in cmd()) {
        let w = World::new(&At { staged: true, on: 0, beside: 1, ..at });
        // One cut off here at its commit, which a read works out again each time.
        let at_commit = |what: &str| if what.contains(" commit ") { Fate::Stop } else { Fate::Go };
        prop_assert!(fault::during(at_commit, || recorded(&w.work, Cmd::Create)).is_none());
        stage(&w.beside, "theirs.txt", "theirs\n");
        let kept = w.kept();
        // Its index at each step of it, alone.
        let alone = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let (seen, beside) = (alone.clone(), w.beside.clone());
        let look = move |_: &str| {
            let index = Command::new("git").current_dir(&beside).arg("write-tree").output().unwrap();
            seen.borrow_mut().push(String::from_utf8(index.stdout).unwrap().trim_end().to_string());
            Fate::Go
        };
        let whole = fault::during(look.clone(), || recorded(&w.beside, c)).unwrap().is_ok();
        look("");
        w.again(&kept);
        let (ends, work) = (std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)), w.work.clone());
        let ended = ends.clone();
        let read = move || {
            let journal = Journal::of(&Git::open(&work).unwrap()).unwrap();
            while !ended.load(std::sync::atomic::Ordering::Relaxed) {
                assert_eq!(journal.cut_off().unwrap().len(), 1, "not named while another runs");
            }
        };
        let readers: Vec<_> = (0..4).map(|_| murdock_core::work::spawn("test", read.clone())).collect();
        let out = recorded(&w.beside, c);
        ends.store(true, std::sync::atomic::Ordering::Relaxed);
        readers.into_iter().for_each(|r| r.join().unwrap());
        prop_assert_eq!(out.is_ok(), whole, "{:?}", out);
        for file in record_files(&w.git()) {
            let text = std::fs::read_to_string(file).unwrap();
            let begun: serde_json::Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
            if begun["begun"]["root"].as_str() != w.beside.to_str() {
                continue;
            }
            for tree in text.split("\"index\":\"").skip(1).filter_map(|rest| rest.split('"').next()) {
                prop_assert!(alone.borrow().iter().any(|had| had == tree), "{} was never its index: {}", tree, text);
            }
        }
    }
}

/// What becomes of the file of a record.
#[derive(Debug, Clone)]
enum Spoil {
    Cut(prop::sample::Index),
    /// A line, or where it is one value the value, of a kind nobody here knows.
    Unknown,
    /// As a file system leaves the blocks it had not written.
    Zeros(prop::sample::Index),
    Gone,
    /// Every record, and the folder.
    AllGone,
}

fn spoil() -> impl Strategy<Value = Spoil> {
    prop_oneof![
        4 => any::<prop::sample::Index>().prop_map(Spoil::Cut),
        2 => Just(Spoil::Unknown),
        3 => any::<prop::sample::Index>().prop_map(Spoil::Zeros),
        1 => Just(Spoil::Gone),
        1 => Just(Spoil::AllGone),
    ]
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 32, ..oracle::config() })]

    #[test]
    fn a_spoiled_record_is_never_read_as_none(
        cmds in prop::collection::vec((prop_oneof![Just(Cmd::Create), (0usize..5).prop_map(Cmd::Untrack), (0usize..5).prop_map(Cmd::Switch)], any::<bool>()), 2..6),
        which in any::<prop::sample::Index>(), how in spoil(),
    ) {
        let w = World::new(&At { on: 5, staged: false, edited: false, loose: false, beside: 4 });
        let holding = || sh(&w.work, &["for-each-ref", "--format=%(refname)", "refs/murdock/undo"]).lines().count();
        let mut ids: Vec<String> = Vec::new();
        for (c, undone) in &cmds {
            recorded(&w.work, *c).ok();
            if let Some(e) = newest(&w.git()).filter(|e| !ids.contains(&e.id())) {
                ids.push(e.id());
                if *undone {
                    journal::undo(&w.git(), &e).unwrap();
                }
            }
        }
        let said: Vec<String> = listed(&w.git()).iter().map(Entry::id).collect();
        let held = holding();
        let files = record_files(&w.git());
        prop_assume!(!files.is_empty());
        let file = which.get(&files);
        let whole = std::fs::read(file).unwrap();
        let spoiled = match &how {
            Spoil::Cut(at) => Some(whole[..at.index(whole.len())].to_vec()),
            Spoil::Unknown => Some([&b"{\"sort\":\"of another version\"}\n"[..], &whole].concat()),
            Spoil::Zeros(from) => {
                let mut all = whole.clone();
                all[from.index(whole.len())..].fill(0);
                Some(all)
            }
            Spoil::Gone | Spoil::AllGone => None,
        };
        match (&how, &spoiled) {
            (Spoil::AllGone, _) => files.iter().for_each(|f| std::fs::remove_file(f).unwrap()),
            (_, Some(bytes)) => std::fs::write(file, bytes).unwrap(),
            (_, None) => std::fs::remove_file(file).unwrap(),
        }
        let now: Vec<String> = listed(&w.git()).iter().map(Entry::id).collect();
        let unread = listed(&w.git()).into_iter().find(|e| e.state == State::Unread);
        for id in &said {
            prop_assert!(now.contains(id), "{} is not said any more, of {:?}: {:?}", id, said, now);
        }
        recorded(&w.work, Cmd::Create).ok();
        sh(&w.work, &["branch", "-q", "-f", "z", "main"]);
        let next = journal::recorded(&w.git(), By::Command, "delete z", |git| git.delete_branch("z", &git.rev_parse("z")?)).unwrap();
        next.0.unwrap();
        let next = next.1.entry.unwrap();
        prop_assert!(!ids.contains(&next.id()), "{} was given before", next.id());
        prop_assert!(holding() > held, "what a record held was let go: {} of {}", holding(), held);
        journal::undo(&w.git(), &next).unwrap();
        prop_assert!(!sh(&w.work, &["branch", "--list", "z"]).is_empty());
        // What it says drops it does.
        if let Some(Entry { way: Way::None(told), .. }) = &unread {
            let does = told[0].by_hand.rsplit('`').nth(1).unwrap();
            assert!(Command::new("sh").arg("-c").arg(does).current_dir(&w.work).status().unwrap().success());
            let id = unread.as_ref().unwrap().id();
            prop_assert!(listed(&w.git()).iter().all(|e| e.id() != id), "{} is still listed after {}", id, does);
        }
    }
}

/// What a power cut left of a record: its name and the ref of its commits are forced to the disk, its lines are not.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Left {
    Lines,
    /// The ref is still at what it held while the command ran.
    OldRef,
    NoRef,
    NoFile,
}

/// The text of a record as an earlier start of the computer wrote it.
fn of_an_earlier_start(text: &str) -> String {
    let boot = boot_of(text);
    text.replace(&boot, &"0".repeat(boot.len()))
}

fn boot_of(text: &str) -> String {
    let (_, rest) = text.split_once("\"boot\":\"").expect("it says in which start it was begun");
    rest.split_once('"').unwrap().0.to_string()
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn after_a_power_cut_an_undo_gives_all_back_or_changes_nothing(
        at in at(), c in cmd(), killed in prop::option::weighted(0.2, cut()), undone in prop::bool::weighted(0.4),
        end in any::<prop::sample::Index>(), after_a_line in any::<bool>(), zeros in any::<bool>(),
        left in prop_oneof![4 => Just(Left::Lines), 1 => Just(Left::OldRef), 1 => Just(Left::NoRef), 1 => Just(Left::NoFile)],
        lost in prop::option::of(any::<prop::sample::Index>()),
    ) {
        let w = World::new(&at);
        let (mut start, kept) = (w.look(), w.kept());
        let ref_file = w.work.join(".git").join(UNDO_REFS).join("u1");
        let first_held = std::rc::Rc::new(std::cell::RefCell::new(None));
        let (seen, looks_at) = (first_held.clone(), ref_file.clone());
        let look = move |_: &str| {
            let mut seen = seen.borrow_mut();
            *seen = seen.take().or_else(|| std::fs::read(&looks_at).ok());
            Fate::Go
        };
        fault::during(look, || recorded(&w.work, c)).unwrap().ok();
        let first_held = first_held.take();
        let steps = match killed {
            Some(_) => {
                w.again(&kept);
                steps_of(|| recorded(&w.work, c)).1
            }
            None => Vec::new(),
        };
        if let Some(cut) = killed.filter(|_| !steps.is_empty()) {
            w.again(&kept);
            cut_at(cut.among(&steps), cut, || recorded(&w.work, c));
        }
        let Some(entry) = newest(&w.git()) else { return Ok(()) };
        let id = entry.id();
        prop_assert_eq!(&id, "u1");
        let refs = || -> BTreeMap<String, String> {
            let all = sh(&w.work, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads", DATA_REF]);
            all.lines().filter_map(|l| l.split_once(' ')).map(|(n, at)| (n.into(), at.into())).collect()
        };
        if undone && matches!(entry.way, Way::Back(_)) {
            let before = refs();
            journal::undo(&w.git(), &entry).unwrap();
            let after = refs();
            let names: std::collections::BTreeSet<&String> = before.keys().chain(after.keys()).collect();
            let moved: Vec<&String> = names.into_iter().filter(|n| before.get(*n) != after.get(*n)).collect();
            if let Some(lost) = lost.filter(|_| !moved.is_empty()) {
                let name = *lost.get(&moved);
                match before.get(name) {
                    Some(was) => sh(&w.work, &["update-ref", name, was]),
                    None => sh(&w.work, &["update-ref", "-d", name]),
                };
            }
        }
        let file = w.work.join(".git").join(ID).join("undo").join(&id);
        let text = of_an_earlier_start(&std::fs::read_to_string(&file).unwrap()).into_bytes();
        // Between two lines all that is left can be read, and nothing in it says that there was more.
        let lines: Vec<usize> = (1..=text.len()).filter(|n| text[n - 1] == b'\n').collect();
        let end = if after_a_line { *end.get(&lines) } else { end.index(text.len()) };
        // One that only somebody's hand took away stands beside the steps it had.
        let end = if matches!(left, Left::NoRef) { end.max(lines[1.min(lines.len() - 1)]) } else { end };
        let mut bytes = text[..end].to_vec();
        if zeros {
            bytes.resize(text.len(), 0);
        }
        std::fs::write(&file, bytes).unwrap();
        match (left, first_held) {
            (Left::OldRef, Some(held)) => std::fs::write(&ref_file, held).unwrap(),
            (Left::NoRef, _) => drop(std::fs::remove_file(&ref_file)),
            (Left::NoFile, _) => std::fs::remove_file(&file).unwrap(),
            _ => {}
        }
        let after = w.look();

        let journal = || Journal::of(&w.git()).unwrap();
        match journal().named(&id).unwrap() {
            None => prop_assert!(after == start, "{} is not known any more", id),
            Some(entry) => {
                let said = entry.cut_off();
                let out = journal::undo(&w.git(), &entry);
                let now = w.look();
                match &out {
                    Err(_) => prop_assert!(now == after, "refused, and changed: {:#?}", differ(&after, &now)),
                    Ok(_) => {
                        if !w.beside.exists() {
                            start.retain(|name, _| !name.starts_with("beside "));
                        }
                        prop_assert!(now == start, "undone by half ({:?}): {:#?}", said, differ(&start, &now));
                    }
                }
            }
        }
        sh(&w.work, &["branch", "-q", "z", "main"]);
        let before = w.look();
        let delete = |git: &Recording| git.delete_branch("z", &git.rev_parse("z")?);
        let next = journal::recorded(&w.git(), By::Command, "delete z", delete);
        let (out, next) = next.unwrap();
        prop_assert!(out.is_ok(), "the next command: {:?}", out);
        let next = next.back().unwrap();
        prop_assert!(next.id() != id, "{} is given again", id);
        journal::undo(&w.git(), &next).unwrap();
        prop_assert_eq!(w.look(), before);
        for words in [&["fetch", "-q", "origin"][..], &["gc", "-q"]] {
            let out = Command::new("git").current_dir(&w.work).args(words).output().unwrap();
            prop_assert!(out.status.success(), "{:?}: {}", words, String::from_utf8_lossy(&out.stderr));
        }
    }
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 12, ..oracle::config() })]

    /// Its ref is on the disk before its first step: without the one there was none of the other.
    #[test]
    fn a_command_a_power_cut_stopped_before_its_first_step_is_not_listed(
        at in at(), c in cmd(), end in any::<prop::sample::Index>(), whole in any::<bool>(), zeros in any::<bool>(),
    ) {
        let w = World::new(&at);
        let start = w.look();
        let mut asked = 0;
        let before_its_ref = move |step: &str| {
            asked += usize::from(step == "record");
            if asked == 4 { Fate::Stop } else { Fate::Go }
        };
        if fault::during(before_its_ref, || recorded(&w.work, c)).is_some() {
            return Ok(());
        }
        let file = w.work.join(".git").join(ID).join("undo").join("u1");
        prop_assert!(file.exists() && !w.work.join(".git").join(UNDO_REFS).join("u1").exists());
        let text = of_an_earlier_start(&std::fs::read_to_string(&file).unwrap()).into_bytes();
        let mut bytes = text[..if whole { text.len() } else { end.index(text.len()) }].to_vec();
        if zeros {
            bytes.resize(text.len(), 0);
        }
        std::fs::write(&file, bytes).unwrap();
        prop_assert!(w.look() == start);
        let journal = || Journal::of(&w.git()).unwrap();
        prop_assert_eq!(journal().list().unwrap(), Vec::new());
        prop_assert_eq!(journal().cut_off().unwrap(), Vec::new());
        sh(&w.work, &["branch", "-q", "z", "main"]);
        let delete = |git: &Recording| git.delete_branch("z", &git.rev_parse("z")?);
        let (out, next) = journal::recorded(&w.git(), By::Command, "delete z", delete).unwrap();
        prop_assert!(out.is_ok());
        prop_assert_eq!(next.back().unwrap().id(), "u2");
        prop_assert!(!file.exists(), "left behind");
    }
}

/// What happens between an undo that was cut off and the same one again.
#[derive(Debug, Clone, Copy)]
enum Between {
    Nothing,
    /// The person puts a branch where the command had left it.
    PutBack(prop::sample::Index),
    Deleted(prop::sample::Index),
    /// The same command once more.
    Again,
}

fn between() -> impl Strategy<Value = Between> {
    prop_oneof![
        1 => Just(Between::Nothing),
        3 => any::<prop::sample::Index>().prop_map(Between::PutBack),
        2 => any::<prop::sample::Index>().prop_map(Between::Deleted),
        3 => Just(Between::Again),
    ]
}

fn branch_tips(w: &World) -> BTreeMap<String, String> {
    let all = sh(&w.work, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads"]);
    all.lines().filter_map(|l| l.split_once(' ')).map(|(n, at)| (n.into(), at.into())).collect()
}

/// `stop` says before which of the steps of the undo it is killed.
fn undo_again_in_one_session(
    at: At,
    c: Cmd,
    stop: impl FnOnce(&[String]) -> usize,
    act: Between,
) -> Result<(), TestCaseError> {
    let w = World::new(&at);
    let before = branch_tips(&w);
    recorded(&w.work, c).ok();
    let Some(entry) = newest(&w.git()).filter(|e| matches!(e.way, Way::Back(_))) else { return Ok(()) };
    let left = branch_tips(&w);
    let file = w.work.join(".git").join(ID).join("undo").join(entry.id());
    let text = std::fs::read_to_string(&file).unwrap();
    let now = boot_of(&text);
    let text = of_an_earlier_start(&text);
    let then = boot_of(&text);
    std::fs::write(&file, &text).unwrap();

    let kept = w.kept();
    let (out, steps) = steps_of(|| journal::undo(&w.git(), &entry));
    prop_assert!(out.is_ok(), "{:?}", out);
    w.again(&kept);
    let stop = stop(&steps);
    let mut n = 0;
    let kill = move |_: &str| {
        n += 1;
        if n == stop + 1 { Fate::Stop } else { Fate::Go }
    };
    prop_assert!(fault::during(kill, || journal::undo(&w.git(), &entry)).is_none());
    let names: std::collections::BTreeSet<&String> = before.keys().chain(left.keys()).collect();
    let moved: Vec<&String> = names.into_iter().filter(|n| before.get(*n) != left.get(*n)).collect();
    match act {
        Between::PutBack(which) if !moved.is_empty() => {
            let name = *which.get(&moved);
            match left.get(name) {
                Some(at) => sh(&w.work, &["update-ref", name, at]),
                None => sh(&w.work, &["update-ref", "-d", name]),
            };
        }
        Between::Deleted(which) if !moved.is_empty() => {
            sh(&w.work, &["update-ref", "-d", which.get(&moved)]);
        }
        Between::Again => drop(recorded(&w.work, c)),
        _ => {}
    }
    let kept = w.kept();
    let again = || (journal::undo(&w.git(), &entry).map_err(|e| format!("{e:#}")), w.look());
    let earlier = again();
    w.again(&kept);
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace(&then, &now)).unwrap();
    let same = again();
    prop_assert_eq!(&earlier.0, &same.0);
    prop_assert!(earlier.1 == same.1, "not as in one session: {:#?}", differ(&same.1, &earlier.1));
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn an_undo_run_again_in_one_session_leaves_what_was_done_meanwhile(
        at in at(), c in cmd(), cut in cut(), late in any::<bool>(), act in between(),
    ) {
        // Late is once its branches are back, which is when somebody can go on with them.
        let stop = |steps: &[String]| if late { steps.len() - 1 } else { cut.among(steps) };
        undo_again_in_one_session(at, c, stop, act)?;
    }
}

/// What a person's own hook does, and which.
#[derive(Debug, Clone, Copy)]
struct Hook {
    name: &'static str,
    does: &'static str,
}

fn hook() -> impl Strategy<Value = Hook> {
    let name = prop::sample::select(vec![
        "pre-commit",
        "prepare-commit-msg",
        "commit-msg",
        "post-commit",
        "post-checkout",
        "post-index-change",
    ]);
    let does = prop::sample::select(vec![
        "git add -A",
        "git add -u",
        "echo hooked >> a.txt",
        "echo hooked >> staged.txt; git add staged.txt",
        "rm -f loose.txt",
        "git update-ref refs/heads/hooked HEAD",
        "exit 1",
    ]);
    (name, does).prop_map(|(name, does)| Hook { name, does })
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 40, ..oracle::config() })]

    #[test]
    fn an_undo_of_a_commit_changes_no_file(
        at in at(), hooks in prop::collection::vec(hook(), 1..3), make in prop::bool::weighted(0.7),
    ) {
        let w = World::new(&At { staged: true, ..at });
        let start = w.look();
        for h in &hooks {
            let body = format!("#!/bin/sh\n[ -z \"$IN_HOOK\" ] || exit 0\nexport IN_HOOK=1\n{}\n", h.does);
            write_hook(&w.work.join(".git/hooks").join(h.name), &body);
        }
        let run = |git: &Recording| match make {
            true => act(git, Cmd::Create),
            false => git.commit("committed").map(drop),
        };
        let (_, record) = journal::recorded(&w.git(), By::Command, "a commit", run).unwrap();
        for h in &hooks {
            std::fs::remove_file(w.work.join(".git/hooks").join(h.name)).ok();
        }
        let files = || -> BTreeMap<String, Vec<u8>> {
            let all = std::fs::read_dir(&w.work).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_file());
            all.map(|p| (p.display().to_string(), std::fs::read(&p).unwrap())).collect()
        };
        let (mid, mid_files) = (w.look(), files());
        let Some(entry) = record.back() else { return Ok(()) };
        let out = journal::undo(&w.git(), &entry);
        prop_assert!(files() == mid_files, "a file was changed by the undo of a commit ({:?})", out);
        let mut end = w.look();
        if out.is_err() {
            prop_assert!(end == mid, "refused, and something changed: {:#?}", differ(&mid, &end));
            return Ok(());
        }
        // What the hook wrote in the files is the person's, and so is a ref it made.
        end.remove("here refs/heads/hooked");
        for name in start.keys().chain(end.keys()).filter(|n| !["work status", "work diff"].contains(&n.as_str())) {
            prop_assert_eq!(end.get(name), start.get(name), "{}", name);
        }
    }
}

const STAGED_ON_M: At = At { on: 3, staged: true, edited: false, loose: false, beside: 0 };

/// A command stopped before its step `at`.
fn cut_in(w: &World, at: usize, c: Cmd) -> Option<Entry> {
    let mut n = 0;
    let stops = move |_: &str| {
        n += 1;
        if n == at + 1 { Fate::Stop } else { Fate::Go }
    };
    assert!(fault::during(stops, || recorded(&w.work, c)).is_none());
    cut_off(&w.git())
}

/// The same in a new world, and what the person had before.
fn cut_before(at: usize, c: Cmd) -> (World, BTreeMap<String, String>, Entry) {
    let w = World::new(&STAGED_ON_M);
    let start = w.look();
    let entry = cut_in(&w, at, c).unwrap();
    (w, start, entry)
}

/// A file as it is in the folder and as it is staged.
fn has(at: &Path, file: &str) -> (String, String) {
    let folder = std::fs::read_to_string(at.join(file)).unwrap_or_default();
    (folder.trim_end().to_string(), sh(at, &["show", &format!(":{file}")]))
}

/// Git had gone from m to main, and the record does not say so yet. The staged file is on neither.
#[test]
fn a_staged_file_does_not_make_a_finished_checkout_look_half_done() {
    let (w, start, entry) = cut_before(6, Cmd::CleanUp);
    std::fs::write(w.work.join("staged.txt"), "sta").unwrap();
    journal::undo(&w.git(), &entry).unwrap();
    assert_eq!(
        has(&w.work, "staged.txt"),
        ("sta".into(), "staged".into()),
        "an edit of it since is taken back"
    );
    std::fs::write(w.work.join("staged.txt"), "staged\n").unwrap();
    assert_eq!(differ(&start, &w.look()), Vec::<String>::new());
}

#[test]
fn what_is_staged_after_the_cut_is_not_thrown_away_by_the_undo() {
    let (w, _, entry) = cut_before(6, Cmd::CleanUp);
    stage(&w.work, "new.txt", "new\n");
    stage(&w.work, "a.txt", "one\nmine\n");
    journal::undo(&w.git(), &entry).unwrap();
    assert_eq!(w.git().current_branch().unwrap(), "m");
    for (file, text) in [("new.txt", "new"), ("a.txt", "one\nmine"), ("staged.txt", "staged")] {
        assert_eq!(has(&w.work, file), (text.into(), text.into()), "{file}");
    }

    // m does not have it, so it cannot go along.
    let (w, _, entry) = cut_before(6, Cmd::CleanUp);
    stage(&w.work, "shared.txt", "shared\nmine\n");
    let before = w.look();
    let e = format!("{:#}", journal::undo(&w.git(), &entry).unwrap_err());
    assert!(e.contains("shared.txt") && e.ends_with("nothing was put back"), "{e}");
    assert_eq!(differ(&before, &w.look()), Vec::<String>::new());
}

/// Of the files that differ between m and main, a person has as many as on m as on main.
#[test]
fn a_file_put_back_by_hand_does_not_hide_that_the_checkout_finished() {
    let (w, start, entry) = cut_before(6, Cmd::CleanUp);
    sh(&w.work, &["checkout", "-q", "m", "--", "m.txt"]);
    journal::undo(&w.git(), &entry).unwrap();
    assert_eq!(differ(&start, &w.look()), Vec::<String>::new());
}

#[test]
fn a_branch_a_person_went_to_after_the_cut_leaves_none_of_its_files() {
    let (w, start, entry) = cut_before(6, Cmd::CleanUp);
    sh(&w.work, &["checkout", "-q", "b"]);
    journal::undo(&w.git(), &entry).unwrap();
    assert_eq!(differ(&start, &w.look()), Vec::<String>::new());
}

/// Git was stopped after the first file, and most of what it was to write was staged before.
#[test]
fn what_was_staged_as_main_has_it_does_not_make_a_checkout_look_finished() {
    let w = World::new(&STAGED_ON_M);
    sh(&w.work, &["checkout", "-q", "main"]);
    sh(&w.work, &["merge", "-q", "origin/main"]);
    commit(&w.work, "two.txt", "two\n", "main: three");
    commit(&w.work, "three.txt", "three\n", "main: four");
    sh(&w.work, &["push", "-q", "origin", "main"]);
    sh(&w.work, &["checkout", "-q", "m"]);
    stage(&w.work, "shared.txt", "shared\n");
    stage(&w.work, "two.txt", "two\n");
    let (start, kept) = (w.look(), w.kept());
    let (_, steps) = steps_of(|| recorded(&w.work, Cmd::CleanUp));
    w.again(&kept);
    let goes = steps.iter().position(|s| s == "checkout").unwrap();
    assert!(cut_in(&w, goes, Cmd::CleanUp).is_none(), "nothing changed yet");
    assert_eq!(w.git().current_branch().unwrap(), "m");
    std::fs::write(w.work.join("three.txt"), "three\n").unwrap();
    let entry = cut_off(&w.git()).unwrap();
    journal::undo(&w.git(), &entry).unwrap();
    assert_eq!(differ(&start, &w.look()), Vec::<String>::new());
}

#[test]
fn what_a_hook_staged_in_a_commit_that_was_cut_off_goes_with_it() {
    let w = World::new(&STAGED_ON_M);
    let (start, kept) = (w.look(), w.kept());
    let hook = w.work.join(".git/hooks/pre-commit");
    let body = "#!/bin/sh\necho hooked > staged.txt\ngit add staged.txt\n";
    write_hook(&hook, body);
    let (_, steps) = steps_of(|| recorded(&w.work, Cmd::Create));
    for at in 0..steps.len() {
        w.again(&kept);
        write_hook(&hook, body);
        let entry = cut_in(&w, at, Cmd::Create);
        std::fs::remove_file(&hook).unwrap();
        let Some(entry) = entry else { continue };
        journal::undo(&w.git(), &entry).unwrap();
        // The file is the person's, as after any commit.
        std::fs::write(w.work.join("staged.txt"), "staged\n").unwrap();
        assert_eq!(differ(&start, &w.look()), Vec::<String>::new(), "before step {at}");
    }
}

#[test]
fn an_edit_staged_in_another_worktree_stops_the_undo_before_it_begins() {
    let w = World::new(&At { on: 5, staged: false, edited: false, loose: false, beside: 1 });
    let kept = w.kept();
    let (_, steps) = steps_of(|| recorded(&w.work, Cmd::Restack(0)));
    for at in 0..steps.len() {
        w.again(&kept);
        let Some(entry) = cut_in(&w, at, Cmd::Restack(0)) else { continue };
        stage(&w.beside, "a2.txt", "mine\n");
        let before = w.look();
        if journal::undo(&w.git(), &entry).is_err() {
            assert_eq!(differ(&before, &w.look()), Vec::<String>::new(), "before step {at}");
        }
        assert_eq!(has(&w.beside, "a2.txt"), ("mine".into(), "mine".into()));
    }
}

/// A new commit that adds src.rs, and a command that takes three of its six lines out, stopped before `step`.
fn strike_cut_before(step: usize) -> World {
    let w = World::new(&At { on: 0, staged: false, edited: false, loose: false, beside: 0 });
    let all = "one\ntwo\nthree\nfour\nfive\nsix\n";
    commit(&w.work, "src.rs", all, "a: src");
    let strike = |git: &Recording| {
        let diff = git.diff_range("HEAD~1", "HEAD")?;
        let picks = [2, 3, 5].map(|new_no| Pick { path: "src.rs".into(), new_no });
        amend_here(git, &delete_patch(&diff, &picks)?).map(drop)
    };
    let run = || journal::recorded(&w.git(), By::Command, "a strike", strike).map(drop);
    let kept = w.kept();
    let (_, steps) = steps_of(run);
    w.again(&kept);
    let (goes, mut n) = (steps.iter().position(|s| s == "apply").unwrap() + step, 0);
    let stops = move |_: &str| {
        n += 1;
        if n == goes + 1 { Fate::Stop } else { Fate::Go }
    };
    assert!(fault::during(stops, run).is_none());
    w
}

#[test]
fn a_strike_that_never_began_leaves_nothing_to_undo_whatever_is_staged_since() {
    let w = strike_cut_before(0);
    for file in ["new.txt", "a.txt"] {
        stage(&w.work, file, "of a person\n");
        assert!(cut_off(&w.git()).is_none(), "{file} is taken for its doing");
    }
}

#[test]
fn what_is_staged_after_a_strike_was_cut_off_outlives_the_undo() {
    let w = strike_cut_before(1);
    let mine = || ("of a person".to_string(), "of a person".to_string());
    stage(&w.work, "new.txt", "of a person\n");
    stage(&w.work, "a.txt", "of a person\n");
    journal::undo(&w.git(), &cut_off(&w.git()).unwrap()).unwrap();
    assert_eq!((has(&w.work, "new.txt"), has(&w.work, "a.txt")), (mine(), mine()));
    let whole = "one\ntwo\nthree\nfour\nfive\nsix";
    assert_eq!(has(&w.work, "src.rs"), (whole.into(), whole.into()));

    // Git writes the files before the index.
    let w = strike_cut_before(0);
    std::fs::write(w.work.join("src.rs"), "one\nfour\nsix\n").unwrap();
    stage(&w.work, "new.txt", "of a person\n");
    journal::undo(&w.git(), &cut_off(&w.git()).unwrap()).unwrap();
    assert_eq!((has(&w.work, "src.rs"), has(&w.work, "new.txt")), ((whole.into(), whole.into()), mine()));

    // Over what it changed nobody can tell how far git came.
    let w = strike_cut_before(1);
    stage(&w.work, "src.rs", "of a person\n");
    let before = w.look();
    let e = format!("{:#}", journal::undo(&w.git(), &cut_off(&w.git()).unwrap()).unwrap_err());
    assert!(e.contains("src.rs") && e.ends_with("nothing was put back"), "{e}");
    assert_eq!((has(&w.work, "src.rs"), differ(&before, &w.look())), (mine(), Vec::new()));
}

/// The command was cut off once a worktree had gone, and before any branch did. Nobody can take that back, and it says so.
fn refused_as_nothing_moved<T: std::fmt::Debug>(
    w: &World,
    entry: &Entry,
    out: &Result<T>,
) -> Result<(), TestCaseError> {
    let says = format!("{:#}", out.as_ref().expect_err("there is no way back"));
    let gone = format!("it removed the worktree at {}", w.beside.display());
    prop_assert!(says.contains(&gone) && !w.beside.exists(), "{}: {}", entry.id(), says);
    Ok(())
}

#[test]
fn a_delete_cut_off_after_its_worktree_loses_no_commit_and_no_staged_file() {
    let w = World::new(&At { on: 1, staged: false, edited: false, loose: false, beside: 0 });
    let (start, tips, kept) = (w.look(), w.tips(), w.kept());
    let (_, steps) = steps_of(|| recorded(&w.work, Cmd::Delete(0)));
    let mut met = 0;
    for at in 0..steps.len() {
        w.again(&kept);
        let Some(entry) = cut_in(&w, at, Cmd::Delete(0)).filter(|e| matches!(e.way, Way::None(_))) else {
            continue;
        };
        met += 1;
        stage(&w.work, "new.txt", "of a person\n");
        let out = journal::undo(&w.git(), &entry);
        refused_as_nothing_moved(&w, &entry, &out).unwrap();
        assert_eq!(has(&w.work, "new.txt"), ("of a person".into(), "of a person".into()));
        assert_eq!(
            (w.lost(&tips), w.look().get("here refs/heads/a")),
            (None, start.get("here refs/heads/a"))
        );
        // Git may have its name still.
        sh(&w.work, &["worktree", "prune"]);
        sh(&w.work, &["worktree", "add", "-q", w.beside.to_str().unwrap(), "a"]);
    }
    assert!(met > 0, "{steps:?}");
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 32, ..oracle::config() })]

    #[test]
    fn what_a_person_stages_after_a_cut_outlives_the_undo(
        at in at(), c in prop_oneof![3 => cmd(), 1 => Just(Cmd::Strike)], cuts in prop::collection::vec(cut(), 3),
        file in prop::sample::select(vec!["new.txt", "a.txt", "a2.txt", "m.txt", "shared.txt", "staged.txt"]),
        beside in prop::bool::weighted(0.3), read in any::<bool>(),
    ) {
        let w = World::new(&at);
        let (start, kept) = (w.look(), w.kept());
        let (_, steps) = steps_of(|| recorded(&w.work, c));
        for cut in cuts.iter().filter(|_| !steps.is_empty()) {
            w.again(&kept);
            let _ = cut_at(cut.among(&steps), *cut, || recorded(&w.work, c));
            let to = if beside && w.beside.exists() { &w.beside } else { &w.work };
            if read {
                cut_off(&w.git());
            }
            stage(to, file, "of a person\n");
            let Some(entry) = cut_off(&w.git()) else { continue };
            let before = w.look();
            let out = journal::undo(&w.git(), &entry);
            let mine = ("of a person".to_string(), "of a person".to_string());
            prop_assert_eq!(has(to, file), mine, "{}: {:?}", file, out);
            if matches!(entry.way, Way::None(_)) {
                refused_as_nothing_moved(&w, &entry, &out)?;
                prop_assert!(w.look() == before, "refused, and changed: {:#?}", differ(&before, &w.look()));
            } else if let Err(e) = &out {
                prop_assert!(file != "new.txt", "nothing of it is in the way: {:#}", e);
                prop_assert!(w.look() == before, "refused, and changed: {:#} {:#?}", e, differ(&before, &w.look()));
            } else {
                let refs = |all: &BTreeMap<String, String>| {
                    let is = |name: &String| name.starts_with("here ") || name.ends_with("symbolic-ref");
                    all.iter().filter(|(n, _)| is(n)).map(|(n, at)| (n.clone(), at.clone())).collect::<BTreeMap<_, _>>()
                };
                let (mut start, end) = (refs(&start), refs(&w.look()));
                start.retain(|name, _| !name.starts_with("beside ") || w.beside.exists());
                prop_assert!(start == end, "not what it was: {:#?}", differ(&start, &end));
            }
        }
    }
}
