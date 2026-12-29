//! This repository's own framework packs (`.murdock/frameworks/`), and the two ways their chains
//! go that no other repository's test has: from a route to the calls that ask for it in another
//! language, and through functions called by their module.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use murdock_core::git::Git;
use murdock_core::intel::entrypoints::sight::{self, Role, compare};
use murdock_core::intel::entrypoints::{Door, doors_in_file, entrypoints};
use murdock_core::intel::reach_labels::{self, ALWAYS};
use murdock_core::intel::{framework, impact::impact, index::Index, rows};
use support::reach::{self, commits_all};
use support::tool::{files_of, files_under, write};
use support::{repo, sh};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// What the contract says the daemon answers is what the pack reads from the code, and the phone
/// asks for nothing else: a route or a call written some new way fails here, not in a review.
#[test]
fn the_daemon_pack_reads_every_route_of_the_contract() {
    let root = root();
    let text = std::fs::read_to_string(root.join("testdata/contract/next.json")).unwrap();
    let contract: serde_json::Value = serde_json::from_str(&text).unwrap();
    let said: BTreeMap<String, String> = contract["asks"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(path, ask)| (path.clone(), ask.as_str().unwrap().split(' ').next().unwrap().to_string()))
        .collect();

    let packs = framework::load(&root);
    let lines = |path: &str| doors_in_file(&root, path, &packs).unwrap();
    let read: BTreeMap<String, String> =
        ["crates/core/src/remote/server.rs", "crates/core/src/remote/phone/mod.rs"]
            .into_iter()
            .flat_map(lines)
            .filter(|l| l.starts_with("route "))
            .map(|l| {
                let words: Vec<&str> = l.split_whitespace().collect();
                (words[3].to_string(), words[2].to_string())
            })
            .collect();
    // Two answer bytes and the window's own question: not the contract's, which is of what phones read.
    let beside = ["/v1/picture", "/v1/usage"];
    assert_eq!(read.keys().filter(|p| beside.contains(&p.as_str())).count(), beside.len());
    let read: BTreeMap<String, String> =
        read.into_iter().filter(|(p, _)| !beside.contains(&p.as_str())).collect();
    assert_eq!(read, said);

    let mut sources = Vec::new();
    sources.extend(files_under(&root.join("apps/mobile/src")));
    let asked: BTreeSet<String> = sources
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "ts" || e == "tsx"))
        .flat_map(|p| lines(p.strip_prefix(&root).unwrap().to_str().unwrap()))
        .filter_map(|l| l.strip_prefix("client ")?.split_whitespace().nth(2).map(str::to_string))
        .map(|p| p.split("${").next().unwrap().to_string())
        .map(|p| if p.starts_with('/') { p } else { format!("/v1/{p}") })
        .collect();
    let unknown: Vec<&String> =
        asked.iter().filter(|p| !said.contains_key(*p) && !beside.contains(&p.as_str())).collect();
    assert!(unknown.is_empty(), "the phone asks for what is not in the contract: {unknown:?}");
    let written = |p: &str| ["/v1/act", "/v1/plan", "/v1/change", "/v1/comment"].contains(&p);
    assert_eq!(asked.iter().filter(|p| written(p)).count(), 4, "{asked:?}");
}

/// What `reach check` says of this checkout first: a tidy-up that hides a door or a call from our packs fails here.
#[test]
fn our_packs_lost_nothing_the_code_still_has() {
    let git = Git::open(&root()).unwrap();
    // A clone with one commit has nothing to compare with.
    let Ok((base, _)) = sight::base(&git) else { return };
    let gaps = reach_labels::load(git.root(), ALWAYS).unwrap();
    let mut lost = compare(&git, &base).unwrap().lost;
    lost.retain(|l| gaps.gap(&l.item.label, &l.item.path).is_none());
    assert!(lost.is_empty(), "`murdock reach check` says what to do about these: {lost:#?}");
}

