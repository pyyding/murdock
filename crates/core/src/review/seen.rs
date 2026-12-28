use std::collections::BTreeSet;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::{Scope, library};

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Seen {
    ids: BTreeSet<u64>,
    #[serde(skip)]
    begun: bool,
}

impl super::private::Private for Seen {
    fn join(&mut self, older: Self) {
        self.ids.extend(older.ids);
    }
    fn texts(&mut self) -> Vec<&mut String> {
        Vec::new()
    }
}

impl library::Document for Seen {
    const DIR: &'static str = "comments-seen";

    fn parse(text: &str) -> Result<Self> {
        Ok(Self { begun: true, ..serde_json::from_str(text)? })
    }
}

pub type Library = library::Library<Seen>;

impl Library {
    pub fn unseen(&self, pr: u64, ids: &[u64]) -> Result<Vec<u64>> {
        let scope = Scope::PullRequest(pr);
        if let Some(seen) = self.load(&scope)? {
            return Ok(ids.iter().copied().filter(|id| !seen.ids.contains(id)).collect());
        }
        self.change(&scope, |seen| {
            if !seen.begun {
                seen.ids.extend(ids);
            }
            Ok(ids.iter().copied().filter(|id| !seen.ids.contains(id)).collect())
        })
        .map(|(new, _)| new)
    }

    pub fn saw(&self, pr: u64, ids: &[u64]) -> Result<()> {
        self.change(&Scope::PullRequest(pr), |seen| {
            seen.ids.extend(ids);
            Ok(())
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_there_first_is_seen_and_what_came_since_is_new_until_it_is_shown() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::of(dir.path(), &super::super::private::Owner::local());
        let new = |pr, ids: &[u64]| lib.unseen(pr, ids).unwrap();
        assert!(new(7, &[1, 2]).is_empty());
        assert_eq!(new(7, &[1, 2, 3, 4]), [3, 4]);
        assert_eq!(new(7, &[1, 2, 3, 4]), [3, 4], "asking is not seeing");
        lib.saw(7, &[3]).unwrap();
        assert_eq!(new(7, &[1, 2, 3, 4]), [4]);
        assert!(new(8, &[]).is_empty());
        assert_eq!(new(8, &[9]), [9]);
    }
}
