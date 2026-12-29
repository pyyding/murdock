//! Law: an answer that finds nothing says why, in one line, and one that finds something gives no such reason.
//!
//! Source: decided 2026-12-24, as the card said only that nothing was found.
//! Domain: files in languages that are read, that are coloured alone, that are not here yet, that nothing reads, and with no
//! ending; a file that is gone, and none; names that are declared, imported from the project, from a library that is not
//! installed, from a file that is gone, built in, a word of the language, or nowhere; bare, on a value, on what a call
//! gives; asked with the place they were pressed and without.
//! Reference: whether the answer holds a declaration.
//! Production path: `peek::peek` and `peek::near`, behind the card, `intel peek` and the phone.
//! Prove it rejects: `the_check_sees_a_missing_reason`.

mod oracle;
mod support;

use murdock_core::brand::{self, NAME};
use murdock_core::intel::index::Index;
use murdock_core::intel::peek::{self, LINES, Peeked, Spot};
use proptest::prelude::*;
use support::tool::{files_of, spot_at};
use support::{own_home, repo, sh};

const FILES: [(&str, &str); 12] = [
    (
        "a.ts",
        "import { total } from './sums';\nimport { z } from 'zod';\nimport { gone } from './gone';\nfunction here(row: string) {\n  return load().rows(total(row.size), Promise, z.string(), gone);\n}\n",
    ),
    ("sums.ts", "export { total } from './more';\n"),
    ("A.java", "import com.acme.Gone;\nclass A {\n  String here(Gone row) { return row.total(); }\n}\n"),
    ("a.py", "import zod\ndef here(row):\n    return load().rows(len(row.total), zod.string())\n"),
    ("a.rs", "use zod::string;\nfn here(row: &str) -> String {\n    load().rows(row.total, string())\n}\n"),
    (
        "a.go",
        "package a\n\nimport \"example.com/zod\"\n\nfunc here(row string) int { return len(zod.string(row)) }\n",
    ),
    ("a.html", "<b (click)=\"here(total)\">row</b>\n"),
    ("a.json", "{\"here\": \"total\"}\n"),
    ("a.yaml", "here: total\n"),
    ("a.adoc", "= Totals\n"),
    ("a.zzz", "here total\n"),
    ("LICENSE", "here total\n"),
];
const NAMES: [&str; 14] = [
    "here", "total", "z", "zod", "string", "gone", "Gone", "rows", "row", "Promise", "String", "len",
    "return", "nowhere",
];

fn holds(answer: &Peeked) -> Result<(), TestCaseError> {
    let says = answer.nothing.as_deref();
    prop_assert_eq!(answer.found.is_empty(), says.is_some());
    if let Some(says) = says {
        prop_assert!(says.ends_with('.'), "{}", says);
        prop_assert!(says.len() > 10 && !says.contains(['\n', '{', '}']), "{}", says);
        prop_assert!(says.matches('`').count() % 2 == 0, "{}", says);
    }
    Ok(())
}

/// The place in `text` where `name` is written the `nth` time.
fn spot(text: &str, name: &str, nth: usize) -> Option<Spot> {
    let all: Vec<usize> = text.match_indices(name).map(|(at, _)| at).collect();
    let at = *all.get(nth % all.len().max(1))?;
    Some(spot_at(text, at))
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 64, ..oracle::config() })]

    #[test]
    fn an_empty_answer_says_why(
        there in proptest::collection::vec(proptest::bool::weighted(0.8), FILES.len()),
        asks in proptest::collection::vec(
            (0..=FILES.len(), 0..NAMES.len(), 0..5usize, proptest::option::of(0..4usize)), 24,
        ),
    ) {
        let (_tmp, work, git) = repo();
        for ((path, text), _) in FILES.iter().zip(&there).filter(|(_, there)| **there) {
            std::fs::write(work.join(path), text).unwrap();
        }
        sh(&work, &["add", "-A"]);
        let index = Index::build(&git).unwrap();
        for (from, name, on, pressed) in asks {
            let (from, name) = (FILES.get(from), NAMES[name]);
            let on = [None, None, Some("row"), Some("z"), Some("String")][on];
            let pressed = pressed.and_then(|nth| spot(from?.1, name, nth));
            let from = from.map(|f| f.0);
            holds(&peek::peek(&git, &index, name, from, on, pressed.as_ref(), LINES))?;
            if let Some(from) = from {
                holds(&peek::near(&git, from, name, on, pressed.as_ref(), LINES))?;
            }
        }
    }
}

