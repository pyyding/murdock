use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::moved::{At, Files, Leg, Log, Moved, Told};
use super::{Git, args, layout, lock, not_a_rev};
use crate::brand::DATA_REF;
use crate::stack::Store;

/// Where a command begins: from then on what this thread's gits move is noted.
#[derive(Debug, Clone)]
pub struct Tips(Rc<Moved>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub name: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Undo {
    pub changes: Vec<Change>,
    checkout: Option<Checkout>,
    /// The branches renamed, as `(old, new)`, as `git branch -m` recorded each.
    renamed: Vec<(String, String)>,
    /// What the stack's own record goes back to, in words.
    stack: Vec<String>,
    /// The worktrees the write removed, which no undo makes again.
    worktrees: Vec<PathBuf>,
    /// The branches it found merged on the host, which stay so.
    landed: Vec<String>,
    /// The checkouts that may have stopped between two trees, which are made whole first.
    mend: Vec<Files>,
    /// Of a command that was cut off, which has no end: this is worked out each time it is asked for.
    #[serde(skip)]
    cut_off: bool,
    /// Read without the repository's lock, to be said: what it does is worked out again under that.
    #[serde(skip)]
    open: bool,
}

/// The checkout the write ran in, as it was found and as it was left: `HEAD`, a full branch ref or a commit,
/// and the tree of the index, change by change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Checkout {
    root: PathBuf,
    head: Went,
    index: Vec<Trees>,
    /// Where the branch it was on was when the write began.
    on: Option<String>,
    /// Whether something was staged over the commit that was checked out.
    staged: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Went {
    found: String,
    left: String,
}

/// The index went from one tree to another, with the files, or as a commit takes it: without.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Trees {
    went: Went,
    files: bool,
}

/// What an undo sets out to do, written down before it does any of it. Each part is safe to do again: what is
/// as it was before the command already counts as done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plan {
    origin: Vec<Change>,
    renamed: Vec<(String, String)>,
    refs: Vec<Change>,
    mend: Vec<Files>,
    files: Vec<Back>,
    head: Option<(PathBuf, Went)>,
    /// What was staged, as a tree, and where.
    staged: Option<(PathBuf, String)>,
    will: Vec<String>,
    did: Vec<String>,
}

/// An index goes back to a tree, with the files or without.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Back {
    it: Files,
    files: bool,
}

/// A later step moved what an undo would put back, or built on it: it fits no longer, and never will again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overtaken(pub String);

impl std::fmt::Display for Overtaken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Overtaken {}

impl Went {
    fn moved(&self) -> bool {
        self.found != self.left
    }
}

