use gpui::{Context, Div, div, prelude::*};

use murdock_core::config::Config;

use super::package::Package;
use super::{Section, Settings};
use crate::app::Main;
use crate::settings::widgets::*;
use crate::theme::*;

pub(super) const T3_CODE: Package = Package {
    name: "T3 Code",
    what: "A free, open-source app that runs coding agents such as Claude Code and Codex. Each job is a conversation of its own, called a thread.",
    why: "With it, the agent that wrote a change can be handed what needs fixing in it.",
    home: "https://t3.codes",
};

pub(super) const SWITCH: &str = "t3-enabled";
pub(super) const USE: &str = "Use T3 Code";
pub(super) const USE_ABOUT: &str =
    "Show the thread that built a change, and hand it work. Off, no thread is shown";

impl Settings {
    pub(super) fn t3_pane(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let on = self.t3.enabled;
        let switch = switch_row(t, SWITCH, on, USE, USE_ABOUT)
            .on_click(cx.listener(move |this, _, _, cx| this.pick_t3(!on, cx)));
        let elsewhere = card()
            .heading("With it")
            .row(row(t, "t3-comment", false).child(div().flex_1().min_w_0().child(titled(
                t,
                "Send to thread",
                "On a teammate's comment: the thread that built the change checks whether it is right and tells you; it changes nothing before you say yes",
            ))))
            .row(row(t, "t3-build", false).child(div().flex_1().min_w_0().child(titled(
                t,
                "Fix in T3",
                "On a failed build: the thread that built the change finds why, fixes it and commits; nothing is pushed",
            ))))
            .row(row(t, "t3-open", false).child(div().flex_1().min_w_0().child(titled(
                t,
                "Open in T3 Code",
                "On the page of a pull request, and in the menu of its row in the list: opens the thread that built the change",
            ))))
            .row(row(t, "t3-resolve", false).child(div().flex_1().min_w_0().child(titled(
                t,
                "Resolve in T3",
                "On a pull request that conflicts: the thread that built the branch brings it up to date, resolves the conflict and runs the checks; nothing is pushed",
            ))));
        let s = Section::T3;
        pane()
            .child(pane_header(t, s.title(), s.about()))
            .child(card().row(row(t, "t3-what", false).child(T3_CODE.line(t))).draw(t))
            .child(card().row(switch).draw(t))
            .child(elsewhere.draw(t))
            .child(note(t, "Saved as `[t3]` in config.toml."))
    }
}

impl Main {
    fn pick_t3(&mut self, on: bool, cx: &mut Context<Self>) {
        let said = format!("T3 Code {}", if on { "on" } else { "off" });
        let shows = |cfg: &mut Config| cfg.t3.enabled = on;
        self.save_setting(said, shows, move || Config::write_t3(on), cx, |this, cx| this.load_t3(cx));
    }
}
