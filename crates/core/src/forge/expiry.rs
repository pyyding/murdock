use crate::now;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::{LazyLock, Mutex, MutexGuard};

use anyhow::{Context as _, Result};

use super::ErrorKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expired {
    pub connection: String,
    pub said: String,
    pub why: Why,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Why {
    Refused,
    Lacks,
}

impl Expired {
    pub fn kind(&self) -> ErrorKind {
        match self.why {
            Why::Refused => ErrorKind::Auth,
            Why::Lacks => ErrorKind::Scope,
        }
    }

    pub fn says(&self) -> String {
        match self.why {
            Why::Refused => format!("The host refused the token for {}", self.connection),
            Why::Lacks => format!("The token for {} may not read pull requests", self.connection),
        }
    }

    pub fn fix(&self) -> &'static str {
        match self.why {
            Why::Refused => "Replace token",
            Why::Lacks => "Review permissions",
        }
    }
}

impl fmt::Display for Expired {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {} (not asked again until it is updated)", self.says(), self.said)
    }
}

impl std::error::Error for Expired {}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Held {
    said: String,
    why: Why,
}

impl Held {
    fn of(&self, connection: &str) -> Expired {
        Expired { connection: connection.to_string(), said: self.said.clone(), why: self.why }
    }
}

#[derive(Default)]
struct Latch {
    at: Option<Stamp>,
    held: BTreeMap<String, Held>,
}

type Stamp = (Option<std::time::SystemTime>, u64);

static EXPIRED: LazyLock<Mutex<Latch>> = LazyLock::new(|| {
    let mut l = Latch::default();
    l.reread_if_changed_on_disk();
    Mutex::new(l)
});

impl Latch {
    fn reread_if_changed_on_disk(&mut self) {
        let Some(path) = store() else { return };
        let at = std::fs::metadata(&path).ok().map(|m| (m.modified().ok(), m.len()));
        if at != self.at {
            self.held = load();
            self.at = at;
        }
    }

    fn edit_on_disk<T>(&mut self, f: impl FnOnce(&mut BTreeMap<String, Held>) -> T) -> T {
        let _lock = store().and_then(|p| crate::disk::lock_beside(&p).ok());
        self.at = None;
        if store().is_some() {
            self.held = load();
        }
        let out = f(&mut self.held);
        save(&self.held);
        self.reread_if_changed_on_disk();
        out
    }
}

fn store() -> Option<std::path::PathBuf> {
    crate::brand::hosts_said_dir().map(|d| d.join("expired.json"))
}

fn load() -> BTreeMap<String, Held> {
    store().map(|p| crate::disk::read_kept(&p)).unwrap_or_default()
}

fn save(l: &BTreeMap<String, Held>) {
    let Some(path) = store() else { return };
    let kept = match l.is_empty() {
        false => crate::disk::write_whole(&path, &serde_json::to_vec_pretty(l).unwrap_or_default()),
        true => std::fs::remove_file(&path)
            .or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
            .with_context(|| format!("removing {}", path.display())),
    };
    if let Err(e) = kept {
        tracing::warn!(target: "murdock::http", "keeping expired tokens: {e:#}");
    }
}

fn latch() -> MutexGuard<'static, Latch> {
    EXPIRED.lock().unwrap_or_else(|e| e.into_inner())
}

fn mark(connection: &str, said: &str, why: Why) -> bool {
    let first = latch().edit_on_disk(|l| match l.contains_key(connection) {
        true => false,
        false => {
            l.insert(connection.to_string(), Held { said: said.to_string(), why });
            true
        }
    });
    if first {
        tracing::warn!(target: "murdock::http", "{connection}: the host refused the token; no more requests on it until it is updated");
    }
    first
}

pub fn clear(connection: &str) -> bool {
    let cleared = latch().edit_on_disk(|l| l.remove(connection).is_some());
    if cleared {
        tracing::info!(target: "murdock::http", "{connection}: token updated; asking the host again");
    }
    cleared
}

pub fn expired(connection: &str) -> Option<Expired> {
    latch().held.get(connection).map(|h| h.of(connection))
}

