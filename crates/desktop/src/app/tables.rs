use super::{Load, Main};
use crate::change::Change;
use crate::field::Outside as _;
use crate::rule::{Parts, Ruled as _, Side};
use crate::typo::{Size, Typeset};
use crate::{
    field::{InputEvent, TextField},
    icon::Icon,
    select,
    theme::Theme,
    ui::{Modal, button, large_card, modal_large},
};
use gpui::prelude::*;
use gpui::{
    ClickEvent, Context, Div, Entity, FontWeight, MouseButton, Pixels, Point, SharedString, Subscription,
    TextAlign, Window, div, px, relative,
};
use murdock_core::forge::Tracker;

use crate::inline::Prose;
use crate::markdown::{Align, Table};
use crate::select::{Said, Tie};

/// A table's text: a step under the body's 15, in the text colour.
const CELL_FONT: f32 = crate::theme::FONT_UI;
/// The air round a cell's text.
const CELL_X: f32 = 12.;
const CELL_Y: f32 = 6.;
/// What a cell takes beside its text: that on each side and the rule between columns.
const CELL_PAD: f32 = 2. * CELL_X + 1.;
/// The most text a column asks for on one line, so a sentence wraps before it takes the table.
const NATURAL_MAX: f32 = 360.;
/// A body cell under this much text (a number with its unit, a name) is never broken.
const SHORT: f32 = 7. * CELL_FONT;
/// The text a column keeps when even its words do not fit and one breaks inside.
const LEAST: f32 = 96.;
/// The most text a column gets in a table that scrolls anyway, and the most one word or a heading's
/// three lines may ask for: a longer word (a hash, an address) breaks inside.
const EASY_MAX: f32 = 240.;
/// The most lines a heading takes in a table that fits its place.
const HEAD_LINES: usize = 3;
/// Under this a table is narrower than its own buttons, which then start at its left edge.
const BAR_ROOM: f32 = 200.;
/// The grid's own border, which its columns stand inside.
const BORDER: f32 = 2.;
const KEPT_MOST: usize = 256;
/// How far the buttons of a table on the page stand above its top edge.
const BAR_OVER: f32 = 20.;

pub(super) struct TableCell {
    nth: usize,
    row: usize,
    col: usize,
    /// The cell's text when it was opened: only another text is saved.
    was: String,
    input: Entity<TextField>,
    _events: Subscription,
}

#[cfg(test)]
impl TableCell {
    /// What a person would type over the cell's text.
    pub(super) fn write(&self, text: &str, cx: &mut gpui::App) {
        self.input.update(cx, |input, cx| input.set_text(text, cx));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TableOp {
    AddRow,
    AddColumn,
    RowAbove(usize),
    RowBelow(usize),
    ColumnLeft(usize),
    ColumnRight(usize),
    DeleteRow(usize),
    DeleteColumn(usize),
}

impl TableOp {
    fn apply(self, rows: &mut Vec<Vec<String>>, align: &mut Vec<Align>) {
        let n = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
        for r in rows.iter_mut() {
            r.resize(n, String::new());
        }
        align.resize(n, Align::Left);
        let blank = vec![String::new(); n];
        let insert_column = |rows: &mut Vec<Vec<String>>, align: &mut Vec<Align>, at: usize| {
            let at = at.min(n);
            for r in rows.iter_mut() {
                r.insert(at, String::new());
            }
            align.insert(at, Align::Left);
        };
        match self {
            TableOp::AddRow => rows.push(blank),
            TableOp::AddColumn => insert_column(rows, align, n),
            TableOp::RowAbove(r) => rows.insert(r.max(1).min(rows.len()), blank),
            TableOp::RowBelow(r) => rows.insert((r + 1).min(rows.len()), blank),
            TableOp::ColumnLeft(c) => insert_column(rows, align, c),
            TableOp::ColumnRight(c) => insert_column(rows, align, c + 1),
            TableOp::DeleteRow(r) if r > 0 && r < rows.len() => {
                rows.remove(r);
            }
            TableOp::DeleteRow(_) => {}
            TableOp::DeleteColumn(c) if n > 1 && c < n => {
                for r in rows.iter_mut() {
                    r.remove(c);
                }
                align.remove(c);
            }
            TableOp::DeleteColumn(_) => {}
        }
    }
}

/// What one column asks for, each with the cell's padding in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Col {
    /// Its widest cell on one line.
    line: f32,
    /// The same, up to `NATURAL_MAX`: past it a sentence wraps while other columns still lack room.
    natural: f32,
    /// Its longest word, which no line breaks, and its heading in `HEAD_LINES` lines.
    word: f32,
    /// What it can be pressed to when the words do not fit: a long word then breaks inside, and the
    /// heading keeps its `HEAD_LINES` lines.
    least: f32,
    /// What it gets in a table that scrolls anyway: body cells on one line, the heading on two.
    easy: f32,
}

/// A text's width as a column's: a whole point over what was measured, since layout rounds and a
/// hair short would wrap a word, and the cell's padding.
fn pad(text: f32) -> f32 {
    text.ceil() + 1. + CELL_PAD
}

impl Col {
    /// From the text's own widths: the heading's and the body's widest line and longest word, and
    /// `lines`, the least width that sets the heading in `HEAD_LINES` lines.
    fn of(head: (f32, f32), lines: f32, body: (f32, f32)) -> Self {
        let head_least = pad(lines.min(EASY_MAX));
        let word = head_least.max(pad(body.1.min(EASY_MAX)));
        let line = pad(head.0.max(body.0)).max(word);
        let natural = pad(head.0.max(body.0).min(NATURAL_MAX)).max(word);
        let easy = pad(body.0.max(head.0 / 2.).min(EASY_MAX)).clamp(word, natural);
        Col { line, natural, word, least: head_least.max(word.min(pad(LEAST))), easy }
    }
}

/// How a table's columns share its place.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Shared {
    pub widths: Vec<f32>,
    /// The columns do not fit, so the table scrolls inside itself.
    pub scrolls: bool,
}

