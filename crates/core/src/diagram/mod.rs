//! A Mermaid chart in a description, read and laid out as plain geometry. The text is somebody else's: a link, a
//! click or a script in it is never kept, and what is too big is refused before any work is done on it.

mod flow;
pub mod kept;
mod layered;
pub mod paint;
pub mod picture;
mod rows;
mod sequence;
mod simplex;
mod state;
mod text;

use std::cell::Cell;
use std::collections::HashMap;
use text::Measured;
pub use text::{Face, Measure};

pub const MOST_TEXT: usize = 50_000;
const MOST_NODES: usize = 250;
const MOST_EDGES: usize = 500;
const MOST_DEEP: usize = 8;

/// What laying one chart out may cost, at all the widths it is tried for: a few times what a hundred boxes with two
/// arrows each take.
const MOST_STEPS: usize = 200_000_000;

/// The work left for a chart. It counts, and never asks a clock, so a chart is drawn everywhere or nowhere.
struct Steps(Cell<usize>);

impl Steps {
    /// Takes `n` steps. False when none are left: whatever is being worked out is thrown away then.
    fn take(&self, n: usize) -> bool {
        self.0.set(self.0.get().saturating_sub(n));
        self.0.get() > 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shape {
    #[default]
    Box,
    Round,
    Pill,
    Diamond,
    Circle,
    Hexagon,
    Cylinder,
    Start,
    End,
    Bar,
    Note,
    Group,
    /// The place of a frame's word in a sequence chart.
    Tag,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Line {
    #[default]
    Solid,
    Dotted,
    Thick,
    /// The faint line down from a lane's head in a sequence chart.
    Lane,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tip {
    #[default]
    None,
    Arrow,
    Open,
    Cross,
    Circle,
}

/// A colour the chart names, as red, green and blue from 0 to 1.
pub type Rgb = [f32; 3];

/// What a colour means, said once more by its shape: no reader has to tell two colours apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    Breaks,
    MayBreak,
    Way,
    Dot,
    Square,
    Triangle,
    Diamond,
    Ring,
    Bar,
    Plus,
}

impl Sign {
    pub const SIZE: f32 = 12.;
    const STEP: f32 = Self::SIZE + 6.;
    const KINDS: [Sign; 7] =
        [Sign::Dot, Sign::Square, Sign::Triangle, Sign::Diamond, Sign::Ring, Sign::Bar, Sign::Plus];
}

/// What a class or a style asks of a node. The app picks the shades, so that they read on its own ground.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Paint {
    pub fill: Option<Rgb>,
    pub stroke: Option<Rgb>,
    pub text: Option<Rgb>,
    pub heavy: bool,
    pub dashed: bool,
    signs: [Option<Sign>; 3],
}

impl Paint {
    fn signed(mut self, sign: Sign) -> Self {
        if !self.signs.contains(&Some(sign))
            && let Some(free) = self.signs.iter_mut().find(|s| s.is_none())
        {
            *free = Some(sign);
        }
        self
    }

    /// Names a colour that is no grey.
    fn coloured(&self) -> bool {
        let hue =
            |c: &Rgb| c.iter().fold(0f32, |a, b| a.max(*b)) - c.iter().fold(1f32, |a, b| a.min(*b)) > 0.04;
        self.fill.iter().chain(&self.stroke).any(hue)
    }

    fn signs_w(&self) -> f32 {
        self.signs.iter().flatten().count() as f32 * Sign::STEP
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Shape {
        at: Rect,
        shape: Shape,
        paint: Paint,
    },
    Path {
        points: Vec<(f32, f32)>,
        line: Line,
    },
    Tip {
        at: (f32, f32),
        /// Which way it points, as a step of one along x or y.
        to: (f32, f32),
        tip: Tip,
    },
    /// Lines of text set round the middle of `at`, or from its left edge.
    Text {
        at: Rect,
        lines: Vec<String>,
        face: Face,
        paint: Paint,
        left: bool,
    },
    /// Beside the text of what it marks, in that text's colour.
    Sign {
        at: Rect,
        sign: Sign,
        paint: Paint,
    },
    Rule {
        from: (f32, f32),
        to: (f32, f32),
    },
}

impl Part {
    /// The box it is drawn in, with room for its lines and points.
    pub fn reach(&self) -> Rect {
        let round = |points: &[(f32, f32)], by: f32| {
            let x = points.iter().fold((f32::MAX, f32::MIN), |m, p| (m.0.min(p.0), m.1.max(p.0)));
            let y = points.iter().fold((f32::MAX, f32::MIN), |m, p| (m.0.min(p.1), m.1.max(p.1)));
            Rect { x: x.0 - by, y: y.0 - by, w: x.1 - x.0 + 2. * by, h: y.1 - y.0 + 2. * by }
        };
        match self {
            Part::Shape { at, .. } | Part::Text { at, .. } | Part::Sign { at, .. } => {
                round(&[(at.x, at.y), (at.x + at.w, at.y + at.h)], 2.)
            }
            Part::Path { points, .. } => round(points, 2.),
            Part::Tip { at, .. } => round(&[*at], 10.),
            Part::Rule { from, to } => round(&[*from, *to], 2.),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Drawing {
    pub w: f32,
    pub h: f32,
    pub parts: Vec<Part>,
}

impl Drawing {
    /// Where reading it begins: the mark it starts from, or the first box.
    pub fn first(&self) -> Option<Rect> {
        let shapes = || {
            self.parts.iter().filter_map(|p| match p {
                Part::Shape { at, shape, .. } if *shape != Shape::Group => Some((*at, *shape)),
                _ => None,
            })
        };
        shapes().find(|(_, s)| *s == Shape::Start).or_else(|| shapes().next()).map(|(at, _)| at)
    }
}

/// Why a chart is shown as its text, in words for the reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl Refused {
    /// All that a reader is told of a chart that would take too much work, with its text behind a press.
    pub const TOO_LARGE: &str = "too large to draw";

    pub fn is_too_large(&self) -> bool {
        self.0 == Self::TOO_LARGE
    }
}

type Read<T> = Result<T, Refused>;

fn refused<T>(why: impl Into<String>) -> Read<T> {
    Err(Refused(why.into()))
}

#[derive(Debug, Default)]
struct Node {
    text: String,
    shape: Shape,
    paint: Paint,
    parent: Option<usize>,
    region: usize,
    across: bool,
}

#[derive(Debug, Default)]
struct Edge {
    from: usize,
    to: usize,
    text: String,
    line: Line,
    tips: (Tip, Tip),
    hidden: bool,
}

#[derive(Debug, Default)]
struct Graph {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    across: bool,
    upwards: bool,
}

enum Chart {
    Graph(Graph),
    Sequence(sequence::Sequence),
}

/// The arrows from a box back to itself, as one that says all their words.
fn one_loop_each(mut g: Graph) -> Graph {
    let mut first: HashMap<usize, usize> = HashMap::new();
    let mut kept: Vec<Edge> = Vec::with_capacity(g.edges.len());
    for edge in g.edges {
        let before = (edge.from == edge.to && !edge.hidden).then(|| first.get(&edge.from)).flatten();
        match before.map(|at| &mut kept[*at]) {
            Some(one) if edge.text.is_empty() || one.text.is_empty() => one.text += &edge.text,
            Some(one) => one.text = format!("{},\n{}", one.text, edge.text),
            None => {
                if edge.from == edge.to && !edge.hidden {
                    first.insert(edge.from, kept.len());
                }
                kept.push(edge);
            }
        }
    }
    g.edges = kept;
    g
}

fn read(source: &str) -> Read<Chart> {
    if source.len() > MOST_TEXT {
        return refused("it is too long");
    }
    let body = text::body(source);
    let head = body.split_whitespace().next().unwrap_or_default().trim_end_matches([';', ':']);
    match head {
        "stateDiagram" | "stateDiagram-v2" => state::read(&body).map(|g| Chart::Graph(one_loop_each(g))),
        "flowchart" | "graph" | "flowchart-elk" => flow::read(&body).map(|g| Chart::Graph(one_loop_each(g))),
        "sequenceDiagram" => sequence::read(&body).map(Chart::Sequence),
        "" => refused("it is empty"),
        _ => refused("only state, flow and sequence charts can be"),
    }
}

/// The chart `source` says, laid out to stand in `room` points of width where it can. One too wide even with its
/// text broken into short lines is wider than that, and it is for whoever draws it to scroll or scale it.
pub fn draw(source: &str, room: f32, measure: &dyn Measure) -> Result<Drawing, Refused> {
    draw_within(&Steps(Cell::new(MOST_STEPS)), source, room, measure)
}

/// Whether a picture of `source` can be made here. It only lays it out.
pub fn drawable(source: &str) -> bool {
    picture::laid(source, picture::Look::ATTACHED.room).is_ok()
}

fn draw_within(steps: &Steps, source: &str, room: f32, measure: &dyn Measure) -> Result<Drawing, Refused> {
    let chart = read(source)?;
    let mut best: Option<Drawing> = None;
    let mut text = Measured::new(measure, steps);
    for (node, label) in [(240., 190.), (190., 150.), (150., 124.), (124., 104.), (104., 80.)] {
        (text.node, text.label) = (node, label);
        for turned in [false, true] {
            let drawn = match &chart {
                Chart::Graph(g) if turned && !g.across => continue,
                Chart::Graph(g) => layered::draw(g, g.across && !turned, room, &text),
                Chart::Sequence(_) if turned => continue,
                Chart::Sequence(s) => sequence::draw(s, &text),
            };
            if !steps.take(1) {
                return best.ok_or_else(|| Refused(Refused::TOO_LARGE.into()));
            }
            if drawn.w <= room {
                return Ok(drawn);
            }
            if best.as_ref().is_none_or(|b| drawn.w < b.w) {
                best = Some(drawn);
            }
        }
    }
    best.ok_or_else(|| Refused("it is empty".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Wide;
    impl Measure for Wide {
        fn width(&self, text: &str, face: Face) -> f32 {
            text.chars().count() as f32 * face.size() * 0.55
        }
    }

    const CHARTS: [&str; 3] = [
        "stateDiagram-v2\n  direction LR\n  [*] --> Open : asked for\n  Open --> Busy : a worker takes it\n  Busy --> Open : it gives up\n  state Busy {\n    [*] --> Read\n    Read --> Write : 3 < 4\n    --\n    [*] --> Beat\n    Beat --> Beat : each second\n  }\n  Busy --> [*] : done\n  Open --> Open : again\n  Open --> Open : and again\n  note right of Open : waits here\n  class Open breaks",
        "flowchart LR\n  a[Read] -->|yes| b{Any left?}\n  b -- no --> c((Stop))\n  b --> d[(Store)] & e{{Six}}\n  subgraph g [Group]\n    d --> f([Pill])\n  end\n  f -.-> a\n  click a \"file:///etc/passwd\"\n  style a fill:#fee,stroke:red",
        "sequenceDiagram\n  participant A as App\n  actor B\n  A->>+B: ask\n  alt is there\n    B-->>A: here\n  else is not\n    B--x A: no\n  end\n  Note over A,B: both know\n  A->>A: think",
    ];

    fn texts(d: &Drawing) -> Vec<(Rect, &Vec<String>)> {
        let text = |p| match p {
            &Part::Text { at, ref lines, .. } => Some((at, lines)),
            _ => None,
        };
        d.parts.iter().filter_map(text).collect()
    }

    #[test]
    fn no_text_lies_on_another_or_outside_the_chart() {
        for chart in CHARTS {
            for room in [300., 760., 2000.] {
                let d = draw(chart, room, &Wide).unwrap();
                let all = texts(&d);
                assert!(all.len() > 4, "{chart}");
                for (i, (a, said)) in all.iter().enumerate() {
                    let inside = a.x >= 0. && a.y >= 0. && a.x + a.w <= d.w + 0.5 && a.y + a.h <= d.h + 0.5;
                    assert!(inside, "{said:?} at {a:?} is outside {} by {}", d.w, d.h);
                    for (b, other) in &all[i + 1..] {
                        let apart = a.x + a.w <= b.x + 0.5
                            || b.x + b.w <= a.x + 0.5
                            || a.y + a.h <= b.y + 0.5
                            || b.y + b.h <= a.y + 0.5;
                        assert!(apart, "{said:?} {a:?} lies on {other:?} {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_colour_never_says_anything_alone() {
        let d = draw(
            "stateDiagram-v2\n  a --> b\n  b --> c\n  c --> d\n  d --> e\n  classDef hot fill:#f00\n  classDef cold fill:#00f\n  class a hot\n  class b cold\n  class c breaks\n  class c bugPath\n  class d mayBreak\n  style e stroke:#0a0",
            760.,
            &Wide,
        )
        .unwrap();
        let signs: Vec<Sign> = d
            .parts
            .iter()
            .filter_map(|p| if let Part::Sign { sign, .. } = p { Some(*sign) } else { None })
            .collect();
        let want = [Sign::Dot, Sign::Square, Sign::Breaks, Sign::Way, Sign::MayBreak, Sign::Triangle];
        assert_eq!(signs, want);
    }

    fn said(chart: &str) -> String {
        let d = draw(chart, 760., &Wide).unwrap();
        texts(&d).iter().map(|(_, lines)| lines.join(" ")).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn messages_are_numbered_from_where_the_chart_says() {
        let numbered = |how: &str| said(&format!("sequenceDiagram\n  {how}\n  A->>B: x\n  B->>A: y"));
        for (how, first, second) in [
            ("autonumber", "1. x", "2. y"),
            ("autonumber 10", "10. x", "11. y"),
            ("autonumber 10 5", "10. x", "15. y"),
            ("autonumber 1.1 0.1", "1.1. x", "1.2. y"),
        ] {
            let says = numbered(how);
            assert!(says.contains(first) && says.contains(second), "{how}: {says}");
        }
        assert!(!numbered("autonumber off").contains(". x"));
    }

    #[test]
    fn an_entity_that_ends_a_line_is_read() {
        for (ends, says) in
            [("wait &lt;id&gt;", "wait <id>"), ("no #35;", "no #"), ("&gt;;", ">"), ("plain;", "plain")]
        {
            for chart in [
                format!("sequenceDiagram\n  A->>B: {ends}"),
                format!("stateDiagram-v2\n  a --> b : {ends}"),
                format!("stateDiagram-v2\n  a : {ends}"),
            ] {
                let all = said(&chart);
                assert!(all.lines().any(|l| l == says), "{chart}: {all}");
            }
        }
    }

    #[test]
    fn a_link_in_a_chart_is_not_kept() {
        let d = draw(CHARTS[1], 760., &Wide).unwrap();
        assert!(!format!("{d:?}").contains("passwd"));
    }

    #[test]
    fn broken_text_is_drawn_or_refused_and_never_panics() {
        for chart in CHARTS {
            let cuts = (0..chart.len()).filter(|i| chart.is_char_boundary(*i));
            for at in cuts {
                let _ = draw(&chart[..at], 400., &Wide);
                let _ =
                    draw(&format!("{}é{}", &chart[..at], &chart[(at + 3).min(chart.len())..]), 400., &Wide);
            }
        }
    }

    fn each(n: usize, one: impl Fn(usize) -> String) -> String {
        (0..n).map(one).collect()
    }

    /// Charts made to take the most work, each within what is read at all.
    fn hostile() -> Vec<(&'static str, String)> {
        let chain = each(249, |i| format!("  a{i} --> a{}\n", i + 1));
        let far = each(250, |i| format!("  a{} --> a{}\n", i % 5, 249 - i % 7));
        let ring = each(250, |i| format!("  s{i} --> s{} : goes {i}\n", (i + 1) % 250));
        let back = each(249, |i| format!("  s{} --> s{i} : back\n", (i * 37 + 11) % 250));
        let inner = each(240, |i| format!("  n{i} --> n{}\n", (i * 7 + 1) % 240));
        let boxes = each(MOST_DEEP, |i| format!("subgraph g{i}\n"));
        let wide = "wide words ".repeat(12);
        let said = |i: usize| format!("  p{}->>p{}: message {i}\n", i % 49, (i * 13 + 5) % 49);
        vec![
            ("a chain with long arrows", format!("flowchart TD\n{chain}{far}")),
            ("the same across", format!("flowchart LR\n{chain}{far}")),
            (
                "22 by 22",
                format!("flowchart TD\n{}", each(484, |i| format!("  l{} --> r{}\n", i / 22, i % 22))),
            ),
            ("a ring with arrows back", format!("stateDiagram-v2\n{ring}{back}")),
            ("a long label", format!("flowchart TD\n  A[{}] --> B", "word ".repeat(9_800))),
            ("a long word", format!("flowchart TD\n  A[{}] --> B", "w".repeat(49_000))),
            ("wide boxes", format!("flowchart TD\n{}", each(249, |i| format!("  root --> l{i}[{wide}]\n")))),
            ("boxes in boxes", format!("flowchart TD\n{boxes}{inner}{}", "end\n".repeat(MOST_DEEP))),
            ("a long talk", format!("sequenceDiagram\n{}", each(1000, said))),
            ("broken lines", format!("flowchart TD\n  A[\"{}\"] --> B", "<br/>".repeat(9_000))),
            (
                "loops",
                format!("stateDiagram-v2\n{}", each(500, |i| format!("  s{0} --> s{0} : n{i}\n", i % 3))),
            ),
        ]
    }

    /// Counts the letters it is asked to shape, which is the dearest of what a layout asks for.
    #[derive(Default)]
    struct Counting(Cell<usize>);
    impl Measure for Counting {
        fn width(&self, text: &str, face: Face) -> f32 {
            self.0.set(self.0.get() + text.len());
            Wide.width(text, face)
        }
    }

    #[test]
    fn a_chart_that_takes_too_much_work_is_given_up() {
        let mut given_up = Vec::new();
        for (what, chart) in hostile() {
            let by = Counting::default();
            let steps = Steps(Cell::new(MOST_STEPS));
            let drawn = draw_within(&steps, &chart, 840., &by);
            assert!(by.0.get() * text::SHAPING <= MOST_STEPS + MOST_TEXT * text::SHAPING, "{what}");
            match drawn {
                Ok(d) => assert!(d.parts.len() < 20_000, "{what}: {} parts", d.parts.len()),
                Err(why) => {
                    assert!(why.is_too_large(), "{what}: {why:?}");
                    given_up.push(what);
                }
            }
        }
        let want = ["a long word"];
        assert_eq!(given_up, want, "the others are drawn");
    }

    #[test]
    fn a_hundred_boxes_take_a_quarter_of_the_work() {
        let step =
            |i: usize| format!("  s{} --> s{i}[Step {i}] \n  s{i} -->|when it is {i}| s{}\n", i / 2, i + 3);
        let large = format!("flowchart TD\n{}", each(100, step));
        for chart in CHARTS.map(str::to_string).into_iter().chain([large]) {
            let steps = Steps(Cell::new(MOST_STEPS));
            assert!(draw_within(&steps, &chart, 760., &Wide).is_ok());
            let took = MOST_STEPS - steps.0.get();
            assert!(took <= MOST_STEPS / 4, "{took} steps");
        }
    }

    const WORDS: [&str; 30] = [
        "-->",
        "---",
        "-.->",
        "==>",
        "|",
        "[",
        "]",
        "((",
        "))",
        "{",
        "}",
        "[*]",
        ":",
        ";",
        "&",
        "\n",
        "subgraph",
        "state",
        "end",
        "note right of",
        "alt",
        "else",
        "loop",
        "->>",
        "--x",
        "+",
        "style",
        "a",
        "b",
        "é 名",
    ];

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(400))]
        #[test]
        fn any_words_are_drawn_or_refused(
            head in proptest::sample::select(vec!["flowchart LR\n", "stateDiagram-v2\n", "sequenceDiagram\n"]),
            words in proptest::collection::vec(proptest::sample::select(WORDS.to_vec()), 0..120),
            room in 100f32..1200.,
        ) {
            if let Ok(d) = draw(&format!("{head}{}", words.join(" ")), room, &Wide) {
                proptest::prop_assert!(d.w.is_finite() && d.h.is_finite());
            }
        }
    }

    #[test]
    fn boxes_in_boxes_to_the_most_allowed() {
        let boxes = |n: usize| {
            let open: String = (0..n).map(|i| format!("state s{i} {{\n")).collect();
            format!("stateDiagram-v2\n{open}a --> b\n{}", "}\n".repeat(n))
        };
        crate::work::on_smallest_stack(|| {
            assert!(draw(&boxes(MOST_DEEP), 760., &Wide).is_ok());
            assert!(draw(&boxes(2000), 760., &Wide).is_err());
        });
    }
}
