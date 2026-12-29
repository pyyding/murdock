use super::{
    Handler, Load, Main, Resume,
    menu::MenuFor,
    ops::StackOp,
    plural,
    state::Home,
    tabs::{Closed, DetailKey},
};
use crate::off::Off;
use crate::popup::Popup;
use crate::typo::{Role, Size, Typeset};
use crate::{
    diffview::Side,
    icon::Icon,
    select,
    theme::{
        BRANCH_ROW_H, Theme,
        list_pane::{ListPane, Lying},
        mono,
    },
    ui::{BRANCH_W, SMALL_PAD, Tip, Tips, Tone, button, dot, empty_state, error_state, meta},
};
use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, Context, Div, FontWeight, MouseButton, Stateful, Window, div, px};
use murdock_core::{
    brand::NAME,
    forge::{PrState, stack_order},
    git::Unfinished,
    stack::{BranchInfo, BranchState, BranchStatus},
};
use murdock_kit::list::{self, List, Step};
use std::sync::Arc;

use super::groups::Tops;
use super::home::PANE_PAD;
use super::row::{FILL_ROUND, Look, PLACE_PIC, Place, ROW_PAD, head, pending, pending_head, row, slot};
use crate::icon;
use murdock_core::stack::IN_FLIGHT_ASKED;

/// Work shows on History's icon after this long.
const SHOWS_WORK: std::time::Duration = std::time::Duration::from_secs(1);
/// The card of the work that runs.
const RUNNING_W: f32 = 300.;
/// Between a row's fill and the column's sides, and from there to what is in it.
pub(super) const ROW_GUTTER: f32 = 4.;

#[derive(Default)]
pub(super) struct HomeRepos(Vec<murdock_core::config::RepoRef>);

impl HomeRepos {
    pub(super) fn include(&mut self, repo: &murdock_core::config::RepoRef, count: usize) -> bool {
        if self.0.iter().any(|seen| seen.same(repo)) {
            return true;
        }
        if count == 0 {
            return false;
        }
        self.0.push(repo.clone());
        true
    }
}

#[derive(Debug, Clone)]
pub(super) enum Row {
    Repo(usize),
    Note(String),
    /// Being read again, in the group it stood in.
    Pending(Option<murdock_core::stack::Turn>),
    Branch {
        repo: usize,
        info: Box<BranchInfo>,
    },
    Stack {
        repo: usize,
        members: Vec<BranchInfo>,
    },
    More,
    MoreInFlight {
        repo: usize,
    },
    Tag(Box<super::tags::TagRow>),
    /// Over the rows of one group (`groups::grouped`).
    Head(super::groups::Head),
    /// A repository that was just added, while no row of it is there (`coming`).
    Late {
        repo: usize,
        says: super::coming::Late,
    },
    /// Under them, where some are not shown: it opens the group alone.
    All(super::groups::ViewAll),
}

impl Row {
    pub(super) fn repo(&self) -> Option<usize> {
        match self {
            Row::Branch { repo, .. }
            | Row::Stack { repo, .. }
            | Row::Repo(repo)
            | Row::Late { repo, .. }
            | Row::MoreInFlight { repo } => Some(*repo),
            Row::Tag(tag) => Some(tag.repo),
            Row::Note(_) | Row::Pending(_) | Row::More | Row::Head(_) | Row::All(_) => None,
        }
    }

    pub(super) fn branches(&self) -> &[BranchInfo] {
        match self {
            Row::Branch { info, .. } => std::slice::from_ref(info),
            Row::Stack { members, .. } => members,
            _ => &[],
        }
    }

    /// A press on it opens a page, or the rest of its group.
    pub(super) fn opens(&self) -> bool {
        matches!(self, Row::Tag(_) | Row::All(_)) || !self.branches().is_empty()
    }

    /// The one a press on the row opens: the one its word is about.
    pub(super) fn target(&self) -> Option<&BranchInfo> {
        Some(murdock_core::stack::stands(self.branches())?.about)
    }
}

pub(super) fn first_line(text: &str) -> String {
    match text.split_once(['\r', '\n']) {
        Some((first, _)) => format!("{first}…"),
        None => text.to_string(),
    }
}

/// The colour a line of the activity is said in: red where something failed, a warning's where
/// the host has not answered yet.
fn said_in(t: &Theme, failed: bool, waits: bool) -> gpui::Hsla {
    match (failed, waits) {
        (true, _) => t.error,
        (false, true) => t.warning,
        (false, false) => t.text,
    }
}

pub(super) fn infos_of(rows: &[Row], repo: usize) -> Vec<&BranchInfo> {
    rows.iter().filter(|r| r.repo() == Some(repo)).flat_map(Row::branches).collect()
}

pub(super) fn suggested(
    rows: Vec<Row>,
    fresh: impl Fn(usize, &BranchInfo) -> bool,
    all: bool,
) -> (Vec<Row>, usize) {
    let standing = |r: &Row| matches!(r, Row::Branch { info, .. } if info.offer && info.worktree.is_none());
    let newest = rows
        .iter()
        .filter(|r| standing(r))
        .filter_map(|r| match r {
            Row::Branch { repo, info } if fresh(*repo, info) => Some(info.updated.clone()),
            _ => None,
        })
        .max();
    let total = rows.iter().filter(|r| standing(r)).count();
    let mut shown = 0;
    let out: Vec<Row> = rows
        .into_iter()
        .filter(|r| {
            let Row::Branch { info, .. } = r else { return true };
            if !info.offer {
                return true;
            }
            let keep = standing(r) && (all || Some(&info.updated) == newest.as_ref());
            if keep && (all || shown == 0) {
                shown += 1;
                return true;
            }
            false
        })
        .collect();
    (out, total - shown)
}

/// Said of a repository that has nothing open.
const ALL_CLEAR: &str = "All clear — no pull requests or branches in flight";

pub(super) fn all_clear(rows: &[Row]) -> bool {
    rows.iter().all(|r| match r {
        Row::Repo(_) => true,
        Row::Note(text) => *text == ALL_CLEAR,
        _ => false,
    })
}

pub(super) fn mixed(rows: Vec<Row>) -> Vec<Row> {
    let newest = |r: &Row| r.branches().iter().map(|i| i.updated.clone()).max();
    let mut offers = Vec::new();
    let mut work = Vec::new();
    let mut notes = Vec::new();
    for row in rows {
        match &row {
            Row::Branch { info, .. } if info.offer => offers.push(row),
            Row::Branch { .. } | Row::Stack { .. } | Row::Pending(_) => work.push(row),
            Row::Note(text) if *text != ALL_CLEAR => notes.push(row),
            _ => {}
        }
    }
    offers.sort_by_key(|r| std::cmp::Reverse(newest(r)));
    work.sort_by_key(|r| std::cmp::Reverse(newest(r)));
    offers.into_iter().chain(work).chain(notes).collect()
}

pub(super) fn rows_of(
    loaded: Vec<(usize, Result<Vec<BranchInfo>, String>)>,
    trunks: &[(usize, BranchInfo)],
) -> Vec<Row> {
    rows_with(loaded, trunks, super::offer::Suggests::now())
}

fn rows_with(
    loaded: Vec<(usize, Result<Vec<BranchInfo>, String>)>,
    trunks: &[(usize, BranchInfo)],
    suggests: super::offer::Suggests,
) -> Vec<Row> {
    let mut rows = Vec::new();
    for (repo, infos) in loaded {
        rows.push(Row::Repo(repo));
        let infos = match infos {
            Ok(infos) => infos,
            Err(e) => {
                rows.push(Row::Note(e));
                continue;
            }
        };
        let mut groups: Vec<Vec<(usize, &BranchInfo)>> = Vec::new();
        for (depth, info) in stack_order(&infos) {
            if depth == 0 || groups.is_empty() {
                groups.push(vec![(depth, info)]);
            } else {
                groups.last_mut().expect("root first").push((depth, info));
            }
        }
        groups.sort_by(|a, b| {
            let newest = |g: &[(usize, &BranchInfo)]| g.iter().map(|(_, i)| i.updated.clone()).max();
            newest(b).cmp(&newest(a))
        });
        let (offers, rest): (Vec<_>, Vec<_>) =
            groups.into_iter().partition(|g| g.len() == 1 && suggests.offers(g[0].1));
        let done = |i: &BranchInfo| matches!(i.state, BranchState::Merged | BranchState::Declined);
        let (rest, left_out): (Vec<_>, Vec<_>) = rest.into_iter().partition(|g| {
            let undecided = |i: &BranchInfo| i.pr.is_none() && matches!(i.state, BranchState::Branch { .. });
            if !suggests.branches && g.iter().all(|(_, i)| undecided(i)) {
                return false;
            }
            if g.len() > 1 {
                return !g.iter().all(|(_, i)| done(i));
            }
            !(done(g[0].1) || matches!(g[0].1.state, BranchState::Branch { .. }))
        });
        if !left_out.is_empty() {
            tracing::info!(
                target: "murdock::ui",
                "{} branches with nothing decided about them, or no pull request, are not shown",
                left_out.len()
            );
        }
        let trunk = trunks.iter().find(|(r, _)| *r == repo).map(|(_, i)| i);
        if offers.is_empty() && rest.is_empty() && trunk.is_none() {
            rows.push(Row::Note(ALL_CLEAR.into()));
        }
        for group in offers {
            rows.push(Row::Branch { repo, info: Box::new(group[0].1.clone()) });
        }
        if let Some(info) = trunk {
            rows.push(Row::Branch { repo, info: Box::new(info.clone()) });
        }
        for group in rest {
            let mut members = group.into_iter().map(|(_, info)| info.clone());
            rows.push(match members.len() {
                1 => Row::Branch { repo, info: Box::new(members.next().expect("one member")) },
                _ => Row::Stack { repo, members: members.collect() },
            });
        }
    }
    rows
}

pub(super) fn uncommitted(n: usize) -> String {
    format!("{n} uncommitted file{}", plural(n))
}

pub(super) struct RepoMeta {
    label: String,
    picture: Option<Arc<std::path::Path>>,
    branch: Option<Arc<BranchStatus>>,
    cleanup: Option<(String, String)>,
    hop_from: Option<String>,
    can_clone: bool,
    cloning: bool,
    count: usize,
}

pub(super) struct RepoHandlers {
    cleanup: Handler<usize>,
    pull_trunk: Handler<usize>,
    hop_back: Handler<usize>,
    clone: Handler<usize>,
}

