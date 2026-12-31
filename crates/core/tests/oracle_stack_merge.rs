//! Law: a stack merge lands the stack bottom-up up to the first pull request that cannot land,
//! and nothing past it (`stack::merge::{plan, run}`).
//!
//! Source: `docs/stack-merge.md` — N fast-forward merges bottom-up with nothing in between; the
//! plan names the pull requests in order, what each lands and the branch the run stops at with
//! the reason; `docs/stacking-model.md` decision 20.
//! Domain: one to four stacked pull requests, each one fine, a draft, retargeted away from the
//! branch under it, or moved here past what the host has; trunk moved under them or not (the
//! host's rebase fallback); a host that allows rebase or not, or one that links the stack and
//! merges it in one request, as GitHub documents it; cut from trunk or from a release
//! branch nobody tracks; any one of them asked to merge. Held apart: a release branch that
//! moved under its stack, which decision 17 reads as a base or a link from the host's history.
//! And each branch on a second row that says it merged, as an older pull request of it leaves.
//! Reference: the first branch, bottom up, whose condition is not "fine" — read off the
//! conditions the case was built with; the bottom, when trunk moved and the host cannot rebase,
//! or merges two or more in one request.
//! Production path: `plan` and `run`, behind `murdock merge` and the Merge card.
//! Prove it rejects: `the_reference_stops_at_the_first_blocked_branch`.
//!
//! Law: while a stack merges, what reads as merged is what the host has merged, one is being merged
//! only while the host is asked, and everything else reads as open, also after a stop
//! (`stack::merge::Plan::stages`).
//!
//! Source: `docs/stack-merge.md` "While it runs"; `docs/optimistic.md` rule 3.
//! Domain: one to four stacked pull requests, each merge held at the host and looked at; the host
//! refusing one of them or none; the reader asking the run to stop during one of them or not.
//! Reference: the state the host holds for each pull request.
//! Production path: `run` with a `Progress` attached, as the app runs it, and `Plan::stages`.
//!
//! Law: a stack merge lands only pull requests the plan named, each on the branch the plan named,
//! and stops at one somebody pointed elsewhere after the plan was made; a host that keeps stacks is
//! never told of one that crosses a base, or of a pull request whose branch is not tracked here;
//! the stack a page shows crosses no base either (`stack::merge::run_as`, `forge::rules`,
//! `stack::links`, `stack::offers::stack_line`).
//!
//! Source: `docs/stack-merge.md` "What stops it"; `docs/hosts.md`, GitHub's stacks.
//! Domain: one to four stacked pull requests on Bitbucket, GitLab or a host that links a stack and
//! merges it in one request; a base anywhere in the line, known when they were pushed or marked
//! after; any of them above the base asked to merge, by rebase, squash or a merge commit; a teammate
//! who points one of the plan's pull requests at another branch or at the base, before the run or
//! before any of its reads, or who links the host's stack again from the base's own pull request up;
//! a teammate's pull request onto the top before a second push, or none.
//! Held apart: a change between the last read and the write it guards, which no host can refuse.
//! Reference: `lands`, read off the case: what the teammate did, to which, on which kind of host.
//! Production path: `submit_all`, `plan` and `run`.
//! Prove it rejects: `the_reference_lands_nothing_past_a_change`.
//!
//! Law: what a stack merge's report calls merged is merged on the host, at the commit the plan read,
//! on the plan's base; the pull request it stops at it calls "not known yet" exactly when the host
//! has the request and does not show it merged, and after that it writes nothing, to the host, to
//! origin's branches or to the branches here; nor does a second press, with a new plan, while the
//! host still shows it open: it says the same (`forge::rules::settle`, `stack::merge::run_as`).
//!
//! Source: `docs/stack-merge.md` "What the host answered"; `docs/hosts.md`, merges a host takes.
//! Domain: one to four stacked pull requests on Bitbucket, GitLab or a host that merges a linked
//! stack in one request, on Bitbucket also by squash with each build carried up the stack; one of
//! the merge requests answered "merged", "not yet", not at all, or with a refusal; the merge made at once, a few calls later or never; and between the last read
//! before that request and the request, nothing, the pull request (or the linked stack) pointed at
//! another branch, or a teammate's commit on one of the branches still to land.
//! Reference: the host's own state when the run ends and once what it took has had time to land,
//! where a pull request landed read off origin's base, the branches as they were when the host was
//! asked, and `may_say`, read off whether the host took the request.
//! Production path: `submit_all`, `plan` and `run`, the host moving the refs of a real remote.
//! Prove it rejects: `the_reference_tells_a_taken_merge_from_a_refused_one`.
//!
//! Law: "Ask again" for a merge that is not known yet merges only what its plan named, once, what was
//! asked for at the commit it was asked at; it sends nothing where the host shows that merge made or
//! another commit; no branch that was asked for moves while its pull request is open, on origin or
//! here; and where the second request does not go through, the first is still waited for, also by a
//! plain press after it (`stack::merge::run_as`).
//!
//! Source: `docs/stack-merge.md` "What the host answered"; `docs/hosts.md`, second requests.
//! Domain: one to three stacked pull requests on the three kinds of host, on Bitbucket also by squash
//! with builds carried; any one of them asked for first; that request lost, still running, made
//! meanwhile, overtaken by a teammate's commit, or lost with the base moved (the plan made before or
//! after); the second request taken or refused.
//! Reference: the host's merges and the refs of origin and of this checkout, against the commits asked
//! for.
//! Production path: `submit_all`, `plan`, `run` and `run_as`, the host moving the refs of a real remote.
//!
//! Law: where one of the branches or pull requests a stack merge names moved after the plan was made and
//! before it runs, nothing runs: the host is told nothing and no branch moves, on origin or here. It says
//! which one, and who pushed where the commit tells; the sync that follows a run does nothing then; a plan made after that says it of nothing again
//! (`stack::merge::run_as`).
//!
//! Source: `docs/ui-flow.md`, Merge: "If one of them moved before the press, here or on origin, nothing
//! runs and the new plan is shown."
//! Domain: one to four stacked pull requests on the three kinds of host, any of them asked to merge, by
//! rebase, squash or a merge commit, on Bitbucket also by squash where every one above is restacked; one
//! change to any branch of the line, also above what is asked for: a teammate's push, shown by the host's
//! list or not yet, a push that takes a commit off, a branch deleted there, a commit here, another destination, a draft, a decline.
//! Reference: read off the case: the branch is landed, or sits on one that is and its commits moved.
//! On a host that links the stack, one above that goes elsewhere stops it as well, by the stack the host shows.
//! Production path: `submit_all`, `plan` and `run`, the host moving the refs of a real remote.
//!
//! Law: a teammate's commit on a branch above what merges is on origin's branch after the merge and its sync, and
//! a plan that heard of it names no restack or push of that branch or of one on it (`stack::effect::after_merge`).
//!
//! Source: `docs/stacking-model.md` decision 22, "is pulled first"; `docs/stack-merge.md`.
//! Domain: two to four stacked pull requests on the three kinds of host, all but the top asked to merge, each way;
//! the commit on any one above, heard of before the plan or not until the sync.
//! Reference: origin's refs, and the branches at or above the teammate's.
//! Production path: `plan`, `run` and the sync after it.
//!
//! Law: a merge closes no pull request that is not merged. On GitHub the branch of one that merged is gone once the
//! sync after it is through, but for one that an open pull request the sync does not move still goes to, which stays,
//! and the plan said so (`forge::rules::delete_merged`, `stack::effect::after_merge`).
//!
//! Source: `docs/hosts.md`, GitHub, "A merged branch stays while an open pull request goes to it".
//! Domain: one to four stacked pull requests on the three kinds of host, any of them asked to merge, each way, the
//! bottom one also by itself, in a stack GitHub knows of or not; a teammate's pull request, from a fork or not, onto any of the branches, opened before
//! the plan or as the merge is asked for. Held apart: one opened between the last look and the delete.
//! Reference: the branches somebody else's goes to, read off the case.
//! Production path: `plan`, `run`, `one` and the sync after it, on a host that closes what goes to a deleted branch.
//! Prove it rejects: `a_delete_under_an_open_pull_request_closes_it`.
//!
//! And: a merge of one to four, on each host and by each way it merges, with the cast of `world/` about, passes both of its judges, and so does the
//! clean-up after it (`docs/oracle.md`, "Other people and clutter").

mod oracle;
mod support;
mod world;

use std::path::Path;
use std::sync::{Arc, Mutex};

use murdock_core::config::Commits;
use murdock_core::flow::Next;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::rules::Merge;
use murdock_core::forge::{Forge, HostStack, MergeRequest, MergeStrategy, PrState, ProviderKind};
use murdock_core::git::journal::Recording;
use murdock_core::progress::Progress;
use murdock_core::stack::effect::{After, after_plan};
use murdock_core::stack::merge::{Plan, STOPPED, Stage, Why, one, plan, plan_as, run_as, sync_after};
use murdock_core::stack::{BranchInfo, BranchState, Store, branch_states, offers, sync_after_merge, track};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Cond {
    Fine,
    Draft,
    Retargeted,
    MovedHere,
}

