use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::each::{Said, each};
use super::wire::*;
use super::{Which, artifact, branch, no, pictures, text, trouble};
use crate::forge::rules::{self, Judged};
use crate::forge::{self, BuildState, Comment, MergeStrategy, PrState, PullRequest, stack_order};
use crate::highlight;
use crate::review::ahead::Ahead;
use crate::review::pending::PENDING_ID_BASE;
use crate::review::{self, Diff, LineKind, kinds, viewed};
use crate::session::{Docs, Session, Tasks};
use crate::stack::offers::{self, First};
use crate::stack::{BranchInfo, BranchState, Op, PrField};

pub(super) const FILE_LINES: usize = 3000;
const LOG_LINES: usize = 400;

pub(super) fn id_of(s: &Session) -> String {
    match s.repo.is_local() {
        true => plain_id(s),
        false => format!("{}:{}", connection_of(s).unwrap_or_default(), plain_id(s)),
    }
}

/// The open pull request of `branch`, as the list was last read.
pub(super) fn pr_of(s: &Session, branch: &str) -> Option<u64> {
    let all = forge::cache::unasked(|| s.forge.list_open_prs()).ok()?;
    all.iter().find(|pr| pr.is_of(branch)).map(|pr| pr.id)
}

pub(super) fn plain_id(s: &Session) -> String {
    format!("{}/{}", s.repo.workspace, s.repo.repo)
}

pub(super) struct Reading {
    pub repo: String,
    pub pr: Option<PullRequest>,
    waiting: Vec<forge::Member>,
    pub branch: String,
    destination: Option<String>,
    title: String,
    description: String,
    /// The two above as they wait here for the push.
    pub words: Option<crate::review::words::Unsent>,
    updated: String,
    pub diff: Diff,
    pub ahead: Option<Arc<Ahead>>,
    pub read_at: Option<forge::ReadAt>,
    head: Option<String>,
    pub comments: Vec<Comment>,
    pub artifacts: artifact::Heard,
    builds: Vec<forge::Build>,
    unbuilt: Option<forge::unbuilt::Unbuilt>,
    pub(super) rules: Option<Judged<'static>>,
    tasks: Tasks,
    /// The newest first, which is how the phone lists them.
    commits: Vec<CommitRow>,
    pub docs: Docs,
    commit: Option<String>,
    pub rev: String,
}

impl Reading {
    pub fn head(&self) -> Option<&str> {
        self.head.as_deref()
    }
    pub fn destination(&self) -> Option<&str> {
        self.destination.as_deref()
    }
    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn is(&self, repo: &str, which: &Which) -> bool {
        self.repo == repo
            && match which {
                Which::Pr(n) => self.pr.as_ref().is_some_and(|p| p.id == *n),
                Which::Branch(b) => self.pr.is_none() && self.commit.is_none() && &self.branch == b,
                Which::Commit(c) => self.commit.as_ref().is_some_and(|sha| sha.starts_with(c.as_str())),
            }
    }

    pub fn load(s: &Session, which: &Which) -> Result<Self> {
        let commit = |r: crate::session::CommitRow| CommitRow {
            sha: r.commit.short().to_string(),
            subject: r.commit.message.subject.clone(),
            author: r.commit.author.clone(),
            date: r.commit.date.clone(),
            unpushed: r.unpushed,
        };
        let mut out = match which {
            Which::Pr(id) => {
                let page = forge::page::Page::default();
                let (d, rules, artifacts) = std::thread::scope(|both| {
                    let rules = crate::work::spawn_scoped(both, "read", || {
                        let _in = forge::page::attach(Some(page.clone()));
                        rules::beside(s.forge.as_ref(), *id)
                    });
                    let artifacts = crate::work::spawn_scoped(both, "read", || artifact::heard(s, *id));
                    let _in = forge::page::attach(Some(page.clone()));
                    (s.load_pr(*id), rules.join().unwrap_or_default(), artifacts.join())
                });
                let d = d?;
                let kept = d.artifacts.map(Ok);
                let stands = |field, host: &str| {
                    let new = d.words.as_ref().and_then(|w| w.of(field));
                    new.map_or(host, |w| &w.text).to_string()
                };
                let artifacts = kept.or(artifacts.ok().flatten()).unwrap_or_else(|| Ok(Vec::new()));
                Reading {
                    repo: id_of(s),
                    branch: d.pr.source_branch.clone(),
                    destination: Some(d.pr.goes_to().to_string()),
                    title: stands(PrField::Title, &d.pr.title),
                    description: stands(PrField::Description, &d.pr.description),
                    updated: d.pr.updated_on.clone(),
                    words: d.words,
                    pr: Some(d.pr),
                    waiting: d.waiting,
                    diff: d.diff,
                    ahead: d.ahead,
                    read_at: d.read_at,
                    head: d.head,
                    comments: d.comments,
                    artifacts,
                    builds: d.builds,
                    unbuilt: d.unbuilt,
                    rules,
                    tasks: d.tasks,
                    commits: (d.commits.into_iter().rev())
                        .map(|r| crate::session::CommitRow {
                            unpushed: d.on_origin.lacks(&r.commit.sha),
                            ..r
                        })
                        .map(commit)
                        .collect(),
                    docs: d.docs,
                    commit: None,
                    rev: String::new(),
                }
            }
            Which::Branch(b) => {
                if !s.git()?.branch_exists(b) {
                    return Err(no(404, format!("{} has no branch {b} here", id_of(s))));
                }
                let d = s.load_draft(b, None)?;
                Reading {
                    repo: id_of(s),
                    pr: None,
                    waiting: Vec::new(),
                    branch: b.clone(),
                    destination: d.local.parent.clone(),
                    title: d.local.title,
                    description: d.local.description,
                    words: None,
                    updated: d.local.updated,
                    diff: d.diff,
                    ahead: None,
                    read_at: None,
                    head: Some(d.local.head),
                    comments: Vec::new(),
                    artifacts: Ok(Vec::new()),
                    builds: Vec::new(),
                    unbuilt: None,
                    rules: None,
                    tasks: Tasks::default(),
                    commits: d.commits.into_iter().rev().map(commit).collect(),
                    docs: d.docs,
                    commit: None,
                    rev: String::new(),
                }
            }
            Which::Commit(sha) => {
                let d = s.load_commit(sha).map_err(|e| no(404, format!("no commit {sha} here: {e:#}")))?;
                Reading {
                    repo: id_of(s),
                    pr: None,
                    waiting: Vec::new(),
                    branch: String::new(),
                    destination: None,
                    title: d.commit.message.subject.clone(),
                    description: d.commit.message.body.clone(),
                    words: None,
                    updated: d.commit.date.clone(),
                    diff: d.diff,
                    ahead: None,
                    read_at: None,
                    head: Some(d.commit.sha.clone()),
                    comments: Vec::new(),
                    artifacts: Ok(Vec::new()),
                    builds: Vec::new(),
                    unbuilt: None,
                    rules: None,
                    tasks: Tasks::default(),
                    commits: vec![commit(crate::session::CommitRow {
                        unpushed: false,
                        commit: d.commit.clone(),
                    })],
                    docs: d.docs,
                    commit: Some(d.commit.sha),
                    rev: String::new(),
                }
            }
        };
        out.rev = rev_of(&out.diff, out.pr.as_ref().and_then(|p| p.source_commit.as_deref()));
        if out.docs.settings.order == review::settings::Order::Review {
            review::order::for_review(&mut out.diff, &out.docs.kinds);
        }
        out.diff.hold_back(review::SHOWN_LINES);
        super::pictures::fetch(s, &out);
        Ok(out)
    }
}

