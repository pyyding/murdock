//! The panel's page where another program draws it (`program`): its frames, and the mouse, wheel, keys
//! and text that go back. The pace is the window's: the program may draw its next frame when the one
//! before is on its way to the screen, so a page nobody sees, or one that stands still, costs nothing.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, DispatchPhase, Entity, FocusHandle, Hitbox,
    HitboxBehavior, InputHandler, IntoElement, KeyUpEvent, Keystroke, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Render, ScrollDelta, ScrollEvent, Subscription, Task,
    TouchPhase, UTF16Selection, Window, canvas, div, point, prelude::*, px, size,
};
use murdock_page_lines::{Asked, Rect, Said, Size, fitting};

use super::READY_WITHIN;
use super::helper::shown;
use super::keys;
use super::picture::Picture;
use super::program::{DEAF, Program, may_be_the_cards};

/// How long after a press or a key of the person's what the page copies is theirs.
const COPIES_WITHIN: Duration = Duration::from_secs(1);
/// A wheel's line, as the app's own pages scroll.
const LINE: Pixels = px(20.);
/// The most text a paste hands the page.
const CLIP: usize = 1024 * 1024;

/// What `Page` and its view both hold: dropped by the one, the other has nothing left to draw.
#[derive(Default)]
pub(in crate::app) struct Line {
    program: RefCell<Option<Program>>,
    /// Why it ended, until the panel takes it.
    ended: RefCell<Option<String>>,
    /// Since when its first picture is due.
    waits: Cell<Option<Instant>>,
    shows: Cell<bool>,
    /// It ended while the graphics card drew it, for a reason that may be the card's.
    card_lost: Cell<bool>,
}

impl Line {
    pub(super) fn close(&self) {
        self.program.take();
    }

    /// Whether there is a picture of the page.
    pub(super) fn shows(&self) -> bool {
        self.shows.get()
    }

    pub(super) fn card_lost(&self) -> bool {
        self.card_lost.get()
    }

    /// Why it ended, once it has. One that draws nothing is ended here.
    pub(super) fn news(&self) -> Option<String> {
        if self.waits.get().is_some_and(|since| since.elapsed() > READY_WITHIN) {
            self.end(format!("the page did not show within {} s", READY_WITHIN.as_secs()));
        }
        self.ended.take()
    }

    fn ask(&self, ask: Asked) {
        let heard = self.program.borrow().as_ref().is_none_or(|p| p.ask(ask));
        if !heard {
            self.end(DEAF.into());
        }
    }

    fn end(&self, why: String) {
        if self.program.take().is_some_and(|p| p.card) && may_be_the_cards(&why) {
            self.card_lost.set(true);
        }
        self.waits.take();
        self.ended.borrow_mut().get_or_insert(why);
    }
}

pub(in crate::app) struct Drawn {
    line: Rc<Line>,
    pub(super) focus: FocusHandle,
    picture: Picture,
    /// Where the page is, and what the program was last told of it.
    at: Bounds<Pixels>,
    told: Size,
    showing: bool,
    cursor: CursorStyle,
    typing: bool,
    caret: Rect,
    composing: String,
    /// Buttons pressed in the page and not yet let go: its, wherever they are let go.
    held: Vec<MouseButton>,
    inside: bool,
    /// When the person last pressed something here, until the page has copied for it.
    pressed: Option<Instant>,
    cost: Cost,
    _watches: [Subscription; 4],
    /// Hears the program. What one says ends with it.
    _hears: Task<()>,
}

/// What a page cost, said in the log when it ends.
#[derive(Default)]
struct Cost {
    n: u64,
    frames: u32,
    bytes: u64,
    copying: Duration,
    sent: VecDeque<(u64, Instant)>,
    waits: Vec<u16>,
}

impl Cost {
    fn input(&mut self) -> u64 {
        self.n += 1;
        self.sent.push_back((self.n, Instant::now()));
        if self.sent.len() > 256 {
            self.sent.pop_front();
        }
        self.n
    }

