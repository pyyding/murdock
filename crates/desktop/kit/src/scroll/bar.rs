//! The scroll bar, the same part wherever one is drawn: down the side or along the bottom, over the content or as
//! a frame on what lies along the track.
//!
//! It comes up when what it shows the place of moves, whoever moved it, and while the pointer is at its side, and
//! leaves a moment later (`Life`). Where a Mac is set to always show scroll bars it stays.
//!
//! A bar that is not up is not there: what lies under it has the pointer and the press.
//!
//! The thumb answers the pointer over `HIT`, wider than it is drawn, and lies over whatever is
//! drawn on the track (`Bar::over`). Beside it the track takes a press only where it is drawn, so
//! the text and buttons under its wider reach keep theirs. Such a press puts the thumb's middle
//! under the pointer and holds it, as Zed, VS Code and GTK do.
//!
//! While a thumb is held it goes with the pointer, wherever that is (`drag::Carry`), and nothing under the
//! pointer lights up, opens or is selected.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, CursorStyle, ElementId, Hitbox, HitboxBehavior, Hsla, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, Pixels, Point, ScrollHandle, Window, canvas, div, fill,
    point, prelude::*, px, quad, size,
};

use crate::{drag::Carry, edge, popup::Motion};

/// How wide the bar's side is that brings it up and where the thumb can be grabbed.
pub const HIT: f32 = 14.;
/// What the bar keeps clear of the ends of its side.
pub const PAD: f32 = 3.;
const THUMB_W: f32 = 5.;
/// How far up from its edge the thumb is drawn.
pub const BAR: f32 = THUMB_W + PAD;
/// What a bar across takes where it stands clear of the content: that, and as much air over it as under it.
pub const ROOM: f32 = BAR + PAD;
const THUMB_MIN: f32 = 26.;
/// How long it stays after what brought it up.
const LINGER: Duration = Duration::from_millis(1300);

/// A bar's arithmetic, in pixels along it: how long it is, how much of the content shows, how far
/// the content goes, and the thumb's length. `at`, where the content is, counts up from 0 to `max`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Track {
    len: f32,
    max: f32,
    thumb: f32,
}

impl Track {
    /// None where everything shows, or the bar is too short to hold a thumb.
    fn new(len: f32, view: f32, max: f32) -> Option<Self> {
        if max <= 0. || view <= 0. || len <= THUMB_MIN {
            return None;
        }
        Some(Self { len, max, thumb: (len * view / (view + max)).max(THUMB_MIN) })
    }

    fn run(&self) -> f32 {
        (self.len - self.thumb).max(0.)
    }

    fn top(&self, at: f32) -> f32 {
        self.run() * (at / self.max).clamp(0., 1.)
    }

    fn at(&self, top: f32) -> f32 {
        match self.run() {
            run if top >= run => self.max,
            run => self.max * (top / run).clamp(0., 1.),
        }
    }
}

/// A thumb in the hand. It keeps the length and the place under the pointer it was taken with, so
/// content whose height becomes known while it is dragged moves neither the thumb nor the grip.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Grip {
    /// From the thumb's start to the pointer.
    by: f32,
    thumb: f32,
    pointer: f32,
    /// Where the drag last put the content.
    put: Option<f32>,
}

impl Grip {
    fn on_thumb(track: &Track, at: f32, pointer: f32) -> Self {
        Self { by: pointer - track.top(at), thumb: track.thumb, pointer, put: None }
    }

    /// A press beside the thumb: its middle comes under the pointer, as far as the ends allow.
    fn on_track(track: &Track, pointer: f32) -> Self {
        let top = (pointer - track.thumb / 2.).clamp(0., track.run());
        Self { by: pointer - top, thumb: track.thumb, pointer, put: Some(track.at(top)) }
    }

    fn held(&self, track: Track) -> Track {
        Track { thumb: self.thumb, ..track }
    }

    /// Where the content goes for the pointer at `pointer`; None when it has not moved along the bar.
    fn drag(&mut self, track: Track, pointer: f32) -> Option<f32> {
        if pointer == self.pointer {
            return None;
        }
        self.pointer = pointer;
        self.put = Some(self.held(track).at(pointer - self.by));
        self.put
    }

    /// Where the thumb is drawn: under the pointer, unless something else moved the content since.
    fn top(&self, track: Track, at: f32) -> f32 {
        let track = self.held(track);
        match self.put {
            Some(put) if (put.min(track.max) - at).abs() < 1. => {
                (self.pointer - self.by).clamp(0., track.run())
            }
            _ => track.top(at),
        }
    }
}

/// What a bar shows the place of, and moves.
#[derive(Clone)]
enum Place {
    Down(ScrollHandle),
    Across {
        at: Rc<Cell<Pixels>>,
        max: Pixels,
        view: Pixels,
        /// Where what it scrolls begins, right of what stays.
        left: Pixels,
    },
    /// Along the bottom of a box that scrolls sideways by itself.
    Wide(ScrollHandle),
}

impl Place {
    /// Where the content is, how far it goes and how much of it shows.
    fn read(&self) -> (f32, f32, f32) {
        let (at, max, view) = match self {
            Place::Down(h) => (h.offset().y, h.max_offset().y, h.bounds().size.height),
            Place::Across { at, max, view, .. } => (at.get(), *max, *view),
            Place::Wide(h) => (h.offset().x, h.max_offset().x, h.bounds().size.width),
        };
        (f32::from(-at), f32::from(max), f32::from(view))
    }

    fn put(&self, at: f32) {
        match self {
            Place::Down(h) => h.set_offset(point(h.offset().x, px(-at))),
            Place::Across { at: cell, .. } => cell.set(px(-at)),
            Place::Wide(h) => h.set_offset(point(px(-at), h.offset().y)),
        }
    }

    fn along(&self, at: Point<Pixels>) -> f32 {
        f32::from(match self {
            Place::Down(_) => at.y,
            Place::Across { .. } | Place::Wide(_) => at.x,
        })
    }

    fn length(&self, b: Bounds<Pixels>) -> f32 {
        f32::from(match self {
            Place::Down(_) => b.size.height,
            Place::Across { .. } | Place::Wide(_) => b.size.width,
        })
    }

