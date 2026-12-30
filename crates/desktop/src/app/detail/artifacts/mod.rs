//! The artifacts of a page: the panel that opens beside it, as wide as it is dragged, the row of small
//! pictures while it is closed, and one of them over the whole page where the window has no room for a panel.
//! `page::stand` says which of these stand.

mod draw;
mod lined;
mod looked;
mod pages;
mod panel;
mod pieces;
#[cfg(test)]
mod tests;
mod zoomed;

pub(in crate::app) use pages::Pages;
pub(super) use panel::MENTION_H;
pub(in crate::app) use zoomed::Zoom;

use crate::app::{Load, Main, Pane, film::film_title, media::Kind, tabs::DetailKey};
use crate::page;
use gpui::{Context, ScrollHandle, SharedString};
use murdock_core::config::Config;
use pieces::{Piece, What};
use std::collections::HashMap;
use std::rc::Rc;

const EDGE: &str = "artifacts' edge";

/// What is read before its page is: whose, and the read.
type Early = (DetailKey, anyhow::Result<Vec<crate::change::ShownArtifact>>);

#[derive(Default)]
pub(in crate::app) struct Arts {
    /// As the person left the panel: the settings' word, and while its edge is dragged the pointer's.
    open: Option<bool>,
    width: Option<f32>,
    pieces: Rc<Vec<Piece>>,
    /// The page the rest is of, and whether its read landed.
    of: Option<(DetailKey, bool)>,
    /// How many artifacts the page was laid out for. One that comes later moves nothing: it waits behind the
    /// strip's button until the person opens the panel, or comes to the page again.
    stood: usize,
    /// How many of them the text shows. Other ones there are another text, which moves by itself.
    in_text: usize,
    /// How many each page had when it was last seen.
    had: HashMap<DetailKey, usize>,
    chosen: Option<SharedString>,
    /// The one chosen on the page left last, which has it when it is come back to from a commit of it.
    chose: Option<(DetailKey, SharedString)>,
    filled: bool,
    looked: looked::Looked,
    row: ScrollHandle,
    /// How wide the box is that the row stands in.
    row_in: f32,
    close: zoomed::Close,
    /// How the others of this page were left.
    left: HashMap<SharedString, zoomed::Close>,
    pub(in crate::app) early: Option<Early>,
    /// The page whose artifacts the host is asked for now.
    pub(in crate::app) asking: Option<DetailKey>,
}

impl Arts {
    fn chose_on(&self, key: &DetailKey) -> Option<SharedString> {
        self.chose.as_ref().filter(|(on, _)| on == key).map(|(_, id)| id.clone())
    }
}

impl crate::app::state::OnScreen {
    /// Where the page's parts stand now.
    pub(in crate::app) fn stand(&self) -> page::Stand {
        if self.on_repo().is_some() {
            return page::stand_by_files(self.window_w - crate::app::SHEET_GAP, page::explorer_w());
        }
        let arts = &self.arts;
        let open = arts.stood > 0 && arts.open.unwrap_or(page::opens_by_itself(self.window_w));
        page::stand(self.window_w, open, arts.width)
    }

    /// One artifact has the page's whole room.
    pub(in crate::app) fn artifact_fills(&self) -> bool {
        self.pane == Pane::Overview && self.arts.filled && !self.arts.pieces.is_empty()
    }

    /// Whether an artifact is shown large now, in the panel or over the page.
    pub(in crate::app) fn shows_artifact(&self) -> bool {
        let panel = self.pane == Pane::Overview && self.stand().panel.is_some();
        !self.arts.pieces.is_empty() && (panel || self.artifact_fills())
    }

    fn chosen_at(&self) -> usize {
        let id = self.arts.chosen.as_ref();
        self.arts.pieces.iter().position(|p| Some(&p.id) == id).unwrap_or(0)
    }

    /// The artifact whose text `column` is.
    pub(in crate::app) fn piece_read_in(&self, column: crate::select::Column) -> Option<SharedString> {
        let mut pieces = self.arts.pieces.iter().enumerate();
        pieces.find(|(n, _)| column == crate::select::column::artifact(*n)).map(|(_, p)| p.id.clone())
    }

