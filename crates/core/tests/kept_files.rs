//! `review::kept_files` against a real repository and the fake host: an artifact is kept for good, a
//! description artifact is queued until its pull request exists, and sending the queue again after
//! any failure neither uploads nor writes a picture twice.

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::fake::opens;
use murdock_core::forge::{CreatePr, Forge, ProviderKind};
use murdock_core::review::kept_files;

mod support;
use support::*;

#[test]
fn a_queued_picture_goes_into_the_description_once() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat/shots"]);
    let shots = tempfile::tempdir().unwrap();
    let png = shots.path().join("after.png");
    std::fs::write(&png, b"pixels").unwrap();

    kept_files::add(&git, "feat/shots", &png, Some("kept here"), false).unwrap();
    kept_files::add(&git, "feat/shots", &png, Some("for [reviewers]"), true).unwrap();
    drop(shots);
    let all = kept_files::list(&git, "feat/shots").unwrap();
    assert_eq!(all.len(), 2, "the same file twice is two entries");
    assert!(!all[0].queued() && all[1].queued());
    assert!(kept_files::path(&git, &all[1]).unwrap().is_file(), "the bytes outlive the temp file");

    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let pr = forge
        .create_pr(&CreatePr {
            title: "Shots".into(),
            description: "Words.".into(),
            ..opens("feat/shots", "main")
        })
        .unwrap();
    let done = kept_files::publish(&git, &forge, "feat/shots", pr.id).unwrap();
    assert_eq!(done.sent.len(), 1);
    let text = forge.get_pr(pr.id).unwrap().description;
    assert!(text.starts_with("Words.\n\n![for reviewers](https://bitbucket.org/"), "{text}");

    let again = kept_files::publish(&git, &forge, "feat/shots", pr.id).unwrap();
    assert!(again.sent.is_empty(), "nothing is queued any more");
    assert_eq!(forge.get_pr(pr.id).unwrap().description, text);
    assert!(kept_files::list(&git, "feat/shots").unwrap().iter().all(|a| !a.queued()));
}

/// What was kept under the older name still shows, each file of it, and no reading writes there: the folder, the
/// file names and the form are written out here, so none of them can change by itself.
#[test]
fn what_was_kept_as_an_asset_still_shows_and_is_not_touched() {
    let (_t, work, git) = repo();
    let kept = git.git_common_dir().join("murdock");
    std::fs::create_dir_all(kept.join("assets")).unwrap();
    std::fs::create_dir_all(kept.join("attachments")).unwrap();
    // A stored file's name is the hash of what it holds.
    let named = |n: char, end: &str| format!("{}.{end}", n.to_string().repeat(64));
    let (png, html, table, run) =
        (named('1', "png"), named('2', "html"), named('3', "csv"), named('4', "mp4"));
    let files = [(&png, "\u{89}PNG"), (&html, "<p>Hi</p>"), (&table, "a,b"), (&run, "clip")];
    for (name, bytes) in files {
        std::fs::write(kept.join("attachments").join(name), bytes).unwrap();
    }
    let href = format!("file://{}", kept.join("attachments").join(&png).display());
    let lists = [
        (
            "feat%2Fold%7Eone",
            format!(
                r#"[
  {{"file":"{png}","name":"before.png","caption":"Before","added":"2026-11-02T10:00:00Z","describe":true,"uploaded":"https://x.io/b.png","pr":7,"head":"0123456789012345678901234567890123456789"}},
  {{"file":"{html}","name":"report.html","added":"2026-11-02T10:01:00Z","describe":false}},
  {{"file":"{table}","name":"timings.csv","added":"2026-11-02T10:02:00Z","describe":false}}
]"#
            ),
        ),
        (
            "main",
            format!(
                r#"[{{"file":"{run}","name":"run.mp4","added":"2026-11-03T10:00:00Z","describe":false}}]"#
            ),
        ),
    ];
    for (branch, text) in &lists {
        std::fs::write(kept.join(format!("assets/{branch}.json")), text).unwrap();
    }

    let names = |branch: &str| {
        let all = kept_files::list(&git, branch).unwrap();
        assert!(
            all.iter().all(|a| kept_files::path(&git, a).unwrap().is_file()),
            "{branch}: each has its file"
        );
        all.into_iter().map(|a| a.name).collect::<Vec<_>>()
    };
    assert_eq!(names("feat/old~one"), ["before.png", "report.html", "timings.csv"]);
    assert_eq!(names("main"), ["run.mp4"]);
    let first = &kept_files::list(&git, "feat/old~one").unwrap()[0];
    assert_eq!(kept_files::uses(&git, first, None), [kept_files::Use::Description(7)]);
    let shown = format!("Words.\n\n![Before]({href})");
    assert_eq!(
        kept_files::local_media(&git, "feat/old~one", &shown).unwrap().len(),
        1,
        "a description shows it"
    );
    for (branch, text) in &lists {
        assert_eq!(std::fs::read_to_string(kept.join(format!("assets/{branch}.json"))).unwrap(), *text);
    }

    // One more goes after them, and one taken off leaves the others and its file.
    let csv = work.join("more.csv");
    std::fs::write(&csv, "c,d").unwrap();
    kept_files::add(&git, "feat/old~one", &csv, None, false).unwrap();
    kept_files::remove(&git, "feat/old~one", "2").unwrap();
    assert_eq!(names("feat/old~one"), ["before.png", "timings.csv", "more.csv"]);
    assert_eq!(kept_files::list(&git, "feat/old~one").unwrap()[0], *first);
    for (name, bytes) in files {
        assert_eq!(std::fs::read_to_string(kept.join("attachments").join(name)).unwrap(), bytes);
    }
}