pub fn all() -> Vec<Expired> {
    latch().held.iter().map(|(id, h)| h.of(id)).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limited {
    pub connection: String,
    pub until: u64,
}

impl fmt::Display for Limited {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let left = self.until.saturating_sub(now());
        write!(
            f,
            "{}: the host's hourly request limit is reached; asking again in {}",
            self.connection,
            wait(left)
        )
    }
}

impl std::error::Error for Limited {}

fn wait(secs: u64) -> String {
    if secs >= 90 { format!("{} min", secs.div_ceil(60)) } else { format!("{secs} s") }
}

pub const LIMIT_PAUSE: u64 = 5 * 60;

static LIMITED: LazyLock<Mutex<BTreeMap<String, u64>>> = LazyLock::new(Default::default);

fn limits() -> MutexGuard<'static, BTreeMap<String, u64>> {
    LIMITED.lock().unwrap_or_else(|e| e.into_inner())
}

fn limit(connection: &str, secs: u64) {
    let until = now() + secs;
    let mut l = limits();
    if l.get(connection).is_none_or(|&u| u <= now()) {
        tracing::warn!(target: "murdock::http", "{connection}: the host's rate limit is reached; no requests on it for {}", wait(secs));
    }
    let at = l.entry(connection.to_string()).or_insert(0);
    *at = (*at).max(until);
}

pub fn limited(connection: &str) -> Option<u64> {
    let mut l = limits();
    match l.get(connection) {
        Some(&until) if until > now() => Some(until),
        Some(_) => {
            l.remove(connection);
            None
        }
        None => None,
    }
}

pub fn all_limited() -> Vec<(String, u64)> {
    let now = now();
    limits().iter().filter(|(_, u)| **u > now).map(|(k, u)| (k.clone(), *u)).collect()
}

pub fn guard(connection: Option<&str>) -> Result<()> {
    let Some(connection) = connection else { return Ok(()) };
    latch().reread_if_changed_on_disk();
    if let Some(expired) = expired(connection) {
        return Err(expired.into());
    }
    match limited(connection) {
        Some(until) => Err(Limited { connection: connection.to_string(), until }.into()),
        None => Ok(()),
    }
}

pub fn through<T>(connection: Option<&str>, call: impl FnOnce() -> Result<T>) -> Result<T> {
    through_as(connection, None, None, call)
}

fn is_a_403(e: &anyhow::Error) -> bool {
    ErrorKind::of(e) == ErrorKind::Scope && !e.chain().any(|c| c.is::<Expired>())
}

