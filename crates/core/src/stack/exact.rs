//! A push sends the commits that were looked at over the tips origin had then, or nothing
//! (`docs/stacking-model.md` decision 7). [`Look`] is the one value for that: the guard judges the pairs in it
//! and the push sends them, and the guard has only [`Commits`], so it cannot read where a branch is by then.

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, anyhow, bail, ensure};

use super::plan::{drop_too, put_back_or_drop, send_again_or_delete, taken_off};
use super::reused::{self, Another};
use super::strangers::{Strangers, Theirs};
use super::{
    Rebaser, RewritesShared, Shared, Store, Tracked, Unpulled, bases, by_id, parent_tip, shared_branches,
    subjects,
};
use crate::forge::{Forge, PullRequest};
use crate::git::{Commit, Git, Gone, Refused, Send, Stood};
use commits::{Commits, Id};

mod commits {
    use super::*;
    use crate::git::{Replay, is_full_id};

    /// A commit by its whole ID, which no branch and no tracking ref is.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Id(String);

    impl Id {
        pub fn of(id: &str) -> Result<Self> {
            ensure!(is_full_id(id), "{id} is not the whole ID of a commit");
            Ok(Self(id.to_string()))
        }
    }

    impl std::ops::Deref for Id {
        type Target = str;

        fn deref(&self) -> &str {
            &self.0
        }
    }

    /// What git can say of commits, whatever any name is at.
    pub struct Commits<'a>(&'a Git);

    impl<'a> Commits<'a> {
        pub fn of(git: &'a Git) -> Self {
            Self(git)
        }

        pub fn holds(&self, all: &Id, one: &Id) -> bool {
            self.0.is_ancestor(one, all)
        }

        pub fn subjects(&self, from: &Id, to: &Id) -> Result<Vec<String>> {
            self.0.subjects(from, to)
        }

        pub fn same(&self, one: &Id, other: &Id) -> bool {
            one == other || self.0.same_commits(one, other).unwrap_or(false)
        }

        /// The base `theirs` has in place of `base`, where it is the same commits as `ours` on another one.
        pub fn rebased(&self, base: &Id, ours: &Id, theirs: &Id) -> Result<Option<Id>> {
            let n = self.0.subjects(base, ours)?.len();
            let Ok(onto) = self.0.rev_parse(&format!("{}~{n}", &**theirs)) else { return Ok(None) };
            let onto = Id(onto);
            let Replay::Done(new) = self.0.replay(&onto, base, ours)? else { return Ok(None) };
            Ok((n > 0 && self.same(&Id(new), theirs)).then_some(onto))
        }
    }
}

#[derive(Debug, Clone)]
struct Seen {
    /// What goes, if it is sent.
    commit: Id,
    /// Where origin had it, if it did.
    over: Option<Id>,
    /// The titles of what origin's has that is not this person's to replace (`news`).
    news: Vec<String>,
    /// What its own commits sit on, where nothing moved it since.
    base: Option<Id>,
    /// What was last noted as sent from here, or taken from there.
    sent: Option<String>,
    /// Origin had it and does not any more.
    gone: bool,
    /// What it sat on merged, which is when a host rebases it.
    under_merged: bool,
    /// It is another branch there now.
    another: Option<Box<Another>>,
}

impl Seen {
    /// The commits origin's has that the one sent does not: on top of it, or from somebody else. What a push from
    /// here put there before this was rewritten is not among them.
    fn lacks(&self, commits: &Commits<'_>) -> Result<Vec<String>> {
        let Some(over) = &self.over else { return Ok(Vec::new()) };
        if commits.holds(&self.commit, over) {
            return Ok(Vec::new());
        }
        match commits.holds(over, &self.commit) {
            true => commits.subjects(&self.commit, over),
            false => Ok(self.news.clone()),
        }
    }

    /// The base origin's copy has, where that is the same commits on another one: the host leaves it so when what is
    /// under it merges, and so does somebody's restack.
    fn rebased(&self, commits: &Commits<'_>) -> Result<Option<Id>> {
        match (&self.base, &self.over) {
            (Some(base), Some(over)) if !self.news.is_empty() && !commits.holds(&self.commit, over) => {
                commits.rebased(base, &self.commit, over)
            }
            _ => Ok(None),
        }
    }

    fn refuse(&self, commits: &Commits<'_>, branch: &str) -> Result<()> {
        let lacks = self.lacks(commits)?;
        if lacks.is_empty() {
            return Ok(());
        }
        let as_here = self.over.as_ref().is_some_and(|over| commits.same(&self.commit, over));
        let rebased = (as_here || self.rebased(commits)?.is_some()).then_some(match self.under_merged {
            true => Rebaser::Host,
            false => Rebaser::Somebody,
        });
        let another = self.another.clone();
        Err(Unpulled { branch: branch.to_string(), commits: lacks, rebased, another }.into())
    }
}

/// The commits of `over`, what origin has of `branch`, that a push of `here` over it would take from somebody: none
/// where it may go. The one rule for that, which the row, a pull and a push go by.
///
/// Only what a push from here brought to origin first is this person's to replace. That a commit was on the branch
/// here does not say who made it, as a checkout, a reset and an undo put others' there too. Such a one counts as here
/// by its change and message, once origin's was taken in.
pub(super) fn news(git: &Git, store: &Store, branch: &str, here: &str, over: &str) -> Result<Vec<String>> {
    if git.is_ancestor(over, here) {
        return Ok(Vec::new());
    }
    let others = git.brought_by_others(over, here, &accounts(git, store, branch))?;
    if others.is_empty() {
        return Ok(others);
    }
    let lost = git.not_kept(&others, &git.only_in(here, &[over], None)?)?;
    let synced = || store.get(branch).and_then(|t| t.upstream.as_ref()).is_some_and(|u| u.head == over);
    if !lost.is_empty() || synced() || git.was_at(branch, over) {
        return Ok(lost);
    }
    // The same commits, which somebody or the host put on another base.
    git.only_in(over, &[here], None)
}

