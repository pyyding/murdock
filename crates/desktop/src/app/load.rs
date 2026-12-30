use super::{
    Load, Main, OrGone, PLACEHOLDER_DEADLINE, Pane, Read, Reading, Repo, Resume,
    list::Row,
    reload::Parts,
    tabs::{ChangeKey, DetailKey, Warm},
    toasts::ToastAct,
};
use crate::off::Off;
use crate::{
    change::{Ask, Change},
    session::{Session, discover},
};
use gpui::{Context, Task};
use murdock_core::intel::ready::Pace;
use murdock_core::{
    config::Config,
    flow::Report,
    forge::{ErrorKind, directory},
    git::{Git, RepoStamp},
    notice,
    stack::{BranchInfo, BranchStatus, Hop, trunk_ahead},
    trace::{Flow, Outcome, timed},
};
use std::{sync::Arc, time::Duration};

use super::guess::Landing;
use super::list::{all_clear, mixed, rows_of, suggested};
use murdock_core::forge::{ProviderKind, expiry};
use murdock_core::git::same_commit;
use murdock_core::link::By;
use murdock_core::review::kinds::{self, Kind};

enum Stale {
    /// A person asked for all of it again.
    All,
    /// The same of one pull request.
    Pr(usize, u64),
    /// The same of one repository.
    Rows(usize),
    Repo(usize),
}

pub(super) const LOCAL_LENIENT: Duration = Duration::from_secs(10 * 60);

pub(super) const HOME_FIRST: usize = 3;
pub(super) const HOME_LATER_TIMES: u32 = 4;

pub(super) const WATCH_EVERY: Duration = Duration::from_secs(2);

pub(super) const THEMES_EVERY: Duration = Duration::from_millis(250);
pub(super) const LINK_EVERY: Duration = Duration::from_millis(200);

pub(super) const OUTSIDE_EVERY: Duration = Duration::from_secs(5);

/// How long the rows of a refresh wait for origin once the host has answered, where there are rows to look at.
const ORIGIN_WAITED: Duration = Duration::from_secs(1);

pub(super) const FOCUS_STALE: Duration = Duration::from_secs(30);

pub(super) const FOCUS_STALE_HOME: Duration = Duration::from_secs(2 * 60);

pub(super) const FOCUS_GAP: Duration = Duration::from_secs(60);

pub(super) const IDLE_STALE: Duration = Duration::from_secs(5 * 60);

/// After the last command of a burst, with nobody at the window, and between two reads of what they wrote.
const WRITTEN_SETTLES: Duration = Duration::from_secs(2);
const WRITTEN_EVERY: Duration = Duration::from_secs(30);

pub(super) const AWAY_AFTER: Duration = Duration::from_secs(10 * 60);

fn idle_due(active: bool, since_input: Duration) -> bool {
    active && since_input < AWAY_AFTER
}

fn focus_stale(in_view: usize) -> Duration {
    if in_view > 1 { FOCUS_STALE_HOME } else { FOCUS_STALE }
}

fn older_than(settled: Option<std::time::Instant>, now: std::time::Instant, window: Duration) -> bool {
    settled.is_some_and(|t| now.saturating_duration_since(t) >= window)
}

#[derive(Debug, Default)]
pub(super) struct OutsideWatch {
    last: Option<std::time::Instant>,
    lenient: Option<Duration>,
    own_until: Option<std::time::Instant>,
    /// Where its branches were when its rows were read (`Session::tips`).
    tips: Option<u64>,
    /// It changed while nobody was there, and the host was not asked.
    missed: bool,
    /// The read of what commands wrote with nobody there, and since when it is waited for.
    written: Option<(std::time::Instant, Task<()>)>,
    /// Held by a read of the rows with nobody there.
    following: std::sync::Weak<()>,
}

pub(super) const PRESSED: Duration = Duration::from_secs(60);

const OWN_FOR: Duration = Duration::from_secs(3);

impl OutsideWatch {
    pub(super) fn own_read(&mut self) {
        self.own_until = Some(std::time::Instant::now() + OWN_FOR);
    }

    fn own(&self, now: std::time::Instant) -> bool {
        self.own_until.is_some_and(|t| now < t)
    }

    pub(super) fn due(&self, now: std::time::Instant) -> bool {
        self.last.is_none_or(|t| now.saturating_duration_since(t) >= OUTSIDE_EVERY)
    }

    pub(super) fn fired(&mut self, now: std::time::Instant) {
        self.last = Some(now);
    }

    /// As it is once the pauses after a read and a fetch of its own are over.
    #[cfg(test)]
    pub(super) fn rested(&mut self) {
        (self.last, self.own_until) = (None, None);
    }

    pub(super) fn take_lenient(&mut self) -> Option<Duration> {
        self.lenient.take()
    }
}

/// What was read of a repository's folder beside its rows.
#[derive(Default)]
pub(super) struct Beside {
    stamp: Option<RepoStamp>,
    tips: Option<u64>,
    /// Comments of mine not sent yet, by pull request.
    unsent: std::collections::HashMap<u64, usize>,
}

/// All that one read of a repository brings to its rows.
pub(super) struct Rows {
    at: Beside,
    list: Result<(Vec<BranchInfo>, crate::session::Down), (String, ErrorKind)>,
    branch: Option<anyhow::Result<(BranchStatus, crate::session::Down)>>,
    hop: Option<Hop>,
}

#[cfg(test)]
impl Rows {
    pub(super) fn of(list: Result<Vec<BranchInfo>, (String, ErrorKind)>) -> Self {
        Rows { at: Beside::default(), list: list.map(|l| (l, None)), branch: None, hop: None }
    }

    /// Its branches, as git knows them, while the host does not answer.
    pub(super) fn of_git_alone(kind: ErrorKind) -> Self {
        let down = crate::session::HostDown { said: "no answer".into(), kind, read_at: None };
        Rows { list: Ok((Vec::new(), Some(down))), ..Rows::of(Ok(Vec::new())) }
    }
}

type RepoRead = (usize, Option<std::time::Instant>, Rows);

/// `origin`: how long it is waited for, where it is asked too.
pub(super) fn read_rows(session: &Arc<Session>, since: std::time::Instant, origin: Option<Duration>) -> Rows {
    let name = session.repo.full_name();
    let mut flow = Flow::start("list", &name);
    if let Some(patience) = origin {
        session.catch_up(since, patience);
    }
    let mut at = Beside {
        stamp: session.repo_stamp(),
        tips: None,
        unsent: session.pending().map(|lib| lib.waiting()).unwrap_or_default(),
    };
    let refs = session.git.as_ref().map(|_| session.refs());
    let record = session.record_tip();
    let list = timed(format!("branch_states {name}"), || match &refs {
        Some(Ok(refs)) => session.branch_states_over(Some(refs)),
        Some(Err(e)) => Err(anyhow::anyhow!("{e:#}")),
        None => session.branch_states_over(None),
    })
    .map_err(|e| (format!("{e:#}"), ErrorKind::of(&e)));
    let hop = session.hop();
    at.tips = refs.as_ref().and_then(|r| session.tips_over(r.as_ref().ok()?, record));
    let branch =
        refs.map(|refs| timed(format!("branch_status {name}"), || session.branch_status_over(&refs?)));
    flow.set_steps(list.as_ref().map(|(l, _)| l.len()).unwrap_or(0), 0);
    flow.end(if list.is_ok() { Outcome::Ok } else { Outcome::Failed });
    Rows { at, list, branch, hop }
}

/// The rows as git has them now, with what the host last said.
pub(super) struct HereRows {
    rows: Vec<BranchInfo>,
    branch: BranchStatus,
    hop: Option<Hop>,
    tips: Option<u64>,
}

/// Asks the host nothing.
pub(super) fn here_rows(session: &Session) -> anyhow::Result<HereRows> {
    let tips = session.tips();
    let (rows, branch) = session.rows_unasked()?;
    Ok(HereRows { rows, branch, hop: session.hop(), tips })
}

impl super::Repo {
    pub(super) fn lay_here(&mut self, HereRows { rows, branch, hop, tips }: HereRows, whole: bool) {
        self.read.hold(Load::Ready(rows));
        self.outside.tips = tips;
        // After one that failed the watch finds what moved, and the host is asked what it knows of it.
        if whole {
            self.outside.own_read();
        }
        (self.branch, self.hop) = (Some(Arc::new(branch)), hop);
    }

    /// A page fetched, or a write of this window noted what it did, and moved nothing that the rows go by.
    fn took_own_fetch(
        &mut self,
        stamp: &Option<RepoStamp>,
        tips: Option<u64>,
        now: std::time::Instant,
    ) -> bool {
        let moved = tips.zip(self.outside.tips).is_some_and(|(now, then)| now != then);
        let own = self.outside.own(now) && !moved && self.read.stamp.is_some() && *stamp != self.read.stamp;
        // One that is on its way goes by the stamp it began with.
        if own && !self.read.reading() {
            self.read.stamp = stamp.clone();
        }
        own
    }
}