#[test]
fn the_check_sees_a_missing_reason() {
    assert!(holds(&Peeked::partial("x", Vec::new())).is_err());
}

/// Each kind of reason, as a person reads it.
#[test]
fn the_reasons_in_words() {
    let (_tmp, work, git) = repo();
    files_of(&work, &FILES);
    sh(&work, &["add", "-A"]);
    let index = Index::build(&git).unwrap();
    let says = |from: &str, name: &str, on: Option<&str>| {
        let text = FILES.iter().find(|f| f.0 == from).map_or("", |f| f.1);
        let pressed = spot(text, name, 0);
        peek::peek(&git, &index, name, Some(from), on, pressed.as_ref(), LINES).nothing.unwrap_or_default()
    };
    let n = index.files.len();
    for (from, name, on, want) in [
        ("a.ts", "z", None, "The library `zod` is not installed here. To get it: `npm install`.".to_string()),
        ("a.ts", "total", None, "`total` comes from sums.ts, which does not declare it itself.".into()),
        ("a.ts", "gone", None, "`./gone` stands for gone, and there is no such file here.".into()),
        ("a.ts", "Promise", None, "`Promise` is built into TypeScript, so no file here declares it.".into()),
        ("a.ts", "string", None, "`string` is a word of TypeScript itself.".into()),
        (
            "a.ts",
            "size",
            Some("row"),
            "It is not known here what `row` is, so its `size` cannot be looked up.".into(),
        ),
        (
            "a.ts",
            "rows",
            None,
            "What stands before `rows` is not known here, so it cannot be looked up.".into(),
        ),
        ("a.ts", "nowhere", None, format!("None of the {n} files read here declares `nowhere`.")),
        ("A.java", "String", None, "`String` is built into Java, so no file here declares it.".into()),
        ("a.json", "nowhere", None, format!("{NAME} colours JSON, and follows no names in it.")),
        ("a.yaml", "nowhere", None, format!("{NAME} colours YAML, and follows no names in it.")),
        ("a.adoc", "nowhere", None, format!("{NAME} does not read AsciiDoc yet.")),
        ("a.zzz", "nowhere", None, format!("{NAME} does not read .zzz files.")),
        ("LICENSE", "nowhere", None, format!("{NAME} does not read files called LICENSE.")),
        (
            "b.ts",
            "nowhere",
            None,
            "b.ts is not in the clone as it is now, so what it means by `nowhere` is not known.".into(),
        ),
    ] {
        assert_eq!(says(from, name, on), want, "{from} {name}");
    }
}

