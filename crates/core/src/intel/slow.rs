//! Files that took too long to read, known by what they hold and by what read them: the same bytes would take as long on
//! every click. Such a file is plain at once, and a name in it goes by word, until it or its parser changes.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use sha2::{Digest as _, Sha256};

use super::deps::plain;
use super::pack::{PARSE_BUDGET, budget};

/// About a hundred bytes each.
const MOST: usize = 5_000;

static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(|| {
    Mutex::new(Known::at(crate::brand::cache_dir().map(|dir| dir.join("languages").join("slow"))))
});

/// Whether `text` ran past the budget of now when `by` read it: a parser or patterns, by a name that changes with them.
pub(crate) fn is_known(by: impl FnOnce() -> String, text: &str) -> bool {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).has(by, text, budget())
}

/// It ran past the budget by its own work, and not for want of a core.
pub(crate) fn remember(by: &str, text: &str) {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).add(by, text, budget());
}

struct Known {
    file: Option<PathBuf>,
    /// By the length of the text, so that others are not hashed: the hash, and the time that was too short.
    all: BTreeMap<usize, BTreeMap<String, Duration>>,
}

impl Known {
    fn at(file: Option<PathBuf>) -> Known {
        let text = file.as_ref().and_then(|file| plain::bytes(file, true, (MOST * 200) as u64));
        if let Some(file) = file.as_ref().filter(|_| text.is_none()) {
            // Too long or no plain file: it begins anew.
            let _ = std::fs::remove_file(file);
        }
        let text = text.map(|text| String::from_utf8_lossy(&text).into_owned()).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        let mut known = Known { file, all: BTreeMap::new() };
        for line in &lines[lines.len().saturating_sub(MOST / 2)..] {
            if let Some((len, hash)) =
                line.split_once(' ').and_then(|(len, hash)| Some((len.parse().ok()?, hash)))
            {
                known.all.entry(len).or_default().insert(hash.into(), PARSE_BUDGET);
            }
        }
        if lines.len() > MOST
            && let Some(file) = &known.file
        {
            let newest = lines[lines.len() - MOST / 2..].join("\n") + "\n";
            let _ = crate::remote::write_private(file, &newest);
        }
        known
    }

    fn has(&self, by: impl FnOnce() -> String, text: &str, budget: Duration) -> bool {
        self.all
            .get(&text.len())
            .and_then(|same| same.get(&key(&by(), text)))
            .is_some_and(|was| *was >= budget)
    }

    fn add(&mut self, by: &str, text: &str, budget: Duration) {
        let key = key(by, text);
        // Another budget is a test's.
        if budget == PARSE_BUDGET
            && let Some(file) = &self.file
        {
            let put = || -> std::io::Result<()> {
                std::fs::create_dir_all(file.parent().unwrap_or(file))?;
                let mut file = std::fs::OpenOptions::new().create(true).append(true).open(file)?;
                file.write_all(format!("{} {key}\n", text.len()).as_bytes())
            };
            if let Err(e) = put() {
                tracing::debug!(target: "murdock::intel", "a slow file is known until this program ends: {e}");
            }
        }
        self.all.entry(text.len()).or_default().insert(key, budget);
    }
}

/// A newer app may be quicker, and one that a maker builds to look into is far slower.
fn key(by: &str, text: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(format!("{} {} {by}\n", env!("CARGO_PKG_VERSION"), cfg!(debug_assertions)));
    hash.update(text);
    crate::text::hex(&hash.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_file_is_known_by_what_it_holds_and_by_what_read_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a/slow");
        let mut known = Known::at(Some(file.clone()));
        assert!(!known.has(|| "tally 1".into(), "a file", PARSE_BUDGET));
        known.add("tally 1", "a file", PARSE_BUDGET);
        known.add("tally 1", "short!", Duration::from_millis(5));
        for known in [&known, &Known::at(Some(file.clone()))] {
            assert!(known.has(|| "tally 1".into(), "a file", PARSE_BUDGET));
            assert!(!known.has(|| "tally 2".into(), "a file", PARSE_BUDGET), "its patterns changed");
            assert!(!known.has(|| "tally 1".into(), "b file", PARSE_BUDGET), "it changed");
            assert!(!known.has(|| "tally 1".into(), "a file", PARSE_BUDGET * 2), "it has more time now");
            assert!(!known.has(|| "tally 1".into(), "short!", PARSE_BUDGET), "it had less time");
        }
    }

    #[test]
    fn what_is_kept_stays_small() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("slow");
        let line = |n: usize| format!("{n} {}\n", key("tally", &n.to_string()));
        std::fs::write(&file, (0..=MOST).map(line).collect::<String>()).unwrap();
        let known = Known::at(Some(file.clone()));
        assert_eq!(known.all.len(), MOST / 2);
        assert!(known.all.contains_key(&MOST), "the newest stay");
        assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), MOST / 2);
        std::fs::write(&file, vec![b'x'; MOST * 200 + 1]).unwrap();
        assert!(Known::at(Some(file.clone())).all.is_empty() && !file.exists(), "it begins anew");
    }
}
