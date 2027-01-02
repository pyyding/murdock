//! What became of every commit: who took it off a branch or put it there, here and on origin. Heads are read before and
//! after each thing somebody does, so what differs otherwise is ours. A commit is known by its whole message and the
//! lines it changes, as a restack gives it another ID.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use murdock_core::forge::PrState;
use murdock_core::forge::fake::FakeForge;

use super::super::support::tips;
use super::pulls::{Pulls, Racing};

type Refs = BTreeMap<String, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Here,
    Origin,
}

const LEFT: &str = "a commit left";
const NOWHERE: &str = "a commit is on no branch any more, and no plan named it";
const MADE_AGAIN: &str = "what somebody took off origin was made again here, and no plan named it";

/// How a line says that a branch has the only copy.
const LAST: [&str; 5] =
    ["on no remote", "nowhere else", "only copy", "if you do not need it", "origin has no more"];

const SIDES: [Side; 2] = [Side::Here, Side::Origin];

#[derive(Debug)]
struct Work {
    up: Vec<String>,
    title: String,
    is_mine: bool,
    /// Its message and its lines. Empty for a merge and for one that changes nothing, which have no work of their own.
    key: String,
    lines: BTreeSet<String>,
}

/// All that a branch has.
#[derive(Debug, Default)]
struct Has {
    /// Each work with the commits that are it.
    all: BTreeMap<String, BTreeSet<String>>,
    lines: BTreeSet<String>,
}

#[derive(Debug, Default)]
struct There {
    at: Refs,
    /// What somebody took off each branch, a person here among them, and did not put back.
    off: BTreeMap<String, BTreeSet<String>>,
    deleted: BTreeSet<String>,
    /// As the plan was read.
    planned: Refs,
}

/// Something of ours that a plan has to have named.
#[derive(Debug, Clone)]
pub struct Did {
    pub kind: &'static str,
    pub branch: String,
    pub title: String,
    /// It was on that branch as the plan was read, so a plan that deletes the branch means it too.
    planned: bool,
    side: Side,
    key: String,
}

impl Did {
    /// Whether one of these lines says so.
    fn is_named(&self, says: &[String]) -> bool {
        // A whole word, as "old" is in "told".
        let is_word = |c: char| c.is_alphanumeric() || "-_/".contains(c);
        let of_all = |l: &String| {
            let mut words = l.split(|c: char| !is_word(c));
            let of_it = words.any(|w| w.strip_prefix("origin/").unwrap_or(w) == self.branch);
            let brought = ["Bring ", "Fetch origin/"].iter().any(|w| l.starts_with(w));
            let brought = brought || l.contains("brought up to origin");
            // An undo has both ends of what goes.
            let goes = match self.kind {
                // That a branch goes does not say that nothing else has its work.
                NOWHERE => return of_it && LAST.iter().any(|w| l.contains(w)),
                MADE_AGAIN => return false,
                kind if kind.starts_with(LEFT) => {
                    self.planned && (l.contains("elete") || l.contains(" goes back from "))
                }
                _ => l.contains("back"),
            };
            of_it && (goes || self.side == Side::Here && brought)
        };
        let titled = |l: &String| {
            let mut at = l.match_indices(&self.title).map(|(at, found)| (&l[..at], &l[at + found.len()..]));
            !self.title.is_empty()
                && at.any(|(was, then)| !was.ends_with(is_word) && !then.starts_with(is_word))
        };
        says.iter().any(|l| titled(l) || of_all(l))
    }
}

