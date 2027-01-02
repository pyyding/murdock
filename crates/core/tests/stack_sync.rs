//! Sync and tidy: what the stack does once something below it has merged.

use std::path::Path;

use murdock_core::flow::Next;
use murdock_core::forge::cache::Cached;
use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::{Forge, MergeRequest, MergeStrategy, PrState, ProviderKind};
use murdock_core::stack::{Action, BranchState, PutsBack, branch_states, plan, tidy};
use murdock_core::stack::{
    Store, clean_up, dismiss_offer, retire_worktree, sync, sync_after_merge, sync_agreed, tidy_agreed, track,
    untrack,
};

mod support;
use support::*;

#[test]
fn sync_after_parent_merge_reparents_retargets_and_restacks() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);

    // Squash-merge feat-a on the "host": main gets one commit with feat-a's tree.
    squashes_here(&work, "feat-a");
    sh(&work, &["reset", "-q", "--hard", "HEAD~1"]);
    forge.set_state("feat-a", PrState::Merged);
    sh(&work, &["checkout", "-q", "feat-b"]);

    let log = sync(&git, &forge).unwrap();
    assert!(log.iter().any(|l| l.contains("feat-a: merged, branch deleted")), "{log:?}");
    assert!(log.iter().any(|l| l.contains("feat-b: destination feat-a → main")), "{log:?}");
    assert!(log.iter().any(|l| l == "#2 feat-b: restacked and pushed"), "{log:?}");

    assert!(!git.branch_exists("feat-a"));
    assert_eq!(git.current_branch().unwrap(), "feat-b");
    assert_eq!(sh(&work, &["rev-parse", "main"]), sh(&work, &["rev-parse", "origin/main"]));
    assert_eq!(sh(&work, &["rev-list", "--count", "main..feat-b"]), "1");
    assert_eq!(sh(&work, &["log", "-1", "--format=%s", "feat-b"]), "b: add bee");
    let store = Store::load(&git).unwrap();
    assert!(store.get("feat-a").is_none());
    assert_eq!(store.get("feat-b").unwrap().parent, "main");
    assert_eq!(store.get("feat-b").unwrap().base, sh(&work, &["rev-parse", "main"]));
    assert_eq!(forge.pr("feat-b").destination_branch, "main");
    assert_eq!(sh(&work, &["rev-parse", "origin/feat-b"]), sh(&work, &["rev-parse", "feat-b"]));
    assert_eq!(
        store.get("feat-b").unwrap().upstream.as_ref().unwrap().head,
        sh(&work, &["rev-parse", "feat-b"])
    );
}

/// It told the host nothing, so it can be undone, and the plan of that says what stays as it is.
#[test]
fn the_undo_of_a_sync_says_that_what_merged_stays_merged() {
    use murdock_core::git::journal::{By, recorded};
    let (t, work, git) = repo();
    commit(&work, "main.txt", "main\n", "main");
    sh(&work, &["push", "-q", "origin", "main"]);
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "feat.txt", "feat\n", "feat");
    track(&git, "feat", "main").unwrap();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    merges(&t.path().join("origin.git"), &forge, "feat");
    let plain = murdock_core::git::Git::open(&work).unwrap();
    let (ran, record) = recorded(&plain, By::Command, "sync", |git| sync(git, &forge)).unwrap();
    let ran = ran.unwrap();
    assert!(ran.done.contains(&"The checkout is on main now, as feat is deleted".to_string()), "{ran:?}");
    let entry = record.back().expect("only this clone changed");
    let says = "feat stays merged on the host: no undo takes a merge back";
    assert!(entry.says(&plain).iter().any(|l| l == says), "{:?}", entry.says(&plain));
}

/// main ← alpha ← beta ← gamma ← delta, and sigma on alpha. Alpha is squash merged and its branch deleted,
/// which GitHub and GitLab answer by moving what went there and Bitbucket does not.
#[test]
fn a_sync_and_a_fold_after_a_squash_merge_end_the_same_on_every_host() {
    use murdock_core::stack::{fold, merge};
    let runs = ProviderKind::ALL.into_iter().flat_map(|kind| [(kind, false), (kind, true)]);
    let ends = runs.map(|(kind, through_cache)| {
        let (t, work, git) = repo();
        family(&work, &git, [2; 5]);
        let forge = std::sync::Arc::new(FakeForge::new(kind));
        let host: std::sync::Arc<dyn Forge> = match through_cache {
            true => std::sync::Arc::new(Cached::new(forge.clone())),
            false => forge.clone(),
        };
        forge.moves_refs(&t.path().join("origin.git"));
        submit_all(&git, host.as_ref(), &asks_nobody(&git)).unwrap();
        for branch in ["alpha", "beta", "gamma"] {
            forge.open_from_fork("bob", branch, "main");
        }
        merges_there(&work, &forge, "alpha", true);
        let moved = forge.pr("beta").destination_branch == "main";
        assert_eq!(moved, kind != ProviderKind::Bitbucket, "{kind:?}");
        host.invalidate_cache();
        let rows = branch_states(&git, host.as_ref(), &Store::load(&git).unwrap(), &[]).unwrap();
        let of_alpha: Vec<_> = rows.iter().filter(|r| r.branch == "alpha").map(|r| &r.state).collect();
        assert_eq!(of_alpha, [&BranchState::Merged], "{kind:?}");
        assert_eq!(
            merge::chain_of(&rows, &forge.get_pr(7).unwrap()),
            [""; 0],
            "bob's beta takes none of mine"
        );
        assert_eq!(merge::chain_of(&rows, &forge.pr("beta")), ["beta"]);
        let synced = sync(&git, host.as_ref()).unwrap();
        assert!(!git.branch_exists("alpha"), "{kind:?}: {synced:?}");
        let plan = fold::plan(&git, host.as_ref(), "gamma").unwrap();
        let folded = fold::run(&git, host.as_ref(), &plan, None).unwrap();
        assert!(folded.stopped.is_none(), "{kind:?}: {folded:?}");
        let prs: Vec<_> = (1..=8)
            .map(|id| forge.get_pr(id).unwrap())
            .map(|p| (p.source_branch, p.from_fork, p.state, p.destination_branch))
            .collect();
        let trees = ["main", "beta", "delta", "sigma"].map(|b| {
            let there = git.remote_tip("origin", b).unwrap();
            assert_eq!(there, sh(&work, &["rev-parse", b]), "{kind:?}: {b}");
            sh(&work, &["rev-parse", &format!("{b}^{{tree}}")])
        });
        let parents: Vec<_> =
            Store::load(&git).unwrap().branches.iter().map(|(b, t)| (b.clone(), t.parent.clone())).collect();
        (prs, trees, parents)
    });
    let ends: Vec<_> = ends.collect();
    let of = |branch: &str| ends[0].0.iter().find(|p| p.0 == branch && !p.1).unwrap();
    assert_eq!((of("gamma").2, &*of("delta").3, &*of("sigma").3), (PrState::Declined, "beta", "main"));
    assert!(ends[0].0.iter().filter(|p| p.1).all(|p| p.2 == PrState::Open && p.3 == "main"));
    for end in &ends[1..] {
        assert_eq!(*end, ends[0]);
    }
}

/// `branch -D` refuses a branch a linked worktree has checked out. The worktree is the user's
/// directory, so the branch is kept rather than forced, and one refusal must not stop the
/// branches after it from being retired.
#[test]
fn tidy_keeps_a_merged_branch_a_worktree_holds_and_retires_the_rest() {
    let (tmp, work, git) = repo();
    for (b, file) in [("feat-a", "a2.txt"), ("feat-b", "b2.txt")] {
        sh(&work, &["checkout", "-q", "-b", b, "main"]);
        commit(&work, file, "x\n", &format!("{b}: add"));
        track(&git, b, "main").unwrap();
    }
    sh(&work, &["checkout", "-q", "main"]);
    for b in ["feat-a", "feat-b"] {
        sh(&work, &["merge", "--squash", "-q", b]);
        sh(&work, &["commit", "-q", "-m", &format!("Merged in {b}")]);
    }
    sh(&work, &["push", "-q", "origin", "main"]);
    let held = tmp.path().join("wt-a");
    sh(&work, &["worktree", "add", "-q", held.to_str().unwrap(), "feat-a"]);

    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let log = tidy(&git, &forge).unwrap();
    assert_eq!(log.left[0].says, "feat-a stays here: it is open in a worktree");
    assert!(git.branch_exists("feat-a"));
    assert!(held.join("a2.txt").exists());
    assert!(log.iter().any(|l| l == "feat-b: merged, branch deleted"), "{log:?}");
    assert!(!git.branch_exists("feat-b"));
    let store = Store::load(&git).unwrap();
    assert!(store.get("feat-a").is_some());
    assert!(store.get("feat-b").is_none());

    let live = vec!["main".to_string(), "feat-a".to_string()];
    let row = |live: &[String]| {
        branch_states(&git, &forge, &Store::load(&git).unwrap(), live)
            .unwrap()
            .into_iter()
            .find(|i| i.branch == "feat-a")
            .expect("listed")
    };
    let a = row(&live);
    assert_eq!(a.state, BranchState::Merged);
    assert!(a.offer);
    assert!(a.worktree.as_ref().is_some_and(|p| p.ends_with("wt-a")), "{:?}", a.worktree);
    dismiss_offer(&git, "feat-a").unwrap();
    assert!(!row(&live).offer);

    std::fs::write(held.join("a2.txt"), "edited, not committed\n").unwrap();
    let at = git.rev_parse("feat-a").unwrap();
    let blocked = plan::remove_worktree(&git, "feat-a").unwrap().blocked.unwrap_or_default();
    assert!(blocked.contains("a2.txt"), "{blocked}");
    let err = retire_worktree(&git, &forge, "feat-a", &at).unwrap_err().to_string();
    assert!(err.contains("a2.txt") && err.contains("nobody committed"), "{err}");
    assert!(git.branch_exists("feat-a"));
    assert!(held.join("a2.txt").exists());
    sh(&held, &["checkout", "-q", "--", "a2.txt"]);
    assert_eq!(plan::remove_worktree(&git, "feat-a").unwrap().blocked, None);
    let said = retire_worktree(&git, &forge, "feat-a", &at).unwrap();
    assert!(said.starts_with("feat-a: worktree at ") && said.ends_with("removed, branch deleted"), "{said}");
    assert!(!held.exists());
    assert!(!git.branch_exists("feat-a"));
    let listed =
        std::process::Command::new("git").args(["worktree", "list"]).current_dir(&work).output().unwrap();
    assert!(!String::from_utf8_lossy(&listed.stdout).contains("wt-a"), "git still lists the worktree");
    assert!(Store::load(&git).unwrap().get("feat-a").is_none());
}

#[test]
fn sync_carries_on_when_trunk_has_commits_of_its_own() {
    let (_t, work, git) = repo();

    // A commit made straight on trunk (decision 18), with the branch of the change taken off
    // it: the host's squash swallows trunk's commit along with the branch's, so trunk can
    // never fast-forward onto origin again and is not patch-equivalent to anything there.
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "t.txt", "trunk\n", "on trunk");
    sh(&work, &["checkout", "-q", "-b", "feat-a"]);
    commit(&work, "a.txt", "one\ntwo\n", "a: add two");
    track(&git, "feat-a", "main").unwrap();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();

    // Squash-land feat-a on origin/main without moving local main.
    sh(&work, &["checkout", "-q", "-b", "host", "origin/main"]);
    sh(&work, &["merge", "--squash", "-q", "feat-a"]);
    sh(&work, &["commit", "-q", "-m", "Merged in feat-a (pull request #1)"]);
    sh(&work, &["push", "-q", "origin", "host:main"]);
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["branch", "-q", "-D", "host"]);
    forge.set_state("feat-a", PrState::Merged);

    let log = sync(&git, &forge).unwrap();
    assert!(
        log.left[0]
            .says
            .starts_with("main was not updated: it has commits that are not on origin/main. Push them "),
        "{log:?}"
    );
    assert!(log.iter().any(|l| l.contains("feat-a: merged, branch deleted")), "{log:?}");
    assert!(!git.branch_exists("feat-a"));
    assert!(Store::load(&git).unwrap().get("feat-a").is_none());
    assert_eq!(sh(&work, &["log", "-1", "--format=%s", "main"]), "on trunk");
}

/// A teammate put the one on it onto trunk by itself, and it merged so: nothing of what was under it landed.
#[test]
fn a_pull_request_whose_child_was_put_on_trunk_is_not_closed_as_landed() {
    let (t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    let origin = t.path().join("origin.git");
    forge.moves_refs(&origin);
    let hers = clone_at(&origin, "hers", "feat-b");
    sh(&hers, &["rebase", "-q", "--onto", "origin/main", "HEAD^"]);
    sh(&hers, &["push", "-q", "-f"]);
    forge.set_destination("feat-b", "main");
    merges(&origin, &forge, "feat-b");

    let report = sync(&git, &forge).unwrap();
    assert!(report.asks.is_empty(), "{report:?}");
    assert_eq!(forge.pr("feat-a").state, PrState::Open);
    assert!(tips(&work).contains_key("feat-a"));
}

/// It landed nowhere, so its commits stay on it and on what sits on it, here and on origin.
#[test]
fn a_declined_branch_with_a_commit_since_keeps_all_of_its_commits() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    forge.set_source_commit("feat-a", &sh(&work, &["rev-parse", "feat-a"]));
    let titles = |of: &str| sh(&work, &["log", "--format=%s", &format!("origin/main..{of}")]);
    let was = titles("feat-a");
    forge.set_state("feat-a", PrState::Declined);
    sh(&work, &["checkout", "-q", "feat-a"]);
    commit(&work, "late.txt", "late\n", "a: late commit");
    sh(&work, &["checkout", "-q", "main"]);

    let log = sync(&git, &forge).unwrap();
    assert_eq!(titles("feat-a"), format!("a: late commit\n{was}"), "{log:?}");
    assert!(titles("feat-b").ends_with(&was) && titles("origin/feat-b").ends_with(&was), "{log:?}");
    let says = "#1 was declined, and feat-a has commits since, so all of it stays as it is. Push feat-a for a new \
                pull request, or delete it";
    assert_eq!(log.left.iter().map(|l| l.typed()).collect::<Vec<_>>(), [says]);
}

#[test]
fn commits_past_a_merged_pr_are_a_new_draft_that_sync_restacks_onto_trunk() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    forge.set_source_commit("feat-a", &sh(&work, &["rev-parse", "feat-a"]));

    squashes_here(&work, "feat-a");
    sh(&work, &["reset", "-q", "--hard", "HEAD~1"]);
    forge.set_state("feat-a", PrState::Merged);

    sh(&work, &["checkout", "-q", "feat-a"]);
    commit(&work, "late.txt", "late\n", "a: late commit");
    sh(&work, &["checkout", "-q", "feat-b"]);

    let merged = sh(&work, &["rev-parse", "--short=12", "origin/feat-a"]);
    let log = sync(&git, &forge).unwrap();
    let said = format!("feat-a: #1 merged at {merged}; 1 commit since are a new draft");
    assert!(log.contains(&said), "{log:?}");
    assert!(git.branch_exists("feat-a"));
    // Only the late commit survives the restack; the merged ones are trunk's squash now.
    assert_eq!(sh(&work, &["log", "--format=%s", "main..feat-a"]), "a: late commit");
    assert_eq!(sh(&work, &["log", "--format=%s", "feat-a..feat-b"]), "b: add bee");
    assert_eq!(Store::load(&git).unwrap().get("feat-b").unwrap().parent, "feat-a");
    assert_eq!(forge.pr("feat-b").destination_branch, "feat-a");
    assert!(
        states(&git, &forge).iter().any(|(b, _, s)| b == "feat-a" && *s == BranchState::Local { commits: 1 })
    );
}