pub(super) fn repo_row(
    t: &Theme,
    ix: usize,
    repo: usize,
    meta_: &RepoMeta,
    on: &RepoHandlers,
) -> Stateful<Div> {
    let RepoHandlers { cleanup, pull_trunk, hop_back, clone } = on;
    let mark = crate::ui::repo_mark(&meta_.label, meta_.picture.as_ref(), icon::SIZE);
    let mut row = div().flex().items_center().gap_x_3().child(
        div().flex().items_center().gap_2().child(mark).child(
            div()
                .type_size(Size::Body)
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text)
                .child(meta_.label.clone()),
        ),
    );
    if meta_.count > 0 {
        row = row.child(meta(t, meta_.count.to_string()));
    }
    if let Some(begun) = meta_.branch.as_ref().and_then(|st| st.unfinished) {
        let says = murdock_core::notice::capitalised(&begun.says());
        row = row.child(div().type_size(Size::Meta).text_color(t.warning).child(select::read_ticked(says)));
    }
    if let Some(st) = meta_.branch.as_ref().filter(|st| trunk_has_news(st)) {
        row = row.child(trunk_state(t, st));
        if st.trunk_behind > 0 && st.trunk_unpushed.is_empty() {
            let pull = pull_trunk.clone();
            row = row.child(
                button("pull-trunk", "Pull")
                    .icon(Icon::Pull)
                    .small()
                    .tooltip(format!("Fast-forward {} to origin/{}", st.trunk, st.trunk))
                    .on_click(move |_, window, cx| pull(&repo, window, cx)),
            );
        }
    }
    row = row.child(div().flex_1());
    if let Some((label, tooltip)) = &meta_.cleanup {
        let cleanup = cleanup.clone();
        row = row.child(
            button("cleanup", label.clone())
                .small()
                .tooltip(tooltip.clone())
                .on_click(move |_, window, cx| cleanup(&repo, window, cx)),
        );
    }
    if let Some(from) = &meta_.hop_from {
        let hop_back = hop_back.clone();
        row = row.child(
            button("hop-back", format!("Back to {from}"))
                .outlined()
                .max_w(BRANCH_W)
                .small()
                .tone(Tone::Warning)
                .on_click(move |_, window, cx| hop_back(&repo, window, cx)),
        );
    }
    if meta_.can_clone {
        let clone = clone.clone();
        row = row.child(
            button(("repo-clone", ix), "Clone")
                .outlined()
                .small()
                .pressed(meta_.cloning)
                .tooltip("Clone into this connection's directory, to work on its branches here")
                .on_click(move |_, window, cx| clone(&repo, window, cx)),
        );
    }
    slot(("repo", ix)).child(row.w_full().min_w_0().h_full().px(px(ROW_PAD)))
}

fn more_row(ix: usize, more: impl Fn(&mut Window, &mut App) + 'static) -> Stateful<Div> {
    foot_row(ix, "Show more".into(), format!("Ask the host for {} more", super::filter::PAGE), more)
}

fn foot_row(
    ix: usize,
    label: String,
    tip: String,
    on: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    slot(("more", ix)).child(div().flex().items_center().pl(px(ROW_PAD - SMALL_PAD)).child(
        button(("show-more", ix), label).small().tooltip(tip).on_click(move |_, window, cx| on(window, cx)),
    ))
}

pub(super) fn pending_rows(t: &Theme, w: f32, headed: bool, site: &'static str) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .w_full()
        .overflow_hidden()
        .children(headed.then(|| pending_head(t, site)))
        .children((0..PENDING_ROWS).map(|ix| pending(t, ix, w, site)))
        .into_any_element()
}

/// As many as a usual window shows.
const PENDING_ROWS: usize = 16;

pub(super) fn note_row(t: &Theme, ix: usize, text: &str) -> Stateful<Div> {
    div()
        .id(("note", ix))
        .w_full()
        .h(px(BRANCH_ROW_H))
        .flex()
        .items_center()
        .px(px(PANE_PAD))
        .child(meta(t, text.to_string()))
}

fn trunk_has_news(st: &BranchStatus) -> bool {
    st.trunk_behind > 0 || !st.trunk_unpushed.is_empty() || (st.is_trunk() && st.dirty > 0)
}

pub(super) fn trunk_state(t: &Theme, st: &BranchStatus) -> Div {
    let ahead = st.trunk_unpushed.len();
    let colour = trunk_tone(t, st);
    let mut text = match (st.trunk_behind, ahead) {
        _ if st.no_origin => format!("{} · no origin", st.trunk),
        (0, 0) => format!("{} · up to date", st.trunk),
        (0, n) => format!("{} · {n} to push", st.trunk),
        (behind, 0) => format!("{} · {behind} behind", st.trunk),
        (behind, n) => format!("{} · {behind} behind · {n} to push", st.trunk),
    };
    if st.is_trunk() && st.dirty > 0 {
        text.push_str(&format!(" · {}", uncommitted(st.dirty)));
    }
    div().type_size(Size::Meta).font_family(mono()).whitespace_nowrap().text_color(colour).child(text)
}

fn trunk_tone(t: &Theme, st: &BranchStatus) -> gpui::Hsla {
    if st.trunk_behind > 0 { t.warning } else { t.text_muted }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fill {
    None,
    /// Under the pointer.
    Cursor,
    /// The row somebody came back from, or the one the list starts on.
    Marked,
    /// Where the keyboard is: the pointer's fill, with a ring.
    Keys,
}

impl Fill {
    /// `menu` is the row whose menu is up: the pointer has left it for that, and no other is meant.
    fn of(cursor: list::Cursor, ix: usize, mark: Option<usize>, menu: Option<usize>) -> Fill {
        match () {
            _ if menu.is_some() => match menu == Some(ix) {
                true => Fill::Cursor,
                false => Fill::None,
            },
            _ if cursor.keyed(ix) => Fill::Keys,
            _ if mark == Some(ix) || cursor.started(ix) => Fill::Marked,
            _ if cursor.is(ix) => Fill::Cursor,
            _ => Fill::None,
        }
    }
    pub(super) fn lying(self, pane: &ListPane) -> &Lying {
        match self {
            Fill::None => &pane.rest,
            Fill::Marked => &pane.marked,
            Fill::Cursor | Fill::Keys => &pane.hover,
        }
    }
    pub(super) fn keyed(self) -> bool {
        self == Fill::Keys
    }
    pub(super) fn lit(self) -> bool {
        self != Fill::None
    }
}

pub(super) fn state_says(state: &BranchState) -> String {
    match state {
        BranchState::Branch { commits } => {
            format!("A branch: {} of its own, and no pull request decided on yet", commit_count(*commits))
        }
        BranchState::Local { .. } => "A pull request that exists only here — the host has not seen it".into(),
        BranchState::NotKnown => {
            "It was pushed, and the host did not say whether it has a pull request".into()
        }
        BranchState::Open { draft: true, .. } => "A draft: marked on the host as not ready for review".into(),
        BranchState::Open { approved: true, .. } => "Open on the host, and approved".into(),
        BranchState::Open { approved: false, .. } => "Open on the host, waiting for review".into(),
        BranchState::TrunkAhead { ahead } => {
            format!("Trunk has {} the host does not", commit_count(*ahead))
        }
        BranchState::Unpushed { ahead } => {
            format!("{} here that the host does not have", commit_count(*ahead))
        }
        BranchState::NeedsUpdate => "Its parent moved: restack before the host can merge it".into(),
        BranchState::Unmergeable { onto } => format!("Merging it into {onto} would conflict"),
        BranchState::Outdated { .. } => state.pill(),
        BranchState::Conflict => murdock_core::notice::capitalised(&Unfinished::Rebase.says()),
        BranchState::RemoteChanged => {
            "Origin has commits this repository never pushed: Pull, or Force push from the menu".into()
        }
        BranchState::Behind { by } => format!(
            "Origin has {} on top of what is here: Pull, or Force push from the menu to drop {}",
            commit_count(*by),
            if *by == 1 { "it" } else { "them" }
        ),
        BranchState::Diverged => {
            format!(
                "Rebased by hand onto something else: the parent {NAME} has is a guess until it is \
                 tracked again"
            )
        }
        BranchState::ParentGone { parent, .. } => format!("It sat on {parent}, which is gone"),
        BranchState::Merged => "Merged on the host".into(),
        BranchState::Declined => "Closed on the host without merging".into(),
        BranchState::Theirs { author, draft: true, .. } => {
            format!("{} draft: marked on the host as not ready for review", owner(author))
        }
        BranchState::Theirs { author, review_requested: true, .. } => {
            format!("{} pull request, and my review is requested", owner(author))
        }
        BranchState::Theirs { author, .. } => format!("{} pull request", owner(author)),
    }
}

/// The same of a whole row, which knows besides whether its branch was rewritten here.
pub(super) fn row_says(info: &BranchInfo) -> String {
    murdock_core::stack::newer::sentence(info).unwrap_or_else(|| state_says(&info.state))
}

fn shown_as(state: &BranchState) -> Option<BranchState> {
    match state {
        BranchState::Outdated { ahead: 0, draft, .. } => {
            Some(BranchState::Open { approved: false, draft: *draft })
        }
        BranchState::Outdated { ahead, .. } => Some(BranchState::Unpushed { ahead: *ahead }),
        _ => None,
    }
}

fn owner(author: &str) -> String {
    if author == "your" { "your".into() } else { format!("{author}'s") }
}

pub(super) fn commit_count(n: usize) -> String {
    format!("{n} commit{}", plural(n))
}

pub(super) fn state_icon(state: &BranchState) -> Icon {
    let shown = shown_as(state);
    match shown.as_ref().unwrap_or(state) {
        BranchState::Branch { .. } => Icon::Branch,
        BranchState::Local { .. } => Icon::PrLocal,
        BranchState::NotKnown => Icon::Branch,
        BranchState::Open { draft: true, .. } => Icon::PrDraft,
        BranchState::Open { approved: true, .. } => Icon::PrApproved,
        BranchState::Open { approved: false, .. } => Icon::PrOpen,
        BranchState::TrunkAhead { .. } | BranchState::Unpushed { .. } => Icon::Unpushed,
        BranchState::NeedsUpdate | BranchState::Outdated { .. } => Icon::Refresh,
        BranchState::Conflict | BranchState::Unmergeable { .. } => Icon::Conflict,
        BranchState::RemoteChanged | BranchState::Behind { .. } => Icon::RemoteChanged,
        BranchState::Diverged | BranchState::ParentGone { .. } => Icon::Diverged,
        BranchState::Merged => Icon::PrMerged,
        BranchState::Declined => Icon::PrDeclined,
        BranchState::Theirs { draft: true, .. } => Icon::PrDraft,
        BranchState::Theirs { review_requested: true, .. } => Icon::ReviewRequested,
        BranchState::Theirs { .. } => Icon::PrOpen,
    }
}

pub(super) fn state_tone(state: &BranchState) -> Tone {
    let shown = shown_as(state);
    match shown.as_ref().unwrap_or(state) {
        BranchState::Branch { .. }
        | BranchState::Local { .. }
        | BranchState::NotKnown
        | BranchState::TrunkAhead { .. } => Tone::Neutral,
        BranchState::Unpushed { .. }
        | BranchState::NeedsUpdate
        | BranchState::Outdated { .. }
        | BranchState::Diverged
        | BranchState::ParentGone { .. }
        | BranchState::RemoteChanged
        | BranchState::Behind { .. } => Tone::Warning,
        BranchState::Open { draft: true, .. } => Tone::Neutral,
        BranchState::Open { approved: true, .. } => Tone::Success,
        BranchState::Open { approved: false, .. } => Tone::Info,
        BranchState::Merged => Tone::Purple,
        BranchState::Declined => Tone::Neutral,
        BranchState::Conflict | BranchState::Unmergeable { .. } => Tone::Danger,
        BranchState::Theirs { draft: true, .. } => Tone::Neutral,
        BranchState::Theirs { review_requested: true, .. } => Tone::Accent,
        BranchState::Theirs { .. } => Tone::Neutral,
    }
}

pub(super) struct OfferHandlers {
    pub(super) create: Handler<usize>,
    pub(super) dismiss: Handler<usize>,
}

fn offer_controls(
    ix: usize,
    info: &BranchInfo,
    on: &OfferHandlers,
    acting: bool,
    local_only: bool,
    key: &gpui::SharedString,
) -> Div {
    let (create, dismiss) = (on.create.clone(), on.dismiss.clone());
    let answer = match &info.worktree {
        Some(path) => button(("offer", ix), "Remove worktree").small().tone(Tone::Danger).tooltip(format!(
            "Delete {} and the branch {}; refused if the worktree holds uncommitted or untracked files",
            path.display(),
            info.branch
        )),
        None if let Some(trunk) = &info.lands_on => {
            button(("offer", ix), murdock_core::stack::land_label(trunk))
                .icon(Icon::Merge)
                .small()
                .primary()
                .tooltip(format!(
                    "Put {} on {trunk} and push {trunk}: no pull request. A plain push, so {trunk} is never \
                 written over; the branch and its clean worktree go after",
                    info.branch
                ))
        }
        None => super::offer::new_pr_button(
            ("offer", ix),
            &info.branch,
            &info.destinations,
            super::offer::opens_on_host(info, local_only),
            false,
        )
        .primary()
        .disabled(info.destinations.is_empty()),
    };
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            button(("offer-no", ix), "Hide")
                .icon(Icon::Close)
                .small()
                .disabled(acting)
                .tooltip(format!("{HIDE}; Branches still lists it"))
                .revealed(key)
                .on_click(move |_, window, cx| dismiss(&ix, window, cx)),
        )
        .child(
            answer
                .disabled(acting)
                .revealed(key)
                // grid: the destination is read whole, and a narrow column still has Hide beside it.
                .max_w(185.)
                .on_click(move |_, window, cx| create(&ix, window, cx)),
        )
}

