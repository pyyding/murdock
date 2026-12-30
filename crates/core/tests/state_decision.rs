//! The one decision behind every row: facts in, and the state, the words on screen and the
//! operation the button runs out. No repository and no host, so every combination of pull
//! request and stack position is a line in a table rather than a repository to build.
//!
//! The three steps a change goes through — a branch, a local pull request, then the host's
//! (`docs/stacking-model.md` decision 19) — are the first three groups below.

use murdock_core::forge::{PrState, PullRequest, Reviewer};
use murdock_core::stack::offers::{self, First};
use murdock_core::stack::{Action, BranchInfo, BranchState, Facts, Op, pushed, state_of};

fn pr(state: PrState, mine: bool) -> PullRequest {
    PullRequest {
        tracker: None,
        stack: None,
        merge_commit: None,
        partial: false,
        destination_commit: None,
        joined_by: None,
        declined: None,
        as_of: Default::default(),
        id: 7,
        title: "a change".into(),
        description: String::new(),
        description_raw: None,
        state,
        author: if mine { "me".into() } else { "ada".into() },
        author_is_me: mine,
        author_avatar: None,
        source_branch: "feat".into(),
        source_commit: None,
        source_url: None,
        from_fork: false,
        destination_branch: "main".into(),
        draft: false,
        comment_count: 0,
        approvals: 0,
        reviewer_is_me: false,
        reviewers: Vec::new(),
        created_on: "2026-01-01".into(),
        updated_on: "2026-01-01".into(),
        url: None,
    }
}

fn mine_open() -> PullRequest {
    pr(PrState::Open, true)
}

fn approved() -> PullRequest {
    PullRequest { approvals: 1, ..mine_open() }
}

fn reviewer(name: &str, is_me: bool, changes_requested: bool) -> Reviewer {
    Reviewer {
        id: None,
        name: name.into(),
        approved: false,
        changes_requested,
        asked_again: false,
        is_me,
        avatar: None,
    }
}

fn asked_of_me() -> PullRequest {
    PullRequest { reviewer_is_me: true, reviewers: vec![reviewer("me", true, false)], ..theirs() }
}

fn theirs() -> PullRequest {
    pr(PrState::Open, false)
}

fn gone() -> murdock_core::stack::ParentGone {
    let base = "0".repeat(40);
    murdock_core::stack::ParentGone { parent: "under".into(), base, onto: "main".into(), landed: false }
}

fn placed(commits: usize) -> Facts {
    Facts { placed: true, commits, ..Facts::default() }
}

fn row(state: BranchState, pr: Option<PullRequest>, parent: Option<&str>) -> BranchInfo {
    row_with(Facts::default(), state, pr, parent)
}

fn row_with(facts: Facts, state: BranchState, pr: Option<PullRequest>, parent: Option<&str>) -> BranchInfo {
    BranchInfo {
        branch: "feat".into(),
        parent: parent.map(str::to_string),
        title: "feat".into(),
        subject: "a commit".into(),
        updated: "2026-01-01".into(),
        pr,
        state,
        destinations: Vec::new(),
        offer: false,
        worktree: None,
        behind: false,
        current: false,
        stacked: false,
        base: false,
        facts,
        origin_only: Vec::new(),
    }
}

fn on(branch_op: fn(String) -> Op) -> Option<Op> {
    Some(branch_op("feat".into()))
}

struct Case {
    what: &'static str,
    facts: Facts,
    pr: Option<PullRequest>,
    parent: Option<&'static str>,
    state: BranchState,
    pill: &'static str,
    button: Option<&'static str>,
    op: Option<Op>,
}

