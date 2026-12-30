//! Law: by how many commits each ref is ahead of a commit, which refs have a commit, which a commit has, and what a
//! branch has that no other ref does are what git says of each pair alone, whatever git counts them and however little
//! of the history is read in one go.
//!
//! Source: a Mac's git 2.39 started one process for each branch, 2026-12-30.
//! Domain: up to fourteen commits from up to three first ones, merges of up to three, dates that go backwards; refs
//! here, on origin and on another remote, several at one commit; whole, shallow and partial clones; a commit that is
//! not here.
//! Reference: `git rev-list COMMIT` of each end, and `git rev-list --count A..B`.
//! Production path: `git/between.rs`, and the ways that `git/mod.rs` falls back on.
//! Prove it rejects: `a_floor_that_is_not_counted_right_is_told_apart`.

mod oracle;
mod support;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use murdock_core::git::{Git, Reach};
use murdock_core::trace::{Flow, Outcome};
use proptest::prelude::*;
use proptest::sample::Index;
use support::*;

#[derive(Debug, Clone)]
struct Made {
    parents: Vec<Index>,
    /// Hours after the one before it.
    later: i64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Cloned {
    Whole,
    Shallow(usize),
    /// Without the files, or without the trees too.
    Partial(&'static str),
}

#[derive(Debug, Clone)]
struct World {
    commits: Vec<Made>,
    here: Vec<Index>,
    origin: Vec<Index>,
    fork: Option<Index>,
    /// A tag of its own among the branches of origin, as a fetch may put one there.
    tag: Option<Index>,
    cloned: Cloned,
}

fn import(dir: &Path, script: &str) {
    let mut it = Command::new("git");
    it.arg("-C").arg(dir).args(["fast-import", "--quiet", "--force"]).stdin(Stdio::piped());
    let mut it = it.spawn().unwrap();
    it.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
    assert!(it.wait().unwrap().success());
}

/// A commit of no file, as `fast-import` takes it.
fn one(mark: usize, at: i64, parents: &[usize]) -> String {
    let mut text =
        format!("commit refs/made\nmark :{mark}\ncommitter T <t@example.invalid> {at} +0000\ndata 1\nc\n");
    // Without it `refs/made` would be the parent.
    if parents.is_empty() {
        text = format!("reset refs/made\n\n{text}");
    }
    for (n, up) in parents.iter().enumerate() {
        text += &format!("{} :{up}\n", if n == 0 { "from" } else { "merge" });
    }
    text + "\n"
}

fn made(world: &World) -> (tempfile::TempDir, Git) {
    let t = tempfile::tempdir().unwrap();
    let (from, work) = (t.path().join("from"), t.path().join("work"));
    std::fs::create_dir(&from).unwrap();
    sh(&from, &["init", "-q", "-b", "main"]);
    sh(&from, &["config", "uploadpack.allowFilter", "true"]);
    let (mut script, mut at) = (String::new(), 1_700_000_000);
    for (n, c) in world.commits.iter().enumerate() {
        at += c.later * 3600;
        let up: BTreeSet<usize> = match n {
            0 => BTreeSet::new(),
            _ => c.parents.iter().map(|p| p.index(n) + 1).collect(),
        };
        script += &one(n + 1, at, &up.into_iter().collect::<Vec<_>>());
    }
    let mark = |ix: &Index| ix.index(world.commits.len()) + 1;
    let whole = world.cloned == Cloned::Whole;
    let there = if whole { "refs/remotes/origin" } else { "refs/heads" };
    for (n, ix) in world.origin.iter().enumerate() {
        script += &format!("reset {there}/b{n}\nfrom :{}\n\n", mark(ix));
    }
    if whole {
        for (n, ix) in world.here.iter().enumerate() {
            script += &format!("reset refs/heads/b{n}\nfrom :{}\n\n", mark(ix));
        }
        if let Some(ix) = &world.fork {
            script += &format!("reset refs/remotes/fork/theirs\nfrom :{}\n\n", mark(ix));
        }
        if let Some(ix) = &world.tag {
            script +=
                &format!("tag tagged\nfrom :{}\ntagger T <t@example.invalid> 1 +0000\ndata 1\nt\n", mark(ix));
        }
    }
    import(&from, &script);
    if whole {
        sh(&from, &["update-ref", "-d", "refs/made"]);
        if world.tag.is_some() {
            sh(&from, &["update-ref", "refs/remotes/origin/tagged", "refs/tags/tagged"]);
        }
        return (t, Git::open(&from).unwrap());
    }
    let how = match world.cloned {
        Cloned::Shallow(depth) => format!("--depth={depth}"),
        Cloned::Partial(filter) => format!("--filter={filter}"),
        Cloned::Whole => unreachable!(),
    };
    let url = format!("file://{}", from.display());
    sh(t.path(), &["clone", "-q", "--no-checkout", "--no-single-branch", &how, &url, "work"]);
    let known: Vec<String> = sh(&work, &["rev-list", "--all"]).lines().map(str::to_string).collect();
    for (n, ix) in world.here.iter().enumerate() {
        sh(&work, &["update-ref", &format!("refs/heads/b{n}"), &known[ix.index(known.len())]]);
    }
    let git = Git::open(&work).unwrap();
    (t, git)
}

struct Truth {
    refs: BTreeMap<String, String>,
    has: BTreeMap<String, BTreeSet<String>>,
}

impl Truth {
    fn of(work: &Path) -> Self {
        let all = sh(work, &["for-each-ref", "--format=%(refname)", "refs/heads", "refs/remotes"]);
        let refs: BTreeMap<String, String> =
            all.lines().map(|n| (n.into(), sh(work, &["rev-parse", &format!("{n}^{{commit}}")]))).collect();
        let ends: BTreeSet<&String> = refs.values().collect();
        let reach = |at: &String| sh(work, &["rev-list", at]).lines().map(str::to_string).collect();
        Self { has: ends.into_iter().map(|at| (at.clone(), reach(at))).collect(), refs: refs.clone() }
    }

    /// As well of a commit that no ref is at.
    fn and(mut self, work: &Path, at: &str) -> Self {
        self.has.insert(at.into(), sh(work, &["rev-list", at]).lines().map(str::to_string).collect());
        self
    }

    fn ahead(&self, of: &str, at: &str) -> usize {
        self.has[at].difference(&self.has[of]).count()
    }

    fn over(&self, under: &str, base: &str) -> BTreeMap<String, usize> {
        let all = self.refs.iter().filter_map(|(name, at)| Some((name.strip_prefix(under)?, at)));
        all.filter(|(name, _)| *name != "HEAD").map(|(n, at)| (n.into(), self.ahead(base, at))).collect()
    }

    /// The names of the branches that have `at`, the nearest first.
    fn holding(&self, at: &str) -> Vec<String> {
        let mut seen: Vec<(usize, &str)> = Vec::new();
        for (full, tip) in &self.refs {
            let name = full.strip_prefix("refs/heads/").or(full.strip_prefix("refs/remotes/origin/"));
            let Some(name) = name.filter(|n| *n != "HEAD") else { continue };
            if self.has[tip].contains(at) && !seen.iter().any(|(_, n)| *n == name) {
                seen.push((self.ahead(at, tip), name));
            }
        }
        seen.sort_unstable();
        seen.into_iter().map(|(_, n)| n.to_string()).collect()
    }

    fn own(&self, branch: &str) -> usize {
        let (here, there) = (format!("refs/heads/{branch}"), format!("refs/remotes/origin/{branch}"));
        let tip = &self.refs[&here];
        let others: HashSet<&String> = self
            .refs
            .iter()
            .filter(|(name, at)| **name != here && **name != there && !self.has[*at].contains(tip))
            .flat_map(|(_, at)| &self.has[at])
            .collect();
        self.has[tip].iter().filter(|c| !others.contains(c)).count()
    }
}

fn counts_are_gits(world: &World) -> Result<(), TestCaseError> {
    let (_t, git) = made(world);
    let truth = Truth::of(git.root());
    let bases: Vec<&String> = truth.has.keys().collect();
    for (name, at) in &truth.refs {
        let said = sh(git.root(), &["rev-list", "--count", &format!("{}..{at}", bases[0])]);
        prop_assert_eq!(said, truth.ahead(bases[0], at).to_string(), "git of {}", name);
    }
    let branches: Vec<String> = truth.over("refs/heads/", bases[0]).into_keys().collect();
    let names: Vec<&str> = branches.iter().map(String::as_str).collect();
    let shas: Vec<&str> = bases.iter().map(|b| b.as_str()).collect();
    let ways = [
        ("today's", git.clone()),
        ("old", git.clone().as_old(None)),
        ("old, two commits read", git.clone().as_old(Some(2))),
        ("old, six commits read", git.clone().as_old(Some(6))),
    ];
    let alone: Vec<_> = names.iter().map(|b| git.holds(b).unwrap()).collect();
    for (how, git) in ways {
        // Each of them is asked about below, together.
        for base in [shas[0], shas[shas.len() - 1]] {
            let here: BTreeMap<_, _> = git.ahead_of_all(base).unwrap().into_iter().collect();
            prop_assert_eq!(here, truth.over("refs/heads/", base), "{}", how);
            let there = git.remote_tips(base).unwrap().into_iter().map(|(tip, n)| (tip.branch, n));
            prop_assert_eq!(
                there.collect::<BTreeMap<_, _>>(),
                truth.over("refs/remotes/origin/", base),
                "origin, {}",
                how
            );
            let reach = Reach::default();
            prop_assert_eq!(git.containing_ranked(base, &reach).unwrap(), truth.holding(base), "{}", how);
        }
        let held = git.holds_each(&names).unwrap();
        for ((branch, held), alone) in names.iter().zip(held).zip(&alone) {
            let held = held.unwrap();
            prop_assert_eq!(held.own, truth.own(branch), "{}, {}", branch, how);
            prop_assert_eq!(held, *alone, "{}, {}", branch, how);
        }
        let past = how.ends_with("read");
        let (held, inside) = (git.containing_each(&shas), git.inside_each(&shas));
        prop_assert!(past || (held.is_ok() && inside.is_ok()), "{}", how);
        for (base, held) in shas.iter().zip(held.unwrap_or_default()) {
            prop_assert_eq!(held, truth.holding(base), "together, {}", how);
        }
        for (base, inside) in shas.iter().zip(inside.unwrap_or_default()) {
            let of = truth.over("refs/heads/", base).into_iter().filter(|(_, n)| *n == 0);
            let inside: BTreeSet<String> = inside.into_iter().collect();
            prop_assert_eq!(inside, of.map(|(name, _)| name).collect::<BTreeSet<_>>(), "{}", how);
        }
        let gone = "0123456789".repeat(4);
        prop_assert!(git.containing_each(&[&gone]).is_err() && git.inside_each(&[&gone]).is_err());
        prop_assert!(git.ahead_of_all(&gone).map_or(true, |m| m.is_empty()), "{}", how);
    }
    Ok(())
}

fn worlds() -> impl Strategy<Value = World> {
    let parents = prop_oneof![
        1 => Just(0usize), 8 => Just(1), 4 => Just(2), 1 => Just(3)
    ];
    // Most are cut from what is new, as people do.
    let commit = parents
        .prop_flat_map(|n| proptest::collection::vec(any::<Index>(), n))
        .prop_flat_map(|parents| (Just(parents), prop_oneof![4 => 1i64..48, 1 => -200i64..0]))
        .prop_map(|(parents, later)| Made { parents, later });
    let cloned = prop_oneof![
        6 => Just(Cloned::Whole),
        2 => (1usize..5).prop_map(Cloned::Shallow),
        1 => Just(Cloned::Partial("blob:none")),
        1 => Just(Cloned::Partial("tree:0")),
    ];
    (
        proptest::collection::vec(commit, 1..15),
        proptest::collection::vec(any::<Index>(), 1..5),
        proptest::collection::vec(any::<Index>(), 1..4),
        proptest::option::of(any::<Index>()),
        proptest::option::weighted(0.1, any::<Index>()),
        cloned,
    )
        .prop_map(|(commits, here, origin, fork, tag, cloned)| World {
            commits,
            here,
            origin,
            fork,
            tag,
            cloned,
        })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: (oracle::config().cases / 32).max(32), ..oracle::config() })]
    #[test]
    fn many_refs_counted_at_once_are_counted_as_git_counts_two(world in worlds()) {
        counts_are_gits(&world)?;
    }
}

