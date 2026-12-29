//! A commit's page, drawn: how high its editor is, and how it and the page scroll as one.

use super::{
    Main,
    detail::read::follows_writes::page_up,
    keyboard::tests::{as_the_window, show},
    stackswitch::tests::{shows, stack},
    tabs::DetailKey,
};
use crate::{page, theme::*};
use gpui::{
    Bounds, Entity, Pixels, Point, Rgba, ScaledPixels, ScrollDelta, ScrollEvent, TouchPhase,
    VisualTestContext, point, px, size,
};

const EDITOR: usize = 1;

/// Where things stand on the page, from its top: the editor's item, which has the gap over it, and
/// the page's own height and how far it scrolls.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stands {
    top: f32,
    bottom: f32,
    page: f32,
    scrolls: f32,
}

fn stands(main: &Entity<Main>, cx: &VisualTestContext) -> Stands {
    main.read_with(cx, |m, _| {
        let page = &m.reading.detail_view.page;
        let (view, editor) = (page.bounds(), page.bounds_for_item(EDITOR).expect("the editor is drawn"));
        Stands {
            top: f32::from(editor.top() - view.top()),
            bottom: f32::from(editor.bottom() - view.top()),
            page: f32::from(view.size.height),
            scrolls: f32::from(page.max_offset().y),
        }
    })
}

/// A commit of a long file whose message is `lines` paragraphs, in a window `tall`.
fn commit(main: &Entity<Main>, cx: &mut VisualTestContext, lines: usize, tall: f32) {
    let code = "+let x = 1;\n".repeat(200);
    let long = format!("new file mode 100644\n--- /dev/null\n+++ b/a.rs\n@@ -0,0 +1,200 @@\n{code}");
    says(main, cx, &vec!["Why it was done."; lines].join("\n\n"), &[("a.rs", &long), ("b.rs", SHORT)], tall);
}

const SHORT: &str = "--- a/b.rs\n+++ b/b.rs\n@@ -1,1 +1,1 @@\n-b\n+B\n";

/// A commit that says `body` and changes `files`, each a name and its diff, in a window `tall`.
fn says(main: &Entity<Main>, cx: &mut VisualTestContext, body: &str, files: &[(&str, &str)], tall: f32) {
    cx.simulate_resize(size(px(1440.), px(tall)));
    let diff: String = files.iter().map(|(f, d)| format!("diff --git a/{f} b/{f}\n{d}")).collect();
    let mut change = page::tests::commit_of(&diff);
    let of = change.commit.as_mut().unwrap();
    of.message.body = body.into();
    // Another commit than the last, which would keep its place on the page.
    of.sha = format!("{:040x}", body.len() * 1000 + files.len());
    let sha = of.sha.clone();
    show(main, cx, DetailKey::Commit { repo: 0, sha }, change);
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.
}

fn high(at: Stands) -> f32 {
    at.bottom - at.top - 2. * page::PAD
}

#[test]
fn a_commits_editor_is_as_high_as_the_page_however_long_its_message_is() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        for tall in [620., 900., 1440.] {
            let mut highs = Vec::new();
            for lines in [0, 3, 25, 200] {
                commit(&main, cx, lines, tall);
                let at = stands(&main, cx);
                let full = at.page - 2. * page::PAD;
                assert!(near(at.scrolls, at.bottom - at.page), "to its end and no further: {at:?}");
                if near(at.scrolls, 0.) {
                    assert!(high(at) >= 0.85 * full, "{lines} at {tall}: {at:?}");
                } else {
                    assert!(near(high(at), full), "{lines} at {tall}: {at:?}");
                }
                highs.push((near(at.scrolls, 0.), high(at)));
                let said = cx.debug_bounds("commit-message").map_or(0., |b| f32::from(b.size.height));
                assert!(said >= PROSE_LINE * lines as f32, "all of {lines} is there: {said}");
            }
            assert!(highs[0].0, "with a title alone it ends with a window {tall} high");
            assert!(!highs[2].0 && near(highs[2].1, highs[3].1), "at {tall}: {highs:?}");
        }
    });
}