impl Shared {
    pub fn total(&self) -> f32 {
        self.widths.iter().sum()
    }
}

/// Each column's width in a place `room` wide: the first of these that fits.
/// 1. Every cell on one line, and the table is narrower than its place.
/// 2. Sentences wrap: each column its natural width, and what is left goes to the columns that
///    wrap, by how much each still lacks to its one line.
/// 3. Every word whole: each column its longest word, and what is left shared by how much each
///    still lacks to its natural width, as a browser shares a table.
/// 4. Columns pressed to their least: the long words give way and break inside.
/// 5. Nothing fits: easy widths, and the table scrolls inside itself. It is not pressed first: a
///    table that must scroll anyway reads better with whole cells.
///
/// In all but the last a heading takes `HEAD_LINES` lines at most.
pub(super) fn share(cols: &[Col], room: f32) -> Shared {
    let sum = |of: fn(&Col) -> f32| cols.iter().map(of).sum::<f32>();
    let (line, natural) = (sum(|c| c.line), sum(|c| c.natural));
    let (word, least) = (sum(|c| c.word), sum(|c| c.least));
    // Whole points only, rounded down, so the columns never add up to more than the room.
    let between = |from: fn(&Col) -> f32, to: fn(&Col) -> f32, low: f32, high: f32| {
        let part = ((room - low) / (high - low)).clamp(0., 1.);
        cols.iter().map(|c| from(c) + (part * (to(c) - from(c))).floor()).collect()
    };
    let (widths, scrolls) = if line <= room {
        (cols.iter().map(|c| c.line).collect(), false)
    } else if natural <= room {
        (between(|c| c.natural, |c| c.line, natural, line), false)
    } else if word <= room {
        (between(|c| c.word, |c| c.natural, word, natural), false)
    } else if least <= room {
        (between(|c| c.least, |c| c.word, least, word), false)
    } else {
        (cols.iter().map(|c| c.easy).collect(), true)
    };
    Shared { widths, scrolls }
}

/// What a table's text was worked out to, once for each text and kept: a frame only shares the
/// room out.
struct Kept {
    cols: Vec<Col>,
    /// The heading's cells and then each row's, with the links in them found.
    cells: Vec<Vec<Prose>>,
    /// For the columns' widths it was last drawn in: the text of each cell that wraps in a column
    /// set to the right or the middle, with its rows parted by line breaks (`select::broken`).
    set: std::cell::RefCell<(Vec<f32>, std::rc::Rc<Set>)>,
}

type Set = std::collections::HashMap<(usize, usize), gpui::SharedString>;

impl Kept {
    fn set(&self, tb: &Table, widths: &[f32], cx: &gpui::App) -> std::rc::Rc<Set> {
        let mut kept = self.set.borrow_mut();
        if kept.0 != widths {
            // A shaper of its own, let go again: one that stays keeps every line it ever laid out.
            let shaper = gpui::WindowTextSystem::new(cx.text_system().clone());
            let mut set = Set::new();
            for (c, w) in widths.iter().enumerate() {
                if matches!(tb.align.get(c), None | Some(Align::Left)) {
                    continue;
                }
                // The first column has no rule at its left.
                let room = w - CELL_PAD + if c == 0 { 1. } else { 0. };
                for (r, row) in self.cells.iter().enumerate() {
                    let weight = if r == 0 { HEAD_WEIGHT } else { FontWeight::NORMAL };
                    let text = row.get(c).and_then(|p| select::broken(p, CELL_FONT, weight, &shaper, room));
                    set.extend(text.map(|text| ((r, c), text)));
                }
            }
            *kept = (widths.to_vec(), std::rc::Rc::new(set));
        }
        kept.1.clone()
    }
}

