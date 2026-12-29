//! Which pull requests a push, a rename or a fold tells the host are one stack, where the host merges a stack as
//! one. The plan names them, and the run links what its plan named and no other (`docs/hosts.md`).

use super::plan::title;
use super::{BranchInfo, Intent, Look, Store, Submitted, bases, branch_states, merge, shared_branches};
use crate::forge::{Forge, HostStack, PrState, PullRequest};
use crate::git::Git;
use crate::progress;

/// Pull requests that become one stack on `base`, bottom first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    line: Vec<Member>,
    base: String,
    /// The branch whose push it goes with.
    with: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Member {
    branch: String,
    /// None for the one that the run opens.
    pr: Option<u64>,
    /// Who opened it, if somebody else did.
    theirs: Option<String>,
}

impl Member {
    fn name(&self) -> String {
        match (self.pr, &self.theirs) {
            (Some(id), Some(who)) => format!("{who}'s #{id}"),
            (Some(id), None) => format!("#{id}"),
            (None, _) => format!("{}'s new pull request", self.branch),
        }
    }
}

impl Link {
    pub fn title(&self) -> String {
        title::link(&self.names())
    }

    /// The same as a sentence, for a plan that shows no steps.
    pub(super) fn plain(&self) -> String {
        format!("The host links {}.", super::said::one_stack(&self.names()))
    }

    pub(super) fn has_theirs(&self) -> bool {
        self.line.iter().any(|m| m.theirs.is_some())
    }

    fn names(&self) -> Vec<String> {
        self.line.iter().map(Member::name).collect()
    }

    fn has(&self, branch: &str) -> bool {
        self.line.iter().any(|m| m.branch == branch)
    }

    pub(super) fn meets(&self, other: &Link) -> bool {
        self.line.iter().any(|m| other.has(&m.branch))
    }
}

/// The branches as a push reads them for its links: none where the host keeps no stacks.
pub(super) fn rows(git: &Git, forge: &dyn Forge, store: &Store) -> Vec<BranchInfo> {
    if !forge.capabilities().merges_stacks {
        return Vec::new();
    }
    let Ok(mut rows) = branch_states(git, forge, store, &[]) else { return Vec::new() };
    bases::mark(&mut rows, Some(forge), &shared_branches(git), &Default::default());
    rows
}

pub(super) fn open(i: &BranchInfo) -> Option<&PullRequest> {
    i.pr.as_ref().filter(|p| p.state == PrState::Open)
}

/// Down from `branch`, and up only through branches tracked here: a pull request somebody else opened on top is
/// theirs to link.
pub(super) fn line(
    rows: &[BranchInfo],
    store: &Store,
    branch: &str,
    is_open: &dyn Fn(&BranchInfo) -> bool,
) -> Vec<String> {
    line_while(rows, branch, is_open, &|b| store.is_tracked(b))
}

fn line_while(
    rows: &[BranchInfo],
    branch: &str,
    is_open: &dyn Fn(&BranchInfo) -> bool,
    goes_on: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut line = merge::whole_of(rows, branch, is_open);
    let pushed = line.iter().position(|b| b == branch).map_or(line.len(), |at| at + 1);
    let mine = line[pushed..].iter().take_while(|b| goes_on(b)).count();
    line.truncate(pushed + mine);
    line
}

/// Whether its pull request is in one of the host's `stacks`.
fn is_in(i: &BranchInfo, stacks: &[u64]) -> bool {
    open(i).and_then(|p| p.stack.as_ref()).is_some_and(|s| stacks.contains(&s.number))
}

/// Where a line goes on more than one way, the first is followed: one of a stack taken `apart`, not one beside it.
fn linked_first(mut rows: Vec<BranchInfo>, apart: &[u64]) -> Vec<BranchInfo> {
    rows.sort_by_key(|i| !is_in(i, apart));
    rows
}

