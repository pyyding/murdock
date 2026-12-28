use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::forge::{Comment, Landed, NewComment, ProviderKind};

use super::Scope;
use super::library::Document;
use super::private::Private;

pub type Library = super::library::Library<PendingComments>;

pub const PENDING_ID_BASE: u64 = 1 << 62;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingComments {
    pub comments: Vec<NewComment>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<Receipt>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub known: Vec<u64>,
    pub comments: Vec<NewComment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
}

fn on_change(c: &NewComment, words: &str) -> bool {
    c.inline.is_none() && c.parent.is_none() && c.body == words
}

/// GitHub has threads on lines alone, so an answer to any other comment stands on the change.
pub fn as_kept(c: &NewComment, kind: ProviderKind, host: &[Comment]) -> NewComment {
    let on_a_line = |p: u64| host.iter().find(|h| h.id == p).is_none_or(|h| h.inline.is_some());
    match c.parent {
        Some(p) if kind == ProviderKind::GitHub && !on_a_line(p) => NewComment::general(&c.body),
        _ => c.clone(),
    }
}

pub fn is_posted(c: &NewComment, there: &Comment, kind: ProviderKind) -> bool {
    let letters = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let placed = match (&c.parent, &c.inline, &there.inline) {
        (Some(_), _, _) => there.parent == c.parent,
        (None, Some(a), Some(b)) => {
            let (a, b) = ((&a.path, a.to, a.from), (&b.path, b.to, b.from));
            a == b || (a.0 == b.0 && (b.1.or(b.2).is_none() || c.lost()))
        }
        (None, None, None) => there.parent.is_none(),
        _ => false,
    };
    // A chart that comes back from where none is drawn is fenced the one way.
    let sent = if kind.draws_charts() { c.body.clone() } else { crate::forge::charts::tidy(&c.body) };
    placed && letters(&sent) == letters(there.body_raw.as_ref().unwrap_or(&there.body))
}

impl PendingComments {
    pub fn is_empty(&self) -> bool {
        self.comments.is_empty() && self.summary.trim().is_empty()
    }

    pub fn took(&self, words: &str) -> bool {
        let Some(r) = self.receipt.as_ref().filter(|r| r.words.as_deref() == Some(words)) else {
            return false;
        };
        let here = self.summary.trim() == words || self.comments.iter().any(|c| on_change(c, words));
        let there = r.summary.as_deref().is_some_and(|s| s.trim() == words)
            || r.comments.iter().any(|c| on_change(c, words));
        there && !here
    }

    pub fn say(&mut self, words: &str) {
        let before = self.receipt.get_or_insert_default().words.replace(words.into());
        let mine = |c: &&mut NewComment| before.as_deref().is_some_and(|w| on_change(c, w));
        if self.summary.trim().is_empty() || before.as_deref() == Some(self.summary.trim()) {
            self.summary = words.into();
        } else if self.summary.trim() != words {
            match self.comments.iter_mut().find(mine) {
                Some(c) => c.body = words.into(),
                None => self.comments.push(NewComment::general(words)),
            }
        }
    }

    pub fn landed(&mut self, what: Landed) {
        let receipt = self.receipt.get_or_insert_default();
        match what {
            Landed::Comment(sent) => {
                let like = |c: &NewComment| {
                    let path = |c: &NewComment| c.inline.as_ref().map(|a| a.path.clone());
                    (&c.body, c.parent, path(c)) == (&sent.body, sent.parent, path(sent))
                };
                let all = &self.comments;
                if let Some(i) = all.iter().position(|c| c == sent).or_else(|| all.iter().position(like)) {
                    receipt.comments.push(self.comments.remove(i));
                }
            }
            Landed::Summary => receipt.summary = Some(std::mem::take(&mut self.summary)),
            Landed::Verdict => {}
        }
    }