/// Where the run stops: the first branch from `low` up to `target` that is not fine.
fn first_blocked(conds: &[Cond], low: usize, target: usize) -> Option<usize> {
    (low..=target).find(|&j| !matches!(conds[j], Cond::Fine | Cond::Retargeted))
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn a_stack_merge_lands_bottom_up_to_the_first_that_cannot(
        (conds, target) in prop::collection::vec(
            prop_oneof![4 => Just(Cond::Fine), 1 => Just(Cond::Draft), 1 => Just(Cond::Retargeted), 1 => Just(Cond::MovedHere)],
            1..=4,
        ).prop_flat_map(|c| { let n = c.len(); (Just(c), 0..n) }),
        trunk_moved in any::<bool>(),
        host_rebases in any::<bool>(),
        on_release in any::<bool>(),
        bottom_merged in prop::bool::weighted(0.2),
        links in prop::bool::weighted(0.4),
    ) {
        let mut conds = conds;
        conds[0] = if conds[0] == Cond::Retargeted { Cond::Fine } else { conds[0] }; // the bottom already goes to trunk
        // A release branch that moved under its stack is decision 17's question (is it a base or
        // a link?), settled by the host's history or the user's `bases`, which the fake host has
        // neither of: out of this law's domain.
        let trunk_moved = trunk_moved && !on_release;
        if bottom_merged && conds.len() > 1 && conds[1] == Cond::Retargeted {
            // A next one already onto the bottom's destination is the host's sync having run
            // after the merge: an ordinary stack again, not this case.
            conds[1] = Cond::Fine;
        }
        let (_t, work, git) = repo();
        // A stack cut from a release branch nobody tracks lands there, not on trunk.
        let bottom = if on_release { "release" } else { "main" };
        if on_release {
            sh(&work, &["checkout", "-q", "-b", "release"]);
            commit(&work, "release.txt", "1.2\n", "release: 1.2");
            sh(&work, &["push", "-q", "-u", "origin", "release"]);
        }
        let names = line(&work, &git, conds.len(), bottom);
        let forge = FakeForge::new(if links { ProviderKind::GitHub } else { ProviderKind::Bitbucket });
        if links {
            forge.links_stacks();
            forge.set_strategies(&[if host_rebases { MergeStrategy::Rebase } else { MergeStrategy::MergeCommit }]);
        } else if host_rebases {
            forge.set_strategies(&[MergeStrategy::FastForward, MergeStrategy::Rebase, MergeStrategy::Squash]);
        }
        submit_all(&git, &forge, &asks_as_planned(&git, &forge)).unwrap();
        for (j, c) in conds.iter().enumerate() {
            match c {
                Cond::Fine => {}
                Cond::Draft => forge.set_draft(&names[j], true),
                Cond::Retargeted => {
                    let id = forge.pr(&names[j]).id;
                    forge.update_pr_destination(id, bottom).unwrap();
                }
                Cond::MovedHere => {
                    sh(&work, &["checkout", "-q", &names[j]]);
                    commit(&work, &format!("b{j}.txt"), &format!("b{j}\nmore\n"), &format!("b{j}: more"));
                }
            }
        }
        if bottom_merged {
            // The host merged the bottom; the sync that retargets the next one has not run.
            forge.set_state(&names[0], PrState::Merged);
        }
        sh(&work, &["checkout", "-q", bottom]);
        if trunk_moved {
            // Somebody landed under the stack: the host rebases each one onto it.
            commit(&work, "trunk.txt", "moved\n", "moved under the stack");
            sh(&work, &["push", "-q", "origin", bottom]);
        }

        let infos = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
        let p = plan(&git, &forge, &infos, &names[target]).unwrap();
        // A name can stand on two rows, as where an older pull request of it merged: the open one speaks.
        let older = |i: &BranchInfo| BranchInfo { state: BranchState::Merged, ..i.clone() };
        let twice: Vec<BranchInfo> = infos.iter().flat_map(|i| [older(i), i.clone()]).collect();
        prop_assert_eq!(&plan(&git, &forge, &twice, &names[target]).unwrap(), &p);
        // One that somebody pointed at the bottom's place starts the stack there is on the host.
        let low = (0..=target).rev().find(|&j| conds[j] == Cond::Retargeted).unwrap_or(0);
        // Trunk moved under the stack and the host cannot rebase: nothing fast-forwards, and the
        // bottom is the stop, naming the setting that would let it land.
        if bottom_merged && low == 0 {
            // Not a step and not a stop: the stack is shorter than the store thinks. The next
            // one still points at it, and the plan says so rather than guess.
            prop_assert!(p.steps.is_empty(), "{:?}", p.steps);
            prop_assert_eq!(p.stop.as_ref().map(|s| s.branch.clone()), (target > 0).then(|| names[1].clone()));
            prop_assert_eq!(p.trunk.as_str(), bottom, "a merged bottom lands the rest on {}", bottom);
            return Ok(());
        }
        // One request lands a linked stack on whatever trunk is by then: two or more wait for a
        // restack, whatever the method, and one alone goes on as any pull request does.
        let waits = if links { target > low } else { !host_rebases };
        let stop = if trunk_moved && waits { Some(low) } else { first_blocked(&conds, low, target) };
        let lands = stop.unwrap_or(target + 1);

        let steps: Vec<&str> = p.steps.iter().map(|s| s.branch.as_str()).collect();
        let want: Vec<&str> = names[low..lands].iter().map(String::as_str).collect();
        prop_assert_eq!(&steps, &want, "conds {:?}, target b{}", conds, target);
        for (i, s) in p.steps.iter().enumerate() {
            let below = if i == 0 { bottom } else { names[low + i - 1].as_str() };
            prop_assert_eq!(s.onto.as_str(), below);
        }
        prop_assert_eq!(p.stop.as_ref().map(|s| s.branch.clone()), stop.map(|j| names[j].clone()));
        // Whatever its branch waits for besides, a draft is no step, and says that it is a draft.
        let draft_stops = stop.is_some_and(|j| conds[j] == Cond::Draft);
        let says_draft = p.stop.as_ref().is_some_and(|s| s.why == Why::NotOpen("still a draft"));
        prop_assert!(!draft_stops || says_draft, "{:?}", p.stop);
        let waiting: Vec<&str> = p.waiting.iter().map(|w| w.branch.as_str()).collect();
        let above: Vec<&str> = match stop { Some(j) => names[j + 1..=target].iter().map(String::as_str).collect(), None => vec![] };
        prop_assert_eq!(waiting, above);
        prop_assert_eq!(p.chain_len(), target + 1 - low);
        prop_assert_eq!(p.trunk.as_str(), bottom, "where the stack lands");
        prop_assert_eq!(p.one_request, links);

        run_as(&git, &forge, &p, false).unwrap();
        for (j, b) in names.iter().enumerate() {
            let merged = forge.pr(b).state == PrState::Merged;
            let was = bottom_merged && j == 0;
            prop_assert_eq!(merged, was || (low..lands).contains(&j), "{} merged: {}", b, merged);
        }
        let ids: Vec<u64> = forge.merges().into_iter().map(|(id, _)| id).collect();
        let bottom_up: Vec<u64> = names[low..lands].iter().map(|b| forge.pr(b).id).collect();
        prop_assert_eq!(ids, bottom_up, "merged out of order");
    }
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 24, ..oracle::config() })]

    #[test]
    fn a_running_stack_merge_shows_as_merged_what_the_host_merged(
        (n, refused, stopped) in (1usize..=4).prop_flat_map(|n| (
            Just(n),
            prop::option::of(0..n),
            prop::option::of(0..n),
        )),
    ) {
        let (_t, work, git) = repo();
        let names = line(&work, &git, n, "main");
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
        let infos = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
        let p = plan(&git, &forge, &infos, &names[n - 1]).unwrap();
        prop_assert_eq!(p.steps.len(), n);
        let held = |j: usize| forge.pr(&names[j]).state == PrState::Merged;

        let progress = Progress::planned(p.titles());
        let stages = || p.stages(&progress.snapshot().1, None);
        prop_assert!(stages().iter().all(|s| *s != Stage::Merged), "before it starts");
        // One the reader stopped is the last to be asked for, so a refusal above it never comes.
        let refused = refused.filter(|r| stopped.is_none_or(|s| *r <= s));
        let asks = refused.or(stopped.map(|s| s + 1)).unwrap_or(n).min(n);
        if let Some(r) = refused {
            forge.refuse_next("merge", r + 1, "409 not now");
        }
        let report = std::thread::scope(|scope| {
            let mut hold = (asks > 0).then(|| forge.hold_next("merge"));
            let going = murdock_core::work::spawn_scoped(scope, "oracle_stack_merge", || {
                let _on = progress.attach();
                run_as(&git, &forge, &p, false)
            });
            for asked in 0..asks {
                hold.as_ref().unwrap().came();
                let want: Vec<Stage> = (0..n).map(|j| match j {
                    _ if held(j) => Stage::Merged,
                    _ if j == asked => Stage::Merging,
                    _ if j == asked + 1 => Stage::Next,
                    _ => Stage::Open,
                }).collect();
                assert_eq!(stages(), want, "the host is asked about b{asked}");
                if stopped == Some(asked) {
                    progress.ask_stop();
                }
                hold = (asked + 1 < asks).then(|| forge.hold_next("merge"));
            }
            going.join().unwrap()
        }).unwrap();
        progress.finish(None);
        for (j, stage) in p.stages(&progress.snapshot().1, Some(&report)).into_iter().enumerate() {
            prop_assert_eq!(stage, if held(j) { Stage::Merged } else { Stage::Open });
            prop_assert_eq!(held(j), j < asks);
        }
        let why = report.stopped.map(|s| s.reason);
        prop_assert_eq!(why.is_some(), asks < n);
        if refused.is_none() {
            prop_assert!(why.is_none_or(|w| w == STOPPED));
        }
    }
}

