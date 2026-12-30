//! Where an open pull request goes is the host's word, and what a branch sits on here follows it
//! (`docs/stacking-model.md`, 38). Every plan and every run reads the record through here.

use anyhow::Result;

use super::newer::short;
use super::{Store, Tracked, gone, waits_for};
use crate::flow::Left;
use crate::forge::{Forge, PrState, ProviderKind, PullRequest};
use crate::git::Git;
use crate::git::journal::Recording;

/// Where the pull request of a branch went when that was last known here. A person who puts the branch elsewhere knows it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OnHost {
    pub pr: u64,
    pub onto: String,
}

impl OnHost {
    pub(crate) fn of(pr: &PullRequest) -> Self {
        Self { pr: pr.id, onto: pr.destination_branch.clone() }
    }
}

/// A branch that sits where its pull request was sent on the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Followed {
    pub pr: u64,
    pub branch: String,
    from: String,
    pub onto: String,
}

impl Followed {
    /// `store` with this, where it does not have it yet.
    pub(super) fn told(&self, store: &mut Store) {
        if let Some(t) = store.branches.get_mut(&self.branch).filter(|t| t.parent == self.from) {
            t.parent.clone_from(&self.onto);
        }
    }
}

impl std::fmt::Display for Followed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { pr, branch, onto, .. } = self;
        write!(f, "#{pr} goes onto {onto} on the host, so {branch} sits on {onto} here now")
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Differs {
    /// Only the host's changed.
    There,
    /// Only the one here did: a person put it there.
    Here,
    /// Both did, or nothing says which.
    Both,
}

fn differs(t: &Tracked, pr: &PullRequest) -> Option<Differs> {
    let to = &pr.destination_branch;
    if t.parent == *to {
        return None;
    }
    Some(match t.on_host.as_ref().filter(|was| was.pr == pr.id) {
        Some(was) if was.onto == *to => Differs::Here,
        Some(was) if was.onto == t.parent => Differs::There,
        _ => Differs::Both,
    })
}

/// An open pull request goes to one branch on the host, and its branch sits on another here, by no move that a person
/// made here alone. One of the two is right, and only a person knows which.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub pr: u64,
    pub branch: String,
    /// What it sits on here.
    pub here: String,
    /// Where the host has it.
    pub there: String,
    /// No fetch has brought that one yet, so nothing can sit on it.
    pub unfetched: bool,
}

impl Question {
    /// The one sentence of it, with no full stop.
    pub fn says(&self) -> String {
        let Self { pr, branch, here, there, unfetched } = self;
        let which = if *unfetched { ", which is not here yet" } else { "" };
        format!("#{pr} goes to {there} on the host{which}, and {branch} sits on {here} here")
    }

    /// The same where the two answers stand under it as buttons.
    pub fn asks(&self) -> String {
        match self.unfetched {
            true => format!("{}. Refresh, then try again", self.says()),
            false => format!("{}. Which one is right?", self.says()),
        }
    }

    /// Each answer: what `track_known` puts the branch on, and what a button for it says. None before a fetch.
    pub fn answers(&self) -> Vec<(String, String)> {
        match self.unfetched {
            true => Vec::new(),
            false => vec![
                (self.here.clone(), format!("Keep it on {}", short(&self.here))),
                (self.there.clone(), format!("Follow the host: {}", short(&self.there))),
            ],
        }
    }

    fn typed(&self) -> String {
        let Self { pr, branch, here, there, unfetched } = self;
        let cli = crate::brand::CLI;
        match unfetched {
            true => "Run `git fetch`, then try again".into(),
            false => format!(
                "`{cli} track {there}` with {branch} checked out follows the host, and `{cli} track {here}` keeps it \
                 on {here}, so that its next push moves #{pr} there"
            ),
        }
    }

    pub(super) fn left(&self) -> Left {
        Left { by_hand: Some(self.typed()), ..Left::of(&self.branch, self.says()) }
    }
}

/// As a terminal says it.
impl std::fmt::Display for Question {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}. {}", self.says(), self.typed())
    }
}

impl std::error::Error for Question {}

/// What a person has to say before `branch` or its pull request moves: the two differ, and not by a move made here.
pub(crate) fn asks(git: &Git, store: &Store, branch: &str, pr: &PullRequest) -> Option<Question> {
    let t = store.get(branch).filter(|_| pr.state == PrState::Open && pr.author_is_me)?;
    if differs(t, pr).is_none_or(|d| d == Differs::Here) {
        return None;
    }
    let there = pr.destination_branch.clone();
    let unfetched = !gone::there(git, &there);
    Some(Question { pr: pr.id, branch: branch.into(), here: t.parent.clone(), there, unfetched })
}

/// The same for a list, which leaves what the next sync follows by itself to that.
pub(crate) fn asks_now(git: &Git, store: &Store, branch: &str, pr: &PullRequest) -> Option<Question> {
    let both = differs(store.get(branch)?, pr) == Some(Differs::Both);
    asks(git, store, branch, pr).filter(|q| both && !q.unfetched)
}