#[test]
fn a_branch_recreated_under_a_merged_prs_name_is_a_fresh_draft() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat-a"]);
    commit(&work, "a.txt", "one\ntwo\n", "a: add two");
    track(&git, "feat-a", "main").unwrap();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    forge.set_source_commit("feat-a", &sh(&work, &["rev-parse", "feat-a"]));

    squashes_here(&work, "feat-a");
    forge.set_state("feat-a", PrState::Merged);
    let log = tidy(&git, &forge).unwrap();
    assert!(log.iter().any(|l| l == "feat-a: merged, branch deleted"), "{log:?}");

    sh(&work, &["checkout", "-q", "-b", "feat-a"]);
    commit(&work, "c.txt", "sea\n", "a: second life");
    let st = states(&git, &forge);
    assert!(
        st.iter().any(|(b, p, s)| b == "feat-a" && p.is_empty() && *s == BranchState::Branch { commits: 1 }),
        "{st:?}"
    );
    assert!(tidy(&git, &forge).unwrap().is_empty());
    assert!(git.branch_exists("feat-a"));
    let submitted = submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    let pr = submitted.last().unwrap().pr().unwrap();
    assert_eq!((pr.id, pr.state), (2, PrState::Open));
}

#[test]
fn sync_declines_a_parent_whose_child_was_merged_over_it() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);

    // feat-b squash-merged straight into main, carrying feat-a's commit with it.
    squashes_here(&work, "feat-b");
    forge.update_pr_destination(forge.pr("feat-b").id, "main").unwrap();
    forge.set_state("feat-b", PrState::Merged);

    let asked = sync(&git, &forge).unwrap();
    assert_eq!((asked.asks.len(), forge.declined()), (1, vec![]), "{asked:?}");
    assert!(git.branch_exists("feat-a"));
    let log = sync_agreed(&git, &forge, &asked.asks).unwrap();
    assert!(log.iter().any(|l| l.contains("feat-a: declined")), "{log:?}");
    assert_eq!(forge.declined(), vec![1]);
    assert!(!git.branch_exists("feat-a"));
    assert!(!git.branch_exists("feat-b"));
    assert!(Store::load(&git).unwrap().branches.is_empty());
    assert_eq!(git.current_branch().unwrap(), "main");
}

#[test]
fn a_declined_parent_with_commits_its_pull_request_never_had_is_kept() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    forge.set_source_commit("feat-a", &sh(&work, &["rev-parse", "feat-a"]));
    sh(&work, &["checkout", "-q", "feat-a"]);
    commit(&work, "late.txt", "late\n", "a: not pushed");
    let unpushed = sh(&work, &["rev-parse", "feat-a"]);

    squashes_here(&work, "feat-b");
    forge.update_pr_destination(forge.pr("feat-b").id, "main").unwrap();
    forge.set_state("feat-b", PrState::Merged);

    let asks = sync(&git, &forge).unwrap().asks;
    let log = sync_agreed(&git, &forge, &asks).unwrap();
    assert_eq!(forge.declined(), vec![1]);
    assert!(
        log.left.iter().any(|l| l
            .says
            .starts_with("feat-a stays: it has commits here that its pull request did not. Push feat-a")),
        "{log:?}"
    );
    assert_eq!(sh(&work, &["rev-parse", "feat-a"]), unpushed);
    assert!(!git.branch_exists("feat-b"));
}

#[test]
fn a_merged_branch_behind_its_pull_request_is_not_said_to_have_commits_of_its_own() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);

    let other = work.parent().unwrap().join("other");
    sh(work.parent().unwrap(), &["clone", "-q", "-b", "feat-a", "origin.git", "other"]);
    commit(&other, "theirs.txt", "theirs\n", "a: theirs");
    sh(&other, &["push", "-q", "origin", "feat-a"]);
    forge.set_source_commit("feat-a", &sh(&other, &["rev-parse", "feat-a"]));
    sh(&other, &["checkout", "-q", "main"]);
    sh(&other, &["merge", "--squash", "-q", "feat-a"]);
    sh(&other, &["commit", "-q", "-m", "Merged in feat-a (pull request #1)"]);
    sh(&other, &["push", "-q", "origin", "main"]);
    forge.set_state("feat-a", PrState::Merged);
    sh(&work, &["fetch", "-q", "origin"]);

    let log = sync(&git, &forge).unwrap();
    assert!(log.left.is_empty(), "{log:?}");
    // Everything on it is in what was merged, so it goes as any merged branch does.
    assert!(!git.branch_exists("feat-a"), "{log:?}");
}

#[test]
fn a_merged_branch_whose_pull_request_ended_on_a_commit_not_here_is_kept_and_says_so() {
    let (_t, _work, git, forge) = pushed(ProviderKind::Bitbucket);
    forge.set_source_commit("feat-a", "1234567890abcdef1234567890abcdef12345678");
    forge.set_state("feat-a", PrState::Merged);
    sh(&git.root().join("../origin.git"), &["update-ref", "-d", "refs/heads/feat-a"]);

    let log = sync(&git, &forge).unwrap();
    assert!(git.branch_exists("feat-a"), "{log:?}");
    let why =
        "feat-a is kept: #1 merged without what feat-a has here. Delete feat-a and feat-b keeps its work";
    assert_eq!(says(&log), [why]);
}

/// Its branch was deleted here, and what its pull request ended on never came: there is nothing to keep.
#[test]
fn the_record_of_a_merged_branch_that_is_not_here_goes_without_a_word() {
    for above in [false, true] {
        let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
        let gone = if above { "feat-a" } else { "feat-b" };
        forge.set_source_commit(gone, "1234567890abcdef1234567890abcdef12345678");
        forge.set_state(gone, PrState::Merged);
        sh(&work, &["checkout", "-q", "main"]);
        sh(&work, &["branch", "-qD", gone]);

        let log = tidy(&git, &forge).unwrap().lines();
        assert!(!log.iter().any(|l| l.contains("stays")), "{log:?}");
        let store = Store::load(&git).unwrap();
        // Where what sits on it goes is not decided: it stays as it is.
        assert_eq!(store.is_tracked(gone), above, "{log:?}");
    }
}

/// A merge elsewhere, of a stack that the card of this one had no word of, is for the next tidy to follow.
#[test]
fn a_sync_after_a_merge_says_nothing_of_another_stack_that_merged() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "other", "main"]);
    commit(&work, "other.txt", "other\n", "other: one");
    sh(&work, &["push", "-qu", "origin", "other"]);
    track(&git, "other", "main").unwrap();
    sh(&work, &["checkout", "-q", "main"]);
    let pr = forge.create_pr(&murdock_core::forge::fake::opens("other", "main")).unwrap();
    forge.set_head(pr.id, &sh(&work, &["rev-parse", "other"]));
    let mut agreed = murdock_core::stack::effect::Agreed::standing(&git, &forge, None).unwrap();
    agreed.tips.remove("other");
    forge.set_state("other", PrState::Merged);

    let synced = sync_after_merge(&git, &forge, &agreed, true).unwrap();
    assert!(synced.stopped.is_none(), "{:?}", synced.lines());
    assert!(!synced.lines().iter().any(|l| l.contains("other")), "{:?}", synced.lines());
    assert!(git.branch_exists("other"), "it does nothing to it either");

    // On a stack this merge is about it is said still.
    agreed.tips.remove("feat-a");
    forge.set_state("feat-a", PrState::Merged);
    let synced = sync_after_merge(&git, &forge, &agreed, true).unwrap();
    assert!(synced.stopped.is_none(), "{:?}", synced.lines());
    let left: Vec<&str> = synced.left.iter().map(|l| l.says.as_str()).collect();
    assert_eq!(left, ["feat-a merged earlier and is still here"]);

    tidy(&git, &forge).unwrap();
    assert!(!git.branch_exists("other"), "the next tidy follows it");
}

/// What sat on a base of the merge is said too, although the base itself is let go of first.
#[test]
fn a_sync_after_a_merge_names_what_joined_on_a_base_that_merged() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    for (name, onto) in [("release", "main"), ("fix", "release")] {
        sh(&work, &["checkout", "-q", "-b", name, onto]);
        commit(&work, &format!("{name}.txt"), "one\n", &format!("{name}: one"));
        sh(&work, &["push", "-qu", "origin", name]);
        track(&git, name, onto).unwrap();
        let pr = forge.create_pr(&murdock_core::forge::fake::opens(name, onto)).unwrap();
        forge.set_head(pr.id, &sh(&work, &["rev-parse", name]));
    }
    sh(&work, &["checkout", "-q", "main"]);
    forge.set_shared(&["release"]);
    let mut agreed = murdock_core::stack::effect::Agreed::standing(&git, &forge, None).unwrap();
    agreed.tips.remove("fix");
    for name in ["release", "fix"] {
        forge.set_state(name, PrState::Merged);
    }
    let synced = sync_after_merge(&git, &forge, &agreed, true).unwrap();
    let lines = synced.lines();
    assert!(git.branch_exists("release"), "a base stays: {lines:?}");
    assert!(synced.left.iter().any(|l| l.branch == "fix" && l.cleans), "{lines:?}");
}

#[test]
fn tidy_retires_a_merged_parent_without_rewriting_and_update_finishes_the_job() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);

    squashes_here(&work, "feat-a");
    sh(&work, &["reset", "-q", "--hard", "HEAD~1"]);
    forge.set_state("feat-a", PrState::Merged);
    sh(&work, &["checkout", "-q", "feat-b"]);
    let remote_before = sh(&work, &["rev-parse", "origin/feat-b"]);

    let log = tidy(&git, &forge).unwrap();
    assert!(log.iter().any(|l| l.contains("feat-a: merged, branch deleted")), "{log:?}");
    assert!(!log.iter().any(|l| l.contains("restacked")), "{log:?}");
    assert_eq!(forge.pr("feat-b").destination_branch, "main");
    assert_eq!(sh(&work, &["rev-list", "--count", "main..feat-b"]), "2", "not rebased yet");
    assert_eq!(sh(&work, &["rev-parse", "origin/feat-b"]), remote_before);
    let infos = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
    let b = infos.iter().find(|i| i.branch == "feat-b").unwrap();
    assert_eq!(b.state, BranchState::NeedsUpdate);
    assert_eq!(b.state.action(), Some(Action::Update));

    let log = update(&git, &forge, "feat-b").unwrap();
    assert_eq!(log.lines(), vec!["#2 feat-b: restacked and pushed"]);
    assert_eq!(sh(&work, &["rev-list", "--count", "main..feat-b"]), "1");
    assert_eq!(sh(&work, &["rev-parse", "origin/feat-b"]), sh(&work, &["rev-parse", "feat-b"]));
    let infos = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
    assert_eq!(
        infos.iter().find(|i| i.branch == "feat-b").unwrap().state,
        BranchState::Open { approved: false, draft: false }
    );
}

#[test]
fn my_open_prs_with_a_local_branch_are_adopted_on_tidy() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "feat-a"]);
    commit(&work, "a.txt", "one\ntwo\n", "a: add two");
    submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
    assert!(!Store::load(&git).unwrap().is_tracked("feat-a"));

    let log = tidy(&git, &forge).unwrap();
    assert!(log.iter().any(|l| l.starts_with("feat-a: tracked onto main")), "{log:?}");
    let t = Store::load(&git).unwrap().get("feat-a").cloned().unwrap();
    assert_eq!(t.parent, "main");
    assert_eq!(t.base, sh(&work, &["rev-parse", "main"]));
    assert!(tidy(&git, &forge).unwrap().is_empty());

    forge.set_author("feat-a", "someone-else");
    sh(&work, &["checkout", "-q", "-b", "feat-c", "main"]);
    commit(&work, "c.txt", "c\n", "c");
    untrack(&git, "feat-a").unwrap();
    assert!(tidy(&git, &forge).unwrap().is_empty());
    assert!(!Store::load(&git).unwrap().is_tracked("feat-a"));
}

/// `sync --dry-run` is the sync itself on a copy: it says what the real one then does, and
/// leaves every ref, origin and the host as they were.
#[test]
fn a_rehearsed_sync_says_what_the_real_one_does_and_changes_nothing() {
    use murdock_core::stack::rehearse::rehearse_sync;
    let (tmp, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "-b", "held", "main"]);
    commit(&work, "h.txt", "h\n", "held: add");
    track(&git, "held", "main").unwrap();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    sh(&work, &["checkout", "-q", "main"]);
    for b in ["feat-a", "held"] {
        sh(&work, &["merge", "--squash", "-q", b]);
        sh(&work, &["commit", "-q", "-m", &format!("Merged in {b}")]);
        forge.set_state(b, PrState::Merged);
    }
    sh(&work, &["push", "-q", "origin", "main"]);
    sh(&work, &["reset", "-q", "--hard", "HEAD~2"]);
    sh(&work, &["checkout", "-q", "feat-b"]);
    let wt = tmp.path().join("wt-held");
    sh(&work, &["worktree", "add", "-q", wt.to_str().unwrap(), "held"]);

    let refs = || sh(&work, &["for-each-ref"]);
    let origin = || sh(&work, &["ls-remote", "origin"]);
    let (was, origin_was) = (refs(), origin());
    let rehearsed = rehearse_sync(&git, &forge).unwrap();
    assert_eq!((refs(), origin()), (was, origin_was));
    assert_eq!(forge.pr("feat-b").destination_branch, "feat-a");
    assert_eq!(git.current_branch().unwrap(), "feat-b");
    let pushed: Vec<(&str, usize)> =
        rehearsed.pushed.iter().map(|p| (p.branch.as_str(), p.replaced)).collect();
    assert_eq!(pushed, [("feat-b", 2)], "feat-a's commit and its own");

    let real = sync(&git, &forge).unwrap();
    assert!(real.left.iter().any(|l| l.branch == "held"), "{:?}", real.left);
    assert_eq!((rehearsed.report.done, rehearsed.report.left), (real.done, real.left));
}

/// A clone beside `work`, where a branch is rebased on main and trunk moves on, as somebody else has it.
struct Elsewhere(std::path::PathBuf);

impl Elsewhere {
    fn of(work: &Path) -> Self {
        let beside = work.parent().unwrap();
        sh(beside, &["clone", "-q", "origin.git", "elsewhere"]);
        Self(beside.join("elsewhere"))
    }

    fn trunk_moves(&self, file: &str, text: &str) {
        sh(&self.0, &["fetch", "-q"]);
        sh(&self.0, &["checkout", "-q", "-B", "main", "origin/main"]);
        commit(&self.0, file, text, &format!("main: {file}"));
        sh(&self.0, &["push", "-q", "origin", "main"]);
    }

    fn rebases(&self, branch: &str, under: &str) -> String {
        sh(&self.0, &["fetch", "-q"]);
        sh(&self.0, &["checkout", "-q", "-B", branch, &format!("origin/{branch}")]);
        sh(&self.0, &["rebase", "-q", "--force-rebase", "--onto", "origin/main", under]);
        sh(&self.0, &["push", "-q", "-f", "origin", branch]);
        sh(&self.0, &["rev-parse", branch])
    }
}

/// With no pull request nothing is pushed after it, and origin's copy is where the branch was all the same.
#[test]
fn a_branch_rebased_elsewhere_can_be_pushed_after_sync() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "f.txt", "f\n", "feat: one");
    track(&git, "feat", "main").unwrap();
    push_branch(&git, "feat").unwrap();
    let elsewhere = Elsewhere::of(&work);
    elsewhere.trunk_moves("two.txt", "2\n");
    let theirs = elsewhere.rebases("feat", "origin/main~1");
    elsewhere.trunk_moves("three.txt", "3\n");

    let report = sync(&git, &forge).unwrap();
    assert_eq!(report.stopped, None);
    assert!(
        report.done.contains(&"feat: taken as it was rebased on origin".to_string()),
        "{:?}",
        report.done
    );
    assert_eq!(git.rev_parse("feat").unwrap(), theirs);
    assert_eq!(Store::load(&git).unwrap().get("feat").unwrap().upstream.as_ref().unwrap().head, theirs);
    push_branch(&git, "feat").unwrap();
    restack(&git, "feat").unwrap();
    commit(&work, "f.txt", "f\nf\n", "feat: two");
    push_branch(&git, "feat").unwrap();
    assert_eq!(sh(&work, &["log", "--format=%s", "main..origin/feat"]), "feat: two\nfeat: one");
}

