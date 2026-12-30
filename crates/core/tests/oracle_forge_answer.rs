//! Law: a host's answer about a merge that stands (`rules::Answer::stands`) is what the host says of
//! that pull request now, whatever was written since it was asked, and however: made, refused, or made
//! with its answer lost, also while the question was on its way. One asked when nothing else goes on
//! stands, so a page that asks again is not left checking.
//!
//! Source: `docs/merge-rules.md`, "An answer a write made old", 2026-12-18.
//! Domain: two open pull requests; every write the cache passes on that can change the answer, each
//! made, refused and lost; a push and a build that ends, as the app tells the cache of them; a write
//! that finishes between the two reads an answer is made of, and one before its first; a teammate who
//! makes it a draft or takes it out, heard of by the next read. Held apart: what a teammate did that
//! nobody here has read yet; a host that answers late (`detail/read.rs`, `a_host_that_has_not_…`).
//! Reference: the fake host asked itself, past the cache.
//! Production path: `Answer::ask` and `stands` over `forge::cache::Cached`, which the page, its Merge
//! button and the merge card show their rules by (`Main::rules_stand`).
//! Prove it rejects: `an_answer_nobody_marks_old_would_fail`.

mod oracle;

use std::sync::Arc;

use murdock_core::forge::cache::Cached;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::rules::{Answer, MergeRules};
use murdock_core::forge::{
    Build, BuildState, CommentOn, Forge, InlineAnchor, MergeRequest, Posting, ProviderKind, PullRequest,
};
use proptest::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Write {
    Draft(bool),
    Approve,
    Unapprove,
    RequestChanges,
    UnrequestChanges,
    Thread,
    Resolve(bool),
    Reviewers,
    Retarget,
    Merge,
    Decline,
    /// Its build turned out so, and the app drops what it kept of the builds.
    BuildEnds(bool),
    /// New commits, which no build ran on yet, and the app tells the cache it pushed.
    Push,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ends {
    Made,
    Refused,
    Lost,
}

#[derive(Debug, Clone, Copy)]
enum Step {
    Ask(u64),
    /// A question with a write made while it is on its way: after the pull request, or before it.
    AskWhile(u64, Write, bool),
    Write(u64, Write, Ends),
    Theirs(u64, bool),
}

fn writes() -> impl Strategy<Value = Write> {
    use Write::*;
    prop_oneof![
        4 => any::<bool>().prop_map(Draft),
        3 => Just(Approve),
        2 => Just(Unapprove),
        1 => Just(RequestChanges),
        1 => Just(UnrequestChanges),
        2 => Just(Thread),
        3 => any::<bool>().prop_map(Resolve),
        1 => Just(Reviewers),
        1 => Just(Retarget),
        1 => Just(Merge),
        1 => Just(Decline),
        3 => any::<bool>().prop_map(BuildEnds),
        2 => Just(Push),
    ]
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let ends = prop_oneof![4 => Just(Ends::Made), 1 => Just(Ends::Refused), 1 => Just(Ends::Lost)];
    let step = prop_oneof![
        3 => (1..=2u64).prop_map(Step::Ask),
        1 => (1..=2u64, writes(), any::<bool>()).prop_map(|(id, w, late)| Step::AskWhile(id, w, late)),
        5 => (1..=2u64, writes(), ends).prop_map(|(id, w, e)| Step::Write(id, w, e)),
        1 => (1..=2u64, any::<bool>()).prop_map(|(id, d)| Step::Theirs(id, d)),
    ];
    proptest::collection::vec(step, 1..14)
}

fn call_of(w: Write) -> Option<&'static str> {
    Some(match w {
        Write::Draft(_) => "set_draft",
        Write::Approve => "approve",
        Write::Unapprove => "unapprove",
        Write::RequestChanges => "request_changes",
        Write::UnrequestChanges => "unrequest_changes",
        Write::Thread => "comment",
        Write::Resolve(_) => "resolve_comment",
        Write::Reviewers => "set_reviewers",
        Write::Retarget => "update_pr_destination",
        Write::Merge => "merge",
        Write::Decline => "decline",
        Write::BuildEnds(_) | Write::Push => return None,
    })
}

