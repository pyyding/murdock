//! The submodules of a checkout that are otherwise than its branch says, and whose work that is.

use anyhow::Result;

use super::rev::Arg;
use super::{Commit, Git, args, literal};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submodule {
    pub path: String,
    pub is: Is,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Is {
    /// Only at another commit than the branch says, which others have: git leaves it there as the branch moves.
    Elsewhere,
    Edited,
    /// At a commit that no branch or tag of its origin has, and nothing on origin here names, by title.
    Unsent(String),
}

/// What nobody committed in a checkout.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Work {
    /// How many files, and submodules that were staged.
    pub files: usize,
    pub submodules: Vec<Submodule>,
}

impl Work {
    /// The submodules that hold work of the person's.
    pub fn held(&self) -> impl Iterator<Item = &Submodule> {
        self.submodules.iter().filter(|s| s.is != Is::Elsewhere)
    }

    pub fn elsewhere(&self) -> Vec<&str> {
        self.submodules.iter().filter(|s| s.is == Is::Elsewhere).map(|s| s.path.as_str()).collect()
    }

    pub fn count(&self) -> usize {
        self.files + self.held().count()
    }

    /// What is in the way of what needs a clean checkout, and what helps.
    pub fn refuses(&self) -> Option<String> {
        if self.files > 0 {
            return Some("the working tree has uncommitted changes; commit or stash them first".into());
        }
        self.held().next().map(|Submodule { path, is }| match is {
            Is::Unsent(title) => format!(
                "the submodule {path} is at {}, a commit that is on no branch of its origin; push it from there first",
                crate::text::in_quotes(title)
            ),
            _ => format!("the submodule {path} has changed files; commit or stash them in it first"),
        })
    }
}

impl Git {
    pub fn work_here(&self) -> Result<Work> {
        let mut work = Work::default();
        let mut said = self.names(&args!["status", "--porcelain=v2", "--untracked-files=no"])?.into_iter();
        while let Some(line) = said.next() {
            let mut fields = line.split(' ');
            let (kind, xy, sub) = (fields.next(), fields.next(), fields.next().unwrap_or_default());
            if kind == Some("2") {
                said.next(); // what it was called before
            }
            // Staged or in a conflict it is a file like any other.
            if !(kind == Some("1") && xy == Some(".M") && sub.starts_with('S')) {
                work.files += 1;
                continue;
            }
            let path = line.splitn(9, ' ').last().unwrap_or_default().to_string();
            let is = match &sub[1..] {
                "C.." => self.submodule_at(&path)?,
                _ => Is::Edited,
            };
            work.submodules.push(Submodule { path, is });
        }
        Ok(work)
    }

    /// What one with no changed file in it is at.
    fn submodule_at(&self, path: &str) -> Result<Is> {
        let at = Git::open(&self.root.join(path))?;
        let unsent = at.run(&args!["rev-list", "--max-count=1", "HEAD", "--not", "--remotes", "--tags"])?;
        // One that was fetched by its id alone, as a shallow one is, is on no branch there.
        let named = || self.named_for("--remotes=origin".into(), path, &at.rev_parse("HEAD")?);
        Ok(match unsent.trim().is_empty() || named()? {
            true => Is::Elsewhere,
            false => Is::Unsent(at.head_message_of("HEAD")?.subject),
        })
    }

    /// Whether a commit of `among` had the submodule at `path` at `commit`.
    fn named_for(&self, among: Arg, path: &str, commit: &str) -> Result<bool> {
        let path = literal(path);
        let all = self.names(&args!["log", "--format=", "--raw", "--no-abbrev", among, "--", path])?;
        Ok(all.iter().any(|line| line.contains(commit)))
    }

    /// The submodules that go back to an older commit from `over` to `at`, each with the commit here that had moved it.
    /// The older one is known by where this repository had it before, as the submodule itself may lack the newer one.
    pub fn submodules_back(&self, over: &str, at: &str) -> Result<Vec<(String, Commit)>> {
        let (from, to) = (self.rev(over)?, self.rev(at)?);
        let said = self.names(&args!["diff-tree", "-r", "--raw", "--no-abbrev", "--no-renames", from, to])?;
        let mut out = Vec::new();
        for pair in said.as_chunks::<2>().0 {
            let [":160000", "160000", old, new, _] = pair[0].split(' ').collect::<Vec<_>>()[..] else {
                continue;
            };
            let path = &pair[1];
            let of = Git::open(&self.root.join(path)).ok();
            let is_older = match of.filter(|of| of.has_commit(new) && of.has_commit(old)) {
                Some(of) => of.is_ancestor(new, old),
                None => self.named_for(self.rev(over)?.into(), path, new)?,
            };
            if is_older {
                let by = args!["log", "--max-count=1", "--format=%H", self.rev(over)?, "--", literal(path)];
                let by = self.run(&by)?.trim().to_string();
                out.extend(self.read_commits(&[by])?.pop().map(|by| (path.clone(), by)));
            }
        }
        Ok(out)
    }
}
