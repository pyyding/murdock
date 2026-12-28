//! A row or a column that is put in order by dragging. The one in the hand keeps to its axis and to its group;
//! the others move aside as it passes their middle. Nothing changes for whoever draws them until it is let go:
//! then they hear one `Move`, and of a drag that was put back nothing.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, CursorStyle, Element, ElementId, GlobalElementId, HitboxBehavior,
    InspectorElementId, IntoElement, Keystroke, LayoutId, Modifiers, MouseButton, MouseDownEvent, Pixels,
    Point, ScrollHandle, StatefulInteractiveElement, Window, point, px,
};

use crate::drag::{self, Carry, Key};
use crate::edge;

/// One thing of a list taken out and put in at another place. All others keep the order they had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Move {
    pub from: usize,
    pub to: usize,
}

impl Move {
    pub fn make<T>(self, all: &mut [T]) {
        let Move { from, to } = self;
        if from.max(to) >= all.len() {
            return;
        }
        match from < to {
            true => all[from..=to].rotate_left(1),
            false => all[to..=from].rotate_right(1),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Along {
    Across,
    Down,
}

impl Along {
    fn of(self, at: Point<Pixels>) -> f32 {
        f32::from(match self {
            Along::Across => at.x,
            Along::Down => at.y,
        })
    }

    fn by(self, far: f32) -> Point<Pixels> {
        match self {
            Along::Across => point(px(far), px(0.)),
            Along::Down => point(px(0.), px(far)),
        }
    }

    fn span(self, b: Bounds<Pixels>) -> Span {
        let len = match self {
            Along::Across => b.size.width,
            Along::Down => b.size.height,
        };
        Span { start: self.of(b.origin), len: f32::from(len) }
    }
}

/// How much of the axis a thing takes.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    start: f32,
    len: f32,
}

impl Span {
    fn end(self) -> f32 {
        self.start + self.len
    }

    fn middle(self) -> f32 {
        self.start + self.len / 2.
    }
}

/// The place the one from `from` has come to with its start at `at`: past every one whose middle its nearer
/// end has passed. It asks where they all stood when the drag began, so it turns back where it turned.
fn place(spans: &[Span], from: usize, at: f32) -> usize {
    let after = spans[from + 1..].iter().filter(|s| at + spans[from].len > s.middle()).count();
    let before = spans[..from].iter().filter(|s| at < s.middle()).count();
    from + after - before
}

/// Where each of them starts once `mv` is made. The gaps stay where they are.
fn laid(spans: &[Span], mv: Move) -> Vec<f32> {
    let mut order: Vec<usize> = (0..spans.len()).collect();
    mv.make(&mut order);
    let (mut at, mut out) = (spans[0].start, vec![0.; spans.len()]);
    for (n, i) in order.into_iter().enumerate() {
        out[i] = at;
        at += spans[i].len + spans.get(n + 1).map_or(0., |next| next.start - spans[n].end());
    }
    out
}

/// How fast a glide closes in: 100 px are done in 150 ms, 1000 in 200 and 2000 in 210.
const PULL: f32 = 56.;
/// Nearer than this, it is there.
const THERE: f32 = 0.25;

/// Something on its way to a place. It can be sent elsewhere at any moment, and goes on from where it is and as
/// fast as it was going.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Glide {
    to: f32,
    off: f32,
    speed: f32,
    pull: f32,
    since: Instant,
}

impl Glide {
    pub(crate) fn at_rest(to: f32, now: Instant) -> Self {
        Self { to, off: 0., speed: 0., pull: PULL, since: now }
    }

    /// From where it is and as fast as it goes there, by a pull of its own.
    pub(crate) fn from(at: f32, speed: f32, to: f32, pull: f32, now: Instant) -> Self {
        Self { to, off: at - to, speed, pull, since: now }
    }

    /// How far it is from its place, and how fast that changes: a spring that never swings past. Near its place
    /// and slow, it is there.
    fn now(&self, now: Instant) -> (f32, f32) {
        let t = now.saturating_duration_since(self.since).as_secs_f32();
        let pull = self.pull;
        let (slack, left) = (self.speed + pull * self.off, (-pull * t).exp());
        let (off, speed) = ((self.off + slack * t) * left, (self.speed - pull * slack * t) * left);
        if off.abs() < THERE && speed.abs() < THERE * pull { (0., 0.) } else { (off, speed) }
    }

    pub(crate) fn at(&self, now: Instant) -> f32 {
        self.to + self.now(now).0
    }

    pub(crate) fn rests(&self, now: Instant) -> bool {
        self.now(now) == (0., 0.)
    }

    pub(crate) fn send(&mut self, to: f32, now: Instant, glides: bool) {
        if !glides {
            *self = Self::at_rest(to, now);
        } else if to != self.to {
            let ((off, speed), was) = (self.now(now), self.to);
            *self = Self { to, off: was + off - to, speed, since: now, ..*self };
        }
    }
}

type Ordered = Rc<dyn Fn(Move, &mut Window, &mut App)>;
type Picked = Rc<dyn Fn(Pick, &mut Window, &mut App)>;

/// The thing that is picked, by its place, which click of a quick few did it, and what was held down with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pick {
    pub ix: usize,
    pub clicks: usize,
    pub held: Modifiers,
}

/// What picks a thing of a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picks {
    /// The press, whatever comes of it: one that is dragged is picked too, and stays so if it is put back.
    OnPress,
    /// A press that was let go before it moved. One that is dragged is not picked.
    OnClick,
}

#[derive(Clone)]
struct Inner {
    id: ElementId,
    along: Along,
    /// Where each group ends.
    ends: Vec<usize>,
    scroll: Option<ScrollHandle>,
    on: Ordered,
    picks: Option<(Picks, Picked)>,
}

/// Things drawn in order along one axis. One that is dragged never leaves its group.
#[derive(Clone)]
pub struct List(Rc<Inner>);

