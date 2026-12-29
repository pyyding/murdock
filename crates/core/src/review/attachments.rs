use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

pub const MAX_BYTES: u64 = 200 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Image,
    Video,
    Table,
    File,
}

fn clean_ext(ext: &str) -> Option<String> {
    let ext = ext.to_ascii_lowercase();
    (!ext.is_empty() && ext.len() <= 12 && ext.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(ext)
}

/// The extensions of a picture and of a recording: what a description shows.
pub const PICTURES: &[&str] = &["png", "jpg", "jpeg", "gif", "webp"];
pub const RECORDINGS: &[&str] = &["mp4", "webm", "mov", "m4v"];

impl FileKind {
    pub fn of(path: &str) -> Option<FileKind> {
        let ext = clean_ext(Path::new(path).extension()?.to_str()?)?;
        Some(match ext.as_str() {
            e if PICTURES.contains(&e) => FileKind::Image,
            e if RECORDINGS.contains(&e) => FileKind::Video,
            "csv" | "tsv" => FileKind::Table,
            _ => FileKind::File,
        })
    }

    /// What the file holds, by its first bytes: a picture (PNG, JPEG, GIF, WebP) or a recording
    /// (MP4, QuickTime, WebM); `None` for anything else or a file that cannot be read.
    pub fn sniffed(path: &Path) -> Option<FileKind> {
        let mut head = [0u8; 16];
        let mut file = std::fs::File::open(path).ok()?;
        let n = file.read(&mut head).ok()?;
        let h = &head[..n];
        Some(match h {
            [0x89, b'P', b'N', b'G', ..] | [0xff, 0xd8, 0xff, ..] | [b'G', b'I', b'F', b'8', ..] => {
                FileKind::Image
            }
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => FileKind::Image,
            [_, _, _, _, b'f', b't', b'y', b'p', ..] => FileKind::Video,
            [0x1a, 0x45, 0xdf, 0xa3, ..] => FileKind::Video,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            FileKind::Image => "picture",
            FileKind::Video => "recording",
            FileKind::Table => "table",
            FileKind::File => "file",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(git_dir: &Path) -> Self {
        Self { dir: crate::brand::repo_dir(git_dir).join("attachments") }
    }

    pub fn of(git_dir: &Path, owner: &super::private::Owner) -> Self {
        Self { dir: Self::new(git_dir).dir.join(owner.folder()) }
    }

    /// Each file of the store `text` shows by a `file://` address, with the range of the address,
    /// in reading order; code shows none.
    pub fn shown(&self, text: &str) -> Vec<(std::ops::Range<usize>, PathBuf)> {
        crate::artifact_files::scan::scan(text)
            .into_iter()
            .filter_map(|s| {
                let path = PathBuf::from(s.target(text).strip_prefix("file://")?);
                self.holds_real(&path).then_some((s.href, path))
            })
            .collect()
    }

    /// The files of the store's top level `text` shows, the branches' own artifacts, with the range
    /// of each address; a private review's folder is not among them.
    pub fn shown_top(&self, text: &str) -> Vec<(std::ops::Range<usize>, PathBuf)> {
        self.shown(text).into_iter().filter(|(_, p)| self.holds_top(p)).collect()
    }

    /// Every address of `text` that leads into the store, by its path as written or followed.
    pub fn addressed(&self, text: &str) -> Vec<PathBuf> {
        let dir = self.dir.canonicalize().unwrap_or_else(|_| self.dir.clone());
        crate::artifact_files::scan::scan(text)
            .into_iter()
            .filter_map(|s| s.target(text).strip_prefix("file://").map(PathBuf::from))
            .filter(|p| p.starts_with(&self.dir) || p.canonicalize().is_ok_and(|r| r.starts_with(&dir)))
            .collect()
    }

    /// `holds_real`, at the top level: a branch's artifact, never a private review's picture.
    pub fn holds_top(&self, path: &Path) -> bool {
        let dir = self.dir.canonicalize();
        self.holds_real(path)
            && path.parent() == Some(self.dir.as_path())
            && path.canonicalize().ok().as_deref().and_then(Path::parent) == dir.ok().as_deref()
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn is_ref(name: &str) -> bool {
        let Some((hash, _)) = name.split_once('.') else { return false };
        hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) && FileKind::of(name).is_some()
    }

    pub fn path(&self, name: &str) -> Option<PathBuf> {
        self.locate(name).filter(|p| p.is_file())
    }

    pub fn holds(&self, path: &Path) -> bool {
        let place = path.parent().is_some_and(|d| d == self.dir || d.parent() == Some(&self.dir));
        let named = path.file_name().and_then(|n| n.to_str()).is_some_and(Self::is_ref);
        place && named && !path.components().any(|c| c == std::path::Component::ParentDir) && path.is_file()
    }

    /// `holds`, and still so once `..` and links are followed: no address leads out of the store.
    pub fn holds_real(&self, path: &Path) -> bool {
        if !self.holds(path) {
            return false;
        }
        match (path.canonicalize(), self.dir.canonicalize()) {
            (Ok(real), Ok(dir)) => real.parent().is_some_and(|p| p == dir || p.parent() == Some(&dir)),
            _ => false,
        }
    }

    pub fn locate(&self, name: &str) -> Option<PathBuf> {
        Self::is_ref(name).then(|| self.dir.join(name))
    }

    pub fn ingest(&self, src: &Path) -> Result<String> {
        let shown = src.display();
        let ext =
            src.extension().and_then(|e| e.to_str()).and_then(clean_ext).unwrap_or_else(|| "bin".into());
        let meta = std::fs::metadata(src).with_context(|| format!("reading {shown}"))?;
        if !meta.is_file() {
            bail!("{shown} is not a file");
        }
        if meta.len() == 0 {
            bail!("{shown} is empty");
        }
        if meta.len() > MAX_BYTES {
            bail!("{shown} is {} MB; the limit is {} MB", meta.len() >> 20, MAX_BYTES >> 20);
        }
        let mut hasher = Sha256::new();
        let mut file = std::fs::File::open(src).with_context(|| format!("reading {shown}"))?;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = file.read(&mut buf).with_context(|| format!("reading {shown}"))?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        let hash = crate::text::hex(&hasher.finalize());
        let name = format!("{hash}.{ext}");
        let dest = self.dir.join(&name);
        if dest.is_file() {
            return Ok(name);
        }
        std::fs::create_dir_all(&self.dir).with_context(|| format!("creating {}", self.dir.display()))?;
        let partial = self.dir.join(format!(".{name}.{}", std::process::id()));
        std::fs::copy(src, &partial).with_context(|| format!("copying {shown}"))?;
        std::fs::rename(&partial, &dest).with_context(|| format!("filing {}", dest.display()))?;
        Ok(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_filed_by_its_content_and_once() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(&tmp.path().join(".git"));
        let shot = tmp.path().join("Shot.PNG");
        std::fs::write(&shot, b"not really a png").unwrap();
        let first = store.ingest(&shot).unwrap();
        assert!(Store::is_ref(&first), "{}", first);
        assert!(first.ends_with(".png"), "the extension is kept, lowercased");
        let again = tmp.path().join("copy.png");
        std::fs::copy(&shot, &again).unwrap();
        let second = store.ingest(&again).unwrap();
        assert_eq!(second, first, "same bytes, same name");
        std::fs::remove_file(&shot).unwrap();
        let kept = store.path(&first).expect("stored");
        assert_eq!(std::fs::read(kept).unwrap(), b"not really a png");
    }

    #[test]
    fn any_file_is_kept_and_an_empty_or_missing_one_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path());
        let text = tmp.path().join("notes.txt");
        std::fs::write(&text, "x").unwrap();
        assert!(store.ingest(&text).unwrap().ends_with(".txt"));
        let bare = tmp.path().join("Makefile");
        std::fs::write(&bare, "y").unwrap();
        assert!(store.ingest(&bare).unwrap().ends_with(".bin"), "no extension is kept as bin");
        assert_eq!(FileKind::of("rows.CSV"), Some(FileKind::Table));
        assert_eq!(FileKind::of("report.html"), Some(FileKind::File));
        let empty = tmp.path().join("empty.png");
        std::fs::write(&empty, "").unwrap();
        assert!(store.ingest(&empty).unwrap_err().to_string().contains("empty"));
        assert!(store.ingest(&tmp.path().join("gone.png")).is_err());
    }

    #[test]
    fn a_reference_cannot_name_a_path_outside_the_store() {
        let store = Store::new(Path::new("/repo/.git"));
        assert_eq!(store.path("../../etc/passwd.png"), None);
        assert!(Store::is_ref(&format!("{}.txt", "a".repeat(64))));
        assert!(!Store::is_ref(&format!("{}.t/x", "a".repeat(64))));
        assert!(!Store::is_ref(&format!("{}/x.png", "a".repeat(63))));
        assert!(Store::is_ref(&format!("{}.webm", "0".repeat(64))));
        assert_eq!(FileKind::of("clip.MOV"), Some(FileKind::Video));
        assert_eq!(FileKind::of("shot.webp"), Some(FileKind::Image));
    }
}
