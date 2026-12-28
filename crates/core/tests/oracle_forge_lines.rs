//! Law: a comment on the lines picked in a diff is about all of them that one side has, from the first
//! to the last, and that side has at least as many of them as the other (`InlineAnchor::over`).
//!
//! Source: `docs/ui-flow.md` "Sending a review", 2026-12-15.
//! Domain: runs of one to eight lines out of a file's diff, added, removed and unchanged in any order,
//! the numbers starting anywhere. Hunks are held apart: a run is picked in one file, and a hunk boundary
//! is only a jump in the numbers.
//! Reference: `covered` counts the picked lines an anchor reaches from the numbers alone.
//! Production path: `InlineAnchor::over`, behind a drag over the line numbers or from a `+`, and ⇧.
//! Prove it rejects: `the_reference_refuses_the_last_line_alone`.

mod oracle;

use murdock_core::forge::InlineAnchor;
use proptest::prelude::*;

type Picked = Vec<(Option<u32>, Option<u32>)>;

/// The picked lines `a` is about, going by the numbers of the side it is on.
fn covered(a: &InlineAnchor, picked: &Picked) -> usize {
    let on_new = a.to.is_some();
    let last = a.to.or(a.from).unwrap();
    let first = if on_new { a.start_to } else { a.start_from }.unwrap_or(last);
    let no = |l: &(Option<u32>, Option<u32>)| if on_new { l.1 } else { l.0 };
    picked.iter().filter(|l| no(l).is_some_and(|n| (first..=last).contains(&n))).count()
}

fn run() -> impl Strategy<Value = Picked> {
    (1u32..500, 1u32..500, prop::collection::vec(0u8..3, 1..9)).prop_map(|(mut old, mut new, kinds)| {
        let step = |n: &mut u32| {
            *n += 1;
            Some(*n - 1)
        };
        kinds
            .iter()
            .map(|k| match k {
                0 => (step(&mut old), step(&mut new)),
                1 => (None, step(&mut new)),
                _ => (step(&mut old), None),
            })
            .collect()
    })
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn a_comment_is_about_every_line_picked_on_its_side(picked in run()) {
        let a = InlineAnchor::over("a.rs", &picked).expect("a run has a line");
        let (old, new) =
            (picked.iter().filter(|l| l.0.is_some()).count(), picked.iter().filter(|l| l.1.is_some()).count());
        prop_assert_eq!(covered(&a, &picked), old.max(new), "{:?}", a);
        prop_assert!(a.to.is_some() != a.from.is_some(), "on one side: {:?}", a);
        prop_assert_eq!(a.range().is_some(), old.max(new) > 1, "a range is of two lines or more: {:?}", a);
    }
}

#[test]
fn the_reference_refuses_the_last_line_alone() {
    let picked = vec![(Some(1), None), (Some(2), None), (None, Some(1))];
    assert_eq!(covered(&InlineAnchor::line("a.rs", Some(1), None), &picked), 1);
    assert_eq!(
        covered(&InlineAnchor { start_from: Some(1), ..InlineAnchor::line("a.rs", None, Some(2)) }, &picked),
        2
    );
    assert_eq!(InlineAnchor::over("a.rs", &[]), None);
}