fn table() -> Vec<Case> {
    let case = |what, facts, pr, parent, state, pill, button, op| Case {
        what,
        facts,
        pr,
        parent,
        state,
        pill,
        button,
        op,
    };
    vec![
        // ---- Step one: a branch. Commits and nothing decided, so no `→` and no push.
        case(
            "three commits and no destination",
            Facts { commits: 3, ..Facts::default() },
            None,
            None,
            BranchState::Branch { commits: 3 },
            "3 commits",
            Some("Create local PR"),
            on(|branch| Op::NewPr { branch }),
        ),
        case(
            "one commit reads as one commit",
            Facts { commits: 1, ..Facts::default() },
            None,
            None,
            BranchState::Branch { commits: 1 },
            "1 commit",
            Some("Create local PR"),
            on(|branch| Op::NewPr { branch }),
        ),
        // ---- Step two: a local pull request. A destination was chosen; the host has not seen it.
        case(
            "a destination was chosen for it",
            placed(3),
            None,
            Some("main"),
            BranchState::Local { commits: 3 },
            "local · 3 commits",
            Some("Push & create PR"),
            Some(Op::Submit { branch: "feat".into(), parent: "main".into() }),
        ),
        case(
            "one commit onto its destination",
            placed(1),
            None,
            Some("main"),
            BranchState::Local { commits: 1 },
            "local · 1 commit",
            Some("Push & create PR"),
            Some(Op::Submit { branch: "feat".into(), parent: "main".into() }),
        ),
        // ---- Pushed, and the host did not say whether it has one: never as work that was not sent.
        case(
            "pushed, and the host did not answer",
            Facts { pr_not_known: true, ..placed(3) },
            None,
            Some("main"),
            BranchState::NotKnown,
            "not known · the host did not say",
            None,
            None,
        ),
        case(
            "pushed with no destination, and the host did not answer",
            Facts { pr_not_known: true, commits: 3, ..Facts::default() },
            None,
            None,
            BranchState::NotKnown,
            "not known · the host did not say",
            None,
            None,
        ),
        // ---- Step three: the host's.
        case(
            "open and waiting",
            placed(0),
            Some(mine_open()),
            Some("main"),
            BranchState::Open { approved: false, draft: false },
            "open · waiting for review",
            None,
            None,
        ),
        case(
            "the host holds it as a draft: nothing to approve or merge yet",
            placed(0),
            Some(PullRequest { draft: true, ..mine_open() }),
            Some("main"),
            BranchState::Open { approved: false, draft: true },
            "draft",
            None,
            None,
        ),
        case(
            "approved on the host, but still its draft: the flag comes first",
            placed(0),
            Some(PullRequest { draft: true, ..approved() }),
            Some("main"),
            BranchState::Open { approved: true, draft: true },
            "draft",
            None,
            None,
        ),
        case(
            "approved: the only state that offers a merge",
            placed(0),
            Some(approved()),
            Some("main"),
            BranchState::Open { approved: true, draft: false },
            "approved",
            Some("Merge"),
            Some(Op::OpenPr { pr: 7, merge: true }),
        ),
        case(
            "commits the host has not seen",
            Facts { unpushed: true, ahead: 2, ..placed(2) },
            Some(mine_open()),
            Some("main"),
            BranchState::Unpushed { ahead: 2 },
            "2 commits not pushed",
            Some("Push"),
            on(|branch| Op::Push { branch }),
        ),
        case(
            "one commit not pushed",
            Facts { unpushed: true, ahead: 1, ..placed(1) },
            Some(mine_open()),
            Some("main"),
            BranchState::Unpushed { ahead: 1 },
            "1 commit not pushed",
            Some("Push"),
            on(|branch| Op::Push { branch }),
        ),
        case(
            "approved, with commits it has not reviewed: push before merging",
            Facts { unpushed: true, ahead: 2, ..placed(2) },
            Some(approved()),
            Some("main"),
            BranchState::Unpushed { ahead: 2 },
            "2 commits not pushed",
            Some("Push"),
            on(|branch| Op::Push { branch }),
        ),
        case(
            "merged: nothing left to do to it",
            placed(0),
            Some(pr(PrState::Merged, true)),
            Some("main"),
            BranchState::Merged,
            "merged",
            None,
            None,
        ),
        // ---- What the stack and the worktree can say instead, whichever step it is on.
        case(
            "the parent moved under it",
            Facts { needs_update: true, ..placed(3) },
            Some(approved()),
            Some("main"),
            BranchState::NeedsUpdate,
            "needs restack",
            Some("Restack"),
            on(|branch| Op::Restack { branch }),
        ),
        case(
            "my pull request straight on trunk, and trunk moved on",
            Facts { outdated: true, behind: true, ..placed(3) },
            Some(mine_open()),
            Some("main"),
            BranchState::Outdated { onto: "main".into(), ahead: 0, draft: false, new: None },
            "main has new commits",
            Some("Preview rebase"),
            on(|branch| Op::Sync { branch }),
        ),
        case(
            "a draft of mine that trunk moved on from: still a draft, and it can be synced",
            Facts { outdated: true, behind: true, ..placed(3) },
            Some(PullRequest { draft: true, ..mine_open() }),
            Some("main"),
            BranchState::Outdated { onto: "main".into(), ahead: 0, draft: true, new: None },
            "draft · main has new commits",
            Some("Preview rebase"),
            on(|branch| Op::Sync { branch }),
        ),
        case(
            "a draft somebody approved falls behind too: it has no Merge to keep",
            Facts { outdated: true, behind: true, ..placed(3) },
            Some(PullRequest { draft: true, ..approved() }),
            Some("main"),
            BranchState::Outdated { onto: "main".into(), ahead: 0, draft: true, new: None },
            "draft · main has new commits",
            Some("Preview rebase"),
            on(|branch| Op::Sync { branch }),
        ),
        case(
            "the same with a commit not pushed",
            Facts { outdated: true, behind: true, unpushed: true, ahead: 1, ..placed(3) },
            Some(PullRequest { draft: true, ..mine_open() }),
            Some("main"),
            BranchState::Outdated { onto: "main".into(), ahead: 1, draft: true, new: None },
            "draft · 1 commit not pushed · main has new commits",
            Some("Push"),
            on(|branch| Op::Push { branch }),
        ),
        case(
            "outdated, with commits of its own not pushed: Push sends them and no more, and Sync stands beside it",
            Facts { outdated: true, behind: true, unpushed: true, ahead: 2, ..placed(3) },
            Some(approved()),
            Some("main"),
            BranchState::Outdated { onto: "main".into(), ahead: 2, draft: false, new: None },
            "2 commits not pushed · main has new commits",
            Some("Push"),
            on(|branch| Op::Push { branch }),
        ),
        case(
            "an approved one keeps Merge: outdated is not broken",
            Facts { outdated: true, behind: true, ..placed(3) },
            Some(approved()),
            Some("main"),
            BranchState::Open { approved: true, draft: false },
            "approved",
            Some("Merge"),
            Some(Op::OpenPr { pr: 7, merge: true }),
        ),
        case(
            "a rebase is stopped in the worktree",
            Facts { in_conflict: true, ..placed(3) },
            Some(approved()),
            Some("main"),
            BranchState::Conflict,
            "rebase in progress",
            Some("Resolve"),
            on(|branch| Op::Resolve { branch }),
        ),
        case(
            "someone else pushed to our branch",
            Facts { remote_changed: true, ..placed(3) },
            Some(mine_open()),
            Some("main"),
            BranchState::RemoteChanged,
            "changed on origin",
            Some("Pull"),
            on(|branch| Op::Pull { branch }),
        ),
        case(
            "origin has commits on top of all of mine, whoever pushed them",
            Facts { behind_origin: 2, remote_changed: true, ..placed(3) },
            Some(mine_open()),
            Some("main"),
            BranchState::Behind { by: 2 },
            "2 commits behind origin",
            Some("Pull"),
            on(|branch| Op::Pull { branch }),
        ),
        case(
            "behind origin with its parent moved: pulled first, as a restack would stop",
            Facts { behind_origin: 1, needs_update: true, behind: true, ..placed(3) },
            Some(approved()),
            Some("main"),
            BranchState::Behind { by: 1 },
            "1 commit behind origin",
            Some("Pull"),
            on(|branch| Op::Pull { branch }),
        ),
        case(
            "rebased by hand off the base we tracked it at",
            Facts { diverged: true, ..placed(3) },
            None,
            Some("main"),
            BranchState::Diverged,
            "diverged",
            Some("Re-track"),
            Some(Op::Retrack { branch: "feat".into(), parent: "main".into() }),
        ),
        case(
            "what it sat on is gone: put where that went, whatever else the record says of it",
            Facts { parent_gone: Some(gone()), diverged: true, needs_update: true, ..placed(3) },
            None,
            Some("under"),
            BranchState::ParentGone { parent: "under".into(), onto: "main".into() },
            "under is gone",
            Some("Put on another branch"),
            Some(Op::PutOn { branch: "feat".into(), onto: "main".into() }),
        ),
        case(
            "what it sat on is gone, and its pull request is open",
            Facts { parent_gone: Some(gone()), ..placed(3) },
            Some(mine_open()),
            Some("under"),
            BranchState::ParentGone { parent: "under".into(), onto: "main".into() },
            "under is gone",
            Some("Put on another branch"),
            Some(Op::PutOn { branch: "feat".into(), onto: "main".into() }),
        ),
        case(
            "commits to push to its open pull request, and what it sat on is gone: a push would be refused",
            Facts {
                parent_gone: Some(gone()),
                unpushed: true,
                ahead: 1,
                fast_forward_pr: true,
                outdated: true,
                ..placed(3)
            },
            Some(mine_open()),
            Some("under"),
            BranchState::ParentGone { parent: "under".into(), onto: "main".into() },
            "under is gone",
            Some("Put on another branch"),
            Some(Op::PutOn { branch: "feat".into(), onto: "main".into() }),
        ),
        case(
            "somebody deleted it on origin with its pull request open, and what it sits on moved: a restack would be refused",
            Facts { gone: true, needs_update: true, ..placed(3) },
            Some(mine_open()),
            Some("under"),
            BranchState::Unpushed { ahead: 3 },
            "3 commits not pushed",
            Some("Push"),
            Some(Op::Push { branch: "feat".into() }),
        ),
        case(
            "behind origin with its parent gone: pulled first, as a push would be refused",
            Facts { parent_gone: Some(gone()), behind_origin: 1, ..placed(3) },
            None,
            Some("under"),
            BranchState::Behind { by: 1 },
            "1 commit behind origin",
            Some("Pull"),
            on(|branch| Op::Pull { branch }),
        ),
        case(
            "merged, and what it sat on is gone: merged is all there is to say",
            Facts { parent_gone: Some(gone()), ..placed(0) },
            Some(pr(PrState::Merged, true)),
            Some("under"),
            BranchState::Merged,
            "merged",
            None,
            None,
        ),
        case(
            "diverged with no destination: what it needs is the one that would choose it",
            Facts { diverged: true, commits: 3, ..Facts::default() },
            None,
            None,
            BranchState::Diverged,
            "diverged",
            Some("Re-track"),
            on(|branch| Op::NewPr { branch }),
        ),
        case(
            "no pull request, but the parent already has every change",
            Facts { merged_by_git: true, ..placed(3) },
            None,
            Some("main"),
            BranchState::Merged,
            "merged",
            None,
            None,
        ),
        // ---- Dead pull requests.
        case(
            "the host closed it without merging",
            placed(0),
            Some(pr(PrState::Declined, true)),
            Some("main"),
            BranchState::Declined,
            "declined",
            Some("Delete branch"),
            on(|branch| Op::Delete { branch }),
        ),
        case(
            "superseded reads as declined: the branch is local history either way",
            placed(0),
            Some(pr(PrState::Superseded, true)),
            Some("main"),
            BranchState::Declined,
            "declined",
            Some("Delete branch"),
            on(|branch| Op::Delete { branch }),
        ),
        case(
            "a state the host did not explain: read as a local pull request, so Push would \
             open a second one",
            placed(3),
            Some(pr(PrState::Unknown, true)),
            Some("main"),
            BranchState::Local { commits: 3 },
            "local · 3 commits",
            Some("Push & create PR"),
            Some(Op::Submit { branch: "feat".into(), parent: "main".into() }),
        ),
        case(
            "it conflicts straight with trunk: the restack is what resolves it",
            Facts { conflicts: true, ..placed(0) },
            Some(mine_open()),
            Some("main"),
            BranchState::Unmergeable { onto: "main".into() },
            "conflicts with main",
            Some("Restack"),
            on(|branch| Op::Restack { branch }),
        ),
        // ---- Someone else's.
        case(
            "their open pull request",
            placed(0),
            Some(theirs()),
            Some("main"),
            BranchState::Theirs { author: "ada".into(), review_requested: false, draft: false },
            "open",
            Some("Review"),
            Some(Op::OpenPr { pr: 7, merge: false }),
        ),
        case(
            "their pull request, waiting on us",
            placed(0),
            Some(asked_of_me()),
            Some("main"),
            BranchState::Theirs { author: "ada".into(), review_requested: true, draft: false },
            "review requested",
            Some("Review"),
            Some(Op::OpenPr { pr: 7, merge: false }),
        ),
        case(
            "their draft: the host's flag is theirs to lift, and it reads as one here too",
            placed(0),
            Some(PullRequest { draft: true, ..theirs() }),
            Some("main"),
            BranchState::Theirs { author: "ada".into(), review_requested: false, draft: true },
            "draft",
            Some("Review"),
            Some(Op::OpenPr { pr: 7, merge: false }),
        ),
        case(
            "their pull request is theirs however our copy of the branch stands",
            Facts { needs_update: true, diverged: true, remote_changed: true, ..placed(3) },
            Some(theirs()),
            Some("main"),
            BranchState::Theirs { author: "ada".into(), review_requested: false, draft: false },
            "open",
            Some("Review"),
            Some(Op::OpenPr { pr: 7, merge: false }),
        ),
        case(
            "their declined pull request offers to delete our copy of the branch",
            placed(0),
            Some(pr(PrState::Declined, false)),
            Some("main"),
            BranchState::Declined,
            "declined",
            Some("Delete branch"),
            on(|branch| Op::Delete { branch }),
        ),
        case(
            "their merged pull request",
            placed(0),
            Some(pr(PrState::Merged, false)),
            Some("main"),
            BranchState::Merged,
            "merged",
            None,
            None,
        ),
    ]
}

