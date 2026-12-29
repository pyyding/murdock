//! A field to write in, over the library's own (`gpui-base`): what its keys do, the list that may hang under it,
//! the menu of its text, and its label. How it looks is the app's, told once in `init`.

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    Action, AnyElement, App, Context, Div, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    Global, Hsla, KeyBinding, MouseButton, MouseDownEvent, Pixels, Point, ScrollEvent, SharedString,
    Stateful, Window, div, prelude::*, px,
};
use gpui_base::input::{
    Backspace, Copy, Cut, Enter, IndentInline, Input, InputContextMenuCapabilities, InputEditorStyle,
    InputState, MoveDown, MoveEnd, MoveHome, MovePageDown, MovePageUp, MoveToEnd, MoveToStart, MoveUp,
    OutdentInline, Redo, SelectAll, Textarea, TextareaState, Undo,
};
pub use gpui_base::input::{Escape, Paste};

use crate::list::Step;
use crate::menu::{Item, Menu, Shown};

/// The colours and the letters a field is drawn in.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub ink: Hsla,
    /// What is said in it while nothing is written.
    pub faint: Hsla,
    pub ground: Hsla,
    pub edge: Hsla,
    /// Its edge while it has the keyboard.
    pub lit: Hsla,
    pub selection: Hsla,
    pub caret: Hsla,
    pub size: Pixels,
}

/// What the app draws for every field.
#[derive(Clone, Copy)]
pub struct Dress {
    pub look: fn(&Window) -> Look,
    /// The menu of its text, with these on it.
    pub menu: fn(&Menu, &[TextItem], &Window) -> AnyElement,
}

impl Global for Dress {}

/// `label` with its words the name of `field`: a click on it puts the caret there.
pub fn names(label: Div, field: &Entity<TextField>) -> Stateful<Div> {
    let to = field.downgrade();
    label
        .id(("field-label", field.entity_id()))
        .on_mouse_down(MouseButton::Left, |ev, window, cx| {
            crate::text::keep_off(ev, window, cx);
            // The keyboard stays where it is until the click is whole.
            window.prevent_default();
        })
        .on_click(move |_, window, cx| {
            if let Ok(keys) = to.read_with(cx, |f, _| f.focus_handle.clone()) {
                window.focus(&keys, cx);
            }
        })
}

struct Alive {
    field: FocusHandle,
    it: gpui::WeakEntity<TextField>,
    /// Enter held in it goes on answering.
    repeats: bool,
    completing: bool,
}

impl Alive {
    fn holds(&self, window: &Window, cx: &App) -> bool {
        self.field.contains_focused(window, cx)
    }
}

thread_local! {
    static FIELDS: std::cell::RefCell<Vec<Alive>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn typing(window: &Window, cx: &App) -> bool {
    FIELDS.with_borrow(|all| all.iter().any(|a| a.holds(window, cx)))
}

/// Whether letters are being put together in the field with the keyboard (an accent, a Japanese word): Escape
/// is theirs then.
pub fn composing(window: &mut Window, cx: &mut App) -> bool {
    let has = |a: &&Alive| a.holds(window, cx);
    let field = FIELDS.with_borrow(|all| all.iter().find(has).and_then(|a| a.it.upgrade()));
    field.is_some_and(|field| field.update(cx, |f, cx| f.composes(window, cx)))
}

/// Whether the field with the keyboard takes this Enter again while it is held.
pub fn repeats(key: &gpui::Keystroke, window: &Window, cx: &App) -> bool {
    let held = key.modifiers;
    let plain = !(held.control || held.alt || held.platform || held.function);
    plain && FIELDS.with_borrow(|all| all.iter().any(|a| a.repeats && !a.completing && a.holds(window, cx)))
}

/// Whether a list to choose from is up at the field with the keyboard, which takes the Enter for that.
pub(crate) fn completes(window: &Window, cx: &App) -> bool {
    FIELDS.with_borrow(|all| all.iter().any(|a| a.completing && a.holds(window, cx)))
}

/// Judges the keyboard's place once the frame being drawn is up, so a field it draws for the first time
/// counts as drawn. gpui draws a frame that is due before it hands on a key, in the same update: what
/// that key then gives the keyboard to is in no frame yet, and the next one, asked for here, judges it.
/// A view that two windows draw is handed back in either, whose keyboard says nothing of the other's.
pub fn once_drawn<V: 'static>(
    window: &Window,
    cx: &mut Context<V>,
    judge: impl FnOnce(&mut V, &mut Window, &mut Context<V>) + 'static,
) {
    let (held, mine) = (window.focused(cx), window.window_handle());
    cx.defer_in(window, move |view, window, cx| {
        if window.focused(cx) == held {
            judge(view, window, cx);
        } else if window.window_handle() == mine {
            window.refresh();
        }
    });
}

fn alive(field: &FocusHandle, f: impl FnOnce(&mut Alive)) {
    FIELDS.with_borrow_mut(|all| {
        if let Some(a) = all.iter_mut().find(|a| a.field == *field) {
            f(a)
        }
    });
}

/// For what a press elsewhere ends without keeping the press: a cell being written in, a lit row. A menu
/// is hung by the kit's `popup`. `on_mouse_down_out` is geometric and runs before the press is anyone's, so one
/// on a menu, or one that only closes a menu, would end it too.
pub trait Outside: InteractiveElement + Sized {
    fn on_press_outside(self, on: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_mouse_down_out(move |ev, window, cx| {
            if !crate::popup::taken(ev, window) {
                on(ev, window, cx)
            }
        })
    }
}

impl<E: InteractiveElement> Outside for E {}