/// Our phone app, the daemon's routes and the pack over both, with `edit` made to the app's files.
fn tidied(edit: impl Fn(&str, String) -> String) -> (sight::Sight, sight::Sight) {
    let (_tmp, work, git) = repo();
    let mut copied = Vec::new();
    for dir in ["apps/mobile/src", ".murdock/frameworks/daemon", ".murdock/frameworks/phone"] {
        copied.extend(files_under(&root().join(dir)));
    }
    for file in ["apps/mobile/package.json", "crates/core/Cargo.toml", "crates/core/src/remote/server.rs"] {
        copied.push(root().join(file));
    }
    copied.push(root().join("crates/core/src/remote/phone/mod.rs"));
    let copied: Vec<String> =
        copied.iter().map(|p| p.strip_prefix(root()).unwrap().to_str().unwrap().to_string()).collect();
    for path in &copied {
        std::fs::create_dir_all(work.join(path).parent().unwrap()).unwrap();
        std::fs::copy(root().join(path), work.join(path)).unwrap();
    }
    commits_all(&work);
    let before = compare(&git, "HEAD").unwrap();
    let mut edited = 0;
    for path in copied.iter().filter(|p| p.starts_with("apps/mobile/src/") && p.contains(".ts")) {
        let text = std::fs::read_to_string(work.join(path)).unwrap();
        let new = edit(path, text.clone());
        edited += usize::from(new != text);
        std::fs::write(work.join(path), new).unwrap();
    }
    assert!(edited > 0, "the edit found nothing to change");
    (before, compare(&git, "HEAD").unwrap())
}

#[test]
fn a_hook_with_another_name_is_an_alarm_for_every_call_it_hid() {
    let (before, after) = tidied(|_, text| text.replace("useRead", "useLoad"));
    assert_eq!((before.lost.len(), before.gone.len()), (0, 0));
    let (was, now) = after.counts["route"];
    assert!(now.calls < was.calls && now.asked < was.asked && now.doors == was.doors, "{was:?} {now:?}");
    assert_eq!(after.lost.len(), was.calls - now.calls);
    assert!(after.lost.iter().all(|l| l.item.role == Role::Call));
    assert_eq!(after.gone, []);
}

#[test]
fn a_path_moved_into_a_constant_is_an_alarm_that_names_the_call() {
    let (_, after) = tidied(|path, text| match path.ends_with("app/artifacts.tsx") {
        true => text.replacen(
            "const { press } = useWriteHere('/v1/artifact/remove',",
            "const removePath = '/v1/artifact/remove';\n  const { press } = useWriteHere(removePath,",
            1,
        ),
        false => text,
    });
    let lost: Vec<(&str, &str)> =
        after.lost.iter().map(|l| (l.item.label.as_str(), l.item.path.as_str())).collect();
    assert_eq!(lost, [("call route /v1/artifact/remove", "apps/mobile/src/app/artifacts.tsx")]);
}

/// The window's pages, links and clocks are told by name: one renamed is renamed in the pack.
#[test]
fn the_window_pack_names_functions_that_are_there() {
    let root = root();
    let packs = framework::load(&root);
    let mut sources = vec![root.join("crates/desktop/src/main.rs")];
    sources.extend(files_under(&root.join("crates/desktop/src/app")));
    let found: BTreeSet<String> = sources
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "rs"))
        .flat_map(|p| doors_in_file(&root, p.strip_prefix(&root).unwrap().to_str().unwrap(), &packs).unwrap())
        .flat_map(|l| l.split_whitespace().map(str::to_string).collect::<Vec<_>>())
        .collect();
    let window = packs.applied.iter().find(|a| a.framework.manifest.name == "window").unwrap();
    let lists = window.framework.queries["rust"].split("(#any-of? @name ").skip(1);
    let named: Vec<&str> =
        lists.flat_map(|l| l.split(')').next().unwrap().split('"').skip(1).step_by(2)).collect();
    assert!(named.len() > 30, "{named:?}");
    let gone: Vec<&&str> = named.iter().filter(|n| !found.contains(**n)).collect();
    assert!(gone.is_empty(), "no such function now: {gone:?}");
}

