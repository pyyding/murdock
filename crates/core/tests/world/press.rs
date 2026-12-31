//! What a law of one press, a merge, a fold, a push, takes the cast with: others act around it, a clean-up follows, and
//! both judges look at the two as one.

use std::collections::{BTreeMap, BTreeSet};

use murdock_core::flow::Report;
use murdock_core::forge::PrState;
use murdock_core::notice::plain as plainly;
use murdock_core::stack::deed::Deed;
use murdock_core::stack::effect::after_plan;
use murdock_core::stack::{merge, sync_agreed, track};
use proptest::prelude::*;

use super::super::support::*;
use super::World;
use super::campaign::Judged;
use super::cast::{Cast, When};
use super::judge::{Found, plain, words};

impl World {
    /// `names` in a line on trunk, each with a file of its own, on origin and with a pull request. One of `clash` also
    /// edits the line that the one under it edited.
    pub fn line(&self, names: &[&str], clash: &[usize]) -> Vec<String> {
        let Self { work, git, forge, .. } = self;
        for (j, b) in names.iter().enumerate() {
            let on = if j == 0 { "main" } else { names[j - 1] };
            sh(work, &["checkout", "-q", "-b", b, on]);
            adds(work, &format!("{b}-1"));
            if clash.contains(&j) || clash.contains(&(j + 1)) {
                commit(work, "same.txt", &format!("{b}\n"), &format!("{b}: the shared line"));
            }
            track(git, b, on).unwrap();
        }
        sh(work, &["checkout", "-q", "main"]);
        submit_all(git, &**forge, &asks_nobody(git)).unwrap();
        for b in names {
            forge.set_source_commit(b, &sh(work, &["rev-parse", b]));
        }
        names.iter().map(|b| b.to_string()).collect()
    }

    fn all(&self) -> (String, String, usize) {
        (heads(&self.work), heads(&self.origin), self.forge.writes().len())
    }
}

/// One that shows no plan: as it begins it leaves in [`World::read`] what that would have said.
pub const BY_ITSELF: &str = "it shows no plan";

/// `plan` is read and `press` is made with `others` about, who act on `names`, and a sync comes after it. A press that is
/// refused changes nothing, and with nobody about none is.
pub fn pressed<P>(
    w: &World,
    names: &[String],
    others: &Cast,
    plan: impl Fn() -> anyhow::Result<(Vec<String>, P)>,
    press: impl FnOnce(&P) -> anyhow::Result<Report>,
) -> Judged {
    Ok(pressed_by(w, names, others, plan, press)?.0)
}

/// The same, and what somebody else deleted on origin.
fn pressed_by<P>(
    w: &World,
    names: &[String],
    others: &Cast,
    plan: impl Fn() -> anyhow::Result<(Vec<String>, P)>,
    press: impl FnOnce(&P) -> anyhow::Result<Report>,
) -> Result<(Vec<Found>, BTreeSet<String>), TestCaseError> {
    let scene = others.on(w, names);
    let again = |agreed: &[Deed]| sync_agreed(&w.git, &*w.forge, agreed);
    scene.half_done(|| again(&[]))?;
    let there = tips(&w.origin);
    scene.now(When::BeforePlan);
    // As a person reads it.
    let refused = |e: anyhow::Error| Report::ok(vec![format!("refused: {}", plainly(&format!("{e:#}")))]);
    let was = w.all();
    scene.history().plans();
    let (says, plan) = match plan() {
        Ok(plan) => plan,
        Err(e) => {
            prop_assert!(!scene.is_calm() || !others.clutter.is_empty(), "refused with nobody about: {e:#}");
            prop_assert_eq!(w.all(), was, "a plan changed something");
            return Ok((words(&refused(e)), BTreeSet::new()));
        }
    };
    prop_assert_eq!(w.all(), was, "a plan changed something");
    scene.now(When::BeforePress);
    scene.starts();
    let ran = scene.during(|| press(&plan));
    let report = match ran {
        Ok(report) => report,
        Err(e) => {
            prop_assert!(!scene.is_calm() || !others.clutter.is_empty(), "refused with nobody about: {e:#}");
            let mut history = scene.history();
            history.ours();
            prop_assert!(history.wrote.is_empty(), "refused, and wrote {:?}: {e:#}", history.wrote);
            drop(history);
            refused(e)
        }
    };
    let says = if says == [BY_ITSELF] { w.read.take() } else { says };
    // A sync has no plan, and says as it goes what it takes from origin.
    let mut told = report.lines();
    told.retain(|l| says.is_empty() && l.contains("brought up to origin"));
    let mut found = scene.unnamed(&says, &told);
    scene.now(When::BeforeClean);
    found.extend(scene.judge((&report, false), &again));
    let deleted = scene.history().deleted.clone();
    found.extend(goes_nowhere(w, &report, |b| there.contains_key(b) && !deleted.contains(b)));
    // A worktree that was to go, or that is on the new name by then.
    let meant = |(at, b): &(std::path::PathBuf, String)| {
        let on = at.join(".git").exists().then(|| sh(at, &["rev-parse", "--abbrev-ref", "HEAD"]));
        let name = on.unwrap_or_else(|| at.file_name().unwrap().to_string_lossy().into_owned());
        (name != *b && says.iter().any(|l| l.contains(&name))).then(|| format!("the worktree of {b};"))
    };
    let meant: Vec<String> = scene.laid.worktrees.iter().filter_map(meant).collect();
    found.retain(|f| !meant.iter().any(|m| f.detail.starts_with(m)));
    Ok((found, deleted))
}

