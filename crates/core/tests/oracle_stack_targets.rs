//! Law: "Switch target…" offers a branch exactly the places it can go: moving it to one that is offered works, and
//! one that is not offered is where it is now, stands on it, is not one of the known places, or is refused.
//!
//! Source: `docs/stacking-model.md` 23 (what is refused), 2026-12-23.
//! Domain: up to five branches of one commit, each cut from trunk or from any before it, tracked where it was cut,
//! tracked on trunk or not at all, amended after others were cut from it or not, pushed or not, and landed on trunk
//! or not; the bottom ones with an open pull request or none.
//! Reference: the move itself (`stack::retarget`), tried for every branch there is and taken back.
//! Production path: the menu and the phone's card (`stack::offers::targets`).
//! Prove it rejects: where the two do not ask one function, it fails on two branches, one on the other.
//!
//! The same branches hold two more: what New PR offers against `stack::track`, and "Push the stack (n)" against the
//! steps of `stack::plan::push_stack`, some with a commit somebody else pushed to an open
//! pull request. It fails where trunk is always offered, or a branch that waits for a
//! restack is counted though it stays, or left out though it goes.
//!
//! And a push with no argument points a pull request elsewhere only where its plan said so, and never one of a
//! branch that is not tracked (`stack::plan::push` against `submit_current_branch` and `resubmit`). Before, such a
//! branch went to trunk with nothing said.
//!
//! And the list, which reads the history between the branches once, says of each row what git says when it is asked one
//! by one: the places of a new pull request, in their order, and whether it landed (`branch_states`). Its branches are
//! also moved back, held by worktrees, landed on a trunk that is newer on origin, and in a shallow history. It fails where a place is taken by the branch here
//! though origin's is newer, or where a commit that the history leaves out counts as not there. A push is refused where
//! git, asked by name, says that it would swallow another (`stack::swallowed`, `plan::push_stack`), some of them gone
//! here or put on trunk by hand.

mod oracle;
mod support;

use murdock_core::forge::fake::opens;
use murdock_core::forge::{Forge, ProviderKind, fake::FakeForge};
use murdock_core::git::Reach;
use murdock_core::git::journal::Recording;
use murdock_core::stack::{
    BranchInfo, BranchState, Store, WentTo, branch_states, destinations, offers, plan, resubmit, retarget,
    swallowed, track,
};
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use support::*;

#[derive(Debug, Clone)]
struct Made {
    /// Counted back from it; nothing that far back is trunk.
    onto: usize,
    tracked: bool,
    amended: bool,
    pushed: bool,
    open: bool,
    landed: bool,
    /// It has a commit that was made after the push.
    more: bool,
    /// Somebody else pushed one to its pull request.
    theirs: bool,
}

fn made() -> impl Strategy<Value = Made> {
    let often = prop::bool::weighted(0.8);
    (0..4usize, often, prop::bool::weighted(0.25), any::<bool>(), any::<bool>(), prop::bool::weighted(0.1))
        .prop_map(|(onto, tracked, amended, pushed, open, landed)| Made {
            onto,
            tracked,
            amended,
            pushed,
            open,
            landed,
            more: false,
            theirs: false,
        })
}

/// Mostly one straight stack, with much that is not pushed yet.
fn stacked() -> impl Strategy<Value = Made> {
    let onto = prop_oneof![6 => Just(1usize), 1 => Just(2), 1 => Just(0)];
    let (often, seldom) = (prop::bool::weighted(0.9), prop::bool::weighted(0.25));
    let rare = prop::bool::weighted(0.15);
    (onto, often, seldom, any::<bool>(), any::<bool>(), any::<bool>(), rare).prop_map(
        |(onto, tracked, amended, pushed, open, more, theirs)| Made {
            onto,
            tracked,
            amended,
            pushed,
            open,
            landed: false,
            more,
            theirs,
        },
    )
}

