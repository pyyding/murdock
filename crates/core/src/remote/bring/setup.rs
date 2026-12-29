//! What goes over, field by field, and how it joins what is here.

use std::path::Path;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, TableLike};

use super::Secret;
use crate::artifact_files::AdapterConfig;
use crate::check::Checker;
use crate::config::{
    Config, Connection, NoConnection, PickedRepo, ProviderAuth, RepoRef, TrackerConfig, Ui, Unusable, assign,
    edit_config, pin_repos,
};
use crate::secrets::{Kept, forge_account, tracker_account};
use crate::setup;
use crate::text::{and, count, one_line, one_or};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Goes {
    Comes,
    /// It comes, and holds a command that a program is started with: the new computer shows it and asks.
    Runs,
    Stays,
}

type Fields = &'static [(&'static str, Goes)];

/// A field that is in no list does not compile.
macro_rules! fields {
    ($name:ident, $of:ident, comes: [$($comes:ident)*], runs: [$($runs:ident)*], stays: [$($stays:ident)*]) => {
        const $name: Fields = &[$((stringify!($comes), Goes::Comes),)* $((stringify!($runs), Goes::Runs),)*
            $((stringify!($stays), Goes::Stays),)*];
        const _: fn($of) = |$of { $($comes: _,)* $($runs: _,)* $($stays: _,)* }| {};
    };
}

fields!(CONFIG, Config,
    comes: [connections repos merge ui review workflow t3 keys],
    runs: [checks],
    stays: [env_tokens clone_dir runs_tools_in runs_no_tools_in runs_own_tools tells_names sends_setup]);
fields!(UI, Ui,
    comes: [auto_packs fetch_libraries auto_update updates crash_reports favourites order theme editor
            suggestions],
    runs: [editor_command],
    stays: [file_list_width editor_width artifacts_open artifacts_width pages_on_graphics_card]);
fields!(CONNECTION, Connection,
    comes: [name provider workspaces tracker downloads],
    runs: [artifacts],
    stays: [auth root]);
fields!(AUTH, ProviderAuth, comes: [email host], runs: [], stays: [token]);
fields!(TRACKER, TrackerConfig, comes: [provider site email], runs: [], stays: [token]);
fields!(PICKED, PickedRepo,
    comes: [connection merge_picks sync bases default_reviewers stack_merge hidden],
    runs: [],
    stays: [repo path]);
fields!(REPO, RepoRef, comes: [provider workspace repo], runs: [], stays: []);
fields!(CHECKER, Checker, comes: [format], runs: [command], stays: []);

#[cfg(test)]
pub(super) const ALL: [Fields; 8] = [CONFIG, UI, CONNECTION, AUTH, TRACKER, PICKED, REPO, CHECKER];

#[derive(Debug, Serialize, Deserialize)]
pub struct Setup {
    /// `config.toml` with the fields that go over, and no token.
    settings: String,
    tokens: Vec<Token>,
    theme: Option<ThemeFile>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Token {
    connection: String,
    tracker: bool,
    token: Secret,
}

/// A theme of the person's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeFile {
    pub id: String,
    pub text: String,
}

/// One line of what goes over, came over, changes or stays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub what: String,
    pub about: String,
}

fn line(what: &str, about: impl Into<String>) -> Line {
    Line { what: what.into(), about: about.into() }
}

/// How the tokens here are read and written: the secret store, or in a test one that can fail.
pub trait Tokens {
    fn get(&self, account: &str) -> Result<Option<String>>;
    fn set_all(&self, values: &[Kept]) -> Result<Vec<Kept>>;
}

pub struct Store;

impl Tokens for Store {
    fn get(&self, account: &str) -> Result<Option<String>> {
        crate::secrets::get(account)
    }

    fn set_all(&self, values: &[Kept]) -> Result<Vec<Kept>> {
        crate::secrets::set_all(values)
    }
}

fn keep(table: &mut dyn TableLike, lists: &[Fields]) {
    let comes = |key: &str| lists.iter().any(|l| l.iter().any(|(k, goes)| *k == key && *goes != Goes::Stays));
    let gone: Vec<String> = table.iter().map(|(k, _)| k.to_string()).filter(|k| !comes(k)).collect();
    for key in gone {
        table.remove(&key);
    }
}