    fn frame(&mut self, input: u64, bytes: usize, copying: Duration) {
        self.frames += 1;
        self.bytes += bytes as u64;
        self.copying += copying;
        while let Some(&(n, at)) = self.sent.front()
            && n <= input
        {
            self.sent.pop_front();
            if n == input && self.waits.len() < 100_000 {
                self.waits.push(at.elapsed().as_millis().min(u16::MAX as u128) as u16);
            }
        }
    }
}

impl Drop for Cost {
    fn drop(&mut self) {
        self.waits.sort();
        let at = |part: usize| self.waits.get(self.waits.len() * part / 100).copied().unwrap_or_default();
        tracing::info!(
            target: "murdock::timing",
            frames = self.frames,
            mb = self.bytes >> 20,
            copy_us = (self.copying.as_micros() as u64).checked_div(self.frames as u64).unwrap_or_default(),
            inputs = self.waits.len(),
            input_ms = at(50),
            input_worst_ms = at(99),
            "artifact page"
        );
    }
}

impl Drawn {
    pub(super) fn new(
        program: Program,
        size: Size,
        line: Rc<Line>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Drawn {
        let focus = cx.focus_handle();
        let view = cx.weak_entity();
        let mine = focus.clone();
        // Before any of the app's own keys: while the page has the keyboard only Back is ours.
        let keys = cx.intercept_keystrokes(move |ev, window, cx| {
            if mine.is_focused(window) && !is_back(&ev.keystroke, window) {
                let _ = view.update(cx, |d, cx| d.key(&ev.keystroke, true, cx));
                cx.stop_propagation();
            }
        });
        let told = |d: &mut Drawn, window: &mut Window, _: &mut Context<Drawn>| d.tell_focus(window);
        let watches = [
            keys,
            cx.on_focus(&focus, window, told),
            cx.on_blur(&focus, window, told),
            cx.observe_window_activation(window, told),
        ];
        let heard = program.heard.clone();
        let hears = cx.spawn_in(window, async move |this, cx| {
            while let Ok(said) = heard.recv().await {
                if this.update_in(cx, |d, window, cx| d.heard(said, window, cx)).is_err() {
                    break;
                }
            }
        });
        *line.program.borrow_mut() = Some(program);
        let mut drawn = Drawn {
            line,
            focus,
            picture: Picture::default(),
            at: Bounds::default(),
            told: size,
            showing: true,
            cursor: CursorStyle::Arrow,
            typing: false,
            caret: Rect::default(),
            composing: String::new(),
            held: Vec::new(),
            inside: false,
            pressed: None,
            cost: Cost::default(),
            _watches: watches,
            _hears: hears,
        };
        drawn.tell_focus(window);
        drawn.wait();
        drawn
    }

    fn heard(&mut self, said: Result<Said, String>, window: &mut Window, cx: &mut Context<Self>) {
        // Nothing more once it has ended, whatever was on its way.
        let Some(card) = self.line.program.borrow().as_ref().map(|p| p.card) else { return };
        let said = match said {
            Ok(said) => said,
            Err(why) => return self.line.end(why),
        };
        match said {
            Said::Frame(f) => {
                let since = Instant::now();
                let put = {
                    let program = self.line.program.borrow();
                    let Some(changed) = program.as_ref().and_then(|p| p.memory.changed(&f)) else { return };
                    self.picture.put(&f, changed, window).map(|()| changed.len())
                };
                match put {
                    Ok(bytes) => {
                        self.line.waits.take();
                        if !self.line.shows.replace(true) {
                            crate::frames::notify(cx);
                        }
                        self.cost.frame(f.input, bytes, since.elapsed());
                    }
                    Err(e) => return self.line.end(format!("its frame could not be drawn: {e:#}")),
                }
                // The next one when this one is on its way to the screen, not before.
                let line = Rc::downgrade(&self.line);
                window.on_next_frame(move |_, _| {
                    if let Some(line) = line.upgrade() {
                        let gone = line.program.borrow().as_ref().is_some_and(|p| !p.took());
                        if gone {
                            line.end(DEAF.into());
                        }
                    }
                });
            }
            Said::NoCard(why) if card => {
                self.line.end(format!("the graphics card stopped drawing it: {}", shown(&why)));
            }
            Said::Cursor(name) => {
                self.cursor = cursor(&name);
                crate::frames::notify(cx);
            }
            Said::Copied(text) => {
                // Only what the person's own press or key copied: a page does not write over their
                // clipboard by itself.
                if self.pressed.take().is_some_and(|at| at.elapsed() < COPIES_WITHIN) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
            Said::Typing(on) => {
                self.typing = on;
                self.composing.clear();
                crate::frames::notify(cx);
            }
            Said::Caret(at) => self.caret = at,
            Said::NoCard(_) | Said::Missing(_) | Said::Ready(_) | Said::TooOld(_) | Said::Refused(_) => {
                self.line.end("it said what it cannot say now".into());
            }
        }
    }

    /// Hidden, as while the change is read again, it draws nothing.
    pub(super) fn show(&mut self, on: bool) {
        if self.showing != on {
            self.showing = on;
            self.line.ask(Asked::Show(on));
            self.wait();
        }
    }

    pub(super) fn look(&self, dark: bool) {
        self.line.ask(Asked::Dark(dark));
    }

    /// Count the time to the first picture from now, or not at all while nothing is to be drawn.
    fn wait(&self) {
        let due = self.showing && !self.line.shows();
        self.line.waits.set(due.then(Instant::now));
    }

    fn tell_focus(&mut self, window: &Window) {
        self.line.ask(Asked::Focus(self.focus.is_focused(window) && window.is_window_active()));
    }

    /// The page is at `at` in the window now.
    fn place(&mut self, at: Bounds<Pixels>, window: &Window) {
        self.at = at;
        let side = |p: Pixels| f32::from(p).floor().max(1.) as u32;
        let (w, h) = (side(at.size.width), side(at.size.height));
        let size = Size { w, h, scale: fitting(w, h, window.scale_factor() as f64) };
        if size != self.told {
            self.told = size;
            self.line.ask(Asked::Size(size));
        }
    }

    fn within(&self, at: Point<Pixels>) -> (f64, f64) {
        let at = at - self.at.origin;
        (f32::from(at.x) as f64, f32::from(at.y) as f64)
    }

    fn press(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(button) = button(ev.button) else { return };
        window.focus(&self.focus, cx);
        self.held.push(ev.button);
        self.pressed = Some(Instant::now());
        let ((x, y), mods, n) = (self.within(ev.position), keys::held(&ev.modifiers), self.cost.input());
        self.line.ask(Asked::Press { n, down: true, button, clicks: ev.click_count as u32, x, y, mods });
        cx.stop_propagation();
    }

    fn release(&mut self, ev: &MouseUpEvent) {
        let Some(at) = self.held.iter().position(|b| *b == ev.button) else { return };
        self.held.swap_remove(at);
        let Some(button) = button(ev.button) else { return };
        self.pressed = Some(Instant::now());
        let ((x, y), mods, n) = (self.within(ev.position), keys::held(&ev.modifiers), self.cost.input());
        self.line.ask(Asked::Press { n, down: false, button, clicks: 0, x, y, mods });
    }

    fn moved(&mut self, ev: &MouseMoveEvent, over: bool) {
        if over || !self.held.is_empty() {
            let ((x, y), mods, n) = (self.within(ev.position), keys::held(&ev.modifiers), self.cost.input());
            self.line.ask(Asked::Move { n, x, y, mods });
            self.inside = true;
        } else if std::mem::take(&mut self.inside) {
            self.line.ask(Asked::Leave);
        }
    }

    fn scroll(&mut self, ev: &ScrollEvent) {
        let d = ev.delta.pixel_delta(LINE);
        let ((x, y), mods, n) = (self.within(ev.position), keys::held(&ev.modifiers), self.cost.input());
        self.line.ask(Asked::Scroll {
            n,
            x,
            y,
            dx: f32::from(d.x) as f64,
            dy: f32::from(d.y) as f64,
            wheel: !matches!(ev.delta, ScrollDelta::Pixels(_)),
            ended: matches!(ev.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled),
            mods,
        });
    }

    fn key(&mut self, k: &Keystroke, down: bool, cx: &mut Context<Self>) {
        let m = &k.modifiers;
        // WebKit draws its own counters over the page at this one, whatever the settings say.
        if m.control && m.shift && k.key == "g" {
            return;
        }
        let Some((sym, code)) = keys::key(k) else { return };
        if down {
            self.pressed = Some(Instant::now());
            let pastes = (m.control && k.key == "v") || (m.shift && k.key == "insert");
            if pastes && let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                self.line.ask(Asked::Clip(text.chars().take(CLIP).collect()));
            }
        }
        let n = self.cost.input();
        self.line.ask(Asked::Key { n, down, sym, code, mods: keys::held(m) });
    }
}

/// Whether `k` is the app's Back, which ends the page.
fn is_back(k: &Keystroke, window: &Window) -> bool {
    window
        .bindings_for_action(&crate::Back)
        .iter()
        .any(|b| matches!(b.keystrokes(), [only] if k.should_match(only)))
}

/// A mouse button as WPE numbers it. The ones that go back and forward are not the page's.
fn button(b: MouseButton) -> Option<u32> {
    match b {
        MouseButton::Left => Some(1),
        MouseButton::Middle => Some(2),
        MouseButton::Right => Some(3),
        MouseButton::Navigate(_) => None,
    }
}

/// The pointer a page asks for, by its CSS name.
fn cursor(name: &str) -> CursorStyle {
    match name {
        "text" => CursorStyle::IBeam,
        "vertical-text" => CursorStyle::IBeamCursorForVerticalLayout,
        "pointer" => CursorStyle::PointingHand,
        "crosshair" | "cell" => CursorStyle::Crosshair,
        "grab" | "move" | "all-scroll" => CursorStyle::OpenHand,
        "grabbing" => CursorStyle::ClosedHand,
        "not-allowed" | "no-drop" => CursorStyle::OperationNotAllowed,
        "col-resize" => CursorStyle::ResizeColumn,
        "row-resize" => CursorStyle::ResizeRow,
        "e-resize" => CursorStyle::ResizeRight,
        "w-resize" => CursorStyle::ResizeLeft,
        "n-resize" => CursorStyle::ResizeUp,
        "s-resize" => CursorStyle::ResizeDown,
        "ew-resize" => CursorStyle::ResizeLeftRight,
        "ns-resize" => CursorStyle::ResizeUpDown,
        "nw-resize" | "se-resize" | "nwse-resize" => CursorStyle::ResizeUpLeftDownRight,
        "ne-resize" | "sw-resize" | "nesw-resize" => CursorStyle::ResizeUpRightDownLeft,
        "alias" => CursorStyle::DragLink,
        "copy" => CursorStyle::DragCopy,
        "context-menu" => CursorStyle::ContextualMenu,
        _ => CursorStyle::Arrow,
    }
}

impl Render for Drawn {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (view, seen) = (cx.entity(), cx.entity());
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_up(cx.listener(|d, ev: &KeyUpEvent, _, cx| d.key(&ev.keystroke, false, cx)))
            .child(
                canvas(
                    move |at, window, cx| {
                        view.update(cx, |d, _| d.place(at, window));
                        window.insert_hitbox(at, HitboxBehavior::Normal)
                    },
                    move |at, hitbox, window, cx| paint(&seen, at, &hitbox, window, cx),
                )
                .size_full(),
            )
    }
}

