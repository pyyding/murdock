//! Enter answers once for each time it goes down. Held, it repeats, and whatever it opened or moved to
//! would take the repeats as its yes. So a repeat is stopped here, before any field, shortcut, button or
//! card hears it, and only the field it went down in may ask for more (`TextField::enter_repeats`).
//! `reveal.rs` keeps the same rule for the pointer.

use gpui::{App, FocusHandle, KeyDownEvent, Subscription, Window};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Default)]
struct Press {
    down: Cell<bool>,
    /// The field it went down in, if that one asks for more.
    goes_on: RefCell<Option<FocusHandle>>,
    stopped: Cell<bool>,
}

pub struct Enter {
    press: Rc<Press>,
    /// Whether the desktop marks a repeat. macOS does, and says nothing of a key let go under ⌘. X11 does
    /// not, and always says when a key is let go; so does Wayland.
    pub marked: bool,
    _keys: Subscription,
}

impl Enter {
    pub fn watch(window: &Window, cx: &mut App) -> Self {
        let (press, mine) = (Rc::new(Press::default()), window.window_handle());
        let heard = press.clone();
        let keys = cx.intercept_keystrokes(move |ev, window, cx| {
            if ev.keystroke.key != "enter" || window.window_handle() != mine {
                return;
            }
            let asks = window.focused(cx).filter(|_| crate::field::repeats(&ev.keystroke, window, cx));
            if !heard.down.replace(true) {
                heard.goes_on.replace(asks);
            } else if asks.is_none() || *heard.goes_on.borrow() != asks {
                heard.stopped.set(true);
                cx.stop_propagation();
            }
        });
        Enter { press, marked: cfg!(target_os = "macos"), _keys: keys }
    }

    pub fn let_go(&self) {
        self.press.down.set(false);
    }

    /// What was down in another window is told to that one. Where repeats are marked, the next Enter is
    /// taken for the rest of it until it turns out unmarked (`stopped`).
    pub fn window_changed(&self) {
        self.press.down.set(self.marked);
        self.press.goes_on.take();
    }

    /// For the first key listener of the window: gpui still tells that one of a key stopped above. Where
    /// repeats are marked, an unmarked one is a new press, and is pressed again as one.
    pub fn stopped(&self, ev: &KeyDownEvent, window: &Window, cx: &mut App) -> bool {
        if !self.press.stopped.take() {
            return false;
        }
        if self.marked && !ev.is_held {
            self.let_go();
            let key = ev.keystroke.clone();
            crate::drag::key_up(&gpui::KeyUpEvent { keystroke: key.clone() });
            window.defer(cx, move |window, cx| {
                window.dispatch_keystroke(key, cx);
            });
        }
        true
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::field::{InputEvent, TextField};
    use gpui::{Entity, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext, div, prelude::*, px};

    pub const SENDS: &str = if cfg!(target_os = "macos") { "cmd-enter" } else { "ctrl-enter" };

    /// A key goes down as a desktop tells it: a repeat is marked by some and not by others.
    pub fn down(cx: &mut VisualTestContext, key: &'static str, is_held: bool) {
        let keystroke = Keystroke::parse(key).unwrap();
        cx.simulate_event(KeyDownEvent { keystroke, is_held, prefer_character_input: false });
    }

    pub fn up(cx: &mut VisualTestContext, key: &'static str) {
        cx.simulate_event(KeyUpEvent { keystroke: Keystroke::parse(key).unwrap() });
    }

    struct Host {
        root: FocusHandle,
        button: FocusHandle,
        fields: Vec<Entity<TextField>>,
        enter: Enter,
        answers: usize,
        _events: Vec<Subscription>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .track_focus(&self.root)
                .capture_key_down(cx.listener(|h, ev, window, cx| {
                    h.enter.stopped(ev, window, cx);
                }))
                .capture_key_up(cx.listener(|h, _: &KeyUpEvent, _, _| h.enter.let_go()))
                .size_full()
                .children(self.fields.clone())
                .child(
                    div()
                        .id("button")
                        .track_focus(&self.button)
                        .size(px(20.))
                        .on_click(cx.listener(|h, _, _, _| h.answers += 1)),
                )
        }
    }