    pub fn settle(&mut self, kind: ProviderKind, host: &[Comment]) {
        let Some(receipt) = &self.receipt else { return };
        let mut new: Vec<&Comment> =
            host.iter().filter(|c| c.author_is_me && !receipt.known.contains(&c.id)).collect();
        let mut there = |c: &NewComment| {
            let c = as_kept(c, kind, host);
            new.iter().position(|h| is_posted(&c, h, kind)).map(|i| new.remove(i))
        };
        let whole = |s: &str| NewComment::general(s);
        receipt.comments.iter().cloned().chain(receipt.summary.as_deref().map(whole)).for_each(|c| {
            there(&c);
        });
        let found: Vec<NewComment> = self.comments.iter().filter(|c| there(c).is_some()).cloned().collect();
        let summary = !self.summary.trim().is_empty() && there(&whole(&self.summary)).is_some();
        found.iter().for_each(|c| self.landed(Landed::Comment(c)));
        if summary {
            self.landed(Landed::Summary);
        }
    }

    pub fn find(&self, id: u64, body: &str) -> Result<usize> {
        id.checked_sub(PENDING_ID_BASE)
            .map(|i| i as usize)
            .filter(|i| self.comments.get(*i).is_some_and(|c| c.body == body))
            .context("it is no longer in the review")
    }
}

impl Library {
    pub fn edit<T>(
        &self,
        scope: &Scope,
        edit: impl FnOnce(&mut PendingComments) -> Result<T>,
    ) -> Result<(T, PendingComments)> {
        self.change(scope, edit)
    }

    /// How many comments wait to be sent, of each pull request that has any.
    pub fn waiting(&self) -> std::collections::HashMap<u64, usize> {
        let files = std::fs::read_dir(self.dir()).into_iter().flatten().flatten();
        let numbers = files.filter_map(|f| {
            f.file_name().to_str()?.strip_prefix("pull-request-")?.strip_suffix(".json")?.parse().ok()
        });
        let held =
            numbers.filter_map(|id| Some((id, self.load(&Scope::PullRequest(id)).ok()??.comments.len())));
        held.filter(|(_, n)| *n > 0).collect()
    }

    pub fn sending(&self, scope: &Scope) -> Result<std::fs::File> {
        crate::disk::lock_file(&self.path(scope).with_extension("sending"))
    }
}

impl Private for PendingComments {
    fn join(&mut self, older: Self) {
        let mine = self.comments.clone();
        self.comments.extend(older.comments.into_iter().filter(|c| !mine.contains(c)));
        let more = older.summary.trim();
        if self.summary.trim().is_empty() {
            self.summary = older.summary;
        } else if !more.is_empty() && !self.summary.contains(more) {
            self.summary = format!("{}\n\n{more}", self.summary.trim_end());
        }
        match (&mut self.receipt, older.receipt) {
            (Some(mine), Some(older)) => {
                mine.known.retain(|id| older.known.contains(id));
                mine.comments.extend(older.comments);
                mine.summary = mine.summary.take().or(older.summary);
                mine.words = mine.words.take().or(older.words);
            }
            (mine, older) => *mine = mine.take().or(older),
        }
    }
    fn texts(&mut self) -> Vec<&mut String> {
        let sent = self.receipt.iter_mut().flat_map(|r| {
            r.comments.iter_mut().map(|c| &mut c.body).chain(&mut r.summary).chain(&mut r.words)
        });
        self.comments.iter_mut().map(|c| &mut c.body).chain([&mut self.summary]).chain(sent).collect()
    }
}

impl Document for PendingComments {
    const DIR: &'static str = "pending-comments";
    fn parse(text: &str) -> Result<Self> {
        Ok(serde_json::from_str(text)?)
    }
    fn is_empty(&self) -> bool {
        PendingComments::is_empty(self)
    }
}

#[cfg(test)]
mod waiting {
    use super::*;

    #[test]
    fn only_a_pull_request_with_comments_waits() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::of(dir.path(), &crate::review::private::Owner::local());
        assert!(lib.waiting().is_empty(), "nothing was ever held");
        let two = PendingComments {
            comments: vec![NewComment::general("one"), NewComment::general("two")],
            ..Default::default()
        };
        lib.save(&Scope::PullRequest(7), &two).unwrap();
        lib.save(
            &Scope::PullRequest(8),
            &PendingComments { summary: "only words".into(), ..Default::default() },
        )
        .unwrap();
        lib.save(&Scope::Uncommitted, &two).unwrap();
        drop(lib.sending(&Scope::PullRequest(9)).unwrap());
        assert_eq!(lib.waiting(), [(7, 2)].into());
    }
}
