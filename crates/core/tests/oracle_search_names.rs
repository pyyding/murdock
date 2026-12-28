//! Law: typing a name finds it, first when it is typed whole, and each letter more keeps it
//! (`fuzzy::rank`).
//!
//! Source: `docs/search.md`, "Names" (2026-12-14): a name typed whole is first; separators, capitals
//! and accents typed or not are never read; letters in a run come before letters apart; words go
//! in any order; one letter wrong finds a name where nothing holds what was typed; the same list
//! and the same letters give the same order, however few of it are asked for.
//! Domain: lists of up to 23 paths made from a small alphabet of words, so that they share
//! letters, folders and file names; long lists (over the size a thread is started for) apart.
//! Held apart: which of two names that fit equally well is wanted, and how looser fits rank
//! among themselves. Those are tastes: `testdata/search/queries.txt` keeps them by example.
//! Reference: `squash`, a text as its small letters and digits alone, and `holds`, a search of it
//! for what was typed that knows where words begin.
//! Production path: `murdock_core::fuzzy::rank`, behind the palette, Open file, the repository and
//! people pickers, `murdock members` and the phone's file search.
//! Prove it rejects: `the_reference_tells_a_run_from_letters_apart`.

mod oracle;

use murdock_core::fuzzy::{Field, Query, rank};
use proptest::prelude::*;

const WORDS: [&str; 14] = [
    "docker",
    "compose",
    "package",
    "pack",
    "User",
    "user",
    "controller",
    "Com",
    "json",
    "cart",
    "12",
    "0102",
    "café",
    "Kernel",
];
const JOINS: [&str; 6] = ["-", "_", ".", "", "/", "/"];

fn squash(s: &str) -> String {
    s.to_lowercase().replace('é', "e").chars().filter(char::is_ascii_alphanumeric).collect()
}

/// Where in `squash(s)` a word begins.
fn begins(s: &str) -> Vec<usize> {
    let s = s.replace('é', "e");
    let words = regex::Regex::new("[A-Z]?[a-z]+|[A-Z]+|[0-9]+").unwrap();
    words.find_iter(&s).map(|w| squash(&s[..w.start()]).len()).collect()
}

/// `s` has `typed` in a run, from the start of a word, or going on into another only where a word
/// begins in `typed` too.
fn holds(s: &str, typed: &str) -> bool {
    let (letters, begins) = (squash(s), begins(s));
    let (typed, meant) = (squash(typed), self::begins(typed));
    (0..letters.len()).filter(|k| letters[*k..].starts_with(&typed)).any(|k| {
        let mut over = begins.iter().filter(|b| (k + 1..k + typed.len()).contains(b));
        begins.contains(&k) || over.all(|b| meant.contains(&(b - k)))
    })
}

fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn path() -> impl Strategy<Value = String> {
    let more =
        prop::collection::vec((prop::sample::select(&JOINS[..]), prop::sample::select(&WORDS[..])), 0..5);
    (prop::sample::select(&WORDS[..]), more)
        .prop_map(|(first, more)| more.iter().fold(first.to_string(), |p, (j, w)| format!("{p}{j}{w}")))
}

fn paths() -> impl Strategy<Value = Vec<String>> {
    prop::collection::btree_set(path(), 1..24).prop_map(|s| s.into_iter().collect::<Vec<_>>()).prop_shuffle()
}

fn find<'a>(typed: &str, list: &'a [String], max: usize) -> Vec<&'a str> {
    let fit = |r: &mut murdock_core::fuzzy::Reader, p: &String| r.fit(&[Field::Path(p)]);
    rank(&Query::new(typed), list, max, fit).into_iter().map(|(ix, _)| list[ix].as_str()).collect()
}

fn all<'a>(typed: &str, list: &'a [String]) -> Vec<&'a str> {
    find(typed, list, list.len())
}