pub(super) fn rev_of(diff: &Diff, head: Option<&str>) -> String {
    use sha2::Digest as _;
    let mut all = sha2::Sha256::new();
    all.update(head.unwrap_or_default());
    for f in &diff.files {
        all.update(format!("\0{}\0{:?}\0{}", f.path, f.status, f.binary));
        for h in &f.hunks {
            all.update(format!("\0@{}+{}", h.old_start, h.new_start));
            for l in &h.lines {
                all.update([l.kind as u8]);
                all.update(l.text.as_bytes());
                all.update([0]);
            }
        }
    }
    crate::text::hex(&all.finalize()[..8])
}

const SOON: Duration = Duration::from_secs(3);
const LOST: Duration = Duration::from_secs(90);

#[derive(Clone, Default, Serialize, Deserialize)]
struct Rows {
    review: Vec<ReviewRow>,
    mine: Vec<MineRow>,
    offers: Vec<MineRow>,
    #[serde(skip)]
    problem: Option<String>,
    #[serde(skip)]
    refused: bool,
    #[serde(skip)]
    no_review: bool,
    #[serde(skip)]
    no_mine: bool,
}

/// What each repository's lists were when they were last read. A daemon that starts anew has them too.
#[derive(Default)]
pub struct Lists {
    of: Mutex<HashMap<String, Heard>>,
    dir: Option<PathBuf>,
}

#[derive(Default, Serialize, Deserialize)]
struct Heard {
    last: Option<Rows>,
    said: [Option<SystemTime>; 2],
    #[serde(skip)]
    asked: Option<Instant>,
    #[serde(skip)]
    wrote: Option<Instant>,
}

impl Heard {
    fn keep(&mut self, mut rows: Rows) -> Rows {
        let last = self.last.take().unwrap_or_default();
        for (at, missed) in self.said.iter_mut().zip([rows.no_review, rows.no_mine]) {
            if !missed {
                *at = Some(SystemTime::now());
            }
        }
        if rows.no_review {
            rows.review = last.review;
        }
        if rows.no_mine && self.said[1].is_some() {
            (rows.mine, rows.offers) = (last.mine, last.offers);
        }
        self.last = Some(rows.clone());
        rows
    }

    /// When all of it was read: as old as the older of the two.
    fn read(&self) -> Option<String> {
        let at = self.said[0]?.min(self.said[1]?);
        Some(chrono::DateTime::<chrono::Utc>::from(at).to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
    }
}

impl Lists {
    pub(super) fn kept_in(dir: PathBuf) -> Self {
        Lists { dir: Some(dir), ..Lists::default() }
    }

    fn kept_at(&self, repo: &str) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(format!("{}.json", crate::remote::hash(repo))))
    }

    fn of<T>(&self, repo: &str, f: impl FnOnce(&mut Heard) -> T) -> T {
        let mut all = self.of.lock().unwrap_or_else(|e| e.into_inner());
        let kept = || {
            let text = std::fs::read_to_string(self.kept_at(repo)?).ok()?;
            serde_json::from_str(&text).ok()
        };
        f(all.entry(repo.into()).or_insert_with(|| kept().unwrap_or_default()))
    }

    fn keep(&self, repo: &str, heard: &Heard) {
        let Some(file) = self.kept_at(repo) else { return };
        let kept = serde_json::to_string(heard).map_err(Into::into);
        if let Err(e) = kept.and_then(|text| crate::remote::write_private(&file, &text)) {
            tracing::warn!(target: "murdock::remote", "{}: {e:#}", file.display());
        }
    }

    fn wrote(&self, repo: &str, known: impl FnOnce(&mut Rows)) {
        self.of(repo, |h| {
            h.wrote = Some(Instant::now());
            if let Some(rows) = h.last.as_mut() {
                known(rows);
                self.keep(repo, h);
            }
        });
    }

    pub(super) fn written(&self, repo: &str) {
        self.wrote(repo, |_| ());
    }

    pub(super) fn answered(&self, repo: &str, pr: u64, verdict: Option<VerdictKind>) {
        self.wrote(repo, |rows| {
            for r in rows.review.iter_mut().filter(|r| r.pr == pr) {
                let mine = |v: Option<VerdictKind>| u64::from(v == Some(VerdictKind::Approved));
                r.approvals = r.approvals.saturating_sub(mine(r.verdict)) + mine(verdict);
                r.waiting = verdict.is_none() && !r.draft;
                r.verdict = verdict;
            }
        });
    }

    pub(super) fn merged(&self, repo: &str, prs: &[u64]) {
        self.wrote(repo, |rows| {
            rows.review.retain(|r| !prs.contains(&r.pr));
            for at in (0..rows.mine.len()).rev() {
                let depth = rows.mine[at].depth;
                if rows.mine[at].pr.is_some_and(|pr| prs.contains(&pr)) {
                    rows.mine[at + 1..].iter_mut().take_while(|r| r.depth > depth).for_each(|r| r.depth -= 1);
                    rows.mine.remove(at);
                }
            }
        });
    }
}