pub(super) const HIDE: &str = "Hide until its next commit";

pub(super) struct BranchHandlers {
    pub(super) create: Handler<usize>,
}

pub(super) fn branch_controls(
    t: &Theme,
    ix: usize,
    info: &BranchInfo,
    on: &BranchHandlers,
    local_only: bool,
) -> Option<Div> {
    let mut end: Vec<AnyElement> = Vec::new();
    if info.facts.dismissed && matches!(info.state, BranchState::Branch { .. }) {
        let says =
            Tip::of("Hidden from In flight until its next commit").keys(Some("right-click to show it again"));
        end.push(div().id(("branch-hidden", ix)).child("hidden").tip(says).into_any_element());
    }
    if let BranchState::Branch { commits } | BranchState::Local { commits } = info.state {
        end.push(format!("{commits} ahead").into_any_element());
    }
    if !info.facts.local {
        let says = Tip::of("Only on origin").keys(Some("this clone has no branch of that name"));
        end.push(div().id(("branch-origin", ix)).child("origin").tip(says).into_any_element());
    }
    if matches!(info.state, BranchState::Branch { .. }) && info.facts.local {
        let create = on.create.clone();
        let on_host = super::offer::opens_on_host(info, local_only);
        end.push(
            button(("branch-create", ix), if on_host { "Create PR" } else { "Create local PR" })
                .icon(if on_host { Icon::PrOpen } else { Icon::PrLocal })
                .small()
                .outlined()
                .tooltip(if on_host {
                    format!("Open {}'s pull request on the host", info.branch)
                } else {
                    format!("Make {} a pull request here; nothing is pushed", info.branch)
                })
                .raises_if(super::offer::only_destination(&info.destinations).is_none())
                .on_click(move |_, window, cx| create(&ix, window, cx))
                .into_any_element(),
        );
    }
    let row = div().flex().items_center().gap_2().typeset(t, Role::Meta);
    (!end.is_empty()).then(|| row.children(end))
}

pub(super) fn tone_of(info: &BranchInfo) -> Tone {
    match info.changes_requested() {
        true => Tone::Danger,
        false => state_tone(&info.stands_as()),
    }
}

/// The sign of how it stands, which says it without the colour of [`tone_of`].
pub(super) fn sign_of(info: &BranchInfo) -> Icon {
    match tone_of(info) {
        Tone::Danger if info.changes_requested() => Icon::Bang,
        Tone::Success => Icon::Tick,
        _ => state_icon(&info.state),
    }
}

impl crate::app::Repos {
    pub(super) fn repo_label(&self, repo: usize) -> String {
        self.get(repo).map(|r| r.session.repo.repo.clone()).unwrap_or_default()
    }

    pub(super) fn header_speaks(&self, repo: usize) -> bool {
        let Some(r) = self.get(repo) else { return false };
        r.hop.is_some()
            || (r.session.git.is_none() && !r.session.repo.is_local())
            || r.branch.as_ref().is_some_and(|st| {
                st.unfinished.is_some()
                    || trunk_has_news(st)
                    || st.pr.as_ref().is_some_and(|p| p.state == PrState::Merged)
            })
    }

    /// What to say beside a pull request while a rebase is unfinished in its checkout.
    pub(super) fn rebase_here(&self, repo: usize) -> Option<String> {
        let begun = self.get(repo)?.branch.as_ref()?.unfinished?;
        (begun == Unfinished::Rebase).then(|| murdock_core::notice::capitalised(&begun.says()))
    }

    pub(super) fn quiet_headers(&self, rows: Vec<Row>) -> Vec<Row> {
        rows.into_iter().filter(|r| !matches!(r, Row::Repo(x) if !self.header_speaks(*x))).collect()
    }
}

/// What an empty list says. `read`: every one of `names` was read; `local`: they have no host.
fn none_open(names: &[&str], read: bool, local: Option<String>, branches: bool) -> String {
    let them = match names {
        [one] => (*one).to_string(),
        some => format!("these {} repositories", some.len()),
    };
    match local {
        _ if !read => "What is open shows up here once it is read.".into(),
        Some(name) if branches => {
            format!("Commit on a branch in {name}, then refresh. The branch shows up here.")
        }
        Some(_) => "Local pull requests show up here. Make one from any branch.".into(),
        None if branches => format!(
            "No pull request is open in {them}. New ones show up here, and so do branches with commits of their own."
        ),
        None => {
            format!("No pull request is open in {them}. New ones show up here, yours and your teammates’.")
        }
    }
}

impl Home {
    /// The branches of a repository as the list has them. None where it is not read.
    pub(super) fn branches(&self, repo: usize) -> Option<Vec<&BranchInfo>> {
        self.rows().ready().map(|rows| infos_of(rows, repo))
    }

    pub(super) fn infos(&self, repo: usize) -> Option<Vec<BranchInfo>> {
        Some(self.branches(repo)?.into_iter().cloned().collect())
    }
}

impl Main {
    pub(super) fn info_of(&self, repo: usize, branch: &str) -> Option<&BranchInfo> {
        let shown = self.home.branches(repo).into_iter().flatten().find(|i| i.branch == branch);
        shown.or_else(|| self.repos.get(repo)?.read.ready()?.iter().find(|i| i.branch == branch))
    }

    /// Whether what moves this branch runs in the checkout this window has open, and not in one of its own.
    pub(super) fn moves_here(&self, repo: usize, branch: &str) -> bool {
        self.info_of(repo, branch).is_none_or(|i| i.facts.rebase_here)
    }

    /// Whether the host may have a pull request for a branch that shows none: it did not say.
    pub(super) fn pr_not_known(&self, repo: usize, branch: &str) -> bool {
        match self.info_of(repo, branch) {
            Some(info) => info.pr_not_known(),
            None => self.host_is_away(repo) || self.host_unasked(repo),
        }
    }

    /// A key of the list that has the keyboard, or of the code.
    pub(super) fn walk(&mut self, step: Step, cx: &mut Context<Self>) {
        if self.step_theme(step, cx) || self.covered() || self.step_list(step, cx) {
            return;
        }
        if self.reads_text() {
            if self.reading.artifact_fills() {
                return self.step_artifact_down(step, cx);
            }
            return self.reading.step_text(step, cx);
        }
        if self.reading.detail.is_some() {
            match self.reading.detail_view.side() {
                _ if !self.code_in_front() => {}
                Side::Tree | Side::Page => self.reading.step_tree(step, cx),
                _ => self.reading.step_code(step, cx),
            }
            return;
        }
        let Load::Ready(rows) = self.home.shown() else { return };
        let tops = Tops::of(rows);
        let list = List {
            len: rows.len(),
            lands: &|ix| self.home.selectable(ix),
            stands: &|ix| tops.top(ix)..tops.top(ix + 1),
            seen: self.home.seen(self.reading.window_h),
        };
        let mut cursor = self.home.cursor;
        let Some(ix) = cursor.step(step, &list) else { return };
        self.home.cursor = cursor;
        self.home.bring(ix, self.reading.window_h);
        self.related.steps(ix, cx);
        self.prefetch_selected(cx);
        crate::frames::notify(cx);
    }