impl List {
    /// `groups` is how many things stand in each, and `on` hears the one move a drag makes, by their places in
    /// the whole list.
    pub fn new(
        id: impl Into<ElementId>,
        along: Along,
        groups: impl IntoIterator<Item = usize>,
        on: impl Fn(Move, &mut Window, &mut App) + 'static,
    ) -> Self {
        let ends = groups.into_iter().scan(0, |end, n| {
            *end += n;
            Some(*end)
        });
        let ends = ends.collect();
        Self(Rc::new(Inner { id: id.into(), along, ends, scroll: None, on: Rc::new(on), picks: None }))
    }

    /// It stands in what `handle` scrolls, and a drag held at an edge of that scrolls it.
    pub fn scrolls(mut self, handle: &ScrollHandle) -> Self {
        Rc::make_mut(&mut self.0).scroll = Some(handle.clone());
        self
    }

    /// `on` hears of the one that is picked, and `when` says by what.
    pub fn picks(mut self, when: Picks, on: impl Fn(Pick, &mut Window, &mut App) + 'static) -> Self {
        Rc::make_mut(&mut self.0).picks = Some((when, Rc::new(on)));
        self
    }

    fn picked(&self, by: Picks, pick: Pick, window: &mut Window, cx: &mut App) {
        if let Some((_, on)) = self.0.picks.as_ref().filter(|(when, _)| *when == by) {
            on(pick, window, cx);
        }
    }

    /// The place of the one in the hand, to be drawn as raised.
    pub fn held(&self) -> Option<usize> {
        hand(|h| h.filter(|h| h.holds() && h.list.is(self)).map(|h| h.group.start + h.from))
    }

    /// `el`, drawn as the thing at `ix`. `key` names it wherever it stands. All the things of a list are drawn,
    /// in order, and those of one group in one parent.
    pub fn item<E: StatefulInteractiveElement + IntoElement>(
        &self,
        ix: usize,
        key: impl Into<ElementId>,
        el: E,
    ) -> Item {
        let (list, clicked) = (self.clone(), self.clone());
        let el = el
            .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                list.press(ix, ev);
                let pick = Pick { ix, clicks: ev.click_count, held: ev.modifiers };
                list.picked(Picks::OnPress, pick, window, cx);
            })
            .on_click(move |ev, window, cx| {
                let pick = Pick { ix, clicks: ev.click_count(), held: ev.modifiers() };
                clicked.picked(Picks::OnClick, pick, window, cx)
            });
        Item { list: self.clone(), ix, key: key.into(), keyed: false, inner: Some(el.into_any_element()) }
    }

    fn is(&self, other: &List) -> bool {
        self.0.id == other.0.id
    }

    fn group(&self, ix: usize) -> Range<usize> {
        let n = self.0.ends.partition_point(|end| *end <= ix);
        let start = n.checked_sub(1).map_or(0, |n| self.0.ends[n]);
        start..self.0.ends.get(n).copied().unwrap_or(start)
    }

    fn press(&self, ix: usize, ev: &MouseDownEvent) {
        let (list, at) = (self.clone(), self.0.along.of(ev.position));
        let of = |d: &&Drawn| d.list.is(self) && d.ix == ix;
        let pressed = DRAWN.with_borrow(|drawn| drawn.iter().find(of).map(|d| d.key.clone()));
        let (clicks, held) = (ev.click_count, ev.modifiers);
        let taken = Rc::new(std::cell::Cell::new(false));
        let (mine, own) = (taken.clone(), self.clone());
        let moved = move |to: Point<Pixels>, window: &mut Window, cx: &mut App| {
            if !mine.replace(true) {
                Hand::take(&list, ix, By::Pointer { at, from: at }, cx);
            }
            let (to, glides) = (list.0.along.of(to), !cx.reduce_motion());
            let now = cx.background_executor().now();
            hand(|h| {
                if let Some(h) = h
                    && let By::Pointer { at, .. } = &mut h.by
                {
                    *at = to;
                    h.follow(now, glides);
                }
            });
            window.refresh();
        };
        Carry::new(WHAT, CursorStyle::ClosedHand, moved)
            .under(HitboxBehavior::BlockMouseExceptScroll)
            .or_click(move |at, window, cx| {
                // Just past it: one that scrolled away meanwhile is not what is let go of.
                let past = |b: &Bounds<Pixels>| !b.contains(&at) && b.dilate(px(drag::SHAKES)).contains(&at);
                let of = |d: &&Drawn| d.list.is(&own) && Some(&d.key) == pressed.as_ref() && past(&d.seen);
                let past = DRAWN.with_borrow(|drawn| drawn.iter().find(of).map(|d| (d.list.clone(), d.ix)));
                if let Some((list, ix)) = past {
                    list.picked(Picks::OnClick, Pick { ix, clicks, held }, window, cx);
                }
            })
            .only_while(move || !taken.get() || hand(|h| h.is_some_and(|h| h.stands())))
            .dropped(drops)
            .begin(|_, _| {
                let_go();
            });
    }
}

const WHAT: &str = "a thing of a list";

/// The one in the hand goes to its place, and whoever draws the list hears of it if that is another one.
fn drops(window: &mut Window, cx: &mut App) {
    if let Some((list, mv)) = let_go().filter(|(_, mv)| mv.from != mv.to) {
        (list.0.on)(mv, window, cx);
    }
}

/// It is in no hand any more: every one glides to where it is drawn from here on.
fn let_go() -> Option<(List, Move)> {
    hand(|h| {
        let h = h.filter(|h| h.holds())?;
        h.by = By::Nobody;
        let at = |n| h.group.start + n;
        Some((h.list.clone(), Move { from: at(h.from), to: at(h.to) }))
    })
}