#[test]
fn a_commits_editor_has_its_height_in_the_frame_its_window_changes() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        let body = "It says why this was done, and what it was like before it was. ".repeat(4);
        says(&main, cx, &body, &[("a.rs", SHORT), ("b.rs", SHORT)], 1200.);
        let mut ends = Vec::new();
        for (wide, tall) in [(1440., 1200.), (560., 1200.), (1440., 1200.), (1440., 620.), (1440., 1440.)] {
            cx.simulate_resize(size(px(wide), px(tall)));
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let first = stands(&main, cx);
            let text = cx.debug_bounds("commit-message").unwrap();
            let room = cx.debug_bounds("sheet").unwrap().right() - px(page::PAD) - text.left();
            assert!(near(text.size.width.into(), room.min(px(page::PROSE_W)).into()), "{text:?} in {room}");
            cx.run_until_parked();
            assert_eq!(stands(&main, cx), first, "in a window {wide} by {tall}");
            ends.push(near(first.scrolls, 0.));
        }
        assert_eq!(ends, [true, false, true, false, true]);
    });
}

fn wait(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(std::time::Duration::from_millis(ms));
    cx.run_until_parked();
}

fn wheel(main: &Entity<Main>, cx: &mut VisualTestContext, y: f32, touch_phase: TouchPhase) -> (f32, f32) {
    wheel_at(cx, point(px(900.), px(500.)), y, touch_phase);
    scrolled(main, cx)
}

fn wheel_at(cx: &mut VisualTestContext, position: Point<Pixels>, y: f32, touch_phase: TouchPhase) {
    let delta = ScrollDelta::Pixels(point(px(0.), px(y)));
    cx.simulate_event(ScrollEvent { position, delta, touch_phase, ..Default::default() });
    cx.run_until_parked();
}

/// How far down the page is and the code in it.
fn scrolled(main: &Entity<Main>, cx: &VisualTestContext) -> (f32, f32) {
    main.read_with(cx, |m, _| {
        let view = &m.reading.detail_view;
        let code = view.code_scroll[0].0.borrow().base_handle.offset().y;
        (f32::from(-view.page.offset().y), f32::from(-code))
    })
}

#[test]
fn one_turn_of_the_wheel_goes_from_the_message_into_the_code_and_back_and_loses_nothing() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        commit(&main, cx, 0, 900.);
        assert!(near(stands(&main, cx).scrolls, 0.));
        let (page, code) = wheel(&main, cx, -2. * DIFF_ROW_H, TouchPhase::Started);
        assert!(near(page, 0.) && near(code, 2. * DIFF_ROW_H), "the code at once: {page}, {code}");

        commit(&main, cx, 25, 900.);
        let end = stands(&main, cx).scrolls;
        let mut phase = TouchPhase::Started;
        let mut went = 0.;
        let mut turn = |cx: &mut VisualTestContext, by: f32| {
            went += by;
            let (page, code) = wheel(&main, cx, -by, phase);
            phase = TouchPhase::Moved;
            assert!(
                near(page, went.min(end)) && (code - (went - end).max(0.)).abs() < 1.,
                "{went} of {end}: {page}, {code}"
            );
        };
        turn(cx, end - 30.);
        for by in [50., 90., 200., -300., -200.] {
            turn(cx, by);
        }

        // The pointer was over the message until the step that ended the page.
        commit(&main, cx, 26, 900.);
        assert_eq!(scrolled(&main, cx), (0., 0.));
        let end = stands(&main, cx).scrolls;
        let (page, code) = wheel(&main, cx, -end - 100., TouchPhase::Started);
        assert!(near(page, end) && near(code, 100.), "{page} of {end}, {code}");
    });
}

