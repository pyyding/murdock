use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::deed::Deed;
use super::state::{BranchInfo, BranchState};
use super::{Store, said};
use crate::forge::{Forge, MergeStrategy, PrState, PullRequest};
use crate::git::{Git, InTheWay};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Retarget {
        pr: u64,
        branch: String,
        from: String,
        to: String,
    },
    BringUp {
        branch: String,
    },
    Delete {
        branch: String,
    },
    DeleteOnHost {
        branch: String,
    },
    RemoveWorktree {
        branch: String,
        path: PathBuf,
    },
    /// `pr` is the open pull request it has, which a person is told in place of the branch.
    Restack {
        pr: Option<u64>,
        branch: String,
        pushed: bool,
    },
    /// The checkout goes there, as the branch it is on is deleted.
    Leave {
        branch: String,
        to: String,
    },
}

const BROUGHT_UP: &str = "brought up to origin, with what was merged into it";

/// How a line of the log names a branch: with the number of its pull request, where it has one.
pub(super) fn in_log(pr: Option<u64>, branch: &str) -> String {
    pr.map_or_else(|| branch.to_string(), |id| format!("#{id} {branch}"))
}

fn from_log(of: &str) -> (Option<u64>, &str) {
    let numbered = of.strip_prefix('#').and_then(|of| of.split_once(' '));
    numbered.and_then(|(id, b)| Some((Some(id.parse().ok()?), b))).unwrap_or((None, of))
}

/// How a person is told of it: by the number of its pull request, and by its own name only where it has none.
pub(super) fn named(pr: Option<u64>, branch: &str) -> String {
    pr.map_or_else(|| branch.to_string(), |id| format!("#{id}"))
}

/// The same of what a line of the log is about.
pub(super) fn named_in_log(of: &str) -> String {
    let (pr, branch) = from_log(of);
    named(pr, branch)
}

/// What a restack of `them` is told as, once done.
pub(super) fn restacked(them: &str, pushed: bool) -> String {
    format!("Restacked {}{them}", if pushed { "and pushed " } else { "" })
}

impl Effect {
    pub fn restacks(&self) -> Option<&str> {
        match self {
            Effect::Restack { branch, .. } => Some(branch),
            _ => None,
        }
    }

    pub fn will(&self) -> String {
        match self {
            Effect::Retarget { pr, to, .. } => format!("Retarget #{pr} to {to}"),
            Effect::BringUp { branch } => format!("Bring {branch} up to date here"),
            Effect::Delete { branch } => format!("Delete {branch}"),
            Effect::DeleteOnHost { branch } => format!("Delete {branch} on the host"),
            Effect::RemoveWorktree { path, .. } => super::plan::title::remove_worktree(path),
            Effect::Restack { pr, branch, pushed } => {
                format!("Restack {}{}", if *pushed { "and push " } else { "" }, named(*pr, branch))
            }
            Effect::Leave { to, .. } => format!("The checkout moves to {to}"),
        }
    }

    pub fn did(&self) -> String {
        match self {
            Effect::Retarget { pr, to, .. } => format!("#{pr} now targets {to}"),
            Effect::BringUp { branch } => format!("Brought {branch} up to date here"),
            Effect::Delete { branch } => format!("Deleted {branch}"),
            Effect::DeleteOnHost { branch } => format!("Deleted {branch} on the host"),
            Effect::RemoveWorktree { path, .. } => format!("Removed the worktree at {}", path.display()),
            Effect::Restack { pr, branch, pushed } => restacked(&named(*pr, branch), *pushed),
            Effect::Leave { .. } => self.to_string(),
        }
    }

