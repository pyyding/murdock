use crate::typo::{Size, Typeset};
use std::borrow::Cow;
use std::ops::Range;
use std::sync::{Arc, Weak};

use murdock_core::review::again::{FileMoves, LineNo};

use gpui::{AnyElement, Entity, SharedString, Subscription, div, prelude::*, px};

use crate::app::{Handler, StepAction};
use crate::change::{DiffRow, Stage, row_said, row_text};
use crate::field::TextField;
use crate::icon::Icon;
use crate::moved::{Moved, line_no};
use crate::select::Tie;
use crate::theme::*;
use crate::ui::{Tips, button, muted, raised};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub row: usize,
    pub range: Range<usize>,
    /// The rows under it that it goes on over, where a comment's line wraps inside it.
    on: Vec<(usize, Range<usize>)>,
}

impl Hit {
    fn parts(&self) -> impl Iterator<Item = (usize, &Range<usize>)> {
        std::iter::once((self.row, &self.range)).chain(self.on.iter().map(|(row, range)| (*row, range)))
    }
}

/// What a wrap took out between the row above and this one, where they are one line of a comment.
fn goes_on(row: &DiffRow) -> Option<&'static str> {
    match row {
        DiffRow::CommentLine { .. } => match row_said(row)?.tie {
            Tie::Space => Some(" "),
            Tie::Cut => Some(""),
            _ => None,
        },
        _ => None,
    }
}

/// Every match of the file, from its top down.
fn search_in(m: &Matcher, lines: &[usize], rows: &[DiffRow]) -> Vec<Hit> {
    let mut found = Vec::new();
    let mut left = lines.iter().filter_map(|&row| Some((row, rows.get(row)?))).peekable();
    while let Some((row, what)) = left.next() {
        let Some(text) = row_text(what) else { continue };
        let mut whole = Cow::Borrowed(text);
        let mut wrapped = Vec::new();
        while let Some((row, next)) = left.next_if(|(_, next)| goes_on(next).is_some()) {
            whole += goes_on(next).unwrap_or_default();
            let from = whole.len();
            whole += row_text(next).unwrap_or_default();
            wrapped.push((row, from..whole.len()));
        }
        for at in m.find(&whole) {
            let part = |(row, held): (usize, Range<usize>)| {
                let (from, to) = (at.start.max(held.start), at.end.min(held.end));
                (from < to).then(|| (row, from - held.start..to - held.start))
            };
            let mut parts =
                std::iter::once((row, 0..text.len())).chain(wrapped.iter().cloned()).filter_map(part);
            // A wrap took out all of it: a space, and nothing is there to mark.
            let Some((row, range)) = parts.next() else { continue };
            found.push(Hit { row, range, on: parts.collect() });
        }
    }
    found
}

