//! A repository with a pack of its own that says what a front door is, and the walk of what changed in it.

use std::path::Path;

use murdock_core::git::Git;
use murdock_core::intel::entrypoints::{Entrypoints, entrypoints};
use murdock_core::intel::framework::Frameworks;
use murdock_core::intel::{impact::impact, index::Index};

use super::sh;
use super::tool::write;

/// A pack that finds the doors of `language` by `query`.
pub fn doors_are(work: &Path, language: &str, query: &str) {
    let pack = work.join(".murdock/frameworks/doors");
    write(&pack, "framework.toml", "format = 1\nname = \"doors\"\nversion = \"1.0.0\"\n");
    write(&pack, &format!("{language}.scm"), query);
}

/// Commits all that is there.
pub fn commits_all(work: &Path) {
    sh(work, &["add", "-A"]);
    sh(work, &["commit", "-qm", "before"]);
}

/// What all that is not committed reaches.
pub fn reached(work: &Path, git: &Git, packs: &Frameworks) -> Entrypoints {
    sh(work, &["add", "-A"]);
    let index = Index::build(git).unwrap();
    let diff = git.diff_staged().unwrap();
    let found = impact(git, &diff, None, &index);
    entrypoints(&index, git, None, &diff, &found.touched, packs)
}
