//! Law: two changes to one pull request that differ in anything read differently, as a line of a plan and as a
//! question; two that are the same read the same. So a code made of the text stands for nothing unsaid.
//!
//! Source: `docs/stacking-model.md` decision 32 ("made of the text that was printed and of nothing else").
//! Domain: one pull request, read twice, with any of these another: whose it is, where it goes, the commit it is
//! at, its approvals, its comments, where it is moved to, why it closes. Held apart: the branch it comes from,
//! which no host changes (decision 15); two commits with the same first twelve digits.
//! Reference: equality of the two.
//! Production path: `Deed::{says, offer}`, which `fold` and `sync` print and make their codes of.
//! Prove it rejects: `a_text_without_the_commit_would_fail`.

mod oracle;

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::fake::opens;
use murdock_core::forge::{Forge, ProviderKind, PullRequest};
use murdock_core::stack::deed::Deed;
use proptest::prelude::*;

fn open() -> PullRequest {
    static PR: std::sync::OnceLock<PullRequest> = std::sync::OnceLock::new();
    let made = || FakeForge::new(ProviderKind::Bitbucket).create_pr(&opens("b", "a")).unwrap();
    PR.get_or_init(made).clone()
}

/// Author, destination, commit, approvals, comments, whether it closes, and why or whereto.
type Facts = (usize, usize, usize, u64, u64, bool, usize);

fn facts() -> impl Strategy<Value = Facts> {
    (0..3usize, 0..3usize, 0..3usize, 0..3u64, 0..3u64, any::<bool>(), 0..3usize)
}

/// Two with one thing of seven from the other, or all.
fn two() -> impl Strategy<Value = (Facts, Facts)> {
    (facts(), facts(), 0..8usize).prop_map(|(one, new, which)| {
        let mut two = one;
        match which {
            0 => two.0 = new.0,
            1 => two.1 = new.1,
            2 => two.2 = new.2,
            3 => two.3 = new.3,
            4 => two.4 = new.4,
            5 => two.5 = new.5,
            6 => two.6 = new.6,
            _ => two = new,
        }
        (one, two)
    })
}

fn deed((author, onto, head, approvals, comments, closes, act): Facts) -> Deed {
    let author = [None, Some("Ann"), Some("Ann's #1 into a, Bo")][author];
    let mut pr = open();
    (pr.author_is_me, pr.author) = (author.is_none(), author.unwrap_or("Me").into());
    pr.destination_branch = ["a", "main", "a-into-main"][onto].into();
    pr.source_commit = [None, Some("1".repeat(40)), Some("2".repeat(40))][head].clone();
    (pr.approvals, pr.comment_count) = (approvals, comments);
    match closes {
        true => Deed::closes(&pr, ["it is folded", "it went into a", "it went into a into main"][act].into()),
        false => Deed::moves(&pr, ["a", "main", "a-into-main"][act]),
    }
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn two_that_differ_read_differently((one, other) in two()) {
        let (one, other) = (deed(one), deed(other));
        prop_assert_eq!(one == other, one.says() == other.says(), "{:?}\n{:?}", one, other);
        prop_assert_eq!(one == other, one.offer() == other.offer(), "{:?}\n{:?}", one, other);
    }
}

#[test]
fn a_text_without_the_commit_would_fail() {
    let at =
        |commit: &str| Deed::closes(&PullRequest { source_commit: Some(commit.into()), ..open() }, "".into());
    let (one, other) = (at(&"1".repeat(40)), at(&"2".repeat(40)));
    assert_ne!(one, other);
    for (one, other) in [(one.says(), other.says()), (one.offer(), other.offer())] {
        assert_ne!(one, other);
        assert_eq!(
            one.replace(&"1".repeat(12), ""),
            other.replace(&"2".repeat(12), ""),
            "nothing else tells them"
        );
    }
}
