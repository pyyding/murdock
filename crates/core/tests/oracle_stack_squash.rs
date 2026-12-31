//! Law: a stack merged one commit per pull request lands each, bottom first, as exactly one new
//! commit on trunk made by the host's own squash — trunk ends holding the top's tree — and
//! titled like the pull request. It rewrites nothing under a conflict: those branches keep their
//! commits, so their builds and approvals still hold. A pull request that edits lines the one
//! under it changed is found before the host is asked, restacked onto trunk with the ones above
//! it, pushed, and landed like the rest.
//!
//! And: the plan writes no ref, and names every branch that is rewritten for it, and no other: before
//! which merge it is restacked, and what is restacked after the last. A run that would have to move a branch its plan
//! does not name, or one that has other commits by then, stops instead.
//!
//! And: whatever stops a run, at whatever step, once the sync after it is done no open pull request goes to a branch
//! that merged or is not on origin.
//!
//! Source: `docs/stack-merge.md`, "One commit per pull request" (2026-12-06) — the host squashes
//! each pull request bottom first, each pointed at trunk first; git keeps a change both sides
//! made once, so a child lands only its own; a conflict is checked in memory before each merge. The
//! plan names what moves: here, 2026-12-14 (`stack/effect.rs`).
//! Domain: a stack of 1–3 branches of 1–3 commits each, all with open pull requests on a host
//! that allows squash; maybe one branch above the bottom rewrites a file its parent added (a
//! conflict), or edits other lines of a file its parent edited too (clean); maybe a teammate
//! lands an unrelated commit on trunk before the run; maybe the checkout has uncommitted work,
//! which stops a stack before anything lands where the run restacks the checked-out branch, and
//! is otherwise kept as it was; maybe work of its own off the bottom branch, or on the
//! top one, that is not merged; maybe the clone fetches trunk alone, so no
//! `origin/<branch>` ref is there to read back after a push. For a stop: three branches, two or all of them
//! landed by squash or by fast-forward, with a clash, with trunk ahead and with builds or without; at any call to the
//! host a commit of mine, a teammate's push, commits taken off, a failed build, a stop I ask for, or no answer.
//! Reference: the branches' trees and tips before the run; the pull requests' titles.
//! Production path: `stack::merge::plan_as(.., Commits::One)` then `stack::merge::run_as`, what
//! Merge stack and `murdock merge --one-commit --yes` do.
//! Prove it rejects: `the_check_sees_a_lost_tree`.
//!
//! And: a merge with one commit for each pull request, where some clash, with the cast of `world/` about, passes both of its judges, and so does the
//! clean-up after it (`docs/oracle.md`, "Other people and clutter").

mod oracle;
mod support;
mod world;

use std::path::{Path, PathBuf};

use murdock_core::config::Commits;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, MergeRequest, MergeStrategy, PrState, ProviderKind};
use murdock_core::git::Git;
use murdock_core::git::journal::Recording;
use murdock_core::progress::Progress;
use murdock_core::stack::effect::{Agreed, Effect, There, after_merge, after_plan};
use murdock_core::stack::merge::{Plan, plan_as, run_as, sync_after};
use murdock_core::stack::state::BranchInfo;
use murdock_core::stack::store::Tracked;
use murdock_core::stack::{Store, branch_states, sync, sync_after_merge, track};
use proptest::prelude::*;
use support::*;

