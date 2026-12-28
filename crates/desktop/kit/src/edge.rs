//! A drag held past the edge of what shows its text scrolls that and goes on, for a field, code and a column's
//! text (`text`) alike.

use std::cell::Cell;
use std::time::Duration;

use gpui::{
    AnyElement, App, Bounds, Pixels, Point, ScrollEvent, ScrollHandle, TouchPhase, Window, point, prelude::*,
    px,
};

/// A press on text that is dragged past the edge of what shows it scrolls that and takes the
/// selection along: once here for every text field, drawn text and code view. Each marks where
/// such a drag may start with `from_here`, and the window's `watch` does the rest by sending
/// the wheel steps a person would, so whatever scrolls there scrolls as it always does.
struct Start {
    /// Where the text is, as much of it as shows.
    text: Bounds<Pixels>,
    /// What shows it: past this, the drag scrolls.
    view: Bounds<Pixels>,
    /// Where the text's content is, scrolled with it: unchanged after a step, nothing moved.
    mark: Point<Pixels>,
}

/// Where the text a drag goes on over is, and which of a column's texts it is: the next line may come to stand
/// just where the last one was.
type Mark = (Option<crate::text::Place>, Point<Pixels>);

struct Dragging {
    /// Which of `STARTS` it began in, as its text and view were. None: in a column's text (`text`), and then the
    /// text nearest the pointer says what scrolls.
    start: Option<(Bounds<Pixels>, Bounds<Pixels>)>,
    /// Where the press was: the drag scrolls only toward an edge it has moved toward since.
    from: Point<Pixels>,
    at: Point<Pixels>,
    /// The frame a step was sent in, and the mark it was sent from.
    sent: Option<(u64, Mark)>,
    /// The ticks while the pointer is out; a finished one is kept until the next replaces it,
    /// as a task is not dropped from inside its own run.
    ticking: Option<gpui::Task<()>>,
    live: bool,
}

impl Dragging {
    /// The step it wants now, where it goes on from, and where the text there is.
    fn now(&self) -> Option<(Option<Pixels>, Point<Pixels>, Mark)> {
        let step = |view| edge_step_from(self.from.y, self.at.y, view);
        if let Some((text, view)) = self.start {
            let aim = edge_aim(self.at, text, view);
            let mark = STARTS.with_borrow(|s| {
                s.iter().rev().find(|s| s.view == view && s.text.contains(&aim)).map(|s| s.mark)
            })?;
            return Some((step(view), aim, (None, mark)));
        }
        let column = crate::text::held()?;
        let near = crate::text::nearest(column, self.at)?;
        let step = step(near.view).filter(|by| crate::text::goes_on(column, near.view, *by > px(0.)));
        Some((step, edge_aim(self.at, near.shown, near.view), (Some(near.spot.at), near.mark)))
    }
}

/// Whether the button is down on text that a drag may scroll.
pub fn dragging() -> bool {
    DRAGGING.with_borrow(|d| d.as_ref().is_some_and(|d| d.start.is_some()) || crate::text::held().is_some())
}

/// For what took the press after `watch` heard it.
pub fn forget() {
    DRAGGING.set(None);
}

/// The frame drawn last, by its number.
pub fn frame() -> u64 {
    FRAME.get()
}

thread_local! {
    static STARTS: std::cell::RefCell<Vec<Start>> = const { std::cell::RefCell::new(Vec::new()) };
    static DRAGGING: std::cell::RefCell<Option<Dragging>> = const { std::cell::RefCell::new(None) };
    static SENDING: Cell<bool> = const { Cell::new(false) };
    static FRAME: Cell<u64> = const { Cell::new(0) };
}

/// The band inside the edge where the drag starts scrolling, and how far past the edge it
/// reaches full speed.
pub(crate) const EDGE_BAND: f32 = 16.;
pub(crate) const EDGE_RAMP: f32 = 96.;
/// How far one tick (one frame) moves, slowest and fastest.
const STEP_MIN: f32 = 8.;
const STEP_MAX: f32 = 48.;
const TICK: Duration = Duration::from_millis(16);

/// How far one tick scrolls with the pointer at `y`: none well inside `view`, down (positive)
/// near or past its bottom, up near or past its top, faster the further out, never past `STEP_MAX`.
fn edge_step(y: Pixels, view: Bounds<Pixels>) -> Option<Pixels> {
    let y = f32::from(y);
    let (top, bottom) = (f32::from(view.top()) + EDGE_BAND, f32::from(view.bottom()) - EDGE_BAND);
    if top >= bottom {
        return None;
    }
    let speed = |past: f32| STEP_MIN + (past / EDGE_RAMP).min(1.) * (STEP_MAX - STEP_MIN);
    match () {
        _ if y > bottom => Some(px(speed(y - bottom))),
        _ if y < top => Some(px(-speed(top - y))),
        _ => None,
    }
}

