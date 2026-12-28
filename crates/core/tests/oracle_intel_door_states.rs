//! Law: no door reads calm where something was not compared. A door whose own lines the change
//! edits (its body, its header, a decorator over it, the header of its class) is listed and
//! edited, never only reached; one it adds is new and one it takes away removed, whatever else
//! the change does beside; a page whose route is written as a name says its route is not read.
//!
//! Source: the narrowing of Reach, decided 2026-12-17: keep the
//! edges, gaps are loud, never say "same contract"; and the round-2 review of door states, which
//! found doors read as unchanged where nothing had been compared.
//! Domain: a TypeScript controller with three handlers over a service, and a route list of two
//! pages; one to four edits drawn from the door's own lines (body, header, a decorator over it,
//! its class's header), adding or removing a handler, a page's path written out or as a name, and
//! edits that touch no door (the service's body, a comment in a handler).
//! Reference: `expected`, from the edits alone: which doors the change edits, adds or removes.
//! Production path: `intel::impact` then `intel::entrypoints`, what `murdock intel entrypoints`
//! and the Reach card call.
//! Prove it rejects: `the_check_sees_a_calm_reading`.

mod oracle;
mod support;

use std::collections::BTreeMap;

use murdock_core::intel::entrypoints::{Door, Entrypoints, State};
use murdock_core::intel::framework;
use proptest::prelude::*;
use support::reach::{commits_all, doors_are, reached};
use support::repo;
use support::tool::write;

const DOORS: &str = "(method_definition name: (property_identifier) @name (#match? @name \"^handle\")) @door.route\n\
     (pair key: (property_identifier) @_p (#eq? @_p \"path\") value: (_) @path) @door.page\n";

