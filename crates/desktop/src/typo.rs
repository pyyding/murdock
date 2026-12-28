use gpui::{Hsla, Styled, px};

use crate::theme::{FONT_SM, FONT_UI, FONT_XS, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Body,
    BodyMuted,
    Small,
    SmallMuted,
    SmallFaint,
    Meta,
    MetaFaint,
    Heading,
    Label,
    Overline,
}

impl Role {
    pub fn size(self) -> f32 {
        match self {
            Role::Body | Role::BodyMuted => FONT_UI,
            Role::Small | Role::SmallMuted | Role::SmallFaint => FONT_SM,
            Role::Meta | Role::MetaFaint | Role::Overline => FONT_XS,
            Role::Heading => crate::theme::FONT_LG,
            Role::Label => FONT_SM,
        }
    }

    pub fn color(self, t: &Theme) -> Hsla {
        match self {
            Role::Body | Role::Small | Role::Heading | Role::Label => t.text,
            Role::BodyMuted | Role::SmallMuted | Role::Meta | Role::Overline => t.text_muted,
            Role::SmallFaint | Role::MetaFaint => t.text_placeholder,
        }
    }
}

impl Role {
    pub fn weight(self) -> Option<gpui::FontWeight> {
        matches!(self, Role::Heading | Role::Label | Role::Overline).then_some(gpui::FontWeight::MEDIUM)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Meta,
    Small,
    Body,
    List,
    Title,
    Code,
    Prose,
    Page,
}

impl Size {
    pub fn px(self) -> f32 {
        use crate::theme::{FONT_LIST, FONT_MONO, FONT_PAGE, FONT_PROSE};
        match self {
            Size::Meta => FONT_XS,
            Size::Small => FONT_SM,
            Size::Body => FONT_UI,
            Size::List => FONT_LIST,
            Size::Title => crate::theme::FONT_LG,
            Size::Code => FONT_MONO,
            Size::Prose => FONT_PROSE,
            Size::Page => FONT_PAGE,
        }
    }
}

pub trait Typeset: Styled + Sized {
    fn typeset(self, t: &Theme, role: Role) -> Self {
        let el = self.text_size(px(role.size())).text_color(role.color(t));
        match role.weight() {
            Some(w) => el.font_weight(w),
            None => el,
        }
    }

    fn type_size(self, size: Size) -> Self {
        self.type_grown(size, 1.)
    }

    /// In a text a person made larger or smaller: `k` times that size.
    fn type_grown(self, size: Size, k: f32) -> Self {
        self.text_size(px(size.px() * k))
    }
}

impl<E: Styled> Typeset for E {}