    /// The page or the document that is shown large now.
    pub(in crate::app) fn artifact_in_front(&self) -> Option<&crate::change::ShownArtifact> {
        let Some(Load::Ready(c)) = self.detail() else { return None };
        match &self.arts.pieces.get(self.chosen_at()).filter(|_| self.shows_artifact())?.what {
            What::Own(_, a) => a.artifact(c),
            _ => None,
        }
    }

    /// The recording that is shown large now, and its title.
    pub(in crate::app) fn large_film_of(&self) -> Option<(String, String)> {
        let (url, title) =
            match &self.arts.pieces.get(self.chosen_at()).filter(|_| self.shows_artifact())?.what {
                What::Film { url, alt } => (url.to_string(), alt.to_string()),
                What::Own(_, a) if a.kind == Kind::Video => {
                    (a.path.to_string_lossy().into_owned(), a.title.to_string())
                }
                _ => return None,
            };
        Some((url, film_title(&title).to_string()))
    }

    /// Whether block `n` of the description is one line there, as what it shows stands among the artifacts.
    pub(super) fn one_line(&self, n: usize) -> bool {
        self.arts.pieces.iter().any(|p| p.block == Some(n))
    }
}

impl Main {
    /// What the page in front has of artifacts, and where they stand. Before every frame, so that nothing is
    /// worked out while drawing.
    pub(in crate::app) fn artifacts_follow(&mut self, cx: &mut Context<Self>) {
        self.early_follows();
        let key = self.reading.detail_key.clone();
        let asks = key.as_ref().is_some_and(|key| self.asks_for_artifacts(key));
        let (pieces, landed, late) = match self.reading.detail() {
            Some(Load::Ready(c)) => {
                let late = c.artifacts.is_none() && c.artifacts_unread.is_none() && asks;
                (self.pieces_of(c), true, late)
            }
            _ => (self.early().map_or_else(Vec::new, |c| self.pieces_of(c)), false, false),
        };
        let n = pieces.len();
        let of = key.map(|key| (key, landed));
        let turned = self.reading.arts.of != of;
        let expected = match turned && (!landed || late) {
            true => of.as_ref().map_or(0, |(key, _)| self.artifacts_expected(key)),
            false => 0,
        };
        let arts = &mut self.reading.arts;
        arts.open = self.prefs.ui.artifacts_open;
        if !crate::drag::holds(EDGE) {
            arts.width = self.prefs.ui.artifacts_width.map(|w| w as f32);
        }
        let in_text = pieces.iter().filter(|p| p.block.is_some()).count();
        if std::mem::replace(&mut arts.in_text, in_text) != in_text {
            arts.stood = n;
        }
        arts.pieces = Rc::new(pieces);
        if turned {
            let same = |a: &Option<(DetailKey, bool)>| a.as_ref().map(|(key, _)| key.clone());
            if same(&arts.of) != same(&of) {
                let was = arts.of.take().map(|(key, _)| key).zip(arts.chosen.take());
                arts.chose = was.or(arts.chose.take());
                (arts.chosen, arts.filled) = (of.as_ref().and_then(|(key, _)| arts.chose_on(key)), false);
                arts.looked.let_go();
                (self.media.page, self.media.film_engaged) = (None, false);
                (arts.row, arts.close) = (ScrollHandle::new(), Default::default());
                arts.left.clear();
            }
            arts.stood = n.max(expected);
            arts.of = of;
        }
        if let Some((key, true)) = &arts.of
            && !late
            && arts.had.get(key) != Some(&n)
        {
            arts.had.insert(key.clone(), n);
        }
        // Expected, and not there after all.
        if landed && !late && n == 0 {
            arts.stood = 0;
        }
        let panel = self.reading.stand().panel.filter(|_| !self.reading.artifact_fills());
        let row_in = panel.unwrap_or(self.reading.window_w);
        if std::mem::replace(&mut self.reading.arts.row_in, row_in) != row_in && self.reading.shows_artifact()
        {
            self.reading.arts.row.scroll_to_item(self.reading.chosen_at());
        }
        self.look_up_artifacts(cx);
        self.zoom_follows(cx);
        self.follow_table_full(cx);
    }

