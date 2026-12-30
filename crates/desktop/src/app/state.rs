use super::{
    Activity, Pane, Read,
    code::Strikes,
    composer::PrEdit,
    links::{Opening, PendingLink},
    list::Row,
    ops::MergePreview,
    tabs::{Closed, DetailKey},
};
use crate::{
    change::Change,
    diffview::DiffView,
    history::Trail,
    peek,
    select::{self, Selection},
};
use gpui::{SharedString, Task};
use murdock_core::{
    config::{Connection, RepoRef},
    forge::{ErrorKind, MergeStrategy, Person},
    usage::Stats,
};
use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
    sync::Arc,
};

pub(super) struct Home {
    pub(super) list: Read<Arc<Vec<Row>>>,
    pub(super) boot: Option<SharedString>,
    pub(super) list_filter: super::filter::ListFilter,
    /// Comments of mine not sent yet, by repository and pull request.
    pub(super) unsent: std::collections::HashMap<(usize, u64), usize>,
    /// When one of a repository's was last written here.
    pub(super) unsent_laid: std::collections::HashMap<usize, std::time::Instant>,
    pub(super) list_read_at: Option<String>,
    pub(super) list_age_shown: String,
    pub(super) cursor: murdock_kit::list::Cursor,
    pub(super) scroll: gpui::ScrollHandle,
    /// The list is the page in front, as of the last frame.
    pub(super) front: bool,
    /// The pointer is on the rows, which then stay in their groups.
    pub(super) over: bool,
    /// The row of the page that was in front last: it is marked until another is.
    pub(super) mark: Option<DetailKey>,
    /// The row whose menu was raised last. It alone is lit while that is up.
    pub(super) menu_of: Option<DetailKey>,
    pub(super) placed: super::groups::Placed,
    /// What was listed when the rows were put in their groups.
    pub(super) placed_of: Option<super::groups::Listed>,
    /// The foot asks for the coding agent to be set up.
    pub(super) agent_line: bool,
    /// How to sign in is open under the line of the problem since then, with why its sign-in did not open.
    pub(super) how_to_sign_in: Option<(std::time::Instant, Option<String>)>,
    pub(super) coming: super::coming::Coming,
    pub(super) home_repos: super::list::HomeRepos,
    pub(super) favourites: Vec<RepoRef>,
    pub(super) order: murdock_core::order::Order,
    pub(super) listed: super::top::Listed,
    pub(super) row: super::repo_row::State,
    pub(super) counts: Vec<usize>,
    pub(super) top: Vec<usize>,
    pub(super) more: crate::menu::Shown<super::top::More>,
    pub(super) more_stands: crate::popup::Kept<super::selector::Stands>,
    /// Where the menu of the repositories hangs: at the place's name, or at the row's end.
    pub(super) picker: crate::popup::Spot,
    pub(super) end: crate::popup::Spot,
    pub(super) unpicked: Vec<murdock_core::unpicked::Unpicked>,
    pub(super) builds: super::stackbuilds::StackBuilds,
}

pub(super) struct Nav {
    pub(super) place: super::selector::Place,
    pub(super) connection_scope: Option<super::selector::ConnectionScope>,
    /// The two by name.
    pub(super) kept: super::place::Kept,
    pub(super) connections: Vec<Connection>,
    /// How the page in front was come to, where that was not inside its own tab: the last is the nearest.
    pub(super) hops: Vec<super::tabs::Hop>,
    /// What Back left for another tab or the list: the last is the nearest.
    pub(super) ahead: Vec<super::tabs::Ahead>,
    /// How many pages were left for another in the same tab.
    pub(super) visits: u64,
    pub(super) before_settings: Option<super::way_back::Before>,
    pub(super) stack: super::stackswitch::State,
    pub(super) commits: super::commitswitch::State,
    /// What the strip had no room for in the last frame.
    pub(super) strip_gone: super::strip::Gone,
}

pub(super) struct Catalog {
    pub(super) directory: Vec<murdock_core::forge::directory::WorkspaceRepos>,
    pub(super) directory_task: Option<Task<()>>,
    pub(super) directory_loading: bool,
    pub(super) directory_error: Option<String>,
    pub(super) opening_repo: Option<RepoRef>,
    pub(super) cloning: Option<RepoRef>,
}

pub(super) struct Offers {
    pub(super) answered: super::offer::Answered,
    pub(super) all_offers: bool,
    pub(super) offer_pending: Option<(usize, murdock_core::stack::BranchInfo)>,
    pub(super) offers_hidden: usize,
}

pub(super) struct Who {
    pub(super) me: Option<Person>,
    pub(super) logos: std::collections::HashMap<String, String>,
    pub(super) identity_asked: Option<std::sync::Arc<murdock_core::session::Session>>,
    pub(super) repo_logos: std::collections::HashMap<String, Arc<std::path::Path>>,
    pub(super) pictures_asked: HashSet<String>,
}