pub struct History {
    dirs: [PathBuf; 2],
    forge: Arc<FakeForge>,
    works: HashMap<String, Work>,
    there: [There; 2],
    /// The law's branches, a parent before its children.
    names: Vec<String>,
    /// All that anybody ever took off, or that went by a yes.
    taken: BTreeSet<String>,
    /// What a person took off here, or by a plan that said so, and means to go from what sits on that and from origin.
    dropped: BTreeSet<String>,
    /// Where origin had a branch that somebody took something off, or deleted, since the operation began, which had
    /// looked where else its work is by then.
    raced: BTreeSet<String>,
    /// Where origin had its branches each time a person was shown something, which a yes to that is about.
    shown: Vec<Refs>,
    /// What a yes took off origin. Where it is here still, a restack makes no more of it than it was.
    by_yes: BTreeSet<String>,
    /// Somebody took something off, also of what is on trunk.
    pub took_off: bool,
    /// The branches that somebody deleted on origin, by a merge there too.
    pub deleted: BTreeSet<String>,
    /// What was off origin as the last thing we did began, which it could look for.
    was_off: BTreeMap<String, BTreeSet<String>>,
    writes: usize,
    pub did: Vec<Did>,
    /// What was on no branch, here or on origin, after something of ours, by its key.
    lost: BTreeMap<String, Did>,
    /// The branches of origin that ours moved, and all that ours wrote.
    pub moved: BTreeSet<String>,
    pub wrote: Vec<String>,
    pub pulls: Pulls,
}

impl History {
    pub fn new(work: &Path, origin: &Path, forge: Arc<FakeForge>, names: &[String]) -> Self {
        let mut new = Self {
            dirs: [work.to_path_buf(), origin.to_path_buf()],
            forge,
            works: HashMap::new(),
            there: Default::default(),
            names: names.to_vec(),
            was_off: BTreeMap::new(),
            taken: BTreeSet::new(),
            dropped: BTreeSet::new(),
            raced: BTreeSet::new(),
            shown: Vec::new(),
            by_yes: BTreeSet::new(),
            took_off: false,
            deleted: BTreeSet::new(),
            writes: 0,
            did: Vec::new(),
            lost: BTreeMap::new(),
            moved: BTreeSet::new(),
            wrote: Vec::new(),
            pulls: Pulls::default(),
        };
        new.begins();
        new
    }

    /// From here on.
    pub fn begins(&mut self) {
        for side in SIDES {
            self.there[side as usize] = There { at: self.reads(side), ..There::default() };
        }
        self.pulls.begins(self.forge.all_now(), self.said());
        self.shown.clear();
        self.writes = self.forge.writes().len();
        // Of what I sent, what I dropped or made again here before is meant to go.
        let both = SIDES.map(|side| self.all(&self.there[side as usize].at));
        for (b, sent) in &both[Side::Origin as usize] {
            let Some(here) = both[Side::Here as usize].get(b) else { continue };
            let gone = sent.all.iter().filter(|(key, _)| !here.all.contains_key(*key));
            let mine = gone.filter(|(_, ids)| self.works[first(ids)].is_mine);
            let mine: Vec<String> = mine.map(|(key, _)| key.clone()).collect();
            self.dropped.extend(mine.iter().cloned());
            self.taken.extend(mine);
        }
    }

    /// What each comment on the host says.
    fn said(&self) -> BTreeMap<u64, String> {
        let prs = self.forge.all_now().into_iter();
        prs.flat_map(|p| self.forge.comments_of(p.id)).map(|c| (c.id, c.body)).collect()
    }

    /// What ours did so far is judged, and what was taken off stays known.
    pub fn starts(&mut self) {
        (self.did, self.lost, self.raced, self.moved, self.wrote) = Default::default();
        if self.pulls.starts() {
            self.shows();
        }
        self.was_off = self.there[Side::Origin as usize].off.clone();
    }

