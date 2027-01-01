//! What origin has of a branch, taken in here. It is worked out in memory first, so a pull that would lose a commit
//! made here and never sent, or meets a conflict, moves nothing until a person picked (`docs/stacking-model.md`
//! decision 7).

use anyhow::{Result, anyhow, bail, ensure};

use super::exact::{Own, accounts, news, own};
use super::plan::{self, Pin};
use super::reused::{self, Another};
use super::{Store, guard_worktree, lacks_fold, said};
use crate::forge::Forge;
use crate::git::journal::Recording;
use crate::git::{Commit, Git, Move, NotThere, Replay, twelve};
use crate::progress;
use crate::text::in_quotes;

/// What becomes of the commits that were made here and never sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Take {
    /// They leave the branch, which is then as origin has it.
    Theirs,
    Both,
}

/// What goes on top of what, where both stay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Way {
    /// What was made here since, on origin's.
    MineOnTop,
    /// What somebody put on origin, on what was rewritten here.
    TheirsOnTop,
}

#[derive(Debug)]
pub(super) enum Pulls {
    Nothing { why: String, held: bool },
    Takes(Box<Takes>),
}

#[derive(Debug)]
pub(super) struct Takes {
    pub from: String,
    /// What comes of somebody else's, newest first.
    pub news: Vec<String>,
    pub own: Own,
    /// What origin has still of what was dropped or rewritten here, newest first.
    pub old: Vec<String>,
    /// Both together, or why they do not go. None where nothing here is mine alone: then it is origin's and no question.
    pub both: Option<(Way, Result<String>)>,
    /// What origin has is another branch of that name.
    pub another: Option<Another>,
}

/// Why the two do not go together, and what a person can do about it.
#[derive(Debug)]
pub(super) struct Apart {
    pub why: String,
    then: String,
}

impl std::fmt::Display for Apart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}. {}", self.why, self.then)
    }
}

impl std::error::Error for Apart {}

/// Nobody picked what becomes of commits that may have been taken off origin.
#[derive(Debug)]
pub struct Unpicked(String);

impl std::fmt::Display for Unpicked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}. Pick what becomes of mine first", self.0)
    }
}

impl std::error::Error for Unpicked {}

fn apart<T>(why: String, then: impl Into<String>) -> Result<T> {
    Err(Apart { why, then: then.into() }.into())
}

impl Takes {
    /// What is picked where nobody picked: nothing of anybody's is lost where that goes by itself. None where only a
    /// person can say.
    pub fn first(&self) -> Option<Take> {
        match &self.both {
            _ if self.alone() => Some(Take::Theirs),
            Some(_) if self.another.is_some() => None,
            Some(_) if self.own.unknown => None,
            Some((_, Ok(_))) => Some(Take::Both),
            _ => Some(Take::Theirs),
        }
    }

    /// Origin has nothing new, and nothing of mine is left beside what they took off: there is one way to pull.
    pub fn alone(&self) -> bool {
        !self.own.reworded.is_empty() && self.own.rest().is_empty()
    }

    /// Whether what a pull keeps of mine may have been taken off there, which the next push then asks about.
    pub fn keeps_unknown(&self, take: Take) -> bool {
        take == Take::Both && self.own.unknown && self.own.reworded.is_empty()
    }

    /// Why a person has to pick.
    pub fn not_known(&self, git: &Git) -> Result<String> {
        if let Some(another) = &self.another {
            return Ok(another.says());
        }
        let of = if self.own.reworded.is_empty() { &self.own.mine } else { &self.own.carry };
        let of: Vec<String> = of.iter().rev().cloned().collect();
        Ok(said::not_known(&git.read_commits(&of)?))
    }

    /// What a pull that nobody picked for says where it moves nothing.
    pub fn stays(&self, branch: &str) -> Option<String> {
        let n = self.own.reworded.len();
        let still = said::has_still(branch, n, self.own.unknown);
        (n > 0).then(|| format!("Nothing to pull into {branch}: origin has nothing new. {still}"))
    }

