mod alone;
pub mod asked;
pub mod bases;
pub mod carry;
pub mod cleanup;
pub mod decline;
pub mod deed;
pub mod effect;
mod exact;
pub mod fold;
pub mod gone;
pub mod hop;
pub mod links;
pub mod merge;
pub mod newer;
pub mod offers;
pub mod placed;
pub mod plan;
mod pull;
pub mod rehearse;
pub mod rename;
pub mod reused;
pub mod said;
pub mod setup;
pub mod state;
pub mod still;
pub mod store;
pub mod strangers;
mod tips;
pub mod turn;
pub mod undo;

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use anyhow::{Context, Result, bail};

use crate::flow::{ByHand, Left, Next, Report, Stopped};
use crate::forge::{CreatePr, Forge, Member, PrState, ProviderKind, PullRequest, Stackable};
use crate::git::gone::Heard;
use crate::git::journal::Recording;
use crate::git::{CommitMessage, Git, Holdings, Reach, Refs, Unfinished, twelve};
use crate::progress;
use crate::review::words::{self, Went};
use asked::{Asks, Does, Goes};
use deed::Deed;
use effect::Effect;
pub use exact::{Back, PutsBack, Yes};
use exact::{Look, upload, upload_over};
pub(crate) use exact::{MayLand, gone_there};
pub use gone::{ParentGone, parent_gone};
pub use hop::{hop, hop_back, tops};
pub use merge::{Plan as MergePlan, Step as MergeStep, Stop as MergeStop, Why as MergeStopped};
use placed::OnHost;
pub use pull::{Take, Unpicked, pull_as, pull_drops, pull_remote, stays};
pub use state::{
    Action, BranchInfo, BranchState, Facts, IN_FLIGHT_ASKED, InFlight, Op, Page, approved_of, branch_states,
    in_flight, in_flight_over, of_pull_request, pushed, restate, rewritten_with, state_of, uploaded,
};
pub use store::{Hop, LetGo, NotHere, Pushed, Store, Tracked, Upstream};
use tips::Tips;
pub use turn::{Answer, Asked, Merging, Short, Stands, Turn, Word, asked_in, stands, word_in};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchStatus {
    pub branch: String,
    pub trunk: String,
    pub trunk_behind: usize,
    pub trunk_unpushed: Vec<String>,
    pub dirty: usize,
    pub unfinished: Option<Unfinished>,
    pub pr: Option<PullRequest>,
    pub merged_away: Vec<String>,
    /// Why the branch stays here though it merged: it is a base.
    pub keeps: Option<String>,
    pub no_origin: bool,
}

impl BranchStatus {
    pub fn is_trunk(&self) -> bool {
        self.branch == self.trunk
    }

    pub fn state(&self) -> Option<PrState> {
        self.pr.as_ref().map(|p| p.state)
    }
}

pub fn branch_status(git: &Git, forge: &dyn Forge) -> Result<BranchStatus> {
    branch_status_over(git, forge, &refs_over_trunk(git)?)
}

pub fn refs_over_trunk(git: &Git) -> Result<crate::git::Refs> {
    let trunk = git.trunk()?;
    let mut refs = git.refs()?;
    if refs.heads.keys().any(|b| *b != trunk) {
        refs.ahead = git.ahead_of_all(&git.newest(&trunk)).unwrap_or_default();
    }
    Ok(refs)
}

pub fn branch_status_over(git: &Git, forge: &dyn Forge, refs: &crate::git::Refs) -> Result<BranchStatus> {
    let branch = git.branch_here()?;
    let trunk = git.trunk()?;
    let pr = if branch == trunk { None } else { pr_of(git, forge, &branch)? };
    let (trunk_behind, trunk_unpushed) = match git.remote_tip("origin", &trunk) {
        None => (0, git.subjects_of(&trunk).unwrap_or_default()),
        Some(at) if git.rev_parse(&trunk).is_ok_and(|here| here == at) => (0, Vec::new()),
        Some(_) => {
            let origin = crate::git::on_origin(&trunk);
            (
                git.subjects(&trunk, &origin).map(|s| s.len()).unwrap_or(0),
                git.subjects(&origin, &trunk).unwrap_or_default(),
            )
        }
    };
    let dirty = git.dirty_files().unwrap_or(0);
    let away = refs.ahead.iter().filter(|(b, ahead)| **ahead == 0 && **b != trunk);
    let mut merged_away: Vec<String> = away.map(|(b, _)| b.clone()).collect();
    let merged = pr.as_ref().filter(|p| p.state == PrState::Merged);
    let mut keeps = None;
    if !merged_away.is_empty() || merged.is_some() {
        let keep = bases::Keep::of(git, forge)?;
        merged_away.retain(|b| keep.stays(b).is_none());
        keeps = merged.and_then(|p| Some(keep.why_merged(&branch, Some(p.id))?.says(&branch)));
    }
    merged_away.sort();
    let (unfinished, no_origin) = (git.unfinished(), no_origin(git, refs));
    Ok(BranchStatus {
        branch,
        trunk,
        trunk_behind,
        trunk_unpushed,
        dirty,
        unfinished,
        pr,
        merged_away,
        keeps,
        no_origin,
    })
}

/// Asked only where nothing here is known of origin, and then of git's settings.
fn no_origin(git: &Git, refs: &crate::git::Refs) -> bool {
    refs.origin.is_empty() && !git.has_origin().unwrap_or(true)
}

pub fn trunk_ahead(st: &BranchStatus) -> Option<BranchInfo> {
    let ahead = st.trunk_unpushed.len();
    if ahead == 0 {
        return None;
    }
    Some(BranchInfo {
        branch: st.trunk.clone(),
        parent: (!st.no_origin).then(|| format!("origin/{}", st.trunk)),
        title: st.trunk.clone(),
        subject: st.trunk_unpushed.last().cloned().unwrap_or_default(),
        updated: String::new(),
        pr: None,
        state: BranchState::TrunkAhead { ahead },
        destinations: Vec::new(),
        offer: false,
        worktree: None,
        behind: false,
        current: st.is_trunk(),
        stacked: false,
        base: true,
        facts: state::Facts { no_origin: st.no_origin, ..Default::default() },
        origin_only: Vec::new(),
    })
}

pub fn pr_of(git: &Git, forge: &dyn Forge, branch: &str) -> Result<Option<PullRequest>> {
    Ok(forge.pr_for_branch(branch)?.filter(|p| p.state == PrState::Open || covers(git, p, branch)))
}

pub fn prs_of(
    git: &Git,
    forge: &dyn Forge,
    branches: &[&str],
) -> Result<std::collections::HashMap<String, PullRequest>> {
    prs_beside(git, forge, branches, &[])
}

/// The same, with `others` in the one question: what the host says of those is kept for who asks next. Where it says
/// nothing of them, the rest stands without.
fn prs_beside(
    git: &Git,
    forge: &dyn Forge,
    branches: &[&str],
    others: &[&str],
) -> Result<std::collections::HashMap<String, PullRequest>> {
    let mut found = match forge.prs_for_branches(&[branches, others].concat()) {
        Err(_) if !others.is_empty() => forge.prs_for_branches(branches)?,
        said => said?,
    };
    for other in others {
        found.remove(*other);
    }
    found.retain(|branch, pr| pr.state == PrState::Open || covers(git, pr, branch));
    Ok(found)
}

/// Whether `head`, what a pull request ended on, had all of the branch at `tip`. One the host took
/// further than this branch did.
pub(super) fn had_all(git: &Git, head: &str, tip: &str) -> bool {
    crate::git::same_commit(tip, head) || git.is_ancestor(tip, head)
}

/// The same of `pr`. One that merged with commits that are not here had all, but for what origin never got from here.
fn covers(git: &Git, pr: &PullRequest, branch: &str) -> bool {
    pr.source_commit.as_deref().is_none_or(|head| had_all(git, head, branch))
        || (alone::merged_past(git, pr)
            && alone::ended_on(git, pr).is_none_or(|head| had_all(git, &head, branch)))
}

pub fn cleanup_merged_branch(git: &Recording, status: &BranchStatus) -> Result<String> {
    guard_unfinished(git)?;
    refuse_while_it_waits(git, &Store::load(git)?, &status.branch)?;
    if status.state() != Some(PrState::Merged) {
        bail!("{} has no merged PR", status.branch);
    }
    if let Some(path) = git.holder_of(&status.trunk)? {
        bail!(
            "{} stays, as you are on it and {} is open in another worktree, at {}",
            status.branch,
            status.trunk,
            crate::config::home_short(&path)
        );
    }
    let (trunk, tip) = (&status.trunk, git.rev_parse(&status.branch)?);
    git.fetch_branch("origin", trunk)?;
    progress::run(plan::title::checkout(trunk), || git.checkout(trunk))?;
    progress::run(plan::title::fast_forward(trunk), || git.fast_forward("origin", trunk))?;
    if let Some(why) = &status.keeps {
        return Ok(format!("on {trunk}; {why}"));
    }
    if git.tree_of(&tip)? != git.tree_of(trunk)? {
        let why = format!("{} stays, as its files are not the same as {trunk}'s", status.branch);
        return Ok(format!("on {trunk}; {why}. A sync deletes it if {trunk} has its work"));
    }
    let goes = || git.delete_branch(&status.branch, &tip);
    if let Err(why) = progress::run(plan::title::delete_branch(&status.branch), goes) {
        let why = format!("{why:#}");
        return Ok(format!("on {trunk}; {} stays: {}", status.branch, crate::notice::plain(&why)));
    }
    let mut store = Store::load(git)?;
    if store.forget(&status.branch) {
        store.save(git, &format!("cleanup: {} merged, branch deleted", status.branch))?;
    }
    Ok(format!("on {}, deleted merged branch {}", status.trunk, status.branch))
}

/// `Tips::held`, where `has` says which tips are in it.
fn held_by<'a>(store: &'a Store, branch: &str, has: impl Fn(&str) -> bool) -> Vec<&'a String> {
    let mut held: Vec<(usize, &String)> = store
        .branches
        .keys()
        .filter(|other| *other != branch)
        .map(|other| (store.ancestors(other), other))
        .filter(|(under, other)| !under.iter().any(|a| a == branch) && has(other))
        .map(|(under, other)| (under.len(), other))
        .collect();
    held.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    held.into_iter().map(|(_, b)| b).collect()
}

pub fn swallowed(git: &Git, store: &Store, branch: &str, parent: &str) -> Result<Option<String>> {
    let tips = Tips::now(git, store, [branch, parent])?;
    Ok(tips.lacks(&tips.held(store, branch), parent))
}

pub(crate) fn refuse_swallowing(git: &Git, store: &Store, branch: &str, parent: &str) -> Result<()> {
    refuse_any_swallowing(git, store, &[(branch.to_string(), parent.to_string())], &|_| false)
}

/// The same for each of `chain`, whose history is read once. One that is `closed` has no pull request to take from.
fn refuse_any_swallowing(
    git: &Git,
    store: &Store,
    chain: &[(String, String)],
    closed: &dyn Fn(&str) -> bool,
) -> Result<()> {
    let tips = Tips::now(git, store, chain.iter().flat_map(|(b, to)| [b.as_str(), to.as_str()]))?;
    for (branch, parent) in chain {
        let mut held = tips.held(store, branch);
        while let Some(other) = tips.lacks(&held, parent) {
            if !closed(&other) {
                bail!("{}", swallows(branch, &other));
            }
            held.retain(|b| **b != other);
        }
    }
    Ok(())
}

fn swallows(branch: &str, other: &str) -> String {
    format!("{branch} holds {other}'s commits; stack it on {other} or a branch above it")
}

pub fn track(git: &Recording, branch: &str, parent: &str) -> Result<Tracked> {
    track_known(git, None, branch, parent)
}

/// The same where its pull request says what it goes to, and no person made it a link.
fn adopt_onto(git: &Git, pr: &PullRequest) -> Result<()> {
    let (branch, parent) = (&pr.source_branch, &pr.destination_branch);
    let mut store = Store::load(git)?;
    place(git, None, &mut store, (branch, parent), Some(pr))?;
    store.branches.entry(branch.clone()).and_modify(|t| t.adopted = true);
    store.save(git, &format!("adopt {branch} onto {parent} (PR #{})", pr.id))
}

/// The same, where `forge` may know that what it sat on merged.
pub fn track_known(
    git: &Recording,
    forge: Option<&dyn Forge>,
    branch: &str,
    parent: &str,
) -> Result<Tracked> {
    let (mut store, tracked) = placed_on(git, forge, branch, parent)?;
    store.save(git, &format!("track {branch} on {parent}"))?;
    Ok(tracked)
}

/// The record with `branch` on `parent`, not saved yet.
fn placed_on(git: &Git, forge: Option<&dyn Forge>, branch: &str, parent: &str) -> Result<(Store, Tracked)> {
    let mut store = Store::load(git)?;
    let open = forge.and_then(|f| f.pr_for_branch(branch).ok().flatten());
    let open = open.filter(|p| p.state == PrState::Open && !p.is_strangers());
    let tracked = place(git, forge, &mut store, (branch, parent), open.as_ref())?;
    Ok((store, tracked))
}

/// What tracking `branch` on `parent` writes down, not saved yet. `open`: its pull request, which whoever does it knows.
fn place(
    git: &Git,
    forge: Option<&dyn Forge>,
    store: &mut Store,
    (branch, parent): (&str, &str),
    open: Option<&PullRequest>,
) -> Result<Tracked> {
    can_track(git, store, branch, parent, open)?;
    // On what took in the parent that is gone, its own commits still start where it was cut.
    let gone = parent_gone(git, forge, store, branch)?.filter(|g| g.landed && g.onto == parent);
    let base = match gone {
        Some(gone) => gone.base,
        None => git.merge_base(&git.newest(parent), branch)?,
    };
    let tracked = Tracked {
        parent: parent.to_string(),
        base,
        adopted: false,
        on_host: open.map(OnHost::of).or_else(|| store.get(branch)?.on_host.clone()),
        ..store.get(branch).cloned().unwrap_or_default()
    };
    store.branches.insert(branch.to_string(), tracked.clone());
    if !store.is_tracked(parent) {
        store.opens_onto = Some(parent.to_string());
    }
    store.dismissed.remove(branch);
    Ok(tracked)
}

/// Where its `open` pull request goes already, that shows what it would swallow.
pub(crate) fn can_track(
    git: &Git,
    store: &Store,
    branch: &str,
    parent: &str,
    open: Option<&PullRequest>,
) -> Result<()> {
    can_sit(git, store, branch, parent)?;
    match open.is_some_and(|p| p.state == PrState::Open && p.destination_branch == parent) {
        true => Ok(()),
        false => refuse_swallowing(git, store, branch, parent),
    }
}

fn can_sit(git: &Git, store: &Store, branch: &str, parent: &str) -> Result<()> {
    if !git.branch_exists(branch) {
        bail!("no local branch {branch}");
    }
    if !git.branch_exists(parent) && git.remote_tip("origin", parent).is_none() {
        bail!("no branch {parent} here or on origin");
    }
    if branch == parent {
        bail!("{branch} cannot be its own parent");
    }
    refuse_cycle(store, branch, parent)
}

fn refuse_cycle(store: &Store, branch: &str, parent: &str) -> Result<()> {
    if store.ancestors(parent).iter().any(|a| a == branch)
        || store.get(parent).is_some_and(|t| t.parent == branch)
    {
        bail!("{parent} is stacked on {branch}; that would be a cycle");
    }
    Ok(())
}

pub fn dismiss_offer(git: &Recording, branch: &str) -> Result<()> {
    if !git.branch_exists(branch) {
        bail!("no local branch {branch}");
    }
    let tip = git.rev_parse(branch)?;
    let mut store = Store::load(git)?;
    if store.dismissed.get(branch).is_some_and(|at| *at == tip) {
        return Ok(());
    }
    store.dismissed.insert(branch.to_string(), tip);
    store.save(git, &format!("dismiss the offer on {branch}"))
}

pub fn undismiss(git: &Recording, branch: &str) -> Result<()> {
    let mut store = Store::load(git)?;
    if store.dismissed.remove(branch).is_none() {
        return Ok(());
    }
    store.save(git, &format!("offer {branch} again"))
}

/// `seen`: the commit it was found merged at. One made since keeps the branch and its worktree, and so does work that is
/// nowhere else, as where somebody took the merge off again.
pub fn retire_worktree(git: &Recording, forge: &dyn Forge, branch: &str, seen: &str) -> Result<String> {
    let Some(path) = git.worktree_of(branch)? else {
        bail!("{branch} is not checked out in a worktree");
    };
    refuse_while_it_waits(git, &Store::load(git)?, branch)?;
    is_still(git, branch, seen)?;
    if let Some(why) = alone::cleans(git, forge, &[branch.to_string()])?.kept.remove(branch) {
        bail!(why.typed());
    }
    progress::run(plan::title::remove_worktree(&path), || git.remove_worktree(&path))?;
    progress::run(plan::title::delete_branch(branch), || git.delete_branch(branch, seen))?;
    let mut store = Store::load(git)?;
    lets_go(git, &mut store, (branch, seen), pr_of(git, forge, branch)?.as_ref())?;
    if store.forget(branch) {
        store.save(git, &format!("{branch}: merged, worktree removed, branch deleted"))?;
    }
    Ok(format!("{branch}: worktree at {} removed, branch deleted", path.display()))
}

/// Where `branch` can go, asked of one place after another: what is offered and what is refused is one answer.
pub(crate) struct Moves<'a> {
    git: &'a Git,
    store: &'a Store,
    branch: &'a str,
    held: Vec<&'a String>,
    /// A list reads them once for all its rows.
    tips: Rc<Tips<'a>>,
    /// Where its open pull request goes: the host has to know the place too.
    open: Option<&'a str>,
}

impl<'a> Moves<'a> {
    pub(crate) fn of(git: &'a Git, store: &'a Store, branch: &'a str, open: Option<&'a str>) -> Result<Self> {
        let tips = Rc::new(Tips::now(git, store, [branch])?);
        Ok(Moves { git, store, branch, held: tips.held(store, branch), tips, open })
    }

    pub(crate) fn refuse(&self, parent: &str) -> Result<()> {
        can_sit(self.git, self.store, self.branch, parent)?;
        self.refuse_sitting(parent)?;
        if self.open.is_some_and(|goes| goes != parent) && self.git.remote_tip("origin", parent).is_none() {
            bail!("{parent} is not on origin yet; push it first");
        }
        Ok(())
    }

    /// Why it cannot sit on `parent`, which is there.
    fn refuse_sitting(&self, parent: &str) -> Result<()> {
        refuse_cycle(self.store, self.branch, parent)?;
        if self.open == Some(parent) {
            return Ok(());
        }
        match self.tips.lacks(&self.held, parent) {
            Some(other) => bail!("{}", swallows(self.branch, &other)),
            None => Ok(()),
        }
    }
}

/// The open pull request of a branch and where it went, as a person was shown it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WentTo(Option<(u64, String)>);

impl WentTo {
    pub fn of(pr: Option<&PullRequest>) -> Self {
        let open = pr.filter(|p| p.state == PrState::Open);
        Self(open.map(|p| (p.id, p.destination_branch.clone())))
    }

    /// Whether pointing `now` elsewhere is what was asked for. One of mine that nobody was shown is the branch's own.
    fn is_still(&self, now: &PullRequest) -> bool {
        self.0
            .as_ref()
            .map_or(now.author_is_me, |(id, onto)| now.id == *id && now.destination_branch == *onto)
    }
}

pub fn retarget(
    git: &Recording,
    forge: &dyn Forge,
    branch: &str,
    parent: &str,
    shown: &WentTo,
) -> Result<String> {
    let pr = forge.pr_for_branch(branch)?.filter(|p| p.state == PrState::Open);
    if let Some(p) = pr.as_ref().filter(|p| !shown.is_still(p)) {
        let (id, who, onto) = (p.id, &p.author, &p.destination_branch);
        bail!(deed::Changed(format!(
            "{branch}'s pull request changed on the host since this was shown: it is {who}'s #{id} onto {onto} now. \
             Nothing was changed"
        )));
    }
    let goes = pr.as_ref().map(|p| p.destination_branch.as_str());
    Moves::of(git, &Store::load(git)?, branch, goes)?.refuse(parent)?;
    let (mut store, _) = placed_on(git, Some(forge), branch, parent)?;
    // The host first: where it refuses, or somebody was there meanwhile, nothing is noted here either.
    let went =
        pr.filter(|p| p.destination_branch != parent).map(|p| points(forge, &p, parent)).transpose()?;
    store.save(git, &format!("track {branch} on {parent}"))?;
    match went {
        Some(pr) => {
            placed::note_sent(git, std::slice::from_ref(&pr))?;
            Ok(format!("#{} now targets {parent}", pr.id))
        }
        None => Ok(format!("{branch} now stacks on {parent}")),
    }
}

/// Puts a branch whose parent is gone on `onto`. Where that has what the branch had of the parent, the branch and what
/// sits on it are restacked too, or nothing of that moves and it says why.
pub fn put_on(
    git: &Recording,
    forge: &dyn Forge,
    branch: &str,
    onto: &str,
    seen: &plan::Pin,
) -> Result<Report> {
    guard_rebase(git)?;
    seen.check(git)?;
    let gone = gone::on(git, forge, &Store::load(git)?, branch, onto)?;
    // The host may have answered since, and it is another plan then.
    if seen.puts() != Some(&gone) {
        return Err(plan::Moved.into());
    }
    let mut report = Report::ok(vec![retarget(git, forge, branch, onto, seen.goes().ok_or(plan::Moved)?)?]);
    if gone.landed {
        let now = plan::Pin::of(git, branch, None)?;
        if !seen.agrees(&now) {
            return Err(plan::Moved.into());
        }
        let mut after = update_seen(git, forge, branch, &now)?;
        if let Some(stopped) = &mut after.stopped {
            // Where it goes has.
            stopped.reason = stopped.reason.replacen(" Nothing changed.", " The restack changed nothing.", 1);
        }
        report.extend(after);
    }
    Ok(report)
}

pub fn untrack(git: &Recording, branch: &str) -> Result<()> {
    untrack_with(git, branch, &[])
}

