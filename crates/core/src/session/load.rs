use super::{
    Session,
    docs::Docs,
    reads::{Down, HostDown, joined},
};
use crate::{
    forge::{
        Build, Comment, ErrorKind, PrState, PullRequest, ReadAt, avatar, kept, page, unbuilt,
        unbuilt::Unbuilt,
    },
    git::{Commit, Compared, Git, on_origin, own::Before},
    review::{Diff, ahead::Ahead, pending},
    stack::{LocalPr, Store, base_of, local_pr},
    trace::timed,
    tracker::{self, Issue},
};
use anyhow::Result;
use std::collections::HashSet;
use std::sync::Arc;

pub struct PrDetail {
    pub pr: PullRequest,
    /// Reviewers chosen for it whom nobody has asked yet (`stack::asked::waiting`).
    pub waiting: Vec<crate::forge::Member>,
    /// Its new title or description that goes out with the push.
    pub words: Option<crate::review::words::Unsent>,
    /// As `RepoStamp::words` had it then.
    pub words_at: Option<std::time::SystemTime>,
    pub uncommitted: usize,
    pub comments: Vec<Comment>,
    /// When the host was asked for them: of two reads, the one asked later says what is there.
    pub comments_as_of: crate::forge::AsOf,
    /// Whoever is signed in, as their comments are signed (`Forge::signs_as`).
    pub me: Option<crate::forge::Person>,
    pub summary: String,
    pub drafts: Vec<crate::review::drafts::Draft>,
    /// Where a picture added here goes, or why nowhere.
    pub files_go: crate::artifact_files::goes::Goes,
    /// Of its newest commit alone while it is open.
    pub builds: Vec<Build>,
    /// Why that commit has none, where one before it was built.
    pub unbuilt: Option<Unbuilt>,
    pub tasks: Tasks,
    /// The artifacts kept as comments. `None` on a host with its own: they are read after the page
    /// shows, and none is an answer only once they have been.
    pub artifacts: Option<Vec<crate::forge::artifacts::Artifact>>,
    pub diff: Diff,
    /// It has merged, and what it changed itself is not known ([`Change::unknown`]).
    pub unknown: bool,
    pub sides: (String, String),
    pub ahead: Option<Arc<Ahead>>,
    /// What the host's lines of it are numbered on.
    pub read_at: Option<ReadAt>,
    pub head: Option<String>,
    pub docs: Docs,
    /// The oldest first, as the pull requests of a stack are.
    pub commits: Vec<CommitRow>,
    pub on_origin: OnOrigin,
    /// When it was read, in Unix seconds, where the host does not answer and this is what it said last.
    pub last_read: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct Tasks {
    pub keys: Vec<String>,
    pub issues: Vec<Issue>,
    pub error: Option<String>,
    pub links: Option<crate::forge::Tracker>,
}

impl Tasks {
    pub fn is_empty(&self) -> bool {
        self.issues.is_empty() && (self.error.is_none() || self.keys.is_empty())
    }
}

pub struct CommitRow {
    pub commit: Commit,
    pub unpushed: bool,
}

/// What a push did to a change since somebody read it, as a sentence without its full stop: `had` are the commits it
/// had then, `head` the host's commit now. Whoever made the newest commit is said to have pushed it, as a merge card
/// says it; of commits that were replaced or taken off nothing says who did it.
pub fn pushed_since(had: &HashSet<String>, now: &[CommitRow], head: Option<&str>) -> String {
    let there = || now.iter().filter(|r| !r.unpushed);
    let new = there().filter(|r| !had.contains(&r.commit.sha)).count();
    let kept = there().count() - new;
    let by = there().find(|r| head.is_some_and(|h| crate::git::same_commit(h, &r.commit.sha)));
    match by.filter(|r| !had.is_empty() && !had.contains(&r.commit.sha)) {
        _ if kept < had.len() => "A push replaced its commits".into(),
        Some(tip) => format!("{} pushed {new} new commit{}", tip.commit.author, crate::text::plural(new)),
        None => "New commits were pushed".into(),
    }
}

/// A push not yet read back, as a page read before it shows it (`docs/optimistic.md`, rule 3): the
/// page's own read is never changed, and what it shows is worked out from it and this.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PushShown {
    /// Commits known to be on the host since the push: the one pushed and those under it.
    pub on_host: std::collections::HashSet<String>,
}

impl PushShown {
    /// Of `commits` (and the commit a page was read at), those the push of `tip` sent or the host
    /// had: `tip` itself and what is under it. Reads git, so never on the window's thread.
    pub fn of_push(git: &Git, tip: &str, commits: impl IntoIterator<Item = String>) -> Self {
        let commits: Vec<String> = commits.into_iter().collect();
        let beyond = git.beyond(tip, &commits);
        let there = |c: &String| match &beyond {
            Some(beyond) => !beyond.contains(c),
            None => git.is_ancestor(c, tip),
        };
        let on_host = commits
            .iter()
            .filter(|c| crate::git::same_commit(c, tip) || there(c))
            .cloned()
            .chain([tip.to_string()])
            .collect();
        Self { on_host }
    }

    /// Whether `row` is shown as not pushed: as read, unless the push sent it.
    pub fn unpushed(&self, row: &CommitRow) -> bool {
        row.unpushed && !self.sent(&row.commit.sha)
    }

    /// Whether the push sent `rev`, and with it everything a page read at it marks as not pushed.
    pub fn sent(&self, rev: &str) -> bool {
        self.on_host.iter().any(|c| crate::git::same_commit(c, rev))
    }
}

pub struct CommitDetail {
    pub commit: Commit,
    pub diff: Diff,
    pub docs: Docs,
}

pub struct WorktreeDetail {
    pub branch: String,
    pub root: std::path::PathBuf,
    pub diff: Diff,
    pub docs: Docs,
}

pub(super) fn draft_commits(git: &Git, base: &str, branch: &str) -> Vec<CommitRow> {
    let remote = on_origin(branch);
    let pushed: Option<std::collections::HashSet<String>> = git
        .rev_parse(&remote)
        .ok()
        .and_then(|_| git.commits_between(base, &remote).ok())
        .map(|shas| shas.into_iter().collect());
    git.commits(base, branch)
        .unwrap_or_default()
        .into_iter()
        .rev()
        .map(|commit| CommitRow {
            unpushed: pushed.as_ref().is_some_and(|p| !p.contains(&commit.sha)),
            commit,
        })
        .collect()
}

