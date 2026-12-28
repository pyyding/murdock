//! Boxes and arrows, a box's inside first: an arrow that crosses its edge is cut there, and the box outside takes
//! it on from the same place.

use super::rows::{self, At, Item, Link, straight};
use super::text::{Block, Face, Measured};
use super::{Drawing, Graph, Node, Paint, Part, Rect, Shape, Sign, Tip};
use std::collections::HashMap;

const PAD: f32 = 16.;
const HEADER: f32 = 36.;
/// Between two pieces that no arrow joins.
const APART: f32 = 28.;
const LOOP: f32 = 20.;
const LABEL_PAD: f32 = 4.;

#[derive(Debug, Clone, Copy)]
struct Piece {
    edge: usize,
    /// The box inside that the arrow meets, however deep.
    end: usize,
    leaves: bool,
    at: At,
}

#[derive(Default)]
struct Laid {
    w: f32,
    h: f32,
    parts: Vec<Part>,
    /// Where each piece crosses the edge.
    ports: Vec<f32>,
}

struct Ctx<'a> {
    g: &'a Graph,
    text: &'a Measured<'a>,
    inside: HashMap<(Option<usize>, usize), Vec<usize>>,
    edges: HashMap<(Option<usize>, usize), Vec<usize>>,
    /// Arrows between a box and what is in it.
    own: HashMap<usize, Vec<Piece>>,
    blocks: Vec<Block>,
    region: Vec<usize>,
}

pub fn draw(g: &Graph, across: bool, room: f32, text: &Measured) -> Drawing {
    let up = |v: usize| std::iter::successors(Some(v), |v| g.nodes[*v].parent);
    let mut region: Vec<usize> = g.nodes.iter().map(|n| n.region).collect();
    let mut level = Vec::new();
    let mut own: HashMap<usize, Vec<Piece>> = HashMap::new();
    for (i, e) in g.edges.iter().enumerate() {
        if e.from != e.to && up(e.to).any(|v| v == e.from) {
            own.entry(e.from).or_default().push(Piece { edge: i, end: e.to, leaves: false, at: At::First });
            continue;
        }
        if e.from != e.to && up(e.from).any(|v| v == e.to) {
            own.entry(e.to).or_default().push(Piece { edge: i, end: e.from, leaves: true, at: At::Last });
            continue;
        }
        let over = up(e.from).skip(1).find(|v| up(e.to).skip(1).any(|u| u == *v));
        let below = |v: usize| up(v).find(|u| g.nodes[*u].parent == over).unwrap_or(v);
        let (a, b) = (below(e.from), below(e.to));
        // An arrow from one region to another: the two are drawn as one.
        if region[a] != region[b] {
            let of = |v: &usize| g.nodes[*v].parent == over;
            (0..g.nodes.len()).filter(of).for_each(|v| region[v] = 0);
        }
        level.push((i, over, a));
    }
    let mut edges: HashMap<_, Vec<usize>> = HashMap::new();
    for (i, over, a) in level {
        edges.entry((over, region[a])).or_default().push(i);
    }
    let mut inside: HashMap<_, Vec<usize>> = HashMap::new();
    for (v, n) in g.nodes.iter().enumerate() {
        inside.entry((n.parent, region[v])).or_default().push(v);
    }
    let face = |s: Shape| if s == Shape::Group { Face::Title } else { Face::Node };
    let signed = |n: &Node| {
        let mut block = text.block(&n.text, face(n.shape));
        block.w += n.paint.signs_w();
        block
    };
    let blocks = g.nodes.iter().map(signed).collect();
    let ctx = Ctx { g, text, inside, edges, own, blocks, region };
    let mut laid = ctx.level((None, 0), &[], across, g.upwards, room);
    laid.parts.sort_by_key(|p| match p {
        Part::Shape { shape: Shape::Group, .. } => 0,
        Part::Rule { .. } => 1,
        Part::Path { .. } => 2,
        Part::Shape { .. } => 3,
        Part::Tip { .. } => 4,
        Part::Text { .. } | Part::Sign { .. } => 5,
    });
    Drawing { w: laid.w, h: laid.h, parts: laid.parts }
}

