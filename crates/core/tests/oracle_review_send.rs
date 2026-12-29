//! Law: a review reaches the host once, in its order, the verdict last, and none of it is lost,
//! whatever the host refuses, whichever answer gets lost, and wherever the sender stops.
//!
//! Source: `docs/ui-flow.md`, "Sending a review", 2026-12-14.
//! Domain: up to four comments (on the change, on lines, replies, some with the same words and
//! place, some with a picture that is only on this machine), a summary or none, a verdict or none, an answer given before; any call of the send
//! refused, answered with a 5xx, timed out, its answer lost after the host did it, or the sender
//! killed before or after it, up to four times; a comment added between two tries; from the phone,
//! which holds the words itself, the same without the kill, and other words between two tries. Held apart: a
//! host whose list does not yet show what it just took, and a held comment rewritten while nobody
//! knows whether the host has it.
//! Reference: `judge`, written from the law: it reads what the host holds and what is still held
//! here, and knows no receipt.
//! Production path: `Session::send_review`, which the window, the command line and the phone call.
//! Prove it rejects: `a_review_sent_twice_or_early_would_fail`.

mod oracle;
mod support;

use murdock_core::forge::fake::opens;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{CreatePr, Forge as _, InlineAnchor, NewComment, ProviderKind, Verdict};
use murdock_core::git::Git;
use murdock_core::review::{Scope, kept_files};
use murdock_core::session::{Answer, PartSent, Session, Shown};
use proptest::prelude::*;

const HEAD: &str = "aaaaaaaaaaaabbbbbbbbbbbbccccccccccccdddd";
const CALLS: [&str; 7] =
    ["comment", "comment", "comments", "get_pr", "approve", "request_changes", "upload_picture"];
/// How a call goes wrong: the fake's words for it (`FAIL_ENV`).
const WRONG: [&str; 6] = ["403 no", "503 later", "timeout", "lost", "stop", "lost stop"];

#[derive(Debug, Clone)]
struct Fault {
    call: &'static str,
    nth: usize,
    how: &'static str,
}

fn fault() -> impl Strategy<Value = Fault> {
    (prop::sample::select(&CALLS[..]), 1usize..5, prop::sample::select(&WRONG[..]))
        .prop_map(|(call, nth, how)| Fault { call, nth, how })
}

/// Three bodies and two lines, so that comments alike are common.
fn held() -> impl Strategy<Value = NewComment> {
    (0u8..4, 0u8..3, 1u32..3).prop_map(|(on, body, line)| NewComment {
        body: ["Why?", "Use `x`.", "See\n![](PICTURE)"][body as usize].into(),
        inline: (on == 0 || on == 1).then(|| InlineAnchor::line("a.rs", Some(line), None)),
        parent: (on == 2).then_some(1001),
        head: (on == 0 || on == 1).then(|| HEAD.into()),
    })
}

/// What a comment is, in the terms both sides have.
type Said = (String, Option<u32>, Option<u64>);

/// `body` with its picture's address, on this machine or at the host, taken out.
fn plain(body: &str, at: &str) -> String {
    let Some((before, rest)) = body.split_once(&format!("]({at}")) else { return body.into() };
    format!("{before}](PICTURE){}", rest.split_once(')').map_or("", |(_, after)| after))
}

/// What the host holds of this review, oldest first, and my answer there.
#[derive(Debug, Default, Clone)]
struct Host {
    said: Vec<Said>,
    answer: Option<Verdict>,
    /// A comment was taken after the verdict.
    early: bool,
}

/// The law, after any try. `asked` is every comment that was held, in its order, and `whole` the
/// summary; `left` is what is still held here.
fn judge(
    asked: &[Said],
    whole: Option<&Said>,
    want: Option<Verdict>,
    host: &Host,
    left: &[Said],
    done: bool,
) -> Result<(), String> {
    let count = |v: &[Said], s: &Said| v.iter().filter(|x| *x == s).count();
    let all = || asked.iter().chain(whole);
    for s in all() {
        let wanted = all().filter(|x| *x == s).count();
        if count(&host.said, s) + count(left, s) < wanted {
            return Err(format!("{s:?} is lost"));
        }
        if count(&host.said, s) > wanted {
            return Err(format!("{s:?} is there twice"));
        }
    }
    let mut next = asked.iter();
    if !host.said.iter().filter(|s| Some(*s) != whole).all(|s| next.any(|a| a == s)) {
        return Err(format!("out of order: {:?}", host.said));
    }
    if host.early {
        return Err("the verdict went before the rest".into());
    }
    if done {
        if host.said.len() != all().count() || !left.is_empty() {
            return Err("said to be sent and is not".into());
        }
        if want.is_some() && host.answer != want {
            return Err("said to be answered and is not".into());
        }
    }
    Ok(())
}

/// One repository for every case: nothing here writes to it but the file of what is held.
static WORLD: std::sync::OnceLock<(
    tempfile::TempDir,
    std::path::PathBuf,
    murdock_core::git::journal::Recording,
)> = std::sync::OnceLock::new();

