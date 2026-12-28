use std::fmt;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Serialize;

use super::Scope;
use crate::disk::lock_beside;

use super::private::{Owner, Private};

pub trait Document: Serialize + Sized {
    const DIR: &'static str;
    fn parse(text: &str) -> Result<Self>;
    fn is_empty(&self) -> bool {
        false
    }
}

pub struct Library<D> {
    dir: PathBuf,
    doc: PhantomData<D>,
}

impl<D> Clone for Library<D> {
    fn clone(&self) -> Self {
        Self { dir: self.dir.clone(), doc: PhantomData }
    }
}

impl<D> fmt::Debug for Library<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Library").field("dir", &self.dir).finish()
    }
}

impl<D: Private> Library<D> {
    pub fn of(git_dir: &Path, owner: &Owner) -> Self {
        Self { dir: crate::brand::repo_dir(git_dir).join(D::DIR).join(owner.folder()), doc: PhantomData }
    }
}

impl<D: Document> Library<D> {
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Finder shows a colon in a file name as a slash, and Windows refuses one.
    pub fn file_name(scope: &Scope) -> String {
        format!("{}.json", scope.to_string().replace(':', "-"))
    }

    pub fn path(&self, scope: &Scope) -> PathBuf {
        self.dir.join(Self::file_name(scope))
    }

    pub fn save(&self, scope: &Scope, doc: &D) -> Result<PathBuf> {
        self.save_at(self.path(scope), doc)
    }

    pub fn load(&self, scope: &Scope) -> Result<Option<D>> {
        crate::trace::note_read("library document");
        self.load_at(&self.path(scope))
    }

    fn save_at(&self, path: PathBuf, doc: &D) -> Result<PathBuf> {
        let mut text = serde_json::to_string_pretty(doc)?;
        text.push('\n');
        crate::disk::write_whole(&path, text.as_bytes())?;
        Ok(path)
    }

    fn load_at(&self, path: &Path) -> Result<Option<D>> {
        match std::fs::read_to_string(path) {
            Ok(text) => D::parse(&text).map(Some).with_context(|| format!("reading {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub fn change<T>(&self, scope: &Scope, edit: impl FnOnce(&mut D) -> Result<T>) -> Result<(T, D)>
    where
        D: Default,
    {
        self.change_at(self.path(scope), edit)
    }

    pub(super) fn change_at<T>(&self, path: PathBuf, edit: impl FnOnce(&mut D) -> Result<T>) -> Result<(T, D)>
    where
        D: Default,
    {
        let _lock = lock_beside(&path)?;
        let before = self.load_at(&path)?;
        let held = before.is_some();
        let mut doc = before.unwrap_or_default();
        let out = edit(&mut doc)?;
        match doc.is_empty() {
            true if held => std::fs::remove_file(&path)?,
            true => {}
            false => {
                self.save_at(path, &doc)?;
            }
        }
        Ok((out, doc))
    }
}
