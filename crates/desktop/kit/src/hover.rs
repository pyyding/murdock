//! What comes up where the pointer rests and goes when it has left: a card, which the pointer can go to, and a
//! tooltip, which only tells. Once one is up, the next comes at once. Where they stand and how they move is
//! `popup`'s.

use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, Empty, GlobalElementId, Hitbox, HitboxBehavior,
    InspectorElementId, IntoElement, LayoutId, MouseDownEvent, MouseExitEvent, MouseMoveEvent, ParentElement,
    Pixels, Point, ScrollEvent, SharedString, StatefulInteractiveElement, Style, Styled, Task, Window,
    canvas, px,
};

use crate::popup::{self, Place, Popup, Raised, Spot, Way};
use crate::{dialog, drag};

/// A pointer that rests this long on something gets to see what it has.
const WAIT: Duration = Duration::from_millis(500);
/// The same on something small that stands apart: a pointer on its way past shows nothing.
const SOON: Duration = Duration::from_millis(150);
/// After the last one went, the next still comes at once.
const WARM: Duration = Duration::from_millis(300);
/// The pointer is on nothing that has a card.
const GRACE: Duration = Duration::from_millis(140);
/// The pointer stands still on its way to the card.
const AIM: Duration = Duration::from_millis(280);
/// How far beside the card a hand may aim.
const SLACK: f32 = 8.;

/// Whether the pointer, which left at `from`, goes to the card: what it is headed for from there is the card.
fn on_the_way(from: Point<Pixels>, card: Bounds<Pixels>, at: Point<Pixels>) -> bool {
    if at == from {
        return true;
    }
    let card = card.dilate(px(SLACK));
    let (mut enters, mut leaves) = (f32::NEG_INFINITY, f32::INFINITY);
    for (from, at, near, far) in
        [(from.x, at.x, card.left(), card.right()), (from.y, at.y, card.top(), card.bottom())]
    {
        let by = at - from;
        if by == px(0.) {
            if from < near || from > far {
                return false;
            }
            continue;
        }
        let (a, b) = ((near - from) / by, (far - from) / by);
        (enters, leaves) = (enters.max(a.min(b)), leaves.min(a.max(b)));
    }
    enters <= leaves && leaves >= 1.
}

/// What brought it up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum By {
    #[default]
    Pointer,
    /// It goes with the keyboard from one to the next.
    Keys,
    /// It stays until a press anywhere else.
    Press,
}

/// Which of those that have one is up, and when that changes.
#[derive(Debug, Clone, Default)]
struct Rest {
    wait: Duration,
    /// The pointer can go to what came up.
    reached: bool,
    over: Option<usize>,
    up: Option<usize>,
    by: By,
    /// It did not have to be waited for.
    warm: bool,
    /// Where the pointer was last on it or on its card.
    from: Option<Point<Pixels>>,
    due: Option<Instant>,
    went: Option<Instant>,
}

impl Rest {
    fn comes(&mut self, which: usize, by: By, now: Instant) {
        let lately = |went| now.saturating_duration_since(went) < WARM;
        self.warm = self.up.is_some() || self.went.is_some_and(lately);
        (self.up, self.by, self.due, self.from) = (Some(which), by, None, None);
    }

    fn goes(&mut self, now: Instant) {
        (self.up, self.by, self.due, self.from) = (None, By::Pointer, None, None);
        self.went = Some(now);
    }

    /// It is put away, and does not come again before the pointer does.
    fn hush(&mut self) {
        (self.up, self.by, self.due, self.from, self.went) = (None, By::Pointer, None, None, None);
    }

    /// The pointer moved to `at`, or out of the window, and is over this one.
    fn moved(&mut self, at: Option<Point<Pixels>>, over: Option<usize>, card: Bounds<Pixels>, now: Instant) {
        self.leads(at, over, card, now);
        if self.up.is_some() && self.up == over {
            (self.from, self.due) = (at, None);
        }
    }

    fn leads(&mut self, at: Option<Point<Pixels>>, over: Option<usize>, card: Bounds<Pixels>, now: Instant) {
        let came = std::mem::replace(&mut self.over, over) != over;
        let Some(up) = self.up else {
            match over {
                None => self.due = None,
                Some(which) if came => {
                    self.due = Some(now + self.wait);
                    if self.went.is_some_and(|went| now < went + WARM) {
                        self.comes(which, By::Pointer, now);
                    }
                }
                Some(_) => {}
            }
            return;
        };
        if self.by == By::Press {
            return;
        }
        if !self.reached {
            // A tooltip is the pointer's from its first move on.
            self.by = By::Pointer;
        }
        if over == Some(up) || self.reached && at.is_some_and(|at| card.contains(&at)) {
            (self.from, self.due) = (at, None);
            return;
        }
        if let Some(at) = at.filter(|_| self.reached)
            && on_the_way(*self.from.get_or_insert(at), card, at)
        {
            self.due = Some(now + AIM);
            return;
        }
        match over {
            Some(which) => self.comes(which, By::Pointer, now),
            None if self.reached => {
                let soon = now + GRACE;
                self.due = Some(self.due.map_or(soon, |due| due.min(soon)));
            }
            None => self.goes(now),
        }
    }

    /// The time it waits for has come.
    fn wakes(&mut self, now: Instant) {
        if self.due.take_if(|due| *due <= now).is_none() {
            return;
        }
        match self.over {
            Some(which) => self.comes(which, By::Pointer, now),
            None => self.goes(now),
        }
    }

    /// The keyboard stands on this one, and asks for it or puts it away.
    fn asked(&mut self, which: usize, now: Instant) {
        match self.up == Some(which) {
            true => self.hush(),
            false => self.comes(which, By::Keys, now),
        }
    }

