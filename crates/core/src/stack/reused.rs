//! A name on origin that is another branch now: mine merged and went from there, and somebody pushed new work under its
//! name (`docs/stacking-model.md` decision 39). Git and the record say so alone, as the host is not always there. What
//! is here goes neither over theirs nor onto it before a person says which.

use anyhow::Result;

use super::Store;
use crate::git::{Commit, Git};
use crate::text::{in_quotes, plural};

/// What origin has under the name of one of mine that landed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Another {
    /// The branch here.
    pub branch: String,
    /// The pull request mine merged with, where that is known.
    pub pr: Option<u64>,
    /// Who pushed the newest of theirs.
    pub by: String,
    /// Mine that landed nowhere and never went to origin, newest first.
    pub mine: Vec<Commit>,
}

impl Another {
    pub(super) fn merged(&self) -> String {
        self.pr.map_or("merged".into(), |pr| format!("merged as #{pr}"))
    }

    /// What is so, for a row.
    pub fn short(&self) -> String {
        format!("{} · another {} on origin now, by {}", self.merged(), self.branch, self.by)
    }

    /// The same in a sentence, with what of mine it is about.
    pub fn says(&self) -> String {
        let Self { branch, by, mine, .. } = self;
        let said = format!("{branch} {}, and origin/{branch} is another branch now, by {by}", self.merged());
        let n = mine.len();
        match mine.first() {
            None => said,
            Some(_) => {
                let titles: Vec<String> = mine.iter().rev().map(|c| in_quotes(&c.message.subject)).collect();
                let titles = crate::text::and(&titles.iter().map(String::as_str).collect::<Vec<_>>());
                let was = if n == 1 { "was" } else { "were" };
                format!("{said}. My {n} commit{} here {was} never pushed: {titles}", plural(n))
            }
        }
    }

    /// The same where Pull is a button, which asks for one of the two.
    pub fn ways_by_pull(&self) -> String {
        format!("Pull {} to give mine a name of its own, or to take theirs in here", self.branch)
    }

    /// The ways on, a name of its own first.
    pub fn ways(&self) -> String {
        let (cli, branch) = (crate::brand::CLI, &self.branch);
        format!(
            "`{cli} rename {branch} NEW` gives mine a name of its own; `{cli} pull {branch}` takes theirs in here"
        )
    }
}

/// Whether `there` can be another branch than the one that origin had here last, and it matters to what is `here`. Only
/// then is it worth to ask what landed since.
pub(super) fn may_be(git: &Git, store: &Store, branch: &str, (here, there): (&str, &str)) -> bool {
    let was = had_last(store, branch).filter(|was| *was != there && git.has_commit(was));
    was.is_some_and(|was| !git.is_ancestor(was, there) || !git.is_ancestor(here, was))
}

fn had_last<'a>(store: &'a Store, branch: &str) -> Option<&'a str> {
    Some(store.get(branch)?.upstream.as_ref()?.head.as_str())
}

/// Whether what origin has of `branch`, at `there`, is another branch than the one that is here, at `here`. `landed_in`:
/// where else a merge may have gone than what is known here of its parent and of trunk.
pub(super) fn another(
    git: &Git,
    store: &Store,
    branch: &str,
    (here, there): (&str, &str),
    landed_in: &[String],
) -> Result<Option<Another>> {
    if git.is_ancestor(there, here) || !may_be(git, store, branch, (here, there)) {
        return Ok(None);
    }
    let (Some(t), Some(was)) = (store.get(branch), had_last(store, branch)) else { return Ok(None) };
    if t.pushed.iter().any(|p| p.commit == there) {
        return Ok(None);
    }
    let trunk = git.trunk()?;
    let mut onto = landed_in.to_vec();
    for name in [&t.parent, &trunk] {
        onto.extend(git.rev_parse(&git.newest(name)).ok());
        onto.extend(git.remote_tip("origin", name));
    }
    onto.sort();
    onto.dedup();
    let sat = t.upstream.as_ref().and_then(|had| had.base.as_deref()).unwrap_or(&t.base);
    let base = if git.is_ancestor(sat, was) { sat.to_string() } else { git.merge_base(sat, was)? };
    let landed =
        |tip: &String| git.is_ancestor(was, tip) || git.is_merged_into(was, tip, &base).unwrap_or(false);
    onto.retain(landed);
    if onto.is_empty() || was == base {
        return Ok(None);
    }
    // One that goes on from where mine ended is mine with more on it, but where trunk itself went on from there.
    let goes_on = |tip: &str| {
        let line = git.only_in(tip, &[&format!("{was}^")], Some("--first-parent"));
        line.is_ok_and(|line| line.iter().any(|c| c == was))
    };
    if goes_on(there) && !onto.iter().any(|tip| goes_on(tip)) {
        return Ok(None);
    }
    let tips: Vec<&str> = onto.iter().map(String::as_str).collect();
    let theirs = git.only_in(there, &tips, None)?;
    let mine_there = git.only_in(was, &[&base], None)?;
    if theirs.is_empty() || git.not_kept(&mine_there, &theirs)?.len() < mine_there.len() {
        return Ok(None);
    }
    let by = git.read_commits(&theirs[..1])?.pop().map(|c| c.author).unwrap_or_default();
    let not: Vec<&str> = tips.into_iter().chain([was, there]).collect();
    let mine = git.not_kept(&git.only_in(here, &not, None)?, &mine_there)?;
    Ok(Some(Another {
        branch: branch.to_string(),
        pr: t.on_host.as_ref().map(|there| there.pr),
        by,
        mine: git.read_commits(&mine)?,
    }))
}

/// The same by what was last heard of origin.
pub fn known(git: &Git, branch: &str) -> Result<Option<Another>> {
    let Some(there) = git.remote_tip("origin", branch) else { return Ok(None) };
    another(git, &Store::load(git)?, branch, (&git.rev_parse(branch)?, &there), &[])
}

/// Fetches `branch`, and what it may have landed in where origin has another than was here.
pub fn hear(git: &Git, branch: &str) -> Result<()> {
    git.fetch_branch("origin", branch)?;
    let store = Store::load(git)?;
    let here = git.rev_parse(branch)?;
    if !git.remote_tip("origin", branch).is_some_and(|there| may_be(git, &store, branch, (&here, &there))) {
        return Ok(());
    }
    for onto in lands_in(git, &store, branch)? {
        // One that is gone there says nothing.
        if let Err(e) = git.fetch_branch("origin", &onto) {
            tracing::warn!(target: "murdock::stack", "whether {branch} landed on {onto} could not be asked: {e:#}");
        }
    }
    Ok(())
}

/// Where a merge of `branch` goes, by its record.
pub(super) fn lands_in(git: &Git, store: &Store, branch: &str) -> Result<Vec<String>> {
    let trunk = git.trunk()?;
    let parent = store.get(branch).map(|t| t.parent.clone()).filter(|p| *p != trunk);
    Ok(parent.into_iter().chain([trunk]).collect())
}