impl super::state::Notices {
    pub(super) fn shown_expired(&self) -> Vec<expiry::Expired> {
        expiry::all().into_iter().filter(|e| !self.hid_expired.contains(&e.connection)).collect()
    }
}

impl Main {
    pub(super) fn load_checkouts(&mut self, cx: &mut Context<Self>) {
        let Ok(cfg) = Config::load() else { return };
        let Some(settings) = &mut self.settings else { return };
        settings.picker.read_picked(&cfg);
        settings.picker.reading = Some(cx.spawn(async move |this, cx| {
            let (checkouts, origins) = cx
                .background_executor()
                .off(move || {
                    let local = cfg.repos.iter().filter(|p| p.repo.is_local());
                    let origins = local.filter_map(|p| {
                        let path = p.cloned_at()?;
                        let url = Git::open(&path).ok()?.origin_url().ok()??;
                        Some((path, url))
                    });
                    (discover(&cfg), origins.collect())
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(settings) = &mut this.settings else { return };
                settings.picker.checkouts = checkouts;
                settings.picker.origins = origins;
                crate::frames::notify(cx);
            })
            .or_gone();
        }));
        crate::frames::notify(cx);
    }

    pub(super) fn load_directory(&mut self, cx: &mut Context<Self>) {
        let cfg = match Config::load() {
            Ok(c) => c,
            Err(e) => {
                self.catalog.directory_error = Some(format!("{e:#}"));
                crate::frames::notify(cx);
                return;
            }
        };
        self.nav.connections = cfg.connections();
        self.catalog.directory_loading = true;
        self.catalog.directory_error = None;
        crate::frames::notify(cx);
        self.catalog.directory_task = Some(cx.spawn(async move |this, cx| {
            let catalog = cx
                .background_executor()
                .off(move || {
                    let checkouts = discover(&cfg);
                    directory::catalog(&cfg, &checkouts)
                })
                .await;
            this.update(cx, |this, cx| {
                tracing::info!(target: "murdock::ui", repositories = catalog.workspaces.iter().map(|w| w.repos.len()).sum::<usize>(), workspaces = catalog.workspaces.len(), errors = catalog.errors.len(), "repository directory loaded");
                this.catalog.directory_loading = false;
                this.catalog.directory_error = (!catalog.errors.is_empty()).then(|| catalog.errors.join("; "));
                if catalog.errors.is_empty() {
                    this.catalog.directory.clear();
                }
                for group in catalog.workspaces {
                    if let Some(old) = this
                        .catalog.directory
                        .iter_mut()
                        .find(|w| w.connection == group.connection && w.workspace == group.workspace)
                    {
                        *old = group;
                    } else {
                        this.catalog.directory.push(group);
                    }
                }
                this.rebuild_list();
                crate::frames::notify(cx);
            })
            .or_gone();
        }));
    }

    pub(super) fn after_pick(&mut self, cx: &mut Context<Self>) {
        self.after_picking(None, cx);
    }

    pub(super) fn after_picking(
        &mut self,
        added: Option<murdock_core::config::RepoRef>,
        cx: &mut Context<Self>,
    ) {
        added.iter().for_each(|repo| self.home.listed.welcome(repo));
        self.reconnect(cx, |this, reason, cx| {
            let added = added.filter(|a| this.repos.iter().any(|r| r.session.repo.same(a)));
            if let Some(settings) = &mut this.settings {
                settings.config_changed();
                settings.reason = reason.map(Into::into);
                settings.added = added.or(settings.added.take());
            }
            if let Some((repo, id)) = this.links.pending_open.clone()
                && let Some(ix) = this.repos.iter().position(|r| r.session.repo.same(&repo))
            {
                this.links.pending_open = None;
                this.drop_settings();
                this.open_pr(ix, id, cx);
            }
        });
    }

    fn stale(&mut self, what: Stale) {
        match what {
            Stale::All => {
                for r in self.repos.iter() {
                    r.session.asked_anew(None);
                }
                self.reading.drop_all_kept();
            }
            Stale::Pr(repo, id) => {
                if let Some(session) = self.repos.session(repo) {
                    session.asked_anew(Some(id));
                }
                self.reading.drop_kept(|k| k.repo() == repo);
            }
            Stale::Rows(repo) => {
                if let Some(session) = self.repos.session(repo) {
                    session.asked_anew(None);
                }
                self.reading.drop_kept(|k| k.repo() == repo);
            }
            Stale::Repo(repo) => {
                if let Some(session) = self.repos.session(repo) {
                    session.forge.invalidate_cache();
                }
                self.reading.drop_kept(|k| k.repo() == repo);
            }
        }
    }

    /// One repository, whatever was read of it before.
    pub(super) fn read_repo_again(&mut self, repo: usize, cx: &mut Context<Self>) {
        self.stale(Stale::Repo(repo));
        self.reload_repo(repo, cx);
        self.rebuild_list();
        crate::frames::notify(cx);
    }

    /// The page in front, with the rows of its own repository, which its stack and its Pull are read from. The list
    /// where no page is.
    pub(super) fn refresh_front(&mut self, cx: &mut Context<Self>) {
        self.refreshed = Some(std::time::Instant::now());
        self.shows_reload(cx);
        let all = self.front_parts();
        let (is_list, rows) = (all.page.is_none(), all.rows.len());
        let mut now = self.owes(all);
        if is_list && now.rows.len() == rows {
            now.rows.clear();
            self.refresh_rows(cx);
        }
        self.read_parts(now, cx);
    }

    pub(super) fn read_parts(&mut self, parts: Parts, cx: &mut Context<Self>) {
        if parts.directory {
            self.load_directory(cx);
        }
        let (page, front) = (parts.page.as_ref().map(DetailKey::repo), self.reading.detail_repo());
        if let Some(key) = parts.page {
            match key.change() {
                ChangeKey::Pr { id, .. } => self.stale(Stale::Pr(key.repo(), id)),
                _ => self.stale(Stale::Repo(key.repo())),
            }
            if self.reading.detail_key.as_ref() == Some(&key) {
                self.reload_detail(cx);
            } else {
                // Once somebody is back on it.
                self.read_pages(&[key], false, cx);
            }
        }
        for ix in parts.rows {
            // Those of a page are caught up with, which leaves what else is kept of its repository.
            if front != Some(ix) {
                self.stale(Stale::Rows(ix));
            } else if page != Some(ix)
                && let Some(session) = self.repos.session(ix)
            {
                session.forge.forget_list();
            }
            self.load_repos(Some(ix), true, true, cx);
        }
        if parts.query && self.home.list_filter.host_view() {
            self.query_host(cx);
        }
        if parts.query && self.home.list_filter.branches_view() {
            self.query_branches(cx);
        }
    }

    /// The page in front, and every repository of the list: what could not be read before is asked for again.
    pub(super) fn refresh_front_and_list(&mut self, cx: &mut Context<Self>) {
        let page = self.reading.detail.is_some();
        self.refresh_front(cx);
        if page {
            self.reload_list(cx);
        }
    }

