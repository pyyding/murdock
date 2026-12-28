//! The task tracker a connection's pull requests point into — Jira first — read for what each
//! task the pull request names is called and where it stands.
//!
//! A tracker is **per connection** and optional: a `[[connections]]` entry may carry a
//! `tracker = { provider = "jira", site = "…", token = "…" }`, and one that does not has none —
//! its task keys are still links where the host said where they point (`forge::Tracker`), and
//! nothing is asked of any tracker. Adding a tracker is the forge's recipe again: a
//! `TrackerKind` variant, a `TrackerInfo` entry, an `IssueTracker` impl over a client crate
//! that speaks the tracker's own shapes (`murdock-jira`), and an arm in `connect`.
//!
//! Only a change that is **open on its page** is asked about. A list names its keys as links
//! from the tracker's address alone (`IssueTracker::links`) and makes no request: twenty rows
//! are not twenty round trips to a host rate-limited per hour.

pub mod fake;
pub mod jira;

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::config::{Connection, TrackerConfig};
use crate::forge::Tracker;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackerKind {
    Jira,
}

impl fmt::Display for TrackerKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TrackerKind::Jira => "Jira",
        })
    }
}

/// What the settings screen asks for a tracker, in its own words.
pub struct TrackerInfo {
    pub kind: TrackerKind,
    pub token_url: &'static str,
    pub scopes: &'static str,
    pub scope_search: &'static str,
    /// What the site field is for and what it looks like.
    pub site_hint: &'static str,
}

pub const TRACKERS: &[TrackerInfo] = &[TrackerInfo {
    kind: TrackerKind::Jira,
    token_url: "https://id.atlassian.com/manage-profile/security/api-tokens",
    scopes: "\"Create API token with scopes\" → Jira → read:jira-work, write:jira-work, \
             read:jira-user. write:jira-work is what moves a task when its pull request merges or \
             you change its status here. A token made for Bitbucket does not reach Jira. Copy scope \
             names gives them to the scope search.",
    scope_search: "read:jira-work,write:jira-work,read:jira-user",
    site_hint: "The Jira site the tasks live on, e.g. acme.atlassian.net.",
}];

pub fn info(kind: TrackerKind) -> &'static TrackerInfo {
    TRACKERS.iter().find(|t| t.kind == kind).expect("every TrackerKind has an entry")
}

/// Where a task stands, as every tracker can say it whatever its workflow calls the status:
/// Jira's three status categories, which any site's statuses each fall into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Todo,
    Doing,
    Done,
    Unknown,
}

/// One task as the tracker answered for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub key: String,
    pub summary: String,
    /// The status in the site's own words: `In Review`, `QA`, `Ready for release`.
    pub status: String,
    pub stage: Stage,
    /// `Bug`, `Story`, `Task`, where the tracker has types.
    pub kind: Option<String>,
    pub assignee: Option<String>,
    /// The task's page.
    pub url: String,
}

/// One move a task's workflow allows from where it stands: the tracker's handle for it, what
/// the move is called, and the status it lands in. A workflow names its moves and its statuses
/// separately (`Start progress` lands in `In Progress`), and what a reader picks is where the
/// task goes, so `to` is what is shown and matched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transition {
    pub id: String,
    pub name: String,
    pub to: String,
    pub stage: Stage,
}

pub trait IssueTracker: Send + Sync {
    fn kind(&self) -> TrackerKind;

    /// Where a key points, from the tracker's address alone: no request.
    fn links(&self) -> Tracker;

    /// The tasks among `keys` the tracker knows and the account may see, in the order of
    /// `keys`. A key it does not know is left out, not an error: `UTF-8` is shaped like a key.
    fn issues(&self, keys: &[String]) -> Result<Vec<Issue>>;

    /// Who the token signs in as: the check a token is put through before it is saved.
    fn whoami(&self) -> Result<String>;

    /// Where `key` may move from where it stands, as its workflow allows. A workflow may list a
    /// move to the status the task is in already; what offers these to a reader leaves it out.
    fn transitions(&self, key: &str) -> Result<Vec<Transition>>;

    /// Take one of `transitions(key)`.
    fn transition(&self, key: &str, id: &str) -> Result<()>;
}

