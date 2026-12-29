//! Text that can be selected. Every text drawn says which column it stands in and its place there, so one drag
//! runs through all of a column in reading order, and a pointer beside every text takes the nearest one.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, CursorStyle, Div, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString, TextAlign, TextLayout, Window, canvas, point,
    prelude::*, px,
};

use crate::{Handler, drag, edge};

/// Texts that are selected together, named by whoever draws them. A selection never leaves its column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Column(pub &'static str, pub usize);

/// Where a text stands in its column, in reading order. The texts of one `part` lie over each other with nothing
/// of another part between them: parts may stand side by side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Place {
    pub part: usize,
    pub item: usize,
    pub line: usize,
}

impl Place {
    pub const fn new(part: usize, item: usize, line: usize) -> Self {
        Self { part, item, line }
    }
}

impl From<usize> for Place {
    fn from(line: usize) -> Self {
        Self::new(0, 0, line)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Spot {
    pub at: Place,
    pub byte: usize,
}

/// How a text follows the one above it, as it is read and so as it is copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tie {
    #[default]
    Line,
    /// Below a gap.
    Apart,
    /// The same line of text, wrapped between two words.
    Space,
    /// The same line of text, wrapped inside a word.
    Cut,
    /// The next cell of a table's row.
    Cell,
}

impl Tie {
    fn says(self) -> &'static str {
        match self {
            Tie::Line => "\n",
            Tie::Apart => "\n\n",
            Tie::Space => " ",
            Tie::Cut => "",
            Tie::Cell => "\t",
        }
    }

    fn wraps(self) -> bool {
        matches!(self, Tie::Space | Tie::Cut)
    }
}

/// What one text says, and the list marker drawn before it, which no click lands on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Said {
    pub text: SharedString,
    pub tie: Tie,
    pub mark: String,
    /// Lines of code: three clicks take one of them.
    pub lines: bool,
}

impl<T: Into<SharedString>> From<T> for Said {
    fn from(text: T) -> Self {
        Self { text: text.into(), ..Self::default() }
    }
}

pub type Words = Vec<(Place, Said)>;

pub fn list_mark(depth: usize, marker: &str) -> String {
    format!("{}{marker} ", "  ".repeat(depth))
}

