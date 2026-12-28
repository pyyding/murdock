//! What origin has of a branch, taken in here. It is worked out in memory first, so a pull that would lose a commit
//! made here, or meets a conflict, moves nothing (`docs/stacking-model.md` decision 7).

use anyhow::{Result, bail, ensure};

use super::exact::{accounts, news};
use super::{Store, guard_worktree, lacks_fold, plan};
use crate::git::journal::Recording;
use crate::git::{Git, Move, Replay, twelve};
use crate::progress;
use crate::text::{in_quotes, plural};

/// What goes on top of what.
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
    Takes { way: Way, from: String, to: String, came: usize },
}

/// What a pull of `remote`, where origin has `branch`, does. It fails where it would do harm.
pub(super) fn worked_out(git: &Git, store: &Store, branch: &str, remote: &str) -> Result<Pulls> {
    let nothing =
        |why: &str, held| Pulls::Nothing { why: format!("Nothing to pull into {branch}: {why}"), held };
    let from = git.rev_parse(branch)?;
    if git.is_ancestor(remote, &from) {
        return Ok(nothing("origin has nothing new", true));
    }
    if git.is_ancestor(&from, remote) {
        let came = git.only_in(remote, &[&from], None)?.len();
        return Ok(Pulls::Takes { way: Way::MineOnTop, from, to: remote.to_string(), came });
    }
    let news = news(git, store, branch, &from, remote)?;
    if news.is_empty() {
        let why = format!("what origin has more is from before you rewrote {branch} here");
        return Ok(nothing(&why, false));
    }
    let worked = match was_rewritten(git, store, branch, (&from, remote, &news))? {
        true => theirs_on_top(git, store, branch, (&from, remote, &news)),
        false => mine_on_top(git, store, branch, (&from, remote, &news)),
    };
    worked.map_err(|why| anyhow::anyhow!("nothing was pulled into {branch}: {why:#}"))
}

/// Whether origin has an older version of what is here, with `news` on top of it. Not told while a fold that is on
/// origin alone waits to be pulled.
fn was_rewritten(
    git: &Git,
    store: &Store,
    branch: &str,
    (from, remote, news): (&str, &str, &[String]),
) -> Result<bool> {
    if lacks_fold(git, store, branch).is_some() || git.only_in(remote, &[from], None)?.len() == news.len() {
        return Ok(false);
    }
    let mut had = git.stood_at(branch);
    had.extend(accounts(git, store, branch).into_iter().flatten().filter(|s| s.pushed).map(|s| s.at));
    had.extend(store.get(branch).and_then(|t| t.upstream.as_ref()).map(|u| u.head.clone()));
    Ok(git.only_in(remote, &[from], Some("--first-parent"))?.iter().any(|at| had.contains(at)))
}

/// The commits made here stay as they are, and the `news` origin has come on top.
fn theirs_on_top(
    git: &Git,
    store: &Store,
    branch: &str,
    (from, remote, news): (&str, &str, &[String]),
) -> Result<Pulls> {
    ensure!(
        store.is_tracked(branch),
        "it was rewritten here and is in no stack, so its next push would not know what was pulled. Track it first, \
         then pull again"
    );
    no_merge(git, news)?;
    let theirs: Vec<String> = news.iter().rev().cloned().collect();
    let (to, left_out) = match git.put_on(from, &theirs, true)? {
        (Replay::Done(to), left_out) => (to, left_out),
        (Replay::Conflict(clash), _) => bail!(
            "{} from origin conflicts with what is here, in {}. `git cherry-pick {}` on {branch} brings it in by hand; \
             force push after that",
            in_quotes(&clash.subject),
            clash.files.join(", "),
            named(git, branch, remote, &theirs)?
        ),
    };
    // Each is one that nothing here has the words of.
    if let Some(lost) = left_out.first() {
        bail!(
            "what {} changes is here already under other words, so its message would be lost. Put its words in yours, \
             then force push",
            in_quotes(&title(git, lost)?)
        );
    }
    Ok(Pulls::Takes { way: Way::TheirsOnTop, from: from.to_string(), to, came: theirs.len() })
}

/// `commits`, oldest first, as `git cherry-pick` takes them.
fn named(git: &Git, branch: &str, remote: &str, commits: &[String]) -> Result<String> {
    let below = format!("{}^", commits[0]);
    Ok(match git.only_in(remote, &[&below], None)?.len() == commits.len() {
        true => format!("{}..origin/{branch}", twelve(&git.rev_parse(&below)?)),
        false => commits.iter().map(|c| twelve(c)).collect::<Vec<_>>().join(" "),
    })
}

