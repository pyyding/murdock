//! A dialog: a card over the window, which is dimmed behind it. It comes and goes, keeps the keyboard inside,
//! and what closes over the page gives the keyboard back to what had it. `Dialogs` is told, frame by frame, which
//! layers are up and draws those that are dialogs; whoever owns them knows what they say and what closes them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    AnyElement, AnyWindowHandle, App, Bounds, Div, Element, ElementId, FocusHandle, GlobalElementId, Hsla,
    InspectorElementId, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Size, Subscription, Window, canvas, deferred, div, point, prelude::*, px,
};

use crate::popup::{self, Motion, Picture};

/// How far under its place a card starts to come in.
const RISE: f32 = 8.;
/// So many controls on each side of what opened a dialog may take the keyboard if that is gone.
const NEAR: usize = 3;
/// So many pages are gone back through with the keyboard where it was.
const MOST_LEFT: usize = 32;

type Shuts = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;
type Ground = Rc<dyn Fn() -> Div>;

thread_local! {
    static DRAWN: Cell<usize> = const { Cell::new(0) };
}

/// How many dialogs were drawn so far, in any frame. What was drawn before the last of its frame is under it.
pub fn drawn() -> usize {
    DRAWN.get()
}

/// What is drawn of one.
pub struct Dialog {
    layer: usize,
    dim: Hsla,
    ground: Ground,
    card: Box<dyn FnOnce(f32, Option<Size<Pixels>>) -> AnyElement>,
    room: Box<dyn FnOnce(Div) -> Div>,
    shuts: Option<Shuts>,
    still: bool,
    stands: bool,
    waits: bool,
}

impl Dialog {
    /// `card` in the middle of a window that `dim` is laid over, at `layer` of what is deferred. `ground` is what
    /// the card stands on, as an empty box: it is all there is to see while the dialog leaves, unless its owner
    /// still says what was on it (`Held`).
    pub fn new(
        layer: usize,
        dim: Hsla,
        card: impl Styled + IntoElement + 'static,
        ground: impl Fn() -> Div + 'static,
    ) -> Self {
        let card = move |level: f32, size: Option<Size<Pixels>>| {
            card.when(level < 1., |card| card.opacity(level))
                // As high as it was, whatever part of the window it may take.
                .when_some(size, |card, size| {
                    let Size { width, height } = size;
                    card.w(width).h(height).max_w(width).max_h(height)
                })
                .into_any_element()
        };
        Self {
            layer,
            dim,
            ground: Rc::new(ground),
            card: Box::new(card),
            room: Box::new(|room| room),
            shuts: None,
            still: false,
            stands: false,
            waits: false,
        }
    }

    /// A press beside the card closes it.
    pub fn shuts(mut self, on: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static) -> Self {
        self.shuts = Some(Box::new(on));
        self
    }

    /// The card stands elsewhere in the window than in its middle.
    pub fn room(mut self, room: impl FnOnce(Div) -> Div + 'static) -> Self {
        self.room = Box::new(room);
        self
    }

    /// It is there and gone at once: one that is opened many times a minute, or is a page.
    pub fn still(mut self) -> Self {
        self.still = true;
        self
    }

    /// It is in its place from its first frame, so that a press on it lands where it was seen. It goes as any other.
    pub fn stands(mut self) -> Self {
        self.stands = true;
        self
    }

    /// It takes the keyboard from nobody who is typing, as their Enter would answer it.
    pub fn waits(mut self) -> Self {
        self.waits = true;
        self
    }
}

/// The dialog of one layer: up, on its way out, or not there.
struct Card<L> {
    of: L,
    /// What is drawn of it has the keyboard if this contains it.
    focus: FocusHandle,
    up: bool,
    motion: Motion,
    waits: bool,
    /// What leaves: how it stood when it was drawn last.
    last: Option<Last>,
    /// Round what is left of it.
    round: FocusHandle,
}

/// What a dialog is about, for as long as any of it is seen. Closed, it is `None` to everybody but who draws it.
#[derive(Debug)]
pub struct Held<T> {
    it: Option<T>,
    was: Option<T>,
}

impl<T> Default for Held<T> {
    fn default() -> Self {
        Self { it: None, was: None }
    }
}

impl<T> From<Option<T>> for Held<T> {
    fn from(it: Option<T>) -> Self {
        Self { it, was: None }
    }
}

impl<T> std::ops::Deref for Held<T> {
    type Target = Option<T>;

    fn deref(&self) -> &Option<T> {
        &self.it
    }
}

impl<T> Held<T> {
    pub fn open(&mut self, it: T) {
        (self.it, self.was) = (Some(it), None);
    }

    pub fn as_mut(&mut self) -> Option<&mut T> {
        self.it.as_mut()
    }

    /// It goes elsewhere, and nothing of it is left to see here.
    pub fn take(&mut self) -> Option<T> {
        self.it.take()
    }

    /// It is closed, and here is what it was about.
    pub fn shut(&mut self) -> Option<&T> {
        self.was = Some(self.it.take()?);
        self.was.as_ref()
    }

    /// What there is to draw.
    pub fn drawn(&self) -> Option<&T> {
        self.it.as_ref().or(self.was.as_ref())
    }

    /// Lets go of what is seen no more, once the dialog it is about does not `leave`.
    pub fn sweep(&mut self, leaves: bool) {
        self.was.take_if(|_| !leaves);
    }
}

struct Last {
    layer: usize,
    dim: Hsla,
    ground: Ground,
    still: bool,
    at: Rc<Cell<Bounds<Pixels>>>,
}

/// What had the keyboard, as it was before the press or the key that is being answered.
#[derive(Default)]
struct Had {
    it: RefCell<Option<FocusHandle>>,
    pressed: Cell<bool>,
}

/// A layer that is up. `F` is the page it is over.
struct Up<L, F> {
    layer: L,
    over: F,
    /// What had the keyboard when it opened and what stands beside that, then what had it before that.
    before: Vec<FocusHandle>,
    /// The keys were given to the window while it was up, by a press on the page or by what was done.
    left: bool,
}

