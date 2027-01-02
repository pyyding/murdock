//! What a command does, written down as it does it: the refs it moves, what it does to its own checkout, the
//! worktrees it removes, and what it tells the host. Each line is in its record (`journal`) before the step it
//! is of, so that one cut off halfway is read the same way as one that ended.
//!
//! Every git runs through `Git`, and the words of one say what it can move: that is read before and after it,
//! as others work in the same repository with gits of their own. What a person's hook moves besides is not
//! among it, and is left alone. Every write to a host goes through `forge::cache::Cached`, which says here what
//! it is about to tell.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use super::{Git, args, is_full_id, journal::Open, not_a_rev, rev::line};

const HEADS: &str = "refs/heads/";

pub(super) type At = Option<String>;

/// Each ref, from where to where.
type Steps = Vec<(String, At, At)>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Line {
    /// A git is about to run that may move these, each from where, and where to as far as its words say (an
    /// empty one is gone), or change what is checked out.
    Moves {
        refs: Steps,
        checkout: Option<Found>,
    },
    /// What became of it: from where to where.
    Moved {
        refs: Steps,
        checkout: Option<(Checkout, Checkout)>,
    },
    /// These checkouts are about to follow their branches.
    Follow(Vec<Files>),
    Followed,
    Worktree(PathBuf),
    Tells(Told),
    /// What the host took, or nothing where it refused.
    Told(Option<Told>),
    /// A branch that was found merged on the host, by whom ever.
    Landed(String),
}

/// What is checked out: `HEAD` as a full branch ref or a commit, and the tree of the index, where that has no
/// conflict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Checkout {
    pub head: Option<String>,
    pub index: Option<String>,
}

/// A checkout as a git found it and where its branch was, with whether that git touches files, and whose it
/// makes them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Found {
    at: Checkout,
    on: At,
    files: bool,
    /// None where that is the commit it was on.
    from: At,
    to: At,
}

impl Found {
    /// Whether the checkout is on another branch or commit by now.
    fn is_left(&self, git: &Git) -> bool {
        let head = git.head_now();
        let tip =
            head.as_ref().filter(|head| head.starts_with(HEADS)).and_then(|head| git.data_ref_tip(head));
        head != self.at.head || tip != self.on
    }
}

/// A checkout whose index and files go from one tree to another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Files {
    pub root: PathBuf,
    pub from: String,
    pub to: String,
}

/// One change of what is checked out. A commit is made of the index alone: the files stay a person's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Leg {
    pub found: Checkout,
    pub left: Checkout,
    pub files: bool,
}

/// Something undo cannot take back, and how a person does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    pub what: String,
    pub by_hand: String,
}

/// The lines of one command, and where it ran.
#[derive(Debug, Clone)]
pub(super) struct Log {
    pub root: PathBuf,
    pub lines: Vec<Line>,
}

impl Log {
    /// What the last git was about to do, where nothing says that it ended.
    fn pending(&self) -> Option<(&Steps, &Option<Found>)> {
        match self.lines.iter().rfind(|l| matches!(l, Line::Moves { .. } | Line::Moved { .. })) {
            Some(Line::Moves { refs, checkout }) => Some((refs, checkout)),
            _ => None,
        }
    }

    /// What the host was told. One it was about to be told, with no word of how that went, it may have been.
    pub fn told(&self) -> Vec<Told> {
        let mut all: Vec<Told> = Vec::new();
        for (n, line) in self.lines.iter().enumerate() {
            match line {
                Line::Told(Some(it)) => all.push(it.clone()),
                Line::Tells(it) if !self.lines[n..].iter().any(|l| matches!(l, Line::Told(_))) => {
                    all.push(it.clone());
                }
                _ => {}
            }
        }
        all.dedup();
        all
    }

    /// The branches that were found merged on the host.
    pub fn landed(&self) -> Vec<String> {
        let landed = |line: &Line| match line {
            Line::Landed(b) => Some(b.clone()),
            _ => None,
        };
        self.lines.iter().filter_map(landed).collect()
    }

    /// The worktrees that went.
    pub fn worktrees(&self) -> Vec<PathBuf> {
        let gone = |line: &Line| match line {
            Line::Worktree(path) if !path.exists() => Some(path.clone()),
            _ => None,
        };
        self.lines.iter().filter_map(gone).collect()
    }

