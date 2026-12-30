use crate::select;
use crate::typo::{Role, Typeset};
use crate::{
    app::{Main, menu::MenuFor},
    change::{Change, Long, left_out},
    icon::{self, Icon},
    page,
    theme::{FONT_SM, Theme, mono},
    ui::{SMALL_PAD, Tip, Tips, Tone, button, pill},
    when,
};
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Div, ElementId, MouseButton, SharedString, Stateful, div, px};
use murdock_core::{
    forge::{BuildState, RunLink},
    tracker::Stage,
};

/// The air between two sections of the side column, and between the page's head and what is under it.
pub(in crate::app) const SECTION_GAP: f32 = 24.;

/// One step of nesting in the side column: past a row's mark and its gap, so what hangs under a row
/// starts where the row's words do.
pub(in crate::app) const INDENT: f32 = icon::SIZE_SM + 8.;

/// Which of the two columns under the text a group stands in.
pub(super) enum Half {
    Left,
    Right,
}

/// The groups of a pull request's page, read or on its way.
#[derive(Default)]
pub(super) struct Groups {
    pub(super) reviewers: Option<Div>,
    pub(super) stack: Option<Div>,
    pub(super) rules: Option<Div>,
    pub(super) builds: Option<Div>,
    pub(super) tasks: Option<Div>,
    pub(super) code: Option<Div>,
    pub(super) t3: Option<Div>,
    pub(super) tags: Option<Div>,
}

impl Groups {
    /// Who reviews it, where it stands in its stack with what holds it up, then the rest.
    pub(super) fn in_order(self) -> impl Iterator<Item = (Half, Div)> {
        let groups = [
            (Half::Left, self.reviewers),
            (Half::Left, self.stack),
            (Half::Left, self.rules),
            (Half::Right, self.builds),
            (Half::Left, self.tasks),
            (Half::Right, self.code),
            (Half::Right, self.t3),
            // Read last, so it stands under all the others and moves none.
            (Half::Right, self.tags),
        ];
        groups.into_iter().filter_map(|(half, group)| Some((half, group?)))
    }
}

pub(in crate::app) fn side_group(t: &Theme, title: impl Into<SharedString>) -> Div {
    side_group_with(t, title, None)
}

pub(in crate::app) fn side_group_with(
    t: &Theme,
    title: impl Into<SharedString>,
    trailing: Option<AnyElement>,
) -> Div {
    let title = title.into();
    #[cfg(test)]
    let name = format!("side-heading {}", title.split(" · ").next().unwrap_or_default());
    let heading = div();
    #[cfg(test)]
    let heading = heading.debug_selector(move || name);
    div().flex().flex_col().child(
        heading
            .flex()
            .items_center()
            .gap_2()
            // grid: a heading is as tall as the small button it may carry, so every heading's words
            // sit the same way over their rows.
            .h(px(20.))
            .mb_1()
            .child(div().flex_1().whitespace_nowrap().typeset(t, Role::Overline).child(select::label(title)))
            .children(trailing),
    )
}

/// A button of words alone at the column's right edge: its words end there, not its padding.
pub(in crate::app) fn hung(button: impl IntoElement) -> AnyElement {
    div().flex_none().mr(px(-SMALL_PAD)).child(button).into_any_element()
}

/// What hangs out of the column by a button's padding, with the ring round it, is not cut.
const ROOM: f32 = SMALL_PAD + 4.;

pub(in crate::app) const FACE: f32 = 16.;

/// A line of small text in the side column.
pub(in crate::app) const LINE_H: f32 = FONT_SM * 1.5;

/// One row of the side column, the way every section draws its rows so they line up: a mark slot
/// one small icon wide (none for a row of words alone), the words from the next edge, lines under
/// them from that same edge, and the row's controls flush with the column's right edge.
pub(in crate::app) struct Line {
    mark: Option<(AnyElement, f32)>,
    words: AnyElement,
    under: Vec<AnyElement>,
    trail: Vec<AnyElement>,
    wrap: bool,
}

impl Line {
    pub(in crate::app) fn new(words: impl IntoElement) -> Self {
        Line { mark: None, words: words.into_any_element(), under: vec![], trail: vec![], wrap: false }
    }

