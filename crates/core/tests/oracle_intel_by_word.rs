//! Law: a click on a name that is written somewhere else never gives nothing, and says no more than is so.
//!
//! Every place shown is a line that writes the word, none is shown twice or is the pressed one, the count is that of the
//! lines; a file is only called the same where it is, another spelling differs in no more than capitals, signs and
//! the plural; one place at most is said to look like where the name is made, and it is the first; nothing found so is
//! called more than by word; and what was shown first stays first. A language whose declarations are read and its variables
//! not shows the lines that write the word too, and its declaration goes before one that only looks like it, unless
//! that stands in the pressed file.
//!
//! Source: decided 2026-12-25: a language nobody prepared is answered too.
//! Domain: up to six files, in a language nobody knows, one that is only coloured, one that is read by name, one of whose names
//! only the declared are read (a makefile) and one with no ending, in two folders, each line writing one of seven names in one of ten ways; pressed anywhere it is written.
//! Reference: the lines of the files, looked through with a plain search.
//! Production path: `Click::first`, `Click::whole` and `Click::uses`, behind the card, `intel peek` and the phone.
//! Prove it rejects: `the_check_sees_a_place_that_is_not_there`.

mod oracle;
mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use murdock_core::git::Git;
use murdock_core::intel::click::{Click, Patience, Pressed};
use murdock_core::intel::index::Index;
use murdock_core::intel::peek::{How, Peeked, Why};
use proptest::prelude::*;
use support::tool::files_of;
use support::{repo, sh};

const NAMES: [&str; 7] = ["load", "Order", "orders", "order", "order-row", "OrderRow", "$left"];
const FILES: [&str; 10] = [
    "a/one.zzz",
    "a/order.zzz",
    "b/OrderRow.zzz",
    "a/page.json",
    "a/one.ts",
    "b/orders.ts",
    "LICENSE",
    "b/load.zzz",
    "a/Makefile",
    "b/more.mk",
];
const LINES: [&str; 12] = [
    "make NAME(a) {",
    "  NAME = 1",
    "  let b = NAME(a)",
    "// NAME of old",
    "  say \"NAME here\"",
    "<NAME a=\"1\" />",
    "function NAME() {}",
    "a.NAME, NAME",
    "NAME? b = a?.NAME",
    "",
    "NAME = b",
    "NAME: $(NAME)",
];

type Tree = BTreeMap<&'static str, Vec<(usize, usize)>>;

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Where `word` stands whole in `line`.
fn whole(line: &str, word: &str) -> Vec<usize> {
    let is_whole =
        |at: &usize| !line[..*at].ends_with(is_word) && !line[at + word.len()..].starts_with(is_word);
    line.match_indices(word).map(|(at, _)| at).filter(is_whole).collect()
}

/// Its declarations are read, its variables are not.
fn is_make(path: &str) -> bool {
    path.ends_with("Makefile") || path.ends_with(".mk")
}

fn alike(name: &str) -> String {
    let plain: String = name.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    plain.trim_end_matches('s').to_string()
}

struct Asked<'a> {
    files: &'a BTreeMap<&'static str, Vec<String>>,
    path: &'a str,
    line: u32,
}

