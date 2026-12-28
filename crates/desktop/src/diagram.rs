//! A chart as the app draws it: the geometry from `murdock_core::diagram`, in the app's own font and the theme's
//! colours, as lines and text at whatever size it is asked for, so it stays sharp when it is enlarged.

use std::sync::Arc;

use gpui::{
    App, BorderStyle, Bounds, Canvas, Hsla, PathBuilder, Pixels, Point, Rgba, SharedString, Styled,
    TextAlign, TextRun, Window, canvas, point, px, quad, size,
};
use murdock_core::diagram::paint::{Edge, Ink, Inks, Mark, Step, marks};
use murdock_core::diagram::{Drawing, Face, Measure, Rect};

use crate::theme::contrast::over;
use crate::theme::{SANS, Theme};

fn run(text: &str, face: Face, color: Hsla) -> TextRun {
    let mut font = crate::theme::font(SANS);
    if face == Face::Title {
        font.weight = gpui::FontWeight::MEDIUM;
    }
    TextRun { len: text.len(), font, color, background_color: None, underline: None, strikethrough: None }
}

/// Measures with a shaper of its own, so a chart can be laid out off the window's thread.
pub struct Shaper(pub gpui::WindowTextSystem);

impl Measure for Shaper {
    fn width(&self, text: &str, face: Face) -> f32 {
        let runs = [run(text, face, gpui::black())];
        let text = SharedString::from(text.replace('\n', " "));
        f32::from(self.0.shape_line(text, px(face.size()), &runs, None).width)
    }
}

fn inks(t: &Theme) -> Inks {
    let rgb = |c: Hsla| {
        let c = over(c, t.background.into());
        [c.r, c.g, c.b]
    };
    let plain = rgb(t.elevated);
    Inks {
        ground: rgb(t.background),
        plain,
        sheet: plain.into(),
        text: rgb(t.text),
        muted: rgb(t.text_muted),
        edge: rgb(t.border),
    }
}

fn hsla(ink: Ink) -> Hsla {
    let [r, g, b] = ink.rgb;
    Rgba { r, g, b, a: ink.alpha }.into()
}

struct Pen {
    at: Point<Pixels>,
    k: f32,
}

impl Pen {
    fn spot(&self, (x, y): (f32, f32)) -> Point<Pixels> {
        point(self.at.x + px(x * self.k), self.at.y + px(y * self.k))
    }

    fn long(&self, v: f32) -> Pixels {
        px(v * self.k)
    }

    fn bounds(&self, r: &Rect) -> Bounds<Pixels> {
        Bounds::new(self.spot((r.x, r.y)), size(self.long(r.w), self.long(r.h)))
    }

    fn along(&self, mut path: PathBuilder, steps: &[Step], closed: bool, ink: Ink, window: &mut Window) {
        for (n, step) in steps.iter().enumerate() {
            match step {
                Step::To(to) if n == 0 => path.move_to(self.spot(*to)),
                Step::To(to) => path.line_to(self.spot(*to)),
                Step::Round { by, to } => path.curve_to(self.spot(*to), self.spot(*by)),
                Step::Bow { by: [a, b], to } => {
                    path.cubic_bezier_to(self.spot(*to), self.spot(*a), self.spot(*b))
                }
            }
        }
        if closed {
            path.close();
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, hsla(ink));
        }
    }

    fn mark(&self, mark: Mark, window: &mut Window, cx: &mut App) {
        match mark {
            Mark::Box { at, corner, fill, edge } => {
                let clear = gpui::transparent_black();
                let (width, ink) = edge.map_or((0., clear), |e| (e.width, hsla(e.ink)));
                let dashed = edge.is_some_and(|e| e.dash.is_some());
                let style = if dashed { BorderStyle::Dashed } else { BorderStyle::Solid };
                let (fill, corner) = (fill.map_or(clear, hsla), self.long(corner));
                window.paint_quad(quad(self.bounds(&at), corner, fill, self.long(width), ink, style));
            }
            Mark::Path { steps, closed, fill, edge } => {
                if let Some(ink) = fill {
                    self.along(PathBuilder::fill(), steps, closed, ink, window);
                }
                if let Some(Edge { width, ink, dash }) = edge {
                    let mut path = PathBuilder::stroke(self.long(width));
                    if let Some(dash) = dash {
                        path = path.dash_array(&dash.map(|d| self.long(d)));
                    }
                    self.along(path, steps, closed, ink, window);
                }
            }
            Mark::Text { at, text, face, ink, left } => {
                let text = SharedString::from(text.replace('\n', " "));
                let runs = [run(&text, face, hsla(ink.into()))];
                let shaped = window.text_system().shape_line(text, self.long(face.size()), &runs, None);
                let from = self.spot((at.x, at.y));
                let aside = if left { px(0.) } else { (self.long(at.w) - shaped.width) / 2. };
                let from = point(from.x + aside, from.y);
                let _ = shaped.paint(from, self.long(at.h), TextAlign::Left, None, window, cx);
            }
        }
    }
}

/// `drawing` at `k` times the size it was laid out in, and as large as that makes it.
pub fn drawn(drawing: Arc<Drawing>, k: f32, t: &Theme) -> Canvas<()> {
    let inks = inks(t);
    let (w, h) = (drawing.w * k, drawing.h * k);
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            let seen = window.content_mask().bounds;
            let pen = Pen { at: bounds.origin, k };
            for part in drawing.parts.iter().filter(|p| seen.intersects(&pen.bounds(&p.reach()))) {
                marks(part, inks, &mut |mark| pen.mark(mark, window, cx));
            }
        },
    )
    .flex_none()
    // glyph: the chart's own measure, from its layout.
    .w(px(w))
    .h(px(h))
}