#[test]
fn every_pull_request_and_stack_position_has_one_pill_one_button_and_one_operation() {
    for Case { what, facts, pr, parent, state, pill, button, op } in table() {
        let got = state_of(&facts, pr.as_ref());
        assert_eq!(got, state, "state for {what}");
        assert_eq!(got.pill(), pill, "pill for {what}");
        assert_eq!(got.action().map(Action::label), button, "button for {what}");
        assert_eq!(row(got, pr, parent).op(), op, "the button runs the wrong thing for {what}");
    }
}

#[test]
fn a_button_that_needs_what_the_row_does_not_carry_does_nothing() {
    // The state says Merge, but the row was built without the PR: there is nothing to open,
    // and pressing has to do nothing rather than guess an id.
    assert_eq!(row(BranchState::Open { approved: true, draft: false }, None, Some("main")).op(), None);

    let theirs = BranchState::Theirs { author: "ada".into(), review_requested: true, draft: false };
    assert_eq!(row(theirs, None, Some("main")).op(), None);

    // Push opens the pull request onto a destination, so it needs one named.
    assert_eq!(row(BranchState::Local { commits: 2 }, None, None).state.action(), Some(Action::Submit));
    assert_eq!(row(BranchState::Local { commits: 2 }, None, None).op(), None);
}

