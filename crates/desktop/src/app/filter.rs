use super::{
    Handler, Load, Main,
    coming::Coming,
    groups::{Alone, Placed, alone, grouped, newest_first, same_row},
    home::PANE_PAD,
    list::Row,
    menu::MenuFor,
};
use crate::off::Off;
use crate::rule::Ruled as _;
use crate::typo::{Role, Size, Typeset};
use crate::{
    field::{InputEvent, TextField},
    icon::Icon,
    session::Session,
    theme::{BRANCH_ROW_H, Theme, list_pane::ListPane},
    ui::{SMALL_PAD, Tips, button, meta_clipped, search_field},
};
use gpui::prelude::*;
use gpui::{
    App, ClickEvent, Context, Div, Entity, FontWeight, SharedString, Stateful, Subscription, Task, Window,
    div, px,
};
use murdock_core::{
    forge::PullRequest,
    stack::{BranchInfo, Turn},
};
use std::{sync::Arc, time::Duration};

use murdock_core::forge::filter::{Filter, Status, Who};

/// The list's search field at its narrowest.
const SEARCH_MIN: f32 = 90.;
/// A list this wide holds its tabs, the branches' button and both filters with their counts.
const COUNTS_FIT: f32 = 400.;
use murdock_core::stack::of_pull_request;

use super::menu::MenuAct;
pub(super) const PAGE: usize = 50;
const TYPING_PAUSE: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum View {
    InFlight,
    Open,
    Draft,
    Merged,
    Declined,
    Closed,
    All,
    Branches,
    Tags,
}

impl View {
    const TABS: [View; 2] = [View::InFlight, View::Merged];
    const MORE: [View; 5] = [View::Open, View::Draft, View::Declined, View::Branches, View::Tags];