    /// No branch's name holds a colon or a space (`git check-ref-format`).
    pub fn of(line: &str) -> Option<Effect> {
        if let Some((to, branch)) = said::left_for(line) {
            return Some(Effect::Leave { branch: branch.into(), to: to.into() });
        }
        let (of, what) = line.split_once(": ")?;
        let branch = of.to_string();
        Some(match what {
            BROUGHT_UP => Effect::BringUp { branch },
            "merged, branch deleted" => Effect::Delete { branch },
            "deleted on the host" => Effect::DeleteOnHost { branch },
            "restacked and pushed" | "restacked" => {
                let (pr, branch) = from_log(of);
                Effect::Restack { pr, branch: branch.into(), pushed: what != "restacked" }
            }
            _ => {
                if let Some(path) = what.strip_prefix("worktree at ").and_then(|w| w.strip_suffix(" removed"))
                {
                    return Some(Effect::RemoveWorktree { branch, path: path.into() });
                }
                let (from, to) = what.strip_prefix("destination ")?.split_once(" → ")?;
                let (pr, branch) = from_log(of);
                Effect::Retarget { pr: pr?, branch: branch.into(), from: from.into(), to: to.into() }
            }
        })
    }
}

impl fmt::Display for Effect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Effect::Retarget { pr, branch, from, to } => {
                write!(f, "#{pr} {branch}: destination {from} → {to}")
            }
            Effect::BringUp { branch } => write!(f, "{branch}: {BROUGHT_UP}"),
            Effect::Delete { branch } => write!(f, "{branch}: merged, branch deleted"),
            Effect::DeleteOnHost { branch } => write!(f, "{branch}: deleted on the host"),
            Effect::RemoveWorktree { branch, path } => {
                write!(f, "{branch}: worktree at {} removed", path.display())
            }
            Effect::Restack { pr, branch, pushed } => {
                let of = in_log(*pr, branch);
                write!(f, "{of}: restacked{}", if *pushed { " and pushed" } else { "" })
            }
            Effect::Leave { branch, to } => f.write_str(&said::on_another(to, Some(branch))),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct After {
    pub effects: Vec<Effect>,
    pub notes: Vec<String>,
    /// What the yes to the merge is a yes to.
    pub agreed: Agreed,
}

/// Branches here by name, each with the commit it is at.
pub type Tips = std::collections::BTreeMap<String, String>;

/// What a yes to a merge covers of what comes after it, from the preview to the end of the sync.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Agreed {
    /// Whether what follows the merge was read. Where it was not, nobody can tell what else here has to do with it.
    pub known: bool,
    /// What is done to somebody else's pull requests.
    pub deeds: Vec<Deed>,
    /// Every branch here that it was shown with, where it stood. No other is touched, nor one that is elsewhere by then.
    pub tips: Tips,
    /// What it was shown to leave as it is, in the words the sync has for that.
    pub left: Vec<String>,
    /// The branches that go from a host that deletes none as it merges. The sync takes those that are still there then,
    /// as something went to them, or the merge was not known yet.
    pub then_gone: Vec<String>,
    /// What merged and stays all the same, here and on the host.
    pub stay: super::bases::Stay,
    /// The bases that the merge goes into. Empty where that was not read.
    pub into: Vec<String>,
}

impl Agreed {
    /// What stands here now, for a merge that was pressed before what follows it was read. `goes`: the pull request
    /// whose branch is to go from the host with it.
    pub fn standing(git: &Git, forge: &dyn Forge, goes: Option<u64>) -> Result<Self> {
        let mut store = Store::load(git)?;
        let open = forge.list_open_prs()?;
        for pr in &open {
            super::join(git, &mut store, pr)?;
        }
        let under = store.branches.values().map(|t| t.parent.clone());
        let all = store.topological().into_iter().chain(under).collect();
        let mut goes: Vec<_> = open.iter().filter(|p| Some(p.id) == goes && !p.is_strangers()).collect();
        let keep = super::bases::Keep::of(git, forge)?;
        let mut stay = super::bases::Stay::new();
        goes.retain(|p| match keep.why(&p.source_branch, Some(p.id)) {
            Some(why) => {
                stay.insert(p.source_branch.clone(), why);
                false
            }
            None => apart(forge),
        });
        let then_gone = goes.into_iter().map(|p| p.source_branch.clone()).collect();
        Ok(Self { known: true, tips: tips_of(git, &git.trunk()?, all), then_gone, stay, ..Self::default() })
    }

    /// The same once `ran`, the merge itself, moved some of them.
    pub fn since(&self, ran: &crate::flow::Report) -> Self {
        let mut now = self.clone();
        now.tips.extend(ran.moved.clone());
        now
    }
}