    /// The checkouts that may have stopped between two trees. `open` as for `checkout`.
    pub fn unfinished(&self, git: &Git, open: bool) -> Result<Vec<Files>> {
        let mut out = Vec::new();
        for (n, line) in self.lines.iter().enumerate() {
            match line {
                Line::Follow(files) => out.extend(files.iter().map(|files| (n, files.clone()))),
                // One that could not be followed is left as it is by the next.
                Line::Followed => {
                    let last = out.last().map(|(n, _)| *n);
                    out.retain(|(n, _)| Some(*n) != last);
                }
                _ => {}
            }
        }
        let mut out: Vec<Files> = out.into_iter().map(|(_, files)| files).collect();
        if let Some((_, Some(found))) = self.pending()
            && let Some(to) = found.to.as_ref().filter(|_| found.files)
        {
            // Git writes the files first, then the index, and then where the checkout is.
            let it = (!found.is_left(git)).then(|| self.between(git, found, to, open)).transpose()?;
            out.retain(|it| it.root != self.root || it.to != *to);
            out.extend(it);
        }
        Ok(out)
    }

    /// What a git takes the index and the files here between. What was staged is in both. Who only reads gets the
    /// commits, as those trees would have to be written.
    fn between(&self, git: &Git, found: &Found, to: &str, open: bool) -> Result<Files> {
        let at = &found.at;
        let detached = at.head.as_ref().filter(|head| !head.starts_with(HEADS));
        let from = found.from.as_ref().or(found.on.as_ref()).or(detached).or(at.index.as_ref());
        let from = from.context("no commit to go back to")?;
        let it = Files { root: self.root.clone(), from: from.clone(), to: to.to_string() };
        let Some(index) = at.index.as_ref().filter(|_| !open) else { return Ok(it) };
        // Git does not go where what is staged is in the way.
        let to = git.staged_onto(index, &it).or_else(|_| git.tree_of(to))?;
        Ok(Files { from: index.clone(), to, ..it })
    }

    /// How a git that was cut off left the checkout. What somebody staged since is not its doing: an undo that took it
    /// for that would throw it away.
    fn left(&self, git: &Git, found: &Found, open: bool) -> Result<Checkout> {
        let head = git.head_now();
        let as_found = || Ok(Checkout { head: head.clone(), index: found.at.index.clone() });
        // A merge or a rebase that is halfway is only named here: while it is, an undo is refused.
        if found.files && found.to.is_none() && git.in_progress()?.is_some() {
            return if open { Ok(git.checkout_seen(&found.at)) } else { git.checkout_now() };
        }
        let (moved, asked) = (found.is_left(git), found.to.as_ref().filter(|_| found.files));
        let to = match (moved, asked) {
            // One that goes to another branch and touches no file leaves what is staged as it was.
            (true, None) if !found.files && head != found.at.head => return as_found(),
            // A commit takes in what its hooks staged too, and a merge or a rebase begins with nothing staged.
            (true, None) => return Ok(Checkout { head, index: Some(git.tree_of("HEAD")?) }),
            // A person may have gone on to another branch, and took what was staged along.
            (true, Some(_)) => git.rev_parse("HEAD")?,
            (false, Some(to)) => to.clone(),
            (false, None) => return as_found(),
        };
        if found.at.index.is_none() {
            return as_found();
        }
        let it = self.between(git, found, &to, open)?;
        // Where all it takes along was staged over nobody can tell, and the undo finds that in its way.
        match moved || git.index_went(&it)? || git.is_staged_over(&it)? {
            false => as_found(),
            true => Ok(Checkout { head, index: Some(if open { String::new() } else { it.to }) }),
        }
    }

    /// The checkout, change by change, or none where somebody else changed it between two of them. `open` where
    /// what the last one left is only looked at.
    pub fn checkout(&self, git: &Git, open: bool) -> Result<Option<Vec<Leg>>> {
        let mut legs: Vec<Leg> = Vec::new();
        let mut files = false;
        for line in &self.lines {
            match line {
                Line::Moves { checkout: Some(found), .. } => files = found.files,
                Line::Moved { checkout: Some((found, left)), .. } => {
                    legs.push(Leg { found: found.clone(), left: left.clone(), files });
                }
                _ => {}
            }
        }
        if let Some((_, Some(found))) = self.pending() {
            let left = self.left(git, found, open)?;
            legs.push(Leg { found: found.at.clone(), left, files });
        }
        Ok(legs.windows(2).all(|two| two[0].left == two[1].found).then_some(legs))
    }

