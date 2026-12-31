//! `rename`: a branch under another name, with everything Murdock keeps under the old one — its
//! local pull request (parent, base, title, description), the branches stacked on it, its artifacts
//! and the stack's other notes of it (`docs/stacking-model.md`, decision 15).
//!
//! A branch only this machine has is one `git branch -m` and one write to the store, and `undo`
//! takes it back. A pushed one starts on the host, since no host lets a pull request change the
//! branch it comes from: the new name goes up beside the old one, an open pull request is opened
//! again from it and the old one closed, the pull requests onto the old name are pointed at the new
//! one, and the old name is deleted on origin. The rename here comes last. Every host step is
//! read back before it is taken, so a run that stopped is finished by running it again (decision 32).
//!
//! [`plan`] reads and decides; it writes nothing. [`run`] carries a plan out.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};

use super::deed::{Changed, Deed};
use super::exact::Look;
use super::links::{self, Link};
use super::placed::OnHost;
use super::plan::{Sent, To, news, title};
use super::still::{self, Part};
use super::{Store, shared_branches};
use crate::flow::{Next, Report, Stopped};
use crate::forge::{CreatePr, Forge, PrState, ProviderKind, PullRequest};
use crate::git::journal::{self, Recording};
use crate::git::{Git, TakenOff, twelve};
use crate::progress;
use crate::review::Scope;
use crate::review::library::{Document, Library};
use crate::review::private::Private;
use crate::review::words::{self, Unsent};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub from: String,
    pub to: String,
    /// The commit the branch was at when planned; the run refuses if it moved since.
    pub tip: String,
    /// The branch has a local pull request (it is tracked).
    pub tracked: bool,
    /// Tracked branches stacked on it, whose parent becomes the new name.
    pub children: Vec<String>,
    /// Where origin has the old name and the new one, asked of origin when planned.
    pub origin_from: Option<String>,
    pub origin_to: Option<String>,
    /// The branch's open pull request, which is closed and opened again from the new name.
    pub pr: Option<PullRequest>,
    /// The pull request an earlier run opened from the new name, taken up rather than opened twice.
    pub opened: Option<PullRequest>,
    /// Other open pull requests onto the old name, pointed at the new one.
    pub onto: Vec<PullRequest>,
    /// The host, for what it does and does not keep.
    pub host: Option<ProviderKind>,
    /// An earlier run renamed the branch here and stopped before what is kept under its name moved.
    pub here_done: bool,
    /// The branch ends on origin under the new name, and pulls from it there.
    pub upstream: bool,
    /// The commits it sends that were never pushed, a sentence for what gets them.
    pub news: Vec<String>,
    /// The new title or description that waits for its push, and goes into the new pull request.
    pub words: Option<Unsent>,
    /// What the host is told is one stack afterwards.
    pub link: Option<Link>,
    /// Origin has another branch under the old name, which stays.
    pub another: bool,
}

/// What a plan was decided on. Two plans with one key do the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    tip: String,
    origin_from: Option<String>,
    origin_to: Option<String>,
    /// What it does to pull requests, with how each is now.
    deeds: Vec<Deed>,
    opened: Option<u64>,
    tracked: bool,
    children: Vec<String>,
    here_done: bool,
    news: Vec<String>,
    words: Option<Unsent>,
    link: Option<Link>,
}

impl Plan {
    /// Whether carrying it out writes anything origin or the host keeps.
    pub fn reaches_host(&self) -> bool {
        self.origin_from.is_some() || self.origin_to.is_some() || self.pr.is_some() || !self.onto.is_empty()
    }

    pub fn key(&self) -> Key {
        Key {
            tip: self.tip.clone(),
            origin_from: self.origin_from.clone(),
            origin_to: self.origin_to.clone(),
            deeds: self.deeds(),
            opened: self.opened.as_ref().map(|p| p.id),
            tracked: self.tracked,
            children: self.children.clone(),
            here_done: self.here_done,
            news: self.news.clone(),
            words: self.words.clone(),
            link: self.link.clone(),
        }
    }

    /// Whether origin gets the new name at a commit it does not have it at.
    fn sends(&self) -> bool {
        self.reaches_host() && self.origin_to.as_ref() != Some(&self.tip)
    }

    pub fn deeds(&self) -> Vec<Deed> {
        self.pr.iter().map(|p| self.closes(p)).chain(self.moves()).collect()
    }

    fn closes(&self, pr: &PullRequest) -> Deed {
        Deed::closes(pr, format!("its branch is called {} now", self.to))
    }

