//! A change to a pull request that undo cannot take back, fixed when it is shown. It is done as it was shown or
//! not at all (`docs/stacking-model.md` decision 32).

use anyhow::{Result, bail};

use super::plan::title;
use crate::forge::{Before, Forge, NewComment, PrState, PullRequest, post::post};
use crate::progress;
use crate::text::plural;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    Move { to: String },
    Close { why: String },
}

/// One change, and the pull request as it was when that was shown.
#[derive(Debug, Clone)]
pub struct Deed {
    pub pr: u64,
    pub act: Act,
    /// Whose it is, where it is not mine.
    pub theirs: Option<String>,
    pub branch: String,
    pub onto: String,
    /// What stays behind on one that closes: the commit it is at, its approvals and its comments.
    left: Option<(Option<String>, u64, u64)>,
    /// The branch it sat on, which merged. Only why it is asked: a yes is to the change itself.
    merged: Option<String>,
}

impl PartialEq for Deed {
    fn eq(&self, other: &Self) -> bool {
        let all = |d: &Self| {
            (d.pr, d.act.clone(), d.theirs.clone(), d.branch.clone(), d.onto.clone(), d.left.clone())
        };
        all(self) == all(other)
    }
}

impl Eq for Deed {}

/// Something it was shown on is otherwise now. Nothing was done.
#[derive(Debug)]
pub struct Changed(pub String);

impl std::fmt::Display for Changed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Changed {}

impl Deed {
    pub fn moves(pr: &PullRequest, to: &str) -> Self {
        Self::of(pr, Act::Move { to: to.to_string() })
    }

    pub fn after(mut self, merged: &str) -> Self {
        self.merged = Some(merged.to_string());
        self
    }

    /// `pr` read whole: a listed one may come without its counts.
    pub fn closes(pr: &PullRequest, why: String) -> Self {
        Self::of(pr, Act::Close { why })
    }

    fn of(pr: &PullRequest, act: Act) -> Self {
        Self {
            pr: pr.id,
            theirs: (!pr.author_is_me).then(|| pr.author.clone()),
            branch: pr.source_branch.clone(),
            onto: pr.destination_branch.clone(),
            left: matches!(act, Act::Close { .. })
                .then(|| (pr.source_commit.clone(), pr.approvals, pr.comment_count)),
            act,
            merged: None,
        }
    }

    /// A pull request of mine that follows its parent takes nothing from anybody.
    pub fn asks(&self) -> bool {
        self.theirs.is_some() || matches!(self.act, Act::Close { .. })
    }

    /// The pull request, and whose it is where it is not mine.
    pub(super) fn named(&self) -> String {
        self.theirs.as_ref().map_or(format!("#{}", self.pr), |who| format!("{who}'s #{}", self.pr))
    }

    /// A yes by a code is to this text, so another deed for the same pull request is another text.
    pub fn says(&self) -> String {
        match &self.act {
            Act::Move { to } => format!("{} goes to {to} instead of {}", self.named(), self.onto),
            Act::Close { why } => {
                let stays = self.stays().map(|s| format!("; its {s} on it")).unwrap_or_default();
                format!("{} into {} closes, as {why}{}{stays}", self.named(), self.onto, self.at())
            }
        }
    }

    /// The same in a short sentence for a person, with no commit. `how`: said of how one that closes does.
    pub(super) fn in_words(&self, how: &str) -> String {
        match &self.act {
            Act::Move { to } => format!("{} goes into {to} instead of {}.", self.named(), self.onto),
            Act::Close { .. } => {
                let how = if how.is_empty() { String::new() } else { format!(", {how}") };
                let stays = self.stays().map(|s| format!(" Its {s} on it.")).unwrap_or_default();
                format!("{} is declined{how}.{stays}", self.named())
            }
        }
    }

    /// The commit a close leaves behind.
    fn at(&self) -> String {
        let head = self.left.as_ref().and_then(|(head, ..)| head.as_deref());
        head.map(|h| format!(" ({} at {} on the host)", self.branch, crate::git::twelve(h)))
            .unwrap_or_default()
    }