    fn nothing(self) -> &'static str {
        match self {
            View::InFlight => "Nothing in flight",
            View::Open => "Nothing open",
            View::Draft => "No drafts",
            View::Merged => "Nothing merged",
            View::Declined => "Nothing declined",
            View::Closed => "Nothing closed",
            View::All => "No pull requests",
            View::Branches => "No branches",
            View::Tags => "No tags",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            View::InFlight => "In flight",
            View::Open => "Open",
            View::Draft => "Draft",
            View::Merged => "Merged",
            View::Declined => "Declined",
            View::Closed => "Closed",
            View::All => "All",
            View::Branches => "Branches",
            View::Tags => "Tags",
        }
    }

    fn says(self) -> &'static str {
        match self {
            View::InFlight => "Your branches and pull requests, and your teammates' open ones",
            View::Open => "Every open pull request on the host, drafts aside",
            View::Draft => "Pull requests still marked draft",
            View::Merged => "Pull requests that have landed",
            View::Declined => "Pull requests closed without merging",
            View::Closed => "Pull requests merged or declined",
            View::All => "Every pull request, whatever its state",
            View::Branches => {
                "Every branch, here and on origin, hidden and old ones too; read from git, offline"
            }
            View::Tags => "Every tag, the newest first, with the pull request its commit came in with",
        }
    }

    fn states(self) -> Option<&'static [Status]> {
        match self {
            View::InFlight | View::Branches | View::Tags => None,
            View::Open | View::Draft => Some(&[Status::Open]),
            View::Merged => Some(&[Status::Merged]),
            View::Declined => Some(&[Status::Declined]),
            View::Closed => Some(&[Status::Merged, Status::Declined]),
            View::All => Some(&[]),
        }
    }

    fn draft(self) -> Option<bool> {
        match self {
            View::Open => Some(false),
            View::Draft => Some(true),
            _ => None,
        }
    }

    fn of_filter(f: &Filter) -> View {
        if f.draft == Some(true) && f.states == [Status::Open] {
            return View::Draft;
        }
        View::of_states(&f.states)
    }

    fn of_states(states: &[Status]) -> View {
        match states {
            [Status::Open] => View::Open,
            [Status::Merged] => View::Merged,
            [Status::Declined] => View::Declined,
            [Status::Merged, Status::Declined] => View::Closed,
            _ => View::All,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Reach {
    #[default]
    All,
    Local,
    Remote,
}

impl Reach {
    fn holds(self, info: &BranchInfo) -> bool {
        match self {
            Reach::All => true,
            Reach::Local => info.facts.local,
            Reach::Remote => !info.facts.local,
        }
    }
}

pub(super) type BranchesRead = (usize, Result<Vec<BranchInfo>, String>);

pub(super) struct ListFilter {
    pub(super) view: View,
    pub(super) refine: Filter,
    pub(super) reach: Reach,
    /// The group of In flight that is shown alone.
    pub(super) alone: Option<Alone>,
    pub(super) input: Entity<TextField>,
    _events: Subscription,
    /// The search stands open where it is hidden until wanted: somebody is in it, or it holds words. Settled
    /// once per frame.
    pub(super) search_open: bool,
    /// The keyboard is in it, as the window says it this frame.
    pub(super) search_held: bool,
    limit: usize,
    /// As read: what is shown is `drawn`, these drawn again each time (`Main::draw_host_rows`).
    rows: Option<Load<Arc<Vec<Row>>>>,
    pub(super) drawn: Option<Load<Arc<Vec<Row>>>>,
    pub(super) task: Option<Task<()>>,
    /// `task` is on its way.
    pub(super) reading: bool,
    /// Not all of what `task` asked for came.
    pub(super) failed: bool,
    pub(super) typing: Option<Task<()>>,
    branches: Option<Vec<BranchesRead>>,
    pub(super) tags: Option<Vec<super::tags::TagsRead>>,
    pub(super) tag_columns: super::tags::Columns,
    seen: Vec<(String, Arc<Vec<Row>>)>,
}

const VIEWS_SEEN: usize = 12;
/// How many people More names.
const PEOPLE_NAMED: usize = 6;
const FILTERS_ALL: &str = "Filter by title, branch or #";
const FINDS_PEOPLE: &str = "Filter by title, author or #";
const FINDS_TAGS: &str = "Filter by tag, title or #";
/// The search in the row of tabs.
const SEARCH_W: f32 = 200.;

impl ListFilter {
    fn asks_nothing(&mut self) {
        (self.task, self.reading, self.failed) = (None, false, false);
    }

    /// What `task` asked for has landed, `whole` or not.
    pub(super) fn came(&mut self, whole: bool) {
        (self.reading, self.failed) = (false, !whole);
    }

    pub(super) fn new(window: &mut Window, cx: &mut Context<Main>) -> Self {
        let input = cx.new(|cx| TextField::new(FILTERS_ALL, cx).single_line().bare().submit_on_enter());
        let events = cx.subscribe_in(&input, window, |this, input, ev: &InputEvent, window, cx| match ev {
            InputEvent::Changed => {
                let text = input.read(cx).text(cx).to_string();
                this.type_words(&text, cx);
            }
            InputEvent::Submit => {
                let text = input.read(cx).text(cx).to_string();
                this.take_typed(&text, window, cx);
            }
            InputEvent::Cancel => {
                this.leave_search(window, cx);
            }
            InputEvent::Complete(_) => {}
        });
        Self {
            view: View::InFlight,
            refine: Filter::default(),
            reach: Reach::default(),
            alone: None,
            input,
            _events: events,
            search_open: false,
            search_held: false,
            limit: PAGE,
            rows: None,
            drawn: None,
            task: None,
            reading: false,
            failed: false,
            typing: None,
            branches: None,
            tags: None,
            tag_columns: Default::default(),
            seen: Vec::new(),
        }
    }

    pub(super) fn set_rows(&mut self, rows: Option<Load<Arc<Vec<Row>>>>) {
        (self.rows, self.drawn) = (rows, None);
    }

    /// What was read of the repositories that were open: a view of these asks again.
    pub(super) fn forget_reads(&mut self) {
        self.set_rows(None);
        self.seen.clear();
        (self.task, self.typing) = (None, None);
        (self.branches, self.tags) = (None, None);
    }

    pub(super) fn query(&self) -> Option<Filter> {
        let states = self.view.states()?;
        let mut f = self.refine.clone();
        // Of two states together that no view is of, All keeps what was typed.
        if self.view != View::All {
            f.set_states(states);
        }
        f.draft = self.view.draft().or(f.draft);
        Some(f)
    }

    /// In flight is in groups, and a search of it is not: what was looked for may be in any.
    pub(super) fn groups(&self) -> bool {
        self.view == View::InFlight && self.refine.words.is_empty() && self.alone.is_none()
    }

    pub(super) fn host_view(&self) -> bool {
        self.view.states().is_some()
    }

    /// What git alone is read for: every branch, or the tags.
    pub(super) fn branches_view(&self) -> bool {
        matches!(self.view, View::Branches | View::Tags)
    }

    pub(super) fn tags_view(&self) -> bool {
        self.view == View::Tags
    }
}

fn not_mine_filter(f: &mut Filter) {
    f.not_author = Some(Who::Me);
    f.not_reviewer = Some(Who::Me);
}

fn press_mine(f: &Filter) -> Filter {
    let (mine, not_mine) = (f.author == Some(Who::Me), f.not_author == Some(Who::Me));
    let mut f = Filter { author: None, not_author: None, not_reviewer: None, ..f.clone() };
    if !not_mine {
        f.reviewer = f.reviewer.filter(|r| *r != Who::Me);
        f.waits_on = f.waits_on.filter(|w| *w != Who::Me);
        if mine { not_mine_filter(&mut f) } else { f.author = Some(Who::Me) }
    }
    f
}

/// What narrows the list and no tab or button says, each with the filter that is left without it.
fn chips(refine: &Filter, is_alone: bool) -> Vec<(String, Filter)> {
    let mut chips = Vec::new();
    let mut chip = |says: String, edit: fn(&mut Filter)| {
        let mut without = refine.clone();
        edit(&mut without);
        chips.push((says, without));
    };
    let me = Some(Who::Me);
    let name = |w: &Who| match w {
        Who::Me => "you".to_string(),
        Who::Named(n) => n.clone(),
    };
    if !refine.states.is_empty() {
        let states: Vec<&str> = refine.states.iter().map(|s| s.word()).collect();
        let mut says = states.join(" or ");
        says[..1].make_ascii_uppercase();
        chip(says, |f| f.states.clear());
    }
    if let Some(draft) = refine.draft {
        chip(if draft { "Drafts" } else { "No drafts" }.into(), |f| f.draft = None);
    }
    // Over a group alone no buttons say these.
    let not_mine = refine.not_author == me && refine.not_reviewer == me;
    if is_alone && not_mine {
        chip("Not mine".into(), |f| (f.not_author, f.not_reviewer) = (None, None));
    }
    match &refine.author {
        Some(Who::Me) if is_alone => chip("Mine".into(), |f| f.author = None),
        Some(Who::Named(n)) => chip(format!("By {n}"), |f| f.author = None),
        _ => {}
    }
    if let Some(w) = refine.not_author.as_ref().filter(|_| !not_mine) {
        chip(format!("Not by {}", name(w)), |f| f.not_author = None);
    }
    if let Some(w) = &refine.reviewer {
        chip(format!("Reviewer {}", name(w)), |f| f.reviewer = None);
    }
    if let Some(w) = refine.not_reviewer.as_ref().filter(|_| !not_mine) {
        chip(format!("Reviewer not {}", name(w)), |f| f.not_reviewer = None);
    }
    match &refine.waits_on {
        Some(Who::Me) if is_alone => chip("To review".into(), |f| f.waits_on = None),
        Some(Who::Named(n)) => chip(format!("Waits on {n}"), |f| f.waits_on = None),
        _ => {}
    }
    if let Some(w) = &refine.not_waits_on {
        chip(format!("Does not wait on {}", name(w)), |f| f.not_waits_on = None);
    }
    if let Some(b) = &refine.base {
        chip(format!("Into {b}"), |f| f.base = None);
    }
    if let Some(h) = &refine.head {
        chip(format!("From {h}"), |f| f.head = None);
    }
    chips
}

fn press_to_review(f: &Filter) -> Filter {
    if f.waits_on == Some(Who::Me) {
        return Filter { waits_on: None, ..f.clone() };
    }
    let author = f.author.clone().filter(|a| *a != Who::Me);
    Filter { author, waits_on: Some(Who::Me), not_author: None, not_reviewer: None, ..f.clone() }
}

pub(super) fn info_matches(f: &Filter, info: &BranchInfo) -> bool {
    if let Some(pr) = &info.pr {
        let mut f = f.clone();
        f.states.clear();
        return f.matches(pr);
    }
    // Whose it is, and who is asked, is not known either.
    if info.pr_not_known() && f.author.is_some() {
        return false;
    }
    let words_ok = f.words_fit(None, &[&info.title, &info.branch]);
    f.author.as_ref().is_none_or(|a| *a == Who::Me)
        && f.not_author.as_ref() != Some(&Who::Me)
        && f.reviewer.is_none()
        && f.waits_on.is_none()
        && f.draft != Some(true)
        && f.base.as_ref().is_none_or(|b| info.parent.as_ref() == Some(b))
        && f.head.as_ref().is_none_or(|h| *h == info.branch)
        && words_ok
}

fn count_in(rows: &[Row], f: &Filter) -> usize {
    rows.iter().flat_map(Row::branches).filter(|info| info_matches(f, info)).count()
}

/// A stack with the pull request that was looked for by its number, as a row for each of it that is found.
fn numbered(row: &Row, f: &Filter) -> Option<Vec<Row>> {
    let Row::Stack { repo, members } = row else { return None };
    let found = || members.iter().filter(|m| info_matches(f, m));
    let named = found().any(|m| m.pr.as_ref().is_some_and(|p| f.names(p.id)));
    named.then(|| found().map(|m| Row::Branch { repo: *repo, info: Box::new(m.clone()) }).collect())
}

/// In each repository's rows, or in the list that has them all in one, those looked for by number come first.
fn numbered_first(rows: Vec<Row>, f: &Filter) -> Vec<Row> {
    let mut under = 0;
    let mut keyed: Vec<_> = rows
        .into_iter()
        .map(|row| {
            let heads = matches!(row, Row::Repo(_));
            under += usize::from(heads);
            let named = row.branches().iter().filter_map(|m| m.pr.as_ref()).any(|p| f.names(p.id));
            ((under, !heads, !named), row)
        })
        .collect();
    keyed.sort_by_key(|(at, _)| *at);
    keyed.into_iter().map(|(_, row)| row).collect()
}

pub(super) fn narrow(rows: &[Row], f: &Filter) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    let rows = rows.iter().flat_map(|row| numbered(row, f).unwrap_or_else(|| vec![row.clone()]));
    for row in rows {
        let keep = match &row {
            Row::Repo(_) => {
                if out.last().is_some_and(|r| matches!(r, Row::Repo(_))) {
                    out.push(Row::Note(NOTHING.into()));
                }
                true
            }
            Row::Branch { info, .. } => info_matches(f, info),
            Row::Stack { members, .. } => members.iter().any(|m| info_matches(f, m)),
            Row::Note(_) | Row::Head(_) | Row::All(_) | Row::Tag(_) => false,
            // It has no words to be found by.
            Row::Late { .. } => f.words.is_empty(),
            Row::Pending(_) | Row::More | Row::MoreInFlight { .. } => true,
        };
        if keep {
            out.push(row);
        }
    }
    if out.last().is_some_and(|r| matches!(r, Row::Repo(_))) {
        out.push(Row::Note(NOTHING.into()));
    }
    if out.is_empty() {
        out.push(Row::Note(NOTHING.into()));
    }
    out
}

/// What In flight lists of all its `rows`: in groups, or one of them `only`, and what is searched for in no group.
/// With it how many rows that one has.
pub(super) fn in_flight(
    rows: &[Row],
    f: &Filter,
    only: Option<Turn>,
    placed: &mut Placed,
    coming: &Coming,
    (whole, written): (bool, Option<(usize, &str)>),
) -> (Vec<Row>, usize) {
    let kept = |rows: &[Row], f: &Filter| if f.is_empty() { rows.to_vec() } else { narrow(rows, f) };
    let Some(turn) = only else {
        let kept = kept(rows, f);
        let listed = match f.words.is_empty() {
            true => grouped(&kept, placed, coming, whole, written),
            false => numbered_first(newest_first(kept), f),
        };
        return (listed, 0);
    };
    // The whole rows have a group. What a search finds of one may be in another.
    let words = Filter { words: f.words.clone(), ..Filter::default() };
    let (group, count) = alone(&kept(rows, &Filter { words: Vec::new(), ..f.clone() }), turn, placed, coming);
    let listed = match words.is_empty() {
        false => numbered_first(newest_first(narrow(&group, &words)), &words),
        // What could not be read says so, and what is still being read is not missing.
        true if !group.is_empty() || rows.is_empty() => group,
        true => vec![Row::Note(NOTHING.into())],
    };
    (listed, count)
}

const NOTHING: &str = "No pull requests match";
const NO_BRANCHES: &str = "No branches match";

pub(super) fn is_nothing(note: &str) -> bool {
    [NOTHING, NO_BRANCHES, super::tags::NOTHING].contains(&note)
}

/// Every narrowing that hides what the list would have, in one line.
pub(super) fn nothing_says(view: View, f: &Filter, place: Option<&str>) -> String {
    let mut says = view.nothing().to_string();
    if !f.states.is_empty() {
        let states: Vec<&str> = f.states.iter().map(|s| s.word()).collect();
        says.push_str(&format!(" {}", states.join(" or ")));
    }
    if f.draft == Some(true) {
        says.push_str(" in draft");
    }
    match &f.author {
        Some(Who::Me) => says.push_str(" by you"),
        Some(Who::Named(n)) => says.push_str(&format!(" by {n}")),
        None => {}
    }
    match &f.reviewer {
        Some(Who::Me) => says.push_str(" with you as reviewer"),
        Some(Who::Named(n)) => says.push_str(&format!(" reviewed by {n}")),
        None => {}
    }
    match &f.waits_on {
        Some(Who::Me) => says.push_str(" waiting on your review"),
        Some(Who::Named(n)) => says.push_str(&format!(" waiting on {n}")),
        None => {}
    }
    if let Some(h) = &f.head {
        says.push_str(&format!(" from {h}"));
    }
    if let Some(b) = &f.base {
        says.push_str(&format!(" into {b}"));
    }
    if let Some(place) = place {
        says.push_str(&format!(" in {place}"));
    }
    let mut not = Vec::new();
    if f.draft == Some(false) {
        not.push("drafts".to_string());
    }
    for (whose, w) in [("", &f.not_author), (" reviews", &f.not_reviewer)] {
        not.extend(w.as_ref().map(|w| match w {
            Who::Me if whose.is_empty() => "yours".to_string(),
            Who::Me => format!("your{whose}"),
            Who::Named(n) => format!("{n}'s{whose}"),
        }));
    }
    not.extend(f.not_waits_on.as_ref().map(|w| match w {
        Who::Me => "what waits on you".to_string(),
        Who::Named(n) => format!("what waits on {n}"),
    }));
    if !not.is_empty() {
        says.push_str(&format!(" but {}", not.join(" and ")));
    }
    if !f.words.is_empty() {
        says.push_str(&format!(" matches “{}”", f.words.join(" ")));
    }
    says.push('.');
    says
}

pub(super) fn branch_rows(
    read: &[BranchesRead],
    in_flight: impl Fn(usize, &str) -> Option<BranchInfo>,
    f: &Filter,
    reach: Reach,
) -> Vec<Row> {
    let mut rows = Vec::new();
    for (repo, found) in read {
        let repo = *repo;
        rows.push(Row::Repo(repo));
        let infos = match found {
            Err(e) => {
                rows.push(Row::Note(e.clone()));
                continue;
            }
            Ok(infos) => infos,
        };
        let before = rows.len();
        for info in infos {
            let info = match in_flight(repo, &info.branch) {
                Some(known) if known.pr.is_some() || known.parent.is_some() => known,
                _ => info.clone(),
            };
            if reach.holds(&info) && info_matches(f, &info) {
                rows.push(Row::Branch { repo, info: Box::new(info) });
            }
        }
        if rows.len() == before {
            rows.push(Row::Note(NO_BRANCHES.into()));
        }
    }
    unheaded(rows, NO_BRANCHES)
}

fn unheaded(rows: Vec<Row>, nothing: &str) -> Vec<Row> {
    if rows.iter().filter(|r| matches!(r, Row::Repo(_))).count() < 2 {
        return rows;
    }
    let more = rows.iter().any(|r| matches!(r, Row::More));
    let mut out: Vec<Row> = rows
        .into_iter()
        .filter(|r| !matches!(r, Row::Repo(_) | Row::More) && !matches!(r, Row::Note(n) if n == nothing))
        .collect();
    if more {
        out.push(Row::More);
    }
    if out.iter().all(|r| r.branches().is_empty()) {
        out.push(Row::Note(nothing.into()));
    }
    newest_first(out)
}

pub(super) fn host_rows(
    found: Vec<(usize, Result<Vec<PullRequest>, String>, String)>,
    limit: usize,
) -> Vec<Row> {
    let mut rows = Vec::new();
    for (repo, prs, current) in found {
        rows.push(Row::Repo(repo));
        match prs {
            Err(e) => rows.push(Row::Note(e)),
            Ok(prs) if prs.is_empty() => rows.push(Row::Note(NOTHING.into())),
            Ok(prs) => {
                let full = prs.len() >= limit;
                rows.extend(
                    prs.iter().map(|pr| Row::Branch { repo, info: Box::new(of_pull_request(pr, &current)) }),
                );
                if full {
                    rows.push(Row::More);
                }
            }
        }
    }
    unheaded(rows, NOTHING)
}

impl Main {
    /// The rows a host view shows, and those it showed before, drawn again from each repository's
    /// one copy of its pull requests and the presses out (`Guesses::draw_row`), as the list's are.
    pub(super) fn draw_host_rows(&mut self) {
        let (guesses, repos, lf) = (&self.cards.guesses, &self.repos, &mut self.home.list_filter);
        lf.drawn = match &lf.rows {
            Some(Load::Ready(rows)) => {
                let mut drawn = Vec::clone(rows);
                for row in &mut drawn {
                    if let Row::Branch { repo, info } = row
                        && let Some(r) = repos.get(*repo)
                    {
                        guesses.draw_row(r.facts.held(), *repo, info);
                    }
                }
                Some(Load::Ready(Arc::new(drawn)))
            }
            _ => None,
        };
    }

    pub(super) fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "list view: {}", view.label());
        self.home.list_filter.view = view;
        self.home.list_filter.refine.states.clear();
        self.home.list_filter.refine.draft = None;
        self.home.list_filter.alone = None;
        self.home.list_filter.limit = PAGE;
        (self.home.list_filter.branches, self.home.list_filter.tags) = (None, None);
        self.home.mark = None;
        self.home.starts_over();
        self.refilter(cx);
    }

    /// One group of In flight, alone and whole, in the place of the list.
    pub(super) fn view_group(&mut self, turn: Turn, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "view all: {}", turn.title());
        let from = self.home.scroll.offset();
        self.home.list_filter.alone = Some(Alone { turn, count: 0, from });
        self.home.starts_over();
        self.refilter(cx);
    }

    /// One step back from a group shown alone, a search in it first. Says whether there was one.
    pub(super) fn leaves_group(&mut self, cx: &mut Context<Self>) -> bool {
        if self.home.list_filter.alone.is_none() {
            return false;
        }
        match self.home.list_filter.refine.words.is_empty() {
            true => self.leave_group(cx),
            false => self.clear_words(cx),
        }
        true
    }

    /// The list again as it was left, on the row that opened the group.
    fn leave_group(&mut self, cx: &mut Context<Self>) {
        let Some(Alone { turn, from, .. }) = self.home.list_filter.alone.take() else { return };
        self.home.list_filter.input.update(cx, |f, cx| f.set_text("", cx));
        self.home.list_filter.refine.words.clear();
        self.home.mark = None;
        self.refilter(cx);
        self.home.scroll.set_offset(from);
        let Load::Ready(rows) = self.home.shown() else { return };
        let at = |is: &dyn Fn(&Row) -> bool| rows.iter().position(is);
        let ix = at(&|r| matches!(r, Row::All(all) if all.turn == turn))
            .or_else(|| Some(at(&|r| matches!(r, Row::Head(head) if head.turn == Some(turn)))? + 1))
            .or_else(|| at(&Row::opens));
        if let Some(ix) = ix {
            self.home.cursor.land(ix);
            self.home.bring(ix, self.reading.window_h);
        }
    }

    pub(super) fn set_reach(&mut self, reach: Reach, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "branches reach: {reach:?}");
        self.home.list_filter.reach = reach;
        self.home.starts_over();
        self.narrow_branches();
        crate::frames::notify(cx);
    }

    pub(super) fn set_refine(&mut self, refine: Filter, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "list filter: {refine}");
        self.home.list_filter.refine = refine;
        self.home.list_filter.limit = PAGE;
        self.home.starts_over();
        self.refilter(cx);
    }

    fn type_words(&mut self, text: &str, cx: &mut Context<Self>) {
        let words: Vec<String> = text.split_whitespace().map(str::to_string).collect();
        if words == self.home.list_filter.refine.words {
            return;
        }
        self.home.list_filter.refine.words = words;
        self.home.list_filter.limit = PAGE;
        self.home.starts_over();
        if !self.home.list_filter.host_view() {
            self.refilter(cx);
            return;
        }
        self.home.list_filter.typing = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPING_PAUSE).await;
            this.update(cx, |this, cx| this.refilter(cx)).ok();
        }));
    }

    fn take_typed(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let typed = Filter::parse(text);
        let (typed_view, asked) = (View::of_filter(&typed), typed.clone());
        let mut refine = self.home.list_filter.refine.clone();
        refine.words = typed.words.clone();
        for (mine, theirs) in [
            (&mut refine.author, typed.author),
            (&mut refine.reviewer, typed.reviewer),
            (&mut refine.waits_on, typed.waits_on),
            (&mut refine.not_author, typed.not_author),
            (&mut refine.not_reviewer, typed.not_reviewer),
            (&mut refine.not_waits_on, typed.not_waits_on),
        ] {
            if theirs.is_some() {
                *mine = theirs;
            }
        }
        // What was just typed goes over its opposite.
        for (says, set, opposite) in [
            (&asked.author, &asked.not_author, &mut refine.not_author),
            (&asked.not_author, &asked.author, &mut refine.author),
            (&asked.reviewer, &asked.not_reviewer, &mut refine.not_reviewer),
            (&asked.not_reviewer, &asked.reviewer, &mut refine.reviewer),
            (&asked.waits_on, &asked.not_waits_on, &mut refine.not_waits_on),
            (&asked.not_waits_on, &asked.waits_on, &mut refine.waits_on),
        ] {
            if says.is_some() && set.is_none() && says == opposite {
                *opposite = None;
            }
        }
        for (mine, theirs) in [(&mut refine.base, typed.base), (&mut refine.head, typed.head)] {
            if theirs.is_some() {
                *mine = theirs;
            }
        }
        let named_states = text
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .any(|w| w == "draft:false" || ["is:", "-is:", "state:"].iter().any(|key| w.starts_with(key)));
        if named_states {
            refine.states = if typed_view == View::All { typed.states } else { Vec::new() };
            refine.draft = typed.draft.filter(|_| typed_view.draft().is_none());
            self.home.list_filter.view = typed_view;
            self.home.list_filter.alone = None;
        }
        let left = typed.words.join(" ");
        self.home.list_filter.input.update(cx, |f, cx| f.set_text(&left, cx));
        self.home.list_filter.typing = None;
        self.set_refine(refine, cx);
        if self.home.list_filter.rows.as_ref().is_some_and(|r| matches!(r, Load::Ready(_))) {
            self.leave_field(window, cx);
            if self.home.list_filter.refine.is_a_number() && self.only_row() {
                self.open_selected(cx);
            }
        }
    }

    fn only_row(&self) -> bool {
        let Load::Ready(rows) = self.home.shown() else { return false };
        !rows.iter().any(|r| matches!(r, Row::Pending(_)))
            && rows.iter().map(|r| r.branches().len().max(usize::from(r.opens()))).sum::<usize>() == 1
    }

    pub(super) fn clear_filter(&mut self, cx: &mut Context<Self>) -> bool {
        let lf = &mut self.home.list_filter;
        if lf.view == View::InFlight && lf.refine.is_empty() && lf.alone.is_none() {
            return false;
        }
        lf.alone = None;
        self.home.list_filter.view = View::InFlight;
        self.home.list_filter.reach = Reach::All;
        self.home.list_filter.input.update(cx, |f, cx| f.set_text("", cx));
        self.set_refine(Filter::default(), cx);
        true
    }

    pub(super) fn refilter(&mut self, cx: &mut Context<Self>) {
        self.home.list_filter.typing = None;
        if self.home.list_filter.tags_view() {
            match self.home.list_filter.tags {
                Some(_) => self.narrow_tags(cx),
                None => self.query_tags(cx),
            }
        } else if self.home.list_filter.branches_view() {
            match self.home.list_filter.branches {
                Some(_) => self.narrow_branches(),
                None => self.query_branches(cx),
            }
        } else if self.home.list_filter.host_view() {
            self.query_host(cx);
        } else {
            self.home.list_filter.asks_nothing();
            self.narrow_in_flight();
        }
        crate::frames::notify(cx);
    }

    pub(super) fn narrow_in_flight(&mut self) {
        if self.home.list_filter.tags_view() {
            return;
        }
        if self.home.list_filter.branches_view() {
            self.narrow_branches();
            return;
        }
        if self.home.list_filter.host_view() {
            return;
        }
        let refine = self.home.list_filter.refine.clone();
        let only = self.home.list_filter.alone.map(|alone| alone.turn);
        let mut of = refine.clone();
        if only.is_some() {
            // Its rows stay its rows while they are searched.
            of.words.clear();
        }
        let listed = (self.nav.place.clone(), self.nav.connection_scope.clone(), of);
        if self.home.placed_of.as_ref() != Some(&listed) {
            self.home.placed.clear();
            self.home.placed_of = Some(listed);
            self.list_opened_again();
            self.home.mark = None;
        }
        let read = |ix: usize| {
            !self.host_unasked(ix)
                && self
                    .repos
                    .get(ix)
                    .is_some_and(|r| r.offline.is_none() && matches!(r.read.state, Load::Ready(_)))
        };
        let whole = refine.is_empty() && self.queried_repos().into_iter().all(read);
        let mut placed = std::mem::take(&mut self.home.placed);
        let written = self.editing.rename.as_ref().map(|r| r.of());
        let mut count = 0;
        let coming = match self.nav.place.one() {
            None => std::mem::take(&mut self.home.coming),
            // Its own list says itself how it is.
            Some(_) => Coming::default(),
        };
        let rows = match self.home.rows() {
            _ if coming.holds_the_list() => Load::Loading,
            Load::Ready(rows) => {
                let (rows, of_it) = in_flight(rows, &refine, only, &mut placed, &coming, (whole, written));
                count = of_it;
                Load::Ready(Arc::new(rows))
            }
            Load::Failed(e) => Load::Failed(e.clone()),
            Load::Loading => Load::Loading,
        };
        if self.nav.place.one().is_none() {
            self.home.coming = coming;
        }
        self.home.placed = placed;
        if let Some(alone) = &mut self.home.list_filter.alone {
            alone.count = count;
        }
        self.show_rows(Some(rows));
    }

    /// Every row into the group it belongs in now: the list is opened again.
    pub(super) fn regroup(&mut self) {
        self.home.placed.clear();
        self.list_opened_again();
        self.narrow_in_flight();
    }

    /// Other rows than before. The cursor and the card stay with their rows (`Home::show`).
    pub(super) fn show_rows(&mut self, rows: Option<Load<Arc<Vec<Row>>>>) {
        let before = match self.home.shown() {
            Load::Ready(rows) => Some(rows.clone()),
            _ => None,
        };
        self.home.show(rows);
        if let (Some(before), Load::Ready(now)) = (before, self.home.shown()) {
            self.related.carry(|ix| same_row(&before, ix, now));
        }
    }

    /// The list was read again. Under the pointer the rows stay in their groups.
    pub(super) fn reread_list(&mut self) {
        let held = self.home.over || self.related.up().is_some() || self.home.coming.some_landed();
        if !(self.at_home() && held) {
            self.home.placed.clear();
        }
        self.rebuild_list();
    }

    /// The list is of other repositories: what was read of these is there at once, and nothing of the others.
    pub(super) fn show_what_was_read(&mut self, cx: &mut Context<Self>) {
        let repos = self.queried_repos();
        self.home.list_filter.limit = PAGE;
        // What is still on its way is of the ones before.
        self.home.list_filter.asks_nothing();
        if self.home.list_filter.host_view() {
            self.show_seen(&self.host_view_of(&repos));
            return;
        }
        if self.home.list_filter.tags_view() {
            self.narrow_tags(cx);
            return;
        }
        // One with no clone here has no branches to read.
        let cloned = |ix: &&usize| self.repos.get(**ix).is_some_and(|r| r.session.git().is_ok());
        let repos: Vec<usize> = repos.iter().filter(cloned).copied().collect();
        let lf = &mut self.home.list_filter;
        let known = |read: &Vec<(usize, _)>| repos.iter().all(|ix| read.iter().any(|(r, _)| r == ix));
        if !lf.branches.as_ref().is_none_or(known) {
            lf.branches = None;
            lf.set_rows(Some(Load::Loading));
        }
    }

    /// The name of what the host is asked: which repositories, and what they are narrowed to.
    fn host_view_of(&self, repos: &[usize]) -> String {
        format!("{repos:?} {}", self.home.list_filter.query().unwrap_or_default())
    }

    fn show_seen(&mut self, view: &str) {
        let seen = self.home.list_filter.seen.iter().find(|(v, _)| v == view).map(|(_, rows)| rows.clone());
        self.show_rows(Some(seen.map_or(Load::Loading, Load::Ready)));
        self.draw_host_rows();
    }

    pub(super) fn query_host(&mut self, cx: &mut Context<Self>) {
        let Some(filter) = self.home.list_filter.query() else { return };
        let limit = self.home.list_filter.limit;
        let asked: Vec<(usize, Arc<Session>, String)> = self
            .queried_repos()
            .into_iter()
            .filter_map(|ix| {
                let r = self.repos.get(ix)?;
                let current = r.branch.as_ref().map(|b| b.branch.clone()).unwrap_or_default();
                Some((ix, r.session.clone(), current))
            })
            .collect();
        let more =
            self.home.list_filter.rows.as_ref().is_some_and(|r| matches!(r, Load::Ready(_))) && limit > PAGE;
        let text = filter.to_string();
        let view = self.host_view_of(&asked.iter().map(|(ix, ..)| *ix).collect::<Vec<_>>());
        if !more {
            self.show_seen(&view);
        }
        let started = std::time::Instant::now();
        self.home.list_filter.reading = true;
        self.home.list_filter.task = Some(cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .off(move || {
                    asked
                        .into_iter()
                        .map(|(ix, session, current)| {
                            let prs = session.forge.list_prs(&filter, limit).map_err(|e| format!("{e:#}"));
                            (ix, session, prs, current)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            this.update(cx, |this, cx| {
                this.home.list_filter.came(found.iter().all(|(_, _, prs, _)| prs.is_ok()));
                // Each part read by its repository's session: one opened again since has another
                // number, or none, and what was read for it shows nowhere.
                let found: Vec<_> = found
                    .into_iter()
                    .filter(|(ix, session, ..)| {
                        this.repos.get(*ix).is_some_and(|r| Arc::ptr_eq(&r.session, session))
                    })
                    .collect();
                let n: usize = found.iter().filter_map(|(_, _, p, _)| p.as_ref().ok()).map(Vec::len).sum();
                let mut changed = false;
                for (_, session, prs, _) in &found {
                    changed |=
                        this.land_unseen(session, prs.iter().flatten().map(super::guess::Landing::Read));
                }
                let found: Vec<_> =
                    found.into_iter().map(|(ix, _, prs, current)| (ix, prs, current)).collect();
                tracing::info!(
                    target: "murdock::timing",
                    "filter `{text}` → {n} pull requests ms={}",
                    started.elapsed().as_millis()
                );
                let rows = numbered_first(host_rows(found, limit), &this.home.list_filter.refine);
                let rows = this.repos.quiet_headers(rows);
                let rows = Arc::new(rows);
                let seen = &mut this.home.list_filter.seen;
                seen.retain(|(v, _)| *v != view);
                seen.push((view, rows.clone()));
                if seen.len() > VIEWS_SEEN {
                    seen.remove(0);
                }
                this.show_rows(Some(Load::Ready(rows)));
                match changed {
                    true => this.rebuild_list(),
                    false => this.draw_host_rows(),
                }
                crate::frames::notify(cx);
            })
            .ok();
        }));
    }

    /// Reads again what git alone is read for.
    pub(super) fn query_branches(&mut self, cx: &mut Context<Self>) {
        if self.home.list_filter.tags_view() {
            return self.query_tags(cx);
        }
        let asked: Vec<(usize, Arc<Session>)> = self
            .queried_repos()
            .into_iter()
            .filter_map(|ix| Some((ix, self.repos.get(ix)?.session.clone())))
            .filter(|(_, s)| s.git().is_ok())
            .collect();
        if self.home.list_filter.branches.is_none() {
            self.home.list_filter.set_rows(Some(Load::Loading));
        }
        let started = std::time::Instant::now();
        self.home.list_filter.reading = true;
        self.home.list_filter.task = Some(cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .off(move || {
                    asked
                        .into_iter()
                        .map(|(ix, session)| {
                            let read = session.git().and_then(|git| {
                                murdock_core::stack::branches(git, &murdock_core::stack::Store::load(git)?)
                            });
                            (ix, read.map_err(|e| format!("{e:#}")))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            this.update(cx, |this, cx| {
                this.home.list_filter.came(found.iter().all(|(_, read)| read.is_ok()));
                let n: usize = found.iter().filter_map(|(_, b)| b.as_ref().ok()).map(Vec::len).sum();
                tracing::info!(
                    target: "murdock::timing",
                    "branches → {n} branches in {} repositories ms={}",
                    found.len(),
                    started.elapsed().as_millis()
                );
                if !this.home.list_filter.branches_view() {
                    return;
                }
                this.home.list_filter.branches = Some(found);
                this.narrow_branches();
                crate::frames::notify(cx);
            })
            .ok();
        }));
    }

    fn narrow_branches(&mut self) {
        let repos = self.queried_repos();
        let Some(read) = self.home.list_filter.branches.as_ref() else { return };
        let read: Vec<_> = read.iter().filter(|(ix, _)| repos.contains(ix)).cloned().collect();
        let lf = &self.home.list_filter;
        let mut refine = lf.refine.clone();
        refine.author = refine.author.filter(|w| *w != Who::Me);
        refine.reviewer = refine.reviewer.filter(|w| *w != Who::Me);
        refine.waits_on = refine.waits_on.filter(|w| *w != Who::Me);
        let rows = branch_rows(&read, |repo, b| self.info_of(repo, b).cloned(), &refine, lf.reach);
        let rows = self.repos.quiet_headers(numbered_first(rows, &refine));
        self.show_rows(Some(Load::Ready(Arc::new(rows))));
    }

    pub(super) fn show_more(&mut self, cx: &mut Context<Self>) {
        self.home.list_filter.limit += PAGE;
        self.query_host(cx);
        crate::frames::notify(cx);
    }

    pub(super) fn render_filter_bar(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let lf = &self.home.list_filter;
        // The chosen tab stands on the head's own line; nothing else in the head is lit for it.
        let tab = |on: bool, b: crate::ui::Button| {
            div().relative().h_full().flex().items_center().child(b.strong(on)).when(on, |d| {
                d.child(
                    crate::rule::line(crate::rule::Along::Across, crate::rule::Parts::Chosen)
                        .absolute()
                        .bottom_0()
                        .left(px(SMALL_PAD))
                        .right(px(SMALL_PAD))
                        .bg(t.text_accent),
                )
            })
        };
        let mut views = div().flex().h_full().items_center().gap_1().flex_shrink_0();
        for view in View::TABS {
            views = views.child(tab(
                lf.view == view,
                button(("list-view", view as usize), view.label())
                    .small()
                    .tooltip(view.says())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_view(view, cx))),
            ));
        }
        let other = !View::TABS.contains(&lf.view);
        views = views.child(tab(
            other,
            button("filter-add", if other { lf.view.label() } else { "More" })
                .small()
                .trailing(Icon::Unfolded)
                .tooltip(if other { lf.view.says() } else { "Other states, every branch, tags, by person" })
                .raises()
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    let items = this.menu_items(MenuFor::Filter);
                    this.raise_menu(crate::popup::pressed(window), items, window, cx)
                })),
        ));
        if let Some(alone) = &lf.alone {
            views = div().flex().h_full().items_center().min_w_0().child(self.group_path(t, alone, cx));
        }
        let refine = &lf.refine;
        let mine = refine.author == Some(Who::Me);
        let not_mine = refine.not_author == Some(Who::Me) && refine.not_reviewer == Some(Who::Me);
        let to_review = refine.waits_on == Some(Who::Me);
        let offers = self.offers_button(cx).filter(|_| !lf.tags_view() && lf.alone.is_none());
        let counts_fit = offers.is_none() || self.home_w() >= COUNTS_FIT;
        let counted = |label: &str, on: bool, press: fn(&Filter) -> Filter| {
            let leads = if on { refine.clone() } else { press(refine) };
            match self.home.count_of(&leads).filter(|_| counts_fit) {
                Some(n) => format!("{label} {n}"),
                None => label.to_string(),
            }
        };
        let reach = lf.reach;
        let reach_toggle = |id: &'static str, label: &'static str, says: &'static str, to: Reach| {
            button(id, label).small().selected(reach == to).tooltip(says).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    let next = if this.home.list_filter.reach == to { Reach::All } else { to };
                    this.set_reach(next, cx);
                },
            ))
        };
        let toggles = if lf.tags_view() || lf.alone.is_some() {
            Vec::new()
        } else if lf.view == View::Branches {
            vec![
                reach_toggle("filter-local", "Local", "Only branches this clone has", Reach::Local),
                reach_toggle(
                    "filter-remote",
                    "Remote",
                    "Only branches origin has and this clone does not",
                    Reach::Remote,
                ),
            ]
        } else {
            vec![
                button("filter-mine", counted("Mine", mine || not_mine, press_mine))
                    .small()
                    .selected(mine || not_mine)
                    .when_tone(not_mine, crate::ui::Tone::Danger)
                    .struck(not_mine)
                    .tooltip(match (mine, not_mine) {
                        (true, _) => "Only my branches and pull requests · press for the ones not mine",
                        (_, true) => "Only pull requests neither mine nor asked of me · press to show all",
                        _ => "Only my branches and pull requests",
                    })
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.set_refine(press_mine(&this.home.list_filter.refine), cx)
                    })),
                button("filter-to-review", counted("To review", to_review, press_to_review))
                    .small()
                    .selected(to_review)
                    .tooltip("Only pull requests waiting on my review")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.set_refine(press_to_review(&this.home.list_filter.refine), cx)
                    })),
            ]
        };
        // Nobody is asked to review a tag, and none is anybody's.
        let refine = if lf.tags_view() { &Filter::default() } else { refine };
        let chips = chips(refine, lf.alone.is_some());
        let gutter = super::list::ROW_GUTTER;
        let row = div()
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .overflow_hidden()
            .h(px(TABS_H))
            // The line is as long as a row's fill.
            .mx(px(gutter))
            .pl(px(PANE_PAD - SMALL_PAD - gutter))
            .pr(px(PANE_PAD - gutter))
            .rule(crate::rule::Side::Bottom, crate::rule::Parts::Bar, ListPane::of(t).line)
            .child(views)
            .child(div().flex_1())
            .children(offers)
            .children(self.search_open(t))
            .children((!toggles.is_empty()).then(|| crate::ui::segments(t, toggles)))
            .child(self.search_way(cx));
        let mut bar = div().flex_shrink_0().flex().flex_col().child(row);
        if !chips.is_empty() {
            let mut line = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .w_full()
                .min_w_0()
                .px(px(PANE_PAD))
                .py_2()
                .rule(crate::rule::Side::Bottom, crate::rule::Parts::Bar, ListPane::of(t).line);
            for (ix, (says, without)) in chips.into_iter().enumerate() {
                line = line.child(chip(
                    t,
                    ix,
                    says,
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.set_refine(without.clone(), cx)),
                ));
            }
            bar = bar.child(line);
        }
        bar
    }

    /// Over a group alone, in the place of the tabs: the way back, and which group it is.
    fn group_path(&self, t: &Theme, alone: &Alone, cx: &mut Context<Self>) -> Div {
        let back = button("leave-group", View::InFlight.label())
            .icon(Icon::Back)
            .small()
            .spoken("Back to In flight")
            .tooltip("Back to In flight · esc")
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.leave_group(cx)));
        let sign = crate::icon::draw(Icon::ChevronRight, t.text_placeholder).size(px(crate::icon::SIZE_SM));
        let name = div().typeset(t, Role::Meta).font_weight(FontWeight::MEDIUM).text_color(t.text);
        div()
            .flex()
            .items_center()
            .gap_1()
            .whitespace_nowrap()
            .child(back)
            .child(sign.flex_none())
            .child(name.pl_1().child(alone.turn.title()))
            .child(div().pl_1().typeset(t, Role::MetaFaint).child(alone.count.to_string()))
    }

    /// The search over the list, once somebody wants it.
    fn search_open(&self, t: &Theme) -> Option<Div> {
        let lf = &self.home.list_filter;
        lf.search_open.then(|| {
            let field = search_field(t, lf.search_held, lf.input.clone()).flex_1();
            div().flex().w(px(SEARCH_W)).min_w(px(SEARCH_MIN)).mr_1().child(field)
        })
    }

    /// The way into it at the end of the tabs, and out of it in the same place, so nothing moves.
    fn search_way(&self, cx: &mut Context<Self>) -> Div {
        // The glyph, not its box, ends where the rows' words do.
        let slot = div().flex_none().mr(px(-SMALL_PAD));
        slot.child(match self.home.list_filter.search_open {
            true => button("shut-search", "")
                .icon(Icon::Close)
                .small()
                .spoken("Close the search")
                .tooltip("Close the search")
                .shortcut("back")
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.leave_search(window, cx))),
            false => button("open-search", "")
                .icon(Icon::Search)
                .small()
                .spoken("Filter the list")
                .tooltip("Filter the list")
                .shortcut("find")
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.search_list(window, cx))),
        })
    }

    fn clear_words(&mut self, cx: &mut Context<Self>) {
        self.home.list_filter.input.update(cx, |f, cx| f.set_text("", cx));
        self.type_words("", cx);
    }

    fn leave_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_words(cx);
        self.leave_field(window, cx);
        crate::frames::notify(cx);
    }

    /// Into the search over the list, which says what it looks through.
    pub(super) fn search_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.at_home() || self.nothing_connected() {
            return;
        }
        let finds = match self.home.list_filter.view {
            View::Tags => FINDS_TAGS,
            View::InFlight => FINDS_PEOPLE,
            _ => FILTERS_ALL,
        };
        let says = self.looked_in().map_or(finds.to_string(), |of| format!("Filter {of}"));
        self.home.list_filter.input.update(cx, |f, cx| f.set_placeholder(says, cx));
        self.home.focus_filter(window, cx);
    }

    /// Shows the branches with commits and no pull request, or hides them again: in the list's own
    /// bar, never in the top strip.
    pub(super) fn offers_button(&self, cx: &mut Context<Self>) -> Option<crate::ui::Button> {
        (self.offers.offers_hidden > 0 || self.offers.all_offers).then(|| {
            let label = match self.offers.all_offers {
                true => "Fewer".to_string(),
                // The number alone: the tabs beside it need the room.
                false => self.offers.offers_hidden.to_string(),
            };
            let words = match self.offers.all_offers {
                true => "Fewer branches".to_string(),
                false => super::offer::more(self.offers.offers_hidden),
            };
            button("all-offers", label)
                .icon(Icon::Plus)
                .spoken(words)
                .small()
                .selected(self.offers.all_offers)
                .tooltip(match self.offers.all_offers {
                    true => "Back to the newest branch alone",
                    false => "Show the other branches with commits and no pull request",
                })
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_all_offers(cx)))
        })
    }

    /// What a search looks through, where that is not everything: a group alone, or the place.
    fn looked_in(&self) -> Option<String> {
        let alone = self.home.list_filter.alone.map(|alone| alone.turn.title().to_string());
        alone.or_else(|| self.place_name())
    }

    pub(super) fn place_name(&self) -> Option<String> {
        self.name_of(&self.nav.place)
    }

    pub(super) fn name_of(&self, place: &super::selector::Place) -> Option<String> {
        use super::selector::ConnectionScope;
        match (place.chosen(), &self.nav.connection_scope) {
            ([ix], _) => Some(self.repos.repo_label(*ix)),
            ([], Some(ConnectionScope::Connection(id))) => Some(id.clone()),
            ([], Some(ConnectionScope::Local)) => Some("Local".into()),
            ([], None) => None,
            (several, _) => Some(format!("{} repositories", several.len())),
        }
    }

    /// The same block, at the same place, as a list with nothing in flight.
    pub(super) fn nothing_block(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let (says, elsewhere, narrowed) = self.nothing();
        let words = &self.home.list_filter.refine.words;
        let only_words = Filter { words: words.clone(), ..Filter::default() } == self.home.list_filter.refine;
        let place = self.looked_in().map(|p| format!(" in {p}")).unwrap_or_default();
        let says = match only_words && !words.is_empty() && self.home.list_filter.view == View::InFlight {
            true => format!("Nothing matches “{}”{place}", words.join(" ")),
            false => says.trim_end_matches('.').to_string(),
        };
        let clear = match words.is_empty() {
            false => Some(
                button("clear-search", "Clear the search")
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.leave_search(window, cx))),
            ),
            true => narrowed.then(|| {
                button("reset-filters", "Reset filters").on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.clear_filter(cx);
                    },
                ))
            }),
        };
        let everywhere = elsewhere.then(|| {
            button("look-everywhere", "Look in all repositories")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.pick_connection(None, cx)))
        });
        let ways = [clear, everywhere].into_iter().flatten().map(|b| b.outlined());
        crate::ui::empty_state(t, says, None, ways)
    }

    /// What to say of a list with nothing in it, whether one repository was asked, and whether a filter narrows it:
    /// a tab is none.
    pub(super) fn nothing(&self) -> (String, bool, bool) {
        let lf = &self.home.list_filter;
        let place = self.place_name();
        if lf.tags_view() {
            let words = Filter { words: lf.refine.words.clone(), ..Filter::default() };
            let says = nothing_says(lf.view, &words, place.as_deref());
            return (says, place.is_some(), !words.is_empty());
        }
        let mut says = nothing_says(lf.view, &lf.refine, self.looked_in().as_deref());
        if lf.view == View::Branches {
            let reach = match lf.reach {
                Reach::All => "",
                Reach::Local => " here",
                Reach::Remote => " only on origin",
            };
            says.insert_str(View::Branches.nothing().len(), reach);
        }
        (says, place.is_some(), !lf.refine.is_empty() || lf.reach != Reach::All)
    }
}