    fn moves(&self) -> impl Iterator<Item = Deed> + '_ {
        self.onto.iter().map(|p| Deed::moves(p, &self.to))
    }

    /// The open pull request it closes, which only `--replace-pr` (**Replace #N**) agrees to.
    pub fn replaces(&self) -> Option<&PullRequest> {
        self.pr.as_ref()
    }

    fn of_words(&self) -> Option<String> {
        let words = self.words.as_ref()?;
        Some(match words.goes() {
            Some(what) => format!("The new {what} you wrote here goes into it"),
            None => format!("The new {} you wrote waits here for it", words.what()),
        })
    }

    /// What closing the pull request loses, said before it is agreed to.
    pub fn loss(&self) -> Option<String> {
        let pr = self.pr.as_ref()?;
        let counted = |n: u64, one: &str, many: &str| match n {
            0 => format!("no {many}"),
            1 => format!("1 {one}"),
            n => format!("{n} {many}"),
        };
        let starts = match self.opened.as_ref() {
            Some(new) => format!("#{} has none of them", new.id),
            None => "the new pull request starts with none".to_string(),
        };
        Some(format!(
            "#{} has {} and {}, which stay on it once it is declined; {starts}",
            pr.id,
            counted(pr.approvals, "approval", "approvals"),
            counted(pr.comment_count, "comment", "comments"),
        ))
    }

    /// What the run does, one line a step, in the order it does them.
    pub fn steps(&self) -> Vec<String> {
        let (from, to) = (&self.from, &self.to);
        let mut out = Vec::new();
        match &self.origin_to {
            Some(at) if *at == self.tip => out.push(format!("origin has {to} at {} already", twelve(at))),
            Some(at) => {
                out.push(format!("origin's {to} moves on from {} to {}", twelve(at), twelve(&self.tip)))
            }
            None if self.reaches_host() => out.push(format!("origin gets {to} at {}", twelve(&self.tip))),
            None => {}
        }
        if let Some(pr) = &self.pr {
            match &self.opened {
                Some(new) => out.push(format!("#{} from {to} is taken up in place of #{}", new.id, pr.id)),
                None => {
                    let draft = if pr.draft { " as a draft" } else { "" };
                    out.push(format!(
                        "a new pull request from {to} onto {}{draft}, titled “{}”, with #{}'s description",
                        pr.destination_branch, pr.title, pr.id
                    ));
                }
            }
            let names: Vec<&str> =
                pr.reviewers.iter().filter(|r| r.id.is_some()).map(|r| r.name.as_str()).collect();
            if !names.is_empty() {
                let once = if pr.draft { " once it is marked ready" } else { "" };
                out.push(format!("  its reviewers asked again{once}: {}", names.join(", ")));
            }
        }
        out.extend(self.of_words());
        out.extend(self.news.iter().cloned());
        for p in &self.onto {
            out.push(format!("#{} ({}, by {}) now goes to {to}", p.id, p.source_branch, p.author));
        }
        if let Some(pr) = &self.pr {
            out.push(format!("#{} gets a note where it went, and is declined", pr.id));
        }
        if let Some(at) = &self.origin_from {
            out.push(format!("origin's {from} is deleted, if it is still at {}", twelve(at)));
        }
        if self.here_done {
            out.push(format!("{from} is called {to} here already"));
        } else {
            out.push(format!("{from} is renamed {to} here"));
        }
        if self.upstream {
            out.push(format!("{to} pulls from origin's {to}"));
        }
        if self.tracked {
            out.push(format!("its local pull request, parent and texts move to {to}"));
        }
        for c in &self.children {
            out.push(format!("{c} stays stacked on it, as {to}"));
        }
        out.extend(self.link.as_ref().map(Link::title));
        out
    }

    /// The steps for a person who reads and does not type: by the names the run gives them, so that they fill in.
    pub fn does(&self) -> Vec<String> {
        let (from, to) = (&self.from, &self.to);
        let opens = self.pr.is_some() && self.opened.is_none();
        let moves = self.onto.iter().map(|p| title::retarget(p.id, to));
        self.sends()
            .then(|| title::upload(&[to]))
            .into_iter()
            .chain(opens.then(|| title::reopen(to)))
            .chain(moves)
            .chain(self.pr.iter().map(|p| title::decline(p.id)))
            .chain(self.origin_from.iter().map(|_| title::delete_on_origin(from)))
            .chain((!self.here_done).then(|| title::rename(from, to)))
            .chain(self.link.as_ref().map(Link::title))
            .collect()
    }

    /// What comes of it and what stays, a short sentence each, with no commit.
    pub fn plain(&self) -> Vec<String> {
        let to = &self.to;
        let mut out = Vec::new();
        if let Some(pr) = &self.pr {
            let host = self.host.map_or("the host", |h| h.label());
            out.push(match &self.opened {
                Some(new) => format!("#{} takes the place of #{}.", new.id, pr.id),
                None => format!(
                    "A new{} pull request takes the place of #{}, as {host} cannot change the branch of one. It has the \
                     same title and description.",
                    if pr.draft { " draft" } else { "" },
                    pr.id
                ),
            });
            let names: Vec<&str> =
                pr.reviewers.iter().filter(|r| r.id.is_some()).map(|r| r.name.as_str()).collect();
            if !names.is_empty() {
                let once = if pr.draft { " once it is ready" } else { "" };
                out.push(format!("It asks the same reviewers{once}: {}.", names.join(", ")));
            }
            out.push(self.closes(pr).in_words("with a note that says where it went"));
            out.push(format!("Its builds stay on #{}, and the new one starts without approvals.", pr.id));
            if self.host == Some(ProviderKind::Bitbucket) {
                out.push(format!("Bitbucket cannot open #{} again.", pr.id));
            }
        }
        out.extend(self.of_words().map(|w| format!("{w}.")));
        out.extend(self.news.iter().map(|n| format!("{n}.")));
        out.extend(self.moves().map(|d| d.in_words("")));
        if self.origin_to.as_ref().is_some_and(|at| *at != self.tip) {
            out.push(format!("Origin has a {to} already, and it moves on to what is here."));
        }
        out.extend(self.children.iter().map(|c| format!("{c} stays on top of it.")));
        out
    }

    /// The log of a run as a person is told it: one sentence for what became of the branch and its pull request, and
    /// with no commit. A run that stopped says each thing that it did.
    pub fn told(&self, mut report: Report) -> Report {
        let (from, to) = (&self.from, &self.to);
        let mut opened = self.opened.as_ref().map(|p| format!("#{}", p.id));
        let mut rest = Vec::new();
        for line in std::mem::take(&mut report.done) {
            let onto = self.onto.iter().find(|p| line.starts_with(&format!("#{} (", p.id)));
            if let Some((new, _)) = line.split_once(OPENED) {
                rest.extend(report.stopped.is_some().then(|| format!("Opened {new} from {to}")));
                opened = Some(new.to_string());
            } else if let Some(p) = onto {
                rest.push(format!("#{} now targets {to}", p.id));
            } else if line.starts_with(&format!("origin has {to} at "))
                || line.starts_with(&format!("origin's {to} moved on from "))
            {
                rest.extend(report.stopped.is_some().then(|| format!("Pushed {to}")));
            } else if self.pr.as_ref().is_some_and(|p| line.starts_with(&format!("#{} declined: ", p.id))) {
                let id = self.pr.as_ref().map_or(0, |p| p.id);
                rest.extend(report.stopped.is_some().then(|| format!("Declined #{id}")));
            } else if line == deleted(from) {
                rest.extend(report.stopped.is_some().then(|| format!("Deleted {from} on origin")));
            } else if line != renamed(from, to) && !line.contains(ASKED_ON) {
                rest.push(line);
            }
        }
        if report.stopped.is_none() {
            let place = self.pr.as_ref().zip(opened);
            let place =
                place.map(|(old, new)| format!(": {new} takes the place of #{}, which is declined", old.id));
            rest.insert(0, format!("{}{}", renamed(from, to), place.unwrap_or_default()));
        }
        report.done = rest;
        report
    }

    /// What the host does not keep, for the plan to say before it is agreed to.
    pub fn warnings(&self) -> Vec<String> {
        let Some(pr) = &self.pr else { return vec![] };
        let keeps = match self.host {
            Some(ProviderKind::GitHub) => "GitHub never changes a pull request's head branch",
            Some(ProviderKind::GitLab) => "GitLab changes a merge request's target branch, never its source",
            Some(ProviderKind::Bitbucket) => {
                "Bitbucket changes a pull request's destination, never its source"
            }
            _ => "the host cannot change the branch a pull request comes from",
        };
        let mut out = vec![format!("{keeps}, so #{} cannot follow the rename.", pr.id)];
        out.extend(self.loss().map(|l| format!("{l}.")));
        out.push("Its builds stay on it too.".into());
        if self.host == Some(ProviderKind::Bitbucket) {
            out.push(format!("Bitbucket cannot reopen #{} once it is declined.", pr.id));
        }
        out
    }
}

