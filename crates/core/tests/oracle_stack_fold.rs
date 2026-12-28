//! Law: folding a branch into the one under it leaves the parent with the child's tree and
//! the right commits, and what sat on the child on the parent (`stack::fold`).
//!
//! Source: `docs/stacking-model.md` decision 24 — a one-commit parent stays one commit, a
//! parent of several keeps them and the child's go after; the parent ends with the child's
//! tree; the folded branch is deleted; what sat on it moves onto the parent.
//! Domain: two to four stacked branches of zero to three commits each (a branch made and
//! tracked before its first commit has none), each writing its own file; trunk one commit or
//! more under them; any branch above the bottom folded into its parent; trunk or any of them checked out, and
//! its files go with it (2026-12-23).
//! Reference: what each branch wrote, kept beside the repository.
//! Production path: `murdock_core::stack::fold::{plan, run}`, the CLI's `fold` and the merge
//! card's Into <parent>.
//! A second law: a fold whose push the host refuses folds nothing — every branch, the store, the
//! checkout and every pull request are as they were (here, 2026-12-12). One it takes closes the folded one's
//! pull request and leaves a stranger's from a fork's branch of the same name, on each host.
//! Prove it rejects: `own` counts commits; a squash under the wrong commit shows as a trunk
//! commit lost from the parent's history, which "lost ..'s tip" says.

mod oracle;
mod support;

use std::path::Path;

use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, PrState};
use murdock_core::git::journal::Recording;
use murdock_core::stack::fold::{plan, run};
use murdock_core::stack::{Store, submit_all, track};
use proptest::prelude::*;
use support::*;