    /// Where the branch then is.
    pub fn to<'a>(&'a self, take: Take, remote: &'a str) -> &'a str {
        match (take, &self.both) {
            (Take::Both, Some((_, Ok(to)))) => to,
            _ => remote,
        }
    }

    pub fn came(&self, git: &Git) -> Result<Vec<Commit>> {
        git.read_commits(&self.news)
    }

    /// Those of mine that leave the branch, oldest first.
    pub fn leaves(&self, take: Take) -> Vec<String> {
        match take {
            Take::Theirs => self.own.mine.iter().rev().cloned().collect(),
            Take::Both => self.own.carry.iter().rev().cloned().collect(),
        }
    }
}

/// What a pull of `remote`, where origin has `branch`, does.
pub(super) fn worked_out(git: &Git, store: &Store, branch: &str, remote: &str) -> Result<Pulls> {
    let nothing =
        |why: &str, held| Pulls::Nothing { why: format!("Nothing to pull into {branch}: {why}"), held };
    let from = git.rev_parse(branch)?;
    let (ahead, behind) = (git.is_ancestor(remote, &from), git.is_ancestor(&from, remote));
    let own = if from == remote { Own::default() } else { own(git, store, branch, &from, remote)? };
    let news = match (ahead, behind) {
        (true, _) => Vec::new(),
        (_, true) => git.only_in(remote, &[&from], None)?,
        _ => news(git, store, branch, &from, remote)?,
    };
    if news.is_empty() && !own.reworded.is_empty() {
        let rest = Own { mine: own.rest(), gone: own.carry.clone(), ..Own::default() };
        let on_top = match rest.mine.is_empty() {
            true => Ok(from.clone()),
            false => mine_on_top(git, store, branch, (&from, remote, &news, &rest)),
        };
        let both = Some((Way::MineOnTop, on_top));
        return Ok(Pulls::Takes(Box::new(Takes { from, news, own, old: Vec::new(), both, another: None })));
    }
    if news.is_empty() && own.gone.is_empty() {
        return Ok(match ahead {
            true => nothing("origin has nothing new", true),
            false => {
                nothing(&format!("what origin has more is from before you rewrote {branch} here"), false)
            }
        });
    }
    let of = (&*from, remote, &news[..], &own);
    let old = rewritten(git, store, branch, of)?;
    let both = match (own.mine.is_empty(), old.is_empty()) {
        (true, true) => None,
        (_, false) => Some((Way::TheirsOnTop, theirs_on_top(git, store, branch, of))),
        (false, true) => Some((Way::MineOnTop, mine_on_top(git, store, branch, of))),
    };
    let another = reused::another(git, store, branch, (&from, remote), &[])?;
    Ok(Pulls::Takes(Box::new(Takes { from, news, own, old, both, another })))
}

/// Here, origin's, what is news of that, and what is not there.
type Of<'a> = (&'a str, &'a str, &'a [String], &'a Own);

/// What origin has of an older version of the branch, with `news` on top of it, and the branch here was rid of. None
/// while a fold that is on origin alone waits to be pulled, nor where all that is here was on origin and part of it was
/// taken off there.
fn rewritten(git: &Git, store: &Store, branch: &str, (from, remote, news, own): Of) -> Result<Vec<String>> {
    if own.mine.is_empty() && !own.gone.is_empty() {
        return Ok(Vec::new());
    }
    let mut old = git.only_in(remote, &[from], None)?;
    old.retain(|c| !news.contains(c));
    // One that was put on another base is here still.
    if old.is_empty() || lacks_fold(git, store, branch).is_some() {
        return Ok(Vec::new());
    }
    let old = git.not_kept(&old, &own.all)?;
    if old.is_empty() {
        return Ok(old);
    }
    let mut had = git.stood_at(branch);
    had.extend(accounts(git, store, branch).into_iter().flatten().filter(|s| s.pushed).map(|s| s.at));
    had.extend(store.get(branch).and_then(|t| t.upstream.as_ref()).map(|u| u.head.clone()));
    let on_it = git.only_in(remote, &[from], Some("--first-parent"))?.iter().any(|at| had.contains(at));
    Ok(if on_it { old } else { Vec::new() })
}

