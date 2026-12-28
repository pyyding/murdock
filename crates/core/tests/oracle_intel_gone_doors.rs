//! Law: when a change takes a door away, the screens left behind are exactly those that ask for a
//! path a door answered before and none answers now. One renamed onto another path leaves its
//! callers behind; one carried to another file, or whose path a second door takes over, leaves
//! nobody.
//!
//! Source: found 2026-12-22: a route renamed at the daemon was listed as removed, and the
//! screen that still asked for it was not.
//! Domain: four routes, each registered by a call or by a decorator over a method, under a prefix
//! or none; six screens in another file, each asking for up to two of them; per route: kept,
//! edited, taken away, given another path (new, or one of the four), carried to another file; and a
//! file nobody touches that answers one of them too, or none, beside paths that are close.
//! Reference: `expected`, set arithmetic over the paths of both sides.
//! Production path: `intel::impact` then `intel::entrypoints`, what `murdock intel entrypoints`
//! and the Reach card call.
//! Prove it rejects: `the_check_sees_a_screen_left_out`.

mod oracle;
mod support;

use std::collections::BTreeSet;

use murdock_core::intel::entrypoints::{Door, REMOVED};
use murdock_core::intel::framework;
use proptest::prelude::*;
use support::reach::{commits_all, doors_are, reached};
use support::repo;
use support::tool::write;

