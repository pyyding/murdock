//! `branch_states` against real repositories: which state a branch in a given shape of
//! stack comes out in. The decision itself is a table in `state_decision.rs`; these say
//! that a repository in this shape produces those facts.

use murdock_core::config::SyncHow;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::fake::opens;
use murdock_core::forge::{CreatePr, Forge, PrState, ProviderKind};
use murdock_core::stack::newer;
use murdock_core::stack::{Action, BranchState, PrField, branch_states, delete_branch, set_pr_text};
use murdock_core::stack::{Op, Restacked, plan, restack_explain, submit_all, tidy, to_adopt};
use murdock_core::stack::{Store, base_of, dismiss_offer, track};

mod support;
use support::*;

#[test]
fn a_list_load_asks_the_host_about_the_closed_branches_together() {
    let (_t, _work, git, forge) = pushed(ProviderKind::Bitbucket);
    // Closed, so neither branch is in the open list any more and both have to be asked about.
    forge.set_state("feat-a", PrState::Merged);
    forge.set_state("feat-b", PrState::Declined);

    let (batched, one_by_one) = (forge.calls("prs_for_branches"), forge.calls("pr_for_branch"));
    let infos = infos(&git, &forge);
    assert_eq!(forge.calls("prs_for_branches") - batched, 1, "two branches, one question");
    assert_eq!(forge.calls("pr_for_branch"), one_by_one, "the load asks nothing branch by branch");
    let state = |b: &str| infos.iter().find(|i| i.branch == b).map(|i| i.state.clone());
    assert_eq!(state("feat-a"), Some(BranchState::Merged));
    assert_eq!(state("feat-b"), Some(BranchState::Declined));
}

#[test]
fn branch_states_follow_the_loop() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let state = |b: &str| row(&git, &forge, b).map(|i| (i.state, i.behind));

    assert_eq!(state("feat-a"), Some((BranchState::Local { commits: 1 }, false)));
    assert_eq!(state("feat-b").unwrap().0.action(), Some(Action::Submit));

    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    assert_eq!(state("feat-a"), Some((BranchState::Open { approved: false, draft: false }, false)));
    assert_eq!(state("feat-a").unwrap().0.action(), None);

    forge.approve(forge.pr("feat-a").id, "abc").unwrap();
    assert_eq!(state("feat-a").unwrap().0, BranchState::Open { approved: true, draft: false });
    assert_eq!(state("feat-a").unwrap().0.action(), Some(Action::Merge));

    commit(&work, "b2.txt", "more\n", "b: more");
    assert_eq!(state("feat-b"), Some((BranchState::Unpushed { ahead: 1 }, false)));
    assert_eq!(state("feat-b").unwrap().0.action(), Some(Action::Push));

    sh(&work, &["checkout", "-q", "feat-a"]);
    commit(&work, "a2.txt", "more\n", "a: more");
    sh(&work, &["checkout", "-q", "feat-b"]);
    assert_eq!(state("feat-b"), Some((BranchState::Unpushed { ahead: 1 }, true)));
    assert_eq!(state("feat-a"), Some((BranchState::Unpushed { ahead: 1 }, false)));

    // A root behind trunk with a commit to push says both.
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "t.txt", "trunk\n", "trunk moves");
    sh(&work, &["checkout", "-q", "feat-b"]);
    assert_eq!(
        state("feat-a"),
        Some((BranchState::Outdated { onto: "main".into(), ahead: 1, draft: false, new: Some(1) }, false))
    );

    forge.set_state("feat-a", PrState::Merged);
    assert_eq!(state("feat-a").unwrap().0, BranchState::Merged);

    forge.set_author("feat-b", "alice");
    assert_eq!(
        state("feat-b").unwrap().0,
        BranchState::Theirs { author: "alice".into(), review_requested: false, draft: false }
    );
    assert_eq!(state("feat-b").unwrap().0.action(), Some(Action::Review));
}

#[test]
fn a_scoped_token_can_offer_a_fast_forward_push_to_an_open_pr() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    forge.set_author("feat-b", "alice");
    forge.set_source_commit("feat-b", &git.rev_parse("origin/feat-b").unwrap());
    commit(&work, "b2.txt", "more\n", "b: more");

    let branch = row(&git, &forge, "feat-b").unwrap();
    assert_eq!(branch.state, BranchState::Unpushed { ahead: 1 });
    assert_eq!(branch.state.action_label().as_deref(), Some("Push 1 commit"));
}

