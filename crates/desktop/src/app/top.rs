use super::{
    Main,
    selector::{self, ConnectionScope, Pick, move_to},
};
use crate::field::{InputEvent, TextField};
use crate::menu::Menu;
use crate::popup::Place;
use gpui::prelude::*;
use gpui::{Context, Entity, Subscription, Window};
use murdock_core::fuzzy::{Field, Query, rank};
use murdock_core::{
    config::{Config, Connection, PickedRepo, RepoRef},
    forge::directory::RepoSummary,
    notice,
    order::Order,
};
use murdock_kit::order::Move;
use std::time::SystemTime;

pub(super) const TOP: usize = 7;
pub(super) const MORE_SHOWN: usize = 40;

pub(super) struct More {
    pub(super) input: Entity<TextField>,
    _events: Subscription,
    pub(super) query: String,
    /// It hangs from the row's end and lists those that have no place there.
    pub(super) end: bool,
    /// What was listed as it opened. One that is ticked since stands where the search found it.
    listed: Vec<RepoRef>,
}

impl More {
    pub(super) fn lists(&self, repo: &RepoRef) -> bool {
        self.listed.iter().any(|r| r.same(repo))
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Candidate {
    /// Listed already in this window, which keeps it so.
    pub(super) listed: bool,
    pub(super) starred: bool,
    pub(super) at: Option<SystemTime>,
    pub(super) removed: bool,
}

/// Which of them are listed: those that are, the starred, and as many of the last used as make `n`.
pub(super) fn pick(candidates: &[Candidate], n: usize) -> Vec<usize> {
    let stays = |c: &Candidate| c.listed || c.starred;
    let mut order: Vec<usize> =
        (0..candidates.len()).filter(|&i| stays(&candidates[i]) || !candidates[i].removed).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (&candidates[a], &candidates[b]);
        stays(b).cmp(&stays(a)).then(b.starred.cmp(&a.starred)).then(b.at.cmp(&a.at))
    });
    order.truncate(n.max(candidates.iter().filter(|c| stays(c)).count()));
    order
}

/// The repositories the selector lists, read when the window opens and kept: what is chosen, or used
/// elsewhere, takes no name away. A connection that has few of them fills up with its own.
#[derive(Debug, Default)]
pub(super) struct Listed {
    all: Vec<RepoRef>,
    of_connection: Vec<(ConnectionScope, Vec<RepoRef>)>,
    /// Chosen though it was not listed. It stands at the row's end, and has its place from the next start.
    came: Vec<RepoRef>,
}

impl Listed {
    fn of(&mut self, scope: Option<&ConnectionScope>) -> &mut Vec<RepoRef> {
        let Some(scope) = scope else { return &mut self.all };
        let at = self.of_connection.iter().position(|(s, _)| s == scope).unwrap_or_else(|| {
            self.of_connection.push((scope.clone(), Vec::new()));
            self.of_connection.len() - 1
        });
        &mut self.of_connection[at].1
    }

    pub(super) fn has(&self, repo: &RepoRef) -> bool {
        self.all.iter().any(|r| r.same(repo))
    }

    pub(super) fn came(&self, repo: &RepoRef) -> bool {
        self.came.iter().any(|r| r.same(repo))
    }

    /// Somebody put it in order themselves.
    pub(super) fn settle(&mut self, repo: &RepoRef) {
        self.came.retain(|r| !r.same(repo));
    }

    /// The person asked for it: it is listed, whatever was used last.
    pub(super) fn welcome(&mut self, repo: &RepoRef) {
        if !self.has(repo) {
            self.all.push(repo.clone());
        }
    }

    fn leave(&mut self, repo: &RepoRef) {
        let of_connection = self.of_connection.iter_mut().map(|(_, list)| list);
        for list in of_connection.chain([&mut self.all, &mut self.came]) {
            list.retain(|r| !r.same(repo));
        }
    }
}

impl Main {
    /// What is listed under All, connection by connection, each in its order.
    pub(super) fn listed(&self) -> Vec<usize> {
        let all = |ix: &usize| self.home.listed.has(&self.repos[*ix].session.repo) || self.home.in_top(*ix);
        self.in_order((0..self.repos.len()).filter(all).collect())
    }