#[derive(Debug, Clone, Copy)]
pub enum Drag {
    /// A press, and how many clicks it is.
    Press(Column, Spot, usize),
    /// A press with Shift: the selection's end moves here.
    Extend(Column, Spot),
    To(Column, Spot),
    End,
    /// Escape: what was selected before the press is again.
    Stop,
    /// The right button went down here, on the text at the spot or between the texts, and nothing raised a menu.
    Menu(Column, Option<Spot>, Point<Pixels>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grain {
    Char,
    Word,
    Paragraph,
}

impl Grain {
    pub fn of(clicks: usize) -> Self {
        match clicks {
            0 | 1 => Grain::Char,
            2 => Grain::Word,
            _ => Grain::Paragraph,
        }
    }

    /// What this grain takes at `at`. `near` is the texts in order, `at`'s own among them and every one it is
    /// wrapped on to.
    pub fn unit(self, at: Spot, near: &[(Place, Said)]) -> (Spot, Spot) {
        let Some(here) = near.iter().position(|(place, _)| *place == at.at) else { return (at, at) };
        let spot = |i: usize, byte| Spot { at: near[i].0, byte };
        let Said { text, lines, .. } = &near[here].1;
        match self {
            Grain::Char => (at, at),
            Grain::Word => word_at(text, at.byte).map_or((at, at), |w| whole_word(near, here, w)),
            Grain::Paragraph if *lines => {
                let Some((before, after)) = text.split_at_checked(at.byte) else { return (at, at) };
                let start = before.rfind('\n').map_or(0, |n| n + 1);
                let end = after.find('\n').map_or(text.len(), |n| at.byte + n);
                (spot(here, start), spot(here, end))
            }
            Grain::Paragraph => {
                let first = (1..=here).rev().find(|i| !near[*i].1.tie.wraps()).unwrap_or(0);
                let last = here + near[here + 1..].iter().take_while(|(_, s)| s.tie.wraps()).count();
                (spot(first, 0), spot(last, near[last].1.text.len()))
            }
        }
    }
}

fn whole_word(near: &[(Place, Said)], here: usize, word: Range<usize>) -> (Spot, Spot) {
    let spot = |i: usize, byte| Spot { at: near[i].0, byte };
    let (mut first, mut start) = (here, word.start);
    while start == 0
        && first > 0
        && near[first].1.tie == Tie::Cut
        && let above = &near[first - 1].1.text
        && let Some(w) = word_at(above, above.len())
    {
        (first, start) = (first - 1, w.start);
    }
    let (mut last, mut end) = (here, word.end);
    while end == near[last].1.text.len()
        && let Some((_, below)) = near.get(last + 1)
        && below.tie == Tie::Cut
        && let Some(w) = word_at(&below.text, 0)
    {
        (last, end) = (last + 1, w.end);
    }
    (spot(first, start), spot(last, end))
}

pub fn word_at(text: &str, byte: usize) -> Option<Range<usize>> {
    let wordish = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let at = byte.min(text.len());
    if !text.is_char_boundary(at) {
        return None;
    }
    let start =
        text[..at].char_indices().rev().take_while(|(_, c)| wordish(*c)).map(|(i, _)| i).last().unwrap_or(at);
    let end =
        text[at..].char_indices().find(|(_, c)| !wordish(*c)).map(|(i, _)| at + i).unwrap_or(text.len());
    (start < end).then_some(start..end)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Selection {
    pub column: Column,
    /// From and to, in reading order.
    ends: (Spot, Spot),
    /// What the press took, which a drag either way keeps.
    took: (Spot, Spot),
    grain: Grain,
    pub dragging: bool,
}

impl Selection {
    pub fn all(column: Column, from: Spot, to: Spot) -> Self {
        Self { column, ends: (from, to), took: (from, from), grain: Grain::Char, dragging: false }
    }

    pub fn press(column: Column, at: Spot, clicks: usize, near: &[(Place, Said)]) -> Self {
        let grain = Grain::of(clicks);
        let took = grain.unit(at, near);
        Self { column, ends: took, took, grain, dragging: true }
    }

    pub fn extend(&mut self, at: Spot, near: &[(Place, Said)]) {
        let (start, end) = self.grain.unit(at, near);
        self.ends = (self.took.0.min(start), self.took.1.max(end));
    }

    pub fn ends(&self) -> (Spot, Spot) {
        self.ends
    }

    /// The same text, where `to` says that it stands now.
    pub fn moved(self, to: impl Fn(Spot) -> Spot) -> Self {
        let both = |(a, b)| (to(a), to(b));
        Self { ends: both(self.ends), took: both(self.took), ..self }
    }

    pub fn is_empty(&self) -> bool {
        self.ends.0 == self.ends.1
    }

    /// What is selected of a text `len` long.
    pub fn covers(&self, column: Column, place: Place, len: usize) -> Option<Range<usize>> {
        let (a, b) = self.ends;
        if column != self.column || place < a.at || place > b.at {
            return None;
        }
        let start = if place == a.at { a.byte.min(len) } else { 0 };
        let end = if place == b.at { b.byte.min(len) } else { len };
        (start < end).then_some(start..end)
    }

    /// Whether it goes on past the end of the text at `place`.
    pub fn past(&self, column: Column, place: Place) -> bool {
        let (a, b) = self.ends;
        column == self.column && place >= a.at && place < b.at
    }

    /// What it copies, out of the column's texts in order.
    pub fn text(&self, words: impl IntoIterator<Item = (Place, Said)>) -> String {
        let (a, b) = self.ends;
        let mut said: Words = words.into_iter().filter(|(p, _)| (a.at..=b.at).contains(p)).collect();
        // A gap with nothing taken on its other side is not read.
        let takes = |(p, s): &(Place, Said)| {
            s.text.is_empty() || self.covers(self.column, *p, s.text.len()).is_some()
        };
        if said.get(1).is_some_and(|(_, s)| s.tie == Tie::Apart) && !takes(&said[0]) {
            said.remove(0);
        }
        if said.len() > 1 && said.last().is_some_and(|last| last.1.tie == Tie::Apart && !takes(last)) {
            said.pop();
        }
        let many = said.iter().skip(1).any(|(_, s)| !s.tie.wraps());
        let mut out = String::new();
        for (n, (place, s)) in said.iter().enumerate() {
            let range = self.covers(self.column, *place, s.text.len()).unwrap_or_default();
            if n > 0 {
                out.push_str(s.tie.says());
            }
            if many && range.start == 0 && !range.is_empty() {
                out.push_str(&s.mark);
            }
            out.push_str(s.text.get(range).unwrap_or_default());
        }
        out
    }
}

/// A text as it was drawn in the last frame.
struct Drawn {
    column: Column,
    place: Place,
    said: Said,
    /// The box that takes the press, and as much of it as shows.
    room: Bounds<Pixels>,
    shown: Bounds<Pixels>,
    view: Bounds<Pixels>,
    /// None for what is drawn in place of a text, as a picture is: it is copied, and no pointer takes it.
    layout: Option<TextLayout>,
    align: TextAlign,
    part: Option<usize>,
}

impl Drawn {
    fn takes(&self) -> bool {
        self.layout.is_some() && self.shown.size.width > px(0.) && self.shown.size.height > px(0.)
    }

    /// The byte the pointer takes. Past an edge that cuts the text it takes what shows there.
    fn byte(&self, at: Point<Pixels>) -> usize {
        let Some(layout) = &self.layout else { return 0 };
        let text = &self.said.text;
        let held = |at: Pixels, shown: (Pixels, Pixels), room: (Pixels, Pixels)| match at {
            at if at < shown.0 && shown.0 > room.0 => shown.0,
            at if at > shown.1 && shown.1 < room.1 => shown.1,
            at => at,
        };
        let (s, r) = (self.shown, self.room);
        let at = point(
            held(at.x, (s.left(), s.right()), (r.left(), r.right())),
            held(at.y, (s.top(), s.bottom()), (r.top(), r.bottom())),
        );
        // In the gap past the room, all the text or none.
        match at.y >= r.top() && at.y <= r.bottom() {
            true => in_room(layout, (self.align, self.part), text, at),
            false => in_text(layout, self.part, text, hit_in(layout, self.align, at)),
        }
    }
}

/// The byte of `text` a pointer takes in its room: over or under the letters, it is of the nearest row.
fn in_room(
    layout: &TextLayout,
    (align, part): (TextAlign, Option<usize>),
    text: &str,
    at: Point<Pixels>,
) -> usize {
    let all = layout.bounds();
    let y = at.y.min(all.bottom() - px(1.)).max(all.top());
    in_text(layout, part, text, hit_in(layout, align, point(at.x, y)))
}

/// The byte of `text` that byte `i` of what is drawn of it is.
fn in_text(layout: &TextLayout, part: Option<usize>, text: &str, i: usize) -> usize {
    match part {
        Some(from) => (from + i).min(text.len()),
        None => uncut(text, &layout.text(), i),
    }
}

/// The byte of `text` that byte `i` of `drawn` is, where there was no room for all of it: past the dots that
/// stand for the rest, it is after the rest.
fn uncut(text: &str, drawn: &str, i: usize) -> usize {
    const DOTS: char = '…';
    if drawn == text {
        return i;
    }
    let cuts = |at: usize| {
        let end = &drawn[at + DOTS.len_utf8()..];
        at + end.len() <= text.len() && text.starts_with(&drawn[..at]) && text.ends_with(end)
    };
    match drawn.match_indices(DOTS).map(|(at, _)| at).find(|at| cuts(*at)) {
        Some(at) if i > at => text.len() - (drawn.len() - i.clamp(at + DOTS.len_utf8(), drawn.len())),
        _ => i.min(text.len()),
    }
}

/// The text a pointer takes, and where on it.
pub struct Near {
    pub spot: Spot,
    pub shown: Bounds<Pixels>,
    /// What shows it: past this, a drag scrolls.
    pub view: Bounds<Pixels>,
    /// Where it is, scrolled with it.
    pub mark: Point<Pixels>,
}

/// How far `at` is from `b`: across, and down.
pub fn away(at: Point<Pixels>, b: Bounds<Pixels>) -> (f32, f32) {
    let off = |lo: Pixels, hi: Pixels, p: Pixels| f32::from((lo - p).max(p - hi).max(px(0.)));
    (off(b.left(), b.right(), at.x), off(b.top(), b.bottom(), at.y))
}

/// Which of `boxes`, each with its part, a pointer takes: first the nearest part, so one that stands beside
/// takes nothing from a gap in this one, then the nearest row of it, then the nearest along that row. Two boxes
/// are in one row when one has the other's middle beside it, as a small text beside a large one.
pub fn nearest_of(at: Point<Pixels>, boxes: &[(usize, Bounds<Pixels>)]) -> Option<usize> {
    let mut parts: Vec<(usize, Bounds<Pixels>)> = Vec::new();
    for (part, b) in boxes {
        match parts.iter_mut().find(|(p, _)| p == part) {
            Some((_, all)) => *all = all.union(b),
            None => parts.push((*part, *b)),
        }
    }
    let direct = |b: &Bounds<Pixels>| {
        let (x, y) = away(at, *b);
        x.hypot(y)
    };
    let (part, _) = parts.iter().min_by(|a, b| direct(&a.1).total_cmp(&direct(&b.1)))?;
    let row = |b: &Bounds<Pixels>| {
        let (x, y) = away(at, *b);
        (y, x)
    };
    let of = || boxes.iter().enumerate().filter(|(_, (p, _))| p == part);
    let (_, (_, near)) = of().min_by(|(_, (_, a)), (_, (_, b))| {
        let (a, b) = (row(a), row(b));
        a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
    })?;
    let has = |a: &Bounds<Pixels>, b: &Bounds<Pixels>| (a.top()..a.bottom()).contains(&b.center().y);
    let beside = of().filter(|(_, (_, b))| has(near, b) || has(b, near));
    beside
        .min_by(|(_, (_, a)), (_, (_, b))| {
            let (a, b) = (row(a), row(b));
            a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0))
        })
        .map(|(n, _)| n)
}

struct Held {
    /// What the press is, kept until the hand moves: the press is what the text stands in's (`Follows::pressed`).
    waits: Option<Drag>,
    /// The press was told of. It is known after the release too: Escape lets go first and then puts back.
    began: Rc<Cell<bool>>,
    pressed: bool,
    column: Column,
    on: Handler<Drag>,
    from: Point<Pixels>,
    /// The hand did more than shake.
    moved: bool,
    last: Spot,
}

/// What a press landed on, until the button is let go. It is kept here and not by the handlers of the text: text
/// is drawn again while the button is down, so a release may meet handlers that never saw the press.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pressed {
    column: Column,
    spot: Spot,
    link: Option<usize>,
    /// It selects: the pointer has left that place since, or the press took more than a place.
    selects: bool,
}

