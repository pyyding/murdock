use gpui::{Context, Div, prelude::*};

use super::{Section, Settings};
use crate::app::Main;
use crate::settings::widgets::*;
use crate::theme::*;
use crate::ui::button;
use murdock_core::brand::NAME;
use murdock_core::reports::issue::Of;

impl Settings {
    pub(super) fn feedback_pane(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let s = Section::Feedback;
        let head = pane().child(pane_header(t, s.title(), s.about()));
        if crate::reports::issues().is_none() {
            return head.child(note(t, "This build was given no repository to open an issue at."));
        }
        let mut write = card();
        for (of, id, press, about) in [
            (
                Of::Problem,
                "feedback-problem",
                "Report on GitHub",
                "What went wrong, and what you expected".to_string(),
            ),
            (Of::Idea, "feedback-idea", "Suggest on GitHub", format!("What {NAME} should do, or do better")),
        ] {
            write = write.row(
                row(t, id, false).child(titled(t, of.says(), about)).child(
                    button((id, 0usize), press)
                        .outlined()
                        .on_click(cx.listener(move |this, _, _, cx| this.open_issue(of, cx))),
                ),
            );
        }
        let mut crashes = card().heading("When it crashes");
        for (asks, id, name, about) in [
            (
                true,
                "ask",
                "Ask",
                "The next start shows the whole report and asks whether to open an issue with it",
            ),
            (false, "never", "Never", "No report is written"),
        ] {
            let on = crate::reports::asks() == asks;
            crashes = crashes.row(
                pick_row(t, id, on, name)
                    .child(titled(t, name, about))
                    .when(on, |r| r.child(tick(t)))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_crash_reports(asks, cx))),
            );
        }
        head.child(write.draw(t)).child(crashes.draw(t)).child(note(
            t,
            "An issue is public, and nothing is posted before you press Submit on GitHub. A crash report has \
             the version, the system and where in the code it stopped. Your name, your accounts, tokens, \
             paths, addresses and the names of your repositories are taken out before it is written to this disk.",
        ))
    }
}
