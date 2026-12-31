//! Law: in a stack merged one commit per pull request nothing lands whose files had not been built
//! green when it merged. On a host whose CI a push can skip, files that were built green are also
//! never built again: a
//! pull request restacked onto trunk with the files its build passed on is pushed with CI skipped and
//! merged at once — the build said on its new commit where the branch requires passing builds — and
//! one behind trunk is restacked onto it whole first, built once, and from then on merged the same
//! way. Somebody else's push to trunk between two merges makes what is restacked onto it build again;
//! somebody else's push to a pull request's branch stops the run before that pull request merges.
//! A host that will not take the status gets the head pushed again unmarked, and built, and from then
//! on the run says no status. Where the merge checks cannot be read nothing is carried. A pull request
//! that puts back a line its parent changed is restacked, not squashed from git's older merge base,
//! which would lose that edit. A run that stops says merged only what the host merged, and leaves no
//! open pull request's head skipping CI.
//!
//! Source: `docs/stack-merge.md`, "Carrying a build" (2026-12-15: CI may be skipped where
//! it is checked after each step that the head has not moved),
//! and "Behind trunk".
//! Domain: a stack of 2–4 branches of one commit each on a file trunk has; each above the bottom
//! edits the line its parent edited (a conflict once the parent is squashed, so it is restacked) or a
//! line of its own; the branch requires passing builds or not, or its merge checks cannot be read; a
//! build takes one to six calls to the host, and starts at once or up to twelve calls late, while the
//! pull request still lists the pass of the commit before; the host is Bitbucket, or GitLab, where a
//! head that was restacked always builds; maybe the host refuses the first status posted; maybe CI
//! cannot be read at some point. A branch above the bottom may also put back the line its parent edited.
//! Four tests, a quarter of a run each, by what goes on around the run: nothing (up to date, nobody
//! pushes); a teammate's commit on trunk before the plan (behind); one landed on trunk after a merge;
//! one pushed to a branch of the stack after a merge.
//! Reference: the trees of the commits the fake CI ran and passed on, and of the heads merged.
//! Production path: `stack::merge::plan_as(.., Commits::One)` then `stack::merge::run_as`.
//! Prove it rejects: `the_check_sees_a_tree_nobody_built`.
//!
//! And: a merge whose builds are carried or awaited, with the cast of `world/` about, passes both of its judges, and so does the
//! clean-up after it (`docs/oracle.md`, "Other people and clutter").

mod oracle;
mod support;
mod world;

use std::path::Path;

use murdock_core::config::Commits;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::rules::Merge;
use murdock_core::forge::unbuilt::Told;
use murdock_core::forge::{
    BuildState, Forge, MergeRequest, MergeStrategy, PrState, ProviderKind, build_summary,
};
use murdock_core::git::Git;
use murdock_core::stack::merge::{Carry, Plan, one, plan_as, run_as};
use murdock_core::stack::track;
use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use support::*;

fn git_at(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// What a teammate does after a merge.
#[derive(Debug, Clone, Copy)]
enum Meanwhile {
    /// Lands an unrelated commit on trunk.
    Trunk,
    /// Pushes a commit to the branch of the pull request this far up.
    Head(usize),
}

/// What a branch above the bottom does to the shared file.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Edit {
    /// A line of its own.
    Own,
    /// The line its parent edited: a conflict once the parent is squashed.
    Clash,
    /// Puts back the line its parent edited: git's squash, from the older merge base, keeps the
    /// parent's line instead.
    PutBack,
}

/// A stack of `clash.len() + 1` branches over a shared file, pushed, each head built green on the
/// fake CI. `clash[j]`: branch `j + 1` edits the line branch `j` edited.
fn stack(
    clash: &[bool],
) -> (tempfile::TempDir, std::path::PathBuf, murdock_core::git::journal::Recording, FakeForge, Vec<String>) {
    let edits: Vec<Edit> = clash.iter().map(|c| if *c { Edit::Clash } else { Edit::Own }).collect();
    stack_of(&edits, 1, ProviderKind::Bitbucket)
}

/// A stack of `edits.len() + 1` branches over a shared file, pushed, each head built green on the
/// fake CI, which passes `takes` calls to the host after it starts. `edits[j]`: what branch `j + 1` does.
fn stack_of(
    edits: &[Edit],
    takes: u32,
    host: ProviderKind,
) -> (tempfile::TempDir, std::path::PathBuf, murdock_core::git::journal::Recording, FakeForge, Vec<String>) {
    let clash: Vec<bool> = edits.iter().map(|e| *e != Edit::Own).collect();
    own_home_that_waits_for_no_build();
    let (t, work, git) = repo();
    let lines: Vec<String> = (0..12).map(|i| format!("line {i}")).collect();
    commit(&work, "shared.txt", &(lines.join("\n") + "\n"), "shared");
    sh(&work, &["push", "-q", "origin", "main"]);
    let names: Vec<String> = (0..=clash.len()).map(|j| format!("b{j}")).collect();
    let mut line = 0;
    for (j, b) in names.iter().enumerate() {
        sh(&work, &["checkout", "-q", "-b", b]);
        // The line its parent edited, or one of its own.
        if j > 0 && !clash[j - 1] {
            line = 2 * j + 1;
        }
        let mut now: Vec<String> =
            std::fs::read_to_string(work.join("shared.txt")).unwrap().lines().map(str::to_string).collect();
        let put_back = j > 0 && edits[j - 1] == Edit::PutBack;
        now[line] = if put_back { format!("line {line}") } else { format!("edited by {b}") };
        commit(&work, "shared.txt", &(now.join("\n") + "\n"), &format!("{b}: edits line {line}"));
        track(&git, b, if j == 0 { "main" } else { &names[j - 1] }).unwrap();
    }
    let forge = FakeForge::new(host);
    forge.set_strategies(&[MergeStrategy::Squash]);
    forge.moves_refs(&t.path().join("origin.git"));
    forge.ci_per_commit(takes);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    // CI has run on every head and passed: read running, then passed.
    for b in &names {
        let id = forge.pr(b).id;
        for _ in 0..=takes {
            forge.builds(id).unwrap();
        }
    }
    (t, work, git, forge, names)
}