fn holds(
    asked: &Asked,
    first: Option<&Peeked>,
    whole_answer: &Peeked,
    uses: usize,
    word: &str,
) -> Result<(), TestCaseError> {
    let Asked { files, path, line } = *asked;
    let word = word.trim_start_matches('$');
    let of = |word: &str| -> BTreeSet<(&str, u32)> {
        let lines =
            files.iter().flat_map(|(path, lines)| lines.iter().zip(1u32..).map(move |(l, n)| (*path, n, l)));
        lines.filter(|(_, _, l)| !whole(l, word).is_empty()).map(|(path, n, _)| (path, n)).collect()
    };
    let is_elsewhere = of(word).iter().any(|at| *at != (path, line));
    prop_assert!(
        !is_elsewhere || !whole_answer.found.is_empty() || uses > 0,
        "{word} is written elsewhere: {whole_answer:?}"
    );
    if is_make(path) {
        prop_assert!(
            !is_elsewhere || whole_answer.is_a_word || !whole_answer.found.is_empty(),
            "{word} is written elsewhere, and no row says so"
        );
        let is_guessed = whole_answer.found.first().is_some_and(|d| d.why == Why::Made && d.path != path);
        let declared = whole_answer.found.iter().find(|d| d.how() == How::ByName && is_make(&d.path));
        let declared = declared.filter(|d| d.why != Why::OtherSpelling);
        prop_assert!(!is_guessed || declared.is_none(), "a guess before {declared:?}");
    }
    prop_assert_eq!(whole_answer.nothing.is_some(), whole_answer.found.is_empty());
    let mut seen = BTreeSet::new();
    let name = whole_answer.name.trim_start_matches('$');
    for (ix, d) in whole_answer.found.iter().enumerate() {
        prop_assert!(seen.insert((d.path.clone(), d.line)), "twice: {}", d.place());
        let stem = d.path.rsplit('/').next().unwrap().split('.').next().unwrap();
        match d.why {
            Why::Made | Why::Written => {
                prop_assert!((d.path.as_str(), d.line) != (path, line), "the pressed line itself");
                prop_assert!(
                    of(name).contains(&(d.path.as_str(), d.line)),
                    "{} does not write {name}",
                    d.place()
                );
                prop_assert_eq!(d.how(), How::ByWord);
            }
            Why::FileName => prop_assert_eq!(alike(stem), alike(name)),
            Why::OtherSpelling if d.how() == How::ByWord => prop_assert_eq!(alike(stem), alike(name)),
            // The name alone, without what it stands in: `make.order`.
            Why::OtherSpelling => {
                prop_assert_eq!(alike(d.qualified.rsplit('.').next().unwrap()), alike(name))
            }
            _ => {}
        }
        prop_assert!(d.why != Why::Made || ix == 0, "{} is no guess to stand behind another", d.place());
    }
    if let Some(places) = &whole_answer.places {
        let all = of(name);
        let is_alone = all.len() == 1;
        let files: BTreeSet<&str> = all.iter().map(|(path, _)| *path).collect();
        let want = if is_alone { (0, 0) } else { (all.len(), files.len()) };
        prop_assert_eq!((places.places, places.files), want, "{}", name);
    }
    if let Some(was) = first.and_then(|first| first.found.first()) {
        let now = whole_answer.found.first().map(|d| (&d.path, d.line));
        prop_assert_eq!(now, Some((&was.path, was.line)), "the first answer went away");
    }
    Ok(())
}

fn write(work: &std::path::Path, tree: &Tree) -> BTreeMap<&'static str, Vec<String>> {
    let mut files = BTreeMap::new();
    for (path, lines) in tree {
        let lines: Vec<String> =
            lines.iter().map(|(line, name)| LINES[*line].replace("NAME", NAMES[*name])).collect();
        let at = work.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, lines.join("\n")).unwrap();
        files.insert(*path, lines);
    }
    sh(work, &["add", "-A"]);
    files
}

fn ask(
    git: &Git,
    index: &Index,
    name: &str,
    path: &str,
    line: u32,
    column: usize,
) -> (Option<Peeked>, Peeked, usize) {
    let pressed = Pressed::named(name, Some(path)).at(git, line, Some(column + 1));
    assert!(pressed.spot.is_some(), "{path}:{line} does not say {name}");
    let patience = Patience { with: Duration::ZERO, without: Duration::ZERO };
    let mut click = Click::asking(|_| None, git.clone(), pressed, patience);
    let first = click.first().map(|first| first.peeked);
    let whole = click.whole(index);
    let uses = click.uses(index, &whole).len();
    (first, whole, uses)
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn a_word_written_elsewhere_is_shown(
        tree in proptest::collection::btree_map(
            proptest::sample::select(&FILES[..]),
            proptest::collection::vec((0..LINES.len(), 0..NAMES.len()), 1..8),
            1..7,
        ),
    ) {
        let (_tmp, work, git) = repo();
        let files = write(&work, &tree);
        let index = Index::build(&git).unwrap();
        for (path, lines) in &files {
            for (text, line) in lines.iter().zip(1u32..) {
                // The two halves of `order-row` are pressed on their own.
                for name in ["load", "Order", "orders", "order", "row", "OrderRow", "$left"] {
                    let Some(at) = whole(text, name).into_iter().next() else { continue };
                    let (first, answer, uses) = ask(&git, &index, name, path, line, at);
                    let asked = Asked { files: &files, path, line };
                    holds(&asked, first.as_ref(), &answer, uses, name).map_err(|e| {
                        TestCaseError::fail(format!("{name} at {path}:{line} of {files:#?}: {e}"))
                    })?;
                }
            }
        }
    }
}