/// A teammate's branch ends where origin has it, and mine on top of it holds my commits alone.
#[test]
fn a_teammates_branch_rebased_under_mine_is_left_as_origin_has_it() {
    for later in [false, true] {
        let (_t, work, git) = repo();
        two_level(&work, &git);
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
        forge.set_author("feat-a", "mate");
        let elsewhere = Elsewhere::of(&work);
        elsewhere.trunk_moves("two.txt", "2\n");
        let theirs = elsewhere.rebases("feat-a", "origin/main~1");
        if later {
            elsewhere.trunk_moves("three.txt", "3\n");
        }
        for _ in 0..2 {
            assert_eq!(sync(&git, &forge).unwrap().stopped, None);
            assert_eq!(git.rev_parse("feat-a").unwrap(), theirs);
            sh(&work, &["fetch", "-q"]);
            assert_eq!(git.rev_parse("origin/feat-a").unwrap(), theirs);
            let mine = sh(&work, &["log", "--format=%s", "origin/feat-a..origin/feat-b"]);
            assert_eq!(mine, "b: add bee", "{later}");
        }
    }
}

/// What landed since conflicts with what the host rebased: the advice is for the host's copy, which is here
/// by then, and once it is followed Restack pushes.
#[test]
fn a_conflict_after_the_hosts_rebase_is_one_to_resolve() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "feat-a"]);
    commit(&work, "a.txt", "one\ntwo\ntwo and a half\n", "a: more");
    restack(&git, "feat-a").unwrap();
    let forge = FakeForge::new(ProviderKind::GitHub);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    let was = git.rev_parse("feat-a").unwrap();
    forge.set_source_commit("feat-a", &was);
    let elsewhere = Elsewhere::of(&work);
    sh(&elsewhere.0, &["merge", "-q", "--squash", "origin/feat-a"]);
    sh(&elsewhere.0, &["commit", "-q", "-m", "a: add two (#1)"]);
    sh(&elsewhere.0, &["push", "-q", "origin", "main"]);
    forge.set_state("feat-a", PrState::Merged);
    forge.set_destination("feat-b", "main");
    let theirs = elsewhere.rebases("feat-b", &was);
    elsewhere.trunk_moves("b.txt", "wasp\n");
    sh(&work, &["checkout", "-q", "main"]);

    let report = sync(&git, &forge).unwrap();
    assert_eq!(git.rev_parse("feat-b").unwrap(), theirs, "{:?}", report.done);
    let Next::Resolve { brief, .. } = report.stopped.unwrap().next else { panic!("no conflict") };
    assert!(!brief.contains("no branch moved"), "{brief}");
    let (_, says) = brief.split_once("`git rebase --onto ").expect("the line to run");
    let says = says.split('`').next().unwrap();
    let out = std::process::Command::new("git")
        .current_dir(&work)
        .args(["rebase", "--onto"])
        .args(says.split_whitespace())
        .output()
        .unwrap();
    assert!(!out.status.success());
    std::fs::write(work.join("b.txt"), "wasp and bee\n").unwrap();
    sh(&work, &["add", "b.txt"]);
    sh(&work, &["-c", "core.editor=true", "rebase", "--continue"]);
    let report = update(&git, &forge, "feat-b").unwrap();
    assert_eq!(report.stopped, None);
    assert_eq!(sh(&work, &["log", "--format=%s", "main..feat-b"]), "b: add bee");
    let there = sh(&work, &["ls-remote", "origin", "feat-b"]);
    assert!(there.starts_with(&git.rev_parse("feat-b").unwrap()), "{there}");
}

/// A branch that is in the way of its copy does not hide the conflict of another stack.
#[test]
fn each_stack_that_stops_a_sync_is_said() {
    let (_t, work, git) = repo();
    for (b, on, text) in [("low", "main", "low\n"), ("high", "low", "high\n"), ("feat", "main", "f\n")] {
        sh(&work, &["checkout", "-q", "-b", b, on]);
        commit(&work, if b == "feat" { "f.txt" } else { "l.txt" }, text, b);
        track(&git, b, on).unwrap();
        push_branch(&git, b).unwrap();
    }
    let elsewhere = Elsewhere::of(&work);
    elsewhere.trunk_moves("two.txt", "2\n");
    elsewhere.rebases("feat", "origin/main~1");
    sh(&work, &["checkout", "-q", "low"]);
    std::fs::write(work.join("l.txt"), "lower\n").unwrap();
    sh(&work, &["commit", "-q", "--amend", "-a", "-m", "low"]);
    sh(&work, &["checkout", "-q", "feat"]);
    std::fs::write(work.join("two.txt"), "mine\n").unwrap();

    let stopped = sync(&git, &FakeForge::new(ProviderKind::Bitbucket)).unwrap().stopped.unwrap();
    assert!(stopped.reason.contains("two.txt is not in git"), "{stopped:?}");
    assert!(
        stopped.reason.contains("high does not apply onto low: “high” conflicts in l.txt"),
        "{stopped:?}"
    );
    assert!(matches!(stopped.next, Next::Resolve { .. }), "{stopped:?}");
}

#[test]
fn a_commit_made_on_a_merged_branch_while_sync_runs_keeps_the_branch() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["merge", "--squash", "-q", "feat-a"]);
    sh(&work, &["commit", "-q", "-m", "a by hand"]);
    sh(&work, &["push", "-q", "origin", "main", "feat-b"]);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.open_as("me", "feat-b", "feat-a");
    let at = work.clone();
    forge.before_next("get_pr", 1, move || {
        let made = sh(&at, &["commit-tree", "feat-a^{tree}", "-p", "feat-a", "-m", "since"]);
        sh(&at, &["update-ref", "refs/heads/feat-a", &made]);
    });
    let log = tidy_agreed(&git, &forge, &tidy(&git, &forge).unwrap().asks).unwrap();
    assert_eq!(forge.pr("feat-b").destination_branch, "main", "{log:?}");
    assert!(
        log.left.iter().any(|l| l.says.starts_with("feat-a stays: it has a commit since. Sync again")),
        "{log:?}"
    );
    assert_eq!(sh(&work, &["log", "-1", "--format=%s", "feat-a"]), "since");
}

#[test]
fn a_parent_that_goes_elsewhere_is_not_offered_to_close_and_takes_nobody_back_under_it() {
    let (_t, work, git) = repo();
    greek(&work, &git, true);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    sh(&work, &["push", "-q", "origin", "feat-b:main"]);
    forge.set_destination("feat-b", "main");
    forge.set_state("feat-b", PrState::Merged);
    forge.set_destination("feat-a", "release");

    let synced = sync(&git, &forge).unwrap();
    assert!(synced.stopped.is_none() && synced.asks.is_empty(), "{synced:?}");
    assert!(forge.declined().is_empty());
    assert!(git.branch_exists("feat-a") && !git.branch_exists("feat-b"), "{synced:?}");
    assert_eq!(Store::load(&git).unwrap().get("feat-c").unwrap().parent, "main");
    assert_eq!(forge.pr("feat-c").destination_branch, "main");
    assert_eq!(git.subjects("main", "feat-c").unwrap(), vec!["c: sea"]);
}

#[test]
fn a_yes_to_a_teammates_move_holds_when_two_below_it_merged() {
    for (offers, does) in [("sync", "sync"), ("sync", "tidy"), ("tidy", "sync"), ("tidy", "tidy")] {
        let (_t, work, git) = repo();
        greek(&work, &git, true);
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
        sh(&work, &["checkout", "-q", "main"]);
        for b in ["feat-a", "feat-b"] {
            let squashed = sh(&work, &["commit-tree", &format!("{b}^{{tree}}"), "-p", "main", "-m", b]);
            sh(&work, &["reset", "-q", "--hard", &squashed]);
            forge.set_source_commit(b, &sh(&work, &["rev-parse", b]));
            forge.set_state(b, PrState::Merged);
        }
        sh(&work, &["push", "-q", "origin", "main"]);
        forge.set_author("feat-c", "alice");

        let run = |how: &str, agreed: &[_]| match how {
            "sync" => sync_agreed(&git, &forge, agreed).unwrap(),
            _ => tidy_agreed(&git, &forge, agreed).unwrap(),
        };
        let asked = run(offers, &[]);
        assert_eq!((asked.asks.len(), &*forge.pr("feat-c").destination_branch), (1, "feat-b"), "{asked:?}");
        let done = run(does, &asked.asks);
        assert_eq!(forge.pr("feat-c").destination_branch, "main", "{offers}, then {does}: {done:?}");
        assert!(!git.branch_exists("feat-a") && !git.branch_exists("feat-b"), "{done:?}");
    }
}

/// `family` of two commits each on the host, with a pull request each, and alpha squashed into trunk.
struct Merged {
    _t: tempfile::TempDir,
    work: std::path::PathBuf,
    origin: std::path::PathBuf,
    git: murdock_core::git::journal::Recording,
    forge: FakeForge,
}

fn alpha_merged() -> Merged {
    let m = all_open();
    merges(&m.origin, &m.forge, "alpha");
    m
}

fn all_open() -> Merged {
    all_open_on(ProviderKind::Bitbucket, 2)
}

/// `family` with so many commits each, all of it in open pull requests.
fn all_open_on(kind: ProviderKind, commits: usize) -> Merged {
    let (_t, work, git) = repo();
    family(&work, &git, [commits; 5]);
    let (forge, origin) = (FakeForge::new(kind), _t.path().join("origin.git"));
    forge.moves_refs(&origin);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    Merged { _t, work, origin, git, forge }
}

/// The host merges the pull request of `branch` as it is here.
fn merges_there(work: &Path, forge: &FakeForge, branch: &str, close_source_branch: bool) {
    let head = Some(sh(work, &["rev-parse", branch]));
    let req = MergeRequest { head, close_source_branch, ..Default::default() };
    forge.merge(forge.pr(branch).id, &req).unwrap();
}

impl Merged {
    fn there(&self, branch: &str) -> Vec<String> {
        sh(&self.origin, &["ls-tree", "--name-only", branch]).lines().map(str::to_string).collect()
    }

    fn at(&self, branch: &str) -> (String, String) {
        (sh(&self.work, &["rev-parse", branch]), sh(&self.origin, &["rev-parse", branch]))
    }
}

/// The branch stays, and so does what sits on it, and it says which commit and what to do. All else is done. Once
/// the commit is dropped here, or put back there on purpose, the next sync does the rest.
#[test]
fn a_sync_leaves_a_branch_that_somebody_took_a_commit_off_on_origin() {
    for (fetched, put_back) in [(false, false), (true, false), (false, true)] {
        let m = alpha_merged();
        takes_off(&m.origin, "beta");
        if fetched {
            sh(&m.work, &["fetch", "-q"]);
        }
        let was = ["beta", "gamma", "delta"].map(|b| m.at(b));
        let report = sync(&m.git, &m.forge).unwrap();
        let why = &report.stopped.as_ref().unwrap().reason;
        assert!(why.contains("took 1 commit off origin/beta") && why.contains("beta-2"), "{why}");
        assert!(why.contains("gamma, delta") && why.contains("pull it to take that off here too"), "{why}");
        assert_eq!(["beta", "gamma", "delta"].map(|b| m.at(b)), was);
        assert!(!m.git.branch_exists("alpha"), "{:?}", report.done);
        assert!(report.done.contains(&"#5 sigma: restacked and pushed".to_string()), "{:?}", report.done);

        match put_back {
            true => drop(puts_back(&m.git, "beta").unwrap()),
            false if fetched => {
                murdock_core::stack::pull_remote(&m.git, "beta").unwrap();
                assert_eq!(m.at("beta").0, m.at("beta").1);
            }
            false => drop(sh(&m.work, &["branch", "-f", "beta", "origin/beta"])),
        }
        assert_eq!(sync(&m.git, &m.forge).unwrap().stopped, None);
        assert_eq!(m.there("beta").contains(&"beta-2".to_string()), put_back);
        for b in ["beta", "gamma", "delta", "sigma"] {
            assert!(m.git.is_ancestor("main", b) && m.at(b).0 == m.at(b).1, "{b}");
        }
    }
}

/// It is dropped here as well, and the branch under it has it now and is on origin without it.
#[test]
fn a_sync_brings_back_nothing_by_what_the_branch_sits_on() {
    let m = alpha_merged();
    let lost = m.at("gamma").0;
    takes_off(&m.origin, "gamma");
    sh(&m.work, &["fetch", "-q"]);
    sh(&m.work, &["branch", "-f", "gamma", "origin/gamma"]);
    sh(&m.work, &["checkout", "-q", "beta"]);
    sh(&m.work, &["cherry-pick", &lost]);
    sh(&m.work, &["checkout", "-q", "main"]);
    let explained = murdock_core::stack::restack_explain(&m.git, Some(&m.forge), "gamma").unwrap();
    assert!(matches!(explained, murdock_core::stack::Restacked::Left { .. }), "{explained:?}");
    let report = sync(&m.git, &m.forge).unwrap();
    let why = report.stopped.unwrap().reason;
    assert!(why.contains("origin/gamma") && why.contains("gamma-2") && why.contains("beta"), "{why}");
    assert!(!m.there("gamma").contains(&"gamma-2".to_string()));
    // beta went, so it is under gamma there now, and lost nowhere.
    assert_eq!(sync(&m.git, &m.forge).unwrap().stopped, None);
    assert!(m.git.is_ancestor("beta", "gamma"));
}

/// Only a push that says so brings it back.
#[test]
fn a_branch_that_somebody_deleted_on_origin_is_left_with_what_sits_on_it() {
    for fetched in [false, true] {
        let m = alpha_merged();
        sh(&m.origin, &["update-ref", "-d", "refs/heads/beta"]);
        if fetched {
            sh(&m.work, &["fetch", "-q", "--prune"]);
        }
        let heads = || ["beta", "gamma", "delta"].map(|b| m.git.rev_parse(b).unwrap());
        let is_there = || m.git.remote_heads("origin", &["beta"]).unwrap().contains_key("beta");
        let was = heads();
        let said = "somebody deleted beta on origin";
        let report = sync(&m.git, &m.forge).unwrap();
        assert_eq!(report.stopped, None);
        let why = "beta stays as it is here with gamma and delta: somebody deleted it on origin. Push beta to put it \
                   back there, which asks first, or decline #2";
        assert_eq!(says(&report), [why]);
        assert!(report.done.contains(&"#5 sigma: restacked and pushed".to_string()), "{:?}", report.done);
        adds(&m.work, "trunk");
        let left = restack(&m.git, "beta").unwrap();
        assert!(format!("{left:?}").contains("Deleted"), "{left:?}");
        let why = update(&m.git, &m.forge, "beta").unwrap().stopped.unwrap().reason;
        assert!(why.contains(said), "{why}");
        assert!(heads() == was && !is_there());
        assert!(push_branch(&m.git, "beta").unwrap_err().is::<PutsBack>());
        let told = plan::push(&m.git, &m.forge, "beta", None).unwrap();
        assert!(
            told.notes.contains(&"Puts beta back on origin, where somebody deleted it".to_string()),
            "{told:?}"
        );
        submit_up_to(&m.git, &m.forge, "beta", false, &told.asks).unwrap();
        assert!(is_there());
        assert_eq!(sync(&m.git, &m.forge).unwrap().stopped, None);
        assert!(m.git.is_ancestor("main", "delta"));
    }
}

/// Alpha, beta and gamma, one commit each and pushed with plain git: nothing here says that they were.
fn pushed_plainly() -> Merged {
    pushed_plainly_on(ProviderKind::Bitbucket)
}