#[test]
fn a_press_on_the_code_or_a_key_in_it_brings_the_whole_editor() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
        commit(&main, cx, 12, 900.);
        let end = stands(&main, cx).scrolls;
        assert!(end > 200., "{end}");
        let at = point(px(900.), px(800.));
        cx.simulate_mouse_down(at, gpui::MouseButton::Left, gpui::Modifiers::none());
        assert_eq!(scrolled(&main, cx).0, 0., "what is pressed stays under the pointer");
        cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
        wait(cx, 300);
        assert_eq!(scrolled(&main, cx).0, 0., "a double click has the same word under it");
        cx.simulate_click(at, gpui::Modifiers::none());
        wait(cx, 300);
        assert_eq!(scrolled(&main, cx).0, 0., "counted from the last press");
        wait(cx, 300);
        assert!(near(scrolled(&main, cx).0, end), "the press is over");

        let up = |cx: &mut VisualTestContext| {
            main.update(cx, |m, _| m.reading.detail_view.page.set_offset(Point::default()));
        };
        up(cx);
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        assert!(near(scrolled(&main, cx).0, end), "a key in the code");
        up(cx);
        main.update(cx, |m, _| {
            let (c, view) = m.reading.front().unwrap();
            view.open_file(0, 1, c);
        });
        assert!(near(scrolled(&main, cx).0, end), "a file gone to");
        up(cx);
        cx.simulate_click(point(px(300.), px(200.)), gpui::Modifiers::none());
        wait(cx, 600);
        assert_eq!(scrolled(&main, cx).0, 0., "a press on the message moves nothing");

        // Out of the code and let go on the message, then one from the message into the code.
        let (code, text) = (at, point(px(300.), px(150.)));
        for (from, to) in [(code, text), (text, code)] {
            cx.simulate_mouse_down(from, gpui::MouseButton::Left, gpui::Modifiers::none());
            cx.simulate_mouse_move(to, gpui::MouseButton::Left, gpui::Modifiers::none());
            cx.simulate_mouse_up(to, gpui::MouseButton::Left, gpui::Modifiers::none());
            wait(cx, 600);
            assert_eq!(scrolled(&main, cx).0, 0., "from {from:?} to {to:?}");
        }
        // A tab comes to the front as it is pressed, and may be dragged on.
        let tab = cx.debug_bounds("tab-0").expect("two files are open").center();
        cx.simulate_mouse_down(tab, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        assert_eq!(scrolled(&main, cx).0, 0., "the tab stays under the pointer");
        cx.simulate_mouse_up(tab, gpui::MouseButton::Left, gpui::Modifiers::none());
        wait(cx, 600);
        assert!(near(scrolled(&main, cx).0, end), "and then the editor comes");
    });
}

/// How far down the message beside the code is, and how far it goes.
fn message(main: &Entity<Main>, cx: &VisualTestContext) -> (f32, f32) {
    main.read_with(cx, |m, _| {
        let message = &m.reading.detail_view.message;
        (f32::from(-message.offset().y), f32::from(message.max_offset().y))
    })
}

#[test]
fn a_wide_page_has_the_message_beside_the_code_from_the_frame_its_window_gets_wide() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        let edge = page::WIDE_PAGE + 2. * super::SHEET_GAP;
        for lines in [0, 3, 25, 200] {
            commit(&main, cx, lines, 900.);
            for wide in [1440., edge - 1., edge, 1728., 2560., 4000., edge - 1., 2560., 1000.] {
                cx.simulate_resize(size(px(wide), px(900.)));
                cx.update(|window, cx| window.draw(cx).clear(cx));
                let (at, column) = (stands(&main, cx), cx.debug_bounds("message-column"));
                let what = format!("{lines} in {wide}: {at:?} {column:?} {:?}", scrolled(&main, cx));
                assert_eq!(column.is_some(), wide >= edge && lines > 0, "{what}");
                assert_eq!(cx.debug_bounds("commit-message").is_some(), lines > 0, "{what}");
                // Under a long message it is out of sight and not drawn.
                assert!(cx.debug_bounds("width-grip").is_none() || wide < edge, "{what}");
                if wide >= edge {
                    let (sheet, editor) = (cx.debug_bounds("sheet"), cx.debug_bounds("editor-0").unwrap());
                    let (sheet, pad) = (sheet.unwrap(), px(page::PAD));
                    assert!(near(at.scrolls, 0.) && near(at.bottom, at.page), "ends with the window: {what}");
                    assert_eq!((editor.left(), editor.bottom()), (sheet.left() + pad, sheet.bottom() - pad));
                    let end = cx.debug_bounds("commit-message").map_or(sheet.right() - pad, |text| {
                        assert_eq!(text.right(), sheet.right() - pad, "{what}");
                        assert!(
                            text.size.width >= px(400.) && text.size.width <= px(page::PROSE_W),
                            "{what}"
                        );
                        assert!(text.top() >= editor.top(), "{what}");
                        text.left() - pad
                    });
                    assert_eq!(editor.right(), end, "all the width that is left: {what}");
                }
                cx.run_until_parked();
                assert_eq!((stands(&main, cx), cx.debug_bounds("message-column")), (at, column), "{what}");
            }
        }
    });
}

