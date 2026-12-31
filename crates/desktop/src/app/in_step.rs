//! What a write of this window left in git here, read before the write is said to be done: the rows and the page change
//! in the update that has the words about it, or as soon after as git is done (`docs/optimistic.md`, "In step").

use super::load::here_rows;
use super::runner::{OpKind, OpSpec};
use super::{DetailKey, Load, Main, Reading};
use crate::change::Change;
use crate::off::Off;
use gpui::Context;
use murdock_core::git::{RepoStamp, same_commit};
use murdock_core::session::Session;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

/// How long the words may wait for it. A read that takes longer is laid when it is there.
#[cfg(not(test))]
pub(super) const WITHIN: Duration = Duration::from_millis(120);
/// The tests ask what it brings, on a machine with other things to do.
#[cfg(test)]
pub(super) const WITHIN: Duration = Duration::from_secs(60);

/// The rows or the page, or both, as git had them at `from` or since.
pub(super) struct Left {
    from: Instant,
    rows: Option<super::load::HereRows>,
    draft: Option<(DetailKey, Change)>,
}

/// What is there as the words are said, and where the rest comes.
#[derive(Default)]
pub(super) struct Reads {
    pub there: Option<Left>,
    pub late: Option<Receiver<Left>>,
}

/// Who reads it, made as the write is pressed.
pub(super) struct Reader {
    session: Arc<Session>,
    /// The page in front, where git alone knows all of it.
    draft: Option<(DetailKey, String, Option<String>)>,
    within: Duration,
}

impl Reader {
    pub(super) fn stamp(&self) -> Option<RepoStamp> {
        self.session.repo_stamp()
    }

    /// Never on the window's thread. Nothing where the write moved nothing here since `was`.
    pub(super) fn read(self, was: Option<RepoStamp>) -> Reads {
        if self.stamp() == was {
            return Reads::default();
        }
        let from = Instant::now();
        let Self { session, draft, within } = self;
        let (says, heard) = std::sync::mpsc::channel();
        let mut parts = 1 + usize::from(draft.is_some());
        let (cost, by, of) = (murdock_core::trace::current(), says.clone(), session.clone());
        murdock_core::work::spawn("in-step", move || {
            let _billed = cost.map(murdock_core::trace::attach);
            let rows = here_rows(&of)
                .inspect_err(|e| tracing::debug!(target: "murdock::ui", "rows after a write: {e:#}"))
                .ok();
            tracing::debug!(target: "murdock::ui", "in step: rows {}, {:?}", rows.is_some(), from.elapsed());
            by.send(Left { from, rows, draft: None }).ok();
        });
        if let Some((key, branch, base)) = draft {
            let cost = murdock_core::trace::current();
            murdock_core::work::spawn("in-step page", move || {
                let _billed = cost.map(murdock_core::trace::attach);
                let page = session.load_draft(&branch, base.as_deref()).ok();
                tracing::debug!(target: "murdock::ui", "in step: page {}, {:?}", page.is_some(), from.elapsed());
                let draft = page.map(|page| (key, Change::from_local_pr(page)));
                says.send(Left { from, rows: None, draft }).ok();
            });
        }
        let mut there: Option<Left> = None;
        while parts > 0 {
            let Ok(part) = heard.recv_timeout(within.saturating_sub(from.elapsed())) else { break };
            parts -= 1;
            let had = there.get_or_insert(Left { from, rows: None, draft: None });
            had.rows = part.rows.or(had.rows.take());
            had.draft = part.draft.or(had.draft.take());
        }
        Reads { there, late: (parts > 0).then_some(heard) }
    }
}

impl Main {
    /// What reads what `spec` leaves here. A write to the host alone leaves nothing.
    pub(super) fn reads_left(&self, spec: &OpSpec) -> Option<Reader> {
        if matches!(spec.kind, OpKind::Host(_)) {
            return None;
        }
        let session = self.repos.session(spec.repo).filter(|s| s.git.is_some())?;
        // A push changes nothing of a page but what is on the host, which the answer says.
        let draft = match &self.reading.detail_key {
            Some(key @ DetailKey::Draft { repo, branch })
                if *repo == spec.repo && spec.kind == OpKind::Act =>
            {
                Some((key.clone(), branch.clone(), self.links.base_of(*repo, branch).cloned()))
            }
            _ => None,
        };
        Some(Reader { session, draft, within: self.running.within })
    }