    /// Where the branch that it found checked out was when it began: before its own first move of that, too.
    pub fn on(&self) -> At {
        let (n, found) = self.lines.iter().enumerate().find_map(|(n, line)| match line {
            Line::Moves { checkout: Some(found), .. } => Some((n, found)),
            _ => None,
        })?;
        let moved = self.lines[..n].iter().find_map(|line| match line {
            Line::Moved { refs, .. } => refs.iter().find(|(name, ..)| Some(name) == found.at.head.as_ref()),
            _ => None,
        });
        moved.map_or_else(|| found.on.clone(), |(_, from, _)| from.clone())
    }

    /// By ref, from where to where. More than one for a ref means that somebody else moved it in between.
    /// `now` is where a ref is: what a git that was cut off came to.
    pub fn by_ref(&self, now: &BTreeMap<String, String>) -> BTreeMap<String, Vec<(At, At)>> {
        let mut steps: Steps = Vec::new();
        for line in &self.lines {
            if let Line::Moved { refs, .. } = line {
                steps.extend(refs.iter().cloned());
            }
        }
        if let Some((refs, _)) = self.pending() {
            for (name, from, to) in refs {
                // What origin has is asked of it once that is put back. It may have taken this.
                let aim = to.clone().filter(|to| name.starts_with("refs/remotes/") && !to.is_empty());
                let at = aim.or_else(|| now.get(name).cloned());
                steps.push((name.clone(), from.clone(), at));
            }
        }
        let mut all: BTreeMap<String, Vec<(At, At)>> = BTreeMap::new();
        for (name, from, to) in steps {
            let runs = all.entry(name).or_default();
            match runs.last_mut() {
                Some((_, at)) if *at == from => *at = to,
                _ => runs.push((from, to)),
            }
        }
        all.retain(|_, runs| {
            runs.retain(|(from, to)| from != to);
            !runs.is_empty()
        });
        all
    }
}

/// What this thread does in one repository since it was begun. A command runs on one thread, and the app runs
/// several beside each other.
#[derive(Debug)]
pub(super) struct Moved {
    common_dir: PathBuf,
    root: PathBuf,
    lines: RefCell<Vec<Line>>,
    record: Option<Open>,
    /// Why what became of a step could not be noted. It is worked out later, as for one that was cut off, and so
    /// it is the last.
    lost: RefCell<Option<String>>,
    /// What would move something here, or tell the host, is refused.
    reads: bool,
}