fn turn(p: (f32, f32), across: bool) -> (f32, f32) {
    if across { (p.1, p.0) } else { p }
}

pub fn moved(part: Part, dx: f32, dy: f32) -> Part {
    let rect = |r: Rect| Rect { x: r.x + dx, y: r.y + dy, ..r };
    let point = |p: (f32, f32)| (p.0 + dx, p.1 + dy);
    match part {
        Part::Shape { at, shape, paint } => Part::Shape { at: rect(at), shape, paint },
        Part::Path { points, line } => Part::Path { points: points.into_iter().map(point).collect(), line },
        Part::Tip { at, to, tip } => Part::Tip { at: point(at), to, tip },
        Part::Text { at, lines, face, paint, left } => Part::Text { at: rect(at), lines, face, paint, left },
        Part::Sign { at, sign, paint } => Part::Sign { at: rect(at), sign, paint },
        Part::Rule { from, to } => Part::Rule { from: point(from), to: point(to) },
    }
}

/// How far inside its box's edge a shape's outline is, `off` from the middle of that side.
fn inset(shape: Shape, side: f32, deep: f32, off: f32) -> f32 {
    let off = off.abs();
    let round = |r: f32, off: f32| r - (r * r - off.min(r) * off.min(r)).sqrt();
    match shape {
        Shape::Diamond => deep / 2. * (off / (side / 2.)).min(1.),
        Shape::Circle | Shape::Start | Shape::End => round(side / 2., off),
        Shape::Pill if side > deep => round(deep / 2., off - (side - deep) / 2.).max(0.),
        Shape::Pill => round(side / 2., off),
        _ => 0.,
    }
}

