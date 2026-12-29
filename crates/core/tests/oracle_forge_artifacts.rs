mod oracle;

use murdock_core::forge::Comment;
use murdock_core::forge::artifacts::{
    Kind, NewArtifact, comment_text, from_comment, from_comments, kept_as, reading, talk,
};
use murdock_core::forge::fake::opens;
use proptest::prelude::*;

fn said(id: u64, text: String) -> Comment {
    Comment {
        id,
        author: "me".into(),
        author_is_me: true,
        body: text.clone(),
        body_raw: Some(text),
        created_on: "2026-12-16T10:00:00Z".into(),
        ..Default::default()
    }
}

fn name() -> impl Strategy<Value = String> {
    let edge = prop_oneof![
        proptest::char::range('a', 'z'),
        proptest::char::range('A', 'Z'),
        proptest::char::range('0', '9'),
        Just('é'),
        Just('ж'),
        Just('名'),
    ];
    let inner = prop_oneof![edge.clone(), Just(' '), Just('.'), Just('-'), Just('_'), Just('\u{0301}')];
    (edge.clone(), proptest::collection::vec(inner, 0..20), edge)
        .prop_map(|(a, mid, z)| std::iter::once(a).chain(mid).chain(std::iter::once(z)).collect::<String>())
        .prop_filter("not all digits", |n| !n.chars().all(|c| c.is_ascii_digit()))
}

fn words() -> impl Strategy<Value = String> {
    let line = prop_oneof![
        Just(String::new()),
        "[a-z `_*#|-]{0,30}",
        Just("_Murdock artifact `x` · abc1234_".to_string()),
        Just("**Artifact · x**".to_string()),
        Just("[Open the page](https://x.test/a.html)".to_string()),
        Just("```".to_string()),
    ];
    proptest::collection::vec(line, 0..8).prop_map(|l| l.join("\n"))
}

fn commit() -> impl Strategy<Value = Option<String>> {
    proptest::option::of("[0-9a-f]{7,40}")
}

