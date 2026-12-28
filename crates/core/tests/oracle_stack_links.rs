//! Law: after a rename or a fold the host has exactly the stack that the plan named as one, made of the pull requests
//! it named, and no other is linked or taken apart but the one it changed (`stack::links::after`).
//!
//! Source: `docs/hosts.md`, GitHub's stacks: a run links only what its plan names (2026-12-23).
//! Domain: two to four stacked branches with their pull requests open on a host that keeps stacks, none to all of them
//! linked there from the bottom up, the lowest maybe somebody else's; any one of mine renamed, or folded into one of
//! mine; a linked stack beside them; and maybe one more of mine beside a linked one, on the same branch and in no stack.
//! Reference: the line of branches as the case has it. A new pull request is in no stack, and one sent elsewhere takes
//! its stack apart, so all that are left are linked anew, but for a fold at the top, which touches none.
//! Production path: `stack::{rename, fold}::{plan, run}`.
//! Prove it rejects: the plan's words are compared with the numbers read from the host after the run.

mod oracle;
mod support;

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, ProviderKind};
use murdock_core::stack::{Store, fold, rename, submit_current_branch, track};
use proptest::prelude::*;
use support::*;

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 24, ..oracle::config() })]

    #[test]
    fn a_rename_and_a_fold_link_the_stack_their_plan_names_and_no_other(
        n in 2..=4usize,
        held in any::<prop::sample::Index>(),
        which in any::<prop::sample::Index>(),
        (folds, theirs) in any::<(bool, bool)>(),
        also in prop::option::of(any::<prop::sample::Index>()),
    ) {
        // The lowest that can be taken.
        let low = usize::from(theirs) + usize::from(folds);
        prop_assume!(low < n);
        let (at, held) = (low + which.index(n - low), held.index(n + 1));
        let (_t, work, git) = repo();
        let forge = FakeForge::new(ProviderKind::GitHub);
        forge.links_stacks();
        let mut names: Vec<String> = (0..n).map(|i| format!("b{i}")).collect();
        let line = names.iter().enumerate().map(|(i, b)| (b.clone(), if i == 0 { "main".into() } else { names[i - 1].clone() }));
        for (b, on) in line.chain([("x0".into(), "main".into()), ("x1".into(), "x0".into())]) {
            sh(&work, &["checkout", "-q", "-b", &b, &on]);
            commit(&work, &b, "x\n", &b);
            track(&git, &b, &on).unwrap();
            submit_current_branch(&git, &forge, Some(&on), false, &asks_nobody(&git)).unwrap();
        }
        let id = |b: &str| forge.pr(b).id;
        forge.link_stack(&[id("x0"), id("x1")], "main").unwrap();
        if held > 1 {
            forge.link_stack(&names[..held].iter().map(|b| id(b)).collect::<Vec<_>>(), "main").unwrap();
        }
        // It is read before the linked one, by its name. A fold of the highest
        // linked one leaves no linked one for it to be beside.
        let beside_one = also.filter(|_| held > 1 && !(folds && at == held - 1)).map(|i| names[i.index(held - 1)].clone());
        if let Some(on) = &beside_one {
            sh(&work, &["checkout", "-q", "-b", "a", on]);
            commit(&work, "a", "x\n", "a");
            track(&git, "a", on).unwrap();
            submit_current_branch(&git, &forge, Some(on), false, &asks_nobody(&git)).unwrap();
        }
        if theirs {
            forge.set_author("b0", "Astrid");
            let mut store = Store::load(&git).unwrap();
            store.branches.remove("b0");
            store.save(&git, "theirs").unwrap();
        }
        sh(&work, &["checkout", "-q", &names[at]]);
        let stack = |b: &str| forge.pr(b).stack.map(|s| s.number);
        let (beside, before) = (stack("x0"), names.iter().map(|b| stack(b)).collect::<Vec<_>>());
        let (named, ran) = if folds {
            let p = fold::plan(&git, &forge, &names[at]).unwrap();
            let named = p.link.as_ref().map(|l| l.title());
            prop_assert!(named.iter().all(|l| p.steps().contains(l) && p.costs().contains(l)), "{:?}", p);
            (named, fold::run(&git, &forge, &p, None).unwrap())
        } else {
            let p = rename::plan(&git, Some(&forge), &names[at], "new").unwrap();
            let named = p.link.as_ref().map(|l| l.title());
            prop_assert!(named.iter().all(|l| p.steps().contains(l) && p.does().contains(l)), "{:?}", p);
            (named, rename::run(&git, Some(&forge), &p, true).unwrap())
        };
        prop_assert!(ran.stopped.is_none(), "{:?}", ran);
        prop_assert_eq!((stack("x0"), stack("x1")), (beside, beside));
        prop_assert!(beside_one.is_none() || stack("a").is_none(), "{:?}", ran);
        if folds { names.remove(at); } else { names[at] = "new".into(); }
        if folds && at == n - 1 {
            prop_assert_eq!(&named, &None);
            let after: Vec<_> = names.iter().map(|b| stack(b)).collect();
            prop_assert_eq!(&after[..], &before[..at]);
            return Ok(());
        }
        let number = stack(&names[0]);
        prop_assert!(number.is_some() && names.iter().all(|b| stack(b) == number), "{:?}", ran);
        let is = |new: &str, b: &String| match b.as_str() {
            "b0" if theirs => format!("Astrid's #{}", id(b)),
            "new" if !new.is_empty() => new.to_string(),
            b => format!("#{}", id(b)),
        };
        let all = |new: &str| {
            let of: Vec<String> = names.iter().map(|b| is(new, b)).collect();
            let (last, rest) = of.split_last().unwrap();
            format!("{} and {last} as one stack", rest.join(", "))
        };
        prop_assert_eq!(named, Some(format!("Link {}", all("new's new pull request"))));
        prop_assert_eq!(ran.done.last().unwrap(), &format!("Linked {}", all("")));
    }
}