/// What an open pull request is read against: origin's copy of where it goes, or its trunk where that is gone.
fn against(git: &Git, pr: &PullRequest) -> String {
    let goes_to = on_origin(&pr.destination_branch);
    let there = |b: &str| git.remote_tip("origin", b).is_some();
    if there(&pr.destination_branch) {
        return goes_to;
    }
    git.trunk().ok().filter(|trunk| there(trunk)).map_or(goes_to, |trunk| on_origin(&trunk))
}

/// `pr` as it can be read where origin does not have what it goes to any more.
fn without_its_base(git: &Git, pr: &PullRequest) -> Option<PullRequest> {
    let into = pr.destination_branch.as_str();
    let trunk = git.trunk().ok().filter(|trunk| pr.state == PrState::Open && trunk != into)?;
    let gone = git.remote_tip("origin", into).is_none()
        && git.remote_heads("origin", &[into]).is_ok_and(|there| there.is_empty());
    gone.then(|| PullRequest { destination_branch: trunk, ..pr.clone() })
}

/// What the lines of `pr` are numbered on with its head at `commit`.
pub(super) fn read_at(git: &Git, pr: &PullRequest, commit: &str) -> ReadAt {
    let base = git.merge_base(&against(git, pr), commit).ok();
    ReadAt { base, ..ReadAt::new(commit, &pr.destination_branch) }
}

fn tracked(git: &Git, pr: &PullRequest) -> Option<String> {
    let of = Some(pr).filter(|p| !p.is_strangers())?;
    git.rev_parse(&on_origin(&of.source_branch)).ok()
}

/// How long after a push from here a host may name the head from before it. Later its word is taken: somebody may have
/// put the branch back there.
const LAGS: u64 = 10 * 60;

/// What a push from here just put `pr` at, where the host still names a commit that the branch was at before. After a
/// force push that one is no part of the new one, so nothing but where origin has been tells which is older.
fn pushed_past(git: &Git, pr: &PullRequest) -> Option<String> {
    let tip = tracked(git, pr).filter(|_| pr.state == PrState::Open)?;
    let host = git.commit_id(pr.source_commit.as_deref()?).ok().filter(|host| *host != tip)?;
    let (when, _) = git.origin_came_to(&pr.source_branch)?;
    let stood = git.stood_there(&pr.source_branch);
    let ours = stood.last().is_some_and(|now| now.pushed && now.at == tip);
    let just = crate::now().saturating_sub(when) <= LAGS;
    (ours && just && stood.iter().any(|was| was.at == host)).then_some(tip)
}

/// Bitbucket's head lags a push by a few seconds; the remote ref is what the push just wrote.
pub(super) fn host_head(git: &Git, pr: &PullRequest) -> Option<String> {
    if let Some(tip) = pushed_past(git, pr) {
        return Some(tip);
    }
    let remote = tracked(git, pr);
    match pr.source_commit.as_deref().and_then(|sha| git.commit_id(sha).ok()) {
        Some(sha) if !remote.as_ref().is_some_and(|r| git.is_ancestor(&sha, r)) => Some(sha),
        _ => remote,
    }
}

/// Whether the branch of `pr` has a commit here that the host lacks.
pub(crate) fn has_unpushed(git: &Git, pr: &PullRequest) -> bool {
    let branch = &pr.source_branch;
    if pr.is_strangers() || !git.branch_exists(branch) {
        return false;
    }
    let Ok(tip) = git.rev_parse(branch) else { return false };
    host_head(git, pr).is_some_and(|host| lacks(git, &host, &tip))
}

/// Whether what is here of the branch of `pr` has all the host has of it.
pub(crate) fn is_on_top(git: &Git, pr: &PullRequest) -> bool {
    host_head(git, pr).is_some_and(|host| git.is_ancestor(&host, &pr.source_branch))
}

fn lacks(git: &Git, host: &str, tip: &str) -> bool {
    tip != host && !git.is_ancestor(tip, host)
}

pub(super) fn read_ahead(git: &Git, pr: &PullRequest, host: &str, host_diff: &Diff) -> Option<LocalRead> {
    let branch = &pr.source_branch;
    if pr.is_strangers() || !git.branch_exists(branch) {
        return None;
    }
    let tip = git.rev_parse(branch).ok()?;
    if !lacks(git, host, &tip) {
        return None;
    }
    let read = || -> Result<(Compared, Ahead)> {
        let dst = against(git, pr);
        let read = git.diff_pull_request_at(pr.id, &dst, &tip)?;
        let ahead = ahead_of(git, pr, host, host_diff, &tip, &read.diff)?;
        Ok((read, ahead))
    };
    match timed(format!("diff #{} local {branch}", pr.id), read) {
        Ok((read, ahead)) => Some(LocalRead { read, ahead }),
        Err(e) => {
            tracing::warn!(target: "murdock::ui", "#{}: reading {branch} as it is here: {e:#}", pr.id);
            None
        }
    }
}

/// How the commit `tip`, whose change is `local`, stands against the host's `host` (its change
/// `host_diff`): which of its lines the host does not have, and how lines move between the two.
fn ahead_of(
    git: &Git,
    pr: &PullRequest,
    host: &str,
    host_diff: &Diff,
    tip: &str,
    local: &Diff,
) -> Result<Ahead> {
    let dst = against(git, pr);
    let (host_base, base) = (git.merge_base(&dst, host)?, git.merge_base(&dst, tip)?);
    let base_map = match host_base == base {
        true => Default::default(),
        false => git.line_map(&host_base, &base)?,
    };
    let rewritten = !git.is_ancestor(host, tip);
    Ok(Ahead::new(host_diff, local, git.line_map(host, tip)?, base_map, rewritten))
}

