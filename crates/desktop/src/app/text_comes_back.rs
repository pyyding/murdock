//! Law:              A title or a description that could not be saved comes back to the person as they typed it, in its
//!                   editor, on the page it is of. It takes the keyboard from nobody who types. An editor
//!                   opened meanwhile starts with it, and one that a newer save has in it does not come back.
//! Source:           the audit of 2026-12-27, 34-b1: the text was gone, and a line said that saving had failed.
//! Domain:           a title, a description, and what is written into one from outside its editor (a table's cell, a
//!                   task); the page in front, left, on its code or merged; a comment being typed; a second save behind the first;
//!                   a save that was cancelled.
//! Reference:        what was typed.
//! Production path:  `Main::save_pr_edit` and `save_description`, on a window, with `FakeForge` as the host.
//! Prove it rejects: before it, nothing came back in any of these.

use super::{Load, Main, keyboard::tests::as_the_window, tabs::DetailKey};
use crate::app::detail::read::follows_writes::page_up;
use gpui::{Entity, TestAppContext, VisualTestContext};
use murdock_core::{
    forge::{Forge as _, PrState, fake::FakeForge},
    stack::PrField::{self, Description, Title},
};

const WRITE: &str = "update_pr_text";

struct Window<'a> {
    main: Entity<Main>,
    cx: &'a mut VisualTestContext,
    fake: std::sync::Arc<FakeForge>,
    key: DetailKey,
    _dir: tempfile::TempDir,
}

impl<'a> Window<'a> {
    /// The page of my own pull request.
    fn up(cx: &'a mut TestAppContext) -> Self {
        let (main, cx, fake, id, _dir) = page_up(cx);
        cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
        let w = Self { main, cx, fake, key: DetailKey::Pr { repo: 0, id }, _dir };
        w.main.update(w.cx, |m, cx| {
            m.settings = None;
            m.composer = None;
            crate::frames::notify(cx);
        });
        w.mine();
        w
    }

    fn mine(&self) {
        self.main.update(&mut self.cx.clone(), |m, _| {
            let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!("no page") };
            c.pr.as_mut().unwrap().author_is_me = true;
        });
    }

    fn types(&mut self, field: PrField, text: &str) {
        self.main.update_in(self.cx, |m, window, cx| {
            m.open_pr_edit(field, window, cx);
            m.editing.pr_edit.as_ref().unwrap().input.update(cx, |f, cx| f.set_text(text, cx));
        });
    }

    fn saves(&mut self, field: PrField, text: &str) {
        self.types(field, text);
        self.main.update_in(self.cx, |m, window, cx| m.save_pr_edit(window, cx));
    }

    /// Until the host was asked to write `n` times and all of it was answered.
    fn answered(&mut self, n: usize) {
        for _ in 0..500 {
            self.cx.run_until_parked();
            if self.fake.calls(WRITE) >= n && self.main.read_with(self.cx, |m, _| !m.ops.any_of(|_| true)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(self.fake.calls(WRITE), n);
        self.main.update(self.cx, |_, cx| crate::frames::notify(cx));
        self.cx.run_until_parked();
    }

    fn open(&mut self) -> Option<(PrField, String)> {
        self.main.read_with(self.cx, |m, cx| m.editing.pr_edit.as_ref().map(|e| (e.field, e.text(cx))))
    }

    fn offers(&mut self) -> Vec<&'static str> {
        self.main.read_with(self.cx, |m, _| m.notices.toasts.read(|t| t.action.as_ref().map(|a| a.label())))
    }

    fn shown(&mut self) -> String {
        self.main.read_with(self.cx, |m, _| match m.reading.detail() {
            Some(Load::Ready(c)) => super::composer::written_description(c),
            _ => panic!("no page"),
        })
    }
}

fn comes_back(cx: &mut TestAppContext) {
    let mut w = Window::up(cx);
    let mut asked = 0;
    for (field, text) in [(Description, "Why it is so.\n\nAnd how."), (Title, "A better title")] {
        w.fake.fail_next(WRITE, 1, "the host is down");
        w.saves(field, text);
        asked += 1;
        w.answered(asked);
        assert_eq!(w.open(), Some((field, text.to_string())));
        assert_ne!(w.shown(), text, "what is read is what the host has");
        // Escape asks before it lets a description go, and lets a title go.
        w.cx.simulate_keystrokes(if field == Title { "escape" } else { "escape escape" });
        w.cx.run_until_parked();
        assert_eq!(w.open(), None);
        assert_eq!(w.fake.calls(WRITE), asked, "nothing is sent again by itself");
    }
}

#[test]
fn what_could_not_be_saved_is_open_again() {
    as_the_window(comes_back);
}

/// A table's cell and a task are written into the description by `save_description`.
fn cell(cx: &mut TestAppContext) {
    let mut w = Window::up(cx);
    let text = "| a |\n| - |\n| typed |";
    w.fake.fail_next(WRITE, 1, "the host is down");
    w.main.update(w.cx, |m, cx| m.save_description(text.into(), cx));
    w.answered(1);
    assert_eq!(w.open(), Some((Description, text.to_string())));
}

