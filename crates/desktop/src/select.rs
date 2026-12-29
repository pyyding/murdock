use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    Bounds, Corners, CursorStyle, DispatchPhase, Div, FontStyle, FontWeight, HighlightStyle, Hitbox,
    HitboxBehavior, InteractiveElement, MouseButton, MouseMoveEvent, Pixels, Point, SharedString,
    StrikethroughStyle, StyledText, TextAlign, TextLayout, canvas, div, point, prelude::*, px, quad, size,
};

use crate::app::Handler;
use crate::inline::{Mark, Prose};
use crate::theme::{Theme, mono};
pub use murdock_kit::text::Page;
pub use murdock_kit::text::{
    Column, Drag, Follow, Follows, Link, Names, Place, Said, Selection, Spot, Tie, Words, asked, follow,
    grab, ground, hit, is_drawn, keep_off, link_at, list_mark, says,
};
use murdock_kit::text::{Reading, here, place, row_shift};

/// What is read together, and so selected together.
pub mod column {
    use super::Column;

    /// A pull request's page: its title, its description, every comment that stands open on it.
    pub const PAGE: Column = Column("page", 0);
    pub const COMMIT: Column = Column("commit", 0);
    pub const HISTORY: Column = Column("history", 0);
    pub const ERROR: Column = Column("error", 0);
    /// What the app's pages say themselves, where no column of its own stands.
    pub const WINDOW: Column = Column("window", 0);
    pub const SETTINGS: Column = Column("settings", 0);
    /// The commits of a version that waits, all of them.
    pub const WAITS: Column = Column("waits", 0);
    /// A comment being written, as it will be read.
    pub const PREVIEW: Column = Column("preview", 0);
    /// The line of facts over a page's title, and the list beside its text.
    pub const FACTS: Column = Column("facts", 0);
    pub const SIDE: Column = Column("side", 0);

    const CARD: usize = usize::MAX - 1;

    /// A card over the page. While one has the keyboard, no text behind it is selected.
    pub const fn card(name: &'static str) -> Column {
        Column(name, CARD)
    }

    /// Whether it lies over the page, and so may be read while a card does.
    pub fn is_over(column: Column) -> bool {
        column.1 == CARD || [table(0).0, toast(0).0].contains(&column.0)
    }

    /// The text of a report, in its box.
    pub const LOG: Column = card("log");

    pub const fn toast(id: u64) -> Column {
        Column("toast", id as usize)
    }

    /// One file's code, with the comments on it.
    pub const fn code(file: usize) -> Column {
        Column("code", file)
    }

    /// The file row `row` is of.
    pub fn code_of(files: &[Option<usize>], row: usize) -> Column {
        code(files.get(row).copied().flatten().unwrap_or(usize::MAX))
    }

    /// The words of one row of the code that are no code.
    pub const fn row(row: usize) -> Column {
        Column("row", row)
    }

    /// What the attachment `nth` says, open in the window.
    pub const fn artifact(nth: usize) -> Column {
        Column("artifact", nth)
    }

    /// A table opened over the page.
    pub const fn table(nth: usize) -> Column {
        Column("table", nth)
    }
}

/// The parts of a page, in reading order.
pub mod part {
    pub const TITLE: usize = 0;
    pub const BODY: usize = 1;
    pub const THREAD: usize = 2;

    /// The line a comment's own words begin at, under who wrote it and when.
    pub const SAYS: usize = 4;

    /// The item comment `n` of the page's `nth` thread is, in [`THREAD`].
    pub fn in_thread(nth: usize, n: usize) -> usize {
        nth * THREAD_ITEMS + n
    }

    pub fn of_thread(item: usize) -> (usize, usize) {
        (item / THREAD_ITEMS, item % THREAD_ITEMS)
    }

    /// More comments than one thread has.
    const THREAD_ITEMS: usize = 100_000;
}

pub fn is_code(column: Column) -> bool {
    column.0 == column::code(0).0
}

/// The column a text is drawn in, with what is selected and who hears a drag.
#[derive(Clone, Copy)]
pub struct Within<'a> {
    pub column: Column,
    pub sel: Option<&'a Selection>,
    pub on: &'a Handler<Drag>,
}

pub fn is_name(word: &str) -> bool {
    const KEYWORDS: &[&str] = &[
        "abstract",
        "as",
        "async",
        "await",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "continue",
        "crate",
        "debugger",
        "default",
        "delete",
        "do",
        "else",
        "enum",
        "export",
        "extends",
        "false",
        "final",
        "finally",
        "fn",
        "for",
        "from",
        "function",
        "if",
        "impl",
        "implements",
        "import",
        "in",
        "instanceof",
        "interface",
        "let",
        "loop",
        "match",
        "mod",
        "mut",
        "namespace",
        "new",
        "null",
        "package",
        "private",
        "protected",
        "pub",
        "public",
        "readonly",
        "ref",
        "return",
        "self",
        "static",
        "struct",
        "super",
        "switch",
        "this",
        "throw",
        "throws",
        "trait",
        "true",
        "try",
        "type",
        "typeof",
        "undefined",
        "use",
        "var",
        "void",
        "where",
        "while",
        "yield",
    ];
    !word.starts_with(|c: char| c.is_ascii_digit()) && !KEYWORDS.contains(&word)
}

pub fn prose(t: &Theme, within: Within, at: impl Into<Place>, said: impl Into<Said>) -> Div {
    let said = said.into();
    let p = Prose::plain(said.text.clone());
    written(t, within, (at.into(), said), &p)
}

pub fn written(t: &Theme, within: Within, at: (Place, Said), p: &Prose) -> Div {
    written_with(t, within, at, p, None)
}

pub fn written_with(
    t: &Theme,
    within: Within,
    at: (Place, Said),
    p: &Prose,
    click: Option<Handler<()>>,
) -> Div {
    written_in(Set::plain(), t, within, at, p, click)
}

thread_local! {
    static LENT: RefCell<Option<(Option<Selection>, Handler<Drag>)>> = const { RefCell::new(None) };
}

/// Lends the frame what is selected and who hears a drag: a card then only says its words, with [`read`].
pub fn lend(sel: Option<Selection>, on: Handler<Drag>) {
    LENT.set(Some((sel, on)));
}

