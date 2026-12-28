//! A commit's page, drawn: where its editor ends.

use super::{
    Main,
    detail::read::follows_writes::page_up,
    keyboard::tests::{as_the_window, show},
    stackswitch::tests::{shows, stack},
    tabs::DetailKey,
};
use crate::{page, theme::*};
use gpui::{
    Bounds, Entity, Pixels, Point, Rgba, ScaledPixels, ScrollDelta, ScrollEvent, VisualTestContext, point,
    px, size,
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

fn unfold(main: &Entity<Main>, cx: &mut VisualTestContext) {
    main.update(cx, |m, cx| {
        m.reading.commit_body_open = Some(m.reading.detail_view.page_model.eyebrow.clone());
        crate::frames::notify(cx);
    });
    cx.run_until_parked();
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.
}

#[test]
fn a_commits_editor_ends_where_the_window_does_and_the_page_has_nothing_to_scroll() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        // One line, and more than a message shows before it is unfolded.
        for (lines, tall) in [(1, 900.), (1, 1440.), (60, 900.), (60, 1440.)] {
            commit(&main, cx, lines, tall);
            let at = stands(&main, cx);
            assert!(
                near(at.bottom, at.page - page::PAD) && near(at.scrolls, 0.),
                "{lines} at {tall}: {at:?}"
            );
        }
        cx.simulate_resize(size(px(1440.), px(1000.)));
        cx.run_until_parked();
        let at = stands(&main, cx);
        assert!(near(at.bottom, at.page - page::PAD) && near(at.scrolls, 0.), "it follows a resize: {at:?}");
    });
}

#[test]
fn under_a_long_message_a_commits_editor_keeps_a_height_the_window_holds_and_the_page_scrolls_to_it() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        for tall in [500., 900., 1440.] {
            commit(&main, cx, 60, tall);
            unfold(&main, cx);
            let at = stands(&main, cx);
            let h = at.bottom - at.top;
            assert!(h > 0.55 * at.page && h + page::PAD <= at.page, "at {tall}: {at:?}");
            assert!(near(at.scrolls, at.bottom + page::PAD - at.page), "to its end and no further: {at:?}");
        }
    });
}

#[test]
fn the_wheel_goes_to_the_code_at_once_where_the_page_has_nothing_to_scroll_and_after_the_page_where_it_has() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        let wheel = |cx: &mut VisualTestContext, y: f32| {
            cx.simulate_event(ScrollEvent {
                position: point(px(900.), px(500.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(y))),
                touch_phase: gpui::TouchPhase::Started,
                ..Default::default()
            });
            cx.run_until_parked();
            main.read_with(cx, |m, _| {
                let view = &m.reading.detail_view;
                let code = view.code_scroll[0].0.borrow().base_handle.offset().y;
                (f32::from(-view.page.offset().y), f32::from(-code))
            })
        };
        commit(&main, cx, 1, 900.);
        let at = stands(&main, cx);
        assert!(near(at.scrolls, 0.), "{at:?}");
        let (page, code) = wheel(cx, -2. * DIFF_ROW_H);
        assert!(near(page, 0.) && code > 0., "the code moved by {code}, the page by {page}");

        commit(&main, cx, 60, 900.);
        unfold(&main, cx);
        let end = stands(&main, cx).scrolls;
        let (page, code) = wheel(cx, -2. * end);
        assert!(near(page, end) && near(code, 0.), "the page comes first: {page} of {end}, {code}");
        let (page, code) = wheel(cx, -20.);
        assert!(near(page, end) && code > 0., "then the code: {page} of {end}, {code}");
        assert!(wheel(cx, 400.).1 < code, "and back up, the code first");
        assert!(wheel(cx, 400.).0 < end, "then the page");
    });
}

#[test]
fn a_folded_message_fades_over_its_last_line_and_an_unfolded_one_does_not() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        commit(&main, cx, 60, 900.);
        let fades = cx.debug_bounds("message-fades").expect("the fold fades");
        let more = cx.debug_bounds("commit-more").expect("the way to the rest");
        assert!(fades.size.height > px(PROSE_LINE), "over a whole line: {fades:?}");
        assert!(near(fades.bottom().into(), more.top().into()), "at its foot: {fades:?}, {more:?}");
        unfold(&main, cx);
        assert_eq!(cx.debug_bounds("message-fades"), None, "nothing is hidden");
        commit(&main, cx, 1, 900.);
        assert_eq!(cx.debug_bounds("message-fades"), None, "a short message is whole");
    });
}

/// Whether the message fades, having said so in the same breath as the way to the rest.
fn hides(cx: &mut VisualTestContext, what: &str) -> bool {
    let more = cx.debug_bounds("commit-more").is_some();
    assert_eq!(cx.debug_bounds("message-fades").is_some(), more, "{what}");
    more
}

#[test]
fn a_message_that_is_all_there_does_not_fade() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        let lines = |n: usize| vec!["One more line."; n].join("\n");
        // By bytes the first is ten lines, and a rule is thin.
        let letters = ["Причина в том что счётчик был один на все тарифы и путал их"; 5].join("\n");
        let rules = format!("One.\n\n{}Two.", "---\n\n".repeat(6));
        let broad = vec!["WHAT MOVED HOW MUCH AND WHOM DOES IT HARM NOW ".repeat(2); 5].join("\n");
        // A line that is hidden saves nothing: the way to it takes as much.
        let cases = [(letters, false), (rules, false), (lines(7), false), (lines(8), true), (broad, true)];
        for (body, hidden) in cases {
            says(&main, cx, &body, &[("a.rs", SHORT), ("b.rs", SHORT)], 900.);
            assert_eq!(hides(cx, &body), hidden, "{body}");
        }
    });
}

#[test]
fn a_message_folds_in_the_frame_its_window_changes_and_nothing_moves_after_it() {
    as_the_window(|cx| {
        let (main, cx, _, _, _dir) = page_up(cx);
        let body = "It says why this was done, and what it was like before it was. ".repeat(9);
        says(&main, cx, &body, &[("a.rs", SHORT), ("b.rs", SHORT)], 900.);
        let mut hid = Vec::new();
        for wide in [1440., 700., 560., 1440.] {
            cx.simulate_resize(size(px(wide), px(900.)));
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let first = (hides(cx, "at once"), stands(&main, cx).top);
            let text = cx.debug_bounds("commit-message").unwrap();
            let room = cx.debug_bounds("sheet").unwrap().right() - px(page::PAD) - text.left();
            assert!(near(text.size.width.into(), room.min(px(page::PROSE_W)).into()), "{text:?} in {room}");
            cx.run_until_parked();
            assert_eq!((hides(cx, "after"), stands(&main, cx).top), first, "in a window {wide} wide");
            hid.push(first.0);
        }
        assert_eq!(hid, [false, true, true, false]);

        cx.simulate_resize(size(px(700.), px(900.)));
        cx.run_until_parked();
        let more = cx.debug_bounds("commit-more").unwrap();
        cx.simulate_click(more.center(), gpui::Modifiers::none());
        assert!(!hides(cx, "unfolded"), "a press shows the rest");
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
        unfold(&main, cx);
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
        commit(&main, cx, 1, 900.);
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
