//! The charts in the description on screen, each laid out once for its text and the width it has, off the window's
//! thread.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    AnyElement, ClickEvent, Context, Entity, MouseButton, MouseDownEvent, ScrollHandle, SharedString, Task,
    div, prelude::*, px,
};
use murdock_core::diagram::{Drawing, Refused, kept};
use murdock_core::forge::charts;

use super::tabs::DetailKey;
use super::{Load, Main, OrGone};
use crate::change::Change;
use crate::diagram::{Shaper, drawn};
use crate::markdown::Block;
use crate::off::Off;
use crate::theme::Theme;

/// Between the frame and the chart in it.
const PAD: f32 = 16.;
/// How far a chart a little too wide is made smaller, which leaves its smallest text the size of code. One wider
/// than that scrolls sideways.
const LEAST: f32 = 12. / 13.;
/// Past this many charts, those that are not on the page are let go.
const KEPT: usize = 24;

/// How tall a chart stands on the page. One taller is cut there, and whole in the viewer.
const TALL: f32 = 800.;
/// How much taller than that still stands whole, so no chart is cut for a last few lines.
const SLACK: f32 = 120.;

/// Why a chart is not drawn, and the picture of it that is shown instead where there is one.
#[derive(Debug, Clone)]
pub(super) struct NotDrawn {
    pub why: SharedString,
    pub too_large: bool,
    pub picture: Option<PathBuf>,
}

type Laid = Result<Arc<Drawing>, NotDrawn>;

/// A chart laid out for one width. One laid out for another is shown until it is there.
pub(super) struct Kept {
    room: u32,
    laid: Laid,
    /// Where a chart wider than the page is scrolled to.
    at: ScrollHandle,
}

#[derive(Default)]
pub(super) struct Held {
    pub kept: HashMap<SharedString, Kept>,
    pub drawing: Option<Task<()>>,
}

/// The text of each chart of a page.
fn on_page(c: &Change) -> impl Iterator<Item = &SharedString> {
    c.description.blocks().iter().filter_map(|b| if let Block::Diagram(p) = b { Some(&p.text) } else { None })
}

/// The width a chart has in a description `w` wide, in steps, so a window being resized is not laid out at every one.
fn room(w: f32) -> u32 {
    (((w - 2. * PAD - 2.) / 8.).floor() * 8.).max(160.) as u32
}

#[derive(Debug, PartialEq)]
struct Fit {
    k: f32,
    pad: f32,
    /// It scrolls sideways.
    wide: bool,
}

/// How a chart `w` wide stands in `room`, or with half the padding in a frame `frame` wide.
fn fit(w: f32, room: f32, frame: f32) -> Fit {
    match w * LEAST {
        least if least <= room => Fit { k: (room / w).min(1.), pad: PAD, wide: false },
        least if least <= frame - PAD => Fit { k: LEAST, pad: PAD / 2., wide: false },
        _ => Fit { k: LEAST, pad: PAD, wide: true },
    }
}

