//! Whether a branch may go from here, or has the only copy of its work. A clean-up, a sync and a refresh all ask here
//! (`docs/stacking-model.md` 37).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use anyhow::Result;

use super::Store;
use super::decline::{NAMED, titled};
use crate::flow::Left;
use crate::forge::{Forge, PrState, PullRequest};
use crate::git::Git;
use crate::text::{and, plural, some};

/// Where the work of a branch is, beside that branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Work {
    /// On a branch that stays, here or on origin, or there is none.
    Elsewhere,
    /// On these alone, which sit on it. Taken off it, they would lose it with the next restack.
    Above(Vec<String>),
    /// On nothing else: these commits, newest first.
    Alone(Vec<String>),
}

pub(super) struct Branches<'a> {
    git: &'a Git,
    forge: &'a dyn Forge,
    store: &'a Store,
    /// Every branch here at its commit, but for those that go too.
    here: BTreeMap<String, String>,
    /// The same of origin, asked now. None where it did not answer.
    there: Option<HashMap<String, String>>,
    trunk: Vec<String>,
    /// Pull requests by their branch, for those that nobody handed over.
    asked: RefCell<BTreeMap<String, Option<PullRequest>>>,
    /// Commits found to be here. Origin may have thousands of branches.
    found: RefCell<HashSet<String>>,
    /// The commits of pull requests, for those that the host was asked for. None where it did not answer.
    brought: RefCell<BTreeMap<u64, Option<Vec<String>>>>,
}