#[test]
fn branches_that_differ_only_in_punctuation_keep_their_own_lists() {
    let (_t, work, git) = repo();
    let png = work.join("a.png");
    std::fs::write(&png, b"pixels").unwrap();
    kept_files::add(&git, "a/b", &png, None, false).unwrap();
    assert!(kept_files::list(&git, "a~b").unwrap().is_empty());
    assert_eq!(kept_files::list(&git, "a/b").unwrap().len(), 1);
}

/// A local PR's pictures are inline pictures in its own description: one deleted from it before
/// the pull request is made never goes up, and both stay artifacts.
#[test]
fn a_local_prs_inline_pictures_go_up_only_while_the_description_holds_them() {
    use murdock_core::stack::{PrField, Store, pr_text, set_pr_text};
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat/local"]);
    std::fs::write(work.join("f.txt"), "x\n").unwrap();
    sh(&work, &["add", "f.txt"]);
    sh(&work, &["commit", "-qm", "Add f"]);
    let shots = tempfile::tempdir().unwrap();
    let (a, b) = (shots.path().join("kept.png"), shots.path().join("dropped.png"));
    std::fs::write(&a, png("kept")).unwrap();
    std::fs::write(&b, png("dropped")).unwrap();

    let (_, keep) = kept_files::attach_local(&git, "feat/local", &a, Some("kept")).unwrap();
    let (_, drop_line) = kept_files::attach_local(&git, "feat/local", &b, None).unwrap();
    kept_files::attach_to_local(&git, "feat/local", "main", &[keep.clone(), drop_line.clone()]).unwrap();
    let store = Store::load(&git).unwrap();
    let text = store.branches["feat/local"].description.clone().unwrap();
    assert!(text.contains(&keep) && text.contains(&drop_line), "{text}");
    assert_eq!(kept_files::local_media(&git, "feat/local", &text).unwrap().len(), 2);

    // The author deletes one in the description editor.
    set_pr_text(&git, "feat/local", "main", PrField::Description, &text.replace(&drop_line, "")).unwrap();
    let store = Store::load(&git).unwrap();
    let body = pr_text(&git, &store, "feat/local", Some("main")).unwrap().0.body;

    // What else is in the directory names nothing: a lock, a list that does not read.
    let dir = git.git_common_dir().join("murdock/assets");
    for stray in ["0.lock", "0.json", "~.lock", "~.json"] {
        std::fs::write(dir.join(stray), "").unwrap();
    }
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let sent = kept_files::send_local(&git, &forge, "feat/local", &body, &mut |_| {}).unwrap().text;
    assert!(!sent.contains("file://"), "{sent}");
    assert_eq!(sent.matches("https://bitbucket.org/").count(), 1, "{sent}");
    assert!(sent.contains("-kept.png"), "uploaded under the name it was added as: {sent}");
    assert_eq!(kept_files::list(&git, "feat/local").unwrap().len(), 2, "both stay as history");
    let all = kept_files::list(&git, "feat/local").unwrap();
    let uses = |a| kept_files::uses(&git, a, Some(&body));
    assert_eq!(uses(&all[0]), vec![kept_files::Use::LocalDescription], "the kept line is used");
    assert!(uses(&all[1]).is_empty(), "the deleted line's artifact stays, used nowhere");
}

