use super::{Paint, Rgb, Sign, Steps};
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Node,
    Label,
    Title,
    Note,
}

impl Face {
    pub fn size(self) -> f32 {
        match self {
            Face::Node => 14.,
            Face::Label | Face::Title | Face::Note => 13.,
        }
    }

    pub fn line(self) -> f32 {
        match self {
            Face::Node => 20.,
            Face::Label | Face::Title | Face::Note => 18.,
        }
    }
}

/// How wide a line of text is where it will be drawn.
pub trait Measure {
    fn width(&self, text: &str, face: Face) -> f32;
}

/// Text broken into lines.
#[derive(Debug, Clone, Default)]
pub struct Block {
    pub lines: Vec<String>,
    pub w: f32,
    pub h: f32,
}

/// How many steps of a layout it takes to shape one letter.
pub const SHAPING: usize = 50;

pub struct Measured<'a> {
    by: &'a dyn Measure,
    /// The most a line of a box and of a label may take.
    pub node: f32,
    pub label: f32,
    kept: RefCell<HashMap<(Face, String), f32>>,
    pub steps: &'a Steps,
}

impl<'a> Measured<'a> {
    pub fn new(by: &'a dyn Measure, steps: &'a Steps) -> Self {
        Self { by, node: 0., label: 0., kept: RefCell::default(), steps }
    }

    fn width(&self, text: &str, face: Face) -> f32 {
        if !self.steps.take(text.len() + 1) {
            return 0.;
        }
        let key = (face, text.to_string());
        if let Some(w) = self.kept.borrow().get(&key) {
            return *w;
        }
        self.steps.take(text.len() * SHAPING);
        let w = self.by.width(text, face).ceil();
        self.kept.borrow_mut().insert(key, w);
        w
    }

    pub fn block(&self, text: &str, face: Face) -> Block {
        let most = match face {
            Face::Node => self.node,
            Face::Label | Face::Title | Face::Note => self.label,
        };
        self.block_in(text, face, most)
    }

    /// No wider than `most`, and no wider than its lines need: two lines come out about as long as each other.
    pub fn block_in(&self, text: &str, face: Face, most: f32) -> Block {
        if text.trim().is_empty() {
            return Block::default();
        }
        let lines = self.broken(text, face, most);
        let mut best = lines;
        let widest = |ls: &[String]| ls.iter().map(|l| self.width(l, face)).fold(0., f32::max);
        // No word is cut to make the lines alike that was not cut already.
        let mut parts = Vec::new();
        for word in text.split_whitespace() {
            let last = self.cut(word, face, most, &mut parts);
            parts.push(last);
        }
        let (mut low, mut high) = (widest(&parts).max(widest(&best) * 0.5), widest(&best));
        while best.len() > 1 && high - low > 4. {
            let mid = (low + high) / 2.;
            let tried = self.broken(text, face, mid);
            match tried.len() <= best.len() && widest(&tried) <= mid {
                true => (best, high) = (tried, mid),
                false => low = mid,
            }
        }
        Block { w: widest(&best), h: best.len() as f32 * face.line(), lines: best }
    }

    fn broken(&self, text: &str, face: Face, most: f32) -> Vec<String> {
        let mut out = Vec::new();
        for para in text.lines() {
            let mut line = String::new();
            for word in para.split_whitespace() {
                let tried = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
                if self.width(&tried, face) <= most {
                    line = tried;
                    continue;
                }
                if !line.is_empty() {
                    out.push(std::mem::take(&mut line));
                }
                line = self.cut(word, face, most, &mut out);
            }
            out.push(line);
        }
        out
    }

    /// A word longer than a line is broken where a capital, a dot or a dash starts its next part, else anywhere.
    fn cut(&self, word: &str, face: Face, most: f32, out: &mut Vec<String>) -> String {
        let mut rest = word.to_string();
        while self.width(&rest, face) > most {
            let mut fits = 0;
            let mut nice = 0;
            let mut before = ' ';
            for (i, c) in rest.char_indices() {
                if i > 0 && self.width(&rest[..i], face) > most {
                    break;
                }
                let part = c.is_uppercase() && (before.is_lowercase() || before.is_ascii_digit())
                    || "._-/:=,".contains(before);
                if i > 0 && part {
                    nice = i;
                }
                fits = i;
                before = c;
            }
            let at = if nice > 0 { nice } else { fits };
            if at == 0 {
                break;
            }
            let tail = rest.split_off(at);
            out.push(std::mem::replace(&mut rest, tail));
        }
        rest
    }
}

