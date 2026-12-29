use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

use super::super::phone::wire;
use super::super::{api, phone, routes};
use super::table::Route;

fn fallback() -> Value {
    json!({
        "Tone": "warn",
        "RunState": "unknown",
        "FileStatus": "modified",
        "KeptFileKind": "file",
    })
}

const HIDES: &[&str] = &["OpKind"];

const CLOSED: &[&str] = &["VerdictKind", "ChangeState", "Side", "Scope"];

pub type Shapes = Map<String, Value>;

pub fn table() -> Vec<Route> {
    phone::routes::table().into_iter().chain(routes::table()).collect()
}

pub fn contract() -> Value {
    let shapes: Shapes =
        wire::declarations().iter().chain(&api::declarations()).map(|d| declaration(d)).collect();
    let mut asks = Map::new();
    let mut answers = Map::new();
    let mut sends = Map::new();
    for r in table() {
        asks.insert(r.path.into(), format!("{} {}", r.method, r.asks).trim().into());
        answers.insert(r.path.into(), field(&r.heard.name).into());
        if let Some(sent) = r.sent {
            sends.insert(r.path.into(), field(&sent.name).into());
        }
    }
    sorted(
        &json!({ "asks": asks, "answers": answers, "sends": sends, "shapes": shapes, "fallback": fallback(), "hides": HIDES }),
    )
}

/// By name all the way down: whether a map keeps its order is up to what else is in the build
/// (serde_json's `preserve_order`), and the files are to be the same in every one.
pub fn sorted(v: &Value) -> Value {
    match v {
        Value::Object(o) => {
            let by_name: BTreeMap<_, _> = o.iter().map(|(k, v)| (k, sorted(v))).collect();
            Value::Object(by_name.into_iter().map(|(k, v)| (k.clone(), v)).collect())
        }
        Value::Array(a) => a.iter().map(sorted).collect(),
        _ => v.clone(),
    }
}

pub fn closed(name: &str) -> bool {
    CLOSED.contains(&name)
}

pub fn misfits(c: &Value) -> Vec<&String> {
    let fits = |name: &String, v: &Value| match &c["shapes"][name] {
        Value::Array(words) => words.contains(v),
        variants => v["type"].as_str().and_then(|t| variants[t].as_object()).is_some_and(|fields| {
            v.as_object().unwrap().len() == fields.len() + 1
                && fields.iter().all(|(f, of)| v[f].is_string() && *of == "string")
        }),
    };
    c["fallback"].as_object().unwrap().iter().filter(|(n, v)| !fits(n, v)).map(|(n, _)| n).collect()
}

pub fn undecided(c: &Value) -> Vec<String> {
    let mut seen = BTreeSet::new();
    for of in c["answers"].as_object().unwrap().values() {
        reach(&c["shapes"], split(of.as_str().unwrap()).0, &mut seen);
    }
    seen.into_iter()
        .filter(|n| {
            let s = &c["shapes"][n];
            (s.is_array() || is_tagged(s))
                && c["fallback"].get(n).is_none()
                && !HIDES.contains(&n.as_str())
                && !closed(n)
        })
        .collect()
}

fn reach(shapes: &Value, name: &str, seen: &mut BTreeSet<String>) {
    if shapes.get(name).is_none() || !seen.insert(name.into()) {
        return;
    }
    let mut of = vec![&shapes[name]];
    while let Some(v) = of.pop() {
        match v {
            Value::String(field) => reach(shapes, split(field).0, seen),
            Value::Object(fields) => of.extend(fields.values()),
            _ => {}
        }
    }
}

pub fn is_tagged(shape: &Value) -> bool {
    shape.as_object().is_some_and(|o| o.values().any(Value::is_object))
}

pub const LIST: &str = "[]";
pub const OR_NULL: char = '?';
pub const OR_LEFT_OUT: char = '~';
pub const NOT_IN_EVERY_RELEASE: char = '+';

pub fn split(field: &str) -> (&str, &str) {
    field.split_at(field.find(['[', OR_NULL, OR_LEFT_OUT, NOT_IN_EVERY_RELEASE]).unwrap_or(field.len()))
}

fn declaration(text: &str) -> (String, Value) {
    let mut text = text.to_string();
    while let Some(a) = text.find("/**") {
        let b = text[a..].find("*/").expect("a comment ends") + a + 2;
        text.replace_range(a..b, "");
    }
    let (name, body) = text
        .trim()
        .trim_end_matches(';')
        .strip_prefix("type ")
        .and_then(|t| t.split_once('='))
        .unwrap_or_else(|| panic!("not a type: {text}"));
    let parts = cut(body, '|');
    let shape = if parts.iter().all(|p| word(p).is_some()) {
        Value::Array(parts.iter().map(|p| word(p).unwrap().into()).collect())
    } else if parts.iter().all(|p| p.replace(' ', "").starts_with("{\"type\":")) {
        let variants = parts.iter().map(|p| {
            let mut fields = fields(p);
            let tag = fields.remove("\"type\"").expect("a variant has a type");
            (word(tag.as_str().unwrap()).expect("a type is a word").to_string(), Value::Object(fields))
        });
        Value::Object(variants.collect())
    } else {
        assert!(parts.len() == 1 && parts[0].starts_with('{'), "cannot read this type yet: {text}");
        Value::Object(fields(&parts[0]))
    };
    (name.trim().into(), shape)
}

