use super::Session;
use crate::{
    config::{Config, Connection, NoConnection, PickedRepo, RepoRef},
    forge::{MergeStrategy, registry},
    git::{Checkout, Git, scan},
    link::Place,
    stack::IN_FLIGHT_ASKED,
    trace::timed,
    tracker,
};
use anyhow::Context as _;
use anyhow::{Result, bail};
use std::sync::{Mutex, RwLock};

pub fn current_repo() -> Option<RepoRef> {
    current_git().and_then(|g| g.repository().ok())
}

fn current_git() -> Option<Git> {
    std::env::current_dir().ok().and_then(|d| Git::open(&d).ok())
}

pub fn connect() -> Result<Session> {
    let cfg = Config::load()?;
    let git = current_git();
    let repo = current_repo()
        .map(|here| entry_at(&cfg.repos, &here).map_or(here, |p| p.repo.clone()))
        .or_else(|| cfg.shown().next().map(|p| p.repo.clone()))
        .context("not inside a git repository, and no repository is picked in the config")?;
    if git.is_none() && repo.is_local() {
        bail!("{} is not inside a git repository", std::env::current_dir()?.display());
    }
    let checkouts = git
        .as_ref()
        .map(|g| vec![here_checkout(g, &repo)])
        .unwrap_or_else(|| scan::checkouts_of(&discover(&cfg), &repo).into_iter().cloned().collect());
    open(cfg, repo, git, checkouts)
}

pub fn open_repository(connection: String, summary: crate::forge::directory::RepoSummary) -> Result<Session> {
    open_repositories(vec![(connection, summary.repo)])?.pop().context("nothing was opened")?
}

/// Opens each `(connection, repository)` and picks all that open, in one write. The answers are in their order.
pub fn open_repositories(wanted: Vec<(String, RepoRef)>) -> Result<Vec<Result<Session>>> {
    let cfg = Config::load()?;
    let mut found = discover(&cfg);
    // Onboarding names no folder, so nothing above says where one is. One a person named stays, also while it is away.
    let unknown = |repo: &RepoRef| {
        scan::checkouts_of(&found, repo).is_empty() && cfg.picked(repo).is_none_or(|p| p.path.is_none())
    };
    if wanted.iter().any(|(_, repo)| unknown(repo)) {
        found = super::repositories::on_this_computer(&cfg).checkouts();
    }
    let opened: Vec<Result<(PickedRepo, Session)>> =
        wanted.into_iter().map(|(connection, repo)| open_unsaved(&cfg, connection, repo, &found)).collect();
    let picked: Vec<PickedRepo> = opened.iter().flatten().map(|(picked, _)| picked.clone()).collect();
    Config::pick_repos(&picked)?;
    Ok(opened.into_iter().map(|one| one.map(|(_, session)| session)).collect())
}

/// Opens a repository of a host, with its clone where `found` has one, and what `Config::pick_repos` is to save
/// of it once it is wanted.
pub fn open_unsaved(
    cfg: &Config,
    connection: String,
    repo: RepoRef,
    found: &[Checkout],
) -> Result<(PickedRepo, Session)> {
    let mut cfg = cfg.clone();
    let had = cfg.picked(&repo).cloned();
    let checkouts: Vec<Checkout> = scan::checkouts_of(found, &repo).into_iter().cloned().collect();
    let cloned = had.as_ref().and_then(PickedRepo::cloned_at);
    let path = cloned.or_else(|| checkouts.first().map(|c| c.path.clone()));
    let picked = PickedRepo {
        connection: Some(connection),
        path: path.clone().or_else(|| had.as_ref()?.path.clone()),
        hidden: false,
        ..had.clone().unwrap_or_else(|| PickedRepo::of(repo.clone()))
    };
    cfg.repos.retain(|p| !p.repo.same(&repo));
    cfg.repos.push(picked.clone());
    let git = path.as_deref().map(Git::open).transpose()?;
    Ok((picked, open(cfg, repo, git, checkouts)?))
}

