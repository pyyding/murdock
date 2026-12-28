//! Law: grouped by cause, every front door is in exactly one group or among the loose rows; a
//! group is every door of one changed declaration (its file and name) that reaches `GROUP_AT` or more, largest
//! first; the hop it names is on more than ¾ of its chains and is not the cause's own type; and
//! two doors are counted as one cause exactly when they share one
//! (`intel::causes::by_cause`).
//!
//! Source: `docs/code-intelligence.md` §12 "How much Reach shows", from the study of 2026-12-15
//! (`FLAT`, `GROUP_AT`, the ¾ hop).
//! Domain: up to 30 doors of four kinds, chains of one to five hops over a small vocabulary of
//! declarations, where a cause is sometimes a type and sometimes a member of it (`Q` and
//! `Q.where`). Held apart: how the CLI prints it.
//! Reference: `model_groups` groups by the rule as the study writes it; the hop law
//! is checked against the chains themselves.
//! Production path: `murdock_core::intel::causes::by_cause`, which `intel entrypoints` calls on the walk's
//! answer.
//! Prove it rejects: `the_reference_tells_a_type_from_its_member`.

mod oracle;

use std::collections::{BTreeMap, BTreeSet};

use murdock_core::intel::causes::{Causes, FLAT, GROUP_AT, between, by_cause, cause_of};
use murdock_core::intel::entrypoints::{Door, Evidence, Hop};
use proptest::prelude::*;

const KINDS: [&str; 4] = ["route", "screen", "job", "graphql"];
const MIDDLE: [&str; 6] = ["Screen", "Context.metric", "Svc.run", "Q.build", "Guard.check", "Repo.find"];
const CAUSES: [&str; 5] = ["Q", "Q.where", "M.start", "List", "U.fetch"];

fn hop(at: &str) -> Hop {
    hop_in(at, "a.ts")
}

fn hop_in(at: &str, path: &str) -> Hop {
    Hop { at: at.into(), path: path.into(), line: 1, evidence: Evidence::Typed }
}

fn door_of(i: usize, kind: &str, middle: &[&str], (cause, file): (&str, &str)) -> Door {
    let label = match kind {
        "route" => format!("GET /v1/r{}/x{i}", i % 3),
        k => format!("{k} D{i}"),
    };
    let mut chain = vec![hop(&format!("H{i}.handle"))];
    chain.extend(middle.iter().map(|m| hop(m)));
    chain.push(hop_in(cause, file));
    Door {
        label,
        at: format!("H{i}.handle"),
        path: format!("src/h{i}.ts"),
        line: 1,
        framework: "x".into(),
        kind: kind.into(),
        intended: false,
        contract: Vec::new(),
        clients: Vec::new(),
        chain,
        state: Default::default(),
        not_read: None,
        asks: None,
    }
}

fn doors() -> impl Strategy<Value = Vec<Door>> {
    prop::collection::vec(
        (
            prop::sample::select(&KINDS[..]),
            prop::collection::vec(prop::sample::select(&MIDDLE[..]), 0..4),
            // Weighted so one cause often fans out, as on real changes.
            prop_oneof![4 => Just("Q.where"), 2 => prop::sample::select(&CAUSES[..])],
            // Mostly one file; sometimes a second declares the same names.
            prop_oneof![3 => Just("a.ts"), 1 => Just("b.ts")],
        ),
        0..30,
    )
    .prop_map(|v| v.iter().enumerate().map(|(i, (k, m, c, f))| door_of(i, k, m, (c, f))).collect())
}

/// The cause of each door as the study writes it: the chain's last hop, its file and name, or
/// its type when the type in that file is a cause of the list too.
fn model_cause(doors: &[Door]) -> Vec<(String, String)> {
    let last = |d: &Door| {
        let h = d.chain.last().unwrap();
        (h.path.clone(), h.at.clone())
    };
    let raw: BTreeSet<(String, String)> = doors.iter().map(last).collect();
    doors
        .iter()
        .map(|d| {
            let (path, c) = last(d);
            match c.split_once('.') {
                Some((ty, _)) if raw.contains(&(path.clone(), ty.to_string())) => (path, ty.to_string()),
                _ => (path, c),
            }
        })
        .collect()
}

/// Each group's doors, by cause: none for a list of `FLAT` or fewer.
fn model_groups(doors: &[Door]) -> BTreeMap<(String, String), Vec<usize>> {
    let mut by: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    if doors.len() <= FLAT {
        return by;
    }
    for (i, c) in model_cause(doors).into_iter().enumerate() {
        by.entry(c).or_default().push(i);
    }
    by.retain(|_, ix| ix.len() >= GROUP_AT);
    by
}

