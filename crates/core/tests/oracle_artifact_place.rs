//! Law: a description that names pictures and recordings by path or `artifact:N` keeps every byte
//! but their addresses through taking in, sending up and reading again. Each one read back is at
//! the place it was written, its address is the host's, and the same file has the same address
//! wherever it stands. A name that is no picture or recording, no file, or a path out of the
//! checkout and the temporary folder refuses the whole text: no artifact is filed and nothing is sent.
//!
//! Source: decided 2026-12-17: media can stand in the middle of a description,
//! also where an agent writes it with pictures in the middle; review round 1 of that change
//! (findings 1, 3, 4, 6 and 7).
//! Domain: paragraphs with words, fenced and inline code that holds a media line, web pictures,
//! files named plainly, with spaces in `<…>` and with a title, `artifact:N` of the branch's artifacts,
//! two files with the same bytes, and bad names: missing, a script named `.png`, a text file, an
//! artifact number past the list, `artifact:x`, a link out of the allowed folders.
//! Held apart: the window's drop (its own laws, `markdown::caret_split`), the host's own markdown.
//! Reference: `expected`, written from the law: the text cut at each address, the pieces outside
//! the addresses compared byte for byte, the addresses compared by the bytes of their files.
//! Production path: `kept_files::take_in` then `kept_files::send_local`, what `pr … description`
//! and `track --description-file` call, then `artifact_files::scan::scan` to read it back.
//! Prove it rejects: `the_reference_refuses_a_moved_picture_and_a_lost_byte`.

mod oracle;
mod support;

use std::path::PathBuf;

use murdock_core::artifact_files::scan::scan;
use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::review::kept_files;
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone)]
enum Piece {
    Words(u8),
    Fenced,
    Inline,
    Web(u8),
    /// One of `FILES`, by index, written plainly, in `<…>`, or with a title.
    File(usize, u8),
    /// One of the branch's artifacts, 1-based.
    Kept(usize),
    Bad(usize),
}

/// The files of the checkout a piece may name, and what each holds (`f0` and `f3` the same).
const FILES: [(&str, &str); 4] =
    [("f0.png", "zero"), ("f1.mp4", "one"), ("f 2.png", "two"), ("f3.png", "zero")];
/// The branch's artifacts before the text: `f1`'s bytes, then a picture of its own.
const ARTIFACTS: [(&str, &str); 2] = [("held.mp4", "one"), ("held.png", "held")];
const BAD: [&str; 6] = ["gone.png", "fake.png", "notes.txt", "artifact:9", "artifact:x", "link.png"];

fn piece() -> impl Strategy<Value = Piece> {
    prop_oneof![
        4 => any::<u8>().prop_map(Piece::Words),
        1 => Just(Piece::Fenced),
        1 => Just(Piece::Inline),
        1 => any::<u8>().prop_map(Piece::Web),
        4 => (0..FILES.len(), 0u8..3).prop_map(|(f, s)| Piece::File(f, s)),
        2 => (1..=ARTIFACTS.len()).prop_map(Piece::Kept),
        1 => (0..BAD.len()).prop_map(Piece::Bad),
    ]
}

fn write(p: &Piece) -> String {
    match p {
        Piece::Words(n) => format!("Words {n} — ünï, with *marks*."),
        Piece::Fenced => "```md\n![in code](f0.png)\n\n![still](artifact:1)\n```".into(),
        Piece::Inline => "Say `![x](f0.png)` to show one.".into(),
        Piece::Web(n) => format!("![web](https://example.com/{n}.png)"),
        Piece::File(f, 0) => format!("![file {f}](<{}>)", FILES[*f].0),
        Piece::File(f, 1) => format!("![file {f}](<{}> \"A title\")", FILES[*f].0),
        Piece::File(f, _) if !FILES[*f].0.contains(' ') => format!("![file {f}]({})", FILES[*f].0),
        Piece::File(f, _) => format!("![file {f}](<{}>)", FILES[*f].0),
        Piece::Kept(n) => format!("![artifact {n}](artifact:{n})"),
        Piece::Bad(b) => format!("![bad](<{}>)", BAD[*b]),
    }
}

/// What a named piece shows, by the bytes it holds; `None` for a piece whose address stays.
fn holds(p: &Piece) -> Option<&'static str> {
    match p {
        Piece::File(f, _) => Some(FILES[*f].1),
        Piece::Kept(n) => Some(ARTIFACTS[n - 1].1),
        _ => None,
    }
}

/// The text cut at each address the scan finds: the bytes between them, and the addresses.
fn cut(text: &str) -> (Vec<String>, Vec<String>) {
    let mut outside = Vec::new();
    let mut at = 0;
    let mut hrefs = Vec::new();
    for s in scan(text) {
        outside.push(text[at..s.href.start].to_string());
        hrefs.push(text[s.href.clone()].to_string());
        at = s.href.end;
    }
    outside.push(text[at..].to_string());
    (outside, hrefs)
}