fn tables(doc: &Table, key: &str) -> Vec<Table> {
    doc.get(key)
        .and_then(Item::as_array_of_tables)
        .map(|all| all.iter().cloned().collect())
        .unwrap_or_default()
}

fn text<'a>(t: &'a dyn TableLike, key: &str) -> Option<&'a str> {
    t.get(key).and_then(Item::as_str).filter(|s| !s.is_empty())
}

fn repo_of(t: &dyn TableLike) -> Option<RepoRef> {
    let provider = text(t, "provider").and_then(|p| toml::Value::String(p.into()).try_into().ok());
    Some(RepoRef { provider, workspace: text(t, "workspace")?.into(), repo: text(t, "repo")?.into() })
}

/// What an entry goes by: its name, or its host where it has none.
fn id_of(t: &dyn TableLike) -> String {
    text(t, "name").or_else(|| text(t, "provider")).unwrap_or_default().to_string()
}

/// The same with every table under it written inline, and no place of its own in the file.
fn plain(t: &dyn TableLike) -> Table {
    let mut out = Table::new();
    for (key, item) in t.iter() {
        if let Ok(mut value) = item.clone().into_value() {
            value.decor_mut().clear();
            out[key] = toml_edit::value(value);
        }
    }
    out
}

/// Without the line it stopped at, which an old file may have a token on.
fn unread() -> anyhow::Error {
    anyhow::anyhow!("the settings do not parse")
}

/// Only what goes over is left. Run by both sides: neither trusts the other to have left a thing out.
fn filtered(from: &str) -> Result<DocumentMut> {
    // Written anew from its values alone: a comment can hold anything.
    let values: toml::Table = toml::from_str(from).map_err(|_| unread())?;
    let mut doc: DocumentMut = toml::to_string(&values)?.parse().map_err(|_| unread())?;
    keep(doc.as_table_mut(), &[CONFIG]);
    for (key, _) in CONFIG.iter().filter(|(k, _)| !["connections", "repos", "merge"].contains(k)) {
        if let Some(t) = doc.get(key).and_then(Item::as_table_like) {
            let t = plain(t);
            doc[key] = Item::Table(t);
        }
    }
    for (_, check) in
        doc.get_mut("checks").and_then(Item::as_table_like_mut).into_iter().flat_map(|t| t.iter_mut())
    {
        if let Some(check) = check.as_table_like_mut() {
            keep(check, &[CHECKER]);
        }
    }
    let mut ids: Vec<String> = Vec::new();
    let mut connections = ArrayOfTables::new();
    for mut t in tables(&doc, "connections") {
        keep(&mut t, &[CONNECTION, AUTH]);
        if let Some(tracker) = t.get_mut("tracker").and_then(Item::as_table_like_mut) {
            keep(tracker, &[TRACKER]);
        }
        if !ids.contains(&id_of(&t)) {
            ids.push(id_of(&t));
            connections.push(plain(&t));
        }
    }
    doc["connections"] = Item::ArrayOfTables(connections);
    let mut repos = ArrayOfTables::new();
    for mut t in tables(&doc, "repos") {
        keep(&mut t, &[PICKED, REPO]);
        let bound = text(&t, "connection").is_none_or(|c| ids.iter().any(|id| id == c));
        if bound && repo_of(&t).is_some_and(|r| !r.is_local()) {
            repos.push(plain(&t));
        }
    }
    doc["repos"] = Item::ArrayOfTables(repos);
    if let Some(ui) = doc.get_mut("ui").and_then(Item::as_table_like_mut) {
        keep(ui, &[UI]);
        for key in ["favourites", "order"] {
            if let Some(all) = ui.get_mut(key).and_then(Item::as_array_mut) {
                all.retain(|v| v.as_inline_table().and_then(|t| repo_of(t)).is_some_and(|r| !r.is_local()));
            }
        }
    }
    if let Some(answers) = doc.get_mut("workflow").and_then(Item::as_table_like_mut) {
        let here: Vec<String> = answers
            .iter()
            .filter(|(k, v)| !setup::on_every_computer(k, v.as_str().unwrap_or_default()))
            .map(|(k, _)| k.to_string())
            .collect();
        for key in here {
            answers.remove(&key);
        }
    }
    Ok(doc)
}

