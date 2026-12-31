//! What a branch whose parent was deleted outside the app goes on to: `docs/stacking-model.md` 34.

use murdock_core::forge::{Forge, PrState, ProviderKind, cache::Cached, fake::FakeForge};
use murdock_core::git::journal::Recording;
use murdock_core::stack::{Store, branch_states, parent_gone, plan, put_on, stack_of, sync, track};
use std::path::{Path, PathBuf};

mod support;
use support::*;

/// main ← alpha ← beta ← gamma ← delta, and sigma on alpha, one commit each.
fn world() -> (tempfile::TempDir, PathBuf, Recording, FakeForge) {
    let (dir, work, git) = repo();
    family(&work, &git, [1; 5]);
    (dir, work, git, FakeForge::new(ProviderKind::Bitbucket))
}

fn deletes(work: &Path, branch: &str) {
    sh(work, &["branch", "-q", "-D", branch]);
    if !sh(work, &["branch", "-r", "--list", &format!("origin/{branch}")]).is_empty() {
        sh(work, &["push", "-q", "origin", &format!(":{branch}")]);
    }
}

fn has(work: &Path, branch: &str, files: &[&str]) {
    let all = sh(work, &["ls-tree", "-r", "--name-only", branch]);
    for file in files {
        assert!(all.lines().any(|f| f == *file), "{branch} lost {file}: {all}");
    }
}

fn parent_of(git: &Recording, branch: &str) -> String {
    Store::load(git).unwrap().get(branch).unwrap().parent.clone()
}

#[test]
fn one_merged_into_a_branch_that_had_landed_before_is_not_called_landed() {
    let (dir, work, git, forge) = world();
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    merges(&dir.path().join("origin.git"), &forge, "alpha");
    // Into what is left of alpha, which trunk never sees.
    forge.set_source_commit("beta", &sh(&work, &["rev-parse", "beta"]));
    forge.set_state("beta", PrState::Merged);
    sh(&work, &["fetch", "-q"]);
    deletes(&work, "alpha");
    deletes(&work, "beta");

    let gone = parent_gone(&git, Some(&forge), &Store::load(&git).unwrap(), "gamma").unwrap().unwrap();
    assert_eq!((gone.onto.as_str(), gone.landed), ("main", false));
    put_on(
        &git,
        &forge,
        "gamma",
        "main",
        plan::put_on(&git, &forge, "gamma", "main").unwrap().shown().unwrap(),
    )
    .unwrap();
    has(&work, "gamma", &["alpha-1", "beta-1", "gamma-1"]);
    has(&work, "delta", &["alpha-1", "beta-1", "gamma-1", "delta-1"]);
}

#[test]
fn deleting_a_branch_whose_parent_is_gone_keeps_what_is_nowhere_else() {
    let (_t, work, git, forge) = world();
    deletes(&work, "alpha");
    adds(&work, "later");
    let told = plan::delete(&git, &forge, "beta").unwrap();
    let says = "gamma stacks on main after, and takes 2 commits along that main has not";
    assert!(told.notes.iter().any(|n| n.starts_with(says)), "{told:?}");

    deletes_here(&git, &forge, "beta").unwrap();
    update(&git, &forge, "gamma").unwrap();
    has(&work, "gamma", &["later", "alpha-1", "beta-1", "gamma-1"]);
}

#[test]
fn what_was_shown_is_put_or_nothing_is() {
    let (_t, work, git, forge) = world();
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    forge.set_state("alpha", PrState::Declined);
    deletes(&work, "alpha");
    adds(&work, "later");
    let shown = plan::put_on(&git, &forge, "beta", "main").unwrap();
    assert!(shown.notes.iter().any(|n| n.contains("takes 1 commit of alpha along")), "{shown:?}");

    // The host says something else by the time it is pressed: what would run now is a restack and a push.
    forge.set_source_commit("alpha", &sh(&work, &["rev-parse", "beta^"]));
    forge.set_merge_commit("alpha", &sh(&work, &["rev-parse", "main"]));
    forge.set_state("alpha", PrState::Merged);
    let at = sh(&work, &["for-each-ref"]);
    let e = put_on(&git, &forge, "beta", "main", shown.shown().unwrap()).unwrap_err();
    assert!(e.is::<plan::Moved>(), "{e:#}");
    assert_eq!(sh(&work, &["for-each-ref"]), at);
}