const FILES: &[(&str, &str)] = &[
    (".murdock/frameworks/own/framework.toml", "format = 1\nname = \"own\"\nversion = \"1.0.0\"\n"),
    (
        ".murdock/frameworks/own/rust.scm",
        "(match_arm pattern: (match_pattern . (string_literal) @path) (#set! verb \"GET\")) @door.route\n\
         (call_expression function: (identifier) @_f (#eq? @_f \"cmd\")\n  \
         arguments: (arguments . (string_literal) @path)) @door.command\n",
    ),
    (
        ".murdock/frameworks/own/typescript.scm",
        "(call_expression function: (identifier) @_f (#eq? @_f \"ask\")\n  \
         arguments: (arguments . [(string) (template_string)] @path)) @client.route\n\
         (call_expression function: (identifier) @_f (#eq? @_f \"send\")\n  \
         arguments: (arguments . (string) @path) (#set! verb \"POST\")) @client.route\n\
         (function_declaration name: (identifier) @name (#match? @name \"^show\")) @door.screen\n",
    ),
    // `act::act` is a child of this module, under the name of the module itself.
    (
        "src/phone/mod.rs",
        "mod act;\nmod read;\nuse crate::plan::Plan;\n\npub fn answer(path: &str) -> String {\n    \
         match path {\n        \"/v1/act\" => act::act(),\n        \"/v1/read/{id}\" => read::home(),\n        \
         \"/v1/plan\" => shown(Plan {}),\n        _ => String::new(),\n    }\n}\n",
    ),
    // `fold` is a local here too, and no less the module in `fold::plan`.
    (
        "src/phone/act.rs",
        "use crate::stack::{self, fold};\n\npub fn act() -> String {\n    let fold_at = Start::new();\n    \
         let Some(fold) = fold_at.way() else { return fold::plan() };\n    fold::plan() + fold\n}\n",
    ),
    ("src/phone/read.rs", "pub fn home() -> String {\n    String::new()\n}\n"),
    ("src/stack/fold.rs", "pub struct Plan;\n\npub fn plan() -> String {\n    \"a\".into()\n}\n"),
    (
        "src/plan.rs",
        "pub struct Plan;\n\nimpl Plan {\n    pub fn new() -> Plan {\n        let a = 1;\n        Plan\n    }\n}\n",
    ),
    // One `use` brings in this `Plan` and the file of the other.
    (
        "src/cli/mod.rs",
        "mod safe;\nuse crate::{plan::Plan, stack::fold};\n\nconst ALL: &[Command] = &[\n    \
         cmd(\"undo\", safe::undo),\n    cmd(\"say\", say),\n];\n\nfn say() {\n    fold::other(Plan::new(), String::from(1));\n}\n",
    ),
    ("src/cli/safe.rs", "pub fn undo() {\n    crate::stack::deed::done();\n}\n"),
    (
        "src/stack/deed.rs",
        "pub fn done() {\n    let a = 1;\n}\n\npub enum From {\n    Here,\n}\n\nimpl From<Id> for String {\n    fn from(id: Id) -> String {\n        \
         id.0\n    }\n}\n",
    ),
    ("app/send.ts", "export function showSend() {\n  return send('/v1/act');\n}\n"),
    ("app/confirm.ts", "export function showConfirm() {\n  return ask(`/v1/act${query({ a: 1 })}`);\n}\n"),
    ("app/home.ts", "export function showHome() {\n  return ask(`/v1/read/${id}`);\n}\n"),
    ("app/none.ts", "export function showNone() {\n  return ask('/v1/actor');\n}\n"),
];

fn reached(path: &str, from: &str, to: &str) -> Vec<String> {
    let mut labels: Vec<String> = walked(path, from, to).into_iter().map(|d| d.label).collect();
    labels.sort();
    labels
}

fn walked(path: &str, from: &str, to: &str) -> Vec<Door> {
    let (_tmp, work, git) = repo();
    files_of(&work, FILES);
    commits_all(&work);
    let text = std::fs::read_to_string(work.join(path)).unwrap();
    assert!(text.contains(from));
    write(&work, path, text.replacen(from, to, 1));
    reach::reached(&work, &git, &framework::load(&work)).doors
}

