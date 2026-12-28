//! Law: what is written and not sent belongs to the account that wrote it. Whoever is signed in sees
//! their own words and nobody else's, across any number of changes of account. The first account the
//! host names takes over what is there from before accounts were told apart, all of it and once, with
//! its pictures; an account known by its email address is one the host need not name. An answer that
//! comes after somebody else has signed in is still kept for the account that asked.
//!
//! Source: `docs/ui-flow.md`, "Whose words they are", 2026-12-14.
//! Domain: up to seven sign-ins of three accounts, by a token or by an email address, the host saying
//! each time who it is or not; words kept through the sign-in before the one there is now; drafts
//! and held comments, with and without a picture; old files with any of it, one that does not read, and
//! one carried already. Held apart: a file an older version goes on writing.
//! Reference: a set of words for each account, kept by the test.
//! Production path: `Session::drafts`, `pending` and `own_pictures`, the only ways to the files.
//! Prove it rejects: `with_one_folder_for_all_a_word_is_seen_by_another`.

mod oracle;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use murdock_core::brand;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{NewComment, ProviderKind};
use murdock_core::git::Git;
use murdock_core::review::drafts::{Draft, Drafts, Place};
use murdock_core::review::pending::PendingComments;
use murdock_core::review::private::Owner;
use murdock_core::review::{Scope, assets};
use murdock_core::session::Session;
use proptest::prelude::*;

const PR: Scope = Scope::PullRequest(7);

fn draft(id: u64, body: &str) -> Draft {
    Draft {
        id,
        on: Place::Change,
        body: body.into(),
        caret: 0,
        failed: false,
        stayed: false,
        sending: None,
        known: None,
    }
}

/// A clone, and a picture to write into it.
fn clone() -> (tempfile::TempDir, Git) {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        assert!(
            std::process::Command::new("git").args(args).current_dir(dir.path()).status().unwrap().success()
        );
    };
    run(&["init", "-q", "-b", "main"]);
    run(&["remote", "add", "origin", "git@github.com:acme/widgets.git"]);
    let git = Git::open(dir.path()).unwrap();
    (dir, git)
}

fn signed_in(git: &Git, who: &Owner) -> Session {
    let forge = FakeForge::new(ProviderKind::GitHub);
    forge.sign_in(who.clone());
    Session::over(git.clone(), Arc::new(forge)).unwrap()
}

/// Every word kept for whoever is signed in, with each picture read through its address.
fn words(s: &Session) -> (BTreeSet<String>, BTreeSet<String>) {
    let shown = |body: &str| match body.split_once("](file://") {
        Some((before, path)) => {
            let bytes = std::fs::read(path.trim_end_matches(')')).expect("a picture that can be shown");
            format!("{before}{}", String::from_utf8(bytes).unwrap())
        }
        None => body.to_string(),
    };
    let drafts = s.drafts().unwrap().load(&PR).unwrap().unwrap_or_default();
    let held = s.pending().unwrap().load(&PR).unwrap().unwrap_or_default();
    (
        drafts.drafts.iter().map(|d| shown(&d.body)).collect(),
        held.comments.iter().map(|c| shown(&c.body)).collect(),
    )
}

/// As it was written before: one file for everyone.
fn old(git_dir: &Path, drafts: &[String], held: &[String]) {
    let put = |kind: &str, text: String| {
        let dir = brand::repo_dir(git_dir).join(kind);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pull-request-7.json"), text).unwrap();
    };
    let drafts = Drafts { drafts: drafts.iter().enumerate().map(|(i, b)| draft(i as u64, b)).collect() };
    let held =
        PendingComments { comments: held.iter().map(NewComment::general).collect(), ..Default::default() };
    put("comment-drafts", serde_json::to_string(&drafts).unwrap());
    put("pending-comments", serde_json::to_string(&held).unwrap());
}

