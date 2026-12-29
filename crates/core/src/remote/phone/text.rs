//! Every text of a file or a log that goes to the phone: of a line that a program wrote, of many megabytes, only
//! what the window shows of it, with the same words for the rest.

use std::collections::BinaryHeap;
use std::ops::Range;

use super::wire::{LineView, LogLine, Run, Side};
use crate::highlight::{LineColours, Span};
use crate::review::{cut_says, shown_of};

/// So many characters of a file cross, however its lines are cut: some three thousand lines of three hundred.
const LETTERS: usize = 1_000_000;

/// How much of a file still goes: so many lines, and of all of them so much text.
pub(super) struct Room {
    lines: usize,
    letters: usize,
}

impl Room {
    pub(super) fn of(lines: usize) -> Self {
        Self { lines, letters: LETTERS }
    }

    pub(super) fn takes(&mut self, line: &str) -> bool {
        let long = shown_of(line).chars().count();
        let fits = self.lines > 0 && long <= self.letters;
        (self.lines, self.letters) = if fits { (self.lines - 1, self.letters - long) } else { (0, 0) };
        fits
    }
}

/// Of the ranges that begin at or before a place, the one that is last in `order` and goes on past it. The places
/// are asked for in their order.
struct Over<'a, K> {
    of: &'a [Range<usize>],
    begin: Vec<usize>,
    next: usize,
    open: BinaryHeap<(K, usize)>,
    order: fn(usize, &Range<usize>) -> K,
}

impl<'a, K: Ord> Over<'a, K> {
    fn new(of: &'a [Range<usize>], order: fn(usize, &Range<usize>) -> K) -> Self {
        let mut begin: Vec<usize> = (0..of.len()).collect();
        begin.sort_by_key(|ix| of[*ix].start);
        Self { of, begin, next: 0, open: BinaryHeap::new(), order }
    }

    fn at(&mut self, a: usize, b: usize) -> Option<usize> {
        while let Some(&ix) = self.begin.get(self.next).filter(|ix| self.of[**ix].start <= a) {
            self.open.push(((self.order)(ix, &self.of[ix]), ix));
            self.next += 1;
        }
        while self.open.peek().is_some_and(|(_, ix)| self.of[*ix].end < b) {
            self.open.pop();
        }
        self.open.peek().map(|(_, ix)| *ix)
    }
}

/// What is shown of a line, in pieces of one colour. `colors` and `changed` are the whole line's.
pub fn runs(line: &str, colors: Option<LineColours<'_>>, changed: &[Range<usize>]) -> Vec<Run> {
    let tokens: &[Span] = match colors {
        Some(l) if l.len == line.len() => l.spans,
        _ => &[],
    };
    let text = shown_of(line);
    let over: Vec<Range<usize>> = tokens.iter().map(|s| s.range()).collect();
    let mut cuts = vec![0, text.len()];
    cuts.extend(over.iter().chain(changed).flat_map(|r| [r.start, r.end]));
    cuts.retain(|c| *c <= text.len() && text.is_char_boundary(*c));
    cuts.sort_unstable();
    cuts.dedup();

    let mut innermost = Over::new(&over, |ix, _| ix);
    let mut marked = Over::new(changed, |_, r| r.end);
    let mut out: Vec<Run> = Vec::new();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let c = innermost.at(a, b).map(|ix| tokens[ix].token().label().to_string());
        let e = marked.at(a, b).is_some();
        match out.last_mut() {
            Some(last) if last.c == c && last.e == e => last.t.push_str(&text[a..b]),
            _ => out.push(Run { t: text[a..b].to_string(), c, e }),
        }
    }
    out
}

pub(super) fn line(
    side: Side,
    (old, new): (Option<u32>, Option<u32>),
    text: &str,
    colors: Option<LineColours<'_>>,
    changed: &[Range<usize>],
) -> LineView {
    LineView { side, old, new, runs: runs(text, colors, changed), cut: cut_says(text), unpushed: false }
}