fn git_at(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn a_stack_lands_one_host_squash_per_pull_request(
        sizes in prop::collection::vec(1usize..=3, 1..=3),
        edit in prop::option::weighted(0.4, (1usize..3, any::<bool>())),
        moved in prop::bool::weighted(0.3),
        dirty in prop::bool::weighted(0.15),
        side in prop::bool::weighted(0.4),
        narrow in prop::bool::weighted(0.3),
        above in prop::bool::weighted(0.4),
    ) {
        own_home_that_waits_for_no_build();
        let (t, work, git) = repo();
        let origin = t.path().join("origin.git");
        let names: Vec<String> = (0..sizes.len()).map(|j| format!("b{j}")).collect();
        let edit = edit.filter(|(j, _)| *j < names.len());
        let overlap = edit.filter(|(_, same)| *same).map(|(j, _)| j);
        // A file trunk already has, which a parent and its child may both edit, far apart.
        let lines: Vec<String> = (0..12).map(|i| format!("line {i}")).collect();
        commit(&work, "shared.txt", &(lines.join("\n") + "\n"), "shared");
        sh(&work, &["push", "-q", "origin", "main"]);
        for (j, n) in sizes.iter().enumerate() {
            sh(&work, &["checkout", "-q", "-b", &names[j]]);
            for k in 0..*n {
                commit(&work, &format!("b{j}-{k}.txt"), &format!("{j}{k}\n"), &format!("b{j}: commit {k}"));
            }
            match edit {
                Some((at, true)) if at == j => {
                    // Rewrites the file its parent added: both sides added it, differently.
                    commit(&work, &format!("b{}-0.txt", j - 1), "changed above\n", &format!("b{j}: edits its parent"));
                }
                Some((at, false)) if at == j || at == j + 1 => {
                    // The parent edits the top of the shared file, the child its bottom.
                    let mut now: Vec<String> = std::fs::read_to_string(work.join("shared.txt")).unwrap().lines().map(str::to_string).collect();
                    let i = if at == j { now.len() - 1 } else { 0 };
                    now[i] = format!("edited by b{j}");
                    commit(&work, "shared.txt", &(now.join("\n") + "\n"), &format!("b{j}: edits shared"));
                }
                _ => {}
            }
            track(&git, &names[j], if j == 0 { "main" } else { &names[j - 1] }).unwrap();
        }
        // Another piece of work off the bottom branch, not part of the stack being merged.
        if side {
            sh(&work, &["checkout", "-q", "-b", "side", &names[0]]);
            commit(&work, "side.txt", "side\n", "side: its own work");
            track(&git, "side", &names[0]).unwrap();
            sh(&work, &["checkout", "-q", names.last().unwrap()]);
        }
        // And one on the top, which the merge leaves open.
        if above {
            sh(&work, &["checkout", "-q", "-b", "above", names.last().unwrap()]);
            commit(&work, "above.txt", "above\n", "above: its own work");
            track(&git, "above", names.last().unwrap()).unwrap();
            sh(&work, &["checkout", "-q", names.last().unwrap()]);
        }
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        forge.set_strategies(&[MergeStrategy::FastForward, MergeStrategy::Squash]);
        forge.moves_refs(&origin);
        submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
        if narrow {
            // A clone that fetches trunk alone (`--depth`, `--single-branch`): pushes go
            // through, but leave no `origin/<branch>` behind to read back.
            sh(&work, &["config", "remote.origin.fetch", "+refs/heads/main:refs/remotes/origin/main"]);
            for b in names.iter().chain(side.then(|| "side".into()).iter()).chain(above.then(|| "above".into()).iter()) {
                sh(&work, &["update-ref", "-d", &format!("refs/remotes/origin/{b}")]);
            }
        }
        let side_tip = side.then(|| git_at(&work, &["rev-parse", "side"]));
        let above_tip = above.then(|| git_at(&work, &["rev-parse", "above"]));
        let tips: Vec<String> = names.iter().map(|b| git_at(&work, &["rev-parse", b])).collect();
        if moved {
            // A teammate lands something unrelated on trunk after the stack was pushed.
            puts_on(&origin, "main", "mate.txt");
            sh(&work, &["fetch", "-q", "origin"]);
        }
        let main_before = git_at(&origin, &["rev-parse", "main"]);

        let infos = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
        let refs = git_at(&work, &["for-each-ref"]);
        let p = plan_as(&git, &forge, &infos, names.last().unwrap(), Commits::One).unwrap();
        prop_assert_eq!(p.steps.len(), names.len(), "everything is ready: {:?}", p.stop);
        prop_assert_eq!(p.strategy, MergeStrategy::Squash);
        let after = after_plan(&git, &forge, &infos, &p).unwrap();
        prop_assert_eq!(git_at(&work, &["for-each-ref"]), refs, "the plan writes no ref");
        let dirty = dirty && names.len() > 1;
        if dirty {
            std::fs::write(work.join("shared.txt"), "not committed\n").unwrap();
        }
        let report = run_as(&git, &forge, &p, false).unwrap();
        // Uncommitted work under a branch the run restacks on the way stops it before anything
        // lands, rather than partway; anywhere else it is no reason (`stacking-model.md` 31).
        let on = sh(&work, &["symbolic-ref", "--short", "HEAD"]);
        if dirty && p.stands.contains_key(&on) {
            prop_assert!(report.is_partial(), "{:?}", report.lines());
            prop_assert!(forge.merges().is_empty(), "nothing merged: {:?}", forge.merges());
            prop_assert_eq!(git_at(&origin, &["rev-parse", "main"]), main_before);
            return Ok(());
        }
        if dirty {
            let kept = std::fs::read_to_string(work.join("shared.txt")).unwrap();
            prop_assert_eq!(kept, "not committed\n", "the uncommitted work is as it was");
        }

        // Nothing under the conflict rewritten: each merged its own head. From it up, each was
        // restacked onto trunk and pushed first, so merged a new one.
        let restacked_from = overlap.unwrap_or(names.len());
        let heads: Vec<String> = forge.merge_heads().into_iter().map(Option::unwrap_or_default).collect();
        for (j, head) in heads.iter().enumerate() {
            if j < restacked_from {
                prop_assert_eq!(head.clone(), tips[j].clone(), "{} untouched", names[j]);
            } else {
                prop_assert_ne!(head.clone(), tips[j].clone(), "{} restacked", names[j]);
            }
        }
        // The plan said so, before the first merge: each of them in the place it happened.
        for (j, step) in p.steps.iter().enumerate() {
            let said: Vec<&str> = step.restacks.iter().filter_map(Effect::restacks).collect();
            let mut want: Vec<&str> = match overlap {
                Some(at) if at == j => names[j..].iter().map(String::as_str).collect(),
                _ => Vec::new(),
            };
            want.extend((above && !want.is_empty()).then_some("above"));
            prop_assert_eq!(said, want, "before {}", names[j]);
        }
        let above_now = above.then(|| git_at(&work, &["rev-parse", "above"]));
        prop_assert_eq!(above_now != above_tip, above && overlap.is_some(), "above moves with what it sits on");
        let tips = heads;
        prop_assert_eq!(forge.merges().len(), names.len(), "every one, bottom first: {:?}", report.lines());
        for (j, (id, strategy)) in forge.merges().iter().enumerate() {
            prop_assert_eq!(*id, forge.pr(&names[j]).id, "bottom first");
            prop_assert_eq!(*strategy, MergeStrategy::Squash);
        }
        // Trunk: one host commit per landed pull request, in order, ending on the last one's tree.
        let log = git_at(&origin, &["log", "--reverse", "--format=%s", &format!("{main_before}..main")]);
        let want: Vec<String> =
            names.iter().map(|b| format!("{} (pull request #{})", forge.pr(b).title, forge.pr(b).id)).collect();
        prop_assert_eq!(log.lines().map(str::to_string).collect::<Vec<_>>(), want, "one commit per pull request");
        // Every squash titled like its pull request, as Murdock asked; never the host's "Merged in".
        prop_assert!(!log.contains("Merged in"), "{}", log);
        let parents = sh(&origin, &["rev-list", "--min-parents=2", &format!("{main_before}..main")]);
        prop_assert_eq!(parents, String::new(), "no merge commits");
        // Trunk differs from the last landed branch by the teammate's file alone, if any.
        let differs = sh(&origin, &["diff", "--name-only", tips.last().unwrap(), "main"]);
        // A restacked top sits on trunk as it was then, the teammate's commit included.
        let mate = moved && overlap.is_none();
        prop_assert_eq!(differs, if mate { "mate.txt" } else { "" }, "trunk holds what landed");
        prop_assert!(!report.is_partial(), "{:?}", report.lines());
        // A merge touches its own stack only: other work here stays where it was.
        if let Some(tip) = &side_tip {
            prop_assert_eq!(&git_at(&work, &["rev-parse", "side"]), tip, "side untouched");
        }
        if let Some(j) = overlap {
            let said = report.lines().join("\n");
            for b in names[j..].iter().map(String::as_str).chain(above.then_some("above")) {
                let did = |l: &String| matches!(Effect::of(l), Some(Effect::Restack { pr, branch, pushed: true }) if branch == b && pr == Some(forge.pr(b).id));
                prop_assert!(report.lines().iter().any(did), "{}: {}", b, said);
            }
        }
        // What follows the last merge, and with it every branch that is another one than before.
        let synced = sync(&git, &forge).unwrap();
        prop_assert!(synced.stopped.is_none(), "{:?}", synced);
        let mut moved: Vec<&str> = overlap.into_iter().flat_map(|j| &names[j..]).map(String::as_str).collect();
        for (b, was) in [("side", &side_tip), ("above", &above_tip)] {
            moved.extend(was.as_ref().filter(|was| git_at(&work, &["rev-parse", b]) != **was).map(|_| b));
        }
        moved.sort_unstable();
        let mut named = p.rewrites(&after);
        named.sort_unstable();
        prop_assert_eq!(named, moved, "{}", p.promise(&after));
    }
}

