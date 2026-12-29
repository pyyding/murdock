//! Laws of the one route a description's media takes to a host (`kept_files::put_description`).
//!
//! a. Only the branch's own artifacts go up: a text that shows another branch's artifact or a private
//!    review's picture by its stored address is refused by `media_refused` and `send_local`, and
//!    nothing is sent; otherwise each distinct artifact of the branch it shows is sent once.
//! b. What the description held before stays byte for byte, whatever is named after it.
//! c. An upload that fails at file k: nothing is written, files 1 to k-1 were heard of as they
//!    went, none is noted as in the description, and the retry sends only k onwards and writes.
//! d. A recording takes the same route as a picture: the window's drop puts in the stored line
//!    (`attach_local`), and saving sends it up with the rest.
//!
//! Source: review round 2 of inline description media (findings 1 to 6), 2026-12-17.
//! Domain: a branch's own pictures and recordings, another branch's, a private review's, web
//! pictures, paths in the checkout, `artifact:N`; one to five files with the upload failing at each.
//! Held apart: the window's splice (`markdown::put_chunks`, its own tests), the host's markdown.
//! Reference: `uploaded_ok` and the plain statements of each law below.
//! Production path: `kept_files::take_in`, `media_refused`, `send_local`, `put_description`.
//! Prove it rejects: `the_reference_counts_a_foreign_file_as_foreign`.

mod oracle;
mod support;

use std::path::PathBuf;

use murdock_core::artifact_files::scan::scan;
use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::review::kept_files;
use proptest::prelude::*;
use support::*;

struct World {
    _tmp: tempfile::TempDir,
    work: PathBuf,
    git: murdock_core::git::journal::Recording,
    /// The stored addresses of `main`'s artifacts, of another branch's, and of a private review's.
    own: Vec<String>,
    other: Vec<String>,
    private: Vec<String>,
}

fn world() -> World {
    let (tmp, work, git) = repo();
    let held = tmp.path().join("held");
    std::fs::create_dir_all(&held).unwrap();
    let file = |branch: &str, name: &str| {
        let p = held.join(name);
        std::fs::write(&p, bytes(name, &format!("{branch}{name}"))).unwrap();
        let a = kept_files::add(&git, branch, &p, None, false).unwrap();
        kept_files::local_href(&git, &a).unwrap()
    };
    let own = vec![file("main", "a.png"), file("main", "b.mp4"), file("main", "c.png")];
    let other = vec![file("other", "d.png"), file("other", "e.mp4")];
    let store = murdock_core::review::attachments::Store::new(git.git_common_dir());
    let folder = store.dir().join("someone");
    std::fs::create_dir_all(&folder).unwrap();
    let private = ["f", "0"]
        .iter()
        .map(|c| {
            let p = folder.join(format!("{}.png", c.repeat(64)));
            std::fs::write(&p, bytes("p.png", c)).unwrap();
            format!("file://{}", p.display())
        })
        .collect();
    for (name, tag) in [("f0.png", "zero"), ("f1.mp4", "one")] {
        std::fs::write(work.join(name), bytes(name, tag)).unwrap();
    }
    World { _tmp: tmp, work, git, own, other, private }
}

fn forge() -> FakeForge {
    FakeForge::new(ProviderKind::Bitbucket)
}

fn hrefs(text: &str) -> Vec<String> {
    scan(text).into_iter().map(|s| s.target(text).to_string()).collect()
}

#[derive(Debug, Clone, Copy)]
enum Shown {
    Own(usize),
    Other(usize),
    Private(usize),
    Web,
}

fn shown() -> impl Strategy<Value = Shown> {
    prop_oneof![
        4 => (0usize..3).prop_map(Shown::Own),
        1 => (0usize..2).prop_map(Shown::Other),
        1 => (0usize..2).prop_map(Shown::Private),
        1 => Just(Shown::Web),
    ]
}

fn line(w: &World, s: Shown) -> String {
    match s {
        Shown::Own(i) => format!("![own]({})", w.own[i]),
        Shown::Other(i) => format!("![other]({})", w.other[i]),
        Shown::Private(i) => format!("![private]({})", w.private[i]),
        Shown::Web => "![web](https://example.com/w.png)".into(),
    }
}