fn pushed_plainly_on(host: ProviderKind) -> Merged {
    let (_t, work, git) = repo();
    family(&work, &git, [1; 5]);
    let (forge, origin) = (FakeForge::new(host), _t.path().join("origin.git"));
    forge.moves_refs(&origin);
    for (b, on) in &FAMILY[..3] {
        sh(&work, &["push", "-q", "origin", b]);
        forge.create_pr(&opens(b, on)).unwrap();
    }
    Merged { _t, work, origin, git, forge }
}

fn says(report: &murdock_core::flow::Report) -> Vec<String> {
    assert_eq!(report.stopped, None, "what somebody else did is no failure");
    report.left.iter().map(|l| l.typed()).collect()
}

/// Its open pull request says that origin had it.
#[test]
fn a_branch_pushed_with_plain_git_is_not_made_again_either() {
    for fetched in [false, true] {
        let m = pushed_plainly();
        merges_there(&m.work, &m.forge, "alpha", true);
        sh(&m.origin, &["update-ref", "-d", "refs/heads/beta"]);
        if fetched {
            sh(&m.work, &["fetch", "-q", "--prune"]);
        }
        let why = "beta stays as it is here with gamma and delta: somebody deleted it on origin. Push beta to put it back there, \
                   which asks first, or decline #2";
        for n in 0..2 {
            let report = sync(&m.git, &m.forge).unwrap();
            assert_eq!(says(&report), [why], "{fetched} {n} {report:?}");
            assert!(!tips(&m.origin).contains_key("beta"));
        }
        assert!(push_branch(&m.git, "beta").unwrap_err().is::<PutsBack>());
    }
}

/// A push refuses to put it back, so nothing tells a person to.
#[test]
fn a_deleted_branch_of_somebody_elses_is_theirs_to_put_back() {
    let m = pushed_plainly();
    m.forge.set_author("gamma", "alice");
    merges_there(&m.work, &m.forge, "alpha", true);
    sh(&m.origin, &["update-ref", "-d", "refs/heads/gamma"]);
    let report = sync(&m.git, &m.forge).unwrap();
    let ends = "somebody deleted it on origin. Ask alice to put it back there, or decline #3";
    assert!(says(&report).iter().any(|l| l.starts_with("gamma stays") && l.ends_with(ends)), "{report:?}");
}

/// A push of it may be refused, and what they took off is theirs to put back. Its restack says the same.
#[test]
fn what_somebody_took_off_a_branch_of_theirs_is_only_pulled() {
    let m = alpha_merged();
    m.forge.set_author("gamma", "alice");
    takes_off(&m.origin, "gamma");
    let step = "Pull gamma first, which takes that off here too";
    let report = sync(&m.git, &m.forge).unwrap();
    let why = &report.stopped.as_ref().unwrap().reason;
    assert!(why.contains("took 1 commit off origin/gamma") && why.contains(step), "{why}");
    assert!(!why.contains("Push gamma"), "{why}");
    sh(&m.work, &["fetch", "-q"]);
    let shown = format!("{:?}", plan::restack(&m.git, &m.forge, "gamma").unwrap());
    assert!(shown.contains(step) && !shown.contains("Push gamma"), "{shown}");
    murdock_core::stack::pull_remote(&m.git, "gamma").unwrap();
    assert_eq!(sync(&m.git, &m.forge).unwrap().stopped, None);
    assert!(!m.there("gamma").contains(&"gamma-2".to_string()));
}

/// The same of a pull request of mine that goes to it.
#[test]
fn what_goes_to_a_deleted_branch_of_somebody_elses_waits_for_them() {
    let m = pushed_plainly();
    m.forge.set_author("beta", "alice");
    sh(&m.origin, &["update-ref", "-d", "refs/heads/beta"]);
    let report = sync(&m.git, &m.forge).unwrap();
    let says =
        "#3 goes to beta, which is not on origin any more. Ask alice to put it back there, or decline #3";
    assert!(report.done.iter().any(|l| l == says), "{report:?}");
}

/// "Merged" is what the host says. Where its work went, somebody has since pushed over it, or deleted that.
#[test]
fn a_merged_branch_whose_work_is_gone_again_is_kept() {
    for deleted in [false, true] {
        let m = pushed_plainly();
        merges_there(&m.work, &m.forge, "beta", true);
        let then = match deleted {
            true => {
                sh(&m.origin, &["update-ref", "-d", "refs/heads/alpha"]);
                "which somebody deleted on origin"
            }
            false => {
                takes_off(&m.origin, "alpha");
                "and somebody took that off alpha on origin"
            }
        };
        let was = tips(&m.work);
        let why = format!(
            "beta is kept: it merged into alpha, {then}, so only gamma and delta still have its work. Delete beta and they keep it"
        );
        for _ in 0..2 {
            let report = sync(&m.git, &m.forge).unwrap();
            assert!(says(&report).contains(&why), "{report:?}");
            assert_eq!(tips(&m.work), was);
        }
        // A refresh leaves it too, and nobody asked it to speak.
        let quiet = tidy(&m.git, &m.forge).unwrap();
        assert!(!says(&quiet).iter().any(|l| l.starts_with("beta")) && tips(&m.work) == was, "{quiet:?}");
        deletes_here(&m.git, &m.forge, "beta").unwrap();
        sync(&m.git, &m.forge).unwrap();
        let has = sh(&m.work, &["ls-tree", "--name-only", "gamma"]);
        assert!(has.lines().any(|f| f == "beta-1"), "{has}");
    }
}

/// A merge tidied beta alone, which went to trunk. Gamma still has alpha from the old beta, until the same clean-up
/// restacks it.
#[test]
fn one_that_only_has_it_from_an_old_parent_does_not_keep_the_work() {
    let m = pushed_plainly();
    m.forge.set_state("alpha", PrState::Merged);
    takes_off(&m.origin, "alpha");
    let old = sh(&m.work, &["rev-parse", "alpha"]);
    let mut store = Store::load(&m.git).unwrap();
    let beta = store.branches.get_mut("beta").unwrap();
    (beta.parent, beta.base) = ("main".into(), sh(&m.work, &["rev-parse", "main"]));
    store.save(&m.git, "beta sits on main").unwrap();
    sh(&m.work, &["checkout", "-q", "beta"]);
    sh(&m.work, &["rebase", "-q", "--onto", "main", &old, "beta"]);
    sh(&m.work, &["push", "-q", "--force", "origin", "beta"]);
    sh(&m.work, &["checkout", "-q", "main"]);
    for _ in 0..2 {
        let report = sync(&m.git, &m.forge).unwrap();
        assert!(says(&report).iter().any(|l| l.starts_with("alpha is kept: ")), "{report:?}");
        assert_eq!(sh(&m.work, &["rev-parse", "alpha"]), old);
    }
}

/// Alpha went from here by what origin still had of it, and a teammate took that off since. Beta and sigma have the last
/// of it, and a person says whether it goes.
#[test]
fn a_restack_does_not_drop_the_last_of_what_was_under_it() {
    for keeps in [true, false] {
        let m = pushed_plainly();
        m.forge.set_state("alpha", PrState::Merged);
        tidy(&m.git, &m.forge).unwrap();
        assert!(!m.git.branch_exists("alpha"));
        takes_off(&m.origin, "alpha");
        puts_on(&m.origin, "main", "later");
        let (was, at) = (tips(&m.work), sh(&m.work, &["rev-parse", "beta~1"]));
        let why = |b: &str| {
            format!(
                "{b} is not restacked: it has the last of “alpha-1”, which merged and is nowhere else now. Restack {b} to \
                 let that go, or make a branch at {} to keep it",
                &at[..12]
            )
        };
        for _ in 0..2 {
            let report = sync(&m.git, &m.forge).unwrap();
            assert!(["beta", "sigma"].iter().all(|b| says(&report).contains(&why(b))), "{report:?}");
            assert!(was.iter().all(|(b, at)| b == "main" || tips(&m.work)[b] == *at), "{report:?}");
        }
        let has = |b: &str| sh(&m.work, &["ls-tree", "--name-only", b]).lines().any(|f| f == "alpha-1");
        if keeps {
            sh(&m.work, &["branch", "alpha-again", &at]);
        } else {
            for b in ["beta", "sigma"] {
                let shown = plan::restack(&m.git, &m.forge, b).unwrap();
                assert!(
                    shown.notes.iter().any(|n| n.starts_with(&format!("{b} lets go of “alpha-1”"))),
                    "{shown:?}"
                );
                update(&m.git, &m.forge, b).unwrap();
            }
        }
        let report = sync(&m.git, &m.forge).unwrap();
        assert!(says(&report).is_empty(), "{report:?}");
        assert!(!["beta", "gamma", "delta", "sigma"].iter().any(|b| has(b)));
        assert!(Store::load(&m.git).unwrap().let_go.is_empty());
    }
}

/// Alpha merged into a base and got a commit since. A refresh saw the merge there, and a teammate took it
/// off before the sync that restacks alpha.
#[test]
fn a_restack_does_not_drop_what_merged_and_was_taken_off_since() {
    for (off, above) in [(true, false), (true, true), (false, false), (false, true)] {
        let (_t, work, git) = repo();
        let origin = _t.path().join("origin.git");
        sh(&work, &["push", "-q", "origin", "main", "main:release"]);
        sh(&work, &["fetch", "-q", "origin"]);
        sh(&work, &["branch", "-q", "release", "origin/release"]);
        sh(&work, &["checkout", "-q", "-b", "alpha", "release"]);
        adds(&work, "alpha-1");
        track(&git, "alpha", "release").unwrap();
        sh(&work, &["push", "-q", "origin", "alpha"]);
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        forge.moves_refs(&origin);
        forge.create_pr(&opens("alpha", "release")).unwrap();
        merges_there(&work, &forge, "alpha", true);
        let merged = sh(&work, &["rev-parse", "alpha"]);
        adds(&work, "since");
        if above {
            sh(&work, &["checkout", "-q", "-b", "beta"]);
            adds(&work, "beta-1");
            track(&git, "beta", "alpha").unwrap();
        }
        sh(&work, &["checkout", "-q", "main"]);
        tidy(&git, &forge).unwrap();
        assert_eq!(Store::load(&git).unwrap().get("alpha").unwrap().base, merged);
        if off {
            takes_off(&origin, "release");
        }
        puts_on(&origin, "release", "later");
        sh(&work, &["fetch", "-q", "origin"]);
        let was = tips(&work);
        let has = |b: &str| sh(&work, &["ls-tree", "--name-only", b]).lines().any(|f| f == "alpha-1");
        for _ in 0..2 {
            let report = sync(&git, &forge).unwrap();
            assert!(has("alpha") && (!above || has("beta")), "{report:?}");
            if off {
                let why = "alpha is not restacked: it has the last of “alpha-1”, which merged and is nowhere else now.";
                assert!(says(&report).iter().any(|l| l.starts_with(why)), "{report:?}");
                assert_eq!(tips(&work), was);
            } else {
                assert!(says(&report).is_empty(), "{report:?}");
                assert_eq!(sh(&work, &["log", "--format=%s", "origin/release..alpha"]), "since");
            }
        }
        if off {
            let shown = plan::restack(&git, &forge, "alpha").unwrap();
            assert!(shown.notes.iter().any(|n| n.starts_with("alpha lets go of “alpha-1”")), "{shown:?}");
            update(&git, &forge, "alpha").unwrap();
            assert!(!has("alpha") && says(&sync(&git, &forge).unwrap()).is_empty());
        }
        assert!(Store::load(&git).unwrap().let_go.is_empty());
    }
}

/// `branches` merged and went from here by what origin still had of them, and a teammate took that off since.
fn gone_everywhere(branches: &[&str]) -> Merged {
    let m = pushed_plainly();
    branches.iter().for_each(|b| m.forge.set_state(b, PrState::Merged));
    tidy(&m.git, &m.forge).unwrap();
    for b in branches {
        assert!(!m.git.branch_exists(b));
        sh(&m.origin, &["update-ref", &format!("refs/heads/{b}"), "main"]);
    }
    puts_on(&m.origin, "main", "later");
    m
}

#[test]
fn a_branch_with_the_last_of_two_names_both() {
    let m = gone_everywhere(&["alpha", "beta"]);
    let at = sh(&m.work, &["rev-parse", "gamma~1"]);
    let said = says(&sync(&m.git, &m.forge).unwrap());
    let has = |l: &&String| l.starts_with("gamma is not restacked: it has the last of ");
    let line = said.iter().find(has).unwrap_or_else(|| panic!("{said:?}"));
    assert!(
        ["“alpha-1”", "“beta-1”", &format!("a branch at {} to", &at[..12])].iter().all(|w| line.contains(w)),
        "{line}"
    );
    let shown = plan::restack(&m.git, &m.forge, "gamma").unwrap().notes.join("; ");
    assert!(shown.contains("“alpha-1”") && shown.contains("“beta-1”"), "{shown}");
}

/// Nobody can tell then, and nothing says that it is gone.
#[test]
fn where_origin_is_silent_the_last_of_it_is_not_called_the_last() {
    let m = gone_everywhere(&["alpha"]);
    sh(&m.work, &["fetch", "-q", "origin", "main"]);
    let was = tips(&m.work);
    std::fs::rename(&m.origin, m.origin.with_file_name("away.git")).unwrap();
    let said = says(&sync(&m.git, &m.forge).unwrap());
    assert!(said.iter().any(|l| l.starts_with("beta is not restacked: origin did not answer")), "{said:?}");
    assert!(!said.iter().any(|l| l.contains("nowhere else")), "{said:?}");
    assert_eq!(tips(&m.work)["beta"], was["beta"]);
}

#[test]
fn a_merge_does_not_restack_a_branch_off_the_last_of_what_was_under_it() {
    use murdock_core::stack::merge;
    let (t, work, git) = repo();
    let (forge, origin) = (FakeForge::new(ProviderKind::Bitbucket), t.path().join("origin.git"));
    forge.moves_refs(&origin);
    forge.set_strategies(&[MergeStrategy::Squash]);
    let stack =
        [("low", "main", "one"), ("mid", "low", "one"), ("gone", "mid", "two"), ("top", "gone", "three")];
    for (b, on, file) in stack {
        sh(&work, &["checkout", "-q", "-b", b, on]);
        commit(&work, file, b, &format!("{b}-1"));
        track(&git, b, on).unwrap();
        sh(&work, &["push", "-q", "origin", b]);
        forge.create_pr(&opens(b, on)).unwrap();
    }
    sh(&work, &["checkout", "-q", "main"]);
    let plan = || {
        let rows = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
        merge::plan_as(&git, &forge, &rows, "mid", merge::Commits::One).unwrap()
    };
    assert_eq!(plan().stop, None);
    forge.set_state("gone", PrState::Merged);
    tidy(&git, &forge).unwrap();
    sh(&origin, &["update-ref", "refs/heads/gone", "main"]);
    let shown = plan();
    let why = format!("{:?}", shown.stop);
    assert!(why.contains("top is not restacked: it has the last of “gone-1”"), "{shown:?}");
}

/// The host's page had pointed alpha at beta, which has alpha's commit only as it sits on alpha.
#[test]
fn one_that_merged_into_the_branch_on_it_is_not_kept_by_that() {
    for (taken_off, since) in [(true, true), (true, false), (false, true), (false, false)] {
        let m = pushed_plainly();
        let was = sh(&m.origin, &["rev-parse", "beta"]);
        m.forge.set_destination("alpha", "beta");
        merges_there(&m.work, &m.forge, "alpha", true);
        if taken_off {
            sh(&m.origin, &["update-ref", "refs/heads/beta", &was]);
        }
        if since {
            sh(&m.work, &["checkout", "-q", "alpha"]);
            adds(&m.work, "alpha-2");
            sh(&m.work, &["checkout", "-q", "main"]);
        }
        puts_on(&m.origin, "main", "later");
        let mut said = Vec::new();
        for _ in 0..2 {
            said.push(sync(&m.git, &m.forge).unwrap());
        }
        let has = |b: &String| sh(&m.work, &["ls-tree", "--name-only", b]).lines().any(|f| f == "alpha-1");
        assert!(tips(&m.work).keys().any(has), "{taken_off} {since}: {said:?}");
    }
}

