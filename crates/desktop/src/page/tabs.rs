use super::{
    data::{PageData, PageHandlers},
    explorer::FILE_IDS,
    layout::INNER_RADIUS,
    model::{FileBlock, Section, StepPane},
};
use crate::rule::{Parts, Ruled as _, Side};
use crate::select;
use crate::theme::*;
use crate::typo::{Size, Typeset};
use crate::{
    app::{Handler, MenuFor, StepAction},
    icon::{self, Icon},
    ui::{Tip, Tips, button, hollow},
};
use gpui::prelude::*;
use gpui::{App, CursorStyle, Div, MouseButton, Role, ScrollHandle, SharedString, Stateful, Window, div, px};
use murdock_kit::order::{self, Along, Picks};
use std::{cell::Cell, rc::Rc};

pub(super) fn tab_bar(
    code: &Theme,
    d: &PageData,
    h: &PageHandlers,
    s: &Section,
    open: &StepPane,
    step: usize,
) -> Div {
    let strip = tab_strip(code, d, h, s, open, step);
    let go = h.step.clone();
    let switch = div().flex().items_center().flex_shrink_0().px_1().gap_1().child(
        button(("expand", step), "")
            .small()
            .icon(Icon::Expand)
            .on_code()
            .tooltip("Open the files on their own, filling the window")
            .on_click(move |_, window, cx| go(&StepAction::Fill, window, cx)),
    );
    div()
        .flex()
        .items_stretch()
        .h(px(TAB_H))
        .flex_shrink_0()
        .bg(code.tab_bar)
        .rounded_tr(px(INNER_RADIUS))
        .rule(Side::Bottom, Parts::Bar, code.border)
        .child(strip)
        .child(switch)
}

pub fn window_tabs(t: &Theme, d: &PageData, h: &PageHandlers, s: &Section, step: usize) -> Div {
    let open = d.panes.get(step).cloned().unwrap_or_default();
    let tabs = d.tab_scroll.get(step).cloned().unwrap_or_default();
    tabs.reveal(&open);
    let mut row = div()
        .id(("wtabs", step))
        .role(Role::TabList)
        .aria_label("Open files")
        .flex()
        .items_center()
        .size_full()
        .gap_1p5()
        .px(px(FADE_W / 2.))
        // scrolls: sideways only, and a strip of tabs has nothing scrolling sideways under it.
        .overflow_x_scroll()
        .track_scroll(&tabs.handle);
    let order = order(step, &open, &tabs, &h.step);
    for (n, f) in open.open.iter().copied().enumerate() {
        let Some(file) = s.files.get(f) else { continue };
        let on = open.active == Some(f);
        let group: SharedString = format!("wtab-{f}").into();
        let held = order.held() == Some(n);
        let stands = stands(d, step, on);
        let fill = if on { t.editor } else { t.surface };
        let tab = div()
            .id(("wtab", f))
            .map(|tab| says(tab, file, (n, open.open.len()), on, stands))
            .debug_selector(move || format!("window-tab-{f}"))
            .group(group.clone())
            .relative()
            .flex()
            .items_center()
            .gap_2()
            .h(px(STRIP_ITEM_H))
            .pl_2p5()
            // grid: past the name stands the button that closes it.
            .pr(px(22.))
            .rounded_md()
            .border_1()
            .border_color(if on { t.border } else { fill })
            .bg(fill)
            .flex_initial()
            .min_w(px(WINDOW_TAB_MIN))
            .max_w(px(WINDOW_TAB_MAX))
            .type_size(Size::Small)
            .text_color(if on { t.text } else { t.text_muted })
            // raised: in the hand.
            .when(held, |d| d.shadow_md())
            .when(stands, |d| d.child(ring(t)))
            .when(!on, |x| {
                x.cursor_pointer().hover(move |s| s.bg(t.ghost_selected).border_color(t.ghost_selected))
            })
            .tip(outside_tip(file))
            .when(file.outside, |d| d.text_color(t.warning).child(hollow(t.warning)))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_family(mono())
                    .child(file.name.clone()),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(px(3.))
                    .flex()
                    .items_center()
                    // harmless: the file opens again from the tree.
                    .invisible()
                    .group_hover(group, |s| s.visible())
                    .child(
                        div().rounded_sm().bg(fill).child(
                            close_button(t, ("wtab-close", f), (16., 10.), (step, f), &h.step)
                                .when(!on, |d| d.bg(t.ghost_selected)),
                        ),
                    ),
            )
            .on_mouse_down(MouseButton::Right, on_menu(&h.menu, step, f));
        row = row.child(order.item(n, f, tab).keyed(stands));
    }
    faded(row, &tabs.handle, t.background, true).flex_initial()
}