/// The plan of the stack up to `top`, as everything is now.
fn planned(git: &Git, forge: &FakeForge, top: &str) -> Plan {
    plan_as(git, forge, &infos(git, forge), top, Commits::One).unwrap()
}

/// Somebody lands a commit on trunk that has nothing to do with the stack.
fn trunk_gets_one(t: &Path) {
    mate_pushes(&t.join("origin.git"), "main", ("mate.txt", "mate\n"), "mate: on trunk");
}

/// The files of a commit on origin.
fn tree_of(t: &Path, commit: &str) -> String {
    git_at(&t.join("origin.git"), &["rev-parse", &format!("{commit}^{{tree}}")])
}

/// Of each run its files, and when it started and passed.
fn runs_of(t: &Path, forge: &FakeForge) -> Vec<(String, u32, u32)> {
    forge.ran_at().into_iter().map(|(c, started, passed)| (tree_of(t, &c), started, passed)).collect()
}

/// Whether a run from the `from`th on was of files that one had passed on before it started.
fn built_again(runs: &[(String, u32, u32)], from: usize) -> bool {
    runs.iter().enumerate().skip(from).any(|(a, (tree, started, _))| {
        runs.iter().enumerate().any(|(b, (other, _, passed))| b != a && other == tree && passed <= started)
    })
}

/// What goes on around the run: a test for each, so that every run has all four.
#[derive(Debug, Clone, Copy)]
enum Around {
    /// The stack is up to date with trunk, and nobody pushes.
    Quiet,
    /// A teammate landed on trunk before the plan.
    Behind,
    /// A teammate lands on trunk after a merge.
    Trunk,
    /// A teammate pushes to a branch of the stack after a merge.
    Branch,
}

/// What the branch asks for before a merge, as far as the host says.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Checks {
    Builds,
    NoBuilds,
    /// The merge checks cannot be read: nothing is carried.
    Unread,
}

#[derive(Debug, Clone)]
struct Case {
    /// GitLab has no words that skip CI, so nothing is carried there.
    host: ProviderKind,
    /// What each branch above the bottom does.
    edits: Vec<Edit>,
    checks: Checks,
    /// How many calls to the host a build takes.
    ci_takes: u32,
    /// How many calls a new commit has no build for, while its pull request still lists the pass of the one before.
    ci_late: u32,
    behind: bool,
    /// After this many merges, what a teammate does.
    meanwhile: Option<(usize, Meanwhile)>,
    refuse: bool,
    /// The read of CI that fails, counted from the plan.
    ci_down: Option<usize>,
}

fn case(around: Around) -> impl Strategy<Value = Case> {
    (
        prop::collection::vec(prop_oneof![Just(Edit::Own), Just(Edit::Clash), Just(Edit::PutBack)], 1..=3),
        (
            prop_oneof![3 => Just(Checks::Builds), 3 => Just(Checks::NoBuilds), 1 => Just(Checks::Unread)],
            1u32..=6,
            prop_oneof![1 => Just(0), 2 => 1u32..=12],
            prop_oneof![3 => Just(ProviderKind::Bitbucket), 1 => Just(ProviderKind::GitLab)],
        ),
        prop::bool::weighted(0.35),
        (prop::bool::weighted(0.35), any::<prop::sample::Index>(), any::<bool>(), 1usize..=3),
        prop::bool::weighted(0.2),
        prop::option::weighted(0.2, 1usize..12),
    )
        .prop_map(
            move |(
                edits,
                (checks, ci_takes, ci_late, host),
                behind,
                (pushes, after, to_trunk, up),
                refuse,
                ci_down,
            )| {
                // Nothing to put back twice in a row: the second is a line of its own.
                let edits: Vec<Edit> = edits
                    .iter()
                    .enumerate()
                    .map(|(j, e)| {
                        if *e == Edit::PutBack && j > 0 && edits[j - 1] == Edit::PutBack {
                            Edit::Own
                        } else {
                            *e
                        }
                    })
                    .collect();
                // After a merge that is not the last, to trunk or to a branch still open.
                let n = 1 + after.index(edits.len());
                let head = Meanwhile::Head((n + up - 1).min(edits.len()));
                let (behind, meanwhile) = match around {
                    Around::Quiet => (false, None),
                    Around::Behind => {
                        (true, pushes.then_some(if to_trunk { Meanwhile::Trunk } else { head }))
                    }
                    Around::Trunk => (behind, Some(Meanwhile::Trunk)),
                    Around::Branch => (behind, Some(head)),
                };
                let meanwhile = meanwhile.map(|what| (n, what));
                Case { host, edits, checks, ci_takes, ci_late, behind, meanwhile, refuse, ci_down }
            },
        )
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 14, ..oracle::config() })]

    #[test]
    fn an_up_to_date_stack_lands_what_was_built_green_and_builds_nothing_again(c in case(Around::Quiet)) {
        law(&c)?;
    }

    #[test]
    fn a_stack_behind_trunk_lands_what_was_built_green_and_builds_once(c in case(Around::Behind)) {
        law(&c)?;
    }

    #[test]
    fn what_lands_was_built_green_when_trunk_moves_between_merges(c in case(Around::Trunk)) {
        law(&c)?;
    }

    #[test]
    fn a_push_to_a_branch_between_merges_stops_the_run_before_it_merges(c in case(Around::Branch)) {
        law(&c)?;
    }
}

/// The case an earlier run found, run every time: before a restack the run read again the builds of
/// the heads it had pushed, threw a read that failed away, and built green files again (a0f367659).
#[test]
fn the_case_an_earlier_run_found_still_holds() {
    let found = found();
    law(&found).unwrap_or_else(|e| panic!("{found:?}: {e}"));
}

fn found() -> Case {
    Case {
        host: ProviderKind::Bitbucket,
        ci_late: 0,
        edits: vec![Edit::Clash, Edit::PutBack, Edit::Own],
        checks: Checks::Builds,
        ci_takes: 1,
        behind: true,
        meanwhile: Some((1, Meanwhile::Trunk)),
        refuse: false,
        ci_down: Some(8),
    }
}