    pub(in crate::app) fn mark(mut self, mark: impl IntoElement) -> Self {
        self.mark = Some((mark.into_any_element(), icon::SIZE_SM));
        self
    }

    /// Somebody's face in the place of a mark, its words as much further in as it is wider.
    pub(in crate::app) fn face(mut self, face: impl IntoElement) -> Self {
        self.mark = Some((face.into_any_element(), FACE));
        self
    }

    pub(in crate::app) fn under(mut self, line: impl IntoElement) -> Self {
        self.under.push(line.into_any_element());
        self
    }

    pub(in crate::app) fn trail(mut self, control: impl IntoElement) -> Self {
        self.trail.push(control.into_any_element());
        self
    }

    pub(in crate::app) fn trails(mut self, controls: impl IntoIterator<Item = AnyElement>) -> Self {
        self.trail.extend(controls);
        self
    }

    /// Words that may run to more lines rather than be cut: a merge rule.
    pub(in crate::app) fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }

    /// The row as one thing to press, by the name that is read out for it: the hand, and the words lit under the
    /// pointer.
    pub(in crate::app) fn pressed(
        self,
        t: &Theme,
        id: impl Into<gpui::ElementId>,
        name: impl Into<SharedString>,
    ) -> crate::ui::Control {
        let id: gpui::ElementId = id.into();
        self.laid(t, &id, crate::ui::control_row(t, div().id(id.clone())))
            .named(gpui::Role::Button, Some(name.into()))
            .cursor_pointer()
            .hover(|s| s.text_color(t.text_accent))
    }

    /// Where the words start, from the column's left edge.
    pub(in crate::app) fn words_at(&self) -> f32 {
        self.mark.as_ref().map_or(0., |(_, w)| w + INDENT - icon::SIZE_SM)
    }

    pub(in crate::app) fn draw(self, t: &Theme, id: impl Into<gpui::ElementId>) -> Stateful<Div> {
        let id: gpui::ElementId = id.into();
        self.laid(t, &id, div().id(id.clone()))
    }

    /// The row that folds the rest of a long list, which stands under it: so it stays where it is pressed.
    pub(in crate::app) fn folds(
        self,
        t: &Theme,
        id: &'static str,
        says: String,
        shown: bool,
    ) -> crate::ui::Control {
        let fold = icon::draw(if shown { Icon::Unfolded } else { Icon::ChevronRight }, t.text_muted);
        self.trail(fold.size(px(icon::SIZE_SM))).pressed(t, id, says)
    }

    fn laid<E: Styled + ParentElement>(self, t: &Theme, id: &gpui::ElementId, row: E) -> E {
        #[cfg(test)]
        measure::drew(id);
        // Each part is named after its row, so a test finds every row's edges.
        let named = |part: &'static str| {
            let id = id.clone();
            move || format!("side-{part} {id}")
        };
        let at = self.words_at();
        let words = div().debug_selector(named("words")).flex_1().min_w_0().child(self.words);
        let words = match self.wrap {
            true => words,
            false => words.overflow_hidden().whitespace_nowrap().text_ellipsis(),
        };
        // grid: the mark and the controls sit on the middle of the first line.
        let slot = || div().flex_none().h(px(LINE_H)).flex().items_center();
        let first = div()
            .flex()
            .items_start()
            .gap_2()
            .min_w_0()
            .children(self.mark.map(|m| slot().w(px(m.1)).justify_center().child(m.0)))
            .child(words)
            .when(!self.trail.is_empty(), |d| {
                d.child(slot().debug_selector(named("trail")).gap_1().children(self.trail))
            });
        let under = self
            .under
            .into_iter()
            .map(|u| div().pl(px(at)).min_w_0().child(div().debug_selector(named("under")).child(u)));
        row.flex().flex_col().py_1().line_height(px(LINE_H)).text_color(t.text).child(first).children(under)
    }
}

pub(in crate::app) fn build_icon(state: BuildState) -> Icon {
    match state {
        BuildState::Passed => Icon::Passed,
        BuildState::Failed => Icon::Failed,
        BuildState::Running => Icon::Running,
        BuildState::Stopped => Icon::Stopped,
        BuildState::Unknown => Icon::Unknown,
    }
}