const HEADS: &str = "refs/heads/";
const ORIGIN: &str = "refs/remotes/origin/";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pushed {
    pub branch: String,
    pub before: Option<String>,
    pub after: String,
    pub replaced: usize,
    pub without_twin: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Written {
    pub undo: Option<Undo>,
    pub pushed: Vec<Pushed>,
    /// Why there is no way back, where there is none.
    pub stays: Vec<Told>,
}

impl Git {
    /// Begins to note what this thread's gits move here, until `written_since` is asked. For a copy that is
    /// thrown away, and for tests: `journal::recorded` keeps it.
    pub fn tips(&self) -> Tips {
        Tips(Moved::begin(self, None, false))
    }

    /// The branches, origin's as last seen, and what is kept under this app's own name.
    pub(super) fn refs_now(&self) -> Result<BTreeMap<String, String>> {
        // Not through the door that writes moves down: it asks this as it begins to.
        let ours = format!("refs/{}", crate::brand::ID);
        let under = ["refs/heads", "refs/remotes/origin", &ours];
        let args = [&["for-each-ref", "--format=%(refname) %(objectname)"][..], &under].concat();
        let out = self.exec_plain(&args, &[], None)?;
        Ok(out
            .lines()
            .filter_map(|l| l.split_once(' '))
            .filter(|(name, _)| *name != "refs/remotes/origin/HEAD")
            .map(|(n, s)| (n.to_string(), s.to_string()))
            .collect())
    }

    pub fn written_since(&self, before: &Tips, shared: &[String]) -> Result<Written> {
        self.written_in(&before.0.log(), shared, false)
    }

    /// What the lines of a log come to, and the way back from that.
    pub(super) fn written_in(&self, log: &Log, shared: &[String], cut_off: bool) -> Result<Written> {
        let mut changes = Vec::new();
        let mut out = Written::default();
        let open = cut_off && !lock::held(&self.common_dir);
        let now = if cut_off { self.refs_now()? } else { BTreeMap::new() };
        let moved = log.by_ref(&now);
        let mut here = false;
        for (name, steps) in moved {
            let before = match &steps[..] {
                [(from, _)] => from.clone(),
                [(from, _), ..] if name == DATA_REF && open => from.clone(),
                _ if name == DATA_REF => Store::without(self, &steps)?,
                // What a fetch brought in between is origin's, and what our push went over.
                [.., (from, _)] if name.starts_with(ORIGIN) => from.clone(),
                [.., (from, _)] => {
                    let b = name.strip_prefix(HEADS).unwrap_or(&name);
                    out.stays.push(Told {
                        what: format!("somebody else moved {b} while it ran"),
                        by_hand: format!("`git reflog {b}` has where it was"),
                    });
                    from.clone()
                }
                [] => {
                    here = true;
                    continue;
                }
            };
            let after = steps.last().and_then(|(_, to)| to.clone());
            if name == DATA_REF && Store::only_seen(self, before.as_deref(), after.as_deref())? {
                continue;
            }
            here = true;
            let mut c = Change { name, before, after };
            if let Some(branch) = c.name.strip_prefix(ORIGIN).map(str::to_string) {
                let Some(tip) = c.after.clone() else { continue };
                let seen = now.get(&c.name) == Some(&tip);
                let was = match self.before_our_push(&branch, c.before.as_deref(), &tip) {
                    Some(was) => was,
                    // On its way when the command was cut off: what it was to go over is all there is to know.
                    None if cut_off && !seen => c.before.clone(),
                    None => continue,
                };
                if was.as_deref() == Some(tip.as_str()) {
                    continue;
                }
                let (replaced, without_twin) = match &was {
                    Some(old) => (
                        self.commits_between(&tip, old).map(|l| l.len()).unwrap_or(0),
                        self.without_twin(&tip, old).unwrap_or_default(),
                    ),
                    None => (0, Vec::new()),
                };
                if shared.contains(&branch) {
                    out.stays.push(Told {
                        what: format!("it moved {branch} on origin, which others build on"),
                        by_hand: "push a commit that reverts it".into(),
                    });
                }
                out.pushed.push(Pushed { branch, before: was.clone(), after: tip, replaced, without_twin });
                c.before = was;
            }
            changes.push(c);
        }
        let checkout = match log.checkout(self, open)? {
            Some(legs) => self.checkout_of(log, &legs, &changes),
            None => Err(Told {
                what: "something else changed what is checked out or staged while it ran".into(),
                by_hand: "`git reflog` in the checkout has where it was".into(),
            }),
        };
        let checkout = checkout.map_err(|stays| out.stays.push(stays)).ok().flatten();
        let (worktrees, landed) = (log.worktrees(), log.landed());
        let mend = log.unfinished(self, open)?;
        let torn = |it: &Files| Git::open(&it.root).and_then(|at| at.is_torn(it)).unwrap_or(true);
        if !changes.is_empty() || checkout.is_some() || (cut_off && mend.iter().any(torn)) {
            let renamed = self.renames_in(&changes);
            let stack = match changes.iter().find(|c| c.name == DATA_REF) {
                Some(c) => Store::says_back(self, c.before.as_deref(), c.after.as_deref())?,
                None => Vec::new(),
            };
            out.undo =
                Some(Undo { changes, checkout, renamed, stack, worktrees, landed, mend, cut_off, open });
        } else {
            out.stays.extend(worktrees.iter().map(|path| Told {
                what: format!("it removed the worktree at {}", path.display()),
                by_hand: format!("`git worktree add {} BRANCH` makes one again", path.display()),
            }));
        }
        // What only told the host something has no record.
        if here || out.undo.is_some() || !out.stays.is_empty() {
            out.stays.splice(0..0, log.told());
        }
        Ok(out)
    }

    /// Each branch that came whose reflog says it was renamed from one that went.
    fn renames_in(&self, changes: &[Change]) -> Vec<(String, String)> {
        let heads = |gone: bool| {
            changes
                .iter()
                .filter(move |c| c.after.is_none() == gone && (c.before.is_none() != gone))
                .filter_map(|c| c.name.strip_prefix(HEADS))
        };
        let gone: Vec<&str> = heads(true).collect();
        heads(false)
            .filter_map(|new| {
                let old = self.renamed_from(new)?;
                gone.contains(&old.as_str()).then(|| (old, new.to_string()))
            })
            .collect()
    }

    fn before_our_push(&self, branch: &str, before: Option<&str>, tip: &str) -> Option<Option<String>> {
        let log = layout::reflog(&self.common_dir, &format!("{ORIGIN}{branch}"))?;
        let mut was: Option<&str> = None;
        for line in log.lines().rev() {
            let (ids, said) = line.split_once('\t').unwrap_or((line, ""));
            let mut ids = ids.split(' ');
            let (old, new) = (ids.next()?, ids.next()?);
            if new != was.unwrap_or(tip) || !said.starts_with("update by push") {
                break;
            }
            if old == layout::UNKNOWN {
                return before.is_none().then_some(None);
            }
            was = Some(old);
            if before == Some(old) {
                break;
            }
        }
        was.map(|sha| sha.bytes().any(|b| b != b'0').then(|| sha.to_string()))
    }

    /// What the write did to its own checkout. Where only the branch in it moved, as by a commit, its index is
    /// still the one that goes with undoing that.
    fn checkout_of(&self, log: &Log, legs: &[Leg], changes: &[Change]) -> Result<Option<Checkout>, Told> {
        let (Some(Leg { found, .. }), Some(Leg { left, .. })) = (legs.first(), legs.last()) else {
            return Ok(None);
        };
        if found == left && !changes.iter().any(|c| Some(&c.name) == left.head.as_ref()) {
            return Ok(None);
        }
        let mut index: Vec<Trees> = Vec::new();
        for leg in legs {
            let (Some(found), Some(left)) = (leg.found.index.clone(), leg.left.index.clone()) else {
                return Err(Told {
                    what: "what is staged has a conflict nobody resolved".into(),
                    by_hand: "`git status` in the checkout says how to finish or leave it".into(),
                });
            };
            match index.last_mut() {
                _ if found == left => {}
                Some(last) if last.files == leg.files => last.went.left = left,
                _ => index.push(Trees { went: Went { found, left }, files: leg.files }),
            }
        }
        index.retain(|t| t.went.moved());
        let (Some(head), Some(head_left), Some(staged)) =
            (found.head.clone(), left.head.clone(), &found.index)
        else {
            return Err(Told {
                what: "what is checked out could not be read".into(),
                by_hand: "`git reflog` in the checkout has where it was".into(),
            });
        };
        Ok(Some(Checkout {
            root: log.root.clone(),
            on: log.on(),
            staged: self.staged_over(&head, staged, changes),
            head: Went { found: head, left: head_left },
            index,
        }))
    }

    fn staged_over(&self, head: &str, index: &str, changes: &[Change]) -> bool {
        let moved = changes.iter().find(|c| c.name == head).and_then(|c| c.before.as_deref());
        self.tree_of(moved.unwrap_or(head)).is_ok_and(|tree| tree != index)
    }

    fn without_twin(&self, new: &str, old: &str) -> Result<Vec<String>> {
        let out = self.run(&args![
            "log",
            "--cherry-pick",
            "--right-only",
            "--no-merges",
            "--format=%s",
            self.either(new, old)?
        ])?;
        Ok(out.lines().filter(|l| !l.is_empty()).map(str::to_string).collect())
    }
}

impl Undo {
    /// The branches the write renamed, as `(old, new)`. Putting them back is a rename too, which
    /// carries what is kept under the name and moves every checkout that has it.
    pub fn renamed(&self) -> &[(String, String)] {
        &self.renamed
    }

    /// What is checked out again, unless it only changed because its branch was renamed: the
    /// rename back moves it.
    fn head_back(&self) -> Option<&str> {
        let head = &self.checkout.as_ref().filter(|c| c.head.moved())?.head;
        let by_rename =
            self.renamed.iter().any(|(old, new)| short(&head.found) == old && short(&head.left) == new);
        (!by_rename).then(|| short(&head.found))
    }

    pub fn branches(&self) -> Vec<String> {
        let mut out: Vec<String> =
            self.changes.iter().filter_map(|c| c.name.strip_prefix(HEADS)).map(String::from).collect();
        out.dedup();
        out
    }

    pub fn pushes(&self) -> bool {
        self.changes.iter().any(|c| c.name.starts_with(ORIGIN))
    }

    /// What an undo of it did, for a person: each branch as `named` calls it, and no commit by its hash.
    pub fn undone(&self, named: impl Fn(&str) -> String, before: &str) -> String {
        let (mut back, mut made, mut gone) = (Vec::new(), Vec::new(), Vec::new());
        for c in self.changes.iter().filter(|c| !in_rename(&self.renamed, &c.name)) {
            let Some(name) = c.name.strip_prefix(HEADS).or(c.name.strip_prefix(ORIGIN)) else { continue };
            let here = c.name.starts_with(HEADS);
            let to = match (&c.before, &c.after) {
                (Some(_), None) if here => &mut made,
                (None, _) if here => &mut gone,
                _ => &mut back,
            };
            to.push(named(name));
        }
        back.retain(|b| !made.contains(b) && !gone.contains(b));
        let mut out: Vec<String> =
            self.renamed.iter().map(|(old, new)| format!("{new} is called {old} again")).collect();
        for (of, one, many) in [
            (&mut back, format!("is as it was before{before}"), format!("are as they were before{before}")),
            (&mut made, "is back".into(), "are back".into()),
            (&mut gone, "is deleted again".into(), "are deleted again".into()),
        ] {
            let mut seen = BTreeSet::new();
            of.retain(|b| seen.insert(b.clone()));
            if !of.is_empty() {
                out.push(format!("{} {}", crate::text::some(of, 4), if of.len() == 1 { one } else { many }));
            }
        }
        out.extend(self.stack.iter().filter(|l| !crate::stack::store::for_the_log(l)).cloned());
        out.extend(self.checked_out_again());
        out.extend(self.not_undone());
        out.join(". ")
    }

    /// What it leaves as it is.
    fn not_undone(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        out.extend(self.worktrees.iter().map(|path| {
            format!("the worktree at {} is not made again, nor what git ignored in it", path.display())
        }));
        if !self.landed.is_empty() {
            let of: Vec<&str> = self.landed.iter().map(String::as_str).collect();
            let stay = if of.len() == 1 { "stays" } else { "stay" };
            out.push(format!(
                "{} {stay} merged on the host: no undo takes a merge back",
                crate::text::and(&of)
            ));
        }
        out
    }

    pub fn says(&self, git: &Git) -> Vec<String> {
        let titles = self.titles(git);
        let mut out: Vec<String> =
            self.renamed.iter().map(|(old, new)| format!("{new} is called {old} again")).collect();
        for c in self.changes.iter().filter(|c| !in_rename(&self.renamed, &c.name)) {
            let Some(n) = c.name.strip_prefix(HEADS).or(c.name.strip_prefix("refs/remotes/")) else {
                match c.name == DATA_REF {
                    true => out.extend(self.stack.iter().cloned()),
                    false => out.push(c.name.clone()),
                }
                continue;
            };
            let is = c.after.as_deref().map(|a| title_in(&titles, a));
            out.push(match (c.before.as_deref().map(|b| title_in(&titles, b)), is) {
                (Some(was), Some(is)) if was == is => format!("{n} goes back to {was}, as that was before"),
                (Some(was), Some(is)) => format!("{n} goes back from {is} to {was}"),
                (Some(was), None) => format!("{n} is made again, at {was}"),
                (None, _) => format!("{n} is deleted"),
            });
        }
        out.extend(self.checked_out_again());
        if self.checkout.as_ref().is_some_and(|c| c.staged) {
            out.push(format!("what was staged before is staged again, {BUT_FOR}"));
        }
        out.extend(self.not_undone());
        out
    }

    fn checked_out_again(&self) -> Option<String> {
        self.head_back()?;
        let found = &self.checkout.as_ref()?.head.found;
        let what = found.strip_prefix(HEADS).unwrap_or("the commit from before");
        Some(format!("{what} is checked out again"))
    }

    /// The title of each commit its branches go between, by id. What git cannot read has none.
    fn titles(&self, git: &Git) -> BTreeMap<String, String> {
        let at = |c: &Change| c.name != DATA_REF;
        let ids = self.changes.iter().filter(|c| at(c)).flat_map(|c| [&c.before, &c.after]).flatten();
        let ids: BTreeSet<&str> = ids.map(String::as_str).collect();
        if ids.is_empty() {
            return BTreeMap::new();
        }
        let mut args = args!["log", "--no-walk=unsorted", "--ignore-missing", "--format=%H %s"].to_vec();
        args.extend(ids.into_iter().map(not_a_rev));
        let out = git.run(&args).unwrap_or_default();
        out.lines().filter_map(|l| l.split_once(' ')).map(|(id, t)| (id.into(), t.into())).collect()
    }

    /// Hands `keep` the commits `plan` needs and no branch may hold any more, and the tree that was staged.
    pub(super) fn held(
        &self,
        git: &Git,
        keep: impl FnOnce(Vec<&str>, Option<&str>) -> Result<()>,
    ) -> Result<()> {
        let mut on: Vec<String> = self.changes.iter().filter_map(|c| c.before.clone()).collect();
        let legs = self.checkout.iter().flat_map(|c| &c.index);
        let mut trees: Vec<&str> = legs.flat_map(|t| [&*t.went.found, &*t.went.left]).collect();
        trees.sort_unstable();
        trees.dedup();
        for tree in trees.iter().skip(1) {
            on.push(git.held_commit(Vec::new(), Some(tree), "A tree that was staged")?);
        }
        on.sort_unstable();
        on.dedup();
        keep(on.iter().map(String::as_str).collect(), trees.first().copied())
    }

    /// Each branch, here or on origin, that is neither where the write found it nor where it left it, and where it is.
    pub(super) fn moved_since(&self, git: &Git) -> Result<Vec<(&str, Option<String>)>> {
        let now = git.refs_now()?;
        let moved = self.changes.iter().filter(|c| c.name != DATA_REF).map(|c| (c, now.get(&c.name)));
        let moved = moved.filter(|(c, at)| *at != c.before.as_ref() && *at != c.after.as_ref());
        Ok(moved.map(|(c, at)| (&*c.name, at.cloned())).collect())
    }

    /// What `name` is called, if this write left it `at` there.
    pub(super) fn left<'a>(&self, name: &'a str, at: Option<&String>) -> Option<&'a str> {
        let it = self.changes.iter().any(|c| c.name == name && c.after.as_ref() == at);
        it.then(|| name.strip_prefix(HEADS).or(name.strip_prefix("refs/remotes/")).unwrap_or(name))
    }

    pub fn check(&self, git: &Git) -> Result<()> {
        if self.open { Ok(()) } else { self.plan(git).map(drop) }
    }

    /// Puts it back with no record of that, as for a copy that is thrown away and for tests: `journal::undo`.
    pub fn apply(&self, git: &Git) -> Result<Vec<String>> {
        self.plan(git)?.run(git, self.cut_off, Here::NotYet).finish(|| Ok(()))
    }

    /// What is to be done, or why nothing can be. Changes nothing.
    pub(super) fn plan(&self, git: &Git) -> Result<Plan> {
        let now = git.refs_now()?;
        let index = self.checkout.iter().flat_map(|c| &c.index).map(|t| &t.went);
        let needs = self.changes.iter().filter_map(|c| c.before.as_ref());
        let needs: BTreeSet<&str> =
            needs.chain(index.flat_map(|t| [&t.found, &t.left])).map(String::as_str).collect();
        if let Some(gone) = git.gone_of(&needs)? {
            tracing::warn!(target: "murdock::git", "{gone} is needed for an undo, and git has cleaned it up");
            bail!(Overtaken("git has cleaned up a commit that this needs; nothing was undone".into()));
        }
        let (mut origin, mut refs) = (Vec::new(), Vec::new());
        for c in &self.changes {
            let at = now.get(&c.name);
            if c.name.starts_with(ORIGIN) && self.cut_off {
                // Origin itself is asked.
                origin.push(c.clone());
            } else if at == c.before.as_ref() {
            } else if at == c.after.as_ref() {
                match c.name.starts_with(ORIGIN) {
                    true => origin.push(c.clone()),
                    false if in_rename(&self.renamed, &c.name) => {}
                    false => refs.push(c.clone()),
                }
            } else if c.name == DATA_REF
                && Store::can_take_back(git, c.before.as_deref(), c.after.as_deref())?
            {
                let without = Store::taken_back(git, c.before.as_deref(), c.after.as_deref())?;
                refs.push(Change { name: c.name.clone(), before: Some(without), after: at.cloned() });
            } else {
                let name = match c.name.strip_prefix(HEADS).or(c.name.strip_prefix("refs/remotes/")) {
                    None if c.name == DATA_REF => "the stack's own record of it",
                    name => name.unwrap_or(&c.name),
                };
                bail!(Overtaken(match at {
                    Some(_) => format!("{name} has moved since; nothing was undone"),
                    None => format!("{name} is gone since, or its ref is broken; nothing was undone"),
                }))
            }
        }
        let has = |b: &String| now.contains_key(&format!("{HEADS}{b}"));
        if let Some((_, new)) = self.renamed.iter().find(|(old, new)| !has(old) && !has(new)) {
            bail!(Overtaken(format!("{new} is gone since; nothing was undone")));
        }
        self.refuse_half(git, &now, &origin)?;
        let mut plan = Plan {
            origin,
            refs,
            renamed: self.renamed.clone(),
            mend: self.mend.clone(),
            files: Vec::new(),
            head: None,
            staged: None,
            will: self.says(git),
            did: self.did(git),
        };
        let mut held = git.checkouts()?;
        if let Some(it) = &self.checkout {
            self.plan_here(it, &now, &mut held, &mut plan)?;
        }
        self.plan_beside(&held, &mut plan)?;
        Ok(plan)
    }

    /// Refuses to take commits off a branch on origin where one stacked on it keeps them there: the stack would be
    /// back by half. What trunk has is no part of a stack any more.
    fn refuse_half(&self, git: &Git, now: &BTreeMap<String, String>, origin: &[Change]) -> Result<()> {
        if origin.is_empty() {
            return Ok(());
        }
        let store = Store::load(git)?;
        let there = |b: &str| now.get(&format!("{ORIGIN}{b}"));
        let trunk = git.trunk().ok();
        let trunk = trunk.as_deref().and_then(there);
        for c in origin {
            let (Some(left), b) = (&c.after, &c.name[ORIGIN.len()..]) else { continue };
            if c.before.iter().chain(trunk).any(|has| git.is_ancestor(left, has)) {
                continue;
            }
            let goes_too =
                |other: &str| self.changes.iter().any(|c| c.name[..] == format!("{ORIGIN}{other}"));
            let keeps = |other: &String| there(other).is_some_and(|at| git.is_ancestor(left, at));
            if let Some(other) = store.descendants(b).into_iter().find(|o| !goes_too(o) && keeps(o)) {
                bail!(Overtaken(format!(
                    "{other} on origin is built on what this pushed to {b}, and only {b} would go back; nothing was undone"
                )));
            }
        }
        Ok(())
    }

    /// The checkout the write ran in. Where it went on to another branch by itself, that branch's files are not
    /// this write's to change.
    fn plan_here(
        &self,
        Checkout { root, head, index, on, staged }: &Checkout,
        now: &BTreeMap<String, String>,
        held: &mut std::collections::HashMap<String, PathBuf>,
        plan: &mut Plan,
    ) -> Result<()> {
        let here = Git::open(root).ok().filter(|g| g.head_now().as_ref() == Some(&head.left));
        if here.is_none() && head.moved() {
            match root.exists() {
                // It may be again.
                true => bail!(
                    "{} is no longer checked out at {}; nothing was undone",
                    short(&head.left),
                    root.display()
                ),
                false => {
                    bail!(Overtaken(format!("{}, where it ran, is gone; nothing was undone", root.display())))
                }
            }
        }
        let Some(here) = here else { return Ok(()) };
        // Its index went with the commit the branch was at: over another, that would read as work of its own.
        if let Some(on) = on.as_ref().filter(|_| head.moved() || !index.is_empty()) {
            let b = short(&head.found);
            match self.changes.iter().find(|c| c.name == head.found).map(|c| c.before.as_ref()) {
                Some(at) if at != Some(on) => bail!(Overtaken(format!(
                    "somebody else {} while this ran, and what is staged here is from before that; nothing was undone",
                    at.map_or_else(|| format!("deleted {b}"), |at| format!("moved {b} to {}", short(at)))
                ))),
                None if now.get(&head.found) != Some(on) => {
                    bail!(Overtaken(format!("{b} has moved since; nothing was undone")))
                }
                _ => {}
            }
        }
        held.remove(short(&head.left));
        if let Some(b) = self.head_back() {
            if let Some(path) = held.get(b) {
                bail!("{b} is checked out at {}; nothing was put back", path.display());
            }
            plan.head = Some((root.clone(), head.clone()));
        }
        for (n, Trees { went, files }) in index.iter().rev().enumerate() {
            // Files that git left half written have to be whole for this to be known: the undo then says what is in
            // the way.
            let torn = |m: &Files| m.root == *root && here.is_torn(m).unwrap_or(true);
            if n == 0 && !plan.mend.iter().any(torn) {
                let why = match files {
                    true => Git::cannot_follow(root, &went.left, &went.found)?,
                    false => here.cannot_stage(&went.left, &went.found)?,
                };
                refuse(short(&head.left), root, why)?;
            }
            let it = Files { root: root.clone(), from: went.left.clone(), to: went.found.clone() };
            plan.files.push(Back { it, files: *files });
        }
        plan.staged = index.first().filter(|_| *staged).map(|t| (root.clone(), t.went.found.clone()));
        Ok(())
    }

    /// The branches other checkouts have, whose files go with them.
    fn plan_beside(&self, held: &std::collections::HashMap<String, PathBuf>, plan: &mut Plan) -> Result<()> {
        for c in self.changes.iter().filter(|c| !in_rename(&self.renamed, &c.name)) {
            let Some(b) = c.name.strip_prefix(HEADS) else { continue };
            let Some(path) = held.get(b) else { continue };
            let between = plan.mend.iter().find(|m| m.root == *path);
            let (to, from) = match (&c.before, &c.after) {
                (Some(to), Some(from)) => (to.clone(), from.clone()),
                (None, _) => return refuse(b, path, Some("it cannot be deleted".into())),
                (Some(_), None) => continue,
            };
            let from = match between {
                Some(m) if !Git::open(path)?.index_went(m)? => m.from.clone(),
                Some(m) => {
                    if !Git::open(path)?.is_torn(m)? {
                        refuse(b, path, Git::cannot_follow(path, &from, &to)?)?;
                    }
                    from
                }
                None if plan.refs.iter().all(|r| r.name != c.name) => continue,
                None => {
                    refuse(b, path, Git::cannot_follow(path, &from, &to)?)?;
                    from
                }
            };
            plan.files.push(Back { it: Files { root: path.clone(), from, to }, files: true });
        }
        Ok(())
    }

    /// What was put back, in words, once all of it was.
    fn did(&self, git: &Git) -> Vec<String> {
        let titles = self.titles(git);
        let mut said: Vec<String> =
            self.renamed.iter().map(|(old, new)| format!("{new} is called {old} again")).collect();
        for c in &self.changes {
            let Some(b) = c.name.strip_prefix(ORIGIN) else { continue };
            said.push(match &c.before {
                Some(_) => format!("origin/{b} put back"),
                None => format!("origin/{b} deleted again"),
            });
        }
        said.extend(self.checked_out_again());
        for c in self.changes.iter().filter(|c| !in_rename(&self.renamed, &c.name)) {
            if c.name == DATA_REF {
                said.extend(self.stack.iter().cloned());
            }
            let Some(b) = c.name.strip_prefix(HEADS) else { continue };
            said.push(match (&c.before, &c.after) {
                (Some(_), None) => format!("{b} made again"),
                (Some(at), _) => format!("{b} is back at {}", title_in(&titles, at)),
                (None, _) => format!("{b} deleted again"),
            });
        }
        said.dedup();
        said
    }
}

