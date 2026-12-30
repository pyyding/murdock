//! Law: what the cache answers for a pull request, its comments, the open list or a branch's pull
//! request is what the host held at some moment no earlier than the last write made through the
//! cache to it, heard to land or not, and no further back than that kind's window from when it was
//! asked. A page and a branch's answer are what the host's own read of it alone says, approvals,
//! reviewers and place in a stack included. A stranger's pull request is never a branch's answer. After `invalidate_cache` no answer is older than that call.
//! And a page the app holds, drawn from the one copy each answer lands in by when it was asked (`PrStore`),
//! never shows older host facts than it has shown: its title, state, comments and who answered are each
//! what the host held no earlier than what it showed of them before. A page read asked after a write
//! shows each of them as the host held it no earlier than that write. Who answered is what the newest
//! answer that could say it said, lists that could not landing in any order. After every step the row
//! drawn and the page drawn say the same, and the row's state is the one `state_of` gives its pull request.
//!
//! Law of what is told (`take_changed`): a change that a list names, caught up with or read in full, and that the page
//! lacks, its comments too, is told at once, or by the end of the page read that is out. Where a page read is due
//! (after my push, after it was told, before the first), that read gives it: it is not served an answer older than
//! what was named. A push that the page lacks is told also where a comment of mine came after it. My pushes, each
//! with its page read right after it, and my comments are never told, however long I am away. What reads the pull
//! request and is no page, as the merge rules do, changes none of this.
//! Held apart there: a comment of mine while the first page read after a push is out may be told, once; a new
//! description by somebody else just before a comment of mine.
//!
//! Source: `docs/robustness.md` C7; `docs/oracle.md` "Decided"; here, 2026-12-14.
//! Domain: pull requests that share three branches, also two open on one, and
//! strangers' from repositories of their own; every kind of read; writes
//! through the cache, each moving `updated_on` or, for an approval and a comment, not, and any of them
//! with its answer lost; a stack linked
//! through the cache, which takes along one it does not name and moves no `updated_on`; changes by
//! somebody else; lists and catch-ups that say who approved, that never do, and that fail to once; a
//! pull request whose branch is renamed; a clock that steps to either side of every window; a host
//! whose clock is up to two minutes off; a host that cannot answer a catch-up; and writes, changes and
//! time while a read is in flight, between what the host said and its arrival; and reads that may not ask, which ask
//! nothing and leave what is read after them as it was. Held apart: a change
//! by somebody else that does not move `updated_on`. No catch-up can see it, so it is held to its own bound: nothing
//! served is older than `FULL_EVERY` past the moment the host really gave it. Also apart: `lenient`
//! reads, a clock set back, a filter's list, builds and merge rules (each simply timed), a stack somebody
//! else linked, a list caught up in two answers with a change between them (Open: each row by itself is in time),
//! two reads at once from two threads, and a branch renamed less than a window before a write
//! to its pull request.
//! Reference: the host's whole history. `judge` looks for a moment that explains the answer, and
//! knows nothing of dates kept, catch-ups or epochs.
//! Production path: `forge::cache::Cached`, which the window, the command line and the phone read
//! every host through (`forge::registry`).
//! Prove it rejects: `an_answer_the_host_never_held_in_time_would_fail`, and for the page
//! `a_page_never_goes_back_to_a_row_vouched_for_after_it`, which a row dated when it was vouched for fails,
//! and `a_page_read_asked_before_a_merge_and_landing_after_it_takes_nothing_back`, which a late page
//! read put in the page's place as it came fails, and `a_page_read_asked_after_my_write_in_the_same_second_shows_it`,
//! which a page that kept what it showed within one second fails.

mod oracle;
mod support;

use murdock_core::forge::fake::opens;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::Result;
use murdock_core::forge::cache::{Cached, DEFAULT_TTL, FULL_EVERY, unasked};
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{
    AsOf, Comment, CommentOn, CreatePr, Forge, HostStack, MergeRequest, Posting, PrState, PrStore,
    ProviderKind, PullRequest, Reviewer,
};
use murdock_core::session::Session;
use murdock_core::stack::{of_pull_request, restate, state_of};
use proptest::prelude::*;

const BRANCHES: [&str; 3] = ["a", "b", "c"];
const START: u64 = 1_000_000;
const ME: &str = "me";
const SOMEBODY: &str = "bob";

// ---- the host ----

/// A pull request as the law compares it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pr {
    id: u64,
    branch: &'static str,
    state: PrState,
    onto: String,
    /// The host's own stamp, which every change but a silent one moves.
    updated: (u64, u64),
    /// Who answered: approved, or asked for changes. `ME` is asked to review every one.
    answers: BTreeMap<&'static str, bool>,
    stack: Option<HostStack>,
    /// Goes up with a change that does not move `updated`, and with a title I write, which does. It
    /// is the title.
    silent: u64,
    comments: u64,
    /// Goes up with each push.
    head: u64,
    /// When its branch was renamed, if it was.
    renamed: Option<u64>,
    /// From a repository of somebody else's own.
    strangers: bool,
}

impl Pr {
    /// As a read of it alone says it.
    fn given(&self) -> PullRequest {
        let asked = (!self.answers.contains_key(ME)).then_some((ME, None));
        let answered = self.answers.iter().map(|(who, yes)| (*who, Some(*yes)));
        let reviewers: Vec<Reviewer> = answered
            .chain(asked)
            .map(|(who, said)| Reviewer {
                id: None,
                name: who.into(),
                approved: said == Some(true),
                changes_requested: said == Some(false),
                asked_again: false,
                is_me: who == ME,
                avatar: None,
            })
            .collect();
        PullRequest {
            id: self.id,
            title: self.silent.to_string(),
            state: self.state,
            author: "ada".into(),
            author_is_me: !self.strangers,
            source_branch: self.branch.into(),
            source_commit: Some(format!("{:040}", self.head)),
            from_fork: self.strangers,
            destination_branch: self.onto.clone(),
            comment_count: self.comments,
            approvals: reviewers.iter().filter(|r| r.approved).count() as u64,
            reviewer_is_me: true,
            reviewers,
            updated_on: format!("{:010}.{:06}", self.updated.0, self.updated.1),
            stack: self.stack.clone(),
            ..murdock_core::forge::fake::plain()
        }
    }

    fn answer(&mut self, who: &'static str, yes: bool) {
        self.answers.insert(who, yes);
    }

    /// As a list says it that was not told who answered: those asked, and no answer of theirs.
    fn poor(&self) -> PullRequest {
        PullRequest { partial: true, ..Pr { answers: BTreeMap::new(), ..self.clone() }.given() }
    }

    fn said(&self) -> Said {
        Said::of(&self.given())
    }
}

/// What of an answer is compared: (all the host can be seen to change, the rest).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Said {
    seen: (u64, String, PrState, String, String, u64, u64, Option<HostStack>),
    /// Each reviewer, and whether they approved or asked for changes.
    reviewers: Vec<(String, bool, bool)>,
    silent: String,
}

impl Said {
    fn of(p: &PullRequest) -> Said {
        Said {
            seen: (
                p.id,
                p.source_branch.clone(),
                p.state,
                p.destination_branch.clone(),
                p.updated_on.clone(),
                p.comment_count,
                p.approvals,
                p.stack.clone(),
            ),
            reviewers: {
                let mut all: Vec<_> =
                    p.reviewers.iter().map(|r| (r.name.clone(), r.approved, r.changes_requested)).collect();
                all.sort();
                all
            },
            silent: p.title.clone(),
        }
    }

    /// Without what no catch-up can see.
    fn seen(&self) -> Said {
        Said { silent: String::new(), ..self.clone() }
    }
}

type Held = BTreeMap<u64, Pr>;

/// The host, with every state it was ever in and since when.
struct Host {
    clock: Arc<AtomicU64>,
    /// What the host's clock is ahead of this machine's.
    skew: i64,
    history: Mutex<Vec<(u64, Held)>>,
    requests: AtomicUsize,
    cannot_catch_up: Mutex<bool>,
    /// Its list and its catch-up do not say who answered, as GitHub's do not.
    poor: bool,
    /// The same once, as on GitLab when that question fails. And whether that ever happened.
    unread: AtomicBool,
    was_unread: AtomicBool,
    /// The next write happens, and its answer does not come back.
    lost: AtomicBool,
    /// An approval and a comment through it leave `updated_on` as it was.
    quiet: bool,
    /// What happens while a read is in flight: after so many more reads, once its answer is made.
    in_flight: Mutex<Option<(usize, InFlight)>>,
    /// What happens once the next page read is asked, before its answer is made.
    on_its_way: Mutex<Option<InFlight>>,
    /// The stamp of the last pull request it gave by itself.
    gave: Mutex<Option<(u64, u64)>>,
    /// The moment of the catch-up it answered in the call that goes on now, and whether it ever read a pull request
    /// by itself in such a call after something changed (`docs/oracle.md`, Open).
    caught_at: Mutex<Option<usize>>,
    in_two: AtomicBool,
    /// How many catch-ups it answered, and how many lists in full.
    caught_up: AtomicUsize,
    listed: AtomicUsize,
}

