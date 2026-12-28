use gpui::{Context, Div, prelude::*};

use super::{Section, Settings};
use crate::app::Main;
use crate::settings::widgets::*;
use crate::theme::Theme;
use crate::ui::*;

impl Settings {
    pub(super) fn page_pane(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let s = Section::PullRequestPage;
        pane()
            .child(pane_header(t, s.title(), s.about()))
            .child(group_label(t, "How it reads"))
            .child(self.reading_card(t, cx))
            .child(note(
                t,
                "Yours, in `[review]`, for every repository. A repository sets its team's defaults in `.murdock/review.toml`; what you set here wins over them.",
            ))
    }

    fn reading_card(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        use murdock_core::review::settings::{Contrast, Order, Settings as Defaults};
        let r = &self.review;
        let d = Defaults::default();
        let order = r.order.unwrap_or(d.order) == Order::Review;
        let lift = r.contrast.unwrap_or(d.contrast) == Contrast::Adjust;
        let reset = |id: &'static str, key: &'static str, set: bool, cx: &mut Context<Main>| {
            set.then(|| {
                button(id, "Reset")
                    .small()
                    .tooltip("Drop yours; the repository's or Murdock's default stands")
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_review(key, None, cx)))
            })
        };
        let order_row = switch_row(
            t,
            "review-order",
            order,
            "Review order",
            "What is depended on first, each test after the source it covers. Off, the order the diff came in.",
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.pick_review("order", Some(if order { "path" } else { "review" }.into()), cx)
        }))
        .children(reset("review-order-reset", "order", r.order.is_some(), cx));
        let lift_row = switch_row(
            t,
            "review-contrast",
            lift,
            "Lift colours that do not read",
            "A token too faint on a changed line is drawn lighter or darker until it reads. Off, the theme's colours as they are.",
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.pick_review("contrast", Some(if lift { "off" } else { "adjust" }.into()), cx)
        }))
        .children(reset("review-contrast-reset", "contrast", r.contrast.is_some(), cx));
        card().row(order_row).row(lift_row).draw(t)
    }
}

impl Main {
    pub(crate) fn pick_review(
        &mut self,
        key: &'static str,
        value: Option<murdock_core::config::Value>,
        cx: &mut Context<Self>,
    ) {
        let wrote = murdock_core::config::Config::write_review(key, value.clone());
        if let Ok(cfg) = murdock_core::config::Config::load() {
            crate::theme::contrast::set_mode(cfg.review.contrast.unwrap_or_default());
        }
        let said = match value {
            Some(v) => format!("review {key} = {v}"),
            None => format!("review {key} back to the default"),
        };
        self.after_config_write(wrote, said, cx);
        self.reload_prefs(cx);
    }
}
