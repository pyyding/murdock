use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::forge::{MergeStrategy, ProviderKind};
use crate::git::scan::origin_at;
use crate::order::Order;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub connections: Vec<Connection>,
    /// `MURDOCK_<HOST>_TOKEN` tokens of this run (`token_env`): each stands as a connection of its
    /// host, only while the file sets up none there. It never signs in an entry of the file.
    #[serde(skip)]
    pub env_tokens: BTreeMap<ProviderKind, String>,
    #[serde(default)]
    pub repos: Vec<PickedRepo>,
    /// Folders of this computer: a clone in one joins the list by itself. They belong to no account, and go to no
    /// other computer.
    #[serde(default)]
    pub places: Vec<PathBuf>,
    /// `read_origins`, by the path as an entry has it.
    #[serde(skip)]
    pub origins: BTreeMap<PathBuf, Option<String>>,
    pub merge: Option<String>,
    #[serde(default)]
    pub checks: BTreeMap<String, crate::check::Checker>,
    #[serde(default)]
    pub ui: Ui,
    #[serde(default)]
    pub review: crate::review::settings::Layer,
    #[serde(default)]
    pub workflow: crate::setup::Layer,
    #[serde(default)]
    pub t3: T3,
    #[serde(default)]
    pub keys: BTreeMap<String, Keys>,
    /// The repositories a person lets the languages' own tools run for, as far as `exact::allowed` counts them.
    #[serde(default)]
    pub runs_tools_in: Vec<crate::intel::exact::Repository>,
    /// Those a person said no for, or took the yes back for: nobody asks there by themselves.
    #[serde(default)]
    pub runs_no_tools_in: Vec<crate::intel::exact::Repository>,
    /// The tools that a person named themselves and lets run, for each repository.
    #[serde(default)]
    pub runs_own_tools: Vec<crate::intel::exact::Rows>,
    /// The names of libraries that a person lets their registry be told, for each repository.
    #[serde(default)]
    pub tells_names: Vec<crate::intel::deps::library::Told>,
    /// Whether the person's other computers may ask this one for its accounts and settings (`remote::bring`). On
    /// until turned off, and each answer is a yes of its own.
    pub sends_setup: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct T3 {
    #[serde(default = "on")]
    pub enabled: bool,
}

impl Default for T3 {
    fn default() -> Self {
        Self { enabled: true }
    }
}

fn on() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Keys {
    One(String),
    Many(Vec<String>),
}