thread_local! {
    static LIVE: RefCell<Vec<Weak<Moved>>> = const { RefCell::new(Vec::new()) };
    static WHY: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Until it goes, the reflogs of what this thread moves say `why`.
pub(super) struct Because(Option<String>);

pub(super) fn because(why: &str) -> Because {
    let cli = crate::brand::CLI;
    let why = if why.starts_with(cli) { why.to_string() } else { format!("{cli}: {why}") };
    Because(WHY.replace(Some(why.replace('\n', " "))))
}

impl Drop for Because {
    fn drop(&mut self) {
        WHY.set(self.0.take());
    }
}

/// These words of a git, with why it moves a ref where it takes that.
pub(super) fn with_why(args: &[&str]) -> Option<Vec<String>> {
    let why = WHY.with_borrow(Clone::clone)?;
    match args {
        ["update-ref", rest @ ..] if !rest.contains(&"-m") => {
            Some(["update-ref", "-m", &why].iter().chain(rest).map(|w| w.to_string()).collect())
        }
        _ => None,
    }
}

/// Notes in every record this thread is writing that the host is about to be told something, and that it
/// was. Not told where it cannot be written down.
pub(crate) fn tells(it: &Told) -> Result<()> {
    live().iter().try_for_each(|m| m.about_to(Line::Tells(it.clone())))
}

pub(crate) fn told(it: Option<&Told>) {
    for m in live() {
        m.note(Line::Told(it.cloned()));
    }
}

/// Something for a person to do that no write to the host says. One whose answer is still out stays said too.
pub(crate) fn leaves(it: &Told) {
    for m in live() {
        let out = match m.lines.borrow().iter().rfind(|l| matches!(l, Line::Tells(_) | Line::Told(_))) {
            Some(Line::Tells(out)) => Some(out.clone()),
            _ => None,
        };
        out.iter().chain([it]).for_each(|it| m.note(Line::Told(Some(it.clone()))));
    }
}

pub(crate) fn landed(branch: &str) {
    for m in live() {
        m.note(Line::Landed(branch.to_string()));
    }
}

fn live() -> Vec<Rc<Moved>> {
    LIVE.with_borrow(|all| all.iter().filter_map(Weak::upgrade).collect())
}

impl Moved {
    pub(super) fn begin(git: &Git, record: Option<Open>, reads: bool) -> Rc<Self> {
        let it = Rc::new(Self {
            common_dir: git.common_dir.clone(),
            root: git.root.clone(),
            lines: RefCell::default(),
            record,
            lost: RefCell::default(),
            reads,
        });
        LIVE.with_borrow_mut(|all| {
            all.retain(|w| w.strong_count() > 0);
            all.push(Rc::downgrade(&it));
        });
        it
    }

    pub(super) fn log(&self) -> Log {
        Log { root: self.root.clone(), lines: self.lines.borrow().clone() }
    }

    pub(super) fn record(&self) -> Option<&Open> {
        self.record.as_ref()
    }

    /// On disk before the step it is of: that is not made where this is an error.
    fn about_to(&self, line: Line) -> Result<()> {
        ensure!(!self.reads, "this only looks, and was about to change something; nothing was changed");
        if let Some(why) = self.lost() {
            bail!("the step before this one could not be written down: {why}");
        }
        if let Some(record) = &self.record {
            record.about_to(&line)?;
        }
        self.lines.borrow_mut().push(line);
        Ok(())
    }

    fn note(&self, line: Line) {
        match self.record.as_ref().map_or(Ok(()), |record| record.note(&line)) {
            Ok(()) => self.lines.borrow_mut().push(line),
            Err(e) => self.lose(&e),
        }
    }

    fn lose(&self, why: &anyhow::Error) {
        self.lost.borrow_mut().get_or_insert(format!("{why:#}"));
    }

    pub(super) fn lost(&self) -> Option<String> {
        self.lost.borrow().clone()
    }
}

/// A ref a git may move, with what its words say of it: where it is to be, and where to.
struct May {
    name: String,
    from: Option<At>,
    to: Option<At>,
    /// What a push sends there, a commit or the ref that is at it, and its lease: `:` and where origin has it,
    /// or nothing where that is as it was last seen.
    sent: Option<(String, Option<String>)>,
}

impl Git {
    /// Runs one git, with what it may move written down before it, and what it moved after, for whoever
    /// watches this repository.
    pub(super) fn watched<T>(
        &self,
        args: &[&str],
        stdin: Option<&str>,
        run: impl FnOnce() -> Result<T>,
        went_well: impl FnOnce(&T) -> bool,
    ) -> Result<T> {
        let live = self.watching();
        if live.is_empty() {
            return run();
        }
        let mut may = self.may_move(args, stdin);
        let here = live.iter().any(|m| m.root == self.root) && moves_the_checkout(args);
        if may.is_empty() && !here {
            return run();
        }
        let found = here.then(|| self.checkout_now()).transpose()?;
        let between = match (after_settings(args), found.as_ref().and_then(|at| at.index.as_deref())) {
            (["apply", how @ ..], Some(index)) => {
                (Some(index.to_string()), Some(self.patched(index, how, stdin.unwrap_or_default())?))
            }
            _ => files_between(args),
        };
        let head = found.as_ref().and_then(|at| at.head.as_ref());
        let sent = may.iter().filter_map(|m| Some(&m.sent.as_ref()?.0)).filter(|it| it.starts_with(HEADS));
        let asked = may.iter().filter(|m| m.from.is_none()).map(|m| &m.name);
        let mut before = self.refs_at(asked.chain(sent).chain(head));
        let on = head.and_then(|head| before.get(head)).cloned();
        let refs = may.iter().map(|m| {
            let at = m.from.clone().unwrap_or_else(|| before.get(&m.name).cloned());
            let aim = m.sent.as_ref().map(|(it, _)| before.get(it).unwrap_or(it).clone());
            let lease = m.sent.as_ref().and_then(|(_, lease)| lease.as_ref()?.strip_prefix(':'));
            (m.name.clone(), lease.map_or(at, id_of), m.to.clone().map(Option::unwrap_or_default).or(aim))
        });
        let refs: Vec<_> = refs.collect();
        let unleased = may.iter().filter(|m| matches!(m.sent, Some((_, None)))).map(|m| &m.name).next();
        let unleased = unleased.map(|name| Told {
            what: format!("it may have pushed {}", name.trim_start_matches("refs/remotes/")),
            by_hand: "`git fetch` shows where it is, and `git reflog` in it where it was".into(),
        });
        for watch in &live {
            let checkout = found.as_ref().filter(|_| watch.root == self.root).map(|at| Found {
                at: at.clone(),
                on: on.clone(),
                files: moves_files(args),
                from: between.0.clone(),
                to: between.1.clone(),
            });
            unleased.iter().try_for_each(|it| watch.about_to(Line::Tells(it.clone())))?;
            watch.about_to(Line::Moves { refs: refs.clone(), checkout })?;
        }
        let out = run();
        // `update-ref` moves all it is told to, or nothing.
        if !out.as_ref().is_ok_and(went_well) {
            may.retain(|m| m.to.is_none());
        }
        let checkout = match found.map(|found| anyhow::Ok((found, self.checkout_now()?))).transpose() {
            Ok(checkout) => checkout,
            Err(e) => {
                live.iter().for_each(|watch| watch.lose(&e));
                return out;
            }
        };
        let mut after = self.refs_at(may.iter().filter(|m| m.to.is_none()).map(|m| &m.name));
        let refs = may.into_iter().map(|May { name, from, to, .. }| {
            let from = from.unwrap_or_else(|| before.remove(&name));
            let to = to.unwrap_or_else(|| after.remove(&name));
            (name, from, to)
        });
        let refs: Vec<_> = refs.collect();
        for watch in &live {
            let checkout = checkout.clone().filter(|_| watch.root == self.root);
            watch.note(Line::Moved { refs: refs.clone(), checkout });
            if unleased.is_some() {
                watch.note(Line::Told(None));
            }
        }
        out
    }

    fn watching(&self) -> Vec<Rc<Moved>> {
        live().into_iter().filter(|m| m.common_dir == self.common_dir).collect()
    }

    /// These checkouts follow a move of their branches, which is made next.
    pub(super) fn will_follow(&self, files: &[Files]) -> Result<()> {
        match files {
            [] => Ok(()),
            files => self.watching().iter().try_for_each(|m| m.about_to(Line::Follow(files.to_vec()))),
        }
    }

    pub(super) fn all_followed(&self) {
        for watch in self.watching() {
            watch.note(Line::Followed);
        }
    }

    pub(super) fn will_remove_worktree(&self, path: &Path) -> Result<()> {
        self.watching().iter().try_for_each(|m| m.about_to(Line::Worktree(path.to_path_buf())))
    }

    /// An error where git cannot say, as on a full disk: what cannot be noted is not begun.
    pub(super) fn checkout_now(&self) -> Result<Checkout> {
        let index = match self.index_tree() {
            Ok(tree) => Some(tree),
            Err(e) if format!("{e:#}").contains(": unmerged (") => None,
            Err(e) => return Err(e.context("what is staged cannot be read")),
        };
        Ok(Checkout { head: self.head_now(), index })
    }

    /// The same for who only reads: an index that is another one now is said as an empty name, as the name of
    /// its tree takes a copy, and git writing that tree.
    fn checkout_seen(&self, found: &Checkout) -> Checkout {
        let same = |tree: &&String| {
            self.exec_plain(&["diff-index", "--cached", "--quiet", tree, "--"], &[], None).is_ok()
        };
        let index = found.index.as_ref().map(|tree| Some(tree).filter(same).cloned().unwrap_or_default());
        Checkout { head: self.head_now(), index }
    }

    /// The branch that is checked out, as its full ref, or the commit.
    pub(super) fn head_now(&self) -> Option<String> {
        let ask = |words: &[&str]| self.exec_plain(words, &[], None).ok().map(|s| s.trim_end().to_string());
        ask(&["symbolic-ref", "-q", "HEAD"]).or_else(|| ask(&["rev-parse", "-q", "--verify", "HEAD"]))
    }

    /// The tree of the index, read from a copy: writing it must not touch the one a person works with. Whoever
    /// asks has the repository's lock, so that one name does, and a copy left by a kill is written over.
    pub(super) fn index_tree(&self) -> Result<String> {
        let copy = self.index_scratch()?;
        let index = self.git_dir.join("index");
        if index.exists() {
            std::fs::copy(&index, &copy)?;
        }
        self.written_from(&copy, &[])
    }

    /// The tree an index of `tree` comes to where its commit goes from one to another, as git takes it.
    fn staged_onto(&self, tree: &str, it: &Files) -> Result<String> {
        let copy = self.index_scratch()?;
        let words: [&[&str]; 2] = [&["read-tree", tree], &["read-tree", "-m", "-i", &it.from, &it.to]];
        self.written_from(&copy, &words.map(|words| (words, None)))
    }

    /// The tree an index of `tree` comes to by a `git apply` of these words. Where that fails, so would the real one.
    fn patched(&self, tree: &str, how: &[&str], patch: &str) -> Result<String> {
        let copy = self.index_scratch()?;
        let how = how.iter().filter(|w| **w != "--index");
        let words: Vec<&str> = ["apply", "--cached"].iter().chain(how).copied().collect();
        self.written_from(&copy, &[(&["read-tree", tree], None), (&words, Some(patch))])
    }

    /// The tree of the index at `copy` after `first`. That file goes.
    fn written_from(&self, copy: &Path, first: &[(&[&str], Option<&str>)]) -> Result<String> {
        let env = [("GIT_INDEX_FILE", &*copy.to_string_lossy())];
        // A record names it: what it adds to what git has goes to the disk before that does.
        let write: &[&str] = &["-c", "core.fsync=loose-object", "write-tree"];
        let run = |words: &[&str], stdin| self.exec_plain(words, &env, stdin);
        let begun = first.iter().try_for_each(|(words, stdin)| run(words, *stdin).map(drop));
        let tree = begun.and_then(|()| run(write, None));
        let _ = std::fs::remove_file(copy);
        tree.map(|t| t.trim_end().to_string())
    }

    /// Where a copy of the index goes, with nothing there.
    fn index_scratch(&self) -> Result<PathBuf> {
        let dir = self.common_dir.join(crate::brand::ID);
        std::fs::create_dir_all(&dir)?;
        let copy = dir.join("index");
        let _ = std::fs::remove_file(copy.with_extension("lock"));
        let _ = std::fs::remove_file(&copy);
        Ok(copy)
    }

    fn refs_at<'a>(&self, of: impl Iterator<Item = &'a String>) -> HashMap<String, String> {
        let mut args = args!["for-each-ref", "--format=%(refname) %(objectname)"].to_vec();
        args.extend(of.map(not_a_rev));
        if args.len() == 2 {
            return HashMap::new();
        }
        // Not watched in turn: it moves nothing.
        let out = self.exec_plain(&line(&args), &[], None).unwrap_or_default();
        out.lines().filter_map(|l| l.split_once(' ')).map(|(n, at)| (n.to_string(), at.to_string())).collect()
    }

    /// The refs a git of these words moves. Not `fetch`: what origin has is not this command's doing.
    fn may_move(&self, args: &[&str], stdin: Option<&str>) -> Vec<May> {
        let args = after_settings(args);
        let asked = |name: String| May { name, from: None, to: None, sent: None };
        let branch = |b: &str| asked(format!("{HEADS}{b}"));
        let update = |name: &str, to: &str, from: Option<&str>| May {
            name: name.to_string(),
            from: from.filter(|f| f.is_empty() || is_full_id(f)).map(id_of),
            to: (id_of(to).is_none() || is_full_id(to)).then(|| id_of(to)),
            sent: None,
        };
        match args {
            ["update-ref", "--stdin"] => stdin
                .unwrap_or_default()
                .lines()
                .filter_map(|line| match line.split(' ').collect::<Vec<_>>()[..] {
                    ["update", name, to] => Some(update(name, to, None)),
                    ["update", name, to, from] => Some(update(name, to, Some(from))),
                    ["create", name, to] => Some(update(name, to, Some(""))),
                    ["delete", name, ..] => Some(update(name, "", None)),
                    _ => None,
                })
                .collect(),
            ["update-ref", "-d", name, from @ ..] => vec![update(name, "", from.first().copied())],
            ["update-ref", "--no-deref", ..] => Vec::new(),
            ["update-ref", "-m", _, name, to] => vec![update(name, to, None)],
            ["update-ref", name, to, from @ ..] => vec![update(name, to, from.first().copied())],
            ["branch", rest @ ..] => after_dashes(rest).iter().map(|b| branch(b)).collect(),
            ["checkout", "--quiet", "-b", name, ..] => vec![branch(name)],
            ["push", rest @ ..] => {
                let mut words = rest.iter().filter(|w| !w.starts_with('-'));
                let Some(remote) = words.next() else { return Vec::new() };
                let leases = || rest.iter().filter_map(|w| w.strip_prefix("--force-with-lease="));
                let sent = words.filter_map(|w| {
                    let (what, to) = w.split_once(':').unwrap_or((w, w));
                    let lease = leases().find_map(|l| l.strip_prefix(to)).map(str::to_string);
                    let name = format!("refs/remotes/{remote}/{}", to.strip_prefix(HEADS)?);
                    Some(May { sent: Some((what.to_string(), lease)), ..asked(name) })
                });
                sent.collect()
            }
            [what @ ("commit" | "merge" | "rebase"), rest @ ..] => {
                let here = self.head_now().unwrap_or_default();
                let mut all: Vec<String> = here.strip_prefix(HEADS).map(str::to_string).into_iter().collect();
                if *what == "rebase" {
                    all.extend(after_dashes(rest).last().map(|b| b.to_string()));
                }
                all.dedup();
                all.iter().map(|b| branch(b)).collect()
            }
            _ => Vec::new(),
        }
    }
}

