//! The second step of the first run: every repository a person could mean in one list, ticked and added together.

use super::foot::flush;
use super::load::Rows;
use super::{Main, OrGone, Read, Reading, Repo};
use crate::field::{InputEvent, TextField};
use crate::icon::{self, Icon};
use crate::off::Off;
use crate::popup::{Popup, Shown};
use crate::select;
use crate::session::Session;
use crate::settings::remote::hosts;
use crate::theme::Theme;
use crate::typo::{Role, Size, Typeset};
use crate::ui::{Button, Tips as _, Tone, button, empty_state, fade, repo_mark, tick_box};
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Div, Entity, SharedString, Subscription, Task, Window, div, px};
use murdock_core::artifact_files::browser;
use murdock_core::artifact_files::goes::{self, Fix, Goes, Why};
use murdock_core::config::{Config, PickedRepo, RepoRef, home_short};
use murdock_core::forge::directory::{self, Found, RepoSummary};
use murdock_core::forge::lately::{self, Lately};
use murdock_core::forge::{ErrorKind, ProviderKind};
use murdock_core::git::Checkout;
use murdock_core::intel::ready::Pace;
use murdock_core::session::offers::{self, Offer, Offers, Source};
use murdock_core::session::{open_unsaved, repositories};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The list stands after this long, whoever has not answered by then.
const WAITS: Duration = Duration::from_secs(2);
const TYPED: Duration = Duration::from_millis(350);
/// Between two looks at whether the host can be reached again.
const AWAY: Duration = Duration::from_secs(15);

const ROW: f32 = 32.;
/// A row's own padding, `px_2p5`.
const ROW_PAD: f32 = 10.;
const HEADING: f32 = 28.;
/// How many ticked ones the foot names, the rest counted.
const NAMED: usize = 4;
const PLACE_W: f32 = 360.; // scale: the sentence on who sees them, in four lines

/// What was found under the words in the search field.
struct Named {
    query: String,
    found: Found,
    asking: bool,
}

/// A ticked repository, being read already.
struct Ticked {
    repo: RepoRef,
    began: Option<Instant>,
    state: Began,
    task: Task<()>,
}

enum Began {
    Opening,
    Open { picked: Box<PickedRepo>, session: Arc<Session>, rows: Option<Box<Rows>> },
    Failed(String),
}

impl Ticked {
    fn failed(&self) -> Option<String> {
        match &self.state {
            Began::Failed(why) => Some(format!("opening {} failed: {why}", self.repo.full_name())),
            _ => None,
        }
    }
}

/// Where the pictures added in the repositories of `connection` go.
struct Files {
    connection: String,
    goes: Goes,
    /// Whether Downloads is on, whatever the plan or the token makes of it.
    on: bool,
    /// Whether the file has an entry of the connection to change.
    writable: bool,
}

pub(super) struct Picking {
    pub(super) input: Entity<TextField>,
    pub(super) focus: bool,
    offers: Offers,
    /// What answered before the list stands.
    early: Vec<(Source, Vec<Offer>)>,
    stands: bool,
    asked: usize,
    /// All clones found, once they were looked for.
    here: Option<Arc<Vec<Checkout>>>,
    listed: Found,
    named: Option<Named>,
    ticked: Vec<Ticked>,
    adding: bool,
    asks: Vec<Task<()>>,
    search: Option<Task<()>>,
    files: Option<Files>,
    /// The connection and the workspaces `files` was last asked for.
    files_of: Option<(String, Vec<String>)>,
    files_task: Option<Task<()>>,
    /// The card in which that is changed.
    pub(super) place: Shown<()>,
    _typed: Subscription,
}

impl Picking {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Main>) -> Self {
        let input = cx.new(|cx| TextField::new("Find by name", cx).single_line().bare());
        let typed = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| match ev {
            InputEvent::Submit if this.picking().is_some_and(|p| p.named.is_some()) => {
                this.find_named(Duration::ZERO, cx)
            }
            InputEvent::Submit => this.add_ticked(cx),
            InputEvent::Changed => this.find_named(TYPED, cx),
            InputEvent::Cancel => {
                let Some(p) = this.picking() else { return };
                if p.place.shut(cx) {
                    return crate::frames::notify(cx);
                }
                match p.named.is_some() {
                    true => p.input.clone().update(cx, |f, cx| f.set_text("", cx)),
                    false => this.close_onboarding(cx),
                }
            }
            InputEvent::Complete(_) => {}
        });
        Picking {
            input,
            focus: false,
            offers: Offers::default(),
            early: Vec::new(),
            stands: false,
            asked: 0,
            here: None,
            listed: Found::default(),
            named: None,
            ticked: Vec::new(),
            adding: false,
            asks: Vec::new(),
            search: None,
            files: None,
            files_of: None,
            files_task: None,
            place: Shown::default(),
            _typed: typed,
        }
    }

    fn is_ticked(&self, repo: &RepoRef) -> bool {
        self.ticked.iter().any(|t| t.repo.same(repo))
    }

    fn offer(&self, repo: &RepoRef) -> Option<Offer> {
        let found = self.named.as_ref().map(|n| self.offers.named(&n.query, &n.found.repos));
        let found = found.and_then(|all| all.into_iter().find(|o| o.repo().same(repo)));
        found.or_else(|| self.offers.get(repo).cloned())
    }

    fn land(&mut self, source: Source, offers: Vec<Offer>) {
        self.asked = self.asked.saturating_sub(1);
        match self.stands {
            true => self.offers.add(source, offers),
            false => self.early.push((source, offers)),
        }
        if self.asked == 0 {
            self.stand();
        }
    }

    fn stand(&mut self) {
        self.stands = true;
        self.early.sort_by_key(|(source, _)| *source);
        for (source, offers) in std::mem::take(&mut self.early) {
            self.offers.add(source, offers);
        }
    }

    /// Nothing anywhere, and every source said so.
    fn nothing(&self) -> bool {
        self.stands && self.asked == 0 && self.offers.all().next().is_none() && self.away().is_none()
    }

    fn away(&self) -> Option<ErrorKind> {
        self.listed.silence.why()
    }
}

/// What the person did in a repository.
pub(crate) fn worked(l: &Lately) -> String {
    match &l.merged {
        _ if l.open > 0 => format!("{} of yours open", l.open),
        // Bitbucket lists when one last changed, not when it was merged.
        Some(at) if l.repo.provider == Some(ProviderKind::Bitbucket) => {
            format!("Yours changed {}", crate::when::on(at))
        }
        Some(at) => format!("Yours merged {}", crate::when::on(at)),
        None => "You review here".into(),
    }
}

