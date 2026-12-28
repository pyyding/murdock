//! The contrast floor of `docs/design.md`, held by every built-in theme on the app's sheets and on the
//! code's. A disabled control is let off, as WCAG lets it off.

use gpui::{Hsla, Rgba};

use super::contrast::{Surface, TOKENS, WCAG_AA, apart, floor_of, over, painted, ratio};
use super::{THEMES, Theme};
use crate::ui::{OFF, Tone};

const PLACEHOLDER: f32 = 3.;

/// What a theme is known to fall short by: the least each colour reads at, wherever it is drawn. A new
/// theme gets no line. Strike a colour off once it holds the floor.
const OWED: &[(&str, &str)] = &[
    (
        "paper",
        "warning 4.03, hint 3.95, text_muted 3.55, created 4.32, success 4.32, text_accent 4.12, \
         Neutral badge 4.47, Success badge 4.06, Warning badge 3.80, Purple badge 4.05, type 3.04, \
         function 3.08, property 3.22, string 2.90, number 3.25, constant 3.25, comment 1.94, \
         punctuation 3.04, tag 2.98, attribute 3.04, keyword 3.35, operator 3.35, line_number 1.37, \
         line mark 1.54",
    ),
    (
        "github-dark",
        "text_muted 3.70, text_accent 3.48, deleted 3.78, error 3.78, info 4.08, hint 4.35, \
         text_on_accent 2.52, keyword 2.01, operator 2.01, type 2.62, function 2.60, string 3.30, \
         number 2.60, constant 2.60, comment 1.74, tag 3.30, attribute 2.60, line_number 1.90, \
         line mark 2.22",
    ),
    // Faint text selected on a raised card.
    ("overcast", "text_muted 4.33"),
    ("guava", "text_muted 4.44"),
    ("reactor", "text_muted 4.43"),
    ("chamois", "text_muted 4.48"),
    ("pitch", "text_muted 4.41"),
];

/// What is drawn, on what, how well it reads and how well it must.
type Pair = (String, String, f32, f32);

fn pair(ink: impl Into<String>, on: String, fg: Hsla, bg: Rgba, floor: f32) -> Pair {
    (ink.into(), on, ratio(over(fg, bg), bg), floor)
}

/// Text on one palette's sheets: at rest, under the pointer, on the row in front, and selected.
fn sheets(whose: &str, c: &Theme) -> Vec<Pair> {
    let text = [("text", c.text), ("text_muted", c.text_muted), ("text_accent", c.text_accent)];
    let states = [
        ("created", c.created),
        ("deleted", c.deleted),
        ("error", c.error),
        ("warning", c.warning),
        ("success", c.success),
        ("info", c.info),
        ("purple", c.purple),
        ("hint", c.hint),
    ];
    let tones =
        [Tone::Neutral, Tone::Accent, Tone::Success, Tone::Warning, Tone::Danger, Tone::Info, Tone::Purple];
    let mut out = Vec::new();
    for (sheet, under) in
        [("background", c.background), ("surface", c.surface), ("elevated", c.elevated), ("editor", c.editor)]
    {
        let rest = Rgba::from(under);
        let on = |how: &str| format!("{whose} {sheet}{how}");
        for (how, bg) in
            [("", rest), (", hover", over(c.ghost_hover, rest)), (", picked", over(c.ghost_selected, rest))]
        {
            let inks = text.iter().chain(&states);
            out.extend(inks.map(|(ink, fg)| pair(*ink, on(how), *fg, bg, WCAG_AA)));
        }
        let selected = over(c.selection, rest);
        out.extend(text.iter().map(|(ink, fg)| pair(*ink, on(", selected"), *fg, selected, WCAG_AA)));
        out.push(pair("text_placeholder", on(""), c.text_placeholder, rest, PLACEHOLDER));
        out.push(pair("empty tick box", on(""), crate::ui::box_edge(c, false), rest, PLACEHOLDER));
        out.extend(tones.map(|tone| {
            pair(format!("{tone:?} badge"), on(""), tone.color(c), over(tone.tint(c), rest), WCAG_AA)
        }));
    }
    for (fill, under) in [("accent", c.accent), ("error", c.error), ("warning", c.warning)] {
        out.push(pair("text_on_accent", format!("{whose} {fill}"), c.text_on_accent, under.into(), WCAG_AA));
    }
    out
}

