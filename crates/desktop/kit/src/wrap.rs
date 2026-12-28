//! A text in letters that are all as wide as each other, in rows no wider than its box: which row a line goes on
//! to is counted and not measured, so a hundred thousand lines are wrapped in a few milliseconds.

use unicode_width::UnicodeWidthChar as _;

/// A row of the text: these bytes of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub from: usize,
    pub to: usize,
    /// Which line of the text it is, or goes on with.
    pub line: usize,
    /// How many letters further right it stands, as the line it goes on with does.
    pub hangs: usize,
}

/// How many letters wide `c` is. What a code font has no letter for comes from another, up to two wide.
pub fn wide(c: char) -> usize {
    match c {
        '\t' => 4,
        // It makes a picture of the sign before it.
        '\u{fe0f}' => 1,
        '\u{1f1e6}'..='\u{1f1ff}' => 1,
        '\u{1f000}'.. => 2,
        _ => c.width().unwrap_or(1),
    }
}

/// `text` in rows of `cols` letters at the most, parted after a space where there is one. A row that goes on with
/// a line stands as far right as that line does, where `hang` asks for it.
pub fn wrap(text: &str, cols: usize, hang: bool) -> Vec<Row> {
    let cols = cols.max(1);
    let mut rows = Vec::new();
    let mut from = 0;
    for (line, all) in text.lines().enumerate() {
        let next = from + text[from..].find('\n').map_or(text.len() - from, |at| at + 1);
        if all.len() <= cols && !all.contains('\t') {
            rows.push(Row { from, to: from + all.len(), line, hangs: 0 });
        } else {
            goes_on(all, Row { from, to: from, line, hangs: 0 }, cols, hang, &mut rows);
        }
        from = next;
    }
    rows
}

fn goes_on(all: &str, first: Row, cols: usize, hang: bool, rows: &mut Vec<Row>) {
    let air = &all[..all.len() - all.trim_start().len()];
    let hangs = if hang { air.chars().map(wide).sum::<usize>().min(cols / 2) } else { 0 };
    let plain = all.is_ascii() && !all.contains('\t');
    let (mut at, mut row) = (0, first);
    loop {
        let rest = &all[at..];
        let end = fits(rest, cols - row.hangs, plain);
        if end == rest.len() {
            return rows.push(Row { to: row.from + end, ..row });
        }
        let to = match rest[..end].rfind(' ') {
            // A space there is no room for ends the row, where nobody sees it.
            _ if rest[end..].starts_with(' ') => end + 1,
            Some(space) if !rest[..space].trim_start().is_empty() => space + 1,
            _ => end,
        };
        at += to;
        rows.push(Row { to: row.from + to, ..row });
        if at == all.len() {
            return;
        }
        row = Row { from: row.from + to, hangs, ..row };
    }
}

/// How many bytes of `text` go in `room` letters: one letter at the least.
fn fits(text: &str, room: usize, plain: bool) -> usize {
    if plain {
        return room.min(text.len());
    }
    let mut used = 0;
    let mut letters = text.char_indices().skip_while(|(at, c)| {
        used += wide(*c);
        used <= room || *at == 0
    });
    letters.next().map_or(text.len(), |(at, _)| at)
}

/// The row that byte `at` of the text is in.
pub fn row_at(rows: &[Row], at: usize) -> usize {
    rows.partition_point(|row| row.from <= at).max(1) - 1
}

/// How far down a box shows `now`, in rows `high` now, for the words it showed at `y` to be there still. `down` is
/// how far down it showed `was`, in rows that were `was_high`.
pub fn after((was, was_high): (&[Row], f32), (now, high): (&[Row], f32), down: f32, y: f32) -> f32 {
    let at = f64::from(down + y) / f64::from(was_high);
    let n = (at.max(0.) as usize).min(was.len().saturating_sub(1));
    let Some(row) = was.get(n) else { return down };
    // Of the height of a row as of the letters in it: no step of many loses a part of one.
    let part = at - n as f64;
    let byte = row.from as f64 + part.clamp(0., 1.) * (row.to - row.from) as f64;
    let m = if part < 1. { row_at(now, byte as usize) } else { row_at(now, row.from) };
    let to = &now[m];
    let into = match to.to - to.from {
        0 => part,
        _ if row.from == row.to || !(0. ..1.).contains(&part) => part,
        long => (byte - to.from as f64) / long as f64,
    };
    ((m as f64 + into) * f64::from(high) - f64::from(y)) as f32
}