fn fields(body: &str) -> Map<String, Value> {
    let inner = body.trim().strip_prefix('{').and_then(|b| b.strip_suffix('}')).expect("fields in braces");
    cut(inner, ',')
        .iter()
        .map(|f| {
            let (name, of) = f.split_once(':').unwrap_or_else(|| panic!("not a field: {f}"));
            match (name.trim(), of.trim()) {
                ("\"type\"", tag) => ("\"type\"".to_string(), tag.into()),
                (name, of) => match name.strip_suffix('?') {
                    Some(name) => (name.into(), format!("{}{OR_LEFT_OUT}", field(of)).into()),
                    None => (name.into(), field(of).into()),
                },
            }
        })
        .collect()
}

fn field(of: &str) -> String {
    let parts = cut(of, '|');
    match &parts[..] {
        [one] => match one.strip_prefix("Array<").and_then(|a| a.strip_suffix('>')) {
            Some(inner) => {
                let inner = field(inner);
                assert!(!inner.ends_with(OR_NULL), "a list of maybes is not read: {of}");
                format!("{inner}{LIST}")
            }
            None => {
                assert!(one.chars().all(|c| c.is_ascii_alphanumeric()), "cannot read this field yet: {of}");
                one.clone()
            }
        },
        [one, null] if null == "null" => format!("{}{OR_NULL}", field(one)),
        _ => panic!("cannot read this field yet: {of}"),
    }
}

fn word(s: &str) -> Option<&str> {
    s.trim().strip_prefix('"')?.strip_suffix('"').filter(|w| !w.contains('"'))
}

fn cut(text: &str, at: char) -> Vec<String> {
    let (mut out, mut depth) = (vec![String::new()], 0);
    for c in text.chars() {
        match c {
            '{' | '<' => depth += 1,
            '}' | '>' => depth -= 1,
            _ if c == at && depth == 0 => {
                out.push(String::new());
                continue;
            }
            _ => {}
        }
        out.last_mut().unwrap().push(c);
    }
    out.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

pub fn samples(c: &Value) -> Value {
    let mut out = BTreeMap::new();
    for of in ["answers", "sends"].iter().flat_map(|k| c[k].as_object().unwrap().values()) {
        let of = of.as_str().unwrap();
        let mut all = vec![sample(&c["shapes"], of, None, "")];
        let mut seen = BTreeSet::new();
        reach(&c["shapes"], split(of).0, &mut seen);
        let most = |n: &String| match &c["shapes"][n] {
            Value::Array(words) => words.len(),
            s if is_tagged(s) => s.as_object().unwrap().len(),
            _ => 1,
        };
        let turns = seen.iter().map(most).max().unwrap_or(1);
        all.extend((0..turns).map(|n| sample(&c["shapes"], of, Some(n), "")));
        out.insert(of.to_string(), all);
    }
    json!(out)
}

fn sample(shapes: &Value, field: &str, turn: Option<usize>, called: &str) -> Value {
    let (name, how) = split(field);
    if how.contains(OR_NULL) && turn.is_none() {
        return Value::Null;
    }
    let lists = how.matches(LIST).count();
    if lists > 0 && turn.is_none() {
        return json!([]);
    }
    let one = match (name, &shapes[name]) {
        ("string", _) => if turn.is_some() { format!("{called} é🐕") } else { String::new() }.into(),
        ("number", _) => turn.map_or(0, |n| n + 1).into(),
        ("boolean", _) => turn.is_some().into(),
        ("Words", _) => {
            if turn.is_some() {
                json!({ "k": "v" })
            } else {
                json!({})
            }
        }
        (_, Value::Array(words)) => words[turn.unwrap_or(0) % words.len()].clone(),
        (_, shape) if is_tagged(shape) => {
            let (tag, fields) = shape
                .as_object()
                .unwrap()
                .iter()
                .nth(turn.unwrap_or(0) % shape.as_object().unwrap().len())
                .unwrap();
            let mut v = filled(shapes, fields, turn);
            v.insert("type".into(), tag.as_str().into());
            Value::Object(v)
        }
        (_, Value::Object(_)) => Value::Object(filled(shapes, &shapes[name], turn)),
        _ => panic!("{name} crosses and is not in wire.rs"),
    };
    (0..lists).fold(one, |v, _| json!([v]))
}

fn filled(shapes: &Value, fields: &Value, turn: Option<usize>) -> Map<String, Value> {
    fields
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, f)| (k, f.as_str().unwrap()))
        .filter(|(_, f)| turn.is_some() || !f.contains(OR_LEFT_OUT))
        .map(|(k, f)| (k.clone(), sample(shapes, f, turn, k)))
        .collect()
}
