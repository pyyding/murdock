use serde::{Deserialize, Serialize};

use super::grants::Scope;
use crate::stack::{BranchInfo, BranchState, LocalPr};

pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct MachineInfo {
    pub id: String,
    pub name: String,
    pub api: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PairRequest {
    pub code: String,
    pub client: ClientInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ClientInfo {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PairResponse {
    pub machine: MachineInfo,
    pub token: String,
    pub scope: Scope,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Row {
    pub branch: String,
    pub title: String,
    pub state: String,
    pub pr: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LocalRow {
    pub branch: String,
    pub parent: Option<String>,
    pub commits: usize,
    pub needs_restack: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Repo {
    pub id: String,
    pub checkout: String,
    pub in_flight: Vec<Row>,
    pub local_prs: Vec<LocalRow>,
    pub host_down: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Repos {
    pub machine: MachineInfo,
    pub repos: Vec<Repo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PushRequest {
    pub repo: String,
    pub branch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PushResponse {
    pub machine: MachineInfo,
    pub repo: String,
    pub checkout: String,
    pub said: String,
}

#[cfg(test)]
pub(super) fn declarations() -> Vec<String> {
    use ts_rs::TS as _;
    let cfg = ts_rs::Config::new().with_large_int("number");
    vec![
        Scope::decl(&cfg),
        MachineInfo::decl(&cfg),
        PairRequest::decl(&cfg),
        ClientInfo::decl(&cfg),
        PairResponse::decl(&cfg),
        Row::decl(&cfg),
        LocalRow::decl(&cfg),
        Repo::decl(&cfg),
        Repos::decl(&cfg),
        PushRequest::decl(&cfg),
        PushResponse::decl(&cfg),
    ]
}

pub fn state_name(s: &BranchState) -> String {
    let debug = format!("{s:?}");
    debug.split([' ', '{', '(']).next().unwrap_or_default().to_string()
}

impl From<&BranchInfo> for Row {
    fn from(b: &BranchInfo) -> Self {
        Row {
            branch: b.branch.clone(),
            title: b.title.clone(),
            state: state_name(&b.state),
            pr: b.pr.as_ref().map(|p| p.id),
        }
    }
}

impl From<&LocalPr> for LocalRow {
    fn from(l: &LocalPr) -> Self {
        LocalRow {
            branch: l.branch.clone(),
            parent: l.parent.clone(),
            commits: l.commits,
            needs_restack: l.needs_restack,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageReport {
    pub machine: MachineInfo,
    pub repos: Vec<RepoUsage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepoUsage {
    pub repo: String,
    pub stats: crate::usage::Stats,
}