/// What was made here and never pushed goes on top of what origin has, without what the branch sits on. What was
/// pushed and is not there any more somebody took off, or rewrote, or a fold there took it in.
fn mine_on_top(
    git: &Git,
    store: &Store,
    branch: &str,
    (from, remote, news): (&str, &str, &[String]),
) -> Result<Pulls> {
    let pushed = store.get(branch).and_then(|t| t.upstream.as_ref()).map(|u| u.head.as_str());
    let folded = lacks_fold(git, store, branch).map(|n| n.from.as_str());
    let under = under(git, store, branch)?;
    let known = pushed.into_iter().chain(folded).chain(under.iter().map(String::as_str));
    let mut had = vec![remote];
    had.extend(known.filter(|at| git.has_commit(at)));
    let mine = oldest_first(git, from, &had)?;
    no_merge(git, &mine)?;
    let (to, left_out) = match git.put_on(remote, &mine, true)? {
        (Replay::Done(to), left_out) => (to, left_out),
        (Replay::Conflict(clash), left_out) => {
            refuse_wordless(git, &left_out, (from, remote))?;
            // By where mine begin: a plain rebase takes older ones along, and drops one whose change is there.
            let below = git.rev_parse(&format!("{}^", mine[0]))?;
            bail!(
                "{} conflicts with what origin has, in {}. `git rebase --onto origin/{branch} {} {branch}` puts yours \
                 on top by hand",
                in_quotes(&clash.subject),
                clash.files.join(", "),
                twelve(&below)
            )
        }
    };
    refuse_wordless(git, &left_out, (from, remote))?;
    Ok(Pulls::Takes { way: Way::MineOnTop, from: from.to_string(), to, came: news.len() })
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

fn oldest_first(git: &Git, of: &str, not: &[&str]) -> Result<Vec<String>> {
    git.only_in(of, not, Some("--reverse"))
}

fn no_merge(git: &Git, commits: &[String]) -> Result<()> {
    for commit in commits {
        if git.parents(commit)?.len() > 1 {
            bail!(
                "{} is a merge, which cannot be put on top of another commit as it is. Bring the two together with git",
                in_quotes(&title(git, commit)?)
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
        Some(lost) => bail!(
            "what {} changes is on origin already, so its message would be lost. {KEEP}",
            in_quotes(&title(git, lost)?)
        ),
        None => Ok(()),
    }
}

const KEEP: &str = "Drop it here and pull again, or force push to keep yours";

pub fn pull_remote(git: &Recording, branch: &str) -> Result<String> {
    guard_worktree(git)?;
    progress::run(plan::title::fetch(branch), || git.fetch_branch("origin", branch))?;
    let mut store = Store::load(git)?;
    let Some(remote) = git.remote_tip("origin", branch) else {
        bail!("origin/{branch} is gone");
    };
    let (way, from, to, came) = match worked_out(git, &store, branch, &remote)? {
        Pulls::Nothing { why, held } => {
            if held && took(&mut store, branch, &remote) {
                store.save(git, &format!("pull {branch}: origin {} is already in it", twelve(&remote)))?;
            }
            return Ok(why);
        }
        Pulls::Takes { way, from, to, came } => (way, from, to, came),
    };
    let step = progress::step(plan::title::pull(branch, way));
    let moves: Vec<Move> =
        (from != to).then(|| Move { branch: branch.to_string(), from, to }).into_iter().collect();
    // With the branch, or a push would not know of what was pulled.
    let wrote = match took(&mut store, branch, &remote) {
        true => store.save_with(git, &format!("pull {branch}: origin {} pulled", twelve(&remote)), &moves),
        false => git.move_branches(&moves),
    };
    if let Err(e) = wrote {
        step.fail(format!("{e:#}"));
        return Err(e);
    }
    let commits = format!("{came} commit{} from origin", plural(came));
    step.done_with(commits.clone());
    Ok(format!("Pulled {branch}: {commits}. Push when ready"))
}

/// Origin's is taken in. Whether that was not known.
fn took(store: &mut Store, branch: &str, remote: &str) -> bool {
    let Some(t) = store.branches.get_mut(branch) else { return false };
    let new = t.upstream.as_ref().is_none_or(|u| u.head != remote);
    if new {
        t.in_sync(branch, remote);
    }
    new
}