fn refuse(b: &str, path: &Path, why: Option<String>) -> Result<()> {
    match why {
        Some(why) => bail!("{b} is checked out at {}, and {why}; nothing was put back", path.display()),
        None => Ok(()),
    }
}

impl Plan {
    pub(super) fn says(&self) -> Vec<String> {
        self.will.clone()
    }

    /// Git makes the one and deletes the other, and a power cut may take either.
    pub(super) fn has_one_of_each_rename(&self, git: &Git) -> Result<()> {
        let now = git.refs_now()?;
        let at = |b: &str| now.get(&format!("{HEADS}{b}"));
        match self.renamed.iter().find(|(old, new)| at(old) == at(new)) {
            Some((old, new)) if at(old).is_some() => {
                bail!("{old} and {new} are both there, at one commit: delete the one you do not want")
            }
            Some((old, _)) => bail!("{old} is gone since"),
            None => Ok(()),
        }
    }

    /// `again` where it, or the command it is of, was cut off: what is there is looked at first.
    pub(super) fn run<'a>(&'a self, git: &'a Git, again: bool, here: Here) -> Run<'a> {
        Run { git, plan: self, again, here, changed: Vec::new() }
    }
}

/// What the record of an undo says of the refs here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Here {
    NotYet,
    /// They went back, and may have moved on since.
    Back,
    /// The same, before a power cut that may have taken that from git.
    BackUnlessLost,
}