/// `inner`, seen and not read: nothing in it is selected or can be, and it moves no place of the texts beside it.
pub struct Aside(gpui::AnyElement);

pub fn aside(inner: impl IntoElement) -> Aside {
    Aside(inner.into_any_element())
}

impl Aside {
    fn within<R>(&mut self, f: impl FnOnce(&mut gpui::AnyElement) -> R) -> R {
        let lent = LENT.take();
        let out = murdock_kit::text::aside(|| f(&mut self.0));
        LENT.set(lent);
        out
    }
}

impl gpui::Element for Aside {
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
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) -> (gpui::LayoutId, ()) {
        (self.within(|inner| inner.request_layout(window, cx)), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        _: &mut (),
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) {
        self.within(|inner| inner.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) {
        self.within(|inner| inner.paint(window, cx));
    }
}

/// Makes what is drawn in `el` one column, its texts in the order they are drawn, and lets a drag begin between
/// them.
pub fn page<E: InteractiveElement + IntoElement>(column: Column, el: E) -> Reading {
    piece(&Page::new(column), el)
}

/// The same with no drag from between its texts, for a page that is mostly rows and buttons.
pub fn plain_page(column: Column, el: impl IntoElement) -> Reading {
    Page::new(column).reads(el)
}

/// `el` with a drag that may begin between the texts of `column` in it.
pub fn grounded<E: InteractiveElement>(column: Column, el: E) -> E {
    match LENT.with_borrow(|lent| lent.as_ref().map(|(_, on)| on.clone())) {
        Some(on) => ground(el, column, &on),
        None => el,
    }
}

/// The same for one piece of a page, where buttons stand between it and the next.
pub fn piece<E: InteractiveElement + IntoElement>(page: &Page, el: E) -> Reading {
    page.reads(grounded(page.column(), el))
}

/// A text that is read, and so can be selected, in the column it is drawn in ([`page`]).
#[derive(IntoElement)]
pub struct Read {
    text: Prose,
    said: Said,
    /// Where it stands, if it was told. Else it is the next one drawn of the column round it.
    at: Option<(Column, Place)>,
    colours: Vec<(Range<usize>, HighlightStyle)>,
    mono: Vec<Range<usize>>,
    /// The pointer is the row's it stands in.
    pressed: bool,
}

/// Words that name or count what is read, and are not copied: a heading, a field's name, "2 open". A drag and the
/// keys pass over them.
pub fn label(text: impl Into<SharedString>) -> SharedString {
    text.into()
}

pub fn read(text: impl Into<SharedString>) -> Read {
    read_prose(Prose::plain(text))
}

/// The same, with what stands between backticks in code's letters, on no ground of its own.
pub fn read_ticked(text: impl Into<SharedString>) -> Read {
    let text = text.into();
    let (mut plain, mut code) = (String::new(), Vec::new());
    for (i, part) in text.split('`').enumerate() {
        if i % 2 == 1 {
            code.push(plain.len()..plain.len() + part.len());
        }
        plain.push_str(part);
    }
    Read { mono: code, ..read(plain) }
}

pub fn read_prose(text: Prose) -> Read {
    Read {
        said: text.text.clone().into(),
        text,
        at: None,
        colours: Vec::new(),
        mono: Vec::new(),
        pressed: false,
    }
}

/// The same at a place it is told: in a list that draws only what shows, and in a page whose texts have places of
/// their own.
pub fn read_at(column: Column, at: impl Into<Place>, said: impl Into<Said>) -> Read {
    let said = said.into();
    Read { at: Some((column, at.into())), said: said.clone(), ..read(said.text) }
}

impl Read {
    pub fn tie(mut self, tie: Tie) -> Self {
        self.said.tie = tie;
        self
    }

    /// What it copies: as many bytes as it draws, or the whole of what it draws the start of, with dots for the rest.
    pub fn says(mut self, said: Said) -> Self {
        self.said = said;
        self
    }

    /// Below a gap.
    pub fn apart(self) -> Self {
        self.tie(Tie::Apart)
    }

    /// On the same line as the one before it.
    pub fn beside(self) -> Self {
        self.tie(Tie::Space)
    }

    /// The next cell of a table's row.
    pub fn cell(self) -> Self {
        self.tie(Tie::Cell)
    }

    /// It stands in a row or a card that is pressed as a whole, and says so under the pointer. A press on a text
    /// that is read is always what it stands in's too, so one that does not say it still presses.
    pub fn pressed(mut self) -> Self {
        self.pressed = true;
        self
    }

    /// Code in its colours.
    pub fn coloured(mut self, colours: Vec<(Range<usize>, HighlightStyle)>) -> Self {
        self.colours = colours;
        self.said.lines = true;
        self
    }
}

impl RenderOnce for Read {
    fn render(self, window: &mut gpui::Window, _: &mut gpui::App) -> impl IntoElement {
        let t = Theme::of(window);
        let align = window.text_style().text_align;
        // With no page round it, as a piece in the lab has none, it is only drawn.
        let within = self.at.or_else(here).zip(LENT.with_borrow(|lent| lent.clone()));
        let Some(((column, at), (sel, on))) = within else {
            return body(t, &self.text, self.colours, self.mono, None, Lit::default(), align).0;
        };
        let drawn = &self.text.text;
        let sel = sel.and_then(|sel| sel.covers(column, at, self.said.text.len())).and_then(|r| {
            let (from, to) = (drawn.floor_char_boundary(r.start), drawn.floor_char_boundary(r.end));
            (from < to).then_some(from..to)
        });
        let (body, layout) = body(t, &self.text, self.colours, self.mono, sel, Lit::default(), align);
        let body = match self.pressed {
            true => body,
            false => body.cursor(CursorStyle::IBeam),
        };
        let follows = Follows { links: self.text.links, pressed: true, align, ..Follows::default() };
        grab(body, (column, at), self.said, layout, &on, follows)
    }
}

/// How text is set in something of its own, as a table's cell sets it.
pub struct Set<'a, F> {
    /// What stands round the text. All of it takes the press and the drag, so a drag that ends
    /// beside the letters still ends in that cell.
    pub around: F,
    /// The edge every row of the text keeps to.
    pub align: TextAlign,
    pub lit: Lit<'a>,
}