impl<'a> Branches<'a> {
    /// `go`: those that this run takes away here. `gone_there`: those that it takes away on origin.
    pub fn of(
        git: &'a Git,
        (forge, prs): (&'a dyn Forge, &BTreeMap<String, PullRequest>),
        store: &'a Store,
        mut there: Option<HashMap<String, String>>,
        (go, gone_there): (&[String], &[String]),
    ) -> Result<Self> {
        let here = git.refs()?.heads.into_values().map(|t| (t.branch, t.sha));
        let trunk = git.trunk()?;
        let mut tips = vec![git.newest(&trunk)];
        tips.extend(git.rev_parse(&trunk).ok());
        if let Some(there) = &mut there {
            there.retain(|b, _| !gone_there.contains(b));
        }
        Ok(Self {
            git,
            forge,
            store,
            here: here.filter(|(b, _)| !go.contains(b)).collect(),
            there,
            trunk: tips,
            asked: RefCell::new(prs.iter().map(|(b, p)| (b.clone(), Some(p.clone()))).collect()),
            found: RefCell::default(),
            brought: RefCell::default(),
        })
    }

    /// `b` stays after all, and what it has with it.
    pub fn stays(&mut self, b: &str, tip: &str) {
        self.here.insert(b.to_string(), tip.to_string());
    }

    pub fn work_of(&self, b: &str, tip: &str) -> Result<Work> {
        let base = self.store.get(b).map(|t| t.base.clone()).filter(|base| self.git.is_ancestor(base, tip));
        if base.as_deref() == Some(tip) {
            return Ok(Work::Elsewhere);
        }
        let above = self.store.descendants(b);
        if self.lacked(tip, &self.heads(b, &above)?)?.is_empty() {
            return Ok(Work::Elsewhere);
        }
        self.fetch_where_it_went(b)?;
        let heads = self.heads(b, &above)?;
        let left = self.lacked(tip, &heads)?;
        if left.is_empty()
            || self.landed(b, tip, &heads, false)?
            || self.is_in_one(b, tip, base.as_deref())?
            || self.landed(b, tip, &heads, true)?
        {
            return Ok(Work::Elsewhere);
        }
        let has = |a: &&String| self.here.get(*a).is_some_and(|at| self.git.is_ancestor(tip, at));
        let on_it: Vec<String> = above.iter().filter(has).cloned().collect();
        Ok(if on_it.is_empty() {
            Work::Alone(self.its_own(b, base.as_deref(), left)?)
        } else {
            Work::Above(on_it)
        })
    }

    /// `left` without what it was cut from, where that is in trunk or in what it sits on by now.
    fn its_own(&self, b: &str, base: Option<&str>, left: Vec<String>) -> Result<Vec<String>> {
        let Some(base) = base else { return Ok(left) };
        let under = self.lacked(base, &self.trunk)?;
        let own: Vec<String> = left.iter().filter(|c| !under.contains(c)).cloned().collect();
        if own.is_empty() || own.len() == left.len() {
            return Ok(left);
        }
        let there = self.there.as_ref();
        let ancestors = self.store.ancestors(b);
        let tips = ancestors.iter().flat_map(|a| [self.here.get(a), there.and_then(|t| t.get(a))]).flatten();
        let mut tips = tips.chain(&self.trunk).filter(|at| self.git.has_commit(at));
        // Where git cannot say, all of them count.
        let has_it = |at: &String| {
            let whole = self.git.squash_tree(at, base).unwrap_or_else(|e| unread(b, &e));
            whole.is_some_and(|tree| self.git.tree_of(at).is_ok_and(|now| now == tree))
        };
        Ok(if tips.any(has_it) { own } else { left })
    }

    /// The commits that stay whatever becomes of `b`. What sits on it here is restacked, on origin too.
    fn heads(&self, b: &str, above: &[String]) -> Result<Vec<String>> {
        let moves = |of: &String| above.contains(of) && self.here.contains_key(of);
        let here = self.here.iter().filter(|(of, _)| *of != b);
        let there = self.there.iter().flatten();
        let stays = here.chain(there).filter(|(of, _)| !moves(of)).map(|(_, at)| at.clone());
        let all: BTreeSet<String> = stays.chain(self.trunk.iter().cloned()).collect();
        let mut found = self.found.borrow_mut();
        let new: Vec<&str> = all.iter().filter(|at| !found.contains(*at)).map(String::as_str).collect();
        found.extend(self.git.commits_here(&new)?);
        Ok(all.into_iter().filter(|at| found.contains(at)).collect())
    }

    fn lacked(&self, at: &str, heads: &[String]) -> Result<Vec<String>> {
        self.git.only_in(at, &heads.iter().map(String::as_str).collect::<Vec<_>>(), None)
    }

    fn pr(&self, b: &str) -> Result<Option<PullRequest>> {
        if let Some(known) = self.asked.borrow().get(b) {
            return Ok(known.clone());
        }
        let pr = self.forge.prs_for_branches(&[b])?.remove(b);
        self.asked.borrow_mut().insert(b.to_string(), pr.clone());
        Ok(pr)
    }

    /// Brings in what origin has of `b` and of the branches it merged into, one after the other. No ref is written.
    fn fetch_where_it_went(&self, b: &str) -> Result<()> {
        let mut seen = vec![b.to_string()];
        while let Some(at) = seen.last().cloned() {
            if self.is_unread(&at)
                && let Err(e) = self.git.fetch_commits("origin", &[&at])
            {
                tracing::warn!(target: "murdock::stack", "what origin has of {at} could not be read: {e:#}");
            }
            let to = self.pr(&at)?.filter(|p| p.state == PrState::Merged).map(|p| p.lands_on().to_string());
            match to.filter(|to| !seen.contains(to)) {
                Some(to) => seen.push(to),
                None => break,
            }
        }
        Ok(())
    }

    /// Origin has it at a commit that is not here.
    fn is_unread(&self, b: &str) -> bool {
        self.there.as_ref().and_then(|there| there.get(b)).is_some_and(|at| !self.git.has_commit(at))
    }

    /// Whether a merge on the host that took `tip` along, by itself or with what it went into, is on one of `heads`.
    /// One that is not here is followed by its id. `asks`: the host too, for what merged with commits that are not here.
    fn landed(&self, b: &str, tip: &str, heads: &[String], asks: bool) -> Result<bool> {
        self.pr(b)?;
        let (mut at, mut seen) = (vec![tip.to_string()], BTreeSet::new());
        while let Some(commit) = at.pop() {
            let merged: Vec<PullRequest> = self.asked.borrow().values().flatten().cloned().collect();
            for p in merged.into_iter().filter(|p| p.state == PrState::Merged) {
                let had =
                    p.source_commit.as_deref().is_some_and(|head| super::had_all(self.git, head, &commit));
                if seen.contains(&p.id) || !(had || (asks && self.brought(b, &p, &commit))) {
                    continue;
                }
                seen.insert(p.id);
                for made in p.merge_commit.iter().chain(&p.joined_by).filter(|made| !made.is_empty()) {
                    if !self.git.has_commit(made) {
                        at.push(made.clone());
                        continue;
                    }
                    let made = self.git.rev_parse(made)?;
                    if self.lacked(&made, heads)?.is_empty() {
                        return Ok(true);
                    }
                    at.push(made);
                }
                self.pr(p.lands_on())?;
            }
        }
        Ok(false)
    }

    /// Whether `commit` went in with `pr`, which merged with a last commit that is not here. Somebody may have pushed it
    /// away before that, so what origin once had shows nothing.
    fn brought(&self, b: &str, pr: &PullRequest, commit: &str) -> bool {
        let ended = ended_on(self.git, pr).filter(|at| super::had_all(self.git, at, commit));
        // Nothing here may tell any more what origin had, as after a fetch that took its branch away.
        if ended.is_none() && !(pr.source_branch == b && merged_past(self.git, pr)) {
            return false;
        }
        let mut brought = self.brought.borrow_mut();
        let all = brought.entry(pr.id).or_insert_with(|| commits_of(self.forge, pr.id));
        all.as_ref().is_some_and(|all| holds(all, commit) || ended.is_some_and(|at| holds(all, &at)))
    }

    /// Whether what `b` has of its own is in trunk, in what it sat on or in where it went, whatever commit brought it.
    fn is_in_one(&self, b: &str, tip: &str, base: Option<&str>) -> Result<bool> {
        // What it sat on may go as well, into what that sits on.
        let mut places = self.store.ancestors(b);
        let (mut made, mut seen) = (Vec::new(), BTreeSet::new());
        let mut at = self.pr(b)?;
        while let Some(p) = at.take().filter(|p| p.state == PrState::Merged && seen.insert(p.id)) {
            let to = p.lands_on().to_string();
            made.extend(p.merge_commit.filter(|_| p.source_branch != b));
            if !places.contains(&to) {
                places.push(to.clone());
            } else if p.source_branch != b {
                break;
            }
            at = self.pr(&to)?;
        }
        let there = |b: &String| self.there.as_ref().and_then(|there| there.get(b)).cloned();
        let tips = places.iter().flat_map(|b| [self.here.get(b).cloned(), there(b)]).flatten();
        let mut tips: BTreeSet<String> = tips.chain(self.trunk.iter().cloned()).collect();
        let staying = self.heads(b, &self.store.descendants(b))?;
        for at in made.into_iter().filter(|at| self.git.has_commit(at)) {
            let at = self.git.rev_parse(&at)?;
            if self.lacked(&at, &staying)?.is_empty() {
                tips.insert(at);
            }
        }
        for at in tips.iter().filter(|at| self.git.has_commit(at)) {
            // One git cannot compare it with, as in a clone that lacks what they share, does not show it.
            let whole = self.git.squash_tree(at, tip).unwrap_or_else(|e| unread(b, &e));
            if whole.is_some_and(|tree| self.git.tree_of(at).is_ok_and(|now| now == tree)) {
                return Ok(true);
            }
            if let Some(base) = base
                && self.git.range_landed(tip, at, base).unwrap_or_else(|e| unread(b, &e))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether it merged, or what it went into did, with commits that are not here, so that nobody can tell what went.
    fn is_unsure(&self, pr: &PullRequest) -> Result<bool> {
        let (mut at, mut made, mut seen) = (Some(pr.clone()), None::<String>, BTreeSet::new());
        while let Some(p) = at.filter(|p| p.state == PrState::Merged && seen.insert(p.id)) {
            let head = p.source_commit.as_deref().filter(|head| !head.is_empty());
            let known = |head: &str| {
                let follows = made.as_deref().is_some_and(|made| crate::git::same_commit(made, head));
                follows || self.git.has_commit(head)
            };
            if !head.is_none_or(known) {
                return Ok(true);
            }
            made = p.merge_commit.clone();
            at = self.pr(p.lands_on())?;
        }
        Ok(false)
    }

    /// The host was asked, and does not list what its branch has here.
    fn lists_without(&self, pr: &PullRequest) -> bool {
        let brought = self.brought.borrow();
        let all = brought.get(&pr.id).and_then(Option::as_ref);
        let ended = ended_on(self.git, pr).or_else(|| self.git.rev_parse(&pr.source_branch).ok());
        all.zip(ended).is_some_and(|(all, ended)| !holds(all, &ended))
    }

    /// Why `b` is kept and what clears it, where it merged into a branch that has it no more, or its commits are
    /// nowhere else.
    pub fn kept(&self, b: &str, work: &Work) -> Result<Left> {
        let left = |says: String, long: String| Left { at_length: Some(long), ..Left::of(b, says) };
        let silent = |of: &str| {
            let why = format!("{b} is kept: origin did not answer, so nobody can tell that {of}");
            Left::of(b, format!("{why}. Try again once it does"))
        };
        if let Some(pr) = self.pr(b)?.filter(|p| p.state == PrState::Merged) {
            let to = pr.lands_on();
            let Some(there) = self.there.as_ref().filter(|_| !self.is_unread(to)) else {
                return Ok(silent(&format!("{to} has its work")));
            };
            if self.is_unsure(&pr)? {
                let then = match work {
                    Work::Above(on_it) => format!("Delete {b} and {} its work", keeps(on_it)),
                    _ => format!("Delete {b} if you do not need it"),
                };
                // The host's list says that it is not in there. Without that nobody can tell.
                let (why, so) = match self.lists_without(&pr) {
                    true => (format!("#{} merged without what {b} has here", pr.id), String::new()),
                    false => (
                        format!("#{} merged with commits that are not here", pr.id),
                        format!(", so nobody can tell that {to} has its work"),
                    ),
                };
                return Ok(left(
                    format!("{why}, so {b} stays. {then}"),
                    format!("{b} is kept: {why}{so}. {then}"),
                ));
            }
            let landed = self.pr(to)?.is_some_and(|p| p.state == PrState::Merged);
            let (then, short) = match there.contains_key(to) {
                // The merge deleted that, and nobody else.
                _ if landed => (
                    format!("it merged into {to}, and {to} merged without that"),
                    format!("{to} merged without {b}"),
                ),
                true => (
                    format!("it merged into {to}, and somebody took that off {to} on origin"),
                    format!("Somebody took {b} off {to} on origin"),
                ),
                false => (
                    format!("it merged into {to}, which somebody deleted on origin"),
                    format!("Somebody deleted {to} on origin, which had {b}"),
                ),
            };
            let (only, next, brief) = match work {
                Work::Above(on_it) => (
                    has_it(on_it),
                    match on_it.as_slice() {
                        [one] => format!("Delete {b} and {one} keeps it"),
                        _ => format!("Delete {b} and they keep it"),
                    },
                    format!("It stays here: delete it and {} its work", keeps(on_it)),
                ),
                _ => (
                    "its work is nowhere else".to_string(),
                    format!("Delete {b} if nobody needs that"),
                    "It stays here: delete it if nobody needs its work".to_string(),
                ),
            };
            return Ok(left(format!("{short}. {brief}"), format!("{b} is kept: {then}, so {only}. {next}")));
        }
        if self.there.is_none() {
            return Ok(silent("its work is elsewhere"));
        }
        Ok(match work {
            Work::Alone(commits) => {
                let all = titled(self.git, commits);
                let n = all.len();
                let (s, are, them) =
                    (plural(n), if n == 1 { "is" } else { "are" }, if n == 1 { "it" } else { "them" });
                let why = format!("{b} is kept: {n} commit{s} on it {are} nowhere else");
                let then = format!("Push {b}, or delete it if nobody needs {them}");
                left(format!("{why}. {then}"), format!("{why}: {}. {then}", some(&all, NAMED)))
            }
            Work::Above(on_it) => {
                let why = format!("{b} is kept: {}", has_it(on_it));
                Left::of(b, format!("{why}. Delete {b} and {} it", keeps(on_it)))
            }
            Work::Elsewhere => Left::of(b, format!("{b} is kept")),
        })
    }
}

fn commits_of(forge: &dyn Forge, id: u64) -> Option<Vec<String>> {
    let all = forge.commits_of(id).inspect_err(|e| {
        tracing::warn!(target: "murdock::stack", "the commits of #{id} could not be read: {e:#}");
    });
    all.ok()
}

fn holds(all: &[String], commit: &str) -> bool {
    all.iter().any(|c| crate::git::same_commit(c, commit))
}

/// Whether `at`, which `pr` ended on as far as that is here (`ended_on`), went in with it: its changes since `base` are
/// on `trunk`, or the host lists it. Where that does not answer, no.
pub(super) fn went_in(
    git: &Git,
    forge: &dyn Forge,
    pr: &PullRequest,
    (base, at, trunk): (&str, &str, &str),
) -> bool {
    git.range_landed(at, trunk, base).unwrap_or_else(|e| unread(&pr.source_branch, &e))
        || commits_of(forge, pr.id).is_some_and(|all| holds(&all, at))
}

fn unread<T: Default>(b: &str, e: &anyhow::Error) -> T {
    tracing::warn!(target: "murdock::stack", "whether the work of {b} is elsewhere could not be read: {e:#}");
    T::default()
}

/// The commit of its branch that `pr` ended on, as far as that is here. Where a teammate pushed to it last, the newest
/// of ours that origin had.
pub(super) fn ended_on(git: &Git, pr: &PullRequest) -> Option<String> {
    let head = pr.source_commit.as_deref().filter(|head| !head.is_empty())?;
    if git.has_commit(head) {
        return git.commit_id(head).ok();
    }
    if !merged_past(git, pr) {
        return None;
    }
    let (b, tip) = (&pr.source_branch, git.rev_parse(&pr.source_branch).ok()?);
    let store = Store::load(git).ok()?;
    let sent = store.get(b).into_iter().flat_map(|t| {
        let last = t.upstream.iter().filter(|up| up.branch == *b).map(|up| up.head.clone());
        last.chain(t.pushed.iter().map(|p| p.commit.clone())).collect::<Vec<_>>()
    });
    // Origin may have been pushed back since, and git still knows where it was.
    let sent = sent.chain(git.remote_tip("origin", b)).chain(git.stood_there(b).into_iter().map(|s| s.at));
    let sent: Vec<String> = sent.filter(|at| git.has_commit(at)).collect();
    if sent.iter().any(|at| super::had_all(git, at, &tip)) {
        return Some(tip);
    }
    let on_it = sent.into_iter().filter(|at| git.is_ancestor(at, &tip));
    on_it.reduce(|a, b| if git.is_ancestor(&a, &b) { b } else { a })
}

/// Whether `pr` merged with a last commit that is not here, and its branch here is that one and no later one of the
/// same name.
pub(super) fn merged_past(git: &Git, pr: &PullRequest) -> bool {
    let is_new = |b: &str| pr.merge_commit.as_deref().is_some_and(|made| git.is_ancestor(made, b));
    pr.state == PrState::Merged
        && !pr.from_fork
        && pr.source_commit.as_deref().is_some_and(|head| !head.is_empty() && !git.has_commit(head))
        && git.branch_exists(&pr.source_branch)
        && !is_new(&pr.source_branch)
}

fn keeps(on_it: &[String]) -> String {
    let names: Vec<&str> = on_it.iter().map(String::as_str).collect();
    format!("{} keep{}", and(&names), if on_it.len() == 1 { "s" } else { "" })
}

fn has_it(on_it: &[String]) -> String {
    let names: Vec<&str> = on_it.iter().map(String::as_str).collect();
    format!("only {} still {} its work", and(&names), if on_it.len() == 1 { "has" } else { "have" })
}

/// What a clean-up of some branches does with them.
#[derive(Debug, Default)]
pub(super) struct Cleans {
    /// Those that stay, each with why.
    pub kept: BTreeMap<String, Left>,
    /// Those whose work goes on in what sits on them, with the ones that then have it. Beside them those in between,
    /// with none.
    pub along: BTreeMap<String, Vec<String>>,
}

fn on_origin(git: &Git) -> Result<Option<HashMap<String, String>>> {
    if !git.has_origin()? {
        return Ok(Some(HashMap::new()));
    }
    let there = git.all_remote_heads("origin").inspect_err(|e| {
        tracing::warn!(target: "murdock::stack", "origin's branches could not be read: {e:#}");
    });
    Ok(there.ok())
}

/// Whether `b` merged and what sits on it alone still has its work, which then goes on in that as `b` is deleted.
pub(super) fn goes_along(git: &Git, forge: &dyn Forge, b: &str) -> Result<bool> {
    let store = Store::load(git)?;
    if store.children(b).is_empty() || !git.branch_exists(b) {
        return Ok(false);
    }
    let prs: BTreeMap<_, _> = forge.prs_for_branches(&[b])?.into_iter().collect();
    if prs.get(b).is_none_or(|p| p.state != PrState::Merged) {
        return Ok(false);
    }
    let all = Branches::of(git, (forge, &prs), &store, on_origin(git)?, (&[], &[]))?;
    Ok(all.there.is_some() && matches!(all.work_of(b, &git.rev_parse(b)?)?, Work::Above(_)))
}

pub(super) fn cleans(git: &Git, forge: &dyn Forge, branches: &[String]) -> Result<Cleans> {
    let names: Vec<&str> = branches.iter().map(String::as_str).collect();
    let prs = forge.prs_for_branches(&names)?;
    let store = Store::load(git)?;
    let mut all =
        Branches::of(git, (forge, &prs.into_iter().collect()), &store, on_origin(git)?, (branches, &[]))?;
    // The highest first: one that is kept has the commits of those under it.
    let here = branches.iter().filter(|b| git.branch_exists(b));
    let mut order = here.map(|b| Ok((git.count_reachable(b)?, b))).collect::<Result<Vec<_>>>()?;
    order.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    let mut out = Cleans::default();
    for (_, b) in order {
        let tip = git.rev_parse(b)?;
        match all.work_of(b, &tip)? {
            Work::Elsewhere => {}
            // Where origin does not answer nobody can tell, and it stays, as with a sync.
            Work::Above(mut on_it) if all.there.is_some() => {
                let all = on_it.clone();
                on_it.retain(|c| !store.ancestors(c).iter().any(|a| all.contains(a)));
                out.along.insert(b.clone(), on_it);
            }
            work => {
                out.kept.insert(b.clone(), all.kept(b, &work)?);
                all.stays(b, &tip);
            }
        }
    }
    let under: Vec<String> = out.along.keys().cloned().collect();
    for b in under.iter().flat_map(|b| store.descendants(b)) {
        if branches.contains(&b) && !out.kept.contains_key(&b) {
            out.along.entry(b).or_default();
        }
    }
    Ok(out)
}
