//! Law: a change's files are read bottom-up, each test after what it covers
//! (`review::order::for_review`).
//!
//! Source: `review/order.rs`'s module doc — what is depended on before what depends on it,
//! each test after the source it covers, then docs and config, generated files last; nothing
//! anchored on the diff moves (`docs/review.md`, `order = "review"`).
//! Domain: up to eight code files with unique names importing each other with `use crate::…`
//! lines, acyclic or not; `_test.rs` files naming one of them; docs, config and lockfiles.
//! Reference: the order's promises checked as relations on the output, built from the input.
//! Production path: `murdock_core::review::order::for_review`, run on every change page.
//! Prove it rejects: `the_relations_tell_a_wrong_order_apart`.

mod oracle;

use murdock_core::review::kinds::{Kind, Rules};
use murdock_core::review::order::for_review;
use murdock_core::review::{Diff, FileDiff, FileStatus, Hunk, Line, LineKind, Scope};
use proptest::prelude::*;

const STEMS: [&str; 8] = ["alpha", "beta", "gamma", "delta", "omega", "sigma", "kappa", "zeta"];

fn file(path: &str, lines: &[String]) -> FileDiff {
    let lines = lines
        .iter()
        .enumerate()
        .map(|(i, t)| Line {
            kind: LineKind::Added,
            text: t.as_str().into(),
            old_no: None,
            new_no: Some(i as u32 + 1),
            no_newline: false,
            emphasis: vec![],
        })
        .collect::<Vec<_>>();
    FileDiff {
        path: path.into(),
        old_path: None,
        status: FileStatus::Added,
        binary: false,
        hunks: vec![Hunk {
            id: format!("{path}#1"),
            old_start: 0,
            old_count: 0,
            new_start: 1,
            new_count: lines.len() as u32,
            context: String::new(),
            lines,
        }],
        held: None,
    }
}

#[derive(Debug, Clone)]
struct Change {
    /// Code file index → the code files it imports.
    imports: Vec<Vec<usize>>,
    /// Tests, each naming a code file.
    tests: Vec<usize>,
    extras: Vec<&'static str>,
    /// The order the diff came in: a shuffle of every file.
    shuffle: Vec<usize>,
}

impl Change {
    fn files(&self) -> Vec<FileDiff> {
        let n = self.imports.len();
        let mut all: Vec<FileDiff> = (0..n)
            .map(|i| {
                let uses: Vec<String> =
                    self.imports[i].iter().map(|&d| format!("use crate::{};", STEMS[d])).collect();
                file(&format!("src/{}.rs", STEMS[i]), &uses)
            })
            .collect();
        all.extend(self.tests.iter().map(|&t| file(&format!("tests/{}_test.rs", STEMS[t]), &[])));
        all.extend(self.extras.iter().map(|p| file(p, &[])));
        self.shuffle.iter().map(|&i| all[i].clone()).collect()
    }
}

fn change() -> impl Strategy<Value = Change> {
    (1..=8usize)
        .prop_flat_map(|n| {
            (
                prop::collection::vec(prop::collection::vec(0..n, 0..3), n),
                prop::collection::vec(0..n, 0..4),
                prop::sample::subsequence(
                    vec!["docs/guide.md", "Cargo.toml", "Cargo.lock", "README.md"],
                    0..=4,
                ),
            )
        })
        .prop_map(|(imports, mut tests, extras)| {
            let imports = imports
                .into_iter()
                .enumerate()
                .map(|(i, mut d)| {
                    d.retain(|&x| x != i);
                    d.sort();
                    d.dedup();
                    d
                })
                .collect::<Vec<_>>();
            tests.sort();
            tests.dedup();
            Change { imports, tests, extras, shuffle: vec![] }
        })
        .prop_flat_map(|c| {
            let total = c.imports.len() + c.tests.len() + c.extras.len();
            (Just(c), Just((0..total).collect::<Vec<_>>()).prop_shuffle())
        })
        .prop_map(|(mut c, shuffle)| {
            c.shuffle = shuffle;
            c
        })
}

fn acyclic(imports: &[Vec<usize>]) -> bool {
    fn visit(i: usize, g: &[Vec<usize>], state: &mut [u8]) -> bool {
        match state[i] {
            1 => return false,
            2 => return true,
            _ => {}
        }
        state[i] = 1;
        let ok = g[i].iter().all(|&d| visit(d, g, state));
        state[i] = 2;
        ok
    }
    let mut state = vec![0; imports.len()];
    (0..imports.len()).all(|i| visit(i, imports, &mut state))
}

fn tier(path: &str) -> u8 {
    match Rules::default().kind_of(path) {
        Kind::Code | Kind::Tests => 0,
        Kind::Docs => 1,
        Kind::Config | Kind::Evals => 2,
        Kind::Generated => 3,
    }
}

/// Every promise the order makes, as relations between positions; `Err` names the one broken.
fn check(c: &Change, out: &[String]) -> Result<(), String> {
    let mut want: Vec<String> = c.files().into_iter().map(|f| f.path).collect();
    let mut got = out.to_vec();
    want.sort();
    got.sort();
    if want != got {
        return Err(format!("not the same files: {out:?}"));
    }
    let at = |p: &str| out.iter().position(|o| o == p).unwrap();
    if out.windows(2).any(|w| tier(&w[0]) > tier(&w[1])) {
        return Err(format!("tiers out of order: {out:?}"));
    }
    if acyclic(&c.imports) {
        for (i, deps) in c.imports.iter().enumerate() {
            for &d in deps {
                let (me, dep) = (format!("src/{}.rs", STEMS[i]), format!("src/{}.rs", STEMS[d]));
                if at(&dep) > at(&me) {
                    return Err(format!("{me} before the {dep} it uses: {out:?}"));
                }
            }
        }
    }
    for &t in &c.tests {
        let (test, src) = (format!("tests/{}_test.rs", STEMS[t]), format!("src/{}.rs", STEMS[t]));
        if at(&test) < at(&src) {
            return Err(format!("{test} before {src}: {out:?}"));
        }
        // Right after it: only tests between the source and its test.
        if out[at(&src) + 1..at(&test)].iter().any(|p| p.starts_with("src/")) {
            return Err(format!("{test} not right after {src}: {out:?}"));
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn a_change_reads_bottom_up_with_each_test_after_its_source(c in change()) {
        let mut diff = Diff { scope: Scope::Staged, files: c.files() };
        for_review(&mut diff, &Rules::default());
        let out: Vec<String> = diff.files.into_iter().map(|f| f.path).collect();
        prop_assert_eq!(check(&c, &out), Ok(()));
    }
}

#[test]
fn the_relations_tell_a_wrong_order_apart() {
    let c = Change {
        imports: vec![vec![1], vec![]],
        tests: vec![0],
        extras: vec!["Cargo.lock"],
        shuffle: vec![0, 1, 2, 3],
    };
    let good = ["src/beta.rs", "src/alpha.rs", "tests/alpha_test.rs", "Cargo.lock"].map(String::from);
    assert_eq!(check(&c, &good), Ok(()));
    for bad in [
        ["src/alpha.rs", "src/beta.rs", "tests/alpha_test.rs", "Cargo.lock"],
        ["src/beta.rs", "tests/alpha_test.rs", "src/alpha.rs", "Cargo.lock"],
        ["Cargo.lock", "src/beta.rs", "src/alpha.rs", "tests/alpha_test.rs"],
    ] {
        assert!(check(&c, &bad.map(String::from)).is_err(), "{bad:?}");
    }
}