/// Law: a draft that is out of date is no step of a merge, alone or under others, also where the host lands an outdated
/// one as it is, and with commits not pushed. Marked ready, the same one is a step wherever the host does that.
/// Domain: every way the host merges, linked stacks or not, one or two pull requests, pushed or not.
#[test]
fn a_draft_out_of_date_is_never_a_step() {
    use MergeStrategy::{FastForward, MergeCommit, Rebase, Squash};
    let ways: [&[MergeStrategy]; 4] = [&[FastForward], &[FastForward, Rebase], &[Squash], &[MergeCommit]];
    let mut lands_ready = 0;
    for ahead in [false, true] {
        let (_t, work, git) = repo();
        let names = line(&work, &git, 2, "main");
        for links in [false, true] {
            let forge = FakeForge::new(if links { ProviderKind::GitHub } else { ProviderKind::Bitbucket });
            if links {
                forge.links_stacks();
            }
            sh(&work, &["checkout", "-q", &names[1]]);
            submit_all(&git, &forge, &asks_as_planned(&git, &forge)).unwrap();
            if ahead {
                sh(&work, &["checkout", "-q", &names[0]]);
                commit(&work, "b0.txt", &format!("b0\nmore {links}\n"), "b0: more");
            }
            sh(&work, &["checkout", "-q", "main"]);
            commit(&work, "trunk.txt", &format!("moved {links}\n"), "moved under the stack");
            sh(&work, &["push", "-q", "origin", "main"]);
            for (way, target, draft) in
                ways.iter().flat_map(|w| [(w, 0, true), (w, 1, true), (w, 0, false), (w, 1, false)])
            {
                forge.set_strategies(way);
                forge.set_draft(&names[0], draft);
                let infos = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
                let bottom = infos.iter().find(|i| i.branch == names[0]).unwrap();
                let says = format!("{way:?}, linked {links}, ahead {ahead}, b{target}: {:?}", bottom.state);
                let late = matches!(&bottom.state, BranchState::Outdated { draft: d, .. } if *d == draft);
                assert!(late, "{says}");
                for commits in [Commits::One, Commits::Every] {
                    let p = plan_as(&git, &forge, &infos, &names[target], commits).unwrap();
                    lands_ready += usize::from(!draft && !p.steps.is_empty());
                    if draft {
                        assert!(p.steps.is_empty(), "{says}: {:?}", p.steps);
                        let why = p.stop.map(|s| s.why);
                        let is = [Why::NotOpen("still a draft"), Why::NoFastForward];
                        assert!(why.as_ref().is_some_and(|w| is.contains(w)), "{says}: {why:?}");
                    }
                }
            }
        }
    }
    assert!(lands_ready > 0, "no host here lands an outdated one as it is");
}

#[test]
fn the_reference_stops_at_the_first_blocked_branch() {
    let c = [Cond::Fine, Cond::Draft, Cond::MovedHere];
    assert_eq!(first_blocked(&c, 0, 2), Some(1));
    assert_eq!(first_blocked(&c, 0, 0), None);
    assert_ne!(first_blocked(&c, 0, 2), Some(2));
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Host {
    Bitbucket,
    GitLab,
    /// Links a stack and merges it in one request, the top taking every open one under it.
    Linking,
}

impl Host {
    fn kind(self) -> ProviderKind {
        match self {
            Host::Bitbucket => ProviderKind::Bitbucket,
            Host::GitLab => ProviderKind::GitLab,
            Host::Linking => ProviderKind::GitHub,
        }
    }
}

fn way() -> impl Strategy<Value = MergeStrategy> {
    prop_oneof![Just(MergeStrategy::Rebase), Just(MergeStrategy::Squash), Just(MergeStrategy::MergeCommit)]
}

/// `b0` on `bottom` and each next one on the one before, with a file of its own each.
fn line(work: &Path, git: &Recording, n: usize, bottom: &str) -> Vec<String> {
    let names: Vec<String> = (0..n).map(|j| format!("b{j}")).collect();
    for j in 0..n {
        sh(work, &["checkout", "-q", "-b", &names[j]]);
        commit(work, &format!("b{j}.txt"), &format!("b{j}\n"), &format!("b{j}: own"));
        track(git, &names[j], if j == 0 { bottom } else { &names[j - 1] }).unwrap();
    }
    names
}

/// What a teammate does after the plan was made.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Meanwhile {
    Nothing,
    /// Points the plan's `nth` pull request at the plan's base, or at another branch.
    Points {
        nth: usize,
        at_base: bool,
    },
    /// Links the host's stack again, from the base's own pull request up.
    Relinks,
}

/// How many of the plan's pull requests land, bottom first. `before`: it was so before the run began.
fn lands(host: Host, steps: usize, meanwhile: Meanwhile, before: bool) -> usize {
    match meanwhile {
        Meanwhile::Nothing => steps,
        // The bottom points at the base already: nothing changed.
        Meanwhile::Points { nth: 0, at_base: true } => steps,
        _ if before => 0,
        // One request is all of them or none.
        _ if host == Host::Linking => 0,
        // A host points a pull request at the base by itself once the branch under it is gone.
        Meanwhile::Points { at_base: true, .. } => steps,
        Meanwhile::Points { nth, .. } => nth,
        Meanwhile::Relinks => steps,
    }
}

/// One case of the law below: a line of `n` branches, a base under `cut`, a merge of `target`, and
/// what somebody else does to the host meanwhile.
#[derive(Debug, Clone, Copy)]
struct Named {
    n: usize,
    cut: usize,
    target: usize,
    host: Host,
    way: MergeStrategy,
    late: bool,
    change: u8,
    nth: usize,
    at_base: bool,
    read: usize,
    above: bool,
    mate: bool,
}

/// Where the stack lands: on trunk, on a base further up the line, or either.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Onto {
    Trunk,
    ABase,
    Either,
}

fn named(hosts: impl Strategy<Value = Host>, onto: Onto) -> impl Strategy<Value = Named> {
    // Weighted towards a line of several above its base: only there is one pointed elsewhere
    // that the run would point back.
    let line = match onto {
        Onto::ABase => prop_oneof![2 => Just(2usize), 3 => Just(3usize), 3 => Just(4usize)].boxed(),
        _ => prop_oneof![1 => Just(1usize), 2 => Just(2usize), 3 => Just(3usize), 3 => Just(4usize)].boxed(),
    };
    (
        line.prop_flat_map(move |n| {
            let cut = match onto {
                Onto::Trunk => Just(0usize).boxed(),
                Onto::ABase => (1..n).boxed(),
                Onto::Either => prop_oneof![2 => Just(0usize), 1 => 0..n].boxed(),
            };
            (Just(n), cut)
        })
        .prop_flat_map(|(n, cut)| (Just(n), Just(cut), prop_oneof![2 => Just(n - 1), 1 => cut..n])),
        hosts,
        way(),
        prop::bool::weighted(0.2),
        prop_oneof![1 => Just(0u8), 3 => Just(1u8), 1 => Just(2u8)],
        (0usize..4, prop::bool::weighted(0.3), 0usize..5),
        prop::bool::weighted(0.8),
        prop::bool::weighted(0.3),
    )
        .prop_map(|((n, cut, target), host, way, late, change, (nth, at_base, read), above, mate)| {
            Named { n, cut, target, host, way, late, change, nth, at_base, read, above, mate }
        })
}

