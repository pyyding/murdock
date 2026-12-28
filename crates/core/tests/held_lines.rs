//! Words held on lines, once what the page was read at is not what they were numbered on.

mod support;

use murdock_core::forge::{Forge as _, InlineAnchor, NewComment, ProviderKind, ReadAt, fake::FakeForge};
use murdock_core::review::{Scope, drafts::Place};
use murdock_core::session::{Answer, Session, Shown};
use std::sync::Arc;
use support::{commit, sh};

const TEXT: &str = "one\ntwo\nthree\n";

/// A pull request pushed so many times after the first, each with one more line at the top of `a.txt`, and each read.
fn pushed(times: usize) -> (tempfile::TempDir, Session, Arc<FakeForge>, u64, Vec<ReadAt>) {
    let (dir, _, git) = support::repo();
    let work = git.root().to_path_buf();
    let base = git.rev_parse("main").unwrap();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    let mut text = TEXT.to_string();
    let mut read = Vec::new();
    for n in 0..=times {
        commit(&work, "a.txt", &text, "more");
        let at = ReadAt { base: Some(base.clone()), ..ReadAt::new(git.rev_parse("feat").unwrap(), "main") };
        read.push(at);
        text = format!("over {n}\n{text}");
    }
    sh(&work, &["push", "-q", "-u", "origin", "feat"]);
    let forge = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
    let id = forge.open_as("ann", "feat", "main");
    let session = Session::over(murdock_core::git::Git::clone(&git), forge.clone()).unwrap();
    (dir, session, forge, id, read)
}

fn on(line: u32) -> InlineAnchor {
    InlineAnchor::line("a.txt", Some(line), None)
}

#[test]
fn a_review_goes_to_the_commit_the_host_has_where_origin_is_past_it() {
    let (_dir, session, forge, id, read) = pushed(2);
    forge.set_source_commit("feat", &read[1].commit);
    let held =
        NewComment { body: "Why?".into(), inline: Some(on(2)), parent: None, head: Some(read[0].clone()) };
    let store = session.pending().unwrap();
    let hold = store.edit(&Scope::PullRequest(id), |batch| {
        batch.comments.push(held.clone());
        Ok(())
    });
    hold.unwrap();
    let all = Answer { held: Some(Shown::of([&held.body])), ..Answer::default() };
    session.send_review(id, &all).unwrap();
    let there = forge.comments(id).unwrap();
    assert_eq!(there.iter().map(|c| c.inline.clone()).collect::<Vec<_>>(), [Some(on(3))]);
}

#[test]
fn a_line_is_gone_only_where_git_says_so() {
    let (dir, session, _, id, read) = pushed(1);
    let work = dir.path().join("work");
    commit(&work, "a.txt", "one\nthree\n", "less");
    let less = session.review_git().unwrap().rev_parse("feat").unwrap();
    let less = ReadAt { commit: less, ..read[0].clone() };
    let place = |line, head: &ReadAt| Place::Lines { anchor: on(line), head: Some(head.clone()) };
    let nowhere = InlineAnchor::line("a.txt", None, None);
    let unread = ReadAt { commit: "0".repeat(40), ..read[0].clone() };
    let places = [place(2, &read[0]), place(3, &read[0]), place(2, &unread), place(1, &less)];
    let gone = Place::Lines { anchor: nowhere, head: Some(less.clone()) };
    let now = session.placed_now(id, &places, &less);
    assert_eq!(now, [(places[0].clone(), gone), (places[1].clone(), place(2, &less))]);
}
