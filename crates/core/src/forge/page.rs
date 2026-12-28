//! One page read asks its host in several calls side by side, and two of them may need the same answer. Within the
//! read it is asked for once. Nothing is shared outside a read, nor past anything the cache heard meanwhile: a write,
//! a refresh, or a newer date of the pull request.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::Value;

use super::AsOf;
use crate::trace::Attached;

thread_local! {
    static HERE: RefCell<Option<Page>> = const { RefCell::new(None) };
}

pub(super) type Said = Result<Value, Arc<anyhow::Error>>;

/// What the cache had heard: how often its answers were made old, and the date of the pull request.
type Heard = (u64, Option<String>);

#[derive(Default)]
struct Shared {
    /// When its first call was asked, in seconds and in order.
    asked: OnceLock<(u64, AsOf)>,
    said: Mutex<HashMap<String, Arc<OnceLock<Said>>>>,
}

/// A page read, as one of its threads has it.
#[derive(Clone, Default)]
pub struct Page {
    all: Arc<Mutex<HashMap<Heard, Arc<Shared>>>>,
    /// None until the cache says what it has heard: what it asks for itself is not shared.
    now: Option<Arc<Shared>>,
    /// The commit it was at when the cache last heard, which may have moved since.
    commit: Option<String>,
}

pub fn here() -> Option<Page> {
    HERE.with_borrow(Clone::clone)
}

pub fn attach(page: Option<Page>) -> Attached<Page> {
    Attached::to(&HERE, page)
}

impl Page {
    pub(super) fn having_heard(&self, epoch: u64, date: Option<String>, commit: Option<String>) -> Self {
        let mut all = self.all.lock().unwrap_or_else(|e| e.into_inner());
        let now = all.entry((epoch, date)).or_default().clone();
        Self { all: self.all.clone(), now: Some(now), commit }
    }

    pub(super) fn commit(self) -> Option<String> {
        self.commit
    }

    /// No later than anything shared here was asked.
    pub(super) fn asked(&self, now: impl FnOnce() -> (u64, AsOf)) -> (u64, AsOf) {
        match &self.now {
            Some(shared) => *shared.asked.get_or_init(now),
            None => now(),
        }
    }
}

/// What the host says at `path`, which `ask` asks unless this page read has: then it is waited for.
pub(super) fn once(path: &str, ask: impl FnOnce() -> anyhow::Result<Value>) -> Said {
    let ask = || ask().map_err(Arc::new);
    let Some(shared) = here().and_then(|page| page.now) else { return ask() };
    let said = {
        let mut all = shared.said.lock().unwrap_or_else(|e| e.into_inner());
        all.entry(path.to_string()).or_default().clone()
    };
    said.get_or_init(ask).clone()
}