/// A message without an empty line is all title.
#[test]
fn a_title_of_many_lines_leaves_half_of_a_wide_page_to_the_code() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        let mut change = page::tests::commit_of(&format!("diff --git a/b.rs b/b.rs\n{SHORT}"));
        change.commit.as_mut().unwrap().message.subject = "It says all of it in its title. ".repeat(150);
        show(&main, cx, DetailKey::Commit { repo: 0, sha: "a".repeat(40) }, change);
        for wide in [1728., 2560.] {
            cx.simulate_resize(size(px(wide), px(700.)));
            cx.run_until_parked();
            let at = stands(&main, cx);
            assert!(at.bottom - at.top >= at.page / 2. - 1., "in {wide}: {at:?}");
            assert!(near(at.scrolls, at.bottom - at.page), "the page scrolls to it in {wide}: {at:?}");
        }
    });
}

#[test]
fn beside_the_code_the_wheel_moves_what_it_is_over_and_nothing_else() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        commit(&main, cx, 60, 900.);
        cx.simulate_resize(size(px(1728.), px(900.)));
        cx.run_until_parked();
        let (text, code) = (point(px(1500.), px(500.)), point(px(900.), px(500.)));
        let (_, end) = message(&main, cx);
        assert!(end > 500., "{end}");
        wheel_at(cx, text, -200., TouchPhase::Started);
        assert_eq!((message(&main, cx).0, scrolled(&main, cx)), (200., (0., 0.)));
        wheel_at(cx, code, -300., TouchPhase::Started);
        assert_eq!((message(&main, cx).0, scrolled(&main, cx)), (200., (0., 300.)));
        // Past its end it hands nothing on.
        for _ in 0..2 {
            wheel_at(cx, text, -end, TouchPhase::Moved);
            assert_eq!((message(&main, cx).0, scrolled(&main, cx)), (end, (0., 300.)));
        }
        let last = cx.debug_bounds("commit-message").unwrap().bottom();
        assert!(last <= px(900. - page::PAD), "the last line has air under it: {last}");
        // One too short to scroll moves nothing.
        commit(&main, cx, 3, 900.);
        cx.simulate_resize(size(px(1728.), px(900.)));
        cx.run_until_parked();
        wheel_at(cx, text, -300., TouchPhase::Started);
        assert_eq!((message(&main, cx).0, scrolled(&main, cx)), (0., (0., 0.)));
    });
}

#[test]
fn beside_the_code_the_keys_go_through_the_message_and_then_the_code() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
        commit(&main, cx, 80, 900.);
        cx.simulate_resize(size(px(1728.), px(900.)));
        let presses = |cx: &mut VisualTestContext, keys: &str| {
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
            let (page, code) = scrolled(&main, cx);
            assert_eq!(page, 0.);
            (message(&main, cx).0, code)
        };
        cx.run_until_parked();
        let (_, end) = message(&main, cx);
        let (text, code) = presses(cx, "down");
        assert!(text > 0. && text < end && code == 0., "{text} of {end}, {code}");
        let (text, code) = presses(cx, "space");
        assert!(text > 600. && text < end && code == 0., "{text} of {end}, {code}");
        let (text, code) = presses(cx, "space");
        assert!(near(text, end) && code == 0., "{text} of {end}, {code}");
        let (text, code) = presses(cx, "pagedown");
        assert!(near(text, end) && code > 300., "{text} of {end}, {code}");
        assert_eq!(presses(cx, "home"), (0., 0.));
        // Code that the wheel took down is what is read.
        wheel_at(cx, point(px(900.), px(500.)), -1000., TouchPhase::Started);
        let (text, down) = presses(cx, "pagedown");
        assert!(text == 0. && down > 1300., "{text}, {down}");
        let (text, up) = presses(cx, "up");
        assert!(text == 0. && up < down, "{text}, {up} from {down}");
        assert_eq!(presses(cx, "pageup pageup pageup"), (0., 0.));
        let (text, code) = presses(cx, "down");
        assert!(text > 0. && code == 0., "{text}, {code}");
        presses(cx, "home");
        // In the code they are the code's.
        cx.simulate_click(point(px(900.), px(500.)), gpui::Modifiers::none());
        let (text, code) = presses(cx, "down");
        assert!(text == 0. && code > 0., "{text}, {code}");
    });
}