/// low ← mid ← gone ← top, and gone merged into mid, which has lost that there since: only top has it.
fn only_top_has_it() -> Merged {
    let (_t, work, git) = repo();
    let (forge, origin) = (FakeForge::new(ProviderKind::Bitbucket), _t.path().join("origin.git"));
    forge.moves_refs(&origin);
    forge.set_strategies(&[MergeStrategy::Squash]);
    let stack =
        [("low", "main", "one"), ("mid", "low", "other"), ("gone", "mid", "two"), ("top", "gone", "three")];
    for (b, on, file) in stack {
        sh(&work, &["checkout", "-q", "-b", b, on]);
        commit(&work, file, b, &format!("{b}-1"));
        track(&git, b, on).unwrap();
        sh(&work, &["push", "-q", "origin", b]);
        forge.create_pr(&opens(b, on)).unwrap();
    }
    sh(&work, &["checkout", "-q", "main"]);
    forge.set_state("gone", PrState::Merged);
    tidy(&git, &forge).unwrap();
    sh(&origin, &["update-ref", "refs/heads/gone", "main"]);
    Merged { _t, work, origin, git, forge }
}

/// Every door that takes a branch off what is under it.
#[test]
fn each_door_names_the_last_of_it_before_it_goes() {
    use murdock_core::config::SyncHow;
    use murdock_core::stack::{fold, restack_seen, sync_pr, update_seen};
    let mut wrong = Vec::new();
    let mut found = |door: &str, m: &Merged, of: (&str, &str), says: String, ran: String| {
        let has = sh(&m.work, &["log", "--format=%s", of.0]).lines().any(|l| l == of.1);
        let named = says.contains(&format!("lets go of “{}”", of.1));
        if has == named {
            wrong.push(format!("{door}: has it {has}, named {named}: {says}\n  {ran}"));
        }
    };
    for door in ["restack", "update", "rebase", "merge in", "typed"] {
        let m = gone_everywhere(&["alpha"]);
        sync(&m.git, &m.forge).unwrap();
        let how = if door == "merge in" { SyncHow::Merge } else { SyncHow::Rebase };
        let shown = match door {
            "rebase" | "merge in" => plan::sync_pr(&m.git, &m.forge, "beta", how).unwrap(),
            _ => plan::restack(&m.git, &m.forge, "beta").unwrap(),
        };
        let mut says = shown.notes.join("; ");
        let pin = shown.pin.unwrap();
        let ran = match door {
            "restack" => format!("{:?}", restack_seen(&m.git, Some(&m.forge), "beta", &pin)),
            "typed" => {
                says = plan::brings_and_drops(&m.git, &m.forge, "beta").unwrap().join("; ");
                format!("{:?}", restack_seen(&m.git, Some(&m.forge), "beta", &pin))
            }
            "update" => format!("{:?}", update_seen(&m.git, &m.forge, "beta", &pin)),
            _ => format!("{:?}", sync_pr(&m.git, &m.forge, "beta", how, &pin)),
        };
        found(door, &m, ("beta", "alpha-1"), says, ran);
    }
    let m = only_top_has_it();
    let shown = fold::plan(&m.git, &m.forge, "mid").unwrap();
    let ran = format!("{:?}", fold::run(&m.git, &m.forge, &shown, None));
    found("fold", &m, ("top", "gone-1"), shown.costs().join("; "), ran);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What the merge window lists is what the sync after it does. Where mid is as top knows it, top has the commit as its own.
#[test]
fn a_merge_says_that_a_branch_with_the_last_of_it_stays() {
    use murdock_core::stack::effect::{There, after_merge};
    for went_on in [true, false] {
        let m = only_top_has_it();
        if went_on {
            sh(&m.work, &["checkout", "-q", "mid"]);
            adds(&m.work, "mid-2");
            sh(&m.work, &["push", "-q", "origin", "mid"]);
            sh(&m.work, &["checkout", "-q", "main"]);
        }
        let rows = branch_states(&m.git, &m.forge, &Store::load(&m.git).unwrap(), &[]).unwrap();
        let open = m.forge.list_open_prs().unwrap();
        let of: (&murdock_core::git::Git, &dyn Forge, _) = (&m.git, &m.forge, There::Goes);
        let after = after_merge(of, &open, &rows, &["low"], MergeStrategy::Squash, &[]).unwrap();
        let stays = |lines: &[String]| {
            lines.iter().any(|l| l.starts_with("top is not restacked: it has the last of “gone-1”"))
        };
        let moves = after.effects.iter().any(|e| e.restacks() == Some("top"));
        assert_eq!(
            (stays(&after.notes), moves),
            (went_on, !went_on),
            "{:?} {:?}",
            after.effects,
            after.notes
        );
        merges_there(&m.work, &m.forge, "low", true);
        let report = sync(&m.git, &m.forge).unwrap();
        assert_eq!(stays(&says(&report)), went_on, "{report:?}");
        assert!(sh(&m.work, &["log", "--format=%s", "top"]).contains("gone-1"), "{report:?}");
    }
}

/// Somebody rebased beta on origin, off what only beta here has still.
fn rebased_there() -> Merged {
    let m = gone_everywhere(&["alpha"]);
    let at = m.work.with_file_name("rebases");
    sh(&m.origin, &["worktree", "add", "-q", "--detach", at.to_str().unwrap(), "beta"]);
    sh(&at, &["rebase", "-q", "--onto", "main", "beta^"]);
    sh(&m.origin, &["update-ref", "refs/heads/beta", &sh(&at, &["rev-parse", "HEAD"])]);
    m
}

/// The one way on where origin's copy is off it.
#[test]
fn a_pull_names_the_last_of_it_before_it_goes() {
    use murdock_core::stack::{Take, pull_as, pull_drops, pull_remote};
    let has = |m: &Merged| sh(&m.work, &["log", "--format=%s", "beta"]).lines().any(|l| l == "alpha-1");
    let named = |lines: &[String]| lines.iter().any(|l| l.starts_with("beta lets go of “alpha-1”, which"));
    for rebased in [true, false] {
        for typed in [true, false] {
            let m = if rebased { rebased_there() } else { gone_everywhere(&["alpha"]) };
            if !rebased {
                puts_on(&m.origin, "beta", "more");
            }
            let said = if typed {
                let drops = pull_drops(&m.git, &m.forge, "beta").unwrap();
                pull_remote(&m.git, "beta").unwrap();
                drops
            } else {
                sync(&m.git, &m.forge).unwrap();
                let shown = plan::pull_as(&m.git, &m.forge, "beta", Some(Take::Theirs)).unwrap();
                pull_as(&m.git, "beta", Some(Take::Theirs), shown.pin.as_ref().unwrap()).unwrap();
                shown.notes
            };
            assert_eq!((has(&m), named(&said)), (!rebased, rebased), "{typed}: {said:?}");
        }
    }
}

#[test]
fn what_was_rebased_on_origin_is_not_taken_where_it_drops_the_last_of_it() {
    let m = rebased_there();
    let report = sync(&m.git, &m.forge).unwrap();
    let has = sh(&m.work, &["log", "--format=%s", "beta"]).lines().any(|l| l == "alpha-1");
    assert!(has, "{report:?}");
    assert!(
        says(&report).iter().any(|l| l.starts_with("beta is not restacked: it has the last of “alpha-1”")),
        "{report:?}"
    );
}

/// One the host names no last commit of, and that a person deleted here: a refresh failed on it for good.
#[test]
fn a_merged_branch_that_is_not_here_any_more_stops_no_refresh() {
    for named in [false, true] {
        for above in [false, true] {
            let m = pushed_plainly();
            let b = if above { "alpha" } else { "gamma" };
            if !above {
                sh(&m.work, &["branch", "-q", "-D", "delta"]);
                untrack(&m.git, "delta").unwrap();
            }
            m.forge.set_state(b, PrState::Merged);
            if named {
                m.forge.set_source_commit(b, &sh(&m.work, &["rev-parse", b]));
            }
            sh(&m.work, &["branch", "-q", "-D", b]);
            let of = format!("{named} {above}");
            for _ in 0..2 {
                tidy(&m.git, &m.forge).unwrap_or_else(|e| panic!("{of}: {e:#}"));
                sync(&m.git, &m.forge).unwrap_or_else(|e| panic!("{of}: {e:#}"));
            }
            let kept = !above
                || ["beta", "gamma", "delta", "sigma"].iter().all(|b| {
                    m.git.is_ancestor("alpha", b)
                        || sh(&m.work, &["log", "--format=%s", b]).contains("alpha-1")
                });
            assert!(kept, "{of}");
        }
    }
}

/// Beta moved, and sigma waits for a pull: what is under that is still known.
#[test]
fn what_went_is_known_for_as_long_as_one_branch_is_on_it() {
    let m = pushed_plainly();
    sh(&m.work, &["push", "-q", "origin", "sigma"]);
    let head = Some(sh(&m.work, &["rev-parse", "alpha"]));
    let strategy = MergeStrategy::Squash;
    let req = MergeRequest { head, close_source_branch: true, strategy, ..Default::default() };
    m.forge.merge(m.forge.pr("alpha").id, &req).unwrap();
    tidy(&m.git, &m.forge).unwrap();
    puts_on(&m.origin, "sigma", "theirs");
    let report = sync(&m.git, &m.forge).unwrap();
    assert!(m.git.is_ancestor("main", "beta") && !m.git.is_ancestor("main", "sigma"), "{report:?}");
    assert_eq!(Store::load(&m.git).unwrap().let_go.len(), 1, "{report:?}");
}

/// The same whatever step of the sync fails, or is the last one it gets to.
#[test]
fn what_went_is_known_wherever_a_sync_ends() {
    use murdock_core::git::fault::{Fate, during};
    let each = |n: usize, ends: Fate| {
        let m = pushed_plainly();
        sh(&m.work, &["push", "-q", "origin", "sigma"]);
        let tip = sh(&m.work, &["rev-parse", "alpha"]);
        let strategy = MergeStrategy::Squash;
        let req = MergeRequest {
            head: Some(tip.clone()),
            close_source_branch: true,
            strategy,
            ..Default::default()
        };
        m.forge.merge(m.forge.pr("alpha").id, &req).unwrap();
        tidy(&m.git, &m.forge).unwrap();
        puts_on(&m.origin, "sigma", "theirs");
        let (left, mut at) = (std::rc::Rc::new(std::cell::Cell::new(true)), 0);
        let still = left.clone();
        let fate = move |_: &str| {
            at += 1;
            if at <= n {
                return Fate::Go;
            }
            still.set(false);
            if at == n + 1 { ends } else { Fate::Go }
        };
        let ran = during(fate, || sync(&m.git, &m.forge).map(|r| format!("{r:?}")));
        // Where origin was not heard, sigma moves as well.
        let on_it = m.git.is_ancestor(&tip, "sigma");
        assert!(!on_it || Store::load(&m.git).unwrap().let_go.contains_key(&tip), "{n} {ends:?}: {ran:?}");
        left.get()
    };
    std::thread::scope(|on| {
        for ends in [Fate::Fail, Fate::Stop] {
            for from in 0..4 {
                murdock_core::work::spawn_scoped(on, "ends", move || {
                    assert!((from..200).step_by(4).any(|n| each(n, ends)));
                });
            }
        }
    });
}

/// By a clean-up, or with its worktree.
#[test]
fn what_a_person_cleans_up_is_known_as_well() {
    for in_worktree in [false, true] {
        let m = pushed_plainly();
        m.forge.set_state("alpha", PrState::Merged);
        let at = sh(&m.work, &["rev-parse", "alpha"]);
        if in_worktree {
            let to = m.work.with_file_name("alpha-tree");
            sh(&m.work, &["worktree", "add", "-q", to.to_str().unwrap(), "alpha"]);
            retire_worktree(&m.git, &m.forge, "alpha", &at).unwrap();
        } else {
            clean_up(&m.git, &m.forge, &["alpha".to_string()]).unwrap();
        }
        assert!(!m.git.branch_exists("alpha"));
        assert!(Store::load(&m.git).unwrap().let_go.contains_key(&at), "{in_worktree}");
    }
}

/// Every way a host merges, with the merge commit named or not, its branch gone there or not, trunk past it by a change
/// to the same lines, and a refresh that lets go of the branch before the sync restacks.
#[test]
fn an_everyday_merge_never_stops_the_restack_above_it() {
    let ways = [
        MergeStrategy::Squash,
        MergeStrategy::MergeCommit,
        MergeStrategy::FastForward,
        MergeStrategy::Rebase,
    ];
    let hosts = [ProviderKind::Bitbucket, ProviderKind::GitHub, ProviderKind::GitLab];
    let each = |n: usize| {
        (hosts[n % 3], ways[n / 3 % 4], (n / 12).is_multiple_of(2), (n / 24).is_multiple_of(2), n / 48 == 0)
    };
    std::thread::scope(|on| {
        for from in 0..8 {
            murdock_core::work::spawn_scoped(on, "merges", move || {
                for n in (from..96).step_by(8) {
                    let (host, way, named, closes, refreshed) = each(n);
                    let m = pushed_plainly_on(host);
                    m.forge.set_strategies(&[way]);
                    let head = Some(sh(&m.work, &["rev-parse", "alpha"]));
                    let req = MergeRequest {
                        head,
                        close_source_branch: closes,
                        strategy: way,
                        ..Default::default()
                    };
                    m.forge.merge(m.forge.pr("alpha").id, &req).unwrap();
                    if !named {
                        m.forge.set_merge_commit("alpha", "");
                    }
                    if refreshed {
                        sh(&m.work, &["pull", "-q", "--ff-only", "origin", "main"]);
                        tidy(&m.git, &m.forge).unwrap();
                    }
                    let at = m.work.with_file_name("later");
                    sh(&m.origin, &["worktree", "add", "-q", "--detach", at.to_str().unwrap(), "main"]);
                    commit(&at, "alpha-1", "other\n", "later");
                    let later = sh(&at, &["rev-parse", "HEAD"]);
                    sh(&m.origin, &["update-ref", "refs/heads/main", &later]);
                    let report = sync(&m.git, &m.forge).unwrap();
                    let of = format!("{host:?} {way:?} {named} {closes} {refreshed}: {report:?}");
                    assert!(!says(&report).iter().any(|l| l.contains("has the last of")), "{of}");
                    // Where trunk has the commits themselves they are only behind it, and a sync leaves that.
                    let behind =
                        refreshed && matches!(way, MergeStrategy::MergeCommit | MergeStrategy::FastForward);
                    let on = |b: &&str| m.git.is_ancestor(&later, b);
                    assert!(behind || ["beta", "gamma", "delta", "sigma"].iter().all(on), "{of}");
                    assert!(Store::load(&m.git).unwrap().let_go.is_empty(), "{of}");
                }
            });
        }
    });
}

/// It took the one under it along, and somebody took both off trunk: that one landed no more than it did.
#[test]
fn one_under_a_kept_branch_is_not_said_to_have_landed_with_it() {
    let m = pushed_plainly();
    let was = sh(&m.origin, &["rev-parse", "main"]);
    m.forge.set_destination("beta", "main");
    merges_there(&m.work, &m.forge, "beta", true);
    sh(&m.origin, &["update-ref", "refs/heads/main", &was]);
    for _ in 0..2 {
        let report = sync(&m.git, &m.forge).unwrap();
        assert!(says(&report).iter().any(|l| l.starts_with("beta is kept: ")), "{report:?}");
        assert!(report.asks.is_empty() && m.forge.pr("alpha").state == PrState::Open, "{report:?}");
        assert_eq!(Store::load(&m.git).unwrap().get("beta").unwrap().parent, "alpha");
    }
}

/// Its page merges what origin has of `branch`, and deletes that.
fn host_merges(m: &Merged, branch: &str) {
    let head = Some(sh(&m.origin, &["rev-parse", branch]));
    let how = MergeRequest {
        strategy: murdock_core::forge::MergeStrategy::Squash,
        head,
        close_source_branch: true,
        ..Default::default()
    };
    m.forge.merge(m.forge.pr(branch).id, &how).unwrap();
}

/// Its pull request was sent to one above it and merged there, while trunk moved. The commit was dropped from every
/// branch, as if trunk had it.
#[test]
fn what_merged_into_a_branch_above_it_stays_on_that() {
    for into in ["beta", "gamma"] {
        let m = pushed_plainly();
        let own = sh(&m.work, &["log", "-1", "--format=%s", "alpha"]);
        puts_on(&m.origin, "main", "news-on-main");
        m.forge.set_destination("alpha", into);
        host_merges(&m, "alpha");
        let said = sync(&m.git, &m.forge).unwrap();
        assert!(!m.git.branch_exists("alpha"), "{said:?}");
        for (at, b) in [(&m.work, "beta"), (&m.work, "gamma"), (&m.origin, "beta"), (&m.origin, "gamma")] {
            let has = sh(at, &["log", "--format=%s", &format!("main..{b}")]);
            assert_eq!(has.lines().filter(|l| *l == own).count(), 1, "into {into}: {b} has {has}; {said:?}");
        }
    }
}

/// The host's page merged mine with a commit a teammate had just put on it, and deleted the branch. The commit it
/// ended on never came here, and its merge is on trunk.
#[test]
fn a_branch_that_a_teammate_pushed_to_and_that_merged_goes_without_a_word() {
    for (adds_here, cleans_up) in [(false, false), (true, false), (false, true)] {
        let m = pushed_plainly();
        if adds_here {
            sh(&m.work, &["checkout", "-q", "alpha"]);
            adds(&m.work, "since");
            sh(&m.work, &["checkout", "-q", "main"]);
        }
        puts_on(&m.origin, "alpha", "theirs");
        host_merges(&m, "alpha");
        let rows = branch_states(&m.git, &m.forge, &Store::load(&m.git).unwrap(), &[]).unwrap();
        let row = rows.iter().find(|i| i.branch == "alpha").unwrap();
        assert_eq!(row.action() == Some(Action::Submit), adds_here, "{row:?}");
        let report = match cleans_up {
            true => {
                sh(&m.work, &["fetch", "-q"]);
                murdock_core::stack::clean_up(&m.git, &m.forge, &["alpha".into()]).unwrap()
            }
            false => sync(&m.git, &m.forge).unwrap(),
        };
        assert!(says(&report).is_empty(), "{report:?}");
        assert_eq!(m.git.branch_exists("alpha"), adds_here, "{report:?}");
        let has = sh(&m.work, &["ls-tree", "--name-only", "gamma"]);
        assert!(has.lines().any(|f| f == "gamma-1"), "{has}");
    }
}

/// The same with nothing on alpha, so that a clean-up has no branch to leave its work with.
fn pushed_alone() -> Merged {
    let (_t, work, git) = repo();
    let (forge, origin) = (FakeForge::new(ProviderKind::Bitbucket), _t.path().join("origin.git"));
    forge.moves_refs(&origin);
    sh(&work, &["checkout", "-q", "-b", "alpha"]);
    adds(&work, "alpha-1");
    track(&git, "alpha", "main").unwrap();
    sh(&work, &["push", "-q", "origin", "alpha"]);
    forge.create_pr(&opens("alpha", "main")).unwrap();
    sh(&work, &["checkout", "-q", "main"]);
    Merged { _t, work, origin, git, forge }
}

/// Each way to tidy, with branches on alpha and without. A clean-up leaves its work with those.
fn ways() -> impl Iterator<Item = (usize, Merged)> {
    [(0, true), (2, true), (0, false), (1, false), (2, false)]
        .into_iter()
        .map(|(how, on_it)| (how, if on_it { pushed_plainly() } else { pushed_alone() }))
}

/// How somebody comes to tidy: a sync, the clean-up of it, and the sync that follows on a merge.
fn tidies(
    m: &Merged,
    how: usize,
    agreed: &murdock_core::stack::effect::Agreed,
) -> murdock_core::flow::Report {
    match how {
        0 => sync(&m.git, &m.forge),
        1 => {
            sh(&m.work, &["fetch", "-q", "--prune"]);
            murdock_core::stack::clean_up(&m.git, &m.forge, &["alpha".into()])
        }
        _ => sync_after_merge(&m.git, &m.forge, agreed, true),
    }
    .unwrap()
}

/// A teammate pushed over mine on origin, so that my commit was gone there, and then it merged: "merged" is true, and
/// my commit is only here.
#[test]
fn a_commit_that_was_pushed_away_before_the_merge_is_kept() {
    for ((adds_here, silent), (how, m)) in
        [(false, false), (true, false), (false, true)].into_iter().flat_map(|c| ways().map(move |w| (c, w)))
    {
        let agreed = murdock_core::stack::effect::Agreed::standing(&m.git, &m.forge, None).unwrap();
        if adds_here {
            sh(&m.work, &["checkout", "-q", "alpha"]);
            adds(&m.work, "since");
            sh(&m.work, &["checkout", "-q", "main"]);
        }
        takes_off(&m.origin, "alpha");
        puts_on(&m.origin, "alpha", "theirs");
        host_merges(&m, "alpha");
        if silent {
            (1..9).for_each(|n| m.forge.refuse_next("commits_of", n, "it is down"));
        }
        let was = sh(&m.work, &["rev-parse", "alpha"]);
        for _ in 0..2 {
            let report = tidies(&m, how, &agreed);
            let all = says(&report);
            let of: Vec<&String> = all.iter().filter(|l| l.contains("alpha")).collect();
            let why = match (silent, adds_here && how != 1) {
                (_, true) => "and alpha has some since. Push alpha, or delete it",
                (false, _) => "#1 merged without what alpha has here. Delete alpha",
                (true, _) => "so nobody can tell that main has its work. Delete alpha",
            };
            assert!(of.len() == 1 && of[0].contains(why), "{how} {adds_here} {silent}: {report:?}");
            let at = sh(&m.work, &["rev-parse", "alpha"]);
            let has = sh(&m.work, &["ls-tree", "--name-only", &at]);
            assert!(has.lines().any(|f| f == "alpha-1"), "{has}");
            assert!(adds_here || at == was, "{report:?}");
        }
    }
}

/// The teammate changed my file too, so that trunk shows nothing of mine as I made it: the host's list has my commit.
#[test]
fn the_host_is_asked_whether_a_commit_went_in_only_where_trunk_does_not_show_it() {
    for (silent, (how, m)) in [false, true].into_iter().flat_map(|s| ways().map(move |w| (s, w))) {
        let agreed = murdock_core::stack::effect::Agreed::standing(&m.git, &m.forge, None).unwrap();
        let theirs = clone_at(&m.origin, "theirs", "alpha");
        commit(&theirs, "alpha-1", "better", "theirs");
        sh(&theirs, &["push", "-q"]);
        host_merges(&m, "alpha");
        if silent {
            m.forge.refuse_next("commits_of", 1, "it is down");
        }
        let report = tidies(&m, how, &agreed);
        assert_eq!(m.forge.calls("commits_of"), 1, "{report:?}");
        assert_eq!(m.git.branch_exists("alpha"), silent, "{how}: {report:?}");
        assert_eq!(says(&report).iter().any(|l| l.contains("nobody can tell")), silent, "{report:?}");
        // It answers by the next one.
        assert!(!silent || says(&tidies(&m, how, &agreed)).is_empty() && !m.git.branch_exists("alpha"));
    }
}

/// What origin said before the pull requests were read is asked again before a branch goes by it. Others merge into
/// trunk all day, and that keeps nothing.
#[test]
fn a_sync_deletes_by_what_origin_has_once_the_pull_requests_were_read() {
    for (then, how) in [("gains", 0), ("gains", 2), ("loses", 0), ("loses", 2), ("away", 0), ("away", 2)] {
        let m = pushed_plainly();
        let agreed = murdock_core::stack::effect::Agreed::standing(&m.git, &m.forge, None).unwrap();
        host_merges(&m, "alpha");
        let origin = m.origin.clone();
        m.forge.before_next("list_open_prs", 1, move || match then {
            "gains" => puts_on(&origin, "main", "more"),
            "loses" => takes_off(&origin, "main"),
            _ => std::fs::rename(&origin, origin.with_extension("away")).unwrap(),
        });
        let report = match how {
            0 => sync(&m.git, &m.forge),
            _ => sync_after_merge(&m.git, &m.forge, &agreed, true),
        }
        .unwrap();
        let kept = then != "gains";
        assert_eq!(m.git.branch_exists("alpha"), kept, "{then} {how}: {report:?}");
        let why = "alpha is kept: origin changed or did not answer while this ran. Sync again";
        let left: Vec<String> = report.left.iter().map(|l| l.typed()).collect();
        assert_eq!(left.iter().any(|l| l == why), kept, "{then} {how}: {report:?}");
    }
}

/// Trunk is read from upstream, and the fork that pushes go to has an old one.
#[test]
fn a_sync_deletes_what_merged_where_the_fork_has_an_old_trunk() {
    let m = pushed_plainly();
    let fork = m.origin.with_file_name("fork.git");
    sh(&m.work, &["clone", "-q", "--bare", m.origin.to_str().unwrap(), fork.to_str().unwrap()]);
    sh(&m.work, &["config", "remote.origin.pushurl", fork.to_str().unwrap()]);
    host_merges(&m, "alpha");
    let report = sync(&m.git, &m.forge).unwrap();
    assert!(!m.git.branch_exists("alpha"), "{report:?}");
}

/// One merges between the fetch of trunk and the read of the pull requests, by itself or beside one from before.
#[test]
fn what_merges_as_a_sync_runs_is_under_what_sat_on_it() {
    for with_another in [true, false] {
        let m = pushed_plainly();
        sh(&m.work, &["checkout", "-q", "-b", "lone", "main"]);
        adds(&m.work, "lone");
        track(&m.git, "lone", "main").unwrap();
        submit_up_to(&m.git, &m.forge, "lone", false, &asks_nobody(&m.git)).unwrap();
        sh(&m.work, &["checkout", "-q", "main"]);
        if with_another {
            host_merges(&m, "lone");
        }
        let forge = std::sync::Arc::new(m.forge);
        let (once, id) = (std::sync::Arc::new(std::sync::Once::new()), forge.pr("alpha").id);
        for call in ["list_open_prs", "prs_for_branches"] {
            let (once, host, origin) = (once.clone(), forge.clone(), m.origin.clone());
            let merges = move || {
                let head = Some(sh(&origin, &["rev-parse", "alpha"]));
                let strategy = murdock_core::forge::MergeStrategy::Squash;
                let how = MergeRequest { strategy, head, close_source_branch: true, ..Default::default() };
                host.merge(id, &how).unwrap();
            };
            forge.before_next(call, 1, move || once.call_once(merges));
        }
        let report = sync(&m.git, &*forge).unwrap();
        assert_eq!(m.git.branch_exists("lone"), !with_another, "{report:?}");
        assert!(!m.git.branch_exists("alpha"), "{report:?}");
        assert!(
            sh(&m.work, &["ls-tree", "--name-only", "beta"]).lines().any(|f| f == "alpha-1"),
            "{report:?}"
        );
        assert!(!report.left.iter().any(|l| l.typed().contains("Somebody took")), "{report:?}");
    }
}

/// What merged as it is here, whichever way, needs no question more.
#[test]
fn an_ordinary_sync_does_not_ask_for_the_commits_of_a_pull_request() {
    use murdock_core::forge::MergeStrategy::{MergeCommit, Rebase, Squash};
    for (how, strategy) in (0..3).flat_map(|h| [Squash, MergeCommit, Rebase].map(|s| (h, s))) {
        for theirs in [false, true] {
            let m = pushed_plainly();
            let agreed = murdock_core::stack::effect::Agreed::standing(&m.git, &m.forge, None).unwrap();
            if theirs {
                puts_on(&m.origin, "alpha", "theirs");
            }
            let head = Some(sh(&m.origin, &["rev-parse", "alpha"]));
            let of = MergeRequest { strategy, head, close_source_branch: true, ..Default::default() };
            m.forge.merge(1, &of).unwrap();
            let report = tidies(&m, how, &agreed);
            assert!(
                says(&report).is_empty() && !m.git.branch_exists("alpha"),
                "{how} {strategy:?} {report:?}"
            );
            assert_eq!(m.forge.calls("commits_of"), 0, "{how} {strategy:?}");
        }
    }
}

/// Each merged into the one under it on the host's page, the highest first, so none ended on a commit that is here.
#[test]
fn a_stack_merged_from_the_top_on_the_host_goes_without_a_word() {
    let m = pushed_plainly();
    for b in ["gamma", "beta", "alpha"] {
        host_merges(&m, b);
    }
    let report = sync(&m.git, &m.forge).unwrap();
    assert!(says(&report).is_empty(), "{report:?}");
    for b in ["alpha", "beta", "gamma"] {
        assert!(!m.git.branch_exists(b), "{b}: {report:?}");
    }
    let has = sh(&m.work, &["ls-tree", "--name-only", "origin/main"]);
    assert!(["alpha-1", "beta-1", "gamma-1"].iter().all(|f| has.lines().any(|l| l == *f)), "{has}");
}

/// A clone cut short has nothing that trunk and the branch share, so git compares none of it.
#[test]
fn a_clone_cut_short_keeps_what_it_cannot_compare() {
    for cleans_up in [false, true] {
        let m = pushed_plainly();
        merges_there(&m.work, &m.forge, "beta", true);
        takes_off(&m.origin, "alpha");
        let was = sh(&m.work, &["rev-parse", "beta"]);
        let url = format!("file://{}", m.origin.display());
        sh(&m.work, &["remote", "set-url", "origin", &url]);
        puts_on(&m.origin, "alpha", "later");
        sh(&m.work, &["fetch", "-q", "--depth=1", "origin"]);
        assert!(!git_ok(&m.work, &["merge-base", "origin/alpha", "beta"]), "they share a commit");
        let report = match cleans_up {
            true => murdock_core::stack::clean_up(&m.git, &m.forge, &["beta".into()]).unwrap(),
            false => sync(&m.git, &m.forge).unwrap(),
        };
        assert!(cleans_up || says(&report).iter().any(|l| l.starts_with("beta is kept")), "{report:?}");
        assert!(cleans_up || sh(&m.work, &["rev-parse", "beta"]) == was, "{report:?}");
    }
}

/// Origin is down: a sync keeps what it cannot look up, and so does a clean-up.
#[test]
fn a_clean_up_keeps_what_a_sync_keeps_where_origin_is_down() {
    let m = pushed_plainly();
    merges_there(&m.work, &m.forge, "beta", true);
    sh(&m.work, &["remote", "set-url", "origin", "/nowhere/at/all.git"]);
    let report = murdock_core::stack::clean_up(&m.git, &m.forge, &["beta".into()]).unwrap();
    let why = "beta is kept: origin did not answer, so nobody can tell that alpha has its work. Try again once it does";
    assert_eq!(says(&report), [why]);
    assert!(m.git.branch_exists("beta"));
    let plan = plan::clean_up(&m.git, &m.forge, &["beta".into()]).unwrap();
    assert!(plan.steps.is_empty() && plan.notes.contains(&why.to_string()), "{plan:?}");
}

/// What sits on one that goes is pointed past it on the host, which the plan says.
#[test]
fn the_plan_of_a_clean_up_names_what_it_moves_on_the_host() {
    let m = pushed_plainly();
    merges_there(&m.work, &m.forge, "alpha", true);
    sh(&m.work, &["fetch", "-q"]);
    let plan = plan::clean_up(&m.git, &m.forge, &["alpha".into()]).unwrap();
    assert!(plan.steps.contains(&"Point #2 at main".to_string()), "{plan:?}");
    assert!(!plan.notes.iter().any(|n| n.contains("the host")), "{plan:?}");
    murdock_core::stack::clean_up(&m.git, &m.forge, &["alpha".into()]).unwrap();
    assert_eq!(m.forge.pr("beta").destination_branch, "main");
}

/// Nothing needs a restack, so that somebody deleted it is only seen by the pull request that goes there.
#[test]
fn what_goes_to_a_deleted_branch_names_the_way_out() {
    let m = pushed_plainly();
    sh(&m.origin, &["update-ref", "-d", "refs/heads/beta"]);
    let report = sync(&m.git, &m.forge).unwrap();
    let told = report.lines().join("\n");
    assert!(told.contains("Push beta to put it back there"), "{told}");
}

/// Where it went lands without its work, so what sits on it would lose that by a restack.
#[test]
fn a_kept_branch_stays_where_it_is_as_what_it_went_into_lands() {
    let m = pushed_plainly();
    merges_there(&m.work, &m.forge, "beta", true);
    takes_off(&m.origin, "alpha");
    merges_there(&m.work, &m.forge, "alpha", true);
    let was = tips(&m.work);
    for _ in 0..2 {
        let report = sync(&m.git, &m.forge).unwrap();
        let why = "beta is kept: it merged into alpha, and alpha merged without that, so only gamma and delta still have its work. \
                   Delete beta and they keep it";
        assert!(says(&report).iter().any(|l| l == why), "{report:?}");
        let now = tips(&m.work);
        assert!(["beta", "gamma", "delta"].iter().all(|b| now.get(*b) == was.get(*b)), "{report:?}");
    }
}

/// The host kept what merged, and what that went into is deleted: a host takes no pull request there.
#[test]
fn no_pull_request_is_pointed_at_a_branch_that_somebody_deleted() {
    let m = pushed_plainly();
    let kept = sh(&m.origin, &["rev-parse", "beta"]);
    merges_there(&m.work, &m.forge, "beta", true);
    sh(&m.origin, &["update-ref", "refs/heads/beta", &kept]);
    sh(&m.origin, &["update-ref", "-d", "refs/heads/alpha"]);
    for n in 0..2 {
        let report = sync(&m.git, &m.forge).unwrap();
        let told = says(&report).iter().any(|l| l.starts_with("alpha stays as it is here"));
        assert!(told || n == 1, "{report:?}");
        assert_eq!(m.forge.pr("gamma").destination_branch, "beta");
    }
}

#[test]
fn a_trunk_that_origin_has_no_more_is_not_offered_to_be_deleted() {
    let m = pushed_plainly();
    sh(&m.origin, &["symbolic-ref", "HEAD", "refs/heads/other"]);
    sh(&m.origin, &["update-ref", "-d", "refs/heads/main"]);
    let report = sync(&m.git, &m.forge).unwrap();
    assert_eq!(says(&report), ["main was not updated: origin has no branch main"]);
}

/// Git itself pushed it, so that it follows its own there is all that says it was. The dry run says what the sync says.
#[test]
fn a_dry_run_of_sync_says_that_a_branch_was_deleted_on_origin() {
    use murdock_core::stack::rehearse::rehearse_sync;
    let (t, work, git) = repo();
    let (odd, origin) = ("a\"b/c.d", t.path().join("origin.git"));
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.moves_refs(&origin);
    for (b, on) in [("low", "main"), (odd, "low")] {
        sh(&work, &["checkout", "-q", "-b", b, on]);
        commit(&work, &b[..1], b, b);
        track(&git, b, on).unwrap();
        sh(&work, &["push", "-q", "-u", "origin", b]);
        forge.create_pr(&opens(b, on)).unwrap();
    }
    sh(&work, &["checkout", "-q", "main"]);
    merges(&origin, &forge, "low");
    sh(&origin, &["update-ref", "-d", &format!("refs/heads/{odd}")]);
    let would = rehearse_sync(&git, &forge).unwrap();
    let did = sync(&git, &forge).unwrap();
    assert_eq!(would.report.lines(), did.lines());
    let why = format!("{odd} stays as it is here: somebody deleted it on origin");
    assert!(did.stopped.is_none() && did.left.iter().any(|l| l.typed().starts_with(&why)), "{did:?}");
    assert!(would.pushed.is_empty(), "{:?}", would.pushed);
}

/// The host deletes a branch as it merges it. Nobody is stopped by that, nor by an undo of a first push.
#[test]
fn a_branch_that_went_by_a_merge_or_an_undo_is_not_called_deleted() {
    use murdock_core::git::journal::{By, recorded, undo};
    for squashed in [false, true] {
        let m = all_open();
        if squashed {
            merges(&m.origin, &m.forge, "alpha");
        } else {
            sh(&m.origin, &["update-ref", "refs/heads/main", "alpha"]);
            m.forge.set_state("alpha", PrState::Merged);
        }
        sh(&m.origin, &["update-ref", "-d", "refs/heads/alpha"]);
        sh(&m.work, &["fetch", "-q", "--prune"]);
        assert_eq!(sync(&m.git, &m.forge).unwrap().stopped, None, "squashed: {squashed}");
        for b in ["beta", "gamma", "delta", "sigma"] {
            assert!(m.git.is_ancestor("main", b) && m.at(b).0 == m.at(b).1, "{b}");
        }
    }
    let m = all_open();
    sh(&m.work, &["checkout", "-q", "-b", "new"]);
    adds(&m.work, "new-1");
    track(&m.git, "new", "main").unwrap();
    let (_, record) = recorded(&m.git, By::Command, "push", |git| push_branch(git, "new")).unwrap();
    undo(&m.git, &record.entry.unwrap()).unwrap();
    assert!(!m.git.remote_heads("origin", &["new"]).unwrap().contains_key("new"));
    sh(&m.work, &["checkout", "-q", "main"]);
    adds(&m.work, "trunk");
    let done = restack(&m.git, "new").unwrap();
    assert!(matches!(done, murdock_core::stack::Restacked::Done(_)), "{done:?}");
    push_branch(&m.git, "new").unwrap();
}

/// It went down into what is under the branch, on origin alone and not fetched: it is lost nowhere, and this is asked
/// of origin, as what was heard last of the one under it says otherwise.
#[test]
fn a_commit_moved_down_on_origin_is_not_called_taken_off() {
    let m = all_open();
    let theirs = sh(&m.origin, &["rev-parse", "beta"]);
    sh(&m.origin, &["update-ref", "refs/heads/alpha", &theirs]);
    takes_off(&m.origin, "beta");
    let done = restack(&m.git, "beta").unwrap();
    assert!(matches!(done, murdock_core::stack::Restacked::Done(_)), "{done:?}");
}

/// Two commits of one name: the stop says which by its ID.
#[test]
fn a_commit_that_was_taken_off_is_told_from_one_of_the_same_name() {
    let m = all_open();
    sh(&m.work, &["checkout", "-q", "beta"]);
    for file in ["one", "two"] {
        commit(&m.work, file, file, "wip");
    }
    sh(&m.work, &["checkout", "-q", "main"]);
    restack(&m.git, "beta").unwrap();
    submit_all(&m.git, &m.forge, &asks_nobody(&m.git)).unwrap();
    takes_off(&m.origin, "beta");
    let (gone, stays) = (m.at("beta").0, m.git.rev_parse("beta~1").unwrap());
    let why = update(&m.git, &m.forge, "beta").unwrap().stopped.unwrap().reason;
    assert!(why.contains(&format!("{} \"wip\"", &gone[..12])) && !why.contains(&stays[..12]), "{why}");
}

/// Trunk has its work, and no host is there to say that it merged.
#[test]
fn a_branch_whose_work_landed_is_not_called_deleted_where_no_host_says_so() {
    for squashed in [false, true] {
        let m = all_open();
        let made = ["commit-tree", "alpha^{tree}", "-p", "main", "-m", "Merged alpha"];
        let made = if squashed { sh(&m.origin, &made) } else { m.at("alpha").1 };
        sh(&m.origin, &["update-ref", "refs/heads/main", &made]);
        sh(&m.origin, &["update-ref", "-d", "refs/heads/alpha"]);
        sh(&m.work, &["fetch", "-q", "--prune"]);
        let done = restack(&m.git, "alpha").unwrap();
        assert!(matches!(done, murdock_core::stack::Restacked::Done(_)), "squashed: {squashed}: {done:?}");
    }
}

/// The answer to a fold was lost, and it was undone here. What origin has is ours, and nobody is blamed for it.
#[test]
fn a_push_whose_answer_was_lost_is_not_called_somebody_elses() {
    let m = all_open();
    sh(&m.work, &["checkout", "-q", "alpha"]);
    sh(&m.work, &["reset", "-q", "--soft", "HEAD~2"]);
    // A fold writes a commit of another day: of one time with what was there, it would pass for an amend.
    let me = ["-c", "user.email=test@example.com", "commit", "-q", "-m", "alpha as one"];
    sh(&m.work, &[&me[..], &["--date", "2020-01-01T00:00:00Z"]].concat());
    // Origin takes it, and nothing here hears of that.
    unheard(&m.work, true, || {
        push_branch(&m.git, "alpha").unwrap_err();
        Ok(())
    });
    let sent = m.at("alpha").1;
    sh(&m.work, &["reset", "-q", "--hard", "origin/alpha"]);
    assert!(m.at("alpha").0 != sent && m.at("alpha").1 == sent);
    sh(&m.work, &["checkout", "-q", "main"]);
    adds(&m.work, "trunk");
    let done = restack(&m.git, "alpha").unwrap();
    assert!(matches!(done, murdock_core::stack::Restacked::Done(_)), "{done:?}");
    submit_all(&m.git, &m.forge, &asks_nobody(&m.git)).unwrap();
    assert!(m.at("alpha").0 == m.at("alpha").1);
}

/// Whatever moves a branch and then pushes it, or moves it for a push to send.
#[test]
fn no_restack_puts_back_what_was_taken_off() {
    use murdock_core::config::SyncHow;
    use murdock_core::stack::sync_pr;
    type Press = fn(&Merged) -> anyhow::Result<murdock_core::flow::Report>;
    let each: [(&str, Press); 3] = [
        ("restack and push", |m| update(&m.git, &m.forge, "alpha")),
        ("sync of one, by rebase", |m| {
            sync_pr(&m.git, &m.forge, "alpha", SyncHow::Rebase, &pin_of(&m.git, "alpha"))
        }),
        ("sync of one, by merge", |m| {
            sync_pr(&m.git, &m.forge, "alpha", SyncHow::Merge, &pin_of(&m.git, "alpha"))
        }),
    ];
    for (how, press) in each {
        let m = all_open();
        adds(&m.work, "trunk");
        takes_off(&m.origin, "alpha");
        let was = m.at("alpha");
        let said = match press(&m) {
            Ok(r) => r.stopped.unwrap_or_else(|| panic!("{how}: {:?}", r.done)).reason,
            Err(e) => format!("{e:#}"),
        };
        assert!(said.contains("took 1 commit off origin/alpha") && said.contains("alpha-2"), "{how}: {said}");
        assert_eq!(m.at("alpha"), was, "{how}");
        sh(&m.work, &["fetch", "-q"]);
        let how = if how.ends_with("merge") { SyncHow::Merge } else { SyncHow::Rebase };
        for p in [plan::sync_pr(&m.git, &m.forge, "alpha", how), plan::restack(&m.git, &m.forge, "alpha")] {
            let p = p.unwrap();
            assert!(p.blocked.as_ref().is_some_and(|b| b.contains("took 1 commit off")), "{p:?}");
        }
    }
}

/// A push of it puts it back on purpose, and says so.
#[test]
fn a_push_plan_says_what_it_puts_back() {
    let m = alpha_merged();
    let lost = m.at("beta").0;
    takes_off(&m.origin, "beta");
    sh(&m.work, &["fetch", "-q"]);
    m.forge.set_state("alpha", PrState::Open);
    let says = format!("Puts {} \"beta-2\" back on beta, which lost it on origin", &lost[..12]);
    for p in [
        plan::push(&m.git, &m.forge, "beta", None),
        plan::push_stack(&m.git, &m.forge, "beta"),
        plan::push_all(&m.git, &m.forge),
    ] {
        let p = p.unwrap();
        assert!(p.notes.contains(&says), "{p:?}");
    }
}

/// Release is in no stack and was brought up to trunk. A teammate took that off, as they want none of it there yet.
#[test]
fn a_push_asks_about_trunks_own_where_somebody_took_it_off() {
    let (t, work, git) = repo();
    let origin = t.path().join("origin.git");
    sh(&work, &["push", "-q", "origin", "main", "main:release"]);
    sh(&work, &["fetch", "-q", "origin"]);
    sh(&work, &["checkout", "-q", "-b", "release", "origin/release"]);
    let was = sh(&work, &["rev-parse", "release"]);
    puts_on(&origin, "main", "of-trunk");
    sh(&work, &["fetch", "-q", "origin"]);
    sh(&work, &["merge", "-q", "--ff-only", "origin/main"]);
    push_branch(&git, "release").unwrap();
    sh(&origin, &["update-ref", "refs/heads/release", &was]);
    sh(&work, &["fetch", "-q", "origin"]);
    let why = push_branch(&git, "release").map_err(|e| format!("{e:#}"));
    assert!(why.as_ref().is_err_and(|e| e.contains("\"of-trunk\"")), "{why:?}");
    assert_eq!(sh(&origin, &["rev-parse", "release"]), was);
}

/// Whoever heard of it here and whoever did not, no push puts it back that nobody was told of.
#[test]
fn a_push_puts_back_nothing_that_nobody_was_told_of() {
    let m = all_open();
    takes_off(&m.origin, "beta");
    for press in [
        |m: &Merged| push_branch(&m.git, "beta").map(drop),
        |m: &Merged| submit_all(&m.git, &m.forge, &asks_nobody(&m.git)).map(drop),
        |m: &Merged| submit_up_to(&m.git, &m.forge, "beta", false, &asks_nobody(&m.git)).map(drop),
        |m: &Merged| push_over(&m.git, "beta").map(drop),
    ] {
        for heard in ["beta", "beta^"] {
            let was = sh(&m.origin, &["for-each-ref"]);
            sh(&m.work, &["update-ref", "refs/remotes/origin/beta", heard]);
            let e = press(&m).unwrap_err();
            assert!(e.is::<PutsBack>(), "{e:#}");
            let said = format!("{e:#}");
            assert!(said.contains("took 1 commit off origin/beta") && said.contains("beta-2"), "{said}");
            assert_eq!(sh(&m.origin, &["for-each-ref"]), was);
        }
    }
    sh(&m.work, &["update-ref", "refs/remotes/origin/beta", "beta"]);
    let p = plan::push(&m.git, &m.forge, "beta", None).unwrap();
    assert!(p.notes.iter().any(|n| n.contains("back on beta, which lost it on origin")), "{p:?}");
    // A yes to one commit is none to the next that went.
    takes_off(&m.origin, "beta");
    let was = sh(&m.origin, &["for-each-ref"]);
    let e = submit_up_to(&m.git, &m.forge, "beta", false, &p.asks).unwrap_err();
    assert!(e.is::<PutsBack>() && format!("{e:#}").contains("beta-1"), "{e:#}");
    assert_eq!(sh(&m.origin, &["for-each-ref"]), was);
    let p = plan::push(&m.git, &m.forge, "beta", None).unwrap();
    submit_up_to(&m.git, &m.forge, "beta", false, &p.asks).unwrap();
    assert!(m.there("beta").contains(&"beta-2".to_string()));
}

/// The new name would have it on origin, and nobody asked for that.
#[test]
fn a_rename_takes_nothing_up_again_that_somebody_took_off() {
    use murdock_core::stack::rename;
    let m = all_open();
    takes_off(&m.origin, "beta");
    let e = format!("{:#}", rename::plan(&m.git, Some(&m.forge), "beta", "better").unwrap_err());
    assert!(e.contains("beta-2") && e.contains("Push beta to put back"), "{e}");
    sh(&m.work, &["branch", "-f", "beta", "beta^"]);
    rename::plan(&m.git, Some(&m.forge), "beta", "better").unwrap();
}

/// A rename here closes nothing of theirs.
#[test]
fn a_strangers_fork_with_the_same_name_stops_no_rename() {
    use murdock_core::stack::rename;
    let m = all_open();
    let theirs = m.forge.open_from_fork("bob", "beta", "main");
    let plan = rename::plan(&m.git, Some(&m.forge), "beta", "better").unwrap();
    let report = rename::run(&m.git, Some(&m.forge), &plan, true).unwrap();
    assert!(report.stopped.is_none(), "{report:?}");
    let left = m.forge.get_pr(theirs).unwrap();
    assert_eq!((left.state, &*left.destination_branch), (PrState::Open, "main"));
}

/// The look is of what is under the branch too, and that is not what the restack was shown or went onto.
#[test]
fn a_restack_says_nothing_of_the_parent_it_did_not_go_onto() {
    let m = all_open();
    amends(&m.work, "alpha", "alpha-2");
    push_branch(&m.git, "alpha").unwrap();
    let heard = m.git.remote_tip("origin", "alpha");
    puts_on(&m.origin, "alpha", "theirs");
    let report = update(&m.git, &m.forge, "beta").unwrap();
    assert!(report.stopped.is_none() && m.git.is_ancestor("alpha", "beta"), "{report:?}");
    assert_eq!(m.git.remote_tip("origin", "alpha"), heard);
}

/// Whatever the host does not answer, what was done is said and the rest goes on.
#[test]
fn a_yes_that_is_not_due_costs_the_sync_nothing() {
    use murdock_core::stack::deed::Deed;
    // The third read is of the yes: each of the two that go to trunk is read as it goes.
    for fails in [0, 3] {
        let m = alpha_merged();
        m.forge.set_author("delta", "alice");
        let early = Deed::moves(&m.forge.pr("delta"), "main");
        if fails > 0 {
            m.forge.fail_next("get_pr", fails, "try again later");
        }
        let Ok(report) = sync_agreed(&m.git, &m.forge, &[early]) else { panic!("{fails}: no report") };
        let why = report.stopped.as_ref().map(|s| s.reason.clone()).unwrap_or_default();
        assert!(why.contains("alice's #4 goes to main instead of gamma"), "{fails}: {report:?}");
        assert_eq!(m.forge.pr("delta").destination_branch, "gamma");
        assert!(report.done.contains(&"#2 beta: restacked and pushed".to_string()), "{fails}: {report:?}");
    }
}

/// A host may close what goes to a branch that is deleted, as one report says of Bitbucket. Its work stays, and whether it gets
/// another pull request is for the person to say.
#[test]
fn what_the_host_closed_as_its_parent_merged_keeps_its_work_and_gets_no_other_pull_request() {
    let Merged { _t, work, git, forge, .. } = all_open();
    let tip = sh(&work, &["rev-parse", "beta"]);
    merges_there(&work, &forge, "alpha", true);
    forge.set_source_commit("beta", &tip);
    forge.set_state("beta", PrState::Declined);
    let said = sync(&git, &forge).unwrap().done;
    let line = "#2 is closed, and went to alpha, which merged; beta stays here with no open pull request";
    assert_eq!(said.iter().filter(|l| *l == line).count(), 1, "{said:?}");
    assert!(states(&git, &forge).contains(&(
        "beta".into(),
        "main".into(),
        BranchState::Local { commits: 2 }
    )));
    assert_eq!(git.remote_tip("origin", "beta"), Some(tip));
    assert_eq!((forge.pr("beta").state, forge.calls("create_pr")), (PrState::Declined, 5));
}

/// GitHub moves the next one of a linked stack itself. To move it again would release the whole stack.
#[test]
fn a_sync_leaves_the_rest_of_a_linked_stack_linked() {
    for (merged, close_source_branch) in [("alpha", true), ("alpha", false), ("beta", true), ("beta", false)]
    {
        let (t, work, git) = repo();
        family(&work, &git, [2; 5]);
        let forge = FakeForge::new(ProviderKind::GitHub);
        forge.links_stacks();
        forge.moves_refs(&t.path().join("origin.git"));
        submit_all(&git, &forge, &asks_as_planned(&git, &forge)).unwrap();
        merges_there(&work, &forge, merged, close_source_branch);
        let report = sync(&git, &forge).unwrap();
        let linked = |b: &str| forge.pr(b).stack.map(|s| s.number);
        assert!(linked("gamma").is_some() && linked("gamma") == linked("delta"), "{merged}: {report:?}");
        assert_eq!(forge.pr("gamma").destination_branch, if merged == "beta" { "main" } else { "beta" });
    }
}

/// alpha merged into `staging` and its branch stays, so no host moved what sat on it: a person pointed beta there.
/// No refresh takes it back, and a sync says so. The question about a teammate's names what merged.
#[test]
fn a_pull_request_moved_by_hand_stays_and_a_question_names_what_merged() {
    for kind in ProviderKind::ALL {
        for gone in [false, true] {
            let Merged { _t, work, origin, git, forge } = all_open_on(kind, 1);
            sh(&origin, &["branch", "staging", "main"]);
            forge.set_destination("alpha", "staging");
            if gone {
                forge.set_author("beta", "bob");
            }
            merges_there(&work, &forge, "alpha", gone);
            if gone {
                let asks = sync(&git, &forge).unwrap().asks;
                let says = match kind {
                    ProviderKind::Bitbucket => {
                        "alpha merged, and bob's #2 still goes there. Move it to main?"
                    }
                    _ => "alpha merged, and bob's #2 goes to staging. Move it to main?",
                };
                assert_eq!(asks.iter().map(|d| d.offer()).collect::<Vec<_>>(), [says], "{kind:?}");
                continue;
            }
            forge.set_destination("beta", "staging");
            tidy(&git, &forge).unwrap();
            assert_eq!(forge.pr("beta").destination_branch, "staging", "{kind:?}");
            let done = sync(&git, &forge).unwrap().done;
            assert_eq!(forge.pr("beta").destination_branch, "staging", "{kind:?}: {done:?}");
            let line = "#2 goes to staging, and beta sits on main here";
            assert!(done.iter().any(|l| l == line), "{kind:?}: {done:?}");
        }
    }
}

/// alpha merged into `staging`, and beta goes there: the host moved it, or a person did before. A refresh leaves it
/// and keeps what shows that alpha merged. The sync that somebody asks for moves it.
#[test]
fn only_a_sync_moves_a_pull_request_the_host_may_have_moved() {
    for (kind, by_hand) in
        [(ProviderKind::GitHub, false), (ProviderKind::GitHub, true), (ProviderKind::GitLab, false)]
    {
        let Merged { _t, work, origin, git, forge } = all_open_on(kind, 1);
        sh(&origin, &["branch", "staging", "main"]);
        forge.set_destination("alpha", "staging");
        if by_hand {
            forge.set_destination("beta", "staging");
        }
        merges_there(&work, &forge, "alpha", true);
        let moves = forge.calls("update_pr_destination");
        for _ in 0..2 {
            tidy(&git, &forge).unwrap();
        }
        assert_eq!(forge.calls("update_pr_destination"), moves, "{kind:?}: a refresh moved one");
        assert_eq!(forge.pr("beta").destination_branch, "staging", "{kind:?}");
        let done = sync(&git, &forge).unwrap().done;
        assert!(done.contains(&"#2 beta: destination staging → main".to_string()), "{kind:?}: {done:?}");
        assert!(!git.branch_exists("alpha"), "{kind:?}: {done:?}");
    }
}

/// beta has two open pull requests, mine and one of ann's, who works in this repository. alpha merges and its
/// branch goes. Whichever of them went there, a sync names the one that goes nowhere.
#[test]
fn a_sync_says_of_each_of_two_from_one_branch() {
    for mine_to_alpha in [true, false] {
        let Merged { _t, work, origin, git, forge } = all_open_on(ProviderKind::Bitbucket, 1);
        sh(&origin, &["branch", "staging", "main"]);
        let anns = forge.open_as("ann", "beta", "staging");
        if !mine_to_alpha {
            forge.update_pr_destination(2, "staging").unwrap();
            forge.update_pr_destination(anns, "alpha").unwrap();
        }
        merges_there(&work, &forge, "alpha", true);
        let done = sync(&git, &forge).unwrap().done;
        for pr in forge.list_open_prs().unwrap().iter().filter(|p| p.is_of("beta")) {
            let says = done.iter().any(|l| l.starts_with(&format!("#{} goes to ", pr.id)));
            assert_eq!(says, pr.destination_branch != "main", "#{}: {done:?}", pr.id);
        }
    }
}

#[test]
fn an_open_pr_that_shares_no_commit_with_its_target_stops_no_sync() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "--orphan", "alone"]);
    commit(&work, "alone.txt", "x\n", "alone");
    sh(&work, &["checkout", "-q", "-b", "mine", "main"]);
    commit(&work, "mine.txt", "x\n", "mine");
    sh(&work, &["push", "-q", "origin", "alone", "mine"]);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    for b in ["alone", "mine"] {
        forge.create_pr(&murdock_core::forge::fake::opens(b, "main")).unwrap();
    }
    let report = tidy(&git, &forge).unwrap();
    assert!(report.stopped.is_none(), "{:?}", report.stopped);
    let store = Store::load(&git).unwrap();
    assert!(store.is_tracked("mine") && !store.is_tracked("alone"));
    sync(&git, &forge).unwrap();
}