/// A route and the screens that ask for it are one row, whether the change goes through the route,
/// edits it, or takes it away.
#[test]
fn a_route_and_who_asks_for_it_are_one_row() {
    let row = |path: &str, from: &str, to: &str| {
        let doors = walked(path, from, to);
        let of = |r: &rows::Row| r.doors.iter().map(|&i| doors[i].label.clone()).collect::<Vec<_>>();
        rows::rows(&doors).iter().map(|r| (r.route, r.left_behind, of(r))).collect::<Vec<_>>()
    };
    let one = |gone: bool, labels: &[&str]| (true, gone, labels.iter().map(|l| l.to_string()).collect());
    let act: Vec<(bool, bool, Vec<String>)> = vec![one(false, &["GET /v1/act", "screen showConfirm"])];
    assert_eq!(row("src/stack/fold.rs", "\"a\"", "\"b\""), act);
    assert_eq!(row("src/phone/mod.rs", "=> act::act()", "=> act::act(1)"), act);
    let gone = row("src/phone/mod.rs", "\"/v1/act\"", "\"/v1/do\"");
    assert!(gone[0].1 && gone[0].2.contains(&"screen showConfirm".to_string()), "{gone:?}");
}

#[test]
fn a_change_goes_through_modules_to_the_route_and_on_to_who_asks_for_it() {
    assert_eq!(reached("src/stack/fold.rs", "\"a\"", "\"b\""), ["GET /v1/act", "screen showConfirm"]);
    // A path with a value in it asks for the route that takes one.
    assert_eq!(
        reached("src/phone/read.rs", "String::new()", "\"b\".into()"),
        ["GET /v1/read/{id}", "screen showHome"]
    );
    // A handler handed on by its module, which calls by a path no `use` says.
    assert_eq!(reached("src/stack/deed.rs", "a = 1", "a = 2"), ["command undo"]);
    // What it makes of a library's type is not every making of one.
    assert_eq!(reached("src/stack/deed.rs", "id.0", "id.1"), Vec::<String>::new());
}

#[test]
fn a_type_of_the_same_name_that_the_caller_imports_from_elsewhere_is_not_this_one() {
    assert_eq!(reached("src/stack/fold.rs", "struct Plan;", "struct Plan(u8);"), Vec::<String>::new());
    assert_eq!(reached("src/plan.rs", "struct Plan;", "struct Plan(u8);"), ["GET /v1/plan"]);
    assert_eq!(reached("src/plan.rs", "a = 1", "a = 2"), ["command say"]);
}

/// A route that is taken away or renamed names everybody who still asks for it, each chain ending at
/// the route that is gone. One the change answers elsewhere, or asks for by its new name, is not left.
#[test]
fn a_route_taken_away_names_who_still_asks_for_it() {
    let gone = |from: &str, to: &str| reached("src/phone/mod.rs", from, to);
    assert_eq!(
        gone("\"/v1/act\" =>", "\"/v1/do\" =>"),
        ["GET /v1/act  (removed)", "GET /v1/do", "screen showConfirm"]
    );
    assert_eq!(
        gone("        \"/v1/act\" => act::act(),\n", ""),
        ["GET /v1/act  (removed)", "screen showConfirm"]
    );
    // Its value has another name: the same calls still reach it.
    assert_eq!(
        gone("\"/v1/read/{id}\"", "\"/v1/read/{key}\""),
        ["GET /v1/read/{id}  (removed)", "GET /v1/read/{key}", "screen showHome"]
    );
}

/// The file and text of each break of the route `path`, which the module `routes` of `phone` answers.
type Break = fn(phone: &Path, routes: &str, path: &str) -> Option<(String, String)>;

fn renamed(_: &Path, routes: &str, path: &str) -> Option<(String, String)> {
    Some(("mod.rs".into(), routes.replace(&format!("\"{path}\""), &format!("\"{path}x\""))))
}

