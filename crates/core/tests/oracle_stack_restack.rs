//! Law: a restack puts every branch on its parent's tip with exactly its own commits
//! (`stack::restack`).
//!
//! Source: `docs/stacking-model.md` — decision 5 (restack my branches after trunk moves),
//! decision 8 (`base` is the parent commit a branch sits on, the `old_base` of the next
//! rebase), decision 22 (a branch is measured against its parent's newest tip).
//! A branch that lacks what somebody else pushed to it stays, with all on it, and a plan runs only
//! where its branches still are where it read them.
//! Domain: one to four stacked branches of one or two commits each, every branch writing its
//! own file so nothing conflicts; then trunk moving, a branch gaining a commit, a branch's
//! last commit amended under the ones above it, somebody else pushing to a branch on origin from a
//! clone of theirs (it is then ahead of the one here, or beside it), or a restack in between — any mix.
//! Then a restack from any of them, with or without such a push heard of after its plan was read.
//! Reference: what each branch wrote, kept beside the repository: its own files' contents and
//! how many commits it made; whose branches somebody else pushed to; the parent's newest tip by decision
//! 22, asked of git; and for what the plan says, the name in its title and the commits from the old base
//! to the new, looked up after the run.
//! The page leads to another pull request exactly where the plan says to start there (`offers::restacks_from`).
//! Production path: `murdock_core::stack::restack_seen` and its `plan::restack`, run by Sync, Restack and
//! after a merge.
//! Prove it rejects: the amend case — a branch still holding its parent's amended-away commit
//! has one commit too many, which `own_commits` counts. A branch put on the parent here while origin's
//! is ahead is not on its newest tip. Without its pin a plan runs over the late push and changes refs.
//!
//! Law: every commit that a question or a press shows on the host for the first time is one it names, one it calls
//! new was not where it goes before, and a commit it says a pull request takes along is on that one's branch afterwards.
//! Source: `docs/stacking-model.md` decision 22, "list every commit that comes under the branch"; decided
//! 2026-12-23: no question before an action may hide that commits which were never pushed go up with it.
//! Domain: one to four stacked branches, each here alone, on origin too, or with a pull request; trunk moving here or
//! on origin, a branch gaining or amending a commit that is not pushed; then Restack, Sync, Rename or Fold of any of
//! them, as the window and the phone say it and as the command line does, or a sync of all, which asks nothing and
//! says it once it is done.
//! Held apart: Push, whose steps count the new commits; a merge, whose plan `oracle_stack_squash` holds.
//! Reference: the lines that origin's branches ever had, before and after. Each commit writes its title as its line.
//! Production path: `plan::restack` and `update_seen`, `plan::sync_pr` and `sync_pr`, `rename::{plan, run}`,
//! `fold::{plan, run}`, `sync`.
//! Prove it rejects: the plan without its notes, `the_plans_steps_alone_name_no_commit`.

mod oracle;
mod support;

use murdock_core::forge::fake::opens;
use std::collections::BTreeSet;

use murdock_core::config::SyncHow;
use murdock_core::forge::Forge;
use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::stack::{
    Restacked, Store, branch_states, fold, offers, plan, rename, restack, restack_seen, sync, sync_pr, track,
    update_seen,
};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone)]
enum Move {
    Trunk,
    Grow(usize),
    Amend(usize),
    Theirs(usize),
    Restack,
}