const VERDICTS: [Verdict; 2] = [Verdict::Approve, Verdict::RequestChanges];
/// Comments on the host before the review, the last of them mine.
const THERE: usize = 2;

fn look(forge: &FakeForge, pr: u64, from: usize) -> Host {
    let mine = forge.pr("feat").reviewers.into_iter().find(|r| r.is_me);
    let writes = forge.writes().split_off(from);
    let verdict = writes.iter().position(|w| w != "comment").unwrap_or(writes.len());
    Host {
        said: forge
            .comments_of(pr)
            .iter()
            .skip(THERE)
            .map(|c| (plain(&c.body, "https://"), c.inline.as_ref().and_then(|a| a.to), c.parent))
            .collect(),
        answer: mine.and_then(|r| match (r.approved, r.changes_requested) {
            (true, _) => Some(Verdict::Approve),
            (_, true) => Some(Verdict::RequestChanges),
            _ => None,
        }),
        early: writes[verdict..].iter().any(|w| w == "comment"),
    }
}

fn git() -> Git {
    let world = WORLD.get_or_init(|| {
        let world = support::repo();
        // SAFETY: once, before anything here reads it. A picture sent is also kept to be drawn.
        unsafe { std::env::set_var("XDG_CACHE_HOME", world.0.path().join("cache")) };
        world
    });
    world.2.clone()
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn a_review_goes_up_once_and_whole(
        held in prop::collection::vec(held(), 0..5),
        added in prop::option::of(held()),
        summary in prop::option::of(prop::sample::select(&["Looks fine.", "Why?", "![](PICTURE)"][..])),
        want in prop::option::of(prop::sample::select(&VERDICTS[..])),
        before in prop::option::of(prop::sample::select(&VERDICTS[..])),
        faults in prop::collection::vec(fault(), 0..5),
        phone in any::<bool>(),
        reword in any::<bool>(),
    ) {
        // The phone never sends a review without an answer.
        let want = want.or(phone.then_some(Verdict::Approve));
        let git = git();
        let forge = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        let pr = forge.create_pr(&CreatePr { title: "t".into(), ..opens("feat", "main") }).unwrap().id;
        forge.set_source_commit("feat", HEAD);
        forge.comment_as("Carla", pr, "A question", None);
        // Words of mine that are there already are not these.
        forge.comment_as("me", pr, "Why?", None);
        match before {
            Some(Verdict::Approve) => forge.approve(pr, "abc").unwrap(),
            Some(Verdict::RequestChanges) => forge.request_changes(pr, "abc").unwrap(),
            None => {}
        }
        // One nobody has sent yet.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let shot = tempfile::Builder::new().suffix(".png").tempfile().unwrap();
        std::fs::write(shot.path(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed).to_le_bytes()).unwrap();
        let picture = kept_files::stage_picture(&Session::over(git.clone(), forge.clone()).unwrap().own_pictures().unwrap(), shot.path()).unwrap();
        let put = |s: &str| s.replace("PICTURE", &picture);
        let put_in = |c: &NewComment| NewComment { body: put(&c.body), ..c.clone() };
        let from = forge.writes().len();
        let scope = Scope::PullRequest(pr);
        let session = || Session::over(git.clone(), forge.clone()).unwrap();
        let store = session().pending().unwrap();
        let batch = || store.load(&scope).unwrap().unwrap_or_default();
        store.edit(&scope, |b| {
            b.receipt = None;
            (b.comments, b.summary) = (held.iter().map(put_in).collect(), put(summary.filter(|_| !phone).unwrap_or_default()));
            Ok(())
        }).unwrap();
        for f in faults.iter().filter(|f| !phone || !f.how.ends_with("stop")) {
            forge.refuse_next(f.call, f.nth, f.how);
        }
        let here = |s: &str| plain(&plain(s, "file://"), "https://");
        let said = |c: &NewComment| (here(&c.body), c.inline.as_ref().and_then(|a| a.to), c.parent);
        let mut asked: Vec<Said> = held.iter().map(said).collect();
        let general = |s: &str| (s.to_string(), None, None);
        let mut whole = summary.map(general);
        // What stands in the phone's own field.
        let mut words = summary.filter(|_| phone);
        let mut added = added;
        for _ in 0..faults.len() + 1 {
            // What the sheet shows is what the file holds, also after the app was started again.
            let now = batch();
            let a = Answer {
                held: Some(match phone {
                    true => Shown::Count(now.comments.len()),
                    false => Shown::of(now.comments.iter().map(|c| &c.body)),
                }),
                words: if phone { words.map(put) } else { Some(now.summary.clone()) },
                verdict: want,
                read: Some(HEAD.into()),
            };
            if now.is_empty() && want.is_none() {
                prop_assert!(asked.is_empty() && whole.is_none() || !faults.is_empty());
                return Ok(());
            }
            let there = look(&forge, pr, from).said.len();
            let went = catch_unwind(AssertUnwindSafe(|| session().send_review(pr, &a)));
            let now = batch();
            let mut left: Vec<Said> = now.comments.iter().map(said).collect();
            left.extend(Some((here(&now.summary), None, None)).filter(|s| !s.0.is_empty()));
            let done = matches!(went, Ok(Ok(_)));
            // It lets go of its words when it hears they went.
            let part = match &went {
                Ok(Err(e)) => e.downcast_ref::<PartSent>(),
                _ => None,
            };
            words = words.filter(|_| !done && part.is_none_or(|p| p.summary_left));
            left.extend(words.map(general));
            let judged = judge(&asked, whole.as_ref(), want, &look(&forge, pr, from), &left, done);
            prop_assert!(judged.is_ok(), "{}, done {done}", judged.unwrap_err());
            if done {
                return Ok(());
            }
            // Stopped partway, it says so, and owes the verdict.
            if let Ok(Err(e)) = &went && look(&forge, pr, from).said.len() > there {
                prop_assert!(part.is_some_and(|p| p.verdict_left == want && (p.unsure || p.sent > 0 || p.summary_sent)), "{e:#}");
            }
            if reword && words.is_some() && !look(&forge, pr, from).said.iter().any(|s| Some(s) == whole.as_ref()) {
                words = Some("Rather this.");
                whole = words.map(general);
            }
            // One held back after the verdict was taken belongs to no review that was sent.
            if forge.writes()[from..].iter().all(|w| w == "comment") && let Some(c) = added.take() {
                asked.push(said(&c));
                store.edit(&scope, |b| { b.comments.push(put_in(&c)); Ok(()) }).unwrap();
            }
        }
        prop_assert!(false, "every fault is spent and it is still not sent");
    }
}