#[cfg_attr(test, derive(Debug, Clone, PartialEq))]
pub enum InputEvent {
    Submit,
    Cancel,
    Changed,
    Complete(Completion),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Completion {
    Move(Step),
    Accept,
    /// Tab, in a field where it does something else than Enter (`TextField::goes_in`).
    Inside,
    Dismiss,
    Erase,
}

const MAX_ROWS: usize = 8;

/// The library's own keys, whether the system asks for less motion, and how every field is drawn.
pub fn init(dress: Dress, cx: &mut App) {
    gpui_base::init(cx);
    cx.set_global(dress);
    if cfg!(not(target_os = "macos")) {
        cx.bind_keys([KeyBinding::new("ctrl-shift-z", Redo, Some("Input"))]);
    }
}

pub struct TextItem {
    pub name: &'static str,
    pub key: &'static str,
    pub on: bool,
    action: fn() -> Box<dyn Action>,
}

#[derive(Clone, Copy, Default)]
pub struct Around {
    pub written: bool,
    pub clipboard: bool,
}

pub fn text_items(can: &InputContextMenuCapabilities, around: Around) -> [TextItem; 4] {
    let writes = can.is_editable();
    let copies = can.is_copyable();
    let reads = !can.is_disabled();
    [
        TextItem { name: "Cut", key: "x", on: writes && copies, action: || Box::new(Cut) },
        TextItem { name: "Copy", key: "c", on: copies, action: || Box::new(Copy) },
        TextItem { name: "Paste", key: "v", on: writes && around.clipboard, action: || Box::new(Paste) },
        TextItem {
            name: "Select all",
            key: "a",
            on: reads && around.written,
            action: || Box::new(SelectAll),
        },
    ]
}

enum Inner {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
}

macro_rules! each {
    ($inner:expr, $s:ident => $body:expr) => {
        match $inner {
            Inner::Line($s) => $body,
            Inner::Area($s) => $body,
        }
    };
}

enum Pending {
    Set(String),
    Replace(Range<usize>, String),
    Select(Range<usize>),
    SelectAll,
    Placeholder,
}

pub struct TextField {
    pub focus_handle: FocusHandle,
    inner: Option<Inner>,
    text: String,
    pending: Vec<Pending>,
    placeholder: SharedString,
    single_line: bool,
    least: usize,
    most: Option<usize>,
    enter_submits: bool,
    password: bool,
    /// The button went down on it, and is held.
    pressed: bool,
    bare: bool,
    look: Option<fn(&Window) -> Look>,
    goes_in: bool,
    completing: bool,
    focused: bool,
    menu: Shown<[TextItem; 4]>,
    _events: Option<gpui::Subscription>,
}

impl EventEmitter<InputEvent> for TextField {}

impl Drop for TextField {
    fn drop(&mut self) {
        FIELDS.with_borrow_mut(|all| all.retain(|a| a.field != self.focus_handle));
    }
}

impl TextField {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let alive =
            Alive { field: focus_handle.clone(), it: cx.weak_entity(), repeats: true, completing: false };
        FIELDS.with_borrow_mut(|all| all.push(alive));
        Self {
            focus_handle,
            inner: None,
            text: String::new(),
            pending: Vec::new(),
            placeholder: placeholder.into(),
            single_line: false,
            least: 1,
            most: None,
            enter_submits: false,
            password: false,
            pressed: false,
            bare: false,
            look: None,
            goes_in: false,
            completing: false,
            focused: false,
            menu: Shown::default(),
            _events: None,
        }
    }

    pub fn single_line(mut self) -> Self {
        self.single_line = true;
        self.submit_on_enter()
    }

    pub fn at_least(mut self, rows: usize) -> Self {
        self.least = rows;
        self
    }

    pub fn at_most(mut self, rows: usize) -> Self {
        self.most = Some(rows);
        self
    }

    pub fn password(mut self) -> Self {
        self.password = true;
        self
    }

    pub fn submit_on_enter(mut self) -> Self {
        self.enter_submits = true;
        alive(&self.focus_handle, |a| a.repeats = false);
        self
    }

    /// Enter held steps again and again: for a field whose Enter writes, sends and opens nothing.
    pub fn enter_repeats(self) -> Self {
        alive(&self.focus_handle, |a| a.repeats = true);
        self
    }

    /// Tab goes into what is chosen, and does not take it as Enter does.
    pub fn goes_in(mut self) -> Self {
        self.goes_in = true;
        self
    }

    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// Drawn its own way, on a ground that is not the others'.
    pub fn looks(mut self, look: fn(&Window) -> Look) -> Self {
        self.look = Some(look);
        self
    }

    pub fn text(&self, cx: &App) -> String {
        match &self.inner {
            Some(inner) if self.pending.is_empty() => each!(inner, s => s.read(cx).value().to_string()),
            _ => self.text.clone(),
        }
    }

    pub fn caret(&self, cx: &App) -> usize {
        match &self.inner {
            Some(inner) if self.pending.is_empty() => each!(inner, s => s.read(cx).cursor()),
            _ => self.text.len(),
        }
    }

    /// The place in the text under `at`, a point of the window, as the field was last painted.
    pub fn offset_at(&self, at: Point<Pixels>, cx: &App) -> Option<usize> {
        use gpui_base::input::InputHitArea;
        let inner = self.inner.as_ref().filter(|_| self.pending.is_empty())?;
        match each!(inner, s => s.read(cx).hit_test(at))?.area {
            InputHitArea::Text { offset, .. } => Some(offset),
            _ => None,
        }
    }

    pub fn selected(&self, cx: &App) -> Range<usize> {
        match &self.inner {
            Some(inner) if self.pending.is_empty() => each!(inner, s => s.read(cx).selected_range()),
            _ => self.text.len()..self.text.len(),
        }
    }

    pub fn select(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.sync(cx);
        self.pending.push(Pending::Select(range));
        cx.notify();
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.sync(cx);
        self.text = text.to_string();
        self.pending.push(Pending::Set(self.text.clone()));
        cx.notify();
    }

    pub fn set_placeholder(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let text = text.into();
        if text == self.placeholder {
            return;
        }
        self.sync(cx);
        self.placeholder = text;
        self.pending.push(Pending::Placeholder);
        cx.notify();
    }

