use gpui::{Context, Div, prelude::*};

use super::{Section, Settings};
use crate::app::Main;
use crate::reports::Crashes;
use crate::settings::widgets::*;
use crate::theme::*;
use crate::ui::button;
use murdock_core::brand::NAME;

impl Settings {
    pub(super) fn feedback_pane(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let s = Section::Feedback;
        let head = pane().child(pane_header(t, s.title(), s.about()));
        if crate::reports::channel().is_none() {
            return head.child(note(t, "This build was given nowhere to send it."));
        }
        let write = card().row(
            row(t, "feedback-write", false)
                .child(titled(
                    t,
                    "Send feedback",
                    format!("What went wrong, or what {NAME} should do better"),
                ))
                .child(
                    button("feedback-open", "Write…")
                        .outlined()
                        .on_click(cx.listener(|this, _, window, cx| this.open_feedback(window, cx))),
                ),
        );
        let mut crashes = card().heading("When it crashes");
        for pick in Crashes::ALL {
            let on = crate::reports::crashes() == pick;
            let (name, about) = match pick {
                Crashes::Ask => {
                    ("Ask", "The next start shows the whole report, and sends it only if you say so")
                }
                Crashes::Always => ("Always send", "The next start sends it without asking"),
                Crashes::Never => ("Never", "No report is written"),
            };
            crashes = crashes.row(
                pick_row(t, pick.word(), on, name)
                    .child(titled(t, name, about))
                    .when(on, |r| r.child(tick(t)))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_crash_reports(pick, cx))),
            );
        }
        head.child(write.draw(t)).child(crashes.draw(t)).child(note(
            t,
            "A crash report has the version, the system and where in the code it stopped. Your name, your \
             accounts, tokens, paths, addresses and the names of your repositories are taken out before it \
             is written to this disk.",
        ))
    }
}