pub(super) struct Run<'a> {
    git: &'a Git,
    plan: &'a Plan,
    again: bool,
    here: Here,
    changed: Vec<String>,
}

impl<'a> Run<'a> {
    /// What this run has put back, also where it stopped halfway.
    pub(super) fn changed(&self) -> &[String] {
        &self.changed
    }

    /// Origin goes first, while git holds every ref here ready to go: one that is refused leaves all as it was.
    /// The files and `HEAD` follow the refs. `back` is called between the two.
    pub(super) fn finish(&mut self, back: impl FnOnce() -> Result<()>) -> Result<Vec<String>> {
        let (git, plan) = (self.git, self.plan);
        if self.here != Here::Back {
            let went = self.here == Here::BackUnlessLost;
            let now = git.refs_now()?;
            let mut script = String::new();
            for c in &plan.refs {
                let at = now.get(&c.name);
                if at == c.before.as_ref() {
                    continue;
                }
                if at != c.after.as_ref() {
                    if went && at.is_some() {
                        continue;
                    }
                    bail!("{} has moved since", c.name.strip_prefix(HEADS).unwrap_or(&c.name));
                }
                script.push_str(&line_back(c));
            }
            // Origin lost nothing by a power cut here.
            let push = if went { Vec::new() } else { self.still_on_origin()? };
            for (old, new) in &plan.renamed {
                if git.branch_exists(new) && !git.branch_exists(old) {
                    git.rename_branch(new, old)?;
                    self.changed.push(format!("{new} is called {old} again"));
                }
                crate::stack::rename::carry_files(git, new, old)?;
            }
            let ready = match script.is_empty() {
                true => None,
                false => Some(git.prepare_refs(&script).context("nothing was put back")?),
            };
            if !push.is_empty() {
                push_and_ask(git, &push)?;
                self.changed.push("origin was put back".into());
            }
            if let Some(ready) = ready {
                ready.commit().context("the branches here could not be put back")?;
                self.changed.push("the branches here are back".into());
            }
            if let Err(e) = back() {
                tracing::warn!(target: "murdock::stack", "noting that the refs are back: {e:#}");
            }
        }
        let mut wrong: Vec<anyhow::Error> = Vec::new();
        let mended = plan.mend.iter().map(|m| (m, Git::open(&m.root).and_then(|at| at.mend(m))));
        let brought = plan.files.iter().map(|b| (&b.it, self.bring(b)));
        for (it, out) in mended.chain(brought) {
            wrong.extend(out.err().map(|e| e.context(format!("the files in {}", it.root.display()))));
        }
        if let Some(first) = wrong.into_iter().next() {
            self.changed.push("some files may be".into());
            return Err(first);
        }
        if !plan.mend.is_empty() || !plan.files.is_empty() {
            self.changed.push("the files are back".into());
        }
        if let Some((root, head)) = &plan.head {
            let here = Git::open(root)?;
            if here.head_now().as_ref() == Some(&head.left) {
                here.set_head(&head.left, &head.found)?;
                self.changed.push(format!("{} is checked out again", short(&head.found)));
            }
        }
        for c in &plan.origin {
            if git.data_ref_tip(&c.name) != c.before {
                match &c.before {
                    Some(b) => git.run(&args!["update-ref", not_a_rev(&c.name), not_a_rev(b)])?,
                    None => git.run(&args!["update-ref", "-d", not_a_rev(&c.name)])?,
                };
            }
        }
        let mut said = plan.did.clone();
        if let Some((root, tree)) = &plan.staged {
            said.push(match Git::open(root)?.index_tree().ok().as_ref() == Some(tree) {
                true => "what was staged is staged again".into(),
                false => format!("what was staged is staged again, {BUT_FOR}"),
            });
        }
        Ok(said)
    }