/// Between the plan and the run a teammate lands the first one's change and edits the same line after it.
/// It no longer merges, and a restack would go through: nobody said yes to its branch being rewritten.
#[test]
fn a_branch_the_plan_does_not_name_is_not_moved() {
    own_home_that_waits_for_no_build();
    let (t, work, git) = repo();
    let origin = t.path().join("origin.git");
    commit(&work, "b0.txt", "as it was\n", "main: b0.txt");
    sh(&work, &["push", "-q", "origin", "main"]);
    for (b, on) in [("b0", "main"), ("b1", "b0")] {
        sh(&work, &["checkout", "-q", "-b", b]);
        commit(&work, &format!("{b}.txt"), "mine\n", b);
        track(&git, b, on).unwrap();
    }
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.set_strategies(&[MergeStrategy::Squash]);
    forge.moves_refs(&origin);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    let (infos, p) = plans(&git, &forge, "b1");
    assert!(p.promise(&after_plan(&git, &forge, &infos, &p).unwrap()).ends_with("No branch is rewritten."));
    let mate = clone_at(&origin, "mate", "main");
    commit(&mate, "b0.txt", "mine\n", "mate: the same change");
    commit(&mate, "b0.txt", "theirs\n", "mate: and another");
    sh(&mate, &["push", "-q", "origin", "main"]);
    let tip = git_at(&work, &["rev-parse", "b0"]);
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert_eq!(report.stopped.as_ref().and_then(|s| s.at.as_deref()), Some("b0"), "{:?}", report.lines());
    assert!(forge.merges().is_empty());
    assert_eq!(git_at(&work, &["rev-parse", "b0"]), tip);
    assert_eq!(git_at(&origin, &["rev-parse", "b0"]), tip);
}

/// The rows as they are now, and the plan of the stack up to `top` made of them.
fn plans(git: &Git, forge: &FakeForge, top: &str) -> (Vec<BranchInfo>, Plan) {
    let infos = infos(git, forge);
    let p = plan_as(git, forge, &infos, top, Commits::One).unwrap();
    (infos, p)
}

/// Two pull requests, `b1` editing the line `b0` changed, so the plan restacks it, and `c` on top.
fn clashing() -> (tempfile::TempDir, PathBuf, Recording, FakeForge) {
    clashing_with(|_| {})
}

/// The same with `more` done on `c` before any of it is pushed.
fn clashing_with(more: impl Fn(&Path)) -> (tempfile::TempDir, PathBuf, Recording, FakeForge) {
    own_home_that_waits_for_no_build();
    let (t, work, git) = repo();
    for (b, on, file) in [("b0", "main", "same.txt"), ("b1", "b0", "same.txt"), ("c", "b1", "c.txt")] {
        sh(&work, &["checkout", "-q", "-b", b]);
        commit(&work, file, &format!("{b}\n"), b);
        track(&git, b, on).unwrap();
    }
    more(&work);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.set_strategies(&[MergeStrategy::Squash]);
    forge.moves_refs(&t.path().join("origin.git"));
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    (t, work, git, forge)
}

