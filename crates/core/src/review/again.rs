//! A file of a change that was read again: where its lines stand now, and the ones a person had shown around a hunk.

use super::{FileDiff, Line, LineKind, first_line_of};
use std::cell::OnceCell;
use std::collections::HashSet;
use std::ops::Range;

/// The number a line goes by: on the new side, or on the base's where it is only there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineNo {
    Old(u32),
    New(u32),
}

impl LineNo {
    pub fn of(old: Option<u32>, new: Option<u32>) -> Option<Self> {
        new.map(Self::New).or(old.map(Self::Old))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FileLine<'a> {
    pub no: LineNo,
    pub old: Option<u32>,
    pub text: &'a str,
}

/// The numbers the lines of the base have now, as when the branch took in what its base has got: runs of lines read
/// both times, and the number the first of each has.
struct BaseMoves(Vec<Run>);

struct Run {
    was: Range<u32>,
    /// `was` without the brackets it begins and ends with: one next to lines that came may be another of them.
    sure: Range<u32>,
    now: u32,
}

impl BaseMoves {
    fn same() -> Self {
        Self(vec![Run { was: 0..u32::MAX, sure: 0..u32::MAX, now: 0 }])
    }

    fn of(was: &[FileLine], now: &[FileLine]) -> Self {
        fn base<'t>(lines: &[FileLine<'t>]) -> (Vec<u32>, Vec<&'t str>) {
            lines.iter().filter_map(|l| Some((l.old?, l.text))).unzip()
        }
        let ((was_no, was), (now_no, now)) = (base(was), base(now));
        let mut runs = Vec::new();
        for (run, to) in crate::text::shared(&was, &now) {
            let lines: Vec<_> =
                run.clone().zip(&now_no[to..]).map(|(ix, now)| (ix, was_no[ix], *now)).collect();
            for even in lines.chunk_by(|(_, a, to_a), (_, b, to_b)| b + to_a == a + to_b) {
                // A bracket or an empty line alone is the same anywhere.
                let says = |(ix, ..): &(usize, u32, u32)| was[*ix].contains(char::is_alphanumeric);
                if let Some((first, last)) = even.iter().position(says).zip(even.iter().rposition(says)) {
                    runs.push(Run {
                        was: even[0].1..even[even.len() - 1].1 + 1,
                        sure: even[first].1..even[last].1 + 1,
                        now: even[0].2,
                    });
                }
            }
        }
        Self(runs)
    }

    fn read(&self, no: u32) -> bool {
        self.0.iter().any(|run| run.sure.contains(&no))
    }

    /// By the run it is in, or the nearest.
    fn now(&self, no: u32) -> u32 {
        let away = |was: &Range<u32>| was.start.saturating_sub(no).max(no.saturating_sub(was.end - 1));
        let near = self.0.iter().min_by_key(|run| away(&run.was));
        near.map_or(no, |run| (no + run.now).saturating_sub(run.was.start))
    }
}

/// The shown lines of a file, in both reads of it.
pub struct FileMoves<'a> {
    pub was: Vec<FileLine<'a>>,
    pub now: Vec<FileLine<'a>>,
    base: BaseMoves,
    all: OnceCell<crate::text::Moves>,
}

impl<'a> FileMoves<'a> {
    /// `same_base`: both reads are against one commit, so a line of the base has the number it had.
    pub fn of(was: Vec<FileLine<'a>>, now: Vec<FileLine<'a>>, same_base: bool) -> Self {
        let base = if same_base { BaseMoves::same() } else { BaseMoves::of(&was, &now) };
        Self { was, now, base, all: OnceCell::new() }
    }

    /// Where line `at` of `was` is in `now`: `Ok` with its new place, or where it is gone `Err` with the one after it.
    pub fn now(&self, at: usize) -> Result<usize, usize> {
        let line = self.was[at];
        let Some(no) = line.old.map(|no| self.base.now(no)) else {
            return self.all().now(at);
        };
        match self.now.iter().position(|line| line.old.is_some_and(|old| old >= no)) {
            Some(to) if (self.now[to].old, self.now[to].text) == (Some(no), line.text) => Ok(to),
            next => Err(next.unwrap_or(self.now.len())),
        }
    }

    /// Whether `now` knows it for the same line. A bracket next to lines that came may be another one.
    pub fn sure(&self, at: usize) -> bool {
        let line = &self.was[at];
        line.text.contains(char::is_alphanumeric) || line.old.is_none_or(|no| self.base.read(no))
    }

