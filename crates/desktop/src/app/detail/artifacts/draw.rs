//! One artifact, small as a tile and large as it fits. Nothing here reads a file: what is not looked up yet
//! keeps its place.

use super::lined::{Lined, Reader, Room};
use super::looked::{MOST_ROWS, ON_A_TILE, Seen, first_lines, heading};
use super::pages::Face;
use super::pieces::{Piece, What, in_a_line};
use super::zoomed;
use crate::app::media::{Kind, OLD, Paper, Shown, kept, play_mark, whereabouts};
use crate::app::{Load, Main, artifact_page};
use crate::change::{Change, ShownArtifact};
use crate::icon::{self, Icon};
use crate::page;
use crate::pictures::Press;
use crate::pictures::img;
use crate::rule::{Parts, Ruled as _, Side};
use crate::scroll::{self, Ground};
use crate::select::{self, Place, Said, Tie};
use crate::theme::{Theme, mono};
use crate::typo::{Role, Size, Typeset};
use crate::ui::{Tip, Tips, button, meta};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, FontWeight, MouseButton, MouseDownEvent, ObjectFit,
    PinchEvent, ScrollHandle, SharedString, Stateful, Window, div, px,
};
use murdock_kit::drop::Files;
use std::sync::Arc;

pub(super) const TILE_W: f32 = 160.;
pub(super) const TILE_H: f32 = 100.;
/// The place of a picture nothing is known of yet: a window's.
const UNKNOWN: (f32, f32) = (1440., 900.);
const PAPER_PAD: f32 = 28.;
pub(super) const ROW_H: f32 = 32.;
const COLUMN_W: f32 = 160.;
/// How much of the first column that does not fit is seen: its words run into the edge.
const PEEKS: f32 = 0.3;
/// The line under a table that goes on.
const MORE_H: f32 = 36.;

/// `size` as large as it fits into `room`, and no larger than it is.
pub(super) fn fitted((w, h): (f32, f32), room: (f32, f32)) -> (f32, f32) {
    let k = (room.0 / w).min(room.1 / h).min(1.);
    ((w * k).floor().max(1.), (h * k).floor().max(1.))
}

pub(super) fn is_html(s: &ShownArtifact) -> bool {
    s.a.kind == murdock_core::forge::artifacts::Kind::Html
}

