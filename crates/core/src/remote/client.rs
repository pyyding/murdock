use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use super::api::{self, ClientInfo, MachineInfo, PairRequest, PairResponse, PushRequest, PushResponse};
use super::grants::Scope;
use super::machine::Machine;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remote {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(skip)]
    pub token: String,
    pub scope: Scope,
}

#[derive(Debug)]
pub enum Error {
    Unavailable(String),
    Refused { status: u16, message: String },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unavailable(why) => write!(f, "unavailable ({why})"),
            Error::Refused { status, message } => write!(f, "refused ({status}): {message}"),
        }
    }
}

impl std::error::Error for Error {}

pub fn secret_account(id: &str) -> String {
    format!("remote/{id}")
}

pub struct Remotes {
    path: PathBuf,
}

impl Remotes {
    pub fn at(dir: &Path) -> Self {
        Remotes { path: dir.join("remotes.json") }
    }

    pub fn list(&self) -> Result<Vec<Remote>> {
        let mut all = self.list_file()?;
        for r in &mut all {
            r.token = crate::secrets::get(&secret_account(&r.id))?.unwrap_or_default();
        }
        Ok(all)
    }

    pub fn list_file(&self) -> Result<Vec<Remote>> {
        Ok(super::read_json(&self.path)?.unwrap_or_default())
    }

    fn write(&self, all: &[Remote]) -> Result<()> {
        for r in all.iter().filter(|r| !r.token.is_empty()) {
            crate::secrets::set(&secret_account(&r.id), &r.token)?;
        }
        super::write_private(&self.path, &serde_json::to_string_pretty(all)?)
    }

    pub fn get(&self, who: &str) -> Result<Remote> {
        let all = self.list()?;
        let hits: Vec<&Remote> = all.iter().filter(|r| r.name == who || r.id == who).collect();
        match hits[..] {
            [r] => Ok(r.clone()),
            [] => bail!("no paired machine `{who}`; `remote list` shows them"),
            _ => bail!("more than one paired machine is called `{who}`; name it by id"),
        }
    }

    pub fn put(&self, r: Remote) -> Result<()> {
        let mut all = self.list()?;
        all.retain(|o| o.id != r.id);
        all.push(r);
        self.write(&all)
    }

    pub fn forget(&self, who: &str) -> Result<Remote> {
        let r = self.get(who)?;
        let mut all = self.list()?;
        all.retain(|o| o.id != r.id);
        self.write(&all)?;
        crate::secrets::delete(&secret_account(&r.id))?;
        Ok(r)
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .timeout_connect(Some(Duration::from_secs(3)))
        .http_status_as_error(false)
        .build()
        .into()
}

fn answer<T: serde::de::DeserializeOwned>(
    sent: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<T, Error> {
    let mut resp = sent.map_err(|e| Error::Unavailable(e.to_string()))?;
    let status = resp.status().as_u16();
    let body = resp.body_mut().read_to_string().map_err(|e| Error::Unavailable(e.to_string()))?;
    if status != 200 {
        let message = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| v.get("error")?.as_str().map(str::to_string))
            .unwrap_or(body);
        return Err(Error::Refused { status, message });
    }
    serde_json::from_str(&body)
        .map_err(|e| Error::Refused { status, message: format!("unreadable answer: {e}") })
}

fn url(base: &str, path: &str) -> String {
    format!("{}{path}", base.trim_end_matches('/'))
}

pub fn probe(base: &str) -> Result<MachineInfo, Error> {
    answer(agent().get(url(base, "/v1/machine")).call())
}

pub fn pair(base: &str, code: &str, me: &Machine) -> Result<Remote, Error> {
    let body = PairRequest {
        code: code.to_string(),
        client: ClientInfo { id: me.id.clone(), name: me.name.clone() },
    };
    let p: PairResponse = answer(agent().post(url(base, "/v1/pair")).send_json(&body))?;
    Ok(Remote {
        id: p.machine.id,
        name: p.machine.name,
        url: base.to_string(),
        token: p.token,
        scope: p.scope,
    })
}

pub fn repos(r: &Remote) -> Result<api::Repos, Error> {
    answer(agent().get(url(&r.url, "/v1/repos")).header("Authorization", &bearer(r)).call())
}

pub fn usage(r: &Remote) -> Result<api::UsageReport, Error> {
    answer(agent().get(url(&r.url, "/v1/usage")).header("Authorization", &bearer(r)).call())
}

pub fn push(r: &Remote, repo: &str, branch: &str) -> Result<PushResponse, Error> {
    let body = PushRequest { repo: repo.to_string(), branch: branch.to_string() };
    answer(agent().post(url(&r.url, "/v1/push")).header("Authorization", &bearer(r)).send_json(&body))
}

fn bearer(r: &Remote) -> String {
    format!("Bearer {}", r.token)
}

#[cfg(test)]
mod secret_tests {
    use super::*;

    #[test]
    fn a_paired_machines_token_is_kept_out_of_remotes_json() {
        let dir = tempfile::tempdir().unwrap();
        let remotes = Remotes::at(dir.path());
        let r = Remote {
            id: "m-secret-test".into(),
            name: "studio".into(),
            url: "http://x".into(),
            token: "ggt_kept".into(),
            scope: Scope::Read,
        };
        remotes.put(r.clone()).unwrap();
        let file = std::fs::read_to_string(dir.path().join("remotes.json")).unwrap();
        assert!(!file.contains("ggt_kept"), "{file}");
        assert_eq!(remotes.get("studio").unwrap(), r);
        std::fs::write(dir.path().join("remotes.json"), serde_json::to_string(&vec![r.clone()]).unwrap())
            .unwrap();
        crate::secrets::delete(&secret_account("m-secret-test")).unwrap();
        assert_eq!(remotes.get("studio").unwrap().token, "");
        remotes.forget("studio").unwrap();
        assert_eq!(crate::secrets::get(&secret_account("m-secret-test")).unwrap(), None);
    }
}
