pub mod access;
pub mod answers;
pub mod artifacts;
pub mod avatar;
pub mod bitbucket;
pub mod cache;
pub mod charts;
pub mod directory;
pub mod downloads;
pub mod expiry;
pub mod fake;
pub mod filter;
pub mod github;
pub mod gitlab;
pub mod kept;
pub mod lately;
pub mod local;
pub mod markup;
pub mod page;
pub mod post;
pub mod probe;
pub mod registry;
pub mod rules;
pub mod unbuilt;
pub mod url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Auth,
    Scope,
    NotFound,
    Network,
    Timeout,
    Limited,
    Host,
    Other,
}

/// The status a host refused with, whichever host it was.
fn status(cause: &(dyn std::error::Error + 'static)) -> Option<u16> {
    (cause.downcast_ref::<bitbucket::HttpError>().map(|h| h.status))
        .or(cause.downcast_ref::<github::HttpError>().map(|h| h.status))
        .or(cause.downcast_ref::<gitlab::HttpError>().map(|h| h.status))
        .or(cause.downcast_ref::<murdock_jira::HttpError>().map(|h| h.status))
}

impl ErrorKind {
    pub fn of(e: &anyhow::Error) -> Self {
        for cause in e.chain() {
            if let Some(again) = cause.downcast_ref::<cache::Remembered>() {
                return again.kind;
            }
            if let Some(expired) = cause.downcast_ref::<expiry::Expired>() {
                return expired.kind();
            }
            if cause.downcast_ref::<expiry::Limited>().is_some()
                || cause.downcast_ref::<murdock_bitbucket::RateLimited>().is_some()
            {
                return ErrorKind::Limited;
            }
            if let Some(t) = cause.downcast_ref::<murdock_http::Transport>() {
                return if t.timed_out { ErrorKind::Timeout } else { ErrorKind::Network };
            }
            if cause.downcast_ref::<github::HttpError>().is_some_and(|http| http.rate_limited()) {
                return ErrorKind::Limited;
            }
            if let Some(status) = status(cause) {
                return match status {
                    401 => ErrorKind::Auth,
                    403 => ErrorKind::Scope,
                    404 => ErrorKind::NotFound,
                    429 => ErrorKind::Limited,
                    _ => ErrorKind::Host,
                };
            }
            if let Some(t) = cause.downcast_ref::<answers::Transport>() {
                return if matches!(t.error, ureq::Error::Timeout(_)) {
                    ErrorKind::Timeout
                } else {
                    ErrorKind::Network
                };
            }
        }
        ErrorKind::Other
    }

    pub fn refused(e: &anyhow::Error) -> bool {
        e.chain().any(|c| {
            status(c).is_some_and(|s| (400..500).contains(&s) && s != 408)
                || c.is::<murdock_http::ActionRefused>()
                || c.is::<Moved>()
                || c.is::<Unsupported>()
                || c.is::<crate::review::attachments::StaysHere>()
                || c.is::<expiry::Expired>()
                || c.is::<expiry::Limited>()
                || c.is::<murdock_bitbucket::RateLimited>()
        })
    }

    /// No answer, or one from a host in trouble. The host may have taken the request all the same.
    pub fn lost(e: &anyhow::Error) -> bool {
        let silent = match Self::of(e) {
            ErrorKind::Network | ErrorKind::Timeout => true,
            ErrorKind::Host => !Self::refused(e),
            _ => false,
        };
        silent && !e.is::<NotSent>()
    }

    /// The host did not answer what was asked, or was not asked. The others are its answer about the thing itself.
    pub fn is_silence(self) -> bool {
        !matches!(self, ErrorKind::NotFound | ErrorKind::Other)
    }

    pub fn is_credentials(self) -> bool {
        matches!(self, ErrorKind::Auth | ErrorKind::Scope)
    }
}

use std::collections::HashMap;
use std::fmt;
use std::ops::Range;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::fuzzy::{self, Field};

pub use post::{Before, Posting, Unsure};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    Local,
    Bitbucket,
    GitHub,
    GitLab,
}

impl ProviderKind {
    pub const ALL: [ProviderKind; 3] = [ProviderKind::Bitbucket, ProviderKind::GitHub, ProviderKind::GitLab];

    pub fn from_host(host: &str) -> Option<Self> {
        let h = host.to_ascii_lowercase();
        if h.contains("bitbucket") {
            Some(Self::Bitbucket)
        } else if h.contains("github") {
            Some(Self::GitHub)
        } else if h.contains("gitlab") {
            Some(Self::GitLab)
        } else {
            None
        }
    }
}

impl ProviderKind {
    pub fn label(self) -> &'static str {
        registry::info(self).label
    }

    /// What becomes of a pull request that is declined, or of `many`, for whoever is asked before it is. `off`: its
    /// branch goes on origin too.
    pub fn after_decline(self, many: bool, off: bool) -> &'static str {
        match (self, many, off) {
            (Self::Bitbucket, false, false) => {
                "Bitbucket cannot reopen it: the work would need a new pull request. The branch and its commits stay."
            }
            (Self::Bitbucket, false, true) => {
                "Bitbucket cannot reopen it: the work would need a new pull request. Your branch here stays."
            }
            (Self::Bitbucket, true, false) => {
                "Bitbucket cannot reopen them: the work would need new pull requests. The branches and their commits stay."
            }
            (Self::Bitbucket, true, true) => {
                "Bitbucket cannot reopen them: the work would need new pull requests. Your branches here stay."
            }
            (_, false, false) => "The branch and its commits stay, and it can be reopened on the host.",
            (_, false, true) => {
                "Your branch here stays. Once it is pushed again, the pull request can be reopened on the host."
            }
            (_, true, false) => "The branches and their commits stay, and they can be reopened on the host.",
            (_, true, true) => {
                "Your branches here stay. Once they are pushed again, the pull requests can be reopened on the host."
            }
        }
    }

    /// How a comment there links to another pull request of the repository.
    pub fn links_to(self, id: u64) -> String {
        match self {
            Self::Bitbucket => format!("pull request #{id}"),
            Self::GitLab => format!("!{id}"),
            Self::GitHub | Self::Local => format!("#{id}"),
        }
    }

    /// Whether a reviewer asked on a draft hears of it at once. Bitbucket waits until it is ready.
    pub fn tells_on_drafts(self) -> bool {
        matches!(self, Self::GitHub | Self::GitLab)
    }

    /// The public host that its pages are on.
    pub fn web(self) -> Option<&'static str> {
        match self {
            Self::Local => None,
            Self::Bitbucket => Some("bitbucket.org"),
            Self::GitHub => Some("github.com"),
            Self::GitLab => Some("gitlab.com"),
        }
    }

    /// Whether a connection's `host` is the public one, which it need not name.
    pub fn is_public(self, host: Option<&str>) -> bool {
        let public = match self {
            Self::Local => return false,
            Self::Bitbucket => "api.bitbucket.org",
            Self::GitHub => "github.com",
            Self::GitLab => "gitlab.com",
        };
        host.is_none_or(|h| h.trim_end_matches('/') == public)
    }

    /// Whether its own pages draw a Mermaid chart. One that does not is sent none (`charts`).
    pub fn draws_charts(self) -> bool {
        self != Self::Bitbucket
    }
}

