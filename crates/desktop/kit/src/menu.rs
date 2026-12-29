//! A menu: the items of it, which of them is lit, the keys, and the press that opened it. It is told what its
//! items are called and which can be chosen, and tells which one was; whoever draws them knows what they mean.
//!
//! While it is up it hears each key first, so whatever had the keyboard has it when the menu is gone. One with a field
//! to search in leaves the letters to that field, and one that `holds` the keyboard gives it back as it goes.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, AnyWindowHandle, App, Bounds, Div, FocusHandle, InteractiveElement, Keystroke,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, point, px,
};

use crate::drag;
use crate::popup::{self, Down, Place, Popup, Raised};
use crate::toast;

// What closes the thing in front, by whatever key it is bound to: a menu takes it for itself alone.
gpui::actions!(murdock, [CloseWindow]);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: SharedString,
    /// It can be lit and chosen.
    pub on: bool,
}

impl Item {
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self { name: name.into(), on: true }
    }

    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Next,
    Back,
    First,
    Last,
    /// As many on as are in sight.
    Page(usize),
    PageBack(usize),
}

/// Where a key takes the light. It goes round at the ends and over what cannot be chosen, and a page ends there.
fn stepped(lit: Option<usize>, step: Step, items: &[Item]) -> Option<usize> {
    let n = items.len();
    let on = |ix: &usize| items[*ix].on;
    let (step, lit) = match (step, lit.filter(|lit| *lit < n)) {
        (Step::Page(far), Some(lit)) => {
            let to = (lit + far).min(n - 1);
            return (lit + 1..=to).rev().find(on).or_else(|| (to + 1..n).find(on)).or(Some(lit));
        }
        (Step::PageBack(far), Some(lit)) => {
            let to = lit.saturating_sub(far);
            return (to..lit).find(on).or_else(|| (0..to).rev().find(on)).or(Some(lit));
        }
        (Step::Page(_), None) => (Step::First, None),
        (Step::PageBack(_), None) => (Step::Last, None),
        _ => (step, lit),
    };
    let (from, back) = match (step, lit) {
        (Step::Next, Some(lit)) => (lit + 1, false),
        (Step::Back, Some(lit)) => (lit + n - 1, true),
        (Step::Next, None) | (Step::First, _) => (0, false),
        (Step::Back, None) | (Step::Last, _) => (n.wrapping_sub(1), true),
        (Step::Page(_) | Step::PageBack(_), _) => unreachable!("it was taken above"),
    };
    let mut round = (0..n).map(|far| if back { from + n - far } else { from + far } % n.max(1));
    round.find(|ix| items[*ix].on)
}

/// Letters typed sooner than this after the last one go on from it.
const QUIET: Duration = Duration::from_millis(500);

/// What has been typed to find an item.
#[derive(Debug, Clone, Default)]
struct Typed {
    run: String,
    at: Option<Instant>,
}

impl Typed {
    fn so_far(&self, now: Instant) -> &str {
        let fresh = self.at.is_some_and(|at| now.saturating_duration_since(at) < QUIET);
        if fresh { &self.run } else { "" }
    }

    /// Whether `letters` go on spelling an item: then a space is a letter too.
    fn spells(&self, letters: &str, now: Instant, items: &[Item]) -> bool {
        let so_far = self.so_far(now);
        !so_far.is_empty() && find(items, 0, &format!("{so_far}{letters}")).is_some()
    }

    /// The item these letters go to. A run goes on from the lit one, and one letter, the first or the same one
    /// again, goes to the next that starts with it.
    fn hears(&mut self, letters: &str, now: Instant, lit: Option<usize>, items: &[Item]) -> Option<usize> {
        let run = format!("{}{}", self.so_far(now), letters.to_lowercase());
        (self.run, self.at) = (run, Some(now));
        let next = lit.map_or(0, |lit| lit + 1);
        let first = self.run.chars().next()?;
        if self.run.chars().count() > 1
            && let Some(ix) = find(items, lit.unwrap_or(0), &self.run)
        {
            return Some(ix);
        }
        let same = self.run.chars().all(|c| c == first);
        same.then(|| find(items, next, &first.to_string())).flatten()
    }
}

/// The first item from `from` on, and round, that starts with `letters`.
fn find(items: &[Item], from: usize, letters: &str) -> Option<usize> {
    let n = items.len();
    let starts = |ix: &usize| items[*ix].on && items[*ix].name.to_lowercase().starts_with(letters);
    (0..n).map(|far| (from + far) % n).find(starts)
}

/// A press held this long, that has moved, chooses what it is let go over. A quicker one leaves the menu open.
const HELD: Duration = Duration::from_millis(200);

type Picks = Rc<dyn Fn(usize, &mut Window, &mut App)>;

struct State {
    window: AnyWindowHandle,
    /// What hears the letters. The menu is there for as long as that has the keyboard.
    search: Option<FocusHandle>,
    /// Something is written in its field.
    written: bool,
    items: Vec<Item>,
    lit: Option<usize>,
    typed: Typed,
    /// Where the pointer was heard last: one that stands still lights nothing that comes under it.
    pointer: Option<Point<Pixels>>,
    /// The press that opened it, while it is held, and whether it has moved.
    press: Option<(Down, bool)>,
    /// The lit item is to be brought into view.
    show: bool,
    scroll: ScrollHandle,
    rows: Vec<(usize, Bounds<Pixels>)>,
    picks: Picks,
    /// What Cmd or Ctrl held does to an item, if that is something else.
    also: Option<Picks>,
    /// It never has the keyboard. The window knows by this whether the menu is in it.
    here: FocusHandle,
    /// What has the keyboard while it is up, and what had it before, where it `holds` it.
    holds: Option<(FocusHandle, Option<FocusHandle>)>,
    /// A key lit the item that is lit, and not the pointer.
    keyed: bool,
    drawn: bool,
}

impl State {
    /// What it stood in was put away, and it with that.
    fn lost(&self, window: &Window) -> bool {
        self.drawn && !self.here.is_rendered(window)
    }

    /// Something else took the keyboard from its field, and has the keys now.
    fn left(&self, window: &Window, cx: &App) -> bool {
        // Not drawn yet, a field may have handed the keyboard to a part of it that no frame knows.
        let there = |field: &FocusHandle| !field.is_rendered(window) || field.contains_focused(window, cx);
        self.search.as_ref().is_some_and(|field| !there(field))
    }

    fn light(&mut self, lit: Option<usize>) -> bool {
        let was = std::mem::replace(&mut self.lit, lit);
        was != lit
    }