fn paint(view: &Entity<Drawn>, at: Bounds<Pixels>, hitbox: &Hitbox, window: &mut Window, cx: &mut App) {
    let d = view.read(cx);
    if let Some((w, h)) = d.picture.size() {
        // As many pixels as it has, however the window is scaled: never stretched, also not in the
        // moment between a new size and the frame for it.
        let scale = d.told.scale.max(f64::MIN_POSITIVE) as f32;
        let whole = size(px(w as f32 / scale), px(h as f32 / scale));
        let whole = Bounds { origin: window.pixel_snap_point(at.origin), size: whole };
        let drawn = window.with_content_mask(Some(gpui::ContentMask { bounds: at }), |window| {
            d.picture.paint(whole, window)
        });
        if let Err(e) = drawn {
            tracing::warn!(target: "murdock::ui", "artifact page not painted: {e:#}");
        }
    }
    window.set_cursor_style(d.cursor, hitbox);
    if d.typing {
        window.handle_input(&d.focus.clone(), Typing(view.clone()), cx);
    }
    let on = (view.clone(), hitbox.clone());
    window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble && on.1.is_hovered(window) {
            on.0.update(cx, |d, cx| d.press(ev, window, cx));
        }
    });
    let on = view.clone();
    window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble {
            on.update(cx, |d, _| d.release(ev));
        }
    });
    let on = (view.clone(), hitbox.clone());
    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble {
            let over = on.1.is_hovered(window);
            on.0.update(cx, |d, _| d.moved(ev, over));
        }
    });
    let on = (view.clone(), hitbox.clone());
    window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble && on.1.should_handle_scroll(window) {
            on.0.update(cx, |d, _| d.scroll(ev));
            // What the page inside does with it is not known here.
            murdock_kit::swipe::takes();
            cx.stop_propagation();
        }
    });
}

