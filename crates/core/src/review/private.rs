use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

use super::attachments::Store;
use super::library::{Document, Library};
use super::{drafts::Drafts, pending::PendingComments, seen::Seen, words::Words};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    folder: String,
    token: Option<String>,
    person: bool,
}

impl Owner {
    pub fn of(host: &str, id: Option<&str>, token: &str) -> Self {
        let hash = crate::text::hex(&Sha256::digest(token.as_bytes())[..8]);
        let token = plain(&format!("{host}-token-{hash}"));
        let folder = id.map_or_else(|| token.clone(), |id| plain(&format!("{host}-{id}")));
        Self { folder, token: Some(token), person: false }
    }

    pub fn with_email(host: &str, id: Option<&str>, email: &str) -> Self {
        Self { person: true, ..Self::of(host, id, &email.trim().to_lowercase()) }
    }

    pub fn unnamed(&self) -> bool {
        !self.person && self.token.as_ref() == Some(&self.folder)
    }

    pub fn local() -> Self {
        Self { folder: "local".into(), token: None, person: false }
    }

    pub fn made_up(name: &str) -> Self {
        Self { folder: plain(&format!("fake-{name}")), token: None, person: false }
    }

    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// Whose token it is, by the token alone: the same before and after the host has said a name.
    pub fn token_folder(&self) -> &str {
        self.token.as_deref().unwrap_or(&self.folder)
    }

    pub fn settled(mut self, git_dir: &Path) -> Result<Self> {
        if let Some(token) = self.token.clone() {
            let names = crate::brand::repo_dir(git_dir).join("accounts");
            let named = names.join(&token);
            if token == self.folder {
                match std::fs::read_to_string(&named) {
                    Ok(folder) => self.folder = plain(&folder),
                    Err(_) => return Ok(self),
                }
            } else if std::fs::read_to_string(&named).ok().as_deref() != Some(&self.folder) {
                std::fs::create_dir_all(&names)?;
                std::fs::write(&named, &self.folder)?;
            }
            // Written before the host had said whose token it is.
            if token != self.folder {
                self.carry::<Drafts>(git_dir, &token)?;
                self.carry::<PendingComments>(git_dir, &token)?;
                self.carry::<Seen>(git_dir, &token)?;
                self.carry::<Words>(git_dir, &token)?;
            }
        }
        Ok(self)
    }

    fn carry<D: Private>(&self, git_dir: &Path, from: &str) -> Result<()> {
        let kind = crate::brand::repo_dir(git_dir).join(D::DIR);
        let old = kind.join(from);
        let files: Vec<PathBuf> = match std::fs::read_dir(&old) {
            Ok(all) => all.flatten().map(|e| e.path()).collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e).with_context(|| format!("listing {}", old.display())),
        };
        let mine = Library::<D>::of(git_dir, self);
        for path in files.into_iter().filter(|p| p.extension().is_some_and(|e| e == "json")) {
            let _lock = crate::disk::lock_beside(&path)?;
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let mut doc = match D::parse(&text) {
                Ok(doc) => doc,
                Err(e) => {
                    tracing::warn!(target: "murdock::library", "left {}: {e:#}", path.display());
                    continue;
                }
            };
            doc.texts().into_iter().try_for_each(|t| self.take_pictures(git_dir, t))?;
            let name = path.file_name().unwrap_or_default();
            mine.change_at(mine.dir().join(name), |now| {
                now.join(doc);
                Ok(())
            })?;
            std::fs::remove_file(&path)?;
        }
        Ok(())
    }

    fn take_pictures(&self, git_dir: &Path, text: &mut String) -> Result<()> {
        let mine = Store::of(git_dir, self);
        for (range, there) in Store::new(git_dir).shown(text).into_iter().rev() {
            let kept = mine.ingest(&there)?;
            crate::artifact_files::scan::put_href(
                text,
                range,
                &format!("file://{}", mine.dir().join(kept).display()),
            );
        }
        Ok(())
    }
}

pub trait Private: Document + Default {
    fn join(&mut self, older: Self);
    fn texts(&mut self) -> Vec<&mut String>;
}

/// Letters, digits, dots and dashes: an id of Bitbucket's is in braces, a host can have a port.
fn plain(name: &str) -> String {
    let name = name.trim_start_matches("https://").trim_start_matches("http://");
    let keep = |c: char| if c.is_ascii_alphanumeric() || ".-_".contains(c) { c } else { '-' };
    name.chars().filter(|c| !"{}".contains(*c)).map(keep).collect()
}
