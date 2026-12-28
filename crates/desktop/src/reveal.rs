use crate::ui::Button;
use gpui::{
    Div, InteractiveElement, IntoElement, ParentElement, SharedString, Stateful, StatefulInteractiveElement,
    Styled,
};
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

const SEEN: Duration = Duration::from_millis(400);

thread_local! {
    static UNDER: RefCell<Option<(SharedString, Instant)>> = const { RefCell::new(None) };
}

pub fn over(
    row: Stateful<Div>,
    key: SharedString,
    buttons: impl Styled + InteractiveElement + IntoElement,
) -> Stateful<Div> {
    let group = key.clone();
    row.group(key.clone())
        .on_mouse_move({
            let key = key.clone();
            move |_, _, _| arrive(&key, Instant::now())
        })
        .on_hover(move |on, _, _| {
            leave(&key);
            if *on {
                arrive(&key, Instant::now())
            }
        })
        .child(buttons.invisible().group_hover(group, |s| s.visible()))
}

fn arrive(key: &SharedString, now: Instant) {
    UNDER.with_borrow_mut(|under| {
        if under.as_ref().is_none_or(|(k, _)| k != key) {
            *under = Some((key.clone(), now));
        }
    })
}

fn leave(key: &SharedString) {
    UNDER.with_borrow_mut(|under| {
        if under.as_ref().is_some_and(|(k, _)| k == key) {
            *under = None;
        }
    })
}

pub fn meant(key: &SharedString) -> bool {
    seen(key, Instant::now())
}

fn seen(key: &SharedString, now: Instant) -> bool {
    UNDER.with_borrow(|under| {
        under.as_ref().is_some_and(|(k, since)| k == key && now.duration_since(*since) >= SEEN)
    })
}

impl Button {
    pub fn revealed(self, key: &SharedString) -> Self {
        let key = key.clone();
        self.only_if(move || meant(&key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Modifiers, Render, TestAppContext, Window, div, point, px};
    use std::{cell::Cell, rc::Rc};

    struct Row {
        opened: Rc<Cell<u32>>,
        wrote: Rc<Cell<u32>>,
        gone: bool,
    }

    impl Render for Row {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let (opened, wrote) = (self.opened.clone(), self.wrote.clone());
            if self.gone {
                return div();
            }
            let key = SharedString::from("row");
            let write = crate::ui::button("write", "Create")
                .revealed(&key)
                .on_click(move |_, _, _| wrote.set(wrote.get() + 1));
            let card =
                over(div().id("card").relative().size_full(), key, div().absolute().inset_0().child(write));
            div().size_full().child(
                div()
                    .id("row")
                    .w(px(300.))
                    .h(px(60.))
                    .child(card)
                    .on_click(move |_, _, _| opened.set(opened.get() + 1)),
            )
        }
    }

    #[gpui::test]
    fn a_press_that_came_with_the_pointer_opens_the_row_and_a_later_one_is_the_buttons(
        cx: &mut TestAppContext,
    ) {
        let (opened, wrote) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let row = Row { opened: opened.clone(), wrote: wrote.clone(), gone: false };
        let (view, cx) = cx.add_window_view(|_, _| row);
        let at = point(px(20.), px(10.));
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.simulate_click(at, Modifiers::default());
        assert_eq!((opened.get(), wrote.get()), (1, 0));
        std::thread::sleep(SEEN + Duration::from_millis(20));
        cx.simulate_click(at, Modifiers::default());
        assert_eq!((opened.get(), wrote.get()), (1, 1));
        cx.simulate_mouse_move(point(px(20.), px(200.)), None, Modifiers::default());
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.simulate_click(at, Modifiers::default());
        assert_eq!((opened.get(), wrote.get()), (2, 1));
        for gone in [true, false] {
            std::thread::sleep(SEEN + Duration::from_millis(20));
            view.update(cx, |row, cx| {
                row.gone = gone;
                cx.notify();
            });
            cx.run_until_parked();
            let to = if gone { point(px(20.), px(200.)) } else { at };
            cx.simulate_mouse_move(to, None, Modifiers::default());
        }
        cx.simulate_click(at, Modifiers::default());
        assert_eq!((opened.get(), wrote.get()), (3, 1));
    }

    #[test]
    fn another_row_under_a_still_pointer_is_not_the_one_that_was_seen() {
        let (a, b) = (SharedString::from("a"), SharedString::from("b"));
        let now = Instant::now();
        arrive(&a, now);
        assert!(!seen(&a, now) && seen(&a, now + SEEN));
        assert!(!seen(&b, now + SEEN));
        arrive(&b, now + SEEN);
        leave(&a);
        assert!(!seen(&a, now + SEEN * 3) && seen(&b, now + SEEN * 3));
    }
}