/// The commits made here stay as they are, but for what somebody took off there, and the `news` origin has come on top.
fn theirs_on_top(git: &Git, store: &Store, branch: &str, (from, remote, news, own): Of) -> Result<String> {
    if !store.is_tracked(branch) {
        let why = "it was rewritten here and is in no stack, so its next push would not know what was pulled";
        return apart(why.into(), "Track it first, then pull again");
    }
    no_merge(git, news)?;
    let stays = without_gone(git, from, own)?;
    let theirs: Vec<String> = news.iter().rev().cloned().collect();
    let (to, left_out) = match git.put_on(&stays, &theirs, true)? {
        (Replay::Done(to), left_out) => (to, left_out),
        (Replay::Conflict(clash), _) => {
            return apart(
                format!(
                    "{} from origin conflicts with what is here, in {}",
                    in_quotes(&clash.subject),
                    clash.files.join(", ")
                ),
                format!(
                    "Pull only theirs, or bring it in by hand: `git cherry-pick {}` on {branch}, and force push \
                     after that",
                    named(git, branch, remote, &theirs)?
                ),
            );
        }
    };
    // Each is one that nothing here has the words of.
    if let Some(lost) = left_out.first() {
        return apart(
            format!(
                "what {} changes is here already under other words, so its message would be lost",
                in_quotes(&title(git, lost)?)
            ),
            "Put its words in yours, then force push",
        );
    }
    Ok(to)
}

/// `from` with none of what was on origin and is gone there.
fn without_gone(git: &Git, from: &str, own: &Own) -> Result<String> {
    let Some(low) = own.all.iter().rposition(|c| own.gone.contains(c)) else { return Ok(from.to_string()) };
    let stay: Vec<String> = own.all[..low].iter().rev().filter(|c| !own.gone.contains(c)).cloned().collect();
    no_merge(git, &stay)?;
    let (put, left_out) = git.put_on(&git.rev_parse(&format!("{}^", own.all[low]))?, &stay, true)?;
    match (put, left_out.first()) {
        (Replay::Done(to), None) => Ok(to),
        (Replay::Done(_), Some(lost)) => apart(
            format!(
                "{} changes nothing without what somebody took off on origin",
                in_quotes(&title(git, lost)?)
            ),
            "Pull only theirs",
        ),
        (Replay::Conflict(clash), _) => apart(
            format!(
                "{} is built on what somebody took off on origin, in {}",
                in_quotes(&clash.subject),
                clash.files.join(", ")
            ),
            "Pull only theirs",
        ),
    }
}

/// `commits`, oldest first, as `git cherry-pick` takes them.
fn named(git: &Git, branch: &str, remote: &str, commits: &[String]) -> Result<String> {
    let below = format!("{}^", commits[0]);
    Ok(match git.only_in(remote, &[&below], None)?.len() == commits.len() {
        true => format!("{}..origin/{branch}", twelve(&git.rev_parse(&below)?)),
        false => commits.iter().map(|c| twelve(c)).collect::<Vec<_>>().join(" "),
    })
}

