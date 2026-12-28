//! Who this computer has heard of, so a report's log can leave them out (`docs/reports.md`). Only what a
//! host names as a person counts: a word of a branch may be anything. The log is every window's and every
//! command's, so whom one of them heard of is kept on disk for the one that writes the report.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

use anyhow::{Context as _, Result, anyhow};

use crate::forge::rules::MergeRules;
use crate::forge::{Asked, Build, CiRun, Comment, Member, PullRequest, Reviewer, TestFailure};

/// Days a name is kept after a host last said it. The end of a log goes back less far.
const KEPT_DAYS: u64 = 30;
/// A name said again is written again only after this, so most answers write nothing.
const FRESH_DAYS: u64 = 7;

/// What a host answers, and whom it names. `Cached::host` asks it of every answer, so a new kind of
/// answer does not compile before it says.
pub trait Names {
    fn names(&self, _to: &mut Vec<String>) {}
}

impl Names for () {}
impl Names for bool {}
impl Names for String {}
impl Names for Build {}
impl Names for CiRun {}
impl Names for TestFailure {}
impl Names for MergeRules {}
impl Names for crate::forge::MergeAnswer {}
impl Names for crate::forge::HostGroup {}
impl Names for u64 {}

impl<T: Names> Names for Option<T> {
    // recursion: as deep as the answer's type; cycle: Option::names, Vec::names, HashMap::names, PullRequest::names, Asked::names; deep test: the_deepest_answer_fits_the_smallest_stack
    fn names(&self, to: &mut Vec<String>) {
        self.iter().for_each(|one| one.names(to));
    }
}

impl<T: Names> Names for Vec<T> {
    fn names(&self, to: &mut Vec<String>) {
        self.iter().for_each(|one| one.names(to));
    }
}

impl Names for HashMap<String, PullRequest> {
    fn names(&self, to: &mut Vec<String>) {
        self.values().for_each(|pr| pr.names(to));
    }
}

impl Names for Member {
    fn names(&self, to: &mut Vec<String>) {
        to.extend([self.name.clone(), self.handle.clone()]);
    }
}

impl Names for Reviewer {
    fn names(&self, to: &mut Vec<String>) {
        to.push(self.name.clone());
        to.extend(self.id.iter().filter(|id| is_a_handle(id)).cloned());
    }
}

impl Names for PullRequest {
    fn names(&self, to: &mut Vec<String>) {
        to.push(self.author.clone());
        self.reviewers.names(to);
    }
}

impl Names for Comment {
    fn names(&self, to: &mut Vec<String>) {
        to.push(self.author.clone());
        to.extend(self.author_id.iter().filter(|id| is_a_handle(id)).cloned());
    }
}

impl Names for crate::forge::artifacts::Artifact {
    fn names(&self, to: &mut Vec<String>) {
        to.push(self.author.clone());
        to.extend(self.author_id.iter().filter(|id| is_a_handle(id)).cloned());
    }
}

impl Names for Asked {
    fn names(&self, to: &mut Vec<String>) {
        self.pr.names(to);
    }
}

/// Some hosts give an account's handle as its id, others a number or a UUID, which names nobody.
fn is_a_handle(id: &str) -> bool {
    id.chars().any(char::is_alphabetic) && !id.contains([':', '{']) && uuid::Uuid::parse_str(id).is_err()
}

/// A program's account. What it is called is made of everyday words, and says nothing of anybody.
fn is_a_bot(name: &str) -> bool {
    crate::forge::gitlab::is_bot(name)
        || name.split(|c: char| !c.is_alphanumeric()).any(|w| w.eq_ignore_ascii_case("bot"))
}

/// Whom an answer names.
pub fn in_answer(answer: &impl Names) -> Vec<String> {
    let mut names = Vec::new();
    answer.names(&mut names);
    names.retain(|n| !n.trim().is_empty() && !is_a_bot(n));
    names
}

/// By connection, each name with the day a host last said it.
type Heard = BTreeMap<String, BTreeMap<String, u64>>;

#[derive(Default)]
struct Held {
    /// The file as it was read: another process may have written it since.
    at: Option<(Option<SystemTime>, u64)>,
    heard: Heard,
    broken: Option<String>,
}

impl Held {
    fn refresh(&mut self, file: &Path) {
        let at = std::fs::metadata(file).ok().map(|m| (m.modified().ok(), m.len()));
        if at == self.at {
            return;
        }
        let read = match std::fs::read(file) {
            Ok(text) => serde_json::from_slice(&text).with_context(|| file.display().to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Heard::new()),
            Err(e) => Err(e).with_context(|| file.display().to_string()),
        };
        self.at = at;
        self.broken = read.as_ref().err().map(|e| format!("{e:#}"));
        self.heard = read.unwrap_or_default();
    }
}

fn is_kept(day: u64, today: u64) -> bool {
    today.abs_diff(day) < KEPT_DAYS
}

/// The names one folder keeps.
pub struct People {
    file: Option<PathBuf>,
    held: Mutex<Held>,
}

impl People {
    pub fn at(dir: Option<&Path>) -> People {
        People { file: dir.map(|d| d.join("people.json")), held: Mutex::default() }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(file) = &self.file {
            held.refresh(file);
        }
        held
    }

