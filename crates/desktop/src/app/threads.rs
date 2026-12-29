use super::{Load, Main, Pane, tabs::DetailKey};
use crate::field::Outside as _;
use crate::off::Off;
use crate::rule::{Parts, Ruled as _, Side};
use crate::typo::{Role, Size, Typeset};
use crate::{
    change::{Change, Long, Show, Thread, new_mark, reply_count, step_thread, threads},
    icon::Icon,
    theme::{Theme, mono},
    ui::{Tips, avatar, button, meta},
};
use gpui::prelude::*;
use gpui::{
    AnyElement, Bounds, ClickEvent, Context, Div, FocusHandle, FontWeight, Pixels, ScrollHandle,
    SharedString, Stateful, Window, canvas, div, px,
};
use murdock_kit::list::{self, List, Step};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

const LIST_W: f32 = 320.;
pub(super) const PAGE: usize = 0;
const LIST: usize = 1;

/// Threads, and where each is.
type Drawn = Vec<(u64, Bounds<Pixels>)>;
/// A thread, and where its top is.
type At = (u64, Pixels);

pub(super) struct Nav {
    pub(super) on: Option<DetailKey>,
    show: Show,
    /// The page `show` was picked on: the next one shows all of its threads.
    show_of: Option<DetailKey>,
    pub(super) at: Cell<Option<u64>>,
    keys: bool,
    /// The answer to the thread at `at`, for a key that goes there.
    answer: FocusHandle,
    scroll: ScrollHandle,
    to_card: Rc<Cell<bool>>,
    /// Asked for: the side's list, where it is under the text.
    pub(super) to_list: Rc<Cell<bool>>,
    /// Where the threads were drawn, down what is scrolled: those on the page, and those in the list beside the code.
    drawn: [Rc<RefCell<Drawn>>; 2],
    /// A thread that is to stay where it stood.
    stays: [Rc<Cell<Option<At>>>; 2],
}

/// The threads as they stood before the page has others.
pub(super) struct Stood {
    all: Option<Rc<Vec<Thread>>>,
    at: Option<u64>,
    /// From the one at the top of what is scrolled down, once that far.
    seen: [Vec<At>; 2],
}

impl Nav {
    pub(super) fn new(cx: &gpui::App) -> Self {
        Self {
            on: None,
            show: Show::All,
            show_of: None,
            at: Cell::default(),
            keys: false,
            answer: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            to_card: Rc::default(),
            to_list: Rc::default(),
            drawn: Default::default(),
            stays: Default::default(),
        }
    }

    /// The threads, and where they are down the window.
    pub(super) fn drawn(&self, on: usize, scroll: &ScrollHandle) -> Drawn {
        let down = gpui::point(px(0.), scroll.offset().y);
        self.drawn[on].borrow().iter().map(|(id, at)| (*id, *at + down)).collect()
    }
}

impl super::state::OnScreen {
    pub(super) fn threads(&self, c: &Change) -> Rc<Vec<Thread>> {
        let mut held = self.threads_read.borrow_mut();
        match &*held {
            Some((rows, read)) if std::sync::Arc::ptr_eq(rows, &c.rows) => read.clone(),
            before => {
                let read = Rc::new(threads(c));
                if let (Some((_, before)), Some(id)) = (before, self.nav.at.get())
                    && let Some(was) = before.iter().position(|th| th.id == id)
                {
                    let show = self.threads_shown();
                    let now = |ix: usize| {
                        let at = read.iter().position(|th| th.id == before[ix].id);
                        at.filter(|at| ix == was || show.takes(&read[*at]))
                    };
                    self.nav.at.set(list::kept(was, before.len(), now).map(|ix| read[ix].id));
                }
                *held = Some((c.rows.clone(), read.clone()));
                read
            }
        }
    }

