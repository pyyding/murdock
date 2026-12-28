use gpui::{Context, Div, ElementId, Hsla, SharedString, div, prelude::*, px, relative};
use murdock_kit::list::{List, Step};

use super::{Section, Settings};
use crate::app::Main;
use crate::settings::widgets::*;
use crate::theme::{Named, Theme, picked};

/// The light ones, then the dark: the order they are listed in and stepped through.
fn listed() -> Vec<&'static Named> {
    let (dark, mut all): (Vec<_>, Vec<_>) = crate::theme::all().partition(|n| n.dark);
    all.extend(dark);
    all
}

/// A theme's row: its picture, the room over and under it, and the line between two.
const ROW_H: f32 = 57.;

/// The theme a key takes the mark to, where this much of the list is seen. None where it is the one picked.
pub(crate) fn beside(step: Step, seen: f32) -> Option<&'static Named> {
    let all = listed();
    let at = all.iter().position(|n| n.id == picked().id);
    let stands = |ix: usize| ix as f32 * ROW_H..(ix + 1) as f32 * ROW_H;
    let list = List { len: all.len(), lands: &|_| true, stands: &stands, seen };
    list.step(at, step).filter(|to| Some(*to) != at).map(|to| all[to])
}

pub(crate) fn row_id(id: &str) -> ElementId {
    SharedString::from(format!("theme-{id}")).into()
}

impl Settings {
    pub(super) fn appearance_pane(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let on = picked().id;
        let mut groups = [card().heading("Light"), card().heading("Dark")];
        for named in listed() {
            let row = pick_row(t, row_id(named.id), named.id == on, named.name)
                .child(preview(named.palette, t.border))
                .child(titled(t, named.name, named.about))
                .when(named.id == on, |r| r.child(tick(t)))
                .on_click(cx.listener(|this, _, _, cx| this.pick_theme(named.id, cx)));
            let group = &mut groups[named.dark as usize];
            *group = std::mem::take(group).row(row);
        }
        let files = crate::theme::user::dir().map(|d| d.display().to_string()).unwrap_or_default();
        pane()
            .child(pane_header(t, Section::Appearance.title(), Section::Appearance.about()))
            .children(groups.map(|g| g.draw(t)))
            .child(note(
                t,
                format!(
                    "The up and down keys try the next one. Your own theme files go in `{files}`: `{} theme new` \
                     writes one, and the window follows it as you change it.",
                    murdock_core::brand::CLI
                ),
            ))
    }
}

// grid: the window drawn small, its list beside a change's code, at a miniature's scale.
fn preview(p: &'static Theme, edge: Hsla) -> Div {
    let code = p.code();
    let bar = |w: f32, c: Hsla| div().h(px(2.)).w(relative(w)).rounded_full().bg(c);
    let entry = |picked: bool| {
        div()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(2.))
            .h(px(11.))
            .px(px(3.))
            .when(picked, |d| d.bg(p.ghost_selected))
            .child(bar(0.9, if picked { p.text } else { p.text_muted }))
            .child(bar(0.5, if picked { p.accent } else { p.text_placeholder }))
    };
    let line = |tint: Option<Hsla>| {
        let line = div().flex().items_center().gap(px(2.)).h(px(7.)).px(px(4.));
        line.when_some(tint, |d, c| d.bg(c))
    };
    let s = &code.syntax;
    div()
        .flex()
        .flex_shrink_0()
        .w(px(84.))
        .h(px(40.))
        .overflow_hidden()
        .rounded_md()
        .border_1()
        .border_color(edge)
        .bg(p.background)
        .child(
            div()
                .flex()
                .flex_col()
                .w(px(28.))
                .pt(px(3.))
                .child(entry(false))
                .child(entry(true))
                .child(entry(false)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .justify_center()
                .bg(code.editor)
                .child(line(None).child(bar(0.3, s.keyword)).child(bar(0.45, s.function)))
                .child(line(Some(code.diff_removed_bg)).child(bar(0.25, s.type_)).child(bar(0.3, s.string)))
                .child(line(Some(code.diff_added_bg)).child(bar(0.25, s.type_)).child(bar(0.55, s.string)))
                .child(line(None).child(bar(0.4, s.comment))),
        )
}
