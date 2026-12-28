use super::Main;
use crate::off::Off;
use crate::select;
use crate::theme::Theme;
use crate::typo::{Role, Size, Typeset};
use crate::ui::{DialogWidth, Modal, button, copy_button, dialog, modal};
use gpui::prelude::*;
use gpui::{App, Context, Div, FontWeight, Stateful, Window, div, img, px};
use murdock_core::about::{Fact, text};
use murdock_core::brand::NAME;
use std::path::PathBuf;
use std::rc::Rc;

// grid: the app's own mark, as wide as the facts' names, so the name and what they say share an edge.
const ICON: f32 = 56.;

pub(crate) fn title() -> String {
    format!("About {NAME}")
}

pub(super) struct About {
    pub facts: Vec<Fact>,
    licences: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Act {
    Updates,
    Licences,
    Close,
}

pub(super) type Press = Rc<dyn Fn(Act, &mut Window, &mut App)>;

pub(super) fn card(t: &Theme, facts: &[Fact], licences: bool, press: &Press) -> Stateful<Div> {
    let on = |act: Act| {
        let press = press.clone();
        move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| press(act, window, cx)
    };
    let head = div()
        .flex()
        .items_center()
        .gap_4()
        .child(img("appicon/square.png").size(px(ICON)).rounded_xl())
        .child(div().type_size(Size::Page).font_weight(FontWeight::SEMIBOLD).child(select::read(NAME)));
    let rows = facts.iter().map(|(name, says)| {
        div()
            .id(*name)
            .role(gpui::Role::Label)
            .aria_value(format!("{name}: {says}"))
            .flex()
            .gap_4()
            .typeset(t, Role::Small)
            .child(div().w(px(ICON)).flex_none().text_color(t.text_muted).child(select::label(*name)))
            .child(div().flex_1().min_w_0().child(select::read(says.clone())))
    });
    dialog("about", DialogWidth::Narrow)
        .child(head)
        .child(div().flex().flex_col().gap_1().children(rows))
        .lead(button("about-updates", "Check for updates").small().outlined().on_click(on(Act::Updates)))
        .when(licences, |d| {
            d.lead(button("about-licences", "Licences").small().outlined().on_click(on(Act::Licences)))
        })
        .action(copy_button("about-copy", "Copy", text(facts)))
        .action(button("about-close", "Close").small().outlined().answers().on_click(on(Act::Close)))
        .draw(t)
        .id("about")
        .role(gpui::Role::Dialog)
        .aria_label(title())
}

impl Main {
    pub(crate) fn open_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let facts = cx.background_executor().off(|| (crate::BUILD.facts(), murdock_core::update::notices()));
        cx.spawn_in(window, async move |this, cx| {
            let (facts, licences) = facts.await;
            this.update(cx, |this, cx| {
                if this.dialog().is_some() {
                    return;
                }
                this.about = Some(About { facts, licences });
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn close_about(&mut self, cx: &mut Context<Self>) {
        if self.about.take().is_some() {
            crate::frames::notify(cx);
        }
    }

    pub(super) fn about_modal(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Modal> {
        let about = self.about.as_ref()?;
        let main = cx.entity().downgrade();
        let press: Press = Rc::new(move |act, window, cx| {
            main.update(cx, |this, cx| {
                if let (Act::Licences, Some(file)) =
                    (act, this.about.as_ref().and_then(|a| a.licences.as_ref()))
                {
                    return cx.open_with_system(file);
                }
                this.close_about(cx);
                if act == Act::Updates {
                    this.open_settings(None, window, cx);
                    this.show_settings(crate::settings::Section::Updates, cx);
                    this.check_updates_now(cx);
                }
            })
            .ok();
        });
        let card = card(t, &about.facts, about.licences.is_some(), &press);
        let dismiss = cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| this.close_about(cx));
        Some(modal(t, card, crate::layer::DIALOG).shuts(dismiss))
    }
}
