//! The card on a name of a library whose code is not here: it is fetched on that click, and the card says so meanwhile.

use gpui::Context;
use murdock_core::intel::click::{self, Fetching};
use murdock_core::intel::deps::{Ctx, library};
use murdock_core::intel::exact;
use murdock_core::intel::peek::Peeked;

use super::Main;
use crate::off::Off;
use crate::peek::{self, Tool};
use crate::select;

impl Main {
    /// Fetches the code that the card's answer wants, and shows what it says of the name. Or, where `is_pressed`, the one
    /// it offered: the press is the person's yes, and is kept before anybody is asked. A card that closes ends the wait,
    /// and the code is kept for the next click all the same.
    pub(super) fn fetch_the_code(&mut self, is_pressed: bool, cx: &mut Context<Self>) {
        let Some(open) = self.peeking.peek.get_mut() else { return };
        let peek::State::Found(shown) = &open.state else { return };
        if is_pressed && !matches!(shown.code, Some(Tool::Offers { .. })) {
            return;
        }
        let (Some(git), Some(pressed)) = (open.git.clone(), open.pressed.clone()) else { return };
        let (found, searching) = (shown.peeked.clone(), shown.searching);
        open.waits_for_code();
        if is_pressed {
            open.touched = false;
        }
        // The whole answer is about to take this one's place, and goes on with it.
        if searching {
            crate::frames::notify(cx);
            return;
        }
        let read = cx.background_executor().off(move || {
            if is_pressed && let Some(lock) = found.asks_for() {
                library::allow(git.root(), lock)?;
            }
            let ctx = Ctx::new(git.root(), pressed.from.as_deref().unwrap_or("."));
            let by =
                Fetching { ask_the_shell: &exact::ask_the_shell, fetch: &|want| library::fetch(want, &ctx) };
            let whole = click::with_library(&git, &pressed, found, is_pressed, &by);
            let body = whole.found.first().map(|d| peek::colours(&git, d)).unwrap_or_default();
            anyhow::Ok((whole, body))
        });
        self.peeking.peek_code = Some(cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| match read {
                Ok((whole, body)) => this.code_came(whole, body, is_pressed, cx),
                Err(e) => this.yes_was_not_kept(&e, cx),
            })
            .ok();
        }));
        crate::frames::notify(cx);
    }

    /// The question stands there again.
    fn yes_was_not_kept(&mut self, e: &anyhow::Error, cx: &mut Context<Self>) {
        let Some(open) = self.peeking.peek.get_mut() else { return };
        let peek::State::Found(shown) = &mut open.state else { return };
        shown.code = peek::Found::code_of(&shown.peeked);
        if let Some(Tool::Offers { wrong, .. }) = &mut shown.code {
            *wrong = Some(format!("{e:#}").into());
        }
        crate::frames::notify(cx);
    }

    fn code_came(&mut self, whole: Peeked, body: peek::Body, is_pressed: bool, cx: &mut Context<Self>) {
        let selects = self.code.selection.is_some_and(|s| !s.is_empty() && select::column::is_over(s.column));
        let Some(open) = self.peeking.peek.get_mut() else { return };
        let moved = open.scroll.offset().y != gpui::px(0.);
        open.tell_code(whole, body, is_pressed, !selects && !moved);
        crate::frames::notify(cx);
    }

    pub(super) fn show_what_the_code_says(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.peeking.peek.get_mut() else { return };
        let peek::State::Found(shown) = &mut open.state else { return };
        let is_there = |code: &mut Tool| matches!(code, Tool::Found(..));
        let Some(Tool::Found(_, whole)) = shown.code.take_if(is_there) else { return };
        shown.fill(*whole, Vec::new());
        self.peeking.pick_peek(0, cx);
    }
}