    /// The bounds of a piece of the bar from `from`, `len` long, in the side `b`: as wide as
    /// `wide`, `clear` of the outer edge.
    fn piece(&self, b: Bounds<Pixels>, from: f32, len: f32, wide: f32, clear: f32) -> Bounds<Pixels> {
        let (from, len, wide, clear) = (px(from), px(len), px(wide), px(clear));
        match self {
            Place::Down(_) => Bounds::new(point(b.right() - clear - wide, b.top() + from), size(wide, len)),
            Place::Across { .. } | Place::Wide(_) => {
                Bounds::new(point(b.left() + from, b.bottom() - clear - wide), size(len, wide))
            }
        }
    }
}

/// Whether a bar is up, and how much of it is there.
#[derive(Default, Clone, Copy)]
struct Life {
    /// Where the content was when the bar was drawn last, and how far it went.
    was: Option<(f32, f32)>,
    moved: bool,
    hand: bool,
    until: Option<Instant>,
    up: bool,
    motion: Motion,
}

impl Life {
    /// How much of it there is in the frame drawn now. `hand`: the pointer is at it or holds it. Content that is
    /// longer or shorter than it was did not move: it is another one, or more of it is known.
    fn drawn(&mut self, (at, max): (f32, f32), hand: bool, stays: bool, now: Instant, moves: bool) -> f32 {
        self.moved = self.was.replace((at, max)).is_some_and(|(was, m)| m == max && was != at);
        let left = std::mem::replace(&mut self.hand, hand) && !hand;
        if self.moved || left {
            self.until = Some(now + LINGER);
        }
        let up = stays || hand || self.due(now).is_some();
        if std::mem::replace(&mut self.up, up) != up {
            self.motion.send(if up { 1. } else { 0. }, now, moves);
        }
        self.motion.at(now)
    }

    /// When it leaves, if nothing more happens.
    fn due(&self, now: Instant) -> Option<Instant> {
        self.until.filter(|until| now < *until)
    }
}

/// What a bar remembers between frames.
#[derive(Default)]
struct Feel {
    /// It is the bar of a box that scrolls by itself (`of_box`).
    of_box: bool,
    /// The pointer is at the bar's side.
    near: Cell<bool>,
    life: Cell<Life>,
    /// How much of it is there in the frame being drawn.
    level: Cell<f32>,
    /// Draws the window again when the bar's time has come. A finished one is kept until the next replaces it, as a
    /// task is not dropped from inside its own run.
    leaves: RefCell<Option<gpui::Task<()>>>,
    waits: Cell<bool>,
}

impl Feel {
    /// Whether it is there, as it was drawn last.
    fn up(&self) -> bool {
        self.life.get().up
    }

    /// Whether the press is this bar's, on the part of it `hit`.
    fn takes(&self, ev: &MouseDownEvent, hit: &Hitbox, window: &Window) -> bool {
        self.up() && ev.button == MouseButton::Left && hit.is_hovered(window)
    }

    fn lives(self: &Rc<Self>, at: (f32, f32), stays: bool, window: &mut Window, cx: &mut App) {
        let (now, mut life) = (cx.background_executor().now(), self.life.get());
        let hand = self.near.get() || holds(self);
        let level = life.drawn(at, hand, stays, now, !cx.reduce_motion());
        self.life.set(life);
        // Over what somebody scrolls by their own hand it asks while that moves too. gpui-fast then makes no layer
        // of it, which a window built anew for every frame only pays for (a page of code, 2026-12-20: 4.3 ms a
        // frame, and 5.5 with the layer). A list costs the same either way.
        if life.moved && !self.of_box || !life.motion.rests(now) {
            window.request_animation_frame();
        } else if !hand && !stays && life.due(now).is_some() {
            self.wait(window, cx);
        }
        self.level.set(level);
    }

    fn wait(self: &Rc<Self>, window: &mut Window, cx: &mut App) {
        if self.waits.replace(true) {
            return;
        }
        let feel = Rc::downgrade(self);
        let task = window.spawn(cx, async move |cx| {
            let timer = cx.background_executor().clone();
            while let Some(due) = feel.upgrade().and_then(|f| f.life.get().due(timer.now())) {
                timer.timer(due.saturating_duration_since(timer.now())).await;
            }
            if let Some(feel) = feel.upgrade() {
                feel.waits.set(false);
            }
            let _ = cx.update(|window, _| window.refresh());
        });
        self.leaves.replace(Some(task));
    }
}

struct Held {
    bar: Rc<Feel>,
    place: Place,
    /// Where the track starts in the window, and what it is, as last laid out.
    from: f32,
    track: Track,
    grip: Grip,
    /// Where the content was before it was grabbed.
    was: f32,
    /// The frame the bar was last laid out in: a held bar that is gone lets go.
    frame: u64,
}

thread_local! {
    static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy)]
enum Look {
    Thumb(Inks),
    /// The outline of what shows, for a bar whose track has something to see through it.
    Frame {
        ink: Hsla,
    },
}

type Press = Rc<dyn Fn(&mut Window, &mut App)>;

/// A thumb's colours: at rest, and under the pointer or held.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Inks {
    pub rest: Hsla,
    pub strong: Hsla,
}

#[derive(IntoElement)]
pub struct Bar {
    key: ElementId,
    place: Place,
    look: Look,
    press: Option<Press>,
    over: Option<AnyElement>,
}

impl Bar {
    /// The bar lies on `track`, which fills its side and is always there: so is the bar then, as
    /// a frame of `ink`. A press that something on it stops is that thing's, where the thumb is not.
    pub fn over(mut self, ink: Hsla, track: AnyElement) -> Self {
        (self.over, self.look) = (Some(track), Look::Frame { ink });
        self
    }

    /// Hears a press on the bar, before it moves anything.
    pub fn on_press(mut self, press: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.press = Some(Rc::new(press));
        self
    }
}

fn new(inks: Inks, place: Place, key: ElementId) -> Bar {
    Bar { key, place, look: Look::Thumb(inks), press: None, over: None }
}

/// The bar down the right side of what `h` scrolls.
pub fn bar(inks: impl Into<Inks>, h: &ScrollHandle, key: impl Into<ElementId>) -> Bar {
    new(inks.into(), Place::Down(h.clone()), key.into())
}

/// The bar under lines wider than the pane, which `at` moves. `left`: what stays beside them.
pub fn bar_across(
    inks: impl Into<Inks>,
    at: &Rc<Cell<Pixels>>,
    (max, view): (Pixels, Pixels),
    left: Pixels,
    key: impl Into<ElementId>,
) -> Bar {
    new(inks.into(), Place::Across { at: at.clone(), max, view, left }, key.into())
}