/// `mid` sits on `low`, which merged before, and `top` merges into it: its checkout is asked once, for where it is now.
#[test]
fn a_base_that_a_merge_brings_up_is_said_to_stay_or_to_move_and_never_both() {
    use murdock_core::forge::MergeStrategy;
    use murdock_core::stack::effect::{Effect, There, after_merge};
    for (edited, unreadable) in [(false, false), (true, false), (false, true)] {
        let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
        for (name, onto, file) in
            [("low", "main", "low.txt"), ("mid", "low", "mid.txt"), ("top", "mid", "mid.txt")]
        {
            sh(&work, &["checkout", "-q", "-b", name, onto]);
            commit(&work, file, &format!("{name}\n"), &format!("{name}: one"));
            sh(&work, &["push", "-qu", "origin", name]);
            track(&git, name, onto).unwrap();
            let pr = forge.create_pr(&murdock_core::forge::fake::opens(name, onto)).unwrap();
            forge.set_head(pr.id, &sh(&work, &["rev-parse", name]));
        }
        sh(&work, &["checkout", "-q", "main"]);
        sh(&work, &["merge", "-q", "--squash", "low"]);
        sh(&work, &["commit", "-qm", "low squashed"]);
        sh(&work, &["push", "-q", "origin", "main"]);
        forge.set_state("low", PrState::Merged);
        let tree = work.parent().unwrap().join("mid-tree");
        sh(&work, &["worktree", "add", "-q", tree.to_str().unwrap(), "mid"]);
        if edited {
            std::fs::write(tree.join("mid.txt"), "mine\n").unwrap();
        }
        if unreadable {
            std::fs::write(tree.join(".git"), "gitdir: /nowhere\n").unwrap();
        }
        let infos =
            murdock_core::stack::branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
        let open = forge.list_open_prs().unwrap();
        let on = (&*git, &forge as &dyn Forge, There::Goes);
        let plan = after_merge(on, &open, &infos, &["top"], MergeStrategy::Squash, &[]).unwrap();
        let moves = plan.effects.iter().any(
            |e| matches!(e, Effect::Restack { branch, .. } | Effect::BringUp { branch } if branch == "mid"),
        );
        let stays: Vec<_> = plan.notes.iter().filter(|n| n.starts_with("mid stays where it is")).collect();
        assert_eq!(
            (moves, stays.len()),
            (!(edited || unreadable), usize::from(edited || unreadable)),
            "{plan:?}"
        );
        if edited {
            assert!(stays[0].contains("you have uncommitted changes in mid.txt, in "), "{stays:?}");
        }
    }
}