const OPENED: &str = " opened from ";
const ASKED_ON: &str = "'s reviewers asked on #";

fn renamed(from: &str, to: &str) -> String {
    format!("Renamed {from} to {to}")
}

fn deleted(from: &str) -> String {
    format!("origin's {from} deleted")
}

/// Whether git can keep both names: never when one is a folder of the other.
fn clash(a: &str, b: &str) -> bool {
    a == b
        || a.strip_prefix(b).is_some_and(|r| r.starts_with('/'))
        || b.strip_prefix(a).is_some_and(|r| r.starts_with('/'))
}

/// What a branch's name cannot, that `name` does: every rule of git's for one.
pub fn unfit(name: &str) -> Option<String> {
    let has = |what: &str| name.contains(what);
    let mut parts = name.split('/');
    Some(match () {
        _ if name.is_empty() => "be empty".into(),
        _ if has(" ") => "have spaces".into(),
        _ if name.contains(char::is_control) => "have tabs or line breaks".into(),
        _ if let Some(sign) = name.chars().find(|c| "~^:?*[\\".contains(*c)) => format!("have `{sign}`"),
        _ if has("..") => "have two dots in a row".into(),
        _ if has("@{") => "have `@{`".into(),
        _ if name.starts_with('-') => "start with `-`".into(),
        _ if name.starts_with('/') => "start with `/`".into(),
        _ if name.ends_with('/') => "end with `/`".into(),
        _ if has("//") => "have two `/` in a row".into(),
        _ if name.ends_with('.') => "end with a dot".into(),
        _ if name.starts_with('.') => "start with a dot".into(),
        _ if has("/.") => "have a dot right after `/`".into(),
        _ if name.ends_with(".lock") => "end with `.lock`".into(),
        _ if parts.any(|part| part.ends_with(".lock")) => "have `.lock` before `/`".into(),
        _ if name == "HEAD" => "be `HEAD`".into(),
        _ => return None,
    })
}

