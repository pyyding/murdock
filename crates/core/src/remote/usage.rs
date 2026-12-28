use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::api::{RepoUsage, UsageReport};
use super::client::{self, Remotes};
use crate::usage::Stats;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MachineUsage {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub here: bool,
    pub read_at: String,
    pub repos: Vec<RepoUsage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl MachineUsage {
    pub fn total(&self) -> Stats {
        let mut all = Stats::default();
        for r in &self.repos {
            all.merge(&r.stats);
        }
        all
    }
}

pub fn here(machine_dir: &Path, repos: &[(String, PathBuf)]) -> Result<UsageReport> {
    let me = super::machine::Machine::load_or_create(machine_dir, None)?;
    Ok(UsageReport {
        machine: super::api::MachineInfo { id: me.id, name: me.name, api: super::api::VERSION },
        repos: repos
            .iter()
            .map(|(repo, dir)| RepoUsage { repo: repo.clone(), stats: Stats::gather([dir.as_path()]) })
            .collect(),
    })
}

pub fn sync(machine_dir: &Path, local: UsageReport) -> Result<Vec<MachineUsage>> {
    let remotes = Remotes::at(machine_dir).list()?;
    let mut out = vec![MachineUsage {
        id: local.machine.id,
        name: local.machine.name,
        here: true,
        read_at: now(),
        repos: local.repos,
        error: None,
    }];
    out.extend(crate::work::each("usage", usize::MAX, &remotes, read_one).into_iter().flatten());
    Ok(out)
}

fn read_one(r: &client::Remote) -> MachineUsage {
    match client::usage(r) {
        Ok(report) => {
            let got = MachineUsage {
                id: report.machine.id,
                name: report.machine.name,
                here: false,
                read_at: now(),
                repos: report.repos,
                error: None,
            };
            if let Err(e) = save(&r.id, &got) {
                tracing::debug!(target: "murdock::remote", "keeping {}'s usage: {e:#}", r.name);
            }
            got
        }
        Err(e) => {
            let why = match &e {
                client::Error::Refused { status: 404, .. } => {
                    "its Murdock is too old to share usage".to_string()
                }
                e => e.to_string(),
            };
            let mut last = load(&r.id).unwrap_or(MachineUsage {
                id: r.id.clone(),
                name: r.name.clone(),
                here: false,
                read_at: String::new(),
                repos: Vec::new(),
                error: None,
            });
            last.error = Some(why);
            last
        }
    }
}

fn dir() -> Option<PathBuf> {
    Some(crate::brand::cache_dir()?.join("usage"))
}

fn save(id: &str, u: &MachineUsage) -> Result<()> {
    let Some(dir) = dir() else { return Ok(()) };
    crate::disk::write_whole(&dir.join(format!("{id}.json")), serde_json::to_string(u)?.as_bytes())
}

fn load(id: &str) -> Option<MachineUsage> {
    let text = std::fs::read_to_string(dir()?.join(format!("{id}.json"))).ok()?;
    serde_json::from_str(&text).ok()
}

pub(crate) fn names() -> Vec<String> {
    let files = dir().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten();
    let read =
        |f: std::fs::DirEntry| serde_json::from_slice::<MachineUsage>(&std::fs::read(f.path()).ok()?).ok();
    files.filter_map(read).map(|u| u.name).collect()
}

fn now() -> String {
    chrono::Local::now().to_rfc3339()
}