fn law(c: &Case) -> Result<(), TestCaseError> {
    let Case { host, edits, checks, ci_takes, ci_late, behind, meanwhile, refuse, ci_down } = c.clone();
    let (t, work, git, forge, names) = stack_of(&edits, ci_takes, host);
    forge.builds_start_late(ci_late);
    let forge = std::sync::Arc::new(forge);
    let (required, unread) = (checks == Checks::Builds, checks == Checks::Unread);
    match checks {
        Checks::Builds => forge.require("builds"),
        Checks::NoBuilds => forge.require(""),
        Checks::Unread => {}
    }
    if behind {
        trunk_gets_one(t.path());
        sh(&work, &["fetch", "-q", "origin"]);
    }
    let green_before = forge.passed().len();
    let ran_before = forge.ran().len();
    let p = planned(&git, &forge, names.last().unwrap());
    prop_assert_eq!(p.steps.len(), names.len(), "{:?}", p.stop);
    let restacked = edits.iter().any(|e| *e != Edit::Own);
    // How the plan says the builds go.
    match (&p.carry, restacked, behind) {
        (Carry::Off, false, _) => {}
        (Carry::Off, true, _) if host == ProviderKind::GitLab => {}
        (Carry::Cannot(_), true, _) if unread => {}
        (Carry::UpToDate { post }, true, false) | (Carry::Behind { post }, true, true) if !unread => {
            prop_assert_eq!(*post, required);
        }
        (other, ..) => prop_assert!(false, "{:?} for restacked {} behind {}", other, restacked, behind),
    }
    // The commits a pipeline had passed on, as each merge is asked for.
    let green_at = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    for nth in 1..=names.len() {
        let (host, green_at) = (forge.clone(), green_at.clone());
        forge.before_next("merge", nth, move || green_at.lock().unwrap().push(host.passed()));
    }
    // What a teammate does, set up before the run: after the nth merge, a push.
    match meanwhile {
        Some((n, Meanwhile::Trunk)) => forge.push_after_merge(n, "main", "theirs-on-trunk.txt"),
        Some((n, Meanwhile::Head(j))) => forge.push_after_merge(n, &names[j], "theirs-on-branch.txt"),
        None => {}
    }
    if refuse {
        // Twice: a refusal is asked once more.
        forge.fail_next("set_build_status", 1, "403 Forbidden: write:repository is needed");
        forge.fail_next("set_build_status", 2, "403 Forbidden: write:repository is needed");
    }
    if let Some(n) = ci_down {
        forge.fail_next("builds", n, "CI is down");
    }
    let report = run_as(&git, &*forge, &p, false).unwrap();
    let down = ci_down.is_some() && report.stopped.as_ref().is_some_and(|s| s.reason.contains("CI is down"));
    // What the report says merged is what the host merged.
    prop_assert_eq!(p.landed(&report), forge.merges().len(), "{:?}", report.lines());
    // A pull request's own edits all land: once the one that put a line back merged, the line its
    // parent wrote is gone from trunk.
    let origin = t.path().join("origin.git");
    for (j, e) in edits.iter().enumerate() {
        if *e == Edit::PutBack && forge.merges().len() >= j + 2 {
            let on_trunk = git_at(&origin, &["show", "main:shared.txt"]);
            let parents = format!("edited by {}", names[j]);
            prop_assert!(
                !on_trunk.lines().any(|l| l == parents),
                "#{}'s line put back was lost: {:?}",
                j + 2,
                report.lines()
            );
        }
    }

    // Nothing lands whose files were not built green: each head merged has the tree of a commit a
    // pipeline had passed on when the merge was asked for.
    let trees_of = |shas: &[String]| -> Vec<String> { shas.iter().map(|c| tree_of(t.path(), c)).collect() };
    let heads: Vec<String> = forge.merge_heads().into_iter().map(Option::unwrap_or_default).collect();
    let green_at = green_at.lock().unwrap().clone();
    for ((h, tree), passed) in heads.iter().zip(trees_of(&heads)).zip(&green_at) {
        let green = trees_of(passed);
        prop_assert!(
            green.contains(&tree),
            "{} landed with files no build had passed on: {:?}",
            h,
            report.lines()
        );
    }
    // Somebody else's commit never lands as a pull request's head, nor is pushed over.
    for h in &heads {
        let files = git_at(&t.path().join("origin.git"), &["ls-tree", "-r", "--name-only", h]);
        prop_assert!(!files.contains("theirs-on-branch.txt"), "their push landed unseen");
    }
    // Pushed once the nth merge happened, and kept.
    if let Some((n, Meanwhile::Head(j))) = meanwhile
        && forge.merges().len() >= n
    {
        let theirs = git_at(&t.path().join("origin.git"), &["log", "-1", "--format=%s", &names[j]]);
        prop_assert_eq!(theirs, "mate: theirs-on-branch.txt", "their commit is still there");
    }
    // Files built green are not built again: no pipeline starts on files one had passed on before
    // it started. Unless the host refused the status and the head was pushed again unmarked to
    // build, or the run stopped and took the line off what it had pushed, which then builds.
    let refused = refuse && required && restacked && forge.calls("set_build_status") > 0;
    if p.carry.carries() && !refused && !report.is_partial() {
        let again = built_again(&runs_of(t.path(), &forge), ran_before);
        prop_assert!(!again, "files that had passed built again: {:?}", report.lines());
    }
    // Up to date and nobody pushing: nothing builds at all. Behind: one round, the whole stack.
    let built_now = forge.passed().len() - green_before;
    if meanwhile.is_none() && !refused && !unread && host == ProviderKind::Bitbucket && !report.is_partial() {
        let want = if behind && restacked { names.len() } else { 0 };
        prop_assert_eq!(built_now, want, "{:?}", report.lines());
    }
    // A status is said only where the branch asks for one, and only on a commit whose files are
    // those of the commit it names, on which a pipeline passed.
    // Nor after the host refused one: from then on the run carries nothing.
    if !required || refused {
        prop_assert!(forge.posted().is_empty(), "a status was said: {:?}", report.lines());
    }
    let passed = forge.passed();
    for (on, said) in forge.posted() {
        for b in said {
            let named = b.description.as_deref().and_then(|d| d.strip_prefix("Files unchanged from "));
            let named = named.and_then(|d| d.split(',').next()).unwrap_or_default().to_string();
            let built = passed.iter().find(|c| !named.is_empty() && c.starts_with(&named));
            prop_assert!(built.is_some(), "a status on {} names {}, where no pipeline passed", on, named);
            prop_assert_eq!(
                trees_of(std::slice::from_ref(&on)),
                trees_of(std::slice::from_ref(built.unwrap())),
                "other files"
            );
        }
    }
    // Where builds are carried, each squash puts on trunk exactly the files of the head that
    // merged, which were built: nobody's push to trunk meanwhile lands unbuilt beside it.
    for ((id, _), head) in forge.merges().iter().zip(&heads).filter(|_| p.carry.carries()) {
        let grep = format!("--grep=(pull request #{id})");
        let squash = git_at(&origin, &["log", "-1", "--format=%H", "--fixed-strings", &grep, "main"]);
        prop_assert_eq!(
            trees_of(&[squash]),
            trees_of(std::slice::from_ref(head)),
            "#{} landed other files than it built: {:?}",
            id,
            report.lines()
        );
    }
    // A run that stops leaves no open pull request's head saying it skips CI, but one it names:
    // left where the branch here is at another commit, for its next push.
    for b in names.iter().skip(forge.merges().len()) {
        let said = git_at(&origin, &["log", "-1", "--format=%B", b]);
        let named =
            report.lines().iter().any(|l| l.starts_with(&format!("{b}: its head on the host skips CI")));
        prop_assert!(!said.contains("[skip ci]") || named, "{} still skips CI: {:?}", b, report.lines());
    }
    // The marker never reaches trunk.
    let log = git_at(&t.path().join("origin.git"), &["log", "--format=%B", "main"]);
    prop_assert!(!log.contains("[skip ci]"), "{}", log);
    match meanwhile {
        // CI that could not be read stops the run where it was, and nothing is said merged that is not.
        _ if down => {}
        // Their push to a branch of the stack stops it before that pull request merges.
        Some((n, Meanwhile::Head(j))) if j >= n => {
            prop_assert!(report.is_partial(), "{:?}", report.lines());
            prop_assert!(forge.merges().len() <= j, "#{} merged over their push", j);
        }
        // Their push to trunk: what lands next is restacked onto it and builds, or, where the plan
        // did not name that branch to move, the run stops there and asks to be run again.
        Some((n, Meanwhile::Trunk)) if p.carry.carries() && report.is_partial() => {
            let stopped = report.stopped.as_ref().unwrap();
            prop_assert!(stopped.reason.contains("since the plan was made"), "{:?}", report.lines());
            prop_assert_eq!(forge.merges().len(), n);
        }
        _ => {
            prop_assert!(!report.is_partial(), "{:?}", report.lines());
            prop_assert_eq!(forge.merges().len(), names.len());
        }
    }
    Ok(())
}