type InFlight = Box<dyn FnOnce() + Send>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Host {
    fn now(&self) -> u64 {
        self.clock.load(Ordering::SeqCst)
    }

    fn held(&self) -> Held {
        lock(&self.history).last().map(|(_, h)| h.clone()).unwrap_or_default()
    }

    fn moment(&self) -> usize {
        lock(&self.history).len() - 1
    }

    fn change(&self, id: u64, silent: bool, f: impl FnOnce(&mut Pr)) -> Result<Pr> {
        let mut held = self.held();
        let pr = held.get_mut(&id).ok_or_else(|| anyhow::anyhow!("no #{id}"))?;
        f(pr);
        if !silent {
            pr.updated = self.stamp();
        }
        let pr = pr.clone();
        lock(&self.history).push((self.now(), held));
        Ok(pr)
    }

    fn stamp(&self) -> (u64, u64) {
        (self.now().saturating_add_signed(self.skew), lock(&self.history).len() as u64)
    }

    fn open(&self, branch: &'static str, strangers: bool) -> Pr {
        let mut held = self.held();
        let id = held.len() as u64 + 1;
        let pr = Pr {
            id,
            branch,
            state: PrState::Open,
            onto: "main".into(),
            updated: self.stamp(),
            answers: BTreeMap::new(),
            stack: None,
            silent: 0,
            comments: 0,
            head: 0,
            renamed: None,
            strangers,
        };
        held.insert(id, pr.clone());
        lock(&self.history).push((self.now(), held));
        pr
    }

    fn close(&self, id: u64, state: PrState) -> Result<Pr> {
        anyhow::ensure!(self.held().get(&id).is_some_and(|p| p.state == PrState::Open), "#{id} is closed");
        self.change(id, false, |p| p.state = state)
    }

    /// What a write that was done is answered with.
    fn heard<T>(&self, out: T) -> Result<T> {
        anyhow::ensure!(!self.lost.swap(false, Ordering::SeqCst), "timed out");
        Ok(out)
    }

    /// How a list read now says its rows.
    fn row(&self) -> fn(&Pr) -> PullRequest {
        let unread = self.unread.swap(false, Ordering::SeqCst);
        if unread {
            self.was_unread.store(true, Ordering::SeqCst);
        }
        if self.poor || unread { Pr::poor } else { Pr::given }
    }

    /// One read: it is answered, then things happen, then the answer arrives.
    fn read<T>(&self, answer: impl FnOnce(&Held) -> T) -> Result<T> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        let out = answer(&self.held());
        let mut waiting = lock(&self.in_flight);
        match waiting.take() {
            Some((0, happen)) => {
                drop(waiting);
                happen();
            }
            Some((n, happen)) => *waiting = Some((n - 1, happen)),
            None => {}
        }
        Ok(out)
    }
}

/// The pull requests that may stand for `branch`: an open one, else the one updated last.
fn stands<'a>(held: &'a Held, branch: &str) -> Vec<&'a Pr> {
    let mine = || held.values().filter(|p| p.branch == branch && !p.strangers);
    let open: Vec<&Pr> = mine().filter(|p| p.state == PrState::Open).collect();
    if open.is_empty() { mine().max_by_key(|p| p.updated).into_iter().collect() } else { open }
}

/// The host picks the open one updated last.
fn pick(held: &Held, branch: &str) -> Option<PullRequest> {
    stands(held, branch).into_iter().max_by_key(|p| p.updated).map(Pr::given)
}

fn talk(p: &Pr) -> Vec<Comment> {
    let one = |id: u64, body: String| Comment { id, author: "ada".into(), body, ..Default::default() };
    // What moves nothing (a thread resolved, say) is a first one that tells how often.
    let silent = (p.silent > 0).then(|| one(0, p.silent.to_string()));
    silent.into_iter().chain((1..=p.comments).map(|n| one(n, String::new()))).collect()
}

impl Forge for Host {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Bitbucket
    }
    fn owner(&self) -> murdock_core::review::private::Owner {
        murdock_core::review::private::Owner::made_up("me")
    }
    fn prs_updated_since(&self, since: u64) -> Result<Option<Vec<PullRequest>>> {
        let cannot = std::mem::take(&mut *lock(&self.cannot_catch_up));
        let row = self.row();
        self.caught_up.fetch_add(usize::from(!cannot), Ordering::SeqCst);
        *lock(&self.caught_at) = Some(self.moment());
        self.read(|h| {
            let mut moved: Vec<&Pr> = h.values().filter(|p| p.updated.0 > since).collect();
            moved.sort_by_key(|p| std::cmp::Reverse(p.updated));
            (!cannot).then(|| moved.into_iter().map(row).collect())
        })
    }
    fn list_open_prs(&self) -> Result<Vec<PullRequest>> {
        self.listed.fetch_add(1, Ordering::SeqCst);
        let row = self.row();
        self.read(|h| h.values().filter(|p| p.state == PrState::Open).map(row).collect())
    }
    fn pr_for_branch(&self, branch: &str) -> Result<Option<PullRequest>> {
        self.read(|h| pick(h, branch))
    }
    fn prs_for_branches(&self, branches: &[&str]) -> Result<HashMap<String, PullRequest>> {
        self.read(|h| branches.iter().filter_map(|b| Some((b.to_string(), pick(h, b)?))).collect())
    }
    fn get_pr(&self, id: u64) -> Result<PullRequest> {
        let happen = lock(&self.on_its_way).take();
        happen.into_iter().for_each(|happen| happen());
        if lock(&self.caught_at).is_some_and(|at| at < self.moment()) {
            self.in_two.store(true, Ordering::SeqCst);
        }
        *lock(&self.gave) = self.held().get(&id).map(|p| p.updated);
        self.read(|h| h.get(&id).map(Pr::given))?.ok_or_else(|| anyhow::anyhow!("no #{id}"))
    }
    fn comments(&self, id: u64) -> Result<Vec<Comment>> {
        self.read(|h| h.get(&id).map(talk))?.ok_or_else(|| anyhow::anyhow!("no #{id}"))
    }
    fn commit_builds(&self, _: u64, _: &str) -> Result<Vec<murdock_core::forge::Build>> {
        unimplemented!("not generated")
    }
    fn built_before(&self, _: u64, _: &str) -> Result<bool> {
        unimplemented!("not generated")
    }
    fn commits_of(&self, _: u64) -> Result<Vec<String>> {
        unimplemented!("not generated")
    }
    fn comment(&self, _: Posting, id: u64, _: &str, _: &CommentOn) -> Result<Comment> {
        let p = self.change(id, self.quiet, |p| p.comments += 1)?;
        self.heard(talk(&p).pop().ok_or_else(|| anyhow::anyhow!("no comment"))?)
    }
    fn create_pr(&self, req: &CreatePr) -> Result<PullRequest> {
        let branch = BRANCHES.into_iter().find(|b| *b == req.source_branch);
        self.heard(self.open(branch.ok_or_else(|| anyhow::anyhow!("no branch"))?, false).given())
    }
    fn approve(&self, id: u64, _: &str) -> Result<()> {
        self.change(id, self.quiet, |p| p.answer(ME, true))?;
        self.heard(())
    }
    fn unapprove(&self, _: u64) -> Result<()> {
        unimplemented!("not generated")
    }
    fn request_changes(&self, _: u64, _: &str) -> Result<()> {
        unimplemented!("not generated")
    }
    fn merge(&self, id: u64, _: &MergeRequest) -> Result<murdock_core::forge::MergeAnswer> {
        self.close(id, PrState::Merged)?;
        self.heard(murdock_core::forge::MergeAnswer::Done)
    }
    fn decline(&self, id: u64, _: Option<&str>) -> Result<PullRequest> {
        self.heard(self.close(id, PrState::Declined)?.given())
    }
    fn update_pr_destination(&self, id: u64, branch: &str) -> Result<PullRequest> {
        self.heard(self.change(id, false, |p| p.onto = branch.into())?.given())
    }
    /// Only the named pull requests. It moves no `updated_on`.
    fn link_stack(&self, ids: &[u64], base: &str) -> Result<bool> {
        let mut held = self.held();
        let number = lock(&self.history).len() as u64;
        let line = ids;
        for (i, id) in line.iter().enumerate() {
            if let Some(p) = held.get_mut(id) {
                let (position, size) = (i as u32 + 1, line.len() as u32);
                p.stack = Some(HostStack { number, position, size, base: base.to_string() });
            }
        }
        lock(&self.history).push((self.now(), held));
        self.heard(true)
    }
    fn update_pr_text(&self, id: u64, _: Option<&str>, _: Option<&str>) -> Result<PullRequest> {
        self.heard(self.change(id, false, |p| p.silent += 1)?.given())
    }
}

// ---- what happens ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Read {
    Page(usize),
    Comments(usize),
    List,
    Branch(usize),
    /// The branches named by the bits.
    Branches(usize),
}

/// Through the cache, by me.
#[derive(Debug, Clone, Copy)]
enum Write {
    Approve(usize),
    /// A title typed on the page.
    Title(usize),
    Comment(usize),
    Merge(usize),
    Decline(usize),
    Retarget(usize),
    Create(usize),
    /// This one and the next are made a stack.
    Link(usize),
    /// New commits from here: the host has them, then the cache is told.
    Push(usize),
    Forget(usize),
    /// No write: a person asks for it, or for all, as it is now.
    Anew(Option<usize>),
    Clear,
}

/// Behind the cache, by somebody else.
#[derive(Debug, Clone, Copy)]
enum Other {
    /// A commit, a comment or an answer on one, open or not.
    Commit(usize),
    Comment(usize),
    Approve(usize),
    AskForChanges(usize),
    Merge(usize),
    Decline(usize),
    Open(usize),
    OpenTheirs(usize),
    Rename(usize, usize),
    Silent(usize),
}

#[derive(Debug, Clone, Copy)]
enum Act {
    Write(Write),
    /// It happens, and I hear that it failed.
    Lost(Write),
    Other(Other),
    Wait(u64),
}