/// What was made here and never sent goes on top of what origin has.
fn mine_on_top(git: &Git, store: &Store, branch: &str, (from, remote, _, own): Of) -> Result<String> {
    if own.unknown && !store.is_tracked(branch) {
        let why = "they may have been taken off origin and it is in no stack, so its next push would not ask about them";
        return apart(why.into(), "Track it first, then pull again");
    }
    let mine: Vec<String> = own.mine.iter().rev().cloned().collect();
    no_merge(git, &mine)?;
    let (to, left_out) = match git.put_on(remote, &mine, true)? {
        (Replay::Done(to), left_out) => (to, left_out),
        (Replay::Conflict(clash), left_out) => {
            refuse_wordless(git, &left_out, (from, remote))?;
            // By where mine begin: a plain rebase takes older ones along, and drops one whose change is there.
            let below = git.rev_parse(&format!("{}^", mine[0]))?;
            // With one between them that they took off, it would come along.
            let then = match gone_over(git, own, &mine[0]) {
                true => "Pull only theirs".to_string(),
                false => format!(
                    "Pull only theirs, or put yours on top by hand: `git rebase --onto origin/{branch} {} {branch}`",
                    twelve(&below)
                ),
            };
            let (what, files) = (in_quotes(&clash.subject), clash.files.join(", "));
            return apart(format!("{what} conflicts with what origin has, in {files}"), then);
        }
    };
    refuse_wordless(git, &left_out, (from, remote))?;
    Ok(to)
}

/// Whether one that was taken off on origin sits over `low` here.
fn gone_over(git: &Git, own: &Own, low: &str) -> bool {
    own.gone.iter().any(|c| git.is_ancestor(low, c))
}

fn no_merge(git: &Git, commits: &[String]) -> Result<()> {
    for commit in commits {
        if git.parents(commit)?.len() > 1 {
            let what = in_quotes(&title(git, commit)?);
            return apart(
                format!("{what} is a merge, which cannot be put on top of another commit as it is"),
                "Bring the two together with git",
            );
        }
    }
    Ok(())
}

fn title(git: &Git, commit: &str) -> Result<String> {
    Ok(git.message_of(commit)?.lines().next().unwrap_or_default().to_string())
}

/// What changes nothing on top of origin's is left out: its change is there. Its message has to be there too, on it.
fn refuse_wordless(git: &Git, left_out: &[String], (from, remote): (&str, &str)) -> Result<()> {
    match git.not_kept(left_out, &git.only_in(remote, &[from], None)?)?.first() {
        Some(lost) => apart(
            format!(
                "what {} changes is on origin already, so its message would be lost",
                in_quotes(&title(git, lost)?)
            ),
            "Pull only theirs, or force push to keep yours",
        ),
        None => Ok(()),
    }
}

/// What a person saw before a pull.
#[derive(Clone, Copy)]
enum Saw<'a> {
    /// Where the branch stood in the plan: that runs, or nothing.
    Plan(&'a Pin),
    /// Nothing, as the pull was typed. It drops only what somebody took off origin, says which after, and stops with
    /// [`Unpicked`] where only a person can say what becomes of mine.
    Nothing,
}

/// Takes in what origin has, and keeps every commit that was made here and never sent, or moves nothing.
/// Where only a person can say what becomes of mine it stops with [`Unpicked`].
pub fn pull_remote(git: &Recording, branch: &str) -> Result<String> {
    pull(git, branch, None, Saw::Nothing)
}

/// The last copies that [`pull_remote`] lets go of (`alone::last_of`), a line each. It is asked before the pull.
pub fn pull_drops(git: &Git, forge: &dyn Forge, branch: &str) -> Result<Vec<String>> {
    let store = Store::load(git)?;
    if store.let_go.is_empty() {
        return Ok(Vec::new());
    }
    reused::hear(git, branch)?;
    let Some(there) = git.remote_tip("origin", branch) else { return Ok(Vec::new()) };
    match worked_out(git, &store, branch, &there)? {
        Pulls::Nothing { .. } => Ok(Vec::new()),
        Pulls::Takes(takes) => {
            super::alone::drops_to(git, forge, &store, branch, takes.to(Take::Both, &there))
        }
    }
}

