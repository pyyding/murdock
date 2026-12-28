//! The project as one version of it has it. The tool reads the disk, so whatever a commit says otherwise is handed
//! over as text, and what only the disk has is handed over empty.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use anyhow::Result;

use super::session::Change;
use super::tool::Server;
use crate::git::Git;
use crate::intel::deps::plain;
use crate::intel::lang::Lang;

/// More than this apart, and the version is not handed over: it takes 1 ms a file.
const MOST_FILES: usize = 500;
const MOST_BYTES: u64 = 32 * 1024 * 1024;

/// What a version says otherwise than the disk, by path.
#[derive(Debug, Default)]
pub(super) struct Version {
    texts: BTreeMap<String, Arc<str>>,
}

impl Version {
    /// `None` is what the disk has.
    pub fn of(git: &Git, rev: Option<&str>, server: &Server) -> Result<Version> {
        let Some(rev) = rev else { return Ok(Version::default()) };
        let wanted = |path: &str| called(server, git.root(), path).is_some();
        let apart = git.apart(rev, MOST_FILES, MOST_BYTES, &wanted)?;
        let texts = apart.into_iter().map(|(path, text)| (path, text.unwrap_or_default().into()));
        Ok(Version { texts: texts.collect() })
    }

    pub fn is_apart(&self, path: &str) -> bool {
        self.texts.contains_key(path)
    }

    pub fn text(&self, root: &Path, path: &str) -> Option<Arc<str>> {
        match self.texts.get(path) {
            Some(text) => Some(text.clone()),
            None => plain::source(&root.join(path)).map(Into::into),
        }
    }

    /// All that is handed over for a question about `path`, whose text is `text`.
    pub fn over(
        &self,
        server: &Server,
        root: &Path,
        path: &str,
        text: &Arc<str>,
    ) -> Vec<(PathBuf, String, Arc<str>)> {
        let asked = std::iter::once((path, text));
        let rest = self.texts.iter().map(|(p, t)| (p.as_str(), t)).filter(|(p, _)| *p != path);
        asked
            .chain(rest)
            .filter_map(|(p, t)| {
                // The mark some files start with is none of the text to the tool, where it reads them itself.
                let text = t.strip_prefix(super::answer::MARK).map_or_else(|| t.clone(), Into::into);
                Some((root.join(p), called(server, root, p)?, text))
            })
            .collect()
    }
}

/// What the protocol calls the language of a file the tool reads, or that decides what it answers.
pub(super) fn called(server: &Server, root: &Path, path: &str) -> Option<String> {
    let ending = path.rsplit_once('.').map(|(_, ending)| ending);
    if let Some(other) = ending.and_then(|e| server.also.get(e)) {
        return Some(other.clone());
    }
    server.languages.get(Lang::of_path_in(root, path)?.name()).cloned()
}

pub(super) type Stamp = Option<(SystemTime, u64)>;

pub(super) fn stamp(path: &Path) -> Stamp {
    let meta = std::fs::metadata(path).ok()?;
    // A copy may keep the time of what it is a copy of. No program sets this one.
    let at = {
        use std::os::unix::fs::MetadataExt as _;
        let since = Duration::new(meta.ctime().try_into().ok()?, meta.ctime_nsec().try_into().ok()?);
        SystemTime::UNIX_EPOCH + since
    };
    Some((at, meta.len()))
}

/// What the disk had when the tool was last told of it: it does not look by itself.
#[derive(Debug, Default)]
pub(super) struct Seen {
    files: BTreeMap<String, Stamp>,
    libraries: Vec<Stamp>,
}

impl Seen {
    pub fn now(git: &Git, server: &Server) -> Result<Seen> {
        let root = git.root();
        // A language's own pins are read once for each folder, so an ending is asked for once.
        let mut read: BTreeMap<String, bool> = BTreeMap::new();
        let mut files = BTreeMap::new();
        for path in git.list_files(None)? {
            let name = path.rsplit('/').next().unwrap_or(&path);
            let ending = name.rsplit_once('.').map_or(name, |(_, ending)| ending);
            let reads = match read.get(ending) {
                Some(reads) => *reads,
                None => {
                    let reads = called(server, root, &path).is_some();
                    read.insert(ending.to_string(), reads);
                    reads
                }
            };
            if reads || server.told.iter().any(|told| told == name) {
                let stamp = stamp(&root.join(&path));
                files.insert(path, stamp);
            }
        }
        let libraries = server.libraries.iter().map(|l| stamp(&root.join(l))).collect();
        Ok(Seen { files, libraries })
    }

    /// What it had, of a file it has.
    pub fn replace(&mut self, path: &str, now: Stamp) -> Option<Stamp> {
        self.files.get_mut(path).map(|had| std::mem::replace(had, now))
    }

    pub fn same_libraries(&self, before: &Seen) -> bool {
        self.libraries == before.libraries
    }

    /// What is otherwise than `before`.
    pub fn changed(&self, before: &Seen, root: &Path) -> Vec<(PathBuf, Change)> {
        let mut out = Vec::new();
        for (path, now) in &self.files {
            let was = before.files.get(path).copied().flatten();
            let how = match (was, now) {
                (None, None) => continue,
                (None, Some(_)) => Change::New,
                (Some(_), None) => Change::Gone,
                (Some(was), Some(now)) if was == *now => continue,
                _ => Change::Other,
            };
            out.push((root.join(path), how));
        }
        let gone = before.files.iter().filter(|(path, was)| was.is_some() && !self.files.contains_key(*path));
        out.extend(gone.map(|(path, _)| (root.join(path), Change::Gone)));
        out
    }
}
