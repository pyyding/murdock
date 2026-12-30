use std::path::PathBuf;

use anyhow::{Context, Result, bail};

use super::ProviderKind;
use super::bitbucket::Bitbucket;
use super::github::GitHub;
use super::gitlab::GitLab;
use crate::brand::fake_host;
use crate::config::{Config, Connection, NoConnection, PickedRepo, RepoRef};
use crate::git::{Checkout, Git};
use crate::trace::{Flow, timed};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoSummary {
    pub repo: RepoRef,
    pub name: String,
    pub ssh_url: Option<String>,
    pub https_url: Option<String>,
    pub avatar: Option<String>,
    /// When its host says it last changed.
    pub changed: Option<String>,
}

impl RepoSummary {
    /// One of which only the name is known.
    pub fn of(repo: RepoRef) -> Self {
        RepoSummary {
            name: repo.repo.clone(),
            repo,
            ssh_url: None,
            https_url: None,
            avatar: None,
            changed: None,
        }
    }

    pub fn clone_url(&self) -> Option<&str> {
        self.ssh_url.as_deref().or(self.https_url.as_deref())
    }
}

pub fn workspaces(conn: &Connection) -> Result<Vec<String>> {
    if fake_host() {
        return Ok(vec!["acme".into()]);
    }
    let kind = conn.provider;
    match kind {
        ProviderKind::Bitbucket => Bitbucket::probe_client(&conn.auth)?.workspaces(),
        ProviderKind::GitHub => GitHub::probe_client(&conn.auth)?.workspaces(),
        ProviderKind::GitLab => GitLab::probe_client(&conn.auth)?.workspaces(),
        ProviderKind::Local => bail!("{kind} is not supported yet"),
    }
}

pub fn repositories(conn: &Connection, workspace: &str) -> Result<Vec<RepoSummary>> {
    let kind = conn.provider;
    if fake_host() {
        return Ok(["widgets", "gadgets"].iter().map(|slug| sample(kind, workspace, slug)).collect());
    }
    match kind {
        ProviderKind::Bitbucket => Bitbucket::probe_client(&conn.auth)?.repositories(workspace),
        ProviderKind::GitHub => GitHub::probe_client(&conn.auth)?.repositories(workspace),
        ProviderKind::GitLab => GitLab::probe_client(&conn.auth)?.repositories(workspace),
        ProviderKind::Local => bail!("{kind} is not supported yet"),
    }
}

