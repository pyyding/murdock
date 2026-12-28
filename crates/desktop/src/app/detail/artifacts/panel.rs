//! Where the artifacts stand: the panel right of the page with the edge it is dragged by, the row of small
//! pictures, and one artifact over the whole page.

use super::draw::{TILE_H, TILE_W};
use super::pieces::{Piece, What};
use super::{Arts, EDGE};
use crate::app::Main;
use crate::app::media::{OLD, kept, whereabouts};
use crate::change::Change;
use crate::icon::{self, Icon};
use crate::page;
use crate::rule::{self, Along, Parts};
use crate::scroll::{self, Ground};
use crate::select;
use crate::theme::{STRIP_H, Theme};
use crate::typo::{Role, Size, Typeset};
use crate::ui::{Tip, Tips, Tone, button, meta};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, CursorStyle, Div, HitboxBehavior, Hsla, MouseButton,
    MouseDownEvent, Pixels, Point, SharedString, Stateful, Window, div, px,
};

/// A picture's line in the text.
pub(in crate::app::detail) const MENTION_H: f32 = 24.;
const PAD: f32 = 20.;
const TOP: f32 = 16.;
const FOOT: f32 = 24.;
/// Between the small pictures and what stands over or under them.
const ROW_GAP: f32 = 16.;
const TILE_GAP: f32 = 12.;
/// Round the chosen one, with the air between.
const RING: f32 = 4.;
/// A small picture with its name and where it is.
const ROW_H: f32 = TILE_H + 40.;
const LINE_H: f32 = 20.;
const LINE_GAP: f32 = 8.;
const BACK_H: f32 = 28.;
const FILL_TOP: f32 = 8.;
const FILL_GAP: f32 = 12.;

/// The panel's ground: just off the page's.
pub(super) fn ground(t: &Theme) -> Hsla {
    // tone: a step so small that no edge is needed.
    t.background.blend(t.editor.opacity(0.4))
}

/// Whether so many small pictures are wider than the room.
fn runs_on(n: usize, room: f32) -> bool {
    n as f32 * (TILE_W + TILE_GAP) - TILE_GAP > room
}

/// How high the row of them is. Where it runs on, its bar stands under the words.
fn row_h(n: usize, room: f32) -> f32 {
    ROW_H + if runs_on(n, room) { scroll::ROOM - RING } else { 0. }
}

impl Arts {
    /// How many the row is laid out for, also before they are read.
    fn many(&self) -> usize {
        self.pieces.len().max(self.stood)
    }
}

impl crate::app::state::OnScreen {
    /// The room an artifact is shown large in, as the window is now.
    pub(in crate::app) fn artifact_stage(&self) -> (f32, f32) {
        let arts = &self.arts;
        let row = |n: usize, room: f32| if n > 1 { row_h(arts.many(), room) + ROW_GAP } else { 0. };
        let sheet = self.window_h - STRIP_H;
        let (w, h) = match self.stand().panel.filter(|_| !self.artifact_fills()) {
            Some(w) => {
                let w = w - 2. * PAD;
                let over = TOP + row(arts.stood, w) + LINE_H + LINE_GAP + FOOT;
                (w, sheet - page::PANEL_AIR - over)
            }
            None => {
                let w = self.window_w - 2. * page::PAD;
                let over = FILL_TOP + BACK_H + FILL_GAP + row(arts.pieces.len(), w) + FOOT;
                (w, sheet - over)
            }
        };
        (w.max(1.), h.max(1.))
    }
}

/// The least and the most the panel's edge is dragged to in a window this wide.
pub(super) fn dragged(to: f32, window: f32) -> f32 {
    page::stand(window, true, Some(to)).panel.unwrap_or(to)
}

