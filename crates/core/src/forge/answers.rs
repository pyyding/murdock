//! What the GitHub and the GitLab client share: how an answer in JSON is read.

use std::fmt;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use super::Person;
use super::probe::ProbeError;
use crate::review::private::Owner;

pub(super) const MAX_PAGES: usize = 100;

/// No answer came back from `host`.
#[derive(Debug)]
pub struct Transport {
    pub host: &'static str,
    pub error: ureq::Error,
}

impl fmt::Display for Transport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "could not reach {}: {}", self.host, self.error)
    }
}

impl std::error::Error for Transport {}

pub(super) fn string<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

pub(super) fn number(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}

pub(super) fn probe_error(error: anyhow::Error) -> ProbeError {
    match error.chain().find_map(super::status) {
        Some(401) => ProbeError::Rejected,
        Some(403) => ProbeError::MissingScopes { required: Vec::new(), granted: Vec::new() },
        _ => ProbeError::unanswered(&error),
    }
}

/// Every page of a list. `list` finds its rows in an answer.
pub(super) fn pages(
    host: &str,
    path: &str,
    get: impl Fn(&str) -> Result<Value>,
    list: impl Fn(&Value) -> Option<&Vec<Value>>,
) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for page in 1..=MAX_PAGES {
        let separator = if path.contains('?') { '&' } else { '?' };
        let value = get(&format!("{path}{separator}per_page=100&page={page}"))?;
        let items = list(&value).with_context(|| format!("{host} list was not an array"))?;
        out.extend(items.iter().cloned());
        if items.len() < 100 {
            return Ok(out);
        }
    }
    bail!("{}: gave up after {MAX_PAGES} pages of {path}", host.to_lowercase())
}

/// Whose drafts are kept under this account. It may be from an answer that left the number out: then `ask` again.
pub(super) fn owner(
    web: &str,
    account: Option<&Value>,
    ask: impl FnOnce() -> Result<Value>,
    token: &str,
) -> Owner {
    let number = |v: &Value| v.get("id")?.as_u64();
    let id = account.and_then(number).or_else(|| number(&ask().ok()?));
    Owner::of(web, id.map(|id| id.to_string()).as_deref(), token)
}

/// The account as a person, who goes by `login` where no name was given.
pub(super) fn person(host: &str, account: &Value, login: &str) -> Person {
    let name = string(account, "name").filter(|s| !s.is_empty()).or_else(|| string(account, login));
    Person {
        name: name.map_or_else(|| format!("{host} user"), str::to_owned),
        avatar: string(account, "avatar_url").map(str::to_owned),
    }
}
