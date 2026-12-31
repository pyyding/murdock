//! Where what a page holds stands once its rows are others: the page was read again, or a comment came. All that a
//! person has set on a page goes by this to where it stands now, and goes away only with what it was set on.

use crate::change::{Change, DiffRow, Stage, row_text};
use crate::find::Whose;
use crate::theme::DIFF_ROW_H;
use gpui::SharedString;
use murdock_core::review::FileStatus;
use murdock_core::review::again::{FileLine, FileMoves, LineNo};
use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

pub fn line_no(row: &DiffRow) -> Option<LineNo> {
    match row {
        DiffRow::Line { old_no, new_no, .. } => LineNo::of(*old_no, *new_no),
        _ => None,
    }
}

/// Where each file of `was` is in `now`, those from outside the change too: under its name, the one it was given since,
/// or the one the change says it has in the base.
pub struct Files(Vec<Option<usize>>);

impl Files {
    pub fn of(was: &Change, now: &Change) -> Self {
        let paths: HashMap<&str, usize> =
            now.file_list.iter().enumerate().map(|(ix, f)| (f.path.as_ref(), ix)).collect();
        let base = |c: &Change, ix: usize| {
            if c.is_outside(ix) {
                return Some(c.file_list[ix].path.to_string());
            }
            let file = c.source.as_ref()?.diff.files.get(ix)?;
            match file.status {
                FileStatus::Renamed => file.old_path.clone(),
                FileStatus::Modified | FileStatus::Deleted => Some(file.path.clone()),
                FileStatus::Added => None,
            }
        };
        let since = now.renamed_since(was);
        let mut renamed: Option<HashMap<String, usize>> = None;
        let files = was.file_list.iter().enumerate().map(|(ix, f)| {
            let since = || {
                let to = since?.get(f.path.as_ref())?.as_str();
                let free = !was.file_list.iter().any(|f| f.path.as_ref() == to);
                paths.get(to).copied().filter(|_| free)
            };
            paths.get(f.path.as_ref()).copied().or_else(since).or_else(|| {
                let renamed = renamed.get_or_insert_with(|| {
                    let there: HashSet<&str> = was.file_list.iter().map(|f| f.path.as_ref()).collect();
                    let free = |ix: &usize| !there.contains(now.file_list[*ix].path.as_ref());
                    (0..now.file_list.len())
                        .filter(free)
                        .filter_map(|ix| Some((base(now, ix)?, ix)))
                        .collect()
                });
                renamed.get(&base(was, ix)?).copied()
            })
        });
        Self(files.collect())
    }

    pub fn now(&self, file: usize) -> Option<usize> {
        self.0.get(file).copied().flatten()
    }
}

/// `None` where the rows are of the same read, whose files and line numbers are the same.
struct Again<'a> {
    was: &'a Change,
    files: Files,
    same_base: bool,
}

pub struct Moved<'a> {
    was: &'a [DiffRow],
    /// Where each file of `was` starts.
    heads: OnceCell<Vec<usize>>,
    pub now: &'a Change,
    again: Option<Again<'a>>,
    lines: RefCell<HashMap<usize, Option<Rc<FileMoves<'a>>>>>,
}

impl<'a> Moved<'a> {
    /// The rows of one read, laid out anew.
    pub fn laid(was: &'a [DiffRow], now: &'a Change) -> Self {
        Self::of(was, now, None)
    }

    /// The change was read again.
    pub fn read(was: &'a Change, now: &'a Change) -> Self {
        let again = Again { was, files: Files::of(was, now), same_base: now.same_base(was) };
        Self::of(&was.rows, now, Some(again))
    }

    fn of(was: &'a [DiffRow], now: &'a Change, again: Option<Again<'a>>) -> Self {
        Self { was, heads: OnceCell::new(), now, again, lines: RefCell::default() }
    }

