use crate::config::{Config, RepoRef};
use crate::forge::{Forge, MergeStrategy};
use crate::git::{Checkout, Git};
use crate::tracker::IssueTracker;
use std::sync::{Arc, Mutex, RwLock};

pub struct Session {
    pub repo: RepoRef,
    /// What a link calls it.
    pub place: crate::link::Place,
    pub git: Option<Git>,
    review: Option<Git>,
    private_fetch_lock: Mutex<()>,
    checkouts: RwLock<Vec<Checkout>>,
    pub forge: Arc<dyn Forge>,
    pub tracker: Option<Arc<dyn IssueTracker>>,
    pub merge: MergeStrategy,
    pub merge_picks: Mutex<crate::config::MergePicks>,
    /// Merges without an answer, where there is no checkout to note them beside.
    pub merges_asked: Mutex<Vec<crate::flow::Asked>>,
    pub land: Mutex<Option<crate::config::Land>>,
    pub sync: Mutex<crate::config::SyncHow>,
    pub bases: Mutex<Vec<String>>,
    bases_memo: Mutex<crate::stack::bases::Memo>,
    local_branches: RwLock<Vec<String>>,
    in_flight_looked: std::sync::atomic::AtomicUsize,
    in_flight_left: std::sync::atomic::AtomicUsize,
    origin: Mutex<Option<branches::Answer>>,
    /// What each branch here sits on, as its row said last: by its pull request too, and by its commits.
    under: Mutex<std::collections::HashMap<String, Vec<String>>>,
    tags: tags::Kept,
    pub config: Config,
    owner: std::sync::Mutex<Option<crate::review::private::Owner>>,
    /// By pull request without builds: its head, and whether one before it had any. Asked once for each head.
    built_before: Mutex<std::collections::HashMap<u64, (String, bool)>>,
    dirs: Option<Dirs>,
}

impl Session {
    /// How a branch is brought up to date with what its pull request goes to.
    pub fn sync_how(&self) -> crate::config::SyncHow {
        *self.sync.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What a branch's name stands for (`Session::named`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named {
    Pr(u64),
    Branch,
    Trunk,
    Nothing,
}

struct Dirs {
    git_dir: std::path::PathBuf,
    common_dir: std::path::PathBuf,
}

/// The number of a pull request named `12` or `pull-request:12`.
pub fn pull_request_number(target: &str) -> Option<u64> {
    target.strip_prefix("pull-request:").unwrap_or(target).parse().ok()
}

mod branches;
mod connect;
mod docs;
mod load;
pub mod offers;
mod pending;
mod reads;
mod repo;
pub mod repositories;
pub mod tags;
#[cfg(test)]
mod tests;
mod trunk;

pub use connect::*;
pub use docs::*;
pub use load::*;
pub use pending::*;
pub use reads::*;
pub use trunk::*;
