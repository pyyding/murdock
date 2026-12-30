use murdock_core::brand::NAME;
use std::io::Write;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub(super) const READ_BACK: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Note {
    pub(super) at: String,
    pub(super) text: String,
    pub(super) failed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) context: Option<String>,
    /// The pull request that a merge which stopped was started on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) merge: Option<(murdock_core::config::RepoRef, u64)>,
}

impl Note {
    pub(super) fn now(text: &str, failed: bool) -> Self {
        Self {
            at: crate::when::now().to_rfc3339(),
            text: text.to_string(),
            failed,
            context: None,
            merge: None,
        }
    }

    pub(super) fn prompt(&self) -> Option<String> {
        self.failed.then(|| format!(
            "Help me diagnose this {NAME} failure and suggest a fix.\n\nTime: {}\nPlatform: {}\n\nAttempt / context:\n{}\n\nError:\n{}",
            self.at, std::env::consts::OS,
            self.context.as_deref().unwrap_or("No additional context was recorded; the status below is all that is available."),
            self.text
        ))
    }

    pub(super) fn when(&self) -> String {
        let Ok(at) = chrono::DateTime::parse_from_rfc3339(&self.at) else { return self.at.clone() };
        let at = at.with_timezone(&chrono::Local);
        if at.date_naive() == crate::when::now().date_naive() {
            at.format("%H:%M:%S").to_string()
        } else {
            at.format("%m-%d %H:%M:%S").to_string()
        }
    }
}

pub(super) fn path(git_dir: &Path) -> PathBuf {
    murdock_core::brand::repo_dir(git_dir).join("activity.jsonl")
}

pub(super) fn in_progress(note: &Note) -> bool {
    !note.failed && note.text.trim_end().ends_with('…')
}

/// How long a run took, as its line in History ends.
pub(super) fn took(of: std::time::Duration) -> String {
    format!(" ({:.1} s)", of.as_secs_f32())
}

pub(super) fn untimed(text: &str) -> &str {
    let timed = |s: &str| s.strip_suffix(" s)").is_some_and(|n| n.parse::<f32>().is_ok());
    text.rsplit_once(" (").filter(|(_, end)| timed(end)).map_or(text, |(text, _)| text)
}

pub(super) fn append(git_dir: &Path, note: &Note) {
    let path = path(git_dir);
    let written = std::fs::create_dir_all(path.parent().expect("has a parent")).and_then(|_| {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path)?;
        writeln!(f, "{}", serde_json::to_string(note).unwrap_or_default())
    });
    if let Err(e) = written {
        tracing::debug!(target: "murdock::ui", "cannot write {}: {e}", path.display());
    }
}

pub(super) fn read_last(git_dir: &Path, n: usize) -> Vec<Note> {
    let Ok(text) = murdock_core::trace::read_to_string(path(git_dir)) else { return Vec::new() };
    let mut notes: Vec<Note> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    let skip = notes.len().saturating_sub(n);
    notes.drain(..skip);
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_context_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut note = Note::now("merge refused", true);
        note.context =
            Some("Attempted: merge #42\nRepository: team/project\nFull error: permission denied".into());
        append(dir.path(), &note);
        let loaded = read_last(dir.path(), 1);
        assert_eq!(loaded, [note]);
        let prompt = loaded[0].prompt().unwrap();
        assert!(prompt.contains("merge #42"));
        assert!(prompt.contains("permission denied"));
        assert!(prompt.contains("merge refused"));
        assert!(Note::now("failed", true).prompt().unwrap().contains("No additional context"));
        assert!(Note::now("loaded", false).prompt().is_none());
    }

    #[test]
    fn notes_round_trip_and_the_last_n_come_back_oldest_first() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..5 {
            append(
                dir.path(),
                &Note {
                    at: format!("2026-09-1{i}T10:00:00+02:00"),
                    text: format!("n{i}"),
                    failed: i == 3,
                    context: None,
                    merge: None,
                },
            );
        }
        std::fs::OpenOptions::new()
            .append(true)
            .open(path(dir.path()))
            .unwrap()
            .write_all(b"not json\n")
            .unwrap();
        let last = read_last(dir.path(), 3);
        assert_eq!(last.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["n2", "n3", "n4"]);
        assert!(last[1].failed);
        let local = chrono::DateTime::parse_from_rfc3339(&last[0].at).unwrap().with_timezone(&chrono::Local);
        assert_eq!(last[0].when(), local.format("%m-%d %H:%M:%S").to_string(), "another day shows its date");
        assert!(read_last(dir.path().join("nowhere").as_path(), 3).is_empty());
    }

    #[test]
    fn how_long_it_took_comes_off_again() {
        let text = "Restacked #7 (1 of 2 s)";
        let line = format!("{text}{}", took(std::time::Duration::from_millis(1240)));
        assert_eq!((line.as_str(), untimed(&line)), ("Restacked #7 (1 of 2 s) (1.2 s)", text));
        assert_eq!(untimed(text), text);
    }

    #[test]
    fn a_line_under_way_is_told_from_an_outcome() {
        assert!(in_progress(&Note::now("Merging #4…", false)));
        assert!(!in_progress(&Note::now("Merged #4", false)));
        assert!(!in_progress(&Note::now("merge failed…", true)));
    }
}