#[test]
fn stacked_branches_each_hold_their_own_commits_and_no_destination() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat-a"]);
    commit(&work, "a.txt", "a\n", "a: base");
    sh(&work, &["checkout", "-q", "-b", "feat-b"]);
    commit(&work, "b.txt", "b\n", "b: on top");
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let st = states(&git, &forge);
    // The branch under another still holds its own commit: what is built over it does not
    // take it away, or the bottom of every local stack would vanish.
    assert!(
        st.iter().any(|(b, p, s)| b == "feat-a" && p.is_empty() && *s == BranchState::Branch { commits: 1 }),
        "{st:?}"
    );
    assert!(
        st.iter().any(|(b, p, s)| b == "feat-b" && p.is_empty() && *s == BranchState::Branch { commits: 1 }),
        "{st:?}"
    );

    // Two names on one commit are two branches holding the same one commit: neither takes it
    // from the other, and the user is the one who knows which name they meant.
    sh(&work, &["branch", "twin", "feat-b"]);
    let st = states(&git, &forge);
    assert!(st.iter().any(|(b, _, s)| b == "feat-b" && *s == BranchState::Branch { commits: 1 }), "{st:?}");
    assert!(st.iter().any(|(b, _, s)| b == "twin" && *s == BranchState::Branch { commits: 1 }), "{st:?}");
}

#[test]
fn a_stale_local_copy_of_an_integration_branch_is_not_a_row() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "test"]);
    commit(&work, "t.txt", "one\n", "test: first");
    commit(&work, "t.txt", "one\ntwo\n", "test: second");
    sh(&work, &["push", "-q", "origin", "test"]);
    sh(&work, &["checkout", "-q", "-b", "feat-x"]);
    commit(&work, "x.txt", "ex\n", "x: add ex");
    sh(&work, &["checkout", "-q", "-b", "mine", "test"]);
    commit(&work, "m.txt", "mine\n", "mine: add");
    // The team moves `test` on; the local copy stays where it was fetched.
    sh(&work, &["checkout", "-q", "test"]);
    commit(&work, "t.txt", "one\ntwo\nthree\n", "test: third");
    sh(&work, &["push", "-q", "origin", "test"]);
    sh(&work, &["reset", "-q", "--hard", "HEAD~1"]);
    sh(&work, &["checkout", "-q", "mine"]);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.create_pr(&CreatePr { title: "X".into(), ..opens("feat-x", "test") }).unwrap();

    let st = states(&git, &forge);
    // Nothing tells Murdock that `test` is a branch a team integrates into: it is behind its
    // own remote, so there is no work of the user's on it to show.
    assert!(!st.iter().any(|(b, _, _)| b == "test"), "a stale local copy is not a row: {st:?}");
    assert!(st.iter().any(|(b, p, _)| b == "feat-x" && p == "test"), "{st:?}");
    assert!(
        st.iter().any(|(b, p, s)| b == "mine" && p.is_empty() && *s == BranchState::Branch { commits: 1 }),
        "a branch off it is a branch, with no destination guessed for it: {st:?}"
    );
}

#[test]
fn a_branch_that_took_another_in_counts_only_what_it_alone_holds() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat-a"]);
    commit(&work, "a.txt", "one\ntwo\n", "a: add two");
    // A long-lived branch that took feat-a in along the way: feat-a's commit is in its
    // history, and belongs to feat-a.
    sh(&work, &["checkout", "-q", "-b", "integration"]);
    for i in 0..25 {
        commit(&work, "i.txt", &format!("{i}\n"), &format!("i: commit {i}"));
    }
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.create_pr(&CreatePr { title: "A".into(), ..opens("feat-a", "main") }).unwrap();

    let st = states(&git, &forge);
    assert!(
        st.iter()
            .any(|(b, p, s)| b == "integration" && p.is_empty() && *s == BranchState::Branch { commits: 25 }),
        "{st:?}"
    );
}