#[test]
fn a_cell_that_could_not_be_saved_is_open_again() {
    as_the_window(cell);
}

fn waits(cx: &mut TestAppContext) {
    let mut w = Window::up(cx);
    w.fake.fail_next(WRITE, 1, "the host is down");
    w.saves(Description, "Typed");
    w.main.update_in(w.cx, |m, window, cx| m.open_composer(None, window, cx));
    w.answered(1);
    assert_eq!(w.open(), None, "somebody types a comment");
    w.cx.simulate_input("so far");
    let comment = w.main.read_with(w.cx, |m, cx| m.composer.as_ref().unwrap().input.read(cx).text(cx));
    assert_eq!(comment, "so far");
    w.main.update_in(w.cx, |m, window, cx| {
        m.composer = None;
        m.leave_field(window, cx);
        crate::frames::notify(cx);
    });
    w.cx.run_until_parked();
    assert_eq!(w.open(), Some((Description, "Typed".into())));
}

#[test]
fn it_takes_the_keyboard_from_nobody_who_types() {
    as_the_window(waits);
}

/// The description was opened anew while the comment was typed: the editor starts with what was typed before.
fn opened_first(cx: &mut TestAppContext) {
    let mut w = Window::up(cx);
    w.fake.fail_next(WRITE, 1, "the host is down");
    w.saves(Description, "First");
    w.main.update_in(w.cx, |m, window, cx| m.open_composer(None, window, cx));
    w.answered(1);
    w.main.update_in(w.cx, |m, window, cx| m.open_pr_edit(Description, window, cx));
    assert_eq!(w.open(), Some((Description, "First".into())));
    w.saves(Description, "First, and more");
    w.answered(2);
    w.main.update_in(w.cx, |m, window, cx| {
        m.composer = None;
        m.leave_field(window, cx);
        crate::frames::notify(cx);
    });
    w.cx.run_until_parked();
    assert_eq!(w.open(), None, "nothing older waits behind it");
}

#[test]
fn an_editor_opened_first_starts_with_it() {
    as_the_window(opened_first);
}

/// The host took the first of two and refused the second: the page shows the first.
fn half(cx: &mut TestAppContext) {
    let mut w = Window::up(cx);
    let key = w.key.clone();
    w.main.update(w.cx, |m, cx| {
        let [first, second] = ["First", "Second"].map(|text| m.text_is_saved(&key, Description, text, false));
        m.text_went(first);
        m.text_stayed(second, &anyhow::anyhow!("the host is down"), cx);
    });
    assert_eq!(w.shown(), "First");
    w.cx.run_until_parked();
    assert_eq!(w.open(), Some((Description, "Second".into())));
}

#[test]
fn the_page_shows_what_the_host_took_of_two() {
    as_the_window(half);
}

/// The person presses Cancel before the host answers. The typed title is not what the page has, so Enter sends it.
fn cancelled(cx: &mut TestAppContext) {
    let mut w = Window::up(cx);
    w.saves(Title, "A better title");
    let later = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let page = w.main.update(w.cx, |m, cx| {
        let id = m.ops.cancellable(later).expect("a write").id;
        let page = m.reading.detail.take();
        m.cancel_op(id, cx);
        page
    });
    w.answered(0);
    w.main.update(w.cx, |m, cx| {
        // Nothing here reads a page.
        m.reading.detail = page;
        m.rebuild_list();
        crate::frames::notify(cx);
    });
    w.mine();
    w.cx.run_until_parked();
    assert_eq!(w.open(), Some((Title, "A better title".into())));
    w.main.update_in(w.cx, |m, window, cx| m.save_pr_edit(window, cx));
    w.answered(1);
}

#[test]
fn a_cancelled_one_is_open_again() {
    as_the_window(cancelled);
}

/// The code is in front: the line that says so leads to where it opens.
fn on_the_files(cx: &mut TestAppContext) {
    let mut w = Window::up(cx);
    w.fake.fail_next(WRITE, 1, "the host is down");
    w.saves(Description, "Typed");
    w.main.update(w.cx, |m, _| m.reading.pane = super::Pane::Files);
    w.answered(1);
    assert_eq!((w.open(), w.offers()), (None, vec!["Edit again"]));
    let page = w.main.update(w.cx, |m, _| m.reading.detail.take());
    w.main.update(w.cx, |m, cx| {
        m.edit_again(w.key.clone(), cx);
        // Nothing here reads a page.
        (m.reading.detail_key, m.reading.detail) = (Some(w.key.clone()), page);
        crate::frames::notify(cx);
    });
    w.cx.run_until_parked();
    assert_eq!(w.open(), Some((Description, "Typed".into())));
}

#[test]
fn from_the_code_it_leads_to_the_editor() {
    as_the_window(on_the_files);
}