impl Pressed {
    /// The one rule of a click on text: it was pressed and let go on the same text, and nothing was selected
    /// between.
    fn clicks(self, column: Column, place: Place) -> bool {
        (self.column, self.spot.at) == (column, place) && !self.selects
    }
}

#[derive(Clone)]
struct Asked {
    column: Column,
    spot: Option<Spot>,
    /// Who raises a menu where the place has none.
    on: Option<Handler<Drag>>,
}

/// The column the right button just went down in, until a menu is up for that press.
pub fn asked() -> Option<Column> {
    ASKED.with_borrow(|asked| asked.as_ref().map(|asked| asked.column))
}

/// A menu is up for the press, or the place has one of its own.
pub fn answered() {
    ASKED.take();
}

/// Notes a right press on `el`. The innermost says it last, before any of them hears the press.
fn asks<E: InteractiveElement>(
    el: E,
    column: Column,
    spot: impl Fn(Point<Pixels>) -> Option<Spot> + 'static,
    on: Option<Handler<Drag>>,
) -> E {
    el.capture_any_mouse_down(move |ev, _, _| {
        if ev.button == MouseButton::Right {
            ASKED.set(Some(Asked { column, spot: spot(ev.position), on: on.clone() }));
        }
    })
}

thread_local! {
    static DRAWN: RefCell<Vec<Drawn>> = const { RefCell::new(Vec::new()) };
    static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
    static PRESSED: Cell<Option<Pressed>> = const { Cell::new(None) };
    /// The column last pressed in.
    static LAST: Cell<Option<Column>> = const { Cell::new(None) };
    static KEPT_OFF: Cell<bool> = const { Cell::new(false) };
    /// What the right button went down on, until a menu is raised for it.
    static ASKED: RefCell<Option<Asked>> = const { RefCell::new(None) };
    /// What is being laid out, the innermost last.
    static READING: RefCell<Vec<Page>> = const { RefCell::new(Vec::new()) };
}

const TEXT: &str = "text";

pub(crate) fn new_frame() {
    DRAWN.with_borrow_mut(Vec::clear);
}

/// Lays out or draws what is seen and not read: no text in `f` is one of the frame's.
pub fn aside<R>(f: impl FnOnce() -> R) -> R {
    let kept = DRAWN.take();
    let out = f();
    DRAWN.set(kept);
    out
}

pub(crate) fn held() -> Option<Column> {
    HELD.with_borrow(|h| h.as_ref().map(|h| h.column))
}

pub fn nearest(column: Column, at: Point<Pixels>) -> Option<Near> {
    DRAWN.with_borrow(|drawn| {
        let of: Vec<&Drawn> = drawn.iter().filter(|d| d.column == column && d.takes()).collect();
        let boxes: Vec<_> = of.iter().map(|d| (d.place.part, d.shown)).collect();
        let d = of[nearest_of(at, &boxes)?];
        let spot = Spot { at: d.place, byte: d.byte(at) };
        Some(Near { spot, shown: d.shown, view: d.view, mark: d.room.origin })
    })
}

/// Less than a row of text.
const CLEAR: f32 = 16.;

/// Whether `column` has more text than shows in `view`, under it or over it. What draws only the rows that show
/// fills its view with them to the edge.
pub(crate) fn goes_on(column: Column, view: Bounds<Pixels>, down: bool) -> bool {
    DRAWN.with_borrow(|drawn| {
        drawn.iter().filter(|d| d.column == column).any(|d| match down {
            true => d.room.bottom() > view.bottom() - px(CLEAR),
            false => d.room.top() < view.top() + px(CLEAR),
        })
    })
}

/// The column last pressed in, while any of it is drawn, else the one under `at`.
pub fn column_at(at: Point<Pixels>) -> Option<Column> {
    let last = LAST.get().filter(|c| DRAWN.with_borrow(|drawn| drawn.iter().any(|d| d.column == *c)));
    last.or_else(|| under(at))
}

fn under(at: Point<Pixels>) -> Option<Column> {
    DRAWN.with_borrow(|drawn| {
        // What is drawn last lies on top.
        let on = drawn.iter().rev().find(|d| d.shown.contains(&at));
        let in_part = || {
            drawn.iter().rev().filter(|d| d.takes()).find(|d| {
                let same = |o: &&Drawn| (o.column, o.place.part) == (d.column, d.place.part) && o.takes();
                drawn.iter().filter(same).fold(d.shown, |all, o| all.union(&o.shown)).contains(&at)
            })
        };
        on.or_else(in_part).map(|d| d.column)
    })
}

/// The texts of `column` that were drawn, in reading order. Whoever draws only what shows keeps its own list.
pub fn words(column: Column) -> Words {
    let mut out: Words = DRAWN.with_borrow(|drawn| {
        drawn.iter().filter(|d| d.column == column).map(|d| (d.place, d.said.clone())).collect()
    });
    out.sort_by_key(|(place, _)| *place);
    out.dedup_by_key(|(place, _)| *place);
    out
}

/// Whether anything of `column` is on the screen.
pub fn is_drawn(column: Column) -> bool {
    DRAWN.with_borrow(|drawn| drawn.iter().any(|d| d.column == column))
}

pub fn said(column: Column, place: Place) -> Option<Said> {
    DRAWN.with_borrow(|drawn| {
        drawn.iter().find(|d| (d.column, d.place) == (column, place)).map(|d| d.said.clone())
    })
}