/// Behind trunk, a stack whose bottom cannot be restacked onto it stops before anything lands.
#[test]
fn a_stack_behind_trunk_that_cannot_be_restacked_stops_before_anything_lands() {
    let (t, work, git, forge, names) = stack(&[true]);
    forge.require("builds");
    let origin = t.path().join("origin.git");
    let mut now: Vec<String> = file_at(&origin, "main", "shared.txt").lines().map(str::to_string).collect();
    now[0] = "theirs".into();
    let same_line = ("shared.txt", &*(now.join("\n") + "\n"));
    mate_pushes(&origin, "main", same_line, "mate: the same line");
    sh(&work, &["fetch", "-q", "origin"]);
    let p = planned(&git, &forge, names.last().unwrap());
    assert!(p.steps.is_empty(), "{:?}", p.steps);
    assert_eq!(p.stop.as_ref().map(|s| s.branch.as_str()), Some("b0"), "{:?}", p.stop);
    assert_eq!(p.waiting.iter().map(|w| w.branch.as_str()).collect::<Vec<_>>(), ["b1"]);
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(report.lines().is_empty(), "{:?}", report.lines());
    assert!(forge.merges().is_empty());
}

/// Each pull request above the bottom edits its parent's line: up to date with trunk, every one after
/// the first is restacked and merged at once, the build said on its new commit, and nothing builds.
#[test]
fn an_up_to_date_stack_merges_without_building() {
    let (_t, _work, git, forge, names) = stack(&[true, true, true]);
    forge.require("builds");
    let before = forge.ran().len();
    let p = planned(&git, &forge, names.last().unwrap());
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(!report.is_partial(), "{:?}", report.lines());
    assert_eq!(forge.merges().len(), 4);
    assert_eq!(forge.ran().len(), before, "nothing built again: {:?}", report.lines());
    assert_eq!(forge.posted().len(), 3, "said on each restacked head");
    let carried =
        report.lines().iter().filter(|l| l.contains("whose builds passed; not built again")).count();
    assert_eq!(carried, 3, "{:?}", report.lines());
}

/// A build's name can hold a chart. Words put before it took its fence off the start of the line, and what it said
/// went to a host that draws none.
#[test]
fn the_name_of_a_carried_build_has_no_chart() {
    let (_t, _work, git, forge, names) = stack(&[true]);
    forge.require("builds");
    forge.name_builds("```mermaid\nqz --> qz\n```\n");
    let p = planned(&git, &forge, names.last().unwrap());
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(!report.is_partial(), "{:?}", report.lines());
    let said: Vec<String> = forge.posted().into_values().flatten().map(|b| b.name).collect();
    assert!(
        !said.is_empty() && said.iter().all(|n| !n.contains("qz") && n.contains("Pipeline for")),
        "{said:?}"
    );
}