/// The commits a branch has here and origin's has not, by whose they are. Newest first each.
#[derive(Debug, Clone, Default)]
pub(super) struct Own {
    pub all: Vec<String>,
    /// Never on origin, or nothing says that they were: none goes without a word.
    pub mine: Vec<String>,
    /// They were there, and somebody took them off or rewrote them since.
    pub gone: Vec<String>,
    /// Nothing written down says whether `mine` were there, so nobody but a person can tell what becomes of them.
    pub unknown: bool,
    /// Where origin has nothing new and nothing is `gone`: what somebody took off there and `mine` has still, in
    /// other words or beside another change. A push asks about the same.
    pub reworded: Vec<Commit>,
    /// Those of `mine` that have `reworded` in them.
    pub carry: Vec<String>,
}

impl Own {
    /// Those of `mine` that go on top of theirs.
    pub fn rest(&self) -> Vec<String> {
        self.mine.iter().filter(|c| !self.carry.contains(c)).cloned().collect()
    }
}

/// The one rule for what is mine and was never sent. What origin had since the last push from here was sent, whoever
/// brought it there and by whatever; what that push took off is this person's again. A commit put on another base counts
/// as it was, by its change and its whole message. One made another of here is new.
pub(super) fn own(git: &Git, store: &Store, branch: &str, here: &str, over: &str) -> Result<Own> {
    let mut not = under(git, store, branch)?;
    not.extend(super::lacks_fold(git, store, branch).map(|n| n.from.clone()));
    not.push(over.to_string());
    not.retain(|at| git.has_commit(at));
    let not: Vec<&str> = not.iter().map(String::as_str).collect();
    let all = git.only_in(here, &not, None)?;
    if all.is_empty() {
        return Ok(Own::default());
    }
    let sent = store.get(branch).map(Tracked::once_there).unwrap_or_default();
    let (once, is_guess) = git.known_since_push(branch, &sent);
    let mut was = Vec::new();
    if !git.sent_unheard(branch, over, &once) {
        for at in &once {
            let more = git.only_in(at, &not, None)?;
            was.extend(more.into_iter().filter(|c| !was.contains(c)).collect::<Vec<_>>());
        }
    }
    let merges = git.only_in(here, &not, Some("--merges"))?;
    // What origin has still is neither, also where it is on another base there.
    let there = git.only_in(over, &[here], None)?;
    let left = git.not_kept(&all, &there)?;
    let left: Vec<String> = all.iter().filter(|c| left.contains(c) || merges.contains(c)).cloned().collect();
    let (gone, new): (Vec<String>, Vec<String>) = left.iter().cloned().partition(|c| was.contains(c));
    was.retain(|c| !gone.contains(c));
    let unsent = git.not_kept(&new, &was)?;
    let is_mine = |c: &String| new.contains(c) && (merges.contains(c) || unsent.contains(c));
    let (mine, gone): (Vec<String>, Vec<String>) = left.into_iter().partition(is_mine);
    let over_is_here = git.is_ancestor(over, here);
    let may_have = is_guess || is_kept(store, branch);
    let had_more = || may_have || once.iter().any(|at| !git.is_ancestor(at, over));
    let may_be = gone.is_empty() && !mine.is_empty() && had_more();
    let (reworded, carry) = match may_be && (over_is_here || news(git, store, branch, here, over)?.is_empty())
    {
        true => Look::known(git, &[branch])?.held_by(git, store, branch, &mine)?,
        false => Default::default(),
    };
    let unknown = match (reworded.is_empty(), over_is_here && gone.is_empty()) {
        (false, _) => may_have,
        // An ordinary push of what is on top.
        (true, true) => false,
        (true, false)
            if !mine.is_empty() && (is_kept(store, branch) || !git.record_reaches(branch, &sent)) =>
        {
            // Where all their changes are there, under whatever words, nothing was taken off, and a push asks nothing.
            git.commits_gone(&[here.to_string()], &not)?.iter().any(|g| mine.contains(&g.commit.sha))
        }
        (true, false) => false,
    };
    Ok(Own { all, mine, gone, unknown, reworded, carry })
}

/// What `branch` has here that origin had once and has no more.
pub(crate) fn gone_there(git: &Git, branch: &str) -> Vec<String> {
    let read = || -> Result<Own> {
        let Some(over) = git.remote_tip("origin", branch) else { return Ok(Own::default()) };
        own(git, &Store::load(git)?, branch, &git.rev_parse(branch)?, &over)
    };
    read().unwrap_or_default().gone
}

/// What `branch` has under it of `parent` that was on origin and is there no more, at `over`: its pull request would
/// show that as its own. Newest first.
pub(super) fn lost_under(
    git: &Git,
    store: &Store,
    (branch, parent): (&str, &str),
    over: Option<&str>,
) -> Result<Vec<Commit>> {
    let there = || over.map(str::to_string).or_else(|| git.remote_tip("origin", parent));
    if !git.branch_exists(parent) || parent == git.trunk()? {
        return Ok(Vec::new());
    }
    let (here, Some(there)) = (git.rev_parse(parent)?, there()) else { return Ok(Vec::new()) };
    if git.is_ancestor(&here, &there) {
        return Ok(Vec::new());
    }
    let mut gone = own(git, store, parent, &here, &there)?.gone;
    gone.retain(|c| git.is_ancestor(c, branch));
    git.read_commits(&gone)
}

/// Whether `branch`, at `here`, sits on `tip` of its parent. One that has more of the parent than that does not, where
/// the rest was on origin and was taken off there: a restack leaves it out.
pub(super) fn sits_on(git: &Git, store: &Store, branch: &str, here: &str, tip: &str) -> bool {
    git.is_ancestor(tip, here) && !store.get(branch).is_some_and(|t| has_old(git, store, t, tip))
}