#[derive(Debug, Clone)]
enum Step {
    Read(Read),
    Act(Act),
    /// The read, with this happening while its first (0) or second (1) question is out.
    During(Read, usize, Vec<Act>),
    CannotCatchUp,
    /// The next list or catch-up is not told who answered.
    Unread,
    /// The first page read of this pull request lands again, late: after what was read since.
    Late(usize),
    /// The rows as last heard, by a read that may not ask. How old they are is not judged: what is read after them is.
    Unasked,
}

// stack: each strategy is boxed; nested unions unboxed put half a megabyte of debug frames on the stack.
fn read() -> BoxedStrategy<Read> {
    prop_oneof![
        3 => (0usize..4).prop_map(Read::Page),
        3 => (0usize..4).prop_map(Read::Comments),
        4 => Just(Read::List),
        1 => (0usize..3).prop_map(Read::Branch),
        3 => (1usize..8).prop_map(Read::Branches),
    ]
    .boxed()
}

fn act() -> BoxedStrategy<Act> {
    let write = prop_oneof![
        (0usize..4).prop_map(Write::Approve),
        (0usize..4).prop_map(Write::Title),
        (0usize..4).prop_map(Write::Comment),
        (0usize..4).prop_map(Write::Merge),
        (0usize..4).prop_map(Write::Decline),
        (0usize..4).prop_map(Write::Retarget),
        (0usize..3).prop_map(Write::Create),
        (0usize..4).prop_map(Write::Link),
        (0usize..4).prop_map(Write::Push),
        (0usize..4).prop_map(Write::Forget),
        proptest::option::of(0usize..4).prop_map(Write::Anew),
        Just(Write::Clear),
    ];
    let other = prop_oneof![
        2 => (0usize..4).prop_map(Other::Commit),
        2 => (0usize..4).prop_map(Other::Comment),
        2 => (0usize..4).prop_map(Other::Approve),
        1 => (0usize..4).prop_map(Other::AskForChanges),
        2 => (0usize..4).prop_map(Other::Merge),
        2 => (0usize..4).prop_map(Other::Decline),
        2 => (0usize..3).prop_map(Other::Open),
        2 => (0usize..3).prop_map(Other::OpenTheirs),
        1 => ((0usize..4), (0usize..3)).prop_map(|(p, b)| Other::Rename(p, b)),
        2 => (0usize..4).prop_map(Other::Silent),
    ];
    // Both sides of a window, of what a catch-up asks back for, and of the full read.
    let wait = prop::sample::select(vec![
        1u64, 10, 29, 30, 31, 31, 31, 60, 119, 120, 121, 300, 560, 590, 599, 600, 601, 700,
    ]);
    let write = (write, prop::bool::weighted(0.25))
        .prop_map(|(w, lost)| if lost { Act::Lost(w) } else { Act::Write(w) });
    prop_oneof![3 => write.boxed(), 4 => other.prop_map(Act::Other).boxed(), 5 => wait.prop_map(Act::Wait).boxed()].boxed()
}

fn step() -> BoxedStrategy<Step> {
    prop_oneof![
        10 => read().prop_map(Step::Read),
        10 => act().prop_map(Step::Act),
        2 => (read(), 0usize..2, prop::collection::vec(act(), 1..4)).prop_map(|(r, n, a)| Step::During(r, n, a)),
        1 => Just(Step::CannotCatchUp),
        1 => Just(Step::Unread),
        2 => (0usize..4).prop_map(Step::Late),
        2 => Just(Step::Unasked),
    ]
    .boxed()
}

/// The oldest moment of the host's that each kind of answer may still show.
#[derive(Debug, Clone, Default)]
struct Floors {
    all: usize,
    list: usize,
    page: HashMap<u64, usize>,
    comments: HashMap<u64, usize>,
    branch: HashMap<&'static str, usize>,
    /// Those I wrote to. Only these may be read by themselves for the list, whose row then says who
    /// answered also where the host's lists do not.
    mine: HashSet<u64>,
}

struct Rig {
    host: Arc<Host>,
    cached: Cached,
    floors: Mutex<Floors>,
    /// The app's copies: a page held for each pull request opened, and the rows last read.
    shown: Mutex<Shown>,
}

/// A page and the list's rows, each answer landing in the one copy the app holds and both drawn from
/// it, as the app does (`PrStore`).
#[derive(Default)]
struct Shown {
    facts: PrStore,
    pages: HashMap<u64, Page>,
    rows: HashMap<u64, PullRequest>,
    /// Each pull request's first page answer, as it came: delivered again late (`Step::Late`).
    first: HashMap<u64, PullRequest>,
    /// Who answered, as the newest answer landed that could say it did.
    answered: HashMap<u64, (AsOf, String)>,
    /// Where the law broke outside a read: on a merge I heard land.
    broken: Option<String>,
}

struct Page {
    pr: PullRequest,
    /// For what it shows of each part, the first moment of the host's that holds it.
    since: [usize; 4],
}

/// What of a page a row can change, each fact on its own: its title, state, comments, and who
/// answered (with the approvals they make).
fn parts(p: &PullRequest) -> [String; 4] {
    let mut who: Vec<_> = p.reviewers.iter().map(|r| (&r.name, r.approved, r.changes_requested)).collect();
    who.sort();
    [
        p.title.clone(),
        format!("{:?}", p.state),
        p.comment_count.to_string(),
        format!("{} {who:?}", p.approvals),
    ]
}

impl Shown {
    /// Law: a page never shows older host facts than it has shown. Each part it shows is what the
    /// host held at some moment no earlier than the first moment holding what that part showed before.
    fn hold(&mut self, id: u64, history: &[(u64, Held)]) -> Result<(), String> {
        let Some(page) = self.pages.get_mut(&id) else { return Ok(()) };
        let now = parts(&page.pr);
        for (part, says) in now.iter().enumerate() {
            let from = page.since[part];
            let held = history
                .iter()
                .enumerate()
                .skip(from)
                .find(|(_, (_, h))| h.get(&id).is_some_and(|p| parts(&p.given())[part] == *says));
            match held {
                Some((at, _)) => page.since[part] = at,
                None => return Err(format!("page #{id} went back to {says:?}, older than moment {from}")),
            }
        }
        self.agree(id)
    }

    /// An answer lands in the one copy, as `Main::land` lands it.
    fn land(&mut self, pr: &PullRequest) {
        self.facts.land(pr);
        let newer = self.answered.get(&pr.id).is_none_or(|(at, _)| pr.as_of.is_after(*at));
        if !pr.partial && newer {
            self.answered.insert(pr.id, (pr.as_of, parts(pr)[3].clone()));
        }
    }

    /// Laws: the row drawn and the page drawn say the same title, state, draft flag, comments and who
    /// answered; the row's state is the one `state_of` gives what it is drawn from; and who answered
    /// is what the newest answer landed that could say it said, partial lists landing in any order.
    fn agree(&self, id: u64) -> Result<(), String> {
        let Some(page) = self.pages.get(&id) else { return Ok(()) };
        if let Some((_, who)) = self.answered.get(&id)
            && parts(&page.pr)[3] != *who
        {
            return Err(format!(
                "page #{id} says {:?} answered, the newest answer {who:?}",
                parts(&page.pr)[3]
            ));
        }
        let Some(row) = self.rows.get(&id) else { return Ok(()) };
        let mut info = of_pull_request(row, "");
        let pr = info.pr.as_mut().expect("of a pull request");
        self.facts.show(pr);
        restate(&mut info);
        let drawn = info.pr.as_ref().expect("of a pull request");
        let (row, page) = ((parts(drawn), drawn.draft), (parts(&page.pr), page.pr.draft));
        if row != page {
            return Err(format!("#{id}: the row says {row:?}, the page {page:?}"));
        }
        if info.title != drawn.title || info.state != state_of(&info.facts, Some(drawn)) {
            return Err(format!(
                "#{id}: the row's title and state {:?} are not its pull request's",
                info.state
            ));
        }
        Ok(())
    }

    /// A page read lands (`Main::deliver`): in the one copy, and the page is drawn from it. `floor`
    /// is the last write to it before the read was asked.
    fn page(&mut self, pr: PullRequest, floor: usize, history: &[(u64, Held)]) -> Result<(), String> {
        self.first.entry(pr.id).or_insert_with(|| pr.clone());
        let (id, mut pr) = (pr.id, pr);
        self.land(&pr);
        self.facts.show(&mut pr);
        let since = self.pages.get(&id).map_or([0; 4], |p| p.since);
        self.pages.insert(id, Page { pr, since });
        self.hold(id, history)?;
        self.after_write(id, floor, history)
    }

    /// Law: a page read asked after a write shows what the write did. Each part of the page it
    /// lands on is what the host held at some moment no earlier than that write, however soon after
    /// what it replaces it was asked.
    fn after_write(&self, id: u64, floor: usize, history: &[(u64, Held)]) -> Result<(), String> {
        let Some(page) = self.pages.get(&id) else { return Ok(()) };
        for (part, says) in parts(&page.pr).iter().enumerate() {
            let held = history
                .iter()
                .skip(floor)
                .any(|(_, h)| h.get(&id).is_some_and(|p| parts(&p.given())[part] == *says));
            if !held {
                return Err(format!(
                    "page #{id} read after the write at moment {floor} still shows {says:?}"
                ));
            }
        }
        Ok(())
    }

    /// A page read asked long ago lands now.
    fn late(&mut self, id: u64, history: &[(u64, Held)]) -> Result<(), String> {
        match self.first.get(&id).cloned() {
            Some(pr) => self.page(pr, 0, history),
            None => Ok(()),
        }
    }