impl super::state::Home {
    /// The list is narrowed to nothing at all, and says only that.
    pub(super) fn nothing_found(&self) -> bool {
        let says = |r: &Row| match r {
            Row::Repo(_) => None,
            Row::Note(text) => Some(is_nothing(text)),
            _ => Some(false),
        };
        matches!(self.shown(), Load::Ready(rows) if !rows.is_empty()
            && rows.iter().any(|r| says(r) == Some(true))
            && rows.iter().all(|r| says(r) != Some(false)))
    }
}

pub(super) fn nothing_row(
    t: &Theme,
    ix: usize,
    says: String,
    everywhere: Option<Handler<()>>,
    reset: Option<Handler<()>>,
) -> Stateful<Div> {
    div()
        .id(("nothing", ix))
        .w_full()
        .h(px(BRANCH_ROW_H))
        .flex()
        .items_center()
        .gap_3()
        .px(px(PANE_PAD))
        .child(meta_clipped(t, ("nothing-says", ix), says))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .children(everywhere.map(|go| {
                    button(("nothing-all", ix), "Look in all repositories")
                        .small()
                        .outlined()
                        .tooltip("Ask the same of every repository")
                        .on_click(move |_, window, cx| go(&(), window, cx))
                }))
                .children(reset.map(|go| {
                    button(("nothing-reset", ix), "Reset filters")
                        .small()
                        .outlined()
                        .tooltip("Back to In flight with nothing narrowed · esc")
                        .on_click(move |_, window, cx| go(&(), window, cx))
                })),
        )
}