    /// The list, with nothing that says so.
    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh_rows(cx);
        let (query, directory) = (true, self.home.searching_repositories());
        self.read_parts(Parts { query, directory, ..Parts::default() }, cx);
    }

    fn refresh_rows(&mut self, cx: &mut Context<Self>) {
        self.rank_top(cx);
        self.ask_pictures(cx);
        self.stale(Stale::All);
        self.reload_list(cx);
    }

    pub(super) fn after_write(&mut self, repo: usize, host: bool, cx: &mut Context<Self>) {
        if host {
            self.stale(Stale::Repo(repo));
        }
        self.settle_undos(repo, cx);
        self.load_repos(Some(repo), true, false, cx);
        if self.home.list_filter.branches_view() {
            self.query_branches(cx);
        }
    }

    pub(super) fn tell_expired(&mut self) {
        let expired = expiry::all();
        self.notices.told_expired.retain(|id| expired.iter().any(|e| e.connection == *id));
        self.notices.hid_expired.retain(|id| expired.iter().any(|e| e.connection == *id));
        for e in expired {
            let id = e.connection.clone();
            if !self.notices.told_expired.insert(id.clone()) {
                continue;
            }
            tracing::info!(target: "murdock::ui", "{id}: token expired: {}", e.said);
            if self.list_tells_token(&id) {
                continue;
            }
            self.record(format!("{}: {}", e.says(), e.said).into(), true);
            self.carry_on(Resume::Token(id.clone()));
            let said = notice::Said {
                title: e.says(),
                detail: Some("Nothing is asked of the host with it until then".into()),
            };
            self.notices.tell(
                notice::Tone::Error,
                &e.to_string(),
                said,
                None,
                Some(ToastAct::Resume(Resume::Token(id))),
            );
        }
    }

    pub(crate) fn retry_connection(&mut self, id: &str, cx: &mut Context<Self>) {
        let conn = murdock_core::config::Config::load()
            .ok()
            .and_then(|c| c.connections().iter().find(|c| c.id() == id).cloned());
        let tracker = conn.as_ref().map(murdock_core::tracker::latch_of);
        let lifted = expiry::clear(id) | tracker.as_deref().is_some_and(expiry::clear);
        tracing::info!(target: "murdock::ui", lifted, "try {id} token again");
        self.notices.told_expired.remove(id);
        if let Some(t) = &tracker {
            self.notices.told_expired.remove(t);
        }
        self.note(format!("asking {id} again with its saved token"));
        if let Some(settings) = &mut self.settings {
            settings.reason = None;
            settings.details = false;
        }
        self.ask_again(cx);
        crate::frames::notify(cx);
    }

    pub(super) fn ask_again(&mut self, cx: &mut Context<Self>) {
        for ix in 0..self.repos.len() {
            if self.repos[ix].offline.is_some() {
                self.stale(Stale::Repo(ix));
            }
        }
        self.refresh_front_and_list(cx);
    }

    pub(super) fn reload_list(&mut self, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "refresh");
        self.catch_up_languages(Pace::WhenDue, cx);
        if self.repos.is_empty() {
            self.reconnect(cx, |this, reason, _| {
                if let (Some(reason), Some(settings)) = (reason, &mut this.settings) {
                    settings.reason = Some(reason.into());
                }
            });
            return;
        }
        if !matches!(self.home.rows(), Load::Ready(_)) {
            self.home.list.hold(Load::Loading);
        }
        if !self.home.over {
            self.list_opened_again();
        }
        crate::frames::notify(cx);
        let since = std::time::Instant::now();
        self.load(cx);
        for ix in self.home.top.clone() {
            let repo = &mut self.repos[ix];
            if repo.tidying || repo.session.git.is_none() || repo.session.local_only() {
                continue;
            }
            repo.tidying = true;
            let session = repo.session.clone();
            let (name, asked) = (session.repo.full_name(), session.clone());
            cx.spawn(async move |this, cx| {
                let tidied = cx
                    .background_executor()
                    .off(move || Flow::run_judged("tidy", &name, || session.tidy(since), Report::outcome))
                    .await;
                this.update(cx, |this, cx| {
                    // Its number may be another's by now.
                    let Some(ix) = this.repos.iter().position(|r| Arc::ptr_eq(&r.session, &asked)) else {
                        if let Some(told) = tidied.ok().map(|r| r.told()).filter(|told| !told.is_empty()) {
                            this.note(told);
                            crate::frames::notify(cx);
                        }
                        return;
                    };
                    this.repos[ix].tidying = false;
                    match tidied {
                        Ok(report) if report.is_nothing() => this.offer_deeds(ix, &report.asks, true, cx),
                        Ok(report) => {
                            this.offer_deeds(ix, &report.asks, true, cx);
                            let told = report.told();
                            if report.is_partial() && !this.host_is_away(ix) {
                                this.warn(format!("Tidying up: {told}"), None);
                            } else if !told.is_empty() {
                                this.note(told);
                            }
                            this.reload_repo(ix, cx);
                        }
                        Err(e) => {
                            this.running.untidied.push((
                                ix,
                                format!("tidy failed: {e:#}"),
                                ErrorKind::of(&e),
                            ));
                            this.tell_untidied();
                            crate::frames::notify(cx);
                        }
                    }
                })
                .or_gone();
            })
            .detach();
        }
    }

    pub(crate) fn rebuild_list(&mut self) {
        if let Some(palette) = &mut self.window.palette {
            palette.list_changed();
        }
        self.show_what_came();
        let now = std::time::Instant::now();
        for ix in 0..self.repos.len() {
            if self.cards.guesses.any_in(ix) {
                self.catch_up_guesses(ix, now);
            }
        }
        self.draw_prs();
        self.draw_host_rows();
        self.refresh_stats();
        let trunks: Vec<(usize, BranchInfo)> = self
            .repos
            .iter()
            .enumerate()
            .filter_map(|(ix, r)| Some((ix, trunk_ahead(r.branch.as_ref()?)?)))
            .collect();
        let found = self.found();
        if let Some(super::selector::ConnectionScope::Connection(id)) = &self.nav.connection_scope
            && !self.nav.connections.iter().any(|c| c.id() == *id)
        {
            self.nav.connection_scope = None;
        }
        self.home.counts = (0..self.repos.len())
            .map(|ix| {
                let one: Vec<_> = found.iter().filter(|(r, _)| *r == ix).cloned().collect();
                rows_of(one, &trunks)
                    .iter()
                    .filter(|r| matches!(r, Row::Branch { .. } | Row::Stack { .. }))
                    .count()
            })
            .collect();
        let (of, chosen) = (self.queried_repos(), !self.nav.place.is_all());
        let late: Vec<Row> = match self.nav.place.one() {
            Some(_) => Vec::new(),
            None => {
                let says = |repo| Some(Row::Late { repo, says: self.late(repo, self.home.counts[repo])? });
                of.iter().filter_map(|repo| says(*repo)).collect()
            }
        };
        let shown: Vec<_> = found
            .into_iter()
            .filter(|(r, _)| {
                let count = self.home.counts.get(*r).copied().unwrap_or(0);
                of.contains(r)
                    && !late.iter().any(|l| l.repo() == Some(*r))
                    && (chosen || self.home.home_repos.include(&self.repos[*r].session.repo, count))
            })
            .collect();
        let mut rows = rows_of(shown, &trunks);
        match self.nav.place.one() {
            None => {
                rows = mixed(rows);
                rows.extend(late);
            }
            Some(ix) => {
                if self.repos.get(ix).is_some_and(|r| r.session.local_only()) && all_clear(&rows) {
                    rows.clear();
                }
            }
        }
        let left = |ix: &usize| chosen && self.repos.get(*ix).is_some_and(|r| r.session.in_flight_left() > 0);
        rows.extend(of.into_iter().filter(left).map(|repo| Row::MoreInFlight { repo }));
        let (rows, hidden) = {
            let (repos, answered) = (&self.repos, &self.offers.answered);
            let names: Vec<String> = repos.iter().map(|r| super::offer::key_of(&r.session.repo)).collect();
            suggested(rows, |repo, info| answered.leaves(&names[repo], info), self.offers.all_offers)
        };
        self.offers.offers_hidden = hidden;
        let mut rows = rows;
        for row in rows.iter_mut() {
            let wrong = row.repo().is_some_and(|ix| {
                self.repos.get(ix).is_some_and(|r| r.read.reading == Reading::OutdatedByWrite)
            });
            if wrong && !matches!(row, Row::Repo(_)) {
                *row = Row::Pending(super::groups::turn_of(row, &self.home.placed));
            }
        }
        let rows = self.repos.quiet_headers(rows);
        self.home.list.hold(Load::Ready(Arc::new(rows)));
        self.narrow_in_flight();
        self.draw_ways();
    }

    pub(super) fn more_in_flight(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(session) = self.repos.get(ix).map(|r| r.session.clone()) else { return };
        let asked = session.clone();
        tracing::info!(target: "murdock::ui", "show more in flight: {}", session.repo.full_name());
        cx.spawn(async move |this, cx| {
            let more = cx
                .background_executor()
                .off(move || {
                    let name = session.repo.full_name();
                    let mut flow = Flow::start("list more", &name);
                    let more = timed(format!("in_flight more {name}"), || session.more_in_flight());
                    flow.set_steps(more.as_ref().map(Vec::len).unwrap_or(0), 0);
                    flow.end(if more.is_ok() { Outcome::Ok } else { Outcome::Failed });
                    more
                })
                .await;
            this.update(cx, |this, cx| {
                match more {
                    Ok(more) => {
                        // Only into the repository that asked, wherever it is now.
                        let _ = this.land_unseen(
                            &asked,
                            more.iter().filter_map(|i| i.pr.as_ref()).map(Landing::Read),
                        );
                        if let Some(Load::Ready(infos)) = this
                            .repos
                            .get_mut(ix)
                            .filter(|r| Arc::ptr_eq(&r.session, &asked))
                            .map(|r| &mut r.read.state)
                        {
                            let more: Vec<_> = more
                                .into_iter()
                                .filter(|m| !infos.iter().any(|i| i.branch == m.branch))
                                .collect();
                            infos.extend(more);
                        }
                    }
                    Err(e) => this.fail_with("reading more branches", &e),
                }
                this.rebuild_list();
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn found(&self) -> Vec<(usize, Result<Vec<BranchInfo>, String>)> {
        self.repos
            .iter()
            .enumerate()
            .filter_map(|(ix, r)| match &r.read.state {
                Load::Ready(infos) => {
                    let mut infos = infos.clone();
                    self.cards.guesses.apply(r.facts.held(), ix, &mut infos);
                    Some((ix, Ok(infos)))
                }
                Load::Failed(e) => Some((ix, Err(e.clone()))),
                Load::Loading => None,
            })
            .collect()
    }

    pub(super) fn load(&mut self, cx: &mut Context<Self>) {
        self.ask_identity(cx);
        self.load_t3(cx);
        self.read_agent_line(cx);
        self.load_repos(None, false, true, cx)
    }

    pub(crate) fn load_t3(&mut self, cx: &mut Context<Self>) {
        let commons: Vec<std::path::PathBuf> = self
            .repos
            .iter()
            .filter_map(|r| r.session.common_dir().map(std::path::Path::to_path_buf))
            .collect();
        cx.spawn(async move |this, cx| {
            let threads = cx
                .background_executor()
                .off(move || {
                    let on = murdock_core::config::Config::load().map_or(true, |c| c.t3.enabled);
                    if on { murdock_core::t3::Threads::load(commons) } else { Default::default() }
                })
                .await;
            this.update(cx, |this, cx| {
                this.agents.t3 = Arc::new(threads);
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn reload_repo(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.load_repos(Some(ix), false, false, cx)
    }

    /// `asks`: origin is asked too, for what a teammate pushed.
    fn load_repos(&mut self, only: Option<usize>, force: bool, asks: bool, cx: &mut Context<Self>) {
        crate::boot::mark("list_read");
        if self.repos.is_empty() {
            self.rebuild_list();
            crate::frames::notify(cx);
            return;
        }
        let wanted: Vec<usize> = match only {
            Some(ix) if self.repos.get(ix).is_none() => return,
            Some(ix) if !force && self.repos[ix].read.reading() => return,
            Some(ix) => vec![ix],
            None => self.home.top.clone(),
        };
        let since = std::time::Instant::now();
        let waited = |r: &Repo| match r.read.state {
            Load::Ready(_) => ORIGIN_WAITED,
            _ => Duration::ZERO,
        };
        let sessions: Vec<_> = wanted
            .iter()
            .map(|&ix| {
                let repo = &mut self.repos[ix];
                let origin = asks.then(|| waited(repo));
                (ix, repo.session.clone(), repo.outside.take_lenient(), origin)
            })
            .collect();
        for &ix in &wanted {
            let repo = &mut self.repos[ix];
            let stamp = repo.session.repo_stamp();
            repo.read.start(stamp);
        }
        let starts: Vec<_> = wanted.iter().map(|&ix| self.repos[ix].read.last_begun).collect();
        self.home.list.start(None);
        let task = cx.spawn(async move |this, cx| {
            if let Some(cfg) = sessions.first().map(|(_, s, ..)| s.config.clone()) {
                let scanned: Vec<Arc<Session>> = sessions.iter().map(|(_, s, ..)| s.clone()).collect();
                cx.background_executor()
                    .off(move || {
                        let found = discover(&cfg);
                        for session in &scanned {
                            session.rescan(&found);
                        }
                    })
                    .await;
            }
            let (sent, arrived) = std::sync::mpsc::channel::<RepoRead>();
            let tasks: Vec<_> = sessions
                .into_iter()
                .zip(starts)
                .map(|((ix, session, lenient, origin), started)| {
                    let sent = sent.clone();
                    cx.background_executor().off(move || {
                        let read = move || {
                            let _ = sent.send((ix, started, read_rows(&session, since, origin)));
                        };
                        match lenient {
                            Some(within) => murdock_core::forge::cache::lenient(within, read),
                            None => read(),
                        }
                    })
                })
                .collect();
            let mut left = tasks.len();
            if left == 0 {
                // A connection without repositories: nothing is read, and the list says so.
                this.update(cx, |this, cx| this.settle_reads(Vec::new(), cx)).ok();
            }
            while left > 0 {
                cx.background_executor().timer(Duration::from_millis(15)).await;
                let landed: Vec<RepoRead> = arrived.try_iter().collect();
                if landed.is_empty() {
                    continue;
                }
                left = left.saturating_sub(landed.len());
                if this.update(cx, |this, cx| this.settle_reads(landed, cx)).is_err() {
                    return;
                }
            }
            drop(tasks);
        });

        match only {
            Some(ix) => self.repos[ix].read.task = Some(task),
            None => self.home.list.task = Some(task),
        }
    }

    pub(super) fn settle_reads(&mut self, results: Vec<RepoRead>, cx: &mut Context<Self>) {
        let this = self;
        let mut answered = true;
        let mut reached = false;
        for (ix, started, Rows { at, list, branch, hop }) in results {
            if this.repos.get(ix).is_none_or(|r| r.read.overtaken(started)) {
                continue;
            }
            if let Ok((infos, down)) = &list {
                if let Some(started) = started.filter(|_| down.is_none()) {
                    this.cards.guesses.read_from(ix, started);
                }
                this.refresh_stack_setup(ix, infos, cx);
                let session = this.repos[ix].session.clone();
                // Drawn once, at the end, for the whole batch.
                let _ =
                    this.land_unseen(&session, infos.iter().filter_map(|i| i.pr.as_ref()).map(Landing::Read));
                // The list read the refs again: where `origin/<branch>` moved, the pages say so.
                this.read_refs(ix, Vec::new(), cx);
                this.settle_undos(ix, cx);
                // A merge the host had not made when it was asked: how it went is read with the list.
                this.look_asked(ix, cx);
            }
            if let Err((e, _)) = &list {
                this.stack_setup_unread(ix, e);
            }
            let (mut list, down, failed) = match list {
                Ok((infos, down)) => (Load::Ready(infos), down, None),
                Err((e, kind)) => (Load::Failed(e), None, Some(kind)),
            };
            let mut offline = down;
            if let (Load::Failed(e), Some(kind)) = (&list, failed)
                && let Some(repo) = this.repos.get(ix)
                && !matches!(&repo.read.state, Load::Ready(_))
                && !matches!(&repo.read.state, Load::Failed(was) if was == e)
            {
                let name = repo.session.repo.full_name();
                let text = format!("reading {name} failed: {e}");
                if !this.coming_says(ix, &text, kind) && !this.connection_tells(ix, &text, kind, false) {
                    this.of_a_read(ix, |this| this.fail_kind(text, kind));
                }
            }
            if let (Load::Failed(e), Some(kind)) = (&list, failed)
                && let Some(repo) = this.repos.get_mut(ix)
                && matches!(repo.read.state, Load::Ready(_))
            {
                let name = repo.session.repo.full_name();
                let e = e.clone();
                list = std::mem::replace(&mut repo.read.state, Load::Loading);
                offline = repo.offline.clone();
                let text = format!("reading {name} again failed: {e} — the rows are the last read");
                this.job_failed(ix, text, kind, false);
            }
            let read = matches!(list, Load::Ready(_));
            let branch = match branch {
                Some(Ok((b, down))) => {
                    offline = offline.or(down);
                    Some(b)
                }
                Some(Err(e)) => {
                    let text = format!("branch status failed: {e:#}");
                    this.job_failed(ix, text, ErrorKind::of(&e), false);
                    None
                }
                None => None,
            };
            let Some(repo) = this.repos.get(ix) else { continue };
            let name = repo.session.repo.full_name();
            match (&repo.offline, &offline) {
                (None, Some(down)) if this.list_tells(ix) => {
                    if !this.line_tells(ix) && matches!(down.kind, ErrorKind::Network | ErrorKind::Timeout) {
                        this.notices.latch_offline();
                    }
                    tracing::info!(target: "murdock::ui", "{name}: {}: {}", down.shows(), down.said);
                }
                (None, Some(down)) => {
                    let text = format!("{name}: {}, the host did not answer: {}", down.shows(), down.said);
                    this.job_failed(ix, text, down.kind, false);
                }
                (Some(_), None) if read && !this.notices.is_offline() => {
                    this.note(format!("{name}: the host answers again"))
                }
                _ => {}
            }
            let told = read && offline.is_none();
            answered &= told;
            reached |=
                told && this.repos.get(ix).is_some_and(|r| r.session.forge.kind() != ProviderKind::Local);
            if let Some(repo) = this.repos.get_mut(ix) {
                repo.offline = if read { offline } else { None };
                repo.branch = branch.map(Arc::new);
                repo.hop = hop;
                (repo.read.stamp, repo.outside.tips) = (at.stamp, at.tips);
                repo.read.settle(list);
                repo.read.silence = failed;
            }
            if told {
                this.home.coming.land(ix);
            }
            // One laid while this was read is newer.
            if this.home.unsent_laid.get(&ix).is_none_or(|laid| started.is_some_and(|s| *laid < s)) {
                this.home.unsent.retain(|(repo, _), _| *repo != ix);
                this.home.unsent.extend(at.unsent.into_iter().map(|(id, n)| ((ix, id), n)));
            }
            if told {
                this.look_at_stop(ix);
            }
        }
        this.tell_untidied();
        this.tell_expired();
        if reached {
            this.back_online();
        }
        if answered {
            this.home.list_read_at = Some(chrono::Local::now().to_rfc3339());
        }
        if this.home.boot.take().is_some() {
            crate::boot::mark("first_rows");
            this.tell_wrong_keys();
            if let Some(text) = crate::memory::take_stopped() {
                this.notice(murdock_core::notice::Tone::Warning, text);
            }
        }
        if this.repos.iter().all(|r| !r.read.reading()) {
            this.home.list.landed();
            let rows = this
                .repos
                .iter()
                .map(|r| match &r.read.state {
                    Load::Ready(l) => l.len(),
                    _ => 0,
                })
                .sum();
            if crate::boot::finish(this.repos.len(), rows) {
                cx.quit();
            }
        }
        this.reread_list();
        this.drafts_opened(cx);
        this.old_pages_again(cx);
        this.pages_moved(cx);
        this.read_stack_builds(cx);
        this.show_merge_anew(cx);
        this.prefetch_selected(cx);
        if let Some(link) = this.links.pending_link.take() {
            this.open_link_target(link, cx);
        }
        crate::frames::notify(cx);
    }

    pub(super) fn prefetch_selected(&mut self, cx: &mut Context<Self>) {
        if self.reading.detail.is_some() || self.settings.is_some() {
            // A page that came up before its stack was known reads its neighbours ahead now.
            if self.nav.stack.unread && !self.stack_unread() {
                self.nav.stack.unread = false;
                self.prefetch_around(cx);
            }
            return;
        }
        self.reading.prefetch = None;
        let Some((repo, info)) = self.home.cursor.at().and_then(|ix| self.home.branch_at(ix)) else { return };
        let Some(id) = info.page_pr().map(|p| p.id) else {
            return;
        };
        self.warm(repo, vec![Warm::Pr(id)], cx);
    }

    pub(super) fn open_selected(&mut self, cx: &mut Context<Self>) {
        if self.reading.detail.is_some() {
            return;
        }
        if let Some(ix) = self.home.cursor.at() {
            self.open_row(ix, cx);
        }
    }

    /// The page of what the list has at `ix`.
    pub(super) fn open_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(turn) = self.home.view_all_at(ix) {
            self.view_group(turn, cx)
        } else if let Some((repo, name)) = self.home.tag_at(ix) {
            self.open_tag(repo, name, cx)
        } else if let Some((repo, info)) = self.home.branch_at(ix) {
            self.open_info(repo, info, cx)
        }
    }

    pub(super) fn open_info(&mut self, repo: usize, info: BranchInfo, cx: &mut Context<Self>) {
        let theirs = info.pr.as_ref().filter(|_| self.home.list_filter.host_view());
        match (info.page_pr().or(theirs), &info.pr) {
            (Some(pr), _) => self.open_pr(repo, pr.id, cx),
            (None, None) if !info.facts.local && info.facts.on_origin => {
                let trunk = self.repos.trunk_of(repo);
                self.open_draft(repo, format!("origin/{}", info.branch), trunk, cx)
            }
            _ => self.open_draft(repo, info.branch, None, cx),
        }
    }

    pub(super) fn open_draft(
        &mut self,
        repo: usize,
        branch: String,
        base: Option<String>,
        cx: &mut Context<Self>,
    ) {
        tracing::info!(target: "murdock::ui", "open draft {branch}");
        self.read_default_reviewers(repo, cx);
        let Some(session) = self.repos.session(repo) else { return };
        if let Some(base) = base {
            self.links.link_bases.retain(|(r, b, _)| (*r, b.as_str()) != (repo, branch.as_str()));
            self.links.link_bases.push((repo, branch.clone(), base));
        }
        let base = self.links.base_of(repo, &branch).cloned();
        let key = DetailKey::Draft { repo, branch: branch.clone() };
        if self.show_tab(key.clone(), cx) || self.serve_kept(&key, cx) {
            return;
        }
        self.reading.read_change(key, cx, move || {
            Ok(Change::from_local_pr(session.load_draft(&branch, base.as_deref())?))
        });
    }

    pub(crate) fn reread_open_change(&mut self, cx: &mut Context<Self>) {
        if self.reading.detail.is_some() {
            self.reload_detail(cx);
        }
    }

    pub(super) fn reload_detail(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.reading.detail_key.clone() else { return };
        self.running.follow.moved.remove(&key);
        self.reading.drop_kept(|k| *k == key);
        self.reading.rereading = Some(key.clone());
        self.open_key(key, cx);
    }

    /// The pages of `branches` with no pull request are read again: `read_refs` reads those of pull requests alone.
    pub(super) fn reads_drafts(&mut self, repo: usize, branches: &[String], cx: &mut Context<Self>) {
        let keys = branches.iter().map(|b| DetailKey::Draft { repo, branch: b.clone() });
        self.running.follow.moved.extend(keys);
        let front = self.reading.detail_key.as_ref();
        if front.is_some_and(|key| self.running.follow.moved.contains(key)) && !self.reading.reading_detail()
        {
            self.reload_detail(cx);
        }
    }

    pub(super) fn open_key(&mut self, key: DetailKey, cx: &mut Context<Self>) {
        match key {
            DetailKey::Pr { repo, id } => self.open_pr(repo, id, cx),
            DetailKey::Draft { repo, branch } => self.open_draft(repo, branch, None, cx),
            DetailKey::Commit { repo, sha } => self.open_commit(repo, sha, cx),
            DetailKey::Uncommitted { repo, branch } => self.open_uncommitted(repo, branch, cx),
            DetailKey::Tag { repo, name } => self.open_tag(repo, name, cx),
            DetailKey::Repo { repo, file } => self.open_repo(repo, file, cx),
            DetailKey::Kind { of, kind } => self.open_kind(of, kind, cx),
        }
    }

    pub(super) fn open_pr(&mut self, repo: usize, id: u64, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "open #{id}");
        let Some(session) = self.repos.session(repo) else { return };
        let key = DetailKey::Pr { repo, id };
        if self.show_tab(key.clone(), cx) || self.serve_kept(&key, cx) {
            if self.running.pending_merge == Some((repo, id)) {
                self.running.pending_merge = None;
                self.open_merge_preview(cx);
            }
            return;
        }
        self.read_artifacts(key.clone(), cx);
        let there = self.reading.reads_again(&key);
        self.reading.read_change(key, cx, move || {
            let read = || if there { session.load_pr(id) } else { session.load_pr_or_last(id) };
            Ok(Change::from_pr(timed(format!("load_pr #{id}"), read)?))
        });
    }

    pub(super) fn open_uncommitted(&mut self, repo: usize, branch: String, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "open uncommitted {branch}");
        let Some(session) = self.repos.session(repo) else { return };
        let key = DetailKey::Uncommitted { repo, branch: branch.clone() };
        let served = self.show_tab(key.clone(), cx);
        self.reading.show_pane(Pane::Files, cx);
        if served && !matches!(self.reading.detail(), Some(Load::Loading)) {
            // Read again once this update is done: reading it opens it again, which lands here.
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                this.update(cx, |this, cx| this.reload_detail(cx)).ok();
            });
            return;
        }
        self.reading
            .read_change(key, cx, move || Ok(Change::from_worktree(session.load_uncommitted(&branch)?)));
    }

    pub(super) fn open_kind(&mut self, of: ChangeKey, kind: Kind, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "open {} of {}", kind.key(), of.target());
        if matches!(of, ChangeKey::Draft { .. }) {
            self.read_default_reviewers(of.repo(), cx);
        }
        let Some(session) = self.repos.session(of.repo()) else { return };
        let key = DetailKey::Kind { of: of.clone(), kind };
        let served = self.show_tab(key.clone(), cx) || self.serve_kept(&key, cx);
        self.reading.show_pane(Pane::Files, cx);
        if served {
            return;
        }
        let base = match &of {
            ChangeKey::Draft { repo, branch } => self.links.base_of(*repo, branch).cloned(),
            _ => None,
        };
        let there = self.reading.reads_again(&key);
        self.reading.read_change(key, cx, move || {
            let rules = session.kind_rules();
            let narrow = |d: &mut murdock_core::review::Diff| *d = kinds::only(d, &rules, kind);
            let mut c = match of {
                ChangeKey::Pr { id, .. } => {
                    let mut d = if there { session.load_pr(id)? } else { session.load_pr_or_last(id)? };
                    narrow(&mut d.diff);
                    Change::from_pr(d)
                }
                ChangeKey::Draft { branch, .. } => {
                    let mut d = session.load_draft(&branch, base.as_deref())?;
                    narrow(&mut d.diff);
                    Change::from_local_pr(d)
                }
                ChangeKey::Commit { sha, .. } => {
                    let mut d = session.load_commit(&sha)?;
                    narrow(&mut d.diff);
                    Change::from_commit(d)
                }
                ChangeKey::Uncommitted { branch, .. } => {
                    let mut d = session.load_uncommitted(&branch)?;
                    narrow(&mut d.diff);
                    Change::from_worktree(d)
                }
                ChangeKey::Tag { .. } => anyhow::bail!("a tag has no files of its own"),
                ChangeKey::Repo { .. } => anyhow::bail!("a repository has no kinds"),
            };
            c.as_kind(kind);
            Ok(c)
        });
    }

    pub(super) fn open_commit(&mut self, repo: usize, sha: String, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "open commit {}", &sha[..sha.len().min(7)]);
        let Some(session) = self.repos.session(repo) else { return };
        let key = DetailKey::Commit { repo, sha: sha.clone() };
        let served = self.show_tab(key.clone(), cx) || self.serve_kept(&key, cx);
        self.reading.show_pane(Pane::Files, cx);
        if served {
            return;
        }
        self.reading.read_change(key, cx, move || Ok(Change::from_commit(session.load_commit(&sha)?)));
    }

    pub(super) fn start_watch(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(WATCH_EVERY).await;
                // One found is read from its host.
                let Ok(known) = this.update(cx, |this, _| {
                    let known = || this.repos.iter().map(|r| r.session.clone()).collect::<Vec<_>>();
                    this.attended().then(known)
                }) else {
                    break;
                };
                let Some(known) = known else { continue };
                let result = cx
                    .background_executor()
                    .off(move || {
                        known.iter().for_each(|s| s.look_at_work());
                        let cloned = known.iter().filter(|s| s.git.is_some());
                        let known: Vec<_> = cloned.map(|s| s.repo.clone()).collect();
                        let found = crate::session::discover_local(&known);
                        found.iter().flatten().for_each(Session::look_at_work);
                        found
                    })
                    .await;
                if this.update(cx, |this, cx| {
                    let had = this.repos.len();
                    match result {
                        Ok(sessions) => for session in sessions {
                            if let Some(had) = this.repos.iter().find(|r| r.session.repo.same(&session.repo)) {
                                if had.session.git.is_none() {
                                    tracing::info!(target: "murdock::ui", "found the clone of {}", session.repo.full_name());
                                    this.has_a_clone(session, cx);
                                    if let Some(settings) = &mut this.settings { settings.config_changed(); }
                                }
                                continue;
                            }
                            if this.prefs.picked(&session.repo).is_some_and(|p| p.hidden) { continue; }
                            tracing::info!(target: "murdock::ui", "discovered {}", session.repo.full_name());
                            this.repos.push(Repo::of(Arc::new(session)));
                            this.name_cut_off(this.repos.0.len() - 1, cx);
                            this.rerank(cx);
                            if let Some(settings) = &mut this.settings { settings.config_changed(); }
                        },
                        Err(e) => tracing::warn!(target: "murdock::ui", "discover local repositories: {e:#}"),
                    }
                    if this.repos.len() > had {
                        this.catch_up_languages(Pace::WhenDue, cx);
                    }
                }).is_err() { break; }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(WATCH_EVERY).await;
                let Ok(probe) = this.update(cx, |this, _| this.watch_probe()) else { break };
                let seen = cx
                    .background_executor()
                    .off(move || {
                        crate::reports::relearn_names();
                        probe.look()
                    })
                    .await;
                let alive = this.update(cx, |this, cx| this.watched(seen, cx));
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// What the window does by itself, every two seconds. Nothing here asks the host while nobody is there (`attended`),
    /// but for a merge card that waits (`follow_rules`).
    pub(super) fn watched(&mut self, seen: WatchSeen, cx: &mut Context<Self>) {
        self.check_repository(seen.repos, seen.tip, cx);
        if let Some(trunk) = seen.trunk {
            self.trunk_seen(trunk, cx);
        }
        self.check_stuck(cx);
        self.check_placeholders(cx);
        if self.cards.guesses.overdue(std::time::Instant::now()) {
            self.rebuild_list();
            crate::frames::notify(cx);
        }
        self.check_budget(cx);
        self.home.check_age(cx);
        self.check_idle(cx);
        self.follow_builds(cx);
        self.follow_rules(cx);
        self.peeking.let_go_when_idle();
    }

    /// An agent wrote a title or a description of the page's: nobody was told, so the page reads it.
    pub(super) fn follow_words(
        &mut self,
        seen: &[(usize, Option<RepoStamp>, Option<u64>)],
        cx: &mut Context<Self>,
    ) {
        let (Some(DetailKey::Pr { repo, .. }), Some(Load::Ready(c))) =
            (&self.reading.detail_key, self.reading.detail())
        else {
            return;
        };
        let stamp = seen.iter().find(|(ix, ..)| ix == repo).and_then(|(_, stamp, _)| stamp.as_ref());
        let busy =
            self.ops.busy_in(*repo) || self.reading.rereading.is_some() || self.editing.pr_edit.is_some();
        // New commits are offered first, and the text comes with them.
        let offered = self.reading.moved_on.is_some();
        // One the host has just opened was never read: where that failed, asking again is a person's to do.
        if !busy
            && !offered
            && !c.opening
            && c.last_read.is_none()
            && stamp.is_some_and(|s| s.words != c.words_at)
        {
            self.reload_detail(cx);
        }
    }

    fn check_repository(
        &mut self,
        seen: Vec<(usize, Option<RepoStamp>, Option<u64>)>,
        tip: Option<(DetailKey, String)>,
        cx: &mut Context<Self>,
    ) {
        let now = std::time::Instant::now();
        self.follow_words(&seen, cx);
        let stamps: Vec<(usize, Option<RepoStamp>)> = seen
            .into_iter()
            .filter(|(ix, stamp, tips)| {
                self.repos.get_mut(*ix).is_some_and(|r| !r.took_own_fetch(stamp, *tips, now))
            })
            .map(|(ix, stamp, _)| (ix, stamp))
            .collect();
        let changed: Vec<(usize, Option<RepoStamp>)> = stamps
            .into_iter()
            .filter(|(ix, _)| !self.ops.busy_in(*ix))
            .filter(|(ix, stamp)| {
                self.repos
                    .get(*ix)
                    .is_some_and(|r| r.read.stamp.is_some() && *stamp != r.read.stamp && r.outside.due(now))
            })
            .collect();
        let changed: Vec<usize> = changed
            .into_iter()
            .map(|(ix, stamp)| {
                let repo = &mut self.repos[ix];
                let remote = match (&repo.read.stamp, &stamp) {
                    // What a page fetched, it asked the host about as well.
                    (Some(was), Some(is)) => was.remote_moved(is) && !repo.outside.own(now),
                    _ => true,
                };
                repo.outside.lenient = (!remote).then_some(LOCAL_LENIENT);
                ix
            })
            .collect();
        if changed.is_empty() {
            return;
        }
        for &ix in &changed {
            let name = self.repos[ix].session.repo.full_name();
            tracing::info!(target: "murdock::ui", "{name} changed outside the app; reloading it");
            self.repos[ix].outside.fired(now);
            self.read_unasked(ix, cx);
        }
        let Some(key) = self.reading.detail_key.clone().filter(|k| changed.contains(&k.repo())) else {
            return;
        };
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let tip = tip.filter(|(k, _)| *k == key).map(|(_, tip)| tip);
        // To a commit the page has: an undo, or a reset.
        let back = tip.as_deref().is_some_and(|tip| c.read_at().is_some_and(|at| !same_commit(at, tip)));
        // A write of this window moved it, and the page is on its way to where it is.
        let ours = |tip: &String| {
            self.reading.rereading.as_ref() == Some(&key)
                && c.branch().and_then(|b| self.info_of(key.repo(), b)?.facts.head.as_deref()) == Some(tip)
        };
        if tip.as_ref().is_some_and(ours) {
            return;
        }
        let moved =
            tip.filter(|tip| !c.commits.is_empty() && !c.commits.iter().any(|r| r.commit.sha == *tip));
        match (moved, &key) {
            (Some(tip), DetailKey::Draft { .. } | DetailKey::Pr { .. }) => {
                if self.reading.moved_on.as_ref().is_none_or(|(k, t, _)| *k != key || *t != tip) {
                    tracing::info!(target: "murdock::ui", "{} moved outside the app; offering the new commits", key.target());
                    self.reading.moved_on = Some((key, tip, false));
                    crate::frames::notify(cx);
                }
            }
            (None, DetailKey::Draft { .. }) => {
                self.reading.moved_on.take_if(|(k, ..)| *k == key);
                self.reload_detail(cx);
            }
            (None, DetailKey::Pr { .. }) => {
                self.reading.moved_on.take_if(|(k, ..)| *k == key);
                if back {
                    self.reload_detail(cx);
                }
            }
            _ => {}
        }
    }

    /// Reads `ix` for no person's word: its host is asked only where somebody is there.
    fn read_unasked(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.attended() { self.reload_repo(ix, cx) } else { self.follow_here(ix, cx) }
    }

    /// The rows of `ix` as its repository stands now. Its host is asked once somebody is back (`make_up`).
    fn follow_here(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(repo) = self.repos.get_mut(ix) else { return };
        repo.outside.missed = true;
        repo.outside.lenient = None;
        // One that takes long lands all the same: the change is seen again after it.
        if repo.read.reading() || repo.outside.following.strong_count() > 0 {
            return;
        }
        let lands = Arc::new(());
        repo.outside.following = Arc::downgrade(&lands);
        let session = repo.session.clone();
        repo.read.stamp = session.repo_stamp();
        let begun = repo.read.last_begun;
        repo.read.task = Some(cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .off(move || {
                    session.rescan(&discover(&session.config));
                    here_rows(&session)
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(repo) = this.repos.get_mut(ix).filter(|r| !r.read.overtaken(begun)) else { return };
                match read {
                    Ok(here) => {
                        repo.lay_here(here, false);
                        this.reread_list();
                        crate::frames::notify(cx);
                    }
                    Err(e) => tracing::debug!(target: "murdock::ui", "rows with nobody there: {e:#}"),
                }
            })
            .or_gone();
            drop(lands);
        }));
    }

    /// What a command wrote in `ix` with nobody at the window. It is one act by a person or their agent, so the host is
    /// asked at once, and once for a burst of them.
    pub(super) fn read_written(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(repo) = self.repos.get_mut(ix) else { return };
        let now = cx.background_executor().now();
        let since = repo.outside.written.as_ref().map_or(now, |(since, _)| *since);
        let rests =
            repo.read.last_begun.map_or(Duration::ZERO, |t| WRITTEN_EVERY.saturating_sub(t.elapsed()));
        let most = WRITTEN_EVERY.saturating_sub(now.saturating_duration_since(since));
        let wait = WRITTEN_SETTLES.max(rests).min(most);
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| {
                if let Some((_, this_one)) = this.repos.get_mut(ix).and_then(|r| r.outside.written.take()) {
                    this_one.detach();
                    this.read_what_was_written(ix, cx);
                }
            })
            .or_gone();
        });
        repo.outside.written = Some((since, task));
    }

    fn read_what_was_written(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.repos[ix].outside.missed = false;
        if self.reading.detail.is_some() && self.reading.detail_repo() == Some(ix) {
            self.reload_detail(cx);
        }
        self.load_repos(Some(ix), true, false, cx);
    }

    /// Somebody is back: what changed meanwhile is read from the host, once.
    fn make_up(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.window.missed) {
            for ix in self.home.top.clone() {
                self.repos[ix].outside.missed = false;
                self.repos[ix].outside.written = None;
            }
            self.sync_from_outside("all", &By::Person, cx);
        }
        for ix in 0..self.repos.len() {
            if self.repos[ix].outside.written.take().is_some() {
                self.read_what_was_written(ix, cx);
            }
            if self.repos[ix].outside.missed && !self.repos[ix].read.reading() && !self.ops.busy_in(ix) {
                self.repos[ix].outside.missed = false;
                self.load_repos(Some(ix), false, true, cx);
            }
        }
    }

    pub(super) fn take_moved_on(&mut self, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "update to the new commits");
        self.reload_detail(cx);
    }

    pub(super) fn watch_probe(&self) -> WatchProbe {
        let repos = self
            .repos
            .iter()
            .enumerate()
            .filter(|(_, r)| r.read.stamp.is_some())
            .map(|(ix, r)| (ix, r.session.clone(), r.read.stamp.clone()))
            .collect();
        let tip = match (&self.reading.detail_key, self.reading.detail()) {
            (Some(key @ DetailKey::Pr { repo, .. }), Some(Load::Ready(c))) => {
                c.pr.as_ref()
                    .filter(|p| p.author_is_me)
                    .zip(self.repos.get(*repo))
                    .map(|(p, r)| (key.clone(), *repo, r.session.clone(), p.source_branch.clone()))
            }
            (Some(key @ DetailKey::Draft { repo, branch }), Some(Load::Ready(_))) => {
                self.repos.get(*repo).map(|r| (key.clone(), *repo, r.session.clone(), branch.clone()))
            }
            _ => None,
        };
        WatchProbe { repos, tip, trunk: self.trunk_look() }
    }

    fn in_view(&self) -> Vec<usize> {
        if let Some(repo) = self.reading.detail_repo() {
            return vec![repo];
        }
        self.queried_repos()
    }

    pub(super) fn on_focus(&mut self, cx: &mut Context<Self>) {
        self.read_stack_builds(cx);
        self.make_up(cx);
        let now = std::time::Instant::now();
        if self.window.focus_read.is_some_and(|t| now.saturating_duration_since(t) < FOCUS_GAP) {
            return;
        }
        let window = focus_stale(self.in_view().len());
        if self.refresh_in_view(window, "window focused", cx) {
            self.window.focus_read = Some(now);
        }
    }

    /// Somebody is at the window. With nobody there the host is asked nothing that no person asked for: whatever a timer
    /// or a change here sets off asks this first (`docs/robustness.md`, C7).
    pub(super) fn attended(&self) -> bool {
        idle_due(self.window.window_active, self.window.last_input.elapsed())
    }

    pub(super) fn check_idle(&mut self, cx: &mut Context<Self>) {
        if self.attended() {
            self.make_up(cx);
            self.refresh_in_view(IDLE_STALE, "idle", cx);
        }
    }

    pub(super) fn touched(&mut self, cx: &mut Context<Self>) {
        let away = self.window.last_input.elapsed() >= AWAY_AFTER;
        self.window.last_input = std::time::Instant::now();
        if away && self.window.window_active {
            self.on_focus(cx);
        }
    }

    fn refresh_in_view(&mut self, window: Duration, why: &str, cx: &mut Context<Self>) -> bool {
        let now = std::time::Instant::now();
        let mut read = false;
        for (rank, ix) in self.in_view().into_iter().enumerate() {
            let Some(repo) = self.repos.get(ix) else { continue };
            let window = if rank >= HOME_FIRST { window * HOME_LATER_TIMES } else { window };
            if self.ops.busy_in(ix) || repo.read.reading() || !older_than(repo.read.settled, now, window) {
                continue;
            }
            tracing::info!(target: "murdock::ui", "{why}: reading {} again", repo.session.repo.full_name());
            self.load_repos(Some(ix), false, true, cx);
            read = true;
        }
        read
    }

    pub(super) fn check_budget(&mut self, cx: &mut Context<Self>) {
        let limited = murdock_core::forge::expiry::all_limited().into_iter().map(|(_, until)| until).max();
        if limited != self.running.limited_until {
            self.running.limited_until = limited;
            let told = expiry::all_limited().iter().any(|(id, _)| self.list_tells_token(id));
            if let Some(until) = limited.filter(|_| !told) {
                let min = until.saturating_sub(murdock_core::now()).div_ceil(60).max(1);
                self.note(format!(
                    "Bitbucket's hourly request limit is reached; showing what was last read, asking again in {min} min"
                ));
                crate::frames::notify(cx);
            }
        }
        let n = murdock_core::requests::bitbucket_this_hour();
        if n < murdock_core::trace::HTTP_BUDGET_WARN {
            self.running.budget_warned = false;
            return;
        }
        if !self.running.budget_warned {
            self.running.budget_warned = true;
            self.note(format!(
                "{n} requests to Bitbucket this hour from Murdock on this machine, of about {} it allows",
                murdock_core::requests::hourly_limit(murdock_core::forge::ProviderKind::Bitbucket)
            ));
            crate::frames::notify(cx);
        }
    }

    pub(super) fn check_placeholders(&mut self, cx: &mut Context<Self>) {
        let overdue: Vec<usize> = self
            .repos
            .iter()
            .enumerate()
            .filter(|(ix, r)| r.read.placeholders_overdue() && !self.ops.busy_in(*ix))
            .map(|(ix, _)| ix)
            .collect();
        for ix in overdue {
            let name = self.repos[ix].session.repo.full_name();
            tracing::warn!(target: "murdock::ui", "{name}: placeholders stood {} s with no read; reading it now", PLACEHOLDER_DEADLINE.as_secs());
            self.repos[ix].read.landed();
            self.rebuild_list();
            self.read_unasked(ix, cx);
        }
    }

    pub(super) fn open_in_place(&mut self, repo: usize, info: BranchInfo, cx: &mut Context<Self>) {
        let key = self.home.key_of_info(repo, &info);
        self.go_in_place(key, cx);
    }
}