/// Whether `t` starts above `tip` of its parent, with only what the parent had on origin and lost between the two.
pub(super) fn has_old(git: &Git, store: &Store, t: &Tracked, tip: &str) -> bool {
    if t.base == tip || !git.is_ancestor(tip, &t.base) {
        return false;
    }
    let sent = store.get(&t.parent).map(Tracked::once_there).unwrap_or_default();
    let once = git.known_since_push(&t.parent, &sent).0;
    once.iter().any(|at| git.is_ancestor(&t.base, at))
}

/// Whether a pull put commits of mine on origin's that may have been taken off there.
pub(super) fn is_kept(store: &Store, branch: &str) -> bool {
    store.get(branch).is_some_and(|t| t.kept.is_some())
}

/// Notes where origin has each branch, where all of that is here. What was noted before and is gone there stays noted,
/// but where a push from here took it off, or no record says whose push it was.
pub(super) fn note_seen(git: &Git, store: &mut Store) -> Result<()> {
    let refs = git.refs()?;
    let mut noted = false;
    for (b, t) in &mut store.branches {
        let (Some(here), Some(there)) = (refs.heads.get(b), refs.origin_tip(b).map(String::as_str)) else {
            continue;
        };
        if t.once_there().contains(&there) || !git.is_ancestor(there, &here.sha) {
            continue;
        }
        let mut seen = match git.stood_there(b).last() {
            Some(Stood { pushed: false, .. }) => t.gone_from(git, there),
            _ => Vec::new(),
        };
        seen.push(there.to_string());
        (t.seen, noted) = (seen, true);
    }
    if noted { store.save(git, "note where origin has the branches") } else { Ok(()) }
}

/// What the commits of `branch` sit on, which are trunk's or another branch's and not made for this one.
fn under(git: &Git, store: &Store, branch: &str) -> Result<Vec<String>> {
    let trunk = git.trunk()?;
    let tracked = store.get(branch);
    let parent = tracked.map_or(&trunk, |t| &t.parent);
    let tip =
        Some(parent).filter(|parent| *parent != branch).and_then(|p| git.rev_parse(&git.newest(p)).ok());
    Ok(tracked.map(|t| t.base.clone()).into_iter().chain(tip).collect())
}

/// Where origin had `branch`: by git's own record, and by what was noted here of each push.
pub(super) fn accounts(git: &Git, store: &Store, branch: &str) -> [Vec<Stood>; 2] {
    let noted = store.get(branch).into_iter().flat_map(|t| &t.pushed).flat_map(|p| {
        let over = p.over.clone().map(|at| Stood { at, pushed: false });
        over.into_iter().chain([Stood { at: p.commit.clone(), pushed: true }])
    });
    let mut told = [git.stood_there(branch), noted.collect()];
    // What is under a fold that is there alone is no old version of what is here, until that is pulled.
    if let Some(fold) = super::lacks_fold(git, store, branch) {
        for s in told.iter_mut().flatten().filter(|s| s.pushed) {
            s.pushed = !git.is_ancestor(&fold.fold, &s.at);
        }
    }
    told
}

/// Where branches were when a push, a restack or a fold was asked for, and where origin had them, asked then.
#[derive(Debug, Default)]
pub(crate) struct Look {
    at: HashMap<String, Seen>,
    /// Why origin was not asked, and this is where it was last known to have them.
    unasked: Option<String>,
    /// Where origin has those of it that it had, once that was needed (`there_now`).
    now: std::sync::OnceLock<Option<HashMap<String, String>>>,
    /// Where origin has some otherwise than was known here, not yet written down.
    news: Vec<(String, Option<String>)>,
    /// A push goes only while origin has these as they were seen, though it sends none of them.
    still: Vec<String>,
    /// What is open from others' repositories, or why that could not be read.
    strangers: Option<std::result::Result<Strangers, String>>,
    /// The branches of others' open pull requests, where those were read already.
    others: HashSet<String>,
    /// It is for a push over what origin has, which others' pull requests may rest on.
    pub over: bool,
}

/// What somebody took off a branch on origin, and the one here does not have.
#[derive(Debug, Clone, Default)]
pub(super) struct TakenOff {
    once: Vec<String>,
    commits: Vec<Gone>,
}

impl TakenOff {
    /// Those of it that `here` still has, and the rest.
    pub fn part(self, git: &Git, here: &str) -> Result<(Vec<Commit>, Self)> {
        let (held, commits) = git.part_held(&self.once, self.commits, here)?;
        Ok((held.into_iter().map(|g| g.commit).collect(), Self { once: self.once, commits }))
    }

    pub fn is_nothing(&self) -> bool {
        self.commits.is_empty()
    }
}

/// What a push asks about first. It puts back on origin what somebody took off there, a commit or without one the
/// branch, or it sends what meets a stranger's open pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Back {
    pub branch: String,
    pub commit: Option<Commit>,
    pub theirs: Option<Theirs>,
    /// Nothing says whether it was taken off there.
    pub maybe: bool,
}

impl Back {
    /// The same as it is printed, in a sentence with no commit.
    pub(super) fn plain(&self) -> String {
        let Self { branch, commit, theirs, maybe } = self;
        match commit.as_ref().filter(|_| theirs.is_none()) {
            Some(c) => {
                let took = if *maybe { "may have taken" } else { "took" };
                format!(
                    "“{}” comes back on {branch}, where somebody {took} it off origin.",
                    c.message.subject
                )
            }
            None => format!("{self}."),
        }
    }

    /// Whether a yes to this one is a yes to `other`. For a stranger's it is to that pull request, as a fold makes
    /// its commits again.
    fn covers(&self, other: &Self) -> bool {
        self == other || self.theirs.as_ref().zip(other.theirs.as_ref()).is_some_and(|(a, b)| a.pr == b.pr)
    }
}

impl std::fmt::Display for Back {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { branch, commit, theirs, maybe } = self;
        if let Some(theirs) = theirs {
            return write!(f, "{branch}: {theirs}");
        }
        match commit {
            Some(c) if *maybe => write!(f, "Puts {} on {branch}, which may have lost it on origin", by_id(c)),
            Some(c) => write!(f, "Puts {} back on {branch}, which lost it on origin", by_id(c)),
            None => write!(f, "Puts {branch} back on origin, where somebody deleted it"),
        }
    }
}