#[test]
fn a_local_pull_request_is_never_decided_without_a_destination() {
    // Which is why the row above cannot come out of `state_of`: `Local` needs `placed`, and a
    // branch that is `placed` is one the caller found a parent for.
    for facts in spread() {
        let state = state_of(&Facts { placed: false, ..facts.clone() }, None);
        assert!(!matches!(state, BranchState::Local { .. }), "{facts:?} made a Local with no destination");
    }
}

#[test]
fn trunks_own_unpushed_commits_push_plainly_and_never_as_a_pull_request() {
    // `TrunkAhead` is the one state `state_of` never returns: `trunk_ahead` builds it. It says
    // the same words as `Unpushed` and so carries the same button — but its own operation,
    // since `Op::Push` would read an untracked branch with no pull request as one to open,
    // from trunk onto trunk (`docs/stacking-model.md` decision 18).
    assert_eq!(BranchState::TrunkAhead { ahead: 1 }.pill(), "1 commit not pushed");
    assert_eq!(BranchState::TrunkAhead { ahead: 4 }.pill(), "4 commits not pushed");
    assert_eq!(BranchState::TrunkAhead { ahead: 4 }.action(), Some(Action::Push));
    assert!(BranchState::TrunkAhead { ahead: 4 }.mine());
}

/// Where there is no origin nothing asks for a push, whatever the state says of its commits.
#[test]
fn nothing_is_pushed_where_there_is_no_origin() {
    for facts in spread() {
        for (kind, pr) in kinds() {
            let mut info = row(state_of(&facts, pr.as_ref()), pr, Some("main"));
            info.facts = Facts { no_origin: true, ..facts.clone() };
            assert!(!matches!(info.action(), Some(Action::Push | Action::Submit)), "{kind} with {facts:?}");
        }
    }
    let mut trunk = row(BranchState::TrunkAhead { ahead: 2 }, None, None);
    assert_eq!((trunk.action(), trunk.says()), (Some(Action::Push), "2 commits not pushed".to_string()));
    trunk.facts.no_origin = true;
    assert_eq!((trunk.action(), trunk.says()), (None, "2 commits, no origin".to_string()));
    assert_eq!(murdock_core::stack::word_in(&[trunk], 0), murdock_core::stack::Word::Local);
}

