//! How close the artifact shown large is looked at. Two fingers, two presses and the keys zoom a picture where
//! it stands (`murdock_kit::zoom` says how), and it scrolls as any box does. In a text and in a table they make
//! the letters larger, and the lines wrap again. An HTML page that runs is its web view's.

use super::draw::{ROW_H, Sheet, fitted};
use super::lined::{Lined, Room, TOP, row_h};
use super::looked::Seen;
use super::pieces::{Piece, What};
use crate::app::{Load, Main, artifact_page, media::Kind, state::OnScreen};
use crate::diffview::steps;
use crate::select::column;
use crate::theme::{DESCRIPTION_LINE, PROSE_LINE};
use gpui::{App, Context, Pixels, Point, ScrollHandle, SharedString, TouchPhase, point, px};
use murdock_kit::list::Step;
use murdock_kit::wrap;
use murdock_kit::zoom::{Frame, LETTERS, Lines, Pinch, STEP, Stand, side};
use std::mem::discriminant;

/// What a key asks: so many times as large, or as it fits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::app) enum Zoom {
    By(f32),
    Fit,
}

impl Zoom {
    pub(in crate::app) const IN: Zoom = Zoom::By(STEP);
    pub(in crate::app) const OUT: Zoom = Zoom::By(1. / STEP);

    pub(in crate::app) fn of(self, frame: &Frame, s: Stand) -> Stand {
        match self {
            Zoom::By(by) => frame.zoomed(s, by, (frame.room.0 / 2., frame.room.1 / 2.)),
            Zoom::Fit => Stand::FITS,
        }
    }
}

/// What is zoomed, and how.
#[derive(Clone)]
pub(super) enum Front {
    Picture(Frame),
    /// Its letters grow, and its lines wrap again.
    Text,
    /// Its letters grow, and its columns with them.
    Table(Sheet),
    /// Its letters grow, and its lines are wrapped here. The text itself is not kept with this, or it would stay
    /// after it is closed.
    Lines,
}

pub(super) struct Close {
    of: Option<(SharedString, Front)>,
    times: f32,
    pub(super) scroll: ScrollHandle,
    pub(super) lines: Lines,
    /// To how many letters, how large, the lines are wrapped now.
    laid: Option<(usize, f32)>,
    /// What is at this height of them stays there as they are wrapped again.
    hold: f32,
    pinch: Pinch,
    /// The press before landed on it as it fills the window. The one that brought it there did not.
    pub(super) pressed: bool,
    /// It was closed further down than how it begins goes, and is not shown again before all of it is read: it would
    /// stand at another place until then, and stay there.
    pub(super) waits: bool,
}

impl Close {
    /// A picture is always come back to as it fits.
    pub(super) fn is_kept(&self) -> bool {
        !matches!(self.of, Some((_, Front::Picture(_))))
    }
}

impl Default for Close {
    fn default() -> Self {
        Close {
            of: None,
            times: 1.,
            scroll: Default::default(),
            lines: Default::default(),
            laid: None,
            hold: 0.,
            pinch: Default::default(),
            pressed: false,
            waits: false,
        }
    }
}

impl Close {
    fn stand(&self) -> Stand {
        let at = self.scroll.offset();
        Stand { times: self.times, at: (at.x.into(), at.y.into()) }
    }

    /// The same, as far as it is drawn another way for it.
    fn shows(&self) -> Stand {
        let letters = !matches!(self.of, Some((_, Front::Picture(_))));
        let s = self.stand();
        Stand { times: if letters { in_steps(s.times) } else { s.times }, ..s }
    }

    pub(super) fn times(&self, id: &SharedString) -> f32 {
        if self.of.as_ref().is_some_and(|(of, _)| of == id) { self.times } else { 1. }
    }

    /// How large the letters of text `id` are, in steps of half a point: every size of a letter is drawn once
    /// and kept.
    pub(super) fn letters(&self, id: &SharedString) -> f32 {
        in_steps(self.times(id))
    }

    pub(super) fn is_scrolled(&self) -> bool {
        [&self.scroll, self.lines.scroll()].iter().any(|scroll| scroll.offset().y < px(0.))
    }

    fn stands(&mut self, s: Stand) {
        self.times = s.times;
        self.scroll.set_offset(point(px(s.at.0), px(s.at.1)));
    }