    /// What is drawn now is in the box its items scroll in.
    fn scrolls(&self, window: &Window) -> bool {
        let (view, seen) = (self.scroll.bounds(), window.content_mask().bounds);
        seen.top() >= view.top() - px(1.) && seen.bottom() <= view.bottom() + px(1.)
    }

    fn row_at(&self, at: Point<Pixels>) -> Option<usize> {
        let on = |ix: usize| self.items.get(ix).is_some_and(|item| item.on);
        self.rows.iter().find(|(_, b)| b.contains(&at)).map(|(ix, _)| *ix).filter(|ix| on(*ix))
    }

    /// The pointer moved to `at`. Whether that lit another one.
    fn point(&mut self, at: Point<Pixels>) -> bool {
        if self.pointer.replace(at) == Some(at) {
            return false;
        }
        match self.row_at(at) {
            None if self.search.is_some() => false,
            over => std::mem::take(&mut self.keyed) | self.light(over),
        }
    }
}

thread_local! {
    /// Those that were opened, the last one on top.
    static MENUS: RefCell<Vec<(Popup, Weak<RefCell<State>>)>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone)]
pub struct Menu(Popup, Rc<RefCell<State>>);

/// The menu on top that is up in this window.
fn top(window: &Window) -> Option<Menu> {
    let mine = window.window_handle();
    MENUS.with_borrow_mut(|menus| {
        menus.retain(|(_, menu)| menu.strong_count() > 0);
        let all = menus.iter().rev();
        all.filter_map(|(popup, menu)| Some(Menu(popup.clone(), menu.upgrade()?))).find(|menu| {
            let state = menu.1.borrow();
            menu.is_up() && state.window == mine && !state.lost(window)
        })
    })
}

pub fn up(window: &Window) -> bool {
    top(window).is_some()
}

impl Menu {
    /// It comes up at `place`. `picks` hears which item was chosen, and shuts the menu if that ends it.
    pub fn open(
        place: Place,
        window: &Window,
        cx: &App,
        picks: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        let popup = Popup::open(place, cx);
        let state = Rc::new(RefCell::new(State {
            window: window.window_handle(),
            search: None,
            written: false,
            items: Vec::new(),
            lit: None,
            typed: Typed::default(),
            // by hand: where it was heard last, and no place.
            pointer: Some(window.mouse_position()),
            press: popup::down().map(|down| (down, false)),
            show: true,
            scroll: ScrollHandle::new(),
            rows: Vec::new(),
            picks: Rc::new(picks),
            also: None,
            here: cx.focus_handle(),
            holds: None,
            keyed: crate::control::by_keys(window),
            drawn: false,
        }));
        MENUS.with_borrow_mut(|menus| menus.push((popup.clone(), Rc::downgrade(&state))));
        Self(popup, state)
    }

    /// Another for each that is there at once.
    pub fn key(&self) -> usize {
        Rc::as_ptr(&self.1) as usize
    }

    /// `field` hears the letters. Enter takes the lit item, so one always is.
    pub fn searched(self, field: FocusHandle) -> Self {
        let mut state = self.1.borrow_mut();
        (state.search, state.lit) = (Some(field), Some(0));
        drop(state);
        self
    }

    /// It has the keyboard while it is up, so that a screen reader follows the lit item. Whoever draws its items puts
    /// `keys` on the box that has them all.
    pub fn holds(self, window: &mut Window, cx: &mut App) -> Self {
        let keys = cx.focus_handle();
        self.1.borrow_mut().holds = Some((keys.clone(), window.focused(cx)));
        window.focus(&keys, cx);
        self
    }

    pub fn keys(&self) -> Option<FocusHandle> {
        self.1.borrow().holds.as_ref().map(|(keys, _)| keys.clone())
    }

    /// Gone, it gives the keyboard back, unless what was chosen took it.
    fn gives_back(&self, window: &mut Window, cx: &mut App) {
        if self.is_up() {
            return;
        }
        let Some((keys, had)) = self.1.borrow_mut().holds.take() else { return };
        if keys.is_focused(window) {
            match had {
                Some(had) => window.focus(&had, cx),
                None => window.blur(cx),
            }
        }
    }

    /// Whether the lit item is where the keyboard is, and not only under the pointer.
    pub fn keyed(&self) -> bool {
        self.1.borrow().keyed
    }

    /// `also` hears of the item that was chosen with Cmd or Ctrl held, and leaves the menu open if it likes.
    pub fn also(self, also: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.1.borrow_mut().also = Some(Rc::new(also));
        self
    }

    /// The one that is chosen now is lit as it opens.
    pub fn starts_at(self, chosen: Option<usize>) -> Self {
        if chosen.is_some() {
            self.1.borrow_mut().lit = chosen;
        }
        self
    }

    /// What it lists in this frame. The lit item stays lit wherever it stands now.
    pub fn lists(&self, items: Vec<Item>) {
        let state = &mut *self.1.borrow_mut();
        if let Some(lit) = state.lit {
            let was = state.items.get(lit);
            let stands = was.is_none_or(|was| items.get(lit).is_some_and(|now| now.name == was.name));
            let moved = was.filter(|_| !stands).and_then(|was| items.iter().position(|i| i.name == was.name));
            let lit = moved.unwrap_or(lit).min(items.len().saturating_sub(1));
            let on = |ix: usize| items.get(ix).is_some_and(|item| item.on);
            let kept = Some(lit).filter(|lit| on(*lit));
            let other = || stepped(Some(lit), Step::Next, &items).filter(|_| state.search.is_some());
            state.lit = if items.is_empty() {
                state.lit.filter(|_| state.search.is_some())
            } else {
                kept.or_else(other)
            };
        }
        state.items = items;
    }

    /// The search was changed: the first that is found is lit.
    pub fn wrote(&self, written: bool) {
        let mut state = self.1.borrow_mut();
        (state.written, state.lit, state.show) = (written, Some(0), true);
        state.items.clear();
    }

    pub fn lit(&self) -> Option<usize> {
        self.1.borrow().lit
    }

    pub fn is_up(&self) -> bool {
        self.0.is_up()
    }

    /// It leaves. From here on it hears nothing.
    pub fn shut(&self, cx: &App) {
        self.0.shut(cx);
    }

    /// For the box its items scroll in.
    pub fn scroll(&self) -> ScrollHandle {
        self.1.borrow().scroll.clone()
    }

    pub fn place(&self) -> Place {
        self.0.place()
    }

