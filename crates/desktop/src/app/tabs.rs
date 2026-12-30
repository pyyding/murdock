use super::diff::{Counted, Text};
use super::swipe::Behind;
use super::{Load, Main, Pane, Read, composer::Composer, guess::Landing, ops::MergePreview, plural};
use crate::off::Off;
use crate::{
    change::{Change, Stage},
    diffview::{ClosedFile, DiffView},
    highlight,
    moved::Moved,
};
use gpui::{Context, SharedString, Window};
use murdock_core::forge::unbuilt::Unbuilt;
use murdock_core::forge::{ErrorKind, PrState};
use murdock_core::{git::Git, review::FileDiff, session::Session, stack::BranchInfo, trace::timed};
use std::{sync::Arc, time::Duration};

pub(super) const PREFETCH_WAIT: Duration = Duration::from_millis(250);

pub(super) const KEPT: usize = 20;

pub(super) const KEPT_FRESH: Duration = Duration::from_secs(2 * 60);

pub(super) const COMMITS_WARMED: usize = 12;

pub(super) const CLOSED_KEPT: usize = 50;

#[derive(Debug, Clone)]
pub(super) enum Closed {
    Change { key: DetailKey, at: usize, pane: Pane },
    File { key: DetailKey, file: Shut },
    History,
}

/// A file whose tab was closed, by its name: the page may be read again before the tab is brought back.
#[derive(Debug, Clone)]
pub(super) struct Shut {
    pub path: SharedString,
    /// The name the base had it under, where the change had renamed it.
    pub base: Option<SharedString>,
    /// The line it was read at.
    pub line: Option<Counted>,
    /// The name it had when `line` was counted.
    pub counted_in: SharedString,
    /// Where its tab stood.
    pub tab: ClosedFile,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum DetailKey {
    Pr {
        repo: usize,
        id: u64,
    },
    Draft {
        repo: usize,
        branch: String,
    },
    Commit {
        repo: usize,
        sha: String,
    },
    Uncommitted {
        repo: usize,
        branch: String,
    },
    /// No change: what the page says is in `Change::tag`, and it has no code.
    Tag {
        repo: usize,
        name: String,
    },
    /// A repository as its trunk is on origin, or one file of it.
    Repo {
        repo: usize,
        file: Option<String>,
    },
    /// The part of a change of one kind (its tests, its docs): of a change, never of a kind.
    Kind {
        of: ChangeKey,
        kind: murdock_core::review::kinds::Kind,
    },
}

/// A change's own page: what a kind's page is of.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum ChangeKey {
    Pr { repo: usize, id: u64 },
    Draft { repo: usize, branch: String },
    Commit { repo: usize, sha: String },
    Uncommitted { repo: usize, branch: String },
    Tag { repo: usize, name: String },
    Repo { repo: usize, file: Option<String> },
}

impl From<ChangeKey> for DetailKey {
    fn from(c: ChangeKey) -> DetailKey {
        match c {
            ChangeKey::Pr { repo, id } => DetailKey::Pr { repo, id },
            ChangeKey::Draft { repo, branch } => DetailKey::Draft { repo, branch },
            ChangeKey::Commit { repo, sha } => DetailKey::Commit { repo, sha },
            ChangeKey::Uncommitted { repo, branch } => DetailKey::Uncommitted { repo, branch },
            ChangeKey::Tag { repo, name } => DetailKey::Tag { repo, name },
            ChangeKey::Repo { repo, file } => DetailKey::Repo { repo, file },
        }
    }
}

impl ChangeKey {
    pub(super) fn repo(&self) -> usize {
        match self {
            ChangeKey::Pr { repo, .. }
            | ChangeKey::Draft { repo, .. }
            | ChangeKey::Commit { repo, .. }
            | ChangeKey::Uncommitted { repo, .. }
            | ChangeKey::Tag { repo, .. }
            | ChangeKey::Repo { repo, .. } => *repo,
        }
    }

    pub(super) fn target(&self) -> String {
        match self {
            ChangeKey::Pr { id, .. } => format!("#{id}"),
            ChangeKey::Draft { branch, .. } => branch.clone(),
            ChangeKey::Commit { sha, .. } => sha[..sha.len().min(7)].to_string(),
            ChangeKey::Uncommitted { branch, .. } => format!("{branch} (uncommitted)"),
            ChangeKey::Tag { name, .. } => name.clone(),
            ChangeKey::Repo { file, .. } => file.clone().unwrap_or_else(|| "the repository's page".into()),
        }
    }
}

impl DetailKey {
    /// The change this page is of: itself, or the change a kind's page is of.
    pub(super) fn change(&self) -> ChangeKey {
        match self.clone() {
            DetailKey::Pr { repo, id } => ChangeKey::Pr { repo, id },
            DetailKey::Draft { repo, branch } => ChangeKey::Draft { repo, branch },
            DetailKey::Commit { repo, sha } => ChangeKey::Commit { repo, sha },
            DetailKey::Uncommitted { repo, branch } => ChangeKey::Uncommitted { repo, branch },
            DetailKey::Tag { repo, name } => ChangeKey::Tag { repo, name },
            DetailKey::Repo { repo, file } => ChangeKey::Repo { repo, file },
            DetailKey::Kind { of, .. } => of,
        }
    }

    /// Where what the page has no commit for is on disk: a branch may be checked out in a worktree of its own.
    pub(super) fn git(&self, session: &Session) -> anyhow::Result<Git> {
        match self.change() {
            ChangeKey::Uncommitted { branch, .. } => session.work_on(&branch),
            _ => session.review_git(),
        }
    }

    /// The page of `kind` of `of`'s change.
    pub(super) fn kind_of(of: &DetailKey, kind: murdock_core::review::kinds::Kind) -> DetailKey {
        DetailKey::Kind { of: of.change(), kind }
    }

    /// Whether it is the page of one kind of `of`'s files.
    pub(super) fn is_kind_of(&self, of: &DetailKey) -> bool {
        matches!(self, DetailKey::Kind { of: mine, .. } if *mine == of.change())
    }

