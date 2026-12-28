//! What stands in the strip at the right of its ways, in a window of any width.

use super::home::head_left;
use super::{Main, menu::Entry};
use crate::ui::Button;
use gpui::prelude::*;
use gpui::{AnyElement, AvailableSpace, canvas, div, px, size};
use std::{cell::RefCell, rc::Rc};

/// The room the ways have at least while the repository's name is cut and the stack's control is whole.
const WAYS: f32 = 227.;
/// The same with the control gone: the way back and the repository's picture with its caret.
const WAYS_LEAST: f32 = 100.;
/// The change's side beside a repository's whole name, and the least it has beside the control.
const REST: f32 = 390.;
const REST_LEAST: f32 = 280.;
const APART: f32 = 12.;

/// The menu's entries for the parts that went.
pub(super) type Gone = Rc<RefCell<Vec<Entry>>>;

/// Which of the strip's parts stays longest as the window gets narrow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Keep {
    /// The link's buttons, and words the page says too.
    Spare,
    Second,
    Artifacts,
    Code,
    /// The first of them longest.
    Act(std::cmp::Reverse<usize>),
    Menu,
}

pub(super) struct Part {
    pub(super) keep: Keep,
    pub(super) el: AnyElement,
    instead: Vec<Entry>,
}

impl Part {
    pub(super) fn new(keep: Keep, el: impl IntoElement) -> Self {
        Self { keep, el: el.into_any_element(), instead: Vec::new() }
    }

    /// The menu has what the button says and does when it goes.
    pub(super) fn of(keep: Keep, mut button: Button) -> Self {
        let instead = button.stand().map(Entry::instead);
        Self::new(keep, button).instead(instead)
    }

    pub(super) fn instead(mut self, of: impl IntoIterator<Item = Entry>) -> Self {
        self.instead.extend(of);
        self
    }
}

/// How many of these, the ones that stay longest, fit. `room` is what each takes with the gap beside it.
fn fitting(parts: &[(Keep, f32)], room: f32) -> Vec<bool> {
    let mut order: Vec<usize> = (0..parts.len()).collect();
    order.sort_by_key(|&ix| std::cmp::Reverse(parts[ix].0));
    let mut stays = vec![false; parts.len()];
    let mut left = room;
    for ix in order {
        left -= parts[ix].1;
        // Whatever stays less long goes too: a wider window never shows less.
        if left < -0.5 {
            break;
        }
        stays[ix] = true;
    }
    stays
}

/// A row that always holds together: `parts` at its end, and `middle` in all that is before
/// them, which is `least` wide or more. The parts stand `between` apart.
pub(super) fn holds(
    middle: impl IntoElement,
    least: f32,
    between: f32,
    mut parts: Vec<Part>,
    gone: Gone,
) -> impl IntoElement {
    let whole =
        |el: AnyElement| div().h_full().flex().flex_none().items_center().child(el).into_any_element();
    parts.iter_mut().for_each(|part| {
        let el = std::mem::replace(&mut part.el, gpui::Empty.into_any_element());
        part.el = whole(el);
    });
    let mut middle = div().size_full().child(middle).into_any_element();
    let row = canvas(
        move |bounds, window, cx| {
            let high = AvailableSpace::Definite(bounds.size.height);
            let widths: Vec<(Keep, f32)> = parts
                .iter_mut()
                .map(|part| {
                    let w = part.el.layout_as_root(size(AvailableSpace::MaxContent, high), window, cx).width;
                    (part.keep, f32::from(w) + between)
                })
                .collect();
            let stays = fitting(&widths, f32::from(bounds.size.width) - least - APART + between);
            let mut to = bounds.right() + px(between);
            let mut drawn = Vec::new();
            let went = parts.iter().zip(&stays).filter(|(_, stays)| !**stays);
            *gone.borrow_mut() = went.flat_map(|(part, _)| part.instead.iter().cloned()).collect();
            for (ix, part) in parts.into_iter().enumerate().rev() {
                if !stays[ix] {
                    continue;
                }
                to -= px(widths[ix].1);
                drawn.push((to, part.el));
            }
            drawn.reverse();
            let to = if drawn.is_empty() { bounds.right() } else { to - px(APART) };
            let room =
                size((to - bounds.left()).max(px(0.)), bounds.size.height).map(AvailableSpace::Definite);
            middle.layout_as_root(room, window, cx);
            middle.prepaint_at(bounds.origin, window, cx);
            let mut out = vec![middle];
            for (x, mut el) in drawn {
                el.prepaint_at(gpui::point(x, bounds.top()), window, cx);
                out.push(el);
            }
            out
        },
        |_, drawn, window, cx| drawn.into_iter().for_each(|mut el| el.paint(window, cx)),
    );
    row.size_full()
}