#[test]
fn a_rewritten_branch_says_so_also_after_changes_were_requested() {
    let mut mine = row(BranchState::Unpushed { ahead: 2 }, Some(mine_open()), Some("main"));
    mine.facts.rewrites = true;
    assert_eq!(mine.says(), "rewritten, not pushed");
    mine.facts.new = vec!["b".into()];
    mine.pr.as_mut().unwrap().reviewers = vec![reviewer("Carla", false, true)];
    assert_eq!(mine.says(), "rewritten and 1 new commit, not pushed · changes requested");
}

/// The law: what was committed or rewritten here goes up first, by a push that does nothing else, whether or not its
/// parent moved. The sync stands beside it where the parent did. Neither comes before what somebody else pushed, nor
/// before the restack of a stack. A draft that is out of date is marked ready first, and has both.
#[test]
fn a_push_of_what_is_here_comes_first_and_a_sync_beside_it() {
    let around = offers::Around { git: true, local_only: false, ..Default::default() };
    let (mut beside, mut drafts, mut clash, mut held) = (0, 0, 0, 0);
    for facts in spread() {
        // Never of one branch: it is on trunk or on a branch of the stack, and one that is rewritten is not behind.
        let made_up = facts.outdated && facts.needs_update || facts.conflicts && !facts.outdated;
        if made_up || facts.behind_origin > 0 {
            continue;
        }
        for (rewrites, pr) in [false, true].into_iter().flat_map(|r| {
            [mine_open(), approved(), PullRequest { draft: true, ..mine_open() }].map(|pr| (r, pr))
        }) {
            let (unpushed, ahead, fast_forward_pr) = (true, 2, !rewrites);
            let facts = Facts { unpushed, ahead, fast_forward_pr, rewrites, ..facts.clone() };
            let info = row_with(facts.clone(), state_of(&facts, Some(&pr)), Some(pr.clone()), Some("main"));
            let first = offers::first(&[&info], &info, false, false);
            let offered = offers::offers(&[&info], &info, &around);
            let sync = offered.iter().any(|o| matches!(o, offers::Offer::Sync { .. }));
            let push = Some(First::Own(Op::Push { branch: "feat".into() }));
            if facts.in_conflict || facts.merged_by_git || facts.diverged || facts.remote_changed {
                assert!(first != push && !sync, "{facts:?}");
                if info.state == BranchState::RemoteChanged {
                    held += 1;
                    assert_eq!(first, Some(First::Own(Op::Pull { branch: "feat".into() })));
                    assert!(offered.contains(&offers::Offer::PushOver));
                }
                continue;
            }
            if rewrites && facts.needs_update {
                assert_eq!(first, Some(First::Own(Op::Restack { branch: "feat".into() })), "{facts:?}");
                assert!(!sync);
                continue;
            }
            assert_eq!(info.op(), Some(Op::Push { branch: "feat".into() }), "{facts:?}");
            let label = if rewrites { "Force push 2 commits" } else { "Push 2 commits" };
            assert_eq!(info.action_label(murdock_core::config::SyncHow::Rebase).as_deref(), Some(label));
            let late_draft = pr.draft && facts.outdated && !facts.conflicts;
            assert_eq!(first, if late_draft { Some(First::Ready) } else { push }, "{facts:?}");
            let what = if rewrites { "rewritten, not pushed" } else { "2 commits not pushed" };
            let moved = match (facts.outdated, facts.conflicts) {
                (true, true) => " · conflicts with main",
                (true, false) => " · main has new commits",
                _ => "",
            };
            assert_eq!(info.says(), format!("{}{what}{moved}", if late_draft { "draft · " } else { "" }));
            assert_eq!(sync, facts.outdated, "{facts:?}");
            beside += usize::from(sync);
            drafts += usize::from(late_draft);
            clash += usize::from(facts.conflicts);
        }
    }
    assert!([beside, drafts, clash, held].iter().all(|n| *n > 0), "{beside} {drafts} {clash} {held}");
}