impl Main {
    /// The panel right of the page, where it is open.
    pub(in crate::app) fn artifacts_panel(
        &self,
        c: Option<&Change>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let w = self.reading.stand().panel?;
        let arts = &self.reading.arts;
        let row = (arts.stood > 1).then(|| self.artifacts_row(true, w - 2. * PAD, ground(t), t, cx));
        let chosen = c.and_then(|c| Some((c, arts.pieces.get(self.reading.chosen_at())?)));
        let large = chosen.map(|(c, p)| {
            let fill = button("artifact-fill", "")
                .icon(Icon::Expand)
                .small()
                .tooltip("Fill the window")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.fill_artifact(cx)));
            let line = div().flex().flex_none().items_center().gap_3().h(px(LINE_H)).mb(px(LINE_GAP));
            let line = self.told(line, LINE_H, p, t).child(self.piece_actions(c, p, cx).child(fill));
            (line, self.stage(c, p, t, cx))
        });
        let (line, stage) = large.unzip();
        let panel = div()
            .debug_selector(|| "artifacts-panel".into())
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(w))
            .mr(px(page::PANEL_AIR))
            .mb(px(page::PANEL_AIR))
            .pt(px(TOP))
            .px(px(PAD))
            .pb(px(FOOT))
            .rounded_xl()
            .bg(ground(t))
            .children(row.map(|row| row.mb(px(ROW_GAP - RING))))
            .children(line)
            .children(stage)
            .child(self.panel_edge(w, t, cx));
        Some(panel.into_any_element())
    }

    /// The panel's left edge: dragged, it makes the panel wider or narrower, and two presses put it back to
    /// the width it has by itself.
    fn panel_edge(&self, w: f32, t: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        // tone: a mark that is there to be found, not read.
        let mark = rule::line(Along::Down, Parts::Handle).w(px(4.)).h(px(44.)).rounded_full();
        let (faint, lit) = (t.text_muted.opacity(0.35), t.accent);
        let held = crate::drag::holds(EDGE);
        let mark = mark.bg(if held { lit } else { faint }).group_hover("artifacts-edge", move |s| s.bg(lit));
        div()
            .id("artifacts-edge")
            .group("artifacts-edge")
            .debug_selector(|| "artifacts-edge".into())
            .absolute()
            .left_0()
            .top_0()
            .bottom_0()
            .w(px(10.))
            .flex()
            .items_center()
            .pl_1()
            .cursor(CursorStyle::ResizeLeftRight)
            .tip("Drag it wider or narrower; press twice for the width it has by itself")
            .child(mark)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if ev.click_count == 2 {
                        return this.resize_panel(None, cx);
                    }
                    Self::grab_panel(f32::from(ev.position.x) + w, cx);
                }),
            )
    }

    /// `right`: where the panel would end if it began at the pointer.
    fn grab_panel(right: f32, cx: &mut Context<Self>) {
        let (me, dropped, back) = (cx.entity(), cx.entity(), cx.entity());
        let moved = move |to: Point<Pixels>, _: &mut Window, cx: &mut App| {
            me.update(cx, |this, cx| {
                let w = dragged(right - f32::from(to.x), this.reading.window_w);
                if this.reading.arts.width.replace(w) != Some(w) {
                    crate::frames::notify(cx);
                }
            })
        };
        let let_go = move |_: &mut Window, cx: &mut App| {
            dropped.update(cx, |this, cx| {
                let w = this.reading.arts.width;
                if w.map(|w| w as u32) != this.prefs.ui.artifacts_width {
                    this.resize_panel(w, cx);
                }
            })
        };
        let put_back = move |_: &mut Window, cx: &mut App| {
            back.update(cx, |_, cx| crate::frames::notify(cx));
        };
        crate::drag::Carry::new(EDGE, CursorStyle::ResizeLeftRight, moved)
            .under(HitboxBehavior::BlockMouseExceptScroll)
            .dropped(let_go)
            .begin(put_back);
    }

    /// The small pictures side by side. Large, one of them is chosen.
    pub(super) fn artifacts_row(
        &self,
        large: bool,
        room: f32,
        on: Hsla,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let arts = &self.reading.arts;
        let n = arts.pieces.len();
        let chosen = self.reading.chosen_at();
        let tiles: Vec<AnyElement> = match n {
            0 => (0..arts.stood)
                .map(|_| {
                    let bar = |w: f32, h: f32| crate::ui::skeleton_block_at(t, "change").w(px(w)).h(px(h));
                    let place = div().flex_none().w(px(TILE_W)).h(px(ROW_H));
                    place.child(bar(TILE_W, TILE_H)).child(bar(90., 8.).mt_3()).into_any_element()
                })
                .collect(),
            _ => arts
                .pieces
                .iter()
                .enumerate()
                .map(|(i, p)| self.tile(i, p, large.then_some(i == chosen), t, cx).into_any_element())
                .collect(),
        };
        // What is scrolled into sight is a tile with this much beside it, so the chosen one stands clear of the
        // faded edges, and the first and the last bring the row to its end.
        let last = tiles.len().saturating_sub(1);
        let air =
            |end: bool| if end { (px(RING), px(0.)) } else { (px(scroll::FADE_W), px(-scroll::FADE_W)) };
        let tiles = tiles.into_iter().enumerate().map(|(i, tile)| {
            let ((pl, ml), (pr, mr)) = (air(i == 0), air(i == last));
            div().flex_none().pl(pl).ml(ml).pr(pr).mr(mr).child(tile)
        });
        let runs_on = runs_on(arts.many(), room);
        let row = scroll::x(div().id("artifacts-row"))
            .track(&arts.row)
            .fading(Ground::of(on), runs_on)
            .flex()
            .gap(px(TILE_GAP))
            .py(px(RING))
            .when(large && !runs_on && self.reading.artifact_fills(), |d| d.justify_center())
            .children(tiles);
        // The ring round the chosen one is not cut at the row's edge.
        let row = div().flex_none().h(px(row_h(arts.many(), room) + 2. * RING)).m(px(-RING)).child(row);
        row.debug_selector(|| "artifacts-row".into())
    }

    /// Its name, and beside that as much as there is room for: that it is out of date, where it is and which
    /// one of all it is. The name is cut only when it stands alone, and its tooltip says what has no room.
    fn told(&self, line: Div, h: f32, p: &Piece, t: &Theme) -> Div {
        let (at, n) = (self.reading.chosen_at(), self.reading.arts.pieces.len());
        let part =
            |what: &'static str| div().debug_selector(move || what.into()).flex().items_center().h(px(h));
        let stale = p.stale();
        let more = [Some(whereabouts(p.local).into()), stale.clone()].into_iter().flatten();
        let name = div().debug_selector(|| "artifact-name".into()).min_w_0().truncate();
        let title = part("artifact-title")
            .id("artifact-title")
            .min_w_0()
            .max_w_full()
            .gap_1p5()
            .tip(Tip::of(p.name.clone()).rows(more.collect::<Vec<SharedString>>()))
            .children(stale.is_some().then(|| crate::ui::dot(t.warning)))
            .child(name.typeset(t, Role::Small).child(select::read(p.name.clone())));
        let old = stale.map(|_| part("artifact-old").child(meta(t, OLD).text_color(t.warning)));
        let count = (n > 1).then(|| part("artifact-count").child(meta(t, format!("{} of {n}", at + 1))));
        let beside = div().debug_selector(|| "artifact-told".into()).flex().flex_1().min_w_0().h(px(h));
        // What has no room goes to the next line, which nobody sees.
        line.child(
            beside
                .flex_wrap()
                .content_start()
                .overflow_hidden()
                .gap_x_3()
                .child(title)
                .children(old)
                .child(part("artifact-where").child(kept(p.local, meta(t, whereabouts(p.local)), t)))
                .children(count),
        )
    }

    fn stage(&self, c: &Change, p: &Piece, t: &Theme, cx: &mut Context<Self>) -> Div {
        let room = self.reading.artifact_stage();
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .items_center()
            .child(self.large(c, p, room, t, cx))
    }

    /// One artifact over the whole page, with a way back to it and to the others.
    pub(in crate::app) fn artifact_filling(
        &self,
        c: &Change,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let p = self.reading.arts.pieces.get(self.reading.chosen_at())?;
        let back = button("artifact-back", "Description")
            .icon(Icon::Back)
            .small()
            .tooltip("Back to the description (esc)")
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.leave_artifact(cx)));
        let line = div().flex().flex_none().items_center().gap_3().h(px(BACK_H)).mb(px(FILL_GAP));
        let line = self.told(line.child(back), BACK_H, p, t).child(self.piece_actions(c, p, cx));
        let room = self.reading.window_w - 2. * page::PAD;
        let row = (self.reading.arts.pieces.len() > 1)
            .then(|| self.artifacts_row(true, room, t.background, t, cx).mt(px(ROW_GAP - RING)));
        Some(
            div()
                .debug_selector(|| "artifact-filling".into())
                .flex()
                .flex_col()
                .size_full()
                .min_h_0()
                .pt(px(FILL_TOP))
                .px(px(page::PAD))
                .pb(px(FOOT))
                .child(line)
                .child(self.stage(c, p, t, cx).justify_center())
                .children(row),
        )
    }

    /// The row under the page's head while the panel is closed.
    pub(in crate::app::detail) fn artifacts_closed(
        &self,
        room: f32,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let arts: &Arts = &self.reading.arts;
        if arts.stood == 0 || self.reading.stand().panel.is_some() {
            return None;
        }
        let n = if arts.pieces.is_empty() { arts.stood } else { arts.pieces.len() };
        let label = div().flex().items_center().h(px(LINE_H)).mb(px(LINE_GAP));
        let label =
            label.child(div().typeset(t, Role::Meta).child(select::label(format!("Artifacts · {n}"))));
        let row = self.artifacts_row(false, room, t.background, t, cx);
        let group = div().flex().flex_col().min_w_0().child(label).child(row);
        Some(group.debug_selector(|| "artifacts-closed".into()))
    }

    /// A picture, a recording or a page of the description, as the one line it is there.
    pub(in crate::app::detail) fn mention(
        &self,
        n: usize,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let p = self.reading.arts.pieces.iter().find(|p| p.block == Some(n))?;
        let mark = match &p.what {
            What::Film { .. } => Icon::Play,
            _ => Icon::Picture,
        };
        let (id, ink) = (p.id.clone(), t.text);
        Some(
            div()
                .id(("mention", n))
                .flex()
                .items_center()
                .gap_2()
                .max_w_full()
                .h(px(MENTION_H))
                .cursor_pointer()
                .type_size(Size::Body)
                .text_color(t.text_muted)
                .hover(move |s| s.text_color(ink))
                .child(icon::draw(mark, t.text_muted).size(px(icon::SIZE)))
                .child(
                    div()
                        .id("mention-name")
                        .min_w_0()
                        .truncate()
                        .child(p.name.clone())
                        .tip_when_cut(p.name.clone()),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_artifact(id.clone(), cx)
                })),
        )
    }

    /// The strip's button: how many artifacts there are, and the panel open or closed.
    pub(in crate::app::detail) fn artifacts_way(
        &self,
        c: &Change,
        cx: &mut Context<Self>,
    ) -> Option<crate::ui::Button> {
        let n = self.reading.arts.pieces.len();
        if n == 0 && c.artifacts_unread.is_none() {
            return None;
        }
        let says = if n == 0 { "Artifacts".to_string() } else { format!("Artifacts {n}") };
        let does = if self.reading.shows_artifact() { "Close the artifacts" } else { "Open the artifacts" };
        let way = button("artifacts", says).small().selected(self.reading.shows_artifact());
        Some(
            match &c.artifacts_unread {
                Some(why) => {
                    way.tone(Tone::Warning).tooltip(format!("The host did not give its artifacts: {why}"))
                }
                None => way.tooltip(does).shortcut("artifacts"),
            }
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_artifacts(cx))),
        )
    }
}
