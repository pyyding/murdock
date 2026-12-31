//! Law: whatever branches are deleted outside the app, the list reads and holds every other row, and a branch that sat
//! on one of them says so, counts only what is its own, and can be put on another without losing a commit.
//!
//! Source: `docs/stacking-model.md` 34, 2026-12-26.
//! Domain: up to five branches of one commit, each cut from trunk or from any before it, tracked where it was cut or
//! not at all, given its commit before or after others were cut from it, amended after that or not, taken along to an
//! amended parent by a rebase by hand or not, pushed or not, with an open pull request or none, landed
//! on trunk by a merge or a squash or not; then any of them deleted here, on origin, or both.
//! Reference: the generated shape: what each was cut from, and what was deleted.
//! Production path: every read over the branches (`stack::branch_states`, `in_flight`, `local_prs`, `stack_of`), the
//! sync, and "Put on" (`stack::put_on`, with its plan).
//! Prove it rejects: before, `in_flight` failed on the first branch whose parent was gone, so the smallest case (one
//! branch on another, and that one deleted) had no list at all; `a_list_that_drops_a_row_is_noticed` breaks the answer.
//! "Landed" was said of a parent that landed nowhere, after a rebase by hand and of one the branch had nothing of
//! (2026-12-27): `false_word` finds both.
//!
//! Law 2: the record of one that merged and is not here goes with the next sync or tidy exactly when nothing sits on it
//! but such records. Before, each sync named it again.
//!
//! Law 3: the sync after a merge names, of what merged without being shown with it, exactly what is over or under
//! something that was shown, and leaves all that was not shown as it is.
//! Source: `docs/stack-merge.md`. Reference: the generated shape. Held apart: one whose commits a child took in.
//! Around it: the cast of `world/cast.rs`, who push, delete, retarget and commit before and in the middle of it, and
//! what lies in the clone from before; `world/judge.rs` holds what came of it and what is said.
//! Prove it rejects: read after the bases were let go of, or without a parent that is not tracked, some go unnamed.
//! A merged branch deleted with the only copy of its work, and git's own words for a deleted one, each fail the
//! judges.

mod oracle;
mod support;
mod world;

