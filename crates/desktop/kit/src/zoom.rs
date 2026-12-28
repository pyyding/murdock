//! A picture in the frame it is looked at in: how large it is drawn and where. Two fingers apart make it larger
//! round the point under them, two fingers move it, and it never leaves its frame: it stops at its edges, and
//! never gets smaller than it fits.
//!
//! A text's letters grow instead, and its lines wrap again: `Lines` keeps those under the fingers there.

use std::cell::{Cell, RefCell};
use std::ops::RangeInclusive;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Display, Element, ElementId, FlexDirection, GlobalElementId,
    HitboxBehavior, InspectorElementId, IntoElement, LayoutId, PinchEvent, Pixels, ScrollHandle, Style,
    Styled, Window, canvas, point, px, relative,
};

type Pair = (f32, f32);

/// How many times its own size a picture is drawn at the most. Preview says nowhere what its own limit is.
pub const MOST: f32 = 10.;
/// A key's step.
pub const STEP: f32 = 1.25;
/// Two presses on a picture that is shown at its own size already, or nearly, make it this much larger.
pub const CLOSER: f32 = 2.;

/// How many times as large as they are written letters get.
pub const LETTERS: RangeInclusive<f32> = 0.5..=3.;

/// The room a picture has, and the picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub room: Pair,
    /// Its size as it fits.
    pub fit: Pair,
    /// How many times that its own size is.
    pub own: f32,
    /// While it is lower than the room it stands at its top, and not in its middle.
    pub top: bool,
}

/// How a picture stands in its frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stand {
    /// How many times as large as it fits.
    pub times: f32,
    /// How far it is moved: never more than nothing, as a box that scrolls says it.
    pub at: Pair,
}

impl Stand {
    pub const FITS: Stand = Stand { times: 1., at: (0., 0.) };

    pub fn fits(&self) -> bool {
        self.times <= 1.
    }
}

fn each(a: Pair, b: Pair, f: impl Fn(f32, f32) -> f32) -> Pair {
    (f(a.0, b.0), f(a.1, b.1))
}

impl Frame {
    pub fn size(&self, times: f32) -> Pair {
        (self.fit.0 * times, self.fit.1 * times)
    }

    /// Where its top left corner is in the room.
    pub fn place(&self, s: Stand) -> Pair {
        let free = each(self.room, self.size(s.times), |room, size| (room - size).max(0.));
        (free.0 / 2. + s.at.0, if self.top { 0. } else { free.1 / 2. } + s.at.1)
    }

    /// The same, held to what the frame allows.
    pub fn held(&self, s: Stand) -> Stand {
        let times = s.times.clamp(1., (MOST * self.own).max(CLOSER));
        let over = each(self.size(times), self.room, |size, room| (size - room).max(0.));
        match times > 1. {
            true => Stand { times, at: each(s.at, over, |at, over| at.clamp(-over, 0.)) },
            false => Stand::FITS,
        }
    }

    /// `by` times as large, with what is at `point` of the room left where it is, as far as the edges let it.
    pub fn zoomed(&self, s: Stand, by: f32, point: Pair) -> Stand {
        if !by.is_finite() {
            return s;
        }
        let times = self.held(Stand { times: s.times * by.max(0.), ..s }).times;
        let k = times / s.times;
        let to = each(point, self.place(s), |point, from| point - (point - from) * k);
        self.stands_at(times, to)
    }

    fn stands_at(&self, times: f32, corner: Pair) -> Stand {
        let rest = self.place(Stand { times, at: (0., 0.) });
        self.held(Stand { times, at: each(corner, rest, |to, rest| to - rest) })
    }

    pub fn moved(&self, s: Stand, by: Pair) -> Stand {
        self.held(Stand { at: each(s.at, by, |at, by| at + by), ..s })
    }

    /// Two presses at `point`: to its own size, and from anything larger than it fits back to that.
    pub fn pressed_twice(&self, s: Stand, point: Pair) -> Stand {
        match s.fits() {
            true if self.own >= CLOSER.sqrt() => self.zoomed(s, self.own, point),
            true => self.zoomed(s, CLOSER, point),
            false => Stand::FITS,
        }
    }

    /// As it stood in `was`, in this frame: what was in the middle still is, as far as the edges let it.
    pub fn after(&self, was: &Frame, s: Stand) -> Stand {
        let s = Stand { times: s.times.max(1.), ..s };
        let times = self.held(s).times;
        let part = each(was.room, was.place(s), |room, at| room / 2. - at);
        let part = each(part, was.size(s.times), |at, size| at / size);
        let to = each(part, self.size(times), |part, size| part * size);
        self.stands_at(times, each(self.room, to, |room, to| room / 2. - to))
    }
}

/// A pinch under way. macOS says of each step how much larger it makes what there is; Wayland and X11 how much
/// the distance of the fingers grew, in parts of what it was as they came down.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pinch {
    apart: f32,
}

impl Pinch {
    /// How many times as large this step makes it.
    pub fn step(&mut self, starts: bool, delta: f32) -> f32 {
        self.hears(starts, delta, cfg!(target_os = "macos"))
    }

    fn hears(&mut self, starts: bool, delta: f32, of_now: bool) -> f32 {
        if of_now {
            return 1. + delta;
        }
        if starts || self.apart <= 0. {
            self.apart = 1.;
        }
        let was = self.apart;
        self.apart = (was + delta).max(0.01);
        self.apart / was
    }
}

