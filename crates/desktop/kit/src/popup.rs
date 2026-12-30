//! What is raised over the page and hangs at what opened it: a menu (`menu`), a card that a press closes, a card
//! or a tooltip that comes with the pointer (`hover`). Here is where it stands, what it stands on and how it
//! comes and goes, once for all of them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::menu::Menu;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, BoxShadow, ClickEvent, ContentMask, CursorStyle, Div, Element,
    ElementId, FocusHandle, GlobalElementId, HitboxBehavior, Hsla, InspectorElementId, InteractiveElement,
    IntoElement, LayoutId, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, Size, Stateful,
    StatefulInteractiveElement, Style, Styled, Window, black, canvas, div, point, prelude::*, px, size,
};

/// What is raised is drawn over every dialog, and the last raised over the ones before it.
pub const LAYER: usize = 10;
/// A tooltip is over all that, and over the toasts.
pub const TIP: usize = crate::toast::LAYER + 1;
/// Between what opened it and the card.
pub const GAP: f32 = 4.;
/// Between the card and the window's edge.
pub const MARGIN: f32 = 8.;
/// A side with less room than this is not stood on when the whole window has more.
const LEAST: f32 = 160.;
/// A card as wide as the room beside it is drawn this much wider, on a screen that has no half pixels.
const SNAP: f32 = 2.;
/// What is higher than this has its tooltip at the pointer.
const TALL: f32 = 64.;
/// How far the pointer's arrow reaches down.
const ARROW: f32 = 20.;

/// What everything raised stands on: `fill`, with a soft edge in the text's `ink`.
pub fn ground(fill: Hsla, ink: Hsla) -> Div {
    let layer = |y: f32, blur: f32, spread: f32, color: Hsla| BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    };
    // The edge is no border, so what stands on the ground has all of it.
    let edge = layer(0., 0., 1., ink.opacity(0.08));
    let shadow =
        vec![edge, layer(10., 28., -6., black().opacity(0.22)), layer(2., 6., -2., black().opacity(0.12))];
    div().rounded(px(10.)).bg(fill).shadow(shadow)
}

/// Which side of what opened it a card stands on, where it has the room.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Side {
    /// Under it, from its left edge.
    #[default]
    Under,
    /// Right of it, from its top.
    Beside,
    /// Over its middle, for a tooltip that came up with the pointer here.
    Over(Point<Pixels>),
}

/// Where what opened it was drawn last.
#[derive(Clone, Debug, Default)]
pub struct Spot {
    at: Rc<Cell<Bounds<Pixels>>>,
    /// Its text colour, which is the code's on one that stands in code.
    ink: Rc<Cell<Hsla>>,
    room: Pixels,
    side: Side,
}

impl Spot {
    /// Laid over what it is the place of, for what opens by no press.
    pub fn measures(&self) -> impl Styled + IntoElement + use<> {
        let at = self.at.clone();
        canvas(move |bounds, _, _| at.set(bounds), |_, _, _, _| ()).absolute().inset_0()
    }

    pub(crate) fn lies(&self, at: Bounds<Pixels>) {
        self.at.set(at);
    }

    /// What hangs here stands right of it where there is room, else left of it.
    pub fn beside(self) -> Self {
        Self { side: Side::Beside, ..self }
    }

    pub(crate) fn over(self, pointer: Point<Pixels>) -> Self {
        Self { side: Side::Over(pointer), ..self }
    }
}

#[derive(Clone, Debug)]
pub enum Place {
    At(Point<Pixels>),
    By(Spot),
}

impl Place {
    /// It takes its side as if it were this high, so it keeps to it as it grows and shrinks.
    pub fn for_height(self, room: f32) -> Self {
        match self {
            Place::By(spot) => Place::By(Spot { room: px(room), ..spot }),
            at => at,
        }
    }

    pub(crate) fn trigger(&self) -> Bounds<Pixels> {
        match self {
            Place::At(at) => Bounds { origin: *at, size: Size::default() },
            Place::By(spot) => spot.at.get(),
        }
    }

    fn side(&self) -> Side {
        match self {
            Place::At(_) => Side::Under,
            Place::By(spot) => spot.side,
        }
    }

    fn gap(&self) -> Pixels {
        match self {
            Place::At(_) => px(0.),
            Place::By(_) => px(GAP),
        }
    }

    fn room(&self) -> Pixels {
        match self {
            Place::At(_) => px(0.),
            Place::By(spot) => spot.room,
        }
    }

    pub(crate) fn is(&self, other: &Place) -> bool {
        match (self, other) {
            (Place::At(a), Place::At(b)) => a == b,
            (Place::By(a), Place::By(b)) => Rc::ptr_eq(&a.at, &b.at),
            _ => false,
        }
    }

    pub(crate) fn covers(&self, at: Point<Pixels>) -> bool {
        self.trigger().contains(&at)
    }
}

impl From<Point<Pixels>> for Place {
    fn from(at: Point<Pixels>) -> Self {
        Place::At(at)
    }
}

/// A button that is down: where it went down, and when.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Down {
    pub(crate) button: MouseButton,
    pub(crate) at: Point<Pixels>,
    pub(crate) since: Instant,
}

thread_local! {
    static PRESSED: RefCell<Option<Place>> = const { RefCell::new(None) };
    /// The frame has a card up that a press closes.
    static UP: Cell<bool> = const { Cell::new(false) };
    static DOWN: Cell<Option<Down>> = const { Cell::new(None) };
    /// What is round each picture of this frame that is on its way out.
    static LEAVING: RefCell<Vec<FocusHandle>> = const { RefCell::new(Vec::new()) };
    /// What is laid out now is on its way out.
    static PICTURED: Cell<bool> = const { Cell::new(false) };
}

/// Whether `at` stands in what is only a picture any more, though the frame still has it.
pub(crate) fn leaves_with(at: &FocusHandle, window: &Window) -> bool {
    LEAVING.with_borrow(|all| all.iter().any(|round| round.contains(at, window)))
}

/// Something drawn, which while it is on its way out hears no pointer, no key and no screen reader.
pub(crate) struct Picture {
    id: ElementId,
    /// What is round it then.
    leaves: Option<FocusHandle>,
    inner: AnyElement,
}

impl Picture {
    pub(crate) fn of(id: impl Into<ElementId>, leaves: Option<FocusHandle>, inner: Div) -> Self {
        let inner = inner.when_some(leaves.as_ref(), |inner, round| inner.track_focus(round));
        Self { id: id.into(), leaves, inner: inner.into_any_element() }
    }

    /// One that stands, and is what it is.
    pub(crate) fn stands(id: impl Into<ElementId>, inner: AnyElement) -> Self {
        Self { id: id.into(), leaves: None, inner }
    }
}

