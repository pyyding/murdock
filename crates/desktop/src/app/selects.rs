//! One drag runs over all there is to read on a page.

use super::{Load, Main, Read, detail::read::follows_writes::page_up, tabs::DetailKey};
use crate::select::{Column, Place, column, part};
use gpui::{
    Bounds, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px, size,
};
use murdock_kit::text::{Tie, nearest};

const SAYS: &str = "It was slow.\n\n- one\n- two\n\n| Plan | Limit |\n|---|---|\n| free | 60 |\n\n```\na();\nb();\n```\n\nSee https://example.com/why for more.";

const ALL: &str = "The title\n\nIt was slow.\n\n• one\n• two\n\nPlan\tLimit\nfree\t60\n\na();\nb();\n\n\
    See https://example.com/why for more.\n\nbo Jan 1\nFirst words.\n\nAnd more.\n\nann Jan 1\nSec";

const TABLE: (usize, usize) = (part::BODY, 3);

/// The page read with a thread of two comments open on it, and another that is not.
fn page(cx: &mut TestAppContext) -> (Entity<Main>, &mut VisualTestContext, tempfile::TempDir) {
    // The fake host's comments are of that year.
    crate::when::tests::hold("2026-11-18T20:00:00Z");
    let (main, cx, fake, id, dir) = page_up(cx);
    let first = fake.comment_as("bo", id, "First words.\n\nAnd more.", None);
    let mut second = fake.comment_as("ann", id, "Second words.", None);
    second.parent = Some(first.id);
    let other = fake.comment_as("ann", id, "Third words.\n\nAnd the rest.", None);
    let mut change = crate::change::tests::pr_change(vec![first.clone(), second, other]);
    change.pr.as_mut().unwrap().title = "The title".into();
    change.description = SAYS.to_string().into();
    change.builds = vec![murdock_core::forge::Build {
        name: "unit tests".into(),
        state: murdock_core::forge::BuildState::Passed,
        url: None,
        description: None,
        updated_on: String::new(),
        links: Vec::new(),
        ran_on: None,
    }];
    main.update(cx, |m, cx| {
        let key = DetailKey::Pr { repo: 0, id };
        m.reading.detail_key = Some(key.clone());
        m.reading.detail = Some(Read::new());
        m.deliver(&key, Ok(change), cx);
        m.reading.thread_open = Some(first.id);
        crate::frames::notify(cx);
    });
    cx.simulate_resize(size(px(1440.), px(1600.)));
    cx.run_until_parked();
    (main, cx, dir)
}

/// Where the page's text at `place` is drawn.
fn stands(part: usize, item: usize, line: usize) -> Bounds<Pixels> {
    let here = Place::new(part, item, line);
    let points = (0..800).flat_map(|y| (0..15).map(move |x| point(px(x as f32 * 90.), px(y as f32 * 2.))));
    let mut near = points.filter_map(|at| nearest(column::PAGE, at));
    near.find(|n| n.spot.at == here).unwrap_or_else(|| panic!("{here:?} is drawn")).shown
}

