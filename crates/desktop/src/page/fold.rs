//! A text shown as far as a fold, with the way to the rest under it. What is hidden is measured, never guessed:
//! the text is laid out before the page is, so the first frame already has the way or does without.

use crate::ui;
use gpui::prelude::*;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Div, Element, ElementId, GlobalElementId, Hsla,
    InspectorElementId, LayoutId, Pixels, Style, Window, div, point, px, relative, size,
};

/// `text`, which is `wide` and stands on `paper`, down to `fold`: its last line fades there and `more` is under
/// it. One that would hide no more than `more` takes itself is shown whole, without either.
pub(super) fn folded(
    text: Div,
    more: impl IntoElement,
    wide: Pixels,
    fold: Pixels,
    paper: Hsla,
    line: Pixels,
) -> Folded {
    let fades = ui::fade(paper, line).debug_selector(|| "message-fades".into());
    Folded {
        text: text.w(wide).into_any_element(),
        fades: div().relative().size_full().child(fades).into_any_element(),
        more: more.into_any_element(),
        wide,
        fold,
    }
}

pub(super) struct Folded {
    text: AnyElement,
    fades: AnyElement,
    more: AnyElement,
    wide: Pixels,
    fold: Pixels,
}

impl Folded {
    fn shown(&self, at: Bounds<Pixels>) -> Option<ContentMask<Pixels>> {
        Some(ContentMask { bounds: Bounds::new(at.origin, size(at.size.width, self.fold)) })
    }
}

impl Element for Folded {
    /// Whether some of the text is hidden.
    type RequestLayoutState = bool;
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
    ) -> (LayoutId, bool) {
        let room = size(AvailableSpace::Definite(self.wide), AvailableSpace::MaxContent);
        let whole = self.text.layout_as_root(room, window, cx).height;
        let least = self.fold + self.more.layout_as_root(room, window, cx).height;
        // A pixel is what the rounding of its lines can come to.
        let cut = whole > least + px(1.);
        let mut style = Style { flex_shrink: 0., ..Default::default() };
        style.size = size(relative(1.).into(), if cut { least } else { whole }.into());
        (window.request_layout(style, None, cx), cut)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        at: Bounds<Pixels>,
        cut: &mut bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !*cut {
            self.text.prepaint_at(at.origin, window, cx);
            return;
        }
        window.with_content_mask(self.shown(at), |window| {
            self.text.prepaint_at(at.origin, window, cx);
            let shown = size(at.size.width, self.fold);
            self.fades.prepaint_as_root(at.origin, shown.into(), window, cx);
        });
        self.more.prepaint_at(at.origin + point(px(0.), self.fold), window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        at: Bounds<Pixels>,
        cut: &mut bool,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if !*cut {
            return self.text.paint(window, cx);
        }
        window.with_content_mask(self.shown(at), |window| {
            self.text.paint(window, cx);
            self.fades.paint(window, cx);
        });
        self.more.paint(window, cx);
    }
}