pub(super) fn home(
    lists: &Arc<Lists>,
    sessions: &[Arc<Session>],
    machine: &str,
    can_act: bool,
    fresh: bool,
) -> (Home, bool) {
    let asked = Instant::now();
    let ask: Vec<_> = sessions
        .iter()
        .map(|s| {
            let (s, lists, repo) = (s.clone(), lists.clone(), id_of(s));
            move || {
                let began = Instant::now();
                let waiting = lists.of(&repo, |h| match h.asked {
                    Some(at) if at.elapsed() >= SOON && at.elapsed() < LOST => true,
                    _ => {
                        h.asked = Some(asked);
                        false
                    }
                });
                if waiting {
                    return None;
                }
                let rows = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| repo_rows(&s, fresh)))
                    .unwrap_or_else(|_| Rows {
                        problem: Some("it could not be read".into()),
                        no_review: true,
                        no_mine: true,
                        ..Rows::default()
                    });
                lists.of(&repo, |h| {
                    h.asked = None;
                    if h.wrote.is_some_and(|at| at > began) {
                        return None;
                    }
                    let read = !rows.no_review || !rows.no_mine;
                    let rows = h.keep(rows);
                    if read {
                        lists.keep(&repo, h);
                    }
                    Some(rows)
                })
            }
        })
        .collect();
    let mut home = Home {
        machine: machine.into(),
        can_act,
        review: vec![],
        mine: vec![],
        offers: vec![],
        repos: vec![],
    };
    let mut refused = false;
    for (s, said) in sessions.iter().zip(each(ask, SOON)) {
        let (repo, connection) = (id_of(s), connection_of(s));
        let (rows, late) = match said {
            Said::This(Some(rows)) => (rows, false),
            _ => (lists.of(&repo, |h| h.last.clone()).unwrap_or_default(), true),
        };
        refused |= rows.refused;
        home.review.extend(rows.review);
        home.mine.extend(rows.mine);
        home.offers.extend(rows.offers);
        let read = lists.of(&repo, |h| h.read());
        home.repos.push(RepoNote { repo, connection, problem: rows.problem, read, late });
    }
    home.review.sort_by(|a, b| b.waiting.cmp(&a.waiting).then_with(|| b.updated.cmp(&a.updated)));
    home.offers.sort_by(|a, b| b.updated.cmp(&a.updated));
    (home, refused)
}

fn repo_rows(s: &Session, fresh: bool) -> Rows {
    let repo = id_of(s);
    if fresh {
        s.forge.invalidate_cache();
    }
    let (prs, mut problem, mut refused, no_review) = match s.forge.list_open_prs() {
        Ok(prs) => (prs, None, false, false),
        Err(e) => (Vec::new(), Some(trouble(&e)), forge::ErrorKind::of(&e).is_credentials(), true),
    };
    let caps = s.forge.capabilities();
    let review = prs
        .iter()
        .filter(|p| !p.author_is_me)
        .map(|p| {
            let verdict = my_verdict(p);
            ReviewRow {
                repo: repo.clone(),
                pr: p.id,
                title: p.title.clone(),
                author: p.author.clone(),
                face: face(&p.author_avatar),
                branch: p.source_branch.clone(),
                destination: p.goes_to().to_string(),
                updated: p.updated_on.clone(),
                draft: p.draft,
                waiting: p.waits_on_my_review(),
                verdict,
                approvals: p.approvals,
                comments: p.comment_count,
                keys: keys(&p.title, &p.source_branch),
                url: p.url.clone(),
                can_request_changes: caps.request_changes,
            }
        })
        .collect();
    let mut no_mine = false;
    let infos = match branches_heard(s) {
        Ok((infos, down)) => {
            if let Some(e) = down {
                no_mine = true;
                refused |= e.kind.is_credentials();
                problem.get_or_insert_with(|| "The host did not say how your branches stand".into());
            }
            infos
        }
        Err(e) => {
            no_mine = true;
            problem.get_or_insert(trouble(&e));
            Vec::new()
        }
    };
    let row = |depth, i: &BranchInfo| MineRow {
        more: branch::offered(s, &infos, i),
        ..mine_row(s, &infos, depth, i, true)
    };
    let mine = shown(&infos).iter().map(|(depth, i)| row(*depth, i)).collect();
    let offers = infos.iter().filter(|i| branch::is_offer(i)).map(|i| row(0, i)).collect();
    Rows { review, mine, offers, problem, refused, no_review, no_mine }
}

pub(super) fn mine_row(
    s: &Session,
    infos: &[BranchInfo],
    depth: usize,
    i: &BranchInfo,
    can_act: bool,
) -> MineRow {
    let pr = i.pr.as_ref();
    MineRow {
        repo: id_of(s),
        branch: i.branch.clone(),
        parent: i.parent.clone(),
        pr: pr.map(|p| p.id),
        title: i.title.clone(),
        depth: depth as u32,
        chip: i.state.chip().map(str::to_string),
        says: i.says(),
        tone: tone_of(i),
        op: row_op(s, infos, i).filter(|_| can_act),
        updated: i.updated.clone(),
        approvals: pr.map_or(0, |p| p.approvals),
        comments: pr.map_or(0, |p| p.comment_count),
        asked_for_changes: i.changes_requested(),
        approved: i.approval(),
        keys: keys(&i.title, &i.branch),
        url: pr.and_then(|p| p.url.clone()),
        more: Vec::new(),
        draft: pr.is_some_and(|p| p.draft),
        open: pr.is_some_and(|p| state_of(p.state) == ChangeState::Open),
    }
}

pub(super) fn connection_of(s: &Session) -> Option<String> {
    s.account().filter(|_| !s.repo.is_local())
}

pub(super) fn face(url: &Option<String>) -> Option<String> {
    url.clone().filter(|u| u.starts_with("https://"))
}

pub(super) fn keys(title: &str, branch: &str) -> Vec<String> {
    crate::tracker::keys_in([title, branch])
}