fn drags(cx: &mut VisualTestContext, over: &[Point<Pixels>]) {
    cx.simulate_mouse_down(over[0], MouseButton::Left, Modifiers::none());
    for at in over {
        cx.simulate_mouse_move(*at, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
    }
}

fn lets_go(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

fn copies(main: &Entity<Main>, cx: &mut VisualTestContext) -> Option<String> {
    main.read_with(cx, |m, _| m.selected_text(column::PAGE))
}

fn opened(main: &Entity<Main>, cx: &mut VisualTestContext) -> bool {
    main.read_with(cx, |m, _| m.editing.pr_edit.is_some() || m.editing.table_cell.is_some())
}

#[gpui::test]
fn one_drag_takes_the_page_from_its_title_into_the_second_comment(cx: &mut TestAppContext) {
    let (main, cx, _dir) = page(cx);
    let title = stands(part::TITLE, 0, 0);
    let last = stands(part::THREAD, 1, part::SAYS);
    let (from, to) = (point(title.left(), title.center().y), point(last.left() + px(1.), last.center().y));
    // The letters' width is the font's: the end is put where three of them are.
    let to = (0..200)
        .map(|n| point(to.x + px(n as f32), to.y))
        .find(|at| nearest(column::PAGE, *at).is_some_and(|n| n.spot.byte == 3))
        .expect("inside the last text");
    // A step of 3: every gap on the way is gone over.
    let way = |n: f32| point(from.x + (to.x - from.x) * n, from.y + (to.y - from.y) * n);
    let steps = (f32::from(to.y - from.y) / 3.) as usize;
    let down: Vec<_> = (0..=steps).map(|n| way(n as f32 / steps as f32)).collect();
    drags(cx, &down);
    lets_go(cx, to);
    assert_eq!(copies(&main, cx).as_deref(), Some(ALL));
    let up: Vec<_> = down.into_iter().rev().collect();
    drags(cx, &up);
    lets_go(cx, from);
    assert_eq!(copies(&main, cx).as_deref(), Some(ALL), "and from below");
    assert!(!opened(&main, cx), "a drag opens nothing");
}

#[gpui::test]
fn a_drag_never_stops_or_flickers_on_the_way_down(cx: &mut TestAppContext) {
    let (main, cx, _dir) = page(cx);
    let (title, last) = (stands(part::TITLE, 0, 0), stands(part::THREAD, 1, part::SAYS));
    for x in [title.left() + px(2.), title.left() - px(40.), last.right() - px(20.)] {
        let from = point(title.left(), title.center().y);
        let way = (0..).map(|n| point(x, from.y + px(n as f32 * 2.))).take_while(|at| at.y < last.bottom());
        drags(cx, &[from]);
        let mut ended = main.read_with(cx, |m, _| m.code.selection.unwrap().ends().1.at);
        for at in way {
            cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
            cx.run_until_parked();
            let now = main.read_with(cx, |m, _| m.code.selection.expect("goes on").ends().1.at);
            // Along a row of the table the pointer is nearest to one cell and then another.
            let row = |p: Place| ((p.part, p.item) == TABLE).then_some(p.line / 2);
            assert!(
                now >= ended || row(now).is_some_and(|r| row(ended) == Some(r)),
                "{now:?} after {ended:?}"
            );
            ended = now;
        }
        assert_eq!((ended.part, ended.item), (part::THREAD, 1));
        lets_go(cx, from);
    }
}

#[gpui::test]
fn a_drag_may_begin_on_a_link_and_a_click_still_opens_it(cx: &mut TestAppContext) {
    let (main, cx, _dir) = page(cx);
    let line = stands(part::BODY, 5, 0);
    let on = (0..800)
        .map(|n| point(line.left() + px(n as f32), line.center().y))
        .find(|at| nearest(column::PAGE, *at).is_some_and(|n| n.spot.byte == 12))
        .expect("on the link");
    cx.simulate_click(on, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/why"));
    assert!(!opened(&main, cx));
    cx.update(|_, cx| cx.open_url("none"));
    let below = stands(part::THREAD, 0, part::SAYS);
    drags(cx, &[on, below.center(), on, below.bottom_right()]);
    lets_go(cx, below.bottom_right());
    assert_eq!(cx.opened_url().as_deref(), Some("none"), "a drag opens no link");
    let took = copies(&main, cx).unwrap();
    assert!(took.ends_with("for more.\n\nbo Jan 1\nFirst words."), "{took}");
}

#[gpui::test]
fn the_keys_take_all_of_the_page_and_escape_gives_back_what_was(cx: &mut TestAppContext) {
    let (main, cx, _dir) = page(cx);
    cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
    let one = stands(part::THREAD, 0, part::SAYS);
    drags(cx, &[point(one.left(), one.center().y)]);
    lets_go(cx, one.center());
    cx.dispatch_action(crate::SelectAll);
    let whole = copies(&main, cx).unwrap();
    let rest = "Second words.\n\nann Jan 1\nThird words.";
    assert!(
        whole.starts_with(ALL) && whole.ends_with(rest),
        "a thread that is not open is in it too: {whole}"
    );
    drags(cx, &[one.center(), stands(part::THREAD, 0, part::SAYS + 2).center()]);
    assert_ne!(copies(&main, cx).unwrap(), whole);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(copies(&main, cx).unwrap(), whole);
    lets_go(cx, one.center());
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[gpui::test]
fn what_is_selected_is_what_a_middle_click_pastes(cx: &mut TestAppContext) {
    let (main, cx, _dir) = page(cx);
    let one = stands(part::THREAD, 0, part::SAYS);
    cx.simulate_mouse_down(one.center(), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(one.center(), MouseButton::Left, Modifiers::none());
    assert_eq!(cx.update(|_, cx| murdock_kit::text::offered(cx)), None, "a click selects nothing");
    drags(cx, &[point(one.left(), one.center().y), one.bottom_right()]);
    lets_go(cx, one.bottom_right());
    assert_eq!(copies(&main, cx).as_deref(), Some("First words."));
    assert_eq!(cx.update(|_, cx| murdock_kit::text::offered(cx)).as_deref(), Some("First words."));
}

#[gpui::test]
fn what_is_selected_in_a_thread_is_not_selected_in_the_next_one(cx: &mut TestAppContext) {
    let (main, cx, _dir) = page(cx);
    let one = stands(part::THREAD, 0, part::SAYS);
    drags(cx, &[point(one.left(), one.center().y), one.bottom_right()]);
    lets_go(cx, one.bottom_right());
    let open = |cx: &mut VisualTestContext, id: u64| {
        main.update(cx, |m, cx| m.open_thread(id, cx));
        cx.run_until_parked();
    };
    let here = main.read_with(cx, |m, _| m.reading.thread_open.unwrap());
    open(cx, here);
    assert_eq!(copies(&main, cx).as_deref(), Some("First words."), "it is the same thread");
    open(cx, here + 2);
    assert_eq!(copies(&main, cx), None);
}

#[gpui::test]
fn a_press_in_the_room_round_a_cells_letters_takes_the_letter_it_is_beside(cx: &mut TestAppContext) {
    let (main, cx, _dir) = page(cx);
    let cell = stands(TABLE.0, TABLE.1, 2);
    for y in [cell.top() + px(1.), cell.bottom() - px(1.)] {
        let from = point(cell.left() + px(1.), y);
        let to = (0..200)
            .map(|n| point(from.x + px(n as f32), y))
            .find(|at| nearest(column::PAGE, *at).is_some_and(|n| n.spot.byte == 2))
            .expect("inside the cell");
        drags(cx, &[from, to]);
        lets_go(cx, to);
        assert_eq!(copies(&main, cx).as_deref(), Some("fr"));
    }
}

#[gpui::test]
fn a_picture_among_what_is_selected_is_copied_as_its_words(cx: &mut TestAppContext) {
    let (main, cx, _dir) = page(cx);
    let says = "One.\n\n```mermaid\ngraph TD\n  a --> b\n```\n\nTwo.";
    main.update(cx, |m, cx| {
        let Some(super::Load::Ready(c)) = m.reading.detail_mut() else { panic!("it is read") };
        c.description = says.to_string().into();
        crate::frames::notify(cx);
    });
    cx.run_until_parked();
    let (from, to) = (stands(part::BODY, 0, 0), stands(part::BODY, 2, 0));
    drags(cx, &[point(from.left(), from.center().y), to.bottom_right()]);
    lets_go(cx, to.bottom_right());
    assert_eq!(copies(&main, cx).as_deref(), Some("One.\n\ngraph TD\n  a --> b\n\nTwo."));
}

#[gpui::test]
fn the_keys_take_every_fact_of_the_about_card(cx: &mut TestAppContext) {
    let (main, cx, _dir) = page(cx);
    main.update_in(cx, |m, window, cx| m.open_about(window, cx));
    cx.run_until_parked();
    let fact = (0..800).flat_map(|y| (0..15).map(move |x| point(px(x as f32 * 90.), px(y as f32 * 2.))));
    let fact = fact.filter_map(|at| nearest(column::card("about"), at)).next().expect("it is up").shown;
    cx.simulate_click(fact.center(), Modifiers::none());
    cx.dispatch_action(crate::SelectAll);
    let all = main.read_with(cx, |m, _| m.selected_text(column::card("about"))).unwrap();
    assert!(all.lines().count() > 2, "{all}");
    assert!(!all.contains("Version"), "the names of the facts are labels: {all}");

    let name = point(fact.left() - px(20.), fact.center().y);
    drags(cx, &[name, point(fact.right() + px(1.), fact.center().y)]);
    lets_go(cx, name);
    let took = main.read_with(cx, |m, _| m.selected_text(column::card("about"))).unwrap();
    assert!(all.starts_with(&took), "a drag from a fact's name takes the fact: {took}");
}

fn says_one_of(column: Column, labels: &[&str]) -> bool {
    murdock_kit::text::words(column).iter().any(|(_, said)| labels.contains(&said.text.as_ref()))
}

/// Drags over each text of `column` that shows, from its one end to the other: it is taken whole and alone. Says
/// how many there were.
fn each_is_taken(main: &Entity<Main>, cx: &mut VisualTestContext, column: Column) -> usize {
    let mut texts = std::collections::BTreeMap::new();
    for at in (0..400).flat_map(|y| (0..120).map(move |x| point(px(x as f32 * 12.), px(y as f32 * 4.)))) {
        let near = nearest(column, at).filter(|n| n.shown.contains(&at));
        texts.extend(near.map(|n| (n.spot.at, n.shown)));
    }
    // Of a long list a part is enough.
    for (at, room) in texts.iter().step_by(1 + texts.len() / 40) {
        let said = murdock_kit::text::said(column, *at).expect("it is drawn").text;
        let to = point(room.right() + px(1.), room.bottom() - px(1.));
        drags(cx, &[point(room.left(), room.top() + px(1.)), to]);
        lets_go(cx, to);
        let took = main.read_with(cx, |m, _| m.selected_text(column));
        let took = took.unwrap_or_default();
        // Beside a cell the next one of its row begins.
        let next = murdock_kit::text::said(column, Place { line: at.line + 1, ..*at });
        let ends = next.filter(|next| next.tie == Tie::Cell).map(|_| '\t').filter(|_| took.ends_with('\t'));
        let said = format!("{said}{}", ends.map(String::from).unwrap_or_default());
        assert_eq!(took, said, "{column:?} {at:?}");
        copied_by_menu(main, cx, column, room.center(), &took);
    }
    texts.len()
}

fn right_click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
}

fn offered(main: &Entity<Main>, cx: &mut VisualTestContext) -> Vec<String> {
    main.read_with(cx, |m, _| m.menu.get().into_iter().flatten().map(|e| e.label.to_string()).collect())
}

/// A right click `at` raises a menu that has Copy once, first, which copies exactly `said`. What is selected stays,
/// and Escape shuts the menu and no more.
fn copied_by_menu(
    main: &Entity<Main>,
    cx: &mut VisualTestContext,
    column: Column,
    at: Point<Pixels>,
    said: &str,
) {
    let stands = |cx: &mut VisualTestContext| {
        main.read_with(cx, |m, _| (m.dialog(), m.settings.is_some(), m.selected_text(column)))
    };
    let was = stands(cx);
    right_click(cx, at);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(offered(main, cx), [""; 0], "{column:?}: Escape shuts it");
    assert_eq!(stands(cx), was, "{column:?}: and no more");
    right_click(cx, at);
    let items = offered(main, cx);
    let copies = items.iter().filter(|label| *label == "Copy").count();
    assert_eq!(
        (items.first().map(String::as_str), copies),
        (Some("Copy"), 1),
        "{column:?} {said:?}: {items:?}"
    );
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into()));
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some(said), "{column:?}");
    // A new item of History drops what is selected in it, and a copy is one.
    if column != column::HISTORY {
        assert_eq!(stands(cx), was, "{column:?}: a copy leaves all as it was");
    }
}

#[gpui::test]
fn what_the_settings_say_can_be_selected_their_names_cannot_and_a_drag_presses_nothing(
    cx: &mut TestAppContext,
) {
    let (main, cx, _, _, _dir) = page_up(cx);
    cx.simulate_resize(size(px(1440.), px(1600.)));
    main.update_in(cx, |m, window, cx| {
        (m.reading.detail_key, m.reading.detail) = (None, None);
        m.open_settings(None, window, cx)
    });
    for section in crate::settings::LINKED {
        main.update(cx, |m, cx| m.show_settings(section, cx));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let before = main.read_with(cx, |m, _| format!("{:?}", m.prefs));
        let n = each_is_taken(&main, cx, column::SETTINGS);
        assert!(n > 2, "{section:?} has {n} texts");
        assert!(!says_one_of(column::SETTINGS, &[section.title()]), "{section:?}: its heading is a label");
        main.read_with(cx, |m, _| {
            assert_eq!(m.settings.as_ref().map(|s| s.section), Some(section), "a drag opened another");
            assert_eq!(format!("{:?}", m.prefs), before, "{section:?}: a drag changed a setting");
        });
    }
}

#[gpui::test]
fn the_facts_of_a_page_and_what_failed_can_be_selected(cx: &mut TestAppContext) {
    let (main, cx, _dir) = page(cx);
    assert!(each_is_taken(&main, cx, column::FACTS) > 2);
    assert!(each_is_taken(&main, cx, column::SIDE) > 0);
    for column in [column::FACTS, column::PAGE, column::SIDE] {
        let labels = ["Reviewers", "Builds", "No builds", "Code", "Threads", "All changes", "Nobody yet"];
        assert!(!says_one_of(column, &labels), "{column:?}: {:?}", murdock_kit::text::words(column));
    }
    main.update(cx, |m, cx| {
        m.repos[0].read.state = Load::Failed("no answer from origin".into());
        crate::frames::notify(cx);
    });
    cx.run_until_parked();
    let why = "Branch status failed: no answer from origin";
    let columns = [column::FACTS, column::PAGE, column::SIDE];
    assert!(columns.iter().any(|c| says_one_of(*c, &[why])), "an error in a pill can be copied");
    main.update(cx, |m, cx| {
        m.fail("git push failed: the remote said no\nhint: fetch first");
        crate::frames::notify(cx);
    });
    cx.run_until_parked();
    // Of a copy made above, one says so.
    let failed = |c: &Column| !says_one_of(*c, &["Copied the selection"]);
    let toasts = (0..200).map(column::toast).filter(|c| murdock_kit::text::is_drawn(*c)).filter(failed);
    let toasts: Vec<_> = toasts.collect();
    assert_eq!(toasts.len(), 1);
    assert!(each_is_taken(&main, cx, toasts[0]) > 0);
}

#[gpui::test]
fn what_is_selected_goes_with_the_card_it_is_in(cx: &mut TestAppContext) {
    let (main, cx, _dir) = page(cx);
    cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
    main.update_in(cx, |m, window, cx| m.open_about(window, cx));
    cx.run_until_parked();
    assert!(each_is_taken(&main, cx, column::card("about")) > 2);
    cx.simulate_keystrokes("escape");
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let up = main.read_with(cx, |m, _| (m.about.is_some(), m.code.selection.is_some()));
    assert_eq!(up, (false, false));
}

/// A click on a word opens what it stands in, and a selection goes when other words come where it was.
#[gpui::test]
fn a_press_on_a_word_is_the_rows_and_what_moved_is_not_selected(cx: &mut TestAppContext) {
    let (main, cx, _dir) = page(cx);
    main.update(cx, |m, cx| {
        m.reading.thread_open = None;
        crate::frames::notify(cx);
    });
    cx.run_until_parked();
    let found = |says: &str| {
        let words = murdock_kit::text::words(column::FACTS);
        let at = words.iter().find(|(_, said)| said.text == says).map(|(at, _)| *at);
        let at = at.unwrap_or_else(|| panic!("{says} is there: {words:?}"));
        let points =
            (0..400).flat_map(|y| (0..240).map(move |x| point(px(x as f32 * 6.), px(y as f32 * 4.))));
        points.filter_map(|p| nearest(column::FACTS, p)).find(|n| n.spot.at == at).expect("it shows").shown
    };
    let (from, onto) = (found("feat"), found("main"));
    cx.simulate_click(onto.center(), Modifiers::none());
    cx.run_until_parked();
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some("feat"), "a press on the words is the button's");

    drags(cx, &[from.origin, point(onto.right() + px(1.), onto.center().y)]);
    lets_go(cx, onto.center());
    let took = |cx: &mut VisualTestContext| main.read_with(cx, |m, _| m.selected_text(column::FACTS));
    assert_eq!(took(cx).as_deref(), Some("feat → main"));
    main.update(cx, |m, cx| {
        let Some(super::Load::Ready(c)) = m.reading.detail_mut() else { panic!("it is read") };
        c.pr.as_mut().unwrap().destination_branch = "other".into();
        crate::frames::notify(cx);
    });
    cx.run_until_parked();
    assert_eq!(took(cx), None, "other words are there now");
}