/// The list of artifacts kept under `from`'s name, and where it goes under `to`.
fn files(git: &Git, from: &str, to: &str) -> Result<(PathBuf, PathBuf)> {
    Ok((crate::review::kept_files::list_file(git, from)?, crate::review::kept_files::list_file(git, to)?))
}

/// Move what Murdock keeps under `from`'s name to `to`'s.
pub(crate) fn carry_files(git: &Git, from: &str, to: &str) -> Result<()> {
    let (a, b) = files(git, from, to)?;
    if a.exists() && !b.exists() {
        std::fs::rename(&a, &b).with_context(|| format!("moving {} to {}", a.display(), b.display()))?;
    }
    Ok(())
}

/// The store with `from` called `to`: its record, its children's parent, and the notes kept by
/// name. Whether anything changed.
pub fn rename_in(store: &mut Store, from: &str, to: &str) -> bool {
    let before = store.clone();
    if let Some(t) = store.branches.remove(from) {
        store.branches.insert(to.to_string(), t);
    }
    for t in store.branches.values_mut() {
        if t.parent == from {
            t.parent = to.to_string();
        }
        if let Some(there) = t.on_host.as_mut().filter(|there| there.onto == from) {
            there.onto = to.to_string();
        }
        if let Some(n) = t.not_here.as_mut().filter(|n| n.folded == from) {
            n.folded = to.to_string();
        }
    }
    if let Some(at) = store.dismissed.remove(from) {
        store.dismissed.insert(to.to_string(), at);
    }
    if let Some(pr) = store.kept.remove(from) {
        store.kept.insert(to.to_string(), pr);
    }
    if let Some(hop) = &mut store.hop {
        for b in [&mut hop.from, &mut hop.to] {
            if b == from {
                *b = to.to_string();
            }
        }
    }
    if store.opens_onto.as_deref() == Some(from) {
        store.opens_onto = Some(to.to_string());
    }
    *store != before
}

/// What origin has, asked of it now. `None` with no origin; an error when origin cannot be reached.
fn origin_heads(git: &Git) -> Result<Option<HashMap<String, String>>> {
    if !git.has_origin()? {
        return Ok(None);
    }
    Ok(Some(git.all_remote_heads("origin")?))
}