/// Any file is an artifact; only a picture goes in a description, and an artifact leaves the list only
/// when someone removes it.
#[test]
fn any_file_is_an_artifact_only_a_picture_is_described_and_removal_is_by_hand() {
    let (_t, work, git) = repo();
    let dir = tempfile::tempdir().unwrap();
    let csv = dir.path().join("timings.csv");
    std::fs::write(&csv, "step,ms\nload,12\n").unwrap();
    let html = dir.path().join("report.html");
    std::fs::write(&html, "<p>hi</p>").unwrap();
    let _ = work;
    kept_files::add(&git, "main", &csv, Some("timings"), false).unwrap();
    kept_files::add(&git, "main", &html, None, false).unwrap();
    let err = kept_files::add(&git, "main", &csv, None, true).unwrap_err().to_string();
    assert!(err.contains("only a picture can go in a description") && err.contains("table"), "{err}");
    assert_eq!(kept_files::list(&git, "main").unwrap().len(), 2, "the refused one is not filed");

    let gone = kept_files::remove(&git, "main", "report.html").unwrap();
    assert_eq!(gone.name, "report.html");
    assert!(kept_files::path(&git, &gone).unwrap().is_file(), "the bytes stay in the store");
    assert!(kept_files::remove(&git, "main", "5").is_err());
    kept_files::remove(&git, "main", "1").unwrap();
    assert!(kept_files::list(&git, "main").unwrap().is_empty());
}

fn png(tag: &str) -> Vec<u8> {
    [&b"\x89PNG\r\n\x1a\n"[..], tag.as_bytes()].concat()
}

fn mp4(tag: &str) -> Vec<u8> {
    [&b"\0\0\0\x18ftypisom"[..], tag.as_bytes()].concat()
}

fn takes(cwd: &std::path::Path) -> kept_files::Takes<'_> {
    kept_files::Takes { cwd, before: None }
}

