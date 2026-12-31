//! Law: a merged pull request shows the change it had while it was open, its own files and commits and no other's,
//! however it merged and whoever merged it; where nothing says which commits of a fast-forward were its own, that is
//! said, and it never shows less than its own as if that were all (`session::change_of`).
//!
//! Source: `docs/ui-flow.md` "Reading"; `docs/hosts.md`, what Bitbucket keeps of a merged pull request.
//! Domain: one to three stacked pull requests of one to three commits; squashed, fast-forwarded, rebased or with a
//! merge commit; on Bitbucket, which says where the destination stood, or GitLab, which is not known to; merged here
//! with the sync after it, or by somebody else while the app was closed, their pages read before that or not, the
//! branches tracked here or not, a refresh after it or not; trunk moved before that or not.
//! Reference: the files and the subjects of the commits each branch was made of.
//! Production path: `stack::merge::run_as` and `sync`, or the host alone and then `tidy`, and `change_of` on what the
//! host says of each, as the page reads it.
//! Prove it rejects: `a_stack_read_against_trunk_is_told_apart`.

mod oracle;
mod support;

use std::collections::BTreeSet;

use murdock_core::config::Commits;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, MergeRequest, MergeStrategy, PrState, ProviderKind};
use murdock_core::session::{Change, change_of};
use murdock_core::stack::merge::{plan, plan_as, run_as};
use murdock_core::stack::{Store, branch_states, sync, tidy, track, untrack};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum By {
    Me,
    SomebodyElse { read_before: bool, tracked: bool, refreshed: bool },
}

#[derive(Debug, Clone)]
struct Case {
    commits: Vec<usize>,
    way: MergeStrategy,
    host: ProviderKind,
    by: By,
    trunk_moved: bool,
}

/// What a pull request is made of: its files, which are the subjects of its commits too.
type Own = BTreeSet<String>;

fn shown(git: &murdock_core::git::Git, change: &Change) -> (Own, Own) {
    let files = change.read.diff.files.iter().map(|f| f.path.clone()).collect();
    let commits = git.commits(&change.read.base, &change.read.head).unwrap();
    (files, commits.into_iter().map(|c| c.message.subject).collect())
}

fn a_merged_one_shows_its_own(case: &Case) -> Result<(), TestCaseError> {
    let Case { commits, way, host, by, trunk_moved } = case.clone();
    let (t, work, git) = repo();
    let mut own: Vec<Own> = Vec::new();
    for (j, n) in commits.iter().enumerate() {
        sh(&work, &["checkout", "-q", "-b", &format!("b{j}")]);
        let files: Vec<String> = (0..*n).map(|k| format!("b{j}-{k}.txt")).collect();
        for file in &files {
            commit(&work, file, &format!("{file}\n"), file);
        }
        own.push(files.into_iter().collect());
        track(&git, &format!("b{j}"), &if j == 0 { "main".into() } else { format!("b{}", j - 1) }).unwrap();
    }
    let forge = FakeForge::new(host);
    forge.moves_refs(&t.path().join("origin.git"));
    forge.set_strategies(&[way]);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    let names: Vec<String> = (0..commits.len()).map(|j| format!("b{j}")).collect();
    let ids: Vec<u64> = names.iter().map(|b| forge.pr(b).id).collect();
    let mut heads = names.iter().map(|b| git.rev_parse(b).unwrap()).collect::<Vec<_>>();
    sh(&work, &["checkout", "-q", "main"]);
    if trunk_moved {
        commit(&work, "theirs.txt", "theirs\n", "theirs");
        sh(&work, &["push", "-q", "origin", "main"]);
    }
    let read = |id: u64| change_of(&git, &forge.get_pr(id).unwrap()).unwrap();
    match by {
        By::Me => {
            let top = names.last().unwrap();
            let rows = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
            let plan = match way {
                MergeStrategy::Squash => plan_as(&git, &forge, &rows, top, Commits::One),
                _ => plan(&git, &forge, &rows, top),
            };
            let report = run_as(&git, &forge, &plan.unwrap(), false).unwrap();
            prop_assert!(!report.is_partial(), "{report:?}");
            sync(&git, &forge).unwrap();
        }
        By::SomebodyElse { read_before, tracked, refreshed } => {
            if read_before {
                ids.iter().for_each(|id| drop(read(*id)));
            }
            if !tracked {
                names.iter().rev().for_each(|b| untrack(&git, b).unwrap());
            }
            for (id, head) in ids.iter().zip(&mut heads) {
                forge.update_pr_destination(*id, "main").unwrap();
                // Read once more, while trunk here is still from before the one under it merged.
                if read_before {
                    read(*id);
                }
                let request = MergeRequest {
                    strategy: way,
                    head: Some(head.clone()),
                    close_source_branch: true,
                    ..MergeRequest::default()
                };
                forge.merge(*id, &request).unwrap();
            }
            if refreshed {
                tidy(&git, &forge).unwrap();
            }
        }
    }
    for (j, id) in ids.iter().enumerate() {
        prop_assert_eq!(forge.get_pr(*id).unwrap().state, PrState::Merged);
        let change = read(*id);
        let (files, subjects) = shown(&git, &change);
        let known = !matches!(by, By::SomebodyElse { read_before: false, tracked: false, .. });
        let sure = match way {
            MergeStrategy::Squash | MergeStrategy::MergeCommit => true,
            MergeStrategy::FastForward => known || host == ProviderKind::Bitbucket,
            MergeStrategy::Rebase => known || j == 0,
        };
        prop_assert_eq!(change.unknown, way == MergeStrategy::FastForward && !sure, "b{}: {:?}", j, files);
        if sure {
            prop_assert_eq!(&files, &own[j], "the files of b{}", j);
            prop_assert_eq!(&subjects, &own[j], "the commits of b{}", j);
        } else if !change.unknown {
            prop_assert!(files.is_superset(&own[j]), "b{} shows less than its own: {:?}", j, files);
        }
    }
    Ok(())
}