/// The merge preview of a page read from the host, with the keyboard in its commit message as it opens.
fn merge_preview(cx: &mut TestAppContext) -> (Entity<Main>, &mut VisualTestContext, tempfile::TempDir) {
    let (main, cx, fake, _, dir) = page_up(cx);
    fake.set_draft("feat", false);
    cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
    main.update(cx, |m, cx| {
        m.settings = None;
        m.open_merge_preview(cx);
    });
    cx.run_until_parked();
    assert!(main.read_with(cx, |m, _| m.running.merge.is_some()));
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.run_until_parked();
    (main, cx, dir)
}

#[gpui::test]
fn the_merge_preview_is_copied_by_its_menu_and_by_the_keys(cx: &mut TestAppContext) {
    let (main, cx, _dir) = merge_preview(cx);
    // All of it shows: a drag takes no line that is scrolled away.
    main.update(cx, |m, _| m.running.merge.as_mut().unwrap().high = 600.);
    main.update(cx, |_, cx| crate::frames::notify(cx));
    cx.run_until_parked();
    let merge = column::card("merge");
    assert!(each_is_taken(&main, cx, merge) > 1, "{:?}", murdock_kit::text::words(merge));
    let took = main.read_with(cx, |m, _| m.selected_text(merge)).unwrap();
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into()));
    cx.simulate_keystrokes("secondary-c");
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied, Some(took));
}