impl Main {
    /// Asks the host whether the charts this page shows are still attached, once for each time it is read.
    pub(super) fn charts_look(&self, key: &DetailKey, change: &Change, cx: &mut Context<Self>) {
        let Some(session) = self.repos.session(key.repo()) else { return };
        let Some(pr) = change.pr.as_ref().filter(|_| !session.forge.kind().draws_charts()).map(|p| p.id)
        else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let look = move || session.forge.look_for_charts(pr);
            match cx.background_executor().off(look).await {
                Ok(true) => this.update(cx, |_, cx| crate::frames::notify(cx)).or_gone(),
                Ok(false) => {}
                Err(e) => {
                    tracing::debug!(target: "murdock::http", "#{pr}: its attachments were not listed: {e:#}")
                }
            }
        })
        .detach();
    }

    pub(super) fn diagrams_follow(&mut self, cx: &mut Context<Self>) {
        if self.diagrams.drawing.is_some() {
            return;
        }
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let room = room(self.reading.stand().text);
        let laid = |s: &&SharedString| self.diagrams.kept.get(*s).is_some_and(|k| k.room == room);
        let wanted: HashSet<SharedString> = on_page(c).filter(|s| !laid(s)).cloned().collect();
        if wanted.is_empty() {
            return;
        }
        let system = cx.text_system().clone();
        self.diagrams.drawing = Some(cx.spawn(async move |this, cx| {
            let (laid, took) = cx
                .background_executor()
                .off(move || {
                    let at = std::time::Instant::now();
                    let shaper = Shaper(gpui::WindowTextSystem::new(system));
                    let one = |source: SharedString| {
                        let tried = catch_unwind(AssertUnwindSafe(|| {
                            murdock_core::diagram::draw(&source, room as f32, &shaper)
                        }));
                        let laid = tried.unwrap_or_else(|_| Err(Refused("it could not be laid out".into())));
                        let laid = laid.map(Arc::new).map_err(|why| NotDrawn {
                            too_large: why.is_too_large(),
                            why: why.0.into(),
                            picture: charts::picture_of(&source),
                        });
                        (source, laid)
                    };
                    (wanted.into_iter().map(one).collect::<Vec<_>>(), at.elapsed())
                })
                .await;
            this.update(cx, |this, cx| {
                tracing::info!(
                    target: "murdock::timing",
                    charts = laid.len() as u64,
                    layout_us = took.as_micros() as u64,
                    "diagrams"
                );
                this.diagrams.drawing = None;
                this.diagrams.kept.extend(laid.into_iter().map(|(source, laid)| {
                    let at = ScrollHandle::new();
                    if let Ok(drawing) = &laid {
                        at.set_offset(gpui::point(px(-opens_at(drawing, room as f32)), px(0.)));
                    }
                    (source, Kept { room, laid, at })
                }));
                if this.diagrams.kept.len() > KEPT
                    && let Some(Load::Ready(c)) = this.reading.detail()
                {
                    let here: HashSet<&SharedString> = on_page(c).collect();
                    this.diagrams.kept.retain(|source, _| here.contains(source));
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        }));
    }

    /// The chart in its frame, or why it is not drawn.
    pub(super) fn diagram_block(
        &self,
        n: usize,
        source: &SharedString,
        t: &Theme,
        me: &Entity<Self>,
    ) -> Result<AnyElement, NotDrawn> {
        let w = self.reading.stand().text;
        let room = room(w);
        let frame = div()
            .w_full()
            .rounded_lg()
            .overflow_hidden()
            .border_1()
            .border_color(t.border_variant)
            .bg(t.background);
        let Some(kept) = self.diagrams.kept.get(source) else {
            return Ok(frame.h_32().into_any_element());
        };
        let drawing = kept.laid.clone()?;
        let Fit { k, pad, wide } = fit(drawing.w, room as f32, w - 2.);
        let cut = drawing.h * k > TALL + SLACK;
        let chart = drawn(drawing.clone(), k, t);
        let inner = crate::scroll::x(div().id(("diagram-scroll", n)))
            .track(&kept.at)
            .fading(crate::scroll::Ground::of(t.background), wide)
            .flex()
            .when(!wide, |d| d.justify_center())
            .py_4()
            // scale: `PAD`, or half of it.
            .px(px(pad))
            .child(chart);
        let text = source.to_string();
        Ok(frame
            .id(("diagram", n))
            .debug_selector(move || format!("diagram-{n}"))
            .cursor_pointer()
            .on_click({
                let me = me.clone();
                move |_: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    me.update(cx, |this, cx| this.media.open_chart(drawing.clone(), cx))
                }
            })
            .on_mouse_down(MouseButton::Right, {
                let me = me.clone();
                move |ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let mut items = Vec::new();
                    super::menu::copy_item(
                        &mut items,
                        "Copy diagram text",
                        "the diagram's text",
                        text.clone(),
                    );
                    me.update(cx, |this, cx| this.raise_menu(ev.position, items, window, cx));
                }
            })
            .relative()
            // grid: `TALL`.
            .when(cut, |d| d.max_h(px(TALL)))
            .child(inner)
            .children(cut.then(|| more(t)))
            .into_any_element())
    }

    /// The picture that was attached of a chart, where the chart itself cannot be drawn.
    pub(super) fn chart_picture(&self, n: usize, path: PathBuf, me: &Entity<Self>) -> Option<AnyElement> {
        let picture = crate::ui::local_picture(&path)?;
        let me = me.clone();
        let open = move |_: &ClickEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
            cx.stop_propagation();
            me.update(cx, |this, cx| this.media.open_viewer(vec![path.clone()], path.clone(), cx))
        };
        let frame = div().id(("diagram-picture", n)).cursor_pointer().on_click(open).child(picture);
        Some(frame.into_any_element())
    }
}