impl Set<'_, fn(Div) -> Div> {
    pub fn plain() -> Self {
        Set { around: |text| text, align: TextAlign::Left, lit: Lit::default() }
    }
}

/// What a search found in the text, and which of it is stood on.
#[derive(Clone, Copy, Default)]
pub struct Lit<'a> {
    pub found: &'a [Range<usize>],
    pub current: Option<(usize, usize)>,
}

impl Lit<'_> {
    /// What stands behind the letters, each piece once: the match stood on over what is selected, over the others.
    fn grounds(self, t: &Theme, selected: Option<Range<usize>>) -> Vec<(Range<usize>, HighlightStyle)> {
        let current = self.current.map(|(from, to)| from..to);
        let over = |set: &Option<Range<usize>>, at| set.as_ref().is_some_and(|r| r.contains(&at));
        let all = || self.found.iter().chain(&selected).chain(&current);
        let mut cuts: Vec<usize> = all().flat_map(|r| [r.start, r.end]).collect();
        cuts.sort_unstable();
        cuts.dedup();
        let ground = |at: usize| match () {
            _ if over(&current, at) => Some(t.find_current),
            _ if over(&selected, at) => Some(t.selection),
            _ => self.found.iter().any(|r| r.contains(&at)).then_some(t.find_match),
        };
        let pieces = cuts.windows(2).filter_map(|w| Some((w[0]..w[1], ground(w[0])?)));
        pieces.map(|(r, c)| (r, HighlightStyle { background_color: Some(c), ..Default::default() })).collect()
    }
}

/// Draws `p` as a text of `within`. `said` is what it copies, as many bytes as `p` draws.
pub fn written_in<F: FnOnce(Div) -> Div>(
    Set { around, align, lit }: Set<'_, F>,
    t: &Theme,
    Within { column, sel, on }: Within,
    (at, said): (Place, Said),
    p: &Prose,
    click: Option<Handler<()>>,
) -> Div {
    let selected = sel.and_then(|s| s.covers(column, at, p.text.len()));
    let (body, layout) = body(t, p, Vec::new(), Vec::new(), selected, lit, align);
    let follows = Follows { links: p.links.clone(), click, align, ..Follows::default() };
    grab(around(body.cursor(CursorStyle::IBeam)), (column, at), said, layout, on, follows)
}

/// `p` as it is drawn, with what of it is selected: in `colours` where it has its own, as code has, and in code's
/// letters at `letters`.
fn body(
    t: &Theme,
    p: &Prose,
    colours: Vec<(Range<usize>, HighlightStyle)>,
    letters: Vec<Range<usize>>,
    selected: Option<Range<usize>>,
    lit: Lit,
    align: TextAlign,
) -> (Div, TextLayout) {
    let text = p.text.clone();
    let links: Vec<Range<usize>> = p.links.iter().map(|(r, _)| r.clone()).collect();
    let runs = match colours.is_empty() {
        true => runs(t, text.len(), &p.code, &links, &p.marks),
        false => colours,
    };
    // Where two of them say the same of a letter, which is drawn is chance: no run has a ground of its own.
    let runs = gpui::combine_highlights(runs, lit.grounds(t, selected)).collect();
    let mut letters = [mono_runs(&text, &p.code), letters].concat();
    letters.sort_by_key(|r| r.start);
    let styled = StyledText::new(text.clone())
        .with_highlights(cut_at(runs, &letters))
        .with_font_family_overrides(letters.into_iter().map(|r| (r, mono().into())));
    let layout = styled.layout().clone();
    let body = div()
        .relative()
        .min_w_0()
        .text_align(align)
        .children(wash(t, p, layout.clone(), align))
        .child(styled)
        .children(link_wash(t, p, layout.clone(), align));
    (body, layout)
}

/// `runs` with a cut at each end of `letters`: gpui gives a run another font only as a whole, and says nothing of one
/// it leaves in the old.
fn cut_at(
    runs: Vec<(Range<usize>, HighlightStyle)>,
    letters: &[Range<usize>],
) -> Vec<(Range<usize>, HighlightStyle)> {
    match letters.is_empty() {
        true => runs,
        false => {
            let cuts = letters.iter().map(|r| (r.clone(), HighlightStyle::default()));
            gpui::combine_highlights(runs, cuts).collect()
        }
    }
}

/// What a text asks for before it is laid out: the width of its longest line when nothing wraps,
/// and the widths of the pieces no line may break (a word with the space after it).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Asks {
    pub line: f32,
    pieces: Vec<Word>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Word {
    wide: f32,
    /// The text has a line break of its own after it.
    ends: bool,
}

impl Asks {
    /// Its longest piece: given this much, the text wraps only between words.
    pub fn word(&self) -> f32 {
        self.pieces.iter().map(|p| p.wide).fold(0., f32::max)
    }

    /// The least width that sets the text in `lines` lines at most, breaking only between words
    /// and wherever the text has a break of its own.
    pub fn in_lines(&self, lines: usize) -> f32 {
        let fits = |width: f32| {
            let (mut used, mut row, mut ended) = (1, 0f32, false);
            for piece in &self.pieces {
                if row > 0. && (ended || row + piece.wide > width) {
                    (used, row) = (used + 1, 0.);
                }
                row += piece.wide;
                ended = piece.ends;
            }
            used <= lines
        };
        // A row is some pieces one after the other, so the least width is one of those sums.
        let mut rows: Vec<f32> = (0..self.pieces.len())
            .flat_map(|from| {
                self.pieces[from..].iter().scan(0f32, |row, piece| {
                    *row += piece.wide;
                    Some(*row)
                })
            })
            .collect();
        rows.sort_by(f32::total_cmp);
        rows.into_iter().find(|w| *w >= self.word() && fits(*w)).unwrap_or(self.line)
    }
}

