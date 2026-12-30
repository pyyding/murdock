//! The window's own frame: the list as its home page, the strip's ways, Settings and the logs in their corner,
//! and the sections of Settings at the left.

use super::{Load, Main, Pane, TAB_GAP};
use crate::typo::{Size, Typeset};
use crate::{
    icon::Icon,
    rule::Parts,
    theme::{STRIP_H, TRAFFIC_W, Theme, list_pane::ListPane},
    ui::{Button, SMALL_PAD, button},
};
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Div, div, px};

/// The sections of Settings.
const NAV_W: f32 = 232.;
/// The least a page keeps beside what stands at its left.
pub(super) const PAGE_MIN: f32 = 560.;
/// The list's column, and what is kept free at its sides in a narrower window.
const HOME_W: f32 = 800.;
const HOME_SIDE: f32 = 24.;
/// A narrower window has the magnifier alone. The path is not asked, so a longer one moves nothing.
const FIND_SAYS_FROM: f32 = 640.;
/// The repository picker in the strip, its name cut past this.
pub(super) const PICKER_W: f32 = 260.;

pub(crate) const SHEET_GAP: f32 = 8.;

/// The list's two edges, the same for its tabs and its rows: every line starts on the first, and what
/// trails ends as far from the right.
pub(super) const PANE_PAD: f32 = 12.;

/// Where the strip's ways start: past the traffic lights, else with the repository picker's words, not its
/// box, on the edge.
pub(super) fn head_left(fullscreen: bool) -> f32 {
    if trigger_left(fullscreen) > SHEET_GAP { trigger_left(fullscreen) } else { PANE_PAD - SMALL_PAD }
}

pub(super) fn trigger_left(fullscreen: bool) -> f32 {
    if cfg!(target_os = "macos") && !fullscreen { TRAFFIC_W + TAB_GAP } else { SHEET_GAP }
}

impl Main {
    /// The list is the page in front: no pull request, Settings or History is.
    pub(super) fn at_home(&self) -> bool {
        self.reading.detail.is_none() && self.settings.is_none() && !self.history.history_view
    }