fn escaped(text: &str) -> String {
    let (rest, last) = text.rsplit_once('\n').unwrap();
    format!("{rest}\n{}", last.replace('_', "\\_").replace('`', "\\`"))
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn an_artifact_in_a_comment_reads_back_as_it_was_put_up(
        name in name(),
        body in words(),
        commit in commit(),
        bitbucket in any::<bool>(),
        id in 1u64..10_000,
    ) {
        let a = NewArtifact { name: name.clone(), kind: Kind::Markdown, body: body.clone(), commit: commit.clone() };
        let text = comment_text(&a, None);
        let text = if bitbucket { escaped(&text) } else { text };
        let got = from_comment(&said(id, text)).expect("an artifact's comment is one");
        prop_assert_eq!(got.name, name);
        prop_assert_eq!(got.kind, Kind::Markdown);
        prop_assert_eq!(got.commit, commit);
        prop_assert_eq!(got.body, body.trim().to_string());
        prop_assert_eq!(got.comment, Some(id));
    }

    #[test]
    fn nothing_else_in_a_conversation_reads_as_an_artifact(
        texts in proptest::collection::vec(words(), 1..6),
        name in name(),
        how in 0usize..4,
    ) {
        // What people say, however much it looks like one, but not ending in the marker…
        let ordinary: Vec<Comment> =
            texts.iter().enumerate().map(|(i, t)| said(i as u64 + 1, format!("{t}\nthanks"))).collect();
        prop_assert!(from_comments(&ordinary).is_empty());
        // …and an artifact's own text where it is not a comment on the change as a whole.
        let a = NewArtifact { name, kind: Kind::Markdown, body: "x".into(), commit: None };
        let mut c = said(99, comment_text(&a, None));
        match how {
            0 => c.parent = Some(1),
            1 => c.deleted = true,
            2 => c.pending = true,
            _ => c.inline = Some(murdock_core::forge::InlineAnchor::line("a.rs", Some(1), None)),
        }
        prop_assert!(from_comment(&c).is_none());
    }

    #[test]
    fn a_comment_names_its_page_or_holds_its_text(
        name in name(),
        words in proptest::collection::vec("[a-z]{4,9}", 1..5),
        page in prop_oneof![
            "https://[a-z]{3,8}\\.test/[a-z]{1,8}\\.html",
            // An attachment has no address: the comment says its name in words.
            "attachment:[A-Za-z0-9_-]{1,20}-[0-9a-f]{32}\\.html",
        ],
        commit in commit(),
        bitbucket in any::<bool>(),
    ) {
        let body = words.iter().map(|w| format!("<p>{w}</p>")).collect::<String>();
        let a = NewArtifact { name: name.clone(), kind: Kind::Html, body, commit: commit.clone() };
        // The page's text is in the comment only where no file could go up.
        let alone = from_comment(&said(7, comment_text(&a, None))).expect("its text alone is one");
        prop_assert_eq!(alone.page, None);
        let text = comment_text(&a, Some(&page));
        prop_assert!(!text.contains("](attachment:"), "{}", text);
        let text = match page.starts_with("attachment:") && bitbucket {
            true => text.replace('_', "\\_").replace('`', "\\`"),
            false => text,
        };
        let got = from_comment(&said(7, text)).expect("a page's comment is one");
        prop_assert_eq!(got.name, name);
        prop_assert_eq!(got.kind, Kind::Html);
        prop_assert_eq!(got.page, Some(page));
        prop_assert_eq!(got.commit, commit);
        prop_assert_eq!(got.body, "");
        for w in &words {
            prop_assert!(alone.body.contains(w.as_str()));
        }
    }

    /// What only keeps an artifact is no talk, and nothing else is left out of it.
    #[test]
    fn an_artifact_is_talked_about_once_somebody_answers_it(
        roots in proptest::collection::vec((any::<bool>(), 0usize..4), 0..6),
        order in any::<prop::sample::Index>(),
    ) {
        let made = NewArtifact { name: "Perf".into(), kind: Kind::Markdown, body: "Fast".into(), commit: None };
        let (mut all, mut talked) = (Vec::new(), Vec::new());
        for (n, (artifact, answers)) in roots.iter().enumerate() {
            let root = 100 * (n as u64 + 1);
            let first = if *artifact { comment_text(&made, None) } else { "Why?".into() };
            all.push(said(root, first));
            // Each answers the one before it.
            all.extend((1..=*answers as u64).map(|k| Comment { parent: Some(root + k - 1), ..said(root + k, "So".into()) }));
            if !artifact || *answers > 0 {
                talked.extend(root..=root + *answers as u64);
            }
        }
        if !all.is_empty() {
            let by = order.index(all.len());
            all.rotate_left(by);
        }
        // Each listed under a name of its own, and what is in no list stays in the talk.
        let kept = kept_as(&all.iter().filter_map(from_comment).collect::<Vec<_>>());
        let every: Vec<&Comment> = all.iter().collect();
        prop_assert_eq!(talk(&every, &Default::default()).len(), all.len());
        let mut got: Vec<u64> = talk(&every, &kept).iter().map(|c| c.id).collect();
        got.sort();
        prop_assert_eq!(got, talked);
    }

    #[test]
    fn publishing_and_removing_touch_only_my_own(
        ops in proptest::collection::vec((0usize..3, 0usize..3), 1..10),
    ) {
        use murdock_core::forge::{CreatePr, Forge as _, ProviderKind, fake::FakeForge};
        use murdock_core::forge::artifacts::{self, mine_named};
        const NAMES: [&str; 3] = ["Perf", "Chart", "Notes"];
        let f = FakeForge::new(ProviderKind::Bitbucket);
        let pr = f
            .create_pr(&CreatePr { title: "A".into(), ..opens("a", "main") })
            .unwrap()
            .id;
        let dir = tempfile::tempdir().unwrap();
        for (i, (op, n)) in ops.iter().enumerate() {
            let name = NAMES[*n];
            let before: Vec<Comment> = f.comments_of(pr).into_iter().filter(|c| !c.author_is_me).collect();
            match op {
                0 => {
                    let text = comment_text(
                        &NewArtifact { name: name.into(), kind: Kind::Markdown, body: format!("theirs {i}"), commit: None },
                        None,
                    );
                    f.comment_as("carla", pr, &text, None);
                    continue;
                }
                1 => {
                    let file = dir.path().join(format!("{i}.md"));
                    std::fs::write(&file, format!("mine {i}")).unwrap();
                    artifacts::publish(&f, pr, &file, name, None).unwrap();
                    prop_assert_eq!(mine_named(&f.comments_of(pr), name).len(), 1, "one of mine per name");
                }
                _ => {
                    let _ = artifacts::remove(&f, pr, name);
                    prop_assert!(mine_named(&f.comments_of(pr), name).is_empty(), "none of mine left named {}", name);
                }
            }
            let after: Vec<Comment> = f.comments_of(pr).into_iter().filter(|c| !c.author_is_me).collect();
            prop_assert_eq!(
                before.iter().map(|c| (c.id, c.body.clone(), c.deleted)).collect::<Vec<_>>(),
                after.iter().map(|c| (c.id, c.body.clone(), c.deleted)).collect::<Vec<_>>(),
                "a teammate's comments are as they were"
            );
        }
    }

    /// On a host with artifacts of its own, a publish goes ahead without a yes only where no
    /// teammate's artifact of that name would get my version over it (`replaced`, which the
    /// command asks about).
    #[test]
    fn a_teammates_artifact_gets_no_version_of_mine_without_a_yes(
        ops in proptest::collection::vec((0usize..3, 0usize..3, any::<bool>()), 1..10),
    ) {
        use murdock_core::forge::{CreatePr, Forge as _, ProviderKind, fake::FakeForge};
        use murdock_core::forge::artifacts;
        const NAMES: [&str; 3] = ["Perf", "Chart", "Notes"];
        let f = FakeForge::new(ProviderKind::GitHub);
        let pr = f
            .create_pr(&CreatePr { title: "A".into(), ..opens("a", "main") })
            .unwrap()
            .id;
        let dir = tempfile::tempdir().unwrap();
        for (i, (op, n, yes)) in ops.iter().enumerate() {
            let name = NAMES[*n];
            match op {
                0 => f.artifact_as("carla", pr, name, &format!("theirs {i}")),
                1 => {
                    let theirs = f.artifacts(pr).unwrap().into_iter().filter(|a| !a.mine).collect::<Vec<_>>();
                    let asks = artifacts::replaced(&f, pr, name).unwrap();
                    if asks.is_some() && !yes {
                        continue;
                    }
                    let file = dir.path().join(format!("{i}.md"));
                    std::fs::write(&file, format!("mine {i}")).unwrap();
                    artifacts::publish(&f, pr, &file, name, None).unwrap();
                    let now = f.artifacts(pr).unwrap();
                    for t in theirs.iter().filter(|t| !now.contains(t)) {
                        prop_assert!(asks.as_ref() == Some(t), "{}'s `{}` got my version without a yes", t.author, t.name);
                    }
                }
                _ => {
                    let _ = artifacts::remove(&f, pr, name);
                }
            }
        }
    }

    #[test]
    fn a_page_reads_as_its_text_and_never_what_it_runs(
        words in proptest::collection::vec("[a-z]{4,9}", 1..6),
        inert in proptest::collection::vec((0usize..6, any::<bool>(), any::<bool>()), 1..5),
    ) {
        // A word that is the marker itself would read as what runs.
        prop_assume!(words.iter().all(|w| !w.contains("zqxj")));
        const RUNS: [&str; 6] = ["script", "style", "noscript", "template", "iframe", "object"];
        let mut html = String::from("<html><body>");
        for (i, w) in words.iter().enumerate() {
            html.push_str(&format!("<p>{w}</p>"));
            if let Some((tag, upper, closed)) = inert.get(i) {
                let tag = if *upper { RUNS[*tag].to_uppercase() } else { RUNS[*tag].to_string() };
                let end = if *closed { format!("</{tag}>") } else { String::new() };
                html.push_str(&format!("<{tag} a=1>zqxjrun {w}zqxj</{}x>{end}<!-- zqxjnote -->", tag));
                if !*closed {
                    break;
                }
            }
        }
        let text = reading(&html);
        prop_assert!(!text.contains("zqxj"), "{text}");
        // Every word before the first element left open is read.
        let open = inert.iter().position(|(_, _, closed)| !closed).map(|i| i + 1).unwrap_or(words.len());
        for w in words.iter().take(open) {
            prop_assert!(text.contains(w.as_str()), "{w} not in {text}");
        }
    }
}