#[test]
fn a_hand_rebase_is_healed_and_a_branch_off_its_base_is_diverged() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "feat-a"]);
    commit(&work, "a.txt", "one\ntwo\nthree\n", "a: add three");
    let a_tip = sh(&work, &["rev-parse", "feat-a"]);
    let by_branch =
        |s: &[(String, String, BranchState)], b: &str| s.iter().find(|x| x.0 == b).unwrap().clone();

    assert_eq!(by_branch(&states(&git, &forge), "feat-b").2, BranchState::NeedsUpdate);

    sh(&work, &["rebase", "-q", "feat-a", "feat-b"]);
    assert_eq!(by_branch(&states(&git, &forge), "feat-b").2, BranchState::Local { commits: 1 });
    let log = tidy(&git, &forge).unwrap();
    assert!(log.iter().any(|l| l.contains("feat-b: already rebased onto feat-a")), "{log:?}");
    assert_eq!(Store::load(&git).unwrap().get("feat-b").unwrap().base, a_tip);
    assert!(Store::history(&git, 5).unwrap()[0].1.starts_with("heal feat-b"));

    sh(&work, &["rebase", "-q", "--onto", "main", "feat-a", "feat-b"]);
    let (_, parent, state) = by_branch(&states(&git, &forge), "feat-b");
    assert_eq!((parent.as_str(), state.clone()), ("feat-a", BranchState::Diverged));
    assert_eq!(state.action(), Some(Action::Retrack));

    track(&git, "feat-b", "main").unwrap();
    let (_, parent, state) = by_branch(&states(&git, &forge), "feat-b");
    assert_eq!((parent.as_str(), state), ("main", BranchState::Local { commits: 1 }));
}

#[test]
fn a_declined_pr_offers_delete_which_moves_children_up() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    two_level(&work, &git);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    let a = forge.pr("feat-a");
    forge.set_state("feat-a", PrState::Declined);

    let fa = row(&git, &forge, "feat-a").unwrap();
    assert_eq!(fa.state, BranchState::Declined);
    assert_eq!(fa.state.action(), Some(Action::Delete));
    assert_eq!(fa.pr.as_ref().map(|p| p.id), Some(a.id));

    let msg = delete_branch(&git, &forge, "feat-a").unwrap();
    assert!(msg.contains("feat-b now stacks on main"), "{msg}");
    assert!(!git.branch_exists("feat-a"));
    let store = Store::load(&git).unwrap();
    assert!(store.get("feat-a").is_none());
    assert_eq!(store.get("feat-b").unwrap().parent, "main");
    assert_eq!(forge.pr("feat-b").destination_branch, "main");
    assert!(delete_branch(&git, &forge, "feat-b").unwrap_err().to_string().contains("still open"));
}

#[test]
fn a_branch_without_a_pr_counts_as_merged_when_git_says_so() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "feat-a"]);
    commit(&work, "a2.txt", "second\n", "a: second commit");
    sh(&work, &["checkout", "-q", "-b", "empty", "main"]);
    track(&git, "empty", "main").unwrap();
    sh(&work, &["checkout", "-q", "feat-b"]);
    let by_branch = |b: &str| states(&git, &forge).into_iter().find(|x| x.0 == b).unwrap().2;
    assert_eq!(by_branch("feat-a"), BranchState::Local { commits: 2 });
    // Nothing of its own and trunk holds its tip: done, not a pull request of nothing.
    assert_eq!(by_branch("empty"), BranchState::Merged);

    squashes_here(&work, "feat-a");
    sh(&work, &["checkout", "-q", "feat-b"]);
    assert_eq!(by_branch("feat-a"), BranchState::Merged);
    assert_eq!(by_branch("empty"), BranchState::Merged);

    // Tidy retires what the host or git merged; an empty branch is only offered for deleting.
    let log = tidy(&git, &forge).unwrap();
    assert!(log.iter().any(|l| l == "feat-a: merged, branch deleted"), "{log:?}");
    assert!(!git.branch_exists("feat-a"));
    assert!(git.branch_exists("empty"));
    assert_eq!(Store::load(&git).unwrap().get("feat-b").unwrap().parent, "main");
    assert_eq!(by_branch("feat-b"), BranchState::NeedsUpdate);
}