    /// The host said it merged `id`: its state, and nothing else (`Main::mark_merged`).
    fn merged(&mut self, id: u64, history: &[(u64, Held)]) {
        self.facts.merged(id);
        if let Some(page) = self.pages.get_mut(&id) {
            self.facts.show(&mut page.pr);
            if let Err(e) = self.hold(id, history) {
                self.broken.get_or_insert(e);
            }
        }
    }

    /// Rows land, and each page held is drawn again.
    fn rows(&mut self, rows: &[PullRequest], history: &[(u64, Held)]) -> Result<(), String> {
        for row in rows {
            self.rows.insert(row.id, row.clone());
            self.land(row);
            if let Some(page) = self.pages.get_mut(&row.id) {
                self.facts.show(&mut page.pr);
                self.hold(row.id, history)?;
            }
        }
        Ok(())
    }
}

impl Rig {
    fn new(skew: i64, poor: bool) -> Arc<Rig> {
        Rig::on(skew, poor, false)
    }

    fn on(skew: i64, poor: bool, quiet: bool) -> Arc<Rig> {
        let clock = Arc::new(AtomicU64::new(START));
        let host = Arc::new(Host {
            clock: clock.clone(),
            skew,
            history: Mutex::new(vec![(0, Held::new())]),
            requests: AtomicUsize::new(0),
            cannot_catch_up: Mutex::new(false),
            poor,
            unread: AtomicBool::new(false),
            was_unread: AtomicBool::new(false),
            lost: AtomicBool::new(false),
            quiet,
            in_flight: Mutex::new(None),
            on_its_way: Mutex::new(None),
            gave: Mutex::new(None),
            caught_at: Mutex::new(None),
            in_two: AtomicBool::new(false),
            caught_up: AtomicUsize::new(0),
            listed: AtomicUsize::new(0),
        });
        host.open("a", false);
        host.open("b", false);
        let cached = Cached::new(host.clone()).with_clock(move || clock.load(Ordering::SeqCst));
        Arc::new(Rig { host, cached, floors: Mutex::default(), shown: Mutex::default() })
    }

    fn nth(&self, n: usize) -> u64 {
        (n % self.host.held().len()) as u64 + 1
    }

    /// A write to `id` is done: nothing about it may be older from here on.
    fn wrote(&self, id: u64, talk: bool) {
        let at = self.host.moment();
        let mut f = lock(&self.floors);
        f.list = at;
        f.page.insert(id, at);
        if talk {
            f.comments.insert(id, at);
        }
        let pr = &self.host.held()[&id];
        let window = DEFAULT_TTL.as_secs();
        if !pr.strangers && pr.renamed.is_none_or(|t| self.host.now() - t > window) {
            f.branch.insert(pr.branch, at);
        }
    }

    fn act(&self, a: Act) {
        let host = &self.host;
        match a {
            Act::Wait(secs) => {
                host.clock.fetch_add(secs, Ordering::SeqCst);
            }
            Act::Other(o) => self.other(o),
            Act::Write(w) => self.write(w),
            Act::Lost(w) => {
                host.lost.store(true, Ordering::SeqCst);
                self.write(w);
                host.lost.store(false, Ordering::SeqCst);
            }
        }
    }

    fn write(&self, w: Write) {
        let (host, c) = (&self.host, &self.cached);
        let before = host.moment();
        let nth = |n| self.nth(n);
        let next = host.held().len() as u64 + 1;
        let (ids, heard) = match w {
            Write::Approve(n) => (vec![nth(n)], c.approve(nth(n), "abc").is_ok()),
            Write::Title(n) => (vec![nth(n)], c.update_pr_text(nth(n), Some("new"), None).is_ok()),
            Write::Comment(n) => {
                (vec![nth(n)], c.comment(Posting::for_a_test(), nth(n), "hi", &CommentOn::Change).is_ok())
            }
            Write::Merge(n) => (vec![nth(n)], c.merge(nth(n), &MergeRequest::default()).is_ok()),
            Write::Decline(n) => (vec![nth(n)], c.decline(nth(n), None).is_ok()),
            Write::Retarget(n) => (vec![nth(n)], c.update_pr_destination(nth(n), "next").is_ok()),
            Write::Create(b) => {
                let new = CreatePr { title: String::new(), ..opens(BRANCHES[b], "main") };
                (vec![next], c.create_pr(&new).is_ok())
            }
            Write::Link(n) => {
                let ids: Vec<u64> = [nth(n), nth(n) + 1].into_iter().filter(|id| *id < next).collect();
                let _ = c.link_stack(&ids, "main");
                // It says nothing of their comments.
                ids.into_iter().for_each(|id| self.wrote(id, false));
                return;
            }
            Write::Push(n) => {
                let _ = host.change(nth(n), false, |_| {});
                c.pushed(nth(n));
                lock(&self.floors).mine.insert(nth(n));
                return self.wrote(nth(n), true);
            }
            Write::Forget(n) => {
                c.invalidate_pr(nth(n));
                (vec![nth(n)], true)
            }
            // Also while a read is out: what that brings is no answer to it.
            Write::Anew(n) => {
                c.asked_anew(n.map(nth));
                let (at, mut f) = (host.moment(), lock(&self.floors));
                let of = n.map_or_else(|| (1..next).collect(), |n| vec![nth(n)]);
                f.list = at;
                for id in of {
                    f.page.insert(id, at);
                    f.comments.insert(id, at);
                }
                return;
            }
            Write::Clear => {
                c.invalidate_cache();
                lock(&self.floors).all = host.moment();
                return;
            }
        };
        // Refused and done nowhere, it says nothing. Done, it counts whatever I heard.
        if heard || host.moment() > before {
            ids.iter().for_each(|id| self.wrote(*id, true));
        }
        if !matches!(w, Write::Create(_)) {
            lock(&self.floors).mine.extend(&ids);
        }
        if let (Write::Merge(_), true) = (w, heard) {
            let history = lock(&host.history).clone();
            lock(&self.shown).merged(ids[0], &history);
        }
    }

    fn other(&self, o: Other) {
        let host = &self.host;
        let now = host.now();
        let _ = match o {
            Other::Commit(n) => host.change(self.nth(n), false, |_| {}),
            Other::Comment(n) => host.change(self.nth(n), false, |p| p.comments += 1),
            Other::Approve(n) => host.change(self.nth(n), false, |p| p.answer(SOMEBODY, true)),
            Other::AskForChanges(n) => host.change(self.nth(n), false, |p| p.answer(SOMEBODY, false)),
            Other::Merge(n) => host.close(self.nth(n), PrState::Merged),
            Other::Decline(n) => host.close(self.nth(n), PrState::Declined),
            Other::Open(b) => Ok(host.open(BRANCHES[b], false)),
            Other::OpenTheirs(b) => Ok(host.open(BRANCHES[b], true)),
            Other::Rename(n, b) => host.change(self.nth(n), false, |p| {
                p.branch = BRANCHES[b];
                p.renamed = Some(now);
            }),
            Other::Silent(n) => host.change(self.nth(n), true, |p| p.silent += 1),
        };
    }

    fn asked(&self, now: u64, floors: Floors) -> Asked {
        Asked {
            now,
            floors,
            history: lock(&self.host.history).clone(),
            poor: self.host.poor,
            unread: self.host.was_unread.load(Ordering::SeqCst),
            in_two: self.host.in_two.load(Ordering::SeqCst),
        }
    }

    /// Ask, and hold every answer to the law.
    fn read(&self, r: Read) -> Result<(), String> {
        *lock(&self.host.caught_at) = None;
        let (now, floors) = (self.host.now(), lock(&self.floors).clone());
        let text = |e: anyhow::Error| format!("{e:#}");
        let (mut page, mut rows) = (None, Vec::new());
        let answers = match r {
            Read::Page(n) => {
                let id = self.nth(n);
                let pr = self.cached.get_pr(id).map_err(text)?;
                let said = Said::of(&pr);
                page = Some(pr);
                vec![Answer::Page(id, said)]
            }
            Read::Comments(n) => {
                let id = self.nth(n);
                vec![Answer::Comments(id, self.cached.comments(id).map_err(text)?)]
            }
            Read::List => {
                rows = self.cached.list_open_prs().map_err(text)?;
                vec![Answer::List(rows.iter().map(Said::of).collect())]
            }
            Read::Branch(b) => {
                let one = self.cached.pr_for_branch(BRANCHES[b]).map_err(text)?;
                rows.extend(one.clone());
                vec![Answer::Branch(BRANCHES[b], one.as_ref().map(Said::of))]
            }
            Read::Branches(bits) => {
                let ask: Vec<&'static str> =
                    (0..3).filter(|b| bits & (1 << b) != 0).map(|b| BRANCHES[b]).collect();
                let found = self.cached.prs_for_branches(&ask).map_err(text)?;
                rows.extend(ask.iter().filter_map(|b| found.get(*b).cloned()));
                ask.into_iter().map(|b| Answer::Branch(b, found.get(b).map(Said::of))).collect()
            }
        };
        let asked = self.asked(now, floors);
        answers.iter().try_for_each(|a| judge(&asked, a))?;
        let mut shown = lock(&self.shown);
        match page {
            Some(pr) => {
                let floor = asked.floors.page.get(&pr.id).copied().unwrap_or(0).max(asked.floors.all);
                shown.page(pr, floor, &asked.history)
            }
            None => shown.rows(&rows, &asked.history),
        }
    }