/// An agent's description names its media by file and by artifact number, in the middle of the
/// words. Taken in, each becomes the branch's artifact where it stands; sent up, each link becomes
/// the host's, every other byte is the agent's, and each file sent is noted on its artifact.
#[test]
fn media_an_agent_names_in_the_middle_goes_up_where_it_stands() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat/inline"]);
    std::fs::create_dir_all(work.join("shots")).unwrap();
    std::fs::write(work.join("shots/a before.png"), png("before")).unwrap();
    let run = work.join("run.mp4");
    std::fs::write(&run, mp4("frames")).unwrap();
    kept_files::add(&git, "feat/inline", &run, Some("a run"), false).unwrap();

    let text = "The list was slow — ünïcode too.\n\n![Before](<shots/a before.png> \"Before\")\n\nNow `![x](code.png)` it filters.\n\n![After](artifact:1)\n\nThat is all.\n";
    let taken = kept_files::take_in(&git, "feat/inline", text, &takes(&work)).unwrap();
    let again = kept_files::take_in(&git, "feat/inline", text, &takes(&work)).unwrap();
    assert_eq!(taken, again, "taking the same text in twice files nothing twice");
    assert_eq!(kept_files::list(&git, "feat/inline").unwrap().len(), 2);
    let outside = |t: &str| {
        let shown = murdock_core::artifact_files::scan::scan(t);
        let mut out = String::new();
        let mut at = 0;
        for s in shown {
            out.push_str(&t[at..s.href.start]);
            at = s.href.end;
        }
        out + &t[at..]
    };
    // `artifact:1` was written with no caption, so it takes its artifact's.
    let captioned = text.replace("(artifact:1)", "(artifact:1){: data-caption='a run' }");
    assert_eq!(outside(&taken), outside(&captioned), "only the addresses changed, and the caption came");

    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let sent = kept_files::send_local(&git, &forge, "feat/inline", &taken, &mut |_| {}).unwrap();
    assert_eq!(outside(&sent.text), outside(&captioned));
    let hrefs: Vec<String> = murdock_core::artifact_files::scan::scan(&sent.text)
        .iter()
        .map(|s| s.target(&sent.text).to_string())
        .collect();
    assert_eq!(hrefs.len(), 2);
    assert!(hrefs.iter().all(|h| h.starts_with("https://")), "{}", sent.text);
    assert!(hrefs[0].ends_with("before.png") && hrefs[1].ends_with("run.mp4"), "{}", sent.text);
    assert!(sent.text.contains("`![x](code.png)`"), "code is left alone");
    assert_eq!(sent.files.iter().filter(|f| f.new).count(), 2);

    kept_files::record_sent(&git, "feat/inline", 7, &sent.files).unwrap();
    for a in kept_files::list(&git, "feat/inline").unwrap() {
        assert_eq!(a.pr, Some(7));
        assert_eq!(kept_files::uses(&git, &a, Some(&sent.text)), vec![kept_files::Use::Description(7)]);
    }
    let published = kept_files::publish(&git, &forge, "feat/inline", 7).unwrap();
    assert!(published.sent.is_empty(), "nothing goes up twice");
    let resent = kept_files::send_local(&git, &forge, "feat/inline", &taken, &mut |_| {}).unwrap();
    assert!(resent.files.iter().all(|f| !f.new), "sent before, not again");
    assert_eq!(resent.text, sent.text);
}

/// A name that is no picture or recording, no file, outside the checkout, the temporary folder
/// and the artifact store, or a link out of them, refuses the whole text and files nothing.
#[test]
fn a_bad_name_refuses_the_whole_text_and_files_nothing() {
    let (_t, work, git) = repo();
    std::fs::write(work.join("good.png"), png("good")).unwrap();
    std::fs::write(work.join("fake.png"), b"#!/bin/sh\necho no").unwrap();
    std::fs::write(work.join("notes.txt"), b"words").unwrap();
    let cases = [
        ("gone.png", "no such file"),
        ("fake.png", "holds none"),
        ("notes.txt", "only a picture or a recording"),
        ("artifact:9", "has artifacts 1 to 0"),
        ("artifact:two", "artifact:?"),
        ("file:///etc/passwd", "no branch's artifact in the store"),
    ];
    for (name, says) in cases {
        let text = format!("A.\n\n![ok](good.png)\n\nB.\n\n![bad]({name})\n");
        let err = kept_files::take_in(&git, "main", &text, &takes(&work)).unwrap_err();
        assert!(format!("{err:#}").contains(says), "{name}: {err:#}");
        assert!(kept_files::list(&git, "main").unwrap().is_empty(), "{name}: nothing filed");
    }
    let store = murdock_core::review::attachments::Store::new(git.git_common_dir());
    let dotted = format!("file://{}/../../../../etc/passwd", store.dir().display());
    assert!(kept_files::local_media(&git, "main", &format!("![x]({dotted})")).unwrap().is_empty());
}

