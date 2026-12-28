use super::text::{Classes, said, without_end};
use super::{Edge, Graph, Line, MOST_DEEP, MOST_EDGES, MOST_NODES, Node, Read, Refused, Shape, Tip, refused};
use std::collections::HashMap;

#[derive(Default)]
struct Reader {
    graph: Graph,
    ids: HashMap<String, usize>,
    /// Whether a state was given a name or a box of its own, and not only met at an arrow.
    told: Vec<bool>,
    ends: HashMap<(Option<usize>, usize, bool), usize>,
    inside: Vec<(usize, usize)>,
    /// Classes put on a state, read once every one is defined.
    later: Vec<(usize, String)>,
    region: usize,
}

impl Reader {
    fn within(&self) -> Option<usize> {
        self.inside.last().map(|(g, _)| *g)
    }

    fn add(&mut self, node: Node) -> Read<usize> {
        if self.graph.nodes.len() >= MOST_NODES {
            return refused(format!("it has more than {MOST_NODES} states"));
        }
        self.graph.nodes.push(Node { parent: self.within(), region: self.region, ..node });
        self.told.push(false);
        Ok(self.graph.nodes.len() - 1)
    }

    fn state(&mut self, raw: &str) -> Read<usize> {
        let (id, class) = raw.trim().split_once(":::").unwrap_or((raw.trim(), ""));
        let id = id.trim();
        if id.is_empty() || id.contains(char::is_whitespace) {
            return refused(format!("“{}” is not a state", short(raw)));
        }
        let at = match self.ids.get(id) {
            Some(at) => {
                let (at, within) = (*at, self.within());
                if !self.told[at] && self.graph.nodes[at].parent.is_none() && within != Some(at) {
                    self.graph.nodes[at].parent = within;
                    self.graph.nodes[at].region = self.region;
                }
                at
            }
            None => {
                let at = self.add(Node { text: said(id), shape: Shape::Round, ..Node::default() })?;
                self.ids.insert(id.into(), at);
                at
            }
        };
        if !class.is_empty() {
            self.later.push((at, class.trim().into()));
        }
        Ok(at)
    }

    fn end(&mut self, raw: &str, start: bool) -> Read<usize> {
        if raw.trim() != "[*]" {
            return self.state(raw);
        }
        let key = (self.within(), self.region, start);
        if let Some(at) = self.ends.get(&key) {
            return Ok(*at);
        }
        let shape = if start { Shape::Start } else { Shape::End };
        let at = self.add(Node { shape, ..Node::default() })?;
        self.ends.insert(key, at);
        Ok(at)
    }

    fn edge(&mut self, edge: Edge) -> Read<()> {
        if self.graph.edges.len() >= MOST_EDGES {
            return refused(format!("it has more than {MOST_EDGES} arrows"));
        }
        self.graph.edges.push(edge);
        Ok(())
    }

    fn note(&mut self, of: &str, text: String) -> Read<()> {
        let of = self.state(of)?;
        let (parent, region) = (self.graph.nodes[of].parent, self.graph.nodes[of].region);
        let note = self.add(Node { text, shape: Shape::Note, ..Node::default() })?;
        (self.graph.nodes[note].parent, self.graph.nodes[note].region) = (parent, region);
        self.edge(Edge { from: of, to: note, line: Line::Dotted, ..Edge::default() })
    }
}

fn short(line: &str) -> String {
    let mut out: String = line.trim().chars().take(40).collect();
    if out.len() < line.trim().len() {
        out.push('…');
    }
    out
}

/// The colon before a label, which is none of the three before a class.
fn colon(line: &str) -> Option<(&str, &str)> {
    let mut from = 0;
    while let Some(i) = line[from..].find(':') {
        let at = from + i;
        let run = line[at..].bytes().take_while(|b| *b == b':').count();
        if run != 3 {
            return Some((&line[..at], &line[at + 1..]));
        }
        from = at + run;
    }
    None
}

pub fn across(word: &str) -> Option<(bool, bool)> {
    Some(match word.trim() {
        "LR" => (true, false),
        "RL" => (true, true),
        "TB" | "TD" => (false, false),
        "BT" => (false, true),
        _ => return None,
    })
}