/// Whether a merged branch is deleted there apart from the merge, and never under an open pull request (`forge::rules`).
fn apart(forge: &dyn Forge) -> bool {
    !forge.capabilities().deletes_source_on_merge
}

/// Where each is here, or on origin where it is there alone. Trunk is none of them: that goes by origin's own.
fn tips_of(git: &Git, trunk: &str, all: std::collections::BTreeSet<String>) -> Tips {
    let at = |b: String| {
        let tip = git.rev_parse(&b).ok().or_else(|| git.remote_tip("origin", &b))?;
        Some((b, tip))
    };
    all.into_iter().filter(|b| b != trunk).filter_map(at).collect()
}

pub fn open_of(infos: &[BranchInfo]) -> Vec<PullRequest> {
    infos.iter().filter_map(|i| i.pr.clone()).filter(|p| p.state == PrState::Open).collect()
}

pub fn after_plan(
    git: &Git,
    forge: &dyn Forge,
    infos: &[BranchInfo],
    plan: &super::MergePlan,
) -> Result<After> {
    let open = forge.list_open_prs()?;
    // A stranger's branch is in a repository of their own, and is not the one here of that name.
    let theirs = |id: u64| open.iter().any(|p| p.id == id && p.is_strangers());
    let steps = plan.steps.iter().filter(|s| !theirs(s.pr));
    let landed: Vec<&str> = steps.map(|s| s.branch.as_str()).collect();
    let mut after = after_merge((git, forge, true), &open, infos, &landed, plan.strategy, &[])?;
    // The plan was read first, and is what the merge is held to.
    after.agreed.tips.extend(plan.tips());
    Ok(after)
}