fn kept(tb: &Table, tracker: Option<&Tracker>, cx: &gpui::App) -> std::rc::Rc<Kept> {
    use std::hash::{Hash, Hasher};
    thread_local! {
        static KEPT: std::cell::RefCell<std::collections::HashMap<u64, std::rc::Rc<Kept>>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    let mut key = std::collections::hash_map::DefaultHasher::new();
    let align: Vec<u8> = tb.align.iter().map(|a| *a as u8).collect();
    (&tb.raw, align, crate::theme::mono(), tracker.map(|t| &t.url)).hash(&mut key);
    let key = key.finish();
    if let Some(kept) = KEPT.with_borrow(|k| k.get(&key).cloned()) {
        return kept;
    }
    // A shaper of its own: the window's is not at hand where a table is built, and this runs once.
    let shaper = gpui::WindowTextSystem::new(cx.text_system().clone());
    let widest = |cells: &mut dyn Iterator<Item = (f32, f32)>| {
        cells.fold((0f32, 0f32), |a, b| (a.0.max(b.0), a.1.max(b.1)))
    };
    let cols = (0..tb.columns())
        .map(|c| {
            let head = tb.head.get(c).map(|p| select::asks(p, CELL_FONT, HEAD_WEIGHT, &shaper));
            let head = head.unwrap_or_default();
            let body = widest(&mut tb.rows.iter().filter_map(|r| r.get(c)).map(|p| {
                let asked = select::asks(p, CELL_FONT, FontWeight::NORMAL, &shaper);
                (asked.line, if asked.line <= SHORT { asked.line } else { asked.word() })
            }));
            Col::of((head.line, head.word()), head.in_lines(HEAD_LINES), body)
        })
        .collect();
    let linked = |row: &Vec<Prose>| row.iter().map(|p| p.clone().linked(tracker)).collect();
    let cells = std::iter::once(&tb.head).chain(&tb.rows).map(linked).collect();
    let kept = std::rc::Rc::new(Kept { cols, cells, set: Default::default() });
    KEPT.with_borrow_mut(|k| {
        if k.len() >= KEPT_MOST {
            k.clear();
        }
        k.insert(key, kept.clone());
    });
    kept
}

const HEAD_WEIGHT: FontWeight = FontWeight::MEDIUM;

/// Every column wide enough for its cells on one line: a table where nothing bounds it.
pub(crate) fn natural(tb: &Table, cx: &gpui::App) -> Vec<f32> {
    share(&kept(tb, None, cx).cols, f32::INFINITY).widths
}

/// How a table is drawn where it stands.
pub(super) struct Place<'a> {
    pub editable: bool,
    /// Filling the window, where it scrolls both ways and every column has its one line.
    pub full: bool,
    /// The width of the column it stands in, or of the window it fills; `None` where nothing says, and it is as
    /// wide as it asks.
    pub room: Option<f32>,
    /// How many times as large its letters are as they are by themselves.
    pub letters: f32,
    /// Where a task's key in a cell leads.
    pub tracker: Option<&'a Tracker>,
    /// What the table stands on, which its edge fades into where it scrolls.
    pub ground: crate::scroll::Ground,
    /// What its cells are read and selected with, and the part and the item of it the table is.
    pub within: select::Within<'a>,
    pub at: (usize, usize),
}

impl Main {
    /// The table that fills the window, as its text says it now.
    fn full_table(&self, c: &Change) -> Option<Table> {
        let (of, nth) = self.editing.table_full.drawn()?;
        let document = match of {
            Some(piece) => Some(self.document(piece)?),
            None => None,
        };
        let blocks = document.as_deref().map_or(c.description.blocks(), Vec::as_slice);
        blocks.iter().find_map(|b| match b {
            crate::markdown::Block::Table { table, .. } if table.nth == *nth => Some(table.clone()),
            _ => None,
        })
    }

    /// Closes the table that fills the window once its text no longer holds it. Before every frame.
    pub(super) fn follow_table_full(&mut self, cx: &mut Context<Self>) {
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        if self.editing.table_full.is_some() && self.full_table(c).is_none() {
            self.close_table_full(cx);
        }
    }

