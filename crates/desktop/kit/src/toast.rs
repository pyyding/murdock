//! What the window says in its corner: how long each stays, which of them are seen, where they stand and how they
//! come and go. What one says, how it looks and what its button does is its owner's.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Context, Element, ElementId, FocusHandle, GlobalElementId,
    HitboxBehavior, InspectorElementId, InteractiveElement, IntoElement, LayoutId, MouseExitEvent,
    MouseMoveEvent, ParentElement, Pixels, Point, SharedString, Size, Style, Styled, Window, WindowId, div,
    point, px, size,
};

use crate::order::Glide;
use crate::popup::{self, Motion, Picture};

/// Over every card and every menu.
pub const LAYER: usize = popup::LAYER + 1;
/// How many that go by themselves are kept. One that waits to be dismissed is never pushed out.
const KEPT: usize = 5;
/// How many are seen until the pointer or the keyboard is in them: more would lie over what a page has at its right.
const DECK: usize = 1;
/// Between one and the next.
const GAP: f32 = 8.;
/// What says how many more there are is this high.
pub const MORE_H: f32 = 32.;
/// Between the highest and the window's edge.
const MARGIN: f32 = 8.;
/// How far one rises as it comes.
const RISE: f32 = 8.;
const TICK: Duration = Duration::from_millis(100);

pub struct Toast<T> {
    pub id: u64,
    pub about: T,
    /// How often it was told.
    pub count: u32,
    /// The same words again are the same toast.
    says: SharedString,
    /// How much longer it stays. None: until it is dismissed.
    left: Option<Duration>,
    /// How long its clock has run.
    stood: Duration,
    /// No frame had it yet. Its clock starts with the first.
    new: bool,
    leaving: bool,
    listed: bool,
    /// Nobody was in the toasts since it came, and it has to be looked at: one that came later stands behind it.
    holds: bool,
    there: Motion,
    seen: Motion,
    /// How far over the corner it stands.
    up: Option<Glide>,
    size: Option<Size<Pixels>>,
    /// Round it while it is only a picture.
    round: Option<FocusHandle>,
}

struct Pile<T> {
    /// The one in front first: the newest that nobody looked at and has to be, else the newest.
    list: Vec<Toast<T>>,
    next: u64,
    /// The clocks ran when they were last looked at, which was then.
    ran: Option<Instant>,
    ticking: bool,
    /// The pointer or the keyboard is in it.
    open: bool,
    focus: Option<FocusHandle>,
}

/// All of one window.
pub struct Toasts<T>(Rc<RefCell<Pile<T>>>);

impl<T> Clone for Toasts<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Default for Toasts<T> {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(Pile {
            list: Vec::new(),
            next: 0,
            ran: None,
            ticking: false,
            open: false,
            focus: None,
        })))
    }
}

/// What is known of a window from one frame to the next, with or without a toast in it.
#[derive(Clone, Copy, Default)]
struct Known {
    /// Where its toasts stand, as they were drawn last.
    at: Option<Bounds<Pixels>>,
    /// The pointer has left it.
    out: bool,
}

thread_local! {
    static KNOWN: RefCell<HashMap<WindowId, Known>> = RefCell::new(HashMap::new());
}

fn known<R>(window: &Window, with: impl FnOnce(&mut Known) -> R) -> R {
    KNOWN.with_borrow_mut(|all| with(all.entry(window.window_handle().window_id()).or_default()))
}

/// Whether a press here is in a toast, and so is nothing to what lies under it.
pub fn over(at: Point<Pixels>, window: &Window) -> bool {
    known(window, |known| known.at.is_some_and(|stand| stand.contains(&at)))
}

/// The window's half, for `edge::watch`: one may come where the pointer was when it left the window.
pub(crate) fn listen(window: &mut Window) {
    window.on_mouse_event(|_: &MouseExitEvent, phase, window, _| {
        if phase.capture() {
            known(window, |known| known.out = true);
        }
    });
    window.on_mouse_event(|_: &MouseMoveEvent, phase, window, _| {
        if phase.capture() {
            known(window, |known| known.out = false);
        }
    });
}

/// How many of those this high, the first in front, are seen in `room`. The first always is.
fn listed(heights: &[f32], open: bool, room: f32) -> usize {
    let most = if open { heights.len() } else { heights.len().min(DECK) };
    let (mut fit, mut high) = (0, -GAP);
    for h in &heights[..most] {
        high += GAP + h;
        let more = if fit + 1 < heights.len() { MORE_H } else { 0. };
        if fit > 0 && high + more > room {
            break;
        }
        fit += 1;
    }
    fit
}

impl<T> Pile<T> {
    fn staying(&mut self) -> impl Iterator<Item = &mut Toast<T>> {
        self.list.iter_mut().filter(|t| !t.leaving)
    }