/// What follows the merge of `landed`, none of them a stranger's: what the sync after it does, and what the host
/// does by itself where the merge `deletes` them there. `open`: every open pull request of the host.
pub fn after_merge(
    (git, forge, deletes): (&Git, &dyn Forge, bool),
    open: &[PullRequest],
    infos: &[BranchInfo],
    landed: &[&str],
    strategy: MergeStrategy,
    trees: &[PathBuf],
) -> Result<After> {
    let (mut after, host) = (After::default(), forge.kind());
    let pr_merged = |i: &BranchInfo| i.pr.as_ref().is_some_and(|p| p.state == PrState::Merged);
    let mut stay = super::bases::Stay::new();
    if !landed.is_empty() || infos.iter().any(|i| i.state == BranchState::Merged) {
        let keep = super::bases::Keep::of(git, forge)?;
        let done = infos.iter().filter(|i| i.state == BranchState::Merged).map(|i| i.branch.as_str());
        for b in landed.iter().copied().chain(done) {
            let row = infos.iter().find(|i| i.branch == b);
            let pr = open.iter().find(|p| p.is_of(b)).or_else(|| row?.pr.as_ref()).map(|p| p.id);
            if let Some(why) = keep.why_of(infos, b, pr).filter(|_| !stay.contains_key(b)) {
                after.notes.extend(landed.contains(&b).then(|| why.says(b)));
                stay.insert(b.to_string(), why);
            }
        }
    }
    after.agreed.stay.clone_from(&stay);
    let stays_there = |b: &str| stay.contains_key(b);
    let lands_too = |p: &PullRequest| landed.iter().any(|l| p.is_of(l));
    let apart = deletes && apart(forge);
    let stack = |p: &PullRequest| p.stack.as_ref().map(|s| s.number);
    // The merge itself moves it.
    let linked = |p: &PullRequest| {
        stack(p).is_some()
            && open.iter().any(|l| lands_too(l) && l.is_of(&p.destination_branch) && stack(l) == stack(p))
    };
    let goes_to = |b: &str, moved: &[u64]| {
        let still = |p: &&PullRequest| {
            p.destination_branch == b && !lands_too(p) && !linked(p) && !moved.contains(&p.id)
        };
        open.iter().find(still).filter(|_| apart)
    };
    let on_host = |b: &str| {
        (!stays_there(b) && goes_to(b, &[]).is_none()).then(|| Effect::DeleteOnHost { branch: b.to_string() })
    };
    let keeps = |b: &str, moved: &[u64]| {
        let on = goes_to(b, moved).filter(|_| !stays_there(b))?;
        Some(format!("{b} stays on {} while #{} goes to it", host.label(), on.id))
    };
    if let Err(why) = super::guard_rebase(git) {
        after.notes.extend(landed.iter().filter_map(|b| keeps(b, &[])));
        after.effects = landed.iter().filter_map(|b| on_host(b)).collect();
        after.notes.push(format!("Nothing here follows the merge yet: {why:#}"));
        return Ok(after);
    }
    let trunk = git.trunk()?;
    let mut store = Store::load(git)?;
    for pr in open {
        super::join(git, &mut store, pr)?;
    }
    let then = landing(git, &store, &trunk, (open, landed), strategy)?;
    let held = git.checkouts()?;
    for p in open.iter().filter(|p| lands_too(p)).map(|p| &p.destination_branch) {
        if !landed.contains(&p.as_str()) && !after.agreed.into.contains(p) {
            after.agreed.into.push(p.clone());
        }
    }
    // A merge into another base leaves trunk here as it is.
    let trunk_moves = after.agreed.into.is_empty() || after.agreed.into.contains(&trunk);
    let loose = after.agreed.into.iter().filter(|b| **b != trunk && !store.is_tracked(b));
    let bases: Vec<String> = trunk_moves.then(|| trunk.clone()).into_iter().chain(loose.cloned()).collect();
    for b in &bases {
        if let Some(to) = then.get(b).filter(|to| git.branch_exists(b) && git.is_ancestor(b, to)) {
            after.notes.extend(left_behind(git, &held, b, to, &[]));
        }
    }
    after.effects.extend(landed.iter().filter(|b| !store.is_tracked(b)).filter_map(|b| on_host(b)));
    let lands_in = |b: &str| open.iter().any(|p| lands_too(p) && p.destination_branch == b);
    let before: Vec<&BranchInfo> = infos
        .iter()
        .filter(|i| i.state == BranchState::Merged && (pr_merged(i) || !lands_in(&i.branch)))
        .collect();
    let merged = |b: &str| landed.contains(&b) || before.iter().any(|i| i.branch == b);
    let pr_of = |b: &str| open.iter().find(|p| p.is_of(b));
    // What a merge lands along with itself is among them.
    let mut stood: std::collections::BTreeSet<String> =
        landed.iter().flat_map(|b| store.ancestors(b)).collect();
    let mut into: Vec<(String, bool)> = Vec::new();
    for b in store.topological().into_iter().filter(|b| merged(b)) {
        let now = landed.contains(&b.as_str());
        let pr = match now {
            true => pr_of(&b),
            false => before.iter().find(|i| i.branch == b).and_then(|i| i.pr.as_ref()),
        };
        let Some(to) = pr.map(|p| p.destination_branch.clone()) else { continue };
        let there = || pr_of(&to).is_some() || git.remote_tip("origin", &to).is_some();
        let mine = store.is_tracked(&to) && git.branch_exists(&to) && there();
        if mine && !merged(&to) {
            stood.insert(to.clone());
            match into.iter_mut().find(|(b, _)| *b == to) {
                Some((_, landed)) => *landed |= now,
                None => into.push((to, now)),
            }
        }
    }
    let mut brought = HashMap::new();
    // Bases that are not brought up, and of them those that their checkouts hold, with all that sits on these.
    let (mut old, mut kept): (Vec<String>, Vec<String>) = Default::default();
    for (b, now) in into {
        let here = git.rev_parse(&b)?;
        let there = git.remote_tip("origin", &b);
        if !now && there.as_ref().is_none_or(|there| *there == here) {
            continue;
        }
        let went_up = now && went_up_with(git, &here, landed, strategy);
        let to = if now { then.get(&b) } else { there.as_ref() }.unwrap_or(&here);
        let on = || store.descendants(&b).into_iter().filter(|b| git.branch_exists(b) && !merged(b));
        if !went_up && there.as_ref().is_some_and(|there| !git.is_ancestor(&here, there)) {
            old.push(b.clone());
            after
                .notes
                .push(format!("{b} is not brought up to date here: it has commits that are not pushed"));
        } else if let Some(stays) = left_behind(git, &held, &b, to, &on().collect::<Vec<_>>()) {
            after.notes.push(stays);
            kept.extend(on());
            kept.push(b.clone());
            old.push(b);
        } else {
            if let Some(there) = there.filter(|_| !now) {
                brought.insert(b.clone(), there);
            }
            after.effects.push(Effect::BringUp { branch: b });
        }
    }
    let lands = |b: &str| match landed.contains(&b) {
        true => pr_of(b).map(|p| (p.lands_on(), deletes && !stays_there(b))),
        false => {
            let i = before.iter().find(|i| i.branch == b && pr_merged(i))?;
            i.pr.as_ref().map(|p| (p.lands_on(), false))
        }
    };
    if deletes && super::moves_by_itself(host) {
        let moved = open.iter().filter(|p| {
            landed.contains(&p.destination_branch.as_str()) && !stays_there(&p.destination_branch)
        });
        for p in moved.filter(|p| !apart || linked(p)) {
            let b = &p.source_branch;
            let follows = store.get(b).is_some_and(|t| t.parent == p.destination_branch);
            if merged(b) && p.is_of(b) || follows && pr_of(b).is_some_and(|of| of.id == p.id) {
                continue;
            }
            let (mut to, mut seen) = (p.destination_branch.as_str(), Vec::new());
            while let Some((under, _)) = lands(to).filter(|_| landed.contains(&to) && !seen.contains(&to)) {
                seen.push(to);
                to = under;
            }
            let who = if p.author_is_me { String::new() } else { format!("{}'s ", p.author) };
            let gone = &p.destination_branch;
            after.notes.push(format!("The host moves {who}#{} to {to}, as {gone} is deleted there", p.id));
        }
    }
    let gone = |b: &str| b != trunk && git.remote_tip("origin", b).is_none();
    let mut lost: Vec<String> = Vec::new();
    let (mut trees_go, mut leaves) = (Vec::new(), None);
    let mut tips = HashMap::new();
    for b in store.topological().into_iter().filter(|b| merged(b)) {
        if stays_there(&b) {
            // Its folder may go all the same, where that was ticked.
            if let Some(path) = git.worktree_of(&b)?.filter(|t| trees.contains(t)) {
                after.notes.extend(super::plan::goes_with(&path)?);
                trees_go.push(Effect::RemoveWorktree { branch: b.clone(), path });
            }
            store.branches.remove(&b);
            continue;
        }
        let Some(to) = store.get(&b).map(|t| t.parent.clone()) else { continue };
        let to = super::gone::past(git, to, lands(&b).map(|(into, _)| into));
        stood.extend([b.clone(), to.clone()]);
        let follows = |c: &String| {
            pr_of(c).filter(|p| !merged(c) && super::follows(git, host, p, (b.as_str(), to.as_str()), &lands))
        };
        let children = store.children(&b);
        let place = match children.iter().any(|c| follows(c).is_some()) {
            true => super::goes_on(forge, &gone, &to)?,
            false => to.clone(),
        };
        for c in children {
            if let Some(pr) = follows(&c).filter(|p| p.destination_branch != place) {
                let deed = Deed::moves(pr, &place).after(&b);
                if deed.asks() {
                    after.notes.push(deed.says());
                    after.agreed.deeds.push(deed);
                } else {
                    let (from, to) = (pr.destination_branch.clone(), place.clone());
                    after.effects.push(Effect::Retarget { pr: pr.id, branch: c.clone(), from, to });
                }
            }
            if let Some(t) = store.branches.get_mut(&c) {
                t.parent = to.clone();
            }
            lost.push(c);
        }
        let now = landed.contains(&b.as_str());
        let Ok(tip) = git.rev_parse(&b) else {
            if now {
                after.effects.extend(on_host(&b));
            }
            continue;
        };
        let sent = match now {
            true => pr_of(&b).and_then(|p| p.source_commit.clone()),
            false => before.iter().find(|i| i.branch == b).and_then(|i| i.pr.as_ref()?.source_commit.clone()),
        };
        if now {
            tips.insert(to, tip.clone());
        }
        let tree = git.worktree_of(&b)?;
        let goes = tree.as_ref().is_some_and(|t| now && trees.contains(t));
        let here = git.current_branch().is_ok_and(|on| on == b);
        let stays = if sent.is_some_and(|sent| !super::had_all(git, &sent, &tip)) {
            Some("it has commits that are not pushed".to_string())
        } else if goes {
            None
        } else if here
            && let Some(why) =
                super::cannot_leave(git, &b, &trunk, &leaves_to(git, &trunk, &then, trunk_moves)?)?
        {
            match why {
                InTheWay::Other(why) => Some(format!("it is checked out here, and {why}")),
                edits if now => {
                    after.effects.extend(on_host(&b));
                    after.notes.push(stays_put(&b, &[], &edits, folder(git, git.root()).as_deref()));
                    continue;
                }
                edits => Some(edits.to_string()),
            }
        } else if !here && tree.is_some() {
            Some(ELSEWHERE.to_string())
        } else {
            None
        };
        match (stays, tree.filter(|_| goes)) {
            (Some(why), _) if now => {
                after.effects.extend(on_host(&b));
                after.notes.push(format!("{b} stays: {why}"));
            }
            (Some(_), _) => {}
            (None, Some(path)) => {
                after.notes.extend(super::plan::goes_with(&path)?);
                trees_go.extend([
                    Effect::RemoveWorktree { branch: b.clone(), path },
                    Effect::Delete { branch: b },
                ])
            }
            (None, None) => {
                if here {
                    leaves = Some(Effect::Leave { branch: b.clone(), to: trunk.clone() });
                }
                after.effects.push(Effect::Delete { branch: b.clone() });
                store.branches.remove(&b);
            }
        }
    }
    lost.extend(super::stranded(git, &store)?);
    let (mut all, mut moved): (Vec<String>, Vec<String>) = Default::default();
    let mut goes = Vec::new();
    for b in store.topological() {
        let Some(t) = store.get(&b) else { continue };
        if !lost.contains(&b) && !store.ancestors(&b).iter().any(|a| lost.contains(a)) {
            continue;
        }
        if !git.branch_exists(&b) || merged(&b) {
            continue;
        }
        all.push(b.clone());
        let onto = match tips.get(&t.parent) {
            Some(tip) if strategy == MergeStrategy::FastForward => Some(tip.clone()),
            Some(_) => None,
            None => match brought.get(&t.parent) {
                Some(tip) => Some(tip.clone()),
                None => super::parent_tip(git, &t.parent).ok().map(|onto| onto.tip),
            },
        };
        // What a squash makes there has nothing that is not on the host, and goes on the rest as it is now.
        let now = || super::parent_tip(git, &t.parent).map_or(t.base.clone(), |onto| onto.tip);
        let tip = onto.clone().unwrap_or_else(now);
        goes.push([b.clone(), t.parent.clone(), t.base.clone(), tip]);
        let stands = onto.is_some_and(|tip| tip == t.base || git.is_ancestor(&tip, &b));
        if moved.contains(&t.parent) || !stands {
            moved.push(b);
        }
    }
    // The sync asks for all of them, and leaves one that lacks somebody's commit with what sits on it.
    let may = super::may_move(git, &store, &all, &super::known(git, None, &all)?, None)?;
    moved.retain(|b| may.order.contains(b));
    moved.retain(|b| !kept.contains(b));
    if moved.iter().any(|b| held.contains_key(b)) {
        let order: Vec<String> = may.order.iter().filter(|b| !kept.contains(b)).cloned().collect();
        let tips = then.into_iter().chain(brought).filter(|(b, _)| !old.contains(b)).collect();
        match checkouts_hold(git, &store, &order, tips) {
            Ok(Some(behind)) => {
                moved.retain(|b| !behind.stay.contains(b));
                for l in &behind.left {
                    if let super::Stays::Held { why, .. } = &l.why {
                        let at = held.get(&l.branch).and_then(|at| folder(git, at));
                        after.notes.push(stays_put(&l.branch, &l.with, why, at.as_deref()));
                    }
                }
            }
            Ok(None) => {}
            Err(why) => after.notes.push(format!("What follows here may stop on the way: {why:#}")),
        }
    }
    let mine = |b: &String| pr_of(b).filter(|p| p.author_is_me).cloned();
    let pushed: Vec<_> = moved.iter().filter_map(|b| Some((b.as_str(), mine(b)?))).collect();
    // A squash and a rebase keep none of the commits of what they merged, and the branch that had them goes.
    let anew = matches!(strategy, MergeStrategy::Squash | MergeStrategy::Rebase);
    let gone: Vec<&str> = landed
        .iter()
        .copied()
        .filter(|b| deletes && anew && !stays_there(b) && goes_to(b, &[]).is_none())
        .collect();
    after.notes.extend(super::plan::first_after(git, goes, &pushed, &gone)?);
    after.effects.extend(moved.into_iter().map(|branch| {
        let (pr, pushed) = pr_of(&branch).map_or((None, false), |p| (Some(p.id), p.author_is_me));
        Effect::Restack { pr, branch, pushed }
    }));
    if !may.left.is_empty() {
        // As the sync says it when it leaves them.
        after.agreed.left.push(super::left_reason(&may.left, super::AFTER_MERGE));
        after.notes.push(super::left_reason(&may.left, ""));
    }
    after.effects.extend(leaves.into_iter().chain(trees_go));
    let deeds = after.agreed.deeds.iter().map(|d| d.pr);
    let retargets = after.effects.iter().filter_map(|e| match e {
        Effect::Retarget { pr, .. } => Some(*pr),
        _ => None,
    });
    let moved: Vec<u64> = deeds.chain(retargets).collect();
    for b in landed.iter().filter(|b| apart && !stays_there(b)) {
        if let Some(stays) = keeps(b, &moved) {
            after.notes.push(stays);
            continue;
        }
        let here = Effect::Delete { branch: b.to_string() };
        if goes_to(b, &[]).is_some() && !after.effects.contains(&here) {
            after.effects.push(Effect::DeleteOnHost { branch: b.to_string() });
        }
        after.agreed.then_gone.push(b.to_string());
    }
    stood.extend(all.iter().filter_map(|b| store.get(b)).map(|t| t.parent.clone()));
    stood.extend(all);
    after.agreed.tips = tips_of(git, &trunk, stood);
    after.agreed.known = true;
    Ok(after)
}

