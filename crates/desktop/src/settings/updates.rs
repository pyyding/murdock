use gpui::{Context, Div, SharedString, div, prelude::*};

use super::{Section, Settings};
use crate::app::Main;
use crate::released;
use crate::select;
use crate::settings::widgets::*;
use crate::theme::*;
use crate::typo::{Role, Typeset};
use crate::ui::button;
use murdock_core::brand::{CLI, NAME};
use murdock_core::update::{News, built::VERSION, bundled};

const SHOWN: usize = 10;

impl Settings {
    pub(super) fn updates_value(&self) -> &'static str {
        match released::updater() {
            Ok(_) if released::auto() => "automatic",
            Ok(_) => "when asked",
            Err(_) if crate::update::source().is_some() && released::from_checkout() => "checkout",
            Err(_) => "off",
        }
    }

    pub(super) fn updates_pane(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let s = Section::Updates;
        let says = released::says();
        let checkout = crate::update::source().map(|(path, _)| path);
        let (about, button) = match (released::updater(), &checkout) {
            (Ok(_), _) => {
                let button = match says.ready {
                    true => button("updates-restart", "Restart")
                        .primary()
                        .on_click(cx.listener(|this, _, _, cx| this.restart_to_update(cx))),
                    false => button("updates-look", "Check now")
                        .outlined()
                        .on_click(cx.listener(|this, _, _, cx| this.check_updates_now(cx))),
                };
                (says.line.unwrap_or_else(|| "Not looked for a new version yet".into()), Some(button))
            }
            (Err(_), Some(_)) if !released::from_checkout() => (
                "This build is from a checkout, and updates come from releases: install the released app to get them".into(),
                None,
            ),
            (Err(why), _) => (murdock_core::text::capital(&why.to_string()), None),
        };
        let this = card().row(
            row(t, "updates-version", false)
                .child(titled(t, select::read(format!("{NAME} {VERSION}")), about))
                .children(button),
        );
        let mut pane = pane().child(pane_header(t, s.title(), s.about())).child(this.draw(t));
        if !says.news.is_empty() {
            pane = pane.child(news(t, "What you get", &says.news));
        }
        if released::updater().is_ok() {
            let auto = released::auto();
            let switch = switch_row(
                t,
                "updates-auto",
                auto,
                "Update automatically",
                "A new version is fetched when it is out, checked and tried, and goes in when you quit or restart",
            )
            .on_click(cx.listener(move |this, _, _, cx| this.pick_auto_update(!auto, cx)));
            pane = pane.child(card().row(switch).draw(t)).child(note(
                t,
                format!(
                    "Every version is signed, and one that does not start twice is taken back out by \
                     itself. `{CLI} update` does the same from a terminal, and `{CLI} update --back` \
                     returns to the version before."
                ),
            ));
        } else if let Some(path) = checkout {
            let on = released::from_checkout();
            let switch = switch_row(
                t,
                "updates-checkout",
                on,
                "Update from the checkout",
                format!("New commits on main are pulled into `{}` and built there", path.display()),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.pick_updates_from_checkout(!on, cx)));
            pane = pane
                .child(card().row(switch).draw(t))
                .child(note(t, "Off is saved as `[ui] updates = \"releases\"`."));
        }
        pane.child(news(t, "What's new", &bundled()[..bundled().len().min(SHOWN)]))
    }
}

fn news(t: &Theme, heading: &'static str, news: &[News]) -> Div {
    let mut versions = card().heading(heading);
    for n in news {
        let id = SharedString::from(format!("news-{heading}-{}", n.version));
        versions = versions.row(row(t, id, false).child(notes(t, Some(n.version.to_string()), &n.notes)));
    }
    versions.draw(t)
}

pub(crate) fn notes(t: &Theme, name: Option<String>, notes: &[String]) -> Div {
    let notes = notes.iter().map(|l| {
        div()
            .flex()
            .gap_2()
            .typeset(t, Role::SmallMuted)
            .child("·")
            .child(div().flex_1().min_w_0().child(select::read_ticked(l.clone())))
    });
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_1()
        .children(name.map(|n| div().typeset(t, Role::Small).child(select::read(n).apart())))
        .children(notes)
}