const CHIP_W: f32 = 180.;
/// The row of tabs, from the strip to the line its chosen tab stands on.
pub(super) const TABS_H: f32 = 36.;

fn chip(
    t: &Theme,
    ix: usize,
    says: String,
    remove: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(("filter-chip", ix))
        .flex()
        .items_center()
        .gap_1()
        .pl_2()
        .h(px(20.))
        .max_w(px(CHIP_W))
        .min_w_0()
        .rounded_md()
        .bg(t.element_hover)
        .type_size(Size::Meta)
        .text_color(t.text)
        .tip(says.clone())
        .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(says))
        .child(
            button(("filter-chip-x", ix), "")
                .small()
                .icon(Icon::Close)
                .tooltip("Remove this filter")
                .on_click(remove),
        )
}

impl super::state::Home {
    pub(super) fn shown(&self) -> &Load<Arc<Vec<Row>>> {
        let lf = &self.list_filter;
        lf.drawn.as_ref().or(lf.rows.as_ref()).unwrap_or_else(|| self.rows())
    }

    /// Another list than the one that was scrolled: it starts at its top.
    fn starts_over(&mut self) {
        self.cursor.set(0);
        self.scroll.set_offset(gpui::Point::default());
    }

    fn focus_filter(&mut self, window: &mut Window, cx: &mut Context<Main>) {
        let handle = self.list_filter.input.read(cx).focus_handle.clone();
        window.focus(&handle, cx);
        self.list_filter.input.update(cx, |f, cx| f.select_whole(cx));
        crate::frames::notify(cx);
    }