pub struct Dialogs<L, F> {
    /// The window itself: it has the keyboard when nothing in it does.
    window: FocusHandle,
    edge: FocusHandle,
    typing: fn(&Window, &App) -> bool,
    mine: AnyWindowHandle,
    had: Rc<Had>,
    cards: Rc<RefCell<Vec<Card<L>>>>,
    /// What the last frame drew, the one on top first. A key answered beside a frame that was due has changed
    /// more since.
    drawn: Vec<L>,
    front: Option<F>,
    /// The pages gone through to the one in front, each with what had the keyboard as it was left.
    left: Vec<(F, Option<FocusHandle>)>,
    /// The page the last frame was settled on.
    on: Option<F>,
    /// What had the keyboard on the page gone back to, until it is drawn.
    seeks: Option<FocusHandle>,
    up: Vec<Up<L, F>>,
    _keys: Subscription,
}

/// How Tab goes in a window.
#[derive(Clone)]
struct Round {
    of: AnyWindowHandle,
    /// A stop before the first control, which nobody rests on: past it the way goes round.
    edge: FocusHandle,
    /// The dialog on top, which it stays in.
    top: Option<FocusHandle>,
}

thread_local! {
    static ROUNDS: RefCell<Vec<Round>> = const { RefCell::new(Vec::new()) };
    /// The buttons of this frame that show Ctrl+Enter, and what each does unless it is off.
    static SENDERS: RefCell<Vec<(FocusHandle, Option<Press>)>> = const { RefCell::new(Vec::new()) };
    /// The main buttons of this frame, and whether each is only drawn as one.
    static MAINS: RefCell<Vec<(bool, FocusHandle)>> = const { RefCell::new(Vec::new()) };
    /// The controls of this frame with a hover card up, each with the one control in that.
    static CARDS: RefCell<Vec<(FocusHandle, FocusHandle)>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn new_frame() {
    MAINS.with_borrow_mut(Vec::clear);
    CARDS.with_borrow_mut(Vec::clear);
    SENDERS.with_borrow_mut(Vec::clear);
}

pub(crate) type Press = Rc<dyn Fn(&mut Window, &mut App)>;

/// The button with this handle shows Ctrl+Enter, which then presses it for the dialog it stands in.
pub(crate) fn sender(button: &FocusHandle, press: Option<Press>) {
    SENDERS.with_borrow_mut(|all| all.push((button.clone(), press)));
}

/// Ctrl+Enter over a dialog that has a button for it. Whether the key was that button's: held, or while it is off,
/// it is and does nothing.
pub(crate) fn sends(again: bool, window: &mut Window, cx: &mut App) -> bool {
    let Some(card) = top(window) else { return false };
    let mine =
        |(button, press): &(FocusHandle, Option<Press>)| card.contains(button, window).then(|| press.clone());
    let Some(press) = SENDERS.with_borrow(|all| all.iter().find_map(mine)) else { return false };
    if let Some(press) = press.filter(|_| !again) {
        press(window, cx);
    }
    true
}

/// The button with this handle answers for the dialog it stands in, which has the keyboard on it from the start
/// where there is nothing to fill in. One that was `asked` to comes before any field, and before those that are only
/// drawn as the main one.
pub fn main(button: &FocusHandle, asked: bool) {
    MAINS.with_borrow_mut(|mains| mains.push((!asked, button.clone())));
}

/// The hover card of the control `owner` is up and has the control `inside`. It is drawn last in the window, and Tab
/// still comes to it right after its owner, and goes on from there.
pub fn card_of(owner: &FocusHandle, inside: &FocusHandle) {
    CARDS.with_borrow_mut(|cards| cards.push((owner.clone(), inside.clone())));
}

/// Whether Tab went between a control and its card. Out of the card it goes on as from the control.
fn step_by_card(back: bool, window: &mut Window, cx: &mut App) -> bool {
    let near = |(owner, inside): &(FocusHandle, FocusHandle)| {
        inside.is_rendered(window) && (inside.is_focused(window) || owner.is_focused(window))
    };
    let Some((owner, inside)) = CARDS.with_borrow(|cards| cards.iter().find(|c| near(c)).cloned()) else {
        return false;
    };
    match (inside.is_focused(window), back) {
        (false, true) => false,
        (false, false) => {
            window.focus(&inside, cx);
            true
        }
        (true, back) => {
            window.focus(&owner, cx);
            back
        }
    }
}

fn round(window: &Window) -> Option<Round> {
    let mine = window.window_handle();
    ROUNDS.with_borrow(|all| all.iter().find(|round| round.of == mine).cloned())
}

/// Whether a dialog is over the page in the frame that is drawn now.
pub(crate) fn covers(window: &Window) -> bool {
    round(window).is_some_and(|round| round.top.is_some())
}

/// Whether a screen reader's press reaches a control: not under a dialog, nor in what is on its way out.
pub(crate) fn hears(keys: &FocusHandle, window: &Window) -> bool {
    let in_card = || CARDS.with_borrow(|cards| cards.iter().any(|(_, inside)| inside.contains(keys, window)));
    !popup::leaves_with(keys, window) && top(window).is_none_or(|top| top.contains(keys, window) || in_card())
}

/// What has the keyboard while anything in the dialog on top of this window has it.
pub fn top(window: &Window) -> Option<FocusHandle> {
    round(window)?.top.filter(|card| card.is_rendered(window))
}

/// Tab: the keyboard goes to the next control, or the one before, and round inside the dialog on top.
pub fn step(back: bool, window: &mut Window, cx: &mut App) {
    match top(window) {
        Some(card) => step_in(&card, back, window, cx),
        None if step_by_card(back, window, cx) => {}
        None => {
            let (was, edge) = (window.focused(cx), round(window).map(|round| round.edge));
            let on_edge = |window: &Window| edge.as_ref().is_some_and(|edge| edge.is_focused(window));
            go(back, window, cx);
            if on_edge(window) {
                go(back, window, cx);
            }
            if on_edge(window) {
                refocus(was, window, cx);
            }
        }
    }
}

fn refocus(had: Option<FocusHandle>, window: &mut Window, cx: &mut App) {
    match had {
        Some(had) => window.focus(&had, cx),
        None => window.blur(cx),
    }
}

/// To the next one there is. What stands in a picture on its way out is none.
fn go(back: bool, window: &mut Window, cx: &mut App) {
    let mut passed = None;
    loop {
        if back {
            window.focus_prev(cx)
        } else {
            window.focus_next(cx)
        }
        let at = window.focused(cx);
        if at == passed || at.as_ref().is_none_or(|at| !popup::leaves_with(at, window)) {
            return;
        }
        passed = passed.or(at);
    }
}

/// The next control inside `card`, over all that stand elsewhere. With none in it, the card has the keyboard.
fn step_in(card: &FocusHandle, back: bool, window: &mut Window, cx: &mut App) {
    if !card.contains_focused(window, cx) {
        window.focus(card, cx);
    }
    let mut first = None;
    loop {
        go(back, window, cx);
        let at = window.focused(cx);
        let round = at.is_none() || at == first || at.as_ref() == Some(card);
        if round {
            return window.focus(card, cx);
        }
        if card.contains_focused(window, cx) {
            return;
        }
        first = first.or(at);
    }
}

/// The controls nearest to `had` up to where `ends` says so, found by going to each. None for a field and none
/// of them a field: letters never go on in another one.
fn beside(
    had: &FocusHandle,
    typing: fn(&Window, &App) -> bool,
    ends: impl Fn(&Window, &App) -> bool,
    window: &mut Window,
    cx: &mut App,
) -> Vec<FocusHandle> {
    if !had.is_rendered(window) {
        return Vec::new();
    }
    let now = window.focused(cx);
    window.focus(had, cx);
    let mut sides = [Vec::new(), Vec::new()];
    if !typing(window, cx) {
        for (back, side) in [false, true].into_iter().zip(&mut sides) {
            window.focus(had, cx);
            for _ in 0..NEAR {
                go(back, window, cx);
                let Some(at) = window.focused(cx).filter(|at| at != had && !ends(window, cx)) else { break };
                // A field keeps its place, so that what is past it counts as farther.
                side.push((!typing(window, cx)).then_some(at));
            }
        }
    }
    refocus(now, window, cx);
    let [next, before] = sides;
    let far = next.len().max(before.len());
    (0..far).flat_map(|ix| next.get(ix).into_iter().chain(before.get(ix))).flatten().cloned().collect()
}

impl<L: Copy + Eq + 'static, F: Clone + PartialEq> Dialogs<L, F> {
    /// `of` are the layers that are dialogs. `focus` is the window's own, round all that is drawn in it, and
    /// `typing` says whether a field has the keyboard.
    pub fn new(
        of: impl IntoIterator<Item = L>,
        focus: FocusHandle,
        typing: fn(&Window, &App) -> bool,
        window: &Window,
        cx: &mut App,
    ) -> Self {
        let (had, mine) = (Rc::new(Had::default()), window.window_handle());
        let heard = had.clone();
        let keys = cx.intercept_keystrokes(move |_, window, cx| {
            if window.window_handle() == mine {
                heard.it.replace(window.focused(cx));
                heard.pressed.set(false);
            }
        });
        let cards = of.into_iter().map(|of| Card {
            of,
            focus: cx.focus_handle(),
            up: false,
            motion: Motion::default(),
            waits: false,
            last: None,
            round: cx.focus_handle(),
        });
        let cards = Rc::new(RefCell::new(cards.collect()));
        Self {
            window: focus,
            edge: cx.focus_handle().tab_stop(true),
            typing,
            mine,
            had,
            cards,
            drawn: Vec::new(),
            front: None,
            left: Vec::new(),
            on: None,
            seeks: None,
            up: Vec::new(),
            _keys: keys,
        }
    }

    /// The first thing in the window. It hears a press before that moves the keyboard to what it lands on.
    pub fn watch(&self) -> impl IntoElement + use<L, F> {
        let had = self.had.clone();
        let hears = move |_, _: (), window: &mut Window, _: &mut App| {
            let (down, over, up) = (had.clone(), had.clone(), had.clone());
            window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                if phase.capture() {
                    down.it.replace(window.focused(cx));
                    down.pressed.set(true);
                }
            });
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, _| {
                if phase.capture() && crate::drag::hovers(ev) {
                    over.pressed.set(false);
                }
            });
            window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                if phase.capture() {
                    up.pressed.set(false);
                    if *up.it.borrow() != window.focused(cx) {
                        window.refresh();
                    }
                }
            });
        };
        div().absolute().size_0().track_focus(&self.edge).child(canvas(|_, _, _| (), hears).size_0())
    }

    /// What the frame being drawn has up over `front`, the one on top first.
    pub fn frame(&mut self, up: Vec<L>, front: F) {
        let cards = self.cards.borrow();
        let top = up.iter().find_map(|layer| cards.iter().find(|card| card.of == *layer));
        ROUNDS.with_borrow_mut(|all| {
            all.retain(|round| round.of != self.mine);
            let top = top.map(|card| card.focus.clone());
            all.push(Round { of: self.mine, edge: self.edge.clone(), top });
        });
        drop(cards);
        (self.drawn, self.front) = (up, Some(front));
    }

    /// Whether some of the dialog of a closed layer may still be drawn in the frame that begins now.
    pub fn leaves(&self, of: L, cx: &App) -> bool {
        let now = cx.background_executor().now();
        self.cards.borrow().iter().any(|card| card.of == of && (card.up || !card.motion.rests(now)))
    }

    /// Draws the dialog of a layer, or what is left of it.
    pub fn draws(&self, cx: &App) -> impl Fn(L, Option<Dialog>) -> Option<AnyElement> + use<L, F> {
        let (cards, up) = (self.cards.clone(), self.drawn.clone());
        let (now, moves) = (cx.background_executor().now(), !cx.reduce_motion());
        move |of, dialog| {
            let cards = &mut *cards.borrow_mut();
            let card = cards.iter_mut().find(|card| card.of == of).expect("a layer that is a dialog");
            match dialog {
                Some(dialog) if up.contains(&of) => Some(card.comes(dialog, now, moves)),
                left => card.leaves(left, now, moves),
            }
        }
    }

    /// A press on what is raised over the page never takes the keys to the window, so this one was the page's.
    fn pressed_page(&self) -> bool {
        self.had.pressed.get() && self.had.it.borrow().as_ref().is_some_and(|had| *had != self.window)
    }

    /// What had the keyboard is gone, which no press on the page did.
    pub fn lost(&self) {
        self.had.pressed.set(false);
    }

    /// Whether the keys were given to the window, for good, by what was done on the page.
    pub fn leave(&mut self, left: bool) {
        self.up.iter_mut().for_each(|up| up.left = left);
    }

    /// Takes in what opened and closed since the last frame. What comes back is what the keyboard goes to
    /// if a closed layer had it, the nearest first, with the page it was over.
    fn follow(&mut self, opened_by: Vec<FocusHandle>) -> Option<(F, Vec<FocusHandle>)> {
        let (now, front) = (&self.drawn, self.front.as_ref()?);
        let (mut back, mut over) = (Vec::new(), None);
        for at in (0..self.up.len()).rev() {
            if now.contains(&self.up[at].layer) {
                continue;
            }
            let mut gone = self.up.remove(at);
            if gone.left {
                gone.before.clear();
            }
            match self.up.get_mut(at) {
                Some(later) => later.before.extend(gone.before),
                None => {
                    back.extend(gone.before);
                    over = Some(gone.over);
                }
            }
        }
        for &layer in now.iter().rev() {
            if self.up.iter().any(|u| u.layer == layer) {
                continue;
            }
            let before = opened_by.iter().cloned().chain(back.drain(..)).collect();
            let over = over.take().unwrap_or_else(|| front.clone());
            self.up.push(Up { layer, over, before, left: false });
        }
        over.map(|over| (over, back))
    }

    /// What had the keyboard as a layer came up, and what stands beside it, should it be gone when that closes.
    fn opened_by(&self, window: &mut Window, cx: &mut App) -> Vec<FocusHandle> {
        let new = |layer: &&L| !self.up.iter().any(|up| up.layer == **layer);
        let had = self.had.it.borrow().clone();
        let Some(had) = had.filter(|_| self.drawn.iter().any(|layer| new(&layer))) else { return Vec::new() };
        let mut all = vec![had.clone()];
        if had != self.window {
            let cards: Vec<_> = self.cards.borrow().iter().map(|card| card.focus.clone()).collect();
            let mine = cards.iter().find(|card| card.contains(&had, window)).cloned();
            let elsewhere = |window: &Window, cx: &App| match &mine {
                Some(mine) => !mine.contains_focused(window, cx),
                None => {
                    self.edge.is_focused(window) || cards.iter().any(|card| card.contains_focused(window, cx))
                }
            };
            all.extend(beside(&had, self.typing, elsewhere, window, cx));
        }
        all
    }

    /// Who has the keyboard, once what `frame` told is on screen: the dialog on top, or after one that closed
    /// what had it before, or, if that is gone or another page is in front, the window.
    pub fn settle(&mut self, window: &mut Window, cx: &mut App) {
        self.turns(window);
        if self.window.is_focused(window) {
            if self.pressed_page() {
                self.leave(true);
            }
        } else if self.placed(window, cx) {
            self.leave(false);
        }
        let opened_by = self.opened_by(window, cx);
        if let Some((over, back)) = self.follow(opened_by)
            && !self.placed(window, cx)
        {
            let stayed = self.front.as_ref() == Some(&over);
            let back = back.into_iter().filter(|_| stayed);
            // The window had it only for the layer under this one, if anything else did before that.
            let drawn = back.into_iter().find(|had| *had != self.window && self.has(had, window));
            window.focus(drawn.as_ref().unwrap_or(&self.window), cx);
        }
        self.settle_top(window, cx);
        self.returns(window, cx);
        if !self.had.pressed.get() {
            self.had.it.replace(window.focused(cx));
        }
    }

    /// Whether something in the window has the keyboard, and not the window alone.
    fn placed(&self, window: &Window, cx: &App) -> bool {
        let at = window.focused(cx);
        !self.window.is_focused(window) && at.is_some_and(|at| self.has(&at, window))
    }

    /// Whether this is there to have the keyboard. A picture on its way out is not.
    fn has(&self, at: &FocusHandle, window: &Window) -> bool {
        self.window.contains(at, window) && !popup::leaves_with(at, window)
    }

    /// Notes the page that is left, and what to look for on one that is gone back to.
    fn turns(&mut self, window: &Window) {
        if self.on == self.front {
            return;
        }
        self.seeks = None;
        let (Some(now), was) = (self.front.clone(), self.on.take()) else { return };
        if let Some(at) = self.left.iter().position(|(page, _)| *page == now) {
            let had = self.left.drain(at..).next().and_then(|(_, had)| had);
            self.seeks = had.filter(|_| crate::control::by_keys(window));
        } else if let Some(was) = was {
            let had = self.had.it.borrow().clone().filter(|had| *had != self.window);
            self.left.push((was, had));
            if self.left.len() > MOST_LEFT {
                self.left.remove(0);
            }
        }
        self.on = Some(now);
    }

    /// The keyboard goes back to where it was on this page, unless something has taken it since.
    fn returns(&mut self, window: &mut Window, cx: &mut App) {
        if !self.up.is_empty() || self.placed(window, cx) {
            self.seeks = None;
        } else if let Some(had) = self.seeks.clone()
            && self.has(&had, window)
        {
            self.seeks = None;
            window.focus(&had, cx);
        }
    }

    fn typing(&self, window: &Window, cx: &App) -> bool {
        (self.typing)(window, cx) && self.window.contains_focused(window, cx)
    }

    /// Whether the field that has the keyboard is behind the dialog on top. Escape is the dialog's all the same.
    pub fn typing_behind(&self, window: &Window, cx: &App) -> bool {
        let cards = self.cards.borrow();
        let top = cards.iter().find(|card| Some(&card.of) == self.drawn.first());
        let behind =
            |card: &Card<L>| card.focus.is_rendered(window) && !card.focus.contains_focused(window, cx);
        top.is_some_and(behind) && self.typing(window, cx)
    }

    fn settle_top(&self, window: &mut Window, cx: &mut App) {
        let cards = self.cards.borrow();
        let top = cards.iter().find(|card| Some(&card.of) == self.drawn.first());
        let Some(card) = top.filter(|card| card.focus.is_rendered(window)) else {
            if !self.placed(window, cx) {
                window.focus(&self.window, cx);
            }
            return;
        };
        if card.focus.is_focused(window) {
            // What its main button does may have had to be read first.
            main_in(&card.focus, window, cx);
        } else if !card.focus.contains_focused(window, cx) && !(card.waits && self.typing(window, cx)) {
            begins(&card.focus, self.typing, window, cx);
        }
    }
}