/// Space takes the one the keyboard stands on.
pub(crate) fn takes(key: &Keystroke, window: &mut Window, cx: &mut App) -> bool {
    if key.key != "space" || key.modifiers.modified() {
        return false;
    }
    let on = DRAWN.with_borrow(|drawn| drawn.iter().find(|d| d.keyed).map(|d| (d.list.clone(), d.ix)));
    let Some((list, ix)) = on else { return false };
    if !Hand::take(&list, ix, By::Keys, cx) {
        return false;
    }
    hand(|h| h.into_iter().for_each(|h| h.show()));
    drag::by_keys(WHAT, keyed, |_, _| {
        let_go();
    });
    window.refresh();
    true
}

fn keyed(key: &Keystroke, window: &mut Window, cx: &mut App) -> Key {
    let (now, glides) = (cx.background_executor().now(), !cx.reduce_motion());
    let does = hand(|h| {
        let Some(h) = h.filter(|h| h.stands()) else { return Key::PutsBack };
        let (back, on) = match h.list.0.along {
            Along::Across => ("left", "right"),
            Along::Down => ("up", "down"),
        };
        let last = h.spans.len() - 1;
        h.to = match key.key.as_str() {
            "space" | "enter" => return Key::Drops,
            "escape" | "tab" => return Key::PutsBack,
            "home" => 0,
            "end" => last,
            key if key == back => h.to.saturating_sub(1),
            key if key == on => (h.to + 1).min(last),
            _ => return Key::Stays,
        };
        h.part(now, glides);
        h.show();
        Key::Stays
    });
    if does == Key::Drops {
        drops(window, cx);
    }
    does
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum By {
    /// Where the pointer is on the axis, and where it took hold.
    Pointer {
        at: f32,
        from: f32,
    },
    Keys,
    /// It was let go, and glides home.
    Nobody,
}

/// What is dragged and those it goes past, from the group's first on: where that one stands in the window is
/// `origin`, so nothing here moves when the list scrolls.
struct Hand {
    list: List,
    group: Range<usize>,
    /// Who stood where when it was taken.
    keys: Vec<ElementId>,
    spans: Vec<Span>,
    glides: Vec<Glide>,
    origin: f32,
    from: usize,
    to: usize,
    by: By,
    /// From the start of the one in the hand to where the pointer took it.
    grab: f32,
    rolled: Option<Instant>,
    frame: u64,
}

struct Drawn {
    list: List,
    ix: usize,
    key: ElementId,
    /// Where it is laid out, and how far from there it is drawn.
    span: Span,
    off: f32,
    /// What of it shows, in the window.
    seen: Bounds<Pixels>,
    keyed: bool,
}

thread_local! {
    static DRAWN: RefCell<Vec<Drawn>> = const { RefCell::new(Vec::new()) };
    static HAND: RefCell<Option<Hand>> = const { RefCell::new(None) };
    /// What is drawn over the others, until the last of them is.
    static RAISED: RefCell<Option<AnyElement>> = const { RefCell::new(None) };
}

fn hand<R>(f: impl FnOnce(Option<&mut Hand>) -> R) -> R {
    HAND.with_borrow_mut(|h| f(h.as_mut()))
}

pub(crate) fn new_frame() {
    DRAWN.with_borrow_mut(Vec::clear);
}

impl Hand {
    fn take(list: &List, ix: usize, by: By, cx: &App) -> bool {
        let (now, group) = (cx.background_executor().now(), list.group(ix));
        let taken = DRAWN.with_borrow(|drawn| {
            let of = |d: &&Drawn| d.list.is(list) && group.contains(&d.ix);
            let of: Vec<&Drawn> = drawn.iter().filter(of).collect();
            if of.is_empty() || !of.iter().map(|d| d.ix).eq(group.clone()) {
                return None;
            }
            let origin = of[0].span.start;
            let from = ix - group.start;
            let spans = of.iter().map(|d| Span { start: d.span.start - origin, ..d.span }).collect();
            let grab = match by {
                By::Pointer { from: at, .. } => at - of[from].span.start - of[from].off,
                _ => 0.,
            };
            // One taken while the last drop still glides goes on from where they all are.
            let glides = hand(|h| {
                let was = h.filter(|h| h.list.is(list));
                let glide = |d: &&Drawn| {
                    let n = was.as_ref().and_then(|h| h.keys.iter().position(|k| *k == d.key));
                    let there = Glide::at_rest(d.span.start - origin, now);
                    n.and_then(|n| was.as_ref()?.glides.get(n).copied()).unwrap_or(there)
                };
                of.iter().map(glide).collect()
            });
            let keys = of.iter().map(|d| d.key.clone()).collect();
            let frame = edge::frame();
            let list = list.clone();
            Some(Hand {
                list,
                group,
                keys,
                spans,
                glides,
                origin,
                from,
                to: from,
                by,
                grab,
                rolled: None,
                frame,
            })
        });
        let took = taken.is_some();
        HAND.set(taken);
        took
    }

    fn holds(&self) -> bool {
        self.by != By::Nobody
    }

    /// Whether the same things are still drawn in the same places.
    fn stands(&self) -> bool {
        self.holds()
            && DRAWN.with_borrow(|drawn| {
                let mut of = drawn.iter().filter(|d| d.list.is(&self.list) && self.group.contains(&d.ix));
                of.clone().map(|d| &d.key).eq(&self.keys) && of.all(|d| d.list.group(d.ix) == self.group)
            })
    }

    /// What shows of the box it scrolls in, from the group's first on.
    fn view(&self) -> Option<Span> {
        let view = self.list.0.along.span(self.list.0.scroll.as_ref()?.bounds());
        (view.len > 0.).then_some(Span { start: view.start - self.origin, ..view })
    }

    fn end(&self) -> f32 {
        self.spans[self.spans.len() - 1].end()
    }

    /// The pointer's thing goes with it, as far as the group goes and shows, and the others aside.
    fn follow(&mut self, now: Instant, glides: bool) {
        let By::Pointer { at, .. } = self.by else { return };
        let len = self.spans[self.from].len;
        let (mut first, mut last) = (0f32, self.end() - len);
        if let Some(view) = self.view()
            && view.start.max(first) <= (view.end() - len).min(last)
        {
            (first, last) = (view.start.max(first), (view.end() - len).min(last));
        }
        let at = (at - self.grab - self.origin).min(last).max(first);
        self.to = place(&self.spans, self.from, at);
        self.part(now, glides);
        self.glides[self.from] = Glide::at_rest(at, now);
    }

    /// Every one is sent to where the thing in the hand leaves it.
    fn part(&mut self, now: Instant, glides: bool) {
        let aside = laid(&self.spans, Move { from: self.from, to: self.to });
        let held = matches!(self.by, By::Pointer { .. }).then_some(self.from);
        for (n, to) in aside.into_iter().enumerate().filter(|(n, _)| Some(*n) != held) {
            self.glides[n].send(to, now, glides);
        }
    }

    /// How far from where it is laid out the thing at `ix` is drawn.
    fn draw(&mut self, ix: usize, key: &ElementId, span: Span, now: Instant, glides: bool) -> f32 {
        if ix == self.group.start {
            self.origin = span.start;
            self.follow(now, glides);
        }
        let Some(n) = self.keys.iter().position(|k| k == key) else { return 0. };
        let span = Span { start: span.start - self.origin, ..span };
        match self.holds() {
            true => self.spans[n] = span,
            false => self.glides[n].send(span.start, now, glides),
        }
        self.glides[n].at(now) - span.start
    }

    /// How fast the list scrolls under the thing held at an edge, in pixels a second: the further past, the
    /// faster, and no further than the group goes.
    fn pull(&self) -> f32 {
        let (By::Pointer { at, from }, Some(view)) = (self.by, self.view()) else { return 0. };
        let start = at - self.grab - self.origin;
        let on = start + self.spans[self.from].len - (view.end() - edge::EDGE_BAND);
        let back = view.start + edge::EDGE_BAND - start;
        match () {
            _ if at > from && on > 0. && self.end() > view.end() + THERE => rush(on),
            _ if at < from && back > 0. && view.start > THERE => -rush(back),
            _ => 0.,
        }
    }

    fn roll(&mut self, now: Instant) {
        let (pull, Some(view)) = (self.pull(), self.view()) else { return };
        let gone = now.saturating_duration_since(self.rolled.replace(now).unwrap_or(now)).min(SLOWEST);
        let left = if pull > 0. { self.end() - view.end() } else { view.start };
        self.scroll(pull.signum() * (pull.abs() * gone.as_secs_f32()).min(left));
    }

    /// Scrolls the place it has come to into view.
    fn show(&self) {
        let Some(view) = self.view() else { return };
        let start = laid(&self.spans, Move { from: self.from, to: self.to })[self.from];
        let end = start + self.spans[self.from].len;
        match () {
            _ if start < view.start => self.scroll(start - view.start),
            _ if end > view.end() => self.scroll(end - view.end()),
            _ => {}
        }
    }

    fn scroll(&self, by: f32) {
        if let Some(handle) = &self.list.0.scroll {
            handle.set_offset(handle.offset() - self.list.0.along.by(by));
        }
    }
}

/// Of a list at its edge, in pixels a second.
const CRAWL: f32 = 120.;
const RUSH: f32 = 1600.;
/// A frame that took longer scrolls no more for it.
const SLOWEST: Duration = Duration::from_millis(50);

fn rush(past: f32) -> f32 {
    CRAWL + (past / edge::EDGE_RAMP).min(1.) * (RUSH - CRAWL)
}

/// One thing of a `List`, drawn where the drag has it.
pub struct Item {
    list: List,
    ix: usize,
    key: ElementId,
    keyed: bool,
    inner: Option<AnyElement>,
}

impl Item {
    /// The keyboard stands on it: Space takes it, the arrows, Home and End move it, Space or Enter drops it,
    /// Escape or Tab puts it back.
    pub fn keyed(mut self, keyed: bool) -> Self {
        self.keyed = keyed;
        self
    }
}

impl Element for Item {
    type RequestLayoutState = ();
    /// Whether it is drawn over the others.
    type PrepaintState = bool;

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
        (self.inner.as_mut().expect("not painted yet").request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let along = self.list.0.along;
        let (span, now) = (along.span(bounds), cx.background_executor().now());
        let (glides, frame) = (!cx.reduce_motion(), edge::frame());
        let mine = |h: &Hand| h.list.is(&self.list) && h.group.contains(&self.ix);
        let end = self.list.group(self.ix).end;
        let (mut raised, mut rolls) = (false, false);
        let off = HAND.with_borrow_mut(|held| {
            // A list that was gone for a while has nothing left to glide.
            held.take_if(|h| mine(h) && !h.holds() && h.frame + 1 < frame);
            let Some(h) = held.as_mut().filter(|h| mine(h)) else { return 0. };
            h.frame = frame;
            let off = h.draw(self.ix, &self.key, span, now, glides);
            raised = h.keys[h.from] == self.key;
            // The last of those it was taken from, or of those that are left.
            if self.ix + 1 == end.min(h.group.end) {
                rolls = h.pull() != 0.;
                h.rolled = h.rolled.filter(|_| rolls);
                match h.glides.iter().all(|g| g.rests(now)) {
                    true if !h.holds() => *held = None,
                    true => {}
                    false => window.request_animation_frame(),
                }
            }
            off
        });
        if rolls {
            window.on_next_frame(|window, cx| {
                let now = cx.background_executor().now();
                hand(|h| h.into_iter().for_each(|h| h.roll(now)));
                window.refresh();
            });
        }
        DRAWN.with_borrow_mut(|drawn| {
            let (list, key) = (self.list.clone(), self.key.clone());
            let there = Bounds { origin: bounds.origin + along.by(off), size: bounds.size };
            let seen = there.intersect(&window.content_mask().bounds);
            drawn.push(Drawn { list, ix: self.ix, key, span, off, seen, keyed: self.keyed })
        });
        let inner = self.inner.as_mut().expect("not painted yet");
        window.with_element_offset(along.by(off), |window| inner.prepaint(window, cx));
        raised
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        raised: &mut bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut inner: AnyElement = self.inner.take().expect("painted once");
        match raised {
            true => RAISED.set(Some(inner)),
            false => inner.paint(window, cx),
        }
        if self.ix + 1 == self.list.group(self.ix).end
            && let Some(raised) = RAISED.take()
        {
            let mut raised: AnyElement = raised;
            raised.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draws;
    use gpui::{
        Context, FocusHandle, KeyUpEvent, Modifiers, Render, TestAppContext, VisualTestContext, div,
        prelude::*,
    };
    use proptest::prelude::*;

    fn at(along: Along, x: f32) -> Point<Pixels> {
        // Across the axis the pointer may be anywhere.
        along.by(x) + if along == Along::Across { point(px(0.), px(7.)) } else { point(px(7.), px(0.)) }
    }

    /// Things of one group, one after the other, each with the gap before it.
    fn spans(sizes: &[(f32, f32)]) -> Vec<Span> {
        let mut end = 0.;
        let spans = sizes.iter().enumerate().map(|(n, (len, gap))| {
            let start = if n == 0 { 0. } else { end + gap };
            end = start + len;
            Span { start, len: *len }
        });
        spans.collect()
    }

    fn sizes() -> impl Strategy<Value = Vec<(f32, f32)>> {
        prop::collection::vec((1f32..200., 0f32..20.), 1..9)
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..Default::default() })]

        /// The law of a move: the one thing lands where it was put, and the others keep their order.
        #[test]
        fn a_move_takes_one_thing_and_leaves_the_others_in_order(n in 1..12usize, a: prop::sample::Index, b: prop::sample::Index) {
            let mv = Move { from: a.index(n), to: b.index(n) };
            let mut all: Vec<usize> = (0..n).collect();
            mv.make(&mut all);
            prop_assert_eq!(all[mv.to], mv.from);
            all.remove(mv.to);
            prop_assert_eq!(all, (0..n).filter(|i| *i != mv.from).collect::<Vec<_>>());
        }

        /// The law of making room: one the dragged thing has passed the middle of stands aside and no other does,
        /// the farther it goes the farther its place, and nothing lies over anything or outside the group.
        #[test]
        fn those_it_has_passed_the_middle_of_stand_aside(
            sizes in sizes(), from: prop::sample::Index, way in prop::collection::vec(0f32..=1., 2),
        ) {
            let all = spans(&sizes);
            let (from, end) = (from.index(all.len()), all[all.len() - 1].end());
            let len = all[from].len;
            prop_assert_eq!(place(&all, from, all[from].start), from, "where it was taken");
            prop_assert_eq!(place(&all, from, 0.), 0);
            prop_assert_eq!(place(&all, from, end - len), all.len() - 1, "at the edge it is the last");
            let at = [way[0].min(way[1]), way[0].max(way[1])].map(|w| w * (end - len));
            let to = at.map(|at| place(&all, from, at));
            prop_assert!(to[0] <= to[1]);
            for (at, to) in at.into_iter().zip(to) {
                let aside = laid(&all, Move { from, to });
                for (n, s) in all.iter().enumerate().filter(|(n, _)| *n != from) {
                    let passed = if n > from { at + len > s.middle() } else { at < s.middle() };
                    prop_assert_eq!(passed, if n > from { n <= to } else { n >= to });
                    prop_assert!(passed || aside[n] == s.start || (aside[n] - s.start).abs() < 0.01);
                    prop_assert!(!passed || (aside[n] - s.start) * (from as f32 - n as f32) > 0.);
                }
                let mut laid: Vec<Span> =
                    aside.iter().zip(&all).map(|(start, s)| Span { start: *start, len: s.len }).collect();
                laid.sort_by(|a, b| a.start.total_cmp(&b.start));
                prop_assert_eq!(laid[0].start, 0.);
                prop_assert!((laid[laid.len() - 1].end() - end).abs() < 0.1);
                prop_assert!(laid.windows(2).all(|w| w[0].end() <= w[1].start + 0.1));
            }
        }

        /// The law of a glide: turned round at any moment it goes on from where it is, it never swings past where
        /// it is sent, and 200 ms after the last turn it is there, if that is no more than 1000 px away.
        #[test]
        fn a_glide_turns_round_where_it_is_and_never_swings_past(
            (home, aside) in (-500f32..500., prop_oneof![9 => -1000f32..1000., 1 => -1f32..1.])
                .prop_map(|(home, by)| (home, home + by)), turns in prop::collection::vec(0..250u64, 1..6),
        ) {
            let mut now = Instant::now();
            let mut glide = Glide::at_rest(home, now);
            let inside = |at: f32| at >= home.min(aside) - 0.01 && at <= home.max(aside) + 0.01;
            let mut to = home;
            for wait in turns {
                let was = glide.at(now);
                to = if to == home { aside } else { home };
                glide.send(to, now, true);
                prop_assert!((glide.at(now) - was).abs() <= THERE + 0.01, "{} after {was}", glide.at(now));
                for _ in 0..wait {
                    now += Duration::from_millis(1);
                    prop_assert!(inside(glide.at(now)));
                }
            }
            now += Duration::from_millis(200);
            prop_assert!(glide.rests(now) && glide.at(now) == to);
            glide.send(home, now, false);
            prop_assert_eq!(glide.at(now), home, "with reduced motion it is there at once");
        }
    }

    /// A list in a box that scrolls, with a heading before each group.
    struct Page {
        along: Along,
        /// Each thing's name and length, group by group.
        groups: Vec<Vec<(usize, f32)>>,
        view: f32,
        scroll: ScrollHandle,
        heard: Vec<Move>,
        when: Picks,
        picked: Vec<usize>,
        keyed: Option<usize>,
        shown: bool,
        focus: FocusHandle,
        _watch: gpui::Subscription,
    }

    const HEADING: f32 = 30.;
    /// gpui draws on whole pixels, and two of them are one of ours.
    const SNAPS: f32 = 0.26;

    impl Page {
        fn names(&self) -> Vec<usize> {
            self.groups.iter().flatten().map(|(name, _)| *name).collect()
        }

        fn list(&self, cx: &mut Context<Self>) -> List {
            let me = cx.entity();
            let names = self.names();
            let picks = me.clone();
            let picked = move |Pick { ix, clicks, .. }: Pick, _: &mut Window, cx: &mut App| {
                assert_eq!(clicks, 1, "each press here is the first");
                picks.update(cx, |p, _| p.picked.push(names[ix]))
            };
            List::new("things", self.along, self.groups.iter().map(Vec::len), move |mv, _, cx| {
                me.update(cx, |p, _| {
                    p.heard.push(mv);
                    let mut all: Vec<_> = p.groups.iter().flatten().copied().collect();
                    mv.make(&mut all);
                    let mut all = all.into_iter();
                    for group in &mut p.groups {
                        group.iter_mut().for_each(|thing| *thing = all.next().expect("as many"));
                    }
                })
            })
            .scrolls(&self.scroll)
            .picks(self.when, picked)
        }
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            edge::new_frame();
            let (along, list) = (self.along, self.list(cx));
            let sized = |len: f32| match along {
                Along::Across => div().h(px(20.)).w(px(len)).flex_none(),
                Along::Down => div().w(px(20.)).h(px(len)).flex_none(),
            };
            // scrolls: a list of the tests.
            let rows = div().id("rows").flex().overflow_scroll().track_scroll(&self.scroll);
            let mut rows = match along {
                Along::Across => rows.w(px(self.view)).h(px(20.)),
                Along::Down => rows.flex_col().h(px(self.view)).w(px(20.)),
            };
            let mut ix = 0;
            for group in &self.groups {
                rows = rows.child(sized(HEADING));
                for (name, len) in group {
                    let (name, keyed) = (*name, self.keyed == Some(*name));
                    let el = sized(*len).id(name).debug_selector(move || format!("thing-{name}"));
                    rows = rows.child(list.item(ix, name, el).keyed(keyed));
                    ix += 1;
                }
            }
            let shield = drag::shield(9);
            div()
                .size_full()
                .track_focus(&self.focus)
                .capture_key_up(|ev, _, _| drag::key_up(ev))
                .child(edge::watch())
                .children(shield)
                .children(self.shown.then_some(rows))
        }
    }

    fn open<'a>(
        app: &'a mut TestAppContext,
        along: Along,
        groups: &[Vec<f32>],
        view: f32,
        when: Picks,
    ) -> (gpui::Entity<Page>, &'a mut VisualTestContext) {
        HAND.set(None);
        drag::forget();
        let mut name = 0..;
        let mut named = |len: &f32| (name.next().expect("endless"), *len);
        let groups = groups.iter().map(|g| g.iter().map(&mut named).collect()).collect();
        let (page, cx) = app.add_window_view(|window, cx| Page {
            along,
            groups,
            view,
            scroll: ScrollHandle::new(),
            heard: Vec::new(),
            when,
            picked: Vec::new(),
            keyed: None,
            shown: true,
            focus: cx.focus_handle(),
            _watch: drag::watch(window, cx),
        });
        let focus = page.read_with(cx, |p, _| p.focus.clone());
        cx.update(|window, cx| {
            window.activate_window();
            window.focus(&focus, cx);
        });
        cx.run_until_parked();
        draws(cx, 0);
        (page, cx)
    }

    fn drawn(cx: &mut VisualTestContext, along: Along, name: usize) -> Span {
        let name: &'static str = Box::leak(format!("thing-{name}").into_boxed_str());
        along.span(cx.debug_bounds(name).expect("it is drawn"))
    }

    fn all_drawn(cx: &mut VisualTestContext, along: Along, names: &[usize]) -> Vec<Span> {
        names.iter().map(|n| drawn(cx, along, *n)).collect()
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum End {
        Drop,
        Escape,
        Lost,
        Away,
        Gone,
        /// Another thing comes to the end of its group while it is held, and just after it was let go.
        Joined,
        Follows,
    }

    #[derive(Debug, Clone)]
    struct Go {
        thing: prop::sample::Index,
        grab: f32,
        /// Where the pointer goes, and how long until the next frame, if one is drawn before it goes on.
        moves: Vec<(To, Option<u64>)>,
        end: End,
    }

    #[derive(Debug, Clone, Copy)]
    enum To {
        At(f32),
        /// So far from the press, less than a drag is.
        Shakes(f32),
    }

    fn go() -> impl Strategy<Value = Go> {
        let shakes = || (-0.99f32..0.99).prop_map(|by| To::Shakes(by * drag::SHAKES));
        let wait = || prop::option::weighted(0.8, 0..250u64);
        let to = prop_oneof![8 => (-100f32..1500.).prop_map(To::At), 1 => shakes()];
        // One that only shakes is a click, also where that takes it past the edge it was pressed at.
        let moves = prop_oneof![
            3 => prop::collection::vec((to, wait()), 0..6),
            1 => prop::collection::vec((shakes(), wait()), 1..3),
        ];
        let grab = prop_oneof![2 => 0.05f32..0.95, 1 => Just(0.05), 1 => Just(0.95)];
        let end = prop_oneof![
            5 => Just(End::Drop), 1 => Just(End::Escape), 1 => Just(End::Lost), 1 => Just(End::Away),
            1 => Just(End::Gone), 1 => Just(End::Joined), 1 => Just(End::Follows),
        ];
        let thing = any::<prop::sample::Index>();
        (thing, grab, moves, end).prop_map(|(thing, grab, moves, end)| Go { thing, grab, moves, end })
    }

    /// One drag, held against what the rules say of it.
    fn does(page: &gpui::Entity<Page>, cx: &mut VisualTestContext, go: &Go) {
        let (along, groups) = page.read_with(cx, |p, _| (p.along, p.groups.clone()));
        let names = page.read_with(cx, |p, _| p.names());
        let new = names.iter().max().map_or(0, |n| n + 1);
        let (heard, picked) = page.read_with(cx, |p, _| (p.heard.len(), p.picked.len()));
        let rest = all_drawn(cx, along, &names);
        let from = go.thing.index(names.len());
        let group = groups.iter().scan(0, |end, g| {
            *end += g.len();
            Some(*end - g.len()..*end)
        });
        let (nth, group) = group.enumerate().find(|(_, g)| g.contains(&from)).expect("in one of them");
        let joins = |cx: &mut VisualTestContext| {
            page.update(cx, |p, cx| {
                p.groups[nth].push((new, 30.));
                cx.notify();
            });
            draws(cx, 16);
        };
        let (first, last) = (rest[group.start].start, rest[group.end - 1].end());
        let press = rest[from].start + go.grab * rest[from].len;
        let (start, left) = (at(along, press), MouseButton::Left);
        cx.simulate_mouse_move(start, None, Modifiers::none());
        cx.simulate_mouse_down(start, left, Modifiers::none());
        let (mut moved, mut to, mut pointer) = (false, from, start);
        for (x, wait) in &go.moves {
            pointer = match *x {
                To::At(x) => at(along, x),
                To::Shakes(by) => start + along.by(by),
            };
            cx.simulate_mouse_move(pointer, left, Modifiers::none());
            moved |= (pointer - start).magnitude() >= drag::SHAKES as f64;
            if moved {
                let at = rest[from].start + along.of(pointer) - press;
                let at = at.min(last - rest[from].len).max(first);
                // The rule itself, in the window's own pixels.
                let len = rest[from].len;
                let on = (from + 1..group.end).filter(|n| at + len > rest[*n].middle()).count();
                let back = (group.start..from).filter(|n| at < rest[*n].middle()).count();
                to = from + on - back;
                if let Some(wait) = wait {
                    draws(cx, *wait);
                    let held = drawn(cx, along, names[from]);
                    assert!((held.start - at).abs() <= SNAPS, "it goes with the pointer: {held:?}, not {at}");
                    for n in (0..names.len()).filter(|n| !group.contains(n)) {
                        assert_eq!(drawn(cx, along, names[n]), rest[n], "another group stands still");
                    }
                }
            }
            assert_eq!(page.read_with(cx, |p, _| (p.heard.len(), p.names())), (heard, names.clone()));
        }
        match go.end {
            End::Escape => cx.simulate_keystrokes("escape"),
            End::Away => cx.deactivate_window(),
            End::Gone => {
                page.update(cx, |p, cx| {
                    p.shown = false;
                    cx.notify();
                });
                cx.run_until_parked();
            }
            End::Joined => joins(cx),
            End::Drop | End::Lost | End::Follows => {}
        }
        match go.end {
            End::Lost => cx.simulate_mouse_move(pointer, None, Modifiers::none()),
            _ => cx.simulate_mouse_up(pointer, left, Modifiers::none()),
        }
        cx.run_until_parked();
        if go.end == End::Follows {
            joins(cx);
        }
        cx.update(|window, _| window.activate_window());
        page.update(cx, |p, cx| {
            p.shown = true;
            cx.notify();
        });
        cx.run_until_parked();
        let drops = matches!(go.end, End::Drop | End::Follows);
        let (dropped, mut want) = (moved && drops, names.clone());
        let mv = Move { from, to: if dropped { to } else { from } };
        mv.make(&mut want);
        if matches!(go.end, End::Joined | End::Follows) {
            want.insert(group.end, new);
        }
        let groups = page.read_with(cx, |p, _| p.groups.clone());
        page.read_with(cx, |p, _| {
            let said: Vec<Move> = p.heard[heard..].to_vec();
            assert_eq!(said, if mv.from == mv.to { vec![] } else { vec![mv] }, "written once, or not at all");
            assert_eq!(p.names(), want);
            if p.when == Picks::OnPress {
                assert_eq!(p.picked[picked..], [names[from]], "the press picks it, whatever comes after");
            } else if moved || matches!(go.end, End::Lost | End::Gone | End::Away) {
                assert_eq!(p.picked.len(), picked, "what moved is no click");
            } else if drops {
                assert_eq!(p.picked[picked..], [names[from]], "what did not is one");
            }
        });
        (0..3).for_each(|_| draws(cx, 250));
        assert!(HAND.with_borrow(Option::is_none), "and all of it is over");
        let after = all_drawn(cx, along, &want);
        let lens: Vec<f32> = after.iter().map(|s| s.len).collect();
        let of = |name: usize| groups.iter().flatten().find(|(n, _)| *n == name).expect("one of them").1;
        assert_eq!(lens, want.iter().map(|n| of(*n)).collect::<Vec<_>>());
        assert!(after.windows(2).all(|w| w[0].end() <= w[1].start + 0.01), "in place: {after:?}");
    }

    #[gpui::test]
    fn one_that_scrolled_away_from_under_a_press_is_not_picked(app: &mut TestAppContext) {
        let (page, cx) = open(app, Along::Down, &[vec![30.; 20]], 200., Picks::OnClick);
        let press = at(Along::Down, drawn(cx, Along::Down, 1).middle());
        cx.simulate_mouse_down(press, MouseButton::Left, Modifiers::none());
        page.update(cx, |p, cx| {
            p.scroll.set_offset(point(px(0.), px(-90.)));
            cx.notify();
        });
        draws(cx, 16);
        cx.simulate_mouse_up(press, MouseButton::Left, Modifiers::none());
        assert_eq!(page.read_with(cx, |p, _| p.picked.clone()), Vec::<usize>::new());
    }

    fn groups(longest: u32) -> impl Strategy<Value = Vec<Vec<f32>>> {
        prop::collection::vec(prop::collection::vec((5..longest).prop_map(|n| n as f32), 1..6), 1..4)
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..Default::default() })]

        /// The law of putting in order: whatever the pointer does, what is written on release is one move inside
        /// one group, the one that was shown, and of a drag that was put back nothing is. A press picks at once or,
        /// in a list that asks for clicks, only if it never moved.
        #[test]
        fn a_drag_is_one_move_inside_its_group_or_nothing(
            groups in groups(60), across: bool, press: bool, gone in prop::collection::vec(go(), 1..4),
        ) {
            let mut app = TestAppContext::single();
            let along = if across { Along::Across } else { Along::Down };
            let (page, cx) = open(&mut app, along, &groups, 1000., if press { Picks::OnPress } else { Picks::OnClick });
            gone.iter().for_each(|go| does(&page, cx, go));
            cx.update(|_, cx| cx.quit());
            cx.run_until_parked();
        }

        /// The law of the edges: held past an edge of a list that shows a part, it comes to that end of its group
        /// and is seen all the while, and the list scrolls no further than that.
        #[test]
        fn held_at_an_edge_it_comes_to_the_end_of_its_group(
            groups in groups(180), across: bool, thing: prop::sample::Index, past in 1f32..300., on: bool,
        ) {
            let mut app = TestAppContext::single();
            let along = if across { Along::Across } else { Along::Down };
            let view = 200.;
            let (page, cx) = open(&mut app, along, &groups, view, Picks::OnPress);
            let names = page.read_with(cx, |p, _| p.names());
            let ix = thing.index(names.len());
            // Where somebody scrolled to see it.
            let was = drawn(cx, along, names[ix]);
            page.update(cx, |p, cx| {
                p.scroll.set_offset(along.by(-(was.middle() - view / 2.).max(0.)));
                cx.notify();
            });
            draws(cx, 16);
            let was = drawn(cx, along, names[ix]);
            let press = was.middle();
            cx.simulate_mouse_down(at(along, press), MouseButton::Left, Modifiers::none());
            let to = if on { view + past } else { -past };
            cx.simulate_mouse_move(at(along, to), MouseButton::Left, Modifiers::none());
            for _ in 0..400 {
                draws(cx, 16);
                let now = drawn(cx, along, names[ix]);
                prop_assert!(now.start < view && now.end() > 0., "{now:?} is out of sight");
            }
            let seen = drawn(cx, along, names[ix]);
            cx.simulate_mouse_up(at(along, to), MouseButton::Left, Modifiers::none());
            let group = page.read_with(cx, |p, _| p.list_group(ix));
            let names = page.read_with(cx, |p, _| p.names());
            prop_assert_eq!(names[if on { group.end - 1 } else { group.start }], ix);
            (0..3).for_each(|_| draws(cx, 250));
            let there = drawn(cx, along, ix);
            prop_assert!((there.start - seen.start).abs() < 0.5, "it lands where it was held: {there:?} {seen:?}");
            cx.update(|_, cx| cx.quit());
            cx.run_until_parked();
        }

        /// The law of the keys: they move what they hold as the same steps would on paper, inside its group, and
        /// Escape, Tab and the pointer put it back.
        #[test]
        fn the_keys_move_it_inside_its_group(
            groups in groups(180), across: bool, thing: prop::sample::Index,
            keys in prop::collection::vec(0..5usize, 0..9), end in 0..5usize, held in 0..4usize,
        ) {
            let mut app = TestAppContext::single();
            let along = if across { Along::Across } else { Along::Down };
            let (page, cx) = open(&mut app, along, &groups, 200., Picks::OnClick);
            let names = page.read_with(cx, |p, _| p.names());
            let ix = thing.index(names.len());
            let group = page.read_with(cx, |p, _| p.list_group(ix));
            page.update(cx, |p, cx| {
                p.keyed = Some(ix);
                cx.notify();
            });
            cx.run_until_parked();
            // Held a while, it repeats, and only some desktops say so.
            let space = |cx: &mut VisualTestContext| {
                (0..=held).for_each(|_| cx.simulate_keystrokes("space"));
                cx.simulate_event(KeyUpEvent { keystroke: Keystroke::parse("space").expect("a key") });
            };
            space(cx);
            let (back, on) = if across { ("left", "right") } else { ("up", "down") };
            let mut to = ix;
            for key in keys {
                cx.simulate_keystrokes([back, on, "home", "end", "x"][key]);
                to = match key {
                    0 => to.max(group.start + 1) - 1,
                    1 => (to + 1).min(group.end - 1),
                    2 => group.start,
                    3 => group.end - 1,
                    _ => to,
                };
                draws(cx, 16);
                prop_assert_eq!(&page.read_with(cx, |p, _| p.names()), &names, "nothing is written yet");
            }
            draws(cx, 300);
            let seen = drawn(cx, along, ix);
            prop_assert!(seen.start < 200. && seen.end() > 0., "it is in view: {seen:?}");
            match end {
                0 => space(cx),
                1 => cx.simulate_keystrokes("enter"),
                2 | 3 => cx.simulate_keystrokes(["escape", "tab"][end - 2]),
                _ => cx.simulate_click(at(along, 5.), Modifiers::none()),
            }
            prop_assert!(!drag::held(), "nothing is held any more");
            let mut want = names.clone();
            Move { from: ix, to: if end < 2 { to } else { ix } }.make(&mut want);
            prop_assert_eq!(page.read_with(cx, |p, _| p.names()), want);
            let picked = page.read_with(cx, |p, _| p.picked.len());
            prop_assert!(picked == 0 || end == 4, "no key picks");
            cx.update(|_, cx| cx.quit());
            cx.run_until_parked();
        }
    }

    impl Page {
        fn list_group(&self, ix: usize) -> Range<usize> {
            let mut start = 0;
            for group in &self.groups {
                if ix < start + group.len() {
                    return start..start + group.len();
                }
                start += group.len();
            }
            start..start
        }
    }
}