#[test]
fn a_window_made_narrow_or_wide_keeps_the_file_the_place_in_the_code_and_what_is_selected() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        commit(&main, cx, 25, 900.);
        let resize = |cx: &mut VisualTestContext, wide: f32| {
            cx.simulate_resize(size(px(wide), px(900.)));
            cx.update(|window, cx| window.draw(cx).clear(cx));
        };
        let kept = |cx: &mut VisualTestContext| {
            let file = main.read_with(cx, |m, _| m.reading.detail_view.panes[0].active);
            (file, scrolled(&main, cx).1, main.read_with(cx, |m, _| m.code.selection))
        };
        // Nothing of the code was read: the page is at its top in both.
        for wide in [1728., 1440.] {
            resize(cx, wide);
            assert_eq!(scrolled(&main, cx), (0., 0.));
        }
        resize(cx, 1728.);
        // From the title into the message, over what stands between them.
        let text = cx.debug_bounds("commit-message").unwrap();
        cx.simulate_mouse_down(point(px(40.), px(90.)), gpui::MouseButton::Left, gpui::Modifiers::none());
        let to = text.origin + point(px(60.), px(5.));
        cx.simulate_mouse_move(to, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_up(to, gpui::MouseButton::Left, gpui::Modifiers::none());
        wheel_at(cx, point(px(900.), px(500.)), -400., TouchPhase::Started);
        let before = kept(cx);
        assert!(before.1 == 400. && before.2.is_some(), "{before:?}");
        for wide in [1440., 2560., 1000., 1728.] {
            resize(cx, wide);
            assert_eq!(kept(cx), before, "in {wide}");
            let at = stands(&main, cx);
            assert!(near(scrolled(&main, cx).0, at.scrolls), "the code is in sight in {wide}: {at:?}");
            for frame in 0..3 {
                let (sheet, editor) = (cx.debug_bounds("sheet"), cx.debug_bounds("editor-0"));
                let foot = editor.expect("the editor is drawn").bottom() + px(page::PAD);
                assert!(near(foot.into(), sheet.unwrap().bottom().into()), "frame {frame} in {wide}: {foot}");
                main.update(cx, |_, cx| crate::frames::notify(cx));
                cx.run_until_parked();
            }
        }
    });
}

#[test]
fn a_window_made_taller_shows_as_many_files_as_it_has_room_for() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        let names: Vec<String> = (0..200).map(|n| format!("f{n:03}.rs")).collect();
        let files: Vec<_> = names.iter().map(|f| (f.as_str(), SHORT)).collect();
        says(&main, cx, "", &files, 500.);
        // What the first frames asked for is over before the window grows.
        while cx.update(|window, cx| window.simulate_next_frame(cx)) > 0 {
            cx.run_until_parked();
        }
        cx.simulate_resize(size(px(1440.), px(1440.)));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        let end = main.read_with(cx, |m, _| m.reading.detail_view.files_scroll[0].bounds().bottom());
        let rows = (0..200).filter_map(|n| cx.debug_bounds(Box::leak(format!("tree-{n}").into_boxed_str())));
        let last = rows.map(|row| row.bottom()).max().expect("the files are listed");
        assert!(last >= end, "the list ends at {end}, its last file at {last}");
    });
}

