//! How HTML artifacts open on this system, and the command that would open them in a better way. Nothing
//! is run for the person, and nothing is looked for before this pane is open.

use crate::off::Off;
use gpui::{Context, Div, div, prelude::*};

use murdock_core::config::Config;

use super::{Section, Settings};
use crate::app::Main;
use crate::app::artifact_page::setup::{Opens, Setup, look};
use crate::settings::widgets::*;
use crate::theme::Theme;
use crate::ui::*;

/// A Mac needs nothing for them.
pub(super) const MAY_NEED_SETUP: bool = cfg!(target_os = "linux");
pub(super) const PAGES_ON_CARD: &str = "artifact-pages-card";
pub(super) const PAGES_ON_CARD_NAME: &str = "Draw HTML artifacts on the graphics card";
const PAGES_ON_CARD_ABOUT: &str = "Scrolling a page takes far less of the processor. What the page runs can then reach the graphics driver.";
pub(crate) const OPENS: &str = "html-artifacts-open";

#[derive(Default)]
pub struct Pages {
    /// None until it was first looked at.
    found: Option<Setup>,
    /// The look under way. A newer one takes its place.
    looking: Option<gpui::Task<()>>,
}

impl Settings {
    /// How HTML artifacts open here, under where all of them go.
    pub(super) fn html_part(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let (opens, why) = match &self.pages.found {
            Some(found) => (found.opens.says(), found.why.clone()),
            None => ("Looking…", "Trying an empty page".into()),
        };
        let add = self.pages.found.as_ref().and_then(|f| f.add.clone()).map(|(gives, run)| {
            let copy = copy_button("html-artifacts-copy", "Copy", run.clone());
            let line = with_controls(
                row(t, "html-artifacts-command", false),
                div().min_w_0().child(command(t, run)),
                vec![copy.into_any_element()],
            );
            div().flex().flex_col().gap_2().child(card().heading(gives).row(line).draw(t)).child(note(
                t,
                "Run it in a terminal. This page looks again when you come back to the window.",
            ))
        });
        let packages = self.pages.found.as_ref().filter(|f| !f.packages.is_empty()).map(|f| {
            let heading = if f.add.is_some() { "What it installs" } else { "What draws them" };
            let rows = f.packages.iter().map(|p| row(t, p.name, false).child(p.line(t)));
            rows.fold(card().heading(heading), |card, row| card.row(row)).draw(t)
        });
        let on = self.pages_on_card;
        // It does nothing to a page in a window of its own.
        let inside = self.pages.found.as_ref().is_some_and(|f| f.opens == Opens::Inside);
        let switch = (inside && MAY_NEED_SETUP).then(|| {
            let row = switch_row(t, PAGES_ON_CARD, on, PAGES_ON_CARD_NAME, PAGES_ON_CARD_ABOUT)
                .on_click(cx.listener(move |this, _, _, cx| this.pick_pages_on_card(!on, cx)));
            card().heading("Inside the app").row(row).draw(t)
        });
        pane()
            .child(card().row(row(t, OPENS, false).child(titled(t, opens, why))).draw(t))
            .children(add)
            .children(switch)
            .children(packages)
    }
}

impl Main {
    pub(crate) fn pick_pages_on_card(&mut self, on: bool, cx: &mut Context<Self>) {
        let by = if on { "graphics card" } else { "processor" };
        let said = format!("the next artifact page is drawn on the {by}");
        let shows = |cfg: &mut Config| cfg.ui.pages_on_graphics_card = Some(on);
        self.save_setting(said, shows, move || Config::write_pages_on_graphics_card(on), cx, |_, _| {});
    }

    fn look_at_pages(&mut self, cx: &mut Context<Self>) {
        let look = cx.background_executor().off(look);
        let looking = cx.spawn(async move |this, cx| {
            let found = look.await;
            let _ = this.update(cx, |this, cx| {
                tracing::info!(target: "murdock::ui", "html artifacts: {}. {}", found.opens.says(), found.why);
                this.with_settings(|s| s.pages.found = Some(found));
                crate::frames::notify(cx);
            });
        });
        self.with_settings(|s| s.pages.looking = Some(looking));
    }

    /// On opening the place and on coming back to the window, perhaps from the terminal, until they open inside.
    pub(crate) fn look_at_pages_where_wanted(&mut self, cx: &mut Context<Self>) {
        let waits = self.settings.as_ref().is_some_and(|s| {
            MAY_NEED_SETUP
                && s.section == Section::Artifacts
                && s.pages.found.as_ref().is_none_or(|f| f.opens != Opens::Inside)
        });
        if waits {
            self.look_at_pages(cx);
        }
    }
}
