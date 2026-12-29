use super::{
    data::{PageData, PageHandlers},
    layout::{IDE_GAP, PAD, head_w},
    model::PageModel,
};
use crate::rule::{Along, Parts, Ruled as _, Side};
use crate::select::{Place, Within, column, ground, part, written};
use crate::theme::*;
use crate::typo::{Size, Typeset};
use crate::{
    inline::Prose,
    ui::{Tone, meta, pill},
};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Div, Element, ElementId, FontWeight, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Style, Window, div, px, relative, size,
};
use std::{cell::Cell, rc::Rc};

pub(super) fn head(t: &Theme, m: &PageModel, d: &PageData, h: &PageHandlers) -> AnyElement {
    let within = Within { column: column::COMMIT, sel: d.sel.as_ref(), on: &h.text };
    let title = (Place::new(part::TITLE, 0, 0), m.title.text.clone().into());
    let mut body = div().flex().flex_col().gap_3().pt_4();
    // As high with a mark as without one.
    let (new, unpushed) = d.marks;
    let eyebrow = div().flex().items_center().gap_2().h(px(MARK_H));
    let eyebrow = eyebrow
        .child(meta(t, crate::select::read(m.eyebrow.clone())))
        .when(new, |e| e.child(pill("new", Tone::Accent)))
        .when(unpushed, |e| e.child(pill("not pushed", Tone::Warning)));
    let title = written(t, within, title, &m.title)
        .type_size(Size::Page)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.text);
    body = body.child(div().child(eyebrow).child(title));
    if !m.body.is_empty() && m.beside(d.page_w).is_none() {
        body = body.child(commit_body(t, m, d, h));
    }
    let wide = head_w(d.page_w);
    let body = ground(body, column::COMMIT, &h.text).w(px(wide)).into_any_element();
    let said = Said { body, wide: px(wide), high: d.head_h.clone() };
    super::data::column(wide, div().child(said)).into_any_element()
}

/// A commit's message as a column `wide`, right of the editor and as high, that scrolls by itself. It runs on under
/// the editor's foot to the end of the page.
pub(super) fn beside(t: &Theme, d: &PageData, h: &PageHandlers, wide: f32) -> impl IntoElement {
    let text = ground(div(), column::COMMIT, &h.text).w(px(wide)).min_h_full();
    crate::scroll::y(div().id("message"))
        .track(&d.message)
        .debug_selector(|| "message-column".into())
        .flex_none()
        .w(px(wide + 2. * PAD))
        .px(px(PAD))
        .mb(px(-IDE_GAP))
        .pb(px(IDE_GAP))
        .child(text.child(commit_body(t, &d.model, d, h)))
}

const MARK_H: f32 = 20.;

fn commit_body(t: &Theme, m: &PageModel, d: &PageData, h: &PageHandlers) -> Div {
    use crate::markdown::{Block, said};
    let within = Within { column: column::COMMIT, sel: d.sel.as_ref(), on: &h.text };
    let mut col = div().flex().flex_col().gap_1().type_size(Size::Prose).line_height(px(PROSE_LINE));
    for (n, b) in m.body.iter().enumerate() {
        let said = said(&m.body, n).unwrap_or_default();
        let written = |p: &Prose| written(t, within, (Place::new(part::BODY, n, 0), said.clone()), p);
        col = col.child(match b {
            Block::Heading { text, .. } => {
                written(text).when(n > 0, |d| d.mt_2()).font_weight(FontWeight::SEMIBOLD).text_color(t.text)
            }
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
    col.debug_selector(|| "commit-message".into())
}

/// A text that says how high it is as it is laid out, which is before what stands under it is.
struct Said {
    body: AnyElement,
    wide: Pixels,
    high: Rc<Cell<Pixels>>,
}

impl Element for Said {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let room = size(AvailableSpace::Definite(self.wide), AvailableSpace::MaxContent);
        let high = self.body.layout_as_root(room, window, cx).height;
        self.high.set(high);
        let size = size(relative(1.).into(), high.into());
        (window.request_layout(Style { flex_shrink: 0., size, ..Default::default() }, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        at: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.body.prepaint_at(at.origin, window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.body.paint(window, cx);
    }
}
