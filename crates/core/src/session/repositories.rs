use anyhow::{Result, bail, ensure};

use super::connect::{SCAN_DEPTH, clone_of};
use super::{discover, entry_at, local_picks, one_for_each_clone};
use crate::config::{self, Config, Connection, NoConnection, PickedRepo, RepoRef, Unusable};
use crate::forge::probe::{Identity, ProbeError, probe};
use crate::forge::{ProviderKind, access, expiry};
use crate::git::{Checkout, Git, scan};
use crate::trace::timed;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Added,
    Hidden,
    Found,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Need {
    Account(Option<ProviderKind>),
    WhichAccount(Vec<String>),
    /// Its own connection is gone, signed out or on another host: no other reads it instead.
    Connection(String, Unusable),
    Clone,
}

#[derive(Debug, Clone)]
pub struct Listed {
    pub repo: RepoRef,
    pub place: Place,
    pub connection: Option<String>,
    pub path: Option<std::path::PathBuf>,
    pub checkouts: Vec<Checkout>,
    pub needs: Vec<Need>,
}

pub fn repositories(cfg: &Config) -> Vec<Listed> {
    let found = discover(cfg);
    let new = local_picks(cfg, &found);
    let had = one_for_each_clone(&cfg.repos).into_iter();
    let had = had.map(|p| (if p.hidden { Place::Hidden } else { Place::Added }, p));
    let mut all: Vec<Listed> =
        had.chain(new.iter().map(|p| (Place::Found, p))).map(|(at, p)| listed(cfg, &found, at, p)).collect();
    all.sort_by_key(|l| (l.place == Place::Hidden, l.repo.repo.to_lowercase(), l.repo.full_name()));
    all
}