fn only_what_the_plan_named_lands(case: Named) -> Result<(), TestCaseError> {
    let Named { n, cut, target, host, way, late, change, nth, at_base, read, above, mate } = case;
    let (_t, work, git) = repo();
    let names = line(&work, &git, n, "main");
    let forge = std::sync::Arc::new(FakeForge::new(host.kind()));
    if host == Host::Linking {
        forge.links_stacks();
        forge.set_strategies(&[way]);
    }
    // The stack above `cut` lands on the branch under it: a base, with a pull request of its own.
    let base = if cut == 0 { "main".to_string() } else { names[cut - 1].clone() };
    let late = late && cut > 0;
    if cut > 0 && !late {
        forge.set_shared(&[&base]);
    }
    submit_all(&git, forge.as_ref(), &asks_as_planned(&git, forge.as_ref())).unwrap();
    if mate {
        // A teammate's pull request onto the top is theirs: the next push links none but mine.
        forge.open_as("mate", "theirs", &names[n - 1]);
        submit_all(&git, forge.as_ref(), &asks_as_planned(&git, forge.as_ref())).unwrap();
        prop_assert_eq!(forge.pr("theirs").stack, None);
    }
    let id = |j: usize| forge.pr(&names[j]).id;
    let group = |j: usize| forge.pr(&names[j]).stack.map(|s| s.number);
    if host == Host::Linking && cut > 0 {
        // Told while it was no base, the host holds one stack through it. Known as a base, never.
        prop_assert_eq!(group(cut - 1).is_some() && group(cut - 1) == group(cut), late);
    }
    let mut rows = branch_states(&git, forge.as_ref(), &Store::load(&git).unwrap(), &[]).unwrap();
    for row in &mut rows {
        row.base = row.branch == base;
    }
    let p = plan(&git, forge.as_ref(), &rows, &names[target]).unwrap();
    prop_assert_eq!(&p.trunk, &base);
    // The stack a page shows for any of them is cut at the base too, and holds what a plan names.
    for (j, name) in names.iter().enumerate() {
        let all: Vec<_> = rows.iter().collect();
        let line: Vec<&str> = offers::stack_line(&all, name).iter().map(|i| i.branch.as_str()).collect();
        let side = |b: &str| names.iter().position(|n| n == b).is_none_or(|at| at >= cut);
        prop_assert!(line.iter().all(|b| side(b) == (j >= cut)), "{} is shown with {:?}", name, line);
        let named = murdock_core::stack::merge::whole(&rows, name);
        prop_assert!(named.iter().all(|b| line.contains(&b.as_str())), "{:?} of {:?}", named, line);
    }
    let steps = target + 1 - cut;
    let crossed = host == Host::Linking && late;
    if crossed {
        // The plan says which pull request the host's stack also holds, and the way out.
        let why = p.stop.as_ref().map(|s| s.describe()).unwrap_or_default();
        prop_assert!(
            why.contains(&format!("#{}", id(cut - 1))) && why.contains("gh stack unstack"),
            "{}",
            why
        );
        prop_assert!(p.steps.is_empty());
    } else {
        prop_assert_eq!(p.steps.len(), steps, "{:?}", p.stop);
    }

    let nth = if above && steps > 1 { 1 + nth % (steps - 1) } else { 0 };
    let meanwhile = match change {
        _ if crossed => Meanwhile::Nothing,
        1 => Meanwhile::Points { nth, at_base },
        2 if host == Host::Linking && cut > 0 => Meanwhile::Relinks,
        _ => Meanwhile::Nothing,
    };
    let onto = if at_base { base.clone() } else { "release".to_string() };
    let does: Box<dyn FnOnce() + Send> = match meanwhile {
        Meanwhile::Nothing => Box::new(|| {}),
        Meanwhile::Points { nth, .. } => {
            let (host, pr, onto) = (forge.clone(), id(cut + nth), onto.clone());
            Box::new(move || drop(host.update_pr_destination(pr, &onto).unwrap()))
        }
        Meanwhile::Relinks => {
            let (host, line) = (forge.clone(), names[cut - 1..].to_vec());
            Box::new(move || {
                // The stack lands where its lowest member points.
                let base = host.pr(&line[0]).destination_branch;
                for (at, branch) in line.iter().enumerate() {
                    let (position, size, base) = (at as u32 + 1, line.len() as u32, base.clone());
                    host.set_stack(branch, HostStack { number: 99, position, size, base });
                }
            })
        }
    };
    // Before the run, or before one of its reads of what it is about to merge: one for each
    // pull request up to the changed one, one in all where a single request merges them.
    let reads = if host == Host::Linking { 1 } else { nth + 1 };
    match read % (reads + 1) {
        0 => does(),
        at => forge.before_next("group_of", at, does),
    }

    let report = run_as(&git, forge.as_ref(), &p, false).unwrap();
    let want = if crossed { 0 } else { lands(host, steps, meanwhile, read % (reads + 1) == 0) };
    prop_assert_eq!(report.stopped.is_some(), want < steps && !crossed, "{:?}", report);
    prop_assert_eq!(p.landed(&report), want, "{:?}", report);
    for (j, b) in names.iter().enumerate() {
        let pr = forge.pr(b);
        let landed = (cut..cut + want).contains(&j);
        prop_assert_eq!(pr.state == PrState::Merged, landed, "{} {:?}", b, report);
        if landed {
            // A host's own stack lands on the stack's base, whatever branch a member names.
            let into = pr.stack.as_ref().map_or(&pr.destination_branch, |stack| &stack.base);
            prop_assert_eq!(into, &base, "{} landed elsewhere", b);
        }
    }
    let asked: Vec<u64> = forge.merges().into_iter().map(|(id, _)| id).collect();
    prop_assert_eq!(asked, (cut..cut + want).map(id).collect::<Vec<_>>(), "merged out of order");
    match meanwhile {
        Meanwhile::Points { nth, .. } if want <= nth => {
            prop_assert_eq!(forge.pr(&names[cut + nth]).destination_branch, onto, "put back");
        }
        Meanwhile::Relinks => {
            let why = report.stopped.map(|s| s.reason).unwrap_or_default();
            prop_assert!(
                why.contains(&format!("#{}", id(cut - 1))) && why.contains("gh stack unstack 99"),
                "{}",
                why
            );
        }
        _ => {}
    }
    Ok(())
}

// One law, its cases dealt to tests that run side by side: by the kind of host, and for the host
// that keeps stacks by where the stack lands. The generator is the same one throughout.
proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 16, ..oracle::config() })]

    #[test]
    fn a_stack_merge_lands_only_what_the_plan_named_on_the_branch_it_named_on_bitbucket(
        case in named(Just(Host::Bitbucket), Onto::Either),
    ) {
        only_what_the_plan_named_lands(case)?;
    }

    #[test]
    fn a_stack_merge_lands_only_what_the_plan_named_on_the_branch_it_named_on_gitlab(
        case in named(Just(Host::GitLab), Onto::Either),
    ) {
        only_what_the_plan_named_lands(case)?;
    }

    #[test]
    fn a_stack_merge_lands_only_what_the_plan_named_on_the_branch_it_named_a_linked_stack_onto_trunk(
        case in named(Just(Host::Linking), Onto::Trunk),
    ) {
        only_what_the_plan_named_lands(case)?;
    }

    #[test]
    fn a_stack_merge_lands_only_what_the_plan_named_on_the_branch_it_named_a_linked_stack_onto_a_base(
        case in named(Just(Host::Linking), Onto::ABase),
    ) {
        only_what_the_plan_named_lands(case)?;
    }
}

#[test]
fn the_reference_lands_nothing_past_a_change() {
    let elsewhere = Meanwhile::Points { nth: 1, at_base: false };
    assert_eq!(lands(Host::Bitbucket, 3, elsewhere, false), 1);
    assert_eq!(lands(Host::Bitbucket, 3, elsewhere, true), 0);
    assert_ne!(lands(Host::GitLab, 3, elsewhere, false), 3);
    assert_eq!(lands(Host::Linking, 3, elsewhere, false), 0);
    assert_eq!(lands(Host::Linking, 2, Meanwhile::Relinks, false), 0);
    assert_eq!(lands(Host::Linking, 2, Meanwhile::Points { nth: 0, at_base: true }, true), 2);
    assert_eq!(lands(Host::Bitbucket, 3, Meanwhile::Points { nth: 2, at_base: true }, false), 3);
}

/// How the host answers the merge request the case is about.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Says {
    Merged,
    NotYet,
    Nothing,
    No,
}

/// When the host makes a merge it took.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Lands {
    Now,
    Late,
    Never,
}

/// What somebody else does between the last read before that request and the request.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Between {
    Nothing,
    /// The pull request, or the linked stack as a whole, now points at another branch.
    Elsewhere,
    /// A teammate's commit on one of the branches still to land.
    Pushes,
}

/// What the host shows of one of the plan's pull requests.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Shows {
    AsPlanned,
    Otherwise,
    Open,
}

/// What a run may say of the pull request it stopped at: "not known yet" exactly when the host has
/// the request and does not show it merged, and anything else only of one that never lands as planned.
fn may_say(not_known: bool, took: bool, at_the_end: Shows, later: Shows) -> bool {
    let pending = took && at_the_end == Shows::Open;
    if not_known { pending } else { !pending && later != Shows::AsPlanned }
}

#[derive(Debug, Clone, Copy)]
struct Asked {
    n: usize,
    at: usize,
    host: Host,
    /// Squash merges that carry each build up the stack: the run restacks the next branch onto what
    /// landed and pushes it with a line that skips CI.
    carried: bool,
    way: MergeStrategy,
    says: Says,
    lands: Lands,
    between: Between,
    nth: usize,
}

fn asked(hosts: impl Strategy<Value = Host>, carried: bool) -> impl Strategy<Value = Asked> {
    // A build is carried from the second pull request up, and what a carried run does that no other
    // does comes after a merge the host has not made, with nobody else in between. Its cases are
    // weighted towards that, and its lines are short: every step of one restacks and pushes.
    let line = match carried {
        true => (2usize..=3).prop_flat_map(|n| (Just(n), prop_oneof![1 => Just(0usize), 4 => 1..n])).boxed(),
        false => (1usize..=4).prop_flat_map(|n| (Just(n), 0..n)).boxed(),
    };
    let (late, alone) = if carried { (3, 6) } else { (1, 2) };
    (
        line,
        hosts,
        way(),
        prop_oneof![2 => Just(Says::Merged), 2 => Just(Says::NotYet), 3 => Just(Says::Nothing), 1 => Just(Says::No)],
        prop_oneof![3 => Just(Lands::Now), late => Just(Lands::Late), late => Just(Lands::Never)],
        prop_oneof![alone => Just(Between::Nothing), 2 => Just(Between::Elsewhere), 1 => Just(Between::Pushes)],
        0usize..4,
    )
        .prop_map(move |((n, at), host, way, says, lands, between, nth)| Asked {
            n,
            at,
            host,
            carried,
            way,
            says,
            lands,
            between,
            nth,
        })
}

