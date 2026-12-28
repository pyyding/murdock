use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

use anyhow::Result;

use super::{Store, held_by};
use crate::git::{Git, History, Refs};

/// In seconds. Branches this close are not asked how much lies between them.
const A_WHILE: i64 = 30 * 24 * 60 * 60;

/// The refs and the history between them, read once for one list or one question. Git is asked the rest.
pub(crate) struct Tips<'a> {
    git: &'a Git,
    refs: Cow<'a, Refs>,
    history: Option<History>,
    /// Of the names that are no branch here: git finds what such a one means.
    elsewhere: RefCell<HashMap<String, Option<String>>>,
}

impl<'a> Tips<'a> {
    pub(crate) fn read<'n>(
        git: &'a Git,
        refs: Cow<'a, Refs>,
        about: impl IntoIterator<Item = &'n str>,
    ) -> Self {
        let both = |b: &&str| [refs.head(b).map(|t| t.sha.as_str()), refs.origin_tip(b).map(String::as_str)];
        let ids = |of: &BTreeSet<&str>| -> Vec<&str> { of.iter().flat_map(both).flatten().collect() };
        let when = |b: &&str| refs.head(b).map(|t| t.committed);
        let mut about: BTreeSet<&str> = about.into_iter().collect();
        let (first, last) = (about.iter().filter_map(when).min(), about.iter().filter_map(when).max());
        // One that is too far back for a history would leave the others without one.
        if first.zip(last).is_some_and(|(first, last)| last - first > A_WHILE)
            && let Some(past) = git.past_history(&ids(&about))
        {
            about.retain(|b| when(b).is_none_or(|at| at > past));
        }
        let history = git.history(&ids(&about));
        Tips { git, refs, history, elsewhere: Default::default() }
    }

    /// As they are now, for a question about `asked` and all that is tracked.
    pub(crate) fn now<'n>(
        git: &'a Git,
        store: &'n Store,
        asked: impl IntoIterator<Item = &'n str>,
    ) -> Result<Self> {
        let tracked = store.branches.iter().flat_map(|(b, t)| [b.as_str(), t.parent.as_str()]);
        Ok(Self::read(git, Cow::Owned(git.refs()?), tracked.chain(asked)))
    }

    fn is_ancestor(&self, ancestor: &str, descendant: &str) -> bool {
        let read = self.history.as_ref().and_then(|h| h.is_ancestor(ancestor, descendant));
        read.unwrap_or_else(|| self.git.is_ancestor(ancestor, descendant))
    }

    /// The commit that `Git::newest` names.
    fn newest(&self, place: &str) -> Option<String> {
        let Some(here) = self.refs.head(place).map(|t| &t.sha) else {
            let asked = || self.git.rev_parse(&self.git.newest(place)).ok();
            return self.elsewhere.borrow_mut().entry(place.to_string()).or_insert_with(asked).clone();
        };
        let origin = self.refs.origin_tip(place).filter(|there| self.is_ancestor(here, there));
        Some(origin.unwrap_or(here).clone())
    }

    /// Whether the branch `one` is here with its tip in the commit `at`.
    fn is_in(&self, one: &str, at: Option<&str>) -> bool {
        self.refs.head(one).zip(at).is_some_and(|(one, at)| self.is_ancestor(&one.sha, at))
    }

    /// The other branches whose tips are in `branch`, the nearest first: what is stacked on it aside.
    pub(crate) fn held<'s>(&self, store: &'s Store, branch: &str) -> Vec<&'s String> {
        let at = match self.refs.head(branch) {
            Some(tip) => Some(tip.sha.clone()),
            None => self.git.rev_parse(branch).ok(),
        };
        held_by(store, branch, |other| self.is_in(other, at.as_deref()))
    }

    /// The first of `held` that `place` lacks, itself aside.
    pub(crate) fn lacks(&self, held: &[&String], place: &str) -> Option<String> {
        let at = self.newest(place);
        held.iter().find(|b| **b != place && !self.is_in(b, at.as_deref())).map(|b| b.to_string())
    }
}
