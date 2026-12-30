//! Law: no merge deletes a base, here or on the host, by any door, and what is no base goes as it always did; what
//! sits on a base stays on it, and the plan says beforehand that it stays (`stack::bases::Keep`).
//!
//! Source: `docs/stacking-model.md` decisions 17 and 21.
//! Domain: a branch that merges into trunk on the three hosts, by a stack's merge, one merge, or a sync or a tidy after
//! one made elsewhere; put here by its pull request or tracked by hand; protected on the host by name or by a pattern,
//! on GitHub also in a stack it merges in one request; merged into twice, merged once before, merged into once, never, or on a host that cannot say; with a branch of mine on it or not.
//! Held apart: one tracked by hand that merged before, which nobody decided; the bases of the settings; the window's own press
//! (`desktop/src/app/ops.rs`) and the phone's (`oracle_remote_phone.rs`); a host that deletes by its own setting.
//! Reference: `is_base`, read off the case.
//! Production path: `merge::{plan, run, one, sync_after}`, `sync` and `tidy`, the host moving the refs of a real remote.
//! Prove it rejects: `the_reference_tells_a_link_from_a_base`.

mod oracle;
mod support;

use std::path::Path;

use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::{Forge, MergeRequest, ProviderKind};
use murdock_core::git::journal::Recording;
use murdock_core::stack::effect::{Effect, after_plan};
use murdock_core::stack::{Store, adopt, branch_states, merge, sync, tidy, track, untrack};
use proptest::prelude::*;
use support::*;

const SAYS: &str = "develop stays, because others build on it";

#[derive(Debug, Clone, Copy, PartialEq)]
enum Life {
    Protected,
    Pattern,
    TwoMergedIn,
    MergedBefore,
    OneMergedIn,
    None,
    /// The host does not answer which branches it protects.
    Silent,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Door {
    Stack,
    One,
    Sync,
    Tidy,
}

/// Whether it stays. The host's word counts for any branch, its life only for one that nobody made a link of.
fn is_base(life: Life, by_hand: bool) -> bool {
    match life {
        Life::Protected | Life::Pattern | Life::Silent => true,
        Life::MergedBefore => true,
        Life::TwoMergedIn => !by_hand,
        Life::OneMergedIn | Life::None => false,
    }
}

type Made = (tempfile::TempDir, std::path::PathBuf, Recording, FakeForge);

/// `develop` goes into main. Nothing open goes into it now.
fn develop(host: ProviderKind, links: bool, life: Life, (by_hand, child): (bool, bool)) -> Made {
    own_home();
    let (t, work, git) = repo();
    let forge = FakeForge::new(host);
    forge.moves_refs(&t.path().join("origin.git"));
    if links {
        forge.links_stacks();
    }
    let before = |from: &str, onto: &str| {
        let pr = forge.create_pr(&opens(from, onto)).unwrap();
        let req = MergeRequest { close_source_branch: false, ..Default::default() };
        forge.merge(pr.id, &req).unwrap();
    };
    match life {
        Life::Protected => forge.set_shared(&["develop"]),
        Life::Pattern => forge.set_shared(&["dev*"]),
        Life::TwoMergedIn => ["old-a", "old-b"].into_iter().for_each(|old| before(old, "develop")),
        Life::OneMergedIn => before("old-a", "develop"),
        Life::MergedBefore => before("develop", "main"),
        Life::Silent => forge.shared_unknown(),
        Life::None => {}
    }
    sh(&work, &["checkout", "-qb", "develop"]);
    commit(&work, "d.txt", "d\n", "develop: d");
    sh(&work, &["push", "-qu", "origin", "develop"]);
    let head = sh(&work, &["rev-parse", "develop"]);
    let id = forge.create_pr(&opens("develop", "main")).unwrap().id;
    forge.set_head(id, &head);
    sh(&work, &["checkout", "-q", "main"]);
    if by_hand {
        track(&git, "develop", "main").unwrap();
    } else {
        adopt(&git, &forge).unwrap();
    }
    if child {
        sh(&work, &["checkout", "-qb", "feat", "develop"]);
        commit(&work, "f.txt", "f\n", "feat: f");
        track(&git, "feat", "develop").unwrap();
        sh(&work, &["checkout", "-q", "main"]);
    }
    (t, work, git, forge)
}

fn there(work: &Path, b: &str) -> bool {
    !sh(work, &["ls-remote", "origin", &format!("refs/heads/{b}")]).is_empty()
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 96, ..oracle::config() })]

    #[test]
    fn no_merge_deletes_a_base_and_what_is_none_goes(
        host in prop::sample::select(ProviderKind::ALL.to_vec()),
        life in prop::sample::select(vec![
            Life::Protected, Life::Pattern, Life::TwoMergedIn, Life::MergedBefore, Life::OneMergedIn, Life::None, Life::Silent,
        ]),
        door in prop::sample::select(vec![Door::Stack, Door::One, Door::Sync, Door::Tidy]),
        by_hand: bool,
        child: bool,
        links: bool,
    ) {
        prop_assume!(!(by_hand && life == Life::MergedBefore));
        let (_t, work, git, forge) = develop(host, links && host == ProviderKind::GitHub, life, (by_hand, child));
        let stays = is_base(life, by_hand);
        let pr = forge.list_open_prs().unwrap().into_iter().find(|p| p.source_branch == "develop").unwrap();
        let mut req = MergeRequest { head: pr.source_commit.clone(), ..Default::default() };
        let done = match door {
            Door::Stack => {
                let rows = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
                let plan = merge::plan(&git, &forge, &rows, "develop").unwrap();
                let after = after_plan(&git, &forge, &rows, &plan).unwrap();
                let said = after.notes.iter().filter(|n| n.starts_with("develop stays, ")).count();
                prop_assert_eq!(said, usize::from(stays), "{:?}", after);
                let goes = |e: &Effect| matches!(e, Effect::Delete { .. } | Effect::DeleteOnHost { .. });
                prop_assert_eq!(after.effects.iter().any(goes), !stays, "{:?}", after);
                let ran = merge::run(&git, &forge, &plan).unwrap();
                prop_assert!(ran.stopped.is_none(), "{:?}", ran);
                merge::sync_after(&git, &forge, &ran, &after.agreed).unwrap()
            }
            Door::One => {
                let merged = merge::one(Some(&git), &forge, (pr.id, "main"), &req, None, false);
                prop_assert!(matches!(merged, murdock_core::forge::rules::Merge::Landed(_)));
                sync(&git, &forge).unwrap()
            }
            Door::Sync | Door::Tidy => {
                req.close_source_branch = false;
                forge.merge(pr.id, &req).unwrap();
                if door == Door::Sync { sync(&git, &forge) } else { tidy(&git, &forge) }.unwrap()
            }
        };
        prop_assert_eq!(git.branch_exists("develop"), stays, "here: {:?}", done);
        let by_us = matches!(door, Door::Stack | Door::One);
        prop_assert_eq!(there(&work, "develop"), stays || !by_us, "on the host: {:?}", done);
        if stays && life != Life::Silent {
            prop_assert!(done.left.iter().any(|l| l.says == SAYS), "{:?}", done);
            let again = sync(&git, &forge).unwrap();
            prop_assert!(!again.left.iter().any(|l| l.says == SAYS), "said once: {:?}", again);
        }
        if child {
            let on = Store::load(&git).unwrap().get("feat").unwrap().parent.clone();
            prop_assert_eq!(on, if stays { "develop" } else { "main" }, "{:?}", done);
        }
    }
}