#[test]
fn the_check_sees_a_place_that_is_not_there() {
    let (_tmp, work, git) = repo();
    let files =
        write(&work, &BTreeMap::from([("a/one.zzz", vec![(0, 0), (2, 0)]), ("b/load.zzz", vec![(4, 0)])]));
    let index = Index::build(&git).unwrap();
    let (first, whole, uses) = ask(&git, &index, "load", "a/one.zzz", 2, 10);
    let asked = Asked { files: &files, path: "a/one.zzz", line: 2 };
    holds(&asked, first.as_ref(), &whole, uses, "load").unwrap();
    assert_eq!(whole.found[0].why, Why::Made);

    let breaks: [fn(&mut Peeked); 5] = [
        |p| p.found.clear(),
        |p| p.found[0].line = 2,
        |p| p.found.swap(0, 1),
        |p| p.found.push(p.found[0].clone()),
        |p| p.places.as_mut().unwrap().places = 9,
    ];
    for (n, spoil) in breaks.into_iter().enumerate() {
        let mut wrong = whole.clone();
        spoil(&mut wrong);
        assert!(holds(&asked, first.as_ref(), &wrong, 0, "load").is_err(), "{n}");
    }
}

/// The plan's own examples, in files that nothing here reads.
#[test]
fn what_a_person_sees() {
    let (_tmp, work, git) = repo();
    let files = [
        ("models/order.zzz", "class Order\n  belongs_to :customer\nend\n"),
        ("models/customer.zzz", "class Customer\n  has_many :orders\nend\n"),
        ("pages/list.zzz", "<order-row a=\"@user.orders\" />\n<a href=\"order_path\">\n"),
        ("pages/OrderRow.zzz", "<li>one</li>\n"),
        ("pages/one.zzz", "@user = Customer.find(1)\nshow order_path(@user)\nshow total(@user)\n"),
        ("sums.zzz", "def total(of)\n  of.total\nend\n"),
    ];
    files_of(&work, &files);
    sh(&work, &["add", "-A"]);
    let index = Index::build(&git).unwrap();
    for (name, from, line, want, why) in [
        ("orders", "models/customer.zzz", 2, "models/order.zzz:1", Why::OtherSpelling),
        ("row", "pages/list.zzz", 1, "pages/OrderRow.zzz:1", Why::FileName),
        ("user", "pages/list.zzz", 1, "pages/one.zzz:1", Why::Written),
        ("order_path", "pages/one.zzz", 2, "pages/list.zzz:2", Why::Written),
        ("total", "pages/one.zzz", 3, "sums.zzz:1", Why::Written),
    ] {
        let text = files.iter().find(|f| f.0 == from).unwrap().1.lines().nth(line - 1).unwrap();
        let (_, answer, _) = ask(&git, &index, name, from, line as u32, whole(text, name)[0]);
        let first = &answer.found[0];
        assert_eq!((first.place().as_str(), first.why), (want, why), "{name}");
        assert_eq!(answer.how(), Some(How::ByWord), "{name}");
    }
}

fn seen(git: &Git, name: &str, from: &str, line: u32, column: usize) -> (Vec<String>, Peeked) {
    let (_, answer, _) = ask(git, &Index::build(git).unwrap(), name, from, line, column);
    (answer.found.iter().map(|d| d.place()).collect(), answer)
}

/// A sign after a name may be no part of it.
#[test]
fn a_sign_hides_no_line_that_makes_the_name() {
    let (_tmp, work, git) = repo();
    std::fs::write(work.join("order.zzz"), "class Order {\n}\n").unwrap();
    std::fs::write(work.join("page.zzz"), "Order? a;\nOrder? b;\n").unwrap();
    std::fs::write(work.join("sum.zzz"), "def valid?\n  true\nend\n").unwrap();
    std::fs::write(work.join("use.zzz"), "go if valid?\n").unwrap();
    std::fs::write(work.join("jq.zzz"), "$('#a')\nother line\n$('#b')\n").unwrap();
    sh(&work, &["add", "-A"]);
    let (places, _) = seen(&git, "Order", "page.zzz", 1, 0);
    assert_eq!(places, ["page.zzz:2", "order.zzz:1"]);
    let (places, _) = seen(&git, "valid", "use.zzz", 1, 6);
    assert_eq!(places, ["sum.zzz:1"]);
    // `$` is a name of its own.
    let (places, _) = seen(&git, "$", "jq.zzz", 1, 0);
    assert_eq!(places, ["jq.zzz:3"]);
}