/// Behind trunk: the whole stack is restacked onto it and built once, then merged without building.
#[test]
fn a_stack_behind_trunk_builds_once() {
    let (t, work, git, forge, names) = stack(&[true, true]);
    forge.require("builds");
    trunk_gets_one(t.path());
    sh(&work, &["fetch", "-q", "origin"]);
    let before = forge.ran().len();
    let p = planned(&git, &forge, names.last().unwrap());
    assert_eq!(p.carry, Carry::Behind { post: true });
    assert_eq!(
        p.before_said(&p.steps[0]).unwrap(),
        "Before #1 merges: restack and push #1, #2 and #3, then wait for their builds, once"
    );
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(!report.is_partial(), "{:?}", report.lines());
    assert_eq!(forge.ran().len() - before, 3, "one round, the whole stack: {:?}", report.lines());
    assert_eq!(forge.posted().len(), 2, "{:?}", report.lines());
}

/// Trunk here has a commit that is on no host, made before the press or while the round builds: the restack onto
/// trunk goes onto origin's, so that commit is on origin at no time, and what merges is what was shown.
#[test]
fn a_commit_on_trunk_here_never_goes_up_with_the_first_round() {
    for during in [false, true] {
        let (t, work, git, forge, names) = stack(&[true, true]);
        forge.require("builds");
        trunk_gets_one(t.path());
        sh(&work, &["checkout", "-q", "main"]);
        sh(&work, &["pull", "-q", "--ff-only", "origin", "main"]);
        let p = planned(&git, &forge, names.last().unwrap());
        assert_eq!(p.carry, Carry::Behind { post: true });
        let at = work.clone();
        let commits = move || {
            commit(&at, "secret.txt", "not for the host\n", "a commit nobody saw");
        };
        if during {
            forge.before_next("merge", 1, commits)
        } else {
            commits()
        }
        let report = run_as(&git, &forge, &p, false).unwrap();
        let blob = git_at(&work, &["rev-parse", "main:secret.txt"]);
        let there = git_at(&t.path().join("origin.git"), &["cat-file", "-t", &blob]);
        assert_ne!(there, "blob", "it went to origin, during {during}: {:?}", report.lines());
        assert!(report.stopped.is_none(), "{:?}", report.lines());
        assert_eq!(forge.merges().len(), names.len());
    }
}

/// The top one of `b0` and `b1` was pushed again and its build has not started, while its pull request still lists
/// the pass of the commit before.
fn pushed_again()
-> (tempfile::TempDir, std::path::PathBuf, murdock_core::git::journal::Recording, FakeForge, Plan) {
    let (t, work, git, forge, _) = stack(&[true]);
    forge.require("builds");
    forge.builds_start_late(300);
    sh(&work, &["checkout", "-q", "b1"]);
    commit(&work, "more.txt", "never built\n", "b1: more");
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    pushed_ago(&work, "b1", 3);
    let p = planned(&git, &forge, "b1");
    let shown = build_summary(&p.steps.last().unwrap().builds).map(|(_, state)| state);
    assert_eq!(shown, Some(BuildState::Passed), "the list has the pass of the commit before");
    assert!(!forge.ran().contains(&git.rev_parse("b1").unwrap()), "nothing ran on it");
    (t, work, git, forge, p)
}

/// A pass is said of the commit it ran on alone: files no build saw are built before they merge.
#[test]
fn a_pass_of_the_commit_before_is_not_carried() {
    let (_t, _work, git, forge, p) = pushed_again();
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(report.stopped.is_none(), "{:?}", report.lines());
    let landed = forge.pr("b1").source_commit.unwrap();
    assert!(forge.passed().contains(&landed), "{landed} merged and never built: {:?}", report.lines());
    assert_eq!(forge.merges().len(), 2);
}

/// A build that passed when the plan was read, and was run again and failed: its pass is no longer one to carry.
#[test]
fn a_pass_that_is_gone_by_the_press_is_not_carried() {
    let (_t, _work, git, forge, names) = stack(&[true, true]);
    forge.require("builds");
    let p = planned(&git, &forge, names.last().unwrap());
    assert!(p.carry.carries());
    let last = p.steps.last().unwrap();
    forge.build_ran_again(&last.tip, BuildState::Failed);
    let report = run_as(&git, &forge, &p, false).unwrap();
    let from = format!("files unchanged from {}", murdock_core::git::twelve(&last.tip));
    assert!(!report.lines().iter().any(|l| l.contains(&from)), "{:?}", report.lines());
}

/// While the run waits for a build it lets other work here go on, and that asks the host for the same merge, which
/// the host has and has not made. The run does not ask for it a second time.
#[test]
fn a_merge_asked_for_while_the_run_waits_is_not_asked_for_again() {
    fn merge_elsewhere(host: std::sync::Arc<FakeForge>, at: std::path::PathBuf) {
        let pr = host.pr("b1");
        let restacked = unkept(&at).rev_parse("b1").ok() == pr.source_commit;
        if host.pr("b0").state != PrState::Merged || !restacked {
            let next = host.clone();
            return host.before_next("builds", 1, move || merge_elsewhere(next, at));
        }
        host.update_pr_destination(pr.id, "main").unwrap();
        host.refuse_next("merge", 1, "later never");
        let req = MergeRequest {
            strategy: MergeStrategy::Squash,
            head: pr.source_commit,
            told: Told::Fine,
            ..Default::default()
        };
        let asked = one(Some(&unkept(&at)), &*host, (pr.id, "main"), &req, None, false);
        assert!(matches!(asked, Merge::Unknown { .. }), "the host has it and has not made it: {asked:?}");
    }
    let (_t, work, git, forge, p) = pushed_again();
    let forge = std::sync::Arc::new(forge);
    let host = forge.clone();
    forge.before_next("merge", 1, move || {
        let next = host.clone();
        host.before_next("builds", 1, move || merge_elsewhere(next, work));
    });
    let report = run_as(&git, &*forge, &p, false).unwrap();
    // The bottom one's, and the one from elsewhere.
    assert_eq!(forge.calls("merge"), 2, "asked for again: {:?}", report.lines());
    assert!(report.asked().is_some(), "it waits for the first: {:?}", report.lines());
}

