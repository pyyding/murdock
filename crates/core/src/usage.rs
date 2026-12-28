use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub at: String,
    #[serde(flatten)]
    pub event: Event,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "kebab-case")]
pub enum Event {
    StackMerged { target: String, pull_requests: usize },
    Merged { target: String, pull_requests: usize },
    Flow { flow: String, target: String, outcome: String, ms: u64 },
}

pub fn path(git_dir: &Path) -> PathBuf {
    crate::brand::repo_dir(git_dir).join("usage.jsonl")
}

pub fn record(git_dir: &Path, event: Event) {
    let entry = Entry { at: now(), event };
    if let Err(e) = append(git_dir, &entry) {
        tracing::debug!(target: "murdock::usage", "cannot record usage: {e:#}");
    }
}

fn append(git_dir: &Path, entry: &Entry) -> Result<()> {
    let path = path(git_dir);
    std::fs::create_dir_all(path.parent().expect("has a parent"))?;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    writeln!(f, "{}", serde_json::to_string(entry)?)?;
    Ok(())
}

pub fn read(git_dir: &Path) -> Vec<Entry> {
    let Ok(text) = std::fs::read_to_string(path(git_dir)) else { return Vec::new() };
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

fn now() -> String {
    chrono::Local::now().to_rfc3339()
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    pub days: BTreeMap<String, u32>,
    pub stacks_merged: usize,
    pub pull_requests_merged: usize,
    pub flows: BTreeMap<String, Runs>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "(usize, usize)", into = "(usize, usize)")]
pub struct Runs {
    pub ended: usize,
    pub unfinished: usize,
}

impl From<(usize, usize)> for Runs {
    fn from((ended, unfinished): (usize, usize)) -> Self {
        Runs { ended, unfinished }
    }
}

impl From<Runs> for (usize, usize) {
    fn from(runs: Runs) -> Self {
        (runs.ended, runs.unfinished)
    }
}

impl std::ops::AddAssign for Runs {
    fn add_assign(&mut self, other: Runs) {
        self.ended += other.ended;
        self.unfinished += other.unfinished;
    }
}

impl Stats {
    pub fn gather<'a>(git_dirs: impl IntoIterator<Item = &'a Path>) -> Self {
        let mut s = Stats::default();
        for dir in git_dirs {
            s.fold(dir);
        }
        s
    }

    fn fold(&mut self, git_dir: &Path) {
        for entry in read(git_dir) {
            self.day(&entry.at);
            match entry.event {
                Event::StackMerged { .. } => self.stacks_merged += 1,
                Event::Merged { pull_requests, .. } => self.pull_requests_merged += pull_requests,
                Event::Flow { flow, outcome, .. } => {
                    let runs = self.flows.entry(flow).or_default();
                    runs.ended += 1;
                    if outcome != "ok" {
                        runs.unfinished += 1;
                    }
                }
            }
        }
        for at in activity_dates(git_dir) {
            self.day(&at);
        }
    }

    fn day(&mut self, at: &str) {
        if at.len() >= 10 && at.as_bytes()[4] == b'-' {
            *self.days.entry(at[..10].to_string()).or_default() += 1;
        }
    }

    pub fn merge(&mut self, other: &Stats) {
        for (day, n) in &other.days {
            *self.days.entry(day.clone()).or_default() += n;
        }
        self.stacks_merged += other.stacks_merged;
        self.pull_requests_merged += other.pull_requests_merged;
        for (flow, runs) in &other.flows {
            *self.flows.entry(flow.clone()).or_default() += *runs;
        }
    }

    pub fn days_used(&self) -> usize {
        self.days.len()
    }

    pub fn flows_total(&self) -> Runs {
        let mut total = Runs::default();
        for runs in self.flows.values() {
            total += *runs;
        }
        total
    }
}

fn activity_dates(git_dir: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(crate::brand::repo_dir(git_dir).join("activity.jsonl")) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter_map(|v| v.get("at").and_then(|a| a.as_str()).map(str::to_string))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merged() -> Event {
        Event::Merged { target: "pull-request:15".into(), pull_requests: 1 }
    }

    #[test]
    fn a_ledger_round_trips_and_a_line_this_build_does_not_know_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        append(dir.path(), &Entry { at: "2026-09-20T10:00:00+03:00".into(), event: merged() }).unwrap();
        std::fs::OpenOptions::new()
            .append(true)
            .open(path(dir.path()))
            .unwrap()
            .write_all(b"{\"v\":9,\"at\":\"2026-09-22T10:00:00+03:00\",\"event\":\"teleported\"}\nnot json\n")
            .unwrap();
        let back = read(dir.path());
        assert_eq!(back.iter().map(|e| &e.event).collect::<Vec<_>>(), [&merged()]);
    }

    #[test]
    fn stats_fold_the_ledger_and_the_activity() {
        let dir = tempfile::tempdir().unwrap();
        let at = |d: &str| format!("2026-09-{d}T10:00:00+03:00");
        for (day, event) in [
            ("18", Event::StackMerged { target: "low".into(), pull_requests: 2 }),
            ("19", Event::StackMerged { target: "top".into(), pull_requests: 3 }),
            ("19", Event::Merged { target: "top".into(), pull_requests: 3 }),
            ("19", Event::Flow { flow: "push".into(), target: "b".into(), outcome: "ok".into(), ms: 5 }),
            ("20", Event::Flow { flow: "push".into(), target: "b".into(), outcome: "failed".into(), ms: 5 }),
        ] {
            append(dir.path(), &Entry { at: at(day), event }).unwrap();
        }
        std::fs::write(
            dir.path().join("murdock").join("activity.jsonl"),
            "{\"at\":\"2026-09-01T09:00:00+03:00\",\"text\":\"pushed\",\"failed\":false}\n",
        )
        .unwrap();
        let s = Stats::gather([dir.path()]);
        assert_eq!(s.days_used(), 4, "three ledger days and one from the activity");
        assert_eq!(s.days["2026-09-19"], 3);
        assert_eq!(s.stacks_merged, 2);
        assert_eq!(s.pull_requests_merged, 3);
        assert_eq!(s.flows["push"], Runs { ended: 2, unfinished: 1 });
        assert_eq!(s.flows_total(), Runs { ended: 2, unfinished: 1 });
        let wire = serde_json::to_value(&s).unwrap();
        assert_eq!(wire["flows"], serde_json::json!({"push": [2, 1]}), "what another machine reads");
        assert_eq!(serde_json::from_value::<Stats>(wire).unwrap(), s);
    }

    #[test]
    fn a_repository_with_nothing_recorded_reads_as_zero() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Stats::gather([dir.path()]), Stats::default());
    }
}
