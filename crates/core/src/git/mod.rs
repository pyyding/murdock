use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow, bail, ensure};

use crate::config::RepoRef;
use crate::forge::ProviderKind;
use crate::intel::deps::plain;
use crate::review::{self, Diff, Scope};

mod apart;
mod between;
mod brought;
pub mod copy;
pub mod fault;
mod fetch;
pub mod gone;
pub mod grep;
pub mod journal;
pub(crate) use brought::Stood;
mod kept;
pub(crate) mod layout;
mod lock;
pub mod look;
mod mounts;
mod moved;
pub mod own;
mod plumbing;
mod replay;
pub(crate) mod rev;
pub mod start;
pub mod submodules;
pub mod tags;
pub mod undo;
pub use fetch::NotThere;
pub(crate) use replay::not_in_git;
pub use replay::{Clash, InTheWay, Move, NotUpdated, Replay};
pub mod scan;
use between::{Listing, Want};
use plumbing::literal;
pub use rev::on_origin;
pub(crate) use rev::{Arg, args, not_a_rev};
pub use scan::{Checkout, checkouts_of};
use start::At;

#[derive(Debug, Clone)]
pub struct Git {
    root: PathBuf,
    git_dir: PathBuf,
    common_dir: PathBuf,
    /// Made by `object_store`, of what was fetched and nothing else.
    is_store: bool,
    conflicts: Arc<Mutex<HashMap<(String, String), bool>>>,
    /// How many commits one listing takes (`between`).
    reads: usize,
    /// As a git before 2.41, which does not know `%(ahead-behind)`.
    is_old: bool,
    /// More lay between the refs here than one listing takes, and `%(ahead-behind)` answered.
    unread: Arc<AtomicBool>,
    /// This git said that it knows no `merge-tree --merge-base`.
    takes_no_base: Arc<AtomicBool>,
}

const SQUASH_PROBES: usize = 50;

const CONFLICT_MEMO_CAP: usize = 4096;

const ANCESTRY_MEMO_CAP: usize = 200_000;

const LANDED_MEMO_CAP: usize = 4096;

const DATA_MEMO_CAP: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rebase {
    Done,
    Conflict(String),
}

/// What git began in a checkout and waits for a person to finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unfinished {
    Rebase,
    Merge,
    CherryPick,
}

