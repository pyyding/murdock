use anyhow::{Context, Result};

use super::asked::{Asks, Does, Stays};
use super::placed::{self, Followed, OnHost, Question};
use super::pull::{self, Pulls, Take, Way};
use super::{Back, BranchStatus, Intent, Opens, links, said};
use super::{
    Held, Onto, Store, guard_rebase, guard_worktree, missing_destinations, parent_tip, pr_of, stale_in,
    unopened_parent,
};
use crate::forge::{Forge, PrState, ProviderKind, PullRequest};
use crate::git::{Commit, Git};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub steps: Vec<String>,
    pub notes: Vec<String>,
    pub blocked: Option<String>,
    /// What a person has to answer first, where that is what blocks it.
    pub question: Option<Question>,
    /// Whom the pull requests it opens ask, and what it puts back. The push keeps to both.
    pub asks: Asks,
    /// Where the branches it acts on stood when it was made. What runs it takes this, so it runs what
    /// was shown or nothing.
    pub pin: Option<Pin>,
    /// Whether it brings a branch up to date with where it goes, and whether what it pushes replaces what origin has.
    pub moves: bool,
    pub forces: bool,
    /// Of a stack's push: it opens pull requests and sends my own, and points, puts back and links nothing else.
    pub adds: bool,
    /// Origin did not say what it has, so what a push would replace there is not known.
    pub unheard: bool,
    /// What git is set to tell the host with every push (`push.pushOption`), as it can open and change things there.
    pub options: Vec<String>,
    /// Of a pull: what becomes of commits here that were never sent, which a person may pick.
    pub keeps: Option<Keeps>,
}

/// What a pull does with commits of mine that were never sent, and the other way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Keeps {
    /// None where nobody can say but the person, who has not yet.
    pub take: Option<Take>,
    mine: usize,
    /// Origin has nothing that is not here, so there is one way to pull.
    alone: bool,
    /// Mine go on top of theirs, and not the other way round.
    on_top: bool,
    /// Origin's is another branch of that name, so a new name for mine is offered before both.
    pub renames: bool,
}

impl Keeps {
    pub fn ways(&self) -> &'static [Take] {
        if self.alone { &[] } else { &[Take::Theirs, Take::Both] }
    }

    pub fn label(&self, take: Take) -> String {
        let mine = format!("my {} commit{}", self.mine, crate::text::plural(self.mine));
        match (take, self.on_top) {
            (Take::Theirs, _) => "Only theirs".into(),
            (Take::Both, _) if self.mine == 0 => "Theirs, without what I dropped".into(),
            (Take::Both, true) => format!("Theirs, and {mine} on top"),
            (Take::Both, false) => format!("Theirs, and {mine}"),
        }
    }
}

/// Where a stack's branches stand, here and on origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    branch: String,
    parent: Option<String>,
    stood: Vec<Stood>,
    /// Where a branch whose parent is gone goes, as it was shown.
    puts: Option<super::ParentGone>,
    /// And its pull request, which goes there too.
    goes: Option<super::WentTo>,
    /// What the host said that the record may not have yet.
    followed: Vec<Followed>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Stood {
    branch: String,
    here: Option<String>,
    on_origin: Option<String>,
    /// The title or description that waits for its push.
    words: Option<String>,
}

/// Something a plan acts on moved since it was made, so it was not run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moved;

impl std::fmt::Display for Moved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "a branch, its pull request or its new text changed since this was planned, so nothing was done; look again",
        )
    }
}

impl std::error::Error for Moved {}

/// `what` a person saw. With none nobody saw anything, and nothing runs.
pub fn shown<T>(what: Option<T>) -> Result<T> {
    what.context("nobody was shown what this does, so nothing was done; look again")
}

impl Stood {
    fn of(git: &Git, branch: String) -> Stood {
        Stood {
            here: git.branch_exists(&branch).then(|| git.rev_parse(&branch).ok()).flatten(),
            on_origin: git.remote_tip("origin", &branch),
            words: crate::review::words::mark(git, &branch),
            branch,
        }
    }
}

impl Pin {
    /// Of `branch` and all it is stacked with. `parent` is the one it gets where it has none yet.
    pub fn of(git: &Git, branch: &str, parent: Option<&str>) -> Result<Pin> {
        Self::by(git, &Store::load(git)?, branch, parent)
    }

    /// The same by `store`, which has what the host said since.
    fn by(git: &Git, store: &Store, branch: &str, parent: Option<&str>) -> Result<Pin> {
        let mut names = store.descendants(branch);
        names.push(branch.to_string());
        let under = store.get(branch).map(|t| t.parent.as_str()).or(parent);
        for b in under.into_iter().map(str::to_string).chain(under.map_or(Vec::new(), |p| store.ancestors(p)))
        {
            names.extend(store.get(&b).map(|t| t.parent.clone()));
            names.push(b);
        }
        names.sort();
        names.dedup();
        let stood = names.into_iter().map(|b| Stood::of(git, b)).collect();
        Ok(Pin {
            branch: branch.to_string(),
            parent: parent.map(str::to_string),
            stood,
            puts: None,
            goes: None,
            followed: Vec::new(),
        })
    }

    fn putting(mut self, git: &Git, gone: super::ParentGone) -> Pin {
        if !self.stood.iter().any(|s| s.branch == gone.onto) {
            self.stood.push(Stood::of(git, gone.onto.clone()));
        }
        Pin { puts: Some(gone), ..self }
    }

    pub(crate) fn puts(&self) -> Option<&super::ParentGone> {
        self.puts.as_ref()
    }

    pub(crate) fn goes(&self) -> Option<&super::WentTo> {
        self.goes.as_ref()
    }

    /// Whether each branch both are of stood where it stands in `now`.
    pub(crate) fn agrees(&self, now: &Pin) -> bool {
        let was = |s: &Stood| self.stood.iter().find(|w| w.branch == s.branch).is_none_or(|w| w == s);
        now.stood.iter().all(was)
    }

    pub fn check(&self, git: &Git) -> Result<()> {
        let mut store = Store::load(git)?;
        self.followed.iter().for_each(|f| f.told(&mut store));
        let now = Pin::by(git, &store, &self.branch, self.parent.as_deref())?;
        let now = Pin { followed: self.followed.clone(), goes: self.goes.clone(), ..now };
        let now = match &self.puts {
            Some(gone) => now.putting(git, gone.clone()),
            None => now,
        };
        match now == *self {
            true => Ok(()),
            false => Err(Moved.into()),
        }
    }

    /// Where `branch` was here.
    pub fn here(&self, branch: &str) -> Option<&String> {
        self.stood.iter().find(|s| s.branch == branch)?.here.as_ref()
    }

    /// Where origin had `branch`.
    pub fn on_origin(&self, branch: &str) -> Option<&str> {
        self.stood.iter().find(|s| s.branch == branch)?.on_origin.as_deref()
    }

    pub fn said(&self) -> impl Iterator<Item = String> + '_ {
        let at = |tip: &Option<String>| tip.clone().unwrap_or_default();
        self.stood.iter().map(move |s| {
            let words = s.words.as_ref().map(|w| format!(" {w}")).unwrap_or_default();
            format!("{} {} {}{words}", s.branch, at(&s.here), at(&s.on_origin))
        })
    }
}

impl Plan {
    /// Its notes, and whom each pull request it opens asks, as a draft or not.
    pub fn says(&self, draft: bool) -> Vec<String> {
        let asks = self.asks.iter().filter_map(|(branch, a)| a.note(branch, draft));
        self.notes.iter().cloned().chain(asks).collect()
    }

    /// Where the branches stood in it, which what runs it is held to. An error with why, where nothing was planned.
    pub fn shown(&self) -> Result<&Pin> {
        match &self.blocked {
            Some(why) => Err(anyhow::anyhow!("{why}")),
            None => shown(self.pin.as_ref()),
        }
    }

    pub(super) fn blocked(reason: impl Into<String>) -> Self {
        Self { blocked: Some(reason.into()), ..Self::default() }
    }

    pub(super) fn or_blocked(made: Result<Plan>) -> Result<Plan> {
        Ok(made.unwrap_or_else(|e| {
            let question = e.downcast_ref::<Question>().cloned();
            Plan { question, ..Plan::blocked(format!("{e:#}")) }
        }))
    }

    /// `made`, held to where `branch` and its stack stood before it was read.
    fn pinned(
        git: &Git,
        (branch, parent): (&str, Option<&str>),
        made: impl FnOnce() -> Result<Plan>,
    ) -> Result<Plan> {
        let pin = Pin::of(git, branch, parent);
        Plan::or_blocked(pin.and_then(|pin| Ok(Plan { pin: Some(pin), ..made()? })))
    }

    /// The same of what the record says once `branch` and its stack sit where the host has their pull requests, which
    /// the plan says first and the run writes down.
    fn placed(
        git: &Git,
        (branch, parent): (&str, Option<&str>),
        hears: impl FnOnce(&mut Store) -> Result<Vec<Followed>>,
        made: impl FnOnce(Store) -> Result<Plan>,
    ) -> Result<Plan> {
        Plan::or_blocked((|| {
            let mut store = Store::load(git)?;
            let followed = hears(&mut store)?;
            let pin = Pin::by(git, &store, branch, parent)?;
            let mut plan = made(store)?;
            plan.notes.splice(0..0, followed.iter().map(Followed::to_string));
            Ok(Plan { pin: Some(Pin { followed, ..pin }), ..plan })
        })())
    }
}

pub mod title {
    use crate::stack::pull::Way;

    pub fn rebase(branch: &str, onto: &str) -> String {
        format!("Rebase {branch} onto {onto}")
    }

    /// The same where `onto` is no branch of a stack.
    pub fn replay(branch: &str, onto: &str) -> String {
        format!("Replay the commits from {branch} on top of {onto}")
    }

    pub fn merge_in(branch: &str, onto: &str) -> String {
        format!("Merge {onto} into {branch} with a merge commit")
    }

    pub fn upload(branches: &[&str]) -> String {
        format!("Push {} to origin", branches.join(", "))
    }

