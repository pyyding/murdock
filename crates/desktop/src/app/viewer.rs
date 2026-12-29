use super::{Load, Main, detail::artifacts::Zoom};
use crate::pictures::img;
use crate::pictures::{self, Press};
use crate::typo::{Size, Typeset};
use crate::ui::{Modal, Tips};
use gpui::prelude::*;
use murdock_core::diagram::Drawing;
use murdock_kit::zoom::{Frame, Pinch, Stand};
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    ClickEvent, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, PinchEvent, Pixels, Point, ScrollDelta, ScrollEvent,
    StatefulInteractiveElement, Styled, TouchPhase, Window, div, px,
};

use crate::icon::{self, Icon};
use crate::theme::Theme;

const PICTURE: &str = "picture";
const SIDE: f32 = 72.;
const ENDS: f32 = 56.;
const HIDPI_WIDTH: f32 = 1600.;
/// A chart opens as large as fits, up to this many times the size it is read at.
const CHART: f32 = 2.;
/// Round a chart, on the ground it is drawn on.
const CHART_PAD: f32 = 32.;

pub(super) enum Shown {
    Picture(PathBuf),
    Chart(Arc<Drawing>),
}

pub(super) struct Viewer {
    shown: Vec<Shown>,
    at: usize,
    stand: Cell<Stand>,
    /// The frame it was drawn in last.
    frame: Cell<Option<Frame>>,
    pinch: Pinch,
    drag: Option<(Point<Pixels>, Stand)>,
    moved: bool,
    /// The press before landed on the picture here. The one that opened it did not.
    pressed: bool,
}

impl Viewer {
    fn reset(&mut self) {
        self.stand.set(Stand::FITS);
        (self.drag, self.pressed) = (None, false);
    }

    fn stands(&mut self, cx: &mut Context<Main>, f: impl FnOnce(&Frame, Stand) -> Stand) {
        let Some(frame) = self.frame.get() else { return };
        let now = f(&frame, self.stand.get());
        if self.stand.replace(now) != now {
            crate::frames::notify(cx);
        }
    }
}

fn pair(at: Point<Pixels>) -> (f32, f32) {
    (at.x.into(), at.y.into())
}

/// A button over the picture, the same on any of them.
fn round(id: &'static str, size: f32, i: Icon) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .absolute()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(gpui::black().opacity(0.5))
        .hover(|s| s.bg(gpui::black().opacity(0.75)))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(icon::draw(i, gpui::white()))
}

/// The room of the whole window, and the picture in its middle.
fn frame(path: &std::path::Path, vw: f32, vh: f32) -> Frame {
    let (w, h) = murdock_core::artifact_files::picture_size(path)
        .map(|(w, h)| (w as f32, h as f32))
        .unwrap_or((800., 600.));
    let scale = if w >= HIDPI_WIDTH { 0.5 } else { 1. };
    let (w, h) = (w * scale, h * scale);
    let fit = ((vw - 2. * SIDE).max(80.) / w).min((vh - 2. * ENDS).max(80.) / h).min(1.);
    Frame { room: (vw, vh), fit: (w * fit, h * fit), own: 1. / fit, top: false }
}

fn frame_of_chart(d: &Drawing, vw: f32, vh: f32) -> Frame {
    let (w, h) = (d.w + 2. * CHART_PAD, d.h + 2. * CHART_PAD);
    let fit = ((vw - 2. * SIDE).max(80.) / w).min((vh - 2. * ENDS).max(80.) / h).min(CHART);
    Frame { room: (vw, vh), fit: (w * fit, h * fit), own: 1. / fit, top: false }
}