/// The host and the pictures take as long as the line is slow, and somebody goes on reviewing
/// meanwhile, also with the same words on another line.
#[test]
fn one_held_back_while_a_review_goes_up_is_not_sent_unseen() {
    for slow in ["comments", "upload_picture"] {
        for same in [false, true] {
            held_back_meanwhile(slow, same);
        }
    }
}

fn held_back_meanwhile(slow: &'static str, same: bool) {
    // The cache is set with the shared repository; the review held here needs one to itself.
    git();
    let (_dir, _, git) = support::repo();
    let forge = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
    let create = CreatePr { title: "t".into(), ..opens("feat", "main") };
    let pr = forge.create_pr(&create).unwrap().id;
    forge.set_source_commit("feat", HEAD);
    let shot = tempfile::Builder::new().suffix(".png").tempfile().unwrap();
    std::fs::write(shot.path(), "one more picture").unwrap();
    let seen = format!(
        "![]({})",
        kept_files::stage_picture(
            &Session::over(git.clone(), forge.clone()).unwrap().own_pictures().unwrap(),
            shot.path()
        )
        .unwrap()
    );
    let say = |body: &str| NewComment { body: body.into(), inline: None, parent: None, head: None };
    let (session, scope) = (Session::over(Git::clone(&git), forge.clone()).unwrap(), Scope::PullRequest(pr));
    let store = session.pending().unwrap();
    let hold = |body: &str| {
        let held = store.edit(&scope, |b| {
            b.comments.push(say(body));
            Ok(())
        });
        held.unwrap()
    };
    hold(&seen);
    forge.refuse_next(slow, 1, "slow 1");
    let calls = forge.calls(slow);
    let a = Answer {
        held: Some(Shown::of([&seen])),
        words: None,
        verdict: Some(Verdict::Approve),
        read: Some(HEAD.into()),
    };
    std::thread::scope(|s| {
        let sent = murdock_core::work::spawn_scoped(s, "oracle_review_send", || {
            session.send_review(pr, &a).map(|_| ())
        });
        while forge.calls(slow) == calls {
            std::thread::yield_now();
        }
        hold(if same { &seen } else { "Not read yet" });
        let why = sent.join().unwrap().unwrap_err();
        assert!(why.to_string().contains("changed since it was shown"), "{why:#}");
    });
    assert!(look(&forge, pr, 0).said.is_empty());
    assert_eq!(store.load(&scope).unwrap().unwrap().comments.len(), 2);
}

#[test]
fn a_review_sent_twice_or_early_would_fail() {
    let a = |s: &str| (s.to_string(), None, None);
    let (asked, whole) = ([a("1"), a("2")], a("all"));
    let want = Some(Verdict::Approve);
    let host =
        |said: &[&str], answer, early| Host { said: said.iter().map(|s| a(s)).collect(), answer, early };
    let law = |h: &Host, left: &[Said], done| judge(&asked, Some(&whole), want, h, left, done);
    law(&host(&["1", "2", "all"], want, false), &[], true).unwrap();
    law(&host(&["1"], None, false), &[a("2"), a("all")], false).unwrap();
    law(&host(&["1", "1"], None, false), &[a("2"), a("all")], false).unwrap_err();
    law(&host(&["1"], None, false), &[a("all")], false).unwrap_err();
    law(&host(&["2", "1", "all"], want, false), &[], true).unwrap_err();
    law(&host(&["1", "2", "all"], want, true), &[], true).unwrap_err();
    law(&host(&["1", "2", "all"], None, false), &[], true).unwrap_err();
    law(&host(&["1", "2"], want, false), &[a("all")], true).unwrap_err();
}