/// A Mac can be set to always show scroll bars, and then ours stay too. Elsewhere nothing says so.
fn always(cx: &App) -> bool {
    cfg!(target_os = "macos") && !cx.should_auto_hide_scrollbars()
}

impl RenderOnce for Bar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Bar { key, place, look, press, over } = self;
        let named = key.clone();
        let feel = window.use_keyed_state(key, cx, |_, _| Rc::new(Feel::default())).read(cx).clone();
        let side = div().absolute().debug_selector(move || named.to_string()).map(|d| match &place {
            Place::Down(_) => d.top_0().bottom_0().right_0().w(px(HIT)),
            Place::Across { view, left, .. } => d.left(*left).bottom_0().h(px(HIT)).w(*view),
            Place::Wide(_) => d.left_0().right_0().bottom_0().h(px(HIT)),
        });
        let (wide, clear) = look.stands();
        let drawn = (wide + clear).min(HIT);
        let (lays, hears) = track(place.clone(), look, drawn, feel.clone(), press.clone());
        let (stands, draws) = thumb(place, look, feel, press);
        side.child(canvas(lays, hears).absolute().size_full())
            .children(over)
            .child(div().absolute().inset_0().child(canvas(stands, draws).size_full()))
    }
}

/// The bar of a box that scrolls by itself, drawn over all of it: one thing to lay out, as every list has it.
/// `below`: how far under the box the one across stands.
pub(super) fn of_box(
    inks: Inks,
    h: &ScrollHandle,
    (down, below): (bool, f32),
    id: ElementId,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (key, place) = match down {
        true => ((id, "down"), Place::Down(h.clone())),
        false => ((id, "across"), Place::Wide(h.clone())),
    };
    let new =
        |_: &mut Window, _: &mut gpui::Context<Rc<Feel>>| Rc::new(Feel { of_box: true, ..Feel::default() });
    let feel = window.use_keyed_state(key, cx, new).read(cx).clone();
    let look = Look::Thumb(inks);
    let (lays, hears) = track(place.clone(), look, THUMB_W + PAD, feel.clone(), None);
    let (stands, draws) = thumb(place, look, feel, None);
    canvas(
        move |b, window, cx| {
            let side = match down {
                true => Bounds::from_corners(point(b.right() - px(HIT), b.top()), b.bottom_right()),
                false => {
                    let foot = b.bottom() + px(below);
                    Bounds::from_corners(point(b.left(), foot - px(HIT)), point(b.right(), foot))
                }
            };
            (side, lays(side, window, cx), stands(side, window, cx))
        },
        move |_, (side, track, thumb), window, cx| {
            hears(side, track, window, cx);
            draws(side, thumb, window, cx);
        },
    )
    .size_full()
    .into_any_element()
}

/// The track, the bar's whole side, and where it is drawn. None where there is nothing to scroll.
type OnTrack = Option<(Track, Hitbox, Hitbox)>;
/// The track, the thumb's place and length on it, how much of it is there, and where it is grabbed.
type OnThumb = Option<(Track, f32, f32, f32, Hitbox)>;

/// What a `canvas` lays out, and then draws.
trait Lays<T>: FnOnce(Bounds<Pixels>, &mut Window, &mut App) -> T + 'static {}
impl<T, F: FnOnce(Bounds<Pixels>, &mut Window, &mut App) -> T + 'static> Lays<T> for F {}
trait Draws<T>: FnOnce(Bounds<Pixels>, T, &mut Window, &mut App) + 'static {}
impl<T, F: FnOnce(Bounds<Pixels>, T, &mut Window, &mut App) + 'static> Draws<T> for F {}

/// What lies under the bar hears nothing of the pointer, but for a selection that began in the text
/// and is dragged over it: that one ends where the button is let go, over the bar too. A box's own
/// sideways bar lies inside what the pointer lights up, so that stays lit; a press ends at the bar.
/// A bar that is not up hides nothing.
fn behind(place: &Place, up: bool) -> HitboxBehavior {
    match !up || edge::dragging() || matches!(place, Place::Wide(_)) {
        true => HitboxBehavior::Normal,
        false => HitboxBehavior::BlockMouseExceptScroll,
    }
}

/// Under what lies on the track: the pointer at the bar's side brings the bar up, and a press
/// where the track is drawn brings the thumb.
fn track(
    place: Place,
    look: Look,
    drawn: f32,
    feel: Rc<Feel>,
    press: Option<Press>,
) -> (impl Lays<OnTrack>, impl Draws<OnTrack>) {
    let (laid, mine) = (place.clone(), feel.clone());
    (
        move |b: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            let (at, max, view) = laid.read();
            let track = Track::new(laid.length(b) - 2. * PAD, view, max);
            if track.is_none() {
                mine.near.set(false);
            }
            let stays = matches!(look, Look::Frame { .. }) || always(cx);
            mine.lives((at, max), stays, window, cx);
            let track = track?;
            let side = window.insert_hitbox(b, HitboxBehavior::Normal);
            let len = laid.piece(b, 0., laid.length(b), drawn, 0.);
            Some((track, side, window.insert_hitbox(len, behind(&laid, mine.up()))))
        },
        move |b: Bounds<Pixels>, laid: OnTrack, window: &mut Window, _: &mut App| {
            let Some((track, side, hit)) = laid else { return };
            let near = {
                let feel = feel.clone();
                move |now: bool, window: &mut Window| {
                    if feel.near.replace(now) != now {
                        window.refresh();
                    }
                }
            };
            let leave = near.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, _| {
                if phase.capture() {
                    // The thumb and the marks lie over the side, so it asks what is at the pointer
                    // itself; a dialog or a menu over the bar still hides it.
                    let at = crate::drag::hovers(ev) && side.bounds.contains(&ev.position);
                    near(at && side.should_handle_scroll(window), window);
                }
            });
            window.on_mouse_event(move |_: &MouseExitEvent, phase, window, _| {
                if phase.capture() {
                    leave(false, window);
                }
            });
            window.set_cursor_style(CursorStyle::Arrow, &hit);
            let from = place.along(b.origin) + PAD;
            let grip = |track: &Track, _: f32, pointer: f32| Grip::on_track(track, pointer);
            grabs(place, feel, press, (from, track), hit, grip, window);
        },
    )
}

