use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::files;
use super::{Layer, lines};
use crate::config::{self, Config, PickedRepo, home_short};

pub struct Mine {
    pub cli: String,
    pub(super) config: PathBuf,
    pub(super) text: String,
    pub(super) cfg: Config,
}

impl Mine {
    pub fn read() -> Result<Mine> {
        let config = config::default_path().with_context(crate::brand::no_home)?;
        let text = read(&config)?.unwrap_or_default();
        let cfg = Config::load()?;
        Ok(Mine { cli: super::command(), config, text, cfg })
    }

    pub fn layer(&self) -> &Layer {
        &self.cfg.workflow
    }

    pub fn repos(&self) -> Vec<&PickedRepo> {
        self.cfg.repos.iter().filter(|p| !p.hidden).collect()
    }

    pub(super) fn personal(&self) -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> = ["claude", "codex"].iter().filter_map(|a| files::personal(a)).collect();
        all.extend(files::codex_home().map(|c| c.join("AGENTS.md")));
        all.extend(self.layer().pointers());
        all.sort();
        all.dedup();
        all
    }

    pub(super) fn carrying(&self, all: Vec<PathBuf>) -> Vec<PathBuf> {
        all.into_iter().filter(|p| read(p).ok().flatten().is_some_and(|t| lines::has(&t))).collect()
    }

    pub fn now(&self) -> Option<String> {
        let on = self.layer().local_prs_on()?;
        if !on {
            return Some("Agent setup is off.".into());
        }
        if self.carrying(self.personal()).is_empty() {
            return Some("Setup is incomplete. Your agents still need instructions.".into());
        }
        Some("Your agents use this setup in the repositories you pick.".into())
    }
}

pub(super) fn name_of(path: &Path, root: Option<&Path>) -> String {
    let inside = root.and_then(|r| path.strip_prefix(r).or_else(|_| path.strip_prefix(files::real(r))).ok());
    match inside {
        Some(inside) => inside.display().to_string(),
        None => home_short(path),
    }
}

pub(super) fn read(path: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}