/// A name that is one file in the folder of themes.
fn is_theme(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

fn theme_file(themes: &Path, id: &str) -> std::path::PathBuf {
    themes.join(format!("{id}.json"))
}

impl Setup {
    /// What this computer sends. One token that cannot be read, and nothing is.
    pub fn of(config: &str, tokens: &dyn Tokens, themes: Option<&Path>) -> Result<Setup> {
        let cfg = Config::parse(config).map_err(|_| unread())?;
        let mut doc: DocumentMut = config.parse().map_err(|_| unread())?;
        if let Some(repos) = doc.get_mut("repos").and_then(Item::as_array_of_tables_mut) {
            repos.retain(|t| {
                repo_of(t).is_some_and(|r| {
                    !matches!(cfg.binding(&r, None), Err(NoConnection::Unusable(_, Unusable::Gone)))
                })
            });
            for t in repos.iter_mut() {
                if let Some(Ok(c)) = repo_of(t).map(|r| cfg.binding(&r, None)) {
                    assign(&mut t["connection"], c.id());
                }
            }
        }
        let settings = filtered(&doc.to_string())?;
        let mut held = Vec::new();
        for t in tables(&settings, "connections") {
            let id = id_of(&t);
            for (tracker, account) in [(false, forge_account(&id)), (true, tracker_account(&id))] {
                if tracker && t.get("tracker").is_none() {
                    continue;
                }
                if let Some(token) = tokens.get(&account)?.filter(|v| !v.is_empty()) {
                    held.push(Token { connection: id.clone(), tracker, token: Secret(token) });
                }
            }
        }
        let theme = cfg.ui.theme.filter(|id| is_theme(id)).and_then(|id| {
            let text = std::fs::read_to_string(theme_file(themes?, &id)).ok()?;
            Some(ThemeFile { id, text })
        });
        Ok(Setup { settings: settings.to_string(), tokens: held, theme })
    }

    /// The repositories in it.
    pub fn repositories(&self) -> Vec<RepoRef> {
        let doc = filtered(&self.settings).unwrap_or_default();
        tables(&doc, "repos").iter().filter_map(|t| repo_of(t)).collect()
    }

    fn token(&self, id: &str, tracker: bool) -> Option<String> {
        let found = self.tokens.iter().find(|t| t.connection == id && t.tracker == tracker);
        found.map(|t| t.token.0.clone()).filter(|t| !t.is_empty())
    }
}

/// What `config` sends, before a token is read: `signed_in` says which accounts have one.
pub fn goes(config: &str, signed_in: &dyn Fn(&str) -> bool) -> Result<Vec<Line>> {
    let has = |id: &str, tracker| signed_in(&if tracker { tracker_account(id) } else { forge_account(id) });
    Ok(lines_of(&*filtered(config)?, &has))
}

fn host_of(t: &dyn TableLike) -> String {
    let kind: Option<crate::forge::ProviderKind> =
        text(t, "provider").and_then(|p| toml::Value::String(p.into()).try_into().ok());
    let own = text(t, "host").map(|h| h.split_once("://").map_or(h, |(_, h)| h).to_string());
    own.or_else(|| Some(crate::forge::registry::info(kind?).label.to_string())).unwrap_or_default()
}

fn account(t: &dyn TableLike) -> String {
    let (id, host) = (id_of(t), host_of(t));
    if text(t, "name").is_none() || id.eq_ignore_ascii_case(&host) { host } else { format!("{id} on {host}") }
}

/// What an account's pictures go up with, where that is the person's own.
#[derive(Debug, Clone)]
enum Uploads {
    Command(String),
    Socket(String),
}

fn uploads(t: &Table) -> Option<Uploads> {
    match read::<AdapterConfig>(t.get("artifacts"))? {
        AdapterConfig::Named(_) => None,
        AdapterConfig::Run { run, identity: _ } => Some(Uploads::Command(run)),
        AdapterConfig::Socket { socket, identity: _ } => Some(Uploads::Socket(socket.display().to_string())),
    }
}

/// `whose` pictures, and what they go up with.
fn goes_up_with(whose: &str, with: &Uploads) -> String {
    let (Uploads::Command(with) | Uploads::Socket(with)) = with;
    format!("{} go up with {}", one_line(whose), as_written(with))
}

/// A command somebody else may have written: all of it, with nothing in it that hides.
fn as_written(command: &str) -> String {
    format!("`{}`", one_line(command))
}

fn is_here(with: &Uploads) -> bool {
    let (program, socket) = match with {
        Uploads::Command(run) => (run.split_whitespace().next().unwrap_or_default(), false),
        Uploads::Socket(at) => (at.as_str(), true),
    };
    let at = crate::config::expand_home(Path::new(program));
    match socket || at.components().count() > 1 {
        true => at.exists(),
        false => std::env::split_paths(&crate::login_path::path()).any(|dir| dir.join(program).is_file()),
    }
}

fn how_many(n: usize) -> String {
    crate::text::capital(&count(n))
}

fn all_of(names: &[String]) -> String {
    and(&names.iter().map(String::as_str).collect::<Vec<_>>())
}

/// Accounts by name, and whether each goes with a token.
#[derive(Default)]
struct Signed(Vec<(String, bool)>);

impl Signed {
    fn says(&self) -> String {
        let of = |with: bool| -> Vec<String> {
            self.0.iter().filter(|(_, has)| *has == with).map(|(name, _)| name.clone()).collect()
        };
        let (with, without) = (of(true), of(false));
        let tokens = one_or(with.len(), "with its token", "with their tokens");
        let mut parts = Vec::new();
        if !with.is_empty() {
            parts.push(format!("{}, {tokens}", all_of(&with)));
        }
        if !without.is_empty() {
            parts.push(format!("{}, signed out", all_of(&without)));
        }
        parts.join("; ")
    }
}

/// The lines for the accounts of `connections` and their trackers.
fn accounts_of(connections: &[(Table, bool, bool)]) -> Vec<Line> {
    let (mut accounts, mut trackers) = (Signed::default(), Signed::default());
    for (t, signed_in, tracker_signed_in) in connections {
        accounts.0.push((account(t), *signed_in));
        if let Some(tracker) = t.get("tracker").and_then(Item::as_table_like) {
            let site = text(tracker, "site").or_else(|| text(tracker, "provider")).unwrap_or_default();
            let site = site.split_once("://").map_or(site, |(_, s)| s).trim_end_matches('/');
            trackers.0.push((site.to_string(), *tracker_signed_in));
        }
    }
    [("Accounts", accounts), ("Tracker", trackers)]
        .into_iter()
        .filter(|(_, all)| !all.0.is_empty())
        .map(|(what, all)| line(what, all.says()))
        .collect()
}

fn lines_of(doc: &Table, has: &dyn Fn(&str, bool) -> bool) -> Vec<Line> {
    let signed = |t: Table| {
        let id = id_of(&t);
        (t, has(&id, false), has(&id, true))
    };
    let connections: Vec<_> = tables(doc, "connections").into_iter().map(signed).collect();
    let repos = tables(doc, "repos").len();
    let settings = named(settings_in(doc).into_iter().map(|s| s.name));
    let mut out = accounts_of(&connections);
    let uploads: Vec<String> =
        connections.iter().filter_map(|(t, ..)| Some(goes_up_with(&id_of(t), &uploads(t)?))).collect();
    if !uploads.is_empty() {
        out.push(line("Pictures", all_of(&uploads)));
    }
    if repos > 0 {
        out.push(line(
            "Repositories",
            format!("{}, with {} settings and order", how_many(repos), one_or(repos, "its", "their")),
        ));
    }
    if !settings.is_empty() {
        out.push(line("Settings", settings));
    }
    out
}

/// One setting that goes over by itself: `path` in the file, and what a person calls it.
struct Setting {
    path: Vec<String>,
    name: String,
}

fn settings_in(doc: &Table) -> Vec<Setting> {
    let mut out: Vec<Setting> = Vec::new();
    let mut add = |path: &[&str], name: &str| {
        out.push(Setting { path: path.iter().map(|p| p.to_string()).collect(), name: name.into() })
    };
    if doc.contains_key("merge") {
        add(&["merge"], "how pull requests merge");
    }
    for (table, name) in [
        ("ui", ""),
        ("keys", "shortcuts"),
        ("checks", "checks"),
        ("review", ""),
        ("workflow", ""),
        ("t3", "T3"),
    ] {
        for (key, _) in doc.get(table).and_then(Item::as_table_like).into_iter().flat_map(|t| t.iter()) {
            let name = match (table, key) {
                ("ui", "theme") => "theme",
                ("ui", "favourites" | "order") => continue,
                ("ui", "editor" | "editor_command") => "editor",
                ("ui", "updates" | "auto_update") => "updates",
                ("ui", "crash_reports") => "crash reports",
                ("ui", "suggestions") => "suggestions",
                ("ui", "auto_packs" | "fetch_libraries") => "code intelligence",
                ("ui", other) => other,
                ("review", _) => "how changes are read",
                ("workflow", _) => "how agents work",
                _ => name,
            };
            add(&[table, key], name);
        }
    }
    out.sort_by_key(|s| s.name != "theme");
    out
}

/// Each once, as a sentence starts.
fn named(settings: impl IntoIterator<Item = String>) -> String {
    let mut names: Vec<String> = Vec::new();
    for name in settings {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    crate::text::capital(&all_of(&names))
}

/// What saving a setup would do here. It holds tokens, so it is never printed.
pub struct Plan {
    /// Each command that would be new here and that something here runs later, as it is written.
    pub runs: Vec<Line>,
    pub adds: Vec<Line>,
    pub changes: Vec<Line>,
    pub stays: Vec<Line>,
    config: String,
    tokens: Vec<Kept>,
    theme: Option<ThemeFile>,
    uploads: Vec<(String, Uploads)>,
}

impl Plan {
    /// Whether a person says yes to it first. The sender may be any program on their other computer, so a
    /// command it sends is looked at also where nothing is set up.
    pub fn asks(&self) -> bool {
        !self.runs.is_empty() || self.is_set_up()
    }

    /// Whether something is set up here, or would be changed.
    pub fn is_set_up(&self) -> bool {
        !self.changes.is_empty() || !self.stays.is_empty()
    }

    fn reads_as(&self, other: &Plan) -> bool {
        let all = |p: &Plan| [&p.runs, &p.adds, &p.changes, &p.stays].map(Vec::clone);
        all(self) == all(other)
    }

    /// What is new here once it is saved.
    pub fn came(&self) -> Vec<Line> {
        let all = [&self.adds[..], &self.runs, &self.changes].concat();
        if all.is_empty() { vec![line("Nothing new", "All of it was here already")] } else { all }
    }

    /// What pictures of an added account go up with that is not here. It can start a shell to learn where
    /// programs are.
    pub fn not_here(&self) -> Option<Line> {
        let gone = self.uploads.iter().filter(|(_, with)| !is_here(with));
        let gone: Vec<String> = gone.map(|(id, with)| goes_up_with(id, with)).collect();
        (!gone.is_empty()).then(|| {
            line("Not found", format!("What pictures of {}: see Settings › Artifacts", all_of(&gone)))
        })
    }

    /// Whether a token would be kept.
    pub fn keeps_tokens(&self) -> bool {
        self.tokens.iter().any(|(_, token)| token.is_some())
    }
}

/// Whether an editor of this name, or run by this command, is on this computer.
pub type Opens<'a> = &'a dyn Fn(&str, Option<&str>) -> bool;

/// As the settings are read later, so that no other way to write a command passes unseen.
fn read<T: serde::de::DeserializeOwned>(item: Option<&Item>) -> Option<T> {
    said(item)?.try_into().ok()
}

fn said(item: Option<&Item>) -> Option<toml::Value> {
    let value = item?.clone().into_value().ok()?;
    toml::from_str::<toml::Table>(&format!("v = {}", value.decorated("", ""))).ok()?.remove("v")
}

/// One account of a host has one token at most in two places: a name says less, and so does no email.
fn same_account(a: &Connection, b: &Connection, same_token: bool) -> bool {
    let host = |c: &Connection| {
        let host =
            c.auth.host.as_deref().filter(|h| !h.trim().is_empty() && !c.provider.is_public(Some(h)))?;
        Some(host.split_once("://").map_or(host, |(_, h)| h).trim_matches('/').to_lowercase())
    };
    let email = |c: &Connection| {
        let email = c.auth.email.as_deref().map(|e| e.trim().to_lowercase());
        email.filter(|e| !e.is_empty())
    };
    a.provider == b.provider
        && host(a) == host(b)
        && match (email(a), email(b)) {
            (Some(a), Some(b)) => a == b,
            _ => a.id() == b.id() || same_token,
        }
}

fn same_tracker(a: &Connection, b: &Connection) -> bool {
    matches!((&a.tracker, &b.tracker), (Some(a), Some(b)) if a.provider == b.provider && a.site == b.site)
}

/// The accounts of `came` that are here already, each with the one here it is.
fn matched(
    came: &[Connection],
    here: &[Connection],
    same_token: &dyn Fn(&str, &str) -> bool,
) -> Vec<Option<usize>> {
    let mut out: Vec<Option<usize>> = vec![None; came.len()];
    for named_alike in [true, false] {
        for (ix, c) in came.iter().enumerate().filter(|(ix, _)| out[*ix].is_none()).collect::<Vec<_>>() {
            let found = here.iter().enumerate().position(|(at, h)| {
                let fits = !named_alike || c.id() == h.id();
                fits && !out.contains(&Some(at)) && same_account(c, h, same_token(&c.id(), &h.id()))
            });
            out[ix] = found;
        }
    }
    out
}

struct Ids(Vec<String>);

impl Ids {
    fn taken(&self, id: &str) -> bool {
        let of = |id: &str| [forge_account(id), tracker_account(id)];
        self.0.iter().any(|had| of(had).iter().any(|a| of(id).contains(a)))
    }

    fn free(&mut self, id: &str) -> String {
        let numbered = (2..).map(|n| format!("{id}-{n}"));
        let free = std::iter::once(id.to_string()).chain(numbered).find(|id| !self.taken(id));
        let free = free.unwrap_or_default();
        self.0.push(free.clone());
        free
    }
}

fn once(mut all: Vec<Connection>) -> Vec<Connection> {
    let mut seen = Vec::new();
    all.retain(|c| {
        !seen.contains(&c.id()) && {
            seen.push(c.id());
            true
        }
    });
    all
}

fn table<'a>(doc: &'a mut Table, name: &str) -> Result<&'a mut dyn TableLike> {
    doc.entry(name)
        .or_insert(Item::Table(Table::new()))
        .as_table_like_mut()
        .with_context(|| format!("config: `{name}` is not a table"))
}

