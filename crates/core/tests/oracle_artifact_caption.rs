//! Law: a caption set on a picture alone on its line reads back as it was given, one line with its
//! spaces run together, in the form its host shows (Bitbucket's `data-caption`, with `& < > "` by
//! name, or the line under it), never a title; and nothing else of the description changes: every
//! picture keeps its address, every other picture keeps its caption, and taking the caption away
//! again gives back the text it was put on, byte for byte. A picture among words takes none.
//! A caption is markdown: setting it from the editor keeps its markdown, and setting a caption
//! already there back to what it was gives back the text. A caption line is a paragraph of its own.
//! Moving every caption to another host's form keeps every caption's markdown, takes Bitbucket's
//! attributes off for GitHub and GitLab, and host to local and back gives the same text. Editing
//! words elsewhere, or moving the picture, keeps its caption.
//!
//! Source: decided 2026-12-17: a picture in a description can have a caption, as Bitbucket has them,
//! and an agent can give it one.
//! Domain: descriptions of words, fenced code holding a picture, pictures written plainly, in
//! `<…>`, with Bitbucket's `{: … }`, with a title, `<img>` tags, GitLab's `{width=…}`, alone on a
//! line or among words,
//! pictures on lines next to each other; captions of markdown and HTML punctuation, entities,
//! quotes, backslashes, letters past ASCII and runs of spaces; every host's style.
//! Held apart: how a host's page draws its form (docs/hosts.md, "Captions").
//! Reference: `normal`, written here from the law (one line, spaces run together, empty is none).
//! Production path: `artifact_files::caption::{set, read, source, restyle}` over `artifact_files::scan::scan`.
//! The readers of core, the desktop and the phone agree on `testdata/captions/corpus.json`.
//! Prove it rejects: `the_reference_runs_spaces_together_and_calls_empty_none`.

mod oracle;

use murdock_core::artifact_files::caption::{self, Form, Style};
use murdock_core::artifact_files::scan::{Shown, scan};
use murdock_core::forge::ProviderKind;
use proptest::prelude::*;

#[derive(Debug, Clone)]
enum Piece {
    Words(u8),
    Fenced,
    Plain(u8),
    Bracketed(u8),
    Sized(u8),
    Titled(u8),
    Tag(u8),
    /// GitLab's sized upload.
    GitLab(u8),
    Inline(u8),
    /// Two pictures on lines next to each other.
    Pair(u8),
    /// Pictures that already carry a caption with markup, in each host's form.
    CapAttr(u8),
    CapLine(u8),
    CapGitLab(u8),
    CapTag(u8),
    /// A picture with words straight under it.
    NextWords(u8),
}

fn piece() -> impl Strategy<Value = Piece> {
    prop_oneof![
        3 => any::<u8>().prop_map(Piece::Words),
        1 => Just(Piece::Fenced),
        2 => any::<u8>().prop_map(Piece::Plain),
        1 => any::<u8>().prop_map(Piece::Bracketed),
        2 => any::<u8>().prop_map(Piece::Sized),
        1 => any::<u8>().prop_map(Piece::Titled),
        1 => any::<u8>().prop_map(Piece::Tag),
        1 => any::<u8>().prop_map(Piece::GitLab),
        1 => any::<u8>().prop_map(Piece::Inline),
        1 => any::<u8>().prop_map(Piece::Pair),
        2 => any::<u8>().prop_map(Piece::CapAttr),
        2 => any::<u8>().prop_map(Piece::CapLine),
        1 => any::<u8>().prop_map(Piece::CapGitLab),
        1 => any::<u8>().prop_map(Piece::CapTag),
        1 => any::<u8>().prop_map(Piece::NextWords),
    ]
}

fn write(p: &Piece) -> String {
    match p {
        Piece::Words(n) => format!("Words {n} *with* marks."),
        Piece::Fenced => "```md\n![in code](f.png)\\\n*not one*\n```".into(),
        Piece::Plain(n) => format!("![plain {n}](https://h/{n}.png)"),
        Piece::Bracketed(n) => format!("![b {n}](<shots/a {n}.png>)"),
        Piece::Sized(n) => format!("![s {n}](https://h/{n}.png){{: data-width='50' data-layout='center' }}"),
        Piece::Titled(n) => format!("![t {n}](https://h/{n}.png \"Old \\\"title\\\" {n}\")"),
        Piece::Tag(n) => format!("<img src=\"https://h/{n}.png\" width=\"300\">"),
        Piece::GitLab(n) => format!("![image](/uploads/{n}/a.png){{width=600 height=338}}"),
        Piece::Inline(n) => format!("See ![i {n}](https://h/{n}.png) here."),
        Piece::Pair(n) => format!("![p {n}](https://h/{n}a.png)\n![q {n}](https://h/{n}b.mp4)"),
        Piece::CapAttr(n) => format!(
            "![c {n}](https://h/{n}c.png){{: data-width='50' data-caption='the **old** list {n} &amp; [doc](https://x)' }}"
        ),
        Piece::CapLine(n) => {
            format!("![l {n}](https://h/{n}l.png)\\\n*See [the docs](https://x/{n}) and `code`*")
        }
        Piece::CapGitLab(n) => format!("![image](/uploads/{n}/c.png){{width=600}}\\\n*a **bold** one {n}*"),
        Piece::CapTag(n) => format!("<img src=\"https://h/{n}t.png\" width=\"300\">\\\n*tag {n}*"),
        Piece::NextWords(n) => format!("![w {n}](https://h/{n}w.png)\nThe list {n} now sorts by date."),
    }
}