/// `edge_step` for a drag pressed at `from`: only toward an edge the pointer has moved toward
/// since, so a press near an edge, or a drag away from it, scrolls nothing.
fn edge_step_from(from: Pixels, y: Pixels, view: Bounds<Pixels>) -> Option<Pixels> {
    edge_step(y, view).filter(|s| (*s > px(0.) && y > from) || (*s < px(0.) && y < from))
}

/// Whether a drag held at the edge goes on: until a frame has drawn since the last step, wait;
/// after one, go on only if the step moved the text.
fn moved_since<M: PartialEq>(sent: Option<(u64, M)>, frame: u64, mark: M) -> Option<bool> {
    match sent {
        Some((at, _)) if at == frame => None,
        Some((_, was)) => Some(was != mark),
        None => Some(true),
    }
}

/// Where the drag goes on while it scrolls: the pointer, held inside the text that shows, so
/// the selection reaches the last line in view rather than nothing past the edge.
fn edge_aim(at: Point<Pixels>, text: Bounds<Pixels>, view: Bounds<Pixels>) -> Point<Pixels> {
    let inside = |v: Pixels, lo: Pixels, hi: Pixels| match lo + px(2.) < hi - px(2.) {
        true => v.clamp(lo + px(2.), hi - px(2.)),
        false => lo,
    };
    point(inside(at.x, text.left(), text.right()), inside(at.y, view.top(), view.bottom()))
}

thread_local! {
    /// The boxes that scroll and are now being laid out, the innermost last: where each stops
    /// showing what is in it, and what shows the text in it to a drag.
    static WITHIN: std::cell::RefCell<Vec<Shows>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[derive(Clone, Copy)]
pub(crate) struct Shows {
    pub cut: Bounds<Pixels>,
    pub view: Bounds<Pixels>,
}

/// A box that scrolls, laid out and drawn as itself, that says while it is laid out what shows
/// the text in it. Only a box that scrolls up and down is that: one that scrolls sideways shows
/// all of its lines, so a drag toward its top or bottom scrolls what the box stands in.
///
/// The content mask does not say it. Once a box has scrolled for two frames the library draws
/// more of it than shows, to keep, and the mask inside is all of that.
pub struct Within {
    pub inner: AnyElement,
    pub up_down: bool,
    /// It scrolls sideways, by this.
    pub across: Option<ScrollHandle>,
    /// Drawn over it, as large as it is.
    pub over: Vec<AnyElement>,
}

impl gpui::Element for Within {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ()) {
        (self.inner.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let around = shows(window);
        let cut = bounds.intersect(&around.cut);
        let view = if self.up_down { cut } else { around.view };
        WITHIN.with_borrow_mut(|within| within.push(Shows { cut, view }));
        self.inner.prepaint(window, cx);
        WITHIN.with_borrow_mut(|within| within.pop());
        for over in &mut self.over {
            over.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(across) = self.across.take() {
            // Before the box itself hears it and moves.
            window.on_mouse_event(move |ev: &ScrollEvent, phase, window, _| {
                if phase.capture() && across.bounds().contains(&ev.position) {
                    let by = ev.delta.pixel_delta(window.line_height()).x;
                    crate::swipe::takes_back(by, across.offset().x);
                }
            });
        }
        self.inner.paint(window, cx);
        for over in &mut self.over {
            over.paint(window, cx);
        }
    }
}

/// A page the app scrolls up and down by its own hand, no `Area`: it shows the text in it.
pub fn page(page: impl IntoElement) -> impl IntoElement {
    Within { inner: page.into_any_element(), up_down: true, across: None, over: Vec::new() }
}

/// What shows the element being laid out: the innermost box of ours that scrolls, and in none,
/// whatever clips it.
pub(crate) fn shows(window: &Window) -> Shows {
    let mask = window.content_mask().bounds;
    WITHIN.with_borrow(|within| within.last().copied()).unwrap_or(Shows { cut: mask, view: mask })
}

/// Marks its parent as text a drag may start on; what shows it is the box round it that scrolls
/// up and down (the page round a field).
pub fn from_here() -> impl IntoElement {
    marked(None)
}

/// Marks its parent as text that is itself what scrolls (a code view), with `handle`.
pub fn from_here_own(handle: Option<ScrollHandle>) -> impl IntoElement {
    marked(Some(handle))
}

fn marked(own: Option<Option<ScrollHandle>>) -> impl IntoElement {
    gpui::canvas(
        move |b, window, _| {
            let shows = shows(window);
            let text = b.intersect(&window.content_mask().bounds).intersect(&shows.cut);
            if text.size.height <= px(0.) || text.size.width <= px(0.) {
                return;
            }
            let (view, mark) = match &own {
                Some(handle) => (text, handle.as_ref().map_or(b.origin, |h| b.origin + h.offset())),
                None => (shows.view, b.origin),
            };
            STARTS.with_borrow_mut(|s| s.push(Start { text, view, mark }));
        },
        |_, _, _, _| {},
    )
    // Left to itself it lies below what is drawn before it, out of sight.
    .absolute()
    .inset_0()
    .size_full()
}

/// Between what is brought into view and the edge it came in at.
const CLEAR: f32 = 8.;

/// How far what shows it scrolls for `it` to be seen whole, and from its top if it is higher than that.
fn unseen(it: Bounds<Pixels>, view: Bounds<Pixels>) -> Option<Pixels> {
    let (over, under) = (view.top() - it.top(), it.bottom() - view.bottom());
    let clear = (view.size.height - it.size.height).clamp(px(0.), px(CLEAR));
    match () {
        _ if over > px(0.) => Some(over + clear),
        _ if under > px(0.) => Some(-(under + clear).min(it.top() - view.top())),
        _ => None,
    }
}

fn wheel(at: Point<Pixels>, by: Pixels, modifiers: gpui::Modifiers, window: &mut Window, cx: &mut App) {
    let wheel = ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), by)),
        modifiers,
        touch_phase: TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    };
    window.dispatch_event(gpui::PlatformInput::Scroll(wheel), cx);
}