/// Mostly pull requests on each other, half of them of branches that nothing here tracks.
fn opened() -> impl Strategy<Value = Made> {
    let often = || prop::bool::weighted(0.85);
    (0..3usize, any::<bool>(), often(), often(), any::<bool>()).prop_map(
        |(onto, tracked, pushed, open, more)| Made {
            onto,
            tracked,
            amended: false,
            pushed,
            open,
            landed: false,
            more,
            theirs: false,
        },
    )
}

/// The branches `of` says, in a repository and on a host. The folder goes with the first of what is returned.
fn world(of: &[Made]) -> (tempfile::TempDir, std::path::PathBuf, Recording, FakeForge) {
    let (dir, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let name = |n: usize| format!("b{n}");
    let under = |n: usize| match of[n].onto {
        0 => "main".to_string(),
        back => n.checked_sub(back).map_or("main".into(), name),
    };
    for (n, m) in of.iter().enumerate() {
        sh(&work, &["checkout", "-q", "-b", &name(n), &under(n)]);
        adds(&work, &name(n));
        if m.tracked {
            track(&git, &name(n), &under(n)).unwrap();
        }
    }
    for (n, m) in of.iter().enumerate() {
        if m.amended {
            amends(&work, &name(n), "said better");
        }
        if m.pushed {
            sh(&work, &["push", "-q", "origin", &name(n)]);
        }
        let there = under(n) == "main" || of[n - of[n].onto].pushed;
        if m.pushed && m.open && there {
            forge.create_pr(&opens(&name(n), &under(n))).unwrap();
        }
        if m.pushed && m.more {
            sh(&work, &["checkout", "-q", &name(n)]);
            commit(&work, &format!("{}.more", name(n)), "more", "more");
        }
        if m.pushed && m.open && there && m.theirs {
            sh(&work, &["checkout", "-q", "--detach", &format!("origin/{}", name(n))]);
            commit(&work, &format!("{}.theirs", name(n)), "theirs", "theirs");
            // By its address, or git notes it as a push from here.
            let origin = sh(&work, &["remote", "get-url", "origin"]);
            sh(&work, &["push", "-q", &origin, &format!("HEAD:refs/heads/{}", name(n))]);
            sh(&work, &["fetch", "-q"]);
        }
    }
    sh(&work, &["checkout", "-q", "main"]);
    if let Some(n) = of.iter().position(|m| m.landed) {
        sh(&work, &["merge", "-q", "--no-edit", &name(n)]);
    }
    (dir, work, git, forge)
}

/// Mostly tracked ones that landed, stay and were moved, under others that nothing tracks yet.
fn kept() -> impl Strategy<Value = Kept> {
    let (seldom, half) = (|| prop::bool::weighted(0.25), any::<bool>);
    let onto = prop_oneof![1 => Just(0usize), 3 => Just(1), 1 => 2..4usize];
    let made = (onto, half(), seldom(), half(), half(), seldom()).prop_map(
        |(onto, tracked, amended, pushed, landed, more)| Made {
            onto,
            tracked,
            amended,
            pushed,
            open: false,
            landed,
            more,
            theirs: false,
        },
    );
    (made, seldom(), half())
}

/// The places of a new pull request of `branch`, with git asked whether each has what `branch` holds.
fn places_one_by_one(work: &Path, git: &Recording, branch: &str) -> Vec<String> {
    let store = Store::load(git).unwrap();
    let has = |all: &str, one: &str| git_ok(work, &["merge-base", "--is-ancestor", one, all]);
    let mut held: Vec<&String> = store.branches.keys().filter(|b| *b != branch).collect();
    held.retain(|b| !store.ancestors(b).iter().any(|a| a == branch) && has(branch, b));
    held.sort_by_key(|b| (std::cmp::Reverse(store.ancestors(b).len()), b.to_string()));
    let own = git.holds(branch).unwrap().own;
    let fork = (own > 0).then(|| git.fork_point_above(branch, own)).flatten();
    let mut places = fork.map_or(Vec::new(), |f| git.containing_ranked(&f, &Reach::default()).unwrap());
    places.extend(held.first().map(|b| b.to_string()));
    let lead = |b: &String| store.opens_onto.as_ref() != Some(b);
    places.sort_by_key(lead);
    places.push("main".into());
    let mut out: Vec<String> = Vec::new();
    for to in places {
        let newest = match git_ok(work, &["merge-base", "--is-ancestor", &to, &format!("origin/{to}")]) {
            true => format!("origin/{to}"),
            false => to.clone(),
        };
        let on_it = store.ancestors(&to).iter().any(|a| a == branch)
            || store.get(&to).is_some_and(|t| t.parent == branch);
        let fits = to != branch && !on_it && held.iter().all(|b| **b == to || has(&newest, b));
        if fits && !out.contains(&to) {
            out.push(to);
        }
    }
    out
}

type Kept = (Made, bool, bool);

/// Those branches, some moved back, some held by a worktree.
fn kept_world(
    of: &[Kept],
    newer_on_origin: bool,
    shallow: Option<prop::sample::Index>,
) -> (tempfile::TempDir, std::path::PathBuf, Recording, FakeForge) {
    let made: Vec<Made> = of.iter().map(|(m, ..)| m.clone()).collect();
    let (t, work, git, forge) = world(&made);
    for (n, (_, back, held)) in of.iter().enumerate() {
        let branch = format!("b{n}");
        if *back {
            sh(&work, &["branch", "-q", "-f", &branch, &format!("{branch}~1")]);
        }
        if *held {
            let at = t.path().join(&branch);
            sh(&work, &["worktree", "add", "-q", at.to_str().unwrap(), &branch]);
        }
    }
    if newer_on_origin && made.iter().any(|m| m.landed) {
        sh(&work, &["push", "-q", "origin", "main"]);
        sh(&work, &["reset", "-q", "--hard", "HEAD~1"]);
    }
    if let Some(at) = shallow {
        let commits = sh(&work, &["rev-list", "--branches"]);
        std::fs::write(
            work.join(".git/shallow"),
            format!("{}\n", at.get(&commits.lines().collect::<Vec<_>>())),
        )
        .unwrap();
    }
    (t, work, git, forge)
}

/// What a push of `branch` to each of `places` would swallow, with git asked by name, one by one.
fn swallowed_one_by_one(
    git: &Recording,
    branch: &str,
    places: &[String],
) -> BTreeMap<String, Option<String>> {
    let store = Store::load(git).unwrap();
    let mut held: Vec<&String> =
        store.branches.keys().filter(|b| *b != branch && git.branch_exists(b)).collect();
    held.retain(|b| !store.ancestors(b).iter().any(|a| a == branch) && git.is_ancestor(b, branch));
    held.sort_by_key(|b| (std::cmp::Reverse(store.ancestors(b).len()), b.to_string()));
    let lacks = |to: &String| {
        let newest = git.newest(to);
        held.iter().find(|b| **b != to && !git.is_ancestor(b, &newest)).map(|b| b.to_string())
    };
    places.iter().map(|to| (to.clone(), lacks(to))).collect()
}

/// `odd` says of each branch whether it was put on trunk by hand, and whether it is gone here.
fn a_push_is_refused_as_git_says_one_by_one(
    (work, git, forge): (&Path, &Recording, &FakeForge),
    odd: &[(bool, bool)],
) -> Result<(), TestCaseError> {
    let mut store = Store::load(git).unwrap();
    let names: Vec<String> = (0..odd.len()).map(|n| format!("b{n}")).collect();
    for (b, _) in names.iter().zip(odd).filter(|(_, (on_trunk, _))| *on_trunk) {
        if let Some(t) = store.branches.get_mut(b) {
            t.parent = "main".into();
        }
    }
    store.save(git, "put on trunk").unwrap();
    sh(work, &["tag", "v1", "b0"]);
    sh(work, &["tag", "b1", "main"]);
    for (b, _) in names.iter().zip(odd).filter(|(_, (_, gone))| *gone) {
        sh(work, &["update-ref", "-d", &format!("refs/heads/{b}")]);
    }
    let places =
        names.iter().cloned().chain(["main", "origin/main", "origin/b0", "v1", "nowhere"].map(String::from));
    let places: Vec<String> = places.collect();
    let mut here = git.local_branches().unwrap();
    here.retain(|b| b != "main");
    let asked: BTreeMap<&String, _> =
        here.iter().map(|b| (b, swallowed_one_by_one(git, b, &places))).collect();
    for branch in &here {
        for (to, other) in &asked[branch] {
            let said = swallowed(git, &store, branch, to).unwrap();
            prop_assert_eq!(&said, other, "{} to {}", branch, to);
        }
        let chain = std::iter::successors(Some(branch.clone()), |b| Some(store.get(b)?.parent.clone()));
        let chain: Vec<String> = chain.collect();
        let whole = chain.iter().all(|b| b == "main" || here.contains(b));
        let refused = chain.windows(2).rev().find_map(|w| Some((&w[0], asked.get(&w[0])?[&w[1]].as_ref()?)));
        let plan = plan::push_stack(git, forge, branch).unwrap();
        let said = plan.blocked.as_ref().map(ToString::to_string).unwrap_or_default();
        match refused {
            Some((b, other)) if whole => {
                prop_assert!(said.contains(&format!("{b} holds {other}'s commits")), "{branch}: {said}");
            }
            Some(_) => {}
            None => prop_assert!(!said.contains(" holds "), "{branch}: {said}"),
        }
    }
    Ok(())
}

fn the_list_says_what_git_says_one_by_one(
    (work, git, forge): (&Path, &Recording, &FakeForge),
) -> Result<(), TestCaseError> {
    for row in rows(git, forge) {
        if let BranchState::Branch { .. } = row.state {
            let asked = places_one_by_one(work, git, &row.branch);
            prop_assert_eq!(&row.destinations, &asked, "{}", &row.branch);
        }
        let store = Store::load(git).unwrap();
        if let Some(on) = store.get(&row.branch) {
            let newest = git.newest(&on.parent);
            let landed = git.is_merged_into(&row.branch, &newest, &on.base).unwrap();
            prop_assert_eq!(row.facts.merged_by_git, landed, "{} on {}", &row.branch, newest);
        }
    }
    Ok(())
}

fn rows(git: &Recording, forge: &FakeForge) -> Vec<BranchInfo> {
    branch_states(git, forge, &Store::load(git).unwrap(), &[]).unwrap()
}

/// Which branches a push of the stack up to `top` sends or opens by its plan, and how many it opens. None where the
/// plan is blocked.
fn planned(git: &Recording, forge: &FakeForge, top: &str) -> Option<(Vec<String>, usize, bool)> {
    let plan = plan::push_stack(git, forge, top).unwrap();
    if plan.blocked.is_some() {
        return None;
    }
    let (mut goes, mut opens) = (BTreeSet::new(), 0);
    for step in &plan.steps {
        if let Some(of) = step.strip_prefix("Push ").and_then(|s| s.strip_suffix(" to origin")) {
            goes.extend(of.split(", ").map(str::to_string));
        } else if let Some((b, _)) =
            step.strip_prefix("Open the pull request from ").and_then(|s| s.split_once(" onto "))
        {
            goes.insert(b.to_string());
            opens += 1;
        }
    }
    Some((goes.into_iter().collect(), opens, plan.notes.iter().any(|n| plan::rewrites(n))))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: (oracle::config().cases / 64).max(16), ..oracle::config() })]

    #[test]
    fn what_is_offered_is_what_works(of in prop::collection::vec(made(), 1..6)) {
        let (_t, work, git, forge) = world(&of);
        let rows = rows(&git, &forge);
        let all: Vec<&BranchInfo> = rows.iter().collect();
        let known: Vec<String> = git.local_branches().unwrap();
        let data = sh(&work, &["for-each-ref", "--format=%(objectname)", "refs/murdock/data"]);
        for row in &rows {
            let offered = offers::targets(&git, &all, &row.branch).unwrap();
            for to in &known {
                let went = retarget(&git, &forge, &row.branch, to, &WentTo::of(row.pr.as_ref()));
                match data.is_empty() {
                    true => sh(&work, &["update-ref", "-d", "refs/murdock/data"]),
                    false => sh(&work, &["update-ref", "refs/murdock/data", &data]),
                };
                if let (Ok(_), Some(pr)) = (&went, row.pr.as_ref()) {
                    forge.update_pr_destination(pr.id, &pr.destination_branch).unwrap();
                }
                if offered.contains(to) {
                    prop_assert!(went.is_ok(), "{} offers {to}, refused: {:#}", row.branch, went.unwrap_err());
                    prop_assert!(row.parent.as_ref() != Some(to), "{} is on {to} now", row.branch);
                } else {
                    let mine = to == "main" || rows.iter().any(|r| r.branch == *to && r.state.mine());
                    let now = row.parent.as_ref() == Some(to);
                    let under = |b: &String| rows.iter().find(|r| r.branch == *b).and_then(|r| r.parent.clone());
                    let on_it = std::iter::successors(Some(to.clone()), under).take(9).any(|b| b == row.branch);
                    prop_assert!(went.is_err() || now || on_it || !mine, "{} could go to {to}: {offered:?}", row.branch);
                }
            }
        }
    }

    #[test]
    fn a_row_says_what_git_says_one_by_one(
        of in prop::collection::vec(kept(), 2..6),
        newer_on_origin: bool,
        shallow in prop::option::weighted(0.3, any::<prop::sample::Index>()),
    ) {
        let (_t, work, git, forge) = kept_world(&of, newer_on_origin, shallow);
        the_list_says_what_git_says_one_by_one((&work, &git, &forge))?;
    }

    #[test]
    fn a_push_is_refused_where_git_says_so_one_by_one(
        of in prop::collection::vec((kept(), (prop::bool::weighted(0.4), prop::bool::weighted(0.15))), 2..6),
        newer_on_origin: bool,
        shallow in prop::option::weighted(0.3, any::<prop::sample::Index>()),
    ) {
        let (of, odd): (Vec<Kept>, Vec<_>) = of.into_iter().unzip();
        let (_t, work, git, forge) = kept_world(&of, newer_on_origin, shallow);
        a_push_is_refused_as_git_says_one_by_one((&work, &git, &forge), &odd)?;
    }

    /// A new pull request is offered only onto what takes it, and onto something wherever there is such a place.
    #[test]
    fn a_new_pull_request_is_offered_where_it_can_go(of in prop::collection::vec(made(), 1..6)) {
        let (_t, work, git, forge) = world(&of);
        let known = git.local_branches().unwrap();
        let data = sh(&work, &["for-each-ref", "--format=%(objectname)", "refs/murdock/data"]);
        for row in rows(&git, &forge).iter().filter(|r| matches!(r.state, BranchState::Branch { .. })) {
            let taken: Vec<&String> = known
                .iter()
                .filter(|to| {
                    let took = track(&git, &row.branch, to).is_ok();
                    match data.is_empty() {
                        true => sh(&work, &["update-ref", "-d", "refs/murdock/data"]),
                        false => sh(&work, &["update-ref", "refs/murdock/data", &data]),
                    };
                    took
                })
                .collect();
            let refused: Vec<_> = row.destinations.iter().filter(|to| !taken.contains(to)).collect();
            prop_assert!(refused.is_empty(), "{} offers {refused:?}", row.branch);
            prop_assert_eq!(row.destinations.is_empty(), taken.is_empty(), "{} could go to {:?}", row.branch, taken);
            prop_assert_eq!(&row.destinations, &destinations(&git, &row.branch).unwrap());
        }
    }

    /// What a push with no argument does with where a pull request goes is what its plan says of it.
    #[test]
    fn a_push_points_a_pull_request_elsewhere_only_where_it_said_so(
        of in prop::collection::vec(prop_oneof![1 => made(), 1 => stacked(), 4 => opened()], 1..5),
        again: bool,
    ) {
        let (_t, work, git, forge) = world(&of);
        let goes = || -> BTreeMap<u64, String> {
            forge.list_open_prs().unwrap().into_iter().map(|p| (p.id, p.destination_branch)).collect()
        };
        for (n, m) in of.iter().enumerate() {
            let branch = format!("b{n}");
            sh(&work, &["checkout", "-q", &branch]);
            let (was, plan) = (goes(), plan::push(&git, &forge, &branch, None).unwrap());
            let asks = asks_nobody(&git);
            let ran = match again {
                true => resubmit(&git, &forge, &branch, false, &asks),
                false => submit_current_branch(&git, &forge, None, false, &asks),
            };
            let now = goes();
            let moved: BTreeSet<String> = was
                .iter()
                .filter(|(id, to)| now[id] != **to)
                .map(|(id, _)| format!("Point #{id} at {}", now[id]))
                .collect();
            let said: BTreeSet<String> = plan.steps.iter().filter(|s| s.starts_with("Point #")).cloned().collect();
            prop_assert!(moved.is_subset(&said), "{branch}: {moved:?}, and the plan was {plan:?}");
            prop_assert!(m.tracked || moved.is_empty(), "{branch} is not tracked: {moved:?}");
            if ran.is_ok_and(|r| r.stopped.is_none()) && plan.blocked.is_none() {
                prop_assert_eq!(moved, said, "{} did not do what it said", branch);
            }
        }
    }

    /// "Push the stack (n)" counts what its plan sends or opens, says whether it forces, and is offered for no push
    /// that is refused.
    #[test]
    fn a_stack_push_counts_what_its_plan_does(of in prop::collection::vec(stacked(), 2..5)) {
        let (_t, _work, git, forge) = world(&of);
        let rows = rows(&git, &forge);
        let all: Vec<&BranchInfo> = rows.iter().collect();
        for row in &rows {
            let Some(push) = offers::stack_push(&all, &row.branch) else { continue };
            let (goes, opens, forced) = planned(&git, &forge, &push.top).unwrap_or_default();
            let mut counted = push.going.clone();
            counted.sort();
            prop_assert_eq!((&counted, push.opens, push.forced), (&goes, opens, forced), "from {}", row.branch);
        }
        // Where the plan up to a branch runs and has more than that branch, it is on offer there.
        for row in rows.iter().filter(|r| r.facts.tracked) {
            let Some((goes, ..)) = planned(&git, &forge, &row.branch) else { continue };
            if goes.iter().any(|b| *b != row.branch) {
                prop_assert!(offers::stack_push(&all, &row.branch).is_some(), "{} sends {goes:?}", row.branch);
            }
        }
        // A host that does not answer: none of what it may have already is said to open.
        let mut away = rows.clone();
        for row in away.iter_mut().filter(|r| r.facts.on_origin) {
            row.pr = None;
            row.facts.pr_not_known = true;
        }
        let known = |b: &String| away.iter().any(|r| r.branch == *b && !r.facts.on_origin);
        let all: Vec<&BranchInfo> = away.iter().collect();
        for push in away.iter().filter_map(|r| offers::stack_push(&all, &r.branch)) {
            prop_assert!(push.opens <= push.going.iter().filter(|b| known(b)).count(), "{push:?}");
        }
    }
}