/// Nothing for an empty one and for git's all zeros, which say that a ref is not there.
fn id_of(sha: &str) -> At {
    sha.bytes().any(|b| b != b'0').then(|| sha.to_string())
}

pub(super) fn after_settings<'a, 'b>(mut args: &'a [&'b str]) -> &'a [&'b str] {
    while let ["-c", _, rest @ ..] = args {
        args = rest;
    }
    args
}

/// Whether a git of these words changes a ref, a checkout or origin.
pub(super) fn changes(args: &[&str]) -> bool {
    match after_settings(args) {
        ["update-ref" | "push" | "checkout" | "commit" | "merge" | "rebase" | "apply" | "branch", ..] => true,
        ["read-tree", rest @ ..] => !rest.contains(&"-n"),
        ["symbolic-ref", rest @ ..] => !rest.contains(&"-q"),
        ["worktree", what, ..] => *what != "list",
        _ => false,
    }
}

/// Whether a git of these words can change `HEAD` or the index of the checkout it runs in.
fn moves_the_checkout(args: &[&str]) -> bool {
    match after_settings(args) {
        ["commit", ..] | ["symbolic-ref", "HEAD", _] | ["update-ref", "--no-deref", ..] => true,
        ["branch", rest @ ..] => rest.contains(&"-m"),
        ["checkout", ..] => true,
        args => moves_files(args),
    }
}