/// A push was refused, as nobody was asked about these.
#[derive(Debug)]
pub struct PutsBack(pub Vec<Back>);

impl std::fmt::Display for PutsBack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (theirs, back): (Vec<&Back>, Vec<&Back>) = self.0.iter().partition(|b| b.theirs.is_some());
        theirs.iter().try_for_each(|b| write!(f, "{b}. "))?;
        if back.is_empty() {
            return write!(f, "Nothing was pushed, as nobody was asked whether that goes to origin");
        }
        let mut branches: Vec<&str> = back.iter().map(|b| b.branch.as_str()).collect();
        branches.dedup();
        for of in &branches {
            let here = back.iter().filter(|b| b.branch == **of);
            let maybe = here.clone().any(|b| b.maybe);
            match here.map(|b| b.commit.clone()).collect::<Option<Vec<Commit>>>() {
                Some(commits) => write!(f, "{}. ", taken_off(of, &commits, maybe))?,
                None => write!(f, "somebody deleted {of} on origin. ")?,
            }
        }
        write!(f, "Nothing was pushed, as nobody was asked whether that goes back")
    }
}

impl std::error::Error for PutsBack {}

/// What a person said yes to of a push. Without it nothing is rewritten that others have, or put back.
#[derive(Debug, Clone, Copy, Default)]
pub struct Yes<'a> {
    pub rewrite: &'a [String],
    pub puts_back: &'a [Back],
    /// The commit a push over origin was shown to send.
    pub commit: Option<&'a str>,
}

/// The branches that have another base on origin: each with origin's commit, and what that one's own commits sit on.
pub(super) type Rebased = Vec<(String, String, String)>;

impl Look {
    /// Asks origin, and takes in the commits it has that are not here yet. No ref is written by it.
    pub fn ask(git: &Git, branches: &[&str]) -> Result<Self> {
        let branches: Vec<&str> = branches.iter().copied().filter(|b| git.branch_exists(b)).collect();
        let to = git.pushes_to("origin")?;
        let mut there = git.remote_heads(&to, &branches).context("asking origin where its branches are")?;
        let known: HashMap<&str, _> = branches.iter().map(|b| (*b, git.remote_tip("origin", b))).collect();
        let absent = |git: &Git| {
            let new = there.iter().filter(|(b, at)| known[b.as_str()].as_ref() != Some(at));
            new.filter(|(_, at)| !git.has_commit(at)).map(|(b, _)| b.as_str()).collect::<Vec<_>>()
        };
        let new = absent(git);
        if !new.is_empty() {
            git.fetch_commits(&to, &new)?;
            if let Some(b) = absent(git).first() {
                bail!("{b} moved on origin while it was asked where it is; try again");
            }
        }
        let (mut look, store, trunk) = (Self::default(), Store::load(git)?, git.trunk()?);
        let landed_in = landed_in(git, &store, &to, &there)?;
        for b in branches {
            let over = there.remove(b);
            // At a push address of its own it is not what a fetch from origin finds.
            if to == "origin" && over != known[b] {
                look.news.push((b.to_string(), over.clone()));
            }
            // A fetch had this one there, whoever pushed it and with what. One that trunk has may be another of that
            // name, which merged long ago.
            let ours = |at: &String| {
                (git.is_ancestor(at, b) || git.was_at(b, at)) && !git.is_ancestor(at, &git.newest(&trunk))
            };
            let had = to == "origin" && over.is_none() && known[b].as_ref().is_some_and(ours);
            look.see(git, &store, b, (over, had), &landed_in)?;
        }
        crate::git::fault::step(|| "looked".into())?;
        Ok(look)
    }

    /// The same by what was last heard of origin, for a plan.
    pub fn known(git: &Git, branches: &[&str]) -> Result<Self> {
        let mut look = Self { unasked: Some("it was not asked".into()), ..Self::default() };
        let store = Store::load(git)?;
        for b in branches.iter().filter(|b| git.branch_exists(b)) {
            look.see(git, &store, b, (git.remote_tip("origin", b), false), &[])?;
            if look.is_gone(b) && !git.follows_on_origin(b) {
                look.not_deleted(b);
            }
        }
        Ok(look)
    }

    /// For what moves branches here, which goes on where origin cannot be asked.
    pub fn before_moving(git: &Git, branches: &[&str]) -> Result<Self> {
        let asked = match git.has_origin()? {
            true => Self::ask(git, branches),
            false => return Ok(Self { unasked: None, ..Self::known(git, branches)? }),
        };
        asked.or_else(|e| Ok(Self { unasked: Some(format!("{e:#}")), ..Self::known(git, branches)? }))
    }

    /// `over`: where origin has it, and whether it was known to have it.
    fn see(
        &mut self,
        git: &Git,
        store: &Store,
        branch: &str,
        (over, had): (Option<String>, bool),
        landed_in: &[String],
    ) -> Result<()> {
        let kept = store.get(branch);
        let sent = kept.and_then(|t| t.upstream.as_ref()).map(|u| &u.head);
        let commit = git.rev_parse(branch)?;
        let news = over.as_ref().map_or(Ok(Vec::new()), |at| news(git, store, branch, &commit, at))?;
        let another = match &over {
            Some(there) if !news.is_empty() => {
                reused::another(git, store, branch, (&commit, there), landed_in)?
            }
            _ => None,
        };
        let seen = Seen {
            commit: Id::of(&commit)?,
            over: over.as_deref().map(Id::of).transpose()?,
            news: subjects(&git.read_commits(&news)?),
            base: kept.and_then(|t| Id::of(&t.base).ok()),
            sent: sent.cloned(),
            gone: over.is_none() && (had || sent.is_some() || git.follows_its_own(branch)),
            under_merged: false,
            another: another.map(Box::new),
        };
        self.at.insert(branch.to_string(), seen);
        Ok(())
    }