    pub fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        self.sync(cx);
        let range = range.start.min(self.text.len())..range.end.min(self.text.len());
        self.text.replace_range(range.clone(), text);
        self.pending.push(Pending::Replace(range, text.to_string()));
        cx.notify();
    }

    pub fn select_whole(&mut self, cx: &mut Context<Self>) {
        self.sync(cx);
        self.pending.push(Pending::SelectAll);
        cx.notify();
    }

    fn offer(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.pressed) && !self.password {
            let text = self.text(cx);
            crate::text::offer(text.get(self.selected(cx)).unwrap_or_default(), cx);
        }
    }

    fn paste_offered(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = crate::text::offered(cx) else { return };
        cx.stop_propagation();
        let at = self.offset_at(ev.position, cx).unwrap_or_else(|| self.text(cx).len());
        let text = if self.single_line { text.replace('\n', " ") } else { text };
        self.replace(at..at, &text, cx);
        self.select(at + text.len()..at + text.len(), cx);
        window.focus(&self.focus_handle, cx);
    }

    pub fn set_completing(&mut self, on: bool) {
        self.completing = on;
        alive(&self.focus_handle, |a| a.completing = on);
    }

    fn sync(&mut self, cx: &App) {
        if let Some(inner) = &self.inner
            && self.pending.is_empty()
        {
            self.text = each!(inner, s => s.read(cx).value().to_string());
        }
    }

    fn build(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inner.is_none() {
            let placeholder = self.placeholder.clone();
            let inner =
                if self.single_line {
                    let password = self.password;
                    Inner::Line(
                        cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).masked(password)),
                    )
                } else {
                    let least = self.least;
                    let rows = self.most.unwrap_or(if self.bare { usize::MAX / 2 } else { MAX_ROWS });
                    Inner::Area(cx.new(|cx| {
                        TextareaState::new(window, cx).placeholder(placeholder).auto_grow(least, rows)
                    }))
                };
            self._events =
                Some(each!(&inner, s => cx.subscribe(s, |_, _, ev: &gpui_base::input::InputEvent, cx| {
                    if let gpui_base::input::InputEvent::Change = ev {
                        cx.emit(InputEvent::Changed);
                    }
                })));
            // The library calls this on the right button's release, the selection kept when the
            // press was inside it, and once it has let go of its own state.
            let me = cx.weak_entity();
            each!(&inner, s => s.update(cx, |s, _| s.on_context_menu(Rc::new({
                let me = me.clone();
                move |_, can, at, window, cx| {
                    let _ = me.update(cx, |this, cx| this.raise_menu(can, at, window, cx));
                }
            }))));
            self.inner = Some(inner);
        }
        let Some(inner) = &self.inner else { return };
        for op in std::mem::take(&mut self.pending) {
            each!(inner, s => s.update(cx, |s, cx| match op {
                Pending::Set(text) => s.set_value(text, window, cx),
                Pending::Replace(range, text) => {
                    let value = s.value();
                    let utf16 = |at: usize| value[..at].encode_utf16().count();
                    let range = utf16(range.start)..utf16(range.end);
                    s.replace_text_in_range(Some(range), &text, window, cx);
                }
                Pending::Select(range) => {
                    let end = s.value().len();
                    s.set_selected_range(range.start.min(end)..range.end.min(end), cx)
                }
                Pending::SelectAll => s.select_all(window, cx),
                Pending::Placeholder => s.set_placeholder(self.placeholder.clone(), window, cx),
            }));
        }
    }

    #[cfg(test)]
    pub fn menu_is_up(&self) -> bool {
        self.menu.is_up()
    }

    fn raise_menu(
        &mut self,
        can: InputContextMenuCapabilities,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let around = Around {
            written: !self.text(cx).is_empty(),
            clipboard: cx.read_from_clipboard().is_some_and(|c| !c.entries().is_empty()),
        };
        let items = text_items(&can, around);
        let me = cx.weak_entity();
        let menu = Menu::open(at.into(), window, cx, move |ix, window, cx| {
            me.update(cx, |field, cx| field.pick(ix, window, cx)).ok();
        });
        menu.lists(items.iter().map(|item| Item::new(item.name).on(item.on)).collect());
        self.menu.open(menu, items, cx);
        cx.notify();
    }

    fn raise_from_frame(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let Some(inner) = &self.inner else { return };
        let (target, can) = each!(inner, s => (s.focus_handle(cx), s.read(cx).context_menu_capabilities()));
        window.focus(&target, cx);
        self.raise_menu(can, ev.position, window, cx);
    }

    fn pick(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let action = self.menu.get().map(|items| (items[ix].action)());
        self.menu.shut(cx);
        cx.notify();
        if let (Some(action), Some(inner)) = (action, &self.inner) {
            window.focus(&each!(inner, s => s.focus_handle(cx)), cx);
            window.dispatch_action(action, cx);
        }
    }

    fn render_menu(&self, window: &Window, cx: &App) -> Option<AnyElement> {
        let (menu, items) = self.menu.drawn(cx)?;
        Some((cx.global::<Dress>().menu)(menu, items, window))
    }

    fn enter(&mut self, action: &Enter, _: &mut Window, cx: &mut Context<Self>) {
        if self.completing {
            cx.emit(InputEvent::Complete(Completion::Accept));
        } else if action.secondary || (self.enter_submits && !action.shift) {
            cx.emit(InputEvent::Submit);
        } else {
            return cx.propagate();
        }
        cx.stop_propagation();
    }

    /// A key that goes along the line is the field's once it has words.
    fn walks<A: Action>(step: Step) -> impl Fn(&mut Self, &A, &mut Window, &mut Context<Self>) {
        move |f, _, _, cx| match matches!(step, Step::First | Step::Last) && !f.text(cx).is_empty() {
            true => cx.propagate(),
            false => f.complete(Completion::Move(step), cx),
        }
    }

    fn complete(&mut self, what: Completion, cx: &mut Context<Self>) {
        if !self.completing {
            return cx.propagate();
        }
        cx.emit(InputEvent::Complete(what));
        cx.stop_propagation();
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if !self.text(cx).is_empty() {
            return cx.propagate();
        }
        self.complete(Completion::Erase, cx);
    }

    /// A line copied whole brings its end with it, which the library would write as a space.
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Inner::Line(s)) = &self.inner else { return };
        let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else { return };
        let line = text.trim_end_matches(['\r', '\n']);
        if line.len() < text.len() {
            cx.stop_propagation();
            let line = line.replace("\r\n", " ").replace(['\r', '\n'], " ");
            s.update(cx, |s, cx| s.replace(line, window, cx));
        }
    }

    /// The library lets a wheel go at the end of its text. A field that scrolls keeps it, as every scroll here does.
    fn keeps(&mut self, ev: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Inner::Area(s)) = &self.inner else { return };
        let (s, by) = (s.read(cx), ev.delta.pixel_delta(window.line_height()));
        if by.y.abs() >= by.x.abs() && s.content_height_f64() > f64::from(s.input_bounds().size.height) {
            cx.stop_propagation();
        }
    }

    fn composes(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(inner) = &self.inner else { return false };
        each!(inner, s => s.update(cx, |s, cx| s.marked_text_range(window, cx).is_some()))
    }

    fn escape_down(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if self.composes(window, cx)
            && let Some(inner) = &self.inner
        {
            each!(inner, s => s.update(cx, |s, cx| s.unmark_text(window, cx)));
            return cx.stop_propagation();
        }
        self.complete(Completion::Dismiss, cx);
    }

    fn escape(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(InputEvent::Cancel);
    }

    fn tab(&mut self, _: &IndentInline, window: &mut Window, cx: &mut Context<Self>) {
        if self.completing {
            let does = if self.goes_in { Completion::Inside } else { Completion::Accept };
            cx.emit(InputEvent::Complete(does));
        } else {
            crate::dialog::step(false, window, cx);
        }
        cx.stop_propagation();
    }

    fn back_tab(&mut self, _: &OutdentInline, window: &mut Window, cx: &mut Context<Self>) {
        crate::dialog::step(true, window, cx);
        cx.stop_propagation();
    }
}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.build(window, cx);
        // A focus put on the field's own handle belongs to the library's, inside it. Through
        // the library's own `focus`, which starts the caret blinking: its focus listener is
        // armed a tick after the field is built, so a field focused on its first frame never
        // hears the focus arrive and draws no caret.
        if self.focus_handle.is_focused(window)
            && let Some(inner) = &self.inner
        {
            each!(inner, s => s.update(cx, |s, cx| s.focus(window, cx)));
        }
        let look = self.look.unwrap_or(cx.global::<Dress>().look)(window);
        let focused = self.focus_handle.contains_focused(window, cx);
        self.focused = focused;
        self.menu.sweep(cx);
        let style = InputEditorStyle {
            foreground: look.ink,
            muted_foreground: look.faint,
            background: if self.bare { gpui::transparent_black() } else { look.ground },
            border: look.edge,
            selection: look.selection,
            caret: look.caret,
            ..Default::default()
        };
        let field = match self.inner.as_ref().expect("built above") {
            Inner::Line(s) => {
                s.update(cx, |s, _| s.set_editor_style(style));
                Input::new(s).into_any_element()
            }
            Inner::Area(s) => {
                s.update(cx, |s, _| s.set_editor_style(style));
                Textarea::new(s).into_any_element()
            }
        };
        div()
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .key_context("TextField")
            .debug_selector(|| format!("field {}", self.placeholder))
            .track_focus(&self.focus_handle)
            .capture_action(cx.listener(Self::enter))
            .capture_action(cx.listener(Self::walks::<MoveUp>(Step::Back)))
            .capture_action(cx.listener(Self::walks::<MoveDown>(Step::Next)))
            .capture_action(cx.listener(Self::walks::<MovePageUp>(Step::PageUp)))
            .capture_action(cx.listener(Self::walks::<MovePageDown>(Step::PageDown)))
            .capture_action(cx.listener(Self::walks::<MoveHome>(Step::First)))
            .capture_action(cx.listener(Self::walks::<MoveEnd>(Step::Last)))
            .capture_action(cx.listener(Self::walks::<MoveToStart>(Step::First)))
            .capture_action(cx.listener(Self::walks::<MoveToEnd>(Step::Last)))
            .capture_action(cx.listener(Self::escape_down))
            .capture_action(cx.listener(Self::backspace))
            .capture_action(cx.listener(Self::paste))
            .capture_action(cx.listener(Self::tab))
            .capture_action(cx.listener(Self::back_tab))
            .on_action(cx.listener(Self::escape))
            // The library passes them on where there is nothing to take back, and the page would act on them.
            .on_action(|_: &Undo, _, _| {})
            .on_action(|_: &Redo, _, _| {})
            .on_mouse_down(MouseButton::Left, crate::text::keep_off)
            .on_mouse_down(MouseButton::Right, cx.listener(Self::raise_from_frame))
            .capture_any_mouse_down(cx.listener(|f, ev: &MouseDownEvent, _, cx| {
                crate::text::answered();
                if ev.button == MouseButton::Left {
                    f.pressed = true;
                    let (was, me) = (f.selected(cx), cx.weak_entity());
                    crate::drag::start("field", move |_, cx| {
                        me.update(cx, |f, cx| f.select(was, cx)).ok();
                    });
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|f, _, _, cx| f.offer(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|f, _, _, cx| f.offer(cx)))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::paste_offered))
            .text_color(look.ink)
            .when(!self.bare, |frame| {
                frame
                    .px_2()
                    .py(px(if self.single_line { 4. } else { 8. }))
                    .rounded_md()
                    .bg(look.ground)
                    .border_1()
                    .border_color(if focused { look.lit } else { look.edge })
                    .text_size(look.size)
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .on_scroll(cx.listener(Self::keeps))
                    .child(field),
            )
            .child(crate::edge::from_here())
            .children(self.render_menu(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::{TestAppContext, VisualTestContext, black, white};
    use proptest::prelude::*;

    use super::*;

    /// What the window a field is in does by the same keys.
    mod page {
        gpui::actions!(page, [Copy, SelectAll, Undo, Redo, OpenLink]);
    }

    const ROW: f32 = 28.;

    fn dress() -> Dress {
        Dress {
            look: |_| Look {
                ink: black(),
                faint: black(),
                ground: white(),
                edge: black(),
                lit: black(),
                selection: black(),
                caret: black(),
                size: px(13.),
            },
            menu: |menu, items, _| {
                let rows = items.iter().enumerate();
                let rows = rows.map(|(ix, item)| {
                    menu.item(ix, div().id(("text-menu", ix)).h(px(ROW)).w(px(200.)).child(item.name))
                });
                menu.hang(div(), div().flex().flex_col().children(rows))
            },
        }
    }

    fn start(cx: &mut TestAppContext) {
        cx.update(|cx| {
            init(dress(), cx);
            let bound = Some("Page");
            cx.bind_keys(["cmd-c", "ctrl-c"].map(|key| KeyBinding::new(key, page::Copy, bound)));
            cx.bind_keys(["cmd-a", "ctrl-a"].map(|key| KeyBinding::new(key, page::SelectAll, bound)));
            cx.bind_keys(["cmd-z", "ctrl-z"].map(|key| KeyBinding::new(key, page::Undo, bound)));
            cx.bind_keys(["cmd-shift-z", "ctrl-shift-z"].map(|key| KeyBinding::new(key, page::Redo, bound)));
            cx.bind_keys([KeyBinding::new("enter", page::OpenLink, bound)]);
        });
    }

    struct Host {
        field: Entity<TextField>,
        focus: FocusHandle,
        shown: bool,
        _events: gpui::Subscription,
        _focus_lost: gpui::Subscription,
        _keys: gpui::Subscription,
    }

    thread_local! {
        static STOLEN: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }

    fn took<E: 'static>(what: &'static str) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        move |_, _, _| STOLEN.with_borrow_mut(|s| s.push(what))
    }

    fn stolen() -> Vec<&'static str> {
        STOLEN.with_borrow_mut(std::mem::take)
    }

    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let field = self.field.read(cx).focus_handle.clone();
            let kept = |window: &Window, cx: &App| {
                [&field, &self.focus].iter().any(|f| f.contains_focused(window, cx))
            };
            if window.focused(cx).is_none_or(|f| f != self.focus && !kept(window, cx)) {
                window.focus(&self.focus, cx);
            }
            div()
                .size_full()
                .track_focus(&self.focus)
                .key_context("Page")
                .on_action(took::<page::Copy>("copy"))
                .on_action(took::<page::SelectAll>("select-all"))
                .on_action(took::<page::OpenLink>("open-link"))
                .on_action(took::<page::Undo>("undo-strike"))
                .on_action(took::<page::Redo>("redo-strike"))
                .on_mouse_down(MouseButton::Right, took::<gpui::MouseDownEvent>("right-click"))
                .on_scroll(took("scroll"))
                .when(self.shown, |d| {
                    d.child(div().w(px(300.)).on_press_outside(took("outside")).child(self.field.clone()))
                })
        }
    }

    fn open(
        cx: &mut TestAppContext,
        make: impl FnOnce(TextField) -> TextField + 'static,
    ) -> (Entity<TextField>, Rc<RefCell<Vec<InputEvent>>>, &mut VisualTestContext) {
        let (_, field, heard, cx) = open_in(cx, make);
        (field, heard, cx)
    }

    type Log = Rc<RefCell<Vec<InputEvent>>>;

    fn open_in(
        cx: &mut TestAppContext,
        make: impl FnOnce(TextField) -> TextField + 'static,
    ) -> (Entity<Host>, Entity<TextField>, Log, &mut VisualTestContext) {
        start(cx);
        let heard = Rc::new(RefCell::new(Vec::new()));
        let log = heard.clone();
        let (host, cx) = cx.add_window_view(|window, cx| {
            let field = cx.new(|cx| make(TextField::new("type here", cx)));
            let events = cx.subscribe(&field, move |_, _, ev: &InputEvent, _| {
                log.borrow_mut().push(ev.clone());
            });
            let lost = cx.on_focus_lost(window, |h: &mut Host, window, cx| window.focus(&h.focus, cx));
            let (focus, _keys) = (cx.focus_handle(), crate::drag::watch(window, cx));
            Host { field, focus, shown: true, _events: events, _focus_lost: lost, _keys }
        });
        let field = host.read_with(cx, |h, _| h.field.clone());
        cx.run_until_parked();
        cx.update(|window, cx| window.focus(&field.read(cx).focus_handle.clone(), cx));
        cx.run_until_parked();
        (host, field, heard, cx)
    }

    fn said(heard: &Rc<RefCell<Vec<InputEvent>>>) -> Vec<InputEvent> {
        heard.borrow_mut().drain(..).filter(|h| *h != InputEvent::Changed).collect()
    }

    #[gpui::test]
    fn what_is_typed_is_the_text_and_enter_submits_a_single_line(cx: &mut TestAppContext) {
        let (field, heard, cx) = open(cx, TextField::single_line);
        cx.simulate_input("hello");
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "hello");
        cx.simulate_keystrokes("enter");
        assert_eq!(said(&heard), [InputEvent::Submit]);
    }

    #[gpui::test]
    fn enter_breaks_a_line_in_a_comment_and_cmd_enter_sends_it(cx: &mut TestAppContext) {
        let (field, heard, cx) = open(cx, |f| f);
        cx.simulate_input("one");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("two");
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "one\ntwo");
        assert_eq!(said(&heard), []);
        cx.simulate_keystrokes("secondary-enter");
        assert_eq!(said(&heard), [InputEvent::Submit]);
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "one\ntwo", "sending adds no line");
    }

    #[gpui::test]
    fn a_line_copied_whole_is_pasted_without_its_end(cx: &mut TestAppContext) {
        let (field, _, cx) = open(cx, TextField::single_line);
        cx.simulate_input("old");
        for (copied, want) in [("foo\n", "foo"), ("a b\r\n", "a b"), ("one\ntwo\n", "one two"), ("c", "c")] {
            cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(copied.into())));
            cx.simulate_keystrokes("secondary-a secondary-v");
            assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), want);
            cx.simulate_keystrokes("secondary-z");
            assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "old", "one step takes it back");
        }
    }

    #[gpui::test]
    fn a_field_longer_than_its_room_keeps_the_wheel_at_its_ends(cx: &mut TestAppContext) {
        let (field, _, cx) = open(cx, |f| f);
        for (lines, heard) in [(1, true), (60, false)] {
            field.update(cx, |f, cx| f.set_text(&"line\n".repeat(lines), cx));
            cx.run_until_parked();
            for by in [-4000., -40., 4000., 40.] {
                stolen();
                let delta = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(by)));
                cx.simulate_event(ScrollEvent { position: on_the_text(), delta, ..Default::default() });
                cx.run_until_parked();
                assert_eq!(!stolen().is_empty(), heard, "{lines} lines, by {by}");
            }
        }
    }

    #[gpui::test]
    fn a_field_gone_back_to_is_as_it_was_left(cx: &mut TestAppContext) {
        let (host, field, _, cx) = open_in(cx, |f| f);
        cx.simulate_input("one two three");
        cx.simulate_keystrokes("shift-left shift-left shift-left");
        assert_eq!(field.read_with(cx, |f, cx| f.selected(cx)), 10..13);
        let shows = |cx: &mut VisualTestContext, shown| {
            host.update(cx, |h, cx| {
                h.shown = shown;
                cx.notify();
            });
            cx.run_until_parked();
        };
        shows(cx, false);
        shows(cx, true);
        cx.update(|window, cx| window.focus(&field.read(cx).focus_handle.clone(), cx));
        cx.run_until_parked();
        cx.simulate_input("x");
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "one two thx");
    }

    #[gpui::test]
    fn escape_is_the_owners(cx: &mut TestAppContext) {
        let (_, heard, cx) = open(cx, TextField::single_line);
        assert!(cx.update(|window, cx| typing(window, cx)));
        cx.simulate_keystrokes("escape");
        assert_eq!(said(&heard), [InputEvent::Cancel]);
    }

    #[gpui::test]
    fn escape_ends_the_letters_being_put_together_before_it_is_the_owners(cx: &mut TestAppContext) {
        for list in [false, true] {
            let (field, heard, cx) = open(cx, TextField::single_line);
            cx.simulate_input("a");
            field.update_in(cx, |f, window, cx| {
                f.set_completing(list);
                let inner = f.inner.as_ref().expect("it was drawn");
                each!(inner, s => s.update(cx, |s, cx| s.replace_and_mark_text_in_range(None, "か", None, window, cx)));
            });
            assert!(cx.update(super::composing));
            cx.simulate_keystrokes("escape");
            assert!(!cx.update(super::composing));
            assert_eq!(said(&heard), []);
            cx.simulate_keystrokes("escape");
            let want = if list { InputEvent::Complete(Completion::Dismiss) } else { InputEvent::Cancel };
            assert_eq!(said(&heard), [want]);
        }
    }

    #[gpui::test]
    fn a_list_under_the_field_takes_the_arrows_enter_tab_and_escape(cx: &mut TestAppContext) {
        let (field, heard, cx) = open(cx, |f| f);
        cx.simulate_input("@ka");
        field.update(cx, |f, _| f.set_completing(true));
        cx.simulate_keystrokes("down down up enter tab escape");
        assert_eq!(
            said(&heard),
            [
                InputEvent::Complete(Completion::Move(Step::Next)),
                InputEvent::Complete(Completion::Move(Step::Next)),
                InputEvent::Complete(Completion::Move(Step::Back)),
                InputEvent::Complete(Completion::Accept),
                InputEvent::Complete(Completion::Accept),
                InputEvent::Complete(Completion::Dismiss),
            ]
        );
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "@ka", "the keys did not edit the text");
        let moves = |steps: &[Step]| {
            steps.iter().map(|s| InputEvent::Complete(Completion::Move(*s))).collect::<Vec<_>>()
        };
        cx.simulate_keystrokes("pagedown home end pageup");
        assert_eq!(
            said(&heard),
            moves(&[Step::PageDown, Step::PageUp]),
            "along the line they are the field's"
        );
        field.update(cx, |f, cx| f.set_text("", cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("home end");
        assert_eq!(said(&heard), moves(&[Step::First, Step::Last]));
    }

    #[gpui::test]
    fn backspace_erases_what_is_written_and_then_asks_for_what_stands_before_it(cx: &mut TestAppContext) {
        let (field, heard, cx) = open(cx, TextField::single_line);
        field.update(cx, |f, _| f.set_completing(true));
        cx.simulate_input("a");
        cx.simulate_keystrokes("backspace");
        assert_eq!(said(&heard), [], "the letter went");
        cx.simulate_keystrokes("backspace");
        assert_eq!(said(&heard), [InputEvent::Complete(Completion::Erase)]);
    }

    #[gpui::test]
    fn a_suggestion_taken_replaces_what_was_typed_for_it(cx: &mut TestAppContext) {
        let (field, _, cx) = open(cx, |f| f);
        cx.simulate_input("hi @ka");
        let caret = field.read_with(cx, |f, cx| f.caret(cx));
        assert_eq!(caret, 6);
        field.update(cx, |f, cx| f.replace(3..caret, "@{astrid} ", cx));
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "hi @{astrid} ", "read before the frame");
        cx.run_until_parked();
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "hi @{astrid} ", "and after it");
        cx.simulate_input("ok");
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "hi @{astrid} ok", "the caret is after it");
    }

    #[gpui::test]
    fn text_set_before_a_frame_is_what_the_field_shows_and_selecting_it_lets_typing_replace_it(
        cx: &mut TestAppContext,
    ) {
        let (field, _, cx) = open(cx, TextField::single_line);
        field.update(cx, |f, cx| {
            f.set_text("snapshot", cx);
            f.select_whole(cx);
        });
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "snapshot");
        cx.run_until_parked();
        cx.simulate_input("pinned");
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "pinned");
    }

    #[test]
    fn the_text_menu_offers_what_the_field_can_do() {
        let full = Around { written: true, clipboard: true };
        let on = |can: InputContextMenuCapabilities, around: Around| {
            text_items(&can, around).iter().filter(|i| i.on).map(|i| i.name).collect::<Vec<_>>()
        };
        let caps = InputContextMenuCapabilities::new;
        assert_eq!(text_items(&caps(), full).map(|i| i.name), ["Cut", "Copy", "Paste", "Select all"]);
        assert_eq!(text_items(&caps(), full).map(|i| i.key), ["x", "c", "v", "a"]);
        assert_eq!(on(caps(), full), ["Paste", "Select all"], "nothing selected: nothing to cut or copy");
        assert_eq!(on(caps().selection(true), full), ["Cut", "Copy", "Paste", "Select all"]);
        assert_eq!(on(caps().selection(true).readonly(true), full), ["Copy", "Select all"], "read only");
        assert_eq!(
            on(caps().selection(true).masked(true), full),
            ["Paste", "Select all"],
            "a password stays in"
        );
        assert_eq!(on(caps().disabled(true), full), Vec::<&str>::new());
        assert_eq!(
            on(caps(), Around { written: true, clipboard: false }),
            ["Select all"],
            "nothing to paste"
        );
        assert_eq!(on(caps(), Around { written: false, clipboard: true }), ["Paste"], "nothing to select");
    }

    fn on_the_text() -> Point<Pixels> {
        gpui::point(px(16.), px(14.))
    }

    fn past_the_text() -> Point<Pixels> {
        gpui::point(px(250.), px(14.))
    }

    #[gpui::test]
    fn a_right_click_on_a_selection_keeps_it_and_raises_the_text_menu_and_nothing_else(
        cx: &mut TestAppContext,
    ) {
        let (field, _, cx) = open(cx, |f| f);
        cx.simulate_input("hello world");
        field.update(cx, |f, cx| f.select_whole(cx));
        let at = on_the_text();
        stolen();
        right_click(cx, at);
        assert!(field.read_with(cx, |f, _| f.menu_is_up()), "the text menu is up");
        assert_eq!(stolen(), Vec::<&str>::new(), "no menu of what the field lies on");
        assert_eq!(field.read_with(cx, |f, cx| f.selected(cx)), 0..11, "the selection is kept");
        assert!(cx.update(|window, cx| typing(window, cx)), "the window's letters stay off under the menu");
        cx.simulate_keystrokes("down down enter");
        cx.run_until_parked();
        assert!(!field.read_with(cx, |f, _| f.menu_is_up()));
        let copied = cx.update(|_, cx| cx.read_from_clipboard()).and_then(|c| c.text());
        assert_eq!(copied.as_deref(), Some("hello world"));
        assert!(cx.update(|window, cx| typing(window, cx)), "the keyboard went back to the field");
        right_click(cx, at);
        cx.simulate_keystrokes("down down down enter");
        cx.run_until_parked();
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "hello world");
        assert_eq!(stolen(), Vec::<&str>::new());
    }

    #[gpui::test]
    fn escape_puts_the_text_menu_away_and_leaves_the_field_be(cx: &mut TestAppContext) {
        let (field, heard, cx) = open(cx, |f| f);
        cx.simulate_input("hello");
        let at = on_the_text();
        right_click(cx, at);
        assert!(field.read_with(cx, |f, _| f.menu_is_up()));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!field.read_with(cx, |f, _| f.menu_is_up()));
        assert_eq!(said(&heard), [], "the menu's escape is not the field's");
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "hello");
    }

    #[gpui::test]
    fn the_edit_keys_are_the_fields_and_no_app_key_takes_them(cx: &mut TestAppContext) {
        let (field, _, cx) = open(cx, |f| f);
        let text = |cx: &mut VisualTestContext| field.read_with(cx, |f, cx| f.text(cx));
        let clip =
            |cx: &mut VisualTestContext| cx.update(|_, cx| cx.read_from_clipboard()).and_then(|c| c.text());
        cx.simulate_input("hello world");
        stolen();
        cx.simulate_keystrokes("secondary-a secondary-c");
        assert_eq!(clip(cx).as_deref(), Some("hello world"));
        cx.simulate_keystrokes("secondary-x");
        assert_eq!(text(cx), "");
        cx.simulate_keystrokes("secondary-v secondary-v");
        assert_eq!(text(cx), "hello worldhello world");
        cx.simulate_keystrokes("secondary-z");
        assert_eq!(text(cx), "hello world");
        cx.simulate_keystrokes("secondary-shift-z");
        assert_eq!(text(cx), "hello worldhello world");
        assert_eq!(stolen(), Vec::<&str>::new(), "the window heard none of them");
    }

    fn right_click(cx: &mut VisualTestContext, at: Point<Pixels>) {
        cx.simulate_mouse_down(at, MouseButton::Right, Default::default());
        cx.simulate_mouse_up(at, MouseButton::Right, Default::default());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn the_menu_holds_the_keyboard_for_its_field_until_the_field_is_put_away(cx: &mut TestAppContext) {
        let (host, field, _, cx) = open_in(cx, |f| f);
        cx.simulate_input("hello world");
        field.update(cx, |f, cx| f.select_whole(cx));
        right_click(cx, on_the_text());
        assert!(field.read_with(cx, |f, _| f.menu_is_up()));
        assert_eq!(field.read_with(cx, |f, cx| f.selected(cx)), 0..11, "the selection is kept");
        let window_has_it = |cx: &mut VisualTestContext| {
            let focus = host.read_with(cx, |h, _| h.focus.clone());
            cx.update(|window, _| focus.is_focused(window))
        };
        assert!(!window_has_it(cx), "the window left the keyboard in the menu");
        host.update(cx, |h, cx| {
            h.shown = false;
            cx.notify()
        });
        cx.run_until_parked();
        assert!(window_has_it(cx), "the keyboard came back to the window");
        assert!(!cx.update(|window, cx| typing(window, cx)));
        stolen();
        cx.simulate_keystrokes("secondary-a");
        assert_eq!(stolen(), ["select-all"], "the window's keys answer again");
        host.update(cx, |h, cx| {
            h.shown = true;
            cx.notify()
        });
        cx.run_until_parked();
        assert!(!field.read_with(cx, |f, _| f.menu_is_up()));
    }

    #[gpui::test]
    fn a_press_on_the_menu_is_not_a_press_outside_the_field(cx: &mut TestAppContext) {
        let (field, _, cx) = open(cx, |f| f.single_line());
        cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(" there".into())));
        cx.simulate_input("hello");
        let at = past_the_text();
        right_click(cx, at);
        stolen();
        let paste = gpui::point(at.x + px(40.), at.y + px(2.5 * ROW));
        cx.simulate_click(paste, Default::default());
        cx.run_until_parked();
        assert_eq!(stolen(), Vec::<&str>::new(), "nothing heard a press outside");
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "hello there");
        assert!(!field.read_with(cx, |f, _| f.menu_is_up()));
        cx.simulate_click(gpui::point(px(600.), px(400.)), Default::default());
        assert_eq!(stolen(), ["outside"]);
    }

    #[gpui::test]
    fn the_edit_keys_with_the_menu_up_are_the_fields(cx: &mut TestAppContext) {
        let (field, _, cx) = open(cx, |f| f);
        let text = |cx: &mut VisualTestContext| field.read_with(cx, |f, cx| f.text(cx));
        cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("!".into())));
        cx.simulate_input("hello");
        stolen();
        for (keys, at, after) in [
            ("secondary-v", past_the_text(), "hello!"),
            ("secondary-z", past_the_text(), "hello"),
            ("secondary-shift-z", past_the_text(), "hello!"),
            ("secondary-a", past_the_text(), "hello!"),
            ("secondary-x", on_the_text(), ""),
        ] {
            right_click(cx, at);
            assert!(field.read_with(cx, |f, _| f.menu_is_up()), "{keys}: the menu is up");
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
            assert!(!field.read_with(cx, |f, _| f.menu_is_up()), "{keys}: the menu went");
            assert_eq!(text(cx), after, "{keys}");
            assert!(cx.update(|window, cx| typing(window, cx)), "{keys}: the field has the keyboard");
        }
        let copied = cx.update(|_, cx| cx.read_from_clipboard()).and_then(|c| c.text());
        assert_eq!(copied.as_deref(), Some("hello!"), "⌘A then ⌘X from the menu cut the whole text");
        assert_eq!(stolen(), Vec::<&str>::new(), "the window heard none of them");
    }

    #[gpui::test]
    fn a_right_click_on_the_frame_raises_the_text_menu(cx: &mut TestAppContext) {
        let (field, _, cx) = open(cx, |f| f);
        cx.simulate_input("hello");
        stolen();
        // grid: inside the 1 px border, left of the text's 8 px.
        right_click(cx, gpui::point(px(4.), px(14.)));
        assert!(field.read_with(cx, |f, _| f.menu_is_up()));
        assert_eq!(stolen(), Vec::<&str>::new());
    }

    /// A field on screen keeps the keyboard however many frames pass without drawing it anew, as
    /// gpui reuses the drawing of a view that did not change; one put out of sight loses it.
    #[gpui::test]
    fn a_field_on_screen_keeps_the_keyboard_through_frames_that_do_not_redraw_it(cx: &mut TestAppContext) {
        let (host, field, _, cx) = open_in(cx, |f| f);
        let root = host.read_with(cx, |h, _| h.focus.clone());
        let kept = |cx: &mut VisualTestContext| cx.update(|window, cx| root.contains_focused(window, cx));
        for _ in 0..3 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            assert!(kept(cx), "a frame that drew nothing new took the keyboard");
        }
        host.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.simulate_input("QQ");
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "QQ", "every letter typed landed");
        host.update(cx, |h, cx| {
            h.shown = false;
            cx.notify()
        });
        cx.run_until_parked();
        assert!(
            cx.update(|window, _| root.is_focused(window)),
            "a field out of sight gives the keyboard back"
        );
    }

    struct Opener {
        field: Entity<TextField>,
        focus: FocusHandle,
        open: bool,
    }

    impl Render for Opener {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            once_drawn(window, cx, |this, window, cx| {
                if !this.focus.contains_focused(window, cx) {
                    window.focus(&this.focus, cx);
                }
            });
            div().size_full().track_focus(&self.focus).when(self.open, |d| d.child(self.field.clone()))
        }
    }

    #[gpui::test]
    fn a_key_pressed_while_a_frame_is_due_opens_a_field_that_keeps_the_keyboard(cx: &mut TestAppContext) {
        start(cx);
        let (page, cx) = cx.add_window_view(|_, cx| Opener {
            field: cx.new(|cx| TextField::new("type here", cx).single_line()),
            focus: cx.focus_handle(),
            open: false,
        });
        let field = page.read_with(cx, |p, _| p.field.clone());
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            page.update(cx, |p, _| p.open = true);
            window.focus(&field.read(cx).focus_handle.clone(), cx);
        });
        cx.run_until_parked();
        cx.simulate_input("QQ");
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "QQ");
        page.update(cx, |p, cx| {
            p.open = false;
            cx.notify();
        });
        cx.run_until_parked();
        let root = page.read_with(cx, |p, _| p.focus.clone());
        assert!(cx.update(|window, _| root.is_focused(window)), "put away, it gives the keyboard back");
    }

    /// A field that asks for the keyboard as it is drawn, as the find box does on its first frame.
    struct Asks {
        field: FocusHandle,
        asked: bool,
        judged: usize,
    }

    impl Render for Asks {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            once_drawn(window, cx, |this, _, _| this.judged += 1);
            if !std::mem::replace(&mut self.asked, true) {
                window.focus(&self.field, cx);
            }
            div().size_full().track_focus(&self.field)
        }
    }

    #[gpui::test]
    fn a_frame_in_which_the_keyboard_moved_is_judged_with_no_key_pressed_since(cx: &mut TestAppContext) {
        start(cx);
        let (page, cx) =
            cx.add_window_view(|_, cx| Asks { field: cx.focus_handle(), asked: false, judged: 0 });
        cx.run_until_parked();
        assert!(page.read_with(cx, |p, _| p.judged) > 0);
    }

    struct Named {
        field: Entity<TextField>,
        focus: FocusHandle,
    }

    impl Render for Named {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let label = names(div().w(px(80.)).h(px(20.)).child("Title"), &self.field);
            div()
                .size_full()
                .track_focus(&self.focus)
                .child(label)
                .child(div().flex().child(self.field.clone()))
        }
    }

    #[gpui::test]
    fn a_click_on_the_label_puts_the_caret_in_the_field_and_a_press_let_go_elsewhere_does_not(
        cx: &mut TestAppContext,
    ) {
        start(cx);
        let (page, cx) = cx.add_window_view(|_, cx| Named {
            field: cx.new(|cx| TextField::new("here", cx).single_line()),
            focus: cx.focus_handle(),
        });
        let (field, root) = page.read_with(cx, |p, _| (p.field.clone(), p.focus.clone()));
        field.update(cx, |f, cx| f.set_text("hello", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.focus(&root, cx));
        let (label, away) = (gpui::point(px(10.), px(10.)), gpui::point(px(300.), px(300.)));
        cx.simulate_mouse_down(label, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(away, MouseButton::Left, Default::default());
        assert!(cx.update(|window, _| root.is_focused(window)), "let go elsewhere, it is no click");
        cx.simulate_click(label, Default::default());
        cx.run_until_parked();
        assert!(cx.update(|window, cx| typing(window, cx)));
        cx.simulate_mouse_down(label, MouseButton::Left, Default::default());
        assert!(cx.update(|window, cx| typing(window, cx)), "a press takes the keyboard from nothing");
        cx.simulate_mouse_up(away, MouseButton::Left, Default::default());
        field.update(cx, |f, cx| f.select(2..2, cx));
        cx.run_until_parked();
        cx.simulate_click(label, Default::default());
        cx.run_until_parked();
        cx.simulate_input("Q");
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), "heQllo", "the caret stays where it was");
    }

    /// A key that goes or takes along the text.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Far {
        Letter,
        Word,
        Line,
        All,
    }

    #[derive(Debug, Clone)]
    enum Act {
        Go { far: Far, back: bool, select: bool },
        Take { far: Far, back: bool },
        Type(&'static str),
    }

    fn keys(act: &Act) -> String {
        let mac = cfg!(target_os = "macos");
        let (far, back, select, takes) = match act {
            Act::Go { far, back, select } => (*far, *back, *select, false),
            Act::Take { far, back } => (*far, *back, false, true),
            Act::Type(_) => unreachable!("it is typed"),
        };
        let side = |there: &'static str, here: &'static str| if back { there } else { here };
        let key = match (takes, far) {
            (true, _) => side("backspace", "delete"),
            (false, Far::Line) if !mac => side("home", "end"),
            (false, Far::All) if !mac => side("home", "end"),
            (false, Far::All) => side("up", "down"),
            (false, _) => side("left", "right"),
        };
        let held = match (far, mac) {
            (Far::Word, true) => "alt-",
            (Far::Line | Far::All, true) => "cmd-",
            (Far::Word | Far::All, false) => "ctrl-",
            _ => "",
        };
        format!("{}{held}{key}", if select { "shift-" } else { "" })
    }

    /// A text on paper: letters and their caret, and where a selection began.
    #[derive(Debug, Clone)]
    struct Paper {
        text: Vec<char>,
        from: usize,
        caret: usize,
        line: bool,
        hidden: bool,
    }

    impl Paper {
        /// Where a key goes from the caret. A word is letters together, and a mark is one by itself.
        fn goes(&self, far: Far, back: bool) -> usize {
            let (all, n) = (&self.text, self.text.len());
            let lone = |c: char| !c.is_alphanumeric();
            let end = if back { 0 } else { n };
            match (far, back) {
                (Far::All, _) => end,
                (Far::Letter, true) => self.caret.saturating_sub(1),
                (Far::Letter, false) => (self.caret + 1).min(n),
                (Far::Word, _) if self.hidden => end,
                (Far::Word, true) => {
                    let Some(last) = all[..self.caret].iter().rposition(|c| !c.is_whitespace()) else {
                        return 0;
                    };
                    let run = all[..last].iter().rev().take_while(|c| !lone(**c)).count();
                    if lone(all[last]) { last } else { last - run }
                }
                (Far::Word, false) => {
                    let first = all[self.caret..].iter().position(|c| !c.is_whitespace());
                    let Some(first) = first.map(|at| at + self.caret) else { return n };
                    let run = all[first..].iter().take_while(|c| !lone(**c)).count();
                    first + run.max(1)
                }
                (Far::Line, _) if self.line => end,
                (Far::Line, true) => {
                    all[..self.caret].iter().rposition(|c| *c == '\n').map_or(0, |at| at + 1)
                }
                (Far::Line, false) => {
                    all[self.caret..].iter().position(|c| *c == '\n').map_or(n, |at| at + self.caret)
                }
            }
        }

        fn held(&self) -> Range<usize> {
            self.from.min(self.caret)..self.from.max(self.caret)
        }

        fn write(&mut self, at: Range<usize>, new: &str) {
            self.caret = at.start + new.chars().count();
            self.from = self.caret;
            self.text.splice(at, new.chars());
        }

        fn does(&mut self, act: &Act) {
            let held = self.held();
            match act {
                Act::Go { far, back, select } => {
                    self.caret = match (*far, *back) {
                        (Far::Letter, true) if !select && !held.is_empty() => held.start,
                        (Far::Letter, false) if !select && !held.is_empty() => held.end,
                        (far, back) => self.goes(far, back),
                    };
                    if !select {
                        self.from = self.caret;
                    }
                }
                Act::Take { .. } if !held.is_empty() => self.write(held, ""),
                Act::Take { far, back } => {
                    let blanks = self.text[self.caret..].iter().take_while(|c| **c == ' ').count();
                    let blanks = if self.text.get(self.caret) == Some(&'\n') { 1 } else { blanks };
                    // Elsewhere than on a Mac a key that takes the next word takes the blanks before it alone.
                    let alone = *far == Far::Word && !back && !self.hidden && !cfg!(target_os = "macos");
                    let to = if alone && blanks > 0 { self.caret + blanks } else { self.goes(*far, *back) };
                    self.write(to.min(self.caret)..to.max(self.caret), "")
                }
                Act::Type(new) => self.write(held, new),
            }
        }

        fn bytes(&self, at: usize) -> usize {
            self.text[..at].iter().map(|c| c.len_utf8()).sum()
        }
    }

    fn acts() -> impl Strategy<Value = Act> {
        let far = || prop_oneof![Just(Far::Letter), Just(Far::Word), Just(Far::Line), Just(Far::All)];
        let cut = prop_oneof![Just(Far::Letter), Just(Far::Word)];
        prop_oneof![
            6 => (far(), any::<bool>(), any::<bool>()).prop_map(|(far, back, select)| Act::Go { far, back, select }),
            2 => (cut, any::<bool>()).prop_map(|(far, back)| Act::Take { far, back }),
            2 => prop_oneof![Just("a"), Just("é"), Just(" "), Just("ж"), Just("🙂")].prop_map(Act::Type),
        ]
    }

    fn texts() -> impl Strategy<Value = String> {
        let bits = prop_oneof![
            3 => Just("word"), 2 => Just("é1"), 3 => Just(" "), 1 => Just("  "), 1 => Just("("), 2 => Just("\n"),
        ];
        proptest::collection::vec(bits, 0..9).prop_map(|bits| bits.concat())
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 200, ..Default::default() })]
        /// By letter, by word, by line and to the ends, with the keys this system has for them.
        #[test]
        fn the_caret_goes_by_word_and_by_line_as_on_paper(
            text in texts(),
            kind in 0..3usize,
            acts in proptest::collection::vec(acts(), 1..10),
        ) {
            let (line, hidden) = (kind > 0, kind == 2);
            let text = if line { text.replace('\n', " ") } else { text };
            let mut app = TestAppContext::single();
            let (field, _, cx) = open(&mut app, move |f| match kind {
                0 => f,
                1 => f.single_line(),
                _ => f.single_line().password(),
            });
            field.update(cx, |f, cx| {
                f.set_text(&text, cx);
                f.select(0..0, cx);
            });
            cx.run_until_parked();
            let mut paper = Paper { text: text.chars().collect(), from: 0, caret: 0, line, hidden };
            for act in &acts {
                match act {
                    Act::Type(new) => cx.simulate_input(new),
                    act => cx.simulate_keystrokes(&keys(act)),
                }
                paper.does(act);
                let is = field.read_with(cx, |f, cx| (f.text(cx), f.selected(cx)));
                let held = paper.held();
                let want = (paper.text.iter().collect::<String>(), paper.bytes(held.start)..paper.bytes(held.end));
                prop_assert_eq!(is, want, "{:?} of {:?}", act, acts);
            }
            cx.update(|_, cx| cx.quit());
        }
    }
}
