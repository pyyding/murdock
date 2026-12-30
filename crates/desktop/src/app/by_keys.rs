//! A pull request read, commented on and reviewed with the keyboard alone.

use super::{
    Load, Main, Pane, detail::read::follows_writes::page_up, keyboard::tests::as_the_window,
    review::tests::theirs, tabs::DetailKey,
};
use crate::{
    change::{
        DiffRow,
        tests::{pr_change, pr_change_of},
    },
    keys,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use murdock_core::{
    forge::{AsOf, Forge as _, InlineAnchor, PrState, fake::FakeForge},
    stack::PrField,
};

struct Keyed<'a> {
    main: Entity<Main>,
    cx: &'a mut VisualTestContext,
    fake: std::sync::Arc<FakeForge>,
    id: u64,
    _dir: tempfile::TempDir,
}

/// The page of a pull request that somebody commented on the changed line of.
fn page(test: impl FnOnce(&mut Keyed) + Send) {
    as_the_window(|cx: &mut TestAppContext| {
        let (main, cx, fake, id, _dir) = page_up(cx);
        fake.set_draft("feat", false);
        let host = fake.clone();
        let mut k = Keyed::of(main, cx, fake, id, _dir);
        k.does(|m, _, cx| {
            let mut page = pr_change(host.comments(id).unwrap());
            page.pr = Some(host.get_pr(id).unwrap());
            let source = page.source.as_mut().unwrap();
            (source.me, source.read_at) = (host.signs_as(), Some("abc123".into()));
            source.comments_as_of = AsOf::asked();
            source.comments_asked = source.comments_as_of;
            m.deliver(&DetailKey::Pr { repo: 0, id }, Ok(page), cx);
        });
        test(&mut k);
    });
}

impl<'a> Keyed<'a> {
    fn of(
        main: Entity<Main>,
        cx: &'a mut VisualTestContext,
        fake: std::sync::Arc<FakeForge>,
        id: u64,
        _dir: tempfile::TempDir,
    ) -> Self {
        cx.update(|_, cx| {
            cx.set_reduce_motion(true);
            cx.bind_keys(keys::bindings(&keys::resolve(&Default::default())));
        });
        let mut k = Self { main, cx, fake, id, _dir };
        k.does(|m, window, cx| {
            m.settings = None;
            m.leave_field(window, cx);
        });
        k
    }

    fn does<R>(&mut self, f: impl FnOnce(&mut Main, &mut gpui::Window, &mut gpui::Context<Main>) -> R) -> R {
        super::keyboard::tests::does(&self.main, self.cx, f)
    }

    /// Each pressed and let go, with nothing else asking for a frame.
    fn keys(&mut self, keys: &'static str) {
        for key in keys.split(' ') {
            self.cx.simulate_keystrokes(key);
            self.cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse(key).unwrap() });
            self.cx.run_until_parked();
        }
    }

    fn writes(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.cx.run_until_parked();
    }

    fn sees<R>(&mut self, f: impl FnOnce(&Main) -> R) -> R {
        self.main.read_with(self.cx, |m, _| f(m))
    }

    fn pane(&mut self) -> Pane {
        self.sees(|m| m.reading.pane)
    }

    /// The words of the line that is marked, with its sign.
    fn line(&mut self) -> Option<String> {
        self.sees(|m| {
            let Some(Load::Ready(c)) = m.reading.detail() else { return None };
            let row = m.line_at()?;
            let DiffRow::Line { text, .. } = &c.rows[row] else {
                panic!("the keys are on {row}, which is no line")
            };
            Some(text.whole().to_string())
        })
    }

    fn ringed(&mut self, part: &'static str) -> bool {
        let ring = self.cx.debug_bounds("ring").map(|b| b.center());
        ring.is_some() && self.cx.debug_bounds(part).map(|b| b.center()) == ring
    }

    fn tabs_to(&mut self, part: &'static str) {
        for _ in 0..60 {
            if self.ringed(part) {
                return;
            }
            self.keys("tab");
        }
        panic!("Tab never comes to {part}");
    }

    /// What was said on the host, with the lines it is on.
    fn said(&mut self, body: &str) -> (Option<u32>, Option<u32>, Option<u32>) {
        let all = self.fake.comments(self.id).unwrap();
        let bodies: Vec<_> = all.iter().map(|c| c.body.clone()).collect();
        let said = all.into_iter().find(|c| c.body == body).unwrap_or_else(|| panic!("{bodies:?}"));
        said.inline.map(|a| (a.start_to, a.from, a.to)).unwrap()
    }
}

#[test]
fn escape_out_of_a_comment_gives_the_letters_back_to_the_page() {
    page(|k| {
        k.keys("c");
        assert!(k.sees(|m| m.composer.is_some()), "on the page it is of the change");
        k.keys("escape");
        assert!(k.sees(|m| m.composer.is_none()));
        k.keys("n");
        assert_eq!(k.pane(), Pane::Files);
    });
}