    /// The card of the row the keyboard is on, or puts it away.
    pub(super) fn look_at_row(&mut self, cx: &mut Context<Self>) {
        let ix = self.home.cursor.resting();
        if self.at_home() && self.home.branch_at(ix).is_some() {
            self.home.cursor.take(ix);
            self.home.bring(ix, self.reading.window_h);
            self.related.asked(ix, cx);
            crate::frames::notify(cx);
        }
    }

    pub(super) fn render_main(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let body = match &self.settings {
            Some(settings) => {
                let usage = (settings.section == crate::settings::Section::Usage)
                    .then(|| self.render_how(t, cx).into_any_element());
                settings.render(t, usage, &self.updates.commits(), cx).into_any_element()
            }
            None => self.render_home(t, cx).into_any_element(),
        };
        div().flex().flex_col().size_full().child(body)
    }

    pub(super) fn open_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            self.close_settings(window, cx);
            if self.settings.is_some() {
                return;
            }
        }
        self.drop_selection();
        self.history.history_tab = true;
        self.history.history_view = true;
        self.notices.unseen = None;
        tracing::info!(target: "murdock::ui", "open History");
        crate::frames::notify(cx);
    }

    pub(super) fn leave_history(&mut self, cx: &mut Context<Self>) {
        if self.history.history_view {
            self.history.history_view = false;
            self.drop_selection();
            crate::frames::notify(cx);
        }
    }

    pub(super) fn close_history(&mut self, cx: &mut Context<Self>) {
        self.leave_history(cx);
        if std::mem::take(&mut self.history.history_tab) {
            self.remember_closed(Closed::History);
        }
        crate::frames::notify(cx);
    }

    pub(super) fn render_history(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let on_text = self.on_select(cx);
        let context = self.on_context(cx);
        let within = select::Within {
            column: select::column::HISTORY,
            sel: self.code.selection.as_ref(),
            on: &on_text,
        };
        // One column with the list's, and the wheel turns it from anywhere.
        let w = self.home_w();
        let lines = self.history.activity.len();
        let seat = |el: Div| div().flex().flex_none().justify_center().child(el.w(px(w)).flex_none());
        let entries = crate::scroll::y(div().id("history-items"));
        let mut entries =
            select::ground(entries, within.column, &on_text).flex().flex_col().flex_1().min_h_0();
        if self.history.activity.is_empty() {
            entries = entries.child(seat(div().py_3().px(px(PANE_PAD)).child(meta(t, "No activity yet"))));
        }
        for (ix, a) in self.history.activity.iter().rev().enumerate() {
            let text = format!("{}  {}", a.when, a.text);
            let raise = context.clone();
            let item = div()
                .id(("history-item", ix))
                .flex()
                .items_start()
                .gap_2()
                .px(px(PANE_PAD - ROW_GUTTER))
                .py_2()
                .rounded_xl()
                .hover(move |s| s.bg(t.ghost_hover))
                .on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                    raise(&(MenuFor::History(ix), ev.position), window, cx);
                })
                .when(a.failed, |d| d.child(div().pt_1p5().child(dot(t.error))))
                .child(
                    select::prose(t, within, ix, text)
                        .flex_1()
                        .min_w_0()
                        .type_size(Size::Small)
                        .text_color(said_in(t, a.failed, a.waits)),
                )
                .children(self.resume_way(a, cx));
            entries = entries.child(seat(div().px(px(ROW_GUTTER)).child(item)));
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .pt_4()
            .child(seat(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .h(px(super::filter::TABS_H))
                    .px(px(PANE_PAD))
                    .child(div().typeset(t, Role::Heading).child("History"))
                    .children((lines > 0).then(|| meta(t, format!("{lines} item{}", super::plural(lines))))),
            ))
            .child(entries)
    }

    /// Something has run long enough for the logs' icon to say so: what is over in a moment does not flicker.
    pub(super) fn at_work(&self) -> bool {
        self.history.working.is_some_and(|since| since.elapsed() >= SHOWS_WORK)
    }

    /// Once a frame, before it is drawn.
    pub(super) fn settle_work(&mut self, cx: &mut Context<Self>) {
        let runs = self.ops.any() || (self.home.reloading() && matches!(self.home.rows(), Load::Ready(_)));
        if runs && self.history.working.is_none() {
            self.history.working = Some(std::time::Instant::now());
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SHOWS_WORK).await;
                this.update(cx, |_, cx| crate::frames::notify(cx)).ok();
            })
            .detach();
        } else if !runs {
            self.history.working = None;
        }
    }

    /// The way to History. While work runs a small arc turns at its shoulder, it says on hover what runs, and
    /// opens a card with what stops it; a failure nobody has looked at leaves a dot there.
    pub(super) fn logs_way(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let way = button("activity", "").icon(Icon::History);
        // In the corner it stands over Settings, and in the strip it is as high as what is beside it.
        let (way, (down, in_)) = if self.corner_free() { (way.small(), (0., 0.)) } else { (way, (1., 2.)) };
        if !self.at_work() {
            if self.history.history_view && self.settings.is_none() {
                return None;
            }
            let mut said = self.history.activity.iter().rev();
            let last =
                said.find(|a| a.failed || a.resume.is_some()).filter(|_| self.notices.unseen.is_some());
            let way = way.spoken("History").tooltip(match last {
                Some(a) => format!("History · {}", first_line(&a.text)),
                None => "History".to_string(),
            });
            let way =
                way.on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_history(window, cx)));
            let mark = self.notices.unseen.map(|dot| {
                let ink = match dot {
                    super::state::Dot::Failed => t.error,
                    super::state::Dot::Asks => t.text_muted,
                };
                // glyph: the dot on the icon's shoulder.
                div().absolute().top(px(4. + down)).right(px(4. + in_)).size(px(5.)).rounded_full().bg(ink)
            });
            return Some(div().relative().child(way).children(mark));
        }
        let step = self.cards.runs.iter().find(|r| r.going()).and_then(|r| r.step());
        let label = self.ops.specs().last().map(|s| super::runner::doing(&s.label));
        let says = match step.or(label) {
            Some(what) => format!("{what}…"),
            None => "Reading the list…".to_string(),
        };
        let way = way.spoken(says.clone()).tooltip(says.clone()).raises().on_click(cx.listener(
            |this, _: &ClickEvent, window, cx| {
                let card = Popup::open(crate::popup::pressed(window), cx);
                this.history.running_open.open(card, (), cx);
                crate::frames::notify(cx);
            },
        ));
        let card = self.history.running_open.drawn(cx).map(|(popup, _)| popup.clone());
        let card = card.map(|popup| crate::ui::popover(t, &popup, self.running_card(says, cx)));
        // glyph: the arc on the icon's shoulder, parted from it by the ground.
        let arc = div()
            .absolute()
            .top(px(1. + down))
            .right(px(1. + in_))
            .p(px(1.5)) // glyph: the ring of ground around it.
            .rounded_full()
            .bg(t.background)
            .child(crate::ui::turning_arc(t.accent, 8., cx.reduce_motion()));
        Some(div().relative().child(way).child(arc).children(card))
    }

    /// What runs, and what can be done about it: its steps, and its end.
    fn running_card(&self, says: String, cx: &mut Context<Self>) -> Div {
        let run = self.cards.runs.iter().find(|r| r.going());
        let mut hung = self.cards.runs.iter().filter(|r| r.stuck());
        let hung = hung.find_map(|r| self.ops.merging_stack(r.repo));
        let cancel = self.ops.cancellable(std::time::Instant::now()).or(hung);
        let cancel = cancel.map(|r| (r.id, r.spec.label.clone())).map(|(id, label)| {
            button("cancel-op", "Cancel")
                .small()
                .outlined()
                .tooltip(format!("Stop waiting for {label}; refresh afterwards to see what it did"))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.cancel_op(id, cx)))
        });
        let steps = self.cards.steps_behind().then(|| {
            button("show-steps", "Steps")
                .small()
                .outlined()
                .tooltip("Show the running write's steps")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.history.running_open.shut(cx);
                    this.show_steps(cx)
                }))
        });
        let history = button("running-history", "History").small().on_click(cx.listener(
            |this, _: &ClickEvent, window, cx| {
                this.history.running_open.shut(cx);
                this.open_history(window, cx)
            },
        ));
        let card = div().w(px(RUNNING_W)).flex().flex_col().gap_2().p_3().child(select::read(says));
        card.children(self.next_lines(cx)).child(
            div()
                .flex()
                .items_center()
                .gap_1()
                // Its word, not its box, starts under the words above.
                .child(div().ml(px(-SMALL_PAD)).child(history))
                .child(div().flex_1())
                .children(steps)
                .children(run.and_then(|r| self.stop_button(r.repo, cx)))
                .children(cancel),
        )
    }

    /// What carries on a write that stopped, beside its line in History: the toast that offered it goes.
    pub(super) fn resume_way(&self, a: &super::Activity, cx: &mut Context<Self>) -> Option<AnyElement> {
        let resume = a.resume.clone()?;
        let kept = match &resume {
            // Asked again, the question has its button on its newest line.
            Resume::Op(repo, StackOp::Agree(deed)) => {
                let same = |x: &&super::Activity| matches!(&x.resume, Some(Resume::Op(r, StackOp::Agree(d))) if r == repo && d == deed);
                self.notices.offered.iter().any(|(r, d)| r == repo && d == deed)
                    && self.history.activity.iter().rev().find(same).is_some_and(|x| std::ptr::eq(x, a))
            }
            _ => self.notices.held.as_ref().is_some_and(|f| f.when == a.when && f.text == a.text),
        };
        if !kept {
            return None;
        }
        let tip = match resume {
            Resume::Settings => "The host rejected the credentials; the fix is in Settings",
            Resume::Token(_) => "Settings on this connection, its token and what it may do",
            Resume::Undo { .. } => "Put back what it did before it stopped",
            Resume::CleanUp { .. } => "Delete here what merged, and restack what sits on it",
            Resume::Op(_, StackOp::Agree(_)) => "Undo cannot take it back",
            _ => "Run it again; it carries on from where it stopped",
        };
        let way = button("resume-op", resume.label()).small().primary().tooltip(tip);
        let way = way.on_click(
            cx.listener(move |this, _: &ClickEvent, window, cx| this.resume(resume.clone(), window, cx)),
        );
        Some(way.into_any_element())
    }

    fn only_local(&self) -> Option<String> {
        let read = self.queried_repos();
        let local = !read.is_empty() && read.iter().all(|&ix| self.repos[ix].session.local_only());
        local.then(|| match read[..] {
            [ix] => self.repos[ix].session.repo.repo.clone(),
            _ => "one of your repositories".into(),
        })
    }

    fn nothing_in_flight(&self) -> String {
        let of = self.queried_repos();
        let names = of.iter().filter_map(|ix| Some(self.repos.get(*ix)?.session.repo.repo.as_str()));
        let read = of.iter().all(|ix| self.repos.get(*ix).is_some_and(super::coming::heard_of));
        none_open(&names.collect::<Vec<_>>(), read, self.only_local(), super::offer::Suggests::now().branches)
    }

    pub(super) fn nothing_connected(&self) -> bool {
        let empty = matches!(self.home.shown(), Load::Ready(rows) if rows.is_empty());
        empty
            && self.repos.is_empty()
            && self.nav.connections.is_empty()
            && self.catalog.directory.is_empty()
            && !self.catalog.directory_loading
            && self.catalog.opening_repo.is_none()
            && !self.home.reloading()
    }

    /// The first thing a person does here.
    pub(super) fn render_connect(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let says =
            "Connect an account to see its pull requests, or open a repository that is on this computer.";
        let asks = empty_state(
            t,
            "No repositories yet",
            Some(says.into()),
            [
                button("empty-connect", "Connect an account").primary().on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.open_onboarding(window, cx)),
                ),
                button("empty-local", "Open a local repository").outlined().on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.open_local_form(window, cx)),
                ),
            ],
        );
        // As wide as `empty_state` makes its text, with the room around it.
        div().flex().w_full().max_w(px(424.)).child(asks)
    }

    pub(super) fn render_prs(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        match self.home.shown() {
            Load::Loading => pending_rows(t, self.home_w(), self.home.list_filter.groups(), "list-loading"),
            Load::Failed(msg) => {
                let text = msg.clone();
                error_state(
                    t,
                    "Could not read the pull requests",
                    msg,
                    vec![
                        button("retry", "Retry")
                            .primary()
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.refresh(cx))),
                        button("open-settings", "Open settings").outlined().on_click(cx.listener(
                            |this, _: &ClickEvent, window, cx| this.open_settings(None, window, cx),
                        )),
                        button("copy-error", "Copy the message").on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| {
                                this.copy_text("the message", text.clone(), cx)
                            },
                        )),
                    ],
                    self.code.selection.as_ref(),
                    &self.on_select(cx),
                )
            }
            Load::Ready(rows)
                if rows.is_empty()
                    && (self.catalog.opening_repo.is_some()
                        || self.home.reloading()
                        || self.chosen_unread()) =>
            {
                pending_rows(t, self.home_w(), self.home.list_filter.groups(), "list-reopening")
            }
            Load::Ready(rows)
                if rows.is_empty() && self.catalog.directory_loading && self.repos.is_empty() =>
            {
                pending_rows(t, self.home_w(), self.home.list_filter.groups(), "list-directory")
            }
            Load::Ready(rows) if rows.is_empty() => if self.repos.is_empty()
                && !self.catalog.directory.is_empty()
            {
                empty_state(
                    t,
                    "Open a repository",
                    Some("Choose a repository at the top left to load its pull requests.".into()),
                    None,
                )
            } else if self.nothing_connected() {
                // In the middle of the window (`render_connect`).
                div()
            } else if self.repos.is_empty() {
                empty_state(
                    t,
                    "No repositories yet",
                    Some("Search your host for one, or open a repository that is on this computer.".into()),
                    Some(button("empty-settings", "Add a repository").primary().on_click(
                        cx.listener(|this, _: &ClickEvent, window, cx| this.open_settings(None, window, cx)),
                    )),
                )
            } else {
                empty_state(
                    t,
                    match self.only_local() {
                        Some(_) => "Nothing in flight yet",
                        None => "Nothing in flight",
                    },
                    Some(self.nothing_in_flight().into()),
                    [
                        button("empty-refresh", "Refresh")
                            .icon(Icon::Refresh)
                            .outlined()
                            .shortcut("refresh")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.refresh(cx))),
                        match self.offers.offers_hidden {
                            0 => button("empty-branches", "See all branches")
                                .icon(Icon::Branch)
                                .outlined()
                                .tooltip("Every branch, the hidden and old ones too, with Create PR on each")
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.set_view(super::filter::View::Branches, cx)
                                })),
                            n => button("empty-offers", format!("Show {}", super::offer::more(n)))
                                .icon(Icon::Plus)
                                .outlined()
                                .on_click(
                                    cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_all_offers(cx)),
                                ),
                        },
                    ],
                )
            }
            .into_any_element(),
            Load::Ready(_) if self.home.nothing_found() => self.nothing_block(t, cx).into_any_element(),
            Load::Ready(rows) => self.render_rows(t, rows, cx),
        }
    }

    /// The rows themselves. Only those in sight are drawn, each where `groups::Tops` says it starts: a
    /// heading is not as tall as a row.
    fn render_rows(&self, t: &Theme, rows: &Arc<Vec<Row>>, cx: &mut Context<Self>) -> AnyElement {
        let signed_out = murdock_core::artifact_files::problem().map(|p| self.signed_out_line(t, p, cx));
        let metas = self.repo_metas();
        let alone = self.nav.place.one().is_some();
        // As a page the list is as wide as the window, and a row stands in the middle of it.
        let row_w = self.home_w();
        let place_of = |repo: usize| {
            let meta = metas.get(repo);
            let name = meta.map_or("", |m| m.label.as_str());
            Place { name, picture: meta.and_then(|m| m.picture.as_ref()), alone }
        };
        let on_repo = RepoHandlers {
            cleanup: Arc::new(cx.listener(|this, repo: &usize, _, cx| this.cleanup_branch(*repo, cx))),
            pull_trunk: Arc::new(cx.listener(|this, repo: &usize, _, cx| {
                let trunk = this.repos.get(*repo).and_then(|r| r.branch.as_ref()).map(|st| st.trunk.clone());
                if let Some(trunk) = trunk {
                    this.stack_op(*repo, StackOp::PullTrunk(trunk), cx)
                }
            })),
            hop_back: Arc::new(cx.listener(|this, repo: &usize, _, cx| {
                let from = this.repos.get(*repo).and_then(|r| r.hop.as_ref()).map(|h| h.from.clone());
                this.stack_op(*repo, StackOp::HopBack(from.unwrap_or_default()), cx)
            })),
            clone: Arc::new(cx.listener(|this, repo: &usize, _, cx| this.clone_listed(*repo, cx))),
        };
        let on_offer = OfferHandlers {
            create: Arc::new(cx.listener(|this, ix: &usize, window, cx| this.take_offer(*ix, window, cx))),
            dismiss: Arc::new(cx.listener(|this, ix: &usize, _, cx| {
                if let Some((repo, info)) = this.home.branch_at(*ix) {
                    this.dismiss_offer(repo, info, cx)
                }
            })),
        };
        let on_branch = BranchHandlers {
            create: Arc::new(cx.listener(|this, ix: &usize, window, cx| this.take_branch(*ix, window, cx))),
        };
        let branches_view = self.home.list_filter.branches_view();
        let wanted = &self.home.list_filter.refine;
        let running_on = self.ops.branches();
        let merging = self.cards.merging();
        let open: Handler<usize> = Arc::new(cx.listener(|this, ix: &usize, _, cx| {
            this.home.cursor.set(*ix);
            this.open_row(*ix, cx);
        }));
        let point: Handler<usize> = Arc::new(cx.listener(|this, ix: &usize, _, cx| {
            if this.home.cursor.point(*ix) {
                this.prefetch_selected(cx);
                crate::frames::notify(cx);
            }
        }));
        let leave: Handler<()> = Arc::new(cx.listener(|this, _: &(), _, cx| {
            if this.home.cursor.leave() {
                crate::frames::notify(cx);
            }
        }));
        let on_ctx = self.on_context(cx);
        let more: Handler<()> = Arc::new(cx.listener(|this, _: &(), _, cx| this.show_more(cx)));
        let in_flight_more: Handler<usize> =
            Arc::new(cx.listener(|this, repo: &usize, _, cx| this.more_in_flight(*repo, cx)));
        let renaming = self.editing.rename.as_ref();
        let mark = self.home.marked_row();
        let menu_of = self.home.menu_of.as_ref().filter(|_| self.menu.is_up());
        let menu_of = menu_of.and_then(|key| self.home.row_of(key));
        let shown = self.related.drawn(cx);

        let pull_request = |ix: usize, repo: usize, members: &[BranchInfo], cx: &mut Context<Self>| {
            let root = &members[0];
            let links = self.repos.get(repo).and_then(|r| r.session.task_links(None));
            let local = self.repos.local_only(repo);
            let run = merging.iter().find(|m| m.is_on(repo, members));
            let mut look = Look::of(members, place_of(repo), row_w);
            look.fill = Fill::of(self.home.cursor, ix, mark, menu_of);
            look.links = links.as_ref();
            look.busy = running_on.iter().any(|(r, b)| *r == repo && members.iter().any(|m| &m.branch == b));
            look.merging = run.map(|m| m.so_far);
            look.failed = self.home.failed_in(repo, members);
            look.unsent = self.home.unsent_in(repo, members);
            look.numbered = root.pr.as_ref().map(|p| p.id).filter(|id| wanted.names(*id));
            look.renaming = members.iter().find_map(|m| renaming?.field_of(t, repo, &m.branch));
            look.end = branches_view.then(|| branch_controls(t, ix, root, &on_branch, local)).flatten();
            if root.offer && members.len() == 1 && !branches_view {
                let key = gpui::SharedString::from(format!("offer-{ix}-{}", root.branch));
                let held = self.turn_of(repo, &root.branch).is_some();
                look.answers = Some((key.clone(), offer_controls(ix, root, &on_offer, held, local, &key)));
            }
            let (open, point, raise) = (open.clone(), point.clone(), on_ctx.clone());
            let el = row(t, ix, look)
                .on_mouse_move(move |_, window, cx| point(&ix, window, cx))
                .on_click(move |_, window, cx| open(&ix, window, cx))
                .on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                    raise(&(MenuFor::ListRow(ix), ev.position), window, cx)
                });
            let el = self.related.owner(ix, el);
            if shown != Some(ix) {
                return el.into_any_element();
            }
            let merged = run.map(|r| r.merged.clone()).unwrap_or_default();
            let card = self.card_of(rows, ix, &merged, &metas);
            div().relative().child(el).child(self.row_card(t, ix, card, cx)).into_any_element()
        };

        let tops = Tops::of(rows);
        let scroll = &self.home.scroll;
        // The window is taller than the list in it, so nothing in sight is left out, on the first frame too.
        let seen = tops.seen(-f32::from(scroll.offset().y), self.reading.window_h);
        let mut drawn = Vec::with_capacity(seen.len());
        for ix in seen {
            let quiet = |el: Stateful<Div>| {
                let leave = leave.clone();
                el.on_mouse_move(move |_, w, cx| leave(&(), w, cx)).into_any_element()
            };
            let el = match &rows[ix] {
                Row::Head(of) => quiet(head(t, ix, of)),
                Row::Note(text) if super::filter::is_nothing(text) => {
                    let (says, elsewhere, filtered) = self.nothing();
                    let everywhere: Option<Handler<()>> = elsewhere.then(|| {
                        Arc::new(cx.listener(|this, _: &(), _, cx| this.pick_connection(None, cx))) as _
                    });
                    let reset: Option<Handler<()>> = filtered.then(|| {
                        Arc::new(cx.listener(|this, _: &(), _, cx| {
                            this.clear_filter(cx);
                        })) as _
                    });
                    quiet(super::filter::nothing_row(t, ix, says, everywhere, reset))
                }
                Row::Note(text) => quiet(note_row(t, ix, text)),
                Row::More => {
                    let more = more.clone();
                    quiet(more_row(ix, move |w, cx| more(&(), w, cx)))
                }
                Row::MoreInFlight { repo } => {
                    let (repo, page) = (*repo, in_flight_more.clone());
                    quiet(foot_row(
                        ix,
                        match alone {
                            true => format!("Show {IN_FLIGHT_ASKED} more"),
                            false => {
                                format!("Show {IN_FLIGHT_ASKED} more of {}", self.repos.repo_label(repo))
                            }
                        },
                        "Look at the next older branches; Branches lists every one".into(),
                        move |w, cx| page(&repo, w, cx),
                    ))
                }
                Row::Pending(_) => quiet(pending(t, ix, row_w, "list-repo-pending")),
                Row::Late { repo, says } => {
                    let look = super::row::LateLook { place: place_of(*repo), w: row_w };
                    quiet(self.late_row(t, ix, *repo, says, look, cx))
                }
                Row::Repo(repo) => quiet(match metas.get(*repo) {
                    Some(meta) => repo_row(t, ix, *repo, meta, &on_repo),
                    None => note_row(t, ix, ""),
                }),
                Row::Tag(tag) => {
                    let look = super::tags::Look {
                        place: place_of(tag.repo),
                        w: row_w,
                        fill: Fill::of(self.home.cursor, ix, mark, menu_of),
                        columns: self.home.list_filter.tag_columns,
                        numbered: tag.is_named(wanted),
                    };
                    let (open, point) = (open.clone(), point.clone());
                    super::tags::tag_row(t, ix, tag, look)
                        .on_mouse_move(move |_, w, cx| point(&ix, w, cx))
                        .on_click(move |_, window, cx| open(&ix, window, cx))
                        .into_any_element()
                }
                Row::All(all) => {
                    let fill = Fill::of(self.home.cursor, ix, mark, menu_of);
                    let (open, point) = (open.clone(), point.clone());
                    super::row::view_all(t, ix, all, fill)
                        .on_mouse_move(move |_, w, cx| point(&ix, w, cx))
                        .on_click(move |_, window, cx| open(&ix, window, cx))
                        .into_any_element()
                }
                Row::Branch { repo, info } => pull_request(ix, *repo, std::slice::from_ref(info), cx),
                Row::Stack { repo, members } => pull_request(ix, *repo, members, cx),
            };
            let seat = div().absolute().top(px(tops.top(ix))).left_0().right_0().flex().justify_center();
            drawn.push(seat.child(div().w(px(row_w)).flex_none().child(el)));
        }
        let end = tops.end();
        let list = crate::scroll::y(div().id("prs"))
            .track(scroll)
            .flex_1()
            .min_h_0()
            .child(div().relative().w_full().h(px(end)).children(drawn));
        // Past the last row, or beside the column, no row is under the pointer.
        let past = {
            let (scroll, leave) = (scroll.clone(), leave.clone());
            move |ev: &gpui::MouseMoveEvent, w: &mut Window, cx: &mut gpui::App| {
                let bounds = scroll.bounds();
                let rows_end = bounds.top() + scroll.offset().y + px(end);
                if ev.position.y > rows_end || (ev.position.x - bounds.center().x).abs() > px(row_w / 2.) {
                    leave(&(), w, cx)
                }
            }
        };
        let list = div()
            .id("prs-box")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(list)
            .on_mouse_move(past)
            .on_mouse_move(cx.listener(|this, _: &gpui::MouseMoveEvent, _, _| this.home.over = true))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                this.home.over = *over;
                if !over && this.home.cursor.leave() {
                    crate::frames::notify(cx);
                }
            }));
        div().flex().flex_col().flex_1().min_h_0().children(signed_out).child(list).into_any_element()
    }

    /// A connection's pictures cannot be uploaded. As wide as a lit row, with its words where a row's begin.
    fn signed_out_line(
        &self,
        t: &Theme,
        p: murdock_core::artifact_files::Problem,
        cx: &mut Context<Self>,
    ) -> Div {
        let how = self.home.how_to_sign_in.as_ref().filter(|(of, _)| *of == p.since);
        let detail = Some(p.detail).filter(|d| !d.is_empty());
        let words = div().id("signed-out").flex_1().min_w_0().child(select::read(p.says));
        let words = match &detail {
            Some(detail) => words.tip(detail.clone()),
            None => words,
        };
        let how_says = how.and_then(|(_, failed)| failed.as_ref().or(detail.as_ref())).map(|how| {
            let says = select::read_ticked(how.clone());
            div().pl(px(PLACE_PIC + 8.)).pb_1().text_color(t.text_muted).child(says)
        });
        let of = p.connection.clone();
        let later = button("sign-in-later", "Later")
            .small()
            .tooltip("Hide this until it is solved and comes back")
            .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                murdock_core::artifact_files::later(&of);
                crate::frames::notify(cx);
            }));
        let (of, since, open) = (p.connection, p.since, how.is_some());
        let sign_in = match detail {
            _ if p.signs_in => Some(button("sign-in", "Sign in").tooltip("Open the sign-in").on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| this.sign_in(of.clone(), since, cx)),
            )),
            Some(_) => Some(button("sign-in", "How to sign in").selected(open).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.home.how_to_sign_in = (!open).then_some((since, None));
                    crate::frames::notify(cx);
                },
            ))),
            None => None,
        };
        let mark = div().flex().flex_none().justify_center().w(px(PLACE_PIC)).child(dot(t.warning));
        let says = div().flex().items_center().gap_2().child(mark).child(words);
        let line = div()
            .flex()
            .flex_col()
            .gap_1()
            .px(px(ROW_PAD))
            .py_2()
            .rounded(px(FILL_ROUND))
            .border_1()
            .border_color(t.border)
            .typeset(t, Role::Small)
            .child(says.child(later).children(sign_in.map(|b| b.small().outlined())))
            .children(how_says);
        let seat = div().w(px(self.home_w())).flex_none().px(px(ROW_GUTTER)).child(line);
        div().flex().flex_none().justify_center().pt_3().child(seat)
    }

    /// Where the adapter cannot open its sign-in, its own words say why.
    fn sign_in(&mut self, connection: String, since: std::time::Instant, cx: &mut Context<Self>) {
        self.home.how_to_sign_in = None;
        let opens = cx.background_executor().off(move || murdock_core::artifact_files::sign_in(&connection));
        cx.spawn(async move |this, cx| {
            let Err(e) = opens.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.home.how_to_sign_in = Some((since, Some(format!("The sign-in did not open: {e:#}"))));
                crate::frames::notify(cx);
            });
        })
        .detach();
        crate::frames::notify(cx);
    }

    /// What the card of a row says. Worked out for the one shown alone.
    fn card_of(
        &self,
        rows: &[Row],
        ix: usize,
        merged: &[String],
        metas: &[RepoMeta],
    ) -> super::related::Card {
        let place = |repo: Option<usize>| {
            let meta = repo.and_then(|r| metas.get(r));
            meta.map(|m| (m.label.clone(), m.picture.clone())).unwrap_or_default()
        };
        let row = &rows[ix];
        let mut own = row.branches().to_vec();
        for m in own.iter_mut().filter(|m| merged.contains(&m.branch)) {
            m.state = BranchState::Merged;
        }
        let keys = super::related::keys_of(row.branches());
        let names = |m: &&BranchInfo| super::related::keys_of([*m]).iter().any(|k| keys.contains(k));
        // In flight, those a group does not show as well.
        let all = match self.home.rows() {
            Load::Ready(all) if self.home.list_filter.view == super::filter::View::InFlight => all,
            _ => rows,
        };
        let others = all.iter().filter(|r| r.repo() != row.repo());
        let lines = others.filter_map(|r| {
            let (repo, picture) = place(r.repo());
            let info = r.branches().iter().find(names)?.clone();
            Some(super::related::Line { repo, picture, at: r.repo()?, info })
        });
        let (repo, picture) = place(row.repo());
        super::related::Card { repo, picture, own, lines: lines.collect() }
    }

    fn row_card(
        &self,
        t: &Theme,
        ix: usize,
        card: super::related::Card,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use super::related::{self, Pick};
        let others: Vec<(usize, BranchInfo)> = card.lines.iter().map(|l| (l.at, l.info.clone())).collect();
        let open = cx.listener(move |this, pick: &Pick, _, cx| {
            this.related.shut(cx);
            let at = match pick {
                Pick::Own(m) => this.home.member_at(ix, *m),
                Pick::Line(n) => others.get(*n).cloned(),
            };
            if let Some((repo, info)) = at {
                this.open_info(repo, info, cx)
            }
            crate::frames::notify(cx);
        });
        let spot = related::Spot::with((self.reading.window_w - self.home_w()) / 2.);
        related::float(t, ix, &self.related, spot, card, std::rc::Rc::new(open))
    }

    fn repo_metas(&self) -> Vec<RepoMeta> {
        (0..self.repos.len())
            .map(|ix| self.repo_meta(ix, self.home.counts.get(ix).copied().unwrap_or(0)))
            .collect()
    }

    pub(super) fn repo_picture(&self, repo: usize) -> Option<Arc<std::path::Path>> {
        let name = self.repos.get(repo)?.session.repo.full_name().to_ascii_lowercase();
        self.who.repo_logos.get(&name).cloned()
    }

    fn repo_meta(&self, repo: usize, count: usize) -> RepoMeta {
        let r = self.repos.get(repo);
        let branch = r.and_then(|r| r.branch.clone());
        let cleanup = branch.as_ref().filter(|st| st.unfinished.is_none()).and_then(|st| {
            let pr = st.pr.as_ref().filter(|p| p.state == PrState::Merged)?;
            Some((
                format!("Switch to {}", st.trunk),
                format!(
                    "#{} merged: check out {}, pull it, and delete the local branch {}. Only this checkout \
                     changes; nothing on the host is touched",
                    pr.id, st.trunk, st.branch
                ),
            ))
        });
        let hop_from = r.and_then(|r| r.hop.as_ref()).map(|h| h.from.clone());
        RepoMeta {
            label: self.repos.repo_label(repo),
            picture: self.repo_picture(repo),
            branch,
            cleanup,
            hop_from,
            can_clone: r.is_some_and(|r| r.session.git.is_none() && !r.session.repo.is_local()),
            cloning: r
                .is_some_and(|r| self.catalog.cloning.as_ref().is_some_and(|c| c.same(&r.session.repo))),
            count,
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use murdock_core::forge::PullRequest;

    use super::super::ops::Stale;
    use super::*;
    use murdock_core::stack::{Action, Op, Submitted, pushed, trunk_ahead};

    use super::super::offer::Suggests;

    const ALL: Suggests = Suggests { branches: true, prs: true, worktrees: true };

    fn rows_of(
        loaded: Vec<(usize, Result<Vec<BranchInfo>, String>)>,
        trunks: &[(usize, BranchInfo)],
    ) -> Vec<Row> {
        rows_with(loaded, trunks, ALL)
    }

    #[test]
    fn only_the_row_of_the_menu_is_lit_while_it_is_up() {
        let mut cursor = list::Cursor::new();
        cursor.set(3);
        for ix in 0..6 {
            assert_eq!(Fill::of(cursor, ix, Some(1), Some(2)).lit(), ix == 2, "row {ix}");
            assert_eq!(Fill::of(cursor, ix, Some(1), None).lit(), ix == 1 || ix == 3, "row {ix}, no menu");
        }
    }

    #[test]
    fn untracking_a_stacks_row_takes_what_is_stacked_on_it() {
        let on = |b: &str, p: &str, pr| BranchInfo { stacked: p != "main", ..info(b, p, pr, "") };
        let (a, b, c, d) =
            (on("a", "main", None), on("b", "a", None), on("c", "b", None), on("d", "main", None));
        let all = [&a, &b, &c, &d];
        assert_eq!(murdock_core::stack::offers::untracked_with(&all, "a").unwrap(), ["b", "c"]);
        assert!(murdock_core::stack::offers::untracked_with(&all, "c").unwrap().is_empty());
        let open = on("c", "b", Some(7));
        assert_eq!(murdock_core::stack::offers::untracked_with(&[&a, &b, &open, &d], "a"), None);
    }

    pub(in crate::app) fn info(branch: &str, parent: &str, pr: Option<u64>, updated: &str) -> BranchInfo {
        BranchInfo {
            branch: branch.into(),
            parent: Some(parent.into()),
            title: branch.into(),
            subject: format!("{branch}: a commit"),
            updated: updated.into(),
            pr: pr.map(|id| PullRequest {
                id,
                title: branch.into(),
                author: "me".into(),
                source_branch: branch.into(),
                destination_branch: parent.into(),
                created_on: updated.into(),
                updated_on: updated.into(),
                ..murdock_core::forge::fake::plain()
            }),
            state: BranchState::Local { commits: 1 },
            destinations: Vec::new(),
            offer: false,
            worktree: None,
            behind: false,
            current: false,
            stacked: false,
            base: false,
            facts: Default::default(),
            lands_on: None,
            origin_only: Vec::new(),
        }
    }

    #[test]
    fn a_merged_branch_in_a_worktree_is_offered_and_leaves_when_declined() {
        let mut infos = four();
        let held = infos.iter_mut().find(|i| i.branch == "older").expect("built");
        held.state = BranchState::Merged;
        held.worktree = Some("/w/older".into());
        held.offer = true;
        let rows = rows_of(vec![(0, Ok(infos.clone()))], &[]);
        assert_eq!(listed(&rows), ["repo 0", "older", "mine", "theirs", "reviewed"]);

        infos.iter_mut().for_each(|i| i.offer = false);
        let rows = rows_of(vec![(0, Ok(infos))], &[]);
        assert_eq!(listed(&rows), ["repo 0", "mine", "theirs", "reviewed"]);
    }

    #[test]
    fn home_mixes_every_repository_newest_first() {
        let row =
            |repo, b: &str, when: &str| Row::Branch { repo, info: Box::new(info(b, "main", None, when)) };
        let mut offer = info("o", "main", None, "2026-01-01");
        offer.offer = true;
        let rows = vec![
            Row::Repo(0),
            row(0, "a", "2026-03-01"),
            row(0, "b", "2026-01-02"),
            Row::Repo(1),
            row(1, "x", "2026-02-01"),
            Row::Branch { repo: 1, info: Box::new(offer) },
            Row::Repo(2),
            Row::Note(ALL_CLEAR.into()),
            Row::Repo(3),
            Row::Note("could not read".into()),
        ];
        assert!(all_clear(&rows[6..8]));
        assert!(!all_clear(&rows[8..]), "a failed read is said");
        assert!(!all_clear(&rows[..2]));
        assert_eq!(listed(&mixed(rows)), ["o", "a", "x", "b", "note could not read"]);
    }

    #[test]
    fn one_suggestion_at_a_time_and_never_an_older_one() {
        let offer = |b: &str, when: &str, worktree: bool| {
            let mut i = info(b, "main", None, when);
            i.offer = true;
            if worktree {
                i.worktree = Some("/tmp/wt".into());
            }
            Row::Branch { repo: 0, info: Box::new(i) }
        };
        let rows = || {
            vec![
                offer("old", "2026-01-01", false),
                offer("new", "2026-03-01", false),
                offer("wt", "2026-04-01", true),
                Row::Branch { repo: 0, info: Box::new(info("work", "main", None, "2026-02-01")) },
            ]
        };
        use crate::app::Answered;
        let says = |answered: &Answered, all: bool| {
            let (shown, hidden) = suggested(rows(), |_, i| answered.leaves("a/b", i), all);
            (listed(&shown), hidden)
        };
        let mut answered = Answered::default();
        assert_eq!(says(&answered, false), (vec!["new".to_string(), "work".into()], 1));
        answered.take("a/b", "new", "2026-03-01");
        assert_eq!(says(&answered, false), (vec!["new".to_string(), "work".into()], 1));
        let without_new: Vec<Row> = rows().into_iter().filter(|r| r.branches()[0].branch != "new").collect();
        let (shown, hidden) = suggested(without_new, |_, i| answered.leaves("a/b", i), false);
        assert_eq!((listed(&shown), hidden), (vec!["work".to_string()], 1));
        answered.take("a/b", "later", "2026-05-01");
        assert_eq!(says(&answered, false), (vec!["new".to_string(), "work".into()], 1));
        assert_eq!(says(&answered, true), (vec!["old".to_string(), "new".into(), "work".into()], 0));
        assert!(!answered.leaves("a/c", &rows()[1].branches()[0]));
    }

    fn listed(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|r| match r {
                Row::Branch { info, .. } => info.branch.clone(),
                Row::Tag(tag) => tag.name.clone(),
                Row::Stack { members, .. } => {
                    members.iter().map(|i| i.branch.as_str()).collect::<Vec<_>>().join("+")
                }
                Row::Repo(ix) => format!("repo {ix}"),
                Row::Note(text) => format!("note {text}"),
                Row::Head(head) => head.says().into(),
                Row::All(all) => all.says(),
                Row::Pending(_) => "pending".into(),
                Row::More => "more".into(),
                Row::MoreInFlight { repo } => format!("more of {repo}"),
                Row::Late { repo, .. } => format!("late {repo}"),
            })
            .collect()
    }

    fn four() -> Vec<BranchInfo> {
        vec![
            info("theirs", "test", Some(2), "2026-01-03"),
            info("mine", "main", None, "2026-01-04"),
            info("older", "main", None, "2026-01-01"),
            info("reviewed", "test", Some(1), "2026-01-02"),
        ]
    }

    #[test]
    fn one_list_holds_everything_newest_first() {
        let rows = rows_of(vec![(0, Ok(four()))], &[]);
        assert_eq!(listed(&rows), ["repo 0", "mine", "theirs", "reviewed", "older"]);
    }

    #[test]
    fn without_branches_only_pull_requests_are_listed() {
        let mut infos = four();
        infos.push(info("on top", "theirs", None, "2026-01-05"));
        for i in infos.iter_mut().filter(|i| i.branch == "mine" || i.branch == "on top") {
            i.state = BranchState::Branch { commits: 1 };
            i.offer = true;
        }
        let rows = rows_with(vec![(0, Ok(infos))], &[], Suggests { branches: false, ..ALL });
        assert_eq!(listed(&rows).len(), 4, "{:?}", listed(&rows));
        assert!(rows.iter().any(|r| r.branches().len() == 2));
        assert!(rows.iter().any(|r| r.branches().iter().any(|i| i.branch == "older")), "a local one stays");
        assert!(rows.iter().all(|r| r.branches().iter().all(|i| i.branch != "mine")));
    }

    #[test]
    fn an_offer_leads_its_repository_and_leaves_it_when_dismissed() {
        let mut infos = four();
        let older = infos.iter_mut().find(|i| i.branch == "older").expect("built");
        older.state = BranchState::Branch { commits: 2 };
        older.offer = true;
        let rows = rows_of(vec![(0, Ok(infos.clone()))], &[]);
        assert_eq!(listed(&rows), ["repo 0", "older", "mine", "theirs", "reviewed"]);

        infos.iter_mut().for_each(|i| i.offer = false);
        let rows = rows_of(vec![(0, Ok(infos.clone()))], &[]);
        assert_eq!(listed(&rows), ["repo 0", "mine", "theirs", "reviewed"]);

        infos.iter_mut().find(|i| i.branch == "older").expect("built").current = true;
        let rows = rows_of(vec![(0, Ok(infos))], &[]);
        assert_eq!(listed(&rows), ["repo 0", "mine", "theirs", "reviewed"], "a worktree is not a reason");
    }

    #[test]
    fn a_plain_branch_inside_a_stack_is_not_dropped() {
        let mut root = info("root", "main", None, "2026-01-06");
        root.state = BranchState::Branch { commits: 1 };
        let mut child = info("child", "root", None, "2026-01-07");
        child.parent = Some("root".into());
        let rows = rows_of(vec![(0, Ok(vec![root, child]))], &[]);
        assert_eq!(listed(&rows), ["repo 0", "root+child"]);
    }

    #[test]
    fn trunks_unpushed_commits_are_a_row_of_the_one_list_and_in_no_pull_request() {
        let status = BranchStatus {
            branch: "main".into(),
            trunk: "main".into(),
            trunk_behind: 0,
            trunk_unpushed: vec!["newest".into(), "oldest".into()],
            no_origin: false,
            dirty: 0,
            unfinished: None,
            pr: None,
            merged_away: Vec::new(),
            keeps: None,
        };
        let trunks = vec![(0, trunk_ahead(&status).expect("ahead of origin"))];
        let rows = rows_of(vec![(0, Ok(four()))], &trunks);
        assert_eq!(listed(&rows), ["repo 0", "main", "mine", "theirs", "reviewed", "older"]);
        let trunk = rows.iter().filter_map(|r| match r {
            Row::Branch { info, .. } if info.branch == "main" => Some(info),
            _ => None,
        });
        for i in trunk {
            assert!(i.pr.is_none());
            assert_eq!(i.state.action(), Some(Action::Push));
            assert!(matches!(i.op(), Some(Op::PushTrunk { .. })), "{:?}", i.op());
        }
    }

    /// The hover of a rewritten branch reads as a sentence, whatever its parent did meanwhile.
    #[test]
    fn a_rewritten_branch_says_what_a_push_does() {
        let says = |outdated, conflicts| {
            let mut i = info("mine", "main", Some(7), "2026-01-05");
            i.pr.as_mut().unwrap().author_is_me = true;
            (i.facts.unpushed, i.facts.rewrites, i.facts.ahead) = (true, true, 1);
            (i.facts.outdated, i.facts.conflicts, i.facts.host_only) = (outdated, conflicts, false);
            murdock_core::stack::restate(&mut i);
            row_says(&i)
        };
        let what = "Rewritten here. Force push replaces the version on origin.";
        assert_eq!(says(false, false), what);
        assert_eq!(says(true, false), format!("{what} main has new commits."));
        assert_eq!(says(true, true), format!("{what} This branch conflicts with main."));
    }

    fn submitted(branch: &str, id: u64) -> Submitted {
        let pr = info(branch, "main", Some(id), "2026-01-05").pr.expect("built with a pr");
        Submitted::Created(murdock_core::stack::Opened { pr, unasked: Vec::new() })
    }

    #[test]
    fn a_push_kills_the_local_pull_requests_tab_and_empties_the_open_ones() {
        let open = vec![
            DetailKey::Draft { repo: 0, branch: "bottom".into() },
            DetailKey::Pr { repo: 0, id: 7 },
            DetailKey::Commit { repo: 0, sha: "abc".into() },
        ];
        let pushed = [submitted("bottom", 9), submitted("top", 7)];
        let stale = crate::app::ops::push_leaves(0, &pushed, &open);
        assert_eq!(stale.dead, [open[0].clone()], "the draft's key names nothing now");
        assert_eq!(stale.emptied, [open[1].clone()], "the open PR holds commits the host replaced");
    }

    #[test]
    fn a_push_leaves_alone_what_it_did_not_touch() {
        let open = vec![
            DetailKey::Draft { repo: 0, branch: "elsewhere".into() },
            DetailKey::Pr { repo: 0, id: 3 },
            DetailKey::Draft { repo: 1, branch: "bottom".into() },
            DetailKey::Pr { repo: 1, id: 7 },
        ];
        let pushed = [submitted("bottom", 7)];
        assert_eq!(crate::app::ops::push_leaves(0, &pushed, &open), Stale::default());
        assert_eq!(
            crate::app::ops::push_leaves(0, &[], &open),
            Stale::default(),
            "a push of nothing stales nothing"
        );
    }

    #[test]
    fn a_pushed_row_reads_as_open_at_once() {
        let mut infos = vec![info("solo", "main", None, "2026-01-01")];
        assert_eq!(infos[0].state.action(), Some(Action::Submit));

        pushed(&mut infos[0], submitted("solo", 11).pr().unwrap());

        let rows = rows_of(vec![(0, Ok(infos.clone()))], &[]);
        assert_eq!(listed(&rows), ["repo 0", "solo"]);
        assert_eq!(infos[0].state.pill(), "open · waiting for review");
        assert_eq!(infos[0].state.action(), None, "and carries no Push");
    }

    #[test]
    fn a_stack_is_one_row_whatever_its_branches_are() {
        let infos =
            vec![info("bottom", "main", Some(7), "2026-01-01"), info("top", "bottom", None, "2026-01-02")];
        let rows = rows_of(vec![(0, Ok(infos))], &[]);
        assert_eq!(listed(&rows), ["repo 0", "bottom+top"], "the draft on top is not a row of its own");
    }
}

