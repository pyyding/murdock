//! What is pressed as a whole: a button, a tick box, a row that is a switch. It is told how it looks and what it
//! does, and answers the pointer and the keyboard alike.
//!
//! A press with the pointer never gives it the keyboard, so the keys stay where the person was. Tab does, and then
//! Enter and Space are its own before they are a shortcut of the page.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gpui::{
    AccessibleAction, AnyElement, App, Bounds, ClickEvent, Div, Element, ElementId, FocusHandle, Global,
    GlobalElementId, Hsla, InspectorElementId, Interactivity, KeyDownEvent, KeyboardButton,
    KeyboardClickEvent, Keystroke, LayoutId, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Role, SharedString, Stateful, StyleRefinement, WeakFocusHandle, Window, WindowId,
    accesskit, canvas, div, prelude::*, px,
};

use crate::{
    dialog, drag, edge,
    popup::{self, Place, Spot},
    text,
};

/// A screen reader's press.
pub type Reads = Rc<dyn Fn(&mut Window, &mut App)>;
type Does = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// What shows that the keyboard is on it.
#[derive(Debug, Clone, Copy)]
pub struct Ring {
    ink: Hsla,
    /// From the control's edge to the ring, outwards: at its sides, and over and under it.
    out: (Pixels, Pixels),
    corner: Pixels,
}

impl Ring {
    const AIR: f32 = 2.;
    const THICK: f32 = 2.;
    const CLEAR: f32 = 6.;

    /// Round a control with this border and these corners, with air between.
    pub fn around(ink: Hsla, edge: f32, corner: f32) -> Self {
        let past = Self::AIR + Self::THICK;
        Self { ink, out: (px(past + edge), px(past + edge)), corner: px(corner + past) }
    }

    /// Along the inside of its edge, for what stands close among others or in what cuts it.
    pub fn within(ink: Hsla, corner: f32) -> Self {
        Self { ink, out: (px(0.), px(0.)), corner: px(corner) }
    }

    /// The same for a row whose words start and end at its very edges: the ring stands clear of them.
    pub fn beside(ink: Hsla, corner: f32) -> Self {
        Self { out: (px(Self::CLEAR), px(0.)), ..Self::within(ink, corner) }
    }

    fn drawn(self) -> Div {
        let (x, y) = (-self.out.0, -self.out.1);
        let ring = div().absolute().top(y).bottom(y).left(x).right(x);
        let paints = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
            // Whole also where it comes out of what cuts it.
            let seen = bounds.intersect(&window.content_mask().bounds);
            let clear = gpui::transparent_black();
            window.paint_quad(gpui::quad(
                seen,
                self.corner,
                clear,
                px(Self::THICK),
                self.ink,
                gpui::BorderStyle::Solid,
            ));
        };
        ring.debug_selector(|| "ring".into()).child(canvas(|_, _, _| (), paints).size_full())
    }
}

/// What a press with the pointer on a control is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Press {
    /// It acts as it is let go.
    Acts,
    /// It is the control's and does no more: the control was off, or has raised its menu.
    #[default]
    Nothing,
    /// It is not meant for the control, but for what that stands in.
    Passes,
}

/// What a control is from frame to frame.
#[derive(Clone)]
struct Stand {
    keys: FocusHandle,
    /// The keyboard brought it here, or was used here: the ring shows.
    shows: Rc<Cell<bool>>,
    at: Spot,
    /// It has the keyboard since the last frame and is to be brought into view.
    seeks: Rc<Cell<bool>>,
    /// The pointer went down on it and is held.
    down: Rc<Cell<bool>>,
    /// `at` is where it stands now: it held the press, or was measured since. Else it may be from another page.
    measured: Rc<Cell<bool>>,
    /// What the press on it is, settled as the button went down: a control that is turned on or shown under it
    /// makes it no other.
    press: Rc<Cell<Press>>,
}

/// The one the keyboard is on.
struct Here {
    keys: FocusHandle,
    does: Option<Does>,
    at: Spot,
}

thread_local! {
    static HERE: RefCell<Option<Here>> = const { RefCell::new(None) };
    /// The control that Space is down on.
    static SPACE: RefCell<Option<FocusHandle>> = const { RefCell::new(None) };
    /// The control that the pointer is down on.
    static PRESSED: RefCell<Option<Stand>> = const { RefCell::new(None) };
    /// A key came after the pointer last did anything.
    static KEYED: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Copy, PartialEq)]
enum Opens {
    Menu,
    Card,
}

/// What a screen reader says of it beside its name.
#[derive(Default)]
struct Says {
    id: Option<SharedString>,
    more: Option<SharedString>,
    shortcut: Option<SharedString>,
    on: bool,
    ticked: Option<bool>,
    open: Option<bool>,
    chosen: Option<(bool, usize, usize)>,
}

#[derive(IntoElement)]
pub struct Control {
    el: Stateful<Div>,
    children: Vec<AnyElement>,
    does: Option<Does>,
    off: bool,
    opens: Option<(Opens, f32, Hsla)>,
    meant: Option<Rc<dyn Fn() -> bool>>,
    name: Option<SharedString>,
    role: Role,
    says: Says,
    keys: Option<FocusHandle>,
    spot: Option<Spot>,
    /// Whether it was asked to, or is only drawn as the main one.
    answers: Option<bool>,
    sends: bool,
    /// The pointer goes through it to what it lies on.
    by_keys: bool,
    ring: Ring,
}