/// What renaming `from` to `to` would do, without writing anything. Origin is asked what it has
/// now, and `forge` about the pull requests of a branch origin has; without one such a branch is
/// refused. A rename that stopped part way is planned from where it stopped.
pub fn plan(git: &Git, forge: Option<&dyn Forge>, from: &str, to: &str) -> Result<Plan> {
    if from == to {
        bail!("{from} is called that already");
    }
    if !git.is_branch_name(to) {
        match unfit(to) {
            Some(why) => bail!("A branch name cannot {why}"),
            None => bail!("git does not take `{to}` as a branch name"),
        }
    }
    if clash(from, to) {
        bail!(
            "{from} and {to} cannot both be branches, one inside the other's name, as they are while the rename runs"
        );
    }
    let store = Store::load(git)?;
    if !git.branch_exists(from) {
        return rest_of(git, &store, from, to);
    }
    if let Some(b) = git.local_branches()?.into_iter().find(|b| b != from && clash(b, to)) {
        match b == to {
            true => bail!("There is a branch called {to} already"),
            false => bail!("There is a branch called {b}, and no other can be called {to} beside it"),
        }
    }
    if shared_branches(git).iter().any(|b| b == from) {
        bail!("{from} is a branch other work lands on; rename it on the host, then here");
    }
    let (a, b) = files(git, from, to)?;
    if b.exists() && a.exists() {
        bail!(
            "{} is kept for an earlier branch called {to}; remove it first, or pick another name",
            b.display()
        );
    }
    let tip = git.rev_parse(from)?;
    let pushed = git.remote_tip("origin", from).is_some()
        || store.get(from).is_some_and(|t| t.upstream.is_some())
        || git.remote_tip("origin", to).is_some();
    let heads = match origin_heads(git) {
        Ok(h) => h.unwrap_or_default(),
        Err(e) if pushed => bail!(
            "origin cannot be asked what it has ({e:#}); {from} was pushed, so it is renamed once it can"
        ),
        Err(_) => HashMap::new(),
    };
    // Another branch of that name on origin is somebody's, and stays there as it is.
    let another = match heads.contains_key(from) {
        true => Look::ask(git, &[from])?.another(from).cloned(),
        false => None,
    };
    let origin_from = heads.get(from).filter(|_| another.is_none()).cloned();
    let origin_to = heads.get(to).cloned();
    if let Some(b) = heads.keys().find(|b| *b != from && *b != to && clash(b, to)) {
        bail!("origin has a branch called {b}, and no other can be called {to} beside it");
    }
    let elsewhere = |at: &str| bail!("origin has a branch {to} already, at {}", twelve(at));
    if let Some(at) = &origin_to
        && !git.is_ancestor(at, &tip)
    {
        return elsewhere(at);
    }
    if let Some(at) = &origin_from
        && !git.is_ancestor(at, &tip)
    {
        bail!("origin's {from} has commits this one does not; `pull {from}` first");
    }
    if origin_from.is_some() {
        let under = store.ancestors(from);
        let all: Vec<&str> = under.iter().map(String::as_str).chain([from]).collect();
        Look::before_moving(git, &all)?.refuse_taken_off(git, &store, from)?;
    }
    let mut plan = Plan {
        from: from.to_string(),
        to: to.to_string(),
        tracked: store.is_tracked(from),
        children: store.children(from),
        upstream: origin_from.is_some() || origin_to.is_some(),
        tip,
        origin_from,
        origin_to,
        pr: None,
        opened: None,
        onto: Vec::new(),
        host: None,
        here_done: false,
        news: Vec::new(),
        words: None,
        link: None,
        another: another.is_some(),
    };
    if !plan.upstream {
        return Ok(plan);
    }
    let forge = forge.with_context(|| format!("origin has {from}, and there is no host to tell"))?;
    plan.host = Some(forge.kind());
    let open = open_prs(forge)?;
    let mine = |branch: &str| -> Result<Option<PullRequest>> {
        let from_it: Vec<&PullRequest> = open.iter().filter(|p| p.is_of(branch)).collect();
        match from_it.as_slice() {
            [] => Ok(None),
            [p] if !p.author_is_me => {
                bail!("#{} from {branch} is {}'s pull request; a rename would close it", p.id, p.author)
            }
            // Read whole: a listed pull request may come without its reviewers or its description's source.
            [p] => Ok(Some(forge.get_pr(p.id)?)),
            many => {
                let ids: Vec<String> = many.iter().map(|p| format!("#{}", p.id)).collect();
                bail!(
                    "{} pull requests are open from {branch}: {}; close all but one first",
                    many.len(),
                    ids.join(", ")
                )
            }
        }
    };
    plan.pr = mine(from)?;
    plan.opened = mine(to)?;
    if let Some(pr) = &plan.pr {
        plan.words = words::planned(git, forge, pr.id)?;
    }
    if let Some(at) = &plan.origin_to
        && *at != plan.tip
    {
        // Moved on since an earlier run put it there: the pull request it opened, or the old name, has it.
        let ours = plan.opened.is_some() || plan.origin_from.as_ref().is_some_and(|f| git.is_ancestor(at, f));
        if !ours {
            return elsewhere(at);
        }
    }
    plan.onto = open.iter().filter(|p| p.destination_branch == from).cloned().collect();
    plan.onto.sort_by_key(|p| p.id);
    if plan.sends() {
        let gets = match (&plan.opened, &plan.pr) {
            (Some(new), _) => To::Pr(new.id),
            (None, Some(_)) => To::New,
            (None, None) => To::Origin(to.to_string()),
        };
        let over = [&plan.origin_from, &plan.origin_to].into_iter().flatten().cloned().collect();
        plan.news = news(git, &store, &[Sent { branch: from, to: gets, over }], None)?;
    }
    let mut renamed = store.clone();
    rename_in(&mut renamed, from, to);
    let into = |p: &PullRequest| p.destination_branch.clone();
    if let Some(into) = plan.opened.as_ref().or(plan.pr.as_ref()).map(into) {
        let replaced = Some((into.as_str(), plan.opened.as_ref()));
        let does = links::Does { from, to, closes: plan.pr.as_ref(), replaced, through: None };
        plan.link = links::after(git, forge, &store, &renamed, &does);
    }
    Ok(plan)
}

/// The open pull requests, asked of the host rather than read from what it said before.
fn open_prs(forge: &dyn Forge) -> Result<Vec<PullRequest>> {
    forge.invalidate_cache();
    Ok(forge.list_open_prs()?.into_iter().filter(|p| p.state == PrState::Open).collect())
}

/// What is left of a rename that stopped after the branch was renamed here: `to` says it was `from`
/// (its reflog), and the stack or the files still know it as `from`.
fn rest_of(git: &Git, store: &Store, from: &str, to: &str) -> Result<Plan> {
    let renamed = git.branch_exists(to) && git.renamed_from(to).as_deref() == Some(from);
    if !renamed {
        bail!("no local branch {from}");
    }
    let left = rename_in(&mut store.clone(), from, to) || files(git, from, to)?.0.exists();
    if !left {
        bail!("{from} is called {to} already");
    }
    let upstream = git.remote_tip("origin", to).is_some();
    Ok(Plan {
        from: from.to_string(),
        to: to.to_string(),
        tip: git.rev_parse(to)?,
        tracked: store.is_tracked(from),
        children: store.children(from),
        origin_from: None,
        origin_to: None,
        pr: None,
        opened: None,
        onto: Vec::new(),
        host: None,
        here_done: true,
        upstream,
        news: Vec::new(),
        words: None,
        link: None,
        // The host's part comes first, and leaves none of mine there.
        another: !upstream && git.remote_tip("origin", from).is_some(),
    })
}