pub(in crate::app) fn build_tone(state: BuildState) -> Tone {
    match state {
        BuildState::Passed => Tone::Success,
        BuildState::Failed => Tone::Danger,
        BuildState::Running => Tone::Info,
        BuildState::Stopped => Tone::Warning,
        BuildState::Unknown => Tone::Neutral,
    }
}

fn rerun_says(session: Option<&murdock_core::session::Session>, state: BuildState) -> &'static str {
    match session.map(|s| s.forge.kind()) {
        Some(murdock_core::forge::ProviderKind::GitHub) if state == BuildState::Failed => {
            "Re-run its failed jobs on the same commit"
        }
        Some(murdock_core::forge::ProviderKind::Bitbucket) => "Re-run the pipeline on the same commit",
        _ => "Run it again on the same commit",
    }
}

/// What the first read of a page was to bring, where it failed.
pub(super) fn not_read(t: &Theme, id: &'static str) -> Stateful<Div> {
    muted_line(t, id, "Not read yet")
}

fn muted_line(t: &Theme, id: &'static str, says: &'static str) -> Stateful<Div> {
    Line::new(div().typeset(t, Role::SmallMuted).child(select::label(says))).draw(t, id)
}

impl Main {
    pub(in crate::app) fn t3_group(&self, c: &Change, t: &Theme) -> Option<Div> {
        let repo = self.reading.detail_repo()?;
        let threads = self.t3_threads(repo, c.branch()?);
        if threads.is_empty() {
            return None;
        }
        Some(
            side_group(t, "T3 Code")
                .children(threads.iter().enumerate().map(|(i, thread)| Self::t3_row(t, i, thread))),
        )
    }

    fn t3_row(t: &Theme, i: usize, thread: &murdock_core::t3::Thread) -> crate::ui::Control {
        let link = thread.link.clone();
        Line::new(thread.title.clone())
            .mark(icon::draw(Icon::T3, t.text).size(px(icon::SIZE_SM)))
            .pressed(t, ("t3-thread", i), thread.title.clone())
            .tip(format!("{} · open the thread in T3 Code", thread.title))
            .on_click(move |_, _, cx| cx.open_url(&link))
    }

