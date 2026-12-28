use std::path::Path;

use anyhow::{Context as _, Result};

use super::Session;
use crate::brand::CLI;
use crate::review::{attachments, library::Library, pending, private::Owner};

#[derive(Default)]
pub struct Docs {
    pub kinds: crate::review::kinds::Rules,
    pub settings: crate::review::settings::Settings,
    pub assets: Vec<BranchAsset>,
}

#[derive(Debug, Clone)]
pub struct BranchAsset {
    pub path: std::path::PathBuf,
    pub title: String,
    pub branch: String,
    pub number: usize,
    pub used: Vec<String>,
    pub stale: Option<String>,
    /// The address it went up to for the pull request's description.
    pub sent: Option<String>,
}

impl Session {
    fn mine(&self) -> Result<(&Path, Owner)> {
        let dir = self
            .common_dir()
            .with_context(|| format!("run {CLI} inside the repository to write comments"))?;
        let mut owner = self.owner.lock().unwrap();
        let owner = owner.get_or_insert_with(|| self.whose(dir));
        Ok((dir, owner.clone()))
    }

    fn whose(&self, dir: &Path) -> Owner {
        let owner = self.forge.owner();
        owner.clone().settled(dir).unwrap_or_else(|e| {
            tracing::warn!(target: "murdock::library", "drafts not carried over: {e:#}");
            owner
        })
    }

    pub fn settle_owner(&self) {
        let Some(dir) = self.common_dir() else { return };
        let mut owner = self.owner.lock().unwrap();
        if owner.as_ref().is_none_or(Owner::unnamed) {
            *owner = Some(self.whose(dir));
        }
    }

    pub fn drafts(&self) -> Result<crate::review::drafts::Library> {
        self.mine().map(|(dir, owner)| Library::of(dir, &owner))
    }

    pub fn pending(&self) -> Result<pending::Library> {
        self.mine().map(|(dir, owner)| Library::of(dir, &owner))
    }

    pub fn seen(&self) -> Result<crate::review::seen::Library> {
        self.mine().map(|(dir, owner)| Library::of(dir, &owner))
    }

    pub fn own_pictures(&self) -> Result<attachments::Store> {
        self.mine().map(|(dir, owner)| attachments::Store::of(dir, &owner))
    }

    /// What is kept here for a change: `branch` is its own, where it has one.
    pub fn docs_for(&self, branch: Option<&str>) -> Docs {
        Docs { assets: self.read_assets(branch), kinds: self.kind_rules(), settings: self.review_settings() }
    }

    fn read_assets(&self, branch: Option<&str>) -> Vec<BranchAsset> {
        use crate::review::assets;
        let (Some(git), Some(branch)) = (self.git.as_ref(), branch) else { return Vec::new() };
        let all = assets::list(git, branch).unwrap_or_else(|e| {
            tracing::warn!(target: "murdock::library", "assets of {branch}: {e:#}");
            Vec::new()
        });
        let mut said: std::collections::HashMap<Option<String>, Option<String>> = Default::default();
        let description = crate::stack::Store::load(git)
            .ok()
            .and_then(|s| s.branches.get(branch).and_then(|t| t.description.clone()));
        all.iter()
            .enumerate()
            .filter_map(|(n, a)| {
                let path = assets::path(git, a).ok()?;
                let stale = said
                    .entry(a.head.clone())
                    .or_insert_with(|| assets::since(git, branch, a).warning())
                    .clone();
                let title = a.caption.clone().unwrap_or_else(|| a.name.clone());
                let used = assets::uses(git, a, description.as_deref()).iter().map(|u| u.says()).collect();
                let sent = a.uploaded.clone().filter(|_| a.pr.is_some());
                Some(BranchAsset {
                    path,
                    title,
                    stale,
                    branch: branch.to_string(),
                    number: n + 1,
                    used,
                    sent,
                })
            })
            .collect()
    }

    pub fn review_settings(&self) -> crate::review::settings::Settings {
        let mine =
            crate::config::Config::load().map(|c| c.review).unwrap_or_else(|_| self.config.review.clone());
        crate::review::settings::resolve(self.git.as_ref().map(|g| g.root()), &mine)
    }

    pub fn kind_rules(&self) -> crate::review::kinds::Rules {
        self.git.as_ref().map(|g| crate::review::kinds::Rules::load_or_default(g.root())).unwrap_or_default()
    }
}