/// Why a repository is offered, or what is known of it.
fn says(offer: &Offer) -> String {
    if offer.connection().is_none() {
        return format!("{} could read it: choose one once it is added", offer.connections.join(" and "));
    }
    if let Some(l) = &offer.lately {
        return worked(l);
    }
    match (&offer.cloned, &offer.summary.changed) {
        (Some(path), _) => home_short(path),
        (None, Some(at)) => format!("Changed {}", crate::when::on(at)),
        (None, None) => String::new(),
    }
}

impl Main {
    pub(super) fn picking_to_focus(&mut self) -> Option<Entity<TextField>> {
        let p = self.picking()?;
        std::mem::take(&mut p.focus).then(|| p.input.clone())
    }

    fn picking(&mut self) -> Option<&mut Picking> {
        self.onboarding.as_mut().map(|o| &mut o.picking)
    }

    /// Asks the three sources, each by itself.
    pub(super) fn ask_sources(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.picking() else { return };
        p.focus = true;
        (p.asked, p.stands) = (3, false);
        (p.offers, p.early, p.listed) = Default::default();
        let mut asks = vec![
            Self::ask_source(
                cx,
                |cfg| lately::lately(cfg).repos,
                |p, all| p.land(Source::Lately, offers::worked_in(all)),
            ),
            Self::ask_source(
                cx,
                |cfg| {
                    let here = repositories::on_this_computer(cfg);
                    (offers::cloned(cfg, &here.repositories), here.checkouts())
                },
                |p, (all, checkouts)| {
                    p.here = Some(Arc::new(checkouts));
                    p.land(Source::Here, all);
                },
            ),
            Self::ask_source(cx, |cfg| directory::search(cfg, ""), Self::listed_all),
        ];
        asks.push(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(WAITS).await;
            this.update(cx, |this, cx| {
                if let Some(p) = this.picking() {
                    p.stand();
                }
                this.look_where_picked_go(cx);
                crate::frames::notify(cx);
            })
            .or_gone();
        }));
        if let Some(p) = self.picking() {
            p.asks = asks;
        }
        crate::frames::notify(cx);
    }

    fn listed_all(p: &mut Picking, found: Found) {
        let all = offers::listed(found.repos.clone());
        p.listed = found;
        p.land(Source::Others, all);
    }

    fn ask_source<T: Send + 'static>(
        cx: &mut Context<Self>,
        ask: impl FnOnce(&Config) -> T + Send + 'static,
        lands: impl FnOnce(&mut Picking, T) + 'static,
    ) -> Task<()> {
        cx.spawn(async move |this, cx| {
            let got = cx.background_executor().off(move || ask(&Config::load().unwrap_or_default())).await;
            this.update(cx, |this, cx| {
                if let Some(p) = this.picking() {
                    lands(p, got);
                    if p.away() == Some(ErrorKind::Network) && p.asked == 0 {
                        this.ask_again_later(cx);
                    }
                }
                this.look_where_picked_go(cx);
                crate::frames::notify(cx);
            })
            .or_gone();
        })
    }

    /// Where nothing reaches the host, it is asked again until something does.
    fn ask_again_later(&mut self, cx: &mut Context<Self>) {
        let wait = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AWAY).await;
            this.update(cx, |this, cx| {
                // Try again may have reached them since.
                if this.picking().is_some_and(|p| p.away() == Some(ErrorKind::Network)) {
                    this.ask_hosts_again(cx);
                }
            })
            .or_gone();
        });
        if let Some(p) = self.picking() {
            p.asks = vec![wait];
        }
    }

    fn ask_hosts_again(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.picking().filter(|p| p.asked == 0) else { return };
        p.asked = 2;
        let lately = Self::ask_source(
            cx,
            |cfg| lately::lately(cfg).repos,
            |p, all| {
                // It has no place above what stands: what it says goes on the rows there are.
                p.land(Source::Others, offers::worked_in(all))
            },
        );
        let listed = Self::ask_source(cx, |cfg| directory::search(cfg, ""), Self::listed_all);
        if let Some(p) = self.picking() {
            // The one that waited may be what runs this: it is let go once it is over.
            p.asks.extend([lately, listed]);
        }
        crate::frames::notify(cx);
    }

    fn find_named(&mut self, pause: Duration, cx: &mut Context<Self>) {
        let Some(p) = self.picking() else { return };
        let query = p.input.read(cx).text(cx).trim().to_string();
        if query.is_empty() {
            (p.named, p.search) = (None, None);
            crate::frames::notify(cx);
            return;
        }
        // What the last search found narrows with the words until the hosts answer.
        let mut found = p.named.take().map(|n| n.found).unwrap_or_default();
        found.repos.retain(|(_, r)| directory::holds(r, &query));
        p.named = Some(Named { query: query.clone(), found, asking: true });
        let search = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(pause).await;
            let asked = query.clone();
            let found = cx
                .background_executor()
                .off(move || directory::search(&Config::load().unwrap_or_default(), &asked))
                .await;
            this.update(cx, |this, cx| {
                if let Some(p) = this.picking() {
                    p.named = Some(Named { query, found, asking: false });
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        });
        if let Some(p) = self.picking() {
            p.search = Some(search);
        }
        crate::frames::notify(cx);
    }

    fn tick_offer(&mut self, repo: &RepoRef, cx: &mut Context<Self>) {
        let Some(p) = self.picking().filter(|p| !p.adding) else { return };
        if p.is_ticked(repo) {
            p.ticked.retain(|t| !t.repo.same(repo));
            self.look_where_picked_go(cx);
            crate::frames::notify(cx);
            return;
        }
        let Some(offer) = p.offer(repo) else { return };
        let connection = offer.connection().map(str::to_string);
        let (repo, known) = (offer.summary.repo, p.here.clone());
        let began = Some(Instant::now());
        let of = repo.clone();
        let task = cx.spawn(async move |this, cx| {
            let wanted = of.clone();
            let opened = cx
                .background_executor()
                .off(move || {
                    let cfg = Config::load()?;
                    let known =
                        known.unwrap_or_else(|| Arc::new(repositories::on_this_computer(&cfg).checkouts()));
                    let (picked, session) = open_unsaved(&cfg, connection, wanted, &known)?;
                    anyhow::Ok((picked, Arc::new(session)))
                })
                .await;
            let session = opened.as_ref().ok().map(|(_, session)| session.clone());
            this.update(cx, |this, cx| {
                let ticked = this.picking().and_then(|p| p.ticked.iter_mut().find(|t| t.repo.same(&of)));
                if let Some(t) = ticked {
                    t.state = match opened {
                        Ok((picked, session)) => Began::Open { picked: picked.into(), session, rows: None },
                        Err(e) => Began::Failed(format!("{e:#}")),
                    };
                }
                this.save_ticked(cx);
            })
            .or_gone();
            let Some(session) = session else { return };
            let reads = session.clone();
            let rows = cx
                .background_executor()
                .off(move || super::load::read_rows(&reads, Instant::now(), Some(Duration::ZERO)))
                .await;
            this.update(cx, |this, cx| this.ticked_read(&session, began, rows, cx)).or_gone();
        });
        if let Some(p) = self.picking() {
            p.ticked.push(Ticked { repo, began, state: Began::Opening, task });
        }
        self.look_where_picked_go(cx);
        crate::frames::notify(cx);
    }

    /// Kept while the page stands, and home's own once it was added.
    fn ticked_read(
        &mut self,
        session: &Arc<Session>,
        began: Option<Instant>,
        rows: Rows,
        cx: &mut Context<Self>,
    ) {
        if let Some(ix) = self.repos.iter().position(|r| Arc::ptr_eq(&r.session, session)) {
            self.settle_reads(vec![(ix, began, rows)], cx);
            return;
        }
        let ticked = self.picking().into_iter().flat_map(|p| &mut p.ticked);
        for t in ticked {
            if let Began::Open { session: open, rows: had, .. } = &mut t.state
                && Arc::ptr_eq(open, session)
            {
                *had = Some(rows.into());
                return;
            }
        }
    }

    fn tick_all(&mut self, all: &[RepoRef], cx: &mut Context<Self>) {
        let Some(p) = self.picking() else { return };
        let off: Vec<RepoRef> = all.iter().filter(|r| !p.is_ticked(r)).cloned().collect();
        let turn = if off.is_empty() { all.to_vec() } else { off };
        turn.iter().for_each(|repo| self.tick_offer(repo, cx));
    }

    /// Opens those of the ticked ones again, which stay ticked.
    fn open_again(&mut self, which: impl Fn(&Ticked) -> bool, cx: &mut Context<Self>) {
        let Some(p) = self.picking().filter(|p| !p.adding) else { return };
        let again: Vec<RepoRef> = p.ticked.iter().filter(|t| which(t)).map(|t| t.repo.clone()).collect();
        for repo in again.iter().filter(|repo| p.offer(repo).is_some()).cloned().collect::<Vec<_>>() {
            self.tick_offer(&repo, cx);
            self.tick_offer(&repo, cx);
        }
    }

    fn add_ticked(&mut self, cx: &mut Context<Self>) {
        self.open_again(|t| matches!(t.state, Began::Failed(_)), cx);
        let Some(p) = self.picking().filter(|p| !p.adding && !p.ticked.is_empty()) else { return };
        p.adding = true;
        tracing::info!(target: "murdock::ui", repositories = p.ticked.len(), "onboarding: add");
        self.save_ticked(cx);
        crate::frames::notify(cx);
    }

    /// Once Add was pressed and all of them are open: one write to the config, and home.
    fn save_ticked(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.picking().filter(|p| p.adding) else { return };
        if p.ticked.iter().any(|t| matches!(t.state, Began::Opening)) {
            return;
        }
        let picked = p.ticked.iter().filter_map(|t| match &t.state {
            Began::Open { picked, .. } => Some(PickedRepo::clone(picked)),
            _ => None,
        });
        let picked: Vec<PickedRepo> = picked.collect();
        if picked.is_empty() {
            p.adding = false;
            let failed: Vec<String> = p.ticked.iter().filter_map(Ticked::failed).collect();
            failed.into_iter().for_each(|says| self.fail(says));
            crate::frames::notify(cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let saved = cx
                .background_executor()
                .off(move || {
                    Config::pick_repos(&picked)?;
                    Config::load()
                })
                .await;
            this.update(cx, |this, cx| match saved {
                Ok(cfg) => this.ticked_added(cfg, cx),
                Err(e) => {
                    if let Some(p) = this.picking() {
                        p.adding = false;
                    }
                    this.fail(format!("adding the repositories failed: {e:#}"));
                    crate::frames::notify(cx);
                }
            })
            .or_gone();
        })
        .detach();
    }

    fn ticked_added(&mut self, cfg: Config, cx: &mut Context<Self>) {
        let ticked = self.picking().map(|p| std::mem::take(&mut p.ticked)).unwrap_or_default();
        self.connected(cfg.connections());
        self.prefs = cfg;
        let (mut read, mut added) = (Vec::new(), Vec::new());
        for t in ticked {
            if let Some(says) = t.failed() {
                self.fail(says);
            }
            let Began::Open { session, rows, .. } = t.state else { continue };
            if self.repos.iter().any(|r| r.session.repo.same(&session.repo)) {
                continue;
            }
            self.home.listed.welcome(&session.repo);
            let ix = self.repos.len();
            let going =
                Read { last_begun: t.began, reading: Reading::Behind, task: Some(t.task), ..Read::new() };
            self.repos.push(Repo { read: going, ..Repo::of(session) });
            self.name_cut_off(ix, cx);
            added.push(ix);
            read.extend(rows.map(|rows| (ix, t.began, *rows)));
        }
        self.coming_in(added, cx);
        self.close_onboarding(cx);
        self.set_place(super::place::Place::ALL, cx);
        self.ask_identity(cx);
        self.load_t3(cx);
        self.read_agent_line(cx);
        self.rerank(cx);
        if !read.is_empty() {
            self.settle_reads(read, cx);
        }
        self.catch_up_languages(Pace::WhenDue, cx);
        crate::frames::notify(cx);
    }

    fn look_in_folder(&mut self, cx: &mut Context<Self>) {
        self.ask_folder("Look here", "", cx, |this, answer, cx| {
            this.folder_picked(answer, || Config::load().unwrap_or_default(), cx)
        });
    }
    /// What the folder dialog answered, nothing when it was cancelled. `cfg` is read off the main thread.
    fn folder_picked(
        &mut self,
        answer: Option<std::path::PathBuf>,
        cfg: impl FnOnce() -> Config + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = answer else { return };
        cx.spawn(async move |this, cx| {
            let at = folder.clone();
            let (all, checkouts) = cx
                .background_executor()
                .off(move || {
                    let here = repositories::in_folder(&at);
                    (offers::cloned(&cfg(), &here.repositories), here.checkouts())
                })
                .await;
            this.update(cx, |this, cx| {
                if all.is_empty() {
                    let name = home_short(&folder);
                    this.warn(
                        match checkouts.is_empty() {
                            true => format!("There is no clone in {name}"),
                            false => format!("No clone in {name} is of an account that is connected"),
                        },
                        None,
                    );
                }
                let Some(p) = this.picking() else { return };
                let mut known = p.here.as_deref().cloned().unwrap_or_default();
                known.extend(checkouts.iter().cloned());
                p.here = Some(Arc::new(known));
                p.offers.add(Source::Here, all);
                let has_none =
                    |t: &Ticked| !matches!(&t.state, Began::Open { picked, .. } if picked.path.is_some());
                this.open_again(|t| has_none(t) && checkouts.iter().any(|c| c.repo.same(&t.repo)), cx);
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    /// Finds where pictures go in the ticked repositories, or in the offered ones while none is ticked. What was
    /// known stays until the new answer is there.
    fn look_where_picked_go(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.picking().filter(|p| p.stands) else { return };
        let ticked = p.ticked.iter().filter_map(|t| p.offer(&t.repo));
        let mut of: Vec<Offer> = ticked.collect();
        let picked = !of.is_empty();
        if of.is_empty() {
            of = p.offers.all().cloned().collect();
        }
        of.retain(|o| o.repo().provider == Some(ProviderKind::Bitbucket));
        let Some(connection) = of.iter().find_map(|o| o.connection()).map(str::to_string) else {
            // What was said is of repositories nobody picked.
            if picked {
                (p.files, p.files_of, p.files_task) = (None, None, None);
            }
            return;
        };
        let repos: Vec<RepoRef> =
            of.into_iter().filter(|o| o.connection() == Some(&connection)).map(|o| o.summary.repo).collect();
        let mut workspaces: Vec<String> = repos.iter().map(|r| r.workspace.clone()).collect();
        workspaces.sort();
        workspaces.dedup();
        let asks = Some((connection.clone(), workspaces));
        if p.files_of == asks {
            return;
        }
        p.files_of = asks;
        p.files_task = Some(cx.spawn(async move |this, cx| {
            let look = cx.background_executor().off(move || {
                let cfg = Config::load().ok()?;
                let conn = cfg.connection(&connection)?;
                let link = browser::linked();
                Some(Files {
                    goes: goes::look(&conn, link.as_ref(), &repos),
                    on: goes::puts_in_downloads(&conn, link.as_ref()),
                    writable: !cfg.from_env(&conn),
                    connection,
                })
            });
            let files = look.await;
            this.update(cx, |this, cx| {
                if let Some(p) = this.picking() {
                    p.files = files;
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        }));
    }

    pub(super) fn sweep_place(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.picking() {
            p.place.sweep(cx);
        }
    }

    /// One line on where pictures go, its room kept until that is known.
    fn files_line(&self, p: &Picking, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        self.nav.connections.iter().any(goes::has_downloads).then(|| {
            let line =
                div().flex_none().h(px(ROW)).flex().items_center().gap_3().typeset(t, Role::SmallMuted);
            let Some(files) = &p.files else { return line };
            let clipped = div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis();
            let line = line.child(clipped.child(select::label(files.goes.line())));
            if files.goes.fix() == Some(Fix::NewToken) {
                let back = link("files-token", "Back to the token")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.back_to_connect(cx)));
                return line.child(flush(back).debug_selector(|| "files-token".into()));
            }
            if !files.writable {
                return line;
            }
            let says = match files.goes.why_not() {
                Some(Why::Free(_)) => "Choose a place",
                _ => "Change",
            };
            let way = link("files-place", says).raises().on_click(cx.listener(
                |this, _: &ClickEvent, window, cx| {
                    let card = Popup::open(crate::popup::pressed(window), cx);
                    if let Some(p) = this.picking() {
                        p.place.open(card, (), cx);
                    }
                    crate::frames::notify(cx);
                },
            ));
            let card = p.place.drawn(cx).map(|(popup, _)| popup.clone());
            let card = card.map(|popup| crate::ui::popover(t, &popup, self.place_card(files, t, cx)));
            let way = flush(way).debug_selector(|| "files-place".into());
            line.child(div().relative().flex_none().child(way).children(card))
        })
    }

    fn place_card(&self, files: &Files, t: &Theme, cx: &mut Context<Self>) -> Div {
        let (id, on) = (files.connection.clone(), files.on);
        let free = matches!(files.goes.why_not(), Some(Why::Free(_)));
        let tick = (!free).then(|| {
            let row = div().id("files-downloads").flex().items_start().gap_2p5().rounded_sm();
            let about = format!("{} Off, pictures stay on this computer.", goes::WHO);
            let says = crate::settings::widgets::titled(t, crate::settings::PUT_IN_DOWNLOADS, about);
            // grid: the title's middle at the tick's.
            tick_box(t, row, on, crate::settings::PUT_IN_DOWNLOADS).child(says.mt(px(-3.))).on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.pick_downloads(&id, !on, cx);
                    if let Some(p) = this.picking() {
                        p.files_of = None;
                    }
                    this.look_where_picked_go(cx);
                }),
            )
        });
        let id = files.connection.clone();
        let own = "S3, your server, or anywhere else. Your coding agent sets it up.";
        let copy =
            button("files-copy", "Copy prompt").small().outlined().icon(Icon::Copy).on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| this.copy_artifacts_prompt(&id, cx)),
            );
        div().w(px(PLACE_W)).p_3().flex().flex_col().gap_4().children(tick).child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(crate::settings::widgets::titled(t, select::label("Your own place"), own))
                .child(copy),
        )
    }

    pub(super) fn picking_step(
        &self,
        p: &Picking,
        signed_in: Option<&(String, String)>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let lists = format!(
            "{} lists the pull requests of the ones you tick. Nothing is cloned.",
            murdock_core::brand::NAME
        );
        let about = match signed_in {
            Some((host, name)) => format!("Signed in to {host} as {name}. {lists}"),
            None => lists,
        };
        let head = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .typeset(t, Role::Heading)
                    .type_size(Size::Title)
                    .child(select::label("Pick your repositories")),
            )
            .child(div().typeset(t, Role::SmallMuted).child(select::read(about)));
        let on = p.input.read(cx).is_focused();
        let search = div()
            .flex_none()
            .mt_5()
            .h(px(ROW))
            .px_2p5()
            .gap_2()
            .flex()
            .items_center()
            .rounded_md()
            .border_1()
            .border_color(if on { t.border_focused } else { t.border })
            .bg(t.editor)
            .child(icon::draw(Icon::Search, t.text_muted).size(px(icon::SIZE)).flex_none())
            .child(div().flex_1().min_w_0().type_size(Size::List).child(p.input.clone()));
        let list = match (&p.named, p.stands) {
            (Some(named), _) => self.named_list(p, named, t, cx),
            (None, false) => vec![waiting(t, 24, "picking")],
            (None, true) if p.nothing() => {
                return div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(head)
                    .child(search)
                    .child(self.no_repositories(t, cx))
                    .child(self.picking_foot(p, t, cx));
            }
            (None, true) => self.offered(p, t, cx),
        };
        let rows = crate::scroll::y(div().id("picking-rows")).size_full().flex().flex_col().pb_6();
        // The rows reach past the column by their own padding, so that what is in them stands under the field.
        let body = div().relative().flex_1().min_h_0().mt_3().mx(px(-ROW_PAD));
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(head)
            .child(search)
            .child(body.child(rows.children(list)).child(fade(t.background, px(18.))))
            .child(self.picking_foot(p, t, cx))
    }

    fn picking_foot(&self, p: &Picking, t: &Theme, cx: &mut Context<Self>) -> Div {
        let names: Vec<String> = p.ticked.iter().map(|t| t.repo.repo.clone()).collect();
        let n = names.len();
        let add = if n == 0 { "Add".to_string() } else { format!("Add {n}") };
        let files = self.files_line(p, t, cx);
        let rule = div().flex_none().flex().flex_col().border_t_1().border_color(t.border);
        let foot = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .map(|d| if files.is_some() { d.pt_2() } else { d.pt_4() })
            .child(flush(
                button("onboard-back", "Back")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.back_to_connect(cx))),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_right()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .typeset(t, Role::SmallMuted)
                    .child(select::label(murdock_core::text::some(&names, NAMED))),
            )
            .child(
                button("onboard-later", "Not now")
                    .outlined()
                    .shortcut("back")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_onboarding(cx))),
            )
            .child(
                button("onboard-add", add)
                    .primary()
                    .room_for(["Add 99"])
                    .kbd("enter")
                    .kbd_shown(n > 0 && p.named.is_none())
                    .disabled(n == 0)
                    .pressed(p.adding)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.add_ticked(cx))),
            );
        rule.children(files.map(|line| line.mt_2())).child(foot)
    }

    fn no_repositories(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let says = "This account is a member of none. Somebody can add you to one, or you can start with one on this \
                    computer.";
        let local = button("onboard-local", "Open a local repository").outlined().on_click(cx.listener(
            |this, _: &ClickEvent, window, cx| {
                this.close_onboarding(cx);
                this.open_local_form(window, cx);
            },
        ));
        let again = button("onboard-look-again", "Look again")
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.ask_sources(cx)));
        let host = hosts(&self.nav.connections);
        empty_state(t, format!("No repositories on {host} yet"), Some(says.into()), [local, again])
    }

    fn heading(t: &Theme, says: String, first: bool) -> Div {
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .h(px(HEADING))
            .px_2p5()
            .when(!first, |d| d.mt_3())
            .typeset(t, Role::SmallMuted)
            .child(select::label(says))
    }

    fn tick_all_way(
        &self,
        p: &Picking,
        source: Source,
        all: &[Offer],
        cx: &mut Context<Self>,
    ) -> Option<Button> {
        let all: Vec<RepoRef> = all.iter().map(|o| o.repo().clone()).filter(|r| !self.has(r)).collect();
        if source == Source::Others || all.len() < 2 {
            return None;
        }
        let says = match all.iter().all(|r| p.is_ticked(r)) {
            true => "Untick all".to_string(),
            false => format!("Tick all {}", all.len()),
        };
        Some(
            link(("tick-all", source as usize), says)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.tick_all(&all, cx))),
        )
    }

    fn has(&self, repo: &RepoRef) -> bool {
        self.repos.iter().any(|r| r.session.repo.same(repo))
    }

    fn offered(&self, p: &Picking, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let host = hosts(&self.nav.connections);
        let mut out: Vec<AnyElement> = Vec::new();
        for (source, all) in &p.offers.groups {
            let first = out.is_empty();
            let (some, away) = (!out.is_empty(), p.away().filter(|_| *source == Source::Others));
            if all.is_empty() && *source != Source::Here && away.is_none() {
                continue;
            }
            let says = match source {
                Source::Lately => "You worked in these lately".to_string(),
                Source::Here if away_all(p) => format!("On this computer, from {host}"),
                Source::Here if some => "Also on this computer".into(),
                Source::Here => "On this computer".into(),
                Source::Others if away.is_some() => format!("On {host}"),
                Source::Others
                    if some && p.offers.all().any(|o| o.lately.is_some() || o.cloned.is_some()) =>
                {
                    format!("Others on {host}, last changed first")
                }
                Source::Others => format!("On {host}, last changed first"),
            };
            let look = (*source == Source::Here && !all.is_empty()).then(|| {
                link("look-in-folder", "Look in another folder")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.look_in_folder(cx)))
            });
            let head = Self::heading(t, says, first).children(look.map(flush)).child(div().flex_1());
            out.push(head.children(self.tick_all_way(p, *source, all, cx).map(flush)).into_any_element());
            out.extend(all.iter().map(|o| self.offer_row(p, o, t, cx)));
            if all.is_empty() && *source == Source::Here {
                let none = match p.offers.all().any(|o| o.cloned.is_some()) {
                    true => "The clones that were found are listed above.",
                    false if cfg!(target_os = "macos") => {
                        "No clones found. Desktop, Documents and Downloads are not looked in."
                    }
                    false => "No clones found in your home folder.",
                };
                let choose = button("choose-folder", "Choose a folder")
                    .outlined()
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.look_in_folder(cx)));
                out.push(note(t, none, Some(choose)));
            }
            if let Some(why) = away {
                let says = match why {
                    ErrorKind::Network => {
                        "You are offline, so the others cannot be listed. They come by themselves once you are back."
                            .to_string()
                    }
                    ErrorKind::Timeout => format!("{host} did not answer in time, so the others are not listed."),
                    _ => p.listed.errors.join(". "),
                };
                let again = button("ask-again", "Try again")
                    .outlined()
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.ask_hosts_again(cx)));
                out.push(note(t, says, Some(again)));
            } else if *source == Source::Others {
                out.extend(p.listed.errors.iter().map(|e| note(t, e.clone(), None)));
                if p.listed.more {
                    out.push(note(t, "There are more. Find them by name.", None));
                }
            }
        }
        if p.asked > 0 {
            // Where the rows of the next group will stand, under its heading.
            out.push(
                div()
                    .flex_none()
                    .mt_3()
                    .pt(px(HEADING))
                    .child(waiting(t, 3, "picking-more"))
                    .into_any_element(),
            );
        }
        out
    }

    fn named_list(&self, p: &Picking, named: &Named, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let host = hosts(&self.nav.connections);
        let all = p.offers.named(&named.query, &named.found.repos);
        let head = Self::heading(t, format!("On {host}, named like “{}”", named.query), true);
        let mut out = vec![head.into_any_element()];
        out.extend(all.iter().map(|o| self.offer_row(p, o, t, cx)));
        if named.asking {
            out.push(waiting(t, if all.is_empty() { 3 } else { 1 }, "picking-named"));
            return out;
        }
        out.extend(named.found.errors.iter().map(|e| note(t, e.clone(), None)));
        let says = match (all.is_empty(), named.found.more) {
            _ if named.found.silence.why().is_some() => return out,
            (true, _) => format!("No repository you are a member of has “{}” in its name.", named.query),
            (false, true) => "There are more. Type more of the name.".into(),
            (false, false) => return out,
        };
        out.push(note(t, says, None));
        out
    }

    fn offer_row(&self, p: &Picking, offer: &Offer, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let repo = offer.repo().clone();
        let name = repo.full_name();
        let has = self.has(&repo);
        let on = has || p.is_ticked(&repo);
        let RepoSummary { avatar, .. } = &offer.summary;
        let picture = avatar.as_deref().and_then(murdock_core::forge::avatar::cached).map(Arc::from);
        let clipped = || div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis();
        let el = div()
            .id(SharedString::from(format!("pick-{name}")))
            .debug_selector(|| format!("pick {name}"))
            .flex_none()
            .flex()
            .items_center()
            .h(px(ROW))
            .px_2p5()
            .gap_2p5()
            .rounded_lg()
            .on_mouse_down(gpui::MouseButton::Left, select::keep_off)
            .when(!has, |d| d.hover(|s| s.bg(t.ghost_hover)));
        let laptop = offer.cloned.as_ref().map(|path| {
            div()
                .id(SharedString::from(format!("cloned-{name}")))
                .tip(format!("Cloned on this computer, in {}", home_short(path)))
                .child(icon::draw(Icon::Laptop, t.text_muted).size(px(icon::SIZE)))
        });
        let pressed = cx.listener(move |this, _: &ClickEvent, _, cx| this.tick_offer(&repo, cx));
        tick_box(t, el, on, name)
            .off(has)
            .child(repo_mark(&offer.repo().repo, picture.as_ref(), 18.))
            .child(clipped().type_size(Size::List).text_color(t.text).child(offer.repo().repo.clone()))
            .child(clipped().typeset(t, Role::SmallMuted).child(offer.repo().workspace.clone()))
            .child(div().flex_1())
            .child(div().flex_none().whitespace_nowrap().typeset(t, Role::SmallMuted).child(if has {
                "Added".into()
            } else {
                says(offer)
            }))
            .child(div().flex_none().w(px(18.)).flex().justify_center().children(laptop))
            .on_click(pressed)
            .into_any_element()
    }
}