    /// All of ours since the last time that neither the plan nor what it `told` as it went names. What was named is off by
    /// a yes, and is as much off as what somebody took. That a commit is nowhere any more only a plan can name, or a
    /// person who dropped it here, whoever took it off origin.
    pub fn unnamed(&mut self, plan: &[String], told: &[String]) -> Vec<Did> {
        self.ours();
        let says = &[plan, told].concat();
        // Off one branch by a yes, and so off what sits on that by the next restack.
        let here = &self.there[Side::Here as usize];
        let mut meant = Vec::new();
        for (b, had) in self.all(&here.planned) {
            let has = self.has(here.at.get(&b));
            let gone = had.all.iter().filter(|(key, _)| !has.all.contains_key(*key));
            let gone = gone.map(|(_, ids)| self.did(NOWHERE, Side::Here, &b, ids));
            meant.extend(gone.filter(|d| d.is_named(plan)).map(|d| d.key));
        }
        self.dropped.extend(meant);
        let lost = std::mem::take(&mut self.lost).into_values().filter(|d| !self.dropped.contains(&d.key));
        let mut lost: Vec<Did> = lost.filter(|d| !d.is_named(plan)).collect();
        if !lost.is_empty() {
            let tips = self.there.iter().flat_map(|t| t.at.values()).chain(&self.raced).cloned().collect();
            let has = self.has_with_merged(tips);
            lost.retain(|d| !self.is_in(&d.key, &has));
        }
        let (named, not): (Vec<Did>, Vec<Did>) = std::mem::take(&mut self.did)
            .into_iter()
            .partition(|d| d.is_named(says) || self.went_in(d, says));
        for d in named.into_iter().filter(|d| d.kind.starts_with(LEFT)) {
            self.taken.insert(d.key.clone());
            if d.side == Side::Origin {
                self.by_yes.insert(d.key.clone());
            }
            self.there[d.side as usize].off.entry(d.branch).or_default().insert(d.key);
        }
        self.was_off = self.there[Side::Origin as usize].off.clone();
        not.into_iter().chain(lost).collect()
    }

    /// Whether a line says that the branch goes on without what merged, this is of that, and origin has it on another: the
    /// next push writes over what it has of this one.
    fn went_in(&self, d: &Did, says: &[String]) -> bool {
        let of_it = |l: &String| {
            let rest = l.strip_prefix(&format!("{}: #", d.branch)).filter(|l| l.ends_with(" a new draft"));
            let at = rest.and_then(|l| l.split_once(" merged at ")).and_then(|(_, l)| l.split_once(';'));
            let at = at.and_then(|(at, _)| self.works.keys().find(|id| id.starts_with(at)));
            at.is_some_and(|at| self.has(Some(at)).all.contains_key(&d.key))
        };
        let mut others = self.there[Side::Origin as usize].at.iter().filter(|(b, _)| **b != d.branch);
        d.side == Side::Here
            && d.kind.starts_with(LEFT)
            && says.iter().any(of_it)
            && others.any(|(_, at)| self.is_in(&d.key, &self.has(Some(at))))
    }

    /// Whether that has it, or its lines.
    fn is_in(&self, key: &str, has: &Has) -> bool {
        let id = self.works.iter().find(|(_, w)| w.key == key).map(|(id, _)| id);
        has.all.contains_key(key) || id.is_some_and(|id| self.within(id, has))
    }