fn main_in(card: &FocusHandle, window: &mut Window, cx: &mut App) -> bool {
    let mains = MAINS.with_borrow(Vec::clone);
    let mains = mains.iter().filter(|(_, main)| card.contains(main, window));
    // The first of them, as they were drawn.
    mains.min_by_key(|(drawn, _)| *drawn).inspect(|(_, main)| window.focus(main, cx)).is_some()
}

/// Puts the keyboard in a dialog: the button that was asked to answer, else its first field, else its main button, else
/// the dialog as a whole.
fn begins(card: &FocusHandle, typing: fn(&Window, &App) -> bool, window: &mut Window, cx: &mut App) {
    if MAINS.with_borrow(|all| all.iter().any(|(drawn, main)| !drawn && card.contains(main, window))) {
        main_in(card, window, cx);
        return;
    }
    window.focus(card, cx);
    let mut first = None;
    loop {
        step_in(card, false, window, cx);
        let at = window.focused(cx);
        if typing(window, cx) {
            return;
        }
        if at == first || at.as_ref() == Some(card) {
            break;
        }
        first = first.or(at);
    }
    if !main_in(card, window, cx) {
        window.focus(card, cx);
    }
}

impl<L> Card<L> {
    fn turns(&mut self, up: bool, now: Instant, moves: bool) -> f32 {
        if std::mem::replace(&mut self.up, up) != up {
            if up { self.motion.send(1., now, moves) } else { self.motion.leaves(now, moves) }
        }
        self.motion.steps(now)
    }

