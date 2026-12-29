//! What the list is of: every repository of the connection, or those that were chosen. The row over it, the
//! selector, and all that reads, asks or narrows for the list have it from `queried_repos` and nowhere else.

use super::Main;
use gpui::{Context, Task};
use murdock_core::config::RepoRef;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How long a hand must rest, on the arrows or on the boxes, before anything is read for what it chose.
pub(super) const RESTS: Duration = Duration::from_millis(140);

/// The chosen repositories by their numbers, each once and in the order of these. None chosen is all of them,
/// so there is no list of nothing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Place(Vec<usize>);

impl Place {
    pub(super) const ALL: Place = Place(Vec::new());

    pub(super) fn repo(ix: usize) -> Self {
        Self(vec![ix])
    }

    pub(super) fn of(repos: impl IntoIterator<Item = usize>) -> Self {
        let mut repos: Vec<usize> = repos.into_iter().collect();
        repos.sort_unstable();
        repos.dedup();
        Self(repos)
    }

    pub(super) fn is_all(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn chosen(&self) -> &[usize] {
        &self.0
    }

    pub(super) fn has(&self, ix: usize) -> bool {
        self.0.contains(&ix)
    }

    /// The one it is, if it is one.
    pub(super) fn one(&self) -> Option<usize> {
        match self.0[..] {
            [ix] => Some(ix),
            _ => None,
        }
    }

    /// With `ix` in it, or without it if it was.
    fn ticked(&self, ix: usize) -> Self {
        match self.has(ix) {
            true => Self::of(self.0.iter().copied().filter(|r| *r != ix)),
            false => Self::of(self.0.iter().copied().chain([ix])),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum ConnectionScope {
    Connection(String),
    Local,
}

/// What is chosen, by name: for when the repositories are opened again, and for the next start.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Kept {
    #[serde(skip_serializing_if = "Option::is_none")]
    of: Option<ConnectionScope>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    repos: Vec<RepoRef>,
}

impl Main {
    /// Which repositories the list is of.
    pub(super) fn queried_repos(&self) -> Vec<usize> {
        let scope = self.nav.connection_scope.as_ref();
        let place = &self.nav.place;
        match place.is_all() {
            true => self.home.top.iter().copied().filter(|&ix| self.repos.in_scope(ix, scope)).collect(),
            false => self.in_order(place.chosen().to_vec()),
        }
    }

    /// The list is gone to, and is of `place`.
    pub(super) fn set_place(&mut self, place: Place, cx: &mut Context<Self>) {
        self.home.more.shut(cx);
        self.list_is(place, cx);
        self.read_chosen(cx);
        self.switch_tab(None, cx);
        crate::frames::notify(cx);
    }

    /// One more is chosen, or one less; the last one off is one step back, as a press on it is. Whatever is open
    /// over the list stays, and what it reads waits until the hand rests.
    pub(super) fn tick(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.steps_rest(cx);
        self.home.row.ticks();
        self.list_is(self.nav.place.ticked(ix), cx);
        self.still_over_the_list();
        let rest = cx.background_executor().timer(RESTS);
        self.home.row.rests(cx.spawn(async move |this, cx| {
            rest.await;
            this.update(cx, |this, cx| this.read_chosen(cx)).ok();
        }));
        crate::frames::notify(cx);
    }

    /// The list is of `place` from here on, by what was read already. A repository outside the chosen connection
    /// lets that go.
    fn list_is(&mut self, place: Place, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "list of: {:?}", place.chosen());
        self.home.row.settle();
        self.catalog.opening_repo = None;
        let was = self.nav.place.clone();
        if place != was {
            self.home.list_filter.alone = None;
            self.home.scroll.set_offset(gpui::Point::default());
            // Its place can have gone while it was lit, to a drag or a narrow window. It stays in sight.
            if let Some(was) = was.one() {
                self.visit(was, cx);
            }
        }
        self.nav.place = place.clone();
        let came = place.chosen().iter().copied().filter(|ix| place == was || !was.has(*ix));
        for ix in came.collect::<Vec<_>>() {
            let Some(repo) = self.repos.get(ix).map(|r| r.session.repo.clone()) else { continue };
            crate::recent::touch(&repo);
            if !self.repos.in_scope(ix, self.nav.connection_scope.as_ref()) {
                self.scope_to(None, cx);
            }
            if !self.home.in_top(ix) {
                self.join(ix, cx);
                self.rank_top(cx);
            }
            self.visit(ix, cx);
        }
        self.home.cursor.set(0);
        self.show_what_was_read(cx);
        self.rebuild_list();
        self.keep_place();
    }

    /// Reads what the chosen ones have not had read yet, and asks again where only the host or git knows.
    pub(super) fn read_chosen(&mut self, cx: &mut Context<Self>) {
        self.read_new(cx);
        if self.home.list_filter.host_view() {
            self.query_host(cx);
        }
        if self.home.list_filter.branches_view() {
            self.query_branches(cx);
        }
    }

    /// It is not listed any more, and no longer chosen. The others stay so.
    pub(super) fn leave_place(&mut self, repo: &RepoRef) {
        let stays = |ix: &usize| self.repos.get(*ix).is_some_and(|r| !r.session.repo.same(repo));
        self.nav.place = Place::of(self.nav.place.chosen().iter().copied().filter(stays));
        self.keep_place();
    }

    /// One was chosen that nothing was read of yet: an empty list says nothing about it.
    pub(super) fn chosen_unread(&self) -> bool {
        self.nav.place.chosen().iter().any(|&ix| self.repos.get(ix).is_some_and(|r| r.read.untouched()))
    }

    pub(super) fn keep_place(&mut self) {
        let of = self.nav.connection_scope.clone();
        let kept = Kept { of, repos: self.repo_refs(self.nav.place.chosen()) };
        if kept == self.nav.kept {
            return;
        }
        crate::window_state::keep(&kept);
        self.nav.kept = kept;
    }

    /// The repositories were opened, at a start or again: what was chosen is chosen by its name, and one that is
    /// gone drops out. Where none could be opened the choice waits for the next time.
    pub(super) fn place_is_back(&mut self) {
        if self.repos.is_empty() {
            self.nav.place = Place::ALL;
            return;
        }
        let known = |of: &ConnectionScope| match of {
            ConnectionScope::Connection(id) => self.nav.connections.iter().any(|c| c.id() == *id),
            ConnectionScope::Local => true,
        };
        let at = |repo: &RepoRef| self.repos.iter().position(|r| r.session.repo.same(repo));
        let place = Place::of(self.nav.kept.repos.iter().filter_map(at));
        let of = self.nav.kept.of.clone().filter(known);
        let of = of.filter(|of| place.chosen().iter().all(|&ix| self.repos.in_scope(ix, Some(of))));
        (self.nav.place, self.nav.connection_scope) = (place, of);
        self.keep_place();
    }
}

/// What waits for the hand to rest.
pub(super) type Rest = Option<Task<()>>;