const FOUND: usize = 50;

const FIND: Duration = Duration::from_secs(12);

pub(super) fn find(sessions: &[Arc<Session>], filter: &forge::filter::Filter) -> Found {
    let filter = filter.clone();
    found(sessions, move |s| s.forge.list_prs(&filter, FOUND))
}

pub(super) fn linked(sessions: &[Arc<Session>], link: &str, repo: &crate::config::RepoRef, pr: u64) -> Found {
    let here: Vec<_> = sessions.iter().filter(|s| s.repo.same(repo)).cloned().collect();
    let mut out = found(&here, move |s| Ok(vec![s.forge.get_pr(pr)?]));
    let on = host_of(link);
    out.rows.retain(|r| r.url.as_deref().is_none_or(|u| host_of(u) == on));
    if out.rows.is_empty() && out.repos.is_empty() {
        let problem = Some("This repository is not added on the computer".into());
        let note = RepoNote { repo: repo.full_name(), connection: None, problem, read: None, late: false };
        return Found { rows: vec![], repos: vec![note] };
    }
    out
}

fn host_of(link: &str) -> String {
    let rest = link.trim().split_once("://").map_or(link.trim(), |(_, rest)| rest);
    let host = rest.split('/').next().unwrap_or_default();
    host.rsplit('@').next().unwrap_or_default().trim_start_matches("www.").to_lowercase()
}

fn found(
    sessions: &[Arc<Session>],
    ask: impl Fn(&Session) -> Result<Vec<forge::PullRequest>> + Clone + Send + 'static,
) -> Found {
    let ask: Vec<_> = sessions
        .iter()
        .map(|s| {
            let (s, ask) = (s.clone(), ask.clone());
            move || ask(&s)
        })
        .collect();
    let mut out = Found { rows: vec![], repos: vec![] };
    for (s, said) in sessions.iter().zip(each(ask, FIND)) {
        let (repo, connection) = (id_of(s), connection_of(s));
        let problem = match said {
            Said::This(Ok(prs)) => {
                out.rows.extend(prs.into_iter().map(|p| FoundRow {
                    repo: repo.clone(),
                    pr: p.id,
                    title: p.title,
                    author: p.author,
                    state: state_of(p.state),
                    draft: p.draft,
                    updated: p.updated_on,
                    url: p.url,
                }));
                continue;
            }
            Said::This(Err(e)) => trouble(&e),
            Said::Late => "it did not answer in time".into(),
            Said::Broke => "it could not be read".into(),
        };
        out.repos.push(RepoNote { repo, connection, problem: Some(problem), read: None, late: false });
    }
    out.rows.sort_by(|a, b| b.updated.cmp(&a.updated));
    out
}

fn state_of(s: PrState) -> ChangeState {
    match s {
        PrState::Merged => ChangeState::Merged,
        PrState::Declined | PrState::Superseded => ChangeState::Declined,
        _ => ChangeState::Open,
    }
}

pub(super) fn members(s: &Session) -> Result<Vec<MemberRow>> {
    Ok(s.forge
        .members()?
        .into_iter()
        .map(|m| MemberRow { id: m.id, name: m.name, face: face(&m.avatar) })
        .collect())
}

pub(super) fn moves(s: &Session, key: &str) -> Result<Moves> {
    let tracker = s.tracker.as_ref().ok_or_else(|| no(409, "no task tracker is set up here"))?;
    let to = crate::tracker::targets(tracker.as_ref(), &[key.to_string()])?;
    Ok(Moves { key: key.into(), to: to.into_iter().map(|t| t.to).collect() })
}

pub(super) fn branches(s: &Session) -> Result<Vec<BranchInfo>> {
    Ok(branches_heard(s)?.0)
}

fn branches_heard(s: &Session) -> Result<(Vec<BranchInfo>, crate::session::Down)> {
    let refs = match &s.git {
        Some(_) => Some(s.refs()?),
        None => None,
    };
    s.branch_states_over(refs.as_ref())
}

/// Mine, or perhaps mine: the host did not say.
pub(super) fn listed(i: &BranchInfo) -> bool {
    (i.state.mine() || i.pr_not_known()) && !i.base
}

pub(super) fn is_shown(i: &BranchInfo) -> bool {
    let decided =
        !matches!(i.state, BranchState::Branch { .. } | BranchState::TrunkAhead { .. } | BranchState::Merged);
    listed(i) && decided
}

pub(super) fn shown(infos: &[BranchInfo]) -> Vec<(usize, BranchInfo)> {
    let all: Vec<BranchInfo> = infos.iter().filter(|i| is_shown(i)).cloned().collect();
    let rows: Vec<(usize, BranchInfo)> =
        stack_order(&all).into_iter().map(|(depth, i)| (depth, i.clone())).collect();
    rows.chunk_by(|_, (depth, _)| *depth > 0)
        .filter(|stack| stack.iter().any(|(_, i)| i.state != BranchState::Declined))
        .flatten()
        .cloned()
        .collect()
}

fn tone_of(i: &BranchInfo) -> Tone {
    match &*i.stands_as() {
        _ if i.changes_requested() => Tone::Bad,
        BranchState::Open { draft: true, .. } | BranchState::Theirs { draft: true, .. } => Tone::Quiet,
        BranchState::Open { approved: true, .. } => Tone::Good,
        BranchState::Open { .. } | BranchState::Theirs { .. } => Tone::Info,
        BranchState::Unpushed { .. }
        | BranchState::TrunkAhead { .. }
        | BranchState::NeedsUpdate
        | BranchState::Outdated { .. }
        | BranchState::RemoteChanged
        | BranchState::Behind { .. }
        | BranchState::ParentGone { .. }
        | BranchState::Diverged => Tone::Warn,
        BranchState::Conflict | BranchState::Unmergeable { .. } => Tone::Bad,
        BranchState::Branch { .. }
        | BranchState::NotKnown
        | BranchState::Local { .. }
        | BranchState::Merged
        | BranchState::Declined => Tone::Quiet,
    }
}