/// Move `key` to the status called `to`, if its workflow has a way there from where it stands:
/// the transition is looked up by the status it lands in, case aside, so one name picked for
/// several tasks of different types finds each its own move. `Ok(None)` where there is none —
/// the task is there already, or its workflow does not go there from here.
pub fn move_to(tracker: &dyn IssueTracker, key: &str, to: &str) -> Result<Option<Transition>> {
    let Some(t) = tracker.transitions(key)?.into_iter().find(|t| t.to.eq_ignore_ascii_case(to)) else {
        return Ok(None);
    };
    tracker.transition(key, &t.id)?;
    Ok(Some(t))
}

/// Every status `keys` could move to, each once, in the order the tracker lists them for the
/// first key that has it — what a pick for all of them at once is chosen from.
pub fn targets(tracker: &dyn IssueTracker, keys: &[String]) -> Result<Vec<Transition>> {
    let mut out: Vec<Transition> = Vec::new();
    for key in keys {
        for t in tracker.transitions(key)? {
            if !out.iter().any(|o| o.to.eq_ignore_ascii_case(&t.to)) {
                out.push(t);
            }
        }
    }
    Ok(out)
}

/// The most keys one change is asked about. A description pasting a release's worth of keys
/// is a list, not the tasks this change is for.
pub const MAX_KEYS: usize = 20;

/// The task keys a change names: its title, its description and its branch, in that order,
/// each once.
pub fn keys_in<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for text in texts {
        for r in crate::forge::keys(text) {
            let key = &text[r];
            if !out.iter().any(|k| k == key) {
                out.push(key.to_string());
            }
        }
    }
    out.truncate(MAX_KEYS);
    out
}

/// The tracker a connection names, if it names one. `None` is the ordinary case — no tracker,
/// nothing asked; `Some(Err)` is one named but not usable as written (no site, no token).
pub fn connect(conn: Option<&Connection>) -> Option<Result<Arc<dyn IssueTracker>>> {
    let Some(cfg) = conn.and_then(|c| c.tracker.as_ref()) else {
        // `MURDOCK_FORGE=fake` brings a fake tracker with it where the connection names none, so the
        // card can be worked on with no network and no token. A tracker the connection does name is
        // the real one even then: the fake host's pull requests name `KAN` keys, and a real `KAN`
        // project answers for them.
        if !crate::brand::fake_host() {
            return None;
        }
        let tracker: Arc<dyn IssueTracker> = Arc::new(
            Remembered::new(fake::FakeTracker::seeded().arranged()).latched(conn.map(Connection::id)),
        );
        return Some(Ok(tracker));
    };
    let conn = conn?;
    Some(match cfg.provider {
        TrackerKind::Jira => jira::Jira::from_config(cfg, conn.auth.email.as_deref()).map(|j| {
            let tracker: Arc<dyn IssueTracker> = Arc::new(Remembered::new(j).latched(Some(latch_of(conn))));
            tracker
        }),
    })
}

/// Which latch a connection's tracker answers to (`forge::expiry`): the connection's own when it
/// signs in with the connection's token — a refusal there is the same expired token — and one
/// of its own when its section names another token.
pub fn latch_of(conn: &Connection) -> String {
    match conn.tracker.as_ref().and_then(|t| t.token.as_ref()) {
        Some(_) => format!("{} tracker", conn.id()),
        None => conn.id(),
    }
}

/// The tracker for one tracker section, `email` being the connection's own when the section
/// does not name another.
pub fn connect_with(cfg: &TrackerConfig, email: Option<&str>) -> Result<Arc<dyn IssueTracker>> {
    let tracker: Arc<dyn IssueTracker> = match cfg.provider {
        TrackerKind::Jira => Arc::new(Remembered::new(jira::Jira::from_config(cfg, email)?)),
    };
    Ok(tracker)
}

/// How long an answer about a task stands. Opening a change, going back and opening it again
/// is one question; a status that moved in the last minute is not worth a request a page.
const FRESH: Duration = Duration::from_secs(60);

/// A tracker that remembers what it was told for `FRESH`, per key — the misses included, so a
/// word that only looks like a key is not asked about on every open.
pub struct Remembered<T> {
    inner: T,
    seen: Mutex<HashMap<String, (Instant, Option<Issue>)>>,
    /// The connection whose token it signs in with (`forge::expiry`).
    latch: Option<String>,
}