/// `n` branches of two commits, each on origin too, cut from the last ones of a trunk of `trunk`.
fn repository(n: usize, trunk: usize) -> (tempfile::TempDir, Git) {
    let t = tempfile::tempdir().unwrap();
    sh(t.path(), &["init", "-q", "-b", "main"]);
    let at = |mark: usize| 1_700_000_000 + mark as i64 * 60;
    let mut script = String::new();
    for mark in 1..=trunk {
        script += &one(mark, at(mark), &if mark == 1 { vec![] } else { vec![mark - 1] });
    }
    script += &format!("reset refs/heads/main\nfrom :{trunk}\n\n");
    for b in 0..n {
        let mark = trunk + 1 + 2 * b;
        script += &one(mark, at(mark), &[trunk - 1 - b % 20]);
        script += &one(mark + 1, at(mark + 1), &[mark]);
        for under in ["refs/heads", "refs/remotes/origin"] {
            script += &format!("reset {under}/b{b}\nfrom :{}\n\n", mark + 1);
        }
    }
    import(t.path(), &script);
    sh(t.path(), &["update-ref", "-d", "refs/made"]);
    let git = Git::open(t.path()).unwrap();
    (t, git)
}

/// A question, and how many gits it took.
fn cost<T>(ask: impl FnOnce() -> T) -> (T, usize) {
    let flow = Flow::start("test", "counts");
    let said = ask();
    let cost = flow.cost().git();
    flow.end(Outcome::Ok);
    (said, cost)
}

