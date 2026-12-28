//! Law:              a text wrapped to its box loses nothing: its rows, read on, are its lines. No row is wider than
//!                   the box but for the space it ends in, and a word is cut only where it is wider than a row. As
//!                   the box or the letters change, the row at a given height goes on showing the same place of the
//!                   same line; back as it was the text is back where it was; and nothing changed moves nothing.
//! Source:           decided 22 December 2026: artifacts that are text have a viewer too.
//! Domain:           lines of words, long words, tabs, indents and letters two wide, empty ones among them, in
//!                   boxes of 1 to 90 letters. That a font's letters are as wide as counted is not asked here.
//! Reference:        `width`, which adds up a row's letters by itself, and the text's own lines.
//! Production path:  `wrap` and `after`, asked by a file read as lines (`detail/artifacts/lined.rs`, `zoomed.rs`) and
//!                   by the text of a report.
//! Prove it rejects: `the_judge_can_fail`.

use murdock_kit::wrap::{Row, after, row_at, wrap};
use proptest::prelude::*;

fn width(text: &str) -> usize {
    text.chars()
        .map(|c| {
            if c == '\t' {
                4
            } else if "日本🎉✅⚡".contains(c) {
                2
            } else {
                1
            }
        })
        .sum()
}

fn text() -> impl Strategy<Value = String> {
    let word = prop_oneof![
        6 => "[a-z,.]{1,9}",
        1 => "[a-z]{20,120}",
        1 => "[é日本🎉✅⚡x]{1,30}",
        1 => Just("\t".to_string()),
        1 => Just(" ".to_string()),
    ];
    let line = ("[ ]{0,12}", prop::collection::vec(word, 0..14)).prop_map(|(air, w)| air + &w.join(" "));
    (prop::collection::vec(line, 0..12), any::<bool>())
        .prop_map(|(lines, ends)| lines.join("\n") + if ends { "\n" } else { "" })
}

fn judge(text: &str, cols: usize, rows: &[Row]) -> Result<(), String> {
    for (n, line) in text.lines().enumerate() {
        let mine: Vec<&Row> = rows.iter().filter(|r| r.line == n).collect();
        let read: String = mine.iter().map(|r| &text[r.from..r.to]).collect();
        if read != line {
            return Err(format!("line {n} reads {read:?} and is {line:?}"));
        }
        for pair in mine.windows(2) {
            let (row, next) = (&text[pair[0].from..pair[0].to], &text[pair[1].from..pair[1].to]);
            let whole = row.ends_with(' ') || next.starts_with(' ');
            let word = row.rsplit([' ']).next().unwrap_or("");
            if !whole && word.len() < row.trim_start().len() {
                return Err(format!("{row:?} cuts a word it had room to leave whole"));
            }
        }
        for row in &mine {
            if row.from == row.to && !line.is_empty() {
                return Err(format!("an empty row in {line:?}"));
            }
            let says = &text[row.from..row.to];
            let shown = says.strip_suffix(' ').unwrap_or(says);
            if row.hangs + width(shown) > cols && shown.chars().count() > 1 {
                return Err(format!("{says:?} is wider than {cols}"));
            }
        }
    }
    match rows.len() >= text.lines().count() && rows.is_sorted_by_key(|r| r.from) {
        true => Ok(()),
        false => Err("rows out of order".into()),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn a_wrapped_text_loses_nothing_and_stays_where_it_was(
        text in text(),
        (cols, then) in (1usize..90, 1usize..90),
        (high, higher) in (10u8..60, 10u8..60),
        (part, y) in (0u16..1000, 0u16..900),
        hang in any::<bool>(),
    ) {
        let (was, now) = (wrap(&text, cols, hang), wrap(&text, then, hang));
        judge(&text, cols, &was).map_err(TestCaseError::fail)?;
        if was.is_empty() {
            return Ok(());
        }
        let (high, higher, y) = (f32::from(high), f32::from(higher), f32::from(y));
        // In the middle parts of a row: on the seam of two a rounding says which it is.
        let at = usize::from(part) % was.len();
        let into = 0.1 + 0.8 * f32::from(part) / 1000.;
        let down = (at as f32 + into) * high - y;
        prop_assert!((after((&was, high), (&was, high), down, y) - down).abs() < 0.05, "nothing changed");
        let to = after((&was, high), (&now, higher), down, y);
        let seen = &now[((to + y) / higher).max(0.) as usize];
        prop_assert_eq!(seen.line, was[at].line);
        let byte = was[at].from as f32 + into * (was[at].to - was[at].from) as f32;
        prop_assert!(seen.from as f32 <= byte + 1. && byte <= seen.to as f32 + 1., "{} in {:?}", byte, seen);
        let back = after((&now, higher), (&was, high), to, y);
        prop_assert!((back - down).abs() < high * 0.1 + 0.1, "and back: {} is {}", down, back);
    }
}

#[test]
fn the_judge_can_fail() {
    let text = "one two three";
    let rows = wrap(text, 8, true);
    assert_eq!(rows.iter().map(|r| &text[r.from..r.to]).collect::<Vec<_>>(), ["one two ", "three"]);
    assert!(judge(text, 8, &rows).is_ok());
    assert!(judge(text, 7, &rows).is_ok(), "but for the space it ends in");
    assert!(judge(text, 6, &rows).is_err(), "too wide");
    assert!(judge(text, 8, &rows[1..]).is_err(), "a row is lost");
    let cut = [Row { to: 5, ..rows[0] }, Row { from: 5, ..rows[1] }];
    assert!(judge(text, 8, &cut).is_err(), "a word is cut");
    assert_eq!(row_at(&rows, 9), 1);
}
