use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::forge::PullRequest;
use crate::git::{Git, Move};

pub const DATA_REF: &str = crate::brand::DATA_REF;
const DATA_FILE: &str = "data.json";

// recursion: what was read keeps no read of its own (`into_read` clears it first), and undo
// puts one such store under another, so three levels; deep test: a_store_keeps_one_read
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Store {
    pub branches: BTreeMap<String, Tracked>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hop: Option<Hop>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dismissed: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens_onto: Option<String>,
    /// The branches that a person kept as their pull request, the number, merged (`Store::keeps`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub kept: BTreeMap<String, u64>,
    /// What merged and went from here while a branch above was still on it, by its last commit.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub let_go: BTreeMap<String, LetGo>,
    #[serde(skip)]
    read: Option<Box<Store>>,
}

impl PartialEq for Store {
    fn eq(&self, other: &Self) -> bool {
        let Store { branches, hop, dismissed, opens_onto, kept, let_go, read: _ } = self;
        (branches, hop, dismissed, opens_onto, kept, let_go)
            == (&other.branches, &other.hop, &other.dismissed, &other.opens_onto, &other.kept, &other.let_go)
    }
}

impl Eq for Store {}

/// A branch that went once its work was elsewhere. A restack of what still has its commits looks whether it still is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LetGo {
    pub branch: String,
    /// What it was cut from.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub base: String,
    /// What the host made of it, where it says.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub made: Vec<String>,
}

impl LetGo {
    pub(super) fn of(store: &Store, b: &str, pr: Option<&PullRequest>) -> Self {
        let made = pr.into_iter().flat_map(|p| p.merge_commit.iter().chain(&p.joined_by));
        Self {
            branch: b.to_string(),
            base: store.get(b).map(|t| t.base.clone()).unwrap_or_default(),
            made: made.filter(|at| !at.is_empty()).cloned().collect(),
        }
    }
}

const STARTS: &str = "'s own commits start after ";
const NOTED: &str = "what is noted of ";

/// Whether a line of `Store::says_back` is of what only this program goes by.
pub(crate) fn for_the_log(line: &str) -> bool {
    line.contains(STARTS) || line.starts_with(NOTED)
}

const SAVE_TRIES: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hop {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tracked {
    pub parent: String,
    pub base: String,
    /// Its open pull request put it here, and no person did.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adopted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<Upstream>,
    /// The last pushes of it from here that origin took or may have taken, oldest first. Git's own record lacks those
    /// that got no answer, and all of them where it keeps none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pushed: Vec<Pushed>,
    /// Where a refresh found it on origin with all of that here, and what a pull took off, since the last push. Git's
    /// own record lets go of that in time, and at once where the branch is deleted there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<String>,
    /// Commits of mine that a pull put on origin's, with nothing to say whether they were taken off there: the last of
    /// them. The next push asks about them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_here: Option<NotHere>,
    /// The pull request it merged with while a worktree had it open, 0 for none. From then on only a person deletes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_worktree: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_host: Option<super::placed::OnHost>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Whom its first push asks to review it. `None`: nobody chose, so the default ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewers: Option<Vec<crate::forge::Member>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Upstream {
    pub branch: String,
    /// Where origin last had it when that was all here: it was pushed there, or pulled from there.
    pub head: String,
    /// What it sat on then, which its own base leaves behind once it landed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

/// One push from here, and what it was to replace there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pushed {
    pub commit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<String>,
}

const PUSHES_KEPT: usize = 20;

/// What a fold made of a branch and could not move it to here, as it had changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotHere {
    pub fold: String,
    /// Where the branch was.
    pub from: String,
    /// What went into it, and where that was, with all that folds before this one made and could not move either.
    pub folded: String,
    pub had: Vec<String>,
}

impl Upstream {
    pub fn at(branch: &str, head: &str) -> Self {
        Self { branch: branch.to_string(), head: head.to_string(), base: None }
    }
}