/// Whether one changes files besides: what a commit takes in, its index and a hook's, it leaves in them.
fn moves_files(args: &[&str]) -> bool {
    match after_settings(args) {
        ["checkout", "--quiet", "-b", _] => false,
        ["checkout" | "merge" | "rebase", ..] => true,
        ["read-tree", rest @ ..] => rest.contains(&"-u") && !rest.contains(&"-n"),
        ["apply", rest @ ..] => rest.contains(&"--index"),
        _ => false,
    }
}

/// Whose files one takes to whose, where its words say.
fn files_between(args: &[&str]) -> (At, At) {
    let (from, to) = match after_settings(args) {
        ["checkout", rest @ ..] => {
            let words: Vec<&str> = rest.iter().take_while(|w| **w != "--").copied().collect();
            (None, words.into_iter().rfind(|w| !w.starts_with('-')))
        }
        ["read-tree", "-m", "-u", from, to] => (Some(*from), Some(*to)),
        ["merge", "--ff-only", .., to] => (None, Some(*to)),
        _ => (None, None),
    };
    (from.map(str::to_string), to.map(str::to_string))
}

fn after_dashes<'a, 'b>(args: &'a [&'b str]) -> &'a [&'b str] {
    args.iter().position(|w| *w == "--").map_or(&[], |at| &args[at + 1..])
}