/// The foot of a chart that is cut: its last lines fade, and a word says there is more.
fn more(t: &Theme) -> gpui::Div {
    use crate::typo::{Role, Typeset};
    let c = t.background;
    let fading = gpui::linear_gradient(
        180.,
        gpui::linear_color_stop(c.opacity(0.), 0.),
        gpui::linear_color_stop(c, 0.7),
    );
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h_16()
        .bg(fading)
        .flex()
        .items_end()
        .justify_center()
        .pb_2()
        // pressed: the picture opens.
        .child(div().typeset(t, Role::Meta).child("Open the whole diagram"))
}

/// How far from its left edge a chart wider than `room` opens, so that where it begins is on the page.
fn opens_at(chart: &Drawing, room: f32) -> f32 {
    let Some(first) = chart.first() else { return 0. };
    let (left, right) = (first.x * LEAST, (first.x + first.w) * LEAST);
    if right <= room {
        return 0.;
    }
    ((left + right - room) / 2.).min(chart.w * LEAST - room).max(0.)
}

thread_local! {
    /// The charts too large to draw whose text was asked for, by their addresses.
    static OPENED: RefCell<HashSet<String>> = RefCell::default();
}

/// The line in the place of a chart that is too large to draw, and behind a press its `text`.
pub(super) fn too_large(
    t: &Theme,
    source: &str,
    says: impl IntoElement,
    text: impl FnOnce() -> gpui::Div,
) -> gpui::Div {
    let key = kept::address(source);
    let open = OPENED.with_borrow(|o| o.contains(&key));
    let way = if open { "Hide its text" } else { "Show its text" };
    let press = crate::ui::button(SharedString::from(format!("too-large-{key}")), way).small().on_click(
        move |_: &ClickEvent, window, cx| {
            cx.stop_propagation();
            OPENED.with_borrow_mut(|o| {
                if !o.remove(&key) {
                    o.insert(key.clone());
                }
            });
            window.refresh();
        },
    );
    let press = div().debug_selector(|| "too-large".into()).child(press);
    let line = div().flex().items_center().gap_2().child(aside(t, says).pt_0()).child(press);
    div().child(line).children(open.then(|| text().mt_1()))
}

pub const TOO_LARGE: &str = "A diagram too large to draw.";

/// A quiet line about a chart, under it or in its place.
pub(super) fn aside(t: &Theme, says: impl IntoElement) -> gpui::Div {
    use crate::typo::{Role, Typeset};
    div().pt_1().typeset(t, Role::MetaFaint).line_height(px(16.)).child(says)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chart_is_never_wider_than_its_frame_nor_its_text_under_code_size() {
        for frame in [300., 574., 798.] {
            let room = room(frame + 2.) as f32;
            for w in (40..3000).map(|w| w as f32) {
                let Fit { k, pad, wide } = fit(w, room, frame);
                assert!(wide || w * k + 2. * pad <= frame + 0.1, "{w} in {frame}");
                assert!(k <= 1. && 13. * k >= 12. - 0.001);
            }
            assert_eq!(fit(100., room, frame), Fit { k: 1., pad: PAD, wide: false });
        }
    }

    #[test]
    fn a_chart_wider_than_the_page_opens_where_it_begins() {
        use murdock_core::diagram::{Paint, Part, Rect, Shape};
        let shape = |x: f32, shape| Part::Shape {
            at: Rect { x, y: 0., w: 60., h: 30. },
            shape,
            paint: Paint::default(),
        };
        let room = 600.;
        for x in (0..2940).step_by(20).map(|x| x as f32) {
            let parts = vec![shape(0., Shape::Group), shape(10., Shape::Box), shape(x, Shape::Start)];
            let at = opens_at(&Drawing { w: 3000., h: 30., parts }, room);
            assert!(at >= 0. && at <= 3000. * LEAST - room, "{x}");
            assert!(x * LEAST >= at - 0.1 && (x + 60.) * LEAST <= at + room + 0.1, "{x} at {at}");
            assert!(at == 0. || (x + 60.) * LEAST > room, "{x} is on the page as it is");
        }
        assert_eq!(
            opens_at(&Drawing { w: 3000., h: 30., parts: vec![shape(2000., Shape::Group)] }, room),
            0.
        );
    }
}
