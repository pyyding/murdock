//! The repositories a person worked in lately, by the pull requests they opened or reviewed.

use anyhow::{Context, Result, bail};
use serde_json::Value;

use super::bitbucket::Bitbucket;
use super::directory::{self, Silence};
use super::github::GitHub;
use super::gitlab::GitLab;
use super::{PrState, ProviderKind};
use crate::config::{Config, Connection, RepoRef};
use crate::trace::timed;

/// How far back a merged or reviewed pull request still counts.
const DAYS: i64 = 90;

/// One pull request of the person's, or one they were asked to review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Touched {
    pub repo: RepoRef,
    pub mine: bool,
    pub state: PrState,
    /// When it was merged where the host says that, else when it last changed.
    pub at: String,
}

/// What the person did in one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lately {
    pub repo: RepoRef,
    /// How many of theirs are open.
    pub open: usize,
    /// When one of theirs was merged last. On Bitbucket when a merged one last changed.
    pub merged: Option<String>,
    /// When one they review last changed.
    pub reviewed: Option<String>,
}

impl Lately {
    fn last(&self) -> &str {
        self.merged.as_deref().max(self.reviewed.as_deref()).unwrap_or_default()
    }
}

#[derive(Debug, Default, Clone)]
pub struct Answer {
    /// Each with the connection that reads it.
    pub repos: Vec<(String, Lately)>,
    pub silence: Silence,
}

/// One entry for each repository: those with open ones of the person's first, the most first, then by date.
pub fn tally(touched: Vec<Touched>, since: &str) -> Vec<Lately> {
    let mut out: Vec<Lately> = Vec::new();
    for t in touched {
        let open = t.mine && t.state == PrState::Open;
        if !open && (t.at.as_str() < since || (t.mine && t.state != PrState::Merged)) {
            continue;
        }
        let at = match out.iter().position(|l| l.repo.same(&t.repo)) {
            Some(at) => at,
            None => {
                out.push(Lately { repo: t.repo, open: 0, merged: None, reviewed: None });
                out.len() - 1
            }
        };
        let l = &mut out[at];
        match (open, t.mine) {
            (true, _) => l.open += 1,
            (false, true) => l.merged = l.merged.take().max(Some(t.at)),
            (false, false) => l.reviewed = l.reviewed.take().max(Some(t.at)),
        }
    }
    out.sort_by(|a, b| b.open.cmp(&a.open).then_with(|| b.last().cmp(a.last())));
    out
}

pub fn lately(cfg: &Config) -> Answer {
    let since = (chrono::Utc::now() - chrono::Duration::days(DAYS)).to_rfc3339();
    let mut out = Answer::default();
    for (id, got) in directory::each_connection(cfg, "lately", |conn| touched(cfg, conn)) {
        out.silence.heard(&id, got.as_ref().err());
        for l in got.map(|all| tally(all, &since)).unwrap_or_default() {
            if !out.repos.iter().any(|(_, had)| had.repo.same(&l.repo)) {
                out.repos.push((id.clone(), l));
            }
        }
    }
    out
}

fn touched(cfg: &Config, conn: &Connection) -> Result<Vec<Touched>> {
    if let Some(team) = super::fake::team() {
        return team.touched(conn.provider);
    }
    if crate::brand::fake_host() {
        return Ok(Vec::new());
    }
    match conn.provider {
        ProviderKind::Bitbucket => {
            let client = Bitbucket::probe_client(&conn.auth)?;
            let names = directory::bitbucket_workspaces(cfg, conn, &client)?;
            let (mut all, mut refused, asked) = (Vec::new(), None, names.len());
            let answers = directory::at_once(names, |ws| client.touched(ws));
            let mut answered = asked == 0;
            for (ws, got) in answers {
                match got {
                    Ok(some) => {
                        answered = true;
                        all.extend(some);
                    }
                    Err(e) => {
                        tracing::info!(target: "murdock::ui", "{} {ws}: pull requests of yours unread: {e:#}", conn.id());
                        refused = Some(e);
                    }
                }
            }
            match refused {
                Some(e) if !answered => Err(e),
                _ => Ok(all),
            }
        }
        ProviderKind::GitHub => GitHub::probe_client(&conn.auth)?.touched(),
        ProviderKind::GitLab => GitLab::probe_client(&conn.auth)?.touched(),
        kind => bail!("{kind} is not supported yet"),
    }
}

/// The two lists, each asked by itself: one that fails leaves the other.
pub(super) fn both<T: Send>(
    a: impl FnOnce() -> Result<Vec<T>> + Send,
    b: impl FnOnce() -> Result<Vec<T>> + Send,
) -> Result<Vec<T>> {
    let flow = crate::trace::current();
    let (a, b) = std::thread::scope(|s| {
        let b = crate::work::spawn_scoped(s, "directory", move || {
            let _in = flow.map(crate::trace::attach);
            b()
        });
        (timed("lately, opened", a), b.join().unwrap_or_else(|_| bail!("it stopped")))
    });
    match (a, b) {
        (Ok(mut a), Ok(b)) => {
            a.extend(b);
            Ok(a)
        }
        (Ok(one), Err(e)) | (Err(e), Ok(one)) => {
            tracing::info!(target: "murdock::ui", "one of the two lists is unread: {e:#}");
            Ok(one)
        }
        (Err(e), Err(_)) => Err(e),
    }
}

pub(super) fn list(v: &Value) -> Result<&Vec<Value>> {
    v.as_array().context("the list was not an array")
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn at(day: u8) -> String {
        format!("2026-12-{day:02}T10:00:00+00:00")
    }

    fn touched() -> impl Strategy<Value = Touched> {
        let state = prop::sample::select(vec![PrState::Open, PrState::Merged, PrState::Declined]);
        let name = prop::sample::select(vec!["api", "API", "web", "jobs"]);
        (name, any::<bool>(), state, 1u8..28).prop_map(|(name, mine, state, day)| Touched {
            repo: RepoRef {
                provider: Some(ProviderKind::Bitbucket),
                workspace: "acme".into(),
                repo: name.into(),
            },
            mine,
            state,
            at: at(day),
        })
    }

    proptest! {
        /// Each repository stands once, counts exactly the open ones of the person's, and one is left out only
        /// where nothing of theirs is open and nothing merged or reviewed is recent.
        #[test]
        fn each_repository_says_what_was_done_in_it(all in prop::collection::vec(touched(), 0..12), from in 1u8..28) {
            let since = at(from);
            let got = tally(all.clone(), &since);
            for t in &all {
                let of: Vec<&Touched> = all.iter().filter(|o| o.repo.same(&t.repo)).collect();
                let open = of.iter().filter(|o| o.mine && o.state == PrState::Open).count();
                let newest = |mine: bool| {
                    let could = of.iter().filter(|o| o.mine == mine && (!mine || o.state == PrState::Merged));
                    could.map(|o| &o.at).filter(|at| **at >= since).max().cloned()
                };
                let want = (open, newest(true), newest(false));
                let said: Vec<_> = got.iter().filter(|l| l.repo.same(&t.repo)).collect();
                match want {
                    (0, None, None) => prop_assert!(said.is_empty()),
                    _ => {
                        prop_assert_eq!(said.len(), 1);
                        prop_assert_eq!((said[0].open, said[0].merged.clone(), said[0].reviewed.clone()), want);
                    }
                }
            }
            prop_assert!(got.is_sorted_by(|a, b| (a.open, a.last()) >= (b.open, b.last())));
        }
    }
}