/// A file git does not track, untracked or ignored, at a path a step brings in, where a branch the
/// merge restacks is checked out: the restack would refuse over it or write over it, so nothing lands,
/// and the file stays as it was.
#[test]
fn a_file_git_does_not_track_where_a_restack_goes_stops_it_before_anything_lands() {
    for file in ["c.txt", "c.local"] {
        let (_t, work, git, forge) = clashing_with(|work| {
            std::fs::write(work.join(".git/info/exclude"), "*.local\n").unwrap();
            std::fs::write(work.join("c.local"), "c's\n").unwrap();
            sh(work, &["add", "-f", "c.local"]);
            sh(work, &["commit", "-q", "-m", "c: local"]);
        });
        let (_, p) = plans(&git, &forge, "c");
        assert!(p.stands.contains_key("b1"), "{file}: the plan restacks b1: {:?}", p.stands);
        sh(&work, &["checkout", "-q", "b1"]);
        std::fs::write(work.join(file), "mine\n").unwrap();
        let refs = git_at(&work, &["for-each-ref"]);

        let report = run_as(&git, &forge, &p, false).unwrap();
        let stopped = report.stopped.as_ref().expect("it stops");
        assert!(
            stopped.reason.contains(&format!("where {file} is not tracked")),
            "{file}: {}",
            stopped.reason
        );
        assert!(forge.merges().is_empty(), "{file}: nothing lands");
        assert_eq!(git_at(&work, &["for-each-ref"]), refs, "{file}: nothing moved");
        assert_eq!(std::fs::read_to_string(work.join(file)).unwrap(), "mine\n");
        assert!(git_at(&work, &["status", "--porcelain", "--ignored"]).contains(file));
    }
}

/// Does `change` now, or as the first merge is asked for.
fn meanwhile(forge: &FakeForge, during: bool, change: impl FnOnce() + Send + 'static) {
    if during { forge.before_next("merge", 1, change) } else { change() }
}

/// A branch stacked on it after the plan was read is not pushed with the ones the plan names: nothing lands, or
/// where it came as the first merged, no more.
#[test]
fn a_branch_that_joined_after_the_plan_stops_it() {
    for during in [false, true] {
        let (_t, work, git, forge) = clashing();
        let (_, p) = plans(&git, &forge, "b1");
        let (at, b1) = (work.clone(), git_at(&work, &["rev-parse", "b1"]));
        meanwhile(&forge, during, move || {
            sh(&at, &["checkout", "-q", "-b", "late", "b1"]);
            commit(&at, "late.txt", "late\n", "late");
            let git = unkept(&at);
            let base = git.rev_parse("b1").unwrap();
            let mut store = Store::load(&git).unwrap();
            let was = store.get("b1").unwrap().clone();
            let late = Tracked { parent: "b1".into(), base, upstream: None, ..was };
            store.branches.insert("late".into(), late);
            store.save(&git, "track late").unwrap();
        });
        let report = run_as(&git, &forge, &p, false).unwrap();
        let stopped = report.stopped.as_ref().expect("it stops");
        let says = match during {
            true => "late is not restacked: it was stacked here after the merge was shown",
            false => "late was stacked on them since the plan",
        };
        assert!(stopped.reason.contains(says), "{stopped:?}");
        assert_eq!((report.plan_again().is_some(), forge.merges().len()), (!during, during.into()));
        assert_eq!(git_at(&work, &["rev-parse", "b1"]), b1);
    }
}

/// A commit made while the preview was open, on a branch it names or on one above that it does not land:
/// neither goes to the host with the rest.
#[test]
fn a_commit_made_after_the_plan_goes_nowhere() {
    for (lands, on, during) in [("b1", "b1"), ("b1", "c"), ("c", "c")]
        .into_iter()
        .flat_map(|(lands, on)| [(lands, on, false), (lands, on, true)])
    {
        let (t, work, git, forge) = clashing();
        let origin = t.path().join("origin.git");
        let (_, p) = plans(&git, &forge, lands);
        let at = work.clone();
        meanwhile(&forge, during, move || {
            sh(&at, &["checkout", "-q", on]);
            commit(&at, "secret.txt", "not for the host\n", "a commit nobody saw");
        });
        let was = git_at(
            &origin,
            &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads/b1", "refs/heads/c"],
        );
        let report = run_as(&git, &forge, &p, false).unwrap();
        let stopped = report.stopped.as_ref().expect("it stops");
        let says = match during {
            true => format!(
                "“a commit nobody saw” was committed to {on} during the merge. It is still here and was not pushed. "
            ),
            false => format!("{on} has other commits since the plan"),
        };
        assert!(stopped.reason.contains(&says), "{}", stopped.reason);
        assert!(!stopped.reason.contains("before it is restacked"), "{}", stopped.reason);
        let then = match (lands, on) {
            ("b1", "c") => "Merge the rest to go on".to_string(),
            _ => format!("Push {on}, then merge the rest"),
        };
        assert!(!during || stopped.reason.ends_with(&then), "{}", stopped.reason);
        assert!(during || stopped.reason.starts_with(&says), "{}", stopped.reason);
        assert_eq!((report.plan_again().is_some(), forge.merges().len()), (!during, during.into()));
        let now = git_at(
            &origin,
            &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads/b1", "refs/heads/c"],
        );
        assert_eq!(now, was, "nothing was pushed");
    }
}