/// Elements a page sets apart by its looks, each with its words.
fn apart() -> impl Strategy<Value = Vec<(&'static str, String)>> {
    const APART: [&str; 14] = [
        "span",
        "b",
        "i",
        "a",
        "label",
        "div",
        "p",
        "section",
        "dt",
        "figcaption",
        "h3",
        "button",
        "small",
        "time",
    ];
    proptest::collection::vec((proptest::sample::select(&APART[..]), "[a-z0-9]{1,7}"), 1..9)
}

proptest! {
    #![proptest_config(oracle::config())]

    /// One after another, or each in a cell of a table of some width, with HTML's optional end tags there or not,
    /// and the table in a cell of another one or not.
    #[test]
    fn no_two_elements_of_a_page_read_as_one_word(
        parts in apart(),
        wide in proptest::option::of(1usize..4),
        ended in any::<bool>(),
        around in any::<bool>(),
    ) {
        let one = |(tag, word): &(&str, String)| format!("<{tag}>{word}</{tag}>");
        let html = match wide {
            None => format!("<div>{}</div>", parts.iter().map(one).collect::<String>()),
            Some(n) => {
                let (cell, row) = if ended { ("</td>", "</tr>") } else { ("", "") };
                let rows = parts.chunks(n).map(|cells| {
                    let cells: String = cells.iter().map(|c| format!("<td>{}{cell}", one(c))).collect();
                    format!("<tr>{cells}{row}")
                });
                format!("<table>{}</table>", rows.collect::<String>())
            }
        };
        let html = if around { format!("<table><tr><td>o1{html}o2</td></tr></table>") } else { html };
        let text = reading(&html);
        let read: Vec<&str> =
            text.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
        let mut words: Vec<&str> = parts.iter().map(|(_, w)| w.as_str()).collect();
        if around {
            words.insert(0, "o1");
            words.push("o2");
        }
        prop_assert_eq!(read, words, "{}\n{}", html, text);
    }
}