/// The page's text field as an input method sees it: text goes in, and where the caret is comes out.
/// What is written in the page stays the page's.
struct Typing(Entity<Drawn>);

impl Typing {
    fn compose(&self, text: &str, cx: &mut App) {
        self.0.update(cx, |d, _| {
            d.composing = text.into();
            d.line.ask(Asked::Composing(text.into()));
        });
    }
}

impl InputHandler for Typing {
    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut App) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }

    fn marked_text_range(&mut self, _: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        let n = self.0.read(cx).composing.encode_utf16().count();
        (n > 0).then_some(0..n)
    }

    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<String> {
        None
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut App) {
        self.0.update(cx, |d, _| {
            d.composing.clear();
            d.line.ask(Asked::Typed(text.into()));
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut App,
    ) {
        self.compose(text, cx);
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut App) {
        self.compose("", cx);
    }

    fn bounds_for_range(&mut self, _: Range<usize>, _: &mut Window, cx: &mut App) -> Option<Bounds<Pixels>> {
        let d = self.0.read(cx);
        let side = |n: u32| px(n as f32);
        let Rect { x, y, w, h } = d.caret;
        let caret = Bounds { origin: d.at.origin + point(side(x), side(y)), size: size(side(w), side(h)) };
        Some(caret.intersect(&d.at))
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut App) -> Option<usize> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_page_cost_counts_each_input_once() {
        let mut cost = Cost::default();
        for _ in 0..3 {
            cost.input();
        }
        cost.frame(2, 10, Duration::ZERO);
        cost.frame(2, 10, Duration::ZERO);
        assert_eq!((cost.waits.len(), cost.sent.len(), cost.frames, cost.bytes), (1, 1, 2, 20));
    }

    /// A page that ends with the card is started again without, but not one that took too much, and not one
    /// the card had no part in.
    #[test]
    fn what_ends_with_the_card_is_the_cards_unless_the_page_took_too_much() {
        use super::super::program::{New, write};
        use murdock_page_lines::{OVER_MEMORY, OVER_PROCESSES};
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("page");
        write::write_program(&program, "#!/bin/sh\necho '{\"Ready\":\"x\"}'; sleep 5\n");
        let lost = |card, why: &str| {
            let size = Size { w: 10, h: 10, scale: 1. };
            let (program, title, html) = (program.clone(), "t".into(), "<p>hi</p>".into());
            let new = New { program, title, html, remote: false, card, size, dark: false };
            let never = std::sync::atomic::AtomicBool::new(false);
            let line = Line::default();
            *line.program.borrow_mut() = Some(Program::start(&new, READY_WITHIN, &never).unwrap());
            line.end(why.into());
            assert_eq!(line.news().as_deref(), Some(why));
            line.card_lost()
        };
        assert!(lost(true, "the page's process crashed"));
        assert!(!lost(false, "the page's process crashed"));
        assert!(!lost(true, &format!("the page program stopped: {OVER_MEMORY}")));
        assert!(!lost(true, OVER_PROCESSES));
    }

    #[test]
    fn a_pointer_no_one_knows_is_an_arrow() {
        assert_eq!(cursor("pointer"), CursorStyle::PointingHand);
        assert_eq!(cursor("url(x), anything"), CursorStyle::Arrow);
    }
}
