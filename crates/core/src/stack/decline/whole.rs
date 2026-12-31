//! All open pull requests of a stack declined in one go, and the branches of what is declined taken off origin
//! (`docs/stacking-model.md` 36).

use std::collections::{BTreeMap, HashMap};

use super::{NotDone, Plan, Words, declined, still_open, stopped, unanswered};
use crate::brand::CLI;
use crate::flow::{Left, Report};
use crate::forge::{Forge, PrState, ProviderKind, PullRequest};
use crate::git::journal::{self, Told};
use crate::git::{Git, TakenOff, twelve};
use crate::progress;
use crate::stack::bases::{Keep, Stays};
use crate::stack::plan::title;
use crate::text::{and, shell_name, shell_word};
use anyhow::{Result, bail};

/// What a person picked of all that a decline can do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Picks {
    /// The whole stack, and not only the one.
    pub whole: bool,
    /// Of the stack, somebody else's too.
    pub theirs: bool,
    /// Of only the one, whether what stands on it goes onto what is under it.
    pub moves: bool,
    /// The branches go on origin.
    pub deletes: bool,
}

/// Only the one, and whether what stands on it goes elsewhere.
impl From<bool> for Picks {
    fn from(moves: bool) -> Self {
        Self { moves, ..Self::default() }
    }
}

/// An open pull request of the stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct One {
    pub pr: u64,
    pub title: String,
    pub branch: String,
    pub onto: String,
    theirs: Option<String>,
    head: Option<String>,
    forks: bool,
}

impl One {
    pub(super) fn of(pr: &PullRequest) -> Self {
        Self {
            pr: pr.id,
            title: pr.title.clone(),
            branch: pr.source_branch.clone(),
            onto: pr.destination_branch.clone(),
            theirs: (!pr.author_is_me).then(|| pr.author.clone()),
            head: pr.source_commit.clone(),
            forks: pr.from_fork,
        }
    }

    /// Its branch on origin. A fork's is not there.
    pub(super) fn on_origin(&self) -> Option<&str> {
        (!self.forks).then_some(&self.branch)
    }

    /// `origin`: what origin has, where the host did not say the commit.
    pub(super) fn at(&mut self, origin: &HashMap<String, String>) {
        if self.head.is_none() && !self.forks {
            self.head = origin.get(&self.branch).cloned();
        }
    }

    /// The commit it is at on the host.
    pub fn head(&self) -> Option<&str> {
        self.head.as_deref()
    }

    pub fn named(&self) -> String {
        self.theirs.as_ref().map_or(format!("#{}", self.pr), |who| format!("{who}'s #{}", self.pr))
    }

    fn stays_open(&self) -> String {
        format!("{} {} stays open.", self.named(), self.title)
    }

    /// Whether `now` is what was shown.
    fn is_still(&self, now: &PullRequest) -> bool {
        // A title is no reason to stop, and not every answer has the commit, or the whole of it.
        let at = now.source_commit.is_none() || now.is_at(self.head());
        at && Self { title: self.title.clone(), head: self.head.clone(), ..Self::of(now) } == *self
    }
}

/// The last to go of `goes` from each branch: until then the branch has one open.
fn last_of_each<'a>(goes: &[&'a One]) -> Vec<&'a One> {
    let later = |i: usize| goes[i + 1..].iter().any(|o| o.on_origin() == goes[i].on_origin());
    (0..goes.len()).filter(|i| !goes[*i].forks && !later(*i)).map(|i| goes[i]).collect()
}

/// A branch of the stack on origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum There {
    Gone,
    /// The commit it is at, which the branch here has.
    At(String),
    /// Why it stays, whatever is picked.
    Stays(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Origin {
    Reading,
    /// With no checkout nobody knows what is only there.
    NoCheckout,
    Read(BTreeMap<String, There>),
}

/// The tick that takes the branches off origin. It is off where none may go, and says why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tick {
    pub says: String,
    pub can: bool,
}

