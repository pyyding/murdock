use super::Session;
use crate::config::RepoRef;
use crate::git::{Checkout, Git, RepoStamp, repo_stamp, scan};
use anyhow::Context as _;
use anyhow::Result;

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

    pub fn checked_out(&self) -> Vec<(String, std::path::PathBuf)> {
        let checkouts = self.checkouts.read().unwrap_or_else(|e| e.into_inner());
        checkouts.iter().filter_map(|c| Some((scan::head_of(&c.path)?, c.path.clone()))).collect()
    }

    /// Each branch a linked worktree has open, wherever that is. `checked_out` has those a scan came by, which enters no
    /// hidden folder. By git's files and not by git, for the moment something opens.
    pub fn in_worktrees(&self) -> Vec<(String, std::path::PathBuf)> {
        let Some(dirs) = &self.dirs else { return Vec::new() };
        let own = self.git.as_ref().and_then(|git| git.root().canonicalize().ok());
        let linked = |path: &std::path::PathBuf| {
            Some(path) != own.as_ref() && scan::git_dir_of(path).is_some_and(|(_, linked)| linked)
        };
        let folders = scan::folders_of(&dirs.common_dir).into_iter().filter(linked);
        folders.filter_map(|path| Some((scan::head_of(&path)?, path))).collect()
    }

    /// `checked_out`, and what a rebase is unfinished on: for finding a branch by its place, not for writing there.
    pub fn branches_at(&self) -> Vec<(String, std::path::PathBuf)> {
        let checkouts = self.checkouts.read().unwrap_or_else(|e| e.into_inner());
        checkouts.iter().filter_map(|c| Some((scan::branch_at(&c.path)?, c.path.clone()))).collect()
    }

    pub fn rescan(&self, found: &[Checkout]) {
        let mut fresh: Vec<Checkout> = scan::checkouts_of(found, &self.repo).into_iter().cloned().collect();
        let mut checkouts = self.checkouts.write().unwrap_or_else(|e| e.into_inner());
        for old in checkouts.drain(..) {
            if !fresh.iter().any(|c| c.path == old.path) && old.path.join(".git").exists() {
                fresh.push(old);
            }
        }
        *checkouts = fresh;
    }

    pub fn adopt(&self, checkout: Checkout) {
        let mut checkouts = self.checkouts.write().unwrap_or_else(|e| e.into_inner());
        if !checkouts.iter().any(|c| c.path == checkout.path) {
            tracing::info!(target: "murdock::ui", "{} has a checkout at {}", self.repo.full_name(), checkout.path.display());
            checkouts.push(checkout);
        }
    }

    pub fn checkout_of(&self, branch: &str) -> Option<std::path::PathBuf> {
        if let Some((_, path)) = self.checked_out().into_iter().find(|(b, _)| b == branch) {
            return Some(path);
        }
        let git = self.git.as_ref()?;
        git.worktree_of(branch).ok().flatten()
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