impl Control {
    pub fn new(el: Stateful<Div>, ring: Ring) -> Self {
        Self {
            el,
            children: Vec::new(),
            does: None,
            off: false,
            opens: None,
            meant: None,
            name: None,
            role: Role::Button,
            says: Says::default(),
            keys: None,
            spot: None,
            answers: None,
            sends: false,
            by_keys: false,
            ring,
        }
    }

    /// The press is its own: what it stands in hears none of it.
    pub fn on_click(mut self, does: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.does = Some(Rc::new(does));
        self
    }

    /// It does nothing, and Tab goes past it. One that has the keyboard already keeps it.
    pub fn off(mut self, off: bool) -> Self {
        self.off = off;
        self
    }

    /// It opens a menu, as soon as the button is down. `edge` is its border, and `ink` its text's colour.
    pub fn raises(mut self, edge: f32, ink: Hsla) -> Self {
        self.opens = Some((Opens::Menu, edge, ink));
        self
    }

    /// It opens a card that hangs at it.
    pub fn opens(mut self, edge: f32, ink: Hsla) -> Self {
        self.opens = Some((Opens::Card, edge, ink));
        self
    }

    /// Where it stands, for what also opens without a press on it and hangs there all the same.
    pub fn stands(mut self, spot: &Spot) -> Self {
        self.spot = Some(spot.clone());
        self
    }

    /// The pointer's press counts only if this is so as the button goes down. Else it is a press on what the
    /// control stands in.
    pub fn only_if(mut self, meant: Rc<dyn Fn() -> bool>) -> Self {
        self.meant = Some(meant);
        self
    }

    /// What a screen reader says where the keyboard is.
    pub fn named(mut self, role: Role, name: Option<SharedString>) -> Self {
        (self.role, self.name) = (role, name);
        self
    }

    /// What a screen reader says after the name.
    pub fn described(mut self, more: impl Into<SharedString>) -> Self {
        self.says.more = Some(more.into());
        self
    }

    /// What a program that drives the window finds it by.
    pub fn known_as(mut self, id: SharedString) -> Self {
        self.says.id = Some(id);
        self
    }

    /// The keys that do the same.
    pub fn shortcut(mut self, keys: Option<SharedString>) -> Self {
        self.says.shortcut = keys;
        self
    }

    /// Whether it is on, by itself and not as one of a row.
    pub fn is_on(mut self, on: bool) -> Self {
        self.says.on = on;
        self
    }

    /// Whether it is ticked, of what is on or off.
    pub fn ticked(mut self, ticked: bool) -> Self {
        self.says.ticked = Some(ticked);
        self
    }

    /// Whether what it opens is open.
    pub fn expanded(mut self, open: bool) -> Self {
        self.says.open = Some(open);
        self
    }

    /// Whether it is the one chosen of its row, and it is number `at` of `of`.
    pub fn chosen(mut self, chosen: bool, at: usize, of: usize) -> Self {
        self.says.chosen = Some((chosen, at, of));
        self
    }

    /// It answers for the dialog it stands in (`dialog::main`).
    pub fn answers(mut self, asked: bool) -> Self {
        self.answers = Some(asked);
        self
    }

    /// Ctrl+Enter, ⌘Enter on a Mac, presses it wherever the keyboard is in the dialog it stands in, a field too.
    pub fn sends(mut self, sends: bool) -> Self {
        self.sends = sends;
        self
    }

    /// For the keyboard and a screen reader alone. What it is laid over answers the pointer itself, as a text does that
    /// is selected as well as pressed.
    pub fn by_keys_alone(mut self) -> Self {
        self.by_keys = true;
        self
    }

    /// The keyboard's place in it, for who puts the keyboard there.
    pub fn focus(mut self, keys: &FocusHandle) -> Self {
        self.keys = Some(keys.clone());
        self
    }
}

impl Says {
    fn on(self, place: Stateful<Div>) -> Stateful<Div> {
        place
            .when_some(self.id, |place, id| place.accessibility_id(id))
            .when_some(self.shortcut, |place, keys| place.aria_keyshortcuts(keys))
            .when_some(self.ticked, |place, ticked| place.aria_toggled(ticked.into()))
            .when(self.on, |place| place.aria_selected(true))
            .when_some(self.more, |place, more| place.aria_description(more))
            .when_some(self.open, |place, open| place.aria_expanded(open))
            .when_some(self.chosen, |place, (chosen, at, of)| {
                place.aria_selected(chosen).aria_position_in_set(at).aria_size_of_set(of)
            })
    }
}

impl Styled for Control {
    fn style(&mut self) -> &mut StyleRefinement {
        self.el.style()
    }
}

impl ParentElement for Control {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

impl InteractiveElement for Control {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.el.interactivity()
    }
}

impl StatefulInteractiveElement for Control {}

/// Controls that had the keyboard, for one that is drawn again: whoever holds its place finds it there.
#[derive(Default)]
struct Held(RefCell<Vec<(WindowId, GlobalElementId, WeakFocusHandle)>>);

impl Global for Held {}

