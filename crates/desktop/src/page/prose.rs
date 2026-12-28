use super::{
    data::{PageData, PageHandlers},
    fold::folded,
    layout::PROSE_W,
    model::PageModel,
};
use crate::rule::{Along, Parts, Ruled as _, Side};
use crate::select::{Place, Within, column, ground, part, written};
use crate::theme::*;
use crate::typo::{Size, Typeset};
use crate::{
    app::StepAction,
    inline::Prose,
    ui::{Tone, meta, pill},
};
use gpui::prelude::*;
use gpui::{Div, FontWeight, div, px};

pub(super) fn head(t: &Theme, m: &PageModel, d: &PageData, h: &PageHandlers) -> Div {
    let within = Within { column: column::COMMIT, sel: d.sel.as_ref(), on: &h.text };
    let title = (Place::new(part::TITLE, 0, 0), m.title.text.clone().into());
    let mut body = div().flex().flex_col().gap_3().pt_11().pb_1();
    // As high with a mark as without one.
    let (new, unpushed) = d.marks;
    let eyebrow = div().flex().items_center().gap_2().h(px(MARK_H));
    let eyebrow = eyebrow
        .child(meta(t, crate::select::read(m.eyebrow.clone())))
        .when(new, |e| e.child(pill("new", Tone::Accent)))
        .when(unpushed, |e| e.child(pill("not pushed", Tone::Warning)));
    body = body.child(eyebrow).child(
        written(t, within, title, &m.title)
            .type_size(Size::Page)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.text),
    );
    if !m.body.is_empty() {
        body = body.child(commit_body(t, m, d, h));
    }
    super::data::column(PROSE_W, ground(body, column::COMMIT, &h.text))
}

const MARK_H: f32 = 20.;
pub(super) const BODY_LINES: usize = 6;

fn commit_body(t: &Theme, m: &PageModel, d: &PageData, h: &PageHandlers) -> Div {
    use crate::markdown::{Block, said};
    let within = Within { column: column::COMMIT, sel: d.sel.as_ref(), on: &h.text };
    let mut col = div().flex().flex_col().gap_1().type_size(Size::Prose).line_height(px(PROSE_LINE));
    for (n, b) in m.body.iter().enumerate() {
        let said = said(&m.body, n).unwrap_or_default();
        let written = |p: &Prose| written(t, within, (Place::new(part::BODY, n, 0), said.clone()), p);
        col = col.child(match b {
            Block::Heading { text, .. } => written(text).font_weight(FontWeight::SEMIBOLD).text_color(t.text),
            Block::Paragraph(text) => written(text).text_color(t.text_muted),
            Block::Quote(text) => {
                written(text).pl_3().rule(Side::Left, Parts::Quote, t.border).text_color(t.text_muted)
            }
            Block::Code(text) | Block::Diagram(text) | Block::Table { source: text, .. } => {
                written(text).font_family(mono()).type_size(Size::Code).text_color(t.text_muted)
            }
            Block::Rule => crate::rule::line(Along::Across, Parts::Authored).my_1().bg(t.border),
            Block::Picture { fallback, .. } => written(fallback).text_color(t.text_muted),
            Block::Item { under, marker, text, .. } => div()
                .flex()
                .items_start()
                .children(under.iter().map(|digits| crate::ui::list_slot(*digits, 18., 4.)))
                .child(crate::ui::list_mark(t, marker.says(), marker.digits(), 18., 4.))
                .child(written(text).flex_1().min_w_0().text_color(t.text_muted)),
        });
    }
    if d.body_open {
        return col;
    }
    let go = h.step.clone();
    let col = col.debug_selector(|| "commit-message".into());
    let more = div()
        .id("commit-more")
        .debug_selector(|| "commit-more".into())
        .pt_1()
        .type_size(Size::Small)
        .text_color(t.text_accent)
        .cursor_pointer()
        .child("more");
    let more = crate::ui::control(t, more)
        .named(gpui::Role::Button, Some("The whole message".into()))
        .on_click(move |_, window, cx| go(&StepAction::MoreBody, window, cx));
    let fold = px(PROSE_LINE * BODY_LINES as f32);
    div().child(folded(col, more, px(d.prose_w), fold, d.paper, px(PROSE_LINE)))
}