pub fn find(conn: &Connection, repo: &RepoRef) -> Result<RepoSummary> {
    let (ws, slug) = (&repo.workspace, &repo.repo);
    if let Some(team) = super::fake::team() {
        return team.found(conn.provider, repo);
    }
    if fake_host() {
        return Ok(sample(conn.provider, ws, slug));
    }
    match conn.provider {
        ProviderKind::Bitbucket => Bitbucket::probe_client(&conn.auth)?.repository(ws, slug),
        ProviderKind::GitHub => GitHub::probe_client(&conn.auth)?.repository(ws, slug),
        ProviderKind::GitLab => GitLab::probe_client(&conn.auth)?.repository(ws, slug),
        kind => bail!("{kind} is not supported yet"),
    }
    .with_context(|| format!("{} cannot read {}", conn.id(), repo.full_name()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub provider: Option<ProviderKind>,
    pub workspace: Option<String>,
    pub repo: String,
}

impl Asked {
    pub fn parse(text: &str) -> Result<Asked> {
        let said = text.trim();
        let of = |provider, name: &str| {
            let name = name.strip_suffix(".git").unwrap_or(name);
            let (workspace, repo) = match name.rsplit_once('/') {
                Some((ws, repo)) => (Some(ws.to_string()), repo),
                None => (None, name),
            };
            let whole = !repo.is_empty() && workspace.as_deref() != Some("");
            whole.then(|| Asked { provider, workspace, repo: repo.to_string() })
        };
        let kind = |p: &str| ProviderKind::ALL.into_iter().find(|k| k.to_string().eq_ignore_ascii_case(p));
        let asked = match said.split_once(':') {
            Some((p, name)) if let Some(k) = kind(p) => of(Some(k), name),
            Some(_) => crate::git::parse_remote(said).filter(|r| r.provider.is_some()).map(|r| Asked {
                provider: r.provider,
                workspace: Some(r.workspace),
                repo: r.repo,
            }),
            None => of(None, said),
        };
        asked.with_context(|| {
            format!("`{said}` is not a repository: write NAME, WORKSPACE/NAME or its clone address")
        })
    }

    pub fn is(&self, r: &RepoRef) -> bool {
        self.repo.eq_ignore_ascii_case(&r.repo)
            && self.provider.is_none_or(|p| r.provider.is_none_or(|q| p == q))
            && self.workspace.as_ref().is_none_or(|w| w.eq_ignore_ascii_case(r.workspace_label()))
    }
}

pub fn whole<'a>(repo: &RepoRef, among: impl Iterator<Item = &'a RepoRef>) -> String {
    let name = repo.full_name();
    let twins = among.filter(|r| r.full_name().eq_ignore_ascii_case(&name)).count();
    match repo.provider {
        Some(p) if twins > 1 && !repo.is_local() => format!("{p}:{name}"),
        _ => name,
    }
}

#[derive(Debug)]
pub enum Meant {
    One(String, RepoSummary),
    /// Each of these accounts reads it, and nothing says which one is to.
    Which(Vec<String>, RepoSummary),
    Several {
        of: Vec<RepoSummary>,
        cut: bool,
    },
    None {
        near: Vec<RepoSummary>,
        errors: Vec<String>,
    },
}

pub fn meant(cfg: &Config, asked: &Asked, connection: Option<&str>) -> Meant {
    let connection = match bound(cfg, asked, connection) {
        Ok(bound) => connection.map(str::to_string).or(bound),
        Err(unreadable) => return Meant::None { near: Vec::new(), errors: vec![unreadable] },
    };
    let connection = connection.as_deref();
    let Some(workspace) = &asked.workspace else {
        let mut only = cfg.clone();
        only.env_tokens.clear();
        only.connections = could(cfg, asked, connection);
        let hit = among(search(&only, &asked.repo), asked);
        if let Meant::One(_, r) | Meant::Which(_, r) = &hit
            && only.connections.iter().filter(|c| Some(c.provider) == r.repo.provider).count() > 1
        {
            let whole = Asked {
                provider: r.repo.provider,
                workspace: Some(r.repo.workspace.clone()),
                repo: r.repo.repo.clone(),
            };
            if let Ok(bound) = bound(cfg, &whole, connection)
                && let one @ (Meant::One(..) | Meant::Which(..)) =
                    in_workspace(cfg, &whole, &r.repo.workspace, connection.or(bound.as_deref()))
            {
                return one;
            }
        }
        return hit;
    };
    in_workspace(cfg, asked, workspace, connection)
}

/// A repository already added is read through its own connection, or says why it cannot be read.
fn bound(cfg: &Config, asked: &Asked, connection: Option<&str>) -> Result<Option<String>, String> {
    if connection.is_some() {
        return Ok(None);
    }
    match &cfg.repos.iter().filter(|p| asked.is(&p.repo)).collect::<Vec<_>>()[..] {
        [one] => match cfg.connection_of(&one.repo) {
            Ok(c) => Ok(Some(c.id())),
            Err(e @ NoConnection::Unusable(..)) => Err(e.says(&one.repo)),
            Err(_) => Ok(None),
        },
        _ => Ok(None),
    }
}

/// The connections `asked` may be on.
fn could(cfg: &Config, asked: &Asked, connection: Option<&str>) -> Vec<Connection> {
    let mut could = cfg.connections();
    could.retain(|c| {
        connection.is_none_or(|id| c.id() == id) && asked.provider.is_none_or(|p| p == c.provider)
    });
    could
}

/// `asked`, named in `workspace`: the connection it belongs to where that one reads it, else the only one that does.
fn in_workspace(cfg: &Config, asked: &Asked, workspace: &str, connection: Option<&str>) -> Meant {
    let could = could(cfg, asked, connection);
    let repo = |c: &Connection| RepoRef {
        provider: Some(c.provider),
        workspace: workspace.to_string(),
        repo: asked.repo.clone(),
    };
    whose_is_it(cfg, named(&could, |c| find(c, &repo(c))))
}

fn whose_is_it(cfg: &Config, meant: Meant) -> Meant {
    match meant {
        Meant::Which(ids, r) => match cfg.binding(&r.repo, None).map(|c| c.id()) {
            Ok(id) if ids.contains(&id) => Meant::One(id, r),
            _ => Meant::Which(ids, r),
        },
        meant => meant,
    }
}

fn named(could: &[Connection], find: impl Fn(&Connection) -> Result<RepoSummary>) -> Meant {
    let (mut found, mut errors): (Vec<(Vec<String>, RepoSummary)>, _) = (Vec::new(), Vec::new());
    for conn in could {
        match find(conn) {
            Ok(r) => match found.iter_mut().find(|(_, had)| had.repo.same(&r.repo)) {
                Some((ids, _)) => ids.push(conn.id()),
                None => found.push((vec![conn.id()], r)),
            },
            Err(e) => errors.push(format!("{e:#}")),
        }
    }
    match found.len() {
        0 => Meant::None { near: Vec::new(), errors },
        1 => found.pop().map(one).expect("one"),
        _ => Meant::Several { of: found.into_iter().map(|(_, r)| r).collect(), cut: false },
    }
}

fn one((mut ids, r): (Vec<String>, RepoSummary)) -> Meant {
    match ids.len() {
        1 => Meant::One(ids.remove(0), r),
        _ => Meant::Which(ids, r),
    }
}

fn among(found: Found, asked: &Asked) -> Meant {
    let cut = found.more || !found.errors.is_empty();
    let (mut exact, near): (Vec<_>, Vec<_>) = found.repos.into_iter().partition(|(_, r)| asked.is(&r.repo));
    match exact.len() {
        0 => Meant::None { near: near.into_iter().map(|(_, r)| r).collect(), errors: found.errors },
        1 if !cut => exact.pop().map(one).expect("one"),
        _ => Meant::Several { of: exact.into_iter().map(|(_, r)| r).collect(), cut },
    }
}

pub const SEARCH_ROWS: usize = 30;

#[derive(Debug, Default, Clone)]
pub struct Found {
    /// Each with the accounts that read it: more than one where nothing says which is to.
    pub repos: Vec<(Vec<String>, RepoSummary)>,
    pub more: bool,
    pub errors: Vec<String>,
    pub silence: Silence,
}

/// Why no host answered, where none did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Silence {
    #[default]
    Unasked,
    Answered,
    Failed(super::ErrorKind),
}