#[cfg(test)]
mod home_retention_tests {
    use super::{HomeRepos, none_open};

    #[test]
    fn an_empty_list_claims_only_what_was_read() {
        assert_eq!(
            none_open(&["api", "web"], true, None, false),
            "No pull request is open in these 2 repositories. New ones show up here, yours and your teammates’."
        );
        assert!(none_open(&["api"], true, None, true).starts_with("No pull request is open in api."));
        assert!(!none_open(&["api", "web"], false, None, false).contains("No pull request"));
        assert!(none_open(&["api"], true, Some("api".into()), true).starts_with("Commit on a branch in api"));
    }
    use murdock_core::config::RepoRef;

    #[test]
    fn retains_finished_work_but_not_repositories_that_started_empty() {
        let repo = RepoRef::local(std::path::Path::new("/work/one/.git"));
        let other = RepoRef::local(std::path::Path::new("/work/two/.git"));
        let mut home = HomeRepos::default();
        assert!(!home.include(&repo, 0));
        assert!(home.include(&repo, 1));
        assert!(home.include(&repo, 0));
        assert!(!home.include(&other, 0));
        assert!(home.include(&other, 2));
        assert!(home.include(&repo, 0));
        assert!(!HomeRepos::default().include(&repo, 0));
    }
}

/// Where the rows start under the window's top, about: the strip and the tabs.
const LIST_FROM: f32 = 92.;