/// The other answer than today's, so that this passes once it is decided that way.
#[test]
#[ignore = "docs/oracle.md, Open: A base that was tracked by hand"]
fn one_tracked_by_hand_that_merged_before_stays() {
    let (_t, _work, git, forge) = develop(ProviderKind::Bitbucket, false, Life::MergedBefore, (true, false));
    let pr = forge.list_open_prs().unwrap().remove(0);
    let req = MergeRequest { head: pr.source_commit.clone(), ..Default::default() };
    let _ = merge::one(Some(&git), &forge, (pr.id, "main"), &req, None, false);
    sync(&git, &forge).unwrap();
    assert!(git.branch_exists("develop"));
}

/// Without a checkout one merge asks the host all the same, and a clean-up before any sync leaves what it protects.
#[test]
fn no_checkout_and_no_sync_delete_a_base() {
    let (_t, work, git, forge) = develop(ProviderKind::Bitbucket, false, Life::Protected, (true, false));
    let pr = forge.list_open_prs().unwrap().remove(0);
    let req = MergeRequest { head: pr.source_commit.clone(), ..Default::default() };
    let _ = merge::one(None, &forge, (pr.id, "main"), &req, None, false);
    assert!(there(&work, "develop"));
    let named = ["develop".to_string()];
    let plan = murdock_core::stack::plan::clean_up(&git, &forge, &named).unwrap();
    assert!(plan.steps.is_empty() && plan.notes[0] == SAYS, "{plan:?}");
    let done = murdock_core::stack::clean_up(&git, &forge, &named).unwrap();
    assert!(git.branch_exists("develop") && done.lines() == [SAYS], "{done:?}");
}

/// A reviewer kept for later puts a draft in the store by its pull request: no person made it a link.
#[test]
fn asking_a_reviewer_makes_no_link() {
    let (_t, _work, git, forge) = develop(ProviderKind::GitLab, false, Life::TwoMergedIn, (true, false));
    untrack(&git, "develop").unwrap();
    let mut pr = forge.list_open_prs().unwrap().remove(0);
    (pr.draft, pr.author_is_me) = (true, true);
    let who = forge.members().unwrap().remove(0).id;
    murdock_core::stack::asked::change(Some(&git), &forge, &pr, &[&who], &[]).unwrap();
    assert!(Store::load(&git).unwrap().get("develop").unwrap().adopted);
}

/// A merge on Bitbucket's own page does what the pull request said as it opened.
#[test]
fn a_pull_request_from_a_base_opens_without_deleting_it() {
    for (life, stays) in [(Life::Protected, true), (Life::Silent, true), (Life::None, false)] {
        let (_t, work, git, forge) = develop(ProviderKind::Bitbucket, false, life, (true, false));
        forge.decline(forge.list_open_prs().unwrap()[0].id, None).unwrap();
        sh(&work, &["checkout", "-q", "develop"]);
        let asks = asks_nobody(&git);
        murdock_core::stack::submit_current_branch(&git, &forge, Some("main"), false, &asks).unwrap();
        assert_eq!(forge.list_open_prs().unwrap().len(), 1);
        assert_eq!(forge.told_stay().contains(&"develop".to_string()), stays, "{life:?}");
    }
}

#[test]
fn the_reference_tells_a_link_from_a_base() {
    assert!(is_base(Life::MergedBefore, false));
    assert!(is_base(Life::TwoMergedIn, false) && !is_base(Life::TwoMergedIn, true));
    assert!(is_base(Life::Protected, true) && !is_base(Life::OneMergedIn, false));
}