/// Laid over what two fingers zoom, as the last child of its `relative` box. GPUI's own `on_pinch` hears nothing
/// after a key until the pointer moves, and two fingers do not move it.
pub fn pinched(does: impl Fn(&PinchEvent, &mut Window, &mut App) + 'static) -> impl IntoElement {
    let hears = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |ev: &PinchEvent, phase, window, cx| {
                if phase.bubble() && hitbox.should_handle_scroll(window) {
                    cx.stop_propagation();
                    does(ev, window, cx);
                }
            });
        },
    );
    hears.absolute().inset_0().size_full()
}

/// Where a part of a text is, from the top of all of it, and how high.
type Part = (f32, f32);

/// How far down a box shows `now` for what it showed at `y` of `was` to be there still: the same place in the
/// same part. `down` is how far down it was.
pub fn stays(was: &[Part], now: &[Part], down: f32, y: f32) -> f32 {
    // The air over the first part does not grow.
    let Some(at) = was.partition_point(|(top, _)| *top <= down + y).checked_sub(1) else { return down };
    let (Some((was, high)), Some((now, higher))) = (was.get(at), now.get(at)) else { return down };
    let into = (down + y - was) / high.max(1.);
    now + into * higher.max(1.) - y
}

/// One side of a table that grows `k` times in a box `room` long, and is `all` long then: where it is moved to,
/// from `from`, for what is at `at` of the box to stay there, as far as its ends let it.
pub fn side(k: f32, at: f32, from: f32, (room, all): Pair) -> f32 {
    (at - (at - from) * k).clamp(-(all - room).max(0.), 0.)
}

/// A text whose letters change size, in the box it scrolls in.
#[derive(Clone, Default)]
pub struct Lines(Rc<Held>);

#[derive(Default)]
struct Held {
    scroll: ScrollHandle,
    ids: RefCell<Vec<LayoutId>>,
    parts: RefCell<Vec<Part>>,
    /// What is at this height of the box is to be there after the next layout.
    hold: Cell<Option<f32>>,
}

impl Lines {
    pub fn scroll(&self) -> &ScrollHandle {
        &self.0.scroll
    }

    /// Its letters change now, and what is at `y` in the window stays.
    pub fn hold(&self, y: Pixels) {
        self.0.hold.set(Some((y - self.0.scroll.bounds().top()).into()));
    }

    /// The parts of the text under each other, for somewhere in the box given to `boxed`.
    pub fn column(&self, parts: Vec<AnyElement>) -> impl IntoElement + use<> {
        Column { parts, lines: self.clone() }
    }

    /// The box, as large as what it stands in: it scrolls by `scroll`.
    pub fn boxed(&self, inner: AnyElement) -> impl IntoElement + use<> {
        Boxed { inner, lines: self.clone() }
    }
}

struct Column {
    parts: Vec<AnyElement>,
    lines: Lines,
}

struct Boxed {
    inner: AnyElement,
    lines: Lines,
}

impl Element for Column {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        let ids: Vec<LayoutId> = self.parts.iter_mut().map(|part| part.request_layout(window, cx)).collect();
        let mut style =
            Style { display: Display::Flex, flex_direction: FlexDirection::Column, ..Default::default() };
        style.size.width = relative(1.).into();
        let id = window.request_layout(style, ids.iter().copied(), cx);
        *self.lines.0.ids.borrow_mut() = ids;
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        for part in &mut self.parts {
            part.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        for part in &mut self.parts {
            part.paint(window, cx);
        }
    }
}

impl Element for Boxed {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        let mut style = Style::default();
        (style.size.width, style.size.height) = (relative(1.).into(), relative(1.).into());
        (window.request_layout(style, None, cx), ())
    }

    /// The text is laid out before the box is placed: how far down it shows it is settled in between. Once its
    /// children are being placed a box that scrolls has taken that for this frame.
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let Held { scroll, ids, parts, hold } = &*self.lines.0;
        self.inner.layout_as_root(bounds.size.map(AvailableSpace::Definite), window, cx);
        let origin = window.element_offset().y;
        let now = ids.take().into_iter().map(|id| {
            let at = window.layout_bounds(id);
            (f32::from(at.top() - origin), f32::from(at.size.height))
        });
        let now: Vec<Part> = now.collect();
        let was = parts.replace(now);
        if let Some(y) = hold.take() {
            let at = scroll.offset();
            let down = stays(&was, &parts.borrow(), -f32::from(at.y), y);
            scroll.set_offset(point(at.x, px(-down.max(0.))));
        }
        self.inner.prepaint_at(bounds.origin, window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pinch_is_as_large_as_the_fingers_are_apart_on_every_system() {
        let mut pinch = Pinch::default();
        let mut whole = |steps: &[f32]| {
            pinch.hears(true, 0., false);
            steps.iter().map(|d| pinch.hears(false, *d, false)).product::<f32>()
        };
        assert!((whole(&[0.5, 0.5, 1.]) - 3.).abs() < 1e-4, "three times as far apart");
        assert!((whole(&[0.5, -0.5]) - 1.).abs() < 1e-4, "and back, and the one before is forgotten");
        assert_eq!(Pinch::default().hears(false, 0.1, true), 1.1);
    }
}