impl super::state::Home {
    /// Other rows than before. The cursor stays with its row, else with its neighbour (`list::kept`), and on the
    /// first where nobody has moved it.
    pub(super) fn show(&mut self, rows: Option<Load<Arc<Vec<Row>>>>) {
        let before = match self.shown() {
            Load::Ready(rows) => Some(rows.clone()),
            _ => None,
        };
        let (at, marked) = (self.cursor.resting(), self.marked_row());
        self.list_filter.set_rows(rows);
        let Load::Ready(now) = self.shown() else { return };
        let some = Row::opens;
        let first = now.iter().position(some).unwrap_or(0);
        let started = self.cursor.untouched()
            && marked != Some(at)
            && before.as_ref().is_none_or(|b| b.iter().position(some).is_none_or(|f| at <= f));
        let to = before.and_then(|b| list::kept(at, b.len(), |ix| super::groups::same_row(&b, ix, now)));
        let after = now.iter().skip(at).position(some).map(|n| at + n);
        let near = after.or_else(|| now.iter().rposition(some)).unwrap_or(0);
        match to {
            _ if started => self.cursor.set(first),
            Some(to) => self.cursor.follow(to),
            None => self.cursor.set(near),
        }
        if !self.selectable(self.cursor.resting()) {
            self.cursor.set(near);
        }
    }