impl fmt::Display for ProviderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ProviderKind::Local => "local",
            ProviderKind::Bitbucket => "bitbucket",
            ProviderKind::GitHub => "github",
            ProviderKind::GitLab => "gitlab",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequest {
    pub id: u64,
    pub title: String,
    pub description: String,
    pub description_raw: Option<String>,
    pub state: PrState,
    pub author: String,
    pub author_is_me: bool,
    pub author_avatar: Option<String>,
    pub source_branch: String,
    pub source_commit: Option<String>,
    pub source_url: Option<String>,
    /// Its source branch is in another repository.
    pub from_fork: bool,
    pub destination_branch: String,
    pub draft: bool,
    pub comment_count: u64,
    pub approvals: u64,
    pub reviewer_is_me: bool,
    pub reviewers: Vec<Reviewer>,
    pub created_on: String,
    pub updated_on: String,
    pub url: Option<String>,
    pub tracker: Option<Tracker>,
    pub merge_commit: Option<String>,
    /// The merge that put `merge_commit` on the destination, where the host squashed it first (GitLab).
    pub joined_by: Option<String>,
    /// Of a declined one, as far as the host says it.
    pub declined: Option<Declined>,
    /// Where the destination stood just before it merged, or some time before that (`docs/hosts.md`). Only
    /// Bitbucket is known to say it.
    pub destination_commit: Option<String>,
    pub stack: Option<HostStack>,
    pub partial: bool,
    /// When the host gave this copy: the moment it was asked for it (`cache` dates what it serves,
    /// and a catch-up that vouches for it again leaves the date). Two copies of one pull request — a
    /// list row and a page — are told apart by it (`PrStore`).
    #[serde(skip)]
    pub as_of: AsOf,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Declined {
    pub by: Option<String>,
    /// Only Bitbucket keeps it apart. Elsewhere it is a comment.
    pub why: Option<String>,
}

impl Declined {
    pub fn said(&self) -> String {
        self.why.as_ref().map_or(self.who(), |why| format!("{}: {why}", self.who()))
    }

    pub fn who(&self) -> String {
        self.by.as_ref().map_or("Declined".into(), |by| format!("Declined by {by}"))
    }
}

/// When an answer was asked for, as the order this program asked in: no clock, so one set back or
/// two answers in one second change nothing. Undated (`Default`, 0) where nothing dated it, which is
/// older than anything dated. It says how old a copy is, not what the pull request is, so two copies
/// that say the same are equal whatever their dates.
#[derive(Debug, Clone, Copy, Default)]
pub struct AsOf(u64);

impl PartialEq for AsOf {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for AsOf {}

/// The order answers were asked in, across every cache of this program.
static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl AsOf {
    /// Asked now: later than every answer asked before it. Taken before the host is asked, so a
    /// write's own answer and anything asked after it are newer than what was shown before it.
    pub fn asked() -> Self {
        Self(ASKED.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1)
    }

    /// Asked after `other`.
    pub fn is_after(self, other: Self) -> bool {
        self.0 > other.0
    }
}

/// One copy of each pull request's shared facts, of one repository — title, state, draft flag, comment
/// count and who answered — whatever read them: a list row, a page, the host saying it merged
/// (`docs/optimistic.md`, "One pull request, one copy"). Every copy read lands here (`land`), and the
/// rows and pages are drawn from it (`show`). A guess is laid on after `show`, never landed. What only a
/// page's own read holds (its description, the head it was read at, where comments sit) is the page's.
#[derive(Debug, Clone, Default)]
pub struct PrStore {
    held: std::collections::HashMap<u64, Held>,
    /// Merges heard of before any copy of the pull request landed: its first copy lands merged.
    merged: std::collections::HashSet<u64>,
}

/// A pull request's shared facts and when each part was asked for.
#[derive(Debug, Clone)]
struct Held {
    pr: PullRequest,
    /// The title, state, draft flag and comment count.
    at: AsOf,
    /// Who answered, from the last copy that could say it: a `partial` copy says nothing of it.
    answered: Option<AsOf>,
    /// When the last copy read after it merged was asked for: it says where it went to, which the merge may change.
    landed: Option<AsOf>,
}

impl PrStore {
    /// A copy read lands: each part is what the copy asked for last says of it (`AsOf::is_after`), so a
    /// read asked before a write and landing after it takes nothing back, and one asked after a write
    /// shows it however soon it comes. Merged is the host's last word: no copy takes it back. True when
    /// what is drawn changed.
    pub fn land(&mut self, pr: &PullRequest) -> bool {
        let Some(h) = self.held.get_mut(&pr.id) else {
            let answered = (!pr.partial).then_some(pr.as_of);
            let landed = (pr.state == PrState::Merged).then_some(pr.as_of);
            let mut pr = pr.clone();
            if self.merged.remove(&pr.id) {
                pr.state = PrState::Merged;
            }
            self.held.insert(pr.id, Held { at: pr.as_of, answered, landed, pr });
            return true;
        };
        let before = h.pr.clone();
        if pr.as_of.is_after(h.at) {
            h.pr.title.clone_from(&pr.title);
            if h.pr.state != PrState::Merged {
                h.pr.state = pr.state;
            }
            h.pr.draft = pr.draft;
            h.pr.comment_count = pr.comment_count;
            h.at = pr.as_of;
        }
        if pr.state == PrState::Merged {
            h.pr.state = PrState::Merged;
            if h.landed.is_none_or(|a| pr.as_of.is_after(a)) {
                h.pr.destination_branch.clone_from(&pr.destination_branch);
                h.pr.stack = pr.stack.clone().or(h.pr.stack.take());
                h.landed = Some(pr.as_of);
            }
        }
        if !pr.partial && h.answered.is_none_or(|a| pr.as_of.is_after(a)) {
            h.pr.reviewers.clone_from(&pr.reviewers);
            (h.pr.approvals, h.pr.reviewer_is_me, h.pr.partial) = (pr.approvals, pr.reviewer_is_me, false);
            h.answered = Some(pr.as_of);
        }
        if !h.at.is_after(pr.as_of) && (pr.declined.is_some() || !h.pr.state.is_declined()) {
            h.pr.declined.clone_from(&pr.declined);
        }
        if h.pr.merge_commit.is_none() {
            h.pr.merge_commit.clone_from(&pr.merge_commit);
        }
        before != h.pr
    }

    /// The host said it merged `id`: its state, and nothing else, which nobody read then. One not
    /// held yet lands merged when its first copy does. True when that changed what is drawn.
    pub fn merged(&mut self, id: u64) -> bool {
        match self.held.get_mut(&id) {
            Some(h) => std::mem::replace(&mut h.pr.state, PrState::Merged) != PrState::Merged,
            None => {
                self.merged.insert(id);
                false
            }
        }
    }

    /// `pr` drawn with the facts held of it. It keeps its own who-answered where no copy said it.
    pub fn show(&self, pr: &mut PullRequest) {
        let Some(h) = self.held.get(&pr.id) else { return };
        pr.title.clone_from(&h.pr.title);
        pr.state = h.pr.state;
        pr.draft = h.pr.draft;
        pr.comment_count = h.pr.comment_count;
        if h.answered.is_some() {
            pr.reviewers.clone_from(&h.pr.reviewers);
            (pr.approvals, pr.reviewer_is_me, pr.partial) = (h.pr.approvals, h.pr.reviewer_is_me, false);
        }
        if h.landed.is_some() {
            pr.destination_branch.clone_from(&h.pr.destination_branch);
            pr.stack = h.pr.stack.clone().or(pr.stack.take());
        }
        if h.pr.declined.is_some() {
            pr.declined.clone_from(&h.pr.declined);
        }
        if h.pr.merge_commit.is_some() {
            pr.merge_commit.clone_from(&h.pr.merge_commit);
        }
        pr.as_of = h.at;
    }

    /// The facts held of `id`, as last drawn.
    pub fn get(&self, id: u64) -> Option<&PullRequest> {
        self.held.get(&id).map(|h| &h.pr)
    }
}

/// The host's own stack a pull request sits in. A member keeps the branch under it as its
/// destination, merged or not: `base` is where the stack lands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostStack {
    pub number: u64,
    pub position: u32,
    pub size: u32,
    pub base: String,
}

/// On an error met before the request left: the host was never asked, so nothing may still merge
/// (`rules::settle`) or have gone through.
#[derive(Debug)]
pub struct NotSent;

impl fmt::Display for NotSent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("it was not sent")
    }
}

pub(crate) fn unsent<T>(read: anyhow::Result<T>) -> anyhow::Result<T> {
    read.map_err(|e| if ErrorKind::lost(&e) { e.context(NotSent) } else { e })
}

/// What a host answered to a merge it did not refuse. Neither says a pull request landed: only a read
/// of the host after it does (`rules::settle`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeAnswer {
    /// The host says it merged.
    Done,
    /// The host took the request and has not merged: pending, still at it. Its reason, for the steps.
    Later(String),
    /// It stands in the host's merge queue.
    Queued,
}

/// What the host merges together: where it lands and the open pull requests, bottom first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostGroup {
    pub stack: Option<u64>,
    pub base: String,
    pub open: Vec<u64>,
}

impl HostGroup {
    /// What a merge of `top` takes with it. None once `top` is no longer open.
    pub fn through(&self, top: u64) -> Option<&[u64]> {
        self.open.iter().position(|id| *id == top).map(|at| &self.open[..=at])
    }

    /// Says what the host's stack would merge instead of the plan, and the way out.
    pub(crate) fn differs(&self, host: &str, ids: &[u64], base: &str) -> anyhow::Error {
        let list = |ids: &[u64]| {
            let names: Vec<String> = ids.iter().map(|id| format!("#{id}")).collect();
            crate::text::and(&names.iter().map(String::as_str).collect::<Vec<_>>())
        };
        let would = ids.last().and_then(|top| self.through(*top)).unwrap_or(&self.open);
        match (self.stack, ids) {
            (None, [id]) => {
                anyhow::anyhow!("#{id} now targets {} instead of {base}. Review the merge again.", self.base)
            }
            (Some(n), _) => anyhow::anyhow!(
                "{host} stack {n} would merge {} into {}. The plan merges {} into {base}. Run `gh stack unstack {n}`, then try again.",
                list(would),
                self.base,
                list(ids)
            ),
            (None, _) => anyhow::anyhow!(
                "{host} has no matching stack for {} into {base}. Check the destination and link the pull requests again.",
                list(ids)
            ),
        }
    }
}

/// One pull request as a host shows it to a link.
#[derive(Debug, Clone)]
pub(crate) struct Linkable {
    pub id: u64,
    pub open: bool,
    pub into: String,
    pub branch: String,
    pub stack: Option<u64>,
}

/// What to send a host that keeps stacks so that `line`, bottom first, is one stack on `base`: the
/// stack to add to, where it has one, and the pull requests to send, none when it is so already.
/// It refuses whatever the host could only link as something other than `line` on `base`. `held`
/// reads the stack some of the line already sit in.
pub(crate) fn to_link(
    host: &str,
    line: &[Linkable],
    base: &str,
    held: impl FnOnce(u64) -> Result<HostGroup>,
) -> Result<(Option<u64>, Vec<u64>)> {
    let ids: Vec<u64> = line.iter().map(|pr| pr.id).collect();
    let mut group = None;
    let mut linked = 0;
    let mut expected = base;
    for (index, pr) in line.iter().enumerate() {
        let id = pr.id;
        anyhow::ensure!(pr.open, "#{id} is no longer open.");
        anyhow::ensure!(
            pr.into == expected,
            "#{id} now targets {} instead of {expected}. Review the merge again.",
            pr.into
        );
        expected = &pr.branch;
        if let Some(n) = pr.stack {
            anyhow::ensure!(
                linked == index && *group.get_or_insert(n) == n,
                "#{id} belongs to another {host} stack. Run `gh stack unstack {n}` before linking it here."
            );
            linked += 1;
        }
    }
    if let Some(n) = group {
        let held = held(n)?;
        // More may sit above a stack that holds them all. One that grows must end at its last.
        let same = if linked == ids.len() { held.through(ids[linked - 1]) } else { Some(&held.open[..]) };
        if held.base != base || same != Some(&ids[..linked]) {
            return Err(held.differs(host, &ids, base));
        }
    }
    Ok((group, if ids.len() >= 2 { ids[linked..].to_vec() } else { Vec::new() }))
}

impl PullRequest {
    /// Its own newest commit is `id`.
    pub fn was_at(&self, id: &str) -> bool {
        self.source_commit.as_deref().is_some_and(|head| crate::git::same_commit(head, id))
    }

    pub fn asks(&self, id: &str) -> bool {
        self.reviewers.iter().any(|r| r.id.as_deref() == Some(id))
    }

    /// Where a merge of this pull request lands, or landed: the base of the host's stack it sits in,
    /// else its own destination. The one place that is asked.
    pub fn lands_on(&self) -> &str {
        self.stack.as_ref().map_or(&self.destination_branch, |stack| &stack.base)
    }

    /// The branch it is shown to go to: a merged one in a stack keeps the one under it as its destination on GitHub.
    pub fn goes_to(&self) -> &str {
        if self.state == PrState::Merged { self.lands_on() } else { &self.destination_branch }
    }

    pub fn is_at(&self, head: Option<&str>) -> bool {
        matches!((self.source_commit.as_deref(), head), (Some(now), Some(read)) if crate::git::same_commit(now, read))
    }

    /// Whether it is what `branch` here opened. That name in somebody else's fork is another branch.
    pub fn is_of(&self, branch: &str) -> bool {
        self.source_branch == branch && !self.is_strangers()
    }

    /// From a repository that is neither origin nor mine, so never the pull request of a branch here.
    pub fn is_strangers(&self) -> bool {
        self.from_fork && !self.author_is_me
    }

    /// The branch here that it is from. A stranger's is from none, whatever has its name.
    pub fn branch_here(&self) -> Result<&str> {
        let (id, b, who) = (self.id, &self.source_branch, &self.author);
        anyhow::ensure!(
            !self.is_strangers(),
            "#{id} is from {b} in {who}'s own repository, which no branch here is; nothing was done"
        );
        Ok(b)
    }

    pub fn written(&self) -> &str {
        self.description_raw.as_deref().unwrap_or(&self.description)
    }