/// A press on `hit` takes hold of the thumb, by the grip that press has on it.
fn grabs(
    place: Place,
    feel: Rc<Feel>,
    press: Option<Press>,
    (from, track): (f32, Track),
    hit: Hitbox,
    grip: impl Fn(&Track, f32, f32) -> Grip + 'static,
    window: &mut Window,
) {
    window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
        if !phase.bubble() || !feel.takes(ev, &hit, window) {
            return;
        }
        let was = place.read().0;
        let grip = grip(&track, was, place.along(ev.position) - from);
        if let Some(at) = grip.put {
            place.put(at);
        }
        let (bar, place) = (feel.clone(), place.clone());
        hold(Held { bar, place, from, track, grip, was, frame: edge::frame() });
        pressed(&press, window, cx);
    });
}

/// Over what lies on the track: the thumb, where it is drawn and where it is grabbed.
fn thumb(
    place: Place,
    look: Look,
    feel: Rc<Feel>,
    press: Option<Press>,
) -> (impl Lays<OnThumb>, impl Draws<OnThumb>) {
    let (laid, mine) = (place.clone(), feel.clone());
    (
        move |b: Bounds<Pixels>, window: &mut Window, _: &mut App| {
            let (at, max, view) = laid.read();
            let track = Track::new(laid.length(b) - 2. * PAD, view, max)?;
            let from = laid.along(b.origin) + PAD;
            let (top, len) = HELD.with_borrow_mut(|held| match held {
                Some(h) if Rc::ptr_eq(&h.bar, &mine) => {
                    (h.from, h.track, h.place, h.frame) = (from, track, laid.clone(), edge::frame());
                    (h.grip.top(track, at), h.grip.thumb)
                }
                _ => (track.top(at), track.thumb),
            });
            let hit = laid.piece(b, PAD + top, len, HIT, 0.);
            Some((track, top, len, mine.level.get(), window.insert_hitbox(hit, behind(&laid, mine.up()))))
        },
        move |b: Bounds<Pixels>, laid: OnThumb, window: &mut Window, _: &mut App| {
            let Some((track, top, len, level, hit)) = laid else { return };
            let strong = holds(&feel) || hit.is_hovered(window);
            if level > 0. {
                let (wide, clear) = look.stands();
                look.paint(strong, level, place.piece(b, PAD + top, len, wide, clear), window);
            }
            let (seen, at) = (Cell::new(strong), hit.clone());
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, _| {
                let now = at.is_hovered(window);
                if phase.bubble() && seen.replace(now) != now {
                    window.refresh();
                }
            });
            window.set_cursor_style(CursorStyle::Arrow, &hit);
            let from = place.along(b.origin) + PAD;
            grabs(place, feel, press, (from, track), hit, Grip::on_thumb, window);
        },
    )
}

impl Look {
    /// How wide the thumb is drawn, and how far from the outer edge.
    fn stands(self) -> (f32, f32) {
        match self {
            Look::Thumb(_) => (THUMB_W, PAD),
            Look::Frame { .. } => (HIT, 1.),
        }
    }

    fn paint(self, strong: bool, level: f32, at: Bounds<Pixels>, window: &mut Window) {
        match self {
            Look::Thumb(inks) => {
                let ink = if strong { inks.strong } else { inks.rest };
                window.paint_quad(fill(at, ink.opacity(level)).corner_radii(px(THUMB_W / 2.)));
            }
            Look::Frame { ink } => {
                // tone: a frame and a wash quieter than the marks they lie over, and more of both in the hand.
                let (edge, wash) = if strong { (0.45, 0.14) } else { (0.22, 0.06) };
                let (edge, wash) = (ink.opacity(edge), ink.opacity(wash));
                window.paint_quad(quad(at, px(4.), wash, px(1.), edge, gpui::BorderStyle::default()));
            }
        }
    }
}

fn holds(bar: &Rc<Feel>) -> bool {
    HELD.with_borrow(|h| h.as_ref().is_some_and(|h| Rc::ptr_eq(&h.bar, bar)))
}

fn hold(held: Held) {
    // `watch` heard the press first and took it for the start of a selection in the text below.
    edge::forget();
    let (place, was) = (held.place.clone(), held.was);
    // A box's own sideways bar leaves lit what was lit.
    let under = match place {
        Place::Wide(_) => HitboxBehavior::Normal,
        Place::Down(_) | Place::Across { .. } => HitboxBehavior::BlockMouse,
    };
    HELD.set(Some(held));
    Carry::new("scroll bar", CursorStyle::Arrow, follows)
        .under(under)
        .only_while(|| HELD.with_borrow(|h| h.as_ref().is_some_and(|h| h.frame == edge::frame())))
        .dropped(|_, _| {
            if let Some(held) = HELD.take() {
                let (at, max, _) = held.place.read();
                // `scripts/ui-smoke.sh` reads it.
                tracing::debug!(at, max, "scroll bar let go");
            }
        })
        .begin(move |_, _| {
            HELD.take();
            place.put(was);
        });
}

fn follows(to: Point<Pixels>, window: &mut Window, _: &mut App) {
    let moved = HELD.with_borrow_mut(|h| {
        let h = h.as_mut()?;
        let at = h.grip.drag(h.track, h.place.along(to) - h.from)?;
        h.place.put(at);
        Some(())
    });
    if moved.is_some() {
        window.refresh();
    }
}