/// A teammate merged it meanwhile: there is no editor for it, and what was typed can be copied.
fn merged(cx: &mut TestAppContext) {
    let mut w = Window::up(cx);
    w.fake.fail_next(WRITE, 1, "it is merged");
    w.saves(Description, "Typed");
    w.main.update(w.cx, |m, _| {
        let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!("no page") };
        c.pr.as_mut().unwrap().state = PrState::Merged;
    });
    w.answered(1);
    assert_eq!(w.open(), None);
    assert!(w.offers().contains(&"Copy what you typed"), "{:?}", w.offers());
    assert!(w.main.read_with(w.cx, |m, _| m.editing.unsaved.is_empty()));
}

#[test]
fn one_that_can_no_longer_be_changed_can_be_copied() {
    as_the_window(merged);
}

fn left(cx: &mut TestAppContext) {
    let mut w = Window::up(cx);
    w.fake.fail_next(WRITE, 1, "the host is down");
    w.saves(Description, "Typed");
    let page = w.main.update(w.cx, |m, _| (m.reading.detail_key.take(), m.reading.detail.take()));
    w.answered(1);
    assert_eq!(w.open(), None);
    assert_eq!(w.offers(), ["Edit again"]);
    w.main.update(w.cx, |m, cx| {
        (m.reading.detail_key, m.reading.detail) = page;
        crate::frames::notify(cx);
    });
    w.cx.run_until_parked();
    assert_eq!(w.open(), Some((Description, "Typed".into())));
}

#[test]
fn it_waits_for_its_page_and_says_where() {
    as_the_window(left);
}

fn newer(cx: &mut TestAppContext) {
    let mut w = Window::up(cx);
    w.fake.fail_next(WRITE, 1, "the host is down");
    w.saves(Description, "First");
    w.saves(Description, "First, and more");
    w.answered(2);
    assert_eq!(w.open(), None, "the second is saved, with the first in it");
    let DetailKey::Pr { id, .. } = w.key else { unreachable!() };
    assert_eq!(w.fake.get_pr(id).unwrap().description, "First, and more");
}

#[test]
fn an_older_one_does_not_come_back_over_a_newer() {
    as_the_window(newer);
}

/// The page went as the field was left: what was typed was thrown away before it was sent.
fn unread(cx: &mut TestAppContext) {
    let mut w = Window::up(cx);
    w.types(Title, "Typed");
    let page = w.main.update(w.cx, |m, _| m.reading.detail.replace(super::Read::new()));
    w.main.update_in(w.cx, |m, window, cx| m.save_pr_edit(window, cx));
    w.main.update(w.cx, |m, cx| {
        m.reading.detail = page;
        crate::frames::notify(cx);
    });
    w.cx.run_until_parked();
    assert_eq!(w.open(), Some((Title, "Typed".into())));
}

#[test]
fn one_saved_while_its_page_is_read_is_kept() {
    as_the_window(unread);
}

/// Astrid's: open for writing until the host says it is not. One it refuses comes back, or can be copied once it says so.
fn theirs(cx: &mut TestAppContext) {
    let mut w = Window::up(cx);
    let DetailKey::Pr { id, .. } = w.key else { unreachable!() };
    w.fake.set_author("feat", "Astrid");
    w.main.update(w.cx, |m, _| {
        let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!("no page") };
        let pr = c.pr.as_mut().unwrap();
        (pr.author, pr.author_is_me) = ("Astrid".into(), false);
    });
    let host_says = |w: &mut Window, says: &str| {
        w.fake.require(says);
        let rules = w.fake.merge_rules(&w.fake.pr("feat")).unwrap();
        w.main.update(w.cx, |m, cx| {
            let answer = Some(murdock_core::forge::rules::Answer::of(rules));
            m.reading.rules = vec![((0, id), super::state::RulesHeld { answer, ..Default::default() })];
            crate::frames::notify(cx);
        });
    };
    let editable = |w: &mut Window| {
        w.main.read_with(w.cx, |m, _| match m.reading.detail() {
            Some(Load::Ready(c)) => m.pr_text_editable(c),
            _ => panic!("no page"),
        })
    };
    w.main.update(w.cx, |m, _| m.reading.rules.clear());
    assert!(editable(&mut w), "nobody said no");
    for (says, may) in [("", true), ("edits", true), ("edits=no", false)] {
        host_says(&mut w, says);
        assert_eq!(editable(&mut w), may, "{says:?}");
    }

    host_says(&mut w, "");
    w.fake.refuse_next(WRITE, 1, "403 no");
    w.saves(Description, "Typed");
    w.answered(1);
    assert_eq!(w.open(), Some((Description, "Typed".into())));
    w.main.update_in(w.cx, |m, window, cx| m.save_pr_edit(window, cx));
    host_says(&mut w, "edits=no");
    w.main.update(w.cx, |m, cx| {
        let key = w.key.clone();
        m.text_waits(key, Title, "Typed too".into());
        crate::frames::notify(cx);
    });
    w.cx.run_until_parked();
    assert_eq!(w.open(), None);
    assert!(w.offers().contains(&"Copy what you typed"), "{:?}", w.offers());
}

#[test]
fn a_teammates_is_open_for_writing_until_the_host_says_no() {
    as_the_window(theirs);
}
