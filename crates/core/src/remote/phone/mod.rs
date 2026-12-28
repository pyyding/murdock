mod act;
mod artifact;
mod branch;
mod code;
mod each;
pub mod once;
mod pictures;
mod read;
mod report;
pub(super) mod routes;
pub mod text;
mod trouble;
pub mod wire;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow};
use serde::de::DeserializeOwned;

use super::contract;
use super::grants::{Grant, Scope};
use super::http::{Request, Response};
use super::server::Owner;
use crate::forge::artifacts::page::Allowed;
use crate::forge::{BaseUnread, ErrorKind, Moved, Unsure, rules::NotKnown};
use crate::session::{LinesChanged, Session};
use crate::stack::MayLand;
use read::Reading;
use trouble::trouble;

const READINGS: usize = 8;

#[derive(Debug)]
pub(super) struct No(u16, String);

impl std::fmt::Display for No {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}

impl std::error::Error for No {}

fn no(status: u16, why: impl Into<String>) -> anyhow::Error {
    anyhow!(No(status, why.into()))
}

fn moved(why: impl Into<String>) -> anyhow::Error {
    no(409, why)
}

#[derive(Default)]
pub struct Phone {
    once: once::Once,
    readings: Mutex<Vec<Arc<Reading>>>,
    writing: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    lists: Arc<read::Lists>,
}

fn check_branch(branch: Option<&str>) -> Result<()> {
    if branch.is_some_and(|b| b.is_empty() || b.starts_with('-')) {
        return Err(no(400, "a branch needs a name that does not start with a dash"));
    }
    Ok(())
}