fn own(s: &Session, i: &BranchInfo, op: Op) -> Option<OpButton> {
    let op = match op {
        Op::Submit { .. } | Op::Push { .. } => OpKind::Push,
        Op::Restack { .. } => OpKind::Restack,
        Op::Sync { .. } => OpKind::Sync,
        Op::Pull { .. } => OpKind::Pull,
        Op::NewPr { .. } if i.facts.on_origin && !s.local_only() => {
            return Some(OpButton { op: OpKind::OpenOnHost, label: "Create PR".into() });
        }
        Op::NewPr { .. } => OpKind::Open,
        Op::Retrack { .. } | Op::PutOn { .. } => OpKind::Retarget,
        Op::Delete { .. } => OpKind::Delete,
        Op::PushTrunk { .. } => OpKind::PushTrunk,
        Op::OpenPr { .. } | Op::Resolve { .. } => return None,
    };
    Some(OpButton { op, label: i.action_label(s.sync_how())? })
}

pub(super) fn first(s: &Session, infos: &[BranchInfo], i: &BranchInfo, unasked: bool) -> Option<First> {
    offers::first(&infos.iter().collect::<Vec<_>>(), i, s.local_only(), unasked)
}

/// The button of what is first on the page of `i`, but for one that opens another page.
fn button(s: &Session, i: Option<&BranchInfo>, first: First, to_ask: &[forge::Member]) -> Option<OpButton> {
    let (op, label) = match first {
        First::Own(op) => return own(s, i?, op),
        First::PushStack(push) => (OpKind::PushStack, push.label()),
        First::After { .. } => (OpKind::Restack, "Restack".into()),
        First::Ready => (OpKind::Ready, crate::stack::asked::ready_label(true, to_ask)),
        First::Ask => (OpKind::Ready, crate::stack::asked::ready_label(false, to_ask)),
        First::Merge => (OpKind::Merge, "Merge".into()),
        First::Below(_) => return None,
    };
    Some(OpButton { op, label })
}

pub(super) fn page_op(s: &Session, infos: &[BranchInfo], i: &BranchInfo) -> Option<OpButton> {
    button(s, Some(i), first(s, infos, i, false)?, &[])
}

/// A row's own: what its page puts first where that is more than what any open pull request has.
fn row_op(s: &Session, infos: &[BranchInfo], i: &BranchInfo) -> Option<OpButton> {
    page_op(s, infos, i).filter(|b| match b.op {
        OpKind::Merge => matches!(i.state, BranchState::Open { approved: true, .. }),
        OpKind::Ready => false,
        _ => true,
    })
}

fn my_verdict(p: &PullRequest) -> Option<VerdictKind> {
    p.reviewers.iter().filter(|r| r.is_me).find_map(verdict_of)
}

fn verdict_of(r: &forge::Reviewer) -> Option<VerdictKind> {
    match (r.approved, r.changes_requested) {
        (_, true) => Some(VerdictKind::ChangesRequested),
        (true, _) => Some(VerdictKind::Approved),
        _ => None,
    }
}

/// Whom a local pull request asks once it is pushed.
fn to_ask(s: &Session, branch: &str) -> Vec<ReviewerRow> {
    let Ok(git) = s.git() else { return Vec::new() };
    let Ok(store) = crate::stack::Store::load(git) else { return Vec::new() };
    let to_ask = crate::stack::asked::of(git, s.forge.as_ref(), &store, branch);
    to_ask.people.iter().map(unasked).collect()
}

fn unasked(m: &forge::Member) -> ReviewerRow {
    ReviewerRow {
        face: face(&m.avatar),
        id: Some(m.id.clone()),
        name: m.name.clone(),
        is_me: false,
        verdict: None,
        unasked: true,
    }
}