    /// The sections of Settings, and the line at their side.
    pub(super) fn settings_nav(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let settings = self.settings.as_ref()?;
        let nav = div().flex().flex_col().size_full().type_size(Size::Body).child(settings.nav(t, cx));
        Some(
            div().absolute().top_0().bottom_0().left_0().w(px(NAV_W)).pt(px(STRIP_H)).child(nav).child(
                crate::rule::line(crate::rule::Along::Down, Parts::Panes)
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(NAV_W))
                    .bg(ListPane::of(t).line),
            ),
        )
    }

    /// What stands left of the page, and what the code alone keeps free there.
    pub(super) fn left_room(&self) -> (f32, f32) {
        match self.expanded() {
            true => (0., SHEET_GAP),
            false => (if self.settings.is_some() { NAV_W } else { 0. }, 0.),
        }
    }

    /// How wide the page in front is.
    pub(super) fn page_room(&self) -> f32 {
        match self.expanded() {
            true => self.reading.code_w(),
            false => self.reading.window_w - self.left_room().0,
        }
    }

    pub(super) fn strip_starts(&self, fullscreen: bool) -> f32 {
        let (room, gutter) = self.left_room();
        (room + gutter).max(trigger_left(fullscreen))
    }

    pub(super) fn expanded(&self) -> bool {
        self.settings.is_none()
            && !self.history.history_view
            && self.reading.pane != Pane::Overview
            && (self.code_comes() || matches!(self.reading.detail(), Some(Load::Ready(_))))
    }

    pub(super) fn home_w(&self) -> f32 {
        (self.reading.window_w - 2. * HOME_SIDE).min(HOME_W)
    }

    fn settings_way(&self, cx: &mut Context<Self>) -> Button {
        button("settings", "")
            .icon(Icon::Settings)
            .tooltip("Settings")
            .on_click(cx.listener(|this, _, window, cx| this.open_settings(None, window, cx)))
    }

    /// The box inside the repository in front, whose files stand under the strip. One with no file has nothing to find.
    pub(super) fn find_way(&self, cx: &mut Context<Self>) -> Option<Button> {
        self.reading.on_repo().filter(|_| !self.covered())?;
        match self.reading.detail()? {
            Load::Failed(_) => return None,
            Load::Ready(c) if c.repo.as_ref().is_some_and(|page| page.paths.is_empty()) => return None,
            _ => {}
        }
        const FIND: &str = "Find a file";
        let says = if self.reading.window_w < FIND_SAYS_FROM { "" } else { FIND };
        let find = button("find-a-file", says).icon(Icon::Search).spoken(FIND).tooltip(FIND);
        Some(
            find.shortcut("palette")
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.find_in_repo(window, cx))),
        )
    }

    /// The window's own way in the strip, before its close: the logs, where something stands in the corner they float
    /// in.
    pub(super) fn window_ways(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        if self.onboarding.is_some() {
            return None;
        }
        // In Settings only while something runs: it would stand where the press that opened Settings was.
        let logs =
            !self.corner_free() && self.path().is_none() && (self.settings.is_none() || self.at_work());
        let logs = logs.then(|| self.logs_way(t, cx)).flatten();
        let find = self.find_way(cx);
        Some(
            div().flex().flex_none().items_center().gap_0p5().pl(px(SHEET_GAP)).children(find).children(logs),
        )
    }

    /// Whether nothing is written in the window's bottom left corner: the list, History and a pull request's page
    /// all start further in. Settings has its sections there, and the code its files. Over a path stands nothing but it.
    pub(super) fn corner_free(&self) -> bool {
        let files = self.reading.on_repo().is_some();
        self.settings.is_none() && !self.expanded() && !files && self.path().is_none()
    }

    pub(super) fn has_corner(&self) -> bool {
        self.corner_free() && self.onboarding.is_none()
    }

    /// Settings, floating in the bottom left corner, over it what the app did and does, and on top a new version. One
    /// on the other, as side by side they reach into the rows of a narrow window, and from the bottom up, so the one
    /// that comes and goes moves nothing.
    pub(super) fn window_corner(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        if !self.has_corner() {
            return None;
        }
        // grid: the buttons end before the text of the narrowest page starts.
        // A press on one is not one on what it floats over.
        let corner = div().absolute().left(px(4.)).bottom(px(SHEET_GAP)).block_mouse_except_scroll();
        let corner =
            corner.debug_selector(|| "window-corner".into()).flex().flex_col().items_center().gap_1();
        let update = self.updates.update_button(&self.update_card, t, cx);
        Some(corner.children(update).children(self.logs_way(t, cx)).child(self.settings_way(cx).small()))
    }

    /// The start of the window's strip: on a page the way up, then the repository picker, no wider than `most`, and
    /// what the page has after it.
    pub(super) fn strip_ways(&self, t: &Theme, most: f32, cx: &mut Context<Self>) -> Option<Div> {
        let home = self.at_home();
        if self.settings.is_some() || (home && self.nothing_connected()) {
            return None;
        }
        let back = self.goes_back().then(|| {
            let to = match self.page_above() {
                Some(key) => format!("Back to {}", key.target()),
                None => "Back to the list".to_string(),
            };
            button("back", "")
                .icon(Icon::Back)
                .spoken(to.clone())
                .tooltip(to)
                .shortcut("back")
                .on_click(cx.listener(|this, _, window, cx| this.go_up(window, cx)))
        });
        Some(
            div()
                .flex()
                .items_center()
                .min_w_0()
                .gap_1()
                .type_size(Size::Body)
                // Parted from whom the page asks, which is the page's own.
                .when(!home, |d| d.pr_2())
                .children(back)
                .child(self.repo_way(t, most, cx).unwrap_or_else(|| self.place_picker(t, most, cx)))
                .children(match self.path() {
                    Some(path) => self.path_parts(path, t, cx),
                    None => {
                        let switch = self
                            .stack_switch(t, cx)
                            .or_else(|| self.commit_switch(super::stackswitch::LEAD, t, cx));
                        switch.into_iter().map(IntoElement::into_any_element).collect()
                    }
                }),
        )
    }

    /// The list as the page in front: its head, then its rows, in one column in the middle.
    pub(super) fn render_home(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let w = self.home_w();
        let middle = |el: AnyElement| {
            div().flex().flex_none().justify_center().child(div().w(px(w)).flex_none().child(el))
        };
        let page = div().flex().flex_col().size_full().pt_4().type_size(Size::Body);
        if self.nothing_connected() {
            // What to do first stands in the middle of the window (`render_connect`).
            return page;
        }
        // Rows take the whole window, each in the middle of it: the wheel turns them from anywhere.
        let rows =
            matches!(self.home.shown(), Load::Ready(rows) if !rows.is_empty()) && !self.home.nothing_found();
        let list = self.render_prs(t, cx);
        let list = match rows {
            true => list,
            false => div()
                .flex()
                .flex_1()
                .min_h_0()
                .justify_center()
                .child(div().w(px(w)).flex().flex_col().min_h_0().child(list))
                .into_any_element(),
        };
        let notice = self.unpicked_notice(t, cx).map(|n| {
            let seat = div().absolute().top_0().left_0().right_0().flex().justify_center();
            seat.child(div().relative().w(px(w)).child(n))
        });
        page.child(middle(self.render_filter_bar(t, cx).into_any_element()))
            .children(self.alone_lines(t, cx).into_iter().map(|line| {
                // As wide as the rows below it are filled.
                let gutter = super::list::ROW_GUTTER;
                middle(div().px(px(gutter)).child(line).into_any_element())
            }))
            .child(div().relative().flex().flex_col().flex_1().min_h_0().child(list).children(notice))
            .children(self.home_foot(t, cx).map(|foot| middle(foot.into_any_element())))
    }
}