/// The faces `written` draws `text` of `p` in, for measuring: every run's family, weight and slope.
fn faces(p: &Prose, text: &str, weight: FontWeight) -> Vec<gpui::TextRun> {
    let in_code = mono_runs(text, &p.code);
    let mut cuts = vec![0, text.len()];
    cuts.extend(in_code.iter().chain(p.marks.iter().map(|(r, _)| r)).flat_map(|r| [r.start, r.end]));
    cuts.retain(|c| text.is_char_boundary(*c));
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .map(|w| {
            let within = |r: &Range<usize>| r.start <= w[0] && w[1] <= r.end;
            let marked = |m: Mark| p.marks.iter().any(|(r, k)| *k == m && within(r));
            let mut font =
                crate::theme::font(if in_code.iter().any(within) { mono() } else { crate::theme::SANS });
            font.weight = if marked(Mark::Strong) { FontWeight::SEMIBOLD } else { weight };
            if marked(Mark::Em) {
                font.style = FontStyle::Italic;
            }
            gpui::TextRun {
                len: w[1] - w[0],
                font,
                color: gpui::Hsla::default(),
                background_color: None,
                underline: None,
                strikethrough: None,
            }
        })
        .collect()
}

/// What `p` asks for as `written` draws it at `size`. The font is the app's own
/// (`theme::font`) and the breaks are gpui's own, so what is measured is what is drawn.
pub fn asks(p: &Prose, size: f32, weight: FontWeight, shaper: &gpui::WindowTextSystem) -> Asks {
    if p.text.is_empty() {
        return Asks::default();
    }
    // `layout_line` takes one line; a break in the text is a space to it, and as many bytes.
    let text: SharedString = p.text.replace('\n', " ").into();
    let runs = faces(p, &text, weight);
    let line = shaper.layout_line(text.clone(), px(size), &runs, None);
    let at = |byte: usize| f32::from(line.x_for_index(byte));
    let ends = |byte: usize| byte > 0 && p.text.as_bytes()[byte - 1] == b'\n';
    let breaks = icu_segmenter::LineSegmenter::new_for_non_complex_scripts(Default::default());
    let (mut from, mut pieces) = (0., Vec::new());
    for b in breaks.segment_str(&text) {
        let to = at(b);
        if to > from {
            // A piece before a break of the text's own ends with its last letter.
            let wide = if ends(b) { at(b - 1) } else { to } - from;
            pieces.push(Word { wide, ends: ends(b) });
        }
        from = to;
    }
    let width = f32::from(line.width);
    if width > from {
        pieces.push(Word { wide: width - from, ends: false });
    }
    // Its longest line, the space that stands for each break left out.
    let (mut longest, mut began) = (0f32, 0f32);
    for (i, _) in p.text.match_indices('\n') {
        longest = longest.max(at(i) - began);
        began = at(i + 1);
    }
    Asks { line: longest.max(width - began), pieces }
}

/// The text of `p` with a line break in place of the space at every wrap in `width`, or nothing
/// where it does not wrap. gpui counts the space a row ends in as part of that row, so a row set to
/// the right or the middle stands that much short of its edge, and a break has no width. The breaks
/// are gpui's own, and the bytes are as many, so selection, links and code names still fit.
pub fn broken(
    p: &Prose,
    size: f32,
    weight: FontWeight,
    shaper: &gpui::WindowTextSystem,
    width: f32,
) -> Option<SharedString> {
    if p.text.is_empty() || width <= 0. {
        return None;
    }
    let runs = faces(p, &p.text, weight);
    let lines = shaper.shape_text(p.text.clone(), px(size), &runs, Some(px(width)), None).ok()?;
    let mut out = p.text.as_bytes().to_vec();
    let (mut from, mut any) = (0, false);
    for (line, text) in lines.iter().zip(p.text.split('\n')) {
        for wrap in line.wrap_boundaries() {
            let glyph = &line.unwrapped_layout.runs[wrap.run_ix].glyphs[wrap.glyph_ix];
            let space = (from + glyph.index).checked_sub(1).filter(|at| out[*at] == b' ');
            if let Some(at) = space {
                out[at] = b'\n';
                any = true;
            }
        }
        from += text.len() + 1;
    }
    any.then(|| String::from_utf8(out).ok()).flatten().map(SharedString::from)
}

/// A title is one colour. An issue key or an address in it takes the title's own, and only the pointer
/// on it says it is a link, with a line under it and the hand.
pub fn in_title(t: &Theme, ink: gpui::Hsla) -> Theme {
    Theme { text_accent: ink, ..*t }
}

pub fn linked_line(t: &Theme, p: &Prose) -> Div {
    let text = p.text.clone();
    let links: Vec<Range<usize>> = p.links.iter().map(|(r, _)| r.clone()).collect();
    let styled =
        StyledText::new(text.clone()).with_highlights(runs(t, text.len(), &p.code, &links, &p.marks));
    let layout = styled.layout().clone();
    let (at_down, at_up) = (layout.clone(), layout.clone());
    let targets = Rc::new(p.links.clone());
    let (targets_down, targets_up) = (targets.clone(), targets);
    let pressed: Rc<Cell<Option<usize>>> = Rc::default();
    let (pressed_down, pressed_up) = (pressed.clone(), pressed);
    div()
        .relative()
        .child(styled)
        .children(link_wash(t, p, layout, TextAlign::Left))
        .on_mouse_down(MouseButton::Left, move |ev, _, cx| {
            if let Some(i) = link_at(&targets_down, hit(&at_down, ev.position)) {
                cx.stop_propagation();
                pressed_down.set(Some(i));
            }
        })
        .on_mouse_up(MouseButton::Left, move |ev, _, cx| {
            if let Some(i) = pressed_up.take() {
                cx.stop_propagation();
                if link_at(&targets_up, hit(&at_up, ev.position)) == Some(i) {
                    follow(&targets_up[i].1, cx);
                }
            }
        })
}

