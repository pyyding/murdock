use gpui::{Context, Div, SharedString, prelude::*};

use murdock_core::config::Config;

use super::Settings;
use crate::app::Main;
use crate::settings::widgets::*;
use crate::theme::*;

pub(super) const SUGGESTIONS: [(&str, &str, &str); 3] = [
    (
        "branches",
        "Show branches",
        "Branches without a pull request are in the list. Off, they are only in the Branches view, and none is offered a pull request",
    ),
    (
        "pull_requests",
        "Create a pull request",
        "A branch with fresh commits and no pull request is offered one, with its destination",
    ),
    (
        "remove_worktrees",
        "Remove a merged worktree",
        "A merged branch still checked out in a worktree is offered its removal, with the branch",
    ),
];

impl Settings {
    pub(super) fn suggestions_pane(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let now = crate::app::Suggests::now();
        let mut list = card();
        for (key, name, about) in SUGGESTIONS {
            let on = match key {
                "branches" => now.branches,
                "pull_requests" => now.prs,
                _ => now.worktrees,
            };
            list = list.row(
                switch_row(t, suggestion_id(key), on, name, about)
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_suggestion(key, !on, cx))),
            );
        }
        let s = super::Section::Suggestions;
        pane()
            .child(pane_header(t, s.title(), s.about()))
            .child(list.draw(t))
            .child(note(t, "Saved as `[ui.suggestions]`. Off, a suggestion is gone rather than greyed."))
    }
}

pub(super) fn suggestion_id(key: &str) -> SharedString {
    format!("suggestion-{key}").into()
}

impl Main {
    pub(crate) fn pick_suggestion(&mut self, key: &'static str, on: bool, cx: &mut Context<Self>) {
        let said = format!("suggestion {}", if on { "on" } else { "off" });
        let shows = |cfg: &mut Config| cfg.ui.suggestions.set(key, on);
        let write = move || Config::write_suggestion(key, on);
        self.save_setting(said, shows, write, cx, |this, _| this.rebuild_list());
        self.rebuild_list();
    }
}
