use super::state::across;
use super::text::{Classes, said};
use super::{Edge, Graph, Line, MOST_DEEP, MOST_EDGES, MOST_NODES, Node, Read, Shape, Tip, refused};
use std::collections::HashMap;

struct Reader<'a> {
    rest: &'a str,
    graph: Graph,
    ids: HashMap<String, usize>,
    inside: Vec<usize>,
    classes: Classes,
    later: Vec<(String, String)>,
}

const SHAPES: [(&str, &str, Shape); 15] = [
    ("(((", ")))", Shape::Circle),
    ("((", "))", Shape::Circle),
    ("([", "])", Shape::Pill),
    ("(", ")", Shape::Round),
    ("[[", "]]", Shape::Box),
    ("[(", ")]", Shape::Cylinder),
    ("[/", "/]", Shape::Box),
    ("[/", "\\]", Shape::Box),
    ("[\\", "\\]", Shape::Box),
    ("[\\", "/]", Shape::Box),
    ("[", "]", Shape::Box),
    ("{{", "}}", Shape::Hexagon),
    ("{", "}", Shape::Diamond),
    (">", "]", Shape::Box),
    ("@{", "}", Shape::Box),
];

impl<'a> Reader<'a> {
    fn blank(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\t', '\r']);
    }

    fn eat(&mut self, what: &str) -> bool {
        let Some(rest) = self.rest.strip_prefix(what) else { return false };
        self.rest = rest;
        true
    }

