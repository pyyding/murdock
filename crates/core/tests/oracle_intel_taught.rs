//! Law: whatever is written in the folder of a taught language, a try ends without a panic and says either that all of it
//! passes or what is wrong, each fault in one line, of a file that is there, on a line it has. What is read afterwards is what
//! passed last: a folder that fails takes nothing from the language as it was read before, and nothing from another.
//!
//! Source: decided 2026-12-26: a wrong or broken file never hurts another language, and its error names file, line and what to
//! write instead; `code-intelligence.md`, "A language the person taught".
//! Domain: the example that the app prints, with up to four edits in its `language.toml` and sample: a line gone, twice, moved or
//! cut short, a piece gone, a word put for another, and pieces that TOML and patterns stumble on. Held apart: whether a person
//! understands what a fault says; a parser (`a_language_with_a_parser_…` in `intel_taught.rs`).
//! Reference: the folder of a second language and the pack that passed, both as they were before.
//! Production path: `taught::{take_up, all}`, as `packs try`, `packs status` and Settings › Languages call them.
//! Prove it rejects: `the_check_sees_a_fault_on_no_line`.

mod oracle;

use std::path::Path;

use murdock_core::intel::pack;
use murdock_core::intel::taught::{self, EXAMPLE, Fault, Stands};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;

const ODD: [&str; 25] = [
    "",
    "\"",
    "'",
    "'''",
    "[",
    "]",
    "[[declares]]",
    "[words]",
    "[grammar]",
    "(",
    "(?<name>",
    "\\",
    "é",
    "\u{0}",
    "\r",
    "=",
    "#",
    "\n",
    "2",
    "[[try]]",
    "inside = [\"class\", 3]",
    "locals = []",
    "{1,99999}",
    "files = [\"tly\", \"tol\"]",
    "[tool]",
];

#[derive(Debug, Clone)]
enum Edit {
    LineGone(usize),
    LineTwice(usize),
    LineMoved(usize, usize),
    CutHere(usize),
    Put(usize, &'static str),
    Instead(usize, usize),
}

fn edit() -> impl Strategy<Value = Edit> {
    let n = || 0..10_000usize;
    prop_oneof![
        3 => n().prop_map(Edit::LineGone),
        2 => n().prop_map(Edit::LineTwice),
        2 => (n(), n()).prop_map(|(a, b)| Edit::LineMoved(a, b)),
        1 => n().prop_map(Edit::CutHere),
        4 => (n(), select(&ODD[..])).prop_map(|(at, odd)| Edit::Put(at, odd)),
        3 => (n(), n()).prop_map(|(a, b)| Edit::Instead(a, b)),
    ]
}

fn edited(text: &str, edit: &Edit) -> String {
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let (many, place) = (lines.len().max(1), |at: usize| {
        (at % (text.len() + 1)..).find(|at| text.is_char_boundary(*at)).unwrap()
    });
    let words: Vec<(usize, &str)> = text
        .match_indices(|c: char| !c.is_whitespace())
        .map(|(at, _)| at)
        .filter_map(|at| {
            let is_first = at == 0 || text[..at].ends_with(char::is_whitespace);
            is_first.then(|| (at, text[at..].split_whitespace().next().unwrap()))
        })
        .collect();
    match *edit {
        _ if text.is_empty() => {}
        Edit::LineGone(at) => _ = lines.remove(at % many),
        Edit::LineTwice(at) => lines.insert(at % many, lines[at % many]),
        Edit::LineMoved(from, to) => {
            let line = lines.remove(from % many);
            lines.insert(to % many, line);
        }
        Edit::CutHere(at) => return text[..place(at)].to_string(),
        Edit::Put(at, odd) => return format!("{}{odd}{}", &text[..place(at)], &text[place(at)..]),
        Edit::Instead(..) if words.is_empty() => {}
        Edit::Instead(a, b) => {
            let ((at, old), (_, new)) = (words[a % words.len()], words[b % words.len()]);
            return format!("{}{new}{}", &text[..at], &text[at + old.len()..]);
        }
    }
    lines.concat()
}

fn write(dir: &Path, files: &[(String, String)]) {
    for (path, text) in files {
        std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        std::fs::write(dir.join(path), text).unwrap();
    }
}

/// The example under another name and ending, so that both can be here.
fn example(ending: &str) -> Vec<(String, String)> {
    let own =
        |text: &str| text.replace(".tly", &format!(".{ending}")).replace("\"tly\"", &format!("\"{ending}\""));
    EXAMPLE.iter().map(|(path, text)| (own(path), own(text))).collect()
}

fn says_where(fault: &Fault, dir: &Path) -> Result<(), String> {
    let Fault { file, line, says } = fault;
    if says.trim().is_empty() || says.contains('\n') {
        return Err(format!("it says {says:?}"));
    }
    let Some(line) = line else { return Ok(()) };
    let lines =
        std::fs::read_to_string(dir.join(file)).map_err(|e| format!("{file}: {e}"))?.split('\n').count();
    if (1..=lines).contains(line) {
        Ok(())
    } else {
        Err(format!("{file} has {lines} lines, and it is on {line}"))
    }
}

struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Home {
        let home = Home(tempfile::tempdir().unwrap());
        for (name, ending) in [("tally", "tly"), ("tolly", "tol")] {
            write(&home.dir(name), &example(ending));
            assert_eq!(home.take_up(name).faults, [], "{name}");
        }
        home
    }