pub(super) struct WatchProbe {
    repos: Vec<(usize, Arc<Session>, Option<RepoStamp>)>,
    tip: Option<(DetailKey, usize, Arc<Session>, String)>,
    trunk: Option<super::repository::TrunkLook>,
}

pub(super) struct WatchSeen {
    repos: Vec<(usize, Option<RepoStamp>, Option<u64>)>,
    tip: Option<(DetailKey, String)>,
    trunk: Option<super::repository::TrunkSeen>,
}

impl WatchProbe {
    pub(super) fn look(self) -> WatchSeen {
        let repos: Vec<_> = self
            .repos
            .iter()
            .map(|(ix, session, was)| {
                let now = session.repo_stamp();
                let tips = (now != *was).then(|| session.tips()).flatten();
                (*ix, now, tips)
            })
            .collect();
        let moved = |repo: usize| {
            self.repos
                .iter()
                .zip(&repos)
                .any(|((ix, _, was), (_, now, _))| *ix == repo && was.is_some() && was != now)
        };
        let tip = self.tip.filter(|(_, repo, ..)| moved(*repo)).and_then(|(key, _, session, branch)| {
            Some((key, session.git.as_ref()?.rev_parse(&branch).ok()?))
        });
        WatchSeen { repos, tip, trunk: self.trunk.and_then(|trunk| trunk.look()) }
    }
}