/// Every source but the disk is out of reach.
fn away_all(p: &Picking) -> bool {
    p.away() == Some(ErrorKind::Network)
}

fn link(id: impl Into<gpui::ElementId>, says: impl Into<SharedString>) -> Button {
    button(id, says).tone(Tone::Accent)
}

fn note(t: &Theme, says: impl Into<SharedString>, way: Option<Button>) -> AnyElement {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_2p5()
        .min_h(px(ROW))
        .px_2p5()
        .typeset(t, Role::SmallMuted)
        .child(div().flex_1().min_w_0().child(select::read(says)))
        .children(way)
        .into_any_element()
}

/// Rows of what is still asked for, as wide as names are.
fn waiting(t: &Theme, rows: usize, site: &'static str) -> AnyElement {
    const NAMES: [f32; 6] = [96., 124., 84., 140., 72., 110.];
    let bar = |w: f32| crate::ui::skeleton_block_at(t, site).flex_none().h_2().w(px(w));
    let row = |i: usize| {
        div()
            .flex()
            .items_center()
            .h(px(ROW))
            .px_2p5()
            .gap_2p5()
            .child(div().opacity(0.35).child(crate::ui::checkbox(t, false)))
            .child(bar(18.).h(px(18.)))
            .child(bar(NAMES[i % NAMES.len()]))
            .child(div().flex_1())
            .child(bar(NAMES[(i + 5) % NAMES.len()] / 2.))
            .child(div().w(px(18.)))
    };
    let all = div().flex_none().flex().flex_col().children((0..rows).map(row));
    crate::ui::held_back(site, all).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Load;
    use crate::app::coming::Late;
    use crate::app::line_written_on::git;
    use gpui::{TestAppContext, VisualTestContext};
    use murdock_core::forge::fake::FakeForge;
    use murdock_core::session::HostDown;

    fn offer(name: &str) -> Offer {
        let repo =
            RepoRef { provider: Some(ProviderKind::Bitbucket), workspace: "acme".into(), repo: name.into() };
        Offer::of(vec!["bitbucket".into()], RepoSummary::of(repo))
    }

    /// The second step, over a list of three.
    fn page(cx: &mut TestAppContext) -> (Entity<Main>, &mut VisualTestContext) {
        cx.update(crate::field::init);
        let (main, cx): (_, &mut VisualTestContext) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        main.update_in(cx, |m, window, cx| {
            m.open_onboarding(window, cx);
            let p = m.picking().unwrap();
            (p.asked, p.stands) = (0, true);
            p.asks.clear();
            p.offers = Offers::default();
            p.offers.add(Source::Here, ["api", "web", "ledger"].map(offer).into());
        });
        (main, cx)
    }

    fn connected() -> Config {
        Config::parse("[[connections]]\nprovider = 'bitbucket'\nemail = 'e'\ntoken = 't'\n").unwrap()
    }

    fn names(m: &mut Main) -> Vec<String> {
        m.picking().unwrap().ticked.iter().map(|t| t.repo.repo.clone()).collect()
    }

    #[gpui::test]
    fn ticks_stay_while_the_list_narrows_and_all_go_with_one_press(cx: &mut TestAppContext) {
        let (main, cx) = page(cx);
        let all = ["api", "web", "ledger"].map(|n| offer(n).summary.repo);
        main.update(cx, |m, cx| {
            m.tick_offer(&all[1], cx);
            m.picking().unwrap().input.clone().update(cx, |f, cx| f.set_text("ap", cx));
            m.find_named(Duration::ZERO, cx);
            assert_eq!(names(m), ["web"]);
            m.tick_offer(&all[0], cx);
            assert_eq!(names(m), ["web", "api"], "in the order they were ticked");
            m.tick_all(&all, cx);
            assert_eq!(names(m), ["web", "api", "ledger"], "those that are ticked stay");
            m.tick_all(&all, cx);
            assert!(names(m).is_empty());
        });
    }

    /// The row says nothing until it is known, and Escape puts its card away before the page.
    #[gpui::test]
    fn the_first_run_says_where_pictures_go_once_it_is_known(cx: &mut TestAppContext) {
        let (main, cx) = page(cx);
        main.update(cx, |m, _| {
            m.nav.connections = connected().configured();
            m.onboarding.as_mut().unwrap().step = crate::app::onboarding::Step::Repos;
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("files-place").is_none());
        let known = |goes, on| Files { connection: "bitbucket".into(), goes, on, writable: true };
        main.update(cx, |m, cx| {
            m.picking().unwrap().files = Some(known(Goes::Downloads { free: Vec::new() }, true));
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        let link = cx.debug_bounds("files-place").expect("a way to change it");
        cx.simulate_click(link.center(), gpui::Modifiers::none());
        assert!(main.read_with(cx, |m, _| m.dropdown_open()));
        cx.simulate_keystrokes("escape");
        main.read_with(cx, |m, _| assert!(!m.dropdown_open() && m.onboarding.is_some()));
        main.update(cx, |m, cx| {
            m.picking().unwrap().files = Some(known(Goes::Nowhere(Why::Scope), true));
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("files-place").is_none() && cx.debug_bounds("files-token").is_some());

        // With only a repository of another host ticked, nothing is said of Downloads.
        let mut other = offer("site");
        other.summary.repo.provider = Some(ProviderKind::GitHub);
        let repo = other.summary.repo.clone();
        main.update(cx, |m, cx| {
            m.picking().unwrap().offers.add(Source::Here, vec![other]);
            m.tick_offer(&repo, cx);
            assert!(m.picking().unwrap().files.is_none());
        });
    }

    fn session(dir: &tempfile::TempDir) -> Arc<Session> {
        let git = murdock_core::git::Git::open(dir.path()).unwrap();
        Arc::new(Session::over(git, Arc::new(FakeForge::new(ProviderKind::Bitbucket))).unwrap())
    }

    fn ticked(repo: RepoRef, began: Option<Instant>, state: Began) -> Ticked {
        Ticked { repo, began, state, task: Task::ready(()) }
    }

    fn failed(name: &str) -> Ticked {
        ticked(offer(name).summary.repo, None, Began::Failed("no such repository".into()))
    }

    /// A folder may hold clones, be one itself, hold none, or none of an account; the dialog may be cancelled.
    #[gpui::test]
    fn another_folder_adds_the_clones_in_it(cx: &mut TestAppContext) {
        let (main, cx) = page(cx);
        let home = tempfile::tempdir().unwrap();
        let clone = |at: &str, from: &str| {
            let at = home.path().join(at);
            std::fs::create_dir_all(&at).unwrap();
            for args in [&["init", "-q"][..], &["remote", "add", "origin", from]] {
                git(&at, args, "");
            }
        };
        clone("work/api", "git@bitbucket.org:acme/api.git");
        clone("work/deep/billing", "https://bitbucket.org/acme/billing.git");
        clone("itself", "git@bitbucket.org:acme/itself.git");
        clone("foreign/lib", "git@github.com:else/lib.git");
        std::fs::create_dir_all(home.path().join("empty")).unwrap();

        let here = |m: &mut Main| -> Vec<String> {
            let groups = &m.picking().unwrap().offers.groups;
            let here = groups.iter().find(|(s, _)| *s == Source::Here).unwrap();
            here.1.iter().map(|o| o.repo().repo.clone()).collect()
        };
        let before = main.update(cx, |m, _| here(m));
        let mut pick = |folder: Option<&str>| {
            let answer = folder.map(|f| home.path().join(f));
            main.update(cx, |m, cx| m.folder_picked(answer, connected, cx));
            cx.run_until_parked();
            main.update(cx, |m, _| {
                let new = here(m).into_iter().filter(|n| !before.contains(n)).collect::<Vec<_>>();
                (new, m.history.activity.iter().map(|a| a.text.to_string()).collect::<Vec<_>>())
            })
        };
        assert_eq!(pick(None), (vec![], vec![]), "cancelled");
        let (new, said) = pick(Some("empty"));
        assert!(new.is_empty() && said.len() == 1 && said[0].starts_with("There is no clone in"), "{said:?}");
        let (new, said) = pick(Some("foreign"));
        assert!(
            new.is_empty() && said.last().unwrap().ends_with("is of an account that is connected"),
            "{said:?}"
        );
        assert_eq!(pick(Some("work")).0, ["billing"], "api is offered already");
        assert_eq!(pick(Some("itself")).0, ["billing", "itself"]);
        main.update(cx, |m, _| {
            let billing = m.picking().unwrap().offers.all().find(|o| o.repo().repo == "billing").unwrap();
            assert_eq!(billing.cloned, Some(home.path().join("work/deep/billing")));
        });
    }

    /// What was opened without its clone is opened again once a folder holds it, and only that.
    #[gpui::test]
    fn a_clone_found_after_the_tick_is_the_ones_that_is_added(cx: &mut TestAppContext) {
        let (main, cx) = page(cx);
        let home = tempfile::tempdir().unwrap();
        for args in [&["init", "-q"][..], &["remote", "add", "origin", "git@bitbucket.org:acme/api.git"]] {
            git(home.path(), args, "");
        }
        let session = session(&home);
        let opened = |name: &str, path: Option<&str>| {
            let picked =
                PickedRepo { path: path.map(Into::into), ..PickedRepo::of(offer(name).summary.repo) };
            let repo = picked.repo.clone();
            ticked(repo, None, Began::Open { picked: picked.into(), session: session.clone(), rows: None })
        };
        let opening = |m: &mut Main| -> Vec<String> {
            let all = m.picking().unwrap().ticked.iter();
            all.filter(|t| matches!(t.state, Began::Opening)).map(|t| t.repo.repo.clone()).collect()
        };
        for (path, again) in [(None, vec!["api"]), (Some("/code/api"), vec![])] {
            main.update(cx, |m, cx| {
                m.picking().unwrap().ticked = vec![opened("api", path), opened("web", None)];
                m.folder_picked(Some(home.path().into()), connected, cx);
            });
            // Until the folder was looked in, and no longer: the opening itself is not what this is about.
            for _ in 0..200 {
                if main
                    .update(cx, |m, _| m.picking().unwrap().here.take().is_some_and(|here| !here.is_empty()))
                {
                    break;
                }
                cx.executor().tick();
                std::thread::sleep(Duration::from_millis(5));
            }
            main.update(cx, |m, _| {
                assert_eq!(opening(m), again);
                assert_eq!(names(m).len(), 2);
            });
        }
    }

    #[gpui::test]
    fn when_none_could_be_opened_the_step_stays_with_its_ticks(cx: &mut TestAppContext) {
        let (main, cx) = page(cx);
        main.update(cx, |m, cx| {
            let p = m.picking().unwrap();
            p.adding = true;
            p.ticked = vec![failed("api")];
            m.save_ticked(cx);
            assert_eq!(names(m), ["api"]);
            assert!(!m.picking().unwrap().adding);
            m.add_ticked(cx);
            let p = m.picking().unwrap();
            assert!(p.adding && matches!(p.ticked[0].state, Began::Opening), "Add tries it again");
        });
    }

    #[test]
    fn a_repository_says_only_what_its_host_told() {
        let l = |provider, open, merged: Option<&str>| {
            worked(&Lately {
                repo: RepoRef { provider: Some(provider), workspace: "acme".into(), repo: "api".into() },
                open,
                merged: merged.map(Into::into),
                reviewed: None,
            })
        };
        let at = Some("2024-03-01T10:00:00Z");
        assert_eq!(l(ProviderKind::GitHub, 2, at), "2 of yours open");
        assert_eq!(l(ProviderKind::GitHub, 0, at), "Yours merged in 2024");
        assert_eq!(
            l(ProviderKind::Bitbucket, 0, at),
            "Yours changed in 2024",
            "it does not say when it merged"
        );
        assert_eq!(l(ProviderKind::GitLab, 0, None), "You review here", "a reviewer may not have looked yet");
    }

    /// Home is there at once. What was read goes in, what is still read lands later, and what failed is said.
    #[gpui::test]
    fn add_takes_what_was_read_and_waits_for_nothing(cx: &mut TestAppContext) {
        let (main, cx) = page(cx);
        let dirs = [(); 3].map(|_| tempfile::tempdir().unwrap());
        let [read, late, silent] = [&dirs[0], &dirs[1], &dirs[2]].map(|dir| {
            git(dir.path(), &["init", "-q"], "");
            session(dir)
        });
        let opened = |session: &Arc<Session>, rows| {
            let picked = PickedRepo::of(session.repo.clone()).into();
            let state = Began::Open { picked, session: session.clone(), rows };
            ticked(session.repo.clone(), Some(Instant::now()), state)
        };
        main.update_in(cx, |m, window, cx| {
            let t = *Theme::of(window);
            m.repos_are(Vec::new());
            m.picking().unwrap().ticked = vec![
                opened(&read, Some(Rows::of(Ok(Vec::new())).into())),
                failed("gone"),
                opened(&late, None),
                opened(&silent, Some(Rows::of_git_alone(ErrorKind::Timeout).into())),
            ];
            m.ticked_added(Config::default(), cx);
            assert!(m.onboarding.is_none());
            let is = |m: &Main| m.repos.iter().map(|r| r.read.ready().is_some()).collect::<Vec<_>>();
            assert_eq!(is(m), [true, false, true]);
            assert!(matches!(m.repos[1].read.state, Load::Loading));

            let began = m.repos[1].read.last_begun;
            m.ticked_read(&late, began, Rows::of(Ok(Vec::new())), cx);
            assert_eq!(is(m), [true, true, true]);

            m.list_opened_again();
            let has = |ix| m.home.coming.has(ix);
            assert_eq!([has(0), has(1), has(2)], [false, false, true], "of the last one git alone was read");
            let says = m.late(2, 0);
            assert!(
                matches!(&says, Some(Late::Failed(why)) if why.ends_with("did not answer in time")),
                "{says:?}"
            );
            assert!(!m.some_wait_for_a_network());

            let began = m.repos[2].read.last_begun;
            m.ticked_read(&silent, began, Rows::of_git_alone(ErrorKind::Network), cx);
            m.ticked_read(&read, m.repos[0].read.last_begun, Rows::of(Ok(Vec::new())), cx);
            assert!(!m.notices.is_offline() && m.some_wait_for_a_network(), "another one answers");
            assert!(m.alone_lines(&t, cx).is_empty() && m.line_tells(2), "its own line says it");

            // Once it was read its line is a row like any other, so what stops later is said over the list.
            m.ticked_read(&silent, m.repos[2].read.last_begun, Rows::of(Ok(Vec::new())), cx);
            assert!(m.home.coming.has(2) && !m.line_tells(2));
            let said = "no answer".into();
            let down = HostDown { said, kind: ErrorKind::Timeout, read_at: Some(1) };
            m.repos[2].offline = Some(down);
            assert_eq!(m.alone_lines(&t, cx).len(), 1);
        });
    }
}
