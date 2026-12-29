//! Two fingers sideways go one page back (`murdock_kit::swipe` judges them and says how it feels). The page goes
//! with the fingers over the one it goes back to, which is drawn as it will stand, from its own state; let go,
//! it ends in [`Main::page_back`], as the mouse's back button does.

use super::{
    Layer, Main,
    detail::artifacts::Arts,
    state::ThreadsRead,
    tabs::{DetailKey, Standing},
};
use crate::{
    rule::{Parts, Ruled, Side},
    select,
    theme::Theme,
};
use gpui::{
    App, Context, Div, IntoElement, MouseDownEvent, ScrollDelta, ScrollEvent, ScrollSource, Subscription,
    TouchPhase, Window, canvas, div, prelude::*, px,
};
use murdock_kit::swipe::{self, Hears, Phase, Room, Step, Swipe, feel};
use std::{cell::RefCell, rc::Rc};

/// What a page lies over, and where the way back from it leads.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Behind {
    /// What the log was opened over.
    Log,
    /// The page this one was opened from, in the same tab.
    Visit(DetailKey),
    /// The one it was opened from in another tab, by the tab's id.
    Tab(u64),
    List,
}

pub(super) struct Swiping {
    /// Apart from the window's state: every scroll asks it, and one that is none must cost nothing.
    hand: Rc<RefCell<Swipe>>,
    /// What the page below shows, from the moment it shows.
    below: Option<Below>,
    _keys: Subscription,
}

impl Swiping {
    /// A key ends a swipe before anything hears the key, which is then for the page it ended on.
    pub(super) fn new(window: &Window, cx: &mut Context<Main>) -> Self {
        let (hand, main) = (Rc::<RefCell<Swipe>>::default(), cx.weak_entity());
        let (moves, mine) = (hand.clone(), window.window_handle());
        let keys = cx.intercept_keystrokes(move |_, window, cx| {
            if window.window_handle() == mine && moves.borrow().width().is_some() {
                main.update(cx, |main, cx| main.swipe_lands(window, cx)).ok();
            }
        });
        Self { hand, below: None, _keys: keys }
    }
}

struct Below {
    is: Behind,
    /// None where they are those of the page in front, which is of the same change.
    arts: Option<Arts>,
    threads: ThreadsRead,
}

impl Main {
    /// Where a swipe leads from the page in front, and none where it cannot be swiped away. The one place that
    /// says so. It goes the way of [`Main::page_back`], which ends it.
    pub(super) fn swipes_to(&self) -> Option<Behind> {
        // Something is written, picked or asked over the page. A comment being written is part of its page.
        let over = Layer::ALL.iter().any(|l| *l != Layer::Composer && self.is_up(*l));
        if over || !self.goes_back() || self.settings.is_some() || crate::drag::held() {
            return None;
        }
        if self.history.history_view {
            return Some(Behind::Log);
        }
        // Each lies over its page, and has its own way out.
        if self.on_outside_file() || self.reading.artifact_fills() {
            return None;
        }
        Some(self.left_for())
    }