/// What [`pull_remote`] says where it would move nothing, without a fetch.
pub fn stays(git: &Git, branch: &str) -> Result<Option<String>> {
    let Some(remote) = git.remote_tip("origin", branch) else { return Ok(None) };
    Ok(match worked_out(git, &Store::load(git)?, branch, &remote)? {
        Pulls::Nothing { why, .. } => Some(why),
        Pulls::Takes(takes) => takes.stays(branch),
    })
}

/// The same as a person picked, or was shown with nothing to pick. `seen`: where the branch stood then.
pub fn pull_as(git: &Recording, branch: &str, take: Option<Take>, seen: &Pin) -> Result<String> {
    pull(git, branch, take, Saw::Plan(seen))
}

fn pull(git: &Recording, branch: &str, take: Option<Take>, saw: Saw) -> Result<String> {
    guard_worktree(git)?;
    let gone = |e: anyhow::Error| match e.is::<NotThere>() {
        true => anyhow!("origin/{branch} is gone"),
        false => e,
    };
    let knew = reused::known(git, branch).ok().flatten().is_some();
    progress::run(plan::title::fetch(branch), || reused::hear(git, branch).map_err(gone))?;
    let mut store = Store::load(git)?;
    let Some(remote) = git.remote_tip("origin", branch) else {
        bail!("origin/{branch} is gone");
    };
    let mut takes = match worked_out(git, &store, branch, &remote)? {
        Pulls::Nothing { why, held } => {
            if held && took(git, &mut store, branch, &remote) {
                store.save(git, &format!("pull {branch}: origin {} is already in it", twelve(&remote)))?;
            }
            return Ok(why);
        }
        Pulls::Takes(takes) => takes,
    };
    if let Saw::Plan(seen) = saw {
        ensure!(seen.here(branch) == Some(&takes.from), plan::Moved);
        // The plan did not say so.
        ensure!(knew || takes.another.is_none() || takes.both.is_none(), plan::Moved);
    }
    if let Saw::Plan(seen) = saw
        && let Some(was) = seen.on_origin(branch).filter(|was| *was != remote)
    {
        // Taken off origin since the plan, which did not say that it goes here too.
        let gone = |own: &Own| -> Vec<String> {
            own.gone.iter().chain(own.reworded.iter().map(|c| &c.sha)).cloned().collect()
        };
        let told = match worked_out(git, &store, branch, was)? {
            Pulls::Nothing { .. } => Vec::new(),
            Pulls::Takes(then) => gone(&then.own),
        };
        ensure!(gone(&takes.own).iter().all(|c| told.contains(c)), plan::Moved);
    }
    if take.is_none() || takes.alone() && take == Some(Take::Both) {
        if let Some(stays) = takes.stays(branch) {
            return Ok(stays);
        }
        if takes.first().is_none() {
            return Err(Unpicked(takes.not_known(git)?).into());
        }
    }
    let take = take.unwrap_or(Take::Both);
    let (to, way) = match (take, takes.both.take()) {
        (Take::Both, Some((way, to))) => (to.map_err(|why| not_pulled(branch, &why))?, Some(way)),
        _ => (remote.clone(), None),
    };
    let leaves = git.read_commits(&takes.leaves(take))?;
    let came = takes.came(git)?;
    let gone = takes.own.gone.len() + takes.own.reworded.len();
    let step = progress::step(plan::title::pull(branch, &came, gone));
    let from = takes.from.clone();
    let moves: Vec<Move> =
        (from != to).then(|| Move { branch: branch.to_string(), from, to: to.clone() }).into_iter().collect();
    // With the branch, or a push would not know of what was pulled.
    let mut noted = took(git, &mut store, branch, &remote);
    noted |= carries_none(git, &mut store, branch, (&takes.from, &leaves), &takes.own)?;
    noted |= sits_on(git, &mut store, branch, &to)?;
    // The next push asks about what nobody can say of now, and about nothing that has left.
    let kept = takes.keeps_unknown(take).then(|| to.clone());
    if let Some(t) = store.branches.get_mut(branch).filter(|t| t.kept != kept) {
        (t.kept, noted) = (kept, true);
    }
    let wrote = match noted {
        true => store.save_with(git, &format!("pull {branch}: origin {} pulled", twelve(&remote)), &moves),
        false => git.move_branches(&moves),
    };
    if let Err(e) = wrote {
        step.fail(format!("{e:#}"));
        return Err(e);
    }
    step.done();
    if let Some(way) = way {
        progress::step(plan::title::both(branch, way, takes.own.rest().len())).done();
    }
    let unsent = !takes.own.unknown && takes.own.reworded.is_empty();
    let pulled = said::pulled(branch, (&came, gone), (&leaves, unsent), to != remote);
    Ok(match &takes.another {
        Some(another) => format!("{pulled}. It is another branch than mine, which {}", another.merged()),
        None => pulled,
    })
}

