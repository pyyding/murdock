//! The undo of a write that pushed, held against the pull requests that are open on the host now: a lease holds the
//! commit alone, and somebody else may have opened one at that very commit since (`docs/stacking-model.md` 7).

use anyhow::{Result, bail};

use crate::brand::CLI;
use crate::forge::{Forge, ProviderKind, PullRequest};
use crate::git::Git;
use crate::git::journal::{self, Entry, Way};
use crate::git::undo::Change;

const ORIGIN: &str = "refs/remotes/origin/";

/// Somebody else's open pull request from a branch that the undo changes on origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meets {
    pr: u64,
    who: String,
    branch: String,
    deletes: bool,
}

impl std::fmt::Display for Meets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { pr, who, branch, deletes } = self;
        let does = if *deletes { "which this deletes on origin" } else { "which this takes back on origin" };
        write!(f, "{who}'s open #{pr} is from {branch}, {does}")
    }
}

/// What a person has to be told of first. Refuses what would leave a pull request on a base that is gone, or with
/// commits of its base as its own. Asks the host once, and only where the undo pushes.
pub fn meets(git: &Git, forge: Option<&dyn Forge>, entry: &Entry) -> Result<Vec<Meets>> {
    let (Way::Back(undo), Some(forge)) = (&entry.way, forge) else { return Ok(Vec::new()) };
    let there = |c: &&Change| {
        let branch = c.name.strip_prefix(ORIGIN);
        branch.is_some_and(|b| git.remote_tip("origin", b) != c.before)
    };
    let changes: Vec<&Change> = undo.changes.iter().filter(there).collect();
    if changes.is_empty() || forge.kind() == ProviderKind::Local {
        return Ok(Vec::new());
    }
    forge.forget_list();
    let open = forge.list_open_prs()?;
    let goes_too = |p: &PullRequest, deleted: bool| {
        let of = changes.iter().find(|c| !p.from_fork && c.name[ORIGIN.len()..] == p.source_branch);
        of.is_some_and(|c| !deleted || c.before.is_none())
    };
    let mut met = Vec::new();
    for c in &changes {
        let (branch, deletes) = (&c.name[ORIGIN.len()..], c.before.is_none());
        for p in open.iter().filter(|p| p.destination_branch == branch && !goes_too(p, deletes)) {
            let named = format!("#{} ({}, by {})", p.id, p.source_branch, p.author);
            if deletes {
                bail!(
                    "{named} goes into {branch}, which this would delete on origin. Nothing was undone. Point #{} at \
                     another branch first, or close it",
                    p.id
                );
            }
            let why = match takes_off_under(git, p, c)? {
                Some(false) => continue,
                Some(true) => {
                    format!("has what this would take off {branch} on origin, and would show it as its own")
                }
                None => format!(
                    "goes into {branch}, and it could not be told whether it has what this would take off it"
                ),
            };
            bail!(
                "{named} {why}. Nothing was undone. Push a commit to {branch} that takes it back instead, or point #{} \
                 at another branch first",
                p.id
            );
        }
        let theirs = open.iter().filter(|p| !p.author_is_me && p.is_of(branch));
        met.extend(theirs.map(|p| {
            let (who, branch) = (p.author.clone(), branch.to_string());
            Meets { pr: p.id, who, branch, deletes }
        }));
    }
    Ok(met)
}

/// Whether `p` has commits that the undo of `c` takes off the branch it goes into. `None`: the host does not name
/// its commit, or that cannot be read.
fn takes_off_under(git: &Git, p: &PullRequest, c: &Change) -> Result<Option<bool>> {
    let Some(left) = &c.after else { return Ok(Some(false)) };
    let trunk = git.trunk().ok().filter(|t| c.name[ORIGIN.len()..] != **t);
    let trunk = trunk.and_then(|t| git.remote_tip("origin", &t));
    // What trunk has too is no part of a stack any more.
    if c.before.iter().chain(&trunk).any(|has| git.is_ancestor(left, has)) {
        return Ok(Some(false));
    }
    let Some(head) = p.source_commit.as_deref() else { return Ok(None) };
    if !git.has_commit(head) && !p.from_fork {
        git.fetch_commits("origin", &[&p.source_branch])?;
    }
    match git.has_commit(head) {
        true => Ok(Some(git.is_ancestor(left, &git.rev_parse(head)?))),
        false => Ok(None),
    }
}

/// Puts back what `entry` did, where [`meets`] was asked for this very run: all of `_met` has its yes.
pub fn undo_met(git: &Git, entry: &Entry, _met: &[Meets]) -> Result<Vec<String>> {
    journal::undo(git, entry)
}

/// Puts back what `entry` did. `told`: what the person was shown of [`meets`], which the host is asked again for.
pub fn undo(git: &Git, forge: Option<&dyn Forge>, entry: &Entry, told: &[Meets]) -> Result<Vec<String>> {
    let untold = meets(git, forge, entry)?.into_iter().find(|m| !told.contains(m));
    if let Some(m) = untold {
        bail!("{m}. Nothing was undone. `{CLI} undo {}` shows that and asks", entry.id());
    }
    journal::undo(git, entry)
}