impl Main {
    /// The least width of what is said of the change, beside the strip's ways. It hangs on the window alone, so the
    /// ways stand where they stand whatever a button there says.
    pub(super) fn rest_least(&self) -> f32 {
        // The traffic lights take from it what they take.
        let window = self.reading.window_w - (head_left(self.window.fullscreen) - head_left(true));
        (window - WAYS).clamp(REST_LEAST, REST).min(window - WAYS_LEAST).max(0.) - self.ways_w()
    }
}

#[cfg(test)]
mod tests {
    use super::{super::keyboard::tests::as_the_window, super::stackswitch::tests as stack, *};
    use crate::app::{Load, Pane, detail::read::follows_writes::page_up};
    use murdock_core::forge::Member;
    use proptest::prelude::*;
    use std::cmp::Reverse;

    const RIGHT: &[&str] = &[
        "button submit-review",
        "button artifacts",
        "button code",
        "button ready",
        "button push",
        "button merge",
        "button copy-pr-link",
        "button open-in-browser",
        "button more",
    ];

    const WORDS: &[(&str, &str)] = &[
        ("button code", "Code"),
        ("button merge", "Merge into s1…"),
        ("button ready", "Mark ready and ask"),
        ("button push", "Push 1 commit"),
    ];

    proptest! {
        /// The law: what stays fits, nothing that stays longer went before it, and more room never shows less.
        #[test]
        fn what_stays_fits_and_goes_in_order(
            ws in prop::collection::vec(1u32..200, 0..8), room in 0u32..900, more in 0u32..200
        ) {
            let parts: Vec<_> =
                ws.iter().enumerate().map(|(n, w)| (Keep::Act(Reverse(n)), *w as f32)).collect();
            let stays = fitting(&parts, room as f32);
            let all: f32 = parts.iter().zip(&stays).filter(|(_, s)| **s).map(|((_, w), _)| w).sum();
            prop_assert!(all <= room as f32 + 0.5);
            prop_assert!(stays.windows(2).all(|two| two[0] || !two[1]));
            let wider = fitting(&parts, (room + more) as f32);
            prop_assert!(stays.iter().zip(&wider).all(|(was, is)| *is || !*was));
        }
    }

    /// What went is pressed in the menu as it was in the strip.
    #[test]
    fn what_went_from_the_strip_is_pressed_in_the_menu() {
        as_the_window(|cx| {
            let (main, cx, _, _, _dir) = page_up(cx);
            stack::shows(&main, cx, &stack::stack(4), 1);
            cx.simulate_resize(gpui::size(px(320.), px(900.)));
            cx.run_until_parked();
            assert!(cx.debug_bounds("button code").is_none());
            let at = cx.debug_bounds("button more").expect("the menu").center();
            cx.simulate_click(at, gpui::Modifiers::none());
            cx.run_until_parked();
            main.update_in(cx, |m, window, cx| {
                let code = m.strip_menu().iter().position(|e| e.label == "Code").expect("Code in the menu");
                m.pick_menu(code, window, cx);
            });
            cx.run_until_parked();
            assert_eq!(main.read_with(cx, |m, _| m.reading.pane), Pane::Files);
        });
    }