/// The end of a log, and how many lines before it are left out.
pub(super) fn log_end(full: &str, lines: usize) -> (Vec<LogLine>, u32) {
    let mut room = Room::of(lines);
    let mut end: Vec<LogLine> =
        full.lines().rev().take_while(|line| room.takes(line)).map(log_line).collect();
    end.reverse();
    let omitted = full.lines().count().saturating_sub(end.len()) as u32;
    (end, omitted)
}

pub(super) fn log_line(text: &str) -> LogLine {
    LogLine { text: shown_of(text).into(), cut: cut_says(text) }
}

/// A text of many lines that is shown as one: each long line in it is cut, and says so under it.
pub(super) fn block(text: &str) -> String {
    if text.lines().all(|line| cut_says(line).is_none()) {
        return text.into();
    }
    let cut =
        |line| cut_says(line).map_or(line.to_string(), |says| format!("{}\n\n{says}\n", shown_of(line)));
    text.lines().map(cut).collect::<Vec<_>>().join("\n")
}

/// The start of a line, for a list that shows a row or two of each.
pub(super) fn row(text: &str) -> String {
    const ROW: usize = 300;
    match text.char_indices().nth(ROW) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::highlight::{Colours, Token};

    #[test]
    fn a_capture_inside_another_colours_its_own_text() {
        let text = "f(\"x\")";
        let spans = vec![Span::new(0..6, Token::Function), Span::new(2..5, Token::String)];
        let h = Colours::of([(text.len(), spans)]);
        let colours: Vec<_> = runs(text, h.get(0), &[]).into_iter().map(|r| (r.t, r.c)).collect();
        assert_eq!(
            colours,
            [
                ("f(".to_string(), Some("function".to_string())),
                ("\"x\"".to_string(), Some("string".to_string())),
                (")".to_string(), Some("function".to_string())),
            ]
        );
    }

    /// A source map of 15 MB, of letters of two bytes, so that its limit falls beside a boundary.
    fn map() -> String {
        format!("x{}", "é".repeat(7_500_000))
    }

    #[test]
    fn a_long_line_crosses_as_its_start_and_says_so_everywhere() {
        let map = map();
        let words = "First 10,000 characters of 15.0 MB";
        let says = Some(words.to_string());
        let it = line(Side::Added, (None, Some(1)), &map, None, &[0..3, 9_000..map.len()]);
        let text: String = it.runs.iter().map(|r| r.t.as_str()).collect();
        assert_eq!((text.as_str(), &it.cut), (shown_of(&map), &says));
        assert_eq!(text.chars().count(), 10_000);
        let it = log_line(&map);
        assert_eq!((it.text.as_str(), &it.cut), (shown_of(&map), &says));
        let it = block(&format!("before\n{map}\nafter\n"));
        assert_eq!(it, format!("before\n{}\n\n{}\n\nafter", shown_of(&map), words));
        assert_eq!(row(&map).chars().count(), 301);
        for short in ["", "fn a() {}\n\nb\n"] {
            assert_eq!((block(short), row(short)), (short.to_string(), short.to_string()));
            assert_eq!(
                (log_line(short).cut, line(Side::Same, (None, None), short, None, &[]).cut),
                (None, None)
            );
        }
    }

    #[test]
    fn many_long_lines_fill_the_room_of_a_file() {
        let long = "x".repeat(20_000);
        let mut room = Room::of(3000);
        assert_eq!((0..3000).take_while(|_| room.takes(&long)).count(), 100);
        assert!(!room.takes(""), "what comes after the first that is left out is left out too");
        let wide = "日".repeat(300);
        let mut room = Room::of(3000);
        assert_eq!(
            (0..9000).take_while(|_| room.takes(&wide)).count(),
            3000,
            "letters are counted, not bytes"
        );
        let log = format!("first\n{}last", format!("{long}\n").repeat(400));
        let (end, omitted) = log_end(&log, 400);
        assert_eq!((end.len(), omitted, end.last().unwrap().text.as_str()), (100, 302, "last"));
        let mut room = Room::of(3);
        assert_eq!((0..9).take_while(|_| room.takes("fn")).count(), 3);
    }
}