const PACK: &str = r#"
(class_declaration decorator: (decorator (call_expression
    function: (identifier) @_c (#eq? @_c "Controller") arguments: (arguments . (string) @prefix.path)))) @prefix
(export_statement decorator: (decorator (call_expression
    function: (identifier) @_c (#eq? @_c "Controller") arguments: (arguments . (string) @prefix.path)))) @prefix
(class_body (decorator (call_expression function: (identifier) @_m (#eq? @_m "Get")
    arguments: (arguments . (string) @path))) . (method_definition name: (property_identifier) @name)) @door.route
(call_expression function: (member_expression object: (identifier) @_o (#eq? @_o "app"))
    arguments: (arguments . (string) @path)) @door.route
(function_declaration name: (identifier) @name (#match? @name "^show")) @door.screen
(call_expression function: (identifier) @_a (#eq? @_a "ask") arguments: (arguments . (string) @path)) @client.route
"#;

const PATHS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edit {
    Kept,
    /// Its handler does something else.
    Edited,
    Gone,
    /// Answers another path: one of the four, or a fifth and on that nobody asks for.
    Path(usize),
    Carried,
}

#[derive(Debug, Clone)]
struct Case {
    /// Registered by a call, or by a decorator over a method.
    by_call: [bool; PATHS],
    edits: [Edit; PATHS],
    /// Which of them a file nobody touches answers as well.
    also: BTreeSet<usize>,
    /// What each screen asks for.
    screens: Vec<BTreeSet<usize>>,
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        3 => Just(Edit::Kept),
        1 => Just(Edit::Edited),
        3 => Just(Edit::Gone),
        3 => (0..PATHS * 2).prop_map(Edit::Path),
        1 => Just(Edit::Carried),
    ]
}

fn case() -> impl Strategy<Value = Case> {
    let asks = proptest::collection::btree_set(0..PATHS, 0..=2);
    let also = proptest::collection::btree_set(0..PATHS, 0..=1);
    (any::<[bool; PATHS]>(), proptest::array::uniform4(edit()), also, proptest::collection::vec(asks, 6))
        .prop_map(|(by_call, edits, also, screens)| Case { by_call, edits, also, screens })
}

/// The path route `i` answers after `edits`.
fn answers(i: usize, edits: &[Edit; PATHS]) -> Option<usize> {
    match edits[i] {
        Edit::Gone => None,
        Edit::Path(to) => Some(to),
        _ => Some(i),
    }
}

fn server(c: &Case, edits: &[Edit; PATHS], carried: bool) -> String {
    let (mut calls, mut methods) = (String::new(), String::new());
    for i in 0..PATHS {
        let Some(path) = answers(i, edits) else { continue };
        if (edits[i] == Edit::Carried) != carried {
            continue;
        }
        let body = if edits[i] == Edit::Edited { "two" } else { "one" };
        if c.by_call[i] {
            calls.push_str(&format!("  app.get('/api/p{path}', () => {body}({i}));\n"));
        } else {
            methods
                .push_str(&format!("  @Get('p{path}')\n  handle{i}() {{\n    return {body}({i});\n  }}\n\n"));
        }
    }
    let class = if carried { "Other" } else { "Api" };
    format!(
        "export function register{class}(app: App) {{\n{calls}}}\n\n@Controller('/api')\nexport class {class} {{\n{methods}}}\n"
    )
}

fn screens(c: &Case) -> String {
    let mut out = String::from("import { ask } from './ask';\n\n");
    for (n, asks) in c.screens.iter().enumerate() {
        out.push_str(&format!("export function show{n}() {{\n"));
        for p in asks {
            out.push_str(&format!("  ask('/api/p{p}');\n"));
        }
        out.push_str("}\n\n");
    }
    out
}

/// The screens left behind, by the paths alone.
fn expected(c: &Case) -> BTreeSet<String> {
    let now: BTreeSet<usize> =
        (0..PATHS).filter_map(|i| answers(i, &c.edits)).chain(c.also.iter().copied()).collect();
    let left = |asks: &BTreeSet<usize>| asks.iter().any(|p| !now.contains(p));
    c.screens.iter().enumerate().filter(|(_, a)| left(a)).map(|(n, _)| format!("show{n}")).collect()
}

fn walk(c: &Case) -> Vec<Door> {
    let (_tmp, work, git) = repo();
    doors_are(&work, "typescript", PACK);
    write(&work, "web/ask.ts", "export function ask(path: string) {\n  return fetch(path);\n}\n");
    write(&work, "web/screens.ts", screens(c));
    let also = |n: usize, at: &str| format!("  app.get('{at}/p{n}', () => one({n}));\n");
    let close: String =
        (0..PATHS).map(|n| also(n, "/web")).chain(c.also.iter().map(|n| also(*n, "/api"))).collect();
    write(&work, "server/also.ts", format!("export function registerAlso(app: App) {{\n{close}}}\n"));
    for (side, edits) in [&[Edit::Kept; PATHS], &c.edits].into_iter().enumerate() {
        write(&work, "server/api.ts", server(c, edits, false));
        write(&work, "server/other.ts", server(c, edits, true));
        if side == 0 {
            commits_all(&work);
        }
    }
    reached(&work, &git, &framework::load(&work)).doors
}

/// The law, on the walk's answer. The step after the call that asks is the door that went.
fn check(doors: &[Door], c: &Case) -> Result<(), TestCaseError> {
    let left: BTreeSet<String> = doors
        .iter()
        .filter(|d| d.kind == "screen" && d.chain.iter().any(|h| h.at.ends_with(REMOVED)))
        .map(|d| d.at.clone())
        .collect();
    prop_assert_eq!(
        left,
        expected(c),
        "{:#?}",
        doors.iter().map(|d| (&d.label, &d.chain)).collect::<Vec<_>>()
    );
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 64, ..oracle::config() })]

    #[test]
    fn who_is_left_behind_is_who_asks_for_what_nothing_answers(c in case()) {
        check(&walk(&c), &c)?;
    }
}

#[test]
fn the_check_sees_a_screen_left_out() {
    let c = Case {
        by_call: [true, false, true, false],
        edits: [Edit::Gone, Edit::Gone, Edit::Kept, Edit::Carried],
        also: BTreeSet::new(),
        screens: vec![BTreeSet::from([0]), BTreeSet::from([1]), BTreeSet::from([2]), BTreeSet::from([3])],
    };
    let mut doors = walk(&c);
    check(&doors, &c).unwrap();
    doors.retain(|d| d.at != "show1");
    assert!(check(&doors, &c).is_err());
}
