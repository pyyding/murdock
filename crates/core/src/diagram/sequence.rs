use super::layered::{drawn, moved};
use super::text::{Face, Measured, said, without_end};
use super::{Drawing, Line, MOST_DEEP, MOST_EDGES, MOST_NODES, Paint, Part, Read, Rect, Shape, Tip, refused};

#[derive(Debug)]
struct Who {
    id: String,
    text: String,
    person: bool,
}

#[derive(Debug)]
enum Step {
    Message { from: usize, to: usize, text: String, line: Line, tips: (Tip, Tip) },
    Note { a: usize, b: usize, side: i8, text: String },
    Busy(usize, bool),
    Open { word: String, text: String },
    Else(String),
    Close,
}

#[derive(Debug, Default)]
pub struct Sequence {
    who: Vec<Who>,
    steps: Vec<Step>,
}

const ARROWS: [(&str, Line, Tip, Tip); 10] = [
    ("<<-->>", Line::Dotted, Tip::Arrow, Tip::Arrow),
    ("<<->>", Line::Solid, Tip::Arrow, Tip::Arrow),
    ("-->>", Line::Dotted, Tip::None, Tip::Arrow),
    ("->>", Line::Solid, Tip::None, Tip::Arrow),
    ("--x", Line::Dotted, Tip::None, Tip::Cross),
    ("--)", Line::Dotted, Tip::None, Tip::Open),
    ("-->", Line::Dotted, Tip::None, Tip::None),
    ("-x", Line::Solid, Tip::None, Tip::Cross),
    ("-)", Line::Solid, Tip::None, Tip::Open),
    ("->", Line::Solid, Tip::None, Tip::None),
];

impl Sequence {
    fn who(&mut self, id: &str) -> Read<usize> {
        let id = id.trim();
        if id.is_empty() {
            return refused("an arrow has no end");
        }
        if let Some(i) = self.who.iter().position(|w| w.id == id) {
            return Ok(i);
        }
        if self.who.len() >= MOST_NODES / 5 {
            return refused("it has too many lanes");
        }
        self.who.push(Who { id: id.into(), text: said(id), person: false });
        Ok(self.who.len() - 1)
    }
}

pub fn read(body: &str) -> Read<Sequence> {
    let mut s = Sequence::default();
    let mut open: Vec<bool> = Vec::new();
    let mut number: Option<(f64, f64)> = None;
    for line in body.lines().skip(1) {
        let line = without_end(line.trim());
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        if s.steps.len() > 2 * MOST_EDGES {
            return refused(format!("it has more than {} steps", 2 * MOST_EDGES));
        }
        match word {
            "" | "title" | "title:" | "accTitle:" | "accDescr:" | "link" | "links" | "destroy"
            | "properties" => {}
            "autonumber" => {
                let mut said =
                    rest.split_whitespace().map(|n| n.parse().ok().filter(|n: &f64| n.abs() < 1e9));
                let mut next = || said.next().flatten().unwrap_or(1.);
                number = (rest != "off").then(|| (next(), next()));
            }
            "create" | "participant" | "actor" => {
                let (kind, rest) = match word {
                    "create" => rest.split_once(char::is_whitespace).unwrap_or(("", rest)),
                    _ => (word, rest),
                };
                let (id, text) = rest.split_once(" as ").unwrap_or((rest, ""));
                let id = id.split("@{").next().unwrap_or(id);
                let i = s.who(id)?;
                s.who[i].person = kind == "actor";
                if !text.is_empty() {
                    s.who[i].text = said(text);
                }
            }
            "activate" | "deactivate" => {
                let i = s.who(rest)?;
                s.steps.push(Step::Busy(i, word == "activate"));
            }
            "box" | "rect" => open.push(false),
            "loop" | "alt" | "opt" | "par" | "par_over" | "critical" | "break" => {
                if open.len() >= MOST_DEEP {
                    return refused("its frames are nested too deep");
                }
                open.push(true);
                let word = word.trim_end_matches("_over").to_string();
                s.steps.push(Step::Open { word, text: said(rest) });
            }
            "else" | "and" | "option" if open.last() == Some(&true) => s.steps.push(Step::Else(said(rest))),
            "end" => match open.pop() {
                Some(true) => s.steps.push(Step::Close),
                Some(false) => {}
                None => return refused("an “end” closes nothing"),
            },
            "Note" | "note" => {
                let Some((of, text)) = rest.split_once(':') else { return refused("a note says nothing") };
                let (side, of) = match of.trim() {
                    o if o.starts_with("left of") => (-1, &o[7..]),
                    o if o.starts_with("right of") => (1, &o[8..]),
                    o => (0, o.strip_prefix("over").unwrap_or(o)),
                };
                let (a, b) = of.split_once(',').unwrap_or((of, of));
                let (a, b) = (s.who(a)?, s.who(b)?);
                s.steps.push(Step::Note { a: a.min(b), b: a.max(b), side, text: said(text) });
            }
            _ => {
                let until = line.find(':').unwrap_or(line.len());
                let head = &line[..until];
                let found = ARROWS.iter().filter_map(|a| Some((head.find(a.0)?, a)));
                let Some((i, (arrow, way, back, tip))) =
                    found.min_by_key(|(i, a)| (*i, std::cmp::Reverse(a.0.len())))
                else {
                    let near: String = line.chars().take(40).collect();
                    return refused(format!("“{near}” could not be read"));
                };
                let to = head[i + arrow.len()..].trim();
                let busy = to.starts_with('+');
                let free = to.starts_with('-');
                let from = s.who(&head[..i])?;
                let to = s.who(to.trim_start_matches(['+', '-']))?;
                let mut text = said(line.get(until + 1..).unwrap_or_default());
                if let Some((n, step)) = number.as_mut() {
                    // Mermaid takes hundredths.
                    text = format!("{}. {text}", (*n * 100.).round() / 100.);
                    *n += *step;
                }
                s.steps.push(Step::Message { from, to, text, line: *way, tips: (*back, *tip) });
                if busy {
                    s.steps.push(Step::Busy(to, true));
                }
                if free {
                    s.steps.push(Step::Busy(from, false));
                }
            }
        }
    }
    if !open.is_empty() {
        return refused("a frame is never closed");
    }
    if s.who.is_empty() {
        return refused("it has no lanes");
    }
    Ok(s)
}