    /// One push: `forced` replace what origin has of them.
    pub fn upload_as(plain: &[&str], forced: &[&str]) -> String {
        let (plain_, forced_) = (crate::text::and(plain), crate::text::and(forced));
        match (plain, forced) {
            (_, []) => format!("Push {plain_} to origin"),
            ([], _) => format!("Force push {forced_} to origin"),
            _ => format!("Force push {forced_} to origin, and push {plain_}"),
        }
    }

    pub fn opens_as(branch: &str, title: &str) -> String {
        format!("{branch} opens as “{title}”")
    }

    pub fn open_pr(branch: &str, destination: &str) -> String {
        format!("Open the pull request from {branch} onto {destination}")
    }

    /// The same again under another branch's name.
    pub fn reopen(branch: &str) -> String {
        format!("Open the pull request from {branch}")
    }

    pub fn delete_on_origin(branch: &str) -> String {
        format!("Delete {branch} on origin")
    }

    pub fn rename(from: &str, to: &str) -> String {
        format!("Rename {from} to {to}")
    }

    pub fn wait_builds(id: u64) -> String {
        format!("Wait for #{id}'s builds")
    }

    pub fn carry(id: u64) -> String {
        format!("#{id}: files unchanged from the build that passed")
    }

    pub fn unskip(id: u64) -> String {
        format!("#{id}: push again to build")
    }

    pub fn retarget(id: u64, destination: &str) -> String {
        format!("Point #{id} at {destination}")
    }

    /// `what`: "description", or "title and description".
    pub fn words(id: u64, what: &str) -> String {
        format!("Update the {what} of #{id}")
    }

    pub fn link(prs: &[String]) -> String {
        let prs: Vec<&str> = prs.iter().map(String::as_str).collect();
        format!("Link {} as one stack", crate::text::and(&prs))
    }

    pub fn checkout(branch: &str) -> String {
        format!("Check out {branch}")
    }

    pub fn fetch(branch: &str) -> String {
        format!("Fetch origin/{branch}")
    }

    pub fn delete_branch(branch: &str) -> String {
        format!("Delete the branch {branch}")
    }

    pub fn decline(id: u64) -> String {
        format!("Decline #{id}")
    }

    pub fn track(branch: &str, parent: &str) -> String {
        format!("Stack {branch} on {parent}")
    }

    pub fn fast_forward(branch: &str) -> String {
        format!("Fast-forward {branch} from origin")
    }

    pub fn push_plain(branch: &str) -> String {
        format!("Push {branch} to origin, fast-forward only")
    }

    pub fn push_over(branch: &str) -> String {
        format!("Push {branch} over origin/{branch}")
    }

    /// `gone`: how many commits that origin had and lost go from here.
    pub fn pull(branch: &str, came: &[crate::git::Commit], gone: usize) -> String {
        if came.is_empty() {
            let s = crate::text::plural(gone);
            return format!("Take {gone} commit{s} that origin has no more off {branch}");
        }
        crate::text::capital(&format!("{} into {branch}", super::super::said::gets(came, gone)))
    }

    pub(in crate::stack) fn both(branch: &str, way: Way, commits: usize) -> String {
        let mine = format!("my {commits} commit{}", crate::text::plural(commits));
        match way {
            _ if commits == 0 => format!("Keep out what I dropped from {branch}"),
            Way::MineOnTop => format!("Put {mine} on top"),
            Way::TheirsOnTop => format!("Keep {mine} under theirs, as {branch} was rewritten here"),
        }
    }

    pub fn merge_pr(id: u64, onto: &str) -> String {
        format!("Merge #{id} into {onto}")
    }

    pub fn remove_worktree(path: &std::path::Path) -> String {
        format!("Remove the worktree at {}", path.display())
    }

    pub fn fold(branch: &str, parent: &str) -> String {
        format!("Fold {branch} into {parent}")
    }

    pub fn close_folded(id: u64) -> String {
        format!("Tell #{id} where its code went, and decline it")
    }

    pub fn read_prs() -> String {
        "Read the pull requests on the host".into()
    }
}

/// What goes for good with the worktree at `path`.
pub(super) fn goes_with(path: &std::path::Path) -> Result<Option<String>> {
    const SHOWN: usize = 6;
    let mut ignored = Git::ignored_in(path)?;
    if ignored.is_empty() {
        return Ok(None);
    }
    let more = ignored.len().saturating_sub(SHOWN);
    ignored.truncate(SHOWN);
    if more > 0 {
        ignored.push(format!("{more} more"));
    }
    Ok(Some(format!(
        "Files git ignores in {} go with it, and nothing brings them back: {}",
        path.display(),
        ignored.join(", ")
    )))
}

/// A branch a restack moves, from where and where to.
struct Rebase {
    branch: String,
    parent: String,
    base: String,
    onto: Onto,
    /// The branch a fold puts into it.
    folds_in: Option<String>,
    /// It is not moved: what is under it is what its base has, whatever its parent got since.
    stays: bool,
    /// `parent` is a branch of the stack, and not where that goes.
    stacked: bool,
}

impl Rebase {
    /// The branch that has all it brings.
    fn head(&self) -> &str {
        self.folds_in.as_deref().unwrap_or(&self.branch)
    }

    fn step(&self) -> String {
        match self.stacked {
            true => title::rebase(&self.branch, &self.onto.name),
            false => title::replay(&self.branch, &self.parent),
        }
    }
}

/// What a restack of `order` moves without those that `stays` says stay, and with it what each lets go of for good: every
/// plan that restacks gets its moves here, and so cannot leave that out. `first`: the lowest, where the plan made it.
fn rebases(
    git: &Git,
    forge: &dyn Forge,
    store: &Store,
    first: Option<Rebase>,
    order: &[String],
    stays: impl Fn(&str) -> bool,
) -> Result<(Vec<Rebase>, Vec<String>)> {
    let goes = |r: &Rebase| r.onto.tip != r.base && !git.is_ancestor(&r.onto.tip, &r.branch);
    let mut moved: Vec<String> = first.iter().filter(|r| goes(r)).map(|r| r.branch.clone()).collect();
    let mut out: Vec<Rebase> = first.into_iter().filter(|r| r.onto.tip != r.base).collect();
    for b in order {
        let Some(t) = store.get(b) else { continue };
        if !super::gone::there(git, &t.parent) {
            continue;
        }
        let mut onto = parent_tip(git, &t.parent)?;
        let with_parent = moved.contains(&t.parent);
        if with_parent {
            onto.name = t.parent.clone();
        } else if onto.tip == t.base {
            continue;
        }
        if with_parent || !super::exact::sits_on(git, store, b, b, &onto.tip) {
            moved.push(b.clone());
        }
        let (branch, parent, base) = (b.clone(), t.parent.clone(), t.base.clone());
        let stacked = store.is_tracked(&parent);
        out.push(Rebase { branch, parent, base, onto, folds_in: None, stays: false, stacked });
    }
    out.retain(|r| !stays(&r.branch));
    let of: Vec<String> = changed(git, &out).into_iter().map(str::to_string).collect();
    let drops = super::alone::drops(git, forge, store, &of)?;
    Ok((out, drops))
}

const SUBJECTS: usize = 3;
pub(super) const DURING: &str = " during the merge";

fn named(subjects: &[String]) -> String {
    let n = subjects.len();
    let mut said = subjects[..n.min(SUBJECTS)].join(" · ");
    if n > SUBJECTS {
        said.push_str(&format!(" · and {} more", n - SUBJECTS));
    }
    said
}

pub(super) fn origin_has(branch: &str, commits: &[String]) -> String {
    let (n, s) = (commits.len(), crate::text::plural(commits.len()));
    format!("origin/{branch} has {n} commit{s} {branch} here does not: {}", named(commits))
}

/// What `branch` got here since a merge was shown.
pub(super) fn made_since(branch: &str, commits: &[String], sent: bool) -> String {
    let quoted: Vec<String> = commits.iter().map(|c| crate::text::in_quotes(c)).collect();
    let (what, still) = match &quoted[..] {
        [one] => (format!("{one} was committed to {branch}{DURING}"), "It is still here and was"),
        all => {
            let n = all.len();
            (
                format!("{n} commits were made on {branch}{DURING}: {}", named(all)),
                "They are still here and were",
            )
        }
    };
    if sent { what } else { format!("{what}. {still} not pushed") }
}

/// `maybe`: nothing says whether somebody did.
pub(super) fn taken_off(branch: &str, commits: &[Commit], maybe: bool) -> String {
    let (n, s) = (commits.len(), crate::text::plural(commits.len()));
    format!(
        "somebody {} {n} commit{s} off origin/{branch} that {branch} here still has: {}",
        if maybe { "may have taken" } else { "took" },
        named(&super::ids(commits))
    )
}

/// What to do about [`taken_off`].
pub(super) fn put_back_or_drop(branches: &[&str]) -> String {
    let b = branches.join(", ");
    format!("Push {b} to put back what was taken off, which asks first, or pull it to take that off here too")
}

/// The same where its pull request is somebody else's: what they took off is theirs to put back.
pub(super) fn drop_too(branches: &[&str]) -> String {
    format!("Pull {} first, which takes that off here too", branches.join(", "))
}

/// What to do about one that somebody deleted on origin.
pub(super) fn send_again_or_delete(branches: &[&str]) -> String {
    let b = branches.join(", ");
    format!(
        "Push {b} to put it back there, which asks first, or delete it here once no pull request is open from it"
    )
}

/// The same of what is dropped here as well, and is on what the branch goes onto.
pub(super) fn brought_back(branch: &str, by: &str, commits: &[Commit]) -> String {
    let (n, s) = (commits.len(), crate::text::plural(commits.len()));
    format!(
        "somebody took {n} commit{s} off origin/{branch}, and {by}, which it sits on, would bring it back: {}",
        named(&super::ids(commits))
    )
}

/// What a push would find on origin, or by what was last heard of it where it cannot be asked.
fn look_for_push(git: &Git, forge: Option<&dyn Forge>, names: &[&str]) -> Result<super::Look> {
    let mut look = super::Look::ask(git, names).or_else(|_| super::Look::known(git, names))?;
    super::spare_merged(git, forge, &mut look)?;
    Ok(look)
}

