use crate::off::Off;
use crate::typo::{Role, Size, Typeset};
use std::collections::HashSet;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use gpui::{
    AnyElement, ClickEvent, Context, Div, FocusHandle, KeyContext, MouseButton, SharedString, Subscription,
    Task, Window, div, prelude::*, px,
};
use murdock_core::config::Config;
use murdock_core::forge::{ErrorKind, MergeStrategy};
use murdock_core::git::RepoStamp;
use murdock_core::stack::{BranchInfo, BranchStatus, Hop};
use murdock_core::usage::Stats;

use crate::change::Change;
use crate::diffview::{DiffView, Side};
use crate::history::Trail;
use crate::icon::Icon;
use crate::keys;
use crate::peek;
use crate::select::{self};
use crate::session::{Session, connect_all};
use crate::settings::Settings;
use crate::theme::*;
use crate::ui::*;
use crate::{
    Back, CloseWindow, CommentHere, CopyFrame, CycleSpeed, ExpandAbove, ExpandBelow, ExpandFile, FileMenu,
    FindNext, FindOpen, FindPrev, FocusPane, FocusTabs, FoldFolder, FullScreen, GoBack, GoForward, GoTab,
    Look, NextFile, NextHunk, NextTab, NextThread, Open, OpenFolder, OpenLink, OpenPalette, PlayPause,
    PrevFile, PrevHunk, PrevTab, PrevThread, Refresh, ReopenTab, RepoAfter, RepoBefore, SearchFiles,
    SeekBack, SeekForward, ShowKeys, Strike, StrikeRedo, StrikeUndo, ToStart, ToggleArtifacts, Walk,
    WalkLine,
};

const TAB_GAP: f32 = 6.;

const ACTIVITY_KEEP: usize = 200;

pub(crate) use home::SHEET_GAP;
pub(crate) use menu::comment_body;
pub(crate) use picking::worked;
pub(crate) use place::Kept;
pub(crate) use selector::{ITEM_H, move_to};

pub(crate) mod about;
mod access;
mod activity;
mod alone;
pub(crate) mod artifact_page;
mod asked;
pub(crate) mod bases;
mod bench;
mod bring;
#[cfg(test)]
mod by_keys;
mod code;
mod coming;
mod comments;
#[cfg(test)]
mod commit_page;
mod commitswitch;
mod composer;
mod decline;
pub(crate) mod detail;
pub(crate) mod diagrams;
mod diff;
mod exact_ask;
mod film;
mod filter;
#[cfg(test)]
mod find_place;
mod flowcard;
mod follow;
mod foot;
mod groups;
mod guess;
mod handoff;
#[cfg(test)]
mod hidden_worktrees;
mod home;
mod in_step;
mod keyboard;
pub(crate) mod lab;
mod landing;
pub(crate) mod languages;
mod library_code;
#[cfg(test)]
mod line_written_on;
mod links;
mod list;
#[cfg(test)]
mod list_keys;
mod load;
#[cfg(test)]
mod long_lines;
mod media;
mod menu;
mod mergeasked;
mod no_clone;
#[cfg(test)]
mod nobody_there;
mod offer;
mod offline;
mod onboarding;
mod ops;
#[cfg(test)]
mod out_of_sight;
mod own_tool;
mod palette;
mod pasted;
mod path;
mod people;
mod picking;
mod place;
mod player;
#[cfg(test)]
mod refresh_keeps;
use player::Player;
#[cfg(test)]
mod long_lists;
mod related;
mod reload;
mod rename;
mod repo_row;
mod reports;
mod repository;
mod review;
mod row;
mod runner;
mod saving;
mod selector;
#[cfg(test)]
mod selects;
mod setup;
mod splash;
mod split;
mod stackbuilds;
mod stackcard;
mod stackhelp;
mod stackrun;
mod stacksetup;
mod stackswitch;
mod state;
mod stats;
#[cfg(test)]
mod steps;
mod strip;
mod swipe;
mod t3hand;
pub(crate) mod tables;
mod tabs;
mod tags;
mod tasks;
#[cfg(test)]
mod text_comes_back;
mod threads;
mod toasts;
mod top;
mod turn;
mod undo;
mod unpicked;
mod unsaved;
mod update;
mod viewer;
mod waiting;
mod way_back;
#[cfg(test)]
mod worktree_page;
mod writing;

use activity::Note;
use composer::Composer;
use detail::artifacts::Zoom;
pub use detail::counts;
use list::Row;
pub use menu::MenuFor;
use murdock_core::stack::deed::Act;
use murdock_kit::{control, dialog};
pub use offer::{Answered, Suggests, load_suggestions};
use ops::StackOp;
use people::{Members, ReviewerPick};
use runner::Ops;
use tabs::{CLOSED_KEPT, DetailKey, Tab};

pub enum Load<T> {
    Loading,
    Failed(String),
    Ready(T),
}