#[test]
fn a_commit_that_came_to_where_it_goes_is_another_plan() {
    let (_t, work, git, forge) = world();
    deletes(&work, "alpha");
    let shown = plan::put_on(&git, &forge, "beta", "main").unwrap();
    adds(&work, "later");
    let e = put_on(&git, &forge, "beta", "main", shown.shown().unwrap()).unwrap_err();
    assert!(e.is::<plan::Moved>(), "{e:#}");
}

#[test]
fn a_sync_never_puts_a_branch_on_one_that_is_gone() {
    let (dir, work, git, forge) = world();
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    merges(&dir.path().join("origin.git"), &forge, "alpha");
    deletes(&work, "alpha");
    let beta = forge.pr("beta").id;
    forge.update_pr_destination(beta, "main").unwrap();
    merges(&dir.path().join("origin.git"), &forge, "beta");
    let said = sync(&git, &forge).unwrap();
    assert_eq!(parent_of(&git, "gamma"), "main", "{said:?}");
    has(&work, "gamma", &["gamma-1"]);
}

#[test]
fn a_stack_ends_where_a_branch_of_it_is_gone() {
    let (_t, work, git, _) = world();
    deletes(&work, "beta");
    let store = Store::load(&git).unwrap();
    let names = |b: &str| -> Vec<String> {
        stack_of(&git, &store, b).unwrap().into_iter().map(|e| e.branch).collect()
    };
    assert_eq!(names("alpha"), ["alpha", "sigma"]);
    assert_eq!(names("delta"), ["gamma", "delta"]);
}

#[test]
fn a_sync_says_nothing_of_what_is_somebody_elses() {
    let (_t, work, git, forge) = world();
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    deletes(&work, "alpha");
    forge.set_author("sigma", "Dot");
    let said = sync(&git, &forge).unwrap();
    let tells =
        |b: &str| said.done.iter().any(|l| l.starts_with(&format!("{b} sat on alpha, which is gone")));
    assert!(tells("beta") && !tells("sigma"), "{said:?}");
}

/// `alpha` is amended, `beta` taken along with git alone, and `alpha` deleted before anything here read it.
#[test]
fn a_rebase_by_hand_makes_nothing_landed() {
    let (_t, work, git, forge) = world();
    let old = sh(&work, &["rev-parse", "alpha"]);
    amends(&work, "alpha", "alpha said better");
    sh(&work, &["rebase", "-q", "--onto", "alpha", &old, "beta"]);
    sh(&work, &["checkout", "-q", "main"]);
    deletes(&work, "alpha");

    let gone = parent_gone(&git, Some(&forge), &Store::load(&git).unwrap(), "beta").unwrap().unwrap();
    assert!(!gone.landed, "{gone:?}");
    let plan = plan::put_on(&git, &forge, "beta", "main").unwrap();
    let says = "What beta had of alpha cannot be told, so all 2 commits count as its own";
    assert_eq!(plan.notes, [says]);
    put_on(&git, &forge, "beta", "main", plan.shown().unwrap()).unwrap();
    has(&work, "beta", &["alpha-1", "beta-1"]);
}