impl Tracked {
    /// Origin's `head` of it is all here, whoever put it there.
    pub(super) fn in_sync(&mut self, branch: &str, head: &str) {
        let known = self.upstream.take().filter(|had| had.head == head).and_then(|had| had.base);
        self.forget_origin();
        let base = known.or_else(|| Some(self.base.clone()));
        self.upstream = Some(Upstream { base, ..Upstream::at(branch, head) });
    }

    /// Nothing is known of where origin had it.
    pub(super) fn forget_origin(&mut self) {
        (self.upstream, self.seen, self.kept) = (None, Vec::new(), None);
    }

    /// What is noted here of where origin had it.
    pub(super) fn once_there(&self) -> Vec<&str> {
        self.upstream.iter().map(|u| u.head.as_str()).chain(self.seen.iter().map(String::as_str)).collect()
    }

    /// What of that `there` has no more.
    pub(super) fn gone_from(&self, git: &Git, there: &str) -> Vec<String> {
        self.once_there().into_iter().filter(|at| !git.is_ancestor(at, there)).map(str::to_string).collect()
    }

    /// A push from here put `commit` there over `over`, or may have.
    pub(super) fn put(&mut self, commit: &str, over: Option<&str>) {
        self.pushed.push(Pushed { commit: commit.to_string(), over: over.map(str::to_string) });
        let old = self.pushed.len().saturating_sub(PUSHES_KEPT);
        self.pushed.drain(..old);
    }
}

impl Store {
    pub fn load(git: &Git) -> Result<Self> {
        match git.read_data_ref(DATA_REF, DATA_FILE)? {
            None => Ok(Self::default().into_read()),
            Some(json) => Self::parse(&json),
        }
    }

    fn parse(json: &str) -> Result<Self> {
        let store: Self = serde_json::from_str(json).with_context(|| format!("parsing {DATA_REF}"))?;
        Ok(store.into_read())
    }

    fn into_read(mut self) -> Self {
        self.read = None;
        self.read = Some(Box::new(self.clone()));
        self
    }

    pub fn save(&mut self, git: &Git, message: &str) -> Result<()> {
        self.save_by(git, message, |json, tip| git.commit_data_ref(DATA_REF, DATA_FILE, json, message, tip))
    }

    /// The same in one go with branches that move: all of it, or nothing.
    pub(super) fn save_with(&mut self, git: &Git, message: &str, moves: &[Move]) -> Result<()> {
        self.save_by(git, message, |json, tip| {
            let new = git.data_commit(DATA_FILE, json, message, tip)?;
            let also = match tip {
                Some(tip) => format!("update {DATA_REF} {new} {tip}\n"),
                None => format!("create {DATA_REF} {new}\n"),
            };
            let Err(e) = git.move_branches_and(moves, &also) else { return Ok(true) };
            // Nothing moved where somebody else saved meanwhile.
            match git.data_ref_tip(DATA_REF).is_some_and(|at| Some(&*at) != tip && at != new) {
                true => Ok(false),
                false => Err(e),
            }
        })
    }

    /// `put` moves the ref from where it was read to what it is given, or says that it is elsewhere by now.
    fn save_by(
        &mut self,
        git: &Git,
        message: &str,
        put: impl Fn(&str, Option<&str>) -> Result<bool>,
    ) -> Result<()> {
        for _ in 0..SAVE_TRIES {
            let tip = git.data_ref_tip(DATA_REF);
            let (next, json) = self.over(git, tip.as_deref())?;
            if put(&json, tip.as_deref())? {
                *self = next.into_read();
                return Ok(());
            }
        }
        bail!("{DATA_REF} kept moving; nothing was saved for: {message}")
    }

    /// What was changed here since it was read, on what is at `tip` now.
    fn over(&self, git: &Git, tip: Option<&str>) -> Result<(Self, String)> {
        let next = match tip {
            None => self.clone(),
            Some(_) => merged(self.read.as_deref().unwrap_or(&Self::default()), self, Self::at(git, tip)?),
        };
        let json = serde_json::to_string_pretty(&next)?;
        Ok((next, json))
    }

    fn at(git: &Git, commit: Option<&str>) -> Result<Self> {
        match commit {
            None => Ok(Self::default().into_read()),
            Some(at) => Self::parse(&git.read_data_at(at, DATA_FILE)?),
        }
    }

