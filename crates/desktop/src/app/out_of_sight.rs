//! The page of a pull request and its code are two places. What is pressed on the one never changes the other
//! where nobody sees it.

use super::{
    Load, Main, MenuFor, Pane, detail::read::follows_writes::page_up, keyboard::tests::as_the_window,
    menu::MenuAct, review::Act, tabs::DetailKey,
};
use crate::{
    change::{DiffRow, tests::pr_change_of},
    diffview::Side,
    keys,
    select::{Selection, Spot, column},
};
use gpui::{Entity, TestAppContext, VisualTestContext, point, px, size};
use murdock_core::forge::{Comment, Forge as _, InlineAnchor, fake::FakeForge};
use murdock_core::review::drafts::{Draft, Place};

const FILES: [&str; 2] = ["dir/a.rs", "dir/b.rs"];
/// How far down the page the person is as they leave it.
const DOWN: f32 = -40.;
/// A comment held for a review whose line is gone.
const HELD: u64 = murdock_core::review::pending::PENDING_ID_BASE + 1;

struct Pressed<'a> {
    main: Entity<Main>,
    cx: &'a mut VisualTestContext,
    fake: std::sync::Arc<FakeForge>,
    id: u64,
    _dir: tempfile::TempDir,
}

impl Pressed<'_> {
    fn does<R>(&mut self, f: impl FnOnce(&mut Main, &mut gpui::Window, &mut gpui::Context<Main>) -> R) -> R {
        super::keyboard::tests::does(&self.main, self.cx, f)
    }

    fn presses(&mut self, key: &'static str) {
        self.cx.simulate_keystrokes(key);
        let last = key.split(' ').next_back().unwrap();
        self.cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse(last).unwrap() });
        self.cx.run_until_parked();
    }

    fn pane(&mut self) -> Pane {
        self.does(|m, _, _| m.reading.pane)
    }

    fn down(&mut self) -> gpui::Pixels {
        self.does(|m, _, _| m.reading.detail_view.overview.offset().y)
    }

    fn said(&mut self) -> bool {
        self.does(|m, _, _| !m.notices.toasts.is_empty())
    }

    /// Opens the page anew, and does in its code all that [`left`] says.
    fn leaves_the_code(&mut self, side: Side) {
        let page = pull_request(&self.fake, self.id);
        let id = self.id;
        self.does(|m, window, cx| {
            m.settings = None;
            m.window.keys_open = false;
            m.composer = None;
            m.running.merge.shut();
            m.sheet.shut();
            m.close_palette(cx);
            m.close_history(cx);
            m.history.closed = crate::history::Trail::new(4);
            m.switch_tab(None, cx);
            m.tabs.clear();
            m.reading.drop_all_kept();
            m.reading.kept.push((DetailKey::Pr { repo: 0, id }, page, std::time::Instant::now()));
            m.open_pr(0, id, cx);
            m.leave_field(window, cx);
        });
        let on = Place::Lines { anchor: InlineAnchor::line(FILES[1], Some(120), None), head: None };
        self.keeps(draft(on));
        self.does(|m, _, _| {
            assert_eq!(m.reading.pane, Pane::Overview);
        });
        self.does(|m, _, _| m.reading.detail_view.overview.set_offset(point(px(0.), px(DOWN))));
        assert_eq!(self.down(), px(DOWN));
        self.does(|m, window, cx| {
            m.reading.open_files(cx);
            m.open_find(window, cx);
            let (_, view) = m.reading.front().unwrap();
            view.jump(1);
            view.jump(0);
            let find = view.ide.find.as_ref().unwrap().input.clone();
            find.update(cx, |f, cx| f.set_text("line", cx));
            m.code.strikes = Some((0, "feat".into(), super::code::Strikes::Amend));
            m.strike_lines(10, 10, cx);
        });
        self.does(|m, window, cx| {
            m.find_step(0, 1, cx);
            let [from, to] = [0, 4].map(|byte| Spot { at: 6.into(), byte });
            m.code.selection = Some(Selection::all(column::code(0), from, to));
            (m.code.lines, m.code.hovered_line) = (Some((8, 9)), Some(12));
            m.leave_field(window, cx);
        });
        self.does(|m, _, _| {
            let view = &mut m.reading.detail_view;
            view.ide.code[0].0.borrow().base_handle.set_offset(point(px(0.), px(-600.)));
            m.reading.keys_to(side);
            m.notices.toasts = Default::default();
        });
    }

    fn keeps(&mut self, draft: Draft) {
        let key = DetailKey::Pr { repo: 0, id: self.id };
        self.does(|m, _, cx| {
            let from = m.session_of(&key).unwrap();
            m.edit_drafts(&from, &key, cx, move |d| {
                d.take(draft.id);
                d.keep(draft.clone());
            });
        });
    }

    /// Back to the page, by the button in the strip.
    fn comes_back(&mut self) {
        self.does(|m, _, _| m.reading.fill_pane(false));
    }

    /// The first row on the screen of the code, and the file it is in.
    fn code_at(&mut self) -> (usize, usize) {
        self.does(|m, _, _| {
            let Some(Load::Ready(c)) = m.reading.detail() else { panic!("it is read") };
            let view = &m.reading.detail_view;
            let file = view.current_file(c).expect("a file is open");
            (file, view.section(0, c).unwrap().files[file].rows[view.top_row(c)])
        })
    }

    /// What a person had in the code, all of it, and would find changed there. Nothing where the page was left.
    fn code(&mut self) -> String {
        self.main.update(self.cx, |m, cx| {
            let Some(Load::Ready(c)) = m.reading.detail() else { return String::new() };
            let (view, ide) = (&m.reading.detail_view, &m.reading.detail_view.ide);
            let pane = ide.pane().unwrap();
            let folded: std::collections::BTreeSet<_> = pane.folded.iter().collect();
            let find = ide.find.as_ref().map(|f| {
                (f.input.read(cx).text(cx), f.opts, f.hits.current().map(|hit| (hit.row, hit.range.clone())))
            });
            let scrolled = ide.code[0].0.borrow().base_handle.offset();
            let tabs = (&pane.open, pane.active, pane.cursor, folded, view.side());
            format!("{tabs:?} {scrolled:?} {find:?} {:?} {}", view.picks(), c.rows.len())
        })
    }
}