impl Keys {
    pub fn all(&self) -> Vec<&str> {
        match self {
            Keys::One(k) => vec![k.as_str()],
            Keys::Many(ks) => ks.iter().map(String::as_str).collect(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Ui {
    pub auto_packs: Option<bool>,
    /// Fetch the code of one library that is not here when a name of it is clicked. On until turned off.
    pub fetch_libraries: Option<bool>,
    pub auto_update: Option<bool>,
    pub updates: Option<String>,
    pub crash_reports: Option<String>,
    #[serde(default)]
    pub favourites: Vec<RepoRef>,
    #[serde(default)]
    pub order: Order,
    pub theme: Option<String>,
    pub editor: Option<String>,
    pub editor_command: Option<String>,
    pub file_list_width: Option<u32>,
    pub editor_width: Option<u32>,
    /// The artifacts panel beside a pull request's page, as it was last opened, closed and dragged. Absent,
    /// the window's width says.
    pub artifacts_open: Option<bool>,
    pub artifacts_width: Option<u32>,
    #[serde(default)]
    pub suggestions: Suggestions,
    /// On Linux, draw an artifact's page on the graphics card, which opens its device to the page's
    /// programs. On until turned off.
    pub pages_on_graphics_card: Option<bool>,
}

const RELEASES: &str = "releases";

impl Ui {
    pub fn auto_packs(&self) -> bool {
        self.auto_packs != Some(false)
    }

    pub fn fetch_libraries(&self) -> bool {
        self.fetch_libraries != Some(false)
    }

    pub fn auto_update(&self) -> bool {
        self.auto_update != Some(false)
    }

    pub fn updates_from_checkout(&self) -> bool {
        self.updates.as_deref() != Some(RELEASES)
    }

    pub fn set_updates_from_checkout(&mut self, on: bool) {
        self.updates = (!on).then(|| RELEASES.into());
    }

    pub fn pages_on_graphics_card(&self) -> bool {
        self.pages_on_graphics_card != Some(false)
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Suggestions {
    #[serde(default)]
    pub branches: bool,
    #[serde(default)]
    pub pull_requests: bool,
    #[serde(default)]
    pub remove_worktrees: bool,
}

impl Suggestions {
    /// As `write_suggestion` has it read back.
    pub fn set(&mut self, key: &str, on: bool) {
        match key {
            "branches" => self.branches = on,
            "pull_requests" => self.pull_requests = on,
            "remove_worktrees" => self.remove_worktrees = on,
            _ => debug_assert!(false, "no suggestion is named {key}"),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ProviderAuth {
    pub token: Option<String>,
    pub email: Option<String>,
    pub host: Option<String>,
}

impl ProviderAuth {
    pub fn has_token(&self) -> bool {
        self.token.as_deref().is_some_and(|t| !t.is_empty())
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Connection {
    pub name: Option<String>,
    pub provider: ProviderKind,
    #[serde(flatten)]
    pub auth: ProviderAuth,
    #[serde(default)]
    pub workspaces: Vec<String>,
    pub tracker: Option<TrackerConfig>,
    pub artifacts: Option<crate::artifact_files::AdapterConfig>,
    /// Whether pictures and artifacts go to the repository's Downloads on Bitbucket, which everyone who can
    /// read the repository reads (`docs/artifact-adapters.md`). Not said, `artifact_files::goes` decides.
    pub downloads: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct TrackerConfig {
    pub provider: crate::tracker::TrackerKind,
    pub site: Option<String>,
    pub email: Option<String>,
    pub token: Option<String>,
}

impl Connection {
    /// The host that its pages are on. The setting is where the API answers: it may have a scheme and a port.
    pub fn web_host(&self) -> Option<&str> {
        let host = self.auth.host.as_deref().filter(|h| !self.provider.is_public(Some(h)));
        let host = host.map(|h| h.split_once("://").map_or(h, |(_, h)| h));
        let host = host.and_then(|h| h.split(['/', ':']).next()).filter(|h| !h.is_empty());
        host.or_else(|| self.provider.web())
    }

    pub fn id(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.provider.to_string())
    }

    /// Whether a clone from `address` is of this account's host. `None` where that cannot be known: over SSH a name
    /// may be another one for it, which this computer alone knows. One with no dot is no host there, so the
    /// repository's provider is all there is to go by.
    pub fn serves(&self, address: &str) -> Option<bool> {
        let host = crate::git::remote_host(address)?;
        let ssh = !address.trim_start().to_ascii_lowercase().starts_with("http");
        // `ssh.github.com`, and `github.com-work`, a name in this computer's SSH settings.
        let is = |web: &str| {
            host == web
                || host.strip_suffix(web).is_some_and(|sub| sub.ends_with('.'))
                || (ssh && host.strip_prefix(web).is_some_and(|more| more.starts_with('-')))
        };
        if self.web_host().is_some_and(|web| is(&web.to_ascii_lowercase())) || (ssh && !host.contains('.')) {
            return Some(true);
        }
        let public = ProviderKind::ALL.into_iter().filter_map(ProviderKind::web).any(is);
        (!ssh || public).then_some(false)
    }

    fn names_workspace(&self, workspace: &str) -> bool {
        self.workspaces.iter().any(|w| w.eq_ignore_ascii_case(workspace))
    }

    /// The Atlassian account email known for this connection: its own where its host is an
    /// Atlassian one, else the one email the Atlassian connections among `all` agree on. Two
    /// accounts with two emails are not guessed between.
    pub fn atlassian_email<'a>(&'a self, all: &'a [Connection]) -> Option<&'a str> {
        let own = |c: &'a Connection| {
            crate::forge::registry::info(c.provider)
                .atlassian
                .then_some(c.auth.email.as_deref())
                .flatten()
                .filter(|e| !e.trim().is_empty())
        };
        own(self).or_else(|| {
            let mut emails: Vec<&str> = all.iter().filter_map(own).collect();
            emails.sort_unstable();
            emails.dedup();
            match emails[..] {
                [one] => Some(one),
                _ => None,
            }
        })
    }

    /// Fill a tracker that names no email with the one borrowed from another connection, so what
    /// was borrowed is what is saved. On an Atlassian host the connection's own stays the one.
    pub fn with_tracker_email(mut self, all: &[Connection]) -> Self {
        let borrowed = match &self.tracker {
            _ if crate::forge::registry::info(self.provider).atlassian => None,
            Some(t) if t.email.as_deref().is_none_or(|e| e.trim().is_empty()) => {
                self.atlassian_email(all).map(str::to_string)
            }
            _ => None,
        };
        if let (Some(t), Some(email)) = (self.tracker.as_mut(), borrowed) {
            t.email = Some(email);
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoConnection {
    Missing,
    Ambiguous(Vec<Connection>),
    /// The repository is bound to this connection, and it cannot read it now.
    Unusable(String, Unusable),
}

/// Why the connection a repository is bound to cannot read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unusable {
    /// No connection of that name is set up any more.
    Gone,
    /// It is set up, but its token could not be read from the secret store.
    SignedOut,
    /// The `[[repos]]` entry names a connection to another host.
    OtherHost,
}

impl NoConnection {
    /// What a person reads about `repo` that no connection reads, with what puts it right.
    pub fn says(&self, repo: &RepoRef) -> String {
        let name = repo.full_name();
        match self {
            NoConnection::Missing => format!("no connection reads {name}: add one in Settings"),
            NoConnection::Ambiguous(could) if let [one] = &could[..] => format!(
                "it is not known whether {} reads {name}: choose it in Settings › Repositories if it does",
                one.id()
            ),
            NoConnection::Ambiguous(could) => format!(
                "several connections could read {name} ({}): choose one in Settings › Repositories",
                could.iter().map(Connection::id).collect::<Vec<_>>().join(", ")
            ),
            NoConnection::Unusable(id, why) => {
                let (what, fix) = match why {
                    Unusable::Gone => ("is not set up any more", "add it again under that name in Settings"),
                    Unusable::SignedOut => {
                        ("is signed out", "sign it in again in Settings, where it is listed")
                    }
                    Unusable::OtherHost => ("is on another host", "name its own on its [[repos]] entry"),
                };
                format!(
                    "{name} is read through the connection “{id}”, which {what}. Nothing of it is asked of \
                     the host until then: {fix}, or hide the repository"
                )
            }
        }
    }
}

fn usable(conn: &Connection) -> Result<Connection, NoConnection> {
    match conn.auth.has_token() {
        true => Ok(conn.clone()),
        false => Err(NoConnection::Unusable(conn.id(), Unusable::SignedOut)),
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct RepoRef {
    pub provider: Option<ProviderKind>,
    pub workspace: String,
    pub repo: String,
}

impl RepoRef {
    pub fn local(common: &std::path::Path) -> Self {
        Self::local_named(&common.canonicalize().unwrap_or_else(|_| common.to_path_buf()))
    }

    /// The same by the name alone: nothing on the disk is looked at.
    pub fn local_named(common: &std::path::Path) -> Self {
        let name = common.parent().and_then(|p| p.file_name()).unwrap_or_default();
        Self {
            provider: Some(ProviderKind::Local),
            workspace: common.to_string_lossy().into(),
            repo: name.to_string_lossy().into(),
        }
    }

    pub fn is_local(&self) -> bool {
        self.provider == Some(ProviderKind::Local)
    }

    pub fn workspace_label(&self) -> &str {
        if self.is_local() { "Local" } else { &self.workspace }
    }

    pub fn full_name(&self) -> String {
        if self.is_local() {
            format!("Local/{}", self.repo)
        } else {
            format!("{}/{}", self.workspace, self.repo)
        }
    }

    pub fn same(&self, other: &RepoRef) -> bool {
        if self.is_local() || other.is_local() {
            return self.is_local() && other.is_local() && self.workspace == other.workspace;
        }
        self.workspace.eq_ignore_ascii_case(&other.workspace)
            && self.repo.eq_ignore_ascii_case(&other.repo)
            && (self.provider.is_none() || other.provider.is_none() || self.provider == other.provider)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct PickedRepo {
    #[serde(flatten)]
    pub repo: RepoRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
    pub path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_picks: Option<MergePicks>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<SyncHow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bases: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub default_reviewers: Vec<DefaultReviewer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack_merge: Option<StackMergePrefs>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// One asked on every new pull request, in a repository whose host has no list of its own.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct DefaultReviewer {
    /// The host's id for the account, which is what it is sent.
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct StackMergePrefs {
    #[serde(default)]
    pub on: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dismissed: bool,
    #[serde(default)]
    pub commits: Commits,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checked: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Commits {
    #[default]
    One,
    Every,
}

impl Commits {
    pub fn as_str(self) -> &'static str {
        match self {
            Commits::One => "one",
            Commits::Every => "every",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SyncHow {
    #[default]
    Rebase,
    Merge,
}

impl SyncHow {
    pub fn as_str(self) -> &'static str {
        match self {
            SyncHow::Rebase => "rebase",
            SyncHow::Merge => "merge",
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct MergePicks {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategy: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remove_worktree: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_branches: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_tasks: Option<String>,
}

impl MergePicks {
    pub fn strategy(&self) -> Option<MergeStrategy> {
        self.strategy.as_deref().and_then(|s| parse_strategy(s).ok())
    }

    pub fn with_strategy(mut self, strategy: MergeStrategy) -> Self {
        self.strategy = Some(
            match strategy {
                MergeStrategy::Squash => "squash",
                MergeStrategy::MergeCommit => "merge-commit",
                MergeStrategy::FastForward => "fast-forward",
                MergeStrategy::Rebase => "rebase",
            }
            .into(),
        );
        self
    }
}

pub(crate) fn parse_strategy(name: &str) -> Result<MergeStrategy> {
    let key: String = name.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    match key.as_str() {
        "squash" => Ok(MergeStrategy::Squash),
        "merge" | "mergecommit" => Ok(MergeStrategy::MergeCommit),
        "ff" | "fastforward" => Ok(MergeStrategy::FastForward),
        "rebase" => Ok(MergeStrategy::Rebase),
        _ => {
            bail!("config: unknown merge strategy `{name}`; use squash, merge-commit, fast-forward or rebase")
        }
    }
}

impl PickedRepo {
    pub fn of(repo: RepoRef) -> Self {
        Self {
            repo,
            connection: None,
            path: None,
            merge_picks: None,
            sync: None,
            bases: Vec::new(),
            default_reviewers: Vec::new(),
            stack_merge: None,
            hidden: false,
        }
    }

    pub fn cloned_at(&self) -> Option<PathBuf> {
        self.cloned_under(crate::brand::home())
    }

    fn cloned_under(&self, home: Option<PathBuf>) -> Option<PathBuf> {
        let path = expand_to(self.path.as_deref()?, home);
        (path.join(".git").exists() || crate::git::layout::is_admin(&path)).then_some(path)
    }
}

pub fn expand_home(path: &std::path::Path) -> PathBuf {
    expand_to(path, crate::brand::home())
}

/// `path` as a person types it: under the home folder it starts `~`, which `expand_home` reads.
pub fn home_short(path: &std::path::Path) -> String {
    shorten_to(path, crate::brand::home())
}

fn shorten_to(path: &std::path::Path, home: Option<PathBuf>) -> String {
    match home.as_deref().and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

fn expand_to(path: &std::path::Path, home: Option<PathBuf>) -> PathBuf {
    let Ok(rest) = path.strip_prefix("~") else { return path.to_path_buf() };
    match home {
        Some(home) => home.join(rest),
        None => path.to_path_buf(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    written: Option<std::time::SystemTime>,
    len: u64,
}

struct Parsed {
    path: PathBuf,
    stamp: Stamp,
    config: Config,
}

fn last_parsed() -> &'static std::sync::Mutex<Option<Parsed>> {
    static PARSED: std::sync::OnceLock<std::sync::Mutex<Option<Parsed>>> = std::sync::OnceLock::new();
    PARSED.get_or_init(Default::default)
}

fn at_home(write: impl FnOnce(&std::path::Path) -> Result<()>) -> Result<PathBuf> {
    let path = default_path().with_context(crate::brand::no_home)?;
    write(&path)?;
    Ok(path)
}

pub fn default_path() -> Option<PathBuf> {
    crate::brand::config_dir().map(|d| d.join("config.toml"))
}

fn secret(account: &str) -> Option<String> {
    match crate::secrets::get(account) {
        Ok(found) => found.filter(|t| !t.is_empty()),
        Err(e) => {
            tracing::warn!(target: "murdock::secrets", "{account}: {e:#}");
            None
        }
    }
}

pub fn token_env(kind: ProviderKind) -> String {
    format!("{}{}_TOKEN", crate::brand::ENV_PREFIX, kind.to_string().to_uppercase())
}

impl Config {
    pub fn load() -> Result<Self> {
        crate::trace::note_read("config");
        let path = default_path().with_context(crate::brand::no_home)?;
        let stamp = match std::fs::metadata(&path) {
            Ok(m) => Stamp { written: m.modified().ok(), len: m.len() },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default().with_env()),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        let unchanged = |p: &&Parsed| p.path == path && p.stamp == stamp && stamp.written.is_some();
        let cfg = last_parsed()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(unchanged)
            .map(|p| p.config.clone());
        let cfg = match cfg {
            Some(cfg) => cfg,
            None => {
                let text =
                    std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
                let mut config = Self::parse(&text).with_context(|| format!("parsing {}", path.display()))?;
                config.read_origins(|_| true);
                *last_parsed().lock().unwrap_or_else(|e| e.into_inner()) =
                    Some(Parsed { path, stamp, config: config.clone() });
                config
            }
        };
        Ok(cfg.with_secrets().with_env())
    }

    fn with_secrets(mut self) -> Self {
        for conn in &mut self.connections {
            let id = conn.id();
            conn.auth.token = secret(&crate::secrets::forge_account(&id));
            if let Some(t) = conn.tracker.as_mut() {
                t.token = secret(&crate::secrets::tracker_account(&id));
            }
        }
        self
    }

    pub fn parse(text: &str) -> Result<Self> {
        let mut cfg: Self = toml::from_str(text)?;
        let mut seen: Vec<RepoRef> = Vec::new();
        cfg.repos.retain(|p| {
            let new = !seen.iter().any(|r| r.same(&p.repo));
            if new {
                seen.push(p.repo.clone());
            }
            new
        });
        Ok(cfg)
    }

    fn with_env(mut self) -> Self {
        for kind in ProviderKind::ALL {
            if let Ok(t) = std::env::var(token_env(kind))
                && !t.is_empty()
            {
                self.env_tokens.insert(kind, t);
            }
        }
        self
    }

    /// The connections that can read a host now: the configured ones whose token was read.
    pub fn connections(&self) -> Vec<Connection> {
        self.configured().into_iter().filter(|c| c.auth.has_token()).collect()
    }

    /// Every connection the file sets up, signed in or not. A repository is bound to one of these
    /// and to no other, so one whose token is gone is never stood in for by another account.
    pub fn configured(&self) -> Vec<Connection> {
        let mut out: Vec<Connection> = Vec::new();
        for c in &self.connections {
            if !out.iter().any(|o| o.id() == c.id()) {
                out.push(c.clone());
            }
        }
        for (kind, token) in &self.env_tokens {
            if self.connections.iter().any(|c| c.provider == *kind)
                || out.iter().any(|c| c.id() == kind.to_string())
            {
                continue;
            }
            out.push(Connection {
                name: None,
                provider: *kind,
                auth: ProviderAuth { token: Some(token.clone()), ..ProviderAuth::default() },
                workspaces: Vec::new(),
                tracker: None,
                artifacts: None,
                downloads: None,
            });
        }
        out
    }

    /// Whether `conn` is the one an environment token stands as for this run: never saved, never
    /// edited, and named on no repository.
    pub fn from_env(&self, conn: &Connection) -> bool {
        conn.name.is_none()
            && self.env_tokens.contains_key(&conn.provider)
            && !self.connections.iter().any(|c| c.provider == conn.provider)
    }

    pub fn connection(&self, id: &str) -> Option<Connection> {
        self.connections().into_iter().find(|c| c.id() == id)
    }

    pub fn connections_for(&self, kind: ProviderKind) -> Vec<Connection> {
        self.connections().into_iter().filter(|c| c.provider == kind).collect()
    }

    pub fn picked(&self, repo: &RepoRef) -> Option<&PickedRepo> {
        self.repos.iter().find(|p| p.repo.same(repo))
    }

    /// The connection `repo` is read through: its `binding`, when that one is signed in. One that is
    /// gone, signed out or on another host is `Unusable`, never replaced by another account's.
    pub fn connection_of(&self, repo: &RepoRef) -> Result<Connection, NoConnection> {
        self.connection_at(repo, None)
    }

    /// The same for a clone at `path` that no entry names yet.
    pub fn connection_at(
        &self,
        repo: &RepoRef,
        path: Option<&std::path::Path>,
    ) -> Result<Connection, NoConnection> {
        if repo.is_local() {
            return Err(NoConnection::Missing);
        }
        self.binding(repo, path).and_then(|c| usable(&c))
    }

    /// The connection `repo` belongs to, signed in or not: the one its `[[repos]]` entry names, else
    /// the only one on the host that its clone (`path`, or the entry's) came from, else the only one there
    /// that names its workspace. Every place that asks whose a repository or a clone is asks here, so
    /// what one of them saves is what the others read. A repository with no host is nobody's.
    pub fn binding(
        &self,
        repo: &RepoRef,
        path: Option<&std::path::Path>,
    ) -> Result<Connection, NoConnection> {
        let all = self.configured();
        let picked = self.picked(repo);
        let local = repo.is_local();
        let kind = if local { None } else { repo.provider.or_else(|| picked.and_then(|p| p.repo.provider)) };
        if let Some(id) = picked.and_then(|p| p.connection.as_deref()) {
            return match all.into_iter().find(|c| c.id() == id) {
                None => Err(NoConnection::Unusable(id.to_string(), Unusable::Gone)),
                Some(c) if kind.is_some_and(|k| k != c.provider) => {
                    Err(NoConnection::Unusable(id.to_string(), Unusable::OtherHost))
                }
                Some(c) => Ok(c),
            };
        }
        if local {
            return Err(NoConnection::Missing);
        }
        let mut could: Vec<Connection> =
            all.into_iter().filter(|c| kind.is_none_or(|k| c.provider == k)).collect();
        let origin = match (path, picked.and_then(|p| p.path.as_ref())) {
            (Some(path), _) => origin_at(&expand_home(path), repo),
            (None, Some(path)) => match self.origins.get(path) {
                Some(known) => known.clone(),
                None => origin_at(&expand_home(path), repo),
            },
            (None, None) => None,
        };
        if let Some(address) = origin {
            let said = could.iter().map(|c| c.serves(&address)).max().flatten();
            could.retain(|c| c.serves(&address) == said);
            match said {
                Some(true) => {}
                Some(false) => return Err(NoConnection::Missing),
                None if could.is_empty() => {}
                None => return Err(NoConnection::Ambiguous(could)),
            }
        }
        let mut naming = could.iter().filter(|c| c.names_workspace(&repo.workspace));
        match (&could[..], naming.next(), naming.next()) {
            ([], ..) => Err(NoConnection::Missing),
            ([one], ..) | (_, Some(one), None) => Ok(one.clone()),
            _ => Err(NoConnection::Ambiguous(could)),
        }
    }

    /// Reads where the clones came from whose account `binding` works out, so that the window reads no file for it.
    pub(crate) fn read_origins(&mut self, of: impl Fn(&RepoRef) -> bool) {
        let read = |p: &&PickedRepo| {
            p.connection.is_none()
                && !p.repo.is_local()
                && of(&p.repo)
                && p.path.as_ref().is_some_and(|path| !self.origins.contains_key(path))
        };
        let new: Vec<_> = (self.repos.iter().filter(read))
            .filter_map(|p| Some((p.path.clone()?, origin_at(&expand_home(p.path.as_ref()?), &p.repo))))
            .collect();
        self.origins.extend(new);
    }

    pub fn places(&self) -> Vec<PathBuf> {
        self.places.iter().map(|p| expand_home(p)).collect()
    }

    /// Where a new clone of `repo` goes: beside the clones of its owner, where most of them are, else in the one
    /// place there is. `None` where that says no one folder.
    pub fn folder_for(&self, repo: &RepoRef) -> Option<PathBuf> {
        let mut folders: BTreeMap<PathBuf, usize> = BTreeMap::new();
        let its = |p: &&PickedRepo| {
            p.repo.provider == repo.provider && p.repo.workspace.eq_ignore_ascii_case(&repo.workspace)
        };
        for at in self.repos.iter().filter(its).filter_map(PickedRepo::cloned_at) {
            *folders.entry(at.parent()?.to_path_buf()).or_default() += 1;
        }
        let most = folders.values().copied().max();
        let mut there = folders.into_iter().filter(|(_, n)| Some(*n) == most).map(|(at, _)| at);
        let mut places = self.places().into_iter();
        match most {
            Some(_) => there.next().filter(|_| there.next().is_none()),
            None => places.next().filter(|_| places.next().is_none()),
        }
    }

    /// Adds `folder` to the places, or takes it out.
    pub fn write_place(folder: &std::path::Path, on: bool) -> Result<PathBuf> {
        at_home(|path| write_place_to(path, folder, on))
    }

    /// Add `conn` beside the connections there. The id is settled under the config's lock: an
    /// unnamed one whose host is taken becomes `<host>-2` (then `-3` …), a name in use is
    /// refused. Returns the connection as saved.
    pub fn add_connection(conn: &Connection) -> Result<Connection> {
        connection_writes_allowed(crate::brand::made_up_host())?;
        let path = default_path().with_context(crate::brand::no_home)?;
        add_connection_to(&path, conn, &keep_secret)
    }

    /// Save `conn` over the connection called `old`. A new name that is in use is refused; a
    /// rename takes the tokens and the repositories that named `old` with it.
    pub fn update_connection(old: &str, conn: &Connection) -> Result<Connection> {
        connection_writes_allowed(crate::brand::made_up_host())?;
        let path = default_path().with_context(crate::brand::no_home)?;
        update_connection_to(&path, old, conn, &keep_secret)?;
        let new = conn.id();
        if new != old {
            crate::secrets::delete(&crate::secrets::forge_account(old))?;
            crate::secrets::delete(&crate::secrets::tracker_account(old))?;
        }
        Ok(conn.clone())
    }

    /// Every connection id the file holds, whether or not its token can be read.
    pub fn connection_ids() -> Result<Vec<String>> {
        let Some(path) = default_path() else { return Ok(Vec::new()) };
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        let doc: toml_edit::DocumentMut =
            text.parse().with_context(|| format!("parsing {}", path.display()))?;
        Ok(entry_ids(&doc).into_iter().map(|(id, _)| id).collect())
    }

    pub fn drop_connection(id: &str) -> Result<PathBuf> {
        connection_writes_allowed(crate::brand::made_up_host())?;
        let path = default_path().with_context(crate::brand::no_home)?;
        drop_connection_from(&path, id)?;
        crate::secrets::delete(&crate::secrets::forge_account(id))?;
        crate::secrets::delete(&crate::secrets::tracker_account(id))?;
        Ok(path)
    }

    pub fn pick_repo(picked: &PickedRepo) -> Result<PathBuf> {
        Config::pick_repos(std::slice::from_ref(picked))
    }

    /// All of them in one write: a reader never sees some.
    pub fn pick_repos(picked: &[PickedRepo]) -> Result<PathBuf> {
        at_home(|path| edit_config(path, |doc| picked.iter().try_for_each(|p| upsert_repo(doc, p))))
    }

    pub fn show_repo(repo: &RepoRef) -> Result<PathBuf> {
        at_home(|path| show_repo_in(path, repo))
    }

    pub fn shown(&self) -> impl Iterator<Item = &PickedRepo> {
        self.repos.iter().filter(|p| !p.hidden)
    }

    pub fn replace_repo(old: &RepoRef, picked: &PickedRepo) -> Result<PathBuf> {
        let path = default_path().with_context(crate::brand::no_home)?;
        edit_config(&path, |doc| {
            repos_table(doc)?.retain(|t| !table_names(t, old));
            let mut order = Config::parse(&doc.to_string())?.ui.order;
            if order.named().iter().any(|r| r.same(old)) {
                order.rename(old, &picked.repo);
                assign(&mut doc["ui"]["order"], named(order.named()));
            }
            upsert_repo(doc, picked)
        })?;
        Ok(path)
    }

    pub fn hide_repo(repo: &RepoRef) -> Result<PathBuf> {
        at_home(|path| hide_repo_in(path, repo))
    }

    pub fn write_theme(id: &str) -> Result<PathBuf> {
        at_home(|path| write_theme_to(path, id))
    }

    /// The others stand as the file has them now.
    pub fn write_favourite(repo: &RepoRef, starred: bool) -> Result<PathBuf> {
        at_home(|path| write_favourite_to(path, repo, starred))
    }

    /// Changes the order as the file has it now, and gives it back.
    pub fn edit_order(edit: impl FnOnce(&mut Order)) -> Result<Order> {
        edit_order_in(&default_path().with_context(crate::brand::no_home)?, edit)
    }

    pub fn write_editor(id: &str, command: Option<&str>) -> Result<PathBuf> {
        at_home(|path| write_editor_to(path, id, command))
    }

    pub fn write_auto_packs(on: bool) -> Result<PathBuf> {
        Self::write_ui("auto_packs", default_on(on))
    }

    pub fn write_fetch_libraries(on: bool) -> Result<PathBuf> {
        Self::write_ui("fetch_libraries", default_on(on))
    }

    pub fn write_auto_update(on: bool) -> Result<PathBuf> {
        Self::write_ui("auto_update", default_on(on))
    }

    pub fn write_updates_from_checkout(on: bool) -> Result<PathBuf> {
        Self::write_ui("updates", (!on).then(|| RELEASES.into()))
    }

    /// Written also when it is the default: what a page may reach does not change under a person who
    /// picked it.
    pub fn write_pages_on_graphics_card(on: bool) -> Result<PathBuf> {
        Self::write_ui("pages_on_graphics_card", Some(on.into()))
    }

    pub fn write_crash_reports(word: &str) -> Result<PathBuf> {
        Self::write_ui("crash_reports", (word != "ask").then(|| word.into()))
    }

    fn write_ui(key: &str, value: Option<toml_edit::Value>) -> Result<PathBuf> {
        at_home(|path| write_ui_to(path, key, value))
    }

    /// Turn connection `id`'s `downloads` on or off. Both are written: which one holds without the key depends
    /// on what else the connection has.
    pub fn write_downloads(id: &str, on: bool) -> Result<PathBuf> {
        at_home(|path| write_downloads_to(path, id, on))
    }

    /// Have connection `id` upload through the program `run`, or through nothing it names.
    pub fn write_artifacts(id: &str, run: Option<&str>) -> Result<PathBuf> {
        at_home(|path| write_artifacts_to(path, id, run))
    }

    pub fn write_t3(on: bool) -> Result<PathBuf> {
        at_home(|path| write_t3_to(path, on))
    }

    pub fn write_suggestion(key: &str, on: bool) -> Result<PathBuf> {
        at_home(|path| write_suggestion_to(path, key, on))
    }

    pub fn write_review(key: &str, value: Option<toml_edit::Value>) -> Result<PathBuf> {
        at_home(|path| write_review_to(path, key, value.clone()))
    }

    /// As `write_review` has it read back.
    pub fn set_review(&mut self, key: &str, value: Option<Value>) {
        let word = value.as_ref().and_then(|v| v.as_str()).map(|word| toml::Value::String(word.into()));
        match key {
            "order" => self.review.order = word.and_then(|w| w.try_into().ok()),
            "contrast" => self.review.contrast = word.and_then(|w| w.try_into().ok()),
            _ => debug_assert!(false, "review has no {key}"),
        }
    }

    pub fn write_layout(file_list_width: Option<u32>, editor_width: u32) -> Result<PathBuf> {
        at_home(|path| write_layout_to(path, file_list_width, editor_width))
    }

    pub fn write_artifacts_panel(open: Option<bool>, width: Option<u32>) -> Result<PathBuf> {
        at_home(|path| write_artifacts_panel_to(path, open, width))
    }

    pub fn sends_setup(&self) -> bool {
        self.sends_setup != Some(false)
    }

    pub fn write_sends_setup(on: bool) -> Result<PathBuf> {
        at_home(|path| {
            edit_config(path, |doc| {
                field(doc.as_table_mut(), "sends_setup", default_on(on));
                Ok(())
            })
        })
    }

    pub fn merge_strategy(&self) -> Result<Option<MergeStrategy>> {
        let Some(name) = &self.merge else { return Ok(None) };
        parse_strategy(name).map(Some)
    }

    pub fn write_repo_reviewers(repo: &RepoRef, who: &[DefaultReviewer]) -> Result<PathBuf> {
        at_home(|path| write_repo_reviewers_to(path, repo, who))
    }

    pub fn edit_bases(repo: &RepoRef, edit: impl FnOnce(&mut Vec<String>)) -> Result<Vec<String>> {
        let path = default_path().with_context(crate::brand::no_home)?;
        edit_bases_to(&path, repo, edit)
    }

    pub fn write_stack_merge(repo: &RepoRef, prefs: &StackMergePrefs) -> Result<PathBuf> {
        at_home(|path| write_stack_merge_to(path, repo, prefs))
    }

    pub fn write_runs_tools_in(repository: &crate::intel::exact::Repository, on: bool) -> Result<PathBuf> {
        at_home(|path| edit_repository(path, "runs_tools_in", repository, |_| on.then(toml_edit::Table::new)))
    }

    pub fn write_runs_no_tools_in(repository: &crate::intel::exact::Repository, no: bool) -> Result<PathBuf> {
        at_home(|path| {
            edit_repository(path, "runs_no_tools_in", repository, |_| no.then(toml_edit::Table::new))
        })
    }

    /// Lets a row run in the repository, in the place of the one the language had. `tool`: the language, and what
    /// the yes to its row is kept as. None: no such yes any more.
    pub fn write_runs_own_tool(
        repository: &crate::intel::exact::Repository,
        tool: Option<(&str, &str)>,
    ) -> Result<PathBuf> {
        at_home(|path| {
            edit_repository(path, "runs_own_tools", repository, |was| {
                let (language, key) = tool?;
                let was = was.and_then(|was| was.get("tools")?.as_array()).cloned().unwrap_or_default();
                let is_other = |one: &&str| one.split_once(' ').is_some_and(|(name, _)| name != language);
                let mut tools: Vec<&str> = was.iter().filter_map(|v| v.as_str()).filter(is_other).collect();
                tools.push(key);
                let mut table = toml_edit::Table::new();
                table.insert("tools", toml_edit::value(tools.into_iter().collect::<toml_edit::Array>()));
                Some(table)
            })
        })
    }

    /// Adds `name` to what the repository's registries may be told, or, with none, takes all of it away.
    pub fn write_tells_names(
        repository: &crate::intel::exact::Repository,
        name: Option<&str>,
    ) -> Result<PathBuf> {
        at_home(|path| {
            edit_repository(path, "tells_names", repository, |was| {
                let was = was.and_then(|was| was.get("names")?.as_array()).cloned().unwrap_or_default();
                let mut names: std::collections::BTreeSet<&str> =
                    was.iter().filter_map(|v| v.as_str()).collect();
                names.insert(name?);
                let mut table = toml_edit::Table::new();
                table.insert("names", toml_edit::value(names.into_iter().collect::<toml_edit::Array>()));
                Some(table)
            })
        })
    }

    pub fn write_sync(repo: &RepoRef, how: SyncHow) -> Result<PathBuf> {
        at_home(|path| write_sync_to(path, repo, how))
    }

    pub fn write_merge_picks(repo: &RepoRef, picks: &MergePicks) -> Result<PathBuf> {
        at_home(|path| write_merge_picks_to(path, repo, picks))
    }
}

pub fn edit_config(
    path: &std::path::Path,
    edit: impl FnOnce(&mut toml_edit::DocumentMut) -> Result<()>,
) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let resolved = path.canonicalize();
    let path = resolved.as_deref().unwrap_or(path);
    let lock = path.with_extension("lock");
    let lock = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock)
        .with_context(|| format!("creating {}", lock.display()))?;
    lock.lock().with_context(|| format!("locking {}", path.display()))?;
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    if let Err(e) = Config::parse(&text) {
        anyhow::bail!("{} does not parse ({e:#}); fix it by hand first, nothing was saved", path.display());
    }
    let mut doc: toml_edit::DocumentMut =
        text.parse().with_context(|| format!("parsing {}", path.display()))?;
    edit(&mut doc)?;
    let saved = doc.to_string();
    Config::parse(&saved).context("invalid settings, nothing was saved")?;
    crate::secrets::write_private(path, &saved)
}

pub(crate) fn assign(slot: &mut toml_edit::Item, value: impl Into<Value>) {
    let mut value = value.into();
    if let Some(old) = slot.as_value() {
        if old.as_str().is_some() && old.as_str() == value.as_str() {
            return;
        }
        *value.decor_mut() = old.decor().clone();
    }
    *slot = toml_edit::value(value);
}

pub(crate) fn field(table: &mut dyn toml_edit::TableLike, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        assign(table.entry(key).or_insert(toml_edit::Item::None), value);
    } else {
        table.remove(key);
    }
}

fn update_fields<const N: usize>(
    parent: &mut toml_edit::Table,
    key: &str,
    values: [(&str, Option<Value>); N],
) {
    let item = &mut parent[key];
    if !item.is_table_like() {
        assign(item, toml_edit::InlineTable::new());
    }
    let table = item.as_table_like_mut().expect("table above");
    for (name, value) in values {
        field(table, name, value);
    }
    if table.is_empty() {
        parent.remove(key);
    }
}

fn top_table<'a>(
    doc: &'a mut toml_edit::DocumentMut,
    name: &str,
) -> Result<&'a mut dyn toml_edit::TableLike> {
    doc.entry(name)
        .or_insert(toml_edit::Item::Table(toml_edit::Table::new()))
        .as_table_like_mut()
        .with_context(|| format!("config: `{name}` is not a table"))
}

fn default_on(on: bool) -> Option<Value> {
    (!on).then(|| false.into())
}

fn write_ui_to(path: &std::path::Path, key: &str, value: Option<Value>) -> Result<()> {
    edit_config(path, |doc| {
        field(top_table(doc, "ui")?, key, value);
        Ok(())
    })
}

fn repo_entry<'a>(doc: &'a mut toml_edit::DocumentMut, repo: &RepoRef) -> Result<&'a mut toml_edit::Table> {
    repos_table(doc)?
        .iter_mut()
        .find(|t| table_names(t, repo))
        .with_context(|| format!("{} is not a picked repository", repo.full_name()))
}

fn connection_entry<'a>(doc: &'a mut toml_edit::DocumentMut, id: &str) -> Result<&'a mut toml_edit::Table> {
    doc.get_mut("connections")
        .and_then(|c| c.as_array_of_tables_mut())
        .and_then(|c| c.iter_mut().find(|t| id_of(t) == id))
        .with_context(|| format!("there is no connection called “{id}”"))
}

fn write_downloads_to(path: &std::path::Path, id: &str, on: bool) -> Result<()> {
    edit_config(path, |doc| {
        field(connection_entry(doc, id)?, "downloads", Some(on.into()));
        Ok(())
    })
}

fn write_artifacts_to(path: &std::path::Path, id: &str, run: Option<&str>) -> Result<()> {
    edit_config(path, |doc| {
        let artifacts = run.map(|run| toml_edit::InlineTable::from_iter([("run", Value::from(run))]).into());
        field(connection_entry(doc, id)?, "artifacts", artifacts);
        Ok(())
    })
}

pub fn write_place_to(path: &std::path::Path, folder: &std::path::Path, on: bool) -> Result<()> {
    edit_config(path, |doc| {
        let mut places = Config::parse(&doc.to_string())?.places;
        places.retain(|p| expand_home(p) != folder);
        places.extend(on.then(|| home_short(folder).into()));
        let places: toml_edit::Array = places.iter().map(|p| p.display().to_string()).collect();
        field(doc.as_table_mut(), "places", (!places.is_empty()).then(|| places.into()));
        Ok(())
    })
}

fn write_t3_to(path: &std::path::Path, on: bool) -> Result<()> {
    edit_config(path, |doc| {
        field(top_table(doc, "t3")?, "enabled", default_on(on));
        Ok(())
    })
}

pub fn write_theme_to(path: &std::path::Path, id: &str) -> Result<()> {
    edit_config(path, |doc| {
        assign(&mut doc["ui"]["theme"], id);
        Ok(())
    })
}

pub fn hide_repo_in(path: &std::path::Path, repo: &RepoRef) -> Result<()> {
    edit_config(path, |doc| {
        let checked_out =
            Config::parse(&doc.to_string())?.picked(repo).is_some_and(|p| p.cloned_at().is_some());
        let repos = repos_table(doc)?;
        if checked_out {
            if let Some(entry) = repos.iter_mut().find(|t| table_names(t, repo)) {
                assign(&mut entry["hidden"], true);
            }
        } else {
            repos.retain(|t| !table_names(t, repo));
        }
        if let Some(favourites) =
            doc.get_mut("ui").and_then(|ui| ui.get_mut("favourites")).and_then(|f| f.as_array_mut())
        {
            favourites.retain(|v| {
                let Some(t) = v.as_inline_table() else { return true };
                !table_names(&t.clone().into_table(), repo)
            });
        }
        Ok(())
    })
}

pub fn show_repo_in(path: &std::path::Path, repo: &RepoRef) -> Result<()> {
    edit_config(path, |doc| {
        let entry = repo_entry(doc, repo)?;
        entry.remove("hidden");
        Ok(())
    })
}

pub(crate) fn named(repos: &[RepoRef]) -> toml_edit::Array {
    let entry = |repo: &RepoRef| {
        let mut entry = toml_edit::InlineTable::new();
        if let Some(provider) = repo.provider {
            entry.insert("provider", provider.to_string().into());
        }
        entry.insert("workspace", repo.workspace.clone().into());
        entry.insert("repo", repo.repo.clone().into());
        entry
    };
    repos.iter().map(entry).collect()
}

/// Puts `repo` last among `favourites`, or takes it out.
pub fn star(favourites: &mut Vec<RepoRef>, repo: &RepoRef, starred: bool) {
    favourites.retain(|r| !r.same(repo));
    favourites.extend(starred.then(|| repo.clone()));
}

pub fn write_favourite_to(path: &std::path::Path, repo: &RepoRef, starred: bool) -> Result<()> {
    edit_config(path, |doc| {
        let mut favourites = Config::parse(&doc.to_string())?.ui.favourites;
        star(&mut favourites, repo, starred);
        assign(&mut doc["ui"]["favourites"], named(&favourites));
        Ok(())
    })
}

pub fn edit_order_in(path: &std::path::Path, edit: impl FnOnce(&mut Order)) -> Result<Order> {
    let mut order = Order::default();
    edit_config(path, |doc| {
        order = Config::parse(&doc.to_string())?.ui.order;
        let was = order.clone();
        edit(&mut order);
        if order != was {
            assign(&mut doc["ui"]["order"], named(order.named()));
        }
        Ok(())
    })?;
    Ok(order)
}

pub fn write_editor_to(path: &std::path::Path, id: &str, command: Option<&str>) -> Result<()> {
    edit_config(path, |doc| {
        assign(&mut doc["ui"]["editor"], id);
        match command.map(str::trim).filter(|c| !c.is_empty()) {
            Some(c) => assign(&mut doc["ui"]["editor_command"], c),
            None => {
                if let Some(ui) = doc["ui"].as_table_like_mut() {
                    ui.remove("editor_command");
                }
            }
        }
        Ok(())
    })
}

pub fn write_layout_to(
    path: &std::path::Path,
    file_list_width: Option<u32>,
    editor_width: u32,
) -> Result<()> {
    edit_config(path, |doc| {
        match file_list_width {
            Some(w) => assign(&mut doc["ui"]["file_list_width"], i64::from(w)),
            None => drop(doc["ui"].as_table_like_mut().and_then(|ui| ui.remove("file_list_width"))),
        }
        assign(&mut doc["ui"]["editor_width"], i64::from(editor_width));
        Ok(())
    })
}

pub fn write_artifacts_panel_to(
    path: &std::path::Path,
    open: Option<bool>,
    width: Option<u32>,
) -> Result<()> {
    edit_config(path, |doc| {
        let held = [
            ("artifacts_open", open.map(toml_edit::Value::from)),
            ("artifacts_width", width.map(|w| i64::from(w).into())),
        ];
        for (key, value) in held {
            match value {
                Some(value) => assign(&mut doc["ui"][key], value),
                None => {
                    if let Some(ui) = doc.get_mut("ui").and_then(|u| u.as_table_like_mut()) {
                        ui.remove(key);
                    }
                }
            }
        }
        Ok(())
    })
}

/// All but the tokens, which are no part of the file: one an old entry holds goes.
fn put_connection(doc: &mut toml_edit::DocumentMut, conn: &Connection) -> Result<()> {
    let id = conn.id();
    let connections = doc
        .entry("connections")
        .or_insert(toml_edit::Item::ArrayOfTables(toml_edit::ArrayOfTables::new()))
        .as_array_of_tables_mut()
        .context("config: `connections` is not an array of tables")?;
    let found = connections.iter().position(|t| id_of(t) == id);
    let at = match found {
        Some(at) => at,
        None => {
            connections.push(toml_edit::Table::new());
            connections.len() - 1
        }
    };
    let entry = connections.get_mut(at).expect("present");
    assign(&mut entry["provider"], conn.provider.to_string());
    match conn.workspaces.as_slice() {
        [] => {
            entry.remove("workspaces");
        }
        names => {
            let mut array = toml_edit::Array::new();
            for name in names {
                array.push(name.as_str());
            }
            assign(&mut entry["workspaces"], array);
        }
    }
    let fields = [
        ("name", conn.name.as_deref()),
        ("email", conn.auth.email.as_deref()),
        ("token", None),
        ("host", conn.auth.host.as_deref()),
    ];
    for (key, value) in fields {
        match value.filter(|v| !v.is_empty()) {
            Some(v) => assign(&mut entry[key], v),
            None => {
                entry.remove(key);
            }
        }
    }
    match &conn.tracker {
        None => {
            entry.remove("tracker");
        }
        Some(t) => {
            let text = |s: &Option<String>| s.as_deref().filter(|v| !v.is_empty()).map(Value::from);
            update_fields(
                entry,
                "tracker",
                [
                    ("provider", Some(t.provider.to_string().to_lowercase().into())),
                    ("site", text(&t.site)),
                    ("email", text(&t.email)),
                    ("token", None),
                ],
            );
        }
    }
    Ok(())
}

/// The made-up host takes any token, so a connection saved with it in the person's own home
/// would write over their real token (`brand::made_up_host`).
pub(crate) fn connection_writes_allowed(made_up_host: bool) -> Result<()> {
    if made_up_host {
        bail!("the made-up host saves no connection in your own home: run it with a HOME of its own");
    }
    Ok(())
}

/// Each `[[connections]]` entry the file names, by name or host, with its host.
pub(crate) fn entry_ids(doc: &toml_edit::DocumentMut) -> Vec<(String, String)> {
    let mut ids: Vec<(String, String)> = Vec::new();
    if let Some(connections) = doc.get("connections").and_then(|c| c.as_array_of_tables()) {
        for t in connections {
            let id = id_of(t);
            if !ids.iter().any(|(had, _)| had == id) {
                ids.push((id.to_string(), provider_of(t).to_string()));
            }
        }
    }
    ids
}

/// How a token is kept: the secret store, or in a test one that can fail.
type KeepSecret<'a> = &'a dyn Fn(&str, &str) -> Result<()>;

fn keep_secret(account: &str, value: &str) -> Result<()> {
    crate::secrets::set(account, value).map(|_| ())
}

/// Keep `conn`'s tokens under its id, those not given carried from `was`'s. Run under the
/// config's lock before the file is written, so a store that refuses leaves the file as it was;
/// `was`'s are taken out only once the file names the new id.
fn put_secrets(conn: &Connection, was: Option<&str>, keep: KeepSecret) -> Result<()> {
    let id = conn.id();
    let carried = |account: String, given: Option<&str>| -> Result<String> {
        Ok(match given.filter(|t| !t.is_empty()) {
            Some(t) => t.to_string(),
            None => crate::secrets::get(&account)?.unwrap_or_default(),
        })
    };
    let old = was.unwrap_or(&id);
    let token = carried(crate::secrets::forge_account(old), conn.auth.token.as_deref())?;
    let tracker = match &conn.tracker {
        None => String::new(),
        Some(t) => carried(crate::secrets::tracker_account(old), t.token.as_deref())?,
    };
    keep(&crate::secrets::forge_account(&id), &token)?;
    keep(&crate::secrets::tracker_account(&id), &tracker)
}

pub fn add_connection_to(path: &std::path::Path, conn: &Connection, keep: KeepSecret) -> Result<Connection> {
    let mut added = None;
    edit_config(path, |doc| {
        let ids = entry_ids(doc);
        let taken = |id: &str| ids.iter().any(|(had, _)| had == id);
        let mut conn = conn.clone();
        if taken(&conn.id()) {
            if let Some(name) = &conn.name {
                bail!("a connection called “{name}” is already set up: give this one another name");
            }
            let host = conn.provider.to_string();
            conn.name = (2..).map(|n| format!("{host}-{n}")).find(|n| !taken(n));
        }
        pin_repos(doc)?;
        put_connection(doc, &conn)?;
        put_secrets(&conn, None, keep)?;
        added = Some(conn);
        Ok(())
    })?;
    added.context("the connection was not written")
}

/// Every repository that names no connection is given the one it is bound to now (`binding`), so
/// a connection added, edited or dropped next takes no repository from another: one bound by
/// being its host's only account stays where it was.
pub(crate) fn pin_repos(doc: &mut toml_edit::DocumentMut) -> Result<()> {
    let before = Config::parse(&doc.to_string())?;
    let Some(repos) = doc.get_mut("repos").and_then(|r| r.as_array_of_tables_mut()) else { return Ok(()) };
    for t in repos.iter_mut().filter(|t| t.get("connection").is_none()) {
        let field = |k: &str| t.get(k).and_then(|v| v.as_str()).map(str::to_string);
        let (Some(workspace), Some(name)) = (field("workspace"), field("repo")) else { continue };
        let provider = field("provider").and_then(|p| toml::Value::String(p).try_into().ok());
        let repo = RepoRef { provider, workspace, repo: name };
        let path = field("path").map(PathBuf::from);
        if let Ok(c) = before.binding(&repo, path.as_deref()) {
            assign(&mut t["connection"], c.id());
        }
    }
    Ok(())
}

pub fn update_connection_to(
    path: &std::path::Path,
    old: &str,
    conn: &Connection,
    keep: KeepSecret,
) -> Result<()> {
    edit_config(path, |doc| {
        let ids = entry_ids(doc);
        let new = conn.id();
        if !ids.iter().any(|(id, _)| id == old) {
            bail!("there is no connection called “{old}”");
        }
        if new != old && ids.iter().any(|(id, _)| *id == new) {
            bail!("a connection called “{new}” is already set up: give this one another name");
        }
        pin_repos(doc)?;
        if new != old {
            if let Some(connections) = doc.get_mut("connections").and_then(|c| c.as_array_of_tables_mut()) {
                for t in connections.iter_mut() {
                    if id_of(t) == old {
                        match &conn.name {
                            Some(name) => assign(&mut t["name"], name.as_str()),
                            None => {
                                t.remove("name");
                            }
                        }
                    }
                }
            }
            if let Some(repos) = doc.get_mut("repos").and_then(|r| r.as_array_of_tables_mut()) {
                for t in repos.iter_mut() {
                    if t.get("connection").and_then(|v| v.as_str()) == Some(old) {
                        assign(&mut t["connection"], new.as_str());
                    }
                }
            }
        }
        put_connection(doc, conn)?;
        put_secrets(conn, Some(old), keep)
    })
}

pub fn drop_connection_from(path: &std::path::Path, id: &str) -> Result<()> {
    edit_config(path, |doc| {
        pin_repos(doc)?;
        if let Some(connections) = doc.get_mut("connections").and_then(|c| c.as_array_of_tables_mut()) {
            connections.retain(|t| id_of(t) != id);
            if connections.is_empty() {
                doc.remove("connections");
            }
        }
        Ok(())
    })
}

/// What a connection's entry goes by: its name, or its host where it has none.
fn id_of(t: &toml_edit::Table) -> &str {
    t.get("name").and_then(|v| v.as_str()).unwrap_or_else(|| provider_of(t))
}

fn provider_of(t: &toml_edit::Table) -> &str {
    t.get("provider").and_then(|v| v.as_str()).unwrap_or("")
}

pub(crate) fn upsert_repo(doc: &mut toml_edit::DocumentMut, picked: &PickedRepo) -> Result<()> {
    let set_up = entry_ids(doc);
    let repos = repos_table(doc)?;
    let found = repos.iter().position(|t| table_names(t, &picked.repo));
    let at = match found {
        Some(at) => at,
        None => {
            repos.push(toml_edit::Table::new());
            repos.len() - 1
        }
    };
    let entry = repos.get_mut(at).expect("present");
    assign(&mut entry["workspace"], picked.repo.workspace.as_str());
    assign(&mut entry["repo"], picked.repo.repo.as_str());
    match picked.repo.provider {
        Some(p) => assign(&mut entry["provider"], p.to_string()),
        None => {
            entry.remove("provider");
        }
    }
    // A save that names no connection keeps the one the entry names: only a choice changes it. One
    // the file does not set up, such as a token from the environment, is not saved as a binding.
    if let Some(c) = picked.connection.as_ref().filter(|c| set_up.iter().any(|(id, _)| id == *c)) {
        assign(&mut entry["connection"], c);
    }
    match &picked.path {
        Some(p) => assign(&mut entry["path"], p.display().to_string()),
        None => {
            entry.remove("path");
        }
    }
    if !picked.hidden {
        entry.remove("hidden");
    }
    Ok(())
}

pub fn edit_bases_to(
    path: &std::path::Path,
    repo: &RepoRef,
    edit: impl FnOnce(&mut Vec<String>),
) -> Result<Vec<String>> {
    let mut bases = Vec::new();
    edit_config(path, |doc| {
        let entry = repo_entry(doc, repo)?;
        if let Some(names) = entry.get("bases").and_then(|v| v.as_array()) {
            bases.extend(names.iter().filter_map(|v| v.as_str().map(str::to_owned)));
        }
        edit(&mut bases);
        if bases.is_empty() {
            entry.remove("bases");
        } else {
            assign(&mut entry["bases"], bases.iter().collect::<toml_edit::Array>());
        }
        Ok(())
    })?;
    Ok(bases)
}

pub fn write_repo_reviewers_to(
    path: &std::path::Path,
    repo: &RepoRef,
    who: &[DefaultReviewer],
) -> Result<()> {
    edit_config(path, |doc| {
        let entry = repo_entry(doc, repo)?;
        if who.is_empty() {
            entry.remove("default_reviewers");
            return Ok(());
        }
        let one = |r: &DefaultReviewer| {
            let mut t = toml_edit::InlineTable::new();
            t.insert("id", r.id.as_str().into());
            t.insert("name", r.name.as_str().into());
            toml_edit::Value::InlineTable(t)
        };
        assign(&mut entry["default_reviewers"], who.iter().map(one).collect::<toml_edit::Array>());
        Ok(())
    })
}

pub fn write_stack_merge_to(path: &std::path::Path, repo: &RepoRef, prefs: &StackMergePrefs) -> Result<()> {
    edit_config(path, |doc| {
        let entry = repo_entry(doc, repo)?;
        update_fields(
            entry,
            "stack_merge",
            [
                ("on", Some(prefs.on.into())),
                ("dismissed", prefs.dismissed.then(|| true.into())),
                ("commits", Some(prefs.commits.as_str().into())),
                (
                    "checked",
                    (!prefs.checked.is_empty())
                        .then(|| prefs.checked.iter().collect::<toml_edit::Array>().into()),
                ),
            ],
        );
        Ok(())
    })
}

/// Writes the entry of a repository in the list `key`, as `entry` makes it from the one it had. None: it has none.
fn edit_repository(
    path: &std::path::Path,
    key: &str,
    repository: &crate::intel::exact::Repository,
    entry: impl FnOnce(Option<&toml_edit::Table>) -> Option<toml_edit::Table>,
) -> Result<()> {
    edit_config(path, |doc| {
        let all = doc
            .entry(key)
            .or_insert(toml_edit::Item::ArrayOfTables(toml_edit::ArrayOfTables::new()))
            .as_array_of_tables_mut()
            .with_context(|| format!("config: `{key}` is not an array of tables"))?;
        let clone = repository.clone.to_str().context("its folder has a name that is no text")?;
        let says = |t: &toml_edit::Table, key: &str| t.get(key).and_then(|v| v.as_str()).map(str::to_string);
        // One of that folder that came from elsewhere was another repository.
        let its = |t: &&toml_edit::Table| {
            says(t, "clone").as_deref() == Some(clone) && says(t, "origin") == repository.origin
        };
        let new = entry(all.iter().find(its));
        all.retain(|t| says(t, "clone").as_deref() != Some(clone));
        if let Some(more) = new {
            let mut table = toml_edit::Table::new();
            table.insert("clone", toml_edit::value(clone));
            if let Some(origin) = &repository.origin {
                table.insert("origin", toml_edit::value(origin));
            }
            table.extend(more);
            all.push(table);
        }
        if all.is_empty() {
            doc.remove(key);
        }
        Ok(())
    })
}

pub fn write_sync_to(path: &std::path::Path, repo: &RepoRef, how: SyncHow) -> Result<()> {
    edit_config(path, |doc| {
        let entry = repo_entry(doc, repo)?;
        assign(&mut entry["sync"], how.as_str());
        Ok(())
    })
}

pub fn write_merge_picks_to(path: &std::path::Path, repo: &RepoRef, picks: &MergePicks) -> Result<()> {
    edit_config(path, |doc| {
        let entry = repo_entry(doc, repo)?;
        update_fields(
            entry,
            "merge_picks",
            [
                ("strategy", picks.strategy.as_deref().map(Into::into)),
                ("remove_worktree", picks.remove_worktree.map(Into::into)),
                ("keep_branches", picks.keep_branches.map(Into::into)),
                ("move_tasks", picks.move_tasks.as_deref().map(Into::into)),
            ],
        );
        Ok(())
    })
}

pub type Value = toml_edit::Value;

pub fn write_review_to(path: &std::path::Path, key: &str, value: Option<toml_edit::Value>) -> Result<()> {
    edit_config(path, |doc| {
        field(top_table(doc, "review")?, key, value);
        Ok(())
    })
}

pub fn write_suggestion_to(path: &std::path::Path, key: &str, on: bool) -> Result<()> {
    edit_config(path, |doc| {
        let table = top_table(doc, "ui")?
            .entry("suggestions")
            .or_insert(toml_edit::value(toml_edit::InlineTable::new()))
            .as_table_like_mut()
            .context("config: `ui.suggestions` is not a table")?;
        field(table, key, Some(on.into()));
        Ok(())
    })
}

fn repos_table(doc: &mut toml_edit::DocumentMut) -> Result<&mut toml_edit::ArrayOfTables> {
    doc.entry("repos")
        .or_insert(toml_edit::Item::ArrayOfTables(toml_edit::ArrayOfTables::new()))
        .as_array_of_tables_mut()
        .context("config: `repos` is not an array of tables")
}

fn table_names(t: &toml_edit::Table, repo: &RepoRef) -> bool {
    let field = |k: &str| t.get(k).and_then(|v| v.as_str()).unwrap_or("");
    if repo.is_local() || field("provider") == "local" {
        return repo.is_local() && field("provider") == "local" && field("workspace") == repo.workspace;
    }
    let provider = field("provider");
    field("workspace").eq_ignore_ascii_case(&repo.workspace)
        && field("repo").eq_ignore_ascii_case(&repo.repo)
        && (provider.is_empty() || repo.provider.is_none_or(|p| p.to_string() == provider))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_folder_under_home_reads_back_as_typed() {
        let home = Some(PathBuf::from("/h/me"));
        for (picked, typed) in [("/h/me/src", "~/src"), ("/h/me", "~"), ("/elsewhere/src", "/elsewhere/src")]
        {
            let short = shorten_to(std::path::Path::new(picked), home.clone());
            assert_eq!(short, typed);
            assert_eq!(expand_to(std::path::Path::new(&short), home.clone()), PathBuf::from(picked));
        }
    }

    #[test]
    fn tokens_come_from_the_secret_store_and_never_from_the_file() {
        crate::secrets::set(&crate::secrets::forge_account("kept"), "from-store").unwrap();
        crate::secrets::set(&crate::secrets::tracker_account("kept"), "jira-store").unwrap();
        let cfg = Config::parse(
            "[[connections]]\nname = 'kept'\nprovider = 'bitbucket'\ntracker = { provider = 'jira', site = 's' }\n\
             [[connections]]\nname = 'plain'\nprovider = 'github'\ntoken = 'in-file'\n",
        )
        .unwrap()
        .with_secrets();
        let kept = cfg.connection("kept").expect("signed in from the store");
        assert_eq!(kept.auth.token.as_deref(), Some("from-store"));
        assert_eq!(kept.tracker.unwrap().token.as_deref(), Some("jira-store"));
        assert!(cfg.connection("plain").is_none(), "a token in the file is not read");
    }

    #[test]
    fn a_token_in_the_environment_stands_only_for_a_host_the_file_does_not_set_up() {
        let mut cfg = Config::parse(
            r#"
            [[connections]]
            provider = "github"
            host = "github.example.com"

            [[repos]]
            provider = "bitbucket"
            workspace = "acme"
            repo = "webapp"
            "#,
        )
        .unwrap();
        assert!(cfg.connections().is_empty(), "an entry with no token is not signed in");
        cfg.env_tokens.insert(ProviderKind::GitHub, "ghp".into());
        cfg.env_tokens.insert(ProviderKind::GitLab, "glp".into());
        let ids: Vec<String> = cfg.connections().iter().map(Connection::id).collect();
        assert_eq!(ids, ["gitlab"], "a host the file sets up is left to its own entry");
        assert!(cfg.connection("github").is_none(), "the entry of the file is not signed in with it");
        let gitlab = cfg.connection("gitlab").unwrap();
        assert!(cfg.from_env(&gitlab) && !cfg.from_env(&cfg.configured()[0]));
        let repo = &cfg.repos[0];
        assert_eq!(repo.repo.provider, Some(ProviderKind::Bitbucket));
        assert_eq!(repo.repo.full_name(), "acme/webapp");
        assert_eq!(repo.path, None);
        let cfg = Config::parse(
            "places = [\"~/src\"]\n[[repos]]\nworkspace = \"a\"\nrepo = \"b\"\npath = \"/x/b\"\n",
        )
        .unwrap();
        assert_eq!(cfg.repos[0].path.as_deref(), Some(std::path::Path::new("/x/b")));
        let written = &cfg.places[0];
        assert_eq!(expand_to(written, Some("/home/a".into())), PathBuf::from("/home/a/src"));
    }

    #[test]
    fn a_picked_path_under_home_is_found_as_a_clone() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join("src/app/.git")).unwrap();
        let cfg =
            Config::parse("[[repos]]\nworkspace = \"w\"\nrepo = \"app\"\npath = \"~/src/app\"\n").unwrap();
        let picked = &cfg.repos[0];
        assert_eq!(picked.cloned_under(Some(home.path().into())), Some(home.path().join("src/app")));
        assert_eq!(picked.path.as_deref(), Some(std::path::Path::new("~/src/app")), "kept as written");
    }

    #[test]
    fn a_repository_is_one_entry_whoever_wrote_it_and_however_often() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let picked = |p: ProviderKind, at: &str| PickedRepo {
            path: Some(at.into()),
            ..toml::from_str(&format!("workspace = \"a\"\nrepo = \"x\"\nprovider = \"{p}\"")).unwrap()
        };
        let (hub, lab) = (picked(ProviderKind::GitHub, "/hub"), picked(ProviderKind::GitLab, "/lab"));
        for p in [&hub, &lab, &hub, &lab] {
            edit_config(&path, |doc| upsert_repo(doc, p)).unwrap();
        }
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(Config::parse(&text).unwrap().repos, [hub.clone(), lab.clone()]);
        assert_eq!(Config::parse(&format!("{text}\n{text}")).unwrap().repos, [hub, lab]);
    }

    #[test]
    fn picking_repos_edits_the_array_of_tables_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "# top\n[[connections]]\nprovider = \"bitbucket\"\nemail = \"e\"\n").unwrap();
        let bb = |ws: &str, repo: &str| RepoRef {
            provider: Some(ProviderKind::Bitbucket),
            workspace: ws.into(),
            repo: repo.into(),
        };
        let pick = |repo: RepoRef, p: Option<&str>| {
            let picked = PickedRepo { path: p.map(PathBuf::from), ..PickedRepo::of(repo) };
            edit_config(&path, |doc| upsert_repo(doc, &picked)).unwrap();
        };
        pick(bb("acme", "widgets"), None);
        pick(bb("acme", "gadgets"), Some("/src/gadgets"));
        pick(bb("acme", "widgets"), Some("/src/widgets"));
        let cfg = Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(cfg.repos.len(), 2);
        assert_eq!(
            cfg.picked(&bb("acme", "widgets")).unwrap().path.as_deref(),
            Some(std::path::Path::new("/src/widgets"))
        );
        assert_eq!(cfg.configured().len(), 1, "the connection above the repositories is kept");
    }

    #[test]
    fn a_repositorys_merge_picks_are_written_on_its_entry_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let text =
            "[[repos]]\nprovider = \"bitbucket\"\nworkspace = \"acme\"\nrepo = \"widgets\"\npath = \"/x\"\n";
        std::fs::write(&path, text).unwrap();
        let repo = Config::parse(text).unwrap().repos[0].repo.clone();
        let picks =
            MergePicks { remove_worktree: Some(true), move_tasks: Some("Done".into()), ..Default::default() }
                .with_strategy(MergeStrategy::FastForward);
        write_merge_picks_to(&path, &repo, &picks).unwrap();
        let cfg = Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let back = cfg.picked(&repo).unwrap().merge_picks.clone().unwrap();
        assert_eq!(back, picks);
        assert_eq!(back.strategy(), Some(MergeStrategy::FastForward));
        assert_eq!(cfg.picked(&repo).unwrap().path.as_deref(), Some(std::path::Path::new("/x")));
        write_merge_picks_to(&path, &repo, &MergePicks::default()).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("merge_picks"));
    }

    #[test]
    fn merge_strategy_names_are_forgiving() {
        let strategy = |s: &str| Config::parse(&format!("merge = \"{s}\"")).unwrap().merge_strategy();
        assert_eq!(strategy("squash").unwrap(), Some(MergeStrategy::Squash));
        assert_eq!(strategy("Merge commit").unwrap(), Some(MergeStrategy::MergeCommit));
        assert_eq!(strategy("fast-forward").unwrap(), Some(MergeStrategy::FastForward));
        assert_eq!(strategy("rebase").unwrap(), Some(MergeStrategy::Rebase));
        assert!(strategy("octopus").is_err());
        assert_eq!(Config::parse("").unwrap().merge_strategy().unwrap(), None);
    }

    #[test]
    fn empty_token_is_not_configured() {
        let cfg = Config::parse("[[connections]]\nprovider = \"bitbucket\"\ntoken = \"\"\n").unwrap();
        assert!(cfg.connections().is_empty());
        let cfg =
            Config::parse("[[connections]]\nprovider = \"bitbucket\"\nemail = \"k@example.com\"\n").unwrap();
        assert!(cfg.connections().is_empty());
    }

    #[test]
    fn writing_the_editor_keeps_the_theme_and_drops_a_stale_custom_command() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        write_theme_to(&path, "paper").unwrap();
        write_editor_to(&path, "custom", Some("hx {path}:{line}")).unwrap();
        let cfg = Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(cfg.ui.editor.as_deref(), Some("custom"));
        assert_eq!(cfg.ui.editor_command.as_deref(), Some("hx {path}:{line}"));
        write_editor_to(&path, "zed", None).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let cfg = Config::parse(&text).unwrap();
        assert_eq!(cfg.ui.editor.as_deref(), Some("zed"));
        assert_eq!(cfg.ui.editor_command, None, "{text}");
        assert_eq!(cfg.ui.theme.as_deref(), Some("paper"), "{text}");
    }

    #[test]
    fn two_saves_at_once_both_land() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::thread::scope(|s| {
            for n in 0..8 {
                let path = &path;
                crate::work::spawn_scoped(s, "config", move || {
                    edit_config(path, |doc| {
                        doc["ui"][format!("k{n}").as_str()] = toml_edit::value(n);
                        std::thread::sleep(std::time::Duration::from_millis(5));
                        Ok(())
                    })
                    .unwrap()
                });
            }
        });
        let text = std::fs::read_to_string(&path).unwrap();
        assert!((0..8).all(|n| text.contains(&format!("k{n} = {n}"))), "{text}");
        assert!(!dir.path().join("config.toml.tmp").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_save_goes_through_a_symlink_and_stays_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let (real, path) = (dir.path().join("dotfiles.toml"), dir.path().join("config.toml"));
        std::fs::write(&real, "[ui]\n").unwrap();
        std::os::unix::fs::symlink(&real, &path).unwrap();
        write_theme_to(&path, "paper").unwrap();
        assert!(path.symlink_metadata().unwrap().is_symlink());
        assert!(std::fs::read_to_string(&real).unwrap().contains("paper"));
        assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn hiding_a_repository_that_is_gone_takes_its_entry_and_star_and_leaves_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let original = "[[repos]]\nprovider = \"local\"\nworkspace = \"/x/gone/.git\"\nrepo = \"gone\"\npath = \"/x/gone\"\n\n[[repos]]\nprovider = \"github\"\nworkspace = \"team\"\nrepo = \"app\"\n";
        std::fs::write(&path, original).unwrap();
        let before = Config::parse(original).unwrap();
        let (gone, kept) = (before.repos[0].repo.clone(), before.repos[1].repo.clone());
        for repo in [&gone, &kept] {
            write_favourite_to(&path, repo, true).unwrap();
        }
        hide_repo_in(&path, &gone).unwrap();
        let after = Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(after.repos, before.repos[1..]);
        assert_eq!(after.ui.favourites, vec![kept]);
    }

    #[test]
    fn what_is_shown_ahead_of_the_file_is_what_it_then_says() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "").unwrap();
        let mut shown = Config::default();
        let read = || Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for (key, on) in
            [("branches", true), ("pull_requests", true), ("remove_worktrees", true), ("branches", false)]
        {
            shown.ui.suggestions.set(key, on);
            write_suggestion_to(&path, key, on).unwrap();
            assert_eq!(read().ui.suggestions, shown.ui.suggestions, "{key}");
        }
        for (key, value) in
            [("order", Some("path")), ("contrast", Some("warn")), ("order", None), ("contrast", None)]
        {
            shown.set_review(key, value.map(Value::from));
            write_review_to(&path, key, value.map(Value::from)).unwrap();
            assert_eq!(read().review, shown.review, "{key}");
        }
    }

    #[test]
    fn favourites_round_trip_without_changing_repository_setup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let original = "# keep this comment\n[ui]\ntheme = \"paper\"\n[[repos]]\nprovider = \"github\"\nworkspace = \"team\"\nrepo = \"app\"\npath = \"/code/app\"\n";
        std::fs::write(&path, original).unwrap();
        let before = Config::parse(original).unwrap();
        assert!(before.ui.favourites.is_empty());
        let hosted = before.repos[0].repo.clone();
        let local = RepoRef::local(&dir.path().join("scratch/.git"));
        let favourites = vec![hosted, local];
        // Each is written over what the file holds by then, so one starred elsewhere meanwhile stays.
        for repo in &favourites {
            write_favourite_to(&path, repo, true).unwrap();
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let after = Config::parse(&text).unwrap();
        assert_eq!(after.ui.favourites, favourites);
        assert_eq!(after.repos, before.repos);
        assert_eq!(after.ui.theme, before.ui.theme);
        assert!(text.contains("# keep this comment"));
        for repo in &favourites {
            write_favourite_to(&path, repo, false).unwrap();
        }
        let cleared = Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(cleared.ui.favourites.is_empty());
        assert_eq!(cleared.repos, before.repos);
    }

    fn account(name: Option<&str>, provider: ProviderKind, email: Option<&str>) -> Connection {
        Connection {
            name: name.map(Into::into),
            provider,
            auth: ProviderAuth { token: None, email: email.map(Into::into), host: None },
            workspaces: Vec::new(),
            artifacts: None,
            downloads: None,
            tracker: None,
        }
    }

    #[test]
    fn the_downloads_switch_writes_only_its_connection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let text = "[[connections]]\nname = \"work\"\nprovider = \"bitbucket\"\nemail = \"e\" # mine\n\n\
                    [[connections]]\nprovider = \"bitbucket\"\n";
        std::fs::write(&path, text).unwrap();
        write_downloads_to(&path, "work", true).unwrap();
        let on = Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(on.connections.iter().find(|c| c.id() == "work").unwrap().downloads, Some(true));
        assert_eq!(on.connections.iter().find(|c| c.id() == "bitbucket").unwrap().downloads, None);
        assert!(std::fs::read_to_string(&path).unwrap().contains("# mine"));
        write_downloads_to(&path, "work", false).unwrap();
        let off = std::fs::read_to_string(&path).unwrap();
        assert!(off.contains("downloads = false"), "off is said, as it is not the default: {off}");
        assert!(write_downloads_to(&path, "gone", true).is_err());
    }

    #[test]
    fn the_artifacts_line_is_written_for_its_connection_alone_and_taken_out_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let text = "[[connections]]\nname = \"work\"\nprovider = \"bitbucket\"\nemail = \"e\" # mine\n\n\
                    [[connections]]\nprovider = \"github\"\nartifacts = \"none\"\n";
        std::fs::write(&path, text).unwrap();
        let artifacts = |id: &str| {
            let cfg = Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
            cfg.connections.into_iter().find(|c| c.id() == id).unwrap().artifacts
        };
        let run = "'/a b/up' \"it's\" \\ $1";
        write_artifacts_to(&path, "work", Some(run)).unwrap();
        assert_eq!(
            artifacts("work"),
            Some(crate::artifact_files::AdapterConfig::Run { run: run.into(), identity: None })
        );
        assert_eq!(artifacts("github"), Some(crate::artifact_files::AdapterConfig::Named("none".into())));
        write_artifacts_to(&path, "work", None).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        assert!(write_artifacts_to(&path, "gone", Some(run)).is_err());
    }

    fn ids_in(path: &std::path::Path) -> Vec<String> {
        let doc: toml_edit::DocumentMut = std::fs::read_to_string(path).unwrap().parse().unwrap();
        entry_ids(&doc).into_iter().map(|(id, _)| id).collect()
    }

    #[test]
    fn an_added_connection_never_takes_an_id_in_use_even_one_whose_token_is_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        // `github` has no token anywhere: `connections()` leaves it out, the file still names it.
        std::fs::write(&path, "[[connections]]\nprovider = \"github\"\n").unwrap();
        assert!(Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap().connections().is_empty());

        let gh = || account(None, ProviderKind::GitHub, None);
        assert_eq!(add_connection_to(&path, &gh(), &kept).unwrap().id(), "github-2");
        assert_eq!(add_connection_to(&path, &gh(), &kept).unwrap().id(), "github-3");
        let named = account(Some("github-2"), ProviderKind::GitHub, None);
        assert!(add_connection_to(&path, &named, &kept).is_err(), "a name in use is refused");
        assert_eq!(ids_in(&path), ["github", "github-2", "github-3"]);
    }

    #[test]
    fn an_update_keeps_its_own_id_or_takes_a_free_one_and_brings_its_repositories() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "[[connections]]\nprovider = \"github\"\n\n\
             [[connections]]\nname = \"github-2\"\nprovider = \"github\"\n\n\
             [[repos]]\nworkspace = \"me\"\nrepo = \"dots\"\nprovider = \"github\"\nconnection = \"github-2\"\n",
        )
        .unwrap();
        let gh = |name: Option<&str>| account(name, ProviderKind::GitHub, None);
        assert!(
            update_connection_to(&path, "github-2", &gh(None), &kept).is_err(),
            "clearing the name would be `github`"
        );
        assert!(update_connection_to(&path, "github-2", &gh(Some("github")), &kept).is_err());
        assert_eq!(ids_in(&path), ["github", "github-2"], "a refusal changes nothing");

        update_connection_to(&path, "github-2", &gh(Some("home")), &kept).unwrap();
        assert_eq!(ids_in(&path), ["github", "home"], "renamed in place, no copy left behind");
        let cfg = Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(cfg.repos[0].connection.as_deref(), Some("home"));
        update_connection_to(&path, "home", &gh(Some("home")), &kept).unwrap();
        assert!(update_connection_to(&path, "gone", &gh(Some("gone")), &kept).is_err());
    }