    pub(super) fn table_full_screen(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Modal> {
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        let tb = self.full_table(c)?;
        let (nth, described) = (tb.nth, matches!(self.editing.table_full.drawn(), Some((None, _))));
        let editable = described && Self::pr_text_editable(c);
        let tracker = c.pr.as_ref().and_then(|p| p.tracker.as_ref()).filter(|_| described);
        let card = large_card(t)
            .id("md-table-full")
            .flex()
            .flex_col()
            .size_full()
            .p(px(super::diff::DIFF_PAD))
            .child(self.editing.table_view(
                &tb,
                Place {
                    editable,
                    full: true,
                    room: Some(
                        self.reading.window_w - 4. * super::home::SHEET_GAP - 2. * super::diff::DIFF_PAD,
                    ),
                    letters: 1.,
                    tracker,
                    ground: crate::scroll::Ground::of(t.background),
                    within: select::Within {
                        column: select::column::table(nth),
                        sel: self.code.selection.as_ref(),
                        on: &self.on_select(cx),
                    },
                    at: (0, 0),
                },
                t,
                cx,
            ));
        let room = |d: gpui::Div| {
            d.p(px(super::home::SHEET_GAP * 2.))
                // The top row stays clear: macOS draws its traffic lights there, over anything
                // the app puts under them.
                .pt(px(crate::theme::STRIP_H))
        };
        Some(modal_large(t, card, crate::layer::DIALOG).room(room))
    }

    pub(super) fn close_table_full(&mut self, cx: &mut Context<Self>) {
        self.editing.table_cell = None;
        self.editing.table_full.shut();
        crate::frames::notify(cx);
    }

    pub(super) fn edit_cell(
        &mut self,
        nth: usize,
        row: usize,
        col: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_cell(None, cx);
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        if !Self::pr_text_editable(c) {
            return;
        }
        let text = c
            .description
            .blocks()
            .iter()
            .find_map(|b| match b {
                crate::markdown::Block::Table { table, .. } if table.nth == nth => {
                    Some(table.raw.get(row).and_then(|r| r.get(col)).cloned().unwrap_or_default())
                }
                _ => None,
            })
            .unwrap_or_default();
        let input = cx.new(|cx| {
            // Bare and on as many lines as its text takes in the cell's width, as the text it stands
            // for was: opening a cell moves nothing. Enter still ends it, as in a field of one line.
            let mut input = TextField::new("", cx).bare().submit_on_enter();
            input.set_text(&text, cx);
            input
        });
        let events = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Submit => this.commit_cell(Some((1, 0)), window, cx),
            InputEvent::Cancel => this.cancel_cell(cx),
            _ => {}
        });
        window.focus(&input.read(cx).focus_handle.clone(), cx);
        self.editing.table_cell = Some(TableCell { nth, row, col, was: text, input, _events: events });
        crate::frames::notify(cx);
    }

    pub(super) fn cancel_cell(&mut self, cx: &mut Context<Self>) {
        if self.editing.table_cell.take().is_some() {
            crate::frames::notify(cx);
        }
    }

    /// Save the cell being edited, then edit the one `by` away from it, if there is one.
    fn commit_cell(&mut self, by: Option<(isize, isize)>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((nth, row, col)) = self.save_cell(by, cx) {
            self.edit_cell(nth, row, col, window, cx);
        }
    }

    /// Save the cell being edited, and say which cell `by` away from it is next.
    fn save_cell(
        &mut self,
        by: Option<(isize, isize)>,
        cx: &mut Context<Self>,
    ) -> Option<(usize, usize, usize)> {
        let cell = self.editing.table_cell.take()?;
        let (nth, row, col) = (cell.nth, cell.row, cell.col);
        let text = cell.input.read(cx).text(cx).trim().to_string();
        // Writing a table back sets its columns in line, so the description as a whole says nothing
        // of whether this cell was changed.
        let changed = text != cell.was.trim();
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        let written = super::composer::written_description(c);
        let mut size = (0, 0);
        let out = crate::markdown::edit_table(&written, nth, |rows, _| {
            if changed && let Some(slot) = rows.get_mut(row) {
                if slot.len() <= col {
                    slot.resize(col + 1, String::new());
                }
                slot[col] = text.clone();
            }
            size = (rows.len(), rows.iter().map(Vec::len).max().unwrap_or(0));
        });
        match out {
            Some(new) if changed && new != written => self.save_description(new, cx),
            None if changed => {
                self.answer("that table is not in the description as written; open it to edit")
            }
            _ => {}
        }
        let next = by.and_then(|(dr, dc)| {
            let (r, c) = (row as isize + dr, col as isize + dc);
            (r >= 0 && c >= 0 && (r as usize) < size.0 && (c as usize) < size.1)
                .then_some((r as usize, c as usize))
        });
        if next.is_none() {
            crate::frames::notify(cx);
        }
        next.map(|(r, c)| (nth, r, c))
    }

    pub(super) fn table_op(&mut self, nth: usize, op: TableOp, cx: &mut Context<Self>) {
        self.editing.table_cell = None;
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        if !Self::pr_text_editable(c) {
            return;
        }
        tracing::info!(target: "murdock::ui", "table {nth}: {op:?}");
        match crate::markdown::edit_table(&super::composer::written_description(c), nth, |rows, align| {
            op.apply(rows, align)
        }) {
            Some(text) => self.save_description(text, cx),
            None => self.answer("that table is not in the description as written; open it to edit"),
        }
        crate::frames::notify(cx);
    }

    fn table_menu(
        &mut self,
        nth: usize,
        row: usize,
        col: usize,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use super::menu::MenuAct::Table as T;
        let mut items: Vec<(SharedString, super::menu::MenuAct)> = Vec::new();
        if row > 0 {
            items.push(("Insert row above".into(), T(nth, TableOp::RowAbove(row))));
        }
        items.push(("Insert row below".into(), T(nth, TableOp::RowBelow(row))));
        items.push(("Insert column left".into(), T(nth, TableOp::ColumnLeft(col))));
        items.push(("Insert column right".into(), T(nth, TableOp::ColumnRight(col))));
        if row > 0 {
            items.push(("Delete row".into(), T(nth, TableOp::DeleteRow(row))));
        }
        items.push(("Delete column".into(), T(nth, TableOp::DeleteColumn(col))));
        self.raise_menu(at, items, window, cx);
        crate::frames::notify(cx);
    }
}

/// What a cell copies. A row of them copies as a row of a sheet, so a break in one copies as a space.
fn cell_said(p: &Prose, row: usize, col: usize) -> Said {
    let tie = match (row, col) {
        (0, 0) => Tie::Apart,
        (_, 0) => Tie::Line,
        _ => Tie::Cell,
    };
    Said { tie, ..p.text.replace('\n', " ").into() }
}