    fn line(&mut self) -> &'a str {
        let end = self.rest.find(['\n', ';']).unwrap_or(self.rest.len());
        let line = &self.rest[..end];
        self.rest = &self.rest[end..];
        line.trim()
    }

    fn lost<T>(&self) -> Read<T> {
        let near: String = self.rest.chars().take_while(|c| *c != '\n').take(40).collect();
        refused(format!("“{near}” could not be read"))
    }

    fn word(&self) -> &'a str {
        let end = self.rest.find(|c: char| c.is_whitespace() || c == ';').unwrap_or(self.rest.len());
        &self.rest[..end]
    }

    fn id(&mut self) -> &'a str {
        let mut end = 0;
        let mut chars = self.rest.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            let next = chars.peek().map(|(_, c)| *c);
            let joins = matches!(c, '-' | '.') && i > 0 && next.is_some_and(char::is_alphanumeric);
            if !(c.is_alphanumeric() || matches!(c, '_' | '$' | '*' | '/' | '\\' | '+' | '\'') || joins) {
                break;
            }
            end = i + c.len_utf8();
        }
        let id = &self.rest[..end];
        self.rest = &self.rest[end..];
        id
    }

    fn node(&mut self, id: &str) -> Read<usize> {
        let within = self.inside.last().copied();
        if let Some(at) = self.ids.get(id).copied() {
            if self.graph.nodes[at].parent.is_none() && !self.inside.contains(&at) {
                self.graph.nodes[at].parent = within;
            }
            return Ok(at);
        }
        if self.graph.nodes.len() >= MOST_NODES {
            return refused(format!("it has more than {MOST_NODES} boxes"));
        }
        self.graph.nodes.push(Node { text: said(id), parent: within, ..Node::default() });
        self.ids.insert(id.into(), self.graph.nodes.len() - 1);
        Ok(self.graph.nodes.len() - 1)
    }

    fn shaped(&mut self, at: usize) -> Read<()> {
        for (open, close, shape) in SHAPES {
            let Some(inner) = self.rest.strip_prefix(open) else { continue };
            let quoted = inner.trim_start().strip_prefix('"').and_then(|q| q.find('"').map(|i| (q, i)));
            let (text, after) = match quoted {
                Some((q, i)) if open != "@{" => {
                    let Some(after) = q[i + 1..].trim_start().strip_prefix(close) else { continue };
                    (&q[..i], after)
                }
                _ => {
                    let Some(end) = inner.find(close) else { continue };
                    if open != "@{" && inner[..end].contains('\n') {
                        continue;
                    }
                    (&inner[..end], &inner[end + close.len()..])
                }
            };
            self.rest = after;
            let node = &mut self.graph.nodes[at];
            match open {
                "@{" => newer(node, text),
                _ => (node.text, node.shape) = (said(text), shape),
            }
            return Ok(());
        }
        match self.rest.starts_with(['[', '(', '{', '>', '@']) {
            true => self.lost(),
            false => Ok(()),
        }
    }

    fn nodes(&mut self) -> Read<Vec<usize>> {
        let mut out = Vec::new();
        loop {
            self.blank();
            let id = self.id();
            if id.is_empty() {
                return self.lost();
            }
            let at = self.node(id)?;
            self.shaped(at)?;
            if self.eat(":::") {
                let class = self.id();
                self.later.push((id.into(), class.into()));
            }
            out.push(at);
            self.blank();
            if !self.eat("&") {
                return Ok(out);
            }
        }
    }

    fn link(&mut self) -> Read<Option<Edge>> {
        self.blank();
        let began = self.rest;
        if let Some((name, after)) = self.rest.split_once('@')
            && !name.is_empty()
            && name.chars().all(char::is_alphanumeric)
            && after.starts_with(['-', '=', '<', '~'])
        {
            self.rest = after;
        }
        let back = match self.rest.as_bytes() {
            [b'<', ..] => Tip::Arrow,
            [b'o', b'-' | b'=', ..] => Tip::Circle,
            [b'x', b'-' | b'=', ..] => Tip::Cross,
            _ => Tip::None,
        };
        if back != Tip::None {
            self.rest = &self.rest[1..];
        }
        let mut edge = Edge { tips: (back, Tip::None), ..Edge::default() };
        let (line, stroke) = match self.rest {
            r if r.starts_with("~~~") => {
                self.rest = r.trim_start_matches('~');
                return Ok(Some(Edge { hidden: true, ..Edge::default() }));
            }
            r if r.starts_with("-.") => (Line::Dotted, '.'),
            r if r.starts_with("==") => (Line::Thick, '='),
            r if r.starts_with("--") => (Line::Solid, '-'),
            _ => {
                self.rest = began;
                return Ok(None);
            }
        };
        edge.line = line;
        if line == Line::Dotted {
            self.rest = &self.rest[1..];
        }
        let run = self.run(stroke);
        let ended = match line {
            Line::Dotted => self.eat("-"),
            _ => run >= 3,
        };
        match self.tip() {
            Some(tip) => edge.tips.1 = tip,
            None if ended => {}
            None => {
                let close = if line == Line::Dotted { ".-" } else { &stroke.to_string().repeat(2) };
                let Some(end) = self.rest.find(close) else { return self.lost() };
                edge.text = said(&self.rest[..end]);
                self.rest = &self.rest[end..];
                self.run(stroke);
                self.eat("-");
                edge.tips.1 = self.tip().unwrap_or_default();
            }
        }
        self.blank();
        if self.eat("|") {
            let Some((text, after)) = self.rest.split_once('|') else { return self.lost() };
            edge.text = said(text);
            self.rest = after;
        }
        Ok(Some(edge))
    }

    fn run(&mut self, of: char) -> usize {
        let before = self.rest.len();
        self.rest = self.rest.trim_start_matches(of);
        before - self.rest.len()
    }

    fn tip(&mut self) -> Option<Tip> {
        let tip = match self.rest.chars().next()? {
            '>' => Tip::Arrow,
            'o' => Tip::Circle,
            'x' => Tip::Cross,
            _ => return None,
        };
        self.rest = &self.rest[1..];
        Some(tip)
    }

    fn subgraph(&mut self) -> Read<()> {
        let line = self.line();
        let line = line.strip_prefix("subgraph").unwrap_or(line).trim();
        let (id, title) = match line.find(['[', '"']) {
            Some(i) => (line[..i].trim(), line[i..].trim_start_matches('[').trim_end_matches(']')),
            None => (line, line),
        };
        let id = if id.is_empty() { title } else { id };
        if self.inside.len() >= MOST_DEEP {
            return refused("its boxes are nested too deep");
        }
        let at = self.node(id)?;
        if self.inside.contains(&at) {
            return refused("a box is inside itself");
        }
        (self.graph.nodes[at].text, self.graph.nodes[at].shape) = (said(title), Shape::Group);
        self.inside.push(at);
        Ok(())
    }
}

