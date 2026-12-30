//! What a write of this window left in git here, read before the write is said to be done: the rows and the page change
//! in the update that has the words about it (`docs/optimistic.md`, "In step").

use super::load::here_rows;
use super::runner::{OpKind, OpSpec};
use super::{DetailKey, Load, Main};
use crate::change::Change;
use gpui::Context;
use murdock_core::git::{RepoStamp, same_commit};
use murdock_core::session::Session;
use std::sync::Arc;
use std::time::Duration;

/// How long the words may wait for it. A read that takes longer is left, and the one after the write brings it all.
#[cfg(not(test))]
const WITHIN: Duration = Duration::from_millis(120);
/// The tests ask what it brings, on a machine with other things to do.
#[cfg(test)]
const WITHIN: Duration = Duration::from_secs(60);

pub(super) struct Left {
    rows: super::load::HereRows,
    draft: Option<(DetailKey, Change)>,
}

/// Who reads it, made as the write is pressed.
pub(super) struct Reader {
    session: Arc<Session>,
    /// The page in front, where git alone knows all of it.
    draft: Option<(DetailKey, String, Option<String>)>,
}

impl Reader {
    pub(super) fn stamp(&self) -> Option<RepoStamp> {
        self.session.repo_stamp()
    }

    /// Never on the window's thread. Nothing where the write moved nothing here since `was`.
    pub(super) fn read(self, was: Option<RepoStamp>) -> Option<Left> {
        if self.stamp() == was {
            return None;
        }
        let from = std::time::Instant::now();
        let (says, heard) = std::sync::mpsc::channel();
        let cost = murdock_core::trace::current();
        murdock_core::work::spawn("in-step", move || {
            let _billed = cost.map(murdock_core::trace::attach);
            let Self { session, draft } = self;
            let page = |(key, branch, base): (DetailKey, String, Option<String>)| {
                let read = session.load_draft(&branch, base.as_deref()).ok()?;
                Some((key, Change::from_local_pr(read)))
            };
            let left = here_rows(&session)
                .inspect_err(|e| tracing::debug!(target: "murdock::ui", "rows after a write: {e:#}"))
                .ok()
                .map(|rows| Left { rows, draft: draft.and_then(page) });
            says.send(left).ok();
        });
        let left = heard.recv_timeout(WITHIN).ok().flatten();
        tracing::debug!(target: "murdock::ui", "in step: {}, {:?}", left.is_some(), from.elapsed());
        left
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
        Some(Reader { session, draft })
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
        r.lay_here(left.rows, whole);
        self.running.rows_here = true;
        self.reread_list();
        let moved = was.zip(head(self)).is_some_and(|(was, is)| !same_commit(&was, &is));
        let Some((key, page)) = left.draft.filter(|(key, _)| Some(key) == front.as_ref()) else {
            return moved;
        };
        // What it was opened to beside its hunks is read with the page alone.
        let beside =
            self.page_of(&key).is_none_or(|(was, view)| !was.asks(&page, &view.tabs_open()).is_empty())
                || self.written_on(&key).next().is_some();
        if beside {
            return moved;
        }
        self.reading.rereading = Some(key.clone());
        self.deliver(&key, Ok(page), cx);
        false
    }
}
