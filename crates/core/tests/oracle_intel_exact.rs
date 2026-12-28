//! Law: an exact answer names a declaration the tool named, in the version of the file that was clicked. Whatever else a
//! tool does, the answer is the one there is without it, no later than was said, and the next question is asked anew. A
//! place that an older text of a file leads to is none, unless the tool knows the name by what stands there. The answer of
//! a tool that nobody measured yet stands over that one, which stays whole under it, each place once.
//!
//! Source: decided 2026-12-25: the language's own tool is asked;
//! `docs/code-intelligence.md`, "The language's own tool".
//! Domain: a project of four files that are written, removed and committed between the clicks, which declare the same names
//! at other lines or with other values, with a `\r` alone and the mark of UTF-8; a click on a name others declare, or on a
//! variable of the file's own function, in a file as it is on disk or in any commit; a tool that answers, in three shapes,
//! at its leisure, of an alias or of an older text, or ends, lies, is late, or says garbage, nothing or too much. Held apart: a tool that never answers or grows, and when one runs
//! (`tests/intel_exact_tool.rs`); what the real one says (`scripts/exact-real.py`).
//! Reference: the texts as they were written, one map for each commit, in which a `const` declares its name.
//! Production path: `Click::first` and `whole`, behind the card, `intel peek` and the phone.
//! Prove it rejects: `the_check_sees_a_wrong_answer`.

mod oracle;
mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use murdock_core::git::Git;
use murdock_core::intel::click::{Click, Patience, Pressed};
use murdock_core::intel::exact::{Limits, Server};
use murdock_core::intel::index::Index;
use murdock_core::intel::peek::{self, Declaration, LINES, Peeked, Why};
use proptest::prelude::*;
use support::tool::{FakeTool, soon};
use support::{repo, sh};

const FILES: [&str; 4] = ["a.ts", "deep/b ü.ts", "deep/c.ts", "d.ts"];
const NAMES: [&str; 3] = ["one", "two", "three"];

/// In a click, the file's own variable and none of `NAMES`.
const OWN: usize = NAMES.len();

/// The names each file declares, and the value it gives them.
type Texts = BTreeMap<usize, (BTreeSet<usize>, u8)>;