/// Whether what sits on `onto` can only be pushed with it, as no pull request can go there before it has its own.
pub fn goes_with(git: &Git, forge: &dyn Forge, onto: &str) -> Result<bool> {
    let is_open = |p: PullRequest| p.state == PrState::Open;
    Ok(Store::load(git)?.is_tracked(onto) && !forge.pr_for_branch(onto)?.is_some_and(is_open))
}

/// The one of `open` that is of `branch`. Of two, the one that was known here, or neither.
fn of_branch<'a>(t: &Tracked, branch: &str, open: &'a [PullRequest]) -> Option<&'a PullRequest> {
    let is = |p: &&PullRequest| p.is_of(branch) && p.state == PrState::Open;
    let known = |p: &&PullRequest| t.on_host.as_ref().is_some_and(|was| was.pr == p.id);
    match open.iter().filter(is).count() {
        1 => open.iter().find(is),
        _ => open.iter().filter(is).find(known),
    }
}

fn moved_there<'a>(store: &Store, open: &'a [PullRequest]) -> Vec<(String, &'a PullRequest)> {
    let of = |(b, t): (&String, &Tracked)| {
        let pr = of_branch(t, b, open)?;
        (differs(t, pr) == Some(Differs::There)).then(|| (b.clone(), pr))
    };
    store.branches.iter().filter_map(of).collect()
}

/// Whether what the host has `open` changes what `store` says.
pub(crate) fn is_news(forge: &dyn Forge, store: &Store, open: &[PullRequest]) -> bool {
    !forge.is_away() && !moved_there(store, open).is_empty()
}

/// `store` as the host has it, by the `open` pull requests: nothing is written, and old answers move nothing. Where the
/// host does not answer what that takes, it stands as it was.
pub(crate) fn hear(git: &Git, forge: &dyn Forge, store: &mut Store, open: &[PullRequest]) -> Vec<Followed> {
    heard(git, forge, store, open).unwrap_or_else(|e| {
        tracing::info!(target: "murdock::stack", "where the open pull requests go is not known: {e:#}");
        Vec::new()
    })
}

/// The same for what goes no further on half an answer: `store` has all of it or none.
pub(crate) fn heard(
    git: &Git,
    forge: &dyn Forge,
    store: &mut Store,
    open: &[PullRequest],
) -> Result<Vec<Followed>> {
    if forge.is_away() {
        return Ok(Vec::new());
    }
    let mut now = store.clone();
    agree(&mut now, open);
    let mut waiting = moved_there(&now, open);
    let mut followed = Vec::new();
    // One may go onto a branch that has to leave it first.
    loop {
        let mut stays = Vec::new();
        for (b, pr) in &waiting {
            match follow_one(git, forge, &mut now, b, pr)? {
                Some(went) => followed.push(went),
                None => stays.push((b.clone(), *pr)),
            }
        }
        if stays.is_empty() || stays.len() == waiting.len() {
            *store = now;
            return Ok(followed);
        }
        waiting = stays;
    }
}

/// Notes where each goes that goes where it sits.
fn agree(store: &mut Store, open: &[PullRequest]) {
    for (b, t) in &mut store.branches {
        if let Some(pr) = of_branch(t, b, open).filter(|pr| pr.destination_branch == t.parent) {
            t.on_host = Some(OnHost::of(pr));
        }
    }
}

fn follow_one(
    git: &Git,
    forge: &dyn Forge,
    store: &mut Store,
    branch: &str,
    pr: &PullRequest,
) -> Result<Option<Followed>> {
    let to = &pr.destination_branch;
    let Some(Tracked { parent: from, base, .. }) = store.get(branch).cloned() else { return Ok(None) };
    if to == branch
        || !git.branch_exists(branch)
        || !gone::there(git, to)
        || super::refuse_cycle(store, branch, to).is_err()
        || waits_for(git, store, &from).is_some()
        || landed_at(forge, &from, to)?
    {
        return Ok(None);
    }
    let Some(base) = starts_at(git, &base, branch, to)? else { return Ok(None) };
    let t = store.branches.get_mut(branch).expect("read above");
    (t.parent, t.base, t.on_host) = (to.clone(), base, Some(OnHost::of(pr)));
    Ok(Some(Followed { pr: pr.id, branch: branch.to_string(), from, onto: to.clone() }))
}

/// Whether `from` merged, and into `to` in the end: what sat on it is moved by the sync that takes it away.
fn landed_at(forge: &dyn Forge, from: &str, to: &str) -> Result<bool> {
    let (mut at, mut seen) = (from.to_string(), Vec::new());
    while at != to && !seen.contains(&at) {
        let pr = forge.prs_for_branches(&[&at])?.remove(&at);
        let Some(pr) = pr.filter(|p| p.state == PrState::Merged) else { return Ok(false) };
        seen.push(std::mem::replace(&mut at, pr.lands_on().to_string()));
    }
    Ok(at == to && !seen.is_empty())
}

