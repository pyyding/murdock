//! The same with this computer's own file, store and folders.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use super::setup::{Found, Line, Opens, Plan, Setup, Store, goes, join, plan, save};
use crate::config::{self, RepoRef};
use crate::git::scan::{self, Limits};

/// How far down a home folder a clone is looked for.
const LEVELS: usize = 2;

fn file() -> Result<PathBuf> {
    config::default_path().with_context(crate::brand::no_home)
}

fn settings() -> Result<String> {
    match std::fs::read_to_string(file()?) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        read => read.context("the settings do not read"),
    }
}

/// What the person's other computer would get.
pub fn goes_from_here() -> Result<Vec<Line>> {
    let refused = std::cell::RefCell::new(None);
    let signed_in = |account: &str| match crate::secrets::get(account) {
        Ok(token) => token.is_some(),
        Err(e) => {
            *refused.borrow_mut() = Some(e);
            false
        }
    };
    let lines = goes(&settings()?, &signed_in)?;
    // Not "signed out": what cannot be read now may be read after the yes, and go.
    refused.into_inner().map_or(Ok(lines), Err)
}

/// The one answer with tokens in it. Read once a person said yes, and never before.
pub fn setup_of_here(themes: Option<&Path>) -> Result<Setup> {
    crate::secrets::ask_again();
    Setup::of(&settings()?, &Store, themes)
}

pub fn plan_here(setup: &Setup, opens: Opens) -> Result<Plan> {
    crate::secrets::ask_again();
    plan(&settings()?, setup, &Store, opens)
}

/// Whether the tokens would be in a file here, as this computer has no store for them.
pub fn no_store_here() -> bool {
    crate::secrets::store() == crate::secrets::Store::File
}

pub fn save_here(setup: &Setup, shown: &Plan, themes: Option<&Path>, opens: Opens) -> Result<()> {
    config::connection_writes_allowed(crate::brand::made_up_host())?;
    save(&file()?, setup, shown, &Store, themes, opens)
}

/// Looks two folders down the home for clones of what came.
pub fn find_clones(came: &[RepoRef]) -> Result<Found> {
    let home = crate::brand::home().with_context(crate::brand::no_home)?;
    let limits = Limits { depth: LEVELS, ..Limits::of_a_home() };
    join(&file()?, came, &scan::look_through(&home, &limits))
}

/// The same for a folder a person picked.
pub fn find_clones_in(folder: &Path, came: &[RepoRef]) -> Result<Found> {
    let all = crate::session::repositories::in_folder(folder);
    let clones: Vec<_> = all.repositories.into_iter().flat_map(|r| r.checkouts).collect();
    join(&file()?, came, &clones)
}