    pub(super) fn repo_refs(&self, repos: &[usize]) -> Vec<RepoRef> {
        repos.iter().map(|&ix| self.repos[ix].session.repo.clone()).collect()
    }

    /// The repositories are read again. They keep the order they had in this window, and what is chosen stays
    /// chosen, whatever its number is now.
    pub(super) fn repos_are(&mut self, mut repos: Vec<super::Repo>) {
        let had = self.repo_refs(&(0..self.repos.len()).collect::<Vec<_>>());
        repos.sort_by_key(|r| had.iter().position(|h| h.same(&r.session.repo)).unwrap_or(had.len()));
        self.home.row.settle();
        // The pages kept are under numbers that others may have now.
        self.reading.trunks.clear();
        self.repos.0 = repos;
        self.home.coming = Default::default();
        self.place_is_back();
    }

    /// Another connection brings repositories of its own, so what is listed is chosen anew, as at a start.
    pub(super) fn connected(&mut self, connections: Vec<Connection>) {
        let ids = |all: &[Connection]| all.iter().map(Connection::id).collect::<Vec<_>>();
        if ids(&connections) != ids(&self.nav.connections) {
            self.home.listed = Listed::default();
        }
        self.nav.connections = connections;
    }

    pub(super) fn rank_top(&mut self, cx: &mut Context<Self>) {
        let scope = self.nav.connection_scope.clone();
        let mut top = self.list_of(None);
        if scope.is_some() {
            top = self.list_of(scope.as_ref());
        }
        self.home.top = self.in_order(top);
        let refs = self.repo_refs(&self.home.top);
        let names: Vec<String> = refs.iter().map(RepoRef::full_name).collect();
        tracing::info!(target: "murdock::ui", top = ?names, "top repositories");
        // Once there is an order, one that comes in is last in it, and is so after a restart.
        if !self.home.order.named().is_empty() {
            self.keep_order(&self.repo_refs(&self.listed()), cx);
        }
    }

    fn list_of(&mut self, scope: Option<&ConnectionScope>) -> Vec<usize> {
        let (opened, removed) = (crate::recent::opened(), crate::recent::removed());
        let listed = self.home.listed.of(scope).clone();
        let within: Vec<usize> = (0..self.repos.len()).filter(|&ix| self.repos.in_scope(ix, scope)).collect();
        let candidates: Vec<Candidate> = within
            .iter()
            .map(|&ix| {
                let session = &self.repos[ix].session;
                let when = |all: &[(RepoRef, SystemTime)]| {
                    all.iter().find(|(r, _)| r.same(&session.repo)).map(|(_, at)| *at)
                };
                let at = session.worked_at().max(when(&opened));
                Candidate {
                    listed: self.nav.place.has(ix)
                        || listed.iter().any(|r| r.same(&session.repo))
                        || self.home.listed.has(&session.repo),
                    starred: self.home.is_favourite(&session.repo),
                    at,
                    removed: when(&removed).is_some_and(|gone| at.is_none_or(|at| at <= gone)),
                }
            })
            .collect();
        let found: Vec<usize> = pick(&candidates, TOP).into_iter().map(|i| within[i]).collect();
        let refs = self.repo_refs(&found);
        *self.home.listed.of(scope) = refs;
        found
    }

    /// Names all of them in the order, as they stand, and writes it if that says anything new.
    fn keep_order(&mut self, shown: &[RepoRef], cx: &mut Context<Self>) {
        let mut order = self.home.order.clone();
        order.keep(shown);
        if order == self.home.order {
            return;
        }
        self.home.order = order.clone();
        let write = self.home.write_order(move |o| o.keep(order.named()));
        self.save(write, cx, |this, wrote, _| match wrote {
            Ok(order) => this.order_is_kept(order),
            Err(e) => {
                tracing::warn!(target: "murdock::ui", "the order of the repositories is not saved: {e:#}")
            }
        });
    }

    /// The file has it so. What was moved since goes on to the file, and stands here already.
    fn order_is_kept(&mut self, order: Order) {
        self.prefs.ui.order = order.clone();
        if !self.saves.is_busy() {
            self.home.order = order;
        }
    }

