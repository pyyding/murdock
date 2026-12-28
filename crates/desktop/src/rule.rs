//! The lines a page draws. Space parts a page's sections; a line is drawn only for one of the
//! reasons in [`Parts`], and says which. The design ratchet keeps raw one-sided borders and thin
//! fills out of page files, so every line on a page comes from here.

use gpui::{Div, Hsla, Styled, div, px};

/// Why a line is drawn. The list is closed: a line for any other reason is space instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parts {
    /// A bar (a tab strip, a pane's head, a banner) from the content under it.
    Bar,
    /// One pane from the one beside it: the file tree from the code, a tab from its neighbour.
    Panes,
    /// Items inside one card: one comment from the next, a table's rows.
    InCard,
    /// A description's own `---`, where its author drew it.
    Authored,
    /// A quotation's bar, as its author wrote it.
    Quote,
    /// A stack's spine, from one branch to the next.
    Spine,
    /// A dotted underline: the words open more on hover.
    Opens,
    /// Which one is chosen: a tab's accent underline.
    Chosen,
    /// Where a dragged thing would land.
    DropHere,
    /// A handle to drag, lit under the pointer.
    Handle,
    /// A coloured edge or track that marks a state, or how far something has come.
    Marks,
}

impl Parts {
    /// A hairline parts two surfaces; a line that marks or is held is two pixels.
    fn px(self) -> f32 {
        match self {
            Parts::Quote | Parts::Chosen | Parts::DropHere | Parts::Handle | Parts::Marks => 2.,
            _ => 1.,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Side {
    Top,
    Bottom,
    Left,
}

/// One side of an element drawn as a line, for one of the [`Parts`] reasons.
pub trait Ruled: Styled + Sized {
    fn rule(self, side: Side, why: Parts, color: Hsla) -> Self {
        let w = px(why.px());
        let ruled = match side {
            Side::Top => self.border_t(w),
            Side::Bottom => self.border_b(w),
            Side::Left => self.border_l(w),
        };
        ruled.border_color(color)
    }
}

impl<T: Styled> Ruled for T {}

/// Which way a line drawn as its own element runs.
#[derive(Clone, Copy, Debug)]
pub enum Along {
    /// Left to right: as thick as the reason says, as wide as it is given.
    Across,
    /// Top to bottom.
    Down,
}

/// A line as its own element, as thick as its reason says; give it its length and colour.
pub fn line(along: Along, why: Parts) -> Div {
    let w = px(why.px());
    match along {
        Along::Across => div().h(w).flex_shrink_0(),
        Along::Down => div().w(w).flex_shrink_0(),
    }
}