#[test]
fn a_git_without_ahead_behind_starts_no_more_of_itself_for_more_branches() {
    let costs = |n: usize| {
        let (_t, git) = repository(n, 40);
        let git = git.as_old(None);
        let names: Vec<String> = (0..n.min(30)).map(|b| format!("b{b}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let forks: Vec<String> = names.iter().map(|b| git.rev_parse(&format!("{b}~2")).unwrap()).collect();
        let forks: Vec<&str> = forks.iter().map(String::as_str).collect();
        [
            cost(|| assert_eq!(git.ahead_of_all("main").unwrap()["b0"], 2)).1,
            cost(|| assert_eq!(git.remote_tips("main").unwrap().len(), n)).1,
            cost(|| assert!(git.holds_each(&names).unwrap().iter().all(|h| h.as_ref().unwrap().own == 2))).1,
            cost(|| assert_eq!(git.containing_each(&forks).unwrap().len(), forks.len())).1,
            cost(|| assert_eq!(git.inside_each(&names).unwrap()[0], ["b0"])).1,
        ]
    };
    let few = costs(3);
    assert_eq!(few, costs(60));
    assert!(few.iter().all(|n| *n <= 3), "{few:?}");
}

#[test]
fn one_branch_with_a_history_of_its_own_leaves_the_others_theirs() {
    let (t, git) = repository(12, 40);
    let long: String = (1..=1500)
        .map(|m| one(m, 1_600_000_000 + m as i64, &if m == 1 { vec![] } else { vec![m - 1] }))
        .collect();
    import(t.path(), &(long + "reset refs/heads/pages\nfrom :1500\n\n"));
    sh(t.path(), &["update-ref", "-d", "refs/made"]);
    let git = git.as_old(Some(1200));
    let (ahead, starts) = cost(|| git.ahead_of_all("main").unwrap());
    assert_eq!((ahead["pages"], ahead["b3"]), (1500, 2));
    assert!(starts <= 5, "{starts}");
    let fork = git.rev_parse("b3~2").unwrap();
    let all = Truth::of(git.root()).and(git.root(), &fork).holding(&fork);
    assert_eq!(git.containing_each(&[&fork]).unwrap(), [all]);
    assert_eq!(git.holds("pages").unwrap(), git.holds_each(&["pages"]).unwrap().remove(0).unwrap());
    let asked = ["b3", "b4", "pages", "b5", "b6", "b7", "b8", "b9", "b10", "b11"];
    let (together, starts) = cost(|| git.holds_each(&asked).unwrap());
    for (b, held) in asked.iter().zip(together) {
        assert_eq!(held.unwrap(), git.holds(b).unwrap());
    }
    assert!(starts <= 20, "{starts}");
}

/// One that is far ahead and has all that is asked about was asked of each of them alone.
#[test]
fn one_long_branch_that_has_the_others_is_asked_about_once() {
    let costs = |n: usize| {
        let (t, git) = repository(n, 40);
        let main = git.rev_parse("main").unwrap();
        let long = (1..=1500).map(|m| {
            let one = one(m, 1_800_000_000 + m as i64, &if m == 1 { vec![] } else { vec![m - 1] });
            if m == 1 { one.trim_end().to_string() + &format!("\nfrom {main}\n\n") } else { one }
        });
        import(t.path(), &(long.collect::<String>() + "reset refs/heads/next\nfrom :1500\n\n"));
        sh(t.path(), &["update-ref", "-d", "refs/made"]);
        let git = Git::open(t.path()).unwrap().as_old(Some(1200));
        let forks: Vec<String> = (0..n).map(|b| git.rev_parse(&format!("b{b}~2")).unwrap()).collect();
        let forks: Vec<&str> = forks.iter().map(String::as_str).collect();
        let truth = Truth::of(t.path());
        let truth = forks.iter().fold(truth, |truth, fork| truth.and(t.path(), fork));
        let (held, starts) = cost(|| git.containing_each(&forks).unwrap());
        for (fork, held) in forks.iter().zip(held) {
            assert!(held.contains(&"next".to_string()));
            assert_eq!(held, truth.holding(fork));
        }
        starts
    };
    assert_eq!(costs(4), costs(16));
}

/// Had a branch at the floor itself been counted by one more, or one beneath it been taken for one that has it, the
/// reference would say so.
#[test]
fn a_floor_that_is_not_counted_right_is_told_apart() {
    let (_t, git) = repository(3, 40);
    sh(git.root(), &["branch", "old", "main~30"]);
    let truth = Truth::of(git.root());
    let (main, old) = (git.rev_parse("main").unwrap(), git.rev_parse("old").unwrap());
    assert_eq!((truth.ahead(&main, &old), truth.ahead(&main, &main), truth.ahead(&old, &main)), (0, 0, 30));
    assert!(!truth.holding(&main).contains(&"old".to_string()));
    assert_eq!(git.containing_ranked(&main, &Reach::default()).unwrap(), ["main"]);
    assert_eq!(git.inside_each(&[&main]).unwrap(), [["main", "old"]]);
    assert_eq!(git.ahead_of_all("old").unwrap()["main"], 30);
}