impl Ctx<'_> {
    fn size(&self, v: usize, across: bool) -> (f32, f32) {
        let b = &self.blocks[v];
        match self.g.nodes[v].shape {
            Shape::Start => (14., 14.),
            Shape::End => (18., 18.),
            Shape::Bar => turn((72., 5.), across),
            Shape::Diamond if b.lines.is_empty() => (28., 28.),
            Shape::Diamond => ((b.w * 1.5).max(b.w + 48.), b.h * 2.6 + 12.),
            Shape::Circle => {
                let d = (b.w * b.w + b.h * b.h).sqrt() + 16.;
                (d, d)
            }
            Shape::Hexagon | Shape::Pill => (b.w + 44., b.h + 18.),
            Shape::Cylinder => ((b.w + 32.).max(64.), b.h + 34.),
            Shape::Note => (b.w + 24., b.h + 14.),
            _ => ((b.w + 30.).max(56.), b.h + 18.),
        }
    }

    /// The box of this level that `v` is, or is in.
    fn here(&self, v: usize, over: Option<usize>) -> usize {
        let mut up = std::iter::successors(Some(v), |v| self.g.nodes[*v].parent);
        up.find(|u| self.g.nodes[*u].parent == over).unwrap_or(v)
    }

    // recursion: MOST_DEEP boxes in boxes; cycle: Ctx::level, Ctx::piece, Ctx::group; deep test: boxes_in_boxes_to_the_most_allowed
    fn level(
        &self,
        of: (Option<usize>, usize),
        pieces: &[Piece],
        across: bool,
        upwards: bool,
        room: f32,
    ) -> Laid {
        let members = self.inside.get(&of).map(Vec::as_slice).unwrap_or_default();
        let edges = self.edges.get(&of).map(Vec::as_slice).unwrap_or_default();
        let count = members.len() + pieces.len();
        let index: HashMap<usize, usize> = members.iter().enumerate().map(|(i, v)| (*v, i)).collect();
        let mut links = Vec::new();
        for e in edges {
            let edge = &self.g.edges[*e];
            let (a, b) = (index.get(&self.here(edge.from, of.0)), index.get(&self.here(edge.to, of.0)));
            if let (Some(a), Some(b)) = (a, b) {
                links.push((*e, *a, *b));
            }
        }
        for (i, p) in pieces.iter().enumerate() {
            let Some(end) = index.get(&self.here(p.end, of.0)) else { continue };
            let out = members.len() + i;
            links.push(if p.leaves { (p.edge, *end, out) } else { (p.edge, out, *end) });
        }
        let mut root: Vec<usize> = (0..count).collect();
        for (_, a, b) in &links {
            let (a, b) = (root[*a], root[*b]);
            root.iter_mut().filter(|r| **r == b.max(a)).for_each(|r| *r = a.min(b));
        }
        let mut laid = Vec::new();
        let mut ports = vec![0.; pieces.len()];
        for first in (0..count).filter(|i| root[*i] == *i) {
            let own: Vec<usize> = (0..count).filter(|i| root[*i] == first).collect();
            laid.push(self.piece(of.0, members, pieces, &own, &links, across, upwards, room));
        }
        if pieces.is_empty() {
            return shelved(laid, room);
        }
        // Side by side, so that every way out has a free way to the edge.
        let deep = laid.iter().map(|l| turn((l.0.w, l.0.h), across).1).fold(0., f32::max);
        let mut out = Laid::default();
        let mut at = 0.;
        for (l, exits) in laid {
            let (wide, tall) = turn((l.w, l.h), across);
            let (dx, dy) = turn((at, 0.), across);
            out.parts.extend(l.parts.into_iter().map(|p| moved(p, dx, dy)));
            for (i, port) in exits.into_iter().zip(l.ports) {
                ports[i] = at + port;
                if pieces[i].at == At::Last && tall < deep {
                    let ends = [(ports[i], tall), (ports[i], deep)];
                    let line = self.g.edges[pieces[i].edge].line;
                    out.parts.push(Part::Path { points: ends.map(|p| turn(p, across)).to_vec(), line });
                }
            }
            at += wide + APART;
        }
        (out.w, out.h) = turn((at - APART, deep), across);
        out.ports = ports;
        out
    }

    /// One connected piece of a level, and which of the level's pieces cross its edge.
    #[allow(clippy::too_many_arguments)]
    fn piece(
        &self,
        over: Option<usize>,
        members: &[usize],
        pieces: &[Piece],
        own: &[usize],
        links: &[(usize, usize, usize)],
        across: bool,
        upwards: bool,
        room: f32,
    ) -> (Laid, Vec<usize>) {
        let index: HashMap<usize, usize> = own.iter().enumerate().map(|(i, v)| (*v, i)).collect();
        let mut items: Vec<Item> = own
            .iter()
            .map(|i| match members.get(*i) {
                Some(_) => Item { w: 0., side: 0., h: 0., at: At::Anywhere },
                None => Item { w: 2., side: 2., h: 0., at: pieces[*i - members.len()].at },
            })
            .collect();
        let mut here: Vec<(usize, Link)> = Vec::new();
        let mut loops: HashMap<usize, Vec<usize>> = HashMap::new();
        for (e, a, b) in links.iter().filter(|(_, a, _)| index.contains_key(a)) {
            if a == b {
                loops.entry(index[a]).or_default().push(*e);
                continue;
            }
            let block = self.text.block(&self.g.edges[*e].text, Face::Label);
            // An arrow that is cut says its words outside, where it starts or ends.
            let said = !block.lines.is_empty() && *a < members.len() && *b < members.len()
                || !block.lines.is_empty() && self.own_piece(over, *e);
            let label = said.then(|| turn((block.w + 2. * LABEL_PAD, block.h + 2.), across));
            here.push((*e, Link { from: index[a], to: index[b], label, ports: (None, None) }));
        }
        let bare: Vec<Link> = here.iter().map(|(_, l)| l.clone()).collect();
        let rank = rows::rank(&items, &bare, upwards, self.text.steps);

        let mut insides: HashMap<usize, Laid> = HashMap::new();
        for (i, v) in own.iter().enumerate().filter_map(|(i, o)| Some((i, *members.get(*o)?))) {
            if self.g.nodes[v].shape != Shape::Group {
                let (w, h) = turn(self.size(v, across), across);
                let looped = loops.get(&i).into_iter().flatten().map(|e| {
                    let b = self.text.block(&self.g.edges[*e].text, Face::Label);
                    let (wide, tall) = turn((b.w, b.h), across);
                    (LOOP + wide + 8., tall)
                });
                let (aside, tall) =
                    looped.fold((0f32, 0f32), |(w, t), (wide, tall)| (w.max(wide), t.max(tall)));
                (items[i].w, items[i].side, items[i].h) = (w + 2. * aside, w, h.max(tall));
                continue;
            }
            let mut crossing = Vec::new();
            let mut whose = Vec::new();
            for (n, (e, l)) in here.iter().enumerate() {
                let edge = &self.g.edges[*e];
                for (end, other, leaves) in [(l.from, l.to, true), (l.to, l.from, false)] {
                    let node = if leaves { edge.from } else { edge.to };
                    if end == i && node != v {
                        let at = if rank[i] < rank[other] { At::Last } else { At::First };
                        crossing.push(Piece { edge: *e, end: node, leaves, at });
                        whose.push((n, leaves));
                    }
                }
            }
            let laid = self.group(v, &crossing, across, upwards, room);
            let (w, h) = turn((laid.w, laid.h), across);
            (items[i].w, items[i].side, items[i].h) = (w, w, h);
            for ((n, leaves), port) in whose.into_iter().zip(&laid.ports) {
                let ports = &mut here[n].1.ports;
                let off = Some(port - w / 2.);
                if leaves { ports.0 = off } else { ports.1 = off }
            }
            insides.insert(i, laid);
        }

        let linked: Vec<Link> = here.iter().map(|(_, l)| l.clone()).collect();
        let placed = rows::place(&items, &linked, &rank, self.text.steps);
        let mut out = Laid::default();
        (out.w, out.h) = turn((placed.w, placed.h), across);
        for (i, o) in own.iter().enumerate() {
            let Some(v) = members.get(*o) else { continue };
            let (x, y) = turn(placed.items[i], across);
            match insides.remove(&i) {
                Some(laid) => {
                    let (dx, dy) = (x - laid.w / 2., y - laid.h / 2.);
                    out.parts.extend(laid.parts.into_iter().map(|p| moved(p, dx, dy)));
                }
                None => {
                    self.node(*v, (x, y), across, &mut out.parts);
                    let half = turn(self.size(*v, across), across).0 / 2.;
                    for e in loops.get(&i).into_iter().flatten() {
                        self.looped(*e, placed.items[i], half, across, &mut out.parts);
                    }
                }
            }
        }
        for (n, (e, l)) in here.iter().enumerate() {
            let edge = &self.g.edges[*e];
            if edge.hidden {
                continue;
            }
            let block = self.text.block(&edge.text, Face::Label);
            let mut points: Vec<_> = placed.paths[n].iter().map(|p| turn(*p, across)).collect();
            let mut tips = (Tip::None, Tip::None);
            if members.get(own[l.from]) == Some(&edge.from) {
                self.meet(edge.from, placed.items[l.from], across, &mut points, true);
                tips.0 = edge.tips.0;
            }
            if members.get(own[l.to]) == Some(&edge.to) {
                self.meet(edge.to, placed.items[l.to], across, &mut points, false);
                tips.1 = edge.tips.1;
            }
            let gap = placed.labels[n].map(|at| {
                let (x, y) = turn(at, across);
                Rect { x: x - block.w / 2., y: y - block.h / 2., w: block.w, h: block.h }
            });
            drawn(points, edge.line, tips, gap, &mut out.parts);
            if let Some(at) = gap {
                let paint = Default::default();
                out.parts.push(Part::Text { at, lines: block.lines, face: Face::Label, paint, left: false });
            }
        }
        let exits: Vec<usize> = own.iter().filter_map(|o| o.checked_sub(members.len())).collect();
        out.ports = (0..own.len()).filter(|i| own[*i] >= members.len()).map(|i| placed.items[i].0).collect();
        (out, exits)
    }

    fn own_piece(&self, over: Option<usize>, e: usize) -> bool {
        over.and_then(|v| self.own.get(&v)).is_some_and(|all| all.iter().any(|p| p.edge == e))
    }

    /// Moves an end of a line from its box's edge to the outline of the shape in it.
    fn meet(&self, v: usize, at: (f32, f32), across: bool, points: &mut [(f32, f32)], first: bool) {
        let shape = self.g.nodes[v].shape;
        let (side, deep) = turn(self.size(v, across), across);
        let Some(p) = (if first { points.first_mut() } else { points.last_mut() }) else { return };
        let (x, y) = turn(*p, across);
        if shape != Shape::Group {
            let by = (y - at.1).abs() - deep / 2. + inset(shape, side, deep, x - at.0);
            *p = turn((x, if y > at.1 { y - by } else { y + by }), across);
        }
    }

    fn node(&self, v: usize, (x, y): (f32, f32), across: bool, parts: &mut Vec<Part>) {
        let node = &self.g.nodes[v];
        let (w, h) = self.size(v, across);
        let at = Rect { x: x - w / 2., y: y - h / 2., w, h };
        parts.push(Part::Shape { at, shape: node.shape, paint: node.paint });
        let b = &self.blocks[v];
        if !b.lines.is_empty() {
            let drop = if node.shape == Shape::Cylinder { 5. } else { 0. };
            let at = Rect { x: x - b.w / 2., y: y - b.h / 2. + drop, w: b.w, h: b.h };
            let left = node.shape == Shape::Note;
            written(at, b.lines.clone(), Face::Node, node.paint, left, parts);
        }
    }

    fn looped(&self, e: usize, (x, y): (f32, f32), half: f32, across: bool, parts: &mut Vec<Part>) {
        let edge = &self.g.edges[e];
        let (near, far) = (x + half, x + half + LOOP);
        let points = [(near, y - 8.), (far, y - 8.), (far, y + 8.), (near, y + 8.)];
        drawn(points.map(|p| turn(p, across)).to_vec(), edge.line, edge.tips, None, parts);
        let b = self.text.block(&edge.text, Face::Label);
        if !b.lines.is_empty() {
            let (_, tall) = turn((b.w, b.h), across);
            let (x, y) = turn((far + 6., y - tall / 2.), across);
            let at = Rect { x, y, w: b.w, h: b.h };
            let paint = Default::default();
            parts.push(Part::Text { at, lines: b.lines, face: Face::Label, paint, left: !across });
        }
    }

    fn group(&self, v: usize, pieces: &[Piece], across: bool, upwards: bool, room: f32) -> Laid {
        let own = self.own.get(&v).map(Vec::as_slice).unwrap_or_default();
        let all: Vec<Piece> = pieces.iter().chain(own).copied().collect();
        // Arrows across its edge go on as they came; only a box of its own flows its own way.
        let (across, upwards) =
            if all.is_empty() { (self.g.nodes[v].across, false) } else { (across, upwards) };
        let room = room - 2. * PAD;
        let title = &self.blocks[v];
        let header = if title.lines.is_empty() { PAD } else { HEADER + title.h - Face::Title.line() };
        let regions = 1 + self
            .region
            .iter()
            .enumerate()
            .filter(|(u, _)| self.g.nodes[*u].parent == Some(v))
            .map(|(_, r)| *r)
            .max()
            .unwrap_or(0);
        let mut laid = Vec::new();
        let mut boxed = true;
        for r in 0..regions {
            let members = self.inside.get(&(Some(v), r)).map(Vec::as_slice).unwrap_or_default();
            if members.is_empty() {
                continue;
            }
            boxed &= members.len() == 1 && self.g.nodes[members[0]].shape == Shape::Group;
            let mine: Vec<usize> =
                (0..all.len()).filter(|i| self.region[self.here(all[*i].end, Some(v))] == r).collect();
            let of: Vec<Piece> = mine.iter().map(|i| all[*i]).collect();
            laid.push((self.level((Some(v), r), &of, across, upwards, room), mine));
        }
        let gap = if boxed { PAD } else { 2. * PAD };
        let wide = laid.iter().map(|(l, _)| l.w + gap).sum::<f32>() - gap;
        let beside = if all.is_empty() { wide <= room } else { !across };
        let (most_w, most_h) = laid.iter().fold((0f32, 0f32), |(w, h), (l, _)| (w.max(l.w), h.max(l.h)));
        let mut out = Laid { ports: vec![0.; all.len()], ..Laid::default() };
        let mut at = 0.;
        let count = laid.len();
        for (n, (l, mine)) in laid.into_iter().enumerate() {
            let (dx, dy) = match beside {
                true => (PAD + at, header),
                false => (PAD + (most_w - l.w) / 2., header + at),
            };
            out.parts.extend(l.parts.into_iter().map(|p| moved(p, dx, dy)));
            for (i, port) in mine.into_iter().zip(l.ports) {
                out.ports[i] = port + if across { dy } else { dx };
            }
            at += gap + if beside { l.w } else { l.h };
            if !boxed && n + 1 < count {
                let (a, b) = match beside {
                    true => ((PAD + at - gap / 2., header), (PAD + at - gap / 2., header + most_h)),
                    false => ((PAD, header + at - gap / 2.), (PAD + most_w, header + at - gap / 2.)),
                };
                out.parts.push(Part::Rule { from: a, to: b });
            }
        }
        at -= gap;
        let (w, h) = if beside { (at, most_h) } else { (most_w, at) };
        let spare = (title.w - w).max(0.);
        if spare > 0. {
            out.parts = out.parts.into_iter().map(|p| moved(p, spare / 2., 0.)).collect();
            if !across {
                out.ports.iter_mut().for_each(|p| *p += spare / 2.);
            }
        }
        (out.w, out.h) = (w + spare + 2. * PAD, h + header + PAD);
        let mut title_x = PAD;
        let blocked = |x: f32, ports: &[f32]| {
            !across
                && all
                    .iter()
                    .zip(ports)
                    .any(|(p, at)| p.at == At::First && *at > x - 8. && *at < x + title.w + 8.)
        };
        if blocked(title_x, &out.ports) && !blocked(out.w - PAD - title.w, &out.ports) {
            title_x = out.w - PAD - title.w;
        }
        let said = Rect { x: title_x, y: 9., w: title.w, h: title.h };
        for (p, at) in all.iter().zip(&out.ports) {
            let (deep, start) = if across { (out.w, PAD) } else { (out.h, header) };
            let ends = match p.at {
                At::First => [(*at, 0.), (*at, start)],
                _ => [(*at, deep - PAD), (*at, deep)],
            };
            let line = self.g.edges[p.edge].line;
            let over = (p.at == At::First && blocked(title_x, &[*at])).then_some(said);
            drawn(ends.map(|p| turn(p, across)).to_vec(), line, (Tip::None, Tip::None), over, &mut out.parts);
        }
        if !title.lines.is_empty() {
            let (lines, paint) = (title.lines.clone(), self.g.nodes[v].paint);
            written(said, lines, Face::Title, paint, true, &mut out.parts);
        }
        let at = Rect { x: 0., y: 0., w: out.w, h: out.h };
        out.parts.insert(0, Part::Shape { at, shape: Shape::Group, paint: self.g.nodes[v].paint });
        out.ports.truncate(pieces.len());
        out
    }
}