/// The checkout an earlier stop left behind: `b0` merged and is gone, `b1` sits on trunk here, and its pull request
/// still goes to `b0`.
#[test]
fn a_sync_points_one_that_goes_to_what_merged_at_trunk_and_says_so() {
    for theirs in [false, true] {
        let (_t, work, git, forge) = clashing();
        let (_, p) = plans(&git, &forge, "b0");
        run_as(&git, &forge, &p, false).unwrap();
        let mut store = Store::load(&git).unwrap();
        store.branches.get_mut("b1").unwrap().parent = "main".into();
        store.branches.remove("b0");
        store.save(&git, "stopped").unwrap();
        sh(&work, &["checkout", "-q", "c"]);
        sh(&work, &["branch", "-q", "-D", "b0"]);
        if theirs {
            forge.set_author("b1", "Carla");
        }

        for last_heard in [true, false] {
            if !last_heard {
                sh(&work, &["update-ref", "-d", "refs/remotes/origin/b0"]);
            }
            let change = murdock_core::session::change_of(&git, &forge.pr("b1")).unwrap();
            assert!(!change.read.diff.files.is_empty(), "its page can be read");
        }

        let report = sync(&git, &forge).unwrap();
        let id = forge.pr("b1").id;
        let goes = forge.pr("b1").destination_branch;
        if theirs {
            assert_eq!((goes.as_str(), report.asks.len()), ("b0", 1), "{:?}", report.lines());
        } else {
            assert_eq!(goes, "main", "{:?}", report.lines());
            assert!(
                report.lines().contains(&format!("#{id} b1: destination b0 → main")),
                "{:?}",
                report.lines()
            );
        }
    }
}

/// A sync somebody starts pushes what they committed here, and its report names it.
#[test]
fn a_sync_names_the_commit_a_pull_request_shows_for_the_first_time() {
    let (_t, work, git, forge) = clashing();
    let (_, p) = plans(&git, &forge, "b0");
    run_as(&git, &forge, &p, false).unwrap();
    sh(&work, &["checkout", "-q", "c"]);
    commit(&work, "mine.txt", "mine\n", "Say what is new");
    let (said, id) = (sync(&git, &forge).unwrap().lines(), forge.pr("c").id);
    assert!(said.contains(&format!("#{id} gets your new commit: Say what is new")), "{said:?}");
    assert_eq!(said.iter().filter(|l| l.contains("new commit")).count(), 1, "{said:?}");
}

/// When the commit nobody was shown is made.
#[derive(Debug, Clone, Copy, PartialEq)]
enum When {
    BeforeThePress,
    AsTheFirstMerges,
    BeforeTheSync,
}