    /// For what pushes: which strangers' pull requests are open.
    pub fn hear(&mut self, git: &Git, forge: &dyn Forge) {
        self.strangers = Some(Strangers::read(git, forge).map_err(|e| format!("{e:#}")));
    }

    /// The same for one that needs no more of them than whose a branch is.
    pub fn knows<'a>(&mut self, open: impl Iterator<Item = &'a PullRequest>) {
        self.others.extend(open.filter(|p| !p.author_is_me).map(|p| p.source_branch.clone()));
    }

    /// Somebody else has an open pull request from it.
    pub fn is_theirs(&self, branch: &str) -> bool {
        let read = self.strangers.as_ref().and_then(|read| read.as_ref().ok());
        self.others.contains(branch) || read.is_some_and(|read| read.new_from(branch, None).is_some())
    }

    /// The strangers' pull requests that a push of `branch` asks about, where `goes`, or only its commits do.
    pub fn theirs(&self, git: &Git, stack: &Store, branch: &str, goes: bool) -> Result<Vec<Back>> {
        let (Some(read), Some((tip, over))) = (&self.strangers, self.pair(branch)) else {
            return Ok(Vec::new());
        };
        let read = read.as_ref().map_err(|e| anyhow!("reading the open pull requests: {e}"))?;
        let met = read.met(git, stack, (branch, tip, if goes { over } else { Some(tip) }))?;
        let back = |t| Back { branch: branch.to_string(), commit: None, theirs: Some(t), maybe: false };
        let forced = read.rewritten(branch, self.rewrites(git, branch), self.over);
        Ok(met.into_iter().chain(forced).map(back).collect())
    }

    /// Says whose a branch is by now, of those that are about to be pushed, each with its pull request as it was read.
    pub fn taken_over<'a>(&self, goes: impl Iterator<Item = (&'a str, Option<u64>)>) -> Option<String> {
        let read = self.strangers.as_ref()?.as_ref().ok()?;
        let mut all = goes.filter_map(|(b, known)| Some((b, read.new_from(b, known)?)));
        all.next().map(|(b, p)| format!("{}'s open #{} is from {b} now", p.author, p.id))
    }

    pub fn unasked(&self) -> Option<&str> {
        self.unasked.as_deref()
    }

    /// The commit that goes and the tip it goes over.
    pub fn pair(&self, branch: &str) -> Option<(&str, Option<&str>)> {
        self.at.get(branch).map(|s| (&*s.commit, s.over.as_deref()))
    }

    /// Whether a push of it has something for origin.
    pub fn sends(&self, branch: &str) -> bool {
        self.pair(branch).is_some_and(|(at, over)| over != Some(at))
    }

    /// Whether a push of it replaces what origin has now, whatever a fetch heard last.
    pub fn rewrites(&self, git: &Git, branch: &str) -> bool {
        self.pair(branch).is_some_and(|(at, over)| over.is_some_and(|over| !git.is_ancestor(over, at)))
    }

    /// With what `other` saw of branches this one did not ask after.
    pub fn and(mut self, other: Self) -> Self {
        for (branch, seen) in other.at {
            self.at.entry(branch).or_insert(seen);
        }
        self
    }

    pub fn while_still(&mut self, branch: &str) {
        self.still.push(branch.to_string());
    }

    /// Somebody deleted it on origin, so a push would make it there again.
    pub fn is_gone(&self, branch: &str) -> bool {
        self.at.get(branch).is_some_and(|s| s.gone)
    }

    pub fn gone(&self) -> Vec<String> {
        self.at.iter().filter(|(_, s)| s.gone).map(|(b, _)| b.clone()).collect()
    }

    /// Nobody did: the host merged it, or no fetch says where it is.
    pub fn not_deleted(&mut self, branch: &str) {
        if let Some(seen) = self.at.get_mut(branch) {
            seen.gone = false;
        }
    }

    /// What origin has under this name, where that is another branch than the one here.
    pub fn another(&self, branch: &str) -> Option<&Another> {
        self.at.get(branch)?.another.as_deref()
    }

    /// Those that origin has with commits not here.
    pub fn with_news(&self) -> Vec<String> {
        self.at.iter().filter(|(_, s)| !s.news.is_empty()).map(|(b, _)| b.clone()).collect()
    }

    /// What it sat on merged.
    pub fn under_merged(&mut self, branch: &str) {
        if let Some(seen) = self.at.get_mut(branch) {
            seen.under_merged = true;
        }
    }

    /// This is what goes of it now.
    pub fn moved(&mut self, branch: &str, to: &str) -> Result<()> {
        if let Some(seen) = self.at.get_mut(branch) {
            (seen.commit, seen.base) = (Id::of(to)?, None);
        }
        Ok(())
    }

    /// Where origin has each of those it had, asked for all of them at once. None where it did not say.
    fn there_now(&self, git: &Git) -> Option<&HashMap<String, String>> {
        let ask = || {
            let had = self.at.iter().filter(|(_, seen)| seen.over.is_some()).map(|(b, _)| b.as_str());
            git.remote_heads("origin", &had.collect::<Vec<_>>()).ok()
        };
        self.now.get_or_init(ask).as_ref()
    }

    pub fn lacks(&self, git: &Git, branch: &str) -> Result<Vec<String>> {
        let Some(seen) = self.at.get(branch) else { return Ok(Vec::new()) };
        let lacks = seen.lacks(&Commits::of(git))?;
        // The host may have dropped it since it was heard of: there is then nothing to pull.
        let dropped = || self.there_now(git).is_some_and(|heads| !heads.contains_key(branch));
        Ok(if !lacks.is_empty() && self.unasked.is_some() && dropped() { Vec::new() } else { lacks })
    }

    /// Refuses the first of these that origin has commits of which it lacks.
    pub fn refuse_unpulled(&self, git: &Git, branches: &[&str]) -> Result<()> {
        for b in branches {
            if !self.lacks(git, b)?.is_empty() {
                self.at[*b].refuse(&Commits::of(git), b)?;
            }
        }
        Ok(())
    }

    /// What somebody took off `branch` on origin since a push from here: what of it is still here, and the rest.
    /// A commit that landed, or went down into one it sits on there, is not gone.
    pub(super) fn taken_off(
        &self,
        git: &Git,
        stack: &Store,
        branch: &str,
    ) -> Result<(Vec<Commit>, TakenOff)> {
        let Some(Seen { commit, .. }) = self.at.get(branch) else { return Ok(Default::default()) };
        self.lost(git, stack, branch)?.part(git, commit)
    }

    /// The same that is here, and which of `mine`, newest first, have it in them.
    fn held_by(
        &self,
        git: &Git,
        stack: &Store,
        branch: &str,
        mine: &[String],
    ) -> Result<(Vec<Commit>, Vec<String>)> {
        let held = self.taken_off(git, stack, branch)?.0;
        if held.is_empty() {
            return Ok(Default::default());
        }
        let lost = self.lost(git, stack, branch)?;
        let holds = |at: &str| -> Result<usize> { Ok(lost.clone().part(git, at)?.0.len()) };
        let mut carry = Vec::new();
        for c in mine {
            if holds(c)? > holds(&format!("{c}^"))? {
                carry.push(c.clone());
            }
        }
        Ok((held, if carry.is_empty() { mine.to_vec() } else { carry }))
    }

    fn lost(&self, git: &Git, stack: &Store, branch: &str) -> Result<TakenOff> {
        let Some(Seen { over: Some(now), sent, .. }) = self.at.get(branch) else {
            return Ok(TakenOff::default());
        };
        let noted = stack.get(branch);
        let mut there = noted.map(Tracked::once_there).unwrap_or_default();
        there.extend(sent.as_deref().filter(|at| !there.contains(at)));
        let (mut once, is_guess) = git.had_since_push(branch, &there);
        once.extend(noted.and_then(|t| t.kept.clone()).filter(|at| git.has_commit(at)));
        if once.iter().all(|at| **at == **now) || git.sent_unheard(branch, now, &once) {
            return Ok(TakenOff::default());
        }
        let below = stack.ancestors(branch);
        let lowest = below.first().map_or(branch, String::as_str);
        let bottom = stack.get(lowest).and_then(|t| parent_tip(git, &t.parent).ok()).map(|onto| onto.tip);
        // By a guess all that is here was there, and what a rebase onto a newer trunk brought was not.
        let trunk = || git.trunk().ok().and_then(|trunk| git.remote_tip("origin", &trunk));
        let bottom = bottom.or_else(|| is_guess.then(trunk).flatten());
        let on_origin = below.iter().filter_map(|b| match self.pair(b) {
            Some((_, over)) => over.map(str::to_string),
            None => git.remote_tip("origin", b),
        });
        let under: Vec<String> = bottom.into_iter().chain(on_origin).collect();
        let now: Vec<&str> = [&**now].into_iter().chain(under.iter().map(String::as_str)).collect();
        Ok(TakenOff { commits: git.commits_gone(&once, &now)?, once })
    }

    /// What a push of these asks about first.
    pub fn puts_back(&self, git: &Git, stack: &Store, branches: &[&str]) -> Result<Vec<Back>> {
        let mut all = Vec::new();
        for b in branches {
            let maybe = is_kept(stack, b);
            let back = |commit| Back { branch: b.to_string(), commit, theirs: None, maybe };
            if self.is_gone(b) {
                all.push(back(None));
            }
            all.extend(self.taken_off(git, stack, b)?.0.into_iter().map(|c| back(Some(c))));
            all.extend(self.theirs(git, stack, b, true)?);
        }
        Ok(all)
    }

    /// Refuses a push of these that asks about more than is in `told`.
    pub fn refuse_untold(&self, git: &Git, stack: &Store, branches: &[&str], told: &[Back]) -> Result<()> {
        let mut untold = self.puts_back(git, stack, branches)?;
        untold.retain(|b| !told.iter().any(|t| t.covers(b)));
        if untold.is_empty() { Ok(()) } else { Err(PutsBack(untold).into()) }
    }

    /// Refuses what would put `branch` back, or what somebody took off it on origin. What is dropped here too is
    /// given back: it may come again from one it sits on.
    pub(super) fn refuse_taken_off(&self, git: &Git, stack: &Store, branch: &str) -> Result<TakenOff> {
        if self.is_gone(branch) {
            bail!("somebody deleted {branch} on origin. {}", send_again_or_delete(&[branch]));
        }
        let (held, rest) = self.taken_off(git, stack, branch)?;
        if !held.is_empty() {
            bail!("{}. {}", taken_off(branch, &held, is_kept(stack, branch)), self.put_back_or_drop(branch));
        }
        Ok(rest)
    }

    fn put_back_or_drop(&self, branch: &str) -> String {
        if self.is_theirs(branch) { drop_too(&[branch]) } else { put_back_or_drop(&[branch]) }
    }

    /// Those of `order` that were rebased on origin onto what their parent here is at, or onto its copy of that.
    pub fn rebased(&self, git: &Git, store: &Store, order: &[String]) -> Result<Rebased> {
        let mut all = Rebased::new();
        for b in order {
            let (Some(t), Some(seen)) = (store.get(b), self.at.get(b)) else { continue };
            let Some(onto) = seen.rebased(&Commits::of(git))? else { continue };
            // Anything else under it is somebody's, and would go with the next restack.
            let under = all.iter().any(|(p, at, _)| *p == t.parent && *at == *onto)
                || parent_tip(git, &t.parent).is_ok_and(|under| git.is_ancestor(&onto, &under.tip));
            if let Some(over) = seen.over.as_ref().filter(|_| under) {
                all.push((b.clone(), over.to_string(), onto.to_string()));
            }
        }
        Ok(all)
    }

    /// Origin's copy is the one here now.
    pub fn taken(&mut self, branch: &str) {
        if let Some(seen) = self.at.get_mut(branch)
            && let Some(over) = &seen.over
        {
            (seen.commit, seen.news, seen.base) = (over.clone(), Vec::new(), None);
        }
    }

    /// What it saw of any other is for this press alone: a restack goes by where those were last heard to be.
    pub fn keeps_to(&mut self, branches: &[String]) {
        self.news.retain(|(b, _)| branches.contains(b));
    }

    /// Writes down where origin has what it was asked of, as a fetch does.
    pub fn note(&mut self, git: &Git) {
        for (branch, at) in self.news.drain(..) {
            git.note_fetched("origin", &branch, at.as_deref());
        }
    }

    fn goes(&self, branches: &[&str]) -> Result<Vec<(String, Seen)>> {
        if let Some(why) = &self.unasked {
            bail!("{why}");
        }
        let seen = |b: &&str| {
            Ok((b.to_string(), self.at.get(*b).context(format!("{b}: no such branch here"))?.clone()))
        };
        branches.iter().map(seen).collect()
    }
}