impl Silence {
    pub(super) fn heard(&mut self, who: &str, failed: Option<&anyhow::Error>) {
        if let Some(e) = failed {
            tracing::info!(target: "murdock::ui", "{who} did not answer: {e:#}");
        }
        *self = match (failed, *self) {
            (_, Silence::Answered) | (None, _) => Silence::Answered,
            (Some(e), _) => Silence::Failed(super::ErrorKind::of(e)),
        };
    }

    pub fn why(self) -> Option<super::ErrorKind> {
        match self {
            Silence::Failed(kind) => Some(kind),
            _ => None,
        }
    }
}

pub fn holds(r: &RepoSummary, query: &str) -> bool {
    let query = query.to_lowercase();
    let says = |s: &str| s.to_lowercase().contains(&query);
    says(&r.name) || says(&r.repo.repo) || (query.contains('/') && says(&r.repo.full_name()))
}

/// What every signed-in account answers, all asked at once.
pub(super) fn each_connection<T: Send>(
    cfg: &Config,
    what: &str,
    ask: impl Fn(&Connection) -> Result<T> + Sync,
) -> Vec<(String, Result<T>)> {
    let connections = cfg.connections();
    let ids = connections.iter().map(Connection::id).collect();
    at_once(ids, |id| {
        let conn = connections.iter().find(|c| c.id() == id).context("the connection is gone")?;
        timed(format!("{what} {id}"), || ask(conn))
    })
}

/// `ask` of each name, all at the same time; the answers are in the names' order.
pub(super) fn at_once<T: Send>(
    names: Vec<String>,
    ask: impl Fn(&str) -> Result<T> + Sync,
) -> Vec<(String, Result<T>)> {
    let answers = crate::work::each("directory", usize::MAX, &names, |name| ask(name));
    let said = |a: std::thread::Result<_>| a.unwrap_or_else(|_| Err(anyhow::anyhow!("a query panicked")));
    names.into_iter().zip(answers.into_iter().map(said)).collect()
}

/// A failure of `who`, as the picker lists it.
fn told(who: &str, e: &anyhow::Error) -> String {
    match crate::notice::kind_line(super::ErrorKind::of(e)) {
        Some(says) => format!("{who}: {says}"),
        None => format!("{who}: {e:#}"),
    }
}

pub fn search(cfg: &Config, query: &str) -> Found {
    let query = query.trim();
    let answers = each_connection(cfg, "search repositories", |conn| search_one(cfg, conn, query));
    let mut out = Found::default();
    for (id, got) in answers {
        out.silence.heard(&id, got.as_ref().err());
        let (answer, whole) = match got {
            Ok(answer) => (answer, None),
            Err(e) => (Answer::default(), Some((id.clone(), e))),
        };
        out.more |= answer.more;
        for r in answer.repos {
            match out.repos.iter_mut().find(|(_, had)| had.repo.same(&r.repo)) {
                Some((ids, _)) => ids.push(id.clone()),
                None => out.repos.push((vec![id.clone()], r)),
            }
        }
        let refused = answer.refused.into_iter().map(|(ws, e)| (format!("{id} {ws}"), e));
        for (who, e) in refused.chain(whole) {
            tracing::info!(target: "murdock::ui", "{who} repository search: {e:#}");
            out.errors.push(told(&who, &e));
        }
    }
    for (ids, r) in out.repos.iter_mut().filter(|(ids, _)| ids.len() > 1) {
        if let Ok(id) = cfg.binding(&r.repo, None).map(|c| c.id())
            && ids.contains(&id)
        {
            *ids = vec![id];
        }
    }
    rank(&mut out, query);
    out
}