    const SUBMITS: usize = 0;
    const CAPTION: usize = 1;
    const LIST: usize = 2;
    const LINES: usize = 3;
    const STEPS: usize = 4;

    fn host(cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        cx.update(|cx| {
            crate::field::init(cx);
        });
        let (host, cx) = cx.add_window_view(|window, cx| {
            let kinds: [fn(TextField) -> TextField; 5] = [
                |f| f.single_line(),
                |f| f.submit_on_enter(),
                |mut f| {
                    f.set_completing(true);
                    f.single_line()
                },
                |f| f,
                |f| f.single_line().enter_repeats(),
            ];
            let fields = kinds.map(|make| cx.new(|cx| make(TextField::new("here", cx)))).to_vec();
            let hears = |h: &mut Host, _: Entity<TextField>, ev: &InputEvent, _: &mut Context<Host>| {
                h.answers += usize::from(matches!(ev, InputEvent::Submit | InputEvent::Complete(_)))
            };
            let events = fields.iter().map(|f| cx.subscribe(f, hears)).collect();
            let enter = Enter::watch(window, cx);
            let (root, button) = (cx.focus_handle(), cx.focus_handle());
            Host { root, button, fields, enter, answers: 0, _events: events }
        });
        cx.run_until_parked();
        (host, cx)
    }

    fn go(host: &Entity<Host>, cx: &mut VisualTestContext, at: Option<usize>) {
        host.update_in(cx, |h, window, cx| {
            let at = at.map_or(h.button.clone(), |ix| h.fields[ix].read(cx).focus_handle.clone());
            window.focus(&at, cx);
            cx.notify();
        });
        cx.run_until_parked();
    }

    fn answers(host: &Entity<Host>, cx: &mut VisualTestContext) -> usize {
        cx.run_until_parked();
        host.update(cx, |h, _| std::mem::take(&mut h.answers))
    }

    /// Whatever Enter answers, with or without ctrl, it answers once for each time it goes down.
    #[gpui::test]
    fn held_it_answers_once(cx: &mut TestAppContext) {
        let (host, cx) = host(cx);
        for marked in [true, false] {
            host.update(cx, |h, _| h.enter.marked = marked);
            for (at, key) in [
                (SUBMITS, "enter"),
                (SUBMITS, SENDS),
                (CAPTION, "enter"),
                (LIST, "enter"),
                (LINES, SENDS),
                (STEPS, SENDS),
            ] {
                go(&host, cx, Some(at));
                for press in 1..=2 {
                    down(cx, key, false);
                    for _ in 0..3 {
                        down(cx, key, marked);
                    }
                    up(cx, key);
                    assert_eq!(answers(&host, cx), 1, "field {at}, {key}, press {press}, marked: {marked}");
                }
            }
        }
    }

    /// What an Enter moves the keyboard to does not hear the rest of it, and hears the next.
    #[gpui::test]
    fn what_it_opened_waits_for_an_enter_of_its_own(cx: &mut TestAppContext) {
        let (host, cx) = host(cx);
        for marked in [true, false] {
            host.update(cx, |h, _| h.enter.marked = marked);
            let reached = [None, Some(SUBMITS), Some(LIST), Some(LINES), Some(STEPS)];
            for (key, to) in ["enter", SENDS].into_iter().flat_map(|k| reached.map(|to| (k, to))) {
                go(&host, cx, Some(CAPTION));
                down(cx, key, false);
                assert_eq!(answers(&host, cx), 1);
                go(&host, cx, to);
                down(cx, key, marked);
                // ctrl let go first: the rest of the press is a plain Enter.
                for _ in 0..3 {
                    down(cx, "enter", marked);
                }
                up(cx, "enter");
                let says = format!("{key}, to {to:?}, marked: {marked}");
                assert_eq!(answers(&host, cx), 0, "a repeat answered: {says}");
                let lines = host.read_with(cx, |h, cx| h.fields[LINES].read(cx).text(cx));
                assert_eq!(lines, "", "a repeat wrote: {says}");
                if to != Some(LINES) {
                    down(cx, "enter", false);
                    up(cx, "enter");
                    assert_eq!(answers(&host, cx), 1, "its own Enter: {says}");
                }
            }
        }
    }