    pub(super) fn target(&self) -> String {
        match self {
            DetailKey::Kind { of, kind } => format!("{} ({})", of.target(), kind.key()),
            key => key.change().target(),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) enum Warm {
    Pr(u64),
    Draft(String),
    Commit(String),
    /// What the merge of this one takes.
    Rules(u64),
}

impl Warm {
    pub(super) fn key(&self, repo: usize) -> DetailKey {
        match self {
            Warm::Pr(id) | Warm::Rules(id) => DetailKey::Pr { repo, id: *id },
            Warm::Draft(branch) => DetailKey::Draft { repo, branch: branch.clone() },
            Warm::Commit(sha) => DetailKey::Commit { repo, sha: sha.clone() },
        }
    }

    pub(super) fn what(&self) -> String {
        match self {
            Warm::Pr(id) => format!("warm #{id}"),
            Warm::Draft(branch) => format!("warm {branch}"),
            Warm::Commit(sha) => format!("warm {}", &sha[..sha.len().min(7)]),
            Warm::Rules(id) => format!("warm the rules of #{id}"),
        }
    }
}

fn open_pr(info: &BranchInfo) -> Option<u64> {
    info.pr.as_ref().filter(|pr| pr.state == PrState::Open).map(|pr| pr.id)
}

impl DetailKey {
    pub(super) fn of_info(repo: usize, info: &BranchInfo) -> DetailKey {
        match info.page_pr() {
            Some(pr) => DetailKey::Pr { repo, id: pr.id },
            None => DetailKey::Draft { repo, branch: info.branch.clone() },
        }
    }

    pub(super) fn repo(&self) -> usize {
        match self {
            DetailKey::Pr { repo, .. }
            | DetailKey::Draft { repo, .. }
            | DetailKey::Commit { repo, .. }
            | DetailKey::Uncommitted { repo, .. }
            | DetailKey::Tag { repo, .. }
            | DetailKey::Repo { repo, .. } => *repo,
            DetailKey::Kind { of, .. } => of.repo(),
        }
    }
}

pub(super) struct Tab {
    pub(super) id: u64,
    pub(super) key: DetailKey,
    pub(super) read: Read<Change>,
    pub(super) view: DiffView,
    pub(super) composer: Option<Composer>,
    pub(super) merge: Option<MergePreview>,
    pub(super) pane: Pane,
    pub(super) back: Vec<Visit>,
    pub(super) forward: Vec<Visit>,
    pub(super) stale: bool,
}

/// The page in front was open already, in the tab it stands in, when a press elsewhere brought it up.
#[derive(Clone, Copy)]
pub(super) struct Hop {
    /// The tab the press was in, or none for the list.
    from: Option<u64>,
    /// The newest visit there was then (`Nav::visits`): those up to it are not how the page was come to.
    under: u64,
}

/// A tab that Back left for another, or for the list, as it stood then.
pub(super) struct Ahead {
    tab: u64,
    hops: Vec<Hop>,
    forward: Vec<Visit>,
}

#[cfg(test)]
impl Ahead {
    pub(super) fn goes_to(&self, id: u64) -> bool {
        self.forward.iter().any(|v| v.key == DetailKey::Pr { repo: 0, id })
    }
}

pub(super) struct Visit {
    /// Counts up over every tab, so a later one behind a page is always the higher.
    nth: u64,
    pub(super) key: DetailKey,
    read: Read<Change>,
    view: DiffView,
    merge: Option<MergePreview>,
    pane: Pane,
}

const VISITS_KEPT: usize = 20;

/// What makes a page the one in front. With none of it that is the list.
pub(super) struct Standing {
    active: Option<usize>,
    key: Option<DetailKey>,
    read: Option<Read<Change>>,
    /// None leaves the one there is.
    view: Option<DiffView>,
    pane: Pane,
    composer: Option<Composer>,
}

impl Default for Standing {
    fn default() -> Self {
        Self { active: None, key: None, read: None, view: None, pane: Pane::Overview, composer: None }
    }
}

impl Tab {
    pub(super) fn new(key: DetailKey, pane: Pane) -> Tab {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Tab {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            key,
            read: Read::new(),
            view: DiffView::new(),
            composer: None,
            merge: None,
            pane,
            back: Vec::new(),
            forward: Vec::new(),
            stale: false,
        }
    }

    pub(super) fn label(&self) -> String {
        label_of(&self.read.state, &self.key)
    }
}

pub(super) fn label_of(state: &Load<Change>, key: &DetailKey) -> String {
    match key {
        // A kind's page names the change it is of: "Tests of #12".
        DetailKey::Kind { of, kind } => format!("{} of {}", kind.label(), change_label(&Load::Loading, of)),
        key => change_label(state, &key.change()),
    }
}

fn change_label(state: &Load<Change>, key: &ChangeKey) -> String {
    match (state, key) {
        (Load::Ready(c), ChangeKey::Pr { id, .. }) => format!("#{id} {}", c.title()),
        (_, ChangeKey::Pr { id, .. }) => format!("#{id}"),
        (_, ChangeKey::Draft { branch, .. }) => branch.clone(),
        (Load::Ready(c), ChangeKey::Commit { .. }) => format!("{} {}", c.subtitle(), c.title()),
        (_, ChangeKey::Commit { sha, .. }) => sha.get(..7).unwrap_or(sha).to_string(),
        (_, ChangeKey::Uncommitted { branch, .. }) => format!("uncommitted {branch}"),
        (_, ChangeKey::Tag { name, .. }) => name.clone(),
        (Load::Ready(c), ChangeKey::Repo { file: None, .. }) => c.title().to_string(),
        (_, key @ ChangeKey::Repo { .. }) => key.target(),
    }
}

const PARSE_AT_ONCE: usize = 4;
const LAND_EVERY: std::time::Duration = std::time::Duration::from_millis(120);

impl Main {
    pub(super) fn show_tab(&mut self, key: DetailKey, cx: &mut Context<Self>) -> bool {
        match self.tabs.iter().position(|t| t.key == key) {
            Some(ix) => {
                if self.active != Some(ix) {
                    let hops = self.hopped();
                    self.ends_ahead();
                    self.switch_tab(Some(ix), cx);
                    self.nav.hops = hops;
                }
                if std::mem::take(&mut self.tabs[ix].stale)
                    && matches!(self.reading.detail(), Some(Load::Ready(_)))
                {
                    self.running.follow.moved.remove(&key);
                    self.reading.rereading = Some(key.clone());
                }
                let loaded = matches!(self.reading.detail(), Some(Load::Ready(_)))
                    && self.reading.rereading.as_ref() != Some(&key);
                crate::frames::notify(cx);
                return loaded;
            }
            None => {
                self.drop_selection();
                self.nav.hops = self.hopped();
                self.ends_ahead();
                self.stash_active(cx);
                self.tabs.push(Tab::new(key.clone(), Pane::Overview));
                self.active = Some(self.tabs.len() - 1);
                self.reading.detail_key = Some(key);
                self.reading.detail_view = DiffView::new();
                self.composer = None;
                self.running.merge.shut();
                self.reading.set_pane(Pane::Overview);
            }
        }
        self.reading.detail = Some(Read::new());
        crate::frames::notify(cx);
        false
    }

    pub(super) fn change_of(&self, key: &DetailKey) -> Option<&Change> {
        self.page_of(key).map(|(c, _)| c)
    }

    /// The same, of a page that was left as well.
    pub(super) fn held_page(&self, key: &DetailKey) -> Option<&Change> {
        let left = || self.tabs.iter().flat_map(|tab| &tab.back).filter(|visit| visit.key == *key);
        self.change_of(key).or_else(|| left().find_map(|visit| visit.read.ready()))
    }

    pub(super) fn page_of(&self, key: &DetailKey) -> Option<(&Change, &DiffView)> {
        let (read, view) = if self.reading.detail_key.as_ref() == Some(key) {
            (self.reading.detail.as_ref()?, &self.reading.detail_view)
        } else {
            let tab = self.tabs.iter().find(|t| &t.key == key)?;
            (&tab.read, &tab.view)
        };
        Some((read.ready()?, view))
    }

    pub(super) fn change_of_mut(&mut self, key: &DetailKey) -> Option<&mut Change> {
        let state = if self.reading.detail_key.as_ref() == Some(key) {
            self.reading.detail_mut()?
        } else {
            &mut self.tabs.iter_mut().find(|t| &t.key == key)?.read.state
        };
        match state {
            Load::Ready(c) => Some(c),
            _ => None,
        }
    }

    pub(super) fn highlight_change(&mut self, key: DetailKey, cx: &mut Context<Self>) {
        self.offer_languages_of(&key, cx);
        self.colour_change(&key, false, cx);
    }

    /// Colours its files, or, once a language came, those that are plain and those that hold other languages.
    pub(super) fn colour_change(&mut self, key: &DetailKey, plain: bool, cx: &mut Context<Self>) {
        let key = key.clone();
        let Some(session) = self.repos.session(key.repo()) else { return };
        let Some(change) = self.change_of(&key) else { return };
        let Some(src) = change.source.as_ref() else { return };
        let rev = src.rev.clone();
        let files: Vec<(usize, FileDiff)> = highlight::plan(None, &src.diff.files)
            .into_iter()
            .filter(|(ix, planned)| {
                let holds_others = |l: &highlight::Lang| l.pack().injections.is_some();
                planned
                    .as_ref()
                    .is_ok_and(|lang| !plain || !change.highlights.contains_key(ix) || holds_others(lang))
            })
            .filter_map(|(ix, _)| src.diff.files.get(ix).map(|f| (ix, f.clone())))
            .collect();
        if files.is_empty() {
            return;
        }
        // Read again meanwhile, another file may stand where these colours go.
        let colouring = Arc::new(());
        if let Some(change) = self.change_of_mut(&key) {
            change.colouring = colouring.clone();
        }
        cx.spawn(async move |this, cx| {
            let mut batch = Vec::new();
            let mut landed_at: Option<std::time::Instant> = None;
            let chunks: Vec<Vec<(usize, FileDiff)>> =
                files.chunks(PARSE_AT_ONCE).map(<[(usize, FileDiff)]>::to_vec).collect();
            let last = chunks.len().saturating_sub(1);
            for (n, chunk) in chunks.into_iter().enumerate() {
                let tasks: Vec<_> = chunk
                    .into_iter()
                    .map(|(ix, file)| {
                        let (session, key, rev) = (session.clone(), key.clone(), rev.clone());
                        cx.background_executor().off(move || {
                            let git = key.git(&session).ok()?;
                            highlight::parse_file(&git, rev.as_deref(), &file).ok().map(|p| (ix, p))
                        })
                    })
                    .collect();
                for task in tasks {
                    batch.extend(task.await);
                    crate::memory::soon();
                }
                let due = landed_at.is_none_or(|at| at.elapsed() >= LAND_EVERY);
                if batch.is_empty() || (!due && n != last) {
                    continue;
                }
                let parsed = std::mem::take(&mut batch);
                let landed = this.update(cx, |this, cx| {
                    let page = this.change_of_mut(&key);
                    if let Some(change) = page.filter(|c| Arc::ptr_eq(&c.colouring, &colouring)) {
                        let highlights = Arc::make_mut(&mut change.highlights);
                        for (ix, p) in parsed {
                            highlights.insert(ix, p);
                        }
                        crate::frames::notify(cx);
                    }
                });
                if landed.is_err() {
                    return;
                }
                landed_at = Some(std::time::Instant::now());
            }
        })
        .detach();
    }

    pub(super) fn serve_kept(&mut self, key: &DetailKey, cx: &mut Context<Self>) -> bool {
        let Some(ix) = self.reading.kept.iter().position(|(k, ..)| k == key) else { return false };
        let (_, change, at) = self.reading.kept.remove(ix);
        let fresh = at.elapsed() < KEPT_FRESH && !self.outrun(key, &change);
        self.deliver(key, Ok(change), cx);
        if !fresh {
            self.reading.rereading = Some(key.clone());
        }
        fresh
    }

    pub(super) fn warm(&mut self, repo: usize, want: Vec<Warm>, cx: &mut Context<Self>) {
        self.reading.prefetch = None;
        let Some(session) = self.repos.session(repo) else { return };
        let here = self.reading.detail_key.clone();
        let left = self.left_here().cloned();
        let want: Vec<Warm> = want
            .into_iter()
            .filter(|w| {
                let key = w.key(repo);
                let has = match w {
                    Warm::Rules(id) => self.rules_known_of(repo, *id),
                    _ => self.reading.kept.iter().any(|(k, _, at)| *k == key && at.elapsed() < KEPT_FRESH),
                };
                here.as_ref() != Some(&key) && !has && !self.tabs.iter().any(|t| t.key == key)
            })
            .collect();
        if want.is_empty() {
            return;
        }
        self.reading.prefetch = Some(cx.spawn(async move |this, cx| {
            let mut waited = false;
            for w in want {
                let key = w.key(repo);
                // The page just left is wanted back sooner than any other is wanted at all.
                if !waited && left.as_ref() != Some(&key) {
                    cx.background_executor().timer(PREFETCH_WAIT).await;
                    waited = true;
                }
                let wanted = this.read_with(cx, |this, _| {
                    this.reading.detail_key.as_ref() != Some(&key) && !this.tabs.iter().any(|t| t.key == key)
                });
                match wanted {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(_) => return,
                }
                if let Warm::Rules(id) = w {
                    if this.update(cx, |this, cx| this.ask_rules(repo, id, cx)).is_err() {
                        return;
                    }
                    continue;
                }
                let session = session.clone();
                let built = cx
                    .background_executor()
                    .off(move || {
                        timed(w.what(), || match w {
                            Warm::Pr(id) => session.load_pr(id).map(|page| {
                                // Its recordings are read once it is opened.
                                session.read_pictures(&crate::markdown::pictures_in(&page.comments).0, true);
                                Change::from_pr(page)
                            }),
                            Warm::Draft(b) => session.load_draft(&b, None).map(Change::from_local_pr),
                            Warm::Commit(sha) => session.load_commit(&sha).map(Change::from_commit),
                            Warm::Rules(_) => unreachable!("asked above"),
                        })
                    })
                    .await;
                match built {
                    Ok(change) => {
                        let own = key.repo();
                        if this
                            .update(cx, |this, _| {
                                if let Some(r) = this.repos.get_mut(own) {
                                    r.outside.own_read();
                                }
                                this.reading.keep(key, change)
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                    Err(e) => tracing::debug!(target: "murdock::ui", "warm: {e:#}"),
                }
            }
        }));
    }

    /// The page this tab showed before the one in front.
    fn left_here(&self) -> Option<&DetailKey> {
        self.tabs.get(self.active?)?.back.last().map(|v| &v.key)
    }

    pub(super) fn prefetch_around(&mut self, cx: &mut Context<Self>) {
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let Some(repo) = self.reading.detail_repo() else { return };
        if c.is_commit() {
            let beside = self.commits_beside();
            return self.warm(repo, beside.into_iter().map(Warm::Commit).collect(), cx);
        }
        let mut stack = self.stack_chain(c);
        let here = stack.iter().position(|i| Some(i.branch.as_str()) == c.branch()).unwrap_or(0);
        // The nearest first: one step in the stack is what comes next most often.
        let mut far: Vec<(usize, BranchInfo)> =
            stack.drain(..).enumerate().map(|(at, i)| (at.abs_diff(here), i)).collect();
        far.sort_by_key(|(far, _)| *far);
        // One step away in the stack, and as many ways as there are: what their merge takes stands on the page as it
        // comes up.
        let mut near: Vec<u64> =
            far.iter().filter(|(far, _)| *far == 1).filter_map(|(_, i)| open_pr(i)).collect();
        near.extend(
            c.branch().into_iter().flat_map(|b| self.home.ways_on(repo, b)).filter_map(|i| open_pr(&i)),
        );
        let based = |b: &str| self.links.base_of(repo, b).is_some();
        let mut want: Vec<Warm> = far
            .into_iter()
            .skip(1)
            .filter_map(|(_, i)| match DetailKey::of_info(repo, &i) {
                DetailKey::Pr { id, .. } => Some(Warm::Pr(id)),
                DetailKey::Draft { branch, .. } => (!based(&branch)).then_some(Warm::Draft(branch)),
                _ => None,
            })
            .take(KEPT)
            .collect();
        want.sort_by_key(|w| self.left_here() != Some(&w.key(repo)));
        // Together no more than are kept.
        let commits = COMMITS_WARMED.min(KEPT.saturating_sub(want.len()));
        want.extend(c.commits.iter().take(commits).map(|r| Warm::Commit(r.commit.sha.clone())));
        near.dedup();
        for id in near {
            // Behind its page, which reads the pull request it asks with.
            let at = want.iter().position(|w| matches!(w, Warm::Pr(of) if *of == id)).map_or(0, |at| at + 1);
            want.insert(at, Warm::Rules(id));
        }
        self.warm(repo, want, cx);
    }

    pub(super) fn deliver(&mut self, key: &DetailKey, read: anyhow::Result<Change>, cx: &mut Context<Self>) {
        let (mut load, failed) = match read {
            Ok(change) => (Load::Ready(change), None),
            Err(e) => (Load::Failed(format!("{e:#}")), Some(ErrorKind::of(&e))),
        };
        let silence = failed.filter(|kind| kind.is_silence());
        if let Load::Ready(change) = &load {
            self.closed_follow(key, change);
        }
        // Its pull request lands first, if the page is still wanted, and the page is drawn from what
        // is held, so all below (its rules, a merge waiting on it) sees what the page will show: of
        // it, the page it replaces and the list's row, each fact is the one asked for last.
        let wanted = self.reading.detail_key.as_ref() == Some(key) || self.tabs.iter().any(|t| &t.key == key);
        let (mut landed, mut lacks_comments) = (false, false);
        if let (true, Load::Ready(Change { pr: Some(pr), .. })) = (wanted, &mut load)
            && let Some(session) = self.repos.session(key.repo())
        {
            landed = self.land_unseen(&session, [Landing::Read(pr)]);
            if let Some(r) = self.repos.get(key.repo()) {
                self.cards.guesses.draw(r.facts.held(), key.repo(), pr);
            }
        }
        let places = match &load {
            Load::Ready(Change { source: Some(source), .. }) => source.beside.places.clone(),
            _ => Vec::new(),
        };
        self.written_moved(key, &places);
        // A push the row shows and this read does not is drawn over the page once it is worked out.
        // A read asked before the refs or the comments the page it replaces holds keeps what those say.
        if let Load::Ready(c) = &mut load {
            if let Some(was) = self.change_of(key) {
                c.keeps_refs_of(was);
                c.keeps_artifacts_of(was);
                c.keeps_tags_of(was);
                c.keeps_whole_of(was);
                c.keeps_builds_of(was);
                lacks_comments = c.keeps_comments_of(was);
            }
            // One kept from before may have what was sent since, or never was.
            let sending = |c: &murdock_core::forge::Comment| Stage::of(c.id) == Stage::Sending;
            let had = c.source.as_ref().is_some_and(|s| s.comments.iter().any(sending));
            if had || self.running.sending.values().any(|s| s.key == *key) {
                c.lay_comments(|all| super::composer::with_sending(all, key, &self.running.sending));
            }
        }
        let pushed = match &load {
            Load::Ready(c) => c.branch().map(str::to_string),
            _ => None,
        };
        let again = self.reading.rereading.take_if(|k| k == key).is_some();
        self.reading.keep_tree();
        if let Some(r) = self.repos.get_mut(key.repo()) {
            r.outside.own_read();
        }
        if matches!(load, Load::Ready(_)) {
            self.reading.moved_on.take_if(|(k, ..)| k == key);
        }
        let shown = if self.reading.detail_key.as_ref() == Some(key) {
            self.reading.detail.as_mut()
        } else {
            self.tabs.iter_mut().find(|t| &t.key == key).map(|t| &mut t.read)
        };
        if let (Load::Failed(e), Some(kind), true, Some(read)) = (&load, failed, again, shown)
            && let Load::Ready(was) = &mut read.state
        {
            // What was chosen could not be compared with: the page says so, and stands as it was.
            let compared = was.tag.as_mut().and_then(|page| page.comparing.take()).is_some();
            read.landed();
            let text = format!("reading {} again failed: {e} — the page is the last read", key.target());
            // It would land commits that nothing has told.
            let merges = |(repo, id): &mut (usize, u64)| *key == DetailKey::Pr { repo: *repo, id: *id };
            let waited = self.running.pending_merge.take_if(merges).is_some();
            self.running.pending_fold.take_if(merges);
            let pressed =
                waited || compared || self.refreshed.is_some_and(|at| at.elapsed() < super::load::PRESSED);
            if !self.job_failed(key.repo(), text.clone(), kind, false)
                && pressed
                && !self.list_tells(key.repo())
            {
                self.record(text.into(), true);
            }
            self.say_refused();
            crate::frames::notify(cx);
            return;
        }
        if let Load::Ready(c) = &load
            && let Some(pr) = c.pr.as_ref().filter(|p| p.state == PrState::Open)
        {
            // Where they could not be read they are the last ones, or none.
            if c.unbuilt.map_or(!c.builds.is_empty(), |why| why != Unbuilt::Unread) {
                self.home.builds.heard((key.repo(), pr.id), &c.builds, cx.background_executor().now());
            }
            self.ask_rules(key.repo(), pr.id, cx);
        }
        if let Load::Ready(c) = &load {
            let front = self.reading.detail_key.as_ref() == Some(key);
            if front && c.unbuilt == Some(Unbuilt::Unread) && self.reloads_page() && !self.owes_page() {
                self.warn(Unbuilt::Unread.says(), Some(super::toasts::ToastAct::Refresh));
            }
            self.charts_look(key, c, cx);
        }
        let read = matches!(load, Load::Ready(_));
        if self.reading.detail_key.as_ref() == Some(key) {
            let mut load = load;
            if again && let (Load::Ready(c), Some(Load::Ready(before))) = (&mut load, self.reading.detail()) {
                c.carry_over(before, &self.reading.detail_view.tabs_open());
            }
            let room = self.room_written();
            let mut stays = false;
            if let Load::Ready(c) = &mut load {
                match self.reading.detail.as_ref().and_then(Read::ready).filter(|_| again) {
                    Some(before) => {
                        let moved = Moved::read(before, c);
                        self.reading.detail_view.reread(&moved, room);
                        self.code.rows_moved(&moved);
                        stays = true;
                    }
                    None => self.reading.detail_view.reset(c),
                }
            }
            match stays {
                true => self.menu = Default::default(),
                false => self.drop_selection(),
            }
            let threads = self.reading.threads_stood();
            let page = self.reading.detail.get_or_insert_with(Read::new);
            page.settle(load);
            page.silence = silence;
            if stays {
                self.threads_stay(threads);
            }
            self.reading.lay_tree();
            if let DetailKey::Repo { repo, .. } = key {
                self.draw_ways();
                self.read_ways(*repo, cx);
            }
            self.aim_strikes();
            if let (Some((repo, id)), DetailKey::Pr { repo: r, id: i }) = (self.running.pending_merge, key)
                && repo == *r
                && id == *i
            {
                self.running.pending_merge = None;
                self.open_merge_preview(cx);
            }
        } else if let Some(tab) = self.tabs.iter_mut().find(|t| &t.key == key) {
            let mut load = load;
            if let Load::Ready(c) = &mut load {
                match tab.read.ready().filter(|_| again) {
                    Some(before) => {
                        c.carry_over(before, &tab.view.tabs_open());
                        let moved = Moved::read(before, c);
                        tab.view.reread(&moved, None);
                    }
                    None => tab.view.reset(c),
                }
            }
            tab.read.settle(load);
            tab.read.silence = silence;
        }
        if self.reading.refused.as_ref().is_some_and(|r| &r.key == key) {
            self.say_refused();
        }
        if read {
            self.read_tags_in(key, cx);
        }
        if read && !self.land_artifacts(key) {
            self.read_artifacts(key.clone(), cx);
        }
        if landed {
            self.rebuild_list();
        }
        if lacks_comments {
            self.reread_comments_of(key, cx);
        }
        if let Some(branch) = pushed {
            self.learn_pushed(key.repo(), &branch, cx);
            self.read_refs(key.repo(), Vec::new(), cx);
        }
        self.send_held(key, cx);
        self.highlight_change(key.clone(), cx);
        self.drafts_moved(key, places, cx);
        self.read_drafts(key, cx);
        self.read_seen(key, cx);
        self.read_comment_pictures(key, cx);
        if self.reading.detail_key.as_ref() == Some(key) {
            self.reading.lays_along();
            self.prefetch_around(cx);
        }
        self.reveal_pending(cx);
        self.link_read(key, failed, cx);
        crate::frames::notify(cx);
    }

    pub(super) fn stash_active(&mut self, cx: &mut Context<Self>) {
        self.keep_draft(cx);
        let Some(ix) = self.active else { return };
        self.reading.keep_tree();
        let Some(tab) = self.tabs.get_mut(ix) else { return };
        if let Some(read) = self.reading.detail.take() {
            tab.read = read;
        }
        tab.view = std::mem::replace(&mut self.reading.detail_view, DiffView::new());
        tab.composer = self.composer.take();
        tab.merge = self.running.merge.take();
        tab.pane = self.reading.pane;
    }

    pub(super) fn switch_tab(&mut self, to: Option<usize>, cx: &mut Context<Self>) {
        if to.is_some_and(|ix| ix >= self.tabs.len()) {
            return;
        }
        if to.is_none() {
            self.land_on_left_row();
        }
        self.drop_reach();
        self.leave_history(cx);
        self.stash_active(cx);
        self.nav.hops.clear();
        self.nav.ahead.clear();
        self.active = to;
        self.came_to(to.map(|ix| self.tabs[ix].id));
        match to {
            None => {
                self.reading.detail = None;
                self.reading.detail_key = None;
                self.composer = None;
                self.running.merge.shut();
            }
            Some(ix) => {
                let tab = &mut self.tabs[ix];
                self.reading.detail_key = Some(tab.key.clone());
                self.reading.detail = Some(std::mem::replace(&mut tab.read, Read::new()));
                self.reading.detail_view = std::mem::replace(&mut tab.view, DiffView::new());
                self.composer = tab.composer.take();
                self.running.merge = tab.merge.take().into();
                let pane = tab.pane;
                self.reading.set_pane(pane);
                self.reading.lay_tree();
                self.ways_in_front(cx);
                self.follow_merge_rules(cx);
                self.follow_rules(cx);
            }
        }
        self.aim_strikes();
        crate::frames::notify(cx);
    }

    /// Home again: the row of the page in front is marked, and the list stands where it stood. Only a page that
    /// was opened from elsewhere has its row brought into view.
    pub(super) fn land_on_left_row(&mut self) {
        let Some(tab) = self.active.and_then(|ix| self.tabs.get(ix)) else { return };
        // A page opened inside another, a commit say, has the row of the one it was opened from.
        let pages = std::iter::once(&tab.key).chain(tab.back.iter().rev().map(|v| &v.key));
        let changes: Vec<DetailKey> = pages.map(|k| k.change().into()).collect();
        self.home.over = false;
        self.regroup();
        let row = changes.into_iter().find_map(|key| {
            self.home.mark = Some(key);
            self.home.marked_row()
        });
        let was = self.home.cursor.resting();
        self.home.cursor.land(row.unwrap_or(was));
        if let Some(row) = row.filter(|r| *r != was) {
            self.home.bring(row, self.reading.window_h);
        }
    }

    pub(super) fn drop_reach(&mut self) {
        (self.code.lines, self.code.at) = (None, None);
        self.code.hovered_line = None;
        self.code.drag = None;
        self.editing.discarding = false;
        self.code.link_over = None;
        self.peeking.peek = Default::default();
        self.peeking.peek_lookup = None;
        self.peeking.peek_colouring = None;
        self.drop_selection();
    }

    pub(super) fn pick_tab(&mut self, to: Option<usize>, cx: &mut Context<Self>) {
        self.switch_tab(to, cx);
        if to.is_some_and(|ix| std::mem::take(&mut self.tabs[ix].stale)) {
            self.reload_detail(cx);
            return;
        }
        if to.is_some()
            && matches!(self.reading.detail(), Some(Load::Loading))
            && !self.reading.reading_detail()
        {
            let served = self.reading.detail_key.clone().is_some_and(|key| self.serve_kept(&key, cx));
            if !served {
                self.reload_detail(cx);
            }
        }
    }

    fn leave_front(&mut self, cx: &mut Context<Self>) -> Option<Visit> {
        self.reading.stack_help.shut(cx);
        let key = self.reading.detail_key.clone()?;
        self.reading.keep_tree();
        self.keep_draft(cx);
        self.composer = None;
        self.drop_reach();
        self.nav.visits += 1;
        Some(Visit {
            nth: self.nav.visits,
            key,
            read: self.reading.detail.take().unwrap_or_else(Read::new),
            view: std::mem::replace(&mut self.reading.detail_view, DiffView::new()),
            merge: self.running.merge.take(),
            pane: self.reading.pane,
        })
    }

    /// The pages [`Main::go_back`] goes to one after the other, the nearest first. The list is behind the last.
    pub(super) fn way(&self) -> Vec<(Behind, DetailKey)> {
        let mut way = Vec::new();
        let mut hops = self.nav.hops.iter().rev();
        let mut tab = self.active.and_then(|ix| self.tabs.get(ix));
        // The visits still behind in each tab the way came through: it can come through one again.
        let mut behind = std::collections::HashMap::new();
        loop {
            let hop = hops.next();
            let under = hop.map_or(0, |hop| hop.under);
            if let Some(t) = tab {
                let left = behind.entry(t.id).or_insert(t.back.len());
                while let Some(v) = left.checked_sub(1).map(|at| &t.back[at]).filter(|v| v.nth > under) {
                    way.push((Behind::Visit(v.key.clone()), v.key.clone()));
                    *left -= 1;
                }
            }
            let Some(id) = hop.and_then(|hop| hop.from) else { return way };
            tab = self.tabs.iter().find(|t| t.id == id);
            way.extend(tab.map(|t| {
                let visit = behind.get(&id).and_then(|left| t.back.get(*left));
                (Behind::Tab(id), visit.map_or(&t.key, |v| &v.key).clone())
            }));
        }
    }

    /// Where [`Main::go_back`] goes from the page in front.
    pub(super) fn left_for(&self) -> Behind {
        self.way().into_iter().next().map_or(Behind::List, |(is, _)| is)
    }

    /// Puts `other` in front and hands back what was, for as long as a frame takes to draw it.
    pub(super) fn stands_in(&mut self, other: Standing) -> Standing {
        let reading = &mut self.reading;
        Standing {
            active: std::mem::replace(&mut self.active, other.active),
            key: std::mem::replace(&mut reading.detail_key, other.key),
            read: std::mem::replace(&mut reading.detail, other.read),
            view: other.view.map(|view| std::mem::replace(&mut reading.detail_view, view)),
            pane: std::mem::replace(&mut reading.pane, other.pane),
            composer: std::mem::replace(&mut self.composer, other.composer),
        }
    }

    /// Does `f` with the last page left in this tab in front.
    pub(super) fn in_visit_behind<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let ix = self.active?;
        let Visit { nth, key, read, view, merge, pane } = self.tabs.get_mut(ix)?.back.pop()?;
        let there = Standing {
            active: Some(ix),
            key: Some(key),
            read: Some(read),
            view: Some(view),
            pane,
            composer: None,
        };
        let front = self.stands_in(there);
        self.collapse_code();
        let done = f(self);
        let there = self.stands_in(front);
        if let (Some(key), Some(read), Some(view)) = (there.key, there.read, there.view) {
            self.tabs[ix].back.push(Visit { nth, key, read, view, merge, pane });
        }
        Some(done)
    }

    /// Does `f` with the page of the tab `id` in front.
    pub(super) fn in_tab_behind<R>(&mut self, id: u64, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let ix = self.tabs.iter().position(|t| t.id == id)?;
        let tab = &mut self.tabs[ix];
        let there = Standing {
            active: Some(ix),
            key: Some(tab.key.clone()),
            read: Some(std::mem::replace(&mut tab.read, Read::new())),
            view: Some(std::mem::replace(&mut tab.view, DiffView::new())),
            pane: tab.pane,
            composer: tab.composer.take(),
        };
        let front = self.stands_in(there);
        self.collapse_code();
        let done = f(self);
        let there = self.stands_in(front);
        let tab = &mut self.tabs[ix];
        if let (Some(read), Some(view)) = (there.read, there.view) {
            (tab.read, tab.view, tab.composer) = (read, view, there.composer);
        }
        Some(done)
    }

    /// The way here, with the step to another tab that is about to be made.
    fn hopped(&mut self) -> Vec<Hop> {
        let from = self.active.and_then(|ix| self.tabs.get(ix)).map(|t| t.id);
        let mut hops = std::mem::take(&mut self.nav.hops);
        if from.is_none() {
            hops.clear();
        }
        hops.push(Hop { from, under: self.nav.visits });
        hops
    }

    fn hop_floor(&self) -> u64 {
        self.nav.hops.last().map_or(0, |hop| hop.under)
    }

    /// Back to the tab the press that brought this page up was in.
    pub(super) fn hop_back(&mut self, cx: &mut Context<Self>) -> bool {
        let mut hops = self.nav.hops.clone();
        while let Some(id) = hops.pop().and_then(|hop| hop.from) {
            if let Some(ix) = self.tabs.iter().position(|t| t.id == id) {
                let ahead = self.leaves_ahead();
                self.pick_tab(Some(ix), cx);
                self.collapse_code();
                (self.nav.hops, self.nav.ahead) = (hops, ahead);
                return true;
            }
        }
        false
    }

    /// What Forward goes to once Back has left this tab. A page that was not read is not come back to.
    pub(super) fn leaves_ahead(&mut self) -> Vec<Ahead> {
        let mut ahead = std::mem::take(&mut self.nav.ahead);
        let failed = matches!(self.reading.detail(), Some(Load::Failed(_)));
        if let Some(tab) = self.active.and_then(|ix| self.tabs.get_mut(ix)).filter(|_| !failed) {
            let (hops, forward) = (std::mem::take(&mut self.nav.hops), std::mem::take(&mut tab.forward));
            ahead.push(Ahead { tab: tab.id, hops, forward });
        }
        ahead
    }

    /// Forward to the tab Back left.
    pub(super) fn hop_forward(&mut self, cx: &mut Context<Self>) -> bool {
        while let Some(Ahead { tab, mut hops, forward }) = self.nav.ahead.pop() {
            if let Some(ix) = self.tabs.iter().position(|t| t.id == tab) {
                let ahead = std::mem::take(&mut self.nav.ahead);
                self.pick_tab(Some(ix), cx);
                self.collapse_code();
                if let Some(hop) = hops.last_mut() {
                    hop.under = self.nav.visits;
                }
                self.tabs[ix].forward = forward;
                (self.nav.hops, self.nav.ahead) = (hops, ahead);
                return true;
            }
        }
        false
    }

    /// A page was gone to that Back did not leave: there is nothing ahead of it.
    fn ends_ahead(&mut self) {
        self.nav.ahead.clear();
        self.tabs.iter_mut().for_each(|tab| tab.forward.clear());
    }

    pub(super) fn go_in_place(&mut self, key: DetailKey, cx: &mut Context<Self>) {
        let elsewhere = self.tabs.iter().enumerate().any(|(ix, t)| Some(ix) != self.active && t.key == key);
        if !elsewhere
            && let Some(ix) = self.active
            && self.reading.detail_key.as_ref() != Some(&key)
            && !self.history.history_view
            && let Some(visit) = self.leave_front(cx)
        {
            tracing::info!(target: "murdock::ui", "go {} → {}", visit.key.target(), key.target());
            let tab = &mut self.tabs[ix];
            if !matches!(visit.read.state, Load::Failed(_)) {
                tab.back.push(visit);
                let over = tab.back.len().saturating_sub(VISITS_KEPT);
                tab.back.drain(..over);
            }
            tab.key = key.clone();
            self.ends_ahead();
            self.reading.detail = Some(Read::new());
            self.reading.detail_key = Some(key.clone());
            self.reading.set_pane(Pane::Overview);
        }
        self.open_key(key, cx);
    }

    /// To `key` in the place of the page in front: what was behind that one is behind it. The one left stays open in
    /// a tab, as it stood.
    pub(super) fn swap_to(&mut self, key: DetailKey, cx: &mut Context<Self>) {
        let Some(left) = self.active.and_then(|ix| self.tabs.get(ix)).map(|t| t.id) else { return };
        let front = self.reading.detail_key.clone();
        let behind = self.way().into_iter().next();
        let again = behind.as_ref().is_some_and(|(_, behind)| *behind == key);
        if again || matches!(behind, Some((Behind::Visit(_), _))) {
            self.go_back(false, cx);
            if let Some(ix) = self.active.filter(|ix| self.tabs[*ix].id == left)
                && let Some(Visit { key, read, view, merge, pane, .. }) =
                    self.tabs[ix].forward.pop_if(|visit| Some(&visit.key) == front.as_ref())
            {
                self.tabs.push(Tab { read, view, merge, ..Tab::new(key, pane) });
            }
            self.ends_ahead();
            if !again {
                self.go_in_place(key, cx);
            }
        } else {
            let mut hops = self.nav.hops.clone();
            let from = hops.pop().and_then(|hop| hop.from);
            self.open_key(key, cx);
            hops.push(Hop { from, under: self.nav.visits });
            self.nav.hops = hops;
        }
        // Closing the new one does not bring up the one it took the place of.
        if self.active.is_none_or(|ix| self.tabs[ix].id != left) {
            self.running.fronts.retain(|front| *front != Some(left));
        }
    }

    /// Of the commits that were stepped through, the ones left longest ago go. Not one that something leads back to.
    pub(super) fn sheds_commits(&mut self) {
        let front = self.active.and_then(|ix| self.tabs.get(ix)).map(|t| t.id);
        let hops = self.nav.hops.iter().chain(self.nav.ahead.iter().flat_map(|a| &a.hops));
        let mut leads: Vec<u64> = hops.filter_map(|hop| hop.from).chain(front).collect();
        leads.extend(self.nav.ahead.iter().map(|a| a.tab));
        let idle = |t: &Tab| {
            matches!(t.key, DetailKey::Commit { .. })
                && t.back.is_empty()
                && t.forward.is_empty()
                && t.composer.is_none()
                && t.view.struck.is_empty()
                && !leads.contains(&t.id)
        };
        let mut over = self.tabs.iter().filter(|t| idle(t)).count().saturating_sub(KEPT);
        self.tabs.retain(|t| {
            let goes = over > 0 && idle(t);
            over -= usize::from(goes);
            !goes
        });
        self.active = front.and_then(|id| self.tabs.iter().position(|t| t.id == id));
    }

    pub(super) fn go_back(&mut self, forward: bool, cx: &mut Context<Self>) -> bool {
        let Some(ix) = self.active else { return false };
        if self.history.history_view {
            return false;
        }
        let floor = self.hop_floor();
        let Some(tab) = self.tabs.get_mut(ix) else { return false };
        if !forward && tab.back.last().is_none_or(|v| v.nth <= floor) {
            return self.hop_back(cx);
        }
        if forward && tab.forward.is_empty() {
            return self.hop_forward(cx);
        }
        let Some(to) = (if forward { tab.forward.pop() } else { tab.back.pop() }) else { return false };
        tracing::info!(target: "murdock::ui", "{} to {}", if forward { "forward" } else { "back" }, to.key.target());
        if let Some(here) = self.leave_front(cx)
            && !matches!(here.read.state, Load::Failed(_))
        {
            let tab = &mut self.tabs[ix];
            match forward {
                true => tab.back.push(here),
                false => tab.forward.push(here),
            }
        }
        let Visit { mut key, mut read, view, merge, pane, .. } = to;
        // The rows heard of a push or a commit made while it was away.
        let outrun = read.ready().is_some_and(|c| self.outrun(&key, c));
        if let (true, DetailKey::Draft { repo, branch }) = (outrun, &key)
            && let Some(info) = self.info_of(*repo, branch)
        {
            (key, read) = (DetailKey::of_info(*repo, info), Read::new());
        }
        self.tabs[ix].key = key.clone();
        self.reading.detail_key = Some(key.clone());
        let ready = matches!(read.state, Load::Ready(_));
        self.reading.detail = Some(read);
        self.reading.detail_view = view;
        self.running.merge = merge.into();
        self.reading.set_pane(pane);
        self.collapse_code();
        self.reading.lay_tree();
        self.ways_in_front(cx);
        self.aim_strikes();
        self.read_drafts(&key, cx);
        if !ready {
            self.reading.detail = Some(Read::new());
            self.open_key(key, cx);
        } else if outrun {
            self.reload_detail(cx);
        }
        crate::frames::notify(cx);
        true
    }

    pub(super) fn close_active_tab(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.active else { return };
        let Some(tab) = self.tabs.get(ix) else { return };
        let struck = self.reading.detail_view.struck.len();
        if struck > 0 && !self.editing.discarding {
            self.editing.discarding = true;
            let says = format!(
                "{struck} line{} struck out and not written\nAmend {it}, or press {} again to let {it} go",
                plural(struck),
                super::pressing("close-tab"),
                it = if struck == 1 { "it" } else { "them" },
            );
            self.note(says.clone());
            self.notices.stand(&says);
            crate::frames::notify(cx);
            return;
        }
        self.editing.discarding = false;
        tracing::info!(target: "murdock::ui", "close tab {}", tab.label());
        let (pane, closing) = (self.reading.pane, tab.id);
        self.remember_closed(Closed::Change { key: tab.key.clone(), at: ix, pane });
        let back_to = self.running.fronts.iter().rev().copied().find(|f| *f != Some(closing));
        self.reading.keep_front();
        self.switch_tab(None, cx);
        self.tabs.remove(ix);
        self.running.fronts.retain(|f| *f != Some(closing));
        let next = back_to.flatten().and_then(|id| self.tabs.iter().position(|t| t.id == id));
        self.switch_tab(next, cx);
        self.drop_runs();
    }

    fn came_to(&mut self, front: Option<u64>) {
        self.running.fronts.retain(|f| *f != front);
        self.running.fronts.push(front);
        let live: Vec<u64> = self.tabs.iter().map(|t| t.id).collect();
        self.running.fronts.retain(|f| f.is_none_or(|id| live.contains(&id)));
    }

    pub(super) fn remember_closed(&mut self, closed: Closed) {
        self.history.closed.push(closed);
    }

    pub(super) fn remember_file(&mut self, tab: ClosedFile) {
        let (Some(key), Some((c, view))) = (self.reading.detail_key.clone(), self.reading.front()) else {
            return;
        };
        let of = match c.read_at() {
            Some(rev) => Text::Page(Some(rev.to_string())),
            None => Text::Shown(c.shown_of(tab.file)),
        };
        let file = Shut {
            path: c.file_list[tab.file].path.clone(),
            counted_in: c.file_list[tab.file].path.clone(),
            base: c.base_of(tab.file),
            line: view.closed_at(&tab, c).map(|no| Counted { no, of }),
            tab,
        };
        self.remember_closed(Closed::File { key, file });
    }

    /// The closed tabs of files that were renamed since are brought back under their new names.
    fn closed_follow(&mut self, key: &DetailKey, now: &Change) {
        let Some(renamed) = self.change_of(key).and_then(|was| now.renamed_since(was)) else { return };
        for closed in self.history.closed.iter_mut() {
            if let Closed::File { key: of, file } = closed
                && *of == *key
                && now.file_called(&file.path, file.base.as_ref()).is_none()
                && let Some(to) = renamed.get(file.path.as_ref())
            {
                file.path = to.clone().into();
            }
        }
    }

    pub(super) fn reopen_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(closed) = self.history.closed.pop() {
            match closed {
                Closed::Change { key, at, pane } => {
                    if self.tabs.iter().any(|t| t.key == key) || self.repos.session(key.repo()).is_none() {
                        continue;
                    }
                    tracing::info!(target: "murdock::ui", "reopen tab {}", key.target());
                    self.open_key(key.clone(), cx);
                    if let Some(from) = self.tabs.iter().position(|t| t.key == key) {
                        let to = at.min(self.tabs.len() - 1);
                        let tab = self.tabs.remove(from);
                        self.tabs.insert(to, tab);
                        self.active = self.active.map(|a| shifted(a, from, to));
                    }
                    self.reading.show_pane(pane, cx);
                }
                Closed::File { key, file } => {
                    let Some(ix) = self.tabs.iter().position(|t| t.key == key) else { continue };
                    if self.active != Some(ix) || self.history.history_view {
                        self.pick_tab(Some(ix), cx);
                    }
                    let Some((c, view)) = self.reading.front() else { continue };
                    let there = c.file_called(&file.path, file.base.as_ref());
                    // Its page keeps the place of one it still has.
                    let place = |now: &usize| file.tab.on_page || file.line.is_none() || view.has_place(*now);
                    let opens = match there.filter(place) {
                        Some(now) => view.reopen_file(&ClosedFile { file: now, ..file.tab }, c),
                        None => self.read_closed(file, cx),
                    };
                    if !opens {
                        continue;
                    }
                    tracing::info!(target: "murdock::ui", "reopen file tab in {}", key.target());
                    self.reading.show_code();
                    crate::frames::notify(cx);
                }
                Closed::History => {
                    if self.history.history_tab {
                        continue;
                    }
                    self.open_history(window, cx);
                }
            }
            return;
        }
        self.answer("no closed tab to reopen");
        crate::frames::notify(cx);
    }

    pub(super) fn close_tabs_where(&mut self, gone: impl Fn(&DetailKey) -> bool, cx: &mut Context<Self>) {
        self.reading.drop_kept(&gone);
        self.reading.trunks.retain(|repo, _| !gone(&DetailKey::Repo { repo: *repo, file: None }));
        self.history.closed.retain(|c| match c {
            Closed::Change { key, .. } | Closed::File { key, .. } => !gone(key),
            Closed::History => true,
        });
        for tab in &mut self.tabs {
            tab.back.retain(|v| !gone(&v.key));
            tab.forward.retain(|v| !gone(&v.key));
        }
        let aside = self.nav.before_settings.iter_mut().flat_map(|before| &mut before.ahead);
        for ahead in self.nav.ahead.iter_mut().chain(aside) {
            ahead.forward.retain(|v| !gone(&v.key));
        }
        let active_key = self.reading.detail_key.clone();
        if active_key.as_ref().is_some_and(&gone) {
            self.switch_tab(None, cx);
        }
        let front = self.active.and_then(|ix| self.tabs.get(ix)).map(|t| t.id);
        self.tabs.retain(|t| !gone(&t.key));
        self.active = front.and_then(|id| self.tabs.iter().position(|t| t.id == id));
        crate::frames::notify(cx);
    }
}

fn shifted(at: usize, from: usize, to: usize) -> usize {
    if at == from {
        to
    } else if from < at && at <= to {
        at - 1
    } else if to <= at && at < from {
        at + 1
    } else {
        at
    }
}

impl super::state::OnScreen {
    pub(super) fn keep(&mut self, key: DetailKey, change: Change) {
        self.kept.retain(|(k, ..)| *k != key);
        self.kept.push((key, change, std::time::Instant::now()));
        while self.kept.len() > KEPT {
            // A commit first: the pull requests are the stack's, one press away.
            let commit = |(k, ..): &(DetailKey, _, _)| matches!(k.change(), ChangeKey::Commit { .. });
            self.kept.remove(self.kept.iter().position(commit).unwrap_or(0));
        }
    }

    pub(super) fn drop_kept(&mut self, gone: impl Fn(&DetailKey) -> bool) {
        self.kept.retain(|(k, ..)| !gone(k));
    }

    pub(super) fn drop_all_kept(&mut self) {
        self.kept.clear();
    }

    pub(super) fn keep_front(&mut self) {
        let Some(key) = self.detail_key.clone() else { return };
        if let Some(Load::Ready(c)) = self.detail.take().map(|r| r.state) {
            self.keep(key, c);
        }
    }

    pub(super) fn detail_is(&self, repo: usize, branch: &str) -> bool {
        match &self.detail_key {
            Some(DetailKey::Draft { repo: r, branch: b })
            | Some(DetailKey::Uncommitted { repo: r, branch: b }) => *r == repo && b == branch,
            Some(DetailKey::Pr { repo: r, .. }) => {
                *r == repo
                    && matches!(self.detail(), Some(Load::Ready(c))
                        if c.pr.as_ref().is_some_and(|p| p.source_branch == branch))
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::shifted;

    /// The colours of a read that was replaced meanwhile are of its files, and another may stand in their place.
    #[gpui::test]
    fn late_colours_do_not_land_on_another_read(cx: &mut gpui::TestAppContext) {
        use super::{DetailKey, Load, Pane, Tab};
        let (main, cx, _fake, id, dir) = crate::app::detail::read::follows_writes::page_up(cx);
        let (old, new) = ("fn foo() {}", "hello world");
        std::fs::write(dir.path().join("a.rs"), old).unwrap();
        std::fs::write(dir.path().join("a.records"), new).unwrap();
        let page = |path: &str, text: &str| {
            let diff = format!(
                "diff --git a/{path} b/{path}\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1 @@\n+{text}\n"
            );
            let mut page = crate::change::tests::pr_change_of(&diff, Vec::new());
            page.source.as_mut().unwrap().rev = None;
            page
        };
        let key = DetailKey::Pr { repo: 0, id };
        let coloured = |m: &super::Main| {
            let Some(Load::Ready(c)) = m.reading.detail() else { panic!("a page is up") };
            c.highlights.len()
        };
        main.update(cx, |m, cx| {
            m.tabs = vec![Tab::new(key.clone(), Pane::Files)];
            m.active = Some(0);
            m.deliver(&key, Ok(page("a.rs", old)), cx);
        });
        cx.run_until_parked();
        assert_eq!(main.update(cx, |m, _| coloured(m)), 1);
        main.update(cx, |m, cx| {
            m.deliver(&key, Ok(page("a.rs", old)), cx);
            m.deliver(&key, Ok(page("a.records", new)), cx);
        });
        cx.run_until_parked();
        assert_eq!(main.update(cx, |m, _| coloured(m)), 0);
    }

    #[test]
    fn a_kind_of_a_kinds_page_is_of_the_change() {
        use super::{ChangeKey, DetailKey};
        use murdock_core::review::kinds::Kind;
        let tests = DetailKey::kind_of(&DetailKey::Pr { repo: 0, id: 12 }, Kind::Tests);
        let docs = DetailKey::kind_of(&tests, Kind::Docs);
        assert_eq!(docs, DetailKey::Kind { of: ChangeKey::Pr { repo: 0, id: 12 }, kind: Kind::Docs });
        assert_eq!(super::label_of(&super::Load::Loading, &docs), "Docs of #12");
    }

    #[test]
    fn an_index_follows_the_change_that_moved() {
        assert_eq!(shifted(2, 2, 0), 0);
        assert_eq!(shifted(0, 2, 0), 1);
        assert_eq!(shifted(1, 2, 0), 2);
        assert_eq!(shifted(3, 2, 0), 3);
        assert_eq!(shifted(0, 0, 3), 3);
        assert_eq!(shifted(1, 0, 3), 0);
        assert_eq!(shifted(3, 0, 3), 2);
    }
}
