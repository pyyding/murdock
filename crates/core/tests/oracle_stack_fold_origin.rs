//! Laws: what somebody took off a branch on origin is on no branch there after a fold, unless its plan said so;
//! and every ref a fold moves, there or here, was named in its plan at the commit it was at. One that stops
//! changes nothing. What a person is told of one names no commit.
//!
//! Source: `docs/stacking-model.md` decision 24; review r1 of "a fold says why", 2026-12-19.
//! Domain: main ← alpha ← beta ← gamma ← delta, and sigma on alpha, of one to three commits each, with a pull
//! request each or none, here or in a clone made since. beta is folded into alpha. First a branch may be deleted on
//! origin and made again without its last commit. Before the plan then up to four things, and maybe one between it
//! and the yes: somebody takes one to three commits off a branch on origin, in one push or several heard of one by
//! one, or puts one on, and it is fetched or not; a branch here is put on origin's, what was taken off it moves onto
//! another, or its last commit is amended, or it gets one, is pushed or the stack is restacked.
//! Held apart: a commit squashed into another here; a branch made again after more than that happened to it; a push
//! that comes while the fold runs (`oracle_stack_teammate`); trunk, and what went under the branch (`stack_fold.rs`).
//! Reference: each commit adds a file named as it is, so the trees on origin say what is there, squashed or not;
//! what each branch had there since it was last pushed from here is kept beside the repository.
//! Production path: `fold::{plan, run}`, and `Plan::{costs, says_where}`, which every surface shows.
//! Prove it rejects: either goes red with a fold that looks at its own two branches alone or names only those
//! that sat on it. Rarer faults have a plain case each in `stack_fold.rs`.

mod oracle;
mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::git::journal::Recording;
use murdock_core::stack::{fold, push_branch, restack, submit_all};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy)]
enum Does {
    /// Whether each is heard of here before the next.
    Off(usize, usize, bool),
    On(usize),
    Fetch,
    Drop(usize),
    /// Off there, gone here too, and picked onto the third one here.
    Moved(usize, usize, usize),
    Here(usize),
    Amend(usize),
    Push(usize),
    Restack,
}
use Does::*;

type Files = BTreeSet<String>;
type Refs = BTreeMap<String, String>;

struct World {
    _t: tempfile::TempDir,
    work: PathBuf,
    origin: PathBuf,
    git: Recording,
    forge: FakeForge,
    /// What each branch had on origin since it was last pushed from here.
    had: BTreeMap<String, Files>,
    n: usize,
}

impl World {
    fn new(c: &Case) -> Self {
        let Case { host, commits, prs, cloned, again, .. } = *c;
        let (t, mut work, mut git) = repo();
        family(&work, &git, commits);
        let (forge, origin) = (FakeForge::new(host), t.path().join("origin.git"));
        forge.moves_refs(&origin);
        match prs {
            true => drop(submit_all(&git, &forge, &asks_nobody(&git)).unwrap()),
            false => FAMILY.iter().for_each(|(b, _)| drop(push_branch(&git, b).unwrap())),
        }
        if cloned {
            work = t.path().join("clone");
            git = clones(&origin, &work);
        }
        let mut w = Self { _t: t, work, origin, git, forge, had: BTreeMap::new(), n: 0 };
        w.saw();
        if let Some(i) = again {
            made_again(&w.work, &w.origin, FAMILY[i].0);
        }
        w
    }

    fn there(&self, branch: &str) -> Files {
        sh(&self.origin, &["ls-tree", "--name-only", branch]).lines().map(str::to_string).collect()
    }

    fn saw(&mut self) {
        for (b, _) in FAMILY {
            let now = self.there(b);
            self.had.entry(b.into()).or_default().extend(now);
        }
    }