/// The chart without its front matter, its comments and its directives.
pub fn body(source: &str) -> String {
    let mut lines = source.lines().skip_while(|l| l.trim().is_empty()).peekable();
    if lines.peek().is_some_and(|l| l.trim() == "---") {
        lines.next();
        for line in lines.by_ref() {
            if line.trim() == "---" {
                break;
            }
        }
    }
    let kept = lines.filter(|l| !l.trim_start().starts_with("%%"));
    let body = kept.collect::<Vec<_>>().join("\n");
    body.trim_start().to_string()
}

/// Words as a reader sees them: entities and line breaks turned into what they stand for, other tags dropped.
pub fn said(raw: &str) -> String {
    let raw = raw.trim();
    let raw = raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')).unwrap_or(raw);
    let raw = raw.strip_prefix('`').and_then(|r| r.strip_suffix('`')).unwrap_or(raw);
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        if let Some((says, len)) = entity(rest).or_else(|| tag(rest)) {
            out.push_str(&says);
            rest = &rest[len..];
            continue;
        }
        if let Some(after) = rest.strip_prefix("\\n") {
            out.push('\n');
            rest = after;
            continue;
        }
        if !c.is_control() || c == '\n' {
            out.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    out.lines().map(str::trim).collect::<Vec<_>>().join("\n").trim().to_string()
}

/// A line without the `;` that may end it. The one that ends an entity is the entity's.
pub fn without_end(mut line: &str) -> &str {
    while let Some(rest) = line.strip_suffix(';') {
        let ends = |at: usize| entity(&line[at..]).is_some_and(|(_, n)| at + n == line.len());
        if line.rfind(['#', '&']).is_some_and(ends) {
            break;
        }
        line = rest.trim_end();
    }
    line
}

fn entity(at: &str) -> Option<(String, usize)> {
    let inner = at.strip_prefix(['#', '&'])?;
    let end = inner.bytes().take(10).position(|b| b == b';')?;
    let name = &inner[..end];
    let says = crate::text::entity(name).or_else(|| crate::text::entity(&format!("#{name}")))?;
    let says = if says.is_control() || says == '\u{2060}' { String::new() } else { says.to_string() };
    Some((says, 1 + end + 1))
}

fn tag(at: &str) -> Option<(String, usize)> {
    let inner = at.strip_prefix('<')?;
    let end = inner.bytes().take(200).position(|b| b == b'>')?;
    let name = inner[..end].trim_matches(['/', ' ']).to_ascii_lowercase();
    let word = name.split_whitespace().next()?;
    let says = match word {
        "br" => "\n",
        "b" | "i" | "u" | "s" | "em" | "strong" | "small" | "code" | "span" | "div" | "p" | "sub" | "sup"
        | "font" | "a" | "img" => "",
        _ => return None,
    };
    Some((says.into(), 1 + end + 1))
}

fn colour(raw: &str) -> Option<Rgb> {
    let raw = raw.trim().trim_end_matches("!important").trim();
    let byte = |s: &str| u8::from_str_radix(s, 16).ok().map(|b| f32::from(b) / 255.);
    if let Some(hex) = raw.strip_prefix('#') {
        if !hex.is_ascii() {
            return None;
        }
        return match hex.len() {
            3 | 4 => {
                let one = |i: usize| byte(&hex[i..=i].repeat(2));
                Some([one(0)?, one(1)?, one(2)?])
            }
            6 | 8 => Some([byte(&hex[..2])?, byte(&hex[2..4])?, byte(&hex[4..6])?]),
            _ => None,
        };
    }
    if let Some(inner) = raw.strip_prefix("rgb(").and_then(|r| r.strip_suffix(')')) {
        let mut of = inner.split(',').map(|n| n.trim().parse::<f32>().ok().map(|n| (n / 255.).clamp(0., 1.)));
        return Some([of.next()??, of.next()??, of.next()??]);
    }
    Some(match raw.to_ascii_lowercase().as_str() {
        "red" => [0.9, 0.1, 0.1],
        "orange" => [1., 0.6, 0.],
        "yellow" | "gold" => [1., 0.85, 0.],
        "green" | "lightgreen" => [0.1, 0.6, 0.2],
        "blue" | "lightblue" => [0.1, 0.4, 0.9],
        "purple" => [0.55, 0.2, 0.75],
        "pink" => [1., 0.6, 0.8],
        "teal" => [0., 0.5, 0.5],
        "gray" | "grey" | "lightgrey" | "lightgray" => [0.6, 0.6, 0.6],
        "black" => [0., 0., 0.],
        "white" => [1., 1., 1.],
        _ => return None,
    })
}

/// `fill:#fff,stroke:#333,stroke-width:2px`, laid over what was asked before it.
fn style(css: &str, over: Paint) -> Paint {
    let mut p = over;
    for rule in css.split([',', ';']) {
        let Some((name, value)) = rule.split_once(':') else { continue };
        let value = value.trim();
        match name.trim() {
            "fill" | "background" | "background-color" => p.fill = colour(value).or(p.fill),
            "stroke" | "border-color" => p.stroke = colour(value).or(p.stroke),
            "color" => p.text = colour(value).or(p.text),
            "stroke-width" => {
                p.heavy = value.trim_end_matches("px").trim().parse::<f32>().is_ok_and(|w| w >= 2.)
            }
            "stroke-dasharray" => p.dashed = value != "0" && value != "none",
            _ => {}
        }
    }
    p
}

/// The classes a chart defines, and the few that a state chart written by a model checker leaves to its reader:
/// the way to a bug, states that repeat, and the colours of its groups.
#[derive(Default)]
pub struct Classes {
    asked: HashMap<String, Paint>,
    /// The sign each colour the chart made up has, by its class or its style.
    signs: RefCell<HashMap<String, Sign>>,
}

impl Classes {
    pub fn define(&mut self, rest: &str) {
        let Some((names, css)) = rest.trim().split_once(char::is_whitespace) else { return };
        for name in names.split(',') {
            let was = self.asked.get(name).copied().unwrap_or_default();
            self.asked.insert(name.trim().to_string(), style(css, was));
        }
    }

    /// One of its own for each colour, as long as there are kinds of sign left to tell them apart.
    fn sign(&self, name: &str) -> Option<Sign> {
        let known = match name {
            "breaks" => Sign::Breaks,
            "mayBreak" => Sign::MayBreak,
            "bugPath" => Sign::Way,
            "blue" => Sign::Dot,
            "orange" => Sign::Square,
            "purple" => Sign::Diamond,
            "yellow" => Sign::Triangle,
            "teal" => Sign::Ring,
            "tan" => Sign::Bar,
            "pink" => Sign::Plus,
            _ => {
                let mut signs = self.signs.borrow_mut();
                let next = Sign::KINDS.get(signs.len()).copied();
                if let Some(sign) = signs.get(name).copied().or(next) {
                    signs.insert(name.to_string(), sign);
                    return Some(sign);
                }
                return None;
            }
        };
        Some(known)
    }

    pub fn styled(&self, css: &str, over: Paint) -> Paint {
        let asked = style(css, over);
        match style(css, Paint::default()).coloured() {
            true => self.sign(css).map_or(asked, |sign| asked.signed(sign)),
            false => asked,
        }
    }

    pub fn on(&self, name: &str, over: Paint) -> Paint {
        let known = |stroke: Rgb| Paint { stroke: Some(stroke), heavy: true, ..Paint::default() };
        let tint = |fill: Rgb| Paint { fill: Some(fill), ..Paint::default() };
        let asked = self.asked.get(name).copied().unwrap_or_else(|| match name {
            "bugPath" => known([0.1, 0.45, 0.95]),
            "breaks" => known([0.9, 0.15, 0.2]),
            "mayBreak" => known([0.9, 0.45, 0.05]),
            "repeats" => Paint { dashed: true, ..known([0.6, 0.25, 0.85]) },
            "blue" => tint([0.2, 0.5, 1.]),
            "orange" => tint([0.95, 0.45, 0.1]),
            "purple" => tint([0.55, 0.3, 0.95]),
            "yellow" => tint([0.9, 0.65, 0.]),
            "teal" => tint([0., 0.6, 0.55]),
            "tan" => tint([0.6, 0.45, 0.3]),
            "pink" => tint([0.95, 0.3, 0.6]),
            _ => Paint::default(),
        });
        let both = Paint {
            fill: asked.fill.or(over.fill),
            stroke: asked.stroke.or(over.stroke),
            text: asked.text.or(over.text),
            heavy: asked.heavy || over.heavy,
            dashed: asked.dashed || over.dashed,
            signs: over.signs,
        };
        // A repeated state is told by its dashed line.
        match asked.coloured() && name != "repeats" {
            true => self.sign(name).map_or(both, |sign| both.signed(sign)),
            false => both,
        }
    }
}