pub fn untrack_with(git: &Recording, branch: &str, above: &[String]) -> Result<()> {
    let mut store = Store::load(git)?;
    if !store.is_tracked(branch) {
        bail!("{branch} is not tracked");
    }
    let going: Vec<&str> = std::iter::once(branch).chain(above.iter().map(String::as_str)).collect();
    for b in &going {
        let kids: Vec<String> = store
            .children(b)
            .into_iter()
            .filter(|k| !going.contains(&&**k) && git.branch_exists(k))
            .collect();
        if !kids.is_empty() {
            bail!("{} still stacked on {b}; untrack or retrack them first", kids.join(", "));
        }
    }
    for b in &going {
        store.untrack(b, || git.rev_parse(b).ok());
    }
    if let Ok(alive) = git.local_branches() {
        store.forget_dismissed_but(&alive);
    }
    store.save(git, &format!("untrack {}", going.join(", ")))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackEntry {
    pub branch: String,
    pub parent: String,
    pub needs_restack: bool,
    pub parent_gone: bool,
    pub current: bool,
}

/// Where a branch on a parent goes: a commit, and the name that holds it, the parent's or origin's of it.
pub(crate) struct Onto {
    pub name: String,
    pub tip: String,
}

/// What a branch's state is measured against is what Restack puts it on, and says it does.
fn parent_tip(git: &Git, parent: &str) -> Result<Onto> {
    if !gone::there(git, parent) {
        bail!("{parent} is gone: it is no branch here or on origin");
    }
    let newest = git.newest(parent);
    let name = newest.strip_prefix("refs/remotes/").unwrap_or(&newest).to_string();
    Ok(Onto { tip: git.rev_parse(&newest)?, name })
}

/// Has git say at once how each branch, its base and what it may go onto lie to each other, which is asked of one after
/// the other then. It may go onto what it sits on, onto trunk, or onto one of `landed`.
fn ancestry_of_all(git: &Git, store: &Store, trunk: &str, landed: &[&str]) {
    let of = |b: &str| [git.branch_tip(b), git.remote_tip("origin", b)].into_iter().flatten().collect();
    let to_all: Vec<String> = [trunk].iter().chain(landed).flat_map(|b| -> Vec<String> { of(b) }).collect();
    let mut pairs = Vec::new();
    for (b, t) in &store.branches {
        let Some(at) = git.branch_tip(b) else { continue };
        let under: Vec<String> = of(&t.parent);
        if let [here, there] = &under[..] {
            pairs.push((here.clone(), there.clone()));
        }
        for onto in under.iter().chain(&to_all) {
            pairs.push((onto.clone(), at.clone()));
            pairs.extend((!t.base.is_empty()).then(|| (t.base.clone(), onto.clone())));
        }
    }
    git.learn_ancestry(&pairs);
}

pub(crate) fn stranded(git: &Git, store: &Store) -> Result<std::collections::BTreeSet<String>> {
    let mut out = std::collections::BTreeSet::new();
    for b in store.topological() {
        let Some(t) = store.get(&b) else { continue };
        if t.base.is_empty() || !git.branch_exists(&b) || !git.branch_exists(&t.parent) {
            continue;
        }
        let tip = parent_tip(git, &t.parent)?.tip;
        if tip != t.base && !git.is_ancestor(&t.base, &tip) {
            out.insert(b);
        }
    }
    Ok(out)
}

pub fn stale_below(git: &Git, branch: &str) -> Result<Option<String>> {
    stale_in(git, &Store::load(git)?, branch)
}

fn stale_in(git: &Git, store: &Store, branch: &str) -> Result<Option<String>> {
    let stack = stack_of(git, store, branch)?;
    Ok(stack.into_iter().take_while(|e| e.branch != branch).find(|e| e.needs_restack).map(|e| e.branch))
}

pub fn stack_of(git: &Git, store: &Store, branch: &str) -> Result<Vec<StackEntry>> {
    if !store.is_tracked(branch) {
        return Ok(Vec::new());
    }
    let current = git.current_branch().unwrap_or_default();
    let mut names = store.ancestors(branch);
    // One that is gone, and what it sat on, is no part of the stack any more.
    let ends = |b: &str| state::ends_by_length(git, store, b);
    let left = names.iter().rposition(|b| !gone::there(git, b) || ends(b)).map_or(0, |at| at + 1);
    names.drain(..left);
    names.push(branch.to_string());
    for b in store.descendants(branch).into_iter().filter(|b| gone::there(git, b)) {
        // What sat on one that is gone is a stack of its own, and so is what sits on a base.
        if store.get(&b).is_some_and(|t| names.contains(&t.parent) && !ends(&t.parent)) {
            names.push(b);
        }
    }
    names
        .into_iter()
        .map(|b| {
            let t = store.get(&b).expect("listed branches are tracked");
            let parent_gone = !gone::there(git, &t.parent);
            Ok(StackEntry {
                current: b == current,
                needs_restack: !parent_gone && parent_tip(git, &t.parent)?.tip != t.base,
                parent_gone,
                branch: b,
                parent: t.parent.clone(),
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Restacked {
    Done(Vec<String>),
    Conflict(Box<RestackConflict>),
    Busy { branch: String, why: String },
    Left { done: Vec<String>, left: Vec<Leaving> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaving {
    pub branch: String,
    pub why: Stays,
    pub with: Vec<String>,
}

/// Why a restack leaves a branch where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stays {
    /// A working tree holds it, with something in the way.
    /// `at`: which, where it is not this one.
    Held { why: crate::git::InTheWay, at: Option<PathBuf> },
    /// Origin's copy has these commits, by subject, and the one here does not.
    Unpulled(Vec<String>),
    /// What origin has under its name is another branch now.
    Another(Box<reused::Another>),
    /// Somebody took these off origin's copy, and the one here still has them.
    /// `maybe`: nothing says whether they were ever there. `theirs`: its open pull request is somebody else's.
    TakenOff { commits: Vec<crate::git::Commit>, maybe: bool, theirs: bool },
    /// Somebody took these off origin's copy, and what the one here goes onto has them.
    BroughtBack { by: String, commits: Vec<crate::git::Commit> },
    /// Somebody deleted origin's copy.
    Deleted,
    /// The merge that was shown had it at another commit, or did not have it at all: `joined`. `made`: the
    /// commits it got here since, by subject, which `sent` says are on origin.
    Unshown { joined: bool, made: Vec<String>, sent: bool },
    /// It, or what sits on it, has a fold that the branch `of` here does not. `then` brings that one level.
    Ahead { of: String, fold: String, then: String },
    /// What it sat on is gone.
    ParentGone { parent: String },
}

/// Origin has commits on a branch that the one here lacks, so a push of it would be refused or drop them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unpulled {
    pub branch: String,
    pub commits: Vec<String>,
    /// They are the ones here on another base, and who put them there.
    pub rebased: Option<Rebaser>,
    /// They are of another branch of that name.
    pub another: Option<Box<reused::Another>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rebaser {
    /// It does so when what is under a branch merges, and that did.
    Host,
    Somebody,
}

impl std::fmt::Display for Unpulled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { branch, commits, rebased, another } = self;
        if let Some(another) = another {
            return write!(f, "{}. {}", another.says(), another.ways());
        }
        match rebased {
            Some(Rebaser::Host) => write!(
                f,
                "the host rebased {branch} on origin, as it does when what is under it merges. `{cli} sync` takes its copy; push again after that",
                cli = crate::brand::CLI
            ),
            Some(Rebaser::Somebody) => write!(
                f,
                "origin has {branch} with the same commits on another base. Pull {branch} to take that, or force push it to put yours there"
            ),
            None => write!(f, "{}. Pull {branch} first", plan::origin_has(branch, commits)),
        }
    }
}

impl std::error::Error for Unpulled {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestackConflict {
    pub branch: String,
    pub parent: String,
    pub onto: String,
    /// `onto` is where the same restack would move the parent, so the parent is not there yet.
    pub parent_moves: bool,
    pub base: String,
    pub clash: crate::git::Clash,
    pub by_hand: ByHand,
    pub brief: String,
}

impl RestackConflict {
    /// The commit by its title: a hash says nothing to who wrote it.
    pub(crate) fn clashes(&self) -> String {
        format!("{} conflicts in {}", self.clash.title(), self.clash.files.join(", "))
    }
}

impl Restacked {
    /// Takes out those that somebody deleted on origin, which is no failure of this.
    fn deleted(&mut self, of: impl Fn(&Leaving) -> bool) -> Vec<Leaving> {
        self.without(|l| l.why == Stays::Deleted && of(l))
    }

    fn without(&mut self, of: impl Fn(&Leaving) -> bool) -> Vec<Leaving> {
        let Self::Left { done, left } = self else { return Vec::new() };
        let out = left.extract_if(.., |l| of(l)).collect();
        if left.is_empty() {
            *self = Self::Done(std::mem::take(done));
        }
        out
    }

    /// The same for a restack of `from`, which has failed where that one stays itself.
    pub fn deleted_above(&mut self, from: &str) -> Vec<Leaving> {
        self.deleted(|l| l.branch != from)
    }
    pub fn split(self, again: &str) -> (Vec<String>, Option<Stopped>) {
        match self {
            Restacked::Done(done) => (done, None),
            Restacked::Conflict(c) => {
                // Fixed by hand it sits on its parent, and its page has Push (`state_of`), no other button. Where
                // the parent has to move too, the same press moves it under the fixed one.
                let then = match again {
                    _ if c.parent_moves => format!("then {again} again"),
                    "Restack" => "then push it".to_string(),
                    _ => format!("push it, then {again} again"),
                };
                let onto = c.parent.strip_prefix("origin/").unwrap_or(&c.parent);
                let reason = match again {
                    "Restack" => format!(
                        "Couldn’t rebase {} onto {onto}. Nothing changed. Conflict in {}, from {}. Fix it by hand, {then}",
                        c.branch,
                        c.clash.files.join(", "),
                        c.clash.title(),
                    ),
                    // What ran before it did change something.
                    _ => format!(
                        "{} does not apply onto {}: {}. The restack changed nothing; fix it by hand, {then}",
                        c.branch,
                        c.parent,
                        c.clashes(),
                    ),
                };
                (
                    Vec::new(),
                    Some(Stopped::at(
                        c.branch.clone(),
                        reason,
                        Next::Resolve { brief: c.brief, by_hand: Box::new(c.by_hand) },
                    )),
                )
            }
            Restacked::Busy { branch, why } => {
                let reason =
                    format!("{branch} {why}. The restack changed nothing; {again} again once it is free");
                (Vec::new(), Some(Stopped::at(branch, reason, Next::ByHand)))
            }
            Restacked::Left { done, left } => {
                let reason = left_reason(&left, again);
                let at = left.first().map(|l| l.branch.clone()).unwrap_or_default();
                (done, Some(Stopped::at(at, reason, Next::ByHand)))
            }
        }
    }
}

/// What `left_reason` says of each.
pub(crate) const STAYS: &str = " is not restacked: ";

/// How the work that a merge leaves here is done once more: no button of the window does it.
pub(crate) const AFTER_MERGE: &str = concat!("run `", crate::cli!(), " sync`");

/// `again`: what is done again once that is put right, or empty where a plan says it before anything runs.
pub fn left_reason(left: &[Leaving], again: &str) -> String {
    say_left(left, Some(again))
}

/// The same in a window, which has buttons and names no command.
pub fn left_in_window(left: &[Leaving]) -> String {
    say_left(left, None)
}

fn say_left(left: &[Leaving], typed: Option<&str>) -> String {
    let again = typed.unwrap_or_default();
    let each: Vec<String> = left
        .iter()
        .map(|Leaving { branch, why, with }| {
            let with = match &with[..] {
                [] => String::new(),
                [one] => format!(". It stays where it was with {one}, which stacks on it"),
                many => format!(". It stays where it was with {}, which stack on it", many.join(", ")),
            };
            let why = match why {
                Stays::Held { why, at: None } => format!("it is checked out, and {why}"),
                Stays::Held { why, at: Some(at) } => {
                    format!("it is checked out, and {why} (at {})", at.display())
                }
                Stays::Unpulled(commits) => plan::origin_has(branch, commits),
                Stays::Another(another) => another.says(),
                Stays::TakenOff { commits, maybe, .. } => plan::taken_off(branch, commits, *maybe),
                Stays::BroughtBack { by, commits } => plan::brought_back(branch, by, commits),
                Stays::Deleted => format!("somebody deleted {branch} on origin"),
                Stays::ParentGone { parent } => format!("it sat on {parent}, which is gone"),
                Stays::Unshown { joined: false, made, sent } if !made.is_empty() => {
                    return format!("{}{with}", plan::made_since(branch, made, *sent));
                }
                Stays::Unshown { joined: false, .. } => {
                    "it has other commits than the merge showed".to_string()
                }
                Stays::Unshown { joined: true, .. } => {
                    "it was stacked here after the merge was shown".to_string()
                }
                Stays::Ahead { of, fold, .. } => {
                    format!("a fold made {} of {of}, and {of} here does not have it", twelve(fold))
                }
            };
            let with = if with.is_empty() { ". It stays where it was" } else { &with };
            format!("{branch}{STAYS}{why}{with}")
        })
        .collect();
    let (mut held, mut behind, mut lost, mut gone, mut under) =
        (false, Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut level, mut reused): (Vec<String>, Vec<String>) = Default::default();
    let mut nowhere = Vec::new();
    let (mut unshown, mut off, mut new) = (Vec::new(), Vec::new(), 0);
    for l in left {
        match &l.why {
            Stays::Held { .. } => held = true,
            Stays::Unpulled(_) => behind.push(l.branch.as_str()),
            Stays::Another(another) if typed.is_none() => reused.push(another.ways_by_pull()),
            Stays::Another(another) => reused.push(another.ways()),
            Stays::Ahead { of, then, .. } => {
                let then = match typed.is_none() && then.contains('`') {
                    true => format!("Bring {of} here up to that fold first"),
                    false => then.clone(),
                };
                if !level.contains(&then) {
                    level.push(then);
                }
            }
            Stays::TakenOff { theirs: true, .. } => off.push(l.branch.as_str()),
            Stays::TakenOff { .. } => lost.push(l.branch.as_str()),
            Stays::Deleted => gone.push(l.branch.as_str()),
            Stays::ParentGone { .. } => nowhere.push(l.branch.as_str()),
            // A sync takes along what it is asked to.
            Stays::Unshown { joined: false, made, .. } if !made.is_empty() && again == AFTER_MERGE => {
                new += made.len();
            }
            Stays::Unshown { .. } => unshown.push(l.branch.as_str()),
            Stays::BroughtBack { by, .. } if !under.contains(&by.as_str()) => under.push(by),
            Stays::BroughtBack { .. } => {}
        }
    }
    let mut then = Vec::new();
    if held {
        then.push("Nothing uncommitted was touched; commit or put it aside".to_string());
    }
    if !behind.is_empty() {
        then.push(format!("Pull {} first", behind.join(", ")));
    }
    then.extend(level);
    then.extend(reused);
    if !lost.is_empty() {
        then.push(plan::put_back_or_drop(&lost));
    }
    if !off.is_empty() {
        then.push(plan::drop_too(&off));
    }
    if !gone.is_empty() {
        then.push(plan::send_again_or_delete(&gone));
    }
    if !nowhere.is_empty() {
        then.push(format!("Put {} on another branch", nowhere.join(", ")));
    }
    if !under.is_empty() {
        then.push(format!("Push {} first, so that origin has it there", under.join(", ")));
    }
    if !unshown.is_empty() {
        then.push(format!("Look at what is new on {}", unshown.join(", ")));
    }
    let each = each.join(". ");
    if then.is_empty() {
        let again = crate::notice::capitalised(again);
        return format!("{each}. {again} again to push {}", if new == 1 { "it" } else { "them" });
    }
    let again = if again.is_empty() { String::new() } else { format!(", then {again} again") };
    format!("{each}. {}{again}", then.join(". "))
}

/// The restack that was shown: nothing moves where a branch of it has since `seen` ([`plan::Moved`]). With it,
/// why origin could not be asked what it has of them, where it could not.
/// `forge` says which merged, and is told nothing.
pub fn restack_seen(
    git: &Recording,
    forge: Option<&dyn Forge>,
    from: &str,
    seen: &plan::Pin,
) -> Result<(Restacked, Option<String>)> {
    let (restacked, look) =
        while_it_stands(git, seen, |may| restack_if(git, forge, from, may, &no_marks, None))?;
    Ok((restacked, look.unasked().map(str::to_string)))
}

/// Runs `go` on what `seen` was read from. The branches are looked at once more when `go` has worked
/// out where they go and before any of them moves, so all it read in between is what was shown.
fn while_it_stands<T>(git: &Git, seen: &plan::Pin, go: impl FnOnce(&mut May) -> Result<T>) -> Result<T> {
    seen.check(git)?;
    let mut moved = None;
    let out = go(&mut |_| match seen.check(git) {
        Ok(()) => Ok(()),
        Err(e) => {
            let why = format!("{e:#}");
            moved = Some(e);
            Err(why)
        }
    });
    moved.map_or(out, Err)
}

fn restack_if(
    git: &Recording,
    forge: Option<&dyn Forge>,
    from: &str,
    may: &mut May,
    marks: &Marks,
    shown: Option<&Shown>,
) -> Result<(Restacked, Look)> {
    guard_rebase(git)?;
    let mut store = Store::load(git)?;
    if !store.is_tracked(from) {
        bail!("{from} is not tracked; `{cli} track <parent>` first", cli = crate::brand::CLI);
    }
    gone::refuse(git, forge, &store, from)?;
    let order = up_from(git, &store, from);
    let under = store.ancestors(from);
    let mut look = Look::before_moving(git, &[strs(&under), strs(&order)].concat())?;
    look.keeps_to(&order);
    spare_merged(git, forge, &mut look)?;
    let restacked =
        restack_branches(git, &mut store, &order, &mut look, may, (marks, &BTreeMap::new()), shown);
    look.note(git);
    Ok((restacked?, look))
}

/// By what was last heard of origin, for a plan.
pub(crate) fn known(git: &Git, forge: Option<&dyn Forge>, order: &[String]) -> Result<Look> {
    let mut look = Look::known(git, &strs(order))?;
    spare_merged(git, forge, &mut look)?;
    Ok(look)
}

/// Nobody took off one whose work landed: the host deletes it as it merges it.
fn spare_merged(git: &Git, forge: Option<&dyn Forge>, look: &mut Look) -> Result<()> {
    if let Some(forge) = forge {
        look.hear(git, forge);
    }
    spare_landed(git, forge, look)
}

/// The same for a plan, which pushes nothing and so asks for nobody else's pull requests.
fn spare_landed(git: &Git, forge: Option<&dyn Forge>, look: &mut Look) -> Result<()> {
    let (gone, news) = (look.gone(), look.with_news());
    if gone.is_empty() && news.is_empty() {
        return Ok(());
    }
    let store = Store::load(git)?;
    let merged = |b: &String| {
        let pr = forge.and_then(|f| f.pr_for_branch(b).ok().flatten());
        let landed = || {
            let t = store.get(b)?;
            let asked = (b.clone(), git.newest(&t.parent), t.base.clone());
            git.merged_among(&[asked]).pop()?.ok()
        };
        pr.is_some_and(|p| p.state == PrState::Merged) || landed() == Some(true)
    };
    gone.iter().filter(|b| merged(b)).for_each(|b| look.not_deleted(b));
    let trunk = git.trunk()?;
    // What is under one that is another branch there by now says nothing of it.
    for b in news.iter().filter(|b| look.another(b).is_none()).cloned().collect::<Vec<_>>() {
        let b = &b;
        // Trunk and a base of many have old pull requests of their own, which say nothing of this one.
        let under = store.get(b).map(|t| &t.parent).filter(|on| **on != trunk && store.is_tracked(on));
        if under.is_some_and(merged) {
            look.under_merged(b);
        }
    }
    Ok(())
}

/// Whether `branch` landed, where git could not tell.
fn unread(branch: &str, e: &anyhow::Error) -> bool {
    tracing::warn!(target: "murdock::stack", "whether {branch} landed could not be read: {e:#}");
    false
}

fn strs(all: &[String]) -> Vec<&str> {
    all.iter().map(String::as_str).collect()
}

/// The commits a restack goes by after a merge was shown: these branches at these, and trunk as origin has it.
/// Without one it goes by where they all are now.
#[derive(Debug, Clone)]
pub(crate) struct Shown {
    tips: effect::Tips,
    trunk: String,
    base: Option<String>,
}

impl Shown {
    pub fn of(git: &Git, trunk: &str, tips: effect::Tips) -> Self {
        Self { tips, trunk: trunk.to_string(), base: git.remote_tip("origin", trunk) }
    }

    /// Why `b` of `order` stays: it is new since or at another commit, or it would go onto one that is new.
    /// `at`: where it is here, and on origin.
    fn keeps(
        &self,
        (git, store): (&Git, &Store),
        order: &[String],
        b: &str,
        at: Option<(&str, Option<&str>)>,
    ) -> Option<Stays> {
        let now = at.map(|(here, _)| here);
        let was = self.tips.get(b).map(String::as_str);
        let under = store.get(b).map(|t| &t.parent).filter(|p| **p != self.trunk && !order.contains(p));
        let joined = was.is_none() || under.is_some_and(|p| !self.tips.contains_key(p));
        if !joined && was == now {
            return None;
        }
        let since = was.zip(now).filter(|(was, now)| git.is_ancestor(was, now));
        let made = since.and_then(|(was, now)| git.commits(was, now).ok()).unwrap_or_default();
        let sent = at.is_some_and(|(here, there)| there == Some(here));
        Some(Stays::Unshown { joined, made: subjects(&made), sent })
    }

    /// What `order` goes by. A branch that is only under it goes by its newest, unless it has a commit nobody saw.
    fn tips(&self, git: &Git, order: &[String]) -> std::collections::HashMap<String, String> {
        let moved = |b: &str, tip: &str| git.rev_parse(b).is_ok_and(|now| now != tip);
        let of = self.tips.iter().filter(|(b, tip)| order.contains(b) || moved(b, tip));
        let of = of.map(|(b, tip)| (b.clone(), tip.clone()));
        of.chain(self.base.clone().map(|tip| (self.trunk.clone(), tip))).collect()
    }
}

type May<'a> = dyn FnMut(&[crate::git::Move]) -> std::result::Result<(), String> + 'a;

pub(crate) type Marks<'a> = dyn Fn(&str, &str) -> Option<String> + 'a;

pub(crate) fn no_marks(_: &str, _: &str) -> Option<String> {
    None
}

fn remark(git: &Git, branch: &str, tip: String, marks: &Marks) -> Result<String> {
    let said = git.message_of(&tip)?;
    let want = match marks(branch, &git.tree_of(&tip)?) {
        Some(m) => carry::with(&said, &m),
        None => carry::strip(&said),
    };
    if want == said.trim_end() { Ok(tip) } else { git.reworded(&tip, &want) }
}

pub fn restack_explain(git: &Git, forge: Option<&dyn Forge>, from: &str) -> Result<Restacked> {
    let mut store = Store::load(git)?;
    if let Some(parent) = forge.map(|f| to_adopt(git, f, from)).transpose()?.flatten() {
        place(git, forge, &mut store, (from, &parent), None)?;
    }
    if let Some(forge) = forge {
        placed::hear_of(git, forge, &mut store, from);
    }
    if !store.is_tracked(from) {
        bail!("{from} is not tracked; `{cli} track <parent>` first", cli = crate::brand::CLI);
    }
    gone::refuse(git, forge, &store, from)?;
    let order = up_from(git, &store, from);
    let may_move = may_move(git, &store, &order, &known(git, forge, &order)?, None)?;
    Ok(match restack_in_memory(git, &store, &may_move.order, Default::default(), &no_marks)? {
        Planned::Moves(mut moves, _) => match without_lost(git, &store, may_move, &mut moves)? {
            left if !left.is_empty() => Restacked::Left { done: Vec::new(), left },
            _ => Restacked::Done(moves.into_iter().map(|m| m.branch).collect()),
        },
        Planned::Stop(r) => r,
    })
}

pub(crate) fn guard_worktree(git: &Git) -> Result<()> {
    guard_unfinished(git)?;
    git.work_here()?.refuses().map_or(Ok(()), |why| Err(anyhow::anyhow!(why)))
}

pub fn guard_rebase(git: &Git) -> Result<()> {
    match git.unfinished() {
        Some(begun @ Unfinished::Rebase) => bail!(begun.says()),
        _ => Ok(()),
    }
}

/// Before anything that leaves the branch checked out here.
pub(crate) fn guard_unfinished(git: &Git) -> Result<()> {
    git.unfinished().map_or(Ok(()), |begun| Err(anyhow::anyhow!(begun.says())))
}

pub(crate) fn leave_for_trunk(
    git: &Git,
    branch: &str,
    trunk: &str,
) -> std::result::Result<(), crate::git::InTheWay> {
    let other = |e: anyhow::Error| crate::git::InTheWay::Other(format!("{e:#}"));
    match cannot_leave(git, branch, trunk, trunk).map_err(other)? {
        None => progress::run(plan::title::checkout(trunk), || git.checkout(trunk)).map_err(other),
        Some(why) => Err(why),
    }
}

fn cannot_leave(git: &Git, branch: &str, trunk: &str, to: &str) -> Result<Option<crate::git::InTheWay>> {
    if git.holder_of(trunk)?.is_some() {
        return Ok(Some(crate::git::InTheWay::Other(format!("{trunk} is open in another worktree"))));
    }
    Git::stopped_by(git.root(), branch, to)
}

enum Planned {
    Moves(Vec<crate::git::Move>, Vec<(String, String, String)>),
    Stop(Restacked),
}

fn restack_in_memory(
    git: &Git,
    store: &Store,
    order: &[String],
    mut tips: std::collections::HashMap<String, String>,
    marks: &Marks,
) -> Result<Planned> {
    let mut moves = Vec::new();
    let mut bases = Vec::new();
    let mut held: Option<std::collections::HashMap<String, PathBuf>> = None;
    for b in order {
        let Some(t) = store.branches.get(b).cloned() else { continue };
        if !git.branch_exists(b) || !gone::there(git, &t.parent) {
            continue;
        }
        let Onto { name: onto, tip: parent_tip } = match tips.get(&t.parent) {
            Some(tip) => Onto { name: t.parent.clone(), tip: tip.clone() },
            None => parent_tip(git, &t.parent)?,
        };
        let tip = match tips.get(b) {
            Some(tip) => tip.clone(),
            None => git.rev_parse(b)?,
        };
        if parent_tip == t.base {
            continue;
        }
        if exact::sits_on(git, store, b, &tip, &parent_tip) {
            bases.push((b.clone(), parent_tip, format!("{b}: already on {onto}")));
            continue;
        }
        let (old_base, note) = match git.landed_prefix(&tip, &parent_tip, &t.base)? {
            Some(landed) => {
                let n = git.subjects(&t.base, &landed)?.len();
                (landed, format!("{b} onto {}, skipping {n} commits already in {onto}", twelve(&parent_tip)))
            }
            None => (t.base.clone(), format!("{b} onto {}", twelve(&parent_tip))),
        };
        let step = progress::step(match store.is_tracked(&t.parent) {
            true => plan::title::rebase(b, &onto),
            false => plan::title::replay(b, &t.parent),
        });
        match git.replay(&parent_tip, &old_base, &tip)? {
            crate::git::Replay::Done(new) => {
                let new = remark(git, b, new, marks)?;
                step.done();
                tips.insert(b.clone(), new.clone());
                moves.push(crate::git::Move { branch: b.clone(), from: tip, to: new });
                bases.push((b.clone(), parent_tip, note));
            }
            crate::git::Replay::Conflict(clash) => {
                let held = match &held {
                    Some(h) => h,
                    None => held.insert(git.checkouts()?),
                };
                let path = held.get(b).cloned().unwrap_or_else(|| git.root().to_path_buf());
                let by_hand = ByHand {
                    path,
                    files: clash.files.clone(),
                    clash: clash_text(git, &clash, &onto),
                    begin: format!("git rebase --onto {parent_tip} {old_base} {}", crate::text::shell_arg(b)),
                    go_on: "git rebase --continue".into(),
                };
                let mut c = RestackConflict {
                    branch: b.clone(),
                    parent: onto,
                    onto: parent_tip,
                    parent_moves: moves.iter().any(|m| m.branch == t.parent),
                    base: old_base,
                    clash,
                    by_hand,
                    brief: String::new(),
                };
                step.fail(c.clashes());
                c.brief = brief(&c, &order[0]);
                return Ok(Planned::Stop(Restacked::Conflict(Box::new(c))));
            }
        }
    }
    Ok(Planned::Moves(moves, bases))
}

/// Every restack is this one, and it takes a look at origin of all it may move.
fn restack_branches(
    git: &Git,
    store: &mut Store,
    order: &[String],
    look: &mut Look,
    may: &mut May,
    (marks, fine): (&Marks, &BTreeMap<String, Vec<String>>),
    shown: Option<&Shown>,
) -> Result<Restacked> {
    let may_move = may_move(git, store, order, look, shown)?;
    let tips = shown.map(|shown| shown.tips(git, &may_move.order)).unwrap_or_default();
    let worked_out = restack_in_memory(git, store, &may_move.order, tips, marks)?;
    let (mut moves, mut bases) = match worked_out {
        Planned::Moves(m, b) => (m, b),
        Planned::Stop(r) => return Ok(r),
    };
    let left = all_left(git, store, may_move, &mut moves, &mut bases)?;
    let branch = moves.first().map(|m| m.branch.clone()).unwrap_or_default();
    if let Err(why) = may(&moves) {
        return Ok(Restacked::Busy { branch, why });
    }
    Ok(match (make_moves(git, store, &moves, &bases, look, fine)?, left) {
        (Restacked::Done(done), Some(Held { left, .. })) => Restacked::Left { done, left },
        (went, _) => went,
    })
}

/// Moves what was worked out and writes down what each sits on now. What is `fine` elsewhere (`alone::Under`) is
/// forgotten in the same save where all that had it moved, and stays written down in any other case.
fn make_moves(
    git: &Git,
    store: &mut Store,
    moves: &[crate::git::Move],
    bases: &[(String, String, String)],
    look: &mut Look,
    fine: &BTreeMap<String, Vec<String>>,
) -> Result<Restacked> {
    if let Some(busy) = move_all(git, moves)? {
        return Ok(busy);
    }
    moves.iter().try_for_each(|m| look.moved(&m.branch, &m.to))?;
    let mut done = Vec::new();
    let mut said = Vec::new();
    for (b, base, note) in bases {
        if let Some(t) = store.branches.get_mut(b) {
            t.base = base.clone();
        }
        done.push(b.clone());
        said.push(note.as_str());
    }
    if !done.is_empty() {
        store.let_go.retain(|at, _| fine.get(at).is_none_or(|on| !on.iter().all(|b| done.contains(b))));
        store.save(git, &format!("restack: {}", said.join("; ")))?;
    }
    Ok(Restacked::Done(done))
}

/// Moves them all, or says what was in the way.
fn move_all(git: &Git, moves: &[crate::git::Move]) -> Result<Option<Restacked>> {
    let Some(first) = moves.first() else { return Ok(None) };
    match git.move_branches(moves) {
        Ok(()) => Ok(None),
        // They moved, and a checkout did not go with them.
        Err(e) if git.rev_parse(&first.branch).ok().as_ref() == Some(&first.to) => Err(e),
        Err(e) => {
            let busy = |(branch, why)| Restacked::Busy { branch, why };
            let mut since = moves.iter().filter_map(|m| Some((m, fold::since(git, &m.branch, &m.from)?)));
            let since = since.next().map(|(m, why)| (m.branch.clone(), why));
            let why = || (first.branch.clone(), format!("could not move: {e:#}"));
            Ok(Some(busy(since.unwrap_or_else(why))))
        }
    }
}

/// Takes origin's copy of what was rebased there, and writes it down as any other this had: what is restacked
/// after it starts from that one, and a conflict there leaves it here.
fn take_rebased(git: &Git, store: &mut Store, rebased: exact::Rebased, look: &mut Look) -> Result<Restacked> {
    let mut moves = Vec::new();
    let mut bases = Vec::new();
    for (b, at, onto) in rebased {
        let from = look.pair(&b).expect("it was looked at").0.to_string();
        moves.push(crate::git::Move { branch: b.clone(), from, to: at });
        bases.push((b, onto, String::new()));
    }
    let held = hold_back(git, store, &mut moves, &mut bases)?;
    if let Some(busy) = move_all(git, &moves)? {
        return Ok(busy);
    }
    let mut done = Vec::new();
    for (m, (b, onto, _)) in moves.into_iter().zip(bases) {
        look.taken(&b);
        let t = store.branches.get_mut(&b).expect("it is tracked");
        t.base = onto;
        // Commit for commit what went up from here, on another base.
        t.put(&m.to, None);
        t.in_sync(&b, &m.to);
        done.push(b);
    }
    if !done.is_empty() {
        store.save(git, &format!("sync: {} as rebased on origin", done.join(", ")))?;
    }
    Ok(match held {
        None => Restacked::Done(done),
        Some(Held { left, .. }) => Restacked::Left { done, left },
    })
}

pub(crate) struct Held {
    pub left: Vec<Leaving>,
    pub stay: Vec<String>,
}

pub(crate) fn would_leave(
    git: &Git,
    forge: Option<&dyn Forge>,
    store: &Store,
    order: &[String],
    shown: Option<&Shown>,
) -> Result<Option<Held>> {
    let may_move = may_move(git, store, order, &known(git, forge, order)?, shown)?;
    let tips = shown.map(|shown| shown.tips(git, &may_move.order)).unwrap_or_default();
    match restack_in_memory(git, store, &may_move.order, tips, &no_marks)? {
        Planned::Moves(mut m, mut b) => all_left(git, store, may_move, &mut m, &mut b),
        Planned::Stop(_) => Ok(with_left(may_move.left, None)),
    }
}

/// What a look at origin says of the branches a restack is asked for.
pub(crate) struct MayMove {
    pub order: Vec<String>,
    /// What stays, with what sits on it. Origin has commits it lacks, so its push would be refused and what is
    /// on it go up without it; or somebody took commits off it there, which its push would put back.
    pub left: Vec<Leaving>,
    /// What those in `order` lost there and here, which what they go onto may bring back.
    lost: Vec<(String, exact::TakenOff)>,
}

pub(crate) fn may_move(
    git: &Git,
    store: &Store,
    order: &[String],
    look: &Look,
    shown: Option<&Shown>,
) -> Result<MayMove> {
    let mut stay: Vec<String> = Vec::new();
    let (mut left, mut lost) = (Vec::new(), Vec::new());
    for b in order {
        if stay.contains(b) || !git.branch_exists(b) {
            continue;
        }
        let gone = store.get(b).map(|t| &t.parent).filter(|p| !gone::there(git, p));
        let why = if let Some(parent) = gone {
            Stays::ParentGone { parent: parent.clone() }
        } else if let Some(why) = shown.and_then(|s| s.keeps((git, store), order, b, look.pair(b))) {
            why
        } else if let Some(another) = look.another(b) {
            Stays::Another(Box::new(another.clone()))
        // It may ask origin, which nobody waits for where another reason is at hand.
        } else if let Some(lacks) = Some(look.lacks(git, b)?).filter(|lacks| !lacks.is_empty()) {
            Stays::Unpulled(lacks)
        } else if look.is_gone(b) {
            Stays::Deleted
        } else if let Some(why) = ahead_of_fold(git, store, b) {
            why
        } else {
            let (held, rest) = look.taken_off(git, store, b)?;
            if !rest.is_nothing() {
                lost.push((b.clone(), rest));
            }
            if held.is_empty() {
                continue;
            }
            Stays::TakenOff { commits: held, maybe: exact::is_kept(store, b), theirs: look.is_theirs(b) }
        };
        let with = with_it(git, store, b);
        stay.push(b.clone());
        stay.extend(with.iter().cloned());
        left.push(Leaving { branch: b.clone(), why, with });
    }
    let order = order.iter().filter(|b| !stay.contains(b)).cloned().collect();
    lost.retain(|(b, _)| !stay.contains(b));
    Ok(MayMove { order, left, lost })
}

/// Where `branch` has a fold that its parent here could not be moved to, a restack onto that one would drop it. A
/// parent that origin does not have it for stays too, as a pull would leave it where it is.
fn ahead_of_fold(git: &Git, store: &Store, branch: &str) -> Option<Stays> {
    let sits_on = store.get(branch).map(|t| t.parent.as_str());
    let of_parent =
        sits_on.and_then(|of| Some((of, lacks_fold(git, store, of).filter(|n| needs(git, n, branch))?)));
    let (of, n) = of_parent
        .or_else(|| Some((branch, waits_for(git, store, branch).filter(|n| !has_there(git, branch, n))?)))?;
    Some(Stays::Ahead { of: of.to_string(), fold: n.fold.clone(), then: levels(git, of, n) })
}

/// What a fold made of `of`, where that one here never had it.
pub(crate) fn lacks_fold<'a>(git: &Git, store: &'a Store, of: &str) -> Option<&'a NotHere> {
    let n = store.get(of)?.not_here.as_ref()?;
    // Gone here, origin's stands for it.
    let is_there = !git.branch_exists(of) && has_there(git, of, n);
    (!is_there && !git.ever_had(of, &n.fold, &n.from)).then_some(n)
}

/// Whether a restack of `b` would take that fold out of it, or what was folded, where `b` could not move either.
fn needs(git: &Git, n: &NotHere, b: &str) -> bool {
    let has = |at: &str| git.is_ancestor(at, b);
    b != n.folded && git.branch_exists(b) && (has(&n.fold) || n.had.iter().any(|at| has(at)))
}

/// The fold that `of` here never had, while what sits on it has it. Until that is put right nothing may take `of`
/// out of the stack, or what sits on it off `of`.
pub(crate) fn waits_for<'a>(git: &Git, store: &'a Store, of: &str) -> Option<&'a NotHere> {
    lacks_fold(git, store, of).filter(|n| store.children(of).iter().any(|c| needs(git, n, c)))
}

pub(crate) fn has_there(git: &Git, of: &str, n: &NotHere) -> bool {
    git.remote_tip("origin", of).is_some_and(|at| git.is_ancestor(&n.fold, &at))
}

fn levels(git: &Git, of: &str, n: &NotHere) -> String {
    match has_there(git, of, n) {
        false if !git.branch_exists(of) => format!("Run `git branch {of} {}` first", twelve(&n.fold)),
        false => format!("Run {} first", onto_fold(git, of, &n.fold, &n.from)),
        true => match git.holder_of(of).ok().flatten() {
            Some(at) => format!("Pull {of} first, in {}, where it is checked out", at.display()),
            None => format!("Pull {of} first"),
        },
    }
}

pub(crate) fn waits_says(git: &Git, of: &str, n: &NotHere) -> String {
    let fold = twelve(&n.fold);
    format!(
        "a fold made {fold} of {of}, and {of} here does not have it, while what sits on it does. {}",
        levels(git, of, n)
    )
}

/// Before anything of a delete is done, as git would refuse at the end of it.
pub(crate) fn refuse_while_kept(git: &Git, branch: &str) -> Result<()> {
    match git.kept_for(branch) {
        Some(what) => bail!("a {what} in progress needs {branch}; finish it first"),
        None => Ok(()),
    }
}

pub(crate) fn refuse_while_it_waits(git: &Git, store: &Store, branch: &str) -> Result<()> {
    match waits_for(git, store, branch) {
        Some(n) => bail!("{branch} stays: {}", waits_says(git, branch, n)),
        None => Ok(()),
    }
}

/// The command that puts what `branch` got since `from` on top of `fold`, in the folder that has it out.
fn onto_fold(git: &Git, branch: &str, fold: &str, from: &str) -> String {
    let at = git.holder_of(branch).ok().flatten();
    let at = at.map(|at| format!(" -C {}", crate::text::shell_arg(&at.display().to_string())));
    format!("`git{} rebase --onto {} {} {branch}`", at.unwrap_or_default(), twelve(fold), twelve(from))
}

/// `branch` and what sits on it. One that was deleted here is left out: there is nothing of it to move.
pub(crate) fn up_from(git: &Git, store: &Store, branch: &str) -> Vec<String> {
    std::iter::once(branch.to_string()).chain(with_it(git, store, branch)).collect()
}

/// What sits on `branch` here.
fn with_it(git: &Git, store: &Store, branch: &str) -> Vec<String> {
    store.descendants(branch).into_iter().filter(|b| git.branch_exists(b)).collect()
}

/// All that stays where it is once it is known where the rest goes, taken out of `moves` and `bases`.
fn all_left(
    git: &Git,
    store: &Store,
    may_move: MayMove,
    moves: &mut Vec<crate::git::Move>,
    bases: &mut Vec<(String, String, String)>,
) -> Result<Option<Held>> {
    let left = without_lost(git, store, may_move, moves)?;
    bases.retain(|(of, ..)| !left.iter().any(|l| l.branch == *of || l.with.contains(of)));
    Ok(with_left(left, hold_back(git, store, moves, bases)?))
}

/// What origin alone keeps where it is, with what would get back there what it lost, taken out of `moves`.
fn without_lost(
    git: &Git,
    store: &Store,
    may_move: MayMove,
    moves: &mut Vec<crate::git::Move>,
) -> Result<Vec<Leaving>> {
    let MayMove { mut left, lost, .. } = may_move;
    for (b, lost) in lost {
        let Some(m) = moves.iter().find(|m| m.branch == b) else { continue };
        let (back, _) = lost.part(git, &m.to)?;
        if back.is_empty() {
            continue;
        }
        let by = store.get(&b).map(|t| t.parent.clone()).unwrap_or_default();
        let with = with_it(git, store, &b);
        moves.retain(|m| m.branch != b && !with.contains(&m.branch));
        left.push(Leaving { branch: b, why: Stays::BroughtBack { by, commits: back }, with });
    }
    Ok(left)
}

fn with_left(behind: Vec<Leaving>, held: Option<Held>) -> Option<Held> {
    if behind.is_empty() {
        return held;
    }
    let mut all = Held { left: Vec::new(), stay: Vec::new() };
    for l in behind {
        all.stay.push(l.branch.clone());
        all.stay.extend(l.with.iter().cloned());
        all.left.push(l);
    }
    if let Some(held) = held {
        all.left.extend(held.left);
        all.stay.extend(held.stay);
    }
    Some(all)
}

/// What a commit is called in a list of them.
fn called(c: &crate::git::Commit) -> String {
    match c.message.subject.as_str() {
        "" => c.short().to_string(),
        subject => subject.to_string(),
    }
}

fn subjects(all: &[crate::git::Commit]) -> Vec<String> {
    all.iter().map(called).collect()
}

/// The same where two may have one name.
fn by_id(c: &crate::git::Commit) -> String {
    format!("{} \"{}\"", twelve(&c.sha), c.message.subject)
}

fn ids(all: &[crate::git::Commit]) -> Vec<String> {
    all.iter().map(by_id).collect()
}

/// Refuses to merge `onto` into a branch that origin has otherwise: what it has there would be lost or come back.
pub(crate) fn refuse_merge_in(
    git: &Git,
    store: &Store,
    look: &Look,
    branch: &str,
    onto: &Onto,
) -> Result<()> {
    look.refuse_unpulled(git, &[branch])?;
    let (back, _) = look.refuse_taken_off(git, store, branch)?.part(git, &onto.tip)?;
    if !back.is_empty() {
        bail!("{}", plan::brought_back(branch, &onto.name, &back));
    }
    Ok(())
}

/// `path`, unless it is the checkout this works in.
fn elsewhere(git: &Git, path: &std::path::Path) -> Option<PathBuf> {
    let canon = |p: &std::path::Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    (canon(path) != canon(git.root())).then(|| path.to_path_buf())
}

fn hold_back(
    git: &Git,
    store: &Store,
    moves: &mut Vec<crate::git::Move>,
    bases: &mut Vec<(String, String, String)>,
) -> Result<Option<Held>> {
    if moves.is_empty() {
        return Ok(None);
    }
    let held = git.checkouts()?;
    let mut left = Vec::new();
    let mut stay = std::collections::HashSet::new();
    for m in moves.iter() {
        if stay.contains(&m.branch) {
            continue;
        }
        let Some(path) = held.get(&m.branch) else { continue };
        let Some(why) = Git::stopped_by(path, &m.from, &m.to)? else { continue };
        let above = store.descendants(&m.branch);
        stay.insert(m.branch.clone());
        stay.extend(above.iter().cloned());
        let at = elsewhere(git, path);
        let with = above.into_iter().filter(|b| git.branch_exists(b)).collect();
        left.push(Leaving { branch: m.branch.clone(), why: Stays::Held { why, at }, with });
    }
    moves.retain(|m| !stay.contains(&m.branch));
    bases.retain(|(b, ..)| !stay.contains(b));
    Ok((!left.is_empty()).then(|| Held { left, stay: stay.into_iter().collect() }))
}

/// Each side by its name where git marks it with a commit's hash.
fn clash_text(git: &Git, clash: &crate::git::Clash, onto: &str) -> String {
    let named = |line: &str| {
        let at = |mark: &str| line.find(mark).filter(|i| line[..*i].trim_start().parse::<usize>().is_ok());
        match (at(" <<<<<<< "), at(" >>>>>>> ")) {
            (Some(i), _) => format!("{} <<<<<<< {onto}", &line[..i]),
            (_, Some(i)) => format!("{} >>>>>>> {}", &line[..i], clash.subject),
            _ => line.to_string(),
        }
    };
    let mut out = String::new();
    for f in &clash.files {
        let text = git.clash_text(&clash.tree, f, 3);
        let text: String = text.lines().take(80).map(named).collect::<Vec<_>>().join("\n");
        out.push_str(&format!("--- {f}\n{text}\n"));
    }
    out
}

fn brief(c: &RestackConflict, from: &str) -> String {
    let cli = crate::brand::CLI;
    let name = crate::brand::NAME;
    let ByHand { path, clash, begin, go_on, .. } = &c.by_hand;
    let then = match c.parent_moves {
        true => format!("they press Restack on `{from}` again, which moves `{}` under it", c.parent),
        false => format!("they push `{}`, and Restack moves what sits on it", c.branch),
    };
    format!(
        "Restack of `{b}` onto `{p}` stopped in {name}. It changed nothing: it moved no branch, and \
         no rebase is in progress.\n\n\
         `{b}`'s commit {sc} \"{subj}\" does not apply onto {p} ({so}).\n\
         Conflicting files: {files}\n\n\
         The clash, as git merges it (between <<<<<<< and ======= is {p} with the branch's \
         earlier commits; between ======= and >>>>>>> is the commit):\n\n{clash}\n\
         See it again: `{cli} restack {from} --explain` — prints this while it still conflicts, and \
         \"applies cleanly\" once it does.\n\n\
         Fix it in {path}:\n\
         1. Make sure the working tree there is clean.\n\
         2. `{begin}`, resolve every conflict, keeping what both sides meant, `git add` the files and \
         `{go_on}`. (`{onto}` is {p}'s tip as the restack rebuilds it; it is already in the \
         repository.)\n\
         3. Run the project's checks and fix what the rebase broke.\n\
         4. `{cli} restack {from} --explain` until it says it applies cleanly.\n\n\
         Do not push, and run no other {cli} command. Then tell the user: {then}.",
        b = c.branch,
        p = c.parent,
        sc = twelve(&c.clash.commit),
        subj = c.clash.subject,
        so = twelve(&c.onto),
        files = c.clash.files.join(", "),
        path = path.display(),
        onto = c.onto,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalPr {
    pub branch: String,
    pub parent: Option<String>,
    pub title: String,
    pub description: String,
    pub title_written: bool,
    pub description_written: bool,
    /// Whom somebody chose to ask. `None`: the default ones (`asked::by_default`).
    pub reviewers: Option<Vec<crate::forge::Member>>,
    pub commits: usize,
    pub needs_restack: bool,
    pub head: String,
    pub updated: String,
}

impl Stackable for LocalPr {
    fn source(&self) -> &str {
        &self.branch
    }
    fn destination(&self) -> &str {
        self.parent.as_deref().unwrap_or_default()
    }
    fn updated_sort_key(&self) -> &str {
        &self.updated
    }
    fn is_linked(&self) -> bool {
        self.parent.is_some()
    }
}

pub fn pr_text(
    git: &Git,
    store: &Store,
    branch: &str,
    parent: Option<&str>,
) -> Result<(CommitMessage, usize)> {
    let base = base_of(git, branch, parent)?;
    let subjects = git.subjects(&base, branch)?;
    let mut head = git.head_message_of(branch)?;
    head.body = crate::git::strip_trailers(&head.body);
    let (mut msg, n) = match subjects.len() {
        0 => {
            let trunk = git.trunk()?;
            let subject = match why_empty(git, store, branch, &trunk)? {
                Empty::Landed => format!("{branch} (merged into {trunk})"),
                Empty::Fresh => format!("{branch} (no commits yet)"),
            };
            (CommitMessage { subject, body: String::new() }, 0)
        }
        1 => (head, 1),
        n => {
            let mut body = subjects.iter().rev().map(|s| format!("- {s}")).collect::<Vec<_>>().join("\n");
            if !head.body.is_empty() {
                body = format!("{}\n\n{body}", head.body);
            }
            let title = subjects.last().cloned().unwrap_or(head.subject);
            (CommitMessage { subject: title, body }, n)
        }
    };
    if let Some(t) = store.get(branch) {
        if let Some(title) = &t.title {
            msg.subject = title.clone();
        }
        if let Some(description) = &t.description {
            msg.body = description.clone();
        }
    }
    Ok((msg, n))
}

enum Empty {
    Fresh,
    Landed,
}

fn why_empty(git: &Git, store: &Store, branch: &str, trunk: &str) -> Result<Empty> {
    let newest = git.newest(trunk);
    let head = git.rev_parse(branch)?;
    let at = |rev: &str| git.rev_parse(rev).is_ok_and(|r| r == head);
    let fresh = match store.get(branch) {
        Some(t) => t.base == head,
        None => at(trunk) || at(&newest),
    };
    Ok(match !fresh && git.is_ancestor(branch, &newest) && branch != trunk {
        true => Empty::Landed,
        false => Empty::Fresh,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrField {
    Title,
    Description,
}

impl PrField {
    pub fn label(self) -> &'static str {
        match self {
            PrField::Title => "title",
            PrField::Description => "description",
        }
    }
}

/// The open pull request of `branch`, before words are written for its local one, which it would never get. An error
/// where that cannot be known.
pub fn open_as(git: &Git, forge: &dyn Forge, branch: &str) -> Result<Option<u64>> {
    let unknown = |why: String| {
        format!("whether {branch} has an open pull request could not be asked, so nothing was written: {why}")
    };
    let on_origin = || git.remote_tip("origin", branch).is_some();
    match pr_of(git, forge, branch) {
        Ok(pr) => match pr.filter(|p| p.state == PrState::Open) {
            None if forge.is_away() && on_origin() => bail!(unknown("the host is away".into())),
            pr => Ok(pr.map(|p| p.id)),
        },
        // What origin has never had has none.
        Err(e) if on_origin() => bail!(unknown(format!("{e:#}"))),
        Err(_) => Ok(None),
    }
}

pub fn refuse_open(git: &Git, forge: &dyn Forge, branch: &str) -> Result<()> {
    match open_as(git, forge, branch)? {
        Some(id) => bail!("{branch} is open as #{id} now, so nothing was written; read it again"),
        None => Ok(()),
    }
}

pub fn set_pr_text(
    git: &Recording,
    branch: &str,
    parent: &str,
    field: PrField,
    text: &str,
) -> Result<String> {
    if !Store::load(git)?.is_tracked(branch) {
        track(git, branch, parent)?;
    }
    let mut store = Store::load(git)?;
    let t = store.branches.get_mut(branch).expect("tracked above");
    let value = Some(text.trim().to_string()).filter(|s| !s.is_empty());
    let what = if value.is_some() { "set" } else { "back to the commits" };
    match field {
        PrField::Title => t.title = value,
        PrField::Description => t.description = value,
    }
    store.save(git, &format!("pr {} of {branch}: {what}", field.label()))?;
    Ok(format!("{branch}: {} {what}", field.label()))
}

pub fn local_prs(git: &Git, forge: &dyn Forge, store: &Store) -> Result<Vec<LocalPr>> {
    let mut out = Vec::new();
    let here = tracked_here(git, store);
    let prs = prs_of(git, forge, &strs(&here))?;
    for b in here {
        match prs.get(&b) {
            Some(pr) if pr.state.stands_for_branch() => continue,
            _ => {}
        }
        let t = store.get(&b).expect("listed");
        if forge.is_away() && (t.upstream.is_some() || git.remote_tip("origin", &b).is_some()) {
            continue;
        }
        // One that cannot be read costs no other.
        match local_pr(git, store, &b, Some(&t.parent)) {
            Ok(l) => {
                let needs_restack = parent_tip(git, &t.parent).is_ok_and(|onto| onto.tip != t.base);
                out.push(LocalPr { needs_restack, ..l });
            }
            Err(e) => {
                tracing::warn!(target: "murdock::stack", "{b}: its local pull request could not be read: {e:#}")
            }
        }
    }
    Ok(out)
}

pub fn base_of(git: &Git, branch: &str, parent: Option<&str>) -> Result<String> {
    if parent.is_none() && branch == git.trunk()? && git.remote_tip("origin", branch).is_none() {
        return git.empty_tree();
    }
    match parent {
        Some(p) if !gone::there(git, p) => gone::cut_at(git, &Store::load(git)?, branch),
        Some(p) => git.merge_base(&git.newest(p), branch),
        None => match git.fork_point(branch)? {
            Some(fork) => Ok(fork),
            None => git.rev_parse(branch),
        },
    }
}

pub fn local_pr(git: &Git, store: &Store, branch: &str, parent: Option<&str>) -> Result<LocalPr> {
    let (msg, commits) = pr_text(git, store, branch, parent)?;
    let written = store.get(branch);
    Ok(LocalPr {
        needs_restack: false,
        head: git.rev_parse(branch)?,
        updated: match git.refs()?.head(branch) {
            Some(tip) => tip.date.clone(),
            None => git.commit_date(branch)?,
        },
        branch: branch.to_string(),
        parent: parent.map(str::to_string),
        title: msg.subject,
        description: msg.body,
        title_written: written.is_some_and(|t| t.title.is_some()),
        description_written: written.is_some_and(|t| t.description.is_some()),
        reviewers: written.and_then(|t| t.reviewers.clone()),
        commits,
    })
}

/// The restack and push that was shown, or nothing ([`plan::Moved`]).
pub fn update_seen(git: &Recording, forge: &dyn Forge, branch: &str, seen: &plan::Pin) -> Result<Report> {
    let followed = placed::follow(git, forge, branch)?;
    let ran = while_it_stands(git, seen, |may| update_if(git, forge, branch, may, &no_marks, None))?;
    Ok(said::first(&followed, ran))
}

fn update_if(
    git: &Recording,
    forge: &dyn Forge,
    branch: &str,
    may: &mut May,
    marks: &Marks,
    shown: Option<&Shown>,
) -> Result<Report> {
    guard_rebase(git)?;
    adopt_open_pr(git, forge, branch)?;
    let (mut restacked, mut look) = restack_if(git, Some(forge), branch, may, marks, shown)?;
    let deleted = if shown.is_some() { Vec::new() } else { restacked.deleted_above(branch) };
    let (mut done, stop) = restacked.split(if shown.is_some() { "Merge" } else { "Restack" });
    // One that was on it already and is on origin as it is.
    done.retain(|b| look.sends(b));
    let along = if shown.is_some() { Words::Stay } else { Words::Go };
    let mut report = push_restacked(git, forge, &mut look, &done, along);
    report.stopped = report.stopped.into_iter().chain(stop).reduce(Stopped::and);
    for l in deleted {
        // What went is told, also where the host does not answer this.
        let pr = pr_of(git, forge, &l.branch).ok().flatten();
        let open = pr.filter(|p| p.state == PrState::Open);
        report.left.push(said::deleted_there(&l.branch, &l.with, open.as_ref()));
    }
    Ok(report)
}

pub fn sync_pr(
    git: &Recording,
    forge: &dyn Forge,
    branch: &str,
    how: crate::config::SyncHow,
    seen: &plan::Pin,
) -> Result<Report> {
    match how {
        crate::config::SyncHow::Rebase => update_seen(git, forge, branch, seen),
        crate::config::SyncHow::Merge => {
            let followed = placed::follow(git, forge, branch)?;
            let ran = while_it_stands(git, seen, |may| merge_parent_in(git, forge, branch, may))?;
            Ok(said::first(&followed, ran))
        }
    }
}

fn merge_parent_in(git: &Recording, forge: &dyn Forge, branch: &str, may: &mut May) -> Result<Report> {
    guard_rebase(git)?;
    adopt_open_pr(git, forge, branch)?;
    let mut store = Store::load(git)?;
    let parent = store.get(branch).with_context(|| format!("{branch} is not tracked"))?.parent.clone();
    gone::refuse(git, Some(forge), &store, branch)?;
    let mut look = Look::before_moving(git, &[&[branch], &*strs(&store.ancestors(branch))].concat())?;
    look.keeps_to(&[branch.to_string()]);
    spare_merged(git, Some(forge), &mut look)?;
    look.note(git);
    let onto = parent_tip(git, &parent)?;
    refuse_merge_in(git, &store, &look, branch, &onto)?;
    let Onto { name: onto, tip: parent_tip } = onto;
    may(&[]).map_err(anyhow::Error::msg)?;
    if !git.is_ancestor(&parent_tip, branch) {
        let step = progress::step(plan::title::merge_in(branch, &parent));
        let merged = match git.worktree_of(branch)? {
            Some(path) => {
                let w = Git::open(&path)?;
                if w.rebase_in_progress() || !w.is_clean()? {
                    bail!("the worktree at {} has work of its own going; finish it first", path.display());
                }
                w.merge_in(&parent_tip)?
            }
            None => {
                guard_worktree(git)?;
                let original = git.current_branch()?;
                if original != branch
                    && let Err(e) = git.checkout(branch)
                {
                    match git.worktree_of(branch)? {
                        Some(path) => bail!(
                            "{branch} was checked out at {} meanwhile, so nothing was changed; try again",
                            path.display()
                        ),
                        None => return Err(e),
                    }
                }
                let merged = git.merge_in(&parent_tip);
                if original != branch {
                    git.checkout(&original)?;
                }
                merged?
            }
        };
        if !merged.is_empty() {
            let reason = format!(
                "Couldn’t merge {parent} into {branch}. Nothing changed. Conflict in {}. Merge {parent} in by hand, then push it",
                merged.join(", ")
            );
            step.fail(reason.clone());
            return Ok(Report::stopped(Vec::new(), Stopped::at(branch, reason, Next::ByHand)));
        }
        step.done();
    }
    if let Some(t) = store.branches.get_mut(branch) {
        t.base = parent_tip.clone();
    }
    store.save(
        git,
        &format!("sync {branch}: merged {onto} at {} in", &parent_tip[..12.min(parent_tip.len())]),
    )?;
    look.moved(branch, &git.rev_parse(branch)?)?;
    let goes: Vec<String> = look.sends(branch).then(|| branch.to_string()).into_iter().collect();
    Ok(push_restacked(git, forge, &mut look, &goes, Words::Go))
}

/// Where an open pull request of mine goes whose branch is here and was never tracked.
pub fn to_adopt(git: &Git, forge: &dyn Forge, branch: &str) -> Result<Option<String>> {
    if Store::load(git)?.is_tracked(branch) || !git.branch_exists(branch) {
        return Ok(None);
    }
    let mine = |p: &PullRequest| p.state == PrState::Open && p.author_is_me && !p.is_strangers();
    Ok(forge.pr_for_branch(branch)?.filter(mine).map(|p| p.destination_branch))
}

fn adopt_open_pr(git: &Recording, forge: &dyn Forge, branch: &str) -> Result<()> {
    if Store::load(git)?.is_tracked(branch) {
        return Ok(());
    }
    if let Some(pr) = forge.pr_for_branch(branch)?.filter(|p| p.state == PrState::Open) {
        adopt_onto(git, &pr)?;
    }
    Ok(())
}

/// Whether the text that waits for a pull request goes with its commits. A merge that runs has read them already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Words {
    Go,
    Stay,
}

/// What of `done` goes to origin, which is what has an open pull request of mine: each stack in a push of its
/// own, so that one origin refuses keeps back no other.
pub(super) fn push_restacked(
    git: &Git,
    forge: &dyn Forge,
    look: &mut Look,
    done: &[String],
    along: Words,
) -> Report {
    if done.is_empty() {
        return Report::ok(Vec::new());
    }
    // Of each that did not go: which, and why.
    let (mut went, mut why, mut moved) = (Vec::new(), Vec::<(Vec<&str>, String)>::new(), Vec::new());
    let mut raw = crate::notice::GitSaid::default();
    let (mut numbers, mut new) = (std::collections::HashMap::new(), Vec::new());
    match plan::open_of(git, forge, &strs(done)) {
        Err(e) => {
            why.push((strs(done), format!("{e:#}")));
        }
        Ok(open) => {
            numbers.extend(open.iter().map(|(b, pr)| (*b, pr.id)));
            let mine: Vec<&str> = open.iter().filter(|(_, pr)| pr.author_is_me).map(|(b, _)| *b).collect();
            // Once pushed, they are on origin like the rest.
            let pushed: Vec<_> = open.iter().filter(|(_, pr)| pr.author_is_me).cloned().collect();
            match plan::shows_first(git, &pushed) {
                Ok(first) => new = first,
                Err(e) => {
                    tracing::warn!(target: "murdock::stack", "what a push shows first is not said: {e:#}")
                }
            }
            for stack in by_stack(git, &mine) {
                let (forced, plain): (Vec<&str>, Vec<&str>) =
                    stack.iter().copied().partition(|b| look.rewrites(git, b));
                match progress::run(plan::title::upload_as(&plain, &forced), || {
                    upload(git, look, &stack, &Yes::default())
                }) {
                    Ok(()) => went.extend(stack),
                    Err(e) => {
                        let said = raw.plain(&e);
                        moved.extend(
                            e.downcast_ref::<exact::MovedThere>().into_iter().flat_map(|m| m.0.clone()),
                        );
                        why.push((stack, said));
                    }
                }
            }
        }
    }
    let pushed = |b: &String| match went.contains(&b.as_str()) {
        true => " and pushed",
        false if why.is_empty() => "",
        false => said::NOT_PUSHED,
    };
    let of = |b: &String| effect::in_log(numbers.get(b.as_str()).copied(), b);
    let mut said: Vec<String> = done.iter().map(|b| format!("{}: restacked{}", of(b), pushed(b))).collect();
    said.extend(new.into_iter().filter(|(b, _)| went.contains(&b.as_str())).map(|(_, first)| first));
    if along == Words::Go {
        let sent = went.iter().filter_map(|b| words::send_along(git, forge, *numbers.get(b)?));
        said.extend(sent.flat_map(|w| w.lines()));
    }
    if why.is_empty() {
        said.extend(look.unasked().map(unasked_note));
        return Report::ok(said);
    }
    let (it, is) =
        if why.iter().map(|(of, _)| of.len()).sum::<usize>() == 1 { ("it", "is") } else { ("them", "are") };
    let they = if it == "it" { "It" } else { "They" };
    // Nobody saw what was taken off there or put on.
    let then = match moved.join(", ") {
        none if none.is_empty() && why.iter().all(|(_, why)| crate::notice::origin_away(why)) => {
            format!("kept here, push {it} when origin is back")
        }
        none if none.is_empty() => format!("kept here. A push sends {it}"),
        b => {
            let cli = crate::brand::CLI;
            let over: Vec<String> = moved.iter().map(|b| format!("`{cli} push --over {b}`")).collect();
            format!(
                "kept here and not on origin. Look at what changed on {b} at origin and make the same change to it here, then {}, which \
                 asks first, and `{cli} push --all`: a push as it is now can bring back what somebody took off there, and a pull what the \
                 restack left behind",
                over.join(" and ")
            )
        }
    };
    let each = why.iter().enumerate().map(|(i, (of, why))| {
        let names: Vec<String> = of.iter().map(|b| effect::named(numbers.get(b).copied(), b)).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let restacked = if i == 0 { "restacked" } else { "Restacked" };
        format!("{restacked} {}{}: {why}", crate::text::and(&names), said::NOT_PUSHED)
    });
    let each: Vec<String> = each.collect();
    Report::stopped(
        said,
        Stopped {
            at: None,
            reason: raw.after(format!("{}. {they} {is} {then}", each.join(". "))),
            next: Next::Push,
        },
    )
}

/// Why a restack went by what was last heard of origin.
pub fn unasked_note(why: &str) -> String {
    format!("what origin has now is not known, so a commit there that is not here may be missing: {why}")
}

/// `branches` by the stack each is of, in the order they come in.
fn by_stack<'a>(git: &Git, branches: &[&'a str]) -> Vec<Vec<&'a str>> {
    let store = Store::load(git).unwrap_or_default();
    let mut all: Vec<(String, Vec<&str>)> = Vec::new();
    for b in branches {
        let lowest = store.ancestors(b).into_iter().next().unwrap_or_else(|| b.to_string());
        match all.iter_mut().find(|(of, _)| *of == lowest) {
            Some((_, stack)) => stack.push(b),
            None => all.push((lowest, vec![b])),
        }
    }
    all.into_iter().map(|(_, stack)| stack).collect()
}

pub fn submit_all_as(
    git: &Recording,
    forge: &dyn Forge,
    draft: bool,
    asks: &Asks,
) -> Result<Report<Submitted>> {
    adopted_follow(git, forge)?;
    let chain = all_chain(git, forge, &Store::load(git)?)?;
    let names: Vec<&str> = chain.iter().map(|(b, _)| b.as_str()).collect();
    let mut look = look_at(git, forge, &names)?;
    let (mut out, mut errors) = (Report::ok(Vec::new()), Vec::new());
    let mut stacks = by_stack(git, &names);
    // What the plan left stays, also where it could go by now: nobody was told that it would.
    let stays = |b: &&str| asks.stays.iter().any(|s| s.branches.iter().any(|of| of == b));
    stacks.retain(|stack| !stack.iter().any(stays));
    refuse_untold(git, forge, &look, (&chain, &stacks), asks)?;
    let one = stacks.len() == 1;
    for stack in stacks {
        let of: Vec<_> = chain.iter().filter(|(b, _)| stack.contains(&b.as_str())).cloned().collect();
        match submit_chain(git, forge, &mut look, &of, draft, Opens::Every, asks) {
            Ok(went) => {
                out.done.extend(went.done);
                errors.extend(went.stopped);
            }
            Err(e) if one => return Err(e),
            Err(e) => errors.push(Stopped::at(stack[0], format!("{e:#}"), Next::ByHand)),
        }
    }
    out.stopped = errors.into_iter().reduce(Stopped::and);
    Ok(out)
}

/// None of them goes where one that would puts back what nobody was told of.
fn refuse_untold(
    git: &Git,
    forge: &dyn Forge,
    look: &Look,
    (chain, stacks): (&[(String, String)], &[Vec<&str>]),
    asks: &Asks,
) -> Result<()> {
    let store = Store::load(git)?;
    let mut untold = Vec::new();
    for stack in stacks {
        let Err(e) = look.refuse_untold(git, &store, stack, &asks.puts_back) else { continue };
        let of: Vec<_> = chain.iter().filter(|(b, _)| stack.contains(&b.as_str())).cloned().collect();
        if may_go(git, forge, &store, look, &of).is_ok() {
            untold.extend(e.downcast::<PutsBack>()?.0);
        }
    }
    if untold.is_empty() { Ok(()) } else { Err(PutsBack(untold).into()) }
}

/// What a push does with each of a stack, or why the stack stays.
pub(crate) fn may_go(
    git: &Git,
    forge: &dyn Forge,
    store: &Store,
    look: &Look,
    of: &[(String, String)],
) -> Result<Vec<Intent>> {
    let goes = intents(git, forge, store, of)?;
    look.refuse_unpulled(git, &of.iter().map(|(b, _)| b.as_str()).collect::<Vec<_>>())?;
    Ok(goes)
}

pub(crate) fn all_chain(git: &Git, forge: &dyn Forge, store: &Store) -> Result<Vec<(String, String)>> {
    let here = tracked_here(git, store);
    let prs = prs_of(git, forge, &strs(&here))?;
    let mut chain: Vec<_> = (here.into_iter())
        .filter(|b| prs.get(b).is_none_or(|pr| pr.state != PrState::Merged))
        .map(|b| (b.clone(), store.get(&b).expect("listed").parent.clone()))
        .collect();
    for pr in forge.list_open_prs()? {
        if pr.author_is_me && !store.is_tracked(&pr.source_branch) && is_unpushed(git, &pr.source_branch) {
            chain.push((pr.source_branch, pr.destination_branch));
        }
    }
    Ok(chain)
}

/// Every branch that has a record sits where its pull request goes.
fn adopted_follow(git: &Git, forge: &dyn Forge) -> Result<()> {
    if forge.kind() == ProviderKind::Local {
        return Ok(());
    }
    let mut store = Store::load(git)?;
    let followed = placed::heard(git, forge, &mut store, &forge.list_open_prs()?)?;
    placed::save(git, &mut store, &followed)
}

fn tracked_here(git: &Git, store: &Store) -> Vec<String> {
    store.topological().into_iter().filter(|b| git.branch_exists(b)).collect()
}

/// Those of `chain` that a push opens a pull request for, and whether it points one elsewhere. What the host did not
/// answer is no reason here: the push stops at it, after what it refuses without the host.
pub fn opening(
    git: &Git,
    forge: &dyn Forge,
    mut chain: Vec<(String, String)>,
) -> (Vec<(String, String)>, bool) {
    if chain.len() > 1 {
        let _ = forge.prs_for_branches(&names_in(&chain));
    }
    let mut points = false;
    chain.retain(|(b, to)| {
        let does = intent(git, forge, b, to);
        points |= matches!(does, Ok(Intent::Retarget(_)));
        matches!(does, Ok(Intent::Create))
    });
    (chain, points)
}

fn is_unpushed(git: &Git, branch: &str) -> bool {
    git.branch_exists(branch)
        && git.remote_tip("origin", branch).is_some_and(|remote| git.rev_parse(branch).ok() != Some(remote))
}

pub fn resubmit(
    git: &Recording,
    forge: &dyn Forge,
    branch: &str,
    draft: bool,
    asks: &Asks,
) -> Result<Report<Submitted>> {
    if let Some(pr) = pr_of(git, forge, branch)?
        && pr.state == PrState::Open
        && !pr.author_is_me
    {
        return push_unverified_pr(git, forge, branch, pr, asks);
    }
    if Store::load(git)?.is_tracked(branch) {
        return submit_up_to(git, forge, branch, draft, asks);
    }
    submit_branch(git, forge, branch, &untracked_onto(git, forge, branch)?, draft, asks)
}

/// Where a push takes `branch`, which is not tracked, when nobody says where: its open pull request stays where it
/// goes, and a new one goes to trunk.
pub fn untracked_onto(git: &Git, forge: &dyn Forge, branch: &str) -> Result<String> {
    match pr_of(git, forge, branch)? {
        Some(pr) if pr.state == PrState::Open => Ok(pr.destination_branch),
        _ => git.trunk(),
    }
}

/// Refuses what does more to somebody else's pull request than put commits on it.
pub(crate) fn may_add_to(git: &Git, look: &Look, branch: &str, pr: &PullRequest) -> Result<()> {
    let (commit, over) = look.pair(branch).with_context(|| format!("{branch}: no such branch here"))?;
    let remote = over.context("origin has no copy of this PR branch")?;
    let host_head = pr.source_commit.as_deref().context("the host did not report this PR's head")?;
    if !crate::git::same_commit(remote, host_head) {
        bail!("#{}, origin/{branch} differs from the pull request head; fetch and refresh", pr.id);
    }
    if commit == remote {
        bail!("{branch} has no commits to push");
    }
    if !git.is_ancestor(remote, commit) {
        bail!("#{} from {branch} was opened by {}; not pushing over someone else's branch", pr.id, pr.author);
    }
    refuse_swallowing(git, &Store::load(git)?, branch, &pr.destination_branch)
}

pub(crate) fn adds_to(look: &Look, branch: &str, pr: &PullRequest) -> Result<Goes> {
    let of = [(branch.to_string(), pr.destination_branch.clone())];
    goes(look, &of, &[Intent::Standing(pr.clone())])
        .pop()
        .with_context(|| format!("{branch}: no such branch here"))
}

fn push_unverified_pr(
    git: &Git,
    forge: &dyn Forge,
    branch: &str,
    pr: PullRequest,
    asks: &Asks,
) -> Result<Report<Submitted>> {
    let mut look = Look::ask(git, &[branch])?;
    look.hear(git, forge);
    may_add_to(git, &look, branch, &pr)?;
    let store = Store::load(git)?;
    held_to_plan(git, &store, &look, vec![adds_to(&look, branch, &pr)?], asks)?;
    let yes = Yes { puts_back: &asks.puts_back, ..Yes::default() };
    progress::run(plan::title::push_plain(branch), || upload(git, &mut look, &[branch], &yes))?;
    let mut done = vec![Submitted::Open { pr, sent: true }];
    done.extend(words_along(git, forge, &done));
    Ok(Report::ok(done))
}

pub fn push_branch_with(
    git: &Recording,
    forge: Option<&dyn Forge>,
    branch: &str,
    yes: &Yes,
) -> Result<String> {
    if !git.branch_exists(branch) {
        bail!("{branch}: no such branch in this checkout");
    }
    let mut look = Look::ask(git, &[branch])?;
    // As in `push_over_seen`: whose it is by now.
    forge.filter(|_| look.rewrites(git, branch)).into_iter().for_each(|forge| forge.forget_list());
    spare_merged(git, forge, &mut look)?;
    upload(git, &mut look, &[branch], yes)?;
    let pushed = format!("{branch}: pushed {}", look.pair(branch).map_or("", |(at, _)| twelve(at)));
    Ok(with_words(git, forge, branch, pushed))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewritesShared {
    pub branch: String,
    pub kind: Shared,
    pub lost: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shared {
    Trunk,
    Base,
}

impl std::fmt::Display for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Shared::Trunk => "trunk",
            Shared::Base => "a base",
        })
    }
}