    /// The row of the page that was in front last.
    pub(super) fn marked_row(&self) -> Option<usize> {
        self.row_of(self.mark.as_ref()?)
    }

    fn row_of(&self, key: &DetailKey) -> Option<usize> {
        let Load::Ready(rows) = self.shown() else { return None };
        let repo = key.repo();
        rows.iter().position(|r| match (r, key) {
            (Row::Tag(tag), DetailKey::Tag { name, .. }) => tag.repo == repo && tag.name == *name,
            _ => r.repo() == Some(repo) && r.branches().iter().any(|i| DetailKey::of_info(repo, i) == *key),
        })
    }

    /// How much of the list is seen at once.
    fn seen(&self, room: f32) -> f32 {
        let h = f32::from(self.scroll.bounds().size.height);
        if h > 0. { h } else { room - LIST_FROM }
    }

    /// Scrolls no further than it takes to see the row whole.
    /// `room`: the window's height, for a list that was never drawn.
    pub(super) fn bring(&self, ix: usize, room: f32) {
        let Load::Ready(rows) = self.shown() else { return };
        let at = self.scroll.offset();
        let down = Tops::of(rows).bring(rows, ix, -f32::from(at.y), self.seen(room));
        self.scroll.set_offset(gpui::point(at.x, px(-down)));
    }