/// The same for a push of `branch` over what origin has.
fn look_over(git: &Git, forge: Option<&dyn Forge>, branch: &str) -> Result<super::Look> {
    let mut look = look_for_push(git, forge, &[branch])?;
    look.over = true;
    Ok(look)
}

/// What a push of `branch` over origin asks about first.
pub fn back_by(git: &Git, forge: Option<&dyn Forge>, branch: &str) -> Result<Vec<Back>> {
    look_over(git, forge, branch)?.puts_back(git, &Store::load(git)?, &[branch])
}

/// A push of one branch as it is, which says what it asks about.
fn plain(git: &Git, store: &Store, look: &super::Look, branch: &str, steps: Vec<String>) -> Result<Plan> {
    let mut asks = Asks::default();
    asks.puts_back = look.puts_back(git, store, &[branch])?;
    let mut notes: Vec<String> = asks.puts_back.iter().map(Back::to_string).collect();
    let options = if look.sends(branch) { git.push_options()? } else { Vec::new() };
    notes.extend(options_note(&options));
    Ok(Plan { steps, notes, asks, options, ..Plan::default() })
}

/// Whether a note of a push is of what it asks about first, or of somebody else's pull request that it changes.
pub fn asks_first(note: &str) -> bool {
    note.starts_with("Puts ") || note.contains("'s open #")
}

/// What comes under each branch that goes onto origin's copy of its parent, which is not what the page
/// of the parent here shows: every commit from where it sat to where it goes.
fn ahead_notes(git: &Git, rebased: &[Rebase]) -> Vec<String> {
    let onto_origins = rebased.iter().filter(|r| r.onto.name != r.parent);
    let said = onto_origins.filter_map(|r| {
        let new = git.subjects(&r.base, &r.onto.tip).unwrap_or_default();
        let (n, s) = (new.len(), crate::text::plural(new.len()));
        (n > 0).then(|| format!("{} gets {n} commit{s} from {}: {}", r.branch, r.onto.name, named(&new)))
    });
    said.collect()
}

/// Commits that a push shows on the host for the first time, and how to keep them off it.
struct First {
    branch: String,
    said: String,
    keep: Option<String>,
}

impl First {
    fn note(self) -> String {
        self.keep.map_or(self.said.clone(), |keep| format!("{}. {keep}", self.said))
    }
}

/// What a push brings commits to, as a sentence names it.
#[derive(Debug, Clone)]
pub(super) enum To {
    Pr(u64),
    /// The pull request that is opened for them.
    New,
    /// A branch without one.
    Origin(String),
}

impl std::fmt::Display for To {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            To::Pr(id) => write!(f, "#{id}"),
            To::New => f.write_str("the new pull request"),
            To::Origin(branch) => write!(f, "{branch} on origin"),
        }
    }
}

impl To {
    fn of(intent: &Intent) -> Option<Self> {
        match intent {
            Intent::Standing(pr) | Intent::Retarget(pr) => Some(To::Pr(pr.id)),
            Intent::Create => Some(To::New),
            Intent::Kept => None,
        }
    }

    /// The same where a sentence begins with it.
    pub(super) fn first(&self) -> String {
        match self {
            To::New => "The new pull request".into(),
            other => other.to_string(),
        }
    }
}

/// A branch that a push sends.
pub(super) struct Sent<'a> {
    pub branch: &'a str,
    pub to: To,
    /// Where origin has it, and what is folded into it.
    pub over: Vec<String>,
}