/// `b0` on trunk and each next one on the one before, with so many commits each.
fn line(work: &Path, git: &Recording, commits: &[usize]) -> Vec<String> {
    let names: Vec<String> = (0..commits.len()).map(|j| format!("b{j}")).collect();
    for (j, &n) in commits.iter().enumerate() {
        sh(work, &["checkout", "-q", "-b", &names[j]]);
        for c in 0..n {
            commit(work, &format!("b{j}.txt"), &format!("b{j} commit {c}\n"), &format!("b{j}: {c}"));
        }
        track(git, &names[j], if j == 0 { "main" } else { &names[j - 1] }).unwrap();
    }
    names
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 64, ..oracle::config() })]

    #[test]
    fn a_fold_leaves_the_parent_with_the_childs_tree_and_the_right_commits(
        (commits, k) in prop::collection::vec(0..=3usize, 2..=4).prop_flat_map(|c| {
            let n = c.len();
            (Just(c), 1..n)
        }),
        stands in any::<prop::sample::Index>(),
    ) {
        let mut commits = commits;
        commits[k] = commits[k].max(1); // a child with nothing of its own has nothing to fold
        let (_t, work, git) = repo();
        commit(&work, "trunk.txt", "trunk\n", "main: second");
        let names = line(&work, &git, &commits);
        let on = stands.get(&[&names[..], &["main".to_string()]].concat()).clone();
        sh(&work, &["checkout", "-q", &on]);
        let own = |under: &str, b: &str| -> usize {
            sh(&work, &["rev-list", "--count", &format!("{under}..{b}")]).parse().unwrap()
        };
        let (child, parent) = (names[k].clone(), names[k - 1].clone());
        let under_parent = if k == 1 { "main".to_string() } else { names[k - 2].clone() };
        let child_tree = sh(&work, &["rev-parse", &format!("{child}^{{tree}}")]);
        let parent_own = own(&under_parent, &parent);
        let child_own = own(&parent, &child);
        let above: Vec<(String, String)> = names[k + 1..]
            .iter()
            .map(|b| (b.clone(), sh(&work, &["rev-parse", &format!("{b}^{{tree}}")])))
            .collect();

        let forge = FakeForge::new(ProviderKind::Bitbucket);
        let p = plan(&git, &forge, &child).unwrap();
        let report = run(&git, &forge, &p, None).unwrap();
        prop_assert!(report.stopped.is_none(), "{report:?}");

        prop_assert_eq!(sh(&work, &["rev-parse", &format!("{parent}^{{tree}}")]), child_tree);
        prop_assert!(git.is_ancestor(&under_parent, &parent), "{parent} lost {under_parent}'s tip");
        let want = if parent_own <= 1 { 1 } else { parent_own + child_own };
        prop_assert_eq!(own(&under_parent, &parent), want, "{}'s own commits after the fold", parent);
        prop_assert!(!git.branch_exists(&child));
        prop_assert_eq!(git.current_branch().unwrap(), if on == child { parent.clone() } else { on });
        prop_assert_eq!(sh(&work, &["status", "--porcelain"]), "", "the checkout went with its branch");
        let store = Store::load(&git).unwrap();
        prop_assert!(store.get(&child).is_none());
        for (j, (b, _)) in above.iter().enumerate() {
            let expect_parent = if j == 0 { parent.clone() } else { above[j - 1].0.clone() };
            prop_assert_eq!(&store.get(b).unwrap().parent, &expect_parent);
            prop_assert!(git.is_ancestor(&expect_parent, b), "{b} not on {expect_parent}");
            prop_assert_eq!(&sh(&work, &["rev-parse", &format!("{b}^{{tree}}")]), &above[j].1, "{}'s tree", b);
        }
    }

    #[test]
    fn a_fold_the_host_refuses_changes_nothing(
        (commits, k) in prop::collection::vec(1..=2usize, 2..=4).prop_flat_map(|c| {
            let n = c.len();
            (Just(c), 1..n)
        }),
        host in prop::sample::select(ProviderKind::ALL.to_vec()),
        fork in prop::option::of(any::<prop::sample::Index>()),
        out in any::<bool>(),
        refused in any::<bool>(),
    ) {
        let (t, work, git) = repo();
        let names = line(&work, &git, &commits);
        let forge = FakeForge::new(host);
        submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
        sh(&work, &["checkout", "-q", if out { &names[k] } else { "main" }]);
        let now = || (
            sh(&work, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads", "refs/remotes"]),
            sh(&work, &["symbolic-ref", "HEAD"]),
            sh(&work, &["status", "--porcelain"]),
            format!("{:?}", Store::load(&git).unwrap().branches),
            forge.list_open_prs().unwrap().iter().map(|p| (p.id, p.destination_branch.clone())).collect::<Vec<_>>(),
            names.iter().map(|b| forge.comments(forge.pr(b).id).unwrap().len()).sum::<usize>(),
        );
        let stranger = fork.map(|i| forge.open_from_fork("bob", &names[i.index(names.len())], "main"));
        let strangers = || stranger.map(|id| forge.get_pr(id).unwrap());
        let as_opened = strangers();
        let p = plan(&git, &forge, &names[k]).unwrap();
        let before = now();
        if refused {
            refuse_pushes(&t.path().join("origin.git"));
            let e = run(&git, &forge, &p, None).unwrap_err();
            prop_assert!(format!("{e:#}").contains("nothing was changed"), "{e:#}");
            prop_assert_eq!(now(), before);
        } else {
            let r = run(&git, &forge, &p, None).unwrap();
            prop_assert!(r.stopped.is_none(), "{:?}", r);
            prop_assert_eq!(forge.pr(&names[k]).state, PrState::Declined);
            if let Some(above) = names.get(k + 1) {
                prop_assert_eq!(&forge.pr(above).destination_branch, &names[k - 1]);
            }
            // Every branch left is on the host as it is here, the folded work with it.
            for b in names.iter().filter(|b| **b != names[k]) {
                prop_assert_eq!(git.remote_tip("origin", b), Some(sh(&work, &["rev-parse", b])), "{} on the host", b);
            }
        }
        prop_assert_eq!(strangers(), as_opened, "a stranger's pull request changed");
    }
}