fn at<'a>(doc: &'a Table, path: &[String]) -> Option<&'a Item> {
    match path {
        [key] => doc.get(key),
        [table, key] => doc.get(table)?.as_table_like()?.get(key),
        _ => None,
    }
}

/// What saving `setup` over `config` would do. It writes nothing.
pub fn plan(config: &str, setup: &Setup, tokens: &dyn Tokens, opens: Opens) -> Result<Plan> {
    let mut doc: DocumentMut = config.parse().context("the settings here do not parse")?;
    let here = Config::parse(config).context("the settings here do not parse")?;
    let came = filtered(&setup.settings).context("what came does not read")?;
    let came_cfg = Config::parse(&came.to_string()).context("what came does not read")?;
    let (had, new) = (once(here.connections.clone()), once(came_cfg.connections));
    let mut held = Vec::new();
    for c in &had {
        held.push((c.id(), tokens.get(&forge_account(&c.id()))?.filter(|t| !t.is_empty())));
    }
    let same_token = |came: &str, here: &str| {
        let held = held.iter().find(|(id, _)| id == here).and_then(|(_, t)| t.clone());
        held.is_some() && held == setup.token(came, false)
    };
    let pairs = matched(&new, &had, &same_token);
    let mut ids = Ids(had.iter().map(Connection::id).collect());
    let mut now_called: Vec<(String, String)> = Vec::new();
    let mut keeps: Vec<Kept> = Vec::new();
    let (mut runs, mut adds, mut changes, mut stays) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());

    if pairs.iter().any(Option::is_none) {
        pin_repos(&mut doc)?;
    }
    let mut added = Vec::new();
    let (mut signs_in, mut sockets, mut own) = (Vec::new(), Vec::new(), Vec::new());
    for ((c, pair), t) in new.iter().zip(&pairs).zip(tables(&came, "connections")) {
        let id = c.id();
        if let Some(h) = pair.map(|at| &had[at]) {
            let mut missing = |account: String, tracker: bool| -> Result<()> {
                let gone = tokens.get(&account)?.is_none_or(|t| t.is_empty());
                if let Some(token) = setup.token(&id, tracker).filter(|_| gone) {
                    keeps.push((account, Some(token)));
                    signs_in.push(if tracker { format!("the tracker of {}", h.id()) } else { h.id() });
                }
                Ok(())
            };
            missing(forge_account(&h.id()), false)?;
            if same_tracker(c, h) {
                missing(tracker_account(&h.id()), true)?;
            }
            now_called.push((id, h.id()));
            continue;
        }
        let free = ids.free(&id);
        let mut t = t;
        if free != id {
            assign(&mut t["name"], free.as_str());
        }
        if let Some(with) = uploads(&t) {
            let says = goes_up_with(&free, &with);
            match &with {
                Uploads::Command(_) => runs.push(line("Pictures", says)),
                Uploads::Socket(_) => sockets.push(says),
            }
            own.push((free.clone(), with));
        }
        added.push((t.clone(), setup.token(&id, false).is_some(), setup.token(&id, true).is_some()));
        // Written also where there is none: a token left under this name would sign it in as somebody.
        keeps.push((forge_account(&free), setup.token(&id, false)));
        keeps.push((tracker_account(&free), setup.token(&id, true)));
        let all = doc.entry("connections").or_insert(Item::ArrayOfTables(ArrayOfTables::new()));
        all.as_array_of_tables_mut().context("config: `connections` is not an array of tables")?.push(t);
        now_called.push((id, free));
    }

    let mut more = 0;
    let mut listed: Vec<RepoRef> = here.repos.iter().map(|p| p.repo.clone()).collect();
    for mut t in tables(&came, "repos") {
        let Some(repo) = repo_of(&t).filter(|r| !listed.iter().any(|h| h.same(r))) else { continue };
        if let Some(id) = text(&t, "connection").map(str::to_string) {
            let Some((_, now)) = now_called.iter().find(|(was, _)| *was == id) else { continue };
            assign(&mut t["connection"], now.as_str());
        }
        let all = doc.entry("repos").or_insert(Item::ArrayOfTables(ArrayOfTables::new()));
        all.as_array_of_tables_mut().context("config: `repos` is not an array of tables")?.push(t);
        listed.push(repo);
        more += 1;
    }
    for (key, had, came) in [
        ("favourites", &here.ui.favourites[..], &came_cfg.ui.favourites[..]),
        ("order", here.ui.order.named(), came_cfg.ui.order.named()),
    ] {
        let mut all = had.to_vec();
        all.extend(came.iter().filter(|r| !had.iter().any(|h| h.same(r))).cloned());
        if all.len() > had.len() {
            assign(table(&mut doc, "ui")?.entry(key).or_insert(Item::None), crate::config::named(&all));
        }
    }

    let editor = came_cfg.ui.editor.filter(|e| opens(e, came_cfg.ui.editor_command.as_deref()));
    let (mut set, mut replaced) = (Vec::new(), Vec::new());
    for Setting { path, name } in settings_in(&came) {
        let (was, now) = (said(at(&doc, &path)), said(at(&came, &path)));
        if was == now || name == "editor" && editor.is_none() {
            continue;
        }
        let Some(item) = at(&came, &path).cloned() else { continue };
        match path.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["ui", "editor_command"] => {
                runs.extend(read::<String>(Some(&item)).map(|c| line("Editor", as_written(&c))));
            }
            ["checks", check] => {
                let command = read::<Checker>(Some(&item)).map(|c| as_written(&c.command));
                runs.extend(command.map(|c| line("Check", format!("{}: {c}", one_line(check)))));
            }
            _ => {}
        }
        match &path[..] {
            [table_name, key] => drop(table(&mut doc, table_name)?.insert(key, item)),
            [key] => drop(doc.insert(key, item)),
            _ => continue,
        }
        match (was, name.as_str()) {
            (None, _) => set.push(name),
            (Some(was), "theme") => {
                let id = |v: Option<toml::Value>| {
                    v.and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
                };
                changes.push(line("Theme", format!("{}, which was {}", id(now), id(Some(was)))));
            }
            (Some(_), _) => replaced.push(name),
        }
    }
    // An editor's command is of that editor.
    if editor.is_some() && came_cfg.ui.editor_command.is_none() && here.ui.editor != editor {
        table(&mut doc, "ui")?.remove("editor_command");
    }

    adds.extend(accounts_of(&added));
    if !sockets.is_empty() {
        adds.push(line("Pictures", all_of(&sockets)));
    }
    if more > 0 {
        adds.push(line("Repositories", how_many(more)));
    }
    if !set.is_empty() {
        adds.push(line("Settings", named(set)));
    }
    if !signs_in.is_empty() {
        changes.push(line("Signed in", format!("{}, signed out here until now", all_of(&signs_in))));
    }
    if !replaced.is_empty() {
        changes.push(line("Settings", named(replaced)));
    }
    if !had.is_empty() {
        let names: Vec<String> = had.iter().map(Connection::id).collect();
        stays.push(line(
            "Accounts",
            format!(
                "{}, with the {} here",
                all_of(&names),
                one_or(names.len(), "token it has", "tokens they have")
            ),
        ));
    }
    if !here.repos.is_empty() {
        stays.push(line(
            "Repositories",
            format!(
                "{}, with {} settings",
                how_many(here.repos.len()),
                one_or(here.repos.len(), "its", "their")
            ),
        ));
    }
    let theme = setup.theme.clone().filter(|t| is_theme(&t.id));
    Ok(Plan { runs, adds, changes, stays, config: doc.to_string(), tokens: keeps, theme, uploads: own })
}