    /// Hears every scroll before anything in the window does, and a press while a page moves, which only ends that.
    pub(super) fn swipe_listens(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (main, hand) = (cx.entity(), self.swiping.hand.clone());
        let moves = self.swiping.below.is_some();
        let listens = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                if moves {
                    let main = main.clone();
                    window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                        if phase.capture() {
                            cx.stop_propagation();
                            main.update(cx, |main, cx| main.swipe_lands(window, cx));
                        }
                    });
                }
                window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
                    if !phase.capture() || ev.source == ScrollSource::Touch {
                        return;
                    }
                    let step = step(ev, cx);
                    let shown = hand.borrow().width().is_some();
                    let room = || main.read(cx).swipe_room(window, cx);
                    if hand.borrow_mut().hears(step, room) == Hears::Page {
                        return;
                    }
                    cx.stop_propagation();
                    let shows = hand.borrow().width().is_some();
                    if shown || shows {
                        main.update(cx, |main, cx| {
                            if !shown {
                                main.swipe_begins();
                            }
                            crate::frames::notify(cx);
                        });
                    }
                });
            },
        );
        listens.absolute().size_0()
    }

    fn swipe_room(&self, window: &Window, cx: &App) -> Option<Room> {
        let to = self.swipes_to().filter(|_| system::swipes())?;
        tracing::debug!(target: "murdock::ui", ?to, "a swipe may begin");
        Some(Room { width: f32::from(window.viewport_size().width), still: cx.reduce_motion() })
    }

    fn swipe_begins(&mut self) {
        let Some(is) = self.swipes_to() else {
            // Something came up over the page since the fingers began.
            self.swiping.hand.borrow_mut().land();
            return;
        };
        if is == Behind::List {
            // It stands as it will be come back to.
            self.land_on_left_row();
        }
        let arts = match is {
            Behind::Log => None,
            _ => self.with_behind(&is, |this| this.artifacts_behind()),
        };
        self.swiping.below = Some(Below { is, arts, threads: Default::default() });
    }

    /// Ends it where it was going, before its time: a press or a key does.
    pub(super) fn swipe_lands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.swiping.below.is_none() {
            return;
        }
        let back = self.swiping.hand.borrow_mut().land();
        self.swiping.below = None;
        crate::frames::notify(cx);
        if back {
            tracing::info!(target: "murdock::ui", "swiped back");
            self.page_back(window, cx);
        }
    }

    /// First in a frame: it ends once the page has come to its end, or is not the page it began on.
    pub(super) fn swipe_settles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(below) = &self.swiping.below else { return };
        let now = cx.background_executor().now();
        let hand = self.swiping.hand.borrow();
        let same = self.swipes_to().as_ref() == Some(&below.is)
            && hand.width() == Some(f32::from(window.viewport_size().width));
        let (rests, goes) = (hand.rests(now), hand.goes());
        drop(hand);
        if !same {
            self.swiping.hand.borrow_mut().land();
            self.swiping.below = None;
        } else if rests {
            self.swipe_lands(window, cx);
        } else if goes {
            window.request_animation_frame();
        }
    }

    /// `front` alone, or while a page is swiped away, over the page below it.
    pub(super) fn swiped(&mut self, front: Div, t: &Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let Some(mut below) = self.swiping.below.take() else { return front };
        let now = cx.background_executor().now();
        let hand = self.swiping.hand.borrow();
        let (Some(out), Some(width)) = (hand.out(now), hand.width()) else { return front };
        drop(hand);
        // On a whole pixel, as Safari's: text between two of them shivers.
        let scale = window.scale_factor();
        let out = (out * scale).floor() / scale;
        let page = crate::frames::region("swiped_to", || {
            self.swap_below(&mut below);
            let is = below.is.clone();
            let page = self.with_behind(&is, |this| this.page_in_front(t, cx));
            self.swap_below(&mut below);
            page
        });
        self.swiping.below = Some(below);
        let covered = 1. - out / width;
        // The shadow and the edge go with the last of the page.
        let ends = ((width - out) / feel::SHADE_W).min(1.);
        let layer = || div().absolute().top_0().bottom_0().flex().flex_col();
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(layer().id("swiped-to").left_0().w(px(width)).children(page.map(select::aside)))
            .child(layer().inset_0().bg(gpui::black().opacity(feel::DIM * covered)))
            .children(shade(out, ends))
            .child(layer().left(px(out)).w(px(width)).bg(t.background).child(front))
            // On a black page no shadow is seen, so it has an edge.
            .child(layer().left(px(out)).right_0().rule(Side::Left, Parts::Panes, t.border).opacity(ends))
            // Nothing is pressed or pointed at meanwhile.
            .child(layer().inset_0().occlude())
    }

    fn swap_below(&mut self, below: &mut Below) {
        if let Some(arts) = &mut below.arts {
            std::mem::swap(&mut self.reading.arts, arts);
        }
        std::mem::swap(&mut self.reading.threads_read, &mut below.threads);
    }

    /// Does `f` with the page behind in front, and puts everything back. Only for what reads: nothing it draws may
    /// look at the window's state later than now.
    fn with_behind<R>(&mut self, is: &Behind, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let picked = (self.code.selection.take(), self.code.lines.take());
        let done = match is {
            Behind::Log => {
                self.history.history_view = false;
                let done = f(self);
                self.history.history_view = true;
                Some(done)
            }
            Behind::List => {
                let front = self.stands_in(Standing::default());
                let done = f(self);
                self.stands_in(front);
                Some(done)
            }
            Behind::Visit(_) => self.in_visit_behind(f),
            Behind::Tab(id) => self.in_tab_behind(*id, f),
        };
        (self.code.selection, self.code.lines) = picked;
        done
    }
}