impl Element for Picture {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn a11y_role(&self) -> Option<gpui::Role> {
        self.leaves.is_some().then_some(gpui::Role::GenericContainer)
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        node.set_hidden();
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
        let was = PICTURED.replace(self.leaves.is_some());
        let laid = self.inner.request_layout(window, cx);
        PICTURED.set(was);
        (laid, ())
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
        let heard = self.leaves.as_ref().map(|round| {
            LEAVING.with_borrow_mut(|all| all.push(round.clone()));
            ContentMask { bounds: Bounds::default() }
        });
        window.with_content_mask(heard, |window| self.inner.prepaint(window, cx));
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

/// What was pressed to open something, else where the pointer is.
pub fn pressed(window: &Window) -> Place {
    PRESSED.take().unwrap_or_else(|| Place::At(window.mouse_position()))
}

pub fn press_again(place: &Place) {
    PRESSED.set(Some(place.clone()));
}

pub(crate) fn forget() {
    PRESSED.take();
}

/// The button that is down now.
pub(crate) fn down() -> Option<Down> {
    DOWN.get()
}

/// The window's half, for `edge::watch`: what opens on a press asks here which one it was.
pub(crate) fn listen(window: &mut Window) {
    window.on_mouse_event(|ev: &MouseDownEvent, phase, _, cx| {
        if phase.capture() {
            // What an earlier press was on is no place for what this one opens.
            PRESSED.take();
            let since = cx.background_executor().now();
            DOWN.set(Some(Down { button: ev.button, at: ev.position, since }));
        }
    });
    window.on_mouse_event(|_: &MouseUpEvent, phase, _, _| {
        if phase.capture() {
            DOWN.set(None);
        }
    });
}

/// The spot of what has this name. It stays what it is from frame to frame.
pub fn spot(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> Spot {
    window.use_keyed_state((id.into(), "spot"), cx, |_, _| Spot::default()).read(cx).clone()
}

/// `el` is pressed to open something that hangs at it. `edge` is its border, and `ink` its text's colour.
pub fn opens(el: Stateful<Div>, spot: &Spot, edge: f32, ink: Hsla) -> Stateful<Div> {
    let (measured, spot) = (spot.clone(), spot.clone());
    let out = px(-edge);
    el.child(
        canvas(
            move |bounds, window, _| {
                measured.at.set(bounds);
                measured.ink.set(ink);
                window.insert_hitbox(bounds, HitboxBehavior::Normal)
            },
            move |_, hitbox, window, _| {
                window.on_mouse_event(move |_: &MouseDownEvent, phase, window, _| {
                    if phase.capture() && hitbox.is_hovered(window) {
                        PRESSED.set(Some(Place::By(spot.clone())));
                    }
                })
            },
        )
        .absolute()
        .top(out)
        .bottom(out)
        .left(out)
        .right(out),
    )
}

/// The same for what opens a menu, which is up as soon as the button is down: the same press slides to an
/// item. `raise` hears a key as well. A press that is not `meant` for it goes to what it stands in.
pub fn raises(
    el: Stateful<Div>,
    spot: &Spot,
    edge: f32,
    ink: Hsla,
    meant: impl Fn() -> bool + Clone + 'static,
    raise: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (raise, by_key) = (Rc::new(raise), Place::By(spot.clone()));
    let (on_press, on_down) = (raise.clone(), meant.clone());
    opens(el, spot, edge, ink)
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            if !on_down() {
                return;
            }
            cx.stop_propagation();
            on_press(&ClickEvent::default(), window, cx)
        })
        .on_click(move |ev, window, cx| {
            let by_hand = !matches!(ev, ClickEvent::Keyboard(_));
            if !by_hand || meant() {
                cx.stop_propagation();
            }
            if !by_hand {
                press_again(&by_key);
                raise(ev, window, cx)
            }
        })
}

/// The room between the window's edges and what is raised in it. A window too small for one has none.
fn margins(window: Size<Pixels>) -> (Pixels, Pixels) {
    (px(MARGIN).min(window.width / 2.), px(MARGIN).min(window.height / 2.))
}

/// How much there is under and over what opened it.
fn rooms(trigger: Bounds<Pixels>, window: Size<Pixels>, gap: Pixels) -> (Pixels, Pixels) {
    let (_, my) = margins(window);
    (window.height - my - trigger.bottom() - gap, trigger.top() - gap - my)
}

/// The largest it may be.
fn most(trigger: Bounds<Pixels>, window: Size<Pixels>, gap: Pixels, side: Side) -> Size<Pixels> {
    let (mx, my) = margins(window);
    let (whole, (under, over)) = (window.height - 2. * my, rooms(trigger, window, gap));
    let most = under.max(over).min(whole);
    let high = if most < px(LEAST) || side != Side::Under { whole } else { most };
    size(window.width - 2. * mx, high)
}

/// Where a card stands, and the point of it that is at what opened it, from its top left (0, 0) to its bottom
/// right (1, 1).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stands {
    at: Bounds<Pixels>,
    out_of: Point<f32>,
}

/// A card stands on its side of what opened it, and turns to the other where there is no room. `card` is at most
/// `most`. `room` is the height its side is chosen by.
fn place(
    trigger: Bounds<Pixels>,
    card: Size<Pixels>,
    room: Pixels,
    window: Size<Pixels>,
    gap: Pixels,
    side: Side,
) -> Stands {
    let (mx, my) = margins(window);
    let (right, bottom) = (window.width - mx, window.height - my);
    let stands = |x: Pixels, y: Pixels, out_of: Point<f32>| {
        let origin = point(x.min(right - card.width).max(mx), y.min(bottom - card.height).max(my));
        Stands { at: Bounds { origin, size: card }, out_of }
    };
    if let Side::Over(pointer) = side {
        return tip(trigger, card, pointer, my, gap, stands);
    }
    let far = trigger.right() + gap;
    let near = trigger.left() - gap - card.width;
    let fits = far + card.width <= right + px(SNAP);
    if side == Side::Beside && (fits || near >= mx) {
        return match fits {
            true => stands(far, trigger.top(), point(0., 0.)),
            false => stands(near, trigger.top(), point(1., 0.)),
        };
    }
    let turns = trigger.left() + card.width > right && trigger.right() - card.width >= mx;
    let x = if turns { trigger.right() - card.width } else { trigger.left() };
    let (under, over) = rooms(trigger, window, gap);
    let up = under < card.height.max(room) && (over >= card.height.max(room) || over > under);
    let y = match up {
        true => trigger.top() - gap - card.height,
        false => trigger.bottom() + gap,
    };
    stands(x, y, point(if turns { 1. } else { 0. }, if up { 1. } else { 0. }))
}