    /// The keyboard went on to this one.
    fn steps(&mut self, which: usize, now: Instant) {
        match self.up.is_some() && self.by == By::Keys {
            true => self.comes(which, By::Keys, now),
            // Where the pointer rests is not where the keys went.
            false => self.hush(),
        }
    }
}

/// What it stands on, as an empty box, and what is on that.
type Build = dyn Fn(&mut Window, &mut App) -> (Div, Div);

#[derive(Clone)]
struct Tip {
    beside: bool,
    build: Rc<Build>,
}

struct Up {
    which: usize,
    popup: Popup,
    spot: Spot,
    /// Where it was drawn last.
    owner: Option<Hitbox>,
    tip: Option<Tip>,
}

#[derive(Default)]
struct State {
    rest: Rest,
    shown: Option<Up>,
    /// The page has the card in this frame.
    hung: bool,
    pointer: Point<Pixels>,
    /// The one the pointer is over, as the window tells it of this move: the smallest, as it lies in the others.
    vote: Option<(f32, usize)>,
    wake: Option<(Instant, Task<()>)>,
    /// The one the keyboard stands on was drawn in this frame.
    stood_on: bool,
}

type Shared = Rc<RefCell<State>>;

impl State {
    fn card(&self) -> Bounds<Pixels> {
        self.shown.as_ref().filter(|up| up.popup.is_up()).map(|up| up.popup.card()).unwrap_or_default()
    }

    fn moved(&mut self, at: Option<Point<Pixels>>, over: Option<usize>, now: Instant) {
        self.pointer = at.unwrap_or(self.pointer);
        self.rest.moved(at, over, self.card(), now);
    }

    fn hush(&mut self, cx: &App) {
        self.rest.hush();
        self.shown.iter().for_each(|up| up.popup.shut(cx));
    }
}

/// Lets `does` change which is up, and says whether that shows.
fn settle(state: &Shared, cx: &App, does: impl FnOnce(&mut State, Instant)) -> bool {
    let state = &mut *state.borrow_mut();
    does(state, cx.background_executor().now());
    let was = state.shown.as_ref().filter(|up| up.popup.is_up()).map(|up| up.which);
    if state.rest.up == was {
        return false;
    }
    let Some(which) = state.rest.up else {
        state.shown.iter().for_each(|up| up.popup.shut(cx));
        return true;
    };
    let spot = Spot::default();
    let at = if state.rest.reached { spot.clone() } else { spot.clone().over(state.pointer) };
    let popup = Popup::open(Place::By(at), cx);
    let again = state.shown.take().filter(|up| up.which == which && !up.popup.gone(cx));
    let popup = match again {
        Some(up) => popup.goes_on_from(&up.popup, cx),
        None if state.rest.warm => popup.whole(cx),
        None => popup,
    };
    state.shown = Some(Up { which, popup, spot, owner: None, tip: None });
    true
}

/// The same for the pointer, whose stay is timed.
fn change(state: &Shared, window: &mut Window, cx: &mut App, does: impl FnOnce(&mut State, Instant)) {
    if settle(state, cx, does) {
        window.refresh();
    }
    wait(state, window, cx);
}

/// Comes back when the time has come that it waits for.
fn wait(state: &Shared, window: &mut Window, cx: &mut App) {
    let now = cx.background_executor().now();
    let Some(due) = state.borrow().rest.due else {
        state.borrow_mut().wake = None;
        return;
    };
    if state.borrow().wake.as_ref().is_some_and(|(at, _)| *at <= due) {
        return;
    }
    let mine = Rc::downgrade(state);
    let task = window.spawn(cx, async move |cx| {
        cx.background_executor().timer(due.saturating_duration_since(now)).await;
        let _ = cx.update(|window, cx| {
            let Some(state) = mine.upgrade() else { return };
            // A task is not dropped from inside its own run.
            let ran = state.borrow_mut().wake.take();
            change(&state, window, cx, |state, now| state.rest.wakes(now));
            if let Some((_, task)) = ran {
                task.detach();
            }
        });
    });
    state.borrow_mut().wake = Some((due, task));
}

thread_local! {
    /// All that are drawn somewhere, the tooltips' own among them.
    static ALL: RefCell<Vec<Weak<RefCell<State>>>> = const { RefCell::new(Vec::new()) };
}

fn all() -> Vec<Shared> {
    ALL.with_borrow_mut(|all| {
        all.retain(|one| one.strong_count() > 0);
        all.iter().filter_map(Weak::upgrade).collect()
    })
}

fn begin(wait: Duration, reached: bool) -> Shared {
    let state = State { rest: Rest { wait, reached, ..Rest::default() }, ..State::default() };
    let state = Rc::new(RefCell::new(state));
    ALL.with_borrow_mut(|all| all.push(Rc::downgrade(&state)));
    state
}

/// The card of one thing, or of the rows of a list, which of them `usize` tells.
#[derive(Clone)]
pub struct Hover(Shared);

impl Hover {
    /// It comes up once the pointer rests.
    pub fn at_rest() -> Self {
        Self(begin(WAIT, true))
    }

    /// It comes up soon after the pointer, for what is small and stands apart.
    pub fn soon() -> Self {
        Self(begin(SOON, true))
    }

    /// `el` has a card.
    pub fn owner<E: ParentElement>(&self, which: usize, el: E) -> E {
        el.child(Owner { card: Some((self.0.clone(), which)), tip: None, cut: None, stood_on: false })
    }

    pub fn up(&self) -> Option<usize> {
        self.0.borrow().rest.up
    }

    pub fn is_pinned(&self) -> bool {
        self.0.borrow().rest.by == By::Press
    }

    /// The one there is to draw, also while it leaves.
    pub fn drawn(&self, cx: &App) -> Option<usize> {
        self.0.borrow().shown.as_ref().filter(|up| !up.popup.gone(cx)).map(|up| up.which)
    }