    fn step(self: &Arc<Self>, s: &Step) -> Result<(), String> {
        self.take(s)?;
        lock(&self.shown).broken.take().map_or(Ok(()), Err)
    }

    fn take(self: &Arc<Self>, s: &Step) -> Result<(), String> {
        match s {
            Step::Act(a) => self.act(*a),
            Step::Unread => self.host.unread.store(true, Ordering::SeqCst),
            Step::Late(n) => {
                let history = lock(&self.host.history).clone();
                return lock(&self.shown).late(self.nth(*n), &history);
            }
            Step::CannotCatchUp => *lock(&self.host.cannot_catch_up) = true,
            Step::Unasked => {
                let before = self.host.requests.load(Ordering::SeqCst);
                let _ = unasked(|| {
                    self.cached.list_open_prs().and_then(|_| self.cached.prs_for_branches(&BRANCHES))
                });
                if self.host.requests.load(Ordering::SeqCst) > before {
                    return Err("a read that may not ask did".into());
                }
            }
            Step::During(r, n, acts) => {
                let (rig, acts) = (self.clone(), acts.clone());
                let happen = move || acts.iter().for_each(|a| rig.act(*a));
                *lock(&self.host.in_flight) = Some((*n, Box::new(happen)));
                let out = self.read(*r);
                *lock(&self.host.in_flight) = None;
                return out;
            }
            Step::Read(r) => {
                self.read(*r)?;
                let before = self.host.requests.load(Ordering::SeqCst);
                self.read(*r)?;
                let more = self.host.requests.load(Ordering::SeqCst) - before;
                if more > 0 {
                    return Err(format!("{r:?} asked twice in one second cost {more} more requests"));
                }
            }
        }
        Ok(())
    }
}

// ---- the law ----

#[derive(Debug, Clone)]
enum Answer {
    Page(u64, Said),
    Comments(u64, Vec<Comment>),
    List(Vec<Said>),
    Branch(&'static str, Option<Said>),
}

/// What was true when the question was asked, and the host's history up to its answer.
struct Asked {
    now: u64,
    floors: Floors,
    history: Vec<(u64, Held)>,
    /// What the host's lists leave out: always, or at least once.
    poor: bool,
    unread: bool,
    /// A list may be made of two answers, with a change between them.
    in_two: bool,
}

impl Asked {
    /// The rows a list may have for `p`. Only a list's: a page and a branch's answer are whole.
    fn rows(&self, p: &Pr) -> Vec<Said> {
        let poor = Said::of(&p.poor());
        match (self.poor, self.unread) {
            (true, _) if self.floors.mine.contains(&p.id) => vec![p.said(), poor],
            (true, _) => vec![poor],
            (_, true) => vec![p.said(), poor],
            _ => vec![p.said()],
        }
    }

    /// Each row was so at some moment of those, and none is missing that was open at all of them.
    fn each_in_time(&self, floor: usize, window: u64, seen: &[Said]) -> bool {
        let open = |h: &Held, id: &u64| h.get(id).is_some_and(|p| p.state == PrState::Open);
        let was = |s: &Said| {
            let mut moments = self.moments(floor, window).filter(|h| open(h, &s.seen.0));
            moments.any(|h| self.rows(&h[&s.seen.0]).iter().any(|r| r.seen() == *s))
        };
        let ids = self.history.iter().flat_map(|(_, h)| h.keys()).collect::<HashSet<_>>();
        let always = |id: &&u64| self.moments(floor, window).all(|h| open(h, id));
        seen.iter().all(was) && ids.into_iter().filter(always).all(|id| seen.iter().any(|s| s.seen.0 == *id))
    }

    /// The states the host was in no earlier than `floor` and less than `window` ago.
    fn moments(&self, floor: usize, window: u64) -> impl Iterator<Item = &Held> {
        let h = &self.history;
        h.iter().enumerate().filter_map(move |(i, (_, held))| {
            let until = h.get(i + 1).map_or(u64::MAX, |(t, _)| *t);
            (i >= floor && until > self.now.saturating_sub(window)).then_some(held)
        })
    }
}

fn judge(asked: &Asked, answer: &Answer) -> Result<(), String> {
    let (f, all) = (&asked.floors, asked.floors.all);
    let floor = |at: Option<&usize>| at.copied().unwrap_or_default().max(all);
    let (window, full) = (DEFAULT_TTL.as_secs(), FULL_EVERY.as_secs());
    let fits = match answer {
        Answer::Page(id, said) => {
            let from = floor(f.page.get(id));
            let is = |h: &Held| h.get(id).map(Pr::said);
            asked.moments(from, window).any(|h| is(h).is_some_and(|p| p.seen() == said.seen()))
                && asked.moments(from, full).any(|h| is(h).as_ref() == Some(said))
        }
        Answer::Comments(id, said) => {
            let from = floor(f.comments.get(id));
            let is = |h: &Held| h.get(id).map(talk);
            let seen = said.iter().filter(|c| c.id > 0).count() as u64;
            asked.moments(from, window).any(|h| h.get(id).is_some_and(|p| p.comments == seen))
                && asked.moments(from, full).any(|h| is(h).as_ref() == Some(said))
        }
        Answer::List(said) => {
            let mut seen: Vec<Said> = said.iter().map(Said::seen).collect();
            seen.sort_by_key(|s| s.seen.0);
            let open = |h: &Held| {
                let open: Vec<&Pr> = h.values().filter(|p| p.state == PrState::Open).collect();
                open.len() == seen.len()
                    && open.iter().zip(&seen).all(|(p, s)| asked.rows(p).iter().any(|r| r.seen() == *s))
            };
            let at_once = asked.moments(floor(Some(&f.list)), window).any(open);
            (at_once || asked.in_two && asked.each_in_time(floor(Some(&f.list)), window, &seen))
                // The rows need not all have come at once.
                && said.iter().all(|s| {
                    asked.moments(all, full).any(|h| h.get(&s.seen.0).is_some_and(|p| asked.rows(p).contains(s)))
                })
        }
        Answer::Branch(b, said) => {
            let is = |h: &Held| -> Vec<Said> { stands(h, b).into_iter().map(Pr::said).collect() };
            asked.moments(floor(f.branch.get(b)), window).any(|h| match said {
                Some(s) => is(h).iter().any(|p| p.seen() == s.seen()),
                None => is(h).is_empty(),
            }) && said.as_ref().is_none_or(|s| {
                asked.moments(all, full).any(|h| h.get(&s.seen.0).map(Pr::said).as_ref() == Some(s))
            })
        }
    };
    if fits { Ok(()) } else { Err(format!("at {} no moment explains {answer:?}", asked.now - START)) }
}

fn run(skew: i64, poor: bool, quiet: bool, steps: &[Step]) -> Result<(), String> {
    let rig = Rig::on(skew, poor, quiet);
    steps.iter().enumerate().try_for_each(|(i, s)| rig.step(s).map_err(|e| format!("step {i}, {s:?}: {e}")))
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn an_answer_is_the_hosts_and_in_time(
        skew in prop_oneof![3 => Just(0i64), 1 => -119i64..120],
        poor in any::<bool>(),
        quiet in any::<bool>(),
        steps in prop::collection::vec(step(), 1..24),
    ) {
        run(skew, poor, quiet, &steps).map_err(TestCaseError::fail)?;
    }
}

/// #1 is read by itself after the catch-up, as it was forgotten. Between the two somebody approves #2, then #1.
#[test]
#[ignore = "docs/oracle.md, Open: A list caught up in two answers"]
fn a_list_caught_up_in_two_answers_was_once_true() {
    let rig = Rig::new(0, false);
    let between = vec![Act::Other(Other::Approve(1)), Act::Other(Other::Approve(0))];
    let steps = [
        Step::Act(Act::Wait(120)),
        Step::Read(Read::List),
        Step::Act(Act::Other(Other::Open(0))),
        Step::Act(Act::Write(Write::Forget(0))),
        Step::During(Read::List, 0, between),
    ];
    steps.iter().for_each(|s| rig.step(s).unwrap());
    let list = Answer::List(rig.cached.list_open_prs().unwrap().iter().map(Said::of).collect());
    let asked = Asked { in_two: false, ..rig.asked(rig.host.now(), lock(&rig.floors).clone()) };
    assert_eq!(judge(&asked, &list), Ok(()));
}

// ---- what is told ----

/// All of it happens to #1.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Beside {
    Theirs,
    TheirPush,
    Push,
    /// A comment of mine, after which only the comments are read again.
    Mine,
    /// The same while a page read is out, which the read of the comments waits for.
    Write,
    /// Something is about to ask for it again.
    Forget,
    /// The merge rules ask for it again, and no page has what they read.
    Rules,
    Builds,
    List,
    Wait,
    /// So long that the list is read in full.
    Away,
}

#[derive(Debug, Clone)]
struct PageRead {
    before: Vec<Beside>,
    /// While it is out: before its answer is made, and after.
    out: [Vec<Beside>; 2],
    comments_first: bool,
    then: Vec<Beside>,
}

fn beside(all: &'static [Beside], most: usize) -> BoxedStrategy<Vec<Beside>> {
    prop::collection::vec(prop::sample::select(all), 0..=most).boxed()
}

fn page_read(
    before: BoxedStrategy<Vec<Beside>>,
    meanwhile: &'static [Beside],
    then: &'static [Beside],
) -> BoxedStrategy<PageRead> {
    let out = [beside(meanwhile, 3), beside(meanwhile, 3)];
    (before, out, any::<bool>(), beside(then, 3))
        .prop_map(|(before, out, comments_first, then)| PageRead { before, out, comments_first, then })
        .boxed()
}

