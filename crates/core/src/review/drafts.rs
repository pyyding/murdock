use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::forge::{InlineAnchor, ReadAt};

use super::Scope;
use super::library::Document;
use super::private::Private;

pub type Library = super::library::Library<Drafts>;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drafts {
    pub drafts: Vec<Draft>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub id: u64,
    pub on: Place,
    pub body: String,
    pub caret: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stayed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sending: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known: Option<Vec<u64>>,
    /// What the comment said that this is an edit of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Change,
    Lines { anchor: InlineAnchor, head: Option<ReadAt> },
    Reply { parent: u64, anchor: Option<InlineAnchor> },
    Edit { comment: u64 },
    Held { id: u64, body: String },
}

impl Place {
    pub fn is(&self, other: &Place) -> bool {
        match (self, other) {
            (Place::Lines { anchor: a, .. }, Place::Lines { anchor: b, .. }) => a == b,
            (Place::Reply { parent: a, .. }, Place::Reply { parent: b, .. }) => a == b,
            _ => self == other,
        }
    }
}

pub fn new_id() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |d| d.as_nanos() as u64)
}

impl Draft {
    pub fn on_its_way(&self) -> bool {
        self.sending == Some(std::process::id())
    }

    pub fn state(&self) -> String {
        match (self.stayed, self.failed) {
            (true, _) => {
                let n = self.body.matches("](file://").count();
                format!("Upload failed · {n} picture{}", crate::text::plural(n))
            }
            (_, true) => "Couldn’t post".into(),
            _ => "Draft".into(),
        }
    }

    pub fn first_line(&self) -> &str {
        let picture = |l: &&str| l.starts_with("![") && l.ends_with(')');
        let lines = || self.body.lines().map(str::trim).filter(|l| !l.is_empty());
        let words = lines().find(|l| !picture(l));
        words.unwrap_or_else(|| if lines().next().is_some() { "Picture" } else { "" })
    }
}

impl Drafts {
    pub fn keep(&mut self, mut draft: Draft) {
        match self.drafts.iter_mut().find(|d| d.id == draft.id) {
            Some(there) => {
                draft.on = there.on.clone();
                *there = draft;
            }
            None => self.drafts.push(draft),
        }
    }

    pub fn take(&mut self, id: u64) -> Option<Draft> {
        let at = self.drafts.iter().position(|d| d.id == id)?;
        Some(self.drafts.remove(at))
    }
}

impl Library {
    pub fn edit(&self, scope: &Scope, edit: impl FnOnce(&mut Drafts)) -> Result<Drafts> {
        let ((), after) = self.change(scope, |d: &mut Drafts| {
            edit(d);
            Ok(())
        })?;
        Ok(after)
    }
}

impl Private for Drafts {
    fn join(&mut self, older: Self) {
        for d in older.drafts {
            if self.drafts.iter().all(|mine| mine.id != d.id) {
                self.drafts.push(d);
            }
        }
    }
    fn texts(&mut self) -> Vec<&mut String> {
        self.drafts
            .iter_mut()
            .flat_map(|d| {
                let held = match &mut d.on {
                    Place::Held { body, .. } => Some(body),
                    _ => None,
                };
                std::iter::once(&mut d.body).chain(held).chain(&mut d.over)
            })
            .collect()
    }
}

impl Document for Drafts {
    const DIR: &'static str = "comment-drafts";
    fn parse(text: &str) -> Result<Self> {
        Ok(serde_json::from_str(text)?)
    }
    fn is_empty(&self) -> bool {
        self.drafts.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(id: u64, on: Place, body: &str) -> Draft {
        Draft {
            id,
            on,
            body: body.into(),
            caret: body.len(),
            failed: false,
            stayed: false,
            over: None,
            sending: None,
            known: None,
        }
    }

    fn lines(n: u32, head: &str) -> Place {
        Place::Lines { anchor: InlineAnchor::line("a.rs", Some(n), None), head: Some(head.into()) }
    }

    #[test]
    fn two_drafts_on_a_line_are_both_kept_and_an_empty_file_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::of(dir.path(), &crate::review::private::Owner::local());
        let scope = Scope::PullRequest(7);
        lib.edit(&scope, |d| d.keep(draft(1, lines(4, "old"), "one"))).unwrap();
        lib.edit(&scope, |d| d.keep(draft(2, Place::Change, "\n all\nof it"))).unwrap();
        let now = lib.edit(&scope, |d| d.keep(draft(3, lines(4, "new"), "two"))).unwrap();
        assert_eq!(now.drafts.iter().map(|d| d.first_line()).collect::<Vec<_>>(), ["one", "all", "two"]);
        assert_eq!(lib.load(&scope).unwrap(), Some(now));
        lib.edit(&scope, |d| {
            for id in [1, 2, 3] {
                d.take(id).unwrap();
            }
        })
        .unwrap();
        assert!(!lib.path(&scope).exists());
    }

    #[test]
    fn one_whose_lines_moved_while_it_was_written_stays_on_them() {
        let mut d = Drafts::default();
        d.keep(draft(1, lines(4, "old"), "one"));
        d.drafts[0].on = lines(9, "new");
        d.keep(draft(1, lines(4, "old"), "one more"));
        assert_eq!(d.drafts, [draft(1, lines(9, "new"), "one more")]);
    }

    #[test]
    fn a_draft_whose_picture_stayed_says_so_and_how_many() {
        let mut d = draft(1, Place::Change, "See ![](file:///a.png) and ![](file:///b.png)");
        assert_eq!(d.state(), "Draft");
        d.failed = true;
        assert_eq!(d.state(), "Couldn’t post");
        d.stayed = true;
        assert_eq!(d.state(), "Upload failed · 2 pictures");
    }

    #[test]
    fn only_the_process_sending_it_holds_it_back() {
        let mut d = draft(1, Place::Change, "x");
        d.sending = Some(std::process::id());
        assert!(d.on_its_way());
        d.sending = Some(std::process::id().wrapping_add(1));
        assert!(!d.on_its_way());
    }
}