impl<T> Load<T> {
    fn ready(&self) -> Option<&T> {
        match self {
            Load::Ready(v) => Some(v),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    No,
    Behind,
    OutdatedByWrite,
}

pub struct Read<T> {
    state: Load<T>,
    reading: Reading,
    task: Option<Task<()>>,
    stamp: Option<RepoStamp>,
    last_begun: Option<std::time::Instant>,
    settled: Option<std::time::Instant>,
    /// When the read began that gave what is held.
    as_of: Option<std::time::Instant>,
    /// Why the host said nothing about it, where the read failed for that.
    silence: Option<ErrorKind>,
}

const PLACEHOLDER_DEADLINE: Duration = Duration::from_secs(30);

impl<T> Read<T> {
    fn new() -> Self {
        Self {
            state: Load::Loading,
            reading: Reading::No,
            task: None,
            stamp: None,
            last_begun: None,
            settled: None,
            as_of: None,
            silence: None,
        }
    }

    fn held(state: Load<T>) -> Self {
        Self { state, ..Read::new() }
    }

    fn start(&mut self, stamp: Option<RepoStamp>) {
        self.stamp = stamp;
        self.last_begun = Some(std::time::Instant::now());
        if self.reading != Reading::OutdatedByWrite {
            self.reading = Reading::Behind;
        }
    }

    fn settle(&mut self, state: Load<T>) {
        self.hold(state);
        self.as_of = self.last_begun;
        self.landed();
        self.settled = Some(std::time::Instant::now());
    }

    fn hold(&mut self, state: Load<T>) {
        self.silence = None;
        self.state = state;
    }

    /// The host said nothing about it.
    fn unheard(&self) -> Option<ErrorKind> {
        self.silence.filter(|_| matches!(self.state, Load::Failed(_)))
    }

    fn landed(&mut self) {
        self.reading = Reading::No;
    }

    fn outdated_by_write(&mut self) {
        self.reading = Reading::OutdatedByWrite;
        self.last_begun = Some(std::time::Instant::now());
    }

    fn placeholders_overdue(&self) -> bool {
        self.reading == Reading::OutdatedByWrite
            && self.last_begun.is_some_and(|t| t.elapsed() >= PLACEHOLDER_DEADLINE)
    }

    fn reading(&self) -> bool {
        self.reading != Reading::No
    }

    fn overtaken(&self, started: Option<std::time::Instant>) -> bool {
        self.last_begun != started
    }

    /// Whether what a read brings that began at `from` is newer than what is held.
    fn older_than(&self, from: std::time::Instant) -> bool {
        self.as_of.is_none_or(|held| held < from)
    }

    fn untouched(&self) -> bool {
        self.last_begun.is_none()
    }

    fn ready(&self) -> Option<&T> {
        self.state.ready()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepAction {
    OpenFile {
        step: usize,
        file: usize,
    },
    CloseFile {
        step: usize,
        file: usize,
    },
    ToggleDir {
        step: usize,
        row: usize,
    },
    Focus(usize),
    Pressed(usize),
    /// The press is over, on the editor or off it.
    Released {
        step: usize,
        inside: bool,
    },
    PickTab {
        step: usize,
        file: usize,
    },
    MoveTab {
        step: usize,
        to: murdock_kit::order::Move,
    },
    /// The edge is grabbed at this place of the window.
    Grab {
        grip: crate::page::Grip,
        at: (i32, i32),
    },
    /// The code alone, filling the window.
    Fill,
    ResetSize(crate::page::Grip),
    FindStep(usize, isize),
    Browse {
        whole_repo: bool,
    },
    OpenPath(SharedString),
    FindClose(usize),
    FindToggle(usize, crate::find::Opt),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    Overview,
    Files,
}

pub type Handler<A> = Arc<dyn Fn(&A, &mut Window, &mut gpui::App)>;

#[derive(Debug, Clone, Copy)]
pub enum LineDrag {
    Start { ix: usize, extend: bool, write: bool },
    Over { ix: usize, pressed: bool },
    End,
    Stop,
}

use murdock_core::text::plural;

static SHORTCUTS: OnceLock<crate::keys::Keyboard> = OnceLock::new();

pub fn set_shortcuts(keyboard: crate::keys::Keyboard) {
    let _ = SHORTCUTS.set(keyboard);
}

fn keyboard_set() -> &'static crate::keys::Keyboard {
    SHORTCUTS.get_or_init(|| crate::keys::read(crate::keys::Os::current(), &Default::default()))
}

/// The key to show for an act of the table (`keys.rs`), if it has one.
pub(crate) fn shortcut(name: &str) -> Option<String> {
    let bound = keyboard_set().bound.iter().find(|b| b.name == name);
    debug_assert!(bound.is_some(), "no shortcut is called {name}");
    bound?.keys.first().cloned()
}

/// The same in a sentence.
pub(crate) fn pressing(name: &str) -> String {
    shortcut(name).map_or_else(|| format!("the key you give {name}"), |key| crate::keys::pretty(&key))
}

fn sentence(says: &str) -> SharedString {
    murdock_core::notice::capitalised(says).into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileAction {
    Expand { file: usize, hunk: usize, above: bool },
    ExpandFile { file: usize },
}

macro_rules! layers {
    ($($layer:ident),* $(,)?) => {
        /// What can be up over the page. Those of a dialog stop the page behind them.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum Layer { $($layer),* }

        impl Layer {
            /// The one on top first.
            const ALL: &[Layer] = &[$(Layer::$layer),*];
        }
    };
}

layers! {
    Dropdown, Menu, TableCell,
    Asked, Onboarding, Viewer, DemoFull, TableFull, Palette, Keys, Opening, About, Report, Review, Rewrite, Decline,
    Words,
    StackSetup, Leave, FlowCard, Merge,
    Peek, ReviewerPick, Against, Reviewer, Composer,
}

impl Layer {
    fn is_dialog(self) -> bool {
        (Layer::Asked as usize..=Layer::Merge as usize).contains(&(self as usize))
    }
}

pub struct Main {
    pub focus: FocusHandle,
    repos: Repos,
    ops: Ops,
    prefs: murdock_core::config::Config,
    menu: crate::menu::Shown<Vec<menu::Entry>>,
    refreshed: Option<std::time::Instant>,
    reload: Option<reload::Reload>,
    /// What a press asked for that was on its way, to be read once more when it came.
    owed: reload::Parts,
    saw: std::collections::HashSet<u64>,
    watching_seen: bool,
    composer: Option<Composer>,
    sheet: murdock_kit::dialog::Held<review::Sheet>,
    /// What the review lists, and whether it is on its way.
    sheet_drawn: crate::popup::Kept<(Vec<review::Item>, bool)>,
    reviews_out: Vec<(DetailKey, Vec<review::Item>, Option<murdock_core::forge::Verdict>)>,
    pending_review: Option<(DetailKey, Option<murdock_core::forge::Verdict>)>,
    choosing: Option<review::Choosing>,
    /// What was chosen in the review whose comment is looking for its lines.
    chosen: Option<(DetailKey, review::Choice)>,
    deleting: Vec<composer::Deleting>,
    drafts: writing::DraftFiles,
    saves: saving::Saves,
    members: Members,
    default_reviewers: asked::Defaults,
    reviewer_pick: crate::menu::Shown<ReviewerPick>,
    against: crate::menu::Shown<detail::tag::AgainstPick>,
    onboarding: Option<onboarding::Onboarding>,
    asks: bring::Asks,
    pub(crate) settings: Option<Settings>,
    tabs: Vec<Tab>,
    active: Option<usize>,
    pub(crate) languages: languages::Languages,
    updates: update::Updates,
    update_card: update::UpdateCard,
    reports: reports::Reports,
    about: murdock_kit::dialog::Held<about::About>,
    _appearance: Subscription,
    _activation: Subscription,
    _focus_lost: Subscription,
    home: state::Home,
    /// The card of a row, which of them by its place in the list.
    related: crate::hover::Hover,
    nav: state::Nav,
    swiping: swipe::Swiping,
    catalog: state::Catalog,
    offers: state::Offers,
    who: state::Who,
    history: state::History,
    notices: state::Notices,
    frames: state::Frames,
    running: state::Running,
    cards: state::Cards,
    reading: state::OnScreen,
    code: state::Code,
    peeking: state::Peeking,
    editing: state::Editing,
    agents: state::Agents,
    links: state::Links,
    media: state::Media,
    window: state::WindowState,
    diagrams: diagrams::Held,
}

#[derive(Default)]
struct Repos(Vec<Repo>);

impl std::ops::Deref for Repos {
    type Target = Vec<Repo>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Repos {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

struct Repo {
    session: Arc<Session>,
    branch: Option<Arc<BranchStatus>>,
    hop: Option<Hop>,
    read: Read<Vec<BranchInfo>>,
    tidying: bool,
    outside: load::OutsideWatch,
    offline: Option<murdock_core::session::HostDown>,
    /// Its pull requests' shared facts, once each: its rows and pages are drawn from them
    /// (`Main::land`, `Main::draw_prs`).
    facts: guess::Facts,
}

impl Repo {
    fn of(session: Arc<Session>) -> Self {
        Repo {
            session,
            branch: None,
            hop: None,
            read: Read::new(),
            tidying: false,
            outside: load::OutsideWatch::default(),
            offline: None,
            facts: Default::default(),
        }
    }
}

#[derive(Clone)]
enum AgentPrompt {
    Error(String),
    /// A conflict: what an agent is told of it, and what a person does.
    FixBrief(String, Box<murdock_core::flow::ByHand>),
}

impl AgentPrompt {
    fn to_resolve(next: &murdock_core::flow::Next) -> Option<Self> {
        match next {
            murdock_core::flow::Next::Resolve { brief, by_hand } => {
                Some(AgentPrompt::FixBrief(brief.clone(), by_hand.clone()))
            }
            _ => None,
        }
    }

    fn text(&self) -> &str {
        match self {
            AgentPrompt::Error(t) | AgentPrompt::FixBrief(t, _) => t,
        }
    }
}

#[derive(Clone)]
struct Activity {
    prompt: Option<AgentPrompt>,
    when: SharedString,
    text: SharedString,
    failed: bool,
    /// The host has not answered yet. Nothing failed: the line is said in the colour of a warning.
    waits: bool,
    resume: Option<Resume>,
    /// The lines of it that say what was left, and are no failure.
    left: Vec<String>,
    /// The merge it says of that it stopped, which Open shows.
    merge: Option<(murdock_core::config::RepoRef, u64)>,
}

impl Activity {
    fn from_note(n: &Note) -> Self {
        Self {
            prompt: n.prompt().map(AgentPrompt::Error),
            when: n.when().into(),
            text: n.text.clone().into(),
            failed: n.failed,
            waits: false,
            resume: None,
            left: Vec::new(),
            merge: n.merge.clone(),
        }
    }
}

#[derive(Clone)]
enum Resume {
    Op(usize, StackOp),
    Merge {
        repo: usize,
        pr: u64,
    },
    /// The sync that a merge left for a person to ask for.
    CleanUp {
        repo: usize,
        branch: String,
    },
    Push {
        repo: usize,
        branch: (String, Option<String>),
        draft: bool,
        stack: bool,
    },
    Undo {
        repo: usize,
        what: String,
        entry: Box<murdock_core::git::journal::Entry>,
    },
    Settings,
    Token(String),
}

impl Resume {
    fn label(&self) -> &'static str {
        match self {
            Resume::Op(_, StackOp::Agree(deed)) => match deed.act {
                Act::Move { .. } => "Move it",
                Act::Close { .. } => "Close it",
            },
            Resume::Op(..) | Resume::Push { .. } | Resume::Merge { .. } => "Resume",
            Resume::CleanUp { .. } => "Clean up",
            Resume::Undo { entry, .. } => entry.undo_label(),
            Resume::Settings => "Open settings",
            Resume::Token(id) => token_fix(id),
        }
    }
}

fn token_fix(id: &str) -> &'static str {
    murdock_core::forge::expiry::expired(id).map_or("Review permissions", |e| e.fix())
}

pub(crate) trait OrGone {
    fn or_gone(self);
}

impl<T> OrGone for anyhow::Result<T> {
    #[track_caller]
    fn or_gone(self) {
        if let Err(e) = self {
            tracing::debug!(target: "murdock::ui", "{}: not delivered, the window is gone ({e})", std::panic::Location::caller());
        }
    }
}

impl crate::app::Repos {
    pub(in crate::app) fn session(&self, repo: usize) -> Option<Arc<Session>> {
        self.get(repo).map(|r| r.session.clone())
    }
}

impl Main {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let entity = cx.entity();
        cx.on_app_quit(|this, cx| {
            this.keep_for_good(cx);
            this.saves.finish();
            this.media.film = None;
            async {}
        })
        .detach();
        let closing = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            closing
                .update(cx, |this, cx| {
                    this.keep_for_good(cx);
                    this.may_leave(cx)
                })
                .unwrap_or(true)
        });
        let appearance = window
            .observe_window_appearance(move |_, cx| entity.update(cx, |_, cx| crate::frames::notify(cx)));
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            this.window.enter.window_changed();
            this.window_turned(window.is_window_active(), cx);
        });
        let focus_lost = cx.on_focus_lost(window, |this, window, cx| {
            this.window.keyboard.lost();
            window.focus(&this.focus, cx);
            // gpui draws no frame for this, and the one that is up was judged with the field that is gone.
            crate::field::once_drawn(window, cx, |this, window, cx| {
                this.settle_keyboard(window, cx);
                crate::frames::notify(cx);
            });
        });
        Self::follow_links(cx);
        let list_filter = filter::ListFilter::new(window, cx);
        let focus = cx.focus_handle();
        let keyboard = keyboard::watch(&focus, window, cx);
        let mut this = Self {
            focus,
            repos: Repos::default(),
            ops: Ops::default(),
            prefs: Config::default(),
            menu: Default::default(),
            refreshed: None,
            reload: None,
            owed: Default::default(),
            saw: Default::default(),
            watching_seen: false,
            composer: None,
            sheet: Default::default(),
            sheet_drawn: Default::default(),
            reviews_out: Vec::new(),
            pending_review: None,
            choosing: None,
            chosen: None,
            deleting: Vec::new(),
            drafts: Default::default(),
            saves: Default::default(),
            members: Default::default(),
            default_reviewers: Default::default(),
            reviewer_pick: Default::default(),
            against: Default::default(),
            onboarding: None,
            settings: None,
            tabs: Vec::new(),
            active: None,
            languages: Default::default(),
            updates: Default::default(),
            update_card: update::UpdateCard::new(cx),
            reports: Default::default(),
            about: Default::default(),
            asks: Default::default(),
            _appearance: appearance,
            _activation: activation,
            _focus_lost: focus_lost,
            related: crate::hover::Hover::at_rest(),
            home: state::Home {
                list: Read::new(),
                boot: Some("Opening repositories".into()),
                list_filter,
                unsent: Default::default(),
                unsent_laid: Default::default(),
                list_read_at: None,
                list_age_shown: String::new(),
                cursor: murdock_kit::list::Cursor::new(),
                scroll: gpui::ScrollHandle::new(),
                front: false,
                over: false,
                mark: None,
                menu_of: None,
                placed: Default::default(),
                placed_of: None,
                agent_line: false,
                how_to_sign_in: None,
                coming: Default::default(),
                home_repos: list::HomeRepos::default(),
                favourites: Vec::new(),
                order: Default::default(),
                listed: Default::default(),
                row: Default::default(),
                counts: Vec::new(),
                top: Vec::new(),
                more: Default::default(),
                more_stands: Default::default(),
                picker: Default::default(),
                end: Default::default(),
                unpicked: Vec::new(),
                builds: Default::default(),
            },
            nav: state::Nav {
                place: selector::Place::ALL,
                connection_scope: None,
                kept: crate::window_state::kept(),
                connections: Vec::new(),
                hops: Vec::new(),
                ahead: Vec::new(),
                visits: 0,
                before_settings: None,
                stack: Default::default(),
                commits: Default::default(),
                strip_gone: Default::default(),
            },
            swiping: swipe::Swiping::new(window, cx),
            catalog: state::Catalog {
                directory: Vec::new(),
                directory_task: None,
                directory_loading: false,
                directory_error: None,
                opening_repo: None,
                cloning: None,
            },
            offers: state::Offers {
                answered: crate::window_state::answered(),
                all_offers: false,
                offer_pending: None,
                offers_hidden: 0,
            },
            who: state::Who {
                me: None,
                logos: std::collections::HashMap::new(),
                identity_asked: None,
                repo_logos: std::collections::HashMap::new(),
                pictures_asked: HashSet::new(),
            },
            history: state::History {
                activity: Vec::new(),
                activity_seq: 0,
                history_tab: false,
                history_view: false,
                running_open: Default::default(),
                working: None,
                closed: Trail::new(CLOSED_KEPT),
                stats: Stats::default(),
                hovered_day: None,
            },
            notices: state::Notices {
                toasts: Default::default(),
                held: None,
                unseen: None,
                offered: Vec::new(),
                told_expired: HashSet::new(),
                hid_expired: HashSet::new(),
                offline: None,
            },
            frames: state::Frames {
                renders: 0,
                looped: 0,
                renders_since: std::time::Instant::now(),
                tick_owed: false,
            },
            running: state::Running {
                untidied: Vec::new(),
                stack_setup: Default::default(),
                rewrite: Default::default(),
                decline: Default::default(),
                whys: Vec::new(),
                words: None,
                words_drawn: Default::default(),
                rewrite_ok: None,
                queue: Vec::new(),
                queued: 0,
                fronts: vec![None],
                sending: Default::default(),
                op_started: None,
                op_repo: None,
                op_context: None,
                rows_here: false,
                within: in_step::WITHIN,
                way_back: None,
                budget_warned: false,
                limited_until: None,
                merge: Default::default(),
                merge_strategy: MergeStrategy::Squash,
                pending_merge: None,
                merge_anew: None,
                nothing_merged: None,
                ask_again: None,
                held_posts: Vec::new(),
                pending_fold: None,
                follow: follow::Follow::default(),
            },
            cards: state::Cards {
                flow_card: None,
                flow_drawn: Default::default(),
                cards_behind: Vec::new(),
                stopped: Vec::new(),
                card_seq: 0,
                guesses: guess::Guesses::default(),
                runs: Vec::new(),
                leaving: false,
                leave_drawn: Default::default(),
                asked: Vec::new(),
                asked_seq: 0,
            },
            reading: state::OnScreen {
                detail_key: None,
                detail: None,
                detail_view: DiffView::new(),
                pane: Pane::Overview,
                rereading: None,
                moved_on: None,
                refused: None,
                kept: Vec::new(),
                trunks: Default::default(),
                prefetch: None,
                stack_help: crate::hover::Hover::soon(),
                kinds_hover: crate::hover::Hover::soon(),
                merge_hover: crate::hover::Hover::soon(),
                merge_card: None,
                rules: Vec::new(),
                early: None,
                laid: Default::default(),
                newer: Default::default(),
                description_whole: false,
                link_copied: (0, false),
                arts: Default::default(),
                nav: threads::Nav::new(cx),
                threads_read: Default::default(),
                thread_open: None,
                window_w: 0.,
                window_h: 0.,
                page_w: 0.,
                person_open: Default::default(),
                person_drawn: Default::default(),
                takes_along: None,
                missed: None,
            },
            code: state::Code {
                drag: None,
                lines: None,
                at: None,
                hovered_line: None,
                writes: false,
                among: None,
                strikes: None,
                selection: None,
                before: (None, None),
                in_texts: None,
                link_over: None,
                focus_tree: false,
            },
            peeking: state::Peeking {
                peek: Default::default(),
                index: Default::default(),
                index_used: None,
                peek_lookup: None,
                peek_colouring: None,
                peek_tool: None,
                peek_code: None,
                by_itself: Default::default(),
                told_of: Default::default(),
            },
            editing: state::Editing {
                pr_edit: None,
                unsaved: Vec::new(),
                edit_inserts: Vec::new(),
                discarding: false,
                picked_picture: None,
                table_cell: None,
                table_full: Default::default(),
                rename: None,
                media_note: None,
            },
            agents: state::Agents { t3: Arc::default(), resolving: Vec::new() },
            links: state::Links {
                pending_open: None,
                pending_link: None,
                held: Vec::new(),
                pending_reveal: None,
                pending_land: Default::default(),
                link_bases: Vec::new(),
                opening: Default::default(),
            },
            media: state::Media {
                film: None,
                film_ticking: false,
                film_full: false,
                film_engaged: false,
                viewer: None,
                page: None,
                pages: Default::default(),
            },
            window: state::WindowState {
                handle: window.window_handle(),
                focus_read: None,
                last_input: std::time::Instant::now(),
                window_active: true,
                missed: false,
                enter: crate::held::Enter::watch(window, cx),
                _escape: crate::drag::watch(window, cx),
                keyboard,
                switch: cx.focus_handle(),
                hangs: None,
                bare_keys: false,
                on_page: false,
                by_keys: false,
                fullscreen: false,
                keys_open: false,
                keys_scroll: Default::default(),
                palette: None,
                palette_generation: 0,
            },
            diagrams: Default::default(),
        };
        let opening = cx.background_executor().off(read_connected);
        cx.spawn_in(window, async move |this, cx| {
            let opened = opening.await;
            crate::boot::mark("opened");
            this.update_in(cx, |this, window, cx| {
                let n = opened.opened.as_ref().map(|o| o.sessions.len()).unwrap_or(0);
                this.home.boot = (n > 0).then(|| {
                    format!("Reading {n} {}", if n == 1 { "repository" } else { "repositories" }).into()
                });
                if let Err(reason) = this.connect_with(opened, cx) {
                    this.home.boot = None;
                    crate::boot::finish(0, 0);
                    this.open_settings(Some(reason), window, cx);
                }
                // Else once the first rows are there: nothing is told before.
                if this.home.boot.is_none() {
                    this.tell_wrong_keys();
                }
                this.start_watch(cx);
                this.read_unpicked(cx);
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
        this.start_links(cx);
        this.watch_themes(cx);
        this.keep_door(cx);
        this.start_bench(window, cx);
        this.watch_browser(cx);
        this.watch_online(cx);
        this.updates.start_updates(cx);
        this.start_reports(window, cx);
        this.maybe_onboard(window, cx);
        this.watch_languages(cx);
        this
    }

    pub(super) fn window_turned(&mut self, active: bool, cx: &mut Context<Self>) {
        self.window.window_active = active;
        if active {
            self.window.last_input = std::time::Instant::now();
            // On a Mac it is read when the app starts and never followed: somebody who changed it comes back.
            murdock_kit::apply_system_reduce_motion(cx);
            self.on_focus(cx);
            self.look_at_pages_where_wanted(cx);
            self.fold_looks_again(cx);
            if self.home.agent_line || self.settings.is_some() {
                self.read_agent_line(cx);
            }
        }
    }

    fn reconnect(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Option<String>, &mut Context<Self>) + 'static,
    ) {
        let kept = self.all_kept();
        let read = cx.background_executor().off(read_connected);
        cx.spawn(async move |this, cx| {
            let connected = read.await;
            this.update(cx, |this, cx| {
                let shown = (this.home.favourites.clone(), this.home.order.clone());
                let reason = this.connect_with(connected, cx).err();
                if kept.is_none() || kept != this.all_kept() {
                    this.show_lists(shown, cx);
                }
                then(this, reason, cx);
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    fn connect_with(&mut self, connected: Connected, cx: &mut Context<Self>) -> Result<(), String> {
        let Connected { opened, config, history } = connected;
        self.keep_draft(cx);
        self.drop_sheet(cx);
        self.saw.clear();
        self.catalog.directory.clear();
        self.connected(config.connections());
        self.home.favourites = config.ui.favourites.clone();
        self.home.order = config.ui.order.clone();
        load_suggestions(&config.ui.suggestions);
        self.prefs = config;
        self.door_as_set(cx);
        self.home.top.clear();
        // Host views read by the sessions that were: their rows name repositories by number.
        self.home.list_filter.forget_reads();
        match opened {
            Ok(opened) => {
                for p in &opened.problems {
                    self.fail(format!("open failed: {p}"));
                }
                if self.home.searching_repositories() {
                    self.load_directory(cx);
                }
                if opened.sessions.is_empty() {
                    self.home.boot = None;
                    self.repos_are(Vec::new());
                    if opened.problems.is_empty() {
                        self.home.list = Read::held(Load::Ready(Arc::new(Vec::new())));
                        crate::frames::notify(cx);
                        return Ok(());
                    }
                    let reason = opened.problems.join("; ");
                    self.home.list = Read::held(Load::Failed(reason.clone()));
                    crate::frames::notify(cx);
                    return Err(reason);
                }
                self.running.merge_strategy =
                    opened.sessions.first().map(|s| s.merge).unwrap_or(MergeStrategy::Squash);
                let repos = opened.sessions.into_iter().map(|s| Repo::of(Arc::new(s)));
                self.repos_are(repos.collect());
                (0..self.repos.0.len()).for_each(|repo| self.name_cut_off(repo, cx));
                self.history.activity = history_of(history);
                self.history.history_tab = false;
                self.history.history_view = false;
                self.tabs.clear();
                self.history.closed.clear();
                self.active = None;
                self.reading.detail = None;
                self.reading.detail_key = None;
                // Pages of the repositories that were, under numbers these may now have.
                (self.reading.prefetch, self.reading.kept) = (None, Vec::new());
                (self.reading.rules, self.reading.merge_card) = (Vec::new(), None);
                (self.reading.early, self.reading.laid) = (None, Default::default());
                self.composer = None;
                self.sheet = Default::default();
                (self.pending_review, self.choosing, self.chosen) = (None, None, None);
                self.deleting.clear();
                self.reviews_out.clear();
                self.home.unsent.clear();
                self.home.unsent_laid.clear();
                self.home.list = Read::new();
                self.refresh(cx);
                Ok(())
            }
            Err(e) => {
                self.repos_are(Vec::new());
                let reason = format!("{e:#}");
                self.home.list = Read::held(Load::Failed(reason.clone()));
                crate::frames::notify(cx);
                Err(reason)
            }
        }
    }

    pub(super) fn t3_threads(&self, repo: usize, branch: &str) -> &[murdock_core::t3::Thread] {
        if self.agents.t3.is_empty() {
            return &[];
        }
        let Some(git) = self.repos.get(repo).and_then(|r| r.session.git.as_ref()) else { return &[] };
        self.agents.t3.of(git.git_common_dir(), branch)
    }

    pub(super) fn t3_thread(&self, repo: usize, branch: &str) -> Option<&murdock_core::t3::Thread> {
        self.t3_threads(repo, branch).first()
    }

    pub(super) fn detail_session(&self) -> Option<Arc<Session>> {
        self.repos.session(self.reading.detail_repo()?)
    }

    /// What a person's own press did, or why it did nothing, where the screen does not show it already.
    pub(crate) fn answer(&mut self, says: impl Into<SharedString>) {
        let says = sentence(&says.into());
        self.record(says.clone(), false);
        self.say(says);
    }

    /// What in `[keys]` could not be done, as the window opens. The sheet goes on saying it.
    pub(super) fn tell_wrong_keys(&mut self) {
        let wrong = &keyboard_set().wrong;
        if let Some(first) = wrong.first() {
            let more =
                if wrong.len() > 1 { format!(", and {} more", wrong.len() - 1) } else { String::new() };
            self.warn(format!("Your [keys]: {first}{more}. Press {} to see it", pressing("keys")), None);
        }
    }

    /// The answer to a press that had nothing to do: a word on the screen, and no line in History.
    pub(super) fn say(&mut self, says: impl Into<SharedString>) {
        self.notices.answer(&says.into());
    }

    /// What nobody waits for a word about: work that goes on, work nobody asked for, and what the screen
    /// shows itself. It is in History.
    pub(crate) fn note(&mut self, says: impl Into<SharedString>) {
        self.record(sentence(&says.into()), false);
    }

    pub(super) fn record(&mut self, status: SharedString, failed: bool) {
        let merge = self.merge_at_work().filter(|_| failed);
        self.record_on(status, failed, merge)
    }

    /// `merge`: the merge it is about, by the pull request that was started on.
    pub(super) fn record_on(&mut self, mut status: SharedString, failed: bool, merge: Option<(usize, u64)>) {
        if self.code.selection.is_some_and(|s| s.column == select::column::HISTORY) {
            self.drop_selection();
        }
        tracing::info!(target: "murdock::ui", "{status}");
        if !status.ends_with('…')
            && let Some(started) = self.running.op_started.take()
        {
            status = format!("{status}{}", activity::took(started.elapsed())).into();
        }
        self.history.activity_seq += 1;
        let mut note = Note::now(&status, failed);
        note.merge = merge.and_then(|(repo, pr)| Some((self.repos.get(repo)?.session.repo.clone(), pr)));
        if failed {
            note.context = self.running.op_context.clone();
        }
        if let Some(dir) =
            self.running.op_repo.and_then(|r| self.repos.get(r)).and_then(|r| r.session.common_dir())
        {
            activity::append(dir, &note);
        }
        let entry = Activity::from_note(&note);
        if entry.failed {
            self.notices.mark(state::Dot::Failed, self.history.history_view);
        }
        self.history.activity.push(entry);
        if self.history.activity.len() > ACTIVITY_KEEP {
            self.history.activity.remove(0);
        }
    }

    /// The file tree and the code are in front and one of them has the keys.
    fn reads_code(&self, window: &Window) -> bool {
        self.code_in_front() && !control::here(window) && dialog::top(window).is_none()
    }

    /// A page of text is in front and its code has not the keys: a pull request's, a commit's, or an artifact's that
    /// fills it.
    fn reads_text(&self) -> bool {
        let Some(Load::Ready(c)) = self.reading.detail() else { return false };
        let view = &self.reading.detail_view;
        match self.code_in_front() {
            true => view.on_page(c) && view.side() == Side::Page,
            false if self.reading.artifact_fills() => self.on_the_page() && self.artifact_scrolls(),
            false => self.on_the_page(),
        }
    }

    /// The code in front has files open, which the keys of tabs go through.
    fn on_file_tabs(&self) -> bool {
        self.code_in_front()
            && matches!(self.reading.detail(), Some(Load::Ready(c))
                if self.reading.detail_view.has_tabs(c) || self.editor_filling(c))
    }

    fn bare_letters_live(&self) -> bool {
        self.settings.is_none() && matches!(self.dialog(), None | Some(Layer::DemoFull | Layer::Keys))
    }

    fn resume(&mut self, resume: Resume, window: &mut Window, cx: &mut Context<Self>) {
        match resume {
            Resume::Op(repo, op) => self.stack_op(repo, op, cx),
            Resume::CleanUp { repo, branch } => {
                self.stack_op(repo, StackOp::Sync { branch, agreed: None, after: None }, cx)
            }
            Resume::Merge { repo, pr } => {
                self.running.pending_merge = Some((repo, pr));
                self.open_pr(repo, pr, cx);
            }
            Resume::Push { repo, branch, stack: true, .. } => {
                self.propose(repo, flowcard::Work::PushStack { top: branch.0 }, cx)
            }
            Resume::Push { repo, branch, draft, stack: false } => self.submit_local(repo, branch, draft, cx),
            Resume::Undo { repo, what, entry } => self.undo_write(repo, what, *entry, None, cx),
            Resume::Settings => self.open_settings(None, window, cx),
            Resume::Token(id) => self.update_token(id, window, cx),
        }
    }

    fn is_up(&self, layer: Layer) -> bool {
        match layer {
            Layer::Dropdown => self.dropdown_open(),
            Layer::Menu => self.menu.is_up(),
            Layer::TableCell => self.editing.table_cell.is_some(),
            Layer::Asked => self.asks.is_up(),
            Layer::Onboarding => self.onboarding.is_some(),
            Layer::Viewer => self.media.viewer.is_some(),
            Layer::DemoFull => self.media.film_full,
            Layer::TableFull => self.editing.table_full.is_some(),
            Layer::Palette => self.window.palette_up(),
            Layer::Keys => self.window.keys_open,
            Layer::Opening => self.links.opening.is_some(),
            Layer::About => self.about.is_some(),
            Layer::Report => self.reports.up(),
            Layer::Review => self.review_up(),
            Layer::Rewrite => self.running.rewrite.is_some(),
            Layer::Decline => self.running.decline.is_some(),
            Layer::Words => self.words_shown().is_some(),
            Layer::StackSetup => self.running.stack_setup.is_some(),
            Layer::Leave => self.cards.leave_up(),
            Layer::FlowCard => self.cards.flow_card_up(),
            Layer::Merge => self.running.merge.is_some(),
            Layer::Peek => self.peeking.peek.is_up(),
            Layer::ReviewerPick => self.reviewer_pick.is_up(),
            Layer::Against => self.against.is_up(),
            Layer::Reviewer => self.reading.person_open.is_up(),
            Layer::Composer => self.composer.is_some(),
        }
    }

    fn top_layer(&self) -> Option<Layer> {
        Layer::ALL.iter().copied().find(|l| self.is_up(*l))
    }

    fn dialog(&self) -> Option<Layer> {
        Layer::ALL.iter().copied().find(|l| l.is_dialog() && self.is_up(*l))
    }

    fn close_layer(&mut self, layer: Layer, window: &mut Window, cx: &mut Context<Self>) {
        match layer {
            Layer::Asked => self.answer_ask(false, cx),
            Layer::Onboarding if self.brings() => self.bring_back(window, cx),
            Layer::Onboarding => self.close_onboarding(cx),
            Layer::Viewer => self.media.close_viewer(cx),
            Layer::DemoFull => self.media.leave_full(cx),
            Layer::TableFull => self.close_table_full(cx),
            Layer::Palette => self.close_palette(cx),
            Layer::Keys => {
                self.window.keys_open = false;
                crate::frames::notify(cx);
            }
            Layer::Opening => self.links.close_opening(cx),
            Layer::FlowCard => self.cards.close_card(cx),
            Layer::Leave => {
                self.cards.leaving = false;
                crate::frames::notify(cx);
            }
            Layer::About => self.close_about(cx),
            Layer::Report => self.escape_report(cx),
            Layer::Review => self.escape_review(window, cx),
            Layer::Rewrite => {
                self.running.rewrite.shut();
                crate::frames::notify(cx);
            }
            Layer::Decline => self.close_decline(cx),
            Layer::Words => self.close_words(cx),
            Layer::StackSetup => self.close_stack_setup(cx),
            Layer::Merge => self.running.close_merge_preview(cx),
            Layer::Peek => self.peeking.close_peek(cx),
            Layer::Menu => {
                self.menu.shut(cx);
                crate::frames::notify(cx);
            }
            Layer::Dropdown => self.shut_dropdowns(cx),
            Layer::TableCell => self.cancel_cell(cx),
            Layer::ReviewerPick => self.close_reviewer_pick(cx),
            Layer::Against => self.close_against(cx),
            Layer::Reviewer => {
                self.reading.person_open.shut(cx);
                crate::frames::notify(cx);
            }
            Layer::Composer => self.fold_composer(cx),
        }
    }

    /// Whether there is any of it to draw, also while it leaves.
    fn draws_layer(&self, layer: Layer, cx: &gpui::App) -> bool {
        self.is_up(layer) || self.window.keyboard.leaves(layer, cx)
    }

    /// Lets go of what the dialogs were about that are gone from the screen. Before a frame is drawn.
    fn sweep_dialogs(&mut self, cx: &gpui::App) {
        let leaves = |layer| self.window.keyboard.leaves(layer, cx);
        self.asks.sweep(leaves(Layer::Asked));
        self.editing.table_full.sweep(leaves(Layer::TableFull));
        self.links.opening.sweep(leaves(Layer::Opening));
        self.about.sweep(leaves(Layer::About));
        self.reports.sweep(leaves(Layer::Report));
        self.sheet.sweep(leaves(Layer::Review));
        self.running.rewrite.sweep(leaves(Layer::Rewrite));
        self.running.decline.sweep(leaves(Layer::Decline));
        self.running.merge.sweep(leaves(Layer::Merge));
        if self.cards.flow_card.is_none() && !leaves(Layer::FlowCard) {
            self.cards.flow_drawn = Default::default();
        }
        self.running.stack_setup.sweep(leaves(Layer::StackSetup));
    }

    /// Closes the card or the menu over the page, where one is up: `layer`, or one that is none.
    fn shut_on_top(&mut self, layer: Option<Layer>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(layer) = layer {
            self.close_layer(layer, window, cx);
            return true;
        }
        let help = self.reading.stack_help.is_pinned();
        if help {
            self.reading.stack_help.shut(cx);
        }
        let shut = help || self.update_card.shut(cx);
        if shut {
            crate::frames::notify(cx);
        }
        shut
    }

    /// ⌘W takes away what lies on top, as Escape does, and only then a tab or the window. A comment being written
    /// is part of its page and is kept.
    fn close_front(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let layer = self.top_layer().filter(|l| *l != Layer::Composer);
        if self.shut_on_top(layer, window, cx) {
        } else if self.settings.is_some() {
            self.uncovers_page(window, cx);
        } else if self.history.history_view {
            self.close_history(cx);
        } else if self.reading.artifact_fills() && self.on_the_page() {
            self.leave_artifact(cx);
        } else if self.on_file_tabs() {
            self.ide_tabs(None, cx);
        } else if self.active.is_some() {
            self.close_active_tab(cx);
        } else {
            self.close_window(window, cx)
        }
    }

    /// The key is bound as an action, and gpui runs a bound action
    /// before any key-down listener hears the press, so a layer cannot take escape for itself
    /// with a listener: it is closed from here or the page behind it hears the key.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shut_on_top(self.top_layer(), window, cx) {
            return;
        }
        if self.film_has_keys() {
            self.media.close_film(cx);
            crate::frames::notify(cx);
            return;
        }
        if self.reading.artifact_fills() && self.on_the_page() {
            return self.leave_artifact(cx);
        }
        use artifact_page::Shown;
        let runs = |r: &artifact_page::PageRun| matches!(r.shown, Shown::Starting(_) | Shown::Running(_));
        if self.on_the_page() && self.media.page.as_ref().is_some_and(runs) {
            // Its text stands in its place, with the way to start it again.
            self.media.page = None;
            crate::frames::notify(cx);
            return;
        }
        if self.code_in_front() && self.stop_choosing(window, cx) {
            crate::frames::notify(cx);
            return;
        }
        if let Some(sel) = self.code.selection {
            let seen = !sel.is_empty();
            self.drop_selection();
            crate::frames::notify(cx);
            if seen {
                return;
            }
        }
        if let Some(step) = self.find_here(window, cx) {
            self.close_find(step, window, cx);
            return;
        }
        if self.code.lines.is_some() {
            self.code.lines = None;
            crate::frames::notify(cx);
            return;
        }
        if self.editing.pr_edit.is_some() {
            self.escape_pr_edit(window, cx);
            return;
        }
        if !self.covered() && self.leave_threads(cx) {
            return;
        }
        if self.at_home() {
            if self.related.shut(cx) {
                crate::frames::notify(cx);
            } else if !self.leaves_group(cx) {
                self.clear_filter(cx);
            }
            return;
        }
        self.go_up(window, cx);
    }
}

struct Connected {
    opened: anyhow::Result<crate::session::Opened>,
    config: Config,
    history: Vec<Note>,
}

fn read_connected() -> Connected {
    let opened = connect_all();
    opened.iter().flat_map(|o| &o.sessions).for_each(Session::look_at_work);
    let config = Config::load().inspect(crate::reports::load).unwrap_or_default();
    let history = match &opened {
        Ok(o) => o
            .sessions
            .iter()
            .filter_map(|s| s.common_dir())
            .flat_map(|d| activity::read_last(d, activity::READ_BACK))
            .collect(),
        Err(_) => Vec::new(),
    };
    Connected { opened, config, history }
}

fn history_of(notes: Vec<Note>) -> Vec<Activity> {
    let mut notes: Vec<Note> = notes.into_iter().filter(|n| !activity::in_progress(n)).collect();
    notes.sort_by(|a, b| a.at.cmp(&b.at));
    let skip = notes.len().saturating_sub(ACTIVITY_KEEP);
    notes.into_iter().skip(skip).map(|n| Activity::from_note(&n)).collect()
}

impl Render for Main {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.reading.stack_help.up().is_some() && self.top_layer().is_some() {
            self.reading.stack_help.shut(cx);
        }
        self.update_card_follows(window, cx);
        self.swipe_settles(window, cx);
        crate::boot::mark("first_frame");
        crate::frames::begin();
        self.leave_picked();
        crate::pictures::begin(window, cx);
        if self.code.selection.is_some() {
            let me = cx.entity();
            // After it is drawn.
            window.defer(cx, move |_, cx| me.update(cx, |this, cx| this.follow_selection(cx)));
        }
        crate::scroll::new_frame();
        select::lend(self.code.selection, self.on_select(cx));
        self.shut_left_behind(window, cx);
        self.sweep_dialogs(cx);
        self.menu.sweep(cx);
        self.reading.person_open.sweep(cx);
        self.peeking.sweep(cx);
        self.ask_by_itself(cx);
        self.history.running_open.sweep(cx);
        self.home.more.sweep(cx);
        self.sweep_place(cx);
        self.settle_stack_switch(cx);
        self.settle_commit_switch(cx);
        self.reviewer_pick.sweep(cx);
        self.against.sweep(cx);
        if std::mem::take(&mut self.code.focus_tree) {
            self.reading.detail_view.rest();
            self.leave_field(window, cx);
        }
        let field = self.settings.as_mut().and_then(|s| s.autofocus.take());
        if let Some(field) = field.or_else(|| self.picking_to_focus()) {
            window.focus(&field.read(cx).focus_handle.clone(), cx);
        }
        if let Some(s) = self.settings.as_mut().filter(|s| s.scroll_pending) {
            s.scroll_pending = false;
            s.anchor.scroll_to(window, cx);
        }
        let front = self.at_home();
        if std::mem::replace(&mut self.home.front, front) != front {
            self.related.shut(cx);
            self.home.over = false;
            if front {
                self.regroup();
            }
        }
        self.reading.window_w = f32::from(window.viewport_size().width);
        crate::page::window_is(self.reading.window_w);
        self.reading.window_h = f32::from(window.viewport_size().height);
        self.shut_lost_menu(cx);
        self.reading.page_w = self.page_room();
        self.reading.detail_view.page_is(self.reading.page_w);
        let search = self.home.list_filter.input.read(cx);
        let held = search.focus_handle.contains_focused(window, cx);
        let searching = held || !search.text(cx).is_empty();
        self.home.list_filter.search_held = held;
        self.home.list_filter.search_open = searching;
        self.settle_work(cx);
        self.settle_reload(cx);
        if !self.at_work() {
            self.history.running_open.shut(cx);
        }
        self.keyboard_follows(window, cx);
        self.notices.settle(self.editing.discarding);
        self.mark_deleting();
        self.artifacts_follow(cx);
        self.settle_page(window, cx);
        self.pages_follow(window, cx);
        self.settle_film(window, cx);
        self.drop_unshown_rename();
        self.watch_seen(window, cx);
        self.sync_writing(cx);
        self.drop_choosing(|this, c| Some(&c.key) != this.reading.detail_key.as_ref());
        if self.reading.refused.as_ref().is_some_and(|r| Some(&r.key) != self.reading.detail_key.as_ref()) {
            self.say_refused();
        }
        if let Some((_, verdict)) = self.pending_review.take_if(|(key, _)| {
            self.reading.detail_key.as_ref() == Some(&*key)
                && matches!(self.reading.detail(), Some(Load::Ready(_)))
        }) {
            cx.defer_in(window, move |this, window, cx| this.open_review(verdict, window, cx));
        }
        if !self.editing.edit_inserts.is_empty() {
            let lines = std::mem::take(&mut self.editing.edit_inserts);
            cx.defer_in(window, move |this, window, cx| this.editing.insert_edit_pictures(lines, window, cx));
        }
        self.drop_moved_pr_edit(cx);
        self.open_unsaved(window, cx);
        self.name_people(cx);
        let t = *Theme::of(window);
        self.diagrams_follow(cx);
        let mut key_context = KeyContext::new_with_defaults(cx.platform_info().os);
        key_context.add("Murdock");
        let typing = crate::field::typing(window, cx);
        if self.at_home() {
            key_context.add("list");
        }
        // A page with the keyboard keeps every key but Escape (`artifact_page`).
        let page_keys = artifact_page::has_keyboard(self.media.page.as_ref(), window, cx);
        self.window.bare_keys = !typing && !page_keys && self.bare_letters_live();
        self.window.on_page = self.focus.is_focused(window);
        self.window.by_keys |= control::by_keys(window);
        if self.window.bare_keys {
            key_context.set(keys::MODE.0, keys::MODE.1);
        }
        if !typing && self.settings.is_some() && !self.window.palette_up() {
            key_context.add("settings");
        }
        if !typing && self.dialog().is_none() && self.on_themes() {
            key_context.add("themes");
        }
        if self.reads_text() {
            key_context.add("text");
        }
        if self.keys_in_code() {
            key_context.add("code");
        }
        if self.on_file_tabs() {
            key_context.add("ide");
        }
        if !page_keys && (self.media.film_full || self.film_has_keys()) {
            key_context.add("player");
        }
        if !page_keys && self.film_waits() {
            key_context.add("film");
        }
        if !page_keys && self.on_the_page() && self.reading.shows_artifact() {
            key_context.add("artifacts");
        }
        if self.zooms() {
            key_context.add("zooms");
        }
        self.fit_boxes();
        self.reading.sync_finds(cx);
        let content = crate::frames::region("content", || self.page_in_front(&t, cx));
        let content = self.swiped(content, &t, window, cx);
        let fullscreen = window.is_fullscreen();
        self.window.fullscreen = fullscreen;
        let (room, _) = self.left_room();
        let top = crate::frames::region("top", || {
            self.render_top(&t, self.strip_starts(fullscreen), fullscreen, cx)
        });
        let sheet = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(select::plain_page(select::column::WINDOW, content));
        let body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .children((room > 0.5).then(|| div().w(px(room)).h_full().flex_shrink_0()))
            .child(div().flex().flex_col().flex_1().min_w_0().min_h_0().child(sheet));
        let face = crate::theme::font(SANS);
        let card = self.window.keyboard.draws(cx);
        let root = div()
            // The keyboard is on it while no control has it, so what stands for that in a list is told as its own.
            .id("window")
            .role(gpui::Role::Group)
            .aria_label(murdock_core::brand::NAME)
            .font_family(face.family)
            .font_features(face.features)
            .track_focus(&self.focus)
            .key_context(key_context)
            .child(self.window.keyboard.watch())
            .child(crate::scroll::watch())
            .child(self.swipe_listens(cx))
            .on_action(cx.listener(Self::copy_selection))
            .capture_any_mouse_down(cx.listener(|this, _: &gpui::MouseDownEvent, _, _| {
                this.media.film_engaged = false;
            }))
            .on_action(cx.listener(|this, _: &crate::Quit, _, cx| {
                if this.may_leave(cx) {
                    cx.quit();
                }
            }))
            .capture_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| {
                this.touched(cx);
                if this.window.enter.stopped(ev, window, cx) || crate::drag::stopped(ev) {
                    return;
                }
                if !ev.keystroke.modifiers.modified() && this.media.viewer_key(&ev.keystroke.key, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_key_down(|ev, window, cx| {
                control::tab(ev, window, cx);
            })
            .capture_key_up(cx.listener(|this, ev: &gpui::KeyUpEvent, _, _| {
                crate::drag::key_up(ev);
                if ev.keystroke.key == "enter" {
                    this.window.enter.let_go();
                }
            }))
            .on_modifiers_changed(cx.listener(|this, ev: &gpui::ModifiersChangedEvent, _, cx| {
                if !ev.modifiers.secondary(cx) && this.code.link_over.take().is_some() {
                    crate::frames::notify(cx);
                }
                if !ev.modifiers.control
                    && let Some((c, view)) = this.reading.front()
                    && view.settle_tabs(c)
                {
                    crate::frames::notify(cx);
                }
            }))
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                this.touched(cx);
                this.pointer_moved(ev.position, cx);
            }))
            .capture_any_mouse_down(cx.listener(|this, ev: &gpui::MouseDownEvent, _, _| {
                if ev.button == MouseButton::Left {
                    this.code.before = (this.code.selection, this.code.lines);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                    let dropped = this.code.selection.take().is_some();
                    let untouched = this.composer.as_ref().is_some_and(|c| !c.written(cx));
                    if untouched {
                        this.close_composer(cx);
                    } else if dropped {
                        crate::frames::notify(cx);
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &Back, window, cx| this.back(window, cx)))
            .capture_action(cx.listener(|this, _: &crate::field::Escape, window, cx| {
                if this.window.keyboard.typing_behind(window, cx) && !crate::field::composing(window, cx) {
                    cx.stop_propagation();
                    this.back(window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Navigate(gpui::NavigationDirection::Back),
                cx.listener(|this, _: &gpui::MouseDownEvent, window, cx| this.page_back(window, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(gpui::NavigationDirection::Forward),
                cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| this.page_forward(cx)),
            )
            .on_action(cx.listener(|this, _: &PlayPause, _, cx| this.play_or_pause(cx)))
            .on_action(cx.listener(|this, _: &SeekBack, _, cx| this.nudge_player(-1000, cx)))
            .on_action(cx.listener(|this, _: &SeekForward, _, cx| this.nudge_player(1000, cx)))
            .on_action(cx.listener(|this, _: &ToggleArtifacts, _, cx| this.toggle_artifacts(cx)))
            .on_action(cx.listener(|this, _: &crate::ZoomIn, _, cx| this.zoom(Zoom::IN, cx)))
            .on_action(cx.listener(|this, _: &crate::ZoomOut, _, cx| this.zoom(Zoom::OUT, cx)))
            .on_action(cx.listener(|this, _: &crate::ZoomFit, _, cx| this.zoom(Zoom::Fit, cx)))
            .on_action(cx.listener(|this, _: &ToStart, _, cx| this.media.film_do(cx, |p| p.seek(0))))
            .on_action(cx.listener(|this, _: &CycleSpeed, _, cx| this.media.film_do(cx, Player::cycle_speed)))
            .on_action(cx.listener(|this, _: &FullScreen, _, cx| this.media.film_large(cx)))
            .on_action(cx.listener(|this, _: &CopyFrame, _, cx| this.copy_frame(cx)))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.window.by_keys = false))
            .on_action(cx.listener(|this, _: &OpenPalette, window, cx| {
                if matches!(this.dialog(), None | Some(Layer::Palette)) {
                    this.toggle_palette(window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &SearchFiles, window, cx| {
                if matches!(this.dialog(), None | Some(Layer::Palette)) {
                    this.toggle_file_search(window, cx)
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &gpui::MouseDownEvent, _, _| this.editing.picked_picture = None),
            )
            .on_action(cx.listener(|this, _: &ShowKeys, _, cx| {
                if !matches!(this.dialog(), None | Some(Layer::Keys)) {
                    return;
                }
                this.window.keys_open = !this.window.keys_open;
                crate::frames::notify(cx);
            }))
            .on_action(cx.listener(|this, _: &CloseWindow, window, cx| this.close_front(window, cx)))
            .on_action(cx.listener(Self::select_all))
            .on_action(|_: &crate::Minimize, window, _| window.minimize_window())
            .on_action(|_: &crate::WindowFullScreen, window, _| window.toggle_fullscreen())
            .when(self.dialog() == Some(Layer::Keys), |root| {
                root.on_action(cx.listener(|this, to: &Walk, _, cx| {
                    let scroll = &this.window.keys_scroll;
                    crate::diffview::steps(scroll, -f32::from(scroll.offset().y), PROSE_LINE, to.0);
                    crate::frames::notify(cx);
                }))
            })
            .when(self.dialog().is_none(), |root| {
                root.on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh_front(cx)))
                    .on_action(cx.listener(|this, _: &crate::OpenSettings, window, cx| {
                        this.open_settings(None, window, cx)
                    }))
                    .on_action(cx.listener(|this, _: &crate::About, window, cx| this.open_about(window, cx)))
                    .on_action(
                        cx.listener(|this, _: &crate::CheckForUpdates, _, cx| this.check_updates_now(cx)),
                    )
                    .on_action(cx.listener(|this, _: &crate::ReportProblem, _, cx| {
                        this.open_issue(murdock_core::reports::issue::Of::Problem, cx)
                    }))
                    .on_action(cx.listener(|this, _: &crate::SuggestIdea, _, cx| {
                        this.open_issue(murdock_core::reports::issue::Of::Idea, cx)
                    }))
                    .on_action(cx.listener(|this, _: &GoBack, window, cx| this.page_back(window, cx)))
                    .on_action(cx.listener(|this, _: &GoForward, _, cx| this.page_forward(cx)))
                    .on_action(cx.listener(|this, _: &OpenLink, window, cx| this.paste_link(window, cx)))
                    .on_action(cx.listener(|this, to: &Walk, window, cx| {
                        this.leave_control(window, cx);
                        this.walk(to.0, cx)
                    }))
                    .on_action(cx.listener(Self::toggle_stack_help))
                    .on_action(cx.listener(|this, _: &Look, _, cx| this.look_at_row(cx)))
                    .on_action(cx.listener(|this, _: &RepoBefore, window, cx| this.step_row(-1, window, cx)))
                    .on_action(cx.listener(|this, _: &RepoAfter, window, cx| this.step_row(1, window, cx)))
                    .on_action(cx.listener(|this, _: &Open, _, cx| {
                        if this.open_stack_guide(cx) || this.covered() {
                            return;
                        }
                        if this.take_thread(cx) {
                            return;
                        }
                        if this.code_in_front() {
                            this.reading.toggle_here(cx);
                        }
                        this.open_selected(cx);
                    }))
                    .on_action(cx.listener(|this, _: &NextThread, window, cx| {
                        this.step_thread_by_key(true, window, cx)
                    }))
                    .on_action(cx.listener(|this, _: &PrevThread, window, cx| {
                        this.step_thread_by_key(false, window, cx)
                    }))
                    .on_action(cx.listener(|this, _: &NextFile, window, cx| {
                        this.leave_control(window, cx);
                        this.step_file(1, cx)
                    }))
                    .on_action(cx.listener(|this, _: &PrevFile, window, cx| {
                        this.leave_control(window, cx);
                        this.step_file(-1, cx)
                    }))
                    .on_action(cx.listener(|this, _: &NextHunk, window, cx| {
                        this.leave_control(window, cx);
                        this.step_hunk(1, cx)
                    }))
                    .on_action(cx.listener(|this, _: &PrevHunk, window, cx| {
                        this.leave_control(window, cx);
                        this.step_hunk(-1, cx)
                    }))
                    .on_action(cx.listener(|this, _: &CommentHere, window, cx| this.comment_here(window, cx)))
                    .on_action(cx.listener(|this, _: &FocusPane, window, cx| this.go_on_by_tab(window, cx)))
                    .on_action(cx.listener(|this, _: &FocusTabs, window, cx| this.go_back_by_tab(window, cx)))
                    .on_action(cx.listener(|this, _: &FileMenu, window, cx| this.menu_of_file(window, cx)))
                    .on_action(cx.listener(|this, _: &Strike, _, cx| this.strike_picked(cx)))
                    .on_action(cx.listener(|this, _: &StrikeUndo, _, cx| this.step_strikes(false, cx)))
                    .on_action(cx.listener(|this, _: &StrikeRedo, _, cx| this.step_strikes(true, cx)))
                    .on_action(cx.listener(|this, _: &FindOpen, window, cx| this.open_find(window, cx)))
                    .on_action(
                        cx.listener(|this, _: &crate::SearchOpen, window, cx| this.open_find(window, cx)),
                    )
                    .on_action(cx.listener(
                        |this, _: &FindNext, window, cx| match this.find_here(window, cx) {
                            Some(step) => this.find_step(step, 1, cx),
                            None => this.open_find(window, cx),
                        },
                    ))
                    .on_action(cx.listener(|this, _: &crate::FindCase, window, cx| {
                        this.find_toggle_here(crate::find::Opt::Case, window, cx)
                    }))
                    .on_action(cx.listener(|this, _: &crate::FindWord, window, cx| {
                        this.find_toggle_here(crate::find::Opt::Word, window, cx)
                    }))
                    .on_action(cx.listener(|this, _: &crate::FindRegex, window, cx| {
                        this.find_toggle_here(crate::find::Opt::Regex, window, cx)
                    }))
                    .on_action(cx.listener(
                        |this, _: &FindPrev, window, cx| match this.find_here(window, cx) {
                            Some(step) => this.find_step(step, -1, cx),
                            None => this.open_find(window, cx),
                        },
                    ))
                    .on_action(cx.listener(|this, _: &ReopenTab, window, cx| this.reopen_tab(window, cx)))
                    .on_action(cx.listener(|this, go: &GoTab, window, cx| {
                        let to = match go {
                            GoTab::List => None,
                            GoTab::Tab(ix) => Some(*ix),
                            // The history stands after the tabs, and with neither the list is all there is.
                            GoTab::Last if this.history.history_tab => Some(this.tabs.len()),
                            GoTab::Last => this.tabs.len().checked_sub(1),
                        };
                        match to {
                            Some(ix) if ix >= this.tabs.len() => {
                                if ix == this.tabs.len() && this.history.history_tab {
                                    this.open_history(window, cx);
                                }
                            }
                            to => this.pick_tab(to, cx),
                        }
                    }))
            })
            // The keys of the code alone.
            .when(self.dialog().is_none() && self.code_in_front(), |root| {
                root.on_action(
                    cx.listener(|this, _: &OpenFolder, window, cx| this.go_aside(true, window, cx)),
                )
                .on_action(cx.listener(|this, _: &FoldFolder, window, cx| this.go_aside(false, window, cx)))
                .on_action(cx.listener(|this, to: &WalkLine, window, cx| {
                    this.leave_control(window, cx);
                    this.step_line(to.on, to.picks, cx)
                }))
                .on_action(cx.listener(|this, _: &ExpandBelow, _, cx| this.expand_in_view(false, cx)))
                .on_action(cx.listener(|this, _: &ExpandAbove, _, cx| this.expand_in_view(true, cx)))
                .on_action(cx.listener(|this, _: &ExpandFile, _, cx| this.expand_whole_file(cx)))
                .on_action(cx.listener(|this, _: &NextTab, _, cx| this.ide_tabs(Some(1), cx)))
                .on_action(cx.listener(|this, _: &PrevTab, _, cx| this.ide_tabs(Some(-1), cx)))
            })
            .flex()
            .flex_col()
            .size_full()
            .bg(t.background)
            .text_color(t.text)
            .type_size(Size::Body)
            .child(top)
            .child(body)
            .children(crate::frames::region("settings_nav", || self.settings_nav(&t, cx)))
            .children((self.nothing_connected() && self.at_home()).then(|| {
                let middle = div().absolute().inset_0().flex().items_center().justify_center();
                middle.child(self.render_connect(&t, cx))
            }))
            .children(crate::frames::region("reviewer_popover", || self.reviewer_popover(&t, cx)))
            .children(crate::frames::region("against_menu", || self.against_menu(&t, cx)))
            .children(crate::frames::region("person_popover", || self.person_popover(&t, cx)))
            .children(crate::frames::region("card", || {
                let shown = self.peeking.peek.drawn(cx);
                let letters = peek::letters_in(self.reading.window_w, cx);
                shown.map(|(popup, p)| peek::card(&t, popup, p, letters, &self.on_peek_act(cx)))
            }))
            .children(card(Layer::Merge, crate::frames::region("merge_modal", || self.merge_modal(&t, cx))))
            .children(card(
                Layer::FlowCard,
                crate::frames::region("flow_modal", || self.cards.flow_modal(&t, self.reading.window_h, cx)),
            ))
            .children(card(Layer::Leave, crate::frames::region("leave_modal", || self.leave_modal(&t, cx))))
            .children(card(
                Layer::StackSetup,
                crate::frames::region("stack_setup", || self.stack_setup_modal(&t, cx)),
            ))
            .children(card(
                Layer::Rewrite,
                crate::frames::region("rewrite_ask", || self.rewrite_modal(&t, cx)),
            ))
            .children(card(
                Layer::Decline,
                crate::frames::region("decline_ask", || self.decline_modal(&t, cx)),
            ))
            .children(card(Layer::Words, crate::frames::region("words_modal", || self.words_modal(&t, cx))))
            .children(card(
                Layer::Review,
                crate::frames::region("review_modal", || self.review_modal(&t, cx)),
            ))
            .children(card(Layer::About, crate::frames::region("about_modal", || self.about_modal(&t, cx))))
            .children(card(
                Layer::Report,
                crate::frames::region("report_modal", || self.report_modal(&t, cx)),
            ))
            .children(card(
                Layer::TableFull,
                crate::frames::region("table_full_screen", || self.table_full_screen(&t, cx)),
            ))
            .children(crate::frames::region("window_corner", || self.window_corner(&t, cx)))
            .children(crate::frames::region("reload", || self.reload_stroke(&t, cx)))
            .children(crate::frames::region("toast_layer", || self.toast_layer(&t, window, cx)))
            .children(crate::frames::region("picker", || self.picker_menu(&t, cx)))
            .children(crate::frames::region("stack_menu", || self.stack_menu(&t, cx)))
            .children(crate::frames::region("commit_menu", || self.commit_menu(&t, cx)))
            .children(crate::frames::region("menu", || self.render_menu(&t, cx)))
            .children(card(
                Layer::Opening,
                crate::frames::region("links", || {
                    self.links.opening.drawn().map(|o| self.render_opening(o, &t, cx))
                }),
            ))
            .children(card(
                Layer::Keys,
                crate::frames::region("render_keys", || {
                    self.draws_layer(Layer::Keys, cx).then(|| self.render_keys(&t, cx))
                }),
            ))
            .children(card(
                Layer::Palette,
                crate::frames::region("render_palette", || self.render_palette(&t, cx)),
            ))
            .children(card(
                Layer::DemoFull,
                crate::frames::region("film_full_screen", || self.film_full_screen(&t, cx)),
            ))
            .children(card(
                Layer::Onboarding,
                crate::frames::region("onboarding", || self.onboarding_layer(&t, cx)),
            ))
            .children(card(
                Layer::Viewer,
                crate::frames::region("render_viewer", || self.media.render_viewer(&t, window, cx)),
            ))
            .children(card(Layer::Asked, crate::frames::region("asked_card", || self.asked_card(&t, cx))))
            .children(crate::frames::region("render", || {
                self.home.boot.as_ref().map(|m| splash::render(&t, m.clone()))
            }))
            .child(crate::frames::marker());
        self.frames.tick(cx);
        crate::frames::built();
        root
    }
}

impl Main {
    /// The page alone, without the strip over it: what a swipe moves.
    fn page_in_front(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let page = match self.reading.detail() {
            _ if self.history.history_view && self.settings.is_none() => {
                self.render_history(t, cx).into_any_element()
            }
            Some(detail) => self.render_detail(detail, t, cx).into_any_element(),
            None => self.render_main(t, cx).into_any_element(),
        };
        let (_, gutter) = self.left_room();
        let sheet = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .mx(px(gutter))
            .mb(px(gutter))
            .debug_selector(|| "sheet".into());
        sheet.child(page)
    }

    fn render_top(&self, t: &Theme, lead: f32, fullscreen: bool, cx: &mut Context<Self>) -> Div {
        let start = home::head_left(fullscreen);
        let row = self.repo_row(cx);
        let room = row.as_ref().map(|row| row.at - start);
        let most = room.map_or(home::PICKER_W, |room| (room - repo_row::APART).min(home::PICKER_W));
        let mut ways = self.strip_ways(t, most, cx);
        let lead = if ways.is_some() { start } else { lead };
        if let Some(room) = room {
            ways = ways.map(|ways| ways.w(px(room)).h_full().flex_none().child(window_grip().flex_1()));
        }
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .h(px(STRIP_H))
            .pr(px(home::SHEET_GAP))
            .child(window_grip().w(px(lead)).flex_none())
            .children(ways)
            .children(row.map(|row| self.render_repo_row(&row, t, cx)))
            .child(self.top_change(t, cx))
            .children(self.window_ways(t, cx))
            .child(div().flex().items_center().gap_0p5().flex_shrink_0().children(self.window_controls(cx)))
    }

    fn window_controls(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.expanded() && self.path().is_none() {
            return vec![
                button("shrink-window", "")
                    .icon(Icon::Shrink)
                    .shortcut("back")
                    .tooltip("Back to the change page")
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        if !this.on_code_page() {
                            return this.back(window, cx);
                        }
                        this.reading.fill_pane(false);
                        crate::frames::notify(cx);
                    }))
                    .into_any_element(),
            ];
        }
        let close =
            cfg!(target_os = "linux").then(|| {
                let close = button("window-close", "").icon(Icon::Close).tooltip("Close window");
                div()
                    .ml(px(home::SHEET_GAP))
                    .child(close.on_click(
                        cx.listener(|this, _: &ClickEvent, window, cx| this.close_window(window, cx)),
                    ))
                    .into_any_element()
            });
        close.into_iter().collect()
    }

    fn render_keys(&self, t: &Theme, cx: &mut Context<Self>) -> Modal {
        let mut card = dialog("keys", DialogWidth::Narrow)
            .scrolls(&self.window.keys_scroll)
            .title("Shortcuts")
            .about("Set other keys in the config, under [keys]. Point at a line to see its name there.");
        let wrong = &keyboard_set().wrong;
        if !wrong.is_empty() {
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .typeset(t, Role::Small)
                    .text_color(t.warning)
                    .whitespace_normal()
                    .children(wrong.iter().map(|says| select::read(format!("[keys] {says}")))),
            );
        }
        for group in crate::keys::Group::ALL {
            let rows: Vec<&crate::keys::Bound> =
                keyboard_set().bound.iter().filter(|b| b.group == group && !b.keys.is_empty()).collect();
            if rows.is_empty() {
                continue;
            }
            let mut list = div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().pb_1().typeset(t, Role::SmallMuted).child(select::label(group.title())));
            for b in rows {
                list = list.child(
                    div()
                        .id(b.name)
                        .tip(b.name)
                        .flex()
                        .items_baseline()
                        .justify_between()
                        .gap_4()
                        .py_0p5()
                        .child(div().min_w_0().whitespace_normal().child(select::read(b.what)))
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_family(mono())
                                .typeset(t, Role::SmallMuted)
                                .child(select::read(b.pretty()).cell()),
                        ),
                );
            }
            card = card.child(list);
        }
        let card = card
            .action(button("keys-close", "Close").small().outlined().answers().shortcut("back").on_click(
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.window.keys_open = false;
                    crate::frames::notify(cx);
                }),
            ))
            .draw(t);
        modal(t, card, crate::layer::INTERRUPT).shuts(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
            this.window.keys_open = false;
            crate::frames::notify(cx);
        }))
    }
}

#[cfg(test)]
thread_local! {
    /// How often a press took hold of the window in a test.
    pub(super) static GRIPPED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

pub(super) fn window_grip() -> Div {
    div().h_full().on_mouse_down(MouseButton::Left, |ev, window, _| grip_window(ev, window))
}

#[cfg(test)]
fn grip_window(_: &gpui::MouseDownEvent, _: &mut Window) {
    GRIPPED.set(GRIPPED.get() + 1);
}

#[cfg(not(test))]
fn grip_window(ev: &gpui::MouseDownEvent, window: &mut Window) {
    // Hyprland moves windows itself (super + drag), and a client's move request there only
    // grabs the pointer away from the window.
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        return;
    }
    if ev.click_count == 2 {
        window.titlebar_double_click();
    } else {
        window.start_window_move();
    }
}

impl state::OnScreen {
    pub(super) fn detail_mut(&mut self) -> Option<&mut Load<Change>> {
        self.detail.as_mut().map(|r| &mut r.state)
    }

    pub(super) fn set_pane(&mut self, pane: Pane) {
        // A tag has no code to turn to.
        let pane = if matches!(self.detail_key, Some(DetailKey::Tag { .. })) { Pane::Overview } else { pane };
        self.pane = pane;
        self.detail_view.files_pane = pane == Pane::Files;
        self.detail_view.code_seen |= pane == Pane::Files;
    }

    pub(super) fn front(&mut self) -> Option<(&Change, &mut DiffView)> {
        let Load::Ready(c) = &self.detail.as_ref()?.state else { return None };
        Some((c, &mut self.detail_view))
    }

    pub(super) fn front_mut(&mut self) -> Option<(&mut Change, &mut DiffView)> {
        let Load::Ready(c) = &mut self.detail.as_mut()?.state else { return None };
        Some((c, &mut self.detail_view))
    }

    pub(super) fn reading_detail(&self) -> bool {
        self.detail.as_ref().is_some_and(Read::reading)
    }

    pub(super) fn detail_repo(&self) -> Option<usize> {
        self.detail_key.as_ref().map(DetailKey::repo)
    }

    pub(super) fn detail_pr(&self) -> Option<u64> {
        match self.detail_key.as_ref()? {
            DetailKey::Pr { id, .. } => Some(*id),
            DetailKey::Draft { .. }
            | DetailKey::Commit { .. }
            | DetailKey::Uncommitted { .. }
            | DetailKey::Tag { .. }
            | DetailKey::Repo { .. }
            | DetailKey::Kind { .. } => None,
        }
    }
}

impl state::Home {
    pub(super) fn rows(&self) -> &Load<Arc<Vec<Row>>> {
        &self.list.state
    }

    pub(super) fn reloading(&self) -> bool {
        self.list.reading()
    }
}

impl state::Frames {
    pub(super) fn tick(&mut self, cx: &mut Context<Main>) {
        self.renders += 1;
        let since = self.renders_since.elapsed();
        if since >= Duration::from_secs(10) {
            tracing::debug!(target: "murdock::timing", renders = self.renders, looping = self.looped, secs = since.as_secs(), "window renders");
            self.looped = 0;
            crate::frames::report();
            self.renders = 0;
            self.renders_since = std::time::Instant::now();
        }
        let looping = crate::ui::take_looping();
        if looping {
            self.looped += 1;
        }
        if !looping || self.tick_owed {
            return;
        }
        self.tick_owed = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::ui::TICK).await;
            this.update(cx, |this, cx| {
                this.frames.tick_owed = false;
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }
}

impl state::OnScreen {
    pub(super) fn detail(&self) -> Option<&Load<Change>> {
        self.detail.as_ref().map(|r| &r.state)
    }
}

#[cfg(test)]
mod text_menu {
    use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext};

    use super::Main;

    fn open(cx: &mut TestAppContext) -> (gpui::Entity<Main>, &mut VisualTestContext) {
        cx.update(|cx| {
            crate::field::init(cx);
            cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default())));
        });
        let (main, cx) = cx.add_window_view(|window, cx| {
            let main = Main::new(window, cx);
            window.focus(&main.focus, cx);
            main
        });
        cx.run_until_parked();
        (main, cx)
    }

    #[gpui::test]
    fn a_right_click_in_a_field_of_the_window_keeps_the_selection_and_the_keyboard(cx: &mut TestAppContext) {
        let (_, cx) = open(cx);
        let bounds = cx.debug_bounds("field Search settings").expect("Settings is up with its search field");
        let at = gpui::point(bounds.origin.x + gpui::px(16.), bounds.center().y);
        cx.simulate_click(at, Modifiers::none());
        cx.simulate_input("token");
        cx.simulate_keystrokes("secondary-a");
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert!(cx.update(|window, cx| crate::field::typing(window, cx)), "the menu holds the keyboard");
        cx.simulate_keystrokes("down down enter");
        cx.run_until_parked();
        let copied = cx.update(|_, cx| cx.read_from_clipboard()).and_then(|c| c.text());
        assert_eq!(copied.as_deref(), Some("token"));
        assert!(cx.update(|window, cx| crate::field::typing(window, cx)), "back in the field");
    }

    #[gpui::test]
    fn escape_in_a_field_of_the_first_run_closes_it_as_its_button_says(cx: &mut TestAppContext) {
        let (main, cx) = open(cx);
        cx.update(|window, cx| main.update(cx, |m, cx| m.open_onboarding(window, cx)));
        cx.run_until_parked();
        assert!(main.read_with(cx, |m, _| m.is_up(super::Layer::Onboarding)));
        assert!(cx.update(|window, cx| crate::field::typing(window, cx)), "it opens in its field");
        cx.simulate_keystrokes("escape");
        assert!(!main.read_with(cx, |m, _| m.is_up(super::Layer::Onboarding)));
    }

    #[gpui::test]
    fn the_keyboard_comes_back_when_the_field_goes_under_its_menu(cx: &mut TestAppContext) {
        let (main, cx) = open(cx);
        let bounds = cx.debug_bounds("field Search settings").expect("Settings is up with its search field");
        let at = gpui::point(bounds.origin.x + gpui::px(16.), bounds.center().y);
        cx.simulate_click(at, Modifiers::none());
        cx.simulate_input("token");
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        cx.run_until_parked();
        assert!(cx.update(|window, cx| crate::field::typing(window, cx)), "the menu is up");
        main.update(cx, |m, cx| {
            m.settings = None;
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        let focus = main.read_with(cx, |m, _| m.focus.clone());
        assert!(cx.update(|window, _| focus.is_focused(window)), "the window has the keyboard back");
        assert!(!cx.update(|window, cx| crate::field::typing(window, cx)));
    }

    #[gpui::test]
    fn the_keys_step_through_the_themes_while_settings_shows_them(cx: &mut TestAppContext) {
        use crate::theme::{THEMES, pick, picked, tests::TURN};
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let (main, cx) = open(cx);
        let on = |keys: &str, cx: &mut VisualTestContext| {
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
            picked().id
        };
        pick(THEMES[0].id);
        assert_eq!(on("down", cx), THEMES[0].id, "another section is in front");
        main.update(cx, |m, cx| m.show_settings(crate::settings::Section::Appearance, cx));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(on("up", cx), THEMES[0].id, "nothing over the first");
        let all: Vec<&str> = (1..THEMES.len()).map(|_| on("down", cx)).collect();
        assert_eq!(all, THEMES[1..].iter().map(|t| t.id).collect::<Vec<_>>());
        assert_eq!(on("down", cx), all[all.len() - 1], "nothing under the last");
        assert_eq!(on("k", cx), all[all.len() - 2]);
        pick(THEMES[0].id);
    }

    /// Settings opened over the list: what is typed next is not the list's filter's, though the
    /// filter is still drawn under it.
    #[gpui::test]
    fn settings_over_the_list_takes_the_keyboard_from_its_filter(cx: &mut TestAppContext) {
        let (main, cx) = open(cx);
        main.update_in(cx, |m, window, cx| {
            m.close_settings(window, cx);
            m.catalog.directory_loading = true;
            m.search_list(window, cx);
        });
        cx.run_until_parked();
        let filter = |cx: &mut VisualTestContext| {
            main.read_with(cx, |m, cx| m.home.list_filter.input.read(cx).text(cx))
        };
        cx.simulate_input("abc");
        cx.run_until_parked();
        assert_eq!(filter(cx), "abc", "the filter had the keyboard");
        main.update_in(cx, |m, window, cx| m.open_settings(None, window, cx));
        cx.run_until_parked();
        cx.simulate_input("xyz");
        cx.run_until_parked();
        assert_eq!(filter(cx), "abc", "Settings took the keyboard");
    }
}

#[cfg(test)]
mod read_tests {
    use super::{Load, Read, Reading};

    #[test]
    fn a_settled_read_is_never_untouched_again() {
        let mut r = Read::<()>::new();
        assert!(r.untouched());
        r.start(None);
        r.settle(Load::Ready(()));
        assert!(!r.untouched(), "rerank would read every top repository again");
    }

    #[test]
    fn rows_outdated_by_a_write_stay_so_through_the_next_read() {
        let mut r = Read::<()>::new();
        r.start(None);
        r.settle(Load::Ready(()));
        r.outdated_by_write();
        r.start(None);
        assert_eq!(r.reading, Reading::OutdatedByWrite, "rows from before a merge are not live");
        r.settle(Load::Ready(()));
        assert_eq!(r.reading, Reading::No);
    }
}
