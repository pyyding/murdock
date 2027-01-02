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

/// A picture written by its path goes up by every way to the host, or nothing does and the path is named.
#[test]
fn a_picture_written_by_its_path_goes_up_or_nothing_does() {
    for provider in [ProviderKind::GitHub, ProviderKind::Bitbucket, ProviderKind::GitLab] {
        for there in [true, false] {
            by_path(provider, there);
        }
    }
}

fn by_path(provider: ProviderKind, there: bool) {
    let (t, work, _) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    adds(&work, "feat");
    sh(&work, &["push", "-q", "origin", "feat"]);
    let fake = Arc::new(FakeForge::new(provider));
    let forge: Arc<dyn Forge> = Arc::new(Cached::new(fake.clone()));
    let pr = forge.create_pr(&opens("feat", "main")).unwrap().id;
    let s = Session::over(Git::open(&work).unwrap(), forge.clone()).unwrap();
    let dir = t.path().join("my shots");
    std::fs::create_dir_all(&dir).unwrap();
    let first = s.post(pr, &NewComment::general("first"), Before::Unread).unwrap();
    let at = dir.display().to_string();

    let shapes = [
        "![try]({})",
        "![try](<{}> \"Try\")",
        "![try](file://{})",
        "![a [b]\nc]({} 'Try')",
        "<img width=\"4\" src=\"{}\">",
        "<img\n  src='{}'\n>",
        "<video controls src=\"{}\"></video>",
        "<img alt=\"a -> b\" src=\"{}\">",
        "<video src=\"https://x.io/a.mp4\" poster=\"{}\"></video>",
        "![try][Shot]\n\n[shot]: {} \"Try\"",
        "![shot]\n\n[shot]: <{}>",
        "<video>\n<source src=\"{}\">\n</video>",
    ];
    for (n, shape) in shapes.iter().enumerate() {
        // The other one is there in any case, and does not go up alone.
        let other = format!("{at}/other {n}.png");
        std::fs::write(&other, [&b"\x89PNG"[..], other.as_bytes()].concat()).unwrap();
        let mut doors = 0;
        let mut text = || {
            doors += 1;
            let path = format!("{at}/try {n} {doors}.png");
            if there {
                std::fs::write(&path, [&b"\x89PNG"[..], path.as_bytes()].concat()).unwrap();
            }
            (format!("Done.\n\n![]({other})\n\n{}\n\nSee.", shape.replace("{}", &path)), path)
        };
        let on_host = || {
            let all = fake.comments(pr).unwrap().into_iter().map(|c| c.body).collect::<Vec<_>>();
            format!("{}\n{}", all.join("\n"), fake.get_pr(pr).unwrap().description)
        };
        let ups = std::cell::Cell::new(fake.calls("upload_picture"));
        let judge = |what: &str, path: &str, done: Result<(), anyhow::Error>| {
            let of = format!("{provider:?}, {shape}, {what}");
            assert_eq!(done.is_ok(), there, "{of}: {done:?}");
            assert!(!on_host().contains(&at), "{of}: {}", on_host());
            if let Err(e) = done {
                assert!(format!("{e:#}").contains(path), "{of} names the file: {e:#}");
                assert_eq!(fake.calls("upload_picture"), ups.get(), "{of}: nothing goes up for nothing");
            }
            ups.set(fake.calls("upload_picture"));
        };
        let (body, path) = text();
        judge("a comment", &path, s.post(pr, &NewComment::general(&body), Before::Unread).map(drop));
        let (body, path) = text();
        let reply = NewComment { parent: Some(first.id), ..NewComment::general(&body) };
        judge("a reply", &path, s.post(pr, &reply, Before::Unread).map(drop));
        let (body, path) = text();
        let was = fake.comments(pr).unwrap().into_iter().find(|c| c.id == first.id).unwrap().body;
        judge("an edit", &path, s.rewrite(pr, first.id, &was, &body).map(drop));
        for summary in [false, true] {
            let (body, path) = text();
            let (held, scope) = (s.pending().unwrap(), Scope::PullRequest(pr));
            let (one, words) = if summary { ("held".into(), body) } else { (body, "all in all".into()) };
            held.edit(&scope, |b| {
                (b.comments, b.receipt) = (vec![NewComment::general(&one)], None);
                Ok(())
            })
            .unwrap();
            let a = Answer { held: Some(Shown::of([&one])), words: Some(words), verdict: None, read: None };
            judge("a review", &path, s.send_review(pr, &a).map(drop));
            let left = held.load(&scope).unwrap().unwrap_or_default().comments.len();
            assert_eq!(left, usize::from(!there), "what was held back stays");
        }
        let (body, path) = text();
        let page = t.path().join("notes.md");
        std::fs::write(&page, body).unwrap();
        judge("an artifact", &path, artifacts::publish(forge.as_ref(), pr, &page, "notes", None).map(drop));

        // The last look, where a way to the host forgot.
        let (body, path) = text();
        let review = [NewComment::general(&body)];
        let review = NewReview { comments: &review, summary: None, verdict: None };
        let new = murdock_core::forge::CreatePr { description: body.clone(), ..opens("other", "main") };
        let post = murdock_core::forge::post::post;
        let last = [
            ("a comment", post(forge.as_ref(), pr, &NewComment::general(&body), Before::Unread).err()),
            ("an edit", forge.update_comment(pr, first.id, &body).err()),
            ("a review", forge.submit_review(pr, &review, &mut |_| Ok(())).err()),
            ("a description", forge.update_pr_text(pr, None, Some(&body)).err()),
            ("a new pull request", forge.create_pr(&new).err()),
            ("a decline", forge.decline(pr, Some(&body)).err()),
        ];
        for (what, e) in last {
            let e = e.unwrap_or_else(|| panic!("{provider:?}, {shape}: {what} went out"));
            assert!(e.downcast_ref::<StaysHere>().is_some(), "{what}: {e:#}");
            assert!(format!("{e:#}").contains(&at), "{what} names a file, as {path}: {e:#}");
        }
        assert!(!on_host().contains(&at), "{provider:?}, {shape}: {}", on_host());
    }

    // Nobody else's words make a file go up, and no picture goes from outside the checkout and the temporary folder.
    let home = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let (far, near, link) = (home.path().join("me.png"), work.join("me.png"), work.join("link.png"));
    let temp = dir.join("me.png");
    for file in [&far, &near, &temp] {
        std::fs::write(file, b"\x89PNG").unwrap();
    }
    std::os::unix::fs::symlink(&far, &link).unwrap();
    let (held, scope) = (s.pending().unwrap(), Scope::PullRequest(pr));
    let ups = fake.calls("upload_picture");
    for (text, of) in [
        (format!("![x]({})", far.display()), &far),
        (format!("![x](file://{})", far.display()), &far),
        (format!("![x]({})", link.display()), &link),
        (format!("> ![x]({})\n\nNice.", far.display()), &far),
        (format!("> ![x]({})\n\nNice.", near.display()), &near),
        (format!("- > > <img src=\"{}\">\n\nNice.", temp.display()), &temp),
    ] {
        let reply = NewComment { parent: Some(first.id), ..NewComment::general(&text) };
        let was = fake.comments(pr).unwrap().into_iter().find(|c| c.id == first.id).unwrap().body;
        held.edit(&scope, |b| {
            (b.comments, b.receipt) = (vec![NewComment::general(&text)], None);
            Ok(())
        })
        .unwrap();
        let a = Answer { held: Some(Shown::of([&text])), words: None, verdict: None, read: None };
        let doors = [
            ("a comment", s.post(pr, &NewComment::general(&text), Before::Unread).err()),
            ("a reply", s.post(pr, &reply, Before::Unread).err()),
            ("an edit", s.rewrite(pr, first.id, &was, &text).err()),
            ("a review", s.send_review(pr, &a).err()),
        ];
        for (what, e) in doors {
            let e = e.unwrap_or_else(|| panic!("{provider:?}, {text}: {what} went out"));
            assert!(format!("{e:#}").contains(of.to_str().unwrap()), "{what} names the file: {e:#}");
        }
        assert_eq!(fake.calls("upload_picture"), ups, "{provider:?}, {text}: nothing went up");
    }
    // A quote's relative path stays a word of it, and what was pasted goes from anywhere.
    let quote = "> ![x](me.png)\n\nNice.";
    assert_eq!(murdock_core::review::typed::from_here(quote, &work), quote);
    let pasted = kept_files::stage_picture(&s.own_pictures().unwrap(), &far).unwrap();
    s.post(pr, &NewComment::general(format!("![]({pasted})")), Before::Unread).unwrap();
    assert_eq!(fake.calls("upload_picture"), ups + 1, "{provider:?}: a pasted one goes up");

    // An artifact takes along pictures alone, and none from a quote. A key stops it, or stays as it is written.
    let (page, key) = (t.path().join("notes.md"), dir.join("id_rsa"));
    std::fs::write(&key, "made up").unwrap();
    std::fs::write(dir.join("key.png"), "made up").unwrap();
    let publish = |text: &str| {
        std::fs::write(&page, text).unwrap();
        artifacts::publish(forge.as_ref(), pr, &page, "takes", None)
    };
    let ups = fake.calls("upload_picture");
    for text in [
        format!("![k](<{}>)", key.display()),
        format!("![k](<{at}/key.png>)"),
        format!("> ![k](<{}>)", key.display()),
        format!("> ![k](<{}>)", temp.display()),
    ] {
        let e = publish(&text).map(drop).unwrap_err();
        assert!(format!("{e:#}").contains(&at), "{provider:?}, {text}: {e:#}");
        assert!(artifacts::list(forge.as_ref(), pr, None).unwrap().iter().all(|a| a.name != "takes"));
    }
    publish("![k](<my shots/id_rsa>) <img src=\"my shots/key.png\">\n\n> ![k](<my shots/me.png>)").unwrap();
    assert_eq!(fake.calls("upload_picture"), ups, "{provider:?}: nothing goes up with an artifact");

    // Code in a list or a quote is code, and what stands after it is none.
    std::fs::write(work.join("logo.png"), b"\x89PNG").unwrap();
    let shot = temp.display().to_string();
    for code in [
        "> ```html\n> <img src=\"{}\">\n> ```\n\nUse the CDN.",
        "> Was:\n>\n>     ![x](<{}>)\n\nYes.",
        "1. Change it:\n\n    ```md\n    ![x](<{}>)\n    ```\n",
        "- a\n  - b:\n\n    ~~~\n    <img src=\"{}\">\n    ~~~\n",
        "- a\n\n      ![x](<{}>)\n",
        "- ```md\n  ![x](<{}>)\n  ```\n",
        "2. > ```\n   > ![x](<{}>)\n   > ```\n",
        "-\t```\n\t![x](<{}>)\n\t```\n",
    ] {
        for path in [&shot, "/logo.png", "logo.png"] {
            let code = code.replace("{}", path);
            let text = murdock_core::review::typed::from_here(&code, &work);
            let ups = fake.calls("upload_picture");
            assert_eq!(s.post(pr, &NewComment::general(&text), Before::Unread).unwrap().body, code);
            forge.update_pr_text(pr, None, Some(&code)).unwrap();
            assert_eq!(fake.calls("upload_picture"), ups, "{provider:?}, {code}");
            let text = format!("{code}\nAfter: ![x](<{shot}>)");
            let said = s.post(pr, &NewComment::general(&text), Before::Unread).unwrap().body;
            assert!(said.starts_with(&code) && !said[code.len()..].contains(&at), "{provider:?}, {said}");
            let e = forge.update_comment(pr, first.id, &text).unwrap_err();
            assert!(e.downcast_ref::<StaysHere>().is_some(), "{provider:?}, {text}: the last look: {e:#}");
        }
    }

    // A list starts right under a heading or a rule at any number, and the picture in it is none of its code.
    for above in ["### After the change", "---"] {
        let text = format!("{above}\n3. Open the page:\n\n    ![x](<{shot}>)\n");
        let said = s.post(pr, &NewComment::general(&text), Before::Unread).unwrap().body;
        assert!(!said.contains(&at), "{provider:?}, {said}");
        let e = forge.update_comment(pr, first.id, &text).unwrap_err();
        assert!(e.downcast_ref::<StaysHere>().is_some(), "{provider:?}, {text}: the last look: {e:#}");
    }

    // A quote's path of a file that is not here is somebody else's words, which the host has already.
    let quote = "> ![x](/home/bob/shot.png) <img src=\"~/gone/b.png\">\n\nI see nothing.";
    assert_eq!(s.post(pr, &NewComment::general(quote), Before::Unread).unwrap().body, quote);
    forge.update_comment(pr, first.id, quote).unwrap();
    forge.update_pr_text(pr, None, Some(quote)).unwrap();
    publish(quote).unwrap();
    let git = Git::open(&work).unwrap();
    let takes = |before| Takes { cwd: &work, before };
    assert_eq!(kept_files::take_in(&git, "feat", quote, &takes(None)).unwrap(), quote);

    // What a description on the host has stops no other word of it, however it is written.
    let old = "<video><source src=\"/acme/x/a.mp4\"></video> ![a][s]\n\n[s]: /acme/x/a.png";
    let new = format!("More. {old}");
    assert_eq!(kept_files::take_in(&git, "feat", &new, &takes(Some(old))).unwrap(), new);

    // What is no picture of this computer goes out as it is written.
    let x = format!("{at}/x.png");
    std::fs::write(&x, b"\x89PNG").unwrap();
    let said = format!(
        "It is in {x}, [here](<{x}>), `![]({x})`, ![a](docs/gone.png), ![b](https://x.io/b.png), ![c](//x.io/c.png), \
         ![d](/uploads/12/d.png) \\![e]({x})\n\n```\n![]({x})\n<img src=\"{x}\">\n```"
    );
    assert_eq!(s.post(pr, &NewComment::general(&said), Before::Unread).unwrap().body, said);

    // What the host has by now stops no other word of it.
    let old = "![a](/acme/shop/raw/a.png)";
    fake.update_comment(pr, first.id, old).unwrap();
    fake.update_pr_text(pr, None, Some(old)).unwrap();
    forge.invalidate_pr(pr);
    s.rewrite(pr, first.id, old, &format!("{old} More.")).unwrap();
    forge.update_pr_text(pr, None, Some(&format!("{old} More."))).unwrap();
}
