//! Law: a client is told to update the side that is behind, and only when one is.
//! Source: `docs/contract.md`, "When they cannot work together".
//! Domain: daemons that keep any set of numbers of a few routes, asked for any number of a route
//! they have, had, or never heard of. Held apart: what a route answers, which the kept releases hold.
//! Reference: for each side, the numbers it knows as a set. A client that asks for a number newer
//! than every one the daemon has is ahead of it; any other number that is missing was given up.
//! Production path: `contract::behind`, which `Daemon::handle` asks before anything else.
//! Prove it rejects: `the_law_sees_the_sides_swapped`.

use std::collections::BTreeSet;

use murdock_core::remote::contract::{Behind, behind};
use proptest::prelude::*;

const NAMES: [&str; 4] = ["plan", "build", "build/log", "runs/"];

fn reference(has: &BTreeSet<u64>, asked: u64) -> Option<Behind> {
    if has.is_empty() || has.contains(&asked) {
        None
    } else if has.iter().all(|n| *n < asked) {
        Some(Behind::Computer)
    } else {
        Some(Behind::Client)
    }
}

fn routes() -> impl Strategy<Value = Vec<BTreeSet<u64>>> {
    proptest::collection::vec(proptest::collection::btree_set(1..6u64, 0..4), NAMES.len())
}

fn judge(has: &[BTreeSet<u64>], which: usize, asked: u64) -> Option<Behind> {
    let table: Vec<String> =
        NAMES.iter().zip(has).flat_map(|(n, v)| v.iter().map(move |v| format!("/v{v}/{n}"))).collect();
    let table: Vec<&str> = table.iter().map(String::as_str).collect();
    let name = if NAMES[which] == "runs/" { "runs/r1/log" } else { NAMES[which] };
    behind(&format!("/v{asked}/{name}"), &table)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2048, ..ProptestConfig::default() })]

    #[test]
    fn the_side_that_is_behind_is_the_one_told(has in routes(), which in 0..NAMES.len(), asked in 1..8u64) {
        prop_assert_eq!(judge(&has, which, asked), reference(&has[which], asked));
    }

    #[test]
    fn what_is_no_version_of_a_route_blames_nobody(path in "(/|/v|/v0/|/v01/|/v1|/w2/|/v-2/|/v2x/|/V2/)(plan|nothing)?(/x)?") {
        prop_assert_eq!(behind(&path, &["/v1/plan"]), None);
    }
}

#[test]
fn a_number_too_long_to_hold_is_newer() {
    assert_eq!(behind("/v99999999999999999999999/plan", &["/v1/plan"]), Some(Behind::Computer));
}

#[test]
fn the_law_sees_the_sides_swapped() {
    let has: Vec<BTreeSet<u64>> = vec![[2, 4].into(), [].into(), [].into(), [].into()];
    assert_eq!(judge(&has, 0, 5), Some(Behind::Computer));
    assert_eq!(judge(&has, 0, 1), Some(Behind::Client));
    assert_eq!(judge(&has, 0, 3), Some(Behind::Client), "one given up in between");
    assert_ne!(reference(&has[0], 5), reference(&has[0], 1));
}