    fn kept(_: &str, _: &str) -> Result<()> {
        Ok(())
    }

    #[test]
    fn a_renamed_connection_keeps_its_tokens_under_the_new_name() {
        let (old, new) = ("rename-old-7f3", "rename-new-7f3");
        crate::secrets::set(&crate::secrets::forge_account(old), "tok").unwrap();
        crate::secrets::set(&crate::secrets::tracker_account(old), "jira-tok").unwrap();
        let mut conn = account(Some(new), ProviderKind::GitHub, None);
        conn.tracker = Some(TrackerConfig {
            provider: crate::tracker::TrackerKind::Jira,
            site: Some("acme.atlassian.net".into()),
            email: None,
            token: None,
        });
        let put = std::cell::RefCell::new(Vec::new());
        put_secrets(&conn, Some(old), &|a: &str, v: &str| {
            put.borrow_mut().push((a.to_string(), v.to_string()));
            Ok(())
        })
        .unwrap();
        let pair = |a: String, v: &str| (a, v.to_string());
        assert_eq!(
            put.into_inner(),
            [
                pair(crate::secrets::forge_account(new), "tok"),
                pair(crate::secrets::tracker_account(new), "jira-tok")
            ]
        );
    }

    #[test]
    fn a_store_that_refuses_a_token_leaves_the_config_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let before = "[[connections]]\nprovider = \"github\"\n\n\
                      [[connections]]\nname = \"github-2\"\nprovider = \"github\"\n\n\
                      [[repos]]\nworkspace = \"me\"\nrepo = \"dots\"\nprovider = \"github\"\nconnection = \"github-2\"\n\n\
                      [[repos]]\nworkspace = \"me\"\nrepo = \"loose\"\nprovider = \"github\"\n";
        std::fs::write(&path, before).unwrap();
        let refused = |_: &str, _: &str| -> Result<()> { bail!("the keyring is locked") };
        let mut gh = account(None, ProviderKind::GitHub, None);
        gh.auth.token = Some("t".into());