    pub(crate) fn can_take_back(git: &Git, before: Option<&str>, after: Option<&str>) -> Result<bool> {
        let (b, a, now) = (Self::at(git, before)?, Self::at(git, after)?, Self::load(git)?);
        fn kept<V: PartialEq>(
            b: &BTreeMap<String, V>,
            a: &BTreeMap<String, V>,
            now: &BTreeMap<String, V>,
        ) -> bool {
            b.keys().chain(a.keys()).all(|k| b.get(k) == a.get(k) || a.get(k) == now.get(k))
        }
        // Where the host has a pull request go, and origin a branch, is no work of anybody's, and is read again.
        let but_there = |s: &Self| -> BTreeMap<String, Tracked> {
            let bare = |t: &Tracked| Tracked { on_host: None, seen: Vec::new(), ..t.clone() };
            s.branches.iter().map(|(b, t)| (b.clone(), bare(t))).collect()
        };
        Ok(kept(&but_there(&b), &but_there(&a), &but_there(&now))
            && kept(&b.dismissed, &a.dismissed, &now.dismissed)
            && kept(&b.kept, &a.kept, &now.kept)
            && (b.hop == a.hop || a.hop == now.hop)
            && (b.opens_onto == a.opens_onto || a.opens_onto == now.opens_onto))
    }

    /// Whether one is the other but for where a refresh found the branches on origin, which is nobody's act.
    pub(crate) fn only_seen(git: &Git, before: Option<&str>, after: Option<&str>) -> Result<bool> {
        let [mut b, mut a] = [Self::at(git, before)?, Self::at(git, after)?];
        for t in b.branches.values_mut().chain(a.branches.values_mut()) {
            t.seen.clear();
        }
        Ok(a == b)
    }

    pub(crate) fn touched(git: &Git, before: Option<&str>, after: Option<&str>) -> Result<Vec<String>> {
        let (b, a) = (Self::at(git, before)?, Self::at(git, after)?);
        let names: std::collections::BTreeSet<&String> = b.branches.keys().chain(a.branches.keys()).collect();
        Ok(names.into_iter().filter(|n| b.branches.get(*n) != a.branches.get(*n)).cloned().collect())
    }

    /// What goes back where a record of `after` becomes one of `before`, each thing in words.
    pub(crate) fn says_back(git: &Git, before: Option<&str>, after: Option<&str>) -> Result<Vec<String>> {
        let (b, a) = (Self::at(git, before)?, Self::at(git, after)?);
        let words = |t: &str| format!("“{}”", crate::text::truncate(&crate::text::visible(t), 60));
        let text = |t: &Option<String>| t.as_deref().map_or("the commits' own".to_string(), words);
        let mut out = Vec::new();
        for name in Self::touched(git, before, after)? {
            let (was, is) = match (b.get(&name), a.get(&name)) {
                (Some(was), None) => {
                    out.push(format!("{name}'s parent: none → {}", was.parent));
                    continue;
                }
                (None, Some(is)) => {
                    out.push(format!("{name}'s parent: {} → none", is.parent));
                    continue;
                }
                (Some(was), Some(is)) => (was, is),
                (None, None) => continue,
            };
            let said = out.len();
            if was.parent != is.parent {
                out.push(format!("{name}'s parent: {} → {}", is.parent, was.parent));
            }
            if was.title != is.title {
                out.push(format!("{name}'s title: {} → {}", text(&is.title), text(&was.title)));
            }
            if was.description != is.description {
                let first =
                    was.description.as_ref().map(|t| t.lines().next().unwrap_or_default().to_string());
                out.push(format!("{name}'s description goes back to {}", text(&first)));
            }
            if was.base != is.base {
                let title = |at: &str| git.head_message_of(at).map(|m| m.subject).unwrap_or_default();
                let (was, is) = (title(&was.base), title(&is.base));
                let before = if was == is { ", as that was before" } else { "" };
                out.push(format!("{name}{STARTS}{} again{before}", words(&was)));
            }
            if was.reviewers != is.reviewers {
                out.push(match &was.reviewers {
                    None => format!("{name} asks its default reviewers again"),
                    Some(all) if all.is_empty() => format!("{name} asks nobody to review it again"),
                    Some(all) => format!("{name} asks {} to review it again", super::asked::names_of(all)),
                });
            }
            if out.len() == said {
                out.push(format!("{NOTED}{name}'s last push"));
            }
        }
        for name in b.dismissed.keys().chain(a.dismissed.keys().filter(|n| !b.dismissed.contains_key(*n))) {
            if b.dismissed.get(name) == a.dismissed.get(name) || b.is_tracked(name) != a.is_tracked(name) {
                continue;
            }
            out.push(match b.dismissed.contains_key(name) {
                true => format!("{name}  hidden again"),
                false => format!("{name}  in the list again"),
            });
        }
        let kept: std::collections::BTreeSet<_> = b.kept.keys().chain(a.kept.keys()).collect();
        for name in kept.into_iter().filter(|n| b.kept.get(*n) != a.kept.get(*n)) {
            out.push(match b.kept.contains_key(name) {
                true => format!("{name}  stays once it has merged, as before"),
                false => format!("{name}  goes with a clean-up once it has merged, as before"),
            });
        }
        if b.hop != a.hop {
            out.push(match &b.hop {
                Some(hop) => format!("the hop from {} to {} is open again", hop.from, hop.to),
                None => "no hop to go back from, as before".into(),
            });
        }
        if b.opens_onto != a.opens_onto {
            let onto = b.opens_onto.as_deref().unwrap_or("nothing");
            out.push(format!("the last parent picked by hand is {onto} again"));
        }
        Ok(out)
    }

