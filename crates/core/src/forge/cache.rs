use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{Hash as _, Hasher as _};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::LocalKey;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::access::Action;
use super::rules::MergeRules;
use crate::brand::CLI;
use crate::config::RepoRef;
use crate::git::journal::{self, Told};
use crate::git::same_commit;
use crate::review::attachments::{StaysHere, kept_in};
use crate::review::typed;

use super::kept::{self, Rows, Shelf};
use super::page;
use super::{
    Asked, Build, BuildState, Capabilities, CarriedBuild, Comment, CommentOn, CreatePr, ErrorKind, Forge,
    Member, MergeAnswer, MergeRequest, Posting, PrState, ProviderKind, PullRequest, charts,
};

pub const DEFAULT_TTL: Duration = Duration::from_secs(30);
pub const BACKOFF: Duration = Duration::from_secs(10);
pub const FULL_EVERY: Duration = Duration::from_secs(10 * 60);
const SKEW: u64 = 120;

thread_local! {
    static LENIENT: Cell<u64> = const { Cell::new(0) };
    static UNASKED: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` with this thread's `cell` at `value`, and puts back what was there, a panic or not.
fn for_now<C: Copy + 'static, T>(cell: &'static LocalKey<Cell<C>>, value: C, f: impl FnOnce() -> T) -> T {
    struct Restore<C: Copy + 'static>(&'static LocalKey<Cell<C>>, C);
    impl<C: Copy> Drop for Restore<C> {
        fn drop(&mut self) {
            self.0.set(self.1);
        }
    }
    let _restore = Restore(cell, cell.replace(value));
    f()
}

pub fn lenient<T>(within: Duration, f: impl FnOnce() -> T) -> T {
    for_now(&LENIENT, within.as_secs(), f)
}

/// Runs `f` on what each host last said, however old, and asks no host anything on this thread: what was never heard is
/// an error, or for a branch no pull request. A thread `f` starts is told by `as_here`.
pub fn unasked<T>(f: impl FnOnce() -> T) -> T {
    for_now(&UNASKED, true, f)
}

pub fn is_unasked() -> bool {
    UNASKED.with(Cell::get)
}

fn refuse_unasked() -> Result<()> {
    anyhow::ensure!(!is_unasked(), "the host was not asked: nobody is there");
    Ok(())
}

/// `f` for a thread this one starts: it asks a host only where this one may.
pub fn as_here<T>(f: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let quiet = is_unasked();
    move || if quiet { unasked(f) } else { f() }
}

#[derive(Debug, Clone, Copy)]
pub struct Fresh {
    pub list: Duration,
    pub pr: Duration,
    pub comments: Duration,
    pub builds: Duration,
    pub builds_done: Duration,
    pub branch: Duration,
    pub members: Duration,
}

impl Default for Fresh {
    fn default() -> Self {
        Self {
            list: DEFAULT_TTL,
            pr: DEFAULT_TTL,
            comments: DEFAULT_TTL,
            builds: Duration::from_secs(15),
            builds_done: Duration::from_secs(5 * 60),
            branch: DEFAULT_TTL,
            members: Duration::from_secs(10 * 60),
        }
    }
}

impl Fresh {
    pub fn every(ttl: Duration) -> Self {
        Self { list: ttl, pr: ttl, comments: ttl, builds: ttl, builds_done: ttl, branch: ttl, members: ttl }
    }
}

pub struct Cached {
    inner: Arc<dyn Forge>,
    fresh: Fresh,
    backoff: Duration,
    entries: Mutex<Entries>,
    failures: Mutex<HashMap<Key, (u64, Remembered)>>,
    gates: Mutex<HashMap<Key, Arc<Mutex<()>>>>,
    catching_up: Mutex<()>,
    changed: Mutex<Vec<u64>>,
    asking_branches: Mutex<()>,
    rules_old: Mutex<RulesOld>,
    connection: Option<String>,
    repo: Option<String>,
    clock: Box<dyn Fn() -> u64 + Send + Sync>,
    /// The rows last written to disk, as a hash.
    rows_kept: Mutex<Option<u64>>,
    merged: Mutex<Option<kept::Merged>>,
    bases: Mutex<crate::stack::bases::Memo>,
}

#[derive(Default)]
struct Entries {
    epoch: u64,
    map: HashMap<Key, Entry>,
    /// What went as a person asked anew, for a read that may not ask, until the list is there again or a write made it
    /// old.
    before: HashMap<Key, Entry>,
    /// Pull requests written to since the last catch-up, which need not be able to see it: a host may
    /// leave `updated_on` as it was, for an approval say.
    written: HashSet<u64>,
    /// What a page has: the date the comments last asked for are at least as new as, empty where none was known. It
    /// outlives what is kept, and goes with the telling, as the page is read again then. `None` after a write of mine
    /// until a read says what date that gave it.
    paged: HashMap<u64, Option<String>>,
    /// The pull request a page was read whole from, which comments read by themselves leave as it was. It goes with
    /// the telling too, and with a push of mine.
    pages: HashMap<u64, Page>,
    paging: HashMap<u64, Paging>,
    /// My last write to each, and my last push. A page asked for before has neither.
    wrote_at: HashMap<u64, super::AsOf>,
    pushed_at: HashMap<u64, super::AsOf>,
    /// The date each was told with. An older answer that was on its way then is not kept.
    told_at: HashMap<u64, String>,
}

struct Page {
    as_of: super::AsOf,
    updated_on: String,
    head: Option<String>,
    open: bool,
    /// A list had it. One that goes back less far than the page never does.
    listed: bool,
    /// I wrote to it since, and no read has said yet what date that gave it.
    undated: bool,
}

/// A pull request being read whole for a page. What a list says of it meanwhile is told only if the read lacks it.
#[derive(Default)]
struct Paging {
    /// How many such reads are out.
    out: usize,
    newest: Option<PullRequest>,
    /// It left the list.
    gone: bool,
}

impl Entries {
    /// Those of `changed` whose comments are older, whatever else read the pull request since.
    fn behind(&self, changed: &[PullRequest]) -> Vec<u64> {
        let has = |c: &PullRequest| self.paged.get(&c.id).and_then(Option::as_ref);
        changed.iter().filter(|c| has(c).is_some_and(|has| *has < c.updated_on)).map(|c| c.id).collect()
    }

    /// Those of `rows` whose page is older. One that is being read now is looked at again when that ends.
    fn older_pages(&mut self, rows: &[PullRequest]) -> Vec<u64> {
        let mut older = Vec::new();
        for row in rows {
            if let Some(read) = self.paging.get_mut(&row.id) {
                (read.newest, read.gone) = (Some(row.clone()), false);
            } else if self.lacks(row) {
                older.push(row.id);
            }
        }
        older
    }

    /// Those whose page has them open and that this list, read in full, no longer has.
    fn closed(&mut self, list: &[PullRequest]) -> Vec<u64> {
        let was: HashSet<u64> = self.listed().into_iter().flatten().map(|p| p.id).collect();
        let is: HashSet<u64> = list.iter().map(|p| p.id).collect();
        for (_, read) in self.paging.iter_mut().filter(|(id, _)| was.contains(id) && !is.contains(id)) {
            (read.newest, read.gone) = (None, true);
        }
        let mut closed = Vec::new();
        for (id, page) in &mut self.pages {
            if is.contains(id) {
                page.listed = true;
            } else if page.open && (page.listed || was.contains(id)) && !self.paging.contains_key(id) {
                closed.push(*id);
            }
        }
        closed
    }

    fn listed(&self) -> Option<Vec<PullRequest>> {
        self.get(&Key::List).and_then(|e| e.value.list())
    }

    /// A page read that is out is the first since my last push.
    fn reads_my_push(&self, id: u64) -> bool {
        self.pushed_at.contains_key(&id) && !self.pages.contains_key(&id)
    }

    /// Whether the page is from before a push that `row` has.
    fn lacks_push(&self, row: &PullRequest) -> bool {
        let Some(page) = self.pages.get(&row.id).filter(|page| page.updated_on <= row.updated_on) else {
            return false;
        };
        page.head.as_ref().zip(row.source_commit.as_ref()).is_some_and(|(had, now)| !same_commit(had, now))
    }

    /// Whether the page or its comments are from before what `row` has, as far as their dates are known.
    fn lacks(&self, row: &PullRequest) -> bool {
        let comments = self.paged.get(&row.id).and_then(Option::as_ref).filter(|date| !date.is_empty());
        let page = self.pages.get(&row.id).filter(|page| !page.undated).map(|page| &page.updated_on);
        [comments, page].into_iter().flatten().any(|has| *has < row.updated_on) || self.lacks_push(row)
    }

    fn date_my_write(&mut self, pr: &PullRequest) {
        if let Some(date @ None) = self.paged.get_mut(&pr.id) {
            *date = Some(pr.updated_on.clone());
        }
        if let Some(page) = self.pages.get_mut(&pr.id).filter(|page| page.undated) {
            (page.updated_on, page.undated) = (pr.updated_on.clone(), false);
        }
    }

    /// What a page has goes as it is told: the page is read again then, and no answer older than `rows` may serve
    /// that read.
    fn told(&mut self, moved: &[u64], rows: &[PullRequest]) {
        self.paged.retain(|id, _| !moved.contains(id));
        self.pages.retain(|id, _| !moved.contains(id));
        let date = |id: &u64| rows.iter().find(|p| p.id == *id).map(|p| &p.updated_on);
        self.told_at.extend(moved.iter().filter_map(|id| Some((*id, date(id)?.clone()))));
        self.map.retain(|k, e| match k {
            Key::Rules(id) => !moved.contains(id),
            Key::Pr(id) | Key::Comments(id) if moved.contains(id) => {
                e.version.as_ref().zip(date(id)).is_some_and(|(version, date)| version >= date)
            }
            _ => true,
        });
    }

    /// The date of `id` that comments asked for now are at least as new as: its own read's, or the list's. With
    /// none, a catch-up that names it says it moved, and its page is read again for nothing.
    fn dates(&self, id: u64) -> Option<String> {
        self.get(&Key::Pr(id))
            .and_then(|e| e.version.clone())
            .or_else(|| self.listed()?.into_iter().find(|p| p.id == id).map(|p| p.updated_on))
    }

    /// The last commit heard of for `id`. After a write to it the list may have an older one.
    fn commit(&self, id: u64) -> Option<String> {
        let own = self.get(&Key::Pr(id)).and_then(|e| e.value.pr());
        let listed = || self.listed()?.into_iter().find(|p| p.id == id && !self.written.contains(&id));
        own.or_else(listed)?.source_commit
    }
}

impl std::ops::Deref for Entries {
    type Target = HashMap<Key, Entry>;
    fn deref(&self) -> &Self::Target {
        &self.map
    }
}

impl std::ops::DerefMut for Entries {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.map
    }
}

#[derive(Debug, PartialEq, Eq)]
enum CatchUp {
    Done,
    ReadInFull,
}

struct Entry {
    given_at: u64,
    vouched_at: u64,
    written_since: bool,
    version: Option<String>,
    value: Value,
}

impl Entry {
    fn new(asked: u64, version: Option<String>, value: Value) -> Self {
        Self { given_at: asked, vouched_at: asked, written_since: false, version, value }
    }

    fn can_be_vouched(&self, now: u64) -> bool {
        self.vouched_at <= now && now - self.given_at < FULL_EVERY.as_secs()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    List,
    Pr(u64),
    Comments(u64),
    Builds(u64),
    Rules(u64),
    Branch(String),
    Members,
    DefaultReviewers,
    Query(String, usize),
}

impl Key {
    /// The pull request it is of, where it is of one.
    fn one(&self) -> Option<u64> {
        match self {
            Key::Pr(id) | Key::Comments(id) | Key::Builds(id) | Key::Rules(id) => Some(*id),
            _ => None,
        }
    }

    fn action(&self) -> Action {
        match self {
            Key::Builds(_) => Action::Builds,
            Key::Members => Action::Members,
            Key::Rules(_) => Action::MergeChecks,
            _ => Action::ReadPrs,
        }
    }

    fn is_caught_up(&self) -> bool {
        matches!(self, Key::List | Key::Pr(_) | Key::Comments(_) | Key::Branch(_))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
enum Value {
    List(Vec<PullRequest>),
    Pr(PullRequest),
    Comments(Vec<Comment>),
    Builds(Vec<Build>),
    Rules(Option<MergeRules>),
    Branch(Option<PullRequest>),
    Members(Vec<Member>),
}

/// For each kind, a copy of what is inside where it is of that kind.
macro_rules! values {
    ($($of:ident: $kind:ident -> $inside:ty,)*) => {$(
        fn $of(&self) -> Option<$inside> {
            if let Self::$kind(v) = self { Some(v.clone()) } else { None }
        }
    )*};
}

impl Value {
    /// Its pull requests dated `at`, when the host gave them (`PullRequest::as_of`). Done once, as
    /// they come in: a catch-up that vouches for an entry again leaves each its date, as what it
    /// cannot see (an approval that moves no `updated_on`) is no newer for it.
    fn dated(mut self, at: super::AsOf) -> Self {
        let date = |p: &mut PullRequest| p.as_of = at;
        match &mut self {
            Self::List(v) => v.iter_mut().for_each(date),
            Self::Pr(p) | Self::Branch(Some(p)) => date(p),
            _ => {}
        }
        self
    }

    values! {
        list: List -> Vec<PullRequest>,
        pr: Pr -> PullRequest,
        comments: Comments -> Vec<Comment>,
        builds: Builds -> Vec<Build>,
        rules: Rules -> Option<MergeRules>,
        branch: Branch -> Option<PullRequest>,
        members: Members -> Vec<Member>,
    }
}

#[derive(Debug, Clone)]
pub struct Remembered {
    pub kind: ErrorKind,
    said: String,
}

impl Remembered {
    fn of(e: &anyhow::Error, backoff: Duration) -> Self {
        Self { kind: ErrorKind::of(e), said: format!("{e:#} (not asked again for {} s)", backoff.as_secs()) }
    }
}

impl std::fmt::Display for Remembered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.said)
    }
}

impl std::error::Error for Remembered {}

/// Whose merge rules something made old. Every `outdate` says it.
#[derive(Clone, Copy)]
enum Rules {
    None,
    Of(u64),
    Every,
}

#[derive(Default)]
struct RulesOld {
    every: super::AsOf,
    of: HashMap<u64, super::AsOf>,
}

enum Changes<'a> {
    Pr(u64),
    /// Its destination moves too, and with it what every other one into it needs.
    Landed(u64),
    New(&'a str),
    Stack,
    All,
}

impl Cached {
    pub fn new(inner: Arc<dyn Forge>) -> Self {
        Self::with_freshness(inner, Fresh::default())
    }

    pub fn with_ttl(inner: Arc<dyn Forge>, ttl: Duration) -> Self {
        Self::with_freshness(inner, Fresh::every(ttl))
    }

    pub fn with_freshness(inner: Arc<dyn Forge>, fresh: Fresh) -> Self {
        Self {
            inner,
            fresh,
            backoff: BACKOFF,
            entries: Mutex::new(Entries::default()),
            failures: Mutex::new(HashMap::new()),
            gates: Mutex::new(HashMap::new()),
            catching_up: Mutex::new(()),
            changed: Mutex::new(Vec::new()),
            asking_branches: Mutex::new(()),
            rules_old: Mutex::new(RulesOld::default()),
            connection: None,
            repo: None,
            clock: Box::new(crate::now),
            rows_kept: Mutex::new(None),
            merged: Mutex::default(),
            bases: Mutex::default(),
        }
    }

    pub fn with_clock(mut self, clock: impl Fn() -> u64 + Send + Sync + 'static) -> Self {
        self.clock = Box::new(clock);
        self
    }

    fn now(&self) -> u64 {
        (self.clock)()
    }

    pub fn for_connection(self, connection: String, repo: &RepoRef) -> Self {
        Self { connection: Some(connection), ..self.of(repo) }
    }

    /// Whose answers these are, so they are kept for a start without the host.
    pub fn of(mut self, repo: &RepoRef) -> Self {
        self.repo = Some(repo.full_name());
        self
    }

    fn shelf(&self) -> Option<Shelf> {
        Shelf::of(&self.inner.owner(), self.repo.as_ref()?)
    }

    /// Puts what the list says on disk, for a start that cannot reach the host. What I wrote to since waits for
    /// the read after it.
    fn keep_rows(&self) {
        if self.repo.is_none() {
            return;
        }
        let (mut rows, asked) = {
            let entries = Self::lock_ignoring_poison(&self.entries);
            let Some(Entry { vouched_at, written_since: false, value: Value::List(open), .. }) =
                entries.get(&Key::List)
            else {
                return;
            };
            let closed = entries.iter().filter_map(|(key, entry)| match (key, &entry.value) {
                (Key::Branch(branch), Value::Branch(Some(pr))) if pr.state != PrState::Open => {
                    Some((branch.clone(), pr.clone()))
                }
                _ => None,
            });
            let asked: HashSet<String> = entries
                .keys()
                .filter_map(|key| match key {
                    Key::Branch(branch) => Some(branch.clone()),
                    _ => None,
                })
                .collect();
            (Rows { at: *vouched_at, open: open.clone(), closed: closed.collect() }, asked)
        };
        let mut hasher = std::hash::DefaultHasher::new();
        let Ok(text) = serde_json::to_string(&rows) else { return };
        text.hash(&mut hasher);
        let mut kept = Self::lock_ignoring_poison(&self.rows_kept);
        if kept.replace(hasher.finish()) != Some(hasher.finish())
            && let Some(shelf) = self.shelf()
        {
            // Of a branch nobody asked about in this process, what was kept before still holds.
            let before = shelf.rows().unwrap_or_default().closed;
            rows.closed.extend(before.into_iter().filter(|(branch, _)| !asked.contains(branch)));
            shelf.put_rows(&rows);
        }
    }

    fn keep_page(&self, id: u64) {
        let page = {
            let entries = Self::lock_ignoring_poison(&self.entries);
            let of = |key: Key| entries.get(&key).map(|e| (e.vouched_at, &e.value));
            let Some((at, pr)) = of(Key::Pr(id)).and_then(|(at, v)| Some((at, v.pr()?))) else { return };
            let Some(comments) = of(Key::Comments(id)).and_then(|(_, v)| v.comments()) else { return };
            (at, pr, comments, of(Key::Builds(id)).and_then(|(_, v)| v.builds()))
        };
        if let Some(shelf) = self.shelf() {
            let (at, pr, comments, builds) = page;
            // Not read now: those kept of the same commit are the last ones known.
            let before =
                || shelf.page(id).filter(|p| p.pr.source_commit == pr.source_commit).map(|p| p.builds);
            let builds = builds.or_else(before).unwrap_or_default();
            shelf.put_page(&kept::Page { at, pr, comments, builds });
        }
    }

    fn host<T>(&self, action: Action, call: impl FnOnce(&dyn Forge) -> Result<T>) -> Result<T> {
        refuse_unasked()?;
        let connection = self.connection.as_deref();
        super::expiry::through_as(connection, self.repo.as_deref(), Some(action), || {
            call(self.inner.as_ref())
        })
    }

    /// `host` for a write that a command makes beside moving branches: what it is about to tell goes in the record
    /// undo reads, and then how that went. Where no answer came, or a bad one, the host may have done it all the
    /// same.
    fn tell<T>(
        &self,
        action: Action,
        says: impl Fn(Option<&T>) -> Option<Told>,
        call: impl FnOnce(&dyn Forge) -> Result<T>,
    ) -> Result<T> {
        Self::telling(says, || self.host(action, call))
    }

    /// `tell`, where `call` itself asks the host or an artifact adapter.
    fn telling<T>(says: impl Fn(Option<&T>) -> Option<Told>, call: impl FnOnce() -> Result<T>) -> Result<T> {
        let noted = says(None);
        if let Some(Told { what, by_hand }) = &noted {
            journal::tells(&Told { what: format!("it may have {what}"), by_hand: by_hand.clone() })?;
        }
        let out = call();
        match &out {
            _ if noted.is_none() => {}
            Err(e) if ErrorKind::refused(e) || e.is::<crate::artifact_files::Refused>() => {
                journal::told(None)
            }
            Err(_) => {}
            Ok(it) => {
                let told = says(Some(it));
                journal::told(
                    told.map(|Told { what, by_hand }| Told { what: format!("it {what}"), by_hand }).as_ref(),
                );
            }
        }
        out
    }

    /// A pull request as it was last read, however long ago.
    fn last_read(&self, id: u64) -> Option<PullRequest> {
        Self::lock_ignoring_poison(&self.entries).values().find_map(|e| match &e.value {
            Value::Pr(pr) if pr.id == id => Some(pr.clone()),
            Value::List(all) => all.iter().find(|pr| pr.id == id).cloned(),
            _ => None,
        })
    }

    pub fn with_backoff(mut self, backoff: Duration) -> Self {
        self.backoff = backoff;
        self
    }

    fn recent_failure(&self, key: &Key) -> Option<Remembered> {
        let failures = Self::lock_ignoring_poison(&self.failures);
        let (at, failure) = failures.get(key)?;
        let now = self.now();
        (*at <= now && now - at < self.backoff.as_secs()).then(|| failure.clone())
    }

    fn window(&self, key: &Key, value: &Value) -> Duration {
        match key {
            Key::List | Key::Query(..) => self.fresh.list,
            Key::Pr(_) => self.fresh.pr,
            Key::Comments(_) => self.fresh.comments,
            Key::Rules(_) => self.fresh.builds,
            Key::Builds(_) => match value {
                Value::Builds(b) if b.iter().all(|r| r.state != BuildState::Running) => {
                    self.fresh.builds_done
                }
                _ => self.fresh.builds,
            },
            Key::Branch(_) | Key::DefaultReviewers => self.fresh.branch,
            Key::Members => self.fresh.members,
        }
    }

    fn lock_ignoring_poison<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn get(&self, key: &Key) -> Option<Value> {
        let entries = Self::lock_ignoring_poison(&self.entries);
        if is_unasked() {
            return Some(entries.get(key).or_else(|| entries.before.get(key))?.value.clone());
        }
        let e = entries.get(key)?;
        let now = self.now();
        let mut window = self.window(key, &e.value).as_secs();
        let running =
            matches!(&e.value, Value::Builds(b) if b.iter().any(|r| r.state == BuildState::Running));
        if !running {
            window = window.max(LENIENT.with(Cell::get));
        }
        let fresh = !e.written_since
            && e.vouched_at <= now
            && now - e.vouched_at < window
            && now - e.given_at < window.max(FULL_EVERY.as_secs());
        fresh.then(|| e.value.clone())
    }

    fn held(&self, key: &Key) -> bool {
        let entries = Self::lock_ignoring_poison(&self.entries);
        entries.contains_key(key) || is_unasked() && entries.before.contains_key(key)
    }

    // recursion: the host it wraps keeps no answers, so that one's `get_pr` never asks here again;
    // cycle: Cached::catch_up, Cached::revive, Cached::raw_pr, Cached::get_pr, Told::get_pr;
    // deep test: a_written_one_that_cannot_be_read_by_itself_has_the_list_read_in_full
    fn catch_up(&self) -> CatchUp {
        let _one = Self::lock_ignoring_poison(&self.catching_up);
        if self.get(&Key::List).is_some() {
            return CatchUp::Done;
        }
        if super::expiry::guard(self.connection.as_deref()).is_err() {
            return CatchUp::ReadInFull;
        }
        let epoch = self.epoch();
        let asked = self.now();
        let as_of = super::AsOf::asked();
        let (since, written) = {
            let entries = Self::lock_ignoring_poison(&self.entries);
            if !entries.get(&Key::List).is_some_and(|e| e.can_be_vouched(asked)) {
                return CatchUp::ReadInFull;
            }
            let held = entries.iter().filter(|(k, e)| k.is_caught_up() && e.can_be_vouched(asked));
            let since = held.map(|(_, e)| e.vouched_at).min().unwrap_or(asked);
            let behind = entries.values().any(|e| e.written_since);
            (since, if behind { entries.written.clone() } else { HashSet::new() })
        };
        let mut changed = match self
            .host(Action::ReadPrs, |f| f.prs_updated_since(since.saturating_sub(SKEW)))
        {
            Ok(Some(changed)) => changed.into_iter().map(|p| PullRequest { as_of, ..p }).collect::<Vec<_>>(),
            Ok(None) => return CatchUp::ReadInFull,
            Err(e) => {
                tracing::debug!(target: "murdock::http", "catch-up failed, reading in full: {e:#}");
                return CatchUp::ReadInFull;
            }
        };
        for id in written.iter().filter(|id| !changed.iter().any(|c| c.id == **id)).collect::<Vec<_>>() {
            match self.host(Action::ReadPrs, |f| f.get_pr(*id)) {
                Ok(pr) => changed.push(PullRequest { as_of, ..pr }),
                Err(e) => {
                    tracing::debug!(target: "murdock::http", "#{id} not read after a write, reading in full: {e:#}");
                    return CatchUp::ReadInFull;
                }
            }
        }
        let (mut moved, mut rules) = (Vec::new(), Vec::new());
        let current = self.settled(epoch, |entries| {
            entries.written.clear();
            entries.before.clear();
            let mut all = Self::apply(entries, &changed, since, asked);
            all.extend(entries.behind(&changed));
            // The page read that is out may give it. The merge rules read before it did not.
            (rules, moved) = all.into_iter().partition(|id| entries.paging.contains_key(id));
            rules.retain(|id| !entries.reads_my_push(*id));
            entries.map.retain(|k, _| !matches!(k, Key::Rules(id) if rules.contains(id)));
            moved.extend(entries.older_pages(&changed));
            entries.told(&moved, &changed);
            changed.iter().for_each(|c| entries.date_my_write(c));
        });
        if !current {
            moved = changed.iter().map(|c| c.id).collect();
        }
        rules.iter().for_each(|id| self.rules_made_old(Rules::Of(*id)));
        self.tell_moved(moved);
        if current { CatchUp::Done } else { CatchUp::ReadInFull }
    }

    fn tell_moved(&self, moved: Vec<u64>) {
        moved.iter().for_each(|id| self.rules_made_old(Rules::Of(*id)));
        let mut told = Self::lock_ignoring_poison(&self.changed);
        for id in moved {
            if !told.contains(&id) {
                told.push(id);
            }
        }
    }

    fn apply(entries: &mut HashMap<Key, Entry>, changed: &[PullRequest], since: u64, asked: u64) -> Vec<u64> {
        let is_open = |p: &PullRequest| p.state == PrState::Open;
        let named = |id: u64| changed.iter().find(|c| c.id == id);
        let whole = |list: &[PullRequest]| list.iter().all(|p| !p.partial);
        let mut open: Vec<(PullRequest, u64)> = Vec::new();
        let mut list_says_less = false;
        if let Some(Entry { value: Value::List(list), given_at, .. }) = entries.get_mut(&Key::List) {
            let was_whole = whole(list);
            list.retain(|p| named(p.id).is_none());
            list.extend(changed.iter().filter(|c| is_open(c)).cloned());
            list.sort_by(|a, b| b.updated_on.cmp(&a.updated_on).then(b.id.cmp(&a.id)));
            open.extend(list.iter().map(|p| (p.clone(), *given_at)));
            list_says_less = was_whole && !whole(list);
        }
        let mut moved: Vec<u64> =
            changed.iter().map(|c| c.id).filter(|id| !entries.contains_key(&Key::Pr(*id))).collect();
        entries.retain(|key, e| {
            if matches!(key, Key::Query(..)) {
                return false;
            }
            if !key.is_caught_up() || e.vouched_at > asked {
                return true;
            }
            let stands = e.vouched_at >= since
                && e.can_be_vouched(asked)
                && match (key, &mut e.value) {
                    (Key::Pr(id) | Key::Comments(id), _) => {
                        let same = named(*id).is_none_or(|c| e.version.as_ref() == Some(&c.updated_on));
                        if !same {
                            moved.push(*id);
                        }
                        same
                    }
                    (Key::Branch(branch), Value::Branch(held)) => {
                        let had = held.take();
                        let was_partial = had.as_ref().is_some_and(|h| h.partial);
                        let unknown = had.as_ref().is_some_and(|h| named(h.id).is_some());
                        let kept = had.filter(|_| !unknown).map(|h| (h, e.given_at));
                        let best = (open.iter().cloned())
                            .chain(kept)
                            .chain(changed.iter().map(|c| (c.clone(), asked)))
                            .filter(|(p, _)| p.is_of(branch))
                            .max_by(|(a, _), (b, _)| {
                                (is_open(a), &a.updated_on).cmp(&(is_open(b), &b.updated_on))
                            });
                        let known = best.as_ref().map_or(!unknown, |(best, _)| was_partial || !best.partial);
                        if let Some((best, given_at)) = best {
                            (*held, e.given_at) = (Some(best), given_at);
                        }
                        known
                    }
                    (Key::List, _) => !list_says_less,
                    _ => true,
                };
            (e.vouched_at, e.written_since) = (asked, false);
            stands
        });
        moved
    }

    fn gate(&self, key: &Key) -> Arc<Mutex<()>> {
        Self::lock_ignoring_poison(&self.gates).entry(key.clone()).or_default().clone()
    }

    fn read<T: Clone>(
        &self,
        key: Key,
        of: fn(&Value) -> Option<T>,
        wrap: fn(T) -> Value,
        fetch: impl FnOnce(&dyn Forge) -> Result<T>,
    ) -> Result<T> {
        if let Some(hit) = self.get(&key).as_ref().and_then(of) {
            return Ok(hit);
        }
        refuse_unasked()?;
        let gate = self.gate(&key);
        let _held = Self::lock_ignoring_poison(&gate);
        if let Some(hit) = self.get(&key).as_ref().and_then(of) {
            return Ok(hit);
        }
        super::expiry::guard(self.connection.as_deref())?;
        if let Some(failure) = self.recent_failure(&key) {
            return Err(failure.into());
        }
        let mut paged_before = None;
        let (epoch, date, commit) = {
            let mut entries = Self::lock_ignoring_poison(&self.entries);
            let date = key.one().and_then(|id| entries.dates(id));
            if let Key::Comments(id) = &key {
                paged_before = entries.paged.insert(*id, Some(date.clone().unwrap_or_default()));
            }
            (entries.epoch, date, key.one().and_then(|id| entries.commit(id)))
        };
        let page = page::here().map(|page| page.having_heard(epoch, date.clone(), commit));
        let ask = || (self.now(), super::AsOf::asked());
        let (asked, as_of) = page.as_ref().map_or_else(ask, |page| page.asked(ask));
        let _in = page::attach(page);
        let mut version = date.filter(|_| matches!(key, Key::Comments(_)));
        // Dated when it was asked, as an entry is: what comes back is at least that new.
        let result = self.host(key.action(), fetch).map(|v| of(&wrap(v).dated(as_of)).expect("its own kind"));
        let mut moved = Vec::new();
        self.settled(epoch, |entries| match &result {
            Ok(value) => {
                Self::lock_ignoring_poison(&self.failures).remove(&key);
                let value = wrap(value.clone());
                if let Value::Pr(p) = &value {
                    version = Some(p.updated_on.clone());
                    entries.date_my_write(p);
                }
                if let (Key::List, Value::List(list)) = (&key, &value) {
                    // It goes back as far as any page, where a catch-up goes back two minutes.
                    moved = entries.closed(list);
                    moved.extend(entries.older_pages(list));
                    entries.told(&moved, list);
                    list.iter().for_each(|p| entries.date_my_write(p));
                    // As a catch-up does: what is older than its row is read again when it is asked for.
                    let newer: HashMap<u64, &String> = list.iter().map(|p| (p.id, &p.updated_on)).collect();
                    entries.retain(|k, e| {
                        let row = if let Key::Pr(id) | Key::Comments(id) = k { newer.get(id) } else { None };
                        !e.version.as_ref().zip(row).is_some_and(|(version, row)| version < *row)
                    });
                    entries.written.clear();
                    entries.before.clear();
                    entries.retain(|k, e| !matches!(k, Key::Branch(_)) || !e.written_since);
                }
                let was_told = match &key {
                    Key::Pr(id) | Key::Comments(id) => entries.told_at.get(id),
                    _ => None,
                };
                if !version.as_ref().zip(was_told).is_some_and(|(version, told)| version < told) {
                    entries.insert(key, Entry::new(asked, version, value));
                }
            }
            Err(e) => {
                // The page still has what it had.
                if let Key::Comments(id) = &key
                    && entries.paged.remove(id).is_some()
                {
                    entries.paged.extend(paged_before.map(|had| (*id, had)));
                }
                Self::lock_ignoring_poison(&self.failures)
                    .insert(key, (self.now(), Remembered::of(e, self.backoff)));
            }
        });
        self.tell_moved(moved);
        result
    }

    fn epoch(&self) -> u64 {
        Self::lock_ignoring_poison(&self.entries).epoch
    }

    fn settled(&self, epoch: u64, keep: impl FnOnce(&mut Entries)) -> bool {
        let mut entries = Self::lock_ignoring_poison(&self.entries);
        let current = entries.epoch == epoch;
        if current {
            keep(&mut entries);
        }
        current
    }

    fn outdate(&self, rules: Rules, change: impl FnOnce(&mut Entries)) {
        self.outdate_anew(rules, |entries, _| change(entries));
    }

    /// `change` is given what went before, which is gone if it does not keep it.
    fn outdate_anew(&self, rules: Rules, change: impl FnOnce(&mut Entries, HashMap<Key, Entry>)) {
        {
            let mut entries = Self::lock_ignoring_poison(&self.entries);
            entries.epoch += 1;
            let before = std::mem::take(&mut entries.before);
            change(&mut entries, before);
            entries.map.retain(|k, _| match (k, rules) {
                (Key::Rules(_), Rules::Every) => false,
                (Key::Rules(id), Rules::Of(old)) => *id != old,
                _ => true,
            });
        }
        self.rules_made_old(rules);
    }

    /// Dated once the kept answer is gone: one asked for after this date was asked of the host.
    fn rules_made_old(&self, rules: Rules) {
        let mut old = Self::lock_ignoring_poison(&self.rules_old);
        let now = super::AsOf::asked();
        match rules {
            Rules::None => {}
            Rules::Of(id) => {
                old.of.insert(id, now);
            }
            Rules::Every => *old = RulesOld { every: now, of: HashMap::new() },
        }
    }

    fn take_in_created(&self, pr: &PullRequest, asked: u64, as_of: super::AsOf) {
        let mut entries = Self::lock_ignoring_poison(&self.entries);
        for (key, value) in [
            (Key::Pr(pr.id), Value::Pr(pr.clone())),
            (Key::Comments(pr.id), Value::Comments(Vec::new())),
            (Key::Branch(pr.source_branch.clone()), Value::Branch(Some(pr.clone()))),
        ] {
            entries.map.insert(key, Entry::new(asked, Some(pr.updated_on.clone()), value.dated(as_of)));
        }
    }

    fn clear(&self) {
        self.outdate(Rules::Every, |entries| {
            entries.clear();
            entries.written.clear();
        });
        Self::lock_ignoring_poison(&self.failures).clear();
    }

    fn forget_pr(&self, id: u64) {
        self.forget(id, false);
    }

    /// No list has it from here on, and that is no news.
    fn closed_by_me(&self, id: u64) {
        let mut entries = Self::lock_ignoring_poison(&self.entries);
        entries.pages.get_mut(&id).into_iter().for_each(|page| page.open = false);
    }

    fn wrote_to(&self, id: u64) {
        self.forget(id, true);
    }

    fn forget(&self, id: u64, written: bool) {
        let keys = [Key::Pr(id), Key::Comments(id), Key::Builds(id)];
        let branch = self.get(&Key::Pr(id)).as_ref().and_then(Value::pr).map(|p| p.source_branch);
        self.outdate(Rules::Of(id), |entries| {
            entries.written.insert(id);
            if written && let Some(date) = entries.paged.get_mut(&id) {
                *date = None;
            }
            if written {
                entries.pages.get_mut(&id).into_iter().for_each(|page| page.undated = true);
                entries.wrote_at.insert(id, super::AsOf::asked());
            }
            entries.retain(|k, _| !keys.contains(k) && !matches!(k, Key::Query(..)));
            for (key, entry) in entries.iter_mut() {
                entry.written_since |= match key {
                    Key::List => true,
                    Key::Branch(b) => branch.as_ref().is_none_or(|x| x == b),
                    _ => false,
                };
            }
        });
    }

    fn revive(&self, key: &Key) {
        if self.held(key)
            && self.get(key).is_none()
            && self.held(&Key::List)
            && self.get(&Key::List).is_none()
        {
            self.catch_up();
        }
    }

    fn forget_new(&self, branch: &str) {
        self.outdate(Rules::None, |entries| {
            entries.retain(|k, _| !matches!(k, Key::Query(..)));
            for (key, entry) in entries.iter_mut() {
                entry.written_since |= match key {
                    Key::List => true,
                    Key::Branch(b) => b == branch,
                    _ => false,
                };
            }
        });
    }

    fn forget_prs(&self) {
        self.outdate(Rules::Every, |entries| {
            entries.retain(|k, _| matches!(k, Key::Comments(_) | Key::Builds(_) | Key::Members))
        });
    }

    fn write<T>(
        &self,
        action: Action,
        changes: Changes<'_>,
        f: impl FnOnce(&dyn Forge) -> Result<T>,
    ) -> Result<T> {
        self.noted(action, changes, |_| None, f)
    }

    /// `write` for one that a stack operation or an artifact makes: `says` is what it does and how a person takes
    /// that back, asked before it with nothing and after it with the host's answer.
    fn noted<T>(
        &self,
        action: Action,
        changes: Changes<'_>,
        says: impl Fn(Option<&T>) -> Option<Told>,
        f: impl FnOnce(&dyn Forge) -> Result<T>,
    ) -> Result<T> {
        let out = self.tell(action, says, f);
        match changes {
            Changes::Pr(id) => self.wrote_to(id),
            Changes::Landed(id) => {
                self.wrote_to(id);
                self.outdate(Rules::Every, |_| {});
            }
            Changes::New(branch) => self.forget_new(branch),
            Changes::Stack => self.forget_prs(),
            Changes::All => self.clear(),
        }
        out
    }
}

/// The last look at a text before the host is called: no picture goes out by its path on this computer, but for one that
/// the host has by now in what it writes over. That is read only where there is one.
fn stays_out(text: &str, on_host: impl FnOnce() -> Result<String>) -> Result<()> {
    StaysHere::none(&kept_in(text))?;
    typed::none(text, "").or_else(|_| typed::none(text, &on_host()?))
}

fn nothing() -> Result<String> {
    Ok(String::new())
}

fn said(what: impl Into<String>, by_hand: impl Into<String>) -> Option<Told> {
    Some(Told { what: what.into(), by_hand: by_hand.into() })
}

/// A merge the host took and had not made is told as asked, not as merged.
fn merged(what: String, them: &str, took: Option<&MergeAnswer>) -> Option<Told> {
    match took {
        Some(MergeAnswer::Later(_) | MergeAnswer::Queued) => said(
            format!("asked the host to merge {what}, which it had not done yet"),
            format!("look there, and revert {them} with a pull request if it merged"),
        ),
        _ => said(format!("merged {what}"), format!("revert {them} with a pull request there")),
    }
}

fn opened(req: &CreatePr, pr: Option<&PullRequest>) -> Option<Told> {
    match pr {
        Some(pr) => said(
            format!("opened #{} from {} on the host", pr.id, req.source_branch),
            format!("`{CLI} decline {}` closes it", pr.id),
        ),
        None => said(
            format!("opened a pull request from {} on the host", req.source_branch),
            "decline it there if it did",
        ),
    }
}

fn reviewers_of(id: u64) -> Option<Told> {
    said(format!("changed who reviews #{id}"), "change it back on its page")
}

fn name_of(file: &std::path::Path) -> String {
    file.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// The charts of a text that has gone to the host (`charts`).
struct Sent {
    /// The files a line named before.
    before: BTreeSet<String>,
    now: BTreeSet<String>,
}

impl Cached {
    fn raw_pr(&self, id: u64) -> Result<PullRequest> {
        self.read(Key::Pr(id), Value::pr, Value::Pr, |f| f.get_pr(id))
    }

    // recursion: the host it wraps keeps no answers, so that one's `comments` never asks here again;
    // cycle: Cached::raw_comments, Cached::comments, Told::comments; deep test: comments_read_on_the_smallest_stack
    fn raw_comments(&self, id: u64) -> Result<Vec<Comment>> {
        // After a write to it the list has its old date (`Entries::dates`), and nothing else has one: it is read first.
        let (listed, written) = {
            let mut entries = Self::lock_ignoring_poison(&self.entries);
            // What is kept has a date of its own, and a page may be given that.
            let kept = entries.get(&Key::Comments(id)).map(|e| e.version.clone().unwrap_or_default());
            entries.paged.extend(kept.map(|date| (id, Some(date))));
            (entries.contains_key(&Key::List), entries.written.contains(&id))
        };
        if listed && written && !self.held(&Key::Pr(id)) && !self.held(&Key::Comments(id)) {
            let _ = self.raw_pr(id);
        }
        self.read(Key::Comments(id), Value::comments, Value::Comments, |f| f.comments(id))
    }

    fn charts_in(&self, text: &mut String) {
        if !self.inner.kind().draws_charts() {
            charts::put_back(text);
        }
    }

    fn pr_back(&self, mut p: PullRequest) -> PullRequest {
        self.charts_in(&mut p.description);
        p.description_raw.iter_mut().for_each(|d| self.charts_in(d));
        p
    }

    fn comment_back(&self, mut c: Comment) -> Comment {
        self.charts_in(&mut c.body);
        c.body_raw.iter_mut().for_each(|d| self.charts_in(d));
        c
    }

    /// `text` as it goes to pull request `pr` in the place of `before`, its charts attached.
    fn taken_out<'a>(&self, pr: u64, text: &'a str, before: &str) -> Result<(Cow<'a, str>, Sent)> {
        let plain = |was: BTreeSet<String>| (Cow::Borrowed(text), Sent { before: was, now: BTreeSet::new() });
        if self.inner.kind().draws_charts() {
            return Ok(plain(BTreeSet::new()));
        }
        let was = charts::names_attached(before);
        let there = match charts::found(text).is_empty() && charts::names(text).is_empty() {
            true => BTreeSet::new(),
            false => charts::still_there(self, pr, was.clone()),
        };
        let Some(out) = charts::take_out(text, &was, there)? else { return Ok(plain(was)) };
        let missing = out.attach(self, pr);
        let sent = out.text(&missing);
        let now = charts::names_attached(&sent);
        Ok((sent.into(), Sent { before: was, now }))
    }

    /// All that is written on pull request `pr`, as the host has it.
    fn raw_texts(&self, pr: u64) -> Result<Vec<String>> {
        let mut said = vec![self.raw_pr(pr)?.written().to_string()];
        let comments = self.raw_comments(pr)?.into_iter().filter(|c| !c.deleted);
        said.extend(comments.map(|c| c.body_raw.unwrap_or(c.body)));
        Ok(said)
    }

    /// Takes off the files of the text before that no text names any more. Those that went up for a text the host
    /// then refused stay for its next try.
    fn settle_charts(&self, pr: u64, sent: Sent) {
        let gone: BTreeSet<String> = sent.before.difference(&sent.now).cloned().collect();
        if gone.is_empty() {
            return;
        }
        let off = || {
            self.forget_pr(pr);
            charts::drop_unnamed(self, pr, gone, &self.raw_texts(pr)?)
        };
        if let Err(e) = off() {
            tracing::warn!(target: "murdock::http", "#{pr}: a diagram nothing shows stays attached: {e:#}");
        }
    }

    /// Writes `text` with its charts attached, in the place of `before`.
    fn with_charts<T>(
        &self,
        pr: u64,
        action: Action,
        says: impl Fn(Option<&T>) -> Option<Told>,
        (text, before): (&str, &str),
        write: impl FnOnce(&dyn Forge, &str) -> Result<T>,
    ) -> Result<T> {
        let (text, sent) = self.taken_out(pr, text, before)?;
        let out = self.noted(action, Changes::Pr(pr), says, |f| write(f, &text));
        out.inspect(|_| self.settle_charts(pr, sent))
    }

    /// Opens a pull request whose description has charts: a file can be attached only to one that is there,
    /// so they go up after it, and where one did not its line is written again, in the text as it is by then.
    fn opened_with_charts(
        &self,
        req: &CreatePr,
        open: impl FnOnce(&CreatePr) -> Result<Asked>,
    ) -> Result<Asked> {
        let out = match self.inner.kind().draws_charts() {
            true => None,
            false => charts::take_out(&req.description, &BTreeSet::new(), BTreeSet::new())?,
        };
        let Some(out) = out else { return open(req) };
        let none: BTreeSet<String> =
            if self.attaches() { BTreeSet::new() } else { out.files().iter().cloned().collect() };
        let text = out.text(&none);
        let mut asked = open(&CreatePr { description: text, ..req.clone() })?;
        let id = asked.pr.id;
        let missing = out.attach(self, id);
        if missing != none {
            let told = || {
                self.forget_pr(id);
                let pr = self.raw_pr(id)?;
                let now = charts::not_attached(pr.written(), &missing);
                let write = |f: &dyn Forge| f.update_pr_text(id, None, Some(&now));
                match now == pr.written() {
                    true => Ok(pr),
                    false => self.write(Action::EditText, Changes::Pr(id), write),
                }
            };
            match told() {
                Ok(pr) => asked.pr = pr,
                Err(e) => {
                    tracing::warn!(target: "murdock::http", "#{id}: its description still says a diagram is attached: {e:#}")
                }
            }
        }
        Ok(asked)
    }

    fn plan_is(&self, has: Option<bool>) {
        if let (Some(c), Some(scope), Some(has)) = (self.connection.as_deref(), self.inner.file_scope(), has)
        {
            super::access::downloads(c, &scope.workspace, has);
        }
    }

    /// Asks whether the workspace's plan has Downloads, where files go there and nobody knows yet, so that a
    /// page can say why it takes no picture before one is written.
    fn look_at_the_plan(&self) {
        use crate::artifact_files::goes::Goes;
        let (Some(c), Some(scope)) = (self.connection.as_deref(), self.inner.file_scope()) else { return };
        let goes = matches!(self.files_go(), Goes::Downloads { .. } | Goes::Own { rest: Ok(()), .. });
        if goes
            && super::access::of(c).downloads_in(&scope.workspace).is_none()
            && let Err(e) = self.has_downloads()
        {
            tracing::debug!(target: "murdock::http", "whether {} has Downloads: {e:#}", scope.workspace);
        }
    }

    /// False where it is known without asking that nothing here attaches a file.
    fn attaches(&self) -> bool {
        match (self.inner.file_scope(), self.connection.as_deref()) {
            (Some(_), Some(connection)) => crate::artifact_files::for_connection_id(connection).is_some(),
            _ => true,
        }
    }

    /// What comment `comment` says on a host that is sent no charts, where that is known.
    fn comment_before(&self, pr: u64, comment: u64) -> Result<String> {
        if self.inner.kind().draws_charts() {
            return Ok(String::new());
        }
        let all = self.raw_comments(pr)?;
        let said = all.into_iter().find(|c| c.id == comment).map(|c| c.body_raw.unwrap_or(c.body));
        Ok(said.unwrap_or_default())
    }

    fn on_adapter<T>(
        &self,
        pr: u64,
        there: impl FnOnce(&str, &crate::artifact_files::Scope) -> Result<T>,
        here: impl FnOnce(&dyn Forge) -> Result<T>,
    ) -> Result<T> {
        match (self.inner.file_scope(), self.connection.as_deref()) {
            (Some(scope), Some(connection)) => {
                there(connection, &crate::artifact_files::Scope { pr: Some(pr), ..scope })
            }
            _ => here(self.inner.as_ref()),
        }
    }
}

impl Forge for Cached {
    fn kind(&self) -> ProviderKind {
        self.inner.kind()
    }

    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }

    fn my_id(&self) -> Option<String> {
        self.inner.my_id()
    }

    fn me(&self) -> Option<super::Person> {
        self.inner.me()
    }

    fn signs_as(&self) -> Option<super::Person> {
        self.inner.signs_as()
    }

    fn owner(&self) -> crate::review::private::Owner {
        self.inner.owner()
    }

    fn warm(&self) {
        self.inner.warm();
        if let Some(c) = self.connection.as_deref() {
            self.inner.access_report().keep(c, self.repo.as_deref());
        }
        self.look_at_the_plan();
    }

    fn access_report(&self) -> super::access::Report {
        self.inner.access_report()
    }

    fn settings_links(&self) -> Vec<(&'static str, String)> {
        self.inner.settings_links()
    }

    fn bases_memo(&self) -> Option<&Mutex<crate::stack::bases::Memo>> {
        Some(&self.bases)
    }

    fn shared_branches(&self) -> Result<Vec<String>> {
        refuse_unasked()?;
        self.inner.shared_branches()
    }

    fn workspace_picture(&self) -> Option<String> {
        self.inner.workspace_picture()
    }

    fn commit_url(&self, sha: &str) -> Option<String> {
        self.inner.commit_url(sha)
    }

    fn file_url(&self, sha: &str, path: &str, line: Option<u32>) -> Option<String> {
        self.inner.file_url(sha, path, line)
    }

    fn repository_picture(&self) -> Option<String> {
        self.inner.repository_picture()
    }

    fn invalidate_cache(&self) {
        self.clear();
    }

    fn invalidate_pr(&self, id: u64) {
        let of = [Key::Pr(id), Key::Comments(id), Key::Builds(id), Key::Rules(id)];
        Self::lock_ignoring_poison(&self.failures).retain(|k, _| !of.contains(k));
        self.forget_pr(id);
    }

    fn asked_anew(&self, id: Option<u64>) {
        let of = |k: &Key| match (k, id) {
            (Key::Query(..), _) | (_, None) => true,
            (Key::Pr(pr) | Key::Comments(pr) | Key::Builds(pr) | Key::Rules(pr), Some(id)) => *pr == id,
            _ => false,
        };
        // What is on its way was asked for before: it is not kept, and nobody after this is given it.
        self.outdate_anew(id.map_or(Rules::Every, Rules::Of), |entries, before| {
            entries.before = before;
            let went: Vec<_> = entries.map.extract_if(|k, _| of(k)).collect();
            entries.before.extend(went);
            // Caught up with, not read in full: the rows of its stack.
            entries.map.get_mut(&Key::List).into_iter().for_each(|list| list.written_since = true);
        });
        Self::lock_ignoring_poison(&self.failures).retain(|k, _| !of(k));
    }

    fn pushed(&self, id: u64) {
        // Its comments too: with the date from before the push they would say that somebody else moved it.
        self.wrote_to(id);
        let mut entries = Self::lock_ignoring_poison(&self.entries);
        entries.pages.remove(&id);
        entries.pushed_at.insert(id, super::AsOf::asked());
    }

    fn page_asked(&self, id: u64) {
        Self::lock_ignoring_poison(&self.entries).paging.entry(id).or_default().out += 1;
    }

    fn is_away(&self) -> bool {
        self.inner.is_away()
    }

    fn last_rows(&self) -> Option<Rows> {
        let mut rows = self.shelf()?.rows()?;
        rows.open = rows.open.into_iter().map(|p| self.pr_back(p)).collect();
        rows.closed.values_mut().for_each(|p| *p = self.pr_back(p.clone()));
        Some(rows)
    }

    fn last_merged(&self) -> Option<kept::Merged> {
        let held = Self::lock_ignoring_poison(&self.merged).clone();
        held.or_else(|| {
            let kept = self.shelf()?.merged()?;
            Some(Self::lock_ignoring_poison(&self.merged).get_or_insert(kept).clone())
        })
    }

    fn merged(&self, limit: usize) -> Result<kept::Merged> {
        refuse_unasked()?;
        let read =
            self.list_prs(&super::filter::Filter::of_states(&[super::filter::Status::Merged]), limit)?;
        self.last_merged();
        let mut held = Self::lock_ignoring_poison(&self.merged);
        let now = kept::Merged::with(held.clone(), read, limit);
        if held.as_ref() != Some(&now) {
            self.shelf().iter().for_each(|shelf| shelf.put_merged(&now));
            *held = Some(now.clone());
        }
        Ok(now)
    }

    fn last_page(&self, id: u64) -> Option<kept::Page> {
        let page = self.shelf()?.page(id)?;
        Some(kept::Page {
            pr: self.pr_back(page.pr),
            comments: page.comments.into_iter().map(|c| self.comment_back(c)).collect(),
            ..page
        })
    }

    fn page_read(&self, id: u64, got: Option<&PullRequest>) {
        if got.is_some() {
            self.keep_page(id);
        }
        let mut entries = Self::lock_ignoring_poison(&self.entries);
        let after = |at: Option<&super::AsOf>, pr: &PullRequest| at.is_none_or(|at| pr.as_of.is_after(*at));
        // One asked for before my push is not what the page is read again for.
        let got = got.filter(|pr| after(entries.pushed_at.get(&id), pr));
        let had = entries.pages.get(&id);
        if let Some(pr) = got.filter(|pr| after(had.map(|page| &page.as_of), pr)) {
            let listed = match entries.listed() {
                Some(list) => list.iter().any(|p| p.id == id),
                None => had.is_some_and(|page| page.listed),
            };
            let page = Page {
                as_of: pr.as_of,
                updated_on: pr.updated_on.clone(),
                head: pr.source_commit.clone(),
                open: pr.state == PrState::Open,
                listed,
                undated: !after(entries.wrote_at.get(&id), pr),
            };
            entries.pages.insert(id, page);
        }
        let Some(read) = entries.paging.get_mut(&id) else { return };
        read.out -= 1;
        if read.out > 0 {
            return;
        }
        let Paging { newest, gone, .. } = entries.paging.remove(&id).unwrap_or_default();
        let left = gone && entries.pages.get(&id).is_none_or(|page| page.open);
        if left || newest.as_ref().is_some_and(|row| got.is_none() || entries.lacks(row)) {
            entries.told(&[id], newest.as_slice());
            drop(entries);
            self.tell_moved(vec![id]);
        }
    }

    fn forget_builds(&self, id: u64) {
        self.outdate(Rules::Of(id), |entries| {
            entries.remove(&Key::Builds(id));
        });
    }

    fn forget_list(&self) {
        self.outdate(Rules::None, |entries| {
            entries.get_mut(&Key::List).into_iter().for_each(|list| list.written_since = true);
        });
    }

    fn take_changed(&self) -> Vec<u64> {
        std::mem::take(&mut *Self::lock_ignoring_poison(&self.changed))
    }

    fn list_open_prs(&self) -> Result<Vec<PullRequest>> {
        if self.get(&Key::List).is_none()
            && self.held(&Key::List)
            && self.catch_up() == CatchUp::Done
            && let Some(hit) = self.get(&Key::List).as_ref().and_then(Value::list)
        {
            self.keep_rows();
            return Ok(hit.into_iter().map(|p| self.pr_back(p)).collect());
        }
        let all = self.read(Key::List, Value::list, Value::List, |f| f.list_open_prs())?;
        self.keep_rows();
        Ok(all.into_iter().map(|p| self.pr_back(p)).collect())
    }

    fn list_prs(&self, filter: &super::filter::Filter, limit: usize) -> Result<Vec<PullRequest>> {
        let key = Key::Query(filter.to_string(), limit);
        let all = self.read(key, Value::list, Value::List, |f| f.list_prs(filter, limit))?;
        Ok(all.into_iter().map(|p| self.pr_back(p)).collect())
    }

    fn prs_updated_since(&self, since: u64) -> Result<Option<Vec<PullRequest>>> {
        self.host(Action::ReadPrs, |f| f.prs_updated_since(since))
    }

    fn pr_for_branch(&self, branch: &str) -> Result<Option<PullRequest>> {
        let key = Key::Branch(branch.to_string());
        if is_unasked() && !self.held(&key) {
            let open = self.get(&Key::List).as_ref().and_then(Value::list).unwrap_or_default();
            let listed = open.into_iter().find(|p| p.is_of(branch) && !p.partial);
            return Ok(listed.map(|p| self.pr_back(p)));
        }
        let pr = self.read(key, Value::branch, Value::Branch, |f| f.pr_for_branch(branch))?;
        Ok(pr.map(|p| self.pr_back(p)))
    }

    fn prs_for_branches(&self, branches: &[&str]) -> Result<HashMap<String, PullRequest>> {
        let _one = Self::lock_ignoring_poison(&self.asking_branches);
        let mut out = HashMap::new();
        let mut ask: Vec<&str> = Vec::new();
        let stale = |b: &&str| {
            let key = Key::Branch((*b).to_string());
            self.held(&key) && self.get(&key).is_none()
        };
        if branches.iter().any(stale) {
            self.catch_up();
        }
        let epoch = self.epoch();
        let open = self.get(&Key::List).as_ref().and_then(Value::list).unwrap_or_default();
        for b in branches {
            match self.get(&Key::Branch((*b).to_string())).as_ref().and_then(Value::branch) {
                Some(hit) => {
                    if let Some(pr) = hit {
                        out.insert((*b).to_string(), pr);
                    }
                }
                None => match open.iter().find(|p| p.is_of(b)).filter(|p| !p.partial) {
                    Some(pr) => {
                        self.settled(epoch, |entries| {
                            let Some(list) = entries.get(&Key::List) else { return };
                            // As old as the list, also where a write made that old and this read may not ask.
                            let entry = Entry {
                                vouched_at: list.vouched_at,
                                written_since: list.written_since,
                                ..Entry::new(list.given_at, None, Value::Branch(Some(pr.clone())))
                            };
                            entries.insert(Key::Branch((*b).to_string()), entry);
                        });
                        out.insert((*b).to_string(), pr.clone());
                    }
                    None => ask.push(b),
                },
            }
        }
        let back = |all: HashMap<String, PullRequest>| {
            all.into_iter().map(|(b, p)| (b, self.pr_back(p))).collect::<HashMap<_, _>>()
        };
        if ask.is_empty() || is_unasked() {
            return Ok(back(out));
        }
        super::expiry::guard(self.connection.as_deref())?;
        let keys = || ask.iter().map(|b| Key::Branch((*b).to_string()));
        if let Some(failure) = keys().find_map(|key| self.recent_failure(&key)) {
            return Err(failure.into());
        }
        let epoch = self.epoch();
        let asked = self.now();
        let as_of = super::AsOf::asked();
        let answer = self.host(Action::ReadPrs, |f| f.prs_for_branches(&ask));
        self.settled(epoch, |_| {
            let mut failures = Self::lock_ignoring_poison(&self.failures);
            match &answer {
                Ok(_) => keys().for_each(|key| drop(failures.remove(&key))),
                Err(e) => {
                    let failure = (self.now(), Remembered::of(e, self.backoff));
                    failures.extend(keys().map(|key| (key, failure.clone())));
                }
            }
        });
        let mut found = answer?;
        found.values_mut().for_each(|p| p.as_of = as_of);
        self.settled(epoch, |entries| {
            for b in &ask {
                let value = Value::Branch(found.get(*b).cloned());
                entries.insert(Key::Branch((*b).to_string()), Entry::new(asked, None, value));
            }
        });
        self.keep_rows();
        out.extend(ask.iter().filter_map(|b| Some(((*b).to_string(), found.get(*b)?.clone()))));
        Ok(back(out))
    }

    fn get_pr(&self, id: u64) -> Result<PullRequest> {
        self.revive(&Key::Pr(id));
        self.raw_pr(id).map(|p| self.pr_back(p))
    }

    fn comments(&self, id: u64) -> Result<Vec<Comment>> {
        self.revive(&Key::Comments(id));
        Ok(self.raw_comments(id)?.into_iter().map(|c| self.comment_back(c)).collect())
    }

    fn can_rerun(&self, b: &Build) -> bool {
        self.inner.can_rerun(b)
    }

    fn rerun_build(&self, b: &Build) -> Result<()> {
        self.host(Action::StartCi, |f| f.rerun_build(b))
    }

    fn ci_run(&self, id: &str) -> Result<super::CiRun> {
        self.host(Action::CiLogs, |f| f.ci_run(id))
    }

    fn ci_log(&self, id: &str, step: &str) -> Result<String> {
        self.host(Action::CiLogs, |f| f.ci_log(id, step))
    }

    fn ci_run_of(&self, b: &Build) -> Result<Option<String>> {
        self.host(Action::CiLogs, |f| f.ci_run_of(b))
    }

    fn ci_tests(&self, id: &str, step: Option<&str>) -> Result<Vec<super::TestFailure>> {
        self.host(Action::CiLogs, |f| f.ci_tests(id, step))
    }

    fn builds(&self, id: u64) -> Result<Vec<Build>> {
        self.read(Key::Builds(id), Value::builds, Value::Builds, |f| f.builds(id))
    }

    fn commit_builds(&self, id: u64, sha: &str) -> Result<Vec<Build>> {
        self.host(Action::Builds, |f| f.commit_builds(id, sha))
    }

    fn built_before(&self, id: u64, sha: &str) -> Result<bool> {
        self.host(Action::Builds, |f| f.built_before(id, sha))
    }

    fn declined_from(&self, branch: &str) -> Result<Vec<PullRequest>> {
        self.host(Action::ReadPrs, |f| f.declined_from(branch))
    }

    fn commits_of(&self, id: u64) -> Result<Vec<String>> {
        self.host(Action::ReadPrs, |f| f.commits_of(id))
    }

    fn is_merge_of(&self, merged: &str, head: &str) -> Result<bool> {
        self.host(Action::Builds, |f| f.is_merge_of(merged, head))
    }

    fn merge_rules(&self, pr: &PullRequest) -> Result<Option<MergeRules>> {
        self.read(Key::Rules(pr.id), Value::rules, Value::Rules, |f| f.merge_rules(pr))
    }

    fn rules_old_since(&self, id: u64) -> super::AsOf {
        let old = Self::lock_ignoring_poison(&self.rules_old);
        match old.of.get(&id) {
            Some(of) if of.is_after(old.every) => *of,
            _ => old.every,
        }
    }

    fn comment(&self, posting: Posting, id: u64, body: &str, on: &CommentOn) -> Result<Comment> {
        stays_out(body, nothing)?;
        let says =
            |_: Option<&Comment>| said(format!("commented on #{id}"), "delete the comment on its page");
        let write = |f: &dyn Forge, body: &str| f.comment(posting, id, body, on);
        self.with_charts(id, Action::Comment, says, (body, ""), write).map(|c| self.comment_back(c))
    }

    fn create_pr(&self, req: &CreatePr) -> Result<PullRequest> {
        Ok(self.open_pr(req, &[])?.pr)
    }

    fn open_pr(&self, req: &CreatePr, ids: &[&str]) -> Result<Asked> {
        // A renamed branch's new one has the words of its old one.
        let copied = || {
            let said = |pr: &PullRequest| {
                [Some(&pr.description), pr.description_raw.as_ref()].contains(&Some(&req.description))
            };
            let on_host = Self::lock_ignoring_poison(&self.entries).values().any(|e| match &e.value {
                Value::Pr(pr) => said(pr),
                Value::List(all) => all.iter().any(said),
                _ => false,
            });
            Ok(if on_host { req.description.clone() } else { String::new() })
        };
        stays_out(&req.description, copied)?;
        let asked = self.opened_with_charts(req, |req| {
            let now = self.now();
            let as_of = super::AsOf::asked();
            let says = |asked: Option<&Asked>| opened(req, asked.map(|a| &a.pr));
            let write = |f: &dyn Forge| f.open_pr(req, ids);
            let asked = self.noted(Action::CreatePr, Changes::New(&req.source_branch), says, write)?;
            self.take_in_created(&asked.pr, now, as_of);
            Ok(asked)
        })?;
        Ok(Asked { pr: self.pr_back(asked.pr), ..asked })
    }

    fn approve(&self, id: u64, head: &str) -> Result<()> {
        self.write(Action::Approve, Changes::Pr(id), |f| f.approve(id, head))
    }

    fn request_changes(&self, id: u64, head: &str) -> Result<()> {
        self.write(Action::RequestChanges, Changes::Pr(id), |f| f.request_changes(id, head))
    }

    fn unapprove(&self, id: u64) -> Result<()> {
        self.write(Action::Approve, Changes::Pr(id), |f| f.unapprove(id))
    }

    fn submit_review(
        &self,
        id: u64,
        review: &super::NewReview,
        landed: &mut dyn FnMut(super::Landed) -> Result<()>,
    ) -> Result<()> {
        let summary = review.summary.unwrap_or_default();
        let mut bodies = review.comments.iter().map(|c| c.body.as_str()).chain([summary]);
        bodies.clone().try_for_each(|t| stays_out(t, nothing))?;
        let charted = |t: &str| !charts::found(t).is_empty() || !charts::names(t).is_empty();
        if self.inner.kind().draws_charts() || !bodies.any(charted) {
            return self.write(Action::Comment, Changes::Pr(id), |f| f.submit_review(id, review, landed));
        }
        let out = |text: &str| -> Result<String> { Ok(self.taken_out(id, text, "")?.0.into_owned()) };
        let comments = review.comments.iter().map(|c| {
            let body = out(&c.body)?;
            Ok(super::NewComment { body, ..c.clone() })
        });
        let comments = comments.collect::<Result<Vec<_>>>()?;
        let summary = review.summary.map(out).transpose()?;
        let sent = super::NewReview { comments: &comments, summary: summary.as_deref(), ..*review };
        // Who asked hears of their own comments, not of what went up for them.
        let mut heard = |part: super::Landed| {
            landed(match part {
                super::Landed::Comment(c) => {
                    let at = comments.iter().position(|o| std::ptr::eq(o, c));
                    super::Landed::Comment(at.and_then(|n| review.comments.get(n)).unwrap_or(c))
                }
                super::Landed::Summary => super::Landed::Summary,
                super::Landed::Verdict => super::Landed::Verdict,
            })
        };
        self.write(Action::Comment, Changes::Pr(id), |f| f.submit_review(id, &sent, &mut heard))
    }

    fn merge(&self, id: u64, req: &MergeRequest) -> Result<MergeAnswer> {
        let says = |took: Option<&MergeAnswer>| merged(format!("#{id}"), "it", took);
        let out = self.noted(Action::Merge, Changes::Landed(id), says, |f| f.merge(id, req))?;
        if out == MergeAnswer::Done {
            self.closed_by_me(id);
        }
        Ok(out)
    }

    fn open_into(&self, branch: &str) -> Result<Vec<u64>> {
        self.host(Action::ReadPrs, |f| f.open_into(branch))
    }

    fn deletes_merged_itself(&self) -> Result<bool> {
        self.host(Action::ReadPrs, |f| f.deletes_merged_itself())
    }

    /// Part of the merge, which is told of already.
    fn delete_merged(&self, id: u64, head: &str) -> Result<()> {
        self.write(Action::Merge, Changes::Pr(id), |f| f.delete_merged(id, head))
    }

    fn schedule_merge(&self, id: u64, req: &MergeRequest) -> Result<bool> {
        self.write(Action::Merge, Changes::Pr(id), |f| f.schedule_merge(id, req))
    }

    fn cancel_auto_merge(&self, id: u64) -> Result<()> {
        self.write(Action::Merge, Changes::Pr(id), |f| f.cancel_auto_merge(id))
    }

    fn decline(&self, id: u64, why: Option<&str>) -> Result<PullRequest> {
        stays_out(why.unwrap_or_default(), nothing)?;
        let says = |_: Option<&PullRequest>| {
            said(
                format!("declined #{id}"),
                "open it again there, or push the branch for a new one where the host cannot",
            )
        };
        self.noted(Action::Decline, Changes::Pr(id), says, |f| f.decline(id, why))
            .inspect(|_| self.closed_by_me(id))
    }

    fn set_build_status(&self, pr: u64, sha: &str, carried: &CarriedBuild) -> Result<()> {
        let says = |_: Option<&()>| {
            said(
                format!("put the result of a build on #{pr}"),
                format!("run the builds of #{pr} again there"),
            )
        };
        self.noted(Action::BuildStatus, Changes::Pr(pr), says, |f| f.set_build_status(pr, sha, carried))
    }

    fn update_pr_destination(&self, id: u64, branch: &str) -> Result<PullRequest> {
        let was = self.last_read(id).map(|pr| pr.destination_branch).filter(|was| was != branch);
        let from = was.as_ref().map(|was| format!(" from {was}")).unwrap_or_default();
        let back = was.unwrap_or_else(|| "the branch it was on".into());
        let says = |_: Option<&PullRequest>| {
            said(
                format!("retargeted #{id}{from} to {branch} on the host"),
                format!("set #{id} to merge into {back} on its page there"),
            )
        };
        self.noted(Action::Retarget, Changes::Pr(id), says, |f| f.update_pr_destination(id, branch))
    }

    fn link_stack(&self, ids: &[u64], base: &str) -> Result<bool> {
        let all = ids.iter().map(|id| format!("#{id}")).collect::<Vec<_>>().join(", ");
        let says = |linked: Option<&bool>| match linked {
            Some(false) => None,
            _ => said(format!("linked {all} as one stack"), "take them out of the stack on its page there"),
        };
        self.noted(Action::Stacks, Changes::Stack, says, |f| f.link_stack(ids, base))
    }

    fn group_of(&self, id: u64) -> Result<Option<super::HostGroup>> {
        self.host(Action::ReadPrs, |f| f.group_of(id))
    }

    fn merge_stack(&self, top: u64, req: &MergeRequest) -> Result<MergeAnswer> {
        let says = |took: Option<&MergeAnswer>| merged(format!("#{top} and what is under it"), "them", took);
        self.noted(Action::Stacks, Changes::All, says, |f| f.merge_stack(top, req))
    }

    fn upload_picture(&self, file: &std::path::Path) -> Result<String> {
        let says = |at: Option<&String>| {
            let by_hand = match at.and_then(|url| self.inner.download_of(url)) {
                Some(name) => format!("delete {name} from the repository's Downloads"),
                None => "delete it there".into(),
            };
            said(format!("uploaded {}", name_of(file)), by_hand)
        };
        let connection = self.connection.as_deref();
        let itself = || matches!(self.files_go(), crate::artifact_files::goes::Goes::Host(_));
        let way = self.inner.file_scope().zip(connection).filter(|_| !itself());
        let Some((scope, connection)) = way else {
            use crate::artifact_files::{Refused, choose_a_place};
            let named = Action::Pictures.applies(self.inner.kind());
            let action = if named { Action::Pictures } else { Action::Comment };
            return self.tell(action, says, |f| f.upload_picture(file)).map_err(|e| {
                match connection.filter(|_| Refused::about_the_file(&e)) {
                    Some(c) => {
                        Refused::new(Refused::kind_of(&e), format!("{e:#}. {}", choose_a_place(c))).into()
                    }
                    None => e,
                }
            });
        };
        refuse_unasked()?;
        Self::telling(says, || {
            super::expiry::through(Some(connection), || Ok(()))?;
            crate::artifact_files::upload(connection, &scope, file, || self.put_download(None, file))
        })
    }

    // recursion: the host it wraps answers these itself, never through a cache;
    // cycle: Cached::takes_pictures, Cached::tries_pictures, Cached::files_go, Forge::tries_pictures, Forge::files_go;
    // deep test: where_files_go_on_the_smallest_stack
    fn takes_pictures(&self) -> bool {
        self.files_go().takes()
    }

    fn tries_pictures(&self) -> bool {
        self.takes_pictures()
    }

    fn ask_where_files_go(&self) {
        self.look_at_the_plan();
    }

    fn files_go(&self) -> crate::artifact_files::goes::Goes {
        let conn = || crate::config::Config::load().ok()?.connection(self.connection.as_deref()?);
        match self.inner.file_scope().filter(|_| !self.inner.takes_pictures()).zip(conn()) {
            Some((scope, conn)) => crate::artifact_files::goes_of(&conn, &scope),
            None => self.inner.files_go(),
        }
    }

    fn has_downloads(&self) -> Result<Option<bool>> {
        refuse_unasked()?;
        let has = super::expiry::through(self.connection.as_deref(), || self.inner.has_downloads())?;
        self.plan_is(has);
        Ok(has)
    }

    fn file_scope(&self) -> Option<crate::artifact_files::Scope> {
        self.inner.file_scope()
    }

    fn attach_file(&self, pr: u64, file: &std::path::Path) -> Result<String> {
        match (self.inner.file_scope(), self.connection.as_deref()) {
            (Some(scope), Some(connection)) if !self.inner.takes_pictures() => {
                let scope = crate::artifact_files::Scope { pr: Some(pr), ..scope };
                crate::artifact_files::attach(connection, &scope, file, || self.put_download(Some(pr), file))
            }
            _ => self.inner.attach_file(pr, file),
        }
    }

    fn attached_files(&self, pr: u64) -> Result<Vec<crate::artifact_files::attached::File>> {
        self.on_adapter(pr, crate::artifact_files::attachments, |f| f.attached_files(pr))
    }

    fn detach_file(&self, pr: u64, name: &str) -> Result<()> {
        self.on_adapter(
            pr,
            |c, scope| crate::artifact_files::detach(c, scope, name),
            |f| f.detach_file(pr, name),
        )
    }

    fn look_for_charts(&self, pr: u64) -> Result<bool> {
        match self.inner.kind().draws_charts() {
            true => Ok(false),
            false => charts::look(self, pr, self.raw_texts(pr)?.iter().map(String::as_str)),
        }
    }
    fn planned_text(&self, text: &str) -> String {
        match self.inner.kind().draws_charts() {
            true => text.to_string(),
            false => charts::planned(text, self.attaches()),
        }
    }

    fn put_attachment(&self, pr: u64, name: &str, bytes: &[u8]) -> Result<()> {
        let there = |c: &str, scope: &crate::artifact_files::Scope| {
            crate::artifact_files::put_attachment(c, scope, name, bytes)
        };
        self.on_adapter(pr, there, |f| f.put_attachment(pr, name, bytes))
    }

    fn read_attachment(&self, pr: u64, name: &str) -> Result<Vec<u8>> {
        let there = |c: &str, scope: &crate::artifact_files::Scope| {
            crate::artifact_files::read_attachment(c, scope, name)
        };
        self.on_adapter(pr, there, |f| f.read_attachment(pr, name))
    }

    fn put_download(&self, pr: Option<u64>, file: &std::path::Path) -> Result<String> {
        let put = self.host(Action::Downloads, |f| f.put_download(pr, file));
        let Err(e) = put else {
            self.plan_is(Some(true));
            return put;
        };
        if super::downloads::not_in_the_plan(&e) {
            self.plan_is(Some(false));
        } else if super::access::read_refusal(&e, Action::Downloads).is_none() {
            return Err(e);
        }
        // What is known now says why, and an artifact's page can still go up as text.
        let why = self.files_go();
        let says = why.not_in_downloads().map_or_else(|| format!("{e:#}"), |why| why.to_string());
        Err(crate::artifact_files::Refused::new(crate::artifact_files::Kind::Unsupported, says).into())
    }

    fn download_of(&self, url: &str) -> Option<String> {
        self.inner.download_of(url)
    }

    fn delete_download(&self, name: &str) -> Result<()> {
        self.host(Action::Downloads, |f| f.delete_download(name))
    }

    fn read_download(&self, url: &str, within: Duration) -> Result<Option<Vec<u8>>> {
        refuse_unasked()?;
        super::expiry::through(self.connection.as_deref(), || self.inner.read_download(url, within))
    }

    fn update_pr_text(&self, id: u64, title: Option<&str>, description: Option<&str>) -> Result<PullRequest> {
        stays_out(description.unwrap_or_default(), || Ok(self.raw_pr(id)?.written().to_string()))?;
        let says = |_: Option<&PullRequest>| {
            said(format!("changed the text of #{id}"), "write it as it was on its page")
        };
        let Some(text) = description.filter(|_| !self.inner.kind().draws_charts()) else {
            let write = |f: &dyn Forge| f.update_pr_text(id, title, description);
            return self.noted(Action::EditText, Changes::Pr(id), says, write).map(|p| self.pr_back(p));
        };
        let before = self.raw_pr(id)?.written().to_string();
        let write = |f: &dyn Forge, text: &str| f.update_pr_text(id, title, Some(text));
        self.with_charts(id, Action::EditText, says, (text, &before), write).map(|p| self.pr_back(p))
    }

    fn unrequest_changes(&self, id: u64) -> Result<()> {
        self.write(Action::RequestChanges, Changes::Pr(id), |f| f.unrequest_changes(id))
    }

    fn set_draft(&self, id: u64, draft: bool) -> Result<PullRequest> {
        let is = if draft { "a draft" } else { "ready for review" };
        let says = |_: Option<&PullRequest>| said(format!("marked #{id} {is}"), "change it back on its page");
        self.noted(Action::Draft, Changes::Pr(id), says, |f| f.set_draft(id, draft))
    }

    fn members(&self) -> Result<Vec<Member>> {
        self.read(Key::Members, Value::members, Value::Members, |f| f.members())
    }

    fn default_reviewers(&self) -> Result<Vec<Member>> {
        self.read(Key::DefaultReviewers, Value::members, Value::Members, |f| f.default_reviewers())
    }

    fn set_reviewers(&self, id: u64, ids: &[&str]) -> Result<Asked> {
        self.noted(Action::Reviewers, Changes::Pr(id), |_| reviewers_of(id), |f| f.set_reviewers(id, ids))
    }

    fn ask(&self, pr: &PullRequest, ids: &[&str]) -> Result<Asked> {
        self.noted(Action::Reviewers, Changes::Pr(pr.id), |_| reviewers_of(pr.id), |f| f.ask(pr, ids))
    }

    fn rerequest_review(&self, id: u64, who: &str) -> Result<()> {
        self.write(Action::Reviewers, Changes::Pr(id), |f| f.rerequest_review(id, who))
    }

    fn native_artifacts(&self) -> bool {
        self.inner.native_artifacts()
    }

    // Read each time a change opens, beside its comments: nothing kept that could hide a new one.
    fn artifacts(&self, id: u64) -> Result<Vec<super::artifacts::Artifact>> {
        self.host(Action::ReadPrs, |f| f.artifacts(id))
    }

    fn put_artifact(&self, id: u64, a: &super::artifacts::NewArtifact) -> Result<super::artifacts::Artifact> {
        match a.kind {
            super::artifacts::Kind::Html => super::artifacts::page_is_whole(&a.body)?,
            super::artifacts::Kind::Markdown => stays_out(&a.body, nothing)?,
        }
        self.write(Action::Comment, Changes::Pr(id), |f| f.put_artifact(id, a))
    }

    fn delete_artifact(&self, id: u64, name: &str) -> Result<()> {
        self.write(Action::Comment, Changes::Pr(id), |f| f.delete_artifact(id, name))
    }

    fn update_comment(&self, id: u64, comment: u64, body: &str) -> Result<Comment> {
        stays_out(body, || {
            let was = self.raw_comments(id)?.into_iter().find(|c| c.id == comment);
            Ok(was.map(|c| c.body_raw.unwrap_or(c.body)).unwrap_or_default())
        })?;
        let before = self.comment_before(id, comment)?;
        self.with_charts(
            id,
            Action::Comment,
            |_| None,
            (body, &before),
            |f, body| f.update_comment(id, comment, body),
        )
        .map(|c| self.comment_back(c))
    }

    fn delete_comment(&self, id: u64, comment: u64) -> Result<()> {
        let before = self.comment_before(id, comment)?;
        self.with_charts(id, Action::Comment, |_| None, ("", &before), |f, _| f.delete_comment(id, comment))
    }

    fn resolve_comment(&self, id: u64, comment: u64, resolved: bool) -> Result<()> {
        self.write(Action::Comment, Changes::Pr(id), |f| f.resolve_comment(id, comment, resolved))
    }
}

#[cfg(test)]
mod tests {
    use crate::forge::fake::opens;
    use std::sync::atomic::Ordering;

    use super::*;
    use crate::forge::fake::FakeForge;
    use std::sync::atomic::AtomicU64;

    fn pr(source: &str) -> CreatePr {
        opens(source, "main")
    }

    fn at(repo: &str) -> RepoRef {
        RepoRef { provider: None, workspace: "acme".into(), repo: repo.into() }
    }

    #[test]
    fn what_a_stack_operation_tells_the_host_is_noted_for_undo() {
        let methods = |text: &'static str, of: &str| {
            let it = text.split_once(&format!("\n{of} {{")).unwrap().1.split_once("\n}\n").unwrap().0;
            let all = it.split("\n    fn ").skip(1);
            all.map(|f| (f.split(['(', '<']).next().unwrap(), f)).collect::<Vec<_>>()
        };
        let here = methods(include_str!("cache.rs"), "impl Forge for Cached");
        for (name, _) in methods(include_str!("mod.rs"), "pub trait Forge: Send + Sync") {
            assert!(here.iter().any(|(it, _)| *it == name), "{name} would not be asked through the cache");
        }
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let stack = std::fs::read_dir(src.join("stack")).unwrap().map(|e| e.unwrap().path());
        let files = stack.filter(|f| f.is_file()).chain([src.join("review/kept_files.rs")]);
        let code: String = files.map(|f| std::fs::read_to_string(f).unwrap()).collect();
        for (name, _) in here.iter().filter(|(_, f)| f.contains("self.write(")) {
            assert!(!code.contains(&format!("forge.{name}(")), "{name} goes through `noted`, not `write`");
        }
    }

    #[test]
    fn what_was_asked_before_a_write_is_not_kept_after_it() {
        type Write = (&'static str, fn(&Cached));
        let written: [Write; 5] = [
            ("a write to it", |c| c.approve(1, "abc").unwrap_or_default()),
            ("a push", |c| c.pushed(1)),
            ("a refresh", |c| c.invalidate_cache()),
            ("a new pull request", |c| c.forget_new("a")),
            ("a person's edit", |c| c.invalidate_pr(1)),
        ];
        for (what, write) in written {
            let cached = Cached::new(Arc::new(FakeForge::seeded(ProviderKind::Bitbucket)));
            let rules = cached
                .read(Key::Rules(1), Value::rules, Value::Rules, |_| {
                    write(&cached);
                    Ok(None)
                })
                .unwrap();
            assert_eq!(rules, None);
            assert!(cached.get(&Key::Rules(1)).is_none(), "{what}: rules");
            let list = cached
                .read(Key::List, Value::list, Value::List, |f| {
                    let list = f.list_open_prs();
                    write(&cached);
                    list
                })
                .unwrap();
            assert!(!list.is_empty());
            assert!(cached.get(&Key::List).is_none(), "{what}: the list");
        }
    }

    /// What was kept is asked for again, and what is on its way is not.
    #[test]
    fn what_is_asked_anew_is_asked_once() {
        for id in [Some(1), None] {
            let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
            fake.create_pr(&pr("a")).unwrap();
            let cached = Cached::new(fake.clone());
            let read = || {
                cached.builds(1).unwrap();
                cached.comments(1).unwrap();
            };
            read();
            cached.asked_anew(id);
            read();
            assert_eq!(["builds", "comments"].map(|call| fake.calls(call)), [2; 2], "{id:?}");
            cached.asked_anew(id);
            let held = fake.hold_next("builds");
            std::thread::scope(|s| {
                crate::work::spawn_scoped(s, "cache", || cached.builds(1).unwrap());
                held.came();
                cached.asked_anew(id);
                crate::work::spawn_scoped(s, "cache", || cached.builds(1).unwrap());
                drop(held);
            });
            assert_eq!(fake.calls("builds"), 4, "{id:?}: the one on its way was asked for before");
        }
    }

    #[test]
    fn reads_are_served_from_cache_until_a_write() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        let cached = Cached::new(fake.clone());

        assert_eq!(cached.list_open_prs().unwrap().len(), 1);
        assert_eq!(cached.list_open_prs().unwrap().len(), 1);
        assert_eq!(fake.calls("list_open_prs"), 1);

        cached.builds(1).unwrap();
        cached.builds(1).unwrap();
        assert_eq!(fake.calls("builds"), 1);

        cached.approve(1, "abc").unwrap();
        cached.list_open_prs().unwrap();
        assert_eq!(fake.calls("list_open_prs"), 1);
        assert_eq!(fake.calls("prs_updated_since"), 1);

        cached.invalidate_cache();
        cached.list_open_prs().unwrap();
        assert_eq!(fake.calls("list_open_prs"), 2);
    }

    #[test]
    fn a_created_pull_request_is_not_asked_for_again_until_it_is_pushed() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        let cached = Cached::new(fake.clone());
        let made = cached.create_pr(&pr("a")).unwrap();
        cached.get_pr(made.id).unwrap();
        cached.comments(made.id).unwrap();
        assert_eq!(fake.calls("get_pr"), 0);
        assert_eq!(fake.calls("comments"), 0);

        cached.pushed(made.id);
        cached.get_pr(made.id).unwrap();
        cached.comments(made.id).unwrap();
        assert_eq!(fake.calls("get_pr"), 1);
        assert_eq!(fake.calls("comments"), 1);
    }

    #[test]
    fn comments_read_on_the_smallest_stack() {
        let cached = Cached::new(Arc::new(FakeForge::new(ProviderKind::Bitbucket)));
        let id = cached.create_pr(&pr("a")).unwrap().id;
        cached.comment(Posting::for_a_test(), id, "Why?", &CommentOn::Change).unwrap();
        let read = crate::work::on_smallest_stack(|| cached.comments(id).unwrap());
        assert_eq!(read.len(), 1);
    }

    #[test]
    fn where_files_go_on_the_smallest_stack() {
        let cached = Cached::new(Arc::new(FakeForge::new(ProviderKind::GitLab)));
        let said = crate::work::on_smallest_stack(|| (cached.takes_pictures(), cached.tries_pictures()));
        assert_eq!(said, (true, true));
    }

    #[test]
    fn a_written_one_that_cannot_be_read_by_itself_has_the_list_read_in_full() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        let cached = Cached::new(fake.clone());
        cached.list_open_prs().unwrap();
        cached.invalidate_pr(2);
        let list = crate::work::on_smallest_stack(|| cached.list_open_prs().unwrap());
        cached.list_open_prs().unwrap();
        let asked = || ["prs_updated_since", "get_pr", "list_open_prs"].map(|what| fake.calls(what));
        assert_eq!((list.len(), asked()), (1, [1, 1, 2]));
        // It costs that once, and the next write one question as before.
        for n in 2..4 {
            cached.invalidate_pr(1);
            cached.list_open_prs().unwrap();
            assert_eq!(asked(), [n, 1, 2]);
        }
    }

    #[test]
    fn a_page_out_of_date_is_caught_up_not_read_again_when_nothing_moved() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        let cached = Cached::new(fake.clone());
        cached.list_open_prs().unwrap();
        cached.get_pr(1).unwrap();
        cached.comments(1).unwrap();
        age(&cached, 60);
        cached.get_pr(1).unwrap();
        cached.comments(1).unwrap();
        assert_eq!(fake.calls("prs_updated_since"), 1);
        assert_eq!(fake.calls("get_pr"), 1);
        assert_eq!(fake.calls("comments"), 1);
    }

    #[test]
    fn a_refused_token_stops_every_call_on_the_connection() {
        use crate::forge::{ErrorKind, expiry};
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        let one = Cached::new(fake.clone())
            .with_backoff(Duration::ZERO)
            .for_connection("cache-expiry".into(), &at("app"));
        let other = Cached::new(fake.clone()).for_connection("cache-expiry".into(), &at("app"));
        fake.refuse_next("list_open_prs", 1, "401 token expired");

        let e = one.list_open_prs().unwrap_err();
        assert_eq!(ErrorKind::of(&e), ErrorKind::Auth);
        assert!(expiry::expired("cache-expiry").is_some());
        for e in [
            one.list_open_prs().unwrap_err(),
            other.get_pr(1).unwrap_err(),
            other.approve(1, "abc").unwrap_err(),
            other.prs_for_branches(&["a"]).unwrap_err(),
        ] {
            assert_eq!(ErrorKind::of(&e), ErrorKind::Auth, "{e:#}");
        }
        assert_eq!(fake.calls("list_open_prs"), 1);
        assert_eq!(fake.calls("get_pr") + fake.calls("approve"), 0, "nothing reached the host");

        expiry::clear("cache-expiry");
        assert_eq!(other.list_open_prs().unwrap().len(), 1);
    }

    #[test]
    fn what_a_merge_reads_heeds_a_refused_token_too() {
        use crate::forge::expiry;
        let fake = Arc::new(FakeForge::new(ProviderKind::GitHub));
        fake.create_pr(&pr("a")).unwrap();
        let cached = Cached::new(fake.clone())
            .with_backoff(Duration::ZERO)
            .for_connection("cache-merge-reads".into(), &at("app"));
        cached.group_of(1).unwrap();
        cached.open_into("a").unwrap();
        fake.refuse_next("group_of", 1, "401 token expired");
        cached.group_of(1).unwrap_err();
        assert!(expiry::expired("cache-merge-reads").is_some(), "its answer is remembered");
        for e in [cached.group_of(1).map(drop), cached.open_into("a").map(drop)] {
            assert_eq!(crate::forge::ErrorKind::of(&e.unwrap_err()), crate::forge::ErrorKind::Auth);
        }
        expiry::clear("cache-merge-reads");
    }

    #[test]
    fn a_refused_action_is_refused_in_its_own_repository() {
        use crate::forge::access::blocked;
        let (c, bb) = ("cache-refusal", ProviderKind::Bitbucket);
        let fake = Arc::new(FakeForge::new(bb));
        fake.create_pr(&pr("a")).unwrap();
        let app = Cached::new(fake.clone()).for_connection(c.into(), &at("app"));
        let api = Cached::new(fake.clone()).for_connection(c.into(), &at("api"));
        let off = |repo| blocked(bb, c, Some(repo), Action::Approve).is_some();
        fake.refuse_next("approve", 1, "403 no");

        app.approve(1, "abc").unwrap_err();
        assert!(off("acme/app") && !off("acme/api"));
        api.approve(1, "abc").unwrap();
        assert!(off("acme/app"));
        app.approve(1, "abc").unwrap();
        assert!(!off("acme/app"));
    }

    #[test]
    fn a_refused_merge_that_says_nothing_of_the_token_leaves_merge_live() {
        use crate::forge::access::{self, blocked};
        let (c, bb) = ("cache-branch", ProviderKind::Bitbucket);
        let fake = Arc::new(FakeForge::new(bb));
        let (main, develop) = (fake.open_as("Ann", "a", "main"), fake.open_as("Ann", "b", "develop"));
        let app = Cached::new(fake.clone()).for_connection(c.into(), &at("app"));
        fake.refuse_next("merge", 1, "403 requires write access to the destination branch");
        let e = app.merge(main, &MergeRequest::default()).unwrap_err();
        assert!(format!("{e:#}").contains("write access") && !ErrorKind::of(&e).is_credentials(), "{e:#}");
        assert_eq!(blocked(bb, c, Some("acme/app"), Action::Merge), None);
        assert!(access::of(c).refusals.is_empty() && access::of(c).wanted.is_empty());
        app.merge(develop, &MergeRequest::default()).unwrap();
    }

    #[test]
    fn a_failure_is_not_cached_as_an_answer_and_is_not_asked_again_at_once() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        let cached = Cached::new(fake.clone());
        fake.fail_next("list_open_prs", 1, "the host is down");

        let err = cached.list_open_prs().expect_err("the host said no");
        assert!(format!("{err:#}").contains("the host is down"));
        let again = cached.list_open_prs().expect_err("answered from memory, not asked again");
        assert!(format!("{again:#}").contains("not asked again"), "{again:#}");
        assert_eq!(fake.calls("list_open_prs"), 1, "one request, not one per trigger");

        cached.invalidate_cache();
        assert_eq!(cached.list_open_prs().unwrap().len(), 1);
        assert_eq!(fake.calls("list_open_prs"), 2);

        cached.invalidate_cache();
        fake.refuse_next("list_open_prs", 1, "401 no");
        let kinds = [0, 1].map(|_| ErrorKind::of(&cached.list_open_prs().unwrap_err()));
        assert_eq!((kinds, fake.calls("list_open_prs")), ([ErrorKind::Auth; 2], 3));

        let cached = Cached::new(fake.clone()).with_backoff(Duration::ZERO);
        fake.fail_next("list_open_prs", 1, "still down");
        cached.list_open_prs().expect_err("down");
        assert_eq!(cached.list_open_prs().unwrap().len(), 1, "the success after a failure is served");
    }

    #[test]
    fn a_failed_question_about_branches_is_not_asked_again_at_once() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        let (cached, clock) = timed(&fake);
        fake.fail_next("prs_for_branches", 1, "the host is down");
        cached.prs_for_branches(&["a", "b"]).unwrap_err();
        for again in
            [cached.prs_for_branches(&["b", "c"]).unwrap_err(), cached.pr_for_branch("a").unwrap_err()]
        {
            assert!(format!("{again:#}").contains("the host is down (not asked again"), "{again:#}");
        }
        assert_eq!((fake.calls("prs_for_branches"), fake.calls("pr_for_branch")), (1, 0));

        cached.prs_for_branches(&["c"]).expect("nobody asked about it before");
        clock.fetch_add(BACKOFF.as_secs(), Ordering::SeqCst);
        assert_eq!(cached.prs_for_branches(&["a", "b"]).unwrap().len(), 1);
    }

    #[test]
    fn branches_nobody_could_ask_about_are_asked_about_once_the_token_is_right() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        let cached = Cached::new(fake.clone()).for_connection("cache-branches".into(), &at("app"));
        fake.refuse_next("list_open_prs", 1, "401 token expired");
        cached.list_open_prs().unwrap_err();
        let e = cached.prs_for_branches(&["a", "b"]).unwrap_err();
        assert!(e.is::<crate::forge::expiry::Expired>(), "{e:#}");
        crate::forge::expiry::clear("cache-branches");
        cached.prs_for_branches(&["a", "b"]).expect("it was never sent");
    }

    fn age(cached: &Cached, secs: u64) {
        for e in Cached::lock_ignoring_poison(&cached.entries).map.values_mut() {
            e.vouched_at -= secs;
            e.given_at -= secs;
        }
    }

    fn timed(fake: &Arc<FakeForge>) -> (Cached, Arc<AtomicU64>) {
        let clock = Arc::new(AtomicU64::new(10_000));
        let read = clock.clone();
        (Cached::new(fake.clone()).with_clock(move || read.load(Ordering::SeqCst)), clock)
    }

    #[test]
    fn a_page_served_from_memory_is_dated_before_the_list_read_after_it() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        let (cached, clock) = timed(&fake);
        cached.get_pr(1).unwrap();
        fake.approve(1, "abc").unwrap();
        clock.store(10_010, Ordering::SeqCst);
        let row = cached.list_open_prs().unwrap().remove(0);
        clock.store(10_015, Ordering::SeqCst);
        let mut page = cached.get_pr(1).unwrap();
        assert_eq!(fake.calls("get_pr"), 1, "the page came from memory");
        assert!(row.as_of.is_after(page.as_of), "the page was asked for first");
        assert_eq!((page.approvals, row.approvals), (0, 1));
        let mut store = crate::forge::PrStore::default();
        store.land(&row);
        assert!(!store.land(&page), "the page asked first moves nothing");
        store.show(&mut page);
        assert_eq!(page.approvals, 1);
    }

    #[test]
    fn a_page_read_before_the_list_is_caught_up_with_it() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        let (cached, clock) = timed(&fake);
        cached.get_pr(1).unwrap();
        clock.store(10_300, Ordering::SeqCst);
        cached.list_open_prs().unwrap();
        for now in [10_331, 10_599] {
            clock.store(now, Ordering::SeqCst);
            cached.get_pr(1).unwrap();
        }
        assert_eq!((fake.calls("get_pr"), fake.calls("prs_updated_since")), (1, 2));
        clock.store(10_600, Ordering::SeqCst);
        cached.get_pr(1).unwrap();
        assert_eq!(fake.calls("get_pr"), 2, "vouched for a second ago, and given ten minutes ago");
    }

    /// After a write the comments are often asked for ahead of their pull request. They had no date then, so the
    /// next catch-up said the host had moved it: its page was read again, and its merge answer was old.
    #[test]
    fn my_own_write_is_not_told_as_the_hosts_whichever_is_read_first_after_it() {
        for comments_first in [true, false] {
            let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
            let id = fake.open_as("ann", "feat", "main");
            let cached = Cached::new(fake.clone());
            cached.list_open_prs().unwrap();
            cached.get_pr(id).unwrap();
            cached.approve(id, "abc").unwrap();
            fake.moved_at(id, "2026-01-02T00:00:00+00:00");
            let comments = || cached.comments(id).unwrap();
            if comments_first {
                comments();
            }
            cached.get_pr(id).unwrap();
            comments();
            let (old, asked) = (cached.rules_old_since(id), fake.calls("get_pr"));
            cached.list_open_prs().unwrap();
            assert_eq!(fake.calls("prs_updated_since"), 1, "the list was caught up");
            assert_eq!(cached.take_changed(), Vec::<u64>::new(), "comments first: {comments_first}");
            assert!(!cached.rules_old_since(id).is_after(old), "the merge answer stands");
            assert_eq!(asked, 2, "once before the write and once after it");
        }
    }

    /// A push is mine as an approval is. A teammate's in the same moment is in what is read after mine, or it is told.
    #[test]
    fn my_own_push_is_not_told_as_the_hosts_and_a_teammates_never_goes_unseen() {
        for (comments_first, theirs_first) in [(true, true), (true, false), (false, true), (false, false)] {
            let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
            let id = fake.open_as("me", "feat", "main");
            let cached = Cached::new(fake.clone());
            let page = || {
                if comments_first {
                    cached.comments(id).unwrap();
                }
                let pr = cached.get_pr(id).unwrap();
                cached.comments(id).unwrap();
                pr.source_commit
            };
            let theirs = |at: &str| {
                fake.set_source_commit("feat", "theirs");
                fake.moved_at(id, at);
            };
            cached.list_open_prs().unwrap();
            page();
            fake.set_source_commit("feat", "mine");
            fake.moved_at(id, "2026-01-02T00:00:00+00:00");
            cached.pushed(id);
            if theirs_first {
                theirs("2026-01-02T00:00:00+00:00");
            }
            let head = page();
            cached.list_open_prs().unwrap();
            assert_eq!(fake.calls("prs_updated_since"), 1, "the list was caught up");
            assert_eq!(cached.take_changed(), Vec::<u64>::new(), "{comments_first} {theirs_first}");
            if theirs_first {
                assert_eq!(head.as_deref(), Some("theirs"), "the page has it");
                continue;
            }
            theirs("2026-01-02T00:00:01+00:00");
            cached.forget_new("another");
            cached.list_open_prs().unwrap();
            assert_eq!(cached.take_changed(), [id], "told, as the page was read before it");
        }
    }

    /// After a push the window asks for the page and the list at once, and the list may be told of the push first.
    /// The page being read has it. What it has not, or could not say, is told as ever.
    #[test]
    fn my_own_push_is_not_told_while_its_page_is_being_read() {
        #[derive(Debug, Clone, Copy, PartialEq)]
        enum Meanwhile {
            Nothing,
            /// The page's answer is from before a teammate's change that the list has.
            Older,
            Fails,
            /// The answer is from before one more write of mine.
            Writes,
        }
        for meanwhile in [Meanwhile::Nothing, Meanwhile::Older, Meanwhile::Fails, Meanwhile::Writes] {
            let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
            let id = fake.open_as("me", "feat", "main");
            let cached = Arc::new(Cached::new(fake.clone()));
            cached.list_open_prs().unwrap();
            cached.get_pr(id).unwrap();
            fake.moved_at(id, "2026-01-02T00:00:00+00:00");
            cached.pushed(id);
            let ((came, asked), (go, goes)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
            fake.before_next("get_pr", 1, move || {
                came.send(()).unwrap();
                goes.recv().unwrap();
            });
            if meanwhile == Meanwhile::Fails {
                fake.fail_next("get_pr", 1, "the host is away");
            }
            let page = crate::work::spawn("page", {
                let cached = cached.clone();
                move || {
                    cached.page_asked(id);
                    let pr = cached.get_pr(id).ok();
                    cached.page_read(id, pr.as_ref());
                    pr.is_some()
                }
            });
            asked.recv().unwrap();
            cached.list_open_prs().unwrap();
            assert_eq!(fake.calls("prs_updated_since"), 1, "the list was caught up");
            let first = cached.take_changed();
            match meanwhile {
                Meanwhile::Nothing | Meanwhile::Fails => {}
                Meanwhile::Older => fake.moved_at(id, "2026-01-01T00:00:00+00:00"),
                Meanwhile::Writes => cached.pushed(id),
            }
            go.send(()).unwrap();
            let read = page.join().unwrap();
            assert_eq!(read, meanwhile != Meanwhile::Fails, "{meanwhile:?}");
            let told = if meanwhile == Meanwhile::Nothing { vec![] } else { vec![id] };
            assert_eq!((first, cached.take_changed()), (vec![], told), "{meanwhile:?}");
            if meanwhile == Meanwhile::Older {
                let asked = fake.calls("get_pr");
                cached.get_pr(id).unwrap();
                assert_eq!(fake.calls("get_pr"), asked + 1, "what is told is asked for again");
            }
        }
    }

    /// The merge rules ask again too, and what they read never reaches the page.
    #[test]
    fn a_teammates_change_is_told_while_something_else_reads_the_pull_request() {
        for after_push in [false, true] {
            let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
            let id = fake.open_as("me", "feat", "main");
            let cached = Arc::new(Cached::new(fake.clone()));
            cached.list_open_prs().unwrap();
            if after_push {
                cached.pushed(id);
            }
            cached.get_pr(id).unwrap();
            cached.invalidate_pr(id);
            fake.before_next("get_pr", 1, {
                let (cached, fake) = (cached.clone(), fake.clone());
                move || {
                    fake.moved_at(id, "2026-01-02T00:00:00+00:00");
                    cached.list_open_prs().unwrap();
                }
            });
            cached.get_pr(id).unwrap();
            assert_eq!(cached.take_changed(), [id], "after a push: {after_push}");
        }
    }

    /// The merge rules read the pull request too, and no page has what they read.
    #[test]
    fn a_teammates_comment_is_told_where_the_merge_rules_read_its_pull_request_first() {
        // Since the page was read: a moment, long enough for the list, and past the time anything is kept for.
        for waited in [1, 31, 601] {
            let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
            fake.create_pr(&pr("a")).unwrap();
            let (cached, clock) = timed(&fake);
            cached.list_open_prs().unwrap();
            cached.get_pr(1).unwrap();
            cached.comments(1).unwrap();
            for now in (10_031..=10_000 + waited).step_by(31) {
                clock.store(now, Ordering::SeqCst);
                cached.list_open_prs().unwrap();
                assert_eq!(cached.take_changed(), Vec::<u64>::new());
            }
            fake.moved_at(1, "2026-01-02T00:00:00+00:00");
            cached.invalidate_pr(1);
            cached.get_pr(1).unwrap();
            let asked = || ["prs_updated_since", "get_pr", "comments"].map(|call| fake.calls(call));
            let [lists, prs, comments] = asked();
            let mut told = Vec::new();
            // Where the list is ten minutes old the first of these is a full read, which tells too.
            for more in [31, 62, 93] {
                clock.store(10_000 + waited + more, Ordering::SeqCst);
                cached.list_open_prs().unwrap();
                told.extend(cached.take_changed());
            }
            assert_eq!(told, [1], "{waited} s after the page was read, and once");
            let full = usize::from(waited == 601);
            assert_eq!(asked(), [lists + 3 - full, prs, comments], "to tell it asks for nothing more");
        }
    }

    /// After a write of mine that no page read follows, and after a page read that failed.
    #[test]
    fn a_teammates_comment_is_told_wherever_the_page_was_not_read_again() {
        for mine in [true, false] {
            let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
            fake.create_pr(&pr("a")).unwrap();
            let (cached, clock) = timed(&fake);
            cached.list_open_prs().unwrap();
            cached.get_pr(1).unwrap();
            cached.comments(1).unwrap();
            if mine {
                cached.approve(1, "abc").unwrap();
                cached.get_pr(1).unwrap();
                cached.list_open_prs().unwrap();
                assert_eq!(cached.take_changed(), Vec::<u64>::new(), "my own is not told");
            }
            fake.moved_at(1, "2099-01-02T00:00:00+00:00");
            cached.invalidate_pr(1);
            cached.get_pr(1).unwrap();
            if !mine {
                fake.fail_next("comments", 1, "no answer");
                cached.comments(1).unwrap_err();
            }
            clock.store(10_031, Ordering::SeqCst);
            cached.list_open_prs().unwrap();
            assert_eq!(cached.take_changed(), [1], "after a write of mine: {mine}");
        }
    }

    /// The list was read first and dates them. A comment that came between the two is told, and only once.
    #[test]
    fn comments_read_before_their_pull_request_are_read_again_only_where_one_came_between() {
        for between in [false, true] {
            let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
            fake.create_pr(&pr("a")).unwrap();
            let (cached, clock) = timed(&fake);
            cached.list_open_prs().unwrap();
            cached.comments(1).unwrap();
            if between {
                fake.moved_at(1, "2026-01-02T00:00:00+00:00");
            }
            cached.get_pr(1).unwrap();
            let (told, reads) = if between { (vec![1], 2) } else { (vec![], 1) };
            for (now, told) in [(10_031, told), (10_062, vec![])] {
                clock.store(now, Ordering::SeqCst);
                cached.list_open_prs().unwrap();
                assert_eq!(cached.take_changed(), told);
                cached.comments(1).unwrap();
                assert_eq!((fake.calls("get_pr"), fake.calls("comments")), (1, reads));
            }
        }
    }

    /// The list told of my write at once, and the page is read again for it. That is the end of it.
    #[test]
    fn my_own_write_is_told_once_where_the_list_is_read_first_after_it() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        let (cached, clock) = timed(&fake);
        cached.list_open_prs().unwrap();
        cached.get_pr(1).unwrap();
        cached.approve(1, "abc").unwrap();
        fake.moved_at(1, "2026-01-02T00:00:00+00:00");
        for (now, told) in [(10_001, vec![1]), (10_032, vec![]), (10_063, vec![])] {
            clock.store(now, Ordering::SeqCst);
            cached.list_open_prs().unwrap();
            assert_eq!(cached.take_changed(), told, "at {now}");
            cached.comments(1).unwrap();
            cached.get_pr(1).unwrap();
        }
    }

    /// A command that posts holds no list, so nothing would ever look at the date.
    #[test]
    fn comments_alone_cost_one_request() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        let cached = Cached::new(fake.clone());
        cached.approve(1, "abc").unwrap();
        cached.comments(1).unwrap();
        assert_eq!((fake.calls("get_pr"), fake.calls("comments")), (0, 1));
    }

    #[test]
    fn an_answer_from_a_clock_set_back_since_is_asked_for_again() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        let (cached, clock) = timed(&fake);
        cached.list_open_prs().unwrap();
        cached.get_pr(1).unwrap();
        clock.store(9_000, Ordering::SeqCst);
        cached.get_pr(1).unwrap();
        cached.list_open_prs().unwrap();
        assert_eq!((fake.calls("get_pr"), fake.calls("list_open_prs")), (2, 2));
        assert_eq!(fake.calls("prs_updated_since"), 0);
    }

    #[test]
    fn a_stale_list_catches_up_in_one_request() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        let cached = Cached::new(fake.clone());
        assert_eq!(cached.list_open_prs().unwrap().len(), 1);
        assert!(cached.prs_for_branches(&["b", "c"]).unwrap().is_empty());
        assert_eq!(fake.calls("prs_for_branches"), 1);

        fake.create_pr(&pr("b")).unwrap();
        age(&cached, 60);
        assert_eq!(cached.list_open_prs().unwrap().len(), 2, "the new pull request came with the catch-up");
        let found = cached.prs_for_branches(&["b", "c"]).unwrap();
        assert!(found.contains_key("b"), "the branch answer was brought up to date too");
        assert_eq!(fake.calls("prs_updated_since"), 1);
        assert_eq!(fake.calls("list_open_prs"), 1, "no second full read");
        assert_eq!(fake.calls("prs_for_branches"), 1, "no second branch query");

        age(&cached, FULL_EVERY.as_secs());
        cached.list_open_prs().unwrap();
        assert_eq!(fake.calls("list_open_prs"), 2);
        assert_eq!(fake.calls("prs_updated_since"), 1);
    }

    #[test]
    fn a_catch_up_moves_what_closed() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        let cached = Cached::new(fake.clone());
        cached.list_open_prs().unwrap();
        cached.prs_for_branches(&["a"]).unwrap();
        fake.merge(1, &MergeRequest::default()).unwrap();
        age(&cached, 60);
        assert!(cached.list_open_prs().unwrap().is_empty());
        let a = cached.prs_for_branches(&["a"]).unwrap();
        assert_eq!(a["a"].state, PrState::Merged);
        assert_eq!(fake.calls("prs_for_branches"), 0, "the catch-up's row says as much");
    }

    #[test]
    fn a_merge_the_host_has_not_finished_is_not_merged() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        let cached = Cached::new(fake.clone());
        fake.refuse_next("merge", 1, "unfinished");
        let said = cached.merge(1, &MergeRequest::default()).unwrap();
        assert!(
            matches!(&said, MergeAnswer::Later(says) if says.contains("has not merged it yet")),
            "{said:?}"
        );
        assert_eq!(cached.get_pr(1).unwrap().state, PrState::Open, "taken is not merged");
    }

    #[test]
    fn a_whole_list_is_read_again_rather_than_caught_up_with_rows_that_say_less() {
        let fake = Arc::new(FakeForge::new(ProviderKind::GitLab));
        for branch in ["a", "b"] {
            fake.create_pr(&pr(branch)).unwrap();
        }
        let rows = fake.list_open_prs().unwrap();
        let poor = PullRequest { partial: true, ..rows[0].clone() };
        let laid = |list: &[PullRequest], changed: &PullRequest| {
            let mut entries = HashMap::from([(Key::List, Entry::new(10, None, Value::List(list.to_vec())))]);
            Cached::apply(&mut entries, std::slice::from_ref(changed), 10, 20);
            entries.contains_key(&Key::List)
        };
        assert!(laid(&rows, &rows[0]));
        assert!(!laid(&rows, &poor));
        assert!(laid(&[poor.clone(), rows[1].clone()], &poor));
    }

    #[test]
    fn a_branch_is_asked_about_beside_the_list_only_where_rows_say_less() {
        for (partial, asked) in [(false, 0), (true, 1)] {
            let fake = Arc::new(FakeForge::new(ProviderKind::GitHub));
            fake.create_pr(&pr("a")).unwrap();
            let cached = Cached::new(fake.clone());
            let mut rows = fake.list_open_prs().unwrap();
            rows.iter_mut().for_each(|p| p.partial = partial);
            let list = cached.read(Key::List, Value::list, Value::List, |_| Ok(rows)).unwrap();
            assert_eq!(list.len(), 1);
            for _ in 0..2 {
                assert!(!cached.prs_for_branches(&["a"]).unwrap()["a"].partial);
            }
            assert_eq!(fake.calls("prs_for_branches"), asked);
        }
    }

    #[test]
    fn a_lenient_read_takes_an_older_answer() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        let cached = Cached::new(fake.clone());
        cached.get_pr(1).unwrap();
        age(&cached, 120);
        lenient(Duration::from_secs(600), || cached.get_pr(1).unwrap());
        assert_eq!(fake.calls("get_pr"), 1, "served from memory");
        cached.get_pr(1).unwrap();
        assert_eq!(fake.calls("get_pr"), 2, "outside, its own window stands");
    }

    /// However old it is, what was heard is given, and what was not is no failure that a read just after meets.
    #[test]
    fn a_read_that_may_not_ask_takes_what_was_heard() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        let cached = Cached::new(fake.clone());
        cached.list_open_prs().unwrap();
        cached.create_pr(&pr("b")).unwrap();
        age(&cached, 24 * 3600);
        let before = fake.calls_in_all();
        unasked(|| {
            assert!(cached.list_open_prs().unwrap().iter().any(|p| p.source_branch == "a"));
            assert!(cached.pr_for_branch("a").unwrap().is_some());
            assert!(cached.pr_for_branch("new").unwrap().is_none());
            assert_eq!(cached.prs_for_branches(&["a", "new"]).unwrap().len(), 1);
            assert!(cached.comments(1).is_err() && cached.approve(1, "abc").is_err());
            assert!(cached.shared_branches().is_err() && cached.prs_updated_since(0).is_err());
            let there = as_here(|| assert!(cached.builds(1).is_err()));
            std::thread::scope(|s| crate::work::spawn_scoped(s, "state", there).join().unwrap());
        });
        assert_eq!(fake.calls_in_all(), before, "nothing was asked");
        cached.comments(1).unwrap();
        assert!(cached.pr_for_branch("new").unwrap().is_none());
        assert!(fake.calls_in_all() > before, "and just after it is asked again");

        let rows = || unasked(|| cached.list_open_prs().map(|rows| rows.len()).ok());
        let had = rows();
        assert!(had.is_some());
        (0..2).for_each(|_| cached.asked_anew(None));
        assert_eq!(rows(), had, "asked anew, and the answer is on its way");
        assert!(cached.get(&Key::List).is_none(), "whoever may ask does");
        cached.approve(1, "abc").unwrap();
        assert_eq!(rows(), None, "from before a write");
    }

    #[test]
    fn entries_expire() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        let cached = Cached::with_ttl(fake.clone(), Duration::ZERO);
        cached.list_open_prs().unwrap();
        cached.list_open_prs().unwrap();
        assert_eq!(fake.calls("list_open_prs"), 2);
    }

    #[test]
    fn a_write_to_one_pull_request_leaves_the_others_warm() {
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        fake.create_pr(&pr("a")).unwrap();
        fake.create_pr(&pr("b")).unwrap();
        let cached = Cached::new(fake.clone());
        cached.get_pr(1).unwrap();
        cached.get_pr(2).unwrap();
        cached.comments(2).unwrap();
        assert_eq!((fake.calls("get_pr"), fake.calls("comments")), (2, 1));

        cached.approve(1, "abc").unwrap();
        cached.get_pr(1).unwrap();
        cached.get_pr(2).unwrap();
        cached.comments(2).unwrap();
        assert_eq!((fake.calls("get_pr"), fake.calls("comments")), (3, 1));
    }

    #[test]
    fn one_call_serves_every_caller_that_wanted_the_same_key() {
        let fake = Arc::new(FakeForge::seeded(ProviderKind::Bitbucket));
        let cached = Cached::new(fake.clone());
        let before = fake.calls("get_pr");
        let hold = fake.hold_next("get_pr");
        std::thread::scope(|s| {
            let ask = || crate::work::spawn_scoped(s, "cache", || cached.get_pr(1).unwrap().id);
            let (first, second) = (ask(), ask());
            hold.came();
            drop(hold);
            assert_eq!(first.join().unwrap(), second.join().unwrap());
        });
        assert_eq!(fake.calls("get_pr"), before + 1);
    }

    #[test]
    fn a_finished_run_is_asked_about_far_less_often_than_a_running_one() {
        let build = |state| Build::new("pipeline", state);
        let cached = Cached::new(Arc::new(FakeForge::new(ProviderKind::Bitbucket)));
        let running = Value::Builds(vec![build(BuildState::Passed), build(BuildState::Running)]);
        let done = Value::Builds(vec![build(BuildState::Passed), build(BuildState::Failed)]);
        assert_eq!(cached.window(&Key::Builds(1), &running), Fresh::default().builds);
        assert_eq!(cached.window(&Key::Builds(1), &done), Fresh::default().builds_done);
        assert!(Fresh::default().builds_done > Fresh::default().builds);
    }
}