fn rank(found: &mut Found, query: &str) {
    if query.is_empty() {
        // Each workspace of each account was sorted by itself.
        found.repos.sort_by_key(|(_, r)| {
            let at = r.changed.as_deref().and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok());
            std::cmp::Reverse(at)
        });
    } else {
        let query = query.to_lowercase();
        found.repos.sort_by_key(|(_, r)| !r.repo.repo.to_lowercase().starts_with(&query));
    }
    found.more |= found.repos.len() > SEARCH_ROWS;
    found.repos.truncate(SEARCH_ROWS);
}

fn search_one(cfg: &Config, conn: &Connection, query: &str) -> Result<Answer> {
    if let Some(team) = super::fake::team() {
        return Ok(Answer::whole((team.listed(conn.provider, query)?, false)));
    }
    if fake_host() {
        let names = ["widgets", "gadgets", "billing-api", "billing-web", "billing-exports", "usage-jobs"];
        let all = names.iter().map(|slug| sample(conn.provider, "acme", slug));
        return Ok(Answer::whole((all.filter(|r| holds(r, query)).collect(), false)));
    }
    if let Some((ws, slug)) = query.split_once('/').filter(|(w, s)| !w.is_empty() && !s.is_empty())
        && let Ok(one) =
            find(conn, &RepoRef { provider: Some(conn.provider), workspace: ws.into(), repo: slug.into() })
    {
        return Ok(Answer::whole((vec![one], false)));
    }
    match conn.provider {
        ProviderKind::Bitbucket => {
            let client = Bitbucket::probe_client(&conn.auth)?;
            let mut names = bitbucket_workspaces(cfg, conn, &client)?;
            let (only, query) = match query.split_once('/') {
                Some((ws, rest)) => (Some(ws), rest),
                None => (None, query),
            };
            names.retain(|n| only.is_none_or(|o| n.eq_ignore_ascii_case(o)));
            each_workspace(names, |ws| client.search(ws, query, SEARCH_ROWS))
        }
        ProviderKind::GitHub => {
            let client = GitHub::probe_client(&conn.auth)?;
            let listed = || owners(conn, || client.workspaces());
            Ok(Answer::whole(client.search(query, &conn.workspaces, listed, SEARCH_ROWS)?))
        }
        ProviderKind::GitLab => {
            Ok(Answer::whole(GitLab::probe_client(&conn.auth)?.search(query, SEARCH_ROWS)?))
        }
        kind => bail!("{kind} is not supported yet"),
    }
}

/// The workspaces an account may read: those it names, those of its repositories here, and those the host lists.
pub(super) fn bitbucket_workspaces(
    cfg: &Config,
    conn: &Connection,
    client: &Bitbucket,
) -> Result<Vec<String>> {
    let mut names: std::collections::BTreeSet<String> = conn.workspaces.iter().cloned().collect();
    let here = cfg.repos.iter().map(|p| &p.repo);
    let here = here.filter(|r| cfg.binding(r, None).is_ok_and(|c| c.id() == conn.id()));
    names.extend(here.map(|r| r.workspace.clone()));
    match owners(conn, || client.workspaces()) {
        Ok(listed) => names.extend(listed),
        Err(e) if names.is_empty() => return Err(e),
        Err(e) => {
            tracing::debug!(target: "murdock::ui", "{} cannot list workspaces: {e:#}", conn.id())
        }
    }
    Ok(names.into_iter().collect())
}

type Page = (Vec<RepoSummary>, bool);

#[derive(Default)]
struct Answer {
    repos: Vec<RepoSummary>,
    more: bool,
    refused: Vec<(String, anyhow::Error)>,
}

impl Answer {
    fn whole((repos, more): Page) -> Self {
        Answer { repos, more, refused: Vec::new() }
    }
}

fn owners(conn: &Connection, read: impl FnOnce() -> Result<Vec<String>>) -> Result<Vec<String>> {
    type Kept = std::collections::HashMap<u64, (std::time::Instant, Vec<String>)>;
    static KEPT: std::sync::LazyLock<std::sync::Mutex<Kept>> = std::sync::LazyLock::new(Default::default);
    const FRESH: std::time::Duration = std::time::Duration::from_secs(600);
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        (conn.id(), &conn.auth.token, &conn.auth.host).hash(&mut h);
        h.finish()
    };
    let kept = |k: &Kept| k.get(&key).filter(|(at, _)| at.elapsed() < FRESH).map(|(_, names)| names.clone());
    if let Some(names) = KEPT.lock().ok().and_then(|k| kept(&k)) {
        return Ok(names);
    }
    let names = read()?;
    if let Ok(mut k) = KEPT.lock() {
        k.insert(key, (std::time::Instant::now(), names.clone()));
    }
    Ok(names)
}