    fn comes(&mut self, dialog: Dialog, now: Instant, moves: bool) -> AnyElement {
        let level = self.turns(true, now, moves && !dialog.still && !dialog.stands);
        let Dialog { layer, dim, ground, card, room, shuts, still, waits, .. } = dialog;
        let at = Rc::default();
        self.waits = waits;
        self.last = Some(Last { layer, dim, ground, still, at: Rc::clone(&at) });
        let rise = (px(RISE) * (1. - level)).round();
        let moves = !self.motion.rests(now);
        let inner = Picture::stands(("dialog", layer), card(level, None));
        let card = Laid { inner: inner.into_any_element(), at, rise, moves };
        let room = room(div().absolute().inset_0().flex().items_center().justify_center())
            .occlude()
            .bg(dim.opacity(level))
            .when_some(shuts, |room, shuts| room.on_mouse_down(MouseButton::Left, shuts))
            .child(canvas(|_, _, _| DRAWN.set(DRAWN.get() + 1), |_, _, _, _| ()).absolute().size_0())
            .child(card);
        div()
            .absolute()
            .inset_0()
            .track_focus(&self.focus)
            .on_key_down(|ev: &KeyDownEvent, window, cx| {
                let held = ev.keystroke.modifiers;
                if ev.keystroke.key == "tab" && !(held.control || held.alt || held.platform) {
                    cx.stop_propagation();
                    step(held.shift, window, cx);
                }
            })
            .child(deferred(room).with_priority(layer))
            .into_any_element()
    }