    /// The law: at any width no button of the strip lies on another or past the window's edge, a wider window shows
    /// all a narrower one does, and what went from it is in the menu, which never goes.
    #[test]
    fn no_button_of_the_strip_lies_on_another() {
        as_the_window(|cx| {
            let (main, cx, _, _, _dir) = page_up(cx);
            let long = Member {
                id: "max".into(),
                name: "Maximiliana Featherstonehaugh-Cholmondeley".into(),
                avatar: None,
                handle: "max".into(),
            };
            // Whether it is a draft, and out of date with commits to push.
            for (draft, late) in [(false, false), (true, false), (true, true), (false, true)] {
                let mut infos = stack::stack(4);
                let pr = infos[1].pr.as_mut().unwrap();
                (pr.draft, pr.url) = (draft, Some("https://host.example/pr/102".into()));
                (infos[1].facts.outdated, infos[1].facts.unpushed) = (late, late);
                infos[1].facts.ahead = usize::from(late);
                murdock_core::stack::restate(&mut infos[1]);
                stack::shows(&main, cx, &infos, 1);
                main.update(cx, |m, _| m.prefs.repos = stack::merges_stacks(m, true));
                let mut had: Vec<&str> = Vec::new();
                // Push, whom to ask and Merge at once.
                let wide = if late && !draft { 1200 } else { 900 };
                for w in (300..=1500).step_by(10) {
                    main.update(cx, |m, cx| {
                        let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!("no page") };
                        // The page in front is not read anew.
                        c.pr = infos[1].pr.clone();
                        c.waiting = vec![long.clone()];
                        crate::frames::notify(cx);
                    });
                    cx.simulate_resize(gpui::size(px(w as f32), px(900.)));
                    cx.run_until_parked();
                    let ways = ["button back", "place-picker", "place-menu", "stack-switch"];
                    let row = [&ways[..], RIGHT, &["button window-close"]].concat();
                    let mut row: Vec<_> =
                        row.into_iter().filter_map(|p| Some((p, cx.debug_bounds(p)?))).collect();
                    // Which stands first depends on what the change waits for.
                    row.sort_by_key(|(_, at)| at.left());
                    for two in row.windows(2) {
                        assert!(two[0].1.right() <= two[1].1.left(), "{two:?} at {w}, draft {draft}");
                    }
                    assert!(row.last().unwrap().1.right() <= px(w as f32), "past the edge at {w}");
                    let shown: Vec<_> = row.into_iter().map(|(p, _)| p).collect();
                    let menu = main.read_with(cx, |m, _| m.strip_menu());
                    for (part, words) in WORDS {
                        let there = menu.iter().filter(|e| e.label.starts_with(words)).count();
                        let there = there + usize::from(shown.contains(part));
                        // One that is held does nothing, so no menu has it.
                        let off = match *part {
                            "button merge" => draft || late,
                            "button ready" => !draft,
                            "button sync" | "button push" => !late,
                            _ => false,
                        };
                        assert!(there > 0 || off, "{words} is nowhere at {w}, draft {draft}");
                    }
                    let held = shown.contains(&"button merge");
                    assert!(w < wide || draft || held, "{shown:?} at {w}");
                    // One long name does not take the others' room.
                    assert!(w < wide || shown.contains(&"button code"), "{shown:?} at {w}");
                    assert!(shown.contains(&"button more"), "no menu at {w}");
                    assert!(
                        cx.debug_bounds("button add-reviewer").is_some(),
                        "no reviewers in the page at {w}"
                    );
                    assert!(
                        had.iter().all(|p| shown.contains(p)),
                        "{shown:?} at {w}, {had:?} in a narrower one"
                    );
                    had = shown;
                }
            }
        });
    }
}