    /// The ref is not moved to it.
    pub(crate) fn taken_back(git: &Git, before: Option<&str>, after: Option<&str>) -> Result<String> {
        let mut store = Self::at(git, before)?;
        store.read = Some(Box::new(Self::at(git, after)?));
        let tip = git.data_ref_tip(DATA_REF);
        git.data_commit(DATA_FILE, &store.over(git, tip.as_deref())?.1, "undo", tip.as_deref())
    }

    /// A commit with what the last of `steps` left, without what they changed: what others wrote between two
    /// of them stays. Each is from where to where; the ref is not moved.
    pub(crate) fn without(git: &Git, steps: &[(Option<String>, Option<String>)]) -> Result<Option<String>> {
        let Some((_, last)) = steps.last() else { return Ok(None) };
        let mut store = Self::at(git, last.as_deref())?;
        for (from, to) in steps.iter().rev() {
            store = merged(&Self::at(git, to.as_deref())?, &Self::at(git, from.as_deref())?, store);
        }
        let json = serde_json::to_string_pretty(&store)?;
        git.data_commit(DATA_FILE, &json, "undo", last.as_deref()).map(Some)
    }

    pub fn history(git: &Git, limit: usize) -> Result<Vec<(String, String)>> {
        git.data_ref_log(DATA_REF, limit)
    }

    pub fn get(&self, branch: &str) -> Option<&Tracked> {
        self.branches.get(branch)
    }

    pub fn is_tracked(&self, branch: &str) -> bool {
        self.branches.contains_key(branch)
    }

    /// A person put it on its parent, and not its pull request.
    pub fn is_by_hand(&self, branch: &str) -> bool {
        self.get(branch).is_some_and(|t| !t.adopted)
    }

    /// What `branch` sits on, if that is known of it as it was sent at `head` and says it has something of its own.
    pub(crate) fn sat_on(&self, git: &Git, branch: &str, head: &str) -> Option<String> {
        let of = self.get(branch)?;
        let sent = of.upstream.as_ref().is_some_and(|u| u.head == head);
        let same = sent || git.rev_parse(&format!("refs/heads/{branch}")).is_ok_and(|at| at == head);
        (same && of.base != head).then(|| of.base.clone())
    }

    /// Whether a person kept `branch` as `pr` merged. `None`: no host says which one it was from. One of another number
    /// is a new start.
    pub fn keeps(&self, branch: &str, pr: Option<u64>) -> bool {
        self.kept.get(branch).is_some_and(|of| pr.is_none_or(|pr| pr == *of))
    }