impl super::state::Home {
    pub(super) fn key_of_info(&self, repo: usize, info: &BranchInfo) -> DetailKey {
        match &info.pr {
            Some(pr) if self.list_filter.host_view() => DetailKey::Pr { repo, id: pr.id },
            _ => DetailKey::of_info(repo, info),
        }
    }
}

impl super::state::Home {
    pub(super) fn check_age(&mut self, cx: &mut Context<Main>) {
        let Some(at) = &self.list_read_at else { return };
        let age = crate::when::ago(at);
        if age != self.list_age_shown {
            self.list_age_shown = age;
            crate::frames::notify(cx);
        }
    }
}

impl super::state::OnScreen {
    /// The page of `key` is up and read again: it is as new as what is kept on disk.
    fn reads_again(&self, key: &DetailKey) -> bool {
        self.rereading.as_ref() == Some(key) && matches!(self.detail(), Some(Load::Ready(_)))
    }

    pub(super) fn read_change(
        &mut self,
        key: DetailKey,
        cx: &mut Context<Main>,
        read: impl FnOnce() -> anyhow::Result<Change> + Send + 'static,
    ) {
        let target = key.target();
        let task = cx.spawn(async move |this, cx| {
            let mut built = cx.background_executor().off(move || Flow::run("change", target, read)).await;
            if let Ok(change) = &mut built {
                read_beside(&this, &key, change, cx).await;
            }
            crate::memory::soon();
            this.update(cx, |this, cx| {
                this.deliver(&key, built, cx);
            })
            .or_gone();
        });
        let front = self.detail.get_or_insert_with(Read::new);
        front.start(None);
        front.task = Some(task);
    }
}