/// What it goes to merged, and moved as it did: it moves on to where that went, and nothing syncs it with what merged.
#[test]
fn a_branch_whose_parent_merged_moves_on_before_it_is_pushed() {
    let mut low = row(BranchState::Merged, Some(pr(PrState::Merged, true)), Some("main"));
    low.branch = "low".into();
    for (rewrites, conflicts) in [(false, false), (true, false), (true, true)] {
        let mine = PullRequest { destination_branch: "low".into(), ..mine_open() };
        let (outdated, behind, unpushed) = (true, true, true);
        let facts = Facts { outdated, behind, unpushed, rewrites, conflicts, ahead: 1, ..placed(1) };
        let mut info = row_with(facts.clone(), state_of(&facts, Some(&mine)), Some(mine), Some("low"));
        info.facts.local = true;
        let first = offers::first(&[&low, &info], &info, false, false);
        assert_eq!(first, Some(First::After { parent: "low".into() }), "{:?}", info.state);
        let around = offers::Around { git: true, ..Default::default() };
        let offered = offers::offers(&[&low, &info], &info, &around);
        assert!(!offered.iter().any(|o| matches!(o, offers::Offer::Sync { .. })), "{offered:?}");
        assert_eq!(
            murdock_core::stack::newer::newer(&[&low, &info], &info),
            None,
            "what merged gets no line"
        );
    }
}

/// A rebase begun here refuses a sync, and no push.
#[test]
fn a_rebase_begun_here_leaves_the_push_and_takes_the_sync() {
    let (outdated, unpushed, rewrites, rebase_here) = (true, true, true, true);
    let facts = Facts { outdated, unpushed, rewrites, rebase_here, ahead: 1, ..placed(1) };
    let info = row_with(facts.clone(), state_of(&facts, Some(&mine_open())), Some(mine_open()), Some("main"));
    let newer = murdock_core::stack::newer::newer(&[&info], &info).expect("it is still said");
    assert_eq!((info.action(), newer.offers), (Some(Action::Push), false));
}

/// A declined one's page is its pull request's, for as long as its row says declined.
#[test]
fn a_page_is_of_the_pull_request_its_row_stands_for() {
    let page = |state: PrState, says: BranchState| {
        row(says, Some(pr(state, true)), Some("main")).page_pr().is_some()
    };
    assert!(
        page(PrState::Declined, BranchState::Declined) && page(PrState::Superseded, BranchState::Declined)
    );
    assert!(!page(PrState::Declined, BranchState::Local { commits: 1 }), "it goes on without it");
    assert!(page(PrState::Merged, BranchState::Merged));
    assert!(!page(PrState::Unknown, BranchState::Branch { commits: 1 }));
}