fn listed(cfg: &Config, found: &[Checkout], place: Place, picked: &PickedRepo) -> Listed {
    let checkouts: Vec<Checkout> = scan::checkouts_of(found, &picked.repo).into_iter().cloned().collect();
    let path = picked.cloned_at();
    let path = path.or_else(|| clone_of(cfg.binding(&picked.repo, None).ok().as_ref(), found, &picked.repo));
    let connection = match (&place, &picked.connection) {
        (Place::Found, Some(id)) => Ok(Some(id.clone())),
        _ => read_by(cfg, &picked.repo, picked.path.as_deref()),
    };
    let mut needs: Vec<Need> = connection.as_ref().err().cloned().into_iter().collect();
    if path.is_none() {
        needs.push(Need::Clone);
    }
    let connection = connection.ok().flatten();
    Listed { repo: picked.repo.clone(), place, connection, path, checkouts, needs }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cloned {
    /// Its name on its host, or `is_local()` where it has none.
    pub repo: RepoRef,
    /// The clone itself, or a worktree of it where the clone was not found.
    pub path: std::path::PathBuf,
    /// All its clones and worktrees that were found, that one first.
    pub checkouts: Vec<Checkout>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OnThisComputer {
    /// By name.
    pub repositories: Vec<Cloned>,
}

impl OnThisComputer {
    pub fn checkouts(self) -> Vec<Checkout> {
        self.repositories.into_iter().flat_map(|c| c.checkouts).collect()
    }
}

/// The repositories cloned on this computer, whether picked or not: those in the places, the picked ones,
/// and what a look through the home finds (`scan::Limits`). It reads folders and asks nobody: a few milliseconds, at
/// most about two seconds. Call it off the window's thread.
pub fn on_this_computer(cfg: &Config) -> OnThisComputer {
    let mut all = discover(cfg);
    let home = crate::brand::home().map_or(Vec::new(), |home| {
        timed("look through the home", || scan::look_through(&home, &scan::Limits::of_a_home()))
    });
    for found in home {
        if !all.iter().any(|c| c.path == found.path) {
            all.push(found);
        }
    }
    each_once(all)
}

/// The same for a folder a person named, which may be a clone itself.
pub fn in_folder(folder: &std::path::Path) -> OnThisComputer {
    let mut all = scan::look_through(folder, &scan::Limits::of_a_home());
    all.extend(scan::checkout_at(folder));
    each_once(all)
}

fn each_once(mut all: Vec<Checkout>) -> OnThisComputer {
    let mut repositories: Vec<Cloned> = Vec::new();
    all.sort_by_key(|c| (c.worktree, c.path.clone()));
    for c in all {
        match repositories.iter_mut().find(|had| had.repo.same(&c.repo)) {
            Some(had) => had.checkouts.push(c),
            None => {
                repositories.push(Cloned { repo: c.repo.clone(), path: c.path.clone(), checkouts: vec![c] })
            }
        }
    }
    repositories.sort_by_key(|c| (c.repo.repo.to_lowercase(), c.repo.full_name()));
    OnThisComputer { repositories }
}

pub fn reader(cfg: &Config, repo: &RepoRef) -> Result<Option<String>, Need> {
    read_by(cfg, repo, None)
}

fn read_by(cfg: &Config, repo: &RepoRef, clone: Option<&std::path::Path>) -> Result<Option<String>, Need> {
    if repo.is_local() {
        return Ok(None);
    }
    match cfg.connection_at(repo, clone) {
        Ok(conn) => Ok(Some(conn.id())),
        Err(NoConnection::Missing) => {
            Err(Need::Account(repo.provider.or_else(|| cfg.picked(repo).and_then(|p| p.repo.provider))))
        }
        Err(NoConnection::Ambiguous(could)) => {
            Err(Need::WhichAccount(could.iter().map(Connection::id).collect()))
        }
        Err(NoConnection::Unusable(id, why)) => Err(Need::Connection(id, why)),
    }
}

/// The clone of `repo`, which `reads` reads: the one on the list, else one in the home.
pub fn cloned_at(cfg: &Config, repo: &RepoRef, reads: &Connection) -> Option<std::path::PathBuf> {
    let picked = cfg.picked(repo).and_then(PickedRepo::cloned_at);
    picked.or_else(|| clone_of(Some(reads), &on_this_computer(cfg).checkouts(), repo))
}

pub fn add_checkout(path: &std::path::Path, connection: Option<&str>) -> Result<RepoRef> {
    let path = config::expand_home(path);
    ensure!(!path.as_os_str().is_empty(), "enter a repository directory");
    let git = Git::open(&path)?;
    let repo = git.repository()?;
    let cfg = Config::load()?;
    if let Some(conn) = cfg.configured().iter().find(|c| Some(c.id().as_str()) == connection)
        && let Some(host) = repo.provider.filter(|host| !repo.is_local() && *host != conn.provider)
    {
        bail!(
            "{} is on {}, and {} is a {} account",
            repo.full_name(),
            host.label(),
            conn.id(),
            conn.provider.label()
        );
    }
    let had = entry_at(&cfg.repos, &repo).or_else(|| cfg.picked(&repo));
    let common = git.git_common_dir();
    let clone = common.parent().filter(|_| common.file_name().is_some_and(|n| n == ".git"));
    let root = clone.unwrap_or(git.root()).to_path_buf();
    let kept = had.and_then(PickedRepo::cloned_at).filter(|at| scan::itself(at) == scan::itself(&root));
    let path = kept.unwrap_or_else(|| root.clone());
    let connection = connection
        .map(str::to_string)
        .or_else(|| had.and_then(|p| p.connection.clone()))
        .or_else(|| cfg.binding(&repo, Some(&root)).ok().map(|c| c.id()));
    let entry = had.cloned().unwrap_or_else(|| PickedRepo::of(repo));
    let added = entry.repo.clone();
    Config::pick_repo(&PickedRepo { path: Some(path), connection, hidden: false, ..entry })?;
    Ok(added)
}

/// Makes `folder`, which is no clone and holds some, a place: they join the list, and so does what is cloned there
/// later.
pub fn add_place(folder: &std::path::Path) -> Result<Added> {
    let folder = whole_path(folder)?;
    ensure!(is_place(&folder), "there is no clone in {}", config::home_short(&folder));
    Config::write_place(&folder, true)?;
    let cfg = Config::load()?;
    let found = discover(&cfg);
    let picks = local_picks(&cfg, &found);
    Config::pick_repos(&picks)?;
    let listed = |r: &RepoRef| cfg.repos.iter().chain(&picks).any(|p| p.repo.same(r));
    let of_none = found.iter().filter(|c| c.path.starts_with(&folder) && !listed(&c.repo));
    let left: std::collections::BTreeSet<String> = of_none.map(|c| c.repo.full_name()).collect();
    let repos = picks.into_iter().map(|p| p.repo).collect();
    Ok(Added { place: Some(folder), repos, left: left.into_iter().collect() })
}

/// What a folder brought to the list.
pub struct Added {
    /// The folder, where it is one of clones.
    pub place: Option<std::path::PathBuf>,
    pub repos: Vec<RepoRef>,
    /// The clones in it that stay off the list, as no account here is theirs.
    pub left: Vec<String>,
}

impl Added {
    pub fn left_out(&self) -> Option<String> {
        let (n, names) = (self.left.len(), crate::text::some(&self.left, 4));
        let are = crate::text::one_or(n, "is", "are");
        (n > 0).then(|| {
            format!(
                "{names} {are} not added: no account here is set up for {}",
                crate::text::one_or(n, "it", "them")
            )
        })
    }
}

/// `folder` as a place is written, with no `.` or `..` in it. A link on the way stays one.
pub fn whole_path(folder: &std::path::Path) -> Result<std::path::PathBuf> {
    let folder = std::path::absolute(config::expand_home(folder))?;
    match folder.components().any(|c| c == std::path::Component::ParentDir) {
        true => Ok(folder.canonicalize()?),
        false => Ok(folder),
    }
}

/// Whether `folder` is no clone and holds some.
pub fn is_place(folder: &std::path::Path) -> bool {
    let found = scan::scan(folder, SCAN_DEPTH);
    !found.is_empty() && found.iter().all(|c| c.path != folder)
}

/// Adds the clone at `path`, or, where it is a folder of clones, makes it a place.
pub fn add_folder(path: &std::path::Path) -> Result<Added> {
    match is_place(&config::expand_home(path)) {
        true => add_place(path),
        false => {
            add_checkout(path, None).map(|repo| Added { place: None, repos: vec![repo], left: Vec::new() })
        }
    }
}

#[derive(Debug)]
pub struct Connected {
    pub identity: Identity,
    pub tracker: Option<String>,
    pub renewed: bool,
    /// The connection as saved: its id settled, the tracker's borrowed email filled in.
    pub connection: Connection,
}

/// Check `conn`'s token, and its tracker's, then save it: over `editing` when it is that
/// connection, else as a new one beside the others.
pub fn connect_account(
    conn: &Connection,
    editing: Option<&str>,
    here: Option<RepoRef>,
) -> Result<Connected, ProbeError> {
    let failed = |e: anyhow::Error| ProbeError::Other(format!("{e:#}"));
    let cfg = Config::load().map_err(failed)?;
    let conn = conn.clone().with_tracker_email(&cfg.connections());
    let (kind, id) = (conn.provider, conn.id());
    let here = here.filter(|r| cfg.binding(r, None).is_ok_and(|c| c.id() == id));
    let identity = timed(format!("probe {kind}"), || probe(kind, &conn.auth, here.as_ref()))?;
    let tracker = match &conn.tracker {
        None => None,
        Some(t) => {
            let who = crate::tracker::connect_with(t, conn.auth.email.as_deref())
                .and_then(|tracker| timed(format!("probe {}", t.provider), || tracker.whoami()))
                .map_err(|e| ProbeError::Other(format!("{}: {e:#}", t.provider)))?;
            Some(format!("{} as {who}", t.provider))
        }
    };
    let connection = match editing {
        None => Config::add_connection(&conn),
        Some(old) => Config::update_connection(old, &conn),
    }
    .map_err(failed)?;
    let id = connection.id();
    let renewed = expiry::clear(&id) | expiry::clear(&crate::tracker::latch_of(&connection));
    // A GitHub token's permissions are edited in place: saving it again lifts a refusal.
    access::forget(&id);
    if let Some(scopes) = &identity.scopes {
        access::scopes(&id, scopes.clone());
    }
    Ok(Connected { identity, tracker, renewed, connection })
}