    /// The page before it, which is the same one where it is only laid anew.
    pub fn before(&self) -> &'a Change {
        self.again.as_ref().map_or(self.now, |again| again.was)
    }

    fn heads(&self) -> &[usize] {
        self.heads.get_or_init(|| {
            let heads = self.was.iter().enumerate().filter(|(_, r)| matches!(r, DiffRow::File { .. }));
            heads.map(|(ix, _)| ix).collect()
        })
    }

    pub fn files(&self) -> usize {
        self.heads().len()
    }

    pub fn was_at(&self, path: &str) -> Option<usize> {
        self.heads()
            .iter()
            .position(|h| matches!(&self.was[*h], DiffRow::File { path: of, .. } if of.as_ref() == path))
    }

    pub fn file(&self, was: usize) -> Option<usize> {
        match &self.again {
            Some(again) => again.files.now(was),
            None => Some(was).filter(|f| *f < self.now.file_list.len()),
        }
    }

    /// The file a row of `was` is of.
    pub fn file_of(&self, row: usize) -> Option<usize> {
        if self.again.is_some() {
            return self.heads().partition_point(|head| *head <= row).checked_sub(1);
        }
        // The files are those there are, and to look at every row of a long diff takes a while.
        let path = |r: &'a DiffRow| if let DiffRow::File { path, .. } = r { Some(path) } else { None };
        let path = self.was[..=row].iter().rev().find_map(path)?;
        self.now.file_list.iter().position(|f| f.path == *path)
    }

    fn rows_were(&self, file: usize) -> Range<usize> {
        self.heads()[file]..self.heads().get(file + 1).copied().unwrap_or(self.was.len())
    }

    fn rows_now(&self, file: usize) -> Range<usize> {
        let head = |f: usize| self.now.file_list.get(f).map(|f| f.row);
        head(file).unwrap_or(0)..head(file + 1).unwrap_or(self.now.rows.len())
    }

    /// The lines of a file of `was` in both reads. None where the file is gone.
    pub fn lines(&self, was: usize) -> Option<Rc<FileMoves<'a>>> {
        let again = self.again.as_ref()?;
        let mut held = self.lines.borrow_mut();
        let moves = held.entry(was).or_insert_with(|| {
            let now = self.rows_now(again.files.now(was)?);
            let lines = |rows: &'a [DiffRow]| -> Vec<FileLine<'a>> { rows.iter().filter_map(line).collect() };
            let was = lines(&self.was[self.rows_were(was)]);
            Some(Rc::new(FileMoves::of(was, lines(&self.now.rows[now]), again.same_base)))
        });
        moves.clone()
    }

    /// Which line of its file it is.
    fn nth(&self, row: usize, file: usize) -> usize {
        self.was[self.heads()[file]..row].iter().filter(|r| matches!(r, DiffRow::Line { .. })).count()
    }

    /// Whether the row is no bracket that may be another one by now.
    fn sure(&self, row: usize) -> bool {
        if self.again.is_none() || !matches!(self.was[row], DiffRow::Line { .. }) {
            return true;
        }
        let file = self.file_of(row);
        file.and_then(|f| Some(self.lines(f)?.sure(self.nth(row, f)))).unwrap_or(true)
    }

    /// Where a line is, or `Err` with the row after it where it is gone.
    fn line(&self, row: usize, file: usize) -> Result<usize, Option<usize>> {
        let now = self.file(file).ok_or(None)?;
        let own = self.rows_now(now);
        let there = |no: LineNo| own.clone().find(|r| line_no(&self.now.rows[*r]) == Some(no));
        if self.again.is_none() {
            return line_no(&self.was[row]).and_then(there).ok_or(None);
        }
        let moves = self.lines(file).ok_or(None)?;
        let nth = self.nth(row, file);
        let row_of = |nth: usize| moves.now.get(nth).and_then(|line| there(line.no));
        match moves.now(nth) {
            Ok(nth) => row_of(nth).ok_or(None),
            Err(next) => Err(row_of(next)),
        }
    }

    /// Where the comment is whose head was that row. What is held is numbered anew once one of them goes.
    fn comment(&self, head: usize) -> Option<usize> {
        let DiffRow::Comment { id, .. } = &self.was[head] else { return None };
        let row = self.now.row_of(*id);
        if Stage::of(*id) != Stage::Pending {
            return row;
        }
        let (whose, rows) = (Whose::of(*id, head, self.was), &self.now.rows);
        let is = |row: &usize| match &rows[*row] {
            DiffRow::Comment { id, .. } => Whose::of(*id, *row, rows) == whose,
            _ => false,
        };
        row.filter(is).or_else(|| (0..rows.len()).find(is))
    }

    /// The row that shows now what a row of `was` did: the line, or the words of the comment.
    pub fn row(&self, row: usize) -> Option<usize> {
        let same = |now: usize| {
            let (was, is) = (&self.was[row], self.now.rows.get(now)?);
            let alike = std::mem::discriminant(was) == std::mem::discriminant(is);
            (alike && row_text(was) == row_text(is)).then_some(now)
        };
        match self.was.get(row)? {
            DiffRow::Line { .. } => self.line(row, self.file_of(row)?).ok(),
            DiffRow::Room { n, .. } => same(self.now.room()? + n),
            DiffRow::File { .. } => Some(self.rows_now(self.file(self.file_of(row)?)?).start),
            DiffRow::Comment { .. } => same(self.comment(row)?),
            DiffRow::Resolved { ids, .. } => {
                self.now.rows.iter().position(
                    |r| matches!(r, DiffRow::Resolved { ids: now, .. } if now.first() == ids.first()),
                )
            }
            DiffRow::CommentLine { .. } | DiffRow::CommentFoot { .. } => {
                let head = (0..row).rev().find(|r| matches!(self.was[*r], DiffRow::Comment { .. }))?;
                same(self.comment(head)? + row - head)
            }
            _ => None,
        }
    }

    /// The rows lit: lines of the diff each by itself, and a comment's box whole. With that gone, none.
    pub fn lit(&self, was: &HashSet<usize>) -> HashSet<usize> {
        let lines = was.iter().filter(|r| self.was.get(**r).is_some_and(|r| !r.boxed()));
        let head = |id: &SharedString| {
            self.now.rows.iter().position(|r| matches!(r, DiffRow::Hunk { id: now, .. } if now == id))
        };
        let lines = lines.filter_map(|r| match &self.was[*r] {
            DiffRow::Hunk { id, .. } => head(id),
            _ => self.row(*r),
        });
        self.now.box_lit(self.was, was).map(|rows| lines.chain(rows).collect()).unwrap_or_default()
    }

    /// How far down a list of rows now stands so that what is on the screen stays there: the row at its top, or the
    /// first under it that is surely still there. `first` goes before those, where it is on the screen. `down` is how far it
    /// stood, and `seen` how high it is.
    pub fn stands(&self, was: &[usize], now: &[usize], down: f32, seen: f32, first: Option<usize>) -> f32 {
        let top = (down / DIFF_ROW_H).floor().max(0.) as usize;
        let end = (((down + seen) / DIFF_ROW_H).ceil() as usize).max(top + 1).min(was.len());
        let shown = top.min(end)..end;
        let to = |ix: usize, row: usize| {
            let now = now.binary_search(&row).ok()?;
            Some((down + (now as f32 - ix as f32) * DIFF_ROW_H).max(0.))
        };
        let first = first.and_then(|row| was.binary_search(&row).ok()).filter(|ix| shown.contains(ix));
        let sure = shown.clone().filter(|ix| self.sure(was[*ix]));
        let mut there =
            first.into_iter().chain(sure).chain(shown.clone()).filter_map(|ix| to(ix, self.row(was[ix])?));
        if let Some(down) = there.next() {
            return down;
        }
        // None is: where the first line of them was.
        let line = shown.clone().find(|ix| matches!(self.was[was[*ix]], DiffRow::Line { .. }));
        let next = line.and_then(|ix| {
            let row = was[ix];
            to(ix, self.line(row, self.file_of(row)?).err().flatten()?)
        });
        next.unwrap_or(down)
    }

    /// The same once lines are shown under a hunk. Where the row with their button is the first on the screen, they
    /// come in its place, and what is over it says whether it moved.
    pub fn grown_under(&self, was: &[usize], now: &[usize], down: f32, seen: f32) -> f32 {
        let top = (down / DIFF_ROW_H).floor().max(0.) as usize;
        if !was.get(top).is_some_and(|row| matches!(self.was[*row], DiffRow::Hunk { .. })) {
            return self.stands(was, now, down, seen, None);
        }
        let over = |ix: usize| Some(now.binary_search(&self.row(was[ix])?).ok()? - ix);
        down + (0..top).rev().find_map(over).unwrap_or(0) as f32 * DIFF_ROW_H
    }
}

fn line(row: &DiffRow) -> Option<FileLine<'_>> {
    match row {
        DiffRow::Line { old_no, text, .. } => {
            Some(FileLine { no: line_no(row)?, old: *old_no, text: text.whole() })
        }
        _ => None,
    }
}