type Stacked = (
    tempfile::TempDir,
    std::path::PathBuf,
    murdock_core::git::journal::Recording,
    Arc<FakeForge>,
    Vec<String>,
);

/// `n` stacked pull requests on `host`, with builds that passed where they are to be carried.
fn stack_of(n: usize, host: Host, carried: bool, way: MergeStrategy) -> Stacked {
    if carried {
        own_home_that_waits_for_no_build();
    }
    let (t, work, git) = repo();
    let origin = t.path().join("origin.git");
    if carried {
        commit(&work, "shared.txt", "nobody's\n", "shared");
        sh(&work, &["push", "-q", "origin", "main"]);
    }
    // The other branch somebody may point a pull request at.
    sh(&work, &["push", "-q", "origin", "main:refs/heads/release"]);
    let names: Vec<String> = (0..n).map(|j| format!("b{j}")).collect();
    for j in 0..n {
        sh(&work, &["checkout", "-q", "-b", &names[j]]);
        commit(&work, &format!("b{j}.txt"), &format!("b{j}\n"), &format!("b{j}: own"));
        if carried {
            // Each edits the line the one under it edited: once that one is squashed, this one is
            // restacked onto it, and its build is carried.
            commit(&work, "shared.txt", &format!("b{j}'s\n"), &format!("b{j}: the shared line"));
        }
        track(&git, &names[j], if j == 0 { "main" } else { &names[j - 1] }).unwrap();
    }
    let forge = std::sync::Arc::new(FakeForge::new(host.kind()));
    forge.moves_refs(&origin);
    if host == Host::Linking {
        forge.links_stacks();
        forge.set_strategies(&[way]);
    }
    if carried {
        forge.set_strategies(&[MergeStrategy::Squash]);
        forge.ci_per_commit(1);
    }
    submit_all(&git, forge.as_ref(), &asks_as_planned(&git, forge.as_ref())).unwrap();
    if carried {
        // CI has run on every head and passed (read running, then passed), and the base asks for it.
        for b in &names {
            let id = forge.pr(b).id;
            forge.builds(id).unwrap();
            forge.builds(id).unwrap();
        }
        forge.require("builds");
    }
    (t, work, git, forge, names)
}

fn planned(
    git: &murdock_core::git::journal::Recording,
    forge: &FakeForge,
    top: &str,
    carried: bool,
) -> anyhow::Result<Plan> {
    let rows = branch_states(git, forge, &Store::load(git).unwrap(), &[]).unwrap();
    if carried { plan_as(git, forge, &rows, top, Commits::One) } else { plan(git, forge, &rows, top) }
}

fn the_report_says_what_the_host_shows(case: Asked) -> Result<(), TestCaseError> {
    let Asked { n, host, carried, way, says, lands, between, .. } = case;
    let linking = host == Host::Linking;
    let (t, work, git, forge, names) = stack_of(n, host, carried, way);
    let origin = t.path().join("origin.git");
    let planned = || planned(&git, forge.as_ref(), &names[n - 1], carried);
    let p = planned().unwrap();
    prop_assert_eq!(p.steps.len(), n, "{:?}", p.stop);
    prop_assert_eq!(p.carry.carries(), carried, "{:?}", p.carry);

    // One request merges a linked stack, so it is the one the case is about.
    let at = if linking { 0 } else { case.at };
    let nth = if linking { case.nth % n } else { at + case.nth % (n - at) };
    let call = if linking { "merge_stack" } else { "merge" };
    let words = match (says, lands) {
        (Says::No, _) => "409 not now".to_string(),
        (says, lands) => {
            let answer = match says {
                Says::Merged => "done",
                Says::NotYet => "later",
                _ => "lost",
            };
            let when = match lands {
                Lands::Now => "",
                Lands::Late => " late",
                Lands::Never => " never",
            };
            format!("{answer}{when}")
        }
    };
    forge.refuse_next(call, at + 1, &words);
    let does: Box<dyn FnOnce() + Send> = match between {
        Between::Nothing => Box::new(|| {}),
        Between::Elsewhere if linking => {
            let (host, bottom) = (forge.clone(), names[0].clone());
            Box::new(move || host.set_destination(&bottom, "release"))
        }
        Between::Elsewhere => {
            let (host, pr) = (forge.clone(), forge.pr(&names[at]).id);
            Box::new(move || drop(host.update_pr_destination(pr, "release").unwrap()))
        }
        Between::Pushes => {
            let (origin, branch) = (origin.clone(), names[nth].clone());
            Box::new(move || drop(mates_commit(&origin, &branch, "a teammate's commit", &[])))
        }
    };
    // The branches, on origin and here, as the host is asked: after what somebody else did.
    let when_asked = Arc::new(Mutex::new(None));
    let (seen, there, here) = (when_asked.clone(), origin.clone(), work.clone());
    forge.before_next(call, at + 1, move || {
        does();
        *seen.lock().unwrap() = Some((heads(&there), heads(&here)));
    });

    let report = run_as(&git, forge.as_ref(), &p, false).unwrap();
    let when_done = Some((heads(&origin), heads(&work)));
    let landed = p.landed(&report);
    // Where a pull request landed is read off origin, not off what the host says of it: the base
    // holds its file. A member of a host's stack keeps the branch under it as its destination.
    let on_the_base = |j: usize| git_ok(&origin, &["cat-file", "-e", &format!("refs/heads/main:b{j}.txt")]);
    let shows = |j: usize| {
        let pr = forge.pr(&names[j]);
        // The commit the plan read, or, where builds are carried, what the run made of it here.
        let planned = if carried { sh(&work, &["rev-parse", &names[j]]) } else { p.steps[j].tip.clone() };
        let at_the_plans =
            || pr.source_commit.as_deref().is_some_and(|c| murdock_core::git::same_commit(c, &planned));
        match pr.state {
            PrState::Merged if on_the_base(j) && at_the_plans() => Shows::AsPlanned,
            PrState::Merged => Shows::Otherwise,
            _ => Shows::Open,
        }
    };
    let at_the_end: Vec<Shows> = (0..n).map(shows).collect();
    let writes = forge.writes();
    let took = writes.iter().filter(|w| w.as_str() == call).count();
    let asked_times = forge.calls(call);
    // A second press after "not known yet": a new plan and a new run, while the host may still merge.
    let pressed_again = report.asked().map(|asked| {
        let again = planned();
        let names_it = |p: &Plan| p.steps.iter().any(|s| asked.prs.iter().any(|(id, _)| *id == s.pr));
        let ran = again.ok().filter(names_it).map(|p| run_as(&git, forge.as_ref(), &p, false).unwrap());
        let of_it = |b: &String| Some(forge.pr(b)).filter(|pr| asked.prs.iter().any(|(id, _)| *id == pr.id));
        let still_open = names.iter().filter_map(of_it).all(|pr| pr.state == PrState::Open);
        (ran, still_open, Some((heads(&origin), heads(&work))), forge.writes())
    });
    // What the host took and has not made yet lands within a few calls, or never.
    for _ in 0..4 {
        forge.list_open_prs().unwrap();
    }
    let later: Vec<Shows> = (0..n).map(shows).collect();

    for j in 0..landed {
        prop_assert_eq!(at_the_end[j], Shows::AsPlanned, "{} is called merged: {:?}", &names[j], &report);
    }
    let stop = report.stopped.as_ref();
    prop_assert_eq!(stop.is_none(), landed == n, "{:?}", &report);
    let not_known = stop.is_some_and(|s| matches!(s.next, Next::CheckHost(_)));
    if let Some(stop) = stop {
        let took = if linking { took > 0 } else { took > landed };
        prop_assert!(
            may_say(not_known, took, at_the_end[landed], later[landed]),
            "{}: the host took it: {}, shows {:?}, then {:?}; the run says {:?}",
            &names[landed],
            took,
            at_the_end[landed],
            later[landed],
            stop
        );
    }
    if let Some(stop) = stop.filter(|_| not_known) {
        prop_assert!(stop.why().ends_with(" may still merge."), "{}", stop.why());
        prop_assert_eq!(writes.last().map(String::as_str), Some(call), "written after it: {:?}", &writes);
        prop_assert_eq!(asked_times, landed + 1, "asked again");
        // Nor is a branch moved, on origin or here: what the host may still merge stays as it was asked.
        let before = when_asked.lock().unwrap().clone();
        prop_assert_eq!(&before, &when_done, "a branch moved after the host was asked: {:?}", &report);
        // A second press, while the host still shows it open, looks and says the same. It writes
        // nothing either: no request, no push, no branch moved.
        if let Some((ran, true, branches_then, writes_then)) = &pressed_again {
            prop_assert_eq!(writes_then, &writes, "the second press wrote to the host: {:?}", ran);
            prop_assert_eq!(branches_then, &when_done, "the second press moved a branch: {:?}", ran);
            if let Some(again) = ran {
                prop_assert_eq!(again.asked(), report.asked(), "{:?}", again);
            }
        }
    }
    // The plain cases, read off the case alone.
    match (between, says, lands) {
        (Between::Nothing, Says::No, _) => prop_assert!(landed == at && !not_known, "{:?}", &report),
        (Between::Nothing, _, Lands::Now) => prop_assert!(stop.is_none(), "{:?}", &report),
        (Between::Nothing, _, _) => prop_assert!(landed == at && not_known, "{:?}", &report),
        _ => {}
    }
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 24, ..oracle::config() })]

    #[test]
    fn what_a_stack_merge_calls_merged_is_merged_as_planned_one_request_for_all(
        case in asked(Just(Host::Linking), false),
    ) {
        the_report_says_what_the_host_shows(case)?;
    }
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 16, ..oracle::config() })]

    #[test]
    fn what_a_stack_merge_calls_merged_is_merged_as_planned_on_bitbucket(
        case in asked(Just(Host::Bitbucket), false),
    ) {
        the_report_says_what_the_host_shows(case)?;
    }

    #[test]
    fn what_a_stack_merge_calls_merged_is_merged_as_planned_on_gitlab(
        case in asked(Just(Host::GitLab), false),
    ) {
        the_report_says_what_the_host_shows(case)?;
    }
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 8, ..oracle::config() })]

    #[test]
    fn what_a_stack_merge_calls_merged_is_merged_as_planned_with_carried_builds(
        case in asked(Just(Host::Bitbucket), true),
    ) {
        the_report_says_what_the_host_shows(case)?;
    }
}