    fn dir(&self, name: &str) -> std::path::PathBuf {
        self.0.path().join("languages").join(name)
    }

    fn take_up(&self, name: &str) -> taught::Tried {
        taught::take_up(name, &self.0.path().join("languages"), &self.0.path().join("packs")).unwrap()
    }

    /// What is installed under the name.
    fn installed(&self, name: &str) -> Vec<String> {
        let dir = self.0.path().join("packs").join(format!("{name}@{}", taught::VERSION));
        ["pack.toml", pack::WORDS].map(|file| std::fs::read_to_string(dir.join(file)).unwrap()).to_vec()
    }

    fn stands(&self, name: &str) -> Stands {
        let rows = taught::all(&self.0.path().join("languages"), &self.0.path().join("packs"));
        rows.into_iter().find(|row| row.name == name).unwrap().stands
    }
}

fn hold(home: &Home, edits: &[(usize, Edit)]) -> Result<(), TestCaseError> {
    let dir = home.dir("tally");
    let mut files = example("tly");
    write(&dir, &files);
    home.take_up("tally");
    let before = (home.installed("tally"), home.installed("tolly"));
    for (which, edit) in edits {
        // Mostly the file with the rules.
        let file = &mut files[which.saturating_sub(4).min(2)].1;
        *file = edited(file, edit);
    }
    write(&dir, &files);
    let tried = home.take_up("tally");
    prop_assert_eq!(tried.ok, tried.faults.is_empty());
    for fault in &tried.faults {
        prop_assert!(says_where(fault, &dir).is_ok(), "{fault:?}: {:?}", says_where(fault, &dir));
    }
    if !tried.ok {
        prop_assert_eq!(home.installed("tally"), before.0.clone(), "what passed before is gone");
        let is_told = matches!(home.stands("tally"), Stands::Other { .. });
        prop_assert!(is_told || home.stands("tally") == Stands::Read, "{:?}", home.stands("tally"));
    } else {
        prop_assert_eq!(home.stands("tally"), Stands::Read);
        prop_assert!(tried.clicks.iter().all(|click| click.ok));
    }
    prop_assert_eq!(home.installed("tolly"), before.1);
    prop_assert_eq!(home.stands("tolly"), Stands::Read);
    Ok(())
}

/// One test, as a process tries one language at a time.
#[test]
fn a_folder_that_is_wrong_says_where_and_harms_nothing() {
    let home = Home::new();
    let config = ProptestConfig { cases: oracle::config().cases / 16, ..oracle::config() };
    let mut runner = proptest::test_runner::TestRunner::new(config);
    let edits = vec((0..7usize, edit()), 1..5);
    if let Err(e) = runner.run(&edits, |edits| hold(&home, &edits)) {
        panic!("{e}");
    }
}

#[test]
fn the_check_sees_a_fault_on_no_line() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &example("tly"));
    let of = |line, says: &str| Fault { file: taught::FILE.into(), line: Some(line), says: says.into() };
    assert!(says_where(&of(3, "wrong"), dir.path()).is_ok());
    assert!(says_where(&of(9999, "wrong"), dir.path()).is_err());
    assert!(says_where(&of(3, " "), dir.path()).is_err());
}