/// The moving page's shadow on the one below.
fn shade(out: f32, ends: f32) -> impl Iterator<Item = Div> {
    feel::SHADE_FALLS.windows(2).map(move |two| {
        let ((from, near), (to, far)) = (two[0], two[1]);
        let ink = |part: f32| gpui::black().opacity(feel::SHADE * ends * part);
        let fades = gpui::linear_gradient(
            90.,
            gpui::linear_color_stop(ink(far), 0.),
            gpui::linear_color_stop(ink(near), 1.),
        );
        let (w, left) = (feel::SHADE_W * (to - from), out - feel::SHADE_W * to);
        div().absolute().top_0().bottom_0().left(px(left)).w(px(w)).bg(fades)
    })
}

fn step(ev: &ScrollEvent, cx: &App) -> Step {
    let phase = match ev.touch_phase {
        TouchPhase::Started => Phase::Began,
        TouchPhase::Moved => Phase::Moved,
        TouchPhase::Ended => Phase::Ended,
        TouchPhase::Cancelled => Phase::Cancelled,
    };
    let by = ev.delta.pixel_delta(px(1.));
    Step {
        phase: system::phase().unwrap_or(phase),
        by: (f32::from(by.x), f32::from(by.y)),
        wheel: !matches!(ev.delta, ScrollDelta::Pixels(_)),
        taken: swipe::taken(),
        at: cx.background_executor().now(),
    }
}

/// What the Mac says of it.
#[cfg(target_os = "macos")]
mod system {
    use super::Phase;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEvent, NSEventPhase, NSEventType};

    /// "Swipe between pages" in the trackpad's settings is on, and with two fingers.
    pub(super) fn swipes() -> bool {
        NSEvent::isSwipeTrackingFromScrollEventsEnabled()
    }

    /// The phase of the scroll being heard. GPUI says of a gesture the system took away only that it moved.
    pub(super) fn phase() -> Option<Phase> {
        let event = NSApplication::sharedApplication(MainThreadMarker::new()?).currentEvent()?;
        let ended = event.r#type() == NSEventType::ScrollWheel && event.phase() == NSEventPhase::Cancelled;
        ended.then_some(Phase::Cancelled)
    }
}

/// Everywhere else it goes by what GPUI says, and on Linux that is never that fingers came down or lifted: its
/// Wayland and X11 clients call every step `Moved`. A gesture that never begins is never a swipe.
#[cfg(not(target_os = "macos"))]
mod system {
    pub(super) fn swipes() -> bool {
        true
    }

    pub(super) fn phase() -> Option<super::Phase> {
        None
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::app::Pane;
    use crate::app::{Load, detail::read::follows_writes::page_up};
    use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, point, size};
    use std::time::Duration;

    /// The page in front: its key, whether the log is over it, and its pane.
    type Stood = (Option<DetailKey>, bool, Pane);

    impl Main {
        pub(in crate::app) fn stood(&self) -> Stood {
            let pane = if self.reading.detail_key.is_some() { self.reading.pane } else { Pane::Overview };
            (self.reading.detail_key.clone(), self.history.history_view, pane)
        }