/// The stack that `pr` is in as the host has it, what is on top first. `ends` says of a branch that no stack goes on
/// through it. Nor does one through a branch that two are open from: what stands there still stands on something.
pub(super) fn stack_of(
    pr: &PullRequest,
    open: &[&PullRequest],
    ends: &dyn Fn(&PullRequest) -> bool,
) -> Vec<One> {
    let open: Vec<&PullRequest> = open.iter().copied().filter(|p| p.id != pr.id).chain([pr]).collect();
    let from = |branch: &str| {
        let mut all = open.iter().copied().filter(|p| !p.from_fork && p.source_branch == branch);
        let one = all.next().filter(|_| all.next().is_none())?;
        (!ends(one)).then_some(one)
    };
    let mut low = vec![pr];
    while let Some(under) = from(&low[low.len() - 1].destination_branch)
        && !low.iter().any(|p| p.id == under.id)
    {
        low.push(under);
    }
    let mut all: Vec<&PullRequest> = low.pop().into_iter().collect();
    let mut at = 0;
    while let Some(on) = all.get(at).copied() {
        at += 1;
        if on.from_fork || from(&on.source_branch).is_none_or(|p| p.id != on.id) {
            continue;
        }
        let mut above: Vec<&PullRequest> =
            open.iter().copied().filter(|p| p.destination_branch == on.source_branch).collect();
        above.sort_by_key(|p| p.id);
        above.retain(|p| !all.iter().any(|a| a.id == p.id));
        all.extend(above);
    }
    all.into_iter().rev().map(One::of).collect()
}

/// Every branch of `stack` with what becomes of it on origin, asked now.
pub(super) fn on_origin(
    git: &Git,
    forge: &dyn Forge,
    (pr, stack): (u64, &[One]),
    keep: &Keep,
    there: Option<HashMap<String, String>>,
) -> Origin {
    let trunk = git.trunk().ok();
    let why = |one: &One| -> There {
        let Some(there) = &there else { return There::Stays("origin does not answer".into()) };
        let Some(at) = there.get(&one.branch) else { return There::Gone };
        if let Some(who) = one.theirs.as_ref().filter(|_| one.pr != pr) {
            return There::Stays(format!("it is {who}'s"));
        }
        match &trunk {
            None => return There::Stays("which branch is trunk could not be read".into()),
            Some(trunk) if *trunk == one.branch => return There::Stays("it is trunk".into()),
            Some(_) => {}
        }
        match keep.why(&one.branch, Some(one.pr)) {
            Some(Stays::Base | Stays::Kept) => return There::Stays("others build on it".into()),
            Some(Stays::NotKnown(host)) => {
                return There::Stays(format!("{} could not say whether others build on it", host.label()));
            }
            None => {}
        }
        if let Err(why) = holds(git, &one.branch, at) {
            return There::Stays(why.into());
        }
        match was_theirs(forge, one) {
            Ok(None) => There::At(at.clone()),
            Ok(Some(was)) => There::Stays(format!("{} was from it", One::of(&was).named())),
            Err(_) => There::Stays(format!("{} could not say whose it is", forge.kind().label())),
        }
    };
    // Each may ask the host.
    let ours: Vec<&One> = stack.iter().filter(|one| !one.forks).collect();
    let all = crate::work::each("decline", 8, &ours, |one| why(one));
    let unread = || There::Stays(format!("{} could not be read", forge.kind().label()));
    let mut read = BTreeMap::new();
    for (one, there) in ours.iter().zip(all) {
        let there = there.unwrap_or_else(|_| unread());
        // Of two from one branch, the one that keeps it counts.
        if !matches!(read.get(&one.branch), Some(There::Stays(_))) {
            read.insert(one.branch.clone(), there);
        }
    }
    Origin::Read(read)
}

/// Somebody else's declined one from the branch of one of mine. A run that stopped half way may have declined it, and
/// said that the branch stays as theirs.
fn was_theirs(forge: &dyn Forge, one: &One) -> Result<Option<PullRequest>> {
    if one.theirs.is_some() {
        return Ok(None);
    }
    Ok(forge.declined_from(&one.branch)?.into_iter().find(|p| !p.author_is_me))
}

/// Whether the branch here has all that origin has of it at `at`, so that nothing is lost there.
fn holds(git: &Git, branch: &str, at: &str) -> std::result::Result<(), &'static str> {
    let Ok(here) = git.rev_parse(&format!("refs/heads/{branch}")) else {
        return Err("it is not on this computer");
    };
    match git.has_commit(at) && git.is_ancestor(at, &here) {
        true => Ok(()),
        false => Err("origin has commits that are not in it here"),
    }
}