impl Main {
    /// An artifact small: its picture, its name and where it is. `chosen` says whether it is the one shown
    /// large, where one is.
    pub(super) fn tile(
        &self,
        i: usize,
        p: &Piece,
        chosen: Option<bool>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let face = self.tile_face(i, p, t, cx);
        let stale = p.stale();
        // The one small line says what matters more, and the tooltip the other.
        let (says, place) = match (&stale, p.local) {
            (Some(_), local) => (meta(t, OLD).text_color(t.warning), Some(whereabouts(local).into())),
            (None, true) => (meta(t, "This computer"), None),
            (None, false) => (meta(t, "Pull request"), None),
        };
        let more: Vec<SharedString> = [p.from.clone(), place, stale].into_iter().flatten().collect();
        let (group, lit) = (SharedString::from(format!("artifact-{i}")), t.text_placeholder);
        let picture = part(i, "face")
            .relative()
            .flex_none()
            .w(px(TILE_W))
            .h(px(TILE_H))
            .rounded_lg()
            .overflow_hidden()
            .bg(t.surface)
            .child(face)
            // A line round it, so a white picture ends somewhere on a white page.
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_lg()
                    .border_1()
                    .border_color(t.border_variant)
                    .group_hover(group.clone(), move |s| s.border_color(lit)),
            );
        let ring = (chosen == Some(true)).then(|| {
            let ring = div().absolute().top(px(-4.)).left(px(-4.)).w(px(TILE_W + 8.)).h(px(TILE_H + 8.));
            ring.rounded_xl().border_2().border_color(t.accent)
        });
        let ink = if chosen == Some(false) { t.text_muted } else { t.text };
        let id = p.id.clone();
        let tile = div()
            .id(("artifact-tile", i))
            .debug_selector(move || format!("artifact-tile-{i}"))
            .group(group)
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(TILE_W))
            .cursor_pointer()
            .tip(Tip::of(p.name.clone()).rows(more))
            .child(picture)
            .children(ring)
            .child(
                div()
                    .pt_1p5()
                    .child(
                        part(i, "name")
                            .truncate()
                            .typeset(t, Role::Small)
                            .text_color(ink)
                            .h(px(18.))
                            .child(p.name.clone()),
                    )
                    .child(kept(p.local, part(i, "where").child(says.line_height(px(16.))), t).h(px(16.))),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_artifact(id.clone(), cx)));
        let describable = matches!(self.reading.detail(), Some(Load::Ready(c)) if self.pr_text_editable(c));
        let tile = match &p.what {
            What::Own(_, Shown { kind: Kind::Picture, path, .. }) if describable => {
                let (me, says) = (cx.entity(), crate::app::composer::chip(t, "Add picture"));
                murdock_kit::drop::picks_up(tile, Files(vec![path.clone()]), says, move |window, cx| {
                    let back = me.read(cx).caret(window, cx);
                    let me = me.downgrade();
                    Box::new(move |window, cx| {
                        me.update(cx, |this, cx| this.put_caret(back, window, cx)).ok();
                    })
                })
            }
            _ => tile,
        };
        self.with_piece_menu(tile, p, describable, cx)
    }

    /// The right button's menu of an artifact: what can be done with its file.
    fn with_piece_menu(
        &self,
        el: Stateful<Div>,
        p: &Piece,
        describable: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        use crate::app::menu::MenuAct;
        let (file, own) = match (&p.what, self.piece_seen(p)) {
            (What::Own(_, a), _) if !matches!(a.kind, Kind::Artifact(_)) => (a.path.clone(), Some(a.kind)),
            (_, Some(Seen::Picture(file, _))) => (file.clone(), None),
            _ => return el,
        };
        el.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let mut items: Vec<(SharedString, MenuAct)> = Vec::new();
                if describable && own == Some(Kind::Picture) {
                    items.push(("Add to description".into(), MenuAct::Describe(file.clone())));
                }
                if own.is_none_or(|kind| kind == Kind::Picture) {
                    items.push(("Copy image".into(), MenuAct::CopyImage(file.clone())));
                    items.push(("Save image…".into(), MenuAct::SaveImage(file.clone())));
                }
                if own.is_some() {
                    items.push(("Reveal in folder".into(), MenuAct::Reveal(file.clone())));
                }
                this.raise_menu(ev.position, items, window, cx);
                crate::frames::notify(cx);
            }),
        )
    }

    fn tile_face(&self, i: usize, p: &Piece, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let film = |source: &str, cx: &mut Context<Self>| {
            let mark = div().absolute().inset_0().flex().items_center().justify_center();
            let face = self.small_face(source, TILE_W, ObjectFit::Cover, cx);
            div().size_full().relative().child(face).child(mark.child(play_mark(28., t))).into_any_element()
        };
        let picture = |source: &str, cx: &mut Context<Self>| match self.piece_seen(p) {
            Some(Seen::Nothing) => lettered(i, Icon::Picture, "Not here".into(), t),
            _ => self.small_face(source, TILE_W, ObjectFit::Contain, cx),
        };
        match &p.what {
            What::Picture { url } => picture(url, cx),
            What::Film { url, .. } => film(url.strip_prefix("file://").unwrap_or(url), cx),
            What::Own(_, a) => match a.kind {
                Kind::Picture => picture(&a.path.to_string_lossy(), cx),
                Kind::Video => film(&a.path.to_string_lossy(), cx),
                Kind::Artifact(_) | Kind::Kept(_) => {
                    let Some(Load::Ready(c)) = self.reading.detail() else { return div().into_any_element() };
                    let Some(s) = a.artifact(c) else { return div().into_any_element() };
                    if is_html(s) {
                        return match self.page_face(s, t.background.l < 0.5) {
                            Some(Face::Drawn(file)) => self.small_face(file, TILE_W, ObjectFit::Cover, cx),
                            Some(Face::Told) => told(i, heading(&self.text_seen(s)), t),
                            None => div().into_any_element(),
                        };
                    }
                    let words = first_lines(&self.text_seen(s), ON_A_TILE);
                    match words.is_empty() {
                        true => lettered(i, Icon::WholeFile, s.a.kind.label().into(), t),
                        false => written(i, t, words, false),
                    }
                }
                Kind::Table => {
                    let rows = match self.piece_seen(p) {
                        Some(Seen::Rows(rows)) => rows.clone(),
                        _ => Default::default(),
                    };
                    written(i, t, rows.iter().take(ON_A_TILE).map(|r| on_a_tile(r)).collect(), true)
                }
                Kind::File => {
                    let lines = self.piece_seen(p).and_then(Seen::lines);
                    let words = lines.map(|of| of.first(ON_A_TILE)).unwrap_or_default();
                    if !words.is_empty() {
                        return written(i, t, words, true);
                    }
                    let ext = a.path.extension().map(|e| e.to_string_lossy().to_uppercase());
                    lettered(i, Icon::WholeFile, ext.unwrap_or("FILE".into()).into(), t)
                }
            },
        }
    }

    /// What can be done with an artifact, beside its name.
    pub(super) fn piece_actions(&self, c: &Change, p: &Piece, cx: &mut Context<Self>) -> Div {
        let none = || div().flex().flex_none().items_center().gap_0p5();
        match &p.what {
            What::Own(at, a) => {
                // One this cannot read is left to the system's app, as any other file.
                let page = a.artifact(c).filter(|s| is_html(s) && self.reading.arts.unread(s).is_none());
                let web = page.and_then(|s| self.with_the_web(s, cx));
                if let Kind::Artifact(_) = a.kind {
                    return none().children(web).children(page.map(|s| Self::in_browser(s, cx)));
                }
                let (id, picture) = (format!("artifact-{at}"), a.kind == Kind::Picture);
                let file = self.file_actions(id, &a.path, picture, page, a.remove.clone(), cx);
                none().gap_1().children(web).child(file)
            }
            _ => match self.piece_seen(p) {
                Some(Seen::Picture(file, _)) => {
                    let file = file.clone();
                    none().child(
                        button("artifact-copy", "")
                            .icon(Icon::Copy)
                            .small()
                            .spoken("Copy the picture")
                            .tooltip("Copy the picture")
                            .on_click(
                                cx.listener(move |this, _: &ClickEvent, _, cx| this.copy_picture(&file, cx)),
                            ),
                    )
                }
                _ => none(),
            },
        }
    }

    /// An artifact as large as `room` takes it. What scrolls does so in its own box.
    pub(super) fn large(
        &self,
        c: &Change,
        p: &Piece,
        room: (f32, f32),
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match &p.what {
            What::Picture { url } => self.large_picture(p, Some(url), room, t, cx),
            What::Film { url, alt } => self.large_film(url, alt, room, t, cx),
            What::Own(_, a) => match a.kind {
                Kind::Picture => self.large_picture(p, None, room, t, cx),
                Kind::Video => self.large_film(&a.path.to_string_lossy(), &a.title, room, t, cx),
                Kind::Table => self.large_table(p, room, t, cx),
                Kind::File => {
                    let seen = self.piece_seen(p).filter(|_| !self.reading.arts.close.waits);
                    if let Some(of) = seen.and_then(Seen::lines).filter(|of| !of.is_empty()) {
                        return self.large_lines(p, of.clone(), room, t, cx);
                    }
                    if matches!(seen, None | Some(Seen::Start(_))) {
                        return sheet(t).into_any_element();
                    }
                    let why = self.no_lines(p).map(|why| {
                        meta(t, select::label(why))
                            .whitespace_normal()
                            .debug_selector(|| "artifact-unread".into())
                    });
                    let file = a.path.clone();
                    let open = button("artifact-outside", "Open it with the system's app")
                        .outlined()
                        .icon(Icon::External)
                        .on_click(
                            cx.listener(move |this, _: &ClickEvent, _, cx| this.open_outside(&file, cx)),
                        );
                    blank(room, t)
                        .children(why)
                        .child(div().debug_selector(|| "artifact-outside".into()).child(open))
                        .into_any_element()
                }
                Kind::Artifact(_) | Kind::Kept(_) => match a.artifact(c) {
                    Some(s) => self.large_text(p, s, room, t, cx),
                    None => div().into_any_element(),
                },
            },
        }
    }

    fn large_picture(
        &self,
        p: &Piece,
        url: Option<&str>,
        room: (f32, f32),
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (file, size) = match self.piece_seen(p) {
            Some(Seen::Picture(file, size)) => (file.clone(), *size),
            Some(_) => {
                let url = url.filter(|u| u.starts_with("http")).map(str::to_string);
                let ways = url.map(|url| {
                    button("artifact-at-host", "Open in browser")
                        .outlined()
                        .small()
                        .icon(Icon::External)
                        .on_click(move |_, _, cx| cx.open_url(&url))
                });
                let says =
                    meta(t, select::read("This picture is not on this computer, and could not be read"));
                return blank(fitted(UNKNOWN, room), t).child(says).children(ways).into_any_element();
            }
            None => return blank(fitted(UNKNOWN, room), t).into_any_element(),
        };
        let filled = self.reading.artifact_fills();
        let (pressed, hears) = (file.clone(), crate::pictures::hears(&file, cx));
        // Filled, the presses on a still one are for its zoom.
        let first = !filled || hears == Press::Plays;
        let tip = match hears {
            Press::Opens => "Fill the window",
            Press::Plays => "Play",
            Press::TooLarge => "Open it in the system's viewer",
        };
        let close = &self.reading.arts.close;
        let (w, h) = zoomed::frame(size, room, !filled).size(close.times(&p.id));
        let picture = div()
            .id("artifact-picture")
            .debug_selector(|| "artifact-large".into())
            .relative()
            .flex_none()
            .w(px(w))
            .h(px(h))
            .when(!filled, |d| d.cursor_pointer().tip(tip))
            .child(img(file).size_full().object_fit(ObjectFit::Contain).rounded_lg())
            .child(div().absolute().inset_0().rounded_lg().border_1().border_color(t.border_variant))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if first && this.picture_hears(&pressed, cx) {
                    return;
                }
                let close = &mut this.reading.arts.close;
                let before = std::mem::replace(&mut close.pressed, filled);
                if !filled {
                    this.fill_artifact(cx);
                } else if ev.click_count().is_multiple_of(2) && before {
                    // by hand: the point of the picture that is zoomed at.
                    this.press_picture_twice(ev.position(), cx);
                }
            }));
        let whole = div()
            .flex()
            .flex_col()
            .items_center()
            .when(filled, |d| d.justify_center())
            .w(px(w.max(room.0)))
            .h(px(h.max(room.1)))
            .child(self.with_piece_menu(picture, p, false, cx));
        let mut stage = scroll::both(div().id("artifact-stage")).track(&close.scroll);
        // Two fingers move it every way at once.
        stage.style().allow_concurrent_scroll = Some(true);
        div()
            .relative()
            .flex_none()
            .w(px(room.0))
            .h(px(room.1))
            .debug_selector(|| "artifact-stage".into())
            .child(stage.size_full().child(whole))
            .child(self.pinched(cx))
            .into_any_element()
    }

    /// Laid over what two fingers zoom.
    fn pinched(&self, cx: &mut Context<Self>) -> AnyElement {
        let pinches = cx.listener(|this, ev: &PinchEvent, _, cx| this.pinch_artifact(ev, cx));
        murdock_kit::zoom::pinched(pinches).into_any_element()
    }

    fn large_film(
        &self,
        url: &str,
        alt: &str,
        (w, h): (f32, f32),
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // scale: a recording's frame, no larger than one is decoded.
        let wide = w.min(1920.).min(h * 16. / 9.).floor();
        let film = self.description_recording(("artifact-film", 0), url, alt, t, cx);
        div().flex_none().w(px(wide)).children(film).into_any_element()
    }

    fn large_table(&self, p: &Piece, room: (f32, f32), t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let rows = match self.piece_seen(p) {
            Some(Seen::Rows(rows)) => rows.clone(),
            _ => Default::default(),
        };
        let column = select::column::artifact(self.reading.chosen_at());
        let close = &self.reading.arts.close;
        let (letters, handle) = (close.letters(&p.id), close.scroll.clone());
        let rows = Rows { id: hash(&p.id), column, rows, letters, handle, room: room.0 };
        sheet(t).child(rows).child(self.pinched(cx)).into_any_element()
    }

    /// Why no line of a file is shown, where it is more than that it holds no text.
    pub(super) fn no_lines(&self, p: &Piece) -> Option<String> {
        match self.piece_seen(p)? {
            Seen::Lines(_) => Some("Nothing to read here".into()),
            Seen::Unread(why) => Some(format!("It could not be read: {why}.")),
            _ => None,
        }
    }

    fn large_lines(
        &self,
        p: &Piece,
        of: Arc<Lined>,
        room: (f32, f32),
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let close = &self.reading.arts.close;
        let reader = Reader {
            id: p.id.clone(),
            column: select::column::artifact(self.reading.chosen_at()),
            of,
            room: Room::of(room, cx),
            letters: close.letters(&p.id),
            handle: close.scroll.clone(),
        };
        sheet(t).child(reader).child(self.pinched(cx)).into_any_element()
    }

    /// The row at `at` in `column`, with those its line goes on in, where that is a file read as lines.
    pub(in crate::app) fn line_of(&self, column: select::Column, at: Place) -> Option<select::Words> {
        let n = self.reading.chosen_at();
        let piece = self.reading.arts.pieces.get(n).filter(|_| column == select::column::artifact(n))?;
        let of = self.piece_seen(piece)?.lines()?;
        Some(of.line(at.item, self.reading.arts.close.cols()?))
    }

    /// Every cell of the table in `column`, or every row of the lines, with those that are not drawn.
    pub(in crate::app) fn cells_of(&self, column: select::Column) -> Option<select::Words> {
        let at = self.reading.chosen_at();
        let piece = self.reading.arts.pieces.get(at).filter(|_| column == select::column::artifact(at))?;
        let seen = self.piece_seen(piece)?;
        if let Some(of) = seen.lines() {
            return self.reading.arts.close.cols().map(|cols| of.words(cols));
        }
        let Seen::Rows(rows) = seen else { return None };
        let cols = columns(rows);
        let cells = rows.iter().take(MOST_ROWS + 1).enumerate();
        Some(cells.flat_map(|(r, row)| (0..cols).map(move |c| cell(row, r, c))).collect())
    }

    /// Markdown, or an HTML page: the page itself once it runs, until then what it says.
    fn large_text(
        &self,
        p: &Piece,
        s: &ShownArtifact,
        (w, _): (f32, f32),
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let run = self.media.page.as_ref().filter(|r| r.key == s.key);
        let arts = &self.reading.arts;
        // Of a page that ran, the line over it says why.
        let unread = arts
            .unread(s)
            .filter(|_| run.is_none_or(|r| r.text.is_some() && !runs_here(r)))
            .map(|why| format!("It could not be read: {why}."));
        let says = (is_html(s) && unread.is_none()).then(|| self.page_says(s, t, cx)).flatten();
        let starts = run.and_then(artifact_page::starts).map(|says| {
            let over = div().absolute().inset_0().flex().items_center().justify_center();
            over.child(meta(t, says))
        });
        if let Some(artifact_page::Shown::Running(page)) = run.map(|r| &r.shown)
            && let Some(page) = page.inside()
        {
            let page = div().relative().flex().flex_1().min_h_0().min_w_0().overflow_hidden().child(page);
            // On macOS the page is a view of the system's, whose corners gpui cannot cut.
            let ground = if self.reading.artifact_fills() { t.background } else { super::panel::ground(t) };
            let page = page.when(cfg!(not(target_os = "macos")), |d| d.children(rounded(ground, t)));
            let page = page.children(starts);
            let box_ = div().flex().flex_col().size_full().min_w_0().gap_2().children(says).child(page);
            return box_.debug_selector(|| "artifact-large".into()).into_any_element();
        }
        if run.is_some_and(|r| matches!(r.shown, artifact_page::Shown::Starting(_))) {
            // The page comes where this is, so nothing moves.
            let box_ = div().flex().flex_col().size_full().min_w_0().gap_2().children(says);
            return box_.child(sheet(t).children(starts).flex_1().min_h_0()).into_any_element();
        }
        let waits = arts.close.waits;
        let blocks = if waits { Default::default() } else { self.text_seen(s) };
        // grid: the box's border, and the paper's own air.
        let measure = (w - 2. - 2. * PAPER_PAD).min(page::PROSE_W);
        let close = &self.reading.arts.close;
        let on = Paper { measure, letters: close.letters(&p.id), lines: &close.lines };
        let text = self.artifact_prose(self.reading.chosen_at(), &blocks, on, t, cx);
        let nothing = || match s.file {
            Some(_) => "Nothing to read here",
            None => "Nothing to read here: open it in the browser",
        };
        let known = !waits && !arts.to_be_read(s) && run.is_none_or(|r| r.unread.is_none());
        let empty = blocks.is_empty() && s.a.page.is_none() && known;
        let why = unread.or_else(|| empty.then(|| nothing().into()));
        let text = text.children(why.map(|why| meta(t, select::label(why)).whitespace_normal()));
        let paper = div()
            .flex()
            .flex_col()
            .w(px(measure))
            .mx_auto()
            // grid: the mock's paper.
            .pt(px(22.))
            .pb(px(40.))
            .debug_selector(|| "artifact-paper".into())
            .child(text);
        let body = scroll::y(div().id(("paper", hash(&p.id)))).track(close.lines.scroll()).size_full();
        let paper = match waits {
            // An empty one in the box would put it at its top.
            true => sheet(t),
            false => {
                let text = close.lines.boxed(body.child(paper).into_any_element());
                sheet(t).child(text).child(self.pinched(cx))
            }
        };
        let Some(says) = says else { return paper.into_any_element() };
        let box_ = div().flex().flex_col().size_full().min_w_0().gap_2();
        box_.child(says).child(paper.flex_1().min_h_0()).into_any_element()
    }
}