#[test]
fn the_keys_scroll_the_page_and_then_the_code_that_it_ends_in() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
        let presses = |cx: &mut VisualTestContext, keys: &str| {
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
            main.read_with(cx, |m, _| {
                let view = &m.reading.detail_view;
                let code = view.code_scroll[0].0.borrow().base_handle.clone();
                (
                    f32::from(-view.page.offset().y),
                    f32::from(-code.offset().y),
                    f32::from(code.max_offset().y),
                )
            })
        };
        commit(&main, cx, 60, 900.);
        let at = stands(&main, cx);
        let (page, code, _) = presses(cx, "space");
        assert!(page > 0.8 * at.page && page < at.page && code == 0., "{page} of {at:?}, {code}");
        assert_eq!(presses(cx, "shift-space").0, 0.);
        let (page, code, end) = presses(cx, "end");
        assert!(near(page, at.scrolls) && near(code, end) && end > 0., "{page} {code} of {at:?}, {end}");
        let (page, back, _) = presses(cx, "up");
        assert!(near(page, at.scrolls) && back < code, "the code first: {page}, {back}");
        assert_eq!(presses(cx, "home"), (0., 0., end));

        // The code was scrolled, and the page back up with the wheel over its text.
        presses(cx, "end");
        main.update(cx, |m, _| m.reading.detail_view.page.set_offset(point(px(0.), px(-900.))));
        let (page, code, _) = presses(cx, "pageup");
        assert!(
            page < 900. && near(code, end),
            "the code is out of sight and stays: {page}, {code} of {end}"
        );

        // Nothing of the page is out of sight, as of most commits.
        commit(&main, cx, 0, 900.);
        let (page, code, _) = presses(cx, "pagedown");
        assert!(page == 0. && code > 300., "{page}, {code}");
    });
}

/// On a wide screen every name was cut short.
#[test]
fn the_names_of_files_are_whole_where_there_is_room_and_no_change_moves_the_list() {
    let _sizes = page::SIZES.lock().unwrap_or_else(|held| held.into_inner());
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        page::reset_size(page::Grip::FileList);
        let long = "customer-subscription.service.rs";
        let endless = format!("{}.rs", "customer-subscription-".repeat(8));
        let diff = |f: &str| format!("--- a/{f}\n+++ b/{f}\n@@ -1,1 +1,1 @@\n-b\n+B\n");
        let names = ["a.rs", long, endless.as_str()].map(|f| (f, diff(f)));
        let files: Vec<_> = names.iter().map(|(f, d)| (*f, d.as_str())).collect();
        let tabs = |cx: &mut VisualTestContext| {
            ["window-tab-0", "window-tab-1", "window-tab-2"].map(|t| cx.debug_bounds(t).unwrap().size.width)
        };
        says(&main, cx, "", &files, 900.);
        cx.simulate_resize(size(px(2560.), px(900.)));
        main.update(cx, |m, cx| {
            let (c, view) = m.reading.front().unwrap();
            (0..3).for_each(|file| view.open_file(0, file, c));
            m.reading.open_files(cx);
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        let [short, whole, most] = tabs(cx);
        assert!(short < px(130.), "{short}");
        assert!(whole > px(240.) && whole < most, "{whole} of {most}");
        assert_eq!(most, px(360.), "one name does not take the strip");
        let list = page::explorer_w();
        assert_eq!(list, 360.);

        cx.simulate_resize(size(px(800.), px(900.)));
        cx.run_until_parked();
        let narrow = tabs(cx);
        assert!(narrow[1] < whole && narrow.iter().all(|w| *w >= px(110.)), "{narrow:?}");
        assert_eq!(page::explorer_w(), 190.);

        // Dragged, it stays as it is in every window, and what was dragged is what is kept.
        assert_eq!(page::dragged_sizes().0, None);
        page::resize_explorer((0, 190), 60);
        for wide in [1440., 2560.] {
            cx.simulate_resize(size(px(wide), px(900.)));
            cx.run_until_parked();
            assert_eq!((page::explorer_w(), page::dragged_sizes().0), (250., Some(250)));
        }
        page::reset_size(page::Grip::FileList);
        assert_eq!(page::explorer_w(), 360.);
    });
}