/// Somebody lands on trunk after the first merge: what is restacked onto it next has files no build
/// passed on, so it builds before it merges, and is never carried.
#[test]
fn trunk_moving_between_merges_builds_what_is_restacked_onto_it() {
    let (_t, _work, git, forge, names) = stack(&[true, true]);
    forge.require("builds");
    forge.push_after_merge(1, "main", "t.txt");
    let before = forge.ran().len();
    let p = planned(&git, &forge, names.last().unwrap());
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(!report.is_partial(), "{:?}", report.lines());
    // One round of two side by side: b1 and b2 on the new trunk. b2, restacked again after b1 merges,
    // has the files its round passed on, so it carries that build.
    assert_eq!(forge.ran().len() - before, 2, "{:?}", report.lines());
    assert!(report.lines().iter().any(|l| l.starts_with("#3: files unchanged from")), "{:?}", report.lines());
}

/// CI that cannot be read, at any read of the run: the run stops there, or it finishes without
/// building again files a build had passed on. Unread is not "no build passed".
#[test]
fn ci_that_cannot_be_read_never_builds_green_files_again() {
    let reads = {
        let (_t, _work, git, forge, names) = stack(&[true, true]);
        forge.require("builds");
        forge.push_after_merge(1, "main", "t.txt");
        let p = planned(&git, &forge, names.last().unwrap());
        let before = forge.calls("builds");
        assert!(!run_as(&git, &forge, &p, false).unwrap().is_partial());
        forge.calls("builds") - before
    };
    for n in 1..=reads {
        let (t, _work, git, forge, names) = stack(&[true, true]);
        forge.require("builds");
        forge.push_after_merge(1, "main", "t.txt");
        let p = planned(&git, &forge, names.last().unwrap());
        forge.fail_next("builds", n, "CI is down");
        let report = run_as(&git, &forge, &p, false).unwrap();
        if report.is_partial() {
            let stopped = report.stopped.as_ref().unwrap();
            assert!(stopped.reason.contains("CI is down"), "read {n}: {:?}", report.lines());
            continue;
        }
        let again = built_again(&runs_of(t.path(), &forge), 0);
        assert!(!again, "read {n} failed, and files that had passed built again: {:?}", report.lines());
    }
}

/// Somebody lands on trunk before a pull request that needs no restack of its own: its squash would
/// put their commit on trunk beside files no build saw, so it is restacked onto trunk and builds.
#[test]
fn trunk_moving_under_a_pull_request_that_does_not_clash_restacks_and_builds_it() {
    let (t, _work, git, forge, names) = stack(&[true, false]);
    forge.require("builds");
    forge.push_after_merge(2, "main", "t2.txt");
    let p = planned(&git, &forge, names.last().unwrap());
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(!report.is_partial(), "{:?}", report.lines());
    let said = report.lines().iter().any(|l| l.starts_with("#3: main had commits the stack did not"));
    assert!(said, "{:?}", report.lines());
    let last = forge.merge_heads().last().cloned().flatten().unwrap();
    let files = git_at(&t.path().join("origin.git"), &["ls-tree", "-r", "--name-only", &last]);
    assert!(files.contains("t2.txt"), "#3 merged as built, with their commit under it");
    assert!(forge.passed().contains(&last), "and its build passed");
}

/// Somebody pushes to a branch of the stack after the first merge: the run stops before that pull
/// request merges, and nothing is pushed over their commit.
#[test]
fn a_push_to_a_branch_between_merges_stops_it() {
    let (t, _work, git, forge, names) = stack(&[true, false]);
    forge.require("builds");
    // b2 sits on b1 without editing its line: after b1 merges it is not restacked again, so the
    // head this run pushed for it is the one that has to still be there.
    forge.push_after_merge(2, "b2", "h.txt");
    let p = planned(&git, &forge, names.last().unwrap());
    let report = run_as(&git, &forge, &p, false).unwrap();
    let stopped = report.stopped.as_ref().expect("it stops");
    assert_eq!(stopped.at.as_deref(), Some("b2"));
    assert_eq!(stopped.reason, "#3: Mate pushed to it meanwhile; look at it and Merge again");
    assert_eq!(forge.merges().len(), 2, "{:?}", report.lines());
    let theirs = git_at(&t.path().join("origin.git"), &["log", "-1", "--format=%s", "b2"]);
    assert_eq!(theirs, "mate: h.txt", "their commit stays");
}

/// Somebody pushes to a branch just as its merge is asked for, with others above it restacked to carry their
/// builds: the run ends with who pushed, their commit stays, and what is above builds like any push.
#[test]
fn a_push_as_a_carried_pull_request_merges_is_told() {
    let (t, work, git, forge, names) = stack(&[true, true, true]);
    forge.require("builds");
    let (origin, at) = (t.path().join("origin.git"), t.path().join("mate"));
    sh(&work, &["clone", "-q", origin.to_str().unwrap(), at.to_str().unwrap()]);
    forge.before_next("merge", 2, move || {
        sh(&at, &["fetch", "-q"]);
        sh(&at, &["checkout", "-q", "b1"]);
        commit(&at, "h.txt", "theirs\n", "theirs");
        sh(&at, &["-c", "user.name=Carla Mendes", "commit", "-q", "--amend", "--no-edit", "--reset-author"]);
        sh(&at, &["push", "-q", "origin", "b1"]);
    });
    let p = planned(&git, &forge, names.last().unwrap());
    let report = run_as(&git, &forge, &p, false).unwrap();
    let stopped = report.stopped.as_ref().expect("it stops");
    assert_eq!((stopped.at.as_deref(), &*stopped.reason), (Some("b1"), "Carla Mendes pushed to it"));
    assert_eq!(forge.merges().len(), 1, "{:?}", report.lines());
    assert_eq!(git_at(&origin, &["log", "-1", "--format=%s", "b1"]), "theirs");
    for b in ["b2", "b3"] {
        assert!(
            !git_at(&origin, &["log", "-1", "--format=%B", b]).contains("[skip ci]"),
            "{b} would not build"
        );
    }
}

