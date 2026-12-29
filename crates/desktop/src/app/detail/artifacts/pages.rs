//! The pictures of HTML artifacts on their tiles: which are known, and one at a time those that are still to be
//! drawn. A tile has its place and size whatever comes of its picture.

use super::draw::{TILE_W, is_html};
use super::pieces::What;
use crate::app::artifact_page::still::{Draw, Found, find};
use crate::app::artifact_page::{Page, card_failed, runs};
use crate::app::media::{SmallFace, small_width};
use crate::app::{Load, Main};
use crate::change::ShownArtifact;
use crate::off::Off as _;
use gpui::{Context, SharedString, Window};
use std::collections::{HashMap, VecDeque};

/// The page, and whether it is for a dark window.
type Of = (u64, bool);

#[derive(Clone, PartialEq, Debug)]
pub(super) enum Face {
    /// There is none, or none yet: the tile says what the page is.
    Told,
    /// The file it is in.
    Drawn(SharedString),
}

#[derive(Default)]
pub(in crate::app) struct Pages {
    /// The read the pages are looked up for, and for which each was last.
    turn: u64,
    asked: HashMap<Of, u64>,
    faces: HashMap<Of, Face>,
    queue: VecDeque<(Of, u64, Draw)>,
    draws: bool,
}

impl Pages {
    /// What a page says may be another by now.
    pub(super) fn read_again(&mut self) {
        self.turn += 1;
    }

    /// Whether `of` is to be looked up now: once for each read. One of the host's is another artifact when it says
    /// something else, so its picture stands.
    fn asks(&mut self, of: Of, may_change: bool) -> bool {
        let stands = !may_change && matches!(self.faces.get(&of), Some(Face::Drawn(_)));
        !stands && self.asked.insert(of, self.turn) != Some(self.turn)
    }

    /// Until the picture for this look is there, the other look's stands. None: nothing is known of it yet.
    fn face(&self, (key, dark): Of) -> Option<&Face> {
        let drawn = |face: &&Face| matches!(face, Face::Drawn(_));
        let (own, other) = (self.faces.get(&(key, dark)), self.faces.get(&(key, !dark)));
        own.filter(drawn).or(other.filter(drawn)).or(own).or(other)
    }

    /// Whether what was found out for `turn` is of the newest look-up.
    fn is_now(&self, of: Of, turn: u64) -> bool {
        self.asked.get(&of) == Some(&turn)
    }

    fn waits(&mut self, of: Of, turn: u64, draw: Draw) {
        if self.is_now(of, turn) {
            self.queue.push_back((of, turn, draw));
            self.faces.entry(of).or_insert(Face::Told);
        }
    }

    /// What came of the look-up for `turn`.
    fn found(&mut self, of: Of, turn: u64, face: Face) {
        if !self.is_now(of, turn) {
            return;
        }
        if face == Face::Told {
            // The other look's may be of what the page said before.
            let other = (of.0, !of.1);
            self.faces.remove(&other);
            self.asked.remove(&other);
        }
        self.faces.insert(of, face);
    }
}

impl Main {
    /// Looks up the pictures of the page's HTML artifacts. Before every frame.
    pub(in crate::app) fn pages_follow(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let dark = crate::theme::dark(window);
        let own = self.reading.arts.pieces.iter().filter_map(|p| match &p.what {
            What::Own(_, a) => a.artifact(c),
            _ => None,
        });
        let pages = &mut self.media.pages;
        let new = own.filter(|s| is_html(s) && runs(&s.a) && pages.asks((s.key, dark), s.file.is_some()));
        let new: Vec<ShownArtifact> = new.cloned().collect();
        if new.is_empty() {
            return;
        }
        let turn = self.media.pages.turn;
        let (through, width) = (self.page_through(), small_width(TILE_W, window));
        for s in new {
            let (of, through) = ((s.key, dark), through.clone());
            let found = cx.background_executor().off(move || match find(&s, &through, dark) {
                Found::Here(file) => (None, Some(SmallFace::of(&file, width))),
                Found::ToDraw(draw) => (Some(draw), None),
                Found::Nothing => (None, None),
            });
            cx.spawn(async move |this, cx| {
                let (draw, face) = found.await;
                let _ = this.update(cx, |this, cx| match draw {
                    Some(draw) => {
                        this.media.pages.waits(of, turn, draw);
                        this.draw_pages(width, cx);
                        crate::frames::notify(cx);
                    }
                    None => this.page_stands(of, turn, face, cx),
                });
            })
            .detach();
        }
    }

    fn page_stands(&mut self, of: Of, turn: u64, face: Option<SmallFace>, cx: &mut Context<Self>) {
        let face = face.map_or(Face::Told, |face| Face::Drawn(face.stands()));
        self.media.pages.found(of, turn, face);
        crate::frames::notify(cx);
    }

