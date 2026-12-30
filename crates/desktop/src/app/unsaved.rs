//! What was typed over a title or a description, from its save until the host has it. One that could not be saved, or
//! that nobody answered, is opened again in its editor: at once on its page, else when the person is back there.

use gpui::{Context, Window};
use murdock_core::forge::PrState;
use murdock_core::review::words::Unsent;
use murdock_core::stack::PrField;

use super::{Load, Main, Pane, runner::OpSpec, tabs::DetailKey, toasts::ToastAct};

/// What a page shows of a title or a description, to put it back.
#[derive(Clone, Default)]
pub(super) struct Before {
    pub drawn: String,
    pub raw: Option<String>,
    pub words: Option<Unsent>,
}

pub(super) struct Unsaved {
    /// Among the guesses of its write (`OpSpec::guesses`), by which one that nobody answered is found.
    id: u64,
    key: DetailKey,
    field: PrField,
    text: String,
    /// What the host has without it.
    before: Before,
    /// What waits for the push with it, as the page shows it.
    words: Option<Unsent>,
    /// It goes out with the push.
    waits: bool,
    now: Now,
}

#[derive(PartialEq)]
enum Now {
    Sent,
    /// Sent, and so is a newer one with this one in it.
    Followed,
    Waits,
}

/// As the write is called.
pub(super) fn saving(key: &DetailKey, field: PrField) -> String {
    format!("saving the {} of {}", field.label(), key.target())
}

impl Unsaved {
    fn is_of(&self, key: &DetailKey, field: PrField) -> bool {
        (&self.key, self.field) == (key, field)
    }
}

impl super::state::Editing {
    /// The page `from` is `to` now: what is written on it, or on its way from it, is that page's.
    pub(super) fn goes_on(&mut self, from: &DetailKey, to: &DetailKey) {
        let keys = self.unsaved.iter_mut().map(|u| &mut u.key);
        let keys = keys.chain(self.pr_edit.as_mut().map(|e| &mut e.key));
        let keys = keys.chain(self.picked_picture.as_mut().map(|(key, _)| key));
        let keys = keys.chain(self.media_note.as_mut().map(|(key, _)| key));
        keys.filter(|key| *key == from).for_each(|key| *key = to.clone());
    }

    /// `shown`, and what stands instead where a save that is on its way did not land or has not yet.
    pub(super) fn may_stand(&self, key: &DetailKey, field: PrField, shown: String) -> Vec<String> {
        let mut out = vec![shown];
        for u in self.unsaved.iter().filter(|u| u.is_of(key, field) && u.now != Now::Waits) {
            let held = u.before.words.as_ref().and_then(|w| w.of(field)).map(|w| w.text.clone());
            let was = held.or_else(|| u.before.raw.clone()).unwrap_or_else(|| u.before.drawn.clone());
            out.extend([u.text.clone(), was]);
        }
        out
    }

    /// The newest that waits for the editor of `field`, which opens with it.
    pub(super) fn take_waiting(&mut self, key: &DetailKey, field: PrField) -> Option<String> {
        let waits = |u: &Unsaved| u.now == Now::Waits && u.is_of(key, field);
        let at = self.unsaved.iter().rposition(waits)?;
        Some(self.unsaved.remove(at).text)
    }
}

impl Main {
    /// The page shows `text` as saved, here (`waits`) or on the host.
    pub(super) fn text_is_saved(&mut self, key: &DetailKey, field: PrField, text: &str, waits: bool) -> u64 {
        let mut before = self.reading.show_pr_text(field, text, waits);
        for u in self.editing.unsaved.iter_mut().filter(|u| u.is_of(key, field) && u.now != Now::Waits) {
            before = u.before.clone();
            u.now = Now::Followed;
        }
        let id = self.cards.guesses.carried();
        let (key, text) = (key.clone(), text.to_string());
        let words = match self.reading.detail() {
            Some(Load::Ready(c)) => c.words.clone(),
            _ => None,
        };
        self.editing.unsaved.push(Unsaved { id, key, field, text, before, words, waits, now: Now::Sent });
        id
    }