/// Law a's reference: `None` when the text must be refused, else how many uploads it takes.
fn uploaded_ok(shown: &[Shown]) -> Option<usize> {
    if shown.iter().any(|s| matches!(s, Shown::Other(_) | Shown::Private(_))) {
        return None;
    }
    let mut own: Vec<usize> =
        shown.iter().filter_map(|s| if let Shown::Own(i) = s { Some(*i) } else { None }).collect();
    own.sort();
    own.dedup();
    Some(own.len())
}

#[derive(Debug, Clone)]
enum Added {
    Path(usize),
    Own(usize),
    Other(usize),
    Kept(usize),
    Web,
    Words(u8),
}

fn added() -> impl Strategy<Value = Added> {
    prop_oneof![
        1 => (0usize..2).prop_map(Added::Path),
        1 => (0usize..3).prop_map(Added::Own),
        1 => (0usize..2).prop_map(Added::Other),
        2 => (1usize..=3).prop_map(Added::Kept),
        1 => Just(Added::Web),
        2 => any::<u8>().prop_map(Added::Words),
    ]
}

const PATHS: [&str; 2] = ["f0.png", "f1.mp4"];

fn added_line(w: &World, a: &Added) -> String {
    match a {
        Added::Path(i) => format!("![path]({})", PATHS[*i]),
        Added::Own(i) => format!("![own]({})", w.own[*i]),
        Added::Other(i) => format!("![other]({})", w.other[*i]),
        Added::Kept(n) => format!("![artifact](artifact:{n})"),
        Added::Web => "![web](https://example.com/w.png)".into(),
        Added::Words(n) => format!("Words {n}."),
    }
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 64, ..oracle::config() })]

    #[test]
    fn only_the_branch_s_own_artifacts_go_up(picked in prop::collection::vec(shown(), 1..7)) {
        let w = world();
        let text = picked.iter().map(|s| line(&w, *s)).collect::<Vec<_>>().join("\n\n");
        let f = forge();
        let refused = kept_files::media_refused(&w.git, &f, "main", &text).unwrap();
        let sent = kept_files::send_local(&w.git, &f, "main", &text, &mut |_| {});
        match uploaded_ok(&picked) {
            None => {
                prop_assert!(refused.is_some(), "media_refused took {text}");
                prop_assert!(sent.is_err(), "send_local took {text}");
                prop_assert_eq!(f.calls("upload_picture"), 0, "a refused text sends nothing");
            }
            Some(n) => {
                prop_assert_eq!(refused, None);
                let sent = sent.unwrap();
                prop_assert_eq!(f.calls("upload_picture"), n);
                prop_assert_eq!(sent.files.len(), n);
                for h in hrefs(&sent.text) {
                    prop_assert!(h.starts_with("https://"), "left behind: {h}");
                }
            }
        }
    }

    #[test]
    fn what_was_there_stays_byte_for_byte(
        kept in prop::collection::vec(added(), 0..4),
        more in prop::collection::vec(added(), 0..4),
    ) {
        let w = world();
        let lines = |all: &[Added]| all.iter().map(|a| added_line(&w, a)).collect::<Vec<_>>().join("\n\n");
        let before = lines(&kept);
        let text = [before.clone(), lines(&more)].join("\n\n");
        let takes = kept_files::Takes { cwd: &w.work, before: Some(&before) };
        let out = kept_files::take_in(&w.git, "main", &text, &takes).unwrap();
        prop_assert!(out.starts_with(&before), "what was there changed:\n{before}\n---\n{out}");
    }

    #[test]
    fn a_failed_upload_writes_nothing_and_the_retry_sends_the_rest(
        kinds in prop::collection::vec(any::<bool>(), 1..6),
        fail in 0usize..6,
    ) {
        let w = world();
        let k = fail % kinds.len() + 1;
        let files: Vec<String> = kinds
            .iter()
            .enumerate()
            .map(|(i, mp4)| {
                let name = format!("n{i}.{}", if *mp4 { "mp4" } else { "png" });
                std::fs::write(w.work.join(&name), bytes(&name, &format!("new{i}"))).unwrap();
                name
            })
            .collect();
        let text = files.iter().map(|f| format!("![{f}]({f})")).collect::<Vec<_>>().join("\n\nWords.\n\n");
        let f = forge();
        f.fail_next("upload_picture", k, "the host said no");
        let takes = kept_files::Takes { cwd: &w.work, before: None };
        let mut heard = Vec::new();
        let mut wrote = false;
        let err = kept_files::put_description(&w.git, &f, "main", 7, &takes, &text, &mut |s| heard.push(s.name.clone()), |_| {
            wrote = true;
            Ok(())
        })
        .unwrap_err();
        prop_assert!(!wrote, "a text was written after a failed upload");
        prop_assert_eq!(&heard, &files[..k - 1].to_vec());
        for name in &heard {
            prop_assert!(format!("{err:#}").contains(name.as_str()), "{name} not named: {err:#}");
        }
        prop_assert!(kept_files::list(&w.git, "main").unwrap().iter().all(|a| a.pr.is_none()), "noted before written");
        let mut again = Vec::new();
        let mut written = String::new();
        kept_files::put_description(&w.git, &f, "main", 7, &takes, &text, &mut |s| again.push((s.name.clone(), s.new)), |t| {
            written = t.to_string();
            Ok(())
        })
        .unwrap();
        let want: Vec<(String, bool)> = files.iter().enumerate().map(|(i, n)| (n.clone(), i + 1 >= k)).collect();
        prop_assert_eq!(again, want);
        prop_assert_eq!(f.calls("upload_picture"), files.len() + 1);
        prop_assert!(hrefs(&written).iter().all(|h| h.starts_with("https://")));
        let noted = kept_files::list(&w.git, "main").unwrap().into_iter().filter(|a| a.pr == Some(7)).count();
        prop_assert_eq!(noted, files.len(), "each file noted once written");
    }

    #[test]
    fn a_dropped_recording_goes_up_with_the_text_on_save(at in 0usize..4, mp4_first in any::<bool>()) {
        let w = world();
        let (first, second) = if mp4_first { ("f1.mp4", "f0.png") } else { ("f0.png", "f1.mp4") };
        let mut parts: Vec<String> = (0..3).map(|n| format!("Paragraph {n}.")).collect();
        let lines: Vec<String> = [first, second]
            .iter()
            .map(|n| kept_files::attach_local(&w.git, "main", &w.work.join(n), None).unwrap().1)
            .collect();
        for (i, l) in lines.iter().enumerate() {
            parts.insert(at.min(3) + i, l.clone());
        }
        let text = parts.join("\n\n");
        let f = forge();
        let takes = kept_files::Takes { cwd: &w.work, before: None };
        let sent = kept_files::put_description(&w.git, &f, "main", 7, &takes, &text, &mut |_| {}, |_| Ok(())).unwrap();
        prop_assert_eq!(f.calls("upload_picture"), 2);
        let got = hrefs(&sent.text);
        prop_assert_eq!(got.len(), 2);
        prop_assert!(got.iter().all(|h| h.starts_with("https://")));
        let mp4 = scan(&sent.text).into_iter().find(|s| s.target(&sent.text).ends_with(".mp4"));
        prop_assert!(mp4.is_some(), "the recording's address lost its name: {}", sent.text);
        let mut back: Vec<String> = sent.text.split("\n\n").map(str::to_string).collect();
        back.retain(|p| p.starts_with("Paragraph"));
        prop_assert_eq!(back, (0..3).map(|n| format!("Paragraph {n}.")).collect::<Vec<_>>());
    }
}

#[test]
fn the_reference_counts_a_foreign_file_as_foreign() {
    assert_eq!(uploaded_ok(&[Shown::Own(0), Shown::Own(0), Shown::Own(2)]), Some(2));
    assert_eq!(uploaded_ok(&[Shown::Own(0), Shown::Private(1)]), None);
    assert_eq!(uploaded_ok(&[Shown::Web, Shown::Other(0)]), None);
    assert_eq!(uploaded_ok(&[Shown::Web]), Some(0));
}
