//! Law: whatever a person's agent writes as the rules of a language, and whatever a file of it holds, reading it ends in its
//! budget and without a panic; what it says is of the text (each colour on whole characters, in order, none over another;
//! each declaration on a line that is there, and no shorter than that line); nothing in a comment or a string is declared; and a
//! declaration whose brackets are balanced goes on exactly to the line that closes them.
//!
//! Source: decided 2026-12-26: a wrong or broken file never hurts another language and never blocks the window, and patterns get
//! limits. The crash that a trial agent met: a closing line shorter than the indent of the member above it.
//! Domain: rules out of a pool of signs, words and patterns, with signs that begin alike, that are letters, that are doubled to
//! escape and that never close; texts out of a pool of pieces with tabs, spaces, wide characters, `\r` and brackets that do not
//! match. Held apart: whether a name is the right one, and the file itself (`oracle_intel_taught.rs`).
//! Reference: a text that is written from a list of what it declares, each with the line that it ends on.
//! Production path: `Words::{check, parse, colours, found_by, locals_in, local, import_lines, name_at}`, as a file is read by.
//! Prove it rejects: `the_check_sees_a_block_that_ends_too_soon`.

mod oracle;

use std::time::{Duration, Instant};

use murdock_core::intel::symbols::Kind;
use murdock_core::intel::words::{Declares, Quoted, Rules, Words};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;

const SIGNS: [&str; 12] = ["//", "#", "#!", "--", "/*", "*/", "\"", "'", "\"\"\"", "REM", "«", "{"];
const PATTERNS: [&str; 8] = [
    r"^\s*(?:pub\s+)?fn\s+(?<name>\w+)",
    r"^\s*(?<name>\w+)\s*:",
    r"(?<name>\w+)\s*[,;]",
    r"(?<name>)",
    r"(?<name>.*)",
    r"^\s*\w+\s+(?<name>\w+)\s*=",
    r"(?<name>[a-z?é]+)\(",
    r"(a|b)*(?<name>c+)$",
];
const PIECES: [&str; 30] = [
    "fn", "pub", "Word", "a", "naïve", "x1", "9", " ", "  ", "\t", "\t\t", "\n", "\n", "\n", "\r\n", "{",
    "}", "(", ")", "[", "]", ":", ",", ";", "=", "?", "\\", "é«", "\u{feff}", "𝒳",
];

fn sign() -> impl Strategy<Value = String> {
    select(&SIGNS[..]).prop_map(String::from)
}

fn some(of: &'static [&'static str]) -> impl Strategy<Value = Vec<String>> {
    vec(select(of).prop_map(String::from), 0..4)
}

fn rules() -> impl Strategy<Value = Rules> {
    let quoted =
        (sign(), prop::option::of(sign()), prop::option::of(select(vec!["\\", "'", "\""])), any::<bool>());
    let quoted = quoted.prop_map(|(open, close, escape, lines)| Quoted {
        open,
        close,
        escape: escape.map(String::from),
        lines,
    });
    let kind = || {
        select(vec!["function", "class", "enum", "variant", "field", "constant", "module"])
            .prop_map(String::from)
    };
    let declares = (kind(), select(&PATTERNS[..]), vec(kind(), 0..2));
    let declares = declares.prop_map(|(kind, line, inside)| Declares { kind, line: line.into(), inside });
    let signs = (
        (vec(sign(), 0..3), vec(sign(), 0..2)),
        vec(sign(), 0..2),
        vec((sign(), sign()).prop_map(|(a, b)| [a, b]), 0..3),
        vec(quoted, 0..3),
    );
    let words = (some(&["fn", "pub", "a"]), some(&["Word", "x1"]), select(vec!["", "?", "-?", "."]));
    let patterns = (some(&PATTERNS), prop::option::of(some(&PATTERNS)), vec(declares, 0..5));
    (signs, words, patterns, any::<[bool; 3]>()).prop_map(|(signs, words, patterns, is)| Rules {
        line_comments: signs.0.0,
        first_comments: signs.0.1,
        not_comments: signs.1,
        block_comments: signs.2,
        nested_comments: is[0],
        strings: signs.3,
        in_names: words.2.into(),
        keywords: words.0,
        types: words.1,
        constants: Vec::new(),
        any_case: is[1],
        capitals_are_types: is[2],
        imports: patterns.0,
        locals: patterns.1,
        declares: patterns.2,
    })
}