/// A pull request of two long files, with one draft on a line of the second, whose code was read and left: two
/// tabs, scrolled, a search open, a line struck out, a line selected, one picked in the gutter and one pointed at.
fn left(cx: &mut TestAppContext) -> Pressed<'_> {
    let (main, cx, fake, id, _dir) = page_up(cx);
    fake.set_draft("feat", false);
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        cx.bind_keys(keys::bindings(&keys::resolve(&Default::default())));
    });
    cx.simulate_resize(size(px(1440.), px(500.)));
    let mut w = Pressed { main, cx, fake, id, _dir };
    w.leaves_the_code(Side::Tree);
    w
}

/// Words that were left, kept as the app keeps them.
pub(super) fn draft(on: Place) -> Draft {
    Draft {
        id: 1,
        on,
        body: "Not said yet.".into(),
        caret: 0,
        failed: false,
        stayed: false,
        sending: None,
        known: None,
        over: None,
    }
}

fn pull_request(fake: &FakeForge, id: u64) -> crate::change::Change {
    let hunk = |from: u32| {
        let lines: String = (from..from + 40).map(|n| format!("+line {n}\n")).collect();
        format!("@@ -{},0 +{from},40 @@\n{lines}", from / 100)
    };
    let hunks: String = [1, 101, 201].map(hunk).concat();
    let file = |path| format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n{hunks}");
    let lost = InlineAnchor { path: FILES[1].into(), ..InlineAnchor::line(FILES[1], None, None) };
    let held =
        Comment { id: HELD, pending: true, inline: Some(lost), ..fake.comments(id).unwrap().remove(0) };
    let mut c = pr_change_of(&FILES.map(file).concat(), vec![held]);
    c.pr = Some(fake.get_pr(id).unwrap());
    c.description = "Words to scroll past.\n\n".repeat(40).into();
    c
}