    pub(super) fn view_all_at(&self, ix: usize) -> Option<murdock_core::stack::Turn> {
        let Load::Ready(rows) = self.shown() else { return None };
        match rows.get(ix)? {
            Row::All(all) => Some(all.turn),
            _ => None,
        }
    }

    pub(super) fn tag_at(&self, ix: usize) -> Option<(usize, String)> {
        let Load::Ready(rows) = self.shown() else { return None };
        match rows.get(ix)? {
            Row::Tag(tag) => Some((tag.repo, tag.name.clone())),
            _ => None,
        }
    }

    pub(super) fn member_at(&self, ix: usize, m: usize) -> Option<(usize, BranchInfo)> {
        let Load::Ready(rows) = self.shown() else { return None };
        let row = rows.get(ix)?;
        Some((row.repo()?, row.branches().get(m)?.clone()))
    }

    pub(super) fn branch_at(&self, ix: usize) -> Option<(usize, BranchInfo)> {
        let Load::Ready(rows) = self.shown() else { return None };
        match rows.get(ix) {
            Some(row) => Some((row.repo()?, row.target()?.clone())),
            None => None,
        }
    }

    /// What the list shows now of the branch or pull request that `key` is of.
    pub(super) fn info_by(&self, key: &DetailKey) -> Option<BranchInfo> {
        let Load::Ready(rows) = self.shown() else { return None };
        let mut infos = infos_of(rows, key.repo()).into_iter();
        infos.find(|i| DetailKey::of_info(key.repo(), i) == *key).cloned()
    }

    pub(super) fn selectable(&self, ix: usize) -> bool {
        matches!(self.shown(), Load::Ready(rows) if rows.get(ix).is_some_and(Row::opens))
    }
}
