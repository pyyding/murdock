//! How the pull request list's rows stand on the page, and what is read on them: worked out from a theme's
//! own roles, so every theme, a person's own too, has a hovered row that shows.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Hsla, Rgba};

use super::Theme;
use super::contrast::{WCAG_AA, over, ratio, readable_on, tinted_until};

/// The least a theme's fainter line has to show on the page, or its stronger one is taken.
const LINE_SEEN: f32 = 1.2;
/// The least the marked row stands out, in a theme whose own hover can hardly be seen.
const MARK_SEEN: f32 = 1.1;
/// WCAG's 4.5, and a little for what a display rounds to.
const INK_FLOOR: f32 = 4.6;

pub struct ListPane {
    /// Under the tabs, and down the sections of Settings: half the strength of a theme's own line, found
    /// when looked for.
    pub line: Hsla,
    pub rest: Lying,
    /// Under the pointer: half of what the marked row has, so the two are told apart.
    pub hover: Lying,
    /// The row somebody came back from, or the list starts on.
    pub marked: Lying,
    /// What the tick of who approved and the mark of who asks for changes stand on, in white.
    pub approved: Hsla,
    pub objects: Hsla,
}

/// What a row lies on, and the theme with every ink still read there.
pub struct Lying {
    pub fill: Hsla,
    pub inks: Theme,
}

impl Lying {
    fn on(t: &Theme, fill: Rgba) -> Lying {
        let ink = |fg| readable_on(fg, fill, INK_FLOOR);
        let inks = Theme {
            text: ink(t.text),
            text_muted: ink(t.text_muted),
            text_placeholder: ink(t.text_placeholder),
            text_accent: ink(t.text_accent),
            warning: ink(t.warning),
            info: ink(t.info),
            error: ink(t.error),
            success: ink(t.success),
            purple: ink(t.purple),
            ..*t
        };
        Lying { fill: fill.into(), inks }
    }
}

impl ListPane {
    pub fn of(t: &Theme) -> Rc<ListPane> {
        thread_local!(static KEPT: RefCell<Option<(Asked, Rc<ListPane>)>> = const { RefCell::new(None) });
        let asked = asked(t);
        KEPT.with_borrow_mut(|kept| match kept {
            Some((of, pane)) if *of == asked => pane.clone(),
            _ => {
                let pane = Rc::new(ListPane::work_out(t));
                *kept = Some((asked, pane.clone()));
                pane
            }
        })
    }

    fn work_out(t: &Theme) -> ListPane {
        let page = Rgba::from(t.background);
        let strength = |line| ratio(over(line, page), page);
        let whole = if strength(t.border_variant) >= LINE_SEEN { t.border_variant } else { t.border };
        let half = 1. + (strength(whole) - 1.) / 2.;
        let line = tinted_until(whole, page, |c| ratio(c, page) >= half);

        let seen = strength(t.ghost_hover).max(MARK_SEEN);
        let lit = |least: f32| tinted_until(t.text, page, |c| ratio(c, page) >= least);

        ListPane {
            line: line.into(),
            rest: Lying::on(t, page),
            hover: Lying::on(t, lit(1. + (seen - 1.) / 2.)),
            marked: Lying::on(t, lit(seen)),
            approved: under_white(t.success),
            objects: under_white(t.error),
        }
    }
}

/// The colour, dark enough that white reads on it. Mixed with black: less lightness alone turns a soft
/// red into a loud one.
fn under_white(ink: Hsla) -> Hsla {
    let (ink, white) = (Rgba::from(ink), Rgba::from(gpui::white()));
    let dark = |step: usize| {
        let left = 1. - step as f32 / 100.;
        Rgba { r: ink.r * left, g: ink.g * left, b: ink.b * left, a: 1. }
    };
    let reads = |c: &Rgba| ratio(*c, white) >= WCAG_AA;
    (0..100).map(dark).find(reads).unwrap_or(gpui::black().into()).into()
}

type Asked = [[u32; 4]; 16];

/// Every colour the pane is worked out from or hands on, never the palette's address: the window draws
/// from a copy, and the next theme's copy has the same one (`contrast::kept`).
fn asked(t: &Theme) -> Asked {
    [
        t.background,
        t.surface,
        t.border,
        t.border_variant,
        t.border_focused,
        t.ghost_hover,
        t.text,
        t.text_muted,
        t.text_placeholder,
        t.text_accent,
        t.warning,
        t.info,
        t.error,
        t.success,
        t.purple,
        t.accent,
    ]
    .map(|c| [c.h, c.s, c.l, c.a].map(f32::to_bits))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::THEMES;

    fn each(mut holds: impl FnMut(&str, &Theme, &ListPane)) {
        for named in THEMES.iter() {
            holds(named.id, named.palette, &ListPane::of(named.palette));
        }
    }

    #[test]
    fn every_word_in_the_list_reads_whatever_its_row_lies_on() {
        each(|id, _, pane| {
            for (how, row) in [("rest", &pane.rest), ("hover", &pane.hover), ("marked", &pane.marked)] {
                let fill = row.fill.into();
                let of = |ink| ratio(over(ink, fill), fill);
                let t = &row.inks;
                let inks = [
                    t.text,
                    t.text_muted,
                    t.text_placeholder,
                    t.text_accent,
                    t.warning,
                    t.info,
                    t.error,
                    t.success,
                    t.purple,
                ];
                for ink in inks {
                    assert!(of(ink) >= WCAG_AA, "{id} {how}: {ink:?} reads at {:.2}", of(ink));
                }
            }
        });
    }

    #[test]
    fn the_marked_row_shows_as_much_as_the_themes_own_hover_and_the_pointers_less() {
        each(|id, t, pane| {
            let [page, hover, marked] = [t.background, pane.hover.fill, pane.marked.fill].map(Rgba::from);
            let own = ratio(over(t.ghost_hover, page), page);
            let (hover, marked) = (ratio(hover, page), ratio(marked, page));
            assert!(marked >= own.max(MARK_SEEN), "{id}: weaker than the theme's own");
            assert!(
                hover >= 1.04 && hover < marked,
                "{id}: {hover:.3} under the pointer, {marked:.3} marked"
            );
        });
    }

    #[test]
    fn the_marks_on_a_face_read() {
        each(|id, _, pane| {
            for badge in [pane.approved, pane.objects] {
                assert!(ratio(badge.into(), gpui::white().into()) >= WCAG_AA, "{id}: {badge:?}");
            }
        });
    }

    #[test]
    fn the_line_is_there_and_soft() {
        each(|id, t, pane| {
            let [page, line] = [t.background, pane.line].map(Rgba::from);
            let seen = ratio(line, page);
            assert!((1.05..1.3).contains(&seen), "{id}: the line shows at {seen:.2}");
            assert_eq!(pane.line.a, 1., "{id}");
        });
    }
}