impl Unfinished {
    fn verb(self) -> &'static str {
        match self {
            Unfinished::Rebase => "rebase",
            Unfinished::Merge => "merge",
            Unfinished::CherryPick => "cherry-pick",
        }
    }

    pub fn short(self) -> String {
        format!("{} in progress", self.verb())
    }

    /// The one sentence for it, whoever is asked.
    pub fn says(self) -> String {
        let verb = self.verb();
        format!("a {verb} is in progress; finish it (`git {verb} --continue` or `--abort`) first")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holds {
    pub own: usize,
    pub landed: bool,
}

#[derive(Default)]
pub struct Holdings(std::cell::RefCell<std::collections::HashMap<String, Holds>>);

impl Holdings {
    pub fn of(&self, git: &Git, branch: &str) -> Result<Holds> {
        if let Some(hit) = self.0.borrow().get(branch) {
            return Ok(*hit);
        }
        let holds = git.holds(branch)?;
        self.0.borrow_mut().insert(branch.to_string(), holds);
        Ok(holds)
    }

    /// One that cannot be read is left out, and says why where it is asked for alone.
    pub fn ask_all(&self, git: &Git, branches: &[String]) {
        let todo: Vec<&str> =
            branches.iter().filter(|b| !self.0.borrow().contains_key(*b)).map(String::as_str).collect();
        if todo.is_empty() {
            return;
        }
        if let Ok(answers) = git.holds_each(&todo) {
            for (b, holds) in todo.iter().zip(answers) {
                if let Ok(holds) = holds {
                    self.0.borrow_mut().insert(b.to_string(), holds);
                }
            }
            return;
        }
        let answers = crate::work::each("git", HOLDS_AT_ONCE, &todo, |b| git.holds(b));
        for (b, holds) in todo.iter().zip(answers) {
            if let Ok(holds) = holds.expect("holds does not panic") {
                self.0.borrow_mut().insert(b.to_string(), holds);
            }
        }
    }
}

pub const HOLDS_AT_ONCE: usize = 8;

#[derive(Default)]
pub struct Reach(std::cell::RefCell<std::collections::HashMap<String, usize>>);

impl Reach {
    pub fn of(&self, git: &Git, rev: &str) -> Result<usize> {
        if let Some(hit) = self.0.borrow().get(rev) {
            return Ok(*hit);
        }
        let n = git.count_reachable(rev)?;
        self.0.borrow_mut().insert(rev.to_string(), n);
        Ok(n)
    }

    pub fn past(&self, git: &Git, ancestor: &str, rev: &str) -> Result<usize> {
        Ok(self.of(git, rev)?.saturating_sub(self.of(git, ancestor)?))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchTip {
    pub branch: String,
    pub sha: String,
    pub committed: i64,
    pub date: String,
    pub subject: String,
    pub gone: bool,
    pub upstream: String,
}

#[derive(Debug, Default, Clone)]
pub struct Refs {
    pub heads: HashMap<String, BranchTip>,
    pub origin: HashMap<String, String>,
    pub ahead: HashMap<String, usize>,
}

impl Refs {
    pub fn head(&self, branch: &str) -> Option<&BranchTip> {
        self.heads.get(branch)
    }

    pub fn exists(&self, branch: &str) -> bool {
        self.heads.contains_key(branch)
    }

    pub fn origin_tip(&self, branch: &str) -> Option<&String> {
        self.origin.get(branch)
    }

    pub fn anywhere(&self, branch: &str) -> bool {
        self.heads.contains_key(branch) || self.origin.contains_key(branch)
    }

    pub fn id_of(&self, name: &str) -> Option<&str> {
        if let Some(b) = name.strip_prefix("refs/remotes/origin/") {
            return self.origin.get(b).map(String::as_str);
        }
        match name.strip_prefix("origin/") {
            Some(b) if !self.heads.contains_key(name) => self.origin.get(b).map(String::as_str),
            _ => self.heads.get(name).map(|t| t.sha.as_str()),
        }
    }

    pub fn id(&self, name: &str) -> String {
        self.id_of(name).unwrap_or(name).to_string()
    }

    pub fn newest(&self, git: &Git, branch: &str) -> String {
        let local = self.heads.get(branch).map(|t| t.sha.as_str());
        let origin = self.origin.get(branch).map(String::as_str);
        newest_of(git, branch, local, origin)
    }
}

#[allow(clippy::type_complexity)]
static SNAPSHOTS: std::sync::LazyLock<
    std::sync::Mutex<HashMap<PathBuf, Arc<Mutex<Option<(layout::RefStamp, Arc<Snapshot>)>>>>>,
> = std::sync::LazyLock::new(Default::default);

#[derive(Debug, Default)]
struct Snapshot {
    ids: HashMap<String, String>,
    /// Whether each of `ids` is one, as those of branches are but for what a person's own fetch puts there.
    all_commits: bool,
    refs: Refs,
    /// What git said of these refs, their logs and the commits of them (`Git::standing`).
    said: Mutex<Said>,
}

#[derive(Debug, Default)]
struct Said {
    all: HashMap<(Vec<String>, String), std::process::Output>,
    bytes: usize,
}

/// The most that is kept of one answer in `Snapshot::said`, with its question, and of all of them.
const SAID_AT_MOST: usize = 256 * 1024;
const SAID_CAP: usize = 8 * 1024 * 1024;

static DATA: std::sync::LazyLock<std::sync::Mutex<Texts>> = std::sync::LazyLock::new(Default::default);

/// What was read of the data refs. Full, it lets go of the half that nobody asked for since it was last full, and never
/// of what was asked for just now.
#[derive(Debug, Default)]
struct Texts {
    new: HashMap<(String, String), String>,
    old: HashMap<(String, String), String>,
}

impl Texts {
    fn get(&mut self, key: &(String, String)) -> Option<String> {
        if let Some(text) = self.old.remove(key) {
            self.put(key.clone(), text);
        }
        self.new.get(key).cloned()
    }

    fn put(&mut self, key: (String, String), text: String) {
        if self.new.len() >= DATA_MEMO_CAP / 2 {
            self.old = std::mem::take(&mut self.new);
        }
        self.new.insert(key, text);
    }
}

#[derive(Debug, Default)]
pub struct History {
    listing: Listing,
    tips: std::collections::HashSet<String>,
    /// What the last one asked about has, as one is asked about many others in a row.
    last: Mutex<Option<(usize, Vec<bool>)>>,
}

impl History {
    const CAP: usize = 20_000;

    fn read(listed: &str, tips: Vec<String>) -> Self {
        let listing = Listing::read(listed, None);
        Self { listing, tips: tips.into_iter().collect(), last: Default::default() }
    }

    fn place(&self, id: &str) -> Place {
        self.listing.at.get(id).map_or(Place::Under, |ix| Place::Read(*ix))
    }

    fn reached(&self, from: usize) -> Vec<bool> {
        self.listing.reached_from(vec![from])
    }

    fn has(&self, from: usize, commit: usize) -> bool {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if last.as_ref().is_none_or(|(of, _)| *of != from) {
            *last = Some((from, self.reached(from)));
        }
        last.as_ref().is_some_and(|(_, over)| over[commit])
    }

    pub fn is_ancestor(&self, ancestor: &str, descendant: &str) -> Option<bool> {
        if !self.tips.contains(ancestor) || !self.tips.contains(descendant) {
            return None;
        }
        if ancestor == descendant {
            return Some(true);
        }
        Some(match (self.place(ancestor), self.place(descendant)) {
            (Place::Under, Place::Read(_)) => true,
            (Place::Read(a), Place::Read(d)) => self.has(d, a),
            (Place::Read(_), Place::Under) => false,
            (Place::Under, Place::Under) => return None,
        })
    }

    pub fn count(&self, base: &str, head: &str) -> Option<usize> {
        if !self.tips.contains(base) || !self.tips.contains(head) {
            return None;
        }
        let Place::Read(head) = self.place(head) else {
            return matches!(self.place(base), Place::Read(_)).then_some(0);
        };
        let over = self.reached(head);
        Some(match self.place(base) {
            Place::Read(base) => {
                let under = self.reached(base);
                over.iter().zip(&under).filter(|(o, u)| **o && !**u).count()
            }
            Place::Under => over.iter().filter(|o| **o).count(),
        })
    }
}

enum Place {
    Read(usize),
    Under,
}

#[allow(clippy::type_complexity)]
static ANCESTRY: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<(PathBuf, String, String), bool>>,
> = std::sync::LazyLock::new(Default::default);

fn keep_ancestry(all: impl IntoIterator<Item = ((PathBuf, String, String), bool)>) {
    let mut memo = ANCESTRY.lock().unwrap_or_else(|e| e.into_inner());
    if memo.len() > ANCESTRY_MEMO_CAP {
        memo.clear();
    }
    memo.extend(all);
}

/// Whether what a commit has over another is in a third, by the repository and the ids of all three. Nothing moves the
/// commits an id names, so what git said stays true. Who asks while another is asking waits for that answer.
#[allow(clippy::type_complexity)]
static LANDED: std::sync::LazyLock<
    std::sync::Mutex<HashMap<(PathBuf, [String; 3]), Arc<Mutex<Option<bool>>>>>,
> = std::sync::LazyLock::new(Default::default);

/// As much of a commit's name as a sentence takes.
pub fn twelve(commit: &str) -> &str {
    &commit[..commit.len().min(12)]
}

/// SHA-1 has 40 digits, SHA-256 has 64.
pub(crate) fn is_full_id(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn plain_config(common_dir: &Path) -> Option<String> {
    let config = std::fs::read_to_string(common_dir.join("config")).ok()?;
    let includes = config.lines().any(|l| l.trim_start().to_ascii_lowercase().starts_with("[include"));
    (!includes).then_some(config)
}

fn newest_of(git: &Git, branch: &str, local: Option<&str>, origin: Option<&str>) -> String {
    match (local, origin) {
        (Some(l), Some(o)) if l != o && git.is_ancestor(l, o) => on_origin(branch),
        (None, Some(_)) => on_origin(branch),
        _ => branch.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitMessage {
    pub subject: String,
    pub body: String,
}

pub fn strip_trailers(body: &str) -> String {
    let body = body.trim_end();
    let (head, last) = match body.rfind("\n\n") {
        Some(at) => (&body[..at], &body[at + 2..]),
        None => ("", body),
    };
    let trailer = |line: &str| {
        line.split_once(':').is_some_and(|(key, value)| {
            let key = key.trim_end();
            key.starts_with(|c: char| c.is_ascii_alphabetic())
                && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                && !value.starts_with("//")
        })
    };
    let by_git =
        |line: &str| line.starts_with("Signed-off-by: ") || line.starts_with("(cherry picked from commit ");
    // As git's trailer.c reads a paragraph: from the bottom, an indented line going with the one above it.
    let (mut trailers, mut prose, mut pending, mut known) = (0, 0, 0, false);
    for line in last.lines().rev() {
        if line.starts_with([' ', '\t']) {
            pending += 1;
        } else if trailer(line) || by_git(line) {
            trailers += 1;
            known |= by_git(line);
            pending = 0;
        } else {
            prose += 1 + pending;
            pending = 0;
        }
    }
    prose += pending;
    let block = trailers > 0 && (prose == 0 || (known && trailers * 3 >= prose));
    if block { head.trim_end().to_string() } else { body.to_string() }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub author: String,
    pub date: String,
    pub message: CommitMessage,
}

impl Commit {
    pub fn short(&self) -> &str {
        self.sha.get(..7).unwrap_or(&self.sha)
    }
}

/// What a person reads where something is to go to origin and there is none.
pub const NO_ORIGIN: &str =
    "this repository has no origin, so nothing can be pushed. Add one: git remote add origin URL";

/// A commit that goes to origin, and who wrote it.
#[derive(Debug, Clone)]
pub struct Sent {
    pub sha: String,
    pub address: String,
    pub author: String,
}

/// A commit that something had and has no more.
#[derive(Debug, Clone)]
pub struct Gone {
    pub commit: Commit,
    /// It has the commit still, with another change.
    pub rewritten: bool,
}

/// Five fields, each ended by the one byte no message, name or ref can hold.
const LOG_FORMAT: &str = "--format=%H%x00%an%x00%cI%x00%s%x00%b%x00";

pub fn person() -> Option<String> {
    let out = start::git(At::Nowhere, &["config", "--global", "user.name"]).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|n| !n.is_empty())
}

fn identity() -> (String, String) {
    (format!("user.name={}", crate::brand::GIT_USER), format!("user.email={}", crate::brand::GIT_EMAIL))
}

const INDEX_LOCK_WAITS_MS: [u64; 6] = [50, 100, 200, 400, 700, 1000];

fn index_locked(message: &str) -> bool {
    message.contains("index.lock") && message.contains("File exists")
}

/// What became of a branch that the remote was to delete.
#[derive(Debug)]
pub enum TakenOff {
    Gone,
    /// Somebody pushed to it since.
    Moved,
    Refused(anyhow::Error),
    /// The remote did not answer.
    NotKnown(anyhow::Error),
}

impl Git {
    /// A repository of the files in `root`, a folder that this app made. None of the person's hooks, filters and templates
    /// run in it, nor any that the files name.
    pub fn of_a_folder(root: &Path) -> Result<Self> {
        let dir = root.join(".git");
        ensure!(dir.symlink_metadata().is_err(), "{} is there already", dir.display());
        let out = start::git(At::Nowhere, &["init", "--quiet", "--template="]).arg(root).output()?;
        if !out.status.success() {
            bail!("git init {}: {}", root.display(), String::from_utf8_lossy(&out.stderr));
        }
        let mut config = std::fs::File::options().append(true).open(dir.join("config"))?;
        config.write_all(b"[core]\n\tfsmonitor = false\n\thooksPath = /dev/null\n\tautocrlf = false\n")?;
        std::fs::create_dir_all(dir.join("info"))?;
        // Over those of any file in it.
        std::fs::write(dir.join("info/attributes"), "* -text -filter -ident -working-tree-encoding\n")?;
        let git = Self::open(root)?;
        git.run(&args!["add", "--force", "--all"])?;
        Ok(git)
    }

    pub fn pr_cache(repo: &RepoRef, url: &str) -> Result<Self> {
        let key = format!("{:?}/{}", repo.provider, repo.full_name());
        let name: String = key.bytes().map(|b| format!("{b:02x}")).collect();
        let root = crate::brand::cache_dir().context("no cache directory")?.join("prs").join(name);
        Self::object_store(&root, url)
    }

    fn object_store(root: &Path, url: &str) -> Result<Self> {
        if !root.join(".git").exists() {
            std::fs::create_dir_all(root)?;
            let out = start::git(At::Nowhere, &["init", "--quiet"]).arg(root).output()?;
            if !out.status.success() {
                bail!("git init {}: {}", root.display(), String::from_utf8_lossy(&out.stderr));
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o700))?;
        }
        let git = Self { is_store: true, ..Self::open(root)? };
        if git.run(&args!["remote", "get-url", "origin"]).is_ok() {
            git.run(&args!["remote", "set-url", "origin", not_a_rev(url)])?;
        } else {
            git.run(&args!["remote", "add", "origin", not_a_rev(url)])?;
        }
        Ok(git)
    }

    fn at_root(path: &Path) -> Option<Self> {
        if ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR"].iter().any(|v| std::env::var_os(v).is_some()) {
            return None;
        }
        let (git_dir, _) = scan::git_dir_of(path)?;
        let git_dir = git_dir.canonicalize().ok()?;
        let common_dir = scan::common_dir_of(&git_dir);
        if !common_dir.join("objects").is_dir() {
            return None;
        }
        let config = plain_config(&common_dir)?;
        if config.lines().any(|l| {
            let l = l.trim_start().to_ascii_lowercase();
            l.starts_with("worktree") || l.starts_with("bare = true")
        }) {
            return None;
        }
        Some(Self {
            root: path.canonicalize().ok()?,
            git_dir,
            common_dir,
            is_store: false,
            conflicts: Arc::default(),
            reads: between::READ_AT_MOST,
            is_old: false,
            unread: Arc::default(),
            takes_no_base: Arc::default(),
        })
    }

    pub fn open(path: &Path) -> Result<Self> {
        if let Some(known) = Self::at_root(path) {
            return Ok(known);
        }
        let args = [
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--absolute-git-dir",
            "--git-common-dir",
        ];
        let start = std::time::Instant::now();
        let out = start::git(At::Folder(path), &args).output().context("running git")?;
        log_command(start, &args, out.status.success());
        if !out.status.success() {
            ensure!(path.exists(), "There is no folder {}", path.display());
            bail!("{} is not inside a git repository", path.display());
        }
        let said = String::from_utf8_lossy(&out.stdout);
        let mut lines = said.lines().map(PathBuf::from);
        let (Some(root), Some(git_dir), Some(common_dir)) = (lines.next(), lines.next(), lines.next()) else {
            bail!("{} is not inside a git repository", path.display());
        };
        Ok(Self {
            root,
            git_dir,
            common_dir,
            is_store: false,
            conflicts: Arc::default(),
            reads: between::READ_AT_MOST,
            is_old: false,
            unread: Arc::default(),
            takes_no_base: Arc::default(),
        })
    }

    /// What names an object here: `sha1` or `sha256`.
    pub(super) fn object_format(&self) -> Result<String> {
        self.run(&args!["rev-parse", "--show-object-format"])
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn clone_repo(url: &str, dest: &Path) -> Result<Self> {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        }
        let start = std::time::Instant::now();
        let out =
            start::git(At::Nowhere, &["clone"]).arg(url).arg(dest).output().context("running git clone")?;
        tracing::info!(
            target: "murdock::git",
            ms = start.elapsed().as_millis(),
            ok = out.status.success(),
            "git clone {url} {}",
            dest.display()
        );
        if !out.status.success() {
            bail!("git clone {url} failed: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        Self::open(dest)
    }

    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    pub fn git_common_dir(&self) -> &Path {
        &self.common_dir
    }

    fn snapshot(&self) -> Option<Arc<Snapshot>> {
        look::refs(self.git_common_dir(), || self.snapshot_now())
    }

    fn snapshot_now(&self) -> Option<Arc<Snapshot>> {
        let common = self.git_common_dir();
        let slot = SNAPSHOTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(common.to_path_buf())
            .or_default()
            .clone();
        let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
        let stamp = layout::ref_stamp(common);
        if let Some((at, refs)) = held.as_ref()
            && *at == stamp
        {
            return Some(refs.clone());
        }
        let snapshot = Arc::new(self.refs_read().ok()?);
        *held = Some((stamp, snapshot.clone()));
        Some(snapshot)
    }

    fn snapshot_ref(&self, full: &str) -> Option<Option<String>> {
        let covered = full.starts_with("refs/heads/")
            || full.starts_with("refs/remotes/origin/")
            || full.starts_with(&format!("refs/{}/", crate::brand::ID));
        if !covered {
            return None;
        }
        Some(self.snapshot()?.ids.get(full).cloned())
    }

    fn run(&self, args: &[Arg]) -> Result<String> {
        self.exec(args, &[], None)
    }

    fn refresh_index(&self) {
        self.run(&args!["update-index", "-q", "--refresh"]).ok();
    }

    fn run_with_stdin(&self, args: &[Arg], stdin: &str) -> Result<String> {
        self.exec(args, &[], Some(stdin))
    }

    fn exec(&self, args: &[Arg], env: &[(&str, &str)], stdin: Option<&str>) -> Result<String> {
        Ok(self.exec_raw(args, env, stdin)?.trim_end().to_string())
    }

    fn exec_raw(&self, args: &[Arg], env: &[(&str, &str)], stdin: Option<&str>) -> Result<String> {
        let mut waits = INDEX_LOCK_WAITS_MS.iter();
        loop {
            match self.exec_once(args, env, stdin) {
                Err(e) if index_locked(&e.to_string()) => match waits.next() {
                    Some(ms) => {
                        tracing::info!(target: "murdock::git", "index.lock held; git {} again in {ms} ms", rev::line(args).join(" "));
                        std::thread::sleep(std::time::Duration::from_millis(*ms));
                    }
                    None => return Err(e),
                },
                other => return other,
            }
        }
    }

    fn exec_once(&self, args: &[Arg], env: &[(&str, &str)], stdin: Option<&str>) -> Result<String> {
        let args = &rev::line(args)[..];
        let run = || {
            self.step(args)?;
            match moved::with_why(args) {
                Some(args) => {
                    self.exec_plain(&args.iter().map(String::as_str).collect::<Vec<_>>(), env, stdin)
                }
                None => self.exec_plain(args, env, stdin),
            }
        };
        self.watched(args, stdin, run, |_| true)
    }

    fn exec_plain(&self, args: &[&str], env: &[(&str, &str)], stdin: Option<&str>) -> Result<String> {
        use std::io::Write;
        use std::process::Stdio;
        let run = || -> Result<std::process::Output> {
            let mut cmd = self.asks(args);
            cmd.env("GIT_OPTIONAL_LOCKS", "0").envs(env.iter().copied());
            cmd.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() });
            cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut child = cmd.spawn().with_context(|| format!("running git {}", args.join(" ")))?;
            let start = std::time::Instant::now();
            if let Some(input) = stdin {
                child.stdin.take().expect("piped stdin").write_all(input.as_bytes())?;
            }
            let out = child.wait_with_output()?;
            log_command(start, args, out.status.success());
            Ok(out)
        };
        let out = look::said(self, args, (env, stdin.unwrap_or_default()), run)?;
        if !out.status.success() {
            let why = self.explained(String::from_utf8_lossy(&out.stderr).trim().to_string());
            bail!("git {} failed: {why}", said(args).join(" "));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn output(&self, args: &[Arg]) -> Result<std::process::Output> {
        self.output_of(args, "")
    }

    fn output_of(&self, args: &[Arg], stdin: &str) -> Result<std::process::Output> {
        use std::io::Write;
        use std::process::Stdio;
        let args = rev::line(args);
        let ask = || -> std::io::Result<std::process::Output> {
            let mut cmd = start::git(At::Folder(&self.root), &args);
            cmd.env("GIT_OPTIONAL_LOCKS", "0");
            if stdin.is_empty() {
                return cmd.output();
            }
            cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut child = cmd.spawn()?;
            let mut to = child.stdin.take().expect("piped stdin");
            // It answers while it is asked, so one of the two waits for the other if both are here.
            std::thread::scope(|s| {
                crate::work::spawn_scoped(s, "to git", move || to.write_all(stdin.as_bytes()));
                child.wait_with_output()
            })
        };
        let run = || {
            let start = std::time::Instant::now();
            let out = ask().with_context(|| format!("running git {}", args.join(" ")))?;
            log_command(start, &args, out.status.success());
            anyhow::Ok(out)
        };
        look::said(self, &args, (&[], stdin), run)
    }

    /// What git says of refs, their logs and commits alone, never of a checkout: asked once until a ref moves.
    fn standing(&self, args: &[Arg], stdin: &str) -> Result<std::process::Output> {
        let words: Vec<String> = rev::line(args).into_iter().map(str::to_string).collect();
        // A shallow clone says more once it is deepened, and each worktree has a HEAD of its own.
        let refs =
            (!self.is_shallow() && !words.iter().any(|w| w.starts_with("HEAD"))).then(|| self.snapshot());
        let refs = refs.flatten();
        let key = (words, stdin.to_string());
        let held =
            |refs: &Arc<Snapshot>| refs.said.lock().unwrap_or_else(|e| e.into_inner()).all.get(&key).cloned();
        if let Some(out) = refs.as_ref().and_then(held) {
            return Ok(out);
        }
        let out = self.output_of(args, stdin)?;
        // What is not here may be fetched and move no ref, but a log gets no longer without one.
        let stays = out.status.success() || key.0.iter().any(|word| word.contains("@{"));
        let bytes = key.0.iter().map(String::len).sum::<usize>() + key.1.len() + out.stdout.len();
        if let Some(refs) = refs.filter(|_| stays && bytes <= SAID_AT_MOST) {
            let mut said = refs.said.lock().unwrap_or_else(|e| e.into_inner());
            if said.bytes + bytes > SAID_CAP {
                *said = Said::default();
            }
            said.bytes += bytes;
            said.all.insert(key, out.clone());
        }
        Ok(out)
    }

    fn standing_text(&self, args: &[Arg], stdin: &str) -> Result<String> {
        let out = self.standing(args, stdin)?;
        if !out.status.success() {
            let why = String::from_utf8_lossy(&out.stderr);
            bail!("git {} failed: {}", said(&rev::line(args)).join(" "), why.trim());
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// The code it ended with, and all it said.
    fn exec_reporting(&self, args: &[Arg]) -> Result<(Option<i32>, String)> {
        let args = &rev::line(args)[..];
        let run = || self.step(args).and_then(|()| self.exec_told(args));
        self.watched(args, None, run, |(code, _)| *code == Some(0))
    }

    fn step(&self, args: &[&str]) -> Result<()> {
        match moved::changes(args) {
            true => Ok(fault::step(|| format!("git -C {} {}", self.root.display(), args.join(" ")))?),
            false => Ok(()),
        }
    }

    /// Has git hold these moves of refs ready, all of them or none: made by `commit`, and let go without it.
    fn prepare_refs(&self, script: &str) -> Result<Prepared> {
        use std::io::Write;
        use std::process::Stdio;
        let args = ["update-ref", "--stdin"];
        let args = moved::with_why(&args).unwrap_or(args.map(str::to_string).to_vec());
        look::ends();
        let mut cmd = self.asks(&args);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().context("running git update-ref")?;
        let (to, from) = (child.stdin.take(), child.stdout.take());
        let (Some(mut to), Some(from)) = (to, from) else { bail!("git update-ref has no pipes") };
        // What is wrong is said once it has ended, which it does by itself then.
        let _ = to.write_all(format!("start\n{script}prepare\n").as_bytes()).and_then(|()| to.flush());
        let mut it = Prepared { child, to: Some(to), from: std::io::BufReader::new(from) };
        it.hears("prepare: ok")?;
        Ok(it)
    }

    /// A git in this checkout that is about to be started. In English, as what it says is read here.
    fn asks<A: AsRef<std::ffi::OsStr>>(&self, args: &[A]) -> Command {
        let mut cmd = start::git(At::Folder(&self.root), args);
        cmd.env("LANGUAGE", "en").envs(lock::inside());
        cmd
    }

    fn exec_told(&self, args: &[&str]) -> Result<(Option<i32>, String)> {
        use std::process::Stdio;
        let mut cmd = self.asks(args);
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let start = std::time::Instant::now();
        let out = cmd.output().with_context(|| format!("running git {}", args.join(" ")));
        look::ends();
        let out = out?;
        log_command(start, args, out.status.success());
        let mut report = String::from_utf8_lossy(&out.stdout).into_owned();
        report.push_str(&String::from_utf8_lossy(&out.stderr));
        Ok((out.status.code(), if out.status.success() { report } else { self.explained(report) }))
    }

    pub fn grep_words_in(
        &self,
        words: &[&str],
        only: &[String],
        skip: &[String],
    ) -> Result<Vec<(String, u32, String)>> {
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let mut args = args!["grep", "-n", "-z", "-w", "-I", "-F", "--no-color"].to_vec();
        for w in words {
            args.extend(args!["-e", not_a_rev(*w)]);
        }
        args.push("--".into());
        args.extend(only.iter().map(|g| not_a_rev(format!(":(glob){g}"))));
        args.extend(skip.iter().map(|g| not_a_rev(format!(":(glob,exclude){g}"))));
        let out = self.output(&args)?;
        if out.status.code().is_none_or(|c| c > 1) {
            bail!("git grep: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut found = Vec::new();
        let mut rest = &text[..];
        while let Some((path, after)) = rest.split_once('\0')
            && let Some((no, after)) = after.split_once('\0')
        {
            let (line, after) = after.split_once('\n').unwrap_or((after, ""));
            found.push((path.to_string(), no.parse()?, line.to_string()));
            rest = after;
        }
        Ok(found)
    }

    fn ref_exists(&self, r: &str) -> bool {
        if let Some(found) = self.snapshot_ref(r) {
            return found.is_some();
        }
        self.run(&args!["rev-parse", "--verify", "-q", not_a_rev(r)]).is_ok()
    }

    pub fn branch_exists(&self, branch: &str) -> bool {
        let there = self.ref_exists(&format!("refs/heads/{branch}"));
        there.then(|| crate::notice::knows_branches([branch]));
        there
    }

    pub fn refs(&self) -> Result<Refs> {
        match self.snapshot() {
            Some(snapshot) => Ok(snapshot.refs.clone()),
            None => Ok(self.refs_read()?.refs),
        }
    }

    fn refs_read(&self) -> Result<Snapshot> {
        let out = self.run(&args![
            "for-each-ref",
            "--format=%(refname)%00%(objectname)%00%(committerdate:unix)%00%(committerdate:iso-strict)%00%(upstream:track)%00%(upstream)%00%(contents:subject)",
            "refs/heads",
            "refs/remotes/origin",
            not_a_rev(format!("refs/{}", crate::brand::ID)),
        ])?;
        let mut ids = HashMap::new();
        let mut refs = Refs::default();
        let mut all_commits = true;
        for line in out.lines() {
            let mut parts = line.split('\0');
            let (Some(name), Some(sha), Some(when)) = (parts.next(), parts.next(), parts.next()) else {
                continue;
            };
            all_commits &= !when.is_empty() || !name.starts_with("refs/remotes/");
            let date = parts.next().unwrap_or_default().to_string();
            let gone = parts.next().unwrap_or_default() == "[gone]";
            let upstream = parts.next().unwrap_or_default();
            let upstream = ["refs/remotes/", "refs/heads/"]
                .iter()
                .find_map(|kind| upstream.strip_prefix(kind))
                .unwrap_or(upstream)
                .to_string();
            let subject = parts.next().unwrap_or_default().to_string();
            ids.insert(name.to_string(), sha.to_string());
            if let Some(branch) = name.strip_prefix("refs/remotes/origin/") {
                if branch != "HEAD" {
                    refs.origin.insert(branch.to_string(), sha.to_string());
                }
            } else if let Some(branch) = name.strip_prefix("refs/heads/") {
                refs.heads.insert(
                    branch.to_string(),
                    BranchTip {
                        branch: branch.to_string(),
                        sha: sha.to_string(),
                        committed: when.parse().unwrap_or_default(),
                        date,
                        subject,
                        gone,
                        upstream,
                    },
                );
            }
        }
        crate::notice::knows_branches(refs.heads.keys().chain(refs.origin.keys()).map(String::as_str));
        Ok(Snapshot { ids, all_commits, refs, said: Mutex::default() })
    }

    /// `%(ahead-behind)` came with git 2.41, and many a Mac has an older one.
    fn ahead_behind(&self, of: &rev::Rev) -> Result<String> {
        ensure!(!self.is_old, "this git does not count for each ref");
        Ok(format!("%(ahead-behind:{of})"))
    }

    /// For a test, which has the git that is here: as one before 2.40, of whose history this many commits are read
    /// in one go.
    #[doc(hidden)]
    pub fn as_old(self, reads: Option<usize>) -> Self {
        Self {
            is_old: true,
            reads: reads.unwrap_or(self.reads),
            takes_no_base: Arc::new(AtomicBool::new(true)),
            ..self
        }
    }

    /// By how many commits each ref under `glob` is ahead of `rev`, by its whole name. One that cannot be counted is
    /// left out.
    fn ahead_under(&self, rev: &str, glob: &str) -> Result<HashMap<String, usize>> {
        let e = match self.ahead_by_listing(rev, glob) {
            Ok(ahead) => return Ok(ahead),
            Err(e) => e,
        };
        tracing::debug!(target: "murdock::git", "the refs over {rev} are not counted in one go ({e:#})");
        let over = self.rev(rev)?;
        let asked = self.ahead_behind(&over).and_then(|counts| {
            self.run(&args![
                "for-each-ref",
                not_a_rev(format!("--format=%(refname)%00{counts}")),
                not_a_rev(glob)
            ])
        });
        if let Ok(out) = asked {
            let counted = out.lines().filter_map(|line| {
                let (name, counts) = line.split_once('\0')?;
                Some((name.to_string(), counts.split_whitespace().next()?.parse().ok()?))
            });
            self.unread.store(true, Ordering::Relaxed);
            return Ok(counted.collect());
        }
        let names = self.run(&args!["for-each-ref", "--format=%(refname)", not_a_rev(glob)])?;
        let counted = names.lines().filter_map(|full| {
            let n = self.run(&args!["rev-list", "--count", self.range(rev, full).ok()?]).ok()?;
            Some((full.to_string(), n.trim().parse().ok()?))
        });
        Ok(counted.collect())
    }

    pub fn ahead_of_all(&self, rev: &str) -> Result<HashMap<String, usize>> {
        let ahead = self.ahead_under(rev, "refs/heads")?;
        Ok(ahead
            .into_iter()
            .filter_map(|(name, n)| Some((name.strip_prefix("refs/heads/")?.to_string(), n)))
            .collect())
    }

    pub fn remote_tips(&self, rev: &str) -> Result<Vec<(BranchTip, usize)>> {
        let ahead = self.ahead_under(rev, "refs/remotes/origin")?;
        let out = self.run(&args![
            "for-each-ref",
            "--format=%(refname)%00%(objectname)%00%(committerdate:unix)%00%(committerdate:iso-strict)%00%(contents:subject)",
            "refs/remotes/origin",
        ])?;
        Ok(out
            .lines()
            .filter_map(|line| {
                let mut parts = line.split('\0');
                let name = parts.next()?;
                let branch = name.strip_prefix("refs/remotes/origin/").filter(|b| *b != "HEAD")?;
                let sha = parts.next()?.to_string();
                let committed = parts.next()?.parse().unwrap_or_default();
                let date = parts.next().unwrap_or_default().to_string();
                let subject = parts.next().unwrap_or_default().to_string();
                let ahead = *ahead.get(name)?;
                let tip = BranchTip {
                    branch: branch.to_string(),
                    sha,
                    committed,
                    date,
                    subject,
                    gone: false,
                    upstream: String::new(),
                };
                Some((tip, ahead))
            })
            .collect())
    }

    pub fn holds(&self, branch: &str) -> Result<Holds> {
        let tip = self.rev_parse(branch)?;
        let above = self.run(&args![
            "for-each-ref",
            "--contains",
            not_a_rev(&tip),
            "--format=%(refname)",
            "refs/heads",
            "refs/remotes",
        ])?;
        self.holds_under(branch, &tip, &above)
    }

    /// The branches that have `commit`, those here first. One of origin is written `origin/NAME`, as last fetched.
    pub(crate) fn refs_with(&self, commit: &str) -> Result<Vec<String>> {
        let has = self.run(&args![
            "for-each-ref",
            "--contains",
            self.rev(commit)?,
            "--format=%(refname)",
            "refs/heads",
            "refs/remotes/origin",
        ])?;
        let name = |full: &str| {
            let short = full.strip_prefix("refs/heads/").or_else(|| full.strip_prefix("refs/remotes/"));
            short.map(str::to_string)
        };
        Ok(has.lines().filter_map(name).collect())
    }

    /// The branches here that have one of `commits`.
    pub(crate) fn heads_with(&self, commits: &[&str]) -> Result<Vec<String>> {
        let mut asked = args!["for-each-ref", "--format=%(refname:lstrip=2)"].to_vec();
        for commit in commits {
            asked.extend(args!["--contains", self.rev(commit)?]);
        }
        asked.extend(args!["refs/heads"]);
        Ok(self.run(&asked)?.lines().map(str::to_string).collect())
    }

    fn holding_each(&self, shas: &[&str], globs: &[&str]) -> Result<Vec<Vec<(String, usize)>>> {
        self.each_against(shas, globs, Want::Over)
    }

    /// The branches here whose commits each of `shas` has all of.
    pub fn inside_each(&self, shas: &[&str]) -> Result<Vec<Vec<String>>> {
        let inside = self.each_against(shas, &["refs/heads"], Want::Inside)?;
        let name = |(full, _): (String, usize)| Some(full.strip_prefix("refs/heads/")?.to_string());
        Ok(inside.into_iter().map(|refs| refs.into_iter().filter_map(name).collect()).collect())
    }

    /// The refs that are as wanted against each of `shas`.
    fn each_against(&self, shas: &[&str], globs: &[&str], want: Want) -> Result<Vec<Vec<(String, usize)>>> {
        let Ok(groups) = self.between(shas, globs, false) else { return self.each_by_ref(shas, globs, want) };
        let mut out = vec![Vec::new(); shas.len()];
        let whole = groups.len() == 1;
        for (places, read) in groups {
            let found = match read {
                Ok(read) => read.each(want),
                Err(e) => {
                    tracing::debug!(target: "murdock::git", "{} commits are not read in one go ({e:#})", places.len());
                    let these: Vec<&str> = places.iter().map(|ix| shas[*ix]).collect();
                    let found = self.each_by_ref(&these, globs, want)?;
                    self.unread.fetch_or(whole, Ordering::Relaxed);
                    found
                }
            };
            places.into_iter().zip(found).for_each(|(ix, found)| out[ix] = found);
        }
        Ok(out)
    }

    fn each_by_ref(&self, shas: &[&str], globs: &[&str], want: Want) -> Result<Vec<Vec<(String, usize)>>> {
        let pick = |ahead: usize, behind: usize| match want {
            Want::Over => (behind == 0).then_some(ahead),
            Want::Inside => (ahead == 0).then_some(0),
        };
        let mut format = String::from("--format=%(refname)");
        for sha in shas {
            format.push_str(&format!("%00{}", self.ahead_behind(&self.rev(sha)?)?));
        }
        let mut args = args!["for-each-ref", not_a_rev(format)].to_vec();
        args.extend(globs.iter().map(|g| not_a_rev(*g)));
        let listed = self.run(&args)?;
        let mut out = vec![Vec::new(); shas.len()];
        for line in listed.lines() {
            let mut parts = line.split('\0');
            let Some(name) = parts.next() else { continue };
            for (ix, counts) in parts.enumerate().take(shas.len()) {
                let mut counts = counts.split_whitespace().map(|n| n.parse::<usize>());
                if let (Some(Ok(ahead)), Some(Ok(behind))) = (counts.next(), counts.next()) {
                    out[ix].extend(pick(ahead, behind).map(|n| (name.to_string(), n)));
                }
            }
        }
        Ok(out)
    }

    pub fn holds_each(&self, branches: &[&str]) -> Result<Vec<Result<Holds>>> {
        const HOLDS: [&str; 2] = ["refs/heads", "refs/remotes"];
        let mut out: Vec<Option<Result<Holds>>> = branches.iter().map(|_| None).collect();
        let Ok(groups) = self.between(branches, &HOLDS, false) else {
            return self.holds_by_ref(branches, &HOLDS);
        };
        for (places, read) in groups {
            let these: Vec<&str> = places.iter().map(|ix| branches[*ix]).collect();
            let held = match read {
                Ok(read) => self.holds_between(&read, &these),
                Err(_) => self.holds_by_ref(&these, &HOLDS)?,
            };
            places.into_iter().zip(held).for_each(|(ix, held)| out[ix] = Some(held));
        }
        Ok(out.into_iter().flatten().collect())
    }

    fn holds_by_ref(&self, branches: &[&str], globs: &[&str]) -> Result<Vec<Result<Holds>>> {
        let tips: Vec<String> = branches.iter().map(|b| self.rev_parse(b)).collect::<Result<_>>()?;
        let shas: Vec<&str> = tips.iter().map(String::as_str).collect();
        let Ok(above) = self.each_by_ref(&shas, globs, Want::Over) else {
            let alone = crate::work::each("git", HOLDS_AT_ONCE, branches, |b| self.holds(b));
            return Ok(alone.into_iter().map(|h| h.expect("holds does not panic")).collect());
        };
        Ok(self
            .holds_above(branches, &tips, above, |branch, tip, above| self.holds_under(branch, tip, above)))
    }

    /// `ask` of each branch, its tip and the refs that have it, some at a time.
    fn holds_above(
        &self,
        branches: &[&str],
        tips: &[String],
        above: Vec<Vec<(String, usize)>>,
        ask: impl Fn(&str, &str, &str) -> Result<Holds> + Sync,
    ) -> Vec<Result<Holds>> {
        let names = |above: Vec<(String, usize)>| {
            above.into_iter().map(|(name, _)| name).collect::<Vec<_>>().join("\n")
        };
        let asked: Vec<(&&str, &String, String)> =
            branches.iter().zip(tips).zip(above).map(|((b, tip), above)| (b, tip, names(above))).collect();
        let held = crate::work::each("git", HOLDS_AT_ONCE, &asked, |(b, tip, above)| ask(b, tip, above));
        held.into_iter().map(|h| h.expect("holds does not panic")).collect()
    }

    fn holds_under(&self, branch: &str, tip: &str, above: &str) -> Result<Holds> {
        let (mine, landed) = (on_origin(branch), self.landed_under(branch, tip, above));
        let mut args = args!["rev-list", "--count", self.rev(branch)?, "--not"].to_vec();
        let own = format!("refs/heads/{branch}");
        for (glob, kind, itself) in
            [("--branches", "refs/heads/", &own), ("--remotes", "refs/remotes/", &mine)]
        {
            let held = above.lines().chain([itself.as_str()]).filter_map(|r| r.strip_prefix(kind));
            args.extend(held.map(|r| not_a_rev(format!("--exclude={r}"))));
            args.push(glob.into());
        }
        let own = self.run(&args)?;
        Ok(Holds { own: own.trim().parse().unwrap_or(0), landed })
    }

    /// Whether another branch on origin has all of `branch`, or its own there has that and more.
    fn landed_under(&self, branch: &str, tip: &str, above: &str) -> bool {
        let mine = on_origin(branch);
        let stale =
            above.lines().any(|r| r == mine) && self.remote_tip("origin", branch).as_deref() != Some(tip);
        stale
            || above.lines().any(|r| {
                r.starts_with("refs/remotes/origin/") && r != mine && r != "refs/remotes/origin/HEAD"
            })
    }

    pub fn fork_point(&self, branch: &str) -> Result<Option<String>> {
        Ok(match self.holds(branch)?.own {
            0 => None,
            own => self.fork_point_above(branch, own),
        })
    }

    pub fn fork_point_above(&self, branch: &str, own: usize) -> Option<String> {
        self.run(&args!["rev-parse", "--verify", "-q", self.rev(&format!("{branch}~{own}")).ok()?]).ok()
    }

    pub fn count_reachable(&self, rev: &str) -> Result<usize> {
        Ok(self.run(&args!["rev-list", "--count", self.rev(rev)?])?.trim().parse().unwrap_or(0))
    }

    pub fn containing_ranked(&self, sha: &str, reach: &Reach) -> Result<Vec<String>> {
        const PLACES: [&str; 2] = ["refs/heads", "refs/remotes/origin"];
        let at = self.rev(sha)?;
        let lines: Vec<(String, Option<usize>)> = match self.holding_each(&[sha], &PLACES) {
            Ok(mut held) => held.remove(0).into_iter().map(|(name, ahead)| (name, Some(ahead))).collect(),
            Err(_) => self
                .run(&args![
                    "for-each-ref",
                    "--contains",
                    &at,
                    "--format=%(refname)",
                    "refs/heads",
                    "refs/remotes/origin",
                ])?
                .lines()
                .map(|r| (r.to_string(), None))
                .collect(),
        };
        Ok(self.nearest_first(sha, lines, reach))
    }

    fn nearest_first(&self, sha: &str, lines: Vec<(String, Option<usize>)>, reach: &Reach) -> Vec<String> {
        let mut seen: Vec<(usize, String)> = Vec::new();
        for (r, ahead) in lines {
            let name = r.strip_prefix("refs/heads/").or(r.strip_prefix("refs/remotes/origin/")).unwrap_or(&r);
            if name == "HEAD" || seen.iter().any(|(_, b)| b == name) {
                continue;
            }
            let ahead = ahead.unwrap_or_else(|| reach.past(self, sha, &r).unwrap_or(usize::MAX));
            seen.push((ahead, name.to_string()));
        }
        seen.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        seen.into_iter().map(|(_, b)| b).collect()
    }

    pub fn containing_each(&self, shas: &[&str]) -> Result<Vec<Vec<String>>> {
        let held = self.holding_each(shas, &["refs/heads", "refs/remotes/origin"])?;
        let reach = Reach::default();
        Ok(shas
            .iter()
            .zip(held)
            .map(|(sha, refs)| {
                self.nearest_first(sha, refs.into_iter().map(|(r, ahead)| (r, Some(ahead))).collect(), &reach)
            })
            .collect())
    }

    pub fn fork_points(&self, asked: &[(&str, usize)]) -> Vec<Option<String>> {
        let revs: Result<Vec<_>> =
            asked.iter().map(|(branch, own)| self.rev(&format!("{branch}~{own}"))).collect();
        let points = revs.and_then(|revs| {
            let mut args = args!["rev-parse"].to_vec();
            args.extend(revs.into_iter().map(Arg::from));
            self.run(&args)
        });
        match points {
            Ok(out) if out.lines().count() == asked.len() => {
                out.lines().map(|l| Some(l.trim().to_string())).collect()
            }
            _ => asked.iter().map(|(b, own)| self.fork_point_above(b, *own)).collect(),
        }
    }

    pub fn log_between(&self, base: &str, head: &str) -> Result<Vec<(String, String)>> {
        let out = self.run(&args!["log", "--format=%H %s", self.range(base, head)?])?;
        Ok(out
            .lines()
            .filter_map(|l| l.split_once(' ').map(|(a, b)| (a.to_string(), b.to_string())))
            .collect())
    }

    pub fn commits_between(&self, base: &str, head: &str) -> Result<Vec<String>> {
        Ok(self.run(&args!["rev-list", self.range(base, head)?])?.lines().map(str::to_string).collect())
    }

    pub fn local_branches(&self) -> Result<Vec<String>> {
        if let Some(refs) = self.snapshot() {
            let mut names: Vec<String> = refs.refs.heads.keys().cloned().collect();
            names.sort();
            return Ok(names);
        }
        Ok(self
            .run(&args!["for-each-ref", "--format=%(refname)", "refs/heads"])?
            .lines()
            .filter_map(|r| r.strip_prefix("refs/heads/"))
            .map(str::to_string)
            .collect())
    }

    pub fn read_data_ref(&self, r: &str, path: &str) -> Result<Option<String>> {
        let at = match self.snapshot_ref(r) {
            Some(found) => found,
            None => self.data_ref_tip(r),
        };
        let Some(at) = at else { return Ok(None) };
        let key = (at.clone(), path.to_string());
        if let Some(text) = DATA.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return Ok(Some(text));
        }
        let text = self.read_data_at(&at, path)?;
        DATA.lock().unwrap_or_else(|e| e.into_inner()).put(key, text.clone());
        Ok(Some(text))
    }

    /// The same as it stands with the refs that are read already, if none has moved since.
    pub fn ref_tip(&self, r: &str) -> Option<String> {
        self.snapshot_ref(r).unwrap_or_else(|| self.data_ref_tip(r))
    }

    pub fn data_ref_tip(&self, r: &str) -> Option<String> {
        self.run(&args!["rev-parse", "--verify", "-q", not_a_rev(r)]).ok()
    }

    pub fn read_data_at(&self, at: &str, path: &str) -> Result<String> {
        self.run(&args!["cat-file", "blob", not_a_rev(format!("{at}:{path}"))])
    }

    pub fn commit_data_ref(
        &self,
        r: &str,
        path: &str,
        content: &str,
        message: &str,
        tip: Option<&str>,
    ) -> Result<bool> {
        let commit = self.data_commit(path, content, message, tip)?;
        match self.run(&args!["update-ref", not_a_rev(r), not_a_rev(&commit), not_a_rev(tip.unwrap_or(""))]) {
            Ok(_) => Ok(true),
            Err(_) if self.data_ref_tip(r).as_deref() != tip => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// A commit for a data ref, which is not moved to it.
    pub(crate) fn data_commit(
        &self,
        path: &str,
        content: &str,
        message: &str,
        parent: Option<&str>,
    ) -> Result<String> {
        let blob = self.run_with_stdin(&args!["hash-object", "-w", "--stdin"], content)?;
        let tree = self.run_with_stdin(&args!["mktree"], &format!("100644 blob {blob}\t{path}\n"))?;
        self.commit_of_ours(&tree, parent.as_slice(), message)
    }

    /// A commit by this app, on no branch.
    fn commit_of_ours(&self, tree: &str, parents: &[&str], message: &str) -> Result<String> {
        let (user_name, user_email) = identity();
        let mut args = args![
            "-c",
            not_a_rev(user_name),
            "-c",
            not_a_rev(user_email),
            "commit-tree",
            not_a_rev(tree),
            "-m",
            not_a_rev(message)
        ]
        .to_vec();
        for p in parents {
            args.extend(args!["-p", not_a_rev(*p)]);
        }
        self.run(&args)
    }

    pub fn data_ref_log(&self, r: &str, limit: usize) -> Result<Vec<(String, String)>> {
        if !self.ref_exists(r) {
            return Ok(Vec::new());
        }
        let n = format!("-{limit}");
        let out = self.run(&args!["log", not_a_rev(n), "--format=%ci%x00%s", not_a_rev(r), "--"])?;
        Ok(out
            .lines()
            .filter_map(|l| l.split_once('\0'))
            .map(|(d, m)| (d.to_string(), m.to_string()))
            .collect())
    }

    pub fn is_ancestor(&self, ancestor: &str, descendant: &str) -> bool {
        self.has_ancestor(ancestor, descendant) == Some(true)
    }

    /// Those of `commits` and under them that are not `tip` or under it. None where git has not all of them.
    pub fn beyond(&self, tip: &str, commits: &[String]) -> Option<HashSet<String>> {
        if !is_full_id(tip) || !commits.iter().all(|c| is_full_id(c)) {
            return None;
        }
        let asked: String = commits.iter().chain([&format!("^{tip}")]).map(|c| format!("{c}\n")).collect();
        let listed = self.run_with_stdin(&args!["rev-list", "--stdin"], &asked).ok()?;
        Some(listed.lines().map(str::to_string).collect())
    }

    /// None where git gave no answer.
    fn has_ancestor(&self, ancestor: &str, descendant: &str) -> Option<bool> {
        let (one, all) = (self.id_of(ancestor), self.id_of(descendant));
        let (ancestor, descendant) =
            (one.as_deref().unwrap_or(ancestor), all.as_deref().unwrap_or(descendant));
        let ids = one.is_some() && all.is_some();
        if ancestor == descendant && ids {
            return Some(true);
        }
        // A shallow clone says otherwise once it is deepened.
        let ids = ids && !self.is_shallow();
        let key = (self.common_dir.clone(), ancestor.to_string(), descendant.to_string());
        if ids && let Some(known) = ANCESTRY.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return Some(*known);
        }
        let asked = || -> Result<Option<i32>> {
            let args = args!["merge-base", "--is-ancestor", self.rev(ancestor)?, self.rev(descendant)?];
            Ok(self.output(&args)?.status.code())
        };
        // Any other is no answer: one of the two may not be fetched yet.
        let answer = match asked().ok().flatten() {
            Some(0) => true,
            Some(1) => false,
            _ => return None,
        };
        if ids {
            keep_ancestry([(key, answer)]);
        }
        Some(answer)
    }

    /// The whole ID of a commit that is named by it, or by a branch, without asking git.
    fn id_of(&self, name: &str) -> Option<String> {
        if is_full_id(name) {
            return Some(name.to_string());
        }
        // In the order of `Git::rev`.
        let full = match name.starts_with("refs/") {
            true => vec![name.to_string()],
            false => vec![format!("refs/heads/{name}"), format!("refs/remotes/{name}")],
        };
        full.iter().find_map(|full| self.snapshot_ref(full).flatten())
    }

    /// Where a branch here is, without asking git of one that is not.
    pub(crate) fn branch_tip(&self, branch: &str) -> Option<String> {
        self.snapshot_ref(&format!("refs/heads/{branch}"))?
    }

    /// Has `is_ancestor` know each of `pairs`, both whole IDs, the one that may be under the other first: all in two
    /// processes, however many there are. One that cannot be read so is asked alone later.
    pub(crate) fn learn_ancestry(&self, pairs: &[(String, String)]) {
        let key = |(one, all): &(String, String)| (self.common_dir.clone(), one.clone(), all.clone());
        let mut new: Vec<_> = {
            let memo = ANCESTRY.lock().unwrap_or_else(|e| e.into_inner());
            pairs.iter().filter(|p| p.0 != p.1 && !memo.contains_key(&key(p))).collect()
        };
        // By the one it is asked of, whose history is then walked once.
        new.sort_unstable_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0)));
        new.dedup();
        if new.len() < 3 || self.is_shallow() {
            return;
        }
        let tips: Vec<&str> = new.iter().flat_map(|(one, all)| [one.as_str(), all.as_str()]).collect();
        let Some(read) = self.history(&tips) else { return };
        keep_ancestry(new.into_iter().filter_map(|p| Some((key(p), read.is_ancestor(&p.0, &p.1)?))));
    }

    /// The time of the newest commit that a history of `tips` has no room for, if it has more than that.
    pub fn past_history(&self, tips: &[&str]) -> Option<i64> {
        let skip = not_a_rev(format!("--skip={}", History::CAP));
        let mut args = args!["rev-list", "--timestamp", "-n1", skip].to_vec();
        args.extend(tips.iter().map(|id| not_a_rev(*id)));
        args.push("--".into());
        self.run(&args).ok()?.split_once(' ')?.0.parse().ok()
    }

    pub fn history(&self, tips: &[&str]) -> Option<History> {
        let mut ids: Vec<&str> = tips.iter().copied().filter(|t| is_full_id(t)).collect();
        ids.sort_unstable();
        ids.dedup();
        if ids.len() < 3 {
            return None;
        }
        let octopus = |ids: &[&str]| {
            let mut args = args!["merge-base", "--octopus"].to_vec();
            args.extend(ids.iter().map(|id| not_a_rev(*id)));
            self.run(&args).ok().map(|m| m.lines().next().unwrap_or_default().trim().to_string())
        };
        let base = match octopus(&ids) {
            Some(base) => base,
            None => {
                let here = self.here_among(&ids).ok()?;
                ids.retain(|id| here.contains_key(*id));
                if ids.len() < 3 {
                    return None;
                }
                octopus(&ids)?
            }
        };
        if !is_full_id(&base) {
            return None;
        }
        let cap = (History::CAP + 1).to_string();
        let mut args = args!["rev-list", "--parents", "-n", not_a_rev(cap)].to_vec();
        args.extend(ids.iter().map(|id| not_a_rev(*id)));
        args.extend(args![not_a_rev(format!("^{base}")), "--"]);
        let listed = self.run(&args).ok()?;
        if listed.lines().count() > History::CAP {
            tracing::debug!(target: "murdock::git", "history between {} tips is past {} commits; asking pair by pair", ids.len(), History::CAP);
            return None;
        }
        Some(History::read(&listed, ids.into_iter().map(str::to_string).collect()))
    }

    pub fn would_conflict(&self, target: &str, branch: &str) -> Result<bool> {
        let key = (self.rev_parse(target)?, self.rev_parse(branch)?);
        self.would_conflict_at(&key.0, &key.1)
    }

    pub fn would_conflict_at(&self, target: &str, branch: &str) -> Result<bool> {
        let key = (target.to_string(), branch.to_string());
        if let Some(hit) = self.conflicts.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return Ok(*hit);
        }
        let answer = self.squash_tree(target, branch)?.is_none();
        let mut memo = self.conflicts.lock().unwrap_or_else(|e| e.into_inner());
        if memo.len() >= CONFLICT_MEMO_CAP {
            memo.clear();
        }
        memo.insert(key, answer);
        Ok(answer)
    }

    pub fn is_merged_into(&self, branch: &str, target: &str, base: &str) -> Result<bool> {
        self.is_merged_over(branch, target, base, None)
    }

    /// The same, where `read` may say already that `target` has it all.
    fn is_merged_over(&self, branch: &str, target: &str, base: &str, read: Option<&History>) -> Result<bool> {
        let id = |rev: &str| if is_full_id(rev) { Ok(rev.to_string()) } else { self.rev_parse(rev) };
        let (tip, at) = (id(branch)?, id(target)?);
        if tip == base {
            return Ok(false);
        }
        // Nothing moved: a target at the base has no commit that this one lacks, so no copy of one either.
        if at == base && self.is_ancestor(base, &tip) {
            return Ok(false);
        }
        if read.and_then(|history| history.is_ancestor(&tip, &at)) == Some(true) {
            return Ok(true);
        }
        self.range_landed(&tip, &at, base)
    }

    pub fn landed_prefix(&self, branch: &str, target: &str, base: &str) -> Result<Option<String>> {
        let listed =
            self.run(&args!["rev-list", "--reverse", "--format=%H %T", self.range(base, branch)?])?;
        let range: Vec<(String, String)> = listed
            .lines()
            .filter(|l| !l.starts_with("commit "))
            .filter_map(|l| l.split_once(' ').map(|(c, t)| (c.to_string(), t.to_string())))
            .collect();
        if range.is_empty() {
            return Ok(None);
        }
        let copied = self.copied_prefix(&range, branch, target, base)?;
        let squashed = self.squashed_prefix(&range, target, base)?;
        Ok(copied.max(squashed).map(|ix| range[ix].0.clone()))
    }

    fn copied_prefix(
        &self,
        range: &[(String, String)],
        branch: &str,
        target: &str,
        base: &str,
    ) -> Result<Option<usize>> {
        let marks = self.run(&args!["cherry", self.rev(target)?, self.rev(branch)?, self.rev(base)?])?;
        let unlanded: std::collections::HashSet<&str> = marks
            .lines()
            .filter_map(|l| l.strip_prefix("+ "))
            .map(|l| l.split_whitespace().next().unwrap_or(l))
            .collect();
        Ok(range.iter().take_while(|(sha, _)| !unlanded.contains(sha.as_str())).count().checked_sub(1))
    }

    fn squashed_prefix(&self, range: &[(String, String)], target: &str, base: &str) -> Result<Option<usize>> {
        let gained = self.run(&args![
            "rev-list",
            "-n",
            not_a_rev(SQUASH_PROBES.to_string()),
            "--format=%H %P",
            self.range(base, target)?,
        ])?;
        let base = self.rev(base)?.to_string();
        let mut newest = None;
        for line in gained.lines().filter(|l| !l.starts_with("commit ")) {
            let mut parts = line.split_whitespace();
            let (Some(sha), Some(parent)) = (parts.next(), parts.next()) else { continue };
            let replayed = self.merge_from(parent, &base, sha, &[])?;
            if !replayed.status.success() {
                continue;
            }
            let replayed = String::from_utf8_lossy(&replayed.stdout);
            newest = newest.max(range.iter().position(|(_, tree)| *tree == replayed.trim_end()));
        }
        Ok(newest)
    }

    /// Whether `target` has all of `head` since `base`: tidying deletes by it. Asked of git once for the same three
    /// commits, but in a shallow clone, where git sees more once it is deepened.
    pub(crate) fn range_landed(&self, head: &str, target: &str, base: &str) -> Result<bool> {
        let id = |rev: &str| if is_full_id(rev) { Ok(rev.to_string()) } else { self.rev_parse(rev) };
        let ids = [id(head)?, id(target)?, id(base)?];
        let [head, target, base] = &ids.clone();
        if self.is_shallow() {
            return self.range_landed_asked(head, target, base);
        }
        let slot = {
            let mut memo = LANDED.lock().unwrap_or_else(|e| e.into_inner());
            if memo.len() >= LANDED_MEMO_CAP {
                memo.clear();
            }
            memo.entry((self.common_dir.clone(), ids)).or_default().clone()
        };
        let mut known = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(landed) = *known {
            return Ok(landed);
        }
        let landed = self.range_landed_asked(head, target, base)?;
        *known = Some(landed);
        Ok(landed)
    }

    fn range_landed_asked(&self, head: &str, target: &str, base: &str) -> Result<bool> {
        match self.has_ancestor(head, target) {
            Some(true) => return Ok(true),
            Some(false) => {}
            None => bail!("git did not say whether {target} has {head}"),
        }
        let equivalent = |head: &str| -> Result<bool> {
            let out = self.run(&args!["cherry", self.rev(target)?, self.rev(head)?, self.rev(base)?])?;
            Ok(!out.is_empty() && out.lines().all(|l| l.starts_with('-')))
        };
        let tree = self.rev(&format!("{head}^{{tree}}"))?;
        let squash = self.probe(tree.into(), &args!["-p", self.rev(base)?])?;
        let asker = crate::work::Asker::here();
        std::thread::scope(|s| {
            let copies = crate::work::spawn_scoped(s, "git", || {
                let _for = asker.attach();
                equivalent(head)
            });
            let squashed = equivalent(&squash);
            let copies = copies.join().unwrap_or_else(|_| bail!("reading {target} for {head} panicked"));
            Ok(copies? || squashed?)
        })
    }

    pub fn merged_among(&self, asked: &[(String, String, String)]) -> Vec<Result<bool>> {
        self.merged_among_over(asked, None)
    }

    pub fn merged_among_over(
        &self,
        asked: &[(String, String, String)],
        read: Option<&History>,
    ) -> Vec<Result<bool>> {
        let landed = crate::work::each("git", HOLDS_AT_ONCE, asked, |(branch, target, base)| {
            self.is_merged_over(branch, target, base, read)
        });
        let landed = landed.into_iter();
        landed.map(|l| l.unwrap_or_else(|_| bail!("asking whether a branch has landed panicked"))).collect()
    }

    pub fn is_clean(&self) -> Result<bool> {
        Ok(self.work_here()?.count() == 0)
    }

    pub fn dirty_files(&self) -> Result<usize> {
        Ok(self.work_here()?.count())
    }

    pub fn changed_paths(&self) -> Result<Vec<String>> {
        Ok(self.status(&[])?.into_iter().map(|(_, path)| path).collect())
    }

    pub fn rebase_in_progress(&self) -> bool {
        ["rebase-merge", "rebase-apply"].iter().any(|d| self.git_dir.join(d).exists())
    }

    /// What was begun here and is neither finished nor given up.
    pub fn unfinished(&self) -> Option<Unfinished> {
        if self.rebase_in_progress() {
            Some(Unfinished::Rebase)
        } else if self.git_dir.join("MERGE_HEAD").exists() {
            Some(Unfinished::Merge)
        } else {
            layout::cherry_picking(&self.git_dir, &self.common_dir).then_some(Unfinished::CherryPick)
        }
    }

    /// The branch checked out here, also while a rebase of it has HEAD off it.
    pub fn branch_here(&self) -> Result<String> {
        layout::rebased_in(&self.git_dir).map_or_else(|| self.current_branch(), Ok)
    }

    /// Every branch that an unfinished rebase holds, in any checkout of the repository.
    pub fn rebased_branches(&self) -> Vec<String> {
        self.checkout_dirs().filter_map(|dir| layout::rebased_in(&dir)).collect()
    }

    /// Why git would not delete `branch`, beside that it is checked out: a bisect goes back to it, or a rebase takes it
    /// along (`--update-refs`), in any checkout of the repository.
    pub fn kept_for(&self, branch: &str) -> Option<&'static str> {
        let has = |dir: &Path, file: &str, line: &str| {
            std::fs::read_to_string(dir.join(file)).is_ok_and(|text| text.lines().any(|l| l == line))
        };
        let whole = format!("refs/heads/{branch}");
        self.checkout_dirs().find_map(|dir| {
            let bisects = has(&dir, "BISECT_START", branch).then_some("bisect");
            bisects.or_else(|| has(&dir, "rebase-merge/update-refs", &whole).then_some("rebase"))
        })
    }

    /// What git keeps of each checkout.
    fn checkout_dirs(&self) -> impl Iterator<Item = PathBuf> {
        let linked = std::fs::read_dir(self.common_dir.join("worktrees")).into_iter().flatten().flatten();
        std::iter::once(self.common_dir.clone()).chain(linked.map(|e| e.path()))
    }

    pub fn rebase_onto(&self, new_base: &str, old_base: &str, branch: &str) -> Result<Rebase> {
        // git rebases a full ref name detached; a bare name it looks up as a branch first.
        let branch = not_a_rev(branch);
        let mut onto = args!["-c", "rebase.updateRefs=false", "rebase", "--quiet", "--onto"].to_vec();
        onto.extend(args![self.rev(new_base)?, "--", self.rev(old_base)?, branch]);
        match self.run(&onto) {
            Ok(_) => Ok(Rebase::Done),
            Err(e) if self.rebase_in_progress() => Ok(Rebase::Conflict(format!("{e:#}"))),
            Err(e) => Err(e),
        }
    }

    pub fn show_file(&self, rev: Option<&str>, path: &str) -> Result<String> {
        match rev {
            Some(rev) => self.exec_raw(&args!["show", self.rev_at(rev, path)?], &[], None),
            None => plain::text(&self.root.join(path)).with_context(|| format!("reading {path}")),
        }
    }

    /// The file as it is, text or not.
    pub fn show_bytes(&self, rev: &str, path: &str) -> Result<Vec<u8>> {
        let out = self.output(&args!["show", self.rev_at(rev, path)?])?;
        if !out.status.success() {
            bail!("reading {path}: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(out.stdout)
    }

    pub fn is_link(&self, rev: &str, path: &str) -> Result<bool> {
        let found =
            self.names(&args!["ls-tree", "--full-tree", self.rev(rev)?, "--", crate::git::not_a_rev(path)])?;
        Ok(found.first().is_some_and(|entry| entry.starts_with("120000 ")))
    }

    pub fn list_files(&self, rev: Option<&str>) -> Result<Vec<String>> {
        let mut files = match rev {
            Some(rev) => self.names(&args!["ls-tree", "-r", "--name-only", self.rev(rev)?])?,
            None => self.names(&args!["ls-files", "--cached", "--others", "--exclude-standard"])?,
        };
        files.sort();
        files.dedup();
        Ok(files)
    }

    /// The files where it clashes, as then nothing is merged.
    pub fn merge_in(&self, rev: &str) -> Result<Vec<String>> {
        match self.run(&args!["merge", "--no-edit", "--quiet", self.rev(rev)?]) {
            Ok(_) => Ok(Vec::new()),
            Err(e) if self.git_dir.join("MERGE_HEAD").exists() => {
                let clash = self.run(&args!["diff", "--name-only", "--diff-filter=U", "-z"]);
                self.run(&args!["merge", "--abort"])
                    .with_context(|| format!("aborting the merge after: {e:#}"))?;
                let files: Vec<String> =
                    clash?.split('\0').filter(|f| !f.is_empty()).map(str::to_string).collect();
                if files.is_empty() { Err(e) } else { Ok(files) }
            }
            Err(e) => Err(e),
        }
    }

    pub fn rebase_abort(&self) -> Result<()> {
        self.run(&args!["rebase", "--abort"])?;
        Ok(())
    }

    pub(crate) fn fast_forward_branch(&self, remote: &str, branch: &str) -> Result<()> {
        self.fetch_branch(remote, branch)?;
        self.advance(branch, &format!("refs/remotes/{remote}/{branch}"))
    }

    pub fn advance(&self, branch: &str, to: &str) -> Result<()> {
        let (at, want) = (self.rev_parse(branch)?, self.rev_parse(to)?);
        if at == want {
            return Ok(());
        }
        let ahead = || NotUpdated::ahead(branch, to.strip_prefix("refs/remotes/").unwrap_or(to));
        if !self.is_ancestor(branch, to) {
            return Err(ahead().into());
        }
        let moved = self.move_branches(&[Move { branch: branch.to_string(), from: at, to: want }]);
        moved.map_err(|e| match e.downcast::<replay::Held>() {
            Ok(by) => NotUpdated::held(self, by).into(),
            // Somebody committed to it in the middle of this.
            Err(_) if self.branch_exists(branch) && !self.is_ancestor(branch, to) => ahead().into(),
            Err(e) => e,
        })
    }

    pub fn branches_holding(&self, sha: &str) -> Result<std::collections::HashSet<String>> {
        let out = self.run(&args![
            "for-each-ref",
            "--contains",
            self.rev(sha)?,
            "--format=%(refname)",
            "refs/heads"
        ])?;
        Ok(out.lines().filter_map(|r| r.strip_prefix("refs/heads/")).map(str::to_string).collect())
    }

    pub fn unique_commits(&self, branch: &str, trunk: &str) -> Result<usize> {
        let out = self.run(&args![
            "rev-list",
            "--count",
            self.rev(branch)?,
            "--not",
            self.rev(trunk)?,
            "--remotes"
        ])?;
        Ok(out.trim().parse().unwrap_or(0))
    }

    pub fn current_branch(&self) -> Result<String> {
        layout::head_branch(&self.git_dir).ok_or_else(|| match self.unfinished() {
            Some(begun) => anyhow!(begun.says()),
            None => anyhow!("HEAD is detached; check out a branch first"),
        })
    }

    pub fn trunk(&self) -> Result<String> {
        let origin_head = layout::symref(&self.git_dir, &self.common_dir, "refs/remotes/origin/HEAD");
        if let Some(r) = origin_head.as_deref().and_then(|r| r.strip_prefix("refs/remotes/")) {
            return Ok(r.strip_prefix("origin/").unwrap_or(r).to_string());
        }
        for candidate in ["main", "master"] {
            if self.ref_exists(&format!("refs/heads/{candidate}")) {
                return Ok(candidate.to_string());
            }
        }
        if self.remote_tip("origin", "HEAD").is_none() {
            let branches = self.local_branches()?;
            if branches.len() <= 1 {
                return self.current_branch();
            }
            if let Ok(default) = self.run(&args!["config", "--get", "init.defaultBranch"])
                && self.branch_exists(&default)
            {
                return Ok(default);
            }
        }
        bail!("cannot tell which branch is trunk: no origin/HEAD, main, or master")
    }

    pub fn head_message_of(&self, rev: &str) -> Result<CommitMessage> {
        let subject = self.run(&args!["log", "-1", "--format=%s", self.rev(rev)?])?;
        let body = self.run(&args!["log", "-1", "--format=%b", self.rev(rev)?])?;
        Ok(CommitMessage { subject, body: body.trim().to_string() })
    }

    pub fn subjects(&self, base: &str, head: &str) -> Result<Vec<String>> {
        let out = self.run(&args!["log", "--format=%s", self.range(base, head)?])?;
        Ok(out.lines().filter(|l| !l.is_empty()).map(str::to_string).collect())
    }

    /// The commits of `heads` that no branch of origin has, as last heard, nor one of `upstream`, the project where
    /// origin is my fork of it. A head that is not here is left out.
    pub fn new_to_origin(&self, heads: &[&str]) -> Result<Vec<Sent>> {
        let is_hash = |h: &&&str| h.len() >= 7 && h.bytes().all(|b| b.is_ascii_hexdigit());
        let heads: Vec<Arg> = heads.iter().filter(is_hash).map(|h| not_a_rev(*h)).collect();
        if heads.is_empty() {
            return Ok(Vec::new());
        }
        let mut asked = args!["log", "--ignore-missing", "--format=%H %ae%x09%an"].to_vec();
        asked.extend(heads);
        asked.extend(args!["--not", "--remotes=origin", "--remotes=upstream", "--"]);
        // A partial clone would fetch each that is not here.
        let out = self.exec(&asked, &[("GIT_NO_LAZY_FETCH", "1")], None)?;
        let commit = |l: &str| {
            let (sha, by) = l.split_once(' ')?;
            let (address, author) = by.split_once('\t')?;
            Some(Sent { sha: sha.into(), address: address.into(), author: author.into() })
        };
        Ok(out.lines().filter_map(commit).collect())
    }

    /// Who made the commit at `rev`, unless that is whoever commits here. A rebase keeps the author, so it is the
    /// committer, and the author where the host itself committed for somebody.
    pub fn made_elsewhere(&self, rev: &str) -> Option<String> {
        let by =
            self.run(&args!["log", "-1", "--format=%ce%x09%cn%x09%ae%x09%an", self.rev(rev).ok()?]).ok()?;
        let [committer, made, author, wrote] = by.split('\t').collect::<Vec<_>>()[..] else { return None };
        let (address, name) =
            if committer.starts_with("noreply@") { (author, wrote) } else { (committer, made) };
        (address != self.my_address() && !name.is_empty()).then(|| name.to_string())
    }

    /// The address that commits made here are under.
    pub fn my_address(&self) -> String {
        self.run(&args!["config", "user.email"]).unwrap_or_default()
    }

    pub fn commits(&self, base: &str, head: &str) -> Result<Vec<Commit>> {
        self.log(&args!["log", LOG_FORMAT, self.range(base, head)?])
    }

    /// The commits `head` has after `base`, or all of them, that no branch of origin has as last heard,
    /// those of `gone` left out.
    pub fn commits_not_there(&self, base: Option<&str>, head: &str, gone: &[&str]) -> Result<Vec<Commit>> {
        let mut asked = args!["log", LOG_FORMAT, self.rev(head)?, "--not"].to_vec();
        asked.extend(gone.iter().map(|b| not_a_rev(format!("--exclude=origin/{b}"))));
        asked.push("--remotes=origin".into());
        if let Some(base) = base {
            asked.push(self.rev(base)?.into());
        }
        self.log(&asked)
    }

    /// The commits of `there` whose change `here` does not have, in any commit.
    pub fn commits_changed(&self, here: &str, there: &str) -> Result<Vec<Commit>> {
        self.log(&args!["log", LOG_FORMAT, "--cherry-pick", "--right-only", self.either(here, there)?])
    }

    /// The titles of the commits `head` has that `over` has in no form, oldest first, what any of `under` has left out.
    /// One that was amended or rebased is the commit it was: its author and the moment it was written stay.
    pub fn commits_added(&self, over: &str, head: &str, under: &[&str]) -> Result<Vec<String>> {
        let mut asked = args![
            "log",
            "--reverse",
            "--left-right",
            "--cherry-mark",
            "--format=%m%x00%an %at%x00%h%x00%s%x00",
            self.either(over, head)?,
            "--not"
        ]
        .to_vec();
        for rev in under {
            asked.push(self.rev(rev)?.into());
        }
        let out = self.exec_raw(&asked, &[], None)?;
        let fields: Vec<&str> = out.split('\0').collect();
        let (mut had, mut new) = (Vec::new(), Vec::new());
        for [mark, written, id, title] in fields.as_chunks::<4>().0 {
            let title = if title.is_empty() { id } else { title };
            match mark.trim_start() {
                "<" => had.push((*written, *title)),
                ">" => new.push((*written, *title)),
                _ => {}
            }
        }
        // Two may be written in one second, so each stands for one, by its title first.
        for by_title in [true, false] {
            new.retain(|n| {
                let was = had.iter().position(|h| h.0 == n.0 && (!by_title || h.1 == n.1));
                was.map(|at| had.swap_remove(at)).is_none()
            });
        }
        Ok(new.into_iter().map(|(_, title)| title.to_string()).collect())
    }

    /// The commits of `there` that `here` lacks, leaving out those it has rewritten with the same change,
    /// unless that is all of them.
    pub fn commits_lacked(&self, here: &str, there: &str) -> Result<Vec<Commit>> {
        let new = self.commits_changed(here, there)?;
        if new.is_empty() { self.commits(here, there) } else { Ok(new) }
    }

    /// The same commits, read.
    pub(crate) fn read_commits(&self, ids: &[String]) -> Result<Vec<Commit>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut asked = args!["log", "--no-walk=unsorted", LOG_FORMAT].to_vec();
        for id in ids {
            asked.push(self.rev(id)?.into());
        }
        Ok(commits_in(&self.standing_text(&asked, "")?))
    }

    /// The commits of `of` that none of `not` has, newest first: all, or with a flag of `git rev-list` some.
    pub(crate) fn only_in(&self, of: &str, not: &[&str], flag: Option<&'static str>) -> Result<Vec<String>> {
        let mut asked = args!["rev-list", "--topo-order"].to_vec();
        asked.extend(flag.map(Arg::from));
        asked.extend(args![self.rev(of)?, "--not"]);
        for not in not {
            asked.push(self.rev(not)?.into());
        }
        Ok(self.standing_text(&asked, "")?.lines().map(str::to_string).collect())
    }

    /// The commits something had when it was at each of `once` and that none of `now` has, as they are or
    /// rewritten with the same change.
    pub fn commits_gone(&self, once: &[String], now: &[&str]) -> Result<Vec<Gone>> {
        if once.is_empty() {
            return Ok(Vec::new());
        }
        let mut args = args!["log", LOG_FORMAT].to_vec();
        for at in once {
            args.push(self.rev(at)?.into());
        }
        args.push("--not".into());
        for at in now {
            args.push(self.rev(at)?.into());
        }
        let mut gone = self.log(&args)?;
        let mut rewritten = HashSet::new();
        for at in now {
            if gone.is_empty() {
                break;
            }
            let lacks = self.lacks(once, at)?;
            gone.retain(|c| lacks.contains_key(&c.sha));
            rewritten.extend(lacks.into_iter().filter(|(_, rewritten)| *rewritten).map(|(sha, _)| sha));
        }
        let gone = self.one_of_each_change(gone)?;
        Ok(gone.into_iter().map(|c| Gone { rewritten: rewritten.contains(&c.sha), commit: c }).collect())
    }

    fn one_of_each_change(&self, mut commits: Vec<Commit>) -> Result<Vec<Commit>> {
        if commits.len() < 2 {
            return Ok(commits);
        }
        let mut args = args!["log", "--no-walk", "--format=%H", "-p", "--binary"].to_vec();
        for c in &commits {
            args.push(self.rev(&c.sha)?.into());
        }
        let said = self.run_with_stdin(&args!["patch-id", "--stable"], &self.exec_raw(&args, &[], None)?)?;
        let change: HashMap<&str, &str> =
            said.lines().filter_map(|l| l.split_once(' ')).map(|(change, commit)| (commit, change)).collect();
        let mut seen = std::collections::HashSet::new();
        // One that changes no file has no such ID.
        commits.retain(|c| change.get(c.sha.as_str()).is_none_or(|change| seen.insert(*change)));
        Ok(commits)
    }

    /// `gone`, each of which one of `once` has, by whether `here` has them too: as they are or with the same
    /// change, and rewritten to another one where `now` had not even that.
    pub fn part_held(&self, once: &[String], gone: Vec<Gone>, here: &str) -> Result<(Vec<Gone>, Vec<Gone>)> {
        if gone.is_empty() {
            return Ok(Default::default());
        }
        let lacks = self.lacks(once, here)?;
        Ok(gone.into_iter().partition(|g| match lacks.get(&g.commit.sha) {
            None => true,
            Some(rewritten) => *rewritten && !g.rewritten,
        }))
    }

    fn share_a_file(&self, one: &str, other: &str) -> bool {
        let files = |sha: &str| {
            self.names(&args!["diff-tree", "--no-commit-id", "--name-only", "-r", self.rev(sha)?])
        };
        let (Ok(one), Ok(other)) = (files(one), files(other)) else { return false };
        one.iter().any(|f| other.contains(f))
    }

    /// What one of `once` has and `here` has no commit of the same change for, each with whether it has the commit
    /// rewritten to another. An amend and a rebase keep who wrote a commit and when, which a script may give to
    /// several: those are told apart by subject and file, and each stands for one.
    fn lacks(&self, once: &[String], here: &str) -> Result<HashMap<String, bool>> {
        let mut lacks: HashMap<String, bool> = HashMap::new();
        for at in once {
            let out = self.run(&args![
                "log",
                "--cherry-pick",
                "--left-right",
                "--reverse",
                "--format=%m%H%x00%an <%ae> %at%x00%s",
                self.either(here, at)?
            ])?;
            let wrote =
                out.lines().filter_map(|l| <[&str; 3]>::try_from(l.splitn(3, '\0').collect::<Vec<_>>()).ok());
            let (mut mine, mut theirs): (Vec<_>, Vec<_>) = wrote.partition(|[sha, ..]| sha.starts_with('<'));
            for by_file in [false, true] {
                theirs.retain(|[sha, who_when, subject]| {
                    let same = mine.iter().position(|[own, who, says]| {
                        who == who_when
                            && if by_file { self.share_a_file(&own[1..], &sha[1..]) } else { says == subject }
                    });
                    if let Some(i) = same {
                        mine.remove(i);
                        lacks.entry(sha[1..].to_string()).or_insert(true);
                    }
                    same.is_none()
                });
            }
            lacks.extend(theirs.iter().map(|[sha, ..]| (sha[1..].to_string(), false)));
        }
        Ok(lacks)
    }

    pub fn blame_line(&self, rev: &str, path: &str, line: u32) -> Result<Commit> {
        let at = format!("{line},{line}");
        let out = self.run(&args![
            "blame",
            "--porcelain",
            "-L",
            not_a_rev(at),
            self.rev(rev)?,
            "--",
            not_a_rev(path)
        ])?;
        let sha = out.split_whitespace().next().with_context(|| format!("no blame for {path}:{line}"))?;
        self.commit_of(sha)
    }

    pub fn commit_of(&self, rev: &str) -> Result<Commit> {
        self.log(&args!["log", "-1", LOG_FORMAT, self.rev(rev)?])?
            .into_iter()
            .next()
            .with_context(|| format!("{rev} names no commit"))
    }

    fn log(&self, args: &[Arg]) -> Result<Vec<Commit>> {
        Ok(commits_in(&self.exec_raw(args, &[], None)?))
    }

    pub fn commit_date(&self, rev: &str) -> Result<String> {
        self.run(&args!["log", "-1", "--format=%cI", self.rev(rev)?])
    }

    pub fn remote_url(&self, remote: &str) -> Result<String> {
        self.run(&args!["remote", "get-url", not_a_rev(remote)])
    }

    /// The addresses of every remote, as they are written.
    pub fn remote_urls(&self) -> Result<Vec<String>> {
        let all = self.run(&args!["remote", "-v"])?;
        let address = |line: &str| Some(line.split_once('\t')?.1.rsplit_once(' ')?.0.to_string());
        Ok(all.lines().filter_map(address).collect())
    }

    pub fn repository(&self) -> Result<RepoRef> {
        if self.has_origin()?
            && let Some(repo) = parse_remote(&self.remote_url("origin")?)
        {
            return Ok(repo);
        }
        Ok(RepoRef::local(self.git_common_dir()))
    }

    pub fn origin_url(&self) -> Result<Option<String>> {
        if !self.has_origin()? {
            return Ok(None);
        }
        Ok(Some(self.run(&args!["remote", "get-url", "origin"])?))
    }

    pub fn has_origin(&self) -> Result<bool> {
        if let Some(config) = plain_config(&self.common_dir) {
            return Ok(config
                .lines()
                .any(|l| l.split_whitespace().collect::<String>() == "[remote\"origin\"]"));
        }
        Ok(self.run(&args!["remote"])?.lines().any(|r| r == "origin"))
    }

    pub fn add_origin(&self, url: &str) -> Result<()> {
        let url = url.trim();
        if url.is_empty() || url.starts_with('-') || url.contains(['\n', '\r']) {
            bail!("enter an origin URL or repository path");
        }
        if self.has_origin()? {
            bail!("this repository already has an origin");
        }
        self.run(&args!["remote", "add", "origin", not_a_rev(url)])?;
        Ok(())
    }

    pub fn changed_since(&self, rev: &str, paths: &[&str]) -> Result<Vec<String>> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let paths: Vec<Arg> = paths.iter().map(|p| literal(p)).collect();
        self.names(&[&args!["diff", "--name-only", self.rev(rev)?, "--"], &paths[..]].concat())
    }

    pub fn tracked_paths(&self) -> Result<std::collections::HashSet<String>> {
        Ok(self.names(&args!["ls-files"])?.into_iter().collect())
    }

    pub fn subjects_of(&self, head: &str) -> Result<Vec<String>> {
        let out = self.run(&args!["log", "--format=%s", self.rev(head)?, "--"])?;
        Ok(out.lines().filter(|l| !l.is_empty()).map(str::to_string).collect())
    }

    pub fn empty_tree(&self) -> Result<String> {
        let args = ["hash-object", "-w", "-t", "tree", "--stdin"];
        self.exec_plain(&args, &[], None).map(|id| id.trim_end().to_string())
    }

    pub fn remote_repo(&self, remote: &str) -> Result<RepoRef> {
        let url = self.remote_url(remote)?;
        parse_remote(&url).with_context(|| format!("cannot read owner/repo from remote url {url}"))
    }

    /// One push of these commits, each over the tip it names, all of them or none. Says what was refused, and
    /// what git has no answer of. No tag goes with it that nobody named.
    pub fn upload(&self, remote: &str, all: &[Send<'_>]) -> Result<Vec<Refused>> {
        let mut args = args!["push", "--porcelain", "--no-follow-tags"].to_vec();
        // A host may not have it, and one branch goes whole without.
        if all.len() > 1 {
            args.push("--atomic".into());
        }
        for Send { branch, over, .. } in all {
            let over = over.as_deref().unwrap_or_default();
            args.push(not_a_rev(format!("--force-with-lease=refs/heads/{branch}:{over}")));
        }
        args.push(not_a_rev(remote));
        args.extend(all.iter().map(|s| not_a_rev(format!("{}:refs/heads/{}", s.commit, s.branch))));
        let (code, report) = self.exec_reporting(&args)?;
        let unlike = fetch::formats_differ(&report);
        // `FLAG\tCOMMIT:refs/heads/BRANCH\tWHAT BECAME OF IT`
        let lines: Vec<Vec<&str>> = report.lines().map(|l| l.split('\t').collect()).collect();
        // With no word of any branch it ends so where a hook here said no, and over http where the push was cut.
        let cut = |l: &str| l.starts_with("fatal:") || l.contains("RPC failed");
        // Git says so before it sends anything.
        let one_by_one = report.contains("does not support --atomic push");
        let unsent = one_by_one || unlike || code == Some(1) && !report.lines().any(cut);
        let of = |s: &Send<'_>| {
            let to = format!(":refs/heads/{}", s.branch);
            let line = lines.iter().find(|l| l.len() > 2 && l[1].ends_with(&to));
            let (reason, ours, said) = match line {
                Some(l) if l[0] != "!" => return None,
                Some(l) => (l[2], l[2].starts_with("[rejected]"), !l[2].starts_with("[remote failure]")),
                None if code == Some(0) => return None,
                None if one_by_one => ("origin does not take several branches in one push", true, true),
                None => (report.trim(), unsent, unsent),
            };
            Some(Refused { branch: s.branch.to_string(), reason: reason.trim().to_string(), ours, said })
        };
        Ok(all.iter().filter_map(of).collect())
    }

    /// Where a push to `remote` goes, for who asks what is there: its name, unless it pushes to another
    /// address than it fetches from.
    pub fn pushes_to(&self, remote: &str) -> Result<String> {
        if remote == "origin" && !self.has_origin()? {
            bail!(NO_ORIGIN);
        }
        let to = self.run(&args!["remote", "get-url", "--push", not_a_rev(remote)])?;
        Ok(if to == self.remote_url(remote)? { remote.to_string() } else { to })
    }

    /// Whether a push to origin goes where origin is read from, and nowhere else.
    pub fn pushes_home(&self) -> Result<bool> {
        let all = self.run(&args!["remote", "get-url", "--push", "--all", "origin"])?;
        let (to, home) = (all.trim(), self.remote_url("origin")?);
        let place = |url: &str| remote_address(url).map(|at| at.to_lowercase());
        Ok(to == home || !to.contains('\n') && place(to).is_some() && place(to) == place(&home))
    }

    /// What git tells the host with every push, by its settings. An empty one takes back those before it.
    pub fn push_options(&self) -> Result<Vec<String>> {
        let set = self.run(&args!["config", "--list", "-z"])?;
        let all = set.split('\0').filter_map(|one| {
            let (key, value) = one.split_once('\n').unwrap_or((one, ""));
            (key == "push.pushoption").then(|| value.to_string())
        });
        Ok(all.fold(Vec::new(), |mut said, one| {
            if one.is_empty() {
                said.clear()
            } else {
                said.push(one)
            }
            said
        }))
    }

    /// Brings the commits these branches are at there, and writes no ref for them.
    pub fn fetch_commits(&self, remote: &str, branches: &[&str]) -> Result<()> {
        let mut args = args!["fetch", "--quiet", "--no-tags", "--no-write-fetch-head", "--refmap="].to_vec();
        args.push(not_a_rev(remote));
        args.extend(branches.iter().map(|b| not_a_rev(format!("refs/heads/{b}"))));
        self.run(&args)?;
        Ok(())
    }

    /// What `push --set-upstream` does, which it leaves out for a push of a commit. One that follows a branch
    /// of its own name elsewhere, as trunk does in a fork, goes on doing so.
    pub fn follow_remote(&self, remote: &str, branches: &[&str]) -> Result<()> {
        let mut args = args!["for-each-ref", "--format=%(refname:lstrip=2) %(upstream:lstrip=3)"].to_vec();
        args.extend(branches.iter().map(|b| not_a_rev(format!("refs/heads/{b}"))));
        let follows = self.run(&args)?;
        for b in branches {
            if !follows.lines().any(|l| l == format!("{b} {b}")) {
                self.run(&args!["config", not_a_rev(format!("branch.{b}.remote")), not_a_rev(remote)])?;
                let merge = not_a_rev(format!("refs/heads/{b}"));
                self.run(&args!["config", not_a_rev(format!("branch.{b}.merge")), merge])?;
            }
        }
        Ok(())
    }

    pub fn remote_heads(&self, remote: &str, branches: &[&str]) -> Result<HashMap<String, String>> {
        if branches.is_empty() {
            return Ok(HashMap::new());
        }
        let mut args = args!["ls-remote", "--heads", not_a_rev(remote)].to_vec();
        args.extend(branches.iter().map(|b| not_a_rev(format!("refs/heads/{b}"))));
        let mut heads = self.heads_listed(&args)?;
        // Git takes a name for the end of one, so more may have come.
        heads.retain(|name, _| branches.contains(&name.as_str()));
        Ok(heads)
    }

    /// Every branch the remote has now, asked of it rather than read from the last fetch.
    pub fn all_remote_heads(&self, remote: &str) -> Result<HashMap<String, String>> {
        self.heads_listed(&args!["ls-remote", "--heads", not_a_rev(remote)])
    }

    fn heads_listed(&self, asked: &[Arg]) -> Result<HashMap<String, String>> {
        let one = |line: &str| {
            let (sha, name) = line.split_once('\t')?;
            Some((name.strip_prefix("refs/heads/")?.to_string(), sha.to_string()))
        };
        Ok(self.run(asked)?.lines().filter_map(one).collect())
    }

    /// Put `branch` on the remote at `sha`, provided the remote has it at `was` (`None`: not at
    /// all), and note it in the tracking ref.
    pub fn put_remote_branch(&self, remote: &str, sha: &str, branch: &str, was: Option<&str>) -> Result<()> {
        self.run(&args![
            "push",
            "--quiet",
            not_a_rev(format!("--force-with-lease=refs/heads/{branch}:{}", was.unwrap_or(""))),
            not_a_rev(remote),
            not_a_rev(format!("{sha}:refs/heads/{branch}"))
        ])?;
        self.note_remote_branch(remote, branch, sha)
    }

    /// Note in the tracking ref that the remote has `branch` at `sha`, as a fetch would.
    pub fn note_remote_branch(&self, remote: &str, branch: &str, sha: &str) -> Result<()> {
        self.run(&args!["update-ref", not_a_rev(format!("refs/remotes/{remote}/{branch}")), not_a_rev(sha)])?;
        Ok(())
    }

    /// The same for what a command heard of and did not do, so it is not written down as a move of its own
    /// (`moved`). Left as it was where a name from before is in the way, as `team` is of `team/one`.
    pub fn note_fetched(&self, remote: &str, branch: &str, at: Option<&str>) {
        let name = format!("refs/remotes/{remote}/{branch}");
        let words = match at {
            Some(at) => vec!["update-ref", "-m", "fetch", &name, at],
            None => vec!["update-ref", "-d", &name],
        };
        if let Err(e) = self.exec_plain(&words, &[], None) {
            tracing::warn!(target: "murdock::git", "{remote}/{branch} is not noted: {e:#}");
        }
    }

    /// The same for what a push from here put there, whose answer was lost: what git notes of one it heard of.
    pub fn note_pushed(&self, remote: &str, branch: &str, sha: &str) -> Result<()> {
        let name = not_a_rev(format!("refs/remotes/{remote}/{branch}"));
        self.run(&args!["update-ref", "-m", "update by push", name, not_a_rev(sha)])?;
        Ok(())
    }

    /// `git branch --set-upstream-to`: `branch` pulls from and pushes to its namesake on `remote`.
    pub fn set_upstream_to(&self, branch: &str, remote: &str) -> Result<()> {
        self.run(&args![
            "branch",
            not_a_rev(format!("--set-upstream-to={remote}/{branch}")),
            "--",
            not_a_rev(branch)
        ])?;
        Ok(())
    }

    /// `branch` pulls from nothing by itself, as one that was never pushed.
    pub fn follow_nothing(&self, branch: &str) -> Result<()> {
        if !self
            .run(&args!["for-each-ref", "--format=%(upstream)", not_a_rev(format!("refs/heads/{branch}"))])?
            .is_empty()
        {
            self.run(&args!["branch", "--unset-upstream", "--", not_a_rev(branch)])?;
        }
        Ok(())
    }

    /// The branch `branch` was renamed from, if its newest reflog entry is `git branch -m`'s.
    pub fn renamed_from(&self, branch: &str) -> Option<String> {
        let said = self
            .run(&args!["log", "-g", "-1", "--format=%gs", not_a_rev(format!("refs/heads/{branch}"))])
            .ok()?;
        let rest = said.trim().strip_prefix("Branch: renamed refs/heads/")?;
        let (old, new) = rest.split_once(" to refs/heads/")?;
        (new == branch).then(|| old.to_string())
    }

    pub fn forget_remote_branch(&self, remote: &str, branch: &str) {
        self.run(&args!["update-ref", "-d", not_a_rev(format!("refs/remotes/{remote}/{branch}"))]).ok();
    }

    pub fn newest(&self, branch: &str) -> String {
        let local = self.rev_parse(branch).ok();
        let origin = self.remote_tip("origin", branch);
        newest_of(self, branch, local.as_deref(), origin.as_deref())
    }

    pub fn remote_tip(&self, remote: &str, branch: &str) -> Option<String> {
        let full = format!("refs/remotes/{remote}/{branch}");
        if let Some(found) = self.snapshot_ref(&full) {
            return found;
        }
        self.run(&args!["rev-parse", "--verify", "-q", not_a_rev(full)]).ok()
    }

    pub fn was_at(&self, branch: &str, sha: &str) -> bool {
        self.stood_at(branch).contains(sha)
    }

    /// Every commit `branch` was at here, whoever made it.
    pub(crate) fn stood_at(&self, branch: &str) -> HashSet<String> {
        let at = args!["reflog", "show", "--format=%H", not_a_rev(format!("refs/heads/{branch}")), "--"];
        self.run(&at).unwrap_or_default().lines().map(str::to_string).collect()
    }

    /// Whether `branch` here has `sha`, or had it at some time since it was at `from`.
    pub fn ever_had(&self, branch: &str, sha: &str, from: &str) -> bool {
        let at = args!["reflog", "show", "--format=%H", not_a_rev(format!("refs/heads/{branch}")), "--"];
        let since = |log: String| {
            let since = log.lines().map(str::trim).take_while(|at| *at != from);
            since.into_iter().any(|at| self.is_ancestor(sha, at))
        };
        self.is_ancestor(sha, branch) || self.run(&at).is_ok_and(since)
    }

    pub fn pushed_from_here(&self, branch: &str, sha: &str) -> bool {
        sha.len() >= 7 && self.pushed_to(branch).iter().any(|at| at.starts_with(sha))
    }

    /// Every commit a push from here took `branch` to on origin.
    fn pushed_to(&self, branch: &str) -> Vec<String> {
        self.stood_there(branch).into_iter().filter(|s| s.pushed).map(|s| s.at).collect()
    }

    /// Whether a push from here put `branch` at `now` there and its answer was lost: it was at that commit here,
    /// which was made here and follows from none that origin had in `once`.
    pub fn sent_unheard(&self, branch: &str, now: &str, once: &[String]) -> bool {
        let mine = || {
            let by = self.run(&args!["show", "-s", "--format=%ce", not_a_rev(now)]);
            by.is_ok_and(|by| self.run(&args!["config", "user.email"]).is_ok_and(|me| me == by))
        };
        once.iter().all(|at| at == now || !self.is_ancestor(now, at))
            && self.was_at(branch, now)
            && !self.pushed_from_here(branch, now)
            && mine()
    }

    /// Every commit origin had `branch` at since a push from here took it to the last of them, as far as was heard
    /// here and is still here. Where no such push is written down, `sent` is what was noted of it. Where nothing is, it is
    /// a guess, and has where the branch is here too.
    pub fn had_since_push(&self, branch: &str, sent: &[&str]) -> (Vec<String>, bool) {
        let (mut had, is_guess) = self.known_since_push(branch, sent);
        if is_guess {
            had.extend(self.rev_parse(branch).ok().filter(|at| !had.contains(at)));
        }
        (had, is_guess)
    }

    /// The same by what is written down alone, and whether that says nothing of where the branch here came from: it
    /// follows one that is gone or was made again, so all of it may have been there.
    pub(crate) fn known_since_push(&self, branch: &str, sent: &[&str]) -> (Vec<String>, bool) {
        let there = not_a_rev(on_origin(branch));
        let out = self.run(&args!["reflog", "show", "--format=%H %gs", there, "--"]).unwrap_or_default();
        let mut had: Vec<String> = self.remote_tip("origin", branch).into_iter().collect();
        let (mut pushed, mut is_guess) = (false, false);
        for (at, said) in out.lines().filter_map(|l| l.split_once(' ')) {
            had.push(at.to_string());
            pushed = said.starts_with("update by push");
            if pushed {
                break;
            }
        }
        if !pushed {
            // A clone and a fetch that makes the ref note nothing of before. git says where a ref was before the
            // oldest entry by a number one past it.
            let before = format!("{}@{{{}}}", on_origin(branch), out.lines().count());
            let before = self.run(&args!["rev-parse", "--verify", "-q", not_a_rev(before)]).ok();
            let mut of_old = vec![before, self.made_from_origin(branch)];
            of_old.extend(sent.iter().map(|at| Some((*at).to_string())));
            let anew = had.is_empty() || !out.is_empty();
            is_guess = anew && of_old.iter().all(Option::is_none) && self.follows_its_own(branch);
            had.extend(of_old.into_iter().flatten());
        }
        let mut seen = HashSet::new();
        had.retain(|at| seen.insert(at.clone()) && self.has_commit(at));
        (had, is_guess)
    }

    /// Whether `branch` is set to pull from its namesake on origin, be that there or not.
    pub fn follows_its_own(&self, branch: &str) -> bool {
        let name = not_a_rev(format!("refs/heads/{branch}"));
        self.run(&args!["for-each-ref", "--format=%(upstream)", name]).is_ok_and(|up| up == on_origin(branch))
    }

    /// Whether a fetch from origin says where `branch` is there.
    pub fn follows_on_origin(&self, branch: &str) -> bool {
        let (name, all) =
            (format!("refs/heads/{branch}"), args!["config", "--get-all", "remote.origin.fetch"]);
        self.run(&all).is_ok_and(|all| {
            let from = all.lines().filter_map(|l| l.trim_start_matches('+').split(':').next());
            from.into_iter().any(|from| match from.split_once('*') {
                Some((start, end)) => name.starts_with(start) && name.ends_with(end),
                None => name == from,
            })
        })
    }

    /// Where origin had `branch` when it was made here from that.
    fn made_from_origin(&self, branch: &str) -> Option<String> {
        let name = not_a_rev(format!("refs/heads/{branch}"));
        let out = self.run(&args!["reflog", "show", "--format=%H %gs", name, "--"]).ok()?;
        let (at, said) = out.lines().last()?.split_once(' ')?;
        let made = said.starts_with("clone: from ")
            || said.starts_with("branch: Created from ") && said.ends_with(&format!("origin/{branch}"));
        made.then(|| at.to_string())
    }

    pub fn checkout(&self, branch: &str) -> Result<()> {
        // git reads a word that starts with a dash as an option, wherever it stands.
        if branch.starts_with('-') {
            self.run(&args!["checkout", "--quiet", "--detach", self.rev(&format!("refs/heads/{branch}"))?])?;
            return self.point_head_at(branch);
        }
        self.run(&args!["checkout", "--quiet", not_a_rev(branch), "--"])?;
        Ok(())
    }

    pub fn point_head_at(&self, branch: &str) -> Result<()> {
        self.run(&args!["symbolic-ref", "HEAD", not_a_rev(format!("refs/heads/{branch}"))])?;
        Ok(())
    }

    /// To what was fetched last: it asks nobody.
    pub fn fast_forward(&self, remote: &str, branch: &str) -> Result<()> {
        self.run(&args![
            "merge",
            "--ff-only",
            "--quiet",
            self.rev(&format!("refs/remotes/{remote}/{branch}"))?
        ])?;
        Ok(())
    }

    /// Forced: a squash merge leaves no ancestry for `-d` to check, so the caller checks the content, at `tip`.
    /// Git holds the branch at that commit while it goes, which `branch -D` does not: one with a commit since is kept.
    pub fn delete_branch(&self, branch: &str, tip: &str) -> Result<()> {
        let (args, name) = (["update-ref", "--stdin"], format!("refs/heads/{branch}"));
        let script = format!("option no-deref\ndelete {name} {tip}\n");
        let goes = || {
            self.step(&["update-ref", "-d", &name, tip])?;
            let ready = match self.prepare_refs(&script) {
                Ok(ready) => ready,
                Err(_) if self.rev_parse(branch)? != tip => bail!("{branch} has a commit since. Try again"),
                Err(e) => {
                    let said = format!("{e:#}");
                    bail!("git update-ref failed: {}", said.split_once(": ").map_or(&*said, |(_, git)| git))
                }
            };
            if let Some(why) = self.has_it_out(branch)? {
                bail!("{branch} is {why}");
            }
            ready.commits()
        };
        self.watched(&args, Some(&script), goes, |()| true)?;
        // As `branch -D` does: a branch made later under the name follows nothing by itself.
        self.run(&args!["config", "--remove-section", not_a_rev(format!("branch.{branch}"))]).ok();
        Ok(())
    }

    /// Why git's own `branch -D` would not delete `branch`.
    fn has_it_out(&self, branch: &str) -> Result<Option<String>> {
        let out = self.worktrees()?.into_iter().find(|(_, b)| b.as_deref() == Some(branch));
        if let Some((path, _)) = out {
            return Ok(Some(format!("checked out at {}", path.display())));
        }
        let rebased = self.rebased_branches().iter().any(|b| b == branch).then_some("rebase");
        Ok(rebased.or_else(|| self.kept_for(branch)).map(|what| format!("needed by a {what} in progress")))
    }

    /// `git branch -m`: the ref, its reflog, its config section and every checkout's HEAD that
    /// names it move to `to`. Refused when `to` exists.
    pub fn rename_branch(&self, from: &str, to: &str) -> Result<()> {
        self.run(&args!["branch", "-m", "--", not_a_rev(from), not_a_rev(to)])?;
        Ok(())
    }

    /// Whether git takes `name` as a branch's name.
    pub fn is_branch_name(&self, name: &str) -> bool {
        !name.starts_with('-')
            && self.run(&args!["check-ref-format", "--branch", not_a_rev(name)]).is_ok_and(|out| out == name)
    }

    /// What became of `branch` where `delete_remote_branch` failed with `e`: the remote is asked again.
    pub fn became_of(&self, e: anyhow::Error, (remote, branch, at): (&str, &str, &str)) -> TakenOff {
        match self.remote_heads(remote, &[branch]).map(|mut there| there.remove(branch)) {
            // Only the answer was lost, or somebody else did it.
            Ok(None) => {
                self.forget_remote_branch(remote, branch);
                TakenOff::Gone
            }
            Ok(Some(now)) if now != at => TakenOff::Moved,
            Ok(Some(_)) => TakenOff::Refused(e),
            Err(_) => TakenOff::NotKnown(e),
        }
    }

    /// Delete `branch` on the remote, provided it is still at `at`, and forget its tracking ref.
    pub fn delete_remote_branch(&self, remote: &str, branch: &str, at: &str) -> Result<()> {
        // Undo pushes back what a push moved, and this moves the old name away.
        let told = |it: &str| journal::Told {
            what: format!("{it} deleted {branch} on {remote}"),
            by_hand: format!("`git push {remote} {at}:refs/heads/{branch}` puts it there again"),
        };
        journal::tells(&told("it may have"))?;
        let gone = self.run(&args![
            "push",
            "--quiet",
            not_a_rev(format!("--force-with-lease=refs/heads/{branch}:{at}")),
            not_a_rev(remote),
            not_a_rev(format!(":refs/heads/{branch}"))
        ]);
        // A lost answer is no refusal.
        if gone.is_ok() {
            journal::told(Some(&told("it")));
        }
        gone?;
        self.forget_remote_branch(remote, branch);
        Ok(())
    }

    pub fn worktree_of(&self, branch: &str) -> Result<Option<PathBuf>> {
        Ok(self.linked_worktrees()?.remove(branch))
    }

    pub fn linked_worktrees(&self) -> Result<HashMap<String, PathBuf>> {
        let mut held = HashMap::new();
        for (path, branch) in self.worktrees()?.into_iter().skip(1) {
            if let Some(branch) = branch {
                held.entry(branch).or_insert(path);
            }
        }
        Ok(held)
    }

    pub fn holder_of(&self, branch: &str) -> Result<Option<PathBuf>> {
        let here = self.root.canonicalize().unwrap_or_else(|_| self.root.clone());
        let held = self.worktrees()?.into_iter().filter(|(_, out)| out.as_deref() == Some(branch));
        Ok(held.map(|(path, _)| path).find(|p| p.canonicalize().unwrap_or_else(|_| p.clone()) != here))
    }

    pub fn uncommitted_in(path: &Path) -> Result<Option<String>> {
        let changed = Git::open(path)?.changed_paths()?;
        let Some(first) = changed.first() else { return Ok(None) };
        let more = match changed.len() {
            1 => String::new(),
            n => format!(" and {} more", n - 1),
        };
        Ok(Some(format!(
            "{} has changes nobody committed ({first}{more}); commit or discard them there first",
            path.display()
        )))
    }

    /// What git ignores there and no undo brings back once it is deleted, a whole folder by its own name.
    pub fn ignored_in(path: &Path) -> Result<Vec<String>> {
        let out = Git::open(path)?.run(&args![
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory"
        ])?;
        Ok(out.split('\0').filter(|f| !f.is_empty()).map(str::to_string).collect())
    }

    pub(crate) fn remove_worktree(&self, path: &Path) -> Result<()> {
        self.will_remove_worktree(path)?;
        self.take_worktree_away(path)
    }

    fn take_worktree_away(&self, path: &Path) -> Result<()> {
        if !path.exists() {
            // Deleted by hand: git still has its name, and the branch with it.
            return self.run(&args!["worktree", "remove", not_a_rev(path.to_string_lossy())]).map(drop);
        }
        if let Some(why) = Self::uncommitted_in(path)? {
            bail!(why);
        }
        let (common, at) = (self.git_common_dir(), Git::open(path)?);
        let admin = at.git_dir();
        let own_entry = admin.parent() == Some(common.join("worktrees").as_path());
        let plain = !admin.join("locked").exists() && !path.join(".gitmodules").exists();
        if own_entry && plain {
            let trash = common.join(crate::brand::ID).join("trash");
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default();
            let moved = trash.join(format!("{name}-{nanos}"));
            fault::step(|| "trash".into())?;
            if std::fs::create_dir_all(&trash).is_ok() && std::fs::rename(path, &moved).is_ok() {
                fault::step(|| "trash".into())?;
                if let Err(e) = std::fs::remove_dir_all(admin) {
                    let _ = std::fs::rename(&moved, path);
                    return Err(e).with_context(|| format!("dropping {}", admin.display()));
                }
                tracing::debug!(target: "murdock::git", "worktree {} moved to {}", path.display(), moved.display());
                crate::work::spawn("git", move || empty_trash(&trash));
                return Ok(());
            }
        }
        self.run(&args!["worktree", "remove", not_a_rev(path.to_string_lossy())])?;
        Ok(())
    }

    pub fn same_commits(&self, a: &str, b: &str) -> Result<bool> {
        let base = self.merge_base(a, b)?;
        let of = |tip| -> Result<Vec<String>> {
            let all = self.run(&args!["log", "--format=%T %an <%ae> %B%x00", self.range(&base, tip)?])?;
            // A message may end in a line break or not, by who wrote the commit.
            Ok(all.split('\0').map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect())
        };
        let ours = of(a)?;
        Ok(!ours.is_empty() && ours == of(b)?)
    }

    pub fn parents(&self, rev: &str) -> Result<Vec<String>> {
        let line = self.run(&args!["rev-list", "--parents", "-n", "1", self.rev(rev)?])?;
        Ok(line.split_whitespace().skip(1).map(str::to_string).collect())
    }

    pub fn message_of(&self, rev: &str) -> Result<String> {
        self.run(&args!["log", "-1", "--format=%B", self.rev(rev)?])
    }

    pub fn tree_of(&self, rev: &str) -> Result<String> {
        self.run(&args!["rev-parse", "--verify", self.rev(&format!("{rev}^{{tree}}"))?])
    }

    pub fn diff_commit(&self, sha: &str) -> Result<Diff> {
        let sha = self.rev_parse(sha)?;
        match self.parents(&sha)?.first() {
            Some(parent) => {
                self.diff_with(&args![self.rev(parent)?, self.rev(&sha)?], Scope::Commit(sha.clone()))
            }
            None => {
                let show = args!["show", "--format=", "--no-color", "--no-ext-diff", "--find-renames"];
                let text = self.exec_raw(&[&show[..], &args![self.rev(&sha)?]].concat(), &[], None)?;
                Ok(review::parse(&text, Scope::Commit(sha)))
            }
        }
    }

    /// The new name of each file that `to` has under another than `from`, by the old one.
    pub fn renames(&self, from: &str, to: &str) -> Result<HashMap<String, String>> {
        let how = args!["diff", "--no-ext-diff", "--find-renames", "--diff-filter=R", "--name-status", "-z"];
        let said = self.exec_raw(&[&how[..], &args![self.rev(from)?, self.rev(to)?]].concat(), &[], None)?;
        let said: Vec<&str> = said.split_terminator('\0').collect();
        Ok(said.as_chunks::<3>().0.iter().map(|[_, from, to]| (from.to_string(), to.to_string())).collect())
    }

    pub fn rev_parse(&self, rev: &str) -> Result<String> {
        let at = self.rev(rev).with_context(|| format!("resolving {rev}"))?;
        if let Some(Some(sha)) = self.snapshot_ref(&at.to_string()) {
            return Ok(sha);
        }
        self.run(&args!["rev-parse", "--verify", not_a_rev(format!("{at}^{{commit}}"))])
            .with_context(|| format!("resolving {rev}"))
    }

    pub fn merge_base(&self, a: &str, b: &str) -> Result<String> {
        self.shared_commit(a, b)?.with_context(|| format!("{a} and {b} have no commit in common"))
    }

    /// None where the two begin at different first commits, or a shallow clone ends before the one they share.
    pub fn shared_commit(&self, a: &str, b: &str) -> Result<Option<String>> {
        let out = self.output(&args!["merge-base", self.rev(a)?, self.rev(b)?])?;
        match out.status.code() {
            Some(0) => Ok(Some(String::from_utf8_lossy(&out.stdout).trim_end().to_string())),
            Some(1) => Ok(None),
            _ => bail!("git merge-base {a} {b} failed: {}", String::from_utf8_lossy(&out.stderr).trim()),
        }
    }

    const DIFF_ARGS: &[&'static str] = &[
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--find-renames",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        // `review::CONTEXT`, whatever a person's own git is set to.
        "--unified=3",
    ];

    fn diff_with(&self, extra: &[Arg], scope: Scope) -> Result<Diff> {
        let mut args: Vec<Arg> = Self::DIFF_ARGS.iter().map(|a| Arg::from(*a)).collect();
        args.extend_from_slice(extra);
        Ok(review::parse(&self.exec_raw(&args, &[], None)?, scope))
    }

    pub fn diff_target(&self, target: &str) -> Result<Diff> {
        match target.trim() {
            "staged" => self.diff_staged(),
            "unstaged" => self.diff_unstaged(),
            "uncommitted" => self.diff_uncommitted(),
            target => {
                if let Some((base, head)) = target.split_once("...") {
                    let base = self.merge_base(base, head)?;
                    self.diff_range(&base, head)
                } else if let Some((base, head)) = target.split_once("..") {
                    self.diff_range(base, head)
                } else {
                    self.diff_commit(target)
                }
            }
        }
    }

    pub fn diff_staged(&self) -> Result<Diff> {
        self.diff_with(&args!["--staged"], Scope::Staged)
    }

    pub fn diff_unstaged(&self) -> Result<Diff> {
        self.diff_with(&[], Scope::Unstaged)
    }

    pub fn diff_uncommitted(&self) -> Result<Diff> {
        self.diff_with(&args![self.rev("HEAD")?], Scope::Uncommitted)
    }

    pub fn diff_since(&self, rev: &str) -> Result<Diff> {
        self.diff_with(&args![self.rev(rev)?], Scope::Uncommitted)
    }

    pub fn diff_range(&self, base: &str, head: &str) -> Result<Diff> {
        let head_sha = self.rev_parse(head)?;
        self.diff_with(&args![self.rev(base)?, self.rev(&head_sha)?], Scope::Commit(head_sha.clone()))
    }

    pub fn diff_pull_request(
        &self,
        remote: &str,
        number: u64,
        source: &str,
        destination: &str,
        source_commit: Option<&str>,
        source_url: Option<&str>,
    ) -> Result<Compared> {
        let dst = format!("refs/remotes/{remote}/{destination}");
        let here = source_commit.and_then(|sha| self.commit_id(sha).ok());
        let src = match here {
            Some(sha) if self.remote_tip(remote, destination).is_some() => sha,
            _ => {
                let fetched = if let Some(url) = source_url.filter(|u| {
                    self.run(&args!["remote", "get-url", not_a_rev(remote)]).ok().as_deref() != Some(*u)
                }) {
                    self.fetch_branch(remote, destination)
                        .or_else(|e| self.gone_but_known(remote, destination, e))?;
                    let to = format!("refs/remotes/pr/{number}");
                    let refspec = format!("+refs/heads/{source}:{to}");
                    self.fetch(url, vec![refspec])?;
                    to
                } else {
                    self.fetch_branches(remote, &[source, destination]).or_else(|e| {
                        self.gone_but_known(remote, destination, e)?;
                        self.fetch_branch(remote, source)
                    })?;
                    format!("refs/remotes/{remote}/{source}")
                };
                source_commit.and_then(|sha| self.commit_id(sha).ok()).unwrap_or(fetched)
            }
        };
        self.compare(Scope::PullRequest(number), self.merge_base(&dst, &src)?, src)
    }

    /// What was last heard of a branch that is gone on `remote` is still what a pull request goes to.
    fn gone_but_known(&self, remote: &str, branch: &str, e: anyhow::Error) -> Result<()> {
        let known = self.remote_tip(remote, branch).is_some();
        let gone = known && self.remote_heads(remote, &[branch]).is_ok_and(|there| there.is_empty());
        if gone { Ok(()) } else { Err(e) }
    }

    pub fn diff_pull_request_at(&self, number: u64, destination: &str, head: &str) -> Result<Compared> {
        self.compare(Scope::PullRequest(number), self.merge_base(destination, head)?, head.to_string())
    }

    fn compare(&self, scope: Scope, base: String, head: String) -> Result<Compared> {
        let head = self.rev_parse(&head)?;
        let diff = self.diff_with(&args![self.rev(&base)?, self.rev(&head)?], scope)?;
        Ok(Compared { diff, base, head })
    }

    pub fn line_map(&self, from: &str, to: &str) -> Result<review::ahead::LineMap> {
        let diff =
            self.diff_with(&args!["-U0", self.rev(from)?, self.rev(to)?], Scope::Commit(to.to_string()))?;
        Ok(review::ahead::LineMap::from_diff(&diff))
    }

    pub fn diff_landed(
        &self,
        remote: &str,
        number: u64,
        destination: &str,
        merge_commit: &str,
    ) -> Result<Compared> {
        if !self.has_commit(merge_commit) {
            self.fetch_branch(remote, destination)?;
        }
        let merge = self.commit_id(merge_commit)?;
        self.compare(Scope::PullRequest(number), self.rev_parse(&format!("{merge}^1"))?, merge)
    }

    pub fn reads_landed(
        &self,
        remote: &str,
        destination: &str,
        source: Option<&str>,
        merge_commit: &str,
    ) -> bool {
        match source {
            Some(src) if merge_commit.len() >= 7 && src.starts_with(merge_commit) => false,
            Some(src) => self
                .commit_id(src)
                .map_or(true, |src| self.is_ancestor(&src, &format!("refs/remotes/{remote}/{destination}"))),
            None => true,
        }
    }

    pub fn has_commit(&self, sha: &str) -> bool {
        self.commit_id(sha).is_ok()
    }
}

#[derive(Debug, Clone)]
pub struct Compared {
    pub diff: Diff,
    pub base: String,
    pub head: String,
}

/// What `git log` said in `LOG_FORMAT`.
fn commits_in(out: &str) -> Vec<Commit> {
    let fields: Vec<&str> = out.split('\0').collect();
    let commits = fields.as_chunks::<5>().0.iter().map(|field| Commit {
        // The newline git ends the record before with.
        sha: field[0].trim_start().to_string(),
        author: field[1].to_string(),
        date: field[2].to_string(),
        message: CommitMessage { subject: field[3].to_string(), body: field[4].trim().to_string() },
    });
    commits.collect()
}

fn callers() -> Option<String> {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var_os("MURDOCK_GIT_WHO").is_some()) {
        return None;
    }
    let trace = std::backtrace::Backtrace::force_capture().to_string();
    let frames: Vec<&str> = trace
        .lines()
        .filter_map(|l| l.trim().strip_prefix("at "))
        .filter_map(|l| l.split_once("crates/").map(|(_, rest)| rest))
        .filter(|l| !l.starts_with("core/src/git/mod.rs") && !l.starts_with("core/src/trace.rs"))
        .map(|l| l.rsplit_once(':').map_or(l, |(at, _column)| at))
        .take(4)
        .collect();
    Some(frames.join("<"))
}

/// git where there is only an admin folder, such as a worktree's.
fn output_at(git_dir: &Path, args: &[Arg]) -> Result<std::process::Output> {
    let args = rev::line(args);
    let start = std::time::Instant::now();
    let out = start::git(At::GitDir(git_dir), &args).output().context("running git")?;
    log_command(start, &args, out.status.success());
    Ok(out)
}

/// What git was asked as it may be shown: an address without the login in it, which may be a token.
fn said<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let said = |arg: &&'a str| match arg.split_once("://").and_then(|(_, at)| at.split_once('@')) {
        Some((login, at)) if !login.contains('/') => at,
        _ => *arg,
    };
    args.iter().map(said).collect()
}

fn log_command(start: std::time::Instant, args: &[&str], ok: bool) {
    let args = &said(args)[..];
    crate::trace::count_git();
    crate::trace::note_command(args);
    crate::progress::command(args, ok);
    let ms = start.elapsed().as_millis();
    crate::trace::git_took(ms);
    let cmd = args.iter().take(3).copied().collect::<Vec<_>>().join(" ");
    if let Some(who) = callers() {
        tracing::debug!(target: "murdock::git", ms, ok, who, "git {cmd}");
    } else if ms >= crate::trace::SLOW_MS {
        tracing::warn!(target: "murdock::git", ms, ok, "git {cmd} (slow)");
    } else {
        tracing::debug!(target: "murdock::git", ms, ok, "git {cmd}");
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub branch: String,
    pub reason: String,
    /// It is this git that did not send it: origin was elsewhere, or another branch of the push was refused.
    pub ours: bool,
    /// Somebody said so, be it this git or the remote.
    pub said: bool,
}

/// A commit a push sends to a branch, over the one the remote has there (`None`: it has no such branch).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Send<'a> {
    pub branch: &'a str,
    pub commit: String,
    pub over: Option<String>,
}

/// Bitbucket names a commit by its first 12 hex digits.
pub fn same_commit(a: &str, b: &str) -> bool {
    a.len().min(b.len()) >= 12 && (a.starts_with(b) || b.starts_with(a))
}

/// A remote's host, with who asks and a port still on it, and its path. `None` for a `file://` url.
fn split_remote(url: &str) -> Option<(&str, &str)> {
    let url = url.trim().trim_end_matches('/');
    match url.split_once("://") {
        Some((scheme, _)) if scheme.eq_ignore_ascii_case("file") => None,
        Some((_, rest)) => rest.split_once('/'),
        None => url.rsplit_once(':'),
    }
}

pub fn parse_remote(url: &str) -> Option<RepoRef> {
    let (host, path) = split_remote(url)?;
    let host = host.rsplit('@').next().unwrap_or(host);
    if host.is_empty() || host.contains('/') {
        return None;
    }
    let path = path.trim_start_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let segs: Vec<&str> = path.split('/').collect();
    let (repo, owner) = segs.split_last()?;
    let provider = ProviderKind::from_host(host);
    let nests = provider == Some(ProviderKind::GitLab);
    if owner.is_empty() || (owner.len() > 1 && !nests) || segs.iter().any(|s| s.is_empty()) {
        return None;
    }
    Some(RepoRef { provider, workspace: owner.join("/"), repo: repo.to_string() })
}

/// Where a remote is, as `host/path`: without who asks, a password, a port, a query or how it is
/// reached. `None` for a folder on this disk, and where a password could be taken for a part of it.
pub fn remote_address(url: &str) -> Option<String> {
    let (host, path) = split_remote(url)?;
    if path.contains('@') || host.contains(['/', '?', '#']) {
        return None;
    }
    let host = host.rsplit('@').next().unwrap_or(host);
    let (host, port) = host.split_once(':').unwrap_or((host, ""));
    let path = path.split(['?', '#']).next()?.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let is_drive = host.len() == 1 && !url.contains("://");
    let is_port = port.bytes().all(|b| b.is_ascii_digit());
    (!host.is_empty() && !path.is_empty() && is_port && !is_drive).then(|| format!("{host}/{path}"))
}

/// The host a remote names, in small letters. `None` for a folder on this disk.
pub fn remote_host(url: &str) -> Option<String> {
    remote_address(url)?.split('/').next().map(str::to_ascii_lowercase)
}

pub use layout::{look_at_work, worked_at};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoStamp {
    local: Vec<Option<std::time::SystemTime>>,
    remote: Option<std::time::SystemTime>,
    /// When a text that waits for a push was last written (`words::moved`).
    pub words: Option<std::time::SystemTime>,
}

impl RepoStamp {
    pub fn remote_moved(&self, other: &RepoStamp) -> bool {
        self.remote != other.remote
    }
}

/// Starts no git, so a window can ask again and again.
pub fn repo_stamp(git_dir: &Path, common_dir: &Path) -> RepoStamp {
    let modified = |p: PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let mut local = layout::local_moved(git_dir, common_dir);
    local.extend([modified(git_dir.join("index")), modified(common_dir.join("config"))]);
    RepoStamp {
        remote: layout::remotes_moved(common_dir).max(modified(common_dir.join("FETCH_HEAD"))),
        local,
        words: crate::review::words::moved(common_dir),
    }
}

fn empty_trash(trash: &Path) {
    let started = std::time::Instant::now();
    let Ok(entries) = std::fs::read_dir(trash) else { return };
    for entry in entries.flatten() {
        if let Err(e) = std::fs::remove_dir_all(entry.path()) {
            tracing::warn!(target: "murdock::git", "could not empty {} from the trash: {e}", entry.path().display());
        }
    }
    tracing::debug!(target: "murdock::git", "emptied {} ms={}", trash.display(), started.elapsed().as_millis());
}

/// Moves of refs that git has locked and checked.
struct Prepared {
    child: std::process::Child,
    to: Option<std::process::ChildStdin>,
    from: std::io::BufReader<std::process::ChildStdout>,
}

impl Prepared {
    fn hears(&mut self, answer: &str) -> Result<()> {
        use std::io::{BufRead, Read};
        let mut line = String::new();
        while self.from.read_line(&mut line)? > 0 {
            if line.trim_end() == answer {
                return Ok(());
            }
            line.clear();
        }
        let mut said = String::new();
        if let Some(mut err) = self.child.stderr.take() {
            err.read_to_string(&mut said)?;
        }
        bail!("git would not move the branches: {}", said.trim())
    }

    fn commit(self) -> Result<()> {
        fault::step(|| "git update-ref commit".into())?;
        self.commits()
    }

    /// The same where the step was asked about before git held anything.
    fn commits(mut self) -> Result<()> {
        use std::io::Write;
        if let Some(mut to) = self.to.take() {
            let _ = to.write_all(b"commit\n");
        }
        self.hears("commit: ok")
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        drop(self.to.take());
        let _ = self.child.wait();
    }
}

pub struct Detached {
    git: Git,
    pub dir: PathBuf,
}

impl Git {
    pub fn detached(&self, rev: &str, name: &str, purpose: &str) -> Result<Detached> {
        let dir = std::env::temp_dir().join(crate::brand::temp_name(name));
        let path = dir.to_string_lossy();
        if let Err(e) = self
            .rev(rev)
            .and_then(|at| self.run(&args!["worktree", "add", "-q", "--detach", not_a_rev(path), at]))
        {
            anyhow::bail!("checking out {rev} {purpose}: {e:#}");
        }
        Ok(Detached { git: self.clone(), dir })
    }
}

impl Drop for Detached {
    fn drop(&mut self) {
        let _ = self.git.run(&args!["worktree", "remove", "--force", not_a_rev(self.dir.to_string_lossy())]);
        if self.dir.exists() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rr(provider: Option<ProviderKind>, ws: &str, repo: &str) -> Option<RepoRef> {
        Some(RepoRef { provider, workspace: ws.into(), repo: repo.into() })
    }

    #[test]
    fn a_write_waits_out_a_held_index_lock() {
        let (dir, g) = temp_repo();
        g.run(&args!["branch", "other"]).unwrap();
        let lock = dir.path().join(".git/index.lock");
        std::fs::write(&lock, "").unwrap();
        let held = lock.clone();
        let release = crate::work::spawn("git", move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            std::fs::remove_file(held).unwrap();
        });
        g.checkout("other").unwrap();
        release.join().unwrap();
        assert_eq!(g.current_branch().unwrap(), "other");
        std::fs::write(&lock, "").unwrap();
        let err = g.checkout("main").unwrap_err().to_string();
        assert!(index_locked(&err), "{err}");
    }

    #[test]
    fn strips_the_trailer_block() {
        let body = "Explain the change.\n\n- one\n- two\n\nCo-Authored-By: Claude <noreply@anthropic.com>\nSigned-off-by: A <a@b.c>";
        assert_eq!(strip_trailers(body), "Explain the change.\n\n- one\n- two");
        assert_eq!(strip_trailers("Co-Authored-By: X <x@y.z>"), "");
        assert_eq!(strip_trailers(""), "");
    }

    #[test]
    fn parses_remote_url_shapes() {
        let bb = Some(ProviderKind::Bitbucket);
        assert_eq!(parse_remote("git@bitbucket-murdock:acme/murdock.git"), rr(bb, "acme", "murdock"));
        assert_eq!(parse_remote("https://github.com/"), None);
    }

    #[test]
    fn an_origin_on_this_disk_opens_as_local() {
        let (dir, g) = temp_repo();
        sh(dir.path(), &["config", "remote.origin.url", "/srv/clones/acme/widgets.git"]);
        assert_eq!(g.repository().unwrap(), RepoRef::local(g.git_common_dir()));
    }

    #[test]
    fn lists_every_file_at_a_revision_and_in_the_worktree() {
        let (dir, g) = temp_repo();
        let git = |args: &[&str]| sh(dir.path(), args);
        std::fs::create_dir_all(dir.path().join("src/deep")).unwrap();
        std::fs::write(dir.path().join("src/deep/a b.rs"), "x\n").unwrap();
        std::fs::write(dir.path().join("README"), "r\n").unwrap();
        std::fs::write(dir.path().join(".gitignore"), "target\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "files"]);
        std::fs::write(dir.path().join("new.txt"), "n\n").unwrap();
        std::fs::create_dir_all(dir.path().join("target")).unwrap();
        std::fs::write(dir.path().join("target/out"), "o\n").unwrap();
        let at_head = g.list_files(Some("HEAD")).unwrap();
        assert!(at_head.contains(&"src/deep/a b.rs".to_string()), "{at_head:?}");
        assert!(at_head.contains(&"README".to_string()));
        assert!(!at_head.contains(&"new.txt".to_string()), "not committed: {at_head:?}");
        let worktree = g.list_files(None).unwrap();
        assert!(worktree.contains(&"new.txt".to_string()), "{worktree:?}");
        assert!(!worktree.iter().any(|f| f.starts_with("target/")), "ignored: {worktree:?}");
    }

    #[test]
    fn blame_names_the_commit_that_wrote_the_line() {
        let (dir, g) = temp_repo();
        let git = |args: &[&str]| sh(dir.path(), args);
        std::fs::write(dir.path().join("f"), "one\ntwo\n").unwrap();
        git(&["add", "f"]);
        git(&["commit", "-qm", "wrote both"]);
        std::fs::write(dir.path().join("f"), "one\nTWO\n").unwrap();
        git(&["commit", "-qam", "changed the second"]);
        assert_eq!(g.blame_line("HEAD", "f", 1).unwrap().message.subject, "wrote both");
        assert_eq!(g.blame_line("HEAD", "f", 2).unwrap().message.subject, "changed the second");
        assert_eq!(g.blame_line("HEAD^", "f", 2).unwrap().message.subject, "wrote both");
    }

    /// Plain git in `at`, by a made-up person.
    pub(crate) fn sh(at: &Path, args: &[&str]) {
        let me = ["-c", "user.email=t@example.com", "-c", "user.name=t"];
        let out = Command::new("git").arg("-C").arg(at).args(me).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    pub(super) fn temp_repo() -> (tempfile::TempDir, Git) {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| sh(dir.path(), args);
        git(&["init", "-q", "-b", "main"]);
        git(&[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "first: subject line",
            "-m",
            "Body paragraph.\n\nSecond paragraph.",
        ]);
        git(&["remote", "add", "origin", "git@bitbucket.org:acme/widgets.git"]);
        let g = Git::open(dir.path()).unwrap();
        (dir, g)
    }

    #[test]
    fn a_shallow_clone_that_is_deepened_is_asked_again_what_landed() {
        let (dir, _) = temp_repo();
        let run = |args: &[&str]| sh(dir.path(), args);
        let commit = |m: &str| {
            std::fs::write(dir.path().join(m), m).unwrap();
            run(&["add", "-A"]);
            run(&["commit", "-q", "-m", m]);
        };
        run(&["checkout", "-q", "-b", "feat"]);
        commit("feat");
        run(&["checkout", "-q", "main"]);
        commit("more");
        run(&["cherry-pick", "feat"]);
        (0..3).for_each(|n| commit(&format!("later-{n}")));
        let at = tempfile::tempdir().unwrap();
        let from = format!("file://{}", dir.path().display());
        sh(at.path(), &["clone", "-q", "--no-single-branch", "--depth=2", &from, "."]);
        let git = Git::open(at.path()).unwrap();
        let [feat, main, base] =
            ["origin/feat", "origin/main", "origin/feat~1"].map(|r| git.rev_parse(r).unwrap());
        assert!(
            !git.range_landed(&feat, &main, &base).unwrap(),
            "the copy is further back than what is here"
        );
        assert!(!git.is_ancestor("origin/feat~1", "origin/main") && !git.is_ancestor(&base, "origin/main"));
        sh(at.path(), &["fetch", "-q", "--unshallow"]);
        assert!(git.range_landed(&feat, &main, &base).unwrap());
        assert!(git.is_ancestor(&base, "origin/main"), "nor is that kept of who is under whom");
    }

    #[test]
    fn the_history_read_once_answers_as_git_does_pair_by_pair() {
        let (dir, git) = temp_repo();
        let run = |args: &[&str]| sh(dir.path(), args);
        let commit = |m: &str| run(&["commit", "-q", "--allow-empty", "-m", m]);
        commit("second");
        run(&["checkout", "-q", "-b", "old"]);
        commit("old 1");
        commit("old 2");
        run(&["checkout", "-q", "main"]);
        commit("third");
        run(&["checkout", "-q", "-b", "new"]);
        commit("new 1");
        run(&["checkout", "-q", "-b", "stacked"]);
        commit("stacked 1");
        run(&["checkout", "-q", "main"]);
        run(&["merge", "-q", "--no-ff", "-m", "merge new", "new"]);
        commit("fourth");
        let id = |rev: &str| git.rev_parse(rev).unwrap();
        let root = id("main~3");
        let tips = [id("main"), id("old"), id("new"), id("stacked"), id("main~1"), id("old~1"), root.clone()];
        let refs: Vec<&str> = tips.iter().map(String::as_str).collect();
        let history = git.history(&refs).expect("a history between seven tips");
        for a in &tips {
            for b in &tips {
                let said = git.run(&args!["merge-base", "--is-ancestor", not_a_rev(a), not_a_rev(b)]).is_ok();
                if let Some(read) = history.is_ancestor(a, b) {
                    assert_eq!(read, said, "{a} in {b}");
                }
                let counted: usize = git
                    .run(&args!["rev-list", "--count", not_a_rev(format!("{a}..{b}"))])
                    .unwrap()
                    .parse()
                    .unwrap();
                if let Some(read) = history.count(a, b) {
                    assert_eq!(read, counted, "{a}..{b}");
                }
            }
        }
        assert_eq!(history.is_ancestor(&id("main"), &id("old")), Some(false));
        assert_eq!(history.is_ancestor(&root, &id("stacked")), Some(true));
        assert_eq!(history.count(&id("main"), &id("stacked")), Some(1));
        assert_eq!(history.count(&id("main"), &id("old")), Some(2));
        assert_eq!(history.is_ancestor(&id("old~1"), "0000000000000000000000000000000000000000"), None);
    }

    #[test]
    fn what_was_just_read_is_not_let_go_of_by_one_more() {
        let (mut all, key) = (Texts::default(), |n: usize| (n.to_string(), String::new()));
        for n in 0..DATA_MEMO_CAP * 3 {
            all.put(key(n), n.to_string());
            assert!(all.get(&key(n)).is_some() && all.get(&key(0)).is_some(), "{n}");
            assert!(all.new.len() + all.old.len() <= DATA_MEMO_CAP, "{n}");
        }
        assert!(all.get(&key(1)).is_none());
    }

    #[test]
    fn a_commit_that_was_not_here_yet_is_asked_about_again() {
        let (from, there) = temp_repo();
        let old = there.rev_parse("main").unwrap();
        let tree = there.tree_of("main").unwrap();
        let commit = args!["commit-tree", not_a_rev(tree), "-p", not_a_rev(old.clone()), "-m", "next"];
        let (name, mail) = (("GIT_AUTHOR_NAME", "t"), ("GIT_AUTHOR_EMAIL", "t@example.com"));
        let by = [name, mail, ("GIT_COMMITTER_NAME", "t"), ("GIT_COMMITTER_EMAIL", "t@example.com")];
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().join("here");
        let path = |at: &Path| not_a_rev(at.display().to_string());
        there.run(&args!["clone", "-q", path(from.path()), path(&here)]).unwrap();
        let next = there.exec(&commit, &by, None).unwrap();
        there.run(&args!["update-ref", "refs/heads/next", not_a_rev(next.clone())]).unwrap();
        let here = Git::open(&here).unwrap();
        assert!(!here.is_ancestor(&old, &next), "it is not here yet");
        here.run(&args!["fetch", "-q", "origin"]).unwrap();
        assert!(here.is_ancestor(&old, &next));
        assert!(!here.is_ancestor(&next, &old));
    }

    #[test]
    fn a_root_opens_as_git_would_open_it() {
        let (dir, git) = temp_repo();
        let wt = tempfile::tempdir().unwrap();
        let there = wt.path().join("side");
        sh(dir.path(), &["worktree", "add", "-q", "-b", "side", &there.to_string_lossy()]);
        for root in [dir.path(), there.as_path()] {
            let read = Git::at_root(root).expect("a root is read from its files");
            let said = |args: &[&str]| {
                let out = Command::new("git").arg("-C").arg(root).args(args).output().unwrap();
                PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
            };
            assert_eq!(read.root, said(&["rev-parse", "--show-toplevel"]));
            assert_eq!(read.git_dir, said(&["rev-parse", "--absolute-git-dir"]));
            assert_eq!(read.common_dir, said(&["rev-parse", "--path-format=absolute", "--git-common-dir"]));
        }
        assert_eq!(Git::open(&there).unwrap().current_branch().unwrap(), "side");
        let inner = dir.path().join("src");
        std::fs::create_dir_all(&inner).unwrap();
        assert!(Git::at_root(&inner).is_none());
        assert_eq!(Git::open(&inner).unwrap().root(), git.root());
    }

    #[test]
    fn a_detached_head_is_on_no_branch_and_has_nothing_staged() {
        let (dir, git) = temp_repo();
        assert!(git.has_origin().unwrap());
        assert!(!git.rebase_in_progress());
        let head = git.rev_parse("HEAD").unwrap();
        sh(dir.path(), &["checkout", "-q", "--detach", &head]);
        assert!(git.current_branch().is_err());
        assert_eq!((git.dirty_files().unwrap(), git.staged_files().unwrap()), (0, 0));
    }

    #[test]
    fn trunk_out_in_the_clone_is_moved_there_from_a_worktree() {
        let (dir, clone) = temp_repo();
        let tmp = tempfile::tempdir().unwrap();
        let run = |at: &Path, args: &[&str]| sh(at, args);
        let (origin, other, wt) =
            (tmp.path().join("origin.git"), tmp.path().join("other"), tmp.path().join("wt"));
        run(tmp.path(), &["clone", "-q", "--bare", &dir.path().to_string_lossy(), &origin.to_string_lossy()]);
        run(dir.path(), &["remote", "set-url", "origin", &origin.to_string_lossy()]);
        run(tmp.path(), &["clone", "-q", &origin.to_string_lossy(), &other.to_string_lossy()]);
        let land = |msg: &str| {
            run(&other, &["commit", "-q", "--allow-empty", "-m", msg]);
            run(&other, &["push", "-q", "origin", "main"]);
        };
        run(dir.path(), &["worktree", "add", "-q", "-b", "feat", &wt.to_string_lossy()]);
        let here = Git::open(&wt).unwrap();

        let holder = here.holder_of("main").unwrap().unwrap();
        assert_eq!(holder.canonicalize().unwrap(), dir.path().canonicalize().unwrap());
        assert_eq!(here.holder_of("feat").unwrap(), None, "the worktree's own branch is not held elsewhere");

        land("merged upstream");
        here.fast_forward_branch("origin", "main").unwrap();
        assert_eq!(clone.rev_parse("main").unwrap(), clone.rev_parse("origin/main").unwrap());

        std::fs::write(dir.path().join("wip"), "x").unwrap();
        run(dir.path(), &["add", "wip"]);
        land("and again");
        here.fast_forward_branch("origin", "main").unwrap();
        assert_eq!(clone.rev_parse("main").unwrap(), clone.rev_parse("origin/main").unwrap());
        assert_eq!(std::fs::read_to_string(dir.path().join("wip")).unwrap(), "x");
        assert_eq!(
            (clone.dirty_files().unwrap(), clone.staged_files().unwrap()),
            (1, 1),
            "still staged, and nothing else changed"
        );

        std::fs::write(other.join("wip"), "theirs").unwrap();
        run(&other, &["add", "wip"]);
        land("theirs too");
        let before = clone.rev_parse("main").unwrap();
        let err = format!("{:#}", here.fast_forward_branch("origin", "main").unwrap_err());
        assert!(err.contains("main was not updated: you have uncommitted changes in wip"), "{err}");
        assert_eq!(clone.rev_parse("main").unwrap(), before);
        assert_eq!(std::fs::read_to_string(dir.path().join("wip")).unwrap(), "x");
    }

    #[test]
    fn adding_origin_neither_pushes_nor_replaces_an_existing_remote() {
        let (_dir, git) = temp_repo();
        let original = git.origin_url().unwrap().unwrap();
        assert!(git.add_origin("git@example.invalid:other/repo.git").is_err());
        assert_eq!(git.origin_url().unwrap().unwrap(), original);
        git.run(&args!["remote", "remove", "origin"]).unwrap();
        assert!(git.repository().unwrap().is_local());
        assert!(git.add_origin("").is_err());
        assert!(git.add_origin("--upload-pack=bad").is_err());
        assert!(git.add_origin("one\ntwo").is_err());
        git.add_origin("git@example.invalid:other/repo.git").unwrap();
        assert_eq!(git.origin_url().unwrap().as_deref(), Some("git@example.invalid:other/repo.git"));
        assert!(git.remote_tip("origin", "main").is_none());
        assert_eq!(
            git.run(&args!["config", "--get", "remote.origin.fetch"]).unwrap(),
            "+refs/heads/*:refs/remotes/origin/*"
        );
    }

    #[test]
    fn pr_object_store_reads_a_diff_without_a_checkout() {
        let (_source, git) = temp_repo();
        git.run(&args!["checkout", "-q", "-b", "feature"]).unwrap();
        std::fs::write(git.root().join("sample.txt"), "a new line\n").unwrap();
        git.run(&args!["add", "sample.txt"]).unwrap();
        sh(git.root(), &["commit", "-qm", "feature"]);
        let cache_dir = tempfile::tempdir().unwrap();
        let cache = Git::object_store(cache_dir.path(), git.root().to_str().unwrap()).unwrap();
        let diff = cache.diff_pull_request("origin", 17, "feature", "main", None, None).unwrap().diff;
        assert_eq!(diff.files.len(), 1);
        assert_eq!(diff.files[0].path, "sample.txt");
        assert!(!diff.files[0].hunks.is_empty());
        assert!(!cache.root().join("sample.txt").exists());
    }

    /// `origin` with a branch `feature` that adds `sample.txt`, its commits named in `format`.
    fn origin_in(format: &str, at: &Path) {
        sh(at, &["init", "-q", "-b", "main", &format!("--object-format={format}")]);
        sh(at, &["commit", "-q", "--allow-empty", "-m", "first"]);
        sh(at, &["checkout", "-q", "-b", "feature"]);
        std::fs::write(at.join("sample.txt"), "a new line\n").unwrap();
        sh(at, &["add", "sample.txt"]);
        sh(at, &["commit", "-qm", "feature"]);
    }

    #[test]
    fn a_store_without_a_checkout_takes_the_object_format_of_its_origin() {
        let (cache_dir, source) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        // The last one stands for a repository made anew under the same address.
        for (nth, format) in ["sha256", "sha1", "sha256"].into_iter().enumerate() {
            let origin = source.path().join("origin");
            let _ = std::fs::remove_dir_all(&origin);
            std::fs::create_dir(&origin).unwrap();
            origin_in(format, &origin);
            let cache = Git::object_store(cache_dir.path(), origin.to_str().unwrap()).unwrap();
            let read = || cache.diff_pull_request("origin", 17, "feature", "main", None, None).unwrap().diff;
            let both = std::thread::scope(|s| {
                [0, 1].map(|_| crate::work::spawn_scoped(s, "git", read)).map(|one| one.join().unwrap())
            });
            for diff in both {
                let paths: Vec<_> = diff.files.iter().map(|f| f.path.as_str()).collect();
                assert_eq!(paths, ["sample.txt"], "{nth}: {format}");
            }
            let left: Vec<_> =
                std::fs::read_dir(cache_dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
            assert_eq!(left, [".git"]);
        }
    }

    #[test]
    fn a_clone_whose_origin_was_made_anew_in_another_format_is_left_alone_and_says_so() {
        let (work, git) = temp_repo();
        let origin = tempfile::tempdir().unwrap();
        origin_in(if git.object_format().unwrap() == "sha1" { "sha256" } else { "sha1" }, origin.path());
        let says = match git.object_format().unwrap().as_str() {
            "sha1" => "SHA-256 and this clone with SHA-1",
            _ => "SHA-1 and this clone with SHA-256",
        };
        sh(work.path(), &["remote", "set-url", "origin", origin.path().to_str().unwrap()]);
        let was = git.rev_parse("main").unwrap();
        let copied = git.copy(&["main", "feature"]).map(drop);
        for tried in [git.fetch_branch("origin", "main"), git.fetch_commits("origin", &["feature"]), copied] {
            let why = tried.unwrap_err().to_string();
            assert!(why.contains(says) && why.contains("Clone it again"), "{why}");
        }
        let words = git.asks(&["fetch"]);
        assert!(
            words.get_envs().any(|e| e == ("LANGUAGE".as_ref(), Some("en".as_ref()))),
            "what git says is read"
        );
        assert_eq!(git.rev_parse("main").unwrap(), was);

        // As a git before 2.41 clones an empty one.
        let empty = tempfile::tempdir().unwrap();
        let other = if git.object_format().unwrap() == "sha1" { "sha256" } else { "sha1" };
        sh(empty.path(), &["init", "-q", "--bare", &format!("--object-format={other}")]);
        sh(work.path(), &["remote", "set-url", "origin", empty.path().to_str().unwrap()]);
        let refused = git.upload("origin", &[Send { branch: "main", commit: was, over: None }]).unwrap();
        assert!(refused[0].reason.contains("Clone it again") && refused[0].ours, "{refused:?}");
    }

    #[test]
    fn a_merged_pull_request_reads_as_what_it_landed_as() {
        let (_source, git) = temp_repo();
        let commit = |msg: &str| sh(git.root(), &["commit", "-qm", msg]);
        git.run(&args!["checkout", "-q", "-b", "feature"]).unwrap();
        std::fs::write(git.root().join("landed.txt"), "landed\n").unwrap();
        git.run(&args!["add", "landed.txt"]).unwrap();
        commit("feature");
        let src = git.rev_parse("feature").unwrap();
        git.run(&args!["checkout", "-q", "main"]).unwrap();
        sh(git.root(), &["merge", "-q", "--no-ff", "-m", "merge", "feature"]);
        git.run(&args!["update-ref", "refs/remotes/origin/main", "main"]).unwrap();
        let merge = git.rev_parse("main").unwrap();
        assert!(git.reads_landed("origin", "main", Some(&src), &merge), "the branch is in trunk now");
        assert!(git.reads_landed("origin", "main", None, &merge), "no source commit to read from");
        assert!(
            !git.reads_landed("origin", "main", Some(&src), &src[..12]),
            "a fast-forward lands the source itself"
        );
        let diff = git.diff_landed("origin", 9, "main", &merge).unwrap().diff;
        assert_eq!(diff.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["landed.txt"]);
        assert_eq!(diff.scope, Scope::PullRequest(9));
    }

    #[test]
    fn pr_object_store_reads_a_forks_source_branch() {
        let (_source, git) = temp_repo();
        let fork_dir = tempfile::tempdir().unwrap();
        let fork_path = fork_dir.path().join("fork");
        let out = Command::new("git").args(["clone", "-q"]).arg(git.root()).arg(&fork_path).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let fork = Git::open(&fork_path).unwrap();
        fork.run(&args!["checkout", "-q", "-b", "feature"]).unwrap();
        std::fs::write(fork.root().join("fork.txt"), "from the fork\n").unwrap();
        fork.run(&args!["add", "fork.txt"]).unwrap();
        sh(fork.root(), &["commit", "-qm", "fork"]);
        let cache_dir = tempfile::tempdir().unwrap();
        let cache = Git::object_store(cache_dir.path(), git.root().to_str().unwrap()).unwrap();
        let diff = cache
            .diff_pull_request("origin", 18, "feature", "main", None, fork.root().to_str())
            .unwrap()
            .diff;
        assert_eq!(diff.files[0].path, "fork.txt");
        assert!(!cache.root().join("fork.txt").exists());
    }

    #[test]
    fn a_host_behind_its_own_push_is_read_at_the_commit_it_names() {
        for from_fork in [false, true] {
            let (_source, git) = temp_repo();
            let commit = |name: &str| {
                std::fs::write(git.root().join(name), "x\n").unwrap();
                git.run(&args!["add", not_a_rev(name)]).unwrap();
                sh(git.root(), &["commit", "-qm", name]);
            };
            git.run(&args!["checkout", "-q", "-b", "feature"]).unwrap();
            commit("named.txt");
            let named = git.rev_parse("HEAD").unwrap();
            commit("just-pushed.txt");
            let url = format!("{}/.git", git.root().display());
            let url = from_fork.then_some(url.as_str());
            let read = |head: &str| {
                let dir = tempfile::tempdir().unwrap();
                let cache = Git::object_store(dir.path(), git.root().to_str().unwrap()).unwrap();
                let diff =
                    cache.diff_pull_request("origin", 18, "feature", "main", Some(head), url).unwrap().diff;
                diff.files.into_iter().map(|f| f.path).collect::<Vec<_>>()
            };
            assert_eq!(read(&named[..12]), ["named.txt"], "fork: {from_fork}");
            assert_eq!(read("0123456789ab"), ["just-pushed.txt", "named.txt"], "fork: {from_fork}");
        }
    }

    #[test]
    fn reads_branch_trunk_message_and_remote() {
        let (_dir, git) = temp_repo();
        assert_eq!(git.current_branch().unwrap(), "main");
        assert_eq!(git.trunk().unwrap(), "main");
        assert_eq!(git.remote_repo("origin").unwrap().full_name(), "acme/widgets");
        let msg = git.head_message_of("HEAD").unwrap();
        assert_eq!(msg.subject, "first: subject line");
        assert_eq!(msg.body, "Body paragraph.\n\nSecond paragraph.");
    }

    #[test]
    fn a_branch_holds_what_no_other_ref_does_and_names_where_it_was_cut_from() {
        let (dir, git) = temp_repo();
        let run = |args: &[&str]| sh(dir.path(), args);
        let commit = |subject: &str| {
            run(&["commit", "-q", "--allow-empty", "-m", subject]);
        };
        run(&["checkout", "-q", "-b", "test"]);
        commit("test: one");
        run(&["checkout", "-q", "-b", "feature"]);
        commit("feature: one");
        commit("feature: two");

        assert_eq!(git.holds("feature").unwrap().own, 2);
        assert_eq!(git.holds("test").unwrap().own, 1, "what is built over it is not taken from it");
        assert!(!git.holds("feature").unwrap().landed);

        let fork = git.fork_point("feature").unwrap().unwrap();
        assert_eq!(fork, git.rev_parse("test").unwrap());
        assert_eq!(
            git.containing_ranked(&fork, &Reach::default()).unwrap(),
            vec!["test", "feature"],
            "nearest first"
        );

        run(&["branch", "twin", "feature"]);
        assert_eq!(git.holds("feature").unwrap().own, 2);
        assert_eq!(git.holds("twin").unwrap().own, 2);

        let branches = ["feature", "test", "twin", "main"];
        let together = git.holds_each(&branches).unwrap();
        for (b, held) in branches.iter().zip(together) {
            assert_eq!(held.unwrap(), git.holds(b).unwrap(), "{b}");
        }
        let main = git.rev_parse("main").unwrap();
        let shas = [fork.as_str(), main.as_str()];
        let held = git.containing_each(&shas).unwrap();
        for (sha, held) in shas.iter().zip(held) {
            assert_eq!(held, git.containing_ranked(sha, &Reach::default()).unwrap(), "{sha}");
        }
        let cut = git.fork_points(&[("feature", 2), ("twin", 2), ("test", 1)]);
        assert_eq!(cut[0], git.fork_point_above("feature", 2));
        assert_eq!(cut[2], git.fork_point_above("test", 1));
        let cut = git.fork_points(&[("feature", 2), ("main", 99)]);
        assert_eq!(cut, vec![git.fork_point_above("feature", 2), None]);
    }

    #[test]
    fn a_range_of_commits_reads_as_who_when_and_what_it_says() {
        let (dir, git) = temp_repo();
        let base = git.rev_parse("HEAD").unwrap();
        let run = |args: &[&str]| sh(dir.path(), args);
        let commit = |subject: &str, body: &str| {
            run(&[
                "-c",
                "user.email=ada@example.com",
                "-c",
                "user.name=Ada Lovelace",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                subject,
                "-m",
                body,
            ]);
        };
        commit("older: with\ta tab", "Why it was done.\n\nAnd more.");
        commit("newer", "");

        let commits = git.commits(&base, "HEAD").unwrap();
        assert_eq!(commits.len(), 2, "newest first");
        assert_eq!(commits[0].message.subject, "newer");
        assert_eq!(commits[0].message.body, "");
        assert_eq!(commits[1].message.subject, "older: with\ta tab");
        assert_eq!(commits[1].message.body, "Why it was done.\n\nAnd more.");
        assert_eq!(commits[0].author, "Ada Lovelace");
        assert!(commits[0].date.starts_with("20"), "{}", commits[0].date);
        assert_eq!(commits[0].short().len(), 7);

        assert_eq!(git.commit_of("HEAD").unwrap(), commits[0]);
        assert!(git.commits("HEAD", "HEAD").unwrap().is_empty());
        assert!(git.commit_of("no-such-rev").is_err());
    }

    #[test]
    fn diffs_staged_unstaged_and_range() {
        let (dir, git) = temp_repo();
        let first = git.rev_parse("HEAD").unwrap();
        std::fs::write(dir.path().join("a.txt"), "one\ntwo\n").unwrap();
        let run = |args: &[&str]| sh(dir.path(), args);
        run(&["add", "a.txt"]);
        let staged = git.diff_staged().unwrap();
        assert_eq!(staged.files[0].path, "a.txt");
        assert_eq!(staged.files[0].hunks[0].id, "a.txt:staged:h1");
        assert_eq!(staged.added(), 2);

        std::fs::write(dir.path().join("a.txt"), "one\ntwo\nthree\n").unwrap();
        let unstaged = git.diff_unstaged().unwrap();
        assert_eq!(unstaged.files[0].hunks[0].id, "a.txt:unstaged:h1");
        assert_eq!(unstaged.added(), 1);

        run(&["commit", "-q", "-am", "add a"]);
        let head = git.rev_parse("HEAD").unwrap();
        let range = git.diff_range(&first, "HEAD").unwrap();
        assert_eq!(range.scope, Scope::Commit(head.clone()));
        assert_eq!(range.files[0].hunks[0].id, format!("a.txt:{head}:h1"));
        assert_eq!(range.added(), 3);
    }

    #[test]
    fn commit_diff_and_dirty_files() {
        let (dir, git) = temp_repo();
        let run = |args: &[&str]| sh(dir.path(), args);
        std::fs::write(dir.path().join("a.txt"), "one\n").unwrap();
        run(&["add", "a.txt"]);
        run(&["commit", "-q", "-m", "add a"]);
        std::fs::write(dir.path().join("b.txt"), "two\n").unwrap();
        run(&["add", "b.txt"]);
        run(&["commit", "-q", "-m", "add b"]);

        let head = git.rev_parse("HEAD").unwrap();
        let top = git.diff_commit(&head).unwrap();
        assert_eq!(top.scope, Scope::Commit(head));
        assert_eq!(top.files[0].path, "b.txt");
        assert_eq!(top.added(), 1);

        let root = git.diff_commit(&git.rev_parse("HEAD~2").unwrap()).unwrap();
        assert!(root.files.is_empty());

        assert_eq!(git.dirty_files().unwrap(), 0);
        std::fs::write(dir.path().join("a.txt"), "changed\n").unwrap();
        std::fs::write(dir.path().join("c.txt"), "untracked\n").unwrap();
        assert_eq!(git.dirty_files().unwrap(), 1);
        assert!(!git.is_clean().unwrap());
    }

    #[test]
    fn a_squash_is_judged_against_the_branch_under_it_only_while_it_sits_there() {
        let (dir, git) = temp_repo();
        let commit = |from: &str, file: &str, text: &str, says: &str| {
            let run = |args: &[&str]| sh(dir.path(), args);
            run(&["checkout", "-q", "--detach", from]);
            std::fs::write(dir.path().join(file), text).unwrap();
            run(&["add", file]);
            run(&["commit", "-q", "-m", says]);
            git.rev_parse("HEAD").unwrap()
        };
        let base = commit("main", "f", "x\n", "base");
        let under = commit(&base, "f", "y\n", "under");
        let puts_back = commit(&under, "f", "x\n", "puts back");
        let squashed = commit(&base, "f", "y\n", "under, squashed");
        assert!(git.squash_drops(&squashed, &under, &puts_back).unwrap());

        let beside = commit(&base, "g", "g\n", "beside");
        let moved_on = commit(&base, "f", "z\n", "moved on");
        assert!(!git.squash_drops(&moved_on, &under, &beside).unwrap());
    }

    #[test]
    fn reading_the_status_leaves_the_index_alone() {
        let (dir, git) = temp_repo();
        std::fs::write(dir.path().join("f"), "x\n").unwrap();
        git.run(&args!["add", "f"]).unwrap();
        let index = dir.path().join(".git/index");
        let written = std::fs::metadata(&index).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        std::fs::write(dir.path().join("f"), "x\n").unwrap();
        assert_eq!((git.dirty_files().unwrap(), git.staged_files().unwrap()), (1, 1));
        assert_eq!(std::fs::metadata(&index).unwrap().modified().unwrap(), written);
    }

    #[test]
    fn a_subject_with_a_tab_is_read_whole_from_the_refs() {
        let (_dir, git) = temp_repo();
        let base = git.rev_parse("HEAD").unwrap();
        let subject = "with\ta tab";
        sh(git.root(), &["commit", "-q", "--allow-empty", "-m", subject]);
        git.run(&args!["update-ref", "refs/remotes/origin/main", "HEAD"]).unwrap();
        let listed = git.refs().unwrap().head("main").unwrap().subject.clone();
        let tips = git.remote_tips(&base).unwrap();
        let remote: Vec<(&str, usize)> = tips.iter().map(|(t, ahead)| (t.subject.as_str(), *ahead)).collect();
        assert_eq!((listed.as_str(), remote), (subject, vec![(subject, 1)]));
    }

    #[test]
    fn a_message_holding_the_log_separators_is_read_whole() {
        let (_dir, git) = temp_repo();
        let (subject, body) = ("sub\x1fject", "body\x1emore");
        sh(git.root(), &["commit", "-q", "--allow-empty", "-m", subject, "-m", body]);
        let read = git.commit_of("HEAD").unwrap().message;
        assert_eq!((read.subject.as_str(), read.body.as_str()), (subject, body));
    }

    #[test]
    fn open_outside_repo_fails() {
        let dir = tempfile::tempdir().unwrap();
        let said = |path: &Path| Git::open(path).unwrap_err().to_string();
        assert!(said(dir.path()).ends_with("is not inside a git repository"));
        assert!(said(&dir.path().join("gone")).starts_with("There is no folder "), "nobody can be in one");
    }
}