/// The page the person came back to, by the button in the strip.
fn on_the_page(cx: &mut TestAppContext) -> Pressed<'_> {
    let mut w = left(cx);
    w.comes_back();
    w
}

fn has_words(key: &str) -> bool {
    ["undo-strike", "redo-strike", "strike"].contains(&key)
}

/// The law: a key pressed on the page leaves the code as it was, or shows it.
fn keys_over(over: Pane, sides: &[Side]) {
    let mut wrong = Vec::new();
    as_the_window(|cx| {
        let mut w = left(cx);
        for (shortcut, &side) in keys::SHORTCUTS.iter().flat_map(|s| sides.iter().map(move |side| (s, side)))
        {
            w.leaves_the_code(side);
            w.comes_back();
            w.does(|m, _, _| m.reading.set_pane(over));
            let before = w.code();
            assert!(
                before.contains("Some((\"line") && before.contains("Pick"),
                "it is as described: {before}"
            );
            let Some(key) = shortcut.keys.on(keys::Os::current()).last() else { continue };
            w.presses(key);
            let after = w.code();
            if !after.is_empty() && after != before && w.pane() != Pane::Files {
                wrong.push(format!("{} ({side:?}): {before}\n    {after}", shortcut.name));
            }
            if has_words(shortcut.name) && !w.said() {
                wrong.push(format!("{} says nothing", shortcut.name));
            }
        }
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn no_key_of_the_page_changes_the_code_out_of_sight() {
    keys_over(Pane::Overview, &[Side::Tree, Side::Code, Side::Tabs]);
}

/// What runs another program is left out.
fn runs_here(act: &MenuAct) -> bool {
    !matches!(act, MenuAct::OpenCheckout { .. } | MenuAct::Open { .. } | MenuAct::OpenUrl(_))
}

#[test]
fn no_item_of_the_pages_menu_changes_the_code_out_of_sight() {
    as_the_window(|cx| {
        let mut w = left(cx);
        w.comes_back();
        let acts = w.does(|m, _, _| m.menu_items(MenuFor::Change));
        assert!(acts.len() > 3, "the page has a menu");
        for (label, act) in acts.into_iter().filter(|(_, act)| runs_here(act)) {
            w.leaves_the_code(Side::Tree);
            w.comes_back();
            let before = w.code();
            w.does(|m, window, cx| m.run_menu(act, window, cx));
            let after = w.code();
            let gone = after.is_empty();
            assert!(gone || after == before || w.pane() == Pane::Files, "{label}: {before}\n    {after}");
        }
    });
}

#[test]
fn nothing_in_the_palette_changes_the_code_out_of_sight() {
    as_the_window(|cx| {
        let mut w = left(cx);
        for name in ["a.rs", "b.rs:120", "open file", "about"] {
            w.leaves_the_code(Side::Tree);
            w.comes_back();
            w.does(|m, window, cx| m.toggle_palette(window, cx));
            let before = w.code();
            w.cx.simulate_input(name);
            w.cx.run_until_parked();
            w.presses("enter");
            assert!(w.code() == before || w.pane() == Pane::Files, "{name} in the palette");
        }
    });
}

fn at_draft(m: &Main) -> Option<usize> {
    let Some(Load::Ready(c)) = m.reading.detail() else { return None };
    c.rows.iter().position(|r| matches!(r, DiffRow::Draft { .. }))
}

#[test]
fn view_drafts_goes_to_the_draft_and_back_to_the_page() {
    as_the_window(|cx| {
        let mut w = on_the_page(cx);
        w.does(|m, window, cx| m.open_review(None, window, cx));
        w.does(|m, window, cx| m.review_act(Act::Drafts, window, cx));
        assert_eq!(w.pane(), Pane::Files, "the draft is on a line of the code");
        let draft = w.does(|m, _, _| at_draft(m)).expect("it is under its line");
        let (file, top) = w.code_at();
        assert!(file == 1 && (top..top + 20).contains(&draft), "it is on the screen: {top}, {draft}");
        w.does(|m, window, cx| m.page_back(window, cx));
        assert_eq!(w.pane(), Pane::Overview);
        assert_eq!(w.down(), px(DOWN), "where they were");
    });
}

/// A draft of an answer under the page's text stands on the page.
#[test]
fn view_drafts_stays_on_the_page_for_a_draft_that_is_there() {
    as_the_window(|cx| {
        let mut w = on_the_page(cx);
        let said = w.fake.comment_as("bo", w.id, "On the change.", None);
        let mut c = pull_request(&w.fake, w.id);
        c.lay_comments(|all| all.push(said.clone()));
        let key = DetailKey::Pr { repo: 0, id: w.id };
        w.does(|m, _, cx| m.deliver(&key, Ok(c), cx));
        w.keeps(draft(Place::Reply { parent: said.id, anchor: None }));
        assert_eq!(w.does(|m, _, _| at_draft(m)), None, "no row of the code has it");
        w.does(|m, window, cx| m.show_drafts(window, cx));
        assert_eq!(w.pane(), Pane::Overview);
    });
}

#[test]
fn choose_lines_shows_the_file_and_escape_is_the_pages_once_back_on_it() {
    as_the_window(|cx| {
        let mut w = on_the_page(cx);
        w.does(|m, window, cx| m.open_review(None, window, cx));
        w.does(|m, window, cx| m.review_act(Act::Lines(HELD), window, cx));
        assert_eq!((w.pane(), w.code_at().0), (Pane::Files, 1), "its file is in front");
        w.does(|m, window, cx| m.page_back(window, cx));
        assert_eq!(w.pane(), Pane::Overview);
        w.presses("escape");
        w.does(|m, _, _| {
            assert!(m.top_layer().is_none(), "nothing the page does not show takes Escape");
            assert!(m.at_home());
        });
    });
}

/// Whatever is open or picked in the code, one Escape on the page goes back a page.
#[test]
fn escape_on_the_page_is_the_pages() {
    as_the_window(|cx| {
        let mut w = left(cx);
        for only in ["the search", "a selection", "lines of the gutter"] {
            w.leaves_the_code(Side::Tree);
            w.does(|m, _, _| {
                let (c, view) = m.reading.front().unwrap();
                if only != "the search" {
                    view.close_find(0, c);
                }
                m.code.selection.take_if(|_| only != "a selection");
                m.code.lines.take_if(|_| only != "lines of the gutter");
            });
            w.comes_back();
            let before = w.code();
            w.presses("escape");
            assert!(w.does(|m, _, _| m.at_home()), "{only} took it");
            let id = w.id;
            w.does(|m, _, cx| m.open_pr(0, id, cx));
            assert_eq!(w.code(), before, "and the code is as it was left");
        }
    });
}

/// What the clipboard has after `f`, with the pointer over no text.
fn copied(cx: &mut TestAppContext, f: impl FnOnce(&mut Pressed)) -> Option<String> {
    let mut w = left(cx);
    w.comes_back();
    w.cx.simulate_mouse_move(point(px(1436.), px(496.)), None, gpui::Modifiers::none());
    w.cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into()));
    f(&mut w);
    w.does(|m, window, cx| m.copy_selection(&crate::Copy, window, cx));
    w.cx.read_from_clipboard().and_then(|c| c.text())
}

#[test]
fn copy_on_the_page_takes_nothing_picked_in_the_code() {
    as_the_window(|cx| assert_eq!(copied(cx, |_| {}).as_deref(), Some("before")));
}

#[test]
fn select_all_on_the_page_takes_no_code() {
    as_the_window(|cx| {
        let all = copied(cx, |w| {
            w.does(|m, _, _| (m.code.selection, m.code.lines) = (None, None));
            w.does(|m, window, cx| m.select_all(&crate::SelectAll, window, cx));
        });
        assert_eq!(all.as_deref(), Some("before"));
    });
}

/// A closed tab of the code that is opened again is seen.
#[test]
fn a_file_opened_again_from_the_page_is_shown() {
    as_the_window(|cx| {
        let mut w = left(cx);
        w.does(|m, _, cx| {
            m.history.closed = crate::history::Trail::new(4);
            m.ide_tabs(None, cx)
        });
        w.does(|m, _, _| m.reading.fill_pane(false));
        w.does(|m, window, cx| m.reopen_tab(window, cx));
        assert_eq!((w.pane(), w.code_at().0), (Pane::Files, 0));
    });
}

/// What lies over a pull request takes the keys, whichever part of it is under that.
#[test]
fn no_key_reaches_what_lies_under_history_or_settings() {
    as_the_window(|cx| {
        let mut w = left(cx);
        for (settings, under) in
            [(false, Pane::Files), (false, Pane::Overview), (true, Pane::Files), (true, Pane::Overview)]
        {
            for name in ["down", "last", "open", "next-thread", "prev-thread", "next-hunk"] {
                w.leaves_the_code(Side::Tree);
                w.does(|m, window, cx| {
                    m.reading.set_pane(under);
                    let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!("it is read") };
                    c.commits = (0..3).map(super::steps::commit).collect();
                    match settings {
                        true => m.open_settings(None, window, cx),
                        false => m.open_history(window, cx),
                    }
                });
                let state = |w: &mut Pressed| {
                    let at = w.does(|m, _, _| (m.reading.pane, m.reading.nav.at.get(), m.active));
                    format!("{at:?} {}", w.code())
                };
                let before = state(&mut w);
                w.presses(keys_of(name));
                assert_eq!(state(&mut w), before, "{name} over {under:?}, settings: {settings}");
            }
        }
    });
}