fn held(id: &GlobalElementId, window: &Window, cx: &App) -> Option<FocusHandle> {
    let (all, on) = (cx.try_global::<Held>()?.0.borrow(), window.window_handle().window_id());
    all.iter().find(|(window, held, _)| *window == on && held == id)?.2.upgrade()
}

fn hold(id: &GlobalElementId, keys: &FocusHandle, window: &Window, cx: &mut App) {
    if !cx.has_global::<Held>() {
        cx.set_global(Held::default());
    }
    let (mut all, on) = (cx.global::<Held>().0.borrow_mut(), window.window_handle().window_id());
    all.retain(|(window, held, keys)| (*window != on || held != id) && keys.upgrade().is_some());
    all.push((on, id.clone(), keys.downgrade()));
}

fn stand(id: &ElementId, window: &mut Window, cx: &mut App) -> Stand {
    window.with_global_id((id.clone(), "control").into(), |id, window| {
        window.with_element_state(id, |was: Option<Stand>, window| {
            if let Some(was) = was.as_ref().filter(|was| was.keys.is_focused(window)) {
                hold(id, &was.keys, window, cx);
            }
            let stand = was.unwrap_or_else(|| Stand {
                keys: held(id, window, cx).unwrap_or_else(|| cx.focus_handle()),
                shows: Rc::default(),
                at: Spot::default(),
                down: Rc::default(),
                measured: Rc::default(),
                press: Rc::default(),
                seeks: Rc::default(),
            });
            (stand.clone(), stand)
        })
    })
}

/// What a control was told as, for a test, and a screen reader's press on it where it can be pressed.
#[cfg(debug_assertions)]
pub struct ToldAs {
    pub name: Option<SharedString>,
    pub at: Bounds<Pixels>,
    pub press: Option<Reads>,
}

#[cfg(debug_assertions)]
thread_local! {
    static HEARD: RefCell<Option<Vec<ToldAs>>> = const { RefCell::new(None) };
}

/// Every control drawn since the last call. The first call starts it.
#[cfg(debug_assertions)]
pub fn heard_told() -> Vec<ToldAs> {
    HEARD.replace(Some(Vec::new())).unwrap_or_default()
}

/// Where the keyboard stands in a control. A screen reader is told it is as large as the control; the pointer finds
/// nothing there, as a press on it would take the keyboard.
struct Told {
    el: Stateful<Div>,
    lies: Spot,
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    as_told: (Option<SharedString>, Option<Reads>),
}

impl Element for Told {
    type RequestLayoutState = <Stateful<Div> as Element>::RequestLayoutState;
    type PrepaintState = <Stateful<Div> as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Element::id(&self.el)
    }

    fn a11y_role(&self) -> Option<Role> {
        self.el.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        self.el.write_a11y_info(node);
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.el.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.el.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        laid: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.lies.lies(bounds);
        #[cfg(debug_assertions)]
        HEARD.with_borrow_mut(|all| {
            let (name, press) = self.as_told.clone();
            all.iter_mut().for_each(|all| {
                all.push(ToldAs { name: name.clone(), at: bounds, press: press.clone() });
            })
        });
        self.el.prepaint(id, inspector, nowhere(bounds), laid, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        laid: &mut Self::RequestLayoutState,
        drawn: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.el.paint(id, inspector, nowhere(bounds), laid, drawn, window, cx);
    }
}

fn nowhere(bounds: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds { size: Default::default(), ..bounds }
}

impl RenderOnce for Control {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = Element::id(&self.el).unwrap_or_else(|| "control".into());
        let stand = stand(&id, window, cx);
        let live = !self.off && self.does.is_some();
        let keys = self.keys.unwrap_or_else(|| stand.keys.clone()).tab_stop(live);
        if let Some(asked) = self.answers.filter(|_| live) {
            dialog::main(&keys, asked);
        }
        let opens = self.opens.filter(|_| live);
        let opens = opens.map(|opens| (self.spot.unwrap_or_else(|| popup::spot(id, window, cx)), opens));
        let does = self.does.filter(|_| live);

        if self.sends {
            let press = does.clone().map(|does| (does, Place::By(stand.at.clone())));
            dialog::sender(&keys, press.map(|(does, at)| presses(does, at)));
        }

        let here = keys.is_focused(window);
        if here && !stand.shows.get() && by_keys(window) {
            stand.shows.set(true);
            stand.seeks.set(true);
        } else if !here {
            stand.shows.set(false);
        }
        if here {
            let at = opens.as_ref().map_or(&stand.at, |(spot, _)| spot).clone();
            HERE.set(Some(Here { keys: keys.clone(), does: does.clone(), at }));
        }