impl Plan {
    /// With the stack it is in and what stands near it, by the open pull requests at hand.
    pub fn with_stack<'a>(
        mut self,
        pr: &PullRequest,
        open: impl IntoIterator<Item = &'a PullRequest>,
        ends: &dyn Fn(&PullRequest) -> bool,
    ) -> Self {
        let open: Vec<&PullRequest> = open.into_iter().filter(|p| p.state == PrState::Open).collect();
        self.stack = stack_of(pr, &open, ends);
        let of_it = |b: &str| self.stack.iter().any(|one| one.on_origin() == Some(b));
        let near =
            open.iter().filter(|p| of_it(&p.destination_branch) || !p.from_fork && of_it(&p.source_branch));
        self.near = near.map(|p| One::of(p)).collect();
        self.near.sort_by_key(|p| p.pr);
        self
    }

    pub fn in_no_checkout(mut self) -> Self {
        self.origin = Origin::NoCheckout;
        self
    }

    /// The same as far as `picks` rests on it: the rest may change meanwhile.
    pub(super) fn seen(&self, picks: Picks) -> Self {
        let mut it = self.clone();
        if picks.whole {
            (it.goes, it.local, it.alone, it.links) = Default::default();
            (it.stays, it.unsure) = Default::default();
        } else {
            it.guessed = None;
            it.stack.retain(|one| one.pr == self.pr);
            it.near.retain(|p| p.onto == self.branch || p.branch == self.branch);
            it.sits.retain(|(_, on)| *on == self.branch);
            if let Origin::Read(all) = &mut it.origin {
                all.retain(|b, _| *b == self.branch);
            }
        }
        if !picks.deletes {
            it.origin = Origin::Reading;
            if !picks.whole {
                (it.near, it.sits) = Default::default();
            }
        }
        it
    }

    /// "Only #1" and "The whole stack (3)", where there is a stack.
    pub fn reach(&self) -> Option<[String; 2]> {
        let all = self.stack.len();
        (all > 1).then(|| [format!("Only #{}", self.pr), format!("The whole stack ({all})")])
    }

    /// What is declined, in the order it is.
    pub fn declines(&self, picks: Picks) -> Vec<&One> {
        let picked = |one: &&One| one.pr == self.pr || picks.whole && (picks.theirs || one.theirs.is_none());
        self.stack.iter().filter(picked).collect()
    }

    /// The tick that declines somebody else's of the stack too.
    pub fn theirs(&self) -> Option<String> {
        let theirs: Vec<String> =
            self.stack.iter().filter(|o| o.pr != self.pr && o.theirs.is_some()).map(One::named).collect();
        let theirs: Vec<&str> = theirs.iter().map(String::as_str).collect();
        (!theirs.is_empty()).then(|| format!("Also decline {}", and(&theirs)))
    }

    /// Whether a person has to say yes to this very plan: it closes, moves or deletes what is somebody else's, or
    /// nobody knows that it is a stack.
    pub fn needs_a_yes(&self, picks: Picks) -> bool {
        let others = self.declines(picks).iter().any(|one| one.pr != self.pr && one.theirs.is_some());
        let deletes_theirs = || {
            let theirs = |b: &str| self.stack.iter().any(|one| one.branch == b && one.theirs.is_some());
            self.off_origin(picks).iter().any(|(b, _)| theirs(b))
        };
        others
            || (picks.whole && self.guessed.is_some())
            || (!picks.whole && picks.moves && self.asks())
            || deletes_theirs()
    }

    /// Each of the stack, what is on top first, and what is left of it.
    pub(super) fn all_of_it(&self, picks: Picks) -> Vec<String> {
        let goes = self.declines(picks);
        let line = |one: &One| match goes.iter().any(|g| g.pr == one.pr) {
            true => format!("{} {}", one.named(), one.title),
            false => one.stays_open(),
        };
        self.stack.iter().map(line).chain(self.afterwards(picks)).collect()
    }

    /// What is not declined with it and where its work is then, once the whole stack is.
    pub fn stays(&self, picks: Picks) -> Vec<String> {
        let goes = self.declines(picks);
        let open = self.stack.iter().filter(|one| !goes.iter().any(|g| g.pr == one.pr));
        open.map(One::stays_open).chain(self.afterwards(picks)).collect()
    }

    fn afterwards(&self, picks: Picks) -> Vec<String> {
        let sits = |(b, on): &(String, String)| format!("{b}, which has no pull request yet, stays on {on}.");
        let mut out: Vec<String> = self.sits.iter().map(sits).collect();
        let left: Vec<String> = self.left(picks).map(One::named).collect();
        out.push(match left.len() {
            0 => "The work is then in no open pull request.".to_string(),
            n => format!(
                "Only what {} {} is then still in an open pull request.",
                and(&left.iter().map(String::as_str).collect::<Vec<_>>()),
                if n == 1 { "has" } else { "have" }
            ),
        });
        out
    }

    /// What the host can still do about it afterwards, and what stays.
    pub fn after(&self, host: ProviderKind, picks: Picks) -> &'static str {
        host.after_decline(self.declines(picks).len() > 1, !self.off_origin(picks).is_empty())
    }

    /// What a run does, a line for each, in the order it does them.
    pub fn steps(&self, picks: Picks) -> Vec<String> {
        let mut out = match (picks.whole, picks.moves) {
            (true, _) => {
                let one = |one: &One| format!("Decline {} {}", one.named(), one.title);
                self.declines(picks).into_iter().map(one).collect()
            }
            (false, true) => [self.goes(picks), vec![title::decline(self.pr)]].concat(),
            (false, false) => vec![title::decline(self.pr)],
        };
        out.extend(self.off_origin(picks).iter().map(|(b, _)| title::delete_on_origin(b)));
        out
    }

    /// Those near it that are open afterwards.
    fn left(&self, picks: Picks) -> impl Iterator<Item = &One> {
        let gone: Vec<u64> = self.declines(picks).iter().map(|one| one.pr).collect();
        self.near.iter().filter(move |p| !gone.contains(&p.pr))
    }

    /// What still needs `branch` on origin once that is done.
    fn needed_by(&self, branch: &str, picks: Picks) -> Option<String> {
        let moves = picks.moves && !picks.whole;
        for p in self.left(picks) {
            if p.on_origin() == Some(branch) {
                return Some(format!("{} is open from it too", p.named()));
            }
            if p.onto == branch && !(moves && self.goes.iter().any(|g| g.deed.pr == p.pr)) {
                return Some(format!("{} stands on it", p.named()));
            }
        }
        let moved = |b: &String| moves && self.local.iter().any(|l| l.branch == *b);
        let (b, _) = self.sits.iter().find(|(b, on)| on == branch && !moved(b))?;
        Some(format!("{b} sits on it here"))
    }

    /// The branches of what is declined, each with the commit it is at on origin where it can go there, or with why
    /// it stays.
    fn sorted(&self, picks: Picks) -> Vec<(&str, std::result::Result<&str, String>)> {
        let Origin::Read(there) = &self.origin else { return Vec::new() };
        let of = |one: &One| match there.get(&one.branch)? {
            There::Gone => None,
            There::Stays(why) => Some(Err(why.clone())),
            There::At(at) => Some(self.needed_by(&one.branch, picks).map_or(Ok(at.as_str()), Err)),
        };
        let goes = last_of_each(&self.declines(picks));
        goes.into_iter().filter_map(|one| Some((one.branch.as_str(), of(one)?))).collect()
    }

    /// The branches that go on origin, each with the commit it is at there.
    pub fn off_origin(&self, picks: Picks) -> Vec<(String, String)> {
        let goes =
            |(b, at): (&str, std::result::Result<&str, String>)| Some((b.to_string(), at.ok()?.to_string()));
        match picks.deletes {
            true => self.sorted(picks).into_iter().filter_map(goes).collect(),
            false => Vec::new(),
        }
    }

    /// The branches that stay on origin though the rest may go, each with why.
    pub fn stays_on_origin(&self, picks: Picks) -> Vec<String> {
        let stays = |(b, at): (&str, std::result::Result<&str, String>)| {
            Some(format!("{b} stays on origin: {}.", at.err()?))
        };
        self.sorted(picks).into_iter().filter_map(stays).collect()
    }

    /// None where nobody could delete any: a fork's, or no checkout.
    pub fn tick(&self, picks: Picks) -> Option<Tick> {
        let ours = last_of_each(&self.declines(picks));
        if ours.is_empty() || self.origin == Origin::NoCheckout {
            return None;
        }
        let also = |names: &[&str]| {
            let whose = match ours[..] {
                [One { theirs: Some(who), .. }] => format!("{who}'s "),
                _ => String::new(),
            };
            format!("Also delete {whose}{} on origin", and(names))
        };
        if self.origin == Origin::Reading {
            let names: Vec<&str> = ours.iter().map(|one| one.branch.as_str()).collect();
            return Some(Tick { says: also(&names), can: false });
        }
        let all = self.sorted(picks);
        let go: Vec<&str> = all.iter().filter(|(_, at)| at.is_ok()).map(|(b, _)| *b).collect();
        let says = match (&go[..], &all[..]) {
            ([], []) => match ours[..] {
                [one] => format!("{} is not on origin", one.branch),
                _ => "None of the branches is on origin".into(),
            },
            ([], [(b, Err(why))]) => format!("{b} stays on origin: {why}"),
            ([], _) => "None of the branches can go on origin".into(),
            _ => also(&go),
        };
        Some(Tick { says, can: !go.is_empty() })
    }

    /// `stays_on_origin` for a question whose tick is there: one that stays alone is in its words already.
    pub fn stays_beside_the_tick(&self, picks: Picks) -> Vec<String> {
        let stays = self.stays_on_origin(picks);
        if stays.len() == 1 && !self.tick(picks).is_some_and(|t| t.can) { Vec::new() } else { stays }
    }
}

