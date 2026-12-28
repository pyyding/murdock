use crate::forge::{ErrorKind, Forge, ProviderKind, kept::Away};
use anyhow::{Result, bail};

pub type Down = Option<HostDown>;

#[derive(Debug, Clone, PartialEq)]
pub struct HostDown {
    pub said: String,
    pub kind: ErrorKind,
    /// When what is shown instead was read, in Unix seconds. None: only git was read.
    pub read_at: Option<u64>,
}

impl HostDown {
    /// What is shown while it does not answer, for the log.
    pub fn shows(&self) -> &'static str {
        if self.read_at.is_some() { "what was last read" } else { "only local branches" }
    }
}

/// What `read` says of the host, or of what it last said and git where it does not answer or refuses the token.
pub fn git_alone<T>(forge: &dyn Forge, read: impl Fn(&dyn Forge) -> Result<T>) -> Result<(T, Down)> {
    let e = match read(forge) {
        Ok(v) => return Ok((v, None)),
        Err(e) => e,
    };
    let kind = ErrorKind::of(&e);
    if forge.kind() == ProviderKind::Local {
        return Err(e);
    }
    let away = Away::of(forge);
    match read(&away) {
        Ok(v) => {
            tracing::warn!(target: "murdock::ui", "the host did not answer; read from git and what was kept: {e:#}");
            Ok((v, Some(HostDown { said: format!("{e:#}"), kind, read_at: away.read_at() })))
        }
        Err(_) => Err(e),
    }
}

pub(super) fn joined<T>(what: &str, id: u64, t: std::thread::ScopedJoinHandle<'_, Result<T>>) -> Result<T> {
    t.join().unwrap_or_else(|_| bail!("{what} #{id}: the read panicked"))
}