        // What a screen reader's press does, and where what it opens hangs.
        let told = does.clone().map(|does| (does, opens.as_ref().map(|(spot, _)| spot.clone())));
        let press = stand.press.clone();
        let acts = does.is_some() && !matches!(opens, Some((_, (Opens::Menu, ..))));
        let meant = self.meant;
        let el = match self.by_keys {
            true => self.el,
            false => {
                // As it comes in: a menu that is raised lets nothing else hear it.
                let el = self.el.capture_any_mouse_down({
                    let press = press.clone();
                    move |ev, _, _| {
                        if ev.button == MouseButton::Left {
                            press.set(match meant.as_ref().is_none_or(|meant| meant()) {
                                false => Press::Passes,
                                true if acts => Press::Acts,
                                true => Press::Nothing,
                            })
                        }
                    }
                });
                let pressed = stand.clone();
                let el = el.on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    text::keep_off(ev, window, cx);
                    // One that stands in another hears the press first, and it is its own.
                    PRESSED.with_borrow_mut(|on| {
                        if on.is_none() {
                            pressed.down.set(true);
                            pressed.measured.set(Place::By(pressed.at.clone()).covers(ev.position));
                            *on = Some(pressed.clone());
                        }
                    });
                });
                let el = match &opens {
                    Some((spot, (Opens::Card, edge, ink))) => popup::opens(el, spot, *edge, *ink),
                    _ => el,
                };
                match (does, opens) {
                    (Some(does), Some((spot, (Opens::Menu, edge, ink)))) => {
                        let meant = move || press.get() != Press::Passes;
                        popup::raises(el, &spot, edge, ink, meant, move |ev, window, cx| does(ev, window, cx))
                    }
                    (Some(does), _) => el.on_click(move |ev, window, cx| {
                        let press =
                            if matches!(ev, ClickEvent::Keyboard(_)) { Press::Acts } else { press.get() };
                        if press != Press::Passes {
                            cx.stop_propagation();
                        }
                        if press == Press::Acts {
                            does(ev, window, cx)
                        }
                    }),
                    (None, _) => el.when(self.off, |el| {
                        el.on_click(move |_, _, cx| {
                            if press.get() != Press::Passes {
                                cx.stop_propagation()
                            }
                        })
                    }),
                }
            }
        };
        let place =
            div().id("keys").role(self.role).absolute().inset_0().track_focus(&keys).aria_disabled(self.off);
        let lies = Spot::default();
        let reads = told.map(|(does, spot)| -> Reads {
            let (at, keys) = (Place::By(spot.unwrap_or_else(|| lies.clone())), keys.clone());
            Rc::new(move |window, cx| {
                if dialog::hears(&keys, window) {
                    self::press(&does, &at, KeyboardButton::Enter, window, cx)
                }
            })
        });
        let place = place.when_some(reads.clone(), |place, reads| {
            place.on_a11y_action(AccessibleAction::Click, move |_, window, cx| reads(window, cx))
        });
        let place = place.when_some(self.name.clone(), |place, name| place.aria_label(name));
        let told = Told { lies, as_told: (self.name, reads), el: self.says.on(place) };
        // First, as Tab comes to a row before the buttons in it.
        let el = el.child(told).children(self.children);
        if !here && !stand.down.get() {
            return el;
        }
        let Stand { at, seeks, shows, measured, .. } = stand;
        let measures = canvas(
            move |bounds, window, _| {
                at.lies(bounds);
                measured.set(true);
                if seeks.take() {
                    edge::brings(bounds, window);
                }
            },
            |_, _, _, _| (),
        );
        el.on_key_up(|ev, window, cx| {
            if ev.keystroke.key == "space" {
                let_go(window, cx);
            }
        })
        .child(measures.absolute().inset_0())
        .children(shows.get().then(|| self.ring.drawn()))
    }
}

/// Whether a key came last, and not the pointer. gpui by itself leaves out what is held with Ctrl or Cmd, and going
/// back by Ctrl+[ then lost the keyboard's place.
#[allow(clippy::disallowed_methods)]
pub fn by_keys(window: &Window) -> bool {
    KEYED.get() || window.last_input_was_keyboard()
}

/// For `drag::watch`, which hears every key first.
pub(crate) fn keyed(is: bool) {
    KEYED.set(is);
}

/// Whether a control has the keyboard.
pub fn here(window: &Window) -> bool {
    HERE.with_borrow(|here| here.as_ref().is_some_and(|here| here.keys.is_focused(window)))
}

/// Tab and Shift+Tab step. Whether the key was one of them.
pub fn tab(ev: &KeyDownEvent, window: &mut Window, cx: &mut App) -> bool {
    let held = ev.keystroke.modifiers;
    let chord = held.control || held.alt || held.platform || held.function;
    if ev.keystroke.key != "tab" || chord {
        return false;
    }
    cx.stop_propagation();
    dialog::step(held.shift, window, cx);
    true
}

fn act(button: KeyboardButton, window: &mut Window, cx: &mut App) {
    let here = HERE.with_borrow(|here| here.as_ref().and_then(|h| Some((h.does.clone()?, h.at.clone()))));
    if let Some((does, at)) = here {
        press(&does, &Place::By(at), button, window, cx);
    }
}

fn press(does: &Does, place: &Place, button: KeyboardButton, window: &mut Window, cx: &mut App) {
    // What it opens hangs at it, and what a later key opens does not.
    popup::press_again(place);
    let bounds = place.trigger();
    does(&ClickEvent::Keyboard(KeyboardClickEvent { button, bounds }), window, cx);
    popup::forget();
    window.refresh();
}

fn presses(does: Does, place: Place) -> dialog::Press {
    Rc::new(move |window, cx| press(&does, &place, KeyboardButton::Enter, window, cx))
}

