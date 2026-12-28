use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use sha2::{Digest as _, Sha256};

use super::FileDiff;

pub fn fingerprint(file: &FileDiff) -> String {
    let mut h = Sha256::new();
    for hunk in &file.hunks {
        for line in &hunk.lines {
            h.update([line.kind as u8]);
            h.update(line.text.as_bytes());
            h.update(b"\n");
        }
    }
    h.update(file.path.as_bytes());
    crate::text::hex(&h.finalize())[..16].to_string()
}

pub type Marks = BTreeMap<String, String>;

fn file(git_dir: &Path, change: &str) -> PathBuf {
    let safe: String = change
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .collect();
    git_dir.join(crate::brand::ID).join("viewed").join(format!("{safe}.json"))
}

pub fn load(git_dir: &Path, change: &str) -> Result<Marks> {
    let at = file(git_dir, change);
    match std::fs::read_to_string(&at) {
        Ok(text) => serde_json::from_str(&text).with_context(|| at.display().to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Marks::new()),
        Err(e) => Err(e).with_context(|| at.display().to_string()),
    }
}

pub fn save(git_dir: &Path, change: &str, marks: &Marks) -> Result<()> {
    let at = file(git_dir, change);
    if marks.is_empty() {
        return match std::fs::remove_file(&at) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    }
    crate::disk::write_whole(&at, serde_json::to_string_pretty(marks)?.as_bytes())
}

pub fn mark(git_dir: &Path, change: &str, path: &str, at: Option<String>) -> Result<()> {
    let _lock = crate::disk::lock_beside(&file(git_dir, change));
    let mut marks = load(git_dir, change)?;
    match at {
        Some(fp) => marks.insert(path.into(), fp),
        None => marks.remove(path),
    };
    save(git_dir, change, &marks)
}

pub fn of_pr(id: u64) -> String {
    format!("pr-{id}")
}

pub fn of_branch(name: &str) -> String {
    format!("branch-{name}")
}

pub fn still_viewed<'a>(marks: &Marks, files: impl IntoIterator<Item = &'a FileDiff>) -> Vec<String> {
    files
        .into_iter()
        .filter(|f| marks.get(&f.path).is_some_and(|fp| *fp == fingerprint(f)))
        .map(|f| f.path.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::{FileStatus, Hunk, Line, LineKind};

    fn f(path: &str, text: &str) -> FileDiff {
        FileDiff {
            path: path.into(),
            old_path: None,
            status: FileStatus::Modified,
            binary: false,
            held: None,
            hunks: vec![Hunk {
                id: "h1".into(),
                old_start: 1,
                old_count: 1,
                new_start: 1,
                new_count: 1,
                context: String::new(),
                lines: vec![Line {
                    kind: LineKind::Added,
                    text: text.into(),
                    old_no: None,
                    new_no: Some(1),
                    no_newline: false,
                    emphasis: Vec::new(),
                }],
            }],
        }
    }

    #[test]
    fn a_file_stays_viewed_until_its_diff_moves_and_marks_round_trip() {
        let made = tempfile::tempdir().unwrap();
        let dir = made.path();
        let (a, b) = (f("a.rs", "one"), f("b.rs", "two"));
        let mut marks = Marks::new();
        marks.insert("a.rs".into(), fingerprint(&a));
        marks.insert("b.rs".into(), fingerprint(&b));
        save(dir, "pr/42", &marks).unwrap();
        let back = load(dir, "pr/42").unwrap();
        assert_eq!(back, marks);
        let b2 = f("b.rs", "two, changed");
        assert_eq!(still_viewed(&back, [&a, &b2]), ["a.rs"]);
        save(dir, "pr/42", &Marks::new()).unwrap();
        assert!(load(dir, "pr/42").unwrap().is_empty());
    }

    /// The disk was full as a file was marked: the old marks were emptied first, and none of that change came back.
    #[test]
    fn marks_are_written_beside_the_old_ones_and_never_over_them() {
        let dir = tempfile::tempdir().unwrap();
        mark(dir.path(), "pr-7", "a.rs", Some("one".into())).unwrap();
        let (at, old) = (file(dir.path(), "pr-7"), dir.path().join("old"));
        std::fs::hard_link(&at, &old).unwrap();
        let was = std::fs::read(&old).unwrap();
        mark(dir.path(), "pr-7", "b.rs", Some("two".into())).unwrap();
        assert_eq!(std::fs::read(&old).unwrap(), was, "the old file was written over");
        assert_eq!(load(dir.path(), "pr-7").unwrap().len(), 2);
    }
}