    /// It stays up, whatever the pointer does, until a press anywhere else.
    pub fn pin(&self, which: usize, cx: &mut App) {
        self.told(cx, |rest, now| rest.comes(which, By::Press, now));
    }

    /// A key asks for the card of the one the keyboard is on, or puts it away.
    pub fn asked(&self, which: usize, cx: &mut App) {
        self.told(cx, |rest, now| rest.asked(which, now));
    }

    /// The keyboard went on to this one, and a card it had asked for goes along.
    pub fn steps(&self, which: usize, cx: &mut App) {
        self.told(cx, |rest, now| rest.steps(which, now));
    }

    /// Not by the pointer, so it waits for nothing.
    fn told(&self, cx: &mut App, does: impl FnOnce(&mut Rest, Instant)) {
        if settle(&self.0, cx, |state, now| does(&mut state.rest, now)) {
            cx.refresh_windows();
        }
    }

    /// They stand elsewhere now: the card goes with its own, or away with it.
    pub fn carry(&self, to: impl Fn(usize) -> Option<usize>) {
        let state = &mut *self.0.borrow_mut();
        state.rest.over = state.rest.over.and_then(&to);
        if state.rest.over.is_none() && state.rest.up.is_none() {
            state.rest.due = None;
        }
        let Some(shown) = &mut state.shown else { return };
        match to(shown.which) {
            Some(now) => {
                shown.which = now;
                state.rest.up = state.rest.up.map(|_| now);
            }
            None => {
                state.rest.hush();
                state.shown = None;
            }
        }
    }

    /// Whether it was up.
    pub fn shut(&self, cx: &App) -> bool {
        let state = &mut *self.0.borrow_mut();
        let was = state.rest.up.is_some();
        state.hush(cx);
        was
    }

    /// The card that is up, in the window, at what it belongs to. `ground` is what it stands on, as an empty
    /// box, and `card` what is on that.
    /// `place` is where, if not at the owner.
    pub fn hang_at(&self, place: impl Into<Option<Spot>>, ground: Div, card: Div) -> AnyElement {
        let state = &mut *self.0.borrow_mut();
        let Some(up) = &state.shown else { return Empty.into_any_element() };
        state.hung = true;
        if let Some(place) = place.into() {
            up.popup.stands_at(Place::By(place));
        }
        let pinned = state.rest.by == By::Press;
        let raised = Raised::new(&up.popup, if pinned { Way::Holds } else { Way::Stands }, ground, card);
        raised.layer(popup::LAYER)
    }
}

/// Laid over its parent, which has a card or a tooltip. A page has hundreds of them in every frame, so each is one
/// element, and who it is gets worked out only when that is asked.
struct Owner {
    /// Whose card it has, and which. Else it has a tooltip, and is named by where it stands in the page.
    card: Option<(Shared, usize)>,
    tip: Option<Tip>,
    /// The words it stands on, where it has a tooltip only while they do not fit.
    cut: Option<SharedString>,
    /// The keyboard stands on it, and the pointer has not moved since: its tooltip is up.
    stood_on: bool,
}

/// Whether `text` is wider than `room` in the letters of where this is drawn.
fn is_cut(text: &str, room: Pixels, window: &Window) -> bool {
    let style = window.text_style();
    let size = style.font_size.to_pixels(window.rem_size());
    text.lines().any(|line| {
        let run = style.to_run(line.len());
        window.text_system().shape_line(line.to_string().into(), size, &[run], None).width > room
    })
}

fn named(me: Option<&GlobalElementId>) -> usize {
    let mut hasher = DefaultHasher::new();
    me.hash(&mut hasher);
    hasher.finish() as usize
}

impl Element for Owner {
    type RequestLayoutState = ();
    type PrepaintState = (Hitbox, Shared);

    fn id(&self) -> Option<ElementId> {
        self.card.is_none().then(|| "tip".into())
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
        let mut style = Style { position: gpui::Position::Absolute, ..Style::default() };
        style.inset = gpui::Edges::all(px(0.).into());
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        me: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (Hitbox, Shared) {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let state = self.card.as_ref().map_or_else(|| tips(cx), |(state, _)| state.clone());
        if self.stood_on {
            state.borrow_mut().stood_on = true;
            let me = named(me);
            settle(&state, cx, |state, now| {
                if state.rest.up != Some(me) {
                    state.rest.comes(me, By::Keys, now);
                }
            });
        }
        if let Some(up) = &mut state.borrow_mut().shown
            && up.which == self.card.as_ref().map_or_else(|| named(me), |(_, which)| *which)
        {
            up.spot.lies(bounds.intersect(&window.content_mask().bounds));
            up.owner = Some(hitbox.clone());
            if self.tip.as_ref().is_some_and(|tip| tip.beside) {
                up.popup.stands_at(Place::By(up.spot.clone().beside()));
            }
            up.tip = self.tip.take();
        }
        (hitbox, state)
    }

    fn paint(
        &mut self,
        me: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (hitbox, state): &mut (Hitbox, Shared),
        window: &mut Window,
        _: &mut App,
    ) {
        if self.cut.as_ref().is_some_and(|text| !is_cut(text, bounds.size.width, window)) {
            return;
        }
        let (which, me) = (self.card.as_ref().map(|(_, which)| *which), me.cloned());
        let (hitbox, state) = (hitbox.clone(), state.clone());
        let size = f32::from(bounds.size.width) * f32::from(bounds.size.height);
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, _| {
            if phase.capture() && hitbox.is_hovered(window) {
                let vote = &mut state.borrow_mut().vote;
                if vote.is_none_or(|(least, _)| size < least) {
                    *vote = Some((size, which.unwrap_or_else(|| named(me.as_ref()))));
                }
            }
        });
    }
}

struct Tips(Shared);

impl gpui::Global for Tips {}