/// A tooltip is over the middle of what it names, or under it and under the pointer. On one that is wider it goes
/// along with the pointer, and on a tall one it is at the pointer.
fn tip(
    trigger: Bounds<Pixels>,
    card: Size<Pixels>,
    pointer: Point<Pixels>,
    my: Pixels,
    gap: Pixels,
    stands: impl Fn(Pixels, Pixels, Point<f32>) -> Stands,
) -> Stands {
    let half = card.width / 2.;
    let middle = match trigger.size.width > card.width {
        true => pointer.x.max(trigger.left() + half).min(trigger.right() - half),
        false => trigger.center().x,
    };
    let tall = trigger.size.height > px(TALL);
    let (top, foot) = if tall { (pointer.y, pointer.y) } else { (trigger.top(), trigger.bottom()) };
    let (over, under) = (top - gap - card.height, (foot + gap).max(pointer.y + px(ARROW)));
    let up = over >= my;
    let mut stands =
        stands(middle - half, if up { over } else { under }, point(0.5, if up { 1. } else { 0. }));
    if card.width > px(0.) {
        stands.out_of.x = ((middle - stands.at.left()) / card.width).clamp(0., 1.);
    }
    stands
}

/// It comes in this long and leaves in the second.
pub(crate) const ENTER: Duration = Duration::from_millis(140);
pub(crate) const LEAVE: Duration = Duration::from_millis(100);
/// A frame that took longer than this takes no more than this of the way out.
const LONGEST: Duration = Duration::from_millis(32);
/// What was not drawn for so long is gone.
const FORGOTTEN: Duration = Duration::from_millis(500);

/// How much of it is there, from nothing to all of it. It can be turned round at any moment, and goes on from
/// where it is.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Motion {
    from: f32,
    pub(crate) to: f32,
    since: Option<Instant>,
    /// It goes by the frames that are drawn of it, of which this was the last.
    drawn: Option<Instant>,
}

impl Motion {
    fn takes(&self) -> Duration {
        let whole = if self.to > self.from { ENTER } else { LEAVE };
        whole.mul_f32((self.to - self.from).abs())
    }

    fn gone(&self, now: Instant) -> Duration {
        let Some(since) = self.since else { return Duration::MAX };
        let Some(drawn) = self.drawn else { return now.saturating_duration_since(since) };
        let late = now.saturating_duration_since(drawn);
        let late = if late < FORGOTTEN { late.min(LONGEST) } else { late };
        drawn.saturating_duration_since(since) + late
    }

    pub(crate) fn at(&self, now: Instant) -> f32 {
        if self.rests(now) {
            return self.to;
        }
        let gone = self.gone(now).as_secs_f32() / self.takes().as_secs_f32();
        // Leaving, it begins gentler: what is half gone in its first frame is not seen to leave.
        let bends = if self.to > self.from { 3 } else { 2 };
        self.from + (self.to - self.from) * (1. - (1. - gone).powi(bends))
    }

    pub(crate) fn rests(&self, now: Instant) -> bool {
        self.gone(now) >= self.takes()
    }

    /// With `moves` off it is there, or gone, at once.
    pub(crate) fn send(&mut self, to: f32, now: Instant, moves: bool) {
        let from = if moves { self.at(now) } else { to };
        *self = Self { from, to, since: Some(now), drawn: None };
    }

    /// It leaves by the frames that are drawn of it: a slow one, as after a choice that opens a page, skips nothing.
    pub(crate) fn leaves(&mut self, now: Instant, moves: bool) {
        self.send(0., now, moves);
        self.drawn = Some(now);
    }

    /// `at`, for a frame that is drawn now.
    pub(crate) fn steps(&mut self, now: Instant) -> f32 {
        if self.drawn.is_some() && !self.rests(now) {
            // As if it had begun so much later as this frame was late.
            self.since = Some(now - self.gone(now));
            self.drawn = Some(now);
        }
        self.at(now)
    }
}

/// How much smaller its ground is as it begins to come: it grows out of what opened it.
fn grown(whole: Stands, level: f32) -> Bounds<Pixels> {
    let less = |len: Pixels, part: f32, most: f32| (len * part).min(px(most)) * (1. - level);
    let Bounds { origin, size: all } = whole.at;
    let (w, h) = (less(all.width, 0.08, 20.), less(all.height, 0.16, 36.));
    let origin = origin + point(w * whole.out_of.x, h * whole.out_of.y);
    Bounds { origin, size: size(all.width - w, all.height - h) }
}

struct Life {
    place: Place,
    up: bool,
    motion: Motion,
    card: Bounds<Pixels>,
    /// Round what is left of it.
    round: FocusHandle,
}

/// One raised thing, from when it opens until the last of it is gone.
#[derive(Clone)]
pub struct Popup(Rc<RefCell<Life>>);

impl Popup {
    pub fn open(place: Place, cx: &App) -> Self {
        let mut motion = Motion::default();
        motion.send(1., cx.background_executor().now(), !cx.reduce_motion());
        let (card, round) = (Bounds::default(), cx.focus_handle());
        Self(Rc::new(RefCell::new(Life { place, up: true, motion, card, round })))
    }

    pub fn is_up(&self) -> bool {
        self.0.borrow().up
    }

    /// It leaves. From here on it hears nothing.
    pub fn shut(&self, cx: &App) {
        let mut life = self.0.borrow_mut();
        if std::mem::take(&mut life.up) {
            life.motion.leaves(cx.background_executor().now(), !cx.reduce_motion());
        }
    }

    /// It vanishes: what it hung at is gone.
    pub(crate) fn drop(&self) {
        let mut life = self.0.borrow_mut();
        (life.up, life.motion) = (false, Motion::default());
    }

    /// All of it is there at once.
    pub(crate) fn whole(self, cx: &App) -> Self {
        self.0.borrow_mut().motion.send(1., cx.background_executor().now(), false);
        self
    }

    /// `was` had not left yet: this one goes on from where that is.
    pub(crate) fn goes_on_from(self, was: &Popup, cx: &App) -> Self {
        let mut motion = was.0.borrow().motion;
        motion.send(1., cx.background_executor().now(), !cx.reduce_motion());
        self.0.borrow_mut().motion = motion;
        self
    }

    /// How much of it is there, and whether that stays.
    fn level(&self, cx: &App) -> (f32, bool) {
        let (mut life, now) = (self.0.borrow_mut(), cx.background_executor().now());
        (life.motion.steps(now), life.motion.rests(now) && life.up)
    }

    /// The last of it was drawn.
    pub(crate) fn gone(&self, cx: &App) -> bool {
        let life = self.0.borrow();
        !life.up && life.motion.rests(cx.background_executor().now())
    }

    pub fn place(&self) -> Place {
        self.0.borrow().place.clone()
    }

    pub(crate) fn stands_at(&self, place: Place) {
        self.0.borrow_mut().place = place;
    }

    /// Where it stands.
    pub(crate) fn card(&self) -> Bounds<Pixels> {
        self.0.borrow().card
    }