/// A caption as it is given: plain words, as `artifact add --caption` takes them, or markdown, as the
/// editor takes it, with the plain words it shows.
#[derive(Debug, Clone)]
enum Given {
    Words(String),
    Markdown(&'static str, &'static str),
}

fn given() -> impl Strategy<Value = Given> {
    prop_oneof![
        3 => words().prop_map(Given::Words),
        1 => prop::sample::select(vec![
            ("See [the docs](https://x/d) and **this**", "See the docs and this"),
            ("**bold** start", "bold start"),
            ("ends in **bold**", "ends in bold"),
            ("a `code` b", "a code b"),
            ("x & y's \"q\" > z", "x & y's \"q\" > z"),
            ("a_b snake", "a_b snake"),
            ("*all*", "all"),
        ])
        .prop_map(|(md, plain)| Given::Markdown(md, plain)),
    ]
}

fn words() -> impl Strategy<Value = String> {
    let chars = prop_oneof![
        6 => prop::char::range('a', 'z'),
        2 => Just(' '),
        1 => Just('\n'),
        4 => prop::sample::select(
            "*_\\`'\"&<>[](){}!|#~-+.:;=/".chars().collect::<Vec<_>>()
        ),
        1 => prop::sample::select(vec!['ü', 'é', '—', '日', '\u{200c}']),
    ];
    prop_oneof![
        5 => prop::collection::vec(chars, 0..24).prop_map(|c| c.into_iter().collect()),
        1 => prop::sample::select(vec![
            "&#38; &amp; &lt;".to_string(),
            "*bold*".into(),
            "a\\".into(),
            "  ".into(),
            "data-caption='x'".into(),
        ]),
    ]
}

/// The law's caption: one line, its spaces run together; nothing is none.
fn normal(c: &str) -> Option<String> {
    Some(c.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|c| !c.is_empty())
}

fn style() -> impl Strategy<Value = Style> {
    prop::sample::select(vec![
        ProviderKind::Bitbucket,
        ProviderKind::GitHub,
        ProviderKind::GitLab,
        ProviderKind::Local,
    ])
    .prop_map(Style::of)
}

fn read_all(text: &str) -> Vec<(String, Option<String>)> {
    scan(text).iter().map(|s| (s.target(text).to_string(), caption::read(text, s))).collect()
}

/// Every picture's caption as markdown, which moving between forms must keep.
fn sources(text: &str) -> Vec<Option<String>> {
    scan(text).iter().map(|s| caption::source(text, s).map(|c| caption::normal(&c))).collect()
}