/// Makes `text`, just selected, what a middle click pastes, where the system has such a thing.
pub fn offer(text: &str, cx: &App) {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    if !text.is_empty() {
        cx.write_to_primary(gpui::ClipboardItem::new_string(text.to_string()));
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let _ = (text, cx);
}

pub fn offered(cx: &App) -> Option<String> {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    return cx.read_from_primary().and_then(|item| item.text()).filter(|text| !text.is_empty());
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    {
        let _ = cx;
        None
    }
}

fn begins(column: Column, spot: Spot, link: Option<usize>, ev: &MouseDownEvent, on: &Handler<Drag>) -> Drag {
    let (shift, clicks) = (ev.modifiers.shift, ev.click_count);
    PRESSED.set(Some(Pressed { column, spot, link, selects: shift || clicks > 1 }));
    holds(Held {
        waits: None,
        began: Rc::new(Cell::new(true)),
        pressed: false,
        column,
        on: on.clone(),
        from: ev.position,
        moved: false,
        last: spot,
    });
    match shift {
        true => Drag::Extend(column, spot),
        false => Drag::Press(column, spot, clicks),
    }
}

fn holds(held: Held) {
    let (stop, began) = (held.on.clone(), held.began.clone());
    HELD.set(Some(held));
    drag::start(TEXT, move |window, cx| {
        HELD.take();
        if began.get() {
            stop(&Drag::Stop, window, cx)
        }
    });
}

/// The window's half, for `edge::watch`: a drag hears the pointer wherever it is.
pub(crate) fn listen(window: &mut Window) {
    if HELD.with_borrow(|h| h.as_ref().is_some_and(|h| h.moved)) {
        window.set_window_cursor_style(CursorStyle::IBeam);
    }
    window.on_mouse_event(|ev: &MouseDownEvent, phase, window, cx| {
        if phase.capture() {
            ASKED.take();
            if ev.button == MouseButton::Right {
                let at = ev.position;
                // Once all that hears the press has had it.
                window.defer(cx, move |window, cx| {
                    let asked = ASKED.with_borrow(Clone::clone);
                    if let Some(Asked { column, spot, on: Some(on) }) = asked {
                        on(&Drag::Menu(column, spot, at), window, cx);
                    }
                    ASKED.take();
                });
            }
            PRESSED.set(None);
            KEPT_OFF.set(false);
            HELD.take();
            if ev.button == MouseButton::Left {
                LAST.set(under(ev.position));
            }
        }
    });
    window.on_mouse_event(|ev: &MouseMoveEvent, phase, window, cx| {
        if !phase.capture() || held().is_none() {
            return;
        }
        // What is under the press was picked up, as a picture is.
        if cx.has_active_drag() {
            let held = HELD.take().filter(|h| h.began.get());
            return held.into_iter().for_each(|h| (h.on)(&Drag::Stop, window, cx));
        }
        if !drag::over(TEXT, ev) {
            ends(window, cx);
            return;
        }
        let to = HELD.with_borrow_mut(|h| {
            let h = h.as_mut()?;
            h.moved |= (ev.position - h.from).magnitude() >= drag::SHAKES as f64;
            let spot = nearest(h.column, ev.position).filter(|_| h.moved)?.spot;
            if std::mem::replace(&mut h.last, spot) == spot {
                return None;
            }
            h.began.set(true);
            Some((h.on.clone(), h.waits.take(), h.column, spot))
        });
        if let Some((on, press, column, spot)) = to {
            press.iter().for_each(|press| on(press, window, cx));
            PRESSED.set(PRESSED.get().map(|p| Pressed { selects: true, ..p }));
            on(&Drag::To(column, spot), window, cx);
        }
    });
    window.on_mouse_event(|ev: &MouseUpEvent, phase, window, cx| {
        if phase.capture() && ev.button == MouseButton::Left && ends(window, cx) && !drag::lets_go() {
            // What the text stands in was pressed too, and hears no click of it.
            cx.stop_propagation();
            window.defer(cx, drag::let_go_nowhere);
        }
    });
}

/// Says whether it was a drag over text whose press is another's.
fn ends(window: &mut Window, cx: &mut App) -> bool {
    let Some(held) = HELD.take().filter(|h| h.began.get()) else { return false };
    (held.on)(&Drag::End, window, cx);
    held.pressed
}

/// Where the pointer is on a name: the word of a text, while the name's key is held.
#[derive(Debug, Clone)]
pub enum Link {
    Over(Column, Place, Range<usize>),
    Off,
    Open(Column, Place, Range<usize>, Point<Pixels>),
}

pub struct Names<'a> {
    pub on: &'a Handler<Link>,
    /// Which words are names.
    pub is: fn(&str) -> bool,
}

#[derive(Default)]
pub struct Follows<'a> {
    pub names: Option<Names<'a>>,
    pub links: Vec<(Range<usize>, SharedString)>,
    pub click: Option<Handler<()>>,
    /// It may stand in what is pressed as a whole, a row or a card: a press is that one's, and a drag selects.
    pub pressed: bool,
    /// The edge the text's rows keep to.
    pub align: TextAlign,
    /// Of a long line only a part is drawn: the byte it begins at.
    pub part: Option<usize>,
}

/// Makes `el`, which draws `said` as `layout`, text of its column: a press on all of it begins a selection, opens
/// the link under it or is `click`.
pub fn grab(
    el: Div,
    (column, place): (Column, Place),
    said: Said,
    layout: TextLayout,
    on: &Handler<Drag>,
    follows: Follows<'_>,
) -> Div {
    let Follows { names, links, click, pressed, align, part } = follows;
    let set = (align, part);
    let is = names.as_ref().map_or((|_| false) as fn(&str) -> bool, |n| n.is);
    let names = names.map(|n| n.on.clone());
    let (on, peek) = (on.clone(), names.clone());
    let (at_down, at_over, at_up) = (layout.clone(), layout.clone(), layout.clone());
    let (text, over, up) = (said.text.clone(), said.text.clone(), said.text.clone());
    let links = Rc::new(links);
    let links_down = links.clone();
    let name = move |text: &str, byte| word_at(text, byte).filter(|w| is(&text[w.clone()]));
    let (at_ask, asked) = (layout.clone(), said.text.clone());
    let spot = move |at| Some(Spot { at: place, byte: in_room(&at_ask, set, &asked, at) });
    asks(el, column, spot, Some(on.clone()))
        .relative()
        .child(drawn(column, place, said, Some(layout), set))
        .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
            let byte = in_room(&at_down, set, &text, ev.position);
            let link = link_at(&links_down, byte).filter(|_| ev.click_count == 1);
            let spot = Spot { at: place, byte };
            if pressed && link.is_none() && !ev.modifiers.shift {
                if ev.click_count > 1 {
                    let (on, ev) = (on.clone(), ev.clone());
                    // The handlers of what it stands in come after this one, and say whether the press is theirs.
                    window.defer(cx, move |window, cx| {
                        let waits = HELD.with_borrow(|h| h.as_ref().is_some_and(|h| h.waits.is_some()));
                        if waits && !KEPT_OFF.get() {
                            on(&begins(column, spot, link, &ev, &on), window, cx);
                        }
                    });
                }
                let waits = Some(Drag::Press(column, spot, 1));
                return holds(Held {
                    waits,
                    began: Rc::default(),
                    pressed,
                    column,
                    on: on.clone(),
                    from: ev.position,
                    moved: false,
                    last: spot,
                });
            }
            cx.stop_propagation();
            if let Some(peek) = peek.as_ref().filter(|_| ev.modifiers.secondary(cx)) {
                if let Some(word) = name(&text, byte) {
                    peek(&Link::Open(column, place, word, ev.position), window, cx);
                }
                return;
            }
            on(&begins(column, spot, link, ev, &on), window, cx);
        })
        .on_mouse_move(move |ev, window, cx| {
            let Some(peek) = names.as_ref().filter(|_| !drag::over(TEXT, ev)) else { return };
            let word = || name(&over, in_room(&at_over, set, &over, ev.position));
            match ev.modifiers.secondary(cx).then(word).flatten() {
                Some(w) => peek(&Link::Over(column, place, w), window, cx),
                None => peek(&Link::Off, window, cx),
            }
        })
        .on_mouse_up(MouseButton::Left, move |ev, window, cx| {
            let Some(pressed) = PRESSED.take().filter(|p| p.clicks(column, place)) else { return };
            match pressed.link {
                Some(i) if link_at(&links, in_room(&at_up, set, &up, ev.position)) == Some(i) => {
                    follow(&links[i].1, cx)
                }
                Some(_) => {}
                None => click.iter().for_each(|click| click(&(), window, cx)),
            }
        })
}