/// Over a page, which is drawn square: its corners in the ground it stands on, and the edge a picture has.
fn rounded(ground: gpui::Hsla, t: &Theme) -> [Div; 2] {
    // grid: a frame as thick as `rounded_lg` is round, outside the page but for its corners.
    let round = px(8.);
    let corners = div().absolute().inset(-round).rounded(round * 2.).border(round).border_color(ground);
    [corners, div().absolute().inset_0().rounded_lg().border_1().border_color(t.border_variant)]
}

fn runs_here(r: &artifact_page::PageRun) -> bool {
    matches!(&r.shown, artifact_page::Shown::Running(_))
}

pub(super) fn hash(id: &str) -> usize {
    use std::hash::{Hash as _, Hasher as _};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut h);
    h.finish() as usize
}

fn columns(rows: &[Vec<String>]) -> usize {
    rows.iter().map(Vec::len).max().unwrap_or(0)
}

fn cell(row: &[String], r: usize, c: usize) -> (Place, Said) {
    let tie = if c == 0 { Tie::Line } else { Tie::Cell };
    (Place::new(0, r, c), Said { tie, ..row.get(c).cloned().unwrap_or_default().into() })
}

/// The rows of a long text or table that are in view.
pub(super) struct Drawn {
    pub(super) from: usize,
    pub(super) to: usize,
}