    pub(in crate::app) fn build_rows_of(
        &self,
        c: &Change,
        order: Vec<usize>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let raise = self.on_context(cx);
        let session = self.detail_session();
        let to_thread = self.front_thread().is_some();
        for (i, b) in order.into_iter().filter_map(|i| Some((i, c.builds.get(i)?))) {
            let url = b.url.clone();
            let again = matches!(b.state, BuildState::Failed | BuildState::Stopped)
                && session.as_ref().is_some_and(|s| s.forge.can_rerun(b));
            let raise = raise.clone();
            let says = [
                Some(format!("{} · {}", b.state.label(), b.name)),
                b.description.clone().map(|d| d.to_string()),
                (!b.updated_on.is_empty()).then(|| when::exact(&b.updated_on)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            let again = again.then(|| {
                hung(
                    button(("build-again", i), "Re-run")
                        .small()
                        .tone(Tone::Accent)
                        .tooltip(rerun_says(session.as_deref(), b.state))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.rerun_build(i, cx))),
                )
            });
            let fix = (to_thread && b.state == BuildState::Failed).then(|| {
                button(("build-t3", i), "Fix in T3")
                    .small()
                    .tooltip("Ask the T3 thread that built this to find why it failed, fix it and commit")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.build_to_thread(i, cx)))
                    .into_any_element()
            });
            let name = b.name.clone();
            let name = if url.is_some() { div().child(name) } else { div().child(select::read(name)) };
            let mut line = Line::new(name)
                .mark(icon::draw(build_icon(b.state), build_tone(b.state).color(t)).size(px(icon::SIZE_SM)))
                .trails(again.into_iter().chain(fix));
            for (k, l) in b.links.iter().enumerate() {
                line = line.under(link_line(t, ("build-link", i * 64 + k), l));
            }
            let raise = move |ev: &gpui::MouseDownEvent, window: &mut gpui::Window, cx: &mut gpui::App| {
                cx.stop_propagation();
                raise(&(MenuFor::Build(i), ev.position), window, cx)
            };
            rows.push(match url {
                Some(url) => line
                    .pressed(t, ("build", i), b.name.clone())
                    .on_mouse_down(MouseButton::Right, raise)
                    .tip(format!("{says} · open the run in a browser"))
                    .on_click(move |_, _, cx| cx.open_url(&url))
                    .into_any_element(),
                None => line
                    .draw(t, ("build", i))
                    .on_mouse_down(MouseButton::Right, raise)
                    .tip(format!("{says} · the host published this run without a link to it"))
                    .into_any_element(),
            });
        }
        rows
    }

    pub(in crate::app) fn tasks_group(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let tasks = &c.tasks;
        if c.opening && !tasks.keys.is_empty() {
            let of = tasks.keys.len();
            return Some(match self.reading.reading_detail() {
                true => super::early::tasks_coming(t, of),
                false => side_group(t, format!("Tasks · {of}")).child(not_read(t, "tasks-not-read")),
            });
        }
        if tasks.is_empty() {
            return None;
        }
        let mut col = side_group(t, format!("Tasks · {}", tasks.issues.len().max(tasks.keys.len())));
        for (i, issue) in tasks.issues.iter().enumerate() {
            let tone = match issue.stage {
                Stage::Todo | Stage::Unknown => Tone::Neutral,
                Stage::Doing => Tone::Info,
                Stage::Done => Tone::Success,
            };
            let says = [
                Some(format!("{} · {}", issue.key, issue.status)),
                issue.kind.clone(),
                issue.assignee.clone(),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            let url = issue.url.clone();
            let status = div()
                .id(("task-status", i))
                .cursor_pointer()
                .child(pill(format!("{} ▾", issue.status), tone))
                .tip(format!("Move {} to another status", issue.key));
            let status = crate::ui::control(t, status)
                .raises(0., t.text)
                .named(gpui::Role::Button, Some(issue.status.clone().into()))
                .on_click(
                    cx.listener(move |this, _: &ClickEvent, window, cx| this.task_status_menu(i, window, cx)),
                );
            col = col.child(
                Line::new(div().font_family(mono()).child(issue.key.clone()))
                    .trail(status)
                    .under(div().truncate().child(issue.summary.clone()))
                    .pressed(t, ("task", i), issue.key.clone())
                    .tip(Tip::of(says).rows([issue.summary.clone(), "Open the task in a browser".into()]))
                    .on_click(move |_, _, cx| cx.open_url(&url)),
            );
        }
        if let (Some(error), Some(links)) = (&tasks.error, &tasks.links) {
            for (i, key) in tasks.keys.iter().enumerate() {
                let url = links.url_for(key);
                col = col.child(
                    Line::new(div().font_family(mono()).child(key.clone()))
                        .trail(pill("not read", Tone::Warning))
                        .pressed(t, ("task-key", i), key.clone())
                        .tip(
                            Tip::of(format!("{key} · the tracker did not answer"))
                                .rows([error.clone(), "Open the task in a browser".into()]),
                        )
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
            }
        }
        Some(col)
    }

    /// The host's builds of the change, failing first and those that passed folded, with the way to read them
    /// again.
    fn builds_group(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        // None will come to a pull request that is closed.
        let open = c.pr.as_ref().is_some_and(|pr| pr.state == murdock_core::forge::PrState::Open);
        if c.is_commit() || (!open && c.builds.is_empty()) {
            return None;
        }
        let rank = |s: BuildState| match s {
            BuildState::Failed | BuildState::Stopped => 0,
            BuildState::Running => 1,
            BuildState::Unknown => 2,
            BuildState::Passed => 3,
        };
        let mut order: Vec<usize> = (0..c.builds.len()).collect();
        order.sort_by_key(|&i| rank(c.builds[i].state));
        let passed = c.builds.iter().filter(|b| b.state == BuildState::Passed).count();
        let folded = left_out(0, passed);
        let last = order.split_off(order.len() - folded);
        let mut rows = self.build_rows_of(c, order, t, cx);
        if folded > 0 {
            let shown = c.whole.contains(&Long::PassedBuilds);
            let ink = build_tone(BuildState::Passed).color(t);
            let says = format!("{folded} passed");
            let fold = Line::new(says.clone())
                .mark(icon::draw(build_icon(BuildState::Passed), ink).size(px(icon::SIZE_SM)))
                .folds(t, "builds-passed", says, shown)
                .tip(if shown { "List fewer" } else { "List the builds that passed" })
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.flip_whole(Long::PassedBuilds, cx)));
            rows.push(fold.into_any_element());
            if shown {
                rows.extend(self.build_rows_of(c, last, t, cx));
            }
        }
        let reread = c.pr.is_some().then(|| {
            let asking = self.reads_builds();
            button("reread-builds", "")
                .icon(Icon::Refresh)
                .small()
                .disabled(asking)
                .tooltip(if asking { "Reading the builds…" } else { "Read the builds again" })
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.reread_builds(cx)))
                .into_any_element()
        });
        if c.opening && rows.is_empty() && self.reading.reading_detail() {
            return Some(self.builds_coming(t));
        }
        let none = rows
            .is_empty()
            // A row like one with a build, so the first to begin moves nothing.
            .then(|| match c.opening {
                true => not_read(t, "no-builds"),
                false => muted_line(t, "no-builds", "No builds"),
            });
        Some(side_group_with(t, "Builds", reread).children(rows).children(none))
    }

    fn side_groups(
        &self,
        c: &Change,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl Iterator<Item = (Half, Div)> + use<> {
        let rules = self.lists_rules(c).then(|| self.rule_rows(c, t, cx));
        let stacked = match (self.reading.detail_repo(), c.branch()) {
            (Some(repo), Some(branch)) => self.chain_shown(repo, branch).len() > 1,
            _ => false,
        };
        let (stack, rules) = match stacked {
            true => (self.stack_ladder(c, rules, t, cx), None),
            false => (None, rules.map(|rows| side_group(t, "Merge rules").child(rows))),
        };
        Groups {
            reviewers: self.reviewers_group(c, t, cx),
            stack,
            rules,
            builds: self.builds_group(c, t, cx),
            tasks: self.tasks_group(c, t, cx),
            code: self.code_group(c, t, cx),
            t3: self.t3_group(c, t),
            tags: self.tags_group(c, t, cx),
        }
        .in_order()
    }

    /// The list right of the text, in a scroll of its own: one heading per group, parted by space, never a rule.
    pub(in crate::app) fn pr_side(
        &self,
        c: &Change,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> crate::scroll::Area {
        let groups = self.side_groups(c, t, cx).map(|(_, group)| group);
        let groups = div().flex().flex_col().gap(px(SECTION_GAP)).children(groups);
        crate::scroll::y(div().id("pr-side"))
            .flex()
            .flex_col()
            .flex_none()
            .w(px(page::SIDE_W + 2. * ROOM))
            .mx(px(-ROOM))
            .px(px(ROOM))
            .pt(px(super::read::TOP))
            .pb_6()
            .type_size(crate::typo::Size::Small)
            .child(select::plain_page(select::column::SIDE, groups))
    }

    /// The list under the text, in two columns where each is wide enough.
    pub(super) fn list_under(
        &self,
        c: &Change,
        stand: &page::Stand,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let groups = self.side_groups(c, t, cx);
        let column = || div().flex().flex_col().gap(px(SECTION_GAP));
        let list = div()
            .relative()
            .flex()
            .items_start()
            .type_size(crate::typo::Size::Small)
            .child(self.scrolled_to(&self.reading.nav.to_list, super::read::TOP));
        let page = select::Page::new(select::column::SIDE);
        let Some(half) = stand.halves() else {
            let all = column().w_full().children(groups.map(|(_, group)| group));
            return list.child(page.reads(all));
        };
        let (mut left, mut right) = (column().flex_none().w(px(half)), column().flex_none().w(px(half)));
        for (at, group) in groups {
            match at {
                Half::Left => left = left.child(group),
                Half::Right => right = right.child(group),
            }
        }
        list.gap(px(page::HALVES_GAP)).child(page.reads(left)).child(page.reads(right))
    }
}

fn link_line(t: &Theme, id: impl Into<ElementId>, l: &RunLink) -> crate::ui::Control {
    let url = l.url.clone();
    let says = match l.title.is_empty() {
        false => l.title.clone(),
        true if url.contains("claude.ai/") => "Claude artifact".to_string(),
        true => url.split("://").nth(1).unwrap_or(&url).to_string(),
    };
    let name = Some(says.clone().into());
    crate::ui::control_row(t, div().id(id))
        .named(gpui::Role::Link, name)
        .flex()
        .items_center()
        .gap_1()
        .min_w_0()
        .cursor_pointer()
        .text_color(Tone::Accent.color(t))
        .hover(|s| s.text_decoration_1())
        .child(icon::draw(Icon::External, Tone::Accent.color(t)).size(px(icon::SIZE_SM)))
        .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(says))
        .tip(l.url.clone())
        .on_click(move |_, _, cx| cx.open_url(&url))
}