    /// What a close leaves behind.
    fn stays(&self) -> Option<String> {
        let (_, approvals, comments) = self.left.as_ref()?;
        let counted = [(*approvals, "approval"), (*comments, "comment")];
        let left: Vec<String> = counted
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, s)| format!("{n} {s}{}", plural(*n as usize)))
            .collect();
        let stay = if approvals + comments == 1 { "stays" } else { "stay" };
        (!left.is_empty()).then(|| format!("{} {stay}", left.join(" and ")))
    }

    /// What it is for, where a sync left it undone.
    pub fn waits(&self) -> String {
        match &self.act {
            Act::Move { .. } => match self.merged.as_ref().filter(|b| **b != self.onto) {
                Some(b) => format!("{b} merged, and {} goes to {}", self.named(), self.onto),
                None => format!("{} merged, and {} still goes there", self.onto, self.named()),
            },
            Act::Close { why } => format!("{} into {} is still open, but {why}", self.named(), self.onto),
        }
    }

    /// The same as a question, and as much.
    pub fn offer(&self) -> String {
        match &self.act {
            Act::Move { to } => format!("{}. Move it to {to}?", self.waits()),
            Act::Close { .. } => {
                let stays = self.stays().map(|s| format!(" Its {s} on it.")).unwrap_or_default();
                format!("{}{}.{stays} Close it?", self.waits(), self.at())
            }
        }
    }

    /// What of the pull request is otherwise in `now`, from what to what.
    fn what_changed(&self, now: &PullRequest) -> String {
        let is = Self::of(now, self.act.clone());
        let whose = |d: &Self| d.theirs.clone().unwrap_or_else(|| "you".into());
        let head = |head: &Option<String>| {
            head.as_deref()
                .map_or_else(|| "no commit it names".to_string(), |h| crate::git::twelve(h).to_string())
        };
        let mut all = Vec::new();
        let mut say = |differs: bool, how: String| all.extend(differs.then_some(how));
        say(now.state != PrState::Open, "it is not open any more".into());
        say(is.onto != self.onto, format!("it goes to {} now, not to {}", is.onto, self.onto));
        say(is.branch != self.branch, format!("it is from {} now, not from {}", is.branch, self.branch));
        say(is.theirs != self.theirs, format!("it is by {} now, not by {}", whose(&is), whose(self)));
        if let (Some((at, yes, said)), Some((was_at, was_yes, was_said))) = (&is.left, &self.left) {
            say(at != was_at, format!("it is at {} now, not at {}", head(at), head(was_at)));
            let counted = |n: u64, what: &str, was: u64| {
                format!("it has {n} {what}{} now, not {was}", plural(n as usize))
            };
            say(yes != was_yes, counted(*yes, "approval", *was_yes));
            say(said != was_said, counted(*said, "comment", *was_said));
        }
        crate::text::and(&all.iter().map(String::as_str).collect::<Vec<_>>())
    }

    /// Whether the pull request is as this would leave it.
    pub fn is_done(&self, forge: &dyn Forge) -> Result<bool> {
        forge.invalidate_pr(self.pr);
        let now = forge.get_pr(self.pr)?;
        Ok(match &self.act {
            Act::Move { to } => now.state == PrState::Open && now.destination_branch == *to,
            Act::Close { .. } => now.state != PrState::Open,
        })
    }

    /// Does it, where the pull request is still as it was shown. `note` is said on one that closes. `Some` where
    /// there was nothing left to do, with the state it is in: the host may have done it itself.
    pub fn run(&self, forge: &dyn Forge, note: Option<&str>) -> Result<Option<PrState>> {
        forge.invalidate_pr(self.pr);
        self.run_on(forge, &forge.get_pr(self.pr)?, note)
    }

    /// The same on `now`, which was read for this.
    pub(super) fn run_on(
        &self,
        forge: &dyn Forge,
        now: &PullRequest,
        note: Option<&str>,
    ) -> Result<Option<PrState>> {
        let open = now.state == PrState::Open;
        match &self.act {
            Act::Move { to } if open && now.destination_branch == *to => return Ok(Some(now.state)),
            Act::Close { .. } if !open => return Ok(Some(now.state)),
            act if !open || Self::of(now, act.clone()) != *self => {
                bail!(Changed(format!(
                    "{} changed on the host since this was shown: {}",
                    self.named(),
                    self.what_changed(now)
                )))
            }
            _ => {}
        }
        match &self.act {
            Act::Move { to } => {
                progress::run(title::retarget(self.pr, to), || forge.update_pr_destination(self.pr, to))?;
            }
            Act::Close { .. } => {
                let close = || {
                    if let Some(note) = note {
                        post(forge, self.pr, &NewComment::general(note), Before::Unread)?;
                    }
                    forge.decline(self.pr, None)
                };
                progress::run(title::decline(self.pr), close)?;
            }
        }
        Ok(None)
    }
}