    fn does(&mut self, what: Does) {
        self.n += 1;
        let name = |i: usize| FAMILY[i].0;
        match what {
            Off(i, n, heard) => {
                for _ in 0..n {
                    if heard {
                        self.does(Fetch);
                    }
                    // A branch that is not on origin any more is another thing.
                    let left = sh(&self.origin, &["rev-list", "--count", &format!("main..{}", name(i))]);
                    if left != "0" {
                        takes_off(&self.origin, name(i));
                    }
                }
            }
            On(i) => puts_on(&self.origin, name(i), &format!("theirs-{}", self.n)),
            Fetch => drop(sh(&self.work, &["fetch", "-q", "origin"])),
            Drop(i) => self.drops(name(i)),
            Moved(i, n, to) => {
                self.does(Fetch);
                let was = sh(&self.origin, &["rev-parse", name(i)]);
                self.does(Off(i, n, false));
                self.drops(name(i));
                sh(&self.work, &["checkout", "-q", name(to)]);
                let gone = sh(&self.work, &["rev-list", "--reverse", &format!("{}..{was}", name(i))]);
                for c in gone.lines().filter(|c| !self.git.is_ancestor(c, name(to))) {
                    let file = sh(&self.work, &["log", "-1", "--format=%s", c]);
                    if self.work.join(file).exists() {
                        continue;
                    }
                    if !git_ok(&self.work, &["cherry-pick", c]) {
                        // It stops at one that adds nothing, and `--empty=drop` came with 2.45. A clash fails here.
                        sh(&self.work, &["diff", "--quiet", "HEAD"]);
                        sh(&self.work, &["cherry-pick", "--skip"]);
                    }
                }
                sh(&self.work, &["checkout", "-q", "main"]);
            }
            Here(i) => {
                sh(&self.work, &["checkout", "-q", name(i)]);
                adds(&self.work, &format!("here-{}", self.n));
                sh(&self.work, &["checkout", "-q", "main"]);
            }
            Amend(i) => {
                // One that has no commit of its own has none to amend.
                let own = sh(&self.work, &["rev-list", "--count", &format!("{}..{}", FAMILY[i].1, name(i))]);
                if own != "0" {
                    amends(&self.work, name(i), &sh(&self.work, &["log", "-1", "--format=%s", name(i)]));
                }
            }
            Push(i) => {
                let was = tips(&self.origin);
                push_branch(&self.git, name(i)).ok();
                // One that moves nothing puts nothing back, nor takes it off.
                if tips(&self.origin) != was {
                    self.had.remove(name(i));
                }
            }
            Restack => drop(restack(&self.git, "alpha")),
        }
        self.saw();
    }

    /// What somebody took off is dropped here as well.
    fn drops(&self, branch: &str) {
        sh(&self.work, &["fetch", "-q", "origin"]);
        sh(&self.work, &["branch", "-f", branch, &format!("origin/{branch}")]);
    }

    fn all(&self) -> (Refs, Refs, usize) {
        (tips(&self.work), tips(&self.origin), self.forge.writes().len())
    }
}

fn does() -> impl Strategy<Value = Does> {
    let b = || 0..FAMILY.len();
    prop_oneof![
        3 => (b(), 1..=3usize, any::<bool>()).prop_map(|(i, n, heard)| Off(i, n, heard)),
        3 => (b(), 1..=3usize, prop::sample::select(vec![1, 1, 2, 0])).prop_map(|(i, n, to)| Moved(i, n, to)),
        1 => b().prop_map(On),
        1 => Just(Fetch),
        3 => b().prop_map(Drop),
        1 => b().prop_map(Here),
        2 => b().prop_map(Amend),
        1 => b().prop_map(Push),
        1 => Just(Restack),
    ]
}

#[derive(Debug, Clone)]
struct Case {
    host: ProviderKind,
    commits: [usize; 5],
    prs: bool,
    cloned: bool,
    again: Option<usize>,
    before: Vec<Does>,
    between: Option<Does>,
}

fn case() -> impl Strategy<Value = Case> {
    (
        prop::sample::select(ProviderKind::ALL.to_vec()),
        prop::array::uniform5(1..=3usize),
        prop::bool::weighted(0.9),
        prop::bool::weighted(0.3),
        prop::option::weighted(0.1, 0..FAMILY.len()),
        prop::collection::vec(does(), 0..=4),
        prop::option::weighted(0.4, does()),
    )
        .prop_map(|(host, commits, prs, cloned, again, before, between)| Case {
            host,
            commits,
            prs,
            cloned,
            again,
            before,
            between,
        })
}

struct Went {
    said: Vec<String>,
    /// Here and on origin, before and after.
    here: (Refs, Refs),
    origin: (Refs, Refs),
    /// What each branch had lost on origin when the yes came, and has after it.
    back: BTreeMap<String, Files>,
}

fn under(branch: &str) -> &'static [&'static str] {
    match branch {
        "alpha" => &[],
        "gamma" => &["alpha", "beta"],
        "delta" => &["alpha", "beta", "gamma"],
        _ => &["alpha"],
    }
}