impl super::state::Editing {
    pub(super) fn table_view(&self, tb: &Table, place: Place<'_>, t: &Theme, cx: &mut Context<Main>) -> Div {
        let Place { editable, full, room, letters: k, tracker, ground, within, at } = place;
        let nth = tb.nth;
        let stands_in = room.unwrap_or(f32::INFINITY);
        let room = if full { f32::INFINITY } else { stands_in - BORDER };
        let kept = kept(tb, tracker, cx);
        // Shared as in letters of their own size, and drawn as many times as large.
        let mut shared = share(&kept.cols, room / k);
        let set = kept.set(tb, &shared.widths, cx);
        shared.widths.iter_mut().for_each(|w| *w *= k);
        let columns = tb.columns();
        let editing =
            self.table_cell.as_ref().filter(|e| e.nth == nth).map(|e| (e.row, e.col, e.input.clone()));
        let rows = kept.cells.iter().enumerate().map(|(r, row)| {
            let head = r == 0;
            div()
                .flex()
                .flex_shrink_0()
                .when(r > 0, |d| d.rule(Side::Top, Parts::InCard, t.border))
                .when(head, |d| d.bg(t.surface).font_weight(HEAD_WEIGHT))
                .children(shared.widths.iter().enumerate().map(|(c, w)| {
                    let here = editing.as_ref().filter(|(er, ec, _)| *er == r && *ec == c);
                    let align = match tb.align.get(c) {
                        Some(Align::Center) => TextAlign::Center,
                        Some(Align::Right) => TextAlign::Right,
                        _ => TextAlign::Left,
                    };
                    let cell = div()
                        .id(SharedString::from(format!("md-cell-{nth}-{r}-{c}-{full}")))
                        .debug_selector(move || format!("cell-{nth}-{r}-{c}"))
                        .w(px(*w))
                        .flex_shrink_0()
                        .flex()
                        .when(c > 0, |d| d.rule(Side::Left, Parts::InCard, t.border))
                        .text_color(t.text);
                    let padded = move |d: Div| {
                        // A cell on one line is moved to its edge; one that wraps fills the cell, and
                        // each of its rows keeps to that edge.
                        let d = d.flex().flex_1().min_w_0().px(px(CELL_X * k)).py(px(CELL_Y * k));
                        d.map(|d| match align {
                            TextAlign::Left => d,
                            TextAlign::Center => d.justify_center(),
                            TextAlign::Right => d.justify_end(),
                        })
                    };
                    let parted = set
                        .get(&(r, c))
                        .zip(row.get(c))
                        .map(|(text, p)| Prose { text: text.clone(), ..p.clone() });
                    let drawn = |within: select::Within, open: Option<super::Handler<()>>| {
                        parted.as_ref().or(row.get(c)).map(|p| {
                            select::written_in(
                                select::Set {
                                    around: |text: Div| padded(div()).child(text.min_w_0()),
                                    align,
                                    lit: select::Lit::default(),
                                },
                                t,
                                within,
                                (select::Place::new(at.0, at.1, r * columns + c), cell_said(p, r, c)),
                                p,
                                open,
                            )
                        })
                    };
                    let cell = match here {
                        Some((_, _, input)) => {
                            // grid: the library's field keeps 10 px free at its right for the caret;
                            // given back, its lines wrap where the cell's text did.
                            let field = div().flex_1().min_w_0().mr(px(-10.)).child(input.clone());
                            // What the cell showed lies unseen over the field, taking no width, and
                            // holds the row's height: a source shorter than what it draws, as one
                            // with a `<br>`, would let the row fall.
                            let unseen =
                                select::Within { column: select::Column("unseen", 0), sel: None, ..within };
                            let held = div().flex().flex_none().w_full().ml(relative(-1.)).invisible();
                            return cell
                                .relative()
                                .bg(t.editor)
                                // not a menu: the press that leaves a cell is also for what it lands on.
                                .on_press_outside(
                                    cx.listener(|this, _, window, cx| this.commit_cell(None, window, cx)),
                                )
                                .child(padded(div()).child(field))
                                .child(held.children(drawn(unseen, None)))
                                // The open cell's ring lies over it and takes no room.
                                .child(div().absolute().inset_0().border_1().border_color(t.border_focused))
                                .into_any_element();
                        }
                        None => {
                            // A press anywhere in the cell opens it, and a drag over it selects.
                            let open = editable.then(|| {
                                let me = cx.entity();
                                std::sync::Arc::new(move |_: &(), window: &mut Window, cx: &mut gpui::App| {
                                    me.update(cx, |this, cx| this.edit_cell(nth, r, c, window, cx))
                                }) as super::Handler<()>
                            });
                            cell.children(drawn(within, open))
                        }
                    };
                    if !editable {
                        return cell.into_any_element();
                    }
                    cell.cursor_text()
                        .hover(|s| s.bg(t.element_hover))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.edit_cell(nth, r, c, window, cx)
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.table_menu(nth, r, c, ev.position, window, cx)
                            }),
                        )
                        .into_any_element()
                }))
        });
        let grid = div()
            .flex()
            .flex_col()
            .w(px(shared.total() + BORDER))
            .flex_shrink_0()
            .rounded_md()
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .children(rows);
        let scroller = div().id(SharedString::from(format!("md-table-{nth}-{full}")));
        let scroller = match full {
            true => {
                let runs_on = shared.total() + BORDER > stands_in;
                crate::scroll::both(scroller).runs_on(runs_on).flex_1().min_h_0()
            }
            false => crate::scroll::x(scroller).fading(ground, shared.scrolls),
        }
        .w_full()
        .type_grown(Size::Body, k)
        // A whole number of points, as the field of an open cell rounds its own: half a point
        // more a line and opening a cell moves what is under it.
        .line_height(px((crate::theme::FONT_UI * 1.5).round() * k))
        .child(grid);
        let column = within.column;
        let bar_button =
            |id: &'static str, label: &'static str, icon: Icon, tip_text: &'static str, op: TableOp| {
                button(SharedString::from(format!("{id}-{nth}-{full}")), label)
                    .icon(icon)
                    .small()
                    .tooltip(tip_text)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.table_op(nth, op, cx)))
            };
        let group: SharedString = format!("md-table-group-{nth}-{full}").into();
        let mut bar = div()
            .flex()
            .items_center()
            .gap_1()
            // harmless: a row or column more, or the table larger.
            .when(!full, |d| d.invisible().group_hover(group.clone(), |s| s.visible()));
        if full {
            bar = bar.child(div().text_color(t.text).font_weight(FontWeight::MEDIUM).child(
                crate::select::label(format!("Table · {} rows × {} columns", tb.rows.len(), tb.columns())),
            ));
            bar = bar.child(div().flex_1());
        }
        if editable {
            bar = bar
                .child(bar_button("md-add-row", "Row", Icon::Plus, "Add a row at the end", TableOp::AddRow))
                .child(bar_button(
                    "md-add-col",
                    "Column",
                    Icon::Plus,
                    "Add a column at the right",
                    TableOp::AddColumn,
                ));
        }
        bar = match full {
            false => bar.child(
                button(SharedString::from(format!("md-table-expand-{nth}")), "")
                    .icon(Icon::Expand)
                    .small()
                    .tooltip("Open the table filling the window")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.editing.table_full.open((this.reading.piece_read_in(column), nth));
                        crate::frames::notify(cx);
                    })),
            ),
            true => bar.child(
                button("md-table-close", "")
                    .icon(Icon::Shrink)
                    .small()
                    .shortcut("back")
                    .tooltip("Back to the page")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_table_full(cx))),
            ),
        };
        let table = div().group(group).relative().flex().flex_col();
        let drawn = div().debug_selector(move || format!("table-{nth}")).flex().flex_col().child(scroller);
        let wide = shared.total() + BORDER;
        match full {
            true => {
                let drawn = drawn.flex_1().min_h_0();
                table.w_full().gap_1().flex_1().min_h_0().child(bar.w_full()).child(drawn)
            }
            // As wide as its grid, so the pointer is on it only over the table itself, and where its buttons
            // stand: what brings them up reaches over all of them, or they would go as the pointer comes to
            // them. They stand on its top edge, hold no room open above it, and reach into it no further than
            // the heading's own padding.
            // The box round it all is the table's alone, for whoever draws it to give a margin.
            false => div().flex().flex_col().child(
                table
                    .w(px(wide.max(BAR_ROOM)))
                    .max_w_full()
                    .mt(px(-BAR_OVER))
                    .pt(px(BAR_OVER))
                    .child(drawn.w(px(wide)).max_w_full())
                    .child(
                        bar.absolute()
                            .debug_selector(move || format!("table-bar-{nth}"))
                            // grid: a button's 22 and the bar's 2 round it, 6 of them inside the table.
                            .top_0()
                            .map(|bar| if shared.total() < BAR_ROOM { bar.left_0() } else { bar.right_1() })
                            .rounded_md()
                            .bg(t.background)
                            .p_0p5(),
                    ),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The review of 2026-12-18: an address in a cell was plain text, and one in a paragraph a link.
    #[gpui::test]
    fn an_address_in_a_cell_is_a_link(cx: &mut gpui::TestAppContext) {
        let text = "| What | Where |\n|---|---|\n| docs | https://example.invalid/b |\n";
        let Some(crate::markdown::Block::Table { table, .. }) =
            crate::markdown::blocks(text).into_iter().next()
        else {
            panic!("a table is read")
        };
        let kept = cx.update(|cx| kept(&table, None, cx));
        assert!(kept.cells[1][0].links.is_empty(), "a word is no link");
        let to: Vec<&str> = kept.cells[1][1].links.iter().map(|(_, to)| to.as_ref()).collect();
        assert_eq!(to, ["https://example.invalid/b"]);
    }

    /// A cell that wraps in a column set to the right or the middle is drawn with a break at each
    /// wrap, so no row ends in a space that gpui would count; a column at the left is left alone.
    #[gpui::test]
    fn a_wrapped_cell_set_right_ends_its_rows_without_a_space(cx: &mut gpui::TestAppContext) {
        let text = "| Monthly active Workspaces | Monthly active Workspaces |\n|---|--:|\n| a | 1 |\n";
        let Some(crate::markdown::Block::Table { table, .. }) =
            crate::markdown::blocks(text).into_iter().next()
        else {
            panic!("a table is read")
        };
        // Every letter is 7.8 wide here: 120 less the cell's own 25 takes twelve.
        let set = cx.update(|cx| kept(&table, None, cx).set(&table, &[120., 120.], cx));
        assert_eq!(set.get(&(0, 1)).map(|t| t.as_ref()), Some("Monthly\nactive\nWorkspaces"));
        assert_eq!(set.len(), 1, "the left column and the cells on one line are as they were: {set:?}");
    }

    fn grid() -> (Vec<Vec<String>>, Vec<Align>) {
        let rows = vec![vec!["a".into(), "b".into()], vec!["1".into(), "2".into()]];
        (rows, vec![Align::Left, Align::Right])
    }

    #[test]
    fn rows_and_columns_go_in_beside_the_cell_and_the_header_stays() {
        let (mut rows, mut align) = grid();
        TableOp::RowAbove(0).apply(&mut rows, &mut align);
        assert_eq!(rows[0], ["a", "b"], "nothing goes above the header");
        assert_eq!(rows[1], ["", ""]);
        TableOp::ColumnLeft(1).apply(&mut rows, &mut align);
        assert_eq!(rows[0], ["a", "", "b"]);
        assert_eq!(align, [Align::Left, Align::Left, Align::Right], "a column keeps its alignment");
        TableOp::DeleteRow(0).apply(&mut rows, &mut align);
        assert_eq!(rows.len(), 3, "the header is not deleted");
        TableOp::DeleteColumn(1).apply(&mut rows, &mut align);
        assert_eq!(rows[0], ["a", "b"]);
        TableOp::AddRow.apply(&mut rows, &mut align);
        TableOp::AddColumn.apply(&mut rows, &mut align);
        assert_eq!((rows.len(), rows[0].len()), (4, 3));
    }

    #[test]
    fn the_last_column_stays() {
        let (mut rows, mut align) = (vec![vec!["a".into()]], vec![Align::Left]);
        TableOp::DeleteColumn(0).apply(&mut rows, &mut align);
        assert_eq!(rows, [["a"]]);
    }

    // Law: a table's columns are shared out by the first of five steps that fits its place; a table
    //   scrolls inside itself only when its columns cannot be pressed into it; and in a table that
    //   does not scroll a heading takes three lines at most.
    // Source: decided 2026-12-18, as a table of three columns showed two and a half here and
    //   all three on Bitbucket; the review
    //   of that day, 4 and 5 (a heading on five lines, a hash that took the table, a sentence wrapped
    //   beside empty room).
    // Domain: any columns and any place. Held apart: what the text system measures (`select::asks`,
    //   under `a_column_of_numbers_is_measured_in_the_figures_it_is_drawn_in`), and how gpui wraps a
    //   cell it is given a width for.
    // Reference: the rule as `share`'s own comment states it, each clause checked on its own.
    // Production path: `share`, from `table_view` wherever a description draws a table.
    // Prove it rejects: `a_rule_that_squeezes_or_scrolls_too_soon_is_caught`.
    use proptest::prelude::*;

    /// What a text system could say of one column: for the heading and the body a line and a
    /// longest word no longer than it, and the width that sets the heading in three lines, which
    /// is between its longest word and its line and no more than a third of the line over the word.
    type Asked = ((f32, f32), f32, (f32, f32));

    fn asked() -> impl Strategy<Value = Asked> {
        let text = prop_oneof![
            3 => (0f32..90., 0f32..1.),
            4 => (20f32..400., 0f32..1.),
            2 => (300f32..2000., 0f32..1.),
        ];
        (text.clone(), 0f32..1., text).prop_map(|(head, lines, body)| {
            let said = |(line, part): (f32, f32)| (line, line * part);
            let head = said(head);
            (head, (head.1 + lines * head.0 / 3.).min(head.0), said(body))
        })
    }

    fn col() -> impl Strategy<Value = Col> {
        asked().prop_map(|(head, lines, body)| Col::of(head, lines, body))
    }

    fn cols() -> impl Strategy<Value = Vec<Col>> {
        proptest::collection::vec(col(), 1..14)
    }

    /// Any place a table can stand in, with the widths the windows really give weighted in.
    fn room() -> impl Strategy<Value = f32> {
        prop_oneof![2 => 40f32..2400., 1 => 300f32..800., 1 => Just(crate::page::PROSE_W - BORDER)]
    }

    /// What breaks the law for `cols` in `room`, by the rule as it is written down.
    fn broken(cols: &[Col], room: f32, got: &Shared) -> Option<String> {
        let sum = |of: fn(&Col) -> f32| cols.iter().map(of).sum::<f32>();
        // The shares are whole points rounded down; float sums of them may be a hair off.
        let hair = 0.01;
        if got.widths.len() != cols.len() {
            return Some(format!("{} widths for {} columns", got.widths.len(), cols.len()));
        }
        if got.scrolls != (sum(|c| c.least) > room) {
            return Some(format!("scrolls {} with least {} in {room}", got.scrolls, sum(|c| c.least)));
        }
        if got.scrolls {
            return (got.widths != cols.iter().map(|c| c.easy).collect::<Vec<_>>())
                .then(|| "a table that scrolls was pressed too".into());
        }
        // The step the room allows says what no column goes under.
        let floor: fn(&Col) -> f32 = if sum(|c| c.natural) <= room {
            |c| c.natural
        } else if sum(|c| c.word) <= room {
            |c| c.word
        } else {
            |c| c.least
        };
        for (c, w) in cols.iter().zip(&got.widths) {
            if *w > c.line {
                return Some(format!("{w} is over its one line {}", c.line));
            }
            if *w < floor(c) {
                return Some(format!("{w} is under {}", floor(c)));
            }
        }
        if got.total() > room + hair {
            return Some(format!("{} does not fit {room} and does not scroll", got.total()));
        }
        let wants = sum(|c| c.line);
        if wants <= room && got.total() != wants {
            return Some(format!("{} where every line fits in {wants}", got.total()));
        }
        if wants > room && room - got.total() >= cols.len() as f32 + hair {
            return Some(format!("{} of {room} left empty beside wrapped columns", room - got.total()));
        }
        None
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 2048, failure_persistence: None, ..Default::default() })]

        #[test]
        fn columns_share_their_place_by_the_first_step_that_fits(cols in cols(), room in room()) {
            let got = share(&cols, room);
            prop_assert_eq!(broken(&cols, room, &got), None, "{:?}", got);
        }

        /// A wider place never narrows a column, and never makes a table scroll that did not.
        #[test]
        fn more_room_never_takes_from_a_column(cols in cols(), room in room(), more in 0f32..600.) {
            let (narrow, wide) = (share(&cols, room), share(&cols, room + more));
            // A table that scrolls is not pressed, so its columns may be wider than once it fits.
            if narrow.scrolls {
                return Ok(());
            }
            prop_assert!(!wide.scrolls, "scrolls in {}, not in {}", room + more, room);
            for (n, w) in narrow.widths.iter().zip(&wide.widths) {
                prop_assert!(w >= n, "{} in {}, {} in {}", n, room, w, room + more);
            }
        }

        /// A table that was seen: three columns are whole wherever a description stands, the artifacts panel open
        /// or not, whatever their cells hold, so long as each heading sets in three lines of `HEADING` or
        /// less (some forty letters in all).
        #[test]
        fn three_columns_are_whole_in_every_window(
            asked in proptest::collection::vec(asked(), 1..=3),
            window in 480f32..3200.,
            panel in any::<bool>(),
        ) {
            const HEADING: f32 = 110.;
            let cols: Vec<Col> =
                asked.into_iter().map(|(head, lines, body)| Col::of(head, lines.min(HEADING), body)).collect();
            let column = crate::page::stand(window, panel, None).text;
            let got = share(&cols, column - BORDER);
            prop_assert!(!got.scrolls, "scrolls in a column of {}", column);
            prop_assert!(got.total() + BORDER <= column + 0.01, "{} in a column of {}", got.total(), column);
        }

        /// What a column asks for is in order, so every step of the rule has room to give; no word
        /// asks for more than `EASY_MAX`; and no step gives a heading less than its three lines.
        #[test]
        fn what_a_column_asks_is_in_order((head, lines, body) in asked()) {
            let c = Col::of(head, lines, body);
            prop_assert!(c.least <= c.word && c.word <= c.easy && c.easy <= c.natural, "{:?}", c);
            prop_assert!(c.natural <= c.line, "{:?}", c);
            prop_assert!(c.word <= pad(EASY_MAX), "{:?}", c);
            let heading = pad(lines.min(EASY_MAX));
            prop_assert!(c.least >= heading, "{:?} gives its heading under {}", c, heading);
            prop_assert!(c.least <= heading.max(pad(LEAST)), "{:?}", c);
        }
    }

    #[test]
    fn a_rule_that_squeezes_or_scrolls_too_soon_is_caught() {
        let cols = [Col::of((60., 60.), 60., (300., 80.)), Col::of((40., 40.), 40., (500., 120.))];
        let fits = share(&cols, 400.);
        assert_eq!(broken(&cols, 400., &fits), None);
        let all = |of: fn(&Col) -> f32| cols.iter().map(of).collect::<Vec<_>>();
        let wrong = |room: f32, widths: Vec<f32>, scrolls| broken(&cols, room, &Shared { widths, scrolls });
        assert!(wrong(400., all(|c| c.easy), true).is_some(), "scrolls though it fits");
        assert!(wrong(400., all(|c| c.natural), false).is_some(), "runs over its place");
        assert!(wrong(400., all(|c| c.least), false).is_some(), "breaks a word with room left");
        assert!(wrong(400., all(|c| c.word), false).is_some(), "leaves its place empty");
        // The review's two-column table: a sentence wrapped at its natural width beside empty room.
        assert_eq!(broken(&cols, 800., &share(&cols, 800.)), None);
        assert!(wrong(800., all(|c| c.natural), false).is_some(), "wraps a sentence beside empty room");
        assert!(wrong(900., all(|c| c.natural), false).is_some(), "wraps where every line fits");
        let tight = share(&cols, 150.);
        assert!(tight.scrolls, "two columns cannot stand in 150");
        assert!(wrong(150., all(|c| c.least), true).is_some(), "pressed and scrolling both");
    }

    /// The review's tables, by what they asked for: "Over the limit last week" stood on five lines
    /// beside eight other columns, and a hash took the table from the note beside it.
    #[test]
    fn a_heading_keeps_three_lines_and_a_long_word_gives_way() {
        let heading = Col::of((150., 40.), 62., (30., 30.));
        let others = Col::of((30., 30.), 30., (40., 40.));
        let nine: Vec<Col> = std::iter::once(heading).chain(std::iter::repeat_n(others, 8)).collect();
        assert!(share(&nine, 574.).scrolls, "nine columns do not stand in the narrowest column");
        for room in [616., 620., 650., 798.] {
            let got = share(&nine, room);
            assert!(!got.scrolls && got.widths[0] >= pad(62.), "{got:?} in {room}");
        }
        let (hash, note) = (Col::of((40., 40.), 40., (790., 790.)), Col::of((40., 40.), 40., (500., 70.)));
        let got = share(&[hash, note], 798.);
        assert!(!got.scrolls && got.widths[0] < 500., "the hash breaks inside: {got:?}");
        assert!(got.widths[1] >= pad(NATURAL_MAX), "and the note keeps its sentences: {got:?}");
    }
}