/// What this machine's refs say of a page's commits: "not pushed" is a local fact, the page's
/// commits against `origin/<branch>` (`host_head`), so it is worked out again whenever that ref
/// moves (a push, a fetch), with no read of the host. Placing a comment goes by the host's read
/// instead (`PrDetail::ahead`), as the host numbers its lines by what it has said it holds.
#[derive(Debug, Clone, Default)]
pub struct OnOrigin {
    /// When the refs were read for it: of two, the one asked later says what is.
    pub asked: crate::forge::AsOf,
    /// The host's head as this machine knows it then.
    pub host: Option<String>,
    /// Where `origin/<branch>` was then.
    pub tracked: Option<String>,
    /// The page's lines the host does not have; none when it has them all.
    pub ahead: Option<Arc<Ahead>>,
    /// The page's commits the host never had: one that somebody took off there waits for no push.
    pub unpushed: std::collections::HashSet<String>,
    /// The page's files with a line the host does not have.
    pub files: std::collections::HashSet<String>,
}

/// Which of the page's commits the host had once and has no more.
fn gone(git: &Git, pr: &PullRequest, commits: &[CommitRow]) -> Vec<String> {
    match commits.iter().any(|c| c.unpushed) {
        true => crate::stack::gone_there(git, &pr.source_branch),
        false => Vec::new(),
    }
}

impl OnOrigin {
    fn of(
        asked: crate::forge::AsOf,
        (host, tracked): (Option<String>, Option<String>),
        ahead: Option<Arc<Ahead>>,
        (commits, gone): (&[CommitRow], &[String]),
        local: &Diff,
    ) -> Self {
        let lacks = |c: &&CommitRow| c.unpushed && !gone.contains(&c.commit.sha);
        let unpushed: std::collections::HashSet<String> =
            commits.iter().filter(lacks).map(|c| c.commit.sha.clone()).collect();
        // All of it was there once: nothing of it waits for a push.
        let ahead = ahead.filter(|_| gone.is_empty() || !unpushed.is_empty());
        let files = match &ahead {
            None => Default::default(),
            Some(a) => local
                .files
                .iter()
                .filter(|f| {
                    f.hunks
                        .iter()
                        .flat_map(|h| &h.lines)
                        .any(|l| a.unpushed(&f.path, l.kind, l.old_no, l.new_no))
                })
                .map(|f| f.path.clone())
                .collect(),
        };
        Self { asked, host, tracked, ahead, unpushed, files }
    }

    /// Whether the host lacks `sha`, one of the page's commits.
    pub fn lacks(&self, sha: &str) -> bool {
        self.unpushed.iter().any(|c| crate::git::same_commit(c, sha))
    }
}

/// The change of a pull request.
pub struct Change {
    pub read: Compared,
    /// What its commits sit on, where it has merged and that is known.
    pub base: Option<String>,
    /// Its commits are its destination's own, and nothing says which of them came with it.
    pub unknown: bool,
}

/// Read as the host has it. What an open one sits on is kept: once it has merged nothing may say it any more.
pub fn change_of(git: &Git, pr: &PullRequest) -> Result<Change> {
    read_change(git, pr).or_else(|e| match without_its_base(git, pr) {
        Some(pr) => read_change(git, &pr),
        None => Err(e),
    })
}

fn read_change(git: &Git, pr: &PullRequest) -> Result<Change> {
    let (into, head) = (pr.goes_to(), pr.source_commit.as_deref());
    let compared = || {
        let url = pr.source_url.as_deref();
        git.diff_pull_request("origin", pr.id, &pr.source_branch, into, head, url)
    };
    if pr.state != PrState::Merged {
        let mut read = compared()?;
        if pr.state == PrState::Open && read.base != read.head {
            // Wider than it was: what it sat on merged and trunk here is from before that, or it was retargeted.
            let had = git.noted_own(pr.id, &read.head).filter(|had| *had != read.base);
            let had = had.filter(|had| git.is_ancestor(&read.base, had));
            let landed = |base: &str| {
                let landed = |had| git.range_landed(had, &on_origin(into), base).unwrap_or(false);
                had.as_deref().is_some_and(landed)
            };
            let mut sure = true;
            if had.is_some() && !landed(&read.base) {
                match git.fetch_branch("origin", into) {
                    Ok(()) => read = compared()?,
                    Err(_) => sure = false,
                }
            }
            if sure && read.base != read.head && !landed(&read.base) {
                git.note_own(pr.id, &read.head, &read.base);
            }
        }
        return Ok(Change { read, base: None, unknown: false });
    }
    let merge = pr.merge_commit.as_deref();
    // Read again only where it does not have the merge yet: its destination may be long gone, and the merge here.
    if let Some(landed) = merge.or(head) {
        let there = git.rev_parse(&on_origin(into)).ok();
        let old = there.is_some_and(|there| !git.is_ancestor(landed, &there));
        if (old || !git.has_commit(landed))
            && let Err(e) = git.fetch_branch("origin", into)
        {
            tracing::info!(target: "murdock::git", "#{} is read with what is here of {into}: {e:#}", pr.id);
        }
    }
    if let Some(head) = head.and_then(|head| git.commit_id(head).ok()) {
        let store = Store::load(git).ok().filter(|_| !pr.is_strangers());
        let noted = store.and_then(|store| store.sat_on(git, &pr.source_branch, &head));
        let noted = noted.or_else(|| git.noted_own(pr.id, &head));
        let before = Before { base: noted.as_deref(), destination: pr.destination_commit.as_deref() };
        if let Some(read) = git.diff_own(pr.id, &head, merge, before)? {
            return Ok(Change { base: Some(read.base.clone()), read, unknown: false });
        }
    }
    let read = match merge.filter(|merge| git.reads_landed("origin", into, head, merge)) {
        Some(merge) => git.diff_landed("origin", pr.id, into, merge)?,
        None => compared()?,
    };
    Ok(Change { unknown: read.base == read.head, read, base: None })
}

pub struct LocalRead {
    pub read: Compared,
    pub ahead: Ahead,
}

struct HostReads {
    pub pr: Result<PullRequest>,
    pub comments: Result<Vec<Comment>>,
    pub builds: Result<Vec<Build>>,
    pub tasks: Tasks,
}

