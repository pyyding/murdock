//! A line of any length, at the cost of what is seen of it. A file that a program wrote, as a source map or a
//! minified bundle, can be one line of many megabytes, and the system's text layout takes seconds for one.
//! `LineText` holds what is shown of a line, and nothing past that is drawn, measured or searched. `seen` is the
//! part of it that the window shows, and nothing else goes to the shaper.

use crate::theme::{FONT_MONO, mono};
use gpui::{SharedString, TextRun, Window, font, px};
use murdock_core::review::{LONGEST_LINE, shown_of};
use murdock_kit::wrap;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// It has no `Deref`: whoever takes a line's text says which of the two it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineText {
    shown: SharedString,
    /// Where it is longer than what is shown.
    whole: Option<Box<SharedString>>,
}

impl From<SharedString> for LineText {
    fn from(whole: SharedString) -> Self {
        match shown_of(&whole) {
            shown if shown.len() == whole.len() => Self { shown: whole, whole: None },
            shown => Self { shown: shown.to_string().into(), whole: Some(Box::new(whole)) },
        }
    }
}

impl From<Arc<str>> for LineText {
    fn from(whole: Arc<str>) -> Self {
        SharedString::from(whole).into()
    }
}

impl From<String> for LineText {
    fn from(whole: String) -> Self {
        SharedString::from(whole).into()
    }
}

impl From<&str> for LineText {
    fn from(whole: &str) -> Self {
        SharedString::from(whole.to_string()).into()
    }
}

impl LineText {
    /// To draw, measure and search.
    pub fn shown(&self) -> &SharedString {
        &self.shown
    }

    /// To copy, compare and write.
    pub fn whole(&self) -> &SharedString {
        self.whole.as_deref().unwrap_or(&self.shown)
    }

    pub fn is_cut(&self) -> bool {
        self.whole.is_some()
    }

    /// What a line that is shown in part says of the rest.
    pub fn note(&self) -> Option<String> {
        let whole = self.whole.as_ref()?;
        Some(format!("First {} characters of {}", most(), size(whole.len())))
    }
}

/// How many letters are shown of a line, as it is said.
pub fn most() -> String {
    format!("{},{:03}", LONGEST_LINE / 1000, LONGEST_LINE % 1000)
}

/// How `line` begins, for a card that shows a row of it.
pub fn start(line: &str, bytes: usize) -> &str {
    &line[..line.floor_char_boundary(bytes)]
}

/// How many columns the note and its buttons take from the code.
pub const NOTE_COLUMNS: usize = 48;

fn size(bytes: usize) -> String {
    match bytes {
        1_000_000.. => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{} kB", bytes.div_ceil(1000)),
    }
}

/// A line of so many bytes is drawn whole, wherever the code is scrolled to.
const DRAWN_WHOLE: usize = 1024;
/// Of a longer one the part drawn moves so many columns at a time: most frames of a scroll find it shaped.
const CHUNK: usize = 128;

/// The part of a line that is drawn.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    pub at: Range<usize>,
    /// How many columns stand before it.
    pub column: f32,
}

/// Each of its bytes is a column.
fn is_even(text: &str) -> bool {
    text.is_ascii() && !text.contains('\t')
}

/// As a code font without letters of another counts them.
pub fn columns(text: &str) -> usize {
    if is_even(text) { text.len() } else { text.chars().map(wrap::wide).sum() }
}

/// How many columns wide `c` is drawn. The letters a code font does not have come from others, and are as wide as
/// those make them.
pub fn drawn_wide(c: char, ch: f32, window: &Window) -> f32 {
    thread_local! {
        static READ: RefCell<HashMap<char, f32>> = RefCell::default();
    }
    if (' '..='~').contains(&c) {
        return 1.;
    }
    if wrap::wide(c) == 0 {
        return 0.;
    }
    if let Some(wide) = READ.with_borrow(|read| read.get(&c).copied()) {
        return wide;
    }
    let text = c.to_string();
    let run = TextRun { len: text.len(), font: font(mono()), ..Default::default() };
    let shaped = window.text_system().shape_line(text.into(), px(FONT_MONO), &[run], None);
    let wide = f32::from(shaped.width) / ch;
    READ.with_borrow_mut(|read| read.insert(c, wide));
    wide
}

/// The part of `text` that `view` columns from column `from` on show, and some more on both sides.
pub fn seen(text: &str, from: usize, view: usize, wide: impl Fn(char) -> f32) -> Seen {
    if text.len() <= DRAWN_WHOLE {
        return Seen { at: 0..text.len(), column: 0. };
    }
    let first = (from / CHUNK).saturating_sub(1) * CHUNK;
    let last = ((from + view) / CHUNK + 2) * CHUNK;
    if is_even(text) {
        let first = first.min(text.len());
        return Seen { at: first..last.min(text.len()), column: first as f32 };
    }
    let stop = wide('\t');
    let (mut column, mut start) = (0., None);
    for (at, c) in text.char_indices() {
        if column >= last as f32 {
            let (first, column) = start.unwrap_or((at, column));
            return Seen { at: first..at, column };
        }
        // Begun at a tab stop, the tabs in it are as wide as in the whole line. Where none comes, anywhere.
        let begins = is_at(column, stop) || column >= (first + CHUNK / 2) as f32;
        if column >= first as f32 && begins && start.is_none() {
            start = Some((at, column));
        }
        column = after(column, c, stop, &wide);
    }
    let (first, column) = start.unwrap_or((text.len(), column));
    Seen { at: first..text.len(), column }
}