fn went_up_with(git: &Git, commit: &str, landed: &[&str], strategy: MergeStrategy) -> bool {
    matches!(strategy, MergeStrategy::MergeCommit | MergeStrategy::FastForward)
        && landed.iter().any(|b| git.is_ancestor(commit, b))
}

/// What each branch that `landed` go into is once they merged, trunk always: a commit with the files the host will
/// have there. One that clashes there is passed over, as the host takes none such.
fn landing(
    git: &Git,
    store: &Store,
    trunk: &str,
    (open, landed): (&[PullRequest], &[&str]),
    strategy: MergeStrategy,
) -> Result<HashMap<String, String>> {
    let mut there = HashMap::from([(trunk.to_string(), git.rev_parse(&git.newest(trunk))?)]);
    // Of what landed: where it went, and the commit it was.
    let mut went: HashMap<&str, (String, String)> = HashMap::new();
    for b in landed {
        let Some(pr) = open.iter().find(|p| p.is_of(b)) else { continue };
        let sent = pr.source_commit.clone().filter(|at| git.has_commit(at));
        let Some(tip) = sent.or_else(|| git.rev_parse(&git.newest(b)).ok()) else { continue };
        let under = went.get(pr.destination_branch.as_str()).cloned();
        let into = under.as_ref().map_or_else(|| pr.destination_branch.clone(), |(into, _)| into.clone());
        let at = match there.get(&into) {
            Some(at) => at.clone(),
            None => match git.rev_parse(&git.newest(&into)) {
                Ok(at) => at,
                Err(_) => continue,
            },
        };
        let made = if strategy == MergeStrategy::FastForward && git.is_ancestor(&at, &tip) {
            Some(tip.clone())
        } else if let Some((_, under)) = under {
            let own = store.get(b).map(|t| t.base.clone()).filter(|base| git.is_ancestor(base, &tip));
            let own = own.map_or_else(|| git.merge_base(&under, &tip), Ok)?;
            git.pick(&at, &own, &tip)?.ok().map(|tree| git.recommit(&tip, &tree, &at)).transpose()?
        } else {
            git.squash_onto(&at, &tip)?
        };
        let Some(made) = made else { continue };
        there.insert(into.clone(), made);
        went.insert(b, (into, tip));
    }
    Ok(there)
}