fn cut(s: &str, at: prop::sample::Index) -> String {
    let n = s.chars().count();
    s.chars().take(at.index(n) + 1).collect()
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn a_name_typed_whole_is_first(list in paths(), at: prop::sample::Index) {
        let want = at.get(&list);
        for typed in [want.as_str(), name_of(want)] {
            let first = all(typed, &list)[0].to_lowercase();
            prop_assert!(
                first == typed.to_lowercase() || name_of(&first) == typed.to_lowercase(),
                "{typed} found {first} first in {list:?}"
            );
        }
    }

    #[test]
    fn one_more_letter_of_the_name_never_loses_it(list in paths(), at: prop::sample::Index, n: prop::sample::Index) {
        let want = at.get(&list);
        for typed in [cut(want, n), cut(name_of(want), n), cut(&squash(want), n), cut(&squash(name_of(want)), n)] {
            prop_assert!(all(&typed, &list).contains(&want.as_str()), "{typed} lost {want} in {list:?}");
        }
    }

    #[test]
    fn separators_capitals_and_accents_never_matter(
        list in paths(),
        at: prop::sample::Index,
        n: prop::sample::Index,
        join in prop::sample::select(&["-", "_", ".", "/", "--"][..]),
    ) {
        let plain = cut(&squash(at.get(&list)), n);
        let spread: String = plain.chars().flat_map(|c| [c.to_string().to_uppercase(), join.to_string()]).collect();
        // A run that began inside a word may go on over an edge that was typed, and only then.
        if list.iter().any(|p| holds(p, &plain) != holds(p, &spread)) {
            return Ok(());
        }
        // Which spelling was typed only tells names apart that are typed whole.
        let ranked = |typed: &str| -> Vec<&str> {
            let whole = |p: &&str| squash(p) == plain || squash(name_of(p)) == plain;
            all(typed, &list).into_iter().filter(|p| !whole(p)).collect()
        };
        prop_assert_eq!(ranked(&plain), ranked(&spread));
        prop_assert_eq!(all(&plain, &list).len(), all(&spread, &list).len());
    }

    #[test]
    fn every_run_is_found_and_before_letters_apart(list in paths(), at: prop::sample::Index, from: prop::sample::Index, n in 1usize..9) {
        let letters = squash(at.get(&list));
        let from = from.index(letters.len());
        let typed = &letters[from..(from + n).min(letters.len())];
        let found = all(typed, &list);
        let runs = list.iter().filter(|p| holds(p, typed)).count();
        let (first, rest) = found.split_at(runs.min(found.len()));
        prop_assert!(first.iter().all(|p| holds(p, typed)), "{typed}: {found:?}");
        prop_assert!(!rest.iter().any(|p| holds(p, typed)), "{typed}: {found:?}");
    }

    #[test]
    fn any_piece_of_a_name_as_it_is_written_finds_it(list in paths(), at: prop::sample::Index, from: prop::sample::Index, n in 1usize..12) {
        let want = at.get(&list);
        let from = from.index(want.chars().count());
        let typed: String = want.chars().skip(from).take(n).collect();
        if !squash(&typed).is_empty() {
            prop_assert!(all(&typed, &list).contains(&want.as_str()), "{typed} lost {want}");
            prop_assert!(Query::new(&typed).held_by(&[want]), "{typed} is not in {want}");
        }
    }

    #[test]
    fn words_go_in_any_order(list in paths(), a in path(), b in path()) {
        let (one, other) = (format!("{a} {b}"), format!("{b} {a}"));
        let whole = |p: &&str| [&one, &other].iter().any(|t| squash(p) == squash(t) || squash(name_of(p)) == squash(t));
        let ranked = |t: &str| -> Vec<&str> { all(t, &list).into_iter().filter(|p| !whole(p)).collect() };
        // A name that starts with both is typed all but its ending, one way round only.
        let mut sets = [ranked(&one), ranked(&other)];
        sets.iter_mut().for_each(|s| s.sort_unstable());
        prop_assert_eq!(&sets[0], &sets[1]);
    }

    #[test]
    fn asking_for_fewer_gives_the_first_of_them(list in paths(), typed in path(), n: prop::sample::Index, max in 1usize..10) {
        let typed = cut(&typed, n);
        let few = find(&typed, &list, max);
        let more = all(&typed, &list);
        prop_assert_eq!(&few[..], &more[..max.min(more.len())]);
    }

    #[test]
    fn one_letter_wrong_still_finds_a_name_alone(want in path(), at: prop::sample::Index, how in 0u8..4) {
        let mut typed: Vec<char> = squash(name_of(&want)).chars().collect();
        // Too short to be one letter wrong.
        if typed.len() < 6 {
            return Ok(());
        }
        let at = 1 + at.index(typed.len() - 2);
        // A wrong digit is another number.
        if typed[at].is_numeric() || typed[at + 1].is_numeric() {
            return Ok(());
        }
        match how {
            0 => typed[at] = 'q',
            1 => typed.insert(at, 'q'),
            2 => drop(typed.remove(at)),
            _ => typed.swap(at, at + 1),
        }
        let typed: String = typed.into_iter().collect();
        prop_assert_eq!(all(&typed, std::slice::from_ref(&want)), [want.as_str()], "{}", typed);
    }

    #[test]
    fn what_is_lit_is_what_was_typed(list in paths(), typed in path(), n: prop::sample::Index) {
        let typed = cut(&squash(&typed), n);
        let query = Query::new(&typed);
        for p in &list {
            let lit: String = query.lit(&[Field::Path(p)])[0].iter().map(|r| &p[r.clone()]).collect();
            let lit = squash(&lit);
            let one_off = typed.len() >= 4 && lit.len() + 1 >= typed.len() && lit.len() <= typed.len();
            prop_assert!(lit == typed || lit.is_empty() || one_off, "{typed} lit {lit} in {p}");
            if holds(p, &typed) {
                prop_assert_eq!(&lit, &typed);
            }
        }
    }
}

#[test]
fn a_list_shared_out_between_threads_is_ranked_as_one() {
    let list: Vec<String> =
        (0..20_000).map(|n| format!("src/{}/{}-{n}.rs", WORDS[n % 14], WORDS[n % 11])).collect();
    for typed in ["docker", "dockercom", "usrctl", "dockar", "12"] {
        let found = all(typed, &list);
        assert!(!found.is_empty());
        let mut back = list.clone();
        back.reverse();
        let mut turned = all(typed, &back);
        let mut found = found;
        assert_eq!(found.len(), turned.len(), "{typed}: the order given changes nothing but ties");
        found.sort_unstable();
        turned.sort_unstable();
        assert_eq!(found, turned);
    }
}

#[test]
fn the_reference_tells_a_run_from_letters_apart() {
    assert!(holds("docker-compose.yml", &squash("docker_Com")));
    assert!(!holds("docker-compose.yml", "dcom"));
    assert!(holds("config.rs", "fig") && !holds("joan-adams", "ana"), "inside one word, not over two");
    assert!(holds("webhook-url.ts", "hook-url") && !holds("webhook-url.ts", "hookurl"), "unless typed so");
    assert_eq!(all("dcom", &["docker-compose.yml".to_string()]), ["docker-compose.yml"]);
    assert_eq!(all("12", &["0102.sql".to_string()]), [""; 0], "no digit is left out");
    assert_eq!(all("ocm", &["docker-compose.yml".to_string()]), [""; 0], "apart only from a word's start");
}