/// The branches that went on origin, and those that did not.
#[derive(Default)]
pub(super) struct Taken {
    gone: Vec<String>,
    left: Vec<Left>,
}

impl Taken {
    /// Takes `branch` off origin where it is still at `at`. A moment passed since the question, so what it rests on is
    /// asked again. `done`: those just declined, which a host may still list.
    pub(super) fn take(&mut self, git: &Git, forge: &dyn Forge, (branch, at): (&str, &str), done: &[u64]) {
        match take_off(git, forge, (branch, at), done) {
            Ok(()) => self.gone.push(branch.to_string()),
            Err(Kept { why, unanswered: false }) => self.stays(branch, &why),
            Err(Kept { why, unanswered: true }) => self.unanswered((branch, at), &why),
        }
    }

    fn stays(&mut self, branch: &str, why: &str) {
        self.left.push(Left::of(branch, format!("{branch} stays on origin: {why}")));
    }

    /// No later run offers it again, so a person gets the command. It deletes only what the question showed.
    fn unanswered(&mut self, (branch, at): (&str, &str), why: &str) {
        let args = [format!("--force-with-lease=refs/heads/{branch}:{at}"), format!(":refs/heads/{branch}")];
        let [lease, gone] = match shell_name(branch) == branch {
            true => args,
            false => args.map(|arg| shell_word(&arg)),
        };
        let by_hand =
            format!("`git push {lease} origin {gone}` deletes it there, once no pull request needs it");
        journal::leaves(&Told { what: format!("{branch} may still be on origin"), by_hand: by_hand.clone() });
        self.stays(branch, why);
        self.left.iter_mut().last().expect("just left").by_hand = Some(by_hand);
    }

