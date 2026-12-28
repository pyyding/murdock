use crate::off::Off;
use crate::select;
use gpui::{ClickEvent, Context, Div, div, prelude::*};

use murdock_core::brand::NAME;
use murdock_core::setup::{self, mine::Mine, plan::Planned};

use super::widgets::{card, pane, pane_header};
use super::{Section, Settings};
use crate::app::Main;
use crate::icon::Icon;
use crate::theme::Theme;
use crate::typo::{Role, Typeset};
use crate::ui::{Tone, button};

#[derive(Debug, Clone, Default)]
pub(crate) struct AgentPrompt {
    pub copied: bool,
    command: String,
    /// Any repository was chosen.
    pub picked: bool,
    now: Option<String>,
    clearing: Clearing,
}

#[derive(Debug, Clone, Default)]
enum Clearing {
    #[default]
    No,
    Shown(Planned),
    Done(Result<(), String>),
}

impl AgentPrompt {
    pub fn read() -> AgentPrompt {
        let now = Mine::read().ok().and_then(|m| m.now());
        AgentPrompt { copied: false, command: setup::command(), picked: false, now, clearing: Clearing::No }
    }

    pub fn command(&self) -> &str {
        &self.command
    }

    pub fn text(&self) -> String {
        setup::prompt(&self.command, self.picked)
    }
}

impl Main {
    fn settings_prompt(&mut self) -> Option<&mut AgentPrompt> {
        self.settings.as_mut().map(|s| &mut s.agent_prompt)
    }

    fn copy_agent_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.settings_prompt() else { return };
        p.copied = true;
        let text = p.text();
        tracing::info!(target: "murdock::ui", "agent prompt copied");
        self.copy_text("the prompt", text, cx);
        crate::frames::notify(cx);
    }

    fn plan_clear(&mut self, cx: &mut Context<Self>) {
        let task = cx.background_executor().off(move || {
            let mine = Mine::read().map_err(|e| format!("{e:#}"))?;
            setup::undo::clear(&mine).map_err(|e| format!("{e:#}"))
        });
        cx.spawn(async move |this, cx| {
            let planned = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = this.settings_prompt() {
                    p.clearing = match planned {
                        Ok(planned) => Clearing::Shown(planned),
                        Err(e) => Clearing::Done(Err(e)),
                    };
                }
                crate::frames::notify(cx);
            });
        })
        .detach();
    }

    fn clear_setup(&mut self, cx: &mut Context<Self>) {
        let Some(Clearing::Shown(planned)) = self.settings_prompt().map(|p| p.clearing.clone()) else {
            return;
        };
        let task = cx.background_executor().off(move || {
            let mine = Mine::read().map_err(|e| format!("{e:#}"))?;
            setup::edits::write(&mine, None, &planned.writes).map_err(|e| format!("{e:#}"))?;
            tracing::info!(target: "murdock::ui", files = planned.writes.len(), "agent setup cleared");
            Ok::<_, String>(AgentPrompt::read())
        });
        cx.spawn(async move |this, cx| {
            let done = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = this.settings_prompt() {
                    match done {
                        Ok(fresh) => {
                            *p = AgentPrompt { clearing: Clearing::Done(Ok(())), picked: p.picked, ..fresh }
                        }
                        Err(e) => p.clearing = Clearing::Done(Err(e)),
                    }
                }
                crate::frames::notify(cx);
            });
        })
        .detach();
    }

    fn leave_clear(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.settings_prompt() {
            p.clearing = Clearing::No;
        }
        crate::frames::notify(cx);
    }
}

impl Settings {
    pub(super) fn agents_pane(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let s = Section::Agents;
        pane().child(pane_header(t, s.title(), s.about())).child(draw(&self.agent_prompt, t, cx))
    }
}

fn draw(p: &AgentPrompt, t: &Theme, cx: &mut Context<Main>) -> Div {
    let sentence = div()
        .flex()
        .items_end()
        .gap_3()
        .p_3()
        .child(div().flex_1().min_w_0().typeset(t, Role::Body).child(select::read(p.text())))
        .child(
            button("settings-agent-copy", "Copy prompt")
                .small()
                .primary()
                .icon(if p.copied { Icon::Check } else { Icon::Copy })
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.copy_agent_prompt(cx))),
        );
    let under = match &p.now {
        Some(now) => format!("{now} Paste the prompt again to change your choices."),
        None => {
            "Paste this into Claude Code, Codex or another agent in any folder. Your agent will show you \
                 a plan first. You can ask it to clear your setup at any time."
                .into()
        }
    };
    let mut out = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(card().heading("Set up your coding agent").row(sentence).draw(t))
        .child(div().typeset(t, Role::SmallMuted).child(select::read(under).apart()));
    match &p.clearing {
        Clearing::No if p.now.is_some() => {
            out = out.child(
                div().flex().items_center().gap_3().child(
                    button("settings-agent-clear", "Clear…")
                        .small()
                        .outlined()
                        .tooltip("See which files and settings will change")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.plan_clear(cx))),
                ),
            );
        }
        Clearing::No => {}
        Clearing::Shown(planned) => out = out.child(shown(planned, t, cx)),
        Clearing::Done(Ok(())) => {
            out = out.child(div().typeset(t, Role::SmallMuted).child(select::read(format!(
                "Your {NAME} setup is cleared. Shared settings stay in each repository."
            ))));
        }
        Clearing::Done(Err(e)) => {
            out = out.child(
                div()
                    .typeset(t, Role::Small)
                    .text_color(Tone::Danger.color(t))
                    .child(select::read(e.clone())),
            );
        }
    }
    out
}

fn shown(planned: &Planned, t: &Theme, cx: &mut Context<Main>) -> Div {
    let text = match planned.writes.is_empty() {
        true => format!("Nothing to clear: {NAME} is not set up for you."),
        false => planned.says.iter().map(|l| l.trim_end()).collect::<Vec<_>>().join("\n"),
    };
    let plan = div()
        .p_3()
        .font_family(crate::theme::mono())
        .typeset(t, Role::Small)
        .whitespace_normal()
        .children(text.lines().map(|l| div().min_h(gpui::px(16.)).child(select::read(l.to_string())))); // grid: one line
    let mut buttons = div().flex().justify_end().gap_2().p_3().child(
        button("settings-agent-clear-cancel", "Cancel")
            .small()
            .outlined()
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.leave_clear(cx))),
    );
    if !planned.writes.is_empty() {
        buttons = buttons.child(
            button("settings-agent-clear-yes", "Clear setup")
                .small()
                .primary()
                .tone(Tone::Danger)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.clear_setup(cx))),
        );
    }
    card().heading("Clear your agent setup?").row(plan).row(buttons).draw(t)
}