/// Reads the page of `id` as the phone's is, for a test of what that asks the host.
#[cfg(test)]
pub(crate) fn reads_page(s: &crate::session::Session, id: u64) -> bool {
    read::Reading::load(s, &Which::Pr(id)).is_ok()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Which {
    Pr(u64),
    Branch(String),
    Commit(String),
}

impl Which {
    fn named(pr: Option<u64>, branch: Option<String>) -> Result<Which> {
        match (pr, branch) {
            (Some(n), _) => Ok(Which::Pr(n)),
            (None, Some(b)) => Ok(Which::Branch(b)),
            _ => Err(no(400, "which change? pr or branch")),
        }
    }
}

pub const PICTURE: &str = "/v1/picture";

impl Phone {
    pub fn kept_in(dir: &std::path::Path) -> Self {
        Phone {
            once: once::Once::kept_in(dir.join("phone-writes")),
            lists: Arc::new(read::Lists::kept_in(dir.join("phone-lists"))),
            ..Phone::default()
        }
    }

    pub fn warm(&self, owner: &dyn Owner) {
        if let Ok(all) = opened(owner, false) {
            read::home(&self.lists, &all, "", false, false);
        }
    }

    pub fn serves(method: &str, path: &str) -> bool {
        routes::ROUTES.contains(&(method, path)) || (method, path) == ("GET", PICTURE)
    }

    pub fn answer(
        &self,
        owner: &dyn Owner,
        machine: &str,
        grant: &Grant,
        r: &Request,
        path: &str,
    ) -> Response {
        let out = match r.method.as_str() {
            "GET" => self.read(owner, machine, grant, r, path),
            _ if !grant.scope.allows(Scope::Act) => {
                Err(no(403, "this phone can only read; pair it again with --act to let it write"))
            }
            _ => Ok(self.write(owner, machine, grant, r, path)),
        };
        out.unwrap_or_else(|e| refused(path, &e))
    }

    fn read(
        &self,
        owner: &dyn Owner,
        machine: &str,
        grant: &Grant,
        r: &Request,
        path: &str,
    ) -> Result<Response> {
        check_branch(r.param("branch").as_deref())?;
        let can_act = grant.scope.allows(Scope::Act);
        let need = |k: &str| {
            debug_assert!(
                routes::asks(path).split(' ').any(|a| a == k),
                "{path}: `routes` does not say {k} is needed"
            );
            r.param(k).ok_or_else(|| no(400, format!("which {k}?")))
        };
        let may = |k: &str| {
            debug_assert!(
                routes::asks(path).split(' ').any(|a| a.trim_end_matches('?') == k),
                "{path}: no {k}"
            );
            r.param(k)
        };
        if path == "/v1/home" {
            let fresh = may("fresh").is_some();
            let (mut home, refused) =
                read::home(&self.lists, &opened(owner, fresh)?, machine, can_act, fresh);
            if refused && fresh && owner.reopen() {
                (home, _) = read::home(&self.lists, &opened(owner, false)?, machine, can_act, false);
            }
            return Ok(Response::json(200, &home));
        }
        if path == "/v1/find" {
            let q = need("q")?;
            let mut all = opened(owner, false)?;
            if let Some((repo, pr)) = crate::forge::url::parse_pr_url(&q) {
                return Ok(Response::json(200, &read::linked(&all, &q, &repo, pr)));
            }
            let filter = crate::forge::filter::Filter::parse(&q);
            if let Some(repo) = r.param("repo") {
                all.retain(|s| read::id_of(s) == repo);
            } else if let Some(one) = r.param("connection") {
                all.retain(|s| read::connection_of(s).unwrap_or_default() == one);
            }
            return Ok(Response::json(200, &read::find(&all, &filter)));
        }
        if path == PICTURE {
            let session = session(owner, &r.param("repo").unwrap_or_default())?;
            let reading = self.held(&session, &which(r)?, None)?;
            let (file, mime) = pictures::find(&session, &reading, &r.param("key").unwrap_or_default())?;
            return Ok(Response::file(file, mime, r.range));
        }
        let session = session(owner, &need("repo")?)?;
        if path == "/v1/members" {
            return Ok(Response::json(200, &read::members(&session)?));
        }
        if path == "/v1/branches" {
            return Ok(Response::json(200, &branch::list(&session, can_act)?));
        }
        if path == "/v1/moves" {
            return Ok(Response::json(200, &read::moves(&session, &need("key")?)?));
        }
        if path == "/v1/plan" {
            let op = serde_json::from_value(serde_json::Value::String(need("op")?))
                .map_err(|_| no(400, contract::mismatch(machine)))?;
            if op == wire::OpKind::Merge && may("head").is_none() {
                return Err(no(400, "a merge is planned on the commit that was read"));
            }
            let number = may("pr").map(|n| n.parse().map_err(|_| no(400, "pr is a number"))).transpose()?;
            return Ok(Response::json(
                200,
                &act::plan(
                    &session,
                    (&need("branch")?, number),
                    op,
                    may("head").as_deref(),
                    may("how").as_deref(),
                )?
                .view,
            ));
        }
        let which = which(r)?;
        let rev = if path == "/v1/file" { Some(need("rev")?) } else { None };
        let reading = match path {
            "/v1/change" => self.load(&session, &which)?,
            _ => self.held(&session, &which, rev.as_deref())?,
        };
        Ok(match path {
            "/v1/change" => Response::json(200, &read::change(&session, &reading, can_act)),
            "/v1/file" => Response::json(200, &read::file(&session, &reading, &need("path")?)?),
            "/v1/tree" => {
                let dir = may("dir").unwrap_or_default();
                Response::json(200, &code::tree(&session, &reading, &dir, may("find").as_deref())?)
            }
            "/v1/source" => Response::json(200, &code::source(&session, &reading, &need("path")?)?),
            "/v1/blame" => {
                let no = |k: &str| may(k).and_then(|n| n.parse().ok());
                Response::json(200, &code::blame(&session, &reading, &need("path")?, no("line"), no("old"))?)
            }
            "/v1/peek" => {
                let line = may("line").and_then(|n| n.parse().ok());
                Response::json(200, &code::peek(&session, &reading, &need("name")?, &need("from")?, line)?)
            }
            "/v1/shown" => Response::json(200, &pictures::shown(&session, &reading, &need("key")?)?),
            "/v1/artifact" => {
                let to = Allowed { scripts: false, remote: may("remote").is_some() };
                Response::json(200, &artifact::read(&session, &reading, &need("key")?, to)?)
            }
            "/v1/build" => Response::json(200, &read::build(&session, &reading, &need("build")?)?),
            _ => Response::json(200, &read::build_log(&session, &reading, &need("build")?, &need("step")?)?),
        })
    }

    fn write(&self, owner: &dyn Owner, machine: &str, grant: &Grant, r: &Request, path: &str) -> Response {
        fn run<Q: DeserializeOwned, A: serde::Serialize>(
            machine: &str,
            r: &Request,
            then: impl FnOnce(Q) -> Result<A>,
        ) -> Result<Response> {
            let q = serde_json::from_slice(&r.body).map_err(|e| {
                tracing::warn!(target: "murdock::remote", "{}: cannot read what was sent: {e}", r.path);
                no(400, contract::mismatch(machine))
            })?;
            Ok(Response::json(200, &then(q)?))
        }
        #[derive(serde::Serialize)]
        #[serde(untagged)]
        enum Wrote {
            Sent(wire::CommentRow),
            Kept(wire::Done),
        }
        #[derive(serde::Deserialize)]
        struct Named {
            key: String,
            repo: String,
            branch: Option<String>,
        }
        let body = [path.as_bytes(), b"\0", &r.body].concat();
        if path == "/v1/report" {
            let Ok(q) = serde_json::from_slice::<wire::ReportRequest>(&r.body) else {
                return Response::error(400, &contract::mismatch(machine));
            };
            let key = q.key.clone();
            let scrub = || {
                let dir = crate::remote::default_dir()?;
                owner.sessions(false).first().map(|s| crate::reports::Scrub::of(&s.config, &dir))
            };
            return self.once.run(&grant.id, &key, &body, || match report::take(q, scrub()) {
                Ok(done) => Response::json(200, &done),
                Err(e) => refused(path, &e),
            });
        }
        let Ok(named) = serde_json::from_slice::<Named>(&r.body) else {
            return Response::error(400, "a write names its key and its repo");
        };
        self.once.run(&grant.id, &named.key, &body, || {
            let out = (|| {
                check_branch(named.branch.as_deref())?;
                let session = session(owner, &named.repo)?;
                let repo = read::id_of(&session);
                let turn = {
                    let mut all = self.writing.lock().unwrap_or_else(|e| e.into_inner());
                    all.entry(repo.clone()).or_default().clone()
                };
                let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
                let s = session.as_ref();
                if path == "/v1/viewed" {
                    return run(machine, r, |q: wire::ViewedRequest| {
                        let which = Which::named(q.pr, q.branch)?;
                        read::mark_viewed(s, &*self.held(&session, &which, Some(&q.rev))?, &q.path, q.on)
                    });
                }
                let out = match path {
                    "/v1/act" => run(machine, r, |q: wire::ActRequest| {
                        let pr = q.pr.or_else(|| read::pr_of(s, &q.branch));
                        let did = act::act(s, q);
                        // A push goes through git, so what is kept of the host heard nothing, also where it stopped.
                        s.forge.forget_list();
                        pr.into_iter().for_each(|pr| s.forge.invalidate_pr(pr));
                        let (answer, merged) = did?;
                        self.lists.merged(&repo, &merged);
                        Ok(answer)
                    }),
                    "/v1/edit" => run(machine, r, |q| act::edit(s, q)),
                    "/v1/verdict" => run(machine, r, |q: wire::VerdictRequest| {
                        let (pr, verdict) = (q.pr, q.verdict);
                        let done = act::verdict(s, q)?;
                        if done.verdict_left.is_none() {
                            self.lists.answered(&repo, pr, verdict);
                        }
                        Ok(done)
                    }),
                    "/v1/resolve" => run(machine, r, |q| act::resolve(s, q)),
                    "/v1/asset/add" => run(machine, r, |q: wire::AssetRequest| {
                        let which = Which::named(q.pr, q.branch.clone())?;
                        pictures::add(s, &*self.held(&session, &which, None)?, q)
                    }),
                    "/v1/asset/remove" => run(machine, r, |q: wire::AssetGone| {
                        let which = Which::named(q.pr, q.branch)?;
                        pictures::remove(s, &*self.held(&session, &which, None)?, &q.asset)
                    }),
                    "/v1/build/rerun" => run(machine, r, |q| act::rerun(s, q)),
                    "/v1/review/edit" => run(machine, r, |q| act::review_edit(s, q)),
                    "/v1/review/move" => run(machine, r, |q: wire::MoveRequest| {
                        let reading = self.held(&session, &Which::Pr(q.pr), Some(&q.rev))?;
                        act::review_move(s, q, &reading)
                    }),
                    "/v1/review/send" => run(machine, r, |q| act::review_send(s, q)),
                    _ => run(machine, r, |q: wire::CommentRequest| {
                        let reading = match &q.at {
                            Some(_) if q.rev.is_none() => {
                                return Err(no(400, "a comment on a line names the lines it was read on"));
                            }
                            Some(_) => Some(self.held(&session, &Which::Pr(q.pr), q.rev.as_deref())?),
                            None => None,
                        };
                        if path == "/v1/review/add" {
                            return act::review_add(s, q, reading.as_deref()).map(Wrote::Kept);
                        }
                        act::comment(s, q, reading.as_deref()).map(Wrote::Sent)
                    }),
                };
                self.forget(&repo);
                self.lists.written(&repo);
                owner.changed("phone");
                out
            })();
            out.unwrap_or_else(|e| match e.downcast_ref::<No>() {
                None if may_have_gone(&e) => {
                    tracing::warn!(target: "murdock::remote", "{path}: {e:#}");
                    Response::unsure(&trouble(&e))
                }
                _ => refused(path, &e),
            })
        })
    }

    fn load(&self, session: &Arc<Session>, which: &Which) -> Result<Arc<Reading>> {
        let new = Arc::new(Reading::load(session, which)?);
        let mut all = self.readings.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|x| !x.is(&new.repo, which));
        all.insert(0, new.clone());
        all.truncate(READINGS);
        Ok(new)
    }

    fn held(&self, session: &Arc<Session>, which: &Which, rev: Option<&str>) -> Result<Arc<Reading>> {
        let repo = read::id_of(session);
        let kept = {
            let all = self.readings.lock().unwrap_or_else(|e| e.into_inner());
            all.iter().find(|x| x.is(&repo, which)).cloned()
        };
        let reading = match kept {
            Some(x) => x,
            None => self.load(session, which)?,
        };
        match rev {
            Some(rev) if rev != reading.rev => Err(moved("the change has moved on since you opened it")),
            _ => Ok(reading),
        }
    }

    fn forget(&self, repo: &str) {
        self.readings.lock().unwrap_or_else(|e| e.into_inner()).retain(|x| x.repo != repo);
    }
}