/// What happened to the first request by the time it is asked again.
#[derive(Debug, Clone, Copy, PartialEq)]
enum First {
    /// The host never got it.
    Lost,
    /// The host has it, and does not make it.
    Running,
    /// The host made it meanwhile.
    Landed,
    /// Somebody pushed to the pull request.
    Pushed,
    /// The host never got it, and the base has a commit the stack does not.
    BaseMoved,
}

fn asked_again_merges_once_as_asked(
    (n, at): (usize, usize),
    host: Host,
    carried: bool,
    first: First,
    refused: bool,
) -> Result<(), TestCaseError> {
    let linking = host == Host::Linking;
    // A build is carried, and a branch moved for it, only where another one lands after it.
    let (n, at) = if carried { (n.max(2), at % (n.max(2) - 1)) } else { (n, at) };
    let (t, work, git, forge, names) = stack_of(n, host, carried, MergeStrategy::MergeCommit);
    let origin = t.path().join("origin.git");
    if !linking && !carried {
        forge.set_strategies(&[MergeStrategy::FastForward, MergeStrategy::Rebase]);
    }
    // A commit of somebody else's, for the base to have later.
    sh(&work, &["checkout", "-q", "--detach", "main"]);
    commit(&work, "theirs.txt", "theirs\n", "theirs");
    sh(&work, &["push", "-q", "origin", "HEAD:refs/heads/theirs"]);
    sh(&work, &["checkout", "-q", &names[n - 1]]);
    let (at, call) = if linking { (0, "merge_stack") } else { (at % n, "merge") };
    let planned = || planned(&git, forge.as_ref(), &names[n - 1], carried);
    forge.refuse_next(
        call,
        at + 1,
        match first {
            First::Running => "lost never",
            First::Landed => "lost late",
            _ => "timeout",
        },
    );
    let p = planned().unwrap();
    let one = run_as(&git, forge.as_ref(), &p, false).unwrap();
    let asked = one.asked().cloned();
    prop_assert!(asked.is_some(), "{:?}", &one);
    let asked = asked.unwrap();
    let mut again = planned().unwrap();
    match first {
        First::Landed => drop((0..4).map(|_| forge.list_open_prs().unwrap()).collect::<Vec<_>>()),
        First::Pushed => {
            mates_commit(&origin, &names[at], "a teammate's commit", &[]);
        }
        First::BaseMoved => {
            let tree = sh(&origin, &["merge-tree", "--write-tree", "main", "theirs"]);
            let made = sh(&origin, &["commit-tree", &tree, "-p", "main", "-m", "theirs"]);
            sh(&origin, &["update-ref", "refs/heads/main", &made]);
            if carried {
                // Planned after it, so that the plan itself restacks what was asked for.
                sh(&work, &["fetch", "-q", "origin"]);
                again = planned().unwrap();
                prop_assert!(!again.steps.is_empty(), "{:?}", again.stop);
            }
        }
        First::Lost | First::Running => {}
    }
    if refused {
        forge.refuse_next(call, 1, "409 not now");
    }
    // Origin's and the local branches that were asked for, where they still are.
    let of_it = || -> Vec<Vec<String>> {
        let of = |dir: &std::path::Path| {
            heads(dir)
                .lines()
                .filter(|l| names[at..].iter().any(|b| l.contains(&format!("/{b} "))))
                .map(String::from)
                .collect()
        };
        vec![of(&origin), of(&work)]
    };
    let was = of_it();
    let ran = run_as(&git, forge.as_ref(), &again, true).unwrap();
    let sent = forge.calls(call) - (at + 1);

    // What merged did so once, and what was asked for at the commit it was asked at.
    let mut ids: Vec<u64> = forge.merges().iter().map(|(id, _)| *id).collect();
    ids.sort_unstable();
    prop_assert!(ids.windows(2).all(|w| w[0] != w[1]), "merged twice: {:?}", ids);
    for (id, head) in &asked.prs {
        let pr = names.iter().map(|b| forge.pr(b)).find(|pr| pr.id == *id).unwrap();
        if pr.state == PrState::Merged {
            prop_assert!(pr.is_at(head.as_deref()), "#{} merged at another commit: {:?}", id, &ran);
            continue;
        }
        // While it is open its branch is where it was, on origin and here.
        let of = |all: &[Vec<String>]| -> Vec<String> {
            all.iter().flatten().filter(|l| l.contains(&format!("/{} ", pr.source_branch))).cloned().collect()
        };
        prop_assert_eq!(of(&was), of(&of_it()), "#{} was moved: {:?}", id, &ran);
    }
    match first {
        First::Landed | First::Pushed => prop_assert_eq!(sent, 0, "{:?}", &ran),
        First::Lost if !refused => prop_assert!(ran.stopped.is_none(), "{:?}", &ran),
        First::BaseMoved if !refused => {}
        _ => {
            // Not through: the first request is still waited for, in the host's words, and a plain
            // press after it asks for nothing.
            let stop = ran.stopped.as_ref().filter(|_| ran.asked().is_some());
            prop_assert!(stop.is_some(), "the first request is forgotten: {:?}", &ran);
            let reason = &stop.unwrap().reason;
            let says = reason.contains("409") && reason.contains("not now") || reason.contains("estack");
            prop_assert!(!refused || says, "{}", reason);
            let (calls, writes) = (forge.calls(call), forge.writes());
            let plain = run_as(&git, forge.as_ref(), &again, false).unwrap();
            prop_assert!(plain.asked().is_some(), "{:?}", &plain);
            prop_assert_eq!(
                (forge.calls(call), forge.writes()),
                (calls, writes),
                "a plain press asked: {:?}",
                plain
            );
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 24, ..oracle::config() })]

    #[test]
    fn asking_again_merges_only_what_was_planned_at_the_commit_it_was_asked_at_once(
        line in (1usize..=3, 0usize..3),
        (host, carried) in prop_oneof![
            1 => Just((Host::Bitbucket, false)), 2 => Just((Host::Bitbucket, true)),
            1 => Just((Host::GitLab, false)), 1 => Just((Host::Linking, false)),
        ],
        first in prop_oneof![
            1 => Just(First::Lost), 1 => Just(First::Running), 1 => Just(First::Landed),
            1 => Just(First::Pushed), 2 => Just(First::BaseMoved),
        ],
        refused in any::<bool>(),
    ) {
        asked_again_merges_once_as_asked(line, host, carried, first, refused)?;
    }
}

/// What moved between the plan and the press.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Before {
    Nothing,
    /// A teammate's commit on origin, and whether the host's list shows it already.
    Pushed {
        shown: bool,
    },
    TakenOff,
    /// Its branch is gone from origin, and its pull request is still open.
    Deleted,
    CommittedHere,
    Retargeted,
    Drafted,
    Declined,
}