    fn count_of(&self, f: &Filter) -> Option<usize> {
        if self.list_filter.view != View::InFlight {
            return None;
        }
        let Load::Ready(rows) = self.rows() else { return None };
        Some(count_in(rows, f)).filter(|&n| n > 0)
    }

    pub(super) fn filter_items(&self) -> Vec<(SharedString, MenuAct)> {
        let refine = &self.list_filter.refine;
        let mut items: Vec<(SharedString, MenuAct)> = View::MORE
            .into_iter()
            .filter(|v| *v != self.list_filter.view)
            .map(|v| (v.label().into(), MenuAct::View(v)))
            .collect();
        let with = |edit: &dyn Fn(&mut Filter)| {
            let mut f = refine.clone();
            edit(&mut f);
            MenuAct::Refine(Box::new(f))
        };
        // In flight a group shows only its first rows, and the search finds who is not named here.
        let in_flight = self.list_filter.view == View::InFlight;
        let infos: Vec<&BranchInfo> = match if in_flight { self.rows() } else { self.shown() } {
            Load::Ready(rows) => rows.iter().flat_map(Row::branches).collect(),
            _ => Vec::new(),
        };
        let mut authors: Vec<String> = Vec::new();
        for info in &infos {
            if let Some(pr) = info.pr.as_ref().filter(|p| !p.author_is_me)
                && !authors.contains(&pr.author)
            {
                authors.push(pr.author.clone());
            }
        }
        let named = if in_flight { PEOPLE_NAMED.min(authors.len()) } else { authors.len() };
        let more = named < authors.len();
        for name in authors.into_iter().take(named) {
            let who = Who::Named(name.clone());
            if refine.author.as_ref() != Some(&who) {
                items.push((format!("By {name}").into(), with(&|f| f.author = Some(who.clone()))));
            }
        }
        if more {
            items.push(("Find a person…".into(), MenuAct::FindPerson));
        }
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::list::tests::info;

    fn names(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|r| match r {
                Row::Repo(ix) => format!("repo {ix}"),
                Row::Note(n) => format!("note {n}"),
                Row::Head(head) => head.says().into(),
                Row::All(all) => all.says(),
                Row::More | Row::MoreInFlight { .. } => "more".into(),
                Row::Pending(_) => "pending".into(),
                Row::Late { repo, .. } => format!("late {repo}"),
                Row::Tag(tag) => tag.name.clone(),
                r => r.branches().iter().map(|i| i.branch.clone()).collect::<Vec<_>>().join("+"),
            })
            .collect()
    }