impl<T: IssueTracker> Remembered<T> {
    pub fn new(inner: T) -> Self {
        Self { inner, seen: Mutex::new(HashMap::new()), latch: None }
    }

    pub fn latched(mut self, latch: Option<String>) -> Self {
        self.latch = latch;
        self
    }

    fn ask<R>(&self, call: impl FnOnce(&T) -> Result<R>) -> Result<R> {
        crate::forge::expiry::through(self.latch.as_deref(), || call(&self.inner))
    }
}

impl<T: IssueTracker> IssueTracker for Remembered<T> {
    fn kind(&self) -> TrackerKind {
        self.inner.kind()
    }

    fn links(&self) -> Tracker {
        self.inner.links()
    }

    fn issues(&self, keys: &[String]) -> Result<Vec<Issue>> {
        let now = Instant::now();
        let ask: Vec<String> = {
            let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
            keys.iter().filter(|k| seen.get(*k).is_none_or(|(at, _)| now - *at > FRESH)).cloned().collect()
        };
        if !ask.is_empty() {
            let got = self.ask(|t| t.issues(&ask))?;
            let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
            for key in &ask {
                seen.insert(key.clone(), (now, None));
            }
            for issue in got {
                seen.insert(issue.key.clone(), (now, Some(issue)));
            }
        }
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        Ok(keys.iter().filter_map(|k| seen.get(k).and_then(|(_, i)| i.clone())).collect())
    }

    fn whoami(&self) -> Result<String> {
        self.ask(|t| t.whoami())
    }

    fn transitions(&self, key: &str) -> Result<Vec<Transition>> {
        self.ask(|t| t.transitions(key))
    }

    /// The move, and the key forgotten: what was remembered about it is the status it left.
    fn transition(&self, key: &str, id: &str) -> Result<()> {
        let done = self.ask(|t| t.transition(key, id));
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).remove(key);
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_come_from_title_then_description_then_branch_each_once() {
        let keys = keys_in(["WEB-12 Scope the table", "Follows WEB-7 and WEB-12.", "feat/WEB-12-scope"]);
        assert_eq!(keys, ["WEB-12", "WEB-7"]);
        assert!(keys_in(["nothing here", "", "main"]).is_empty());
    }

    #[test]
    fn a_move_is_found_by_the_status_it_lands_in_and_forgets_what_was_remembered() {
        let t = Remembered::new(fake::FakeTracker::seeded());
        let key = vec!["KAN-2".to_string()];
        assert_eq!(t.issues(&key).unwrap()[0].status, "In Review");
        let moved = move_to(&t, "KAN-2", "done").unwrap().expect("a way to Done");
        assert_eq!((moved.to.as_str(), moved.stage), ("Done", Stage::Done));
        assert_eq!(t.issues(&key).unwrap()[0].status, "Done", "asked again, not remembered");
        assert_eq!(move_to(&t, "KAN-2", "Done").unwrap(), None, "already there");
        assert!(move_to(&t, "KAN-2", "Nowhere").unwrap().is_none());
    }

    #[test]
    fn targets_are_every_status_any_of_the_keys_can_reach_once() {
        let t = fake::FakeTracker::seeded();
        let names: Vec<String> =
            targets(&t, &["KAN-2".into(), "KAN-1".into()]).unwrap().into_iter().map(|t| t.to).collect();
        assert_eq!(names, ["To Do", "In Progress", "Done", "In Review"]);
    }

    #[test]
    fn an_answer_is_remembered_misses_included() {
        let fake = fake::FakeTracker::seeded();
        let asked = fake.asked.clone();
        let t = Remembered::new(fake);
        let keys = vec!["KAN-2".to_string(), "UTF-8".to_string()];
        let first = t.issues(&keys).unwrap();
        assert_eq!(first.iter().map(|i| i.key.as_str()).collect::<Vec<_>>(), ["KAN-2"]);
        assert_eq!(t.issues(&keys).unwrap(), first);
        assert_eq!(*asked.lock().unwrap(), 1, "the second read was answered from memory");
    }
}