/// Where `to` has what each of `there` may have landed in, for those that may be another branch there now.
fn landed_in(git: &Git, store: &Store, to: &str, there: &HashMap<String, String>) -> Result<Vec<String>> {
    let mut onto = Vec::new();
    for (b, at) in there {
        if git.has_commit(at) && reused::may_be(git, store, b, (&git.rev_parse(b)?, at)) {
            onto.extend(reused::lands_in(git, store, b)?);
        }
    }
    onto.sort();
    onto.dedup();
    let heads = git.remote_heads(to, &onto.iter().map(String::as_str).collect::<Vec<_>>())?;
    let new: Vec<&str> =
        heads.iter().filter(|(_, at)| !git.has_commit(at)).map(|(b, _)| b.as_str()).collect();
    if !new.is_empty() {
        git.fetch_commits(to, &new)?;
    }
    Ok(heads.into_values().filter(|at| git.has_commit(at)).collect())
}

/// Every push of branches, once for each stack: judged as it goes, whole.
pub(super) fn upload(git: &Git, look: &mut Look, branches: &[&str], yes: &Yes) -> Result<()> {
    look.note(git);
    let goes = look.goes(branches)?;
    guard_shared(&Commits::of(git), &goes, &Guarded::of(git), yes.rewrite)?;
    goes.iter().try_for_each(|(b, seen)| seen.refuse(&Commits::of(git), b))?;
    look.refuse_untold(git, &Store::load(git)?, branches, yes.puts_back)?;
    send(git, look, &goes)
}