const HANDLERS: [&str; 3] = ["handleA", "handleB", "handleC"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edit {
    Body(usize),
    Header(usize),
    Decorated(usize),
    ClassHeader,
    Removed(usize),
    Added,
    ServiceBody,
    Comment(usize),
    /// The second page's path written as a name.
    NamedRoute,
    PageAdded,
}

fn edit() -> impl Strategy<Value = Edit> {
    let h = 0..HANDLERS.len();
    prop_oneof![
        h.clone().prop_map(Edit::Body),
        h.clone().prop_map(Edit::Header),
        h.clone().prop_map(Edit::Decorated),
        Just(Edit::ClassHeader),
        h.clone().prop_map(Edit::Removed),
        Just(Edit::Added),
        Just(Edit::ServiceBody),
        h.prop_map(Edit::Comment),
        Just(Edit::NamedRoute),
        Just(Edit::PageAdded),
    ]
}

fn api(edits: &[Edit]) -> String {
    let mut out = String::from("import { Svc } from './svc';\n\n");
    if edits.contains(&Edit::ClassHeader) {
        out.push_str("@UseGuards(AuthGuard)\n");
    }
    out.push_str("export class Api {\n  svc = new Svc();\n\n");
    for (i, name) in HANDLERS.iter().enumerate() {
        if edits.contains(&Edit::Removed(i)) {
            continue;
        }
        if edits.contains(&Edit::Decorated(i)) {
            out.push_str("  @UseGuards(RoleGuard)\n");
        }
        let extra = if edits.contains(&Edit::Header(i)) { ", b?: string" } else { "" };
        let arg = if edits.contains(&Edit::Body(i)) { "a + 1" } else { "a" };
        let note = if edits.contains(&Edit::Comment(i)) { "the sum, rounded" } else { "the sum" };
        out.push_str(&format!(
            "  {name}(a: number{extra}): number {{\n    // {note}\n    return this.svc.total({arg});\n  }}\n\n"
        ));
    }
    if edits.contains(&Edit::Added) {
        out.push_str("  handleD(a: number): number {\n    return this.svc.total(a);\n  }\n");
    }
    out.push_str("}\n");
    out
}

fn svc(edits: &[Edit]) -> String {
    let body = if edits.contains(&Edit::ServiceBody) { "a * 2" } else { "a" };
    format!("export class Svc {{\n  total(a: number): number {{\n    return {body};\n  }}\n}}\n")
}

fn routes(edits: &[Edit]) -> String {
    let second = if edits.contains(&Edit::NamedRoute) { "paths.b" } else { "'b/:id'" };
    let added = if edits.contains(&Edit::PageAdded) { "  { path: 'c', component: Page },\n" } else { "" };
    format!(
        "import {{ Page }} from './page';\nimport {{ paths }} from './paths';\n\nexport const routes = [\n  {{ path: 'a', component: Page }},\n  {{ path: {second}, component: Page }},\n{added}];\n"
    )
}

/// The doors the change from no edits to `edits` reaches.
fn walk(edits: &[Edit]) -> Entrypoints {
    let (_tmp, work, git) = repo();
    doors_are(&work, "typescript", DOORS);
    write(&work, "src/page.ts", "export class Page {}\n");
    write(&work, "src/paths.ts", "export const paths = { b: 'b/:id' };\n");
    for (side, edits) in [(0, &[][..]), (1, edits)] {
        write(&work, "src/svc.ts", svc(edits));
        write(&work, "src/api.ts", api(edits));
        write(&work, "src/routes.ts", routes(edits));
        if side == 0 {
            commits_all(&work);
        }
    }
    reached(&work, &git, &framework::load(&work))
}

/// The reference: each handler's state as the edits make it, where they decide one. A handler
/// they leave alone may be reached or not listed; the law says nothing of it.
fn expected(edits: &[Edit]) -> BTreeMap<String, State> {
    let mut out = BTreeMap::new();
    for (i, name) in HANDLERS.iter().enumerate() {
        let state = if edits.contains(&Edit::Removed(i)) {
            State::Removed
        } else if [Edit::Body(i), Edit::Header(i), Edit::Decorated(i), Edit::ClassHeader]
            .iter()
            .any(|e| edits.contains(e))
        {
            State::Edited
        } else {
            continue;
        };
        out.insert(format!("Api.{name}"), state);
    }
    if edits.contains(&Edit::Added) {
        out.insert("Api.handleD".into(), State::New);
    }
    out
}

/// The law, on the walk's answer for `edits`.
fn check(doors: &[Door], edits: &[Edit]) -> Result<(), TestCaseError> {
    let listed: Vec<_> = doors.iter().map(|d| (&d.at, d.state)).collect();
    for (at, state) in expected(edits) {
        let d = doors.iter().find(|d| d.at == at);
        let d = d.ok_or_else(|| TestCaseError::fail(format!("{at} is not listed: {listed:?}")))?;
        prop_assert_eq!(d.state, state, "{} in {:?}", at, listed);
    }
    if edits.contains(&Edit::PageAdded) {
        let d = doors.iter().find(|d| d.kind == "page" && d.label.ends_with("/c"));
        prop_assert_eq!(d.map(|d| d.state), Some(State::New), "{:?}", listed);
    }
    // A page whose route is a name never reads as read.
    for d in doors.iter().filter(|d| d.kind == "page" && d.label.contains("paths.b")) {
        prop_assert!(d.not_read.as_deref().is_some_and(|w| w.starts_with("route not read")), "{:?}", d);
    }
    if edits.contains(&Edit::NamedRoute) {
        prop_assert!(doors.iter().any(|d| d.kind == "page" && d.not_read.is_some()), "{:?}", listed);
    }
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn no_door_reads_calm_where_something_was_not_compared(
        edits in proptest::collection::vec(edit(), 1..=4)
    ) {
        let e = walk(&edits);
        check(&e.doors, &edits)?;
    }
}

/// Each edit alone, so a miss names the one rule that let it through.
#[test]
fn each_edit_alone() {
    for e in [
        Edit::Body(0),
        Edit::Header(1),
        Edit::Decorated(2),
        Edit::ClassHeader,
        Edit::Removed(0),
        Edit::Added,
        Edit::ServiceBody,
        Edit::Comment(1),
        Edit::NamedRoute,
        Edit::PageAdded,
    ] {
        let found = walk(&[e]);
        if let Err(err) = check(&found.doors, &[e]) {
            panic!("{e:?}: {err}");
        }
    }
}

#[test]
fn the_check_sees_a_calm_reading() {
    let mut e = walk(&[Edit::Decorated(0)]);
    let d = e.doors.iter_mut().find(|d| d.at == "Api.handleA").expect("listed");
    d.state = State::Reached;
    assert!(check(&e.doors, &[Edit::Decorated(0)]).is_err(), "an edited door read as reached is caught");
    let mut e = walk(&[Edit::NamedRoute]);
    for d in &mut e.doors {
        d.not_read = None;
    }
    assert!(check(&e.doors, &[Edit::NamedRoute]).is_err(), "a route not read said nothing of is caught");
}
