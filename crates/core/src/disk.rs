//! Files that another window or another command may read and write at the same moment.

use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::Path;

use anyhow::{Context as _, Result};

/// Writes the file whole or not at all: who reads it meanwhile gets the old one.
pub(crate) fn write_whole(path: &Path, bytes: &[u8]) -> Result<()> {
    replace(path, bytes, &mut OpenOptions::new())
}

/// As `write_whole`, for a file that only its owner may read.
pub(crate) fn write_private(path: &Path, text: &str) -> Result<()> {
    let mut open = OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    replace(path, text.as_bytes(), &mut open)
}

fn replace(path: &Path, bytes: &[u8], open: &mut OpenOptions) -> Result<()> {
    // A name of its own, for another may write the same file now, and a short one, for `path` may be as long as allowed.
    let new = path.with_file_name(format!("{}.part", uuid::Uuid::new_v4().simple()));
    let mut put = || {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        open.write(true).create_new(true).open(&new)?.write_all(bytes)?;
        std::fs::rename(&new, path)
    };
    put()
        .inspect_err(|_| drop(std::fs::remove_file(&new)))
        .with_context(|| format!("writing {}", path.display()))
}

/// What the JSON file holds, or nothing where there is none, or none this version can read.
pub(crate) fn read_kept<T: Default + serde::de::DeserializeOwned>(path: &Path) -> T {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// The file `lock`, once nobody else holds it.
pub(crate) fn lock_file(lock: &Path) -> Result<File> {
    let take = || {
        if let Some(dir) = lock.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let held = File::create(lock)?;
        held.lock().map(|()| held)
    };
    take().with_context(|| format!("locking {}", lock.display()))
}

/// While it is held, nobody else changes the file at `path`.
pub(crate) fn lock_beside(path: &Path) -> Result<File> {
    lock_file(&path.with_extension("lock"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_name_as_long_as_the_system_takes_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a".repeat(255));
        super::write_whole(&path, b"x").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"x");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_private_file_is_the_owners_alone_also_where_there_was_another() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("folder/grants.json");
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "old").unwrap();
        super::write_private(&path, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1,
            "nothing is left beside it"
        );
    }
}
