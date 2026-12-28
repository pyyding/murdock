//! Laws of a Mermaid chart on a host whose own pages draw none (Bitbucket), where it is attached as a
//! picture and one plain line stands for it (`forge::charts`, at the edge of `forge::cache`).
//!
//! a. Whatever text is written, and by whichever road (a new pull request, its description, a comment, its
//!    edit, a review), nothing a chart says is in what the host has. The words round it are there as
//!    they were, and where a chart stood is one line, with no link.
//! b. What comes back has every chart once, where it stood, and no line that stands for one. Where a file
//!    cannot be read its line is there instead, once, and reading it later gives the chart.
//! c. A chart that cannot be attached stays on this computer: its line says so, the app still shows it, and
//!    the next write of that text attaches it.
//! d. Once a write has answered, the files this account has attached are those some text names, and those that went
//!    up for a text the host then refused. Those of others, and those the host names no uploader of, stay.
//! e. Saving a text again as it was read attaches nothing new and changes nothing.
//! f. Any text at all is read without a panic, one with no chart goes as it is, and one with charts comes back as
//!    it was but for how each fence is written.
//! g. A merge's message has no chart, no line for one and no heading that only a chart stood under. The other words
//!    are there.
//! h. A file that is gone from the host is said to be, and the next save attaches it again.
//!
//! Source: decided 2026-12-19: on Bitbucket a chart is an attachment, its code never stands in a description,
//! and a chart shown twice is wrong.
//! Source of g and h: its first review, 2026-12-19.
//! Domain: texts of words, lists, quotes, code and up to three charts, each fenced with either mark, in a
//! quote, a list or neither, named in any case, with or without an end; the adapter refusing a file, failing or
//! signed out; the host refusing the write; a computer that has read nothing yet.
//! Held apart: the picture (`diagram::picture`), the adapter's protocol (`tests/artifact_attach.rs`).
//! Reference: the text as it was put together, part by part, and the fake's attachments.
//! Production path: `Cached` over a fake that keeps attachments and draws no charts.
//! Prove it rejects: `a_chart_sent_as_it_is_is_seen`.

mod oracle;
mod support;

use support::own_home;

use murdock_core::forge::fake::opens;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use murdock_core::forge::artifacts::{Kind, NewArtifact, comment_text};
use murdock_core::forge::cache::Cached;
use murdock_core::forge::fake::{Attached, FakeForge};
use murdock_core::forge::{
    CommentOn, CreatePr, Forge, MergeRequest, NewComment, NewReview, Posting, ProviderKind, charts,
};
use murdock_core::session::Session;
use proptest::prelude::*;

/// In every line of a chart, and in no other.
const SAID: &str = "qz";

#[derive(Debug, Clone, Copy, PartialEq)]
enum Within {
    Nothing,
    Quote,
    List,
    Number,
}

#[derive(Debug, Clone)]
enum Part {
    Words(&'static str),
    Chart { lines: Vec<String>, mark: &'static str, word: &'static str, within: Within, crlf: bool },
}

impl Part {
    fn written(&self) -> String {
        let Part::Chart { lines, mark, word, within, crlf } = self else {
            let Part::Words(w) = self else { unreachable!() };
            return w.to_string();
        };
        let (first, next) = match within {
            Within::Nothing => ("", ""),
            Within::Quote => ("> ", "> "),
            Within::List => ("- ", "  "),
            Within::Number => ("  12. ", "      "),
        };
        let mut all = vec![format!("{first}{mark}{word}")];
        all.extend(lines.iter().map(|l| format!("{next}{l}")));
        all.push(format!("{next}{mark}"));
        all.join(if *crlf { "\r\n" } else { "\n" })
    }