#[test]
fn the_keys_for_the_code_open_it_from_the_page() {
    for (key, line) in [("]", None), ("[", None), ("n", Some("two")), ("p", None)] {
        page(|k| {
            k.keys(key);
            assert_eq!(k.pane(), Pane::Files, "{key}");
            if line.is_some() {
                assert_eq!(k.line().as_deref(), line, "{key}");
            }
        });
    }
}

#[test]
fn a_comment_is_written_on_the_line_the_keys_are_on() {
    page(|k| {
        k.keys("n");
        assert_eq!(k.line().as_deref(), Some("two"));
        k.keys("down");
        assert_eq!(k.line().as_deref(), Some("TWO"));
        k.keys("down");
        assert_eq!(k.line().as_deref(), Some("three"), "past the thread, which is no line");
        k.keys("down up up");
        assert_eq!(k.line().as_deref(), Some("two"), "and no further than the last");
        k.keys("down c");
        k.writes("Why loud?");
        k.keys("ctrl-enter");
        assert_eq!(k.said("Why loud?"), (None, None, Some(2)));
        assert_eq!(k.line().as_deref(), Some("TWO"), "the keys go on from the line");
        k.keys("down");
        assert_eq!(k.line().as_deref(), Some("three"));
    });
}

#[test]
fn a_comment_is_written_on_the_lines_picked_by_the_keys() {
    page(|k| {
        k.keys("n down shift-down c");
        k.writes("Both.");
        k.keys("ctrl-enter");
        assert_eq!(k.said("Both."), (Some(2), None, Some(3)));
        assert_eq!(k.line().as_deref(), Some("three"));
    });
}

#[test]
fn the_key_to_a_thread_goes_on_to_its_answer() {
    page(|k| {
        k.keys("shift-n");
        assert!(k.ringed("reply"), "the ring is on it");
        k.keys("enter");
        k.writes("On it.");
        assert!(k.sees(|m| m.composer.is_some()));
        k.keys("escape");
        assert!(k.ringed("reply"), "Escape goes back to where it was opened");
        k.keys("tab shift-tab");
        assert!(k.ringed("reply"), "and Tab goes on from there");
    });
}

#[test]
fn escape_out_of_the_code_goes_back_to_what_opened_it() {
    page(|k| {
        k.tabs_to("button view-code");
        k.keys("enter");
        assert_eq!(k.pane(), Pane::Files);
        k.keys("escape");
        assert_eq!(k.pane(), Pane::Overview);
        assert!(k.ringed("button view-code"));
    });
}

#[gpui::test]
fn a_comment_is_held_and_sent_with_a_request_for_changes(cx: &mut TestAppContext) {
    let (desk, _origin) = theirs(cx);
    let id = desk.fake.pr("feat").id;
    let mut k = Keyed::of(desk.main, desk.cx, desk.fake, id, desk.dir);
    k.keys("c");
    k.writes("Not yet.");
    k.tabs_to("button start-review");
    k.keys("enter");
    k.tabs_to("button submit-review");
    k.keys("enter tab down down ctrl-enter");
    for _ in 0..20 {
        k.cx.executor().advance_clock(std::time::Duration::from_millis(20));
        k.cx.run_until_parked();
    }
    assert!(k.sees(|m| m.sheet.is_none()), "it is sent");
    assert!(k.fake.comments(id).unwrap().iter().any(|c| c.body == "Not yet."));
    assert!(k.fake.pr("feat").changes_requested_by_me());
    assert!(k.cx.debug_bounds("ring").is_some(), "the keyboard is beside the button that is gone");
}

#[test]
fn a_comment_begun_on_the_page_is_on_the_page() {
    page(|k| {
        k.keys("c");
        assert!(k.pane() == Pane::Overview && k.sees(|m| m.composer.is_some()));
    });
}

#[test]
fn a_pointer_that_moved_after_the_keys_says_which_line_goes() {
    page(|k| {
        k.keys("n");
        let on = k.sees(|m| m.code.at).unwrap();
        assert_eq!(k.sees(|m| m.strike_target()), Some((on, on)));
        k.does(|m, _, _| {
            m.code.hovered_line = Some(on + 1);
            assert_eq!(m.strike_target(), Some((on + 1, on + 1)));
        });
        k.keys("down up");
        assert_eq!(k.sees(|m| m.strike_target()), Some((on, on)));
        k.keys("tab");
        assert_eq!(k.sees(|m| m.strike_target()), None, "the tree has the keys");
    });
}

#[test]
fn the_arrows_go_on_from_the_lines_the_mouse_picked() {
    page(|k| {
        k.keys("n");
        let on = k.sees(|m| m.code.at).unwrap();
        k.does(|m, _, _| (m.code.lines, m.code.at) = (Some((on, on + 1)), None));
        k.keys("shift-down");
        assert_eq!(k.line().as_deref(), Some("three"));
        assert_eq!(k.sees(|m| m.code.lines).unwrap().0, on);
    });
}

#[test]
fn a_hunk_gone_to_from_an_answer_has_the_keyboard() {
    page(|k| {
        k.keys("n shift-n");
        assert!(k.line().is_none(), "the answer has it");
        k.keys("p");
        assert!(k.line().is_some());
    });
}

