//! How a menu looks. What it does, and how it comes and goes, is the kit's (`murdock_kit::menu`).

use gpui::{AnyElement, Div, ElementId, Role, SharedString, Stateful, div, prelude::*, px};
pub use murdock_kit::menu::{Item, Menu, Shown};
use murdock_kit::scroll::{self, Area};

use crate::{
    icon::{self, Icon},
    theme::Theme,
    typo::{Size, Typeset},
    ui,
};

pub const ROW_H: f32 = 28.;
pub const MIN_W: f32 = 200.;
/// Between its rows, so two lit ones never touch.
pub const GAP: f32 = 1.;

/// What is on it, laid out.
pub fn body(t: &Theme) -> Div {
    div().flex().flex_col().gap(px(GAP)).p_1().min_w(px(MIN_W)).type_size(Size::Body).text_color(t.text)
}

/// `menu` in the window, with `body` on it.
pub fn hung(t: &Theme, menu: &Menu, body: Div) -> AnyElement {
    menu.hang(ui::raised(t), body)
}

pub fn mark(t: &Theme, i: Icon) -> AnyElement {
    icon::draw(i, t.text_muted).flex_none().into_any_element()
}

/// The room of a mark, on an item without one among others that have them.
pub fn no_mark() -> AnyElement {
    div().w(px(icon::SIZE)).flex_none().into_any_element()
}

/// Under the items of a list that leaves some out: how many, and how to come to them.
pub fn more(t: &Theme, hidden: usize, does: &str) -> Option<Div> {
    let says = format!("{hidden} more; type to {does}");
    (hidden > 0)
        .then(|| div().px_2().py_1().typeset(t, crate::typo::Role::Meta).child(crate::select::label(says)))
}

/// The box its items scroll in, where the window has no room for all of them. It has no bar: the items go to
/// its edge.
pub fn rows(menu: &Menu) -> Area {
    // One that goes and one that comes are drawn together.
    scroll::y(div().id(("menu-rows", menu.key())).role(Role::Menu))
        .track(&menu.scroll())
        .flex()
        .flex_col()
        .gap(px(GAP))
        .min_h_0()
}

/// An item. Each has a mark or none has.
pub fn row(
    t: &Theme,
    id: impl Into<ElementId>,
    mark: Option<AnyElement>,
    label: impl Into<SharedString>,
    lit: bool,
) -> Stateful<Div> {
    let label = label.into();
    row_with(t, id, mark, div().child(label.clone()), lit).aria_label(label)
}

/// One whose words are `says`, which may do more than be read. Who makes it names it.
pub fn row_with(
    t: &Theme,
    id: impl Into<ElementId>,
    mark: Option<AnyElement>,
    says: impl Styled + IntoElement,
    lit: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::MenuItem)
        .flex()
        .items_center()
        .gap_2()
        .h(px(ROW_H))
        .px_2()
        .flex_shrink_0()
        .rounded_md()
        .cursor_pointer()
        .text_color(t.text)
        .when(lit, |d| d.bg(t.ghost_hover))
        .children(mark)
        .child(says.flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
}

/// One with the keys that do the same, `on` or not.
pub fn keyed(
    t: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    keys: SharedString,
    lit: bool,
    on: bool,
) -> Stateful<Div> {
    row(t, id, None, label, lit)
        .gap_6()
        .when(!on, |d| d.text_color(t.text_disabled).cursor_default())
        .child(div().text_color(if on { t.text_muted } else { t.text_disabled }).child(keys))
}

/// The field a menu is searched in, over its items and in line with them.
pub fn search(t: &Theme, input: impl IntoElement) -> Div {
    let mark = icon::draw(Icon::Search, t.text_muted).size(px(icon::SIZE_SM)).flex_none();
    div()
        .flex()
        .items_center()
        .gap_2()
        .h(px(ROW_H))
        .px_2()
        .flex_shrink_0()
        .child(div().w(px(icon::SIZE)).flex_none().flex().justify_center().child(mark))
        .child(div().flex_1().min_w_0().type_size(Size::Body).child(input))
}

pub fn tick(t: &Theme, on: bool) -> Div {
    div()
        .w(px(icon::SIZE))
        .flex_none()
        .flex()
        .justify_center()
        .when(on, |d| d.child(icon::draw(Icon::Check, t.text_accent).size(px(icon::SIZE_SM))))
}