/// A path, a line and what it says.
type Place = (String, u32, String);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Does {
    Answers(&'static str),
    /// The answer there is without it.
    Fails(&'static str),
    /// The same, and it runs no more.
    Ends(&'static str),
}
use Does::*;

const DOES: [Does; 14] = [
    Answers("answers"),
    Answers("answers with links"),
    Answers("answers out of turn"),
    Answers("reads first"),
    Answers("knows another name"),
    Answers("is of an older text"),
    Fails("finds nothing"),
    Fails("refuses to say"),
    Fails("lies"),
    Fails("answers late"),
    Ends("dies"),
    Ends("says garbage"),
    Ends("says too much"),
    Ends("refuses"),
];

#[derive(Debug, Clone)]
enum Op {
    Write(usize, BTreeSet<usize>, u8),
    /// Every file gives what it declares this value, at the lines it did.
    Value(u8),
    Remove(usize),
    Commit,
    /// The file, the name, how many commits ago or on disk, and what the tool does.
    Click(usize, usize, Option<usize>, Does),
}

fn called(file: usize, name: usize) -> String {
    NAMES.get(name).map_or_else(|| format!("own{file}"), |n| n.to_string())
}

/// What a file says that declares these: it uses every name, behind letters of one, two and four bytes.
fn text(file: usize, (declares, value): &(BTreeSet<usize>, u8)) -> String {
    let (all, own) = (NAMES.join(", "), called(file, OWN));
    let mark = if file == 3 { "\u{feff}" } else { "" };
    let mut out = format!("{mark}import {{ {all} }} from 'elsewhere';\n// a\r// b\n");
    for ix in declares {
        out.push_str(&format!("/* 🦀 ü */ export const {} = {value};\n", NAMES[*ix]));
    }
    out + &format!(
        "\nfunction f() {{\n  const {own} = {value};\n  return {own};\n}}\n\nuse('🦀 ü', {all});\n"
    )
}

/// The line from 1 of `text` that starts so.
fn line_of(text: &str, start: &str) -> u32 {
    text.split('\n').position(|l| l.starts_with(start)).unwrap() as u32 + 1
}

/// Where the name `file` has is declared.
fn model(texts: &Texts, file: usize, name: usize) -> Vec<Place> {
    let declares = format!("const {} = ", called(file, name));
    let mut all: Vec<Place> = Vec::new();
    for (there, what) in texts {
        let text = text(*there, what);
        let lines = text.split('\n').enumerate().filter(|(_, l)| l.contains(&declares));
        all.extend(lines.map(|(n, l)| (FILES[*there].to_string(), n as u32 + 1, l.to_string())));
    }
    all.sort();
    all
}

/// Where they are, with the line each shows.
fn places(found: &[Declaration]) -> Vec<Place> {
    let shown = |d: &Declaration| d.text.get((d.line - d.start) as usize).cloned().unwrap_or_default();
    let mut all: Vec<_> = found.iter().map(|d| (d.path.clone(), d.line, shown(d))).collect();
    all.sort();
    all
}

/// What the tool gave of `got`, for one whose answers nobody read by hand yet: they stand over what there is without it,
/// all of which stays under them, each place once.
fn over(got: Peeked, right: &[Place], today: &Peeked) -> Result<Peeked, String> {
    if right.is_empty() {
        return Ok(got);
    }
    let named = |d: &Declaration| right.contains(&places(std::slice::from_ref(d))[0]) && d.library.is_none();
    let ours: Vec<_> = today.found.iter().filter(|d| !named(d)).cloned().collect();
    match got.found.split_at_checked(right.len()) {
        Some((tool, rest)) if rest == ours => Ok(Peeked { found: tool.to_vec(), ..got }),
        _ => Err(format!("{right:?} over this is right:\n{ours:#?}\nnot {:#?}", got.found)),
    }
}

/// What is wrong with `got`, where `right` is what the tool named, none where it named nothing. Of a file's `own`
/// variable the app may say it without the tool.
fn check(git: &Git, got: &Peeked, right: &[Place], today: &Peeked, own: bool) -> Result<(), String> {
    if right.is_empty() {
        return match got == today {
            true => Ok(()),
            false => Err(format!("{got:#?}\nis not the answer without a tool:\n{today:#?}")),
        };
    }
    let is_told = |d: &Declaration| d.why == Why::Exact || own && d.why == Why::SameFile;
    if places(&got.found) != right || got.found.iter().any(|d| !is_told(d) || d.library.is_some()) {
        return Err(format!("{right:?} is right, not {:#?}", got.found));
    }
    for d in &got.found {
        let whole = d.whole(git).unwrap_or_default();
        let line = whole.split('\n').nth(d.line as usize - 1);
        let shown = d.text.get((d.line - d.start) as usize).map(String::as_str);
        if shown != line {
            return Err(format!(
                "{}:{} is {line:?} in the version it is of, and shows {shown:?}",
                d.path, d.line
            ));
        }
    }
    Ok(())
}

fn run(measured: bool, ops: &[Op]) -> Result<(), String> {
    let (_dir, work, _) = repo();
    let git = Git::open(&work).unwrap();
    let root = git.root().to_path_buf();
    let tool = FakeTool::new();
    let server = Server { measured, ..tool.server(2048) };
    let keeper = tool.keeper_of(server, Limits { settles: Duration::from_millis(100), ..Limits::default() });
    let mut now: Texts = BTreeMap::new();
    let mut commits: Vec<(String, Texts)> = Vec::new();
    let mut in_a_row = 0;
    for op in ops {
        match op {
            Op::Write(file, declares, value) => {
                let what = (declares.clone(), *value);
                support::tool::files_of(&root, &[(FILES[*file], &text(*file, &what))]);
                now.insert(*file, what);
            }
            Op::Value(value) => {
                for (file, what) in &mut now {
                    what.1 = *value;
                    support::tool::files_of(&root, &[(FILES[*file], &text(*file, what))]);
                }
            }
            Op::Remove(file) => {
                let _ = std::fs::remove_file(root.join(FILES[*file]));
                now.remove(file);
            }
            Op::Commit => {
                sh(&root, &["add", "-A"]);
                sh(&root, &["commit", "-q", "--allow-empty", "-m", "x"]);
                commits.push((sh(&root, &["rev-parse", "HEAD"]), now.clone()));
            }
            Op::Click(file, name, ago, does) => {
                let commit = ago.and_then(|n| commits.len().checked_sub(n + 1)).map(|at| &commits[at]);
                let (rev, texts) = match commit {
                    Some((rev, texts)) => (Some(rev.clone()), texts),
                    None => (None, &now),
                };
                let Some(what) = texts.get(file) else { continue };
                let (path, own) = (FILES[*file], *name == OWN);
                let line = line_of(&text(*file, what), if own { "  return" } else { "use" });
                let pressed = Pressed { rev, ..Pressed::named(&called(*file, *name), Some(path)) };
                let pressed = pressed.at(&git, line, None);
                let spot = pressed.spot.clone();
                assert!(spot.is_some());

                let (Answers(how) | Fails(how) | Ends(how)) = does;
                tool.does(how);
                let started = !keeper.running().is_empty();
                let is_out = in_a_row >= 3;
                let right = match does {
                    // An alias of the next.
                    Answers("knows another name") if !is_out && !own => {
                        model(texts, *file, (name + 1) % NAMES.len())
                    }
                    Answers("is of an older text") if !is_out => {
                        model(texts, *file, *name).into_iter().filter(|(at, ..)| at == path).collect()
                    }
                    Answers(_) if !is_out => model(texts, *file, *name),
                    // It is only asked to start once.
                    Ends("refuses") if started => model(texts, *file, *name),
                    _ => Vec::new(),
                };
                let wait = Duration::from_millis(if *how == "answers late" { 50 } else { 30_000 });
                let patience = Patience { with: wait, without: wait };
                let mut click = Click::asking(|q| keeper.ask(q), git.clone(), pressed, patience);
                let first = click.first().map(|f| f.peeked);
                let index = Index::build(&git).map_err(|e| format!("{e:#}"))?;
                let whole = click.whole(&index);
                if *how == "answers late" {
                    tool.does("answers");
                }

                let (name, spot) = (called(*file, *name), spot.as_ref());
                let here = spot.and_then(|at| peek::on_the_spot(&git, path, &name, at, LINES));
                let (near, today) = match here {
                    Some(here) => {
                        let near = Peeked::partial(&name, vec![here]);
                        (near.clone(), near)
                    }
                    None => (
                        peek::near(&git, path, &name, None, spot, LINES),
                        peek::peek(&git, &index, &name, Some(path), None, spot, LINES),
                    ),
                };
                let wrong = |e: String| format!("{op:?}: {e}");
                match first {
                    Some(first) => {
                        let first = if measured { Ok(first) } else { over(first, &right, &near) };
                        first.and_then(|first| check(&git, &first, &right, &near, own)).map_err(wrong)?
                    }
                    None if right.is_empty() && near.found.is_empty() => {}
                    None => return Err(format!("{op:?}: nothing is shown at first")),
                }
                // What the card says of the tool stands beside the answer, and only where the tool gave none.
                if whole.tool.is_some() && (!right.is_empty() || matches!(does, Answers(_)) && !is_out) {
                    return Err(format!("{op:?}: it answered, and yet {:?}", whole.tool));
                }
                let whole = Peeked { indexed: today.indexed, tool: None, ..whole };
                let whole = if measured { Ok(whole) } else { over(whole, &right, &today) };
                whole.and_then(|whole| check(&git, &whole, &right, &today, own)).map_err(wrong)?;

                match does {
                    _ if is_out => {}
                    Ends("refuses") if started => in_a_row = 0,
                    Ends(_) => {
                        in_a_row += 1;
                        if !soon(|| keeper.running().is_empty() && tool.alive() == 0) {
                            return Err(format!("{op:?}: it still runs"));
                        }
                    }
                    _ => in_a_row = 0,
                }
            }
        }
    }
    let left = sh(&root, &["status", "--porcelain", "--ignored"]);
    let ours = left.lines().all(|l| {
        FILES.iter().any(|f| l.contains(f.rsplit(['/', ' ']).next().unwrap())) || l.contains("deep/")
    });
    if !ours {
        return Err(format!("something was written in the project:\n{left}"));
    }
    drop(keeper);
    match tool.alive() {
        0 => Ok(()),
        n => Err(format!("{n} still run")),
    }
}

fn op() -> impl Strategy<Value = Op> {
    let names = || prop::collection::btree_set(0..NAMES.len(), 0..=2);
    prop_oneof![
        3 => (0..FILES.len(), names(), 0..3u8).prop_map(|(file, names, value)| Op::Write(file, names, value)),
        2 => (0..3u8).prop_map(Op::Value),
        1 => (0..FILES.len()).prop_map(Op::Remove),
        1 => Just(Op::Commit),
        5 => (
            0..FILES.len(),
            prop_oneof![3 => 0..OWN, 2 => Just(OWN)],
            prop::option::of(0..2usize),
            prop_oneof![2 => prop::sample::select(DOES[..6].to_vec()), 3 => prop::sample::select(DOES.to_vec())],
        )
            .prop_map(|(file, name, ago, does)| Op::Click(file, name, ago, does)),
    ]
}

/// The files that are there from the start, committed and with another value on disk.
fn ops() -> impl Strategy<Value = Vec<Op>> {
    let start = prop::collection::vec(prop::collection::btree_set(0..NAMES.len(), 0..=2), FILES.len());
    (start, prop::collection::vec(op(), 4..14)).prop_map(|(start, ops)| {
        let written = start.into_iter().enumerate().map(|(file, names)| Op::Write(file, names, 0));
        written.chain([Op::Commit, Op::Value(1)]).chain(ops).collect()
    })
}

/// Every case starts git and a few programs.
fn cases() -> ProptestConfig {
    let config = oracle::config();
    ProptestConfig { cases: config.cases / 64, ..config }
}

proptest! {
    #![proptest_config(cases())]

    #[test]
    fn an_exact_answer_is_the_tool_s_or_there_is_none(measured: bool, ops in ops()) {
        let judged = run(measured, &ops);
        prop_assert!(judged.is_ok(), "{}", judged.unwrap_err());
    }
}

#[test]
fn the_check_sees_a_wrong_answer() {
    let (_dir, work, _) = repo();
    let git = Git::open(&work).unwrap();
    let texts = Texts::from([(0, ([0, 1].into(), 7))]);
    support::tool::files_of(git.root(), &[(FILES[0], &text(0, &texts[&0]))]);
    let today = peek::near(&git, FILES[0], "two", None, None, LINES);
    let exact = |line: u32| {
        let mut got = today.clone();
        (got.found[0].why, got.found[0].line) = (Why::Exact, line);
        got
    };
    let right = model(&texts, 0, 1);
    assert_eq!(right, [(FILES[0].to_string(), 4, "/* 🦀 ü */ export const two = 7;".to_string())]);
    assert_eq!(check(&git, &exact(4), &right, &today, false), Ok(()));
    assert!(check(&git, &exact(3), &right, &today, false).is_err(), "another line");
    assert!(check(&git, &today, &right, &today, false).is_err(), "not the tool's");
    assert!(check(&git, &exact(4), &[], &today, false).is_err(), "the tool named none");
    let ours = Peeked { found: vec![exact(4).found[0].clone(), exact(3).found[0].clone()], ..today.clone() };
    let left = Peeked { found: vec![exact(3).found[0].clone()], ..today.clone() };
    assert!(over(ours.clone(), &right, &left).is_ok());
    assert!(over(exact(4), &right, &left).is_err(), "ours is gone");
    assert!(over(ours, &right, &today).is_err(), "one that is not ours");
    let older = model(&[(0, ([0, 1].into(), 9))].into(), 0, 1);
    assert!(check(&git, &exact(4), &older, &today, false).is_err(), "the line of another version");
}