    /// Whether anything was known of it.
    pub(super) fn forget(&mut self, branch: &str) -> bool {
        let kept = self.kept.remove(branch).is_some();
        self.branches.remove(branch).is_some() || kept
    }

    /// Notes for each of `prs`, a branch with its pull request, whether its merge is to `keep` it.
    pub(crate) fn note_kept(git: &Git, prs: &[(&str, u64)], keep: bool) -> Result<()> {
        let mut store = Self::load(git)?;
        for (b, pr) in prs {
            match keep {
                true => store.kept.insert(b.to_string(), *pr),
                false => store.kept.remove(*b),
            };
        }
        if store.read.as_deref().is_some_and(|read| read.kept == store.kept) {
            return Ok(());
        }
        let names: Vec<&str> = prs.iter().map(|(b, _)| *b).collect();
        let then = if keep { "stays once it has merged" } else { "may go once it has merged" };
        store.save(git, &format!("{}: {then}", names.join(", ")))
    }

    pub fn is_dismissed(&self, branch: &str, tip: &str) -> bool {
        self.dismissed.get(branch).is_some_and(|at| at == tip)
    }

    pub(crate) fn untrack(&mut self, branch: &str, tip: impl FnOnce() -> Option<String>) {
        if self.branches.remove(branch).is_some()
            && let Some(tip) = tip()
        {
            self.dismissed.insert(branch.to_string(), tip);
        }
    }

    pub(crate) fn forget_dismissed_but(&mut self, alive: &[String]) {
        self.dismissed.retain(|b, _| alive.contains(b));
    }

    pub fn children(&self, branch: &str) -> Vec<String> {
        self.branches.iter().filter(|(_, t)| t.parent == branch).map(|(b, _)| b.clone()).collect()
    }

    pub fn ancestors(&self, branch: &str) -> Vec<String> {
        let mut chain = Vec::new();
        let mut cur = branch;
        while let Some(t) = self.branches.get(cur) {
            if chain.contains(&t.parent) || chain.len() > self.branches.len() {
                break;
            }
            chain.push(t.parent.clone());
            cur = &t.parent;
        }
        chain.reverse();
        if chain.first().is_some_and(|b| !self.is_tracked(b)) {
            chain.remove(0);
        }
        chain
    }

    pub fn descendants(&self, branch: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack = self.children(branch);
        stack.reverse();
        while let Some(b) = stack.pop() {
            if out.contains(&b) {
                continue;
            }
            out.push(b.clone());
            let mut kids = self.children(&b);
            kids.reverse();
            stack.extend(kids);
        }
        out
    }

    pub fn topological(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (b, t) in &self.branches {
            if !self.is_tracked(&t.parent) {
                out.push(b.clone());
                out.extend(self.descendants(b));
            }
        }
        for b in self.branches.keys() {
            if !out.contains(b) {
                out.push(b.clone());
            }
        }
        out
    }
}