/// Carry a plan out: the host first, then here. `replace` is the person's yes to closing the
/// open pull request; without it a plan that closes one is refused. A step that fails stops the
/// run with what was done; running the rename again finishes it.
pub fn run(git: &Recording, forge: Option<&dyn Forge>, plan: &Plan, replace: bool) -> Result<Report> {
    let (from, to) = (plan.from.as_str(), plan.to.as_str());
    if let Some(pr) = plan.replaces()
        && !replace
    {
        bail!("{from} has #{} open; renaming it replaces #{} (--replace-pr)", pr.id, pr.id);
    }
    let now = self::plan(git, forge, from, to)?;
    if now.key() != plan.key() {
        bail!(Changed(format!("{from} changed since its rename was shown, so nothing was done; look again")));
    }
    // With its text and reviewers as they are now.
    let plan = &now;
    let (mut log, mut opened) = (Vec::new(), None);
    if plan.reaches_host() {
        let forge = forge.context("no host to tell")?;
        match on_host(git, forge, plan, &mut log) {
            Ok(id) => opened = id,
            Err(stop) => return Ok(Report::stopped(log, stop)),
        }
    }
    match here(git, plan, opened) {
        Ok(said) => log.extend(said),
        Err(e) => {
            let at = if git.branch_exists(to) { to } else { from };
            let stop = Stopped::at(at, format!("renaming it here: {e:#}"), Next::Again);
            return Ok(Report::stopped(log, stop));
        }
    }
    log.extend(forge.and_then(|forge| links::told(forge, plan.link.as_ref(), opened)));
    Ok(Report::ok(log))
}

