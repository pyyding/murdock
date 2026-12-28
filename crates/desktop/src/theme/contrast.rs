use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{Hsla, Rgba};
use murdock_core::diagram::paint::{self, light, linear};
use murdock_core::review::settings::Contrast;

use super::super::theme::Theme;
use crate::highlight::Token;

pub const WCAG_AA: f32 = 4.5;
pub const COMMENT_FLOOR: f32 = 3.0;

pub(super) const TOKENS: [(&str, Token); 13] = [
    ("keyword", Token::Keyword),
    ("type", Token::Type),
    ("function", Token::Function),
    ("property", Token::Property),
    ("string", Token::String),
    ("number", Token::Number),
    ("constant", Token::Constant),
    ("comment", Token::Comment),
    ("variable", Token::Variable),
    ("operator", Token::Operator),
    ("punctuation", Token::Punctuation),
    ("tag", Token::Tag),
    ("attribute", Token::Attribute),
];

pub(super) fn floor_of(token: Token) -> f32 {
    if token == Token::Comment { COMMENT_FLOOR } else { WCAG_AA }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shortfall {
    pub token: &'static str,
    pub surface: &'static str,
    pub ratio: f32,
    pub floor: f32,
}

pub fn check(t: &Theme) -> Vec<Shortfall> {
    let c = t.code();
    let s = &c.syntax;
    let tokens = std::iter::once(("text", c.text)).chain(TOKENS.map(|(name, token)| (name, s.of(token))));
    let mut out = Vec::new();
    for (token, fg) in tokens {
        let floor = if token == "comment" { COMMENT_FLOOR } else { WCAG_AA };
        for surface in Surface::ALL {
            let bg = surface.color(c);
            let ratio = ratio(over(fg, bg), bg);
            if ratio < floor {
                out.push(Shortfall { token, surface: surface.label(), ratio, floor });
            }
        }
    }
    out.sort_by(|a, b| (a.ratio / a.floor).total_cmp(&(b.ratio / b.floor)));
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Editor,
    Added,
    Removed,
    AddedWord,
    RemovedWord,
}

impl Surface {
    pub(super) const ALL: [Surface; 5] =
        [Surface::Editor, Surface::Added, Surface::Removed, Surface::AddedWord, Surface::RemovedWord];

    pub fn of(line: murdock_core::review::LineKind, word: bool) -> Surface {
        use murdock_core::review::LineKind;
        match (line, word) {
            (LineKind::Added, true) => Surface::AddedWord,
            (LineKind::Added, false) => Surface::Added,
            (LineKind::Removed, true) => Surface::RemovedWord,
            (LineKind::Removed, false) => Surface::Removed,
            (LineKind::Context, _) => Surface::Editor,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Surface::Editor => "editor",
            Surface::Added => "added line",
            Surface::Removed => "removed line",
            Surface::AddedWord => "changed word, added",
            Surface::RemovedWord => "changed word, removed",
        }
    }

    /// What lies on the editor here, the lower first.
    fn tints(self, c: &Theme) -> [Hsla; 2] {
        let none = gpui::transparent_black();
        match self {
            Surface::Editor => [none, none],
            Surface::Added => [c.diff_added_bg, none],
            Surface::Removed => [c.diff_removed_bg, none],
            Surface::AddedWord => [c.diff_added_bg, c.diff_added_word],
            Surface::RemovedWord => [c.diff_removed_bg, c.diff_removed_word],
        }
    }

    pub(super) fn color(self, c: &Theme) -> Rgba {
        ground(c.editor, self.tints(c))
    }
}

fn ground(editor: Hsla, [line, word]: [Hsla; 2]) -> Rgba {
    over(word, over(line, opaque(editor, editor)))
}

/// The colours are moved until they read. Of the three settings only `adjust` does.
static ADJUSTS: AtomicBool = AtomicBool::new(true);

pub fn set_mode(mode: Contrast) {
    ADJUSTS.store(mode == Contrast::Adjust, Ordering::Relaxed);
}

pub fn token(t: &Theme, token: Token, surface: Surface) -> Hsla {
    painted(t, token, surface, ADJUSTS.load(Ordering::Relaxed))
}

pub(super) fn painted(t: &Theme, token: Token, surface: Surface, adjust: bool) -> Hsla {
    let c = t.code();
    let ink = c.syntax.of(token);
    if adjust { kept(ink, c.editor, surface.tints(c), floor_of(token)) } else { ink }
}

/// [`readable_on`], worked out once. It is kept by every colour it is worked out from and never by
/// the palette they are in: the window draws from a copy, and the next theme's copy has its address.
fn kept(ink: Hsla, editor: Hsla, tints: [Hsla; 2], floor: f32) -> Hsla {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};
    type Asked = ([[u32; 4]; 4], u32);
    static KEPT: LazyLock<Mutex<HashMap<Asked, Hsla>>> = LazyLock::new(Default::default);
    // A theme asks for 65 of them, and so does each frame of a fade.
    const MOST: usize = 4096;
    let bits = |c: Hsla| [c.h, c.s, c.l, c.a].map(f32::to_bits);
    let asked = ([ink, editor, tints[0], tints[1]].map(bits), floor.to_bits());
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = kept.get(&asked) {
        return *found;
    }
    if kept.len() >= MOST {
        kept.clear();
    }
    let readable = readable_on(ink, ground(editor, tints), floor);
    kept.insert(asked, readable);
    readable
}