impl super::state::OnScreen {
    /// How wide the code is, or would be if it were in front.
    pub(super) fn code_w(&self) -> f32 {
        self.window_w - 2. * SHEET_GAP
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{
        Layer,
        detail::read::follows_writes::page_up,
        keyboard::tests::{Still, as_the_window},
        selector::Place,
        tabs::DetailKey,
    };
    use gpui::{Bounds, Entity, Modifiers, Pixels, VisualTestContext, Window, size};

    type Presses = dyn Fn(&mut VisualTestContext, &'static str);
    type Goes = fn(&mut Main, &mut Window, &mut Context<Main>);

    /// The list of every repository, with `ann`'s pull request opened from it, then `goes`.
    fn opened(main: &Entity<Main>, cx: &mut VisualTestContext, id: u64, goes: Goes) {
        main.update_in(cx, |m, window, cx| {
            m.settings = None;
            m.switch_tab(None, cx);
            m.tabs.clear();
            m.nav.place = Place::ALL;
            let key = DetailKey::Pr { repo: 0, id };
            let c = crate::change::tests::pr_change(Vec::new());
            m.reading.kept.push((key, c, std::time::Instant::now()));
            m.open_pr(0, id, cx);
            window.focus(&m.focus.clone(), cx);
            goes(m, window, cx);
        });
        cx.run_until_parked();
    }

    fn at(cx: &mut VisualTestContext, what: &'static str) -> Option<Bounds<Pixels>> {
        cx.debug_bounds(what)
    }

    /// Over a page the name goes to that repository's list and the caret opens the menu, by the pointer and by
    /// the keys. At home there is the one button, which opens the menu.
    #[test]
    fn over_a_page_the_repository_is_two_buttons() {
        as_the_window(|cx| {
            let (main, cx, _, id, _dir) = page_up(cx);
            let pages: [Goes; 3] = [
                |_, _, _| {},
                |m, _, cx| m.reading.open_files(cx),
                |m, window, cx| m.open_history(window, cx),
            ];
            let stands = |cx: &mut VisualTestContext| {
                main.read_with(cx, |m, _| {
                    (m.at_home(), m.nav.place.clone(), m.top_layer() == Some(Layer::Dropdown))
                })
            };
            let keys = |cx: &mut VisualTestContext, what: &'static str| {
                for _ in 0..40 {
                    let ring = at(cx, "ring").map(|r| r.center());
                    if ring.is_some() && ring == at(cx, what).map(|b| b.center()) {
                        return cx.simulate_keystrokes("enter");
                    }
                    cx.simulate_keystrokes("tab");
                    cx.run_until_parked();
                }
                panic!("Tab never comes to {what}");
            };
            let clicks = |cx: &mut VisualTestContext, what: &'static str| {
                let at = at(cx, what).unwrap_or_else(|| panic!("{what} is drawn")).center();
                cx.simulate_click(at, Modifiers::none());
            };
            let ways: [&Presses; 2] = [&clicks, &keys];
            for goes in pages {
                for way in ways {
                    opened(&main, cx, id, goes);
                    way(cx, "place-menu");
                    cx.run_until_parked();
                    assert_eq!(
                        stands(cx),
                        (false, Place::ALL, true),
                        "the caret opens the menu over the page"
                    );
                    let boxes = main.read_with(cx, |m, _| {
                        format!("tick-{}", crate::app::selector::key_of(&m.repos[0].session.repo))
                    });
                    assert!(at(cx, boxes.leak()).is_none(), "and has no boxes for a list nobody sees");
                    main.update(cx, |m, cx| m.shut_picker(cx));
                    cx.run_until_parked();

                    way(cx, "place-picker");
                    cx.run_until_parked();
                    assert_eq!(stands(cx), (true, Place::repo(0), false), "the name goes to its list");
                }
            }
            assert!(at(cx, "place-menu").is_none(), "one button at home");
            clicks(cx, "place-picker");
            cx.run_until_parked();
            assert_eq!(stands(cx), (true, Place::repo(0), true), "which opens the menu");
        });
    }