fn text() -> impl Strategy<Value = String> {
    let piece = prop_oneof![4 => select(&PIECES[..]), 1 => select(&SIGNS[..])];
    vec(piece, 0..120).prop_map(|all| all.concat())
}

fn read(rules: &Rules, text: &str) -> Result<(), TestCaseError> {
    let words = Words::new(rules.clone());
    prop_assert!(words.check().is_ok(), "{:?}", words.check());
    let began = Instant::now();
    let parsed = words.parse(text);
    let lines = text.split('\n').count() as u32;
    for (n, sym) in parsed.symbols.iter().enumerate() {
        prop_assert!(
            sym.start == sym.line && 1 <= sym.line && sym.line <= sym.end && sym.end <= lines,
            "{sym:?} of {lines}"
        );
        prop_assert!(text.split('\n').nth(sym.line as usize - 1).unwrap().contains(&sym.name), "{sym:?}");
        prop_assert!(sym.parent.is_none_or(|parent| parent < n), "{sym:?}");
    }
    let mut last = 0;
    for (range, token) in words.colours(text) {
        prop_assert!(last <= range.start && range.start < range.end, "{range:?} {token:?} behind {last}");
        prop_assert!(text.get(range.clone()).is_some(), "{range:?} cuts a character");
        last = range.end;
    }
    let found: usize = words.found_by(text).iter().map(Vec::len).sum();
    prop_assert_eq!(found, parsed.symbols.len());
    words.locals_in(text);
    words.import_lines(text);
    for (n, said) in text.split('\n').enumerate() {
        for (at, c) in said.char_indices() {
            let whole = words.name_at(said, at..at + c.len_utf8());
            prop_assert!(whole.is_none_or(|range| said.get(range).is_some()));
        }
        if let Some((line, column)) = words.local(text, "a", (n as u32 + 1, 3)) {
            let there = text.split('\n').nth(line as usize - 1).and_then(|said| said.get(column as usize..));
            prop_assert!(there.is_some_and(|rest| rest.to_lowercase().starts_with('a')), "{line}:{column}");
        }
    }
    prop_assert!(began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());
    Ok(())
}

/// A thing that is declared: how it is written, what stands before it, what is in it.
#[derive(Debug, Clone)]
struct Thing {
    is_a_block: bool,
    is_brace_below: bool,
    noise: usize,
    inner: Vec<Thing>,
}

fn thing() -> impl Strategy<Value = Thing> {
    let one = |inner: BoxedStrategy<Vec<Thing>>| {
        (any::<bool>(), any::<bool>(), 0..6usize, inner).prop_map(
            |(is_a_block, is_brace_below, noise, inner)| Thing {
                is_a_block: is_a_block || !inner.is_empty(),
                is_brace_below,
                noise,
                inner,
            },
        )
    };
    one(Just(Vec::new()).boxed()).prop_recursive(4, 24, 4, move |inner| one(vec(inner, 0..4).boxed()))
}

/// Writes `things`, and beside it each name with the line it is on and the one it ends on.
fn write(
    things: &[Thing],
    indent: &str,
    unit: &str,
    out: &mut Vec<String>,
    names: &mut Vec<(String, u32, u32)>,
) {
    // Each says a name that is not declared: in a comment, in a string, and in one that spans lines.
    const NOISE: [&str; 6] = ["", "// fn no {", "say(\"fn no { }}\")", "/* fn no\nfn no } */", "public:", ""];
    for thing in things {
        out.extend(NOISE[thing.noise].split('\n').map(|line| match line {
            "public:" | "fn no } */" => line.to_string(),
            _ => format!("{indent}{line}"),
        }));
        let (name, at) = (format!("n{}", names.len()), out.len() as u32 + 1);
        names.push((name.clone(), at, at));
        let own = names.len() - 1;
        if !thing.is_a_block {
            out.push(format!("{indent}fn {name}(a);"));
            continue;
        }
        if thing.is_brace_below {
            out.push(format!("{indent}fn {name}(a,"));
            out.push(format!("{indent}{unit}b)"));
            out.push(format!("{indent}{{"));
        } else {
            out.push(format!("{indent}fn {name}(a) {{"));
        }
        write(&thing.inner, &format!("{indent}{unit}"), unit, out, names);
        out.push(format!("{indent}}}"));
        names[own].2 = out.len() as u32;
    }
}

