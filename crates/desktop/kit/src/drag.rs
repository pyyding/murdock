//! A drag lasts from the press to the release, and Escape stops it: the pointer lets go over nothing, what
//! the drag changed is put back, and nothing hears the rest of the press. So does a window that loses the
//! keyboard, and for what is carried a release nobody heard. A drag begins here, with how to put it back, and
//! what it passes over asks here whether it goes on, so none does past an Escape. What gpui carries itself
//! (`drop::picks_up`) and a press on anything else that has moved are let go the same way.

use gpui::{
    App, Bounds, Context, CursorStyle, HitboxBehavior, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, Subscription,
    Window, canvas, deferred, point, prelude::*, px,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// A press that has moved less than this only shook: it is still a click, and from here on never one.
pub const SHAKES: f32 = 3.;

type Ends = Box<dyn FnOnce(&mut Window, &mut App)>;
type Moved = Rc<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;
type Keys = Rc<dyn Fn(&Keystroke, &mut Window, &mut App) -> Key>;

struct Held {
    what: &'static str,
    back: Ends,
    by: By,
}

enum By {
    /// What is under the pointer asks whether the drag goes on.
    Asking,
    Pointer(Carry),
    Keys(Keys),
}

/// What a key does to a thing the keyboard holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Stays,
    Drops,
    PutsBack,
}

/// What follows the pointer wherever it is, as an edge does, until it is dropped or put back.
pub struct Carry {
    what: &'static str,
    cursor: CursorStyle,
    under: HitboxBehavior,
    clicks: Option<Moved>,
    there: Option<Box<dyn Fn() -> bool>>,
    moved: Moved,
    dropped: Ends,
}

impl Carry {
    pub fn new(
        what: &'static str,
        cursor: CursorStyle,
        moved: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            what,
            cursor,
            under: HitboxBehavior::Normal,
            clicks: None,
            there: None,
            moved: Rc::new(moved),
            dropped: Box::new(|_, _| ()),
        }
    }

    /// What lies under the pointer meanwhile hears this much of it.
    pub fn under(mut self, under: HitboxBehavior) -> Self {
        self.under = under;
        self
    }

    /// The same press is a click, until it has moved. gpui hears one only where it is let go over what was pressed, so
    /// `released` hears where it was: a hand that shook may be just past the edge.
    pub fn or_click(mut self, released: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static) -> Self {
        self.clicks = Some(Rc::new(released));
        self
    }

    /// Once this is no longer so, it is put back.
    pub fn only_while(mut self, there: impl Fn() -> bool + 'static) -> Self {
        self.there = Some(Box::new(there));
        self
    }

    pub fn dropped(mut self, dropped: impl FnOnce(&mut Window, &mut App) + 'static) -> Self {
        self.dropped = Box::new(dropped);
        self
    }

    /// It is in the hand with this press; `back` puts back what it changed.
    pub fn begin(self, back: impl FnOnce(&mut Window, &mut App) + 'static) {
        press(|p| p.held = Some(Held { what: self.what, back: Box::new(back), by: By::Pointer(self) }));
    }

    /// Whether it is more than a press yet.
    fn goes(&self, moved: bool) -> bool {
        moved || self.clicks.is_none()
    }

    fn is_there(&self) -> bool {
        self.there.as_ref().is_none_or(|there| there())
    }
}

#[derive(Default)]
struct Press {
    down: bool,
    from: Point<Pixels>,
    moved: bool,
    /// Escape let go of it, and the button is still down.
    over: bool,
    /// It is being let go of by Escape: what was pressed hears a release, and the drag is put back after it.
    letting: bool,
    /// The key that was stopped here.
    key: Option<String>,
    held: Option<Held>,
}

impl Press {
    fn carries(&self) -> Option<&Carry> {
        match &self.held.as_ref()?.by {
            By::Pointer(carry) => Some(carry),
            _ => None,
        }
    }

    fn keys(&self) -> Option<Keys> {
        match &self.held.as_ref()?.by {
            By::Keys(keys) => Some(keys.clone()),
            _ => None,
        }
    }
}

thread_local! {
    static PRESS: RefCell<Press> = RefCell::default();
    /// A Space that was ours is still down: it repeats, and not every desktop marks a repeat.
    static SPACE: Cell<bool> = const { Cell::new(false) };
    /// The key that went down last and was not let go, and whether a menu took it, which then has its repeats.
    static DOWN: RefCell<Option<(String, bool)>> = const { RefCell::new(None) };
}

