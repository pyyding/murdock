use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::Context;
use murdock_core::forge::{Person, PrState, PrStore, PullRequest, Reviewer};
use murdock_core::session::Session;
use murdock_core::stack::{BranchInfo, BranchState, pushed, restate};
use std::sync::Arc;

use super::ops::Review;
use super::{DetailKey, Load, OrGone};
use crate::change::{Change, PushView};
use crate::off::Off;
use murdock_core::session::PushShown;

/// A repository's one copy of its pull requests' shared facts. Only `Main::land` changes it.
#[derive(Default)]
pub(super) struct Facts(PrStore);

impl Facts {
    pub(super) fn held(&self) -> &PrStore {
        &self.0
    }
}

/// What lands in a repository's one copy of its pull requests (`Main::land`).
pub(super) enum Landing<'a> {
    Read(&'a PullRequest),
    Merged(u64),
}

pub(super) struct PrTicket {
    id: u64,
    guess: u64,
}

impl PrTicket {
    pub(super) fn guess(&self) -> u64 {
        self.guess
    }
}

const CONFIRMED_DEADLINE: Duration = Duration::from_secs(60);
/// How long a guess no write carries may wait for the answer it was made for (`Guesses::expire`).
const UNHELD: Duration = Duration::from_secs(15);

/// `Pushed` is new commits up to `tip` pushed to the pull request the branch has: laid on its row
/// while the branch is at `tip`, and drawn over its pages as `shown`, the commits of theirs it sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Guess {
    Gone { prs: Vec<u64>, branches: Vec<String> },
    Pushed { branch: String, tip: Option<String>, shown: PushShown },
    Tracked { branch: String, parent: String },
    Declined { pr: u64 },
    Goes { pr: u64, onto: String, was: String },
    Dismissed { branch: String },
    Pr { pr: u64, edit: PrEdit },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PrEdit {
    Verdict { action: Review, me: Person },
    Draft(bool),
    Title(String),
    Reviewer { add: bool, id: String, name: String, avatar: Option<String> },
}

impl PrEdit {
    pub(super) fn apply(&self, pr: &mut PullRequest) {
        match self {
            PrEdit::Verdict { action, me } => verdict(pr, *action, me),
            PrEdit::Draft(draft) => pr.draft = *draft,
            PrEdit::Title(title) => pr.title = title.clone(),
            PrEdit::Reviewer { add: true, id, name, avatar } => {
                if !pr.reviewers.iter().any(|r| r.id.as_deref() == Some(id)) {
                    pr.reviewers.push(Reviewer {
                        id: Some(id.clone()),
                        name: name.clone(),
                        approved: false,
                        changes_requested: false,
                        asked_again: false,
                        is_me: false,
                        avatar: avatar.clone(),
                    });
                }
            }
            PrEdit::Reviewer { add: false, id, .. } => pr.reviewers.retain(|r| r.id.as_deref() != Some(id)),
        }
        pr.approvals = pr.reviewers.iter().filter(|r| r.approved).count() as u64;
    }
}

#[derive(Debug)]
struct Entry {
    id: u64,
    repo: usize,
    guess: Guess,
    confirmed: Option<Instant>,
    made: Instant,
}

#[derive(Debug, Default)]
pub(super) struct Guesses {
    list: Vec<Entry>,
    next: u64,
    reads: HashMap<usize, Instant>,
    /// Those of `Guess::Goes` that did not come true: what is held of a pull request does not say where an open
    /// one goes, so its page is put back by hand.
    back: Vec<(usize, Guess)>,
}

impl Guesses {
    fn press(&mut self, repo: usize, id: u64, edit: PrEdit) -> PrTicket {
        let guess = self.add(repo, Guess::Pr { pr: id, edit });
        PrTicket { id, guess }
    }

    /// `pr` of `repo` as drawn: the facts held of it (`PrStore::show`), and the presses still out on
    /// it in press order, a decline among them.
    pub(super) fn draw(&self, held: &PrStore, repo: usize, pr: &mut PullRequest) {
        held.show(pr);
        for e in self.list.iter().filter(|e| e.repo == repo) {
            match &e.guess {
                Guess::Pr { pr: id, edit } if *id == pr.id => edit.apply(pr),
                Guess::Declined { pr: id } if *id == pr.id => pr.state = PrState::Declined,
                Guess::Goes { pr: id, onto, .. } if *id == pr.id => pr.destination_branch = onto.clone(),
                _ => {}
            }
        }
    }

    /// A row of `repo` drawn: its pull request as `draw` draws it, and its title and state said by it
    /// (`stack::restate`), so a row never says other than its page.
    pub(super) fn draw_row(&self, held: &PrStore, repo: usize, info: &mut BranchInfo) {
        if let Some(pr) = info.pr.as_mut() {
            self.draw(held, repo, pr);
            restate(info);
        }
    }

    /// A whole list read of `repo`, started at `started`, landed (rule 6).
    pub(super) fn read_from(&mut self, repo: usize, started: Instant) {
        self.reads.insert(repo, started);
    }

    pub(super) fn overdue(&self, now: Instant) -> bool {
        self.list
            .iter()
            .any(|e| e.confirmed.is_some_and(|at| now.saturating_duration_since(at) >= CONFIRMED_DEADLINE))
    }

    fn answered_draft(&mut self, ticket: &PrTicket, draft: bool) {
        if let Some(entry) = self.list.iter_mut().find(|e| e.id == ticket.guess) {
            entry.guess = Guess::Pr { pr: ticket.id, edit: PrEdit::Draft(draft) };
        }
    }

    pub(super) fn add(&mut self, repo: usize, guess: Guess) -> u64 {
        let id = self.carried();
        self.list.push(Entry { id, repo, guess, confirmed: None, made: Instant::now() });
        id
    }

    /// A number for something else that ends with a write (`app::unsaved`).
    pub(super) fn carried(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    pub(super) fn confirm(&mut self, id: u64, now: Instant) {
        if let Some(e) = self.list.iter_mut().find(|e| e.id == id) {
            e.confirmed = Some(now);
        }
    }

    /// The write that carried `ids` (`OpSpec::guesses`) ended with no answer, or never began: the
    /// ones it did not confirm come off. One it confirmed stays, as rule 6 keeps it. True when any
    /// came off.
    pub(super) fn unanswered(&mut self, ids: &[u64]) -> bool {
        self.let_go(|e| e.confirmed.is_none() && ids.contains(&e.id))
    }

    /// The safety net under `unanswered`: a guess nothing confirmed and no write running or waiting
    /// carries (`held`) comes off a little after it was made. True when any did.
    pub(super) fn expire(&mut self, now: Instant, held: impl Fn(u64) -> bool) -> bool {
        self.let_go(|e| {
            e.confirmed.is_none() && !held(e.id) && now.saturating_duration_since(e.made) >= UNHELD
        })
    }

    #[cfg(test)]
    pub(super) fn standing(&self) -> Vec<u64> {
        self.list.iter().map(|e| e.id).collect()
    }

    pub(super) fn take_back(&mut self, id: u64) -> bool {
        self.let_go(|e| e.id == id)
    }

    fn let_go(&mut self, wrong: impl Fn(&Entry) -> bool) -> bool {
        let gone: Vec<Entry> = self.list.extract_if(.., |e| wrong(e)).collect();
        let any = !gone.is_empty();
        let goes = gone.into_iter().filter(|e| matches!(e.guess, Guess::Goes { .. }));
        self.back.extend(goes.map(|e| (e.repo, e.guess)));
        any
    }

    pub(super) fn caught_up(
        &mut self,
        repo: usize,
        writing: bool,
        reading: bool,
        read_from: Option<Instant>,
        now: Instant,
    ) -> bool {
        let before = self.list.len();
        self.list.retain(|e| {
            let Some(at) = e.confirmed.filter(|_| e.repo == repo) else { return true };
            if now.saturating_duration_since(at) >= CONFIRMED_DEADLINE {
                return false;
            }
            writing || reading || read_from.is_none_or(|from| from <= at)
        });
        self.list.len() != before
    }

    /// The pushes standing for `branch` of `repo` whose commit is known: each guess and its tip.
    fn pushes(&self, repo: usize, branch: &str) -> Vec<(u64, String)> {
        self.list
            .iter()
            .filter(|e| e.repo == repo)
            .filter_map(|e| match &e.guess {
                Guess::Pushed { branch: b, tip: Some(tip), .. } if b == branch => Some((e.id, tip.clone())),
                _ => None,
            })
            .collect()
    }

    /// The pushes standing for `branch` of `repo`, each with what it sends of its pages.
    pub(super) fn push_view(&self, repo: usize, branch: &str) -> PushView<'_> {
        PushView(
            self.list
                .iter()
                .filter(|e| e.repo == repo)
                .filter_map(|e| match &e.guess {
                    Guess::Pushed { branch: b, shown, .. } if b == branch => Some(shown),
                    _ => None,
                })
                .collect(),
        )
    }