/// Two branches cut from the same commit, both editing the same lines. One is squash-merged
/// into trunk, which lands the other's lines under a commit git cannot match up: the second
/// branch is behind trunk, and merging it would conflict. Behind on its own is not broken
/// (decision 5), but a row that reads `open · waiting for review · behind main` would offer
/// nothing while the host's merge button cannot be used.
#[test]
fn a_branch_trunk_cannot_merge_says_so_rather_than_reading_as_merely_behind() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "first", "main"]);
    commit(&work, "shared.txt", "first's take\n", "first: rewrite shared");
    sh(&work, &["checkout", "-q", "-b", "second", "main"]);
    commit(&work, "shared.txt", "second's take\n", "second: rewrite shared");
    track(&git, "second", "main").unwrap();
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    let state = |b: &str| row(&git, &forge, b).map(|i| (i.state, i.behind));
    assert_eq!(state("second"), Some((BranchState::Open { approved: false, draft: false }, false)));

    // `first` lands as a squash: one new commit on trunk, its own commit left behind.
    squashes_here(&work, "first");
    sh(&work, &["checkout", "-q", "second"]);

    let (got, behind) = state("second").unwrap();
    assert_eq!(got, BranchState::Unmergeable { onto: "main".into() }, "behind and unmergeable");
    assert_eq!(got.pill(), "conflicts with main");
    assert_eq!(got.action(), Some(Action::Update), "the rebase is what resolves it");
    assert!(!behind, "the state says it, so the row does not also say `behind main`");
}

/// The same shape without the overlap: trunk moved on, the branch does not touch what landed.
/// That is *outdated* (2026-11-19): not broken — the host merges it as it is — but said, with
/// Sync, which rebases it onto trunk's tip and pushes it.
#[test]
fn a_pull_request_behind_trunk_is_outdated_and_sync_brings_it_level() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "mine", "main"]);
    commit(&work, "mine.txt", "mine\n", "mine: add");
    track(&git, "mine", "main").unwrap();
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();

    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "theirs.txt", "theirs\n", "someone else: add");
    sh(&work, &["push", "-q", "origin", "main"]);
    sh(&work, &["checkout", "-q", "mine"]);

    let mine = || row(&git, &forge, "mine").unwrap();
    let info = mine();
    assert_eq!(
        info.state,
        BranchState::Outdated { onto: "main".into(), ahead: 0, draft: false, new: Some(1) }
    );
    assert_eq!(info.action(), Some(Action::Sync));
    assert!(!info.behind, "the state says it, so the row does not also say `behind main`");

    murdock_core::stack::update(&git, &forge, "mine").unwrap();
    let info = mine();
    assert_eq!(info.state, BranchState::Open { approved: false, draft: false }, "synced and pushed");
    assert!(!info.behind);
}

/// Two branches, one commit: `top` was grown out of `bottom`, so `bottom`'s only commit is
/// also the oldest commit `top` holds over trunk. Naming a row after a commit gave both rows
/// the same name; a branch is named by the branch, and the commit goes on the line under it.
#[test]
fn two_branches_that_share_a_commit_do_not_share_a_name() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "bottom", "main"]);
    commit(&work, "b.txt", "bee\n", "A branch trunk cannot merge says so");
    sh(&work, &["checkout", "-q", "-b", "top", "bottom"]);
    commit(&work, "t.txt", "tee\n", "What a change touches");
    track(&git, "top", "main").unwrap();

    let named = |b: &str| {
        let i = row(&git, &forge, b).expect("listed");
        (i.title, i.subject)
    };
    assert_eq!(named("bottom"), ("bottom".into(), "A branch trunk cannot merge says so".into()));
    assert_eq!(named("top"), ("top".into(), "What a change touches".into()));

    // A name the user typed for the local pull request is a name Murdock was told, so it wins.
    set_pr_text(&git, "top", "main", PrField::Title, "Code intelligence").unwrap();
    assert_eq!(named("top").0, "Code intelligence");

    // And once the host holds it, the pull request's own title does.
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    assert_eq!(named("top"), ("Code intelligence".into(), String::new()));
}