    /// It is laid out now, before its items.
    pub(crate) fn is_drawn(&self, window: &Window, cx: &App) {
        let mut state = self.1.borrow_mut();
        if state.lost(window) {
            self.0.drop();
        }
        state.drawn = true;
        state.rows.clear();
        if state.left(window, cx) {
            self.shut(cx);
        }
    }

    /// `el`, drawn as the item at `ix`. A click chooses it.
    pub fn item<E: StatefulInteractiveElement + ParentElement + Styled>(&self, ix: usize, el: E) -> E {
        let menu = self.clone();
        self.stands(ix, el)
            .on_click(move |ev, window, cx| menu.pick(ix, ev.modifiers().secondary(cx), window, cx))
    }

    /// The same for one whose click somebody else hears, as `order` does.
    pub fn stands<E: ParentElement + Styled>(&self, ix: usize, el: E) -> E {
        let menu = self.clone();
        let seen = canvas(move |bounds, window, _| menu.drawn(ix, bounds, window), |_, _, _, _| ());
        el.relative().child(seen.absolute().inset_0())
    }

    fn drawn(&self, ix: usize, bounds: Bounds<Pixels>, window: &mut Window) {
        let mut state = self.1.borrow_mut();
        state.rows.push((ix, bounds.intersect(&window.content_mask().bounds)));
        let (view, offset) = (state.scroll.bounds(), state.scroll.offset());
        if state.lit != Some(ix) || !state.show || view.size.height <= px(0.) {
            return;
        }
        state.show = false;
        // One that stands beside the others scrolls nothing.
        if !state.scrolls(window) {
            return;
        }
        let by = (view.top() - bounds.top()).max(px(0.)) - (bounds.bottom() - view.bottom()).max(px(0.));
        if by != px(0.) {
            state.scroll.set_offset(point(offset.x, (offset.y + by).min(px(0.))));
            window.on_next_frame(|window, _| window.refresh());
        }
    }

    /// `also`: Cmd or Ctrl was held.
    fn pick(&self, ix: usize, also: bool, window: &mut Window, cx: &mut App) {
        let picks = {
            let state = self.1.borrow();
            let on = self.is_up() && state.items.get(ix).is_some_and(|item| item.on);
            let also = state.also.as_ref().filter(|_| also);
            on.then(|| also.unwrap_or(&state.picks).clone())
        };
        if let Some(picks) = picks {
            picks(ix, window, cx);
            self.gives_back(window, cx);
            window.refresh();
        }
    }

    /// It in the window. `ground` is what it stands on, as an empty box, and `card` what is on that.
    pub fn hang(&self, ground: Div, card: Div) -> AnyElement {
        let menu = self.clone();
        let hears = canvas(|_, _, _| (), move |_, _, window, _| menu.listen(window));
        let hears = hears.absolute().size_0();
        let here = div().absolute().size_0().track_focus(&self.1.borrow().here);
        let card = card.child(hears).child(here);
        Raised::menu(self, ground, card).layer(popup::LAYER)
    }

    fn listen(&self, window: &mut Window) {
        if !self.is_up() {
            return;
        }
        let (down, over, up) = (self.clone(), self.clone(), self.clone());
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
            let beside = !down.0.card().contains(&ev.position) && !toast::over(ev.position, window);
            if phase.capture() && beside && down.on_top(window) {
                down.shut(cx);
                down.gives_back(window, cx);
                window.refresh();
                cx.stop_propagation();
            }
        });
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, _| {
            if phase.capture() && !drag::held() && over.on_top(window) && over.moved(ev, window) {
                window.refresh();
            }
        });
        window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
            if phase.capture() && up.on_top(window) {
                up.let_go(ev, window, cx);
            }
        });
    }

    fn on_top(&self, window: &Window) -> bool {
        top(window).is_some_and(|top| Rc::ptr_eq(&top.1, &self.1))
    }

    fn moved(&self, ev: &MouseMoveEvent, window: &Window) -> bool {
        let state = &mut *self.1.borrow_mut();
        if drag::hovers(ev) {
            state.press = None;
        }
        if let Some((down, moved)) = &mut state.press {
            *moved |= (ev.position - down.at).magnitude() >= drag::SHAKES as f64;
        }
        !toast::over(ev.position, window) && state.point(ev.position)
    }

    /// The press that opened it is let go: over an item it chooses that, and past the menu it closes it.
    fn let_go(&self, ev: &MouseUpEvent, window: &mut Window, cx: &mut App) {
        let (slid, over, outside) = {
            let state = &mut *self.1.borrow_mut();
            let press = state.press.take_if(|(down, _)| down.button == ev.button);
            let Some((down, moved)) = press else { return };
            let held = cx.background_executor().now().saturating_duration_since(down.since) >= HELD;
            let toast = toast::over(ev.position, window);
            let inside = toast || self.0.card().contains(&ev.position) || self.place().covers(ev.position);
            (moved && held, state.row_at(ev.position).filter(|_| !toast), !inside)
        };
        if !slid {
            return;
        }
        cx.stop_propagation();
        match over {
            Some(ix) => self.pick(ix, ev.modifiers.secondary(cx), window, cx),
            None if outside => self.shut(cx),
            None => {}
        }
        self.gives_back(window, cx);
        window.refresh();
    }
}

/// What a key does to a menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    /// The key is somebody else's.
    Nothing,
    /// It is the menu's and does nothing.
    Stops,
    Lights(Option<usize>),
    Picks(usize),
    /// The same with Cmd or Ctrl held.
    Also(usize),
    Shuts,
    /// The key is somebody else's, and the menu makes way for what it does.
    MakesWay,
}

impl State {
    /// `again`: it is held, and repeats.
    fn hears(&mut self, key: &Keystroke, again: bool, now: Instant, mac: bool) -> Does {
        let held = key.modifiers;
        let chord = held.control || held.platform || held.alt || held.function;
        let steps = mac && held.control && !(held.platform || held.alt || held.function || held.shift);
        let also = if mac { held.platform && !held.control } else { held.control && !held.platform };
        let also = also && self.also.is_some() && !(held.alt || held.function || held.shift);
        let step = match key.key.as_str() {
            "n" if steps => Step::Next,
            "p" if steps => Step::Back,
            "enter" if also => {
                return match self.chooses(again) {
                    Does::Picks(ix) => Does::Also(ix),
                    does => does,
                };
            }
            _ if chord && self.search.is_some() => return Does::Nothing,
            _ if chord => return Does::MakesWay,
            "down" => Step::Next,
            "up" => Step::Back,
            "home" if !self.written => Step::First,
            "end" if !self.written => Step::Last,
            "pagedown" => Step::Page(self.page()),
            "pageup" => Step::PageBack(self.page()),
            // Tab goes on from what the menu was opened by, and a field's from nowhere.
            "tab" if self.search.is_none() => return Does::MakesWay,
            "escape" | "tab" => return Does::Shuts,
            "enter" => return self.chooses(again),
            "space" if self.search.is_none() && !self.typed.spells(" ", now, &self.items) => {
                return self.chooses(again);
            }
            _ if self.search.is_some() => return Does::Nothing,
            named => {
                let letters = key.key_char.as_deref().unwrap_or(match named {
                    "space" => " ",
                    named => named,
                });
                let one = letters.chars().count() == 1 && !letters.chars().any(char::is_control);
                let found = one.then(|| self.typed.hears(letters, now, self.lit, &self.items)).flatten();
                return found.map_or(Does::Stops, |ix| Does::Lights(Some(ix)));
            }
        };
        self.typed = Typed::default();
        if self.items.is_empty() {
            return Does::Stops;
        }
        Does::Lights(stepped(self.lit, step, &self.items))
    }