    /// Whether the host keeps artifacts of its own for this page.
    pub(in crate::app) fn asks_for_artifacts(&self, key: &DetailKey) -> bool {
        let DetailKey::Pr { repo, .. } = key else { return false };
        self.repos.session(*repo).is_some_and(|s| s.forge.native_artifacts())
    }

    /// The artifacts of the page a swipe goes back to, as they will stand once it is in front. Asked while its
    /// state is.
    pub(in crate::app) fn artifacts_behind(&self) -> Arts {
        let pieces = match self.reading.detail() {
            Some(Load::Ready(c)) => self.pieces_of(c),
            _ => Vec::new(),
        };
        let expected = self.reading.detail_key.as_ref().map_or(0, |key| self.artifacts_expected(key));
        Arts {
            open: self.prefs.ui.artifacts_open,
            width: self.prefs.ui.artifacts_width.map(|w| w as f32),
            in_text: pieces.iter().filter(|p| p.block.is_some()).count(),
            stood: if pieces.is_empty() { expected } else { pieces.len() },
            pieces: Rc::new(pieces),
            chosen: self.reading.detail_key.as_ref().and_then(|key| self.reading.arts.chose_on(key)),
            ..Arts::default()
        }
    }

    /// How many artifacts a page not read yet will have: as many as last time, or as its description shows.
    fn artifacts_expected(&self, key: &DetailKey) -> usize {
        let had = self.reading.arts.had.get(key).copied();
        had.unwrap_or_else(|| self.loading_preview().map_or(0, |known| known.pictures))
    }

    /// Nothing lies over the page, and it is the page.
    pub(in crate::app) fn on_the_page(&self) -> bool {
        !self.covered() && self.reading.pane == Pane::Overview
    }

    /// The panel opened or closed. A window without room for one shows an artifact over the page instead.
    pub(in crate::app) fn toggle_artifacts(&mut self, cx: &mut Context<Self>) {
        if !self.on_the_page() || self.reading.arts.pieces.is_empty() {
            return;
        }
        if self.reading.artifact_fills() {
            return self.leave_artifact(cx);
        }
        if self.reading.window_w < page::ROOMY {
            return self.fill_artifact(cx);
        }
        let open = self.reading.stand().panel.is_none();
        self.open_panel(open, cx);
    }

    fn open_panel(&mut self, open: bool, cx: &mut Context<Self>) {
        self.prefs.ui.artifacts_open = Some(open);
        self.reading.arts.open = Some(open);
        self.reading.arts.stood = self.reading.arts.pieces.len();
        if !open {
            self.media.close_film(cx);
        } else if let Some(s) = self.reading.artifact_in_front().cloned() {
            self.reading.arts.look_again(&s);
        }
        self.media.film_engaged = open;
        self.move_row();
        self.keep_panel(cx);
        crate::frames::notify(cx);
    }

    fn keep_panel(&mut self, cx: &mut Context<Self>) {
        let (open, width) = (self.prefs.ui.artifacts_open, self.prefs.ui.artifacts_width);
        let write = move || Config::write_artifacts_panel(open, width);
        self.save_quietly(Some("artifacts panel"), "remembering the artifacts panel".into(), write, cx);
    }

    fn resize_panel(&mut self, width: Option<f32>, cx: &mut Context<Self>) {
        self.prefs.ui.artifacts_width = width.map(|w| w as u32);
        self.keep_panel(cx);
        crate::frames::notify(cx);
    }

    fn fill_artifact(&mut self, cx: &mut Context<Self>) {
        self.reading.arts.filled = true;
        self.move_row();
        self.show_chosen(cx);
    }