/// What a push of `chain` links: a stack that it changes something of and that is not one there yet.
pub(super) fn planned(
    git: &Git,
    (rows, store): (&[BranchInfo], &Store),
    look: &Look,
    chain: &[(String, String)],
    intents: &[Intent],
) -> Vec<Link> {
    let Some(trunk) = git.trunk().ok().filter(|_| !rows.is_empty()) else { return Vec::new() };
    let does = |b: &str| chain.iter().zip(intents).find(|((of, _), _)| of == b);
    let opens = |b: &str| matches!(does(b), Some((_, Intent::Create)));
    let changes =
        |b: &str| look.sends(b) || matches!(does(b), Some((_, Intent::Create | Intent::Retarget(_))));
    // To point one at another branch takes its whole stack apart.
    let apart: Vec<u64> = intents
        .iter()
        .filter_map(|i| if let Intent::Retarget(pr) = i { pr.stack.as_ref() } else { None })
        .map(|s| s.number)
        .collect();
    let rows = &linked_first(rows.to_vec(), &apart);
    let mut links: Vec<Link> = Vec::new();
    for (top, _) in chain.iter().filter(|(b, _)| chain.iter().all(|(_, on)| on != b)) {
        let line = line(rows, store, top, &|i| open(i).is_some() || opens(&i.branch));
        if line.len() < 2
            || !line.iter().any(|b| does(b).is_some() && changes(b))
            || line.iter().any(|b| links.iter().any(|l| l.has(b)))
        {
            continue;
        }
        let base = merge::landing(rows, &line, trunk.clone());
        let read = |b: &str| {
            let pr = merge::row_of(rows, b).and_then(open).filter(|_| !opens(b));
            let into = match (does(b), pr) {
                (Some(((_, to), Intent::Create | Intent::Retarget(_))), _) => to,
                (_, pr) => &pr?.destination_branch,
            };
            let held = pr.and_then(|p| p.stack.as_ref()).filter(|s| !apart.contains(&s.number));
            Some(Stands { pr, into, held })
        };
        links.extend(one(&line, base, top, &read, &|s| s.position == s.size));
    }
    links
}

/// A branch of a line as the host has it once the run is done.
struct Stands<'a> {
    pr: Option<&'a PullRequest>,
    into: &'a str,
    /// The stack it is still in there.
    held: Option<&'a HostStack>,
}

/// `line` on `base` as one stack, where the host can make it one and it is not one yet. `is_top` of the highest
/// that is in a stack there.
fn one<'a>(
    line: &[String],
    base: String,
    with: &str,
    read: &dyn Fn(&str) -> Option<Stands<'a>>,
    is_top: &dyn Fn(&HostStack) -> bool,
) -> Option<Link> {
    let (mut members, mut held, mut under) = (Vec::new(), Vec::<Option<&HostStack>>::new(), base.as_str());
    for b in line {
        let now = read(b).filter(|s| s.into == under)?;
        held.push(now.held);
        let theirs = now.pr.filter(|p| !p.author_is_me).map(|p| p.author.clone());
        members.push(Member { branch: b.clone(), pr: now.pr.map(|p| p.id), theirs });
        under = b;
    }
    // A stack there takes more on top of all it has, and none of another.
    let number = |s: &Option<&HostStack>| s.map(|s| s.number);
    let in_one = held.iter().take_while(|s| s.is_some() && number(s) == number(&held[0])).count();
    let ends = held[..in_one].last().copied().flatten().is_none_or(|s| is_top(s) && s.base == base);
    let grows = in_one < line.len() && held[in_one..].iter().all(Option::is_none);
    (line.len() > 1 && ends && grows).then(|| Link { line: members, base, with: with.to_string() })
}

/// What a rename, a fold or a decline does to the pull requests, beside what it pushes.
pub(super) struct Does<'a> {
    /// The branch that goes, and the one what sits on it goes to.
    pub from: &'a str,
    pub to: &'a str,
    pub closes: Option<&'a PullRequest>,
    /// A rename: the pull request of `to` goes there, and is open already or else is the one that the run opens.
    pub replaced: Option<(&'a str, Option<&'a PullRequest>)>,
    /// A decline: the branch whose stack is meant, as `to` may be trunk. What the host had linked over it is linked
    /// again whoever opened it, since this is what takes it apart.
    pub through: Option<&'a str>,
}