    pub(super) fn told(self, mut report: Report) -> Report {
        if !self.gone.is_empty() {
            let names = and(&self.gone.iter().map(String::as_str).collect::<Vec<_>>());
            let still = if self.gone.len() == 1 { "It is" } else { "They are" };
            report.done.push(format!("Deleted {names} on origin. {still} still on this computer"));
        }
        report.left.extend(self.left);
        report
    }
}

/// Why a branch is still on origin.
struct Kept {
    why: String,
    /// Nobody said that it has to stay.
    unanswered: bool,
}

fn take_off(
    git: &Git,
    forge: &dyn Forge,
    (branch, at): (&str, &str),
    done: &[u64],
) -> std::result::Result<(), Kept> {
    let kept = |why: String| Kept { why, unanswered: false };
    let unanswered = |why: String| Kept { why, unanswered: true };
    forge.invalidate_cache();
    let open = forge.list_open_prs().map_err(|e| {
        unanswered(format!("the host could not say whether another pull request needs it: {e:#}"))
    })?;
    let needs = |p: &&PullRequest| {
        !done.contains(&p.id)
            && p.state == PrState::Open
            && (p.destination_branch == branch || !p.from_fork && p.source_branch == branch)
    };
    if let Some(p) = open.iter().find(needs) {
        return Err(kept(format!("#{} needs it", p.id)));
    }
    holds(git, branch, at).map_err(|why| kept(why.into()))?;
    let went =
        progress::run(title::delete_on_origin(branch), || git.delete_remote_branch("origin", branch, at));
    match went.err().map(|e| git.became_of(e, ("origin", branch, at))) {
        None | Some(TakenOff::Gone) => Ok(()),
        Some(TakenOff::Moved) => Err(kept("somebody pushed to it since".into())),
        Some(TakenOff::Refused(e)) => Err(kept(format!("origin did not take it: {e:#}"))),
        Some(TakenOff::NotKnown(e)) => {
            Err(unanswered(format!("origin gave no answer, and it may be gone by now: {e:#}")))
        }
    }
}