    /// What is to be pushed back: where this goes on from a cut, what origin has not got back yet.
    fn still_on_origin(&self) -> Result<Vec<&'a Change>> {
        let plan: &'a Plan = self.plan;
        let all: Vec<&Change> = plan.origin.iter().collect();
        if !self.again || all.is_empty() {
            return Ok(all);
        }
        let heads = on_origin(self.git, &all).context("origin could not be asked what it has")?;
        let mut push = Vec::new();
        for (c, at) in all.into_iter().zip(heads) {
            match at {
                at if at == c.before => {}
                at if at == c.after => push.push(c),
                _ => bail!("{} has moved on origin since", &c.name[ORIGIN.len()..]),
            }
        }
        Ok(push)
    }

    fn bring(&self, Back { it, files }: &Back) -> Result<()> {
        let at = Git::open(&it.root)?;
        if self.again {
            if *files {
                at.mend(it)?;
            }
            if at.index_went(it)? {
                return Ok(());
            }
        }
        at.refresh_index();
        let (from, to) = (not_a_rev(&it.from), not_a_rev(&it.to));
        match files {
            true => at.run(&args!["read-tree", "-m", "-u", from, to]),
            false => at.run(&args!["read-tree", "-m", "-i", from, to]),
        }
        .map(drop)
    }
}