pub(super) fn not_pulled(branch: &str, why: &anyhow::Error) -> anyhow::Error {
    anyhow::anyhow!("nothing was pulled into {branch}: {why:#}")
}

/// Their version may be on another commit of the parent, and then the branch's own are read from that one. Whether
/// that was not known.
fn sits_on(git: &Git, store: &mut Store, branch: &str, to: &str) -> Result<bool> {
    let Some(t) = store.get(branch).filter(|t| !git.is_ancestor(&t.base, to)) else { return Ok(false) };
    let tips = [git.rev_parse(&git.newest(&t.parent)).ok(), git.remote_tip("origin", &t.parent)];
    let shared = tips.into_iter().flatten().filter_map(|tip| git.merge_base(to, &tip).ok());
    let Some(base) = shared.reduce(|a, b| if git.is_ancestor(&a, &b) { b } else { a }) else {
        return Ok(false);
    };
    store.branches.get_mut(branch).expect("it is tracked").base = base;
    Ok(true)
}

/// What sits on the branch as it was starts above it, so a restack takes none of its old commits along. Those that
/// were never sent and leave it now go on in what sits on it, as nothing else has them.
fn carries_none(
    git: &Git,
    store: &mut Store,
    branch: &str,
    (from, leaves): (&str, &[Commit]),
    own: &Own,
) -> Result<bool> {
    // Where one that they took off sits over mine, a restack would bring that back too: undo has mine.
    let leaves = if leaves.first().is_some_and(|low| gone_over(git, own, &low.sha)) { &[] } else { leaves };
    let low = store.get(branch).map_or_else(|| git.trunk(), |t| Ok(t.base.clone()))?;
    let mut noted = false;
    for child in store.children(branch) {
        let Some(base) = store.get(&child).map(|t| t.base.clone()).filter(|_| git.branch_exists(&child))
        else {
            continue;
        };
        if !git.is_ancestor(from, &child) || git.rev_parse(&child)? == from || !git.is_ancestor(&base, from) {
            continue;
        }
        let mut starts = from.to_string();
        if !leaves.is_empty() {
            starts = git.merge_base(&low, from)?;
            for at in git.only_in(from, &[&starts], Some("--reverse"))? {
                if leaves.iter().any(|c| git.is_ancestor(&c.sha, &at)) {
                    break;
                }
                starts = at;
            }
        }
        if starts != base {
            store.branches.get_mut(&child).expect("listed").base = starts;
            noted = true;
        }
    }
    Ok(noted)
}

/// Origin's is taken in. Whether that was not known. What was there before and is gone stays noted: what sits on the
/// branch has it still.
fn took(git: &Git, store: &mut Store, branch: &str, remote: &str) -> bool {
    let Some(t) = store.branches.get_mut(branch) else { return false };
    let new = t.upstream.as_ref().is_none_or(|u| u.head != remote);
    if new {
        let gone = t.gone_from(git, remote);
        t.in_sync(branch, remote);
        t.seen = gone;
    }
    new
}