/// The host's part, each step taken only if it is not done already. Answers with the new name's pull request.
fn on_host(
    git: &Recording,
    forge: &dyn Forge,
    plan: &Plan,
    log: &mut Vec<String>,
) -> std::result::Result<Option<u64>, Stopped> {
    let (from, to) = (plan.from.as_str(), plan.to.as_str());
    let left = |what: &str, e: anyhow::Error| Stopped::at(to, format!("{what}: {e:#}"), Next::Again);
    let pushed_to = || {
        let why = format!(
            "someone pushed to {from} on origin since the rename was planned; `pull {from}`, then rename it again"
        );
        Stopped::at(from, why, Next::Again)
    };
    if plan.origin_to.as_deref() != Some(plan.tip.as_str()) {
        let was = plan.origin_to.as_deref();
        progress::run(title::upload(&[to]), || git.put_remote_branch("origin", &plan.tip, to, was))
            .map_err(|e| left(&format!("pushing {to}"), e))?;
        log.push(match was {
            None => format!("origin has {to} at {}", twelve(&plan.tip)),
            Some(at) => format!("origin's {to} moved on from {} to {}", twelve(at), twelve(&plan.tip)),
        });
    }
    if plan.origin_to.is_some() && plan.origin_from.is_none() {
        let before = journal::Told {
            what: format!("a run before this one deleted {from} on origin"),
            by_hand: format!("rename {to} to {from}"),
        };
        journal::tells(&before).map_err(|e| left("writing that down", e))?;
        journal::told(Some(&before));
    }
    if plan.origin_to.as_deref() == Some(plan.tip.as_str()) {
        // Put there by a run whose answer was lost: noted here as a push would have.
        git.note_remote_branch("origin", to, &plan.tip)
            .map_err(|e| left(&format!("noting origin's {to}"), e))?;
    }
    let mut opened = plan.opened.clone();
    if let Some(pr) = &plan.pr
        && opened.is_none()
    {
        let stays = super::told_stays(git, forge, from)
            .map_err(|e| left(&format!("opening a pull request from {to}"), e))?;
        // Copied as it is now: the upload took a while.
        let all = [Part::Onto, Part::Head, Part::Draft, Part::Words, Part::Asks];
        still::read(forge, pr, &all).map_err(|e| {
            let why = format!("{e:#}. No pull request was opened or closed");
            Stopped::at(from, why, Next::Again)
        })?;
        let req = CreatePr {
            source_branch: to.to_string(),
            destination_branch: pr.destination_branch.clone(),
            title: pr.title.clone(),
            description: pr.description_raw.clone().unwrap_or_else(|| pr.description.clone()),
            draft: pr.draft,
            stays,
        };
        let new = progress::run(title::reopen(to), || forge.create_pr(&req))
            .map_err(|e| left(&format!("opening a pull request from {to}"), e))?;
        copied(git, forge, new.id, pr);
        log.push(format!("#{}{OPENED}{to} onto {}", new.id, new.destination_branch));
        opened = Some(new);
    }
    // The old one's reviewers that the new one need not show: they are kept until it is ready, or the host refused them.
    let mut seen_to: Vec<&str> = Vec::new();
    if let (Some(pr), Some(new)) = (&plan.pr, &opened) {
        words::carry(git, forge, pr.id, (new.id, to))
            .map_err(|e| left(&format!("keeping the text that waits for #{}", pr.id), e))?;
        // Whom the new one does not ask yet: a run that stopped may have asked some.
        let ids: Vec<&str> =
            pr.reviewers.iter().filter_map(|r| r.id.as_deref()).filter(|id| !new.asks(id)).collect();
        if !ids.is_empty() && new.draft && forge.kind().tells_on_drafts() {
            // Still the old name here, and kept with it when it moves.
            let here = if plan.here_done { to } else { from };
            let new = PullRequest { source_branch: here.into(), ..new.clone() };
            super::asked::change(Some(git), forge, &new, &ids, &[])
                .map_err(|e| left(&format!("keeping #{}'s reviewers for #{}", pr.id, new.id), e))?;
            seen_to.extend(ids);
        } else if !ids.is_empty() {
            let done = forge
                .ask(new, &ids)
                .map_err(|e| left(&format!("asking #{}'s reviewers on #{}", pr.id, new.id), e))?;
            seen_to.extend(&ids);
            if ids.iter().any(|id| done.pr.asks(id)) {
                log.push(format!("#{}{ASKED_ON}{}", pr.id, new.id));
            }
            let name =
                |id: &str| pr.reviewers.iter().find(|r| r.id.as_deref() == Some(id)).map(|r| r.name.as_str());
            log.extend(super::asked::says(&done.unasked, name));
        }
    }
    for moves in plan.moves() {
        let id = moves.pr;
        moves.run(forge, None).map_err(|e| left(&format!("pointing #{id} at {to}"), e))?;
        log.push(format!("#{id} ({}) now goes to {to}", moves.branch));
    }
    if let (Some(pr), Some(new)) = (&plan.pr, &opened) {
        let body = note(to, new.id);
        let said = |forge: &dyn Forge| -> Result<bool> {
            forge.invalidate_pr(pr.id);
            Ok(forge.comments(pr.id)?.iter().any(|c| c.author_is_me && c.body.contains(&body)))
        };
        let closing = |e: anyhow::Error| left(&format!("closing #{}", pr.id), e);
        let said = said(forge).map_err(closing)?;
        let new_now = words::now(forge, new.id).map_err(closing)?;
        let heads = git
            .remote_heads("origin", &[from, to])
            .map_err(|e| left(&format!("asking origin for {from} and {to}"), e))?;
        // One that somebody deleted since is what this does too.
        if heads.get(from).is_some_and(|at| Some(at) != plan.origin_from.as_ref()) {
            return Err(pushed_to());
        }
        if heads.get(to) != Some(&plan.tip) {
            let why = format!(
                "someone changed {to} on origin while this ran, so #{} is still open; `git pull origin {to}` into {from}, \
                 then rename it again",
                pr.id
            );
            return Err(Stopped::at(from, why, Next::Again));
        }
        // Last, as this is the one that closes.
        let old = words::now(forge, pr.id).map_err(closing)?;
        // Origin was asked before, and somebody may have pushed since.
        if old.state == PrState::Open
            && old.source_commit.is_some()
            && !old.is_at(plan.origin_from.as_deref())
        {
            return Err(pushed_to());
        }
        let lacks = lacks(&old, &new_now, copy_of(git, forge, new.id, pr), &seen_to);
        if old.state == PrState::Open && !lacks.is_empty() {
            let why = format!(
                "#{} and #{} are not alike: {}. Both are open. Make #{} like #{} and rename it again, or decline #{} \
                 yourself",
                pr.id,
                new.id,
                crate::text::and(&lacks),
                new.id,
                pr.id,
                pr.id
            );
            return Err(Stopped::at(from, why, Next::ByHand));
        }
        let was = plan.closes(pr).run_on(forge, &old, (!said).then_some(&body)).map_err(closing)?;
        if was == Some(PrState::Merged) {
            let why = format!(
                "#{} merged while this ran, so #{} has nothing left to merge; close it",
                pr.id, new.id
            );
            return Err(Stopped::at(from, why, Next::ByHand));
        }
        log.push(format!("#{} declined: {body}", pr.id));
    }
    // Only now: until the old one is closed the two are held against each other.
    if let Some(new) = &opened {
        log.extend(words::send_along(git, forge, new.id).into_iter().flat_map(|w| w.lines()));
    }
    if let Some(at) = &plan.origin_from {
        // Asked again just before the old name goes, which would close what is open from it or onto it.
        let since = open_prs(forge).map_err(|e| left(&format!("asking the host what goes to {from}"), e))?;
        let uses = |p: &&PullRequest| p.destination_branch == from || p.is_of(from);
        if let Some(p) = since.iter().find(uses) {
            return Err(Stopped::at(
                from,
                format!(
                    "#{} ({}, by {}) was opened since the rename was shown and needs {from}; rename it again to see what becomes of it",
                    p.id, p.source_branch, p.author
                ),
                Next::Again,
            ));
        }
        let went =
            progress::run(title::delete_on_origin(from), || git.delete_remote_branch("origin", from, at));
        match went.err().map(|e| git.became_of(e, ("origin", from, at))) {
            None | Some(TakenOff::Gone) => {}
            Some(TakenOff::Moved) => return Err(pushed_to()),
            Some(TakenOff::Refused(e) | TakenOff::NotKnown(e)) => {
                return Err(left(&format!("deleting {from} on origin"), e));
            }
        }
        log.push(deleted(from));
    }
    Ok(opened.map(|p| p.id))
}