/// A case that failed leaves nothing for the next.
#[cfg(test)]
pub(crate) fn forget() {
    PRESS.take();
    SPACE.set(false);
    DOWN.take();
}

fn press<R>(f: impl FnOnce(&mut Press) -> R) -> R {
    PRESS.with_borrow_mut(f)
}

/// The drag of `what` begins with this press. What is under the pointer asks `over` whether it goes on, and
/// hears the release; `back` puts back what the drag changed.
pub fn start(what: &'static str, back: impl FnOnce(&mut Window, &mut App) + 'static) {
    press(|p| p.held = Some(Held { what, back: Box::new(back), by: By::Asking }));
}

/// The keyboard takes `what`, and every key is its own until one drops it or puts it back.
pub fn by_keys(
    what: &'static str,
    keys: impl Fn(&Keystroke, &mut Window, &mut App) -> Key + 'static,
    back: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    press(|p| p.held = Some(Held { what, back: Box::new(back), by: By::Keys(Rc::new(keys)) }));
}

pub fn holds(what: &str) -> bool {
    press(|p| p.held.as_ref().is_some_and(|h| h.what == what))
}

/// Whether the press has been taken hold of.
pub fn held() -> bool {
    press(|p| p.held.is_some())
}

/// Whether the pointer moves with `what` in the hand.
pub fn over(what: &str, ev: &MouseMoveEvent) -> bool {
    ev.pressed_button == Some(MouseButton::Left) && holds(what)
}

/// Whether the release being heard is Escape's, and not the hand's.
pub(crate) fn lets_go() -> bool {
    press(|p| p.letting)
}

pub fn hovers(ev: &MouseMoveEvent) -> bool {
    ev.pressed_button.is_none()
}

/// For the window's root, as `capture_key_up`: gpui tells only what is around the keyboard that a key was let go.
pub fn key_up(ev: &KeyUpEvent) {
    if ev.keystroke.key == "space" {
        SPACE.set(false);
    }
    DOWN.with_borrow_mut(|down| down.take_if(|(down, _)| *down == ev.keystroke.key));
}

/// The window's half, for `edge::watch`: it hears the pointer before anything else.
pub fn listen(window: &mut Window) {
    window.on_mouse_event(|ev: &MouseDownEvent, phase, window, cx| {
        if !phase.capture() {
            return;
        }
        let left = ev.button == MouseButton::Left;
        // What the keyboard holds ends with any press, and what the pointer carried with a new one.
        put_back(window, cx, |by| match by {
            By::Keys(_) => true,
            By::Pointer(_) => left,
            By::Asking => false,
        });
        if left {
            press(|p| *p = Press { down: true, from: ev.position, ..Press::default() });
        }
    });
    window.on_mouse_event(|ev: &MouseMoveEvent, phase, window, cx| {
        if !phase.capture() {
            return;
        }
        if ev.pressed_button != Some(MouseButton::Left) {
            return unheard(window, cx);
        }
        if press(|p| p.over) {
            return cx.stop_propagation();
        }
        let shook = press(|p| {
            p.moved |= !p.down || (ev.position - p.from).magnitude() >= SHAKES as f64;
            !p.moved && p.held.is_none()
        });
        if shook {
            return cx.stop_propagation();
        }
        if press(|p| p.carries().is_some_and(|c| !c.is_there())) {
            return put_back(window, cx, |_| true);
        }
        let moved = press(|p| p.carries().filter(|c| c.goes(p.moved)).map(|c| c.moved.clone()));
        if let Some(moved) = moved {
            moved(ev.position, window, cx);
        }
    });
    window.on_mouse_event(|ev: &MouseUpEvent, phase, window, cx| {
        if !phase.capture() || ev.button != MouseButton::Left {
            return;
        }
        if press(|p| std::mem::take(&mut p.over)) {
            return cx.stop_propagation();
        }
        let (held, moved) = press(|p| {
            p.down = false;
            (p.held.take(), p.moved)
        });
        let Some(Held { back, by: By::Pointer(carry), .. }) = held else { return };
        if let Some(released) = carry.clicks.as_ref().filter(|_| !moved) {
            return released(ev.position, window, cx);
        }
        match carry.is_there() {
            true => (carry.dropped)(window, cx),
            false => back(window, cx),
        }
        window.refresh();
        if carry.clicks.is_some() {
            cx.stop_propagation();
            window.defer(cx, let_go_nowhere);
        }
    });
}