/// Somebody deleted a branch in the middle on origin. The list offers a push of it and no restack, a restack of what is
/// under it goes and says that it stays, and the step it names is one that goes.
#[test]
fn a_branch_deleted_on_origin_is_offered_nothing_that_is_refused() {
    let m = pushed_plainly();
    for b in ["alpha", "beta", "gamma"] {
        push_branch(&m.git, b).unwrap();
    }
    sh(&m.origin, &["update-ref", "-d", "refs/heads/beta"]);
    sh(&m.work, &["fetch", "-q", "--prune"]);
    sh(&m.work, &["checkout", "-q", "alpha"]);
    adds(&m.work, "more");
    sh(&m.work, &["checkout", "-q", "main"]);
    let row = row(&m.git, &m.forge, "beta").unwrap();
    assert_eq!((row.says(), row.action()), ("1 commit not pushed".into(), Some(Action::Push)), "{row:?}");
    let was = sh(&m.work, &["rev-parse", "beta"]);
    let report = update(&m.git, &m.forge, "alpha").unwrap();
    let line = "beta stays as it is here with gamma and delta: somebody deleted it on origin. Push beta to put it back there, \
                which asks first, or decline #2";
    assert_eq!(says(&report), [line]);
    assert_eq!(sh(&m.work, &["rev-parse", "beta"]), was);
    let why = update(&m.git, &m.forge, "beta").unwrap().stopped.unwrap().reason;
    assert!(why.contains("or delete it here once no pull request is open from it"), "{why}");
    m.forge.set_state("beta", PrState::Declined);
    deletes_here(&m.git, &m.forge, "beta").unwrap();
}