/// The same with the clone in `folder`, which a person named: it goes before a clone known until now.
pub fn open_from_folder(
    cfg: &Config,
    repo: RepoRef,
    folder: &std::path::Path,
) -> Result<(PickedRepo, Session)> {
    let found = super::repositories::in_folder(folder).checkouts();
    let Some(clone) = scan::checkouts_of(&found, &repo).first().map(|c| c.path.clone()) else {
        bail!("{} holds no clone of {}", crate::config::home_short(folder), repo.full_name());
    };
    let connection = cfg.binding_at(&repo, &clone).map_err(|e| anyhow::anyhow!(e.says(&repo)))?.id();
    let mut cfg = cfg.clone();
    if let Some(picked) = cfg.repos.iter_mut().find(|p| p.repo.same(&repo)) {
        picked.path = Some(clone);
    }
    open_unsaved(&cfg, connection, repo, &found)
}

fn clones(repos: &[PickedRepo]) -> Vec<(RepoRef, &PickedRepo)> {
    let hosted = repos.iter().filter(|p| !p.repo.is_local());
    hosted.filter_map(|p| Some((scan::itself(&p.cloned_at()?)?, p))).collect()
}

pub fn entry_at<'a>(repos: &'a [PickedRepo], local: &RepoRef) -> Option<&'a PickedRepo> {
    if !local.is_local() {
        return None;
    }
    clones(repos).into_iter().find(|(itself, _)| itself.same(local)).map(|(_, p)| p)
}

pub fn one_for_each_clone(repos: &[PickedRepo]) -> Vec<&PickedRepo> {
    let clones = clones(repos);
    repos.iter().filter(|p| !clones.iter().any(|(itself, _)| itself.same(&p.repo))).collect()
}

fn to_open(cfg: &Config) -> impl Iterator<Item = &PickedRepo> {
    one_for_each_clone(&cfg.repos).into_iter().filter(|p| !p.hidden)
}

fn here_checkout(git: &Git, repo: &RepoRef) -> Checkout {
    Checkout {
        repo: repo.clone(),
        path: git.root().to_path_buf(),
        worktree: git.git_dir() != git.git_common_dir(),
        branch: git.current_branch().ok(),
    }
}

pub struct Opened {
    pub sessions: Vec<Session>,
    pub problems: Vec<String>,
}

pub fn connect_all() -> Result<Opened> {
    let mut cfg = Config::load()?;
    if let (Some(git), Some(here)) = (current_git(), current_repo())
        && entry_at(&cfg.repos, &here).is_none()
    {
        let root = git.root().to_path_buf();
        let connection = cfg.binding_at(&here, &root).ok().map(|c| c.id());
        let adopt = match cfg.picked(&here) {
            None if cfg.repos.is_empty() || here.is_local() => {
                Some(PickedRepo { connection, path: Some(root), ..PickedRepo::of(here) })
            }
            Some(p) if p.cloned_at().is_none() => Some(PickedRepo {
                connection: p.connection.clone().or(connection),
                path: Some(root),
                hidden: false,
                ..p.clone()
            }),
            _ => None,
        };
        if let Some(picked) = adopt {
            tracing::info!(target: "murdock::ui", "picked {} at {}", picked.repo.full_name(), picked.path.as_ref().unwrap().display());
            Config::pick_repo(&picked)?;
            cfg = Config::load()?;
        }
    }
    let mut promotions: Vec<(RepoRef, PickedRepo)> = Vec::new();
    for ix in 0..cfg.repos.len() {
        let picked = &cfg.repos[ix];
        if picked.hidden || !picked.repo.is_local() {
            continue;
        }
        let Some(git) = picked.cloned_at().and_then(|p| Git::open(&p).ok()) else { continue };
        if !git.has_origin().unwrap_or(false) {
            continue;
        }
        let Ok(repo) = git.remote_repo("origin") else { continue };
        if let Some(entry) = promotion(&cfg, ix, &repo, git.root()) {
            promotions.push((picked.repo.clone(), entry));
        }
    }
    let promoted = !promotions.is_empty();
    for (local, entry) in &promotions {
        Config::replace_repo(local, entry)?;
    }
    if promoted {
        cfg = Config::load()?;
    }
    crate::forge::kept::Shelf::tidy();
    let found = discover(&cfg);
    for picked in local_picks(&cfg, &found) {
        Config::pick_repo(&picked)?;
        cfg.repos.push(picked);
    }
    let mut opened = Opened { sessions: Vec::new(), problems: Vec::new() };
    for picked in to_open(&cfg) {
        let checkouts: Vec<Checkout> =
            scan::checkouts_of(&found, &picked.repo).into_iter().cloned().collect();
        let path = picked
            .cloned_at()
            .filter(|p| checkouts.is_empty() || checkouts.iter().any(|c| &c.path == p))
            .or_else(|| checkouts.first().map(|c| c.path.clone()));
        let Some(path) = path else {
            match open(cfg.clone(), picked.repo.clone(), None, checkouts) {
                Ok(s) => opened.sessions.push(s),
                Err(e) => opened.problems.push(format!("{}: {e:#}", picked.repo.full_name())),
            }
            continue;
        };
        let connection =
            picked.connection.clone().or_else(|| cfg.binding_at(&picked.repo, &path).ok().map(|c| c.id()));
        if picked.path.as_deref() != Some(path.as_path()) || picked.connection != connection {
            let entry = PickedRepo { path: Some(path.clone()), connection, ..picked.clone() };
            if let Err(e) = Config::pick_repo(&entry) {
                tracing::warn!(target: "murdock::ui", "remembering {}: {e:#}", path.display());
            }
        }
        match Git::open(&path).and_then(|git| open(cfg.clone(), picked.repo.clone(), Some(git), checkouts)) {
            Ok(s) => opened.sessions.push(s),
            Err(e) => opened.problems.push(format!("{}: {e:#}", picked.repo.full_name())),
        }
    }
    Ok(opened)
}