#[test]
fn the_arrows_walk_the_threads_while_their_list_has_the_keys() {
    page(|k| {
        k.keys("n");
        let on = k.sees(|m| m.code.at);
        k.does(|m, _, cx| m.toggle_threads(cx));
        k.keys("down");
        assert_eq!(k.sees(|m| m.code.at), on, "the line stays");
        assert!(k.line().is_none() && k.sees(|m| m.reading.nav.at.get().is_some()));
    });
}

/// Whatever stands between the start of a hunk and its first changed line, and wherever the view was scrolled.
#[test]
fn the_keys_for_hunks_reach_each_of_them() {
    page(|k| {
        k.cx.simulate_resize(gpui::size(gpui::px(1440.), gpui::px(400.)));
        let long = "A long story.\n\n".repeat(60);
        k.fake.comment_as("bo", k.id, &long, Some(InlineAnchor::line("dir/a.rs", Some(1), None)));
        let more: String = (1..60).map(|n| format!("+more {n}\n")).collect();
        let diff = format!(
            "diff --git a/dir/a.rs b/dir/a.rs\n--- a/dir/a.rs\n+++ b/dir/a.rs\n\
             @@ -1,2 +1,3 @@\n one\n+first\n two\n@@ -90,1 +91,60 @@\n far\n{more}"
        );
        let (host, id) = (k.fake.clone(), k.id);
        k.does(|m, _, cx| {
            let mut page = pr_change_of(&diff, host.comments(id).unwrap());
            page.pr = Some(host.get_pr(id).unwrap());
            m.deliver(&DetailKey::Pr { repo: 0, id }, Ok(page), cx);
        });
        k.keys("n");
        assert_eq!(k.line().as_deref(), Some("first"));
        k.keys("n");
        assert_eq!(k.line().as_deref(), Some("more 1"), "past the thread that fills the view");
        k.does(|m, _, _| {
            let row = m.code.at.take().unwrap();
            let Some(Load::Ready(c)) = m.reading.detail() else { panic!("it is read") };
            let at = m.reading.rows_in_front(c).iter().position(|r| *r == row).unwrap();
            let code = m.reading.detail_view.code_handle(c).unwrap();
            code.scroll_to_item_strict(at + 1, gpui::ScrollStrategy::Top);
        });
        k.keys("p");
        assert_eq!(k.line().as_deref(), Some("more 1"), "the one just above the view");
        k.keys("p");
        assert_eq!(k.line().as_deref(), Some("first"));
    });
}

/// The title and the description open for writing by Tab and Enter or Space, and their names are told. The ring stands
/// on the box that lights up under the pointer.
#[test]
fn the_title_and_the_description_open_by_a_key() {
    for described in [false, true] {
        page(|k| {
            let name = if described { "Edit the description" } else { "Add a description" };
            let id = k.id;
            k.does(|m, _, cx| {
                let mut page = pr_change(Vec::new());
                page.pr = Some(m.repos[0].session.forge.get_pr(id).unwrap());
                if described {
                    let text = "See [it](https://example.com)\n\n- [ ] one\n- [x] two";
                    page.description = text.to_string().into();
                }
                m.deliver(&DetailKey::Pr { repo: 0, id }, Ok(page), cx);
            });
            let open = |k: &mut Keyed| k.sees(|m| m.editing.pr_edit.as_ref().map(|e| e.field));
            for (part, field, key) in [
                ("edit-title", PrField::Title, "enter"),
                ("edit-title", PrField::Title, "space"),
                ("edit-description", PrField::Description, "enter"),
                ("edit-description", PrField::Description, "space"),
            ] {
                k.tabs_to(part);
                let before = k.sees(|m| {
                    super::composer::written_description(m.reading.detail().and_then(Load::ready).unwrap())
                });
                k.keys(key);
                assert_eq!(open(k), Some(field), "{part} by {key}");
                let typed = k.does(|m, _, cx| m.editing.pr_edit.as_ref().unwrap().input.read(cx).text(cx));
                assert!(
                    !typed.starts_with([' ', '\n']) && !typed.ends_with([' ', '\n']),
                    "the key is not typed: {typed:?}"
                );
                assert!(field == PrField::Title || typed == before, "{typed:?}");
                k.keys("escape");
                assert_eq!(open(k), None);
            }
            let told = |k: &mut Keyed| {
                murdock_kit::control::heard_told();
                k.cx.update(|window, _| window.refresh());
                k.cx.run_until_parked();
                let all = murdock_kit::control::heard_told();
                all.into_iter()
                    .filter(|one| one.press.is_some())
                    .filter_map(|one| one.name)
                    .collect::<Vec<_>>()
            };
            let has = told(k);
            for one in ["Edit the title", name] {
                assert_eq!(has.iter().filter(|told| *told == one).count(), 1, "{one} in {has:?}");
            }
            // Merged, it is read alone.
            k.does(|m, _, cx| {
                let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!("no page") };
                c.pr.as_mut().unwrap().state = PrState::Merged;
                crate::frames::notify(cx);
            });
            let has = told(k);
            assert!(!has.iter().any(|told| *told == "Edit the title" || *told == name), "{has:?}");
        });
    }
}