/// What an earlier pull request said as a rename opened this one in its place. What it still says of that was copied,
/// so what this one says otherwise is a later edit of this one.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Copied {
    of: u64,
    onto: String,
    draft: bool,
    title: String,
    description: String,
}

impl Document for Copied {
    const DIR: &'static str = "copied-pull-requests";
    fn parse(text: &str) -> Result<Self> {
        Ok(serde_json::from_str(text)?)
    }
}

impl Private for Copied {
    fn join(&mut self, older: Self) {
        if self.of == 0 {
            *self = older;
        }
    }
    fn texts(&mut self) -> Vec<&mut String> {
        Vec::new()
    }
}

fn copies(git: &Git, forge: &dyn Forge) -> Library<Copied> {
    Library::of(git.git_common_dir(), &forge.owner())
}

/// Where this cannot be kept, a run that finishes the rename wants the two alike.
fn copied(git: &Git, forge: &dyn Forge, new: u64, old: &PullRequest) {
    let doc = Copied {
        of: old.id,
        onto: old.destination_branch.clone(),
        draft: old.draft,
        title: old.title.clone(),
        description: old.written().to_string(),
    };
    if let Err(e) = copies(git, forge).save(&Scope::PullRequest(new), &doc) {
        tracing::warn!(target: "murdock::stack", "what #{new} was opened with is not kept: {e:#}");
    }
}

/// `old` as it was when `new` was opened from it.
fn copy_of(git: &Git, forge: &dyn Forge, new: u64, old: &PullRequest) -> Option<PullRequest> {
    let kept = copies(git, forge).load(&Scope::PullRequest(new)).ok().flatten().filter(|c| c.of == old.id)?;
    let Copied { onto: destination_branch, draft, title, description, .. } = kept;
    Some(PullRequest { destination_branch, draft, title, description, description_raw: None, ..old.clone() })
}

/// What of `old` the one opened in its place does not have, so that closing it would lose that.
fn lacks(
    old: &PullRequest,
    new: &PullRequest,
    copy: Option<PullRequest>,
    seen_to: &[&str],
) -> Vec<&'static str> {
    let differs = |from: &PullRequest| -> Vec<_> {
        [Part::Onto, Part::Draft, Part::Words].into_iter().flat_map(|part| part.other(old, from)).collect()
    };
    let mut all = differs(new);
    if let Some(copy) = copy {
        let since = differs(&copy);
        all.retain(|what| since.contains(what));
    }
    let asks = |id: &str| new.asks(id) || seen_to.contains(&id);
    let mut asked = old.reviewers.iter().filter_map(|r| r.id.as_deref());
    all.extend((!asked.all(asks)).then_some("whom it asks to review it"));
    all
}

/// The note the old pull request gets, found again by a run that finishes the rename.
fn note(to: &str, new: u64) -> String {
    format!("The branch is called {to} now; this continues in #{new}.")
}

/// The rename here: the branch, the store and the files kept under its name. Each part is left
/// as it is when it was done before, so a run that stopped here is finished by the next.
fn here(git: &Git, plan: &Plan, opened: Option<u64>) -> Result<Vec<String>> {
    let (from, to) = (plan.from.as_str(), plan.to.as_str());
    let mut said = Vec::new();
    if !plan.here_done {
        progress::run(title::rename(from, to), || git.rename_branch(from, to))?;
        said.push(renamed(from, to));
    }
    if plan.another {
        git.follow_nothing(to)?;
    }
    let mut store = Store::load(git)?;
    let mut changed = rename_in(&mut store, from, to);
    if let Some(t) = store.branches.get_mut(to) {
        let was = t.clone();
        match plan.upstream {
            true => t.in_sync(to, &plan.tip),
            false => t.forget_origin(),
        }
        if plan.another {
            // Of the pull request that merged, which is not one of the new name.
            (t.on_host, t.pushed) = (None, Vec::new());
        }
        changed |= *t != was;
        // The new one goes where the old one went, and what was known of that holds for it.
        if let Some((id, pr)) = opened.zip(plan.pr.as_ref()) {
            let known = t.on_host.take().filter(|there| there.pr == pr.id).map(|there| there.onto);
            let level = (t.parent == pr.destination_branch).then(|| t.parent.clone());
            t.on_host = known.or(level).map(|onto| OnHost { pr: id, onto });
            changed = true;
        }
    }
    if changed {
        store.save(git, &format!("rename {from} to {to}"))?;
    }
    carry_files(git, from, to)?;
    if plan.upstream {
        git.set_upstream_to(to, "origin")?;
    }
    Ok(said)
}

#[cfg(test)]
mod tests {
    use super::clash;

    #[test]
    fn a_name_clashes_with_its_folder_and_never_with_a_longer_word() {
        assert!(clash("feat", "feat/x"));
        assert!(clash("feat/x", "feat"));
        assert!(clash("a", "a"));
        assert!(!clash("feat", "feature"));
        assert!(!clash("feat/x", "feat/y"));
    }
}
