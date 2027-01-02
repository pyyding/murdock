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

    /// Each file of the store that a picture or a link of `text` leads to, with the range of the address, in reading
    /// order. It is found by its name, so one written before the clone was moved is found too.
    pub fn shown(&self, text: &str) -> Vec<(std::ops::Range<usize>, PathBuf)> {
        kept_in(text).into_iter().filter_map(|k| Some((k.href.clone(), self.here(&k)?))).collect()
    }

    /// The file of `k` in this store.
    pub fn here(&self, k: &KeptHere) -> Option<PathBuf> {
        Some(self.dir.join(k.place)).filter(|p| self.holds_real(p))
    }

    /// The files of the store's top level `text` shows, the branches' own artifacts, with the range
    /// of each address; a private review's folder is not among them.
    pub fn shown_top(&self, text: &str) -> Vec<(std::ops::Range<usize>, PathBuf)> {
        self.shown(text).into_iter().filter(|(_, p)| self.holds_top(p)).collect()
    }

    /// Every address of `text` that leads into the store, by its path as written or followed.
    pub fn addressed(&self, text: &str) -> Vec<PathBuf> {
        let dir = self.dir.canonicalize().unwrap_or_else(|_| self.dir.clone());
        let mut all: Vec<PathBuf> = self.shown(text).into_iter().map(|(_, p)| p).collect();
        let written = crate::artifact_files::scan::scan(text)
            .into_iter()
            .filter(|s| !kept_in(text).iter().any(|k| k.href == s.href && self.here(k).is_some()))
            .filter_map(|s| s.target(text).strip_prefix("file://").map(PathBuf::from))
            .filter(|p| p.starts_with(&self.dir) || p.canonicalize().is_ok_and(|r| r.starts_with(&dir)));
        all.extend(written);
        all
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

/// A picture or a link of a text whose address leads into a store on this computer, this clone's or another's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptHere<'a> {
    pub href: std::ops::Range<usize>,
    /// Its name in the store, after the folder of whose it is.
    pub place: &'a str,
}

impl KeptHere<'_> {
    fn name(&self) -> &str {
        self.place.rsplit('/').next().unwrap_or(self.place)
    }
}

/// Every one of a Markdown `text`. A path in code or in plain words is none.
pub fn kept_in(text: &str) -> Vec<KeptHere<'_>> {
    match text.contains(&stores()) {
        true => kept(text, &crate::artifact_files::scan::without_code(text), false),
        false => Vec::new(),
    }
}

/// Every one of an HTML page, its scripts and styles too.
pub fn kept_in_page(html: &str) -> Vec<KeptHere<'_>> {
    kept(html, html, true)
}

/// How a store's path ends, whichever clone it is of.
fn stores() -> String {
    format!("{}/", crate::brand::repo_dir(Path::new("/")).join("attachments").display())
}

/// `seen` is `text` where an address can stand.
fn kept<'a>(text: &'a str, seen: &str, page: bool) -> Vec<KeptHere<'a>> {
    let store = stores();
    let found = seen.match_indices(&store).filter_map(|(at, _)| {
        let from = at + store.len();
        let line = seen[..at].rfind('\n').map_or(0, |n| n + 1);
        let place = place_in(text.get(from..)?)?;
        // The `/` that `store` starts with is one of the path's own.
        let starts = (line..=at).rev().filter(|i| {
            let rest = &seen.as_bytes()[*i..];
            rest.starts_with(b"/") || rest.starts_with(b"file://")
        });
        let (start, ends) = starts.filter_map(|i| Some((i, opens(&seen[line..i], page)?))).next()?;
        (!ends.before(&seen[start..from])).then(|| KeptHere { href: start..from + place.len(), place })
    });
    found.collect()
}

/// What of `rest` names a file of a store: the folder of whose it is, where it is in one, and its name.
fn place_in(rest: &str) -> Option<&str> {
    let named = |from: usize| {
        let ext = rest.get(from + 65..)?;
        let end = from + 65 + ext.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(ext.len());
        Store::is_ref(&rest[from..end]).then(|| &rest[..end])
    };
    named(0).or_else(|| named(rest.find('/')? + 1))
}

/// What ends an address.
enum Ends {
    At(char),
    /// At a `)` that closes nothing. One that a folder's name goes on after is that name's.
    Bare,
}

impl Ends {
    fn before(&self, address: &str) -> bool {
        let Self::Bare = self else {
            return matches!(self, Self::At(c) if address.contains(*c));
        };
        let (mut deep, mut all) = (0, address.chars().peekable());
        while let Some(c) = all.next() {
            deep += i32::from(c == '(') - i32::from(c == ')');
            if deep < 0 && all.peek().is_none_or(|c| !c.is_alphanumeric() && *c != '/') {
                return true;
            }
            deep = deep.max(0);
        }
        false
    }
}

/// How an address ends that starts after `before`, if one does.
fn opens(before: &str, page: bool) -> Option<Ends> {
    let last = before.chars().next_back()?;
    let attr = before.trim_end_matches(['"', '\'']).trim_end().ends_with('=');
    match last {
        '<' => Some(Ends::At('>')),
        '"' | '\'' | '`' if page || attr => Some(Ends::At(last)),
        '(' if page => Some(Ends::Bare),
        '=' => Some(Ends::At('>')),
        _ => {
            let before = before.trim_end();
            (before.ends_with("](") || before.ends_with("]:")).then_some(Ends::Bare)
        }
    }
}

/// A text shows a file of this computer that did not go up, by its path here. It was not sent.
#[derive(Debug)]
pub struct StaysHere(String);

impl StaysHere {
    pub fn of(k: &KeptHere) -> Self {
        let (hash, ext) = k.name().split_once('.').unwrap_or((k.name(), ""));
        Self(format!(
            "picture:{}.{ext} is kept on this computer and did not go up, so the text was not sent. \
             Add the picture again or take it out",
            hash.get(..8).unwrap_or(hash)
        ))
    }

    /// The same of one that is written by its path.
    pub fn typed(t: &super::typed::Typed) -> Self {
        Self(match t.file {
            Some(_) => format!(
                "{} is on this computer and did not go up. The text was not sent: take the picture out, or \
                 write it in a comment or a description",
                t.written
            ),
            None => format!(
                "there is no file {}. The text was not sent: correct the picture's path or take it out. \
                 One that is on the host is written with its whole address, https://…",
                t.written
            ),
        })
    }

    /// The same of a file that does not go up from where it is.
    pub fn place(t: &super::typed::Typed, why: &str) -> Self {
        Self(format!(
            "{} {why}. The text was not sent: copy the picture into the checkout, add it with \
             `{} artifact add FILE`, or paste it in the window",
            t.written,
            crate::brand::CLI
        ))
    }

    /// The same of one that stands in a quote.
    pub fn quoted(t: &super::typed::Typed) -> Self {
        Self(format!(
            "{} is in a quote, and no file goes up for quoted words. The text was not sent: take the picture out of the \
             quote",
            t.written
        ))
    }

    /// The same of a page, which takes no more in.
    pub fn in_page(t: &super::typed::Typed) -> Self {
        Self(format!(
            "{} is on this computer and not inside the page, which was not sent. Only a picture that is there and is at most \
             8 MB goes inside one: make it smaller or take it out",
            t.written
        ))
    }

    /// Refuses a text that would name one of `kept`.
    pub fn none(kept: &[KeptHere]) -> Result<()> {
        kept.first().map_or(Ok(()), |k| Err(Self::of(k).into()))
    }
}

impl std::fmt::Display for StaysHere {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StaysHere {}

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