    /// One that was not listed is chosen: it is listed from here on, last in its connection.
    pub(super) fn join(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(repo) = self.repos.get(ix).map(|r| r.session.repo.clone()) else { return };
        if !self.home.listed.has(&repo) {
            let mut listed = self.repo_refs(&self.listed());
            listed.push(repo.clone());
            self.home.listed.came.push(repo.clone());
            self.home.listed.welcome(&repo);
            self.keep_order(&listed, cx);
        }
    }

    /// A drag let the one at `mv.from` of `group` go at `mv.to`.
    pub(super) fn put_in_order(&mut self, group: &[RepoRef], mv: Move, cx: &mut Context<Self>) {
        let Some(repo) = group.get(mv.from) else { return };
        let listed = self.repo_refs(&self.listed());
        tracing::info!(target: "murdock::ui", repo = %repo.full_name(), to = mv.to, "repository put in order");
        self.home.listed.settle(repo);
        let group = group.to_vec();
        let put = move |order: &mut Order| {
            order.keep(&listed);
            order.put(&group, mv.from, mv.to);
        };
        put(&mut self.home.order);
        self.home.top = self.in_order(self.home.top.clone());
        let write = self.home.write_order(put);
        self.save_list(write, cx, |this, wrote, _| {
            match wrote {
                Ok(order) => this.order_is_kept(order),
                Err(e) => this.fail(format!("saving the order of your repositories failed: {e:#}")),
            }
            this.home.top = this.in_order(this.home.top.clone());
        });
        crate::frames::notify(cx);
    }

    pub(super) fn rerank(&mut self, cx: &mut Context<Self>) {
        self.rank_top(cx);
        self.read_new(cx);
        self.rebuild_list();
        crate::frames::notify(cx);
    }

    /// Reads those that are listed and were not read yet.
    pub(super) fn read_new(&mut self, cx: &mut Context<Self>) {
        for ix in self.home.top.clone() {
            if self.repos[ix].read.untouched() {
                self.reload_repo(ix, cx);
            }
        }
        self.ask_pictures(cx);
    }

    pub(super) fn remove_from_top(&mut self, repo: RepoRef, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", repo = %repo.full_name(), "removed from top");
        self.keep_order(&self.repo_refs(&self.listed()), cx);
        crate::recent::remove(&repo);
        self.home.listed.leave(&repo);
        self.leave_place(&repo);
        self.rank_top(cx);
        self.show_what_was_read(cx);
        self.rebuild_list();
        self.read_chosen(cx);
        crate::frames::notify(cx);
    }

    pub(crate) fn hide_repo(&mut self, repo: RepoRef, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", repo = %repo.full_name(), "repository hidden");
        self.keep_order(&self.repo_refs(&self.listed()), cx);
        let of = repo.clone();
        self.save(
            move || Config::hide_repo(&of),
            cx,
            move |this, wrote, cx| match wrote {
                Ok(_) => {
                    for stars in [&mut this.home.favourites, &mut this.prefs.ui.favourites] {
                        murdock_core::config::star(stars, &repo, false);
                    }
                    this.home.listed.leave(&repo);
                    this.leave_place(&repo);
                    this.after_pick(cx);
                    let name = &repo.repo;
                    let said = notice::Said {
                        title: format!("Hidden {name}"),
                        detail: Some("Settings › Repositories shows it again".into()),
                    };
                    this.notices.tell(notice::Tone::Info, &format!("hidden {name}"), said, None, None);
                }
                Err(e) => this.fail(format!("hiding {} failed: {e:#}", repo.full_name())),
            },
        );
    }

    /// Bind `repo` to the connection `id`, which the person chose among those that could read it.
    pub(crate) fn read_through(&mut self, repo: RepoRef, id: &str, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", repo = %repo.full_name(), id, "repository read through");
        let (of, id, through) = (repo.clone(), id.to_string(), Some(id.to_string()));
        let write = move || {
            let entry = Config::load()?.picked(&of).cloned().unwrap_or_else(|| PickedRepo::of(of));
            Config::pick_repo(&PickedRepo { connection: through, ..entry })
        };
        self.save(write, cx, move |this, wrote, cx| match wrote {
            Ok(_) => {
                this.answer(format!("reading {} through {id}", repo.full_name()));
                this.after_pick(cx);
            }
            Err(e) => this.fail(format!("choosing {id} for {} failed: {e:#}", repo.full_name())),
        });
    }