fn a_change_before_the_press_stops_it_all(
    (n, target, at): (usize, usize, usize),
    (host, carried): (Host, bool),
    way: MergeStrategy,
    change: Before,
) -> Result<(), TestCaseError> {
    let (t, work, git, forge, names) = stack_of(n, host, carried, way);
    let origin = t.path().join("origin.git");
    let p = planned(&git, forge.as_ref(), &names[target], carried).unwrap();
    prop_assert_eq!(p.steps.len(), target + 1, "{:?}", p.stop);
    let id = forge.pr(&names[at]).id;
    // Of a branch above, which goes along, the plan says nothing but that: where the pull request goes, and
    // whether it is a draft, is not on it.
    let moves =
        matches!(change, Before::Pushed { .. } | Before::TakenOff | Before::Deleted | Before::CommittedHere);
    let stops = change != Before::Nothing && (at <= target || moves);
    let on_origin = format!("refs/heads/{}", names[at]);
    let puts = |sha: &str, shown: bool| {
        sh(&origin, &["update-ref", &on_origin, sha]);
        if shown {
            forge.set_source_commit(&names[at], sha);
        }
    };
    match change {
        Before::Nothing => {}
        Before::Pushed { shown } => {
            puts(&mates_commit(&origin, &names[at], "a teammate's commit", &CARLA), shown);
        }
        Before::TakenOff => puts(&sh(&origin, &["rev-parse", &format!("{on_origin}^")]), true),
        Before::Deleted => {
            sh(&origin, &["update-ref", "-d", &on_origin]);
        }
        Before::CommittedHere => {
            sh(&work, &["checkout", "-q", &names[at]]);
            commit(&work, "more.txt", "more\n", "more");
        }
        Before::Retargeted => forge.set_destination(&names[at], "release"),
        Before::Drafted => forge.set_draft(&names[at], true),
        Before::Declined => forge.set_state(&names[at], PrState::Declined),
    }
    let was = (heads(&origin), heads(&work), forge.writes());

    let report = run_as(&git, forge.as_ref(), &p, false).unwrap();
    if !stops {
        // GitHub's own stack goes where any one of it does, so the host would land it elsewhere than planned.
        if matches!(host, Host::Linking) && change == Before::Retargeted && at > target {
            let says = report.stopped.as_ref().map(|s| s.reason.clone()).unwrap_or_default();
            prop_assert!(
                report.done.is_empty() && says.contains(" into release. The plan merges "),
                "{:?}",
                &report
            );
            prop_assert_eq!((heads(&origin), heads(&work), forge.writes()), was, "{:?}", &report);
            return Ok(());
        }
        prop_assert!(report.stopped.is_none(), "{:?}", &report);
        prop_assert_eq!(p.landed(&report), target + 1, "{:?}", &report);
        return Ok(());
    }
    prop_assert!(report.done.is_empty(), "{:?}", &report);
    let after = sync_after(&git, forge.as_ref(), &report, &Default::default()).unwrap();
    prop_assert!(after.is_nothing(), "{:?}", &after);
    prop_assert_eq!((heads(&origin), heads(&work), forge.writes()), was, "{:?}", &report);
    let says = report.plan_again().unwrap_or_default();
    let named = says.contains(&format!("#{id}")) || says.contains(&names[at]);
    prop_assert!(named && !says.contains("  "), "{:?}", &report);
    let pushed = matches!(change, Before::Pushed { .. });
    prop_assert_eq!(says.contains("Carla Mendes pushed to"), pushed, "{:?}", &report);

    // The plan that is shown next is of what is there now: it lands what it names, or names nothing.
    let next = planned(&git, forge.as_ref(), &names[target], carried);
    if let Some(next) = next.ok().filter(|next| !next.steps.is_empty()) {
        let report = run_as(&git, forge.as_ref(), &next, false).unwrap();
        prop_assert_eq!(report.plan_again(), None, "said twice");
    }
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 32, ..oracle::config() })]

    #[test]
    fn what_moved_before_the_press_stops_all_of_a_stack_merge(
        line in (1usize..=4).prop_flat_map(|n| (Just(n), 0..n, 0..n)),
        kind in prop_oneof![
            1 => Just((Host::Bitbucket, false)), 2 => Just((Host::Bitbucket, true)),
            1 => Just((Host::GitLab, false)), 1 => Just((Host::Linking, false)),
        ],
        way in way(),
        change in prop_oneof![
            1 => Just(Before::Nothing), 2 => Just(Before::Pushed { shown: true }),
            2 => Just(Before::Pushed { shown: false }), 1 => Just(Before::TakenOff),
            1 => Just(Before::Deleted), 1 => Just(Before::CommittedHere), 1 => Just(Before::Retargeted),
            1 => Just(Before::Drafted), 1 => Just(Before::Declined),
        ],
    ) {
        a_change_before_the_press_stops_it_all(line, kind, way, change)?;
    }
}

/// Where origin cannot be asked just before the press, or a push goes to another address whose branch somebody
/// moved, nothing merges, whatever the host's own list says.
#[test]
fn what_origin_cannot_say_before_the_press_merges_nothing() {
    for (host, carried) in
        [(Host::Bitbucket, false), (Host::Bitbucket, true), (Host::GitLab, false), (Host::Linking, false)]
    {
        for apart in [false, true] {
            let (t, work, git, forge, names) = stack_of(3, host, carried, MergeStrategy::Squash);
            let origin = t.path().join("origin.git");
            let p = planned(&git, forge.as_ref(), &names[1], carried).unwrap();
            assert_eq!(p.steps.len(), 2, "{:?}", p.stop);
            if apart {
                let there = t.path().join("push.git");
                sh(&work, &["clone", "-q", "--bare", origin.to_str().unwrap(), there.to_str().unwrap()]);
                sh(&work, &["remote", "set-url", "--push", "origin", there.to_str().unwrap()]);
                mates_commit(&there, "b1", "a teammate's commit", &CARLA);
            } else {
                sh(&work, &["remote", "set-url", "origin", t.path().join("gone.git").to_str().unwrap()]);
            }
            let was = (heads(&origin), heads(&work), forge.writes());
            let report = run_as(&git, forge.as_ref(), &p, false).unwrap();
            let stop = report.stopped.as_ref().expect("it stops");
            assert!(forge.merges().is_empty(), "{host:?} {carried} {apart}: {report:?}");
            assert_eq!((heads(&origin), heads(&work), forge.writes()), was, "{host:?}: {report:?}");
            let says = if apart { "pushed to #2" } else { "origin could not be asked" };
            assert!(stop.reason.contains(says), "{host:?}: {}", stop.reason);
        }
    }
}

/// What a teammate pushed to a pull request above, before the plan was read or after, is still on origin once what is
/// under it merged: neither the run nor the sync after it writes over that. The plan promises a restack of exactly
/// what then is restacked, and names what stays.
fn a_teammates_commit_above_stays(
    (n, target, at): (usize, usize, usize),
    (host, carried): (Host, bool),
    way: MergeStrategy,
    heard: bool,
) -> Result<(), TestCaseError> {
    let (t, work, git, forge, names) = stack_of(n, host, carried, way);
    let origin = t.path().join("origin.git");
    let pushes = || mates_commit(&origin, &names[at], "a teammate's commit", &[]);
    let plans = || {
        let rows = branch_states(&git, forge.as_ref(), &Store::load(&git).unwrap(), &[]).unwrap();
        let ways = if carried { Commits::One } else { Commits::Every };
        let p = plan_as(&git, forge.as_ref(), &rows, &names[target], ways).unwrap();
        let after = after_plan(&git, forge.as_ref(), &rows, &p).unwrap();
        (p, after)
    };
    let promised = |after: &After, b: &String| after.effects.iter().any(|e| e.restacks() == Some(b.as_str()));
    let (mut p, mut after) = plans();
    let mut theirs = heard.then(pushes);
    if heard {
        sh(&work, &["fetch", "-q", "origin"]);
        (p, after) = plans();
    }
    if !heard {
        // Between the last look and the restack: as the first merge is asked for.
        let made = Arc::new(Mutex::new(None));
        let (origin, branch, seen) = (origin.clone(), names[at].clone(), made.clone());
        let call = if p.one_request { "merge_stack" } else { "merge" };
        forge.before_next(call, 1, move || {
            *seen.lock().unwrap() = Some(mates_commit(&origin, &branch, "a teammate's commit", &[]));
        });
        let ran = run_as(&git, forge.as_ref(), &p, false).unwrap();
        sync_after(&git, forge.as_ref(), &ran, &after.agreed).unwrap();
        theirs = made.lock().unwrap().clone();
    } else {
        let here = heads(&work);
        let ran = run_as(&git, forge.as_ref(), &p, false).unwrap();
        prop_assert_eq!(p.landed(&ran), p.steps.len(), "{:?}", &ran);
        let synced = sync_after(&git, forge.as_ref(), &ran, &after.agreed).unwrap();
        for b in names[p.steps.len()..].iter() {
            let moved = !here.contains(&format!("refs/heads/{b} {}", sh(&work, &["rev-parse", b])));
            prop_assert_eq!(promised(&after, b), moved, "{}: {:?}", b, &after);
        }
        let stays = |note: &String| note.contains(&format!("{} is not restacked", names[at]));
        prop_assert_eq!(after.notes.iter().any(stays), stays(&synced.told()), "{:?}: {:?}", &after, &synced);
    }
    if let Some(theirs) = theirs {
        let kept = sh(&origin, &["for-each-ref", "--format=%(refname)", "--contains", &theirs, "refs/heads"]);
        prop_assert!(
            kept.lines().any(|l| l == format!("refs/heads/{}", names[at])),
            "the teammate's commit is gone from {}",
            names[at]
        );
    }
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 24, ..oracle::config() })]

    #[test]
    fn a_merge_under_a_teammates_commit_keeps_it_and_promises_no_restack(
        line in (2usize..=4).prop_flat_map(|n| (Just(n), 0..n - 1))
            .prop_flat_map(|(n, target)| (Just(n), Just(target), target + 1..n)),
        kind in prop_oneof![
            2 => Just((Host::Bitbucket, false)), 1 => Just((Host::Bitbucket, true)),
            1 => Just((Host::GitLab, false)), 1 => Just((Host::Linking, false)),
        ],
        way in way(),
        heard in any::<bool>(),
    ) {
        a_teammates_commit_above_stays(line, kind, way, heard)?;
    }
}