/// One write. Whether the host took it is not looked at: the law holds either way.
fn write(fake: &FakeForge, forge: &dyn Forge, id: u64, w: Write) {
    let said = match w {
        Write::Draft(d) => forge.set_draft(id, d).map(drop),
        Write::Approve => forge.approve(id, "abc"),
        Write::Unapprove => forge.unapprove(id),
        Write::RequestChanges => forge.request_changes(id, "abc"),
        Write::UnrequestChanges => forge.unrequest_changes(id),
        Write::Thread => {
            let head = fake.get_pr(id).unwrap().source_commit.unwrap_or_default();
            let on = CommentOn::Line { anchor: InlineAnchor::line("a.rs", Some(1), None), head: head.into() };
            forge.comment(Posting::for_a_test(), id, "why?", &on).map(drop)
        }
        Write::Resolve(yes) => {
            match fake.comments_of(id).iter().find(|c| c.inline.is_some() && c.resolved != yes) {
                Some(c) => forge.resolve_comment(id, c.id, yes),
                None => Ok(()),
            }
        }
        Write::Reviewers => forge.set_reviewers(id, &[]).map(drop),
        Write::Retarget => forge.update_pr_destination(id, "develop").map(drop),
        Write::Merge => forge.merge(id, &MergeRequest::default()).map(drop),
        Write::Decline => forge.decline(id, None).map(drop),
        Write::BuildEnds(passed) => {
            let state = if passed { BuildState::Passed } else { BuildState::Failed };
            fake.set_builds(id, vec![build(state)]);
            forge.forget_builds(id);
            Ok(())
        }
        Write::Push => {
            fake.set_source_commit(if id == 1 { "feat" } else { "other" }, "c0ffee");
            fake.set_builds(id, Vec::new());
            forge.pushed(id);
            Ok(())
        }
    };
    drop(said);
}

fn build(state: BuildState) -> Build {
    Build::new("ci", state)
}

/// The host asked itself.
fn now(fake: &FakeForge, id: u64) -> Option<MergeRules> {
    fake.merge_rules(&fake.get_pr(id).unwrap()).unwrap()
}

fn two_open() -> Arc<FakeForge> {
    let fake = FakeForge::new(ProviderKind::Bitbucket);
    fake.require("approvals=1;builds;threads");
    for branch in ["feat", "other"] {
        let id = fake.open_as("bob", branch, "main");
        fake.set_builds(id, vec![build(BuildState::Running)]);
    }
    Arc::new(fake)
}

/// What a page holds of one pull request: the last answer, and the pull request as last read.
type Held = Option<(Answer, PullRequest)>;

fn keeps_the_law(fake: &Arc<FakeForge>, forge: &Arc<dyn Forge>, steps: &[Step]) -> Result<(), TestCaseError> {
    let mut held: [Held; 2] = [None, None];
    for step in steps {
        match *step {
            Step::Ask(id) => {
                // As the window does where the pull request moved elsewhere.
                if held[id as usize - 1].as_ref().is_none_or(|(a, pr)| !a.stands(forge.as_ref(), pr)) {
                    forge.invalidate_pr(id);
                }
                let (pr, answer) = Answer::ask(forge.as_ref(), id);
                let pr = pr.expect("read");
                prop_assert!(answer.stands(forge.as_ref(), &pr), "just asked, and nothing since");
                held[id as usize - 1] = Some((answer, pr));
            }
            Step::AskWhile(id, w, late) => {
                let (f, through) = (fake.clone(), forge.clone());
                // Only the question made here sees it: an answer the cache still has asks nothing.
                forge.invalidate_pr(id);
                fake.before_next(if late { "merge_rules" } else { "get_pr" }, 1, move || {
                    write(&f, through.as_ref(), id, w)
                });
                let (pr, answer) = Answer::ask(forge.as_ref(), id);
                held[id as usize - 1] = pr.map(|pr| (answer, pr));
            }
            Step::Write(id, w, ends) => {
                match (call_of(w), ends) {
                    (Some(call), Ends::Refused) => fake.refuse_next(call, 1, "403 not yours"),
                    (Some(call), Ends::Lost) => fake.refuse_next(call, 1, "lost"),
                    _ => {}
                }
                write(fake, forge.as_ref(), id, w);
            }
            Step::Theirs(id, draft) => {
                fake.set_draft(if id == 1 { "feat" } else { "other" }, draft);
                if let Some((_, pr)) = &mut held[id as usize - 1] {
                    pr.draft = draft;
                }
            }
        }
        for (answer, pr) in held.iter().flatten() {
            if answer.stands(forge.as_ref(), pr) {
                prop_assert_eq!(&answer.rules, &now(fake, pr.id), "#{} after {:?}", pr.id, step);
            }
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn an_answer_that_stands_is_what_the_host_says_now(steps in steps()) {
        let fake = two_open();
        let forge: Arc<dyn Forge> = Arc::new(Cached::new(fake.clone()));
        keeps_the_law(&fake, &forge, &steps)?;
    }
}

/// The host past the cache, where nothing says what a write made old.
#[test]
fn an_answer_nobody_marks_old_would_fail() {
    let steps = [Step::Ask(1), Step::Write(1, Write::Thread, Ends::Made)];
    let fake = two_open();
    let bare: Arc<dyn Forge> = fake.clone();
    assert!(keeps_the_law(&fake, &bare, &steps).is_err());
    let fake = two_open();
    let cached: Arc<dyn Forge> = Arc::new(Cached::new(fake.clone()));
    keeps_the_law(&fake, &cached, &steps).unwrap();
}