const TURN: f32 = 30.;
const BUSY: f32 = 4.;

struct Frame {
    word: String,
    text: String,
    top: f32,
    low: f32,
    high: f32,
    cuts: Vec<(f32, String)>,
}

impl Frame {
    fn holds(&mut self, low: f32, high: f32) {
        self.low = self.low.min(low);
        self.high = self.high.max(high);
    }
}

/// The middle of each lane: as near as its head, its words and its notes let it be.
fn lanes(s: &Sequence, t: &Measured) -> Vec<f32> {
    let heads: Vec<f32> = s.who.iter().map(|w| t.block(&w.text, Face::Node).w / 2. + 16.).collect();
    let mut needs: Vec<(usize, usize, f32)> = Vec::new();
    for i in 1..heads.len() {
        needs.push((i - 1, i, (heads[i - 1] + heads[i] + 20.).max(96.)));
    }
    for step in &s.steps {
        match step {
            Step::Message { from, to, text, .. } => {
                let w = t.block(text, Face::Label).w;
                match from == to {
                    true => needs.push((*from, from + 1, w + TURN + 24.)),
                    false => needs.push((*from.min(to), *from.max(to), w + 28.)),
                }
            }
            Step::Note { a, b, side, text } => {
                let w = t.block(text, Face::Note).w + 24.;
                match side {
                    0 if a == b => {
                        needs.push((*a, a + 1, w / 2. + 16.));
                        needs.push((a.saturating_sub(1), *a, w / 2. + 16.));
                    }
                    0 => needs.push((*a, *b, w - 40.)),
                    1 => needs.push((*b, b + 1, w + 28.)),
                    _ => needs.push((a.saturating_sub(1), *a, w + 28.)),
                }
            }
            _ => {}
        }
    }
    let mut x = vec![heads[0]; heads.len()];
    for i in 1..x.len() {
        for (a, b, w) in needs.iter().filter(|(a, b, _)| *b == i && a < b) {
            x[*b] = x[*b].max(x[*a] + w);
        }
    }
    x
}