/// Out of the checkout by `..` or by a link: refused once both are followed.
#[cfg(unix)]
#[test]
fn a_path_out_of_the_checkout_by_dots_or_a_link_is_refused() {
    let (_t, work, git) = repo();
    let home = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let outside = home.path().join("outside.png");
    std::fs::write(&outside, png("outside")).unwrap();
    std::os::unix::fs::symlink(&outside, work.join("link.png")).unwrap();
    let up = "../".repeat(work.components().count()) + outside.to_str().unwrap().trim_start_matches('/');
    for name in ["link.png".to_string(), up] {
        let err = kept_files::take_in(&git, "main", &format!("![x](<{name}>)"), &takes(&work)).unwrap_err();
        assert!(format!("{err:#}").contains("outside this checkout"), "{name}: {err:#}");
    }
    assert!(kept_files::list(&git, "main").unwrap().is_empty());
}

/// A second upload that fails stops the text: nothing is written, the first is reported sent and
/// no artifact is called in the description; tried once more, the first is not sent again, the text
/// names both where they stood, and only then are they noted as in the description.
#[test]
fn a_failed_upload_writes_nothing_and_a_retry_sends_only_what_is_left() {
    let (_t, work, git) = repo();
    std::fs::write(work.join("a.png"), png("a")).unwrap();
    std::fs::write(work.join("b.mp4"), mp4("b")).unwrap();
    let text = "One.\n\n![a](a.png)\n\nTwo.\n\n![b](b.mp4)\n\nThree.";
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.fail_next("upload_picture", 2, "the host said no");
    let mut heard = Vec::new();
    let mut wrote = None;
    let err = kept_files::put_description(
        &git,
        &forge,
        "main",
        7,
        &takes(&work),
        text,
        &mut |f| heard.push(f.name.clone()),
        |t| {
            wrote = Some(t.to_string());
            Ok(())
        },
    )
    .unwrap_err();
    assert_eq!(wrote, None, "nothing written");
    assert_eq!(heard, ["a.png"], "the one sent is told as it went");
    assert!(format!("{err:#}").contains("on the host now: a.png"), "{err:#}");
    assert!(
        kept_files::list(&git, "main").unwrap().iter().all(|a| a.pr.is_none()),
        "none in a description yet"
    );

    let mut heard = Vec::new();
    let sent = kept_files::put_description(
        &git,
        &forge,
        "main",
        7,
        &takes(&work),
        text,
        &mut |f| heard.push((f.name.clone(), f.new)),
        |t| {
            wrote = Some(t.to_string());
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(heard, [("a.png".to_string(), false), ("b.mp4".to_string(), true)]);
    assert_eq!(forge.calls("upload_picture"), 3, "a once, b twice: the failure and the retry");
    assert_eq!(wrote.as_deref(), Some(sent.text.as_str()));
    let order: Vec<&str> = sent.text.split("\n\n").collect();
    assert_eq!(order[0], "One.");
    assert!(order[1].starts_with("![a](https://") && order[3].starts_with("![b](https://"), "{}", sent.text);
    assert_eq!((order[2], order[4]), ("Two.", "Three."));
    assert!(kept_files::list(&git, "main").unwrap().iter().all(|a| a.pr == Some(7)));
}

/// The same picture in a second description: sent once where its address lasts, and again where the
/// address may be signed and stop working. The fake host ends an address with the file's name.
#[test]
fn an_address_that_may_stop_working_is_not_used_again() {
    for (name, uploads) in [("a.png", 1), ("a?Expires=1.png", 2)] {
        let (_t, work, git) = repo();
        std::fs::write(work.join(name), png("a")).unwrap();
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        let text = format!("![a]({name})");
        for pr in [1, 2] {
            let takes = takes(&work);
            kept_files::put_description(&git, &forge, "main", pr, &takes, &text, &mut |_| {}, |_| Ok(()))
                .unwrap();
        }
        assert_eq!(forge.calls("upload_picture"), uploads, "{name}");
    }
}

/// A write the host refuses after the uploads leaves no artifact called in the description.
#[test]
fn a_refused_write_notes_nothing_as_in_the_description() {
    let (_t, work, git) = repo();
    std::fs::write(work.join("a.png"), png("a")).unwrap();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let err = kept_files::put_description(
        &git,
        &forge,
        "main",
        7,
        &takes(&work),
        "![a](a.png)",
        &mut |_| {},
        |_| anyhow::bail!("409: changed meanwhile"),
    )
    .unwrap_err();
    assert!(format!("{err:#}").contains("409"), "{err:#}");
    let all = kept_files::list(&git, "main").unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].pr, None);
    assert!(kept_files::uses(&git, &all[0], None).is_empty(), "{:?}", kept_files::uses(&git, &all[0], None));
}