#[gpui::test]
fn what_is_selected_on_a_page_in_code_and_in_history_is_first_in_the_menu_there(cx: &mut TestAppContext) {
    let (main, cx, _dir) = page(cx);
    assert!(each_is_taken(&main, cx, column::PAGE) > 5);
    main.update(cx, |m, cx| {
        m.settings = None;
        m.reading.set_pane(super::Pane::Files);
        crate::frames::notify(cx);
    });
    cx.run_until_parked();
    let code: Vec<_> = (0..4).map(column::code).filter(|c| murdock_kit::text::is_drawn(*c)).collect();
    assert!(!code.is_empty(), "the code is up");
    for column in code {
        assert!(each_is_taken(&main, cx, column) > 0);
    }
    main.update_in(cx, |m, window, cx| {
        m.fail("git push failed: the remote said no");
        m.open_history(window, cx);
    });
    cx.run_until_parked();
    assert!(each_is_taken(&main, cx, column::HISTORY) > 0);
}

/// Where nothing is selected, and the place has no menu, a right click offers the paragraph it is on.
#[gpui::test]
fn a_right_click_on_what_is_not_selected_copies_its_paragraph(cx: &mut TestAppContext) {
    let (main, cx, _dir) = page(cx);
    main.update_in(cx, |m, window, cx| m.open_about(window, cx));
    cx.run_until_parked();
    let about = column::card("about");
    let fact = (0..800).flat_map(|y| (0..15).map(move |x| point(px(x as f32 * 90.), px(y as f32 * 2.))));
    let fact = fact.filter_map(|at| nearest(about, at)).next().expect("it is up");
    let said = murdock_kit::text::said(about, fact.spot.at).unwrap().text;
    copied_by_menu(&main, cx, about, fact.shown.center(), &said);
    assert_eq!(main.read_with(cx, |m, _| m.selected_text(about)), None, "and selects nothing");
}

/// The menu a line of code has says Copy once, first.
#[gpui::test]
fn a_menu_a_place_has_keeps_what_it_has_after_the_copy(cx: &mut TestAppContext) {
    let (main, cx, _dir) = page(cx);
    let one = stands(part::THREAD, 0, part::SAYS);
    right_click(cx, one.center());
    let had = offered(&main, cx);
    assert!(!had.is_empty(), "a page has a menu of its own");
    cx.simulate_keystrokes("escape");
    drags(cx, &[point(one.left(), one.center().y), one.bottom_right()]);
    lets_go(cx, one.bottom_right());
    copied_by_menu(&main, cx, column::PAGE, one.center(), "First words.");
    right_click(cx, one.center());
    let has = offered(&main, cx);
    assert_eq!(has[0], "Copy");
    let rest = |all: &[String]| all.iter().filter(|l| *l != "Copy").cloned().collect::<Vec<_>>();
    assert_eq!(rest(&has), rest(&had));
}