/// Whether the host, or origin, may have taken a write that ended so. The phone never hears that as refused.
fn may_have_gone(e: &anyhow::Error) -> bool {
    e.is::<Unsure>() || e.is::<NotKnown>() || e.is::<MayLand>() || ErrorKind::lost(e)
}

fn refused(path: &str, e: &anyhow::Error) -> Response {
    if let Some(moved) = e.downcast_ref::<Moved>() {
        return Response::error(409, &moved.to_string());
    }
    if let Some(changed) = e.downcast_ref::<LinesChanged>() {
        return Response::error(409, &changed.to_string());
    }
    if let Some(unread) = e.downcast_ref::<BaseUnread>() {
        return Response::error(409, &unread.to_string());
    }
    match e.downcast_ref::<No>() {
        Some(No(status, why)) => Response::error(*status, why),
        None => {
            tracing::warn!(target: "murdock::remote", "{path}: {e:#}");
            Response::error(500, &trouble(e))
        }
    }
}

fn opened(owner: &dyn Owner, fresh: bool) -> Result<Vec<Arc<Session>>> {
    let all = owner.sessions(fresh);
    match owner.unopened() {
        Some(why) if all.is_empty() => Err(no(500, why)),
        _ => Ok(all),
    }
}

fn session(owner: &dyn Owner, repo: &str) -> Result<Arc<Session>> {
    crate::remote::the_one(opened(owner, false)?, repo, |s| (read::connection_of(s), read::plain_id(s)))
        .map_err(|(status, why)| no(status, why))
}

fn which(r: &Request) -> Result<Which> {
    if let Some(c) = r.param("commit") {
        return match (4..=64).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_hexdigit()) {
            true => Ok(Which::Commit(c.to_lowercase())),
            false => Err(no(400, "a commit is named by its hash")),
        };
    }
    let pr =
        r.param("pr").map(|n| n.parse().map_err(|_| no(400, "a pull request is a number"))).transpose()?;
    Which::named(pr, r.param("branch"))
}