    fn push(&mut self, says: SharedString, stays: Option<Duration>, holds: bool, about: T) {
        let behind = |list: &[Toast<T>]| match holds {
            true => 0,
            false => list.iter().rposition(|t| !t.leaving && t.holds).map_or(0, |last| last + 1),
        };
        match self.list.iter().position(|t| !t.leaving && t.says == says) {
            Some(ix) => {
                let was = self.list.remove(ix);
                let toast = Toast {
                    about,
                    left: stays,
                    stood: Duration::ZERO,
                    new: true,
                    holds,
                    count: was.count + 1,
                    ..was
                };
                self.list.insert(behind(&self.list), toast);
            }
            None => {
                self.next += 1;
                let mut seen = Motion::default();
                seen.to = 1.;
                let toast = Toast {
                    id: self.next,
                    about,
                    count: 1,
                    says,
                    left: stays,
                    stood: Duration::ZERO,
                    new: true,
                    leaving: false,
                    listed: true,
                    holds,
                    there: Motion::default(),
                    seen,
                    up: None,
                    size: None,
                    round: None,
                };
                self.list.insert(behind(&self.list), toast);
            }
        }
        self.staying().filter(|t| t.left.is_some()).skip(KEPT).for_each(|t| t.leaving = true);
    }

    /// Every clock goes on by the time since they were last looked at, if they ran then. Whether one ran out.
    fn clocks(&mut self, now: Instant, runs: bool) -> bool {
        let ran = std::mem::replace(&mut self.ran, runs.then_some(now));
        let gone = ran.map_or(Duration::ZERO, |ran| now.saturating_duration_since(ran));
        let mut out = false;
        for t in self.staying() {
            if std::mem::take(&mut t.new) {
                continue;
            }
            t.stood += gone;
            if let Some(left) = t.left.as_mut() {
                *left = left.saturating_sub(gone);
                t.leaving = left.is_zero();
                out |= t.leaving;
            }
        }
        out
    }

    fn waits(&self) -> bool {
        self.ran.is_some() && self.list.iter().any(|t| !t.leaving && t.left.is_some())
    }

    /// Which of them are seen in `room` from now on. Those that are gone are let go of.
    fn turns(&mut self, room: f32, now: Instant, moves: bool) {
        self.list.retain(|t| !(t.leaving && t.there.rests(now) && t.there.at(now) == 0.));
        let high = |t: &Toast<T>| t.size.map(|size| f32::from(size.height));
        let tallest = self.list.iter().filter_map(high).fold(0., f32::max);
        let heights: Vec<f32> = self.staying().map(|t| high(t).unwrap_or(tallest)).collect();
        let (fit, open) = (listed(&heights, self.open, room), self.open);
        // Over one that holds, the newest that goes by itself is seen too: it answers a press.
        let answer = match self.staying().next().is_some_and(|t| t.holds) && !open {
            true => self.staying().position(|t| !t.holds && t.left.is_some()),
            false => None,
        };
        let more = if heights.len() > 2 { MORE_H } else { 0. };
        let answer = answer.filter(|nth| heights[0] + GAP + heights[*nth] + more <= room);
        let goes = |motion: &mut Motion, there: bool| {
            let to = if there { 1. } else { 0. };
            if motion.to != to {
                motion.send(to, now, moves);
            }
        };
        for (nth, t) in self.staying().enumerate() {
            t.listed = nth < fit || Some(nth) == answer;
            t.holds &= !(open && t.listed);
            goes(&mut t.seen, t.listed);
        }
        self.list.iter_mut().for_each(|t| goes(&mut t.there, !t.leaving));
    }

    /// Sends each to its place over the corner. How much room they take, and how many more there are.
    fn places(&mut self, now: Instant, moves: bool) -> (Size<Pixels>, usize) {
        let (mut next, mut last, mut wide, mut more) = (0., 0., px(0.), 0);
        for t in self.staying() {
            let size = t.size.unwrap_or_default();
            if t.listed {
                (last, next) = (next, next + f32::from(size.height) + GAP);
                wide = wide.max(size.width);
            } else {
                more += 1;
            }
            t.up.get_or_insert(Glide::at_rest(last, now)).send(last, now, moves);
        }
        let high = next - GAP + if more > 0 { MORE_H } else { 0. };
        (size(wide, px(high.max(0.))), more)
    }
}