/// Enter presses the control that has the keyboard as it goes down, and Space as it is let go. Whether the key was
/// the control's: held, or on one that is off, it is and does nothing.
pub(crate) fn heard(key: &Keystroke, again: bool, window: &mut Window, cx: &mut App) -> bool {
    if key.key == "enter"
        && key.modifiers == Modifiers::secondary_key(cx)
        && !crate::field::completes(window, cx)
    {
        return dialog::sends(again, window, cx);
    }
    let space = key.key == "space";
    let on = SPACE.take();
    if key.key != "enter" && !space || key.modifiers.modified() || !here(window) {
        return false;
    }
    match (space, again) {
        (true, true) => SPACE.set(on),
        (true, false) => SPACE.set(window.focused(cx)),
        (false, true) => {}
        (false, false) => act(KeyboardButton::Enter, window, cx),
    }
    true
}

fn let_go(window: &mut Window, cx: &mut App) {
    if SPACE.take().is_some_and(|on| on.is_focused(window)) && here(window) {
        cx.stop_propagation();
        act(KeyboardButton::Space, window, cx);
    }
}

/// The window lost the keyboard.
pub(crate) fn left() {
    SPACE.take();
}

/// The window's half, for `edge::watch`, before anything else hears the press.
pub(crate) fn listen(window: &mut Window) {
    window.on_mouse_event(|_: &MouseMoveEvent, _, _, _| keyed(false));
    window.on_mouse_event(|ev: &MouseUpEvent, phase, window, cx| {
        if phase.capture() {
            keyed(false);
            window.refresh();
        }
        if !phase.capture() || ev.button != MouseButton::Left {
            return;
        }
        // A press that left its control does nothing: what the control stands in took it for a click.
        let Some(on) = PRESSED.take() else { return };
        let at = Place::By(on.at);
        if on.down.take() && on.measured.get() && !at.covers(ev.position) && !drag::held() {
            cx.stop_propagation();
            window.defer(cx, drag::let_go_nowhere);
        }
    });
    window.on_mouse_event(|ev: &MouseDownEvent, phase, window, cx| {
        if phase.capture() {
            // What is pressed is measured as it is drawn, and gpui draws nothing for a press alone.
            window.refresh();
            keyed(false);
            PRESSED.take();
            if only_wakes(ev, cfg!(target_os = "macos")) {
                cx.stop_propagation();
            }
        }
    });
}