    /// Out of the artifact that fills the page, back to the page as it was.
    pub(in crate::app) fn leave_artifact(&mut self, cx: &mut Context<Self>) {
        self.reading.arts.filled = false;
        self.move_row();
        if !self.reading.shows_artifact() {
            self.media.close_film(cx);
        }
        crate::frames::notify(cx);
    }

    /// Before the page is scrolled to a part of it: what lies over it goes.
    pub(in crate::app) fn uncover_page(&mut self, cx: &mut Context<Self>) {
        if self.reading.artifact_fills() {
            self.leave_artifact(cx);
        }
    }

    /// A press on an artifact, small or named in the text: it is shown large, in the panel where there is
    /// room for one.
    pub(in crate::app) fn open_artifact(&mut self, id: SharedString, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "show an artifact");
        self.choose_artifact(id, cx);
        if self.reading.window_w < page::ROOMY {
            return self.fill_artifact(cx);
        }
        if !self.reading.artifact_fills() && self.reading.stand().panel.is_none() {
            self.open_panel(true, cx);
        }
        self.show_chosen(cx);
    }

    /// The artifact at that place in `attachments`, wherever the page shows it.
    pub(in crate::app) fn open_attachment(&mut self, at: usize, cx: &mut Context<Self>) {
        // A link may have put the page in front just now, with no frame of it yet.
        self.artifacts_follow(cx);
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let Some(a) = self.attachments(c).into_iter().nth(at) else { return };
        let (pieces, blocks) = (self.pieces_of(c), c.description.blocks());
        let shows = |p: &Piece| match (&p.what, p.block) {
            (What::Own(own, _), _) => *own == at,
            (_, Some(n)) => crate::app::media::is_shown_by(&a, &blocks[n]),
            _ => false,
        };
        let Some(id) = pieces.iter().find(|p| shows(p)).map(|p| p.id.clone()) else { return };
        self.open_artifact(id, cx);
    }

    /// The one after or before it, round and round.
    pub(in crate::app) fn step_artifact(&mut self, by: isize, cx: &mut Context<Self>) {
        let n = self.reading.arts.pieces.len();
        if n < 2 || !self.reading.shows_artifact() {
            return;
        }
        let at = (self.reading.chosen_at() as isize + by).rem_euclid(n as isize) as usize;
        let id = self.reading.arts.pieces[at].id.clone();
        self.choose_artifact(id, cx);
        self.show_chosen(cx);
    }

    fn choose_artifact(&mut self, id: SharedString, cx: &mut Context<Self>) {
        // The first one is shown before anybody chose.
        let shown = self.reading.arts.pieces.get(self.reading.chosen_at()).map(|p| p.id.clone());
        let arts = &mut self.reading.arts;
        if arts.chosen.as_ref() != Some(&id) {
            let was = arts.chosen.replace(id.clone()).or(shown);
            if was.as_ref() != Some(&id) {
                let close = arts.left.remove(&id).unwrap_or_default();
                let left = std::mem::replace(&mut arts.close, close);
                arts.left.extend(was.filter(|_| left.is_kept()).map(|was| (was, left)));
            }
            self.media.close_film(cx);
        }
        self.reading.arts.row.scroll_to_item(self.reading.chosen_at());
    }

    /// The row stands elsewhere now, and as wide as it is there: it is measured anew, with the chosen one in
    /// sight.
    fn move_row(&mut self) {
        let at = self.reading.chosen_at();
        self.reading.arts.row = ScrollHandle::new();
        self.reading.arts.row.scroll_to_item(at);
    }

    /// An HTML artifact's page runs once the person chose it, and only while it is shown (`settle_page`).
    fn show_chosen(&mut self, cx: &mut Context<Self>) {
        self.media.film_engaged = true;
        match self.reading.artifact_in_front().cloned() {
            Some(s) if crate::app::artifact_page::runs(&s.a) => self.start_page(&s, false, cx),
            // Its file may say something else by now.
            Some(s) => self.reading.arts.look_again(&s),
            None => {}
        }
        crate::frames::notify(cx);
    }
}