    /// `by` times as large, with what is at `at` in the window left there.
    fn zoom(&mut self, by: f32, at: Point<Pixels>) {
        let Some((_, front)) = self.of.clone() else { return };
        let (within, was) = (self.within(at), self.times);
        let grown = (was * by.max(0.)).clamp(*LETTERS.start(), *LETTERS.end());
        match front {
            Front::Picture(frame) => self.stands(frame.zoomed(self.stand(), by, within)),
            Front::Text if grown.is_finite() => {
                self.times = grown;
                self.lines.hold(at.y);
            }
            Front::Table(sheet) if grown.is_finite() => {
                let k = in_steps(grown) / in_steps(was);
                // Not as it was drawn last: more than one step may come before it is drawn again.
                let (room, all, from) =
                    (self.scroll.bounds().size, sheet.size(in_steps(grown)), self.stand().at);
                let wide = side(k, within.0, from.0, (room.width.into(), all.0));
                let high = side(k, within.1, from.1, (room.height.into(), all.1));
                self.stands(Stand { times: grown, at: (wide, high) });
            }
            Front::Lines if grown.is_finite() => (self.times, self.hold) = (grown, within.1 - TOP),
            _ => {}
        }
    }

    /// Another artifact begins as it is. The same picture in another room, as the window's or the panel's edge
    /// is dragged or it fills the window, keeps what was in the middle of it.
    fn follows(&mut self, id: SharedString, front: Front, lines: Option<(&Lined, Room)>) {
        match (self.of.replace((id.clone(), front.clone())), &front) {
            (Some((of, Front::Picture(was))), Front::Picture(frame)) if of == id => {
                if was != *frame && self.times > 1. {
                    self.stands(frame.after(&was, self.stand()));
                }
            }
            (Some((of, was)), _) if of == id && discriminant(&was) == discriminant(&front) => {}
            _ => {
                let of = self.of.take();
                *self = Close { of, ..Default::default() };
            }
        }
        if let Some((of, room)) = lines {
            self.wraps(of, room);
        }
    }

    /// The lines are wrapped to the room and the letters there are now, and what was held stays where it was.
    fn wraps(&mut self, of: &Lined, room: Room) {
        let k = in_steps(self.times);
        let now = (room.cols(k), k);
        let held = std::mem::take(&mut self.hold);
        let Some(was) = self.laid.replace(now).filter(|was| *was != now) else { return };
        let (before, after) = (of.rows(was.0), of.rows(now.0));
        let at = self.scroll.offset();
        let down = wrap::after((&before, row_h(was.1)), (&after, row_h(k)), -f32::from(at.y), held);
        self.scroll.set_offset(point(at.x, px(-down.clamp(0., room.over(after.len(), k)))));
    }

    /// To how many letters the lines are wrapped.
    pub(super) fn cols(&self) -> Option<usize> {
        self.laid.map(|(cols, _)| cols)
    }

    /// The box it scrolls in.
    fn box_of(&self) -> &ScrollHandle {
        match self.of {
            Some((_, Front::Text)) => self.lines.scroll(),
            _ => &self.scroll,
        }
    }

    /// The top left corner of the box a text or a table scrolls in.
    fn top(&self) -> Point<Pixels> {
        self.box_of().bounds().origin
    }

    /// How high a line of it is.
    fn line(&self) -> f32 {
        let k = in_steps(self.times);
        match self.of {
            Some((_, Front::Text)) => DESCRIPTION_LINE * k,
            Some((_, Front::Table(_))) => ROW_H * k,
            Some((_, Front::Lines)) => row_h(k),
            Some((_, Front::Picture(_))) | None => PROSE_LINE,
        }
    }

    /// `at`, a place in the window, in the room.
    fn within(&self, at: Point<Pixels>) -> (f32, f32) {
        let at = at - self.scroll.bounds().origin;
        (at.x.into(), at.y.into())
    }
}

fn in_steps(times: f32) -> f32 {
    let step = 2. * crate::typo::Size::Prose.px();
    (times * step).round() / step
}

/// A picture of that size in the room.
pub(super) fn frame(size: (f32, f32), room: (f32, f32), top: bool) -> Frame {
    let w = fitted(size, room).0;
    // Its height by its width alone: rounded by itself, a picture ten times as large shows it.
    Frame { room, fit: (w, w * size.1 / size.0), own: size.0 / w, top }
}

impl Main {
    /// The artifact shown large now, where this zooms it.
    fn zoomed_here(&self) -> Option<(SharedString, Front)> {
        let reading: &OnScreen = &self.reading;
        let shown = reading.shows_artifact() && !reading.arts.close.waits;
        let p = reading.arts.pieces.get(reading.chosen_at()).filter(|_| shown)?;
        Some((p.id.clone(), self.front_of(p)?))
    }