/// The stack up to `top` merges as `way` says, and what follows on a merge runs. With `keep` none of the merged branches
/// is gone, here or on origin, whatever comes after.
pub fn merged(
    w: &World,
    names: &[String],
    top: &str,
    (way, keep): (murdock_core::config::Commits, bool),
    others: &Cast,
) -> Judged {
    let (git, forge) = (&w.git, &*w.forge);
    let plan = || {
        let rows = infos(git, forge);
        let plan = merge::Plan { keep, ..merge::plan_as(git, forge, &rows, top, way)? };
        let after = after_plan(git, forge, &rows, &plan)?;
        let sync = after.effects.iter().map(|e| e.will()).chain(after.notes.iter().cloned());
        let commits = plan.steps.iter().flat_map(|s| s.lands.clone());
        let says = plan.titles().into_iter().chain([plan.promise(&after)]).chain(sync).chain(commits);
        Ok((says.collect(), (plan, after)))
    };
    let landed = std::cell::RefCell::new(None);
    let (mut found, deleted) = pressed_by(w, names, others, plan, |(plan, after)| {
        let head = |id: u64| forge.all_now().into_iter().find(|p| p.id == id).unwrap();
        let mut ran = merge::run_as(git, forge, plan, false)?;
        let merged: Vec<u64> = plan.steps.iter().take(plan.landed(&ran)).map(|s| s.pr).collect();
        let untrue: Vec<u64> =
            merged.iter().copied().filter(|id| head(*id).state != PrState::Merged).collect();
        let had = (tips(&w.work), tips(&w.origin));
        *landed.borrow_mut() = Some((merged, had, untrue, ran.is_partial(), plan.steps.len()));
        ran.extend(merge::sync_after(git, forge, &ran, &after.agreed)?);
        Ok(ran)
    })?;
    if let Some((merged, (here, there), untrue, partial, all)) = landed.into_inner() {
        prop_assert!(untrue.is_empty(), "said to have merged, and the host has them open: {untrue:?}");
        prop_assert!(partial || merged.len() == all, "{merged:?} of {all} with no word");
        if keep {
            for _ in 0..2 {
                sync_agreed(git, forge, &[]).ok();
            }
            let now = (tips(&w.work), tips(&w.origin));
            let of = plan_branches(w, &merged);
            let left = |had: &BTreeMap<String, String>, now: &BTreeMap<String, String>| {
                of.iter()
                    .filter(|b| had.contains_key(*b) && !now.contains_key(*b))
                    .cloned()
                    .collect::<Vec<_>>()
            };
            let lost = |kind: &str, all: Vec<String>| {
                let detail = all.join(", ");
                (!all.is_empty()).then(|| Found { kind: kind.into(), detail })
            };
            found.extend(lost("a branch that was kept is gone here", left(&here, &now.0)));
            found.extend(lost(
                "a branch that was kept is gone on origin",
                left(&there, &now.1).into_iter().filter(|b| !deleted.contains(b)).collect(),
            ));
        }
    }
    Ok(found)
}

fn plan_branches(w: &World, merged: &[u64]) -> Vec<String> {
    let all = w.forge.all_now().into_iter();
    all.filter(|p| merged.contains(&p.id)).map(|p| p.source_branch).collect()
}

/// One of my open pull requests that goes to a branch origin lacks, once every clean-up is done, with no word, or a
/// teammate's. `ours`: whether it is ours that a branch is gone.
fn goes_nowhere(w: &World, report: &Report, ours: impl Fn(&str) -> bool) -> Vec<Found> {
    let there = tips(&w.origin);
    let said = sync_agreed(&w.git, &*w.forge, &[]).map(|r| {
        let asks = r.asks.iter().map(Deed::says);
        r.lines().into_iter().chain(asks).collect::<Vec<_>>().join("\n")
    });
    let said = report.lines().join("\n") + "\n" + &said.unwrap_or_default();
    let open = w
        .forge
        .all_now()
        .into_iter()
        .filter(|p| p.state == PrState::Open)
        .filter(|p| p.author_is_me || ours(&p.destination_branch));
    let lost = open.filter(|p| !there.contains_key(&p.destination_branch));
    // Where it goes is said for as long as that is so, by its number or the name of either branch.
    let quiet = lost.filter(|p| {
        ![format!("#{}", p.id), p.source_branch.clone(), p.destination_branch.clone()]
            .iter()
            .any(|n| said.contains(n))
    });
    quiet
        .map(|p| Found {
            kind: plain(&format!("#{} goes to a branch that is gone, and nothing says so", p.id)),
            detail: format!("{} goes to {}\n{said}", p.source_branch, p.destination_branch),
        })
        .collect()
}