fn line_back(c: &Change) -> String {
    let left = c.after.as_deref().unwrap_or_default();
    match &c.before {
        Some(before) => format!("update {} {before} {left}\n", c.name),
        None => format!("delete {} {left}\n", c.name),
    }
}

/// Where origin has each, asked of it now.
fn on_origin(git: &Git, of: &[&Change]) -> Result<Vec<At>> {
    let names: Vec<&str> = of.iter().map(|c| &c.name[ORIGIN.len()..]).collect();
    let mut heads = git.remote_heads(&git.pushes_to("origin")?, &names)?;
    Ok(names.iter().map(|b| heads.remove(*b)).collect())
}

const BUT_FOR: &str = "but for what was changed there since";

/// Whether a line of what an undo did says that some of it is not as it was, which [`Undo::undone`] cannot know.
pub fn fell_short(line: &str) -> bool {
    line.ends_with(BUT_FOR)
}

/// A push whose answer was lost may have landed: origin says.
fn push_and_ask(git: &Git, push: &[&Change]) -> Result<()> {
    let Err(e) = push_back(git, push) else { return Ok(()) };
    let same = |at: &[At], want: fn(&Change) -> &At| push.iter().zip(at).all(|(c, at)| want(c) == at);
    let said = crate::notice::GIT_SAID;
    match on_origin(git, push) {
        Ok(at) if same(&at, |c| &c.before) => Ok(()),
        Ok(at) => {
            let moved = push.iter().zip(&at).filter(|(c, at)| c.after != **at);
            let moved: Vec<&str> = moved.map(|(c, _)| &c.name["refs/remotes/".len()..]).collect();
            match moved[..] {
                [] if crate::stack::MayLand::was_cut(&format!("{e:#}")) => {
                    let why = "nothing here was put back. Origin had not taken this when asked, and may still if it was on its way";
                    Err(crate::stack::MayLand(format!("{why}{said}{e:#}")).into())
                }
                [] => {
                    bail!("origin did not take it back; nothing was undone, and nothing is lost{said}{e:#}")
                }
                [one] => bail!("{one} has moved since; nothing was undone, and nothing is lost{said}{e:#}"),
                _ => bail!(
                    "{} have moved since; nothing was undone, and nothing is lost{said}{e:#}",
                    crate::text::and(&moved)
                ),
            }
        }
        Err(_) => {
            let why = "nothing here was put back, and origin does not say whether it took this";
            Err(crate::stack::MayLand(format!("{why}{said}{e:#}")).into())
        }
    }
}

impl Git {
    /// The first of these that git has no more.
    fn gone_of(&self, ids: &BTreeSet<&str>) -> Result<Option<String>> {
        if ids.is_empty() {
            return Ok(None);
        }
        let asked: String = ids.iter().map(|id| format!("{id}\n")).collect();
        let said = self.run_with_stdin(&args!["cat-file", "--batch-check"], &asked)?;
        Ok(said.lines().find_map(|l| l.strip_suffix(" missing").map(str::to_string)))
    }

    /// Under a ref this keeps what it names: commits, and one tree.
    pub(super) fn held_commit(&self, on: Vec<&str>, tree: Option<&str>, words: &str) -> Result<String> {
        let tree = tree.map_or_else(|| self.empty_tree(), |tree| Ok(tree.to_string()))?;
        let by = format!("{} <{}> 0 +0000", crate::brand::GIT_USER, crate::brand::GIT_EMAIL);
        let mut text = format!("tree {tree}\n");
        let on: BTreeSet<&str> = on.into_iter().collect();
        on.iter().for_each(|id| text.push_str(&format!("parent {id}\n")));
        text.push_str(&format!("author {by}\ncommitter {by}\n\n{words}"));
        let args = ["-c", "core.fsync=all", "hash-object", "-w", "-t", "commit", "--stdin"];
        self.exec_plain(&args, &[], Some(&text)).map(|id| id.trim_end().to_string())
    }

    /// Only the name: the index and the files stay. Said as a checkout says it, so that `git checkout -` works.
    fn set_head(&self, from: &str, to: &str) -> Result<()> {
        let why = not_a_rev(format!("checkout: moving from {} to {}", short_ref(from), short_ref(to)));
        match to.starts_with(HEADS) {
            true => self.run(&args!["symbolic-ref", "-m", why, "HEAD", not_a_rev(to)]),
            false => self.run(&args!["update-ref", "--no-deref", "-m", why, "HEAD", not_a_rev(to)]),
        }
        .map(drop)
    }
}

/// A branch by its name, and a commit by the first of its id.
fn short(at: &str) -> &str {
    match at.strip_prefix(HEADS) {
        Some(branch) => branch,
        None => &at[..at.len().min(7)],
    }
}

/// As git writes it in a reflog: a commit whole.
fn short_ref(at: &str) -> &str {
    at.strip_prefix(HEADS).unwrap_or(at)
}