/// What of `order` its checkouts keep from the restack that follows, once the branches in `tips` are there.
fn checkouts_hold(
    git: &Git,
    store: &Store,
    order: &[String],
    tips: HashMap<String, String>,
) -> Result<Option<super::Held>> {
    let work = || super::restack_in_memory(git, store, order, tips, &super::no_marks);
    // A conflict stops all of it, whatever is in the way.
    let super::Planned::Moves(mut moves, mut bases) = crate::progress::unseen(work)? else { return Ok(None) };
    // A base that is brought up first is here as it was.
    for m in &mut moves {
        m.from = git.rev_parse(&m.branch)?;
    }
    super::hold_back(git, store, &mut moves, &mut bases)
}

/// Where trunk will be here for a checkout that goes to it.
fn leaves_to(git: &Git, trunk: &str, then: &HashMap<String, String>, moves: bool) -> Result<String> {
    if !moves && git.branch_exists(trunk) {
        return git.rev_parse(trunk);
    }
    match then.get(trunk) {
        // Trunk here does not follow where it has commits of its own.
        Some(to) if !git.branch_exists(trunk) || git.is_ancestor(trunk, to) => Ok(to.clone()),
        _ => git.rev_parse(&git.newest(trunk)),
    }
}

/// Said only where the checkout that has `branch` cannot go with it `to` that commit.
fn left_behind(
    git: &Git,
    held: &HashMap<String, PathBuf>,
    branch: &str,
    to: &str,
    with: &[String],
) -> Option<String> {
    let path = held.get(branch)?;
    let why = match Git::stopped_by(path, branch, to) {
        Ok(why) => why?,
        Err(_) => InTheWay::Other("its checkout cannot be read".into()),
    };
    Some(stays_put(branch, with, &why, folder(git, path).as_deref()))
}

