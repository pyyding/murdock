//! A made-up host with many repositories, each its own: what an account sees while it picks, and how each answers.

use anyhow::{Context as _, Result};
use serde::Deserialize;

use super::{FakeForge, Refusal, parse_arranged, refused, slow};
use crate::config::RepoRef;
use crate::forge::directory::{RepoSummary, holds};
use crate::forge::lately::Touched;
use crate::forge::{PrState, ProviderKind};

/// The file that describes it. It is read again at each call, so an edit is what the host does next.
pub const TEAM_ENV: &str = crate::env_var!("FAKE_TEAM");

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Team {
    #[serde(default)]
    pub me: Option<String>,
    /// Nothing reaches the host.
    #[serde(default)]
    away: bool,
    /// How `search`, `find`, `lately` and `probe` go, as `FAIL_ENV` says it.
    #[serde(default)]
    fail: String,
    #[serde(default)]
    repositories: Vec<Repository>,
}

#[derive(Debug, Clone, Deserialize)]
struct Repository {
    /// `workspace/name`.
    name: String,
    #[serde(default)]
    changed: Option<String>,
    #[serde(default)]
    open: usize,
    #[serde(default)]
    merged: Option<String>,
    #[serde(default)]
    reviewed: Option<String>,
    /// Its pull requests, as `SEED_ENV` names a file.
    #[serde(default)]
    seed: Option<std::path::PathBuf>,
    #[serde(default)]
    origin: Option<std::path::PathBuf>,
    /// How its own calls go, as `FAIL_ENV` says it.
    #[serde(default)]
    fail: String,
}

impl Repository {
    fn repo(&self, kind: ProviderKind) -> RepoRef {
        let (workspace, repo) = self.name.rsplit_once('/').unwrap_or(("acme", &self.name));
        RepoRef { provider: Some(kind), workspace: workspace.into(), repo: repo.into() }
    }

    fn summary(&self, kind: ProviderKind) -> RepoSummary {
        RepoSummary {
            https_url: self.origin.as_ref().map(|o| o.display().to_string()),
            changed: self.changed.clone(),
            ..RepoSummary::of(self.repo(kind))
        }
    }
}

pub fn team() -> Option<Team> {
    if !crate::brand::fake_host() {
        return None;
    }
    let file = std::env::var_os(TEAM_ENV)?;
    let said = std::fs::read(&file).ok()?;
    Some(serde_json::from_slice(&said).unwrap_or_else(|e| panic!("{}: {e}", file.display())))
}

/// The host cannot be reached now.
pub(super) fn away() -> Result<()> {
    match team() {
        Some(t) if t.away => Err(no_host("the host")),
        _ => Ok(()),
    }
}

fn no_host(call: &str) -> anyhow::Error {
    let detail = format!("fake {call}: no connection");
    murdock_http::Transport { host: "the host", timed_out: false, detail }.into()
}

impl Team {
    pub fn answers(&self, call: &str) -> Result<()> {
        if self.away {
            return Err(no_host(call));
        }
        for (_, _, how) in parse_arranged(&self.fail).into_iter().filter(|(c, ..)| c == call) {
            match slow(&how) {
                Some(wait) => std::thread::sleep(wait),
                None => return Err(refused(call, how, false)),
            }
        }
        Ok(())
    }

    pub fn listed(&self, kind: ProviderKind, query: &str) -> Result<Vec<RepoSummary>> {
        self.answers("search")?;
        let mut all: Vec<RepoSummary> =
            self.repositories.iter().map(|r| r.summary(kind)).filter(|r| holds(r, query)).collect();
        all.sort_by(|a, b| b.changed.cmp(&a.changed));
        Ok(all)
    }

    pub fn found(&self, kind: ProviderKind, repo: &RepoRef) -> Result<RepoSummary> {
        self.answers("find")?;
        let there = self.repositories.iter().find(|r| r.repo(kind).same(repo));
        there.map(|r| r.summary(kind)).with_context(|| format!("there is no {}", repo.full_name()))
    }

    pub fn touched(&self, kind: ProviderKind) -> Result<Vec<Touched>> {
        self.answers("lately")?;
        let mut out = Vec::new();
        for r in &self.repositories {
            let mut one = |mine, state, at: String| out.push(Touched { repo: r.repo(kind), mine, state, at });
            (0..r.open).for_each(|_| one(true, PrState::Open, r.changed.clone().unwrap_or_default()));
            r.merged.iter().for_each(|at| one(true, PrState::Merged, at.clone()));
            r.reviewed.iter().for_each(|at| one(false, PrState::Open, at.clone()));
        }
        Ok(out)
    }
}

impl FakeForge {
    /// The host as `repo` sees it: the team's own pull requests where it names that repository.
    pub fn of_repo(kind: ProviderKind, repo: &RepoRef) -> Self {
        let Some(team) = team() else { return Self::from_env(kind).arranged().for_repo(repo) };
        let Some(r) = team.repositories.iter().find(|r| r.repo(kind).same(repo)) else {
            return Self::new(kind).takes_files_as_told().for_repo(repo);
        };
        let fake = Self::new(kind).takes_files_as_told().for_repo(repo);
        {
            let mut s = fake.state.lock().unwrap();
            s.me = team.me.clone();
            s.stacks = kind == ProviderKind::GitHub;
        }
        let fake = match &r.seed {
            Some(seed) => Self { making: false, ..Self { making: true, ..fake }.told(seed.clone()) },
            None => fake,
        };
        let fake = fake.on_origin(r.origin.clone().map(Into::into));
        {
            let mut s = fake.state.lock().unwrap();
            s.calls.clear();
            s.failures.extend(parse_arranged(&r.fail) as Vec<(String, usize, Refusal)>);
        }
        fake
    }
}