/// What it links: the stack through `to` as `does` leaves it, if that is not one there. `store` is as it leaves that.
pub(super) fn after(
    git: &Git,
    forge: &dyn Forge,
    was: &Store,
    store: &Store,
    does: &Does<'_>,
) -> Option<Link> {
    let Does { from, to, closes, replaced, through } = does;
    let mut rows = rows(git, forge, was);
    let trunk = git.trunk().ok().filter(|_| !rows.is_empty())?;
    let stack = |p: &PullRequest| p.stack.as_ref().map(|s| s.number);
    // To point one at another branch takes its whole stack apart.
    let apart: Vec<u64> =
        rows.iter().filter_map(open).filter(|p| p.destination_branch == *from).filter_map(stack).collect();
    match replaced {
        None => rows.retain(|i| i.branch != *from),
        Some((_, opened)) => {
            rows.retain(|i| i.branch != *to);
            for i in rows.iter_mut().filter(|i| i.branch == *from) {
                i.branch = to.to_string();
                i.pr = opened.cloned();
            }
        }
    }
    for i in &mut rows {
        if i.parent.as_deref() == Some(*from) {
            i.parent = Some(to.to_string());
        }
        if let Some(p) = i.pr.as_mut().filter(|p| p.destination_branch == *from) {
            p.destination_branch = to.to_string();
        }
    }
    let rows = linked_first(rows, &apart);
    let opens = |b: &str| b == *to && matches!(replaced, Some((_, None)));
    let was_linked = |b: &str| through.is_some() && merge::row_of(&rows, b).is_some_and(|i| is_in(i, &apart));
    let goes_on = |b: &str| store.is_tracked(b) || was_linked(b);
    let is_open = |i: &BranchInfo| open(i).is_some() || opens(&i.branch);
    let line = line_while(&rows, through.unwrap_or(to), &is_open, &goes_on);
    let base = merge::landing(&rows, &line, trunk);
    let read = |b: &str| {
        let pr = merge::row_of(&rows, b).and_then(open);
        let into: &str = match replaced {
            Some((into, None)) if opens(b) => into,
            _ => &pr?.destination_branch,
        };
        let held = pr.and_then(|p| p.stack.as_ref()).filter(|s| !apart.contains(&s.number));
        Some(Stands { pr, into, held })
    };
    let closed = closes.and_then(|p| p.stack.as_ref());
    let goes = |s: &HostStack, at: u32| closed.is_some_and(|c| (c.number, c.position) == (s.number, at));
    one(&line, base, to, &read, &|s| (s.position + 1..=s.size).all(|at| goes(s, at)))
}

/// Tells the host of those of `links` that go with `chain`, once it has the pull requests that `done` opened. Not of
/// one with a pull request that this push sent elsewhere.
pub(super) fn tell(
    forge: &dyn Forge,
    links: &[Link],
    chain: &[(String, String)],
    done: &[Submitted],
) -> Vec<Submitted> {
    let opened = |m: &Member| done.iter().find(|s| s.branch() == Some(&m.branch))?.pr().map(|p| p.id);
    let mut told = Vec::new();
    for link in links.iter().filter(|l| chain.iter().any(|(b, _)| *b == l.with)) {
        let unders = [&link.base].into_iter().chain(link.line.iter().map(|m| &m.branch));
        if link.line.iter().zip(unders).any(|(m, on)| chain.iter().any(|(b, to)| *b == m.branch && to != on))
        {
            continue;
        }
        told.extend(tell_one(forge, link, &opened));
    }
    told
}

fn tell_one(forge: &dyn Forge, link: &Link, opened: &dyn Fn(&Member) -> Option<u64>) -> Option<Submitted> {
    let line = link.line.iter().map(|m| Some(Member { pr: Some(m.pr.or_else(|| opened(m))?), ..m.clone() }));
    let line = line.collect::<Option<Vec<_>>>()?;
    let ids: Vec<u64> = line.iter().filter_map(|m| m.pr).collect();
    let prs: Vec<String> = line.iter().map(Member::name).collect();
    let refused = match progress::run(link.title(), || forge.link_stack(&ids, &link.base)) {
        // It was one stack already.
        Ok(false) => return None,
        Ok(true) => None,
        Err(e) => Some(format!("{e:#}")),
    };
    Some(Submitted::Linked { prs, refused })
}

/// What a rename or a fold says of the stack that its plan named, `opened` being the pull request it opened.
pub(super) fn told(forge: &dyn Forge, link: Option<&Link>, opened: Option<u64>) -> Option<String> {
    Some(tell_one(forge, link?, &|_| opened)?.says())
}