/// An artifact's caption goes in with `artifact:N` and reaches each host in the form it draws.
#[test]
fn a_caption_goes_up_in_the_form_its_host_draws() {
    let (_t, work, git) = repo();
    let shot = work.join("shot.png");
    std::fs::write(&shot, png("shot")).unwrap();
    kept_files::add(&git, "main", &shot, Some("The list, after"), false).unwrap();
    let text = "Words.\n\n![after](artifact:1)\n\nMore.";
    for (kind, form) in [
        (ProviderKind::Bitbucket, "{: data-caption='The list, after' }\n\nMore."),
        (ProviderKind::GitHub, ")\\\n*The list, after*\n\nMore."),
        (ProviderKind::GitLab, ")\\\n*The list, after*\n\nMore."),
    ] {
        let forge = FakeForge::new(kind);
        let mut written = String::new();
        kept_files::put_description(&git, &forge, "main", 7, &takes(&work), text, &mut |_| {}, |t| {
            written = t.to_string();
            Ok(())
        })
        .unwrap();
        assert!(written.ends_with(form), "{kind:?}: {written}");
        let s = &murdock_core::artifact_files::scan::scan(&written)[0];
        assert_eq!(
            murdock_core::artifact_files::caption::read(&written, s).as_deref(),
            Some("The list, after")
        );
    }
}

/// `artifact add --describe --caption`: the caption the host shows is the same whether the pull
/// request was still local, its line written at once and sent at push, or already on the host.
#[test]
fn a_described_artifact_s_caption_reaches_the_host_from_a_local_pull_request_too() {
    use murdock_core::artifact_files::{caption, scan::scan};
    let read = |t: &str| scan(t).iter().map(|s| caption::read(t, s)).collect::<Vec<_>>();
    for kind in [ProviderKind::Bitbucket, ProviderKind::GitHub, ProviderKind::GitLab] {
        let (_t, work, git) = repo();
        let shot = work.join("shot.png");
        std::fs::write(&shot, png("shot")).unwrap();
        let forge = FakeForge::new(kind);

        let (_, line) = kept_files::attach_local(&git, "main", &shot, Some("The list, after")).unwrap();
        let local = caption::restyle(&format!("Words.\n\n{line}"), caption::Style::of(kind));
        let local = kept_files::send_local(&git, &forge, "main", &local, &mut |_| {}).unwrap().text;

        sh(&work, &["checkout", "-q", "-b", "pushed"]);
        kept_files::add(&git, "pushed", &shot, Some("The list, after"), true).unwrap();
        let pr = forge
            .create_pr(&CreatePr {
                title: "Shots".into(),
                description: "Words.".into(),
                ..opens("pushed", "main")
            })
            .unwrap();
        kept_files::publish(&git, &forge, "pushed", pr.id).unwrap();
        let pushed = forge.get_pr(pr.id).unwrap().description;

        assert_eq!(read(&local), [Some("The list, after".to_string())], "{kind:?} local: {local}");
        assert_eq!(read(&pushed), read(&local), "{kind:?}: {pushed} against {local}");
        let tail = |t: &str| t[t.find(")").unwrap()..].to_string();
        assert_eq!(tail(&pushed), tail(&local), "{kind:?}: one form either way");
        if kind != ProviderKind::Bitbucket {
            assert!(!local.contains("{:") && !pushed.contains("{:"), "{kind:?}: {local} / {pushed}");
        }
    }
}