pub(super) struct History {
    pub(super) activity: Vec<Activity>,
    pub(super) activity_seq: u64,
    pub(super) history_tab: bool,
    pub(super) history_view: bool,
    /// The card of the work that runs stands open over the logs icon.
    pub(super) running_open: crate::popup::Shown<()>,
    /// Since when something runs.
    pub(super) working: Option<std::time::Instant>,
    pub(super) closed: Trail<Closed>,
    pub(super) stats: Stats,
    pub(super) hovered_day: Option<chrono::NaiveDate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Dot {
    Failed,
    /// A question a sync left.
    Asks,
}

impl Notices {
    /// A failure is not hidden by a question, and what is read as it comes is seen.
    pub(super) fn mark(&mut self, dot: Dot, reading: bool) {
        if !reading && self.unseen != Some(Dot::Failed) {
            self.unseen = Some(dot);
        }
    }
}

pub(super) struct Notices {
    pub(super) toasts: murdock_kit::toast::Toasts<super::toasts::Told>,
    /// The line in History that carries on the last work that stopped, until other work on those branches starts.
    pub(super) held: Option<Activity>,
    /// What History has that nobody has looked at, told by a dot on its icon.
    pub(super) unseen: Option<Dot>,
    /// What each repository was last offered and is not answered yet: its lines in History keep their button.
    pub(super) offered: Vec<(usize, murdock_core::stack::deed::Deed)>,
    pub(super) told_expired: HashSet<String>,
    pub(super) hid_expired: HashSet<String>,
    pub(super) offline: Option<std::time::Instant>,
}

pub(super) struct Frames {
    pub(super) renders: u32,
    pub(super) looped: u32,
    pub(super) renders_since: std::time::Instant,
    pub(super) tick_owed: bool,
}

pub(super) struct Running {
    /// Tidies that failed while their repository's list was still being read.
    pub(super) untidied: Vec<(usize, String, ErrorKind)>,
    pub(super) stack_setup: murdock_kit::dialog::Held<super::stacksetup::StackSetup>,
    pub(super) rewrite: murdock_kit::dialog::Held<super::stacksetup::RewriteAsk>,
    pub(super) decline: murdock_kit::dialog::Held<super::decline::DeclineAsk>,
    /// Why each is declined, as typed, until it is.
    pub(super) whys: Vec<super::decline::Why>,
    /// The page whose two texts are shown beside each other.
    pub(super) words: Option<super::DetailKey>,
    pub(super) words_drawn: crate::popup::Kept<murdock_core::review::words::Unsent>,
    pub(super) rewrite_ok: Option<(usize, String, Vec<String>)>,
    pub(super) queue: Vec<super::runner::Queued>,
    /// How many have waited so far.
    pub(super) queued: u64,
    pub(super) fronts: Vec<Option<u64>>,
    pub(super) sending: BTreeMap<u64, super::composer::Sent>,
    pub(super) op_started: Option<std::time::Instant>,
    pub(super) op_repo: Option<usize>,
    pub(super) op_context: Option<String>,
    /// The write that ended just now left rows that say how it stands here (`in_step`).
    pub(super) rows_here: bool,
    /// What can be undone of the operation whose end is being said.
    pub(super) way_back: Option<(usize, murdock_core::git::journal::Entry)>,
    pub(super) budget_warned: bool,
    pub(super) limited_until: Option<u64>,
    /// The worktrees that go once the sync after a merge has ended: the repository, pull request and branch of each.
    pub(super) remove_after_sync: Vec<(usize, u64, String, std::path::PathBuf)>,
    pub(super) merge: murdock_kit::dialog::Held<MergePreview>,
    pub(super) merge_strategy: MergeStrategy,
    pub(super) pending_merge: Option<(usize, u64)>,
    /// The page whose merge ran nothing, as something moved first: its card comes back once the list is read.
    pub(super) merge_anew: Option<(usize, super::stackrun::Pressed)>,
    /// Why nothing merged at the last press, for the pull request whose card comes back: it stands there until that
    /// card is closed or pressed.
    pub(super) nothing_merged: Option<(usize, u64, String)>,
    /// The pull request whose waiting card said "Ask again": the next merge card of it does.
    pub(super) ask_again: Option<(usize, u64)>,
    /// Line comments posted while the host's head was moving, sent once the page is read again.
    pub(super) held_posts: Vec<super::composer::HeldPost>,
    pub(super) pending_fold: Option<(usize, u64)>,
    pub(super) follow: super::follow::Follow,
}

pub(super) struct Cards {
    pub(super) flow_card: Option<super::flowcard::FlowCard>,
    /// The one in front goes behind as it is pressed, and is seen to go as it was.
    pub(super) flow_drawn: crate::popup::Kept<super::flowcard::FlowCard>,
    pub(super) cards_behind: Vec<super::flowcard::FlowCard>,
    /// The windows of merges that stopped, until each is tried again.
    pub(super) stopped: Vec<super::flowcard::FlowCard>,
    pub(super) card_seq: u64,
    pub(super) guesses: super::guess::Guesses,
    pub(super) runs: Vec<super::stackrun::StackRun>,
    pub(super) leaving: bool,
    pub(super) leave_drawn: crate::popup::Kept<super::stackrun::LeaveSays>,
    /// Merges a host was asked for and has not made, until it shows how they went.
    pub(super) asked: Vec<super::mergeasked::AskedMerge>,
    pub(super) asked_seq: u64,
}

pub(super) struct OnScreen {
    pub(super) detail_key: Option<DetailKey>,
    pub(super) detail: Option<Read<Change>>,
    pub(super) detail_view: DiffView,
    pub(super) pane: Pane,
    pub(super) rereading: Option<DetailKey>,
    pub(super) moved_on: Option<(DetailKey, String, bool)>,
    /// A verdict the page's new commits refused, not yet said.
    pub(super) refused: Option<super::review::Refused>,
    pub(super) kept: Vec<(DetailKey, Change, std::time::Instant)>,
    pub(super) prefetch: Option<Task<()>>,
    /// The repositories whose page was opened.
    pub(super) trunks: std::collections::HashMap<usize, super::repository::Held>,
    pub(super) stack_help: crate::hover::Hover,
    pub(super) kinds_hover: crate::hover::Hover,
    pub(super) merge_hover: crate::hover::Hover,
    pub(super) merge_card: Option<super::stackcard::Held>,
    pub(super) rules: Vec<((usize, u64), RulesHeld)>,
    /// The page being read, as the list has it.
    pub(super) early: Option<(DetailKey, Change)>,
    /// By repository, how its page read last was laid out.
    pub(super) laid: std::collections::HashMap<usize, super::detail::early::Laid>,
    pub(super) newer: super::detail::newer::Shown,
    pub(super) description_whole: bool,
    pub(super) link_copied: (u64, bool),
    pub(super) arts: super::detail::artifacts::Arts,
    pub(super) nav: super::threads::Nav,
    pub(super) threads_read: ThreadsRead,
    pub(super) thread_open: Option<u64>,
    pub(super) window_w: f32,
    pub(super) window_h: f32,
    pub(super) page_w: f32,
    pub(super) person_open: crate::popup::Shown<String>,
    pub(super) person_drawn: super::people::PersonDrawn,
    /// What a step to another commit takes along.
    pub(super) takes_along: Option<super::commitswitch::Along>,
    pub(super) missed: Option<super::commitswitch::Missed>,
}

type ThreadRows = std::sync::Arc<Vec<crate::change::DiffRow>>;
/// The threads of the page in front, and the rows they were read from.
pub(super) type ThreadsRead =
    std::cell::RefCell<Option<(ThreadRows, std::rc::Rc<Vec<crate::change::Thread>>)>>;

pub(super) struct Code {
    pub(super) drag: Option<(usize, usize)>,
    pub(super) writes: bool,
    pub(super) among: Option<(usize, usize)>,
    pub(super) lines: Option<(usize, usize)>,
    /// The line the keys are on.
    pub(super) at: Option<usize>,
    pub(super) hovered_line: Option<usize>,
    pub(super) strikes: Option<(usize, String, Strikes)>,
    pub(super) selection: Option<Selection>,
    /// What was selected, and the lines picked, before the press that drags now.
    pub(super) before: (Option<Selection>, Option<(usize, usize)>),
    /// The two ends of what is selected, with the texts they are in.
    pub(super) in_texts: Option<([select::Spot; 2], [Option<SharedString>; 2])>,
    pub(super) link_over: Option<(select::Column, select::Place, Range<usize>)>,
    pub(super) focus_tree: bool,
}

/// The code index of the checkout last asked. Whoever looks a name up takes it out and puts it back, on a thread of
/// their own: the card that asked may be long closed.
pub(super) type HeldIndex = Arc<std::sync::Mutex<Option<(std::path::PathBuf, murdock_core::intel::Index)>>>;

pub(super) struct Peeking {
    pub(super) peek: crate::popup::Shown<peek::Peek>,
    pub(super) index: HeldIndex,
    pub(super) index_used: Option<std::time::Instant>,
    pub(super) peek_lookup: Option<Task<()>>,
    pub(super) peek_colouring: Option<Task<()>>,
    /// Waits for the language's own tool.
    pub(super) peek_tool: Option<Task<()>>,
    /// Waits for the code of the library a name is from.
    pub(super) peek_code: Option<Task<()>>,
    pub(super) by_itself: super::exact_ask::ExactAsk,
    /// The repositories where a tool that the person named themselves was asked about in full: from then on a line does.
    pub(super) told_of: std::collections::BTreeSet<String>,
}

pub(super) struct Editing {
    pub(super) pr_edit: Option<PrEdit>,
    pub(super) unsaved: Vec<super::unsaved::Unsaved>,
    pub(super) edit_inserts: Vec<String>,
    pub(super) discarding: bool,
    pub(super) picked_picture: Option<(DetailKey, usize)>,
    pub(super) table_cell: Option<super::tables::TableCell>,
    /// The table that fills the window: the artifact it stands in, or none for the description, and which of the
    /// tables there it is.
    pub(super) table_full: murdock_kit::dialog::Held<(Option<gpui::SharedString>, usize)>,
    /// A branch's name open for editing on its row (`rename.rs`).
    pub(super) rename: Option<super::rename::Renaming>,
    /// What the open description's editor says about media its host would not take.
    pub(super) media_note: Option<(DetailKey, String)>,
}

pub(super) struct Agents {
    pub(super) t3: Arc<murdock_core::t3::Threads>,
    /// The changes whose conflict a thread has now.
    pub(super) resolving: Vec<String>,
}

pub(super) struct Links {
    pub(super) pending_open: Option<(RepoRef, u64)>,
    pub(super) pending_link: Option<PendingLink>,
    pub(super) held: Vec<String>,
    pub(super) pending_reveal: Option<(String, Option<u32>)>,
    pub(super) pending_land: murdock_core::link::Land,
    pub(super) link_bases: Vec<(usize, String, String)>,
    pub(super) opening: murdock_kit::dialog::Held<Opening>,
}

impl Links {
    /// The base that a link gave for a branch.
    pub(super) fn base_of(&self, repo: usize, branch: &str) -> Option<&String> {
        self.link_bases.iter().find(|(r, b, _)| (*r, b.as_str()) == (repo, branch)).map(|(_, _, base)| base)
    }
}

pub(super) struct Media {
    /// The recording that plays, or is paused: one at a time.
    pub(super) film: Option<super::film::Film>,
    pub(super) film_ticking: bool,
    /// It is played over the whole window.
    pub(super) film_full: bool,
    /// The last press was on the recording in the text: the keys are its.
    pub(super) film_engaged: bool,
    pub(super) viewer: Option<super::viewer::Viewer>,
    /// The HTML artifact shown large, running where it is shown, or in a window of its own on a Linux
    /// without the engine for it (`artifact_page`).
    pub(super) page: Option<super::artifact_page::PageRun>,
    /// The pictures of pages on their tiles.
    pub(super) pages: super::detail::artifacts::Pages,
}

pub(super) struct WindowState {
    /// The window, for what is made in it later: an artifact's page (`media.rs`).
    pub(super) handle: gpui::AnyWindowHandle,
    pub(super) focus_read: Option<std::time::Instant>,
    pub(super) last_input: std::time::Instant,
    pub(super) window_active: bool,
    /// A command told the window to read again while nobody was there.
    pub(super) missed: bool,
    pub(super) enter: crate::held::Enter,
    pub(super) _escape: gpui::Subscription,
    pub(super) keyboard: super::keyboard::Keyboard,
    /// The keyboard's place on Changes and Files, over the list of files.
    pub(super) switch: gpui::FocusHandle,
    /// The cards and menus up in the last frame, and what they hung over.
    pub(super) hangs: Option<(super::keyboard::Under, Vec<super::Layer>)>,
    /// Letters and Space are the window's: no field and no page with the keyboard takes them.
    pub(super) bare_keys: bool,
    /// No field, button or dialog has the keyboard.
    pub(super) on_page: bool,
    /// The last thing pressed was a key.
    pub(super) by_keys: bool,
    pub(super) fullscreen: bool,
    pub(super) keys_open: bool,
    pub(super) keys_scroll: gpui::ScrollHandle,
    pub(super) palette: Option<super::palette::Palette>,
    pub(super) palette_generation: usize,
}

/// What the host last said a pull request's merge takes: the one copy, which the page, its Merge
/// button and the merge card are drawn from (`Main::rules_stand`).
#[derive(Default)]
pub(super) struct RulesHeld {
    pub answer: Option<murdock_core::forge::rules::Answer>,
    pub reading: bool,
    /// Answers in a row the host had not caught up in, and when it is asked again.
    pub late: u32,
    pub again: Option<std::time::Instant>,
    pub met_open: bool,
}

impl Peeking {
    pub(super) fn let_go_when_idle(&mut self) {
        let idle = self.index_used.is_none_or(|at| at.elapsed() > std::time::Duration::from_secs(120));
        if idle && !self.peek.is_up() && self.index.lock().is_ok_and(|mut held| held.take().is_some()) {
            self.index_used = None;
            crate::memory::soon();
        }
    }
}