    /// It in the window, closed by a press anywhere else but in a toast, which does nothing more. `ground` is what it stands on,
    /// as an empty box, and `card` what is on that. What opened it is lit.
    pub fn hang(&self, ground: Div, card: Div) -> AnyElement {
        let popup = self.clone();
        let up = self.is_up();
        let hears =
            canvas(move |_, _, _| UP.set(UP.get() || up), move |_, _, window, _| popup.listen(window));
        let card = card.child(hears.absolute().size_0());
        Raised::new(self, Way::Holds, ground, card).layer(LAYER)
    }

    fn listen(&self, window: &mut Window) {
        if !self.is_up() {
            return;
        }
        let popup = self.clone();
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
            let mine = phase.capture() && popup.is_up() && !crate::menu::up(window);
            let beside = !popup.card().contains(&ev.position) && !crate::toast::over(ev.position, window);
            if mine && beside {
                popup.shut(cx);
                window.refresh();
                cx.stop_propagation();
            }
        });
    }
}

impl AsRef<Popup> for Popup {
    fn as_ref(&self) -> &Popup {
        self
    }
}

/// What is raised and what it is about, for as long as any of it is seen.
pub struct Shown<T, P = Popup>(Option<(P, T)>);

impl<T, P> Default for Shown<T, P> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T, P: AsRef<Popup>> Shown<T, P> {
    /// One that opens again before it was gone goes on from where it is.
    pub fn open(&mut self, raised: P, about: T, cx: &App) {
        let here = raised.as_ref().place();
        if let Some((was, _)) = self.0.take().filter(|(was, _)| was.as_ref().place().is(&here)) {
            raised.as_ref().clone().goes_on_from(was.as_ref(), cx);
        }
        self.0 = Some((raised, about));
    }

    pub fn is_up(&self) -> bool {
        self.get().is_some()
    }

    pub fn get(&self) -> Option<&T> {
        self.0.as_ref().filter(|(raised, _)| Popup::is_up(raised.as_ref())).map(|(_, about)| about)
    }

    pub fn get_mut(&mut self) -> Option<&mut T> {
        self.0.as_mut().filter(|(raised, _)| Popup::is_up(raised.as_ref())).map(|(_, about)| about)
    }

    /// What there is to draw, also while it leaves.
    pub fn drawn(&self, cx: &App) -> Option<(&P, &T)> {
        self.0.as_ref().filter(|(raised, _)| !raised.as_ref().gone(cx)).map(|(raised, about)| (raised, about))
    }

    /// Whether it was up.
    pub fn shut(&mut self, cx: &App) -> bool {
        let was = self.is_up();
        self.0.iter().for_each(|(raised, _)| Popup::shut(raised.as_ref(), cx));
        was
    }

    /// Lets go of what is seen no more.
    pub fn sweep(&mut self, cx: &App) {
        self.0.take_if(|(raised, _)| raised.as_ref().gone(cx));
    }

    pub(crate) fn raised(&self) -> Option<&P> {
        self.0.as_ref().map(|(raised, _)| raised).filter(|raised| Popup::is_up(raised.as_ref()))
    }
}

/// What it does to the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    /// Nothing behind it lights up or hears a press, and the press that closes it may have been on what opened
    /// it, which then must not open it again.
    Holds,
    /// It is there for the pointer, and so is what is round it.
    Stands,
    /// The pointer goes through it.
    Tells,
}

pub(crate) struct Raised {
    popup: Popup,
    /// Whose it is, if it has items.
    menu: Option<Menu>,
    way: Way,
    ground: Div,
    card: Option<Div>,
}

impl Raised {
    pub(crate) fn new(popup: &Popup, way: Way, ground: Div, card: Div) -> Self {
        Self { popup: popup.clone(), menu: None, way, ground, card: Some(card) }
    }

    pub(crate) fn menu(menu: &Menu, ground: Div, card: Div) -> Self {
        Self { menu: Some(menu.clone()), ..Self::new(menu.as_ref(), Way::Holds, ground, card) }
    }

    pub(crate) fn layer(self, layer: usize) -> AnyElement {
        gpui::deferred(self).with_priority(layer).into_any_element()
    }
}

pub(crate) struct Drawn {
    card: AnyElement,
    ground: AnyElement,
    stands: Stands,
    shows: Bounds<Pixels>,
    level: f32,
    cover: Option<gpui::Hitbox>,
}

/// Whether this press only closes something, or is in a toast. For what hears a press before that can stop it.
pub fn taken(ev: &MouseDownEvent, window: &Window) -> bool {
    crate::toast::over(ev.position, window) || crate::menu::up(window) || UP.get()
}

pub(crate) fn new_frame() {
    UP.set(false);
    LEAVING.with_borrow_mut(Vec::clear);
}

/// What is drawn of something, as it was drawn last while it was up: what leaves does not change any more.
pub struct Kept<T>(RefCell<Option<Rc<T>>>);

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self(RefCell::new(None))
    }
}

impl<T> Kept<T> {
    /// What there is to draw: what `now` says while it is `up`, and else what it said last.
    pub fn shows(&self, up: bool, now: impl FnOnce() -> Option<T>) -> Option<Rc<T>> {
        if up {
            *self.0.borrow_mut() = now().map(Rc::new);
        }
        self.0.borrow().clone()
    }
}

/// A list that comes and goes with what is typed. It is drawn in every frame, `up` or not: `draws` says what it
/// stands on, as an empty box, and what is on that, and is asked while any of it is seen.
pub fn under(
    id: impl Into<ElementId>,
    up: bool,
    draws: impl FnOnce() -> Option<(Div, Div)> + 'static,
) -> impl IntoElement {
    Under { id: id.into(), up, draws: Box::new(draws) }
}

type Draws = Box<dyn FnOnce() -> Option<(Div, Div)>>;

#[derive(IntoElement)]
struct Under {
    id: ElementId,
    up: bool,
    draws: Draws,
}

impl gpui::RenderOnce for Under {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        type Is = (Shown<()>, Spot);
        let is = window.use_keyed_state((self.id, "under"), cx, |_, _| Is::default());
        let raised = is.update(cx, |(shown, spot), cx| {
            shown.sweep(cx);
            // What it hangs from leaves, and it with that.
            match self.up && !PICTURED.get() {
                true if !shown.is_up() => shown.open(Popup::open(Place::By(spot.clone()), cx), (), cx),
                true => {}
                false => drop(shown.shut(cx)),
            }
            shown.drawn(cx).map(|(popup, _)| popup.clone())
        });
        let raised = raised.and_then(|popup| {
            let (ground, card) = (self.draws)()?;
            Some(Raised::new(&popup, Way::Stands, ground, card).layer(LAYER))
        });
        let spot = is.read(cx).1.clone();
        div().absolute().inset_0().child(spot.measures()).children(raised)
    }
}