    /// It goes the way it came, and nothing on it hears a press any more.
    fn leaves(&mut self, dialog: Option<Dialog>, now: Instant, moves: bool) -> Option<AnyElement> {
        let still = self.last.as_ref()?.still;
        let level = self.turns(false, now, moves && !still);
        if self.motion.rests(now) {
            self.last = None;
            return None;
        }
        let last = self.last.as_ref()?;
        let at = last.at.get();
        let inner = match dialog {
            Some(dialog) => {
                let card = (dialog.card)(level, Some(at.size));
                div().debug_selector(|| "leaves".into()).size_full().flex().child(card).into_any_element()
            }
            None => (last.ground)().size_full().opacity(level).into_any_element(),
        };
        // Round the card and not its place, which would hear a press.
        let inner = div().size_full().flex().child(inner);
        let inner = Picture::of(("dialog", last.layer), Some(self.round.clone()), inner);
        let card = Laid {
            inner: inner.into_any_element(),
            at: Rc::default(),
            rise: (px(RISE) * (1. - level)).round(),
            moves: true,
        };
        let place = div().absolute().left(at.left()).top(at.top()).w(at.size.width).h(at.size.height);
        let left = div().absolute().inset_0().bg(last.dim.opacity(level));
        let left = left.child(place.flex().child(card));
        Some(deferred(left).with_priority(last.layer).into_any_element())
    }
}

/// The card as it is laid out.
struct Laid {
    inner: AnyElement,
    at: Rc<Cell<Bounds<Pixels>>>,
    rise: Pixels,
    moves: bool,
}

impl Element for Laid {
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
        (self.inner.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.at.set(bounds);
        if self.moves {
            window.request_animation_frame();
        }
        let rise = point(px(0.), self.rise);
        window.with_element_offset(rise, |window| self.inner.prepaint(window, cx));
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
    use crate::draws;
    use gpui::{Context, Entity, Modifiers, Render, TestAppContext, VisualTestContext, size};
    use proptest::prelude::*;

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Kind {
        Field,
        Plain,
        Main,
        /// It answers for the dialog though it is not drawn as the main one.
        Answers,
        /// No stop for Tab.
        Off,
    }

    #[derive(Clone, IntoElement)]
    struct Control {
        focus: FocusHandle,
        kind: Kind,
        there: bool,
        name: &'static str,
    }

    impl RenderOnce for Control {
        fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
            if let Kind::Main | Kind::Answers = self.kind {
                main(&self.focus, self.kind == Kind::Answers);
            }
            div().size(px(10.)).track_focus(&self.focus).debug_selector(|| self.name.into())
        }
    }

    thread_local! {
        static FIELDS: RefCell<Vec<FocusHandle>> = const { RefCell::new(Vec::new()) };
    }

    fn typing(window: &Window, _: &App) -> bool {
        FIELDS.with_borrow(|all| all.iter().any(|field| field.is_focused(window)))
    }

    const LAYERS: usize = 3;
    const PAGE: usize = LAYERS;