/// The pointer moves without the button: it was let go where nobody told us, in another window or after a lost
/// grab. What was carried goes back; what asks `over` stays as it is.
fn unheard(window: &mut Window, cx: &mut App) {
    let was_down = press(|p| {
        p.over = false;
        std::mem::take(&mut p.down)
    });
    if !was_down {
        return;
    }
    match cx.has_active_drag() {
        true => {
            cx.stop_active_drag(window);
            put_back(window, cx, |_| true);
        }
        false => put_back(window, cx, |by| matches!(by, By::Pointer(_))),
    }
    press(|p| p.held = None);
    window.defer(cx, let_go_nowhere);
}

fn put_back(window: &mut Window, cx: &mut App, which: impl Fn(&By) -> bool) {
    if let Some(held) = press(|p| p.held.take_if(|h| which(&h.by))) {
        (held.back)(window, cx);
        window.refresh();
    }
}

/// What was pressed hears a release that is over nothing.
pub(crate) fn let_go_nowhere(window: &mut Window, cx: &mut App) {
    let nowhere = MouseUpEvent {
        button: MouseButton::Left,
        position: point(px(-1.), px(-1.)),
        modifiers: Modifiers::default(),
        click_count: 1,
    };
    window.dispatch_event(PlatformInput::MouseUp(nowhere), cx);
}

/// What is carried has the pointer over the whole window.
pub fn shield(priority: usize) -> Option<impl IntoElement> {
    let (cursor, under) = press(|p| p.carries().filter(|c| c.goes(p.moved)).map(|c| (c.cursor, c.under)))?;
    let all = move |_: Bounds<Pixels>, window: &mut Window, _: &mut App| {
        window.insert_hitbox(Bounds::new(Point::default(), window.viewport_size()), under)
    };
    let shield = canvas(all, move |_, all, window, _| window.set_cursor_style(cursor, &all));
    Some(deferred(shield).with_priority(priority))
}

/// Hears Escape, the keys of what the keyboard holds, and the window that loses the keyboard.
pub fn watch<T: 'static>(window: &mut Window, cx: &mut Context<T>) -> Subscription {
    let mine = window.window_handle();
    crate::control::keyed(false);
    let keys = cx.intercept_keystrokes(move |ev, window, cx| {
        if window.window_handle() == mine {
            // Ctrl let go after a click comes as a key of its own.
            if !ev.keystroke.is_modifier_key() {
                crate::control::keyed(true);
            }
            heard(&ev.keystroke, window, cx);
        }
    });
    let gone = cx.observe_window_activation(window, |_, window, cx| {
        // `T` is being updated, and it may be what puts the drag back.
        window.defer(cx, |window, cx| {
            if !window.is_window_active() {
                left(window, cx);
            }
        });
    });
    Subscription::join(keys, gone)
}

/// The window lost the keyboard.
fn left(window: &mut Window, cx: &mut App) {
    SPACE.set(false);
    DOWN.take();
    crate::control::left();
    put_back(window, cx, |by| matches!(by, By::Keys(_)));
    let gpuis = cx.has_active_drag();
    if press(|p| p.down && (p.carries().is_some() || gpuis)) {
        let_go(window, cx);
    }
}

fn heard(key: &Keystroke, window: &mut Window, cx: &mut App) {
    crate::hover::typed(window, cx);
    let space = key.key == "space";
    // macOS never says that a key was let go while ⌘ was down.
    let told = !key.modifiers.platform;
    let last = DOWN.replace(told.then(|| (key.key.clone(), false))).filter(|(last, _)| *last == key.key);
    if space && SPACE.get() {
        return stop(key, cx);
    }
    // Another key ends its repeats.
    SPACE.set(false);
    if let Some(keys) = press(|p| p.keys()) {
        stop(key, cx);
        SPACE.set(space);
        match keys(key, window, cx) {
            Key::Stays => {}
            Key::Drops => press(|p| p.held = None),
            Key::PutsBack => put_back(window, cx, |_| true),
        }
        return window.refresh();
    }
    let again = last.is_some();
    if !held() && crate::menu::heard(key, again, window, cx) || last.is_some_and(|(_, menus)| menus) {
        DOWN.set(told.then(|| (key.key.clone(), true)));
        return stop(key, cx);
    }
    if !held() && crate::control::heard(key, again, window, cx) {
        return stop(key, cx);
    }
    if !press(|p| p.down) && crate::order::takes(key, window, cx) {
        SPACE.set(true);
        return stop(key, cx);
    }
    if key.key != "escape" {
        return;
    }
    let gpuis = cx.has_active_drag();
    let (goes_on, over) = press(|p| (p.down && (p.moved || p.held.is_some() || gpuis), p.over));
    if !goes_on && !over {
        return;
    }
    stop(key, cx);
    if !over {
        press(|p| p.over = true);
        window.defer(cx, let_go);
    }
}

