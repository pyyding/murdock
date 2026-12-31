//! What a push would put on origin of a stranger's open pull request, one from a repository that is neither origin
//! nor mine. A person is asked first (`docs/stacking-model.md` decision 7). And whose open pull requests a push over
//! origin rewrites: from the branch, or into it.

use std::collections::BTreeSet;

use anyhow::Result;

use super::Store;
use crate::forge::{Forge, PullRequest};
use crate::git::Git;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theirs {
    pub pr: u64,
    who: String,
    how: How,
    /// How many go up, how many of those are under another address than the one here, and by whom.
    new: usize,
    others: usize,
    by: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    /// From a branch of that name, elsewhere.
    Named,
    /// It has commits that go up.
    Commits,
    /// From this very branch, which a teammate has a pull request of.
    From,
    /// It goes to this branch, which is rewritten under it.
    Onto,
}

impl std::fmt::Display for Theirs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { pr, who, how, new, others, by } = self;
        match how {
            How::Named => {
                write!(f, "{who}'s open #{pr} is from a branch of that name in a repository of their own")?
            }
            How::Commits => write!(f, "commits of {who}'s open #{pr} go to origin with it")?,
            How::From => return write!(f, "{who}'s open #{pr} is from it, and gets what you push"),
            How::Onto => {
                return write!(f, "{who}'s open #{pr} goes into it, and may show other commits then");
            }
        }
        let by = crate::text::and(&by.iter().map(String::as_str).collect::<Vec<_>>());
        match (new, others) {
            (0, _) => write!(f, ". No new commit goes up"),
            (1, 0) => write!(f, ". The one commit that goes up is by you"),
            (1, _) => write!(f, ". The one commit that goes up is by {by}"),
            (n, 0) => write!(f, ". The {n} commits that go up are by you"),
            (n, o) => write!(f, ". Of the {n} commits that go up, {o} by {by}"),
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Strangers {
    open: Vec<PullRequest>,
    /// Each with those of its commits that are here and not on origin.
    has: Vec<(u64, BTreeSet<String>)>,
}

impl Strangers {
    pub fn read(git: &Git, forge: &dyn Forge) -> Result<Self> {
        let open = forge.list_open_prs()?;
        let theirs = || open.iter().filter(|p| p.is_strangers());
        let here = |of: Vec<&PullRequest>| -> Result<BTreeSet<String>> {
            let heads: Vec<&str> = of.iter().filter_map(|p| p.source_commit.as_deref()).collect();
            Ok(git.new_to_origin(&heads)?.into_iter().map(|c| c.sha).collect())
        };
        // Asked of all at once first: mostly nothing of theirs is here.
        let has = match here(theirs().collect())?.is_empty() {
            true => Vec::new(),
            false => theirs().map(|p| Ok((p.id, here(vec![p])?))).collect::<Result<_>>()?,
        };
        Ok(Self { open, has })
    }

    /// Whose a push of `branch` at `tip`, over what origin has, asks about. One that goes into the branch is taken in
    /// on purpose, and so are its commits that the branch under it which it goes into has.
    pub fn met(
        &self,
        git: &Git,
        stack: &Store,
        (branch, tip, over): (&str, &str, Option<&str>),
    ) -> Result<Vec<Theirs>> {
        let theirs = self.open.iter().filter(|p| p.is_strangers() && p.destination_branch != branch);
        let theirs: Vec<&PullRequest> = theirs.collect();
        let known = |over: &str| git.is_ancestor(over, tip) || self.open.iter().any(|p| p.is_of(branch));
        let is_new = theirs.iter().any(|p| p.source_branch == branch) && !over.is_some_and(known);
        if !is_new && self.has.iter().all(|(_, has)| has.is_empty()) {
            return Ok(Vec::new());
        }
        let new = git.new_to_origin(&[tip])?;
        let me = git.my_address();
        let others: Vec<_> = new.iter().filter(|c| !c.address.eq_ignore_ascii_case(&me)).collect();
        let met = theirs.into_iter().filter_map(|p| {
            let how = if is_new && p.source_branch == branch { How::Named } else { How::Commits };
            let under = Some(&p.destination_branch).filter(|b| stack.ancestors(branch).contains(b));
            let taken = |sha: &str| under.is_some_and(|b| git.is_ancestor(sha, b));
            let his = |has: &BTreeSet<String>| new.iter().any(|c| has.contains(&c.sha) && !taken(&c.sha));
            let has = || self.has.iter().any(|(id, has)| *id == p.id && his(has));
            (how == How::Named || has()).then(|| Theirs {
                pr: p.id,
                who: p.author.clone(),
                how,
                new: new.len(),
                others: others.len(),
                by: others.iter().map(|c| c.author.clone()).collect(),
            })
        });
        Ok(met.collect())
    }

    /// Somebody else's from `branch`, where it is not `known`.
    pub fn new_from(&self, branch: &str, known: Option<u64>) -> Option<&PullRequest> {
        self.open.iter().find(|p| !p.author_is_me && p.is_of(branch) && Some(p.id) != known)
    }

    /// Whose a push of `branch` changes. `rewrites`: origin loses commits by it. `over`: that is what was asked for.
    pub fn rewritten(&self, branch: &str, rewrites: bool, over: bool) -> Vec<Theirs> {
        let from = self.open.iter().filter(|p| (over || rewrites) && !p.author_is_me && p.is_of(branch));
        let onto = into(&self.open, branch).filter(|_| over && rewrites);
        from.map(|p| Theirs::changed(p, How::From)).chain(onto).collect()
    }
}

impl Theirs {
    fn changed(p: &PullRequest, how: How) -> Self {
        Self { pr: p.id, who: p.author.clone(), how, new: 0, others: 0, by: BTreeSet::new() }
    }
}

/// Somebody else's of `open` that go into `branch`, which is rewritten under them.
pub(super) fn into(open: &[PullRequest], branch: &str) -> impl Iterator<Item = Theirs> {
    let theirs = open.iter().filter(move |p| !p.author_is_me && p.destination_branch == branch);
    theirs.map(|p| Theirs::changed(p, How::Onto))
}