    /// Settings stands in one place in the bottom left corner, whatever the window's size, under History and off
    /// the words of the page. The code and Settings itself have something there, and no gear.
    #[test]
    fn settings_stands_in_the_corner() {
        as_the_window(|cx| {
            let (main, cx, _, id, _dir) = page_up(cx);
            for (w, h) in [(1440., 900.), (900., 500.), (480., 260.)] {
                cx.simulate_resize(size(px(w), px(h)));
                let free: [(&str, Goes); 3] = [
                    ("the list", |m, _, cx| m.switch_tab(None, cx)),
                    ("a pull request", |_, _, _| {}),
                    ("History", |m, window, cx| m.open_history(window, cx)),
                ];
                for (page, goes) in free {
                    opened(&main, cx, id, goes);
                    let gear = at(cx, "button settings").unwrap_or_else(|| panic!("no gear on {page}"));
                    assert_eq!(gear.bottom(), px(h - SHEET_GAP), "{page} at {w}");
                    assert!(gear.right() <= px(crate::page::PAD), "{page} at {w}: it covers words");
                    let logs = at(cx, "button activity");
                    assert_eq!(logs.is_some(), page != "History", "{page} at {w}");
                    if let Some(logs) = logs {
                        assert_eq!(logs.left(), gear.left(), "{page} at {w}");
                        assert!(logs.bottom() <= gear.top(), "{page} at {w}");
                        assert!(logs.top() > px(STRIP_H), "{page} at {w}");
                    }
                }
                opened(&main, cx, id, |m, _, cx| m.reading.open_files(cx));
                assert!(at(cx, "button settings").is_none(), "the files stand there");
                let logs = at(cx, "button activity").expect("History is in the strip");
                assert!(logs.bottom() < px(STRIP_H));
            }
            opened(&main, cx, id, |_, _, _| {});
            let gear = at(cx, "button settings").expect("the gear").center();
            cx.simulate_click(gear, Modifiers::none());
            cx.run_until_parked();
            assert!(main.read_with(cx, |m, _| m.settings.is_some()));
            assert!(at(cx, "button settings").is_none());
        });
    }