fn moves(n: usize) -> impl Strategy<Value = Vec<Move>> {
    prop::collection::vec(
        prop_oneof![
            Just(Move::Trunk),
            (0..n).prop_map(Move::Grow),
            (0..n).prop_map(Move::Amend),
            (0..n).prop_map(Move::Theirs),
            Just(Move::Restack),
        ],
        1..5,
    )
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 64, ..oracle::config() })]

    #[test]
    fn a_restack_sits_every_branch_on_its_parent_with_its_own_commits(
        (commits, moves) in prop::collection::vec(1..=2usize, 1..=4).prop_flat_map(|c| {
            let n = c.len();
            (Just(c), moves(n))
        }),
        from: prop::sample::Index,
        late in prop::option::weighted(0.3, any::<prop::sample::Index>()),
    ) {
        let (_t, work, git) = repo();
        let names: Vec<String> = (0..commits.len()).map(|j| format!("b{j}")).collect();
        // What each branch's file holds and how many commits it made.
        let mut wrote: Vec<(String, usize)> = vec![(String::new(), 0); commits.len()];
        for (j, &k) in commits.iter().enumerate() {
            sh(&work, &["checkout", "-q", "-b", &names[j]]);
            for c in 0..k {
                wrote[j].0.push_str(&format!("b{j} commit {c}\n"));
                commit(&work, &format!("{}.txt", names[j]), &wrote[j].0, &format!("b{j}: {c}"));
                wrote[j].1 += 1;
            }
            track(&git, &names[j], if j == 0 { "main" } else { &names[j - 1] }).unwrap();
            sh(&work, &["push", "-q", "origin", &names[j]]);
        }
        let other = work.parent().unwrap().join("other");
        sh(work.parent().unwrap(), &["clone", "-q", "origin.git", "other"]);
        let they_push = |j: usize, i: usize| {
            sh(&other, &["fetch", "-q"]);
            sh(&other, &["checkout", "-q", "--detach", &format!("origin/{}", names[j])]);
            commit(&other, &format!("theirs-{i}.txt"), "theirs\n", &format!("b{j}: theirs {i}"));
            sh(&other, &["push", "-q", "origin", &format!("HEAD:refs/heads/{}", names[j])]);
            sh(&work, &["fetch", "-q"]);
        };
        // The branches with a commit of theirs on origin, which nobody here pulls.
        let mut lacks = vec![false; names.len()];
        for (i, m) in moves.iter().enumerate() {
            match *m {
                Move::Trunk => {
                    sh(&work, &["checkout", "-q", "main"]);
                    commit(&work, "main.txt", &format!("trunk {i}\n"), &format!("main: {i}"));
                }
                Move::Grow(j) => {
                    sh(&work, &["checkout", "-q", &names[j]]);
                    wrote[j].0.push_str(&format!("b{j} grew {i}\n"));
                    commit(&work, &format!("{}.txt", names[j]), &wrote[j].0, &format!("b{j}: grew {i}"));
                    wrote[j].1 += 1;
                }
                Move::Amend(j) => {
                    sh(&work, &["checkout", "-q", &names[j]]);
                    wrote[j].0.push_str(&format!("b{j} amended {i}\n"));
                    std::fs::write(work.join(format!("{}.txt", names[j])), &wrote[j].0).unwrap();
                    sh(&work, &["commit", "-q", "-a", "--amend", "--no-edit"]);
                }
                Move::Theirs(j) => {
                    they_push(j, i);
                    lacks[j] = true;
                }
                Move::Restack => {
                    sh(&work, &["checkout", "-q", "main"]);
                    let result = restack(&git, &names[0]).unwrap();
                    let whole = matches!(result, Restacked::Done(_));
                    prop_assert_eq!(whole, !lacks.contains(&true), "{:?}", result);
                }
            }
        }
        sh(&work, &["checkout", "-q", "main"]);
        // Asked from `from`: what stays is the first that lacks something, with all above it.
        let from = from.index(names.len());
        let stays = (from..names.len()).find(|&j| lacks[j]).unwrap_or(names.len());

        let on_origin = || sh(&work, &["for-each-ref", "refs/remotes"]);
        let bases = || -> Vec<String> {
            let store = Store::load(&git).unwrap();
            names.iter().map(|b| store.get(b).unwrap().base.clone()).collect()
        };
        let planned = plan::restack(&git, &FakeForge::new(ProviderKind::Bitbucket), &names[from]).unwrap();
        let said = |why: &str| why.contains(&format!("Pull b{stays} first")) && why.contains("theirs");
        prop_assert_eq!(planned.blocked.is_some(), stays == from, "{:?}", planned);
        if stays < names.len() {
            prop_assert!(planned.blocked.iter().chain(&planned.notes).any(|w| said(w)), "{planned:?}");
        }
        if planned.blocked.is_none() {
            // The page leads to where the plan says to start, or offers the restack.
            let host = FakeForge::new(ProviderKind::Bitbucket);
            for (j, b) in names.iter().enumerate() {
                let onto = if j == 0 { "main" } else { &names[j - 1] };
                host.create_pr(&opens(b, onto)).unwrap();
            }
            let rows = branch_states(&git, &host, &Store::load(&git).unwrap(), &[]).unwrap();
            let rows: Vec<_> = rows.iter().collect();
            let leads = offers::restacks_from(&rows, &names[from]).map(|i| i.branch.as_str());
            let says = planned.notes.iter().find(|n| n.ends_with("start from there")).and_then(|n| n.split(',').next());
            prop_assert_eq!(leads, says, "{:?}", planned.notes);
        }
        let seen = planned.pin.clone().filter(|_| planned.blocked.is_none());
        if let (Some(late), Some(seen)) = (late, &seen) {
            they_push(late.index(names.len()), 99);
            let (was, bases_were) = (heads(&work), bases());
            let refused = restack_seen(&git, None, &names[from], seen).unwrap_err();
            prop_assert!(refused.is::<plan::Moved>(), "{refused:#}");
            prop_assert_eq!((heads(&work), bases()), (was, bases_were), "refused, and something moved");
            return Ok(());
        }
        let (theirs, were, stood) = (on_origin(), bases(), heads(&work));
        let result = match &seen {
            Some(seen) => restack_seen(&git, None, &names[from], seen).unwrap().0,
            None => restack(&git, &names[from]).unwrap(),
        };
        prop_assert_eq!(matches!(result, Restacked::Done(_)), stays == names.len(), "{:?}", result);
        prop_assert_eq!(on_origin(), theirs, "a restack sends nothing");
        for (j, b) in names.iter().enumerate().filter(|(j, _)| *j < from || *j >= stays) {
            let at = |heads: &str| heads.lines().find(|l| l.contains(&format!("/{b} "))).map(str::to_string);
            prop_assert_eq!(at(&heads(&work)), at(&stood), "b{} is not this restack's to move", j);
        }
        for (j, ((b, was), now)) in names.iter().zip(&were).zip(bases()).enumerate() {
            let says = match j {
                0 => format!("Replay the commits from {b} on top of "),
                _ => format!("Rebase {b} onto "),
            };
            let onto = planned.steps.iter().find_map(|s| s.strip_prefix(&says));
            prop_assert_eq!(onto.is_some(), *was != now, "{}: {:?}", b, planned.steps);
            if let Some(onto) = onto {
                prop_assert_eq!(&sh(&work, &["rev-parse", onto]), &now, "{} went where {} is not", b, onto);
                // What came under it that is not from the parent here is said, all of it.
                let came = sh(&work, &["rev-list", "--count", &format!("{was}..{now}")]);
                let note = format!("{b} gets {came} commit");
                let noted = planned.notes.iter().any(|n| n.starts_with(&note) && n.contains(onto));
                prop_assert_eq!(noted, onto.starts_with("origin/") && came != "0", "{}", planned.notes.join("; "));
            }
        }
        let store = Store::load(&git).unwrap();
        for (j, b) in names.iter().enumerate().take(stays).skip(from) {
            let mut parent = if j == 0 { "main".to_string() } else { names[j - 1].clone() };
            // Origin's where it has all of the one here and more.
            let origins = format!("origin/{parent}");
            let tips = [&parent, &origins].map(|b| sh(&work, &["rev-parse", b]));
            if tips[0] != tips[1] && sh(&work, &["merge-base", &parent, &origins]) == tips[0] {
                parent = origins;
            }
            let parent_tip = sh(&work, &["rev-parse", &parent]);
            prop_assert!(git.is_ancestor(&parent_tip, b), "{b} not on {parent}");
            prop_assert_eq!(&store.get(b).unwrap().base, &parent_tip, "{}'s base", b);
            let own: usize = sh(&work, &["rev-list", "--count", &format!("{parent}..{b}")]).parse().unwrap();
            prop_assert_eq!(own, wrote[j].1, "{}'s own commits", b);
            prop_assert_eq!(file_at(&work, b, &format!("{b}.txt")), wrote[j].0.trim_end(), "{}'s file", b);
        }
    }
}