        /// The page drawn below the one that moves.
        pub(in crate::app) fn stood_behind(&mut self) -> Option<Stood> {
            self.behind(|m| m.stood())
        }

        /// What `f` sees as the page below is drawn.
        pub(in crate::app) fn behind<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
            let mut below = self.swiping.below.take()?;
            self.swap_below(&mut below);
            let is = below.is.clone();
            let out = self.with_behind(&is, f);
            self.swap_below(&mut below);
            self.swiping.below = Some(below);
            out
        }
    }

    fn sends(cx: &mut VisualTestContext, touch_phase: TouchPhase, (x, y): (f32, f32)) {
        cx.simulate_event(ScrollEvent {
            position: point(px(600.), px(450.)),
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            touch_phase,
            ..Default::default()
        });
        cx.executor().advance_clock(Duration::from_millis(8));
    }

    /// Two fingers come down and go by `by` in each step.
    pub(in crate::app) fn pulls(cx: &mut VisualTestContext, by: &[(f32, f32)]) {
        sends(cx, TouchPhase::Started, (0., 0.));
        by.iter().for_each(|by| sends(cx, TouchPhase::Moved, *by));
    }

    pub(in crate::app) fn lifts(cx: &mut VisualTestContext) {
        sends(cx, TouchPhase::Ended, (0., 0.));
    }

    pub(in crate::app) fn swipes(cx: &mut VisualTestContext, by: &[(f32, f32)]) {
        pulls(cx, by);
        lifts(cx);
    }

    /// Time goes by until the page that was let go is at its end.
    pub(in crate::app) fn comes_to_rest(cx: &mut VisualTestContext) {
        for _ in 0..80 {
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
    }

    const FAR: [(f32, f32); 10] = [(60., 0.); 10];

    /// A pull request over the list, its description `body`.
    fn read(cx: &mut TestAppContext, body: String, f: impl FnOnce(&Entity<Main>, &mut VisualTestContext)) {
        let (main, cx, fake, id, _dir) = page_up(cx);
        cx.simulate_resize(size(px(1200.), px(900.)));
        main.update(cx, |m, cx| {
            m.settings = None;
            let mut change = crate::change::tests::pr_change(Vec::new());
            change.pr = Some(murdock_core::forge::Forge::get_pr(&*fake, id).unwrap());
            change.description = body.into();
            let key = DetailKey::Pr { repo: 0, id };
            m.switch_tab(None, cx);
            m.reading.drop_kept(|_| true);
            m.reading.kept.push((key, change, std::time::Instant::now()));
            m.open_pr(0, id, cx);
        });
        cx.run_until_parked();
        assert!(main.read_with(cx, |m, _| matches!(m.reading.detail(), Some(Load::Ready(_)))));
        f(&main, cx);
    }

    fn moving(main: &Entity<Main>, cx: &VisualTestContext) -> bool {
        main.read_with(cx, |m, _| m.swiping.below.is_some())
    }

    fn home(main: &Entity<Main>, cx: &VisualTestContext) -> bool {
        main.read_with(cx, |m, _| m.at_home())
    }

    #[test]
    fn what_scrolls_sideways_goes_first() {
        crate::app::keyboard::tests::as_the_window(|cx| {
            let code = format!("```\n{}```\n", format!("{}\n", "a line that runs on ".repeat(40)).repeat(60));
            read(cx, code, |main, cx| {
                // The code goes to its right: no page is there to go to.
                swipes(cx, &[(-50., 0.); 4]);
                comes_to_rest(cx);
                swipes(cx, &[(50., 0.); 9]);
                assert!(!moving(main, cx), "the code goes back, and stops there");
                comes_to_rest(cx);
                assert!(!home(main, cx));
                swipes(cx, &FAR);
                assert!(moving(main, cx), "it has nothing more to show there");
                comes_to_rest(cx);
                assert!(home(main, cx));
            });
        });
    }

    #[test]
    fn a_scroll_stays_one_and_so_does_a_swipe() {
        crate::app::keyboard::tests::as_the_window(|cx| {
            read(cx, "A line of text.\n\n".repeat(200), |main, cx| {
                let at = |cx: &VisualTestContext| {
                    main.read_with(cx, |m, _| m.reading.detail_view.overview.offset().y)
                };
                pulls(cx, &[(3., -20.); 5]);
                let down = at(cx);
                assert!(down < px(-50.), "the text scrolls: {down}");
                FAR.iter().for_each(|by| sends(cx, TouchPhase::Moved, *by));
                lifts(cx);
                assert!(!moving(main, cx), "and is no swipe however it goes on");
                pulls(cx, &FAR);
                sends(cx, TouchPhase::Moved, (0., 40.));
                assert_eq!(at(cx), down, "nor does a page that is swiped scroll");
            });
        });
    }

    #[test]
    fn nothing_is_swiped_under_a_dialog() {
        crate::app::keyboard::tests::as_the_window(|cx| {
            read(cx, "Text.".into(), |main, cx| {
                main.update_in(cx, |m, window, cx| m.open_about(window, cx));
                cx.run_until_parked();
                swipes(cx, &FAR);
                assert!(!moving(main, cx), "a dialog is up");
                comes_to_rest(cx);
                assert!(!home(main, cx));
            });
        });
    }

    #[test]
    fn a_key_is_for_the_page_that_was_swiped_to() {
        crate::app::keyboard::tests::as_the_window(|cx| {
            read(cx, "Text.".into(), |main, cx| {
                cx.update(|_, cx| {
                    cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default())))
                });
                swipes(cx, &FAR);
                cx.run_until_parked();
                cx.simulate_keystrokes(if cfg!(target_os = "macos") {
                    "shift-cmd-o"
                } else {
                    "ctrl-shift-o"
                });
                assert!(home(main, cx), "it is one page back");
                assert!(main.read_with(cx, |m, _| m.is_up(Layer::Palette)), "and there the key is pressed");
            });
        });
    }

    #[test]
    fn what_comes_up_under_the_fingers_ends_it() {
        crate::app::keyboard::tests::as_the_window(|cx| {
            read(cx, "A line of text.\n\n".repeat(200), |main, cx| {
                pulls(cx, &[(3., 0.), (3., 0.)]);
                main.update_in(cx, |m, window, cx| m.open_about(window, cx));
                cx.run_until_parked();
                FAR.iter().for_each(|by| sends(cx, TouchPhase::Moved, *by));
                lifts(cx);
                assert!(!moving(main, cx) && !home(main, cx));
                main.update(cx, |m, cx| m.close_about(cx));
                comes_to_rest(cx);
                swipes(cx, &[(0., -20.); 5]);
                let at = main.read_with(cx, |m, _| m.reading.detail_view.overview.offset().y);
                assert!(at < px(-50.), "the page still scrolls: {at}");
            });
        });
    }

    #[test]
    fn a_page_that_comes_back_stands_as_it_did() {
        crate::app::keyboard::tests::as_the_window(|cx| {
            read(cx, "The first words of it.".into(), |main, cx| {
                use crate::select::{Selection, Spot, column::PAGE};
                // Over another pull request, whose texts have the same places.
                main.update(cx, |m, cx| {
                    let mut change = crate::change::tests::pr_change(Vec::new());
                    change.pr.as_mut().unwrap().title = "Another".into();
                    change.description = "Other words, which nobody selected.".to_string().into();
                    let key = DetailKey::Pr { repo: 0, id: 999 };
                    m.reading.kept.push((key.clone(), change, std::time::Instant::now()));
                    m.go_in_place(key, cx);
                });
                cx.run_until_parked();
                let title = cx.debug_bounds("page-title").expect("the title");
                let words = murdock_kit::text::words(PAGE);
                let spot = |at: usize, byte: usize| Spot { at: words[at].0, byte };
                let last = words.len() - 1;
                let all = Selection::all(PAGE, spot(0, 0), spot(last, words[last].1.text.len()));
                main.update(cx, |m, cx| {
                    m.code.selection = Some(all);
                    crate::frames::notify(cx);
                });
                cx.run_until_parked();
                let took = |cx: &VisualTestContext| main.read_with(cx, |m, _| m.selected_text(PAGE));
                let said = took(cx).expect("the page is selected");
                pulls(cx, &FAR);
                cx.run_until_parked();
                let out = cx.debug_bounds("page-title").expect("it moves");
                assert_eq!(
                    (out.left(), out.size),
                    (title.left() + px(540.), title.size),
                    "as wide as it was"
                );
                assert_eq!(took(cx).as_ref(), Some(&said));
                sends(cx, TouchPhase::Cancelled, (0., 0.));
                comes_to_rest(cx);
                assert!(!moving(main, cx) && !home(main, cx));
                assert_eq!((took(cx), cx.debug_bounds("page-title")), (Some(said), Some(title)));
            });
        });
    }

    #[test]
    fn a_page_with_a_margin_keeps_it() {
        crate::app::keyboard::tests::as_the_window(|cx| {
            read(cx, "Text.".into(), |main, cx| {
                let pr = main.read_with(cx, |m, _| m.reading.detail_key.clone());
                let commit = DetailKey::Commit { repo: 0, sha: "a".repeat(40) };
                main.update(cx, |m, cx| {
                    m.reading.keep(commit.clone(), crate::page::tests::commit_change());
                    m.go_in_place(commit, cx)
                });
                cx.run_until_parked();
                assert!(main.read_with(cx, |m, _| m.expanded()), "it has a margin at both sides");
                let sheet = cx.debug_bounds("sheet").unwrap();
                pulls(cx, &FAR);
                cx.run_until_parked();
                let out = cx.debug_bounds("sheet").unwrap();
                assert_eq!((out.left(), out.size), (sheet.left() + px(540.), sheet.size));
                lifts(cx);
                comes_to_rest(cx);
                assert_eq!(main.read_with(cx, |m, _| m.reading.detail_key.clone()), pr);
            });
        });
    }

    #[test]
    fn a_press_does_not_wait_for_the_page() {
        crate::app::keyboard::tests::as_the_window(|cx| {
            read(cx, "Text.".into(), |main, cx| {
                swipes(cx, &FAR);
                cx.run_until_parked();
                assert!(moving(main, cx) && !home(main, cx));
                cx.simulate_click(point(px(20.), px(450.)), Modifiers::none());
                assert_eq!((moving(main, cx), home(main, cx)), (false, true), "it is there at once");
            });
        });
    }

    #[test]
    fn with_less_motion_it_is_there_at_once() {
        crate::app::keyboard::tests::as_the_window(|cx| {
            read(cx, "Text.".into(), |main, cx| {
                cx.update(|_, cx| cx.set_reduce_motion(true));
                pulls(cx, &FAR);
                assert!(moving(main, cx), "it goes with the fingers");
                lifts(cx);
                cx.update(|window, _| window.refresh());
                cx.run_until_parked();
                assert!(!moving(main, cx) && home(main, cx), "and nothing moves by itself");
            });
        });
    }

    #[test]
    fn neither_a_wheel_nor_fingers_nobody_saw_come_down_swipe() {
        crate::app::keyboard::tests::as_the_window(|cx| {
            read(cx, "Text.".into(), |main, cx| {
                for touch_phase in
                    [TouchPhase::Started, TouchPhase::Moved, TouchPhase::Moved, TouchPhase::Ended]
                {
                    cx.simulate_event(ScrollEvent {
                        position: point(px(600.), px(450.)),
                        delta: ScrollDelta::Lines(point(9., 0.)),
                        touch_phase,
                        ..Default::default()
                    });
                }
                // As Linux sends a trackpad: it never says that fingers came down.
                FAR.iter().for_each(|by| sends(cx, TouchPhase::Moved, *by));
                assert!(!moving(main, cx));
            });
        });
    }
}