impl<T: 'static> Toasts<T> {
    /// It is told, in front of the others. `stays` is how long, or until it is dismissed.
    /// `holds`: what comes later is not seen before somebody looked at this one.
    pub fn push(&self, says: impl Into<SharedString>, stays: Option<Duration>, holds: bool, about: T) {
        self.0.borrow_mut().push(says.into(), stays, holds, about);
    }

    /// What the one that says this is about.
    pub fn told<R>(&self, says: &str, reads: impl FnOnce(&T) -> R) -> Option<R> {
        self.0.borrow().list.iter().find(|t| !t.leaving && t.says == says).map(|t| reads(&t.about))
    }

    /// Whether one of those that `draw`'s `more` counts is such.
    pub fn hides(&self, such: impl Fn(&T) -> bool) -> bool {
        self.0.borrow().list.iter().any(|t| !t.leaving && !t.listed && such(&t.about))
    }

    pub fn dismiss(&self, id: u64) {
        self.0.borrow_mut().staying().filter(|t| t.id == id).for_each(|t| t.leaving = true);
    }

    /// Those about this go: it counts no longer.
    pub fn clear(&self, counts_not: impl Fn(&T) -> bool) {
        self.0.borrow_mut().staying().filter(|t| counts_not(&t.about)).for_each(|t| t.leaving = true);
    }

    /// What each that stays has to say to this.
    pub fn read<R>(&self, reads: impl FnMut(&T) -> Option<R>) -> Vec<R> {
        self.0.borrow().list.iter().filter(|t| !t.leaving).map(|t| &t.about).filter_map(reads).collect()
    }

    /// Changes those that `change` has something for, which stay as long as it says from when they were told.
    pub fn change(&self, change: impl Fn(&mut T) -> Option<Option<Duration>>) {
        for t in self.0.borrow_mut().staying() {
            if let Some(stays) = change(&mut t.about) {
                t.left = stays.map(|stays| stays.saturating_sub(t.stood));
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.borrow().list.iter().all(|t| t.leaving)
    }

    /// Looks who is in them and whether the window is in front, and lets the clocks go on. Whether what is seen
    /// changes by it.
    fn looks(&self, window: &mut Window, cx: &mut App) -> bool {
        let mut pile = self.0.borrow_mut();
        // by hand: whether the pointer is in them, and no place.
        let pointer = over(window.mouse_position(), window) && !known(window, |known| known.out);
        let open = pointer || pile.focus.as_ref().is_some_and(|focus| focus.contains_focused(window, cx));
        let runs = window.is_window_active() && !open;
        let ran_out = pile.clocks(cx.background_executor().now(), runs);
        let turned = std::mem::replace(&mut pile.open, open) != open;
        let starts = !pile.ticking && pile.waits();
        pile.ticking |= starts;
        drop(pile);
        if starts {
            self.ticks(window, cx);
        }
        ran_out || turned
    }

    /// Only while a clock runs: what starts one again draws a frame.
    fn ticks(&self, window: &mut Window, cx: &mut App) {
        let pile = Rc::downgrade(&self.0);
        let tick = move |window: &mut Window, cx: &mut App| {
            let Some(toasts) = pile.upgrade().map(Toasts) else { return false };
            if toasts.looks(window, cx) {
                window.refresh();
            }
            let mut pile = toasts.0.borrow_mut();
            pile.ticking = pile.waits();
            pile.ticking
        };
        window
            .spawn(cx, async move |cx| {
                loop {
                    cx.background_executor().timer(TICK).await;
                    if !cx.update(&tick).unwrap_or(false) {
                        break;
                    }
                }
            })
            .detach();
    }

    /// All of them, the newest at the bottom, so far from the window's right and bottom edge, `over` every card or
    /// under them. `card` draws one, and `more` says how many are not seen.
    pub fn draw<V: 'static>(
        &self,
        corner: Point<Pixels>,
        over: bool,
        window: &mut Window,
        cx: &mut Context<V>,
        card: impl Fn(&Toast<T>, &mut Context<V>) -> AnyElement,
        more: impl Fn(usize) -> AnyElement + 'static,
    ) -> Option<AnyElement> {
        self.looks(window, cx);
        let (now, moves) = (cx.background_executor().now(), !cx.reduce_motion());
        let room = f32::from(window.viewport_size().height - corner.y) - MARGIN;
        let mut pile = self.0.borrow_mut();
        pile.turns(room, now, moves);
        for t in pile.list.iter_mut().filter(|t| t.leaving || !t.listed) {
            t.round.get_or_insert_with(|| cx.focus_handle());
        }
        if pile.list.is_empty() {
            known(window, |known| known.at = None);
            return None;
        }
        let focus = pile.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        drop(pile);
        let mut cards: Vec<_> = {
            let pile = self.0.borrow();
            let drawn = pile.list.iter().filter(|t| t.listed || !t.seen.rests(now));
            let draws = |t: &Toast<T>| {
                let level = t.there.at(now) * t.seen.at(now);
                let heard = t.listed && !t.leaving;
                let round = t.round.clone().filter(|_| !heard);
                let card = Picture::of(("toast", t.id), round, div().opacity(level).child(card(t, cx)));
                Card { id: t.id, heard, card: card.into_any_element() }
            };
            drawn.map(draws).collect()
        };
        // The newest is drawn last, over the others, and those that leave under all of them.
        cards.reverse();
        cards.sort_by_key(|card| card.heard);
        let corner = Corner { toasts: self.clone(), cards, more: Box::new(more), at: corner, over };
        // It takes no room, so no press gives it the keyboard.
        let held = div().absolute().size_0().track_focus(&focus);
        Some(
            held.child(gpui::deferred(corner).with_priority(if over { LAYER } else { 0 })).into_any_element(),
        )
    }
}