pub fn through_as<T>(
    connection: Option<&str>,
    repo: Option<&str>,
    action: Option<super::access::Action>,
    call: impl FnOnce() -> Result<T>,
) -> Result<T> {
    guard(connection)?;
    let out = call();
    if let (Some(connection), Some(action), Ok(_)) = (connection, action, &out) {
        super::access::worked(connection, repo, action);
    }
    let refusal = match (&out, action) {
        (Err(e), Some(a)) if !a.is_baseline() => super::access::read_refusal(e, a).map(|r| (a, r)),
        _ => None,
    };
    let out = match (out, action) {
        // Shown for this press and kept nowhere. It is no reason to look at the token either.
        (Err(e), Some(a)) if a.lands() && refusal.is_none() && is_a_403(&e) => {
            Err(murdock_http::ActionRefused(format!("{e:#}")).into())
        }
        (out, _) => out,
    };
    if let (Some(connection), Some((action, (required, granted, said)))) = (connection, &refusal) {
        super::access::refused(connection, repo, *action, required.clone(), granted.clone(), said);
    } else if let (Some(connection), Err(e)) = (connection, &out)
        && e.chain().all(|c| c.downcast_ref::<Expired>().is_none())
        && let Some(why) = match (ErrorKind::of(e), action) {
            (ErrorKind::Auth, _) => Some(Why::Refused),
            (ErrorKind::Scope, Some(a)) if a.is_baseline() => Some(Why::Lacks),
            _ => None,
        }
    {
        mark(connection, &format!("{e:#}"), why);
    }
    if let (Some(connection), Err(e)) = (connection, &out)
        && let Some(r) = e.chain().find_map(|c| c.downcast_ref::<murdock_bitbucket::RateLimited>())
    {
        limit(connection, r.retry_after.unwrap_or(LIMIT_PAUSE).max(1));
    }
    out
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn refused() -> anyhow::Error {
        murdock_bitbucket::HttpError { status: 401, url: String::new(), body: "token expired".into() }.into()
    }

    #[test]
    fn the_first_refusal_marks_it_and_nothing_is_asked_after() {
        let asked = Cell::new(0);
        let call = || -> Result<()> {
            asked.set(asked.get() + 1);
            Err(refused())
        };
        assert!(through(Some("exp-a"), call).is_err());
        assert!(expired("exp-a").is_some());
        let again = through(Some("exp-a"), || -> Result<()> {
            asked.set(asked.get() + 1);
            Ok(())
        });
        assert_eq!(asked.get(), 1, "an expired connection is not asked");
        let e = again.unwrap_err();
        assert_eq!(ErrorKind::of(&e), ErrorKind::Auth, "it reads as rejected credentials");
        assert!(!mark("exp-a", "again", Why::Refused), "only the first finding-out tells");
        assert!(clear("exp-a"));
        assert!(through(Some("exp-a"), || Ok(())).is_ok());
    }

    #[test]
    fn a_429_pauses_the_connection_and_nothing_is_asked_until_it_lifts() {
        let asked = Cell::new(0);
        let r = through(Some("lim-a"), || -> Result<()> {
            asked.set(asked.get() + 1);
            Err(murdock_bitbucket::RateLimited { url: "u".into(), retry_after: Some(120) }.into())
        });
        assert!(r.is_err());
        assert!(limited("lim-a").is_some());
        let again = through(Some("lim-a"), || -> Result<()> {
            asked.set(asked.get() + 1);
            Ok(())
        });
        assert_eq!(asked.get(), 1, "a limited connection is not asked");
        let e = again.unwrap_err();
        assert!(e.downcast_ref::<Limited>().is_some());
        assert!(format!("{e}").contains("2 min"), "{e}");
        assert!(limited("lim-b").is_none(), "other connections are not paused");
        limits().insert("lim-a".into(), now() - 1);
        assert!(through(Some("lim-a"), || Ok(())).is_ok(), "it lifts by itself");
    }

    #[test]
    fn a_403_on_one_action_is_kept_against_it_and_does_not_expire_the_token() {
        use crate::forge::access::{self, Action};
        let scope = || -> Result<()> {
            Err(murdock_bitbucket::HttpError { status: 403, url: String::new(), body: "no scope".into() }
                .into())
        };
        assert!(through_as(Some("exp-scope"), None, Some(Action::Approve), scope).is_err());
        assert!(expired("exp-scope").is_none(), "the token is fine; it lacks one thing");
        assert!(access::of("exp-scope").refusals.iter().any(|r| r.action == Action::Approve));
        assert!(through_as(Some("exp-scope"), None, Some(Action::Comment), || Ok(())).is_ok());
        assert!(access::of("exp-scope").worked.contains(&Action::Comment));
        assert!(through(Some("exp-scope"), scope).is_err());
        assert!(expired("exp-scope").is_none());
        assert!(through_as(Some("exp-scope"), None, Some(Action::ReadPrs), scope).is_err());
        let held = expired("exp-scope").unwrap();
        assert_eq!((held.why, held.fix()), (Why::Lacks, "Review permissions"));
        assert_eq!(ErrorKind::of(&guard(Some("exp-scope")).unwrap_err()), ErrorKind::Scope);
        clear("exp-scope");
        access::forget("exp-scope");
    }

    #[test]
    fn other_failures_and_other_connections_are_left_alone() {
        let _ = through(Some("exp-b"), || -> Result<()> { Err(anyhow::anyhow!("timed out")) });
        assert!(expired("exp-b").is_none());
        let _ = through(Some("exp-c"), || -> Result<()> { Err(refused()) });
        assert!(expired("exp-b").is_none() && expired("exp-c").is_some());
        assert!(through(None, || -> Result<()> { Err(refused()) }).is_err());
        assert!(guard(None).is_ok());
    }
}
