use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::super::phone::wire;
use super::kept::{Drift, drift};
use super::shapes::{self, LIST, NOT_IN_EVERY_RELEASE, OR_LEFT_OUT, OR_NULL, split, table};
use super::{Behind, behind, routes};

const REPLACED: &[&str] = &[];

struct Offer {
    asked: &'static str,
    told_by: &'static str,
}

const OFFERED: &[Offer] = &[];

const HELP: &str = "\nSomebody runs the older one. Add beside what is there instead of changing it, or make it \
                    a new route (`/v2/…`) and name the old one in REPLACED: docs/contract.md";

fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

fn releases() -> Vec<(String, Value)> {
    let mut all: Vec<(String, Value)> = std::fs::read_dir(repo("testdata/contract"))
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json") && p.file_stem().unwrap() != "next")
        .map(|p| {
            let text = std::fs::read_to_string(&p).unwrap();
            (p.file_stem().unwrap().to_string_lossy().into(), serde_json::from_str(&text).unwrap())
        })
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

fn marked(mut c: Value, kept: &[(String, Value)]) -> Value {
    for (_, old) in kept {
        for (of, f) in drift(old, &c, REPLACED).later {
            let holder = match of.split_once('.') {
                Some((of, variant)) => &mut c["shapes"][of][variant],
                None => &mut c["shapes"][&of],
            };
            let s = holder[&f].as_str().unwrap().to_string();
            if !s.ends_with(NOT_IN_EVERY_RELEASE) {
                holder[&f] = format!("{s}{NOT_IN_EVERY_RELEASE}").into();
            }
        }
    }
    c
}

fn now() -> Value {
    marked(shapes::contract(), &releases())
}

fn written(v: &Value) -> String {
    let v = &shapes::sorted(v);
    let mut out = String::from("{\n");
    let top = v.as_object().unwrap();
    for (i, (k, v)) in top.iter().enumerate() {
        out.push_str(&format!("  {}: ", json!(k)));
        match v {
            Value::Object(o) => {
                out.push_str("{\n");
                for (j, (k, v)) in o.iter().enumerate() {
                    let comma = if j + 1 < o.len() { "," } else { "" };
                    match v.as_array().filter(|a| a.iter().any(|x| !x.is_string())) {
                        Some(a) => {
                            let rows: Vec<String> = a.iter().map(|x| format!("      {x}")).collect();
                            out.push_str(&format!(
                                "    {}: [\n{}\n    ]{comma}\n",
                                json!(k),
                                rows.join(",\n")
                            ));
                        }
                        None => out.push_str(&format!("    {}: {v}{comma}\n", json!(k))),
                    }
                }
                out.push_str("  }");
            }
            _ => out.push_str(&v.to_string()),
        }
        out.push_str(if i + 1 < top.len() { ",\n" } else { "\n" });
    }
    out.push_str("}\n");
    out
}

#[test]
fn the_app_and_the_kept_files_are_written_from_this_source() {
    const FROM: &str = "// Written from crates/core/src/remote/phone/ by `just mobile-types`. Do not edit.\n";
    let mut types = String::from(FROM);
    for d in wire::declarations() {
        types.push_str("\nexport ");
        for line in d.lines() {
            types.push_str(line.trim_end());
            types.push('\n');
        }
    }
    types.push_str("\n/** What each write sends, and what it hears. */\nexport type Writes = {\n");
    for r in crate::remote::phone::routes::table() {
        if let Some(sent) = r.sent {
            types.push_str(&format!("{:?}: {{ sends: {}, hears: {}, }},\n", r.path, sent.name, r.heard.name));
        }
    }
    types.push_str("};\n");
    let now = now();
    let shapes = format!(
        "{FROM}import type {{ Contract }} from './fit.ts';\n\nexport const contract: Contract = {};\n",
        written(&now).trim_end()
    );
    let mut next = now.clone();
    next["samples"] = shapes::samples(&now);
    let next = written(&next);
    let files = [
        ("apps/mobile/src/api/types.ts", types),
        ("apps/mobile/src/api/shapes.ts", shapes),
        ("testdata/contract/next.json", next.clone()),
    ];
    if std::env::var_os("MURDOCK_BLESS").is_some() {
        for (path, text) in &files {
            std::fs::write(repo(path), text).unwrap();
        }
        if let Some(name) = std::env::var("MURDOCK_KEEP").ok().filter(|n| !n.is_empty()) {
            let path = repo(&format!("testdata/contract/{name}.json"));
            assert!(!path.exists(), "{name} is kept already; delete its file first if it never went out");
            std::fs::write(path, next).unwrap();
        }
        return;
    }
    for (path, text) in &files {
        let have = std::fs::read_to_string(repo(path)).unwrap_or_default();
        assert!(have == *text, "{path} is out of date; `just mobile-types` rewrites it");
    }
}

#[test]
fn every_word_a_phone_may_not_know_has_an_answer() {
    let open = shapes::undecided(&now());
    assert!(open.is_empty(), "{open:?}: say in contract/shapes.rs what an older phone does with a new one");
    let odd = now();
    assert!(
        shapes::misfits(&odd).is_empty(),
        "{:?}: the fallback in contract/shapes.rs is not one of its type",
        shapes::misfits(&odd)
    );
    let now = now();
    for (name, shape) in now["shapes"].as_object().unwrap() {
        for (f, of) in shape.as_object().into_iter().flatten().filter_map(|(f, of)| Some((f, of.as_str()?))) {
            let (word, how) = split(of);
            let closed = now["shapes"][word].is_array() && now["fallback"].get(word).is_none();
            assert!(
                !(how == NOT_IN_EVERY_RELEASE.to_string() && closed),
                "{name}.{f} is new and an older computer leaves it out: make it an Option"
            );
        }
    }
}

fn whole(v: Value) -> Value {
    match v {
        Value::Array(of) => of.into_iter().map(whole).collect(),
        Value::Object(of) => Value::Object(of.into_iter().map(|(k, v)| (k, whole(v))).collect()),
        Value::Number(n) if n.is_f64() && n.as_f64().is_some_and(|f| f.fract() == 0.0 && f >= 0.0) => {
            (n.as_f64().unwrap_or_default() as u64).into()
        }
        v => v,
    }
}

#[test]
fn the_daemon_reads_and_writes_every_sample_as_it_stands() {
    let samples = shapes::samples(&now());
    for r in table() {
        for t in r.sent.iter().chain([&r.heard]) {
            let name = t.name.replace("Array<", "").replace('>', "[]");
            for s in samples[&name].as_array().unwrap() {
                assert_eq!((t.through)(s).map(whole).as_ref(), Ok(s), "{} {name}", r.path);
            }
        }
    }
}

#[test]
fn every_kept_release_still_works_with_this_one() {
    let now = now();
    for (release, old) in releases() {
        let Drift { breaks, asked, later } = drift(&old, &now, REPLACED);
        assert!(breaks.is_empty(), "{release}:\n  {}{HELP}", breaks.join("\n  "));
        for r in table() {
            for (key, read) in [("sends", r.sent.as_ref()), ("answers", Some(&r.heard))] {
                let Some(of) = old[key].get(r.path).and_then(Value::as_str) else { continue };
                if key == "answers" && !super::super::routes::ROUTES.iter().any(|(_, p)| *p == r.path) {
                    continue;
                }
                for s in old["samples"][of].as_array().unwrap() {
                    if let Err(e) = (read.unwrap().through)(s) {
                        panic!("{release}: {} no longer reads {s}: {e}{HELP}", r.path);
                    }
                }
            }
        }
        for what in asked {
            let by = OFFERED.iter().find(|o| o.asked == what).map(|o| o.told_by);
            let there = by.is_some_and(|by| tells(&now, &later, &what, by));
            assert!(
                there,
                "{release} cannot be asked {what}, so whoever asks has to know. Name in OFFERED the field of \
                 an answer that says so, one {release} does not send: docs/contract.md"
            );
        }
    }
}

fn tells(now: &Value, later: &BTreeSet<(String, String)>, what: &str, by: &str) -> bool {
    let Some((of, f)) = by.rsplit_once('.') else { return false };
    let says = now["shapes"][of][f].as_str().map(|s| split(s).0);
    let its_word = what.split_once(':').is_some_and(|(word, _)| says == Some(word));
    says.is_some() && (its_word || later.contains(&(of.into(), f.into())))
}

#[test]
fn the_rule_sees_every_break_and_no_addition() {
    let c = shapes::contract();
    assert!(drift(&c, &c, &[]).breaks.is_empty());
    let mut used = 0;
    let whole = |c: &Value, key: &str| -> Vec<String> {
        c["shapes"]
            .as_object()
            .unwrap()
            .keys()
            .filter(|n| {
                let mut less = c.clone();
                less[if key == "answers" { "sends" } else { "answers" }] = json!({});
                less["shapes"].as_object_mut().unwrap().remove(*n);
                let mut only = c.clone();
                only[if key == "answers" { "sends" } else { "answers" }] = json!({});
                !drift(&only, &less, &[]).breaks.is_empty()
            })
            .cloned()
            .collect()
    };
    let (heard, sent) = (whole(&c, "answers"), whole(&c, "sends"));
    let mut check = |changed: Value, what: String, breaks: bool| {
        used += 1;
        assert_eq!(!drift(&c, &changed, &[]).breaks.is_empty(), breaks, "{what}");
    };
    for (name, shape) in c["shapes"].as_object().unwrap() {
        let (h, s) = (heard.contains(name), sent.contains(name));
        assert!(h || s, "{name} crosses on no route");
        if let Some(words) = shape.as_array() {
            let mut less = c.clone();
            less["shapes"][name].as_array_mut().unwrap().remove(0);
            check(less, format!("{name} without {}", words[0]), s);
            let mut more = c.clone();
            more["shapes"][name].as_array_mut().unwrap().push("brand_new".into());
            check(more, format!("{name} with a new word"), h && shapes::closed(name));
            continue;
        }
        let holders: Vec<Option<&String>> = match shapes::is_tagged(shape) {
            true => shape.as_object().unwrap().keys().map(Some).collect(),
            false => vec![None],
        };
        for variant in holders {
            let at = |c: &Value| -> Value {
                variant.map_or(c["shapes"][name].clone(), |v| c["shapes"][name][v].clone())
            };
            let put = |fields: Value| {
                let mut c = c.clone();
                match variant {
                    Some(v) => c["shapes"][name][v] = fields,
                    None => c["shapes"][name] = fields,
                }
                c
            };
            if let Some(v) = variant {
                let mut less = c.clone();
                less["shapes"][name].as_object_mut().unwrap().remove(v);
                check(less, format!("{name} without {v}"), s);
            }
            let mut more = at(&c);
            more["brand_new"] = "string".into();
            check(put(more), format!("{name} with a new field"), false);
            for (f, of) in at(&c).as_object().unwrap() {
                let of = of.as_str().unwrap();
                let mut less = at(&c);
                less.as_object_mut().unwrap().remove(f);
                check(put(less), format!("{name}.{f} gone"), true);
                let mut other = at(&c);
                other[f] = format!("{of}{LIST}").into();
                check(put(other), format!("{name}.{f} another type"), true);
                if !of.ends_with([OR_NULL, OR_LEFT_OUT]) {
                    let mut maybe = at(&c);
                    maybe[f] = format!("{of}{OR_NULL}").into();
                    check(put(maybe), format!("{name}.{f} may be null"), h);
                }
            }
        }
    }
    for key in ["answers", "sends"] {
        for route in c[key].as_object().unwrap().keys() {
            let mut less = c.clone();
            less[key].as_object_mut().unwrap().remove(route);
            let mut next = less.clone();
            next[key][route.replacen("/v1/", "/v2/", 1)] = c[key][route].clone();
            assert!(drift(&c, &next, &[route]).asked.is_empty(), "{route} was replaced");
            assert!(drift(&c, &less, &[route]).breaks.is_empty(), "{route} was replaced on purpose");
            check(less, format!("{route} gone"), true);
        }
    }
    for (route, asks) in c["asks"].as_object().unwrap() {
        let asks = asks.as_str().unwrap();
        let mut put = |now: String, breaks: bool| {
            let mut changed = c.clone();
            changed["asks"][route] = now.clone().into();
            check(changed, format!("{route}: {now}"), breaks);
        };
        put(format!("{asks} brand_new"), true);
        put(format!("{asks} brand_new?"), false);
        put(format!("PUT {asks}"), true);
        for a in asks.split(' ').skip(1) {
            put(asks.replace(&format!(" {a}"), ""), true);
            match a.strip_suffix('?') {
                Some(sure) => put(asks.replace(&format!(" {a}"), &format!(" {sure}")), true),
                None => put(asks.replace(&format!(" {a}"), &format!(" {a}?")), false),
            }
        }
    }
    assert!(used > 500, "{used}");
}

#[test]
fn a_field_newer_than_a_release_may_be_missing() {
    let mut old = shapes::contract();
    old["shapes"]["Can"].as_object_mut().unwrap().remove("edit");
    let c = marked(shapes::contract(), &[("old".into(), old.clone()), ("older".into(), old.clone())]);
    assert_eq!(c["shapes"]["Can"]["edit"], "boolean+");
    assert_eq!(c.to_string().matches(NOT_IN_EVERY_RELEASE).count(), 1);
    assert!(drift(&old, &c, &[]).breaks.is_empty(), "a mark is no change");
    old["sends"].as_object_mut().unwrap().remove("/v1/viewed");
    old["shapes"]["Edit"].as_object_mut().unwrap().remove("draft");
    old["shapes"]["CommentRequest"].as_object_mut().unwrap().remove("parent");
    old["shapes"]["ResolveRequest"]["thread"] = "number".into();
    let mut c = c;
    c["shapes"]["ResolveRequest"]["thread"] = "number?".into();
    let asks = old["asks"]["/v1/plan"].as_str().unwrap().replace(" head?", "");
    old["asks"]["/v1/plan"] = asks.into();
    let Drift { asked, later, breaks } = drift(&old, &c, &[]);
    assert!(breaks.is_empty(), "{breaks:?}");
    assert_eq!(
        asked.iter().collect::<Vec<_>>(),
        ["/v1/plan?head", "/v1/viewed", "CommentRequest.parent", "Edit:draft", "ResolveRequest.thread null"]
    );
    assert!(tells(&c, &later, "Edit:draft", "Can.edit"));
    assert!(!tells(&c, &later, "Edit:draft", "Can.comment"));
    assert!(tells(&c, &later, "OpKind:rebase", "OpButton.op"));
    assert!(!tells(&c, &later, "OpKind:rebase", "OpButton.label"));
}

#[test]
fn every_route_here_is_answered_as_it_is_asked() {
    let all = routes();
    for r in &all {
        let (n, name) = r.trim_start_matches("/v").split_once('/').unwrap();
        let newest = all
            .iter()
            .filter_map(|r| r.strip_suffix(name)?.strip_prefix("/v")?.strip_suffix('/')?.parse().ok());
        assert_eq!(behind(r, &all), None, "{r}");
        let next = newest.max().unwrap_or(n.parse::<u64>().unwrap()) + 1;
        assert_eq!(behind(&format!("/v{next}/{name}"), &all), Some(Behind::Computer), "{r}");
    }
}