/// What a fold did that was shown and run. One that stops has changed nothing, and one that runs does not stop.
fn folds(c: &Case) -> Result<Option<Went>, TestCaseError> {
    let mut w = World::new(c);
    c.before.iter().for_each(|d| w.does(*d));
    let was = w.all();
    let Ok(plan) = fold::plan(&w.git, &w.forge, "beta") else {
        prop_assert_eq!(w.all(), was);
        return Ok(None);
    };
    c.between.iter().for_each(|d| w.does(*d));
    let was = w.all();
    let files = |w: &World| FAMILY.map(|(b, _)| (b.to_string(), w.there(b)));
    let before = files(&w);
    let Ok(report) = fold::run(&w.git, &w.forge, &plan, None) else {
        prop_assert_eq!(w.all(), was);
        return Ok(None);
    };
    prop_assert!(report.stopped.is_none(), "{:?}", report);
    let id = |w: &str| w.len() >= 7 && w.bytes().all(|b| b.is_ascii_hexdigit());
    let names_one = |text: &str| text.split(|c: char| !c.is_alphanumeric()).any(id);
    let plain = [vec![plan.sums_up()], plan.plain()].concat().join("\n");
    prop_assert!(!names_one(&plain), "a commit is named: {}", plain);
    prop_assert!(plan.moves.iter().all(|m| plain.contains(&m.branch)), "a branch is not named: {}", plain);
    prop_assert!(plan.deeds.iter().all(|d| plain.contains(&format!("#{}", d.pr))), "one is not: {}", plain);
    prop_assert!(
        plan.puts_back.iter().filter_map(|b| b.commit.as_ref()).all(|c| plain.contains(&c.message.subject))
    );
    let told = plan.told(report).told();
    prop_assert!(!names_one(&told), "a commit is named: {}", told);
    prop_assert!(told.starts_with("Folded ") && !told.contains(" → "), "{}", told);
    let (here, origin, _) = w.all();
    let there: BTreeMap<_, _> = before.iter().cloned().collect();
    let back = before.into_iter().zip(files(&w)).map(|((b, then), (_, now))| {
        let mut lost: Files = w.had[&b].difference(&then).cloned().collect();
        // Somebody moved it down, and it is on origin still.
        under(&b).iter().for_each(|u| lost.retain(|f| !there[*u].contains(f)));
        (b, lost.intersection(&now).cloned().collect())
    });
    let said = plan.costs().into_iter().chain(plan.says_where()).collect();
    Ok(Some(Went { said, back: back.collect(), here: (was.0, here), origin: (was.1, origin) }))
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn what_was_taken_off_comes_back_only_where_the_plan_said_so(c in case()) {
        let Some(went) = folds(&c)? else { return Ok(()) };
        let said: Files = went.said.iter().filter_map(|l| {
            let (what, on) = l.strip_prefix("Puts ")?.split_once("\" back on ")?;
            Some(format!("{} on {}", what.split_once('"')?.1, on.split_once(',')?.0))
        }).collect();
        let back: Files = went.back.iter().flat_map(|(b, f)| f.iter().map(move |f| format!("{f} on {b}"))).collect();
        // With no pull request nothing goes there, and it is said all the same.
        prop_assert!(if c.prs { back == said } else { back.is_empty() }, "{:?} came back, and said: {:?}", back, went.said);
    }

    #[test]
    fn every_ref_a_fold_moves_was_named_at_the_commit_it_was_at(c in case()) {
        let Some(went) = folds(&c)? else { return Ok(()) };
        for (b, at) in went.here.0.iter().filter(|(b, _)| *b != "beta") {
            let of = |refs: &Refs| refs.get(b).cloned();
            let named = |how: &str| went.said.iter().any(|l| {
                l.split([' ', ',']).any(|w| w == b) && l.contains(how) && l.contains(&format!("at {}", &at[..12]))
            });
            prop_assert_eq!(of(&went.here.1).as_ref() != Some(at), named(""), "{} here: {:?}", b, went.said);
            if of(&went.origin.0) != of(&went.origin.1) {
                prop_assert!(named("push"), "{} on origin: {:?}", b, went.said);
                prop_assert_eq!(of(&went.origin.1), of(&went.here.1), "{}", b);
            }
        }
        prop_assert_eq!(went.origin.0.get("beta"), went.origin.1.get("beta"));
    }
}
