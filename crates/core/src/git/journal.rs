//! The one list of what can be taken back, for the command, the window and the phone, and the one way to it:
//! `recorded` runs the work, and `undo` takes it back.
//!
//! A record is a log of one operation: begun, done, being undone, undone. It is on disk before the first thing
//! the command changes, and each step is in it before it is made. What was cut off halfway says so to whoever
//! comes next, and its undo puts back as much as was done.
//!
//! Its lines do not wait for the disk: only its name does, and the ref that holds its commits. After a power cut the
//! last ones may lack their end, and git's own refs may not be where the lines say.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Seek, Write};
use std::ops::Deref;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

pub use super::lock::{SAYS, let_go, lock};
pub use super::moved::Told;
use super::moved::{self, Log, Moved};
pub(crate) use super::moved::{landed, leaves, tells, told};
use super::undo::{Here, Overtaken, Plan, Pushed, Undo, Written};
use super::{Git, args, fault, not_a_rev};
use crate::brand::{CLI, UNDO_REFS};

/// For each checkout: a busy one must not push out what another can still take back.
const KEPT: usize = 50;

/// A ref that names what is not on the disk stops every fetch after a power cut, and git by itself forces neither.
const SYNCED: [&str; 2] = ["-c", "core.fsync=all"];

/// What the commit under the ref of a record is called once the command has ended.
const ENDED: &str = "Held for undo";

/// How long a git that another thread is starting may have the lock of a file this process let go.
const FORKED: Duration = Duration::from_millis(300);

/// A checkout whose moves are being written down. The stack operations that move anything take one, and only
/// `recorded` hands one out.
#[derive(Debug)]
pub struct Recording(Git);

impl Deref for Recording {
    type Target = Git;

    fn deref(&self) -> &Git {
        &self.0
    }
}

impl Recording {
    /// The same, in another checkout of the repository.
    pub fn at(&self, git: Git) -> Result<Self> {
        ensure!(
            git.common_dir == self.0.common_dir,
            "{} is another repository than the one written down",
            git.root.display()
        );
        Ok(Self(git))
    }

    /// With no record: for a copy that is thrown away, and for tests (`tests/git_door.rs`).
    pub fn unkept(git: Git) -> Self {
        Self(git)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    Command,
    Window,
    Phone,
    Computer,
}

impl std::fmt::Display for By {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            By::Command => "typed",
            By::Window => "in the window",
            By::Phone => "from a phone",
            By::Computer => "from another computer",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Never given again in this repository: the file and the ref of every one, also of one undone, say it.
    number: u64,
    pub what: String,
    pub by: By,
    pub at: u64,
    pub root: PathBuf,
    /// The start of the computer it was begun in, where that is known.
    boot: Option<String>,
    pub way: Way,
    pub state: State,
    undoing: Option<Undoing>,
}

/// How far its undo came.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Undoing {
    plan: Plan,
    /// Whether the refs here have gone back.
    back: bool,
    /// The start of the computer that this was written in.
    boot: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Done,
    Running,
    CutOff,
    UndoCutOff,
    Undone,
    /// Nothing here can tell what it was.
    Unread,
}

impl Entry {
    /// Then lines of its record may be lost, and what git did beside them.
    fn of_an_earlier_start(&self) -> bool {
        let boot = self.undoing.as_ref().map_or(&self.boot, |it| &it.boot);
        boot.as_deref().zip(crate::boot::id()).is_some_and(|(then, now)| then != now)
    }

    pub fn id(&self) -> String {
        format!("u{}", self.number)
    }

    /// What undoing it does, or what is left of that.
    pub fn says(&self, git: &Git) -> Vec<String> {
        match (&self.undoing, &self.way) {
            (Some(it), _) => Plan::says(&it.plan),
            (None, Way::Back(undo)) => Undo::says(undo, git),
            (None, Way::None(_)) => Vec::new(),
        }
    }

    /// Whether undoing it, or going on with that, can begin.
    pub fn can_go_back(&self) -> bool {
        self.undoing.is_some() || matches!(self.way, Way::Back(_))
    }

    pub fn pushes(&self) -> bool {
        matches!(&self.way, Way::Back(undo) if undo.pushes())
    }

    pub fn branches(&self) -> Vec<String> {
        match &self.way {
            Way::Back(undo) => Undo::branches(undo),
            Way::None(_) => Vec::new(),
        }
    }

    /// What its undo did, in a sentence or a few: `named` calls a branch what the person does.
    pub fn undone(&self, named: impl Fn(&str) -> String) -> String {
        const DONE: [&str; 6] = ["restack", "sync", "fold", "pull", "push", "rename"];
        // `restack feat`, or as it was typed, after the name of the program.
        let mut words = self.what.split_whitespace().take(2);
        let before = words
            .find_map(|w| DONE.iter().find(|d| **d == w))
            .map(|w| format!(" the {w}"))
            .unwrap_or_default();
        match &self.way {
            Way::Back(undo) => Undo::undone(undo, named, &before),
            Way::None(_) => String::new(),
        }
    }