    /// My name and picture as my comments show them: as one of mine does, else as the pull request names me,
    /// else as the host does (`Forge::signs_as`).
    pub fn me(&self, comments: &[Comment], signed_in: Option<&Person>) -> (String, Option<String>) {
        let mine = || comments.iter().filter(|c| c.author_is_me && !c.pending);
        let asked = self.reviewers.iter().find(|r| r.is_me);
        let name = mine().map(|c| c.author.clone()).next();
        let name = name
            .or_else(|| self.author_is_me.then(|| self.author.clone()))
            .or_else(|| asked.map(|r| r.name.clone()))
            .or_else(|| signed_in.map(|p| p.name.clone()));
        let avatar = mine()
            .find_map(|c| c.author_avatar.clone())
            .or_else(|| self.author_avatar.clone().filter(|_| self.author_is_me))
            .or_else(|| asked?.avatar.clone())
            .or_else(|| signed_in?.avatar.clone());
        (name.unwrap_or_else(|| "You".into()), avatar)
    }

    pub fn approved_by_me(&self) -> bool {
        self.reviewers.iter().any(|r| r.is_me && r.approved)
    }

    pub fn changes_requested_by_me(&self) -> bool {
        self.reviewers.iter().any(|r| r.is_me && r.changes_requested)
    }

    /// A teammate's, open and ready, and my review is asked for and not given: what a row calls "review
    /// requested".
    pub fn waits_on_my_review(&self) -> bool {
        let asked = || self.reviewers.iter().any(|r| r.is_me && r.unanswered());
        self.state == PrState::Open && !self.draft && !self.author_is_me && asked()
    }

    pub fn approvers(&self) -> Vec<&str> {
        self.reviewers.iter().filter(|r| r.approved).map(|r| r.name.as_str()).collect()
    }