/// Where a checkout is, unless it is the main one and this works in it.
fn folder(git: &Git, path: &Path) -> Option<PathBuf> {
    let linked = || (git.git_dir() != git.git_common_dir()).then(|| path.to_path_buf());
    super::elsewhere(git, path).or_else(linked)
}

/// Why a branch that merged stays, where a linked worktree has it.
pub(super) const ELSEWHERE: &str = "it is open in another worktree";

/// How a plan and what follows it say that `branch` does not move, `with` what sits on it.
pub(super) fn stays_put(branch: &str, with: &[String], why: &InTheWay, at: Option<&Path>) -> String {
    let on = match with {
        [] => String::new(),
        all => format!(", with {} on it", crate::text::and(&super::strs(all))),
    };
    let at = at.map(crate::config::home_short);
    let within = |sep: &str| at.as_ref().map(|at| format!("{sep}in {at}")).unwrap_or_default();
    let why = match why {
        InTheWay::Edits(files) | InTheWay::Deleted(files) => {
            format!("you have uncommitted changes in {}{}", crate::text::some(files, 3), within(", "))
        }
        InTheWay::Untracked(files) => crate::git::not_in_git(files, &within(" ")),
        InTheWay::Other(why) => format!("{}{}", why.strip_suffix(" there").unwrap_or(why), within(", ")),
    };
    format!("{branch} stays where it is{on}: {why}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_the_log_reads_back_as_what_it_told() {
        for e in [
            Effect::Retarget { pr: 2, branch: "b/c".into(), from: "a".into(), to: "main".into() },
            Effect::BringUp { branch: "a".into() },
            Effect::Delete { branch: "a".into() },
            Effect::DeleteOnHost { branch: "a".into() },
            Effect::RemoveWorktree { branch: "a".into(), path: "/tmp/x: y".into() },
            Effect::Restack { pr: Some(2), branch: "b/c".into(), pushed: true },
            Effect::Restack { pr: None, branch: "#2".into(), pushed: true },
            Effect::Restack { pr: None, branch: "b".into(), pushed: false },
            Effect::Leave { branch: "a, as b".into(), to: "main".into() },
        ] {
            assert_eq!(Effect::of(&e.to_string()), Some(e));
        }
        assert_eq!(Effect::of("b: left as it is: no"), None);
    }
}
