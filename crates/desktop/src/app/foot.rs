//! The foot of home: a line where the colours of a language could not be fetched, and one about the coding agent, until
//! it is set up or the line is closed, which is for good.

use super::home::PANE_PAD;
use super::{Main, OrGone};
use crate::icon::{self, Icon};
use crate::off::Off;
use crate::select;
use crate::theme::Theme;
use crate::typo::{Role, Typeset};
use crate::ui::{BUTTON_PAD, Button, Tone, button};
use gpui::prelude::*;
use gpui::{ClickEvent, Context, Div, SharedString, div, px};
use murdock_core::intel::ready::{Pace, State, written};
use murdock_core::setup::{self, mine::Mine};
use murdock_core::text;

/// How many languages are named, the rest counted.
const NAMED: usize = 3;
const LINE_H: f32 = 28.;
/// As a row's repository, so that the words of both start in one place.
const MARK: f32 = 18.;

impl super::languages::Languages {
    /// What is said while the colours of some languages could not be fetched, and whether that is for want of a network.
    pub(super) fn says(&self) -> Option<(String, bool)> {
        let ready = &self.ready;
        let missing = ready.languages.iter().filter(|l| ready.waits_for(&l.name));
        let missing =
            missing.filter(|l| matches!(l.state, State::Failed { .. }) || self.failed.contains(&l.name));
        let missing: Vec<_> = missing.collect();
        let offline = missing.iter().any(|l| matches!(l.state, State::Failed { offline: true, .. }));
        let names: Vec<String> = missing.iter().map(|l| written(&l.name)).collect();
        let whose = match names.len() {
            0 => return None,
            1 => "its",
            _ => "their",
        };
        let names = text::some(&names, NAMED);
        Some(match offline {
            true => (
                format!(
                    "You are offline, so the colours for {names} are not here yet. They come by themselves once you \
                     are back."
                ),
                true,
            ),
            false => (
                format!("The colours for {names} could not be fetched, so {whose} files are plain for now."),
                false,
            ),
        })
    }
}

impl Main {
    /// Whether an agent is set up already, read off the window's thread.
    pub(super) fn read_agent_line(&mut self, cx: &mut Context<Self>) {
        let wanted = cx.background_executor().off(|| {
            !crate::window_state::agent_line_closed() && Mine::read().is_ok_and(|mine| mine.now().is_none())
        });
        cx.spawn(async move |this, cx| {
            let wanted = wanted.await;
            this.update(cx, |this, cx| {
                if this.home.agent_line != wanted {
                    this.home.agent_line = wanted;
                    crate::frames::notify(cx);
                }
            })
            .or_gone();
        })
        .detach();
    }

    fn close_agent_line(&mut self, cx: &mut Context<Self>) {
        self.home.agent_line = false;
        crate::window_state::close_agent_line();
        crate::frames::notify(cx);
    }

    pub(super) fn home_foot(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        if self.repos.is_empty() {
            return None;
        }
        let colours = self.languages.says().map(|(says, offline)| {
            let icon = if offline { Icon::RemoteChanged } else { Icon::Conflict };
            let again = (!offline).then(|| {
                button("colours-again", "Try again").loading(self.languages.busy()).on_click(
                    cx.listener(|this, _: &ClickEvent, _, cx| this.catch_up_languages(Pace::Now, cx)),
                )
            });
            line(t, icon, t.warning, says, again)
        });
        let agent = self.home.agent_line.then(|| {
            let says = "Set up your coding agent, so you can read what it made before you push.";
            let copy = button("agent-copy", "Copy prompt").tone(Tone::Accent).on_click(cx.listener(
                |this, _: &ClickEvent, _, cx| {
                    let picked = !this.repos.is_empty();
                    this.copy_text("the prompt", setup::prompt(&setup::command(), picked), cx);
                },
            ));
            let close = button("agent-close", "")
                .icon(Icon::Close)
                .tooltip("Close. The prompt stays in Settings, under Agents")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_agent_line(cx)));
            line(t, Icon::Terminal, t.text_muted, says, Some(copy)).child(div().flex_1()).child(flush(close))
        });
        let lines: Vec<Div> = colours.into_iter().chain(agent).collect();
        (!lines.is_empty()).then(|| div().flex_none().flex().flex_col().pt_2().pb_3().children(lines))
    }
}

fn line(t: &Theme, icon: Icon, ink: gpui::Hsla, says: impl Into<SharedString>, way: Option<Button>) -> Div {
    let mark = div().flex_none().w(px(MARK)).flex().justify_center();
    div()
        .flex()
        .items_center()
        .gap_2()
        .min_h(px(LINE_H))
        .px(px(PANE_PAD))
        .typeset(t, Role::SmallMuted)
        .child(mark.child(icon::draw(icon, ink).size(px(icon::SIZE))))
        .child(div().min_w_0().child(select::read(says)))
        .children(way.map(|way| div().ml_1().child(flush(way))))
}

/// Its words stand where the lines around it begin and end, and its ground reaches past them.
pub(super) fn flush(button: Button) -> Div {
    div().flex_none().mx(px(-BUTTON_PAD)).child(button)
}
