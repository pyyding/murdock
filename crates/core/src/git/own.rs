//! What a merged pull request changed itself. One squashed out of a stack still has the commits of those that merged
//! under it, which its destination holds as other commits, so their merge base says too much.

use std::path::PathBuf;

use anyhow::Result;

use super::{Compared, Git, Scope, args};

/// More commits than this are not tried one by one.
const TRIED: usize = 100;

/// What is known of a merged pull request besides its two commits.
#[derive(Debug, Clone, Copy, Default)]
pub struct Before<'a> {
    /// What its commits sat on while it was open, read here then ([`Git::note_own`], the stack's own record).
    pub base: Option<&'a str>,
    /// The host's word on where its destination stood: before the merge, but maybe long before.
    pub destination: Option<&'a str>,
}

impl Git {
    fn own_dir(&self) -> PathBuf {
        self.common_dir.join(crate::brand::ID).join("own")
    }

    /// Keeps what an open pull request's commits sit on, for when it has merged and nothing says it any more.
    pub fn note_own(&self, number: u64, head: &str, base: &str) {
        self.note(number, format!("{head} {base}\n"));
    }

    fn note(&self, number: u64, text: String) {
        let path = self.own_dir().join(number.to_string());
        if std::fs::read_to_string(&path).is_ok_and(|had| had == text) {
            return;
        }
        if let Err(e) = crate::disk::write_whole(&path, text.as_bytes()) {
            tracing::warn!(target: "murdock::git", "what #{number} sits on is not noted: {e:#}");
        }
    }

    /// What was noted of it, if that was at `head`.
    pub fn noted_own(&self, number: u64, head: &str) -> Option<String> {
        self.noted(number, head).map(|(base, _)| base)
    }

    /// The same, with the squash it was measured by, once one was: that takes a while and never changes.
    fn noted(&self, number: u64, head: &str) -> Option<(String, Option<String>)> {
        let had = std::fs::read_to_string(self.own_dir().join(number.to_string())).ok()?;
        let mut words = had.split_whitespace().map(str::to_string);
        let (at, base) = (words.next()?, words.next()?);
        (at == head).then(|| (base, words.next()))
    }

    /// What the pull request at `head`, merged as `merge`, changed itself. None where nothing says it for sure.
    pub fn diff_own(
        &self,
        number: u64,
        head: &str,
        merge: Option<&str>,
        before: Before,
    ) -> Result<Option<Compared>> {
        let (head, scope) = (self.commit_id(head)?, Scope::PullRequest(number));
        let under = |rev: Option<&str>| {
            let base = self.merge_base(&self.commit_id(rev?).ok()?, &head).ok()?;
            (base != head).then_some(base)
        };
        let base = under(before.base);
        let merge = merge.and_then(|m| self.commit_id(m).ok()).filter(|m| *m != head);
        let parents = merge.as_deref().map(|m| self.parents(m)).transpose()?.unwrap_or_default();
        let holds = merge.as_deref().is_some_and(|merge| self.is_ancestor(&head, merge));
        let base = match (&merge, &parents[..]) {
            (Some(merge), [first]) if !holds => {
                let measured = self.noted(number, &head).filter(|(_, by)| by.as_ref() == Some(merge));
                Some(match measured {
                    Some((base, _)) => base,
                    None => {
                        let base = self.squashed_from(&head, merge, first, base)?;
                        self.note(number, format!("{head} {base} {merge}\n"));
                        base
                    }
                })
            }
            (Some(_), [first, _, ..]) if holds => under(Some(first)).or(base),
            // Fast-forwarded: what the destination had before is no part of it, whatever was read here.
            _ => match (base, under(before.destination)) {
                (Some(here), Some(host)) if self.is_ancestor(&here, &host) => Some(host),
                (here, host) => here.or(host),
            },
        };
        base.map(|base| self.compare(scope, base, head)).transpose()
    }

    /// The commit from which `head` changes the very lines that `merge` changed on `first`. The change of one that
    /// was rebased is spread over several commits of which `merge` is the last, so that one is not measured by it.
    fn squashed_from(&self, head: &str, merge: &str, first: &str, base: Option<String>) -> Result<String> {
        let whole = self.merge_base(first, head)?;
        let line = self.run(&args!["rev-list", "--reverse", "--first-parent", self.range(&whole, head)?])?;
        let mut tried: Vec<&str> = [whole.as_str()].into_iter().chain(line.lines()).collect();
        tried.pop();
        let rebased = self.written_by(head)? == self.written_by(merge)?;
        if !rebased && tried.len() <= TRIED {
            let landed = self.lines_changed(first, merge)?;
            for from in base.as_deref().into_iter().chain(tried) {
                if self.lines_changed(from, head)? == landed {
                    return Ok(from.to_string());
                }
            }
        }
        Ok(base.unwrap_or(whole))
    }

    /// Who wrote a commit and when, which a rebase keeps and a squash does not.
    fn written_by(&self, commit: &str) -> Result<String> {
        self.run(&args!["log", "-1", "--format=%an%x00%ae%x00%at", self.rev(commit)?])
    }

    /// The lines taken away and added, by file, wherever in it they stand.
    fn lines_changed(&self, from: &str, to: &str) -> Result<Vec<String>> {
        let words = args!["diff", "-U0", "--no-color", "--no-ext-diff", "--no-textconv", "--no-renames"];
        let mut words = words.to_vec();
        words.extend([self.rev(from)?.into(), self.rev(to)?.into()]);
        let told = self.run(&words)?;
        let placed = |l: &&str| !l.starts_with("@@ ") && !l.starts_with("index ");
        Ok(told.lines().filter(placed).map(str::to_string).collect())
    }
}