    /// What is too old goes with every change.
    fn change(&self, today: u64, f: impl FnOnce(&mut Heard)) {
        let _lock = self.file.as_deref().and_then(|f| crate::disk::lock_beside(f).ok());
        let mut held = self.held();
        let before = held.heard.clone();
        f(&mut held.heard);
        held.heard.values_mut().for_each(|names| names.retain(|_, day| is_kept(*day, today)));
        held.heard.retain(|_, names| !names.is_empty());
        let Some(file) = self.file.as_deref().filter(|_| held.heard != before || held.broken.is_some())
        else {
            return;
        };
        let written = serde_json::to_string(&held.heard)
            .map_err(anyhow::Error::from)
            .and_then(|text| crate::disk::write_private(file, &text));
        match written {
            Ok(()) => held.refresh(file),
            Err(e) => {
                tracing::warn!(target: "murdock::reports", "keeping whom a host named: {e:#}");
            }
        }
    }

    pub fn note(&self, connection: &str, answer: &impl Names, today: u64) {
        let mut names = in_answer(answer);
        {
            let held = self.held();
            let known = held.heard.get(connection);
            names.retain(|n| {
                known.and_then(|k| k.get(n)).is_none_or(|day| today.abs_diff(*day) >= FRESH_DAYS)
            });
            let is_old = |names: &BTreeMap<String, u64>| names.values().any(|day| !is_kept(*day, today));
            if names.is_empty() && !held.heard.values().any(is_old) {
                return;
            }
        }
        self.change(today, |heard| {
            heard.entry(connection.to_string()).or_default().extend(names.into_iter().map(|n| (n, today)));
        });
    }

    pub fn forget(&self, connection: &str, today: u64) {
        self.change(today, |heard| drop(heard.remove(connection)));
    }

    /// Everyone heard of, by any process. An error where they are kept and cannot be read.
    pub fn all(&self, today: u64) -> Result<Vec<String>> {
        let held = self.held();
        if let Some(why) = &held.broken {
            return Err(anyhow!("{why}"));
        }
        let names = held.heard.values().flatten().filter(|(_, day)| is_kept(**day, today));
        Ok(names.map(|(name, _)| name.clone()).collect())
    }
}

static HERE: LazyLock<People> = LazyLock::new(|| People::at(crate::brand::hosts_said_dir().as_deref()));

fn today() -> u64 {
    crate::now() / (24 * 60 * 60)
}

pub(crate) fn note(connection: Option<&str>, answer: &impl Names) {
    HERE.note(connection.unwrap_or_default(), answer, today());
}

/// Its names go with a connection.
pub(crate) fn forget(connection: &str) {
    HERE.forget(connection, today());
}

/// Drop who was not named for a month, also where no host answers any more.
pub fn tidy() {
    HERE.change(today(), |_| {});
}

pub fn known() -> Result<Vec<String>> {
    HERE.all(today())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(names: &[&str]) -> Vec<Member> {
        let member =
            |n: &&str| Member { id: "1".into(), name: n.to_string(), avatar: None, handle: String::new() };
        names.iter().map(member).collect()
    }

    #[test]
    fn the_deepest_answer_fits_the_smallest_stack() {
        let pr = r#"{"id":7,"title":"","description":"","state":"Open","author":"Anna","author_is_me":false,
            "source_branch":"berta/fix","source_commit":null,"destination_branch":"main","comment_count":0,
            "approvals":0,"reviewer_is_me":false,"reviewers":[],"created_on":"","updated_on":"","url":null}"#;
        let asked = Some(vec![Asked { pr: serde_json::from_str(pr).unwrap(), unasked: Vec::new() }]);
        assert_eq!(crate::work::on_smallest_stack(|| in_answer(&asked)), ["Anna"]);
    }

    #[test]
    fn a_bot_is_nobody() {
        let bots =
            ["github-actions[bot]", "dependabot[bot]", "project_1_bot_3f2a", "Renovate Bot", "Anna Abbot"];
        assert_eq!(in_answer(&named(&bots)), ["Anna Abbot"]);
    }

    #[test]
    fn who_one_process_heard_of_another_knows() {
        let dir = tempfile::tempdir().unwrap();
        let (window, command) = (People::at(Some(dir.path())), People::at(Some(dir.path())));
        window.note("work", &named(&["Anna"]), 100);
        command.note("home", &named(&["Berta"]), 100);
        assert_eq!(window.all(100).unwrap(), ["Berta", "Anna"]);
        // What cannot be read withholds the log, until a host next answers.
        std::fs::write(dir.path().join("people.json"), "{").unwrap();
        assert!(window.all(100).is_err());
        window.note("work", &named(&["Anna"]), 100);
        assert_eq!(command.all(100).unwrap(), ["Anna"]);
    }

    #[test]
    fn a_name_goes_after_a_month_with_no_new_one_and_with_its_connection() {
        let dir = tempfile::tempdir().unwrap();
        let (window, daemon) = (People::at(Some(dir.path())), People::at(Some(dir.path())));
        let on_disk = || std::fs::read_to_string(dir.path().join("people.json")).unwrap();
        window.note("work", &named(&["Anna"]), 100);
        window.note("home", &named(&["Berta"]), 110);
        assert_eq!(window.all(100 + KEPT_DAYS).unwrap(), ["Berta"], "left out before the file is written");
        daemon.note("home", &named(&[]), 100 + KEPT_DAYS);
        assert!(!on_disk().contains("Anna") && on_disk().contains("Berta"), "{}", on_disk());
        window.change(110 + KEPT_DAYS, |_| {});
        assert_eq!(on_disk(), "{}");

        window.note("work", &named(&["Anna"]), 200);
        daemon.note("home", &named(&["Berta"]), 200);
        window.forget("work", 200);
        assert_eq!(daemon.all(200).unwrap(), ["Berta"]);
        daemon.note("work", &named(&["Anna"]), 201);
        assert_eq!(window.all(201).unwrap(), ["Berta", "Anna"], "heard of again at once");
    }
}