pub fn readable_on(fg: Hsla, bg: Rgba, floor: f32) -> Hsla {
    if ratio(over(fg, bg), bg) >= floor {
        return fg;
    }
    let darker = light(rgb(bg)) > 0.18;
    let mut c = fg;
    for _ in 0..60 {
        c.l = if darker { (c.l - 0.015).max(0.) } else { (c.l + 0.015).min(1.) };
        if ratio(over(c, bg), bg) >= floor || c.l <= 0. || c.l >= 1. {
            break;
        }
    }
    c
}

pub fn over(fg: Hsla, bg: Rgba) -> Rgba {
    let f = Rgba::from(fg);
    let a = f.a;
    Rgba { r: f.r * a + bg.r * (1. - a), g: f.g * a + bg.g * (1. - a), b: f.b * a + bg.b * (1. - a), a: 1. }
}

fn opaque(c: Hsla, under: Hsla) -> Rgba {
    over(c, Rgba::from(under.opacity(1.)))
}

/// How far apart two colours look, hue and all: their distance in OKLab.
pub fn apart(a: Rgba, b: Rgba) -> f32 {
    let lab = |c: Rgba| {
        let (r, g, b) = (linear(c.r), linear(c.g), linear(c.b));
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        [
            0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
            0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
        ]
    };
    let (a, b) = (lab(a), lab(b));
    a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f32>().sqrt()
}

/// The least `ink` laid on `bg` for which `enough` holds.
pub fn tinted_until(ink: Hsla, bg: Rgba, enough: impl Fn(Rgba) -> bool) -> Rgba {
    const STEPS: u32 = 200;
    let step = |n| over(ink.opacity(n as f32 / STEPS as f32), bg);
    (0..=STEPS).map(step).find(|c| enough(*c)).unwrap_or(step(STEPS))
}

fn rgb(c: Rgba) -> murdock_core::diagram::Rgb {
    [c.r, c.g, c.b]
}

pub fn ratio(a: Rgba, b: Rgba) -> f32 {
    paint::ratio(rgb(a), rgb(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_on_white_is_twenty_one() {
        let w = Rgba { r: 1., g: 1., b: 1., a: 1. };
        let k = Rgba { r: 0., g: 0., b: 0., a: 1. };
        assert!((ratio(w, k) - 21.).abs() < 0.01);
    }

    #[test]
    fn a_colour_that_reads_is_left_alone() {
        use crate::theme::THEMES;
        for t in THEMES.iter().map(|n| n.palette) {
            for ((_, tok), surface) in TOKENS.iter().flat_map(|t| Surface::ALL.map(|s| (t, s))) {
                let (ink, bg) = (t.code().syntax.of(*tok), surface.color(t.code()));
                if ratio(over(ink, bg), bg) >= floor_of(*tok) {
                    assert_eq!(painted(t, *tok, surface, true), ink);
                }
            }
        }
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig { cases: 64, failure_persistence: None, ..Default::default() })]

        /// The window draws from one copy of the palette in front, as `Main` does.
        #[test]
        fn after_any_row_of_switches_every_colour_is_the_one_of_a_fresh_start(
            row in proptest::collection::vec((0..crate::theme::THEMES.len(), proptest::bool::ANY), 1..8)
        ) {
            use crate::theme::{PAPER, THEMES, pick, picked, tests::TURN};
            let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
            let mut drawn = **PAPER;
            for (ix, adjust) in row {
                let named = &THEMES[ix];
                pick(named.id);
                drawn.clone_from(picked().palette);
                let c = named.palette.code();
                for ((_, tok), surface) in TOKENS.iter().flat_map(|t| Surface::ALL.map(|s| (t, s))) {
                    let ink = c.syntax.of(*tok);
                    let fresh = if adjust { readable_on(ink, surface.color(c), floor_of(*tok)) } else { ink };
                    let got = painted(&drawn, *tok, surface, adjust);
                    proptest::prop_assert_eq!(got, fresh, "{}: {:?} on {:?}", named.id, tok, surface);
                }
            }
        }
    }
}