/// The lines each commit on a branch adds, by its title.
fn adds(at: &std::path::Path) -> BTreeSet<(String, String)> {
    let log = sh(at, &["log", "--format=%x00%s%x01", "-p", "--unified=0", "--branches"]);
    let mut all = BTreeSet::new();
    for (subject, diff) in log.split('\0').filter_map(|c| c.split_once('\u{1}')) {
        let lines = diff.lines().filter(|l| !l.starts_with("+++")).filter_map(|l| l.strip_prefix('+'));
        all.extend(lines.map(|l| (subject.to_string(), l.to_string())));
    }
    all
}

/// What a note names: whether it calls that new, to what it goes, and the titles, with how many more it counts.
fn names(note: &str) -> Option<(bool, &str, Vec<&str>, usize)> {
    let (to, rest) = note.split_once(" gets your new commit").or_else(|| note.split_once(" takes along "))?;
    let (_, said) = rest.split_once(": ")?;
    let said = said.split(". Push ").next()?.trim_end_matches('.');
    let (more, titles): (Vec<&str>, Vec<&str>) = said.split(" · ").partition(|s| s.starts_with("and "));
    let more = more.iter().map(|m| m.split(' ').nth(1).unwrap().parse::<usize>().unwrap()).sum();
    Some((note.contains(" gets your new commit"), to, titles, more))
}