/// Saves `setup` as `shown` said, or changes nothing: where the settings here changed since so that it would do
/// something else, and where a write fails.
pub fn save(
    path: &Path,
    setup: &Setup,
    shown: &Plan,
    tokens: &dyn Tokens,
    themes: Option<&Path>,
    opens: Opens,
) -> Result<()> {
    let mut was: Vec<Kept> = Vec::new();
    let mut theme = None;
    let saved = edit_config(path, |doc| {
        let now = plan(&doc.to_string(), setup, tokens, opens)?;
        if !now.reads_as(shown) {
            bail!("the settings of this computer changed meanwhile, and nothing was saved: ask again");
        }
        *doc = now.config.parse().context("what came does not join the settings here")?;
        if let (Some(file), Some(themes)) = (&now.theme, themes) {
            let at = theme_file(themes, &file.id);
            if !at.exists() {
                theme = Some(at.clone());
                crate::disk::write_whole(&at, file.text.as_bytes())?;
            }
        }
        if !now.tokens.is_empty() {
            was = tokens.set_all(&now.tokens)?;
        }
        Ok(())
    });
    let Err(e) = saved else { return Ok(()) };
    if let Some(at) = theme {
        let _ = std::fs::remove_file(at);
    }
    if !was.is_empty() && tokens.set_all(&was).is_err() {
        return Err(e.context("the tokens that came could not be taken out again"));
    }
    Err(e)
}