    #[gpui::test]
    fn a_line_break_and_the_next_match_go_on_while_it_is_held(cx: &mut TestAppContext) {
        let (host, cx) = host(cx);
        for marked in [true, false] {
            host.update(cx, |h, _| h.enter.marked = marked);
            for at in [LINES, STEPS] {
                go(&host, cx, Some(at));
                down(cx, "enter", false);
                for _ in 0..3 {
                    down(cx, "enter", marked);
                }
                up(cx, "enter");
            }
            assert_eq!(answers(&host, cx), 4, "each repeat steps");
            let lines = host.update(cx, |h, cx| {
                h.fields[LINES].update(cx, |f, cx| {
                    let lines = f.text(cx);
                    f.set_text("", cx);
                    lines
                })
            });
            cx.run_until_parked();
            assert_eq!(lines, "\n\n\n\n");
        }
    }

    /// macOS tells nothing of an Enter let go under ⌘: the next press is told only by not being marked.
    #[gpui::test]
    fn where_repeats_are_marked_a_press_never_let_go_costs_the_next_one_nothing(cx: &mut TestAppContext) {
        let (host, cx) = host(cx);
        host.update(cx, |h, _| h.enter.marked = true);
        for at in [LINES, SUBMITS] {
            go(&host, cx, Some(at));
            for press in 1..=3 {
                down(cx, SENDS, false);
                down(cx, SENDS, true);
                assert_eq!(answers(&host, cx), 1, "press {press} in field {at}");
            }
        }
        go(&host, cx, None);
        down(cx, "enter", false);
        up(cx, "enter");
        assert_eq!(answers(&host, cx), 1, "the button");
    }

    /// Enter that sent, or took the lit row, has answered. The field it is still in gets no line breaks.
    #[gpui::test]
    fn an_enter_that_answered_writes_no_lines_after_it(cx: &mut TestAppContext) {
        let (host, cx) = host(cx);
        for marked in [true, false] {
            host.update(cx, |h, _| h.enter.marked = marked);
            for (key, list) in [(SENDS, false), ("enter", true)] {
                go(&host, cx, Some(LINES));
                let lines = host.read_with(cx, |h, _| h.fields[LINES].clone());
                lines.update(cx, |f, _| f.set_completing(list));
                down(cx, key, false);
                lines.update(cx, |f, _| f.set_completing(false));
                for _ in 0..3 {
                    down(cx, "enter", marked);
                }
                up(cx, "enter");
                assert_eq!(answers(&host, cx), 1, "{key}, marked: {marked}");
                assert_eq!(lines.read_with(cx, |f, cx| f.text(cx)), "", "{key}, marked: {marked}");
            }
        }
    }

    /// Held from another window into this one: its first Enter here is already a repeat.
    #[gpui::test]
    fn where_repeats_are_marked_one_held_into_the_window_answers_nothing(cx: &mut TestAppContext) {
        let (host, cx) = host(cx);
        host.update(cx, |h, _| h.enter.marked = true);
        for at in [Some(SUBMITS), Some(LIST), None] {
            host.update(cx, |h, _| h.enter.window_changed());
            go(&host, cx, at);
            down(cx, "enter", true);
            up(cx, "enter");
            assert_eq!(answers(&host, cx), 0, "{at:?}");
            down(cx, "enter", false);
            up(cx, "enter");
            assert_eq!(answers(&host, cx), 1, "a press of its own, {at:?}");
        }
    }
}