fn tips(cx: &mut App) -> Shared {
    if !cx.has_global::<Tips>() {
        cx.set_global(Tips(begin(WAIT, false)));
    }
    cx.global::<Tips>().0.clone()
}

/// `el` has a tooltip, over its middle or `beside` it. `build` says what that stands on, as an empty box, and
/// what is on it.
pub fn tip<E: StatefulInteractiveElement + ParentElement>(
    el: E,
    beside: bool,
    build: impl Fn(&mut Window, &mut App) -> (Div, Div) + 'static,
) -> E {
    tip_where(el, beside, false, build)
}

/// The same for a row of a list that has the keyboard: `stood_on`, it is up with no pointer.
pub fn tip_where<E: StatefulInteractiveElement + ParentElement>(
    el: E,
    beside: bool,
    stood_on: bool,
    build: impl Fn(&mut Window, &mut App) -> (Div, Div) + 'static,
) -> E {
    el.child(Owner { card: None, tip: Some(Tip { beside, build: Rc::new(build) }), cut: None, stood_on })
}

/// The same for an `el` that is `text` and nothing else, and only while that is cut short.
pub fn tip_when_cut<E: StatefulInteractiveElement + ParentElement>(
    el: E,
    text: SharedString,
    build: impl Fn(&mut Window, &mut App) -> (Div, Div) + 'static,
) -> E {
    let tip = Tip { beside: false, build: Rc::new(build) };
    el.child(Owner { card: None, tip: Some(tip), cut: Some(text), stood_on: false })
}

/// The tooltip that is up, for `edge::watch`: over everything, and laid out last, when its owner has said in this
/// frame where it is and what it has.
pub(crate) fn told() -> impl IntoElement {
    let last = canvas(
        |_, window, cx| {
            let state = tips(cx);
            let up = {
                let state = state.borrow();
                let up = state.shown.as_ref().filter(|up| !up.popup.gone(cx));
                up.and_then(|up| Some((up.popup.clone(), up.tip.clone()?)))
            };
            up.map(|(popup, tip)| {
                let (ground, card) = (tip.build)(window, cx);
                let mut tip = Raised::new(&popup, Way::Tells, ground, card).into_any_element();
                tip.layout_as_root(gpui::AvailableSpace::min_size(), window, cx);
                tip.prepaint_at(Point::default(), window, cx);
                tip
            })
        },
        |_, tip, window, cx| {
            if let Some(mut tip) = tip {
                tip.paint(window, cx);
            }
            let state = tips(cx);
            let mut state = state.borrow_mut();
            let owner = state.shown.as_ref().filter(|up| up.popup.is_up()).and_then(|up| up.owner.clone());
            let stood_on = std::mem::take(&mut state.stood_on);
            // It is gone, the page moved from under the pointer, or something lies over it.
            let gone = match state.rest.by {
                By::Keys => !stood_on,
                _ => owner.is_some_and(|owner| !owner.is_hovered(window)),
            };
            if gone {
                state.hush(cx);
                window.defer(cx, |window, _| window.refresh());
            }
            drop(state);
            let under = dialog::covers(window);
            for one in all().iter().filter(|one| one.borrow().rest.reached) {
                let state = &mut *one.borrow_mut();
                let hung = std::mem::take(&mut state.hung);
                // A pinned card that the page did not draw would still take the next press.
                let lost = !hung && state.rest.by == By::Press;
                // Cards are the page's, and stand over dialogs.
                let covered = under && (hung && state.rest.up.is_some() || state.rest.due.is_some());
                if lost || covered {
                    state.hush(cx);
                    window.defer(cx, |window, _| window.refresh());
                }
            }
        },
    );
    gpui::deferred(last.absolute().size_0()).with_priority(popup::TIP)
}

/// The window's half, for `edge::watch`. It is the first to hear the pointer on its way in and the last on its
/// way out, when every owner has said whether the pointer is on it.
pub(crate) fn listen(window: &mut Window) {
    window.on_mouse_event(|ev: &MouseMoveEvent, phase, window, cx| {
        for one in all() {
            let vote = one.borrow_mut().vote.take();
            if !phase.capture() && drag::hovers(ev) {
                let (at, over) = (Some(ev.position), vote.map(|(_, which)| which));
                change(&one, window, cx, |state, now| state.moved(at, over, now));
            }
        }
    });
    window.on_mouse_event(|_: &MouseExitEvent, phase, window, cx| {
        if phase.capture() {
            all().iter().for_each(|one| change(one, window, cx, |state, now| state.moved(None, None, now)));
        }
    });
    window.on_mouse_event(|ev: &MouseDownEvent, phase, window, cx| {
        if !phase.capture() || crate::menu::up(window) {
            return;
        }
        let toast = crate::toast::over(ev.position, window);
        for one in all() {
            // A card under a toast is nothing to a press in that, but a tooltip goes with any press.
            if toast && one.borrow().rest.reached {
                continue;
            }
            let (mine, pinned) = {
                let state = one.borrow();
                let up = state.shown.as_ref().filter(|up| up.popup.is_up() && state.rest.reached);
                let on = |up: &Up| up.owner.as_ref().is_some_and(|owner| owner.is_hovered(window));
                let inside = state.rest.reached && state.card().contains(&ev.position);
                (inside || up.is_some_and(on), state.rest.by == By::Press && !inside)
            };
            if pinned || !mine {
                change(&one, window, cx, |state, _| state.rest.hush());
            }
            if pinned {
                return cx.stop_propagation();
            }
        }
    });
    window.on_mouse_event(|ev: &ScrollEvent, phase, window, cx| {
        for one in all().iter().filter(|_| phase.capture()) {
            let stays = one.borrow().card().contains(&ev.position) && one.borrow().rest.reached;
            if !stays && one.borrow().rest.by != By::Press {
                change(one, window, cx, |state, _| state.rest.hush());
            }
        }
    });
}