fn push_back(git: &Git, remote: &[&Change]) -> Result<()> {
    let mut args = args!["push", "--quiet", "--atomic"].to_vec();
    for c in remote {
        let b = &c.name[ORIGIN.len()..];
        let left = c.after.as_deref().unwrap_or("");
        args.push(not_a_rev(format!("--force-with-lease=refs/heads/{b}:{left}")));
    }
    args.push("origin".into());
    for c in remote {
        let b = &c.name[ORIGIN.len()..];
        args.push(not_a_rev(format!("{}:refs/heads/{b}", c.before.as_deref().unwrap_or(""))));
    }
    git.run(&args)?;
    // It follows none there again, or it would look like one that somebody deleted. It may be gone here too.
    for c in remote.iter().filter(|c| c.before.is_none()) {
        git.run(&args!["branch", "--unset-upstream", not_a_rev(&c.name[ORIGIN.len()..])]).ok();
    }
    Ok(())
}

fn title_in(titles: &BTreeMap<String, String>, id: &str) -> String {
    match titles.get(id).filter(|t| !t.is_empty()) {
        Some(title) => crate::text::in_quotes(&crate::text::visible(title)),
        None => "a commit with no title".into(),
    }
}

fn in_rename(renamed: &[(String, String)], name: &str) -> bool {
    name.strip_prefix(HEADS).is_some_and(|b| renamed.iter().any(|(old, new)| b == old || b == new))
}

#[cfg(test)]
mod tests {
    use super::super::journal::Recording;
    use super::*;
    use std::process::Command;