    fn chart(&self) -> Option<String> {
        match self {
            Part::Chart { lines, .. } => Some(lines.join("\n")),
            Part::Words(_) => None,
        }
    }
}

fn text(parts: &[Part]) -> String {
    parts.iter().map(Part::written).collect::<Vec<_>>().join("\n\n")
}

fn charts_of(parts: &[Part]) -> Vec<String> {
    parts.iter().filter_map(Part::chart).collect()
}

/// What the host should have: the same text, with a line for each chart.
fn expected(parts: &[Part]) -> Vec<String> {
    let one = |p: &Part| match p {
        Part::Words(w) => w.to_string(),
        Part::Chart { within, .. } => match within {
            Within::Nothing => "LINE".into(),
            Within::Quote => "> LINE".into(),
            Within::List => "- LINE".into(),
            Within::Number => "  12. LINE".into(),
        },
    };
    parts.iter().map(one).collect()
}

/// The host's text with each line that stands for a chart as `LINE`, or why it is not what it should be.
fn host_parts(sent: &str) -> Result<(String, Vec<String>), String> {
    let (mut out, mut named) = (Vec::new(), Vec::new());
    for line in sent.split('\n') {
        match line.find("Diagram: ") {
            Some(at) => {
                let name = charts::named(&line[at..]).ok_or_else(|| format!("no file in {line}"))?;
                named.push(name);
                out.push(format!("{}LINE", &line[..at]));
            }
            None => out.push(line.to_string()),
        }
    }
    Ok((out.join("\n"), named))
}

fn check_sent(parts: &[Part], sent: &str) -> Result<Vec<String>, String> {
    if sent.contains(SAID) {
        return Err(format!("a chart's text is in what was sent:\n{sent}"));
    }
    if sent.to_lowercase().contains("mermaid") || sent.contains("](") {
        return Err(format!("a fence or a link is in what was sent:\n{sent}"));
    }
    let (words, named) = host_parts(sent)?;
    match words == expected(parts).join("\n\n") && named.len() == charts_of(parts).len() {
        true => Ok(named),
        false => Err(format!("the words changed:\n{sent}\nfrom\n{}", text(parts))),
    }
}

/// The app's text has each chart once, in order, and nothing that stands for one.
fn check_shown(parts: &[Part], shown: &str) -> Result<(), String> {
    let found: Vec<String> = charts::found(shown).into_iter().map(|c| c.source).collect();
    if found != charts_of(parts) || !charts::names(shown).is_empty() {
        return Err(format!("not each chart once:\n{shown}\nfrom\n{}", text(parts)));
    }
    Ok(())
}

/// One at a time, from a computer that has read nothing: what is read here is kept for the whole program.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    another_computer();
    one
}

fn another_computer() {
    let here = own_home();
    for dir in [murdock_core::brand::cache_dir(), murdock_core::brand::data_dir()] {
        let dir = dir.unwrap();
        assert!(dir.starts_with(here), "{}", dir.display());
        let _ = std::fs::remove_dir_all(dir);
    }
    charts::forget_for_a_test();
}

fn hosts() -> (Arc<FakeForge>, Cached) {
    let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket).with_attachments());
    let forge = Cached::new(fake.clone());
    (fake, forge)
}

fn open(forge: &Cached, description: String) -> anyhow::Result<u64> {
    let req = CreatePr { title: "A".into(), description, ..opens("a", "main") };
    Ok(forge.create_pr(&req)?.id)
}

fn on_host(fake: &FakeForge, pr: u64) -> Vec<String> {
    let mut all = vec![fake.get_pr(pr).unwrap().written().to_string()];
    all.extend(fake.comments(pr).unwrap().into_iter().filter(|c| !c.deleted).map(|c| c.body));
    all
}

fn mine(fake: &FakeForge) -> BTreeSet<String> {
    fake.attached().into_iter().filter(|a| a.mine == Some(true)).map(|a| a.name).collect()
}

fn others(fake: &FakeForge) -> Vec<Attached> {
    fake.attached().into_iter().filter(|a| a.mine != Some(true)).collect()
}

fn chart() -> impl Strategy<Value = Part> {
    let line = prop_oneof![
        3 => "[a-c]{1,2}".prop_map(|s| format!("  {SAID}{s} --> {SAID}b")),
        1 => Just(format!("  {SAID}a: \"a <b> & `c`\"")),
        1 => Just(format!("``{SAID}")),
        1 => Just(format!("> {SAID}")),
        1 => Just(format!("- {SAID}")),
        1 => Just(format!("Diagram: {SAID} (in Attachments)")),
        1 => Just(String::new()),
    ];
    let first = prop::sample::select(vec!["flowchart TD", "stateDiagram-v2", "pie", "???"]);
    let lines = (first, prop::collection::vec(line, 0..4)).prop_map(|(f, rest)| {
        let mut all = vec![format!("{f} %%{SAID}")];
        all.extend(rest);
        all.push(format!("  {SAID}z"));
        all
    });
    let mark = prop::sample::select(vec!["```", "~~~", "````"]);
    let word =
        prop::sample::select(vec!["mermaid", " mermaid", "Mermaid", "mermaid title=\"x\"", "mermaid {w=3}"]);
    let within = prop_oneof![
        5 => Just(Within::Nothing), 1 => Just(Within::Quote), 1 => Just(Within::List), 1 => Just(Within::Number)
    ];
    (lines, mark, word, within, prop::bool::weighted(0.1))
        .prop_map(|(lines, mark, word, within, crlf)| Part::Chart { lines, mark, word, within, crlf })
}

