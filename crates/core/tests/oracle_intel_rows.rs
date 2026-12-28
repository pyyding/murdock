//! Law: every front door is in exactly one row. The doors that ask for one route are in one row, with
//! the route itself first where it is listed, and any other door has a row of its own. Rows with a
//! door the change does not edit come first; then the nearer one; then, of one distance, one with a
//! door left asking for something gone.
//!
//! Source: `docs/code-intelligence.md` §12 "How much Reach shows".
//! Domain: up to 24 doors in two files, some of them routes, some asking for one of five routes that
//! may be listed or not, at one to nine calls, edited by the change or not, some of a route taken away.
//! Held apart: which route a door asks for (`intel_own_packs`), and how the CLI prints a row.
//! Reference: `model`, which compares every pair of doors instead of sorting them into groups.
//! Production path: `murdock_core::intel::rows::rows`, which `intel entrypoints` prints.
//! Prove it rejects: `the_check_sees_a_door_dropped_or_out_of_place`.

mod oracle;

use murdock_core::intel::entrypoints::{Door, Evidence, Hop, REMOVED, Route};
use murdock_core::intel::rows::{NEAR, Row, rows};
use proptest::prelude::*;

const FILES: [&str; 2] = ["a.rs", "b.rs"];

#[derive(Debug, Clone)]
struct Case {
    /// The route it is, or the one it asks for, or neither: a file and a number.
    what: What,
    calls: usize,
    intended: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum What {
    Route(usize, usize),
    Asks(usize, usize),
    Other,
}

/// The fifth route is the one the change takes away.
fn route(n: usize) -> String {
    format!("GET /v1/r{n}{}", if n == 4 { REMOVED } else { "" })
}

fn door(i: usize, c: &Case) -> Door {
    let hop = |at: String| Hop { at, path: "a.rs".into(), line: 1, evidence: Evidence::Typed };
    let (label, path, asks) = match c.what {
        What::Route(f, n) => (route(n), FILES[f].to_string(), None),
        What::Asks(f, n) => {
            let asks = Route { label: route(n), path: FILES[f].into(), line: 1, through: 0 };
            (format!("screen S{i}"), format!("s{i}.ts"), Some(asks))
        }
        What::Other => (format!("job J{i}"), format!("j{i}.rs"), None),
    };
    let mut chain: Vec<Hop> = (0..=c.calls).map(|n| hop(format!("f{n}"))).collect();
    if let Some(gone) = asks.as_ref().filter(|r| r.label.ends_with(REMOVED)) {
        chain.last_mut().unwrap().at = gone.label.clone();
    }
    Door {
        at: label.clone(),
        label,
        path,
        line: 1,
        framework: "x".into(),
        kind: "route".into(),
        intended: c.intended,
        contract: Vec::new(),
        clients: Vec::new(),
        chain,
        state: Default::default(),
        not_read: None,
        asks,
    }
}

fn cases() -> impl Strategy<Value = Vec<Case>> {
    let what = prop_oneof![
        1 => (0..2usize, 0..5usize).prop_map(|(f, n)| What::Route(f, n)),
        3 => (0..2usize, 0..5usize).prop_map(|(f, n)| What::Asks(f, n)),
        1 => Just(What::Other),
    ];
    let one = (what, 1..10usize, prop::bool::weighted(0.3));
    prop::collection::vec(one.prop_map(|(what, calls, intended)| Case { what, calls, intended }), 0..24)
}

/// Whether two doors belong in one row: they are, or ask for, one route that somebody asks for.
fn together(cases: &[Case], a: usize, b: usize) -> bool {
    let of = |i: usize| match cases[i].what {
        What::Route(f, n) | What::Asks(f, n) => Some((f, n)),
        What::Other => None,
    };
    // Two handlers of a route nobody asks for are two doors.
    let asked = |i: usize| cases.iter().any(|c| matches!(c.what, What::Asks(f, n) if Some((f, n)) == of(i)));
    a == b || of(a).is_some() && of(a) == of(b) && asked(a)
}

fn check(cases: &[Case], got: &[Row]) -> Result<(), TestCaseError> {
    let mut seen: Vec<usize> = got.iter().flat_map(|r| r.doors.iter().copied()).collect();
    seen.sort();
    prop_assert_eq!(seen, (0..cases.len()).collect::<Vec<_>>(), "every door once");
    let row_of = |i: usize| got.iter().position(|r| r.doors.contains(&i));
    for a in 0..cases.len() {
        for b in 0..cases.len() {
            prop_assert_eq!(row_of(a) == row_of(b), together(cases, a, b), "doors {} and {}", a, b);
        }
    }
    let is_gone = |i: &usize| matches!(cases[*i].what, What::Asks(_, 4));
    for r in got {
        let first = |i: &usize| matches!(cases[*i].what, What::Route(..));
        prop_assert!(r.doors.iter().map(first).is_sorted_by(|a, b| a >= b), "the route is not first");
        prop_assert_eq!(r.route, r.doors.iter().any(|&i| matches!(cases[i].what, What::Asks(..))));
        prop_assert_eq!(r.intended, r.doors.iter().all(|&i| cases[i].intended));
        prop_assert_eq!(Some(r.calls), r.doors.iter().map(|&i| cases[i].calls).min());
        prop_assert_eq!(r.left_behind, r.doors.iter().any(is_gone));
        prop_assert_eq!(r.is_near(), r.calls <= NEAR);
        let askers: Vec<usize> = r.doors.iter().filter(|i| !first(i)).map(|&i| cases[i].calls).collect();
        prop_assert!(askers.is_sorted(), "who asks, nearest first");
    }
    for w in got.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        prop_assert!(!a.intended || b.intended, "a door only reached comes first");
        if a.intended == b.intended {
            prop_assert!(a.calls <= b.calls, "nearest first");
            prop_assert!(a.calls < b.calls || a.left_behind || !b.left_behind, "left behind first");
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn every_door_is_in_one_row_and_the_nearest_row_comes_first(cases in cases()) {
        let doors: Vec<Door> = cases.iter().enumerate().map(|(i, c)| door(i, c)).collect();
        check(&cases, &rows(&doors))?;
    }
}

#[test]
fn the_check_sees_a_door_dropped_or_out_of_place() {
    let case = |what, calls| Case { what, calls, intended: false };
    let cases = [
        case(What::Asks(0, 1), 3),
        case(What::Route(0, 1), 2),
        case(What::Asks(0, 4), 2),
        case(What::Other, 9),
    ];
    let doors: Vec<Door> = cases.iter().enumerate().map(|(i, c)| door(i, c)).collect();
    let good = rows(&doors);
    assert_eq!(good.iter().map(|r| r.doors.clone()).collect::<Vec<_>>(), [vec![2], vec![1, 0], vec![3]]);
    assert!(check(&cases, &good).is_ok());
    let broken = |change: fn(&mut Vec<Row>)| {
        let mut rows = good.clone();
        change(&mut rows);
        check(&cases, &rows).is_err()
    };
    assert!(broken(|r| drop(r.pop())), "one dropped");
    assert!(broken(|r| r.swap(0, 1)), "the one left behind second");
    assert!(broken(|r| r.swap(1, 2)), "the far one before a near one");
    assert!(broken(|r| r[1].doors.reverse()), "who asks before the route");
}
