use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

pub use crate::now;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum Scope {
    Read,
    Act,
}

impl Scope {
    pub fn allows(self, need: Scope) -> bool {
        self >= need
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Code {
    pub hash: String,
    pub scope: Scope,
    pub expires: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub id: String,
    pub client_name: String,
    pub scope: Scope,
    pub hash: String,
    pub created: u64,
    #[serde(default)]
    pub last_used: Option<u64>,
    #[serde(default)]
    pub revoked: Option<u64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    codes: Vec<Code>,
    #[serde(default)]
    grants: Vec<Grant>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Unauthenticated,
    Revoked,
    Scope {
        have: Scope,
        need: Scope,
    },
    /// The grants file cannot be read: the server's fault, not the caller's token. Why, with the
    /// file, goes to the log alone (`logged`): the caller is not known to be anyone.
    Unreadable(String),
}

impl Refusal {
    pub fn status(&self) -> u16 {
        match self {
            Refusal::Unauthenticated => 401,
            Refusal::Unreadable(_) => 500,
            Refusal::Revoked | Refusal::Scope { .. } => 403,
        }
    }

    /// What the server's log says of it: the answer, and for its own fault the reason too.
    pub fn logged(&self) -> String {
        match self {
            Refusal::Unreadable(why) => format!("{self} ({why})"),
            _ => self.to_string(),
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Unauthenticated => write!(f, "no valid token"),
            Refusal::Revoked => write!(f, "this token was revoked"),
            Refusal::Scope { have, need } => write!(f, "this token may {have:?} but not {need:?}"),
            Refusal::Unreadable(_) => write!(f, "this machine cannot read its paired devices; see its log"),
        }
    }
}

pub struct Grants {
    path: PathBuf,
}

struct Held {
    file: File,
    path: PathBuf,
    _lock: std::fs::File,
}

impl Held {
    fn save(&self) -> Result<()> {
        super::write_private(&self.path, &serde_json::to_string_pretty(&self.file)?)
    }
}

impl Grants {
    pub fn at(dir: &Path) -> Self {
        Grants { path: dir.join("grants.json") }
    }

    fn read(&self) -> Result<File> {
        Ok(super::read_json(&self.path)?.unwrap_or_default())
    }

    fn hold(&self) -> Result<Held> {
        let lock = crate::disk::lock_beside(&self.path)?;
        Ok(Held { file: self.read()?, path: self.path.clone(), _lock: lock })
    }

    pub fn issue_code(&self, scope: Scope, ttl_secs: u64, now: u64) -> Result<String> {
        let code = super::secret("ggp_");
        let mut held = self.hold()?;
        let f = &mut held.file;
        f.codes.retain(|c| c.expires > now);
        f.codes.push(Code { hash: super::hash(&code), scope, expires: now + ttl_secs });
        held.save()?;
        Ok(code)
    }

    pub fn redeem(&self, code: &str, client_name: &str, now: u64) -> Result<(String, Grant)> {
        let mut held = self.hold()?;
        let f = &mut held.file;
        let h = super::hash(code);
        let Some(at) = f.codes.iter().position(|c| c.hash == h) else {
            bail!("unknown or used pairing code");
        };
        let c = f.codes.remove(at);
        if c.expires <= now {
            held.save()?;
            bail!("the pairing code expired");
        }
        let token = super::secret("ggt_");
        let g = Grant {
            id: uuid::Uuid::new_v4().simple().to_string()[..8].to_string(),
            client_name: client_name.to_string(),
            scope: c.scope,
            hash: super::hash(&token),
            created: now,
            last_used: None,
            revoked: None,
        };
        f.grants.push(g.clone());
        held.save()?;
        Ok((token, g))
    }

    pub fn check(&self, token: Option<&str>, need: Scope, now: u64) -> Result<Grant, Refusal> {
        let token = token.filter(|t| !t.is_empty()).ok_or(Refusal::Unauthenticated)?;
        let mut held = self.hold().map_err(|e| Refusal::Unreadable(format!("{e:#}")))?;
        let f = &mut held.file;
        let h = super::hash(token);
        let g = f.grants.iter_mut().find(|g| g.hash == h).ok_or(Refusal::Unauthenticated)?;
        if g.revoked.is_some() {
            return Err(Refusal::Revoked);
        }
        if !g.scope.allows(need) {
            return Err(Refusal::Scope { have: g.scope, need });
        }
        g.last_used = Some(now);
        let out = g.clone();
        held.save().ok();
        Ok(out)
    }

    pub fn list(&self) -> Result<Vec<Grant>> {
        Ok(self.read()?.grants)
    }

    pub fn revoke(&self, who: &str, now: u64) -> Result<Grant> {
        let mut held = self.hold()?;
        let f = &mut held.file;
        let live = |g: &Grant| g.revoked.is_none() && (g.id == who || g.client_name == who);
        let hits: Vec<usize> = (0..f.grants.len()).filter(|&i| live(&f.grants[i])).collect();
        let at = match hits[..] {
            [at] => at,
            [] => bail!("no live grant `{who}`; `machines list` shows them"),
            _ => bail!("more than one grant is `{who}`; revoke by id"),
        };
        f.grants[at].revoked = Some(now);
        let g = f.grants[at].clone();
        held.save()?;
        Ok(g)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_revoke_is_never_undone_by_a_request_in_flight() {
        let dir = tempfile::tempdir().unwrap();
        let g = Grants::at(dir.path());
        let code = g.issue_code(Scope::Act, 600, 1000).unwrap();
        let (token, grant) = g.redeem(&code, "laptop", 1001).unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let checkers: Vec<_> = (0..4)
            .map(|_| {
                let (path, token, stop) = (dir.path().to_path_buf(), token.clone(), stop.clone());
                crate::work::spawn("grants", move || {
                    while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                        let _ = Grants::at(&path).check(Some(&token), Scope::Read, 1002);
                    }
                })
            })
            .collect();
        std::thread::sleep(std::time::Duration::from_millis(20));
        g.revoke(&grant.id, 1003).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        for c in checkers {
            c.join().unwrap();
        }
        assert_eq!(g.check(Some(&token), Scope::Read, 1004), Err(Refusal::Revoked));
        assert!(g.list().unwrap()[0].revoked.is_some());
    }

    #[test]
    fn a_code_pairs_once_with_its_scope_and_only_hashes_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let g = Grants::at(dir.path());
        let code = g.issue_code(Scope::Read, 600, 1000).unwrap();
        let (token, grant) = g.redeem(&code, "laptop", 1001).unwrap();
        assert_eq!(grant.scope, Scope::Read);
        assert!(g.redeem(&code, "laptop", 1002).is_err(), "a code is one-time");
        let file = std::fs::read_to_string(dir.path().join("grants.json")).unwrap();
        assert!(!file.contains(&token) && !file.contains(&code), "secrets are stored hashed");
        assert_eq!(g.check(Some(&token), Scope::Read, 1003).unwrap().id, grant.id);
        assert_eq!(
            g.check(Some(&token), Scope::Act, 1003),
            Err(Refusal::Scope { have: Scope::Read, need: Scope::Act })
        );
    }

    #[test]
    fn a_grants_file_it_cannot_read_is_its_own_fault_and_named() {
        let dir = tempfile::tempdir().unwrap();
        let g = Grants::at(dir.path());
        let code = g.issue_code(Scope::Act, 600, 1).unwrap();
        let (token, _) = g.redeem(&code, "laptop", 2).unwrap();
        let path = dir.path().join("grants.json");
        let text = std::fs::read_to_string(&path).unwrap().replace("\"act\"", "\"run\"");
        std::fs::write(&path, text).unwrap();
        let refused = g.check(Some(&token), Scope::Read, 3).unwrap_err();
        assert_eq!(refused.status(), 500, "not a 401 that tells the phone to pair again");
        let file = path.display().to_string();
        assert!(!refused.to_string().contains(&file), "the caller is told nothing of the file: {refused}");
        assert!(refused.logged().contains(&file), "the log names it: {}", refused.logged());
    }

    #[test]
    fn an_expired_code_does_not_pair() {
        let dir = tempfile::tempdir().unwrap();
        let g = Grants::at(dir.path());
        let code = g.issue_code(Scope::Act, 60, 1000).unwrap();
        assert!(g.redeem(&code, "x", 1060).is_err());
    }

    #[test]
    fn unknown_missing_and_revoked_tokens_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let g = Grants::at(dir.path());
        assert_eq!(g.check(None, Scope::Read, 1), Err(Refusal::Unauthenticated));
        assert_eq!(g.check(Some("ggt_nope"), Scope::Read, 1), Err(Refusal::Unauthenticated));
        let code = g.issue_code(Scope::Act, 600, 1).unwrap();
        let (token, grant) = g.redeem(&code, "laptop", 2).unwrap();
        assert!(g.check(Some(&token), Scope::Act, 3).is_ok());
        g.revoke(&grant.id, 4).unwrap();
        assert_eq!(g.check(Some(&token), Scope::Read, 5), Err(Refusal::Revoked));
        assert!(g.revoke("laptop", 6).is_err(), "nothing live left to revoke");
    }
}