/// `@{ shape: diam, label: "Ready?" }`
fn newer(node: &mut Node, inner: &str) {
    for (name, after) in [("label:", true), ("shape:", false)] {
        let Some((_, value)) = inner.split_once(name) else { continue };
        let value = value.trim_start();
        let value = match value.strip_prefix('"') {
            Some(q) => q.split('"').next().unwrap_or_default(),
            None => value.split([',', '\n', '}']).next().unwrap_or_default().trim(),
        };
        if after {
            node.text = said(value);
            continue;
        }
        node.shape = match value {
            "rounded" | "event" => Shape::Round,
            "stadium" | "terminal" | "pill" => Shape::Pill,
            "circle" | "circ" | "dbl-circ" => Shape::Circle,
            "diam" | "diamond" | "decision" | "question" => Shape::Diamond,
            "hex" | "hexagon" | "prepare" => Shape::Hexagon,
            "cyl" | "cylinder" | "db" | "database" => Shape::Cylinder,
            "start" | "sm-circ" | "small-circle" => Shape::Start,
            "stop" | "fr-circ" | "framed-circle" => Shape::End,
            "fork" | "join" => Shape::Bar,
            _ => Shape::Box,
        };
        if matches!(node.shape, Shape::Start | Shape::End | Shape::Bar) {
            node.text.clear();
        }
    }
}

pub fn read(body: &str) -> Read<Graph> {
    let mut r = Reader {
        rest: body,
        graph: Graph::default(),
        ids: HashMap::new(),
        inside: Vec::new(),
        classes: Classes::default(),
        later: Vec::new(),
    };
    let head = r.line();
    if let Some(way) = head.split_whitespace().nth(1) {
        let Some((a, up)) = across(way) else { return refused(format!("“{head}” is no direction")) };
        (r.graph.across, r.graph.upwards) = (a, up);
    }
    let mut styled: Vec<(String, String)> = Vec::new();
    loop {
        r.rest = r.rest.trim_start_matches(|c: char| c.is_whitespace() || c == ';');
        if r.rest.is_empty() {
            break;
        }
        match r.word() {
            "subgraph" => r.subgraph()?,
            "end" => {
                r.line();
                if r.inside.pop().is_none() {
                    return refused("an “end” closes nothing");
                }
            }
            "direction" => {
                let line = r.line();
                let way = line.split_whitespace().nth(1).and_then(across);
                if let (Some((a, _)), Some(g)) = (way, r.inside.last()) {
                    r.graph.nodes[*g].across = a;
                }
            }
            "classDef" => {
                let line = r.rest.lines().next().unwrap_or_default();
                r.rest = &r.rest[line.len()..];
                let rest = line.trim_start_matches("classDef").trim().trim_end_matches(';').to_string();
                r.classes.define(&rest);
            }
            "class" => {
                let line = r.line().trim_start_matches("class").trim();
                let Some((ids, class)) = line.rsplit_once(char::is_whitespace) else { continue };
                r.later.extend(ids.split(',').map(|id| (id.trim().into(), class.into())));
            }
            "style" => {
                let line = r.line().trim_start_matches("style").trim();
                let Some((id, css)) = line.split_once(char::is_whitespace) else { continue };
                styled.push((id.into(), css.into()));
            }
            "click" | "linkStyle" | "accTitle:" | "accDescr:" => {
                r.line();
            }
            _ => {
                let mut from = r.nodes()?;
                while let Some(edge) = r.link()? {
                    let to = r.nodes()?;
                    for a in &from {
                        for b in &to {
                            if r.graph.edges.len() >= MOST_EDGES {
                                return refused(format!("it has more than {MOST_EDGES} arrows"));
                            }
                            let text = edge.text.clone();
                            let (line, tips, hidden) = (edge.line, edge.tips, edge.hidden);
                            r.graph.edges.push(Edge { from: *a, to: *b, text, line, tips, hidden });
                        }
                    }
                    from = to;
                }
                r.blank();
                if !r.rest.is_empty() && !r.rest.starts_with(['\n', ';']) {
                    return r.lost();
                }
            }
        }
    }
    if !r.inside.is_empty() {
        return refused("a subgraph is never closed");
    }
    for (id, class) in std::mem::take(&mut r.later) {
        if let Some(at) = r.ids.get(&id) {
            r.graph.nodes[*at].paint = r.classes.on(&class, r.graph.nodes[*at].paint);
        }
    }
    for (id, css) in styled {
        if let Some(at) = r.ids.get(&id) {
            r.graph.nodes[*at].paint = r.classes.styled(&css, r.graph.nodes[*at].paint);
        }
    }
    if r.graph.nodes.is_empty() {
        return refused("it has no boxes");
    }
    Ok(r.graph)
}