    pub(super) fn threads_stood(&self) -> Stood {
        let scrolls = [&self.detail_view.overview, &self.nav.scroll];
        let seen = |on: usize| {
            let (drawn, view) = (self.nav.drawn(on, scrolls[on]), scrolls[on].bounds());
            let past = drawn.first().is_some_and(|(_, first)| first.top() < view.top());
            let under = drawn.iter().filter(|(_, at)| past && at.bottom() > view.top());
            under.map(|(id, at)| (*id, at.top())).collect()
        };
        let all = self.threads_read.borrow().as_ref().map(|(_, all)| all.clone());
        Stood { all, at: self.nav.at.get(), seen: [seen(PAGE), seen(LIST)] }
    }

    /// The comment shown as `sent` is `id` at the host: its thread stays open, and the one stepped to.
    pub(super) fn comment_landed(&mut self, sent: u64, id: u64) {
        if self.thread_open == Some(sent) {
            self.thread_open = Some(id);
        }
        if self.nav.at.get() == Some(sent) {
            self.nav.at.set(Some(id));
        }
    }

    pub(super) fn listing_threads(&self) -> bool {
        self.pane != Pane::Overview && self.nav.on.is_some() && self.nav.on == self.detail_key
    }

    /// The keys walk the list of threads.
    pub(super) fn in_threads(&self) -> bool {
        self.nav.keys && self.listing_threads()
    }

    /// Whether the list has no room beside the code, also while the page is in front, which is wider.
    pub(super) fn list_is_over(&self) -> bool {
        self.code_w() - LIST_W < super::home::PAGE_MIN
    }

    /// Which threads are listed, beside the code or under the text.
    pub(super) fn threads_shown(&self) -> Show {
        if self.nav.show_of == self.detail_key { self.nav.show } else { Show::All }
    }

    fn walked(&self) -> Show {
        let listed = self.listing_threads() || self.pane == Pane::Overview;
        match self.threads_shown() {
            Show::All if !self.listing_threads() => Show::Open,
            show if listed => show,
            _ => Show::Open,
        }
    }
}

impl Main {
    /// The page has other threads than `was`: what is on the screen stays there, and what is selected in one.
    pub(super) fn threads_stay(&mut self, was: Stood) {
        use crate::select::{Place, Selection, Spot, column, part};
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let now = self.reading.threads(c);
        let show = self.reading.threads_shown();
        let listed = |all: &[Thread], at| -> Vec<(u64, Vec<u64>)> {
            let its = |th: &Thread| (th.id, th.comments.iter().map(|x| x.id).collect());
            list_of(all, show, at).into_iter().map(|(_, th)| its(th)).collect()
        };
        let shown = listed(&now, self.reading.nav.at.get());
        for (on, seen) in was.seen.iter().enumerate() {
            let there = seen.iter().find(|(id, _)| shown.iter().any(|(now, _)| now == id));
            self.reading.nav.stays[on].set(there.copied());
        }
        let Some(before) = was.all.filter(|_| self.code.selection.is_some()) else { return };
        let before = listed(&before, was.at);
        let stands = |at: Place| {
            if at.part != part::THREAD {
                return Some(at);
            }
            let (nth, n) = part::of_thread(at.item);
            let (id, says) = before.get(nth)?;
            let nth = shown.iter().position(|(now, _)| now == id)?;
            let n = shown[nth].1.iter().position(|now| Some(now) == says.get(n))?;
            Some(Place { item: part::in_thread(nth, n), ..at })
        };
        let Some(sel) = self.code.selection.filter(|s: &Selection| s.column == column::PAGE) else { return };
        let ends = <[Spot; 2]>::from(sel.ends());
        let both = stands(ends[0].at).zip(stands(ends[1].at));
        let Some((first, _)) = both.filter(|(a, b)| (a.item, a.line) <= (b.item, b.line)) else {
            return self.drop_selection();
        };
        let to = |at: Spot| Spot { at: stands(at.at).unwrap_or(first), ..at };
        self.code.selection = Some(sel.moved(to));
        self.code.in_texts = self.code.in_texts.take().map(|(_, says)| (ends.map(to), says));
    }