/// The offer is the whole of "new work was detected": a branch with commits of its own and no
/// destination, until it is answered. Dismissing it is about the work on the branch now, so a
/// commit made afterwards asks again; choosing a destination ends it for good.
#[test]
fn an_offer_lasts_until_it_is_answered() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "fix-auth", "main"]);
    commit(&work, "f.txt", "fix\n", "fix: the probe retries");
    let offered = |b: &str| row(&git, &forge, b).expect("listed").offer;
    assert!(offered("fix-auth"), "a branch committed to today is worth asking about");

    dismiss_offer(&git, "fix-auth").unwrap();
    assert!(!offered("fix-auth"), "waved away");

    commit(&work, "f.txt", "fix\nmore\n", "fix: and the timeout");
    assert!(offered("fix-auth"), "new work on the branch is a new question");

    dismiss_offer(&git, "fix-auth").unwrap();
    track(&git, "fix-auth", "main").unwrap();
    assert!(!offered("fix-auth"), "it is a local pull request now; there is nothing to offer");
    assert!(
        !Store::load(&git).unwrap().dismissed.contains_key("fix-auth"),
        "and the note about the offer goes with it"
    );
}

/// An old branch is still a row — it is in the list in date order with its action in its menu —
/// but Murdock does not walk up and ask about work nobody has touched in months.
#[test]
fn an_offer_goes_quiet_with_the_branch() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "old-spike", "main"]);
    commit_dated(&work, "s.txt", "spike\n", "spike", "2026-01-02T03:04:05+00:00");
    sh(&work, &["checkout", "-q", "main"]);

    let infos = branch_states(&git, &forge, &Store::load(&git).unwrap(), &["old-spike".into()]).unwrap();
    let info = infos.into_iter().find(|i| i.branch == "old-spike").expect("checked out, so listed");
    assert_eq!(info.state, BranchState::Branch { commits: 1 });
    assert!(!info.offer, "a branch nobody has touched in months makes no offer");
}

/// A branch work lands on that is not trunk — `test` — is fast-forwarded by nobody, so after a
/// fetch the local copy sits behind origin's. A branch rebased onto origin's tip holds one
/// commit of its own, and the row, the base and the draft's diff all have to say so rather
/// than counting every commit the local `test` never got.
#[test]
fn a_branch_is_measured_against_its_parents_newest_tip() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "test"]);
    commit(&work, "t.txt", "t\n", "test: one");
    sh(&work, &["push", "-q", "-u", "origin", "test"]);
    commit(&work, "t.txt", "t\nt\n", "test: two");
    commit(&work, "t.txt", "t\nt\nt\n", "test: three");
    sh(&work, &["push", "-q", "origin", "test"]);
    // The local `test` falls two commits behind origin's, the way a fetch leaves it.
    sh(&work, &["reset", "-q", "--hard", "HEAD~2"]);
    sh(&work, &["checkout", "-q", "-b", "feat", "origin/test"]);
    commit(&work, "f.txt", "f\n", "feat: the one commit");
    track(&git, "feat", "test").unwrap();

    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let feat = row(&git, &forge, "feat").unwrap();
    assert_eq!(feat.state, BranchState::Local { commits: 1 });
    assert!(!feat.behind, "rebased onto origin's tip is not behind the parent");
    let origin_tip = git.rev_parse("origin/test").unwrap();
    assert_eq!(Store::load(&git).unwrap().get("feat").unwrap().base, origin_tip);
    assert_eq!(base_of(&git, "feat", Some("test")).unwrap(), origin_tip);
}

/// A squash merge leaves no ancestry, and origin keeps the source branch, so a merged branch
/// that comes back — a worktree recreated from origin, a fresh checkout — reads to git as new
/// work. Its pull request landed with this very tip, so it is not offered again; a newer
/// commit on it is new work and is.
#[test]
fn a_branch_whose_pull_request_was_squash_merged_is_not_offered_again() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "feat-x", "main"]);
    commit(&work, "x.txt", "x\n", "x: add x");
    let tip = sh(&work, &["rev-parse", "HEAD"]);
    forge.create_pr(&CreatePr { title: "X".into(), ..opens("feat-x", "main") }).unwrap();
    forge.set_source_commit("feat-x", &tip);
    forge.set_state("feat-x", PrState::Merged);
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["merge", "--squash", "-q", "feat-x"]);
    sh(&work, &["commit", "-q", "-m", "Merged in feat-x (pull request #1)"]);

    let row = |live: &[String]| {
        let infos = branch_states(&git, &forge, &Store::load(&git).unwrap(), live).unwrap();
        infos.into_iter().find(|i| i.branch == "feat-x")
    };
    assert!(row(&[]).is_none(), "done, and not checked out anywhere: not on the list");
    let held = row(&["feat-x".to_string()]).expect("checked out, so listed");
    assert_eq!(held.state, BranchState::Merged);
    assert!(!held.offer, "merged, and no worktree to remove: nothing to ask");

    sh(&work, &["checkout", "-q", "feat-x"]);
    commit(&work, "x.txt", "x\nmore\n", "x: after the merge");
    sh(&work, &["checkout", "-q", "main"]);
    let after = row(&[]).expect("a commit past the merged one is new work");
    assert!(after.offer && after.pr.is_none(), "{after:?}");
}

