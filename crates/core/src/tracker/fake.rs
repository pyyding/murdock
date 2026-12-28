//! An in-memory tracker for UI work and tests: the tasks the fake forge's seeded pull requests name.

use std::sync::{Arc, Mutex};

use anyhow::Result;

use super::{Issue, IssueTracker, Stage, TrackerKind, Transition};
use crate::forge::Tracker;

pub struct FakeTracker {
    issues: Mutex<Vec<Issue>>,
    /// How many times it was asked, for tests of what sits in front of it.
    pub asked: Arc<Mutex<usize>>,
    /// Calls `MURDOCK_FAKE_FAIL` arranged to fail, and every call counted so far
    /// (`forge::fake::arranged`).
    failures: Mutex<Vec<(String, usize, crate::forge::fake::Refusal)>>,
    calls: Mutex<std::collections::HashMap<&'static str, usize>>,
}

const URL: &str = "https://example.invalid/browse/{key}";

/// The fake's one workflow, in order.
const WORKFLOW: [(&str, Stage); 4] = [
    ("To Do", Stage::Todo),
    ("In Progress", Stage::Doing),
    ("In Review", Stage::Doing),
    ("Done", Stage::Done),
];

impl FakeTracker {
    pub fn new(issues: Vec<Issue>) -> Self {
        Self {
            issues: Mutex::new(issues),
            asked: Arc::default(),
            failures: Mutex::default(),
            calls: Mutex::default(),
        }
    }

    /// With the failures `MURDOCK_FAKE_FAIL` arranges for the tracker's calls.
    pub fn arranged(self) -> Self {
        self.failures.lock().unwrap().extend(crate::forge::fake::arranged());
        self
    }

    /// Count a call, and refuse it if a failure was arranged for it.
    fn tick(&self, call: &'static str) -> Result<()> {
        let mut calls = self.calls.lock().unwrap();
        let count = calls.entry(call).or_default();
        *count += 1;
        let mut failures = self.failures.lock().unwrap();
        if let Some(ix) = failures.iter().position(|(c, at, _)| c == call && at == count) {
            let (_, _, refusal) = failures.remove(ix);
            return Err(crate::forge::fake::refused(call, refusal, true));
        }
        Ok(())
    }

    pub fn seeded() -> Self {
        let issue =
            |key: &str, summary: &str, status: &str, stage, kind: &str, assignee: Option<&str>| Issue {
                key: key.into(),
                summary: summary.into(),
                status: status.into(),
                stage,
                kind: Some(kind.into()),
                assignee: assignee.map(Into::into),
                url: URL.replace("{key}", key),
            };
        Self::new(vec![
            issue(
                "KAN-2",
                "Add the thing to the settings page",
                "In Review",
                Stage::Doing,
                "Story",
                Some("Astrid"),
            ),
            issue("KAN-1", "Decide where the thing lives", "Done", Stage::Done, "Task", None),
            issue("KAN-3", "Document the thing", "To Do", Stage::Todo, "Task", None),
            // What `forge::fake::showcase` names.
            issue("PAY-411", "Count usage requests per workspace", "Done", Stage::Done, "Task", None),
            issue(
                "PAY-412",
                "Stop one workspace from slowing usage for all",
                "In Review",
                Stage::Doing,
                "Story",
                None,
            ),
            issue(
                "PAY-398",
                "Say what to do before the first invoice",
                "In Progress",
                Stage::Doing,
                "Task",
                None,
            ),
        ])
    }
}

impl IssueTracker for FakeTracker {
    fn kind(&self) -> TrackerKind {
        TrackerKind::Jira
    }

    fn links(&self) -> Tracker {
        Tracker { url: URL.into() }
    }

    fn issues(&self, keys: &[String]) -> Result<Vec<Issue>> {
        *self.asked.lock().unwrap() += 1;
        let issues = self.issues.lock().unwrap();
        Ok(keys.iter().filter_map(|k| issues.iter().find(|i| &i.key == k).cloned()).collect())
    }

    fn whoami(&self) -> Result<String> {
        Ok("fake".into())
    }

    /// Every status of the one workflow the fake has, but the one the task is in.
    fn transitions(&self, key: &str) -> Result<Vec<Transition>> {
        self.tick("transitions")?;
        let issues = self.issues.lock().unwrap();
        let Some(now) = issues.iter().find(|i| i.key == key) else { anyhow::bail!("{key}: no such task") };
        Ok(WORKFLOW
            .iter()
            .enumerate()
            .filter(|(_, (to, _))| *to != now.status)
            .map(|(i, (to, stage))| Transition {
                id: (i + 1).to_string(),
                name: to.to_string(),
                to: to.to_string(),
                stage: *stage,
            })
            .collect())
    }

    fn transition(&self, key: &str, id: &str) -> Result<()> {
        self.tick("transition")?;
        let (to, stage) = id
            .parse::<usize>()
            .ok()
            .and_then(|i| WORKFLOW.get(i.wrapping_sub(1)))
            .copied()
            .ok_or_else(|| anyhow::anyhow!("{key}: no transition {id}"))?;
        let mut issues = self.issues.lock().unwrap();
        let issue =
            issues.iter_mut().find(|i| i.key == key).ok_or_else(|| anyhow::anyhow!("{key}: no such task"))?;
        issue.status = to.into();
        issue.stage = stage;
        Ok(())
    }
}