/// Which of the `new` lines `notes` names no commit of: none it spells out, nor one it only counts ("and 2 more").
/// `here` has the commits that brought them.
fn unnamed(notes: &[String], here: &BTreeSet<(String, String)>, new: &BTreeSet<&str>) -> Vec<String> {
    let said: Vec<_> = notes.iter().filter_map(|n| names(n)).collect();
    let spelled = |title: &str| said.iter().any(|(_, _, titles, _)| titles.contains(&title));
    let of =
        |line: &&str| -> Vec<&str> { here.iter().filter(|(_, l)| l == line).map(|(t, _)| &**t).collect() };
    let left: BTreeSet<Vec<&str>> = new.iter().map(of).filter(|of| !of.iter().any(|t| spelled(t))).collect();
    let counted: usize = said.iter().map(|(.., more)| more).sum();
    if left.len() > counted { left.into_iter().map(|t| t.join(" or ")).collect() } else { Vec::new() }
}

#[test]
fn the_plans_steps_alone_name_no_commit() {
    let steps = ["Rebase b1 onto b0".to_string(), "Push b1 to origin".to_string()];
    let here = ["x", "y", "b0: grew 1"].map(|t| (t.to_string(), t.to_string())).into();
    let grew = ["b0: grew 1"].into();
    assert_eq!(unnamed(&steps, &here, &grew), ["b0: grew 1"]);
    let says =
        |what: &str| [format!("#1 takes along 4 commits of b0 that are not pushed: {what}. Push b0 first")];
    assert!(unnamed(&says("b0: grew 1"), &here, &grew).is_empty());
    assert!(unnamed(&says("a · b · c · and 1 more"), &here, &grew).is_empty());
    let two = unnamed(&says("a · b · c · and 1 more"), &here, &["x", "y"].into());
    assert_eq!(two, ["x", "y"], "one is counted, two went up");
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Asked {
    Restack,
    Sync(SyncHow),
    Rename,
    Fold,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum At {
    Here,
    Origin,
    Pr,
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 96, ..oracle::config() })]

    #[test]
    fn nothing_shows_the_host_a_commit_that_it_does_not_name(
        at in prop::collection::vec(prop_oneof![1 => Just(At::Here), 1 => Just(At::Origin), 4 => Just(At::Pr)], 1..=4),
        moves in prop::collection::vec((0..4u8, any::<prop::sample::Index>()), 1..5),
        from: prop::sample::Index,
        asked in prop_oneof![
            2 => Just(Asked::Restack),
            1 => Just(Asked::Sync(SyncHow::Rebase)),
            1 => Just(Asked::Sync(SyncHow::Merge)),
            3 => Just(Asked::Rename),
            3 => Just(Asked::Fold),
            1 => Just(Asked::All),
        ],
    ) {
        let (t, work, git) = repo();
        let origin = t.path().join("origin.git");
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        forge.moves_refs(&origin);
        let branches: Vec<String> = (0..at.len()).map(|j| format!("b{j}")).collect();
        for (j, at) in at.iter().enumerate() {
            let parent = if j == 0 { "main" } else { &branches[j - 1] };
            sh(&work, &["checkout", "-q", "-b", &branches[j]]);
            commit(&work, &format!("b{j}.txt"), &format!("b{j}: own\n"), &format!("b{j}: own"));
            track(&git, &branches[j], parent).unwrap();
            if *at != At::Here {
                sh(&work, &["push", "-q", "origin", &branches[j]]);
            }
            if *at == At::Pr {
                forge.create_pr(&opens(&branches[j], parent)).unwrap();
            }
        }
        for (i, (kind, at)) in moves.iter().enumerate() {
            let b = &branches[at.index(branches.len())];
            sh(&work, &["checkout", "-q", if *kind < 2 { "main" } else { b }]);
            let (file, title) = match kind {
                0 | 1 => ("main.txt".to_string(), format!("main: {i}")),
                2 => (format!("{b}-{i}.txt"), format!("{b}: grew {i}")),
                _ => (format!("{b}.txt"), format!("{b}: amended {i}")),
            };
            if *kind == 3 {
                std::fs::write(work.join(file), format!("{title}\n")).unwrap();
                sh(&work, &["commit", "-q", "-a", "--amend", "-m", &title]);
            } else {
                commit(&work, &file, &format!("{title}\n"), &title);
            }
            if *kind == 1 {
                sh(&work, &["push", "-q", "origin", "main"]);
            }
        }
        sh(&work, &["checkout", "-q", "main"]);
        let from = from.index(branches.len());
        let branch = &branches[from];
        if matches!(asked, Asked::Sync(_)) && at[from] == At::Pr {
            // One syncs where what it sits on has moved.
            let under = if from == 0 { "main" } else { &branches[from - 1] };
            sh(&work, &["checkout", "-q", under]);
            let title = format!("{under}: moved");
            commit(&work, "moved.txt", &format!("{title}\n"), &title);
            sh(&work, &["checkout", "-q", "main"]);
        }
        let asked = match asked {
            Asked::Sync(_) if at[from] != At::Pr => Asked::Restack,
            Asked::Fold if from == 0 => Asked::Rename,
            asked => asked,
        };
        if asked == Asked::Fold {
            // One folds only where it sits on what is under it.
            restack(&git, &branches[0]).unwrap();
        }
        for b in branches.iter().zip(&at).filter(|(_, at)| **at == At::Pr).map(|(b, _)| b) {
            forge.set_source_commit(b, &sh(&origin, &["rev-parse", b]));
        }
        let (here, before) = (adds(&work), adds(&origin));
        let titles = |b: &str| sh(&origin, &["log", "--format=%s", b]);
        let had: Vec<String> =
            branches.iter().zip(&at).map(|(b, at)| if *at == At::Here { String::new() } else { titles(b) }).collect();
        let child_has = sh(&work, &["rev-parse", &format!("{branch}^{{tree}}")]);
        // As a person is told it, and an agent.
        let (said, ran) = match asked {
            Asked::Restack | Asked::Sync(_) => {
                let planned = match asked {
                    Asked::Sync(how) => plan::sync_pr(&git, &forge, branch, how),
                    _ => plan::restack(&git, &forge, branch),
                }.unwrap();
                prop_assert!(planned.blocked.is_none(), "{:?}", planned);
                let ran = match asked {
                    Asked::Sync(how) => sync_pr(&git, &forge, branch, how, planned.pin.as_ref()),
                    _ => update_seen(&git, &forge, branch, planned.pin.as_ref()),
                };
                (vec![planned.notes], ran.unwrap())
            }
            Asked::Rename => {
                let Ok(planned) = rename::plan(&git, Some(&forge), branch, "new") else {
                    prop_assert_eq!(adds(&origin), before, "refused, and something went up");
                    return Ok(());
                };
                let said = vec![planned.plain(), planned.steps()];
                (said, rename::run(&git, Some(&forge), &planned, true).unwrap())
            }
            Asked::Fold => {
                // No host points one at a branch that origin does not have.
                let j = from + 1;
                if at[from - 1] == At::Here && at.get(j) == Some(&At::Pr) {
                    let (all, id) = (heads(&work), forge.pr(&branches[j]).id);
                    let e = fold::plan(&git, &forge, branch).unwrap_err().to_string();
                    let under = &branches[from - 1];
                    let says = format!("#{id} would go to {under}, which is not on origin. Push {under} first");
                    prop_assert!(e.ends_with(&says), "{}", e);
                    prop_assert_eq!((heads(&work), adds(&origin)), (all, before), "refused, and something moved");
                    return Ok(());
                }
                let planned = fold::plan(&git, &forge, branch).unwrap();
                let said = vec![planned.plain(), planned.costs()];
                (said, fold::run(&git, &forge, &planned, None).unwrap())
            }
            Asked::All => {
                let ran = sync(&git, &forge).unwrap();
                (vec![ran.lines()], ran)
            }
        };
        // A parent that amended what the branch has conflicts where it is merged in, and nothing goes up.
        prop_assert!(ran.stopped.is_none() || asked == Asked::Sync(SyncHow::Merge), "{:?}", ran);
        if asked == Asked::Fold {
            // The titles alone would be there without the code.
            let into = format!("{}^{{tree}}", branches[from - 1]);
            prop_assert_eq!(sh(&work, &["rev-parse", &into]), child_has.clone(), "the parent has other files");
            if at[from - 1] == At::Pr {
                prop_assert_eq!(sh(&origin, &["rev-parse", &into]), child_has, "and on origin");
            }
        }
        let lines = |of: &BTreeSet<(String, String)>| of.iter().map(|(_, l)| l.clone()).collect::<BTreeSet<_>>();
        let (was, now) = (lines(&before), lines(&adds(&origin)));
        let new: BTreeSet<&str> = now.difference(&was).map(String::as_str).collect();
        for said in &said {
            let left = unnamed(said, &here, &new);
            prop_assert!(left.is_empty(), "{:?} is not in {:?}", left, said);
            for (own, to, titles, _) in said.iter().filter_map(|n| names(n)).filter(|_| ran.stopped.is_none()) {
                let on = match to.strip_prefix('#') {
                    Some(id) => forge.get_pr(id.parse().unwrap()).unwrap().source_branch,
                    None => "new".into(),
                };
                let mut there = sh(&origin, &["log", "-p", "--format=%s", &on]);
                // A fold into a parent of one commit names the child's in the text of that one, also one whose every
                // line a later one wrote over. It goes along under what sits on it.
                if asked == Asked::Fold {
                    let folded = sh(&work, &["rev-parse", &branches[from - 1]]);
                    if sh(&origin, &["rev-list", &on]).contains(&folded) {
                        there += &sh(&origin, &["log", "-1", "--format=%B", &folded]);
                    }
                }
                let had = &had[branches.iter().position(|b| *b == on).unwrap_or(from)];
                for title in titles {
                    prop_assert!(there.contains(title), "{} is not on {}: {:?}", title, on, said);
                    prop_assert!(!own || !had.lines().any(|t| t == title), "{} is not new to {}: {:?}", title, on, said);
                }
            }
        }
    }
}