/// The parts of row `row` that are found in what is `shown` of it, and the part of it in the match stood on.
fn in_row(
    found: &[Hit],
    current: Option<&Hit>,
    row: usize,
    shown: Range<usize>,
) -> (Vec<Range<usize>>, Option<(usize, usize)>) {
    let here = |hit: &Hit| hit.parts().find(|(at, _)| *at == row).map(|(_, range)| range.clone());
    // The last one over it may go on into it.
    let from = found.partition_point(|hit| hit.row < row || (hit.row == row && hit.range.end <= shown.start));
    let from = from.saturating_sub(1);
    let all = found[from..]
        .iter()
        .take_while(|hit| (hit.row, hit.range.start) < (row, shown.end))
        .filter_map(here)
        .collect();
    (all, current.and_then(here).map(|range| (range.start, range.end)))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Opts {
    pub case: bool,
    pub word: bool,
    pub regex: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opt {
    Case,
    Word,
    Regex,
}

impl Opts {
    pub fn flip(&mut self, opt: Opt) {
        match opt {
            Opt::Case => self.case = !self.case,
            Opt::Word => self.word = !self.word,
            Opt::Regex => self.regex = !self.regex,
        }
    }

    fn on(self, opt: Opt) -> bool {
        match opt {
            Opt::Case => self.case,
            Opt::Word => self.word,
            Opt::Regex => self.regex,
        }
    }
}

pub struct Matcher(regex::Regex);

impl Matcher {
    pub fn new(query: &str, opts: Opts) -> Result<Option<Matcher>, String> {
        if query.is_empty() {
            return Ok(None);
        }
        let body = if opts.regex { query.to_string() } else { regex::escape(query) };
        let body = if opts.word { format!(r"\b(?:{body})\b") } else { body };
        regex::RegexBuilder::new(&body)
            .case_insensitive(!opts.case)
            .build()
            .map(|r| Some(Matcher(r)))
            .map_err(|e| match e {
                regex::Error::Syntax(s) => {
                    s.lines().last().unwrap_or("not a regular expression").trim().to_string()
                }
                e => e.to_string(),
            })
    }

    pub fn find(&self, text: &str) -> Vec<Range<usize>> {
        self.0.find_iter(text).map(|m| m.range()).filter(|r| !r.is_empty()).collect()
    }
}

/// The file searched: its path, and which rows are its own.
pub type Over<'a> = (&'a SharedString, &'a [usize]);

/// Which comment it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Whose {
    Host(u64),
    /// The host has no number for it yet, and its place in the review changes: it is known by its letters.
    Held(String),
}

impl Whose {
    pub(crate) fn of(id: u64, head: usize, rows: &[DiffRow]) -> Whose {
        match Stage::of(id) {
            Stage::Host => Whose::Host(id),
            _ => Whose::Held(Self::letters(head, rows)),
        }
    }

    fn letters(head: usize, rows: &[DiffRow]) -> String {
        said_under(head, rows).flat_map(|(_, text)| letters(text)).map(|(_, c)| c).collect()
    }
}

/// The lines of the comment whose head that row is. Words left unsaid over it may stand between.
fn said_under(head: usize, rows: &[DiffRow]) -> impl Iterator<Item = (usize, &str)> {
    let own = |row: &DiffRow| {
        matches!(row, DiffRow::CommentLine { .. } | DiffRow::Draft { .. } | DiffRow::Room { .. })
    };
    let under = rows.iter().enumerate().skip(head + 1).take_while(move |(_, row)| own(row));
    under.filter_map(|(ix, row)| Some((ix, row_text(row)?)))
}

/// Where a match stands, in words that hold when the rows are laid out anew.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Place {
    /// Its line, or the one its comment is under. None once nothing follows it in the file.
    line: Option<LineNo>,
    byte: usize,
    /// The comment it is in, and the letters before it there: its lines break anew with the window.
    said: Option<(Whose, usize)>,
    /// The comments under the line down to its own. None where it is at the line itself.
    past: Option<Vec<Whose>>,
}

fn letters(text: &str) -> impl Iterator<Item = (usize, char)> {
    text.char_indices().filter(|(_, c)| !c.is_whitespace())
}

impl Place {
    fn of(hit: &Hit, lines: &[usize], rows: &[DiffRow]) -> Option<Place> {
        let at = lines.binary_search(&hit.row).ok()?;
        if let line @ Some(_) = line_no(&rows[hit.row]) {
            return Some(Place { line, byte: hit.range.start, said: None, past: None });
        }
        let mut before = letters(&row_text(&rows[hit.row])?[..hit.range.start]).count();
        let (mut said, mut past) = (None, Vec::new());
        for &row in lines[..at].iter().rev() {
            match &rows[row] {
                DiffRow::Comment { id, .. } => {
                    let whose = Whose::of(*id, row, rows);
                    said = said.or_else(|| Some((whose.clone(), before)));
                    past.push(whose);
                }
                DiffRow::Resolved { ids, open: false, .. } => {
                    past.extend(ids.iter().map(|id| Whose::Host(*id)));
                }
                row @ DiffRow::CommentLine { .. } if said.is_none() => {
                    before += row_text(row).map_or(0, |text| letters(text).count());
                }
                row => {
                    if let line @ Some(_) = line_no(row) {
                        return Some(Place { line, byte: 0, said, past: Some(past) });
                    }
                }
            }
        }
        None
    }