    /// Laid over a thread: it is known where it is drawn, and one that is to stay is scrolled back to where it stood.
    fn stands_at(&self, id: u64, on: usize) -> impl IntoElement + use<> {
        let nav = &self.reading.nav;
        let (drawn, stays) = (nav.drawn[on].clone(), nav.stays[on].clone());
        let scroll = [&self.reading.detail_view.overview, &nav.scroll][on].clone();
        canvas(
            move |at, window, _| {
                drawn.borrow_mut().push((id, at - gpui::point(px(0.), scroll.offset().y)));
                let Some((_, top)) = stays.get().filter(|(stays, _)| *stays == id) else { return };
                stays.set(None);
                if top != at.top() {
                    let now = scroll.offset();
                    scroll.set_offset(gpui::point(now.x, (now.y + top - at.top()).min(px(0.))));
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    /// The list beside the code.
    pub(super) fn toggle_threads(&mut self, cx: &mut Context<Self>) {
        let nav = &mut self.reading.nav;
        match nav.on.is_some() && nav.on == self.reading.detail_key {
            true => nav.on = None,
            false => {
                nav.on = self.reading.detail_key.clone();
                nav.keys = true;
            }
        }
        crate::frames::notify(cx);
    }

    pub(super) fn leave_threads(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.reading.listing_threads() {
            return false;
        }
        match std::mem::replace(&mut self.reading.nav.keys, true) || self.reading.list_is_over() {
            true => self.toggle_threads(cx),
            false => crate::frames::notify(cx),
        }
        true
    }

    pub(super) fn step_list(&mut self, step: Step, cx: &mut Context<Self>) -> bool {
        if !self.reading.in_threads() {
            return false;
        }
        let Some(Load::Ready(c)) = self.reading.detail() else { return false };
        let all = self.reading.threads(c);
        let (show, at) = (self.reading.threads_shown(), self.reading.nav.at.get());
        let shown = list_of(&all, show, at);
        let (stands, seen) = list::laid(&self.reading.nav.scroll, |ix| child_of(&shown, ix));
        let rows = List { len: shown.len(), lands: &|ix| show.takes(shown[ix].1), stands: &stands, seen };
        if let Some(to) = rows.step(shown.iter().position(|(_, th)| Some(th.id) == at), step) {
            self.reading.nav.at.set(Some(shown[to].1.id));
            self.scroll_list(&all);
        }
        crate::frames::notify(cx);
        true
    }

    pub(super) fn take_thread(&mut self, cx: &mut Context<Self>) -> bool {
        let nav = &self.reading.nav;
        match nav.at.get().filter(|_| self.reading.in_threads()) {
            Some(id) => self.open_thread(id, cx),
            None => return false,
        }
        true
    }

    /// Whether there was one to go to.
    pub(super) fn step_thread(&mut self, forward: bool, cx: &mut Context<Self>) -> bool {
        let Some(Load::Ready(c)) = self.reading.detail().filter(|_| !self.covered()) else { return false };
        let all = self.reading.threads(c);
        let to = step_thread(&all, self.reading.walked(), self.reading.nav.at.get(), forward);
        to.inspect(|id| self.open_thread(*id, cx)).is_some()
    }

    /// The keyboard goes along, on the thread's answer.
    pub(super) fn step_thread_by_key(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.step_thread(forward, cx) {
            window.focus(&self.reading.nav.answer.clone(), cx);
        }
    }

    /// The keyboard's place in the answer to this thread, if it is the one gone to last.
    pub(super) fn answer_keys(&self, thread: u64) -> Option<&FocusHandle> {
        let nav = &self.reading.nav;
        (nav.at.get() == Some(thread)).then_some(&nav.answer)
    }

    pub(super) fn answer_in_code(&self, c: &Change) -> Option<(usize, FocusHandle)> {
        let thread = self.reading.nav.at.get()?;
        Some((c.row_of(thread)?, self.answer_keys(thread)?.clone()))
    }

    fn scroll_list(&self, all: &[Thread]) {
        let nav = &self.reading.nav;
        let shown = list_of(all, self.reading.threads_shown(), nav.at.get());
        if let Some(ix) = shown.iter().position(|(_, th)| Some(th.id) == nav.at.get()) {
            nav.scroll.scroll_to_item(child_of(&shown, ix));
        }
    }

    pub(super) fn open_thread(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let all = self.reading.threads(c);
        let Some(th) = all.iter().find(|th| th.comments.iter().any(|x| x.id == id)) else { return };
        let (root, on_code) = (th.id, th.line.is_some());
        let folded = th.comments[th.between()].iter().any(|x| x.id == id);
        if let Some(Load::Ready(c)) = self.reading.detail_mut().filter(|_| folded) {
            c.whole.insert(Long::Answers(root));
        }
        self.reading.nav.at.set(Some(root));
        self.reading.nav.keys = false;
        self.reading.nav.to_card.set(false);
        if self.reading.list_is_over() {
            self.reading.nav.on = None;
        }
        self.scroll_list(&all);
        if !on_code || self.threads_in_place() {
            if matches!(self.composer_slot(), Some(super::writing::Slot::Thread(_))) {
                self.fold_composer(cx);
            }
            self.unfold_thread(root);
            self.shows_thread(Some(root));
            if self.reading.pane != Pane::Overview {
                self.reading.show_pane(Pane::Overview, cx);
            }
            self.uncover_page(cx);
            self.reading.nav.to_card.set(true);
            return crate::frames::notify(cx);
        }
        self.unfold_thread(root);
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let Some(line) = c.line_over(root) else { return };
        self.goto_row(line, cx);
        if let Some((c, _)) = self.reading.front()
            && let Some(head) = c.row_of(root)
        {
            let lines = c.lines_of(root);
            self.reading.light_box(head, cx);
            let view = &mut self.reading.detail_view;
            view.lit = std::sync::Arc::new(view.lit.iter().copied().chain(lines).collect());
        }
    }

    /// Whether every thread is read under the text of its page, also one on a line of the code.
    pub(super) fn threads_in_place(&self) -> bool {
        self.reading.pane == Pane::Overview
    }

    /// A thread on its line of the code.
    pub(super) fn show_in_code(&mut self, id: u64, cx: &mut Context<Self>) {
        self.reading.fill_pane(true);
        self.open_thread(id, cx);
    }

    pub(super) fn stands_on_page(&self, th: &Thread) -> impl IntoElement + use<> {
        self.stands_at(th.id, PAGE)
    }

    fn unfold_thread(&mut self, root: u64) {
        self.lay_front(|c| c.unfold(root, true));
        // The person goes to it: what was on the screen does not hold the page.
        self.reading.nav.stays.iter().for_each(|stays| stays.set(None));
    }

    pub(super) fn scrolled_to_card(&self) -> impl IntoElement + use<> {
        self.scrolled_to(&self.reading.nav.to_card, 0.)
    }

    /// Laid over an element: once `asked`, the page scrolls until it is under the window's top by `air`.
    /// One all in view stays where it is.
    pub(super) fn scrolled_to(&self, asked: &Rc<Cell<bool>>, air: f32) -> impl IntoElement + use<> {
        let (page, asked) = (self.reading.detail_view.overview.clone(), asked.clone());
        canvas(
            move |card, window, _| {
                let seen = page.bounds();
                let whole = card.top() >= seen.top() && card.bottom() <= seen.bottom();
                if !asked.take() || whole {
                    return;
                }
                let at = page.offset();
                let to = at.y + seen.top() + px(air) - card.top();
                page.set_offset(gpui::point(at.x, to.clamp(-page.max_offset().y, px(0.))));
                window.request_animation_frame();
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    /// What is selected in a thread goes with it.
    fn shows_thread(&mut self, root: Option<u64>) {
        if std::mem::replace(&mut self.reading.thread_open, root) != root {
            self.drop_thread_selection();
        }
    }

    fn drop_thread_selection(&mut self) {
        use crate::select::{Selection, column, part};
        let in_them = |s: Selection| s.column == column::PAGE && s.ends().1.at.part == part::THREAD;
        if self.code.selection.is_some_and(in_them) {
            self.drop_selection();
        }
    }

    pub(super) fn flip_whole(&mut self, list: Long, cx: &mut Context<Self>) {
        if let Some(Load::Ready(c)) = self.reading.detail_mut() {
            c.flip_whole(list);
        }
        if matches!(list, Long::Answers(_)) {
            self.drop_thread_selection();
        }
        crate::frames::notify(cx);
    }

    pub(super) fn close_thread(&mut self, cx: &mut Context<Self>) {
        if matches!(self.composer_slot(), Some(super::writing::Slot::Thread(_))) {
            self.fold_composer(cx);
        }
        self.shows_thread(None);
        crate::frames::notify(cx);
    }

    /// Over the code alone: the page itself has the threads under its text.
    pub(super) fn thread_controls(&self, c: &Change, cx: &mut Context<Self>) -> Option<Div> {
        let all = self.reading.threads(c);
        c.pr.as_ref().filter(|_| !all.is_empty())?;
        let (listing, show, at) =
            (self.reading.listing_threads(), self.reading.walked(), self.reading.nav.at.get());
        let here = at.filter(|_| !listing).and_then(|id| all.iter().position(|th| th.id == id));
        let walk = here.map(|ix| {
            let taken =
                |some: &[Thread]| some.iter().filter(|th| show.takes(th) || Some(th.id) == at).count();
            let arrow = |name: &'static str, icon, says: &'static str, forward: bool| {
                let act = if forward { "next-thread" } else { "prev-thread" };
                button(name, "")
                    .icon(icon)
                    .small()
                    .shortcut(act)
                    .tooltip(says)
                    .disabled(step_thread(&all, show, at, forward).is_none())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.step_thread(forward, cx);
                    }))
            };
            let place = format!("{} of {}", taken(&all[..=ix]), taken(&all));
            div()
                .flex()
                .items_center()
                .child(arrow("thread-prev", Icon::ChevronLeft, "Previous thread", false))
                .child(div().type_size(Size::Small).child(place))
                .child(arrow("thread-next", Icon::ChevronRight, "Next thread", true))
        });
        let list = button("threads", "Threads")
            .small()
            .selected(listing)
            .tooltip("Every thread on this pull request")
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_threads(cx)));
        Some(div().flex().flex_shrink_0().items_center().gap_1().children(walk).child(list))
    }

    pub(super) fn beside_threads(&self, page: Div, t: &Theme, cx: &mut Context<Self>) -> Div {
        let column = match self.reading.detail() {
            Some(Load::Ready(c)) if self.reading.listing_threads() => self.thread_column(c, t, cx),
            _ => return page,
        };
        let over = self.reading.list_is_over();
        let page = div().flex().flex_col().flex_1().min_w_0().min_h_0().child(page);
        div()
            .relative()
            .flex()
            .flex_1()
            .min_h_0()
            .child(page)
            // Beside the code, the code's own edge parts them.
            .child(column.when(over, |d| {
                let d = d.absolute().top_0().bottom_0().right_0().occlude();
                d.rule(Side::Left, Parts::Panes, t.border)
            }))
    }

    fn thread_column(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Div {
        let all = self.reading.threads(c);
        let show = self.reading.threads_shown();
        let open = all.iter().filter(|th| th.open()).count();
        let head = div()
            .flex()
            .items_center()
            .gap_2()
            .pl_3()
            .pr_2()
            .pt_2()
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text)
                    .child(crate::select::label("Threads")),
            )
            .child(meta(t, format!("{open} open")))
            .child(div().flex_1())
            .child(
                button("threads-close", "")
                    .icon(Icon::Close)
                    .small()
                    .shortcut("back")
                    .tooltip("Close the list")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_threads(cx))),
            );
        let filters = Show::EACH.map(|each| {
            button(each.name(), each.name()).small().strong(each == show).selected(each == show).on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.reading.nav.keys = true;
                    this.show_threads(each, cx);
                }),
            )
        });
        let (rows, n) = self.thread_rows(None, &all, t, cx);
        let none = (n == 0).then(|| {
            div().p_3().typeset(t, Role::SmallFaint).child(crate::select::label("No matching threads."))
        });
        let drafts = match show {
            Show::All => self.loose_drafts(c, t, cx),
            _ => Vec::new(),
        };
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(LIST_W))
            .h_full()
            .bg(t.background)
            .type_size(Size::Small)
            // not a menu: the list stays, and only its lit row goes out.
            .on_press_outside(cx.listener(|this, _, _, cx| {
                if std::mem::take(&mut this.reading.nav.keys) {
                    crate::frames::notify(cx);
                }
            }))
            .child(head)
            .child(div().flex().flex_shrink_0().gap_1().px_2().py_2().children(filters))
            .child(
                crate::scroll::y(div().id("threads-list"))
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .rule(Side::Top, Parts::Bar, t.border_variant)
                    .track(&self.reading.nav.scroll)
                    .children(rows)
                    .children(none)
                    .children(drafts)
                    .child(div().h_2().flex_shrink_0()),
            )
    }

    pub(super) fn show_threads(&mut self, show: Show, cx: &mut Context<Self>) {
        self.drop_thread_selection();
        self.reading.nav.show = show;
        self.reading.nav.show_of = self.reading.detail_key.clone();
        crate::frames::notify(cx);
    }

    /// The threads' rows, by file. On a page, `page`, the one that is open is read in its place.
    pub(super) fn thread_rows(
        &self,
        page: Option<&Change>,
        all: &[Thread],
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, usize) {
        let nav = &self.reading.nav;
        let show = self.reading.threads_shown();
        let shown = list_of(all, show, nav.at.get());
        nav.drawn[if page.is_some() { PAGE } else { LIST }].borrow_mut().clear();
        let n = shown.len();
        let mut out = Vec::new();
        for (nth, (title, th)) in shown.into_iter().enumerate() {
            out.extend(title.map(|says| {
                let title = div().flex_shrink_0().px_3().pt_3().pb_1().min_w_0().typeset(t, Role::Meta);
                match &th.file {
                    Some((path, _)) => title
                        .font_family(mono())
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .id(("threads-file", th.comments[0].head))
                        .tip(path.clone())
                        .child(crate::select::read(says))
                        .into_any_element(),
                    None => title.child(crate::select::label(says)).into_any_element(),
                }
            }));
            out.push(match page {
                Some(c) if self.reads_thread(th) => {
                    self.opened_thread(c, (nth, th), t, cx).into_any_element()
                }
                _ => self.thread_row(th, page.map(|_| nth), t, cx).into_any_element(),
            });
        }
        (out, n)
    }

    /// Open on the page: pressed, or being answered.
    fn reads_thread(&self, th: &Thread) -> bool {
        let written = match self.composer_slot() {
            Some(super::writing::Slot::Thread(row)) => th.comments.iter().any(|x| x.head == row),
            _ => false,
        };
        written || self.reading.thread_open == Some(th.id)
    }

    /// A thread in short: a press opens it. `on_page` is which one it is of those under the page's text, whose
    /// words are the page's own to select, and whose first comment shows its pictures.
    fn thread_row(
        &self,
        th: &Thread,
        on_page: Option<usize>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        use crate::select::{self, Place, Said, Tie, column, part};
        let (on_text, me) = (self.on_select(cx), cx.entity());
        let opens: super::Handler<()> = {
            let (id, me) = (th.id, me.clone());
            std::sync::Arc::new(move |_, _, cx| me.update(cx, |this, cx| this.open_thread(id, cx)))
        };
        let words = |line: usize, says: SharedString, tie: Tie| match on_page {
            Some(nth) => {
                let within =
                    select::Within { column: column::PAGE, sel: self.code.selection.as_ref(), on: &on_text };
                let at = Place::new(part::THREAD, part::in_thread(nth, 0), line);
                let prose = crate::inline::Prose::plain(says.clone());
                let said = Said { tie, ..says.into() };
                select::written_with(t, within, (at, said), &prose, Some(opens.clone())).cursor_pointer()
            }
            None => div().child(says),
        };
        let (id, first) = (th.id, &th.comments[0]);
        let last = th.comments.last().unwrap_or(first);
        let nav = &self.reading.nav;
        let here = nav.at.get() == Some(id) && on_page.is_none();
        let quiet = th.resolved;
        let who = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                words(0, first.author.clone(), Tie::Apart)
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if quiet { t.text_muted } else { t.text }),
            )
            .children(th.new.then(|| new_mark(t)))
            .child(div().flex_1())
            .child(
                div()
                    .id(("thread-age", first.head))
                    .flex_shrink_0()
                    .typeset(t, Role::Meta)
                    .tip(last.exact.clone())
                    .child(words(1, last.when.clone(), Tie::Space)),
            );
        let pictures: Vec<_> = th
            .pictures
            .iter()
            .filter(|_| on_page.is_some() && !quiet)
            .filter_map(|(n, b)| {
                let (n, crate::markdown::Block::Picture { url, fallback, caption, .. }) = (*n, b) else {
                    return None;
                };
                let caption = caption.clone().map(|says| meta(t, select::label(says)).whitespace_normal());
                let framed =
                    |shown: super::writing::Shown| self.comment_shows((first.id, n), url, shown, t, cx);
                let line = |p: &crate::inline::Prose| {
                    let within = select::Within {
                        column: column::PAGE,
                        sel: self.code.selection.as_ref(),
                        on: &on_text,
                    };
                    let item = part::in_thread(on_page.unwrap_or_default(), 0);
                    let said = Said { tie: Tie::Line, ..p.text.clone().into() };
                    select::written(t, within, (Place::new(part::THREAD, item, part::SAYS + 1 + n), said), p)
                };
                Some(
                    super::writing::comment_picture(t, (url, fallback), Some(framed), line).children(caption),
                )
            })
            .collect();
        let only = !pictures.is_empty()
            && [crate::change::PICTURE, crate::change::RECORDING].contains(&th.says.as_ref());
        let says = words(part::SAYS, th.says.clone(), Tie::Line)
            .line_clamp(2)
            .text_ellipsis()
            .text_color(if quiet { t.text_muted } else { t.text });
        let state = match (th.pending(), th.resolved) {
            (true, _) => ("Pending", t.warning),
            (_, true) => ("Resolved", t.text_muted),
            _ => ("Open", t.text_muted),
        };
        let mut facts: Vec<SharedString> = Vec::new();
        facts.extend(th.outdated.then(|| "Outdated".into()));
        facts.extend((th.replies() > 0).then(|| reply_count(th.replies()).into()));
        facts.extend(th.spot.clone());
        let facts = facts.into_iter().fold(
            div()
                .flex()
                .flex_wrap()
                .gap_x_1()
                .typeset(t, Role::Meta)
                .child(div().text_color(state.1).child(state.0)),
            |d, fact| d.child(format!("· {fact}")),
        );
        div()
            .id(("thread-row", id as usize))
            .when_some(on_page, |d, nth| d.debug_selector(move || format!("thread-{nth}")))
            .flex()
            .flex_shrink_0()
            .gap_2()
            .px_3()
            .py_2()
            .when(on_page.is_some(), |d| d.rounded_lg())
            .relative()
            .children(
                (here && nav.keys).then(|| {
                    div().absolute().inset_0().rounded_sm().border_2().border_color(t.border_focused)
                }),
            )
            .child(self.stands_at(id, if on_page.is_some() { PAGE } else { LIST }))
            .cursor_pointer()
            .when(here, |d| d.bg(t.ghost_selected))
            .when(!here, |d| d.hover(|s| s.bg(t.ghost_hover)))
            .child(avatar(t, &first.author, 16., first.picture.as_ref()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(who)
                    .children((!only).then_some(says))
                    .children(pictures)
                    .child(facts),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_thread(id, cx)))
    }

    pub(super) fn read_seen(&mut self, key: &DetailKey, cx: &mut Context<Self>) {
        let &DetailKey::Pr { repo, id: pr } = key else { return };
        let Some(session) = self.repos.session(repo) else { return };
        let Some(c) = self.change_of(key) else { return };
        let Some(source) = &c.source else { return };
        let live: Vec<_> = source.comments.iter().filter(|x| !x.deleted).collect();
        let kept = murdock_core::forge::artifacts::kept_as(c.artifact_list().iter().map(|s| &s.a));
        let talk = murdock_core::forge::artifacts::talk(&live, &kept);
        let talk: HashSet<u64> = talk.iter().map(|x| x.id).collect();
        let theirs = live.iter().filter(|x| !(x.pending || x.author_is_me));
        let theirs: Vec<u64> = theirs.map(|x| x.id).collect();
        let (key, from) = (key.clone(), session.clone());
        cx.spawn(async move |this, cx| {
            let unseen = cx.background_executor().off(move || session.seen()?.unseen(pr, &theirs)).await;
            this.update(cx, |this, cx| match unseen {
                _ if !this.still(&key, &from) => {}
                Ok(ids) => {
                    let ids: HashSet<u64> = ids.into_iter().collect();
                    let ids = talk.intersection(&ids).copied().filter(|id| !this.saw.contains(id)).collect();
                    this.lay_on(&key, cx, |c| c.set_unseen(ids));
                }
                Err(e) => tracing::warn!(target: "murdock::ui", "seen comments not read: {e:#}"),
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn watch_seen(&mut self, window: &Window, cx: &mut Context<Self>) {
        crate::sight::begin();
        if !self.watching_seen {
            crate::sight::restart_clocks();
        }
        if self.watching_seen
            || !window.is_window_active()
            || !matches!(self.reading.detail_key, Some(DetailKey::Pr { .. }))
        {
            return;
        }
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        if c.source.as_ref().is_none_or(|s| s.unseen.is_empty()) {
            return;
        }
        self.watching_seen = true;
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(crate::sight::ENOUGH / 2).await;
                let more = this.update_in(cx, |this, window, cx| this.mark_seen(window, cx));
                if !matches!(more, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn mark_seen(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let crate::sight::Seen { any_on_screen: on_screen, long_enough: seen } = crate::sight::seen();
        let reading = window.is_window_active() && self.composer.is_none() && self.top_layer().is_none();
        if !reading {
            crate::sight::restart_clocks();
        }
        if reading
            && !seen.is_empty()
            && let Some(key @ DetailKey::Pr { repo, id: pr }) = self.reading.detail_key.clone()
            && let Some(session) = self.repos.session(repo)
        {
            self.saw.extend(&seen);
            let left = |c: &Change| {
                c.source.as_ref().map(|s| s.unseen.iter().copied().filter(|id| !seen.contains(id)).collect())
            };
            self.lay_on(&key, cx, |c| left(c).is_some_and(|ids| c.set_unseen(ids)));
            cx.background_executor()
                .off(move || {
                    if let Err(e) = session.seen().and_then(|lib| lib.saw(pr, &seen)) {
                        tracing::warn!(target: "murdock::ui", "seen comments not kept: {e:#}");
                    }
                })
                .detach();
        }
        self.watching_seen = on_screen;
        on_screen
    }
}

/// Which child of the list's box a row of it is, between the files' names.
fn child_of(shown: &[(Option<SharedString>, &Thread)], ix: usize) -> usize {
    ix + shown[..=ix].iter().filter(|(title, _)| title.is_some()).count()
}

fn list_of(all: &[Thread], show: Show, at: Option<u64>) -> Vec<(Option<SharedString>, &Thread)> {
    let mut over: Option<Option<&SharedString>> = None;
    let shown = all.iter().filter(|th| show.takes(th) || Some(th.id) == at);
    shown
        .map(|th| {
            let file = th.file.as_ref().map(|(path, _)| path);
            let first = over.replace(file) != Some(file);
            (first.then(|| file.map_or("On the change".into(), |p| short(p))), th)
        })
        .collect()
}

fn short(path: &str) -> SharedString {
    match path.rsplitn(3, '/').collect::<Vec<_>>().as_slice() {
        [file, dir, _] => format!("{dir}/{file}").into(),
        _ => path.to_string().into(),
    }
}