/// Clones on this computer of repositories that came over.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// Each folder they are in, the one with most first.
    pub folders: Vec<(std::path::PathBuf, usize)>,
    /// How many repositories that came have no clone found.
    pub without: usize,
}

/// Gives each of `came` that has no clone yet the one among `clones`, in one write.
pub fn join(path: &Path, came: &[RepoRef], clones: &[crate::git::scan::Checkout]) -> Result<Found> {
    let mut found = Found::default();
    let mut clones: Vec<_> = clones.iter().filter(|c| !c.worktree && !c.repo.is_local()).collect();
    clones.sort_by(|a, b| a.path.cmp(&b.path));
    let clone_of = |repo: &RepoRef| clones.iter().find(|c| c.repo.same(repo));
    let mut folders: Vec<(std::path::PathBuf, usize)> = Vec::new();
    let mut put = |doc: &mut DocumentMut| {
        let Some(repos) = doc.get_mut("repos").and_then(Item::as_array_of_tables_mut) else { return };
        for t in repos.iter_mut() {
            let Some(repo) = repo_of(t).filter(|r| came.iter().any(|c| c.same(r))) else { continue };
            if let Some(clone) = clone_of(&repo).filter(|_| text(t, "path").is_none()) {
                assign(&mut t["path"], clone.path.display().to_string());
            }
            let Some(at) = text(t, "path").map(|p| crate::config::expand_home(Path::new(p))) else {
                found.without += 1;
                continue;
            };
            let folder = at.parent().unwrap_or(&at).to_path_buf();
            match folders.iter_mut().find(|(f, _)| *f == folder) {
                Some((_, n)) => *n += 1,
                None => folders.push((folder, 1)),
            }
        }
    };
    edit_config(path, |doc| {
        put(doc);
        Ok(())
    })?;
    folders.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    found.folders = folders;
    Ok(found)
}
