//! A page with a file of one line of 15 MB, as a source map is.

use super::{
    Main, Pane, Read,
    detail::read::follows_writes::page_up,
    tabs::{DetailKey, Tab},
};
use crate::change::{LETTERS_DRAWN, tests::pr_change_of};
use crate::select::column;
use gpui::{
    Entity, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px,
    size,
};
use murdock_core::review::LONGEST_LINE;
use murdock_kit::text::nearest;

/// More than a window of 1440 points is wide, with what stands ready on both sides of it.
const MOST: usize = 1000;

fn draws(cx: &mut VisualTestContext, main: &Entity<Main>) -> usize {
    LETTERS_DRAWN.set(0);
    main.update(cx, |_, cx| crate::frames::notify(cx));
    cx.run_until_parked();
    LETTERS_DRAWN.get()
}

#[gpui::test]
fn a_line_of_15_mb_is_drawn_as_far_as_it_shows_and_copied_whole(cx: &mut TestAppContext) {
    let line: String = (0..).map(|n| format!("{n:07},")).take(15_000_000 / 8).collect();
    let (main, cx, _fake, id, _dir) = page_up(cx);
    let diff = format!(
        "diff --git a/big.js.map b/big.js.map\nnew file mode 100644\n--- /dev/null\n+++ b/big.js.map\n@@ -0,0 +1 @@\n+{line}\n"
    );
    let change = pr_change_of(&diff, Vec::new());
    cx.simulate_resize(size(px(1440.), px(900.)));
    main.update(cx, |m, cx| {
        let key = DetailKey::Pr { repo: 0, id };
        m.settings = None;
        m.tabs = vec![Tab::new(key.clone(), Pane::Files)];
        (m.active, m.reading.detail) = (Some(0), Some(Read::new()));
        m.reading.detail_key = Some(key.clone());
        m.deliver(&key, Ok(change), cx);
        m.reading.set_pane(Pane::Files);
        m.reading.open_files(cx);
    });
    let drawn = draws(cx, &main);
    assert!((1..MOST).contains(&drawn), "{drawn} letters");

    let code = (0..4).map(column::code).find(|c| murdock_kit::text::is_drawn(*c)).expect("the code is up");
    let points = (0..225).flat_map(|y| (0..36).map(move |x| point(px(x as f32 * 40.), px(y as f32 * 4.))));
    let row = points.filter_map(|at| nearest(code, at)).next().expect("its line shows").shown;
    let took = |cx: &mut VisualTestContext| main.read_with(cx, |m, _| m.selected_text(code)).unwrap();
    let drags = |cx: &mut VisualTestContext| {
        let (from, to) = (row.center(), row.center() + point(px(60.), px(0.)));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        for at in [from, to] {
            cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
            cx.run_until_parked();
        }
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        took(cx)
    };
    let first = drags(cx);
    let at = line[..LONGEST_LINE].find(&first).expect("letters of the line");

    cx.simulate_event(ScrollEvent {
        position: row.center(),
        delta: ScrollDelta::Pixels(point(px(-20_000.), px(0.))),
        ..Default::default()
    });
    let drawn = draws(cx, &main);
    assert!((1..MOST).contains(&drawn), "{drawn} letters where it is scrolled to");
    let further = drags(cx);
    let then = line[..LONGEST_LINE].find(&further).expect("letters of the line");
    assert!(first.len() > 3 && then > at + 1000, "{first} and then {further}");

    cx.dispatch_action(crate::SelectAll);
    assert!(took(cx).contains(&line), "all of it is copied, also what is not shown");
}