impl std::fmt::Display for RewritesShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = self.lost.len();
        write!(
            f,
            "{} is {} other work lands on: this push would replace {n} commit{} on origin that others may already have ({}). It needs a person's yes: confirm it in the app, or run it again with --rewrite {} — an agent asks the user first and never adds it on its own",
            self.branch,
            self.kind,
            crate::text::plural(n),
            self.lost.iter().take(3).cloned().collect::<Vec<_>>().join("; "),
            self.branch,
        )
    }
}

impl std::error::Error for RewritesShared {}

pub fn shared_branches(git: &Git) -> Vec<String> {
    let mut out: Vec<String> = git.trunk().ok().into_iter().collect();
    if let (Ok(cfg), Ok(repo)) = (crate::config::Config::load(), git.repository())
        && let Some(p) = cfg.picked(&repo)
    {
        out.extend(p.bases.iter().cloned());
    }
    out
}

/// A pull request this push opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub pr: PullRequest,
    /// What became of whoever the host would not ask, a sentence each.
    pub unasked: Vec<String>,
}

/// `sent`: the branch had something that origin did not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Submitted {
    Created(Opened),
    Open {
        pr: PullRequest,
        sent: bool,
    },
    Retargeted {
        pr: PullRequest,
        sent: bool,
    },
    Kept {
        branch: String,
        destination: String,
        sent: bool,
    },
    /// The host was told that these are one stack: "#1" or "Mate's #1", bottom first. `refused` is why it is not.
    Linked {
        prs: Vec<String>,
        refused: Option<String>,
    },
    /// The title or description that waited for the push.
    Words(Went),
}