    #[test]
    fn a_refinement_narrows_in_flight_and_says_when_nothing_is_left() {
        let mut theirs = info("theirs", "main", Some(7), "2026-10-01");
        if let Some(pr) = theirs.pr.as_mut() {
            pr.author = "Jane".into();
            pr.author_is_me = false;
        }
        let rows = vec![
            Row::Repo(0),
            Row::Branch { repo: 0, info: Box::new(info("login-page", "main", None, "2026-10-02")) },
            Row::Branch { repo: 0, info: Box::new(theirs) },
            Row::Repo(1),
            Row::Note("All clear — no pull requests or branches in flight".into()),
        ];
        assert_eq!(
            names(&narrow(&rows, &Filter::parse("author:@me"))),
            ["repo 0", "login-page", "repo 1", "note No pull requests match"]
        );
        assert_eq!(
            names(&narrow(&rows, &Filter::parse("author:jane"))),
            ["repo 0", "theirs", "repo 1", "note No pull requests match"]
        );
        assert_eq!(
            names(&narrow(&rows, &Filter::parse("nothing-like-it"))),
            ["repo 0", "note No pull requests match", "repo 1", "note No pull requests match"]
        );
        assert_eq!(
            names(&narrow(&rows, &Filter::parse("base:main LOGIN"))),
            ["repo 0", "login-page", "repo 1", "note No pull requests match"]
        );
    }