    /// A new version's button stands on top of the corner and never in the strip. Whatever step it is at, and
    /// whether it is there at all, no button of the corner moves or changes its size, and the ring is round its
    /// middle.
    #[test]
    fn a_new_version_moves_nothing_in_the_corner() {
        use crate::app::update::Step;
        const NEW: &str = "button new-version";
        let commit = || crate::update::Commit { sha: "72e4ffd".into(), subject: "One more".into() };
        let got = |got| crate::released::Says { got: Some((got, 100)), ..Default::default() };
        as_the_window(|cx| {
            let (main, cx, _, id, _dir) = page_up(cx);
            for (w, h) in [(1440., 900.), (480., 260.)] {
                cx.simulate_resize(size(px(w), px(h)));
                opened(&main, cx, id, |m, _, cx| m.switch_tab(None, cx));
                let mut others = Still::of(&["button activity", "button settings"]);
                let alone = others.holds(cx, "alone").to_vec();
                assert!(at(cx, NEW).is_none(), "nothing is new");
                let steps = [
                    (Step::Offer, None),
                    (Step::Running, None),
                    (Step::Running, Some(1)),
                    (Step::Running, Some(100)),
                    (Step::Restart, None),
                    (Step::Restarting, None),
                    (Step::Failed(vec!["the disk is full".into()]), None),
                    (Step::Running, None),
                ];
                let mut stands = Still::of(&[NEW]);
                for (n, (step, came)) in steps.into_iter().enumerate() {
                    let runs = step == Step::Running;
                    main.update(cx, |m, cx| {
                        m.updates.behind = vec![commit()].into();
                        m.updates.goes(step, cx);
                        came.iter().for_each(|&came| m.updates.reached(&got(came), cx));
                        crate::frames::notify(cx);
                    });
                    cx.run_until_parked();
                    // As it changes, and at rest.
                    for ms in [0, 60, 1000] {
                        cx.executor().advance_clock(std::time::Duration::from_millis(ms));
                        main.update(cx, |_, cx| crate::frames::notify(cx));
                        cx.run_until_parked();
                        let when = format!("step {n} at {w}, {ms} ms");
                        stands.holds(cx, &when);
                        others.holds(cx, &when);
                    }
                    let ring = at(cx, "ring round").map(|ring| ring.center());
                    let new = stands.holds(cx, "at rest")[0];
                    assert_eq!(ring, runs.then(|| new.center()), "step {n} at {w}");
                }
                let new = stands.holds(cx, "at rest")[0];
                assert_eq!((new.left(), new.size), (alone[0].left(), alone[0].size));
                assert!(new.bottom() <= alone[0].top() && new.top() > px(STRIP_H), "{new:?} at {w}");

                opened(&main, cx, id, |m, window, cx| m.open_history(window, cx));
                assert!(at(cx, NEW).is_some_and(|new| new.top() > px(STRIP_H)));
                assert_eq!(at(cx, "button settings"), Some(alone[1]));
                opened(&main, cx, id, |m, _, cx| m.reading.open_files(cx));
                assert!(at(cx, NEW).is_none(), "the files stand there, and it is not in the strip");
                opened(&main, cx, id, |m, window, cx| m.open_settings(None, window, cx));
                assert!(at(cx, NEW).is_none(), "the sections stand there");
                main.update(cx, |m, cx| {
                    m.updates.goes(Step::Offer, cx);
                    m.updates.behind = Default::default();
                });
            }
        });
    }

    #[test]
    fn the_trigger_clears_the_traffic_lights() {
        if cfg!(target_os = "macos") {
            assert!(trigger_left(false) >= TRAFFIC_W, "it would sit under the lights");
            assert!(trigger_left(true) < trigger_left(false), "fullscreen gives the corner back");
        } else {
            assert_eq!(trigger_left(false), SHEET_GAP, "Linux has no traffic lights");
        }
        assert_eq!(trigger_left(true), SHEET_GAP, "fullscreen starts at the window's edge");
    }
}