/// Onto which branch a teammate's pull request goes, whether it is from a fork, and whether it is there by the plan.
type Mate = (usize, bool, bool);

fn no_merge_closes_another(
    (n, target): (usize, usize),
    (host, way): (Host, MergeStrategy),
    mates: Vec<Mate>,
    (alone, linked): (bool, bool),
) -> Result<(), TestCaseError> {
    let (t, _work, git, forge, names) = stack_of(n, host, false, way);
    let target = if alone { 0 } else { target };
    if alone && !linked {
        forge.unlink();
    }
    let origin = t.path().join("origin.git");
    let mates: Vec<Mate> = mates.into_iter().map(|(on, fork, early)| (on % n, fork, early)).collect();
    let open = {
        let (forge, mates, names) = (Arc::clone(&forge), mates.clone(), names.clone());
        move |early: bool| {
            for (i, (on, fork, _)) in mates.iter().enumerate().filter(|(_, m)| m.2 == early) {
                let (from, onto) = (format!("mate{i}"), &names[*on]);
                match fork {
                    true => forge.open_from_fork("mate", &from, onto),
                    false => forge.open_as("mate", &from, onto),
                };
            }
        }
    };
    open(true);
    let rows = branch_states(&git, forge.as_ref(), &Store::load(&git).unwrap(), &[]).unwrap();
    let p = plan(&git, forge.as_ref(), &rows, &names[target]).unwrap();
    prop_assert_eq!(p.steps.len(), target + 1, "{:?}", p.stop);
    let after = after_plan(&git, forge.as_ref(), &rows, &p).unwrap();
    let call = if host == Host::Linking && !alone { "merge_stack" } else { "merge" };
    forge.before_next(call, 1, move || open(false));
    let ran = if alone {
        let step = &p.steps[0];
        let request = MergeRequest { strategy: way, head: Some(step.tip.clone()), ..Default::default() };
        prop_assert!(matches!(
            one(Some(&git), forge.as_ref(), (step.pr, "main"), &request, None, false),
            Merge::Landed(_)
        ));
        murdock_core::flow::Report::ok(Vec::new())
    } else {
        run_as(&git, forge.as_ref(), &p, false).unwrap()
    };
    prop_assert!(ran.stopped.is_none(), "{:?}", ran);
    sync_after(&git, forge.as_ref(), &ran, &after.agreed).unwrap();
    let left = heads(&origin);
    for id in 1..=(n + mates.len()) as u64 {
        let pr = forge.get_pr(id).unwrap();
        prop_assert!(pr.state != PrState::Declined, "#{} {} is closed", id, pr.source_branch);
    }
    for (j, b) in names.iter().enumerate().filter(|_| host == Host::Linking) {
        let gone = !left.contains(&format!("refs/heads/{b} "));
        prop_assert_eq!(gone, j <= target && mates.iter().all(|m| m.0 != j), "{} of {:?}", b, left);
        let says = after.notes.iter().any(|note| note.starts_with(&format!("{b} stays on GitHub while #")));
        prop_assert_eq!(says, j <= target && mates.iter().any(|m| m.0 == j && m.2), "{}: {:?}", b, after);
    }
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 32, ..oracle::config() })]

    #[test]
    fn a_merge_closes_no_pull_request_that_is_not_merged(
        line in (1usize..=4).prop_flat_map(|n| (Just(n), 0..n)),
        host in prop_oneof![1 => Just(Host::Bitbucket), 1 => Just(Host::GitLab), 4 => Just(Host::Linking)],
        way in way(),
        mates in proptest::collection::vec((0usize..4, any::<bool>(), any::<bool>()), 0..=3),
        alone in any::<(bool, bool)>(),
    ) {
        no_merge_closes_another(line, (host, way), mates, alone)?;
    }
}

/// The merge left it: the host had not said yet that it merged, or one of mine still went to it. The sync after takes
/// it, also where the merge was pressed before what follows it was read.
#[test]
fn a_branch_that_the_merge_left_goes_with_the_sync_after() {
    use murdock_core::stack::effect::{Agreed, There, after_merge};
    for (n, read) in [(1, true), (2, true), (1, false), (2, false)] {
        let (_t, work, git, forge, _names) = stack_of(n, Host::Linking, false, MergeStrategy::Squash);
        forge.unlink();
        let pr = forge.pr("b0");
        let agreed = if read {
            let infos = branch_states(&git, &*forge, &Store::load(&git).unwrap(), &[]).unwrap();
            let open = forge.list_open_prs().unwrap();
            let on = (&*git, &*forge as &dyn Forge, There::Goes);
            after_merge(on, &open, &infos, &["b0"], MergeStrategy::Squash, &[]).unwrap().agreed
        } else {
            Agreed::standing(&git, &*forge, Some(pr.id)).unwrap()
        };
        let head = Some(sh(&work, &["rev-parse", "b0"]));
        forge
            .merge(
                pr.id,
                &MergeRequest {
                    head,
                    strategy: MergeStrategy::Squash,
                    close_source_branch: false,
                    ..Default::default()
                },
            )
            .unwrap();
        let there = || sh(&work, &["ls-remote", "origin", "refs/heads/b0"]);
        assert!(!there().is_empty());
        let synced = sync_after_merge(&git, &*forge, &agreed, true).unwrap();
        assert!(there().is_empty(), "{n} {read}: {synced:?}");
        assert!(n == 1 || forge.pr("b1").state == PrState::Open);
    }
}

#[test]
fn a_delete_under_an_open_pull_request_closes_it() {
    let (_t, work, _git, forge, _names) = stack_of(1, Host::Linking, false, MergeStrategy::Squash);
    let mate = forge.open_as("mate", "theirs", "b0");
    forge.delete_merged(forge.pr("b0").id, &sh(&work, &["rev-parse", "b0"])).unwrap();
    assert_eq!(forge.get_pr(mate).unwrap().state, PrState::Declined);
}

#[test]
fn the_reference_tells_a_taken_merge_from_a_refused_one() {
    use Shows::{AsPlanned, Open, Otherwise};
    assert!(may_say(true, true, Open, AsPlanned), "taken, lands late");
    assert!(may_say(true, true, Open, Open), "taken, never lands");
    assert!(!may_say(true, false, Open, Open), "the host never had it");
    assert!(!may_say(false, true, Open, Open), "a refusal of one the host is sitting on");
    assert!(!may_say(false, true, AsPlanned, AsPlanned), "a refusal of one that landed");
    assert!(may_say(false, false, Open, Open), "refused");
    assert!(may_say(false, true, Otherwise, Otherwise), "landed elsewhere");
    assert!(!may_say(true, true, Otherwise, Otherwise), "what landed elsewhere is known");
}

/// Which host, how it merges, how many stand in a line, which of them is asked to merge, who is about, and whether
/// the branches are kept.
type Around = (ProviderKind, MergeStrategy, usize, prop::sample::Index, world::Cast, bool);

fn around() -> BoxedStrategy<Around> {
    let host = prop::sample::select(ProviderKind::ALL.to_vec());
    (host, way(), 1..=4usize, any::<prop::sample::Index>(), world::cast(), any::<bool>()).boxed()
}

fn with_others((host, way, n, top, others, keep): Around) -> world::campaign::Judged {
    own_home();
    let w = world::World::new(host);
    w.forge.set_strategies(&[way]);
    let names = w.line(&["b0", "b1", "b2", "b3"][..n], &[]);
    world::press::merged(&w, &names, &names[top.index(n)], (Commits::Every, keep), &others)
}

/// `just others`.
#[test]
fn others_around_a_merge() {
    world::campaign::campaign(around, with_others);
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 20, ..oracle::config() })]

    /// What others do around a merge of a stack, and what lies about, for the two judges of `world/judge.rs`.
    #[test]
    fn a_merge_with_others_about_loses_nothing_and_says_what_stays(c in around()) {
        world::campaign::holds(with_others(c))?;
    }
}

#[test]
fn no_teammates_pull_request_is_left_on_a_branch_that_a_merge_deleted() {
    own_home();
    let w = world::World::new(ProviderKind::Bitbucket);
    let names = w.line(&["b0"], &[]);
    sh(&w.origin, &["branch", "carols", "b0"]);
    let id = w.forge.open_as("carol", "carols", "b0");
    world::press::merged(&w, &names, "b0", (Commits::Every, false), &world::Cast::default()).unwrap();
    let to = w.forge.get_pr(id).unwrap().destination_branch;
    assert!(tips(&w.origin).contains_key(&to), "hers goes to {to}, which is gone");
}