impl Submitted {
    pub fn pr(&self) -> Option<&PullRequest> {
        match self {
            Submitted::Created(Opened { pr, .. })
            | Submitted::Open { pr, .. }
            | Submitted::Retargeted { pr, .. } => Some(pr),
            Submitted::Kept { .. } | Submitted::Linked { .. } | Submitted::Words(_) => None,
        }
    }

    /// What did not go as asked, a sentence each.
    pub fn unasked(&self) -> &[String] {
        match self {
            Submitted::Created(o) => &o.unasked,
            Submitted::Words(w) => &w.stays,
            _ => &[],
        }
    }

    pub fn branch(&self) -> Option<&str> {
        match self {
            Submitted::Created(Opened { pr, .. })
            | Submitted::Open { pr, .. }
            | Submitted::Retargeted { pr, .. } => Some(&pr.source_branch),
            Submitted::Kept { branch, .. } => Some(branch),
            Submitted::Linked { .. } | Submitted::Words(_) => None,
        }
    }
}

/// The push of `branch` alone, whatever is checked out: to `destination`, which it sits on from then on.
pub fn submit_onto(
    git: &Recording,
    forge: &dyn Forge,
    (branch, destination): (&str, Option<&str>),
    draft: bool,
    asks: &Asks,
) -> Result<Report<Submitted>> {
    let Some(onto) = destination else { return resubmit(git, forge, branch, draft, asks) };
    let went = submit_branch(git, forge, branch, onto, draft, asks)?;
    let goes = went.iter().filter_map(Submitted::pr).any(|pr| pr.destination_branch == onto);
    let elsewhere = Store::load(git)?.get(branch).is_some_and(|t| t.parent != onto);
    if elsewhere && (goes || went.stopped.is_none()) {
        progress::run(plan::title::track(branch, onto), || track_known(git, Some(forge), branch, onto))?;
    }
    Ok(went)
}

pub fn local_branches(git: &Git, store: &Store) -> Result<Vec<BranchInfo>> {
    let trunk = git.trunk()?;
    let refs = git.refs()?;
    let against = refs.newest(git, &trunk);
    let ahead = git.ahead_of_all(&against)?;
    let current = git.current_branch().unwrap_or_default();
    let mut tips: Vec<&crate::git::BranchTip> = refs.heads.values().filter(|t| t.branch != trunk).collect();
    tips.sort_by(|a, b| (b.committed, &a.branch).cmp(&(a.committed, &b.branch)));
    Ok(tips
        .into_iter()
        .map(|tip| {
            let commits = ahead.get(&tip.branch).copied().unwrap_or(0);
            let parent = store.get(&tip.branch).map(|t| t.parent.clone());
            let facts = Facts {
                commits,
                local: true,
                gone: tip.gone,
                landed: commits == 0 || tip.gone,
                on_origin: refs.origin_tip(&tip.branch).is_some(),
                placed: parent.is_some(),
                dismissed: store.is_dismissed(&tip.branch, &tip.sha),
                head: Some(tip.sha.clone()),
                ..Facts::default()
            };
            let state = match &parent {
                _ if facts.landed => BranchState::Merged,
                Some(_) => BranchState::Local { commits },
                None => BranchState::Branch { commits },
            };
            BranchInfo {
                branch: tip.branch.clone(),
                title: store
                    .get(&tip.branch)
                    .and_then(|t| t.title.clone())
                    .unwrap_or_else(|| tip.branch.clone()),
                subject: tip.subject.clone(),
                updated: tip.date.clone(),
                stacked: parent.as_ref().is_some_and(|p| store.is_tracked(p)),
                parent,
                pr: None,
                state,
                destinations: Vec::new(),
                offer: false,
                worktree: None,
                behind: false,
                current: tip.branch == current,
                base: false,
                facts,
                origin_only: Vec::new(),
            }
        })
        .collect())
}

pub fn branches(git: &Git, store: &Store) -> Result<Vec<BranchInfo>> {
    let mut out = local_branches(git, store)?;
    let trunk = git.trunk()?;
    let refs = git.refs()?;
    let against = refs.newest(git, &trunk);
    let mut remote: Vec<_> = git
        .remote_tips(&against)?
        .into_iter()
        .filter(|(tip, _)| tip.branch != trunk && !refs.exists(&tip.branch))
        .collect();
    remote.sort_by(|(a, _), (b, _)| (b.committed, &a.branch).cmp(&(a.committed, &b.branch)));
    out.extend(remote.into_iter().map(|(tip, commits)| {
        let facts =
            Facts { commits, local: false, landed: commits == 0, on_origin: true, ..Facts::default() };
        BranchInfo {
            title: tip.branch.clone(),
            branch: tip.branch,
            subject: tip.subject,
            updated: tip.date,
            stacked: false,
            parent: None,
            pr: None,
            state: if facts.landed { BranchState::Merged } else { BranchState::Branch { commits } },
            destinations: Vec::new(),
            offer: false,
            worktree: None,
            behind: false,
            current: false,
            base: false,
            facts,
            origin_only: Vec::new(),
        }
    }));
    Ok(out)
}

pub fn destinations(git: &Git, branch: &str) -> Result<Vec<String>> {
    let refs = git.refs()?;
    let store = Store::load(git)?;
    let holding = holding_fork(git, branch, &Holdings::default(), &Reach::default())?;
    Ok(destinations_among(&Moves::of(git, &store, branch, None)?, holding, &refs, &git.trunk()?))
}

pub(crate) fn holding_fork(git: &Git, branch: &str, held: &Holdings, reach: &Reach) -> Result<Vec<String>> {
    match fork_point(git, branch, held)? {
        Some(fork) => git.containing_ranked(&fork, reach),
        None => Ok(Vec::new()),
    }
}

/// The places a new pull request of a branch is offered. One that would be refused is none, and what it holds is.
pub(crate) fn destinations_among(
    moves: &Moves<'_>,
    holding: Vec<String>,
    refs: &Refs,
    trunk: &str,
) -> Vec<String> {
    let mut candidates = holding;
    candidates.extend(moves.held.first().filter(|b| !candidates.contains(b)).map(|b| b.to_string()));
    put_first(&mut candidates, &[cut_from(refs, moves.branch), moves.store.opens_onto.as_deref()]);
    nearest_and_trunk(moves, candidates, refs, trunk)
}

fn cut_from<'a>(refs: &'a Refs, branch: &str) -> Option<&'a str> {
    refs.head(branch)
        .and_then(|t| t.upstream.strip_prefix("origin/").or(Some(t.upstream.as_str())))
        .filter(|u| !u.is_empty() && *u != branch)
}

fn put_first(candidates: &mut Vec<String>, leads: &[Option<&str>]) {
    for lead in leads.iter().rev().flatten() {
        if let Some(at) = candidates.iter().position(|c| c == lead) {
            let b = candidates.remove(at);
            candidates.insert(0, b);
        }
    }
}

fn nearest_and_trunk(
    moves: &Moves<'_>,
    mut candidates: Vec<String>,
    refs: &Refs,
    trunk: &str,
) -> Vec<String> {
    let trunk = trunk.to_string();
    if !candidates.contains(&trunk) {
        candidates.push(trunk.clone());
    }
    let mut out: Vec<String> = Vec::new();
    for b in candidates {
        if b == moves.branch || (out.len() >= DESTINATIONS_OFFERED && b != trunk) {
            continue;
        }
        if refs.anywhere(&b) && moves.refuse_sitting(&b).is_ok() {
            out.push(b);
        }
    }
    out
}

fn fork_point(git: &Git, branch: &str, held: &Holdings) -> Result<Option<String>> {
    Ok(match held.of(git, branch)?.own {
        0 => None,
        own => git.fork_point_above(branch, own),
    })
}

const DESTINATIONS_OFFERED: usize = 6;

pub fn new_pr(git: &Recording, branch: &str, destination: Option<&str>) -> Result<Tracked> {
    let destination = match destination {
        Some(d) => d.to_string(),
        None => destinations(git, branch)?
            .into_iter()
            .next()
            .with_context(|| format!("nothing to open {branch} onto; name a destination"))?,
    };
    track(git, branch, &destination)
}

pub fn submit_local(
    git: &Recording,
    forge: &dyn Forge,
    branch: &str,
    parent: &str,
    draft: bool,
    asks: &Asks,
) -> Result<Report<Submitted>> {
    if !Store::load(git)?.is_tracked(branch) {
        progress::run(plan::title::track(branch, parent), || track_known(git, Some(forge), branch, parent))?;
    }
    submit_up_to(git, forge, branch, draft, asks)
}