fn each_workspace(names: Vec<String>, ask: impl Fn(&str) -> Result<Page> + Sync) -> Result<Answer> {
    let answers = at_once(names, ask);
    let (mut out, mut answered) = (Answer::default(), false);
    for (ws, got) in answers {
        match got {
            Ok((repos, more)) => {
                answered = true;
                out.repos.extend(repos);
                out.more |= more;
            }
            Err(e) => out.refused.push((ws, e)),
        }
    }
    match out.refused.pop() {
        Some((_, e)) if !answered => Err(e),
        last => {
            out.refused.extend(last);
            Ok(out)
        }
    }
}

fn sample(kind: ProviderKind, workspace: &str, slug: &str) -> RepoSummary {
    RepoSummary {
        https_url: std::env::var(super::fake::ORIGIN_ENV).ok(),
        ..RepoSummary::of(RepoRef { provider: Some(kind), workspace: workspace.into(), repo: slug.into() })
    }
}

/// Into a folder of its own name in `folder`.
pub fn clone_under(conn: &Connection, summary: &RepoSummary, folder: &std::path::Path) -> Result<PathBuf> {
    clone_into(conn, summary, folder.join(&summary.repo.repo))
}

pub fn clone_into(conn: &Connection, summary: &RepoSummary, dest: PathBuf) -> Result<PathBuf> {
    let repo = &summary.repo;
    Flow::run("clone", repo.full_name(), || {
        place_clone(&dest, summary)?;
        Config::pick_repo(&PickedRepo {
            connection: Some(conn.id()),
            path: Some(dest.clone()),
            ..PickedRepo::of(repo.clone())
        })?;
        Ok(dest)
    })
}

fn place_clone(dest: &std::path::Path, summary: &RepoSummary) -> Result<()> {
    let repo = &summary.repo;
    if !dest.exists() || std::fs::read_dir(dest).is_ok_and(|mut d| d.next().is_none()) {
        return clone_to(summary, dest);
    }
    match crate::git::scan::checkout_at(dest) {
        Some(c) if c.repo.same(repo) && c.path.canonicalize().ok() == dest.canonicalize().ok() => Ok(()),
        _ => bail!("{} already exists and is not a clone of {}", dest.display(), repo.full_name()),
    }
}

fn clone_to(summary: &RepoSummary, dest: &std::path::Path) -> Result<()> {
    let url = summary
        .clone_url()
        .with_context(|| format!("{}: the host gave no clone URL", summary.repo.full_name()))?;
    Git::clone_repo(url, dest).map(drop)
}

#[derive(Debug, Clone)]
pub struct WorkspaceRepos {
    pub connection: String,
    pub workspace: String,
    pub repos: Vec<RepoSummary>,
}

#[derive(Debug, Default)]
pub struct Catalog {
    pub workspaces: Vec<WorkspaceRepos>,
    pub errors: Vec<String>,
}

pub fn catalog(cfg: &Config, checkouts: &[Checkout]) -> Catalog {
    let mut ask = cfg.connections();
    let mut github = Catalog::default();
    if !fake_host() {
        ask.retain(|conn| {
            let all = match conn.provider {
                ProviderKind::GitHub => GitHub::probe_client(&conn.auth).and_then(|client| client.all_repositories()),
                ProviderKind::GitLab => GitLab::probe_client(&conn.auth).and_then(|client| client.all_repositories()),
                _ => return true,
            };
            match all {
                Ok(repos) => {
                    let mut groups: std::collections::BTreeMap<String, Vec<RepoSummary>> = Default::default();
                    for repo in repos { groups.entry(repo.repo.workspace.clone()).or_default().push(repo); }
                    for (workspace, mut repos) in groups {
                        repos.sort_by_key(|r| r.repo.repo.to_ascii_lowercase());
                        github.workspaces.push(WorkspaceRepos { connection: conn.id(), workspace, repos });
                    }
                    false
                }
                Err(e) => {
                    tracing::debug!(target: "murdock::ui", "{} directory failed, trying named workspaces: {e:#}", conn.id());
                    true
                }
            }
        });
    }
    let mut catalog = catalog_with(cfg, &ask, checkouts, workspaces, repositories);
    catalog.workspaces.extend(github.workspaces);
    catalog
}