/// A reason is about what was pressed, not about what else has its name.
#[test]
fn a_name_that_is_only_called_the_same_gives_no_reason() {
    let (_tmp, work, git) = repo();
    let files = [
        ("a.rs", "fn here() {\n    let file = open();\n    file.header();\n}\n"),
        ("b.ts", "function here(location: Place) {\n  return location.city;\n}\n"),
        ("c.ts", "import { total } from './sums';\nexport const sum = api.get().total;\n"),
        ("d.py", "def here(frame):\n    return frame.query().format\n"),
        ("e.tsx", "import styles from './page.module.css';\nexport const page = styles.header;\n"),
        ("sums.ts", "export { total } from './more';\n"),
        ("page.module.css", ".header {}\n"),
    ];
    files_of(&work, &files);
    sh(&work, &["add", "-A"]);
    let index = Index::build(&git).unwrap();
    for (from, name, nth, on, want) in [
        (
            "a.rs",
            "header",
            0,
            Some("file"),
            "It is not known here what `file` is, so its `header` cannot be looked up.",
        ),
        (
            "b.ts",
            "city",
            0,
            Some("location"),
            "It is not known here what `location` is, so its `city` cannot be looked up.",
        ),
        (
            "c.ts",
            "total",
            1,
            None,
            "What stands before `total` is not known here, so it cannot be looked up.",
        ),
        (
            "d.py",
            "format",
            0,
            None,
            "What stands before `format` is not known here, so it cannot be looked up.",
        ),
    ] {
        let text = files.iter().find(|f| f.0 == from).unwrap().1;
        let found = peek::peek(&git, &index, name, Some(from), on, spot(text, name, nth).as_ref(), LINES);
        assert_eq!(found.nothing.as_deref(), Some(want), "{from}");
        assert!(found.library.is_none(), "{:?}", found.library);
    }
    let css = peek::peek(&git, &index, "header", Some("e.tsx"), Some("styles"), None, LINES).nothing.unwrap();
    assert_eq!(
        css,
        format!("`styles` comes from page.module.css, a kind of file {NAME} follows no names in.")
    );
}

/// What an import binds may be a library's whole module, or come out of a `require`.
#[test]
fn a_module_is_said_to_be_the_library_itself() {
    let (_tmp, work, git) = repo();
    let files = [
        ("package.json", "{\n  \"dependencies\": { \"glasswork\": \"1.0.0\", \"tints\": \"1.0.0\" }\n}\n"),
        (
            "a.ts",
            "import * as Glass from 'glasswork';\nimport * as Tints from 'tints';\nuse(Glass, Tints);\n",
        ),
        ("b.js", "const { pane } = require('tints');\npane();\n"),
        ("node_modules/glasswork/package.json", "{ \"version\": \"1.0.0\" }\n"),
        ("node_modules/glasswork/index.d.ts", "export declare const Glass: number;\n"),
        (
            "c.go",
            "package c\n\nimport (\n\t\"archive/zipped\"\n\t\"example.org/glass\"\n)\n\nvar x = glass.Pane\n",
        ),
    ];
    files_of(&work, &files);
    sh(&work, &["add", "package.json", "a.ts", "b.js", "c.go"]);
    let index = Index::build(&git).unwrap();
    for (from, name, want) in [
        ("a.ts", "Glass", "`Glass` is the library glasswork 1.0.0 itself."),
        ("a.ts", "Tints", "The library `tints` is not installed here. To get it: `npm install`."),
        ("b.js", "pane", "The library `tints` is not installed here. To get it: `npm install`."),
        (
            "c.go",
            "glass",
            "The library `example.org/glass` is not installed here. To get it: `go mod download`.",
        ),
    ] {
        let found = peek::peek(&git, &index, name, Some(from), None, None, LINES);
        assert_eq!(found.nothing.as_deref(), Some(want), "{name} in {from}");
    }
}

/// GitHub's machine has a JDK, and `String` was found in it.
#[test]
fn a_test_finds_nothing_of_the_machine_it_runs_on() {
    let home = own_home();
    assert!(brand::machine().starts_with(home));
    let bin = home.join("bin").display().to_string();
    let all = [
        ("JAVA_HOME", "/usr/lib/jvm/21"),
        ("PATH", &format!("{bin}:/usr/bin")),
        ("GOROOT", &bin),
        ("GOPROXY", "https://go.example"),
    ];
    let believed = brand::believed(all.map(|(name, value)| (name.to_string(), value.to_string())).into());
    let left = [("GOPROXY", "https://go.example"), ("GOROOT", &bin), ("PATH", &bin)];
    assert_eq!(
        believed.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect::<Vec<_>>(),
        left
    );
}