fn submit_up_to(
    git: &Recording,
    forge: &dyn Forge,
    branch: &str,
    draft: bool,
    asks: &Asks,
) -> Result<Report<Submitted>> {
    let chain = placed::follow_push(git, forge, branch)?;
    submit_chain(git, forge, &mut look_at(git, forge, &names_in(&chain))?, &chain, draft, Opens::Last, asks)
}

pub fn submit_stack(
    git: &Recording,
    forge: &dyn Forge,
    top: &str,
    draft: bool,
    asks: &Asks,
) -> Result<Report<Submitted>> {
    let chain = placed::follow_push(git, forge, top)?;
    submit_chain(git, forge, &mut look_at(git, forge, &names_in(&chain))?, &chain, draft, Opens::Every, asks)
}

/// `submit_stack` of each of `tops` as one: one that cannot go keeps back all of them.
pub fn submit_named(
    git: &Recording,
    forge: &dyn Forge,
    tops: &[String],
    draft: bool,
    asks: &Asks,
) -> Result<Report<Submitted>> {
    let chain = placed::follow_pushes(git, forge, tops)?;
    submit_chain(git, forge, &mut look_at(git, forge, &names_in(&chain))?, &chain, draft, Opens::Every, asks)
}

/// What a push of `top` is of: that branch and what is under it, the lowest first, down to where one has an open pull
/// request. That one stays as it is with all below, as nobody named them.
pub fn push_chain(forge: &dyn Forge, store: &Store, top: &str) -> Result<Vec<(String, String)>> {
    let mut chain = stack_chain(store, top)?;
    if chain.len() == 1 || forge.kind() == ProviderKind::Local {
        return Ok(chain);
    }
    let prs = forge.prs_for_branches(&names_in(&chain))?;
    let is_open =
        |b: &str| prs.get(b).is_some_and(|p| p.state == PrState::Open && p.is_of(b) && !p.is_strangers());
    let under = &chain[..chain.len() - 1];
    let from = under.iter().rposition(|(b, _)| is_open(b)).map_or(0, |at| at + 1);
    Ok(chain.split_off(from))
}

/// `push_chain` of each of `tops` as one, parents first. Somebody else's pull request goes up by itself.
pub fn push_chains(
    git: &Git,
    forge: &dyn Forge,
    store: &Store,
    tops: &[String],
) -> Result<Vec<(String, String)>> {
    let mut all: Vec<(String, String)> = Vec::new();
    for top in tops {
        if let Some(pr) = pr_of(git, forge, top)?.filter(|pr| pr.state == PrState::Open && !pr.author_is_me) {
            bail!("#{} from {top} was opened by {}: push {top} by itself", pr.id, pr.author);
        }
        let chain = match store.is_tracked(top) {
            true => push_chain(forge, store, top)?,
            false => vec![(top.clone(), untracked_onto(git, forge, top)?)],
        };
        all.extend(chain);
    }
    all.sort();
    all.dedup();
    let mut parents_first = Vec::new();
    while !all.is_empty() {
        let is_low = |(_, on): &(String, String)| !all.iter().any(|(b, _)| b == on);
        parents_first.push(all.remove(all.iter().position(is_low).unwrap_or(0)));
    }
    Ok(parents_first)
}

fn stack_chain(store: &Store, top: &str) -> Result<Vec<(String, String)>> {
    if !store.is_tracked(top) {
        bail!("{top} is not tracked");
    }
    let mut names = store.ancestors(top);
    names.push(top.to_string());
    Ok(names.into_iter().map(|b| (b.clone(), store.get(&b).expect("tracked").parent.clone())).collect())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Opens {
    Last,
    Every,
}

pub(crate) enum Intent {
    Standing(PullRequest),
    Retarget(PullRequest),
    Create,
    Kept,
}

pub(crate) fn intent(git: &Git, forge: &dyn Forge, branch: &str, destination: &str) -> Result<Intent> {
    refuse_onto_itself(branch, destination)?;
    if forge.kind() == ProviderKind::Local {
        return Ok(Intent::Kept);
    }
    intent_by(pr_of(git, forge, branch)?, branch, destination)
}

fn refuse_onto_itself(branch: &str, destination: &str) -> Result<()> {
    if branch == destination {
        bail!("{branch} is its own destination; check out a feature branch");
    }
    Ok(())
}

/// The same on a host, by the pull request `branch` has there.
fn intent_by(pr: Option<PullRequest>, branch: &str, destination: &str) -> Result<Intent> {
    if let Some(pr) = pr {
        match pr.state {
            PrState::Open if !pr.author_is_me => {
                bail!(
                    "#{} from {branch} was opened by {}; not pushing over someone else's branch",
                    pr.id,
                    pr.author
                )
            }
            PrState::Open if pr.destination_branch == destination => return Ok(Intent::Standing(pr)),
            PrState::Open => return Ok(Intent::Retarget(pr)),
            PrState::Merged => bail!("#{} from {branch} is already merged; {AFTER_MERGE}", pr.id),
            _ => {}
        }
    }
    Ok(Intent::Create)
}

/// What a push does with each of `chain`, unless one of them may not be pushed at all.
fn intents(git: &Git, forge: &dyn Forge, store: &Store, chain: &[(String, String)]) -> Result<Vec<Intent>> {
    gone::refuse_push(git, forge, store, chain)?;
    let hosted = forge.kind() != ProviderKind::Local;
    let ask: Vec<&str> = chain.iter().filter(|(b, to)| hosted && b != to).map(|(b, _)| b.as_str()).collect();
    let prs = if ask.is_empty() { Default::default() } else { prs_of(git, forge, &ask)? };
    let stands = |(b, to): &&(String, String)| {
        prs.get(b).is_some_and(|p| p.state == PrState::Open && p.destination_branch == *to)
    };
    let moves: Vec<_> = chain.iter().filter(|c| !stands(c)).cloned().collect();
    let closed = |b: &str| {
        let pr =
            if hosted { forge.prs_for_branches(&[b]).ok().and_then(|mut prs| prs.remove(b)) } else { None };
        pr.is_some_and(|p| matches!(p.state, PrState::Declined | PrState::Superseded) && covers(git, &p, b))
    };
    refuse_any_swallowing(git, store, &moves, &closed)?;
    let of = |(b, to): &(String, String)| {
        refuse_onto_itself(b, to)?;
        // Where a person named another place, that is their answer.
        let sits = store.get(b).is_some_and(|t| t.parent == *to);
        if let Some(asks) = prs.get(b).filter(|_| sits).and_then(|p| placed::asks(git, store, b, p)) {
            return Err(asks.into());
        }
        if hosted { intent_by(prs.get(b).cloned(), b, to) } else { Ok(Intent::Kept) }
    };
    chain.iter().map(of).collect()
}

fn submit_chain(
    git: &Git,
    forge: &dyn Forge,
    look: &mut Look,
    chain: &[(String, String)],
    draft: bool,
    opens: Opens,
    asks: &Asks,
) -> Result<Report<Submitted>> {
    let store = Store::load(git)?;
    let plans = intents(git, forge, &store, chain)?;
    if opens == Opens::Last {
        unopened_parent(chain, &plans)?;
    }
    for ((branch, _), _) in chain.iter().zip(&plans).filter(|(_, i)| matches!(i, Intent::Create)) {
        if let Some(why) = asked::unseen(forge, &store, branch, asks) {
            return Ok(Report::stopped(Vec::new(), Stopped::at(branch, why, Next::Again)));
        }
    }
    let names: Vec<&str> = chain.iter().map(|(b, _)| b.as_str()).collect();
    missing_destinations(git, chain, &plans, &names)?;
    held_to_plan(git, &store, look, goes(look, chain, &plans), asks)?;
    for ((branch, destination), intent) in chain.iter().zip(&plans) {
        if matches!(intent, Intent::Create) {
            let (msg, _) = pr_text(git, &store, branch, Some(destination))?;
            if let Some(why) = crate::review::kept_files::media_refused(git, forge, branch, &msg.body)? {
                bail!("{branch}: {why}; nothing was pushed");
            }
            // One that a commit's message shows by its path is no artifact.
            crate::review::typed::none(&msg.body, "").with_context(|| {
                format!("{branch}: nothing was pushed. `{cli} pr {branch} description edit` takes a picture along", cli = crate::brand::CLI)
            })?;
            // A host that may refuse them is sent them before the branches, which would be left with no
            // pull request. `create_pr` finds them sent.
            if forge.files_go().may_be_refused() {
                crate::review::kept_files::send_local(git, forge, branch, &msg.body, &mut |_| {})
                    .with_context(|| format!("{branch}: nothing was pushed"))?;
            }
        }
    }
    let news: Vec<bool> = names.iter().map(|b| look.sends(b)).collect();
    let yes = Yes { puts_back: &asks.puts_back, ..Yes::default() };
    match plan::upload_step(look, &names) {
        Some(step) => progress::run(step, || upload(git, look, &names, &yes)),
        None => upload(git, look, &names, &yes),
    }
    .context("uploading the branches")?;

    let went: Vec<&str> = names.iter().zip(&news).filter(|(_, sent)| **sent).map(|(b, _)| *b).collect();
    let mut out = Vec::new();
    let mut left = chain.iter().zip(plans).zip(news);
    while let Some((((branch, destination), intent), sent)) = left.next() {
        let opens_it = matches!(intent, Intent::Create);
        let step = match intent {
            Intent::Standing(pr) => Ok(Submitted::Open { pr, sent }),
            Intent::Retarget(pr) => {
                points(forge, &pr, destination).map(|pr| Submitted::Retargeted { pr, sent })
            }
            Intent::Create => progress::run(plan::title::open_pr(branch, destination), || {
                create_pr(git, forge, (branch, destination), draft, &asks[branch].people)
            })
            .map(Submitted::Created),
            Intent::Kept => {
                Ok(Submitted::Kept { branch: branch.clone(), destination: destination.clone(), sent })
            }
        };
        let stops = match step {
            Ok(Submitted::Created(o)) if draft && !o.pr.draft => {
                let why = format!(
                    "a draft was asked for, and the host opened #{} ready for review. {}",
                    o.pr.id,
                    went_up(&went)
                );
                out.push(Submitted::Created(o));
                (why, Next::ByHand)
            }
            Ok(done) => {
                out.push(done);
                continue;
            }
            // It was up before it was refused, and is not taken back.
            Err(e) if opens_it => {
                let why = format!("{e:#}");
                (format!("{}. {}", why.trim_end_matches('.'), went_up(&went)), Next::Again)
            }
            Err(e) => (format!("{e:#}"), Next::Again),
        };
        // Those above it went up with it, and the next run finds nothing new on them.
        out.extend(left.filter_map(|((_, intent), sent)| match intent {
            Intent::Standing(pr) if sent => Some(Submitted::Open { pr, sent }),
            _ => None,
        }));
        note_places(git, &out);
        out.extend(words_along(git, forge, &out));
        return Ok(Report::stopped(out, Stopped::at(branch, stops.0, stops.1)));
    }
    note_places(git, &out);
    out.extend(words_along(git, forge, &out));
    out.extend(links::tell(forge, &asks.links, chain, &out));
    Ok(Report::ok(out))
}

/// Points `pr` at `onto`, where it still goes where it went as it was read.
fn points(forge: &dyn Forge, pr: &PullRequest, onto: &str) -> Result<PullRequest> {
    Deed::moves(pr, onto).run(forge, None)?;
    Ok(PullRequest { destination_branch: onto.to_string(), ..pr.clone() })
}

/// Nothing went wrong on the host where this is not written: the next read has it.
fn note_places(git: &Git, went: &[Submitted]) {
    let prs: Vec<PullRequest> = went.iter().filter_map(Submitted::pr).cloned().collect();
    if let Err(e) = placed::note_sent(git, &prs) {
        tracing::warn!(target: "murdock::stack", "where the pull requests go is not noted: {e:#}");
    }
}

/// Sends what waits here for each open pull request of a push that went.
fn words_along(git: &Git, forge: &dyn Forge, went: &[Submitted]) -> Vec<Submitted> {
    let open = went.iter().filter(|s| !matches!(s, Submitted::Created(_))).filter_map(Submitted::pr);
    open.filter_map(|pr| words::send_along(git, forge, pr.id)).map(Submitted::Words).collect()
}

/// What a push of `chain` does with each branch, as a plan keeps it.
pub(crate) fn goes(look: &Look, chain: &[(String, String)], intents: &[Intent]) -> Vec<Goes> {
    let one = |((branch, onto), intent): (&(String, String), &Intent)| {
        let (commit, over) = look.pair(branch)?;
        let pr = match intent {
            Intent::Create => Does::Opens,
            Intent::Standing(pr) => Does::Stands(pr.id),
            Intent::Retarget(pr) => Does::Points { pr: pr.id, from: pr.destination_branch.clone() },
            Intent::Kept => Does::Kept,
        };
        let (commit, over) = (commit.to_string(), over.map(str::to_string));
        Some(Goes { branch: branch.clone(), onto: onto.clone(), commit, over, pr })
    };
    chain.iter().zip(intents).filter_map(one).collect()
}

/// Refuses a push that is not the one its plan had: the branches, their commits, the tips they go over and what
/// becomes of each pull request. What says more of why it may not go comes first.
fn held_to_plan(git: &Git, store: &Store, look: &Look, now: Vec<Goes>, asks: &Asks) -> Result<()> {
    if asks.goes.is_empty() || now.iter().all(|g| asks.goes.contains(g)) {
        return Ok(());
    }
    let names: Vec<&str> = now.iter().map(|g| g.branch.as_str()).collect();
    look.refuse_unpulled(git, &names)?;
    look.refuse_untold(git, store, &names, &asks.puts_back)?;
    Err(plan::Moved.into())
}

fn look_at(git: &Git, forge: &dyn Forge, names: &[&str]) -> Result<Look> {
    let mut look = Look::ask(git, names)?;
    spare_merged(git, Some(forge), &mut look)?;
    Ok(look)
}

fn went_up(branches: &[&str]) -> String {
    match branches {
        [] => "This push sent no commits".into(),
        _ => format!(
            "{} went up to origin and stay{} there",
            crate::text::and(branches),
            if branches.len() == 1 { "s" } else { "" }
        ),
    }
}

fn names_in(chain: &[(String, String)]) -> Vec<&str> {
    chain.iter().map(|(b, _)| b.as_str()).collect()
}

pub(crate) fn unopened_parent(chain: &[(String, String)], plans: &[Intent]) -> Result<()> {
    let below = chain.len().saturating_sub(1);
    if let Some(((parent, _), _)) =
        chain.iter().zip(plans).take(below).find(|(_, plan)| matches!(plan, Intent::Create))
    {
        bail!(
            "{parent} has no pull request yet; push it first — a push opens only the pull request it was asked for"
        );
    }
    Ok(())
}

pub(crate) fn missing_destinations(
    git: &Git,
    chain: &[(String, String)],
    plans: &[Intent],
    names: &[&str],
) -> Result<()> {
    let mut wanted: Vec<&str> = Vec::new();
    for ((_, destination), plan) in chain.iter().zip(plans) {
        if matches!(plan, Intent::Standing(_) | Intent::Kept)
            || names.contains(&destination.as_str())
            || wanted.contains(&destination.as_str())
            || git.remote_tip("origin", destination).is_some()
        {
            continue;
        }
        wanted.push(destination);
    }
    if wanted.is_empty() {
        return Ok(());
    }
    let held = git.remote_heads("origin", &wanted)?;
    let mut absent: Vec<&str> = wanted.into_iter().filter(|d| !held.contains_key(*d)).collect();
    if absent.is_empty() {
        return Ok(());
    }
    absent.sort_unstable();
    let sources: Vec<String> = absent
        .iter()
        .map(|d| {
            let from: Vec<&str> =
                chain.iter().filter(|(_, dest)| dest == d).map(|(b, _)| b.as_str()).collect();
            format!("{} onto {d}", from.join(", "))
        })
        .collect();
    bail!(
        "origin has no {}; push {} first, or stack {} somewhere it has",
        absent.join(" and no "),
        absent.join(" and "),
        sources.join(" and "),
    )
}

fn create_pr(
    git: &Git,
    forge: &dyn Forge,
    (branch, destination): (&str, &str),
    draft: bool,
    who: &[Member],
) -> Result<Opened> {
    let mut store = Store::load(git)?;
    let (msg, _) = pr_text(git, &store, branch, Some(destination))?;
    // A local PR writes captions in Bitbucket's form; they go up in the one this host shows.
    let body = crate::artifact_files::caption::restyle(
        &msg.body,
        crate::artifact_files::caption::Style::of(forge.kind()),
    );
    let sent = crate::review::kept_files::send_local(git, forge, branch, &body, &mut |f| {
        if f.new {
            tracing::info!(target: "murdock::stack", "{branch}: sent {} to the host: {}", f.name, f.url);
        }
    })?;
    let req = CreatePr {
        source_branch: branch.to_string(),
        destination_branch: destination.to_string(),
        title: msg.subject,
        description: sent.text,
        draft,
        stays: told_stays(git, forge, branch)?,
    };
    let later = draft && forge.kind().tells_on_drafts();
    let tracked = store.branches.get_mut(branch);
    if let Some(t) = tracked.filter(|_| later && !who.is_empty()) {
        // Before it opens: an answer that is lost loses nobody.
        t.reviewers = Some(who.to_vec());
        store.save(git, &format!("reviewers of {branch} once it is ready"))?;
    }
    let ids: Vec<&str> = who.iter().filter(|_| !later).map(|m| m.id.as_str()).collect();
    let asked = forge.open_pr(&req, &ids)?;
    let name = |id: &str| who.iter().find(|m| m.id == id).map(|m| m.name.as_str());
    let (pr, mut unasked) = (asked.pr, asked::says(&asked.unasked, name));
    unasked.extend(crate::forge::charts::left_here(&req.description));
    if let Err(e) = crate::review::kept_files::record_sent(git, branch, pr.id, &sent.files) {
        tracing::warn!(target: "murdock::stack", "#{}: noting the pictures sent: {e:#}", pr.id);
    }
    if let Some(t) = store.branches.get_mut(branch)
        && (t.title.is_some() || t.description.is_some() || t.reviewers.is_some())
    {
        t.title = None;
        t.description = None;
        if !later {
            t.reviewers = None;
        }
        let wrote = store.save(git, &format!("pr text of {branch}: written to #{}", pr.id));
        let open = [vec![format!("#{} is open", pr.id)], unasked.clone()].concat().join(". ");
        wrote.context(open)?;
    }
    match crate::review::kept_files::publish(git, forge, branch, pr.id) {
        Ok(p) if p.waiting.is_some() => {
            tracing::warn!(target: "murdock::stack", "#{}: artifacts still queued: {}", pr.id, p.waiting.unwrap_or_default())
        }
        Ok(_) => {}
        Err(e) => tracing::warn!(target: "murdock::stack", "#{}: artifacts not published: {e:#}", pr.id),
    }
    Ok(Opened { pr, unasked })
}

/// Whether the host is told, as a pull request of `branch` opens, to leave the branch once that merges.
fn told_stays(git: &Git, forge: &dyn Forge, branch: &str) -> Result<bool> {
    Ok(forge.kind() == ProviderKind::Bitbucket && bases::Keep::of(git, forge)?.why(branch, Some(0)).is_some())
}

fn submit_branch(
    git: &Git,
    forge: &dyn Forge,
    branch: &str,
    destination: &str,
    draft: bool,
    asks: &Asks,
) -> Result<Report<Submitted>> {
    let chain = [(branch.to_string(), destination.to_string())];
    submit_chain(git, forge, &mut look_at(git, forge, &names_in(&chain))?, &chain, draft, Opens::Last, asks)
}

pub fn adopt(git: &Git, forge: &dyn Forge) -> Result<Vec<String>> {
    adopt_open_prs(git, forge, &mut Store::load(git)?, &forge.list_open_prs()?)
}

/// `store` as the `open` pull requests have it: each of mine is in it, and each branch sits where its own goes.
pub(super) fn as_open(git: &Git, forge: &dyn Forge, store: &mut Store, open: &[PullRequest]) -> Result<()> {
    for pr in open {
        join(git, store, pr)?;
    }
    placed::hear(git, forge, store, open);
    Ok(())
}

fn adopt_open_prs(
    git: &Git,
    forge: &dyn Forge,
    store: &mut Store,
    open: &[PullRequest],
) -> Result<Vec<String>> {
    let mut log = Vec::new();
    for pr in open {
        if !join(git, store, pr)? {
            continue;
        }
        let (b, parent) = (&pr.source_branch, &pr.destination_branch);
        store.save(git, &format!("adopt {b} onto {parent} (PR #{})", pr.id))?;
        log.push(format!("{b}: tracked onto {parent}, as #{} says", pr.id));
    }
    placed::note(git, store, open)?;
    let followed = placed::hear(git, forge, store, open);
    placed::save(git, store, &followed)?;
    log.extend(followed.iter().map(placed::Followed::to_string));
    Ok(log)
}

fn join(git: &Git, store: &mut Store, pr: &PullRequest) -> Result<bool> {
    let (b, parent) = (&pr.source_branch, &pr.destination_branch);
    if !pr.author_is_me || store.is_tracked(b) || !git.branch_exists(b) || !git.branch_exists(parent) {
        return Ok(false);
    }
    if b == parent || store.ancestors(parent).iter().any(|a| a == b) {
        return Ok(false);
    }
    // With no commit in common there is no base to note, and nothing to stack.
    let Some(base) = git.shared_commit(&git.newest(parent), b)? else { return Ok(false) };
    store.branches.insert(
        b.clone(),
        Tracked {
            parent: parent.clone(),
            base,
            adopted: true,
            on_host: Some(OnHost::of(pr)),
            ..Default::default()
        },
    );
    Ok(true)
}

/// `look`, with where origin has the branches of others that these go to: nothing else in a sync asks after them.
fn heard_under(git: &Git, store: &Store, open: &[&(String, PullRequest)], look: Look) -> Look {
    let trunk = git.trunk().unwrap_or_default();
    let on = open.iter().map(|(_, p)| p.destination_branch.as_str());
    let mut on: Vec<&str> = on.filter(|on| *on != trunk && !store.is_tracked(on)).collect();
    on.sort_unstable();
    on.dedup();
    if look.unasked().is_some() || !on.iter().any(|on| git.branch_exists(on)) {
        return look;
    }
    match Look::ask(git, &on) {
        Ok(mut under) => {
            under.note(git);
            look.and(under)
        }
        Err(e) => {
            tracing::warn!(target: "murdock::stack", "where origin has {} is not known: {e:#}", on.join(", "));
            look
        }
    }
}

/// What a sync says of an open pull request that shows something else than `b` as it sits here.
/// `open`: every open pull request of a branch here.
fn astray(
    git: &Git,
    store: &Store,
    look: &Look,
    (b, pr): (&str, &PullRequest),
    open: &[(String, PullRequest)],
) -> Option<String> {
    let t = store.get(b)?;
    let to = pr.destination_branch.as_str();
    let seen = |name: &str| match look.pair(name) {
        Some((_, over)) => over.map(str::to_string),
        None => git.remote_tip("origin", name),
    };
    let gone = look.unasked().is_none() && look.pair(to).is_some_and(|(_, over)| over.is_none());
    // Of what is under `b` here, the last that the pull request has.
    let under = seen(b).and_then(|at| git.merge_base(&at, &t.base).ok());
    let more = under.zip(seen(to)).is_some_and(|(under, into)| !git.is_ancestor(&under, &into));
    let sits = (to != t.parent).then_some(t.parent.as_str());
    (gone || more || sits.is_some()).then(|| {
        let over = seen(to);
        let lost = exact::lost_under(git, store, (b, to), over.as_deref());
        let theirs = open_from(open, to).filter(|p| !p.author_is_me).map(|p| p.author.as_str());
        said::astray((pr.id, to), b, sits, (gone, more, lost.is_ok_and(|lost| !lost.is_empty())), theirs)
    })
}

/// What each that merged sat on, before its branch goes or is taken for one that starts where it ended.
fn note_merged<'a>(git: &Git, store: &Store, prs: impl IntoIterator<Item = (&'a String, &'a PullRequest)>) {
    for (b, pr) in prs.into_iter().filter(|(_, pr)| pr.state == PrState::Merged) {
        let head = pr.source_commit.as_deref().and_then(|head| git.commit_id(head).ok());
        if let Some((head, base)) = head.and_then(|head| Some((head.clone(), store.sat_on(git, b, &head)?))) {
            git.note_own(pr.id, &head, &base);
        }
    }
}

fn heal(git: &Git, store: &mut Store) -> Result<Vec<String>> {
    let mut log = Vec::new();
    for (b, tip) in to_heal(git, store)? {
        let t = store.branches.get_mut(&b).expect("listed");
        t.base = tip.clone();
        let parent = t.parent.clone();
        log.push(format!("{b}: already rebased onto {parent}, base updated"));
        store.save(git, &format!("heal {b}: already on {parent}'s tip {}", twelve(&tip)))?;
    }
    Ok(log)
}

/// The branches that are on their parent as it is now and not noted so, with where that is.
pub(crate) fn to_heal(git: &Git, store: &Store) -> Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut holding: std::collections::HashMap<String, std::collections::HashSet<String>> =
        Default::default();
    for b in store.topological() {
        let Some(t) = store.get(&b).cloned() else { continue };
        if !git.branch_exists(&b) || !git.branch_exists(&t.parent) {
            continue;
        }
        let parent_tip = git.rev_parse(&git.newest(&t.parent))?;
        if parent_tip == t.base {
            continue;
        }
        if !holding.contains_key(&parent_tip) {
            holding.insert(parent_tip.clone(), git.branches_holding(&parent_tip)?);
        }
        if holding[&parent_tip].contains(&b) && !exact::has_old(git, store, &t, &parent_tip) {
            out.push((b, parent_tip));
        }
    }
    Ok(out)
}

/// Takes in what origin has of trunk, which only goes forward here.
pub fn pull_trunk(git: &Recording, branch: &str) -> Result<()> {
    if branch != git.trunk()? {
        bail!("{branch} is not trunk");
    }
    git.fast_forward_branch("origin", branch)
}

/// Folds `patch` into the newest commit of `branch`, which `git` has checked out.
pub fn amend(git: &Recording, branch: &str, patch: &str) -> Result<String> {
    if git.current_branch()? != branch {
        bail!("{branch} is not checked out any more");
    }
    git.apply_and_amend(patch)
}

