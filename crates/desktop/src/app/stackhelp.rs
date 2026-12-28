use gpui::{App, ClickEvent, Context, Div, div, prelude::*, px};
use murdock_core::{brand::Guide, forge::ProviderKind};

use crate::{
    hover::Hover,
    icon::{self, Icon},
    select,
    theme::Theme,
    typo::{Role, Typeset},
    ui::{Tone, button, hover_card},
};

pub(super) fn guide(host: ProviderKind) -> impl IntoElement {
    let url = Guide::Stacks(host).url();
    button("stack-guide", format!("Stacks on {}", host.label()))
        .small()
        .tone(Tone::Accent)
        .icon(Icon::External)
        .tooltip(url.clone())
        .on_click(move |_: &ClickEvent, _, cx: &mut gpui::App| cx.open_url(&url))
}

pub(super) fn offer(host: ProviderKind, shown: &Hover, t: &Theme, cx: &App) -> Div {
    let pins = shown.clone();
    let trigger = div()
        .id("stack-help")
        .flex()
        .items_center()
        .gap_1()
        .cursor_pointer()
        .typeset(t, Role::SmallMuted)
        .hover(|d| d.text_color(t.text))
        // pressed: it opens the card.
        .child("Land the stack in one go")
        .child(icon::draw(Icon::Info, t.text_muted).size(px(icon::SIZE_SM)))
        .on_click(move |_: &ClickEvent, _, cx| pins.pin(0, cx));
    let row = div().flex_1().min_w_0().child(shown.owner(0, trigger));
    if shown.drawn(cx).is_none() {
        return row;
    }
    let text = match host {
        ProviderKind::GitHub => {
            "GitHub merges the pull request you choose and those below it together. Stop can’t cancel the group once sent."
        }
        ProviderKind::GitLab => {
            "GitLab merges one merge request at a time, bottom first. It stops at the first one that’s blocked. Anything already merged stays merged."
        }
        ProviderKind::Bitbucket => {
            "Bitbucket merges one pull request at a time, bottom first. It stops at the first one that’s blocked. Anything already merged stays merged."
        }
        ProviderKind::Local => return row,
    };
    // grid: room for three lines beside the stack.
    let card = div()
        .w(px(312.))
        .p_3()
        .flex()
        .flex_col()
        .items_start()
        .gap_2()
        .child(div().w_full().typeset(t, Role::Small).child(select::read(text)))
        .child(guide(host));
    let card = select::page(select::column::card("stack-help"), card);
    row.child(hover_card(t, shown, None, "stack-help-card", card))
}

impl super::Main {
    fn offered_guide(&self) -> Option<Guide> {
        let repo = self.reading.detail_repo()?;
        let branch = self.reading.detail.as_ref()?.ready()?.branch()?;
        (self.offers_stack_merges(repo) && self.chain_shown(repo, branch).len() > 1)
            .then(|| Guide::Stacks(self.repos[repo].session.forge.kind()))
    }

    pub(super) fn toggle_stack_help(
        &mut self,
        _: &crate::StackHelp,
        _: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.reading.stack_help.is_pinned() {
            self.reading.stack_help.shut(cx);
        } else if self.top_layer().is_none() && self.offered_guide().is_some() {
            self.uncover_page(cx);
            // Right of the text it is in sight already.
            self.reading.nav.to_list.set(!self.reading.stand().beside);
            self.reading.stack_help.pin(0, cx);
        }
        crate::frames::notify(cx);
    }

    pub(super) fn open_stack_guide(&mut self, cx: &mut Context<Self>) -> bool {
        if self.top_layer().is_some() || !self.reading.stack_help.is_pinned() {
            return false;
        }
        self.reading.stack_help.shut(cx);
        crate::frames::notify(cx);
        if let Some(guide) = self.offered_guide() {
            cx.open_url(&guide.url());
        }
        true
    }
}