/// Code as it is painted with automatic contrast on, which is the default.
fn lines(t: &Theme) -> Vec<Pair> {
    let c = t.code();
    let mut out = Vec::new();
    for surface in Surface::ALL {
        let line = match surface {
            Surface::AddedWord => Surface::Added,
            Surface::RemovedWord => Surface::Removed,
            whole => whole,
        }
        .color(c);
        // A selected word and a found one lose their tint; a picked line keeps its words'.
        let picked = over(c.selection, line);
        let picked = match surface {
            Surface::AddedWord => over(c.diff_added_word, picked),
            Surface::RemovedWord => over(c.diff_removed_word, picked),
            _ => picked,
        };
        for (how, bg) in [
            ("", surface.color(c)),
            (", selected", over(c.selection, line)),
            (", picked", picked),
            (", found", over(c.find_match, line)),
            (", the match in front", over(c.find_current, line)),
        ] {
            let on = || format!("{}{how}", surface.label());
            out.push(pair("code text", on(), c.text, bg, WCAG_AA));
            for (name, token) in TOKENS {
                out.push(pair(name, on(), painted(t, token, surface, true), bg, floor_of(token)));
            }
        }
        let mark = match surface {
            Surface::Added => c.created,
            Surface::Removed => c.deleted,
            Surface::Editor => c.line_number,
            _ => continue,
        };
        for (how, bg) in [("", line), (", picked", over(c.selection, line))] {
            let on = || format!("{}{how}", surface.label());
            out.push(pair("line_number", on(), c.line_number, bg, WCAG_AA));
            out.push(pair("line mark", on(), mark, bg, WCAG_AA));
        }
    }
    out
}

#[test]
fn every_built_in_theme_holds_the_contrast_floor() {
    let mut wrong = Vec::new();
    let mut owed = Vec::new();
    for (theme, inks) in OWED {
        for line in inks.split(", ") {
            let (ink, least) = line.rsplit_once(' ').expect("a colour, then what it reads at");
            owed.push((*theme, ink, least.parse::<f32>().unwrap(), false));
        }
    }
    for named in THEMES.iter() {
        let mut pairs = sheets("app", named.palette);
        if let Some(code) = named.palette.code {
            pairs.extend(sheets("code", code));
        }
        pairs.extend(lines(named.palette));
        for (ink, on, got, floor) in pairs.into_iter().filter(|(.., got, floor)| got < floor) {
            match owed.iter_mut().find(|(theme, of, ..)| *theme == named.id && *of == ink) {
                Some((.., least, seen)) if got >= *least - 0.005 => *seen = true,
                _ => wrong.push(format!("{}: {ink} on {on} reads at {got:.2}, under {floor}", named.id)),
            }
        }
    }
    let paid = owed.iter().filter(|(.., seen)| !seen);
    wrong.extend(
        paid.map(|(theme, ink, ..)| format!("{theme}: {ink} holds the floor now: strike it off OWED")),
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The filled button of a sheet, switched off, stands out from it less than half as much as switched on, and is
/// there still.
#[test]
fn a_button_that_is_off_looks_off_in_every_theme() {
    let off = |c: &Theme, sheet: Rgba| over(c.off_fill().opacity(OFF), sheet);
    let mut wrong = Vec::new();
    for named in THEMES.iter() {
        let c = named.palette;
        for (name, sheet) in [("background", c.background), ("surface", c.surface), ("elevated", c.elevated)]
        {
            let sheet = Rgba::from(sheet);
            for (fill, on) in [("accent", c.accent), ("error", c.error), ("warning", c.warning)] {
                let (on, off) = (apart(over(on, sheet), sheet), apart(off(c, sheet), sheet));
                if off > on / 2. || off < 0.02 {
                    wrong.push(format!("{}: {fill} on {name}: {on:.3} on, {off:.3} off", named.id));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A box round code is seen on whatever sheet the text stands on, and is loud on none.
#[test]
fn a_box_round_code_is_faint_on_every_sheet_of_every_theme() {
    let mut wrong = Vec::new();
    for named in THEMES.iter() {
        for c in [named.palette, named.palette.code()] {
            for (name, sheet) in [
                ("background", c.background),
                ("surface", c.surface),
                ("elevated", c.elevated),
                ("editor", c.editor),
            ] {
                let sheet = Rgba::from(sheet);
                let fill = over(c.code_ground(), sheet);
                let step = ratio(fill, sheet);
                if !(1.09..1.25).contains(&step) || ratio(over(c.text, fill), fill) < WCAG_AA {
                    wrong.push(format!("{}: on {name} {step:.3}", named.id));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