/// A pull request opened outside Murdock is never tracked; Sync tracks it onto its destination
/// first, and restacks it like one that was.
#[test]
fn sync_takes_an_untracked_pull_request_onto_its_destination() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "theirs-site", "main"]);
    commit(&work, "mine.txt", "mine\n", "mine: add");
    sh(&work, &["push", "-q", "origin", "theirs-site"]);
    forge
        .create_pr(&CreatePr { title: "opened on the host".into(), ..opens("theirs-site", "main") })
        .unwrap();

    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "theirs.txt", "theirs\n", "someone else: add");
    sh(&work, &["push", "-q", "origin", "main"]);
    sh(&work, &["checkout", "-q", "theirs-site"]);

    let now = || row(&git, &forge, "theirs-site").unwrap();
    assert_eq!(now().state, BranchState::Outdated { onto: "main".into(), ahead: 0, draft: false, new: None });
    murdock_core::stack::update(&git, &forge, "theirs-site").unwrap();
    assert!(Store::load(&git).unwrap().is_tracked("theirs-site"));
    assert_eq!(now().state, BranchState::Open { approved: false, draft: false });
}

/// One never tracked that conflicts straight with trunk is offered the restack that resolves it, by the row and by
/// the command alike. It is planned as the sync of it is, and asked about it writes nothing.
#[test]
fn an_untracked_pull_request_that_conflicts_is_restacked_onto_its_destination() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    for branch in ["site", "hers"] {
        sh(&work, &["checkout", "-q", "-b", branch, "main"]);
        commit(&work, "shared.txt", &format!("{branch}\n"), branch);
        sh(&work, &["push", "-q", "-u", "origin", branch]);
    }
    forge.open_as("ann", "hers", "main");
    forge.create_pr(&CreatePr { title: "opened on the host".into(), ..opens("site", "main") }).unwrap();
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "shared.txt", "trunk\n", "trunk: rewrite shared");
    sh(&work, &["push", "-q", "origin", "main"]);
    sh(&work, &["checkout", "-q", "site"]);

    let row = row(&git, &forge, "site").unwrap();
    assert_eq!(row.state, BranchState::Unmergeable { onto: "main".into() });
    assert_eq!(row.action(), Some(Action::Update));
    assert_eq!(row.op(), Some(Op::Restack { branch: "site".into() }));

    let asked = plan::restack(&git, &forge, "site").unwrap();
    assert_eq!(asked, plan::sync_pr(&git, &forge, "site", SyncHow::Rebase).unwrap());
    assert!(asked.steps.iter().any(|s| s.contains("main")), "{asked:?}");
    let explained = restack_explain(&git, Some(&forge), "site").unwrap();
    assert!(matches!(explained, Restacked::Conflict(_)), "{explained:?}");
    assert!(!Store::load(&git).unwrap().is_tracked("site"), "asking tracks nothing");

    assert_eq!(to_adopt(&git, &forge, "hers").unwrap(), None);
    assert!(plan::restack(&git, &forge, "hers").unwrap().blocked.is_some());
    assert!(restack_explain(&git, Some(&forge), "hers").is_err());
}