/// Somebody takes a commit off a branch as the run goes, and nobody fetched that: it is not put back, neither by a
/// restack of it nor by the push that takes the marker off. It is no conflict, the stop says what it is, and the
/// branch here is not moved for a push that will not go.
#[test]
fn what_is_taken_off_a_branch_while_a_stack_merges_stays_off() {
    for (of, call) in [("b3", "merge"), ("b1", "set_build_status")] {
        let (t, _work, git, forge, _) = stack(&[true, true, true]);
        forge.require("builds");
        let origin = t.path().join("origin.git");
        if call != "merge" {
            forge.fail_next(call, 1, "403 Forbidden");
            forge.fail_next(call, 2, "403 Forbidden");
        }
        let (there, sent) = (origin.clone(), std::sync::Arc::new(std::sync::Mutex::new(String::new())));
        let was = sent.clone();
        forge.before_next(call, if call == "merge" { 1 } else { 2 }, move || {
            *was.lock().unwrap() = git_at(&there, &["rev-parse", of]);
            takes_off(&there, of)
        });
        let p = planned(&git, &forge, "b2");
        let report = run_as(&git, &forge, &p, false).unwrap();
        let there = git_at(&origin, &["log", "--format=%s", of]);
        let why = report.stopped.as_ref().map(|s| s.reason.clone()).unwrap_or_default();
        assert!(why.contains(&format!("off origin/{of}")) && !why.contains("edits lines"), "{of}: {why:?}");
        assert!(!there.lines().any(|l| l.starts_with(&format!("{of}:"))), "{there}");
        assert_eq!(git.rev_parse(of).unwrap(), *sent.lock().unwrap(), "{of} was moved here: {why}");
    }
}

/// The host refuses the status: the head is pushed again without the marker, and builds.
#[test]
fn a_status_the_host_refuses_builds_instead() {
    let (_t, _work, git, forge, names) = stack(&[true]);
    forge.require("builds");
    // Twice: a refusal is asked once more.
    forge.fail_next("set_build_status", 1, "403 Forbidden");
    forge.fail_next("set_build_status", 2, "403 Forbidden");
    let before = forge.ran().len();
    let p = planned(&git, &forge, names.last().unwrap());
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(!report.is_partial(), "{:?}", report.lines());
    assert!(
        report.lines().iter().any(|l| l.contains("could not be said on the new commit")),
        "{:?}",
        report.lines()
    );
    assert_eq!(forge.ran().len() - before, 1, "built again: {:?}", report.lines());
    let head = forge.merge_heads()[1].clone().unwrap();
    assert!(!git.message_of(&head).unwrap().contains("[skip ci]"));
}

/// Not required: carried without a status.
#[test]
fn where_builds_are_not_required_nothing_is_said() {
    law(&Case {
        host: ProviderKind::Bitbucket,
        edits: vec![Edit::Clash],
        checks: Checks::NoBuilds,
        ci_takes: 1,
        ci_late: 0,
        behind: false,
        meanwhile: None,
        refuse: false,
        ci_down: None,
    })
    .unwrap();
}

/// Merge checks that could not be read: restacked pull requests build, and the plan says why.
#[test]
fn unread_merge_checks_build_again() {
    let (_t, _work, git, forge, names) = stack(&[true]);
    let p = planned(&git, &forge, names.last().unwrap());
    assert!(matches!(p.carry, Carry::Cannot(_)), "{:?}", p.carry);
    let before = forge.ran().len();
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(!report.is_partial(), "{:?}", report.lines());
    assert_eq!(forge.ran().len() - before, 1);
}

/// A run that carries nothing leaves a commit it never moves to the host's own rules, as with one pull request: it
/// does not wait for a build that nobody may ever start.
#[test]
fn a_run_that_carries_nothing_waits_for_no_build_of_what_it_does_not_move() {
    let (_t, work, git, forge, _) = stack(&[false]);
    forge.builds_start_late(u32::MAX / 2);
    sh(&work, &["checkout", "-q", "b1"]);
    commit(&work, "docs.md", "words\n", "b1: words");
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    pushed_ago(&work, "b1", 3);
    let p = planned(&git, &forge, "b1");
    assert_eq!(p.unbuilt_said().unwrap(), "#2: No build yet for the newest commit, 3 minutes after the push");
    assert!(!p.carry.carries() && !p.steps[1].builds.is_empty(), "{:?}", p.carry);
    let begun = std::time::Instant::now();
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(report.stopped.is_none() && forge.merges().len() == 2, "{:?}", report.lines());
    assert!(begun.elapsed() < std::time::Duration::from_secs(60));
}

/// The plan says which way it goes, and the steps it will show.
#[test]
fn the_plan_says_how_the_builds_go() {
    let (_t, _work, git, forge, names) = stack(&[true, true]);
    forge.require("builds");
    let p = planned(&git, &forge, names.last().unwrap());
    assert_eq!(p.carry, Carry::UpToDate { post: true });
    assert!(
        p.carry_said()
            .unwrap()
            .starts_with("Up to date with main: files unchanged from the build that passed")
    );
    let said = p.before_said(&p.steps[1]).unwrap();
    assert_eq!(
        said,
        "Before #2 merges: restack and push #2 and #3 — #2's files unchanged from the build that passed: merging without rebuilding"
    );
    let titles = p.titles();
    assert!(titles.contains(&"#2: files unchanged from the build that passed".to_string()), "{titles:?}");
    assert!(!titles.iter().any(|t| t.starts_with("Wait for")), "{titles:?}");
}