fn parts() -> impl Strategy<Value = Vec<Part>> {
    let words = prop::sample::select(vec![
        "Why it broke.",
        "## How undo works",
        "- one\n- two",
        "> said before",
        "```rust\nfn a() {}\n```",
        "| a | b |\n| --- | --- |\n| 1 | 2 |",
        "1. first\n   ```\n   code\n   ```",
    ]);
    let part = prop_oneof![2 => words.prop_map(Part::Words), 2 => chart()];
    prop::collection::vec(part, 0..5)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Trouble {
    None,
    /// The first file is not attached; the host says why, or the adapter does.
    OneFails,
    /// The host refuses the text.
    Refused,
}

#[derive(Debug, Clone)]
enum Op {
    Describe(Vec<Part>),
    Comment(Vec<Part>),
    EditComment(usize, Vec<Part>),
    DeleteComment(usize),
    Review(Vec<Part>, Vec<Part>),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => parts().prop_map(Op::Describe),
        2 => parts().prop_map(Op::Comment),
        2 => (0usize..3, parts()).prop_map(|(n, p)| Op::EditComment(n, p)),
        1 => (0usize..3).prop_map(Op::DeleteComment),
        1 => (parts(), parts()).prop_map(|(a, b)| Op::Review(a, b)),
    ]
}

fn trouble() -> impl Strategy<Value = Trouble> {
    prop_oneof![4 => Just(Trouble::None), 1 => Just(Trouble::OneFails), 1 => Just(Trouble::Refused)]
}

/// Parts with a line of words first, so that no host is asked to take an empty comment.
fn said(parts: &[Part]) -> Vec<Part> {
    [&[Part::Words("Said.")], parts].concat()
}

fn run(first: Vec<Part>, ops: Vec<(Op, Trouble)>) -> Result<(), String> {
    let _one = alone();
    let (fake, forge) = hosts();
    let pr = open(&forge, text(&first)).map_err(|e| format!("{e:#}"))?;
    let theirs = [(Some(false), "theirs"), (None, "nobody's")];
    for (mine, words) in theirs {
        let bytes = words.as_bytes().to_vec();
        let name = murdock_core::artifact_files::attached::diagram("Diagram", "png", &bytes);
        fake.attach(Attached { pr, name, mine, bytes });
    }
    let theirs = others(&fake);
    let mut description = first;
    let mut comments: Vec<(u64, Vec<Part>)> = Vec::new();
    let mut refused = BTreeSet::new();
    for (op, trouble) in ops {
        let call = match &op {
            Op::Describe(_) => "update_pr_text",
            Op::Comment(_) | Op::Review(..) => "comment",
            Op::EditComment(..) => "update_comment",
            Op::DeleteComment(_) => "delete_comment",
        };
        let at = |n: usize| (!comments.is_empty()).then(|| n % comments.len());
        if matches!(&op, Op::EditComment(n, _) | Op::DeleteComment(n) if at(*n).is_none()) {
            continue;
        }
        let (before, files) = (on_host(&fake, pr), mine(&fake));
        match trouble {
            Trouble::None => {}
            Trouble::OneFails => fake.refuse_next("put_attachment", 1, "signed out"),
            Trouble::Refused => fake.refuse_next(call, 1, "403 forbidden"),
        }
        let done: anyhow::Result<()> = match &op {
            Op::Describe(p) => forge.update_pr_text(pr, None, Some(&text(p))).map(drop),
            Op::Comment(p) => {
                forge.comment(Posting::for_a_test(), pr, &text(&said(p)), &CommentOn::Change).map(drop)
            }
            Op::EditComment(n, p) => {
                forge.update_comment(pr, comments[at(*n).unwrap()].0, &text(&said(p))).map(drop)
            }
            Op::DeleteComment(n) => forge.delete_comment(pr, comments[at(*n).unwrap()].0),
            Op::Review(a, b) => {
                let one = [NewComment::general(text(&said(a)))];
                let summary = text(&said(b));
                let review = NewReview { comments: &one, summary: Some(&summary), verdict: None };
                let mut heard = Vec::new();
                let done = forge.submit_review(pr, &review, &mut |l| {
                    heard.push(match l {
                        murdock_core::forge::Landed::Comment(c) => c.body == one[0].body,
                        _ => true,
                    });
                    Ok(())
                });
                if done.is_ok() && heard != [true, true] {
                    return Err("whoever sent a review hears of their own comments".into());
                }
                done
            }
        };
        if trouble == Trouble::Refused {
            if done.is_ok() {
                return Err("the refusal was lost".into());
            }
            if on_host(&fake, pr) != before {
                return Err("a refused write changed the host".into());
            }
            refused.extend(mine(&fake).difference(&files).cloned());
        } else {
            done.map_err(|e| format!("{op:?}: {e:#}"))?;
            match op {
                Op::Describe(p) => description = p,
                Op::EditComment(n, p) => {
                    let n = at(n).unwrap();
                    comments[n].1 = said(&p);
                }
                Op::DeleteComment(n) => {
                    let n = at(n).unwrap();
                    comments.remove(n);
                }
                Op::Comment(p) => {
                    let id = fake.comments(pr).unwrap().iter().map(|c| c.id).max().unwrap();
                    comments.push((id, said(&p)));
                }
                Op::Review(a, b) => {
                    let mut ids: Vec<u64> = fake.comments(pr).unwrap().iter().map(|c| c.id).collect();
                    ids.sort_unstable();
                    let last = ids.split_off(ids.len() - 2);
                    comments.extend(last.into_iter().zip([said(&a), said(&b)]));
                }
            }
        }
        fake.forget_failures();
        check(&fake, &forge, pr, &description, &comments, &refused)?;
        if others(&fake) != theirs {
            return Err("somebody else's file was touched".into());
        }
    }
    again(&fake, &forge, pr, &description)?;
    gone(&fake, &forge, pr, &description)?;
    elsewhere(&fake, &forge, pr, &description)?;
    merged(&fake, &forge, pr, &description)
}

