use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::config::{Config, PickedRepo, RepoRef};
use crate::disk::lock_beside;
use crate::git::{Git, scan};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unpicked {
    pub path: PathBuf,
    pub repo: RepoRef,
    pub branch: String,
}

impl Unpicked {
    pub fn name(&self) -> String {
        match self.repo.is_local() {
            true => self.repo.repo.clone(),
            false => self.repo.full_name(),
        }
    }

    pub fn place(&self) -> String {
        crate::config::home_short(&self.path)
    }

    pub fn picked(&self, cfg: &Config, hidden: bool) -> PickedRepo {
        let connection = cfg.binding_at(&self.repo, &self.path).ok().map(|c| c.id());
        PickedRepo { connection, path: Some(self.path.clone()), hidden, ..PickedRepo::of(self.repo.clone()) }
    }
}

pub fn file() -> Option<PathBuf> {
    crate::brand::data_dir().map(|d| d.join("unpicked.json"))
}

pub fn read_by_app(cfg: &Config, checkout: &scan::Checkout) -> bool {
    let here = scan::itself(&checkout.path);
    cfg.repos.iter().any(|p| match p.cloned_at() {
        Some(at) => here.is_some() && scan::itself(&at) == here,
        None => p.repo.same(&checkout.repo),
    }) || (cfg.configured().iter().any(|c| c.holds(&checkout.path))
        && !crate::session::local_picks(cfg, std::slice::from_ref(checkout)).is_empty())
}

pub fn note(git: &Git, branch: &str) -> Result<Option<Unpicked>> {
    let cfg = Config::load()?;
    note_in(&file().context("no data directory")?, &cfg, git, branch)
}

pub fn note_in(file: &Path, cfg: &Config, git: &Git, branch: &str) -> Result<Option<Unpicked>> {
    let Some(checkout) = scan::checkout_at(git.root()) else { return Ok(None) };
    if read_by_app(cfg, &checkout) {
        return Ok(None);
    }
    let noted = Unpicked { path: checkout.path, repo: checkout.repo, branch: branch.to_string() };
    let _alone = lock_beside(file)?;
    let mut all = load(file);
    all.retain(|u| u.path != noted.path);
    all.push(noted.clone());
    save(file, &all)?;
    Ok(Some(noted))
}

pub fn pending() -> Vec<Unpicked> {
    match (file(), Config::load()) {
        (Some(file), Ok(cfg)) => pending_in(&file, &cfg),
        _ => Vec::new(),
    }
}

pub fn pending_in(file: &Path, cfg: &Config) -> Vec<Unpicked> {
    load(file)
        .into_iter()
        .filter(|u| scan::checkout_at(&u.path).is_some_and(|c| !read_by_app(cfg, &c)))
        .collect()
}

pub fn forget(path: &Path) -> Result<()> {
    forget_in(&file().context("no data directory")?, path)
}

pub fn forget_in(file: &Path, path: &Path) -> Result<()> {
    let _alone = lock_beside(file)?;
    let mut all = load(file);
    let before = all.len();
    all.retain(|u| u.path != path);
    if all.len() != before {
        save(file, &all)?;
    }
    Ok(())
}

fn load(file: &Path) -> Vec<Unpicked> {
    crate::disk::read_kept(file)
}

fn save(file: &Path, all: &[Unpicked]) -> Result<()> {
    crate::disk::write_whole(file, &serde_json::to_vec_pretty(all)?)
}