/// The law's check catches a run that merged files nobody built: a head pushed with CI skipped
/// whose files differ from every build that passed.
#[test]
fn the_check_sees_a_tree_nobody_built() {
    let (t, work, _git, forge, _names) = stack(&[true]);
    sh(&work, &["checkout", "-q", "b1"]);
    commit(
        &work,
        "other.txt",
        "never built\n",
        "b1: more\n\n[skip ci] files unchanged from 0123456789ab, whose builds passed",
    );
    sh(&work, &["push", "-q", "-f", "origin", "b1"]);
    let id = forge.pr("b1").id;
    let skipped = git_at(&work, &["rev-parse", "b1"]);
    assert!(forge.commit_builds(id, &skipped).unwrap().is_empty(), "skipped");
    // The pull request's own list still shows the pass of the head it had: only by commit is the
    // new head seen unbuilt.
    assert!(!forge.builds(id).unwrap().is_empty(), "the old head's pass is listed too");
    let head = git_at(&work, &["rev-parse", "b1^{tree}"]);
    let green: Vec<String> = forge
        .passed()
        .iter()
        .map(|c| git_at(&t.path().join("origin.git"), &["rev-parse", &format!("{c}^{{tree}}")]))
        .collect();
    assert!(!green.contains(&head), "the law's check sees it");
}

/// The second merge is taken by the host and not made. The branch it was asked to merge stays as
/// it was asked, on origin and here, with the line that skips CI: taking it off would move the
/// branch under a merge the host may still make.
#[test]
fn a_merge_not_known_yet_leaves_the_branch_that_skips_ci_as_it_was_asked() {
    let (t, work, git, forge, names) = stack(&[true, true, true]);
    forge.require("builds");
    let origin = t.path().join("origin.git");
    let p = planned(&git, &forge, names.last().unwrap());
    assert!(p.carry.carries(), "{:?}", p.carry);
    forge.refuse_next("merge", 2, "later never");
    let heads =
        |dir: &Path| git_at(dir, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads"]);
    let when_asked = std::sync::Arc::new(std::sync::Mutex::new(None));
    let (seen, there, here) = (when_asked.clone(), origin.clone(), work.clone());
    forge.before_next("merge", 2, move || {
        *seen.lock().unwrap() = Some((heads(&there), heads(&here)));
    });
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(report.asked().is_some(), "{report:?}");
    assert_eq!(*when_asked.lock().unwrap(), Some((heads(&origin), heads(&work))), "{:?}", report.lines());
    let asked = git_at(&origin, &["log", "-1", "--format=%B", "refs/heads/b1"]);
    assert!(asked.contains("[skip ci]"), "{asked}");
    assert_eq!(forge.writes().last().map(String::as_str), Some("merge"));
}

/// Killed after a head went out with the line that skips CI, and before its build was said there: no
/// CI ever runs on that head, so it is the next press of Merge that has to push it again.
#[test]
fn a_head_left_skipping_ci_by_a_kill_is_built_and_merged_by_the_next_press() {
    let (t, work, git, forge, names) = stack(&[true, true]);
    forge.require("builds");
    let origin = t.path().join("origin.git");
    let top = names.last().unwrap();
    let planned = || planned(&git, &forge, top);
    let p = planned();
    assert!(p.carry.carries(), "{:?}", p.carry);
    forge.before_next("set_build_status", 1, || std::panic::resume_unwind(Box::new("killed")));
    let killed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_as(&git, &forge, &p, false)));
    assert!(killed.is_err(), "the run reaches the status of b1");
    let says = |b: &str| git_at(&origin, &["log", "-1", "--format=%B", &format!("refs/heads/{b}")]);
    assert!(says("b1").contains("[skip ci]"), "{}", says("b1"));
    assert!(git_at(&work, &["log", "-1", "--format=%B", "b1"]).contains("[skip ci]"));
    let left = git.rev_parse("b1").unwrap();
    let builds = forge.commit_builds(forge.pr("b1").id, &left).unwrap();
    assert!(builds.is_empty(), "no build runs on it: {builds:?}");

    // What the row's own buttons do next: sync, then push, which points b1 at trunk.
    murdock_core::stack::sync(&git, &forge).unwrap();
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    assert_eq!(git.rev_parse("b1").unwrap(), left, "neither writes the head again");
    let next = planned();
    assert_eq!(next.steps.first().map(|s| s.branch.as_str()), Some("b1"), "{:?}", next.stop);
    let note = next.note.clone().unwrap_or_default();
    assert!(note.contains("head skips CI and has no build: it is pushed again, and builds"), "{note}");
    let report = run_as(&git, &forge, &next, false).unwrap();
    assert!(report.stopped.is_none(), "{:?}", report.lines());
    assert!(names.iter().all(|b| forge.pr(b).state == PrState::Merged), "{:?}", report.lines());
    let ran = forge.ran();
    let landed = forge.pr("b1").source_commit.unwrap();
    assert!(landed != left && ran.contains(&landed), "b1 merged at a commit CI ran on: {ran:?}");
}

/// Whether the branch asks for builds, how many calls one takes, which edits the line of the one under it, who is about,
/// and whether the branches are kept.
type AroundOne = (bool, u32, Option<usize>, world::Cast, bool);

fn around() -> BoxedStrategy<AroundOne> {
    (any::<bool>(), 1..=3u32, prop::option::weighted(0.8, 1..3usize), world::cast(), any::<bool>()).boxed()
}

fn with_others((asks, takes, clash, others, keep): AroundOne) -> world::campaign::Judged {
    own_home_that_waits_for_no_build();
    let w = world::World::new(ProviderKind::Bitbucket);
    w.forge.set_strategies(&[MergeStrategy::Squash]);
    w.forge.ci_per_commit(takes);
    let names = w.line(&["b0", "b1", "b2"], clash.as_slice());
    for b in &names {
        (0..=takes).for_each(|_| drop(w.forge.builds(w.forge.pr(b).id).unwrap()));
    }
    w.forge.require(if asks { "builds" } else { "" });
    world::press::merged(&w, &names, "b2", (Commits::One, keep), &others)
}

/// `just others`.
#[test]
fn others_around_a_carried_build() {
    world::campaign::campaign(around, with_others);
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 12, ..oracle::config() })]

    /// The same where the builds are carried.
    #[test]
    fn a_carried_merge_with_others_about_loses_nothing_and_says_what_stays(c in around()) {
        world::campaign::holds(with_others(c))?;
    }
}