/// What is drawn in code's letters: each span, and the one sign beside it. The box of a span reaches over its ends,
/// and only a space or a stop as wide as code's leaves a gap there that looks like one between words.
fn mono_runs(text: &str, code: &[Range<usize>]) -> Vec<Range<usize>> {
    let b = text.as_bytes();
    let gives = |at: Option<usize>| {
        at.is_some_and(|i| b.get(i).is_some_and(|c| *c == b' ' || c.is_ascii_punctuation()))
    };
    let mut out: Vec<Range<usize>> = Vec::with_capacity(code.len());
    for r in code {
        let start = if gives(r.start.checked_sub(1)) { r.start - 1 } else { r.start };
        let end = if gives(Some(r.end)) { r.end + 1 } else { r.end };
        match out.last_mut() {
            Some(last) if last.end >= start => last.end = last.end.max(end),
            _ => out.push(start..end),
        }
    }
    out
}

const CODE_PAD_X: f32 = 3.5;
const CODE_PAD_Y: f32 = 1.5;
const CODE_RADIUS: f32 = 4.;

/// Painted under the text rather than given to it as a highlight run: gpui fills a run's
/// background for the **whole line box**.
///
/// It reads the layout in paint only: in prepaint the text after it has no bounds yet, and
/// asking would panic.
fn wash(t: &Theme, p: &Prose, layout: TextLayout, align: TextAlign) -> Option<impl IntoElement> {
    if p.code.is_empty() {
        return None;
    }
    let (text, code, tint) = (p.text.clone(), p.code.clone(), t.code_ground());
    Some(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                for span in &code {
                    for piece in pieces(&layout, align, &text, span.clone(), bounds) {
                        let ends = |on: bool| if on { px(CODE_RADIUS) } else { px(0.) };
                        let corners = Corners {
                            top_left: ends(piece.first),
                            bottom_left: ends(piece.first),
                            top_right: ends(piece.last),
                            bottom_right: ends(piece.last),
                        };
                        window.paint_quad(quad(
                            piece.bounds,
                            corners,
                            tint,
                            px(0.),
                            gpui::transparent_black(),
                            gpui::BorderStyle::default(),
                        ));
                    }
                }
            },
        )
        .absolute()
        .size_full(),
    )
}

/// This canvas comes **after** the text in the tree, unlike `wash`: the hitboxes are placed in
/// prepaint, which needs the text's layout, and the text has one only once its own prepaint
/// has run.
fn link_wash(t: &Theme, p: &Prose, layout: TextLayout, align: TextAlign) -> Option<impl IntoElement> {
    if p.links.is_empty() {
        return None;
    }
    let text = p.text.clone();
    let links: Vec<Range<usize>> = p.links.iter().map(|(r, _)| r.clone()).collect();
    let accent = t.text_accent;
    Some(
        canvas(
            move |bounds, window, _| {
                let mut out: Vec<LinkPieces> = Vec::new();
                for span in &links {
                    let descent =
                        layout.line_layout_for_index(span.start).map(|l| l.descent()).unwrap_or(px(0.));
                    let pieces = pieces(&layout, align, &text, span.clone(), bounds);
                    let hitboxes = pieces
                        .iter()
                        .map(|p| window.insert_hitbox(p.bounds, HitboxBehavior::Normal))
                        .collect();
                    out.push((pieces.into_iter().map(|p| (p.bounds, descent)).collect(), hitboxes));
                }
                out
            },
            move |_, links, window, _| {
                // A hitbox says where the pointer is but asks for no frame when it arrives or
                // leaves, so the underline would wait for whatever redraws next. Ask for one
                // whenever the pointer crosses a link's edge, the way a div's `hover` does.
                let all: Vec<Hitbox> = links.iter().flat_map(|(_, h)| h.iter().cloned()).collect();
                let was = all.iter().any(|h| h.is_hovered(window));
                let seen = Cell::new(was);
                window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, _| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let now = all.iter().any(|h| h.is_hovered(window));
                    if seen.replace(now) != now {
                        window.refresh();
                    }
                });
                for (pieces, hitboxes) in &links {
                    for hitbox in hitboxes {
                        window.set_cursor_style(CursorStyle::PointingHand, hitbox);
                    }
                    if !hitboxes.iter().any(|h| h.is_hovered(window)) {
                        continue;
                    }
                    for (b, descent) in pieces {
                        let y = b.bottom() - px(CODE_PAD_Y) - *descent + px(1.5);
                        let line = Bounds::new(
                            point(b.left() + px(CODE_PAD_X), y),
                            size(b.size.width - px(CODE_PAD_X * 2.), px(1.)),
                        );
                        window.paint_quad(quad(
                            line,
                            Corners::default(),
                            accent,
                            px(0.),
                            gpui::transparent_black(),
                            gpui::BorderStyle::default(),
                        ));
                    }
                }
            },
        )
        .absolute()
        .size_full(),
    )
}

type LinkPieces = (Vec<(Bounds<Pixels>, Pixels)>, Vec<Hitbox>);

struct Piece {
    bounds: Bounds<Pixels>,
    first: bool,
    last: bool,
}

fn pieces(
    layout: &TextLayout,
    align: TextAlign,
    text: &str,
    span: Range<usize>,
    at_bounds: Bounds<Pixels>,
) -> Vec<Piece> {
    let (mut out, mut at) = (Vec::new(), span.start);
    let (ascent, descent) = match layout.line_layout_for_index(span.start) {
        Some(line) => (line.ascent(), line.descent()),
        None => return out,
    };
    let line_height = layout.line_height();
    let top = (line_height - ascent - descent) / 2. - px(CODE_PAD_Y);
    let height = ascent + descent + px(CODE_PAD_Y * 2.);
    let head = |i: usize| glyph_start(layout, align, text, i, at_bounds.left());
    while at < span.end {
        let Some(start) = head(at) else { break };
        let starts: Vec<usize> =
            text[at..span.end].char_indices().map(|(o, _)| at + o).chain([span.end]).collect();
        let past = starts.partition_point(|i| *i == at || head(*i).is_some_and(|p| p.y == start.y));
        let end = starts.get(past).copied().unwrap_or(span.end);
        let stop = at + text[at..end].trim_end().len();
        let edge =
            place(layout, align, stop).filter(|p| p.y == start.y).map(|p| p.x).unwrap_or(at_bounds.right());
        let (first, last) = (at == span.start, end == span.end);
        let left = start.x - if first { px(CODE_PAD_X) } else { px(0.) };
        let width = (edge - left) + if last { px(CODE_PAD_X) } else { px(0.) };
        out.push(Piece { bounds: Bounds::new(point(left, start.y + top), size(width, height)), first, last });
        at = end;
    }
    out
}