/// What of #1 went out of the cache, by the host's stamps.
#[derive(Default)]
struct Told {
    /// The newest that a read gave or that was told.
    known: (u64, u64),
    /// The newest that a list named. The page has it once the reads that are out or due are in.
    owed: Option<(u64, u64)>,
    /// A page read comes by itself.
    due: bool,
    comments_wait: bool,
    /// The commit the page was read at.
    head: u64,
    times: usize,
}

struct Teller {
    rig: Arc<Rig>,
    told: Mutex<Told>,
    /// A page read is out.
    out: Mutex<bool>,
}

impl Teller {
    fn stamp(&self) -> (u64, u64) {
        self.rig.host.held()[&1].updated
    }

    fn hears(&self, told: &mut Told) -> bool {
        let heard = self.rig.cached.take_changed().contains(&1);
        if heard {
            told.known = told.known.max(self.stamp());
            told.due = true;
            told.times += 1;
        }
        heard
    }

    /// How many it gave. Comments ask for the pull request too, where a write made it old.
    fn comments(&self) -> Result<usize, String> {
        lock(&self.rig.host.gave).take();
        let comments = self.rig.cached.comments(1).map_err(|e| format!("{e:#}"))?;
        if let Some(gave) = lock(&self.rig.host.gave).take() {
            let mut told = lock(&self.told);
            told.known = told.known.max(gave);
        }
        Ok(comments.len())
    }

    /// How many comments it had at `at`.
    fn had(&self, at: (u64, u64)) -> usize {
        let history = lock(&self.rig.host.history);
        history
            .iter()
            .filter_map(|(_, h)| h.get(&1))
            .filter(|p| p.updated <= at)
            .map(|p| talk(p).len())
            .max()
            .unwrap_or(0)
    }

    fn act(&self, b: Beside) -> Result<(), String> {
        let (host, cached) = (&self.rig.host, &self.rig.cached);
        match b {
            Beside::Theirs => drop(host.change(1, false, |p| p.comments += 1)),
            Beside::TheirPush => drop(host.change(1, false, |p| p.head += 1)),
            Beside::Mine | Beside::Write => {
                cached.approve(1, "abc").map_err(|e| format!("{e:#}"))?;
                if b == Beside::Write {
                    let mut told = lock(&self.told);
                    (told.comments_wait, told.known) = (true, self.stamp());
                    return Ok(());
                }
                self.comments()?;
                lock(&self.told).known = self.stamp();
            }
            Beside::Push => {
                let _ = host.change(1, false, |p| p.head += 1);
                cached.pushed(1);
                lock(&self.told).due = true;
            }
            Beside::Rules => {
                cached.invalidate_pr(1);
                cached.get_pr(1).map_err(|e| format!("{e:#}"))?;
            }
            Beside::Forget => {
                cached.invalidate_pr(1);
            }
            Beside::Builds => cached.forget_builds(1),
            Beside::Wait => drop(host.clock.fetch_add(31, Ordering::SeqCst)),
            Beside::Away => drop(host.clock.fetch_add(FULL_EVERY.as_secs() + 1, Ordering::SeqCst)),
            Beside::List => {
                let answers = || host.caught_up.load(Ordering::SeqCst) + host.listed.load(Ordering::SeqCst);
                let before = answers();
                cached.list_open_prs().map_err(|e| format!("{e:#}"))?;
                let mut told = lock(&self.told);
                let named = (answers() > before).then(|| self.stamp());
                let news = named.filter(|at| *at > told.known);
                told.owed = told.owed.max(news);
                if self.hears(&mut told) || told.due || *lock(&self.out) {
                    return Ok(());
                }
                if let Some(at) = news {
                    return Err(format!("a change of {at:?} was named and not told"));
                }
                let head = host.held()[&1].head;
                if named.is_some() && told.head != head {
                    let had = told.head;
                    return Err(format!("the page is of push {had}, the list of {head}, and it is not told"));
                }
            }
        }
        Ok(())
    }

    fn page(self: &Arc<Self>, read: &PageRead) -> Result<(), String> {
        let (host, cached) = (&self.rig.host, &self.rig.cached);
        // No read out of here has to catch the list up first, with what happens beside it inside that.
        self.act(Beside::List)?;
        read.before.iter().try_for_each(|b| self.act(*b))?;
        let broken = Arc::new(Mutex::new(Ok(())));
        let happens = |all: &[Beside]| -> InFlight {
            let (me, all, broken) = (self.clone(), all.to_vec(), broken.clone());
            Box::new(move || {
                let went = all.iter().try_for_each(|b| me.act(*b));
                let mut broken = lock(&broken);
                *broken = std::mem::replace(&mut *broken, Ok(())).and(went);
            })
        };
        let [ahead, after] = &read.out;
        let (me, ahead, after) = (self.clone(), happens(ahead), happens(after));
        *lock(&host.on_its_way) = Some(Box::new(move || {
            *lock(&me.out) = true;
            ahead();
            *lock(&me.rig.host.in_flight) = Some((0, after));
        }));
        let text = |e: anyhow::Error| format!("{e:#}");
        // What happens from here on asks for the next.
        lock(&self.told).due = false;
        cached.page_asked(1);
        let first =
            read.comments_first.then(|| cached.comments(1).map(|c| c.len())).transpose().map_err(text)?;
        let pr = cached.get_pr(1).map_err(text)?;
        (*lock(&host.on_its_way), *lock(&host.in_flight)) = (None, None);
        std::mem::replace(&mut *lock(&broken), Ok(()))?;
        *lock(&self.out) = false;
        let gave = lock(&host.history).iter().find_map(|(_, h)| {
            h.get(&1).filter(|p| p.given().updated_on == pr.updated_on).map(|p| p.updated)
        });
        let mut gave = gave.ok_or("it gave a date the host never had")?;
        let mut comments = first.map_or_else(|| self.comments(), Ok)?;
        cached.page_read(1, Some(&pr));
        if std::mem::take(&mut lock(&self.told).comments_wait) {
            (comments, gave) = (self.comments()?, self.stamp());
        }
        {
            let mut told = lock(&self.told);
            if !self.hears(&mut told)
                && !told.due
                && let Some(at) = told.owed.take()
                && (gave < at || comments < self.had(at))
            {
                return Err(format!(
                    "a change of {at:?} was named, the page has {gave:?} and {comments} comments, and it is not told"
                ));
            }
            told.known = told.known.max(gave);
            told.head = pr.source_commit.and_then(|head| head.parse().ok()).ok_or("no commit")?;
        }
        read.then.iter().try_for_each(|b| self.act(*b))
    }
}

/// How often it told of #1 in all.
fn tells(reads: &[PageRead]) -> Result<usize, String> {
    let rig = Rig::new(0, false);
    let teller = Arc::new(Teller { rig, told: Mutex::default(), out: Mutex::default() });
    {
        let mut told = lock(&teller.told);
        (told.known, told.due) = (teller.stamp(), true);
    }
    teller.act(Beside::List)?;
    reads.iter().enumerate().try_for_each(|(i, r)| teller.page(r).map_err(|e| format!("read {i}: {e}")))?;
    let last = PageRead { before: vec![], out: [vec![], vec![]], comments_first: false, then: vec![] };
    teller.page(&last).map_err(|e| format!("the last read: {e}"))?;
    let times = lock(&teller.told).times;
    Ok(times)
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn a_change_that_no_read_gave_is_told(
        reads in {
            use Beside::*;
            const ANY: &[Beside] = &[Theirs, TheirPush, Push, Write, Forget, Builds, List, Wait, Away];
            // Once it waited, a read of what is still kept would catch the list up by itself.
            const NOW: &[Beside] = &[Theirs, TheirPush, Push, Mine, Forget, Rules, Builds, List];
            const THEN: &[Beside] = &[Theirs, TheirPush, Push, Mine, Forget, Rules, Builds, List, Wait, Away];
            prop::collection::vec(page_read(beside(NOW, 3), ANY, THEN), 1..5)
        },
    ) {
        tells(&reads).map_err(TestCaseError::fail)?;
    }

    #[test]
    fn my_own_alone_are_never_told(
        reads in {
            use Beside::*;
            const MEANWHILE: &[Beside] = &[List, Wait, Away];
            const THEN: &[Beside] = &[List, Wait, Away, Mine];
            prop::collection::vec(page_read(Just(vec![Push]).boxed(), MEANWHILE, THEN), 1..5)
        },
    ) {
        prop_assert_eq!(tells(&reads).map_err(TestCaseError::fail)?, 0);
    }
}

/// Told while a read was out, the page was read again and got what that read had left. And the merge rules left an
/// older answer than the list in full that came after them.
#[test]
fn a_page_read_that_is_due_is_not_served_what_is_older() {
    use Beside::*;
    let read = |before: &[Beside], after: &[Beside], comments_first, then: &[Beside]| PageRead {
        before: before.to_vec(),
        out: [vec![], after.to_vec()],
        comments_first,
        then: then.to_vec(),
    };
    assert_eq!(tells(&[read(&[Forget], &[Theirs, List], false, &[])]), Ok(1));
    let mut away = read(&[], &[List, Away], true, &[Rules, Theirs]);
    away.out[0] = vec![Push];
    assert_eq!(tells(&[away]), Ok(1));
}