    /// All that `tips` have, with what each merge of the host in them merged: a squash has not the lines of a commit
    /// that a later one of the same pull request wrote over.
    fn has_with_merged(&mut self, mut tips: Vec<String>) -> Has {
        let prs = self.forge.all_now();
        let merges = prs.iter().filter(|p| p.state == PrState::Merged);
        let merges: Vec<(&str, &str)> =
            merges.filter_map(|p| Some((p.merge_commit.as_deref()?, p.source_commit.as_deref()?))).collect();
        let (mut has, mut seen) = (Has::default(), BTreeSet::new());
        while let Some(id) = tips.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            if !self.works.contains_key(&id) {
                let there = commits(&self.dirs[Side::Origin as usize], &format!("{id}\n"));
                there.into_iter().for_each(|(id, work)| {
                    self.works.entry(id).or_insert(work);
                });
            }
            let work = &self.works[&id];
            tips.extend(work.up.iter().cloned());
            // A host may say but the first twelve of either.
            let merged = merges.iter().filter(|(made, _)| !made.is_empty() && id.starts_with(made));
            tips.extend(merged.filter_map(|(_, head)| whole(&self.dirs[Side::Origin as usize], head)));
            has.lines.extend(work.lines.iter().cloned());
            if !work.key.is_empty() {
                has.all.entry(work.key.clone()).or_default().insert(id);
            }
        }
        has
    }

    pub fn plans(&mut self) {
        self.there.iter_mut().for_each(|t| t.planned = t.at.clone());
        self.raced.clear();
        self.shown.clear();
        self.shows();
        self.pulls.plans();
    }

    /// What is shown now a person may say yes to.
    pub fn shows(&mut self) {
        self.shown.push(self.there[Side::Origin as usize].at.clone());
    }

    /// The heads of one side, with the commits that are new there.
    fn reads(&mut self, side: Side) -> Refs {
        let dir = &self.dirs[side as usize];
        let now = tips(dir);
        let new: BTreeSet<&String> = now.values().filter(|at| !self.works.contains_key(*at)).collect();
        if !new.is_empty() {
            let known = &self.there[side as usize].at;
            let asked: String = new
                .iter()
                .map(|at| format!("{at}\n"))
                .chain(known.values().map(|at| format!("^{at}\n")))
                .collect();
            for (id, work) in commits(dir, &asked) {
                self.works.entry(id).or_insert(work);
            }
        }
        now
    }

    fn has(&self, at: Option<&String>) -> Has {
        let (mut has, mut seen) = (Has::default(), BTreeSet::new());
        let mut next: Vec<&String> = at.into_iter().collect();
        while let Some(id) = next.pop() {
            let Some(work) = self.works.get(id).filter(|_| seen.insert(id)) else { continue };
            next.extend(&work.up);
            has.lines.extend(work.lines.iter().cloned());
            if !work.key.is_empty() {
                has.all.entry(work.key.clone()).or_default().insert(id.clone());
            }
        }
        has
    }

    fn all(&self, at: &Refs) -> BTreeMap<String, Has> {
        at.iter().map(|(b, at)| (b.clone(), self.has(Some(at)))).collect()
    }

    /// Its lines are on that, whatever commit has them.
    fn within(&self, id: &str, has: &Has) -> bool {
        let lines = &self.works[id].lines;
        !lines.is_empty() && lines.is_subset(&has.lines)
    }

    /// What differs since anybody last did something is somebody's, and no fault.
    pub fn theirs(&mut self) {
        self.theirs_as(Racing::No);
    }

    pub fn theirs_as(&mut self, racing: Racing) {
        let prs = self.forge.all_now();
        let (mut pushed, mut gone_there) = (BTreeSet::new(), BTreeSet::new());
        let merged = |b: &str| {
            let last = prs.iter().rfind(|p| p.source_branch == b && !p.from_fork);
            last.is_some_and(|p| p.state == PrState::Merged)
        };
        for side in SIDES {
            let now = self.reads(side);
            let was = std::mem::replace(&mut self.there[side as usize].at, now.clone());
            let main = self.has(now.get("main"));
            for b in changed(&was, &now) {
                // That it is gone is no new work.
                let of = if now.contains_key(&b) { &mut pushed } else { &mut gone_there };
                of.extend((side == Side::Origin).then(|| b.clone()));
                let (had, has) = (self.has(was.get(&b)), self.has(now.get(&b)));
                let gone = had.all.iter().filter(|(key, _)| !has.all.contains_key(*key));
                let gone: Vec<_> = gone.collect();
                let took = !gone.is_empty();
                self.took_off |= took && now.contains_key(&b);
                let gone = gone.into_iter().filter(|(_, ids)| b == "main" || !self.within(first(ids), &main));
                let gone: Vec<String> = gone.map(|(key, _)| key.clone()).collect();
                self.taken.extend(gone.iter().cloned());
                match side {
                    Side::Here => self.dropped.extend(gone.iter().cloned()),
                    Side::Origin => self.raced.extend(was.get(&b).filter(|_| took).cloned()),
                }
                let there = &mut self.there[side as usize];
                let off = there.off.entry(b.clone()).or_default();
                off.extend(gone);
                off.retain(|key| !has.all.contains_key(key));
                match now.contains_key(&b) {
                    true => drop(there.deleted.remove(&b)),
                    // To put the branch back is one thing, whatever it had. Sent again after it merged it is a new start
                    // (`docs/oracle.md`, Open: Taken off, merged, deleted, and pushed again).
                    false => {
                        there.off.remove(&b);
                        if side == Side::Origin {
                            self.deleted.insert(b.clone());
                        }
                        if !merged(&b) {
                            there.deleted.insert(b);
                        }
                    }
                }
            }
        }
        self.pulls.theirs(self.forge.all_now(), (&pushed, &gone_there), racing);
        let origin = &self.there[Side::Origin as usize];
        let back = pushed
            .into_iter()
            .filter(|b| self.shown.iter().any(|was| was.contains_key(b) && was.get(b) == origin.at.get(b)));
        self.pulls.is_back(&back.collect());
        self.pulls.they_say(self.said());
        self.writes = self.forge.writes().len();
    }

    /// What differs since is ours.
    pub fn ours(&mut self) {
        let known: BTreeSet<String> = self.works.keys().cloned().collect();
        let now = SIDES.map(|side| self.reads(side));
        let was = [0, 1].map(|n| std::mem::replace(&mut self.there[n].at, now[n].clone()));
        let writes = self.forge.writes();
        self.wrote.extend(writes[self.writes.min(writes.len())..].iter().cloned());
        self.writes = writes.len();
        let origin = Side::Origin as usize;
        let loses = |b: &String| {
            let (had, has) = (self.has(was[origin].get(b)), self.has(now[origin].get(b)));
            had.all.iter().any(|(key, ids)| !has.all.contains_key(key) || has.all[key] != *ids)
        };
        let over = changed(&was[origin], &now[origin]).into_iter().filter(|b| loses(b)).collect();
        self.pulls.ours(self.forge.all_now(), &over);
        self.pulls.we_say(self.said());
        if was == now {
            return;
        }
        let (had, has) = (was.each_ref().map(|at| self.all(at)), now.each_ref().map(|at| self.all(at)));
        for side in SIDES {
            let n = side as usize;
            for b in changed(&was[n], &now[n]) {
                self.wrote.push(format!("{side:?} {b}"));
                if side == Side::Origin {
                    self.moved.insert(b.clone());
                }
                let mut did = self.leaves(side, &b, (&was, &had), &has);
                did.extend(self.comes(side, &b, &had, &has, &known));
                self.did.extend(did);
                for (key, ids) in had[n].get(&b).map(|had| &had.all).into_iter().flatten() {
                    let mut all = has.iter().flat_map(BTreeMap::values);
                    if !self.lost.contains_key(key) && !all.any(|p| self.is_in(key, p)) {
                        self.lost.insert(key.clone(), self.did(NOWHERE, side, &b, ids));
                    }
                }
                // Said or not, it is there by ours now.
                let there = &mut self.there[n];
                if let Some(has) = has[n].get(&b) {
                    there.off.entry(b.clone()).or_default().retain(|key| !has.all.contains_key(key));
                    there.deleted.remove(&b);
                }
            }
        }
    }

    fn did(&self, kind: &'static str, side: Side, b: &str, ids: &BTreeSet<String>) -> Did {
        let planned = self.has(self.there[side as usize].planned.get(b));
        let work = &self.works[first(ids)];
        let planned = planned.all.contains_key(&work.key);
        Did { kind, branch: b.to_string(), title: work.title.clone(), planned, side, key: work.key.clone() }
    }

    /// What `b` had and has not any more, where it did not land, is not on what stays under it, and nobody took it off.
    fn leaves(
        &self,
        side: Side,
        b: &str,
        (was, had): (&[Refs; 2], &[BTreeMap<String, Has>; 2]),
        has: &[BTreeMap<String, Has>; 2],
    ) -> Vec<Did> {
        let n = side as usize;
        let Some(before) = had[n].get(b) else { return Vec::new() };
        let after = has[n].get(b);
        // On trunk, or on another base on origin: a branch there that no pull request is of.
        let prs = self.forge.all_now();
        let is_base = |b: &str| !prs.iter().any(|p| p.source_branch == b);
        let bases = has[Side::Origin as usize].iter().filter(|(b, _)| is_base(b)).map(|(_, has)| has);
        let bases: Vec<&Has> = bases.chain(has[Side::Here as usize].get("main")).collect();
        let landed = |id: &str| bases.iter().any(|base| self.within(id, base));
        let mut out = Vec::new();
        for (key, own) in &before.all {
            let id = first(own);
            let is_kept = match after {
                // What it sat on has it still, as where it goes onto another.
                Some(after) => {
                    let under = SIDES.iter().flat_map(|s| {
                        let s = *s as usize;
                        let lower = was[s].iter().filter(|(p, tip)| self.is_under(p, tip, b, before));
                        lower.filter_map(move |(p, _)| has[s].get(p))
                    });
                    let has = after.all.contains_key(key)
                        || under.into_iter().any(|p| p.all.contains_key(key) || self.within(id, p));
                    // A host's squash of what it sits on, or a fold into it, has the lines.
                    has || self.within(id, after)
                }
                None => {
                    let origins = &has[Side::Origin as usize];
                    let mut all = has[n].values().chain(origins.values());
                    all.any(|p| p.all.contains_key(key) || self.within(id, p))
                }
            };
            if !is_kept && !self.taken.contains(key) && (b == "main" || !landed(id)) {
                let kind = match side {
                    Side::Here => "a commit left a branch here, and no plan named it",
                    Side::Origin => "a commit left a branch of origin, and no plan named it",
                };
                out.push(self.did(kind, side, b, own));
            }
        }
        out
    }

    /// Whether `b`, which has all of `has`, sits on `p` at `tip`.
    fn is_under(&self, p: &str, tip: &String, b: &str, has: &Has) -> bool {
        let nth = |b: &str| self.names.iter().position(|n| n == b);
        match nth(p).zip(nth(b)) {
            Some((p, b)) => p < b,
            None => p != b && has.all.values().any(|ids| ids.contains(tip)),
        }
    }

    /// What `b` got of ours that somebody had taken off, or that it has twice now.
    fn comes(
        &self,
        side: Side,
        b: &str,
        had: &[BTreeMap<String, Has>; 2],
        has: &[BTreeMap<String, Has>; 2],
        known: &BTreeSet<String>,
    ) -> Vec<Did> {
        let n = side as usize;
        let Some(after) = has[n].get(b) else { return Vec::new() };
        let (none, mut out) = (Has::default(), Vec::new());
        let before = had[n].get(b).unwrap_or(&none);
        let there = &self.there[n];
        let is_in =
            |off: &BTreeMap<String, BTreeSet<String>>, key| off.get(b).is_some_and(|all| all.contains(key));
        let anywhere =
            |all: &BTreeMap<String, Has>, key: &String| all.values().any(|p| p.all.contains_key(key));
        // What it sits on there has it too, and brought it.
        let under = |key: &String| {
            let mut lower = there.at.iter().filter(|(p, tip)| self.is_under(p, tip, b, after));
            lower.any(|(p, _)| has[n].get(p).is_some_and(|p| p.all.contains_key(key)))
        };
        for (key, ids) in &after.all {
            let came = !before.all.contains_key(key) && !under(key);
            let made = ids.iter().any(|id| !known.contains(id));
            if came && is_in(&there.off, key) {
                let kind = match side {
                    Side::Here => "what a person took off here is back, and no plan named it",
                    Side::Origin => "what somebody took off is back on origin, and no plan named it",
                };
                out.push(self.did(kind, side, b, ids));
            }
            // Made again on top of what they left, which its next push would send.
            let origin = Side::Origin as usize;
            let gone = made
                && is_in(&self.was_off, key)
                && is_in(&self.there[origin].off, key)
                && !anywhere(&has[origin], key)
                && !(self.by_yes.contains(key) && before.all.contains_key(key));
            if side == Side::Here && gone {
                out.push(self.did(MADE_AGAIN, side, b, ids));
            }
            // Not what a host's rebase put on trunk twice.
            let by_host =
                has[n].get("main").and_then(|main| main.all.get(key)).is_some_and(|on| on.len() > 1);
            if ids.len() > 1 && !by_host && before.all.get(key).is_none_or(|was| was.len() < ids.len()) {
                out.push(self.did("a commit is on a branch twice", side, b, ids));
            }
        }
        if side == Side::Origin && !had[n].contains_key(b) && there.deleted.contains(b) {
            let kind = "a branch that somebody deleted is on origin again";
            let (title, key) = Default::default();
            out.push(Did { kind, branch: b.to_string(), title, planned: true, side, key });
        }
        out
    }
}