/// Reads what the page of `key` shows beside its diff, and where what somebody writes on it stands, all of it at the
/// commit `change` was read at. Also what was opened meanwhile, so nothing of the page before it is left when it lands.
async fn read_beside(
    this: &gpui::WeakEntity<Main>,
    key: &DetailKey,
    change: &mut Change,
    cx: &mut gpui::AsyncApp,
) {
    let mut asked: Vec<Ask> = Vec::new();
    loop {
        let asks = this.update(cx, |this, _| {
            let page = this.page_of(key);
            let mut asks = page.map(|(was, view)| was.asks(change, &view.tabs_open())).unwrap_or_default();
            asks.extend(this.written_on(key).map(Ask::Place));
            asks.retain(|ask| !asked.contains(ask));
            Some((this.repos.session(key.repo())?, asks)).filter(|(_, asks)| !asks.is_empty())
        });
        let pr = change.pr.as_ref().map(|pr| pr.id);
        let Ok(Some((session, asks))) = asks else { return };
        let Some(mut source) = change.source.take() else { return };
        let page = key.clone();
        asked.extend(asks.iter().cloned());
        let read = cx.background_executor().off(move || {
            let mut beside = std::mem::take(&mut source.beside);
            if let Ok(git) = page.git(&session) {
                beside.read(&session, &git, &source, pr, asks);
            }
            source.beside = beside;
            source
        });
        change.source = Some(read.await);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_outside_change_reloads_at_once_and_a_burst_behind_it_waits_out_the_window() {
        let t0 = std::time::Instant::now();
        let mut b = OutsideWatch::default();
        assert!(b.due(t0), "the first change reloads at once");
        b.fired(t0);
        assert!(!b.due(t0 + Duration::from_secs(2)), "the next tick's change waits");
        assert!(b.due(t0 + OUTSIDE_EVERY), "and runs once the window has passed");
    }

    /// Comments that went, or were held, while the rows were read: the row counts what is so now.
    #[gpui::test]
    fn an_older_count_of_unsent_comments_does_not_come_back(cx: &mut gpui::TestAppContext) {
        let desk = crate::app::nobody_there::desk(cx);
        desk.main.update(desk.cx, |m, cx| {
            let Some(DetailKey::Pr { repo: 0, id }) = m.reading.detail_key else { panic!("no page") };
            let mut lands = |m: &mut Main, n| {
                let at = Beside { unsent: [(id, n)].into(), ..Default::default() };
                let started = m.repos[0].read.last_begun;
                m.settle_reads(vec![(0, started, Rows { at, ..Rows::of(Ok(Vec::new())) })], cx);
                m.home.unsent.get(&(0, id)).copied()
            };
            m.repos[0].read.last_begun = Some(std::time::Instant::now());
            assert_eq!(lands(m, 2), Some(2));
            m.home.unsent.remove(&(0, id));
            m.home.unsent_laid.insert(0, std::time::Instant::now());
            assert_eq!(lands(m, 2), None, "they went meanwhile");
            m.repos[0].read.last_begun = Some(std::time::Instant::now());
            assert_eq!(lands(m, 1), Some(1), "a read begun since is newer");
        });
    }

    /// Its repository was taken away meanwhile, and another has its number now.
    #[gpui::test]
    fn a_tidy_ends_only_in_the_repository_it_ran_in(cx: &mut gpui::TestAppContext) {
        let (main, cx, _fake, _, dir) = crate::app::ops::asked_merge_wiring::window(cx);
        for moved in [false, true] {
            main.update(cx, |m, cx| {
                m.home.top = vec![0];
                m.repos[0].tidying = false;
                m.reload_list(cx);
                assert!(m.repos[0].tidying);
                if moved {
                    let git = Git::open(dir.path()).unwrap();
                    let forge = m.repos[0].session.forge.clone();
                    m.repos[0].session = Arc::new(Session::over(git, forge).unwrap());
                }
            });
            cx.run_until_parked();
            assert_eq!(main.read_with(cx, |m, _| m.repos[0].tidying), moved);
        }
    }

    #[test]
    fn rows_are_read_again_once_they_are_older_than_the_window() {
        let t0 = std::time::Instant::now();
        assert!(!older_than(None, t0, FOCUS_STALE), "rows never read are the first load's");
        assert!(!older_than(Some(t0), t0 + Duration::from_secs(29), FOCUS_STALE));
        assert!(older_than(Some(t0), t0 + FOCUS_STALE, FOCUS_STALE));
        assert!(!older_than(Some(t0), t0 + FOCUS_STALE, IDLE_STALE), "idle waits longer than a refocus");
    }

    #[test]
    fn home_waits_longer_on_a_refocus_than_one_repository() {
        assert_eq!(focus_stale(1), FOCUS_STALE);
        assert_eq!(focus_stale(7), FOCUS_STALE_HOME);
        assert!(FOCUS_STALE_HOME > FOCUS_GAP && FOCUS_GAP > FOCUS_STALE);
    }

    #[test]
    fn the_idle_read_stops_when_nobody_has_touched_the_window() {
        assert!(idle_due(true, Duration::from_secs(60)));
        assert!(!idle_due(true, AWAY_AFTER), "a lid closed under caffeinate reads nothing");
        assert!(!idle_due(false, Duration::ZERO), "a window behind reads nothing");
    }
}
