//! How a field to write in looks. What it does is the kit's (`murdock_kit::field`).

use gpui::{AnyElement, App, Window, prelude::*, px};
pub use murdock_kit::field::*;
use murdock_kit::menu::Menu;

use crate::menu;
use crate::theme::Theme;
use crate::typo::Size;

/// Every field's keys and looks.
pub fn init(cx: &mut App) {
    murdock_kit::field::init(Dress { look: |window| look(Theme::of(window)), menu: text_menu }, cx);
}

/// One that lies on the code.
pub fn on_code(window: &Window) -> Look {
    look(Theme::of(window).code())
}

fn look(t: &Theme) -> Look {
    Look {
        ink: t.text,
        faint: t.text_placeholder,
        ground: t.editor,
        edge: t.border,
        lit: t.border_focused,
        selection: t.selection,
        caret: t.text_accent,
        size: px(Size::Body.px()),
    }
}

fn text_menu(menu: &Menu, items: &[TextItem], window: &Window) -> AnyElement {
    let t = Theme::of(window);
    let rows = items.iter().enumerate().map(|(ix, item)| {
        let (keys, lit) = (crate::keys::primary(item.key).into(), menu.lit() == Some(ix));
        menu.item(ix, menu::keyed(t, ("text-menu", ix), item.name, keys, lit, item.on))
    });
    menu::hung(t, menu, menu::body(t).child(menu::rows(menu).children(rows)))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{Entity, FocusHandle, TestAppContext, VisualTestContext, div};

    use super::*;

    thread_local! {
        static HEARD: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }

    fn took<E: 'static>(what: &'static str) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        move |_, _, _| HEARD.with_borrow_mut(|s| s.push(what))
    }

    fn heard() -> Vec<&'static str> {
        HEARD.with_borrow_mut(std::mem::take)
    }

    struct Page(Entity<TextField>, FocusHandle);

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .track_focus(&self.1)
                .key_context("Murdock")
                .on_action(took::<crate::Copy>("copy"))
                .on_action(took::<crate::SelectAll>("select-all"))
                .on_action(took::<crate::StrikeUndo>("undo-strike"))
                .on_action(took::<crate::StrikeRedo>("redo-strike"))
                .on_action(took::<crate::FindOpen>("find"))
                .child(self.0.clone())
        }
    }

    #[gpui::test]
    fn the_edit_keys_are_the_fields_and_find_is_the_windows(cx: &mut TestAppContext) {
        cx.update(|cx| {
            init(cx);
            cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default())));
        });
        let (page, cx) =
            cx.add_window_view(|_, cx| Page(cx.new(|cx| TextField::new("here", cx)), cx.focus_handle()));
        let field = page.read_with(cx, |p, _| p.0.clone());
        cx.run_until_parked();
        cx.update(|window, cx| window.focus(&field.read(cx).focus_handle.clone(), cx));
        cx.run_until_parked();
        let text = |cx: &mut VisualTestContext| field.read_with(cx, |f, cx| f.text(cx));
        cx.simulate_input("hello world");
        cx.simulate_keystrokes("secondary-a secondary-c secondary-x");
        assert_eq!(text(cx), "");
        cx.simulate_keystrokes("secondary-v secondary-v");
        assert_eq!(text(cx), "hello worldhello world");
        cx.simulate_keystrokes("secondary-z");
        assert_eq!(text(cx), "hello world");
        cx.simulate_keystrokes("secondary-shift-z");
        assert_eq!(text(cx), "hello worldhello world");
        assert_eq!(heard(), Vec::<&str>::new(), "the window heard none of them");
        cx.simulate_keystrokes("secondary-f");
        assert_eq!(heard(), ["find"]);
    }
}