/// The files are taken off on the host's own page, and the text is saved again as it was read.
fn gone(fake: &FakeForge, forge: &Cached, pr: u64, parts: &[Part]) -> Result<(), String> {
    let before = fake.get_pr(pr).unwrap().written().to_string();
    let files = charts::names(&before);
    files.iter().for_each(|n| fake.detach_file(pr, n).unwrap());
    let shown = forge.get_pr(pr).unwrap().written().to_string();
    let changed = forge.look_for_charts(pr).unwrap();
    let gone = |c: &String| charts::stays(c).is_some_and(|s| s.contains("No longer attached"));
    // One that a comment shows too, and could not attach, is said to be only here.
    let said = |c: &String| gone(c) || charts::only_here(c).is_some();
    if changed == files.is_empty() || !charts_of(parts).iter().all(said) {
        return Err("a file that is gone is not said to be".into());
    }
    forge.update_pr_text(pr, None, Some(&shown)).unwrap();
    let after = fake.get_pr(pr).unwrap().written().to_string();
    if after != before || !files.is_subset(&mine(fake)) {
        return Err(format!("a file that was gone did not go up again:\n{before}\nbecame\n{after}"));
    }
    forge.look_for_charts(pr).unwrap();
    match charts_of(parts).iter().any(gone) {
        true => Err("a file that is there is still said to be gone".into()),
        false => Ok(()),
    }
}

/// Merged with the message the app proposes, and with one that has every chart typed into it.
fn merged(fake: &FakeForge, forge: &Cached, pr: u64, parts: &[Part]) -> Result<(), String> {
    let now = forge.get_pr(pr).unwrap();
    let (title, body) = murdock_core::forge::merge_words(&now);
    let send = |message: String| {
        fake.merge(pr, &MergeRequest { message: Some(message), ..Default::default() }).unwrap();
        fake.merge_words().pop().flatten().unwrap()
    };
    check_merged(parts, send(format!("{title}\n\n{body}")).split_once("\n\n").map_or("", |m| m.1))?;
    check_merged(parts, send(now.written().into()).trim_end())
}

fn is_heading(p: &Part) -> bool {
    matches!(p, Part::Words(w) if w.starts_with('#'))
}

/// The words alone. A heading goes too when all between it and the next heading that stays, or the end, has gone.
fn check_merged(parts: &[Part], message: &str) -> Result<(), String> {
    let mut want: Vec<&Part> = Vec::new();
    let mut went = false;
    for p in parts.iter().rev() {
        let bare = is_heading(p) && went && want.last().is_none_or(|next| is_heading(next));
        match p.chart().is_some() || bare {
            true => went = true,
            false => {
                went = false;
                want.push(p);
            }
        }
    }
    let want = want.iter().rev().map(|p| p.written()).collect::<Vec<_>>().join("\n\n");
    match message == want {
        true => Ok(()),
        false => Err(format!("the merge's message is\n{message}\nand not\n{want}")),
    }
}