/// Of `count` rows, each so high and the first of them `top` down, in a box whose content is `all` high.
pub(super) fn visible(
    handle: &ScrollHandle,
    (count, high, top): (usize, f32, f32),
    all: f32,
    window: &Window,
) -> Drawn {
    // A scroll goes past the end, until the box is placed and holds it.
    let over = (px(all) - handle.bounds().size.height).max(px(0.));
    let down = (-handle.offset().y).min(over);
    let from = (((px(1. - top) + down) / px(high)).max(0.) as usize).min(count);
    let to = from + (window.viewport_size().height / px(high)) as usize + 2;
    Drawn { from, to: to.min(count) }
}

/// How much of a table is drawn.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Sheet {
    rows: usize,
    cols: usize,
    column: f32,
    more: bool,
}

impl Sheet {
    /// In a room that wide. Where not all columns fit, the first that does not begins in it.
    pub(super) fn of(rows: &[Vec<String>], room: f32) -> Self {
        let cols = columns(rows);
        let whole = (room / COLUMN_W - PEEKS).floor().max(1.);
        let column = match COLUMN_W * cols as f32 > room {
            true => (room / (whole + PEEKS)).max(COLUMN_W),
            false => COLUMN_W,
        };
        Sheet { rows: rows.len().min(MOST_ROWS + 1), cols, column, more: rows.len() > MOST_ROWS }
    }