    pub fn objectors(&self) -> Vec<&str> {
        self.reviewers.iter().filter(|r| r.changes_requested).map(|r| r.name.as_str()).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Build {
    pub name: String,
    pub state: BuildState,
    pub url: Option<String>,
    pub description: Option<String>,
    pub updated_on: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<RunLink>,
    /// `None` where the host did not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ran_on: Option<RanOn>,
}

/// The commit a build ran on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RanOn {
    Commit(String),
    /// One the host made of a commit of the pull request and its target (`Forge::is_merge_of`).
    Merge(String),
}

impl Build {
    /// A build that says no more than its name and how it went.
    pub fn new(name: &str, state: BuildState) -> Build {
        Build {
            name: name.into(),
            state,
            url: None,
            description: None,
            updated_on: String::new(),
            links: Vec::new(),
            ran_on: None,
        }
    }
}

/// A page a build points to besides its own: a preview, say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunLink {
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiRun {
    pub id: String,
    pub name: String,
    pub state: BuildState,
    pub done: bool,
    pub url: Option<String>,
    pub steps: Vec<CiStep>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiStep {
    pub id: String,
    pub name: String,
    pub state: BuildState,
    pub done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestFailure {
    pub step: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

pub fn log_tail(log: &str, lines: Option<usize>) -> String {
    let mut out: Vec<String> = log.lines().map(plain_log_line).collect();
    if lines.is_some() {
        cut_after_github_last_error(&mut out);
    }
    if let Some(n) = lines
        && out.len() > n
    {
        out.drain(..out.len() - n);
    }
    out.join("\n")
}

const GITHUB_ERROR_MARK: &str = "##[error]";
const LINES_KEPT_AFTER_GITHUB_ERROR: usize = 2;

fn cut_after_github_last_error(lines: &mut Vec<String>) {
    if let Some(last) = lines.iter().rposition(|l| l.starts_with(GITHUB_ERROR_MARK)) {
        lines.truncate(last + 1 + LINES_KEPT_AFTER_GITHUB_ERROR);
    }
}

fn plain_log_line(line: &str) -> String {
    let line = after_stamp(line).map_or(line, without_gitlab_stream_mark);
    without_escapes(line.rsplit('\r').find(|s| !s.is_empty()).unwrap_or(""))
}

/// `text` without what tells a terminal its colours. One that was never ended ends with its line.
pub fn without_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.next_if(|c| *c != '\n') {
            Some('[') => skip_ansi_csi(&mut chars),
            Some(']') => skip_ansi_osc(&mut chars),
            // As `ESC ( B`, which picks the letters.
            Some(' '..='/') => while chars.next_if(|c| (' '..='~').contains(c)).is_some_and(|c| c <= '/') {},
            _ => {}
        }
    }
    out
}

fn skip_ansi_csi(chars: &mut std::iter::Peekable<impl Iterator<Item = char>>) {
    let final_byte = '@'..='~';
    while chars.next_if(|c| *c != '\n').is_some_and(|c| !final_byte.contains(&c)) {}
}

fn skip_ansi_osc(chars: &mut std::iter::Peekable<impl Iterator<Item = char>>) {
    const BEL: char = '\u{7}';
    const ESC: char = '\u{1b}';
    while let Some(c) = chars.next_if(|c| *c != '\n') {
        if c == BEL || (c == ESC && chars.next_if_eq(&'\\').is_some()) {
            break;
        }
    }
}

fn after_stamp(line: &str) -> Option<&str> {
    let (stamp, rest) = line.split_once(' ')?;
    let b = stamp.as_bytes();
    let is_stamp = b.len() >= 20
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[10] == b'T'
        && stamp.ends_with('Z');
    is_stamp.then_some(rest)
}

fn without_gitlab_stream_mark(line: &str) -> &str {
    let mark = line.as_bytes();
    if mark.len() >= 3 && mark[..2].iter().all(u8::is_ascii_digit) && matches!(mark[2], b'O' | b'E') {
        let skip = if mark.get(3) == Some(&b'+') { 4 } else { 3 };
        return line[skip..].strip_prefix(' ').unwrap_or(&line[skip..]);
    }
    line
}

pub fn seconds_between(start: Option<&str>, end: Option<&str>) -> Option<u64> {
    let parse = |s: &str| chrono::DateTime::parse_from_rfc3339(s).ok().map(|t| t.with_timezone(&chrono::Utc));
    let start = parse(start?)?;
    let end = match end {
        Some(e) => parse(e)?,
        None => chrono::Utc::now(),
    };
    u64::try_from((end - start).num_seconds()).ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildState {
    Passed,
    Failed,
    Running,
    Stopped,
    Unknown,
}

impl BuildState {
    pub fn label(self) -> &'static str {
        match self {
            BuildState::Passed => "passed",
            BuildState::Failed => "failed",
            BuildState::Running => "running",
            BuildState::Stopped => "stopped",
            BuildState::Unknown => "unknown",
        }
    }

    fn weight(self) -> u8 {
        match self {
            BuildState::Failed => 4,
            BuildState::Stopped => 3,
            BuildState::Running => 2,
            BuildState::Unknown => 1,
            BuildState::Passed => 0,
        }
    }
}

/// "Carla Mendes asks for changes", of whoever does.
pub fn objection<S: AsRef<str>>(who: &[S]) -> Option<String> {
    let name = |i: usize| who[i].as_ref();
    Some(match who.len() {
        0 => return None,
        1 => format!("{} asks for changes", name(0)),
        2 => format!("{} and {} ask for changes", name(0), name(1)),
        n => format!("{} and {} others ask for changes", name(0), n - 1),
    })
}

pub fn build_summary(builds: &[Build]) -> Option<(String, BuildState)> {
    let worst = builds.iter().map(|b| b.state).max_by_key(|s| s.weight())?;
    let n = builds.iter().filter(|b| b.state == worst).count();
    let builds_word = |n: usize| if n == 1 { "build" } else { "builds" };
    let text = match worst {
        BuildState::Passed => format!("{} passed", builds_word(builds.len())),
        state => format!("{n} {} {}", builds_word(n), state.label()),
    };
    Some((text, worst))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reviewer {
    pub id: Option<String>,
    pub name: String,
    pub approved: bool,
    pub changes_requested: bool,
    /// The host asks them once more, after the verdict above. The verdict still counts for the merge.
    pub asked_again: bool,
    pub is_me: bool,
    pub avatar: Option<String>,
}

impl Reviewer {
    pub fn unanswered(&self) -> bool {
        self.asked_again || !(self.approved || self.changes_requested)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrState {
    Open,
    Merged,
    Declined,
    Superseded,
    Unknown,
}

impl PrState {
    pub fn stands_for_branch(self) -> bool {
        matches!(self, PrState::Open | PrState::Merged)
    }

    /// Ended and not merged.
    pub fn is_declined(self) -> bool {
        matches!(self, PrState::Declined | PrState::Superseded)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatePr {
    pub source_branch: String,
    pub destination_branch: String,
    pub title: String,
    pub description: String,
    pub draft: bool,
    /// Its branch is a base (`stack::bases::Keep`): a host told so as it opens deletes none once it merges.
    pub stays: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub id: u64,
    pub author: String,
    /// The host's id for the author's account, where it gives one: two people can share a name.
    pub author_id: Option<String>,
    pub author_is_me: bool,
    pub author_avatar: Option<String>,
    /// Text a person reads, never the host's markup (`markup::html_to_text`).
    pub body: String,
    pub body_raw: Option<String>,
    pub kept: bool,
    pub created_on: String,
    pub edited: bool,
    pub parent: Option<u64>,
    pub deleted: bool,
    pub inline: Option<InlineAnchor>,
    pub pending: bool,
    pub resolved: bool,
}

pub fn conversations<'a>(comments: &[&'a Comment]) -> Vec<(u64, Vec<&'a Comment>)> {
    let by_id: HashMap<u64, &Comment> = comments.iter().map(|c| (c.id, *c)).collect();
    let root = |c: &Comment| {
        let mut at = c;
        for _ in 0..comments.len() {
            match at.parent.and_then(|p| by_id.get(&p)) {
                Some(up) => at = up,
                None => break,
            }
        }
        at.id
    };
    let mut out: Vec<(u64, Vec<&Comment>)> = Vec::new();
    for c in comments {
        let root = root(c);
        match out.iter_mut().find(|(id, _)| *id == root) {
            Some((_, said)) if c.id == root => said.insert(0, c),
            Some((_, said)) => said.push(c),
            None => out.push((root, vec![c])),
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewComment {
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline: Option<InlineAnchor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<ReadAt>,
}

impl NewComment {
    pub fn on(&self) -> Result<CommentOn> {
        match (self.parent, &self.inline) {
            (Some(parent), _) => Ok(CommentOn::Reply(parent)),
            (None, Some(a)) => CommentOn::line(a.clone(), self.head.as_ref()),
            (None, None) => Ok(CommentOn::Change),
        }
    }

    pub fn lost(&self) -> bool {
        self.inline.as_ref().is_some_and(|a| a.to.is_none() && a.from.is_none())
    }

    pub fn reply(parent: u64, body: impl Into<String>) -> Self {
        NewComment { parent: Some(parent), ..Self::general(body) }
    }

    pub fn general(body: impl Into<String>) -> Self {
        NewComment { body: body.into(), inline: None, parent: None, head: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Approve,
    RequestChanges,
}

impl Verdict {
    pub fn done(self) -> &'static str {
        match self {
            Verdict::Approve => "Approved",
            Verdict::RequestChanges => "Changes requested",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NewReview<'a> {
    pub comments: &'a [NewComment],
    pub summary: Option<&'a str>,
    pub verdict: Option<(Verdict, &'a str)>,
}

#[derive(Debug, Clone, Copy)]
pub enum Landed<'a> {
    Comment(&'a NewComment),
    Summary,
    Verdict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommentOn {
    Change,
    Line { anchor: InlineAnchor, head: ReadAt },
    Reply(u64),
}

impl CommentOn {
    pub fn line(anchor: InlineAnchor, head: Option<&ReadAt>) -> Result<Self> {
        let head = head.ok_or(Moved::Commits)?.clone();
        Ok(Self::Line { anchor, head })
    }
}

/// What the lines of a comment were numbered on: the head, and for the removed ones the commit where
/// it left the branch it goes into. The host says that branch's name alone, so both are kept. Written
/// as `COMMIT BRANCH BASE`, and none of them holds a space.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct ReadAt {
    pub commit: String,
    pub into: Option<String>,
    pub base: Option<String>,
}

impl ReadAt {
    pub fn new(commit: impl Into<String>, into: impl Into<String>) -> Self {
        Self { commit: commit.into(), into: Some(into.into()), base: None }
    }

    /// Whether the lines of `a` have the same numbers where `now` is what is read.
    pub fn still(&self, a: &InlineAnchor, now: &Self) -> bool {
        let base = !a.is_on_the_base() || self.base == now.base;
        base && self.holds(a, Some(&now.commit), now.into.as_deref()).is_ok()
    }

    /// Whether the lines of `a` have the same numbers in a pull request at `head` going into `into`.
    pub fn holds(&self, a: &InlineAnchor, head: Option<&str>, into: Option<&str>) -> Result<()> {
        still_at(&self.commit, head)?;
        let same = self.into.is_some() && self.into.as_deref() == into;
        if a.is_on_the_base() && !same { Err(Moved::Base.into()) } else { Ok(()) }
    }
}

impl From<String> for ReadAt {
    fn from(said: String) -> Self {
        let mut parts = said.split(' ').map(str::to_string);
        Self { commit: parts.next().unwrap_or_default(), into: parts.next(), base: parts.next() }
    }
}

impl From<&str> for ReadAt {
    fn from(said: &str) -> Self {
        said.to_string().into()
    }
}

impl From<ReadAt> for String {
    fn from(at: ReadAt) -> Self {
        let parts = [Some(at.commit), at.into, at.base];
        parts.into_iter().map_while(|p| p).collect::<Vec<_>>().join(" ")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    Commits,
    Base,
    /// Merged or declined.
    Closed,
}

impl std::fmt::Display for Moved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Commits => "there are new commits you have not read",
            Self::Base => "its base is another one now, so its removed lines are not the ones you read",
            Self::Closed => "it is not open any more",
        })
    }
}

impl std::error::Error for Moved {}

/// Whether a removed line is still the one that was read could not be found out: origin did not answer.
#[derive(Debug)]
pub struct BaseUnread {
    pub into: String,
    pub why: String,
}

impl std::fmt::Display for BaseUnread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { into, why } = self;
        write!(
            f,
            "nothing was sent: origin/{into} could not be read, and its removed lines may have moved: {why}"
        )
    }
}

impl std::error::Error for BaseUnread {}

pub fn still_at(read: &str, now: Option<&str>) -> Result<()> {
    if now.is_some_and(|now| crate::git::same_commit(read, now)) {
        Ok(())
    } else {
        Err(Moved::Commits.into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlineAnchor {
    pub path: String,
    pub to: Option<u32>,
    pub from: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_to: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_from: Option<u32>,
}

impl InlineAnchor {
    /// It names a line the change removed, which has its number on the base and none on the head.
    pub fn is_on_the_base(&self) -> bool {
        self.start_from.is_some() || (self.to.is_none() && self.from.is_some())
    }

    pub fn line(path: impl Into<String>, to: Option<u32>, from: Option<u32>) -> Self {
        Self { path: path.into(), to, from, start_to: None, start_from: None }
    }

    pub fn over(path: impl Into<String>, lines: &[(Option<u32>, Option<u32>)]) -> Option<Self> {
        let old: Vec<u32> = lines.iter().filter_map(|l| l.0).collect();
        let new: Vec<u32> = lines.iter().filter_map(|l| l.1).collect();
        let on_new = new.len() >= old.len();
        let side = if on_new { &new } else { &old };
        let (first, last) = (*side.first()?, *side.last()?);
        let start = (first < last).then_some(first);
        Some(match on_new {
            true => Self { start_to: start, ..Self::line(path, Some(last), None) },
            false => Self { start_from: start, ..Self::line(path, None, Some(last)) },
        })
    }

    pub fn range(&self) -> Option<(u32, u32)> {
        let (first, last) = (self.start_to.or(self.start_from)?, self.to.or(self.from)?);
        (first < last).then_some((first, last))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MergeStrategy {
    Squash,
    MergeCommit,
    FastForward,
    Rebase,
}

impl MergeStrategy {
    pub fn label(self) -> &'static str {
        match self {
            MergeStrategy::Squash => "squash",
            MergeStrategy::MergeCommit => "merge commit",
            MergeStrategy::FastForward => "fast-forward",
            MergeStrategy::Rebase => "rebase",
        }
    }

    pub fn verb(self) -> &'static str {
        match self {
            MergeStrategy::Squash => "Squash merge",
            MergeStrategy::MergeCommit => "Merge",
            MergeStrategy::FastForward => "Fast-forward",
            MergeStrategy::Rebase => "Rebase merge",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeRequest {
    pub strategy: MergeStrategy,
    pub message: Option<String>,
    pub close_source_branch: bool,
    /// The person keeps the branch, so nothing here deletes it later either (`stack::Store::keeps`).
    pub kept: bool,
    pub head: Option<String>,
    /// What the host has to show still on the last read before this is sent, where it was planned.
    pub named: Option<Named>,
    /// What the person who asks was told of the builds of `head`.
    pub told: unbuilt::Told,
}

/// A merge as a person was shown it: where it lands, and what lands, bottom first, each at its commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub into: String,
    pub prs: Vec<(u64, Option<String>)>,
}

/// One pull request as the last read before a merge shows it.
pub(crate) struct Last<'a> {
    pub id: u64,
    pub open: bool,
    pub draft: bool,
    pub head: Option<&'a str>,
}

impl Named {
    /// Refuses where `last`, which would go into `into`, is by now something else than what was shown. A caller
    /// has made sure they are the same pull requests.
    pub(crate) fn holds(&self, host: &str, into: &str, last: &[Last<'_>]) -> Result<()> {
        for (now, (id, head)) in last.iter().zip(&self.prs) {
            let again = "Review the merge again.";
            anyhow::ensure!(now.id == *id, "{host} would merge #{} in place of #{id}. {again}", now.id);
            anyhow::ensure!(now.open, "#{id} is no longer open.");
            anyhow::ensure!(!now.draft, "#{id} is a draft now. {again}");
            let Some(head) = head else { continue };
            let at = now.head.filter(|at| !at.is_empty());
            let Some(at) = at else {
                anyhow::bail!("{host} does not say which commit #{id} is at. {again}");
            };
            anyhow::ensure!(
                crate::git::same_commit(head, at),
                "#{id} is at {} now, not at {}. {again}",
                crate::git::twelve(at),
                crate::git::twelve(head)
            );
        }
        let of = self.prs.last().map_or(0, |(id, _)| *id);
        anyhow::ensure!(
            into == self.into,
            "#{of} now targets {into} instead of {}. Review the merge again.",
            self.into
        );
        Ok(())
    }
}

/// The title and the text a merge of `pr` is proposed with. A chart is left out, as nobody draws a commit's message.
pub fn merge_words(pr: &PullRequest) -> (String, String) {
    let text: String = charts::left_out(&pr.description).into();
    (format!("Merged in {} (pull request #{})", pr.source_branch, pr.id), text.trim().into())
}

impl Default for MergeRequest {
    fn default() -> Self {
        Self {
            strategy: MergeStrategy::Squash,
            message: None,
            close_source_branch: true,
            kept: false,
            head: None,
            named: None,
            told: Default::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capabilities {
    pub merge_strategies: Vec<MergeStrategy>,
    pub request_changes: bool,
    /// The merge itself deletes the branch where it is asked to. Else `delete_merged` does.
    pub deletes_source_on_merge: bool,
    pub merges_stacks: bool,
    pub merge_after_squash: bool,
    pub strategies_read: bool,
    pub authors_approve: bool,
    pub rerequests: bool,
    /// Words in a commit message that keep the host's CI off it. `None`: every push builds.
    pub skip_ci: Option<&'static str>,
    /// A decline takes the reason along. Else it is a comment.
    pub decline_takes_why: bool,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self {
            merge_strategies: vec![
                MergeStrategy::Squash,
                MergeStrategy::MergeCommit,
                MergeStrategy::FastForward,
            ],
            request_changes: true,
            deletes_source_on_merge: true,
            merges_stacks: false,
            merge_after_squash: false,
            strategies_read: false,
            authors_approve: true,
            rerequests: false,
            skip_ci: None,
            decline_takes_why: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarriedBuild {
    pub key: String,
    pub name: String,
    pub description: String,
    pub url: String,
}

/// A reason nobody would ever read is not taken in silence.
fn no_reason(kind: ProviderKind, why: Option<&str>) -> Result<()> {
    if why.is_some() { unsupported(kind, "place for the reason of a decline") } else { Ok(()) }
}

fn unsupported<T>(kind: ProviderKind, what: &str) -> Result<T> {
    Err(Unsupported(format!("{kind} has no {what}")).into())
}

/// Said so that the caller can send text instead of a file.
fn no_place<T>(kind: ProviderKind, says: &str) -> Result<T> {
    let says = format!("{} {says}", kind.label());
    Err(crate::artifact_files::Refused::new(crate::artifact_files::Kind::Unsupported, says).into())
}

/// The host was not asked.
#[derive(Debug)]
struct Unsupported(String);

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unsupported {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub name: String,
    pub avatar: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
    pub handle: String,
}

/// A pull request, and whom the host would not ask to review it.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub pr: PullRequest,
    pub unasked: Vec<Unasked>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unasked {
    pub id: String,
    /// In plain words, where the host's own say little.
    pub why: String,
}

impl From<PullRequest> for Asked {
    fn from(pr: PullRequest) -> Self {
        Self { pr, unasked: Vec::new() }
    }
}

impl Asked {
    /// `ids` were asked and the host answered with `pr`: whoever it does not name was left out.
    fn named(pr: PullRequest, ids: &[&str], why: &str) -> Self {
        let left_out = ids.iter().filter(|id| !pr.asks(id));
        let unasked = left_out.map(|id| Unasked { id: id.to_string(), why: why.into() }).collect();
        Self { pr, unasked }
    }

    /// `pr` is open whatever came of asking. A host that did not answer may have done it all the same.
    fn once_open<F: Forge + ?Sized>(forge: &F, pr: PullRequest, ids: &[&str], asked: Result<Self>) -> Self {
        asked.unwrap_or_else(|e| Self::named(forge.get_pr(pr.id).unwrap_or(pr), ids, &format!("{e:#}")))
    }
}

/// For a host that takes no reviewers in the call that opens a pull request.
fn open_then_ask<F: Forge + ?Sized>(forge: &F, req: &CreatePr, ids: &[&str]) -> Result<Asked> {
    let pr = forge.create_pr(req)?;
    if ids.is_empty() {
        return Ok(pr.into());
    }
    let asked = forge.ask(&pr, ids);
    Ok(Asked::once_open(forge, pr, ids, asked))
}

pub fn with_handles(body: &str, picked: &[Member]) -> String {
    // A handle that is written out already stays, whatever name it starts with. Of two with one name the first is meant.
    let mut written: Vec<(String, &str)> = picked
        .iter()
        .map(|m| (format!("@{}", m.name), &*m.handle))
        .chain(picked.iter().map(|m| (m.handle.clone(), &*m.handle)))
        .filter(|(says, _)| says.starts_with('@'))
        .collect();
    written.sort_by_key(|(says, _)| std::cmp::Reverse(says.len()));
    let (mut out, mut rest) = (String::with_capacity(body.len()), body);
    while let Some(at) = rest.find('@') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let (says, handle) = written
            .iter()
            .find(|(says, _)| rest.starts_with(says.as_str()))
            .map_or(("@", "@"), |(s, h)| (s, h));
        out.push_str(handle);
        rest = &rest[says.len()..];
    }
    out + rest
}

pub fn with_names(body: &str, all: &[Member]) -> String {
    if !body.contains('@') {
        return body.to_string();
    }
    let mut named = std::collections::HashMap::<&str, usize>::new();
    all.iter().for_each(|m| *named.entry(&m.name).or_default() += 1);
    let mut all: Vec<&Member> = all.iter().filter(|m| named[&*m.name] == 1).collect();
    all.sort_by_key(|m| std::cmp::Reverse(m.handle.len()));
    let mut out = body.to_string();
    for m in all.iter().filter(|m| !m.handle.is_empty()) {
        let mut done = String::new();
        let mut rest = out.as_str();
        while let Some(at) = rest.find(&m.handle) {
            let end = at + m.handle.len();
            let longer = !m.handle.ends_with('}')
                && rest[end..].starts_with(|c: char| c.is_alphanumeric() || c == '-' || c == '_');
            done.push_str(&rest[..at]);
            match longer {
                true => done.push_str(&m.handle),
                false => done.push_str(&format!("@{}", m.name)),
            }
            rest = &rest[end..];
        }
        done.push_str(rest);
        out = done;
    }
    out
}

pub fn named_in(body: &str, all: &[Member]) -> Vec<Member> {
    all.iter()
        .filter(|m| body.contains(&format!("@{}", m.name)))
        .filter(|m| all.iter().filter(|o| o.name == m.name).count() == 1)
        .cloned()
        .collect()
}

impl Member {
    pub fn typed_as(&self) -> [Field<'_>; 2] {
        let named = !self.handle.contains(['{', ':']) && self.handle.contains(char::is_alphabetic);
        [Field::Text(&self.name), Field::Aside(if named { &self.handle } else { "" })]
    }

    pub fn find<'a>(all: &'a [Member], typed: &str, max: usize) -> Vec<&'a Member> {
        let mut found = fuzzy::rank(&fuzzy::Query::new(typed), all, max, |r, m| r.fit(&m.typed_as()));
        fuzzy::keep_sure(&mut [&mut found]);
        found.into_iter().map(|(ix, _)| &all[ix]).collect()
    }

    pub fn mentioned<'a>(all: &'a [Member], typed: &str, max: usize) -> Vec<&'a Member> {
        let name: String = typed.split_whitespace().collect();
        let query = fuzzy::Query::new(&name);
        let mut found = fuzzy::rank(&query, all, all.len(), |r, m| r.fit(&m.typed_as()));
        found.retain(|(_, fit)| fit.sure());
        found.into_iter().take(max).map(|(ix, _)| &all[ix]).collect()
    }

    pub fn named<'a>(all: &'a [Member], typed: &str) -> Vec<&'a Member> {
        let query = fuzzy::Query::new(typed);
        if query.is_empty() {
            return Vec::new();
        }
        if let Some(one) = all.iter().find(|m| m.handle == typed || m.id == typed) {
            return vec![one];
        }
        let of = |m: &'a Member| m.typed_as().map(|f| f.text());
        let whole: Vec<&Member> = all.iter().filter(|m| of(m).iter().any(|t| query.is(t))).collect();
        match whole.is_empty() {
            true => all.iter().filter(|m| query.held_by(&of(m))).collect(),
            false => whole,
        }
    }
}

/// Every call blocks: run it off the UI thread. An error's text is fit to show the user.
pub trait Forge: Send + Sync {
    fn kind(&self) -> ProviderKind;
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    /// Whoever is signed in, as `Member::id` names them.
    fn my_id(&self) -> Option<String> {
        None
    }
    fn me(&self) -> Option<Person> {
        None
    }
    /// The same, under the name this host puts on a comment.
    fn signs_as(&self) -> Option<Person> {
        self.me()
    }
    fn owner(&self) -> crate::review::private::Owner;
    fn workspace_picture(&self) -> Option<String> {
        None
    }
    fn repository_picture(&self) -> Option<String> {
        None
    }
    /// Does not check that the commit is on the host.
    fn commit_url(&self, _sha: &str) -> Option<String> {
        None
    }
    fn file_url(&self, _sha: &str, _path: &str, _line: Option<u32>) -> Option<String> {
        None
    }
    fn invalidate_cache(&self) {}
    fn invalidate_pr(&self, _id: u64) {}
    /// A person asks to see pull request `id`, or all there is, as the host has it now. What is
    /// being asked already was asked before that, and answers nobody after it.
    fn asked_anew(&self, _id: Option<u64>) {}
    fn pushed(&self, _id: u64) {}
    /// All of the pull request is about to be read for a page, and then: what the page got, or nothing.
    fn page_asked(&self, _id: u64) {}
    fn page_read(&self, _id: u64, _got: Option<&PullRequest>) {}
    fn take_changed(&self) -> Vec<u64> {
        Vec::new()
    }
    /// It stands in for a host that did not answer (`kept::Away`) or is not asked (`local::LocalForge`): what it lacks
    /// may be there all the same.
    fn is_away(&self) -> bool {
        false
    }
    /// The list as it was last read, in this run or an earlier one.
    fn last_rows(&self) -> Option<kept::Rows> {
        None
    }
    /// What is known to have merged, in this run or an earlier one. It asks nobody.
    fn last_merged(&self) -> Option<kept::Merged> {
        None
    }
    /// The same, with what the host says now of the `limit` last updated.
    fn merged(&self, limit: usize) -> Result<kept::Merged> {
        let merged = filter::Filter::of_states(&[filter::Status::Merged]);
        Ok(kept::Merged::with(self.last_merged(), self.list_prs(&merged, limit)?, limit))
    }
    /// A page as it was last read whole, in this run or an earlier one.
    fn last_page(&self, _id: u64) -> Option<kept::Page> {
        None
    }
    fn forget_builds(&self, _id: u64) {}
    /// The next `list_open_prs` asks the host, however fresh the kept answer is.
    fn forget_list(&self) {}

    /// Pull requests in any state updated since `since` (Unix seconds). `None`: read in full.
    fn prs_updated_since(&self, _since: u64) -> Result<Option<Vec<PullRequest>>> {
        Ok(None)
    }

    fn list_open_prs(&self) -> Result<Vec<PullRequest>>;
    /// Most recently updated first.
    fn list_prs(&self, filter: &filter::Filter, limit: usize) -> Result<Vec<PullRequest>> {
        if filter.states != [filter::Status::Open] {
            return unsupported(self.kind(), "list of closed pull requests");
        }
        let mut prs: Vec<PullRequest> =
            self.list_open_prs()?.into_iter().filter(|p| filter.matches(p)).collect();
        prs.sort_by(|a, b| b.updated_on.cmp(&a.updated_on));
        prs.truncate(limit);
        Ok(prs)
    }
    /// The declined ones from `branch` of this repository. A decline deletes a branch on this answer.
    fn declined_from(&self, branch: &str) -> Result<Vec<PullRequest>> {
        let declined = filter::Filter::of_states(&[filter::Status::Declined]);
        let filter = filter::Filter { head: Some(branch.to_string()), ..declined };
        Ok(self.list_prs(&filter, 50)?.into_iter().filter(|p| !p.from_fork).collect())
    }
    /// In any state: an open one first, else the most recently updated.
    fn pr_for_branch(&self, branch: &str) -> Result<Option<PullRequest>>;
    fn prs_for_branches(&self, branches: &[&str]) -> Result<HashMap<String, PullRequest>> {
        let mut out = HashMap::new();
        for group in branches.chunks(8) {
            let answers = crate::work::each("forge", 8, group, |b| self.pr_for_branch(b));
            for (b, pr) in group.iter().zip(answers) {
                if let Some(pr) = pr.unwrap_or_else(|_| Err(anyhow::anyhow!("a query panicked")))? {
                    out.insert((*b).to_string(), pr);
                }
            }
        }
        Ok(out)
    }
    fn warm(&self) {}
    fn access_report(&self) -> access::Report {
        access::Report::default()
    }
    fn get_pr(&self, id: u64) -> Result<PullRequest>;
    /// Deleted ones included, in creation order.
    fn comments(&self, id: u64) -> Result<Vec<Comment>>;
    /// The head commit's runs, newest first.
    fn builds(&self, _id: u64) -> Result<Vec<Build>> {
        Ok(Vec::new())
    }

    /// The runs on commit `sha` of pull request `id` alone; empty where none has begun. It has no default: a stack
    /// merges on this answer, and `builds` may be of another commit.
    fn commit_builds(&self, id: u64, sha: &str) -> Result<Vec<Build>>;

    /// Where `builds` of `id` came back empty: whether a commit it had before `sha` ran any. It has no default, as a
    /// merge is stopped or let through on it.
    fn built_before(&self, id: u64, sha: &str) -> Result<bool>;

    /// The commits of pull request `id` as it is, or as it merged. A long one may lack some. It has no default, as a
    /// clean-up deletes a branch on this answer.
    fn commits_of(&self, id: u64) -> Result<Vec<String>>;

    /// Whether commit `merged`, of a `RanOn::Merge`, is `head` merged into a target.
    fn is_merge_of(&self, _merged: &str, _head: &str) -> Result<bool> {
        Ok(false)
    }

    fn can_rerun(&self, _b: &Build) -> bool {
        false
    }

    fn rerun_build(&self, _b: &Build) -> Result<()> {
        unsupported(self.kind(), "way to run a build again")
    }

    fn ci_run(&self, _id: &str) -> Result<CiRun> {
        anyhow::bail!("{} runs no CI from here", self.kind())
    }

    fn ci_log(&self, _id: &str, _step: &str) -> Result<String> {
        anyhow::bail!("{} runs no CI from here", self.kind())
    }

    fn ci_run_of(&self, _b: &Build) -> Result<Option<String>> {
        Ok(None)
    }

    fn ci_tests(&self, _id: &str, _step: Option<&str>) -> Result<Vec<TestFailure>> {
        Ok(Vec::new())
    }

    /// A line comment is refused ([`Moved`]) unless the host is now on the commit it was numbered
    /// on. An error does not say whether the host took it: call [`post::post`].
    fn comment(&self, posting: Posting, id: u64, body: &str, on: &CommentOn) -> Result<Comment>;
    /// `landed` hears of each part, the verdict among them, once the host has it. A verdict it
    /// has not heard of is the caller's to give.
    fn submit_review(
        &self,
        id: u64,
        review: &NewReview,
        landed: &mut dyn FnMut(Landed) -> Result<()>,
    ) -> Result<()> {
        for c in review.comments {
            self.comment(Posting::new(), id, &c.body, &c.on()?)?;
            landed(Landed::Comment(c))?;
        }
        if let Some(summary) = review.summary {
            self.comment(Posting::new(), id, summary, &CommentOn::Change)?;
            landed(Landed::Summary)?;
        }
        Ok(())
    }

    fn create_pr(&self, req: &CreatePr) -> Result<PullRequest>;
    /// Opens it and asks `ids` to review it, in one call where the host takes them there.
    fn open_pr(&self, req: &CreatePr, ids: &[&str]) -> Result<Asked> {
        open_then_ask(self, req, ids)
    }
    /// `head` is the commit it was read at, for a host that takes one.
    fn approve(&self, id: u64, head: &str) -> Result<()>;
    fn unapprove(&self, id: u64) -> Result<()>;
    fn request_changes(&self, id: u64, head: &str) -> Result<()>;
    /// What the host answered, never what landed: ask through `rules::merge_into`, which reads it back.
    fn merge(&self, id: u64, req: &MergeRequest) -> Result<MergeAnswer>;
    /// The open pull requests that go to `branch`, a fork's too, asked now.
    fn open_into(&self, branch: &str) -> Result<Vec<u64>> {
        self.forget_list();
        let open = self.list_open_prs()?;
        Ok(open.iter().filter(|p| p.destination_branch == branch).map(|p| p.id).collect())
    }
    /// Deletes the branch of `id`, which merged at `head`, where it is still at that commit. Only a host without
    /// `deletes_source_on_merge` has it, and `rules` alone calls it, once nothing goes to that branch.
    fn delete_merged(&self, _id: u64, _head: &str) -> Result<()> {
        unsupported(self.kind(), "deleting a merged branch")
    }
    /// Whether a setting of the repository deletes each branch that merges, whatever a merge asks for.
    fn deletes_merged_itself(&self) -> Result<bool> {
        Ok(false)
    }
    /// Only a host with `skip_ci` has it.
    fn set_build_status(&self, _pr: u64, _sha: &str, _carried: &CarriedBuild) -> Result<()> {
        unsupported(self.kind(), "build statuses to post")
    }
    /// True if it had already landed when the host answered.
    fn schedule_merge(&self, _id: u64, _req: &MergeRequest) -> Result<bool> {
        anyhow::bail!("This host cannot wait for builds on a particular commit")
    }
    fn cancel_auto_merge(&self, _id: u64) -> Result<()> {
        anyhow::bail!("This host cannot cancel an automatic merge")
    }
    fn merge_rules(&self, _pr: &PullRequest) -> Result<Option<rules::MergeRules>> {
        Ok(None)
    }

    /// When this program last did something that can change what `merge_rules` says of `id`. An answer
    /// asked for before that is not what the host says now (`rules::Answer::stands`).
    fn rules_old_since(&self, _id: u64) -> AsOf {
        AsOf::default()
    }
    /// `why`: only where `Capabilities::decline_takes_why`.
    fn decline(&self, id: u64, why: Option<&str>) -> Result<PullRequest>;
    fn update_pr_destination(&self, id: u64, branch: &str) -> Result<PullRequest>;
    fn settings_links(&self) -> Vec<(&'static str, String)> {
        Vec::new()
    }
    /// Names or globs of the branches work lands on. Empty where the host cannot say.
    fn shared_branches(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    /// What was heard of which branches are bases, where this keeps answers.
    fn bases_memo(&self) -> Option<&std::sync::Mutex<crate::stack::bases::Memo>> {
        None
    }
    /// Tell the host that exactly these open pull requests, bottom first, are one stack on `base`.
    /// Whether the host had anything to change for it.
    fn link_stack(&self, _ids: &[u64], _base: &str) -> Result<bool> {
        Ok(false)
    }
    /// What the host would merge together with `id`, read now. None where it merges one at a time.
    fn group_of(&self, _id: u64) -> Result<Option<HostGroup>> {
        Ok(None)
    }
    /// Merges `top` and every open pull request under it in the host's stack, into the stack's base.
    /// Ask through `rules::merge_stack`, which compares that with the plan first and reads it back.
    fn merge_stack(&self, _top: u64, _req: &MergeRequest) -> Result<MergeAnswer> {
        unsupported(self.kind(), "merging a stack")
    }
    fn upload_picture(&self, _file: &std::path::Path) -> Result<String> {
        anyhow::bail!("{} cannot put a picture in a pull request without an artifact adapter", self.kind())
    }
    /// Whether the host takes them itself, with nothing set up.
    fn takes_pictures(&self) -> bool {
        false
    }
    /// Whether `upload_picture` is worth a call where nothing is set up, though nobody promises that it works.
    fn tries_pictures(&self) -> bool {
        self.takes_pictures()
    }
    /// Asks the host what `files_go` needs and nobody knows yet, so that it is right before a file is sent.
    fn ask_where_files_go(&self) {}
    /// Where a picture or an artifact of this repository goes, or why nowhere.
    fn files_go(&self) -> crate::artifact_files::goes::Goes {
        use crate::artifact_files::goes::{Goes, Why};
        match self.takes_pictures() {
            true => Goes::Host(self.kind()),
            false => Goes::Nowhere(Why::NoPlace { tries: self.tries_pictures() }),
        }
    }
    /// Put `file` on pull request `pr` as a file of its own (an artifact's page), answering its
    /// address, or its place among the attachments (`artifact_files::attached`). A host that takes no file
    /// refuses with `Refused` `unsupported`, so the caller can send text instead.
    fn attach_file(&self, _pr: u64, file: &std::path::Path) -> Result<String> {
        if !self.takes_pictures() {
            return no_place(self.kind(), "takes no files here: no artifact adapter");
        }
        self.upload_picture(file)
    }
    /// Every attachment of pull request `pr`. Refuses with `Refused` `unsupported` where none can be listed.
    fn attached_files(&self, _pr: u64) -> Result<Vec<crate::artifact_files::attached::File>> {
        no_place(self.kind(), "lists no attachments here: no artifact adapter")
    }
    /// Asks whether the charts this pull request's texts show are still attached to it, for `charts::stays` to say.
    /// True when the answer is another than before.
    fn look_for_charts(&self, _pr: u64) -> Result<bool> {
        Ok(false)
    }
    /// `text` as a plan shows it before it is sent: what becomes of each chart this host draws none of.
    fn planned_text(&self, text: &str) -> String {
        text.to_string()
    }
    /// Attach `bytes` to pull request `pr` as `name`, which was made of them (`artifact_files::attached`), and nowhere
    /// else: no other place will do.
    fn put_attachment(&self, _pr: u64, _name: &str, _bytes: &[u8]) -> Result<()> {
        no_place(self.kind(), "takes no attachments here: no artifact adapter")
    }
    /// The bytes of the attachment `name` of pull request `pr`.
    fn read_attachment(&self, _pr: u64, _name: &str) -> Result<Vec<u8>> {
        no_place(self.kind(), "reads no attachments here: no artifact adapter")
    }
    /// Take the attachment `name`, the signed-in account's own, off pull request `pr`.
    fn detach_file(&self, _pr: u64, name: &str) -> Result<()> {
        anyhow::bail!("{} cannot take {name} off here: no artifact adapter", self.kind().label())
    }
    /// Put `file` in the repository's Downloads (`downloads`), as one of pull request `pr`'s own where it is.
    fn put_download(&self, _pr: Option<u64>, _file: &std::path::Path) -> Result<String> {
        no_place(self.kind(), "has no Downloads")
    }
    /// Whether the plan of this repository's workspace has Downloads, asked by reading alone. None where the
    /// host has none at all, or did not say.
    fn has_downloads(&self) -> Result<Option<bool>> {
        Ok(None)
    }
    /// The file `url` names in this repository's Downloads, when it names one.
    fn download_of(&self, _url: &str) -> Option<String> {
        None
    }
    /// Delete `name` from this repository's Downloads.
    fn delete_download(&self, _name: &str) -> Result<()> {
        no_place(self.kind(), "has no Downloads")
    }
    /// The bytes of `url` when it is a file of this repository's Downloads, else none. It gives up after `within`.
    fn read_download(&self, _url: &str, _within: std::time::Duration) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }
    fn file_scope(&self) -> Option<crate::artifact_files::Scope> {
        None
    }
    /// Whether the host keeps a pull request's artifacts itself (GitHub). Elsewhere an artifact is
    /// a comment, read and written by `artifacts` over the comment calls.
    fn native_artifacts(&self) -> bool {
        false
    }
    /// Pull request `id`'s artifacts, the newest version of each, on a host with its own.
    fn artifacts(&self, _id: u64) -> Result<Vec<artifacts::Artifact>> {
        unsupported(self.kind(), "artifacts of its own")
    }
    /// Make artifact `a.name` on pull request `id`, or put a new version of it up.
    fn put_artifact(&self, _id: u64, _a: &artifacts::NewArtifact) -> Result<artifacts::Artifact> {
        unsupported(self.kind(), "artifacts of its own")
    }
    /// Delete artifact `name` from pull request `id`, with every version of it.
    fn delete_artifact(&self, _id: u64, _name: &str) -> Result<()> {
        unsupported(self.kind(), "artifacts of its own")
    }
    fn update_pr_text(&self, id: u64, title: Option<&str>, description: Option<&str>) -> Result<PullRequest>;
    fn unrequest_changes(&self, _id: u64) -> Result<()> {
        unsupported(self.kind(), "way to take back a request for changes")
    }
    fn set_draft(&self, _id: u64, _draft: bool) -> Result<PullRequest> {
        unsupported(self.kind(), "draft flag")
    }

    fn members(&self) -> Result<Vec<Member>> {
        unsupported(self.kind(), "member list")
    }
    /// `ids` is the whole set of reviewers. One the host refuses keeps nobody else out.
    fn set_reviewers(&self, _id: u64, _ids: &[&str]) -> Result<Asked> {
        unsupported(self.kind(), "reviewer assignment")
    }

    /// Asks `ids` too. `pr` may have been read before the host asked somebody by itself.
    fn ask(&self, pr: &PullRequest, ids: &[&str]) -> Result<Asked> {
        let now = pr.reviewers.iter().filter_map(|r| r.id.as_deref()).filter(|r| !ids.contains(r));
        self.set_reviewers(pr.id, &now.chain(ids.iter().copied()).collect::<Vec<_>>())
    }

    /// Whom the host wants on every new pull request, where it leaves asking them to us. Whoever is
    /// signed in can be among them.
    fn default_reviewers(&self) -> Result<Vec<Member>> {
        Ok(Vec::new())
    }

    fn rerequest_review(&self, _id: u64, _who: &str) -> Result<()> {
        unsupported(self.kind(), "way to ask a reviewer again")
    }

    fn update_comment(&self, _id: u64, _comment: u64, _body: &str) -> Result<Comment> {
        unsupported(self.kind(), "comment editing")
    }
    fn delete_comment(&self, _id: u64, _comment: u64) -> Result<()> {
        unsupported(self.kind(), "comment deletion")
    }
    fn resolve_comment(&self, _id: u64, _comment: u64, _resolved: bool) -> Result<()> {
        unsupported(self.kind(), "thread resolution")
    }
}

pub fn run_number(url: &str, marker: &str) -> Option<u64> {
    let rest = &url[url.find(marker)? + marker.len()..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

#[cfg(test)]
mod log_tests {
    use super::*;

    #[test]
    fn a_log_tail_keeps_the_last_lines_as_plain_text() {
        let log = "one\n\u{1b}[31mtwo\u{1b}[0m\n10%\r50%\r100%\nfour";
        assert_eq!(log_tail(log, Some(3)), "two\n100%\nfour");
        assert_eq!(log_tail(log, None).lines().count(), 4);
        let gh =
            "build\ntest failed\n##[error]Process completed with exit code 101.\nPost job cleanup.\na\nb\nc";
        assert_eq!(
            log_tail(gh, Some(3)),
            "##[error]Process completed with exit code 101.\nPost job cleanup.\na"
        );
        assert_eq!(log_tail(gh, None).lines().count(), 7, "the full log keeps everything");
        assert_eq!(plain_log_line("\u{1b}]0;title\u{7}after"), "after");
        assert_eq!(plain_log_line("\u{1b}[32mok\u{1b}(B\u{1b}[m done"), "ok done");
        for cut in ["\u{1b}]0;title", "\u{1b}[3", "\u{1b}(", "\u{1b}"] {
            assert_eq!(without_escapes(&format!("one{cut}\ntwo")), "one\ntwo", "{cut:?} was never ended");
        }
        assert_eq!(plain_log_line("2026-11-22T19:10:52.851652Z 01O $ echo hi"), "$ echo hi");
        assert_eq!(plain_log_line("2026-11-22T19:10:52.960122Z 00O+Cleaning up"), "Cleaning up");
        assert_eq!(plain_log_line("2026-11-22T19:10:52.1234567Z ##[error]boom"), "##[error]boom");
        assert_eq!(plain_log_line("2026 was a year"), "2026 was a year");
    }

    #[test]
    fn seconds_between_two_times() {
        assert_eq!(seconds_between(Some("2026-01-01T00:00:00Z"), Some("2026-01-01T00:01:05Z")), Some(65));
        assert_eq!(seconds_between(None, Some("2026-01-01T00:00:00Z")), None);
    }
}

pub trait Stackable {
    fn source(&self) -> &str;
    fn destination(&self) -> &str;
    fn updated_sort_key(&self) -> &str;
    fn is_base(&self) -> bool {
        false
    }
    /// Whether the record here has it on a branch that it has too: then it is stacked, whatever that one looks like.
    fn is_linked(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tracker {
    pub url: String,
}

impl Tracker {
    pub fn from_anchor(text: &str, href: &str) -> Option<Self> {
        let key = text.trim();
        if keys(key).as_slice() != std::slice::from_ref(&(0..key.len())) {
            return None;
        }
        let base = href.trim().strip_suffix(key)?;
        if !base.ends_with('/') || !(base.starts_with("https://") || base.starts_with("http://")) {
            return None;
        }
        Some(Self { url: format!("{base}{{key}}") })
    }

    pub fn url_for(&self, key: &str) -> String {
        self.url.replace("{key}", key)
    }

    pub fn links(&self, text: &str) -> Vec<(Range<usize>, String)> {
        keys(text).into_iter().map(|r| (r.clone(), self.url_for(&text[r]))).collect()
    }
}

pub fn keys(text: &str) -> Vec<Range<usize>> {
    let b = text.as_bytes();
    let word = |i: usize| i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_');
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_uppercase() || (i > 0 && word(i - 1)) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && (b[i].is_ascii_uppercase() || b[i].is_ascii_digit() || b[i] == b'_') {
            i += 1;
        }
        let project = i - start;
        if project >= 2 && i < b.len() && b[i] == b'-' {
            let digits = i + 1;
            let mut j = digits;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > digits && !word(j) {
                out.push(start..j);
                i = j;
                continue;
            }
        }
        while word(i) {
            i += 1;
        }
    }
    out
}

/// A key with the address of its own page in brackets behind it, as in `PAY-34 (https://acme.example/browse/PAY-34)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyBeside {
    pub key: Range<usize>,
    /// From the end of the key to behind the bracket.
    pub said: Range<usize>,
    pub url: Range<usize>,
}

pub fn keys_beside_their_page(text: &str) -> Vec<KeyBeside> {
    if !text.contains("(http") {
        return Vec::new();
    }
    let addresses = urls(text);
    let of = |key: Range<usize>| {
        let rest = &text[key.end..];
        let open = rest.len() - rest.trim_start_matches(' ').len();
        let url = rest[open..].strip_prefix('(')?;
        let url = &url[..url.find(')')?];
        let (_, page) = url.split_once("://")?;
        let is_page = Tracker::from_anchor(&text[key.clone()], url).is_some()
            && page.find('/').is_some_and(|host| host > 0)
            && !url.contains(|c: char| c.is_whitespace() || matches!(c, '?' | '#' | '(' | '<'));
        let from = key.end + open + 1;
        let in_an_address = addresses.iter().any(|a| a.start < key.end && key.start < a.end);
        (is_page && !in_an_address).then(|| KeyBeside {
            said: key.end..from + url.len() + 1,
            url: from..from + url.len(),
            key,
        })
    };
    keys(text).into_iter().filter_map(of).collect()
}

pub fn urls(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find("http") {
        let start = from + at;
        let rest = &text[start..];
        let Some(after) = rest.strip_prefix("https://").or_else(|| rest.strip_prefix("http://")) else {
            from = start + 4;
            continue;
        };
        let scheme = rest.len() - after.len();
        let body = after
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`'))
            .unwrap_or(after.len());
        let mut end = start + scheme + body;
        loop {
            let url = &text[start..end];
            let Some(last) = url.chars().last() else { break };
            let hanging = matches!(last, '.' | ',' | ';' | ':' | '!' | '?')
                || (last == ')' && url.matches('(').count() < url.matches(')').count())
                || (last == ']' && !url.contains('['));
            if !hanging {
                break;
            }
            end -= last.len_utf8();
        }
        if end > start + scheme {
            out.push(start..end);
        }
        from = end.max(start + scheme);
    }
    out
}

impl Stackable for PullRequest {
    fn source(&self) -> &str {
        &self.source_branch
    }
    fn destination(&self) -> &str {
        &self.destination_branch
    }
    fn updated_sort_key(&self) -> &str {
        &self.updated_on
    }
}

pub fn stack_order<T: Stackable>(items: &[T]) -> Vec<(usize, &T)> {
    let mut sorted: Vec<&T> = items.iter().collect();
    sorted.sort_by(|a, b| b.updated_sort_key().cmp(a.updated_sort_key()));

    let shared = |branch: &str| {
        let on_it = || sorted.iter().filter(|p| p.destination() == branch);
        on_it().count() > 1 && !on_it().any(|p| p.is_linked())
    };
    let base: Vec<bool> = sorted.iter().map(|p| p.is_base() || shared(p.source())).collect();
    let under = |branch: &str| (0..sorted.len()).any(|i| sorted[i].source() == branch && !base[i]);
    let mut out = Vec::with_capacity(items.len());
    let mut emitted = vec![false; sorted.len()];

    /// `idx` and everything stacked on it, each before what is stacked on it and in `sorted`'s
    /// order among its siblings. A stack is as long as the host's pull requests make it.
    fn emit<'a, T: Stackable>(
        idx: usize,
        depth: usize,
        sorted: &[&'a T],
        base: &[bool],
        emitted: &mut [bool],
        out: &mut Vec<(usize, &'a T)>,
    ) {
        let mut todo = vec![(idx, depth)];
        while let Some((idx, depth)) = todo.pop() {
            if emitted[idx] {
                continue;
            }
            emitted[idx] = true;
            out.push((depth, sorted[idx]));
            if base[idx] {
                continue;
            }
            let parent_branch = sorted[idx].source();
            let children = sorted.iter().enumerate().filter(|(_, c)| c.destination() == parent_branch);
            todo.extend(children.map(|(i, _)| (i, depth + 1)).collect::<Vec<_>>().into_iter().rev());
        }
    }

    for i in 0..sorted.len() {
        if !under(sorted[i].destination()) {
            emit(i, 0, &sorted, &base, &mut emitted, &mut out);
        }
    }
    for i in 0..sorted.len() {
        emit(i, 0, &sorted, &base, &mut emitted, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<&str> {
        keys(text).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn a_held_comment_is_read_by_name_and_sent_by_handle() {
        let who = |id: &str, name: &str, handle: &str| Member {
            id: id.into(),
            name: name.into(),
            handle: handle.into(),
            avatar: None,
        };
        let all = [
            who("1", "Ada Lovelace", "@ada"),
            who("2", "Adam", "@adam"),
            who("3", "Bo", "@{7:3}"),
            who("4", "Sam", "@sam1"),
            who("5", "Sam", "@sam2"),
        ];
        let held = "@adam and @ada, @{7:3}ask @sam1 or @ada-b";
        let read = with_names(held, &all);
        assert_eq!(read, "@Adam and @Ada Lovelace, @Boask @sam1 or @ada-b");
        assert_eq!(with_handles(&read, &named_in(&read, &all)), held);
    }

    proptest::proptest! {
        /// Whoever is written by name is sent as their handle, and a handle written out stays, however names
        /// and handles start alike.
        #[test]
        fn a_mention_is_sent_as_the_handle_of_who_is_meant(
            who in proptest::collection::btree_map("[ab]{1,3}( [ab]{1,2})?", "[AB]{1,3}[0-9]{0,2}", 1..5),
            says in proptest::collection::vec((proptest::prelude::any::<proptest::sample::Index>(), 0..3u8), 0..6),
        ) {
            let all: Vec<Member> = who
                .iter()
                .map(|(name, handle)| Member {
                    id: name.clone(),
                    name: name.clone(),
                    handle: format!("@{handle}"),
                    avatar: None,
                })
                .collect();
            let (mut written, mut sent) = (String::new(), String::new());
            for (at, how) in says {
                let m = at.get(&all);
                written += &match how { 0 => format!("@{}, ", m.name), 1 => format!("{}, ", m.handle), _ => "a@ b, ".into() };
                sent += &match how { 0 | 1 => format!("{}, ", m.handle), _ => "a@ b, ".into() };
            }
            proptest::prop_assert_eq!(with_handles(&written, &all), sent);
        }
    }

    #[test]
    fn a_key_is_a_project_a_dash_and_a_number_standing_on_its_own() {
        assert_eq!(found("PAY-34 Sort the invoices"), ["PAY-34"]);
        assert_eq!(found("feat/PAY-34-sort and API2-7, see WEB-1."), ["PAY-34", "API2-7", "WEB-1"]);
        assert_eq!(found("xWEB-1 and WEB-1a and W-1 and WEB- and WEB-x"), Vec::<&str>::new());
        assert_eq!(found("UTF-8 is not a task"), ["UTF-8"], "a shape, not a dictionary: the tracker decides");
    }

    #[test]
    fn only_the_page_of_the_very_key_stands_beside_it() {
        let found = |text: &str| -> Vec<String> {
            let all = keys_beside_their_page(text);
            all.iter()
                .map(|k| {
                    format!("{}|{}|{}", &text[k.key.clone()], &text[k.said.clone()], &text[k.url.clone()])
                })
                .collect()
        };
        let page = "https://acme.example/browse/PAY-34";
        assert_eq!(found(&format!("PAY-34 ({page}): why")), [format!("PAY-34| ({page})|{page}")]);
        assert_eq!(found(&format!("é PAY-34({page}), PAY-34 ({page})")).len(), 2);
        assert_eq!(found("PAY-34 (http://tasks.example/PAY-34)").len(), 1, "any host");
        for other in [
            "PAY-34 (https://acme.example/browse/PAY-35)",
            "PAY-34 (https://acme.example/browse/XPAY-34)",
            "PAY-34 (https://acme.example/browse/PAY-34/edit)",
            "PAY-34 (https://acme.example/?next=/PAY-34)",
            "PAY-34 (https://acme.example/#/PAY-34)",
            "PAY-34 (https://PAY-34)",
            "PAY-34 (see https://acme.example/browse/PAY-34)",
            "PAY-34 (https://acme.example/browse/PAY-34 is it)",
            "PAY-34 (https://acme.example/browse/PAY-34",
            "PAY-34: (https://acme.example/browse/PAY-34)",
            "PAY-34\n(https://acme.example/browse/PAY-34)",
            "PAY-34 (/browse/PAY-34)",
            "the ticket (https://acme.example/browse/PAY-34)",
            "https://other.example/PAY-34 (https://acme.example/browse/PAY-34)",
        ] {
            assert_eq!(found(other), [""; 0], "{other}");
        }
    }

    #[test]
    fn the_tracker_is_read_off_an_anchor_whose_words_are_the_key_its_address_ends_in() {
        let t =
            Tracker::from_anchor("PAY-34", "https://acme.atlassian.net/browse/PAY-34").expect("a tracker");
        assert_eq!(t.url, "https://acme.atlassian.net/browse/{key}");
        assert_eq!(t.url_for("WEB-1"), "https://acme.atlassian.net/browse/WEB-1");
        assert_eq!(
            t.links("WEB-1 and WEB-2"),
            vec![
                (0..5, "https://acme.atlassian.net/browse/WEB-1".into()),
                (10..15, "https://acme.atlassian.net/browse/WEB-2".into())
            ]
        );
        assert!(
            Tracker::from_anchor("the ticket", "https://acme.atlassian.net/browse/PAY-34").is_none(),
            "words that are not a key"
        );
        assert!(
            Tracker::from_anchor("PAY-34", "https://example.com/PAY-34?x=1").is_none(),
            "an address not ending in it"
        );
        assert!(
            Tracker::from_anchor("PAY-34", "/browse/PAY-34").is_none(),
            "a relative address is no address"
        );
    }

    #[test]
    fn a_merge_heard_of_before_any_copy_lands_with_the_first_copy() {
        let mut store = PrStore::default();
        assert!(!store.merged(7), "nothing held, nothing drawn changes");
        assert!(store.land(&pr(7, "a", "main", "")));
        assert_eq!(store.get(7).map(|p| p.state), Some(PrState::Merged));
        assert!(store.land(&pr(8, "b", "main", "")));
        assert_eq!(store.get(8).map(|p| p.state), Some(PrState::Open), "only the one it was told of");
    }

    #[test]
    fn a_page_read_before_the_merge_says_where_it_went_once_a_later_copy_does() {
        let (mut store, before) = (PrStore::default(), pr(7, "b", "a", ""));
        let merged =
            PullRequest { state: PrState::Merged, destination_branch: "main".into(), ..before.clone() };
        let goes = |store: &PrStore| {
            let mut page = before.clone();
            store.show(&mut page);
            page.goes_to().to_string()
        };
        store.land(&before);
        store.merged(7);
        assert_eq!(goes(&store), "a", "the merge heard of says no base");
        assert!(store.land(&merged) && goes(&store) == "main");
        store.land(&before);
        assert_eq!(goes(&store), "main", "a copy read before the merge takes nothing back");
    }

    fn pr(id: u64, src: &str, dst: &str, updated: &str) -> PullRequest {
        PullRequest {
            id,
            title: format!("pr {id}"),
            author: "k".into(),
            author_is_me: false,
            source_branch: src.into(),
            destination_branch: dst.into(),
            created_on: updated.into(),
            updated_on: updated.into(),
            ..fake::plain()
        }
    }

    #[test]
    fn children_follow_parents_with_depth() {
        let prs = vec![
            pr(3, "c", "b", "2026-01-03"),
            pr(1, "a", "master", "2026-01-01"),
            pr(2, "b", "a", "2026-01-02"),
            pr(9, "other", "master", "2026-01-09"),
        ];
        let order: Vec<(usize, u64)> = stack_order(&prs).iter().map(|(d, p)| (*d, p.id)).collect();
        assert_eq!(order, vec![(0, 9), (0, 1), (1, 2), (2, 3)]);
    }

    #[test]
    fn pull_requests_onto_a_branch_work_lands_on_are_rows_of_their_own() {
        let prs = vec![
            pr(1, "test", "master", "2026-01-01"),
            pr(2, "fix-a", "test", "2026-01-02"),
            pr(3, "fix-b", "test", "2026-01-03"),
        ];
        let order: Vec<(usize, u64)> = stack_order(&prs).iter().map(|(d, p)| (*d, p.id)).collect();
        assert_eq!(order, vec![(0, 3), (0, 2), (0, 1)], "three rows, newest first");
    }

    #[test]
    fn a_base_that_only_one_pull_request_lands_on_says_so_itself() {
        struct Item(PullRequest, bool);
        impl Stackable for Item {
            fn source(&self) -> &str {
                self.0.source()
            }
            fn destination(&self) -> &str {
                self.0.destination()
            }
            fn updated_sort_key(&self) -> &str {
                self.0.updated_sort_key()
            }
            fn is_base(&self) -> bool {
                self.1
            }
        }
        let items = |base| {
            vec![
                Item(pr(1, "test", "master", "2026-01-01"), base),
                Item(pr(2, "fix-a", "test", "2026-01-02"), false),
            ]
        };
        let order =
            |base| stack_order(&items(base)).iter().map(|(d, i)| (*d, i.0.id)).collect::<Vec<(usize, u64)>>();
        assert_eq!(order(false), vec![(0, 1), (1, 2)], "a link: the stack reads as one");
        assert_eq!(order(true), vec![(0, 2), (0, 1)], "a base: the stack ends there");
    }

    #[test]
    fn pull_requests_in_a_circle_are_each_listed_once() {
        let prs = vec![pr(1, "a", "b", "2026-01-01"), pr(2, "b", "a", "2026-01-02")];
        let mut ids: Vec<u64> = stack_order(&prs).iter().map(|(_, p)| p.id).collect();
        ids.sort();
        assert_eq!(ids, [1, 2]);
    }

    #[test]
    fn comments_that_answer_each_other_in_a_circle_still_come_back() {
        let said =
            |id, parent| Comment { id, author: "a".into(), parent: Some(parent), ..Default::default() };
        let (one, two) = (said(1, 2), said(2, 1));
        let all = conversations(&[&one, &two]);
        assert_eq!(all.iter().map(|(_, c)| c.len()).sum::<usize>(), 2);
    }

    fn build(state: BuildState) -> Build {
        Build { updated_on: "2026-01-01".into(), ..Build::new(state.label(), state) }
    }

    #[test]
    fn one_line_for_a_list_of_builds_reads_the_worst_run_first() {
        use BuildState::*;
        let summary =
            |states: &[BuildState]| build_summary(&states.iter().copied().map(build).collect::<Vec<_>>());
        assert_eq!(summary(&[]), None, "a host with no builds says nothing");
        assert_eq!(summary(&[Passed]), Some(("build passed".into(), Passed)));
        assert_eq!(summary(&[Passed, Passed]), Some(("builds passed".into(), Passed)));
        assert_eq!(summary(&[Passed, Failed, Passed]), Some(("1 build failed".into(), Failed)));
        assert_eq!(summary(&[Failed, Failed, Running]), Some(("2 builds failed".into(), Failed)));
        assert_eq!(summary(&[Passed, Running]), Some(("1 build running".into(), Running)));
        assert_eq!(summary(&[Passed, Stopped, Running]), Some(("1 build stopped".into(), Stopped)));
    }
}