fn is_at(column: f32, stop: f32) -> bool {
    let stops = column / stop;
    (stops - stops.round()).abs() * stop < 0.01
}

/// The column after `c` at `column`. A tab goes on to the next stop, which stand as far apart as a tab alone is wide.
fn after(column: f32, c: char, stop: f32, wide: &impl Fn(char) -> f32) -> f32 {
    match c {
        '\t' => ((column / stop + 0.001).floor() + 1.) * stop,
        _ => column + wide(c),
    }
}

impl Seen {
    /// What of `range` is in it, counted from where it begins.
    pub fn clip(&self, range: &Range<usize>) -> Option<Range<usize>> {
        let (from, to) = (range.start.max(self.at.start), range.end.min(self.at.end));
        (from < to).then(|| from - self.at.start..to - self.at.start)
    }

    /// The same of many, which stand in order and not over each other.
    pub fn clip_all(&self, ranges: &[Range<usize>]) -> Vec<Range<usize>> {
        let first = ranges.partition_point(|r| r.end <= self.at.start);
        ranges[first..].iter().take_while(|r| r.start < self.at.end).filter_map(|r| self.clip(r)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// Lines as programs and people write them, a few hundred to some hundred thousand letters long.
    fn a_line() -> impl Strategy<Value = String> {
        let piece =
            prop::sample::select(vec!["AAgBA,CAAC;", "\t", "é", "漢字", "x", " ", "function(){}", "🦀"]);
        (prop::collection::vec(piece, 1..40), 1..3000usize)
            .prop_map(|(pieces, times)| pieces.concat().repeat(times))
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..Default::default() })]

        /// The law of a long line: what is drawn of it is bounded by the view, whatever its length, and it is all
        /// that the view shows, at the column where it stands.
        #[test]
        fn what_is_drawn_is_what_the_view_shows_and_is_bounded(line in a_line(), part in 0. ..1f64, view in 1..600usize) {
            let text = LineText::from(line.as_str());
            prop_assert_eq!(text.whole().as_ref(), line.as_str());
            prop_assert!(line.starts_with(text.shown().as_ref()));
            prop_assert!(text.shown().chars().count() <= LONGEST_LINE);
            prop_assert_eq!(text.is_cut(), line.chars().count() > LONGEST_LINE);
            let shown = text.shown();
            // Letters of other fonts are seldom a whole number of columns wide.
            let wide = |c: char| if c.is_ascii() { wrap::wide(c) as f32 } else { wrap::wide(c) as f32 * 0.75 };
            let columns = |text: &str| text.chars().fold(0., |at, c| after(at, c, 4., &wide));
            let from = (columns(shown) as f64 * part) as usize;
            let seen = seen(shown, from, view, wide);
            let drawn = &shown[seen.at.clone()];
            prop_assert!(drawn.len() <= DRAWN_WHOLE || drawn.chars().count() <= (view + 4 * CHUNK) * 4 / 3);
            prop_assert_eq!(seen.column, columns(&shown[..seen.at.start]));
            prop_assert!(seen.column <= from as f32);
            let end = columns(&shown[..seen.at.end]);
            if is_at(seen.column, 4.) {
                prop_assert!((seen.column + columns(drawn) - end).abs() < 0.1, "its tabs are as wide as in the line");
            }
            prop_assert!(end >= (from + view) as f32 || seen.at.end == shown.len());
        }

        #[test]
        fn a_clip_is_what_both_have(from in 0..50usize, long in 0..50usize, cuts in prop::collection::btree_set(0..100usize, 0..20)) {
            let cuts: Vec<usize> = cuts.into_iter().collect();
            let ranges: Vec<Range<usize>> = cuts.as_chunks().0.iter().map(|[from, to]| *from..*to).collect();
            let seen = Seen { at: from..from + long, column: 0. };
            let here: Vec<usize> = seen.clip_all(&ranges).into_iter().flatten().map(|b| b + from).collect();
            let both: Vec<usize> = ranges.into_iter().flatten().filter(|b| seen.at.contains(b)).collect();
            prop_assert_eq!(here, both);
        }
    }

    #[test]
    fn a_line_shown_in_part_says_so() {
        assert_eq!(LineText::from("x").note(), None);
        let long = LineText::from("x".repeat(4_800_000));
        assert_eq!(long.note().unwrap(), "First 10,000 characters of 4.8 MB");
        assert_eq!(LineText::from("x".repeat(12_001)).note().unwrap(), "First 10,000 characters of 13 kB");
    }
}