fn pressed(press: &Option<Press>, window: &mut Window, cx: &mut App) {
    if let Some(press) = press {
        press(window, cx);
    }
    cx.stop_propagation();
    window.refresh();
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Modifiers, Render, TestAppContext, VisualTestContext, uniform_list};
    use proptest::prelude::*;

    #[test]
    fn nothing_to_scroll_or_no_room_for_a_thumb_is_no_bar() {
        assert_eq!(Track::new(400., 400., 0.), None);
        assert_eq!(Track::new(THUMB_MIN, 400., 900.), None);
        assert_eq!(Track::new(400., 400., 400.).map(|t| t.thumb), Some(200.));
        assert_eq!(Track::new(400., 400., 1e6).map(|t| t.thumb), Some(THUMB_MIN), "still a thumb to grab");
    }

    fn tracks() -> impl Strategy<Value = Track> {
        (THUMB_MIN + 1. ..3000f32, 1f32..3000., 1f32..2e6)
            .prop_map(|(len, view, max)| Track::new(len, view, max).expect("there is something to scroll"))
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..Default::default() })]

        /// The law of a drag: taking hold and not moving changes nothing; the thumb stays under the
        /// pointer where it was taken, or at an end; the content goes the way the pointer goes and
        /// never the other; past either end is exactly that end; back where it was taken, the
        /// content is back.
        #[test]
        fn the_content_follows_the_thumb_and_the_thumb_the_pointer(
            track in tracks(),
            start in 0f32..=1.,
            within in 0f32..=1.,
            moves in prop::collection::vec(-4000f32..4000., 1..12),
        ) {
            let from = start * track.max;
            let press = track.top(from) + within * track.thumb;
            let mut grip = Grip::on_thumb(&track, from, press);
            prop_assert_eq!(grip.top(track, from), track.top(from), "the press moves nothing");
            prop_assert_eq!(grip.drag(track, press), None, "nor does a move of nothing");

            let (mut at, mut pointer) = (from, press);
            for to in moves {
                let was = at;
                at = grip.drag(track, to).unwrap_or(at);
                // A thumb at the very end is drawn within a rounding of where it was taken.
                let slack = track.max / track.run() * 1e-3 + track.max * 1e-6;
                prop_assert!((0. ..=track.max).contains(&at));
                let went = match to >= pointer {
                    true => at >= was - slack,
                    false => at <= was + slack,
                };
                prop_assert!(went, "{was} to {at} for {pointer} to {to}");
                let want = (to - grip.by).clamp(0., track.run());
                prop_assert!((grip.top(track, at) - want).abs() < 1e-3);
                pointer = to;
            }
            prop_assert_eq!(grip.drag(track, 1e5), Some(track.max));
            prop_assert_eq!(grip.drag(track, -1e5), Some(0.));
            let back = grip.drag(track, press).expect("it moved");
            prop_assert!((back - from).abs() <= track.max / track.run() * 1e-2 + 1., "{back} for {from}");
        }

        /// A press beside the thumb brings it under the pointer, and goes on as a drag from there.
        #[test]
        fn a_press_on_the_track_brings_the_thumb(track in tracks(), at in 0f32..=1.) {
            let press = at * track.len;
            let mut grip = Grip::on_track(&track, press);
            let top = grip.top(track, grip.put.expect("it moves at once"));
            prop_assert!((top..=top + track.thumb).contains(&press));
            prop_assert!(top == 0. || top == track.run() || (press - top - track.thumb / 2.).abs() < 1e-2);
            prop_assert_eq!(grip.drag(track, press), None);
        }

        /// Heights that become known during a drag move neither the thumb nor, while the pointer
        /// rests, the content; and the new end is reached.
        #[test]
        fn a_page_that_grows_under_a_drag_moves_no_thumb(
            track in tracks(),
            start in 0f32..=1.,
            to in -100f32..3100.,
            more in 1f32..3.,
        ) {
            let from = start * track.max;
            let mut grip = Grip::on_thumb(&track, from, track.top(from));
            let Some(at) = grip.drag(track, to) else { return Ok(()) };
            let top = grip.top(track, at);
            let max = track.max * more;
            let grown = Track { max, thumb: (track.thumb / more).max(THUMB_MIN), ..track };
            prop_assert_eq!(grip.top(grown, at), top);
            prop_assert_eq!(grip.thumb, track.thumb);
            prop_assert_eq!(grip.drag(grown, to), None);
            prop_assert_eq!(grip.drag(grown, 1e5), Some(max));
        }

        /// The law of coming and going: a bar is up while the pointer is at it, and for a moment after that and
        /// after the content moved, and then gone; content that is another or longer is not content that moved. It
        /// comes and goes one way at a time, and all the way.
        #[test]
        fn a_bar_comes_with_a_scroll_or_the_pointer_and_leaves(
            stays in any::<bool>(),
            frames in prop::collection::vec((1u64..2500, 0u8..5, any::<bool>(), prop::bool::weighted(0.3)), 1..40),
        ) {
            let (mut now, mut life) = (Instant::now(), Life::default());
            let (mut at, mut max) = (0., 100.);
            let (mut cause, mut hand) = (None, false);
            let (mut up, mut since, mut level) = (false, now, 0f32);
            for (n, (ms, what, quick, holds)) in frames.into_iter().enumerate() {
                now += Duration::from_millis(if quick { ms % 60 + 1 } else { ms });
                match what {
                    0 => at += 1.,
                    1 => (at, max) = (at / 2., max + 1.),
                    _ => {}
                }
                if (what == 0 && n > 0) || (hand && !holds) {
                    cause = Some(now);
                }
                hand = holds;
                let wants = stays || hand || cause.is_some_and(|c| now - c < LINGER);
                let turns = wants != up;
                if turns {
                    (up, since) = (wants, now);
                }
                let was = std::mem::replace(&mut level, life.drawn((at, max), hand, stays, now, true));
                prop_assert!((0. ..=1.).contains(&level));
                let on = if up { level >= was } else { level <= was };
                prop_assert!(turns || on, "{was} to {level}, up: {up}");
                if now - since >= Duration::from_millis(150) {
                    prop_assert_eq!(level, if up { 1. } else { 0. });
                }
                prop_assert!(wants || life.due(now).is_none(), "nothing is waited for");
            }
        }
    }

    const INKS: Inks = Inks { rest: gpui::hsla(0., 0., 0.6, 1.), strong: gpui::hsla(0., 0., 0.4, 1.) };

    fn watched() -> impl IntoElement {
        div().absolute().size_0().child(edge::watch()).children(crate::drag::shield(1))
    }

    const W: f32 = 300.;
    const H: f32 = 400.;
    const ROWS: usize = 50_000;
    const ROW_H: f32 = 20.;

    #[derive(Default)]
    struct Heard {
        rows: Cell<usize>,
        marks: Cell<usize>,
        bar: Cell<usize>,
        ends: Cell<usize>,
        frames: Cell<usize>,
    }

    /// Code with a mark on every stretch of its bar, as the editor draws it.
    struct Page {
        list: gpui::UniformListScrollHandle,
        heard: Rc<Heard>,
        marked: bool,
        drawn: bool,
        _escape: gpui::Subscription,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.heard.frames.set(self.heard.frames.get() + 1);
            let (rows, marks, bars) = (self.heard.clone(), self.heard.clone(), self.heard.clone());
            let list = uniform_list("rows", ROWS, move |range, _, _| {
                range
                    .map(|ix| {
                        let (down, over, end) = (rows.clone(), rows.clone(), rows.clone());
                        div()
                            .id(ix)
                            .h(px(ROW_H))
                            .w_full()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                down.rows.set(down.rows.get() + 1)
                            })
                            .on_mouse_up(MouseButton::Left, move |_, _, _| end.ends.set(end.ends.get() + 1))
                            .on_mouse_move(move |ev, window, _| {
                                window.refresh();
                                if !crate::drag::hovers(ev) {
                                    over.rows.set(over.rows.get() + 1)
                                }
                            })
                    })
                    .collect::<Vec<_>>()
            })
            .size_full()
            .track_scroll(&self.list);
            let text = edge::from_here_own(Some(self.list.0.borrow().base_handle.clone()));
            let h = self.list.0.borrow().base_handle.clone();
            let bar = bar(INKS, &h, "bar").on_press(move |_, _| bars.bar.set(bars.bar.get() + 1));
            // The mark covers the lower half of the track, the thumb's whole way down to the end.
            let mark = div()
                .id("mark")
                .absolute()
                .inset_0()
                .top(px(H / 2.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, _| marks.marks.set(marks.marks.get() + 1));
            let bar = match self.marked {
                true => bar.over(INKS.strong, mark.into_any_element()),
                false => bar,
            };
            div().size_full().child(watched()).child(
                div()
                    .relative()
                    .w(px(W))
                    .h(px(H))
                    .child(list)
                    .child(text)
                    .children(self.drawn.then_some(bar)),
            )
        }
    }

    fn page(cx: &mut TestAppContext, marked: bool) -> (gpui::Entity<Page>, &mut VisualTestContext) {
        HELD.set(None);
        let (view, cx) = cx.add_window_view(|window, cx| Page {
            list: Default::default(),
            heard: Default::default(),
            marked,
            drawn: true,
            _escape: crate::drag::watch(window, cx),
        });
        cx.run_until_parked();
        // A list knows its height once it is laid out.
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        (view, cx)
    }

    fn at(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    fn down(cx: &mut VisualTestContext, p: Point<Pixels>) {
        cx.simulate_mouse_move(p, None, Modifiers::none());
        cx.simulate_mouse_down(p, MouseButton::Left, Modifiers::none());
    }

    /// So long passes, and a frame is drawn whenever one is asked for.
    fn passes(cx: &mut VisualTestContext, ms: u64) {
        for _ in 0..ms / 10 {
            cx.executor().advance_clock(Duration::from_millis(10));
            cx.run_until_parked();
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
    }

    /// As a hand does it: the pointer comes there first.
    fn click(cx: &mut VisualTestContext, p: Point<Pixels>) {
        down(cx, p);
        up(cx, p);
    }

    fn drag(cx: &mut VisualTestContext, p: Point<Pixels>) {
        cx.simulate_mouse_move(p, MouseButton::Left, Modifiers::none());
    }

    fn up(cx: &mut VisualTestContext, p: Point<Pixels>) {
        cx.simulate_mouse_up(p, MouseButton::Left, Modifiers::none());
    }

    fn place(view: &gpui::Entity<Page>, cx: &mut VisualTestContext) -> (f32, f32) {
        view.read_with(cx, |p, _| {
            let h = p.list.0.borrow().base_handle.clone();
            (f32::from(-h.offset().y), f32::from(h.max_offset().y))
        })
    }

    fn heard(view: &gpui::Entity<Page>, cx: &mut VisualTestContext) -> (usize, usize, usize) {
        view.read_with(cx, |p, _| (p.heard.rows.get(), p.heard.marks.get(), p.heard.bar.get()))
    }

    const X: f32 = W - 5.;

    #[gpui::test]
    fn the_thumb_is_dragged_over_the_marks_to_both_ends_and_off_the_window(cx: &mut TestAppContext) {
        let (view, cx) = page(cx, true);
        let max = place(&view, cx).1;
        assert_eq!(max, ROWS as f32 * ROW_H - H);
        // The far edge of what can be grabbed, well left of the thumb as it is drawn elsewhere.
        down(cx, at(W - HIT + 1., PAD + 8.));
        assert_eq!(place(&view, cx).0, 0., "the press moves nothing");
        let mut last = 0.;
        for y in [60., 130., 220., 300.] {
            drag(cx, at(X, y));
            let now = place(&view, cx).0;
            assert!(now > last, "{y}: {now} after {last}");
            last = now;
        }
        drag(cx, at(100., 300.));
        assert_eq!(place(&view, cx).0, last, "off the bar the same height is the same place");
        drag(cx, at(-500., H + 900.));
        assert_eq!(place(&view, cx), (max, max), "the very bottom, from outside the window");
        drag(cx, at(X, H - PAD - 10.));
        up(cx, at(X, H - PAD - 10.));
        assert_eq!(heard(&view, cx), (0, 0, 1), "no row and no mark heard any of it");
        let rest = place(&view, cx).0;
        cx.simulate_mouse_move(at(X, 100.), None, Modifiers::none());
        assert_eq!(place(&view, cx).0, rest, "let go is let go");

        down(cx, at(X, H - PAD - 10.));
        drag(cx, at(X, -900.));
        up(cx, at(X, -900.));
        assert_eq!((place(&view, cx).0, heard(&view, cx)), (0., (0, 0, 2)), "and the very top");
    }

    #[gpui::test]
    fn escape_takes_the_content_back_to_where_the_thumb_was_taken(cx: &mut TestAppContext) {
        let (view, cx) = page(cx, true);
        down(cx, at(X, PAD + 8.));
        drag(cx, at(X, 60.));
        up(cx, at(X, 60.));
        let was = place(&view, cx).0;
        down(cx, at(X, 60.));
        drag(cx, at(X, 300.));
        assert!(place(&view, cx).0 > was);
        cx.simulate_keystrokes("escape");
        assert_eq!(place(&view, cx).0, was);
        drag(cx, at(X, 200.));
        up(cx, at(X, 200.));
        assert_eq!(place(&view, cx).0, was, "the rest of the press moves nothing");
        down(cx, at(X, 60.));
        drag(cx, at(X, 100.));
        assert!(place(&view, cx).0 > was, "and the next one does");
    }

    #[gpui::test]
    fn a_mark_is_pressed_where_the_thumb_is_not(cx: &mut TestAppContext) {
        let (view, cx) = page(cx, true);
        cx.simulate_click(at(X, 300.), Modifiers::none());
        assert_eq!((place(&view, cx).0, heard(&view, cx)), (0., (0, 1, 0)));
        down(cx, at(X, 150.));
        let there = place(&view, cx).0;
        assert!(there > 0., "with no mark there, the track brings the thumb");
        drag(cx, at(X, 160.));
        assert!(place(&view, cx).0 > there, "and it is in the hand");
        up(cx, at(X, 160.));
        assert_eq!(heard(&view, cx), (0, 1, 1));
    }

    #[gpui::test]
    fn the_text_beside_the_drawn_bar_keeps_its_presses(cx: &mut TestAppContext) {
        let (view, cx) = page(cx, false);
        for x in [W - HIT - 1., W - HIT + 2.] {
            cx.simulate_click(at(x, 200.), Modifiers::none());
        }
        assert_eq!((place(&view, cx).0, heard(&view, cx)), (0., (2, 0, 0)));
        click(cx, at(W - 4., 200.));
        assert!(place(&view, cx).0 > 0.);
        assert_eq!(heard(&view, cx), (2, 0, 1));
    }

    /// Found 2026-12-22: a button could not be pressed for a bar nobody saw.
    #[gpui::test]
    fn a_bar_that_is_not_up_takes_no_press(cx: &mut TestAppContext) {
        let (view, cx) = page(cx, false);
        // On the thumb and on the track, before the bar ever came and after it left again.
        for (n, y) in [PAD + 8., 200.].into_iter().enumerate() {
            cx.simulate_click(at(X, y), Modifiers::none());
            assert_eq!((place(&view, cx).0, heard(&view, cx)), (0., (n + 1, 0, 0)), "at {y}");
        }
        cx.simulate_mouse_move(at(X, 200.), None, Modifiers::none());
        cx.simulate_mouse_move(at(100., 200.), None, Modifiers::none());
        passes(cx, 1800);
        cx.simulate_click(at(X, 200.), Modifiers::none());
        assert_eq!((place(&view, cx).0, heard(&view, cx)), (0., (3, 0, 0)), "it has left");
        click(cx, at(X, 200.));
        assert!(place(&view, cx).0 > 0., "and is pressed where the pointer brought it up");
        assert_eq!(heard(&view, cx), (3, 0, 1));
    }

    #[gpui::test]
    fn a_drag_whose_end_nobody_told_or_whose_bar_is_gone_is_over(cx: &mut TestAppContext) {
        let (view, cx) = page(cx, true);
        down(cx, at(X, PAD + 8.));
        drag(cx, at(X, 100.));
        let there = place(&view, cx).0;
        assert!(there > 0.);
        cx.simulate_mouse_move(at(X, 300.), None, Modifiers::none());
        assert_eq!(place(&view, cx).0, 0., "it is put back");
        drag(cx, at(X, 350.));
        assert_eq!(place(&view, cx).0, 0., "the button is another's by now");

        up(cx, at(X, 350.));
        down(cx, at(X, PAD + 8.));
        drag(cx, at(X, 100.));
        view.update(cx, |p, cx| {
            p.drawn = false;
            cx.notify();
        });
        edge::new_frame();
        cx.run_until_parked();
        drag(cx, at(X, 300.));
        assert_eq!(place(&view, cx).0, 0.);
        assert!(HELD.with_borrow(Option::is_none));
    }

    #[gpui::test]
    fn a_selection_dragged_over_the_bar_ends_in_the_text(cx: &mut TestAppContext) {
        let (view, cx) = page(cx, true);
        down(cx, at(100., 30.));
        drag(cx, at(110., 30.));
        let before = heard(&view, cx);
        for y in [PAD + 8., 150.] {
            drag(cx, at(X, y));
        }
        up(cx, at(X, 150.));
        let (rows, marks, bar) = heard(&view, cx);
        assert_eq!((rows - before.0, marks, bar), (2, 0, 0), "the text hears the selection out");
        assert_eq!(view.read_with(cx, |p, _| p.heard.ends.get()), 1);
        assert_eq!(place(&view, cx).0, 0.);
        down(cx, at(X, PAD + 8.));
        drag(cx, at(X, 100.));
        up(cx, at(X, 100.));
        assert!(place(&view, cx).0 > 0., "and the thumb is to be had again");
    }

    /// Every frame drawn costs the whole window: none is drawn for a bar that only stands there.
    #[gpui::test]
    fn a_bar_leaves_by_itself_and_draws_nothing_while_it_stands(cx: &mut TestAppContext) {
        let (view, cx) = page(cx, false);
        let wheel = gpui::ScrollEvent {
            position: at(100., 100.),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-40.))),
            ..Default::default()
        };
        cx.simulate_event(wheel);
        cx.run_until_parked();
        assert_eq!(place(&view, cx).0, 40.);
        let frames = |cx: &mut VisualTestContext, ms: u64| {
            let drawn = |cx: &mut VisualTestContext| view.read_with(cx, |p, _| p.heard.frames.get());
            let was = drawn(cx);
            passes(cx, ms);
            drawn(cx) - was
        };
        assert!(frames(cx, 200) > 5, "it comes");
        assert_eq!(frames(cx, 1000), 0, "it stands");
        assert!(frames(cx, 300) > 3, "it leaves");
        assert_eq!(frames(cx, 3000), 0, "it is gone");
    }

    #[gpui::test]
    fn the_wheel_moves_the_content_after_a_drag(cx: &mut TestAppContext) {
        let (view, cx) = page(cx, true);
        down(cx, at(X, PAD + 8.));
        drag(cx, at(X, 100.));
        up(cx, at(X, 100.));
        let there = place(&view, cx).0;
        for x in [100., X] {
            let was = place(&view, cx).0;
            cx.simulate_event(gpui::ScrollEvent {
                position: at(x, 100.),
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-40.))),
                ..Default::default()
            });
            assert_eq!(place(&view, cx).0, was + 40., "at {x}, over the thumb too");
        }
        assert_eq!(place(&view, cx).0, there + 80.);
    }

    thread_local! {
        static OVER: Cell<bool> = const { Cell::new(false) };
        static PRESSES: Cell<usize> = const { Cell::new(0) };
    }

    /// A box three times as wide as what shows it, as a table or a block of code in a description.
    struct Wide;

    impl Render for Wide {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let ground = crate::scroll::Ground::of(gpui::white());
            let inside = div()
                .id("inside")
                .debug_selector(|| "inside".into())
                .flex_none()
                .w(px(3. * W))
                .h(px(100.))
                .on_hover(|over, _, _| OVER.set(*over))
                .on_mouse_down(MouseButton::Left, |_, _, _| PRESSES.set(PRESSES.get() + 1));
            let wide = crate::scroll::x(div().id("wide"))
                .barred(|_| INKS)
                .fading(ground, false)
                .flex()
                .child(inside);
            div().size_full().child(watched()).child(div().w(px(W)).child(wide))
        }
    }

    /// A box between two others, with a bar of its own or without.
    struct Tall(ScrollHandle, bool);

    impl Render for Tall {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let tall = crate::scroll::y(div().id("tall")).track(&self.0).flex_1().min_h_0();
            let tall = if self.1 { tall.barred(|_| INKS) } else { tall };
            let other = || div().h(px(50.)).flex_none();
            div().size_full().child(watched()).child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(W))
                    .h(px(H))
                    .child(other())
                    .child(tall.child(div().h(px(3. * H))))
                    .child(other()),
            )
        }
    }

    #[gpui::test]
    fn the_bar_of_a_box_lies_over_it_and_takes_no_room(cx: &mut TestAppContext) {
        HELD.set(None);
        let handle = ScrollHandle::new();
        let (view, cx) = cx.add_window_view(|_, _| Tall(handle.clone(), false));
        cx.run_until_parked();
        let bare = handle.bounds();
        click(cx, at(X, 200.));
        assert_eq!(handle.offset().y, px(0.), "there is no bar to press");
        view.update(cx, |v, cx| {
            v.1 = true;
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(handle.bounds(), bare);
        assert_eq!((bare.top(), bare.size), (px(50.), size(px(W), px(H - 100.))));
        click(cx, at(X, H - 49.));
        assert_eq!(handle.offset().y, px(0.), "under the box it is not");
        click(cx, at(X, H - 51.));
        assert_eq!(-handle.offset().y, handle.max_offset().y, "at the box's foot is its end");
    }

    /// A box in a room of its own: as high as its content, or, where it scrolls down too, 200 high.
    struct Foot {
        handle: ScrollHandle,
        both: bool,
        fades: bool,
        wide: f32,
    }

    impl Render for Foot {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            use crate::scroll::{Ground, both, x};
            let area = (if self.both { both } else { x })(div().id("foot"));
            let area = area.track(&self.handle).barred(|_| INKS);
            let area = match self.fades {
                true => area.fading(Ground::of(gpui::white()), self.wide > W),
                false => area.runs_on(self.wide > W),
            };
            let area = match (self.both, self.fades) {
                (true, true) => area.size_full(),
                (true, false) => area.flex_1().min_h_0(),
                _ => area,
            };
            let high = if self.both { 3. * H } else { 100. };
            let inside = div().flex_none().w(px(self.wide)).h(px(high));
            let room = div().debug_selector(|| "room".into()).w(px(W)).flex().flex_col();
            let room = room.when(self.both, |d| d.h(px(200.)));
            let room = room.child(area.flex().items_start().child(inside));
            div().size_full().child(watched()).child(room)
        }
    }

    /// The law of a bar across: it never stands on what the box shows, and a box whose content fits gives it no room.
    #[gpui::test]
    fn a_bar_across_stands_under_what_runs_on_and_takes_no_room_where_it_fits(cx: &mut TestAppContext) {
        for n in 0..12 {
            HELD.set(None);
            let (both, fades, wide) = (n % 2 == 1, n / 2 % 2 == 1, [W / 2., W, 3. * W][n / 4]);
            let handle = ScrollHandle::new();
            let foot = Foot { handle: handle.clone(), both, fades, wide };
            let (_, cx) = cx.add_window_view(|_, _| foot);
            cx.run_until_parked();
            let said = format!("both {both}, fades {fades}, {wide} wide");
            let foot = if wide > W { ROOM } else { 0. };
            let room = cx.debug_bounds("room").unwrap();
            let seen = if both { handle.bounds().bottom() } else { room.top() + px(100.) };
            assert_eq!(room.size.height, px(if both { 200. } else { 100. + foot }), "{said}");
            assert_eq!(room.bottom() - seen, px(foot), "{said}: in its first frame too");
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            assert_eq!(cx.debug_bounds("room").unwrap(), room, "{said}: nothing moves");
            let bar = room.bottom() - px(PAD + THUMB_W / 2.);
            click(cx, point(px(W - PAD - 1.), bar));
            assert_eq!(-handle.offset().x, handle.max_offset().x, "{said}: a press there is the bar's");
            assert_eq!(handle.max_offset().x > px(0.), wide > W, "{said}");
        }
    }

    #[gpui::test]
    fn a_box_that_scrolls_sideways_goes_with_its_bar_and_with_the_wheel(cx: &mut TestAppContext) {
        HELD.set(None);
        let (_, cx) = cx.add_window_view(|_, _| Wide);
        cx.run_until_parked();
        // The bar knows the box once it is laid out.
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let left = |cx: &mut VisualTestContext| f32::from(cx.debug_bounds("inside").unwrap().left());
        assert_eq!(left(cx), 0.);
        let y = 100. - PAD - THUMB_W / 2.;
        cx.simulate_mouse_move(at(W / 2., 50.), None, Modifiers::default());
        cx.simulate_mouse_move(at(PAD + 20., y), None, Modifiers::default());
        cx.run_until_parked();
        assert!(OVER.get(), "what the pointer lit up stays lit with the pointer on the bar");
        down(cx, at(PAD + 20., y));
        drag(cx, at(PAD + 60., y));
        cx.run_until_parked();
        drag(cx, at(PAD + 70., y));
        cx.run_until_parked();
        assert!(OVER.get(), "and while the thumb is held");
        up(cx, at(PAD + 70., y));
        cx.run_until_parked();
        // The thumb is a third of the track, so 50 along it is some 150 of the content.
        let dragged = left(cx);
        assert!((-160. ..-140.).contains(&dragged), "the content went with the thumb: {dragged}");
        assert_eq!(PRESSES.get(), 0, "a press on the bar ends at the bar");
        cx.simulate_event(gpui::ScrollEvent {
            position: at(W / 2., 50.),
            delta: gpui::ScrollDelta::Pixels(point(px(-100.), px(0.))),
            ..Default::default()
        });
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(left(cx), dragged - 100., "and the wheel still moves it");
    }
}
