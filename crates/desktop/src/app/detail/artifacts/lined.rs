//! A file that is read as lines: a log, a JSON file, code. Its lines wrap to the width there is, in the code
//! view's letters and colours, and only those in view are drawn.

use super::draw::{Drawn, hash, visible};
use crate::highlight::{Colours, Lang, highlight};
use crate::scroll;
use crate::select::{self, Column, Place, Said, Spot, Tie};
use crate::theme::contrast::{Surface, token};
use crate::theme::{DIFF_ROW_H, FONT_MONO, Theme, mono};
use crate::typo::{Size, Typeset};
use gpui::prelude::*;
use gpui::{App, HighlightStyle, ScrollHandle, SharedString, Window, div, font, px};
use murdock_core::forge::artifacts::page::START;
use murdock_core::review::LineKind;
use murdock_kit::wrap::{Row, row_at, wrap};
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// The air round the text.
const AIR: (f32, f32) = (16., 12.);
/// The sheet's own border, on both sides.
const BORDER: f32 = 2.;

type Rows = Arc<Vec<Row>>;

pub(super) struct Lined {
    text: String,
    /// Where each line begins.
    starts: Vec<usize>,
    colours: Colours,
    /// As it was wrapped last, and to how many letters.
    wrapped: Mutex<(usize, Rows)>,
}

/// `text` with one kind of line end, and without what tells a terminal its colours.
fn plain(mut text: String) -> String {
    if text.contains('\r') {
        text = text.replace("\r\n", "\n").replace('\r', "\n");
    }
    if text.contains('\u{1b}') { murdock_core::forge::without_escapes(&text) } else { text }
}

impl Lined {
    pub(super) fn of(file: &Path, text: String) -> Self {
        let text = plain(text);
        let mut starts = Vec::with_capacity(1 + text.bytes().filter(|b| *b == b'\n').count());
        starts.push(0);
        starts.extend(text.match_indices('\n').map(|(at, _)| at + 1));
        let lang = Lang::of_path(&file.to_string_lossy());
        let colours = lang.map(|lang| highlight(lang, &text)).unwrap_or_default();
        Lined { text, starts, colours, wrapped: Default::default() }
    }

    /// How it begins, where it is a long one.
    pub(super) fn start(&self, file: &Path) -> Option<Self> {
        let most = self.text.floor_char_boundary(START as usize);
        (most < self.text.len()).then(|| Self::of(file, self.text[..most].to_string()))
    }

    /// Whether it says what `was` does, and may go on after it: every line of `was` stands where it stood.
    pub(super) fn goes_on(&self, was: &Lined) -> bool {
        self.text.starts_with(&was.text)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// The first lines that say something, for a tile.
    pub(super) fn first(&self, most: usize) -> Vec<SharedString> {
        let says = self.text.lines().filter(|line| !line.trim().is_empty());
        says.take(most).map(|line| line[..line.floor_char_boundary(200)].to_string().into()).collect()
    }

    pub(super) fn rows(&self, cols: usize) -> Rows {
        let mut kept = self.wrapped.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if kept.0 != cols {
            let mut rows = wrap(&self.text, cols, true);
            rows.shrink_to_fit();
            *kept = (cols, Arc::new(rows));
        }
        kept.1.clone()
    }

    fn place(&self, row: &Row) -> Place {
        Place::new(0, row.line, row.from - self.starts[row.line])
    }

    fn said(&self, row: &Row) -> Said {
        let tie = if row.from == self.starts[row.line] { Tie::Line } else { Tie::Cut };
        Said { tie, ..self.text[row.from..row.to].to_string().into() }
    }

    pub(super) fn words(&self, cols: usize) -> select::Words {
        self.rows(cols).iter().map(|row| (self.place(row), self.said(row))).collect()
    }

    /// The rows of line `n`.
    pub(super) fn line(&self, n: usize, cols: usize) -> select::Words {
        let rows = self.rows(cols);
        let from = rows.partition_point(|row| row.line < n);
        let mine = rows[from..].iter().take_while(|row| row.line == n);
        mine.map(|row| (self.place(row), self.said(row))).collect()
    }

    /// Where `spot` stands in rows of `cols` letters.
    pub(super) fn spot(&self, spot: Spot, cols: usize) -> Spot {
        let Some(start) = self.starts.get(spot.at.item) else { return spot };
        let byte = start + spot.at.line + spot.byte;
        let rows = self.rows(cols);
        let Some(row) = rows.get(row_at(&rows, byte)) else { return spot };
        Spot { at: self.place(row), byte: byte - row.from }
    }

    fn colours(&self, row: &Row, t: &Theme) -> Vec<(Range<usize>, HighlightStyle)> {
        let Some(line) = self.colours.get(row.line) else { return Vec::new() };
        let from = row.from - self.starts[row.line];
        let to = from + (row.to - row.from);
        let on = Surface::of(LineKind::Context, false);
        // All of a minified file is one line, with every token there is.
        let first = line.spans.partition_point(|s| s.range().end <= from);
        let here = line.spans[first..].iter().take_while(|s| s.range().start < to);
        here.map(|s| {
            let (at, color) = (s.range(), Some(token(t, s.token(), on)));
            (at.start.max(from) - from..at.end.min(to) - from, HighlightStyle { color, ..Default::default() })
        })
        .collect()
    }
}

/// The room a text has, and how wide a letter of it is in its own size.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Room {
    pub(super) size: (f32, f32),
    pub(super) letter: f32,
}