/// Text in `at` after the signs of its paint.
fn written(at: Rect, lines: Vec<String>, face: Face, paint: Paint, left: bool, parts: &mut Vec<Part>) {
    let y = at.y + (at.h - Sign::SIZE) / 2.;
    for (i, sign) in paint.signs.iter().flatten().enumerate() {
        let at = Rect { x: at.x + i as f32 * Sign::STEP, y, w: Sign::SIZE, h: Sign::SIZE };
        parts.push(Part::Sign { at, sign: *sign, paint });
    }
    let aside = paint.signs_w();
    let at = Rect { x: at.x + aside, w: at.w - aside, ..at };
    parts.push(Part::Text { at, lines, face, paint, left });
}

/// A line with its points at its ends, and a gap where its words stand.
pub fn drawn(
    points: Vec<(f32, f32)>,
    line: super::Line,
    tips: (Tip, Tip),
    gap: Option<Rect>,
    parts: &mut Vec<Part>,
) {
    let mut points = straight(points);
    if points.len() < 2 {
        return;
    }
    for (tip, first) in [(tips.0, true), (tips.1, false)] {
        if tip == Tip::None {
            continue;
        }
        let n = points.len();
        let (end, from) = if first { (0, 1) } else { (n - 1, n - 2) };
        let (a, b) = (points[end], points[from]);
        let long = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt().max(0.1);
        let to = ((a.0 - b.0) / long, (a.1 - b.1) / long);
        let back = match tip {
            Tip::Arrow => 6f32,
            Tip::Circle => 8.,
            _ => 0.5,
        }
        .min(long);
        points[end] = (a.0 - to.0 * back, a.1 - to.1 * back);
        parts.push(Part::Tip { at: a, to, tip });
    }
    let Some(gap) = gap else {
        parts.push(Part::Path { points, line });
        return;
    };
    let room = Rect { x: gap.x - 3., y: gap.y - 1., w: gap.w + 6., h: gap.h + 2. };
    let mid = (room.x + room.w / 2., room.y + room.h / 2.);
    let through = points.windows(2).position(|s| {
        let (a, b) = (s[0], s[1]);
        let on = |p: f32, q: f32, m: f32| p.min(q) <= m && m <= p.max(q);
        match (a.0 - b.0).abs() < (a.1 - b.1).abs() {
            true => on(a.1, b.1, mid.1) && a.0 > room.x && a.0 < room.x + room.w,
            false => on(a.0, b.0, mid.0) && a.1 > room.y && a.1 < room.y + room.h,
        }
    });
    let Some(i) = through else {
        parts.push(Part::Path { points, line });
        return;
    };
    let (a, b) = (points[i], points[i + 1]);
    let (enter, leave) = match (a.0 - b.0).abs() < (a.1 - b.1).abs() {
        true if a.1 < b.1 => ((a.0, room.y), (b.0, room.y + room.h)),
        true => ((a.0, room.y + room.h), (b.0, room.y)),
        false if a.0 < b.0 => ((room.x, a.1), (room.x + room.w, b.1)),
        false => ((room.x + room.w, a.1), (room.x, b.1)),
    };
    let ahead =
        |from: (f32, f32), to: (f32, f32)| (to.0 - from.0) * (b.0 - a.0) + (to.1 - from.1) * (b.1 - a.1) > 0.;
    let mut before = points[..=i].to_vec();
    if ahead(a, enter) {
        before.push(enter);
    }
    let mut after = points[i + 1..].to_vec();
    if ahead(leave, b) {
        after.insert(0, leave);
    }
    for points in [before, after] {
        if points.len() > 1 {
            parts.push(Part::Path { points, line });
        }
    }
}

/// Pieces that nothing joins, in lines like words.
fn shelved(laid: Vec<(Laid, Vec<usize>)>, room: f32) -> Laid {
    let mut shelves: Vec<(f32, f32, Vec<Laid>)> = Vec::new();
    for (l, _) in laid {
        match shelves.last_mut() {
            Some((w, h, all)) if *w + APART + l.w <= room => {
                *w += APART + l.w;
                *h = h.max(l.h);
                all.push(l);
            }
            _ => shelves.push((l.w, l.h, vec![l])),
        }
    }
    let mut out = Laid { w: shelves.iter().map(|s| s.0).fold(0., f32::max), ..Laid::default() };
    let mut y = 0.;
    for (w, h, all) in shelves {
        let mut x = (out.w - w) / 2.;
        for l in all {
            let wide = l.w;
            out.parts.extend(l.parts.into_iter().map(|p| moved(p, x, y)));
            x += wide + APART;
        }
        y += h + APART;
    }
    out.h = (y - APART).max(0.);
    out
}