/// The colour at `at`, of everything drawn there but what a rounded box cuts to its curve.
fn seen(cx: &mut VisualTestContext, at: Point<Pixels>) -> Rgba {
    cx.update(|window, _| {
        let at = at.scale(window.scale_factor());
        let shown = window.painted_quads().into_iter().fold(gpui::black(), |shown, quad| {
            let (b, r) = (quad.bounds, quad.corner_radii.top_left);
            let past = |x: ScaledPixels, a: ScaledPixels, z: ScaledPixels| {
                (a + r - x).max(x - z + r).as_f32().max(0.)
            };
            let (x, y) = (past(at.x, b.left(), b.right()), past(at.y, b.top(), b.bottom()));
            let inside =
                quad.content_mask.bounds.contains(&at) && b.contains(&at) && x.hypot(y) <= r.as_f32();
            if inside { shown.blend(quad.background.as_solid().unwrap_or_default()) } else { shown }
        });
        shown.to_rgb()
    })
}

/// Outside its curve an editor has the colour of what it stands on, in a light and a dark theme, on the page and
/// alone in the window, where it stands as far from the window's bottom as from its sides.
#[test]
fn an_editors_corners_are_the_ground_it_stands_on() {
    let _sizes = page::SIZES.lock().unwrap_or_else(|held| held.into_inner());
    let _turn = tests::TURN.lock().unwrap_or_else(|held| held.into_inner());
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        commit(&main, cx, 1, 900.);
        for alone in [false, true] {
            for theme in ["paper", "reactor"] {
                pick(theme);
                main.update(cx, |m, cx| {
                    if alone {
                        m.reading.open_files(cx);
                    }
                    crate::frames::notify(cx);
                });
                cx.run_until_parked();
                // The fade to a theme goes by the computer's own clock.
                std::thread::sleep(std::time::Duration::from_millis(250));
                main.update(cx, |_, cx| crate::frames::notify(cx));
                cx.run_until_parked();
                let t = picked().palette;
                let ground = if alone { t.background } else { t.editor }.to_rgb();
                assert_ne!(t.background, t.editor, "{theme} would not show it");
                let b = cx.debug_bounds("editor-0").expect("the editor is drawn");
                if alone {
                    let gap = px(super::SHEET_GAP);
                    let room = Bounds::new(
                        point(gap, px(STRIP_H)),
                        size(px(1440.) - gap * 2., px(900. - STRIP_H) - gap),
                    );
                    assert_eq!(b, room, "{theme}");
                }
                let near = px(1.);
                for x in [b.left() + near, b.right() - near] {
                    for y in [b.top() + near, b.bottom() - near] {
                        let got = seen(cx, point(x, y));
                        let off = [got.r - ground.r, got.g - ground.g, got.b - ground.b];
                        assert!(
                            off.iter().all(|c| c.abs() < 0.004),
                            "{theme}, alone {alone}, {x} {y}: {got:?}, not {ground:?}"
                        );
                    }
                }
            }
        }
        pick(THEMES[0].id);
    });
}

/// Whatever is in the strip has the same space over and under it, and never less than six points.
#[test]
fn everything_in_the_strip_stands_on_its_middle() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        let holds = |cx: &mut VisualTestContext, names: &[&'static str]| {
            for name in names {
                let b = cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}"));
                assert_eq!(b.top(), px(STRIP_H) - b.bottom(), "{name}");
                assert!(b.top() >= px(6.), "{name}: {b:?}");
            }
        };
        shows(&main, cx, &stack(3), 1);
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.run_until_parked();
        holds(cx, &["button back", "place-picker", "place-menu", "stack-switch", "button code"]);
        if !cfg!(target_os = "macos") {
            holds(cx, &["button window-close"]);
        }
        main.update(cx, |m, cx| m.reading.open_files(cx));
        cx.run_until_parked();
        holds(cx, &["place-picker", "place-menu", "stack-switch", "code-of", "window-tab-0"]);
        holds(cx, &["button code", "button activity", "button shrink-window"]);
    });
}