/// The side column's rows measured as gpui lays them out: words start at the column's edge or one
/// mark in, whatever the mark, lines under them start with them, and controls end at the right edge.
#[cfg(test)]
mod measure {
    use super::*;
    use crate::app::{state::RulesHeld, tabs::DetailKey};
    use crate::ui::dot;
    use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, Window};
    use murdock_core::forge::Build;
    use murdock_core::forge::RunLink;
    use murdock_core::forge::rules::{Answer, Check, MergeRules, Rule, Standing};
    use murdock_core::tracker::Issue;
    use std::cell::RefCell;

    thread_local! {
        static DREW: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    /// Notes each row a frame draws, so a test measures every one of them.
    pub(super) fn drew(id: &gpui::ElementId) {
        DREW.with(|d| d.borrow_mut().push(id.to_string()));
    }

    fn drawn() -> Vec<String> {
        let mut rows = DREW.with(|d| std::mem::take(&mut *d.borrow_mut()));
        rows.sort();
        rows.dedup();
        rows
    }

    fn of(cx: &mut VisualTestContext, part: &str, row: &str) -> Option<Bounds<Pixels>> {
        cx.debug_bounds(Box::leak(format!("side-{part} {row}").into_boxed_str()))
    }

    /// Every row drawn: its words at the column's edge or one mark in, what hangs under it from its
    /// words, its controls flush with the column's right edge. Returns how many rows it measured.
    fn every_row_on_the_edges(cx: &mut VisualTestContext) -> usize {
        let column = cx.debug_bounds("column").expect("the column");
        let rows = drawn();
        for row in &rows {
            let words = of(cx, "words", row).unwrap_or_else(|| panic!("{row}: its words"));
            let from = f32::from(words.left() - column.left());
            let edge = if row.starts_with("reviewer") { FACE + 8. } else { INDENT };
            assert!(from == 0. || from == edge, "{row}: words at {from}, not 0 or {edge}");
            if let Some(under) = of(cx, "under", row) {
                assert_eq!(
                    f32::from(under.left() - column.left()),
                    from,
                    "{row}: the line under starts with the words"
                );
            }
            if let Some(trail) = of(cx, "trail", row) {
                assert_eq!(trail.right(), column.right(), "{row}: controls end at the column's edge");
            }
            assert!(f32::from(words.size.height) >= LINE_H, "{row}");
        }
        rows.len()
    }

    struct One(usize);

    impl Render for One {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let t = Theme::of(window);
            let run = || button("run", "Run").small().tone(Tone::Accent);
            let line = match self.0 {
                0 => {
                    Line::new("deploy-preview").mark(icon::draw(Icon::Passed, t.text).size(px(icon::SIZE_SM)))
                }
                1 => Line::new("e2e").mark(dot(t.text_muted)).trail(run()).under("running…"),
                2 => Line::new("e2e")
                    .mark(dot(t.text_muted))
                    .trail(button("redo", "").icon(Icon::Refresh).small()),
                3 => Line::new("PAY-412")
                    .trail(pill("In Review ▾", Tone::Info))
                    .under("Stop one workspace from slowing usage"),
                4 => Line::new(
                    "Changes requested by Jonas Berg must be resolved before it merges, every one of them",
                )
                .mark(dot(t.text_muted))
                .wrap(),
                _ => Line::new("test")
                    .mark(icon::draw(Icon::Failed, t.text).size(px(icon::SIZE_SM)))
                    .trail(run())
                    .trail(button("fix", "Fix in T3").small()),
            };
            div().debug_selector(|| "column".into()).w(px(page::SIDE_W)).child(line.draw(t, "row"))
        }
    }

    #[gpui::test]
    fn every_kind_of_side_row_starts_its_words_and_ends_its_controls_on_shared_edges(
        cx: &mut TestAppContext,
    ) {
        for kind in 0..6 {
            let cx = &mut cx.clone();
            drawn();
            let (_, cx) = cx.add_window_view(|_, _| One(kind));
            cx.run_until_parked();
            assert_eq!(every_row_on_the_edges(cx), 1, "row {kind}");
            let words = of(cx, "words", "row").unwrap();
            let column = cx.debug_bounds("column").unwrap();
            assert_eq!(
                f32::from(words.left() - column.left()),
                if kind == 3 { 0. } else { INDENT },
                "row {kind}"
            );
        }
    }

    /// A pull request with what the side column lists: builds, one with links, tasks, files changed.
    fn change() -> Change {
        let mut c = crate::change::tests::pr_change_of(
            "diff --git a/src/limits.rs b/src/limits.rs\n--- a/src/limits.rs\n+++ b/src/limits.rs\n@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n",
            Vec::new(),
        );
        let build = |name: &str, state, links: Vec<RunLink>| Build {
            name: name.into(),
            state,
            url: Some(format!("https://ci.example/{name}")),
            description: None,
            updated_on: "2026-12-01".into(),
            links,
            ran_on: None,
        };
        let issue = |key: &str, status: &str, stage| Issue {
            key: key.into(),
            summary: "Stop one workspace from slowing usage for all".into(),
            status: status.into(),
            stage,
            kind: None,
            assignee: None,
            url: format!("https://tracker.example/{key}"),
        };
        c.builds = vec![
            build(
                "deploy-preview",
                BuildState::Running,
                vec![RunLink { url: "https://preview.example/412".into(), title: "preview-412".into() }],
            ),
            build("test", BuildState::Failed, vec![]),
            build("lint", BuildState::Passed, vec![]),
        ];
        c.tasks = crate::session::Tasks {
            keys: vec!["PAY-412".into(), "PAY-411".into()],
            issues: vec![issue("PAY-412", "In Review", Stage::Doing), issue("PAY-411", "Done", Stage::Done)],
            ..Default::default()
        };
        c
    }

    struct Page {
        main: Entity<Main>,
        change: Change,
    }

    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let t = Theme::of(window);
            let c = &self.change;
            let side = self.main.update(cx, |m, cx| m.pr_side(c, t, cx).into_any_element());
            div().debug_selector(|| "column".into()).w(px(page::SIDE_W)).h(px(2400.)).child(side)
        }
    }

    #[gpui::test]
    fn the_pages_side_column_puts_every_rows_words_on_its_two_edges(cx: &mut TestAppContext) {
        let mut first = cx.clone();
        first.update(crate::field::init);
        let (main, app) = first.add_window_view(Main::new);
        app.run_until_parked();
        main.update(app, |m, _| {
            let key = DetailKey::Pr { repo: 0, id: 7 };
            m.reading.detail_key = Some(key.clone());
            let rules = MergeRules {
                checks: vec![
                    Check { blocks: true, ..Check::new(Rule::Approvals, Standing::Unmet) },
                    Check::new(Rule::Conflicts, Standing::Met),
                    Check::new(Rule::Builds, Standing::Met),
                ],
                ..Default::default()
            };
            m.reading.rules.push((
                (0, 7),
                RulesHeld { answer: Some(Answer::of(Some(rules))), met_open: true, ..Default::default() },
            ));
        });
        drawn();
        let mut second = cx.clone();
        let (_, cx) = second.add_window_view(|_, _| Page { main: main.clone(), change: change() });
        cx.run_until_parked();
        let rows = DREW.with(|d| d.borrow().clone());
        for want in ["build-0", "build-1", "build-2", "rules-met", "rule-0", "rule-1", "rule-2", "task-0"] {
            assert!(rows.iter().any(|r| r == want), "{want} is drawn as a Line; drawn: {rows:?}");
        }
        assert!(of(cx, "under", "build-0").is_some(), "the preview link hangs under its build");
        assert!(every_row_on_the_edges(cx) >= 9, "the column lists its sections: {rows:?}");
    }
}