pub fn push_trunk(git: &Recording, branch: &str, puts_back: &[Back]) -> Result<String> {
    let trunk = git.trunk()?;
    if branch != trunk {
        bail!("{branch} is not trunk");
    }
    let mut look = progress::run(plan::title::fetch(&trunk), || Look::ask(git, &[&trunk]))?;
    look.note(git);
    let remote = format!("origin/{trunk}");
    let (here, over) = look.pair(&trunk).with_context(|| format!("{trunk}: no such branch here"))?;
    let at = over.with_context(|| format!("origin has no {trunk}"))?;
    let ahead = git.subjects(at, here).unwrap_or_default().len();
    if ahead == 0 {
        bail!("{remote} already has everything on {trunk}");
    }
    let behind = git.subjects(here, at).map(|s| s.len()).unwrap_or(0);
    if behind > 0 {
        bail!("{remote} has {behind} commits {trunk} does not; pull them first");
    }
    progress::run(plan::title::push_plain(&trunk), || {
        upload(git, &mut look, &[&trunk], &Yes { puts_back, ..Yes::default() })
    })?;
    Ok(format!("Pushed {ahead} commit{} to {trunk}", crate::text::plural(ahead)))
}

/// Why nothing of `branch` goes over `there`, what origin has of it: with no commit of its own, such a push only takes
/// commits off.
pub fn only_behind(git: &Git, branch: &str, there: &str) -> Option<String> {
    let more =
        git.is_ancestor(branch, there).then(|| git.subjects(branch, there).map_or(0, |all| all.len()))?;
    (more > 0).then(|| {
        let them = if more == 1 { "it" } else { "them" };
        format!(
            "{branch} has nothing of its own to push: origin has {more} commit{} on top of it. Pull {branch} to take {them} in",
            crate::text::plural(more)
        )
    })
}

/// `seen`: the commit of origin that was shown to go. Another one there now stops it.
pub fn push_over_seen(
    git: &Recording,
    forge: Option<&dyn Forge>,
    branch: &str,
    seen: &str,
    yes: &Yes,
) -> Result<String> {
    let mut look = progress::run(plan::title::fetch(branch), || Look::ask(git, &[branch]))?;
    look.note(git);
    let over = look.pair(branch).and_then(|(_, over)| over);
    let remote = over.context("origin does not have the branch")?.to_string();
    if yes.commit.is_some_and(|shown| look.pair(branch).is_none_or(|(now, _)| now != shown)) {
        return Err(plan::Moved.into());
    }
    if seen != remote {
        bail!("someone pushed to {branch} while you were looking; nothing was pushed. Look again");
    }
    if let Some(why) = only_behind(git, branch, &remote) {
        bail!(why);
    }
    look.over = true;
    // The commit can be the one that was shown and its pull request somebody else's by now.
    forge.into_iter().for_each(|forge| forge.forget_list());
    spare_merged(git, forge, &mut look)?;
    let step = progress::step(plan::title::push_over(branch));
    upload_over(git, &mut look, branch, yes)?;
    step.done();
    Ok(with_words(git, forge, branch, format!("Pushed {branch} over origin's {}", twelve(&remote))))
}

/// `said` of a push of `branch`, and what became of the text that waited for it.
fn with_words(git: &Git, forge: Option<&dyn Forge>, branch: &str, said: String) -> String {
    let Some(forge) = forge else { return said };
    let open = pr_of(git, forge, branch).ok().flatten().filter(|pr| pr.state == PrState::Open);
    let went = open.and_then(|pr| words::send_along(git, forge, pr.id));
    [vec![said], went.map(|w| w.lines()).unwrap_or_default()].concat().join(". ")
}

/// `seen`: the commit it was shown at. One made since keeps it.
pub fn delete_seen(git: &Recording, forge: &dyn Forge, branch: &str, seen: &str) -> Result<String> {
    delete_with(git, forge, (branch, seen), alone::goes_along(git, forge, branch)?)
}

fn is_still(git: &Git, branch: &str, at: &str) -> Result<()> {
    match git.rev_parse(branch)? == at {
        true => Ok(()),
        false => bail!("{branch} has a commit since. Try again"),
    }
}

/// `along`: its commits go on in what sits on it.
fn delete_with(
    git: &Recording,
    forge: &dyn Forge,
    (branch, tip): (&str, &str),
    along: bool,
) -> Result<String> {
    let trunk = git.trunk()?;
    if branch == trunk {
        bail!("{branch} is trunk");
    }
    if !git.branch_exists(branch) {
        bail!("no local branch {branch}");
    }
    if let Some(pr) = pr_of(git, forge, branch)?
        && pr.state == PrState::Open
    {
        bail!("#{} from {branch} is still open; decline it first", pr.id);
    }
    drop_branch(git, forge, (branch, tip), along)
}

/// The branch, with the commit it is done at: one made since keeps it, and its worktree.
fn drop_branch(git: &Git, forge: &dyn Forge, (branch, tip): (&str, &str), along: bool) -> Result<String> {
    is_still(git, branch, tip)?;
    let mut store = Store::load(git)?;
    refuse_while_it_waits(git, &store, branch)?;
    refuse_while_kept(git, branch)?;
    let trunk = git.trunk()?;
    let left = parent_gone(git, Some(forge), &store, branch)?;
    let parent = left
        .as_ref()
        .map(|gone| gone.onto.clone())
        .or_else(|| store.get(branch).map(|t| t.parent.clone()))
        .unwrap_or_else(|| trunk.clone());
    let along = along || left.as_ref().is_some_and(|gone| !gone::needs_none(git, Some(forge), gone, branch));
    let mut said = Vec::new();
    if let Some(path) = git.worktree_of(branch)? {
        progress::run(plan::title::remove_worktree(&path), || git.remove_worktree(&path))?;
        said.push(format!("worktree at {} removed", path.display()));
    }
    if git.branch_here().ok().as_deref() == Some(branch) {
        guard_unfinished(git)?;
        if let Err(why) = leave_for_trunk(git, branch, &trunk) {
            bail!("{branch} is checked out here, and {why}; check out another branch first");
        }
    }
    for c in store.children(branch) {
        if let Some(ct) = store.branches.get_mut(&c) {
            ct.parent = parent.clone();
            // What is nowhere else goes along with it, or its next restack would drop that.
            if along && git.branch_exists(&c) {
                ct.base = git.merge_base(&git.newest(&parent), &c)?;
            }
        }
        if let Some(pr) = pr_of(git, forge, &c)?
            && pr.state == PrState::Open
            && pr.destination_branch == branch
        {
            match is_off_origin(git, &trunk, &parent) {
                true => said.push(said::stays_onto(pr.id, branch, &parent)),
                false => {
                    let went = points(forge, &pr, &parent)?;
                    store.branches.entry(c.clone()).and_modify(|t| t.on_host = Some(OnHost::of(&went)));
                }
            }
        }
        said.push(format!("{c} now stacks on {parent}"));
    }
    let gone = progress::run(plan::title::delete_branch(branch), || git.delete_branch(branch, tip));
    if let Err(e) = gone {
        store.save(git, &format!("{branch} kept, with nothing on it"))?;
        let mut raw = crate::notice::GitSaid::default();
        said.insert(0, format!("{branch} was kept: {}", raw.plain(&e)));
        bail!(raw.after(said.join("; ")));
    }
    // Where its commits go along nothing drops them, and one that did not merge was let go of by a person.
    let merged = pr_of(git, forge, branch)?.filter(|p| p.state == PrState::Merged);
    if let Some(pr) = merged.filter(|_| !along) {
        lets_go(git, &mut store, (branch, tip), Some(&pr))?;
    }
    store.forget(branch);
    store.dismissed.remove(branch);
    store.save(git, &format!("delete {branch} (was {})", twelve(tip)))?;
    let mut out = format!("Deleted {branch} (was {})", twelve(tip));
    for s in said {
        out.push_str("; ");
        out.push_str(&s);
    }
    Ok(out)
}

/// Whether origin says that it has no branch `to`, so that a host points no pull request at it.
fn is_off_origin(git: &Git, trunk: &str, to: &str) -> bool {
    to != trunk
        && git.has_origin().is_ok_and(|has| has)
        && git.remote_heads("origin", &[to]).is_ok_and(|there| there.is_empty())
}

/// Somebody else's open pull request that goes to `branch`: deleting the branch would move it.
fn theirs_onto<'a>(infos: impl IntoIterator<Item = &'a BranchInfo>, branch: &str) -> Option<&'a PullRequest> {
    let mut prs = infos.into_iter().filter_map(|i| i.pr.as_ref());
    prs.find(|p| p.state == PrState::Open && !p.author_is_me && p.destination_branch == branch)
}

/// What clean up is for (`stacking-model.md` 26).
pub struct Residue<'a> {
    pub goes: Vec<String>,
    /// Finished too, and somebody else's open pull request goes to it.
    pub kept: Vec<(String, &'a PullRequest)>,
}

/// The window, the phone and the command line all ask here. A branch of `infos` goes by what is said of it there,
/// and one that `here` found trunk to hold whole only where nothing is.
pub fn residue<'a>(
    infos: impl IntoIterator<Item = &'a BranchInfo> + Clone,
    here: Option<&BranchStatus>,
) -> Residue<'a> {
    let mut goes = finished(infos.clone());
    let known = |b: &String| infos.clone().into_iter().any(|i| i.branch == *b);
    let held = here.iter().flat_map(|st| st.merged_away.iter().filter(|b| **b != st.branch));
    goes.extend(held.filter(|b| !known(b)).cloned());
    let mut kept = Vec::new();
    goes.retain(|b| match theirs_onto(infos.clone(), b) {
        Some(pr) => {
            kept.push((b.clone(), pr));
            false
        }
        None => true,
    });
    Residue { goes, kept }
}

fn finished<'a>(infos: impl IntoIterator<Item = &'a BranchInfo>) -> Vec<String> {
    let done = |i: &&BranchInfo| {
        matches!(i.state, BranchState::Merged | BranchState::Declined) || i.facts.gone || i.facts.landed
    };
    infos
        .into_iter()
        .filter(|i| {
            i.facts.local && !i.base && !i.facts.kept && i.state.mine() && i.state != BranchState::Conflict
        })
        .filter(done)
        .filter(|i| i.pr.as_ref().is_none_or(|p| p.state != PrState::Open))
        .map(|i| i.branch.clone())
        .collect()
}

pub fn clean_up(git: &Recording, forge: &dyn Forge, branches: &[String]) -> Result<Report> {
    clean_up_as(git, forge, branches, None)
}

/// The same for what somebody saw and no more: a branch that changed since stays.
pub fn clean_up_shown(git: &Recording, forge: &dyn Forge, shown: &cleanup::Shown) -> Result<Report> {
    let branches: Vec<String> = shown.tips.keys().cloned().collect();
    clean_up_as(git, forge, &branches, Some(shown))
}

/// Why `b` is not what somebody saw any more.
fn changed_since(git: &Git, forge: &dyn Forge, b: &str, shown: &cleanup::Shown) -> Result<Option<String>> {
    if !git.branch_exists(b) {
        return Ok(Some(format!("{b} was deleted meanwhile")));
    }
    if let Some(at) = git.worktree_of(b)?.filter(|at| shown.trees.get(b) != Some(at)) {
        return Ok(Some(format!(
            "{b} is kept: a worktree at {} has it open since you looked. Clean up again to see it",
            at.display()
        )));
    }
    if shown.tips.get(b) != Some(&git.rev_parse(b)?) {
        return Ok(Some(format!(
            "{b} is kept: it has moved since you looked. Clean up again to see it as it is"
        )));
    }
    for pr in open_into(git, forge, &Store::load(git)?, b)? {
        if !shown.prs.contains(&pr) {
            return Ok(Some(format!(
                "{b} is kept: #{pr} goes to it since you looked. Clean up again to see it"
            )));
        }
    }
    Ok(None)
}

/// The open pull requests that go to `b`, of what sits on it.
fn open_into(git: &Git, forge: &dyn Forge, store: &Store, b: &str) -> Result<Vec<u64>> {
    let mut all = Vec::new();
    for c in store.children(b) {
        let open = pr_of(git, forge, &c)?.filter(|p| p.state == PrState::Open && p.destination_branch == b);
        all.extend(open.map(|p| p.id));
    }
    Ok(all)
}

/// Why `b` is not deleted, where what it sits on was to go first and is here still: a pull request that goes to `b`
/// would not go where somebody read.
fn waits_under(git: &Git, forge: &dyn Forge, b: &str, shown: &cleanup::Shown) -> Result<Option<String>> {
    let store = Store::load(git)?;
    let under = store.get(b).map(|t| t.parent.clone());
    let Some(under) = under.filter(|p| shown.tips.contains_key(p) && git.branch_exists(p)) else {
        return Ok(None);
    };
    let first = open_into(git, forge, &store, b)?.into_iter().next();
    let says =
        |pr| format!("{b} is kept: #{pr} goes to it, and {under} under it stays. Clean up again to see it");
    Ok(first.map(says))
}

fn clean_up_as(
    git: &Recording,
    forge: &dyn Forge,
    branches: &[String],
    shown: Option<&cleanup::Shown>,
) -> Result<Report> {
    let mut done = Vec::new();
    let mut left = Vec::new();
    let mut refused = Vec::new();
    let mut raw = crate::notice::GitSaid::default();
    let keep = bases::Keep::of(git, forge)?;
    let mut still = Vec::new();
    for b in branches {
        match shown.map_or(Ok(None), |shown| changed_since(git, forge, b, shown))? {
            Some(why) => left.push(Left::of(b, why)),
            // Its folder was not named to anybody.
            None if shown.is_none() && git.worktree_of(b)?.is_some() => {
                left.push(Left::of(b, effect::in_a_worktree(b)))
            }
            None => still.push(b.clone()),
        }
    }
    // What sits on another goes after it, so that a pull request is moved past both.
    let order = Store::load(git)?.topological();
    still.sort_by_key(|b| order.iter().position(|o| o == b));
    let branches = &still;
    let cleans = alone::cleans(git, forge, branches)?;
    for b in branches {
        if let Some(why) = keep.told(b) {
            left.push(Left::of(b, why.says(b)));
            continue;
        }
        if let Some(why) = cleans.kept.get(b) {
            left.push(why.clone());
            continue;
        }
        if let Some(why) = shown.map_or(Ok(None), |shown| waits_under(git, forge, b, shown))? {
            left.push(Left::of(b, why));
            continue;
        }
        let shown = shown.and_then(|shown| shown.tips.get(b));
        let at = shown.or(cleans.at.get(b)).map_or("", String::as_str);
        match delete_with(git, forge, (b, at), cleans.along.contains_key(b)) {
            Ok(line) => done.push(line),
            Err(e) => refused.push(format!("{b}: {}", raw.plain(&e))),
        }
    }
    let reason = raw.after(refused.join("; "));
    let ran = match refused.is_empty() {
        true => Report::ok(done),
        false => Report::stopped(done, Stopped { at: None, reason, next: Next::ByHand }),
    };
    Ok(Report { left, ..ran })
}

/// What it would do to a pull request that undo cannot take back is left, and is in [`Report::asks`].
pub fn sync(git: &Recording, forge: &dyn Forge) -> Result<Report> {
    sync_agreed(git, forge, &[])
}

/// The same, with a yes to these.
pub fn sync_agreed(git: &Recording, forge: &dyn Forge, agreed: &[Deed]) -> Result<Report> {
    sync_told(git, forge, (agreed, None, &bases::Stay::new()), true)
}

/// The sync after a merge, which does what a person was shown and no more: a branch that is new here since or has
/// other commits stays where it is, with what sits on it, and is named.
pub fn sync_after_merge(
    git: &Recording,
    forge: &dyn Forge,
    agreed: &effect::Agreed,
    all_due: bool,
) -> Result<Report> {
    let mut report = sync_told(git, forge, (&agreed.deeds, Some(agreed), &agreed.stay), all_due)?;
    if !agreed.then_gone.is_empty() {
        delete_left(git, forge, &agreed.then_gone, &mut report);
    }
    Ok(report)
}

/// Those of `branches` that merged and are still on origin go, now that the sync moved what went to them.
fn delete_left(git: &Git, forge: &dyn Forge, branches: &[String], report: &mut Report) {
    let names: Vec<&str> = branches.iter().map(String::as_str).collect();
    let left = git.remote_heads("origin", &names).and_then(|there| {
        let left: Vec<&str> = names.into_iter().filter(|b| there.contains_key(*b)).collect();
        Ok(if left.is_empty() { Vec::new() } else { forge.prs_for_branches(&left)?.into_values().collect() })
    });
    let left = left.and_then(|left: Vec<PullRequest>| Ok((left, Store::load(git)?)));
    let (left, store) = match left {
        Ok(read) => read,
        Err(e) => {
            report.done.push(format!(
                "{} may still be on {}: {e:#}",
                branches.join(", "),
                forge.kind().label()
            ));
            return;
        }
    };
    let goes = |p: &&PullRequest| {
        p.state == PrState::Merged && !p.from_fork && !store.keeps(&p.source_branch, Some(p.id))
    };
    for pr in left.iter().filter(goes) {
        let branch = pr.source_branch.clone();
        let head = pr.source_commit.as_deref();
        let by_push = |head: &str| git.delete_remote_branch("origin", &branch, &git.commit_id(head)?);
        let gone = match forge.capabilities().deletes_source_on_merge {
            // It deletes only as it merges.
            true => crate::forge::rules::delete_merged_by(forge, pr, head, by_push),
            false => crate::forge::rules::delete_merged(forge, pr, head),
        };
        report.done.extend(match gone {
            Err(stays) => Some(stays),
            // One that is gone here too is said once.
            Ok(()) => {
                let here = Effect::Delete { branch: branch.clone() }.to_string();
                (!report.done.contains(&here)).then(|| Effect::DeleteOnHost { branch }.to_string())
            }
        });
    }
}

fn sync_told(git: &Recording, forge: &dyn Forge, to: Told<'_>, all_due: bool) -> Result<Report> {
    guard_rebase(git)?;
    sync_inner(git, forge, true, to, all_due, None)
}

/// Nobody asked for it, so beside an unfinished rebase it does nothing and says nothing.
pub fn tidy(git: &Recording, forge: &dyn Forge) -> Result<Report> {
    match git.rebase_in_progress() {
        true => Ok(Report::ok(Vec::new())),
        false => tidy_agreed(git, forge, &[]),
    }
}

pub fn tidy_agreed(git: &Recording, forge: &dyn Forge, agreed: &[Deed]) -> Result<Report> {
    sync_inner(git, forge, false, (agreed, None, &bases::Stay::new()), true, None)
}

/// The same by what origin has just answered, or why it did not. It is asked again only before a branch goes.
pub fn tidy_heard(git: &Recording, forge: &dyn Forge, heard: Result<&Heard, &str>) -> Result<Report> {
    sync_inner(git, forge, false, (&[], None, &bases::Stay::new()), true, Some(heard))
}

/// The branches whose place on origin the rows go by: each one here, what each sits on, and trunk.
pub fn told_by_origin(git: &Git) -> Result<HashSet<String>> {
    let parents = Store::load(git)?.branches.into_values().map(|t| t.parent);
    Ok(git.refs()?.heads.into_keys().chain(parents).chain([git.trunk()?]).collect())
}

/// Each with how its commits landed, where its own pull request goes there too.
fn carried_by_a_child(
    (git, forge): (&Git, &dyn Forge),
    store: &Store,
    trunk: &str,
    prs: &Prs,
) -> std::collections::BTreeMap<String, Option<String>> {
    let head = |b: &str| {
        let sent = prs.get(b).and_then(|p| {
            alone::ended_on(git, p).or_else(|| p.source_commit.clone().filter(|s| !s.is_empty()))
        });
        sent.or_else(|| git.remote_tip("origin", b)).unwrap_or_else(|| b.to_string())
    };
    let mut out = std::collections::BTreeMap::new();
    for (c, pr) in prs.iter().filter(|(_, p)| p.state == PrState::Merged) {
        let under = store.ancestors(c);
        let base = store.get(under.first().unwrap_or(c)).map(|t| t.parent.as_str());
        if pr.destination_branch != trunk && Some(pr.destination_branch.as_str()) != base {
            continue;
        }
        let to = &pr.destination_branch;
        let there = |p: &PullRequest| p.destination_branch == *to || under.contains(&p.destination_branch);
        // What it ended on is a guess then, and a teammate may have taken what is under it off that.
        let past = alone::merged_past(git, pr);
        let went_in = |b: &str| {
            let base = store.get(b).map_or("", |t| t.base.as_str());
            !past || alone::went_in(git, forge, pr, (base, &head(b), &git.newest(to)))
        };
        for b in &under {
            if let Some(p) = prs.get(b).filter(|p| matches!(p.state, PrState::Open | PrState::Declined))
                && git.is_ancestor(&head(b), &head(c))
                && went_in(b)
            {
                let why = || format!("its commits landed with #{} into {to}", pr.id);
                out.insert(b.clone(), there(p).then(why));
            }
        }
    }
    out
}

/// What a sync was told: the yeses, and after a merge the branches it was shown with, each at its commit, and why
/// some of what merged stays.
type Told<'a> = (&'a [Deed], Option<&'a effect::Agreed>, &'a bases::Stay);

/// `all_due`: nothing stopped before what one of `agreed` waits for.
fn sync_inner(
    git: &Git,
    forge: &dyn Forge,
    restack: bool,
    (agreed, shown, stay): Told<'_>,
    all_due: bool,
    heard: Option<Result<&Heard, &str>>,
) -> Result<Report> {
    let asks = heard.is_none() && git.has_origin()?;
    let mut s = Syncing {
        shown: shown.map(|agreed| agreed.tips.clone()),
        known: shown.is_some_and(|agreed| agreed.known),
        acted: Vec::new(),
        git,
        forge,
        restack,
        began: Store::default(),
        store: Store::load(git)?,
        trunk: git.trunk()?,
        original: git.current_branch()?,
        log: Vec::new(),
        left: Vec::new(),
        into: shown.map(|agreed| agreed.into.clone()).unwrap_or_default(),
        agreed,
        stay,
        asks: Vec::new(),
        landed: Vec::new(),
        open: Vec::new(),
        added: Vec::new(),
        unseen: Vec::new(),
        there: None,
        asked_before: asks || matches!(heard, Some(Ok(_))),
        asked_in_vain: false,
        brought: Default::default(),
        then_gone: shown.map(|agreed| agreed.then_gone.clone()).unwrap_or_default(),
        to_stay: shown.map(|agreed| agreed.only_here.clone()).unwrap_or_default(),
        follow: shown.map(|agreed| agreed.follow.clone()),
        beside: shown.map(|agreed| agreed.beside.clone()).unwrap_or_default(),
        trees: shown.map(|agreed| agreed.trees.clone()).unwrap_or_default(),
        told: Vec::new(),
        only_here: HashSet::new(),
        stays: Vec::new(),
        just: Default::default(),
    };
    // Read before origin is asked, and asked beside the rest, so that it takes no time of its own.
    let seen = match heard {
        Some(Ok(heard)) => heard.seen.clone(),
        _ if asks => git.seen_on("origin")?,
        _ => Default::default(),
    };
    let cost = crate::trace::current();
    let (found, there) = std::thread::scope(|scope| {
        let there = (asks && !seen.is_empty()).then(|| {
            crate::work::spawn_scoped(scope, "origin", || {
                let _billed = cost.map(crate::trace::attach);
                git.there_now("origin")
            })
        });
        match heard {
            None if asks => s.fast_forward_trunk(true),
            Some(Ok(heard)) => {
                s.log.extend(heard.unfetched.clone());
                s.fast_forward_trunk(false)
            }
            Some(Err(why)) => s.log.push(why.to_string()),
            None => {}
        }
        let found = s.read_prs();
        anyhow::Ok((
            found,
            there.map(|there| there.join().unwrap_or_else(|_| Err(anyhow::anyhow!("panicked")))),
        ))
    })?;
    let there = there.or_else(|| Some(Ok(heard?.ok()?.there.clone())));
    let found = found?;
    exact::note_seen(git, &mut s.store)?;
    s.began = s.store.clone();
    let found = s.without_absent(found)?;
    let there = there.map(|there| there.map(|there| s.there = Some(there)));
    s.forget_kept(&found)?;
    let (prs, mut moved) = s.start_new_drafts(found)?;
    // A draft again that the merge has nothing to do with: no window says that it moves.
    moved.retain(|b| s.follow.as_ref().is_none_or(|all| all.contains(b)));
    s.note_deleted()?;
    let retired = s.retire_landed(&prs)?;
    if let Some(there) = there {
        if retired.is_ok() {
            s.leave_what_merged();
        }
        let there = there.map(|()| s.there.take().unwrap_or_default());
        match there.and_then(|there| git.forget_gone("origin", &seen, &there, &s.trunk)) {
            Ok(gone) => tracing::info!(target: "murdock::git", ?gone, "what origin no longer has"),
            Err(e) => tracing::warn!(target: "murdock::git", "nothing seen on origin is forgotten: {e:#}"),
        }
        if let Err(e) = git.let_go_of_old() {
            tracing::warn!(target: "murdock::git", "what is kept of deleted branches stays: {e:#}");
        }
    }
    match retired {
        Ok(reparented) => {
            moved.extend(reparented);
            let went: Vec<PullRequest> = s.open.iter().map(|(_, p)| p.clone()).collect();
            placed::note(git, &mut s.store, &went)?;
        }
        Err(stop) => {
            let moved = s.shown.unwrap_or_default();
            return Ok(Report { asks: s.asks, left: s.left, moved, ..Report::stopped(s.log, stop) });
        }
    }
    if s.shown.is_some() {
        s.say_kept(&prs);
    }
    let (original, asks) = (s.original.clone(), std::mem::take(&mut s.asks));
    let unused = if all_due { s.unused() } else { None };
    let (unseen, mut left) = (std::mem::take(&mut s.unseen), std::mem::take(&mut s.left));
    s.stays = left.iter().map(|l| l.branch.clone()).collect();
    let asked_for = restack && s.shown.is_none();
    let mut report = if restack { s.restack_moved(&moved)? } else { Report::ok(s.log) };
    left.append(&mut report.left);
    // Its button stands at the end of what is said.
    left.sort_by_key(|l| l.cleans);
    if asked_for {
        report.done.extend(gone::lines(git, forge, &Store::load(git)?));
    }
    report.stopped = report.stopped.into_iter().chain(unseen).chain(unused).reduce(Stopped::and);
    report.done.extend(git.current_branch().ok().filter(|now| *now != original).map(|now| {
        let gone = !git.branch_exists(&original);
        said::on_another(&now, gone.then_some(&original))
    }));
    Ok(Report { asks, left, ..report })
}

type Prs = std::collections::BTreeMap<String, PullRequest>;