    /// How many whole items are in sight, less the one that stays there.
    fn page(&self) -> usize {
        let high = self.rows.iter().map(|(_, row)| row.size.height).fold(px(0.), Pixels::max);
        let seen = self.scroll.bounds().size.height;
        if high > px(0.) { ((seen / high) as usize).saturating_sub(1).max(1) } else { 1 }
    }

    fn chooses(&self, again: bool) -> Does {
        let on = |ix: &usize| self.items.get(*ix).is_some_and(|item| item.on);
        self.lit.filter(|ix| !again && on(ix)).map_or(Does::Stops, Does::Picks)
    }
}

/// The menu on top hears a key before anybody else. Whether it was the menu's.
pub(crate) fn heard(key: &Keystroke, again: bool, window: &mut Window, cx: &mut App) -> bool {
    let Some(menu) = top(window) else { return false };
    let now = cx.background_executor().now();
    let bound = cx.key_bindings().borrow().all_bindings_for_input(std::slice::from_ref(key));
    let does = match bound.iter().any(|b| b.action().partial_eq(&CloseWindow)) {
        true => Does::Shuts,
        false => menu.1.borrow_mut().hears(key, again, now, cfg!(target_os = "macos")),
    };
    match does {
        Does::Nothing => return false,
        Does::Stops => return true,
        Does::Lights(lit) => {
            let mut state = menu.1.borrow_mut();
            (state.lit, state.show, state.keyed) = (lit, true, true);
        }
        Does::Picks(ix) => menu.pick(ix, false, window, cx),
        Does::Also(ix) => menu.pick(ix, true, window, cx),
        Does::Shuts | Does::MakesWay => {
            menu.shut(cx);
            menu.gives_back(window, cx);
        }
    }
    window.refresh();
    does != Does::MakesWay
}

impl AsRef<Popup> for Menu {
    fn as_ref(&self) -> &Popup {
        &self.0
    }
}

/// A menu and what it is about.
pub type Shown<T> = popup::Shown<T, Menu>;

