//! One world for the laws of the stack: origin, my clone, the host, whoever else acts in it, and two judges of what
//! came of a clean-up. Registers no law of its own (`docs/oracle.md`, "Other people and clutter").
//!
//! A law builds its shape in a [`World`], lets a [`Cast`] in, runs its press through the [`Scene`] and has that judged.

#![allow(dead_code, unused_imports)] // Each law uses the part it needs.

pub mod campaign;
pub mod cast;
pub mod history;
pub mod judge;
pub mod operation;
pub mod press;
pub mod pulls;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::git::journal::Recording;

use super::support::*;
#[allow(unused_imports)] // Not each law lets others in.
pub use cast::{Cast, cast};

pub struct World {
    pub dir: tempfile::TempDir,
    pub work: PathBuf,
    pub origin: PathBuf,
    pub git: Recording,
    pub forge: Arc<FakeForge>,
    /// What a press that shows no plan would have shown ([`press::BY_ITSELF`]).
    pub read: std::cell::RefCell<Vec<String>>,
}

impl World {
    /// `main` on origin and here, and a host that moves origin's branches.
    pub fn new(host: ProviderKind) -> Self {
        let (dir, work, git) = repo();
        let (origin, forge) = (dir.path().join("origin.git"), Arc::new(FakeForge::new(host)));
        forge.moves_refs(&origin);
        Self { dir, work, origin, git, forge, read: Default::default() }
    }
}

/// The names of the files `rev` has, none where there is no such commit.
pub fn files(dir: &Path, rev: &str) -> BTreeSet<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["ls-tree", "-r", "-z", "--name-only", rev])
        .output()
        .unwrap();
    let all = String::from_utf8_lossy(&out.stdout).into_owned();
    all.split('\0').filter(|f| !f.is_empty()).map(str::to_string).collect()
}