    pub(super) fn text_went(&mut self, id: u64) {
        let Some(at) = self.editing.unsaved.iter().position(|u| u.id == id) else { return };
        let went = self.editing.unsaved.remove(at);
        for u in self.editing.unsaved.iter_mut().filter(|u| u.is_of(&went.key, went.field)) {
            let raw = if went.waits { went.before.raw.clone() } else { Some(went.text.clone()) };
            u.before = Before { drawn: went.text.clone(), raw, words: went.words.clone() };
        }
    }

    pub(super) fn text_stayed(&mut self, id: u64, e: &anyhow::Error, cx: &mut Context<Self>) {
        crate::frames::notify(cx);
        let what = self.editing.unsaved.iter().find(|u| u.id == id).map(|u| saving(&u.key, u.field));
        let act = self.gives_back(id);
        self.fail_with_or(what.as_deref().unwrap_or("saving"), e, act);
    }

    /// `spec` ended with no answer.
    pub(super) fn text_unanswered(&mut self, spec: &OpSpec) {
        for id in &spec.guesses {
            let what = self.editing.unsaved.iter().find(|u| u.id == *id);
            let what = what.map(|u| format!("The {} of {} was not saved", u.field.label(), u.key.target()));
            if let (act @ Some(_), Some(what)) = (self.gives_back(*id), what) {
                self.warn(what, act);
            }
        }
    }

    /// It waits to be opened, unless a newer one has it. What it returns leads to where it opens, if that is elsewhere.
    fn gives_back(&mut self, id: u64) -> Option<ToastAct> {
        let at = self.editing.unsaved.iter().position(|u| u.id == id && u.now != Now::Waits)?;
        if self.editing.unsaved[at].now == Now::Followed {
            self.editing.unsaved.remove(at);
            return None;
        }
        let u = &mut self.editing.unsaved[at];
        u.now = Now::Waits;
        let here = self.reading.detail_key.as_ref() == Some(&u.key);
        if here {
            self.reading.put_pr_text_back(u.field, u.before.clone());
        }
        (!here || self.reading.pane != Pane::Overview).then(|| ToastAct::EditAgain(u.key.clone()))
    }

    /// `text` was never sent, and is wanted again.
    pub(super) fn text_waits(&mut self, key: DetailKey, field: PrField, text: String) {
        let id = self.cards.guesses.carried();
        let (before, words, waits) = Default::default();
        self.editing.unsaved.push(Unsaved { id, key, field, text, before, words, waits, now: Now::Waits });
    }

    /// To the page of `key`, where what waits opens.
    pub(super) fn edit_again(&mut self, key: DetailKey, cx: &mut Context<Self>) {
        self.go_in_place(key, cx);
        self.reading.set_pane(Pane::Overview);
        crate::frames::notify(cx);
    }

    /// The first that waits for the page in front, and whether that page can still be written to.
    fn next_unsaved(&self) -> Option<(usize, bool)> {
        let here = |u: &Unsaved| u.now == Now::Waits && self.reading.detail_key.as_ref() == Some(&u.key);
        let at = self.editing.unsaved.iter().position(here)?;
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        let closed = c.local.is_none() && c.pr.as_ref().is_some_and(|p| p.state != PrState::Open);
        (closed || Self::pr_text_editable(c)).then_some((at, !closed))
    }

    /// Nobody types or has something else open.
    fn may_open_text(&self, window: &Window, cx: &gpui::App) -> bool {
        self.editing.pr_edit.is_none()
            && self.reading.pane == Pane::Overview
            && !self.covered()
            && self.dialog().is_none()
            && !crate::field::typing(window, cx)
    }

    pub(super) fn open_unsaved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let due = self.next_unsaved().is_some_and(|(_, open)| !open || self.may_open_text(window, cx));
        if !due {
            return;
        }
        cx.defer_in(window, |this, window, cx| match this.next_unsaved() {
            Some((at, true)) if this.may_open_text(window, cx) => {
                this.open_pr_edit(this.editing.unsaved[at].field, window, cx)
            }
            Some((at, false)) => {
                let u = this.editing.unsaved.remove(at);
                let what = format!("The {} of {} can no longer be changed", u.field.label(), u.key.target());
                this.warn(what, Some(ToastAct::CopyTyped(u.text)));
                crate::frames::notify(cx);
            }
            _ => {}
        });
    }
}