    /// Controls on a page and in three dialogs.
    struct Page {
        focus: FocusHandle,
        controls: [Vec<Control>; LAYERS + 1],
        up: [bool; LAYERS],
        shuts: bool,
        waits: bool,
        /// Its dialogs say what was on them as they leave.
        keeps: bool,
        dialogs: Dialogs<usize, ()>,
        presses: usize,
        /// Whatever else a pointer does that the page heard of.
        touched: usize,
    }

    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            crate::edge::new_frame();
            self.dialogs.frame((0..LAYERS).rev().filter(|ix| self.up[*ix]).collect(), ());
            cx.defer_in(window, |page, window, cx| page.dialogs.settle(window, cx));
            let there = |of: usize| self.controls[of].iter().filter(|c| c.there).cloned().collect::<Vec<_>>();
            let draws = self.dialogs.draws(cx);
            let cards = (0..LAYERS).map(|ix| {
                let drawn = self.up[ix] || self.keeps && self.dialogs.leaves(ix, cx);
                let dialog = drawn.then(|| {
                    let shut = cx.listener(move |page, _: &MouseDownEvent, _, cx| {
                        page.up[ix] = false;
                        cx.notify();
                    });
                    let ground = move || div().debug_selector(move || format!("ground-{ix}"));
                    let card = div()
                        .w(px(200.))
                        .h(px(100.))
                        .max_h(gpui::relative(0.5))
                        .occlude()
                        .debug_selector(move || format!("card-{ix}"));
                    let card = card.flex().pt_4().children(there(ix));
                    let dialog = Dialog::new(ix + 1, gpui::black(), card, ground);
                    let dialog = if self.shuts { dialog.shuts(shut) } else { dialog };
                    if self.waits { dialog.waits() } else { dialog }
                });
                draws(ix, dialog)
            });
            div()
                .size_full()
                .track_focus(&self.focus)
                .child(self.dialogs.watch())
                // As a field does, which hears its own Tab.
                .on_key_down(|ev: &KeyDownEvent, window, cx| {
                    if ev.keystroke.key == "tab" {
                        step(ev.keystroke.modifiers.shift, window, cx)
                    }
                })
                .on_mouse_down(MouseButton::Left, cx.listener(|page, _, _, _| page.presses += 1))
                .on_mouse_down(MouseButton::Right, cx.listener(|page, _, _, _| page.touched += 1))
                .on_mouse_move(cx.listener(|page, _, _, _| page.touched += 1))
                .on_scroll(cx.listener(|page, _, _, _| page.touched += 1))
                .child(div().flex().gap_2().children(there(PAGE)))
                .children(cards.flatten().collect::<Vec<_>>())
        }
    }

    const NAMES: [[&str; 6]; LAYERS + 1] = [
        ["0-0", "0-1", "0-2", "0-3", "0-4", "0-5"],
        ["1-0", "1-1", "1-2", "1-3", "1-4", "1-5"],
        ["2-0", "2-1", "2-2", "2-3", "2-4", "2-5"],
        ["p-0", "p-1", "p-2", "p-3", "p-4", "p-5"],
    ];

    fn open<'a>(
        app: &'a mut TestAppContext,
        kinds: &[Vec<Kind>],
        (shuts, waits, still): (bool, bool, bool),
    ) -> (Entity<Page>, &'a mut VisualTestContext) {
        app.update(|cx| cx.set_reduce_motion(still));
        FIELDS.take();
        let (page, cx) = app.add_window_view(|window, cx| {
            let focus = cx.focus_handle();
            let controls = std::array::from_fn(|of| {
                let make = |(ix, kind): (usize, &Kind)| {
                    let focus = cx.focus_handle().tab_stop(*kind != Kind::Off);
                    if *kind == Kind::Field {
                        FIELDS.with_borrow_mut(|all| all.push(focus.clone()));
                    }
                    Control { focus, kind: *kind, there: true, name: NAMES[of][ix] }
                };
                kinds[of].iter().enumerate().map(make).collect()
            });
            let dialogs = Dialogs::new(0..LAYERS, focus.clone(), typing, window, cx);
            Page {
                focus,
                controls,
                up: [false; LAYERS],
                shuts,
                waits,
                keeps: false,
                dialogs,
                presses: 0,
                touched: 0,
            }
        });
        cx.simulate_resize(size(px(600.), px(500.)));
        let focus = page.read_with(cx, |page, _| page.focus.clone());
        cx.update(|window, cx| {
            window.activate_window();
            window.focus(&focus, cx);
        });
        draws(cx, 0);
        (page, cx)
    }

    /// Who has the keyboard: the window, or a dialog as a whole, or one of the controls.
    type At = (Option<usize>, Option<usize>);
    const WINDOW: At = (None, None);

    fn at(page: &Entity<Page>, cx: &mut VisualTestContext) -> At {
        page.update_in(cx, |page, window, _| {
            let cards = page.dialogs.cards.borrow();
            if let Some(ix) = cards.iter().position(|card| card.focus.is_focused(window)) {
                return (Some(ix), None);
            }
            let in_one = |of: &usize| page.controls[*of].iter().any(|c| c.focus.is_focused(window));
            let of = (0..=PAGE).find(in_one);
            (of, of.and_then(|of| page.controls[of].iter().position(|c| c.focus.is_focused(window))))
        })
    }

    #[derive(Debug, Clone, Copy)]
    enum Act {
        /// The dialog over those that are up.
        Opens,
        Closes,
        Tab(bool),
        /// On a control of the page, or where one would be.
        Press(usize),
        /// On the dimmed window beside a card.
        Beside,
        /// It begins on a card and ends beside it.
        Out,
        /// A control goes, of a dialog or of the page.
        Goes(usize, usize),
        /// What had the keyboard as the dialog on top opened goes.
        OpenerGoes,
        Waits(u64),
    }

    fn act() -> impl Strategy<Value = Act> {
        prop_oneof![
            5 => Just(Act::Opens),
            6 => Just(Act::Closes),
            6 => any::<bool>().prop_map(Act::Tab),
            5 => (0..6usize).prop_map(Act::Press),
            1 => Just(Act::Beside),
            1 => Just(Act::Out),
            3 => (0..=PAGE, 0..6usize).prop_map(|(of, ix)| Act::Goes(of, ix)),
            5 => Just(Act::OpenerGoes),
            1 => (1..200u64).prop_map(Act::Waits),
        ]
    }

    fn kinds() -> impl Strategy<Value = Vec<Vec<Kind>>> {
        let kind = prop_oneof![
            4 => Just(Kind::Field), 8 => Just(Kind::Plain), 2 => Just(Kind::Main), 1 => Just(Kind::Answers),
            2 => Just(Kind::Off)
        ];
        prop::collection::vec(prop::collection::vec(kind, 0..=6), LAYERS + 1)
    }

    /// The rules on paper.
    struct Paper {
        controls: Vec<Vec<(Kind, bool)>>,
        /// Those that are up, with where the keyboard goes back to, the nearest first.
        up: Vec<Vec<At>>,
        at: At,
        presses: usize,
    }

    impl Paper {
        fn kind(&self, (of, ix): At) -> Option<Kind> {
            let (kind, there) = self.controls.get(of?)?.get(ix?)?;
            there.then_some(*kind)
        }

        fn stops(&self, of: usize) -> Vec<At> {
            let all = (0..self.controls[of].len()).map(|ix| (Some(of), Some(ix)));
            all.filter(|at| self.kind(*at).is_some_and(|kind| kind != Kind::Off)).collect()
        }

        fn begins(&self, of: usize) -> At {
            let stops = self.stops(of);
            let first = |kind| stops.iter().copied().find(|at| self.kind(*at) == Some(kind));
            let all = [Kind::Answers, Kind::Field, Kind::Main];
            all.into_iter().find_map(first).unwrap_or((Some(of), None))
        }

        /// What is drawn where `at` is may take the keyboard after it: that itself, then those beside it.
        fn back(&self) -> Vec<At> {
            let mut all = vec![self.at];
            if let (Some(of), Some(ix)) = self.at
                && self.kind(self.at) != Some(Kind::Field)
            {
                let (after, before): (Vec<At>, Vec<At>) =
                    self.stops(of).into_iter().filter(|s| *s != self.at).partition(|s| s.1 > Some(ix));
                let near = |side: Vec<At>| side.into_iter().take(NEAR).collect::<Vec<_>>();
                let (after, before) = (near(after), near(before.into_iter().rev().collect()));
                for far in 0..NEAR {
                    all.extend(after.get(far));
                    all.extend(before.get(far));
                }
            }
            all.retain(|at| *at == self.at || self.kind(*at) != Some(Kind::Field));
            all
        }

        fn closes(&mut self) {
            let Some(back) = self.up.pop() else { return };
            if self.at.0 == Some(self.up.len()) {
                let there = back.into_iter().find(|at| self.kind(*at).is_some());
                self.at = match self.up.len() {
                    0 => there.unwrap_or(WINDOW),
                    n => there.unwrap_or_else(|| self.begins(n - 1)),
                };
            }
        }

        fn does(&mut self, act: Act, shuts: bool, waits: bool) {
            match act {
                Act::Waits(_) | Act::Out | Act::OpenerGoes => {}
                Act::Opens if self.up.len() == LAYERS => {}
                Act::Opens => {
                    self.up.push(self.back());
                    if !(waits && self.kind(self.at) == Some(Kind::Field)) {
                        self.at = self.begins(self.up.len() - 1);
                    }
                }
                Act::Closes => self.closes(),
                Act::Beside if self.up.is_empty() => (self.at, self.presses) = (WINDOW, self.presses + 1),
                Act::Beside if shuts => self.closes(),
                Act::Beside => {}
                Act::Press(ix) if self.up.is_empty() => {
                    // Those after one that is gone moved up.
                    let there = |ix: &usize| self.controls[PAGE][*ix].1;
                    let on = (0..self.controls[PAGE].len()).filter(there).nth(ix);
                    self.at = on.map_or(WINDOW, |ix| (Some(PAGE), Some(ix)));
                    self.presses += 1;
                }
                Act::Press(_) if shuts => self.closes(),
                Act::Press(_) => {}
                Act::Goes(of, ix) => {
                    let Some(control) = self.controls[of].get_mut(ix) else { return };
                    control.1 = false;
                    if self.at == (Some(of), Some(ix)) {
                        self.at = self.up.len().checked_sub(1).map_or(WINDOW, |top| self.begins(top));
                    }
                }
                Act::Tab(back) => {
                    let Some(top) = self.up.len().checked_sub(1) else {
                        let (stops, was) = (self.stops(PAGE), self.at.1);
                        let next = match back {
                            false => stops.iter().find(|s| s.1 > was).or(stops.first()),
                            true => stops.iter().rfind(|s| s.1 < was).or(stops.last()),
                        };
                        return self.at = next.copied().unwrap_or(self.at);
                    };
                    let stops = self.stops(top);
                    let n = stops.len();
                    let was = (self.at.0 == Some(top)).then_some(self.at.1).flatten();
                    let next = match (stops.iter().position(|s| s.1 == was), back) {
                        _ if n == 0 => return self.at = (Some(top), None),
                        (Some(ix), false) => (ix + 1) % n,
                        (Some(ix), true) => (ix + n - 1) % n,
                        (None, false) => 0,
                        (None, true) => n - 1,
                    };
                    self.at = stops[next];
                }
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 1000, failure_persistence: None, ..Default::default() })]

        /// The law of dialogs over a page. One that opens has the keyboard on its first field, else the button that
        /// answers for it, else its main one. Tab goes round in the one on top and reaches each of its controls, and on
        /// the page with none up. One that closes gives the keyboard back to what had it, else to what stood nearest to
        /// that, and never to another field. A press beside the card closes it if that may be, and one that began on it
        /// never does. The page hears nothing while one is up and everything from the moment the last one leaves.
        #[test]
        fn a_dialog_does_as_on_paper(
            kinds in kinds(), how: (bool, bool, bool), keeps: bool, acts in prop::collection::vec(act(), 1..40),
        ) {
            let (shuts, waits, _) = how;
            let mut app = TestAppContext::single();
            let (page, cx) = open(&mut app, &kinds, how);
            page.update(cx, |page, _| page.keeps = keeps);
            let controls = kinds.iter().map(|of| of.iter().map(|kind| (*kind, true)).collect()).collect();
            let mut paper = Paper { controls, up: Vec::new(), at: WINDOW, presses: 0 };
            for act in acts {
                let opener = paper.up.last().and_then(|back| Some((back[0].0?, back[0].1?)));
                let act = match (act, opener) {
                    (Act::OpenerGoes, Some((of, ix))) => Act::Goes(of, ix),
                    _ => act,
                };
                paper.does(act, shuts, waits);
                let sets = |cx: &mut VisualTestContext, does: &dyn Fn(&mut Page)| {
                    page.update(cx, |page, cx| {
                        does(page);
                        cx.notify();
                    })
                };
                let beside = point(px(590.), px(490.));
                match act {
                    Act::Opens => sets(cx, &|page| {
                        if let Some(up) = page.up.iter_mut().find(|up| !**up) {
                            *up = true;
                        }
                    }),
                    Act::Closes => sets(cx, &|page| {
                        if let Some(up) = page.up.iter_mut().rfind(|up| **up) {
                            *up = false;
                        }
                    }),
                    Act::Goes(of, ix) => sets(cx, &|page| {
                        if let Some(control) = page.controls[of].get_mut(ix) {
                            control.there = false;
                        }
                    }),
                    Act::Tab(back) => cx.simulate_keystrokes(if back { "shift-tab" } else { "tab" }),
                    Act::Press(ix) => {
                        // grid: the controls of the page and what parts them.
                        cx.simulate_click(point(px(5. + 18. * ix as f32), px(5.)), Modifiers::none())
                    }
                    Act::Beside => cx.simulate_click(beside, Modifiers::none()),
                    Act::OpenerGoes => {}
                    Act::Out if paper.up.is_empty() => {}
                    Act::Out => {
                        cx.simulate_mouse_down(point(px(300.), px(290.)), MouseButton::Left, Modifiers::none());
                        cx.simulate_mouse_move(beside, MouseButton::Left, Modifiers::none());
                        cx.simulate_mouse_up(beside, MouseButton::Left, Modifiers::none());
                    }
                    Act::Waits(ms) => draws(cx, ms),
                }
                cx.run_until_parked();
                let got = page.read_with(cx, |page, _| (page.up.iter().filter(|up| **up).count(), page.presses));
                prop_assert_eq!(got, (paper.up.len(), paper.presses), "after {:?}", act);
                prop_assert_eq!(at(&page, cx), paper.at, "after {:?}", act);
            }
            draws(cx, 300);
            page.read_with(cx, |page, cx| {
                let now = cx.background_executor().now();
                for (ix, card) in page.dialogs.cards.borrow().iter().enumerate() {
                    let up = ix < paper.up.len();
                    prop_assert_eq!((card.last.is_some(), card.motion.at(now)), (up, if up { 1. } else { 0. }));
                }
                Ok(())
            })?;
            cx.update(|_, cx| cx.quit());
            cx.run_until_parked();
        }
    }

    #[gpui::test]
    fn nothing_behind_a_dialog_answers_the_pointer(app: &mut TestAppContext) {
        let (page, cx) = open(app, &vec![Vec::new(); LAYERS + 1], (true, false, false));
        let hands = |cx: &mut VisualTestContext| {
            let (at, none) = (point(px(5.), px(5.)), Modifiers::none());
            page.update(cx, |page, _| (page.touched, page.presses) = (0, 0));
            cx.simulate_mouse_move(at, None, none);
            cx.simulate_mouse_down(at, MouseButton::Right, none);
            cx.simulate_mouse_up(at, MouseButton::Right, none);
            let delta = gpui::ScrollDelta::Pixels(point(px(0.), px(20.)));
            cx.simulate_event(gpui::ScrollEvent { position: at, delta, ..Default::default() });
            cx.simulate_click(at, none);
            cx.run_until_parked();
            page.read_with(cx, |page, _| (page.touched >= 3, page.touched > 0, page.presses, page.up[0]))
        };
        assert_eq!(hands(cx), (true, true, 1, false), "the page hears them all with nothing over it");
        page.update(cx, |page, cx| {
            page.up[0] = true;
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(hands(cx), (false, false, 0, false), "only the press that closes the dialog is heard");
    }

    /// What a dialog does may have to be read before its main button can be pressed.
    #[gpui::test]
    fn a_main_button_that_comes_later_has_the_keyboard(app: &mut TestAppContext) {
        let kinds = [vec![Kind::Plain, Kind::Main], Vec::new(), Vec::new(), Vec::new()];
        let (page, cx) = open(app, &kinds, (false, false, false));
        let sets = |cx: &mut VisualTestContext, main: bool| {
            page.update(cx, |page, cx| {
                page.up[0] = true;
                page.controls[0][1].there = main;
                cx.notify();
            });
            cx.run_until_parked();
            at(&page, cx)
        };
        assert_eq!(sets(cx, false), (Some(0), None));
        assert_eq!(sets(cx, true), (Some(0), Some(1)));
        cx.simulate_keystrokes("tab");
        assert_eq!(at(&page, cx), (Some(0), Some(0)));
        assert_eq!(sets(cx, true), (Some(0), Some(0)), "where it was put, it stays");
    }

    /// What was on it leaves with it, as large as it was, whatever is said of it by now.
    #[gpui::test]
    fn it_leaves_with_what_was_on_it(app: &mut TestAppContext) {
        let kinds = [vec![Kind::Plain], Vec::new(), Vec::new(), Vec::new()];
        let (page, cx) = open(app, &kinds, (false, false, false));
        let sets = |cx: &mut VisualTestContext, up: bool| {
            page.update(cx, |page, cx| {
                (page.up[0], page.keeps) = (up, true);
                cx.notify();
            });
            cx.run_until_parked();
        };
        sets(cx, true);
        draws(cx, 200);
        let (card, control) = (cx.debug_bounds("card-0"), cx.debug_bounds("0-0"));
        assert!(card.is_some() && control.is_some());
        sets(cx, false);
        assert_eq!((cx.debug_bounds("card-0"), cx.debug_bounds("0-0")), (card, control));
        draws(cx, 30);
        assert!(
            cx.debug_bounds("0-0").is_some_and(|b| b.top() > control.unwrap().top()),
            "it sinks as it goes"
        );
        draws(cx, 100);
        assert_eq!(cx.debug_bounds("card-0"), None);
        let mut held = Held::default();
        held.open(1);
        assert_eq!((*held, held.drawn()), (Some(1), Some(&1)));
        assert_eq!((held.shut().copied(), *held, held.drawn()), (Some(1), None, Some(&1)));
        held.sweep(true);
        assert_eq!(held.drawn(), Some(&1));
        held.sweep(false);
        assert_eq!(held.shut(), None);
        assert_eq!(held.drawn(), None);
    }

    /// The card comes up a little under its place, and what leaves stands where it stood.
    #[gpui::test]
    fn it_comes_and_goes_in_its_place(app: &mut TestAppContext) {
        let (page, cx) = open(app, &vec![Vec::new(); LAYERS + 1], (false, false, false));
        let sets = |cx: &mut VisualTestContext, up: bool| {
            page.update(cx, |page, cx| {
                page.up[0] = up;
                cx.notify();
            });
            cx.run_until_parked();
        };
        let top = |cx: &mut VisualTestContext, of| cx.debug_bounds(of).map(|b| f32::from(b.top()));
        sets(cx, true);
        assert_eq!(top(cx, "card-0"), Some(200. + RISE));
        draws(cx, 60);
        let half_way = top(cx, "card-0").expect("it is drawn");
        assert!(half_way > 200. && half_way < 200. + RISE);
        draws(cx, 80);
        assert_eq!(top(cx, "card-0"), Some(200.));
        let stood = cx.debug_bounds("card-0");
        sets(cx, false);
        assert_eq!(cx.debug_bounds("ground-0"), stood);
        draws(cx, 30);
        sets(cx, true);
        let level = page.read_with(cx, |page, cx| {
            page.dialogs.cards.borrow()[0].motion.at(cx.background_executor().now())
        });
        assert!(level > 0. && level < 1., "it turned round where it was: {level}");
    }
}