pub fn read(body: &str) -> Read<Graph> {
    let mut r = Reader::default();
    let mut classes = Classes::default();
    let mut asked: Vec<(String, String)> = Vec::new();
    let mut styled: Vec<(String, String)> = Vec::new();
    let mut lines = body.lines().skip(1);
    while let Some(line) = lines.next() {
        let line = without_end(line.trim());
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        match word {
            "" | "hide" | "scale" | "title" | "accTitle:" | "accDescr:" | "click" => {}
            "}" => {
                let Some((_, region)) = r.inside.pop() else { return refused("a } closes nothing") };
                r.region = region;
            }
            "--" if r.inside.is_empty() => {}
            "--" => r.region += 1,
            "direction" => {
                let Some((a, up)) = across(rest) else {
                    return refused(format!("“{line}” is no direction"));
                };
                match r.within() {
                    Some(g) => r.graph.nodes[g].across = a,
                    None => (r.graph.across, r.graph.upwards) = (a, up),
                }
            }
            "classDef" => classes.define(rest),
            "class" => {
                let Some((ids, class)) = rest.rsplit_once(char::is_whitespace) else { continue };
                asked.extend(ids.split(',').map(|id| (id.trim().to_string(), class.to_string())));
            }
            "style" => {
                let Some((id, css)) = rest.split_once(char::is_whitespace) else { continue };
                styled.push((id.into(), css.into()));
            }
            "note" if rest.starts_with("right of") || rest.starts_with("left of") => {
                let (_, of) = rest.split_once(" of").unwrap_or_default();
                match of.split_once(':') {
                    Some((of, text)) => r.note(of, said(text))?,
                    None => {
                        let text: Vec<&str> = lines.by_ref().take_while(|l| l.trim() != "end note").collect();
                        r.note(of, said(&text.join("\n")))?;
                    }
                }
            }
            "state" => {
                let opens = rest.ends_with('{');
                let rest = rest.trim_end_matches('{').trim();
                let (text, id) = match rest.strip_prefix('"').and_then(|q| q.split_once('"')) {
                    Some((text, after)) => {
                        let id = after.trim().strip_prefix("as ").map(str::trim).unwrap_or(text);
                        (Some(said(text)), id.to_string())
                    }
                    None => (None, rest.to_string()),
                };
                let (id, kind) = match id.find("<<").or_else(|| id.find("[[")) {
                    Some(i) => {
                        (id[..i].trim().to_string(), id[i + 2..].trim_end_matches(['>', ']']).to_string())
                    }
                    None => (id, String::new()),
                };
                let at = match (&text, id.contains(char::is_whitespace)) {
                    (Some(_), true) => {
                        let at = r.add(Node { shape: Shape::Round, ..Node::default() })?;
                        r.ids.insert(id, at);
                        at
                    }
                    _ => r.state(&id)?,
                };
                r.told[at] = true;
                if let Some(text) = text {
                    r.graph.nodes[at].text = text;
                }
                let shape = match kind.as_str() {
                    "choice" => Shape::Diamond,
                    "fork" | "join" => Shape::Bar,
                    _ if opens => Shape::Group,
                    _ => r.graph.nodes[at].shape,
                };
                r.graph.nodes[at].shape = shape;
                if matches!(shape, Shape::Diamond | Shape::Bar) {
                    r.graph.nodes[at].text.clear();
                }
                if opens {
                    if r.inside.len() >= MOST_DEEP || r.inside.iter().any(|(g, _)| *g == at) {
                        return refused("its boxes are nested too deep");
                    }
                    r.inside.push((at, r.region));
                    r.region = 0;
                }
            }
            _ => statement(&mut r, line)?,
        }
    }
    if !r.inside.is_empty() {
        return refused("a { is never closed");
    }
    for (id, class) in asked {
        if let Some(at) = r.ids.get(&id) {
            r.later.push((*at, class));
        }
    }
    for (at, class) in std::mem::take(&mut r.later) {
        r.graph.nodes[at].paint = classes.on(&class, r.graph.nodes[at].paint);
    }
    for (id, css) in styled {
        if let Some(at) = r.ids.get(&id) {
            r.graph.nodes[*at].paint = classes.styled(&css, r.graph.nodes[*at].paint);
        }
    }
    if r.graph.nodes.is_empty() {
        return refused("it has no states");
    }
    Ok(r.graph)
}

fn statement(r: &mut Reader, line: &str) -> Read<()> {
    if let Some((from, rest)) = line.split_once("-->") {
        let (to, text) = colon(rest).unwrap_or((rest, ""));
        let from = r.end(from, true)?;
        let to = r.end(to, false)?;
        let tips = (Tip::None, Tip::Arrow);
        return r.edge(Edge { from, to, text: said(text), tips, ..Edge::default() });
    }
    if let Some((id, text)) = colon(line) {
        let at = r.state(id)?;
        let text = said(text);
        let node = &mut r.graph.nodes[at];
        // A state's second line is more about it, not another name.
        match r.told[at] && node.shape != Shape::Group {
            true => node.text = format!("{}\n{text}", node.text),
            false => node.text = text,
        }
        r.told[at] = true;
        return Ok(());
    }
    r.state(line).map(drop).map_err(|_| Refused(format!("“{}” could not be read", short(line))))
}