fn cases() -> impl Strategy<Value = Case> {
    let by = prop_oneof![
        Just(By::Me),
        any::<(bool, bool, bool)>().prop_map(|(read_before, tracked, refreshed)| By::SomebodyElse {
            read_before,
            tracked,
            refreshed
        }),
    ];
    let way = prop_oneof![
        Just(MergeStrategy::Squash),
        Just(MergeStrategy::FastForward),
        Just(MergeStrategy::MergeCommit),
        Just(MergeStrategy::Rebase),
    ];
    let host = prop_oneof![Just(ProviderKind::Bitbucket), Just(ProviderKind::GitLab)];
    let all = (proptest::collection::vec(1..=3usize, 1..=3), way, host, by, any::<bool>());
    all.prop_filter_map(
        "the app merges a stack in two ways, and no fast-forward goes over a moved trunk",
        |it| {
            let (commits, way, host, by, trunk_moved) = it;
            let by_me = matches!(way, MergeStrategy::Squash | MergeStrategy::FastForward);
            let moved = !(trunk_moved && (way == MergeStrategy::FastForward || by == By::Me));
            ((by != By::Me || by_me) && moved).then_some(Case { commits, way, host, by, trunk_moved })
        },
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: oracle::config().cases / 32, ..oracle::config() })]

    #[test]
    fn a_merged_pull_request_shows_the_change_it_had(case in cases()) {
        a_merged_one_shows_its_own(&case)?;
    }
}

/// The two stacks people land every day, each both ways.
#[test]
fn a_stack_of_three_shows_three_changes_however_it_merged() {
    for way in [MergeStrategy::Squash, MergeStrategy::FastForward] {
        let elsewhere =
            [true, false].map(|b| By::SomebodyElse { read_before: b, tracked: b, refreshed: true });
        for by in [By::Me].into_iter().chain(elsewhere) {
            let host = ProviderKind::Bitbucket;
            let case = Case { commits: vec![1, 2, 1], way, host, by, trunk_moved: false };
            a_merged_one_shows_its_own(&case).unwrap_or_else(|e| panic!("{case:?}: {e}"));
        }
    }
}

#[test]
fn a_stack_read_against_trunk_is_told_apart() {
    let (_t, work, git) = repo();
    for b in ["b0", "b1"] {
        sh(&work, &["checkout", "-q", "-b", b]);
        commit(&work, &format!("{b}-0.txt"), "x\n", &format!("{b}-0.txt"));
    }
    let read = git.diff_pull_request_at(1, "main", &git.rev_parse("b1").unwrap()).unwrap();
    let whole = Change { read, base: None, unknown: false };
    let own: Own = ["b1-0.txt".to_string()].into();
    assert_ne!(shown(&git, &whole), (own.clone(), own));
}

/// Its head was never here and the branch it went to is gone from the host: what landed is here, so it opens.
#[test]
fn one_opens_whose_destination_is_long_gone() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "b0"]);
    commit(&work, "b0.txt", "x\n", "b0.txt");
    sh(&work, &["push", "-q", "origin", "b0"]);
    track(&git, "b0", "main").unwrap();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    let pr = murdock_core::forge::PullRequest {
        state: PrState::Merged,
        destination_branch: "long-gone".into(),
        merge_commit: git.rev_parse("b0").ok(),
        source_commit: Some("f".repeat(40)),
        ..forge.pr("b0")
    };
    let read = change_of(&git, &pr).unwrap();
    assert_eq!(shown(&git, &read).0, Own::from(["b0.txt".to_string()]));
}