    fn sh(dir: &std::path::Path, args: &[&str]) -> String {
        let out = Command::new("git").args(args).current_dir(dir).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// What a command does, through its git; `sh` is somebody else's.
    fn by(git: &Git, args: &[&'static str]) {
        let args: Vec<_> = args.iter().map(|a| not_a_rev(*a)).collect();
        git.run(&args).unwrap();
    }

    fn repo() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let origin = dir.path().join("origin.git");
        let work = dir.path().join("work");
        sh(dir.path(), &["init", "-q", "--bare", "-b", "main", origin.to_str().unwrap()]);
        sh(dir.path(), &["clone", "-q", origin.to_str().unwrap(), work.to_str().unwrap()]);
        for (k, v) in [("user.name", "t"), ("user.email", "t@t"), ("commit.gpgsign", "false")] {
            sh(&work, &["config", k, v]);
        }
        sh(&work, &["checkout", "-q", "-b", "main"]);
        sh(&work, &["commit", "-q", "--allow-empty", "-m", "one"]);
        sh(&work, &["push", "-q", "origin", "main"]);
        sh(&work, &["checkout", "-q", "-b", "a"]);
        sh(&work, &["commit", "-q", "--allow-empty", "-m", "a1"]);
        sh(&work, &["push", "-q", "origin", "a"]);
        (dir, work)
    }

    #[test]
    fn puts_a_pushed_rewrite_back() {
        let (_d, work) = repo();
        let git = Git::open(&work).unwrap();
        let before = git.tips();
        let old = sh(&work, &["rev-parse", "a"]);
        by(&git, &["commit", "-q", "--amend", "--allow-empty", "-m", "a1 again"]);
        by(&git, &["push", "-q", "-f", "origin", "refs/heads/a"]);
        by(&git, &["branch", "--", "b"]);
        let wrote = git.written_since(&before, &["main".into()]).unwrap();
        assert_eq!(wrote.pushed.len(), 1);
        assert_eq!((wrote.pushed[0].branch.as_str(), wrote.pushed[0].replaced), ("a", 1));
        let undo = wrote.undo.expect("something to undo");
        assert!(undo.pushes());
        undo.apply(&git).unwrap();
        assert_eq!(sh(&work, &["rev-parse", "a"]), old);
        assert_eq!(sh(&work, &["rev-parse", "origin/a"]), old);
        assert_eq!(
            sh(&work, &["ls-remote", "origin", "refs/heads/a"]).split_whitespace().next(),
            Some(old.as_str())
        );
        assert!(sh(&work, &["branch", "--list", "b"]).is_empty());
    }

    #[test]
    fn refuses_when_a_branch_moved_since() {
        let (_d, work) = repo();
        let git = Git::open(&work).unwrap();
        let before = git.tips();
        by(&git, &["commit", "-q", "--allow-empty", "-m", "a2"]);
        let undo = git.written_since(&before, &["main".into()]).unwrap().undo.unwrap();
        sh(&work, &["commit", "-q", "--allow-empty", "-m", "a3"]);
        let e = undo.apply(&git).unwrap_err().to_string();
        assert!(e.contains("moved since"), "{e}");
    }

    #[test]
    fn offers_nothing_over_trunk_on_origin() {
        let (_d, work) = repo();
        let git = Git::open(&work).unwrap();
        let before = git.tips();
        by(&git, &["checkout", "-q", "main"]);
        by(&git, &["commit", "-q", "--allow-empty", "-m", "two"]);
        by(&git, &["push", "-q", "origin", "refs/heads/main"]);
        let wrote = git.written_since(&before, &["main".into()]).unwrap();
        assert!(wrote.stays.iter().any(|t| t.what.contains("moved main on origin")), "{:?}", wrote.stays);
    }

    fn teammate_pushes(d: &tempfile::TempDir) -> String {
        let theirs = d.path().join("theirs");
        sh(d.path(), &["clone", "-q", "-b", "a", d.path().join("origin.git").to_str().unwrap(), "theirs"]);
        sh(
            &theirs,
            &["-c", "user.name=m", "-c", "user.email=m@m", "commit", "-q", "--allow-empty", "-m", "theirs"],
        );
        sh(&theirs, &["push", "-q", "origin", "a"]);
        sh(&theirs, &["rev-parse", "a"])
    }

    fn on_origin(d: &tempfile::TempDir, b: &str) -> String {
        sh(&d.path().join("origin.git"), &["rev-parse", b])
    }

    #[test]
    fn never_takes_a_teammates_push_off_origin() {
        let (d, work) = repo();
        let git = Git::open(&work).unwrap();
        let before = git.tips();
        let old = sh(&work, &["rev-parse", "a"]);
        let theirs = teammate_pushes(&d);
        by(&git, &["fetch", "-q", "origin"]);
        by(&git, &["merge", "-q", "--ff-only", "origin/a"]);
        let wrote = git.written_since(&before, &["main".into()]).unwrap();
        assert!(wrote.pushed.is_empty(), "{:?}", wrote.pushed);
        let undo = wrote.undo.unwrap();
        assert!(!undo.pushes());
        undo.apply(&git).unwrap();
        assert_eq!(sh(&work, &["rev-parse", "a"]), old);
        assert_eq!(on_origin(&d, "a"), theirs);
    }

    #[test]
    fn a_push_over_a_teammate_goes_back_to_their_commit() {
        let (d, work) = repo();
        let git = Git::open(&work).unwrap();
        let before = git.tips();
        let theirs = teammate_pushes(&d);
        by(&git, &["commit", "-q", "--amend", "--allow-empty", "-m", "a1 again"]);
        sh(&work, &["fetch", "-q", "origin"]);
        by(&git, &["push", "-q", "-f", "origin", "refs/heads/a"]);
        let wrote = git.written_since(&before, &["main".into()]).unwrap();
        assert_eq!((wrote.pushed[0].before.as_deref(), wrote.pushed[0].replaced), (Some(theirs.as_str()), 2));
        wrote.undo.unwrap().apply(&git).unwrap();
        assert_eq!(on_origin(&d, "a"), theirs);
    }

    #[test]
    fn a_refused_push_puts_the_branches_here_forward_again() {
        let (d, work) = repo();
        std::fs::write(work.join("f.txt"), "one\n").unwrap();
        sh(&work, &["add", "f.txt"]);
        sh(&work, &["commit", "-q", "-m", "f"]);
        sh(&work, &["push", "-q", "origin", "a"]);
        let git = Git::open(&work).unwrap();
        let before = git.tips();
        std::fs::write(work.join("g.txt"), "two\n").unwrap();
        sh(&work, &["add", "g.txt"]);
        by(&git, &["commit", "-q", "--amend", "-m", "f and g"]);
        by(&git, &["push", "-q", "-f", "origin", "refs/heads/a"]);
        let after = sh(&work, &["rev-parse", "a"]);
        let undo = git.written_since(&before, &["main".into()]).unwrap().undo.unwrap();
        let theirs = teammate_pushes(&d);
        std::fs::write(work.join("f.txt"), "one\nmine\n").unwrap();
        sh(&work, &["add", "f.txt"]);
        std::fs::write(work.join("f.txt"), "one\nmine\nmore\n").unwrap();
        let status = sh(&work, &["status", "--porcelain"]);

        let e = undo.apply(&git).unwrap_err();
        assert!(format!("{e:#}").contains("nothing was undone, and nothing is lost"), "{e:#}");
        assert_eq!(sh(&work, &["rev-parse", "a"]), after);
        assert_eq!(on_origin(&d, "a"), theirs);
        assert_eq!(sh(&work, &["status", "--porcelain"]), status);
        assert_eq!(std::fs::read_to_string(work.join("g.txt")).unwrap(), "two\n");
        assert_eq!(std::fs::read_to_string(work.join("f.txt")).unwrap(), "one\nmine\nmore\n");
        assert_eq!(sh(&work, &["show", ":f.txt"]), "one\nmine");
    }

    #[test]
    fn another_branchs_entry_does_not_stop_it() {
        let (_d, work) = repo();
        let git = Recording::unkept(Git::open(&work).unwrap());
        sh(&work, &["branch", "b", "main"]);
        let before = git.tips();
        crate::stack::track(&git, "a", "main").unwrap();
        let undo = git.written_since(&before, &["main".into()]).unwrap().undo.unwrap();
        crate::stack::track(&git, "b", "main").unwrap();
        undo.apply(&git).unwrap();
        let store = Store::load(&git).unwrap();
        assert!(!store.is_tracked("a") && store.is_tracked("b"));

        let before = git.tips();
        crate::stack::track(&git, "a", "main").unwrap();
        let undo = git.written_since(&before, &["main".into()]).unwrap().undo.unwrap();
        crate::stack::untrack(&git, "a").unwrap();
        assert!(undo.apply(&git).unwrap_err().to_string().contains("moved since"));
    }

    #[test]
    fn what_was_staged_on_one_branch_is_not_staged_on_another() {
        let (_d, work) = repo();
        let git = Git::open(&work).unwrap();
        std::fs::write(work.join("f.txt"), "staged\n").unwrap();
        sh(&work, &["add", "f.txt"]);
        let before = git.tips();
        let made = sh(&work, &["commit-tree", "a^{tree}", "-p", "a", "-m", "restacked"]);
        git.move_branches(&[super::super::Move {
            branch: "a".into(),
            from: sh(&work, &["rev-parse", "a"]),
            to: made,
        }])
        .unwrap();
        let undo = git.written_since(&before, &["main".into()]).unwrap().undo.unwrap();
        sh(&work, &["reset", "-q", "--hard"]);
        sh(&work, &["checkout", "-q", "main"]);
        undo.apply(&git).unwrap();
        assert_eq!(sh(&work, &["rev-parse", "a"]), undo.changes[0].before.clone().unwrap());
        assert_eq!(sh(&work, &["status", "--porcelain"]), "");
    }

    #[test]
    fn what_somebody_stages_in_between_is_not_lost() {
        let (_d, work) = repo();
        let git = Git::open(&work).unwrap();
        let before = git.tips();
        by(&git, &["checkout", "-q", "main"]);
        std::fs::write(work.join("f.txt"), "theirs\n").unwrap();
        sh(&work, &["add", "f.txt"]);
        by(&git, &["checkout", "-q", "a"]);
        by(&git, &["commit", "-q", "-m", "both"]);
        let wrote = git.written_since(&before, &["main".into()]).unwrap();
        assert!(wrote.stays.iter().any(|t| t.what.contains("something else changed")), "{:?}", wrote.stays);
    }

    #[test]
    fn a_conflict_found_in_the_index_leaves_no_way_back() {
        let (_d, work) = repo();
        let git = Git::open(&work).unwrap();
        std::fs::write(work.join("f.txt"), "one\n").unwrap();
        sh(&work, &["add", "f.txt"]);
        sh(&work, &["commit", "-q", "-m", "f"]);
        sh(&work, &["checkout", "-q", "-b", "other"]);
        std::fs::write(work.join("f.txt"), "theirs\n").unwrap();
        sh(&work, &["commit", "-q", "-am", "theirs"]);
        sh(&work, &["checkout", "-q", "a"]);
        std::fs::write(work.join("f.txt"), "ours\n").unwrap();
        sh(&work, &["commit", "-q", "-am", "ours"]);
        let conflict =
            Command::new("git").args(["merge", "-q", "other"]).current_dir(&work).output().unwrap();
        assert!(!conflict.status.success());
        let before = git.tips();
        by(&git, &["merge", "--abort"]);
        let wrote = git.written_since(&before, &["main".into()]).unwrap();
        assert!(
            wrote.stays.iter().any(|t| t.what.contains("a conflict nobody resolved")),
            "{:?}",
            wrote.stays
        );
    }

    #[test]
    fn reading_the_index_takes_no_lock() {
        let (_d, work) = repo();
        let git = Git::open(&work).unwrap();
        std::fs::write(work.join("f.txt"), "staged\n").unwrap();
        sh(&work, &["add", "f.txt"]);
        let lock = work.join(".git/index.lock");
        std::fs::write(&lock, "").unwrap();
        let tree = git.index_tree();
        std::fs::remove_file(&lock).unwrap();
        assert_eq!(tree.unwrap(), sh(&work, &["write-tree"]));
        let copy = work.join(".git").join(crate::brand::ID).join("index");
        assert!(!copy.exists(), "a copy of the index was left behind");
    }
}
