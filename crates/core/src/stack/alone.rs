//! Whether a branch may go from here, or has the only copy of its work. A clean-up, a sync and a refresh all ask here
//! (`docs/stacking-model.md` 37).

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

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
    /// Those here that the next restack moves, by what each was cut from.
    due: OnceCell<BTreeMap<String, String>>,
    /// Pull requests by their branch, for those that nobody handed over.
    asked: RefCell<BTreeMap<String, Option<PullRequest>>>,
    /// Commits found to be here. Origin may have thousands of branches.
    found: RefCell<HashSet<String>>,
    /// Commits that trunk has, as they were asked for, of those looked up in one go.
    in_trunk: HashSet<String>,
    brought: Brought,
}

/// The commits of pull requests, for those that the host was asked for. None where it did not answer.
pub(super) type Brought = Rc<RefCell<BTreeMap<u64, Option<Vec<String>>>>>;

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
            due: OnceCell::new(),
            asked: RefCell::new(prs.iter().map(|(b, p)| (b.clone(), Some(p.clone()))).collect()),
            found: RefCell::default(),
            in_trunk: HashSet::new(),
            brought: Brought::default(),
        })
    }

    /// With what the host `brought` in this run already, which is not asked for again.
    pub fn knowing(self, brought: &Brought) -> Self {
        Self { brought: brought.clone(), ..self }
    }

    /// `b` stays after all, and what it has with it.
    pub fn stays(&mut self, b: &str, tip: &str) {
        self.here.insert(b.to_string(), tip.to_string());
    }

    /// Looks up in one go which of `tips`, and of the commits that merges made, trunk has. A branch at a time takes a
    /// minute for two hundred.
    fn look_in_trunk(&mut self, tips: &[String]) -> Result<()> {
        let mut ids: BTreeSet<String> = tips.iter().cloned().collect();
        for p in self.asked.borrow().values().flatten().filter(|p| p.state == PrState::Merged) {
            ids.extend(p.merge_commit.iter().chain(&p.joined_by).filter(|at| !at.is_empty()).cloned());
        }
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let whole = self.git.whole_ids(&ids)?;
        let here: Vec<&str> = whole.iter().flatten().map(String::as_str).collect();
        let out: HashSet<String> = self.git.out_of(&here, &self.trunk)?.into_iter().collect();
        let on = ids.iter().zip(&whole).filter(|(_, at)| at.as_ref().is_some_and(|at| !out.contains(at)));
        self.in_trunk = on.map(|(id, _)| id.to_string()).collect();
        Ok(())
    }

    /// Whether trunk has the merge of its own pull request, which took all of `tip`. What `landed` finds too, a
    /// branch at a time.
    fn is_plainly_in(&self, b: &str, tip: &str) -> bool {
        let asked = self.asked.borrow();
        let Some(p) = asked.get(b).and_then(Option::as_ref).filter(|p| p.state == PrState::Merged) else {
            return false;
        };
        let whole = p.source_commit.as_deref().is_some_and(|head| crate::git::same_commit(head, tip));
        whole && p.merge_commit.iter().chain(&p.joined_by).any(|at| self.in_trunk.contains(at))
    }

    pub fn work_of(&self, b: &str, tip: &str) -> Result<Work> {
        if self.in_trunk.contains(tip) || self.is_plainly_in(b, tip) {
            return Ok(Work::Elsewhere);
        }
        let base = self.store.get(b).map(|t| t.base.clone()).filter(|base| self.git.is_ancestor(base, tip));
        if base.as_deref() == Some(tip) {
            return Ok(Work::Elsewhere);
        }
        let above = self.store.descendants(b);
        if self.lacked(tip, &self.heads(b, tip, &above)?)?.is_empty() {
            return Ok(Work::Elsewhere);
        }
        self.fetch_where_it_went(b)?;
        let heads = self.heads(b, tip, &above)?;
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

    /// The commits of `b` at `tip` that nothing else has, where [`Self::work_of`] found that.
    fn left_of(&self, b: &str, tip: &str) -> Result<Vec<String>> {
        let base = self.store.get(b).map(|t| t.base.clone()).filter(|base| self.git.is_ancestor(base, tip));
        let left = self.lacked(tip, &self.heads(b, tip, &self.store.descendants(b))?)?;
        self.its_own(b, base.as_deref(), left)
    }

    /// Whether one of `merged` may have had `commit`: git is asked once for all of them, and then for each.
    fn may_have_had(&self, merged: &[PullRequest], commit: &str) -> Result<bool> {
        let heads: Vec<&str> = merged.iter().filter_map(|p| p.source_commit.as_deref()).collect();
        let here: Vec<String> = self.git.whole_ids(&heads)?.into_iter().flatten().collect();
        // Where one is not here, what it had may be found on the host.
        let unknown = here.len() < merged.len() || !self.git.has_commit(commit);
        Ok(unknown || self.lacked(commit, &here)?.is_empty())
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

    /// What sits on another commit than its parent has by now, and all on that.
    fn due(&self) -> Result<&BTreeMap<String, String>> {
        if let Some(due) = self.due.get() {
            return Ok(due);
        }
        let mut of = super::stranded(self.git, self.store)?;
        let on_them: Vec<String> = of.iter().flat_map(|b| self.store.descendants(b)).collect();
        of.extend(on_them);
        let cut = |b: String| self.store.get(&b).map(|t| (b, t.base.clone()));
        Ok(self.due.get_or_init(|| of.into_iter().filter_map(cut).collect()))
    }

    /// The commits that stay whatever becomes of `b`, which is at `tip`. What sits on it here is restacked, on origin
    /// too, and so is one that only has it from a parent that has it no more.
    fn heads(&self, b: &str, tip: &str, above: &[String]) -> Result<Vec<String>> {
        let due = self.due()?;
        let from_under = |of: &String| due.get(of).is_some_and(|cut| self.git.is_ancestor(tip, cut));
        let moves = |of: &String| self.here.contains_key(of) && (above.contains(of) || from_under(of));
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
            let merged = self.asked.borrow().values().flatten().cloned().collect::<Vec<_>>();
            let merged: Vec<_> = merged.into_iter().filter(|p| p.state == PrState::Merged).collect();
            let new = |p: &&PullRequest| !seen.contains(&p.id);
            // Its own first, which most often is the one.
            let (own, others): (Vec<_>, Vec<_>) =
                merged.iter().filter(new).partition(|p| p.source_branch == b);
            let mut may = None;
            for p in own.into_iter().chain(others) {
                if p.source_branch != b {
                    let any = match may {
                        Some(any) => any,
                        None => *may.insert(self.may_have_had(&merged, &commit)?),
                    };
                    if !any {
                        break;
                    }
                }
                let had =
                    p.source_commit.as_deref().is_some_and(|head| super::had_all(self.git, head, &commit));
                if !(had || (asks && self.brought(b, p, &commit))) {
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
        // Where `b` itself stays with commits since, what sits on it is restacked onto those, and keeps nothing of this.
        let above = self.store.descendants(b);
        let stays = self.here.get(b).is_some_and(|at| at != tip);
        places.retain(|to| !(stays && above.contains(to) && self.here.contains_key(to)));
        let there = |b: &String| self.there.as_ref().and_then(|there| there.get(b)).cloned();
        let tips = places.iter().flat_map(|b| [self.here.get(b).cloned(), there(b)]).flatten();
        let mut tips: BTreeSet<String> = tips.chain(self.trunk.iter().cloned()).collect();
        let staying = self.heads(b, tip, &above)?;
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

    /// The branch that has the work of `b`, which is elsewhere. None where no single one can be shown to.
    fn place(&self, b: &str, tip: &str) -> Result<Option<String>> {
        let trunk = self.git.trunk()?;
        if self.in_trunk.contains(tip) || self.is_plainly_in(b, tip) {
            return Ok(Some(trunk));
        }
        let on = |at: &str, tips: &[String]| {
            self.git.has_commit(at) && tips.iter().any(|t| self.git.is_ancestor(at, t))
        };
        let mut pr = self.pr(b)?.filter(|p| p.state == PrState::Merged);
        // A commit it got since the merge is not in that.
        let whole = |p: &PullRequest| {
            let head = p.source_commit.as_deref().filter(|head| !head.is_empty());
            head.is_none_or(|head| !self.git.has_commit(head) || super::had_all(self.git, head, tip))
        };
        pr = pr.filter(whole);
        let mut seen = BTreeSet::new();
        while let Some(p) = pr.take().filter(|p| p.state == PrState::Merged && seen.insert(p.id)) {
            let made = |tips: &[String]| {
                let mut made = p.merge_commit.iter().chain(&p.joined_by).filter(|at| !at.is_empty());
                made.any(|at| on(at, tips))
            };
            if made(&self.trunk) {
                return Ok(Some(trunk));
            }
            let to = p.lands_on();
            if let Some(name) = self.named(to, |at| made(&[at.to_string()])) {
                return Ok(Some(name));
            }
            pr = if to == trunk { None } else { self.pr(to)? };
        }
        if on(tip, &self.trunk) {
            return Ok(Some(trunk));
        }
        let base = self.store.get(b).map(|t| t.base.clone()).filter(|base| self.git.is_ancestor(base, tip));
        for at in &self.trunk {
            let whole = self.git.squash_tree(at, tip).unwrap_or_else(|e| unread(b, &e));
            let same = whole.is_some_and(|tree| self.git.tree_of(at).is_ok_and(|now| now == tree));
            let landed =
                |base: &String| self.git.range_landed(tip, at, base).unwrap_or_else(|e| unread(b, &e));
            if same || base.as_ref().is_some_and(landed) {
                return Ok(Some(trunk));
            }
        }
        let has = self.git.refs_with(tip)?;
        let mut has = has.iter().map(|of| of.strip_prefix("origin/").unwrap_or(of));
        Ok(has.find_map(|of| self.named(of, |at| on(tip, &[at.to_string()]))))
    }

    /// `b` as it is called here, or else on origin, where that one stays and `has` it.
    fn named(&self, b: &str, has: impl Fn(&str) -> bool) -> Option<String> {
        if self.here.get(b).is_some_and(|at| has(at)) {
            return Some(b.to_string());
        }
        let there = self.there.as_ref()?.get(b)?;
        has(there).then(|| format!("origin/{b}"))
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
        // What sits on it does not keep a commit that it got since.
        let whole = match work {
            Work::Above(_) => Some(self.work_of(b, &self.git.rev_parse(b)?)?),
            _ => None,
        };
        let work = whole.as_ref().filter(|w| matches!(w, Work::Alone(_))).unwrap_or(work);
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
    /// Of those that go, the branch that has the work, where one can be named and somebody asked for it.
    pub places: BTreeMap<String, String>,
    /// Origin did not answer.
    pub unheard: bool,
    /// The commit each was looked at.
    pub at: BTreeMap<String, String>,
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

/// The last copy of what merged and went from here, as a branch has it.
#[derive(Debug, Clone, Default)]
pub(super) struct Last {
    pub commits: Vec<String>,
    /// A branch at each of these keeps all of them.
    pub at: Vec<String>,
    /// Origin did not answer, so others may have them.
    pub unsure: bool,
}

/// What a restack of some branches does to what went from here before.
#[derive(Default)]
pub(super) struct Under {
    /// The branches that have the last copy of it.
    pub last: BTreeMap<String, Last>,
    /// What is elsewhere still, by its last commit, with every branch here that has it from below.
    pub fine: BTreeMap<String, Vec<String>>,
}

/// What a restack of `order` takes off what went from here. One whose merge is in trunk still is looked at no further:
/// that is every squash and every rebase by a host. `just`: what this run let go of, and so has looked at.
pub(super) fn last_of(
    (git, trunk): (&Git, &str),
    forge: &dyn Forge,
    store: &Store,
    order: &[String],
    just: &BTreeSet<String>,
) -> Result<Under> {
    let mut out = Under::default();
    if store.let_go.is_empty() || order.is_empty() {
        return Ok(out);
    }
    let (trunk, mut there) = (git.newest(trunk), None);
    for (tip, gone) in &store.let_go {
        let is_in = |at: &String, of: &str| git.is_ancestor(at, of);
        // Its commits are not here any more where git cannot say.
        let mut on: Vec<String> = git.heads_with(&[tip]).unwrap_or_default();
        on.retain(|b| store.is_tracked(b));
        if !on.iter().any(|b| order.contains(b)) {
            continue;
        }
        let landed = || gone.made.iter().any(|made| is_in(made, &trunk)) || is_in(tip, &trunk);
        // It got commits since, and its own start after this.
        let went_on = store.get(&gone.branch).filter(|t| is_in(tip, &t.base));
        let made_again = || went_on.is_none() && git.branch_exists(&gone.branch) && is_in(tip, &gone.branch);
        if just.contains(tip) || landed() || made_again() {
            out.fine.insert(tip.clone(), on);
            continue;
        }
        // One whose own it is, or whose parent has it, is taken off nothing.
        let drops = |b: &&String| {
            let Some(t) = store.get(b).filter(|t| is_in(tip, &t.base)) else { return false };
            !(git.branch_exists(&t.parent) && is_in(tip, &git.newest(&t.parent)))
        };
        let drop: Vec<String> = order.iter().filter(|b| on.contains(b)).filter(drops).cloned().collect();
        if drop.is_empty() {
            continue;
        }
        let there: &Option<_> = match &mut there {
            Some(there) => there,
            none => none.insert(on_origin(git)?),
        };
        let mut as_it_was = store.clone();
        let parent = went_on.map_or_else(|| git.trunk(), |t| Ok(t.parent.clone()))?;
        let of = super::Tracked { parent, base: gone.base.clone(), ..Default::default() };
        as_it_was.branches.insert(gone.branch.clone(), of);
        let all = Branches::of(git, (forge, &BTreeMap::new()), &as_it_was, there.clone(), (&[], &[]))?;
        let commits = match all.work_of(&gone.branch, tip)? {
            Work::Alone(commits) => commits,
            // What sits on it goes where it goes.
            Work::Above(_) if went_on.is_some() => all.left_of(&gone.branch, tip)?,
            _ => {
                out.fine.insert(tip.clone(), on);
                continue;
            }
        };
        for b in drop {
            let last = out.last.entry(b).or_default();
            last.unsure |= there.is_none();
            last.commits
                .extend(commits.iter().filter(|c| !last.commits.contains(c)).cloned().collect::<Vec<_>>());
            if !last.at.iter().any(|at| is_in(tip, at)) {
                last.at.retain(|at| !is_in(at, tip));
                last.at.push(tip.clone());
            }
        }
    }
    Ok(out)
}

/// What a restack of `order` lets go of for good, a line for each branch that had it.
pub(super) fn drops(git: &Git, forge: &dyn Forge, store: &Store, order: &[String]) -> Result<Vec<String>> {
    let under = last_of((git, &git.trunk()?), forge, store, order, &Default::default())?;
    Ok(under.last.iter().map(|(b, last)| super::said::lets_the_last_go(git, b, last)).collect())
}

/// The same as `branch` alone goes `to` another commit.
pub(super) fn drops_to(
    git: &Git,
    forge: &dyn Forge,
    store: &Store,
    branch: &str,
    to: &str,
) -> Result<Vec<String>> {
    let mut on_it = store.clone();
    on_it.let_go.retain(|tip, _| !git.is_ancestor(tip, to));
    drops(git, forge, &on_it, &[branch.to_string()])
}

/// What a merge finds of those that merged before it.
#[derive(Default)]
pub(super) struct Before {
    /// Those whose work is nowhere else, each with why it stays.
    pub only: BTreeMap<String, Left>,
    /// The branches of origin, where it had to be asked.
    pub there: Option<HashMap<String, String>>,
}

/// What a sync would find of `merged` (`only_copies`), by where origin was last heard to have its branches. `lands`: what
/// is about to merge, which takes along what it has.
pub(super) fn before_merge(
    git: &Git,
    forge: &dyn Forge,
    store: &Store,
    merged: &BTreeMap<String, PullRequest>,
    lands: &[&str],
) -> Result<Before> {
    let mut go: Vec<String> = store.topological().into_iter().rev().collect();
    go.retain(|b| merged.contains_key(b) && git.branch_exists(b));
    if go.is_empty() {
        return Ok(Before::default());
    }
    let mut tips = BTreeMap::new();
    for b in &go {
        tips.insert(b, git.rev_parse(b)?);
    }
    let find = |there: Option<HashMap<String, String>>, gone_there: &[String]| -> Result<_> {
        let mut all = Branches::of(git, (forge, merged), store, there, (&go, gone_there))?;
        all.look_in_trunk(&tips.values().cloned().collect::<Vec<_>>())?;
        let mut only = BTreeMap::new();
        for b in &go {
            let (pr, tip) = (&merged[b], &tips[b]);
            if all.is_plainly_in(b, tip) {
                continue;
            }
            // Commits since are kept, and said, as it is deleted.
            let ended =
                ended_on(git, pr).filter(|at| git.is_ancestor(at, tip)).unwrap_or_else(|| tip.clone());
            let work = all.work_of(b, &ended)?;
            let along = |on_it: &[String]| on_it.iter().any(|b| lands.contains(&b.as_str()));
            if work == Work::Elsewhere || matches!(&work, Work::Above(on_it) if along(on_it)) {
                continue;
            }
            all.stays(b, tip);
            only.insert(b.clone(), all.kept(b, &work)?);
        }
        Ok(only)
    };
    let heard = git.refs()?.origin;
    // A host deletes what merged, and nothing here may have heard of that.
    let only = find(Some(heard.clone()), &go)?;
    if only.is_empty() || !go.iter().any(|b| heard.contains_key(b)) {
        return Ok(Before { only, there: None });
    }
    let there = on_origin(git)?;
    Ok(Before { only: find(there.clone(), &[])?, there })
}

pub(super) fn cleans(git: &Git, forge: &dyn Forge, branches: &[String]) -> Result<Cleans> {
    cleans_of(git, forge, branches, false)
}

/// The same with where the work of each is.
pub(super) fn placed(git: &Git, forge: &dyn Forge, branches: &[String]) -> Result<Cleans> {
    cleans_of(git, forge, branches, true)
}

fn cleans_of(git: &Git, forge: &dyn Forge, branches: &[String], places: bool) -> Result<Cleans> {
    let names: Vec<&str> = branches.iter().map(String::as_str).collect();
    let prs = forge.prs_for_branches(&names)?;
    let store = Store::load(git)?;
    let mut all =
        Branches::of(git, (forge, &prs.into_iter().collect()), &store, on_origin(git)?, (branches, &[]))?;
    let mut tips = git.refs()?.heads;
    let tips: BTreeMap<&String, String> =
        branches.iter().filter_map(|b| Some((b, tips.remove(b)?.sha))).collect();
    all.look_in_trunk(&tips.values().cloned().collect::<Vec<_>>())?;
    // The highest first: one that is kept has the commits of those under it. Two that are as high share their tip, or
    // are both in trunk.
    let ahead = git.ahead_of_all(&git.newest(&git.trunk()?))?;
    let mut order: Vec<(usize, &String)> = Vec::new();
    for b in tips.keys() {
        let n = ahead.get(*b).copied().map_or_else(|| git.count_reachable(b), Ok)?;
        order.push((n, b));
    }
    order.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    let mut out = Cleans { unheard: all.there.is_none(), ..Cleans::default() };
    let mut goes = Vec::new();
    for (_, b) in order {
        let tip = tips[b].clone();
        out.at.insert(b.clone(), tip.clone());
        match all.work_of(b, &tip)? {
            Work::Elsewhere => goes.push((b, tip)),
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
    for (b, tip) in goes.into_iter().filter(|_| places) {
        out.places.extend(all.place(b, &tip)?.map(|at| (b.clone(), at)));
    }
    let under: Vec<String> = out.along.keys().cloned().collect();
    for b in under.iter().flat_map(|b| store.descendants(b)) {
        if branches.contains(&b) && !out.kept.contains_key(&b) {
            out.along.entry(b).or_default();
        }
    }
    Ok(out)
}
