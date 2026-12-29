use crate::off::Off;
use crate::select;
use gpui::{ClickEvent, Context, Div, SharedString, div, prelude::*, px};

use murdock_core::brand::{Guide, NAME};
use murdock_core::setup::{self, lines::SAID, mine::Mine, plan::Planned};

use super::widgets::{card, pane, pane_header};
use super::{Section, Settings};
use crate::app::Main;
use crate::icon::Icon;
use crate::theme::Theme;
use crate::typo::{Role, Typeset};
use crate::ui::{BUTTON_PAD, Tone, button};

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

    /// Takes what is set up now, and says whether that is news. A plan to clear was made for what stood before.
    pub fn stands(&mut self, now: Option<String>) -> bool {
        let news = self.now != now;
        if news {
            (self.now, self.clearing) = (now, Clearing::No);
        }
        news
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

struct Explained {
    get: String,
    you_do: &'static str,
    changes: String,
    undo: String,
}

/// All the page says of the setup, in one place. `docs/agent-setup.md` says it at length.
fn explained() -> Explained {
    Explained {
        get: format!(
            "Each change your agent finishes in the repositories you picked becomes a pull request you can read here in \
             {NAME}: a title, a description and the code. It goes up as a draft, or stays local until you ask: you \
             choose in the plan."
        ),
        you_do: "Paste the prompt into Claude Code, Codex or another agent, in any folder. It shows you a plan. \
                 Nothing changes until you say yes.",
        changes: format!(
            "Setup adds {SAID} to your agent's own instruction file, and your answers to {NAME}'s \
             settings. It leaves your repositories untouched.\nFrom then on, your agent commits finished work to \
             its own branch without asking, and pushes it as a draft unless you chose Keep it local."
        ),
        undo: format!(
            "Ask your agent to clear {NAME} out. Once it is set up, you can also press Clear at the top of this page."
        ),
    }
}

fn part(t: &Theme, title: &'static str, says: impl Into<SharedString>) -> Div {
    let says: SharedString = says.into();
    let lines = says.lines().map(|l| select::read(l.to_string()).apart()).collect::<Vec<_>>();
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(div().typeset(t, Role::Label).child(select::label(title)))
        .child(div().flex().flex_col().gap_1().typeset(t, Role::SmallMuted).children(lines))
}

fn draw(p: &AgentPrompt, t: &Theme, cx: &mut Context<Main>) -> Div {
    let prompt = div()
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
    let says = explained();
    let docs = Guide::Agents.url();
    let more = button("settings-agent-docs", "Read more")
        .tone(Tone::Accent)
        .tooltip(docs.clone())
        .on_click(move |_: &ClickEvent, _, cx: &mut gpui::App| cx.open_url(&docs));
    div()
        .flex()
        .flex_col()
        .gap_5()
        .children(now(p, t, cx))
        .child(part(t, "What you get", says.get))
        .child(part(t, "What you do", says.you_do).child(div().pt_1().child(card().row(prompt).draw(t))))
        .child(part(t, "What it changes", says.changes))
        .child(part(t, "How to undo it", says.undo))
        .child(div().flex().ml(px(-BUTTON_PAD)).child(more))
}

/// What is set up, and the way to clear it.
fn now(p: &AgentPrompt, t: &Theme, cx: &mut Context<Main>) -> Option<Div> {
    if p.now.is_none() && matches!(p.clearing, Clearing::No) {
        return None;
    }
    let mut out = div().flex().flex_col().gap_2();
    if let Some(now) = &p.now {
        let says = format!("{now} Paste the prompt again to change your choices.");
        out = out.child(div().typeset(t, Role::Small).child(select::read(says).apart()));
    }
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
    Some(out)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_an_agent_set_up_meanwhile_replaces_what_the_page_said() {
        let mut p = AgentPrompt { copied: true, clearing: Clearing::Done(Ok(())), ..Default::default() };
        assert!(!p.stands(None) && matches!(p.clearing, Clearing::Done(_)), "nothing new");
        assert!(p.stands(Some("On.".into())) && p.now.is_some() && p.copied);
        assert!(matches!(p.clearing, Clearing::No), "it is not cleared any more");
    }
}