        assert!(add_connection_to(&path, &gh, &refused).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before, "no entry without its token");
        let renamed = Connection { name: Some("home".into()), ..gh };
        assert!(update_connection_to(&path, "github-2", &renamed, &refused).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before, "no rename the tokens did not follow");
    }

    #[test]
    fn the_made_up_host_saves_connections_only_in_a_made_up_home() {
        assert!(connection_writes_allowed(true).is_err());
        assert!(connection_writes_allowed(false).is_ok());
    }

    #[test]
    fn jira_saves_the_email_of_the_one_atlassian_account_and_guesses_between_none() {
        let jira = TrackerConfig {
            provider: crate::tracker::TrackerKind::Jira,
            site: Some("acme.atlassian.net".into()),
            email: None,
            token: Some("jt".into()),
        };
        let work = account(Some("work"), ProviderKind::Bitbucket, Some("k@example.com"));
        let again = account(Some("again"), ProviderKind::Bitbucket, Some("k@example.com"));
        let other = account(Some("other"), ProviderKind::Bitbucket, Some("o@example.com"));
        let hub =
            Connection { tracker: Some(jira.clone()), ..account(Some("hub"), ProviderKind::GitHub, None) };
        let email = |c: &Connection| c.tracker.as_ref().and_then(|t| t.email.clone());

        let saved = hub.clone().with_tracker_email(&[work.clone(), again.clone()]);
        assert_eq!(email(&saved).as_deref(), Some("k@example.com"), "borrowed, and saved");
        assert_eq!(
            email(&hub.clone().with_tracker_email(&[work.clone(), other.clone()])),
            None,
            "two emails: asked"
        );
        assert_eq!(email(&hub.clone().with_tracker_email(&[])), None);
        assert_eq!(
            other.atlassian_email(std::slice::from_ref(&work)),
            Some("o@example.com"),
            "Bitbucket keeps its own"
        );
        let bb = Connection { tracker: Some(jira.clone()), ..other.clone() };
        assert_eq!(
            email(&bb.with_tracker_email(std::slice::from_ref(&work))),
            None,
            "and its tracker follows it"
        );
        let own = Connection { tracker: Some(TrackerConfig { email: Some("me@x".into()), ..jira }), ..hub };
        assert_eq!(email(&own.with_tracker_email(&[work])).as_deref(), Some("me@x"));
    }

    #[test]
    fn a_connection_carries_its_tracker_through_a_write_and_drops_it_when_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut conn = Connection {
            name: Some("work".into()),
            provider: ProviderKind::Bitbucket,
            auth: ProviderAuth { token: Some("bb".into()), email: Some("k@example.com".into()), host: None },
            workspaces: Vec::new(),
            artifacts: None,
            downloads: None,
            tracker: Some(TrackerConfig {
                provider: crate::tracker::TrackerKind::Jira,
                site: Some("acme.atlassian.net".into()),
                email: None,
                token: Some("jt".into()),
            }),
        };
        let kept = std::cell::RefCell::new(Vec::new());
        let keep = |_: &str, value: &str| {
            kept.borrow_mut().push(value.to_string());
            Ok(())
        };
        add_connection_to(&path, &conn, &keep).unwrap();
        assert_eq!(kept.take(), ["bb", "jt"]);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains(r#"tracker = { provider = "jira", site = "acme.atlassian.net" }"#)
                && !text.contains("token"),
            "{text}"
        );

        conn.tracker = None;
        update_connection_to(&path, "work", &conn, &keep).unwrap();
        let cfg = Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(cfg.configured()[0].tracker, None);
        assert!(
            Config::parse("[[connections]]\nprovider = \"bitbucket\"\ntoken = \"t\"\n").unwrap().connections
                [0]
            .tracker
            .is_none()
        );
    }

    #[test]
    fn writing_a_connection_keeps_the_rest_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("config.toml");
        let conn = |name: Option<&str>, token: &str| Connection {
            name: name.map(str::to_string),
            provider: ProviderKind::Bitbucket,
            auth: ProviderAuth { token: Some(token.into()), email: Some("k@example.com".into()), host: None },
            workspaces: Vec::new(),
            tracker: None,
            artifacts: None,
            downloads: None,
        };
        let keep = |_: &str, _: &str| Ok(());
        add_connection_to(&path, &conn(None, "t1"), &keep).unwrap();
        let cfg = Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(cfg.configured().len(), 1);

        std::fs::write(
            &path,
            "# mine\nmerge = \"squash\"\n\n[[connections]]\nprovider = \"bitbucket\"\nemail = \"old@example.com\"\ntoken = \"t0\"\n\n[ui]\ntheme = \"paper\"\n",
        )
        .unwrap();
        update_connection_to(&path, "bitbucket", &conn(None, "t2"), &keep).unwrap();
        add_connection_to(&path, &conn(Some("personal"), "t3"), &keep).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# mine\nmerge = \"squash\""), "{text}");
        assert_eq!(text.matches("[[connections]]").count(), 2, "the entry is saved over: {text}");
        let cfg = Config::parse(&text).unwrap();
        let ids: Vec<String> = cfg.configured().iter().map(Connection::id).collect();
        assert_eq!(ids, vec!["bitbucket".to_string(), "personal".to_string()]);
        let bb = cfg.configured().remove(0);
        assert_eq!((bb.auth.token.as_deref(), bb.auth.email.as_deref()), (None, Some("k@example.com")));
        assert_eq!(cfg.ui.theme.as_deref(), Some("paper"));
        assert_eq!(cfg.merge.as_deref(), Some("squash"));
    }

    /// Whoever has a file with the folder an account had until 2026-12-30: it reads, nothing goes by that folder, and
    /// a save leaves the line where it is.
    #[test]
    fn a_folder_that_an_account_had_is_passed_over_and_stays_in_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "clone_dir = \"~/src\"\n[[connections]]\nprovider = \"github\"\nroot = \"~/src\" # mine\n\
             workspaces = [\"ada\"]\n",
        )
        .unwrap();
        let had = read(&path);
        assert!(had.places.is_empty() && had.configured().len() == 1);
        update_connection_to(&path, "github", &had.connections[0], &|_, _| Ok(())).unwrap();
        write_place_to(&path, &expand_home("~/src".as_ref()), true).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("root = \"~/src\" # mine"), "{text}");
        assert!(text.contains("clone_dir") && text.contains("places = [\"~/src\"]"), "{text}");
        write_place_to(&path, &expand_home("~/src".as_ref()), false).unwrap();
        assert!(read(&path).places.is_empty() && !std::fs::read_to_string(&path).unwrap().contains("places"));
    }

    #[test]
    fn a_new_clone_goes_beside_those_of_its_owner() {
        let dir = tempfile::tempdir().unwrap();
        let at = |p: &str| {
            std::fs::create_dir_all(dir.path().join(p).join(".git")).unwrap();
            dir.path().join(p).display().to_string()
        };
        let (a, b, c) = (at("acme/a"), at("acme/b"), at("else/c"));
        let entry = |ws: &str, repo: &str, at: &str| {
            format!(
                "[[repos]]\nprovider = \"github\"\nworkspace = \"{ws}\"\nrepo = \"{repo}\"\npath = \"{at}\"\n"
            )
        };
        let goes = |places: &str, ws: &str| {
            let text = [
                entry("acme", "a", &a),
                entry("Acme", "b", &b),
                entry("acme", "c", &c),
                entry("two", "b", &b),
            ];
            let two = entry("two", "c", &c);
            let cfg = Config::parse(&format!("places = [{places}]\n{}{two}", text.concat())).unwrap();
            let repo =
                RepoRef { provider: Some(ProviderKind::GitHub), workspace: ws.into(), repo: "new".into() };
            cfg.folder_for(&repo)
        };
        assert_eq!(goes("", "acme"), Some(dir.path().join("acme")), "where most of them are");
        assert_eq!(goes("'/x'", "two"), None, "as many here as there");
        assert_eq!(goes("'/x'", "none"), Some("/x".into()));
        assert_eq!((goes("'/x', '/y'", "none"), goes("", "none")), (None, None));
    }

    #[test]
    fn a_connection_is_dropped_named_or_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "# mine\nmerge = \"squash\"\n\n[[connections]]\nprovider = \"bitbucket\"\ntoken = \"t\"\n\n\
             [[connections]]\nname = \"work\"\nprovider = \"bitbucket\"\ntoken = \"t\"\n\n\
             [[connections]]\nname = \"personal\"\nprovider = \"bitbucket\"\ntoken = \"t\"\n\n\
             [[repos]]\nworkspace = \"acme\"\nrepo = \"w\"\nconnection = \"work\"\n",
        )
        .unwrap();
        let ids = |path: &std::path::Path| {
            let cfg = Config::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
            cfg.connections().iter().map(Connection::id).collect::<Vec<_>>()
        };
        assert_eq!(ids(&path), vec!["bitbucket", "work", "personal"]);
        drop_connection_from(&path, "bitbucket").unwrap();
        assert_eq!(ids(&path), vec!["work", "personal"]);
        drop_connection_from(&path, "work").unwrap();
        assert_eq!(ids(&path), vec!["personal"]);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# mine\nmerge"));
        assert_eq!(
            Config::parse(&text).unwrap().repos[0].connection.as_deref(),
            Some("work"),
            "a repository keeps naming a connection that may come back"
        );
    }

    fn read(path: &std::path::Path) -> Config {
        Config::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn the_reference_page_example_reads_as_the_page_says() {
        let page = include_str!("../../../docs/config.md");
        let example = page.split("```toml\n").nth(1).and_then(|rest| rest.split("\n```").next()).unwrap();
        let cfg = Config::parse(example).unwrap();
        assert_eq!(cfg.merge_strategy().unwrap(), Some(MergeStrategy::Squash));
        let work = &cfg.connections[0];
        assert_eq!((work.id().as_str(), work.provider), ("work", ProviderKind::Bitbucket));
        assert_eq!(work.workspaces, ["acme-labs"]);
        assert_eq!(work.tracker.as_ref().and_then(|t| t.site.as_deref()), Some("acme.atlassian.net"));
        assert!(matches!(work.artifacts, Some(crate::artifact_files::AdapterConfig::Run { .. })));
        assert_eq!(cfg.connections[1].auth.host.as_deref(), Some("github.example.com"));
        assert_eq!((cfg.ui.theme.as_deref(), cfg.ui.editor_width), (Some("paper"), Some(1400)));
        assert!(!cfg.ui.auto_packs() && cfg.ui.auto_update());
        assert!(cfg.ui.suggestions.pull_requests && !cfg.ui.suggestions.branches);
        assert!(!cfg.t3.enabled);
        assert_eq!(cfg.keys["next-file"].all(), ["j", "]"]);
        let repo = &cfg.repos[0];
        assert_eq!((repo.connection.as_deref(), repo.sync), (Some("work"), Some(SyncHow::Merge)));
        assert_eq!(
            repo.merge_picks.as_ref().and_then(MergePicks::strategy),
            Some(MergeStrategy::FastForward)
        );
    }

    #[test]
    fn a_switch_that_is_on_by_default_is_written_only_when_off() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let ui = Ui::default();
        assert!(ui.auto_packs() && ui.fetch_libraries() && ui.auto_update() && ui.updates_from_checkout());
        write_ui_to(&path, "auto_packs", default_on(false)).unwrap();
        write_ui_to(&path, "fetch_libraries", default_on(false)).unwrap();
        write_t3_to(&path, false).unwrap();
        let cfg = read(&path);
        assert!(!cfg.ui.auto_packs() && !cfg.ui.fetch_libraries() && !cfg.t3.enabled);
        write_ui_to(&path, "auto_packs", default_on(true)).unwrap();
        write_t3_to(&path, true).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("auto_packs") && !text.contains("enabled"), "{text}");
        assert!(read(&path).ui.auto_packs() && read(&path).t3.enabled);
    }

    #[test]
    fn a_page_is_drawn_on_the_graphics_card_until_a_person_says_otherwise() {
        assert!(Ui::default().pages_on_graphics_card());
        assert!(
            !Config::parse("[ui]\npages_on_graphics_card = false\n").unwrap().ui.pages_on_graphics_card()
        );
    }

    #[test]
    fn a_suggestion_is_written_off_too() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        write_suggestion_to(&path, "branches", false).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("branches = false"), "a pick outlives a change of the default: {text}");
    }

    #[test]
    fn the_artifacts_panel_is_kept_as_it_was_left_and_a_reset_width_goes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[ui]\ntheme = \"paper\"\n").unwrap();
        let held = |open, width| {
            write_artifacts_panel_to(&path, open, width).unwrap();
            let ui = read(&path).ui;
            assert_eq!(ui.theme.as_deref(), Some("paper"));
            (ui.artifacts_open, ui.artifacts_width)
        };
        assert_eq!(held(Some(true), Some(700)), (Some(true), Some(700)));
        assert_eq!(held(Some(false), None), (Some(false), None));
    }

    #[test]
    fn a_hidden_repository_with_a_clone_keeps_its_entry_and_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let clone = dir.path().join("widgets");
        std::fs::create_dir_all(clone.join(".git")).unwrap();
        let repo = RepoRef {
            provider: Some(ProviderKind::GitHub),
            workspace: "team".into(),
            repo: "widgets".into(),
        };
        let picked = PickedRepo { path: Some(clone), ..PickedRepo::of(repo.clone()) };
        edit_config(&path, |doc| upsert_repo(doc, &picked)).unwrap();
        hide_repo_in(&path, &repo).unwrap();
        let cfg = read(&path);
        assert!(cfg.repos[0].hidden && cfg.shown().next().is_none());
        show_repo_in(&path, &repo).unwrap();
        assert!(!read(&path).repos[0].hidden);
        hide_repo_in(&path, &repo).unwrap();
        edit_config(&path, |doc| upsert_repo(doc, &picked)).unwrap();
        assert!(!read(&path).repos[0].hidden, "picking it again shows it");
    }

    #[test]
    fn local_repositories_are_told_apart_by_their_git_directory_not_their_name() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a/x/.git"), dir.path().join("b/x/.git"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::os::unix::fs::symlink(dir.path().join("a"), dir.path().join("link")).unwrap();
        let (one, other) = (RepoRef::local(&a), RepoRef::local(&b));
        assert_eq!((one.repo.as_str(), other.repo.as_str()), ("x", "x"));
        assert!(!one.same(&other));
        assert!(RepoRef::local(&dir.path().join("link/x/.git")).same(&one));
    }

    #[test]
    fn a_repository_whose_connection_is_gone_says_so_and_one_with_no_host_has_none() {
        let cfg = Config::parse(
            "[[connections]]\nname = \"work\"\nprovider = \"bitbucket\"\ntoken = \"t\"\n\
             [[repos]]\nprovider = \"bitbucket\"\nworkspace = \"acme\"\nrepo = \"webapp\"\nconnection = \"me\"\n",
        )
        .unwrap();
        let repo = &cfg.repos[0].repo;
        let says = cfg.connection_of(repo).unwrap_err().says(repo);
        assert!(says.contains("acme/webapp") && says.contains("me") && !says.contains("work"), "{says}");
        let local = RepoRef::local(std::path::Path::new("/nowhere/.git"));
        assert_eq!(cfg.connection_of(&local), Err(NoConnection::Missing));
    }
}

#[cfg(test)]
mod broken_config_tests {
    #[test]
    fn a_config_that_does_not_parse_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[ui]\ntheme = 3\n").unwrap();
        assert!(super::write_theme_to(&path, "dark").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[ui]\ntheme = 3\n");
    }
}