    /// In letters `k` times as large.
    pub(super) fn size(&self, k: f32) -> (f32, f32) {
        let more = if self.more { MORE_H } else { 0. };
        (self.column * k * self.cols as f32, ROW_H * k * self.rows as f32 - 1. + more)
    }
}

/// A table's rows, of which only those that can be seen are drawn: each cell of a long one costs.
#[derive(IntoElement)]
struct Rows {
    id: usize,
    column: select::Column,
    rows: Arc<Vec<Vec<String>>>,
    letters: f32,
    handle: ScrollHandle,
    room: f32,
}

impl RenderOnce for Rows {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let Rows { id, column, rows, letters: k, handle, room } = self;
        let t = Theme::of(window);
        let row_h = ROW_H * k;
        let sheet = Sheet::of(&rows, room);
        let Sheet { rows: count, cols, column: wide, more } = sheet;
        let Drawn { from, to } = visible(&handle, (count, row_h, 0.), sheet.size(k).1, window);
        // The first row has no rule over it.
        let top = |r: usize| px((row_h * r as f32 - 1.).max(0.));
        let lines = (from..to).map(|r| {
            div()
                .flex()
                // As wide as its cells, or the box does not know that it scrolls sideways.
                .w(px(wide * k * cols as f32))
                .min_w_full()
                .h(top(r + 1) - top(r))
                .when(r > 0, |d| d.rule(Side::Top, Parts::InCard, t.border_variant))
                .text_color(if r == 0 { t.text_muted } else { t.text })
                .children((0..cols).map(|c| {
                    let (at, says) = cell(&rows[r], r, c);
                    let says = select::read_at(column, at, says);
                    // grid: a cell's air, which grows with its letters.
                    let cell = div().w(px(wide * k)).flex_none().px(px(16. * k)).py(px(6. * k));
                    cell.truncate().child(says)
                }))
        });
        let more = more.then(|| {
            let says = format!("The first {MOST_ROWS} rows; open the file for the rest");
            div().h(px(MORE_H)).px_4().py_2().typeset(t, Role::Meta).child(says)
        });
        let body = scroll::both(div().id(("rows", id)))
            .track(&handle)
            .fading(Ground::of(t.editor), sheet.size(k).0 > room)
            .size_full()
            .type_grown(Size::Small, k)
            .child(div().h(top(from)))
            .children(lines)
            .child(div().h(top(count) - top(to)))
            .children(more);
        select::page(column, body)
    }
}