    /// The row and byte it is at now. Where its text is gone, those it would be at.
    fn now(&self, lines: &[usize], rows: &[DiffRow]) -> (usize, usize) {
        const END: (usize, usize) = (usize::MAX, 0);
        let line = self.line.and_then(|no| lines.iter().position(|&r| line_no(&rows[r]) == Some(no)));
        if let Some((whose, before)) = &self.said
            && let Some(at) = Self::in_comment(whose, *before, line.unwrap_or(0), lines, rows)
        {
            return at;
        }
        let Some(line) = line else { return END };
        let Some(past) = &self.past else { return (lines[line], self.byte) };
        let (mut next, mut known) = (line + 1, false);
        for (ix, &row) in lines.iter().enumerate().skip(line + 1) {
            match &rows[row] {
                DiffRow::Line { .. } | DiffRow::Hunk { .. } => break,
                DiffRow::Comment { id, .. } => known = past.contains(&Whose::of(*id, row, rows)),
                DiffRow::Resolved { ids, open, .. } => {
                    known = !open && ids.iter().any(|id| past.contains(&Whose::Host(*id)))
                }
                _ => {}
            }
            if known {
                next = ix + 1;
            }
        }
        lines.get(next).map_or(END, |&row| (row, 0))
    }

    /// The nearest such comment from the line `from` on. One that was held is the host's by now where no held one is.
    fn in_comment(
        whose: &Whose,
        before: usize,
        from: usize,
        lines: &[usize],
        rows: &[DiffRow],
    ) -> Option<(usize, usize)> {
        let heads = || {
            lines[from..].iter().chain(&lines[..from]).filter_map(|&row| match &rows[row] {
                DiffRow::Comment { id, .. } => Some((row, *id)),
                _ => None,
            })
        };
        let sent = || match whose {
            Whose::Held(says) => heads().find(|(row, _)| Whose::letters(*row, rows) == *says),
            Whose::Host(_) => None,
        };
        let (head, _) = heads().find(|(row, id)| Whose::of(*id, *row, rows) == *whose).or_else(sent)?;
        let (mut left, mut end) = (before, (head, 0));
        for (row, text) in said_under(head, rows) {
            if left == 0 {
                return Some((row, 0));
            }
            if let Some((byte, c)) = letters(text).nth(left - 1) {
                return Some((row, byte + c.len_utf8()));
            }
            left -= letters(text).count();
            end = (row, text.len());
        }
        Some(end)
    }

    /// The same place in the file as it was read again: its line has another number, or is gone.
    fn carried(&mut self, moves: &FileMoves) {
        let Some(at) = moves.was.iter().position(|line| Some(line.no) == self.line) else { return };
        let to = moves.now(at);
        if to.is_err() {
            (self.byte, self.past) = (0, None);
        }
        self.line = moves.now.get(to.unwrap_or_else(|next| next)).map(|line| line.no);
    }
}

#[derive(Debug, Default)]
pub struct Hits {
    pub query: String,
    pub opts: Opts,
    pub error: Option<String>,
    /// The file searched, all of it. None before the first search.
    over: Option<Option<SharedString>>,
    /// The rows searched. Weak, as they are not kept for it.
    laid: Weak<Vec<DiffRow>>,
    /// Some line of the file is longer than what is shown of it, and is searched so far alone.
    in_part: bool,
    /// From the top of the file down.
    pub found: Arc<Vec<Hit>>,
    pub at: Option<usize>,
    /// Where the match stood on is, or was when there last was one.
    place: Option<Place>,
}

impl Hits {
    /// Searches where the query, the file or its rows are not the ones searched last. Another query or file stands on
    /// the first match from row `top` on, which is returned to be gone to. Rows laid out anew, for whatever reason,
    /// keep the match, or stand on the first after it where its text is gone, and move nothing on the screen.
    pub fn search(
        &mut self,
        query: &str,
        opts: Opts,
        over: Option<Over>,
        rows: &Arc<Vec<DiffRow>>,
        top: usize,
    ) -> Option<Hit> {
        let path = Some(over.map(|(path, _)| path.clone()));
        let same = self.query == query && self.opts == opts && self.over == path;
        if same && std::ptr::eq(self.laid.as_ptr(), Arc::as_ptr(rows)) {
            return None;
        }
        if !same {
            self.query = query.to_string();
            self.opts = opts;
            self.over = path;
            self.place = None;
        }
        self.laid = Arc::downgrade(rows);
        self.at = None;
        self.error = None;
        let mut found = Vec::new();
        let lines = over.map_or(&[][..], |(_, lines)| lines);
        self.in_part = lines
            .iter()
            .any(|row| matches!(rows.get(*row), Some(DiffRow::Line { text, .. }) if text.is_cut()));
        match Matcher::new(query, opts) {
            Err(why) => self.error = Some(why),
            Ok(None) => {}
            Ok(Some(m)) => found = search_in(&m, lines, rows),
        }
        self.found = Arc::new(found);
        let from = match &self.place {
            Some(place) => place.now(lines, rows),
            None => (lines.get(top).copied().unwrap_or(0), 0),
        };
        let hit = self.stand(from, lines, rows);
        hit.filter(|_| !same)
    }