/// The entry the repository with no host at `cfg.repos[ix]` becomes once its clone has an origin,
/// `repo`, with the clone at `root`. One already added under its host keeps its own entry and the
/// connection chosen for it; else whose it is is worked out again for its host, the connection
/// the root gave it being one of a repository with no host. One no connection serves stays as it is.
pub fn promotion(cfg: &Config, ix: usize, repo: &RepoRef, root: &std::path::Path) -> Option<PickedRepo> {
    let picked = cfg.repos.get(ix)?;
    let had = cfg.repos.iter().enumerate().find(|(j, p)| *j != ix && !p.repo.is_local() && p.repo.same(repo));
    if let Some((_, had)) = had {
        return Some(PickedRepo { path: had.path.clone().or_else(|| picked.path.clone()), ..had.clone() });
    }
    let mut candidate = cfg.clone();
    candidate.repos[ix] = PickedRepo { repo: repo.clone(), connection: None, ..picked.clone() };
    let connection = match candidate.binding(repo, Some(root)) {
        Ok(c) => Some(c.id()),
        Err(NoConnection::Ambiguous(_)) => None,
        Err(_) => return None,
    };
    Some(PickedRepo { connection, ..candidate.repos[ix].clone() })
}

pub(crate) fn local_picks(cfg: &Config, found: &[Checkout]) -> Vec<PickedRepo> {
    let connections = cfg.configured();
    let mut picks: Vec<PickedRepo> = Vec::new();
    for c in found {
        let matching: Vec<Connection> = connections
            .iter()
            .filter(|conn| {
                conn.holds(&c.path)
                    && (c.repo.is_local()
                        || (c.repo.provider == Some(conn.provider)
                            && (conn.workspaces.is_empty() || conn.workspaces.contains(&c.repo.workspace))))
            })
            .cloned()
            .collect();
        if !c.repo.is_local() && matching.is_empty() {
            continue;
        }
        if cfg.repos.iter().chain(&picks).any(|p| p.repo.same(&c.repo) || p.path.as_ref() == Some(&c.path)) {
            continue;
        }
        let connection = cfg.binding_at(&c.repo, &c.path).ok().map(|c| c.id());
        picks.push(PickedRepo { connection, path: Some(c.path.clone()), ..PickedRepo::of(c.repo.clone()) });
    }
    picks
}

pub fn discover_local(known: &[RepoRef]) -> Result<Vec<Session>> {
    let mut cfg = Config::load()?;
    let found = discover(&cfg);
    for picked in local_picks(&cfg, &found) {
        Config::pick_repo(&picked)?;
        cfg.repos.push(picked);
    }
    let mut out = Vec::new();
    for picked in to_open(&cfg).filter(|p| !known.iter().any(|r| r.same(&p.repo))) {
        let Some(path) = picked.cloned_at() else { continue };
        let git = Git::open(&path)?;
        let checkouts = scan::checkouts_of(&found, &picked.repo).into_iter().cloned().collect();
        out.push(open(cfg.clone(), picked.repo.clone(), Some(git), checkouts)?);
    }
    Ok(out)
}