use murdock_core::forge::fake::opens;
use murdock_core::forge::{Forge, PrState, ProviderKind, fake::FakeForge};
use murdock_core::git::journal::Recording;
use murdock_core::stack::{
    self, BranchInfo, BranchState, Page, Store, branch_states, deed::Deed, in_flight, plan, track,
};
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use support::*;
use world::campaign::{Judged, campaign, holds};
use world::cast::When;
use world::{Cast, cast};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Landed {
    No,
    Merged,
    Squashed,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Deleted {
    No,
    Here,
    Origin,
    Both,
}

#[derive(Debug, Clone)]
struct Made {
    /// Counted back from it; nothing that far back is trunk.
    onto: usize,
    tracked: bool,
    /// It gets its commit only once the others are cut.
    late: bool,
    amended: bool,
    /// Rebased with git onto what its parent is by then.
    by_hand: bool,
    pushed: bool,
    open: bool,
    landed: Landed,
    /// The host merged it into what it sits on, after that one landed or not.
    into: bool,
    deleted: Deleted,
}

fn made() -> impl Strategy<Value = Made> {
    let onto = prop_oneof![5 => Just(1usize), 1 => Just(2), 1 => Just(3), 1 => Just(0)];
    let landed = prop_oneof![6 => Just(Landed::No), 1 => Just(Landed::Merged), 1 => Just(Landed::Squashed)];
    let deleted = prop_oneof![
        5 => Just(Deleted::No), 1 => Just(Deleted::Here), 1 => Just(Deleted::Origin), 4 => Just(Deleted::Both)
    ];
    let (often, seldom) = (prop::bool::weighted(0.9), prop::bool::weighted(0.15));
    let into = prop::bool::weighted(0.2);
    let by_hand = (seldom, prop::bool::weighted(0.25), prop::bool::weighted(0.4));
    (onto, often, by_hand, any::<bool>(), prop::bool::weighted(0.4), landed, into, deleted).prop_map(
        |(onto, tracked, (late, amended, by_hand), pushed, open, landed, into, deleted)| Made {
            onto,
            tracked,
            late,
            amended,
            by_hand,
            pushed,
            open,
            landed,
            into,
            deleted,
        },
    )
}

/// One of the branches a merge finds.
#[derive(Debug, Clone)]
struct Joins {
    /// Counted back from it; nothing that far back is trunk.
    onto: usize,
    /// The merge was shown with it.
    shown: bool,
    merged: bool,
    /// The host protects it.
    base: bool,
}

fn joins() -> impl Strategy<Value = Joins> {
    let onto = prop_oneof![4 => Just(1usize), 1 => Just(2), 2 => Just(0)];
    (onto, any::<bool>(), prop::bool::weighted(0.6), prop::bool::weighted(0.3))
        .prop_map(|(onto, shown, merged, base)| Joins { onto, shown, merged, base })
}

fn name(n: usize) -> String {
    format!("b{n}")
}

fn under(of: &[Made], n: usize) -> String {
    match of[n].onto {
        0 => "main".to_string(),
        back => n.checked_sub(back).map_or("main".into(), name),
    }
}

/// What `n` was cut from, down to trunk.
fn below(of: &[Made], n: usize) -> Vec<usize> {
    let next = |&n: &usize| (of[n].onto > 0).then(|| n.checked_sub(of[n].onto)).flatten();
    std::iter::successors(Some(n), next).skip(1).collect()
}

struct Built {
    _dir: tempfile::TempDir,
    work: PathBuf,
    git: Recording,
    forge: FakeForge,
}

fn built(of: &[Made]) -> Built {
    let (dir, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    for (n, m) in of.iter().enumerate() {
        sh(&work, &["checkout", "-q", "-b", &name(n), &under(of, n)]);
        if !m.late {
            adds(&work, &name(n));
        }
        if m.tracked {
            track(&git, &name(n), &under(of, n)).unwrap();
            stack::set_pr_text(&git, &name(n), &under(of, n), stack::PrField::Title, &titled(n)).unwrap();
        }
    }
    let cut: Vec<String> = (0..of.len()).map(|n| sh(&work, &["rev-parse", &name(n)])).collect();
    for (n, m) in of.iter().enumerate() {
        if m.late {
            sh(&work, &["checkout", "-q", &name(n)]);
            adds(&work, &name(n));
        }
        if m.amended {
            amends(&work, &name(n), "said better");
        }
        if let Some(low) = below(of, n).first().filter(|_| m.by_hand) {
            sh(&work, &["rebase", "-q", "--onto", &name(*low), &cut[*low], &name(n)]);
        }
        if m.pushed {
            sh(&work, &["push", "-q", "origin", &name(n)]);
        }
        if m.pushed && m.open {
            let onto = under(of, n);
            let to = if onto == "main" || of[n - of[n].onto].pushed { onto } else { "main".into() };
            forge.create_pr(&opens(&name(n), &to)).unwrap();
            forge.set_source_commit(&name(n), &sh(&work, &["rev-parse", &name(n)]));
        }
    }
    sh(&work, &["checkout", "-q", "main"]);
    for (n, m) in of.iter().enumerate() {
        let landed = match m.landed {
            Landed::No => continue,
            Landed::Merged => git_ok(&work, &["merge", "-q", "--no-edit", &name(n)]),
            Landed::Squashed => {
                git_ok(&work, &["merge", "-q", "--squash", &name(n)])
                    && git_ok(&work, &["commit", "-q", "-m", &format!("{} as one", name(n))])
            }
        };
        if !landed {
            sh(&work, &["reset", "-q", "--hard"]);
        } else if m.pushed && m.open {
            forge.set_state(&name(n), PrState::Merged);
            forge.set_merge_commit(&name(n), &sh(&work, &["rev-parse", "HEAD"]));
        }
    }
    sh(&work, &["push", "-q", "origin", "main"]);
    for (n, m) in
        of.iter().enumerate().filter(|(_, m)| m.into && m.pushed && m.open && m.landed == Landed::No)
    {
        if m.onto > 0 && m.onto <= n && of[n - m.onto].pushed {
            forge.set_state(&name(n), PrState::Merged);
        }
    }
    Built { _dir: dir, work, git, forge }
}

fn titled(n: usize) -> String {
    format!("What {} is", name(n))
}

impl Built {
    /// Deletes what `of` says, as a person or the host does it: nothing here is told.
    fn deletes(&self, of: &[Made]) {
        for (n, m) in of.iter().enumerate() {
            if matches!(m.deleted, Deleted::Here | Deleted::Both) {
                sh(&self.work, &["branch", "-q", "-D", &name(n)]);
            }
            if m.pushed && matches!(m.deleted, Deleted::Origin | Deleted::Both) {
                sh(&self.work, &["push", "-q", "origin", &format!(":{}", name(n))]);
            }
        }
    }

    fn rows(&self) -> anyhow::Result<Vec<BranchInfo>> {
        let store = Store::load(&self.git)?;
        let rows = branch_states(&self.git, &self.forge, &store, &[])?;
        let listed = in_flight(&self.git, &self.forge, &store, &[], Page::first())?.rows;
        let all: BTreeSet<_> = rows.iter().map(|r| &r.branch).collect();
        anyhow::ensure!(
            listed.iter().all(|r| all.contains(&r.branch)),
            "In flight has what the rows have not"
        );
        Ok(rows)
    }

    fn there(&self, branch: &str) -> bool {
        ["heads", "remotes/origin"]
            .iter()
            .any(|at| git_ok(&self.work, &["show-ref", "-q", "--verify", &format!("refs/{at}/{branch}")]))
    }

    fn here(&self) -> BTreeMap<String, String> {
        tips(&self.work)
    }

    fn files(&self, branch: &str) -> BTreeSet<String> {
        sh(&self.work, &["ls-tree", "-r", "--name-only", branch]).lines().map(str::to_string).collect()
    }
}

/// Why the word that what `n` was built on is in `onto` is false, if it is: by the files, of which each branch adds one.
/// A later commit of its parent that a rebase by hand took in counts as its own: no record tells them apart.
fn false_word(of: &[Made], n: usize, has: &BTreeSet<String>, onto: &BTreeSet<String>) -> Option<String> {
    let then = below(of, n).into_iter().filter(|&b| !of[b].late);
    let under: Vec<String> = then.map(name).filter(|b| has.contains(b)).collect();
    let less: Vec<&String> = under.iter().filter(|b| !onto.contains(*b)).collect();
    match (under.is_empty(), less.is_empty()) {
        (true, _) => Some("it was built on nothing but trunk".into()),
        (_, false) => Some(format!("{less:?} are not there")),
        _ => None,
    }
}

/// The branches of `before` that are still here and are not in `after`.
fn lost(before: &BTreeSet<String>, after: &[BranchInfo], here: &BTreeMap<String, String>) -> Vec<String> {
    let has = |b: &String| after.iter().any(|r| r.branch == *b);
    before.iter().filter(|b| here.contains_key(*b) && !has(b)).cloned().collect()
}

fn names(rows: &[BranchInfo]) -> BTreeSet<String> {
    rows.iter().map(|r| r.branch.clone()).collect()
}

/// What a merge finds, and whether the lowest is one that nobody tracked.
type Merge = (Vec<Joins>, bool);

fn merges() -> BoxedStrategy<(Merge, Cast)> {
    ((prop::collection::vec(joins(), 2..6), any::<bool>()), cast()).boxed()
}

/// `just others`.
#[test]
fn others_around_what_a_merge_leaves() {
    campaign(merges, |(c, others)| after_a_merge(c, &others));
}

fn after_a_merge((of, untracked): Merge, others: &Cast) -> Judged {
    let w = world::World::new(ProviderKind::Bitbucket);
    let (work, git, forge) = (&w.work, &w.git, &*w.forge);
    let onto = |n: usize| match of[n].onto {
        0 => "main".to_string(),
        back => n.checked_sub(back).map_or("main".into(), name),
    };
    // A branch that nobody tracked and that has no pull request, as a release may be.
    let tracked = |n: usize| n > 0 || !untracked;
    for n in 0..of.len() {
        sh(work, &["checkout", "-q", "-b", &name(n), &onto(n)]);
        adds(work, &name(n));
        sh(work, &["push", "-q", "origin", &name(n)]);
        if tracked(n) {
            track(git, &name(n), &onto(n)).unwrap();
            let pr = forge.create_pr(&opens(&name(n), &onto(n))).unwrap();
            forge.set_head(pr.id, &sh(work, &["rev-parse", &name(n)]));
        }
    }
    sh(work, &["checkout", "-q", "main"]);
    let bases: Vec<String> = (0..of.len()).filter(|n| of[*n].base).map(name).collect();
    forge.set_shared(&bases.iter().map(String::as_str).collect::<Vec<_>>());
    let all: Vec<String> = (0..of.len()).filter(|n| tracked(*n)).map(name).collect();
    let scene = others.on(&w, &all);
    let again = |agreed: &[Deed]| stack::sync_agreed(git, forge, agreed);
    scene.half_done(|| again(&[]))?;
    scene.now(When::BeforePlan);
    let mut agreed = stack::effect::Agreed::standing(git, forge, None).unwrap();
    agreed.tips.retain(|b, _| (0..of.len()).any(|n| of[n].shown && name(n) == *b));
    for n in (0..of.len()).filter(|n| of[*n].merged && tracked(*n)) {
        forge.set_state(&name(n), PrState::Merged);
    }
    let before = tips(work);
    let below = |n: usize| {
        let next = |n: &usize| (of[*n].onto > 0).then(|| n.checked_sub(of[*n].onto)).flatten();
        std::iter::successors(next(&n), next).collect::<Vec<_>>()
    };

    scene.now(When::BeforePress);
    scene.now(When::BeforeClean);
    scene.starts();
    let said = scene.during(|| stack::sync_after_merge(git, forge, &agreed, true)).unwrap();
    let is_under =
        |a: &str, b: &str| (0..of.len()).any(|n| name(n) == b && below(n).into_iter().any(|b| name(b) == a));
    let (after, store) = (tips(work), Store::load(git).unwrap());
    for n in (0..of.len()).filter(|n| !of[*n].shown && !scene.touched(&name(*n), is_under)) {
        let kin = below(n).into_iter().any(|b| of[b].shown)
            || (0..of.len()).any(|a| of[a].shown && below(a).contains(&n));
        let named = said.left.iter().any(|l| l.branch == name(n) && l.cleans);
        prop_assert_eq!(named, of[n].merged && tracked(n) && kin, "{}: {:?}", name(n), said.lines());
        prop_assert_eq!(after.get(&name(n)), before.get(&name(n)), "{} moved", name(n));
        prop_assert_eq!(store.is_tracked(&name(n)), tracked(n), "{}", name(n));
    }
    Ok(scene.judge((&said, false), &again))
}

#[test]
fn a_list_that_drops_a_row_is_noticed() {
    let of: Vec<Made> = (0..3)
        .map(|n| Made {
            onto: 1,
            tracked: true,
            late: false,
            amended: false,
            by_hand: false,
            pushed: false,
            open: false,
            landed: Landed::No,
            into: false,
            deleted: if n == 0 { Deleted::Both } else { Deleted::No },
        })
        .collect();
    let w = built(&of);
    let before = names(&w.rows().unwrap());
    w.deletes(&of);
    let mut after = w.rows().unwrap();
    assert_eq!(lost(&before, &after, &w.here()), Vec::<String>::new());
    assert!(matches!(&after.iter().find(|r| r.branch == "b1").unwrap().state,
        BranchState::ParentGone { parent, onto } if parent == "b0" && onto == "main"));
    after.retain(|r| r.branch != "b1");
    assert_eq!(lost(&before, &after, &w.here()), ["b1"]);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: (oracle::config().cases / 32).max(16), ..oracle::config() })]

    #[test]
    fn the_list_reads_and_holds_every_other_row(of in prop::collection::vec(made(), 1..6)) {
        let w = built(&of);
        let before = w.rows().unwrap();
        w.deletes(&of);
        let after = w.rows();
        prop_assert!(after.is_ok(), "the list does not read: {:#}", after.unwrap_err());
        let after = after.unwrap();
        let left = lost(&names(&before), &after, &w.here());
        prop_assert!(left.is_empty(), "{left:?} have no row any more");

        let store = Store::load(&w.git).unwrap();
        stack::local_prs(&w.git, &w.forge, &store).unwrap();
        for (n, m) in of.iter().enumerate().filter(|(n, m)| m.tracked && w.here().contains_key(&name(*n))) {
            let row = after.iter().find(|r| r.branch == name(n));
            prop_assert!(row.is_some(), "{} is tracked and has no row", name(n));
            let row = row.unwrap();
            let gone = !w.there(&under(&of, n));
            let says = row.facts.parent_gone.as_ref();
            prop_assert_eq!(says.map(|g| g.parent.clone()), gone.then(|| under(&of, n)), "{}", name(n));
            if let Some(gone) = says.filter(|g| g.landed) {
                let why = false_word(&of, n, &w.files(&name(n)), &w.files(&w.git.newest(&gone.onto)));
                // The host can say it of one that this had nothing of.
                let by_host = below(&of, n).iter().any(|&b| of[b].landed != Landed::No && of[b].pushed && of[b].open);
                let why = why.filter(|w| !by_host || !w.contains("nothing but trunk"));
                prop_assert!(why.is_none(), "{} is said to have landed on {}: {why:?}", name(n), gone.onto);
            }
            // From another cut than the recorded one, all of it counts as its own.
            if matches!(row.state, BranchState::ParentGone { .. }) && !m.amended && !m.by_hand {
                prop_assert_eq!(row.facts.commits, 1, "{} has one commit of its own", name(n));
            }
            for entry in stack::stack_of(&w.git, &store, &name(n)).unwrap() {
                prop_assert!(w.there(&entry.branch), "the stack of {} has {}", name(n), entry.branch);
            }
            // Of one that nothing was deleted around, the row is the same.
            let kin = |b: usize| below(&of, n).contains(&b) || below(&of, b).contains(&n);
            if of.iter().enumerate().all(|(b, d)| d.deleted == Deleted::No || (b != n && !kin(b))) {
                let was = before.iter().find(|r| r.branch == name(n)).unwrap();
                prop_assert_eq!((&was.state, was.says(), was.facts.commits), (&row.state, row.says(), row.facts.commits));
            }
        }
    }

    /// A sync deletes and moves nothing for it, and says each.
    #[test]
    fn a_sync_leaves_what_sat_on_it_where_it_is(of in prop::collection::vec(made(), 2..5)) {
        let w = built(&of);
        w.deletes(&of);
        let (rows, here) = (w.rows().unwrap(), w.here());
        // One whose parent landed is not decided.
        let left = |g: &stack::ParentGone| !g.landed;
        let merged = |r: &&BranchInfo| {
            r.facts.parent_gone.as_ref().is_some_and(left) && r.state != BranchState::Merged
        };
        let said = stack::sync(&w.git, &w.forge).unwrap();
        for row in rows.iter().filter(merged) {
            let now = w.here();
            prop_assert_eq!(now.get(&row.branch), here.get(&row.branch), "{} moved: {:?}", row.branch, said.done);
            let gone = row.facts.parent_gone.as_ref().unwrap();
            let tells = |l: &String| l.contains(&format!("{} sat on {}, which is gone", row.branch, gone.parent));
            prop_assert!(said.done.iter().any(tells), "{} is not said: {:?}", row.branch, said.done);
        }
    }

    #[test]
    fn a_record_with_nothing_on_it_goes(mut of in prop::collection::vec(made(), 1..5), asked: bool) {
        of.iter_mut().for_each(|m| m.tracked = true);
        let w = built(&of);
        w.deletes(&of);
        let here = w.here();
        let merged = |n: usize| of[n].pushed && of[n].open && w.forge.pr(&name(n)).state == PrState::Merged;
        let mut goes = vec![false; of.len()];
        for n in (0..of.len()).rev() {
            let alone = (n + 1..of.len()).all(|c| under(&of, c) != name(n) || goes[c]);
            goes[n] = alone && merged(n) && !here.contains_key(&name(n));
        }
        if asked { stack::sync(&w.git, &w.forge) } else { stack::tidy(&w.git, &w.forge) }.unwrap();
        let store = Store::load(&w.git).unwrap();
        for n in (0..of.len()).filter(|n| !here.contains_key(&name(*n))) {
            prop_assert_eq!(store.is_tracked(&name(n)), !goes[n], "{}", name(n));
        }
    }

    #[test]
    fn a_sync_after_a_merge_names_what_belongs_to_it((c, others) in merges()) {
        holds(after_a_merge(c, &others))?;
    }

    /// Open: one whose parent landed goes where that went, as it does while the parent is still here.
    #[test]
    #[ignore = "docs/oracle.md, Open: A sync past a branch whose parent landed and was deleted here"]
    fn a_sync_follows_a_parent_that_landed(of in prop::collection::vec(made(), 2..5)) {
        let w = built(&of);
        w.deletes(&of);
        let rows = w.rows().unwrap();
        stack::sync(&w.git, &w.forge).unwrap();
        let store = Store::load(&w.git).unwrap();
        for row in rows.iter().filter(|r| matches!(r.state, BranchState::ParentGone { .. })) {
            let gone = row.facts.parent_gone.as_ref().unwrap();
            if let Some(now) = store.get(&row.branch).filter(|_| gone.landed) {
                prop_assert_eq!(&now.parent, &gone.onto);
            }
        }
    }

    /// What is put on another keeps its text and every file it had, and is put where its button and its plan said.
    #[test]
    fn put_on_another_it_loses_nothing(of in prop::collection::vec(made(), 2..5)) {
        let w = built(&of);
        w.deletes(&of);
        for _ in 0..of.len() {
            let rows = w.rows().unwrap();
            let Some(row) = rows.iter().find(|r| matches!(r.state, BranchState::ParentGone { .. })) else { break };
            let gone = row.facts.parent_gone.clone().unwrap();
            let plan = plan::put_on(&w.git, &w.forge, &row.branch, &gone.onto).unwrap();
            if let Some(why) = plan.blocked {
                // An open pull request goes nowhere the host has not.
                let up = w.git.remote_tip("origin", &gone.onto).is_some();
                prop_assert!(row.pr.is_some() && !up, "{} is blocked: {why}", row.branch);
                prop_assert!(why.contains("push it first"), "{why}");
                prop_assert!(stack::put_on(&w.git, &w.forge, &row.branch, &gone.onto, &pin_of(&w.git, &row.branch)).is_err());
                break;
            }
            let here = w.here();
            let had: Vec<_> = here.keys().map(|b| (b.clone(), w.files(b))).collect();
            let went = stack::put_on(&w.git, &w.forge, &row.branch, &gone.onto, plan.shown().unwrap());
            prop_assert!(went.is_ok(), "{} on {}: {:#}", row.branch, gone.onto, went.unwrap_err());
            for (b, had) in had {
                let lost: Vec<_> = had.difference(&w.files(&b)).cloned().collect();
                prop_assert!(lost.is_empty(), "{b} lost {lost:?}");
            }
            if !gone.landed {
                prop_assert_eq!(&w.here(), &here, "nothing landed, and a branch moved");
            }
            let store = Store::load(&w.git).unwrap();
            let now = store.get(&row.branch).unwrap();
            prop_assert_eq!(&now.parent, &gone.onto);
            let n: usize = row.branch[1..].parse().unwrap();
            prop_assert_eq!(now.title.clone(), Some(titled(n)));
            let read = w.rows().unwrap();
            let read = read.iter().find(|r| r.branch == row.branch).unwrap();
            prop_assert!(read.facts.parent_gone.is_none());
            // What trunk has of it by another branch is no commit of its own any more.
            let on_main = w.files("main");
            if gone.landed && !on_main.contains(&row.branch) {
                // A later commit of its parent that a rebase by hand took in was its own until trunk had it.
                let took = |&b: &usize| of[n].by_hand && of[b].late && on_main.contains(&name(b));
                let taken = below(&of, n).into_iter().filter(took).count();
                let (now, was) = (read.facts.commits, row.facts.commits);
                prop_assert!(now <= was && was <= now + taken, "{} had {was} commits of its own and has {now}", row.branch);
            }
        }
    }
}

#[test]
#[ignore = "docs/oracle.md, Open: A clean-up over a base that others build on"]
fn one_clean_up_is_enough_over_a_base_that_others_build_on() {
    let w = world::World::new(ProviderKind::Bitbucket);
    w.line(&["b0", "b1", "b2", "b3"], &[]);
    w.forge.set_destination("b3", "main");
    w.forge.set_shared(&["b2", "b3"]);
    ["b1", "b2", "b3"].iter().for_each(|b| w.forge.set_state(b, PrState::Merged));
    stack::sync(&w.git, &*w.forge).unwrap();
    let was = tips(&w.work);
    stack::sync(&w.git, &*w.forge).unwrap();
    assert_eq!(tips(&w.work), was);
}