/// A clone that fetches trunk alone keeps no `origin/x` of what it pushed, which is no sign that somebody deleted it.
#[test]
fn a_clone_that_fetches_trunk_alone_calls_nothing_deleted() {
    let m = pushed_plainly();
    push_branch(&m.git, "beta").unwrap();
    let gone = || row(&m.git, &m.forge, "beta").unwrap().facts.gone;
    sh(&m.work, &["update-ref", "-d", "refs/remotes/origin/beta"]);
    assert!(gone());
    sh(&m.work, &["config", "remote.origin.fetch", "+refs/heads/main:refs/remotes/origin/main"]);
    assert!(!gone());
    sh(&m.work, &["config", "remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"]);
    assert!(gone());
    sh(&m.work, &["config", "--add", "remote.origin.fetch", "^refs/heads/be*"]);
    assert!(!gone());
}

/// What it was cut from is on trunk and in what it sits on by now, so only its own commit counts.
#[test]
fn a_clean_up_counts_only_what_is_nowhere_else() {
    let m = pushed_plainly();
    sh(&m.work, &["checkout", "-q", "gamma"]);
    host_merges(&m, "alpha");
    sync(&m.git, &m.forge).unwrap();
    sh(&m.work, &["checkout", "-q", "main"]);
    let store = Store::load(&m.git).unwrap();
    assert_eq!(store.get("gamma").unwrap().parent, "beta");
    // As it was before the sync, on what beta and alpha had then.
    let mut store = store;
    let old = sh(&m.work, &["rev-parse", "gamma@{1}"]);
    sh(&m.work, &["update-ref", "refs/heads/gamma", &old]);
    store.branches.get_mut("gamma").unwrap().base = sh(&m.work, &["rev-parse", "gamma~1"]);
    store.save(&m.git, "as it was").unwrap();
    sh(&m.work, &["branch", "-q", "-D", "delta"]);
    sh(&m.origin, &["update-ref", "-d", "refs/heads/gamma"]);
    m.forge.set_state("gamma", PrState::Declined);
    let report = murdock_core::stack::clean_up(&m.git, &m.forge, &["gamma".into()]).unwrap();
    let said = says(&report);
    assert!(said.len() == 1 && said[0].contains("1 commit on it is nowhere else: "), "{said:?}");
}