/// Scrolls what shows the element now being laid out until `it` is seen, by the wheel step a person would send.
pub(crate) fn brings(it: Bounds<Pixels>, window: &mut Window) {
    let view = shows(window).cut;
    let Some(by) = unseen(it, view).filter(|_| view.size.height > px(0.)) else { return };
    let aim = edge_aim(it.center(), view, view);
    window.on_next_frame(move |window, cx| {
        let stood = window.mouse_position(); // by hand: the pointer is told where it is
        // The second is for the pointer, which has not moved.
        for (position, by) in [(aim, by), (stood, px(0.))] {
            wheel(position, by, window.modifiers(), window, cx);
        }
    });
    window.refresh();
}

/// Called first in the window's frame, before any `from_here`: the starts of the frame before
/// are gone.
pub fn new_frame() {
    STARTS.with_borrow_mut(Vec::clear);
    WITHIN.with_borrow_mut(Vec::clear);
    crate::order::new_frame();
    crate::text::new_frame();
    crate::popup::new_frame();
    crate::dialog::new_frame();
    FRAME.set(FRAME.get() + 1);
}

/// The window's half of every drag and selection: first in the window, it hears the press, the drag and the
/// release before anything under them.
pub fn watch() -> impl IntoElement {
    // The listeners first, and what is drawn last after them.
    gpui::div().absolute().size_0().child(listens()).child(crate::hover::told())
}

fn listens() -> impl IntoElement {
    let drags = gpui::canvas(
        |_, _, _| {},
        |_, _, window, _| {
            crate::control::listen(window);
            crate::popup::listen(window);
            crate::hover::listen(window);
            crate::toast::listen(window);
            crate::drag::listen(window);
            crate::text::listen(window);
            window.on_mouse_event(|ev: &gpui::MouseDownEvent, phase, _, _| {
                if !phase.capture() || ev.button != gpui::MouseButton::Left {
                    return;
                }
                let start = STARTS.with_borrow(|s| {
                    s.iter().rev().find(|s| s.text.contains(&ev.position)).map(|s| (s.text, s.view))
                });
                DRAGGING.set(Some(Dragging {
                    start,
                    from: ev.position,
                    at: ev.position,
                    sent: None,
                    ticking: None,
                    live: false,
                }));
            });
            window.on_mouse_event(|ev: &gpui::MouseMoveEvent, phase, window, cx| {
                if !phase.capture() || SENDING.get() {
                    return;
                }
                if ev.pressed_button != Some(gpui::MouseButton::Left) {
                    DRAGGING.set(None);
                    return;
                }
                let start = DRAGGING.with_borrow_mut(|d| {
                    let d = d.as_mut()?;
                    d.at = ev.position;
                    let wanted = !d.live && d.now().is_some_and(|(step, ..)| step.is_some());
                    d.live |= wanted;
                    if wanted {
                        d.sent = None;
                    }
                    wanted.then_some(())
                });
                if start.is_some() {
                    let task = window.spawn(cx, async |cx| {
                        loop {
                            cx.background_executor().timer(TICK).await;
                            if !cx.update(edge_tick).unwrap_or(false) {
                                break;
                            }
                        }
                    });
                    DRAGGING.with_borrow_mut(|d| {
                        if let Some(d) = d.as_mut() {
                            d.ticking = Some(task);
                        }
                    });
                }
            });
            window.on_mouse_event(|ev: &gpui::MouseUpEvent, phase, _, _| {
                if phase.capture() && ev.button == gpui::MouseButton::Left {
                    DRAGGING.set(None);
                }
            });
        },
    );
    drags.absolute().size_0()
}