fn check(
    fake: &FakeForge,
    forge: &Cached,
    pr: u64,
    description: &[Part],
    comments: &[(u64, Vec<Part>)],
    refused: &BTreeSet<String>,
) -> Result<(), String> {
    let mut named = BTreeSet::new();
    let sent = fake.get_pr(pr).unwrap().written().to_string();
    let mut one = |parts: &[Part], sent: &str, shown: &str| {
        check_sent(parts, sent)?;
        // A line that says its file is not there has none.
        for line in sent.lines().filter(|l| l.contains("(in Attachments)")) {
            named.extend(line.find("Diagram: ").and_then(|at| charts::named(&line[at..])));
        }
        check_shown(parts, shown)
    };
    one(description, &sent, forge.get_pr(pr).unwrap().written())?;
    let (there, shown) = (fake.comments(pr).unwrap(), forge.comments(pr).unwrap());
    for (id, parts) in comments {
        let body =
            |all: &[murdock_core::forge::Comment]| all.iter().find(|c| c.id == *id).unwrap().body.clone();
        one(parts, &body(&there), &body(&shown))?;
    }
    match named.is_subset(&mine(fake)) && mine(fake).difference(&named).all(|n| refused.contains(n)) {
        true => Ok(()),
        false => Err(format!("attached {:?}, and the texts name {named:?}", mine(fake))),
    }
}

/// Written again as it was read: what did not go up before does now, and after that nothing changes.
fn again(fake: &FakeForge, forge: &Cached, pr: u64, parts: &[Part]) -> Result<(), String> {
    for round in 0..2 {
        let before = (fake.get_pr(pr).unwrap().written().to_string(), mine(fake));
        let shown = forge.get_pr(pr).unwrap().written().to_string();
        forge.update_pr_text(pr, None, Some(&shown)).unwrap();
        let sent = fake.get_pr(pr).unwrap().written().to_string();
        check_sent(parts, &sent)?;
        if sent.contains("(could not be attached)") {
            return Err(format!("still not attached:\n{sent}"));
        }
        if round == 1 && before != (sent, mine(fake)) {
            return Err("a text saved as it was is changed".into());
        }
    }
    Ok(())
}

/// A computer that has read nothing shows the lines, and then the charts.
fn elsewhere(fake: &FakeForge, forge: &Cached, pr: u64, parts: &[Part]) -> Result<(), String> {
    another_computer();
    let sent = fake.get_pr(pr).unwrap().written().to_string();
    let read = || forge.get_pr(pr).unwrap().written().to_string();
    if read() != sent {
        return Err("a chart no file was read for is made up".into());
    }
    forge.update_pr_text(pr, None, Some(&sent)).unwrap();
    if fake.get_pr(pr).unwrap().written() != sent {
        return Err("a line whose file was not read is changed by a save".into());
    }
    fake.refuse_next("read_attachment", 1, "closed");
    charts::fetch(forge, pr, [sent.as_str()].into_iter());
    charts::fetch(forge, pr, [sent.as_str()].into_iter());
    check_shown(parts, &read())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: oracle::config().cases / 8, ..oracle::config() })]

    #[test]
    fn a_chart_is_attached_and_shown_once(
        first in parts(),
        ops in prop::collection::vec((op(), trouble()), 0..5),
    ) {
        run(first, ops).map_err(TestCaseError::fail)?;
    }
}

fn anything() -> impl Strategy<Value = String> {
    let bit = prop_oneof![
        Just("```mermaid\n".to_string()),
        Just("~~~ Mermaid x\n".to_string()),
        Just("```\n".to_string()),
        Just("~~~\n".to_string()),
        Just("````".to_string()),
        Just("> ".to_string()),
        Just("- ".to_string()),
        Just("3) ".to_string()),
        Just("\t".to_string()),
        Just("    ".to_string()),
        Just("\r\n".to_string()),
        Just("\n".to_string()),
        Just("`".to_string()),
        Just("\u{200c}".to_string()),
        Just("é名".to_string()),
        Just("Diagram: `a.diagram-0a1b2c3d4e5f60718293a4b5c6d7e8f9.png` (in Attachments)\n".to_string()),
        "[ -~]{0,12}\n",
    ];
    prop::collection::vec(bit, 0..14).prop_map(|b| b.concat())
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn any_text_is_read_and_no_chart_is_left_in_it(text in anything()) {
        let _one = alone();
        let found = charts::found(&text);
        prop_assert!(found.windows(2).all(|w| w[0].whole.end <= w[1].whole.start), "{:?}", found);
        for c in &found {
            prop_assert!(text.is_char_boundary(c.whole.start) && text.is_char_boundary(c.whole.end));
        }
        let plan = charts::planned(&text, true);
        prop_assert!(charts::found(&plan).is_empty(), "{:?}\nis planned as\n{:?}", text, plan);
        let planned = plan.matches("[a diagram: ").count();
        prop_assert!(planned >= found.len());
        let Some(out) = charts::take_out(&text, &BTreeSet::new(), BTreeSet::new()).unwrap() else {
            prop_assert_eq!(&plan, &text);
            prop_assert!(found.is_empty() && charts::names(&text).is_empty());
            prop_assert_eq!(charts::back(&text), text);
            return Ok(());
        };
        let sent: String = charts::sent(&out.text(&BTreeSet::new())).unwrap().into();
        prop_assert!(charts::found(&sent).is_empty(), "{:?}\nbecame\n{:?}", text, sent);
        if planned > found.len() {
            // Words that a chart ended were read as a fence once a line stood in its place. They are kept here too.
            prop_assert!(sent.matches("Diagram: `").count() >= planned);
            return Ok(());
        }
        let shown = charts::back(&sent);
        let mut all: Vec<String> = charts::found(&shown).into_iter().map(|c| c.source).collect();
        for c in &found {
            let at = all.iter().position(|s| *s == c.source);
            prop_assert!(at.is_some(), "{:?} is lost from {:?}", c.source, shown);
            all.remove(at.unwrap());
        }
        let again = charts::take_out(&shown, &charts::names(&sent), charts::names(&sent)).unwrap().unwrap();
        prop_assert_eq!(again.text(&BTreeSet::new()), sent.as_str(), "what comes back goes out as it was");
        prop_assert_eq!(charts::tidy(&shown), shown.as_str());
        if charts::names(&text).is_empty() {
            prop_assert_eq!(charts::tidy(&text), shown);
        }
    }
}