    /// Stands on the match `delta` on from the one stood on. Past the last it wraps.
    pub fn step(&mut self, delta: isize, over: Option<Over>, rows: &[DiffRow]) -> Option<Hit> {
        let n = self.found.len();
        if n == 0 {
            return None;
        }
        let at = match self.at {
            Some(at) => (at as isize + delta).rem_euclid(n as isize) as usize,
            None if delta < 0 => n - 1,
            None => 0,
        };
        self.stand_on(at, over.map_or(&[][..], |(_, lines)| lines), rows)
    }

    /// Stands on the first match from that row and byte on. Past the last it wraps.
    fn stand(&mut self, from: (usize, usize), lines: &[usize], rows: &[DiffRow]) -> Option<Hit> {
        let at = self.found.partition_point(|h| (h.row, h.range.start) < from);
        self.stand_on(if at < self.found.len() { at } else { 0 }, lines, rows)
    }

    fn stand_on(&mut self, at: usize, lines: &[usize], rows: &[DiffRow]) -> Option<Hit> {
        let hit = self.found.get(at)?.clone();
        self.at = Some(at);
        self.place = Place::of(&hit, lines, rows);
        Some(hit)
    }

    /// The change was read again.
    pub fn carry(&mut self, moved: &Moved) {
        let (Some(Some(path)), Some(place)) = (&self.over, &mut self.place) else { return };
        let Some(file) = moved.was_at(path) else { return };
        match (moved.lines(file), moved.file(file)) {
            (Some(moves), Some(now)) => {
                place.carried(&moves);
                self.over = Some(Some(moved.now.file_list[now].path.clone()));
            }
            _ => self.place = None,
        }
    }

    pub fn current(&self) -> Option<&Hit> {
        self.at.and_then(|at| self.found.get(at))
    }
}

pub struct Find {
    pub input: Entity<TextField>,
    pub _events: Subscription,
    pub hits: Hits,
    pub opts: Opts,
}

impl Find {
    pub fn new(input: Entity<TextField>, events: Subscription) -> Self {
        Self { input, _events: events, hits: Hits::default(), opts: Opts::default() }
    }

    pub fn lit(&self) -> Lit {
        Lit {
            input: self.input.clone(),
            found: self.hits.found.clone(),
            current: self.hits.current().cloned(),
            at: self.hits.at,
            searched: !self.hits.query.is_empty(),
            in_part: self.hits.in_part,
            opts: self.opts,
            error: self.hits.error.clone().map(SharedString::from),
        }
    }
}

#[derive(Clone)]
pub struct Lit {
    pub input: Entity<TextField>,
    found: Arc<Vec<Hit>>,
    current: Option<Hit>,
    pub at: Option<usize>,
    searched: bool,
    in_part: bool,
    pub opts: Opts,
    error: Option<SharedString>,
}

impl Lit {
    pub fn in_row(&self, row: usize, shown: Range<usize>) -> (Vec<Range<usize>>, Option<(usize, usize)>) {
        in_row(&self.found, self.current.as_ref(), row, shown)
    }

    fn tip(&self) -> Option<SharedString> {
        let part = || {
            format!("Only the first {} characters of a line are searched", murdock_core::review::most_shown())
        };
        self.error.clone().or_else(|| (self.in_part && self.searched).then(|| part().into()))
    }