/// On a Mac the first press on a window that was behind brings it forward and does nothing else.
fn only_wakes(ev: &MouseDownEvent, mac: bool) -> bool {
    mac && ev.first_mouse && ev.button == MouseButton::Left
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        Context, Entity, KeyUpEvent, Modifiers, Point, Render, Subscription, TestAppContext,
        VisualTestContext, point, size,
    };
    use proptest::prelude::*;

    const ALL: usize = 4;
    /// This one opens a menu.
    const RAISES: usize = 2;

    /// A row that is a click itself, with controls in it.
    struct Page {
        off: [bool; ALL],
        acted: [usize; ALL],
        /// The row's own clicks, and the keys that nothing in it took.
        clicked: usize,
        keys: usize,
        /// Whether a press on a control is meant for it.
        meant: bool,
        focus: FocusHandle,
        _watch: Subscription,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            edge::new_frame();
            let controls = (0..ALL).map(|ix| {
                let Bounds { origin, size } = place(ix);
                let el = div().id(ix).absolute().left(origin.x).top(origin.y).w(size.width).h(size.height);
                let ring = Ring::around(gpui::black(), 0., 4.);
                let control =
                    Control::new(el, ring).off(self.off[ix]).on_click(cx.listener(move |page, _, _, cx| {
                        page.acted[ix] += 1;
                        cx.notify();
                    }));
                let meant = self.meant;
                let control = control.only_if(Rc::new(move || meant));
                if ix == RAISES { control.raises(0., gpui::black()) } else { control }
            });
            let row = div().id("row").size_full().children(controls);
            div()
                .size_full()
                .track_focus(&self.focus)
                .child(edge::watch())
                .capture_key_down(
                    cx.listener(|page, ev: &KeyDownEvent, _, _| page.keys += usize::from(!drag::stopped(ev))),
                )
                .capture_key_up(|ev, _, _| drag::key_up(ev))
                .on_key_down(|ev, window, cx| {
                    tab(ev, window, cx);
                })
                .child(
                    // Nothing to press itself, as a row that is off is.
                    Control::new(div().id("around").size_full(), Ring::within(gpui::black(), 0.))
                        .child(row.on_click(cx.listener(|page, _, _, _| page.clicked += 1))),
                )
        }
    }

    fn place(ix: usize) -> Bounds<Pixels> {
        Bounds::new(point(px(20. + 60. * ix as f32), px(20.)), size(px(40.), px(20.)))
    }

    fn page(
        app: &mut TestAppContext,
        off: [bool; ALL],
        meant: bool,
    ) -> (Entity<Page>, &mut VisualTestContext) {
        drag::forget();
        HERE.take();
        SPACE.take();
        PRESSED.take();
        let (page, cx) = app.add_window_view(|window, cx| Page {
            off,
            acted: [0; ALL],
            clicked: 0,
            keys: 0,
            meant,
            focus: cx.focus_handle(),
            _watch: drag::watch(window, cx),
        });
        let focus = page.read_with(cx, |p, _| p.focus.clone());
        cx.update(|window, cx| {
            window.activate_window();
            window.focus(&focus, cx);
        });
        cx.run_until_parked();
        (page, cx)
    }

    /// Down at one place and up at the other, with no frame between.
    fn tap(from: Point<Pixels>, to: Point<Pixels>, cx: &mut VisualTestContext) {
        let (button, click_count) = (MouseButton::Left, 1);
        let down = MouseDownEvent { button, position: from, click_count, ..Default::default() };
        let up = MouseUpEvent { button, position: to, click_count, ..Default::default() };
        cx.update(|window, cx| {
            window.dispatch_event(gpui::PlatformInput::MouseDown(down), cx);
            window.dispatch_event(gpui::PlatformInput::MouseUp(up), cx);
        });
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Where {
        On(usize),
        Row,
    }

    #[derive(Debug, Clone, Copy)]
    enum Act {
        Press(Where),
        Move(Where),
        Release,
        /// Down and up with no frame between.
        Tap(Where),
        Key(&'static str),
        KeyUp,
        Turn(usize),
        /// Whether a press is meant for the control changes, as it does where one is only now shown.
        Mean,
    }

    /// Single acts, and presses under which the control changes before they are let go.
    fn acts() -> impl Strategy<Value = Vec<Act>> {
        let under = |ix| prop_oneof![3 => Just(Act::Turn(ix)), 1 => Just(Act::Mean)];
        let held = (0..ALL, any::<bool>()).prop_flat_map(move |(ix, turns)| {
            let press = Just(Act::Press(Where::On(ix)));
            (Just((ix, turns)), press, prop::collection::vec(under(ix), 1..3))
        });
        let held = held.prop_map(|((ix, turns), press, under)| {
            let before = turns.then_some(Act::Turn(ix));
            before.into_iter().chain([Act::Release, press]).chain(under).chain([Act::Release]).collect()
        });
        let piece = prop_oneof![9 => act().prop_map(|act| vec![act]), 1 => held];
        prop::collection::vec(piece, 1..32).prop_map(|pieces| pieces.concat())
    }

    fn act() -> impl Strategy<Value = Act> {
        let place = || prop_oneof![5 => (0..ALL).prop_map(Where::On), 1 => Just(Where::Row)];
        let keys = prop::sample::select(vec!["enter", "space", "tab", "tab", "shift-tab", "q"]);
        prop_oneof![
            4 => place().prop_map(Act::Press),
            2 => place().prop_map(Act::Move),
            4 => Just(Act::Release),
            2 => place().prop_map(Act::Tap),
            6 => keys.prop_map(Act::Key),
            4 => Just(Act::KeyUp),
            1 => (0..ALL).prop_map(Act::Turn),
            1 => Just(Act::Mean),
        ]
    }

    /// The rules on paper.
    #[derive(Debug, Default)]
    struct Model {
        off: [bool; ALL],
        meant: bool,
        acted: [usize; ALL],
        clicked: usize,
        keys: usize,
        pointer: Option<Where>,
        down: Option<Where>,
        /// What the press was as the button went down. What changes under it makes it no other.
        press: Press,
        on: Option<usize>,
        key: Option<&'static str>,
        space: Option<usize>,
    }

    impl Model {
        fn does(&mut self, act: Act) {
            match act {
                Act::Move(to) => self.pointer = Some(to),
                Act::Press(to) if self.down.is_none() => {
                    (self.pointer, self.down) = (Some(to), Some(to));
                    self.press = match to {
                        _ if !self.meant => Press::Passes,
                        Where::On(ix) if !self.off[ix] && ix != RAISES => Press::Acts,
                        _ => Press::Nothing,
                    };
                    match to {
                        Where::On(RAISES) if !self.off[RAISES] && self.meant => self.acted[RAISES] += 1,
                        _ => self.on = None,
                    }
                }
                Act::Press(_) => {}
                Act::Tap(_) if self.down.is_some() => {}
                Act::Tap(to) => {
                    self.does(Act::Press(to));
                    self.does(Act::Release);
                }
                Act::Release => {
                    let Some(down) = self.down.take() else { return };
                    match (down, self.pointer) {
                        (Where::On(ix), Some(Where::On(now))) if ix == now => match self.press {
                            Press::Passes => self.clicked += 1,
                            Press::Acts => self.acted[ix] += usize::from(!self.off[ix]),
                            Press::Nothing => {}
                        },
                        (Where::On(_), _) => {}
                        (Where::Row, _) => self.clicked += 1,
                    }
                }
                Act::Turn(ix) => self.off[ix] = !self.off[ix],
                Act::Mean => self.meant = !self.meant,
                Act::KeyUp => {
                    let was = self.key.take();
                    let space = self.space.take().filter(|_| was == Some("space"));
                    if let Some(ix) = space.filter(|ix| self.on == Some(*ix) && !self.off[*ix]) {
                        self.acted[ix] += 1;
                    }
                }
                Act::Key(key) => {
                    let again = self.key.replace(key) == Some(key);
                    let space = self.space.take();
                    match (key, self.on) {
                        ("enter", Some(ix)) => self.acted[ix] += usize::from(!again && !self.off[ix]),
                        ("space", Some(ix)) => self.space = if again { space } else { Some(ix) },
                        (key, on) => {
                            self.keys += 1;
                            let mut all = (0..ALL).filter(|ix| !self.off[*ix]);
                            let from = on.map_or(-1, |ix| ix as isize);
                            let far = |ix: &usize| (*ix as isize - from - 1).rem_euclid(ALL as isize);
                            match key {
                                "tab" => self.on = all.min_by_key(far).or(on),
                                "shift-tab" if on.is_none() => self.on = all.next_back(),
                                "shift-tab" => {
                                    self.on = all.max_by_key(|ix| (far(ix) + 1) % ALL as isize).or(on)
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 600, failure_persistence: None, ..Default::default() })]

        /// The law of what is pressed: whatever the hand and the keys do, each control acts as often as the rules say,
        /// the row it stands in hears no press of it, the page no key of it, and the ring is there for the keyboard
        /// alone.
        #[test]
        fn a_control_acts_as_on_paper(
            off in prop::array::uniform4(prop::bool::weighted(0.25)), meant in prop::bool::weighted(0.75),
            acts in acts(),
        ) {
            let mut app = TestAppContext::single();
            let (page, cx) = page(&mut app, off, meant);
            let mut model = Model { off, meant, ..Model::default() };
            for act in acts {
                let (free, was) = (model.down.is_none(), model.key);
                model.does(act);
                let at = match model.pointer {
                    Some(Where::On(ix)) => place(ix).center(),
                    Some(Where::Row) => point(px(30.), px(100.)),
                    None => Point::default(),
                };
                let none = Modifiers::none();
                match act {
                    Act::Move(_) => cx.simulate_mouse_move(at, (!free).then_some(MouseButton::Left), none),
                    Act::Press(_) if free => {
                        cx.simulate_mouse_move(at, None, none);
                        cx.simulate_mouse_down(at, MouseButton::Left, none);
                    }
                    Act::Release if !free => cx.simulate_mouse_up(at, MouseButton::Left, none),
                    Act::Tap(_) if free => {
                        cx.simulate_mouse_move(at, None, none);
                        tap(at, at, cx);
                    }
                    Act::Press(_) | Act::Release | Act::Tap(_) => {}
                    Act::Key(key) => cx.simulate_event(KeyDownEvent {
                        keystroke: Keystroke::parse(key).expect("a key"),
                        is_held: false,
                        prefer_character_input: false,
                    }),
                    Act::KeyUp => if let Some(key) = was {
                        cx.simulate_event(KeyUpEvent { keystroke: Keystroke::parse(key).expect("a key") });
                    },
                    Act::Turn(ix) => page.update(cx, |page, cx| {
                        page.off[ix] = !page.off[ix];
                        cx.notify();
                    }),
                    Act::Mean => page.update(cx, |page, cx| {
                        page.meant = !page.meant;
                        cx.notify();
                    }),
                }
                cx.run_until_parked();
                let got = page.read_with(cx, |p, _| (p.acted, p.clicked, p.keys));
                prop_assert_eq!(got, (model.acted, model.clicked, model.keys), "after {:?}, {:?}", act, model);
                let stands = cx.debug_bounds("ring").map(|ring| ring.center());
                prop_assert_eq!(stands, model.on.map(|ix| place(ix).center()), "after {:?}, {:?}", act, model);
            }
            cx.update(|_, cx| cx.quit());
            cx.run_until_parked();
        }
    }

    /// Controls under one another in a box that shows some of them.
    struct Long {
        highs: Vec<f32>,
        focus: FocusHandle,
    }

    const BOX: f32 = 120.;

    impl Render for Long {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            edge::new_frame();
            let controls = self.highs.iter().enumerate().map(|(ix, high)| {
                let el = div().id(ix).flex_none().w_full().h(px(*high));
                Control::new(el, Ring::within(gpui::black(), 0.)).on_click(|_, _, _| ())
            });
            // scrolls: a box of the tests.
            let shows = div().id("shows").h(px(BOX)).w(px(200.)).mt_12().overflow_y_scroll();
            let shows = shows.debug_selector(|| "box".into()).flex().flex_col().gap_2();
            div()
                .size_full()
                .track_focus(&self.focus)
                .child(edge::watch())
                .on_key_down(|ev, window, cx| {
                    tab(ev, window, cx);
                })
                .child(edge::page(shows.children(controls)))
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 60, failure_persistence: None, ..Default::default() })]

        /// The law: what the keyboard comes to is seen, whole or as much as the box holds.
        #[test]
        fn what_tab_comes_to_is_seen(
            highs in prop::collection::vec(10f32..160., 1..9), ways in prop::collection::vec(any::<bool>(), 1..14),
        ) {
            let mut app = TestAppContext::single();
            drag::forget();
            let (page, cx) = app.add_window_view(|_, cx| Long { highs, focus: cx.focus_handle() });
            let focus = page.read_with(cx, |p, _| p.focus.clone());
            cx.update(|window, cx| {
                window.activate_window();
                window.focus(&focus, cx);
            });
            for back in ways {
                cx.simulate_keystrokes(if back { "shift-tab" } else { "tab" });
                for _ in 0..3 {
                    cx.run_until_parked();
                    cx.update(|window, cx| window.simulate_next_frame(cx));
                }
                let ring = cx.debug_bounds("ring").expect("one has the keyboard");
                let shows = cx.debug_bounds("box").expect("it is drawn");
                let top = ring.top() >= shows.top() - px(0.5);
                let whole = ring.bottom() <= shows.bottom() + px(0.5) || ring.size.height > shows.size.height;
                prop_assert!(top && whole, "{ring:?} in {shows:?}");
            }
            cx.update(|_, cx| cx.quit());
            cx.run_until_parked();
        }
    }

    /// A row that is pressed, with two buttons in it, and one after it.
    struct Nested(FocusHandle);

    impl Render for Nested {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let control = |id: &'static str| {
                let el = div().id(id).debug_selector(move || id.into()).size_5();
                Control::new(el, Ring::within(gpui::black(), 0.)).on_click(|_, _, _| ())
            };
            let row = control("row").w_24().flex().child(control("a")).child(control("b"));
            let page = div().track_focus(&self.0).on_key_down(|ev, window, cx| {
                tab(ev, window, cx);
            });
            page.child(row).child(control("after"))
        }
    }

    #[gpui::test]
    fn a_row_comes_before_the_buttons_in_it(app: &mut TestAppContext) {
        let (page, cx) = app.add_window_view(|_, cx| Nested(cx.focus_handle()));
        let focus = page.read_with(cx, |page, _| page.0.clone());
        cx.update(|window, cx| window.focus(&focus, cx));
        for at in ["row", "a", "b", "after", "row"] {
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
            assert_eq!(cx.debug_bounds("ring"), cx.debug_bounds(at), "{at}");
        }
    }

    #[gpui::test]
    fn a_shortcut_is_the_keyboard_as_any_key_is(app: &mut TestAppContext) {
        let (_, cx) = page(app, [false; ALL], true);
        for key in ["q", "ctrl-q", "cmd-q", "ctrl-[", "tab"] {
            cx.simulate_mouse_move(place(0).center(), None, Modifiers::none());
            assert!(!cx.update(|window, _| by_keys(window)), "the pointer was last");
            cx.simulate_keystrokes(key);
            assert!(cx.update(|window, _| by_keys(window)), "{key} was last");
        }
        let (at, held) = (place(0).center(), Modifiers::control());
        cx.simulate_modifiers_change(held);
        cx.simulate_click(at, held);
        cx.simulate_modifiers_change(Modifiers::none());
        assert!(!cx.update(|window, _| by_keys(window)), "Ctrl held for a click is no key");
    }

    /// One control that stands elsewhere on the next page.
    struct Moves {
        left: f32,
        clicked: usize,
        focus: FocusHandle,
    }

    impl Render for Moves {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            edge::new_frame();
            let el = div().id("it").absolute().left(px(self.left)).top_0().size(px(20.));
            let control = Control::new(el, Ring::within(gpui::black(), 0.));
            div()
                .size_full()
                .track_focus(&self.focus)
                .child(edge::watch())
                .on_key_down(|ev, window, cx| {
                    tab(ev, window, cx);
                })
                .child(control.on_click(cx.listener(|page, _, _, _| page.clicked += 1)))
        }
    }

    /// A tap goes down and up with no frame between, so where the control stood is what an earlier page measured.
    #[gpui::test]
    fn a_tap_is_a_click_where_the_control_has_moved(app: &mut TestAppContext) {
        let (page, cx) =
            app.add_window_view(|_, cx| Moves { left: 0., clicked: 0, focus: cx.focus_handle() });
        let focus = page.read_with(cx, |page, _| page.focus.clone());
        cx.update(|window, cx| window.focus(&focus, cx));
        cx.simulate_keystrokes("tab");
        assert!(cx.debug_bounds("ring").is_some(), "it has the keyboard, and is measured");
        cx.update(|window, cx| window.focus(&focus, cx));
        page.update(cx, |page, cx| {
            page.left = 200.;
            cx.notify();
        });
        cx.run_until_parked();
        let position = point(px(210.), px(10.));
        cx.simulate_mouse_move(position, None, Modifiers::none());
        tap(position, position, cx);
        cx.run_until_parked();
        assert_eq!(page.read_with(cx, |page, _| page.clicked), 1);
    }

    #[gpui::test]
    fn a_flick_off_a_control_is_no_press_of_the_row(app: &mut TestAppContext) {
        let (page, cx) = page(app, [false; ALL], true);
        let (on, off) = (place(0).center(), point(px(30.), px(100.)));
        cx.simulate_mouse_down(on, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(on, MouseButton::Left, Modifiers::none());
        tap(on, off, cx);
        cx.run_until_parked();
        assert_eq!(page.read_with(cx, |page, _| (page.acted[0], page.clicked)), (1, 0));
    }

    #[test]
    fn on_a_mac_the_first_press_on_a_window_only_wakes_it() {
        let press = |button, first_mouse| MouseDownEvent { button, first_mouse, ..Default::default() };
        for (button, first, mac) in [MouseButton::Left, MouseButton::Right]
            .into_iter()
            .flat_map(|b| [true, false].into_iter().flat_map(move |f| [true, false].map(|mac| (b, f, mac))))
        {
            let wakes = mac && first && button == MouseButton::Left;
            assert_eq!(only_wakes(&press(button, first), mac), wakes, "{button:?} {first} {mac}");
        }
    }
}