pub fn draw(s: &Sequence, t: &Measured) -> Drawing {
    let x = lanes(s, t);
    let mut parts = Vec::new();
    let mut top = 0f32;
    for (i, w) in s.who.iter().enumerate() {
        let b = t.block(&w.text, Face::Node);
        let at = Rect { x: x[i] - b.w / 2. - 16., y: 0., w: b.w + 32., h: b.h + 16. };
        top = top.max(at.h);
        let shape = if w.person { Shape::Pill } else { Shape::Round };
        parts.push(Part::Shape { at, shape, paint: Paint::default() });
        let at = Rect { x: x[i] - b.w / 2., y: 8., w: b.w, h: b.h };
        parts.push(Part::Text { at, lines: b.lines, face: Face::Node, paint: Paint::default(), left: false });
    }
    let mut y = top + 14.;
    let mut frames: Vec<Frame> = Vec::new();
    let mut busy: Vec<Vec<f32>> = vec![Vec::new(); x.len()];
    let mut bars: Vec<(usize, f32, f32)> = Vec::new();
    let text_at = |at: Rect, lines: Vec<String>, left: bool, parts: &mut Vec<Part>| {
        parts.push(Part::Text { at, lines, face: Face::Label, paint: Paint::default(), left });
    };
    for step in &s.steps {
        match step {
            Step::Message { from, to, text, line, tips } => {
                let b = t.block(text, Face::Label);
                if from == to {
                    let side = x[*from] + if busy[*from].is_empty() { 0. } else { BUSY };
                    let tall = b.h.max(20.);
                    let points = vec![
                        (side, y + 4.),
                        (side + TURN, y + 4.),
                        (side + TURN, y + tall),
                        (side, y + tall),
                    ];
                    drawn(points, *line, *tips, None, &mut parts);
                    let at = Rect { x: side + TURN + 8., y: y + 2. + (tall - b.h) / 2., w: b.w, h: b.h };
                    frames.iter_mut().for_each(|f| f.holds(side - 16., at.x + at.w + 12.));
                    text_at(at, b.lines, true, &mut parts);
                    y += tall + 16.;
                    continue;
                }
                let way = if to > from { 1. } else { -1. };
                let off = |i: usize| if busy[i].is_empty() { 0. } else { BUSY };
                let (a, c) = (x[*from] + way * off(*from), x[*to] - way * off(*to));
                let mid = (a + c) / 2.;
                let at = Rect { x: mid - b.w / 2., y, w: b.w, h: b.h };
                frames.iter_mut().for_each(|f| {
                    f.holds(a.min(c).min(at.x) - 16., a.max(c).max(at.x + at.w) + 16.);
                });
                text_at(at, b.lines, false, &mut parts);
                y += b.h + 5.;
                drawn(vec![(a, y), (c, y)], *line, *tips, None, &mut parts);
                y += 15.;
            }
            Step::Note { a, b: until, side, text } => {
                let b = t.block_in(text, Face::Note, if a == until { 180. } else { x[*until] - x[*a] + 40. });
                let w = match side {
                    0 if a != until => (b.w + 24.).max(x[*until] - x[*a] + 60.),
                    _ => b.w + 24.,
                };
                let left = match side {
                    0 => (x[*a] + x[*until]) / 2. - w / 2.,
                    1 => x[*until] + 12.,
                    _ => x[*a] - 12. - w,
                };
                let at = Rect { x: left, y: y + 2., w, h: b.h + 12. };
                frames.iter_mut().for_each(|f| f.holds(at.x - 12., at.x + at.w + 12.));
                parts.push(Part::Shape { at, shape: Shape::Note, paint: Paint::default() });
                let inner = Rect { x: left + (w - b.w) / 2., y: at.y + 6., w: b.w, h: b.h };
                let paint = Paint::default();
                parts.push(Part::Text { at: inner, lines: b.lines, face: Face::Note, paint, left: false });
                y += at.h + 16.;
            }
            Step::Busy(i, true) => busy[*i].push(y - 15.),
            Step::Busy(i, false) => {
                if let Some(from) = busy[*i].pop().filter(|_| busy[*i].is_empty()) {
                    bars.push((*i, from, y - 13.));
                }
            }
            Step::Open { word, text } => {
                y += 4.;
                frames.push(Frame {
                    word: word.clone(),
                    text: text.clone(),
                    top: y,
                    low: f32::MAX,
                    high: f32::MIN,
                    cuts: Vec::new(),
                });
                y += 34.;
            }
            Step::Else(text) => {
                if let Some(f) = frames.last_mut() {
                    f.cuts.push((y, text.clone()));
                }
                y += if text.is_empty() { 12. } else { 32. };
            }
            Step::Close => {
                let Some(mut f) = frames.pop() else { continue };
                if f.low > f.high {
                    (f.low, f.high) = (x[0] - 16., x[0] + 80.);
                }
                let tag = t.block(&f.word, Face::Title);
                let says = t.block_in(&f.text, Face::Label, 260.);
                f.high = f.high.max(f.low + tag.w + says.w + 44.);
                let at = Rect { x: f.low, y: f.top, w: f.high - f.low, h: y - f.top };
                parts.push(Part::Shape { at, shape: Shape::Group, paint: Paint::default() });
                let at = Rect { x: f.low, y: f.top, w: tag.w + 20., h: 24. };
                parts.push(Part::Shape { at, shape: Shape::Tag, paint: Paint::default() });
                let at = Rect { x: f.low + 10., y: f.top + 3., w: tag.w, h: tag.h };
                let paint = Paint::default();
                parts.push(Part::Text { at, lines: tag.lines, face: Face::Title, paint, left: true });
                text_at(
                    Rect { x: f.low + tag.w + 30., y: f.top + 3., w: says.w, h: says.h },
                    says.lines,
                    true,
                    &mut parts,
                );
                for (cut, text) in &f.cuts {
                    parts.push(Part::Rule { from: (f.low, *cut), to: (f.high, *cut) });
                    let b = t.block_in(text, Face::Label, 260.);
                    let at = Rect { x: f.low + 10., y: cut + 6., w: b.w, h: b.h };
                    text_at(at, b.lines, true, &mut parts);
                }
                if let Some(over) = frames.last_mut() {
                    over.holds(f.low - 10., f.high + 10.);
                }
                y += 14.;
            }
        }
    }
    for (i, open) in busy.iter().enumerate() {
        bars.extend(open.first().map(|from| (i, *from, y)));
    }
    for (i, from, to) in bars {
        let at = Rect { x: x[i] - BUSY, y: from, w: 2. * BUSY, h: (to - from).max(8.) };
        parts.push(Part::Shape { at, shape: Shape::Bar, paint: Paint::default() });
    }
    for (i, x) in x.iter().enumerate() {
        let b = t.block(&s.who[i].text, Face::Node);
        // It stops for what is written across it.
        let mut over: Vec<(f32, f32)> = parts
            .iter()
            .filter_map(|p| match p {
                Part::Text { at, .. } if at.x - 3. < *x && *x < at.x + at.w + 3. => Some((at.y, at.y + at.h)),
                _ => None,
            })
            .collect();
        over.sort_by(|a, b| a.0.total_cmp(&b.0));
        over.push((y, y));
        let mut from = b.h + 16.;
        for (stop, on) in over {
            if stop - from > 2. {
                parts.push(Part::Path { points: vec![(*x, from), (*x, stop)], line: Line::Lane });
            }
            from = from.max(on);
        }
    }
    fitted(parts, y)
}

fn fitted(mut parts: Vec<Part>, h: f32) -> Drawing {
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    for p in &parts {
        match p {
            Part::Shape { at, .. } | Part::Text { at, .. } => {
                (low, high) = (low.min(at.x), high.max(at.x + at.w));
            }
            Part::Path { points, .. } => {
                for p in points {
                    (low, high) = (low.min(p.0), high.max(p.0));
                }
            }
            _ => {}
        }
    }
    parts = parts.into_iter().map(|p| moved(p, -low, 0.)).collect();
    parts.sort_by_key(|p| match p {
        Part::Shape { shape: Shape::Group, at, .. } => (0, -(at.w * at.h) as i64),
        Part::Path { line: Line::Lane, .. } => (1, 0),
        Part::Rule { .. } => (2, 0),
        Part::Shape { shape: Shape::Bar, .. } => (3, 0),
        Part::Path { .. } => (4, 0),
        Part::Shape { .. } => (5, 0),
        Part::Tip { .. } => (6, 0),
        Part::Text { .. } | Part::Sign { .. } => (7, 0),
    });
    Drawing { w: high - low, h, parts }
}