    fn front_of(&self, p: &Piece) -> Option<Front> {
        let reading: &OnScreen = &self.reading;
        match (self.piece_seen(p), &p.what) {
            (Some(Seen::Picture(_, size)), _) => {
                Some(Front::Picture(frame(*size, reading.artifact_stage(), !reading.artifact_fills())))
            }
            (Some(Seen::Rows(rows)), _) => {
                (!rows.is_empty()).then(|| Front::Table(Sheet::of(rows, reading.artifact_stage().0)))
            }
            (Some(Seen::Lines(of) | Seen::Start(of)), _) => (!of.is_empty()).then_some(Front::Lines),
            (_, What::Own(_, a)) if matches!(a.kind, Kind::Artifact(_) | Kind::Kept(_)) => {
                let Some(Load::Ready(c)) = reading.detail() else { return None };
                let read = !self.text_seen(a.artifact(c)?).is_empty();
                // A page in a window of its own leaves its text here.
                let in_its_place = self.page_that_runs().is_some_and(|page| page.inside().is_some());
                (read && !in_its_place).then_some(Front::Text)
            }
            _ => None,
        }
    }

    /// Whether the artifact shown large is drawn here in a box that scrolls: not a recording, nor a page that runs.
    pub(in crate::app) fn artifact_scrolls(&self) -> bool {
        self.zoomed_here().is_some()
    }

    /// A key of the page, on the artifact that fills it.
    pub(in crate::app) fn step_artifact_down(&mut self, step: Step, cx: &mut Context<Self>) {
        let close = &self.reading.arts.close;
        let scroll = close.box_of();
        steps(scroll, -f32::from(scroll.offset().y), close.line(), step);
        crate::frames::notify(cx);
    }

    /// Before every frame.
    pub(super) fn zoom_follows(&mut self, cx: &App) {
        let Some((id, front)) = self.zoomed_here() else { return };
        let p = self.reading.arts.pieces.get(self.reading.chosen_at());
        let lined = p.and_then(|p| self.piece_seen(p)?.lines().cloned());
        let room = Room::of(self.reading.artifact_stage(), cx);
        let close = &mut self.reading.arts.close;
        let was = close.cols();
        close.follows(id, front, lined.as_deref().map(|of| (of, room)));
        // What is selected is so many letters into a row, and the rows are others now.
        let column = column::artifact(self.reading.chosen_at());
        if let (Some(of), Some(was), Some(cols)) = (lined, was, self.reading.arts.close.cols())
            && was != cols
            && let Some(sel) = self.code.selection.filter(|sel| sel.column == column)
        {
            self.code.selection = Some(sel.moved(|spot| of.spot(spot, cols)));
        }
    }

    pub(super) fn pinch_artifact(&mut self, ev: &gpui::PinchEvent, cx: &mut Context<Self>) {
        let at = ev.position;
        self.zoom_artifact(cx, |close| {
            let by = close.pinch.step(ev.phase == TouchPhase::Started, ev.delta);
            close.zoom(by, at);
        });
    }

    pub(super) fn press_picture_twice(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.zoom_artifact(cx, |close| {
            if let Some((_, Front::Picture(frame))) = &close.of {
                close.stands(frame.pressed_twice(close.stand(), close.within(at)));
            }
        });
    }

    fn zoom_artifact(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Close)) {
        let close = &mut self.reading.arts.close;
        let was = close.shows();
        f(close);
        if close.shows() != was {
            crate::frames::notify(cx);
        }
    }

    /// Whether what is in front can be zoomed, so that the keys for it are live.
    pub(in crate::app) fn zooms(&self) -> bool {
        if self.media.viewer.is_some() {
            return true;
        }
        let page = || matches!(self.page_that_runs(), Some(page) if page.zooms());
        self.dialog().is_none() && self.on_the_page() && (self.zoomed_here().is_some() || page())
    }

    fn page_that_runs(&self) -> Option<&artifact_page::Page> {
        let key = self.reading.artifact_in_front()?.key;
        match self.media.page.as_ref().filter(|r| r.key == key).map(|r| &r.shown) {
            Some(artifact_page::Shown::Running(page)) => Some(page),
            _ => None,
        }
    }

    pub(in crate::app) fn zoom(&mut self, to: Zoom, cx: &mut Context<Self>) {
        if self.media.viewer.is_some() {
            return self.media.zoom_viewer(to, cx);
        }
        if !self.zooms() {
            return;
        }
        if self.zoomed_here().is_some() {
            return self.zoom_artifact(cx, |close| match (close.of.clone().map(|(_, front)| front), to) {
                (Some(Front::Picture(frame)), _) => close.stands(to.of(&frame, close.stand())),
                // The first line there is stays.
                (_, Zoom::By(by)) => close.zoom(by, close.top()),
                (_, Zoom::Fit) => close.zoom(1. / close.times, close.top()),
            });
        }
        if let Some(page) = self.page_that_runs() {
            page.zoom(to);
        }
    }
}