/// The law: a draft, approved or not, falls behind as one ready and not approved would, and says both. Whatever else holds, it
/// is never one to merge, and out of date or not, what its page puts first is that it is marked ready.
#[test]
fn a_draft_falls_behind_as_any_other_and_is_never_one_to_merge() {
    let mut late = 0;
    let unsent = |f: Facts| [f.clone(), Facts { unpushed: true, ahead: 2, fast_forward_pr: true, ..f }];
    for facts in spread().into_iter().flat_map(unsent) {
        for ready in [mine_open(), approved()] {
            let draft = PullRequest { draft: true, ..ready.clone() };
            // An approved one that is ready keeps Merge instead of saying that it is outdated. A draft has none to keep.
            let [as_draft, as_ready] = [&draft, &mine_open()].map(|p| state_of(&facts, Some(p)));
            if let BranchState::Outdated { onto, ahead, draft: said, new } = &as_draft {
                assert!(said, "{facts:?} hides that it is a draft");
                let same =
                    BranchState::Outdated { onto: onto.clone(), ahead: *ahead, draft: false, new: *new };
                assert_eq!(as_ready, same, "{facts:?}");
            } else {
                assert!(
                    !matches!(as_ready, BranchState::Outdated { .. }),
                    "{facts:?} hides that it is outdated"
                );
            }
            for rebase_here in [false, true] {
                let facts = Facts { rebase_here, ..facts.clone() };
                let info = row_with(facts.clone(), as_draft.clone(), Some(draft.clone()), Some("main"));
                assert_ne!(info.action(), Some(Action::Merge), "{facts:?}");
                let first = offers::first(&[&info], &info, false, false);
                assert_ne!(first, Some(First::Merge), "{facts:?}");
                if matches!(info.state, BranchState::Outdated { .. } | BranchState::Open { .. }) {
                    late += usize::from(matches!(info.state, BranchState::Outdated { .. }));
                    assert_eq!(first, Some(First::Ready), "{facts:?}");
                    assert!(info.says().starts_with("draft"), "{}", info.says());
                }
            }
        }
    }
    assert!(late > 0, "none was out of date");
}

fn spread() -> Vec<Facts> {
    (0..2048u16)
        .map(|bits| Facts {
            needs_update: bits & 1 != 0,
            behind: bits & 2 != 0,
            in_conflict: bits & 4 != 0,
            diverged: bits & 8 != 0,
            remote_changed: bits & 16 != 0,
            merged_by_git: bits & 32 != 0,
            placed: bits & 64 != 0,
            conflicts: bits & 128 != 0,
            outdated: bits & 256 != 0,
            behind_origin: usize::from(bits & 512 != 0),
            pr_not_known: bits & 1024 != 0,
            tracked: true,
            commits: 2,
            local: true,
            ..Facts::default()
        })
        .collect()
}

fn kinds() -> Vec<(&'static str, Option<PullRequest>)> {
    vec![
        ("no pull request", None),
        ("mine, open", Some(mine_open())),
        ("mine, approved", Some(approved())),
        ("mine, the host's draft", Some(PullRequest { draft: true, ..mine_open() })),
        ("mine, merged", Some(pr(PrState::Merged, true))),
        ("mine, declined", Some(pr(PrState::Declined, true))),
        ("mine, superseded", Some(pr(PrState::Superseded, true))),
        ("mine, a state the host did not explain", Some(pr(PrState::Unknown, true))),
        ("theirs, open", Some(theirs())),
        ("theirs, merged", Some(pr(PrState::Merged, false))),
        ("theirs, declined", Some(pr(PrState::Declined, false))),
    ]
}

#[test]
fn a_stopped_rebase_outranks_everything_and_a_merge_outranks_every_local_complaint() {
    for (kind, pr) in kinds() {
        for facts in spread() {
            let state = state_of(&facts, pr.as_ref());
            let merged = pr.as_ref().is_some_and(|p| p.state == PrState::Merged) || facts.merged_by_git;
            if facts.in_conflict {
                assert_eq!(state, BranchState::Conflict, "{kind} with {facts:?}");
            } else if merged {
                assert_eq!(state, BranchState::Merged, "{kind} with {facts:?}");
            } else if pr.as_ref().is_some_and(|p| p.state == PrState::Open && !p.author_is_me) {
                assert!(matches!(state, BranchState::Theirs { .. }), "{kind} with {facts:?}");
            }
        }
    }
}

#[test]
fn no_combination_of_facts_leaves_a_branch_without_words_for_it() {
    for (kind, pr) in kinds() {
        for facts in spread() {
            let state = state_of(&facts, pr.as_ref());
            assert!(!state.pill().is_empty(), "{kind} with {facts:?} has no pill");
            let row = row(state.clone(), pr.clone(), Some("main"));
            assert!(row.says().contains(&state.pill()), "{kind}: {}", row.says());
            assert_eq!(
                row.action().is_some(),
                row.op().is_some(),
                "{kind} with {facts:?}: {state:?} has a button and no operation, or the reverse"
            );
        }
    }
}