pub(super) fn commit_rows(
    git: &Git,
    base: &str,
    host: &str,
    branch: &str,
    local: bool,
) -> Result<Vec<CommitRow>> {
    let pushed: std::collections::HashSet<String> = match local {
        true => git.commits_between(base, host)?.into_iter().collect(),
        false => Default::default(),
    };
    Ok(git
        .commits(base, if local { branch } else { host })?
        .into_iter()
        .rev()
        .map(|commit| CommitRow { unpushed: local && !pushed.contains(&commit.sha), commit })
        .collect())
}

pub struct DraftDetail {
    pub local: LocalPr,
    pub diff: Diff,
    pub docs: Docs,
    pub commits: Vec<CommitRow>,
    pub uncommitted: usize,
}

impl DraftDetail {
    pub fn of(local: LocalPr, diff: Diff, docs: Docs) -> Self {
        Self { local, diff, docs, commits: Vec::new(), uncommitted: 0 }
    }
}

pub fn pending_comments(
    batch: Vec<crate::forge::NewComment>,
    (name, avatar): (String, Option<String>),
) -> impl Iterator<Item = Comment> {
    batch.into_iter().enumerate().map(move |(i, p)| Comment {
        id: pending::PENDING_ID_BASE + i as u64,
        author: name.clone(),
        author_is_me: true,
        author_avatar: avatar.clone(),
        body: p.body,
        parent: p.parent,
        inline: p.inline,
        pending: true,
        ..Default::default()
    })
}

impl Session {
    pub fn task_links(&self, pr: Option<&PullRequest>) -> Option<crate::forge::Tracker> {
        self.tracker.as_ref().map(|t| t.links()).or_else(|| pr.and_then(|p| p.tracker.clone()))
    }