pub(super) fn change(s: &Session, r: &Reading, can_act: bool) -> Change {
    let pr = r.pr.as_ref();
    let mine = r.commit.is_none() && pr.is_none_or(|p| p.author_is_me);
    let state = pr.map_or(ChangeState::Local, |p| state_of(p.state));
    let caps = s.forge.capabilities();
    let open = can_act && state == ChangeState::Open;
    let infos: Vec<BranchInfo> = match s.git.is_some() && mine {
        true => branches(s)
            .inspect_err(|e| tracing::warn!(target: "murdock::remote", "{}: {e:#}", r.repo))
            .unwrap_or_default(),
        false => Vec::new(),
    };
    let trunk = match mine && infos.iter().all(|i| i.branch != r.branch) {
        true => branch::trunk_row(s).filter(|t| t.branch == r.branch),
        false => None,
    };
    let here = trunk.as_ref().or_else(|| infos.iter().find(|i| i.branch == r.branch));
    let clash = pr
        .filter(|p| !mine && p.state == PrState::Open && super::act::conflicts(s, p))
        .map(|p| format!("conflicts with {}", p.destination_branch));
    let clashes = if clash.is_some() { Tone::Bad } else { Tone::Quiet };
    let auto_merge =
        state == ChangeState::Open && r.rules.as_ref().is_some_and(|r| r.auto_merge == Some(true));
    let merge = || OpButton { op: OpKind::Merge, label: "Merge".into() };
    let still_to_ask: Vec<forge::Member> =
        r.waiting.iter().filter(|m| pr.is_some_and(|p| !p.asks(&m.id))).cloned().collect();
    let is_unasked = !still_to_ask.is_empty();
    let leads = match (here, pr) {
        _ if !can_act || r.commit.is_some() => None,
        // Read by its branch, it is not the page of the pull request, which these are of.
        (Some(i), _) => first(s, &infos, i, is_unasked)
            .filter(|f| pr.is_some() || !matches!(f, First::Ready | First::Ask | First::Merge)),
        (None, Some(p)) => offers::first_of(p, is_unasked)
            .filter(|f| *f != First::Merge || super::act::lands_by_number(s, &infos, p)),
        (None, None) => None,
    };
    // A push of it opens a pull request on a host that can ask somebody.
    let opens = state == ChangeState::Local
        && r.commit.is_none()
        && trunk.is_none()
        && r.destination.is_some()
        && s.forge.kind() != forge::ProviderKind::Local;
    let available = |b: &OpButton| !auto_merge || b.op != OpKind::Merge;
    let waits = pr.filter(|p| p.state == PrState::Open).and_then(|p| {
        // What lands with it may be what waits.
        let chain = crate::stack::merge::chain_of(&infos, p);
        let with = infos.iter().filter(|i| chain.contains(&i.branch)).filter_map(|i| Some(i.pr.as_ref()?.id));
        super::act::unanswered(s, &with.chain([p.id]).collect::<Vec<_>>())
    });
    let asks_again = |mut b: OpButton| {
        if waits.is_some() && b.op == OpKind::Merge {
            b.label = super::act::ASK_AGAIN.into();
        }
        b
    };
    Change {
        repo: r.repo.clone(),
        pr: pr.map(|p| p.id),
        branch: r.branch.clone(),
        destination: r.destination.clone(),
        keys: keys(&r.title, &r.branch),
        title: r.title.clone(),
        description: r.description.clone(),
        written: match r.words.as_ref().and_then(|w| w.description.as_ref()) {
            Some(new) => new.text.clone(),
            None => pr.map_or(r.description.as_str(), PullRequest::written).to_string(),
        },
        words: r.words.as_ref().map(|w| Waiting {
            says: w.says(),
            changed: w.changed(),
            open: w.open,
            texts: w
                .asks()
                .into_iter()
                .map(|(field, w)| WaitingText {
                    what: field.label().into(),
                    mine: w.text.clone(),
                    host: w.host.clone(),
                })
                .collect(),
        }),
        author: match (pr, &r.commit) {
            (Some(p), _) => p.author.clone(),
            (None, Some(_)) => r.commits.first().map(|c| c.author.clone()).unwrap_or_default(),
            _ => "you".into(),
        },
        mine,
        state,
        commit: r.commit.clone(),
        draft: pr.is_some_and(|p| p.draft),
        url: pr.and_then(|p| p.url.clone()),
        updated: r.updated.clone(),
        rev: r.rev.clone(),
        head: pr.and_then(|p| p.source_commit.clone()),
        added: r.diff.added() as u32,
        removed: r.diff.removed() as u32,
        kinds: kinds::split(&r.diff, &r.docs.kinds)
            .into_iter()
            .map(|(k, n)| KindRow {
                kind: k.label().into(),
                files: n.files as u32,
                added: n.added as u32,
                removed: n.removed as u32,
            })
            .collect(),
        files: {
            let viewed = viewed_of(s, r);
            r.diff.files.iter().map(|f| file_row(f, &r.docs.kinds, &viewed)).collect()
        },
        reviewers: pr
            .map(|p| {
                let row = |x: &forge::Reviewer| ReviewerRow {
                    id: x.id.clone(),
                    name: x.name.clone(),
                    face: face(&x.avatar),
                    is_me: x.is_me,
                    verdict: verdict_of(x),
                    unasked: p.draft && !s.forge.kind().tells_on_drafts() && x.unanswered(),
                };
                p.reviewers.iter().map(row).chain(r.waiting.iter().map(unasked)).collect()
            })
            .or_else(|| opens.then(|| to_ask(s, &r.branch)))
            .unwrap_or_default(),
        verdict: pr.and_then(my_verdict),
        can: Can {
            comment: open,
            approve: open && (!mine || caps.authors_approve),
            request_changes: open && !mine && caps.request_changes,
            edit: can_act && mine && matches!(state, ChangeState::Open | ChangeState::Local),
            words: can_act
                && match pr {
                    Some(p) => crate::review::words::editable(p, r.rules.as_deref()),
                    None => mine && state == ChangeState::Local,
                },
            move_tasks: can_act && s.tracker.is_some(),
            ask_again: open && mine && caps.rerequests,
            mark_viewed: can_act && r.commit.is_none(),
            review: open && s.common_dir().is_some(),
            comment_lines: open,
            browse: s.git().is_ok(),
            add_files: can_act && r.commit.is_none() && s.git().is_ok(),
        },
        builds: r
            .builds
            .iter()
            .map(|b| BuildRow {
                key: build_key(b),
                name: b.name.clone(),
                state: run_state(b.state),
                description: b.description.clone(),
                updated: b.updated_on.clone(),
                url: b.url.clone(),
                can_rerun: can_act && s.forge.can_rerun(b),
            })
            .collect(),
        auto_merge,
        cancel_auto_merge: (auto_merge && can_act)
            .then(|| OpButton { op: OpKind::CancelAutoMerge, label: "Cancel auto-merge".into() }),
        gates: {
            let stuck = match here {
                Some(i) if i.clashes_with().is_some() || i.state == BranchState::Conflict => {
                    Some("Resolve its conflicts on the computer".into())
                }
                _ => clash.as_ref().and(pr).map(|p| format!("{} has to resolve its conflicts", p.author)),
            };
            let others = r.rules.iter().flat_map(|rules| rules.blocking());
            let said = stuck.is_some();
            let others = others.filter(|c| !(said && c.rule == rules::Rule::Conflicts)).map(gate);
            let unbuilt = r.unbuilt.map(|why| NoteView { says: why.says().into(), tone: Tone::Warn });
            stuck
                .map(|says| NoteView { says, tone: Tone::Bad })
                .into_iter()
                .chain(others)
                .chain(unbuilt)
                .collect()
        },
        threads: threads(r),
        tasks: tasks(&r.tasks),
        commits: r.commits.clone(),
        more: match here.filter(|i| can_act && i.state.mine()) {
            Some(i) => branch::more(s, &infos, i),
            None => pr.filter(|p| open && !mine && !p.draft).map(|_| merge()).into_iter().collect(),
        }
        .into_iter()
        .chain((leads == Some(First::Ask)).then(merge))
        .filter(available)
        .map(asks_again)
        .collect(),
        below: match &leads {
            Some(First::Below(b)) => infos.iter().find(|i| i.branch == *b).map(|i| BelowRow {
                branch: i.branch.clone(),
                pr: i.page_pr().map(|p| p.id),
                label: i.page_pr().map_or(format!("Open {b}"), |p| format!("Open #{}", p.id)),
            }),
            _ => None,
        },
        op: leads.and_then(|f| button(s, here, f, &still_to_ask)).filter(available).map(asks_again),
        waits: waits.as_ref().map(|asked| asked.says("")),
        undo: match can_act && mine && s.git.is_some() {
            true => super::act::undo_button(s, &r.branch),
            false => None,
        },
        says: here.map(BranchInfo::says).or(clash),
        tone: here.map_or(clashes, tone_of),
        unpushed: r.commits.iter().filter(|c| c.unpushed).count() as u32,
        stack: stack_around(&infos.iter().filter(|i| is_shown(i)).cloned().collect::<Vec<_>>(), &r.branch),
        pictures: pictures::rows(s, r),
        kept_files: pictures::kept_files(s, r),
        artifacts: artifact::rows(r),
        artifacts_unread: r.artifacts.as_ref().err().cloned(),
    }
}

