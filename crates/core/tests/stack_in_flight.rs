//! How much of a repository one read of In flight looks at: the newest `IN_FLIGHT_ASKED`
//! unplaced branches, a later page for the rest, and nothing asked of a branch trunk holds.

use std::path::Path;

use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::git::Git;
use murdock_core::stack::{IN_FLIGHT_ASKED, Page, Store, in_flight};

mod support;
use support::*;

/// `n` branches off main, each with a commit of its own, the later ones newer by a minute.
fn branches(work: &Path, n: usize) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    for i in 0..n {
        sh(work, &["checkout", "-q", "-b", &format!("feat-{i:02}"), "main"]);
        let when = format!("@{} +0000", now - 3600 + 60 * i as u64);
        commit_dated(work, &format!("f{i}.txt"), "x\n", &format!("feat {i}"), &when);
    }
    sh(work, &["checkout", "-q", "main"]);
}

fn names(git: &Git, live: &[String], page: Page) -> (Vec<String>, usize) {
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let read = in_flight(git, &forge, &Store::load(git).unwrap(), live, page).unwrap();
    (read.rows.into_iter().map(|i| i.branch).collect(), read.unexamined)
}

#[test]
fn the_first_page_is_the_newest_branches_and_says_how_many_it_left() {
    let (_t, work, git) = repo();
    branches(&work, IN_FLIGHT_ASKED + 5);
    let (rows, unexamined) = names(&git, &[], Page::first());
    assert_eq!(rows.len(), IN_FLIGHT_ASKED);
    assert_eq!(unexamined, 5);
    assert_eq!(rows[0], format!("feat-{}", IN_FLIGHT_ASKED + 4), "newest first");
    assert!(!rows.contains(&"feat-00".to_string()), "the oldest are left for the next page");
}

#[test]
fn the_next_page_carries_only_the_drafts_past_the_first() {
    let (_t, work, git) = repo();
    branches(&work, IN_FLIGHT_ASKED + 5);
    // A checked-out branch is the first page's, however old.
    let live = vec!["feat-00".to_string()];
    let (first, _) = names(&git, &live, Page::first());
    assert!(first.contains(&"feat-00".to_string()));
    let (next, unexamined) = names(&git, &live, Page::first().next());
    assert_eq!(unexamined, 0);
    assert_eq!(next, vec!["feat-04", "feat-03", "feat-02", "feat-01"]);
    assert!(next.iter().all(|b| !first.contains(b)), "no row twice");
    assert_eq!(names(&git, &live, Page { offset: 100, limit: 10 }), (vec![], 0));
}

#[test]
fn a_branch_trunk_holds_is_not_a_candidate() {
    let (_t, work, git) = repo();
    branches(&work, 2);
    for i in 0..IN_FLIGHT_ASKED {
        sh(&work, &["branch", &format!("level-{i:02}"), "main"]);
    }
    // Made last, so newest: were they candidates they would take the whole page.
    let (rows, unexamined) = names(&git, &[], Page::first());
    assert_eq!(rows, vec!["feat-01", "feat-00"]);
    assert_eq!(unexamined, 0, "nothing ahead of trunk is nothing to look at later either");
    let (rows, _) = names(&git, &["level-03".into()], Page::first());
    assert!(rows.contains(&"level-03".to_string()), "where the user stands is still a row");
}

/// What the list showed before the prune and the cap: every recent branch `holds` says has
/// commits of its own and has not landed. A small repository, on one page, says the same.
#[test]
fn a_small_repository_reads_as_it_did() {
    let (_t, work, git) = repo();
    branches(&work, 4);
    sh(&work, &["branch", "level", "main"]);
    sh(&work, &["push", "-q", "origin", "feat-01:test"]);
    sh(&work, &["checkout", "-q", "-b", "stacked", "feat-02"]);
    commit(&work, "s.txt", "s\n", "stacked");
    sh(&work, &["checkout", "-q", "main"]);

    let mut old: Vec<String> = ["feat-00", "feat-01", "feat-02", "feat-03", "level", "stacked"]
        .into_iter()
        .filter(|b| git.holds(b).is_ok_and(|h| h.own > 0 && !h.landed))
        .map(String::from)
        .collect();
    let (mut rows, unexamined) = names(&git, &[], Page::first());
    old.sort();
    rows.sort();
    assert_eq!(rows, old);
    assert_eq!(rows, vec!["feat-00", "feat-02", "feat-03", "stacked"]);
    assert_eq!(unexamined, 0);
}