    pub fn fetch_pictures<'a>(&self, texts: impl Iterator<Item = &'a str>) {
        let urls: Vec<String> = texts.flat_map(crate::artifact_files::picture_urls).collect();
        if !urls.is_empty()
            && let Ok(conn) = self.config.connection_of(&self.repo)
        {
            crate::artifact_files::fetch_all(self.forge.as_ref(), &conn, urls);
        }
    }

    /// Reads the pictures at `urls` that are not here, none of them where the host is not to be asked, and notes
    /// which of all cannot be drawn.
    pub fn read_pictures(&self, urls: &[String], ask: bool) {
        let is_missing =
            |url: &String| url.starts_with("https://") && crate::artifact_files::cached(url).is_none();
        let mut missing: Vec<String> = urls.iter().filter(|url| is_missing(url)).cloned().collect();
        if ask && let Ok(conn) = self.config.connection_of(&self.repo) {
            // One round has a time to end by: as long as some come, those it did not get to are asked for again.
            while !missing.is_empty()
                && crate::artifact_files::fetch_all(self.forge.as_ref(), &conn, missing.clone()) > 0
            {
                missing.retain(is_missing);
            }
        }
        crate::artifact_files::asked_for(urls);
    }

    /// Reads the charts the comments of pull request `id` show and makes them into pictures. Their pictures are read
    /// once the comments are shown (`read_pictures`).
    pub fn comment_charts(&self, id: u64, comments: &mut [Comment]) {
        crate::forge::charts::read_in(self.forge.as_ref(), id, comments);
        let said = || comments.iter().filter(|c| !c.deleted).map(|c| c.body.as_str());
        for text in said() {
            crate::diagram::kept::make(text, crate::diagram::kept::Place::Comment);
        }
    }

    /// The tasks a pull request names, where a tracker is connected to read them from.
    pub fn task_keys(&self, pr: &PullRequest) -> Vec<String> {
        let texts = [pr.title.as_str(), pr.description.as_str(), pr.source_branch.as_str()];
        self.tracker.as_ref().map_or_else(Vec::new, |_| tracker::keys_in(texts))
    }

    pub fn tasks_of(&self, pr: &PullRequest) -> Tasks {
        let keys = self.task_keys(pr);
        let Some(tracker) = self.tracker.as_ref().filter(|_| !keys.is_empty()) else {
            return Tasks::default();
        };
        let links = Some(tracker.links());
        match timed(format!("tasks #{}", pr.id), || tracker.issues(&keys)) {
            Ok(issues) => Tasks { keys, issues, error: None, links },
            Err(e) => {
                tracing::warn!(target: "murdock::tracker", "tasks #{}: {e:#}", pr.id);
                Tasks { keys, issues: Vec::new(), error: Some(format!("{e:#}")), links }
            }
        }
    }

    pub fn diff_target(&self, target: &str) -> Result<Diff> {
        let target = target.trim();
        if let Some(n) = super::pull_request_number(target) {
            return Ok(self.load_pr(n)?.diff);
        }
        self.git()?.diff_target(target)
    }

    pub fn load_draft(&self, branch: &str, base: Option<&str>) -> Result<DraftDetail> {
        let git = self.git()?;
        let store = Store::load(git)?;
        let parent = store.get(branch).map(|t| t.parent.clone()).or_else(|| base.map(str::to_string));
        let parent = parent.as_deref();
        let l = local_pr(git, &store, branch, parent)?;
        let nearest = match parent {
            None if branch != git.trunk()? => {
                crate::stack::destinations(git, branch).ok().and_then(|d| d.into_iter().next())
            }
            _ => None,
        };
        let base = base_of(git, branch, parent.or(nearest.as_deref()))?;
        let diff = git.diff_range(&base, branch)?;
        let commits = draft_commits(git, &base, branch);
        let docs = self.docs_for(Some(branch));
        let uncommitted = self.uncommitted_files(branch);
        Ok(DraftDetail { local: l, diff, docs, commits, uncommitted })
    }

    pub fn load_commit(&self, sha: &str) -> Result<CommitDetail> {
        let git = self.git()?;
        let commit = git.commit_of(sha)?;
        let diff = timed(format!("diff {}", commit.short()), || git.diff_commit(&commit.sha))?;
        let docs = self.docs_for(None);
        Ok(CommitDetail { commit, diff, docs })
    }

    pub fn load_uncommitted(&self, branch: &str) -> Result<WorktreeDetail> {
        let git = self.work_on(branch)?;
        let diff = timed(format!("diff uncommitted {branch}"), || git.diff_uncommitted())?;
        let docs = self.docs_for(None);
        Ok(WorktreeDetail { branch: branch.to_string(), root: git.root().to_path_buf(), diff, docs })
    }

    pub fn uncommitted_files(&self, branch: &str) -> usize {
        self.work_on(branch).and_then(|g| g.dirty_files()).unwrap_or(0)
    }

    pub fn load_pr(&self, id: u64) -> Result<PrDetail> {
        self.forge.page_asked(id);
        let page = self.read_page(id);
        self.forge.page_read(id, page.as_ref().ok().map(|page| &page.pr));
        page
    }

    /// The page of `id`, or where the host does not answer as it was last read.
    pub fn load_pr_or_last(&self, id: u64) -> Result<PrDetail> {
        self.load_pr_or_told(id).map(|(page, _)| page)
    }

    /// The same, and why it is not the host's answer of now.
    pub fn load_pr_or_told(&self, id: u64) -> Result<(PrDetail, Down)> {
        self.or_last(id, self.load_pr(id), |kept| {
            let (pr, comments) = (Ok(kept.pr), Ok(kept.comments));
            let reads = HostReads { pr, comments, builds: Ok(kept.builds), tasks: Tasks::default() };
            self.page_of(id, crate::forge::AsOf::default(), reads, Some(kept.at))
        })
    }

    pub fn pr_or_last(&self, id: u64) -> Result<(PullRequest, Down)> {
        self.or_last(id, self.forge.get_pr(id), |kept| Ok(kept.pr))
    }

    pub fn comments_or_last(&self, id: u64) -> Result<(Vec<Comment>, Down)> {
        self.or_last(id, self.forge.comments(id), |kept| Ok(kept.comments))
    }

    /// `now`, or of the page of `id` as it was last read where the host does not answer. An answer about the pull
    /// request itself, such as that it is gone, is no reason to show an old one.
    fn or_last<T>(
        &self,
        id: u64,
        now: Result<T>,
        last: impl FnOnce(kept::Page) -> Result<T>,
    ) -> Result<(T, Down)> {
        let e = match now {
            Ok(now) => return Ok((now, None)),
            Err(e) => e,
        };
        let kind = ErrorKind::of(&e);
        let Some(page) = self.forge.last_page(id).filter(|_| kind.is_silence()) else { return Err(e) };
        let down = HostDown { said: format!("{e:#}"), kind, read_at: Some(page.at) };
        last(page).map(|read| (read, Some(down))).map_err(|git| {
            tracing::warn!(target: "murdock::ui", "#{id} as it was last read: {git:#}");
            e
        })
    }

    /// As the page is read, for one that no page shows.
    pub(super) fn read_page(&self, id: u64) -> Result<PrDetail> {
        let comments_as_of = crate::forge::AsOf::asked();
        let reads = self.pr_reads(id);
        self.page_of(id, comments_as_of, reads, None)
    }

    fn page_of(
        &self,
        id: u64,
        comments_as_of: crate::forge::AsOf,
        reads: HostReads,
        last_read: Option<u64>,
    ) -> Result<PrDetail> {
        let HostReads { pr, comments, builds, tasks } = reads;
        let mut pr = pr?;
        pr.tracker = self.task_links(Some(&pr));
        let mut comments = comments?;
        let signed_in = self.forge.signs_as();
        // Without the host, faces and pictures are the ones already here.
        let online = last_read.is_none();
        if online {
            timed(format!("avatars #{id}"), || {
                avatar::fetch(
                    comments
                        .iter()
                        .filter_map(|c| c.author_avatar.clone())
                        .chain(pr.author_avatar.clone())
                        .chain(signed_in.iter().filter_map(|p| p.avatar.clone()))
                        .chain(pr.reviewers.iter().filter_map(|r| r.avatar.clone())),
                )
            });
            timed(format!("pictures #{id}"), || {
                crate::forge::charts::read_pr(self.forge.as_ref(), &mut pr);
                self.fetch_pictures(std::iter::once(pr.written()));
                self.comment_charts(id, &mut comments);
            });
        }
        // After the charts of the comments are read: an artifact has them too.
        let artifacts = crate::forge::artifacts::in_comments(self.forge.as_ref(), &comments);
        let _review = self.private_fetch_lock.lock().unwrap_or_else(|e| e.into_inner());
        let git = self.review_git()?;
        // One commit for the whole page: its diff, its commits and where its comments are.
        let named = pr.source_commit.clone();
        if let Some(tip) = pushed_past(&git, &pr) {
            pr.source_commit = Some(tip);
        }
        let what = format!("diff #{id} {}..{}", pr.goes_to(), pr.source_branch);
        let Change { read, base: own_base, unknown } = timed(what, || change_of(&git, &pr))?;
        if pr.source_commit.is_none() {
            pr.source_commit = git
                .rev_parse(&format!("refs/remotes/pr/{id}"))
                .or_else(|_| git.rev_parse(&on_origin(&pr.source_branch)))
                .ok();
        }
        let refs_asked = crate::forge::AsOf::asked();
        let tracked = tracked(&git, &pr);
        let host = host_head(&git, &pr);
        let local = (pr.state == PrState::Open)
            .then(|| host.as_deref().and_then(|host| read_ahead(&git, &pr, host, &read.diff)))
            .flatten();
        let (read, ahead, head) = match local {
            Some(LocalRead { read, ahead }) => {
                let tip = read.head.clone();
                (read, Some(Arc::new(ahead)), Some(tip))
            }
            None => (read, None, pr.source_commit.clone()),
        };
        let on_host = if ahead.is_some() { host.as_deref() } else { pr.source_commit.as_deref() };
        let mut read_at = on_host.map(|commit| read_at(&git, &pr, commit));
        if let (Some(at), Some(_)) = (&mut read_at, &own_base) {
            at.base.clone_from(&own_base);
        }
        let Compared { diff, base, head: read_to } = read;
        let commits = host
            .as_deref()
            .map(|host| {
                let open = pr.state == PrState::Open;
                let into = || if open { against(&git, &pr) } else { on_origin(pr.goes_to()) };
                let base = own_base.unwrap_or_else(into);
                commit_rows(&git, &base, host, &pr.source_branch, ahead.is_some())
            })
            .transpose()
            .unwrap_or_default()
            .unwrap_or_default();
        let here = OnOrigin::of(
            refs_asked,
            (host.clone(), tracked),
            ahead.clone(),
            (&commits, &gone(&git, &pr, &commits)),
            &diff,
        );
        let docs = self.docs_for(Some(&pr.source_branch));
        let me = pr.me(&comments, signed_in.as_ref());
        // On the commit the page shows, which the newest of the branch may be past.
        let held = self.carry_pending(&git, &pr, on_host);
        comments.extend(pending_comments(held.comments, me));
        self.settle_owner();
        let drafts = self.carry_drafts(&git, &pr, on_host);
        let uncommitted = self.uncommitted_files(&pr.source_branch);
        let waiting = self.git.as_ref().map(|g| crate::stack::asked::waiting(g, &pr));
        let words_at = crate::review::words::moved(git.git_common_dir());
        let words = crate::review::words::unsent_or_none(&git, self.forge.as_ref(), &pr);
        drop(_review);
        let (builds, unbuilt) = match online {
            true => self.newest_builds(&pr, builds).unwrap_or_else(|e| {
                tracing::warn!(target: "murdock::ui", "builds #{id}: {e:#}");
                (Vec::new(), Some(Unbuilt::Unread))
            }),
            false => {
                let head = pr.source_commit.as_deref().filter(|_| pr.state == PrState::Open);
                (unbuilt::not_older(&builds.unwrap_or_default(), head), None)
            }
        };
        // As the host has it, so its next answer is seen to be another.
        pr.source_commit = named.or(pr.source_commit);
        Ok(PrDetail {
            waiting: waiting.transpose()?.unwrap_or_default(),
            words,
            words_at,
            pr,
            uncommitted,
            comments,
            comments_as_of,
            me: signed_in,
            summary: held.summary,
            drafts,
            files_go: self.forge.files_go(),
            builds,
            unbuilt,
            tasks,
            artifacts,
            diff,
            unknown,
            sides: (base, read_to),
            ahead,
            read_at,
            head,
            docs,
            commits,
            on_origin: here,
            last_read,
        })
    }

    /// The host's head as this machine's refs say it now, for a page whose refs said `was`: where
    /// that is still `was.host`, the page needs no new `on_origin`. Reads git. A ref that moved since
    /// is later news than the page's read, also where its history was rewritten.
    pub fn host_now(&self, pr: &PullRequest, was: &OnOrigin) -> Option<String> {
        let now = self.review_git().ok().and_then(|git| tracked(&git, pr));
        now.filter(|now| was.tracked.as_ref() != Some(now)).or_else(|| was.host.clone())
    }

    /// The page of pull request `pr`, read at the commit `tip` with the change `local`, as this
    /// machine's refs say it stands against the host now (`OnOrigin`), where they said `was`. Reads git and no host, so
    /// it is cheap enough for every move of `origin/<branch>`; never on the window's thread.
    pub fn on_origin(&self, pr: &PullRequest, tip: &str, local: &Diff, was: &OnOrigin) -> Result<OnOrigin> {
        let asked = crate::forge::AsOf::asked();
        let git = self.review_git()?;
        let tracked = tracked(&git, pr);
        let Some(host) = self.host_now(pr, was) else {
            return Ok(OnOrigin { asked, tracked, ..OnOrigin::default() });
        };
        let tip = git.rev_parse(tip)?;
        // A branch made again since the page was read has let go of the page's commits: where the host
        // has all of the branch as it is now, nothing here is left to push, as a fresh read says.
        let here = git.rev_parse(&format!("refs/heads/{}", pr.source_branch)).ok();
        let has = |sha: &str| sha == host || git.is_ancestor(sha, &host);
        if has(&tip) || here.is_none_or(|here| has(&here)) {
            return Ok(OnOrigin { asked, host: Some(host), tracked, ..OnOrigin::default() });
        }
        let dst = against(&git, pr);
        let host_diff = git.diff_pull_request_at(pr.id, &dst, &host)?.diff;
        let ahead = Arc::new(ahead_of(&git, pr, &host, &host_diff, &tip, local)?);
        let commits = commit_rows(&git, &dst, &host, &tip, true)?;
        Ok(OnOrigin::of(
            asked,
            (Some(host), tracked),
            Some(ahead),
            (&commits, &gone(&git, pr, &commits)),
            local,
        ))
    }

    /// Of the builds the host lists for `pr`, those of its newest commit, and why it has none where one before it did.
    /// All of them where it is not open.
    pub fn newest_builds(
        &self,
        pr: &PullRequest,
        listed: Result<Vec<Build>>,
    ) -> Result<(Vec<Build>, Option<Unbuilt>)> {
        let git = self.review_git().ok();
        let tip = git.as_ref().and_then(|git| host_head(git, pr)).or_else(|| pr.source_commit.clone());
        let Some(tip) = tip.filter(|_| pr.state == PrState::Open) else {
            return Ok(match listed {
                Ok(all) => (all, None),
                Err(_) => (Vec::new(), Some(Unbuilt::Unread)),
            });
        };
        let before = || {
            let kept = || self.built_before.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, had)) = kept().get(&pr.id).filter(|(head, _)| *head == tip) {
                return Ok(*had);
            }
            let had = self.forge.built_before(pr.id, &tip)?;
            kept().insert(pr.id, (tip.clone(), had));
            Ok(had)
        };
        unbuilt::on_page(git.as_ref(), self.forge.as_ref(), pr, &tip, listed, before)
    }

    /// A person asks for pull request `id`, or for all, as the host has it now (`Forge::asked_anew`).
    pub fn asked_anew(&self, id: Option<u64>) {
        self.forge.asked_anew(id);
        let mut before = self.built_before.lock().unwrap_or_else(|e| e.into_inner());
        before.retain(|pr, _| id.is_some_and(|id| *pr != id));
    }

    /// The same as the host has them now.
    pub fn reread_builds(&self, pr: &PullRequest) -> Result<(Vec<Build>, Option<Unbuilt>)> {
        self.forge.forget_builds(pr.id);
        self.built_before.lock().unwrap_or_else(|e| e.into_inner()).remove(&pr.id);
        let listed = timed(format!("builds #{}", pr.id), || self.forge.builds(pr.id))?;
        self.newest_builds(pr, Ok(listed))
    }

    fn pr_reads(&self, id: u64) -> HostReads {
        let forge = self.forge.as_ref();
        let flow = crate::trace::current();
        let page = page::here().unwrap_or_default();
        let attach = || (flow.clone().map(crate::trace::attach), page::attach(Some(page.clone())));
        std::thread::scope(|s| {
            crate::work::spawn_scoped(s, "load", || {
                let _in = attach();
                forge.warm();
            });
            let comments = crate::work::spawn_scoped(s, "load", || {
                let _in = attach();
                timed(format!("comments #{id}"), || forge.comments(id))
            });
            let builds = crate::work::spawn_scoped(s, "load", || {
                let _in = attach();
                timed(format!("builds #{id}"), || forge.builds(id))
            });
            let pr = {
                let _in = attach();
                timed(format!("get_pr #{id}"), || forge.get_pr(id))
            };
            let tasks = pr.as_ref().map(|pr| self.tasks_of(pr)).unwrap_or_default();
            let (comments, builds) = (joined("comments", id, comments), joined("builds", id, builds));
            HostReads { pr, comments, builds, tasks }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_push_is_said_by_what_it_left() {
        let row = |sha: &str, author: &str, unpushed: bool| CommitRow {
            commit: Commit {
                sha: sha.repeat(20),
                author: author.into(),
                date: String::new(),
                message: crate::git::CommitMessage { subject: String::new(), body: String::new() },
            },
            unpushed,
        };
        let says = |had: &[&str], now: &[CommitRow], head: &str| {
            pushed_since(&had.iter().map(|s| s.repeat(20)).collect(), now, Some(&head.repeat(6)))
        };
        let (one, two) = (|| row("a1", "Ada", false), || row("b2", "Carla", false));
        assert_eq!(says(&["a1"], &[two(), one()], "b2"), "Carla pushed 1 new commit");
        let more = [row("c3", "Bo", false), two(), one(), row("d4", "me", true)];
        assert_eq!(says(&["a1"], &more, "c3"), "Bo pushed 2 new commits");
        assert_eq!(says(&["a1"], &[two()], "b2"), "A push replaced its commits");
        assert_eq!(says(&["a1", "b2"], &[one()], "a1"), "A push replaced its commits");
        assert_eq!(says(&["a1"], &[one()], "b2"), "New commits were pushed", "it is not read again yet");
        assert_eq!(says(&[], &[one()], "a1"), "New commits were pushed", "what it had was not known");
    }

    mod on_github {
        use super::*;
        use crate::forge::{Forge, cache::Cached, github::GitHub};
        use murdock_bitbucket::testing::{Route, Server, route, route_then, serve};

        const AT: &str = "/repos/acme/widgets";

        fn pr(head: &str, updated: &str) -> String {
            format!(
                r#"{{"node_id":"P7","number":7,"title":"t","body":"","state":"open","user":{{"login":"alice"}},"head":{{"ref":"feature","sha":"{head}"}},"base":{{"ref":"main"}},"updated_at":"{updated}","requested_reviewers":[]}}"#
            )
        }

        /// The list says `listed`, the pull request itself `head`, and where that is another only once the builds of
        /// the listed one were asked for. Each commit has a build of its name.
        fn world(listed: &str, head: &str) -> Server {
            let get = |path: &str, body: &str| route("GET", format!("{AT}{path}"), 200, body);
            let itself = get("/pulls/7", &pr(head, "2026-01-01T00:00:00Z"));
            let itself = match listed == head {
                true => itself,
                false => itself.after(format!("{AT}/commits/{listed}/status")),
            };
            let mut all = vec![
                itself,
                route("GET", "/user", 200, r#"{"login":"alice"}"#),
                route("POST", "/graphql", 200, r#"{"data":{"viewer":{"login":"alice"},"nodes":[]}}"#),
                route_then(
                    "GET",
                    format!("{AT}/pulls?state=open&per_page=100&page=1"),
                    &[
                        (200, &format!("[{}]", pr(listed, "2026-01-01T00:00:00Z"))),
                        (200, &format!("[{}]", pr(head, "2026-01-02T00:00:00Z"))),
                    ],
                ),
                get("/pulls/7/reviews?per_page=100&page=1", "[]"),
                get("/pulls/7/comments?per_page=100&page=1", "[]"),
                get("/issues/7/comments?per_page=100&page=1", "[]"),
                route("POST", format!("{AT}/pulls/7/reviews"), 200, "{}"),
            ];
            let of = |sha: &str| -> [Route; 3] {
                let build = format!(r#"{{"statuses":[{{"context":"{sha}","state":"success"}}]}}"#);
                [
                    get(&format!("/commits/{sha}/status"), &build),
                    get(&format!("/commits/{sha}/check-runs?per_page=100"), r#"{"check_runs":[]}"#),
                    get(&format!("/deployments?sha={sha}&per_page=20"), "[]"),
                ]
            };
            all.extend(of("aaaa").into_iter().chain(of("bbbb")));
            serve(|_| all)
        }

        fn cached(base: &str) -> Cached {
            let repo = crate::config::RepoRef {
                provider: Some(crate::forge::ProviderKind::GitHub),
                workspace: "acme".into(),
                repo: "widgets".into(),
            };
            Cached::new(Arc::new(GitHub::with_base_url(base, "https://github.com", repo, "t")))
        }

        /// What `read` of a page of #7 gives, and what it asked the host.
        fn asked<T>(server: &Server, read: impl FnOnce(&Session) -> T) -> (T, Vec<String>) {
            let tmp = tempfile::tempdir().unwrap();
            crate::session::tests::run_local(tmp.path(), &["init", "-q", "-b", "main"]);
            let session =
                Session::over(Git::open(tmp.path()).unwrap(), Arc::new(cached(&server.base))).unwrap();
            session.forge.list_open_prs().unwrap();
            let before = server.seen.lock().unwrap().len();
            let reads = read(&session);
            let seen = server.seen.lock().unwrap();
            let mut asked: Vec<_> = seen[before..].iter().map(|s| s.path.replace(AT, "")).collect();
            asked.sort();
            (reads, asked)
        }

        #[test]
        fn a_page_asks_nothing_twice() {
            let (reads, asked) = asked(&world("aaaa", "aaaa"), |s| s.pr_reads(7));
            assert_eq!(reads.builds.unwrap()[0].name, "aaaa");
            let expected = [
                "/commits/aaaa/check-runs?per_page=100",
                "/commits/aaaa/status",
                "/deployments?sha=aaaa&per_page=20",
                "/issues/7/comments?per_page=100&page=1",
                "/pulls/7",
                "/pulls/7/comments?per_page=100&page=1",
                "/pulls/7/reviews?per_page=100&page=1",
            ];
            assert_eq!(asked, expected);
        }

        /// It reads the merge rules beside the page, and for them the pull request first.
        #[test]
        fn nor_does_the_phones() {
            // The made-up repository has no commit to show: the host is asked all the same.
            let (page, asked) = asked(&world("aaaa", "aaaa"), |s| crate::remote::phone::reads_page(s, 7));
            assert!(!page);
            for path in ["/pulls/7", "/pulls/7/reviews?per_page=100&page=1", "/commits/aaaa/status"] {
                assert_eq!(asked.iter().filter(|a| *a == path).count(), 1, "{path}: {asked:#?}");
            }
        }

        #[test]
        fn the_builds_are_of_the_commit_the_pull_request_has_now() {
            let (reads, asked) = asked(&world("aaaa", "bbbb"), |s| s.pr_reads(7));
            assert!(asked.iter().any(|a| a == "/commits/aaaa/status"), "begun on the listed one: {asked:#?}");
            assert_eq!(reads.pr.unwrap().source_commit.as_deref(), Some("bbbb"));
            assert_eq!(reads.builds.unwrap().iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["bbbb"]);
        }

        /// GitHub lists the head's builds alone. Where it has none one question is asked, once for each head.
        #[test]
        fn a_page_asks_once_whether_a_head_without_builds_had_any_before() {
            let none = |_: &str| {
                let mut all = vec![
                    route("GET", "/user", 200, r#"{"login":"alice"}"#),
                    route("GET", format!("{AT}/pulls?state=open&per_page=100&page=1"), 200, "[]"),
                    route(
                        "POST",
                        "/graphql",
                        200,
                        r#"{"data":{"repository":{"pullRequest":{"commits":{"nodes":[{"commit":{"oid":"bbbb","statusCheckRollup":{}}}]},"timelineItems":{"nodes":[]}}}}}"#,
                    ),
                ];
                all.push(route("GET", format!("{AT}/pulls/7"), 200, pr("aaaa", "2026-01-01T00:00:00Z")));
                all.push(route("GET", format!("{AT}/pulls/7/reviews?per_page=100&page=1"), 200, "[]"));
                all
            };
            let (_, more) = asked(&serve(none), |s| {
                let pr = s.forge.get_pr(7).unwrap();
                for _ in 0..2 {
                    let (own, why) = s.newest_builds(&pr, Ok(Vec::new())).unwrap();
                    assert_eq!((own.len(), why), (0, Some(Unbuilt::Soon)));
                }
            });
            assert_eq!(more.iter().filter(|a| *a == "/graphql").count(), 1, "{more:#?}");
            let (_, more) = asked(&world("aaaa", "aaaa"), |s| {
                let HostReads { pr, builds, .. } = s.pr_reads(7);
                let before = s.newest_builds(&pr.unwrap(), builds).unwrap();
                assert_eq!((before.0[0].name.as_str(), before.1), ("aaaa", None));
            });
            assert_eq!(more.len(), 7, "as many as the page asked by itself: {more:#?}");
        }

        #[test]
        fn nothing_asked_before_a_write_or_a_newer_date_is_shared_after_it() {
            use std::sync::atomic::{AtomicU64, Ordering};
            type Between = fn(&Cached, &AtomicU64);
            let cases: [(&str, usize, Between); 4] = [
                ("nothing", 1, |_, _| {}),
                ("a write", 2, |c, _| c.approve(7, "aaaa").unwrap()),
                ("a refresh", 2, |c, _| c.invalidate_pr(7)),
                ("a list with a newer date", 2, |c, now| {
                    now.fetch_add(40, Ordering::SeqCst);
                    c.list_open_prs().unwrap();
                }),
            ];
            for (what, times, between) in cases {
                let server = world("aaaa", "aaaa");
                let now = Arc::new(AtomicU64::new(1_800_000_000));
                let clock = now.clone();
                let cached = cached(&server.base).with_clock(move || clock.load(Ordering::SeqCst));
                cached.list_open_prs().unwrap();
                let _in = page::attach(Some(page::Page::default()));
                let asked =
                    || server.find_all("GET", &format!("{AT}/pulls/7/reviews?per_page=100&page=1")).len();
                cached.get_pr(7).unwrap();
                assert_eq!(asked(), 1);
                between(&cached, &now);
                cached.comments(7).unwrap();
                assert_eq!(asked(), times, "{what}");
            }
        }

        #[test]
        fn a_shared_failure_is_the_same_one_to_each() {
            let gone = serve(|_| Vec::new());
            for (base, kind) in
                [(gone.base.as_str(), ErrorKind::NotFound), ("http://127.0.0.1:1", ErrorKind::Network)]
            {
                let cached = cached(base);
                let _in = page::attach(Some(page::Page::default()));
                let (pr, builds) = (cached.get_pr(7).unwrap_err(), cached.builds(7).unwrap_err());
                assert_eq!((ErrorKind::of(&pr), ErrorKind::of(&builds)), (kind, kind), "{pr:#}");
                assert_eq!(format!("{pr:#}"), format!("{builds:#}"));
            }
            assert_eq!(gone.find_all("GET", &format!("{AT}/pulls/7")).len(), 1);
        }
    }
}
