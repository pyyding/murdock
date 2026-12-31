//! A pull request as a plan named it, held against what the host says right before a write that rests on it. A
//! [`Deed`](super::deed::Deed) holds what it moves or closes itself, on one read just as fresh (`docs/stacking-model.md` 32).

use anyhow::{Result, bail};

use super::deed::Changed;
use crate::forge::{Forge, PrState, PullRequest};
use crate::git::same_commit;
use crate::review::words;

/// What of it a write rests on. That it is open, from that branch and by that person always counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Onto,
    Head,
    Draft,
    Words,
    /// Whom it asks to review it.
    Asks,
}

/// What of `was` is otherwise in `now`, each as a sentence calls it.
pub fn other(was: &PullRequest, now: &PullRequest, parts: &[Part]) -> Vec<&'static str> {
    let is_same = now.author == was.author
        && now.author_is_me == was.author_is_me
        && now.source_branch == was.source_branch
        && now.from_fork == was.from_fork;
    let mut all = Vec::new();
    all.extend((now.state != PrState::Open).then_some("whether it is open"));
    all.extend((!is_same).then_some("whose it is"));
    all.extend(parts.iter().flat_map(|part| part.other(was, now)));
    all
}

impl Part {
    pub(super) fn other(self, was: &PullRequest, now: &PullRequest) -> Vec<&'static str> {
        let one = |differs: bool, name| differs.then_some(name).into_iter().collect();
        match self {
            Part::Onto => one(now.destination_branch != was.destination_branch, "where it goes"),
            Part::Head => one(!at_one(was, now), "its commits"),
            Part::Draft => one(now.draft != was.draft, "whether it is a draft"),
            Part::Words => [
                (!words::same(&was.title, &now.title)).then_some("its title"),
                (!words::same(was.written(), now.written())).then_some("its description"),
            ]
            .into_iter()
            .flatten()
            .collect(),
            Part::Asks => one(!same_people(was, now), "whom it asks to review it"),
        }
    }
}

fn at_one(was: &PullRequest, now: &PullRequest) -> bool {
    match (&was.source_commit, &now.source_commit) {
        (Some(was), Some(now)) => same_commit(was, now),
        // Nobody was shown one.
        (was, _) => was.is_none(),
    }
}

fn asked(pr: &PullRequest) -> impl Iterator<Item = &str> {
    pr.reviewers.iter().filter_map(|r| r.id.as_deref())
}

fn same_people(was: &PullRequest, now: &PullRequest) -> bool {
    asked(was).all(|id| now.asks(id)) && asked(now).all(|id| was.asks(id))
}

/// Pull request `was` read again. Where one of `parts` is otherwise, or it is closed or somebody else's, nothing is to be
/// written.
pub fn read(forge: &dyn Forge, was: &PullRequest, parts: &[Part]) -> Result<PullRequest> {
    forge.invalidate_pr(was.id);
    let now = forge.get_pr(was.id)?;
    let other = other(was, &now, parts);
    if !other.is_empty() {
        let what = crate::text::and(&other);
        bail!(Changed(format!("#{} changed on the host since this was shown: {what}", was.id)));
    }
    Ok(now)
}