/// A piece of a page somebody got wrong: a start tag, an end tag or a word, each wherever it falls.
fn soup() -> impl Strategy<Value = Vec<(u8, &'static str, String)>> {
    const TAGS: [&str; 20] = [
        "a href=\"x:y\"",
        "b",
        "i",
        "p",
        "div",
        "br",
        "span",
        "ul",
        "ol",
        "li",
        "table",
        "tr",
        "td",
        "th",
        "thead",
        "details",
        "pre",
        "code",
        "h2",
        "img alt=\"é \"",
    ];
    // A few kinds to a page, so that they meet.
    proptest::sample::subsequence(&TAGS[..], 2..5).prop_flat_map(|few| {
        proptest::collection::vec((0u8..3, proptest::sample::select(few), "[a-zé]{2,5}( {0,3})"), 0..16)
    })
}

proptest! {
    #![proptest_config(oracle::config())]

    /// Whatever the tags are, the reader ends, and no word outside a table's gaps is lost.
    #[test]
    fn a_page_with_its_tags_anyhow_is_read_and_keeps_its_words(soup in soup()) {
        let mut html = String::new();
        let mut words = Vec::new();
        for (what, tag, word) in &soup {
            match what {
                0 => html.push_str(&format!("<{tag}>")),
                1 => html.push_str(&format!("</{}>", tag.split(' ').next().unwrap())),
                _ => {
                    html.push_str(word);
                    words.push(word.trim());
                }
            }
        }
        let text = reading(&html);
        if !html.contains("<t") {
            for w in words {
                prop_assert!(text.contains(w), "{} lost\n{}\n{}", w, html, text);
            }
        }
    }
}

#[test]
fn a_reader_that_keeps_scripts_would_fail() {
    let html = "<p>shown</p><script>zqxjrun()</script>";
    assert!(
        murdock_core::forge::markup::html_to_markdown(html).contains("zqxj"),
        "the reference could not fail"
    );
    assert!(!reading(html).contains("zqxj"));
}

#[test]
fn a_reader_that_goes_by_the_tags_alone_would_fail() {
    let html = "<div><span>hundred</span><b>212</b></div>";
    assert!(murdock_core::forge::markup::html_to_markdown(html).contains("hundred**212"));
    assert!(!reading(html).contains("hundred**212"));
}