/// Enter on a row of the list opens it, and does no more in the code that comes back with it.
#[test]
fn enter_on_a_row_only_opens_it() {
    as_the_window(|cx| {
        let mut w = left(cx);
        w.does(|m, _, _| {
            m.reading.detail_view.ide.panes[0].cursor = Some(0);
        });
        let before = w.code();
        w.does(|m, _, cx| {
            m.switch_tab(None, cx);
            m.nav.place = super::selector::Place::repo(0);
        });
        super::steps::reads(&w.main, w.cx, &w.fake, &[w.id]);
        w.does(|m, _, _| {
            let ix = (0..9).find(|ix| m.home.selectable(*ix)).expect("a row");
            m.home.cursor.take(ix);
        });
        w.presses("enter");
        assert_eq!((w.pane(), w.code()), (Pane::Files, before));
    });
}

/// The person is asked to choose where the file was, though it is there no more, and can go back.
#[test]
fn escape_goes_back_to_the_review_from_a_file_that_is_gone() {
    as_the_window(|cx| {
        let mut w = on_the_page(cx);
        let mut c = pull_request(&w.fake, w.id);
        let gone = InlineAnchor { path: "gone.rs".into(), ..InlineAnchor::line("gone.rs", None, None) };
        c.lay_comments(|all| all.iter_mut().for_each(|x| x.inline = Some(gone.clone())));
        let key = DetailKey::Pr { repo: 0, id: w.id };
        w.does(|m, _, cx| m.deliver(&key, Ok(c), cx));
        w.does(|m, window, cx| m.open_review(None, window, cx));
        w.does(|m, window, cx| m.review_act(Act::Lines(HELD), window, cx));
        assert!(w.said(), "it could not be read");
        w.does(|m, _, _| m.notices.toasts = Default::default());
        for _ in 0..3 {
            if w.does(|m, _, _| m.sheet.is_some()) {
                return;
            }
            w.presses("escape");
        }
        panic!("the review is back");
    });
}