type Goes = Rc<dyn Fn(&str, &mut App) -> bool>;

/// Goes where a link leads inside the app, and says whether it did.
#[derive(Clone)]
pub struct Follow(pub Goes);

impl gpui::Global for Follow {}

/// A link of a text was pressed. What [`Follow`] does not take is an address, for the system to open.
pub fn follow(target: &str, cx: &mut App) {
    let inside = cx.try_global::<Follow>().cloned();
    if !inside.is_some_and(|inside| inside.0(target, cx)) {
        cx.open_url(target);
    }
}

/// Makes the texts drawn in it one column, each in the place it is drawn at, as a card is drawn in the order it is
/// read. A text asks `here` for its place as it is laid out.
pub struct Reading {
    page: Page,
    inner: AnyElement,
}

/// A column whose texts take their places as they are drawn, and how many it has so far. Two pieces of one card
/// with buttons between them are drawn on one.
#[derive(Clone)]
pub struct Page {
    column: Column,
    drawn: Rc<Cell<usize>>,
}

impl Page {
    pub fn new(column: Column) -> Self {
        Self { column, drawn: Rc::default() }
    }

    pub fn column(&self) -> Column {
        self.column
    }

    pub fn reads(&self, inner: impl IntoElement) -> Reading {
        Reading { page: self.clone(), inner: inner.into_any_element() }
    }

    fn next(&self) -> Place {
        Place::new(0, self.drawn.replace(self.drawn.get() + 1), 0)
    }
}

/// The next place of the column being laid out.
pub fn here() -> Option<(Column, Place)> {
    READING.with_borrow(|pages| pages.last().map(|page| (page.column, page.next())))
}

impl Reading {
    fn within<R>(&mut self, f: impl FnOnce(&mut AnyElement) -> R) -> R {
        READING.with_borrow_mut(|r| r.push(self.page.clone()));
        let out = f(&mut self.inner);
        READING.with_borrow_mut(|r| r.pop());
        out
    }
}