/// A key was pressed: the hand is at the keyboard now, and a tooltip is the pointer's.
pub(crate) fn typed(window: &mut Window, cx: &mut App) {
    let tips = tips(cx);
    change(&tips, window, cx, |state, _| state.rest.hush());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{dialog, edge};
    use gpui::{
        Context, InteractiveElement, Modifiers, MouseButton, Render, ScrollDelta, TestAppContext,
        VisualTestContext, div, point, size,
    };
    use proptest::prelude::*;

    const ROW: f32 = 40.;
    const ROWS: usize = 4;

    /// Rows under one another, and the card of one right of it, over the ends of nothing.
    fn row_at(at: Point<Pixels>) -> Option<usize> {
        let row = (f32::from(at.y) / ROW) as usize;
        (at.x < px(200.) && at.y >= px(0.) && row < ROWS).then_some(row)
    }

    fn card_of(row: usize) -> Bounds<Pixels> {
        Bounds { origin: point(px(204.), px(row as f32 * ROW)), size: size(px(200.), px(150.)) }
    }

    /// The pointer's hand on a `Rest`, with a clock that stops at each moment it waits for.
    struct Hand {
        rest: Rest,
        now: Instant,
        at: Option<Point<Pixels>>,
    }

    impl Hand {
        fn new(reached: bool) -> Self {
            let rest = Rest { wait: WAIT, reached, ..Rest::default() };
            Self { rest, now: Instant::now(), at: None }
        }

        fn card(&self) -> Bounds<Pixels> {
            self.rest.up.map(card_of).unwrap_or_default()
        }

        fn on_card(&self) -> bool {
            self.rest.reached && self.at.is_some_and(|at| self.card().contains(&at))
        }

        fn goes(&mut self, at: Option<Point<Pixels>>) {
            self.at = at;
            let (card, over) = (self.card(), at.and_then(row_at));
            self.rest.moved(at, over, card, self.now);
        }

        fn stays(&mut self, ms: u64) {
            let end = self.now + Duration::from_millis(ms);
            while let Some(due) = self.rest.due.filter(|due| *due <= end) {
                assert!(due >= self.now, "it waits for what is past");
                self.now = due;
                self.rest.wakes(due);
            }
            self.now = end;
        }
    }

    #[derive(Debug, Clone)]
    enum Does {
        Goes(f32, f32),
        Leaves,
        Stays(u64),
        Presses,
    }

    fn does() -> impl Strategy<Value = Does> {
        // As often within a row as from one to another.
        let goes = (0f32..500., 0f32..240.).prop_map(|(x, y)| Does::Goes(x, y));
        let row = (0f32..200., 0f32..160.).prop_map(|(x, y)| Does::Goes(x, y));
        let long =
            prop_oneof![Just(0), Just(139), Just(140), Just(280), Just(299), Just(300), Just(499), Just(500)];
        prop_oneof![
            2 => goes, 4 => row, 1 => Just(Does::Leaves), 4 => long.prop_map(Does::Stays),
            2 => (0..700u64).prop_map(Does::Stays), 1 => Just(Does::Presses),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 4096, failure_persistence: None, ..Default::default() })]

        /// The law of the tooltip, told from what the pointer did alone: it is the one of what the pointer is on,
        /// there once the pointer has been on it for half a second, or at once when another was there less than
        /// 300 ms ago, and after a press not before the pointer comes again.
        #[test]
        fn a_tooltip_is_there_after_half_a_second(all in prop::collection::vec(does(), 1..24)) {
            let mut hand = Hand::new(false);
            // What the pointer is on, and from when on that shows it.
            let (mut on, mut shows): (Option<usize>, Option<Instant>) = (None, None);
            let mut last: Option<Instant> = None;
            let mut warm = false;
            for does in all {
                let up = shows.is_some_and(|from| from <= hand.now);
                match does {
                    Does::Goes(..) | Does::Leaves => {
                        let at = if let Does::Goes(x, y) = does { Some(point(px(x), px(y))) } else { None };
                        let now_on = at.and_then(row_at);
                        if now_on != on {
                            last = if up { Some(hand.now) } else { last };
                            warm = last.is_some_and(|last| hand.now < last + WARM);
                            shows = now_on.map(|_| if warm { hand.now } else { hand.now + WAIT });
                            on = now_on;
                        }
                        hand.goes(at);
                    }
                    Does::Stays(ms) => hand.stays(ms),
                    Does::Presses => {
                        (shows, last) = (None, None);
                        hand.rest.hush();
                    }
                }
                let is = on.filter(|_| shows.is_some_and(|from| from <= hand.now));
                prop_assert_eq!(hand.rest.up, is, "after {:?}", does);
                prop_assert!(is.is_none() || hand.rest.warm == warm, "the next does not grow");
            }
        }

        /// The laws of a card, whatever the pointer does. It stays as long as the pointer is on what has it or on
        /// it. Where the pointer stands still decides alone what is up in the end. The first is waited for, and one
        /// that was put away does not come again by itself.
        #[test]
        fn a_card_stays_for_the_pointer(all in prop::collection::vec(does(), 1..24)) {
            let mut hand = Hand::new(true);
            let (mut cold_since, mut pressed_on) = (Some(hand.now), None);
            for does in all {
                let (was, held) = (hand.rest.up, hand.on_card());
                let before = hand.at.and_then(row_at);
                match does {
                    Does::Goes(x, y) => hand.goes(Some(point(px(x), px(y)))),
                    Does::Leaves => hand.goes(None),
                    Does::Stays(ms) => hand.stays(ms),
                    Does::Presses => {
                        hand.rest.hush();
                        prop_assert_eq!(hand.rest.up, None);
                        (pressed_on, cold_since) = (before, Some(hand.now));
                        continue;
                    }
                }
                let on = hand.at.and_then(row_at);
                pressed_on = pressed_on.filter(|_| on == before);
                if pressed_on.is_some() {
                    prop_assert_eq!(hand.rest.up, None, "it was put away");
                }
                if let Does::Stays(_) = does && was.is_some() && (held || before == was) {
                    prop_assert_eq!(hand.rest.up, was, "the pointer is on it");
                }
                if hand.rest.up.is_some() && was.is_none() {
                    let since = cold_since.is_none_or(|since| hand.now >= since + WAIT);
                    prop_assert!(since, "it was not waited for");
                }
                if hand.rest.up.is_some() {
                    cold_since = None;
                }
                let mut later = Hand { rest: hand.rest.clone(), ..hand };
                later.stays(5000);
                let stays = later.rest.up.filter(|_| later.on_card());
                prop_assert_eq!(later.rest.up, stays.or(on.filter(|_| pressed_on.is_none())), "in the end");
                prop_assert_eq!(later.rest.due, None, "nothing is waited for any more");
            }
        }

        /// The law of the way there: from where it left the row, straight to any point of the card, over any rows
        /// and at any pace that does not stop, the pointer keeps the card. Straight away from it, it loses it.
        #[test]
        fn the_pointer_can_go_to_the_card(
            (x, y) in (0f32..190., 0f32..40.), row in 0..ROWS, (cx, cy) in (0f32..=1., 0f32..=1.),
            paces in prop::collection::vec((1f32..60., 0u64..270), 1..40),
        ) {
            let mut hand = Hand::new(true);
            // Rounded, the last of a row may be the first of the next.
            let last = ((row + 1) as f32 * ROW).next_down();
            let from = point(px(x), px((y + row as f32 * ROW).min(last)));
            hand.goes(Some(from));
            hand.stays(500);
            prop_assert_eq!(hand.rest.up, Some(row));
            let card = card_of(row);
            let to = card.origin + point(card.size.width * (cx * 0.99), card.size.height * (cy * 0.99));
            let long = (to - from).magnitude() as f32;
            let mut gone = 0.;
            for (step, rest) in paces {
                gone = (gone + step / long).min(1.);
                hand.goes(Some(from + (to - from) * gone));
                hand.stays(rest);
                prop_assert_eq!(hand.rest.up, Some(row), "at {} of the way", gone);
            }
            let away = from - (to - from) * 0.5;
            prop_assert!(!on_the_way(from, card, away));
        }
    }

    #[test]
    fn the_keys_bring_the_card_up_take_it_along_and_put_it_away() {
        let mut hand = Hand::new(true);
        hand.rest.asked(1, hand.now);
        assert_eq!((hand.rest.up, hand.rest.warm), (Some(1), false));
        hand.rest.steps(2, hand.now);
        assert_eq!(
            (hand.rest.up, hand.rest.warm),
            (Some(2), true),
            "from one to the next without coming up again"
        );
        hand.rest.asked(2, hand.now);
        assert_eq!(hand.rest.up, None);
        hand.rest.steps(1, hand.now);
        assert_eq!(hand.rest.up, None, "only once it is asked for");
        hand.goes(Some(point(px(10.), px(10.))));
        hand.stays(500);
        assert_eq!(hand.rest.up, Some(0));
        hand.rest.steps(1, hand.now);
        assert_eq!(hand.rest.up, None, "where the pointer rests is not where the keys went");
    }

    /// Two buttons with tooltips, one with a card, and a page that hears presses.
    struct Page {
        hover: Hover,
        tipped: bool,
        covered: bool,
        /// Without it, what has the card is not drawn and neither is the card.
        carded: bool,
        page: usize,
        inside: usize,
        /// What a press elsewhere ends, which hears it before the page does.
        ended: usize,
        /// A dialog is up over all of it.
        under: bool,
        /// The keyboard is on `b`.
        stood_on: bool,
        dialogs: dialog::Dialogs<usize, ()>,
    }

    /// `a` is at 100, `b` at 160, the one with the card at 300.
    const TOP: f32 = 200.;

    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            edge::new_frame();
            self.dialogs.frame(if self.under { vec![0] } else { Vec::new() }, ());
            let at = |id: &'static str, x: f32| {
                div().id(id).absolute().left(px(x)).top(px(TOP)).w(px(40.)).h(px(20.))
            };
            let says = |text: &'static str| {
                move |_: &mut Window, _: &mut App| {
                    (div(), div().w(px(30.)).h(px(16.)).debug_selector(move || text.into()))
                }
            };
            let inside = cx.listener(|this: &mut Self, _: &MouseDownEvent, _, _| this.inside += 1);
            let card = self.hover.drawn(cx).filter(|_| self.carded).map(|_| {
                let presses = div().size(px(100.)).debug_selector(|| "card".into());
                let presses = presses.on_mouse_down(MouseButton::Left, inside);
                self.hover.hang_at(None, div(), div().child(presses))
            });
            div()
                .size_full()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _, _| this.page += 1),
                )
                .child(edge::watch())
                .child(
                    div().absolute().inset_0().capture_any_mouse_down(
                        cx.listener(|this, _: &MouseDownEvent, _, _| this.ended += 1),
                    ),
                )
                .children(self.tipped.then(|| tip(at("a", 100.), false, says("tip-a"))))
                .child(tip_where(at("b", 160.), true, self.stood_on, says("tip-b")))
                .children(self.carded.then(|| self.hover.owner(7, at("c", 300.))))
                .children(card)
                .children(self.covered.then(|| div().absolute().inset_0().occlude()))
        }
    }

    fn page(cx: &mut TestAppContext) -> (gpui::Entity<Page>, &mut VisualTestContext) {
        let page = |window: &mut Window, cx: &mut Context<Page>| Page {
            hover: Hover::soon(),
            tipped: true,
            covered: false,
            carded: true,
            page: 0,
            inside: 0,
            ended: 0,
            under: false,
            stood_on: false,
            dialogs: dialog::Dialogs::new([0], cx.focus_handle(), |_, _| false, window, cx),
        };
        cx.add_window_view(page)
    }

    fn goes(cx: &mut VisualTestContext, x: f32, y: f32) {
        cx.simulate_mouse_move(point(px(x), px(y)), None, Modifiers::none());
        cx.run_until_parked();
    }

    fn waits(cx: &mut VisualTestContext, time: Duration) {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }

    fn seen(cx: &mut VisualTestContext) -> Vec<&'static str> {
        let all = ["tip-a", "tip-b", "card"];
        all.into_iter().filter(|name| cx.debug_bounds(name).is_some()).collect()
    }

    const A: f32 = 120.;
    const B: f32 = 180.;
    const ON: f32 = TOP + 10.;

    #[gpui::test]
    fn the_next_tooltip_comes_at_once(cx: &mut TestAppContext) {
        let (_, cx) = page(cx);
        goes(cx, A, ON);
        waits(cx, WAIT - Duration::from_millis(1));
        assert!(seen(cx).is_empty());
        waits(cx, Duration::from_millis(1));
        assert_eq!(seen(cx), ["tip-a"]);
        let tip = cx.debug_bounds("tip-a").unwrap();
        assert_eq!((tip.bottom(), tip.center().x), (px(TOP - popup::GAP), px(A)), "over its middle");
        goes(cx, B, ON);
        assert_eq!(seen(cx), ["tip-b"]);
        assert_eq!(cx.debug_bounds("tip-b").unwrap().left(), px(200. + popup::GAP), "beside it");
        goes(cx, B, 20.);
        crate::draws(cx, popup::LEAVE.as_millis() as u64);
        assert!(seen(cx).is_empty());
    }

    /// Where the keyboard stands it comes with no pointer. It goes as the keyboard leaves, and the pointer's stays.
    #[gpui::test]
    fn a_tooltip_comes_where_the_keyboard_stands(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        let stands = |on: bool, cx: &mut VisualTestContext| {
            page.update(cx, |p, cx| {
                p.stood_on = on;
                cx.notify();
            });
            waits(cx, popup::ENTER);
            crate::draws(cx, popup::LEAVE.as_millis() as u64);
        };
        stands(true, cx);
        assert_eq!(seen(cx), ["tip-b"]);
        cx.simulate_keystrokes("x");
        waits(cx, popup::ENTER);
        assert_eq!(seen(cx), ["tip-b"], "a key that leaves the keyboard there");
        stands(false, cx);
        assert!(seen(cx).is_empty());
        goes(cx, A, ON);
        waits(cx, WAIT);
        assert_eq!(seen(cx), ["tip-a"], "the pointer's");
    }

    /// Each of these puts a tooltip away, which comes again when the pointer does.
    #[gpui::test]
    fn a_tooltip_goes_with_what_it_is_on(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        type Does = fn(&gpui::Entity<Page>, &mut VisualTestContext);
        let all: [(&str, Does); 5] = [
            ("a press", |_, cx| {
                cx.simulate_mouse_down(point(px(A), px(ON)), MouseButton::Left, Modifiers::none());
                cx.simulate_mouse_up(point(px(A), px(ON)), MouseButton::Left, Modifiers::none());
            }),
            ("a key", |_, cx| cx.simulate_keystrokes("x")),
            ("the wheel", |_, cx| {
                cx.simulate_event(ScrollEvent {
                    // The window shows no hover for a moment after, until the pointer is elsewhere.
                    position: point(px(A), px(ON + 2.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
                    ..Default::default()
                })
            }),
            ("what it names is gone", |page, cx| page.update(cx, |p, cx| (p.tipped = false, cx.notify()).1)),
            ("a dialog over it", |page, cx| page.update(cx, |p, cx| (p.covered = true, cx.notify()).1)),
        ];
        for (what, does) in all {
            goes(cx, A, 20.);
            waits(cx, WARM);
            goes(cx, A, ON);
            waits(cx, WAIT);
            assert_eq!(seen(cx), ["tip-a"], "before {what}");
            does(&page, cx);
            cx.run_until_parked();
            crate::draws(cx, popup::LEAVE.as_millis() as u64);
            assert!(seen(cx).is_empty(), "{what}");
            page.update(cx, |p, cx| {
                (p.tipped, p.covered) = (true, false);
                cx.notify();
            });
            goes(cx, A + 1., ON);
            waits(cx, WAIT);
            assert!(seen(cx).is_empty(), "{what}, and the pointer moved a little");
        }
        assert_eq!(page.read_with(cx, |p, _| p.page), 1, "the press was the page's as well");
    }

    #[gpui::test]
    fn the_pointer_goes_to_the_card_and_presses_in_it(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        goes(cx, 320., ON);
        waits(cx, SOON - Duration::from_millis(1));
        goes(cx, 600., ON);
        waits(cx, WAIT);
        assert!(seen(cx).is_empty(), "the pointer only went by");
        goes(cx, 320., ON);
        waits(cx, SOON);
        assert_eq!(seen(cx), ["card"]);
        // Between the two lies a gap that is nothing's.
        goes(cx, 320., TOP + 22.);
        waits(cx, GRACE);
        goes(cx, 330., TOP + 60.);
        waits(cx, WAIT);
        assert_eq!(seen(cx), ["card"]);
        let heard = |cx: &mut VisualTestContext| page.read_with(cx, |p, _| (p.inside, p.page));
        cx.simulate_mouse_down(point(px(330.), px(TOP + 60.)), MouseButton::Left, Modifiers::none());
        assert_eq!((heard(cx), seen(cx)), ((1, 0), vec!["card"]));
        goes(cx, 600., TOP + 60.);
        waits(cx, GRACE);
        // It is on its way out, and what is under it hears the press.
        assert_eq!(seen(cx), ["card"]);
        cx.simulate_mouse_down(point(px(330.), px(TOP + 60.)), MouseButton::Left, Modifiers::none());
        assert_eq!(heard(cx), (1, 1));
        crate::draws(cx, popup::LEAVE.as_millis() as u64);
        assert!(seen(cx).is_empty());
    }

    /// Its own bounds are no place to press: what is under it hears that, and it goes as with any press.
    #[gpui::test]
    fn a_press_on_a_tooltip_itself_puts_it_away(cx: &mut TestAppContext) {
        let (_, cx) = page(cx);
        goes(cx, B, ON);
        waits(cx, WAIT);
        let tip = cx.debug_bounds("tip-b").expect("it is up").center();
        cx.simulate_mouse_down(tip, MouseButton::Left, Modifiers::none());
        crate::draws(cx, popup::LEAVE.as_millis() as u64);
        assert!(seen(cx).is_empty());
    }

    /// A key opens a dialog while the pointer rests where it is: the card is the page's, and is not over that.
    #[gpui::test]
    fn a_dialog_puts_the_cards_of_the_page_away(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        let under = |cx: &mut VisualTestContext, under| {
            page.update(cx, |p, cx| (p.under, _) = (under, cx.notify()));
            cx.run_until_parked();
            crate::draws(cx, popup::LEAVE.as_millis() as u64);
        };
        for (x, y) in [(320., ON), (330., TOP + 60.)] {
            goes(cx, 600., 20.);
            waits(cx, WAIT);
            goes(cx, 320., ON);
            waits(cx, WAIT);
            goes(cx, x, y);
            assert_eq!(seen(cx), ["card"], "the pointer is on it or on what has it");
            under(cx, true);
            assert!(seen(cx).is_empty());
            under(cx, false);
            assert!(seen(cx).is_empty(), "not before the pointer comes again");
        }
        page.update(cx, |p, _| p.hover = Hover::at_rest());
        goes(cx, 600., 20.);
        goes(cx, 320., ON);
        under(cx, true);
        waits(cx, WAIT);
        assert!(seen(cx).is_empty(), "nor does one that was waited for");
    }

    /// The page was drawn without it, so no press is there to put it away.
    #[gpui::test]
    fn a_pinned_card_that_is_not_drawn_takes_no_press(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        page.update(cx, |p, cx| p.hover.clone().pin(7, cx));
        cx.run_until_parked();
        assert_eq!(seen(cx), ["card"]);
        page.update(cx, |p, cx| (p.carded = false, cx.notify()).1);
        cx.run_until_parked();
        assert!(!page.read_with(cx, |p, _| p.hover.is_pinned()));
        cx.simulate_mouse_down(point(px(600.), px(20.)), MouseButton::Left, Modifiers::none());
        assert_eq!(page.read_with(cx, |p, _| (p.page, p.ended)), (1, 1));
    }

    /// The list was read again without the row that the pointer waited on.
    #[test]
    fn a_row_that_is_gone_is_waited_for_no_more() {
        let (hover, now, at) = (Hover::at_rest(), Instant::now(), point(px(10.), px(10.)));
        hover.0.borrow_mut().moved(Some(at), Some(1), now);
        hover.carry(|_| None);
        assert_eq!(hover.0.borrow().rest.due, None);
        hover.0.borrow_mut().moved(Some(at), Some(2), now);
        hover.carry(|row| Some(row + 1));
        let rest = &hover.0.borrow().rest;
        assert_eq!((rest.over, rest.due), (Some(3), Some(now + WAIT)), "one that moved still is");
    }

    #[gpui::test]
    fn a_pinned_card_stays_until_a_press_that_does_nothing_else(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        page.update(cx, |p, cx| p.hover.clone().pin(7, cx));
        cx.run_until_parked();
        goes(cx, 320., ON);
        goes(cx, 600., 20.);
        waits(cx, WAIT);
        assert_eq!(seen(cx), ["card"]);
        assert!(page.read_with(cx, |p, _| p.hover.is_pinned()));
        for at in [point(px(600.), px(20.)), point(px(320.), px(ON))] {
            page.update(cx, |p, cx| p.hover.clone().pin(7, cx));
            cx.run_until_parked();
            cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
            assert_eq!(page.read_with(cx, |p, _| (p.hover.up(), p.page, p.ended)), (None, 0, 0));
            crate::draws(cx, popup::LEAVE.as_millis() as u64);
            assert!(seen(cx).is_empty());
        }
    }

    /// A name in a box `w` wide.
    struct Named(f32);

    impl Render for Named {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let name = SharedString::from("a name of some length");
            let el = div().id("name").w(px(self.0)).h(px(20.)).truncate().child(name.clone());
            let says =
                |_: &mut Window, _: &mut App| (div(), div().size(px(16.)).debug_selector(|| "all".into()));
            div().size_full().child(edge::watch()).child(tip_when_cut(el, name, says))
        }
    }

    #[gpui::test]
    fn a_name_tells_the_rest_of_itself_only_while_it_is_cut(cx: &mut TestAppContext) {
        let (page, cx) = cx.add_window_view(|_, _| Named(400.));
        for (w, tells) in [(400., false), (90., true), (400., false)] {
            page.update(cx, |page, cx| {
                page.0 = w;
                cx.notify();
            });
            goes(cx, 700., 500.);
            goes(cx, 20., 10.);
            cx.executor().advance_clock(WAIT);
            cx.run_until_parked();
            assert_eq!(cx.debug_bounds("all").is_some(), tells, "{w}");
        }
    }
}