/// Undo on the page takes nothing back, and does not say that there was nothing.
#[test]
fn undo_on_the_page_owns_to_the_struck_lines() {
    as_the_window(|cx| {
        let mut w = on_the_page(cx);
        w.does(|m, _, _| m.editing.discarding = true);
        for forward in [false, true] {
            w.does(|m, _, cx| {
                m.notices.toasts = Default::default();
                m.step_strikes(forward, cx);
            });
            assert!(w.does(|m, _, _| m.editing.discarding), "they are still there to be lost");
            assert!(w.does(|m, _, _| m.history.activity.last().unwrap().text.contains("in the code")));
        }
    });
}

/// A line is read from the repository while the person goes on to another pull request.
#[test]
fn what_is_read_late_moves_no_other_code() {
    as_the_window(|cx| {
        let mut w = left(cx);
        let other = DetailKey::Pr { repo: 0, id: w.id + 1000 };
        let page = pull_request(&w.fake, w.id);
        let before = w.does(|m, _, cx| {
            m.open_path(FILES[1].into(), Some(5000), cx);
            m.reading.detail_key = Some(other);
            m.reading.detail = Some(super::Read::held(Load::Ready(page)));
            let (c, view) = m.reading.front().unwrap();
            view.jump(0);
            view.current_file(c)
        });
        assert_eq!(before, Some(0));
        assert_eq!(w.code_at().0, 0, "the file they read there stays in front");
    });
}