/// The one to ask about for the whole stack of `id`: itself while it is open. Declined by a run that stopped halfway, it
/// is one of mine in what is open under it, where the host leads to one stack alone. Never a teammate's, which would
/// be declined as the one that was picked. An error names an open one, where there is one.
pub fn goes_on(git: Option<&Git>, forge: &dyn Forge, id: u64, bases: &[String]) -> Result<u64> {
    forge.invalidate_cache();
    let pr = forge.get_pr(id)?;
    // Of any other state `plan` says what it is.
    if pr.state != PrState::Declined {
        return Ok(id);
    }
    let open = forge.list_open_prs()?;
    let keep = match git {
        Some(git) => Keep::of(git, forge)?,
        None => Keep::named(forge, Vec::new()),
    };
    let keep = keep.and(bases.to_vec());
    let trunk = git.and_then(|git| git.trunk().ok());
    let from = |branch: &str| -> Vec<&PullRequest> {
        open.iter().filter(|p| !p.from_fork && p.source_branch == branch).collect()
    };
    // Mine that stand on a declined one were not there when its stack was declined, or it was no stack.
    let on = |branch: &str| -> Vec<&PullRequest> {
        open.iter().filter(|p| p.author_is_me && p.destination_branch == branch).collect()
    };
    let mut sure = trunk.is_some();
    let mut others: Vec<&PullRequest> = Vec::new();
    if !pr.from_fork {
        others = from(&pr.source_branch);
        let stands = on(&pr.source_branch);
        // What goes to a base is no part of a stack.
        if !stands.is_empty() && keep.why(&pr.source_branch, Some(id)) != Some(Stays::Base) {
            others.extend(stands);
        }
    }
    let (mut ways, mut seen) = (vec![pr.destination_branch.clone()], Vec::<String>::new());
    let mut unders: Vec<&PullRequest> = Vec::new();
    while let Some(at) = ways.pop() {
        if trunk.as_ref() == Some(&at) || seen.contains(&at) {
            continue;
        }
        let ends = |pr: u64| keep.why(&at, Some(pr));
        match from(&at)[..] {
            [one] => {
                let why = ends(one.id);
                sure &= !matches!(why, Some(Stays::NotKnown(_)));
                if why != Some(Stays::Base) {
                    unders.push(one);
                    // A run leaves a teammate's open and goes on under it.
                    ways.extend((!one.author_is_me).then(|| one.destination_branch.clone()));
                }
            }
            [] => {
                // The run declined that one too.
                let declined = forge.declined_from(&at);
                sure &= declined.is_ok();
                let declined = declined.unwrap_or_default();
                let why = declined.first().and_then(|one| ends(one.id));
                sure &= !matches!(why, Some(Stays::NotKnown(_)));
                if why != Some(Stays::Base) && !declined.is_empty() {
                    others.extend(on(&at));
                    ways.extend(declined.iter().map(|p| p.destination_branch.clone()));
                    ways.sort();
                    ways.dedup();
                    sure &= ways.len() == 1;
                }
            }
            // No stack goes on through it.
            _ => {}
        }
        seen.push(at);
    }
    let ends = |p: &PullRequest| {
        trunk.as_ref() == Some(&p.source_branch)
            || keep.why(&p.source_branch, Some(p.id)) == Some(Stays::Base)
    };
    // Under it, or beside it on a teammate's.
    let beside = || {
        let stack = stack_of(unders.first()?, &open.iter().collect::<Vec<_>>(), &ends);
        stack.iter().rfind(|one| one.theirs.is_none()).map(|one| one.pr)
    };
    let mine = unders.iter().find(|p| p.author_is_me).map(|p| p.id).or_else(beside);
    if let Some(mine) = mine.filter(|_| sure && others.is_empty()) {
        return Ok(mine);
    }
    let named = mine.or(unders.iter().chain(&others).next().map(|p| p.id));
    match named {
        Some(open) => bail!(
            "#{id} is declined already. #{open} is open and may be of its stack: `{CLI} decline {open} --stack` asks about that one"
        ),
        None if sure => bail!("#{id} is declined already, and nothing under it is open"),
        None => bail!("#{id} is declined already, and what else its stack has could not be read"),
    }
}

