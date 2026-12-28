//! How a language's own tool did the last time in a repository: it answered, or why it could not. "Exact" is said of a
//! language only once a tool named a declaration there, whatever is on the computer.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::tool::Server;
use super::yes::repository_of;
use crate::intel::ready::{read_json, write_json};

/// The last one that was asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stood {
    pub tool: String,
    pub version: String,
    /// In words, where it gave no answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// Why each tool failed whose place another took, by its name. It has not answered since.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub failed: BTreeMap<String, String>,
}

/// What a tool did with a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Did {
    /// It named a declaration.
    Answered,
    /// It knows of none, and says nothing is wrong.
    Nothing,
    /// In words: why it gave no answer.
    Failed(String),
}

impl Stood {
    /// Whether that was this tool, as it is now.
    pub fn is_of(&self, server: &Server) -> bool {
        self.tool == server.name && self.version == server.version
    }

    /// Why those of `readers` that failed did.
    pub fn failures(&self, readers: &[Server]) -> Vec<String> {
        readers.iter().filter_map(|server| self.failed.get(&server.name).cloned()).collect()
    }
}

fn all() -> Option<PathBuf> {
    Some(crate::brand::cache_dir()?.join("exact").join("stood"))
}

/// The folder of the clone that `root` is a checkout of.
fn folder(root: &Path) -> Option<PathBuf> {
    of_clone(&repository_of(root)?.clone)
}

fn of_clone(clone: &Path) -> Option<PathBuf> {
    let clone = crate::text::sha256(clone.as_os_str().as_encoded_bytes());
    Some(all()?.join(&clone[..16]))
}

/// How the last tool that was asked about a file of `language` did in the clone that `root` is of.
pub fn stood(root: &Path, language: &str) -> Option<Stood> {
    read_json(&folder(root)?.join(format!("{language}.json")))
}

/// How well names in files of a language can be looked up by its own tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stands {
    /// One of them named a declaration.
    Exact,
    /// One is there. It has yet to answer.
    Ready,
    /// None is there, or the last one that is gave no answer.
    Not,
}

/// The same for `readers`, those that are there in the order they are asked, by how the last one did.
pub fn stands(readers: &[Server], last: Option<&Stood>) -> Stands {
    let Some(end) = readers.last() else { return Stands::Not };
    match last {
        Some(stood) if stood.why.is_none() && readers.iter().any(|r| stood.is_of(r)) => Stands::Exact,
        // Whoever comes after it may do better.
        Some(stood) if stood.why.is_some() && stood.is_of(end) => Stands::Not,
        _ => Stands::Ready,
    }
}

pub(super) fn note(root: &Path, language: &str, server: &Server, did: Did) {
    let was = stood(root, language);
    let Some(file) = folder(root).map(|folder| folder.join(format!("{language}.json"))) else { return };
    let mut failed = was.as_ref().map(|was| was.failed.clone()).unwrap_or_default();
    let why = match did {
        Did::Failed(why) => Some(why),
        Did::Answered => None,
        // What it failed for is mended. That it is exact is not known by this.
        Did::Nothing if failed.contains_key(&server.name) => {
            let _ = std::fs::remove_file(file);
            return;
        }
        Did::Nothing => return,
    };
    match &why {
        Some(why) => failed.insert(server.name.clone(), why.clone()),
        None => failed.remove(&server.name),
    };
    let now = Stood { tool: server.name.clone(), version: server.version.clone(), why, failed };
    if was.as_ref() == Some(&now) {
        return;
    }
    write_json(&file, &now);
}

/// It is told anew: after a yes, and after one that was taken back.
pub(super) fn forget(clone: &Path) {
    if let Some(folder) = of_clone(clone) {
        let _ = std::fs::remove_dir_all(folder);
    }
}