pub fn discover(cfg: &Config) -> Vec<Checkout> {
    let mut roots: Vec<std::path::PathBuf> = Vec::new();
    let mut out = Vec::new();
    for conn in cfg.configured() {
        let Some(root) = conn.root() else { continue };
        if roots.contains(&root) {
            continue;
        }
        let found = timed(format!("scan {}", root.display()), || scan::scan(&root, SCAN_DEPTH));
        roots.push(root);
        for checkout in found {
            if !out.iter().any(|o: &Checkout| o.path == checkout.path) {
                out.push(checkout);
            }
        }
    }
    for p in &cfg.repos {
        if let Some(path) = p.cloned_at()
            && let Some(c) = scan::checkout_at(&path)
            && !out.iter().any(|o| o.path == c.path)
        {
            out.push(c);
        }
    }
    let clones = clones(&cfg.repos);
    for c in out.iter_mut().filter(|c| c.repo.is_local()) {
        if let Some((_, entry)) = clones.iter().find(|(itself, _)| itself.same(&c.repo)) {
            c.repo = entry.repo.clone();
        }
    }
    out
}

const SCAN_DEPTH: usize = 2;

impl Session {
    #[doc(hidden)]
    pub fn over(git: Git, forge: std::sync::Arc<dyn crate::forge::Forge>) -> Result<Session> {
        let repo = git.repository()?;
        Ok(Session { forge, ..open(Config::default(), repo, Some(git), Vec::new())? })
    }
}

/// One of the listed repositories, nothing written down about it.
pub fn open_listed(cfg: &Config, listed: &super::repositories::Listed) -> Result<Session> {
    let git = listed.path.as_deref().map(Git::open).transpose()?;
    open(cfg.clone(), listed.repo.clone(), git, listed.checkouts.clone())
}

/// Where git reads a repository there is no clone of.
pub fn address(cfg: &Config, repo: &RepoRef) -> String {
    let bound = cfg.binding(repo, None).ok();
    let own = bound.as_ref().filter(|c| c.auth.host.is_some()).and_then(Connection::web_host);
    let host = own.or_else(|| repo.provider?.web()).unwrap_or("bitbucket.org");
    format!("git@{host}:{}.git", repo.full_name())
}

/// What a link calls `repo`. An account knows its host; the address of a clone may be another name for it, of SSH alone.
fn place(cfg: &Config, repo: &RepoRef, git: Option<&Git>) -> Place {
    if repo.is_local() {
        return Place::local(repo.clone());
    }
    let bound = cfg.binding(repo, None).ok();
    let bound = bound.filter(|c| c.auth.host.is_some() || repo.provider == Some(c.provider));
    let host = bound.as_ref().and_then(Connection::web_host).map(str::to_string);
    let of_clone = || {
        let address = crate::git::remote_address(&git?.remote_url("origin").ok()?)?;
        let host = address.split('/').next()?.to_string();
        let public = repo.provider.and_then(crate::forge::ProviderKind::web);
        // `ssh.github.com`, and `github.com-work`, a name that only this computer's SSH knows.
        let is_ssh_s = public
            .is_some_and(|web| host.ends_with(&format!(".{web}")) || host.starts_with(&format!("{web}-")));
        (host.contains('.') && !is_ssh_s).then_some(host)
    };
    let host = host.or_else(of_clone).or_else(|| Some(repo.provider?.web()?.to_string()));
    Place::on(host.as_deref().unwrap_or("bitbucket.org"), repo.clone())
}