    /// The law of the search by number, for a pull request alone, in a stack and in a second repository.
    #[test]
    fn a_number_finds_its_pull_request_first_and_with_its_sign_nothing_else() {
        let named = |title: &str, id: Option<u64>, on: &str| {
            let mut info = info(title, "main", id, on);
            info.title = title.into();
            info
        };
        let alone = |repo, info| Row::Branch { repo, info: Box::new(info) };
        let stack = vec![
            named("PAY-416 Limits", Some(1), "2026-10-01"),
            named("PAY-416 Client", Some(6), "2026-10-01"),
            named("Docs", Some(60), "2026-10-01"),
        ];
        let rows = vec![
            Row::Repo(0),
            alone(0, named("PAY-416 Newest", Some(16), "2026-10-09")),
            alone(0, named("Upgrade to 6", None, "2026-10-08")),
            Row::Stack { repo: 0, members: stack },
            Row::Repo(1),
            alone(1, named("Move 16 icons", Some(3), "2026-10-07")),
            alone(1, named("Icons", Some(6), "2026-10-02")),
        ];
        let table: [(&str, &[&str]); 7] = [
            ("#6", &["repo 0", "PAY-416 Client", "repo 1", "Icons"]),
            ("#1", &["repo 0", "PAY-416 Limits", "repo 1", "note No pull requests match"]),
            ("#16", &["repo 0", "PAY-416 Newest", "repo 1", "note No pull requests match"]),
            ("#2", &["repo 0", "note No pull requests match", "repo 1", "note No pull requests match"]),
            (
                "6",
                &[
                    "repo 0",
                    "PAY-416 Client",
                    "PAY-416 Newest",
                    "Upgrade to 6",
                    "PAY-416 Limits",
                    "repo 1",
                    "Icons",
                    "Move 16 icons",
                ],
            ),
            (
                "16",
                &[
                    "repo 0",
                    "PAY-416 Newest",
                    "PAY-416 Limits+PAY-416 Client+Docs",
                    "repo 1",
                    "Move 16 icons",
                ],
            ),
            ("#6 icons", &["repo 0", "note No pull requests match", "repo 1", "Icons"]),
        ];
        for (typed, finds) in table {
            let f = Filter::parse(typed);
            let found = numbered_first(narrow(&rows, &f), &f);
            assert_eq!(names(&found), finds, "{typed}");
        }
    }

    #[gpui::test]
    fn enter_opens_the_one_pull_request_found_by_number(cx: &mut gpui::TestAppContext) {
        let (main, cx, _fake, _, _dir) = crate::app::ops::asked_merge_wiring::window(cx);
        for (typed, opens) in [("#7", true), ("#8", false), ("feat", false)] {
            main.update_in(cx, |m, window, cx| {
                m.nav.place = super::super::selector::Place::repo(0);
                m.switch_tab(None, cx);
                let mine = Box::new(info("feat", "main", Some(7), "2026-10-02"));
                m.home.list.settle(Load::Ready(Arc::new(vec![Row::Branch { repo: 0, info: mine }])));
                m.take_typed(typed, window, cx);
                assert_eq!(m.reading.detail_key.is_some(), opens, "{typed}");
            });
        }
    }

    /// What is typed is what the command line would list, and another tab leaves the states of it behind.
    #[gpui::test]
    fn enter_drops_no_word_of_the_filter(cx: &mut gpui::TestAppContext) {
        let (main, cx, _fake, _, _dir) = crate::app::ops::asked_merge_wiring::window(cx);
        let mut apart = Vec::new();
        for typed in [
            "-author:jane",
            "-author:@me",
            "-reviewer:bo -review-requested:jane",
            "-is:draft",
            "is:merged -is:draft -author:jane",
            "is:open is:merged",
            "is:open is:declined base:main",
            "is:merged is:draft",
            "is:closed author:jane words",
        ] {
            main.update_in(cx, |m, window, cx| {
                m.clear_filter(cx);
                m.take_typed(typed, window, cx);
                let lf = &m.home.list_filter;
                let asked = lf.query().unwrap_or_else(|| lf.refine.clone());
                if asked.to_string() != Filter::parse(typed).to_string() {
                    apart.push(format!("{typed} lists {asked}"));
                }
                let mut left = m.home.list_filter.refine.clone();
                left.words.clear();
                while let Some((_, without)) = chips(&left, false).into_iter().next() {
                    assert_ne!(left, without);
                    left = without;
                }
                assert!(left.is_empty(), "{typed}: no chip takes away {left}");
                m.set_view(View::Merged, cx);
                let asked = m.home.list_filter.query().unwrap();
                assert_eq!((asked.states, asked.draft), (vec![Status::Merged], None), "{typed}");
            });
        }
        assert!(apart.is_empty(), "{apart:#?}");
        main.update_in(cx, |m, window, cx| {
            m.clear_filter(cx);
            m.set_refine(press_mine(&Filter::default()), cx);
            m.take_typed("-author:@me", window, cx);
            assert_eq!(m.home.list_filter.refine.to_string(), "-author:@me", "over its opposite");
        });
    }

