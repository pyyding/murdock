//! Reading the lock files, settings and manifests that say which library is meant and who may be asked for it.
//!
//! A pull request can put anything there: a link to a file that never ends, a pipe that nobody writes to. So only a plain
//! file is read, and no more of it than its limit. What is there and was not read is said to be so, so that no lock
//! file or setting is taken for one that says nothing.

use std::fs::{File, OpenOptions};
use std::io::{Error, Read};
use std::path::Path;

/// A lock file of a hundred thousand libraries is about so long.
pub(super) const MOST_OF_A_LOCK: u64 = 32 << 20;
/// A longer one was written by no person.
pub(super) const MOST_OF_A_SETTING: u64 = 1 << 20;
pub(super) const MOST_OF_A_MANIFEST: u64 = 4 << 20;
/// The documentation file of a large .NET assembly is some megabytes long.
const MOST_OF_A_SOURCE: u64 = 32 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Text {
    Is(String),
    /// It is there, and is no plain file, too long, or not to be read.
    Unread,
    Nowhere,
}

impl Text {
    pub fn is(self) -> Option<String> {
        match self {
            Text::Is(text) => Some(text),
            Text::Unread | Text::Nowhere => None,
        }
    }
}

/// The text of `path`, of at most `most` bytes. In the checkout at `root` no link is followed. The person's own files
/// outside of it may be links, as those are who keep their settings in a repository.
pub fn read(root: &Path, path: &Path, most: u64) -> Text {
    let is_a_strangers = path.starts_with(root);
    let meta = if is_a_strangers { path.symlink_metadata() } else { path.metadata() };
    match meta {
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => {
            return Text::Nowhere;
        }
        // A folder of that name says nothing.
        Ok(meta) if meta.is_dir() => return Text::Nowhere,
        Ok(meta) if meta.is_file() && meta.len() <= most => {}
        _ => return Text::Unread,
    }
    // It may have become another since. Some editors write two bytes for a letter, which no reader here knows.
    let bytes = bytes(path, !is_a_strangers, most).filter(|bytes| !bytes.contains(&0));
    bytes.map_or(Text::Unread, |bytes| Text::Is(String::from_utf8_lossy(&bytes).into_owned()))
}

/// The text of a file of a library, or of the project's code. A library may be a link, as pnpm and workspaces lay them out.
pub(crate) fn source(path: &Path) -> Option<String> {
    text(path).ok()
}

/// As `source`, or why it is not read.
pub fn text(path: &Path) -> std::io::Result<String> {
    let bytes = whole(path, true, MOST_OF_A_SOURCE)?;
    String::from_utf8(bytes).map_err(|_| Error::other("it is not UTF-8"))
}

/// What the plain file at `path` holds, where that is no more than `most`. A pipe is not waited for.
pub(in crate::intel) fn bytes(path: &Path, follows_links: bool, most: u64) -> Option<Vec<u8>> {
    whole(path, follows_links, most).ok()
}

fn whole(path: &Path, follows_links: bool, most: u64) -> std::io::Result<Vec<u8>> {
    let file = opened(path, follows_links)?;
    let mut bytes = Vec::new();
    if file.metadata()?.len() <= most {
        file.take(most + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 <= most {
            return Ok(bytes);
        }
    }
    Err(Error::other(format!("it is over {} MB", most >> 20)))
}

/// The file at `path`, where it is a plain one, for who reads only its start.
pub(in crate::intel) fn open(path: &Path, follows_links: bool) -> Option<File> {
    opened(path, follows_links).ok()
}

fn opened(path: &Path, follows_links: bool) -> std::io::Result<File> {
    let mut how = OpenOptions::new();
    how.read(true);
    #[cfg(unix)]
    {
        let link = if follows_links { 0 } else { libc::O_NOFOLLOW };
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut how, libc::O_NONBLOCK | link);
    }
    let file = how.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(Error::other("it is no plain file"));
    }
    Ok(file)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn only_a_plain_file_is_read_and_no_more_than_its_limit() {
        let dir = tempfile::tempdir().unwrap();
        let (root, home) = (dir.path().join("repo"), dir.path().join("home"));
        for folder in [&root, &home] {
            std::fs::create_dir_all(folder.join("folder")).unwrap();
            std::fs::write(folder.join("plain"), "hello").unwrap();
            std::fs::write(folder.join("wide"), b"h\0i\0").unwrap();
            symlink(folder.join("plain"), folder.join("link")).unwrap();
            symlink("/dev/zero", folder.join("endless")).unwrap();
            let pipe = std::ffi::CString::new(folder.join("pipe").to_str().unwrap()).unwrap();
            // SAFETY: a path that ends in a zero, which this keeps until the call is over.
            assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        }
        let hello = || Text::Is("hello".into());
        for (name, in_the_checkout, outside) in [
            ("plain", hello(), hello()),
            ("link", Text::Unread, hello()),
            ("endless", Text::Unread, Text::Unread),
            ("pipe", Text::Unread, Text::Unread),
            ("wide", Text::Unread, Text::Unread),
            ("folder", Text::Nowhere, Text::Nowhere),
            ("nothing", Text::Nowhere, Text::Nowhere),
            ("plain/nothing", Text::Nowhere, Text::Nowhere),
        ] {
            assert_eq!(read(&root, &root.join(name), 5), in_the_checkout, "{name}");
            assert_eq!(read(&root, &home.join(name), 5), outside, "{name}");
        }
        assert_eq!(read(&root, &root.join("plain"), 4), Text::Unread);
    }
}