/// A row begins with what it is of.
pub(super) fn on_a_tile(row: &[String]) -> SharedString {
    row[..row.len().min(3)].join("  ").into()
}

/// The box of what scrolls in it.
fn sheet(t: &Theme) -> Div {
    div()
        .relative()
        .size_full()
        .min_w_0()
        .rounded_lg()
        .overflow_hidden()
        .border_1()
        .border_color(t.border_variant)
        .bg(t.editor)
        .debug_selector(|| "artifact-large".into())
}

/// The place of what is not here.
fn blank((w, h): (f32, f32), t: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .items_center()
        .justify_center()
        .gap_3()
        .w(px(w))
        .h(px(h))
        .rounded_lg()
        .bg(t.editor)
}

/// A part of tile `i`, by the name a test finds it by.
fn part(i: usize, what: impl std::fmt::Display) -> Div {
    div().debug_selector(|| format!("artifact-tile-{i}-{what}"))
}

/// What has no picture of itself: its kind.
fn lettered(i: usize, mark: Icon, says: SharedString, t: &Theme) -> AnyElement {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1()
        .px_2()
        .child(icon::draw(mark, t.text_muted).size(px(icon::SIZE)))
        .child(part(i, "line-0").max_w_full().truncate().typeset(t, Role::Meta).child(says))
        .into_any_element()
}