/// The same over what the person was shown would be gone.
pub(super) fn upload_over(git: &Git, look: &mut Look, branch: &str, yes: &Yes) -> Result<()> {
    look.note(git);
    let goes = look.goes(&[branch])?;
    guard_shared(&Commits::of(git), &goes, &Guarded::of(git), yes.rewrite)?;
    look.refuse_untold(git, &Store::load(git)?, &[branch], yes.puts_back)?;
    send(git, look, &goes)
}

/// What somebody did to a branch on origin.
#[derive(Debug, Default)]
pub(super) struct Since {
    pub put_on: Vec<Commit>,
    pub taken_off: Vec<Commit>,
    pub deleted: bool,
}

/// What somebody did to `branch` there since `look`, asked of origin once more.
pub(super) fn since(git: &Git, look: &Look, branch: &str) -> Result<Option<Since>> {
    let (here, was) = look.pair(branch).context("it was not looked at")?;
    let mut now = Look::ask(git, &[branch])?;
    now.note(git);
    let now = now.pair(branch).and_then(|(_, over)| over.map(str::to_string));
    Ok(match (was, now) {
        (None, None) => None,
        (Some(_), None) => Some(Since { deleted: true, ..Since::default() }),
        (was, Some(now)) if was.unwrap_or(here) == now => None,
        (was, Some(now)) => Some(Since {
            put_on: git.commits_lacked(was.unwrap_or(here), &now)?,
            taken_off: was.map_or(Ok(Vec::new()), |was| git.commits_lacked(&now, was))?,
            deleted: false,
        }),
    })
}

/// The branches other work lands on.
struct Guarded {
    trunk: Option<String>,
    all: Vec<String>,
}

impl Guarded {
    fn of(git: &Git) -> Self {
        Self { trunk: git.trunk().ok(), all: shared_branches(git) }
    }
}

fn guard_shared(
    commits: &Commits<'_>,
    goes: &[(String, Seen)],
    guarded: &Guarded,
    rewrite: &[String],
) -> Result<()> {
    for (b, Seen { commit, over, .. }) in goes {
        let Some(over) = over.as_ref().filter(|over| !commits.holds(commit, over)) else { continue };
        if !bases::named(&guarded.all, b) || rewrite.contains(b) {
            continue;
        }
        let lost = commits.subjects(commit, over).unwrap_or_default();
        let kind = if guarded.trunk.as_ref() == Some(b) { Shared::Trunk } else { Shared::Base };
        return Err(RewritesShared { branch: b.clone(), kind, lost }.into());
    }
    Ok(())
}

/// Somebody pushed these branches after origin was asked where they are.
#[derive(Debug)]
pub(super) struct MovedThere(pub Vec<String>);

impl std::fmt::Display for MovedThere {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let was = if self.0.len() == 1 { "it was" } else { "they were" };
        write!(f, "{} moved on origin after this began, so {was} not pushed", self.0.join(", "))
    }
}

impl std::error::Error for MovedThere {}

/// What became of a push is not known, or not for good.
#[derive(Debug)]
pub(crate) struct MayLand(pub String);

impl std::fmt::Display for MayLand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MayLand {}

impl MayLand {
    /// Whether git says of a push that failed that it broke off, and not that somebody refused it.
    pub fn was_cut(said: &str) -> bool {
        let broke = |l: &str| l.starts_with("fatal:") || l.contains("failed: fatal:");
        said.lines().any(|l| broke(l) || l.contains("RPC failed") || l.contains("[remote failure]"))
    }
}