/// What this found on the day it was written, and what a changed cache got past it, each by hand.
#[test]
fn the_cases_this_was_written_for() {
    use Act::{Lost, Other as O, Wait, Write as W};
    use Step::{Act as A, Read as R};
    let cases = [
        // A page read long before a full read was dated by the catch-up after it.
        vec![
            R(Read::List),
            R(Read::Page(0)),
            R(Read::Comments(0)),
            A(O(Other::Comment(0))),
            A(Wait(700)),
            R(Read::List),
            A(Wait(31)),
            R(Read::List),
            R(Read::Page(0)),
            R(Read::Comments(0)),
        ],
        // The open one of a branch merged, and an older declined one was touched after it.
        vec![
            A(O(Other::Open(2))),
            A(O(Other::Decline(2))),
            A(O(Other::Open(2))),
            R(Read::List),
            R(Read::Branches(4)),
            A(O(Other::Merge(3))),
            A(O(Other::Comment(2))),
            A(Wait(31)),
            R(Read::List),
            R(Read::Branches(4)),
        ],
        // A change that moved nothing, under catch-ups that each read the list in the same second.
        vec![
            A(Wait(121)),
            R(Read::List),
            R(Read::Branches(1)),
            A(O(Other::Silent(0))),
            A(Wait(560)),
            R(Read::Branches(1)),
            R(Read::List),
            A(Wait(60)),
            R(Read::List),
            R(Read::Page(0)),
        ],
        // Comments read before a comment, and their pull request after it.
        vec![
            R(Read::List),
            R(Read::Comments(0)),
            A(O(Other::Comment(0))),
            R(Read::Page(0)),
            A(Wait(31)),
            R(Read::Comments(0)),
        ],
        // An answer that was long on its way, dated by its arrival.
        vec![Step::During(Read::List, 0, vec![O(Other::Commit(0)), Wait(30)]), R(Read::List)],
        // A branch whose only pull request is on another branch now.
        vec![
            R(Read::List),
            R(Read::Branches(1)),
            A(O(Other::Rename(0, 1))),
            A(Wait(31)),
            R(Read::Branches(1)),
        ],
        // Vouched for just before the ten minutes are over: it is still as old as it is.
        vec![
            A(Wait(121)),
            R(Read::List),
            R(Read::Page(0)),
            R(Read::Comments(0)),
            R(Read::Branches(1)),
            A(O(Other::Silent(0))),
            A(Wait(590)),
            R(Read::List),
            A(Wait(29)),
            R(Read::Branches(1)),
            R(Read::Page(0)),
            R(Read::Comments(0)),
        ],
        // A branch's answer taken from the list is as old as the list.
        vec![
            A(Wait(121)),
            R(Read::List),
            A(O(Other::Silent(0))),
            A(Wait(590)),
            R(Read::List),
            R(Read::Branches(1)),
            A(Wait(29)),
            R(Read::Branches(1)),
        ],
        // Two open on one branch, and the newer one merged: the older stands, long unmoved.
        vec![
            A(O(Other::Open(2))),
            A(O(Other::Open(2))),
            A(Wait(300)),
            R(Read::List),
            R(Read::Branch(2)),
            A(O(Other::Merge(3))),
            A(Wait(31)),
            R(Read::List),
            R(Read::Branch(2)),
        ],
        // A stack linked, the one under it taken along.
        vec![
            R(Read::List),
            R(Read::Page(0)),
            R(Read::Branches(3)),
            A(W(Write::Link(1))),
            R(Read::Page(0)),
            R(Read::Branches(3)),
            R(Read::List),
        ],
        // A pull request was opened, and its answer did not come back.
        vec![
            R(Read::List),
            R(Read::Branches(4)),
            A(Lost(Write::Create(2))),
            R(Read::Branch(2)),
            R(Read::Branches(4)),
            R(Read::List),
        ],
        // Approved by somebody since the branch's answer was read, and caught up with.
        vec![
            R(Read::List),
            R(Read::Branch(0)),
            A(O(Other::Approve(0))),
            A(Wait(31)),
            R(Read::List),
            R(Read::Branches(1)),
        ],
        // The same, where this one catch-up was not told who answered.
        vec![
            R(Read::List),
            R(Read::Branch(0)),
            A(O(Other::Approve(0))),
            A(Wait(31)),
            Step::Unread,
            R(Read::List),
            R(Read::Branches(1)),
        ],
        // Approved and read, then written to without a change: what moved since does not name it, so it
        // is read by itself, also on a host that does count an approval as a change.
        vec![A(W(Write::Approve(1))), A(Wait(120)), R(Read::List), A(W(Write::Forget(1))), R(Read::List)],
        // Approved before any reading, and the branch answered from the list.
        vec![A(O(Other::Approve(0))), R(Read::List), R(Read::Branches(1))],
        // My own approval shows in the list, also where it moves nothing.
        vec![A(Wait(121)), R(Read::List), A(W(Write::Approve(0))), R(Read::List)],
        // Found on main 2026-12-17 (seed 93e0dade…): a page read asked after my title write, with my merge landing
        // while it was in flight, showed the old title. One date covered the title and the merge's copy, so the merge,
        // dated later, took the title back; a merge now sets the state alone.
        vec![
            R(Read::Page(2)),
            A(W(Write::Title(0))),
            Step::During(Read::Page(0), 0, vec![W(Write::Merge(0))]),
        ],
    ];
    let failed: Vec<String> = cases
        .iter()
        .flat_map(|c| {
            [(false, false), (true, false), (false, true), (true, true)]
                .map(|(poor, quiet)| run(0, poor, quiet, c))
        })
        .filter_map(Result::err)
        .collect();
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn a_page_never_goes_back_to_a_row_vouched_for_after_it() {
    let rig = Rig::new(0, false);
    // Past what a catch-up asks back for, so it names only what moved since.
    rig.act(Act::Wait(121));
    let steps = [
        Step::Read(Read::List),
        // A change no catch-up sees: the page read after it shows it, the row from before does not.
        Step::Act(Act::Other(Other::Silent(0))),
        Step::Act(Act::Wait(1)),
        Step::Read(Read::Page(0)),
        Step::Act(Act::Wait(31)),
        Step::Read(Read::List),
    ];
    for s in &steps {
        assert_eq!(rig.step(s), Ok(()), "{s:?}");
    }
    assert_eq!(lock(&rig.shown).pages[&1].pr.title, "1");
    // Dated when it was vouched for, the row would be laid on the page and take it back.
    let mut row = lock(&rig.shown).rows[&1].clone();
    assert_eq!(row.title, "0");
    row.as_of = AsOf::asked();
    let history = lock(&rig.host.history).clone();
    assert!(lock(&rig.shown).rows(&[row], &history).is_err());
}

#[test]
fn a_page_read_asked_before_a_merge_and_landing_after_it_takes_nothing_back() {
    let rig = Rig::new(0, false);
    rig.act(Act::Wait(121));
    let steps = [
        Step::Read(Read::Page(0)),
        Step::Act(Act::Wait(1)),
        Step::Act(Act::Write(Write::Merge(0))),
        Step::Act(Act::Wait(1)),
        Step::Late(0),
    ];
    for s in &steps {
        assert_eq!(rig.step(s), Ok(()), "{s:?}");
    }
    let mut shown = lock(&rig.shown);
    assert_eq!(shown.pages[&1].pr.state, PrState::Merged);
    // Put in the page's place as it came, the late read would take the merge back.
    let (first, since) = (shown.first[&1].clone(), shown.pages[&1].since);
    assert_eq!(first.state, PrState::Open);
    shown.pages.insert(1, Page { pr: first, since });
    assert!(shown.hold(1, &lock(&rig.host.history).clone()).is_err());
}

#[test]
fn an_answer_the_host_never_held_in_time_would_fail() {
    let rig = Rig::new(0, false);
    let was = rig.host.held()[&1].said();
    let talked = talk(&rig.host.held()[&1]);
    let ask = || rig.asked(rig.host.now(), lock(&rig.floors).clone());
    let list = Answer::List(rig.host.held().values().map(Pr::said).collect());
    let all = [
        Answer::Page(1, was.clone()),
        Answer::Comments(1, talked),
        Answer::Branch("a", Some(was.clone())),
        list,
    ];
    // Somebody else's comment: the old answer stands for a window and no longer.
    rig.act(Act::Other(Other::Comment(0)));
    rig.act(Act::Wait(29));
    for a in &all {
        assert_eq!(judge(&ask(), a), Ok(()));
    }
    rig.act(Act::Wait(1));
    for a in &all {
        assert!(judge(&ask(), a).is_err(), "{a:?} is a window old");
    }
    // My own write: not a second.
    let rows = || rig.host.held().values().map(Pr::said).collect::<Vec<_>>();
    let before = [Answer::Page(1, rows()[0].clone()), Answer::List(rows())];
    rig.act(Act::Write(Write::Approve(0)));
    for a in &before {
        assert!(judge(&ask(), a).is_err(), "{a:?} is from before the write");
    }
    // What a poorer row says is no answer for a page or a branch, nor a row of a host whose rows are whole.
    let poor = || Said::of(&rig.host.held()[&1].poor());
    for a in [
        Answer::Page(1, poor()),
        Answer::Branch("a", Some(poor())),
        Answer::List(vec![poor(), rows()[1].clone()]),
    ] {
        assert!(judge(&ask(), &a).is_err(), "{a:?} leaves out my approval");
    }
    // A stack I linked: every pull request it names.
    let before = rows();
    rig.act(Act::Write(Write::Link(0)));
    assert!(judge(&ask(), &Answer::Page(1, before[0].clone())).is_err());
    assert!(judge(&ask(), &Answer::Branch("b", Some(before[1].clone()))).is_err());
    // A pull request that is not the branch's, one left out of the list, and one there is none of.
    let now = rows();
    assert!(judge(&ask(), &Answer::Branch("a", Some(now[1].clone()))).is_err());
    assert!(judge(&ask(), &Answer::Branch("a", None)).is_err());
    assert!(judge(&ask(), &Answer::Branch("c", None)).is_ok());
    assert!(judge(&ask(), &Answer::List(now[..1].to_vec())).is_err());
    // What moved nothing stands for as long as a full read does.
    rig.act(Act::Other(Other::Silent(0)));
    let old = Answer::Page(1, now[0].clone());
    rig.act(Act::Wait(599));
    assert_eq!(judge(&ask(), &old), Ok(()));
    rig.act(Act::Wait(1));
    assert!(judge(&ask(), &old).is_err());
}

/// On a host whose lists leave out who answered, the row of one I wrote to may say it. No other may.
#[test]
fn only_a_row_i_wrote_to_may_say_more_than_the_hosts_lists() {
    for quiet in [false, true] {
        let rig = Rig::on(0, true, quiet);
        rig.act(Act::Write(Write::Approve(0)));
        rig.act(Act::Other(Other::Approve(1)));
        let held = rig.host.held();
        let ask = rig.asked(rig.host.now(), lock(&rig.floors).clone());
        let poor = |id| Said::of(&held[&id].poor());
        assert_eq!(judge(&ask, &Answer::List(vec![held[&1].said(), poor(2)])), Ok(()));
        assert_eq!(judge(&ask, &Answer::List(vec![poor(1), poor(2)])), Ok(()));
        assert!(judge(&ask, &Answer::List(vec![poor(1), held[&2].said()])).is_err());
    }
}

#[test]
fn a_page_read_asked_after_my_write_in_the_same_second_shows_it() {
    let rig = Rig::new(0, false);
    rig.act(Act::Wait(121));
    // No time passes: the page, my approval and the page read after it, in one second.
    let steps =
        [Step::Read(Read::Page(0)), Step::Act(Act::Write(Write::Approve(0))), Step::Read(Read::Page(0))];
    for s in &steps {
        assert_eq!(rig.step(s), Ok(()), "{s:?}");
    }
    let mut shown = lock(&rig.shown);
    assert!(shown.pages[&1].pr.approved_by_me());
    // Kept what the page it replaced showed, it would not say it.
    let before = shown.first[&1].clone();
    let page = shown.pages.get_mut(&1).unwrap();
    (page.pr.reviewers, page.pr.approvals) = (before.reviewers, before.approvals);
    let floor = lock(&rig.floors).page[&1];
    assert!(shown.after_write(1, floor, &lock(&rig.host.history).clone()).is_err());
}

// ---- a page as the window reads it, on a repository with an origin ----

/// The page of `feat` as `Session::load_pr` reads it, through the cache the window keeps.
struct Window {
    _tmp: tempfile::TempDir,
    work: std::path::PathBuf,
    git: murdock_core::git::journal::Recording,
    fake: Arc<FakeForge>,
    session: Session,
    clock: Arc<AtomicU64>,
    pr: u64,
}

impl Window {
    fn new() -> Self {
        let (tmp, work, git) = support::repo();
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        let clock = Arc::new(AtomicU64::new(START));
        let now = clock.clone();
        let cached = Cached::new(fake.clone()).with_clock(move || now.load(Ordering::SeqCst));
        support::sh(&work, &["checkout", "-q", "-b", "feat"]);
        let session = Session::over(git.clone(), Arc::new(cached)).unwrap();
        let mut it = Self { _tmp: tmp, work, git, fake, session, clock, pr: 0 };
        it.pushes("one", None);
        it.pr = it.fake.open_as("ann", "feat", "main");
        it.moved("feat", "2026-01-01T01:00:00+00:00");
        it.session.forge.list_open_prs().unwrap();
        it.session.load_pr(it.pr).unwrap();
        it
    }

    /// A push of `feat` by a teammate, at a date the host gives it.
    fn pushes(&self, what: &str, date: Option<&str>) {
        support::commit(&self.work, &format!("{what}.txt"), what, what);
        support::sh(&self.work, &["push", "-q", "-f", "origin", "feat"]);
        if let Some(date) = date {
            self.moved("feat", date);
        }
    }

    fn moved(&self, branch: &str, date: &str) {
        self.fake.set_source_commit(branch, &self.git.rev_parse(branch).unwrap());
        self.fake.moved_at(self.pr.max(1), date);
    }

    /// What the list read `later` tells of.
    fn told(&self, later: u64) -> Vec<u64> {
        self.clock.fetch_add(later, Ordering::SeqCst);
        self.session.forge.list_open_prs().unwrap();
        self.session.forge.take_changed()
    }

    fn asked(&self) -> [usize; 4] {
        ["list_open_prs", "prs_updated_since", "get_pr", "comments"].map(|call| self.fake.calls(call))
    }
}

/// Nobody was there for over ten minutes, so the list is read in full, and no later catch-up asks as far back as the
/// change. To find it out costs that one list.
#[test]
fn a_change_from_while_i_was_away_is_told_once() {
    for what in ["a comment", "a push", "a merge"] {
        let w = Window::new();
        assert_eq!(w.told(31), Vec::<u64>::new(), "nothing happened yet");
        match what {
            "a comment" => {
                w.fake.comment_as("bo", w.pr, "And this?", None);
                w.fake.moved_at(w.pr, "2026-01-01T02:00:00+00:00");
            }
            "a push" => w.pushes("two", Some("2026-01-01T02:00:00+00:00")),
            _ => w.fake.ended(w.pr, PrState::Merged, &w.git.rev_parse("feat").unwrap()),
        }
        let [full, since, prs, comments] = w.asked();
        assert_eq!(w.told(900), [w.pr], "{what}");
        assert_eq!(w.asked(), [full + 1, since, prs, comments], "{what} is found in the one list");
        w.session.load_pr(w.pr).unwrap();
        assert_eq!((w.told(900), w.told(900)), (vec![], vec![]), "{what} is told once");
    }
}

/// My comment has only the comments read again, and they date the page as new as itself.
#[test]
fn a_push_just_before_my_comment_is_told_once() {
    for refreshed in [false, true] {
        let w = Window::new();
        w.pushes("two", Some("2026-01-01T02:00:00+00:00"));
        w.session.forge.approve(w.pr, "abc").unwrap();
        w.fake.moved_at(w.pr, "2026-01-01T02:00:01+00:00");
        if refreshed {
            w.session.forge.invalidate_cache();
        }
        w.session.forge.comments(w.pr).unwrap();
        assert_eq!(w.told(31), [w.pr], "the cache let go of: {refreshed}");
        w.session.load_pr(w.pr).unwrap();
        assert_eq!((w.told(31), w.told(900)), (vec![], vec![]));
    }
}

/// Neither a write nor a push of my own is a teammate's change, however long I am away after it.
#[test]
fn my_own_are_not_told_when_i_come_back() {
    for what in ["a push", "a comment", "a comment while the page is read"] {
        let w = Window::new();
        let forge = &w.session.forge;
        let comments = || {
            forge.approve(w.pr, "abc").unwrap();
            w.fake.moved_at(w.pr, "2026-01-01T02:00:00+00:00");
        };
        match what {
            "a push" => {
                w.pushes("mine", Some("2026-01-01T02:00:00+00:00"));
                forge.pushed(w.pr);
                w.session.load_pr(w.pr).unwrap();
            }
            "a comment" => comments(),
            _ => {
                forge.invalidate_pr(w.pr);
                forge.page_asked(w.pr);
                let pr = forge.get_pr(w.pr).unwrap();
                comments();
                forge.page_read(w.pr, Some(&pr));
            }
        }
        forge.comments(w.pr).unwrap();
        assert_eq!((w.told(31), w.told(900)), (vec![], vec![]), "{what}");
    }
}

/// Whoever closed it, no list has it from then on, so only what its page has can say whether that is news.
#[test]
fn one_that_closes_is_told_once_wherever_no_list_was_kept_and_never_where_i_closed_it() {
    let merged = |w: &Window| w.fake.ended(w.pr, PrState::Merged, &w.git.rev_parse("feat").unwrap());
    let w = Window::new();
    merged(&w);
    w.session.forge.invalidate_cache();
    assert_eq!(w.told(1), [w.pr], "after a refresh");
    w.session.load_pr(w.pr).unwrap();
    assert_eq!(w.told(900), Vec::<u64>::new());

    let w = Window::new();
    w.session.forge.invalidate_cache();
    w.session.forge.list_open_prs().unwrap();
    w.session.forge.page_asked(w.pr);
    let pr = w.session.forge.get_pr(w.pr).unwrap();
    merged(&w);
    assert_eq!(w.told(900), Vec::<u64>::new(), "the page is still being read");
    w.session.forge.page_read(w.pr, Some(&pr));
    assert_eq!(w.session.forge.take_changed(), [w.pr], "it was read open");
    assert_eq!(w.session.forge.get_pr(w.pr).unwrap().state, PrState::Merged, "and is read again");

    for merge in [false, true] {
        let w = Window::new();
        let forge = &w.session.forge;
        match merge {
            true => drop(forge.merge(w.pr, &MergeRequest::default()).unwrap()),
            false => drop(forge.decline(w.pr, None).unwrap()),
        }
        assert_eq!(w.told(900), Vec::<u64>::new(), "mine, and the page not read again yet");
        w.session.load_pr(w.pr).unwrap();
        assert_eq!(w.told(900), Vec::<u64>::new(), "mine, a merge: {merge}");
    }
}