impl Main {
    /// The picture at `url` among those of the text it stands in: the comment `of`, or the description.
    pub(super) fn view_picture(&mut self, url: &str, of: Option<u64>, cx: &mut Context<Self>) {
        use murdock_core::artifact_files::{Found, cached, found};
        let Some(path) = cached(url) else { return };
        if self.picture_hears(&path, cx) {
            return;
        }
        let all = match (of, self.reading.detail()) {
            (Some(id), Some(Load::Ready(c))) => {
                let all = crate::markdown::picture_urls(&super::menu::comment_body(c, id));
                let picture = |url: &&String| found(url) != Some(Found::Recording);
                all.iter().filter(picture).filter_map(|url| cached(url)).collect()
            }
            _ => self.reading.description_pictures().into_iter().map(|(_, p)| p).collect(),
        };
        self.media.open_viewer(all, path, cx);
    }

    /// A press on a picture that moves, if it is for that: it plays where nothing does by itself, and one too large
    /// to play here opens in the system's viewer.
    pub(super) fn picture_hears(&mut self, path: &std::path::Path, cx: &mut Context<Self>) -> bool {
        match pictures::pressed(path, cx) {
            Press::Opens => return false,
            Press::Plays => {}
            Press::TooLarge => {
                self.open_outside(path, cx);
                self.answer("opened in the system's viewer: this picture is too large to play here");
            }
        }
        crate::frames::notify(cx);
        true
    }

    pub(super) fn picture_menu(
        &mut self,
        path: PathBuf,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = vec![
            ("Copy image".into(), super::menu::MenuAct::CopyImage(path.clone())),
            ("Save image…".into(), super::menu::MenuAct::SaveImage(path)),
        ];
        self.raise_menu(at, items, window, cx);
        crate::frames::notify(cx);
    }

    pub(super) fn copy_picture(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        match crate::clip::copy_image(path, cx) {
            Ok(()) => self.answer("image copied"),
            Err(e) => self.fail_with("copying the image", &e),
        }
        crate::frames::notify(cx);
    }

    pub(super) fn save_picture(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let ext = murdock_core::trace::read(&path)
            .ok()
            .and_then(|b| crate::clip::picture_kind(&path, &b))
            .unwrap_or("png");
        let dir = dirs_download();
        let name = format!("image.{ext}");
        let asked = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(to))) = asked.await else { return };
            let done = std::fs::copy(&path, &to);
            let _ = this.update(cx, |this, cx| {
                match done {
                    Ok(_) => this.answer(format!("saved {}", to.display())),
                    Err(e) => this.fail_with("saving the image", &anyhow::anyhow!(e)),
                }
                crate::frames::notify(cx);
            });
        })
        .detach();
    }
}

fn dirs_download() -> PathBuf {
    let home = murdock_core::brand::home().unwrap_or_else(|| PathBuf::from("."));
    let dl = home.join("Downloads");
    if dl.is_dir() { dl } else { home }
}

impl super::state::Media {
    pub(super) fn open_viewer(&mut self, all: Vec<PathBuf>, path: PathBuf, cx: &mut Context<Main>) {
        let (shown, at) = match all.iter().position(|p| *p == path) {
            Some(at) => (all, at),
            None => (vec![path], 0),
        };
        tracing::info!(target: "murdock::ui", "view picture {} of {}", at + 1, shown.len());
        pictures::plays(&shown[at]);
        self.view(shown.into_iter().map(Shown::Picture).collect(), at, cx);
    }

    pub(super) fn open_chart(&mut self, chart: Arc<Drawing>, cx: &mut Context<Main>) {
        tracing::info!(target: "murdock::ui", "view a diagram");
        self.view(vec![Shown::Chart(chart)], 0, cx);
    }

    fn view(&mut self, shown: Vec<Shown>, at: usize, cx: &mut Context<Main>) {
        self.viewer = Some(Viewer {
            shown,
            at,
            stand: Cell::new(Stand::FITS),
            frame: Cell::default(),
            pinch: Pinch::default(),
            drag: None,
            moved: false,
            pressed: false,
        });
        crate::frames::notify(cx);
    }