    /// Whether a push of `branch` of `repo` is on its way: pressed, its answer not in.
    pub(super) fn pushing(&self, repo: usize, branch: &str) -> bool {
        self.list.iter().any(|e| {
            e.repo == repo
                && e.confirmed.is_none()
                && matches!(&e.guess, Guess::Pushed { branch: b, .. } if b == branch)
        })
    }

    /// What push `id` was worked out to send, if it still stands.
    fn learned(&mut self, id: u64, learnt: PushShown) {
        if let Some(Entry { guess: Guess::Pushed { shown, .. }, .. }) =
            self.list.iter_mut().find(|e| e.id == id)
        {
            shown.on_host.extend(learnt.on_host);
        }
    }

    /// Push `id` sent `sent`: its tip from now on. The branch it pushed, when the tip moved.
    fn repoint(&mut self, id: u64, sent: &str) -> Option<String> {
        let Some(Entry { guess: Guess::Pushed { branch, tip, .. }, .. }) =
            self.list.iter_mut().find(|e| e.id == id)
        else {
            return None;
        };
        if tip.as_deref().is_some_and(|t| murdock_core::git::same_commit(t, sent)) {
            return None;
        }
        *tip = Some(sent.to_string());
        Some(branch.clone())
    }

    pub(super) fn any_in(&self, repo: usize) -> bool {
        self.list.iter().any(|e| e.repo == repo)
    }

    /// `infos`, the rows `repo` read, drawn (`draw_row`), and the guesses about its branches laid on.
    pub(super) fn apply(&self, held: &PrStore, repo: usize, infos: &mut Vec<BranchInfo>) {
        for info in infos.iter_mut() {
            self.draw_row(held, repo, info);
        }
        for e in self.list.iter().filter(|e| e.repo == repo) {
            match &e.guess {
                Guess::Gone { prs, branches } => infos.retain(|i| {
                    !branches.contains(&i.branch) && !i.pr.as_ref().is_some_and(|p| prs.contains(&p.id))
                }),
                Guess::Pushed { branch, tip, .. } => {
                    // Only while the branch is where it was pushed from: a commit since is not pushed.
                    let at = |i: &BranchInfo| match (tip, &i.facts.head) {
                        (Some(tip), Some(head)) => murdock_core::git::same_commit(tip, head),
                        _ => true,
                    };
                    for info in infos.iter_mut().filter(|i| i.branch == *branch && at(i)) {
                        if let (Some(_), Some(pr)) = (info.state.unsent(), info.pr.clone()) {
                            pushed(info, &pr);
                        }
                    }
                }
                Guess::Tracked { branch, parent } => {
                    for info in infos.iter_mut().filter(|i| i.branch == *branch) {
                        info.parent = Some(parent.clone());
                        info.offer = false;
                        if let BranchState::Branch { commits } = info.state {
                            info.state = BranchState::Local { commits };
                        }
                    }
                }
                Guess::Goes { pr, onto, .. } => {
                    let stacked = infos.iter().any(|i| i.branch == *onto && !i.base);
                    let goes = |i: &&mut BranchInfo| i.pr.as_ref().is_some_and(|p| p.id == *pr);
                    for info in infos.iter_mut().filter(goes) {
                        (info.parent, info.stacked) = (Some(onto.clone()), stacked);
                    }
                }
                Guess::Dismissed { branch } => {
                    for info in infos.iter_mut().filter(|i| i.branch == *branch) {
                        info.offer = false;
                    }
                }
                Guess::Pr { .. } | Guess::Declined { .. } => {}
            }
        }
    }
}

/// My verdict on `pr` as the host will record it: approving withdraws a request for changes
/// and asking for changes withdraws an approval, the way Bitbucket keeps one per reviewer.
pub(super) fn verdict(pr: &mut PullRequest, action: Review, my: &Person) {
    if !pr.reviewers.iter().any(|r| r.is_me) {
        pr.reviewers.push(Reviewer {
            id: None,
            name: my.name.clone(),
            approved: false,
            changes_requested: false,
            asked_again: false,
            is_me: true,
            avatar: pr.me(&[], Some(my)).1,
        });
    }
    let me = pr.reviewers.iter_mut().find(|r| r.is_me).expect("added above");
    match action {
        Review::Approve => (me.approved, me.changes_requested) = (true, false),
        Review::Unapprove => me.approved = false,
        Review::UnrequestChanges => me.changes_requested = false,
        Review::RequestChanges => (me.approved, me.changes_requested) = (false, true),
    }
    me.asked_again = false;
}

impl super::Main {
    pub(super) fn edit_pr(&mut self, repo: usize, id: u64, edit: PrEdit) -> PrTicket {
        let ticket = self.cards.guesses.press(repo, id, edit);
        self.rebuild_list();
        ticket
    }

    pub(super) fn settle_pr(&mut self, ticket: PrTicket, landed: bool) {
        if landed {
            self.cards.guesses.confirm(ticket.guess, Instant::now());
        } else {
            self.cards.guesses.take_back(ticket.guess);
            self.rebuild_list();
        }
    }

    pub(super) fn settle_draft(&mut self, ticket: PrTicket, draft: bool) {
        self.cards.guesses.answered_draft(&ticket, draft);
        self.settle_pr(ticket, true);
        self.rebuild_list();
    }