/// Where a branch landed, or lands in a merge that is about to run and deletes it.
type Lands<'a> = &'a dyn Fn(&str) -> Option<(&'a str, bool)>;

/// Whether the pull request of what sat on `b`, which landed, is to go `onto` the branch under it: where it goes to
/// `b` still, or to where the host took it. One a person took elsewhere stays there, and as a person may have taken
/// it to that same place, only a sync somebody asked for, or the one after a merge, moves that one.
fn follows(
    git: &Git,
    host: ProviderKind,
    p: &PullRequest,
    (b, onto): (&str, &str),
    lands: Lands<'_>,
) -> bool {
    let to = p.destination_branch.as_str();
    p.state == PrState::Open && to != onto && (to == b || host_moved(git, host, (b, to), lands))
}

/// Where a pull request onto `onto` goes: there, or to where that went, by itself or with what it went into, as one that
/// merged and is `gone` from origin takes none. It may have commits since, and be a draft here.
fn goes_on(forge: &dyn Forge, gone: &dyn Fn(&str) -> bool, onto: &str) -> Result<String> {
    let (mut at, mut seen) = (onto.to_string(), Vec::new());
    while gone(&at) && !seen.contains(&at) {
        let pr = forge.prs_for_branches(&[&at])?.remove(&at);
        let Some(pr) = pr.filter(|p| p.state == PrState::Merged) else { return Ok(at) };
        seen.push(std::mem::replace(&mut at, pr.lands_on().to_string()));
    }
    Ok(if seen.contains(&at) { onto.to_string() } else { at })
}

/// Whether the host moves what goes to a branch to where that merged, once it is gone there (`docs/hosts.md`).
fn moves_by_itself(host: ProviderKind) -> bool {
    matches!(host, ProviderKind::GitHub | ProviderKind::GitLab)
}

/// Whether the host itself moves what goes to `b` on to `to`.
fn host_moved(git: &Git, host: ProviderKind, (b, to): (&str, &str), lands: Lands<'_>) -> bool {
    if !moves_by_itself(host) {
        return false;
    }
    let (mut at, mut seen, mut left) = (b, Vec::new(), Vec::new());
    while at != to {
        let Some((under, goes)) = lands(at).filter(|_| !seen.contains(&at)) else { return false };
        seen.push(at);
        left.extend((!goes).then_some(at));
        at = under;
    }
    let there = git.pushes_to("origin").and_then(|origin| git.remote_heads(&origin, &left));
    there.is_ok_and(|there| there.is_empty())
}

/// `e`: why it is not where origin has it. `again`: what brings it there once that is put right.
fn not_updated(b: &str, e: anyhow::Error, again: &str) -> Left {
    if e.is::<crate::git::NotThere>() {
        return said::deleted_there(b, &[], None);
    }
    let mut raw = crate::notice::GitSaid::default();
    let says = match e.downcast_ref::<crate::git::NotUpdated>() {
        Some(why) => why.says(again),
        None => format!("{b} was not updated: {}", raw.plain(&e)),
    };
    Left::of(b, raw.after(says))
}

fn open_from<'a>(open: &'a [(String, PullRequest)], b: &str) -> Option<&'a PullRequest> {
    open.iter().find(|(of, _)| of == b).map(|(_, p)| p)
}

struct Syncing<'a> {
    /// After a merge, what a person was shown, or where this has put it since. It touches nothing else.
    shown: Option<effect::Tips>,
    /// Whether `shown` was read, and so has all that the merge is about.
    known: bool,
    git: &'a Git,
    forge: &'a dyn Forge,
    restack: bool,
    store: Store,
    /// The stacks as they were before anything was retired: what merged leaves `store` on the way.
    began: Store,
    trunk: String,
    original: String,
    log: Vec<String>,
    left: Vec<Left>,
    /// What the merge that this follows went into. Empty where nobody can tell, and where there was none.
    into: Vec<String>,
    agreed: &'a [Deed],
    /// What the merge was shown to leave.
    stay: &'a bases::Stay,
    asks: Vec<Deed>,
    /// Those of `agreed` it came to.
    acted: Vec<Deed>,
    /// Never restacked: moved, one that waits for a yes no longer reads as merged.
    landed: Vec<String>,
    /// Every open pull request of a branch here, as this leaves them: a branch may have two.
    open: Vec<(String, PullRequest)>,
    /// On what landed, and not among what the merge was shown with.
    added: Vec<String>,
    /// What was not pointed elsewhere.
    unseen: Vec<Stopped>,
    /// The branches on origin now, where it was asked and answered.
    there: Option<std::collections::HashMap<String, String>>,
    /// `there` is from before the pull requests were read ([`Self::may_let_go`]).
    asked_before: bool,
    /// It was asked again, and that was no answer to go by.
    asked_in_vain: bool,
    brought: alone::Brought,
    /// Those that this run takes away there once it is done.
    then_gone: Vec<String>,
    /// What merged and was shown to stay.
    to_stay: std::collections::BTreeSet<String>,
    /// `Agreed::follow`. None where no merge was shown.
    follow: Option<std::collections::BTreeSet<String>>,
    /// `Agreed::beside`.
    beside: std::collections::BTreeMap<String, Stays>,
    /// The worktrees that go with what merged, by the branch each has open.
    trees: std::collections::BTreeMap<String, PathBuf>,
    /// What stays for something that somebody else did, which is said once: what sits on it is not spoken of.
    told: Vec<String>,
    /// Those that merged and have the only copy of their work: they stay where they are, with what sits on them.
    only_here: HashSet<String>,
    /// What has a line that says why it stays, as the restack begins.
    stays: Vec<String>,
    /// The last commit of each that this run deletes here.
    just: std::collections::BTreeSet<String>,
}

/// `b` went from here at `tip`, and `store` is about to forget it: writes it down where a branch here is still on it that
/// a restack would take off that. What trunk has nobody can drop.
fn lets_go(git: &Git, store: &mut Store, (b, tip): (&str, &str), pr: Option<&PullRequest>) -> Result<()> {
    let has = git.heads_with(&[tip])?;
    let trunk = git.trunk()?;
    if has.iter().any(|on| on != b && store.is_tracked(on)) && !has.contains(&trunk) {
        store.let_go.insert(tip.to_string(), LetGo::of(store, b, pr));
    }
    Ok(())
}

/// Forgets what no branch of a stack has any more, or trunk has.
fn prune_let_go(git: &Git, store: &mut Store, trunk: &str) -> Result<()> {
    let was = store.let_go.len();
    store.let_go.retain(|at, _| {
        let has = git.heads_with(&[at]).unwrap_or_default();
        has.iter().any(|b| store.branches.contains_key(b)) && !has.iter().any(|b| b == trunk)
    });
    if store.let_go.len() == was {
        return Ok(());
    }
    store.save(git, "what merged and is still under a branch here")
}