fn merged(read: &Store, mine: &Store, theirs: Store) -> Store {
    fn pick<T: Clone + PartialEq>(read: &T, mine: &T, theirs: T) -> T {
        if mine == read { theirs } else { mine.clone() }
    }
    let mut out = theirs;
    for (b, m) in &mine.branches {
        match (read.branches.get(b), out.branches.get_mut(b)) {
            (Some(r), Some(t)) => {
                t.parent = pick(&r.parent, &m.parent, std::mem::take(&mut t.parent));
                t.base = pick(&r.base, &m.base, std::mem::take(&mut t.base));
                t.adopted = pick(&r.adopted, &m.adopted, t.adopted);
                t.upstream = pick(&r.upstream, &m.upstream, t.upstream.take());
                t.pushed = pick(&r.pushed, &m.pushed, std::mem::take(&mut t.pushed));
                t.seen = pick(&r.seen, &m.seen, std::mem::take(&mut t.seen));
                t.kept = pick(&r.kept, &m.kept, t.kept.take());
                t.not_here = pick(&r.not_here, &m.not_here, t.not_here.take());
                t.on_host = pick(&r.on_host, &m.on_host, t.on_host.take());
                t.in_worktree = pick(&r.in_worktree, &m.in_worktree, t.in_worktree);
                t.title = pick(&r.title, &m.title, t.title.take());
                t.description = pick(&r.description, &m.description, t.description.take());
                t.reviewers = pick(&r.reviewers, &m.reviewers, t.reviewers.take());
            }
            (Some(_), None) => {}
            (None, Some(t)) => {
                let theirs = std::mem::replace(t, m.clone());
                t.upstream = t.upstream.take().or(theirs.upstream);
                if t.pushed.is_empty() {
                    t.pushed = theirs.pushed;
                }
                if t.seen.is_empty() {
                    t.seen = theirs.seen;
                }
                t.kept = t.kept.take().or(theirs.kept);
                t.not_here = t.not_here.take().or(theirs.not_here);
                t.on_host = t.on_host.take().or(theirs.on_host);
                t.in_worktree = t.in_worktree.or(theirs.in_worktree);
                t.title = t.title.take().or(theirs.title);
                t.description = t.description.take().or(theirs.description);
                t.reviewers = t.reviewers.take().or(theirs.reviewers);
            }
            (None, None) => {
                out.branches.insert(b.clone(), m.clone());
            }
        }
    }
    out.branches.retain(|b, _| mine.branches.contains_key(b) || !read.branches.contains_key(b));
    for (b, at) in &mine.dismissed {
        if read.dismissed.get(b) != Some(at) {
            out.dismissed.insert(b.clone(), at.clone());
        }
    }
    out.dismissed.retain(|b, _| mine.dismissed.contains_key(b) || !read.dismissed.contains_key(b));
    for (b, pr) in mine.kept.iter().filter(|(b, pr)| read.kept.get(*b) != Some(*pr)) {
        out.kept.insert(b.clone(), *pr);
    }
    for (at, of) in mine.let_go.iter().filter(|(at, of)| read.let_go.get(*at) != Some(*of)) {
        out.let_go.insert(at.clone(), of.clone());
    }
    out.let_go.retain(|at, _| mine.let_go.contains_key(at) || !read.let_go.contains_key(at));
    out.kept.retain(|b, _| mine.kept.contains_key(b) || !read.kept.contains_key(b));
    out.hop = pick(&read.hop, &mine.hop, out.hop.take());
    out.opens_onto = pick(&read.opens_onto, &mine.opens_onto, out.opens_onto.take());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_store_keeps_one_read() {
        let depth = |s: &Store| std::iter::successors(Some(s), |s| s.read.as_deref()).count();
        crate::work::on_smallest_stack(|| {
            let mut s = Store::default();
            for _ in 0..1000 {
                s = s.into_read();
            }
            assert_eq!(depth(&s), 2);
            let parsed = Store::parse(&serde_json::to_string(&s).unwrap()).unwrap();
            assert_eq!(depth(&parsed), 2, "what was read is not written");
        });
    }

    fn store(of: &[(&str, &str)]) -> Store {
        let mut s = Store::default();
        for (b, p) in of {
            let t = Tracked { parent: p.to_string(), base: "0".into(), ..Default::default() };
            s.branches.insert(b.to_string(), t);
        }
        s
    }

    #[test]
    fn a_stack_reads_from_trunk_up_and_leaves_trunk_out() {
        let s = store(&[("c", "b"), ("b", "a"), ("a", "main"), ("d", "b"), ("x", "main")]);
        assert_eq!(s.ancestors("c"), ["a", "b"]);
        assert!(s.ancestors("a").is_empty());
        assert_eq!(s.children("b"), ["c", "d"]);
        assert_eq!(s.descendants("a"), ["b", "c", "d"]);
        assert_eq!(s.topological(), ["a", "b", "c", "d", "x"]);
    }

    #[test]
    fn branches_that_sit_on_each_other_are_still_listed() {
        let s = store(&[("a", "b"), ("b", "a"), ("c", "main")]);
        assert_eq!(s.topological(), ["c", "a", "b"]);
    }
}
