//! How a chart looks: each part of a `Drawing` as a few plain marks in the colours of whoever draws it. The app's
//! own canvas and `picture` both draw these marks and decide nothing more.

use super::{Drawing, Face, Line, Paint, Part, Rect, Rgb, Shape, Sign, Tip};

/// The contrast a drawn line keeps on what it stands on: WCAG's for a graphic one has to see.
const LINE: f32 = 3.;
const EDGE: f32 = 1.6;
const WORDS: f32 = 4.5;
const CORNER: f32 = 10.;

pub type Spot = (f32, f32);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ink {
    pub rgb: Rgb,
    pub alpha: f32,
}

impl From<Rgb> for Ink {
    fn from(rgb: Rgb) -> Self {
        Self { rgb, alpha: 1. }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edge {
    pub width: f32,
    pub ink: Ink,
    pub dash: Option<[f32; 2]>,
}

impl Edge {
    fn new(width: f32, ink: impl Into<Ink>) -> Self {
        Self { width, ink: ink.into(), dash: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// The first of a path only moves there.
    To(Spot),
    Round {
        by: Spot,
        to: Spot,
    },
    Bow {
        by: [Spot; 2],
        to: Spot,
    },
}

#[derive(Debug, Clone, Copy)]
pub enum Mark<'a> {
    Box {
        at: Rect,
        corner: f32,
        fill: Option<Ink>,
        edge: Option<Edge>,
    },
    Path {
        steps: &'a [Step],
        closed: bool,
        fill: Option<Ink>,
        edge: Option<Edge>,
    },
    /// One line of text in the middle of `at`, or at its left.
    Text {
        at: Rect,
        text: &'a str,
        face: Face,
        ink: Rgb,
        left: bool,
    },
}

/// The colours of what a chart stands on. One that the chart names keeps its hue; how light it is, is up to these.
#[derive(Debug, Clone, Copy)]
pub struct Inks {
    pub ground: Rgb,
    /// What a box without a colour is filled with, and how it is laid on.
    pub plain: Rgb,
    pub sheet: Ink,
    pub text: Rgb,
    pub muted: Rgb,
    pub edge: Rgb,
}

fn mix(a: Rgb, b: Rgb, by: f32) -> Rgb {
    std::array::from_fn(|n| a[n] + (b[n] - a[n]) * by)
}

/// A channel's light, out of its sRGB value.
pub fn linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// How light a colour is, by WCAG's formula.
pub fn light(c: Rgb) -> f32 {
    let c = c.map(linear);
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// The contrast of two, by WCAG's formula.
pub fn ratio(a: Rgb, b: Rgb) -> f32 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `c` taken towards black or white until it has `floor` against `on`.
fn seen(c: Rgb, on: Rgb, floor: f32) -> Rgb {
    let to = if light(on) > 0.18 { [0.; 3] } else { [1.; 3] };
    let steps = (0..=40).map(|n| mix(c, to, n as f32 / 40.));
    steps.into_iter().find(|c| ratio(*c, on) >= floor).unwrap_or(to)
}

/// The hue of a colour, neither light nor dark; none for a grey.
fn hue(c: Rgb) -> Option<Rgb> {
    let (low, high) = (c.iter().copied().fold(1f32, f32::min), c.iter().copied().fold(0f32, f32::max));
    let full = (high - low) / (1. - (high + low - 1.).abs()).max(0.001);
    (high - low > 0.04).then(|| c.map(|v| 0.5 + full.min(0.85) * ((v - low) / (high - low) - 0.5)))
}

impl Inks {
    fn line(&self) -> Rgb {
        seen(self.muted, self.ground, LINE)
    }

    fn faint(&self) -> Rgb {
        seen(self.edge, self.ground, EDGE)
    }

    /// What a shape is filled with and the colour of its edge.
    fn shade(&self, paint: &Paint) -> (Ink, Ink) {
        let (filled, edged) = (paint.fill.and_then(hue), paint.stroke.and_then(hue));
        let edge = match (edged, filled, paint.stroke) {
            (Some(c), ..) => seen(c, self.ground, LINE).into(),
            (None, Some(c), _) => Ink { rgb: seen(c, self.ground, EDGE), alpha: 0.7 },
            (None, None, Some(_)) => self.line().into(),
            (None, None, None) => self.faint().into(),
        };
        let tint = filled.or(edged).map(|c| mix(self.plain, seen(c, self.ground, LINE), 0.14).into());
        (tint.unwrap_or(self.sheet), edge)
    }

    fn words(&self, paint: &Paint, face: Face) -> Rgb {
        let fill = self.shade(paint).0;
        let on = if fill == self.sheet { self.plain } else { fill.rgb };
        match paint.text.and_then(hue) {
            Some(c) => seen(c, on, WORDS),
            None if face == Face::Label => seen(self.muted, self.ground, WORDS),
            None => seen(self.text, on, WORDS),
        }
    }
}

struct Pen<'a> {
    inks: Inks,
    put: &'a mut dyn FnMut(Mark),
}

/// Gives every mark of `part` to `put`, from the one that lies lowest.
pub fn marks(part: &Part, inks: Inks, put: &mut dyn FnMut(Mark)) {
    Pen { inks, put }.part(part)
}

impl Drawing {
    pub fn marks(&self, inks: Inks, put: &mut dyn FnMut(Mark)) {
        self.parts.iter().for_each(|p| marks(p, inks, put));
    }
}

fn straight(points: &[Spot]) -> Vec<Step> {
    points.iter().copied().map(Step::To).collect()
}

fn around((x, y): Spot, radius: f32) -> Rect {
    Rect { x: x - radius, y: y - radius, w: 2. * radius, h: 2. * radius }
}

impl Pen<'_> {
    fn rect(&mut self, at: Rect, corner: f32, fill: Option<Ink>, edge: Option<Edge>) {
        (self.put)(Mark::Box { at, corner, fill, edge });
    }

    fn shape_along(&mut self, points: &[Spot], fill: Ink, edge: Option<Edge>) {
        (self.put)(Mark::Path { steps: &straight(points), closed: true, fill: Some(fill), edge });
    }

    fn along(&mut self, steps: &[Step], edge: Edge) {
        (self.put)(Mark::Path { steps, closed: false, fill: None, edge: Some(edge) });
    }

    fn line(&mut self, points: &[Spot], width: f32, ink: Rgb) {
        self.along(&straight(points), Edge::new(width, ink));
    }

    fn shape(&mut self, r: Rect, shape: Shape, paint: &Paint) {
        let inks = self.inks;
        let (fill, ink) = inks.shade(paint);
        let (width, dash) = (if paint.heavy { 2. } else { 1. }, paint.dashed.then_some([6., 4.]));
        let edge = Some(Edge { width, ink, dash });
        let (l, t, rt, b) = (r.x, r.y, r.x + r.w, r.y + r.h);
        let mid @ (mx, my) = (r.x + r.w / 2., r.y + r.h / 2.);
        let line = Some(Ink::from(inks.line()));
        match shape {
            Shape::Start => self.rect(around(mid, 6.), 6., line, None),
            Shape::End => {
                self.rect(around(mid, 8.), 8., None, Some(Edge::new(1.25, inks.line())));
                self.rect(around(mid, 4.), 4., line, None);
            }
            Shape::Bar => self.rect(r, 2., line, None),
            Shape::Group => {
                let tint = match paint.fill.and_then(hue) {
                    Some(_) => Ink { alpha: 0.5, ..fill },
                    // A box in a box is a step darker than the one round it, however deep.
                    None => Ink { rgb: inks.text, alpha: 0.03 },
                };
                self.rect(r, 8., Some(tint), edge)
            }
            Shape::Tag => self.rect(r, 4., Some(inks.ground.into()), edge),
            Shape::Note => {
                let (fill, ink) = inks.shade(&Paint { fill: paint.fill.or(Some([0.9, 0.7, 0.2])), ..*paint });
                self.rect(r, 4., Some(fill), Some(Edge { width, ink, dash }))
            }
            Shape::Pill | Shape::Circle => self.rect(r, r.h.min(r.w) / 2., Some(fill), edge),
            Shape::Round => self.rect(r, 8., Some(fill), edge),
            Shape::Box => self.rect(r, 4., Some(fill), edge),
            Shape::Diamond => self.shape_along(&[(mx, t), (rt, my), (mx, b), (l, my)], fill, edge),
            Shape::Hexagon => {
                let cut = (r.h / 3.).min(r.w / 4.);
                let points = [(l + cut, t), (rt - cut, t), (rt, my), (rt - cut, b), (l + cut, b), (l, my)];
                self.shape_along(&points, fill, edge)
            }
            Shape::Cylinder => {
                let (up, low, lid) = (t + 6., b - 6., 6. * 1.3);
                let third = r.w * 0.14;
                let bow = |from: f32, to: f32, y: f32, by: f32| {
                    let inward = third.copysign(to - from);
                    Step::Bow { by: [(from + inward, y + by), (to - inward, y + by)], to: (to, y) }
                };
                let body =
                    [Step::To((l, up)), bow(l, rt, up, -lid), Step::To((rt, low)), bow(rt, l, low, lid)];
                (self.put)(Mark::Path { steps: &body, closed: true, fill: Some(fill), edge });
                self.along(&[Step::To((l, up)), bow(l, rt, up, lid)], Edge { width, ink, dash })
            }
        }
    }

    fn tip(&mut self, at: Spot, to: Spot, tip: Tip) {
        let back = |by: f32, aside: f32| (at.0 - to.0 * by - to.1 * aside, at.1 - to.1 * by + to.0 * aside);
        let line = self.inks.line();
        match tip {
            Tip::None => {}
            Tip::Arrow => self.shape_along(&[back(0., 0.), back(8., 4.), back(8., -4.)], line.into(), None),
            Tip::Open => self.line(&[back(8., 4.), back(0., 0.), back(8., -4.)], 1.25, line),
            Tip::Cross => {
                self.line(&[back(8., 4.), back(0., -4.)], 1.5, line);
                self.line(&[back(8., -4.), back(0., 4.)], 1.5, line);
            }
            Tip::Circle => {
                let ground = Some(self.inks.ground.into());
                self.rect(around(back(4., 0.), 4.), 4., ground, Some(Edge::new(1.25, line)))
            }
        }
    }

    fn sign(&mut self, at: Rect, sign: Sign, ink: Rgb) {
        let mid @ (x, y) = (at.x + at.w / 2., at.y + at.h / 2.);
        let p = |dx: f32, dy: f32| (x + dx, y + dy);
        let edge = Some(Edge::new(1.75, ink));
        let solid = Ink::from(ink);
        match sign {
            Sign::Breaks => {
                self.line(&[p(-4.5, -4.5), p(4.5, 4.5)], 2.25, ink);
                self.line(&[p(4.5, -4.5), p(-4.5, 4.5)], 2.25, ink)
            }
            Sign::MayBreak => {
                let corners = straight(&[p(0., -5.5), p(6., 5.), p(-6., 5.)]);
                let edge = Some(Edge::new(1.25, ink));
                (self.put)(Mark::Path { steps: &corners, closed: true, fill: None, edge });
                self.line(&[p(0., -2.), p(0., 1.5)], 1.5, ink);
                self.line(&[p(0., 2.5), p(0., 4.)], 1.5, ink)
            }
            Sign::Way => {
                self.line(&[p(-5.5, 0.), p(5., 0.)], 1.75, ink);
                self.line(&[p(1., -4.), p(5.5, 0.), p(1., 4.)], 1.75, ink)
            }
            Sign::Dot => self.rect(around(mid, 4.5), 4.5, Some(solid), edge),
            Sign::Ring => self.rect(around(mid, 5.), 5., None, edge),
            Sign::Square => self.rect(around(mid, 4.), 0., Some(solid), None),
            Sign::Triangle => self.shape_along(&[p(0., -5.), p(5., 4.), p(-5., 4.)], solid, None),
            Sign::Diamond => {
                self.shape_along(&[p(0., -5.5), p(5.5, 0.), p(0., 5.5), p(-5.5, 0.)], solid, None)
            }
            Sign::Bar => self.rect(Rect { x: x - 5.5, y: y - 2., w: 11., h: 4. }, 0., Some(solid), None),
            Sign::Plus => {
                self.line(&[p(-5., 0.), p(5., 0.)], 2.25, ink);
                self.line(&[p(0., -5.), p(0., 5.)], 2.25, ink)
            }
        }
    }

    fn part(&mut self, part: &Part) {
        let inks = self.inks;
        match part {
            Part::Shape { at, shape, paint } => self.shape(*at, *shape, paint),
            Part::Path { points, line } => {
                let (width, dash, ink) = match line {
                    Line::Solid => (1.25, None, inks.line()),
                    Line::Dotted => (1.25, Some([4., 4.]), inks.line()),
                    Line::Thick => (2.5, None, inks.line()),
                    Line::Lane => (1., None, inks.faint()),
                };
                self.along(&rounded(points), Edge { width, ink: ink.into(), dash })
            }
            Part::Tip { at, to, tip } => self.tip(*at, *to, *tip),
            Part::Sign { at, sign, paint } => self.sign(*at, *sign, inks.words(paint, Face::Node)),
            Part::Rule { from, to } => {
                let edge = Edge { dash: Some([4., 4.]), ..Edge::new(1., inks.faint()) };
                self.along(&straight(&[*from, *to]), edge)
            }
            Part::Text { at, lines, face, paint, left } => {
                let ink = inks.words(paint, *face);
                for (i, text) in lines.iter().enumerate() {
                    let at = Rect { y: at.y + i as f32 * face.line(), h: face.line(), ..*at };
                    (self.put)(Mark::Text { at, text, face: *face, ink, left: *left });
                }
            }
        }
    }
}

/// A line through `points` with its corners rounded.
fn rounded(points: &[Spot]) -> Vec<Step> {
    let long = |a: Spot, b: Spot| (a.0 - b.0).hypot(a.1 - b.1);
    let mut out = Vec::with_capacity(points.len() * 2);
    for (i, at) in points.iter().enumerate() {
        let (before, next) = (i.checked_sub(1).and_then(|n| points.get(n)), points.get(i + 1));
        let (Some(before), Some(next)) = (before, next) else {
            out.push(Step::To(*at));
            continue;
        };
        let r = CORNER
            .min(long(*before, *at) * if i == 1 { 1. } else { 0.5 })
            .min(long(*at, *next) * if i + 2 == points.len() { 1. } else { 0.5 });
        let toward = |to: Spot| {
            let all = long(*at, to).max(0.01);
            (at.0 + (to.0 - at.0) / all * r, at.1 + (to.1 - at.1) / all * r)
        };
        out.push(Step::To(toward(*before)));
        out.push(Step::Round { by: *at, to: toward(*next) });
    }
    out
}