pub(super) fn open(
    cfg: Config,
    repo: RepoRef,
    git: Option<Git>,
    checkouts: Vec<Checkout>,
) -> Result<Session> {
    let repo = match &git {
        Some(g) if !g.has_origin()? => g.repository()?,
        _ => repo,
    };
    if repo.is_local() && git.is_none() {
        bail!("local repository directory is missing");
    }
    // A repository whose connection is missing or not chosen opens with nothing asked of a host,
    // so the list can say which, and what puts it right.
    let forge = match git.is_some() {
        true => registry::connect_checkout(&cfg, &repo)?,
        false => match registry::connect(&cfg, &repo) {
            Err(registry::ConnectError::Unusable(..) | registry::ConnectError::Ambiguous(_)) => {
                registry::local(&repo)
            }
            other => other?,
        },
    };
    let tracker = match tracker::connect(cfg.connection_of(&repo).ok().as_ref()) {
        None => None,
        Some(Ok(t)) => Some(t),
        Some(Err(e)) => {
            tracing::warn!(target: "murdock::tracker", "{}: the tracker is not usable: {e:#}", repo.full_name());
            None
        }
    };
    let offered = forge.capabilities().merge_strategies;
    let merge = cfg
        .merge_strategy()?
        .filter(|m| offered.contains(m))
        .or_else(|| offered.first().copied())
        .unwrap_or(MergeStrategy::Squash);
    let review = if git.is_none() {
        let url = address(&cfg, &repo);
        Some(Git::pr_cache(&repo, &url)?)
    } else {
        None
    };
    let mut checkouts = checkouts;
    if let Some(git) = &git
        && checkouts.is_empty()
    {
        checkouts.push(here_checkout(git, &repo));
    }
    let reader = git.as_ref().or(review.as_ref());
    let dirs =
        reader.map(|g| super::Dirs { git_dir: g.git_dir().into(), common_dir: g.git_common_dir().into() });
    let merge_picks = cfg.picked(&repo).and_then(|p| p.merge_picks.clone()).unwrap_or_default();
    let land = cfg.picked(&repo).and_then(|p| p.land);
    let sync = cfg.picked(&repo).and_then(|p| p.sync).unwrap_or_default();
    let bases = cfg.picked(&repo).map(|p| p.bases.clone()).unwrap_or_default();
    Ok(Session {
        place: place(&cfg, &repo, git.as_ref()),
        repo,
        git,
        review,
        private_fetch_lock: Mutex::new(()),
        checkouts: RwLock::new(checkouts),
        forge,
        tracker,
        merge,
        merge_picks: Mutex::new(merge_picks),
        merges_asked: Mutex::default(),
        land: Mutex::new(land),
        sync: Mutex::new(sync),
        bases: Mutex::new(bases),
        bases_memo: Mutex::default(),
        built_before: Mutex::default(),
        local_branches: RwLock::new(Vec::new()),
        in_flight_looked: std::sync::atomic::AtomicUsize::new(IN_FLIGHT_ASKED),
        in_flight_left: std::sync::atomic::AtomicUsize::new(0),
        origin: Default::default(),
        under: Default::default(),
        tags: Default::default(),
        config: cfg,
        owner: Default::default(),
        dirs,
    })
}

#[cfg(test)]
mod place_tests {
    use super::*;

    /// The same name on every computer: with an account or without, and by whatever address it was cloned.
    #[test]
    fn a_repository_is_called_by_the_host_its_pages_are_on() {
        let dir = tempfile::tempdir().unwrap();
        let sh = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(dir.path())
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            )
        };
        sh(&["init", "-q"]);
        sh(&["remote", "add", "origin", "x"]);
        let github = "[[connections]]\nprovider = \"github\"\n";
        let own = |host: &str| format!("{github}host = \"{host}\"\n");
        for (origin, config, host) in [
            ("git@github.com:acme/webapp.git", "", "github.com"),
            ("ssh://git@ssh.github.com:443/acme/webapp.git", "", "github.com"),
            ("git@github-work:acme/webapp.git", "", "github.com"),
            ("git@github.com-work:acme/webapp.git", "", "github.com"),
            ("git@github-work:acme/webapp.git", github, "github.com"),
            ("git@github.acme.dev:acme/webapp.git", "", "github.acme.dev"),
            (
                "git@github-ssh.acme.dev:acme/webapp.git",
                &own("https://github.acme.dev:8443/api"),
                "github.acme.dev",
            ),
            ("git@code.acme.dev:acme/webapp.git", github, "code.acme.dev"),
        ] {
            sh(&["remote", "set-url", "origin", origin]);
            let (git, cfg) = (Git::open(dir.path()).unwrap(), Config::parse(config).unwrap());
            let place = place(&cfg, &git.repository().unwrap(), Some(&git));
            assert_eq!(
                (place.host(), place.repo.full_name().as_str()),
                (host, "acme/webapp"),
                "{origin} {config}"
            );
        }
    }
}