#[test]
fn only_someone_elses_and_what_is_not_known_are_not_mine() {
    for (kind, pr) in kinds() {
        for facts in spread() {
            let state = state_of(&facts, pr.as_ref());
            let theirs = matches!(state, BranchState::Theirs { .. } | BranchState::NotKnown);
            assert_eq!(state.mine(), !theirs, "{kind} with {facts:?}");
        }
    }
}

/// Where the host did not say whether there is a pull request, nothing says there is none, or offers to open one.
#[test]
fn a_push_nobody_can_answer_for_is_never_a_local_pull_request() {
    for facts in spread().into_iter().filter(|f| f.pr_not_known) {
        let state = state_of(&facts, None);
        let unsent = matches!(state, BranchState::Local { .. } | BranchState::Branch { .. });
        assert!(!unsent, "{facts:?} reads as never sent");
        let offered = state.action();
        assert!(!matches!(offered, Some(Action::Submit | Action::NewPr)), "{facts:?} offers {offered:?}");
    }
}

#[test]
fn a_pushed_local_pull_request_reads_as_open_with_nothing_left_to_push() {
    let mut info = row_with(placed(3), BranchState::Local { commits: 3 }, None, Some("main"));
    assert_eq!(info.state.action(), Some(Action::Submit), "a local pull request is waiting to go up");

    pushed(&mut info, &mine_open());

    assert_eq!(info.state, BranchState::Open { approved: false, draft: false });
    assert_eq!(info.state.pill(), "open · waiting for review");
    assert_eq!(info.state.action(), None, "nothing left to push");
    assert_eq!(info.pr.as_ref().map(|p| p.id), Some(7));
    assert_eq!(info.parent.as_deref(), Some("main"), "the destination the host settled on");
}

#[test]
fn a_push_does_not_answer_for_the_parent_that_moved() {
    let facts = Facts { needs_update: true, ..placed(1) };
    let mut info = row_with(facts, BranchState::NeedsUpdate, None, Some("main"));
    pushed(&mut info, &mine_open());
    assert_eq!(info.state, BranchState::NeedsUpdate);
    assert_eq!(info.state.action(), Some(Action::Update));
}

/// A teammate's pull request that is approved says so, as one of mine does, and not that it is open.
#[test]
fn an_approval_is_said_of_a_teammates_pull_request_as_of_mine() {
    let says = |approvals: u64, draft: bool, review_requested: bool| {
        let pr = PullRequest { approvals, draft, ..theirs() };
        let state = BranchState::Theirs { author: "ann".into(), review_requested, draft };
        row_with(placed(1), state, Some(pr), Some("main")).says()
    };
    assert_eq!(says(1, false, false), "approved");
    assert_eq!(says(0, false, false), "open");
    assert_eq!(says(1, true, false), "draft");
    assert_eq!(says(1, false, true), "review requested", "mine is still asked for");
}

/// Sent back to its author, a pull request is not waiting for review, wherever its state is said.
#[test]
fn an_objection_is_said_in_place_of_waiting_and_beside_anything_else() {
    let mut pr = mine_open();
    pr.reviewers = vec![reviewer("Jonas", false, true)];
    let says = |state: BranchState| row_with(placed(1), state, Some(pr.clone()), Some("main")).says();
    assert_eq!(says(BranchState::Open { approved: false, draft: false }), "changes requested");
    assert_eq!(says(BranchState::Open { approved: true, draft: false }), "changes requested");
    assert_eq!(says(BranchState::NeedsUpdate), "needs restack · changes requested");
    assert_eq!(says(BranchState::Merged), "merged");
}

/// Its parent merged and was deleted: one way on, not a restack beside it.
#[test]
fn one_whose_merged_parent_is_gone_is_put_on_another() {
    use murdock_core::stack::{of_pull_request, offers};
    let low = PullRequest { id: 1, source_branch: "under".into(), ..pr(PrState::Merged, true) };
    let open = PullRequest { destination_branch: "under".into(), ..mine_open() };
    let mut info = of_pull_request(&open, "elsewhere");
    info.facts = Facts { parent_gone: Some(gone()), local: true, ..placed(3) };
    info.state = state_of(&info.facts, info.pr.as_ref());
    let first = offers::first(&[&of_pull_request(&low, "elsewhere"), &info], &info, false, false);
    let puts = Op::PutOn { branch: info.branch.clone(), onto: "main".into() };
    assert_eq!(first, Some(offers::First::Own(puts)));
}