impl Element for Raised {
    type RequestLayoutState = ();
    type PrepaintState = Drawn;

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
    ) -> Drawn {
        if let Some(menu) = &self.menu {
            menu.is_drawn(window, cx);
        }
        let (all, place) = (window.viewport_size(), self.popup.place());
        let (trigger, gap, side) = (place.trigger(), place.gap(), place.side());
        let (level, rests) = self.popup.level(cx);
        if !rests {
            window.request_animation_frame();
        }
        let up = self.popup.is_up();
        let holds = self.way == Way::Holds && up;
        // Behind it nothing lights up, and nothing hears the press that closes it.
        if holds {
            let whole = Bounds { origin: Point::default(), size: all };
            window.insert_hitbox(whole, HitboxBehavior::BlockMouseExceptScroll);
        }
        let by = matches!(place, Place::By(_));
        let cover =
            (holds && by).then(|| window.insert_hitbox(trigger, HitboxBehavior::BlockMouseExceptScroll));
        let most = most(trigger, all, gap, side);
        let card = self.card.take().unwrap_or_else(div).flex().flex_col().opacity(level);
        let round = (!up).then(|| self.popup.0.borrow().round.clone());
        let id = ("raised", Rc::as_ptr(&self.popup.0) as usize);
        let card = card.max_w(most.width).max_h(most.height);
        let mut card = Picture::of(id, round, card).into_any_element();
        let natural = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
        let laid = card.layout_as_root(natural, window, cx);
        let mut stands = crate::popup::place(trigger, laid, place.room(), all, gap, side);
        stands.at.origin = stands.at.origin.map(|p| p.round());
        let shows = grown(stands, level);
        self.popup.0.borrow_mut().card = stands.at;
        if up && self.way != Way::Tells {
            window.insert_hitbox(stands.at, HitboxBehavior::BlockMouse);
        }
        let ground = std::mem::replace(&mut self.ground, div());
        let mut ground = ground.w(shows.size.width).h(shows.size.height).opacity(level).into_any_element();
        ground.layout_as_root(natural, window, cx);
        ground.prepaint_at(shows.origin, window, cx);
        let heard = (self.way == Way::Tells).then(|| ContentMask { bounds: Bounds::default() });
        window.with_content_mask(heard, |window| card.prepaint_at(stands.at.origin, window, cx));
        Drawn { card, ground, stands, shows, level, cover }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        drawn: &mut Drawn,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(cover) = &drawn.cover {
            window.set_cursor_style(CursorStyle::PointingHand, cover);
        }
        if let (Way::Holds, Place::By(spot)) = (self.way, self.popup.place()) {
            // tone: the selected fill, laid over a trigger already drawn.
            let lit = gpui::fill(spot.at.get(), spot.ink.get().opacity(0.08 * drawn.level));
            // glyph: a small button's corner.
            window.paint_quad(lit.corner_radii(px(6.)));
        }
        drawn.ground.paint(window, cx);
        let shows = ContentMask { bounds: drawn.shows };
        let whole = drawn.shows == drawn.stands.at;
        window.with_content_mask((!whole).then_some(shows), |window| drawn.card.paint(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Modifiers, Render, TestAppContext, VisualTestContext};
    use proptest::prelude::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 4096, failure_persistence: None, ..Default::default() })]

        /// The law of the place. Whatever is raised lies inside the window, however small that is and wherever
        /// what opened it stands. It lines up with that, under it first and over it where there is no room, and
        /// lies over it only where neither side has any to speak of.
        #[test]
        fn what_is_raised_stays_in_the_window(
            (w, h) in (1f32..3000., 1f32..2000.), (x, y) in (-200f32..3200., -200f32..2200.),
            (tw, th) in (0f32..400., 0f32..60.), (cw, ch) in (0f32..1200., 0f32..3000.),
            gap in prop_oneof![Just(0f32), Just(GAP)], room in prop_oneof![Just(0f32), 0f32..600.],
        ) {
            let (window, trigger, gap) = (size(px(w), px(h)), rect(x, y, tw, th), px(gap));
            let most = most(trigger, window, gap, Side::Under);
            let card = size(px(cw).min(most.width), px(ch).min(most.height));
            let got = place(trigger, card, px(room), window, gap, Side::Under);
            let (turned, up) = (got.out_of.x == 1., got.out_of.y == 1.);
            let (mx, my) = margins(window);
            let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.01);
            let least = |a: Pixels, b: Pixels| a >= b || near(a, b);
            prop_assert!(least(got.at.left(), mx) && least(window.width - mx, got.at.right()), "{got:?}");
            prop_assert!(least(got.at.top(), my) && least(window.height - my, got.at.bottom()), "{got:?}");

            let across = |l: Pixels| l >= mx && l + card.width <= window.width - mx;
            let (left, right) = (across(trigger.left()), across(trigger.right() - card.width));
            let lines_up = match turned {
                true => near(got.at.right(), trigger.right()),
                false => near(got.at.left(), trigger.left()),
            };
            prop_assert!(lines_up || near(got.at.left(), mx) || !left && !right, "{got:?}");
            prop_assert!(!(left && turned), "the left edges come first");

            let (under, over) = rooms(trigger, window, gap);
            let (fits_under, fits_over) = (card.height <= under, card.height <= over);
            let seen = trigger.top() >= my && trigger.bottom() <= window.height - my;
            if seen && (fits_under || fits_over) && up == (over > under || !fits_under) {
                let beside = if up {
                    near(got.at.bottom(), trigger.top() - gap)
                } else {
                    near(got.at.top(), trigger.bottom() + gap)
                };
                prop_assert!(beside, "{got:?} is not at {trigger:?}");
            }
            prop_assert!(card.height.max(px(room)) > under || !up, "under comes first");
            if seen && px(ch) > under.max(over) && under.max(over) >= px(LEAST) {
                let covers = got.at.bottom() > trigger.top() + px(0.01)
                    && got.at.top() < trigger.bottom() - px(0.01);
                prop_assert!(!covers, "with room beside it, what opened it stays in sight: {got:?}");
            }
        }

        /// The law of what stands beside: inside the window, right of what opened it where there is room, else left
        /// of it, else as any other card; and where there is room on a side it never lies on what opened it.
        #[test]
        fn beside_is_right_then_left(
            (w, h) in (200f32..2000., 100f32..1500.), (x, y) in (0f32..1900., 0f32..1400.),
            (tw, th) in (1f32..600., 1f32..60.), (cw, ch) in (1f32..700., 1f32..600.),
        ) {
            let (window, trigger) = (size(px(w), px(h)), rect(x, y, tw, th));
            let most = most(trigger, window, px(GAP), Side::Beside);
            let card = size(px(cw).min(most.width), px(ch).min(most.height));
            let got = place(trigger, card, px(0.), window, px(GAP), Side::Beside);
            let (mx, my) = margins(window);
            prop_assert!(got.at.left() >= mx && got.at.right() <= window.width - mx + px(0.01), "{got:?}");
            prop_assert!(got.at.top() >= my && got.at.bottom() <= window.height - my + px(0.01), "{got:?}");
            let right = trigger.right() + px(GAP) + card.width <= window.width - mx + px(SNAP);
            let left = trigger.left() - px(GAP) - card.width >= mx;
            match (right, left) {
                (true, _) => {
                    let off = got.at.left() - (trigger.right() + px(GAP)).max(mx);
                    prop_assert!(off <= px(0.01) && off >= -px(SNAP + 0.01), "{got:?}");
                    prop_assert_eq!(got.out_of, point(0., 0.));
                }
                (_, true) => {
                    let edge = (trigger.left() - px(GAP)).min(window.width - mx);
                    prop_assert!((got.at.right() - edge).abs() < px(0.01), "{got:?}");
                    prop_assert_eq!(got.out_of, point(1., 0.));
                }
                _ => prop_assert_eq!(got, place(trigger, card, px(0.), window, px(GAP), Side::Under)),
            }
        }

        /// The law of a tooltip: inside the window, over what it names where there is room and else under the
        /// pointer's arrow, in its middle unless it is the wider one, and never on the pointer.
        #[test]
        fn a_tooltip_names_what_is_under_the_pointer(
            (w, h) in (340f32..2000., 120f32..1500.), (fx, fy) in (0f32..=1., 0f32..=1.),
            (tw, th) in (4f32..1200., 4f32..900.), (px_, py) in (0f32..=1., 0f32..=1.),
            (cw, ch) in (10f32..320., 20f32..50.),
        ) {
            let (tw, th) = (tw.min(w), th.min(h));
            let (window, trigger) = (size(px(w), px(h)), rect((w - tw) * fx, (h - th) * fy, tw, th));
            let pointer = trigger.origin + point(px(tw * px_), px(th * py));
            let card = size(px(cw), px(ch));
            let got = place(trigger, card, px(0.), window, px(GAP), Side::Over(pointer));
            let (mx, my) = margins(window);
            prop_assert!(got.at.left() >= mx && got.at.right() <= window.width - mx + px(0.01), "{got:?}");
            prop_assert!(got.at.top() >= my && got.at.bottom() <= window.height - my + px(0.01), "{got:?}");
            let tall = th > TALL;
            let top = if tall { pointer.y } else { trigger.top() };
            let up = top - px(GAP) - card.height >= my;
            prop_assert_eq!(got.out_of.y, if up { 1. } else { 0. });
            let foot = if tall { pointer.y } else { trigger.bottom() };
            if up {
                let foot = (top - px(GAP)).min(window.height - my);
                prop_assert!((got.at.bottom() - foot).abs() < px(0.01));
            } else if foot.max(pointer.y + px(ARROW)) + px(GAP) + card.height <= window.height - my {
                prop_assert!(got.at.top() >= foot && got.at.top() >= pointer.y + px(ARROW), "{got:?}");
            }
            prop_assert!(!got.at.contains(&pointer) || !up && got.at.bottom() >= window.height - my - px(1.));
            let middle = got.at.left() + card.width * got.out_of.x;
            if tw <= cw {
                prop_assert!((middle - trigger.center().x).abs() < px(0.01) || !(0.001..0.999).contains(&got.out_of.x));
            } else {
                prop_assert!(middle >= trigger.left() && middle <= trigger.right());
                prop_assert!(got.at.left() >= trigger.left().min(window.width - mx - card.width) - px(0.01));
                prop_assert!(got.at.right() <= trigger.right().max(mx + card.width) + px(0.01));
            }
        }

        /// The law of coming and going: turned round at any moment it goes on from where it is, it goes one way
        /// until the next turn, it is there 140 ms after the last one or gone after 100, and with reduced motion
        /// at once.
        #[test]
        fn it_turns_round_where_it_is(waits in prop::collection::vec(0..200u64, 1..8)) {
            let (mut now, mut motion, mut to) = (Instant::now(), Motion::default(), 0f32);
            prop_assert!(motion.at(now) == 0. && motion.rests(now));
            for wait in waits {
                let was = motion.at(now);
                to = 1. - to;
                motion.send(to, now, true);
                prop_assert!((motion.at(now) - was).abs() < 0.001, "{} after {was}", motion.at(now));
                let mut last = was;
                for _ in 0..wait {
                    now += Duration::from_millis(1);
                    let at = motion.at(now);
                    prop_assert!((0. ..=1.).contains(&at) && (at - last) * (to - 0.5) >= -0.001, "{at} {last}");
                    last = at;
                }
            }
            let end = now + if to == 1. { ENTER } else { LEAVE };
            prop_assert!(motion.rests(end) && motion.at(end) == to);
            motion.send(1. - to, now, false);
            prop_assert!(motion.rests(now) && motion.at(now) == 1. - to);
        }

        /// Its ground grows out of the point that is at what opened it, inside where it comes to stand.
        #[test]
        fn it_grows_out_of_what_opened_it(
            (w, h, level) in (0f32..2000., 0f32..2000., 0f32..=1.), (ox, oy) in (0f32..=1., 0f32..=1.),
        ) {
            let (at, out_of) = (rect(40., 30., w, h), point(ox, oy));
            let shows = grown(Stands { at, out_of }, level);
            let slack = px(0.01);
            prop_assert!(shows.left() >= at.left() - slack && shows.top() >= at.top() - slack);
            prop_assert!(shows.right() <= at.right() + slack && shows.bottom() <= at.bottom() + slack);
            let still = |b: Bounds<Pixels>| b.origin + point(b.size.width * ox, b.size.height * oy);
            prop_assert!((still(at) - still(shows)).magnitude() < 0.01);
            prop_assert_eq!(grown(Stands { at, out_of }, 1.), at);
        }
    }

    /// A page with controls and a card with controls over it, which says who has the keyboard and what was heard.
    struct Both {
        card: Shown<()>,
        focus: FocusHandle,
        controls: Vec<FocusHandle>,
        dialogs: crate::dialog::Dialogs<usize, ()>,
        heard: [usize; 8],
        keys: [usize; 8],
        drawn: usize,
    }

    impl Render for Both {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            crate::edge::new_frame();
            self.drawn += 1;
            self.card.sweep(cx);
            self.dialogs.frame(Vec::new(), ());
            cx.defer_in(window, |page, window, cx| page.dialogs.settle(window, cx));
            let control = |ix: usize, cx: &mut Context<Self>| {
                div()
                    .size(px(20.))
                    .track_focus(&self.controls[ix])
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |page, _, window, cx| {
                            page.heard[ix] += 1;
                            window.focus(&page.controls[ix].clone(), cx);
                            cx.stop_propagation();
                        }),
                    )
                    .on_key_down(cx.listener(move |page, _, _, _| page.keys[ix] += 1))
            };
            let mut four = |from: usize| div().flex().children((from..from + 4).map(|ix| control(ix, cx)));
            let (page, card) = (four(0).absolute().top(px(100.)), four(4));
            let card = self.card.drawn(cx).map(|(popup, _)| popup.hang(div(), card));
            div()
                .size_full()
                .track_focus(&self.focus)
                .child(crate::edge::watch())
                .child(self.dialogs.watch())
                .child(page)
                .children(card)
        }
    }

    /// Who has the keyboard, whether the card is up, and what each control heard so far.
    type Said = (Option<usize>, bool, [usize; 8], [usize; 8]);

    #[derive(Debug, Clone, Copy)]
    enum Does {
        Opens,
        Shuts,
        Presses(usize),
        Tab(bool),
        Types,
        Waits(u64),
    }

    fn plays(does: &[Does], still: bool) -> Vec<Said> {
        let mut app = TestAppContext::single();
        app.update(|cx| cx.set_reduce_motion(still));
        let (page, cx) = app.add_window_view(|window, cx| {
            let focus = cx.focus_handle();
            let controls = (0..8).map(|_| cx.focus_handle().tab_stop(true)).collect();
            let dialogs = crate::dialog::Dialogs::new([], focus.clone(), |_, _| false, window, cx);
            window.focus(&focus, cx);
            let card = Shown::default();
            Both { card, focus, controls, dialogs, heard: [0; 8], keys: [0; 8], drawn: 0 }
        });
        cx.update(|window, _| window.activate_window());
        crate::draws(cx, 0);
        let mut said = Vec::new();
        for does in does {
            match *does {
                Does::Opens | Does::Shuts => page.update(cx, |page, cx| {
                    match does {
                        Does::Opens => {
                            page.card.open(Popup::open(Place::At(point(px(8.), px(100.))), cx), (), cx)
                        }
                        _ => drop(page.card.shut(cx)),
                    }
                    cx.notify();
                }),
                Does::Presses(ix) => {
                    // grid: the card lies over the page's controls, a little beside them.
                    let x = if ix < 4 { 4. + 20. * ix as f32 } else { 98. };
                    cx.simulate_click(point(px(x), px(110.)), Modifiers::none())
                }
                Does::Tab(back) => cx.update(|window, cx| crate::dialog::step(back, window, cx)),
                Does::Types => cx.simulate_keystrokes("a"),
                Does::Waits(ms) => crate::draws(cx, ms),
            }
            cx.run_until_parked();
            said.push(page.update_in(cx, |page, window, _| {
                let at = page.controls.iter().position(|c| c.is_focused(window));
                let at = at.or_else(|| page.focus.is_focused(window).then_some(8));
                (at, page.card.is_up(), page.heard, page.keys)
            }));
        }
        page.update(cx, |page, cx| {
            page.card.shut(cx);
            cx.notify();
        });
        for _ in 0..8 {
            crate::draws(cx, 16);
        }
        let drawn = page.read_with(cx, |page, cx| {
            assert!(page.card.drawn(cx).is_none(), "all of it is gone");
            page.drawn
        });
        for _ in 0..4 {
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
        assert_eq!(page.read_with(cx, |page, _| page.drawn), drawn, "and no frame is drawn for it any more");
        cx.update(|_, cx| cx.quit());
        cx.run_until_parked();
        said
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 300, failure_persistence: None, ..Default::default() })]

        /// The law of what leaves: it is there for the eye alone. Whatever is opened, closed, opened again, pressed,
        /// tabbed through and typed, and whenever, who has the keyboard and what was heard is the same as with no
        /// motion at all. All of it is gone after its time, and then no frame is drawn for it.
        #[test]
        fn what_leaves_is_only_seen(does in prop::collection::vec(prop_oneof![
            4 => Just(Does::Opens), 4 => Just(Does::Shuts), 5 => (0..5usize).prop_map(Does::Presses),
            4 => any::<bool>().prop_map(Does::Tab), 3 => Just(Does::Types), 3 => (1..130u64).prop_map(Does::Waits),
        ], 1..24)) {
            let (moves, still) = (plays(&does, false), plays(&does, true));
            for (n, (moves, still)) in moves.iter().zip(&still).enumerate() {
                prop_assert_eq!(moves, still, "after {:?}", &does[..=n]);
            }
        }

        /// The law of slow frames: however slow they are, what leaves goes down by at most what a frame of 32 ms takes,
        /// and it is gone after a hundred ms of quicker ones.
        #[test]
        fn a_slow_frame_skips_nothing(frames in prop::collection::vec(1..400u64, 1..12)) {
            let (mut now, mut motion) = (Instant::now(), Motion::default());
            motion.send(1., now, false);
            motion.leaves(now, true);
            let least = |ms: u64| (1. - (ms as f32 / LEAVE.as_millis() as f32)).max(0.).powi(2);
            let mut ran = 0;
            for ms in frames {
                now += Duration::from_millis(ms);
                ran += ms.min(LONGEST.as_millis() as u64);
                prop_assert_eq!(motion.rests(now), ran >= LEAVE.as_millis() as u64);
                prop_assert!((motion.steps(now) - least(ran)).abs() < 0.001);
            }
            prop_assert!(motion.rests(now + FORGOTTEN), "not drawn any more it is gone too");
        }
    }

    /// A list under a field leaves too, with what it said last.
    #[gpui::test]
    fn a_list_under_a_field_leaves_with_what_it_said(cx: &mut TestAppContext) {
        #[derive(Default)]
        struct Field(Option<&'static str>, Kept<&'static str>, Option<FocusHandle>);
        impl Render for Field {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                crate::edge::new_frame();
                let says = self.1.shows(self.0.is_some(), || self.0);
                let list = under("list", self.0.is_some(), move || {
                    let says = *says?;
                    Some((div(), div().size(px(30.)).debug_selector(move || says.into())))
                });
                let field = div().size_full().child(div().relative().size(px(20.)).child(list));
                Picture::of("sheet", self.2.clone(), field)
            }
        }
        let (field, cx) = cx.add_window_view(|_, _| Field::default());
        let says = |cx: &mut VisualTestContext, says| {
            field.update(cx, |field, cx| {
                field.0 = says;
                cx.notify();
            });
            cx.run_until_parked();
            (cx.debug_bounds("a").is_some(), cx.debug_bounds("b").is_some())
        };
        assert_eq!(says(cx, None), (false, false));
        assert_eq!(says(cx, Some("a")), (true, false));
        assert_eq!(says(cx, Some("b")), (false, true));
        crate::draws(cx, 200);
        assert_eq!(says(cx, None), (false, true), "it is on its way out");
        crate::draws(cx, 50);
        assert_eq!(says(cx, Some("a")), (true, false), "it turned round");
        assert_eq!(says(cx, None), (true, false));
        crate::draws(cx, 100);
        crate::draws(cx, 100);
        assert_eq!(says(cx, None), (false, false));

        // What it hangs from goes, though the words that ask for it are still there.
        assert_eq!(says(cx, Some("a")), (true, false));
        crate::draws(cx, 200);
        field.update(cx, |field, cx| field.2 = Some(cx.focus_handle()));
        assert_eq!(says(cx, Some("a")), (true, false), "it is seen to go too");
        crate::draws(cx, 200);
        assert_eq!(says(cx, Some("a")), (false, false));
    }

    /// A card over a page that counts what it hears.
    #[derive(Default)]
    struct Page {
        card: Shown<()>,
        inside: usize,
        heard: usize,
        lit: usize,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            crate::edge::new_frame();
            let pressed = cx.listener(|this, _: &MouseDownEvent, _, _| this.inside += 1);
            let on = || div().id("on").size(px(60.));
            let card = self.card.drawn(cx).map(|(card, _)| {
                let on = on().on_mouse_down(MouseButton::Left, pressed);
                card.hang(div(), div().child(on))
            });
            let hears =
                |this: &mut Self, _: &MouseDownEvent, _: &mut Window, _: &mut Context<Self>| this.heard += 1;
            div()
                .id("page")
                .size_full()
                .on_mouse_down(MouseButton::Left, cx.listener(hears))
                .on_mouse_down(MouseButton::Middle, cx.listener(hears))
                .on_mouse_down(MouseButton::Right, cx.listener(hears))
                .on_click(cx.listener(|this, _, _, _| this.heard += 1))
                .on_mouse_move(cx.listener(|this, _: &gpui::MouseMoveEvent, _, _| this.lit += 1))
                .children(card)
        }
    }

    #[gpui::test]
    fn the_press_that_closes_a_card_only_closes_it(cx: &mut TestAppContext) {
        let (page, cx) = cx.add_window_view(|_, _| Page::default());
        let away = point(px(400.), px(300.));
        let press = |cx: &mut VisualTestContext, at: Point<Pixels>, button| {
            cx.simulate_mouse_down(at, button, Modifiers::none());
            cx.simulate_mouse_up(at, button, Modifiers::none());
            cx.run_until_parked();
            page.update(cx, |p, _| (p.card.is_up(), std::mem::take(&mut p.heard)))
        };
        for place in [Place::By(Spot::default()), Place::At(point(px(8.), px(8.)))] {
            for button in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
                let (_, plain) = press(cx, away, button);
                assert!(plain > 0, "the page hears {button:?}");
                page.update(cx, |p, cx| {
                    p.card.open(Popup::open(place.clone(), cx), (), cx);
                    cx.notify();
                });
                cx.run_until_parked();
                page.update(cx, |p, _| p.lit = 0);
                for at in [away, point(px(30.), px(30.))] {
                    cx.simulate_mouse_move(at, None, Modifiers::none());
                }
                assert_eq!(page.read_with(cx, |p, _| p.lit), 0, "nothing behind it lights up");
                assert_eq!(press(cx, point(px(30.), px(30.)), button), (true, 0), "a press on it is its own");
                assert_eq!(press(cx, away, button), (false, 0), "{button:?} elsewhere only closes it");
                assert_eq!(press(cx, away, button), (false, plain), "the next press is the page's");
            }
        }
    }

    /// What goes away hears nothing from the press that sent it away on.
    #[gpui::test]
    fn what_leaves_takes_no_press(cx: &mut TestAppContext) {
        let (page, cx) = cx.add_window_view(|_, _| Page::default());
        let on = point(px(30.), px(30.));
        page.update(cx, |p, cx| {
            p.card.open(Popup::open(Place::At(point(px(8.), px(8.))), cx), (), cx);
            cx.notify();
        });
        cx.run_until_parked();
        cx.executor().advance_clock(ENTER);
        cx.simulate_click(on, Modifiers::none());
        page.update(cx, |p, cx| {
            assert_eq!((std::mem::take(&mut p.inside), p.heard), (1, 0));
            p.card.shut(cx);
            cx.notify();
        });
        crate::draws(cx, 50);
        assert!(page.read_with(cx, |p, cx| p.card.drawn(cx).is_some()), "it is still seen");
        let press = MouseDownEvent { position: on, ..Default::default() };
        assert!(!cx.update(|window, _| taken(&press, window)), "a press closes nothing any more");
        cx.simulate_click(on, Modifiers::none());
        page.update(cx, |p, _| assert_eq!((p.inside, p.heard > 0), (0, true), "the press is the page's"));
        crate::draws(cx, 100);
        page.read_with(cx, |p, cx| assert!(p.card.drawn(cx).is_none()));
    }

    /// What opens on a press stands at what that press was on, and never at what an earlier one was on.
    #[gpui::test]
    fn an_earlier_press_places_nothing(cx: &mut TestAppContext) {
        struct Two(Spot);
        impl Render for Two {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let opens = opens(div().id("opens").size(px(40.)), &self.0, 0., gpui::black());
                div().size_full().child(crate::edge::watch()).child(opens)
            }
        }
        let (two, cx) = cx.add_window_view(|_, _| Two(Spot::default()));
        let spot = Place::By(two.read_with(cx, |two, _| two.0.clone()));
        let (on, away) = (point(px(20.), px(20.)), point(px(300.), px(200.)));
        cx.simulate_click(on, Modifiers::none());
        cx.simulate_click(away, Modifiers::none());
        assert!(cx.update(|window, _| pressed(window)).is(&Place::At(away)));
        cx.simulate_click(on, Modifiers::none());
        assert!(cx.update(|window, _| pressed(window)).is(&spot));
    }

    /// A card stands under what opened it, and a press on that puts it away without opening it again.
    #[gpui::test]
    fn the_press_that_shuts_it_never_reaches_the_trigger(cx: &mut TestAppContext) {
        #[derive(Default)]
        struct Opened(Shown<()>, Spot, usize);
        impl Render for Opened {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                crate::edge::new_frame();
                let card = self.0.drawn(cx).map(|(card, _)| card.hang(div(), div().size(px(100.))));
                let clicked = cx.listener(|this: &mut Self, _: &ClickEvent, window, cx| {
                    this.0.open(Popup::open(pressed(window), cx), (), cx);
                    this.2 += 1;
                    cx.notify();
                });
                let trigger = opens(div().id("trigger").size(px(40.)), &self.1, 0., gpui::black());
                div().size_full().child(crate::edge::watch()).child(trigger.on_click(clicked)).children(card)
            }
        }
        let (page, cx) = cx.add_window_view(|_, _| Opened::default());
        for (press, is) in [(1, (true, 1)), (2, (false, 1)), (3, (true, 2))] {
            cx.simulate_click(point(px(20.), px(20.)), Modifiers::none());
            cx.run_until_parked();
            page.read_with(cx, |p, _| assert_eq!((p.0.is_up(), p.2), is, "press {press}"));
            let under = page.read_with(cx, |p, _| p.0.0.as_ref().map(|(card, _)| card.card().top()));
            assert_eq!(under, Some(px(40. + GAP)));
        }
    }
}