#[test]
fn one_cut_before_its_parent_had_a_commit_says_nothing_of_that() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    for (branch, on) in [("low", "main"), ("top", "low")] {
        sh(&work, &["checkout", "-q", "-b", branch, on]);
        murdock_core::stack::track(&git, branch, on).unwrap();
    }
    adds(&work, "top-1");
    sh(&work, &["checkout", "-q", "low"]);
    adds(&work, "low-1");
    sh(&work, &["checkout", "-q", "main"]);
    deletes(&work, "low");

    let gone = parent_gone(&git, Some(&forge), &Store::load(&git).unwrap(), "top").unwrap().unwrap();
    assert_eq!((gone.onto.as_str(), gone.landed), ("main", false));
    assert_eq!(plan::put_on(&git, &forge, "top", "main").unwrap().notes, Vec::<String>::new());
}

/// `beta` merged on the host with `alpha` in it: nothing of it is missing where `gamma` goes.
#[test]
fn deleting_one_that_merged_takes_nothing_along() {
    let (dir, work, git, forge) = world();
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    forge.set_state("alpha", PrState::Declined);
    forge.update_pr_destination(forge.pr("beta").id, "main").unwrap();
    merges(&dir.path().join("origin.git"), &forge, "beta");
    sh(&work, &["pull", "-q", "origin", "main"]);
    forge.set_merge_commit("beta", &sh(&work, &["rev-parse", "main"]));
    deletes(&work, "alpha");

    let notes = plan::delete(&git, &forge, "beta").unwrap().notes;
    assert!(notes.contains(&"gamma stacks on main after".to_string()), "{notes:?}");
    deletes_here(&git, &forge, "beta").unwrap();
    update(&git, &forge, "gamma").unwrap();
    assert_eq!(sh(&work, &["rev-list", "--count", "main..gamma"]), "1");
    has(&work, "gamma", &["alpha-1", "beta-1", "gamma-1"]);
}

/// Each was asked about alone, one after the other: a round trip for every one.
#[test]
fn the_list_asks_about_all_that_is_gone_in_the_question_it_asks_anyway() {
    let (_t, work, git, forge) = world();
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    for n in 0..5 {
        for (branch, on) in
            [(format!("under-{n}"), "main".into()), (format!("over-{n}"), format!("under-{n}"))]
        {
            sh(&work, &["checkout", "-q", "-b", &branch, &on]);
            adds(&work, &branch);
            track(&git, &branch, &on).unwrap();
        }
    }
    let gone: Vec<String> =
        (0..5).map(|n| format!("under-{n}")).chain(["alpha".into(), "beta".into()]).collect();
    gone.iter().for_each(|b| deletes(&work, b));
    let fake = std::sync::Arc::new(forge);
    let cached = Cached::new(fake.clone());
    let before = fake.calls("prs_for_branches");
    let rows = branch_states(&git, &cached, &Store::load(&git).unwrap(), &[]).unwrap();
    assert_eq!(fake.calls("prs_for_branches") - before, 1);
    let sat: Vec<_> = rows.iter().filter_map(|r| r.facts.parent_gone.as_ref()).map(|g| &g.parent).collect();
    assert_eq!(sat.len(), 7, "the five, and gamma and sigma: {sat:?}");
    assert!(sat.iter().all(|p| gone.contains(p)));
}

#[test]
fn a_host_that_says_nothing_of_what_is_gone_leaves_the_list_as_git_has_it() {
    let (_t, work, git, forge) = world();
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    // An open one is in the list, and not asked about.
    forge.set_state("alpha", PrState::Declined);
    deletes(&work, "alpha");
    let fake = std::sync::Arc::new(forge);
    let cached = Cached::new(fake.clone());
    cached.list_open_prs().unwrap();
    cached.prs_for_branches(&["beta", "gamma", "delta", "sigma"]).unwrap();
    fake.fail_next("prs_for_branches", 1, "the host is down");
    let rows = branch_states(&git, &cached, &Store::load(&git).unwrap(), &[]).unwrap();
    let beta = rows.iter().find(|r| r.branch == "beta").unwrap().facts.parent_gone.clone().unwrap();
    assert_eq!((beta.parent.as_str(), beta.onto.as_str()), ("alpha", "main"));
}