/// The search of all files shows what it finds in the code, as Find does.
#[test]
fn a_search_of_all_files_opens_the_code_with_it() {
    as_the_window(|cx| {
        let mut w = on_the_page(cx);
        w.presses(keys_of("search-files"));
        assert_eq!(w.pane(), Pane::Files);
        assert!(w.does(|m, _, _| m.top_layer() == Some(super::Layer::Palette)), "the search is up");
        assert!(w.cx.update(|window, cx| crate::field::typing(window, cx)), "and is written in");
    });
}

fn keys_of(name: &str) -> &'static str {
    keys::SHORTCUTS.iter().find(|s| s.name == name).unwrap().keys.on(keys::Os::current())[0]
}

/// Nothing on the page can be struck out, and no line of the code can be pointed at from there.
#[test]
fn delete_on_the_page_asks_for_nothing_that_cannot_be_done_there() {
    as_the_window(|cx| {
        let mut w = on_the_page(cx);
        w.presses("delete");
        let said = w.does(|m, _, _| m.history.activity.last().unwrap().text.clone());
        assert!(said.contains("in the code") && !said.contains("oint at"), "{said}");
    });
}

/// Whoever leaves the code while they choose lines has let go of the choosing: the comment waits in the review.
#[test]
fn leaving_the_code_ends_the_choosing_of_lines() {
    as_the_window(|cx| {
        let mut w = on_the_page(cx);
        w.does(|m, window, cx| m.open_review(None, window, cx));
        w.does(|m, window, cx| m.review_act(Act::Lines(HELD), window, cx));
        w.does(|m, window, cx| m.open_history(window, cx));
        w.does(|m, _, cx| m.close_history(cx));
        assert!(w.does(|m, _, _| m.choosing.is_some()), "History only lay over the code");
        w.does(|m, window, cx| m.page_back(window, cx));
        w.does(|m, _, cx| m.reading.open_files(cx));
        assert!(
            w.does(|m, _, _| m.choosing.is_none()),
            "the code is read, and a press on a line is a new comment"
        );
    });
}

/// The list of threads never covers the code that something on the page has just opened.
#[test]
fn the_code_that_is_opened_is_not_under_the_list_of_threads() {
    as_the_window(|cx| {
        let mut w = left(cx);
        for wide in (864..=912).step_by(4) {
            w.leaves_the_code(Side::Code);
            w.cx.simulate_resize(size(px(wide as f32), px(500.)));
            w.does(|m, _, _| m.reading.nav.on = m.reading.detail_key.clone());
            w.comes_back();
            w.presses(keys_of("find"));
            assert_eq!(w.pane(), Pane::Files);
            let over = w.does(|m, _, _| m.reading.listing_threads() && m.reading.list_is_over());
            assert!(!over, "in a window {wide} wide");
        }
    });
}