fn gate(c: &rules::Check) -> NoteView {
    let tone = if c.own_word() == rules::Word::Waiting { Tone::Warn } else { Tone::Bad };
    NoteView { says: c.says(), tone }
}

fn stack_around(infos: &[BranchInfo], branch: &str) -> Vec<StackRow> {
    let ordered = stack_order(infos);
    let Some(at) = ordered.iter().position(|(_, i)| i.branch == branch) else { return Vec::new() };
    let from = ordered[..=at].iter().rposition(|(depth, _)| *depth == 0).unwrap_or(0);
    let to =
        ordered[at + 1..].iter().position(|(depth, _)| *depth == 0).map_or(ordered.len(), |n| at + 1 + n);
    if to - from < 2 {
        return Vec::new();
    }
    ordered[from..to]
        .iter()
        .map(|(_, i)| StackRow {
            branch: i.branch.clone(),
            pr: i.pr.as_ref().map(|p| p.id),
            title: i.title.clone(),
            says: i.says(),
            tone: tone_of(i),
            here: i.branch == branch,
        })
        .collect()
}

fn marks_of(r: &Reading) -> String {
    match &r.pr {
        Some(p) => viewed::of_pr(p.id),
        None => viewed::of_branch(&r.branch),
    }
}

fn viewed_of(s: &Session, r: &Reading) -> HashSet<String> {
    if r.commit.is_some() {
        return HashSet::new();
    }
    let marks = s.git().and_then(|g| viewed::load(g.git_common_dir(), &marks_of(r)));
    match marks {
        Ok(m) => viewed::still_viewed(&m, &r.diff.files).into_iter().collect(),
        Err(e) => {
            tracing::warn!(target: "murdock::remote", "viewed files not read: {e:#}");
            HashSet::new()
        }
    }
}

pub(super) fn mark_viewed(s: &Session, r: &Reading, path: &str, on: bool) -> Result<Done> {
    let f = r
        .diff
        .files
        .iter()
        .find(|f| f.path == path)
        .ok_or_else(|| no(404, format!("{path} is not in it")))?;
    let at = on.then(|| viewed::fingerprint(f));
    viewed::mark(s.git()?.git_common_dir(), &marks_of(r), path, at)?;
    Ok(Done { said: if on { "Viewed".into() } else { "Not viewed".into() } })
}

fn file_row(f: &review::FileDiff, rules: &kinds::Rules, viewed: &HashSet<String>) -> FileRow {
    FileRow {
        path: f.path.clone(),
        old_path: f.old_path.clone().filter(|o| *o != f.path),
        status: match f.status {
            review::FileStatus::Added => FileStatus::Added,
            review::FileStatus::Deleted => FileStatus::Deleted,
            review::FileStatus::Modified => FileStatus::Modified,
            review::FileStatus::Renamed => FileStatus::Renamed,
        },
        added: f.lines_of(LineKind::Added) as u32,
        removed: f.lines_of(LineKind::Removed) as u32,
        kind: rules.kind_of(&f.path).label().into(),
        viewed: viewed.contains(&f.path),
    }
}

fn tasks(t: &Tasks) -> Vec<TaskRow> {
    if !t.issues.is_empty() {
        let row = |i: &crate::tracker::Issue| TaskRow {
            key: i.key.clone(),
            summary: i.summary.clone(),
            status: i.status.clone(),
            url: i.url.clone(),
        };
        return t.issues.iter().map(row).collect();
    }
    let Some(links) = t.links.as_ref().filter(|_| t.error.is_some()) else { return Vec::new() };
    t.keys
        .iter()
        .map(|k| TaskRow {
            key: k.clone(),
            summary: String::new(),
            status: String::new(),
            url: links.url_for(k),
        })
        .collect()
}

const JS_MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;
const PHONE_PENDING_ID_BASE: u64 = 1 << 52;
const _: () = assert!(PHONE_PENDING_ID_BASE < JS_MAX_SAFE_INTEGER && PENDING_ID_BASE > JS_MAX_SAFE_INTEGER);

fn to_phone_id(id: u64) -> u64 {
    id.checked_sub(PENDING_ID_BASE).map_or(id, |i| PHONE_PENDING_ID_BASE + i)
}

pub(super) fn from_phone_id(id: u64) -> u64 {
    id.checked_sub(PHONE_PENDING_ID_BASE).map_or(id, |i| PENDING_ID_BASE + i)
}

fn threads(r: &Reading) -> Vec<Thread> {
    let Reading { comments, diff, .. } = r;
    let ahead = r.ahead.as_deref();
    let kept = forge::artifacts::kept_as(r.artifacts.iter().flatten());
    let all: Vec<&Comment> = comments.iter().collect();
    let mut out = Vec::new();
    let talks = crate::forge::conversations(&all).into_iter();
    for (root, said) in talks.filter(|(_, said)| !forge::artifacts::announces(said, &kept)) {
        let said: Vec<CommentRow> = said
            .iter()
            .filter(|c| !c.deleted)
            .map(|c| CommentRow {
                id: to_phone_id(c.id),
                author: c.author.clone(),
                face: face(&c.author_avatar),
                mine: c.author_is_me,
                body: forge::artifacts::without_marker(c).unwrap_or(&c.body).into(),
                created: c.created_on.clone(),
                pending: c.pending,
            })
            .collect();
        if said.is_empty() {
            continue;
        }
        let first = comments.iter().find(|c| c.id == root);
        let inline = first.and_then(|c| c.inline.as_ref());
        let here = inline
            .and_then(|a| match ahead {
                Some(ahead) => ahead.to_local(a),
                None => Some(a.clone()),
            })
            .filter(|a| diff.locate(&a.path, a.to, a.from).is_some());
        let at = here.as_ref().or(inline);
        out.push(Thread {
            id: to_phone_id(root),
            at: at.map(|a| At {
                path: a.path.clone(),
                new: a.to,
                old: a.from.filter(|_| a.to.is_none()),
                start: if a.to.is_some() { a.start_to } else { a.start_from }
                    .filter(|s| Some(*s) < a.to.or(a.from)),
            }),
            outdated: inline.is_some() && here.is_none(),
            resolved: first.is_some_and(|c| c.resolved),
            comments: said,
        });
    }
    out
}