/// One frame of a drag held past the edge: a wheel step where the text shows, then the drag
/// again where the pointer is, held inside. False once the pointer is back inside, or once a
/// step moved nothing (the text is at its end).
fn edge_tick(window: &mut Window, cx: &mut App) -> bool {
    let frame = FRAME.get();
    let Some(next) = DRAGGING.with_borrow_mut(|d| {
        let d = d.as_mut()?;
        let go = match d.now() {
            Some((Some(step), aim, mark)) => match moved_since(d.sent, frame, mark) {
                None => Some(None),
                Some(true) => {
                    d.sent = Some((frame, mark));
                    Some(Some((step, aim)))
                }
                Some(false) => None,
            },
            _ => None,
        };
        d.live = go.is_some();
        go
    }) else {
        return false;
    };
    let Some((step, aim)) = next else { return true };
    let modifiers = window.modifiers();
    SENDING.set(true);
    wheel(aim, -step, modifiers, window, cx);
    window.dispatch_event(
        gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
            position: aim,
            pressed_button: Some(gpui::MouseButton::Left),
            modifiers,
        }),
        cx,
    );
    SENDING.set(false);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(100.)), gpui::size(px(400.), px(300.)))
    }

    #[test]
    fn a_drag_well_inside_scrolls_nothing() {
        assert_eq!(edge_step(px(250.), view()), None);
        assert_eq!(edge_step(px(100. + EDGE_BAND + 1.), view()), None);
        assert_eq!(edge_step(px(400. - EDGE_BAND - 1.), view()), None);
    }

    #[test]
    fn a_drag_at_or_past_an_edge_steps_toward_it_faster_the_further_out() {
        let near = edge_step(px(400. - EDGE_BAND + 1.), view()).expect("in the band");
        let past = edge_step(px(440.), view()).expect("past the bottom");
        let far = edge_step(px(2000.), view()).expect("far past");
        assert!(near > px(0.) && near < past && past < far, "{near:?} {past:?} {far:?}");
        assert_eq!(far, px(STEP_MAX), "capped");
        assert!(near >= px(STEP_MIN));
        let up = edge_step(px(60.), view()).expect("past the top");
        assert_eq!(up, -edge_step(px(440.), view()).unwrap(), "the same each way");
    }

    #[test]
    fn a_view_too_short_for_both_bands_never_steps() {
        let thin = Bounds::new(point(px(0.), px(0.)), gpui::size(px(100.), px(2. * EDGE_BAND)));
        assert_eq!(edge_step(px(500.), thin), None);
    }

    #[test]
    fn the_drag_goes_on_inside_the_text_that_shows() {
        let text = Bounds::new(point(px(20.), px(50.)), gpui::size(px(200.), px(1000.)));
        let aim = edge_aim(point(px(600.), px(900.)), text, view());
        assert_eq!(aim, point(px(218.), px(398.)), "held inside the text across, the view down");
        let aim = edge_aim(point(px(30.), px(10.)), text, view());
        assert_eq!(aim, point(px(30.), px(102.)));
    }

    #[test]
    fn a_drag_scrolls_only_toward_an_edge_it_moved_toward() {
        let bottom = px(400. - EDGE_BAND / 2.);
        assert_eq!(edge_step_from(bottom, bottom, view()), None, "a press at the edge, unmoved");
        assert_eq!(edge_step_from(px(395.), px(392.), view()), None, "moving away from the edge");
        assert!(edge_step_from(px(250.), bottom, view()).is_some_and(|s| s > px(0.)));
        assert!(edge_step_from(px(250.), px(104.), view()).is_some_and(|s| s < px(0.)));
        assert_eq!(edge_step_from(px(90.), px(104.), view()), None, "pressed above, moving down");
    }

    #[test]
    fn a_step_waits_for_a_frame_and_stops_when_it_moved_nothing() {
        let (a, b) = (point(px(0.), px(10.)), point(px(0.), px(-38.)));
        assert_eq!(moved_since(None, 5, a), Some(true), "the first step goes");
        assert_eq!(moved_since(Some((5, a)), 5, a), None, "no frame drawn since: wait");
        assert_eq!(moved_since(Some((5, a)), 6, b), Some(true), "it moved: go on");
        assert_eq!(moved_since(Some((6, b)), 7, b), Some(false), "it moved nothing: stop");
    }
}