/// Whatever the plan lands, and whatever branch gets a commit after it, trunk here too: that commit is on origin
/// at no time, through the run and the sync after it, and it is still where it was made. `unknown`: the pull
/// requests are open, and nothing here had them in a stack yet.
fn what_the_plan_did_not_show_stays_here(lands: &str) {
    let all = [("main", false), ("b0", false), ("b1", false), ("c", false), ("c", true)];
    let all = all.into_iter().flat_map(|(on, unknown)| {
        [When::BeforeThePress, When::AsTheFirstMerges, When::BeforeTheSync].map(|when| (on, when, unknown))
    });
    let mut wrong = Vec::new();
    for (on, when, unknown) in all {
        let case = format!("{lands} lands, a commit on {on} {when:?}, unknown {unknown}");
        let (t, work, git, forge) = clashing();
        let origin = t.path().join("origin.git");
        if unknown {
            let mut store = Store::load(&git).unwrap();
            store.branches.clear();
            store.save(&git, "nothing is in a stack").unwrap();
        }
        let (infos, p) = plans(&git, &forge, lands);
        assert!(!p.is_empty(), "{case}: {:?}", p.stop);
        let after = after_plan(&git, &forge, &infos, &p).unwrap();
        let at = work.clone();
        let commits = move || {
            let was = git_at(&at, &["symbolic-ref", "--short", "HEAD"]);
            sh(&at, &["checkout", "-q", on]);
            commit(&at, "secret.txt", "not for the host\n", "a commit nobody saw");
            sh(&at, &["checkout", "-q", &was]);
        };
        let mut later = None;
        match when {
            When::BeforeThePress => commits(),
            When::AsTheFirstMerges => forge.before_next("merge", 1, commits),
            When::BeforeTheSync => later = Some(commits),
        }
        let report = run_as(&git, &forge, &p, false).unwrap();
        if let Some(commits) = later.filter(|_| git.branch_exists(on)) {
            commits();
        }
        let synced = sync_after(&git, &forge, &report, &after.agreed).unwrap();
        let blob = git_at(&work, &["rev-parse", "--verify", "-q", &format!("{on}:secret.txt")]);
        if blob.is_empty() && forge.calls("merge") > 0 {
            wrong.push(format!("{case}: it is lost here: {:?} {:?}", report.lines(), synced.lines()));
        }
        if !blob.is_empty() && git_at(&origin, &["cat-file", "-t", &blob]) == "blob" {
            wrong.push(format!("{case}: it went to origin: {:?} {:?}", report.lines(), synced.lines()));
        }
    }
    assert!(wrong.is_empty(), "{} of them:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn what_the_plan_did_not_show_never_leaves_this_checkout_as_the_bottom_one_lands() {
    what_the_plan_did_not_show_stays_here("b0");
}

#[test]
fn what_the_plan_did_not_show_never_leaves_this_checkout_as_two_land() {
    what_the_plan_did_not_show_stays_here("b1");
}

#[test]
fn what_the_plan_did_not_show_never_leaves_this_checkout_as_all_land() {
    what_the_plan_did_not_show_stays_here("c");
}

/// Somebody pushed to a branch as it merged, so the host kept it: the sync after says that it stays, with that commit.
#[test]
fn a_merged_branch_that_got_a_commit_since_stays_on_origin_and_is_named() {
    let (t, work, git, forge) = clashing();
    let origin = t.path().join("origin.git");
    let (infos, p) = plans(&git, &forge, "b0");
    let after = after_plan(&git, &forge, &infos, &p).unwrap();
    let report = run_as(&git, &forge, &p, false).unwrap();
    sh(&origin, &["update-ref", "refs/heads/b0", &sh(&work, &["rev-parse", "b0"])]);
    let made = mates_commit(&origin, "b0", "a teammate's commit", &CARLA);
    let synced = sync_after(&git, &forge, &report, &after.agreed).unwrap();
    let says = format!("b0 stays on origin: it got commits after #1 merged, and is at {}", &made[..12]);
    let says = format!("{says}. Delete it there if nobody needs them");
    assert!(synced.lines().contains(&says), "{:?}", synced.lines());
    assert_eq!(git_at(&origin, &["rev-parse", "b0"]), made);
}

/// The restack of the run is refused by git as it is made. The sync after goes by where the branches are, and brings
/// them along, as nobody made a commit.
#[test]
fn a_restack_that_was_never_made_is_no_other_commit() {
    let (_t, work, git, forge) = clashing();
    let (infos, p) = plans(&git, &forge, "b1");
    let after = after_plan(&git, &forge, &infos, &p).unwrap();
    let was = git_at(&work, &["rev-parse", "b1"]);
    let lock = work.join(".git/refs/heads/b1.lock");
    let at = lock.clone();
    forge.before_next("merge", 1, move || std::fs::write(at, "").unwrap());
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(report.stopped.is_some() && forge.merges().len() == 1, "{:?}", report.lines());
    assert_eq!(git_at(&work, &["rev-parse", "b1"]), was);
    std::fs::remove_file(lock).unwrap();
    let synced = sync_after(&git, &forge, &report, &after.agreed).unwrap();
    assert!(synced.stopped.is_none(), "{:?}", synced.lines());
    assert_ne!(git_at(&work, &["rev-parse", "b1"]), was, "{:?}", synced.lines());
}

/// The base may be on origin alone. What sat on the one that merged follows it there.
#[test]
fn what_sits_on_a_merge_into_a_base_that_is_on_origin_alone_is_restacked() {
    own_home_that_waits_for_no_build();
    let (t, work, git) = repo();
    sh(&work, &["push", "-q", "origin", "main:refs/heads/release"]);
    sh(&work, &["fetch", "-q", "origin"]);
    for (b, on) in [("a", "release"), ("b", "a")] {
        sh(&work, &["checkout", "-q", "-b", b]);
        commit(&work, "same.txt", &format!("{b}\n"), b);
        track(&git, b, on).unwrap();
    }
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.moves_refs(&t.path().join("origin.git"));
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    let infos = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
    let open = forge.list_open_prs().unwrap();
    let on = (&*git, &forge as &dyn Forge, There::Goes);
    let after = after_merge(on, &open, &infos, &["a"], MergeStrategy::Squash, &[]).unwrap();
    assert!(after.effects.iter().any(|e| e.restacks() == Some("b")), "{after:?}");
    let head = Some(git_at(&work, &["rev-parse", "a"]));
    forge.merge(forge.pr("a").id, &MergeRequest { head, ..Default::default() }).unwrap();
    for agreed in [&after.agreed, &Agreed::standing(&git, &forge, None).unwrap()] {
        let synced = sync_after_merge(&git, &forge, agreed, true).unwrap();
        assert!(synced.stopped.is_none(), "{:?}", synced.lines());
    }
    let onto = git_at(&t.path().join("origin.git"), &["rev-parse", "release"]);
    assert_eq!(git_at(&work, &["rev-parse", "b^"]), onto);
}

/// A merge whose follow-up could not be read has nothing to go by: the sync leaves all as it is, and says that.
#[test]
fn a_merge_with_nothing_to_go_by_leaves_the_checkout_and_says_so() {
    let (_t, work, git, forge) = clashing();
    forge.merge(forge.pr("b0").id, &MergeRequest::default()).unwrap();
    let was = git_at(&work, &["for-each-ref", "refs/heads/b0", "refs/heads/b1", "refs/heads/c"]);
    let synced = sync_after_merge(&git, &forge, &Agreed::default(), true).unwrap();
    assert_eq!(git_at(&work, &["for-each-ref", "refs/heads/b0", "refs/heads/b1", "refs/heads/c"]), was);
    let says = synced.left.iter().any(|l| l.says == "b0 merged earlier and is still here");
    assert!(says, "{:?}", synced.lines());
}

/// A branch on top that was never pushed moves with what it sits on, and the plan says it stays here.
#[test]
fn a_branch_that_was_never_pushed_stays_here() {
    let (t, work, git, forge) = clashing();
    sh(&work, &["checkout", "-q", "-b", "own", "c"]);
    commit(&work, "own.txt", "own\n", "own");
    track(&git, "own", "c").unwrap();
    let (_, p) = plans(&git, &forge, "c");
    let said = p.before_said(&p.steps[1]).unwrap();
    assert_eq!(said, "Before #2 merges: restack own here, and restack and push #2 and #3");
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(!report.is_partial(), "{:?}", report.lines());
    let there = sh(&t.path().join("origin.git"), &["for-each-ref", "--format=%(refname)", "refs/heads/own"]);
    assert_eq!(there, "", "{:?}", report.lines());
}

/// A teammate's pull request over one that has to be restacked: only they can push it, so the plan ends
/// under it rather than waiting for a commit the host never gets.
#[test]
fn a_teammates_branch_over_a_restacked_one_waits() {
    let (_t, _work, git, forge) = clashing();
    forge.set_author("c", "Mate");
    let (_, p) = plans(&git, &forge, "c");
    assert_eq!(p.steps.iter().map(|s| &*s.branch).collect::<Vec<_>>(), ["b0", "b1"]);
    assert_eq!(p.stop.as_ref().map(|s| &*s.branch), Some("c"));
}

/// A base this clone has not read is the run's to fetch, and no reason to show no plan.
#[test]
fn a_base_that_was_never_fetched_still_has_a_plan() {
    let (_t, work, git, forge) = clashing();
    let infos = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
    sh(&work, &["update-ref", "-d", "refs/remotes/origin/main"]);
    sh(&work, &["branch", "-D", "main"]);
    let p = plan_as(&git, &forge, &infos, "b0", Commits::One).unwrap();
    assert_eq!(p.steps.len(), 1, "{:?}", p.stop);
}

/// The law's trunk check catches a run that landed the wrong head: the bottom pull request
/// merged with its own child's tip lands both, and trunk no longer matches the bottom branch.
#[test]
fn the_check_sees_a_lost_tree() {
    own_home_that_waits_for_no_build();
    let (t, work, git) = repo();
    let origin = t.path().join("origin.git");
    sh(&work, &["checkout", "-q", "-b", "b0"]);
    commit(&work, "b0.txt", "b0\n", "b0: one");
    track(&git, "b0", "main").unwrap();
    sh(&work, &["checkout", "-q", "-b", "b1"]);
    commit(&work, "b1.txt", "b1\n", "b1: one");
    track(&git, "b1", "b0").unwrap();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.set_strategies(&[MergeStrategy::Squash]);
    forge.moves_refs(&origin);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    let b0 = git_at(&work, &["rev-parse", "b0"]);
    let b1 = git_at(&work, &["rev-parse", "b1"]);
    // The host has b0 at its child's tip, the way a run that pushed the wrong commit would leave it.
    sh(&work, &["push", "-q", "-f", "origin", &format!("{b1}:refs/heads/b0")]);
    let wrong = MergeRequest {
        strategy: MergeStrategy::Squash,
        message: None,
        close_source_branch: false,
        head: Some(b1.clone()),
        ..Default::default()
    };
    forge.merge(forge.pr("b0").id, &wrong).unwrap();
    assert_ne!(git_at(&origin, &["diff", "--name-only", &b0, "main"]), "", "the law's check sees it");
}

/// What happens while a stack merges.
#[derive(Debug, Clone, Copy)]
enum Event {
    MyCommit(usize),
    TheirPush(usize),
    /// Somebody takes the branch's last commit off it on origin.
    TakenOff(usize),
    BuildFails(usize),
    /// Its pull request is declined, so that nothing it waits for comes.
    Declined(usize),
    IStopIt,
    /// The host does not answer the call it came with.
    HostAway,
}

/// Each call a run makes to the host before it can stop, and how many of them.
const CALLS: [(&str, usize); 7] = [
    ("merge", 3),
    ("get_pr", 9),
    ("group_of", 3),
    ("update_pr_destination", 3),
    ("builds", 6),
    ("commit_builds", 6),
    ("list_open_prs", 4),
];

fn no_pull_request_goes_to_what_merged(
    clash: Option<usize>,
    (squash, behind, built): (bool, bool, bool),
    top: usize,
    (event, (call, nth)): (Event, (&'static str, usize)),
) -> Result<(), TestCaseError> {
    own_home_that_waits_for_no_build();
    let (t, work, git) = repo();
    let origin = t.path().join("origin.git");
    let names = ["b0", "b1", "b2"];
    for (j, b) in names.iter().enumerate() {
        sh(&work, &["checkout", "-q", "-b", b]);
        commit(&work, &format!("{b}.txt"), "x\n", &format!("{b}: first"));
        let file = if clash.is_some_and(|at| at == j || at == j + 1) {
            "same.txt".into()
        } else {
            format!("{b}-more.txt")
        };
        commit(&work, &file, &format!("{b}\n"), &format!("{b}: second"));
        track(&git, b, if j == 0 { "main" } else { names[j - 1] }).unwrap();
    }
    let forge = std::sync::Arc::new(FakeForge::new(ProviderKind::Bitbucket));
    forge.set_strategies(&[if squash { MergeStrategy::Squash } else { MergeStrategy::FastForward }]);
    forge.moves_refs(&origin);
    if built {
        forge.ci_per_commit(1);
    }
    submit_all(&git, &*forge, &asks_nobody(&git)).unwrap();
    if built {
        for b in names {
            let id = forge.pr(b).id;
            forge.builds(id).unwrap();
            forge.builds(id).unwrap();
        }
        forge.require("builds");
    }
    if behind && squash {
        puts_on(&origin, "main", "landed.txt");
        sh(&work, &["fetch", "-q", "origin"]);
    }
    let infos = branch_states(&git, &*forge, &Store::load(&git).unwrap(), &[]).unwrap();
    let way = if squash { Commits::One } else { Commits::Every };
    let p = plan_as(&git, &*forge, &infos, names[top], way).unwrap();
    prop_assert_eq!(p.steps.len(), top + 1, "{:?}", p.stop);
    let after = after_plan(&git, &*forge, &infos, &p).unwrap();
    let progress = Progress::planned(p.titles());
    let shown = progress.attach();
    {
        let (host, at, there, progress) = (forge.clone(), work.clone(), origin.clone(), progress.clone());
        let here = move || {
            let on_origin = |b: usize| git_at(&there, &["rev-parse", "--verify", "-q", names[b]]);
            match event {
                Event::MyCommit(b) if !git_at(&at, &["rev-parse", "--verify", "-q", names[b]]).is_empty() => {
                    git_at(&at, &["checkout", "-q", names[b]]);
                    std::fs::write(at.join("mine.txt"), "mine\n").unwrap();
                    git_at(&at, &["add", "mine.txt"]);
                    git_at(&at, &["commit", "-q", "-m", "mine"]);
                }
                Event::TheirPush(b) if !on_origin(b).is_empty() => {
                    mates_commit(&there, names[b], "theirs", &[]);
                }
                Event::TakenOff(b) if !on_origin(b).is_empty() => {
                    takes_off(&there, names[b]);
                }
                Event::BuildFails(b) => {
                    let failed =
                        murdock_core::forge::Build::new("check", murdock_core::forge::BuildState::Failed);
                    host.set_builds(host.pr(names[b]).id, vec![failed]);
                }
                Event::Declined(b) if host.pr(names[b]).state == PrState::Open => {
                    host.set_state(names[b], PrState::Declined);
                }
                Event::IStopIt => progress.ask_stop(),
                Event::MyCommit(_) | Event::TheirPush(_) | Event::TakenOff(_) => {}
                Event::Declined(_) | Event::HostAway => {}
            }
        };
        match event {
            Event::HostAway => forge.fail_next(call, nth, "503 Service Unavailable"),
            _ => forge.before_next(call, nth, here),
        }
    }
    let ran = run_as(&git, &*forge, &p, false);
    forge.forget_failures();
    drop(shown);
    let Ok(ran) = ran else {
        prop_assert!(forge.merges().is_empty(), "it merged and then only failed");
        return Ok(());
    };
    prop_assume!(ran.asked().is_none());
    let synced = sync_after(&git, &*forge, &ran, &after.agreed).unwrap();
    for pr in forge.list_open_prs().unwrap() {
        let to = &pr.destination_branch;
        let there = !git_at(&origin, &["rev-parse", "--verify", "-q", to]).is_empty();
        let merged = names.contains(&to.as_str()) && forge.pr(to).state == PrState::Merged;
        prop_assert!(there && !merged, "#{} goes to {}\n{:?}\n{:?}", pr.id, to, ran.lines(), synced.lines());
    }
    Ok(())
}

macro_rules! after_a_stop {
    ($($name:ident: $event:expr;)*) => { proptest! {
        #![proptest_config(proptest::test_runner::Config { cases: 24, ..oracle::config() })]
        $(#[test]
        fn $name(
            clash in prop::option::weighted(0.8, 1usize..3),
            squash in prop::bool::weighted(0.8),
            behind in any::<bool>(), built in any::<bool>(),
            top in 1usize..3,
            event in $event,
            at in prop::sample::select(CALLS.iter().flat_map(|(c, n)| (1..=*n).map(move |i| (*c, i))).collect::<Vec<_>>()),
        ) {
            no_pull_request_goes_to_what_merged(clash.filter(|_| squash), (squash, behind, built), top, (event, at))?;
        })*
    } };
}

after_a_stop! {
    no_pull_request_is_left_after_a_commit_of_mine: (0usize..3).prop_map(Event::MyCommit);
    no_pull_request_is_left_after_a_teammates_push:
        prop_oneof![2 => (0usize..3).prop_map(Event::TheirPush), 1 => (0usize..3).prop_map(Event::TakenOff)];
    no_pull_request_is_left_after_a_failed_build: (0usize..3).prop_map(Event::BuildFails);
    no_pull_request_is_left_after_a_decline: (0usize..3).prop_map(Event::Declined);
    no_pull_request_is_left_after_i_stop_it: Just(Event::IStopIt);
    no_pull_request_is_left_with_the_host_away: Just(Event::HostAway);
}

/// How many stand in a line, which edits the line of the one under it, which is asked to merge, who is about, and whether
/// the branches are kept.
type Around = (usize, Option<usize>, prop::sample::Index, world::Cast, bool);

fn around() -> BoxedStrategy<Around> {
    let clash = prop::option::weighted(0.7, 1..3usize);
    (2..=3usize, clash, any::<prop::sample::Index>(), world::cast(), any::<bool>()).boxed()
}

fn with_others((n, clash, top, others, keep): Around) -> world::campaign::Judged {
    own_home_that_waits_for_no_build();
    let w = world::World::new(ProviderKind::Bitbucket);
    w.forge.set_strategies(&[MergeStrategy::Squash]);
    let names = w.line(&["b0", "b1", "b2"][..n], clash.as_slice());
    world::press::merged(&w, &names, &names[top.index(n)], (Commits::One, keep), &others)
}

/// `just others`.
#[test]
fn others_around_a_squash() {
    world::campaign::campaign(around, with_others);
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 16, ..oracle::config() })]

    /// The same with one commit for each pull request, where some are restacked on the way.
    #[test]
    fn a_squash_with_others_about_loses_nothing_and_says_what_stays(c in around()) {
        world::campaign::holds(with_others(c))?;
    }
}