/// What cannot be read is no answer, and what is not listed is counted.
#[test]
fn the_count_is_of_lines_that_can_be_shown() {
    let (_tmp, work, git) = repo();
    std::fs::write(work.join("logo.png"), [0xff, 0, 0xfe]).unwrap();
    std::fs::write(work.join("page.zzz"), "<i class=\"logo\">\n").unwrap();
    std::fs::write(work.join("many.zzz"), "put(orders)\n".repeat(26)).unwrap();
    std::fs::write(work.join("one.ts"), "export class Order {}\n").unwrap();
    sh(&work, &["add", "-A"]);
    let (places, answer) = seen(&git, "logo", "page.zzz", 1, 10);
    assert!(places.is_empty() && answer.places.is_none() && answer.nothing.is_some(), "{answer:?}");
    let (_, answer) = seen(&git, "orders", "many.zzz", 1, 4);
    let lines = answer.found.iter().filter(|d| d.path == "many.zzz").count();
    assert_eq!((answer.found.len(), lines + answer.more), (24, 25), "{:?}", answer.places);
}

/// A language whose variables are not read: what it declares goes first, and the lines that write the word stand behind.
#[test]
fn a_declaration_and_a_guess_each_know_something() {
    let (_tmp, work, git) = repo();
    std::fs::write(work.join("Makefile"), "include sub.mk\nall: $(flags)\n\techo $(flags) $${part}\n")
        .unwrap();
    std::fs::write(work.join("sub.mk"), "flags = -O2\nother:\n\tfor part in a b; do echo $${part}; done\n")
        .unwrap();
    sh(&work, &["add", "-A"]);
    let (places, answer) = seen(&git, "flags", "Makefile", 2, 7);
    assert_eq!(places, ["sub.mk:1", "Makefile:3"]);
    assert_eq!(answer.how(), Some(How::ByName));
    // Declared by nobody who is read: once this was nothing.
    let (places, answer) = seen(&git, "part", "Makefile", 3, 18);
    assert_eq!(places, ["sub.mk:3"]);
    assert_eq!(answer.how(), Some(How::ByWord));
    // Made in the pressed file, as far as its line says, and declared in another.
    std::fs::write(work.join("near.mk"), "define run\n\tlet flags = 1\n\tgo flags\n\tstop flags\nendef\n")
        .unwrap();
    // Declared twice.
    std::fs::write(work.join("two.mk"), "each: out\n\nout: all\n\nout = $(wildcard *.c)\n\nall: out\n")
        .unwrap();
    std::fs::write(work.join("three.mk"), "use: out\n").unwrap();
    sh(&work, &["add", "-A"]);
    let mut said = Vec::new();
    for (name, f, l, c) in [("flags", "near.mk", 4, 6), ("out", "two.mk", 7, 5), ("out", "three.mk", 1, 5)] {
        let (_, answer) = seen(&git, name, f, l, c);
        said.push(answer.found.iter().take(2).map(|d| (d.place(), d.why)).collect::<Vec<_>>());
    }
    let row = |place: &str, why| (place.to_string(), why);
    assert_eq!(
        said,
        [
            [row("near.mk:2", Why::Made), row("sub.mk:1", Why::SameFolder)],
            [row("two.mk:3", Why::SameFile), row("two.mk:5", Why::SameFile)],
            [row("two.mk:5", Why::SameFolder), row("two.mk:3", Why::SameFolder)],
        ]
    );
}

/// What the look at the lines must not take from what is declared: a file the reader imports, a name with a dash in it, and
/// a word of the language.
#[test]
fn the_lines_take_nothing_from_what_is_declared() {
    let (_tmp, work, git) = repo();
    let money = "syntax = \"proto3\";\nmessage Money {\n  string a = 1;\n}\n";
    let files = [
        ("shop/cart.proto", "import \"common/money.proto\";\nmessage Cart {\n  Money total = 1;\n}\n"),
        ("common/money.proto", money),
        ("shop/old.proto", money),
        ("Makefile", "all: build-docker\nbuild:\n\tgo\nbuild-docker: build\n\tgo\nci: run-all\n"),
        ("mk/x.mk", "run-all:\n\tgo\n"),
    ];
    files_of(&work, &files);
    sh(&work, &["add", "-A"]);
    let index = Index::build(&git).unwrap();
    for (name, from, line, column, want) in [
        ("Money", "shop/cart.proto", 3, 2, "common/money.proto:2"),
        ("build", "Makefile", 1, 5, "Makefile:4"),
        ("run", "Makefile", 6, 4, "mk/x.mk:1"),
    ] {
        let (first, answer, _) = ask(&git, &index, name, from, line, column);
        assert_eq!((answer.found[0].place().as_str(), answer.how()), (want, Some(How::ByName)), "{answer:?}");
        assert!(first.is_none_or(|first| first.found[0].place() == want), "{name}");
    }
    let (_, answer, _) = ask(&git, &index, "message", "shop/cart.proto", 2, 0);
    assert!(answer.is_a_word && answer.found.is_empty(), "{answer:?}");
}