#[derive(Debug, Clone)]
struct Turn {
    who: usize,
    /// The host says who it is.
    named: bool,
    write: bool,
    picture: bool,
    /// The one who was signed in before has an answer come in now.
    late: bool,
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn each_account_sees_its_own_words_and_all_of_them(
        before in 0usize..3,
        by_email in any::<bool>(),
        turns in prop::collection::vec(
            (0usize..3, any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>())
                .prop_map(|(who, named, write, picture, late)| Turn { who, named, write, picture, late }),
            1..8,
        ),
    ) {
        let (_dir, git) = clone();
        let git_dir = git.git_common_dir();
        let shot = tempfile::Builder::new().suffix(".png").tempfile().unwrap();
        // What each wrote. `None` is what was there before and is nobody's by name.
        let mut first: Vec<String> = (0..before).map(|i| format!("old {i}")).collect();
        if before > 0 {
            std::fs::write(shot.path(), "old picture").unwrap();
            let store = murdock_core::review::attachments::Store::new(git_dir);
            let mut texts = first.clone();
            texts.push(format!("see ![]({})", assets::stage_picture(&store, shot.path()).unwrap()));
            old(git_dir, &texts, &texts);
            first.push("see ![old picture".into());
        }
        let mut wrote: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
        // A token the host has named once is known by it from then on.
        let mut known: BTreeSet<usize> = BTreeSet::new();
        let mut last: Option<(usize, Session)> = None;
        for (i, t) in turns.iter().enumerate() {
            let id = t.who.to_string();
            let id = t.named.then_some(id.as_str());
            let who = match by_email {
                true => Owner::with_email("bitbucket.org", id, &format!("{}@example.com", t.who)),
                false => Owner::of("https://github.com", id, &format!("token of {}", t.who)),
            };
            let s = signed_in(&git, &who);
            // Whoever is signed in has been shown what is theirs, and then the other's answer comes.
            s.drafts().unwrap();
            if let Some((other, before)) = last.take().filter(|(other, _)| t.late && *other != t.who) {
                let body = format!("late {i}");
                before.drafts().unwrap().edit(&PR, |d| d.keep(draft(200 + i as u64, &body))).unwrap();
                before
                    .pending()
                    .unwrap()
                    .edit(&PR, |b| { b.comments.push(NewComment::general(&body)); Ok(()) })
                    .unwrap();
                wrote.entry(other).or_default().insert(body);
            }
            if t.named || by_email {
                known.insert(t.who);
            }
            if known.contains(&t.who) {
                wrote.entry(t.who).or_default().extend(std::mem::take(&mut first));
            }
            let mine = wrote.entry(t.who).or_default();
            prop_assert_eq!(&words(&s), &(mine.clone(), mine.clone()));
            if t.write {
                let (kept, body) = if t.picture {
                    std::fs::write(shot.path(), format!("picture {i}")).unwrap();
                    let at = assets::stage_picture(&s.own_pictures().unwrap(), shot.path()).unwrap();
                    (format!("new ![picture {i}"), format!("new ![]({at})"))
                } else {
                    (format!("new {i}"), format!("new {i}"))
                };
                s.drafts().unwrap().edit(&PR, |d| d.keep(draft(100 + i as u64, &body))).unwrap();
                s.pending().unwrap().edit(&PR, |b| { b.comments.push(NewComment::general(&body)); Ok(()) }).unwrap();
                mine.insert(kept);
            }
            // Opened again by the same account, nothing is there twice or gone.
            let again = signed_in(&git, &who);
            prop_assert_eq!(&words(&again), &(mine.clone(), mine.clone()));
            let held = again.pending().unwrap().load(&PR).unwrap().unwrap_or_default();
            prop_assert_eq!(held.comments.len(), mine.len());
            last = Some((t.who, s));
        }
    }
}

/// Stopped between the two files, the carrying is done again and adds nothing.
#[test]
fn carrying_the_same_file_again_adds_nothing_and_a_made_up_host_takes_nothing() {
    let (_dir, git) = clone();
    let git_dir = git.git_common_dir();
    let texts = ["one".to_string(), "two".to_string()];
    old(git_dir, &texts, &texts);
    let all = |s: &Session| {
        (
            s.drafts().unwrap().load(&PR).unwrap().unwrap_or_default().drafts.len(),
            s.pending().unwrap().load(&PR).unwrap().unwrap_or_default().comments.len(),
        )
    };
    assert_eq!(all(&signed_in(&git, &Owner::made_up("me"))), (0, 0));
    assert_eq!(all(&signed_in(&git, &Owner::local())), (0, 0));
    let who = Owner::of("github.com", Some("1"), "t");
    assert_eq!(all(&signed_in(&git, &who)), (2, 2));
    old(git_dir, &texts, &texts);
    assert_eq!(all(&signed_in(&git, &who)), (2, 2));
}

/// The host did not answer as the repository was opened: asked again, what is there is there.
#[test]
fn a_host_that_says_later_who_it_is_is_believed_then() {
    let (_dir, git) = clone();
    let git_dir = git.git_common_dir();
    let texts = ["one".to_string()];
    old(git_dir, &texts, &texts);
    let nobody = Owner::of("github.com", None, "t");
    assert!(nobody.unnamed() && !Owner::with_email("bitbucket.org", None, "a@example.com").unnamed());
    let forge = Arc::new(FakeForge::new(ProviderKind::GitHub));
    forge.sign_in(nobody);
    let s = Session::over(git.clone(), forge.clone()).unwrap();
    assert!(words(&s).0.is_empty());
    s.drafts().unwrap().edit(&PR, |d| d.keep(draft(1, "two"))).unwrap();
    forge.sign_in(Owner::of("github.com", Some("1"), "t"));
    s.settle_owner();
    assert_eq!(words(&s).0, ["one", "two"].map(String::from).into());
}

/// The old file of one that cannot be read stays where it is.
#[test]
fn a_file_that_does_not_read_is_left() {
    let (_dir, git) = clone();
    let git_dir = git.git_common_dir();
    old(git_dir, &["one".into()], &["one".into()]);
    let broken = brand::repo_dir(git_dir).join("pending-comments/pull-request-7.json");
    std::fs::write(&broken, "{").unwrap();
    let s = signed_in(&git, &Owner::of("github.com", Some("1"), "t"));
    assert_eq!(words(&s).0.len(), 1);
    assert_eq!(std::fs::read_to_string(&broken).unwrap(), "{");
}

/// What it was before: whoever signs in next reads what the last one wrote.
#[test]
fn with_one_folder_for_all_a_word_is_seen_by_another() {
    let (_dir, git) = clone();
    let one_for_all = Owner::made_up("anyone");
    let s = signed_in(&git, &one_for_all);
    s.drafts().unwrap().edit(&PR, |d| d.keep(draft(1, "mine"))).unwrap();
    assert!(!words(&signed_in(&git, &one_for_all)).0.is_empty());
    assert!(words(&signed_in(&git, &Owner::of("github.com", Some("2"), "t"))).0.is_empty());
}