/// The first `module::handler(` of what the route answers, with a line more in it.
fn handler_edited(phone: &Path, routes: &str, path: &str) -> Option<(String, String)> {
    routes.split(&format!("\"{path}\" =>")).skip(1).find_map(|answer| {
        let answer = &answer[..answer.find("\n            \"/v1/").unwrap_or(answer.len())];
        answer.split("::").zip(answer.split("::").skip(1)).find_map(|(before, after)| {
            let word = |c: char| !(c.is_alphanumeric() || c == '_');
            let file = format!("{}.rs", before.rsplit(word).next()?);
            let text = std::fs::read_to_string(phone.join(&file)).ok()?;
            let at = text.find(&format!("fn {}", after.split_inclusive(['(', '<']).next()?))?;
            let body = at + text[at..].find("{\n")? + 2;
            Some((file, format!("{}    let _ = 1;\n{}", &text[..body], &text[body..])))
        })
    })
}

/// Each route of the daemon broken by itself, in a copy of the code as it is: every phone screen
/// that writes its path to read or to send is named, whatever the packs' own queries make of it. A
/// way of asking they do not know fails here. `at_least` so many breaks could be made.
fn every_screen_is_named(break_it: Break, at_least: usize) {
    let (_tmp, work, git) = repo();
    let phone = work.join("crates/core/src/remote/phone");
    let mut sources = vec![root().join("apps/mobile/package.json"), root().join("crates/core/Cargo.toml")];
    for dir in [".murdock/frameworks", "crates/core/src/remote/phone", "apps/mobile/src"] {
        sources.extend(files_under(&root().join(dir)));
    }
    let mut screens: Vec<(String, String)> = Vec::new();
    for from in sources {
        let path = from.strip_prefix(root()).unwrap().to_str().unwrap().to_string();
        std::fs::create_dir_all(work.join(&path).parent().unwrap()).unwrap();
        std::fs::copy(&from, work.join(&path)).unwrap();
        if path.starts_with("apps/mobile/src/app/") && !path.ends_with("/_layout.tsx") {
            // What a screen tells the cache of a route is no asking for it.
            let text = std::fs::read_to_string(&from).unwrap();
            screens.push((
                path,
                text.lines().filter(|l| !l.contains("touched(")).collect::<Vec<_>>().join("\n"),
            ));
        }
    }
    commits_all(&work);
    let packs = framework::load(&work);
    let routes = std::fs::read_to_string(phone.join("mod.rs")).unwrap();
    let paths: BTreeSet<&str> = routes.split('"').filter(|p| p.starts_with("/v1/")).collect();
    let (mut breaks, mut missed) = (0, Vec::new());
    for path in paths {
        let short = path.trim_start_matches("/v1/");
        let written = [format!("'{path}"), format!("`{path}"), format!("about('{short}")];
        let asks = |text: &str| {
            let ends = |rest: &str| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '/');
            written.iter().any(|w| text.match_indices(w.as_str()).any(|(i, _)| ends(&text[i + w.len()..])))
        };
        let wanted: Vec<&String> = screens.iter().filter(|(_, t)| asks(t)).map(|(p, _)| p).collect();
        let Some((file, broken)) = break_it(&phone, &routes, path).filter(|_| !wanted.is_empty()) else {
            continue;
        };
        let whole = std::fs::read_to_string(phone.join(&file)).unwrap();
        std::fs::write(phone.join(&file), broken).unwrap();
        sh(&work, &["add", "-A"]);
        let index = Index::build(&git).unwrap();
        let diff = git.diff_staged().unwrap();
        let found = impact(&git, &diff, None, &index);
        let walk = entrypoints(&index, &git, None, &diff, &found.touched, &packs);
        std::fs::write(phone.join(&file), whole).unwrap();
        let named = |s: &str| walk.doors.iter().any(|d| d.path == s);
        breaks += 1;
        missed.extend(wanted.iter().filter(|s| !named(s)).map(|s| format!("{path}: {s}")));
    }
    assert!(breaks >= at_least, "only {breaks} routes could be broken");
    assert!(missed.is_empty(), "{missed:#?}");
}

#[test]
fn a_route_given_another_path_names_every_screen_that_writes_it() {
    every_screen_is_named(renamed, 20);
}

#[test]
fn a_route_whose_handler_changes_names_every_screen_that_writes_its_path() {
    every_screen_is_named(handler_edited, 15);
}