/// The form a caption set on `s` must take for `style` (the module's rule, stated here).
fn form(text: &str, s: &murdock_core::artifact_files::scan::Shown, style: Style) -> Form {
    let picture = &text[s.whole.clone()];
    let gitlab = picture.ends_with('}') && !picture.contains("{:");
    match (style, picture.starts_with("![") && !gitlab) {
        (Style::Attr, true) => Form::Attr,
        _ => Form::Line,
    }
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 512, ..oracle::config() })]

    #[test]
    fn a_caption_reads_back_as_written_and_leaves_the_rest(
        pieces in prop::collection::vec(piece(), 1..7),
        pick in any::<prop::sample::Index>(),
        given in given(),
        style in style(),
        edit in any::<u8>(),
    ) {
        let text = pieces.iter().map(write).collect::<Vec<_>>().join("\n\n");
        let before = read_all(&text);
        prop_assume!(!before.is_empty());
        let k = pick.index(before.len());
        let s = scan(&text)[k].clone();
        let (md, want) = match &given {
            Given::Words(w) => (caption::words(w), normal(w)),
            Given::Markdown(md, plain) => (md.to_string(), Some(plain.to_string())),
        };
        let out = caption::set(&text, &s, style, &md);
        let after = read_all(&out);
        prop_assert_eq!(after.len(), before.len(), "a picture came or went:\n{}\n---\n{}", text, out);
        for (i, ((h0, c0), (h1, c1))) in before.iter().zip(&after).enumerate() {
            prop_assert_eq!(h0, h1, "picture {} moved:\n{}", i, out);
            if i != k {
                prop_assert_eq!(c0, c1, "picture {}'s caption changed:\n{}", i, out);
            }
        }
        let got = &after[k].1;
        if !s.alone {
            // A picture among words shows no caption on any host: nothing is written.
            prop_assert_eq!(&out, &text);
            return Ok(());
        }
        prop_assert_eq!(got, &want, "read back:\n{}", out);
        let s1 = scan(&out)[k].clone();
        prop_assert_eq!(caption::source(&out, &s1), normal(&md), "its markdown:\n{}", out);
        if got.is_some() {
            // The form the host shows, never a title shown only on hover.
            let c = caption::find(&out, &s1).unwrap();
            prop_assert_eq!(c.form, form(&out, &s1, style), "{}", out);
            prop_assert!(!out[s1.whole.clone()].contains(" \"Old"), "the title stayed: {}", out);
            if c.form == Form::Attr {
                let value = &out[c.text.clone()];
                for numeric in ["&#38;", "&#60;", "&#62;", "&#34;"] {
                    prop_assert!(!value.contains(numeric), "Bitbucket writes {} by name: {}", numeric, value);
                }
            }
        }
        let titled = text[s.whole.clone()].contains(" \"Old");
        let line_end = s.whole.end + text[s.whole.end..].find('\n').unwrap_or(text.len() - s.whole.end);
        let words_under = text[line_end..].lines().nth(1).is_some_and(|l| !l.trim().is_empty());
        if before[k].1.is_none() && !titled && !words_under {
            let gone = caption::set(&out, &s1, style, "");
            prop_assert_eq!(&gone, &text, "taking the caption away left a trace");
        }
        // A caption already there, set back to what it was, gives back the text, in its own form.
        if let Some(old) = caption::source(&text, &s).filter(|_| !titled) {
            let own = match caption::find(&text, &s).unwrap().form {
                Form::Attr => Style::Attr,
                Form::Line => Style::Line,
            };
            prop_assert_eq!(caption::set(&out, &s1, own, &old), text.clone(), "set back:\n{}", out);
        }
        // Words straight under a caption line are a paragraph of their own.
        if got.is_some() && caption::find(&out, &s1).unwrap().form == Form::Line {
            let end = extent(&out, &s1).end;
            let next = out[end..].strip_prefix('\n').and_then(|r| r.lines().next());
            prop_assert!(next.is_none_or(|l| l.trim().is_empty()), "the caption runs into the next line:\n{}", out);
        }
        for other in [Style::Attr, Style::Line] {
            let moved = caption::restyle(&out, other);
            prop_assert_eq!(read_all(&moved), after.clone(), "restyled to {:?}:\n{}", other, moved);
            prop_assert_eq!(sources(&moved), sources(&out), "restyled to {:?} lost markdown:\n{}", other, moved);
        }
        // To GitHub or GitLab, no Bitbucket attributes; host to local and back gives the same text.
        let gh = caption::restyle(&out, Style::Line);
        prop_assert!(scan(&gh).iter().all(|s| !gh[s.whole.clone()].contains("{:")), "Bitbucket's attributes reached a host that prints them:\n{}", gh);
        prop_assert_eq!(caption::restyle(&caption::restyle(&gh, Style::Attr), Style::Line), gh.clone());
        let bb = caption::restyle(&out, Style::Attr);
        prop_assert_eq!(caption::restyle(&bb, Style::Attr), bb.clone(), "a text already in the host's form stays");
        // Words edited elsewhere leave every caption.
        let words = format!("Words {} *with* marks.", edit);
        if let Some(at) = out.find("Words ") {
            let end = at + out[at..].find('.').unwrap() + 1;
            let edited = format!("{}{}{}", &out[..at], words.replace("marks", "other marks"), &out[end..]);
            prop_assert_eq!(read_all(&edited), after.clone(), "editing words moved a caption:\n{}", edited);
        }
        // A picture moved with its caption takes it along.
        let ext = extent(&out, &s1);
        let line_start = out[..ext.start].rfind('\n').map_or(0, |i| i + 1);
        let line_end = ext.end + out[ext.end..].find('\n').unwrap_or(out.len() - ext.end);
        if out[line_start..ext.start].trim().is_empty() {
            let picture = out[line_start..line_end].to_string();
            let rest = format!("{}{}", &out[..line_start], &out[line_end..]);
            let moved = format!("{}\n\n{}", rest.trim_end(), picture);
            let found = read_all(&moved).into_iter().rfind(|(h, _)| *h == after[k].0);
            prop_assert_eq!(found.map(|(_, c)| c), Some(got.clone()), "moved:\n{}", moved);
        }
    }
}

/// The picture `s` with its caption: where it starts, and where the caption line under it ends.
fn extent(text: &str, s: &Shown) -> std::ops::Range<usize> {
    let under = caption::find(text, s).filter(|c| c.form == Form::Line);
    s.whole.start..under.map_or(s.whole.end, |c| c.whole.end)
}

#[test]
fn the_reference_runs_spaces_together_and_calls_empty_none() {
    assert_eq!(normal("  a \n b "), Some("a b".into()));
    assert_eq!(normal(" \n "), None);
    let text = "![a](x.png)";
    let out = caption::set(text, &scan(text)[0], Style::Line, &caption::words("two  words"));
    assert_ne!(caption::read(&out, &scan(&out)[0]), Some("two  words".into()), "spaces run together");
}