#[test]
fn a_host_that_takes_no_file_is_sent_a_line_and_the_chart_stays_here() {
    let _one = alone();
    let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket).through_adapter());
    let forge = Cached::new(fake.clone());
    let chart = SMALL;
    let pr = open(&forge, format!("Why.\n\n{chart}\n\nHow.")).unwrap();
    let sent = fake.get_pr(pr).unwrap().description;
    assert!(
        sent.starts_with("Why.\n\nDiagram: `Diagram.diagram-")
            && sent.ends_with("(could not be attached)\n\nHow."),
        "{sent}"
    );
    let shown = forge.get_pr(pr).unwrap().description;
    assert_eq!(shown, format!("Why.\n\n{chart}\n\nHow."));
    let stays = "[a diagram: stays on this computer, as nothing here can attach it]";
    assert_eq!(charts::planned(&shown, false), format!("Why.\n\n{stays}\n\nHow."));
    let left = charts::left_here(&shown);
    assert!(left.len() == 1 && left[0].ends_with("stays on this computer: no artifact adapter"), "{left:?}");
    // The app was closed meanwhile.
    charts::forget_for_a_test();
    assert_eq!(forge.get_pr(pr).unwrap().description, shown);
    assert_eq!(charts::left_here(&shown), left);
}

/// Its comment has a line for the chart, and what is made of the comment has the chart.
#[test]
fn an_artifact_kept_as_a_comment_is_read_with_its_charts() {
    let _one = alone();
    let (_tmp, work, git) = support::repo();
    support::sh(&work, &["checkout", "-qb", "a"]);
    support::commit(&work, "a.txt", "a\n", "A");
    support::sh(&work, &["push", "-q", "origin", "a"]);
    let (fake, forge) = hosts();
    let forge = Arc::new(forge);
    let pr = open(&forge, String::new()).unwrap();
    let body = "Why.\n\n```mermaid\nflowchart TD\n  A --> B\n```\n\nHow.";
    let flow = NewArtifact { name: "Flow".into(), kind: Kind::Markdown, body: body.into(), commit: None };
    forge.comment(Posting::for_a_test(), pr, &comment_text(&flow, None), &CommentOn::Change).unwrap();
    assert!(!on_host(&fake, pr).concat().contains("mermaid"));
    // Read by somebody who has not seen it.
    another_computer();
    let read = Session::over(git.clone(), forge).unwrap().load_pr(pr).unwrap().artifacts.unwrap();
    assert_eq!(read.iter().map(|a| a.body.as_str()).collect::<Vec<_>>(), [body]);
}

#[test]
fn a_host_that_draws_charts_is_sent_them() {
    let _one = alone();
    let fake = Arc::new(FakeForge::new(ProviderKind::GitHub));
    let text = SMALL;
    let forge = Cached::new(fake.clone());
    assert_eq!(forge.planned_text(text), text);
    let pr = open(&forge, text.into()).unwrap();
    assert_eq!(fake.get_pr(pr).unwrap().description, text);
}

#[test]
fn a_chart_sent_as_it_is_is_seen() {
    let lines = vec![format!("flowchart TD %%{SAID}"), format!("  {SAID}z")];
    let chart = Part::Chart { lines, mark: "```", word: "mermaid", within: Within::Nothing, crlf: false };
    let parts = [Part::Words("Why."), chart];
    assert!(check_sent(&parts, &text(&parts)).is_err(), "its text");
    assert!(check_sent(&parts, "Why.").is_err(), "no line for it");
    assert!(check_sent(&parts, "Why.\n\nDiagram: [a](https://x/a.png)").is_err(), "a link");
    let name = "a.diagram-0a1b2c3d4e5f60718293a4b5c6d7e8f9.png";
    let sent = format!("Why.\n\nDiagram: `{name}` (in Attachments)");
    assert!(check_sent(&parts, &sent).is_ok());
    assert!(check_merged(&parts, &sent).is_err(), "a line in a merge's message");
    assert!(check_shown(&parts, &sent).is_err(), "no chart");
    assert!(check_shown(&parts, &format!("{}\n\n{sent}", text(&parts))).is_err(), "both");
}