impl<T> Shown<T> {
    pub fn menu(&self) -> Option<&Menu> {
        self.raised()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{draws, edge};
    use gpui::{
        Context, IntoElement, KeyDownEvent, KeyUpEvent, Modifiers, MouseButton, Render, Subscription,
        TestAppContext, VisualTestContext, prelude::*, size,
    };
    use proptest::prelude::*;

    fn named() -> impl Strategy<Value = Item> {
        ("[abA][ab ]{0,3}", prop::bool::weighted(0.8)).prop_map(|(name, on)| Item::new(name).on(on))
    }

    fn listed(most: usize) -> impl Strategy<Value = Vec<Item>> {
        prop::collection::vec(named(), 0..most)
    }

    /// One after the other and round, the first of them that fits.
    fn round(n: usize, from: usize, back: bool, fits: impl Fn(usize) -> bool) -> Option<usize> {
        let mut at = from;
        for _ in 0..n {
            if fits(at) {
                return Some(at);
            }
            at = match back {
                true => at.checked_sub(1).unwrap_or(n - 1),
                false => (at + 1) % n,
            };
        }
        None
    }

    /// The rules of the keys and the letters on paper, for a menu without a field.
    #[derive(Debug, Clone, Default)]
    struct Paper {
        lit: Option<usize>,
        run: String,
        last: u64,
    }

    impl Paper {
        fn steps(&mut self, key: &str, items: &[Item]) {
            let n = items.len();
            self.run.clear();
            if n == 0 {
                self.lit = None;
                return;
            }
            if let ("pagedown" | "pageup", Some(at)) = (key, self.lit) {
                // The farthest a page goes from `at`, or else the next beyond, and never round the end.
                let far = |ix: &usize| ix.abs_diff(at);
                let ahead =
                    (0..n).filter(|ix| items[*ix].on && if key == "pageup" { *ix < at } else { *ix > at });
                let (within, beyond): (Vec<_>, Vec<_>) = ahead.partition(|ix| far(ix) <= PAGE);
                let to = within.into_iter().max_by_key(far).or(beyond.into_iter().min_by_key(far));
                self.lit = to.or(self.lit);
                return;
            }
            let key = match key {
                "pagedown" => "home",
                "pageup" => "end",
                key => key,
            };
            let (from, back) = match (key, self.lit) {
                ("down", Some(at)) => ((at + 1) % n, false),
                ("down", None) | ("home", _) => (0, false),
                ("up", Some(at)) => ((at + n - 1) % n, true),
                _ => (n - 1, true),
            };
            self.lit = round(n, from, back, |ix| items[ix].on);
        }

        fn spelt(&self, run: &str, from: usize, items: &[Item]) -> Option<usize> {
            let starts = |ix: usize| items[ix].on && items[ix].name.to_lowercase().starts_with(run);
            round(items.len(), from % items.len().max(1), false, starts)
        }

        fn types(&mut self, letter: &str, now: u64, items: &[Item]) {
            if now - self.last >= 500 {
                self.run.clear();
            }
            self.last = now;
            self.run.push_str(letter);
            let on = self.spelt(&self.run, self.lit.unwrap_or(0), items).filter(|_| self.run.len() > 1);
            let again = self.run.chars().all(|c| self.run.starts_with(c));
            let next = || self.spelt(&self.run[..1], self.lit.map_or(0, |at| at + 1), items);
            self.lit = on.or_else(|| next().filter(|_| again)).or(self.lit);
        }
    }

    fn menu(items: &[Item], search: bool) -> Menu {
        let mut app = TestAppContext::single();
        let cx = app.add_empty_window();
        let menu = cx.update(|window, cx| Menu::open(Place::At(Point::default()), window, cx, |_, _, _| {}));
        menu.lists(items.to_vec());
        let menu = if search { menu.searched(cx.update(|_, cx| cx.focus_handle())) } else { menu };
        menu.lists(items.to_vec());
        menu
    }

    /// With no row drawn a page is one item.
    const PAGE: usize = 1;

    fn state(items: &[Item], search: bool) -> State {
        Rc::into_inner(menu(items, search).1).expect("one holds it").into_inner()
    }

    fn key(name: &'static str) -> Keystroke {
        let parsed = Keystroke::parse(name).expect("a key");
        let letter = (name.len() == 1).then(|| name.to_string());
        Keystroke { key_char: letter.or_else(|| (name == "space").then(|| " ".into())), ..parsed }
    }

    const KEYS: [&str; 17] = [
        "down", "up", "home", "end", "a", "b", "space", "enter", "down", "up", "ctrl-n", "ctrl-p", "ctrl-c",
        "x", "left", "pagedown", "pageup",
    ];

    proptest! {
        #![proptest_config(ProptestConfig { cases: 512, failure_persistence: None, ..Default::default() })]

        /// The law of the keys and the letters: whatever is typed, however slowly, the lit item is the one the
        /// rules say, it is never one that is off, and only the lit one is chosen, once for a key that is held.
        #[test]
        fn the_keys_light_and_choose_as_on_paper(
            items in listed(9), mac: bool,
            keys in prop::collection::vec((0..KEYS.len(), prop::bool::weighted(0.15), 0..700u64), 1..24),
        ) {
            let start = Instant::now();
            let (mut state, mut paper, mut ms) = (state(&items, false), Paper::default(), 0);
            for (ix, again, wait) in keys {
                ms += wait;
                let now = start + Duration::from_millis(ms);
                let spells = ms - paper.last < 500 && !paper.run.is_empty()
                    && paper.spelt(&format!("{} ", paper.run), 0, &items).is_some();
                let does = state.hears(&key(KEYS[ix]), again, now, mac);
                let want = match KEYS[ix] {
                    "down" | "up" | "home" | "end" | "pagedown" | "pageup" => { paper.steps(KEYS[ix], &items); None }
                    "ctrl-n" if mac => { paper.steps("down", &items); None }
                    "ctrl-p" if mac => { paper.steps("up", &items); None }
                    "ctrl-n" | "ctrl-p" | "ctrl-c" => Some(Does::MakesWay),
                    "space" if spells => { paper.types(" ", ms, &items); None }
                    "space" | "enter" => Some(match paper.lit {
                        Some(lit) if !again => Does::Picks(lit),
                        _ => Does::Stops,
                    }),
                    "left" => Some(Does::Stops),
                    letter => { paper.types(letter, ms, &items); None }
                };
                if let Does::Lights(lit) = does {
                    state.lit = lit;
                }
                match want {
                    Some(want) => prop_assert_eq!(does, want, "{}", KEYS[ix]),
                    None => prop_assert!(matches!(does, Does::Lights(_) | Does::Stops)),
                }
                prop_assert_eq!(state.lit, paper.lit, "after {} at {}", KEYS[ix], ms);
                prop_assert!(paper.lit.is_none_or(|lit| items[lit].on));
            }
            prop_assert_eq!(state.hears(&key("escape"), false, start, mac), Does::Shuts);
            prop_assert_eq!(state.hears(&key("tab"), false, start, mac), Does::MakesWay);
        }

        /// One with a field: the letters are the field's, and Enter always has an item to take if there is any.
        #[test]
        fn a_searched_one_leaves_the_letters_to_its_field(
            items in listed(9), written: bool, also: bool, mac: bool,
            keys in prop::collection::vec(0..KEYS.len(), 1..24),
        ) {
            let mut state = state(&items, true);
            state.written = written;
            state.also = also.then(|| Rc::new(|_, _: &mut Window, _: &mut App| {}) as Picks);
            for ix in keys {
                let does = state.hears(&key(KEYS[ix]), false, Instant::now(), false);
                match KEYS[ix] {
                    "down" | "up" | "pagedown" | "pageup" => prop_assert!(does != Does::Nothing),
                    "home" | "end" => prop_assert_eq!(does == Does::Nothing, written),
                    "enter" => {
                        let lit = state.lit.filter(|_| !items.is_empty());
                        prop_assert_eq!(does, lit.map_or(Does::Stops, Does::Picks))
                    }
                    _ => prop_assert_eq!(does, Does::Nothing),
                }
                if let Does::Lights(lit) = does {
                    state.lit = lit;
                }
                // With Cmd or Ctrl held Enter does the other thing to it, where there is one.
                for (held, theirs) in [("ctrl-enter", !mac), ("cmd-enter", mac), ("ctrl-shift-enter", false)] {
                    let lit = state.lit.filter(|_| !items.is_empty()).map_or(Does::Stops, Does::Also);
                    let want = if also && theirs { lit } else { Does::Nothing };
                    prop_assert_eq!(state.hears(&key(held), false, Instant::now(), mac), want, "{}", held);
                }
                prop_assert!(items.is_empty() || state.lit.is_some() == items.iter().any(|i| i.on));
                prop_assert!(items.is_empty() || state.lit.is_none_or(|lit| items[lit].on));
            }
        }

        /// The light goes with its item, wherever that comes to stand. Gone, it leaves the light where it was.
        #[test]
        fn the_light_goes_with_its_item(
            n in 1..8usize, lit: prop::sample::Index, other in prop::collection::vec(0..12usize, 0..8),
        ) {
            let items = |of: &[usize]| of.iter().map(|n| Item::new(n.to_string())).collect::<Vec<_>>();
            let was: Vec<usize> = (0..n).collect();
            let mut now = other;
            now.sort_unstable_by_key(|n| n * 7 % 12);
            now.dedup();
            let menu = menu(&items(&was), true);
            let lit = lit.index(n);
            menu.1.borrow_mut().lit = Some(lit);
            menu.lists(items(&now));
            let want = now.iter().position(|n| *n == lit).or_else(|| now.len().checked_sub(1).map(|end| lit.min(end)));
            prop_assert_eq!(menu.lit().filter(|_| !now.is_empty()), want);
        }
    }

    const ROW: f32 = 20.;
    const WIDE: f32 = 120.;

    /// A page with a button that opens a menu, which counts what reaches it.
    struct Page {
        items: Vec<Item>,
        /// The last item stands under the box the others scroll in.
        foot: bool,
        /// The menu's search, and the part of it that takes the keyboard.
        field: Option<[FocusHandle; 2]>,
        trigger: Bounds<Pixels>,
        spot: popup::Spot,
        menu: Shown<()>,
        /// The menu has the keyboard while it is up.
        holds: bool,
        raised: usize,
        picked: Vec<usize>,
        presses: usize,
        /// The same, heard by what asks the window and not its place in it.
        unplaced: usize,
        moves: usize,
        keys: usize,
        focus: FocusHandle,
        _watch: Subscription,
    }

    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            edge::new_frame();
            self.menu.sweep(cx);
            if let Some([_, part]) = self.field.as_ref().filter(|[field, _]| field.is_focused(window)) {
                window.focus(part, cx);
            }
            let raise = cx.listener(|page, _: &gpui::ClickEvent, window, cx| {
                let me = cx.entity();
                let picks = move |ix, _: &mut Window, cx: &mut App| {
                    me.update(cx, |page: &mut Page, cx| {
                        page.picked.push(ix);
                        page.menu.shut(cx);
                    })
                };
                let menu = Menu::open(popup::pressed(window), window, cx, picks);
                let menu = match &page.field {
                    Some([field, _]) => {
                        window.focus(field, cx);
                        menu.searched(field.clone())
                    }
                    None => menu,
                };
                let menu = if page.holds { menu.holds(window, cx) } else { menu };
                menu.lists(page.items.clone());
                page.raised += 1;
                page.menu.open(menu, (), cx);
                cx.notify();
            });
            let Bounds { origin, size } = self.trigger;
            let button =
                div().id("opens").absolute().left(origin.x).top(origin.y).w(size.width).h(size.height);
            let menu = self.menu.drawn(cx).map(|(menu, ())| {
                let mut rows: Vec<_> = (0..self.items.len())
                    .map(|ix| {
                        let row = div().id(ix).h(px(ROW)).w(px(WIDE)).flex_none();
                        menu.item(ix, row.debug_selector(move || format!("item-{ix}")))
                    })
                    .collect();
                let foot = self.foot.then(|| rows.pop()).flatten();
                // scrolls: a menu of the tests.
                let list = div().id("list").flex().flex_col().min_h_0().overflow_y_scroll();
                let list = list.track_scroll(&menu.scroll()).children(rows);
                let list = list.when_some(menu.keys(), |list, keys| list.track_focus(&keys));
                let field = self.field.as_ref().map(|[field, part]| {
                    div().track_focus(field).child(div().size(px(1.)).track_focus(part))
                });
                menu.hang(div(), div().flex().flex_col().p_1().children(field).child(list).children(foot))
            });
            let me = cx.entity();
            let unplaced = gpui::canvas(
                |_, _, _| (),
                move |_, (), window, _| {
                    window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                        if phase.bubble() {
                            me.update(cx, |page, _| page.unplaced += 1)
                        }
                    })
                },
            );
            div()
                .size_full()
                .track_focus(&self.focus)
                .child(edge::watch())
                .child(unplaced)
                .on_mouse_down(MouseButton::Left, cx.listener(|page, _, _, _| page.presses += 1))
                .on_mouse_move(cx.listener(|page, _, _, _| page.moves += 1))
                .capture_key_down(
                    cx.listener(|page, ev: &KeyDownEvent, _, _| page.keys += usize::from(!drag::stopped(ev))),
                )
                .capture_key_up(|ev, _, _| drag::key_up(ev))
                .child(popup::raises(button, &self.spot, 0., gpui::black(), || true, raise))
                .children(menu)
        }
    }

    fn page(items: Vec<Item>, trigger: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Page>) -> Page {
        Page {
            items,
            foot: false,
            field: None,
            trigger,
            spot: Default::default(),
            menu: Default::default(),
            holds: false,
            raised: 0,
            picked: Vec::new(),
            presses: 0,
            unplaced: 0,
            moves: 0,
            keys: 0,
            focus: cx.focus_handle(),
            _watch: drag::watch(window, cx),
        }
    }

    fn open(
        app: &mut TestAppContext,
        items: Vec<Item>,
        trigger: Bounds<Pixels>,
        window: gpui::Size<Pixels>,
        still: bool,
    ) -> (gpui::Entity<Page>, &mut VisualTestContext) {
        drag::forget();
        MENUS.take();
        app.update(|cx| cx.set_reduce_motion(still));
        let (page, cx) = app.add_window_view(|window, cx| page(items, trigger, window, cx));
        cx.simulate_resize(window);
        let focus = page.read_with(cx, |p, _| p.focus.clone());
        cx.update(|window, cx| {
            window.activate_window();
            window.focus(&focus, cx);
        });
        draws(cx, 0);
        (page, cx)
    }

    fn row(cx: &mut VisualTestContext, ix: usize) -> Option<Bounds<Pixels>> {
        cx.debug_bounds(Box::leak(format!("item-{ix}").into_boxed_str()))
    }

    fn quits(cx: &mut VisualTestContext) {
        cx.update(|_, cx| cx.quit());
        cx.run_until_parked();
    }

    #[derive(Debug, Clone, Copy)]
    enum Where {
        Trigger,
        Item(usize),
        Away,
    }

    #[derive(Debug, Clone, Copy)]
    enum Act {
        Press(Where),
        Move(Where),
        Release,
        Key(&'static str),
        KeyUp,
        Wait(u64),
    }

    fn act() -> impl Strategy<Value = Act> {
        let place = || prop_oneof![2 => Just(Where::Trigger), 4 => (0..6usize).prop_map(Where::Item), 1 => Just(Where::Away)];
        let keys = prop::sample::select(vec!["down", "up", "enter", "enter", "space", "escape", "tab", "q"]);
        prop_oneof![
            4 => place().prop_map(Act::Press),
            4 => place().prop_map(Act::Move),
            5 => Just(Act::Release),
            4 => keys.prop_map(Act::Key),
            2 => Just(Act::KeyUp),
            3 => prop_oneof![1..60u64, 200..400u64].prop_map(Act::Wait),
        ]
    }

    /// What the page and its menu are, on paper.
    #[derive(Debug, Default)]
    struct Model {
        up: bool,
        lit: Option<usize>,
        pointer: (f32, f32),
        /// The button is down: on what, since when, and whether that press opened the menu that is up.
        down: Option<(Where, u64, bool)>,
        slid: bool,
        /// The key that is down, and whether a menu took it.
        key: Option<(&'static str, bool)>,
        now: u64,
        raised: usize,
        picked: Vec<usize>,
        presses: usize,
        /// Those on the menu itself.
        inside: usize,
        keys: usize,
    }

    const TRIGGER: (f32, f32) = (30., 20.);

    impl Model {
        fn point(&self, at: Where) -> (f32, f32) {
            match at {
                Where::Trigger => TRIGGER,
                // grid: under the button, the gap and the menu's own edge.
                Where::Item(ix) => (60., 30. + popup::GAP + 4. + ROW * ix as f32 + ROW / 2.),
                Where::Away => (500., 400.),
            }
        }

        fn over(&self, items: &[Item]) -> Option<usize> {
            let on = |ix: &usize| self.point(Where::Item(*ix)) == self.pointer;
            (0..items.len()).find(on).filter(|_| self.up)
        }

        fn goes(&mut self, to: Where, items: &[Item]) {
            let to = self.point(to);
            if to != self.pointer {
                self.pointer = to;
                self.slid |= self.down.is_some();
                if self.up {
                    self.lit = self.over(items).filter(|ix| items[*ix].on);
                }
            }
        }

        fn picks(&mut self, ix: usize) {
            self.picked.push(ix);
            self.up = false;
        }

        fn does(&mut self, act: Act, items: &[Item]) {
            match act {
                Act::Wait(ms) => self.now += ms,
                Act::Move(to) => self.goes(to, items),
                Act::Press(to) => {
                    if self.down.is_some() {
                        return;
                    }
                    self.goes(to, items);
                    self.slid = false;
                    let (was, on) = (self.up, self.over(items));
                    let opens = !was && matches!(to, Where::Trigger);
                    if opens {
                        (self.up, self.lit, self.raised) = (true, None, self.raised + 1);
                    } else if was && on.is_none() {
                        self.up = false;
                    } else if was {
                        self.inside += 1;
                    } else {
                        self.presses += 1;
                    }
                    // A press that a menu had begins nothing once that is gone.
                    let on = on.map_or(Where::Away, Where::Item);
                    self.down = Some((if opens { Where::Trigger } else { on }, self.now, opens));
                }
                Act::Release => {
                    let Some((on, since, opened)) = self.down.take() else { return };
                    let slid = std::mem::take(&mut self.slid);
                    let over = self.over(items);
                    if !self.up {
                        return;
                    }
                    if opened && slid && self.now - since >= 200 {
                        let outside = over.is_none() && self.pointer != TRIGGER;
                        match over.filter(|ix| items[*ix].on) {
                            Some(ix) => self.picks(ix),
                            None if outside => self.up = false,
                            None => {}
                        }
                    } else if let (Where::Item(a), Some(b)) = (on, over)
                        && a == b
                        && items[b].on
                    {
                        self.picks(b)
                    }
                }
                Act::KeyUp => self.key = None,
                Act::Key(key) => {
                    let again = self.key.is_some_and(|(was, _)| was == key);
                    let taken = self.up && key != "tab" || again && self.key.is_some_and(|(_, taken)| taken);
                    self.key = Some((key, taken));
                    if !self.up {
                        // Escape ends what a button does that is down and has moved, and is not told on.
                        self.keys += usize::from(!taken && !(key == "escape" && self.slid));
                        return;
                    }
                    let mut paper = Paper { lit: self.lit, ..Default::default() };
                    match key {
                        "down" | "up" => {
                            paper.steps(key, items);
                            self.lit = paper.lit;
                        }
                        "escape" => self.up = false,
                        // It is somebody else's too.
                        "tab" => {
                            self.up = false;
                            self.keys += 1;
                        }
                        "enter" | "space" if !again => self.lit.into_iter().for_each(|ix| self.picks(ix)),
                        _ => {}
                    }
                }
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 600, failure_persistence: None, ..Default::default() })]

        /// The law of a menu in its window: whatever is pressed, held, slid, let go, typed and waited for, it is up
        /// when the rules say so, has lit what they say and chose what they say, and the page under it hears
        /// nothing while it is up and everything from the moment it leaves.
        #[test]
        fn a_menu_does_as_on_paper(
            on in prop::collection::vec(prop::bool::weighted(0.8), 6), still: bool,
            acts in prop::collection::vec(act(), 1..24),
        ) {
            // No name starts with the letter that is typed.
            let items: Vec<Item> = on.iter().map(|on| Item::new("z").on(*on)).collect();
            let mut app = TestAppContext::single();
            let trigger = Bounds { origin: point(px(10.), px(10.)), size: size(px(40.), px(20.)) };
            let (page, cx) = open(&mut app, items.clone(), trigger, size(px(600.), px(500.)), still);
            let mut model = Model { pointer: (-1., -1.), ..Default::default() };
            for act in acts {
                let free = model.down.is_none();
                let (was, up) = (model.key, model.up);
                let moves = page.read_with(cx, |p, _| p.moves);
                model.does(act, &items);
                let button = (!free).then_some(MouseButton::Left);
                let at = point(px(model.pointer.0), px(model.pointer.1));
                match act {
                    Act::Wait(ms) => draws(cx, ms),
                    Act::Move(_) => cx.simulate_mouse_move(at, button, Modifiers::none()),
                    Act::Press(_) if free => {
                        cx.simulate_mouse_move(at, None, Modifiers::none());
                        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
                    }
                    Act::Release if !free => cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none()),
                    Act::Press(_) | Act::Release => {}
                    Act::Key(name) => cx.simulate_event(KeyDownEvent {
                        keystroke: key(name),
                        is_held: false,
                        prefer_character_input: false,
                    }),
                    Act::KeyUp => {
                        if let Some((was, _)) = was {
                            cx.simulate_event(KeyUpEvent { keystroke: key(was) });
                        }
                    }
                }
                cx.run_until_parked();
                draws(cx, 0);
                page.read_with(cx, |p, _| {
                    let got = (p.menu.is_up(), p.raised, p.picked.clone(), p.presses, p.keys);
                    let m = &model;
                    let want = (m.up, m.raised, m.picked.clone(), m.presses, m.keys);
                    prop_assert_eq!(got, want, "after {:?}", act);
                    prop_assert_eq!(p.unplaced, m.presses + m.inside, "after {:?}", act);
                    if let Act::Move(_) = act
                        && (up || free)
                    {
                        prop_assert_eq!(p.moves > moves, !up, "behind a menu nothing lights up");
                    }
                    prop_assert!(!m.up || p.menu.menu().and_then(Menu::lit) == m.lit, "{:?} {:?}", act, m);
                    Ok(())
                })?;
            }
            draws(cx, 300);
            let there = page.read_with(cx, |p, cx| p.menu.drawn(cx).is_some());
            prop_assert_eq!(there, model.up, "and what has left is gone");
            quits(cx);
        }

        /// Whatever the window's size, the place and the items, all of the menu is in the window and the keys bring
        /// each item into view.
        #[test]
        fn each_item_comes_into_view(
            (w, h) in (60f32..900., 60f32..700.), (x, y) in (0f32..1., 0f32..1.), n in 1..50usize,
            keys in prop::collection::vec(prop::sample::select(vec!["down", "up", "end", "home"]), 1..12),
            foot: bool,
        ) {
            let items: Vec<Item> = (0..n).map(|n| Item::new(n.to_string())).collect();
            let mut app = TestAppContext::single();
            let trigger = Bounds { origin: point(px(x * (w - 20.)), px(y * (h - 10.))), size: size(px(20.), px(10.)) };
            let (page, cx) = open(&mut app, items.clone(), trigger, size(px(w), px(h)), true);
            page.update(cx, |p, _| p.foot = foot);
            cx.simulate_mouse_down(trigger.center(), MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_up(trigger.center(), MouseButton::Left, Modifiers::none());
            let mut paper = Paper::default();
            for name in keys {
                let scrolled = page.read_with(cx, |p, _| p.menu.menu().expect("it is up").scroll().offset());
                cx.simulate_keystrokes(name);
                (0..3).for_each(|_| draws(cx, 16));
                paper.steps(name, &items);
                let (card, lit, offset) = page.read_with(cx, |p, _| {
                    let menu = p.menu.menu().expect("it is up");
                    (menu.0.card(), menu.lit(), menu.scroll().offset())
                });
                prop_assert_eq!(lit, paper.lit);
                if foot && lit == Some(n - 1) {
                    prop_assert_eq!(offset, scrolled, "the one beside them scrolls nothing");
                    continue;
                }
                let seen = row(cx, lit.expect("one is lit")).expect("it is drawn");
                let window = Bounds { origin: Point::default(), size: size(px(w), px(h)) };
                prop_assert!(card.left() >= window.left() && card.right() <= window.right(), "{card:?}");
                prop_assert!(card.top() >= window.top() && card.bottom() <= window.bottom(), "{card:?}");
                prop_assert!(seen.top() >= card.top() && seen.bottom() <= card.bottom(), "{seen:?} in {card:?}");
            }
            quits(cx);
        }
    }

    /// What takes the keyboard from a menu's field has the keys from then on, and the menu goes.
    #[gpui::test]
    fn one_whose_field_lost_the_keyboard_hears_nothing(app: &mut TestAppContext) {
        let trigger = Bounds { origin: Point::default(), size: size(px(40.), px(20.)) };
        let items = vec![Item::new("a"), Item::new("b")];
        let (page, cx) = open(app, items, trigger, size(px(600.), px(500.)), true);
        page.update(cx, |p, cx| p.field = Some([cx.focus_handle(), cx.focus_handle()]));
        cx.simulate_click(trigger.center(), Modifiers::none());
        cx.simulate_keystrokes("down");
        let menu = page.read_with(cx, |p, _| p.menu.menu().cloned()).expect("it is up");
        assert_eq!((menu.is_up(), menu.lit()), (true, Some(1)));
        let focus = page.read_with(cx, |p, _| p.focus.clone());
        cx.update(|window, cx| window.focus(&focus, cx));
        cx.simulate_keystrokes("enter");
        assert_eq!(
            page.read_with(cx, |p, _| (p.picked.len(), p.keys)),
            (0, 1),
            "the page's, with no frame between"
        );
        draws(cx, 0);
        assert!(!menu.is_up());
    }

    /// However it goes, what had the keyboard has it again, and a key the menu makes way for is heard there.
    #[gpui::test]
    fn one_that_holds_the_keyboard_gives_it_back(app: &mut TestAppContext) {
        let trigger = Bounds { origin: Point::default(), size: size(px(40.), px(20.)) };
        let items = vec![Item::new("a"), Item::new("b")];
        let (page, cx) = open(app, items, trigger, size(px(600.), px(500.)), true);
        page.update(cx, |p, _| p.holds = true);
        let focus = page.read_with(cx, |p, _| p.focus.clone());
        for (way, keys, picked) in [
            ("escape", 0, 0),
            ("tab", 1, 0),
            ("shift-tab", 2, 0),
            ("down enter", 2, 1),
            ("a press beside it", 2, 1),
        ] {
            cx.simulate_click(trigger.center(), Modifiers::none());
            draws(cx, 0);
            let menu = page.read_with(cx, |p, _| p.menu.menu().cloned()).expect("it is up");
            let holds = |cx: &mut VisualTestContext| {
                cx.update(|window, _| menu.keys().is_some_and(|k| k.is_focused(window)))
            };
            assert!(holds(cx), "{way}");
            match way {
                "a press beside it" => cx.simulate_click(point(px(500.), px(400.)), Modifiers::none()),
                keys => cx.simulate_keystrokes(keys),
            }
            assert!(!menu.is_up(), "{way}");
            assert!(cx.update(|window, _| focus.is_focused(window)), "{way}");
            assert_eq!(page.read_with(cx, |p, _| (p.keys, p.picked.len())), (keys, picked), "{way}");
        }
    }

    /// The page it stood in was put away: it hears nothing any more, and is not up when that comes back.
    #[gpui::test]
    fn one_that_is_drawn_no_more_hears_nothing(app: &mut TestAppContext) {
        struct Host(gpui::Entity<Page>, bool);
        impl Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full().children(self.1.then(|| self.0.clone()))
            }
        }
        drag::forget();
        let trigger = Bounds { origin: Point::default(), size: size(px(40.), px(20.)) };
        let (host, cx) = app.add_window_view(|window, cx| {
            let page = cx.new(|cx| page(vec![Item::new("a")], trigger, window, cx));
            Host(page, true)
        });
        let page = host.read_with(cx, |h, _| h.0.clone());
        cx.simulate_click(trigger.center(), Modifiers::none());
        draws(cx, 200);
        assert!(cx.update(|window, _| up(window)));
        for shown in [false, true] {
            host.update(cx, |h, cx| {
                h.1 = shown;
                cx.notify();
            });
            draws(cx, 16);
            assert!(!cx.update(|window, _| up(window)));
        }
        cx.simulate_keystrokes("down enter");
        assert_eq!(page.read_with(cx, |p, _| (p.menu.is_up(), p.picked.len())), (false, 0));
    }
}