impl gpui::Element for Reading {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ()) {
        (self.within(|inner| inner.request_layout(window, cx)), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.within(|inner| inner.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.paint(window, cx);
    }
}

/// Lets a drag begin in the gaps of `el` too, at the text nearest the press.
pub fn ground<E: InteractiveElement>(el: E, column: Column, on: &Handler<Drag>) -> E {
    let on = on.clone();
    asks(el, column, |_| None, Some(on.clone())).on_mouse_down(MouseButton::Left, move |ev, window, cx| {
        if KEPT_OFF.get() || drag::held() {
            return;
        }
        let Some(near) = nearest(column, ev.position) else { return };
        cx.stop_propagation();
        LAST.set(Some(column));
        on(&begins(column, near.spot, None, ev, &on), window, cx);
    })
}

/// For what stands among text and has the press for itself, as a button has: the ground under it hears none.
pub fn keep_off(_: &MouseDownEvent, _: &mut Window, _: &mut App) {
    KEPT_OFF.set(true);
}

/// Makes `el` say `said` when a copy goes over it, for what may draw a picture and not its text. Where it draws
/// the text at `place` itself, that one counts.
pub fn says(el: Div, column: Column, place: Place, said: Option<Said>) -> Div {
    asks(el, column, |_| None, None)
        .relative()
        .children(said.map(|said| drawn(column, place, said, None, (TextAlign::Left, None))))
}

fn drawn(
    column: Column,
    place: Place,
    said: Said,
    layout: Option<TextLayout>,
    (align, part): (TextAlign, Option<usize>),
) -> impl IntoElement {
    canvas(
        move |room, window, _| {
            let shows = edge::shows(window);
            let shown = room.intersect(&window.content_mask().bounds).intersect(&shows.cut);
            let view = shows.view;
            DRAWN.with_borrow_mut(|d| {
                d.push(Drawn { column, place, said, room, shown, view, layout, align, part });
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full()
}

pub fn link_at(links: &[(Range<usize>, SharedString)], byte: usize) -> Option<usize> {
    links.iter().position(|(r, _)| r.contains(&byte))
}

pub fn hit(layout: &TextLayout, at: Point<Pixels>) -> usize {
    hit_in(layout, TextAlign::Left, at)
}

/// How far the row of `layout` at `y` stands in from the text's left edge. gpui draws each row of
/// text that is set to the right or the middle against its own edge, but answers
/// `index_for_position` and `position_for_index` as if every row began at the left. Whatever asks
/// either goes through `hit_in` and `place`, which put this back.
pub fn row_shift(layout: &TextLayout, align: TextAlign, y: Pixels) -> Pixels {
    if align == TextAlign::Left {
        return px(0.);
    }
    let (bounds, line_height) = (layout.bounds(), layout.line_height());
    let lines = layout.line_layouts();
    let (mut top, mut found) = (bounds.top(), None);
    for line in &lines {
        found = Some((line, top));
        let height = line.size(line_height).height;
        if y < top + height {
            break;
        }
        top += height;
    }
    let Some((line, top)) = found else { return px(0.) };
    let wraps = line.wrap_boundaries();
    let at = |b: &gpui::WrapBoundary| line.runs()[b.run_ix].glyphs[b.glyph_ix].position.x;
    let row = (((y - top) / line_height).max(0.) as usize).min(wraps.len());
    let from = row.checked_sub(1).map_or(px(0.), |above| at(&wraps[above]));
    let to = wraps.get(row).map_or(line.unwrapped_layout.width, at);
    let spare = bounds.size.width - (to - from);
    match align {
        TextAlign::Center => spare / 2.,
        _ => spare,
    }
}

pub fn hit_in(layout: &TextLayout, align: TextAlign, at: Point<Pixels>) -> usize {
    let at = point(at.x - row_shift(layout, align, at.y), at.y);
    layout.index_for_position(at).unwrap_or_else(|closest| closest)
}

/// Where the text of `layout` has byte `i`, on the row it is drawn on.
pub fn place(layout: &TextLayout, align: TextAlign, i: usize) -> Option<Point<Pixels>> {
    let at = layout.position_for_index(i)?;
    Some(point(at.x + row_shift(layout, align, at.y + layout.line_height() / 2.), at.y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::sync::Arc;

    const HERE: Column = Column("here", 0);

    fn spot(line: usize, byte: usize) -> Spot {
        Spot { at: line.into(), byte }
    }

    fn lines(texts: &[&str]) -> Words {
        texts.iter().enumerate().map(|(n, t)| (n.into(), t.to_string().into())).collect()
    }

    fn sel(a: Spot, b: Spot) -> Selection {
        let mut s = Selection::press(HERE, a, 1, &[]);
        s.extend(b, &[]);
        s
    }

    #[test]
    fn a_drag_that_began_as_a_double_click_grows_by_whole_words() {
        let line = lines(&["one two three four"]);
        let took = Selection::press(HERE, spot(0, 5), 2, &line);
        for (to, want, why) in [
            (9, (4, 13), "out to the end of `three`"),
            (1, (0, 7), "back to the start of `one`, `two` still whole"),
            (5, (4, 7), "inside the word it took: that word"),
        ] {
            let mut s = took;
            s.extend(spot(0, to), &line);
            assert_eq!(s.ends(), (spot(0, want.0), spot(0, want.1)), "{why}");
        }
    }

    #[test]
    fn a_shift_click_shortens_what_the_keys_took() {
        let mut all = Selection::all(HERE, spot(0, 0), spot(3, 4));
        all.extend(spot(1, 2), &[]);
        assert_eq!(all.ends(), (spot(0, 0), spot(1, 2)));
    }

    #[test]
    fn three_clicks_take_the_paragraph_and_go_on_by_paragraphs() {
        let wrapped = |text: &str, tie| Said { tie, ..text.to_string().into() };
        let said = vec![
            (0.into(), wrapped("a comment that", Tie::Apart)),
            (1.into(), wrapped("wraps", Tie::Space)),
            (2.into(), wrapped("the next", Tie::Apart)),
        ];
        let mut s = Selection::press(HERE, spot(1, 2), 3, &said);
        assert_eq!(s.ends(), (spot(0, 0), spot(1, 5)), "both of its lines");
        s.extend(spot(2, 3), &said);
        assert_eq!(s.ends(), (spot(0, 0), spot(2, 8)));
    }

    #[test]
    fn three_clicks_in_code_take_one_line() {
        let code = Said { lines: true, .."let a = 1;\n    go();\n}".into() };
        let code = [(2.into(), code)];
        let taken = |byte| Grain::Paragraph.unit(spot(2, byte), &code);
        assert_eq!(taken(0), (spot(2, 0), spot(2, 10)));
        assert_eq!(taken(10), (spot(2, 0), spot(2, 10)), "at the end of a line, that line");
        assert_eq!(taken(17), (spot(2, 11), spot(2, 20)));
        assert_eq!(taken(22), (spot(2, 21), spot(2, 22)));
    }

    #[test]
    fn a_text_is_covered_from_its_start_or_to_its_end_unless_the_selection_ends_in_it() {
        let s = sel(spot(1, 2), spot(3, 4));
        assert_eq!(s.covers(HERE, 1.into(), 8), Some(2..8), "the first runs to its end");
        assert_eq!(s.covers(HERE, 2.into(), 3), Some(0..3), "one between is covered whole");
        assert_eq!(s.covers(HERE, 3.into(), 11), Some(0..4), "the last stops where the drag did");
        assert_eq!(s.covers(HERE, 0.into(), 4), None);
        assert_eq!(s.covers(HERE, 4.into(), 4), None);
        assert_eq!(s.covers(Column("here", 1), 2.into(), 3), None, "another column is not this one");
        assert!(s.past(HERE, 1.into()) && s.past(HERE, 2.into()) && !s.past(HERE, 3.into()));
    }

    #[test]
    fn a_double_click_takes_the_identifier_it_landed_in() {
        let text = "let some_name = other.field();";
        assert_eq!(word_at(text, 6), Some(4..13), "inside the word");
        assert_eq!(word_at(text, 4), Some(4..13), "at its first byte");
        assert_eq!(word_at(text, 13), Some(4..13), "at its end, where an editor takes it too");
        assert_eq!(word_at(text, 3), Some(0..3), "and so at the end of the word before it");
        assert_eq!(word_at(text, 15), None, "in the space between two words");
        assert_eq!(word_at("a1_b", 0), Some(0..4), "digits and underscores are part of a name");
        assert_eq!(word_at("", 0), None);
        assert_eq!(word_at("onClick($event)", 9), Some(8..14), "`$` is part of a JavaScript name");
    }

    /// The oracle of the copy: every text between the ends, each whole but the first and the last, with what
    /// ties it to the one above and its marker where its start is taken. An end of which nothing is taken brings no gap.
    fn read(words: &Words, (a, b): (Spot, Spot)) -> String {
        let cut = |(place, said): &(Place, Said)| {
            let from = if *place == a.at { a.byte } else { 0 };
            let to = if *place == b.at { b.byte } else { said.text.len() };
            (said.text[from..to].to_string(), from == 0 && to > 0, said.clone())
        };
        let mut cuts: Vec<_> = words.iter().filter(|(p, _)| *p >= a.at && *p <= b.at).map(cut).collect();
        let bare = |(text, _, said): &(String, bool, Said)| text.is_empty() && !said.text.is_empty();
        if cuts.len() > 1 && cuts[1].2.tie == Tie::Apart && bare(&cuts[0]) {
            cuts.remove(0);
        }
        if cuts.len() > 1 && cuts[cuts.len() - 1].2.tie == Tie::Apart && bare(&cuts[cuts.len() - 1]) {
            cuts.pop();
        }
        let one = cuts[1..].iter().all(|(_, _, s)| matches!(s.tie, Tie::Space | Tie::Cut));
        let mut out = String::new();
        for (n, (text, starts, said)) in cuts.iter().enumerate() {
            out += match said.tie {
                _ if n == 0 => "",
                Tie::Line => "\n",
                Tie::Apart => "\n\n",
                Tie::Space => " ",
                Tie::Cut => "",
                Tie::Cell => "\t",
            };
            out += if *starts && !one { &said.mark } else { "" };
            out += text;
        }
        out
    }

    prop_compose! {
        fn a_text()(
            text in "[a-c ]{0,6}",
            tie in prop::sample::select(vec![Tie::Line, Tie::Apart, Tie::Space, Tie::Cut, Tie::Cell]),
            mark in prop::sample::select(vec!["", "• ", "  1. "]),
        ) -> Said {
            Said { text: text.into(), tie, mark: mark.into(), lines: false }
        }
    }

    fn a_column() -> impl Strategy<Value = Words> {
        prop::collection::btree_map((0..3usize, 0..4usize, 0..3usize), a_text(), 1..9).prop_map(|texts| {
            texts.into_iter().map(|((part, item, line), said)| (Place::new(part, item, line), said)).collect()
        })
    }

    fn a_spot(words: &Words, (n, byte): (prop::sample::Index, usize)) -> Spot {
        let (at, said) = &words[n.index(words.len())];
        Spot { at: *at, byte: byte % (said.text.len() + 1) }
    }

    type Pick = (prop::sample::Index, usize);

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..Default::default() })]

        /// The law of copy: what is copied is what is read between the two ends, whichever the drag began at.
        #[test]
        fn a_copy_is_what_is_read_from_end_to_end(words in a_column(), from: Pick, to: Pick) {
            let (a, b) = (a_spot(&words, from), a_spot(&words, to));
            let (down, up) = (sel(a, b), sel(b, a));
            prop_assert_eq!(down.ends(), up.ends());
            prop_assert_eq!(down.text(words.clone()), read(&words, (a.min(b), a.max(b))));
        }

        /// The law of growing: a drag keeps all the press took, takes the grain it is over whole, and back where
        /// it began is what the press took.
        #[test]
        fn a_drag_keeps_what_the_press_took(words in a_column(), from: Pick, to: Pick, clicks in 1..4usize) {
            let (a, b) = (a_spot(&words, from), a_spot(&words, to));
            let took = Selection::press(HERE, a, clicks, &words);
            let mut s = took;
            s.extend(b, &words);
            let unit = Grain::of(clicks).unit(b, &words);
            prop_assert_eq!(s.ends(), (took.ends().0.min(unit.0), took.ends().1.max(unit.1)));
            prop_assert!(unit.0 <= b && b <= unit.1);
            s.extend(a, &words);
            prop_assert_eq!(s.ends(), took.ends());
        }

        /// The law of the nearest text: over a text it is that one, and over none there is always one, in the
        /// nearest row of its part, and no other of that row is nearer across.
        #[test]
        fn a_pointer_always_takes_the_nearest_text_of_the_nearest_part(
            rows in prop::collection::vec((0..3usize, prop::collection::vec((1f32..60., 1f32..40.), 1..4), 0f32..30.), 1..7),
            (x, y) in (-40f32..700., -40f32..400.),
        ) {
            let boxes = page(&rows);
            let at = point(px(x), px(y));
            let n = nearest_of(at, &boxes).expect("there is text");
            let (part, took) = boxes[n];
            match boxes.iter().position(|(_, b)| b.contains(&at)) {
                Some(under) => prop_assert_eq!(boxes[under].1, took),
                None => {
                    let row = |b: &Bounds<Pixels>| b.center().y;
                    let of = || boxes.iter().filter(|(p, _)| *p == part).map(|(_, b)| *b);
                    let far = |mid| of().filter(|b| row(b) == mid).map(|b| away(at, b).1).min_by(|a, b| a.total_cmp(b));
                    for b in of() {
                        prop_assert!(far(row(&took)) <= far(row(&b)));
                        prop_assert!(row(&b) != row(&took) || away(at, took).0 <= away(at, b).0);
                    }
                }
            }
        }

        /// The law of reading order: going down a part, over texts and gaps, never goes back up, nor along a row of
        /// small texts and large ones.
        #[test]
        fn going_down_never_goes_back(
            rows in prop::collection::vec((0..1usize, prop::collection::vec((1f32..60., 1f32..40.), 1..4), 0f32..30.), 1..7),
            x in -40f32..700.,
        ) {
            let boxes = page(&rows);
            let taken = (-40..400).map(|y| nearest_of(point(px(x), px(y as f32)), &boxes));
            let taken: Vec<usize> = taken.flatten().collect();
            prop_assert_eq!(taken.len(), 440);
            prop_assert!(taken.is_sorted(), "{taken:?}");
        }
    }

    type Texts = Vec<(f32, f32)>;

    /// Parts side by side, 200 apart. Each is rows of texts, one after the other with a gap of 5, every one on the
    /// middle of its row, and a gap under the row.
    fn page(rows: &[(usize, Texts, f32)]) -> Vec<(usize, Bounds<Pixels>)> {
        let (mut tops, mut out) = ([0f32; 3], Vec::new());
        for (part, texts, gap) in rows {
            let mut x = *part as f32 * 250.;
            // Whole, so that a row's texts have one middle to the bit.
            let half = |high: &f32| (high / 2.).ceil();
            let high = 2. * texts.iter().map(|(_, high)| half(high)).fold(0., f32::max);
            let top = tops[*part];
            for (w, h) in texts {
                let h = 2. * half(h);
                let at = point(px(x), px(top + (high - h) / 2.));
                out.push((*part, Bounds::new(at, gpui::size(px(*w), px(h)))));
                x += w + 5.;
            }
            tops[*part] += high + gap.ceil();
        }
        out
    }

    /// A page 300 wide and 200 high that scrolls: a title, a gap of 100, and forty lines 20 apart of 10 each.
    /// One of them opens something; the ground under them is theirs, and 600 more is nobody's.
    struct Page {
        sel: Option<Selection>,
        before: Option<Selection>,
        clicked: usize,
        scroll: gpui::ScrollHandle,
        _escape: gpui::Subscription,
    }

    const OPENS: usize = 2;

    impl gpui::Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
            edge::new_frame();
            let on: Handler<Drag> = Arc::new(cx.listener(|this, act: &Drag, _, cx| {
                match *act {
                    Drag::Press(column, at, clicks) => {
                        this.before = this.sel;
                        this.sel = Some(Selection::press(column, at, clicks, &words(column)));
                    }
                    Drag::Extend(_, at) | Drag::To(_, at) => {
                        this.sel.as_mut().expect("pressed").extend(at, &words(HERE))
                    }
                    Drag::End => {}
                    Drag::Stop => this.sel = this.before,
                    Drag::Menu(..) => {}
                }
                cx.notify();
            }));
            let line = |n: usize| {
                let text: SharedString = format!("line {n}").into();
                let styled = gpui::StyledText::new(text.clone());
                let layout = styled.layout().clone();
                let click = (n == OPENS).then(|| {
                    let me = cx.entity();
                    let click: Handler<()> =
                        Arc::new(move |_, _, cx| me.update(cx, |this: &mut Page, _| this.clicked += 1));
                    click
                });
                let follows = Follows { click, ..Follows::default() };
                let el = gpui::div().w(px(100.)).h(px(10.)).child(styled);
                let el = grab(el, (HERE, n.into()), text.into(), layout, &on, follows);
                el.mb(px(if n == 0 { 100. } else { 10. }))
            };
            // scale: lines of 10.
            let text = gpui::div().text_size(px(10.)).line_height(px(10.)).children((0..41).map(line));
            // scrolls: a page of the tests.
            let page = gpui::div().id("page").w(px(300.)).h(px(200.)).overflow_y_scroll();
            let under = gpui::div().h(px(600.));
            let page = page.track_scroll(&self.scroll).child(ground(text, HERE, &on)).child(under);
            gpui::div().size_full().child(edge::watch()).child(edge::page(page))
        }
    }

    fn open(cx: &mut gpui::TestAppContext) -> (gpui::Entity<Page>, &mut gpui::VisualTestContext) {
        let (page, cx) = cx.add_window_view(|window, cx| Page {
            sel: None,
            before: None,
            clicked: 0,
            scroll: gpui::ScrollHandle::new(),
            _escape: drag::watch(window, cx),
        });
        cx.run_until_parked();
        (page, cx)
    }

    fn selected(
        page: &gpui::Entity<Page>,
        cx: &mut gpui::VisualTestContext,
    ) -> Option<((usize, usize), (usize, usize))> {
        page.read_with(cx, |p, _| p.sel.map(|s| s.ends()))
            .map(|(a, b)| ((a.at.line, a.byte), (b.at.line, b.byte)))
    }

    fn moves(cx: &mut gpui::VisualTestContext, x: f32, y: f32) {
        cx.simulate_mouse_move(point(px(x), px(y)), MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
    }

    fn down(cx: &mut gpui::VisualTestContext, x: f32, y: f32, shift: bool) {
        let keys = if shift { gpui::Modifiers::shift() } else { gpui::Modifiers::none() };
        cx.simulate_mouse_down(point(px(x), px(y)), MouseButton::Left, keys);
        cx.run_until_parked();
    }

    fn up(cx: &mut gpui::VisualTestContext, x: f32, y: f32) {
        cx.simulate_mouse_up(point(px(x), px(y)), MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_drag_goes_on_over_gaps_and_margins_both_ways(cx: &mut gpui::TestAppContext) {
        let (page, cx) = open(cx);
        down(cx, 1., 5., false);
        moves(cx, 1., 30.);
        assert_eq!(selected(&page, cx), Some(((0, 0), (0, 6))), "under the title, all of it");
        moves(cx, 1., 100.);
        assert_eq!(selected(&page, cx), Some(((0, 0), (1, 0))), "nearer the line under the gap");
        moves(cx, 290., 115.);
        assert_eq!(selected(&page, cx), Some(((0, 0), (1, 6))), "beside a line, to its end");
        moves(cx, 290., 2000.);
        up(cx, 290., 2000.);
        assert!(selected(&page, cx).is_some_and(|(_, to)| to.0 >= 4), "under all that shows");
        down(cx, 290., 115., false);
        moves(cx, 1., 5.);
        up(cx, 1., 5.);
        assert_eq!(selected(&page, cx), Some(((0, 0), (1, 6))), "and up, from a margin");
    }

    #[gpui::test]
    fn a_drag_over_text_clicks_nothing_and_a_press_that_shook_does(cx: &mut gpui::TestAppContext) {
        let (page, cx) = open(cx);
        let clicked = |cx: &mut gpui::VisualTestContext| page.read_with(cx, |p, _| p.clicked);
        // The second line under the title's gap.
        down(cx, 1., 135., false);
        moves(cx, 2., 135.);
        up(cx, 2., 135.);
        assert_eq!(clicked(cx), 1, "the hand shook");
        down(cx, 1., 135., false);
        moves(cx, 60., 135.);
        moves(cx, 1., 135.);
        up(cx, 1., 135.);
        assert_eq!(clicked(cx), 1, "dragged away and back");
        down(cx, 1., 115., false);
        moves(cx, 20., 135.);
        up(cx, 20., 135.);
        assert_eq!(clicked(cx), 1, "dragged in from the line above");
        down(cx, 1., 135., true);
        up(cx, 1., 135.);
        assert_eq!(clicked(cx), 1, "a press that moves the end");
    }

    #[gpui::test]
    fn shift_moves_the_end_and_escape_gives_back_what_was(cx: &mut gpui::TestAppContext) {
        let (page, cx) = open(cx);
        down(cx, 1., 5., false);
        up(cx, 1., 5.);
        down(cx, 290., 115., true);
        up(cx, 290., 115.);
        assert_eq!(selected(&page, cx), Some(((0, 0), (1, 6))));
        down(cx, 290., 135., true);
        up(cx, 290., 135.);
        assert_eq!(selected(&page, cx), Some(((0, 0), (2, 6))), "further");
        down(cx, 1., 155., false);
        moves(cx, 290., 175.);
        assert_eq!(selected(&page, cx), Some(((3, 0), (4, 6))));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(selected(&page, cx), Some(((0, 0), (2, 6))), "as before the press");
    }

    #[gpui::test]
    fn a_drag_held_at_the_edge_scrolls_over_a_gap_too(cx: &mut gpui::TestAppContext) {
        let (page, cx) = open(cx);
        down(cx, 1., 5., false);
        // Beside every line, under the page.
        moves(cx, 290., 260.);
        for _ in 0..200 {
            cx.executor().advance_clock(std::time::Duration::from_millis(16));
            cx.run_until_parked();
        }
        assert_eq!(selected(&page, cx), Some(((0, 0), (40, 7))), "to the last line");
        let down = f32::from(-page.read_with(cx, |p, _| p.scroll.offset().y));
        // The last line ends at 900.
        assert!((700. ..700. + CLEAR + 48.).contains(&down), "and no further than it: {down}");
        moves(cx, 290., -40.);
        for _ in 0..200 {
            cx.executor().advance_clock(std::time::Duration::from_millis(16));
            cx.run_until_parked();
        }
        assert_eq!(page.read_with(cx, |p, _| p.scroll.offset().y), px(0.), "and back to the top");
        assert_eq!(words(HERE).len(), 41, "what is scrolled out is still there to copy");
    }

    /// A card that is pressed as a whole, with a path on it that can be copied too.
    struct Card {
        sel: Option<Selection>,
        pressed: usize,
        _escape: gpui::Subscription,
    }

    impl gpui::Render for Card {
        fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
            edge::new_frame();
            let on: Handler<Drag> = Arc::new(cx.listener(|this, act: &Drag, _, cx| {
                match *act {
                    Drag::Press(column, at, n) => {
                        this.sel = Some(Selection::press(column, at, n, &words(HERE)))
                    }
                    Drag::Extend(_, at) | Drag::To(_, at) => {
                        this.sel.as_mut().expect("pressed").extend(at, &words(HERE))
                    }
                    Drag::End => {}
                    Drag::Stop => this.sel = None,
                    Drag::Menu(..) => {}
                }
                cx.notify();
            }));
            let styled = gpui::StyledText::new("a/path");
            let layout = styled.layout().clone();
            let follows = Follows { pressed: true, ..Follows::default() };
            // scale: a line of 10.
            let text =
                gpui::div().w(px(100.)).h(px(10.)).text_size(px(10.)).line_height(px(10.)).child(styled);
            let text = grab(text, (HERE, 0.into()), "a/path".into(), layout, &on, follows);
            let card = gpui::div().id("card").w(px(300.)).h(px(50.)).child(text);
            let card = card.on_click(cx.listener(|this, _, _, _| this.pressed += 1));
            gpui::div().size_full().child(edge::watch()).child(card)
        }
    }

    #[gpui::test]
    fn a_press_on_text_in_a_card_presses_the_card_and_a_drag_selects(cx: &mut gpui::TestAppContext) {
        let (card, cx) =
            cx.add_window_view(|window, cx| Card { sel: None, pressed: 0, _escape: drag::watch(window, cx) });
        cx.run_until_parked();
        let now = |cx: &mut gpui::VisualTestContext| {
            card.read_with(cx, |c, _| (c.pressed, c.sel.map(|s| (s.ends().0.byte, s.ends().1.byte))))
        };
        down(cx, 1., 5., false);
        moves(cx, 2., 5.);
        up(cx, 2., 5.);
        assert_eq!(now(cx), (1, None), "a press, with a hand that shook");
        down(cx, 1., 5., false);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(now(cx), (1, None), "let go of, it selected nothing");
        up(cx, 1., 5.);
        down(cx, 1., 5., false);
        moves(cx, 90., 5.);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(now(cx).1, None, "Escape gives back what was");
        up(cx, 90., 5.);
        assert_eq!(now(cx), (1, None), "and the release that comes after it presses nothing");
        let before = 1;
        down(cx, 1., 5., false);
        moves(cx, 90., 5.);
        up(cx, 90., 5.);
        assert_eq!(now(cx), (before, Some((0, 6))), "the drag took the words and pressed nothing");
        down(cx, 200., 30., false);
        up(cx, 200., 30.);
        assert_eq!(now(cx).0, before + 1, "and the card hears the next press");
    }

    proptest! {
        /// The law of a text there was no room for: what shows of it is itself, and the dots are all the rest.
        #[test]
        fn a_cut_text_is_taken_where_it_shows(text in "[a-zé ]{4,20}", from in 0..20usize, to in 0..20usize) {
            let at: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
            let (from, to) = (at[from.min(to) % at.len()], at[from.max(to) % at.len()]);
            let (from, to) = (from.min(to), from.max(to));
            let drawn = format!("{}…{}", &text[..from], &text[to..]);
            for i in 0..=from {
                prop_assert_eq!(uncut(&text, &drawn, i), i);
            }
            for left in 0..=text.len() - to {
                prop_assert_eq!(uncut(&text, &drawn, drawn.len() - left), text.len() - left);
            }
            prop_assert_eq!(uncut(&text, &text, to), to);
        }
    }
}