/// A page there is no picture of: what it is, and what it is called by itself.
fn told(i: usize, heading: Option<SharedString>, t: &Theme) -> AnyElement {
    let mark = icon::draw(Icon::Code, t.text_muted).size(px(icon::SIZE_SM));
    let kind = div().flex().items_center().gap_1p5().child(mark);
    let kind = kind.child(part(i, "line-0").typeset(t, Role::Meta).child("Web page"));
    let heading = heading.map(|says| {
        let lines = part(i, "line-1").line_clamp(2).type_size(Size::Small).line_height(px(17.));
        lines.text_color(t.text).font_weight(FontWeight::MEDIUM).child(in_a_line(&says))
    });
    let card = div().size_full().flex().flex_col().justify_between().p_3().overflow_hidden();
    card.child(kind).children(heading).into_any_element()
}

/// A text small: its first lines, as many as the tile holds whole.
fn written(i: usize, t: &Theme, lines: Vec<SharedString>, code: bool) -> AnyElement {
    let lines = lines.into_iter().enumerate().map(|(k, says)| {
        part(i, format_args!("line-{k}"))
            .flex_none()
            .truncate()
            .text_color(if k == 0 { t.text } else { t.text_muted })
            .when(k == 0 && !code, |d| d.font_weight(FontWeight::MEDIUM))
            .child(in_a_line(&says))
    });
    div()
        .size_full()
        .flex()
        .flex_col()
        .px_2()
        .py_1p5()
        .overflow_hidden()
        .when(code, |d| d.font_family(mono()))
        .type_size(Size::Meta)
        .line_height(px(14.))
        .children(lines)
        .into_any_element()
}