    #[cfg(test)]
    pub(super) fn draws_as(&mut self, key: u64, dark: bool, png: &std::path::Path, cx: &mut Context<Self>) {
        let turn = self.media.pages.turn;
        self.media.pages.asked.insert((key, dark), turn);
        self.page_stands((key, dark), turn, Some(SmallFace::of(png, 320)), cx);
    }

    /// One page at a time, and none that is not in front any more.
    fn draw_pages(&mut self, width: u32, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.media.pages.draws, true) {
            return;
        }
        let window = self.window.handle;
        cx.spawn(async move |this, cx| {
            while let Ok(Some((of, turn, draw))) = this.update(cx, |this, _| this.next_page()) {
                let card = this.update(cx, |this, _| this.prefs.ui.pages_on_graphics_card());
                let card = card.unwrap_or_default() && !card_failed();
                // Drawn for another artifact that says the same.
                let there = draw.clone();
                let there = cx.background_executor().off(move || there.to.is_file()).await;
                let drawn = match there {
                    true => None,
                    false => Some(Page::still(draw.clone(), card, window, cx).await),
                };
                let face = cx.background_executor().off(move || {
                    let file = drawn.map_or(Some(draw.to.clone()), |drawn| draw.keep(drawn));
                    file.map(|file| SmallFace::of(&file, width))
                });
                let face = face.await;
                let _ = this.update(cx, |this, cx| this.page_stands(of, turn, face, cx));
            }
        })
        .detach();
    }

    fn next_page(&mut self) -> Option<(Of, u64, Draw)> {
        let in_front = |key: u64| match self.reading.detail() {
            Some(Load::Ready(c)) => c.artifact_list().iter().chain(&c.kept).any(|s| s.key == key),
            _ => false,
        };
        while let Some((of, turn, draw)) = self.media.pages.queue.pop_front() {
            if !self.media.pages.is_now(of, turn) {
                continue;
            }
            if in_front(of.0) {
                return Some((of, turn, draw));
            }
            // It is looked up again when it is come back to.
            self.media.pages.asked.remove(&of);
            self.media.pages.faces.remove(&of);
        }
        self.media.pages.draws = false;
        None
    }

    /// The tile's picture of `s`'s page. None: not known yet, which takes a moment.
    pub(super) fn page_face(&self, s: &ShownArtifact, dark: bool) -> Option<&Face> {
        match runs(&s.a) {
            true => self.media.pages.face((s.key, dark)),
            false => Some(&Face::Told),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_looked_up_once_for_a_read_and_one_of_the_hosts_not_after_its_picture() {
        let mut pages = Pages::default();
        let (here, hosts) = ((1, false), (2, false));
        assert!(pages.asks(here, true) && pages.asks(hosts, false));
        assert!(!pages.asks(here, true) && !pages.asks(hosts, false), "every frame asks");
        assert!(pages.asks((1, true), true), "the other look is another picture");
        pages.read_again();
        assert!(pages.asks(hosts, false), "it had no picture yet");
        for of in [here, hosts] {
            pages.faces.insert(of, Face::Drawn("a.png".into()));
        }
        pages.read_again();
        assert!(pages.asks(here, true), "its file may say something else by now");
        assert!(!pages.asks(hosts, false));
    }

    #[test]
    fn the_other_looks_picture_stands_until_this_ones_is_there() {
        let mut pages = Pages::default();
        assert_eq!(pages.face((1, true)), None);
        pages.faces.insert((1, false), Face::Drawn("light.png".into()));
        assert_eq!(pages.face((1, true)), Some(&Face::Drawn("light.png".into())));
        pages.faces.insert((1, true), Face::Told);
        assert_eq!(pages.face((1, true)), Some(&Face::Drawn("light.png".into())));
        pages.faces.insert((1, true), Face::Drawn("dark.png".into()));
        assert_eq!(pages.face((1, true)), Some(&Face::Drawn("dark.png".into())));
        assert_eq!(pages.face((1, false)), Some(&Face::Drawn("light.png".into())));
    }

    #[test]
    fn what_comes_late_of_an_earlier_text_is_not_shown() {
        let mut pages = Pages::default();
        let (light, dark) = ((1, false), (1, true));
        let drawn = |file: &'static str| Face::Drawn(file.into());
        assert!(pages.asks(light, true));
        pages.read_again();
        assert!(pages.asks(light, true));
        pages.found(light, 1, drawn("now.png"));
        pages.found(light, 0, drawn("before.png"));
        assert_eq!(pages.face(light), Some(&drawn("now.png")));

        assert!(pages.asks(dark, true));
        pages.found(dark, 1, drawn("dark.png"));
        pages.read_again();
        assert!(pages.asks(light, true));
        pages.found(light, 2, Face::Told);
        assert_eq!(pages.face(light), Some(&Face::Told), "the other look's is of what it said before");
        assert!(pages.asks(dark, true));
    }
}