/// From the top down, so that a stop halfway leaves a stack, and the same again goes on from there. The branch of
/// each goes right after it.
pub(super) fn run(git: Option<&Git>, forge: &dyn Forge, now: &Plan, picks: Picks) -> Result<Report> {
    let off: BTreeMap<String, String> = now.off_origin(picks).into_iter().collect();
    let (mut done, mut taken) = (Vec::<u64>::new(), Taken::default());
    let (mut stop, mut untold) = (None, Vec::new());
    let goes = now.declines(picks);
    let last = last_of_each(&goes);
    for one in goes {
        let off = off.get(&one.branch).filter(|_| last.iter().any(|l| l.pr == one.pr));
        let went = match still(forge, one) {
            Ok(true) => declined(forge, one.pr, &Words::of(now)),
            Ok(false) => Ok(Vec::new()),
            Err(e) if done.is_empty() => return Err(e.context(nothing(one))),
            Err(e) => {
                stop = Some((one.pr, format!("it was not declined: {e:#}")));
                break;
            }
        };
        match went {
            Ok(said) => {
                done.push(one.pr);
                untold.extend(said);
            }
            Err(NotDone { e, may: false }) if done.is_empty() => return Err(e.context(nothing(one))),
            Err(NotDone { e, may: false }) => {
                stop = Some((one.pr, still_open(&e)));
                break;
            }
            Err(NotDone { e, may: true }) => {
                // Where it is declined, the same again finds it no more and says nothing of its branch.
                if let Some(at) = off {
                    let why = format!("nobody knows yet whether #{} is declined", one.pr);
                    taken.unanswered((&one.branch, at), &why);
                }
                stop = Some((one.pr, unanswered(&e)));
                break;
            }
        }
        if let Some((git, at)) = git.zip(off) {
            taken.take(git, forge, (&one.branch, at), &done);
        }
    }
    let names: Vec<String> = done.iter().map(|id| format!("#{id}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut log = if names.is_empty() { Vec::new() } else { vec![format!("Declined {}", and(&names))] };
    log.extend(untold);
    Ok(taken.told(match stop {
        Some((id, why)) => stopped(id, log, why),
        None => Report::ok(log),
    }))
}

fn nothing(one: &One) -> String {
    format!("nothing was changed: #{} was not declined", one.pr)
}

/// Whether one that is as it was shown is still to be declined. What was closed meanwhile is done.
fn still(forge: &dyn Forge, one: &One) -> Result<bool> {
    forge.invalidate_pr(one.pr);
    let now = forge.get_pr(one.pr)?;
    match now.state {
        PrState::Declined | PrState::Superseded => Ok(false),
        PrState::Open if one.is_still(&now) => Ok(true),
        PrState::Open => {
            let at = now.source_commit.as_deref().map(|at| format!(", at {} now", twelve(at)));
            bail!("it changed since this was shown{}", at.unwrap_or_default());
        }
        _ => bail!("it is {} by now", format!("{:?}", now.state).to_lowercase()),
    }
}