fn stop(key: &Keystroke, cx: &mut App) {
    press(|p| p.key = Some(key.key.clone()));
    cx.stop_propagation();
}

/// For the first key listener of the window: gpui still tells that one of a key stopped above.
pub fn stopped(ev: &KeyDownEvent) -> bool {
    press(|p| p.key.take()).is_some_and(|key| key == ev.keystroke.key)
}

fn let_go(window: &mut Window, cx: &mut App) {
    let held = press(|p| {
        (p.over, p.down, p.letting) = (false, false, true);
        p.held.take()
    });
    cx.stop_active_drag(window);
    let_go_nowhere(window, cx);
    press(|p| (p.over, p.letting) = (true, false));
    if let Some(held) = held {
        (held.back)(window, cx);
    }
    window.refresh();
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Entity, Render, TestAppContext, VisualTestContext, div};
    use proptest::prelude::*;

    gpui::actions!(drag_tests, [Back]);

    const WIDE: f32 = 100.;
    /// Where each thing stands, left to right.
    const THINGS: [Thing; 4] = [Thing::Edge, Thing::Slider, Thing::Piece, Thing::Button];

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Thing {
        Edge,
        Slider,
        Piece,
        Button,
    }

    #[derive(Debug, Clone, Default, PartialEq)]
    struct Did {
        edge: f32,
        slider: f32,
        kept: Vec<f32>,
        dropped: usize,
        clicked: usize,
        let_go: usize,
        back: usize,
    }

    struct Page {
        did: Did,
        focus: gpui::FocusHandle,
        _escape: Subscription,
    }

    struct Ghost;

    impl Render for Ghost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let place = |thing: Thing| div().id(thing as usize).w(px(WIDE)).h_full();
            let edge = place(Thing::Edge).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let (was, me) = (this.did.edge, cx.entity());
                    let (kept, back) = (me.clone(), me.clone());
                    Carry::new("edge", CursorStyle::ResizeLeftRight, move |to, _, cx| {
                        me.update(cx, |p, _| p.did.edge = f32::from(to.x))
                    })
                    .dropped(move |_, cx| kept.update(cx, |p, _| p.did.kept.push(p.did.edge)))
                    .begin(move |_, cx| back.update(cx, |p, _| p.did.edge = was));
                }),
            );
            let slider = place(Thing::Slider).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let (was, me) = (this.did.slider, cx.entity());
                    start("slider", move |_, cx| me.update(cx, |p, _| p.did.slider = was));
                }),
            );
            let piece = place(Thing::Piece).on_drag(7usize, |_, _, _, cx| cx.new(|_| Ghost));
            let button = place(Thing::Button)
                .on_click(cx.listener(|this, _, _, _| this.did.clicked += 1))
                .on_drop(cx.listener(|this, _: &usize, _, _| this.did.dropped += 1));
            div()
                .size_full()
                .flex()
                .track_focus(&self.focus)
                .child(crate::edge::watch())
                .on_action(cx.listener(|this, _: &Back, _, _| this.did.back += 1))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.did.let_go += 1))
                .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, _| {
                    if over("slider", ev) {
                        this.did.slider = f32::from(ev.position.x);
                    }
                }))
                .children([edge, slider, piece, button])
        }
    }

    fn at(x: f32) -> Point<Pixels> {
        point(px(x), px(20.))
    }

    /// How the press ends, when no Escape comes first.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum End {
        Release,
        /// The button is let go where the window hears nothing of it.
        Lost,
        /// Another window takes the keyboard first.
        Away,
    }

    #[derive(Debug, Clone)]
    struct Go {
        thing: Thing,
        moves: Vec<f32>,
        /// How many of the moves come before Escape.
        escape: Option<usize>,
        end: End,
    }

    impl Go {
        fn from(&self) -> Point<Pixels> {
            at(self.thing as usize as f32 * WIDE + WIDE / 2.)
        }

        /// Under 1 the hand only shook.
        fn to(&self, x: f32) -> Point<Pixels> {
            if x < 1. { point(self.from().x + px(x), self.from().y) } else { at(x) }
        }

        fn moved(&self, n: usize) -> bool {
            self.moves[..n].iter().any(|x| (self.to(*x) - self.from()).magnitude() >= 3.)
        }

        fn escaped(&self) -> bool {
            let held = matches!(self.thing, Thing::Edge | Thing::Slider);
            self.escape.is_some_and(|n| held || self.moved(n))
        }

        fn stopped(&self) -> bool {
            let left = match (self.end, self.thing) {
                (End::Release, _) | (_, Thing::Slider) => false,
                (_, Thing::Edge) | (End::Lost, _) => true,
                (End::Away, _) => self.thing == Thing::Piece && self.moved(self.moves.len()),
            };
            left || self.escaped()
        }
    }

    fn go() -> impl Strategy<Value = Go> {
        let x = prop_oneof![3 => 1f32..WIDE * 4. - 1., 1 => 0f32..1.];
        let end = prop_oneof![6 => Just(End::Release), 1 => Just(End::Lost), 1 => Just(End::Away)];
        (0..4usize, prop::collection::vec(x, 0..4), prop::option::of(0..4usize), end).prop_map(
            |(thing, moves, escape, end)| {
                let escape = escape.map(|n| n.min(moves.len()));
                Go { thing: THINGS[thing], escape, moves, end }
            },
        )
    }

    fn does(page: &Entity<Page>, cx: &mut VisualTestContext, go: &Go) {
        let from = go.from();
        cx.simulate_mouse_move(from, None, Modifiers::none());
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        let mut last = from;
        for n in 0..=go.moves.len() {
            if go.escape == Some(n) {
                cx.simulate_keystrokes("escape");
                if press(|p| p.over) {
                    let now = page.read_with(cx, |p, _| p.did.clone());
                    cx.simulate_keystrokes("escape");
                    page.read_with(cx, |p, _| {
                        assert_eq!(p.did, now, "a second Escape is the stopped press's")
                    });
                }
            }
            if let Some(x) = go.moves.get(n) {
                last = go.to(*x);
                cx.simulate_mouse_move(last, MouseButton::Left, Modifiers::none());
            }
            cx.run_until_parked();
        }
        if go.end == End::Away {
            cx.deactivate_window();
        }
        match go.end {
            End::Lost => cx.simulate_mouse_move(last, None, Modifiers::none()),
            _ => cx.simulate_mouse_up(last, MouseButton::Left, Modifiers::none()),
        }
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
    }

    fn after(gone: impl Iterator<Item = Go>) -> Did {
        let mut app = TestAppContext::single();
        app.update(|cx| cx.bind_keys([gpui::KeyBinding::new("escape", Back, None)]));
        let (page, cx) = app.add_window_view(|window, cx| Page {
            did: Did::default(),
            focus: cx.focus_handle(),
            _escape: watch(window, cx),
        });
        cx.update(|window, cx| {
            window.focus(&page.read(cx).focus.clone(), cx);
            window.activate_window();
        });
        cx.run_until_parked();
        let mut count = 0;
        for go in gone {
            does(&page, cx, &go);
            count += 1;
        }
        let mut did = page.read_with(cx, |p, _| p.did.clone());
        // The Escape after each is the page's.
        did.back -= count;
        cx.update(|_, cx| cx.quit());
        cx.run_until_parked();
        did
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, ..Default::default() })]

        /// The law of putting back: a press that Escape, a lost release or another window stopped might as well
        /// never have been.
        #[test]
        fn a_stopped_drag_never_was(gone in prop::collection::vec(go(), 1..6)) {
            let mut want = after(gone.iter().filter(|g| !g.stopped()).cloned());
            // An Escape that stopped nothing was the page's, whatever came of the press.
            want.back += gone.iter().filter(|g| g.stopped() && g.escape.is_some() && !g.escaped()).count();
            prop_assert_eq!(after(gone.iter().cloned()), want);
        }
    }
}