impl Room {
    pub(super) fn of(size: (f32, f32), cx: &App) -> Self {
        let text = cx.text_system();
        let of = text.resolve_font(&font(mono()));
        // glyph: every letter of a code font is as wide.
        let wide = text.advance(of, px(FONT_MONO), 'm').map_or(FONT_MONO * 0.6, |s| s.width.into());
        Room { size, letter: wide }
    }

    /// How many letters `k` times as large go in a row.
    pub(super) fn cols(&self, k: f32) -> usize {
        // A thousandth over, or a row that fits to the letter is cut by a rounding.
        ((self.size.0 - BORDER - 2. * AIR.0) / (self.letter * k) + 0.001).max(1.) as usize
    }

    /// How far down `rows` can be scrolled.
    pub(super) fn over(&self, rows: usize, k: f32) -> f32 {
        (rows as f32 * row_h(k) + 2. * AIR.1 - (self.size.1 - BORDER)).max(0.)
    }
}

pub(super) fn row_h(k: f32) -> f32 {
    DIFF_ROW_H * k
}

/// Above the first row.
pub(super) const TOP: f32 = AIR.1;

#[derive(IntoElement)]
pub(super) struct Reader {
    pub(super) id: SharedString,
    pub(super) column: Column,
    pub(super) of: Arc<Lined>,
    pub(super) room: Room,
    pub(super) letters: f32,
    pub(super) handle: ScrollHandle,
}

impl RenderOnce for Reader {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let Reader { id, column, of, room, letters: k, handle } = self;
        let t = Theme::of(window);
        let (rows, high) = (of.rows(room.cols(k)), row_h(k));
        let all = rows.len() as f32 * high + 2. * AIR.1;
        let Drawn { from, to } = visible(&handle, (rows.len(), high, TOP), all, window);
        let lines = rows[from..to].iter().map(|row| {
            let says = select::read_at(column, of.place(row), of.said(row)).coloured(of.colours(row, t));
            div().h(px(high)).pl(px(row.hangs as f32 * room.letter * k)).whitespace_nowrap().child(says)
        });
        let body = scroll::y(div().id(("lines", hash(&id))))
            .track(&handle)
            .size_full()
            // grid: a text's own air, which stays as its letters grow.
            .px(px(AIR.0))
            .py(px(AIR.1))
            .font_family(mono())
            .type_grown(Size::Code, k)
            .line_height(px(high))
            .text_color(t.text)
            .child(div().h(px(from as f32 * high)))
            .children(lines)
            .child(div().h(px((rows.len() - to) as f32 * high)));
        select::page(column, body)
    }
}