/// Where the commits of `branch` start once it is on `to`: where it left that, as the host counts them. What it was
/// built on stays out where `to` has that by other commits.
fn starts_at(git: &Git, base: &str, branch: &str, to: &str) -> Result<Option<String>> {
    let to = git.newest(to);
    let Some(met) = git.shared_commit(&to, branch)? else { return Ok(None) };
    let is_over = met != base && git.is_ancestor(&met, base) && git.is_ancestor(base, branch);
    let has = is_over && git.range_landed(base, &to, &met)?;
    Ok(Some(if has { base.to_string() } else { met }))
}

/// The same for `branch` and all it is stacked with, which are all the host is asked of.
fn hear_kin(git: &Git, forge: &dyn Forge, store: &mut Store, branch: &str) -> Result<Vec<Followed>> {
    if forge.kind() == ProviderKind::Local || forge.is_away() {
        return Ok(Vec::new());
    }
    let (mut asked, mut open, mut followed) = (Vec::<String>::new(), Vec::new(), Vec::new());
    let mut now = store.clone();
    loop {
        let family = now.ancestors(branch).into_iter().chain([branch.to_string()]);
        let family = family.chain(now.descendants(branch));
        let new: Vec<String> = family.filter(|b| now.is_tracked(b) && !asked.contains(b)).collect();
        if new.is_empty() {
            *store = now;
            return Ok(followed);
        }
        let prs = forge.prs_for_branches(&super::strs(&new))?;
        open.extend(prs.into_values().filter(|p| p.state == PrState::Open));
        asked.extend(new);
        followed.extend(heard(git, forge, &mut now, &open)?);
    }
}

/// Where the host does not answer, the record stands as it was.
pub fn hear_of(git: &Git, forge: &dyn Forge, store: &mut Store, branch: &str) -> Vec<Followed> {
    hear_kin(git, forge, store, branch).unwrap_or_else(|e| {
        tracing::info!(target: "murdock::stack", "where the pull requests of {branch} go is not known: {e:#}");
        Vec::new()
    })
}

/// A push goes nowhere on an old answer. What git alone refuses is said before what the host did not.
pub fn hear_for_push(git: &Git, forge: &dyn Forge, store: &mut Store, top: &str) -> Result<Vec<Followed>> {
    let heard = hear_kin(git, forge, store, top);
    if heard.is_err() {
        gone::refuse_push(git, forge, store, &super::stack_chain(store, top)?)?;
    }
    heard
}

/// `hear_of` written down, for what runs on it.
pub fn follow(git: &Recording, forge: &dyn Forge, branch: &str) -> Result<Vec<Followed>> {
    let mut store = Store::load(git)?;
    let followed = hear_of(git, forge, &mut store, branch);
    save(git, &mut store, &followed)?;
    Ok(followed)
}

/// The same for the push of `top`: what goes with it.
pub(super) fn follow_push(git: &Recording, forge: &dyn Forge, top: &str) -> Result<Vec<(String, String)>> {
    let mut store = Store::load(git)?;
    let followed = hear_for_push(git, forge, &mut store, top)?;
    save(git, &mut store, &followed)?;
    super::push_chain(forge, &store, top)
}

/// `follow_push` of each of `tops` as one.
pub(super) fn follow_pushes(
    git: &Recording,
    forge: &dyn Forge,
    tops: &[String],
) -> Result<Vec<(String, String)>> {
    let mut store = Store::load(git)?;
    let followed = hear_for_pushes(git, forge, &mut store, tops)?;
    save(git, &mut store, &followed)?;
    super::push_chains(git, forge, &store, tops)
}

pub fn hear_for_pushes(
    git: &Git,
    forge: &dyn Forge,
    store: &mut Store,
    tops: &[String],
) -> Result<Vec<Followed>> {
    let mut followed = Vec::new();
    for top in tops {
        followed.extend(hear_for_push(git, forge, store, top)?);
    }
    Ok(followed)
}

pub(super) fn save(git: &Git, store: &mut Store, followed: &[Followed]) -> Result<()> {
    match followed {
        [] => Ok(()),
        _ => store.save(git, &followed.iter().map(Followed::to_string).collect::<Vec<_>>().join(". ")),
    }
}

/// Notes where `prs` go by now, as this sent them there or opened them.
pub(super) fn note_sent(git: &Git, prs: &[PullRequest]) -> Result<()> {
    note(git, &mut Store::load(git)?, prs)
}

/// Notes that this sent one elsewhere than `branch` sits, which is no move of the host's. `store` may have more that is
/// not written down yet.
pub(super) fn note_move(git: &Git, store: &mut Store, branch: &str, sent: &OnHost) -> Result<()> {
    let mut written = Store::load(git)?;
    for s in [&mut written, store] {
        s.branches.entry(branch.into()).and_modify(|t| t.on_host = Some(sent.clone()));
    }
    written.save(git, "note where the pull requests go")
}

pub(super) fn note(git: &Git, store: &mut Store, prs: &[PullRequest]) -> Result<()> {
    let was = store.clone();
    agree(store, prs);
    match *store == was {
        true => Ok(()),
        false => store.save(git, "note where the pull requests go"),
    }
}