/// How git says that a lease did not hold.
const STALE: &str = "stale info";

/// One push. What is written down of it is what origin took.
fn send(git: &Git, look: &mut Look, goes: &[(String, Seen)]) -> Result<()> {
    let all = goes.iter().map(|(branch, seen)| Send {
        branch,
        commit: seen.commit.to_string(),
        over: seen.over.as_deref().map(str::to_string),
    });
    let mut all: Vec<Send> = all.collect();
    let new: Vec<Send> = all.iter().filter(|s| s.over.as_ref() != Some(&s.commit)).cloned().collect();
    let still = look.still.iter().filter_map(|branch| {
        let over = look.pair(branch)?.1?.to_string();
        Some(Send { branch, commit: over.clone(), over: Some(over) })
    });
    let refused = match new.is_empty() {
        true => Vec::new(),
        false => {
            let with = new.iter().cloned().chain(still).collect::<Vec<_>>();
            let mut refused = git.upload("origin", &with)?;
            refused.retain(|r| !look.still.contains(&r.branch) || r.reason.contains(STALE));
            ask_of_unsure(git, &new, refused).inspect_err(|e| {
                if e.is::<MayLand>()
                    && let Err(e) = record_sent(git, &new)
                {
                    tracing::warn!(target: "murdock::stack", "what may have gone up is not noted: {e:#}");
                }
            })?
        }
    };
    all.retain(|s| refused.iter().all(|r| r.branch != s.branch));
    for s in &all {
        let seen = look.at.get_mut(s.branch).expect("it was looked at");
        (seen.over, seen.news) = (Some(seen.commit.clone()), Vec::new());
    }
    record(git, &all, &new)?;
    // The rest of a push that goes whole or not at all is refused for the one that was.
    let Some(r) = refused.iter().find(|r| !r.reason.contains("atomic")).or(refused.first()) else {
        return Ok(());
    };
    if r.reason.contains(STALE) {
        let moved = refused.iter().filter(|r| r.reason.contains(STALE)).map(|r| r.branch.clone());
        return Err(MovedThere(moved.collect()).into());
    }
    if r.ours {
        let same = refused.iter().filter(|o| o.reason == r.reason).map(|o| o.branch.as_str());
        bail!("{}: not pushed. {}", same.collect::<Vec<_>>().join(", "), r.reason);
    }
    bail!("origin refused {}: {}", r.branch, r.reason)
}

fn cannot_ask(why: &str) -> anyhow::Error {
    MayLand(format!("origin may have taken this push, and cannot be asked. {why}")).into()
}

fn may_still(why: &str) -> anyhow::Error {
    let says = "origin said nothing of this push. It had not taken it when asked, and may still if it was on its way";
    MayLand(format!("{says}. {why}")).into()
}

/// What origin did not take. Where its answer is not this git's own no, it is asked what it has, once, and the
/// push is not made again.
fn ask_of_unsure(git: &Git, sent: &[Send], refused: Vec<Refused>) -> Result<Vec<Refused>> {
    if refused.iter().all(|r| r.ours) {
        return Ok(refused);
    }
    let names: Vec<&str> = sent.iter().map(|s| s.branch).collect();
    let why = |r: &Refused| format!("{}: {}", names.join(", "), r.reason);
    let there = git.pushes_to("origin").and_then(|to| git.remote_heads(&to, &names));
    let Ok(there) = there else {
        return Err(cannot_ask(&why(&refused[0])));
    };
    let (went, mut not): (Vec<Refused>, Vec<Refused>) = refused
        .into_iter()
        .partition(|r| sent.iter().any(|s| s.branch == r.branch && there.get(s.branch) == Some(&s.commit)));
    for s in sent.iter().filter(|s| went.iter().any(|r| r.branch == s.branch)) {
        if let Err(e) = git.note_pushed("origin", s.branch, &s.commit) {
            tracing::warn!(target: "murdock::stack", "{}: origin took it, which is not noted: {e:#}", s.branch);
        }
    }
    // One that moved while the hooks here ran. Origin may say of none of them which it was.
    for r in not.iter_mut().filter(|r| r.said) {
        let sent = sent.iter().find(|s| s.branch == r.branch);
        if sent.is_some_and(|s| s.over.as_ref() != there.get(s.branch)) {
            r.reason = STALE.into();
        }
    }
    match not.iter().find(|r| !r.said) {
        Some(r) => Err(may_still(&why(r))),
        None => Ok(not),
    }
}

/// Origin may yet have these, and then from here, though nothing here heard of it.
fn record_sent(git: &Git, sent: &[Send]) -> Result<()> {
    let mut store = Store::load(git)?;
    for s in sent {
        if let Some(t) = store.branches.get_mut(s.branch) {
            t.put(&s.commit, s.over.as_deref());
        }
    }
    store.save(git, "a push that got no answer")
}

/// `all` is what origin has as it is here, and `new` what a push asked it to take.
fn record(git: &Git, all: &[Send], new: &[Send]) -> Result<()> {
    let names: Vec<&str> = all.iter().map(|s| s.branch).collect();
    if let Err(e) = git.follow_remote("origin", &names) {
        tracing::warn!(target: "murdock::stack", "{}: no upstream was set: {e:#}", names.join(", "));
    }
    let mut store = Store::load(git)?;
    let mut moved = Vec::new();
    for Send { branch, commit, over } in all {
        let Some(t) = store.branches.get_mut(*branch) else { continue };
        let was = t.upstream.clone();
        let sent = new.iter().any(|s| s.branch == *branch);
        if sent {
            t.put(commit, over.as_deref());
        }
        t.in_sync(branch, commit);
        if sent || t.upstream != was {
            moved.push(*branch);
        }
    }
    if moved.is_empty() {
        return Ok(());
    }
    store.save(git, &format!("push {}", moved.join(", ")))
}