    fn tally(&self) -> SharedString {
        if self.error.is_some() {
            return "bad regex".into();
        }
        let more = if self.in_part { "+" } else { "" };
        match (self.found.len(), self.at) {
            (0, _) if self.searched && self.in_part => "none shown".into(),
            (0, _) if self.searched => "no matches".into(),
            (0, _) => "".into(),
            (n, Some(at)) => format!("{} of {n}{more}", at + 1).into(),
            (1, None) if !self.in_part => "1 match".into(),
            (n, None) => format!("{n}{more} matches").into(),
        }
    }
}

const TOGGLES: [(Opt, &str, &str, &str); 3] = [
    (Opt::Case, "Aa", "Match case", "find-case"),
    (Opt::Word, "ab", "Whole word: member is not found in membership", "find-word"),
    (Opt::Regex, ".*", "Regular expression", "find-regex"),
];

pub fn toggles(
    id: usize,
    opts: Opts,
    on_code: bool,
    on: impl Fn(Opt, &mut gpui::Window, &mut gpui::App) + Clone + 'static,
) -> AnyElement {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .children(TOGGLES.iter().map(|&(opt, face, name, act)| {
            let on = on.clone();
            button((face, id), face)
                .small()
                .mono()
                .when(on_code, |b| b.on_code())
                .selected(opts.on(opt))
                .tooltip(name)
                .shortcut(act)
                .on_click(move |_, window, cx| on(opt, window, cx))
        }))
        .into_any_element()
}

pub fn bar(code: &Theme, step: usize, lit: &Lit, on: &Handler<StepAction>) -> AnyElement {
    let (next, prev, shut) = (on.clone(), on.clone(), on.clone());
    raised(code)
        .absolute()
        .top(px(6.))
        .right(px(10.))
        .occlude()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        // grid: room for a query of a few words before the field scrolls.
        .child(div().flex().w(px(240.)).flex_shrink_0().child(lit.input.clone()))
        .child({
            let on = on.clone();
            toggles(step, lit.opts, true, move |opt, window, cx| {
                on(&StepAction::FindToggle(step, opt), window, cx)
            })
        })
        .child(
            div()
                .id(("find-tally", step))
                .w(px(78.))
                .flex_shrink_0()
                .when_some(lit.tip(), |d, why| d.tip(why))
                .child(muted(code, lit.tally()).type_size(Size::Meta).whitespace_nowrap()),
        )
        .child(
            button(("find-prev", step), "prev")
                .small()
                .on_code()
                .disabled(lit.found.is_empty())
                .tooltip("Previous match")
                .shortcut("find-prev")
                .on_click(move |_, window, cx| prev(&StepAction::FindStep(step, -1), window, cx)),
        )
        .child(
            button(("find-next", step), "next")
                .small()
                .on_code()
                .disabled(lit.found.is_empty())
                .tooltip("Next match")
                .shortcut("find-next")
                .on_click(move |_, window, cx| next(&StepAction::FindStep(step, 1), window, cx)),
        )
        .child(
            button(("find-close", step), "")
                .icon(Icon::Close)
                .small()
                .on_code()
                .tooltip("Close the find bar")
                .shortcut("back")
                .on_click(move |_, window, cx| shut(&StepAction::FindClose(step), window, cx)),
        )
        .into_any_element()
}

#[cfg(test)]
fn matches_with(text: &str, query: &str, opts: Opts) -> Vec<Range<usize>> {
    Matcher::new(query, opts).ok().flatten().map(|m| m.find(text)).unwrap_or_default()
}