    /// Its undo began, and was cut off.
    pub fn half_undone(&self) -> bool {
        self.state == State::UndoCutOff
    }

    /// What a button says that undoes it.
    pub fn undo_label(&self) -> &'static str {
        if self.half_undone() { "Finish the undo" } else { "Undo" }
    }

    pub fn undone_by(&self) -> String {
        format!("`{CLI} undo {}` puts back what it did", self.id())
    }

    /// Whether undoing it would be refused, and why.
    pub fn check(&self, git: &Git) -> Result<()> {
        match (&self.undoing, &self.way) {
            (None, Way::Back(undo)) => Undo::check(undo, git),
            _ => Ok(()),
        }
    }

    /// Refuses where a later command of this checkout moved a branch on from where this left it, and can be undone
    /// itself: that one goes first.
    pub fn in_turn(&self, git: &Git) -> Result<()> {
        let (None, State::Done, Way::Back(undo)) = (&self.undoing, self.state, &self.way) else {
            return Ok(());
        };
        let moved = undo.moved_since(git)?;
        if moved.is_empty() {
            return Ok(());
        }
        let all = Journal::of(git)?.list()?;
        let later = all.iter().rev().filter(|e| e.number > self.number && e.root == self.root);
        for (later, way) in later.filter_map(|e| Some((e, e.back()?))) {
            let moved = moved.iter().find_map(|(name, at)| way.left(name, at.as_ref()));
            let fits = || !later.check(git).is_err_and(|e| e.is::<Overtaken>());
            if let Some(b) = moved.filter(|_| fits()) {
                let (id, program) = (later.id(), format!("{CLI} "));
                let what = later.what.strip_prefix(&program).unwrap_or(&later.what);
                bail!(Overtaken(format!("{id} ({what}) moved {b} after this. Undo {id} first")));
            }
        }
        Ok(())
    }

    fn back(&self) -> Option<&Undo> {
        match &self.way {
            Way::Back(undo) => Some(undo),
            Way::None(_) => None,
        }
    }

    /// That it was cut off, and the command that goes on, in one line.
    pub fn cut_off(&self) -> Option<String> {
        let (what, id) = (&self.what, self.id());
        match (self.state, &self.way) {
            (State::UndoCutOff, _) => {
                Some(format!("the undo of `{what}` was cut off: `{CLI} undo {id}` finishes it"))
            }
            (State::CutOff, Way::Back(_)) => {
                Some(format!("`{what}` was cut off: `{CLI} undo {id}` puts back what it changed"))
            }
            (State::CutOff, Way::None(told)) => {
                let told: Vec<String> = told.iter().map(|t| format!("{} ({})", t.what, t.by_hand)).collect();
                Some(format!(
                    "`{what}` was cut off, and no undo covers it: run it again to go on with what is left. {}",
                    told.join("; ")
                ))
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    Back(Box<Undo>),
    /// Why there is none, and what a person can do instead.
    None(Vec<Told>),
}

/// One line of a record. What another version wrote besides is not guessed at: the record is not read then.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Line {
    Begun {
        what: String,
        by: By,
        at: u64,
        root: PathBuf,
        boot: Option<String>,
    },
    Step(moved::Line),
    Done(Way),
    Undoing {
        plan: Plan,
        boot: Option<String>,
    },
    /// The refs here are where they were before.
    Back {
        boot: Option<String>,
    },
    /// The undo changed nothing.
    Kept,
    Undone,
}

/// The file of one record, which its operation holds locked: whoever can lock it knows that has ended.
#[derive(Debug)]
struct Writing {
    number: u64,
    path: PathBuf,
    file: File,
    len: u64,
}

impl Drop for Writing {
    /// Closed alone it stays locked for as long as a git that another thread is starting has its copy.
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

impl Writing {
    fn write(&mut self, line: &Line) -> Result<()> {
        fault::step(|| "record".into())?;
        let text = serde_json::to_string(line)? + "\n";
        match self.file.write_all(text.as_bytes()) {
            Ok(()) => self.len += text.len() as u64,
            Err(e) => {
                // The half of a line would spoil the next one.
                let _ = self.file.set_len(self.len);
                return Err(e).with_context(|| format!("writing {}", self.path.display()));
            }
        }
        Ok(())
    }
}

/// The record of a command, begun at the first thing it is about to change.
#[derive(Debug)]
pub(super) struct Open {
    git: Git,
    what: String,
    by: By,
    writing: RefCell<Option<Writing>>,
}

impl Open {
    pub(super) fn about_to(&self, line: &moved::Line) -> Result<()> {
        let mut writing = self.writing.borrow_mut();
        let it = match &mut *writing {
            Some(it) => it,
            none => none.insert(Journal::of(&self.git)?.begin(&self.what, self.by)?),
        };
        it.write(&Line::Step(line.clone()))
    }

    /// What became of a step.
    pub(super) fn note(&self, line: &moved::Line) -> Result<()> {
        match &mut *self.writing.borrow_mut() {
            Some(it) => it.write(&Line::Step(line.clone())),
            None => Ok(()),
        }
    }
}

pub struct Journal {
    dir: PathBuf,
    git: Git,
}

/// A file of a record as it stands.
struct Filed {
    entry: Entry,
    steps: Vec<moved::Line>,
    /// Not one whole line is in it.
    blank: bool,
}

impl Journal {
    pub fn of(git: &Git) -> Result<Self> {
        let dir = git.git_common_dir().join(crate::brand::ID).join("undo");
        Ok(Self { dir, git: git.clone() })
    }

    /// Each that can still be undone or says why not, oldest first. One that cannot be read is among them.
    pub fn list(&self) -> Result<Vec<Entry>> {
        let mut all = self.files(|_| true)?;
        let refs = self.git.run(&args!["for-each-ref", "--format=%(refname)", not_a_rev(UNDO_REFS)])?;
        let held = refs.lines().filter_map(|r| number(r.strip_prefix(UNDO_REFS)?));
        let lost: Vec<u64> = held.filter(|n| !all.iter().any(|f| f.entry.number == *n)).collect();
        all.extend(lost.into_iter().map(|n| Filed::unread(n, self.path(n), "its file is gone", 0)));
        all.sort_by_key(|f| f.entry.number);
        let there = all.into_iter().filter(|f| f.entry.state != State::Undone);
        Ok(there.filter_map(|f| self.whole(f)).collect())
    }

    /// The newest of this checkout that can be read.
    pub fn newest(&self, root: &Path) -> Result<Option<Entry>> {
        Ok(self.list()?.into_iter().rfind(|e| e.state != State::Unread && e.root == root))
    }

    pub fn named(&self, id: &str) -> Result<Option<Entry>> {
        let Some(number) = number(id) else { return Ok(None) };
        // Nobody has the repository then, and one that is still held is so for a moment.
        let wait = if super::lock::held(&self.git.common_dir) { FORKED } else { Duration::ZERO };
        match self.read(number, wait)? {
            Some(it) => Ok(self.whole(it)),
            None => Ok(self.list()?.into_iter().find(|e| e.number == number)),
        }
    }

    /// The records of what did not get to its end: each undo, and each command that was the last of its checkout.
    pub fn cut_off(&self) -> Result<Vec<Entry>> {
        let mut all = self.files(|_| true)?;
        all.retain(|f| f.entry.state != State::Undone);
        let last: BTreeMap<PathBuf, u64> =
            all.iter().map(|f| (f.entry.root.clone(), f.entry.number)).collect();
        all.retain(|f| match f.entry.state {
            State::CutOff => last.get(&f.entry.root) == Some(&f.entry.number),
            state => state == State::UndoCutOff,
        });
        Ok(all.into_iter().filter_map(|f| self.whole(f)).collect())
    }

    fn path(&self, number: u64) -> PathBuf {
        self.dir.join(format!("u{number}"))
    }

    fn numbers(&self) -> Result<Vec<u64>> {
        let listed = match std::fs::read_dir(&self.dir) {
            Ok(listed) => listed,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e).with_context(|| format!("reading {}", self.dir.display())),
        };
        let mut all = Vec::new();
        for e in listed {
            let e = e.with_context(|| format!("reading {}", self.dir.display()))?;
            all.extend(number(&e.file_name().to_string_lossy()));
        }
        all.sort_unstable();
        Ok(all)
    }

    fn files(&self, of: impl Fn(u64) -> bool) -> Result<Vec<Filed>> {
        let all = self.numbers()?.into_iter().filter(|n| of(*n)).map(|n| self.read(n, Duration::ZERO));
        all.filter_map(Result::transpose).collect()
    }

    /// `wait` where one that is cut off must not pass for running.
    fn read(&self, number: u64, wait: Duration) -> Result<Option<Filed>> {
        let path = self.path(number);
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Ok(Some(Filed::unread(number, path, &e.to_string(), 0))),
        };
        let since = file.metadata().and_then(|m| m.modified()).ok();
        let since =
            since.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let read = || {
            let text = (&file).rewind().and_then(|()| std::io::read_to_string(&file));
            let blank = text.as_ref().is_ok_and(|text| !text.contains('\n'));
            let read = text.map_err(anyhow::Error::from).and_then(|text| Filed::parse(number, &text));
            let unread = |e| Filed::unread(number, path.clone(), &format!("{e:#}"), since);
            Filed { blank, ..read.unwrap_or_else(unread) }
        };
        let mut it = read();
        if matches!(it.entry.state, State::CutOff | State::UndoCutOff) {
            if is_free(|| file.try_lock_shared(), wait) {
                // Nobody writes to it from here on, and it may have ended since it was read.
                it = read();
            } else {
                it.entry.state = State::Running;
            }
        }
        Ok(Some(it))
    }

    /// With the way back of one that was cut off, as the repository is now. Nothing where that changed nothing.
    fn whole(&self, Filed { mut entry, steps, blank }: Filed) -> Option<Entry> {
        let held = match entry.state {
            State::CutOff => self.held(entry.number),
            State::Unread if blank => self.held(entry.number),
            _ => None,
        };
        match entry.state {
            // Its ref is on the disk before its first step.
            State::Unread if blank && held.is_none() => return None,
            State::Running => {
                entry.way = Way::None(vec![Told {
                    what: "it is still running".into(),
                    by_hand: "wait for it to end".into(),
                }]);
            }
            // Its ref is written anew once its end is in the file: that has lost the rest since.
            State::CutOff if held.as_deref() == Some(ENDED) => {
                let why = "what it says of its end is gone";
                return Some(Filed::unread(entry.number, self.path(entry.number), why, entry.at).entry);
            }
            State::CutOff if entry.of_an_earlier_start() => {
                if held.is_none() && steps.is_empty() {
                    return None;
                }
                entry.way = Way::None(vec![Told {
                    what: "the computer was started again since, and the end of its record may be lost"
                        .into(),
                    by_hand: format!(
                        "every commit from before it is kept, and `git log {UNDO_REFS}u{}` shows them",
                        entry.number
                    ),
                }]);
            }
            State::CutOff => {
                let git = Git::open(&entry.root).unwrap_or_else(|_| self.git.clone());
                let log = Log { root: entry.root.clone(), lines: steps };
                entry.way = match git.written_in(&log, &crate::stack::shared_branches(&git), true) {
                    Ok(wrote) => way(wrote)?,
                    Err(e) => Way::None(vec![Told {
                        what: format!("what it did cannot be read: {e:#}"),
                        by_hand: held_in(entry.number),
                    }]),
                };
            }
            State::Done | State::UndoCutOff | State::Undone | State::Unread => {}
        }
        Some(entry)
    }

    /// What the commit under its ref is called. None where there is no such ref.
    fn held(&self, number: u64) -> Option<String> {
        let name = format!("{UNDO_REFS}u{number}");
        let said = self.git.exec_plain(&["for-each-ref", "--format=%(contents:subject)", &name], &[], None);
        // One that cannot be asked about counts as there.
        let said = said.map_or_else(|_| "?".into(), |said| said.trim_end().to_string());
        (!said.is_empty()).then_some(said)
    }

    /// A record on disk, with every tip there is under a ref of its own, before anything is changed.
    fn begin(&self, what: &str, by: By) -> Result<Writing> {
        let nothing =
            || format!("nothing was changed, as no way back could be written in {}", self.dir.display());
        let tips = self.git.refs_now()?;
        let held = tips.keys().filter_map(|name| number(name.strip_prefix(UNDO_REFS)?));
        let number = self.numbers().with_context(nothing)?.into_iter().chain(held).max().unwrap_or(0) + 1;
        let path = self.path(number);
        let make = || {
            std::fs::create_dir_all(&self.dir)?;
            fault::step(|| "record".into())?;
            let new = self.dir.join("new");
            let file = OpenOptions::new().write(true).create(true).truncate(true).open(&new)?;
            file.try_lock()?;
            let mut it = Writing { number, path: path.clone(), file, len: 0 };
            let at = crate::now();
            let root = self.git.root().to_path_buf();
            it.write(&Line::Begun { what: what.into(), by, at, root, boot: boot() })?;
            fault::step(|| "record".into())?;
            std::fs::rename(&new, &path)?;
            // Its number is not given again then, whatever a power cut takes of it.
            File::open(&self.dir)?.sync_all()?;
            let tips = || tips.iter().filter(|(name, _)| !name.starts_with(UNDO_REFS));
            let words: String = tips().map(|(name, at)| format!("{at} {name}\n")).collect();
            let words = format!("Held while it runs\n\n{words}");
            self.hold(number, tips().map(|(_, at)| at.as_str()).collect(), None, &words)?;
            anyhow::Ok(it)
        };
        make().inspect_err(|_| drop(self.forget(&[number]))).with_context(nothing)
    }

    /// Under the record's own ref, so that git keeps it: these commits, and this tree.
    fn hold(&self, number: u64, commits: Vec<&str>, tree: Option<&str>, words: &str) -> Result<()> {
        fault::step(|| "record".into())?;
        let held = self.git.held_commit(commits, tree, words)?;
        let name = format!("{UNDO_REFS}u{number}");
        // Not a step of the command's own: nobody who watches is told.
        self.git.exec_plain(&[&SYNCED[..], &["update-ref", &name, &held]].concat(), &[], None).map(drop)
    }

    /// The ref first: one whose file is gone reads as a record that was lost.
    fn forget(&self, numbers: &[u64]) -> Result<()> {
        if numbers.is_empty() {
            return Ok(());
        }
        let script: String = numbers.iter().map(|n| format!("delete {UNDO_REFS}u{n}\n")).collect();
        self.git.exec_plain(&["update-ref", "--stdin"], &[], Some(&script))?;
        for n in numbers {
            match std::fs::remove_file(self.path(*n)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        Ok(())
    }

    /// Lets go what a checkout has beside its newest, what one that is gone had, and what changed nothing.
    /// Never one that cannot be read, nor the newest of all, whose number the next one follows.
    fn prune(&self, newest: u64) -> Result<()> {
        let mut left: BTreeMap<PathBuf, usize> = BTreeMap::new();
        let mut gone = Vec::new();
        for it in self.files(|n| n != newest)?.into_iter().rev() {
            let Entry { number, state, root, .. } = it.entry.clone();
            let empty = matches!(state, State::CutOff | State::Unread) && self.whole(it).is_none();
            if state == State::Unread && !empty {
                continue;
            }
            let more = left.entry(root.clone()).or_default();
            *more += 1;
            if *more >= KEPT || empty || (!root.exists() && matches!(state, State::Done | State::Undone)) {
                gone.push(number);
            }
        }
        self.forget(&gone)
    }

    /// Goes on with the file of a record.
    fn again(&self, number: u64) -> Result<Writing> {
        let path = self.path(number);
        let open = || {
            let text = std::fs::read_to_string(&path)?;
            let file = OpenOptions::new().append(true).open(&path)?;
            ensure!(is_free(|| file.try_lock(), FORKED), "another process has it open");
            // The half of a line that a kill left.
            let len = text.rfind('\n').map_or(0, |at| at + 1) as u64;
            file.set_len(len)?;
            anyhow::Ok(Writing { number, path: path.clone(), file, len })
        };
        open().with_context(|| format!("{} cannot be written, so nothing was undone", path.display()))
    }
}

impl Filed {
    fn unread(number: u64, path: PathBuf, why: &str, at: u64) -> Self {
        let told = Told {
            what: format!("{} cannot be read: {why}", path.display()),
            by_hand: format!(
                "{}. `rm -f '{}'; git update-ref -d {UNDO_REFS}u{number}` drops it",
                held_in(number),
                path.display()
            ),
        };
        let entry = Entry {
            number,
            what: "a record".into(),
            by: By::Command,
            at,
            root: PathBuf::new(),
            boot: None,
            way: Way::None(vec![told]),
            state: State::Unread,
            undoing: None,
        };
        Self { entry, steps: Vec::new(), blank: false }
    }

    fn parse(number: u64, text: &str) -> Result<Self> {
        // A line without an end was being written when the app was killed: what it says was not done yet.
        let mut lines = text.split_inclusive('\n').filter_map(|l| l.strip_suffix('\n'));
        let mut next = || {
            let line = lines.next()?;
            Some(serde_json::from_str::<Line>(line).context("damaged, or written by another version"))
        };
        let Some(Line::Begun { what, by, at, root, boot }) = next().transpose()? else {
            bail!("it does not begin as a record does");
        };
        let way = Way::None(Vec::new());
        let mut entry = Entry { number, what, by, at, root, boot, way, state: State::CutOff, undoing: None };
        let mut steps = Vec::new();
        while let Some(line) = next().transpose()? {
            match line {
                Line::Begun { .. } => bail!("it begins twice"),
                Line::Step(step) => steps.push(step),
                Line::Done(way) => (entry.way, entry.state) = (way, State::Done),
                Line::Undoing { plan, boot } => {
                    let undoing = Undoing { plan, back: false, boot };
                    (entry.undoing, entry.state) = (Some(undoing), State::UndoCutOff);
                }
                Line::Back { boot } => {
                    if let Some(it) = &mut entry.undoing {
                        (it.back, it.boot) = (true, boot);
                    }
                }
                Line::Kept => {
                    entry.undoing = None;
                    entry.state = match &entry.way {
                        Way::None(none) if none.is_empty() => State::CutOff,
                        _ => State::Done,
                    };
                }
                Line::Undone => entry.state = State::Undone,
            }
        }
        Ok(Self { entry, steps, blank: false })
    }
}

/// Takes the lock of a record's file: one that others who read may have too, or the one its operation holds.
fn is_free(take: impl Fn() -> std::result::Result<(), TryLockError>, wait: Duration) -> bool {
    let start = Instant::now();
    loop {
        match take() {
            Ok(()) => return true,
            Err(_) if start.elapsed() >= wait => return false,
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}

fn boot() -> Option<String> {
    crate::boot::id().map(str::to_string)
}

fn held_in(number: u64) -> String {
    format!("`git log {UNDO_REFS}u{number}` has the commits it held")
}

fn number(id: &str) -> Option<u64> {
    id.strip_prefix('u')?.parse().ok().filter(|n| format!("u{n}") == id)
}

fn way(wrote: Written) -> Option<Way> {
    match (wrote.stays, wrote.undo) {
        (stays, _) if !stays.is_empty() => Some(Way::None(stays)),
        (_, Some(undo)) => Some(Way::Back(Box::new(undo))),
        (_, None) => None,
    }
}

/// What was written down of some work.
#[derive(Debug, Default)]
pub struct Record {
    pub pushed: Vec<Pushed>,
    /// None where nothing was moved and the host was told nothing.
    pub entry: Option<Entry>,
    /// Whether anything moved here or on origin.
    pub moved: bool,
    /// Why its end could not be written down. It reads as cut off then, and can be undone as that.
    pub failed: Option<String>,
}

impl Record {
    /// The record, where it has a way back.
    pub fn back(self) -> Option<Entry> {
        self.entry.filter(|e| matches!(e.way, Way::Back(_)))
    }
}

/// Runs `work` with the repository for itself, and writes down what it moves and what it tells the host, each
/// before it does it. `what` names it, as its way back and the reflogs will.
pub fn recorded<T>(
    git: &Git,
    by: By,
    what: impl Into<String>,
    work: impl FnOnce(&Recording) -> T,
) -> Result<(T, Record)> {
    let what = what.into();
    let _lock = lock(&git.common_dir, &what)?;
    ensure!(git.root.exists(), "{} is gone since, so nothing was changed", git.root.display());
    let _why = moved::because(&what);
    let open = Open { git: git.clone(), what, by, writing: RefCell::default() };
    let log = Moved::begin(git, Some(open), false);
    let rec = Recording(git.clone());
    let out = catch_unwind(AssertUnwindSafe(|| work(&rec)));
    if let Err(panic) = &out
        && fault::is_stop(&**panic)
    {
        resume_unwind(out.err().expect("it is one"));
    }
    let record = ended(git, &log);
    match out {
        Ok(out) => Ok((out, record)),
        Err(panic) => resume_unwind(panic),
    }
}

/// Runs what only looks, as a plan does: it waits for nobody, has no record, and may move nothing.
pub fn reading<T>(git: &Git, work: impl FnOnce(&Recording) -> T) -> T {
    let _reads = Moved::begin(git, None, true);
    work(&Recording(git.clone()))
}

fn ended(git: &Git, moved: &Rc<Moved>) -> Record {
    let writing = moved.record().and_then(|open| open.writing.take());
    let Some(mut writing) = writing else { return Record::default() };
    let number = writing.number;
    let mut record = Record::default();
    let end = || {
        if let Some(why) = moved.lost() {
            bail!("{why}");
        }
        let journal = Journal::of(git)?;
        let wrote = git.written_in(&moved.log(), &crate::stack::shared_branches(git), false)?;
        (record.pushed, record.moved) = (wrote.pushed.clone(), wrote.undo.is_some());
        let Some(way) = way(wrote) else { return journal.forget(&[number]) };
        writing.write(&Line::Done(way.clone()))?;
        drop(writing);
        // All the tips there were are still held where this fails.
        let held = match &way {
            Way::Back(undo) => undo.held(git, |on, tree| journal.hold(number, on, tree, ENDED)),
            Way::None(_) => journal.hold(number, Vec::new(), None, ENDED),
        };
        if let Err(e) = held {
            tracing::warn!(target: "murdock::stack", "holding what u{number} needs alone: {e:#}");
        }
        record.entry = journal.named(&format!("u{number}"))?;
        if let Err(e) = journal.prune(number) {
            tracing::warn!(target: "murdock::stack", "letting old records go: {e:#}");
        }
        anyhow::Ok(())
    };
    if let Err(e) = end() {
        tracing::warn!(target: "murdock::stack", "ending the record u{number}: {e:#}");
        record.failed = Some(format!("{e:#}"));
        let cut_off = Journal::of(git).and_then(|j| j.named(&format!("u{number}")));
        record.entry = cut_off.ok().flatten();
    }
    record
}

/// Why the undo of `entry` fits no longer, asked as `undo` asks it. None where it does, or where something else is in
/// its way that may go again, as an edit in a checkout.
pub fn overtaken(git: &Git, entry: &Entry) -> Option<String> {
    let id = entry.id();
    let why = match Journal::of(git).and_then(|j| j.named(&id)).ok()? {
        None => return Some(format!("{id} is gone")),
        Some(now) if now.state == State::Undone => return Some(format!("{id} was undone already")),
        Some(now) => now.check(git).err()?,
    };
    why.downcast_ref::<Overtaken>().map(|why| why.0.clone())
}

/// Puts back what the command of a record changed, or goes on with that where it was cut off. Where it cannot
/// even begin nothing is changed, and once it has it says what is left and how to go on.
pub fn undo(git: &Git, entry: &Entry) -> Result<Vec<String>> {
    let id = entry.id();
    let command = format!("{CLI} undo {id}");
    let _lock = lock(&git.common_dir, &command)?;
    let _why = moved::because(&command);
    let journal = Journal::of(git)?;
    let entry = journal.named(&id)?.with_context(|| format!("{id} is gone; nothing was undone"))?;
    ensure!(entry.state != State::Undone, "{id} was undone already; nothing was changed");
    entry.in_turn(git)?;
    let earlier = entry.of_an_earlier_start();
    let (plan, here) = match (entry.undoing, entry.way) {
        (Some(Undoing { plan, back: false, .. }), _) => (plan, Here::NotYet),
        (Some(Undoing { plan, .. }), _) => (plan, if earlier { Here::BackUnlessLost } else { Here::Back }),
        (None, Way::Back(undo)) => (undo.plan(git)?, Here::NotYet),
        (None, Way::None(told)) => {
            let why: Vec<String> = told.into_iter().map(|t| t.what).collect();
            bail!("{id} cannot be undone, and nothing was changed: {}", why.join("; "))
        }
    };
    if earlier {
        plan.has_one_of_each_rename(git).with_context(|| format!("{id} cannot be undone as it is"))?;
    }
    let again = entry.state != State::Done;
    let mut writing = journal.again(entry.number)?;
    if entry.state != State::UndoCutOff {
        let begun = writing.write(&Line::Undoing { plan: plan.clone(), boot: boot() });
        begun.context("nothing was put back, as what is about to be done could not be written down")?;
    }
    let mut run = plan.run(git, again, here);
    let out = run.finish(|| writing.write(&Line::Back { boot: boot() }));
    match out {
        Ok(said) => {
            writing.write(&Line::Undone).with_context(|| {
                format!(
                    "all of {id} was put back, and that could not be written down: `{command}` again ends it"
                )
            })?;
            Ok(said)
        }
        Err(e) if run.changed().is_empty() && entry.state != State::UndoCutOff => {
            // Where this is not written either, the undo reads as cut off, and goes on from nothing.
            let _ = writing.write(&Line::Kept);
            Err(e)
        }
        Err(e) => Err(e.context(format!(
            "{id} is only half undone: {}. `{command}` again goes on from there",
            match run.changed() {
                [] => "nothing more was put back".to_string(),
                some => some.join(", "),
            }
        ))),
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    impl Entry {
        pub fn of_a_test(what: &str, by: By) -> Self {
            let way = Way::None(vec![Told { what: "a test".into(), by_hand: "nothing".into() }]);
            let (root, state) = (PathBuf::new(), State::Done);
            Self { number: 0, what: what.into(), by, at: 1, root, boot: None, way, state, undoing: None }
        }
    }

    fn journal() -> (tempfile::TempDir, Journal) {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("work");
        let sh = |args: &[&str]| {
            let who = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgSign=false"];
            let out = std::process::Command::new("git").current_dir(dir.path()).args(who).args(args).status();
            assert!(out.unwrap().success());
        };
        sh(&["init", "-q", "work"]);
        sh(&["-C", "work", "commit", "-q", "--allow-empty", "-m", "one"]);
        let git = Git::open(&at).unwrap();
        (dir, Journal::of(&git).unwrap())
    }

    fn make(git: &Git, name: &str) -> Entry {
        let made = recorded(git, By::Command, name, |git| git.run(&args!["branch", "--", not_a_rev(name)]));
        let (out, record) = made.unwrap();
        out.unwrap();
        record.back().unwrap()
    }

    #[test]
    fn each_checkout_keeps_its_own_and_no_number_comes_again() {
        let (dir, j) = journal();
        let beside = dir.path().join("beside");
        let at = beside.to_string_lossy().into_owned();
        j.git.run(&args!["worktree", "add", "-q", "-b", "beside", not_a_rev(at)]).unwrap();
        let there = Git::open(&beside).unwrap();
        let root = j.git.root();
        assert!(j.newest(root).unwrap().is_none());
        assert_eq!(make(&there, "theirs").id(), "u1");
        for n in 0..KEPT + 3 {
            make(&j.git, &format!("b{n}"));
        }
        let held = || j.git.run(&args!["for-each-ref", not_a_rev(UNDO_REFS)]).unwrap().lines().count();
        assert_eq!((j.list().unwrap().len(), held()), (KEPT + 1, KEPT + 1));
        assert_eq!(j.named("u1").unwrap().unwrap().what, "theirs", "a busy checkout pushed out another's");
        let newest = j.newest(root).unwrap().unwrap();
        assert_eq!(newest.what, format!("b{}", KEPT + 2));
        undo(&j.git, &newest).unwrap();
        assert_eq!(j.newest(root).unwrap().unwrap().what, format!("b{}", KEPT + 1));
        assert!(undo(&j.git, &newest).unwrap_err().to_string().contains("undone already"));
        j.git.remove_worktree(&beside).unwrap();
        let next = make(&j.git, "again");
        assert!(next.number > newest.number, "{} came again", next.id());
        assert!(j.named("u1").unwrap().is_none(), "its checkout is gone");
    }

    #[test]
    fn work_that_fails_or_panics_is_written_down_too() {
        let (_dir, j) = journal();
        let branch = |git: &Recording, name: &str| git.run(&args!["branch", "--", not_a_rev(name)]).map(drop);
        let (out, record) = recorded(&j.git, By::Window, "half", |git| {
            branch(git, "a")?;
            anyhow::bail!("then it broke")
        })
        .unwrap();
        assert!(anyhow::Result::<()>::is_err(&out) && record.back().is_some());
        let broke = catch_unwind(|| {
            let _ = recorded(&j.git, By::Window, "worse", |git| {
                branch(git, "b").unwrap();
                panic!("a test")
            });
        });
        assert!(broke.is_err());
        let newest = j.newest(j.git.root()).unwrap().unwrap();
        assert!(newest.what == "worse" && matches!(newest.way, Way::Back(_)));
    }

    #[test]
    fn what_the_host_was_told_leaves_no_way_back() {
        let (_dir, j) = journal();
        let it = Told { what: "it opened #1 on the host".into(), by_hand: "decline it".into() };
        let tell = |how: Option<&Told>, makes: Option<&str>| {
            let work = |git: &Recording| {
                tells(&Told { what: "it may have opened a pull request".into(), ..it.clone() }).unwrap();
                told(how);
                makes.map(|b| git.run(&args!["branch", "--", not_a_rev(b)]).unwrap());
            };
            recorded(&j.git, By::Phone, "open", work).unwrap().1
        };
        assert_eq!(tell(Some(&it), Some("a")).entry.unwrap().way, Way::None(vec![it.clone()]));
        assert!(tell(Some(&it), None).entry.is_none(), "nothing moved here");
        assert!(tell(None, None).entry.is_none(), "the host refused");
        assert!(recorded(&j.git, By::Phone, "look", |_| ()).unwrap().1.entry.is_none());
        assert!(
            reading(&j.git, |git| git.run(&args!["branch", "--", "b"])).is_err() && !j.git.branch_exists("b")
        );
        assert_eq!(j.numbers().unwrap(), [1], "what did nothing left a file");
    }

    #[test]
    fn one_that_ends_while_it_is_read_is_not_cut_off() {
        let (_dir, j) = journal();
        for _ in 0..5 {
            let mut writing = j.begin("long", By::Command).unwrap();
            // It takes so long to read that its end falls in between.
            for _ in 0..5_000 {
                writing.write(&Line::Step(moved::Line::Followed)).unwrap();
            }
            let (number, its) = (writing.number, Journal::of(&j.git).unwrap());
            let (begun, reads) = std::sync::mpsc::channel();
            let read = crate::work::spawn("test", move || {
                let state = || its.read(number, Duration::ZERO).unwrap().unwrap().entry.state;
                std::iter::repeat_with(state)
                    .inspect(|_| begun.send(()).unwrap_or_default())
                    .find(|s| *s != State::Running)
            });
            reads.recv().unwrap();
            writing.write(&Line::Done(Way::None(Vec::new()))).unwrap();
            drop(writing);
            assert_eq!(read.join().unwrap(), Some(State::Done));
        }
    }

    #[test]
    fn one_that_was_cut_off_is_not_running_while_another_thread_starts_a_git() {
        let (_dir, j) = journal();
        let writing = j.begin("cut", By::Command).unwrap();
        let state = |n| j.read(n, Duration::ZERO).unwrap().unwrap().entry.state;
        // As a child has it from its fork until it runs git.
        let (number, _forked) = (writing.number, writing.file.try_clone().unwrap());
        assert_eq!(state(number), State::Running);
        drop(writing);
        assert_eq!(state(number), State::CutOff);
    }

    #[test]
    fn a_way_back_that_cannot_be_written_stops_the_command_before_it_begins() {
        let (_dir, j) = journal();
        std::fs::create_dir_all(j.dir.parent().unwrap()).unwrap();
        std::fs::write(&j.dir, "in its way").unwrap();
        let work = |git: &Recording| git.run(&args!["branch", "--", "a"]).map(drop);
        let e = recorded(&j.git, By::Command, "branch", work).unwrap().0.unwrap_err();
        assert!(format!("{e:#}").contains("nothing was changed"), "{e:#}");
        assert!(!j.git.branch_exists("a"));
    }
}