/// Sync by merging (`[[repos]] sync = "merge"`) with a commit of its own not pushed: the row
/// has Sync beside its Push, and one press of it merges trunk in and pushes both, rewriting nothing.
#[test]
fn sync_and_push_by_merging_takes_trunk_in_and_the_unpushed_commit_up() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "mine", "main"]);
    commit(&work, "mine.txt", "mine\n", "mine: add");
    track(&git, "mine", "main").unwrap();
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    let pushed = git.rev_parse("mine").unwrap();
    commit(&work, "more.txt", "more\n", "mine: more");

    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "theirs.txt", "theirs\n", "someone else: add");
    sh(&work, &["push", "-q", "origin", "main"]);
    sh(&work, &["checkout", "-q", "mine"]);

    let now = || row(&git, &forge, "mine").unwrap();
    let info = now();
    assert_eq!(
        info.state,
        BranchState::Outdated { onto: "main".into(), ahead: 1, draft: false, new: Some(1) }
    );
    assert_eq!(info.action_label(SyncHow::Rebase).as_deref(), Some("Push 1 commit"));
    assert_eq!(info.says(), "1 commit not pushed · main has 1 new commit");
    let newer = newer::newer(&[&info], &info).unwrap();
    assert_eq!((&*newer.says, newer.offers), ("main has 1 new commit", true));

    let plan = murdock_core::stack::plan::sync_pr(&git, &forge, "mine", SyncHow::Merge).unwrap();
    assert_eq!(plan.steps, ["Merge main into mine with a merge commit", "Push mine to origin"]);
    assert_eq!((plan.moves, plan.forces), (true, false));
    assert!(
        plan.notes.iter().any(|n| n.starts_with("main stays as it is. If there’s a conflict")),
        "{plan:?}"
    );
    murdock_core::stack::sync_pr(&git, &forge, "mine", SyncHow::Merge, None).unwrap();
    assert!(git.is_ancestor(&pushed, "mine"), "a merge rewrites nothing");
    assert!(git.is_ancestor("origin/main", "mine"), "trunk is in");
    assert_eq!(git.rev_parse("origin/mine").unwrap(), git.rev_parse("mine").unwrap(), "and pushed");
    assert_eq!(now().state, BranchState::Open { approved: false, draft: false });
}

/// What waits for a push goes up with the rest, and the plan says so though nothing in it is new to the host.
#[test]
fn a_reworded_commit_is_named_as_going_up_too() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "mine", "main"]);
    commit(&work, "mine.txt", "mine\n", "mine: add");
    track(&git, "mine", "main").unwrap();
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    let says = |n: &str| {
        [SyncHow::Rebase, SyncHow::Merge].map(|how| {
            let plan = plan::sync_pr(&git, &forge, "mine", how).unwrap();
            plan.notes.iter().any(|note| note == n)
        })
    };
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "theirs.txt", "theirs\n", "someone else: add");
    sh(&work, &["push", "-q", "origin", "main"]);
    sh(&work, &["checkout", "-q", "mine"]);
    assert_eq!(says("Includes 1 unpushed commit."), [false; 2]);
    sh(&work, &["commit", "-q", "--amend", "-m", "mine: add it"]);
    assert_eq!(says("Includes 1 unpushed commit."), [true; 2]);

    // Put on trunk by hand, which moves on again: what came with it is no commit of its own.
    sh(&work, &["rebase", "-q", "main"]);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "theirs.txt", "more of theirs\n", "someone else: more");
    sh(&work, &["push", "-q", "origin", "main"]);
    sh(&work, &["checkout", "-q", "mine"]);
    assert_eq!(says("Includes 1 unpushed commit."), [true; 2]);
}

/// Merging in where both changed a line leaves all as it was, and says what stops it and what to do.
#[test]
fn a_merge_in_that_conflicts_names_the_file() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "mine", "main"]);
    commit(&work, "mine.txt", "mine\n", "mine: add");
    track(&git, "mine", "main").unwrap();
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "mine.txt", "theirs\n", "someone else: add");
    sh(&work, &["push", "-q", "origin", "main"]);
    sh(&work, &["checkout", "-q", "mine"]);
    let was = git.rev_parse("mine").unwrap();
    let ran = murdock_core::stack::sync_pr(&git, &forge, "mine", SyncHow::Merge, None).unwrap();
    let why = ran.stopped.expect("it conflicts").reason;
    assert!(
        why.starts_with("Couldn’t merge main into mine. Nothing changed. Conflict in mine.txt."),
        "{why}"
    );
    assert_eq!(git.rev_parse("mine").unwrap(), was);
    assert!(git.is_clean().unwrap());
}