/// What each of `ask`, signed-in connections of `cfg`, lists. Whose a clone or a picked repository
/// is comes from the whole of `cfg`, so one signed out keeps its own workspaces.
fn catalog_with(
    cfg: &Config,
    ask: &[Connection],
    checkouts: &[Checkout],
    list_workspaces: impl Fn(&Connection) -> Result<Vec<String>>,
    list_repositories: impl Fn(&Connection, &str) -> Result<Vec<RepoSummary>> + Sync,
) -> Catalog {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    for conn in ask {
        let id = conn.id();
        let listed = match timed(format!("workspaces {id}"), || list_workspaces(conn)) {
            Ok(w) => w,
            Err(e) => {
                tracing::debug!(target: "murdock::ui", "{id} cannot list workspaces: {e:#}");
                Vec::new()
            }
        };
        let from_disk = checkouts
            .iter()
            .filter(|c| !c.repo.is_local())
            .filter(|c| cfg.binding(&c.repo, Some(&c.path)).is_ok_and(|b| b.id() == id))
            .map(|c| c.repo.workspace.clone());
        let picked = cfg
            .repos
            .iter()
            .filter(|p| cfg.binding(&p.repo, None).is_ok_and(|c| c.id() == id))
            .map(|p| p.repo.workspace.clone());
        let mut workspaces: std::collections::BTreeMap<String, bool> =
            from_disk.map(|w| (w, false)).collect();
        for workspace in listed.into_iter().chain(conn.workspaces.iter().cloned()).chain(picked) {
            workspaces.insert(workspace, true);
        }
        if workspaces.is_empty() {
            errors.push(format!("{id}: no workspace to list — add one in Settings › Repositories"));
            continue;
        }
        let listed = at_once(workspaces.keys().cloned().collect(), |workspace| {
            timed(format!("repositories {workspace}"), || list_repositories(conn, workspace))
        });
        for (workspace, got) in listed {
            match got {
                Ok(mut repos) => {
                    repos.sort_by_key(|r| r.repo.repo.to_ascii_lowercase());
                    out.push(WorkspaceRepos { connection: id.clone(), workspace, repos });
                }
                Err(e) if workspaces[&workspace] => {
                    tracing::info!(target: "murdock::ui", "{id} {workspace}: {e:#}");
                    errors.push(told(&format!("{id} {workspace}"), &e));
                }
                Err(e) => tracing::debug!(target: "murdock::ui", "{id} cannot see {workspace}: {e:#}"),
            }
        }
    }
    Catalog { workspaces: out, errors }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &std::path::Path, args: &[&str]) {
        let out = std::process::Command::new("git").args(args).current_dir(dir).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn a_clone_lands_under_the_root_and_a_second_one_adopts_it() {
        let tmp = tempfile::tempdir().unwrap();
        let origin = tmp.path().join("origin");
        std::fs::create_dir(&origin).unwrap();
        git(&origin, &["init", "-q", "-b", "main"]);
        git(
            &origin,
            &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "one"],
        );
        git(&origin, &["remote", "add", "origin", "git@github.com:ada/example.git"]);
        let root = tmp.path().join("code");
        let summary = RepoSummary {
            repo: RepoRef {
                provider: Some(ProviderKind::GitHub),
                workspace: "ada".into(),
                repo: "example".into(),
            },
            name: "example".into(),
            ssh_url: None,
            https_url: Some(origin.display().to_string()),
            avatar: None,
            changed: None,
        };
        let dest = root.join("example");
        place_clone(&dest, &summary).unwrap();
        assert!(dest.join(".git").is_dir());
        git(&dest, &["remote", "set-url", "origin", "git@github.com:ada/example.git"]);
        place_clone(&dest, &summary).expect("a second clone adopts the first");

        let other = RepoSummary {
            repo: RepoRef { repo: "example".into(), workspace: "someone".into(), ..summary.repo.clone() },
            ..summary.clone()
        };
        assert!(place_clone(&dest, &other).is_err(), "another repository's checkout is left alone");
    }
    fn summary(conn: &Connection, workspace: &str, name: &str) -> RepoSummary {
        RepoSummary::of(RepoRef {
            provider: Some(conn.provider),
            workspace: workspace.into(),
            repo: name.into(),
        })
    }
    fn of(names: &[&str]) -> Vec<RepoSummary> {
        names.iter().map(|n| sample(ProviderKind::Bitbucket, "acme", n)).collect()
    }
    #[test]
    fn a_search_puts_names_that_start_with_it_first_and_stops_at_a_page() {
        let mut found = Found {
            repos: of(&["old-billing", "billing-web", "Billing"])
                .into_iter()
                .map(|r| (vec!["work".into()], r))
                .collect(),
            ..Found::default()
        };
        rank(&mut found, "bill");
        let names: Vec<_> = found.repos.iter().map(|(_, r)| r.repo.repo.as_str()).collect();
        assert_eq!(names, ["billing-web", "Billing", "old-billing"]);
        assert!(!found.more);
        let long: Vec<String> = (0..SEARCH_ROWS + 1).map(|n| format!("r{n}")).collect();
        found.repos =
            long.iter().map(|n| (vec!["work".into()], sample(ProviderKind::Bitbucket, "acme", n))).collect();
        rank(&mut found, "");
        assert_eq!((found.repos.len(), found.more), (SEARCH_ROWS, true));
    }
    #[test]
    fn without_words_the_last_changed_of_every_workspace_come_first() {
        let day = |n: usize| format!("2026-12-{:02}T10:00:00.12+00:00", 1 + n % 28);
        let of = |ws: &str, slug: &str, changed: String| {
            let r = RepoSummary { changed: Some(changed), ..sample(ProviderKind::Bitbucket, ws, slug) };
            (vec!["work".to_string()], r)
        };
        let mut found = Found {
            repos: (0..SEARCH_ROWS).map(|n| of("acme", &format!("r{n}"), day(n / 2))).collect(),
            ..Found::default()
        };
        found.repos.push((vec!["work".into()], sample(ProviderKind::Bitbucket, "zeta", "unknown")));
        // The later one by its words, the earlier by the clock.
        found.repos.push(of("zeta", "early", "2026-12-25T00:30:00+14:00".into()));
        found.repos.push(of("zeta", "newest", "2026-12-25T00:00:00Z".into()));
        rank(&mut found, "");
        let names: Vec<_> = found.repos.iter().map(|(_, r)| r.repo.repo.as_str()).collect();
        assert_eq!((names.len(), names[0], names[1]), (SEARCH_ROWS, "newest", "early"));
        assert!(found.more && !names.contains(&"unknown") && !names.contains(&"r0"));
    }
    #[test]
    fn a_workspace_that_refuses_is_said_beside_what_another_answers() {
        let names = |n: &[&str]| n.iter().map(|s| s.to_string()).collect();
        let ask = |ws: &str| match ws {
            "shut" => bail!("no"),
            _ => Ok((of(&["one"]), ws == "long")),
        };
        let got = each_workspace(names(&["shut", "long"]), ask).unwrap();
        assert_eq!((got.repos.len(), got.more), (1, true));
        assert_eq!(got.refused[0].0, "shut", "never told as there being none");
        assert!(each_workspace(names(&["shut"]), ask).is_err(), "nobody answered: say why");
        assert!(each_workspace(names(&[]), ask).unwrap().repos.is_empty());
    }
    #[test]
    fn a_repository_is_named_short_whole_or_by_its_address() {
        let asked = |t: &str| {
            let a = Asked::parse(t).unwrap();
            (a.provider, a.workspace.unwrap_or_default(), a.repo)
        };
        let is = |p, w: &str, r: &str| (p, w.to_string(), r.to_string());
        use ProviderKind::{GitHub, GitLab};
        assert_eq!(asked("api"), is(None, "", "api"));
        assert_eq!(asked("acme/api.git"), is(None, "acme", "api"));
        assert_eq!(asked("gitlab:team/sub/api"), is(Some(GitLab), "team/sub", "api"));
        assert_eq!(asked("https://github.com/acme/api.git"), is(Some(GitHub), "acme", "api"));
        assert_eq!(asked("git@gitlab.com:team/sub/api.git"), is(Some(GitLab), "team/sub", "api"));
        for wrong in ["", "acme/", "/api", "work:acme/api", "https://github.com/acme/api/pull/3"] {
            assert!(Asked::parse(wrong).is_err(), "{wrong}");
        }
    }
    #[test]
    fn a_short_name_is_clear_only_when_the_hosts_said_all_they_have() {
        let found = |names: &[&str], more| Found {
            repos: of(names).into_iter().map(|r| (vec!["work".into()], r)).collect(),
            more,
            ..Found::default()
        };
        let api = Asked::parse("API").unwrap();
        assert!(
            matches!(among(found(&["api", "api-web"], false), &api), Meant::One(id, r) if id == "work" && r.name == "api")
        );
        assert!(
            matches!(among(found(&["api", "api-web"], true), &api), Meant::Several { of, cut: true } if of.len() == 1)
        );
        assert!(
            matches!(among(found(&["api-web"], false), &api), Meant::None { near, .. } if near.len() == 1)
        );
        let silent = Found { errors: vec!["home: no answer".into()], ..found(&["api"], false) };
        assert!(matches!(among(silent, &api), Meant::Several { cut: true, .. }));
    }
    #[test]
    fn a_whole_name_is_clear_where_one_account_reads_it() {
        let conns = |second: &str| {
            let text = format!(
                "[[connections]]\nname = \"a\"\nprovider = \"github\"\ntoken = \"t\"\n\
                 [[connections]]\nname = \"b\"\nprovider = \"{second}\"\ntoken = \"t\"\n"
            );
            Config::parse(&text).unwrap().connections()
        };
        let all = |c: &Connection| Ok(sample(c.provider, "acme", "api"));
        assert!(matches!(named(&conns("github"), all), Meant::Which(ids, _) if ids == ["a", "b"]));
        assert!(matches!(named(&conns("gitlab"), all), Meant::Several { of, cut: false } if of.len() == 2));
        let two = |more: &str| {
            let first =
                format!("[[connections]]\nname = \"a\"\nprovider = \"github\"\ntoken = \"t\"\n{more}");
            let text =
                format!("{first}[[connections]]\nname = \"b\"\nprovider = \"github\"\ntoken = \"t\"\n");
            let whose = |c: &Connection| Ok(sample(c.provider, "acme", "api"));
            whose_is_it(
                &Config::parse(&text).unwrap(),
                named(&Config::parse(&text).unwrap().connections(), whose),
            )
        };
        assert!(matches!(two(""), Meant::Which(..)), "nothing says which of them is to read it");
        assert!(matches!(two("workspaces = [\"acme\"]\n"), Meant::One(id, _) if id == "a"));
        let second = |c: &Connection| if c.id() == "b" { all(c) } else { bail!("no") };
        assert!(matches!(named(&conns("gitlab"), second), Meant::One(id, _) if id == "b"));
        assert!(
            matches!(named(&conns("gitlab"), |_| bail!("no")), Meant::None { errors, .. } if errors.len() == 2)
        );
    }
    #[test]
    fn a_slash_reads_the_workspace_too() {
        let r = &of(&["billing-api"])[0];
        assert!(holds(r, "BILL") && holds(r, "acme/bill"));
        assert!(!holds(r, "acme"), "every repository of a workspace is no answer to its name");
    }
    #[test]
    fn catalog_includes_unpicked_repositories_across_connections() {
        let cfg = Config::parse(
            r#"
            [[connections]]
            name = "work"
            provider = "bitbucket"
            token = "test"
            [[connections]]
            name = "personal"
            provider = "github"
            token = "test"
        "#,
        )
        .unwrap();
        assert!(cfg.repos.is_empty());
        let catalog = catalog_with(
            &cfg,
            &cfg.connections(),
            &[],
            |conn| Ok(vec![conn.id()]),
            |conn, workspace| Ok(vec![summary(conn, workspace, "zeta"), summary(conn, workspace, "alpha")]),
        );
        assert!(catalog.errors.is_empty());
        assert_eq!(catalog.workspaces.len(), 2);
        for group in &catalog.workspaces {
            assert_eq!(
                group.repos.iter().map(|r| r.repo.repo.as_str()).collect::<Vec<_>>(),
                ["alpha", "zeta"]
            );
            assert_eq!(group.workspace, group.connection);
        }
        assert!(cfg.repos.is_empty(), "discovery does not pick or clone repositories");
    }
    #[test]
    fn workspaces_are_listed_together_and_kept_in_order() {
        let cfg = Config::parse(
            r#"
            [[connections]]
            provider = "bitbucket"
            token = "test"
            workspaces = ["c", "a", "b"]
        "#,
        )
        .unwrap();
        let one_listing = std::time::Duration::from_millis(300);
        let one_after_another = one_listing * 3;
        let start = std::time::Instant::now();
        let catalog = catalog_with(
            &cfg,
            &cfg.connections(),
            &[],
            |_| Ok(Vec::new()),
            |conn, workspace| {
                std::thread::sleep(one_listing);
                Ok(vec![summary(conn, workspace, "r")])
            },
        );
        assert!(start.elapsed() < one_after_another, "{:?}", start.elapsed());
        let order: Vec<_> = catalog.workspaces.iter().map(|w| w.workspace.as_str()).collect();
        assert_eq!(order, ["a", "b", "c"]);
    }

    #[test]
    fn scoped_tokens_keep_named_workspaces_and_partial_results() {
        let cfg = Config::parse(
            r#"
            [[connections]]
            provider = "bitbucket"
            token = "test"
            workspaces = ["readable", "denied"]
        "#,
        )
        .unwrap();
        let catalog = catalog_with(
            &cfg,
            &cfg.connections(),
            &[],
            |_| bail!("workspace enumeration forbidden"),
            |conn, workspace| {
                if workspace == "denied" {
                    bail!("permission denied");
                }
                Ok(vec![summary(conn, workspace, "unpicked")])
            },
        );
        assert_eq!(catalog.workspaces.len(), 1);
        assert_eq!(catalog.workspaces[0].repos[0].repo.full_name(), "readable/unpicked");
        assert_eq!(catalog.errors.len(), 1);
        assert!(catalog.errors[0].contains("denied"));
    }
}