    pub(crate) fn show_repo(&mut self, repo: RepoRef, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", repo = %repo.full_name(), "repository shown");
        let of = repo.clone();
        self.save(
            move || Config::show_repo(&of),
            cx,
            move |this, wrote, cx| match wrote {
                Ok(_) => {
                    crate::recent::touch(&repo);
                    this.home.listed.welcome(&repo);
                    this.after_pick(cx);
                }
                Err(e) => this.fail(format!("showing {} failed: {e:#}", repo.full_name())),
            },
        );
    }

    pub(super) fn toggle_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_menu(false, window, cx)
    }

    pub(super) fn toggle_menu(&mut self, end: bool, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.home.more.get().map(|menu| menu.end);
        self.shut_picker(cx);
        if was == Some(end) {
            return;
        }
        tracing::info!(target: "murdock::ui", "repository picker");
        let input =
            cx.new(|cx| TextField::new("Find a repository", cx).single_line().bare().submit_on_enter());
        let events = cx.subscribe(&input, |this, input, ev: &InputEvent, cx| {
            let InputEvent::Changed = ev else { return };
            let query = input.read(cx).text(cx);
            if !query.trim().is_empty()
                && this.catalog.directory.is_empty()
                && !this.catalog.directory_loading
            {
                this.load_directory(cx);
            }
            if let Some(menu) = this.home.more.menu() {
                menu.wrote(!query.is_empty());
            }
            if let Some(more) = this.home.more.get_mut() {
                more.query = query;
            }
            crate::frames::notify(cx);
        });
        let field = input.read(cx).focus_handle.clone();
        window.focus(&field, cx);
        let listed = self.repo_refs(&self.home.top);
        let more = More { input, _events: events, query: String::new(), end, listed };
        let picks = self.picker_picks(&more, cx);
        let spot = if end { &self.home.end } else { &self.home.picker };
        let at = |this: &Main, ix: usize, cx: &gpui::App| {
            this.home.more.get().and_then(|more| this.picker_picks(more, cx).into_iter().nth(ix))
        };
        let takes = move_to(cx, move |this: &mut Main, ix: usize, window, cx| {
            if let Some(pick) = at(this, ix, cx) {
                this.take_pick(pick, window, cx);
            }
        });
        let ticks = move_to(cx, move |this: &mut Main, ix: usize, window, cx| {
            if let Some(pick) = at(this, ix, cx) {
                this.tick_pick(pick, window, cx);
            }
        });
        let menu = Menu::open(Place::By(spot.clone()), window, cx, takes)
            .searched(field)
            .also(ticks)
            .starts_at(picks.iter().position(|p| p.is_current(self)));
        menu.lists(picks.iter().map(Pick::item).collect());
        self.home.more.open(menu, more, cx);
        crate::frames::notify(cx);
    }

    pub(super) fn shut_picker(&mut self, cx: &mut Context<Self>) {
        if self.home.more.shut(cx) {
            crate::frames::notify(cx);
        }
    }

    pub(super) fn dropdown_open(&self) -> bool {
        self.home.more.is_up()
            || self.history.running_open.is_up()
            || self.onboarding.as_ref().is_some_and(|o| o.picking.place.is_up())
            || self.nav.stack.menu.is_up()
            || self.nav.commits.menu.is_up()
    }

    pub(super) fn shut_dropdowns(&mut self, cx: &mut Context<Self>) {
        self.shut_picker(cx);
        let place = self.onboarding.as_mut().is_some_and(|o| o.picking.place.shut(cx));
        if place
            | self.history.running_open.shut(cx)
            | self.nav.stack.menu.shut(cx)
            | self.nav.commits.menu.shut(cx)
        {
            crate::frames::notify(cx);
        }
    }

    pub(super) fn picker_matches(&self, more: &More) -> Vec<super::selector::Repository> {
        let query = Query::new(&more.query);
        let mut all: Vec<_> = self
            .repositories_in(None)
            .into_iter()
            .map(|r| {
                let group = match r.session {
                    Some(_) if more.lists(&r.repo) => 0,
                    Some(_) => 1,
                    None => 2,
                };
                (group, r.repo.full_name(), r)
            })
            .collect();
        all.sort_by_key(|(group, ..)| *group);
        let found = rank(&query, &all, all.len(), |reader, (group, name, _)| {
            Some(reader.fit(&[Field::Path(name)])?.after(*group))
        });
        found.into_iter().map(|(ix, _)| all[ix].2.clone()).collect()
    }

    pub(super) fn pick_more(
        &mut self,
        session: Option<usize>,
        directory: Option<(String, RepoSummary)>,
        cx: &mut Context<Self>,
    ) {
        self.home.more.shut(cx);
        if let (None, Some((connection, _)), Some(scope)) = (session, &directory, &self.nav.connection_scope)
            && *scope != ConnectionScope::Connection(connection.clone())
        {
            self.scope_to(None, cx);
        }
        if let Some(ix) = session {
            self.set_place(selector::Place::repo(ix), cx);
        } else if let Some((connection, summary)) = directory {
            self.open_directory_repo(connection, summary, cx);
        }
    }
}