impl<'a> Sent<'a> {
    /// By what was last heard of origin.
    fn known(git: &Git, pushed: &[(&'a str, PullRequest)]) -> Vec<Self> {
        let over = |b: &str| git.remote_tip("origin", b).into_iter().collect();
        pushed.iter().map(|(b, pr)| Sent { branch: b, to: To::Pr(pr.id), over: over(b) }).collect()
    }
}

/// What a merge shows first as it pushes `pushed`, once each of `moves` went to its commit: branch, parent, base, commit.
pub(super) fn first_after(
    git: &Git,
    moves: Vec<[String; 4]>,
    pushed: &[(&str, PullRequest)],
    gone: &[&str],
) -> Result<Vec<String>> {
    let onto = |name: &String, tip| super::Onto { name: name.clone(), tip };
    let moves: Vec<Rebase> = moves
        .into_iter()
        .map(|[branch, parent, base, tip]| Rebase {
            onto: onto(&parent, tip),
            branch,
            parent,
            base,
            folds_in: None,
            stays: false,
            stacked: true,
        })
        .collect();
    let first = first_seen(git, &moves, &Sent::known(git, pushed), gone, &[])?;
    Ok(first.into_iter().map(First::note).collect())
}

/// The same of a push of `pushed` as they are here and in the store, each with its branch.
pub(super) fn shows_first(git: &Git, pushed: &[(&str, PullRequest)]) -> Result<Vec<(String, String)>> {
    let sent = Sent::known(git, pushed);
    let first = first_seen(git, &stands(git, &Store::load(git)?, &sent), &sent, &[], &[])?;
    Ok(first.into_iter().map(|f| (f.branch, f.said)).collect())
}

/// The same in the words of a plan, with how to keep what comes along out of it. `fold` is a branch and what is
/// folded into it, with `store` as it is then.
pub(super) fn news(
    git: &Git,
    store: &Store,
    sent: &[Sent<'_>],
    fold: Option<(&str, &str)>,
) -> Result<Vec<String>> {
    let mut moves = stands(git, store, sent);
    if let Some((into, folded)) = fold {
        // What sits on it goes on top of it.
        for b in store.descendants(into) {
            moves.iter_mut().filter(|m| m.branch == b).for_each(|m| m.stays = false);
        }
        let into = moves.iter_mut().find(|m| m.branch == into);
        into.into_iter().for_each(|m| m.folds_in = Some(folded.to_string()));
    }
    Ok(first_seen(git, &moves, sent, &[], &[])?.into_iter().map(First::note).collect())
}

/// Each of `sent` and what is under it, where it is.
fn stands(git: &Git, store: &Store, sent: &[Sent<'_>]) -> Vec<Rebase> {
    let mut moves: Vec<Rebase> = Vec::new();
    for s in sent {
        for b in store.ancestors(s.branch).into_iter().chain([s.branch.to_string()]) {
            let Some(t) = store.get(&b).filter(|_| !moves.iter().any(|m| m.branch == b)) else { continue };
            if git.branch_exists(&b) {
                let onto = super::Onto { name: t.parent.clone(), tip: t.base.clone() };
                let (parent, base) = (t.parent.clone(), t.base.clone());
                moves.push(Rebase {
                    branch: b,
                    parent,
                    base,
                    onto,
                    folds_in: None,
                    stays: true,
                    stacked: true,
                });
            }
        }
    }
    moves
}

/// The commits that a push of `sent` after `moves` shows on the host for the first time: a branch's own, and what
/// comes along under it from one that is not pushed with it. No branch of `gone` is there by then, and `lost` is said
/// elsewhere (`shows_lost`).
fn first_seen(
    git: &Git,
    moves: &[Rebase],
    sent: &[Sent<'_>],
    gone: &[&str],
    lost: &[Commit],
) -> Result<Vec<First>> {
    let mut said = Vec::new();
    for Sent { branch, to, over } in sent {
        let at = moves.iter().find(|r| r.branch == *branch);
        let head = at.map_or(*branch, Rebase::head);
        // Of one that is on nothing known here, all that is not there is its own.
        let mut own = git.commits_not_there(at.map(|at| &*at.base), head, gone)?;
        for there in over {
            if own.is_empty() {
                break;
            }
            let new = git.commits_changed(there, head)?;
            own.retain(|c| new.iter().any(|n| n.sha == c.sha));
        }
        if !own.is_empty() {
            let said_so = gets(to, &super::subjects(&own));
            said.push(First { branch: branch.to_string(), said: said_so, keep: None });
        }
        let Some(mut at) = at else { continue };
        loop {
            let under = moves.iter().find(|r| r.branch == at.parent);
            if under.is_some_and(|under| sent.iter().any(|s| s.branch == under.branch)) {
                break;
            }
            let mut along = match under {
                Some(under) => {
                    let has = if at.stays { &at.base } else { under.head() };
                    git.commits_not_there(Some(&under.base), has, gone)?
                }
                None => git.commits_not_there(None, &at.onto.tip, gone)?,
            };
            along.retain(|c| !lost.iter().any(|l| l.sha == c.sha));
            if !along.is_empty() {
                let (n, s) = (along.len(), crate::text::plural(along.len()));
                let (from, along) = (&at.parent, named(&super::subjects(&along)));
                let are = if n == 1 { "is" } else { "are" };
                let them = if n == 1 { "it" } else { "them" };
                said.push(First {
                    branch: branch.to_string(),
                    said: format!(
                        "{} takes along {n} commit{s} of {from} that {are} not pushed: {along}",
                        to.first()
                    ),
                    // What is folded into it is on no push of it as it is.
                    keep: under
                        .is_none_or(|u| u.folds_in.is_none())
                        .then(|| format!("Push {from} first to keep {them} out of {to}")),
                });
            }
            let Some(under) = under else { break };
            at = under;
        }
    }
    Ok(said)
}

fn gets(to: &To, new: &[String]) -> String {
    format!("{} gets your new commit{}: {}", to.first(), crate::text::plural(new.len()), named(new))
}

/// The open pull requests of `branches`, each with the branch it is of.
pub(super) fn open_of<'a>(
    git: &Git,
    forge: &dyn Forge,
    branches: &[&'a str],
) -> Result<Vec<(&'a str, PullRequest)>> {
    let mut open = Vec::new();
    for b in branches {
        open.extend(pr_of(git, forge, b)?.filter(|pr| pr.state == PrState::Open).map(|pr| (*b, pr)));
    }
    Ok(open)
}

fn open_of_mine<'a>(git: &Git, forge: &dyn Forge, moved: &[&'a str]) -> Result<Vec<(&'a str, PullRequest)>> {
    let mut open = open_of(git, forge, moved)?;
    open.retain(|(_, pr)| pr.author_is_me);
    Ok(open)
}

fn leaves(git: &Git, forge: &dyn Forge, store: &Store, may: &super::MayMove) -> Result<Option<Held>> {
    // Not whether it is clean: a new file, or an ignored one, may be in the way too.
    let held = git.checkouts()?;
    if may.lost.is_empty() && !may.order.iter().any(|b| held.contains_key(b)) {
        return Ok(None);
    }
    super::would_leave(git, Some(forge), store, &may.order, None)
}

/// Those that change: the others are on the newest of their parent already, and only that is written down.
fn changed<'a>(git: &Git, moves: &'a [Rebase]) -> Vec<&'a str> {
    let mut changed: Vec<&str> = Vec::new();
    for r in moves {
        if changed.contains(&r.parent.as_str()) || !git.is_ancestor(&r.onto.tip, &r.branch) {
            changed.push(&r.branch);
        }
    }
    changed
}

fn names(moves: &[Rebase]) -> Vec<&str> {
    moves.iter().map(|r| r.branch.as_str()).collect()
}

/// What a restack of `branch` brings under it from origin's copy of its parent, and what it lets go of for good, for a
/// command that asks nothing first.
pub fn brings_and_drops(git: &Git, forge: &dyn Forge, branch: &str) -> Result<Vec<String>> {
    let store = Store::load(git)?;
    let order = super::up_from(git, &store, branch);
    let order = super::may_move(git, &store, &order, &super::known(git, None, &order)?, None)?.order;
    let (moves, drops) = rebases(git, forge, &store, None, &order, |_| false)?;
    Ok([ahead_notes(git, &moves), drops].concat())
}

/// The branch `low` is behind, where that is all: it goes there as it is, and has all that origin has of it.
fn only_behind(git: &Git, store: &Store, low: &str) -> Result<Option<String>> {
    let Some(t) = store.get(low).filter(|t| !store.is_tracked(&t.parent)) else { return Ok(None) };
    let still = git.is_ancestor(&t.base, &git.newest(&t.parent)) && git.is_ancestor(&t.base, low);
    let has_all = git
        .remote_tip("origin", low)
        .is_none_or(|there| super::exact::news(git, store, low, low, &there).is_ok_and(|n| n.is_empty()));
    Ok((still && has_all).then(|| t.parent.clone()))
}

pub fn restack(git: &Git, forge: &dyn Forge, branch: &str) -> Result<Plan> {
    // Straight on where it goes and never tracked: the restack tracks it first, as a sync of it does.
    match super::to_adopt(git, forge, branch) {
        Ok(None) => {}
        Ok(Some(_)) => return sync_pr(git, forge, branch, crate::config::SyncHow::Rebase),
        Err(e) => return Plan::or_blocked(Err(e)),
    }
    let hears = |store: &mut Store| Ok(placed::hear_of(git, forge, store, branch));
    Plan::placed(git, (branch, None), hears, |store| {
        guard_rebase(git)?;
        if !store.is_tracked(branch) {
            anyhow::bail!("{branch} is not tracked; `{cli} track <parent>` first", cli = crate::brand::CLI);
        }
        super::gone::refuse(git, Some(forge), &store, branch)?;
        restacks(git, forge, &store, branch)
    })
}

/// Puts a branch whose parent is gone on `onto`, as `stack::put_on` does it.
pub fn put_on(git: &Git, forge: &dyn Forge, branch: &str, onto: &str) -> Result<Plan> {
    let (mut puts, mut shown) = (None, None);
    let made = Plan::pinned(git, (branch, None), || {
        guard_rebase(git)?;
        let mut store = Store::load(git)?;
        let gone = super::gone::on(git, forge, &store, branch, onto)?;
        puts = Some(gone.clone());
        let pr = forge.pr_for_branch(branch)?.filter(|p| p.state == PrState::Open);
        shown = Some(super::WentTo::of(pr.as_ref()));
        let goes = pr.as_ref().map(|p| p.destination_branch.as_str());
        super::Moves::of(git, &store, branch, goes)?.refuse(onto)?;
        let mut plan = Plan::default();
        plan.steps.push(title::track(branch, onto));
        plan.steps.extend(pr.filter(|p| p.destination_branch != onto).map(|p| title::retarget(p.id, onto)));
        if !gone.landed {
            if store.get(branch).is_some_and(|t| t.base != gone.base) {
                let own = super::gone::along(git, &gone, branch)?.len();
                plan.notes.push(format!(
                    "What {branch} had of {} cannot be told, so {} its own",
                    gone.parent,
                    match own {
                        1 => "its 1 commit counts as".to_string(),
                        n => format!("all {n} commits count as"),
                    }
                ));
            }
            let along = super::gone::along(git, &gone, &gone.base)?;
            if !along.is_empty() {
                let (n, s) = (along.len(), crate::text::plural(along.len()));
                let has = if n == 1 { "it is" } else { "they are" };
                plan.notes.push(format!(
                    "{branch} takes {n} commit{s} of {} along, as {has} not in {onto}: {}",
                    gone.parent,
                    named(&along)
                ));
            }
            return Ok(plan);
        }
        let t = store.branches.get_mut(branch).expect("its parent is known");
        (t.parent, t.base) = (onto.to_string(), gone.base.clone());
        let restack = restacks(git, forge, &store, branch)?;
        plan.steps.extend(restack.steps);
        plan.notes.push(format!("{onto} has all that {branch} was built on"));
        plan.notes.extend(restack.notes);
        plan.notes.extend(restack.blocked);
        Ok(plan)
    })?;
    let pin = match (made.pin, puts) {
        (Some(pin), Some(gone)) => Some(Pin { goes: shown, ..pin.putting(git, gone) }),
        (pin, _) => pin,
    };
    Ok(Plan { pin, ..made })
}

/// What a restack of `branch` does, by what `store` says it sits on.
fn restacks(git: &Git, forge: &dyn Forge, store: &Store, branch: &str) -> Result<Plan> {
    let order = super::up_from(git, store, branch);
    let may = super::may_move(git, store, &order, &super::known(git, Some(forge), &order)?, None)?;
    if may.order.is_empty() {
        return Ok(Plan::blocked(super::left_reason(&may.left, "Restack")));
    }
    let held = leaves(git, forge, store, &may)?;
    let left = super::with_left(may.left, held);
    let stays = |b: &str| left.as_ref().is_some_and(|h| h.stay.iter().any(|s| s == b));
    let (moves, drops) = rebases(git, forge, store, None, &may.order, stays)?;
    let mut plan = Plan { steps: moves.iter().map(Rebase::step).collect(), ..Plan::default() };
    plan.notes.extend(ahead_notes(git, &moves));
    plan.notes.extend(left.map(|h| super::left_reason(&h.left, "Restack")));
    let rebased = names(&moves);
    if let Ok(Some(low)) = stale_in(git, store, branch) {
        plan.notes.push(match only_behind(git, store, &low)? {
            Some(trunk) => format!("{low}, under {branch}, is behind {trunk}, and stays so"),
            None => format!("{low}, under {branch}, needs a restack of its own: start from there"),
        });
    }
    if rebased.is_empty() {
        plan.notes.push(format!("{branch} and what sits on it are already on their parents"));
        return Ok(plan);
    }
    let open = open_of_mine(git, forge, &rebased)?;
    let push: Vec<&str> = open.iter().map(|(b, _)| *b).collect();
    plan.notes.extend(drops);
    if !push.is_empty() {
        plan.steps.push(sends(git, &moves, &push));
        plan.notes.extend(
            first_seen(git, &moves, &Sent::known(git, &open), &[], &[])?.into_iter().map(First::note),
        );
        plan.notes.extend(force_note(&push));
        plan.takes_words(git, forge, open.iter().map(|(_, pr)| pr.id))?;
    }
    let unpushed: Vec<&str> = rebased.into_iter().filter(|b| !push.contains(b)).collect();
    if !unpushed.is_empty() {
        plan.notes.push(format!(
            "{} {} no open pull request, so {} rebased and not pushed",
            unpushed.join(", "),
            if unpushed.len() == 1 { "has" } else { "have" },
            if unpushed.len() == 1 { "it is" } else { "they are" },
        ));
    }
    Ok(plan)
}

pub fn sync_pr(git: &Git, forge: &dyn Forge, branch: &str, how: crate::config::SyncHow) -> Result<Plan> {
    let pr = match forge.pr_for_branch(branch) {
        Ok(pr) => pr.filter(|p| p.state == PrState::Open),
        Err(e) => return Plan::or_blocked(Err(e)),
    };
    let Some(pr) = pr else { return Ok(Plan::blocked(format!("{branch} has no open pull request"))) };
    let into = pr.destination_branch.clone();
    let hears = |store: &mut Store| Ok(placed::hear_of(git, forge, store, branch));
    Plan::placed(git, (branch, Some(&into)), hears, |store| {
        guard_rebase(git)?;
        let mut plan = Plan::default();
        let (parent, base) = match store.get(branch) {
            Some(t) => (t.parent.clone(), t.base.clone()),
            None => {
                plan.steps.push(title::track(branch, &pr.destination_branch));
                let base = git.merge_base(&git.newest(&pr.destination_branch), branch)?;
                (into.clone(), base)
            }
        };
        super::gone::refuse(git, Some(forge), &store, branch)?;
        let onto = parent_tip(git, &parent)?;
        let branch_is = branch.to_string();
        let stacked = store.is_tracked(&parent);
        let (base_was, onto_is) = (base.clone(), onto.tip.clone());
        let first = Rebase { branch: branch_is, parent, base, onto, folds_in: None, stays: false, stacked };
        match how {
            crate::config::SyncHow::Rebase => {
                let order = super::up_from(git, &store, branch);
                let may =
                    super::may_move(git, &store, &order, &super::known(git, Some(forge), &order)?, None)?;
                if may.order.is_empty() {
                    return Ok(Plan::blocked(super::left_reason(&may.left, "rebase")));
                }
                let order = &may.order;
                let held = leaves(git, forge, &store, &may)?;
                let left = super::with_left(may.left.clone(), held);
                let stays = |b: &str| left.as_ref().is_some_and(|h| h.stay.iter().any(|s| s == b));
                if !stays(branch) {
                    let (moves, drops) = rebases(git, forge, &store, Some(first), &order[1..], stays)?;
                    let changed = changed(git, &moves);
                    plan.steps
                        .extend(moves.iter().filter(|r| changed.contains(&&*r.branch)).map(Rebase::step));
                    let look = super::known(git, Some(forge), order)?;
                    let sent: Vec<&str> =
                        names(&moves).into_iter().filter(|b| changed.contains(b) || look.sends(b)).collect();
                    let open: Vec<_> = match sent.split_first() {
                        Some((first, rest)) if *first == branch => {
                            let rest = open_of_mine(git, forge, rest)?;
                            [(branch, pr.clone())].into_iter().chain(rest).collect()
                        }
                        _ => open_of_mine(git, forge, &sent)?,
                    };
                    let pushed: Vec<&str> = open.iter().map(|(b, _)| *b).collect();
                    if !pushed.is_empty() {
                        plan.steps.push(sends(git, &moves, &pushed));
                        plan.takes_words(git, forge, open.iter().map(|(_, pr)| pr.id))?;
                    }
                    plan.moves = !changed.is_empty();
                    match plan.steps.is_empty() {
                        true => plan.notes.push(level(branch, &into)),
                        false => plan.notes.extend(leaves_base(plan.moves, &into)),
                    }
                    plan.notes.extend(ahead_notes(git, &moves));
                    plan.notes.extend(drops);
                    let shown = first_seen(git, &moves, &Sent::known(git, &open), &[], &[])?;
                    if !shown.iter().any(|s| s.branch == branch) && pushed.contains(&branch) {
                        plan.notes.extend(includes(git, (&base_was, &onto_is), branch)?);
                    }
                    plan.notes.extend(shown.into_iter().map(First::note));
                    let rewritten =
                        pushed.iter().copied().filter(|b| changed.contains(b) || look.rewrites(git, b));
                    let rewritten: Vec<_> = rewritten.collect();
                    plan.forces = !rewritten.is_empty();
                    plan.notes.extend(goes_into(forge, &rewritten)?);
                    plan.notes.extend(force_note(&rewritten));
                }
                plan.notes.extend(left.map(|h| super::left_reason(&h.left, "Restack")));
            }
            crate::config::SyncHow::Merge => {
                match git.worktree_of(branch)? {
                    Some(path) => {
                        let w = Git::open(&path)?;
                        if w.rebase_in_progress() || !w.is_clean()? {
                            return Ok(Plan::blocked(format!(
                                "the worktree at {} has uncommitted work or a rebase going",
                                path.display()
                            )));
                        }
                    }
                    None => guard_worktree(git)?,
                }
                let look = super::known(git, Some(forge), &[branch.into()])?;
                super::refuse_merge_in(git, &store, &look, branch, &first.onto)?;
                let onto = &first.parent;
                let merges = !git.is_ancestor(&first.onto.tip, branch);
                if !merges && !look.sends(branch) {
                    plan.notes.push(level(branch, onto));
                    return Ok(plan);
                }
                plan.steps.extend(merges.then(|| title::merge_in(branch, onto)));
                let one = [branch];
                plan.forces = look.rewrites(git, branch);
                plan.steps.push(match plan.forces {
                    true => title::upload_as(&[], &one),
                    false => title::upload_as(&one, &[]),
                });
                plan.takes_words(git, forge, [pr.id])?;
                plan.moves = merges;
                plan.notes.extend(leaves_base(merges, onto));
                plan.notes.extend(ahead_notes(git, std::slice::from_ref(&first)));
                let sent = Sent::known(git, &[(branch, pr.clone())]);
                let shown = first_seen(git, std::slice::from_ref(&first), &sent, &[], &[])?;
                if shown.is_empty() {
                    plan.notes.extend(includes(git, (&first.base, &first.onto.tip), branch)?);
                }
                plan.notes.extend(shown.into_iter().map(First::note));
                let forced = if plan.forces { &one[..] } else { &[] };
                plan.notes.extend(goes_into(forge, forced)?);
                plan.notes.extend(rewrites_note(git, &look, &[branch]));
                if merges && !look.rewrites(git, branch) {
                    plan.notes.push(format!("Nothing is rewritten: {onto} comes in as a merge commit"));
                }
            }
        }
        Ok(plan)
    })
}

/// The step that sends `branches` once `moves` are done. Each of them is a commit made anew, so origin's own is in its
/// history only where the lowest goes onto one that has it.
fn sends(git: &Git, moves: &[Rebase], branches: &[&str]) -> String {
    let changed = changed(git, moves);
    let replaces = |b: &str| {
        git.remote_tip("origin", b).is_some_and(|there| match moves.first() {
            Some(low) if changed.contains(&b) => !git.is_ancestor(&there, &low.onto.tip),
            _ => !git.is_ancestor(&there, b),
        })
    };
    let (forced, plain): (Vec<&str>, Vec<&str>) = branches.iter().copied().partition(|b| replaces(b));
    title::upload_as(&plain, &forced)
}

/// The branch's own commits that wait for a push and go up with the rest, where no other note names them.
/// `base` is where it sat, and `onto` where it goes, which it may be on by hand already.
fn includes(git: &Git, (base, onto): (&str, &str), branch: &str) -> Result<Option<String>> {
    let Some(there) = git.remote_tip("origin", branch) else { return Ok(None) };
    let (own, over) = (git.commits_between(base, branch)?, git.commits_between(onto, branch)?);
    let n =
        git.commits_between(&there, branch)?.iter().filter(|c| own.contains(c) && over.contains(c)).count();
    Ok((n > 0).then(|| format!("Includes {n} unpushed commit{}.", crate::text::plural(n))))
}

/// What a person who fears for `onto`, or for a conflict, is told first.
fn leaves_base(moves: bool, onto: &str) -> Vec<String> {
    if !moves {
        return Vec::new();
    }
    vec![format!("{onto} stays as it is. {}", super::newer::NOTHING_CHANGES)]
}

fn level(branch: &str, onto: &str) -> String {
    format!("{branch} has all of {onto} already, so nothing changes")
}

const FORCE: &str = "Force push: ";

pub fn rewrites(note: &str) -> bool {
    note.starts_with(FORCE)
}

fn force_note(forced: &[&str]) -> Option<String> {
    match forced {
        [] => None,
        [one] => Some(format!("{FORCE}origin/{one} is rewritten with the commits here")),
        many => Some(format!("{FORCE}{} are rewritten on origin with the commits here", many.join(", "))),
    }
}

fn rewrites_note(git: &Git, look: &super::Look, names: &[&str]) -> Option<String> {
    force_note(&names.iter().copied().filter(|b| look.rewrites(git, b)).collect::<Vec<_>>())
}

/// The submodules that a push of `branch` at `at` puts back to an older commit, over `over` or where it goes.
fn submodules_back(
    git: &Git,
    (branch, onto): (&str, &str),
    (at, over): (&str, Option<&str>),
) -> Result<Vec<String>> {
    let cut = git.merge_base(&git.newest(onto), at).ok();
    let mut said: Vec<String> = Vec::new();
    for was in over.into_iter().chain(cut.as_deref()).filter(|was| *was != at) {
        for (path, by) in git.submodules_back(was, at)? {
            let by = format!("{} by {}", crate::text::in_quotes(&by.message.subject), by.author);
            let note =
                format!("{branch} puts the submodule {path} back to an older commit than {by} gave it");
            if !said.contains(&note) {
                said.push(note);
            }
        }
    }
    Ok(said)
}

/// What the pull request of each of `chain` would show of the branch it sits on that was taken off that one on origin,
/// asked now. One that is pushed too is asked about for itself.
fn lost_under(
    git: &Git,
    store: &Store,
    chain: &[(String, String)],
    intents: &[Intent],
) -> Result<Vec<String>> {
    let trunk = git.trunk()?;
    let stays = |on: &String| *on != trunk && !chain.iter().any(|(b, _)| b == on) && git.branch_exists(on);
    let on: Vec<&str> = chain.iter().filter(|(_, on)| stays(on)).map(|(_, on)| on.as_str()).collect();
    if on.is_empty() {
        return Ok(Vec::new());
    }
    let look = super::Look::ask(git, &on).or_else(|_| super::Look::known(git, &on))?;
    let mut said = Vec::new();
    for ((b, on), intent) in chain.iter().zip(intents).filter(|((_, on), _)| stays(on)) {
        let (Some(to), Some((_, over))) = (To::of(intent), look.pair(on)) else { continue };
        let lost = super::exact::lost_under(git, store, (b, on), over)?;
        if !lost.is_empty() {
            said.push(super::said::shows_lost(&to, (b, on), &lost));
        }
    }
    Ok(said)
}

/// The new commits a push brings an open pull request. A branch that is put back on origin has a note of its own.
fn brings(
    git: &Git,
    store: &Store,
    look: &super::Look,
    pr: &PullRequest,
    onto: &str,
) -> Result<Option<String>> {
    let branch = &*pr.source_branch;
    let Some((at, Some(over))) = look.pair(branch).filter(|_| look.sends(branch)) else { return Ok(None) };
    let onto = git.newest(onto);
    let under: Vec<&str> = store.get(branch).map(|t| &*t.base).into_iter().chain([&*onto]).collect();
    let new = git.commits_added(over, at, &under)?;
    Ok((!new.is_empty()).then(|| gets(&To::Pr(pr.id), &new)))
}

impl Plan {
    /// The text that waits here for these pull requests goes along.
    fn takes_words(
        &mut self,
        git: &Git,
        forge: &dyn Forge,
        prs: impl IntoIterator<Item = u64>,
    ) -> Result<()> {
        for unsent in crate::review::words::planned_all(git, forge, prs)? {
            self.steps.extend(unsent.step());
            self.notes.extend(unsent.stays());
        }
        Ok(())
    }
}

/// The step that sends them, if any has something to send.
pub(super) fn upload_step(look: &super::Look, branches: &[&str]) -> Option<String> {
    let goes: Vec<&str> = branches.iter().copied().filter(|b| look.sends(b)).collect();
    (!goes.is_empty()).then(|| title::upload(&goes))
}

/// The rest of a push `begun` with the step that sends its branches: what it does to the pull request of each, and
/// what a person is told and asked before it.
fn pushes(
    git: &Git,
    forge: &dyn Forge,
    (store, look): (&Store, &super::Look),
    (chain, intents): (&[(String, String)], &[Intent]),
    opens: Opens,
    begun: Plan,
) -> Result<Plan> {
    let Plan { mut steps, mut notes, mut asks, .. } = begun;
    for ((b, destination), intent) in chain.iter().zip(intents) {
        match intent {
            Intent::Standing(pr) => notes.extend(brings(git, store, look, pr, destination)?),
            Intent::Retarget(pr) => {
                steps.push(title::retarget(pr.id, destination));
                notes.extend(brings(git, store, look, pr, destination)?);
            }
            Intent::Create => {
                steps.push(title::open_pr(b, destination));
                if opens == Opens::Every {
                    let (msg, _) = super::pr_text(git, store, b, Some(destination))?;
                    notes.push(title::opens_as(b, &msg.subject));
                }
                asks.insert(b.clone(), super::asked::of(git, forge, store, b));
            }
            Intent::Kept => {}
        }
    }
    let open = intents.iter().filter_map(|i| match i {
        Intent::Standing(pr) | Intent::Retarget(pr) => Some(pr.id),
        Intent::Create | Intent::Kept => None,
    });
    let mut words = Plan::default();
    words.takes_words(git, forge, open)?;
    let writes = !words.steps.is_empty();
    steps.extend(words.steps);
    notes.extend(words.notes);
    notes.extend(kept_note(chain, intents));
    if let Some((top, _)) = chain.last().filter(|_| opens == Opens::Every) {
        notes.extend(stays_behind(git, store, chain, std::slice::from_ref(top)));
    }
    steps.extend(asks.links.iter().map(links::Link::title));
    let names: Vec<&str> = chain.iter().map(|(b, _)| b.as_str()).collect();
    for (b, onto) in chain {
        if let Some(goes) = look.pair(b).filter(|_| look.sends(b)) {
            notes.extend(submodules_back(git, (b, onto), goes)?);
        }
    }
    let sends = |(b, _): &(String, String)| look.sends(b);
    if chain.iter().any(sends) || intents.iter().any(|i| matches!(i, Intent::Create | Intent::Retarget(_))) {
        notes.extend(lost_under(git, store, chain, intents)?);
    }
    asks.puts_back = look.puts_back(git, store, &names)?;
    notes.extend(asks.puts_back.iter().map(Back::to_string));
    let forced: Vec<&str> = names.iter().copied().filter(|b| look.rewrites(git, b)).collect();
    let goes_into = goes_into(forge, &forced)?.into_iter().filter(|note| !notes.contains(note));
    let goes_into: Vec<String> = goes_into.collect();
    notes.extend(goes_into);
    notes.extend(rewrites_note(git, look, &names));
    let options = if names.iter().any(|b| look.sends(b)) { git.push_options()? } else { Vec::new() };
    notes.extend(options_note(&options));
    if steps.is_empty() {
        notes.insert(0, super::said::NOTHING_NEW.into());
    }
    asks.goes = super::goes(look, chain, intents);
    let unheard = look.unasked().is_some();
    let adds = opens == Opens::Every
        && !unheard
        && !writes
        && asks.puts_back.is_empty()
        && !asks.links.iter().any(links::Link::has_theirs)
        && intents.iter().all(|i| matches!(i, Intent::Create | Intent::Standing(_)));
    let forces = names.iter().any(|b| look.rewrites(git, b));
    Ok(Plan { steps, notes, asks, adds, unheard, forces, options, ..Plan::default() })
}

fn options_note(options: &[String]) -> Option<String> {
    let all: Vec<&str> = options.iter().map(String::as_str).collect();
    let s = crate::text::plural(all.len());
    (!all.is_empty()).then(|| format!("Tells the host the push option{s} git is set to: {}", all.join(", ")))
}

/// Why the push of a stack, as `planned`, needs a person's yes though they agreed once to drafts of what is finished.
/// `None`: it needs none. A push that opens nothing may rewrite my own branches, as it may for anybody.
pub fn beyond_a_draft(git: &Git, forge: &dyn Forge, planned: &Plan) -> Result<Option<String>> {
    if planned.unheard || forge.is_away() {
        let who = if planned.unheard { "origin" } else { "the host" };
        return Ok(Some(format!("{who} did not answer, so what is there now is not known")));
    }
    if !planned.adds || planned.blocked.is_some() {
        return Ok(Some("it does more than send your commits and open drafts".into()));
    }
    if planned.steps.is_empty() {
        return Ok(None);
    }
    if planned.forces && !planned.asks.is_empty() {
        return Ok(Some("it rewrites a branch on origin".into()));
    }
    if !planned.options.is_empty() {
        return Ok(Some("git is set to tell the host more with each push".into()));
    }
    if !git.pushes_home()? {
        return Ok(Some("origin pushes to another address than this repository's own, or to several".into()));
    }
    let goes = &planned.asks.goes;
    // Each finished change goes up as it is finished, so one that did not was kept here, or is not finished.
    let under = &goes[..goes.len().saturating_sub(1)];
    if let Some(kept) = under.iter().find(|g| g.pr == Does::Opens) {
        return Ok(Some(format!("{}, which it stands on, is a local pull request still", kept.branch)));
    }
    let names: Vec<&str> = goes.iter().map(|g| g.branch.as_str()).collect();
    let bases = super::bases::Keep::of(git, forge)?;
    // As the host has them: one that ended on other commits than these is told apart only there.
    let there = forge.prs_for_branches(&names)?;
    for b in names {
        match there.get(b).map(|pr| (pr.id, pr.state)) {
            None | Some((_, PrState::Open | PrState::Merged)) => {}
            Some((id, _)) => return Ok(Some(format!("#{id} from {b} was closed, and this opens another"))),
        }
        match bases.is_base(b) {
            Some(false) => {}
            Some(true) => return Ok(Some(format!("others build on {b}"))),
            None => return Ok(Some(format!("the host did not say whether others build on {b}"))),
        }
    }
    Ok(None)
}

fn kept_note(chain: &[(String, String)], intents: &[Intent]) -> Option<String> {
    let kept: Vec<&str> = chain
        .iter()
        .zip(intents)
        .filter(|(_, i)| matches!(i, Intent::Kept))
        .map(|((b, _), _)| b.as_str())
        .collect();
    let (them, stay) = match kept.as_slice() {
        [] => return None,
        [one] => (one.to_string(), "stays a local pull request"),
        many => (many.join(", "), "stay local pull requests"),
    };
    Some(format!(
        "No pull request is opened: no code host is connected for this repository, so {them} {stay}"
    ))
}

pub fn push(git: &Git, forge: &dyn Forge, branch: &str, parent: Option<&str>) -> Result<Plan> {
    push_as(git, forge, (branch, parent), Opens::Last, None)
}

/// `top` with all that is under it, each opened that has no pull request yet.
pub fn push_stack(git: &Git, forge: &dyn Forge, top: &str) -> Result<Plan> {
    push_as(git, forge, (top, None), Opens::Every, None)
}

/// The push of `branch`, or of its `whole` stack, as it is once `asked` is answered with `onto`. Nothing is written.
pub fn push_answered(
    git: &Git,
    forge: &dyn Forge,
    (branch, whole): (&str, bool),
    (asked, onto): (&Question, &str),
) -> Result<Plan> {
    let opens = if whole { Opens::Every } else { Opens::Last };
    push_as(git, forge, (branch, None), opens, Some((&asked.branch, onto)))
}

fn push_as(
    git: &Git,
    forge: &dyn Forge,
    (branch, parent): (&str, Option<&str>),
    opens: Opens,
    answer: Option<(&str, &str)>,
) -> Result<Plan> {
    let hears = |store: &mut Store| {
        if let Some((of, onto)) = answer {
            super::place(git, Some(forge), store, (of, onto), pr_of(git, forge, of)?.as_ref())?;
        }
        placed::hear_for_push(git, forge, store, branch)
    };
    Plan::placed(git, (branch, parent), hears, |mut store| {
        let mut steps = Vec::new();
        if let Some(parent) = parent {
            if !store.is_tracked(branch) {
                steps.push(title::track(branch, parent));
                store.branches.insert(
                    branch.to_string(),
                    super::Tracked {
                        parent: parent.to_string(),
                        base: git.merge_base(&git.newest(parent), branch)?,
                        on_host: pr_of(git, forge, branch)?.as_ref().map(OnHost::of),
                        ..Default::default()
                    },
                );
            }
        } else if opens == Opens::Last
            && let Some(pr) = pr_of(git, forge, branch)?
            && pr.state == PrState::Open
            && !pr.author_is_me
        {
            steps.push(title::push_plain(branch));
            let look = look_for_push(git, Some(forge), &[branch])?;
            super::may_add_to(git, &look, branch, &pr)?;
            let mut plan = plain(git, &store, &look, branch, steps)?;
            let whose = format!("#{} was opened by {}", pr.id, pr.author);
            let brings = brings(git, &store, &look, &pr, &pr.destination_branch)?;
            plan.notes.splice(0..0, [whose].into_iter().chain(brings));
            if let Some(goes) = look.pair(branch) {
                plan.notes.extend(submodules_back(git, (branch, &pr.destination_branch), goes)?);
            }
            plan.takes_words(git, forge, [pr.id])?;
            plan.asks.goes = vec![super::adds_to(&look, branch, &pr)?];
            return Ok(plan);
        }
        let named = parent.filter(|p| store.get(branch).is_some_and(|t| t.parent != *p));
        let chain: Vec<(String, String)> = if let Some(onto) = named {
            vec![(branch.to_string(), onto.to_string())]
        } else if opens == Opens::Every || store.is_tracked(branch) {
            super::push_chain(forge, &store, branch)?
        } else {
            vec![(branch.to_string(), super::untracked_onto(git, forge, branch)?)]
        };
        let intents = super::intents(git, forge, &store, &chain)?;
        if opens == Opens::Last {
            unopened_parent(&chain, &intents)?;
        }
        let names: Vec<&str> = chain.iter().map(|(b, _)| b.as_str()).collect();
        missing_destinations(git, &chain, &intents, &names)?;
        let look = look_for_push(git, Some(forge), &names)?;
        look.refuse_unpulled(git, &names)?;
        steps.extend(upload_step(&look, &names));
        let mut begun = Plan { steps, notes: takes_along(git, &store, &chain, &intents)?, ..Plan::default() };
        let rows = links::rows(git, forge, &store);
        begun.asks.links = links::planned(git, (&rows, &store), &look, &chain, &intents);
        let mut plan = pushes(git, forge, (&store, &look), (&chain, &intents), opens, begun)?;
        plan.steps.extend(named.map(|onto| title::track(branch, onto)));
        Ok(plan)
    })
}

/// `takes_along` of a push of `chain` that shows no plan.
pub fn push_takes_along(
    git: &Git,
    forge: &dyn Forge,
    store: &Store,
    chain: &[(String, String)],
) -> Result<Vec<String>> {
    let lows: Vec<_> = lowest(chain).map(|at| chain[at].clone()).collect();
    let goes = super::intents(git, forge, store, &lows)?;
    let mut said = each_takes_along(git, store, &lows, &goes)?;
    said.extend(lost_under(git, store, &lows, &goes)?);
    for (b, onto) in chain {
        let over = git.remote_tip("origin", b);
        said.extend(submodules_back(git, (b, onto), (&git.rev_parse(b)?, over.as_deref()))?);
    }
    Ok(said)
}

/// What a push of `chain` that shows no plan says of somebody else's pull requests into what it rewrites.
pub fn push_rewrites_under(git: &Git, forge: &dyn Forge, chain: &[(String, String)]) -> Result<Vec<String>> {
    let names: Vec<&str> = chain.iter().map(|(b, _)| b.as_str()).collect();
    let look = super::Look::known(git, &names)?;
    goes_into(forge, &names.into_iter().filter(|b| look.rewrites(git, b)).collect::<Vec<_>>())
}

/// Somebody else's open pull requests into each of `forced`. Nobody is asked about them.
fn goes_into(forge: &dyn Forge, forced: &[&str]) -> Result<Vec<String>> {
    if forced.is_empty() || forge.is_away() {
        return Ok(Vec::new());
    }
    let open = forge.list_open_prs()?;
    let into = |b: &&str| {
        let says = super::strangers::into(&open, b).map(|theirs| format!("{b}: {theirs}"));
        says.collect::<Vec<_>>()
    };
    Ok(forced.iter().flat_map(into).collect())
}

/// Where in `chain` each is that sits on none of the others.
fn lowest(chain: &[(String, String)]) -> impl Iterator<Item = usize> {
    (0..chain.len()).filter(|at| !chain.iter().any(|(b, _)| *b == chain[*at].1))
}

fn each_takes_along(
    git: &Git,
    store: &Store,
    chain: &[(String, String)],
    intents: &[Intent],
) -> Result<Vec<String>> {
    let each = lowest(chain).map(|at| takes_along(git, store, &chain[at..=at], &intents[at..=at]));
    Ok(each.collect::<Result<Vec<_>>>()?.concat())
}

/// What the lowest of a push brings of the one it sits on, which has an open pull request and is not pushed with it.
fn takes_along(
    git: &Git,
    store: &Store,
    chain: &[(String, String)],
    intents: &[Intent],
) -> Result<Vec<String>> {
    let Some(((low, on), intent)) =
        chain.iter().zip(intents).next().filter(|((_, on), _)| store.is_tracked(on))
    else {
        return Ok(Vec::new());
    };
    let Some(to) = To::of(intent) else { return Ok(Vec::new()) };
    let lost = super::exact::lost_under(git, store, (low, on), None)?;
    let sent = [Sent { branch: low, to, over: git.remote_tip("origin", low).into_iter().collect() }];
    let first = first_seen(git, &stands(git, store, &sent), &sent, &[], &lost)?;
    Ok(first.into_iter().filter(|f| f.keep.is_some()).map(First::note).collect())
}

/// `push_stack` of each of `tops` as one: one that cannot go keeps back all of them.
pub fn push_named(git: &Git, forge: &dyn Forge, tops: &[String]) -> Result<Plan> {
    Plan::or_blocked((|| {
        let mut store = Store::load(git)?;
        let followed = placed::hear_for_pushes(git, forge, &mut store, tops)?;
        let chain = super::push_chains(git, forge, &store, tops)?;
        let intents = super::intents(git, forge, &store, &chain)?;
        let names: Vec<&str> = chain.iter().map(|(b, _)| b.as_str()).collect();
        missing_destinations(git, &chain, &intents, &names)?;
        let look = look_for_push(git, Some(forge), &names)?;
        look.refuse_unpulled(git, &names)?;
        let mut notes: Vec<String> = followed.iter().map(Followed::to_string).collect();
        notes.extend(each_takes_along(git, &store, &chain, &intents)?);
        notes.extend(stays_behind(git, &store, &chain, tops));
        let mut begun =
            Plan { steps: upload_step(&look, &names).into_iter().collect(), notes, ..Plan::default() };
        let rows = links::rows(git, forge, &store);
        begun.asks.links = links::planned(git, (&rows, &store), &look, &chain, &intents);
        pushes(git, forge, (&store, &look), (&chain, &intents), Opens::Last, begun)
    })())
}

pub fn push_all(git: &Git, forge: &dyn Forge) -> Result<Plan> {
    Plan::or_blocked((|| {
        let mut store = Store::load(git)?;
        let followed = match forge.kind() {
            ProviderKind::Local => Vec::new(),
            _ => placed::heard(git, forge, &mut store, &forge.list_open_prs()?)?,
        };
        let all = super::all_chain(git, forge, &store)?;
        if all.is_empty() {
            return Ok(Plan { notes: vec!["Nothing to push".into()], ..Plan::default() });
        }
        let look = look_for_push(git, Some(forge), &all.iter().map(|(b, _)| b.as_str()).collect::<Vec<_>>())?;
        // A stack that cannot go keeps back no other, as in the push itself.
        let (mut steps, mut stays) = (Vec::new(), Vec::new());
        let mut notes: Vec<String> = followed.iter().map(Followed::to_string).collect();
        let (mut chain, mut intents) = (Vec::new(), Vec::new());
        let (rows, mut linked) = (links::rows(git, forge, &store), Vec::new());
        for stack in super::by_stack(git, &all.iter().map(|(b, _)| b.as_str()).collect::<Vec<_>>()) {
            let of: Vec<_> = all.iter().filter(|(b, _)| stack.contains(&b.as_str())).cloned().collect();
            match super::may_go(git, forge, &store, &look, &of) {
                Ok(goes) => {
                    steps.extend(upload_step(&look, &stack));
                    linked.extend(links::planned(git, (&rows, &store), &look, &of, &goes));
                    chain.extend(of);
                    intents.extend(goes);
                }
                Err(e) => {
                    let stay = Stays {
                        branches: stack.iter().map(|b| b.to_string()).collect(),
                        why: format!("{e:#}"),
                    };
                    notes.push(stay.to_string());
                    stays.push(stay);
                }
            }
        }
        if chain.is_empty() {
            return Ok(Plan::blocked(stays.into_iter().map(|s| s.why).collect::<Vec<_>>().join(". ")));
        }
        let mut begun = Plan { steps, notes, ..Plan::default() };
        (begun.asks.links, begun.asks.stays) = (linked, stays);
        pushes(git, forge, (&store, &look), (&chain, &intents), Opens::Last, begun)
    })())
}

/// What sits on the `tops` of the push of `chain` and does not go with it, because what it sits on moved.
fn stays_behind(git: &Git, store: &Store, chain: &[(String, String)], tops: &[String]) -> Vec<String> {
    let mut above: Vec<String> = tops.iter().flat_map(|top| store.descendants(top)).collect();
    above.sort();
    above.dedup();
    let goes = |b: &String| chain.iter().any(|(of, _)| of == b);
    let above = above.into_iter().filter(|b| !goes(b) && git.branch_exists(b));
    let moved = |b: &String| store.get(b).is_some_and(|t| !git.is_ancestor(&git.newest(&t.parent), b));
    above.filter(moved).map(|b| format!("{b} stays behind: it needs a restack first")).collect()
}

pub fn pull(git: &Git, forge: &dyn Forge, branch: &str) -> Result<Plan> {
    pull_as(git, forge, branch, None)
}

/// `take`: what a person picked. Without it, what goes by itself is shown first.
pub fn pull_as(git: &Git, forge: &dyn Forge, branch: &str, take: Option<Take>) -> Result<Plan> {
    Plan::pinned(git, (branch, None), || {
        let Some(remote) = git.remote_tip("origin", branch) else {
            anyhow::bail!("origin has no {branch} to pull");
        };
        guard_worktree(git)?;
        let store = Store::load(git)?;
        let takes = match pull::worked_out(git, &store, branch, &remote)? {
            Pulls::Nothing { why, .. } => return Ok(Plan::blocked(why)),
            Pulls::Takes(takes) => takes,
        };
        let mine = takes.own.rest().len();
        let gone = git.read_commits(&takes.own.gone)?;
        let came = takes.came(git)?;
        let reworded = &takes.own.reworded;
        let mut plan = Plan {
            steps: vec![title::fetch(branch), title::pull(branch, &came, gone.len() + reworded.len())],
            ..Plan::default()
        };
        let picked = take.or(takes.first());
        let alone = takes.alone();
        let renames = takes.another.is_some();
        let keeps = |(way, _): &(Way, _)| Keeps {
            take: picked,
            mine,
            alone,
            on_top: *way == Way::MineOnTop,
            renames,
        };
        plan.keeps = takes.both.as_ref().map(keeps);
        if !gone.is_empty() {
            plan.notes.push(said::gone_there(&gone));
        }
        let Some(take) = picked else {
            return Ok(Plan { blocked: Some(takes.not_known(git)?), steps: Vec::new(), ..plan });
        };
        if alone && take == Take::Both {
            return Ok(Plan::blocked(format!("Nothing to pull into {branch}: origin has nothing new")));
        }
        if let Some(another) = &takes.another {
            plan.notes.push(another.says());
        } else if takes.own.unknown {
            plan.notes.push(takes.not_known(git)?);
        } else if !reworded.is_empty() {
            plan.notes.push(said::reworded(reworded));
        }
        plan.notes.extend(super::alone::drops_to(git, forge, &store, branch, takes.to(take, &remote))?);
        match (take, &takes.both) {
            (Take::Both, Some((_, Err(why)))) => {
                plan.blocked = Some(pull::not_pulled(branch, why).to_string())
            }
            (Take::Both, Some((way, Ok(_)))) => {
                plan.steps.push(title::both(branch, *way, mine));
                let leaves = git.read_commits(&takes.leaves(take))?;
                if !leaves.is_empty() {
                    plan.notes.push(said::leave(branch, &leaves, false));
                }
                plan.notes.push(match mine {
                    0 => "Nothing is pushed".into(),
                    _ if takes.keeps_unknown(take) => {
                        format!("Nothing is pushed: {}, and the next push asks", said::waits(mine))
                    }
                    _ => format!("Nothing is pushed: {} for the next push", said::waits(mine)),
                });
            }
            (_, both) => {
                let leaves = git.read_commits(&takes.leaves(Take::Theirs))?;
                if let Some((way, Err(why))) = both {
                    let why = why
                        .downcast_ref::<pull::Apart>()
                        .map_or_else(|| format!("{why:#}"), |a| a.why.clone());
                    let which = if *way == Way::MineOnTop {
                        "Mine do not go on top"
                    } else {
                        "Both do not go together"
                    };
                    plan.notes.push(format!("{which}: {why}"));
                }
                if !takes.old.is_empty() {
                    plan.notes.push(said::back(&git.read_commits(&takes.old)?));
                }
                if !leaves.is_empty() {
                    plan.notes.push(said::leave(branch, &leaves, !takes.own.unknown && reworded.is_empty()));
                }
                plan.notes.push(format!("{branch} is then as origin has it"));
            }
        }
        Ok(plan)
    })
}

pub fn push_trunk(git: &Git, branch: &str) -> Result<Plan> {
    let trunk = git.trunk()?;
    if branch != trunk {
        return Ok(Plan::blocked(format!("{branch} is not trunk")));
    }
    Plan::pinned(git, (branch, None), || {
        let ahead = git.subjects(&crate::git::on_origin(&trunk), &trunk).map(|s| s.len()).unwrap_or(0);
        let steps = vec![title::fetch(&trunk), title::push_plain(&trunk)];
        let mut plan = plain(git, &Store::load(git)?, &look_for_push(git, None, &[&trunk])?, &trunk, steps)?;
        plan.notes.push(format!(
            "{ahead} commit{} of {trunk}; refused if origin/{trunk} has commits {trunk} does not",
            crate::text::plural(ahead)
        ));
        Ok(plan)
    })
}

/// How many commits a push over origin names one by one.
const GONE: usize = 10;

/// What a push over origin takes off it: not what it only rewrites, but that too where the words are somebody else's.
fn gone_with(git: &Git, branch: &str) -> Result<Vec<crate::git::Commit>> {
    let there = crate::git::on_origin(branch);
    let mut gone = git.commits_lacked(branch, &there)?;
    let here = git.rev_parse(branch)?;
    let others = super::exact::news(git, &Store::load(git)?, branch, &here, &git.rev_parse(&there)?)?;
    let more: Vec<String> = others.into_iter().filter(|c| gone.iter().all(|g| g.sha != *c)).collect();
    gone.extend(git.read_commits(&more)?);
    Ok(gone)
}

pub fn push_over(git: &Git, forge: Option<&dyn Forge>, branch: &str) -> Result<Plan> {
    if git.remote_tip("origin", branch).is_none() {
        return Ok(Plan::blocked(format!("origin/{branch} is gone")));
    }
    Plan::pinned(git, (branch, None), || {
        if let Some(why) = super::only_behind(git, branch, &crate::git::on_origin(branch)) {
            return Ok(Plan::blocked(why));
        }
        let gone = gone_with(git, branch)?;
        let named = gone.iter().take(GONE);
        let mut notes: Vec<String> =
            named.map(|c| format!("Gone from origin: {} ({})", super::called(c), c.author)).collect();
        if gone.len() > GONE {
            notes.push(format!("Gone from origin: {} more commits", gone.len() - GONE));
        }
        let steps = vec![title::fetch(branch), title::push_over(branch)];
        let mut plan = plain(git, &Store::load(git)?, &look_over(git, forge, branch)?, branch, steps)?;
        plan.notes.extend(notes);
        let (here, there) = (git.rev_parse(branch)?, git.remote_tip("origin", branch));
        let onto = Store::load(git)?.get(branch).map(|t| t.parent.clone());
        let onto = onto.map_or_else(|| git.trunk(), Ok)?;
        plan.notes.extend(submodules_back(git, (branch, &onto), (&here, there.as_deref()))?);
        let open = match forge {
            Some(forge) => open_of(git, forge, &[branch])?.pop().map(|(_, pr)| (forge, pr.id)),
            None => None,
        };
        if let Some((forge, id)) = open {
            plan.takes_words(git, forge, [id])?;
        }
        Ok(plan)
    })
}

/// The plan to show, and the rename's own plan: the one run once it is agreed to.
pub fn rename(git: &Git, forge: &dyn Forge, from: &str, to: &str) -> (Plan, Option<super::rename::Plan>) {
    match super::rename::plan(git, Some(forge), from, to) {
        Ok(p) => (Plan { steps: p.does(), notes: p.plain(), ..Plan::default() }, Some(p)),
        Err(e) => (Plan::blocked(format!("{e:#}")), None),
    }
}

pub fn delete(git: &Git, forge: &dyn Forge, branch: &str) -> Result<Plan> {
    Plan::pinned(git, (branch, None), || {
        let store = Store::load(git)?;
        let trunk = git.trunk()?;
        if branch == trunk {
            anyhow::bail!("{branch} is trunk");
        }
        if let Some(pr) = pr_of(git, forge, branch)?
            && pr.state == PrState::Open
        {
            anyhow::bail!("#{} from {branch} is still open; decline it first", pr.id);
        }
        super::refuse_while_it_waits(git, &store, branch)?;
        super::refuse_while_kept(git, branch)?;
        let left = super::parent_gone(git, Some(forge), &store, branch)?;
        let parent = match &left {
            Some(gone) => gone.onto.clone(),
            None => store.get(branch).map(|t| t.parent.clone()).unwrap_or_else(|| trunk.clone()),
        };
        let along = match left.filter(|gone| !super::gone::needs_none(git, Some(forge), gone, branch)) {
            Some(gone) => super::gone::along(git, &gone, branch)?,
            None if super::alone::goes_along(git, forge, branch)? => {
                git.subjects(&git.newest(&parent), branch)?
            }
            None => Vec::new(),
        };
        let mut steps = Vec::new();
        let mut notes = Vec::new();
        if let Some(path) = git.worktree_of(branch)? {
            if let Some(why) = Git::uncommitted_in(&path)? {
                anyhow::bail!(why);
            }
            notes.extend(goes_with(&path)?);
            steps.push(title::remove_worktree(&path));
        }
        if git.branch_here().ok().as_deref() == Some(branch) {
            guard_rebase(git)?;
            if git.holder_of(&trunk)?.is_some() {
                anyhow::bail!("{branch} is checked out here, and {trunk} is open in another worktree");
            }
            if let Some(why) = Git::cannot_follow(git.root(), branch, &trunk)? {
                anyhow::bail!("{branch} is checked out here, and {why}");
            }
            steps.push(title::checkout(&trunk));
        }
        let lost = git.unique_commits(branch, &trunk)?;
        if lost > 0 {
            notes.push(format!(
                "{lost} commit{} on {branch} {} on no remote and not in {trunk}",
                crate::text::plural(lost),
                if lost == 1 { "is" } else { "are" }
            ));
        }
        for c in store.children(branch) {
            if let Some(pr) = pr_of(git, forge, &c)?
                && pr.state == PrState::Open
                && pr.destination_branch == branch
            {
                match super::is_off_origin(git, &trunk, &parent) {
                    true => notes.push(super::said::stays_onto(pr.id, branch, &parent)),
                    false => steps.push(title::retarget(pr.id, &parent)),
                }
            }
            notes.push(match along.len() {
                0 => format!("{c} stacks on {parent} after"),
                n => format!(
                    "{c} stacks on {parent} after, and takes {n} commit{} along that {parent} has not: {}",
                    crate::text::plural(n),
                    named(&along)
                ),
            });
        }
        steps.push(title::delete_branch(branch));
        Ok(Plan { steps, notes, ..Plan::default() })
    })
}

pub fn clean_up(git: &Git, forge: &dyn Forge, branches: &[String]) -> Result<Plan> {
    let all = super::cleanup::survey(git, forge, branches, Vec::new())?;
    let mut plan = all.plan(&|g| g.worktree.is_none());
    if plan.blocked.is_none() {
        let held = all.goes.iter().filter(|g| g.worktree.is_some());
        plan.notes.splice(0..0, held.map(|g| super::effect::in_a_worktree(&g.branch)));
    }
    Ok(plan)
}

pub fn cleanup(status: &BranchStatus) -> Plan {
    let mut steps = vec![title::checkout(&status.trunk), title::fast_forward(&status.trunk)];
    let note = status.keeps.clone().unwrap_or_else(|| {
        steps.push(title::delete_branch(&status.branch));
        format!("{} is kept if its tree differs from {}'s", status.branch, status.trunk)
    });
    Plan { steps, notes: vec![note], ..Plan::default() }
}

pub fn remove_worktree(git: &Git, branch: &str) -> Result<Plan> {
    let Some(path) = git.worktree_of(branch)? else {
        return Ok(Plan::blocked(format!("{branch} is not checked out in a worktree")));
    };
    if let Some(why) = Git::uncommitted_in(&path)? {
        return Ok(Plan::blocked(why));
    }
    Ok(Plan {
        steps: vec![title::remove_worktree(&path), title::delete_branch(branch)],
        notes: goes_with(&path)?.into_iter().collect(),
        ..Plan::default()
    })
}