    /// Lays what was not there as the words of a write to `repo` were said, each once it is.
    pub(super) fn lay_late(
        &mut self,
        repo: usize,
        mut late: Receiver<Left>,
        whole: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.repos.session(repo) else { return };
        cx.spawn(async move |this, cx| {
            loop {
                let next = cx.background_executor().off(move || Some((late.recv().ok()?, late))).await;
                let Some((left, rest)) = next else { return };
                late = rest;
                // What runs by now may move the same, and brings that itself. What it left is still newer than what is shown.
                while this.read_with(cx, |this, _| this.ops.busy_in(repo)).unwrap_or(false) {
                    cx.background_executor().timer(Duration::from_millis(20)).await;
                }
                let stays = this.update(cx, |this, cx| {
                    let same = this.repos.session(repo).is_some_and(|now| Arc::ptr_eq(&now, &session));
                    // What is left of a fold is the host's to say.
                    let waits = |r: &super::Repo| r.read.reading == Reading::OutdatedByWrite;
                    if !same || this.repos.get(repo).is_none_or(waits) {
                        return false;
                    }
                    let moved = this.lay_left(repo, left, whole, cx);
                    this.running.rows_here = false;
                    this.read_front(repo, moved, cx);
                    crate::frames::notify(cx);
                    true
                });
                if !stays.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// Reads the page in front again where `lay_left` found that its branch moved.
    pub(super) fn read_front(&mut self, repo: usize, moved: bool, cx: &mut Context<Self>) {
        if moved && !self.reading.reading_detail() && self.reading.detail_repo() == Some(repo) {
            self.reload_detail(cx);
        }
    }

    /// Lays it on the rows and on the page, before the words are said. True where the page in front is of a branch that
    /// moved and is not read yet. `whole` where the write did all it was to.
    pub(super) fn lay_left(&mut self, repo: usize, left: Left, whole: bool, cx: &mut Context<Self>) -> bool {
        let front = self.reading.detail_key.clone().filter(|key| key.repo() == repo);
        let head = |this: &Self| {
            let branch = this.change_of(front.as_ref()?)?.branch()?.to_string();
            this.info_of(repo, &branch)?.facts.head.clone()
        };
        let was = head(self);
        let Some(r) = self.repos.get_mut(repo) else { return false };
        // Rows that say the host is away say more than these.
        if !matches!(r.read.state, Load::Ready(_)) || r.offline.is_some() {
            return false;
        }
        // Never what was read before over what is newer.
        let mut moved = false;
        if let Some(rows) = left.rows.filter(|_| r.read.older_than(left.from)) {
            r.lay_here(rows, whole);
            self.running.rows_here = true;
            self.reread_list();
            moved = was.zip(head(self)).is_some_and(|(was, is)| !same_commit(&was, &is));
        }
        let Some((key, page)) = left.draft.filter(|(key, _)| Some(key) == front.as_ref()) else {
            return moved;
        };
        // What it was opened to beside its hunks is read with the page alone.
        let beside =
            self.page_of(&key).is_none_or(|(was, view)| !was.asks(&page, &view.tabs_open()).is_empty())
                || self.written_on(&key).next().is_some();
        let Some(held) = self.reading.detail.as_ref().filter(|page| !beside && page.older_than(left.from))
        else {
            return moved;
        };
        // One that was begun since still lands, in the same place. One from before does not.
        let since = held.reading() && held.last_begun.is_some_and(|begun| begun > left.from);
        let on_its_way = if since { held.reading } else { Reading::No };
        self.reading.rereading = Some(key.clone());
        self.deliver(&key, Ok(page), cx);
        if let Some(page) = self.reading.detail.as_mut() {
            page.as_of = Some(left.from);
            page.reading = on_its_way;
            page.task.take_if(|_| !since);
        }
        if since {
            self.reading.rereading = Some(key);
        }
        false
    }
}
