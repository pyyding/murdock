//! What a write names of the host is read again right before it, and an undo is held against what is open now.

use std::sync::Arc;

use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::{Forge, NewComment, PrState, ProviderKind, PullRequest, Reviewer};
use murdock_core::git::journal::{By, Entry, recorded};
use murdock_core::review::words::{CommentChanged, Was, rewrite_comment};
use murdock_core::stack::deed::Changed;
use murdock_core::stack::{Store, WentTo, asked, plan, rename, retarget, submit_onto, undo};

mod support;
use support::*;

/// `feat-a` with a commit more, pushed, and the entry that undoes that push.
fn sent() -> (tempfile::TempDir, std::path::PathBuf, murdock_core::git::journal::Recording, FakeForge, Entry)
{
    let (t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    forge.moves_refs(&t.path().join("origin.git"));
    sh(&work, &["checkout", "-q", "feat-a"]);
    adds(&work, "more");
    sh(&work, &["checkout", "-q", "main"]);
    let (_, record) =
        recorded(&git, By::Command, "push", |rec| submit_all(rec, &forge, &asks_nobody(rec))).unwrap();
    (t, work, git, forge, record.entry.unwrap())
}

#[test]
fn an_undo_of_a_push_in_my_own_stack_asks_nothing() {
    let (t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    let origin = t.path().join("origin.git");
    forge.moves_refs(&origin);
    let was = heads(&origin);
    sh(&work, &["checkout", "-q", "feat-a"]);
    adds(&work, "more");
    // `feat-b`, which goes into it, stays where it is.
    let push =
        |rec: &_| murdock_core::stack::push_branch_with(rec, Some(&forge), "feat-a", &Default::default());
    let (_, record) = recorded(&git, By::Command, "push", push).unwrap();
    assert_ne!(heads(&origin), was);
    let entry = record.entry.unwrap();
    assert_eq!(undo::meets(&git, Some(&forge), &entry).unwrap(), []);
    undo::undo(&git, Some(&forge), &entry, &[]).unwrap();
    assert_eq!(heads(&origin), was);
}

#[test]
fn an_undo_asks_for_whose_pull_request_the_branch_is_now() {
    let (t, _work, git, forge, entry) = sent();
    assert_eq!(undo::meets(&git, Some(&forge), &entry).unwrap(), [], "mine asks nothing");
    let there = || heads(&t.path().join("origin.git"));
    let was = there();
    forge.set_state("feat-a", PrState::Declined);
    let id = forge.open_as("rowan", "feat-a", "main");
    let e = undo::undo(&git, Some(&forge), &entry, &[]).unwrap_err().to_string();
    assert!(e.starts_with(&format!("rowan's open #{id} is from feat-a")) && e.contains("undo u"), "{e}");
    assert_eq!(there(), was);
    let met = undo::meets(&git, Some(&forge), &entry).unwrap();
    undo::undo(&git, Some(&forge), &entry, &met).unwrap();
    assert_ne!(there(), was);
}

#[test]
fn an_undo_refuses_to_take_the_base_from_under_an_open_pull_request() {
    let (t, _work, git, forge, entry) = sent();
    let origin = t.path().join("origin.git");
    // On the older commit it has nothing that goes.
    sh(&origin, &["branch", "low", "feat-a^"]);
    let id = forge.open_as("rowan", "low", "feat-a");
    assert!(undo::meets(&git, Some(&forge), &entry).is_ok());
    // Not fetched here, so it is looked at on origin.
    sh(&origin, &["branch", "-f", "low", "feat-a"]);
    puts_on(&origin, "low", "on-top");
    let was = heads(&origin);
    let e = undo::undo(&git, Some(&forge), &entry, &[]).unwrap_err().to_string();
    assert!(e.contains(&format!("point #{id} at another branch first")), "{e}");
    assert!(e.contains("has what this would take off feat-a"), "{e}");
    assert_eq!(heads(&origin), was);

    // A host that names no commit: nobody can say whether it has it.
    forge.says_no_head();
    let e = undo::undo(&git, Some(&forge), &entry, &[]).unwrap_err().to_string();
    assert!(
        e.contains("could not be told whether") && !e.contains("has what this would take off feat"),
        "{e}"
    );
    assert_eq!(heads(&origin), was);

    // A host that does not answer stops it.
    forge.refuse_next("list_open_prs", 1, "timeout");
    assert!(undo::undo(&git, Some(&forge), &entry, &[]).unwrap_err().to_string().contains("no answer"));
    assert_eq!(heads(&origin), was);
}

#[test]
fn an_undo_of_a_first_push_refuses_where_something_open_goes_into_it() {
    let (t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let origin = t.path().join("origin.git");
    forge.moves_refs(&origin);
    let push =
        |rec: &_| murdock_core::stack::push_branch_with(rec, Some(&forge), "feat-a", &Default::default());
    let (_, record) = recorded(&git, By::Command, "push", push).unwrap();
    sh(&origin, &["branch", "low", "feat-a"]);
    let id = forge.open_as("rowan", "low", "feat-a");
    let e = undo::undo(&git, Some(&forge), &record.entry.unwrap(), &[]).unwrap_err().to_string();
    assert!(e.contains(&format!("#{id} (low, by rowan) goes into feat-a, which this would delete")), "{e}");
    assert!(tips(&origin).contains_key("feat-a"));
}

type Edit = fn(&mut PullRequest);

/// `edit` of that pull request right before the `nth` time one is read alone.
fn as_it_is_read(forge: FakeForge, (id, nth): (u64, usize), edit: Edit) -> Arc<FakeForge> {
    let forge = Arc::new(forge);
    let host = Arc::downgrade(&forge);
    forge.before_next("get_pr", nth, move || host.upgrade().unwrap().edits(id, edit));
    forge
}

#[test]
fn a_push_does_not_point_back_what_was_pointed_elsewhere_as_it_went_up() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    sh(&work, &["branch", "low", "feat-a"]);
    sh(&work, &["push", "-q", "origin", "low"]);
    let id = forge.pr("feat-b").id;
    let plan = plan::push(&git, &forge, "feat-b", Some("low")).unwrap();
    let forge = as_it_is_read(forge, (id, 1), |p| p.destination_branch = "release".into());
    let went = submit_onto(&git, &*forge, ("feat-b", Some("low")), false, &plan.asks).unwrap();
    let why = went.stopped.expect("it stops").reason;
    assert!(why.contains("it goes to release now, not to feat-a"), "{why}");
    assert_eq!(forge.pr("feat-b").destination_branch, "release");
}

/// The same before the push begins, though it would end where the plan said.
#[test]
fn a_push_points_nothing_that_goes_elsewhere_than_the_plan_read() {
    let (t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    sh(&work, &["branch", "low", "feat-a"]);
    sh(&work, &["push", "-q", "origin", "low"]);
    let plan = plan::push(&git, &forge, "feat-b", Some("low")).unwrap();
    let was = heads(&t.path().join("origin.git"));
    forge.set_destination("feat-b", "release");
    let e = submit_onto(&git, &forge, ("feat-b", Some("low")), false, &plan.asks).unwrap_err();
    assert!(e.is::<plan::Moved>(), "{e:#}");
    assert_eq!(forge.pr("feat-b").destination_branch, "release");
    assert_eq!(heads(&t.path().join("origin.git")), was);
}

#[test]
fn a_target_that_is_refused_is_not_noted_here_either() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    sh(&work, &["branch", "low", "feat-a"]);
    sh(&work, &["push", "-q", "origin", "low"]);
    let pr = forge.pr("feat-b");
    let forge = as_it_is_read(forge, (pr.id, 1), |p| p.destination_branch = "release".into());
    let e = retarget(&git, &*forge, "feat-b", "low", &WentTo::of(Some(&pr))).unwrap_err();
    assert!(e.is::<Changed>(), "{e:#}");
    assert_eq!(Store::load(&git).unwrap().get("feat-b").unwrap().parent, "feat-a");
    assert_eq!(forge.pr("feat-b").destination_branch, "release");
}

#[test]
fn a_rename_opens_nothing_where_the_words_are_newer() {
    let (_t, _work, git, forge) = pushed(ProviderKind::Bitbucket);
    let id = forge.pr("feat-b").id;
    let plan = rename::plan(&git, Some(&forge), "feat-b", "feat-c").unwrap();
    // The first is of its own plan, made again.
    let forge = as_it_is_read(forge, (id, 2), |p| p.title = "Theirs".into());
    let why = rename::run(&git, Some(&*forge), &plan, true).unwrap().stopped.expect("it stops").reason;
    assert!(why.contains("No pull request was opened or closed"), "{why}");
    let open: Vec<_> = forge.all_now().into_iter().filter(|p| p.state == PrState::Open).collect();
    assert_eq!(open.len(), 2);
}

/// The first run opens the new one, and the host refuses the note on the old one. `edit` is what I do then.
fn renamed_after(edit: impl Fn(&FakeForge, u64, u64)) -> (Option<String>, FakeForge) {
    let (_t, _work, git, forge) = pushed(ProviderKind::Bitbucket);
    let old = forge.pr("feat-b").id;
    forge.refuse_next("comment", 1, "timeout");
    let run = || {
        let plan = rename::plan(&git, Some(&forge), "feat-b", "feat-c").unwrap();
        rename::run(&git, Some(&forge), &plan, true).unwrap().stopped.map(|s| s.reason)
    };
    assert!(run().is_some());
    edit(&forge, old, forge.pr("feat-c").id);
    (run(), forge)
}

#[test]
fn a_rename_that_stopped_goes_on_over_my_edit_of_the_new_pull_request() {
    let (stopped, forge) = renamed_after(|forge, _, new| {
        forge.edits(new, |p| (p.title, p.draft) = ("Better".into(), !p.draft));
    });
    assert_eq!(stopped, None);
    assert_eq!((forge.pr("feat-b").state, forge.pr("feat-c").title), (PrState::Declined, "Better".into()));
}

#[test]
fn a_rename_that_stopped_stops_again_where_the_old_pull_request_has_newer_words() {
    let (stopped, forge) = renamed_after(|forge, old, new| {
        forge.edits(new, |p| p.title = "Better".into());
        forge.edits(old, |p| p.title = "Theirs".into());
    });
    let why = stopped.expect("it stops");
    assert!(why.contains("not alike: its title. Both are open"), "{why}");
    // As it is told to be made.
    let (stopped, _) = renamed_after(|forge, old, new| {
        [old, new].iter().for_each(|id| forge.edits(*id, |p| p.title = "Theirs".into()));
    });
    assert_eq!((stopped, forge.pr("feat-b").state), (None, PrState::Open));
}

/// The yes was to a head, a target and the people it asks.
#[test]
fn ready_for_review_is_of_what_was_shown() {
    let asks = |p: &mut PullRequest| {
        p.reviewers.push(Reviewer {
            id: Some("t2".into()),
            name: "Teammate Two".into(),
            approved: false,
            changes_requested: false,
            asked_again: false,
            is_me: false,
            avatar: None,
        })
    };
    let edits: [(&str, Edit); 4] = [
        ("its commits", |p| p.source_commit = Some("f".repeat(40))),
        ("where it goes", |p| p.destination_branch = "release".into()),
        ("whom it asks", asks),
        ("whether it is a draft", |p| p.draft = false),
    ];
    for (says, edit) in edits {
        let forge = FakeForge::new(ProviderKind::GitLab);
        let id = forge.create_pr(&opens("low", "main")).unwrap().id;
        forge.edits(id, |p| (p.draft, p.source_commit) = (true, Some("a".repeat(40))));
        let shown = forge.get_pr(id).unwrap();
        forge.edits(id, edit);
        let e = asked::ready(None, &forge, &shown, &[]).unwrap_err();
        assert!(e.is::<Changed>() && e.to_string().contains(says), "{e:#}");
        // A row of the list that does not know who answered is held to the rest.
        let row = PullRequest { partial: true, ..shown };
        let ready = asked::ready(None, &forge, &row, &[]);
        assert_eq!(ready.is_ok(), says == "whom it asks", "{says}");
        assert_eq!(forge.calls("set_draft"), usize::from(ready.is_ok()), "{says}");
        forge.edits(id, |p| p.draft = true);
        // A new title is no reason to ask again.
        let shown = forge.get_pr(id).unwrap();
        forge.edits(id, |p| p.title = "Another".into());
        asked::ready(None, &forge, &shown, &[]).unwrap();
        assert!(!forge.pr("low").draft);
    }
}

#[test]
fn a_comment_is_written_over_only_where_it_says_what_was_read() {
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let id = forge.create_pr(&opens("low", "main")).unwrap().id;
    let c = murdock_core::forge::post::post(
        &forge,
        id,
        &NewComment::general("old"),
        murdock_core::forge::Before::Unread,
    )
    .unwrap()
    .id;
    let says = || forge.comments_of(id)[0].body.clone();
    rewrite_comment(&forge, id, c, Was::Read("old\r\n"), "newer").unwrap();
    let e = rewrite_comment(&forge, id, c, Was::Read("old"), "mine").unwrap_err();
    assert_eq!(e.downcast_ref::<CommentChanged>().unwrap().now, "newer");
    assert_eq!(says(), "newer");
    rewrite_comment(&forge, id, c, Was::Read("newer"), "mine").unwrap();
    assert_eq!(says(), "mine");
    // Saved again after an answer that was lost.
    rewrite_comment(&forge, id, c, Was::Read("newer"), "mine").unwrap();
    let other = forge.create_pr(&opens("high", "main")).unwrap().id;
    assert!(rewrite_comment(&forge, other, c, Was::Read("mine"), "lost").is_err());
    assert_eq!(says(), "mine");
}

/// Nobody can have read it here: it is shown, and the next save is over that.
#[test]
fn a_comment_that_was_never_read_is_shown_before_it_is_written_over() {
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let id = forge.create_pr(&opens("low", "main")).unwrap().id;
    let new = NewComment::general("from elsewhere");
    let c =
        murdock_core::forge::post::post(&forge, id, &new, murdock_core::forge::Before::Unread).unwrap().id;
    let e = rewrite_comment(&forge, id, c, Was::Unread, "mine").unwrap_err();
    assert!(e.to_string().contains("was not read here yet. It says:\nfrom elsewhere"), "{e}");
    assert_eq!(e.downcast_ref::<CommentChanged>().unwrap().now, "from elsewhere");
    assert_eq!(forge.comments_of(id)[0].body, "from elsewhere");
    // It says that already.
    rewrite_comment(&forge, id, c, Was::Unread, "from elsewhere").unwrap();
}