pub(super) fn file(s: &Session, r: &Reading, path: &str) -> Result<FileView> {
    let f = (r.diff.files.iter().find(|f| f.path == path))
        .ok_or_else(|| no(404, format!("the change has no {path}")))?;
    let lines: usize = f.hunks.iter().map(|h| h.lines.len()).sum();
    let syntax = s
        .review_git()
        .ok()
        .and_then(|git| highlight::parse_file(&git, r.head.as_deref(), f).ok())
        .unwrap_or_default();
    let mut room = text::Room::of(FILE_LINES);
    let mut hunks = Vec::new();
    for h in &f.hunks {
        let fit = h.lines.iter().take_while(|l| room.takes(&l.text));
        let lines: Vec<LineView> = fit.map(|l| line(l, &syntax, r, path)).collect();
        if lines.is_empty() {
            break;
        }
        hunks.push(HunkView { id: h.id.clone(), context: h.context.clone(), lines });
    }
    let sent: usize = hunks.iter().map(|h| h.lines.len()).sum();
    let note = match f.binary {
        true => Some("This is not a text file.".to_string()),
        false if f.held.is_some() => {
            Some("This change is too long for the phone. Read it on your computer.".into())
        }
        false if lines == 0 => Some("No lines changed.".to_string()),
        false if sent < lines => Some(first_of(sent, lines)),
        false => None,
    };
    Ok(FileView { path: path.into(), rev: r.rev.clone(), hunks, note })
}

/// Why the rest of a file is not here.
pub(super) fn first_of(sent: usize, lines: usize) -> String {
    format!("The first {sent} of {lines} lines. The rest are on your computer.")
}

fn line(l: &review::Line, syntax: &highlight::FileSyntax, r: &Reading, path: &str) -> LineView {
    let (side, no) = match l.kind {
        LineKind::Removed => (&syntax.old, l.old_no),
        _ => (&syntax.new, l.new_no),
    };
    let colors = no.and_then(|n| side.get(n as usize - 1));
    let side = match l.kind {
        LineKind::Context => Side::Same,
        LineKind::Added => Side::Added,
        LineKind::Removed => Side::Removed,
    };
    LineView {
        unpushed: r.ahead.as_ref().is_some_and(|a| a.unpushed(path, l.kind, l.old_no, l.new_no)),
        ..text::line(side, (l.old_no, l.new_no), &l.text, colors, &l.emphasis)
    }
}

fn run_state(s: BuildState) -> RunState {
    match s {
        BuildState::Passed => RunState::Passed,
        BuildState::Failed => RunState::Failed,
        BuildState::Running => RunState::Running,
        BuildState::Stopped => RunState::Stopped,
        BuildState::Unknown => RunState::Unknown,
    }
}

fn build_key(b: &forge::Build) -> String {
    crate::remote::hash(&format!("{}\0{}", b.name, b.url.as_deref().unwrap_or_default()))[..12].to_string()
}

pub(super) fn find_build<'a>(builds: &'a [forge::Build], key: &str) -> Result<&'a forge::Build> {
    builds
        .iter()
        .find(|b| build_key(b) == key)
        .ok_or_else(|| no(404, "that build is not on this change any more"))
}

pub(super) fn build(s: &Session, r: &Reading, key: &str) -> Result<BuildView> {
    let b = find_build(&r.builds, key)?;
    let mut out = BuildView {
        name: b.name.clone(),
        state: run_state(b.state),
        steps: vec![],
        tests: vec![],
        note: None,
    };
    let Some(id) = s.forge.ci_run_of(b)? else {
        out.note = Some("Another service published this. Its steps and log are on its own page.".into());
        return Ok(out);
    };
    let run = s.forge.ci_run(&id)?;
    out.state = run_state(run.state);
    out.steps = run
        .steps
        .iter()
        .map(|st| BuildStep {
            id: st.id.clone(),
            name: st.name.clone(),
            state: run_state(st.state),
            seconds: st.seconds,
        })
        .collect();
    // A request a step on some hosts, and the page asks again and again while the run goes on.
    if run.done || run.steps.iter().any(|st| st.state == BuildState::Failed) {
        let tests = s.forge.ci_tests(&id, None).unwrap_or_default().into_iter();
        out.tests = tests
            .map(|t| FailedTest { step: t.step, name: t.name, message: t.message.map(|m| text::block(&m)) })
            .collect();
    }
    Ok(out)
}

pub(super) fn build_log(s: &Session, r: &Reading, key: &str, step: &str) -> Result<LogView> {
    let b = find_build(&r.builds, key)?;
    let id = s.forge.ci_run_of(b)?.ok_or_else(|| no(404, "this build has no log here"))?;
    let run = s.forge.ci_run(&id)?;
    let step = (run.steps.iter().find(|x| x.id == step))
        .ok_or_else(|| no(404, "that step is not in this build any more"))?;
    // Read after the step, so the log of one that was done is whole.
    let full = s.forge.ci_log(&id, &step.id)?;
    let (lines, omitted) = text::log_end(&full, LOG_LINES);
    Ok(LogView { omitted, lines, done: step.done })
}

pub(super) fn strategy(s: &Session, offered: &[MergeStrategy], commits: Option<usize>) -> MergeStrategy {
    if commits.is_some_and(|n| n <= 1) && offered.contains(&MergeStrategy::Squash) {
        return MergeStrategy::Squash;
    }
    let picked = s.merge_picks.lock().unwrap_or_else(|e| e.into_inner()).strategy();
    picked
        .into_iter()
        .chain([s.merge])
        .chain(offered.iter().copied())
        .find(|m| offered.contains(m))
        .unwrap_or(s.merge)
}