/// `sizes`: the button and its cross.
fn close_button(
    t: &Theme,
    id: (&'static str, usize),
    sizes: (f32, f32),
    (step, file): (usize, usize),
    on: &Handler<StepAction>,
) -> Stateful<Div> {
    let shut = on.clone();
    div()
        .id(id)
        .size(px(sizes.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .hover(|s| s.bg(t.element_hover))
        .tip(Tip::of("Close the tab").keys(crate::app::shortcut("close-tab")))
        .child(icon::draw(Icon::Close, t.text_muted).size(px(sizes.1)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            shut(&StepAction::CloseFile { step, file }, window, cx)
        })
}

fn on_menu(
    menu: &Handler<(MenuFor, gpui::Point<gpui::Pixels>)>,
    step: usize,
    file: usize,
) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    let raise = menu.clone();
    move |ev, window, cx| {
        cx.stop_propagation();
        raise(&(MenuFor::StepFile(step, file), ev.position), window, cx)
    }
}

fn outside_tip(file: &FileBlock) -> SharedString {
    match file.outside {
        true => format!("{} · not in this change", file.path).into(),
        false => file.path.clone(),
    }
}

const WINDOW_TAB_MIN: f32 = 110.;

const WINDOW_TAB_MAX: f32 = 360.;

const FADE_W: f32 = 28.;

#[derive(Clone)]
pub struct TabScroll {
    pub handle: ScrollHandle,
    /// The file it was scrolled to last.
    shown: Rc<Cell<Option<usize>>>,
}

impl Default for TabScroll {
    fn default() -> Self {
        Self { handle: ScrollHandle::new(), shown: Rc::new(Cell::new(None)) }
    }
}

impl TabScroll {
    fn reveal(&self, open: &StepPane) {
        if self.shown.replace(open.active) != open.active
            && let Some(ix) = open.open.iter().position(|f| Some(*f) == open.active)
        {
            self.handle.scroll_to_item(ix);
        }
    }
}

fn faded(row: Stateful<Div>, h: &ScrollHandle, bg: gpui::Hsla, wheel: bool) -> Div {
    let mut row = row;
    row.style().restrict_scroll_to_axis = Some(!wheel);
    let (at, max) = (-h.offset().x, h.max_offset().x);
    let fade = |from: f32| {
        gpui::linear_gradient(
            90.,
            gpui::LinearColorStop { color: bg.opacity(1. - from), percentage: 0. },
            gpui::LinearColorStop { color: bg.opacity(from), percentage: 1. },
        )
    };
    let edge = |left: bool| {
        let d = div().absolute().top_0().bottom_0().w(px(FADE_W));
        match left {
            true => d.left_0().bg(fade(0.)),
            false => d.right_0().bg(fade(1.)),
        }
    };
    div()
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .child(row)
        .when(at > px(0.5), |d| d.child(edge(true)))
        .when(max - at > px(0.5), |d| d.child(edge(false)))
}

/// The tabs of one strip, which a drag puts in order. A press opens one, also when it goes on as a drag.
fn order(step: usize, open: &StepPane, tabs: &TabScroll, on: &Handler<StepAction>) -> order::List {
    let (on, picks, files) = (on.clone(), on.clone(), open.open.clone());
    let moved =
        move |to, window: &mut Window, cx: &mut App| on(&StepAction::MoveTab { step, to }, window, cx);
    let picked = move |pick: order::Pick, window: &mut Window, cx: &mut App| {
        picks(&StepAction::PickTab { step, file: files[pick.ix] }, window, cx)
    };
    order::List::new(("tabs", step), Along::Across, [open.open.len()], moved)
        .scrolls(&tabs.handle)
        .picks(Picks::OnPress, picked)
}

/// Whether the keyboard stands on this tab.
fn stands(d: &PageData, step: usize, active: bool) -> bool {
    active && d.on_tabs && d.focused == Some(step)
}

/// What a screen reader has of a tab, the one at `n` of `of`.
fn says(
    tab: Stateful<Div>,
    file: &FileBlock,
    (n, of): (usize, usize),
    active: bool,
    stands: bool,
) -> Stateful<Div> {
    let name =
        if file.outside { format!("{}, outside this change", file.path).into() } else { file.path.clone() };
    tab.role(Role::Tab)
        .aria_label(name)
        .aria_selected(active)
        .aria_position_in_set(n + 1)
        .aria_size_of_set(of)
        .when(stands, |tab| tab.aria_active_descendant())
}

fn tab_strip(code: &Theme, d: &PageData, h: &PageHandlers, s: &Section, open: &StepPane, step: usize) -> Div {
    let tabs = d.tab_scroll.get(step).cloned().unwrap_or_default();
    let order = order(step, open, &tabs, &h.step);
    tabs.reveal(open);
    let mut strip = div()
        .id(("tabs", step))
        .role(Role::TabList)
        .aria_label("Open files")
        .flex()
        .items_center()
        .size_full()
        // scrolls: sideways only, and a strip of tabs has nothing scrolling sideways under it.
        .overflow_x_scroll()
        .track_scroll(&tabs.handle);
    for (n, f) in open.open.iter().enumerate() {
        let Some(file) = s.files.get(*f) else { continue };
        let active = open.active == Some(*f);
        let (f, key) = (*f, step * FILE_IDS + *f);
        let held = order.held() == Some(n);
        let stands = stands(d, step, active);
        let tab = div()
            .id(("tab", key))
            .map(|tab| says(tab, file, (n, open.open.len()), active, stands))
            .debug_selector(move || format!("tab-{f}"))
            .flex()
            .items_center()
            .gap_2()
            .h_full()
            .pl_3()
            .pr_2()
            .flex_shrink_0()
            .when(n > 0, |d| d.rule(Side::Left, Parts::Panes, code.border))
            .when(active && !held, |d| d.bg(code.tab_active))
            // raised: in the hand.
            .when(held, |d| d.bg(code.tab_bar.blend(code.ghost_selected)).shadow_md())
            .when(!held, |d| d.cursor(CursorStyle::PointingHand))
            .when(stands, |d| d.relative().child(ring(code)))
            .tip(outside_tip(file))
            .when(file.outside, |d| d.child(hollow(code.warning)))
            .child(
                div()
                    .whitespace_nowrap()
                    .font_family(mono())
                    .type_size(Size::Small)
                    .text_color(match (file.outside, active) {
                        (true, _) => code.warning,
                        (false, true) => code.text,
                        (false, false) => code.text_muted,
                    })
                    .child(file.name.clone()),
            )
            .child(
                close_button(code, ("close", key), (16., 10.), (step, f), &h.step)
                    .debug_selector(move || format!("close-{f}"))
                    .flex_shrink_0(),
            )
            .on_mouse_down(MouseButton::Right, on_menu(&h.menu, step, f));
        strip = strip.child(order.item(n, f, tab).keyed(stands));
    }
    faded(strip, &tabs.handle, code.tab_bar, false)
}

/// Round the tab the keyboard stands on.
fn ring(t: &Theme) -> Div {
    div().absolute().inset_0().rounded_sm().border_1().border_color(t.border_focused)
}

/// The changed file to go back to from one outside the change, and whether it was read: the last one that still has a
/// tab, or else the first in the list.
pub(super) fn back_to_change(s: &Section, open: &StepPane) -> Option<(usize, bool)> {
    let own = |f: &usize| s.files.get(*f).is_some_and(|f| !f.outside);
    let read = open.recent.iter().chain(open.open.iter().rev()).copied();
    let read = { read }.find(|f| open.open.contains(f) && own(f)).map(|f| (f, true));
    read.or_else(|| s.tree.iter().filter_map(|n| n.file).find(own).map(|f| (f, false)))
}

pub(super) fn outside_strip(
    code: &Theme,
    s: &Section,
    open: &StepPane,
    step: usize,
    on: &Handler<StepAction>,
) -> Option<Div> {
    let file = s.files.get(open.active?).filter(|f| f.outside)?;
    let back = back_to_change(s, open);
    let go = on.clone();
    Some(
        div()
            .flex()
            .items_center()
            .gap_2()
            .h(px(26.))
            .px_3()
            .flex_shrink_0()
            .bg(code.warning_bg)
            .rule(Side::Bottom, Parts::Bar, code.warning.opacity(0.4))
            .type_size(Size::Small)
            .text_color(code.warning)
            .child(div().flex_shrink_0().child(select::label("Not in this change")))
            .child(div().flex_shrink_0().text_color(code.text_placeholder).child("·"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_start()
                    .font_family(mono())
                    .text_color(code.text_muted)
                    .child(select::read(file.path.clone())),
            )
            .children(back.map(|(back, read)| {
                div()
                    .id(("outside-back", step))
                    .flex_shrink_0()
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(code.element_hover))
                    .tip(match read {
                        true => "Back to the change's file you were reading",
                        false => "To the first file of this change",
                    })
                    .child("← Back to changes")
                    .on_click(move |_, window, cx| go(&StepAction::OpenFile { step, file: back }, window, cx))
            })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Render, TestAppContext, point};
    use proptest::prelude::*;

    struct Strip {
        open: Vec<usize>,
        active: usize,
        tabs: TabScroll,
    }

    impl Render for Strip {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.tabs.reveal(&StepPane {
                open: self.open.clone(),
                active: Some(self.active),
                ..StepPane::default()
            });
            let tab = |_: &usize| div().w(px(100.)).h(px(20.)).flex_shrink_0();
            // scrolls: as the strips above do.
            let row =
                div().id("strip").flex().w(px(250.)).overflow_x_scroll().track_scroll(&self.tabs.handle);
            row.children(self.open.iter().map(tab))
        }
    }

    #[derive(Debug, Clone)]
    enum Act {
        Move(prop::sample::Index, prop::sample::Index),
        Pick(prop::sample::Index),
        Scroll(f32),
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, ..Default::default() })]

        /// The law of the strip: the file that comes to the front is scrolled into view, and nothing else moves
        /// it but the reader, whatever is put in another order.
        #[test]
        fn a_strip_scrolls_only_to_the_file_that_comes_to_the_front(acts in prop::collection::vec(prop_oneof![
            any::<(prop::sample::Index, prop::sample::Index)>().prop_map(|(a, b)| Act::Move(a, b)),
            any::<prop::sample::Index>().prop_map(Act::Pick),
            (0f32..=1.).prop_map(Act::Scroll),
        ], 1..12)) {
            let mut app = TestAppContext::single();
            let (strip, cx) = app.add_window_view(|_, _| Strip {
                open: (0..8).collect(),
                active: 0,
                tabs: TabScroll::default(),
            });
            let drawn = |cx: &mut gpui::VisualTestContext| {
                strip.update(cx, |_, cx| cx.notify());
                cx.run_until_parked();
                strip.read_with(cx, |s, _| f32::from(-s.tabs.handle.offset().x))
            };
            for act in acts {
                let was = drawn(cx);
                let (picked, want) = strip.update(cx, |s, _| match act {
                    Act::Move(from, to) => {
                        order::Move { from: from.index(8), to: to.index(8) }.make(&mut s.open);
                        (false, was)
                    }
                    Act::Pick(file) => {
                        let file = file.index(8);
                        (std::mem::replace(&mut s.active, file) != file, was)
                    }
                    Act::Scroll(to) => {
                        s.tabs.handle.set_offset(point(px(-550. * to), px(0.)));
                        (false, 550. * to)
                    }
                });
                let now = drawn(cx);
                if picked {
                    let at = strip.read_with(cx, |s, _| s.open.iter().position(|f| *f == s.active)).expect("open");
                    let at = at as f32 * 100. - now;
                    prop_assert!((-0.5..=150.5).contains(&at), "the file in front is seen: {at}");
                } else {
                    prop_assert!((now - want).abs() < 0.5, "{now} is not {want}");
                }
            }
            cx.update(|_, cx| cx.quit());
            cx.run_until_parked();
        }
    }
}
