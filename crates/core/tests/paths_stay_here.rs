//! No text goes to the host with the path of a file that is kept on this computer: a picture that was pasted goes up, is
//! found again after the clone moved, or stops the text with the picture's name. A path in code or plain words goes out.

mod support;

use std::sync::Arc;

use murdock_core::forge::artifacts;
use murdock_core::forge::cache::Cached;
use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::post::Before;
use murdock_core::forge::{Forge, NewComment, NewReview, ProviderKind};
use murdock_core::git::Git;
use murdock_core::review::Scope;
use murdock_core::review::attachments::{StaysHere, Store};
use murdock_core::review::kept_files::{self, Takes};
use murdock_core::session::{Answer, Session, Shown};
use support::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Then {
    Stays,
    CloneMoves,
    FileGoes,
}

#[test]
fn no_text_goes_out_with_a_path_into_the_store() {
    for provider in [ProviderKind::GitHub, ProviderKind::Bitbucket, ProviderKind::GitLab] {
        for folder in ["work", "my (old) work", "work :)"] {
            for then in [Then::Stays, Then::CloneMoves, Then::FileGoes] {
                one(provider, folder, then);
            }
        }
    }
}

fn one(provider: ProviderKind, folder: &str, then: Then) {
    let of = format!("{provider:?}, {folder}, {then:?}");
    let (t, work, _) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    adds(&work, "feat");
    sh(&work, &["push", "-q", "origin", "feat"]);
    let mut at = t.path().join(folder);
    if at != work {
        std::fs::rename(&work, &at).unwrap();
    }
    let fake = Arc::new(FakeForge::new(provider));
    let forge: Arc<dyn Forge> = Arc::new(Cached::new(fake.clone()));
    let pr = forge.create_pr(&opens("feat", "main")).unwrap().id;
    let over = |at: &std::path::Path| Session::over(Git::open(at).unwrap(), forge.clone()).unwrap();

    let shot = t.path().join("shot.png");
    std::fs::write(&shot, format!("a picture of {of}")).unwrap();
    let href = kept_files::stage_picture(&over(&at).own_pictures().unwrap(), &shot).unwrap();
    let name = href.rsplit('/').next().unwrap().to_string();
    match then {
        Then::Stays => {}
        Then::CloneMoves => {
            let new = t.path().join("elsewhere");
            std::fs::rename(&at, &new).unwrap();
            at = new;
        }
        Then::FileGoes => std::fs::remove_file(href.strip_prefix("file://").unwrap()).unwrap(),
    }
    let s = over(&at);
    let text = format!(
        "See\n![]({href})\nand [it]({href}), <img src=\"{href}\">, [full](<{href}> \"Full\"), ![a][b]\n\n[b]: {href}\n"
    );
    let first = s.post(pr, &NewComment::general("first"), Before::Unread).unwrap();
    let on_host = || {
        let all = fake.comments(pr).unwrap().into_iter().map(|c| c.body).collect::<Vec<_>>();
        format!("{}\n{}", all.join("\n"), fake.get_pr(pr).unwrap().description)
    };
    let goes = then != Then::FileGoes;
    let judge = |what: &str, done: Result<(), anyhow::Error>| {
        assert_eq!(done.is_ok(), goes, "{of}: {what}: {done:?}");
        if let Err(e) = done {
            assert!(format!("{e:#}").contains(&name[..8]), "{of}: {what} names the picture: {e:#}");
        }
        assert!(!on_host().contains("file://"), "{of}: {what}: {}", on_host());
    };

    judge("a comment", s.post(pr, &NewComment::general(&text), Before::Unread).map(drop));
    let reply = NewComment { parent: Some(first.id), ..NewComment::general(&text) };
    judge("a reply", s.post(pr, &reply, Before::Unread).map(drop));
    judge("an edit", s.rewrite(pr, first.id, "first", &text).map(drop));

    // A review that was held back keeps all its words.
    let (held, scope) = (s.pending().unwrap(), Scope::PullRequest(pr));
    for summary in [false, true] {
        let body = if summary { "held" } else { &text };
        held.edit(&scope, |b| {
            (b.comments, b.receipt) = (vec![NewComment::general(body)], None);
            Ok(())
        })
        .unwrap();
        let words = Some(if summary { text.clone() } else { "all in all".into() });
        let a = Answer { held: Some(Shown::of([&body.to_string()])), words, verdict: None, read: None };
        judge("a review", s.send_review(pr, &a).map(drop));
        let left = held.load(&scope).unwrap().unwrap_or_default().comments.len();
        assert_eq!(left, usize::from(!goes), "{of}: what was held back");
    }

    // The last look, where a way to the host forgot to send its pictures. Here none went, wherever they are.
    let last = |what: &str, e: anyhow::Error| {
        assert!(e.downcast_ref::<StaysHere>().is_some(), "{of}: {what}: {e:#}");
        assert!(!on_host().contains("file://"), "{of}: {what}");
    };
    let review = [NewComment::general(&text)];
    let review = NewReview { comments: &review, summary: None, verdict: None };
    last(
        "a comment",
        murdock_core::forge::post::post(forge.as_ref(), pr, &NewComment::general(&text), Before::Unread)
            .unwrap_err(),
    );
    last("an edit", forge.update_comment(pr, first.id, &text).unwrap_err());
    last("a review", forge.submit_review(pr, &review, &mut |_| Ok(())).unwrap_err());
    last("a description", forge.update_pr_text(pr, None, Some(&text)).unwrap_err());
    let opens = murdock_core::forge::CreatePr { description: text.clone(), ..opens("other", "main") };
    last("a new pull request", forge.create_pr(&opens).unwrap_err());
    last("a decline", forge.decline(pr, Some(&text)).unwrap_err());

    // A published text names its picture by the address as written, so only one that is there goes.
    let page = t.path().join("notes.md");
    for kind in ["md", "html"] {
        let page = page.with_extension(kind);
        let abs = href.trim_start_matches("file://");
        let html = format!("<p>\n\n    <img src=\"{abs}\">`<img src=\"{abs}\">`");
        std::fs::write(&page, if kind == "md" { &text } else { &html }).unwrap();
        let (ups, done) =
            (fake.calls("upload_picture"), artifacts::publish(forge.as_ref(), pr, &page, kind, None));
        assert_eq!(done.is_ok(), then == Then::Stays, "{of}, {kind}: {:?}", done.err());
        assert!(
            done.is_ok() || fake.calls("upload_picture") == ups,
            "{of}, {kind}: nothing went up for nothing"
        );
        assert!(!on_host().contains("attachments/"), "{of}, {kind}: an artifact");
    }

    // What a person wrote about the path itself is theirs.
    let path = href.trim_start_matches("file://");
    let said = format!("It is in `![]({href})`, or {path}\n\n```\n![]({href})\n```");
    let c = s.post(pr, &NewComment::general(&said), Before::Unread).unwrap();
    assert_eq!(c.body, said, "{of}");
}