/// The law, for an input and what production made of it.
fn expected(pieces: &[Piece], text: &str, made: &Result<String, String>) -> Result<(), String> {
    let bad = pieces.iter().any(|p| matches!(p, Piece::Bad(_)));
    let out = match (bad, made) {
        (true, Err(_)) => return Ok(()),
        (true, Ok(out)) => return Err(format!("a bad name was taken: {out}")),
        (false, Err(e)) => return Err(format!("refused a good text: {e}")),
        (false, Ok(out)) => out,
    };
    let (want_outside, want_hrefs) = cut(text);
    let (got_outside, got_hrefs) = cut(out);
    if want_outside != got_outside {
        return Err(format!("a byte outside an address changed:\n{text}\n---\n{out}"));
    }
    let shown: Vec<&Piece> =
        pieces.iter().filter(|p| matches!(p, Piece::Web(_) | Piece::File(..) | Piece::Kept(_))).collect();
    if shown.len() != got_hrefs.len() {
        return Err(format!("{} shown, {} read back", shown.len(), got_hrefs.len()));
    }
    for (i, p) in shown.iter().enumerate() {
        match holds(p) {
            None if got_hrefs[i] != want_hrefs[i] => return Err(format!("{p:?} moved: {}", got_hrefs[i])),
            None => {}
            Some(_) if !got_hrefs[i].starts_with("https://") => {
                return Err(format!("{p:?} not sent: {}", got_hrefs[i]));
            }
            Some(a) => {
                for (j, q) in shown.iter().enumerate() {
                    if let Some(b) = holds(q)
                        && (a == b) != (got_hrefs[i] == got_hrefs[j])
                    {
                        return Err(format!("{p:?} and {q:?}: {} and {}", got_hrefs[i], got_hrefs[j]));
                    }
                }
            }
        }
    }
    Ok(())
}

struct World {
    _tmp: tempfile::TempDir,
    _away: tempfile::TempDir,
    work: PathBuf,
    git: murdock_core::git::journal::Recording,
}

fn world() -> World {
    let (tmp, work, git) = repo();
    for (name, tag) in FILES {
        std::fs::write(work.join(name), bytes(name, tag)).unwrap();
    }
    std::fs::write(work.join("fake.png"), b"#!/bin/sh\necho no\n").unwrap();
    std::fs::write(work.join("notes.txt"), b"words").unwrap();
    let away = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let outside = away.path().join("outside.png");
    std::fs::write(&outside, bytes("outside.png", "outside")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, work.join("link.png")).unwrap();
    let held = tmp.path().join("held");
    std::fs::create_dir_all(&held).unwrap();
    for (name, tag) in ARTIFACTS {
        let file = held.join(name);
        std::fs::write(&file, bytes(name, tag)).unwrap();
        kept_files::add(&git, "main", &file, None, false).unwrap();
    }
    World { _tmp: tmp, _away: away, work, git }
}

fn place(w: &World, forge: &FakeForge, text: &str) -> Result<String, String> {
    let takes = kept_files::Takes { cwd: &w.work, before: None };
    let taken = kept_files::take_in(&w.git, "main", text, &takes).map_err(|e| format!("{e:#}"))?;
    kept_files::send_local(&w.git, forge, "main", &taken, &mut |_| {})
        .map(|s| s.text)
        .map_err(|e| format!("{e:#}"))
}

fn names(git: &murdock_core::git::journal::Recording) -> Vec<String> {
    kept_files::list(git, "main").unwrap().into_iter().map(|a| a.file).collect()
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 96, ..oracle::config() })]

    #[test]
    fn media_keeps_its_place_and_every_other_byte(pieces in prop::collection::vec(piece(), 1..10)) {
        let w = world();
        let text = pieces.iter().map(write).collect::<Vec<_>>().join("\n\n");
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        let before = names(&w.git);
        let made = place(&w, &forge, &text);
        if let Err(e) = expected(&pieces, &text, &made) {
            prop_assert!(false, "{e}");
        }
        if made.is_err() {
            prop_assert_eq!(names(&w.git), before, "a refused text files nothing");
            prop_assert_eq!(forge.calls("upload_picture"), 0, "a refused text sends nothing");
        }
    }
}

#[test]
fn the_reference_refuses_a_moved_picture_and_a_lost_byte() {
    let pieces = [Piece::Words(1), Piece::File(0, 2), Piece::Words(2), Piece::File(1, 2)];
    let text = pieces.iter().map(write).collect::<Vec<_>>().join("\n\n");
    let good = "Words 1 — ünï, with *marks*.\n\n![file 0](https://h/a.png)\n\nWords 2 — ünï, with *marks*.\n\n![file 1](https://h/b.mp4)";
    assert_eq!(expected(&pieces, &text, &Ok(good.into())), Ok(()));
    let moved = "Words 1 — ünï, with *marks*.\n\nWords 2 — ünï, with *marks*.\n\n![file 0](https://h/a.png)\n\n![file 1](https://h/b.mp4)";
    assert!(expected(&pieces, &text, &Ok(moved.into())).is_err());
    let lost = good.replace("*marks*.\n\n![file 0]", "*marks*.\n![file 0]");
    assert!(expected(&pieces, &text, &Ok(lost)).is_err());
    let same = good.replace("b.mp4", "a.png");
    assert!(expected(&pieces, &text, &Ok(same)).is_err(), "two files, one address");
    let bad = [Piece::Words(1), Piece::Bad(0)];
    assert!(expected(&bad, "x", &Ok("x".into())).is_err());
}