    /// Neither where the host does not answer, nor where no connection reads the repository.
    #[gpui::test]
    fn nothing_needs_you_is_said_only_where_the_host_was_asked(cx: &mut gpui::TestAppContext) {
        use murdock_core::{
            forge::{ErrorKind, local::LocalForge},
            git::Git,
            session::HostDown,
        };
        let (main, cx, _fake, _, dir) = crate::app::ops::asked_merge_wiring::window(cx);
        main.update(cx, |m, _| {
            m.nav.place = super::super::selector::Place::repo(0);
            let mut says = |away: bool, unasked: bool| {
                let repo = m.repos.get_mut(0).unwrap();
                let down = HostDown { said: "no network".into(), kind: ErrorKind::Network, read_at: None };
                repo.offline = away.then_some(down);
                if unasked {
                    let git = Git::open(dir.path()).unwrap();
                    repo.session = Arc::new(Session::over(git, Arc::new(LocalForge { unasked })).unwrap());
                }
                let mine = Box::new(info("mine", "main", None, "2026-10-02"));
                m.home.list.settle(Load::Ready(Arc::new(vec![Row::Branch { repo: 0, info: mine }])));
                m.narrow_in_flight();
                match m.home.shown() {
                    Load::Ready(rows) => names(rows).contains(&"Nothing needs you right now".to_string()),
                    _ => panic!("no rows"),
                }
            };
            assert!(says(false, false));
            assert!(!says(true, false), "away");
            assert!(!says(false, true), "no connection");
        });
    }

    #[test]
    fn mine_and_to_review_take_each_others_place() {
        let off = Filter::default();
        let mine = press_mine(&off);
        assert_eq!((&mine.author, &mine.waits_on), (&Some(Who::Me), &None));
        assert_eq!(press_to_review(&mine), press_to_review(&off));
        assert_eq!(press_to_review(&press_mine(&mine)), press_to_review(&off));
        assert_eq!(press_mine(&press_to_review(&off)), mine);
        let on_jane = Filter::parse("review-requested:jane");
        assert_eq!(press_mine(&on_jane).waits_on, on_jane.waits_on);
        assert_eq!(press_mine(&press_mine(&mine)), off);
        assert_eq!(press_to_review(&press_to_review(&off)), off);
    }

    /// The number on **To review** is what its press leaves in the list: what waits for me, which a verdict ends
    /// and a new request brings back.
    #[test]
    fn to_review_counts_the_rows_it_opens() {
        let row = |id: u64, asked: bool| {
            let mut info = info(&format!("b{id}"), "main", Some(id), "2026-10-01");
            let pr = info.pr.as_mut().unwrap();
            (pr.author_is_me, pr.reviewer_is_me) = (false, asked);
            let me = serde_json::json!({ "name": "Ada", "approved": false, "changes_requested": false,
                "asked_again": false, "is_me": true });
            pr.reviewers = asked.then(|| serde_json::from_value(me).unwrap()).into_iter().collect();
            info
        };
        let mut infos = vec![row(1, true), row(2, true), row(3, false)];
        let agree = |infos: &[BranchInfo], waits: usize, when: &str| {
            let rows: Vec<Row> =
                infos.iter().map(|i| Row::Branch { repo: 0, info: Box::new(i.clone()) }).collect();
            let to_review = press_to_review(&Filter::default());
            assert_eq!(count_in(&rows, &to_review), waits, "{when}");
            let left = narrow(&rows, &to_review);
            assert_eq!(left.iter().flat_map(Row::branches).count(), waits, "the list, {when}");
        };
        agree(&infos, 2, "asked twice");
        let me = |infos: &mut Vec<BranchInfo>, edit: fn(&mut murdock_core::forge::Reviewer)| {
            edit(&mut infos[0].pr.as_mut().unwrap().reviewers[0])
        };
        me(&mut infos, |r| r.approved = true);
        agree(&infos, 1, "approved");
        me(&mut infos, |r| (r.approved, r.changes_requested) = (false, true));
        agree(&infos, 1, "changes requested");
        me(&mut infos, |r| r.asked_again = true);
        agree(&infos, 2, "asked again");
    }

    #[test]
    fn a_host_answer_is_rows_with_more_where_it_was_full() {
        let pr = |id: u64| info("b", "main", Some(id), "2026-10-01").pr.unwrap();
        let rows = host_rows(
            vec![
                (0, Ok(vec![pr(1), pr(2)]), String::new()),
                (1, Ok(vec![]), String::new()),
                (2, Err("no".into()), String::new()),
            ],
            2,
        );
        assert_eq!(names(&rows), ["b", "b", "note no", "more"]);
    }

    #[test]
    fn branches_take_in_flights_pull_request_and_narrow_by_words() {
        let mut plain = info("old-work", "main", None, "2025-01-01");
        plain.parent = None;
        let read = vec![
            (0, Ok(vec![plain.clone(), info("feat", "main", None, "2026-10-01")])),
            (1, Err("not a git repository".to_string())),
        ];
        let known = info("feat", "main", Some(9), "2026-10-02");
        let in_flight = |repo: usize, b: &str| (repo == 0 && b == "feat").then(|| known.clone());
        let rows = branch_rows(&read, in_flight, &Filter::default(), Reach::All);
        assert_eq!(names(&rows), ["feat", "old-work", "note not a git repository"], "the newest first");
        assert_eq!(rows[0].branches()[0].pr.as_ref().map(|p| p.id), Some(9), "In flight's pull request");
        assert_eq!(
            names(&branch_rows(&read, in_flight, &Filter::parse("nothing-like-it"), Reach::All)),
            ["note not a git repository", "note No branches match"]
        );
    }

    #[test]
    fn local_and_remote_split_the_branches_by_where_they_are() {
        let mut here = info("here", "main", None, "2026-10-01");
        here.facts.local = true;
        let mut there = info("there", "main", None, "2026-10-02");
        there.facts.local = false;
        let read = vec![(0, Ok(vec![here, there]))];
        let rows = |reach| names(&branch_rows(&read, |_, _| None, &Filter::default(), reach));
        assert_eq!(rows(Reach::All), ["repo 0", "here", "there"]);
        assert_eq!(rows(Reach::Local), ["repo 0", "here"]);
        assert_eq!(rows(Reach::Remote), ["repo 0", "there"]);
    }

    #[test]
    fn an_empty_list_names_every_narrowing() {
        let mut f = Filter::default();
        assert_eq!(nothing_says(View::Merged, &f, None), "Nothing merged.");
        f.author = Some(Who::Me);
        f.words = vec!["cache".into()];
        assert_eq!(
            nothing_says(View::Merged, &f, Some("ops")),
            "Nothing merged by you in ops matches “cache”."
        );
        f.author = Some(Who::Named("Mari".into()));
        f.waits_on = Some(Who::Me);
        f.base = Some("main".into());
        f.words.clear();
        assert_eq!(
            nothing_says(View::All, &f, None),
            "No pull requests by Mari waiting on your review into main."
        );
        let not_mine = press_mine(&press_mine(&Filter::default()));
        assert_eq!(
            nothing_says(View::InFlight, &not_mine, Some("ops")),
            "Nothing in flight in ops but yours and your reviews."
        );
        assert!(is_nothing(NOTHING) && is_nothing(NO_BRANCHES) && !is_nothing("could not read"));
    }

    #[test]
    fn every_view_is_a_tab_or_under_more_but_all_and_closed_only_typed() {
        for v in [
            View::InFlight,
            View::Open,
            View::Draft,
            View::Merged,
            View::Declined,
            View::Branches,
            View::Tags,
        ] {
            assert!(View::TABS.contains(&v) != View::MORE.contains(&v), "{v:?}");
        }
        for v in [View::All, View::Closed] {
            assert!(!View::TABS.contains(&v) && !View::MORE.contains(&v), "{v:?}");
        }
    }

    #[test]
    fn the_view_a_typed_state_names() {
        assert_eq!(View::of_states(&Filter::parse("is:merged").states), View::Merged);
        assert_eq!(View::of_states(&Filter::parse("is:closed").states), View::Closed);
        assert_eq!(View::of_states(&[]), View::All);
    }
}