/// A description's kept picture is found by its name after the clone moved.
#[test]
fn a_description_finds_its_picture_after_the_clone_moved() {
    for there in [true, false] {
        let (t, work, git) = repo();
        sh(&work, &["checkout", "-q", "-b", "feat"]);
        let forge = Cached::new(Arc::new(FakeForge::new(ProviderKind::GitHub)));
        let pr = forge.create_pr(&opens("feat", "main")).unwrap();
        let shot = t.path().join("shot.png");
        std::fs::write(&shot, "a picture").unwrap();
        let kept = kept_files::add(&git, "feat", &shot, None, false).unwrap();
        let text = format!("![]({})", kept_files::local_href(&git, &kept).unwrap());
        let new = t.path().join("elsewhere");
        std::fs::rename(&work, &new).unwrap();
        let git = Git::open(&new).unwrap();
        if !there {
            std::fs::remove_file(Store::new(git.git_common_dir()).dir().join(&kept.file)).unwrap();
        }
        // As it is when a local one is opened, and when one is written over.
        assert_eq!(kept_files::media_refused(&git, &forge, "feat", &text).unwrap().is_none(), there);
        let takes = Takes { cwd: git.root(), before: None };
        let write = |t: &str| forge.update_pr_text(pr.id, None, Some(t)).map(drop);
        let sent =
            kept_files::put_description(&git, &forge, "feat", pr.id, &takes, &text, &mut |_| {}, write);
        assert_eq!(sent.is_ok(), there, "{sent:?}");
        assert!(!forge.get_pr(pr.id).unwrap().description.contains("file://"));
    }
}