fn braces() -> Rules {
    let declares =
        Declares { kind: "function".into(), line: r"^\s*fn\s+(?<name>\w+)".into(), inside: Vec::new() };
    Rules {
        line_comments: vec!["//".into()],
        block_comments: vec![["/*".into(), "*/".into()]],
        strings: vec![Quoted { open: "\"".into(), close: None, escape: Some("\\".into()), lines: false }],
        keywords: vec!["fn".into()],
        declares: vec![declares],
        ..Rules::default()
    }
}

fn found(text: &str) -> Vec<(String, u32, u32)> {
    let parsed = Words::new(braces()).parse(text);
    assert!(parsed.symbols.iter().all(|s| s.kind == Kind::Function));
    parsed.symbols.into_iter().map(|s| (s.name, s.line, s.end)).collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: oracle::config().cases / 4, ..oracle::config() })]

    #[test]
    fn any_rules_read_any_text(rules in rules(), text in text()) {
        read(&rules, &text)?;
    }

    #[test]
    fn a_block_is_as_long_as_it_is(things in vec(thing(), 1..5), unit in select(vec!["  ", "   ", "\t", "", "        "])) {
        let (mut out, mut names) = (Vec::new(), Vec::new());
        write(&things, "", unit, &mut out, &mut names);
        let text = out.join("\n");
        prop_assert_eq!(found(&text), names, "{}", text);
    }
}

#[test]
fn the_check_sees_a_block_that_ends_too_soon() {
    let things = [Thing {
        is_a_block: true,
        is_brace_below: false,
        noise: 0,
        inner: vec![Thing { is_a_block: false, is_brace_below: false, noise: 4, inner: Vec::new() }],
    }];
    let (mut out, mut names) = (Vec::new(), Vec::new());
    write(&things, "", "  ", &mut out, &mut names);
    names[0].2 -= 1;
    assert_ne!(found(&out.join("\n")), names);
}

/// A quarter of a megabyte that is as bad as it gets for each step: nothing closes, everything matches.
#[test]
fn a_big_file_ends_in_its_budget() {
    let names_all = |line: &str| Declares { kind: "field".into(), line: line.into(), inside: Vec::new() };
    let rules = Rules {
        strings: vec![
            Quoted { open: "'".into(), close: None, escape: Some("\\".into()), lines: true },
            Quoted { open: "\"".into(), close: Some("«".into()), escape: None, lines: true },
        ],
        block_comments: vec![["/*".into(), "*/".into()]],
        nested_comments: true,
        declares: vec![names_all(r"(?<name>\w+)"), names_all(r"(\w+\s*)*(?<name>x+)$")],
        locals: Some(vec![r"(?<name>\w+)".into()]),
        ..Rules::default()
    };
    let words = Words::new(rules);
    for piece in ["a b c d\n", "{\n", "\"' \\", "/* ", " a\n", "a {\n  b\n", "x ", "((((\n))\n"] {
        let text = piece.repeat((1 << 18) / piece.len());
        let began = Instant::now();
        words.parse(&text);
        words.colours(&text);
        words.local(&text, "a", (9999, 1));
        assert!(began.elapsed() < Duration::from_secs(60), "{piece:?} took {:?}", began.elapsed());
    }
}

#[test]
fn a_sign_for_the_start_of_a_line_is_one_nowhere_else() {
    let rules =
        Rules { first_comments: vec!["*".into()], line_comments: vec!["!".into()], ..Rules::default() };
    let words = Words::new(rules);
    let of =
        |text: &str| words.colours(text).into_iter().map(|(at, _)| text[at].to_string()).collect::<Vec<_>>();
    assert_eq!(
        of("* all of it\n\t * and this\na * b * c\r\n* last"),
        ["* all of it", "* and this", "* last"]
    );
    assert_eq!(of("a ! b * c"), ["! b * c"]);
}
