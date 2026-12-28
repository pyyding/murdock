//! Law: a comment is on the host once when its sender is told it is, and not at all when they are
//! told it is not, whichever answer gets lost or comes late; where nobody knows, the sender is told
//! that, and sending it again never makes a second.
//!
//! Source: `docs/ui-flow.md`, "Sending a review", 2026-12-14.
//! Domain: a comment on the change, on a line or in a thread, beside others with the same words of
//! mine or somebody else's; up to five of the calls refused, answered with a 5xx, timed out, or their
//! answer lost after the host did it; a sender who had read the comments or had not, and who tries
//! until it is there; a host that puts the comment there only after the list was read. Held apart: one
//! so slow that it is not there by the next try either.
//! Reference: a count of what the fake host holds, not asked for as a call.
//! Production path: `forge::post::post`, the only caller of `Forge::comment` there can be (`Posting`).
//! Prove it rejects: `a_sender_that_sees_only_the_error_posts_it_twice`.

mod oracle;

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::fake::opens;
use murdock_core::forge::{
    Before, CreatePr, Forge as _, InlineAnchor, NewComment, Posting, ProviderKind, Unsure, post::post,
};
use proptest::prelude::*;

const HEAD: &str = "aaaaaaaaaaaabbbbbbbbbbbbccccccccccccdddd";
const WRONG: [&str; 4] = ["403 no", "503 later", "timeout", "lost"];

fn host(kind: ProviderKind) -> (FakeForge, u64) {
    let f = FakeForge::new(kind);
    let req = CreatePr { title: "A".into(), ..opens("a", "main") };
    let id = f.create_pr(&req).unwrap().id;
    f.set_source_commit("a", HEAD);
    (f, id)
}

fn on(what: u8, thread: u64) -> NewComment {
    match what {
        0 => NewComment::general("Why?"),
        1 => NewComment::reply(thread, "Why?"),
        _ => NewComment {
            inline: Some(InlineAnchor::line("a.rs", Some(2), None)),
            head: Some(HEAD.into()),
            ..NewComment::general("Why?")
        },
    }
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn a_comment_is_there_once_or_its_sender_is_told_otherwise(
        kind in prop::sample::select(&[ProviderKind::Bitbucket, ProviderKind::GitHub, ProviderKind::GitLab][..]),
        what in 0u8..3,
        mine_before in prop::collection::vec(0u8..3, 0..3),
        theirs in any::<bool>(),
        had_read in any::<bool>(),
        late in any::<bool>(),
        faults in prop::collection::vec(
            (prop::sample::select(&["comment", "comments"][..]), 1usize..5, prop::sample::select(&WRONG[..])),
            0..6,
        ),
    ) {
        let (f, id) = host(kind);
        let thread = f.comment_as("alice", id, "Look", Some(InlineAnchor::line("a.rs", Some(2), None))).id;
        for b in mine_before {
            let c = on(b, thread);
            f.comment(Posting::for_a_test(), id, &c.body, &c.on().unwrap()).unwrap();
        }
        if theirs {
            f.comment_as("alice", id, "Why?", None);
        }
        let read = f.comments_of(id);
        for (call, nth, how) in faults {
            f.refuse_next(call, nth, how);
        }
        let c = on(what, thread);
        let new = || f.comments_of(id).into_iter().skip(read.len()).map(|c| c.id).collect::<Vec<_>>();
        let mut known: Option<Vec<u64>> = None;
        for tries in 0..20 {
            let before = match &known {
                Some(k) => Before::Tried(k),
                None if had_read && tries == 0 => Before::Read(&read),
                None => Before::Unread,
            };
            // What an earlier try knew stands when this one is refused.
            let heard = post(&f, id, &c, before)
                .map_err(|e| e.downcast_ref::<Unsure>().map(|u| u.known.clone()).or(known.clone()));
            match heard {
                Ok(posted) => {
                    let there = new();
                    prop_assert_eq!(there.len(), 1);
                    prop_assert_eq!(posted.id, there[0]);
                    prop_assert_eq!((&posted.body, posted.parent), (&c.body, c.parent));
                    return Ok(());
                }
                Err(None) => prop_assert_eq!(new(), Vec::<u64>::new(), "told it is not there"),
                Err(k) => {
                    prop_assert!(new().len() <= 1, "there twice");
                    while late && new().is_empty() {
                        f.comment(Posting::for_a_test(), id, &c.body, &c.on().unwrap()).ok();
                    }
                    known = k;
                }
            }
        }
        prop_assert!(false, "the host answers in the end");
    }
}

#[test]
fn a_sender_that_sees_only_the_error_posts_it_twice() {
    let (f, id) = host(ProviderKind::GitLab);
    f.refuse_next("comment", 1, "lost");
    let c = on(0, 0);
    let send = || f.comment(Posting::for_a_test(), id, &c.body, &c.on().unwrap());
    send().unwrap_err();
    send().unwrap();
    assert_eq!(f.comments_of(id).len(), 2);
}

/// A host that draws charts keeps a fence as it was written: one whose answer was lost is known again, and another
/// chart's comment is not taken for it.
#[test]
fn a_comment_with_a_chart_is_known_again_by_the_form_its_host_keeps() {
    let mine = NewComment::general("~~~Mermaid title=\"x\"\nflowchart TD\n~~~");
    for kind in [ProviderKind::GitHub, ProviderKind::GitLab] {
        let (f, id) = host(kind);
        let other = "```mermaid\nflowchart TD\n```";
        f.comment(Posting::for_a_test(), id, other, &mine.on().unwrap()).unwrap();
        post(&f, id, &mine, Before::Tried(&[])).unwrap();
        assert_eq!(f.calls("comment"), 2, "{kind}: the other comment is not this one");
        post(&f, id, &mine, Before::Tried(&[])).unwrap();
        assert_eq!(f.calls("comment"), 2, "{kind}: it is there");
    }
}