    pub(super) fn close_viewer(&mut self, cx: &mut Context<Main>) {
        if self.viewer.take().is_some() {
            crate::frames::notify(cx);
        }
    }

    pub(super) fn zoom_viewer(&mut self, to: Zoom, cx: &mut Context<Main>) {
        if let Some(v) = self.viewer.as_mut() {
            v.stands(cx, |frame, s| to.of(frame, s));
        }
    }

    pub(super) fn step_viewer(&mut self, by: isize, cx: &mut Context<Main>) {
        let Some(v) = self.viewer.as_mut() else { return };
        let n = v.shown.len() as isize;
        if n < 2 {
            return;
        }
        v.at = (v.at as isize + by).rem_euclid(n) as usize;
        if let Shown::Picture(path) = &v.shown[v.at] {
            pictures::plays(path);
        }
        v.reset();
        crate::frames::notify(cx);
    }

    pub(super) fn render_viewer(
        &self,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Main>,
    ) -> Option<Modal> {
        let v = self.viewer.as_ref()?;
        let shown = v.shown.get(v.at)?;
        let size = window.viewport_size();
        let (vw, vh) = (f32::from(size.width), f32::from(size.height));
        let frame = match shown {
            Shown::Picture(path) => frame(path, vw, vh),
            Shown::Chart(chart) => frame_of_chart(chart, vw, vh),
        };
        if let Some(was) = v.frame.replace(Some(frame)).filter(|was| *was != frame) {
            v.stand.set(frame.after(&was, v.stand.get()));
        }
        let stand = v.stand.get();
        let (dw, dh) = frame.size(stand.times);
        let (left, top) = frame.place(stand);
        let n = v.shown.len();
        let arrow = |id: &'static str, i: Icon, by: isize| {
            round(id, 40., i)
                .top(px(vh / 2. - 20.))
                .when(by < 0, |d| d.left(px(16.)))
                .when(by > 0, |d| d.right(px(16.)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.media.step_viewer(by, cx)))
        };
        let face = match shown {
            Shown::Picture(path) => {
                img(path.clone()).size_full().object_fit(gpui::ObjectFit::Contain).into_any_element()
            }
            Shown::Chart(chart) => {
                let k = dw / (chart.w + 2. * CHART_PAD);
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_lg()
                    .bg(t.background)
                    .child(crate::diagram::drawn(chart.clone(), k, t))
                    .into_any_element()
            }
        };
        let picture = div()
            .debug_selector(|| "viewer-picture".into())
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(dw))
            .h(px(dh))
            .child(face);
        let over = move |p: Point<Pixels>| {
            let (x, y) = (f32::from(p.x), f32::from(p.y));
            x >= left && x <= left + dw && y >= top && y <= top + dh
        };
        let menu_path = match shown {
            Shown::Picture(path) => Some(path.clone()),
            Shown::Chart(_) => None,
        };
        let pinches = cx.listener(|this, ev: &PinchEvent, _, cx| {
            let Some(v) = this.media.viewer.as_mut() else { return };
            let by = v.pinch.step(ev.phase == TouchPhase::Started, ev.delta);
            v.stands(cx, |f, s| f.zoomed(s, by, pair(ev.position)));
        });
        let el = div()
            .id("picture-viewer")
            .relative()
            .w(px(vw))
            .h(px(vh))
            .overflow_hidden()
            .cursor(if !stand.fits() { gpui::CursorStyle::OpenHand } else { gpui::CursorStyle::Arrow })
            .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _, cx| {
                let Some(v) = this.media.viewer.as_mut() else { return };
                let by = ev.delta.pixel_delta(px(20.));
                match ev.delta {
                    ScrollDelta::Pixels(_) => v.stands(cx, |f, s| f.moved(s, (by.x.into(), by.y.into()))),
                    // A wheel has no two fingers to pinch with.
                    ScrollDelta::Lines(_) | ScrollDelta::Pages(_) => {
                        let by = (f32::from(by.y) * 0.003).exp();
                        v.stands(cx, |f, s| f.zoomed(s, by, pair(ev.position)));
                    }
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if let Some(v) = this.media.viewer.as_mut() {
                        let (stand, me) = (v.stand.get(), cx.entity());
                        v.drag = Some((ev.position, stand));
                        v.moved = false;
                        crate::drag::start(PICTURE, move |_, cx| {
                            me.update(cx, |this, cx| {
                                if let Some(v) = this.media.viewer.as_mut() {
                                    v.drag = None;
                                    v.stand.set(stand);
                                }
                                crate::frames::notify(cx);
                            })
                        });
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                let Some(v) = this.media.viewer.as_mut() else { return };
                let Some((from, stand)) = v.drag else { return };
                if !crate::drag::over(PICTURE, ev) {
                    v.drag = None;
                    return;
                }
                let (dx, dy) = (f32::from(ev.position.x - from.x), f32::from(ev.position.y - from.y));
                if dx.abs() + dy.abs() > 3. {
                    v.moved = true;
                }
                v.stands(cx, |f, _| f.moved(stand, (dx, dy)));
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseUpEvent, _, cx| {
                    let Some(v) = this.media.viewer.as_mut() else { return };
                    let pressed = v.drag.take().is_some();
                    if !pressed || v.moved {
                        return;
                    }
                    let before = std::mem::replace(&mut v.pressed, true);
                    match over(ev.position) {
                        true if ev.click_count.is_multiple_of(2) && before => {
                            v.stands(cx, |f, s| f.pressed_twice(s, pair(ev.position)));
                        }
                        true => {}
                        false => this.media.close_viewer(cx),
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if let Some(path) = menu_path.clone().filter(|_| over(ev.position)) {
                        this.picture_menu(path, ev.position, window, cx);
                    }
                }),
            )
            .child(picture)
            .child(murdock_kit::zoom::pinched(pinches))
            .when(n > 1, |d| {
                d.child(arrow("viewer-prev", Icon::ChevronLeft, -1))
                    .child(arrow("viewer-next", Icon::ChevronRight, 1))
                    .child(
                        div().absolute().bottom(px(16.)).left_0().w(px(vw)).flex().justify_center().child(
                            div()
                                .px_2()
                                .rounded_md()
                                .bg(gpui::black().opacity(0.5))
                                .type_size(Size::Meta)
                                .text_color(gpui::white())
                                .child(format!("{} / {n}", v.at + 1)),
                        ),
                    )
            })
            .child(
                round("viewer-close", 32., Icon::Close)
                    .top(px(16.))
                    .right(px(16.))
                    .tip("Close (esc)")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.media.close_viewer(cx))),
            );
        Some(Modal::new(crate::layer::OVER_DIALOG, gpui::black().opacity(0.88), el, div).still())
    }
}

#[cfg(test)]
impl Viewer {
    pub(super) fn len(&self) -> usize {
        self.shown.len()
    }

    pub(super) fn nth(&self) -> usize {
        self.at
    }
}

impl super::state::Media {
    pub(super) fn viewer_key(&mut self, key: &str, cx: &mut Context<Main>) -> bool {
        if self.viewer.is_none() {
            return false;
        }
        match key {
            "escape" => self.close_viewer(cx),
            "left" => self.step_viewer(-1, cx),
            "right" => self.step_viewer(1, cx),
            _ => return false,
        }
        true
    }
}

impl super::state::OnScreen {
    pub(super) fn description_pictures(&self) -> Vec<(String, PathBuf)> {
        let Some(Load::Ready(c)) = self.detail() else { return Vec::new() };
        c.description
            .blocks()
            .iter()
            .filter_map(|b| match b {
                crate::markdown::Block::Picture { url, .. } => {
                    murdock_core::artifact_files::cached(url).map(|p| (url.clone(), p))
                }
                _ => None,
            })
            .collect()
    }
}
