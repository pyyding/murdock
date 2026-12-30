use super::Session;
use crate::config::RepoRef;
use crate::git::{Git, RepoStamp, repo_stamp, scan};
use anyhow::Context as _;
use anyhow::Result;
use std::path::{Path, PathBuf};

impl Session {
    /// The connection this repository is filed under: the one it is bound to, signed in or not,
    /// else its host's name. A repository with no host is under none, unless its entry
    /// names one.
    pub fn account(&self) -> Option<String> {
        let bound = self.config.binding(&self.repo, None).ok().map(|c| c.id());
        if self.repo.is_local() {
            return bound;
        }
        let host = || self.repo.provider.map_or_else(|| self.forge.kind().to_string(), |p| p.to_string());
        Some(bound.unwrap_or_else(host))
    }

    /// Whether a link's repository is this one. One made while it had no origin still names its folder.
    pub fn is_at(&self, at: &crate::link::Place) -> bool {
        let folder = || self.common_dir().is_some_and(|dir| RepoRef::local(dir).same(&at.repo));
        self.place.same(at) || at.repo.is_local() && folder()
    }

    pub fn local_only(&self) -> bool {
        self.forge.kind() == crate::forge::ProviderKind::Local
    }

    pub fn git(&self) -> Result<&Git> {
        self.git
            .as_ref()
            .context("this action needs a working checkout; use Clone in Settings › Repositories")
    }

    pub fn review_git(&self) -> Result<Git> {
        self.git.as_ref().or(self.review.as_ref()).cloned().context("no repository object store")
    }

    pub fn git_dir(&self) -> Option<&std::path::Path> {
        self.dirs.as_ref().map(|d| d.git_dir.as_path())
    }

    pub fn common_dir(&self) -> Option<&std::path::Path> {
        self.dirs.as_ref().map(|d| d.common_dir.as_path())
    }

    pub fn has_local(&self, branch: &str) -> bool {
        self.local_branches.read().unwrap_or_else(|e| e.into_inner()).iter().any(|b| b == branch)
    }

    /// Each branch that is checked out, and where: in the clone or in a worktree of it, wherever that is.
    pub fn checked_out(&self) -> Vec<(String, PathBuf)> {
        self.checkouts(scan::head_of)
    }

    /// The checkouts that are there now and have a branch, as `branch` reads it. By git's files and not by git, for the
    /// moment something opens; the scan of the computer enters no hidden folder.
    fn checkouts(&self, branch: fn(&Path) -> Option<String>) -> Vec<(String, PathBuf)> {
        let (Some(git), Some(dirs)) = (&self.git, &self.dirs) else { return Vec::new() };
        // Where the clone keeps its `.git` elsewhere, that does not say where the clone is.
        let mut folders = Vec::from_iter(git.root().canonicalize().ok());
        for folder in scan::folders_of(&dirs.common_dir) {
            if !folders.contains(&folder) && self.has_checkout(&folder) {
                folders.push(folder);
            }
        }
        folders.into_iter().filter_map(|at| Some((branch(&at)?, at))).collect()
    }

    /// Whether the checkout at `folder` is of this clone.
    pub fn has_checkout(&self, folder: &Path) -> bool {
        let of_this = |repo: RepoRef| self.common_dir().is_some_and(|dir| RepoRef::local(dir).same(&repo));
        scan::itself(folder).is_some_and(of_this)
    }

    pub fn checkout_of(&self, branch: &str) -> Option<PathBuf> {
        Some(self.checked_out().into_iter().find(|(b, _)| b == branch)?.1)
    }

    /// The checkout whose uncommitted files are `branch`'s, also in the middle of a rebase of it.
    pub fn work_on(&self, branch: &str) -> Result<Git> {
        let mut all = self.checkouts(scan::branch_at).into_iter();
        let (_, at) =
            all.find(|(b, _)| b == branch).with_context(|| format!("{branch} is not checked out"))?;
        Git::open(&at)
    }

    /// git refuses to rebase or check out a branch that another worktree holds.
    pub fn git_for(&self, branch: &str) -> Result<Git> {
        if let Some(path) = self.checkout_of(branch)
            && self.git.as_ref().is_none_or(|g| g.root() != path)
        {
            tracing::debug!(target: "murdock::git", "{branch} is checked out in {}", path.display());
            return Git::open(&path);
        }
        self.git().cloned()
    }

    /// For `worked_at`, off the window's own thread.
    pub fn look_at_work(&self) {
        if let Some(d) = &self.dirs {
            crate::git::look_at_work(&d.common_dir);
        }
    }

    pub fn worked_at(&self) -> Option<std::time::SystemTime> {
        self.dirs.as_ref().and_then(|d| crate::git::worked_at(&d.git_dir, &d.common_dir))
    }

    /// One number for where everything is that the rows go by, here, on origin and in the record.
    pub fn tips(&self) -> Option<u64> {
        let record = self.record_tip();
        self.tips_over(&self.git.as_ref()?.refs().ok()?, record)
    }

    pub fn record_tip(&self) -> Option<String> {
        self.git.as_ref()?.data_ref_tip(crate::brand::DATA_REF)
    }

    /// `record`: its `record_tip` before what goes by it was read, so that one written meanwhile is news.
    pub fn tips_over(&self, refs: &crate::git::Refs, record: Option<String>) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        let told = std::collections::BTreeSet::from_iter(self.told_by_origin(self.git.as_ref()?).ok()?);
        let mut all = std::hash::DefaultHasher::new();
        record.hash(&mut all);
        for b in &told {
            (b, refs.head(b).map(|tip| &tip.sha), refs.origin.get(b)).hash(&mut all);
        }
        Some(all.finish())
    }

    pub fn repo_stamp(&self) -> Option<RepoStamp> {
        self.dirs.as_ref().map(|d| repo_stamp(&d.git_dir, &d.common_dir))
    }
}
