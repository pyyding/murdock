use crate::typo::{Role, Size, Typeset};
use gpui::prelude::*;
use murdock_core::brand;

use gpui::{FontWeight, SharedString, div, img, px};

use crate::theme::Theme;

const ICON: f32 = 96.;

pub(super) fn render(t: &Theme, message: SharedString) -> impl IntoElement {
    let lit = crate::ui::waiting_dots();
    let dots = div().flex().children((0..3).map(|i| {
        // tone: an unlit dot, kept clear so the line does not shift.
        div().child(".").text_color(if i < lit { t.text_muted } else { t.text_muted.opacity(0.) })
    }));
    div()
        .id("splash")
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_4()
        .bg(t.background)
        .child(img("appicon/square.png").size(px(ICON)).rounded_xl())
        .child(div().type_size(Size::Page).font_weight(FontWeight::SEMIBOLD).child(brand::NAME))
        .child(div().flex().items_center().typeset(t, Role::SmallMuted).child(message).child(dots))
}
