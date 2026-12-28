use std::collections::HashSet;

use crate::config::Commits;
use crate::forge::filter::{Filter, Status};
use crate::forge::{Capabilities, Forge, MergeStrategy, PullRequest};
use crate::git::Git;

pub const LOOK_BACK: usize = 50;
const BITBUCKET_MERGE_MESSAGE: &str = "(pull request #";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    pub destinations: std::collections::HashMap<String, usize>,
    pub read: usize,
    pub fast_forward: usize,
    pub squash: usize,
    pub merge_commit: usize,
    pub rebased: usize,
    pub min_approvals: Option<u64>,
}

/// Bitbucket shows a repository's merge settings only to an admin token: read them off past merges.
pub fn history(git: &Git, forge: &dyn Forge) -> anyhow::Result<History> {
    let prs = forge.list_prs(&Filter::of_states(&[Status::Merged]), LOOK_BACK)?;
    Ok(classify(git, &prs))
}

pub fn classify(git: &Git, prs: &[PullRequest]) -> History {
    let mut h = History::default();
    let mut approvals = Vec::new();
    for pr in prs {
        *h.destinations.entry(pr.destination_branch.clone()).or_default() += 1;
        approvals.push(pr.approvals);
        let Some(m) = pr.merge_commit.as_deref() else { continue };
        let Ok(parents) = git.parents(m) else { continue };
        h.read += 1;
        let same = |a: &str, b: &str| a.starts_with(b) || b.starts_with(a);
        match parents.len() {
            0 => {}
            1 if pr.source_commit.as_deref().is_some_and(|s| same(m, s)) => h.fast_forward += 1,
            1 if git.message_of(m).is_ok_and(|msg| msg.contains(BITBUCKET_MERGE_MESSAGE)) => h.squash += 1,
            1 => h.rebased += 1,
            _ => h.merge_commit += 1,
        }
    }
    if !approvals.is_empty() && approvals.iter().all(|a| *a > 0) {
        h.min_approvals = approvals.iter().min().copied();
    }
    h
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    pub id: &'static str,
    pub title: String,
    pub says: String,
    pub known: Known,
    pub required: bool,
    pub page: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Known {
    Read(bool),
    Seen { n: usize, of: usize },
    NotSeen { of: usize },
    Looks,
    Checked,
    Ask,
}

impl Known {
    pub fn ok(&self) -> bool {
        matches!(self, Known::Read(true) | Known::Seen { .. } | Known::Checked)
    }

    pub fn refused(&self) -> bool {
        matches!(self, Known::Read(false))
    }

    pub fn source(&self) -> &'static str {
        match self {
            Known::Read(_) => "read from the host",
            Known::Seen { .. } => "seen in your history",
            Known::NotSeen { .. } => "not seen",
            Known::Looks => "looks like",
            Known::Checked => "you checked",
            Known::Ask => "check on the host",
        }
    }
}

impl Need {
    /// The page of the host where it is looked at, of the host's `settings_links`.
    pub fn link<'a>(&self, links: &'a [(&'static str, String)]) -> Option<&'a (&'static str, String)> {
        // GitLab has one page for what Bitbucket has on two.
        let page = self.page?;
        [page, "Merge requests"].iter().find_map(|p| links.iter().find(|(label, _)| label == p))
    }
}

pub fn needs(
    caps: &Capabilities,
    history: Option<&History>,
    checked: &[String],
    commits: Commits,
) -> Vec<Need> {
    let ticked: HashSet<&str> = checked.iter().map(String::as_str).collect();
    let of = history.map_or(0, |h| h.read);
    let strategy = |id: &'static str, s: MergeStrategy, used: usize| -> Known {
        if caps.strategies_read {
            Known::Read(caps.merge_strategies.contains(&s))
        } else if used > 0 {
            Known::Seen { n: used, of }
        } else if ticked.contains(id) {
            Known::Checked
        } else if of > 0 {
            Known::NotSeen { of }
        } else {
            Known::Ask
        }
    };
    let empty = History::default();
    let h = history.unwrap_or(&empty);
    let mut out = if caps.merges_stacks {
        Vec::new()
    } else if commits == Commits::One {
        vec![Need {
            id: "squash",
            title: "Squash merges are allowed".into(),
            says: match strategy("squash", MergeStrategy::Squash, h.squash) {
                Known::Seen { n, of } => format!("{n} of the last {of} merges were squashed."),
                Known::NotSeen { of } => format!(
                    "Not used in the last {of} merges, so it may be off. Look under the repository's merge strategies."
                ),
                _ => "Check whether the repository allows squash merges.".into(),
            },
            known: strategy("squash", MergeStrategy::Squash, h.squash),
            required: true,
            page: Some("Merge strategies"),
        }]
    } else {
        vec![
            Need {
                id: "fast_forward",
                title: "Fast-forward merges are allowed".into(),
                says: match strategy("fast_forward", MergeStrategy::FastForward, h.fast_forward) {
                    Known::Seen { n, of } => format!("{n} of the last {of} merges were fast-forwards."),
                    Known::NotSeen { of } => format!(
                        "Not used in the last {of} merges, so it may be off. Look under the repository's merge strategies."
                    ),
                    _ => "The base moves to the last commit on each branch.".into(),
                },
                known: strategy("fast_forward", MergeStrategy::FastForward, h.fast_forward),
                required: true,
                page: Some("Merge strategies"),
            },
            Need {
                id: "rebase_fast_forward",
                title: "Rebase, fast-forward is allowed".into(),
                says: "Optional. The host can rebase if the base moves during the merge.".into(),
                known: strategy("rebase_fast_forward", MergeStrategy::Rebase, h.rebased),
                required: false,
                page: Some("Merge strategies"),
            },
        ]
    };
    out.push(Need {
        id: "merge_checks",
        title: match h.min_approvals {
            Some(n) if of > 0 => format!("{n} approval{} looks required", crate::text::plural(n as usize)),
            _ => "Merge checks".into(),
        },
        says: match h.min_approvals {
            Some(n) if of > 0 => {
                format!("Each of the last {of} merges had at least {n}. Check the rule on the host.")
            }
            _ => "Check which approvals and builds the base requires.".into(),
        },
        known: if ticked.contains("merge_checks") {
            Known::Checked
        } else if h.min_approvals.is_some() && of > 0 {
            Known::Looks
        } else {
            Known::Ask
        },
        required: false,
        page: Some("Merge checks"),
    });
    out
}

pub fn default_commits(caps: &Capabilities, history: Option<&History>) -> Commits {
    if caps.strategies_read && !caps.merge_strategies.contains(&MergeStrategy::Squash) {
        return Commits::Every;
    }
    match history {
        Some(h) if h.read >= 10 && h.squash == 0 => Commits::Every,
        _ => Commits::One,
    }
}