    /// Copies of pull requests read by `session`, or merges it was told of, land in its repository's
    /// one copy (`Facts`), and the rows and pages are drawn again where that changed anything. The
    /// only way in: a read that comes back after its repository was opened again lands nowhere.
    pub(super) fn land<'a>(&mut self, session: &Arc<Session>, copies: impl IntoIterator<Item = Landing<'a>>) {
        match self.land_unseen(session, copies) {
            true => self.rebuild_list(),
            false => self.draw_prs(),
        }
    }

    /// `land`, drawing nothing, for a caller that draws once after a batch. True when what is drawn
    /// changed.
    #[must_use]
    pub(super) fn land_unseen<'a>(
        &mut self,
        session: &Arc<Session>,
        copies: impl IntoIterator<Item = Landing<'a>>,
    ) -> bool {
        let Some(repo) = self.repos.iter_mut().find(|r| Arc::ptr_eq(&r.session, session)) else {
            return false;
        };
        let mut changed = false;
        for copy in copies {
            changed |= match copy {
                Landing::Read(pr) => repo.facts.0.land(pr),
                Landing::Merged(id) => repo.facts.0.merged(id),
            };
        }
        changed
    }

    /// Every page of a pull request held, in front or in a tab, a page of one kind of its files
    /// included, drawn again (`Guesses::draw`), as `rebuild_list` draws the rows.
    pub(super) fn draw_prs(&mut self) {
        let back = std::mem::take(&mut self.cards.guesses.back);
        let (guesses, repos) = (&self.cards.guesses, &self.repos);
        let front = self
            .reading
            .detail_key
            .as_ref()
            .zip(self.reading.detail.as_mut())
            .map(|(k, d)| (k, &mut d.state));
        let tabs = self.tabs.iter_mut().map(|t| (&t.key, &mut t.read.state));
        for (key, load) in front.into_iter().chain(tabs) {
            if let (Some(r), Load::Ready(Change { pr: Some(pr), .. })) = (repos.get(key.repo()), load) {
                for (repo, guess) in &back {
                    if let Guess::Goes { pr: id, onto, was } = guess
                        && (*repo, *id) == (key.repo(), pr.id)
                        && pr.destination_branch == *onto
                    {
                        pr.destination_branch.clone_from(was);
                    }
                }
                guesses.draw(r.facts.held(), key.repo(), pr);
            }
        }
    }

    pub(super) fn catch_up_guesses(&mut self, repo: usize, now: Instant) {
        let writing = self.ops.any_of(|op| op.repo == repo);
        let reading = self.repos[repo].read.reading();
        let guesses = &mut self.cards.guesses;
        let from = guesses.reads.get(&repo).copied();
        guesses.caught_up(repo, writing, reading, from, now);
    }

    pub(super) fn guess(&mut self, repo: usize, guess: Guess) -> u64 {
        tracing::info!(target: "murdock::ui", "guess: {guess:?}");
        let id = self.cards.guesses.add(repo, guess);
        self.rebuild_list();
        id
    }

    /// The pushes on their way for `c`'s branch in `repo`, laid over its page when it is drawn and
    /// never written into it (`PushShown`). Reads no git.
    pub(in crate::app) fn push_view<'a>(&'a self, repo: usize, c: &Change) -> PushView<'a> {
        match c.branch() {
            Some(branch) => self.cards.guesses.push_view(repo, branch),
            None => PushView::default(),
        }
    }

    /// The pages held of `repo`, front, tabs and kept, read and ready.
    fn pages_of(&self, repo: usize) -> Vec<(DetailKey, &Change)> {
        let front = self.reading.detail_key.clone().filter(|k| k.repo() == repo).zip(self.reading.detail());
        let tabs = self.tabs.iter().filter(|t| t.key.repo() == repo).map(|t| (t.key.clone(), &t.read.state));
        let kept =
            self.reading.kept.iter().filter(|(k, ..)| k.repo() == repo).map(|(k, c, _)| (k.clone(), c));
        front
            .into_iter()
            .chain(tabs)
            .filter_map(|(k, l)| match l {
                Load::Ready(c) => Some((k, c)),
                _ => None,
            })
            .chain(kept)
            .collect()
    }

    /// Lays `f` on the page held as `key` read at `tip`, wherever it is held.
    fn on_page(&mut self, key: &DetailKey, tip: &str, f: impl Fn(&mut Change) -> bool) -> bool {
        let at = |c: &Change| c.read_at() == Some(tip);
        let mut laid = false;
        if self.reading.detail_key.as_ref() == Some(key)
            && let Some(Load::Ready(c)) = self.reading.detail_mut()
            && at(c)
        {
            laid |= f(c);
        }
        for t in self.tabs.iter_mut().filter(|t| t.key == *key) {
            if let Load::Ready(c) = &mut t.read.state
                && at(c)
            {
                laid |= f(c);
            }
        }
        for (_, c, _) in self.reading.kept.iter_mut().filter(|(k, ..)| k == key) {
            if at(c) {
                laid |= f(c);
            }
        }
        laid
    }

    /// Reads `repo`'s refs again for every page held of its pull requests and lays what they say
    /// now on each (`Change::lay_refs`), off the window's thread: "not pushed" is a local fact, so
    /// a push or a fetch shows at once, with no read of the host. Then `then`, the push whose
    /// answer this is, is confirmed: until then it stands over the pages it sent.
    pub(super) fn read_refs(&mut self, repo: usize, then: Vec<u64>, cx: &mut Context<Self>) {
        let Some(session) = self.repos.session(repo) else {
            return self.refs_read(then);
        };
        let pages: Vec<_> = self
            .pages_of(repo)
            .into_iter()
            .filter(|(_, c)| c.here.known)
            .filter_map(|(k, c)| {
                let (pr, tip) = (c.pr.clone()?, c.read_at()?.to_string());
                Some((k, pr, tip, c.here.refs.clone()))
            })
            .collect();
        if pages.is_empty() {
            return self.refs_read(then);
        }
        cx.spawn(async move |this, cx| {
            let ask = session.clone();
            let moved = cx
                .background_executor()
                .off(move || pages.into_iter().filter(|(_, pr, _, was)| ask.host_now(pr, was) != was.host).collect::<Vec<_>>())
                .await;
            let wanted = this
                .update(cx, |this, _| {
                    moved
                        .into_iter()
                        .filter_map(|(key, pr, tip, was)| {
                            let held = this.pages_of(repo).into_iter().find(|(k, c)| *k == key && c.read_at() == Some(&tip));
                            let diff = held?.1.source.as_ref()?.diff.clone();
                            Some((key, pr, tip, diff, was))
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let read = cx
                .background_executor()
                .off(move || {
                    wanted
                        .into_iter()
                        .filter_map(|(key, pr, tip, diff, was)| {
                            let refs = session.on_origin(&pr, &tip, &diff, &was);
                            if let Err(e) = &refs {
                                tracing::warn!(target: "murdock::ui", "{}: reading the refs: {e:#}", key.target());
                            }
                            Some((key, tip, refs.ok()?))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            this.update(cx, |this, cx| {
                for (key, tip, refs) in read {
                    if this.on_page(&key, &tip, |c| c.lay_refs(refs.clone())) {
                        tracing::info!(target: "murdock::ui", "{}: the refs moved, the page says so", key.target());
                    }
                }
                this.refs_read(then.clone());
                // A comment held for the page goes once the page reads the host's new head.
                if let Some(key) = this.reading.detail_key.clone().filter(|k| {
                    k.repo() == repo && this.running.held_posts.iter().any(|h| h.key == *k)
                }) {
                    match this.reading.detail() {
                        Some(Load::Ready(c)) if c.here.moved() || c.opening => {
                            if this.reading.rereading.is_none() {
                                this.reload_detail(cx);
                            }
                        }
                        _ => this.send_held(&key, cx),
                    }
                }
                if let Some((r, id)) = this.running.pending_merge
                    && r == repo
                    && !this.merge_waits(repo, id)
                {
                    this.running.pending_merge = None;
                    this.open_merge_preview(cx);
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    fn refs_read(&mut self, pushes: Vec<u64>) {
        for g in pushes {
            self.cards.guesses.confirm(g, Instant::now());
        }
    }

    /// Whether the merge card of pull request `id` waits: a push of its branch is on its way or opened it, so the commits
    /// it would land are not known yet.
    pub(super) fn merge_waits(&self, repo: usize, id: u64) -> bool {
        self.pages_of(repo)
            .into_iter()
            .filter(|(_, c)| c.pr.as_ref().is_some_and(|p| p.id == id))
            .any(|(_, c)| c.opening || c.branch().is_some_and(|b| self.cards.guesses.pushing(repo, b)))
    }

    /// The push of `branch` shows at once on its row, while the branch is where it was pressed
    /// (`docs/optimistic.md`, rule 3), and on its pages once `learn_pushed` has worked out which of
    /// their commits it sends.
    pub(super) fn guess_pushed(&mut self, repo: usize, branch: &str, cx: &mut Context<Self>) -> u64 {
        let tip = self.info_of(repo, branch).and_then(|i| i.facts.head.clone());
        let id =
            self.guess(repo, Guess::Pushed { branch: branch.to_string(), tip, shown: PushShown::default() });
        self.learn_pushed(repo, branch, cx);
        id
    }

    /// The commits of the pages held of each branch of `repo`, and those they were read at.
    pub(super) fn commits_shown(&self, repo: usize) -> HashMap<String, Vec<String>> {
        let mut shown: HashMap<String, Vec<String>> = HashMap::new();
        for (_, c) in self.pages_of(repo) {
            let Some(branch) = c.branch() else { continue };
            let commits = c.commits.iter().map(|r| r.commit.sha.clone());
            shown
                .entry(branch.to_string())
                .or_default()
                .extend(commits.chain(c.read_at().map(str::to_string)));
        }
        shown
    }

    /// A push was answered. `went` is where each branch with a page is on origin since, and which of its commits are
    /// there: the pages say so with the words about it, also of a branch nothing was guessed of. Every push that stands
    /// now, to be confirmed once the refs are read.
    pub(super) fn went_up(
        &mut self,
        repo: usize,
        stood: Vec<(String, u64)>,
        went: Vec<(String, String, PushShown)>,
    ) -> Vec<u64> {
        let mut then: Vec<u64> = stood.iter().map(|(_, g)| *g).collect();
        for (branch, tip, shown) in went {
            match stood.iter().find(|(b, _)| *b == branch) {
                Some((_, g)) => {
                    self.cards.guesses.repoint(*g, &tip);
                    self.cards.guesses.learned(*g, shown);
                }
                None => {
                    then.push(self.cards.guesses.add(repo, Guess::Pushed { branch, tip: Some(tip), shown }))
                }
            }
        }
        self.rebuild_list();
        then
    }

    /// Which commits of the pages held of `branch` each standing push sends, worked out off the
    /// window's thread; the page is drawn with them when that is done.
    pub(super) fn learn_pushed(&mut self, repo: usize, branch: &str, cx: &mut Context<Self>) {
        let pushes = self.cards.guesses.pushes(repo, branch);
        let Some(session) = self.repos.session(repo).filter(|_| !pushes.is_empty()) else { return };
        let commits: Vec<String> = self
            .pages_of(repo)
            .into_iter()
            .filter(|(_, c)| c.branch() == Some(branch))
            .flat_map(|(_, c)| {
                c.commits.iter().map(|r| r.commit.sha.clone()).chain(c.read_at().map(str::to_string))
            })
            .collect();
        if commits.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let learnt = cx
                .background_executor()
                .off(move || {
                    let Ok(git) = session.git() else { return Vec::new() };
                    pushes
                        .into_iter()
                        .map(|(id, tip)| (id, PushShown::of_push(git, &tip, commits.clone())))
                        .collect()
                })
                .await;
            this.update(cx, |this, cx| {
                for (id, shown) in learnt {
                    this.cards.guesses.learned(id, shown);
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    /// The write `spec` describes ended with no answer, or never began: the guesses it carried
    /// come off, and the rows and the page shown are read again to say how it ended.
    pub(super) fn unanswered(&mut self, spec: &super::runner::OpSpec, cx: &mut Context<Self>) {
        self.text_unanswered(spec);
        if !self.cards.guesses.unanswered(&spec.guesses) {
            return;
        }
        tracing::info!(target: "murdock::ui", "{} {}: no answer, guess taken back", spec.flow, spec.target);
        self.rebuild_list();
        if self.reading.detail_repo() == Some(spec.repo) {
            self.reload_detail(cx);
        }
    }

    /// The safety net: a guess no write running or waiting carries, and nothing confirmed, comes
    /// off (`Guesses::expire`).
    pub(super) fn expire_guesses(&mut self) {
        let held: std::collections::HashSet<u64> =
            self.ops.specs().chain(self.running.waiting()).flat_map(|s| s.guesses.iter().copied()).collect();
        if self.cards.guesses.expire(Instant::now(), |id| held.contains(&id)) {
            tracing::info!(target: "murdock::ui", "a guess no write carries came off");
            self.rebuild_list();
        }
    }

    /// The write behind guess `id` was refused: the rows and pages go back to what was read.
    pub(super) fn take_back(&mut self, id: u64) {
        if self.cards.guesses.take_back(id) {
            tracing::info!(target: "murdock::ui", "guess taken back");
            self.rebuild_list();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::list::tests::info as listed;
    use super::*;
    use murdock_core::forge::{AsOf, PrState};

    fn info(branch: &str, pr: Option<u64>, state: BranchState) -> BranchInfo {
        BranchInfo { state, ..listed(branch, "main", pr, "2026-10-17T00:00:00Z") }
    }

    fn rows() -> Vec<BranchInfo> {
        vec![
            info("a", Some(1), BranchState::Open { approved: false, draft: false }),
            BranchInfo {
                facts: murdock_core::stack::Facts {
                    unpushed: true,
                    ahead: 2,
                    fast_forward_pr: true,
                    ..Default::default()
                },
                ..info("b", Some(2), BranchState::Unpushed { ahead: 2 })
            },
            info("c", None, BranchState::Branch { commits: 1 }),
        ]
    }

    fn names(infos: &[BranchInfo]) -> Vec<&str> {
        infos.iter().map(|i| i.branch.as_str()).collect()
    }

    fn me() -> Person {
        Person { name: "me".into(), avatar: None }
    }

    #[derive(Debug, Clone, Copy)]
    enum Event {
        Press(usize),
        Answer(usize),
        Read,
    }

    fn orders(
        prefix: &mut Vec<Event>,
        pressed: usize,
        answered: [bool; 2],
        read: bool,
        out: &mut Vec<Vec<Event>>,
    ) {
        if prefix.len() == 5 {
            out.push(prefix.clone());
            return;
        }
        if pressed < 2 {
            prefix.push(Event::Press(pressed));
            orders(prefix, pressed + 1, answered, read, out);
            prefix.pop();
        }
        for i in 0..pressed {
            if !answered[i] {
                let mut next = answered;
                next[i] = true;
                prefix.push(Event::Answer(i));
                orders(prefix, pressed, next, read, out);
                prefix.pop();
            }
        }
        if !read {
            prefix.push(Event::Read);
            orders(prefix, pressed, answered, true, out);
            prefix.pop();
        }
    }

    #[test]
    fn only_the_refused_press_comes_off() {
        let reviewer = |add| PrEdit::Reviewer { add, id: "x".into(), name: "X".into(), avatar: None };
        let edits = [
            PrEdit::Verdict { action: Review::Approve, me: me() },
            PrEdit::Verdict { action: Review::RequestChanges, me: me() },
            PrEdit::Verdict { action: Review::Unapprove, me: me() },
            PrEdit::Verdict { action: Review::UnrequestChanges, me: me() },
            PrEdit::Draft(true),
            PrEdit::Draft(false),
            PrEdit::Title("first".into()),
            PrEdit::Title("second".into()),
            reviewer(true),
            reviewer(false),
        ];
        let mut histories = vec![];
        orders(&mut vec![], 0, [false; 2], false, &mut histories);
        for first in &edits {
            for second in &edits {
                for events in &histories {
                    for accept in [[false, false], [false, true], [true, false], [true, true]] {
                        check_order([first, second], events, accept);
                    }
                }
            }
        }
    }

    fn check_order(edits: [&PrEdit; 2], events: &[Event], accept: [bool; 2]) {
        let mut guesses = Guesses::default();
        let mut read = rows().remove(0);
        let mut prs = PrStore::default();
        prs.land(read.pr.as_ref().unwrap());
        let mut page = read.pr.clone().unwrap();
        let mut standing = [false; 2];
        let mut tickets = [None, None];
        for &event in events {
            match event {
                Event::Press(i) => {
                    tickets[i] = Some(guesses.press(0, 1, edits[i].clone()));
                    guesses.draw(&prs, 0, &mut page);
                    standing[i] = true;
                }
                Event::Answer(i) => {
                    let id = tickets[i].take().unwrap().guess;
                    if accept[i] {
                        guesses.confirm(id, Instant::now());
                    } else {
                        guesses.take_back(id);
                        guesses.draw(&prs, 0, &mut page);
                        standing[i] = false;
                    }
                }
                Event::Read => {
                    let base = read.pr.as_mut().unwrap();
                    base.title = "fresh".into();
                    base.draft = true;
                    base.description = "from the host".into();
                    base.as_of = AsOf::asked();
                    page = base.clone();
                    prs.land(&page);
                    guesses.draw(&prs, 0, &mut page);
                }
            }
            let mut expected = read.pr.clone().unwrap();
            for i in 0..2 {
                if standing[i] {
                    edits[i].apply(&mut expected);
                }
            }
            let mut shown = vec![read.clone()];
            guesses.apply(&prs, 0, &mut shown);
            assert_eq!(shown[0].pr.as_ref(), Some(&expected));
            assert_eq!(page, expected, "{edits:?} {accept:?} {events:?} after {event:?}");
        }
    }

    #[test]
    fn someone_put_on_by_a_press_keeps_their_picture() {
        let mut pr = info("a", Some(1), BranchState::Open { approved: false, draft: false }).pr.unwrap();
        let face = Some("https://avatars.example/x".to_string());
        PrEdit::Reviewer { add: true, id: "x".into(), name: "X".into(), avatar: face.clone() }.apply(&mut pr);
        verdict(&mut pr, Review::Approve, &Person { name: "me".into(), avatar: face.clone() });
        assert!(pr.reviewers.len() == 2 && pr.reviewers.iter().all(|r| r.avatar == face));
    }

    #[test]
    fn a_merge_hides_its_row_and_a_refusal_puts_it_back() {
        let mut g = Guesses::default();
        let id = g.add(0, Guess::Gone { prs: vec![1], branches: vec![] });
        let mut shown = rows();
        g.apply(&PrStore::default(), 0, &mut shown);
        assert_eq!(names(&shown), ["b", "c"]);
        let mut other = rows();
        g.apply(&PrStore::default(), 1, &mut other);
        assert_eq!(other.len(), 3, "another repository's rows are not touched");

        assert!(g.take_back(id));
        let mut shown = rows();
        g.apply(&PrStore::default(), 0, &mut shown);
        assert_eq!(shown.len(), 3);
    }

    #[test]
    fn a_push_shows_the_branch_pushed() {
        let mut g = Guesses::default();
        g.add(0, Guess::Pushed { branch: "b".into(), tip: None, shown: PushShown::default() });
        let mut shown = rows();
        g.apply(&PrStore::default(), 0, &mut shown);
        assert!(matches!(shown[1].state, BranchState::Open { .. }), "{:?}", shown[1].state);
    }

    // A commit made since the push is not pushed: the row goes back to its read.
    #[test]
    fn a_push_shows_on_the_row_only_while_the_branch_is_where_it_was_pushed_from() {
        let mut g = Guesses::default();
        g.add(
            0,
            Guess::Pushed { branch: "b".into(), tip: Some("a".repeat(40)), shown: PushShown::default() },
        );
        let mut at_tip = rows();
        at_tip[1].facts.head = Some("a".repeat(40));
        g.apply(&PrStore::default(), 0, &mut at_tip);
        assert!(matches!(at_tip[1].state, BranchState::Open { .. }), "{:?}", at_tip[1].state);
        let mut moved = rows();
        moved[1].facts.head = Some("b".repeat(40));
        let read = moved[1].state.clone();
        g.apply(&PrStore::default(), 0, &mut moved);
        assert_eq!(moved[1].state, read);
    }

    #[test]
    fn a_push_stands_for_its_branchs_pages_until_it_comes_off() {
        let (tip, under, later) = ("a".repeat(40), "b".repeat(40), "c".repeat(40));
        let mut g = Guesses::default();
        let id = g.add(
            0,
            Guess::Pushed { branch: "b".into(), tip: Some(tip.clone()), shown: PushShown::default() },
        );
        g.add(0, Guess::Pushed { branch: "c".into(), tip: None, shown: PushShown::default() });
        assert_eq!(g.pushes(0, "b"), [(id, tip.clone())]);
        assert!(g.pushes(1, "b").is_empty(), "another repository's pages are not touched");
        assert!(g.pushes(0, "c").is_empty(), "a push whose tip is not known lays nothing on a page");
        g.learned(id, PushShown { on_host: [tip.clone(), under.clone()].into() });
        assert!(g.push_view(0, "b").sent(&under[..12]));
        assert!(!g.push_view(0, "c").sent(&under[..12]));
        assert_eq!(g.repoint(id, &tip), None, "the push sent what it was guessed to");
        assert_eq!(g.repoint(id, &later).as_deref(), Some("b"));
        g.take_back(id);
        assert!(g.pushes(0, "b").is_empty());
        assert!(!g.push_view(0, "b").sent(&under[..12]), "taken back, the page is its read again");
    }

    // Cancel, running out of time and a refused start drop the wait for the answer, so `done`
    // never runs: the write's own guesses go with it, and a second write's stay.
    #[test]
    fn a_write_that_never_answers_takes_its_own_guesses_with_it() {
        let pushed = |b: &str| Guess::Pushed { branch: b.into(), tip: None, shown: PushShown::default() };
        let mut g = Guesses::default();
        let first = g.add(0, pushed("b"));
        let queued = g.add(0, pushed("b"));
        assert!(!g.unanswered(&[]), "a write with no guesses takes none");
        assert!(g.unanswered(&[first]));
        assert!(g.pushing(0, "b"), "the queued push of the same branch keeps its guess");
        let mut shown = rows();
        g.apply(&PrStore::default(), 0, &mut shown);
        assert!(matches!(shown[1].state, BranchState::Open { .. }));
        assert!(!g.take_back(first), "already off");
        g.confirm(queued, Instant::now());
        assert!(!g.unanswered(&[queued]), "one its write confirmed stays as rule 6 keeps it");
    }

    #[test]
    fn a_guess_no_write_holds_comes_off_after_its_grace() {
        let pushed = |b: &str| Guess::Pushed { branch: b.into(), tip: None, shown: PushShown::default() };
        let mut g = Guesses::default();
        let held = g.add(0, pushed("b"));
        let loose = g.add(0, pushed("c"));
        let confirmed = g.add(0, pushed("d"));
        let now = Instant::now();
        g.confirm(confirmed, now);
        assert!(!g.expire(now, |_| false), "within its grace");
        assert!(g.expire(now + UNHELD, |id| id == held));
        assert!(g.pushing(0, "b"), "a running or queued write holds its guess");
        assert!(!g.pushing(0, "c") && !g.take_back(loose));
        assert!(g.take_back(confirmed), "a confirmed guess waits for its read, not the grace");
    }

    #[test]
    fn a_dismissed_offer_stays_dismissed_over_a_read_that_still_has_it() {
        let mut g = Guesses::default();
        g.add(0, Guess::Dismissed { branch: "c".into() });
        let mut shown = rows();
        shown[2].offer = true;
        g.apply(&PrStore::default(), 0, &mut shown);
        assert!(!shown[2].offer);
    }

    fn approved_by(pr: &mut PullRequest, who: &str) {
        pr.reviewers.push(Reviewer {
            id: Some(who.into()),
            name: who.into(),
            approved: true,
            changes_requested: false,
            asked_again: false,
            is_me: false,
            avatar: None,
        });
        pr.approvals = 1;
    }

    fn held(copies: &[&PullRequest]) -> PrStore {
        let mut prs = PrStore::default();
        for pr in copies {
            prs.land(pr);
        }
        prs
    }

    fn shown(prs: &PrStore, pr: &PullRequest) -> PullRequest {
        let mut pr = pr.clone();
        prs.show(&mut pr);
        pr
    }

    #[test]
    fn an_approval_the_list_read_is_on_the_page_opened_right_after_before_its_own_read_lands() {
        let page = PullRequest { as_of: AsOf::asked(), ..rows()[0].pr.clone().unwrap() };
        let mut row = PullRequest { as_of: AsOf::asked(), ..page.clone() };
        approved_by(&mut row, "carla");
        let mut prs = held(&[&page, &row]);
        let drawn = shown(&prs, &page);
        assert!(drawn.approvals == 1 && drawn.reviewers.iter().any(|r| r.name == "carla" && r.approved));

        let read_later = PullRequest { reviewers: Vec::new(), approvals: 0, as_of: AsOf::asked(), ..page };
        assert!(prs.land(&read_later), "a page read after the list says what it read");
        assert_eq!(shown(&prs, &read_later).approvals, 0);
    }

    #[test]
    fn in_one_second_the_copy_asked_later_is_the_newer() {
        let asked_first = AsOf::asked();
        let page = PullRequest { as_of: AsOf::asked(), ..rows()[0].pr.clone().unwrap() };
        let mut row =
            PullRequest { title: "asked before the page".into(), as_of: asked_first, ..page.clone() };
        approved_by(&mut row, "carla");
        let mut prs = held(&[&page]);
        assert!(!prs.land(&row), "a row asked before the page takes nothing from it");
        let drawn = shown(&prs, &page);
        assert_eq!((drawn.approvals, drawn.title.as_str()), (0, "a"));
        row.as_of = AsOf::asked();
        assert!(prs.land(&row), "one asked after it in the same second lands");
        let drawn = shown(&prs, &page);
        assert_eq!((drawn.approvals, drawn.title.as_str()), (1, "asked before the page"));
    }

    #[test]
    fn a_row_drawn_and_its_page_drawn_say_the_same() {
        let page =
            PullRequest { title: "page".into(), as_of: AsOf::asked(), ..rows()[0].pr.clone().unwrap() };
        let mut infos = rows();
        infos[0].pr.as_mut().unwrap().as_of = AsOf::asked();
        let mut prs = held(&[infos[0].pr.as_ref().unwrap()]);
        let fresher = PullRequest { title: "read last".into(), as_of: AsOf::asked(), ..page.clone() };
        prs.land(&fresher);
        let g = Guesses::default();
        g.apply(&prs, 0, &mut infos);
        assert_eq!((infos[0].title.as_str(), shown(&prs, &page).title.as_str()), ("read last", "read last"));
    }

    #[test]
    fn a_partial_row_leaves_who_answered_to_the_first_copy_that_says_it() {
        let mut row = PullRequest { partial: true, as_of: AsOf::asked(), ..rows()[0].pr.clone().unwrap() };
        row.reviewers.clear();
        let mut page = PullRequest { as_of: AsOf::default(), ..row.clone() };
        page.partial = false;
        approved_by(&mut page, "carla");
        let prs = held(&[&row, &page]);
        assert_eq!(
            shown(&prs, &row).approvals,
            1,
            "the page asked first is the only one that says who answered"
        );
    }

    #[test]
    fn a_merge_the_host_confirmed_stays_over_a_list_read_already_under_way() {
        let page = PullRequest { as_of: AsOf::asked(), ..rows()[0].pr.clone().unwrap() };
        let mut prs = held(&[&page]);
        assert!(prs.merged(1));
        let mut row = PullRequest { as_of: AsOf::asked(), ..page.clone() };
        prs.land(&row);
        assert_eq!(shown(&prs, &page).state, PrState::Merged, "a read asked before the merge says Open");
        row.as_of = AsOf::asked();
        approved_by(&mut row, "carla");
        assert!(prs.land(&row), "a later read still lands its verdicts");
        let drawn = shown(&prs, &page);
        assert_eq!(
            (drawn.state, drawn.approvals),
            (PrState::Merged, 1),
            "a host that lags takes no merge back"
        );
    }

    // The title written on the page, then read again in the same second as the page it replaces
    // was read: the read is asked after the write, so it is what the page says, ⌘R or not.
    #[test]
    fn a_page_read_asked_after_a_write_shows_the_write_in_the_same_second() {
        let shown_before = PullRequest { as_of: AsOf::asked(), ..rows()[0].pr.clone().unwrap() };
        let read =
            PullRequest { title: "Renamed by hand".into(), as_of: AsOf::asked(), ..shown_before.clone() };
        let prs = held(&[&shown_before, &read]);
        assert_eq!(shown(&prs, &shown_before).title, "Renamed by hand");
        let was = PullRequest { as_of: AsOf::default(), ..shown_before.clone() };
        let undated = PullRequest { title: "Renamed by hand".into(), as_of: AsOf::default(), ..shown_before };
        let prs = held(&[&undated, &was]);
        assert_eq!(
            shown(&prs, &was).title,
            "Renamed by hand",
            "of two undated copies, the first landed stays"
        );
    }

    #[test]
    fn a_merged_pull_request_s_row_says_merged() {
        let mut infos = rows();
        let mut prs = held(&[infos[0].pr.as_ref().unwrap()]);
        prs.merged(1);
        Guesses::default().apply(&prs, 0, &mut infos);
        assert_eq!(infos[0].state, BranchState::Merged);
    }

    // Law: a row drawn says the title and state its pull request does, by the rule rows are read
    // with, whatever the facts under it and the copy landed.
    #[test]
    fn a_row_s_state_is_the_one_its_pull_request_gives() {
        use murdock_core::stack::{Facts as Here, state_of};
        let heres = [
            Here::default(),
            Here { unpushed: true, ahead: 2, fast_forward_pr: true, ..Here::default() },
            Here { outdated: true, ..Here::default() },
            Here { outdated: true, unpushed: true, ahead: 1, ..Here::default() },
            Here { conflicts: true, ..Here::default() },
            Here { diverged: true, ..Here::default() },
            Here { host_only: true, ..Here::default() },
            Here { landed: true, ..Here::default() },
        ];
        for here in heres {
            for state in [PrState::Open, PrState::Merged, PrState::Declined] {
                for (mine, draft, approved) in
                    [(true, false, false), (true, true, false), (false, false, true)]
                {
                    let mut info = info("a", Some(1), BranchState::Open { approved: false, draft: false });
                    info.facts = here.clone();
                    let mut copy = PullRequest {
                        title: "said later".into(),
                        state,
                        draft,
                        author_is_me: mine,
                        as_of: AsOf::asked(),
                        ..info.pr.clone().unwrap()
                    };
                    if approved {
                        approved_by(&mut copy, "carla");
                    }
                    let mut g = Guesses::default();
                    g.add(0, Guess::Pr { pr: 1, edit: PrEdit::Title("pressed".into()) });
                    let mut drawn = vec![info];
                    g.apply(&held(&[&copy]), 0, &mut drawn);
                    let pr = drawn[0].pr.as_ref().unwrap();
                    assert_eq!(drawn[0].title, "pressed");
                    assert_eq!(drawn[0].state, state_of(&drawn[0].facts, Some(pr)), "{here:?} {state:?}");
                }
            }
        }
    }

    // A refresh asks for the page, then the list; the list could not read the reviews and lands
    // first. Who answered is the page's, as the newest copy that says it.
    #[test]
    fn a_list_that_could_not_read_the_reviews_takes_no_approval_back() {
        let t0 = PullRequest { as_of: AsOf::asked(), ..rows()[0].pr.clone().unwrap() };
        let mut page = PullRequest { as_of: AsOf::asked(), ..t0.clone() };
        let row = PullRequest { partial: true, reviewers: Vec::new(), as_of: AsOf::asked(), ..t0.clone() };
        approved_by(&mut page, "carla");
        let prs = held(&[&t0, &row, &page]);
        assert_eq!(shown(&prs, &t0).approvals, 1);
    }

    #[test]
    fn a_merge_moves_the_state_alone() {
        let page = PullRequest { as_of: AsOf::asked(), ..rows()[0].pr.clone().unwrap() };
        let mut prs = held(&[&page]);
        let later = PullRequest { title: "renamed".into(), as_of: AsOf::asked(), ..page.clone() };
        prs.merged(1);
        prs.land(&later);
        let drawn = shown(&prs, &page);
        assert_eq!(
            (drawn.state, drawn.title.as_str()),
            (PrState::Merged, "renamed"),
            "the merge dates nothing, so a newer title still lands"
        );
    }

    #[test]
    fn a_press_still_out_stays_on_a_page_the_list_catches_up() {
        let mut g = Guesses::default();
        let mut page = PullRequest { as_of: AsOf::asked(), ..rows()[0].pr.clone().unwrap() };
        let mut prs = held(&[&page]);
        let _ticket = g.press(0, 1, PrEdit::Draft(true));
        let mut row = PullRequest { as_of: AsOf::asked(), ..page.clone() };
        approved_by(&mut row, "carla");
        prs.land(&row);
        g.draw(&prs, 0, &mut page);
        assert!(page.draft && page.approvals == 1, "{page:?}");
    }

    #[test]
    fn a_press_on_a_pull_request_shows_on_its_row_and_a_refusal_takes_it_off() {
        let mut g = Guesses::default();
        let edit = PrEdit::Verdict { action: Review::Approve, me: me() };
        let id = g.add(0, Guess::Pr { pr: 1, edit });
        let mut shown = rows();
        g.apply(&PrStore::default(), 0, &mut shown);
        assert_eq!(shown[0].state, BranchState::Open { approved: true, draft: false });
        assert!(shown[0].pr.as_ref().unwrap().approved_by_me());

        g.add(0, Guess::Pr { pr: 1, edit: PrEdit::Title("Renamed".into()) });
        g.add(0, Guess::Pr { pr: 1, edit: PrEdit::Draft(true) });
        let mut shown = rows();
        g.apply(&PrStore::default(), 0, &mut shown);
        assert_eq!(shown[0].title, "Renamed");
        assert_eq!(shown[0].state, BranchState::Open { approved: true, draft: true });

        assert!(g.take_back(id));
        let mut shown = rows();
        g.apply(&PrStore::default(), 0, &mut shown);
        assert_eq!(shown[0].state, BranchState::Open { approved: false, draft: true });
    }

    #[test]
    fn a_list_read_supplies_the_base_even_while_another_press_stands() {
        let mut g = Guesses::default();
        let mut infos = rows();
        let mut page = infos[0].pr.clone().unwrap();
        let mut prs = held(&[&page]);
        let first = g.press(0, 1, PrEdit::Title("mine".into()));
        let later = g.press(0, 1, PrEdit::Draft(true));
        let at = Instant::now();
        g.confirm(first.guess, at);
        let read = at + Duration::from_secs(1);
        let row = infos[0].pr.as_mut().unwrap();
        row.title = "host".into();
        row.as_of = AsOf::asked();
        g.reads.insert(0, read);
        prs.land(row);
        g.draw(&prs, 0, &mut page);
        assert!(page.draft && page.title == "mine");
        g.take_back(later.guess);
        assert!(g.caught_up(0, false, false, g.reads.get(&0).copied(), read));
        g.draw(&prs, 0, &mut page);
        assert_eq!(Some(page), infos[0].pr);
    }

    #[test]
    fn a_draft_answer_keeps_its_place_in_press_order() {
        let mut g = Guesses::default();
        let mut page = rows().remove(0).pr.unwrap();
        let prs = held(&[&page]);
        let first = g.press(0, 1, PrEdit::Draft(true));
        g.press(0, 1, PrEdit::Draft(true));
        g.answered_draft(&first, false);
        g.draw(&prs, 0, &mut page);
        assert!(page.draft);
    }

    #[test]
    fn only_a_later_read_at_rest_or_the_deadline_retires_a_confirmation() {
        let start = Instant::now();
        let at = start + Duration::from_secs(1);
        let later = at + Duration::from_secs(1);
        for guess in [
            Guess::Gone { prs: vec![1], branches: vec![] },
            Guess::Dismissed { branch: "a".into() },
            Guess::Tracked { branch: "a".into(), parent: "main".into() },
            Guess::Pushed { branch: "a".into(), tip: None, shown: PushShown::default() },
            Guess::Declined { pr: 1 },
            Guess::Goes { pr: 1, onto: "main".into(), was: "a".into() },
            Guess::Pr { pr: 1, edit: PrEdit::Draft(true) },
        ] {
            for from in [None, Some(start), Some(at), Some(later)] {
                for bits in 0..16 {
                    let mut g = Guesses::default();
                    let id = g.add(0, guess.clone());
                    let confirmed = bits & 1 != 0;
                    let writing = bits & 2 != 0;
                    let reading = bits & 4 != 0;
                    let expired = bits & 8 != 0;
                    if confirmed {
                        g.confirm(id, at);
                    }
                    let now = if expired { at + CONFIRMED_DEADLINE } else { later };
                    let remove = confirmed && (expired || (!writing && !reading && from == Some(later)));
                    assert_eq!(
                        g.caught_up(0, writing, reading, from, now),
                        remove,
                        "{guess:?} {bits} {from:?}"
                    );
                    assert_eq!(g.take_back(id), !remove);
                }
            }
        }
    }

    #[test]
    fn a_verdict_replaces_the_one_before_it() {
        let mut pr = info("a", Some(1), BranchState::Open { approved: false, draft: false }).pr.unwrap();
        verdict(&mut pr, Review::RequestChanges, &me());
        assert!(pr.reviewers[0].is_me && pr.reviewers[0].changes_requested);
        verdict(&mut pr, Review::Approve, &me());
        assert!(pr.approved_by_me() && !pr.reviewers[0].changes_requested);
        assert_eq!(pr.reviewers.len(), 1, "one verdict per reviewer");
        verdict(&mut pr, Review::Unapprove, &me());
        assert!(!pr.approved_by_me());
        verdict(&mut pr, Review::RequestChanges, &me());
        verdict(&mut pr, Review::UnrequestChanges, &me());
        assert!(!pr.changes_requested_by_me() && !pr.approved_by_me());
    }

    #[test]
    fn a_decline_says_declined() {
        let mut g = Guesses::default();
        g.add(0, Guess::Declined { pr: 1 });
        let mut shown = rows();
        g.apply(&PrStore::default(), 0, &mut shown);
        assert_eq!(shown[0].state, BranchState::Declined);
    }

    #[test]
    fn a_confirmed_guess_stands_until_a_read_started_after_it_lands() {
        let t0 = Instant::now();
        let mut g = Guesses::default();
        let id = g.add(0, Guess::Gone { prs: vec![1], branches: vec![] });
        assert!(!g.caught_up(0, false, false, Some(t0 + Duration::from_secs(1)), t0));
        let confirmed = t0 + Duration::from_secs(7);
        g.confirm(id, confirmed);
        assert!(!g.caught_up(0, false, false, Some(t0 + Duration::from_secs(2)), confirmed));
        let later = Some(confirmed + Duration::from_secs(1));
        assert!(!g.caught_up(0, true, false, later, confirmed));
        assert!(!g.caught_up(0, false, true, later, confirmed));
        assert!(!g.caught_up(1, false, false, later, confirmed), "another repository's read says nothing");
        assert!(g.any_in(0));
        assert!(g.caught_up(0, false, false, later, confirmed));
        assert!(!g.any_in(0));
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Step {
        /// The push is pressed: its guess goes up, its sending not yet worked out.
        Press,
        /// What it sends is worked out (`learn_pushed`).
        Learn,
        /// It answered: `origin/<branch>` moved, the refs are read and laid (`read_refs`), then the
        /// guess is confirmed.
        Answer,
        PageAsked,
        PageLands,
        ListAsked,
        ListLands,
    }

    /// Whether `order` is one the app can see: each answer and landing after what it answers.
    fn can_happen(order: &[Step]) -> bool {
        let at = |s| order.iter().position(|x| *x == s).unwrap();
        at(Step::Press) < at(Step::Learn)
            && at(Step::Press) < at(Step::Answer)
            && at(Step::PageAsked) < at(Step::PageLands)
            && at(Step::ListAsked) < at(Step::ListLands)
    }

    /// Plays `order` on a page of four commits none of which the host has, and checks the time law
    /// after every step: once the push's answer is in, or what it sends is known while it is on its
    /// way, the page shows no commit and no line not pushed. Its failures, by step.
    fn play(order: &[Step]) -> Vec<String> {
        play_with(order, true)
    }

    /// `play`, where a page read that lands keeps the later refs of the page it replaces only with `keep`.
    fn play_with(order: &[Step], keep: bool) -> Vec<String> {
        use crate::change::{Here, NotPushed};
        use murdock_core::git::{Commit, CommitMessage};
        use murdock_core::session::{CommitRow, OnOrigin};
        use std::sync::Arc;

        let shas: Vec<String> = (1..=4).map(|i| format!("{i}").repeat(40)).collect();
        let tip = shas[3].clone();
        let refs = |pushed: bool| OnOrigin {
            asked: AsOf::asked(),
            host: Some(if pushed { tip.clone() } else { "0".repeat(40) }),
            tracked: None,
            ahead: (!pushed).then(|| Arc::new(murdock_review_ahead())),
            unpushed: if pushed { Default::default() } else { shas.iter().cloned().collect() },
            files: Default::default(),
        };
        let page_of = |refs: OnOrigin| {
            let mut c = crate::change::tests::pr_change(Vec::new());
            c.commits = shas
                .iter()
                .map(|sha| CommitRow {
                    commit: Commit {
                        sha: sha.clone(),
                        author: "Ada".into(),
                        date: String::new(),
                        message: CommitMessage { subject: "One".into(), body: String::new() },
                    },
                    unpushed: true,
                })
                .collect();
            c.source.as_mut().unwrap().rev = Some(tip.clone());
            c.here = Here::read(refs);
            c
        };
        let t0 = Instant::now();
        let mut g = Guesses::default();
        let mut page = page_of(refs(false));
        let (mut guess, mut on_origin, mut learnt, mut answered) = (0, false, false, false);
        let (mut page_read, mut list_from) = (None, t0);
        let mut failed = Vec::new();
        for (i, step) in order.iter().enumerate() {
            let now = t0 + Duration::from_millis(i as u64 + 1);
            match step {
                Step::Press => {
                    guess = g.add(
                        0,
                        Guess::Pushed { branch: "feat".into(), tip: None, shown: PushShown::default() },
                    )
                }
                Step::Learn => {
                    g.learned(guess, PushShown { on_host: shas.iter().cloned().collect() });
                    learnt = g.list.iter().any(|e| e.id == guess);
                }
                Step::Answer => {
                    on_origin = true;
                    page.lay_refs(refs(true));
                    g.confirm(guess, now);
                    answered = true;
                }
                Step::PageAsked => page_read = Some(refs(on_origin)),
                Step::PageLands => {
                    let mut read = page_of(page_read.take().unwrap());
                    if keep {
                        read.keeps_refs_of(&page);
                    }
                    page = read;
                }
                Step::ListAsked => list_from = now,
                Step::ListLands => {
                    g.caught_up(0, false, false, Some(list_from), now);
                }
            }
            if !(answered || learnt) {
                continue;
            }
            let view = g.push_view(0, "feat");
            let shown: Vec<_> = page.commits.iter().filter(|r| page.commit_unpushed(r, &view)).collect();
            if !shown.is_empty() {
                failed.push(format!("after {step:?} ({order:?}): {} commits not pushed", shown.len()));
            }
            if !matches!(page.not_pushed(&view), NotPushed::No) || !page.pushed(&view).all {
                failed.push(format!("after {step:?} ({order:?}): lines not pushed"));
            }
        }
        failed
    }

    fn murdock_review_ahead() -> murdock_core::review::ahead::Ahead {
        let mut ahead = murdock_core::review::ahead::Ahead::default();
        ahead.lines = 4;
        ahead
    }

    fn step_orders(steps: &[Step]) -> Vec<Vec<Step>> {
        if steps.is_empty() {
            return vec![Vec::new()];
        }
        let mut out = Vec::new();
        for (i, s) in steps.iter().enumerate() {
            let mut rest = steps.to_vec();
            rest.remove(i);
            for mut tail in step_orders(&rest) {
                tail.insert(0, *s);
                out.push(tail);
            }
        }
        out
    }

    // The time law (`docs/optimistic.md`): a page never shows "not pushed" for a commit that a read
    // started after the push says is pushed, at any step, in any order its reads can land in.
    #[test]
    fn no_order_of_reads_shows_a_pushed_commit_not_pushed() {
        use Step::*;
        let all = step_orders(&[Press, Learn, Answer, PageAsked, PageLands, ListAsked, ListLands]);
        let failed: Vec<String> = all.iter().filter(|o| can_happen(o)).flat_map(|o| play(o)).collect();
        assert!(failed.is_empty(), "{} failures, first: {:#?}", failed.len(), &failed[..failed.len().min(5)]);
    }

    // Round 1's page: a read asked before the push and landing after it brought "4 not pushed" back.
    #[test]
    fn a_page_read_that_forgets_the_later_refs_would_break_the_time_law() {
        use Step::*;
        let all = step_orders(&[Press, Learn, Answer, PageAsked, PageLands, ListAsked, ListLands]);
        assert!(all.iter().filter(|o| can_happen(o)).any(|o| !play_with(o, false).is_empty()));
    }
}

/// One pull request, one copy, end to end on a window: a page read lands, and the list's row says
/// what the page says; a window that opens its repositories again shows nothing the ones before
/// read, under the numbers those had.
#[cfg(test)]
mod lands_wiring {
    use super::super::{Main, Repo, filter::View, list::Row, tabs::DetailKey};
    use crate::app::{Load, Read};
    use gpui::{TestAppContext, VisualTestContext};
    use murdock_core::forge::{AsOf, PrState, ProviderKind, PullRequest, Reviewer, fake::FakeForge};
    use murdock_core::git::Git;
    use murdock_core::session::Session;
    use std::sync::Arc;

    /// A repository on its own fake host with one pull request, `author`'s, from `feat`.
    fn repo(author: &str) -> (tempfile::TempDir, Session, PullRequest) {
        let dir = tempfile::tempdir().unwrap();
        let ok = std::process::Command::new("git")
            .args(["init", "-q", "-b", "main"])
            .current_dir(dir.path())
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let forge = FakeForge::new(ProviderKind::GitHub);
        forge.open_as(author, "feat", "main");
        let pr = forge.pr("feat");
        let s = Session::over(Git::open(dir.path()).unwrap(), Arc::new(forge)).unwrap();
        (dir, s, pr)
    }

    fn row(m: &Main, repo: usize) -> Option<PullRequest> {
        let Load::Ready(rows) = m.home.shown() else { return None };
        rows.iter().find_map(|r| match r {
            Row::Branch { repo: r, info } if *r == repo => info.pr.clone(),
            _ => None,
        })
    }

    fn says(pr: &PullRequest) -> (String, PrState, u64, Vec<String>) {
        let approved = pr.reviewers.iter().filter(|r| r.approved).map(|r| r.name.clone()).collect();
        (pr.title.clone(), pr.state, pr.approvals, approved)
    }

    /// Every title the window shows: its rows, its page and what each repository holds.
    fn titles(m: &Main) -> Vec<String> {
        let rows = match m.home.shown() {
            Load::Ready(rows) => rows.iter().filter_map(|r| r.branches().first()?.pr.clone()).collect(),
            _ => Vec::new(),
        };
        let page = m.reading.detail().and_then(|l| match l {
            Load::Ready(c) => c.pr.clone(),
            _ => None,
        });
        let held = m.repos.iter().filter_map(|r| r.facts.held().get(1).cloned());
        rows.into_iter().chain(page).chain(held).map(|p| p.title).collect()
    }

    #[gpui::test]
    fn a_page_read_lands_in_its_row_and_a_window_opened_again_shows_none_of_the_reads_before(
        cx: &mut TestAppContext,
    ) {
        cx.update(crate::field::init);
        let (main, cx): (_, &mut VisualTestContext) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        let (_a, ann, read) = repo("ann");
        let ann = Arc::new(ann);
        let key = DetailKey::Pr { repo: 0, id: read.id };
        main.update(cx, |m, cx| {
            m.repos.push(Repo {
                read: Read::held(Load::Ready(vec![murdock_core::stack::of_pull_request(&read, "main")])),
                ..Repo::of(ann.clone())
            });
            m.nav.place = super::super::selector::Place::repo(0);
            m.land(&ann, [super::Landing::Read(&read)]);
            assert_eq!(row(m, 0).map(|p| p.title), Some("ann's work".into()), "the list read");

            // The page, read after the list: renamed and approved since.
            let page = |state| {
                let mut page = crate::change::tests::pr_change(Vec::new());
                let pr = page.pr.as_mut().unwrap();
                (pr.id, pr.title, pr.state, pr.as_of) = (read.id, "renamed".into(), state, AsOf::asked());
                pr.reviewers = vec![Reviewer {
                    id: None,
                    name: "Bo".into(),
                    approved: true,
                    changes_requested: false,
                    asked_again: false,
                    is_me: false,
                    avatar: None,
                }];
                pr.approvals = 1;
                page
            };
            m.reading.detail_key = Some(key.clone());
            m.reading.detail = Some(Read::new());
            m.deliver(&key, Ok(page(PrState::Open)), cx);
            let shown = |m: &Main| match m.reading.detail() {
                Some(Load::Ready(c)) => c.pr.as_ref().map(says),
                _ => None,
            };
            let said = Some(("renamed".into(), PrState::Open, 1, vec!["Bo".into()]));
            assert_eq!(shown(m), said);
            assert_eq!(row(m, 0).as_ref().map(says), said, "the row says what the page says");

            // Read again: merged since. The in-flight list leaves it out, and what it is drawn from says so.
            m.deliver(&key, Ok(page(PrState::Merged)), cx);
            let said = Some(("renamed".into(), PrState::Merged, 1, vec!["Bo".into()]));
            assert_eq!(shown(m), said);
            let drawn =
                m.found().into_iter().find_map(|(r, infos)| (r == 0).then_some(infos.ok()?.remove(0)));
            let drawn = drawn.expect("ann's row");
            assert_eq!(drawn.pr.as_ref().map(says), said, "its row says what the page says");
            assert_eq!(drawn.state, murdock_core::stack::BranchState::Merged);
            assert!(row(m, 0).is_none(), "merged: out of the in-flight list");
        });
        cx.run_until_parked();

        // A host view read and a page asked for, then the window opens two other repositories: the
        // first takes the number ann's had.
        main.update(cx, |m, cx| {
            m.home.list_filter.view = View::All;
            m.refilter(cx);
        });
        cx.run_until_parked();
        main.update(cx, |m, cx| {
            let old = |t: &String| t == "renamed" || t == "ann's work";
            assert!(titles(m).iter().any(old), "ann's view is read: {:?}", titles(m));
            m.open_pr(0, read.id, cx);
        });
        let (_b, bob, _) = repo("bob");
        let (_c, cy, _) = repo("cy");
        main.update(cx, |m, cx| {
            let opened = murdock_core::session::Opened { sessions: vec![bob, cy], problems: Vec::new() };
            let connected = super::super::Connected {
                opened: Ok(opened),
                config: Default::default(),
                history: Vec::new(),
            };
            m.connect_with(connected, cx).unwrap();
            m.nav.place = super::super::selector::Place::repo(0);
            let old = |t: &String| t == "renamed" || t == "ann's work";
            assert!(!titles(m).iter().any(old), "nothing of ann's is drawn: {:?}", titles(m));
        });
        cx.run_until_parked();
        main.update(cx, |m, _| {
            let old = |t: &String| t == "renamed" || t == "ann's work";
            assert!(!titles(m).iter().any(old), "nor lands late: {:?}", titles(m));
            assert!(!Arc::ptr_eq(&m.repos[0].session, &ann));
        });
    }
}