/// The commit that this is the beginning of, where it is in `dir`.
fn whole(dir: &Path, id: &str) -> Option<String> {
    let mut git = Command::new("git");
    git.arg("-C").arg(dir).args(["rev-parse", "--verify", "-q", &format!("{id}^{{commit}}")]);
    let out = git.output().unwrap();
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn first(ids: &BTreeSet<String>) -> &String {
    ids.first().expect("a work is of a commit")
}

fn changed(was: &Refs, now: &Refs) -> Vec<String> {
    let all: BTreeSet<&String> = was.keys().chain(now.keys()).collect();
    all.into_iter().filter(|b| was.get(*b) != now.get(*b)).cloned().collect()
}

/// Of the commits `asked` for, as `git log --stdin` takes them, each with what it is.
fn commits(dir: &Path, asked: &str) -> Vec<(String, Work)> {
    use std::io::Write;
    let mut git = Command::new("git");
    git.arg("-C").arg(dir).args(["log", "--stdin", "-p", "-U0", "--no-renames", "--no-ext-diff"]);
    git.arg("--format=%x01%H%x00%P%x00%ae%x00%B%x00").stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut git = git.spawn().unwrap();
    git.stdin.take().unwrap().write_all(asked.as_bytes()).unwrap();
    let out = git.wait_with_output().unwrap();
    assert!(out.status.success(), "reading {asked}");
    let text = String::from_utf8_lossy(&out.stdout);
    let one = |of: &str| {
        let [id, up, by, message, patch] = of.splitn(5, '\0').collect::<Vec<_>>()[..] else {
            panic!("{of:?}")
        };
        let up: Vec<String> = up.split_whitespace().map(str::to_string).collect();
        let (mut file, mut lines) = ("", BTreeSet::new());
        for l in patch.lines() {
            match l.strip_prefix("diff --git ") {
                Some(name) => file = name,
                None if l.starts_with("+++") || l.starts_with("---") => {}
                None if l.starts_with(['+', '-']) => drop(lines.insert(format!("{file} {l}"))),
                None => {}
            }
        }
        let title = message.lines().next().unwrap_or_default().to_string();
        let own = lines.iter().map(String::as_str).collect::<Vec<_>>().join("\n");
        let key = if up.len() > 1 || lines.is_empty() {
            String::new()
        } else {
            format!("{}\0{own}", message.trim())
        };
        (
            id.to_string(),
            Work { up, title, is_mine: ["t@example.com", "test@example.com"].contains(&by), key, lines },
        )
    };
    text.split('\x01').skip(1).map(one).collect()
}