#[cfg(test)]
fn matches(text: &str, query: &str) -> Vec<Range<usize>> {
    matches_with(text, query, Opts::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use murdock_core::review::LONGEST_LINE;

    #[test]
    fn a_query_is_found_wherever_it_sits_whatever_its_case() {
        assert_eq!(matches("let Row = row(ROW);", "row"), vec![4..7, 10..13, 14..17]);
        assert!(matches("no match here", "xyz").is_empty());
        assert!(matches("anything", "").is_empty(), "an empty bar lights nothing");
    }

    #[test]
    fn matches_do_not_overlap_and_land_on_character_boundaries() {
        assert_eq!(matches("aaaa", "aa"), vec![0..2, 2..4]);
        let text = "// naïve Naïve";
        let hits = matches(text, "naïve");
        assert_eq!(hits, vec![3..9, 10..16]);
        for h in &hits {
            assert_eq!(text[h.clone()].to_lowercase(), "naïve");
        }
    }

    fn code(lines: &[&str]) -> (SharedString, Vec<usize>, Arc<Vec<DiffRow>>) {
        let line = |(n, text): (usize, &&str)| DiffRow::Line {
            kind: murdock_core::review::LineKind::Context,
            old_no: Some(n as u32 + 1),
            new_no: Some(n as u32 + 1),
            text: text.to_string().into(),
            emphasis: Vec::new(),
            unpushed: false,
        };
        ("a.rs".into(), (0..lines.len()).collect(), Arc::new(lines.iter().enumerate().map(line).collect()))
    }

    #[test]
    fn stepping_wraps_round_the_matches() {
        let (path, lines, rows) = code(&["x", "x", "x"]);
        let over = Some((&path, &lines[..]));
        let mut h = Hits::default();
        assert_eq!(h.search("x", Opts::default(), over, &rows, 0).map(|h| h.row), Some(0));
        let mut step = |by| h.step(by, over, &rows).map(|h| h.row);
        assert_eq!([step(1), step(1), step(1), step(-1)], [Some(1), Some(2), Some(0), Some(2)]);
        h.at = None;
        assert_eq!(h.step(1, over, &rows).map(|h| h.row), Some(0), "from nowhere, the first");
        h.at = None;
        assert_eq!(h.step(-1, over, &rows).map(|h| h.row), Some(2), "backwards from nowhere is the last one");
        assert_eq!(Hits::default().step(1, None, &[]), None);
    }

    #[test]
    fn a_line_shown_in_part_is_searched_as_far_as_it_is_shown_and_that_is_said() {
        let line = format!("near {} far", "x".repeat(LONGEST_LINE));
        let (path, lines, rows) = code(&["near far", &line]);
        let found = |query, lines: &[usize]| {
            let mut h = Hits::default();
            h.search(query, Opts::default(), Some((&path, lines)), &rows, 0);
            (h.found.iter().map(|h| h.row).collect::<Vec<_>>(), h.in_part)
        };
        assert_eq!(found("near", &lines), (vec![0, 1], true));
        assert_eq!(found("far", &lines), (vec![0], true));
        assert_eq!(found("far", &lines[..1]), (vec![0], false));
    }

    #[test]
    fn a_fresh_query_stands_on_the_first_match_at_or_after_the_row_on_screen() {
        let (path, lines, rows) = code(&["", "x", "", "x", ""]);
        let from = |top| {
            let hit = Hits::default().search("x", Opts::default(), Some((&path, &lines)), &rows, top);
            hit.map(|h| h.row)
        };
        assert_eq!([from(0), from(2)], [Some(1), Some(3)]);
        assert_eq!(from(3), Some(3), "a match on that very row counts");
        assert_eq!(from(4), Some(1), "past the last it wraps to the first");
    }

    #[test]
    fn only_another_search_goes_to_its_match() {
        let (path, lines, rows) = code(&["x y", "x y"]);
        let over = Some((&path, &lines[..]));
        let mut h = Hits::default();
        assert!(h.search("x", Opts::default(), over, &rows, 0).is_some());
        assert!(h.search("x", Opts::default(), over, &rows, 0).is_none(), "nothing is new");
        h.step(1, over, &rows);
        let again = Arc::new(rows.to_vec());
        assert!(h.search("x", Opts::default(), over, &again, 0).is_none(), "the same rows, laid out anew");
        assert_eq!(h.at, Some(1));
        assert!(h.search("y", Opts::default(), over, &again, 0).is_some());
        let case = Opts { case: true, ..Opts::default() };
        assert!(h.search("y", case, over, &again, 0).is_some(), "a flipped toggle is a fresh search");
        let other = "b.rs".into();
        assert!(h.search("y", case, Some((&other, &lines)), &again, 0).is_some(), "so is another file");
    }

    proptest::proptest! {
        /// Law: what is found in a comment, and in what order, is what its words hold, however narrow it is drawn.
        /// Each match is marked whole, on every row it goes over, and is one match to step to.
        /// Prove it rejects: a search of each row alone misses "rate limit" where a row ends between the two.
        #[test]
        fn a_match_is_found_wherever_the_line_wraps(
            words in proptest::collection::vec(proptest::sample::select(vec!["rate", "limit", "ratelimit", "a"]), 1..30),
            query in proptest::sample::select(vec!["rate limit", "limit", "t l", "limit a rate limit a", "ratelimit"]),
            cols in 3usize..40,
        ) {
            let said = words.join(" ");
            let (path, rows) = (SharedString::from("a.rs"), Arc::new(crate::change::tests::rows_of(&said, cols)));
            let lines: Vec<usize> = (0..rows.len()).collect();
            let mut h = Hits::default();
            h.search(query, Opts::default(), Some((&path, &lines)), &rows, 0);
            let mut before = 0;
            // Where each row begins among the letters of the comment, whose spaces a wrap may drop.
            let starts: Vec<usize> = rows.iter().map(|row| {
                let from = before;
                if line_no(row).is_none() { before += letters(row_text(row).unwrap()).count(); }
                from
            }).collect();
            let bare = |text: &str| letters(text).count();
            let holds: Vec<_> =
                matches(&said, query).into_iter().map(|r| bare(&said[..r.start])..bare(&said[..r.end])).collect();
            let found: Vec<_> = h.found.iter().map(|hit| {
                let (first, last) = (hit.parts().next().unwrap(), hit.parts().last().unwrap());
                let at = |row: usize, byte: usize| starts[row] + bare(&row_text(&rows[row]).unwrap()[..byte]);
                at(first.0, first.1.start)..at(last.0, last.1.end)
            }).collect();
            proptest::prop_assert_eq!(&found, &holds);
            for at in 0..h.found.len() {
                h.at = Some(at);
                let (all, on) = marked(&h, &rows);
                let sum = |of: &[Range<usize>]| of.iter().map(|r| r.len()).sum::<usize>();
                proptest::prop_assert_eq!(sum(&on), holds[at].len());
                proptest::prop_assert_eq!(sum(&all), sum(&holds));
            }
        }
    }

    /// The letters that are marked, as they stand in all the rows one after another, and those of the match stood on.
    fn marked(h: &Hits, rows: &[DiffRow]) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
        let (mut all, mut on) = (Vec::new(), Vec::new());
        for (row, what) in rows.iter().enumerate() {
            let text = row_text(what).unwrap_or_default();
            let bare = |r: Range<usize>| letters(&text[..r.start]).count()..letters(&text[..r.end]).count();
            let (found, current) = in_row(&h.found, h.current(), row, 0..usize::MAX);
            all.extend(found.into_iter().map(bare));
            on.extend(current.map(|(a, b)| bare(a..b)));
        }
        (all, on)
    }

    #[test]
    fn match_case_counts_case_and_off_it_does_not() {
        let case = Opts { case: true, ..Opts::default() };
        assert_eq!(matches_with("Row row ROW", "Row", case), vec![0..3]);
        assert_eq!(matches("Row row ROW", "Row").len(), 3);
    }

    #[test]
    fn whole_word_finds_member_but_not_membership() {
        let word = Opts { word: true, ..Opts::default() };
        let text = "membership member members_of a.member()";
        let hits = matches_with(text, "member", word);
        assert_eq!(hits.iter().map(|r| &text[r.clone()]).collect::<Vec<_>>(), ["member", "member"]);
        assert_eq!(hits, vec![11..17, 31..37]);
        assert_eq!(matches(text, "member").len(), 4, "off, every one is found");
    }

    #[test]
    fn a_regex_is_read_as_one_and_a_plain_query_is_not() {
        let re = Opts { regex: true, ..Opts::default() };
        assert_eq!(matches_with("fn a() fn bb()", r"fn \w+", re), vec![0..4, 7..12]);
        assert!(matches("fn a()", r"fn \w+").is_empty(), "off, the backslash is a character");
        assert_eq!(matches("a.b axb", "a.b"), vec![0..3], "off, a dot is a dot");
        assert!(matches_with("aaa", "x*", re).is_empty(), "a match of nothing lights nothing");
        assert!(Matcher::new("(", re).is_err(), "a regex that does not parse is said, not searched");
        let both = Opts { regex: true, word: true, case: true };
        assert_eq!(matches_with("Get get getter", "[Gg]et", both), vec![0..3, 4..7]);
    }
}