impl super::state::Home {
    #[cfg(not(test))]
    fn write_order(
        &self,
        edit: impl FnOnce(&mut Order) + Send + 'static,
    ) -> impl FnOnce() -> anyhow::Result<Order> + Send + 'static {
        move || Config::edit_order(edit)
    }

    /// A test has no home, and names the file it writes.
    #[cfg(test)]
    fn write_order(
        &self,
        edit: impl FnOnce(&mut Order) + Send + 'static,
    ) -> impl FnOnce() -> anyhow::Result<Order> + Send + 'static {
        let file = self.row.config.clone();
        move || {
            let file = file.ok_or_else(|| anyhow::anyhow!("no file to write"))?;
            murdock_core::config::edit_order_in(&file, edit)
        }
    }

    pub(super) fn in_top(&self, ix: usize) -> bool {
        self.top.contains(&ix)
    }

    pub(super) fn searching_repositories(&self) -> bool {
        self.more.get().is_some_and(|m| !m.query.trim().is_empty())
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    fn at(secs: u64) -> Option<SystemTime> {
        Some(UNIX_EPOCH + Duration::from_secs(secs))
    }

    fn c(starred: bool, at: Option<SystemTime>) -> Candidate {
        Candidate { listed: false, starred, at, removed: false }
    }

    #[test]
    fn a_removed_one_stays_out_unless_starred() {
        let gone = Candidate { removed: true, ..c(false, at(9)) };
        let kept = Candidate { removed: true, ..c(true, None) };
        let all = [gone, c(false, at(1)), kept];
        assert_eq!(pick(&all, 7), vec![2, 1]);
    }

    #[test]
    fn the_newest_make_the_top() {
        let all = [c(false, at(1)), c(false, at(5)), c(false, None), c(false, at(3))];
        assert_eq!(pick(&all, 2), vec![1, 3]);
    }

    #[test]
    fn stars_lead_and_are_never_cut() {
        let all = [c(false, at(9)), c(true, None), c(true, at(1)), c(true, None)];
        assert_eq!(pick(&all, 2), vec![2, 1, 3], "three stars outnumber a top of two");
        assert_eq!(pick(&all, 4), vec![2, 1, 3, 0]);
    }

    #[test]
    fn what_is_listed_stays_however_long_ago_it_was_used() {
        let old = Candidate { listed: true, ..c(false, at(1)) };
        let all = [c(false, at(9)), old, c(true, None), old, c(false, at(5))];
        assert_eq!(pick(&all, 2), vec![2, 1, 3]);
        assert_eq!(pick(&all, 4), vec![2, 1, 3, 0]);
    }

    #[test]
    fn untouched_ones_fill_what_is_left_in_the_order_given() {
        let all = [c(false, None), c(false, at(2)), c(false, None), c(false, None)];
        assert_eq!(pick(&all, 3), vec![1, 0, 2]);
        assert_eq!(pick(&all[..2], 7), vec![1, 0], "fewer than the top is all of them");
    }
}