/// Every road that takes words to Bitbucket, on its real client, which is handed a chart that `Cached` took out of
/// none: what leaves this computer has no word of it.
#[test]
fn no_request_of_bitbuckets_client_holds_a_chart() {
    use murdock_bitbucket::testing::{Server, route, serve};
    use murdock_core::forge::{CarriedBuild, bitbucket::Bitbucket};
    let _one = alone();
    let prs = "/repositories/acme/widgets/pullrequests";
    let pr = r#"{"id":7,"title":"t","state":"OPEN","source":{"branch":{"name":"a"}},"destination":{"branch":{"name":"main"}}}"#;
    let said = r#"{"id":99,"content":{"raw":"hi"},"user":{"display_name":"Me"}}"#;
    let server: Server = serve(|_| {
        vec![
            route("GET", "/user", 200, r#"{"uuid":"{me}","display_name":"Me"}"#),
            route("POST", prs, 201, pr),
            route("PUT", format!("{prs}/7"), 200, pr),
            route("POST", format!("{prs}/7/comments"), 201, said),
            route("PUT", format!("{prs}/7/comments/99"), 200, said),
            route("POST", format!("{prs}/7/merge"), 409, "{}"),
            route("POST", "/repositories/acme/widgets/commit/abc/statuses/build", 201, "{}"),
        ]
    });
    let repo = murdock_core::config::RepoRef {
        provider: Some(ProviderKind::Bitbucket),
        workspace: "acme".into(),
        repo: "widgets".into(),
    };
    let host = Bitbucket::with_base_url(&server.base, repo, "me@example.com", "tok");
    let text = format!("Why.\n\n```mermaid\nflowchart TD\n  {SAID}a --> {SAID}b\n```\n\nHow.");
    let request = CreatePr { title: text.clone(), description: text.clone(), ..opens("a", "main") };
    host.create_pr(&request).unwrap();
    host.open_pr(&request, &[]).unwrap();
    host.update_pr_text(7, Some(&text), Some(&text)).unwrap();
    let post = || Posting::for_a_test();
    host.comment(post(), 7, &text, &CommentOn::Change).unwrap();
    host.comment(post(), 7, &text, &CommentOn::Reply(99)).unwrap();
    host.update_comment(7, 99, &text).unwrap();
    let one = [NewComment::general(text.clone())];
    let review = NewReview { comments: &one, summary: Some(&text), verdict: None };
    host.submit_review(7, &review, &mut |_| Ok(())).unwrap();
    let merge = MergeRequest { message: Some(text.clone()), ..Default::default() };
    assert!(host.merge(7, &merge).is_err());
    assert!(host.merge_stack(7, &merge).is_err());
    let build =
        CarriedBuild { key: "k".into(), name: text.clone(), description: text, url: "https://x".into() };
    host.set_build_status(7, "abc", &build).unwrap();
    let seen = server.seen.lock().unwrap();
    let bodies: Vec<&String> = seen.iter().filter(|s| s.method != "GET").map(|s| &s.body).collect();
    assert!(bodies.len() >= 9, "{bodies:?}");
    for body in bodies {
        assert!(!body.contains(SAID) && !body.to_lowercase().contains("mermaid"), "{body}");
        assert!(body.contains("Why."), "the other words are there: {body}");
    }
}

/// One chart over the limit must not stop the whole text from being saved.
#[test]
fn a_chart_that_is_too_long_stays_here_and_the_rest_is_saved() {
    let _one = alone();
    let (fake, forge) = hosts();
    let pr = open(&forge, "Before.".into()).unwrap();
    let long = format!("```mermaid\nflowchart TD\n{}```", format!("  {SAID}a --> {SAID}b\n").repeat(4_000));
    let text = format!("Why.\n\n{long}\n\nHow.\n\n{SMALL}");
    forge.update_pr_text(pr, None, Some(&text)).unwrap();
    let sent = fake.get_pr(pr).unwrap().written().to_string();
    let (lines, files) = (sent.matches("Diagram: `").count(), mine(&fake).len());
    assert!(
        sent.starts_with("Why.\n\nDiagram: `") && sent.contains("How.") && !sent.contains(SAID),
        "{sent}"
    );
    assert_eq!((lines, sent.matches("(could not be attached)").count(), files), (2, 1, 1), "{sent}");
    let shown = forge.get_pr(pr).unwrap().written().to_string();
    assert_eq!(shown, text, "the app shows both");
    let why = "a diagram could not be attached and stays on this computer: it is longer than the 50,000 letters a \
               diagram may have";
    assert_eq!(charts::left_here(&shown), [why]);
    let plan = charts::planned(&text, true);
    assert!(plan.contains("[a diagram: stays on this computer, as it is too long to attach]"), "{plan}");
}

const SMALL: &str = "```mermaid\nflowchart TD\n  A --> B\n```";

/// The app is closed, and what it can read again from the host is gone.
fn cache_cleared() {
    let _ = std::fs::remove_dir_all(murdock_core::brand::cache_dir().unwrap());
    charts::forget_for_a_test();
}

/// A chart may go up and the text that shows it be refused: what is kept here is then the only copy.
#[test]
fn a_chart_kept_here_stays_through_a_retry_whose_text_is_refused() {
    let _one = alone();
    let (fake, forge) = hosts();
    let pr = open(&forge, "Before.".into()).unwrap();
    let text = format!("Why.\n\n{SMALL}");
    fake.refuse_next("put_attachment", 1, "signed out");
    forge.update_pr_text(pr, None, Some(&text)).unwrap();
    fake.refuse_next("update_pr_text", 1, "403 forbidden");
    assert!(forge.update_pr_text(pr, None, Some(&text)).is_err());
    cache_cleared();
    assert_eq!(forge.get_pr(pr).unwrap().written(), text);
}

/// The save after a refused chart must not put back the text as it was opened with, over somebody's edit.
#[test]
fn an_edit_made_while_a_chart_goes_up_is_kept() {
    let _one = alone();
    for edit in ["Theirs.\n\nLINE\n\nToo.", "Only theirs."] {
        another_computer();
        let (fake, forge) = hosts();
        let there = fake.clone();
        fake.before_next("put_attachment", 1, move || {
            let was = there.list_open_prs().unwrap().remove(0);
            let line = was.written().split("\n\n").nth(1).unwrap();
            there.update_pr_text(was.id, None, Some(&edit.replace("LINE", line))).unwrap();
        });
        fake.refuse_next("put_attachment", 1, "signed out");
        let pr = open(&forge, format!("Why.\n\n{SMALL}")).unwrap();
        let sent = fake.get_pr(pr).unwrap().written().to_string();
        assert_eq!(host_parts(&sent).unwrap().0, edit, "{sent}");
        assert!(!sent.contains("(in Attachments)"), "{sent}");
        assert_eq!(charts::left_here(SMALL).len(), 1, "that it did not go up is said");
    }
}

/// The line of a chart over the limit, saved again as the host has it, is a road too.
#[test]
fn no_road_attaches_a_chart_over_the_limit() {
    let _one = alone();
    let (fake, forge) = hosts();
    let pr = open(&forge, "Before.".into()).unwrap();
    let long = format!("```mermaid\nflowchart TD\n{}```", "  a --> b\n".repeat(6_000));
    forge.update_pr_text(pr, None, Some(&long)).unwrap();
    let sent = fake.get_pr(pr).unwrap().written().to_string();
    assert!(sent.ends_with("(could not be attached)"), "{sent}");
    forge.update_pr_text(pr, None, Some(&sent)).unwrap();
    forge.comment(Posting::for_a_test(), pr, &sent, &CommentOn::Change).unwrap();
    assert_eq!((on_host(&fake, pr), mine(&fake).len()), (vec![sent.clone(), sent], 0));
    cache_cleared();
    assert_eq!(forge.get_pr(pr).unwrap().written(), long, "it is still here");
}

/// What stands before a line goes before each line of its chart, so both long would be their product.
#[test]
fn a_chart_put_back_is_never_many_times_its_size() {
    let _one = alone();
    let (fake, forge) = hosts();
    let pr = open(&forge, "Before.".into()).unwrap();
    let bytes = "%%\n".repeat(10_000).into_bytes();
    let name = murdock_core::artifact_files::attached::diagram("Diagram", "mmd", &bytes);
    let line = format!("Diagram: `{name}` (in Attachments)");
    fake.attach(Attached { pr, name, mine: Some(true), bytes });
    charts::fetch(&forge, pr, [line.as_str()].into_iter());
    assert!(charts::back(&line).len() > 30_000, "it is read");
    for lead in [" ".repeat(10_000), "> ".repeat(2_000), "Words\n".to_string() + &" ".repeat(10_000)] {
        let text = format!("{lead}{line}");
        assert_eq!(charts::back(&text).len(), text.len(), "{:?}", &lead[..8]);
    }
}