/// An index a wrap fell on belongs to two rows — it ends the one above and begins the one
/// below — and a layout answers with the row above, which is the right answer for text ending
/// there and the wrong one for a glyph starting there.
fn glyph_start(
    layout: &TextLayout,
    align: TextAlign,
    text: &str,
    i: usize,
    left: Pixels,
) -> Option<Point<Pixels>> {
    let here = place(layout, align, i)?;
    let Some(c) = text[i..].chars().next() else { return Some(here) };
    match layout.position_for_index(i + c.len_utf8()) {
        Some(next) if next.y > here.y => {
            let row = next.y + layout.line_height() / 2.;
            Some(point(left + row_shift(layout, align, row), next.y))
        }
        _ => Some(here),
    }
}

fn runs(
    t: &Theme,
    len: usize,
    code: &[Range<usize>],
    links: &[Range<usize>],
    marks: &[(Range<usize>, Mark)],
) -> Vec<(Range<usize>, HighlightStyle)> {
    if code.is_empty() && links.is_empty() && marks.is_empty() {
        return Vec::new();
    }
    let mut cuts = vec![0, len];
    cuts.extend(code.iter().chain(links).chain(marks.iter().map(|(r, _)| r)).flat_map(|r| [r.start, r.end]));
    cuts.retain(|c| *c <= len);
    cuts.sort_unstable();
    cuts.dedup();
    let within = |set: &[Range<usize>], from, to| set.iter().any(|r| r.start <= from && to <= r.end);
    let mut out = Vec::new();
    for w in cuts.windows(2) {
        let (from, to) = (w[0], w[1]);
        let is_code = within(code, from, to);
        let is_link = within(links, from, to);
        let marked = |m: Mark| marks.iter().any(|(r, k)| *k == m && r.start <= from && to <= r.end);
        let (strong, em, struck) = (marked(Mark::Strong), marked(Mark::Em), marked(Mark::Strike));
        if !is_code && !is_link && !strong && !em && !struck {
            continue;
        }
        out.push((
            from..to,
            HighlightStyle {
                color: if is_link { Some(t.text_accent) } else { is_code.then_some(t.text) },
                font_weight: strong.then_some(FontWeight::SEMIBOLD),
                font_style: em.then_some(FontStyle::Italic),
                strikethrough: struck.then_some(StrikethroughStyle { thickness: px(1.), color: None }),
                ..Default::default()
            },
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::PAPER;

    /// As they are drawn, with what is selected.
    fn runs(
        t: &Theme,
        len: usize,
        code: &[Range<usize>],
        links: &[Range<usize>],
        marks: &[(Range<usize>, Mark)],
        selected: Option<Range<usize>>,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let runs = super::runs(t, len, code, links, marks);
        gpui::combine_highlights(runs, Lit::default().grounds(t, selected)).collect()
    }

    #[test]
    fn code_in_a_note_is_a_run_of_its_own_whatever_is_selected() {
        let lit = HighlightStyle { background_color: Some(PAPER.selection), ..Default::default() };
        for selected in [None, Some(0..20), Some(8..12), Some(2..9), Some(12..20)] {
            let runs = selected.iter().map(|r| (r.clone(), lit)).collect();
            let ranges: Vec<_> =
                cut_at(runs, std::slice::from_ref(&(6..15))).into_iter().map(|(r, _)| r).collect();
            let outside = |r: &Range<usize>| r.end <= 6 || r.start >= 15;
            assert!(ranges.iter().all(|r| outside(r) || (6 <= r.start && r.end <= 15)), "{ranges:?}");
            let code: usize = ranges.iter().filter(|r| !outside(r)).map(|r| r.len()).sum();
            assert_eq!(code, 9, "{ranges:?}");
        }
    }

    #[test]
    fn the_sign_beside_a_code_span_is_drawn_mono_and_runs_stay_disjoint() {
        let text = "call foo then bar baz, or (qux)";
        let at = |w: &str| {
            let s = text.find(w).unwrap();
            s..s + w.len()
        };
        let runs = mono_runs(text, &[at("foo"), at("bar"), at("baz"), at("qux")]);
        assert_eq!(&text[runs[0].clone()], " foo ");
        assert_eq!(&text[runs[1].clone()], " bar baz,", "one space shared, one run, and the comma after it");
        assert_eq!(&text[runs[2].clone()], "(qux)", "a sign gives its room as a space does");
        assert_eq!(mono_runs("a foos", &[Range { start: 2, end: 5 }]), vec![1..5], "a letter does not");
        assert!(runs.windows(2).all(|w| w[0].end <= w[1].start));
        assert_eq!(mono_runs("x", &[Range { start: 0, end: 1 }]), vec![Range { start: 0, end: 1 }]);
    }

    /// "on" and the box of `free` nearly touched.
    #[test]
    fn the_gap_beside_a_box_is_one_between_words() {
        let platform = gpui_platform::current_platform(true);
        let system = std::sync::Arc::new(gpui::TextSystem::new(platform.text_system()));
        let shaper = gpui::WindowTextSystem::new(system);
        let text = "a minute on free, or (team) now";
        let at = |w: &str| text.find(w).map(|s| s..s + w.len()).unwrap();
        let p = Prose { code: vec![at("free"), at("team")], ..Prose::plain(text) };
        for size in [13., 15., 16., 20.] {
            let line = shaper.layout_line(text, px(size), &faces(&p, text, FontWeight::NORMAL), None);
            let x = |i: usize| f32::from(line.x_for_index(i));
            let word = x(at("minute").start) - x(1);
            let before = x(at("free").start) - CODE_PAD_X - x(at("on").end);
            let after = x(at("now").start) - x(at(")").end);
            assert!(
                (word..word * 1.7).contains(&before),
                "{before} before a box, {word} between words, at {size}"
            );
            assert!(after >= word * 0.99, "{after} after the sign, {word} between words, at {size}");
        }
        // And it is drawn as it is measured: gpui lets a run that reaches over an end of these keep its own font.
        let letters = mono_runs(text, &p.code);
        let drawn = cut_at(runs(&PAPER, text.len(), &p.code, &[], &[], Some(0..text.len())), &letters);
        for (run, _) in &drawn {
            let over = |m: &Range<usize>| run.start < m.end && m.start < run.end;
            let within = |m: &Range<usize>| m.start <= run.start && run.end <= m.end;
            assert!(letters.iter().all(|m| !over(m) || within(m)), "{run:?} of {letters:?}");
        }
        let covered = |m: &Range<usize>| drawn.iter().any(|(r, _)| r.start == m.start);
        assert!(letters.iter().all(covered), "{letters:?} in {drawn:?}");
    }

    /// `StyledText::compute_runs` walks the runs in order and subtracts the gap before each,
    /// so an unsorted or overlapping list draws nonsense at best and underflows at worst.
    fn well_formed(runs: &[(Range<usize>, HighlightStyle)], len: usize) {
        let mut at = 0;
        for (r, _) in runs {
            assert!(r.start >= at, "{r:?} starts before {at}");
            assert!(r.start < r.end, "{r:?} is empty");
            assert!(r.end <= len, "{r:?} runs past {len}");
            at = r.end;
        }
    }

    #[test]
    fn a_key_in_a_title_has_the_colour_of_the_title() {
        let t = in_title(&PAPER, PAPER.text_muted);
        let out = runs(&t, 20, &[], &[Range { start: 0, end: 7 }], &[], None);
        assert_eq!(out[0].1.color, Some(PAPER.text_muted));
        assert_eq!(
            runs(&PAPER, 20, &[], &[Range { start: 0, end: 7 }], &[], None)[0].1.color,
            Some(PAPER.text_accent)
        );
    }

    #[test]
    fn links_are_runs_of_their_own_beside_code_and_the_selection() {
        let (code, links) = (vec![Range { start: 12, end: 13 }], vec![0..5, 20..25]);
        let out = runs(&PAPER, 26, &code, &links, &[], Some(3..22));
        well_formed(&out, 26);
        let link = out.iter().find(|(r, _)| *r == (0..3)).expect("the unselected head of the first link");
        assert!(link.1.color == Some(PAPER.text_accent) && link.1.background_color.is_none());
        let both = out.iter().find(|(r, _)| *r == (3..5)).expect("the selected tail of it");
        assert!(both.1.color == Some(PAPER.text_accent) && both.1.background_color.is_some());
        let code_run = out.iter().find(|(r, _)| *r == (12..13)).expect("the code span");
        assert_eq!(code_run.1.color, Some(PAPER.text));
        let sel_only = out.iter().find(|(r, _)| *r == (13..20)).expect("selected plain text");
        assert!(sel_only.1.color.is_none());
        assert_eq!(link_at(&[(0..5, "u".into())], 4), Some(0));
        assert_eq!(link_at(&[(0..5, "u".into())], 5), None, "the byte after a link is not in it");
    }

    #[test]
    fn a_selection_across_a_code_span_cuts_at_both_edges() {
        let code = [Range { start: 4, end: 17 }];
        let runs = runs(&PAPER, 22, &code, &[], &[], Some(10..20));
        well_formed(&runs, 22);
        assert_eq!(runs.iter().map(|(r, _)| r.clone()).collect::<Vec<_>>(), [4..10, 10..17, 17..20]);
        assert_eq!(runs[0].1.background_color, None, "a code span's tint is painted under it");
        assert_eq!(runs[1].1.background_color, Some(PAPER.selection), "code and selected");
        assert_eq!(runs[1].1.color, Some(PAPER.text), "still drawn as code");
        assert_eq!(runs[2].1.color, None, "selected prose keeps the caller's colour");
    }

    #[test]
    fn plain_prose_is_one_run_or_none() {
        assert!(runs(&PAPER, 10, &[], &[], &[], None).is_empty());
        let one = runs(&PAPER, 10, &[], &[], &[], Some(2..6));
        assert_eq!(one.len(), 1);
        well_formed(&one, 10);
    }

    #[test]
    fn a_match_in_prose_is_lit_under_the_selection_and_the_one_stood_on_over_it() {
        let lit = Lit { found: &[0..4, 8..12, 16..20], current: Some((16, 20)) };
        let grounds = lit.grounds(&PAPER, Some(10..18));
        let (found, chosen, current) = (PAPER.find_match, PAPER.selection, PAPER.find_current);
        let drawn: Vec<_> = grounds.iter().map(|(r, s)| (r.clone(), s.background_color.unwrap())).collect();
        let want = [
            (0..4, found),
            (8..10, found),
            (10..12, chosen),
            (12..16, chosen),
            (16..18, current),
            (18..20, current),
        ];
        assert_eq!(drawn, want);
        assert!(Lit::default().grounds(&PAPER, None).is_empty());
    }

    #[test]
    fn code_spans_with_no_selection_are_the_runs() {
        let runs = runs(&PAPER, 30, &[2..6, 11..14], &[], &[], None);
        well_formed(&runs, 30);
        assert_eq!(runs.iter().map(|(r, _)| r.clone()).collect::<Vec<_>>(), [2..6, 11..14]);
    }

    #[test]
    fn a_keyword_or_a_number_is_not_a_name_to_peek_at() {
        let text = "return await stripe.charges.create({ amount: 2000 });";
        let name_at =
            |text: &str, byte| murdock_kit::text::word_at(text, byte).filter(|w| is_name(&text[w.clone()]));
        assert_eq!(name_at(text, 2), None, "return");
        assert_eq!(name_at(text, 8), None, "await");
        assert_eq!(name_at(text, 15), Some(13..19), "stripe");
        assert_eq!(name_at(text, 30), Some(28..34), "create");
        assert_eq!(name_at(text, 46), None, "2000");
        assert_eq!(name_at("this.customers", 1), None, "this");
        assert_eq!(name_at("const $http = 1", 7), Some(6..11));
    }

    #[test]
    fn a_text_says_the_least_width_that_sets_it_in_so_many_lines() {
        let pieces = [50., 30., 40., 20.].map(|wide| Word { wide, ends: false }).to_vec();
        let asks = Asks { line: 140., pieces };
        assert_eq!(asks.word(), 50.);
        assert_eq!(asks.in_lines(1), 140.);
        assert_eq!(asks.in_lines(2), 80.);
        assert_eq!(asks.in_lines(3), 60.);
        assert_eq!(asks.in_lines(4), 50.);
        assert_eq!(asks.in_lines(9), 50., "never under its longest word");
        assert_eq!(Asks::default().in_lines(3), 0.);
    }

    /// A text with breaks of its own (`<br>` in a cell): its line is its longest line, and no width
    /// sets it in fewer lines than it has.
    #[gpui::test]
    fn a_text_with_breaks_of_its_own_asks_for_its_longest_line(cx: &mut gpui::TestAppContext) {
        let shaper = cx.update(|cx| gpui::WindowTextSystem::new(cx.text_system().clone()));
        let asked = |text: &str| asks(&Prose::plain(text), 10., FontWeight::NORMAL, &shaper);
        // Every letter is 6 wide here.
        assert_eq!(asked("aaaa bbbb").line, 54.);
        let two = asked("aaaa bb\ncccc");
        assert_eq!(two.line, 42., "its longest line, the break left out");
        assert_eq!(two.in_lines(2), 42., "two lines as written");
        assert_eq!(two.in_lines(1), 42., "no width makes one of them, so it asks for its line");
        assert_eq!(two.in_lines(3), 30., "three, with the first line wrapped");
    }

    /// gpui counts the space a row ends in as part of the row, so the
    /// upper rows of a heading set to the right stood a space short of the edge. The space at each
    /// wrap becomes a break: as many bytes, and nothing where nothing wraps.
    #[gpui::test]
    fn the_space_at_a_wrap_becomes_a_break(cx: &mut gpui::TestAppContext) {
        let shaper = cx.update(|cx| gpui::WindowTextSystem::new(cx.text_system().clone()));
        let parted = |text: &str, width: f32| {
            broken(&Prose::plain(text), 10., FontWeight::NORMAL, &shaper, width).map(|t| t.to_string())
        };
        // Every letter is 6 wide: 72 takes twelve.
        assert_eq!(parted("Monthly active Workspaces", 72.).as_deref(), Some("Monthly\nactive\nWorkspaces"));
        assert_eq!(parted("Monthly active", 200.), None, "nothing wraps");
        assert_eq!(parted("first\nthen second one", 72.).as_deref(), Some("first\nthen second\none"));
        assert_eq!(
            parted("abcdefghijklmnopqrstuvwxyz", 72.),
            None,
            "a word broken inside has no space to turn"
        );
    }

    /// "4,000" was drawn "4,00" and "0" under it, because the app
    /// draws numbers in figures of one width and the column was measured in the font's own. This
    /// goes through the platform's real text system; the one tests get gives every letter one width.
    #[test]
    fn a_column_of_numbers_is_measured_in_the_figures_it_is_drawn_in() {
        let platform = gpui_platform::current_platform(true);
        let system = std::sync::Arc::new(gpui::TextSystem::new(platform.text_system()));
        let shaper = gpui::WindowTextSystem::new(system);
        for text in ["4,000", "1,234,567", "c10", "600/min", "48,112", "0000000000"] {
            let asked = asks(&Prose::plain(text), 13., FontWeight::NORMAL, &shaper);
            let drawn = gpui::TextRun {
                len: text.len(),
                font: crate::theme::font(crate::theme::SANS),
                color: gpui::Hsla::default(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            // What a table's column gives it: a whole point over what it asked for.
            let room = px(asked.line.ceil() + 1.);
            let lines = shaper.shape_text(text.into(), px(13.), &[drawn], Some(room), None).unwrap();
            let rows: usize = lines.iter().map(|l| l.wrap_boundaries().len() + 1).sum();
            assert_eq!(rows, 1, "{text} breaks in the {} it asked for", asked.line);
        }
    }

    /// Three rows set to the right in a box of 40: "aaaa ", "bbbb " and "cc", every letter 6 wide.
    struct Aligned;

    thread_local! {
        static HEARD: Cell<Option<usize>> = const { Cell::new(None) };
    }

    impl gpui::Render for Aligned {
        fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let on: Handler<Drag> = std::sync::Arc::new(|drag, _, _| {
                if let Drag::Press(_, at, _) = drag {
                    HEARD.set(Some(at.byte));
                }
            });
            let set = Set { align: TextAlign::Right, ..Set::plain() };
            let p = Prose::plain("aaaa bbbb cc");
            let within = Within { column: column::table(0), sel: None, on: &on };
            let said = (0.into(), p.text.clone().into());
            let text = written_in(set, &crate::theme::PAPER, within, said, &p, None);
            div()
                .w(px(40.))
                // glyph: the test's text system sets every letter 0.6 of this wide.
                .text_size(px(10.))
                .line_height(px(20.))
                .child(text.debug_selector(|| "text".into()))
        }
    }

    /// gpui sets each row of such text against the right edge, and says
    /// which letter is under the pointer as if every row began at the left.
    #[gpui::test]
    fn a_press_on_a_row_set_to_the_right_lands_on_the_letter_under_it(cx: &mut gpui::TestAppContext) {
        HEARD.set(None);
        let (_, cx) = cx.add_window_view(|_, _| Aligned);
        cx.run_until_parked();
        let text = cx.debug_bounds("text").expect("the text is drawn");
        assert_eq!(f32::from(text.size.height), 60., "on three rows: {text:?}");
        let mut pressed = |row: f32, letters: f32, into: f32| {
            let at = point(text.right() - px(letters * 6. - into), text.top() + px(row * 20. + 10.));
            cx.simulate_mouse_down(at, MouseButton::Left, gpui::Modifiers::none());
            cx.simulate_mouse_up(at, MouseButton::Left, gpui::Modifiers::none());
            HEARD.take()
        };
        assert_eq!(pressed(0., 5., 2.), Some(0), "the first a");
        assert_eq!(pressed(1., 5., 2.), Some(5), "the first b, which stands where the row begins");
        assert_eq!(pressed(2., 2., 2.), Some(10), "the first c");
        assert_eq!(pressed(2., 2., 8.), Some(11), "the second c");
    }
}