impl Syncing<'_> {
    fn follows(&self, p: &PullRequest, sat: (&str, &str), prs: &Prs) -> bool {
        let landed = |b: &str| prs.get(b).filter(|p| p.state == PrState::Merged);
        follows(self.git, self.forge.kind(), p, sat, &|b| landed(b).map(|p| (p.lands_on(), false)))
    }

    /// The branches of origin. Without one there are none, and without an answer nobody knows.
    fn there(&self) -> Option<std::collections::HashMap<String, String>> {
        self.there.clone().or_else(|| (!self.git.has_origin().ok()?).then(Default::default))
    }

    /// Whether what is known of origin is good enough to let go of something by it, which it `lets_go` of. An answer from
    /// before the pull requests were read is asked for again then, once: somebody may have taken a merge off in between,
    /// or merged one more. Not where origin does not answer, or trunk has lost a commit there: the next run sees that.
    fn may_let_go(&mut self, lets_go: impl Fn(&Self) -> Result<bool>) -> Result<bool> {
        if !self.asked_before || !lets_go(self)? {
            return Ok(true);
        }
        if !self.asked_in_vain {
            match self.look_again() {
                Ok(is_known) => self.asked_before = !is_known,
                Err(e) => {
                    tracing::warn!(target: "murdock::git", "nothing that merged goes, as origin does not answer: {e:#}");
                }
            }
            self.asked_in_vain = self.asked_before;
        }
        Ok(!self.asked_before)
    }

    /// Asks origin again, and takes in what trunk got there since. Whether it has all that it had.
    fn look_again(&mut self) -> Result<bool> {
        let git = self.git;
        // Where it pushes to may be a fork, with a trunk of its own.
        let fetched = git.all_remote_heads("origin")?;
        let now = fetched.get(&self.trunk).cloned();
        self.there = Some(git.and_where_it_pushes("origin", fetched)?);
        let was = git.remote_tip("origin", &self.trunk);
        let (Some(at), Some(was)) = (&now, &was) else { return Ok(now == was) };
        if at == was {
            return Ok(true);
        }
        if !git.has_commit(at) {
            git.fetch_commits("origin", &[&self.trunk])?;
        }
        if !git.is_ancestor(was, at) {
            return Ok(false);
        }
        self.fast_forward_trunk(true);
        Ok(git.remote_tip("origin", &self.trunk) == now)
    }

    /// Whether `p` merged with a commit that is not here, as where it did since trunk was fetched.
    fn is_unheard(&self, p: &PullRequest) -> bool {
        let made = p.merge_commit.as_deref().filter(|at| p.state == PrState::Merged && !at.is_empty());
        made.is_some_and(|at| !self.git.has_commit(at))
    }

    /// Where the work of each is that merged, by what is known of origin now.
    fn branches<'a>(
        &'a self,
        prs: &Prs,
        go: &[String],
        gone_there: &[String],
    ) -> Result<alone::Branches<'a>> {
        let of = (go, gone_there);
        let all = alone::Branches::of(self.git, (self.forge, prs), &self.store, self.there(), of)?;
        Ok(all.knowing(&self.brought))
    }

    /// `of` merged and stay, as what was asked again of origin was no answer to go by.
    fn stay_for_now(&mut self, of: &[String]) {
        for b in of {
            if self.restack && !self.joined(b) && !self.told.contains(b) {
                self.left.push(said::not_sure_now(b));
            }
            self.told.push(b.clone());
        }
    }

    /// Whether the merge was shown without it.
    fn joined(&self, b: &str) -> bool {
        self.shown.as_ref().is_some_and(|shown| !shown.contains_key(b))
    }

    /// Whether it is on a stack that the merge was about. What merged elsewhere is for the next tidy, and no stop of
    /// this merge.
    fn concerns(&self, b: &str) -> bool {
        let Some(shown) = self.shown.as_ref().filter(|_| self.known) else { return true };
        let under = |b: &str| {
            let mut all = self.began.ancestors(b);
            // The lowest may sit on one that is not tracked, and counts too.
            let low = self.began.get(all.first().map_or(b, String::as_str)).map(|t| t.parent.clone());
            all.extend(low.filter(|low| *low != self.trunk));
            all
        };
        under(b).iter().any(|a| shown.contains_key(a))
            || shown.keys().any(|s| under(s).iter().any(|a| a == b))
    }

    /// The record of one that merged and is not here goes. Nothing of it is left to keep, and it would be read again
    /// by every sync. One that something sits on stays: where that goes is a person's to say (`docs/oracle.md`, Open).
    fn without_absent(
        &mut self,
        mut found: Vec<(String, PullRequest)>,
    ) -> Result<Vec<(String, PullRequest)>> {
        let mut gone = Vec::new();
        for b in self.store.topological().into_iter().rev() {
            let merged = found.iter().any(|(of, p)| *of == b && p.state == PrState::Merged);
            if merged && self.store.children(&b).is_empty() && !self.git.branch_exists(&b) {
                self.store.branches.remove(&b);
                gone.push(b);
            }
        }
        if !gone.is_empty() {
            self.store.save(self.git, &format!("sync: {} merged, not here any more", gone.join(", ")))?;
            found.retain(|(b, _)| !gone.contains(b));
        }
        Ok(found)
    }

    /// Whether it is as a person saw it, or as this left it.
    fn as_shown(&self, b: &str) -> bool {
        let at = |was: &String| self.git.rev_parse(b).is_ok_and(|now| now == *was);
        self.shown.as_ref().is_none_or(|shown| shown.get(b).is_some_and(at))
    }

    /// This moved it itself.
    fn put(&mut self, b: &str, at: &str) {
        self.shown.iter_mut().for_each(|shown| drop(shown.insert(b.to_string(), at.to_string())));
    }

    /// Whether it may be done: nobody has to be asked, or they said yes to just this.
    fn may(&mut self, deed: &Deed) -> bool {
        let may = !deed.asks() || self.agreed.contains(deed);
        if may { &mut self.acted } else { &mut self.asks }.push(deed.clone());
        may
    }

    /// Every yes that nothing came of, as what it was asked for is not so any more.
    fn unused(&mut self) -> Option<Stopped> {
        let mut stops = Vec::new();
        for deed in self.agreed.iter().filter(|d| !self.acted.contains(d) && !self.asks.contains(d)) {
            let why = match deed.is_done(self.forge) {
                Ok(true) => {
                    self.log.push(format!("{}: done already", deed.says()));
                    continue;
                }
                Ok(false) => {
                    "the stack changed since and this is no longer what it needs; look again".to_string()
                }
                Err(e) => {
                    format!("this is no longer what the stack needs; its pull request was not read: {e:#}")
                }
            };
            let why = format!("{}: agreed to and not done, as {why}", deed.says());
            stops.push(Stopped::at(&deed.branch, why, Next::ByHand));
        }
        stops.into_iter().reduce(Stopped::and)
    }

    /// `asks`: origin is asked for it first. After a merge into another base it stays as it is here, and only what
    /// origin has is read: what sits on it may move onto that.
    fn fast_forward_trunk(&mut self, asks: bool) {
        let (git, trunk) = (self.git, &self.trunk);
        if !self.into.is_empty() && !self.into.contains(trunk) {
            if asks && let Err(e) = git.fetch_branch("origin", trunk) {
                tracing::warn!(target: "murdock::git", "{trunk} is as it was last heard of: {e:#}");
            }
            return;
        }
        let step = progress::step(plan::title::fast_forward(trunk));
        let fetched = if asks { git.fetch_branch("origin", trunk) } else { Ok(()) };
        let moved = fetched.and_then(|()| {
            let behind = git.remote_tip("origin", trunk) != git.rev_parse(trunk).ok();
            if behind && (self.restack || self.original != *trunk || git.is_clean()?) {
                git.advance(trunk, &crate::git::on_origin(trunk))?;
            }
            Ok(())
        });
        match moved {
            Ok(()) => step.done(),
            Err(e) => {
                let left = match e.is::<crate::git::NotThere>() {
                    true => Left::of(trunk, format!("{trunk} was not updated: origin has no branch {trunk}")),
                    false => not_updated(trunk, e, "sync"),
                };
                step.done_with(left.says.clone());
                if !self.left.iter().any(|l| l.says == left.says) {
                    self.left.push(left);
                }
            }
        }
    }

    /// The same for each base of the merge that is here and in no stack, which `take_merged_children` brings up.
    fn fast_forward_bases(&mut self) {
        let git = self.git;
        for b in self.into.clone() {
            if b == self.trunk || self.store.is_tracked(&b) || !git.branch_exists(&b) {
                continue;
            }
            let step = progress::step(plan::title::fast_forward(&b));
            let moved = git.fetch_branch("origin", &b).and_then(|()| {
                git.advance(&b, &crate::git::on_origin(&b))?;
                git.rev_parse(&b)
            });
            match moved {
                Ok(at) => {
                    step.done();
                    self.put(&b, &at);
                }
                Err(e) => {
                    let left = not_updated(&b, e, &format!("pull {b}"));
                    step.done_with(left.says.clone());
                    self.left.push(left);
                }
            }
        }
    }

    fn read_prs(&mut self) -> Result<Vec<(String, PullRequest)>> {
        let (git, forge) = (self.git, self.forge);
        let reading = progress::step(plan::title::read_prs());
        let before: Vec<String> = self.store.topological();
        let asked: Vec<&str> = before.iter().map(String::as_str).collect();
        let cost = crate::trace::current();
        let (open, closed) = std::thread::scope(|scope| {
            let open = crate::work::spawn_scoped(scope, "stack", || {
                let _billed = cost.clone().map(crate::trace::attach);
                forge.list_open_prs()
            });
            let closed = forge.prs_for_branches(&asked);
            (
                open.join()
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("reading the open pull requests panicked"))),
                closed,
            )
        });
        let open = open?;
        let mut closed = closed?;
        self.log.extend(adopt_open_prs(git, forge, &mut self.store, &open)?);
        note_merged(git, &self.store, &closed);
        self.log.extend(heal(git, &mut self.store)?);
        let tracked = self.store.topological();
        let of = |p: &PullRequest| tracked.iter().find(|b| p.is_of(b)).cloned();
        self.open = open.iter().filter_map(|p| Some((of(p)?, p.clone()))).collect();
        let missed: Vec<&str> = tracked
            .iter()
            .filter(|b| !before.contains(b) && !open.iter().any(|p| p.is_of(b)))
            .map(String::as_str)
            .collect();
        if !missed.is_empty() {
            closed.extend(forge.prs_for_branches(&missed)?);
        }
        reading.done();
        Ok(tracked
            .into_iter()
            .filter_map(|b| {
                let pr = match open.iter().find(|p| p.is_of(&b)) {
                    Some(p) => Some(p.clone()),
                    None => closed.get(&b).cloned(),
                };
                pr.map(|pr| (b, pr))
            })
            .collect())
    }

    fn start_new_drafts(&mut self, found: Vec<(String, PullRequest)>) -> Result<(Prs, Vec<String>)> {
        let git = self.git;
        let trunk = git.newest(&self.trunk);
        let mut prs = Prs::new();
        let mut advanced = Vec::new();
        // Git forgets where origin had one as that goes there, and the next sync asks again.
        let mut noted = false;
        for (b, pr) in found.iter().filter(|(_, pr)| alone::merged_past(git, pr)) {
            if let Some(t) = self.store.branches.get_mut(b).filter(|t| t.upstream.is_none())
                && let Some(at) = alone::ended_on(git, pr)
            {
                (t.upstream, noted) = (Some(store::Upstream::at(b, &at)), true);
            }
        }
        if noted {
            self.store.save(git, "sync: merged with commits that are not here")?;
        }
        let merged: Prs = found.iter().filter(|(_, p)| p.state == PrState::Merged).cloned().collect();
        for (b, pr) in found {
            // One deleted here has nothing left to clean up, whether the host names its last commit or not.
            let is_gone = pr.state == PrState::Merged && !git.branch_exists(&b);
            if is_gone || pr.state != PrState::Open && !covers(git, &pr, &b) {
                // Where the merge itself is not here either, taking its commits off could lose them.
                let past = alone::merged_past(git, &pr);
                let is_here = pr.merge_commit.as_deref().is_some_and(|made| git.is_ancestor(made, &trunk));
                let base = self.store.get(&b).map(|t| t.base.clone()).unwrap_or_default();
                let went_in = |at: &str| !past || alone::went_in(git, self.forge, &pr, (&base, at, &trunk));
                let ended = alone::ended_on(git, &pr).filter(|_| !past || is_here);
                // What was declined landed nowhere: all of it stays the branch's own.
                if pr.state == PrState::Merged
                    && let Some(sha) = ended.as_deref()
                    && !sha.is_empty()
                    && git.is_ancestor(sha, &b)
                    && !base.starts_with(sha)
                    && self.store.is_tracked(&b)
                    && went_in(sha)
                    && !self.was_taken_off((&b, sha), &merged)?
                {
                    // Elsewhere as of now. The restack that takes it off this one may come later, and looks again.
                    let (at, went) = (git.rev_parse(sha)?, LetGo::of(&self.store, &b, Some(&pr)));
                    if !git.is_ancestor(&at, &trunk) {
                        self.store.let_go.insert(at.clone(), went);
                        self.just.insert(at.clone());
                    }
                    self.store.branches.get_mut(&b).expect("it is tracked").base = at;
                    let since = git.subjects(sha, &b).map(|s| s.len()).unwrap_or(0);
                    self.store.save(
                        git,
                        &format!(
                            "tidy: {b} #{} merged at {}; commits since are a new draft",
                            pr.id,
                            twelve(sha)
                        ),
                    )?;
                    self.log.push(format!(
                        "{b}: #{} merged at {}; {since} commit{} since are a new draft",
                        pr.id,
                        twelve(sha),
                        crate::text::plural(since)
                    ));
                    advanced.push(b);
                } else if past && !self.joined(&b) {
                    self.left.push(said::since_it_merged(&b, pr.id));
                } else if pr.state == PrState::Declined && self.restack && !self.joined(&b) {
                    self.left.push(said::since_it_was_declined(&b, pr.id));
                }
                continue;
            }
            prs.insert(b, pr);
        }
        Ok((prs, advanced))
    }

    /// Whether `b` merged at `sha` and that is on no branch that stays: then all of it is the branch's own still, and
    /// not only what it got since.
    fn was_taken_off(&mut self, (b, sha): (&str, &str), merged: &Prs) -> Result<bool> {
        // One with commits since stays, and has them.
        let goes = |(b, pr): (&String, &PullRequest)| {
            let ended = alone::ended_on(self.git, pr)?;
            self.git.is_ancestor(b, &ended).then(|| b.clone())
        };
        let go: Vec<String> = merged.iter().filter_map(goes).collect();
        // The next push puts what is left of it over what origin has of it.
        let gone_there = [self.then_gone.as_slice(), &[b.to_string()]].concat();
        let lets_go = |s: &Self| {
            let elsewhere = s.branches(merged, &go, &gone_there)?.work_of(b, sha)? == alone::Work::Elsewhere;
            Ok(elsewhere || merged.get(b).is_some_and(|p| s.is_unheard(p)))
        };
        if !self.may_let_go(lets_go)? {
            self.stay_for_now(&[b.to_string()]);
            return Ok(true);
        }
        let all = self.branches(merged, &go, &gone_there)?;
        let work = all.work_of(b, sha)?;
        if work == alone::Work::Elsewhere {
            return Ok(false);
        }
        if self.restack && !self.joined(b) && !self.told.iter().any(|t| t == b) {
            self.left.push(all.kept(b, &work)?);
        }
        self.told.push(b.to_string());
        Ok(true)
    }

    /// Each with the commit that was found merged.
    fn merged_by_git(&self, prs: &Prs) -> Result<std::collections::BTreeMap<String, String>> {
        let git = self.git;
        let asked: Vec<(String, String, String)> = self
            .store
            .topological()
            .into_iter()
            .filter_map(|b| {
                let t = self.store.get(&b)?;
                let ask = !prs.contains_key(&b) && git.branch_exists(&b) && git.branch_exists(&t.parent);
                ask.then(|| (b.clone(), t.parent.clone(), t.base.clone()))
            })
            .collect();
        let mut by_git = std::collections::BTreeMap::new();
        for (b, ..) in &asked {
            by_git.insert(b.clone(), git.rev_parse(b)?);
        }
        for ((b, ..), landed) in asked.iter().zip(git.merged_among(&asked)) {
            // One git cannot tell of is not taken for merged, and stops no other.
            if !landed.unwrap_or_else(|e| unread(b, &e)) {
                by_git.remove(b);
            }
        }
        Ok(by_git)
    }

    fn retire_landed(&mut self, prs: &Prs) -> Result<std::result::Result<Vec<String>, Stopped>> {
        let by_git = self.merged_by_git(prs)?;
        let merged =
            |b: &str| prs.get(b).is_some_and(|p| p.state == PrState::Merged) || by_git.contains_key(b);
        let carried = carried_by_a_child((self.git, self.forge), &self.store, &self.trunk, prs);
        self.take_merged_children(prs)?;
        self.fast_forward_bases();
        let mut reparented = Vec::new();
        // One that went in without a fold that what sits on it has would take that out of it.
        let lacks = |b: &str| {
            let head = prs.get(b).and_then(|p| alone::ended_on(self.git, p));
            let went_in = |n: &NotHere| head.as_ref().is_some_and(|at| self.git.is_ancestor(&n.fold, at));
            waits_for(self.git, &self.store, b).is_some_and(|n| !went_in(n))
        };
        let lacking: Vec<String> = self.store.topological().into_iter().filter(|b| lacks(b)).collect();
        let not: Vec<String> =
            self.store.topological().into_iter().filter(|b| self.joined(b) || lacking.contains(b)).collect();
        let went = |b: &str| (merged(b) || carried.contains_key(b)) && !not.iter().any(|l| l == b);
        let mut kept = self.bases_of(&went, prs)?;
        // One that a person kept is done with all the same: only its delete is left out.
        let by_hand: HashSet<String> =
            kept.extract_if(.., |_, why| *why == bases::Stays::Kept).map(|(b, _)| b).collect();
        for (b, why) in kept.iter().filter(|(b, _)| merged(b)) {
            match *why == bases::Stays::Base {
                true => {
                    self.take_tree(b)?;
                    self.let_go_of_base(b, &why.says(b))?
                }
                // Asked again by the next sync, with all that sits on it where it is.
                false if self.restack && !self.told.contains(b) => self.left.push(Left::of(b, why.says(b))),
                false => {}
            }
        }
        let went = |b: &str| went(b) && !kept.contains_key(b);
        self.only_here = self.only_copies(&went, prs)?;
        let only_here = self.only_here.clone();
        // What was taken off again took along nothing from under it.
        let carried = match only_here.is_empty() {
            true => carried.clone(),
            false => {
                let on: Prs = prs.clone().into_iter().filter(|(b, _)| !only_here.contains(b)).collect();
                let on = carried_by_a_child((self.git, self.forge), &self.store, &self.trunk, &on);
                carried.clone().into_iter().filter(|(b, _)| on.contains_key(b)).collect()
            }
        };
        let went = |b: &str| went(b) && (merged(b) || carried.contains_key(b));
        let landed = |b: &str| went(b) && !only_here.contains(b);
        let mut waits: Vec<String> = Vec::new();
        for b in self.store.topological() {
            if self.joined(&b)
                && (merged(&b) || carried.contains_key(&b))
                && !self.stay.contains_key(&b)
                && !by_hand.contains(&b)
                && !self.was_in_worktree(&b, prs)
                && self.concerns(&b)
            {
                let says = format!("{b} merged earlier and is still here");
                self.left.push(Left { cleans: true, ..Left::of(&b, says) });
            }
            let Some(t) = self.store.get(&b).cloned().filter(|_| landed(&b)) else { continue };
            self.landed.push(b.clone());
            if prs.get(&b).is_some_and(|p| p.state == PrState::Merged) {
                crate::git::journal::landed(&b);
            }
            // What it sat on may have landed as well, and be here still.
            let (mut onto, mut low) = (t.parent.clone(), b.clone());
            while let Some(up) = self.store.get(&onto).filter(|_| landed(&onto)) {
                low = std::mem::replace(&mut onto, up.parent.clone());
            }
            let into = prs.get(&low).filter(|p| p.state == PrState::Merged).map(|p| p.lands_on());
            let onto = gone::past(self.git, onto, into);
            let place = match self.store.children(&b).is_empty() {
                true => onto.clone(),
                false => match self.place(&onto) {
                    Ok(place) => place,
                    Err(e) => {
                        let why = format!("reading where {onto} went, which {b} sat on: {e:#}");
                        return Ok(Err(Stopped::at(&b, why, Next::Again)));
                    }
                },
            };
            let mut gone = merged(&b);
            // What sits on it shows that it landed.
            let mut kept = self.store.ancestors(&b).iter().any(|a| waits.contains(a));
            if !gone {
                let left = |p: &PullRequest| {
                    let moves = !landed(&p.source_branch) && self.follows(p, (&b, &onto), prs);
                    let later = !self.restack && p.destination_branch != b;
                    moves && (later || !p.author_is_me) && !self.agreed.contains(&Deed::moves(p, &place))
                };
                kept |= self.store.children(&b).iter().filter_map(|c| prs.get(c)).any(left);
            }
            let pr = prs.get(&b).filter(|p| !gone && p.state == PrState::Open);
            if let Some((pr, why)) = pr.zip(carried.get(&b).cloned().flatten()) {
                let close = Deed::closes(&self.forge.get_pr(pr.id)?, why);
                gone = self.may(&close);
                kept |= !gone;
                if gone {
                    if let Err(e) = close.run(self.forge, None) {
                        let why = format!("declining #{}: {e:#}", pr.id);
                        return Ok(Err(Stopped::at(&b, why, Next::Again)));
                    }
                    let id = pr.id;
                    self.log.push(format!("#{id} {b}: declined, its commits landed through a child's merge"));
                    self.open.retain(|(_, p)| p.id != id);
                }
            }
            match self.move_children(&b, (&onto, &place), prs, (kept, &landed))? {
                Ok(moved) => reparented.extend(moved),
                Err(stop) => return Ok(Err(stop)),
            }
            if kept {
                waits.push(b);
            } else if by_hand.contains(&b) {
                self.take_tree(&b)?;
                if self.store.children(&b).is_empty() && self.store.branches.remove(&b).is_some() {
                    self.store.save(self.git, &format!("sync: {b} merged, and was kept"))?;
                }
            } else if gone && self.store.children(&b).is_empty() {
                self.delete_merged(b.clone(), by_git.get(&b), prs)?;
                // One that was declined and stays has work of its own, and moves with the rest.
                if !merged(&b) && self.git.branch_exists(&b) {
                    self.landed.retain(|l| *l != b);
                }
            }
        }
        Ok(Ok(reparented))
    }

    /// The bases among what `went`, each with why it stays.
    fn bases_of(&self, went: &dyn Fn(&str) -> bool, prs: &Prs) -> Result<bases::Stay> {
        let went: Vec<String> = self.store.topological().into_iter().filter(|b| went(b)).collect();
        if went.is_empty() {
            return Ok(Default::default());
        }
        let keep = bases::Keep::of(self.git, self.forge)?;
        let why =
            |b: &String| self.stay.get(b).copied().or_else(|| keep.why_merged(b, prs.get(b).map(|p| p.id)));
        Ok(went.into_iter().filter_map(|b| Some((b.clone(), why(&b)?))).collect())
    }

    /// It stays as it is, and what sits on it stays there. No sync looks at it again until it has another pull request.
    fn let_go_of_base(&mut self, b: &str, why: &str) -> Result<()> {
        self.store.branches.remove(b);
        self.store.save(self.git, &format!("sync: {why}"))?;
        if !self.told.iter().any(|t| t == b) {
            self.left.push(Left::of(b, why));
        }
        Ok(())
    }

    fn take_merged_children(&mut self, prs: &Prs) -> Result<()> {
        let git = self.git;
        let into: std::collections::BTreeSet<String> = prs
            .values()
            .filter(|p| p.state == PrState::Merged && self.store.is_tracked(&p.destination_branch))
            .map(|p| p.destination_branch.clone())
            .filter(|b| match prs.get(b) {
                Some(p) if p.state != PrState::Declined => p.state == PrState::Open,
                _ => git.remote_tip("origin", b).is_some(),
            })
            .filter(|b| git.branch_exists(b) && self.as_shown(b))
            .collect();
        for b in into {
            if self.is_gone(&b) {
                self.say_deleted(&b);
                continue;
            }
            let moved = git.fetch_branch("origin", &b).and_then(|()| {
                let from = git.rev_parse(&b)?;
                if self.restack || self.original != b || git.is_clean()? {
                    git.advance(&b, &crate::git::on_origin(&b))?;
                }
                let now = git.rev_parse(&b)?;
                Ok((now != from).then_some(now))
            });
            match moved {
                Ok(Some(head)) => {
                    self.put(&b, &head);
                    if let Some(t) = self.store.branches.get_mut(&b) {
                        t.in_sync(&b, &head);
                        self.store.save(git, &format!("sync: {b} brought up to origin"))?;
                    }
                    self.log.push(Effect::BringUp { branch: b }.to_string());
                }
                Ok(None) => {}
                Err(e) if e.is::<crate::git::NotThere>() => self.say_deleted(&b),
                Err(_) if self.left.iter().any(|l| l.branch == b) => {}
                Err(e) => self.left.push(not_updated(&b, e, "sync")),
            }
        }
        Ok(())
    }

    /// What was kept is no longer where the branch has another pull request since, or is nowhere.
    fn forget_kept(&mut self, found: &[(String, PullRequest)]) -> Result<()> {
        let git = self.git;
        let was = self.store.kept.len();
        self.store.kept.retain(|b, of| {
            let another = found.iter().any(|(at, pr)| at == b && pr.id != *of);
            !another && (git.branch_exists(b) || git.remote_tip("origin", b).is_some())
        });
        match self.store.kept.len() == was {
            true => Ok(()),
            false => self.store.save(git, "sync: forgets what is no longer kept"),
        }
    }

    /// An open pull request says that origin had its branch, though no push noted here brought it there. From then on
    /// nothing makes it there again unasked.
    fn note_deleted(&mut self) -> Result<()> {
        let mut had = Vec::new();
        for (b, pr) in self.open.iter().filter(|(b, p)| self.is_gone(b) && !p.from_fork) {
            // A host may name none once the branch is gone, or one that is not here.
            let named = pr.source_commit.as_deref().and_then(|at| self.git.commit_id(at).ok());
            let at =
                named.or_else(|| self.git.remote_tip("origin", b)).or_else(|| self.git.rev_parse(b).ok());
            had.extend(at.map(|at| (b.clone(), at)));
        }
        let mut noted = false;
        for (b, at) in had {
            if let Some(t) = self.store.branches.get_mut(&b).filter(|t| t.upstream.is_none()) {
                (t.upstream, noted) = (Some(store::Upstream::at(&b, &at)), true);
            }
        }
        match noted {
            true => self.store.save(self.git, "sync: deleted on origin"),
            false => Ok(()),
        }
    }

    /// Once, with all that stays for it.
    fn say_deleted(&mut self, b: &str) {
        if !self.told.iter().any(|t| t == b) {
            self.told.push(b.to_string());
        }
        if !self.left.iter().any(|l| l.branch == b) {
            self.left.push(said::deleted_there(b, &[], open_from(&self.open, b)));
        }
    }

    /// Those that `went` whose work is on no branch that stays: somebody took it off again, or deleted where it went.
    /// They stay with all that sits on them, and each is said once.
    fn only_copies(&mut self, went: &dyn Fn(&str) -> bool, prs: &Prs) -> Result<HashSet<String>> {
        let git = self.git;
        let order: Vec<String> = self.store.topological().into_iter().rev().filter(|b| went(b)).collect();
        let order: Vec<String> = order.into_iter().filter(|b| git.branch_exists(b)).collect();
        let mut only = HashSet::new();
        if order.is_empty() {
            return Ok(only);
        }
        // Commits made here since are kept, and said, as it is deleted.
        let ended = |b: &str, tip: &str| {
            let head = prs.get(b).and_then(|p| alone::ended_on(git, p));
            head.filter(|at| git.is_ancestor(at, tip)).unwrap_or_else(|| tip.to_string())
        };
        let lets_go = |s: &Self| {
            if order.iter().filter_map(|b| prs.get(b)).any(|p| s.is_unheard(p)) {
                return Ok(true);
            }
            let mut all = s.branches(prs, &order, &s.then_gone)?;
            for b in &order {
                let tip = git.rev_parse(b)?;
                if all.work_of(b, &ended(b, &tip))? == alone::Work::Elsewhere {
                    return Ok(true);
                }
                all.stays(b, &tip);
            }
            Ok(false)
        };
        if !self.may_let_go(lets_go)? {
            self.stay_for_now(&order);
            return Ok(order.into_iter().collect());
        }
        let mut left = Vec::new();
        let mut all = self.branches(prs, &order, &self.then_gone)?;
        for b in order {
            let tip = git.rev_parse(&b)?;
            let work = all.work_of(&b, &ended(&b, &tip))?;
            if work == alone::Work::Elsewhere && self.to_stay.contains(&b) {
                // Nobody was shown that it goes.
                all.stays(&b, &tip);
                left.push(said::not_sure_now(&b));
                only.insert(b);
                continue;
            }
            if work == alone::Work::Elsewhere {
                continue;
            }
            all.stays(&b, &tip);
            // Nobody asked for a refresh, and the row is still there.
            if self.restack {
                left.push(all.kept(&b, &work)?);
            }
            only.insert(b);
        }
        self.left.append(&mut left);
        self.told.extend(only.iter().cloned());
        Ok(only)
    }

    fn move_children(
        &mut self,
        b: &str,
        (onto, place): (&str, &str),
        prs: &Prs,
        (kept, landed): (bool, &dyn Fn(&str) -> bool),
    ) -> Result<std::result::Result<Vec<String>, Stopped>> {
        let git = self.git;
        let children = self.store.children(b);
        if !children.is_empty()
            && onto != self.trunk
            && !self.store.is_tracked(onto)
            && !(self.into.iter().any(|b| b == onto) && git.branch_exists(onto))
            && git.remote_tip("origin", onto).is_some()
            && let Err(e) = git.fetch_branch("origin", onto)
        {
            match e.is::<crate::git::NotThere>() {
                true => self.say_deleted(onto),
                false => self.left.push(not_updated(onto, e, "sync")),
            }
        }
        // One that went into what sits on it is nowhere under that, and goes along with it.
        let above = prs.get(b).filter(|p| p.state == PrState::Merged).map(|p| p.lands_on());
        let along = above.is_some_and(|to| self.store.descendants(b).iter().any(|d| d == to));
        let mut moved = Vec::new();
        for c in children {
            if self.joined(&c) {
                self.added.push(c);
                continue;
            }
            let shows = |d: &String| landed(d) && (*d == c || self.store.ancestors(d).contains(&c));
            let stays = kept && self.store.branches.keys().any(shows);
            let ended = |p: &&PullRequest| matches!(p.state, PrState::Declined | PrState::Superseded);
            if let Some(pr) = prs.get(&c).filter(ended).filter(|p| p.destination_branch == b && !landed(&c)) {
                self.log.push(said::closed(pr, b));
            }
            let goes = |p: &&PullRequest| !landed(&c) && self.follows(p, (b, onto), prs);
            let mut pr = prs.get(&c).filter(goes).filter(|p| p.destination_branch != place);
            // A host points none at a branch it does not have.
            if pr.is_some() && self.is_gone(place) {
                self.say_deleted(place);
                pr = None;
            }
            if let Some(pr) = pr {
                let moves = Deed::moves(pr, place).after(b);
                if !self.restack && pr.destination_branch != b && !self.agreed.contains(&moves) {
                    continue;
                }
                if !self.may(&moves) || (stays && !moves.asks()) {
                    continue;
                }
                if let Err(stop) = self.retarget((&c, pr), place, &moves) {
                    return Ok(Err(stop));
                }
            }
            if let Some(ct) = self.store.branches.get_mut(&c).filter(|_| !stays) {
                ct.parent = onto.to_string();
                if along && git.branch_exists(&c) {
                    ct.base = git.merge_base(&git.newest(onto), &c)?;
                }
                moved.push(c.clone());
                self.store.save(git, &format!("sync: {c} moves from {b}, which merged, onto {onto}"))?;
            }
        }
        Ok(Ok(moved))
    }

    /// Points each that still goes to a branch that merged and is not on origin at trunk, or to where that went. The
    /// children of what merged have moved by now, or wait for a yes, so this is one that sits elsewhere here.
    fn leave_what_merged(&mut self) {
        let left: Vec<(String, PullRequest)> = self
            .open
            .iter()
            .filter(|(b, p)| self.is_gone(&p.destination_branch) && !self.joined(b))
            .cloned()
            .collect();
        for (branch, pr) in left {
            if self.asks.iter().any(|d| d.pr == pr.id) {
                continue;
            }
            let from = pr.destination_branch.clone();
            let to = match self.place(&from) {
                // It did not merge, and what goes to it is said at the end.
                Ok(to) if to == from || self.is_gone(&to) => continue,
                Ok(_) if self.store.get(&branch).is_some_and(|t| t.parent == self.trunk) => {
                    self.trunk.clone()
                }
                Ok(to) => to,
                Err(e) => {
                    let why = format!("reading where {from} went, which #{} goes to: {e:#}", pr.id);
                    self.unseen.push(Stopped::at(&branch, why, Next::Again));
                    continue;
                }
            };
            let moves = Deed::moves(&pr, &to).after(&from);
            if self.may(&moves)
                && let Err(stop) = self.retarget((&branch, &pr), &to, &moves)
            {
                self.unseen.push(stop);
            }
        }
    }

    /// Origin answered, and does not have it.
    fn is_gone(&self, b: &str) -> bool {
        b != self.trunk && self.there.as_ref().is_some_and(|there| !there.contains_key(b))
    }

    fn place(&self, onto: &str) -> Result<String> {
        goes_on(self.forge, &|b| self.is_gone(b), onto)
    }

    fn retarget(
        &mut self,
        (branch, pr): (&str, &PullRequest),
        to: &str,
        moves: &Deed,
    ) -> std::result::Result<(), Stopped> {
        moves.run(self.forge, None).map_err(|e| {
            Stopped::at(branch, format!("retargeting #{} onto {to}: {e:#}", pr.id), Next::Again)
        })?;
        for (_, open) in self.open.iter_mut().filter(|(_, p)| p.id == pr.id) {
            open.destination_branch = to.to_string();
        }
        let sent = OnHost { pr: pr.id, onto: to.into() };
        placed::note_move(self.git, &mut self.store, branch, &sent)
            .map_err(|e| Stopped::at(branch, format!("{e:#}"), Next::Again))?;
        let (branch, from, to) = (branch.to_string(), pr.destination_branch.clone(), to.to_string());
        self.log.push(Effect::Retarget { pr: pr.id, branch, from, to }.to_string());
        Ok(())
    }

    /// Removes the worktree that has `b` open, where a person ticked that it goes. Whether it did.
    fn take_tree(&mut self, b: &str) -> Result<bool> {
        let git = self.git;
        let Some(path) = self.trees.get(b).cloned() else { return Ok(false) };
        if git.worktree_of(b)?.as_ref() != Some(&path) {
            return Ok(false);
        }
        let step = progress::step(plan::title::remove_worktree(&path));
        let gone = match git.root() == path {
            true => Err(anyhow::anyhow!("this runs in it")),
            false => git.remove_worktree(&path),
        };
        if let Err(e) = gone {
            step.done_with(format!("kept: {e:#}"));
            let mut raw = crate::notice::GitSaid::default();
            let why = raw.plain(&e);
            let why = raw.after(why);
            self.left.push(Left::of(b, format!("The worktree of {b} at {} stays: {why}", path.display())));
            return Ok(false);
        }
        step.done();
        self.log.push(Effect::RemoveWorktree { branch: b.to_string(), path }.to_string());
        Ok(true)
    }

    /// A worktree is the person's, or their tool's, so what it has open stays with it. That is said once, and no sync
    /// deletes it from then on: a clean-up offers it.
    fn leave_in_worktree(&mut self, b: &str, prs: &Prs) -> Result<()> {
        if let Some(t) = self.store.branches.get_mut(b) {
            t.in_worktree = Some(prs.get(b).map_or(0, |p| p.id));
            self.store.save(self.git, &format!("sync: {b} merged, and is open in a worktree"))?;
        }
        if !self.left.iter().any(|l| l.branch == b) {
            self.left.push(Left::of(b, effect::in_a_worktree(b)));
        }
        Ok(())
    }

    /// Whether a worktree had it open as it merged, which was said then.
    fn was_in_worktree(&self, b: &str, prs: &Prs) -> bool {
        self.store.get(b).is_some_and(|t| t.in_worktree == Some(prs.get(b).map_or(0, |p| p.id)))
    }

    /// It merged, and stays here for `why`.
    fn keep(&mut self, b: &str, why: impl std::fmt::Display) {
        self.left.push(Left::of(b, format!("{b} stays: {why}")));
    }

    /// `found`: the commit it was at when it was found merged.
    fn delete_merged(&mut self, b: String, found: Option<&String>, prs: &Prs) -> Result<()> {
        let git = self.git;
        if self.was_in_worktree(&b, prs) {
            return Ok(());
        }
        let tip = git.rev_parse(&b)?;
        if found.is_some_and(|at| *at != tip) {
            self.keep(&b, "it has a commit since. Sync again to look at that");
            return Ok(());
        }
        if prs.get(&b).is_some_and(|p| !covers(git, p, &tip)) {
            let why = "it has commits here that its pull request did not";
            self.keep(&b, format!("{why}. Push {b}, or delete it if nobody needs them"));
            return Ok(());
        }
        if git.worktree_of(&b)?.is_some() && !self.take_tree(&b)? {
            return self.leave_in_worktree(&b, prs);
        }
        if git.current_branch().ok().as_deref() == Some(b.as_str()) {
            if !self.restack {
                return Ok(());
            }
            if let Err(why) = leave_for_trunk(git, &b, &self.trunk) {
                match why {
                    crate::git::InTheWay::Other(why) => {
                        self.keep(
                            &b,
                            format!("it is checked out here, and {why}. Check out another, then sync"),
                        );
                    }
                    edits => self.left.push(Left::of(&b, effect::stays_put(&b, &[], &edits, None))),
                }
                return Ok(());
            }
        }
        let step = progress::step(plan::title::delete_branch(&b));
        if let Err(e) = git.delete_branch(&b, &tip) {
            step.done_with(format!("kept: {e:#}"));
            // Somebody took it into a worktree since it was asked.
            if git.worktree_of(&b)?.is_some() {
                return self.leave_in_worktree(&b, prs);
            }
            let mut raw = crate::notice::GitSaid::default();
            let why = raw.plain(&e);
            self.keep(&b, raw.after(why));
            return Ok(());
        }
        step.done();
        // In the same save, so that nothing which fails after this forgets it.
        if self.restack && !self.began.descendants(&b).is_empty() {
            self.store.let_go.insert(tip.clone(), LetGo::of(&self.store, &b, prs.get(&b)));
        } else {
            lets_go(git, &mut self.store, (&b, &tip), prs.get(&b))?;
        }
        self.just.insert(tip);
        self.store.forget(&b);
        self.store.save(git, &format!("sync: {b} merged, branch deleted"))?;
        self.log.push(Effect::Delete { branch: b }.to_string());
        Ok(())
    }

    /// What merged and is on origin still with other commits, which nobody was shown and so were not deleted.
    fn say_kept(&mut self, prs: &Prs) {
        let git = self.git;
        let landed: Vec<&str> = strs(&self.landed);
        let Ok(there) = git.pushes_to("origin").and_then(|origin| git.remote_heads(&origin, &landed)) else {
            return;
        };
        for b in self.landed.iter().filter(|b| !self.store.kept.contains_key(*b)) {
            // Where the host names no commit nobody can tell.
            let merged = prs.get(b).filter(|p| p.state == PrState::Merged);
            let merged = merged.filter(|p| p.source_commit.as_deref().is_some_and(|at| !at.is_empty()));
            if let Some((pr, at)) = merged.zip(there.get(b)).filter(|(pr, at)| !pr.is_at(Some(at))) {
                let says = format!(
                    "{b} stays on origin: it got commits after #{} merged, and is at {}. Delete it there if nobody \
                     needs them",
                    pr.id,
                    twelve(at)
                );
                // Not the one here, which may have gone.
                self.left.push(Left::of(format!("origin/{b}"), says));
            }
        }
    }

    fn restack_moved(mut self, moved: &[String]) -> Result<Report> {
        let (git, store) = (self.git, &mut self.store);
        let all = store.topological();
        let mut look = Look::before_moving(git, &strs(&all))?;
        spare_merged(git, Some(self.forge), &mut look)?;
        look.note(git);
        use std::collections::BTreeSet;
        let with_above = |store: &Store, of: &BTreeSet<String>| -> Vec<String> {
            let on = |b: &String| of.contains(b) || store.ancestors(b).iter().any(|a| of.contains(a));
            all.iter().filter(|b| on(b)).cloned().collect()
        };
        let mut shown = self.shown.take().map(|tips| Shown::of(git, &self.trunk, tips));
        let mut rebased = look.rebased(git, store, &all)?;
        let as_shown = |b: &str| match &shown {
            Some(shown) => {
                look.pair(b).is_some_and(|(here, _)| shown.tips.get(b).is_some_and(|was| was == here))
            }
            None => true,
        };
        rebased.retain(|(b, ..)| as_shown(b));
        let mut stay: BTreeSet<String> = rebased.iter().map(|(b, ..)| b.clone()).collect();
        // Origin's copy may be off what only the one here has still.
        let of: Vec<String> = rebased.iter().map(|(b, ..)| b.clone()).collect();
        let mut last = alone::last_of((git, &self.trunk), self.forge, store, &of, &self.just)?.last;
        let has_last = with_above(store, &last.keys().cloned().collect());
        rebased.retain(|(b, ..)| !has_last.contains(b));
        let (taken, held) = take_rebased(git, store, rebased, &mut look)?.split(AFTER_MERGE);
        for b in &taken {
            if let Some(shown) = &mut shown {
                shown.tips.insert(b.clone(), git.rev_parse(b)?);
            }
            self.log.push(format!("{b}: taken as it was rebased on origin"));
            stay.remove(b);
        }
        stay.extend(self.landed.iter().chain(&self.only_here).cloned());
        // What sits on a branch that is gone waits for a person, and `gone::lines` says so.
        stay.extend(
            all.iter().filter(|b| store.get(b).is_some_and(|t| !gone::there(git, &t.parent))).cloned(),
        );
        let stay = with_above(store, &stay);
        let mut order = with_above(store, &moved.iter().chain(&self.added).cloned().collect());
        order.retain(|b| !stay.contains(b));
        // After a merge nothing moves by what was last heard of origin.
        let blind = look.unasked().filter(|_| shown.is_some()).map(|why| {
            let why =
                format!("origin could not be asked where the branches are, so nothing is restacked: {why}");
            Stopped { at: None, reason: why, next: Next::Again }
        });
        let (mut stops, mut deleted) = (Vec::new(), Vec::new());
        let mut go = |store: &mut Store, order: &[String], look: &mut Look| {
            if order.is_empty() {
                return Ok(Vec::new());
            }
            if let Some(blind) = &blind {
                stops.push(blind.clone());
                return Ok(Vec::new());
            }
            let under = alone::last_of((git, &self.trunk), self.forge, store, order, &self.just)?;
            let mut order = order.to_vec();
            if !under.last.is_empty() {
                let stay = with_above(store, &under.last.keys().cloned().collect());
                order.retain(|b| !stay.contains(b));
                last.extend(under.last);
            }
            let (mut may, shows) = (|_: &[crate::git::Move]| Ok(()), shown.as_ref());
            let mut went =
                restack_branches(git, store, &order, look, &mut may, (&no_marks, &under.fine), shows)?;
            // The merge has nothing to do with these, and the list marks each.
            went.without(|l| self.beside.get(&l.branch) == Some(&l.why));
            deleted.extend(went.deleted(|_| true));
            let (done, stopped) = went.split(AFTER_MERGE);
            stops.extend(stopped);
            if let Some(shown) = &mut shown {
                for b in &done {
                    shown.tips.insert(b.clone(), git.rev_parse(b)?);
                }
            }
            anyhow::Ok(done)
        };
        let mut done = go(store, &order, &mut look)?;
        let follows = |b: &String| self.follow.as_ref().is_none_or(|all| all.contains(b));
        let mut stranded = stranded(git, store)?;
        stranded.retain(|b| !order.contains(b) && follows(b));
        let mut order = with_above(store, &stranded);
        order.retain(|b| !stay.contains(b));
        let more = go(store, &order, &mut look)?;
        done.extend(more.into_iter().filter(|b| !done.contains(b)).collect::<Vec<_>>());
        prune_let_go(git, store, &self.trunk)?;
        let mut report = Report::ok(self.log);
        report.extend(push_restacked(git, self.forge, &mut look, &done, Words::Go));
        report.stopped = report.stopped.into_iter().chain(held).chain(stops).reduce(Stopped::and);
        report.moved = shown.map(|shown| shown.tips).unwrap_or_default();
        let settled = |b: &str, p: &PullRequest| {
            let waits = store.get(b).is_some_and(|t| self.landed.contains(&t.parent));
            !waits && !self.asks.iter().any(|d| d.pr == p.id)
        };
        let mut told = self.told;
        for (b, last) in last {
            report.left.push(said::has_the_last(git, &b, &last));
            told.push(b);
        }
        for l in deleted
            .into_iter()
            .filter(|l| !told.contains(&l.branch) && !self.stays.contains(&l.branch))
            .collect::<Vec<_>>()
        {
            let open = open_from(&self.open, &l.branch);
            report.left.push(said::deleted_there(&l.branch, &l.with, open));
            told.push(l.branch);
        }
        let is_told = |b: &str| told.iter().any(|t| t == b);
        let quiet =
            |b: &str, to: &str| is_told(b) || is_told(to) || store.ancestors(b).iter().any(|a| is_told(a));
        let open: Vec<_> =
            self.open.iter().filter(|(b, p)| settled(b, p) && !quiet(b, &p.destination_branch)).collect();
        let look = heard_under(git, store, &open, look);
        for (b, p) in open {
            match placed::asks(git, store, b, p).filter(|q| !q.unfetched) {
                Some(asks) => report.left.push(asks.left()),
                None => report.done.extend(astray(git, store, &look, (b, p), &self.open)),
            }
        }
        if !git.branch_exists(&self.original) {
            let back = &self.trunk;
            if done.is_empty() {
                git.checkout(back)?;
            } else {
                progress::run(plan::title::checkout(back), || git.checkout(back))?;
            }
        }
        Ok(report)
    }
}