struct Card {
    id: u64,
    /// One on its way out, or not seen, hears no press.
    heard: bool,
    card: AnyElement,
}

struct Corner<T> {
    toasts: Toasts<T>,
    cards: Vec<Card>,
    more: Box<dyn Fn(usize) -> AnyElement>,
    at: Point<Pixels>,
    over: bool,
}

impl<T: 'static> Element for Corner<T> {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (window.request_layout(Style { position: gpui::Position::Absolute, ..Style::default() }, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let (now, moves) = (cx.background_executor().now(), !cx.reduce_motion());
        let natural = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
        let laid: Vec<_> =
            self.cards.iter_mut().map(|c| c.card.layout_as_root(natural, window, cx)).collect();
        let all = window.viewport_size();
        let corner = point(all.width - self.at.x, all.height - self.at.y);

        let mut pile = self.toasts.0.borrow_mut();
        for (card, size) in self.cards.iter().zip(&laid) {
            pile.list.iter_mut().filter(|t| t.id == card.id).for_each(|t| t.size = Some(*size));
        }
        let (takes, more) = pile.places(now, moves);
        let whole = Bounds { origin: point(corner.x - takes.width, corner.y - takes.height), size: takes };
        let at = (takes.height > px(0.)).then_some(whole);
        let rests =
            |t: &Toast<T>| t.there.rests(now) && t.seen.rests(now) && t.up.is_none_or(|up| up.rests(now));
        let still = pile.list.iter().all(|t| !t.leaving && rests(t));
        let origin = |id: u64, size: &Size<Pixels>| {
            let t = pile.list.iter().find(|t| t.id == id);
            let up = t.map_or(0., |t| t.up.map_or(0., |up| up.at(now)) - RISE * (1. - t.there.at(now)));
            point(corner.x - size.width, corner.y - px(up) - size.height).map(|p| p.round())
        };
        let stands: Vec<_> = self.cards.iter().zip(&laid).map(|(card, size)| origin(card.id, size)).collect();
        drop(pile);

        // Under a card a press is the card's.
        known(window, |known| known.at = at.filter(|_| self.over));
        if let Some(at) = at {
            window.insert_hitbox(at, HitboxBehavior::BlockMouse);
        }
        for (card, origin) in self.cards.iter_mut().zip(stands) {
            card.card.prepaint_at(origin, window, cx);
        }
        let more = (more > 0).then(|| {
            let mut more = (self.more)(more);
            let takes = more.layout_as_root(natural, window, cx);
            more.prepaint_at(point(corner.x - takes.width, whole.top()), window, cx);
            more
        });
        // They may have come under a pointer that stands still, or gone from under it.
        if self.toasts.looks(window, cx) {
            window.on_next_frame(|window, _| window.refresh());
        } else if !still {
            window.request_animation_frame();
        }
        more
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        more: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (moved, left) = (self.toasts.clone(), self.toasts.clone());
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
            if phase.capture() && moved.looks(window, cx) {
                window.refresh();
            }
        });
        window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
            if phase.capture() && left.looks(window, cx) {
                window.refresh();
            }
        });
        self.cards.iter_mut().for_each(|card| card.card.paint(window, cx));
        more.iter_mut().for_each(|more| more.paint(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hover::Hover;
    use crate::popup::Popup;
    use crate::{drag, edge, menu};
    use gpui::{
        Modifiers, MouseButton, MouseDownEvent, Render, TestAppContext, VisualTestContext, prelude::*,
    };
    use proptest::prelude::*;

    #[derive(Debug, Clone, Copy)]
    enum Act {
        /// One that says this many, for so many tenths of a second, or until it is dismissed.
        Tell(usize, Option<u64>, bool),
        Dismiss(usize),
        Clear(usize),
        /// Somebody is in them, or the window is behind, or both, or neither.
        In(bool),
        Behind(bool),
        Wait(u64),
    }

    fn act() -> impl Strategy<Value = Act> {
        let stays = prop_oneof![3 => (1..40u64).prop_map(Some), 1 => Just(None)];
        prop_oneof![
            6 => (0..12usize, stays, prop::bool::weighted(0.2)).prop_map(|(says, stays, holds)| Act::Tell(says, stays, holds)),
            1 => (0..8usize).prop_map(Act::Dismiss),
            1 => (0..12usize).prop_map(Act::Clear),
            2 => any::<bool>().prop_map(Act::In),
            2 => any::<bool>().prop_map(Act::Behind),
            5 => (0..30u64).prop_map(Act::Wait),
        ]
    }

    fn pile() -> Pile<usize> {
        Rc::into_inner(Toasts::default().0).unwrap().into_inner()
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 4096, failure_persistence: None, ..Default::default() })]

        /// The law of the clock and the queue, against a list on paper that lives tenth by tenth. One
        /// stays for as long as it was given, counted only while nobody is in them and the window is in front;
        /// one that was given no time stays until it is dismissed, however many come after it; the same words
        /// again are the same one, in its place and with all its time. In front are those that have to be looked at,
        /// the newest first, until somebody was in them, and behind them the others.
        #[test]
        fn each_stays_for_its_own_time(acts in prop::collection::vec(act(), 1..40)) {
            let tenth = Duration::from_millis(100);
            let mut now = Instant::now();
            let mut pile = pile();
            let mut paper: Vec<(usize, Option<u64>, u32, bool)> = Vec::new();
            let (mut inside, mut behind) = (false, false);
            pile.clocks(now, true);
            for act in acts {
                match act {
                    Act::Tell(says, stays, holds) => {
                        pile.push(says.to_string().into(), stays.map(|t| tenth * t as u32), holds, says);
                        let was = paper.iter().position(|p| p.0 == says).map(|ix| paper.remove(ix).2);
                        let (front, rest): (Vec<_>, Vec<_>) = paper.drain(..).partition(|p| p.3);
                        let new = [(says, stays, was.unwrap_or(0) + 1, holds)];
                        paper = match holds {
                            true => new.into_iter().chain(front).chain(rest).collect(),
                            false => front.into_iter().chain(new).chain(rest).collect(),
                        };
                        let mut timed = 0;
                        paper.retain(|p| {
                            timed += usize::from(p.1.is_some());
                            p.1.is_none() || timed <= KEPT
                        });
                    }
                    Act::Dismiss(nth) => {
                        if let Some(t) = pile.staying().nth(nth) {
                            t.leaving = true;
                            paper.remove(nth);
                        }
                    }
                    Act::Clear(says) => {
                        pile.staying().filter(|t| t.about == says).for_each(|t| t.leaving = true);
                        paper.retain(|p| p.0 != says);
                    }
                    Act::In(on) => {
                        (inside, pile.open) = (on, on);
                        pile.turns(f32::MAX, now, false);
                        paper.iter_mut().for_each(|p| p.3 &= !on);
                    }
                    Act::Behind(on) => behind = on,
                    Act::Wait(tenths) => {
                        for _ in 0..tenths {
                            now += tenth;
                            if inside || behind {
                                continue;
                            }
                            paper.iter_mut().filter_map(|p| p.1.as_mut()).for_each(|left| *left -= 1);
                            paper.retain(|p| p.1 != Some(0));
                        }
                    }
                }
                pile.clocks(now, !inside && !behind);
                let got: Vec<_> = pile.staying().map(|t| (t.about, t.left, t.count)).collect();
                let want: Vec<_> = paper.iter().map(|p| (p.0, p.1.map(|t| tenth * t as u32), p.2)).collect();
                prop_assert_eq!(got, want, "after {:?}", act);
                prop_assert_eq!(pile.waits(), !inside && !behind && paper.iter().any(|p| p.1.is_some()));
            }
        }

        /// The law of the pile. The first is always seen and stands in the corner; those seen stand one over the
        /// other in the room there is, with what says how many more there are; nobody in them, one alone is
        /// seen, and somebody in them hides none that was. Each gets to its place, and none moves while it
        /// leaves.
        #[test]
        fn they_stand_one_over_the_other_in_the_room_there_is(
            heights in prop::collection::vec(20f32..120., 1..14), room in 20f32..1500.,
            leaving in prop::collection::vec(prop::bool::weighted(0.2), 14), moves: bool,
        ) {
            let mut now = Instant::now();
            let mut pile = pile();
            for (n, h) in heights.iter().enumerate() {
                pile.push(n.to_string().into(), None, false, n);
                pile.list[0].size = Some(size(px(300.), px(*h)));
            }
            let mut seen = 0;
            for open in [false, true] {
                pile.open = open;
                pile.turns(room, now, moves);
                let (takes, more) = pile.places(now, moves);
                now += Duration::from_secs(1);
                pile.turns(room, now, moves);
                let (n, high) = (heights.len(), f32::from(takes.height));
                let listed = pile.list.iter().filter(|t| t.listed).count();
                prop_assert!(listed >= seen.max(1) && listed + more == n, "{listed} and {more} of {n}");
                prop_assert!(open || listed <= DECK);
                prop_assert!(listed == 1 || high <= room + 0.01, "{high} in {room}");
                let mut from = 0.;
                for t in &pile.list[..listed] {
                    prop_assert!((t.up.unwrap().at(now) - from).abs() < 0.01 && t.seen.at(now) == 1.);
                    from += f32::from(t.size.unwrap().height) + GAP;
                }
                let more_h = if more > 0 { MORE_H } else { 0. };
                prop_assert!((from - GAP + more_h - high).abs() < 0.01);
                prop_assert!(pile.list[listed..].iter().all(|t| t.seen.at(now) == 0.));
                seen = listed;
            }
            let stood: Vec<_> = pile.list.iter().map(|t| (t.id, t.up.unwrap().at(now))).collect();
            pile.list.iter_mut().zip(&leaving).for_each(|(t, leaves)| t.leaving = *leaves);
            pile.turns(room, now, moves);
            pile.places(now, moves);
            let later = now + popup::LEAVE / 2;
            for t in pile.list.iter().filter(|t| t.leaving) {
                let was = stood.iter().find(|(id, _)| *id == t.id).unwrap().1;
                prop_assert_eq!(t.up.unwrap().at(later), was);
                prop_assert!(t.there.at(later) < 1. && moves == (t.there.at(later) > 0.));
            }
            pile.turns(room, now + popup::LEAVE, moves);
            prop_assert!(pile.list.iter().all(|t| !t.leaving), "what left is let go of");
        }
    }

    /// A failure nobody has looked at stays in the corner, and the answer to a press after it is seen over it for
    /// its time. Looked at, it holds no more.
    #[test]
    fn an_answer_is_seen_over_a_failure_that_holds() {
        let (mut now, mut pile) = (Instant::now(), pile());
        let stays = Some(Duration::from_secs(4));
        let hides = |pile: Pile<usize>, is| {
            let toasts = Toasts(Rc::new(RefCell::new(pile)));
            let hides = toasts.hides(|about| *about == is);
            (hides, Rc::into_inner(toasts.0).unwrap().into_inner())
        };
        let seen = |pile: &mut Pile<usize>, now| {
            pile.clocks(now, true);
            pile.staying().for_each(|t| t.size = Some(size(px(300.), px(50.))));
            pile.turns(1000., now, false);
            pile.staying().filter(|t| t.listed).map(|t| t.about).collect::<Vec<_>>()
        };
        pile.push("first".into(), None, true, 1);
        pile.push("second".into(), None, true, 2);
        assert_eq!(seen(&mut pile, now), [2]);
        pile.push("copied".into(), stays, false, 3);
        assert_eq!(seen(&mut pile, now), [2, 3]);
        pile.push("copied more".into(), stays, false, 4);
        assert_eq!(seen(&mut pile, now), [2, 4]);
        assert_eq!(pile.places(now, false).1, 2, "the others are counted");
        for (is, hidden) in [(1, true), (2, false), (3, true), (4, false)] {
            let said;
            (said, pile) = hides(pile, is);
            assert_eq!(said, hidden, "{is}");
        }
        now += Duration::from_secs(5);
        assert_eq!(seen(&mut pile, now), [2]);

        pile.open = true;
        assert_eq!(seen(&mut pile, now), [2, 1]);
        pile.open = false;
        pile.push("copied".into(), stays, false, 3);
        assert_eq!(seen(&mut pile, now), [3]);
    }

    /// A toast in the corner over every way to hang a card that a press closes, over a page that counts what
    /// it hears.
    struct Page {
        toasts: Toasts<&'static str>,
        way: usize,
        up: bool,
        card: popup::Shown<()>,
        hover: Hover,
        menu: menu::Shown<()>,
        heard: usize,
        acted: usize,
        keys: FocusHandle,
    }

    const HOVER: usize = 1;
    const MENU: usize = 2;
    const FIELD: usize = 3;
    const WAYS: usize = 4;
    const W: f32 = 200.;
    const H: f32 = 40.;

    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            edge::new_frame();
            self.menu.sweep(cx);
            let hears =
                |this: &mut Self, _: &MouseDownEvent, _: &mut Window, _: &mut Context<Self>| this.heard += 1;
            // As large as the window, so the toast lies over it.
            let card = || div().w(px(700.)).h(px(500.));
            let hung = match self.way {
                HOVER => self.hover.drawn(cx).map(|_| self.hover.hang_at(None, div(), card())),
                _ => self.card.drawn(cx).map(|(popup, ())| popup.hang(div(), card())),
            };
            let owner = self.hover.owner(0, div().size(px(10.)).relative());
            // It ends with a press elsewhere and takes none.
            let me = cx.entity();
            let ends =
                move |ev: &MouseDownEvent, phase: gpui::DispatchPhase, window: &mut Window, cx: &mut App| {
                    if phase.capture() && !popup::taken(ev, window) {
                        me.update(cx, |this, _| this.up = false);
                    }
                };
            let field = gpui::canvas(|_, _, _| (), move |_, (), window, _| window.on_mouse_event(ends));
            let menu = self
                .menu
                .drawn(cx)
                .map(|(menu, ())| menu.hang(div(), card().child(menu.item(0, div().id("item").size_full()))));
            let keys = self.keys.clone();
            let toasts = self.toasts.clone();
            let toast = toasts.draw(
                point(px(12.), px(12.)),
                true,
                window,
                cx,
                move |toast, cx| {
                    let (id, says) = (toast.id as usize, toast.about);
                    let act = cx.listener(|this, _, _, _| this.acted += 1);
                    let button = div().id(("act", id)).track_focus(&keys).size(px(20.)).on_click(act);
                    div()
                        .w(px(W))
                        .h(px(H))
                        .debug_selector(move || says.into())
                        .child(button)
                        .into_any_element()
                },
                |_| div().into_any_element(),
            );
            div()
                .id("page")
                .size_full()
                .child(edge::watch())
                .children((self.way == FIELD).then_some(field))
                .on_mouse_down(MouseButton::Left, cx.listener(hears))
                .on_mouse_down(MouseButton::Right, cx.listener(hears))
                .on_click(cx.listener(|this, _, _, _| this.heard += 1))
                // Drawn before the rest, and over it.
                .children(toast)
                .child(owner)
                .children(hung)
                .children(menu)
        }
    }

    fn page(app: &mut TestAppContext) -> (gpui::Entity<Page>, &mut VisualTestContext) {
        drag::forget();
        let (page, cx) = app.add_window_view(|_, cx| Page {
            toasts: Toasts::default(),
            way: 0,
            up: false,
            card: Default::default(),
            hover: Hover::at_rest(),
            menu: Default::default(),
            heard: 0,
            acted: 0,
            keys: cx.focus_handle(),
        });
        cx.simulate_resize(size(px(800.), px(600.)));
        cx.update(|window, _| window.activate_window());
        (page, cx)
    }

    /// The next frame, so much later, with the ticks there were until then.
    fn draws(cx: &mut VisualTestContext, ms: u64) {
        for _ in 0..ms / 100 {
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
        }
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.refresh();
        });
        cx.run_until_parked();
    }

    fn is_there(cx: &mut VisualTestContext, says: &'static str) -> bool {
        draws(cx, 0);
        cx.debug_bounds(says).is_some()
    }

    const ON: Point<Pixels> = Point { x: px(700.), y: px(580.) };
    const OFF: Point<Pixels> = Point { x: px(760.), y: px(200.) };

    /// Checked for every way to hang a card that a press closes.
    #[gpui::test]
    fn a_press_in_a_toast_is_nothing_to_what_lies_under_it(app: &mut TestAppContext) {
        let (page, cx) = page(app);
        page.read_with(cx, |p, _| p.toasts.push("a", None, false, "a"));
        draws(cx, 1000);
        let at = cx.debug_bounds("a").expect("it is there");
        assert_eq!((at.right(), at.bottom()), (px(788.), px(588.)));
        let button = at.origin + point(px(10.), px(10.));
        for way in 0..WAYS {
            for button_of in [MouseButton::Left, MouseButton::Right] {
                cx.update(|window, cx| {
                    page.update(cx, |p, cx| {
                        (p.way, p.up, p.heard) = (way, true, 0);
                        let place: popup::Place = point(px(8.), px(8.)).into();
                        match way {
                            HOVER => p.hover.pin(0, cx),
                            MENU => {
                                let picks = |_, _: &mut Window, _: &mut App| {
                                    panic!("the item under it is not chosen")
                                };
                                let menu = menu::Menu::open(place, window, cx, picks);
                                menu.lists(vec![menu::Item::new("item")]);
                                p.menu.open(menu, (), cx);
                            }
                            FIELD => {}
                            _ => p.card.open(Popup::open(place, cx), (), cx),
                        }
                        cx.notify();
                    })
                });
                draws(cx, 1000);
                let up = |cx: &mut VisualTestContext| {
                    page.read_with(cx, |p, _| match way {
                        HOVER => p.hover.up().is_some(),
                        MENU => p.menu.is_up(),
                        FIELD => p.up,
                        _ => p.card.is_up(),
                    })
                };
                let press = |cx: &mut VisualTestContext, at| {
                    cx.simulate_mouse_move(at, None, Modifiers::none());
                    cx.simulate_mouse_down(at, button_of, Modifiers::none());
                    cx.simulate_mouse_up(at, button_of, Modifiers::none());
                    draws(cx, 0);
                };
                press(cx, ON);
                press(cx, button);
                let acted = page.update(cx, |p, _| std::mem::take(&mut p.acted));
                assert_eq!(acted, usize::from(button_of == MouseButton::Left), "way {way}: its button acts");
                assert!(up(cx), "way {way}, {button_of:?}: what lies under it stays");
                assert_eq!(page.read_with(cx, |p, _| p.heard), 0, "way {way}: the page hears nothing");
                press(cx, OFF);
                assert!(!up(cx), "way {way}: a press beside both closes it");
            }
        }
    }

    /// As a window has it: the clock stops while the pointer or the keyboard is in them or the window is
    /// behind, also where they came under a pointer that stood still, and goes on with the time left.
    #[gpui::test]
    fn the_clock_stops_while_somebody_is_in_them(app: &mut TestAppContext) {
        let (page, cx) = page(app);
        type Does = fn(&gpui::Entity<Page>, &mut VisualTestContext);
        let stops: [(&str, Does, Does); 4] = [
            (
                "the pointer",
                |_, cx| cx.simulate_mouse_move(ON, None, Modifiers::none()),
                |_, cx| cx.simulate_mouse_move(OFF, None, Modifiers::none()),
            ),
            (
                "the pointer, that leaves the window from it",
                |_, cx| cx.simulate_mouse_move(ON, None, Modifiers::none()),
                |_, cx| {
                    let (position, modifiers) = (ON, Modifiers::none());
                    cx.simulate_event(MouseExitEvent { position, pressed_button: None, modifiers })
                },
            ),
            (
                "the keyboard",
                |page, cx| {
                    let keys = page.read_with(cx, |p, _| p.keys.clone());
                    cx.update(|window, cx| window.focus(&keys, cx))
                },
                |_, cx| cx.update(|window, cx| window.blur(cx)),
            ),
            (
                "the window is behind",
                |_, cx| cx.deactivate_window(),
                |_, cx| cx.update(|window, _| window.activate_window()),
            ),
        ];
        let life = Some(Duration::from_secs(4));
        for (why, stop, go) in stops {
            let tell = |cx: &mut VisualTestContext| {
                // Nothing was drawn for a while, which is no time of this one's.
                cx.executor().advance_clock(Duration::from_secs(60));
                page.read_with(cx, |p, _| p.toasts.push("a", life, false, "a"));
                draws(cx, 0);
            };
            cx.simulate_mouse_move(OFF, None, Modifiers::none());
            tell(cx);
            draws(cx, 3000);
            stop(&page, cx);
            draws(cx, 60_000);
            assert!(is_there(cx, "a"), "{why}: it stays");
            go(&page, cx);
            draws(cx, 500);
            assert!(is_there(cx, "a"), "{why}: the time left is left");
            draws(cx, 1000);
            draws(cx, 200);
            assert!(!is_there(cx, "a"), "{why}: it goes");
        }
        cx.simulate_mouse_move(ON, None, Modifiers::none());
        page.read_with(cx, |p, _| p.toasts.push("a", life, false, "a"));
        draws(cx, 0);
        draws(cx, 60_000);
        assert!(is_there(cx, "a"), "it came under a pointer that stood still");
    }

    /// One that goes with the keyboard in it is only seen: a key presses nothing there, and it counts as gone.
    #[gpui::test]
    fn a_toast_that_goes_hears_no_key(app: &mut TestAppContext) {
        let (page, cx) = page(app);
        page.read_with(cx, |p, _| p.toasts.push("a", None, false, "a"));
        draws(cx, 1000);
        let keys = page.read_with(cx, |p, _| p.keys.clone());
        cx.update(|window, cx| window.focus(&keys, cx));
        draws(cx, 0);
        let gone = |cx: &mut VisualTestContext| cx.update(|window, _| popup::leaves_with(&keys, window));
        assert!(!gone(cx));
        page.read_with(cx, |p, _| p.toasts.clear(|_| true));
        draws(cx, 0);
        assert!(cx.debug_bounds("a").is_some() && gone(cx), "it is seen, and nobody is in it");
        draws(cx, 1000);
        assert!(!is_there(cx, "a"));
    }
}