fn check(doors: &[Door], c: &Causes) -> Result<(), TestCaseError> {
    // Every door once.
    let mut seen: Vec<usize> =
        c.groups.iter().flat_map(|g| g.doors.iter().copied()).chain(c.loose.iter().copied()).collect();
    seen.sort();
    prop_assert_eq!(seen, (0..doors.len()).collect::<Vec<_>>());
    // The groups the rule makes, and no other.
    let got: BTreeMap<(String, String), Vec<usize>> =
        c.groups.iter().map(|g| ((g.path.clone(), g.cause.clone()), g.doors.clone())).collect();
    prop_assert_eq!(&got, &model_groups(doors));
    // Two doors share a cause number exactly when they share a cause, as the reference folds it.
    let model = model_cause(doors);
    prop_assert_eq!(c.cause.len(), doors.len());
    for i in 0..doors.len() {
        for j in 0..doors.len() {
            prop_assert_eq!(c.cause[i] == c.cause[j], model[i] == model[j], "doors {} and {}", i, j);
        }
    }
    // Largest first; loose rows and each group's doors in the list's order.
    prop_assert!(c.groups.windows(2).all(|w| w[0].doors.len() >= w[1].doors.len()));
    prop_assert!(c.loose.windows(2).all(|w| w[0] < w[1]));
    for g in &c.groups {
        prop_assert!(g.doors.windows(2).all(|w| w[0] < w[1]));
        prop_assert_eq!(g.kinds.iter().map(|(_, n)| n).sum::<usize>(), g.doors.len());
        // The hop: on more than ¾ of the chains, and never the cause's own type.
        let ty = g.cause.split('.').next().unwrap();
        let on =
            |at: &str| g.doors.iter().filter(|&&i| between(&doors[i]).iter().any(|h| h.at == at)).count();
        let own = |at: &str| at == ty || at.starts_with(&format!("{ty}."));
        match &g.through {
            Some(t) => {
                prop_assert!(!own(&t.at), "{} is the cause's own type", t.at);
                prop_assert_eq!(t.count, on(&t.at));
                prop_assert!(t.count * 4 > g.doors.len() * 3, "{} on {} of {}", t.at, t.count, g.doors.len());
            }
            None => {
                let shared = MIDDLE.iter().find(|m| !own(m) && on(m) * 4 > g.doors.len() * 3);
                prop_assert!(shared.is_none(), "{:?} is on most chains and not named", shared);
            }
        }
        // Every door of it ends at the cause, in its file, by name or as a member of its type.
        for &i in &g.doors {
            let (path, c) = cause_of(&doors[i]);
            prop_assert_eq!(path, g.path.as_str());
            prop_assert!(c == g.cause || c.starts_with(&format!("{}.", g.cause)), "{} in {}", c, g.cause);
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn every_door_is_in_one_group_or_its_own_row_and_a_group_says_what_its_chains_share(doors in doors()) {
        let c = by_cause(&doors);
        check(&doors, &c)?;
        prop_assert_eq!(c, by_cause(&doors), "the same list, the same answer");
    }
}

#[test]
fn the_reference_tells_a_type_from_its_member() {
    let doors: Vec<Door> = (0..10)
        .map(|i| door_of(i, "route", &["Svc.run"], (if i < 5 { "Q" } else { "Q.where" }, "a.ts")))
        .collect();
    let groups = model_groups(&doors);
    let q = ("a.ts".to_string(), "Q".to_string());
    assert_eq!(groups.keys().collect::<Vec<_>>(), vec![&q], "Q.where is Q when Q is a cause too");
    let short: Vec<Door> = doors[..FLAT].to_vec();
    assert!(model_groups(&short).is_empty(), "a short list has no groups");
    // Two files that each declare `Q` are two causes, and `Q.where` of one is not the other's `Q`.
    let two: Vec<Door> =
        (0..10).map(|i| door_of(i, "route", &[], ("Q", if i < 5 { "a.ts" } else { "b.ts" }))).collect();
    assert_eq!(model_groups(&two).len(), 2, "one name in two files");
    // A wrong answer is caught: the same doors as two causes, or two files as one.
    let split = Causes { groups: Vec::new(), loose: (0..doors.len()).collect(), cause: vec![0; doors.len()] };
    assert!(check(&doors, &split).is_err());
    let mut merged = by_cause(&doors);
    merged.groups[0].path = "b.ts".into();
    assert!(check(&doors, &merged).is_err());
}