/// Amended here while trunk moved, also where the two clash: the push sends what is here and moves nothing else. Only
/// then is it out of date, or in conflict, and nothing more.
#[test]
fn a_rewritten_branch_is_force_pushed_as_it_is_though_trunk_moved() {
    for clashes in [false, true] {
        let (_t, work, git) = repo();
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        sh(&work, &["checkout", "-q", "-b", "mine", "main"]);
        commit(&work, "mine.txt", "mine\n", "mine: add");
        track(&git, "mine", "main").unwrap();
        submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
        stage(&work, "mine.txt", "mine, better\n");
        sh(&work, &["commit", "-q", "--amend", "--no-edit"]);
        sh(&work, &["checkout", "-q", "main"]);
        commit(&work, if clashes { "mine.txt" } else { "theirs.txt" }, "theirs\n", "someone else: add");
        sh(&work, &["push", "-q", "origin", "main"]);
        sh(&work, &["checkout", "-q", "mine"]);

        let info = row(&git, &forge, "mine").unwrap();
        let moved = if clashes { "conflicts with main" } else { "main has 1 new commit" };
        assert_eq!(info.says(), format!("rewritten, not pushed · {moved}"));
        assert!(!info.behind, "it says so already");
        assert_eq!(info.clashes_with(), clashes.then_some("main"));
        assert_eq!(info.action_label(SyncHow::Rebase).as_deref(), Some("Force push 1 commit"));
        let newer = newer::newer(&[&info], &info).unwrap();
        let says = if clashes { "This branch conflicts with main" } else { "main has 1 new commit" };
        assert_eq!((&*newer.says, newer.offers), (says, true));

        let heads = || sh(&work, &["for-each-ref", "refs/heads"]);
        let (was, tip) = (heads(), git.rev_parse("mine").unwrap());
        murdock_core::stack::resubmit(&git, &forge, "mine", false, &asks_nobody(&git)).unwrap();
        assert_eq!(heads(), was, "nothing here moved");
        assert_eq!(sh(&work, &["ls-remote", "origin", "refs/heads/mine"]).split('\t').next(), Some(&*tip));
        let after = match clashes {
            true => BranchState::Unmergeable { onto: "main".into() },
            false => BranchState::Outdated { onto: "main".into(), ahead: 0, draft: false, new: Some(1) },
        };
        let row = row(&git, &forge, "mine").unwrap();
        assert_eq!((row.state, row.facts.rewrites), (after, false));
    }
}

#[test]
fn hop_checks_out_the_stack_top_and_back_returns_where_the_user_was() {
    use murdock_core::stack::{hop, hop_back, tops};
    let (_tmp, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "main"]);

    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let infos = infos(&git, &forge);
    assert_eq!(tops(&infos, "feat-a"), vec!["feat-b"]);
    assert_eq!(tops(&infos, "feat-b"), vec!["feat-b"]);

    assert!(hop(&git, "feat-b").unwrap().starts_with("checked out feat-b"));
    assert_eq!(git.current_branch().unwrap(), "feat-b");
    assert_eq!(
        Store::load(&git).unwrap().hop.map(|h| (h.from, h.to)),
        Some(("main".into(), "feat-b".into()))
    );

    // A second hop keeps the original starting point.
    hop(&git, "feat-a").unwrap();
    assert_eq!(Store::load(&git).unwrap().hop.unwrap().from, "main");

    // Dirty trees are never switched under the user.
    stage(&work, "a.txt", "one\ntwo\nthree\n");
    let err = hop_back(&git).unwrap_err().to_string();
    assert!(err.contains("1 uncommitted file on feat-a"), "{err}");
    sh(&work, &["reset", "-q", "--hard"]);

    assert_eq!(hop_back(&git).unwrap(), "back on main");
    assert_eq!(git.current_branch().unwrap(), "main");
    assert!(Store::load(&git).unwrap().hop.is_none());
    assert!(hop_back(&git).unwrap_err().to_string().contains("no hop"));
    let history = Store::history(&git, 3).unwrap();
    assert!(history.iter().any(|(_, m)| m.starts_with("back to main from feat-a")), "{history:?}");
}