    fn all(&self) -> &crate::text::Moves {
        self.all.get_or_init(|| {
            // A bracket of the base is no other bracket, and one that was not read again is none there is now.
            const GONE: u32 = u32::MAX;
            let known = |no| if self.base.read(no) { self.base.now(no) } else { GONE };
            let was: Vec<_> = self.was.iter().map(|l| (l.old.map(known), l.text)).collect();
            let now: Vec<_> = self.now.iter().map(|l| (l.old, l.text)).collect();
            crate::text::Moves::of(&was, &now)
        })
    }
}

/// A hunk as it was shown, by the base's numbers now.
struct Shown {
    span: Range<u32>,
    more: Vec<u32>,
}

impl FileDiff {
    /// Shows the lines around its hunks again that `was` had shown more of (`more`, by their new numbers): those
    /// still there, from a hunk standing where theirs did. A hunk that is gone takes them with it. `side` is all of
    /// the new side.
    pub fn show_again(
        &mut self,
        was: &FileDiff,
        more: &HashSet<u32>,
        side: &[&str],
        same_base: bool,
    ) -> bool {
        if self.hunks.is_empty() || more.is_empty() {
            return false;
        }
        let base = self.old_side(side);
        let whole = (1..).zip(&base).map(|(no, text)| FileLine { no: LineNo::Old(no), old: Some(no), text });
        let read = was.hunks.iter().flat_map(|h| &h.lines).filter_map(FileLine::of).collect();
        let moves = FileMoves::of(read, whole.collect(), same_base).base;
        let now = |l: &Line| {
            let no = moves.now(l.old_no?);
            (base.get((no as usize).checked_sub(1)?)?.as_str() == &*l.text).then_some(no)
        };
        let shown = |lines: &[Line]| {
            let there: Vec<u32> = lines.iter().filter_map(now).collect();
            let grown =
                |l: &&Line| l.kind == LineKind::Context && l.new_no.is_some_and(|n| more.contains(&n));
            let more: Vec<u32> = lines.iter().filter(grown).filter_map(now).collect();
            let span = *there.iter().min()?..*there.iter().max()? + 1;
            (!more.is_empty()).then_some(Shown { span, more })
        };
        let shown: Vec<Shown> = was.hunks.iter().filter_map(|h| shown(&h.lines)).collect();
        // By the base's numbers, which every line between two hunks has.
        let spans: Vec<Range<u32>> = self
            .hunks
            .iter()
            .map(|h| first_line_of(h.old_start, h.old_count))
            .zip(&self.hunks)
            .map(|(first, h)| first..first + h.old_count)
            .collect();
        let its = |h: usize| {
            let at = spans[h].clone();
            let meets = move |s: &&Shown| s.span.start <= at.end && at.start <= s.span.end;
            shown.iter().filter(meets).flat_map(|s| s.more.iter().copied())
        };
        let mut grown = false;
        for h in (0..spans.len()).rev() {
            let (first, end) = (spans[h].start, spans[h].end);
            let next = spans.get(h + 1).map(|s| s.start);
            let before = h.checked_sub(1).map_or(1, |b| spans[b].end);
            let under = its(h).filter(|no| *no >= end && next.is_none_or(|n| *no < n)).max();
            let down = under.map_or(0, |no| no + 1 - end);
            let met = next.is_some_and(|n| {
                let up = its(h + 1).filter(|no| (end..n).contains(no)).min().map_or(0, |no| n - no);
                down + up >= n - end
            });
            // Where they meet, the hunk below has taken all between them already.
            if down > 0 && !met {
                grown |= self.expand(h, false, down, side);
            }
            let over = its(h).filter(|no| (before..first).contains(no)).min();
            let mut up = over.map_or(0, |no| first - no);
            if let Some(b) = h.checked_sub(1) {
                let down =
                    its(b).filter(|no| (before..first).contains(no)).max().map_or(0, |no| no + 1 - before);
                if up + down >= first - before {
                    up = first - before;
                }
            }
            if up > 0 {
                grown |= self.expand(h, true, up, side);
            }
        }
        grown
    }

    /// The numbers of the lines shown, on the new side.
    pub fn new_numbers(&self) -> HashSet<u32> {
        self.hunks.iter().flat_map(|h| &h.lines).filter_map(|l| l.new_no).collect()
    }
}

impl<'a> FileLine<'a> {
    fn of(line: &'a Line) -> Option<Self> {
        Some(Self { no: LineNo::of(line.old_no, line.new_no)?, old: line.old_no, text: &line.text })
    }
}
