use std::time::{Duration, SystemTime, UNIX_EPOCH};

use murdock_core::config::RepoRef;
use murdock_core::now;
use serde::{Deserialize, Serialize};

const KEEP: usize = 200;
const FILE: &str = "recent";

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    opened: Vec<Stamp>,
    removed: Vec<Stamp>,
}

#[derive(Serialize, Deserialize)]
struct Stamp {
    repo: RepoRef,
    at: u64,
}

fn times(stamps: Vec<Stamp>) -> Vec<(RepoRef, SystemTime)> {
    stamps.into_iter().map(|s| (s.repo, UNIX_EPOCH + Duration::from_secs(s.at))).collect()
}

fn stamp(list: &mut Vec<Stamp>, repo: &RepoRef) {
    list.retain(|s| !s.repo.same(repo));
    list.insert(0, Stamp { repo: repo.clone(), at: now() });
    list.truncate(KEEP);
}

pub fn opened() -> Vec<(RepoRef, SystemTime)> {
    times(crate::instance::load::<Saved>(FILE).unwrap_or_default().opened)
}

pub fn removed() -> Vec<(RepoRef, SystemTime)> {
    times(crate::instance::load::<Saved>(FILE).unwrap_or_default().removed)
}

pub fn touch(repo: &RepoRef) {
    let mut saved = crate::instance::load::<Saved>(FILE).unwrap_or_default();
    stamp(&mut saved.opened, repo);
    saved.removed.retain(|s| !s.repo.same(repo));
    crate::instance::save(FILE, &saved);
}

pub fn remove(repo: &RepoRef) {
    let mut saved = crate::instance::load::<Saved>(FILE).unwrap_or_default();
    stamp(&mut saved.removed, repo);
    crate::instance::save(FILE, &saved);
}
