pub mod attached;
pub mod browser;
pub mod caption;
pub mod goes;
pub mod protocol;
pub mod route;
pub mod scan;
pub mod setup;
pub mod tags;
pub mod transport;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::config::Connection;
pub use protocol::{Hello, Identity, Kind, Refused, Scope};
use transport::Transport;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum AdapterConfig {
    Named(String),
    Run {
        run: String,
        #[serde(default)]
        identity: Option<String>,
    },
    Socket {
        socket: PathBuf,
        #[serde(default)]
        identity: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct Adapter {
    pub label: String,
    pub connection: String,
    transport: Transport,
    pub expect: Option<Identity>,
}

pub fn for_connection_id(id: &str) -> Option<Adapter> {
    for_connection(&crate::config::Config::load().ok()?.connection(id)?)
}

pub fn for_connection(conn: &Connection) -> Option<Adapter> {
    let id = conn.id();
    let identity = |i: &Option<String>| i.clone().map(|id| Identity { id, name: None });
    match &conn.artifacts {
        named if browser::takes_browser(named.as_ref()) => browser::adapter().filter(|a| a.connection == id),
        None | Some(AdapterConfig::Named(_)) => None,
        Some(AdapterConfig::Run { run, identity: i }) => Some(Adapter {
            label: format!("`{run}`"),
            connection: id,
            transport: Transport::Command(run.clone()),
            expect: identity(i),
        }),
        Some(AdapterConfig::Socket { socket, identity: i }) => Some(Adapter {
            label: socket.display().to_string(),
            connection: id,
            transport: Transport::Socket(crate::config::expand_home(socket)),
            expect: identity(i),
        }),
    }
}

static HELLOS: Mutex<Option<HashMap<String, (Hello, Instant)>>> = Mutex::new(None);

/// How long a `hello` that lacks what is asked for is kept before the adapter is asked again: a
/// newer version of it may do more, and the app should not need a restart to hear it.
const ASK_AGAIN: Duration = Duration::from_secs(10);

impl Adapter {
    fn key(&self) -> String {
        format!("{:?}", self.transport)
    }

    pub fn call(&self, op: &str, fields: Value, timeout: Duration) -> Result<Value> {
        let got = self.transport.call(&protocol::request(op, fields), timeout);
        if self.label == browser::LABEL { got.map_err(browser::not_running) } else { got }
    }

    pub fn hello(&self) -> Result<Hello> {
        self.hello_for(|_| true)
    }

    /// The adapter's `hello`, asked again when the one kept does not have what `wants` looks for
    /// and was heard more than `ASK_AGAIN` ago.
    pub fn hello_for(&self, wants: impl Fn(&Hello) -> bool) -> Result<Hello> {
        let key = self.key();
        let kept =
            HELLOS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().get(&key).cloned();
        if let Some((h, at)) = kept
            && (wants(&h) || at.elapsed() < ASK_AGAIN)
        {
            return Ok(h);
        }
        let v = self.call("hello", json!({}), Duration::from_secs(10))?;
        let h: Hello = serde_json::from_value(v).context("the adapter's hello did not parse")?;
        HELLOS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_default()
            .insert(key, (h.clone(), Instant::now()));
        Ok(h)
    }

    pub fn whoami(&self) -> Result<Identity> {
        let v = self.call("whoami", json!({}), Duration::from_secs(20))?;
        protocol::identity_of(&v).context("the adapter did not say who it acts as")
    }

    fn as_expected(&self, op: &str, fields: Value, timeout: Duration) -> Result<Value> {
        let v = match self.call(op, fields, timeout) {
            Ok(v) => v,
            Err(e) => {
                if Refused::kind_of(&e) == Kind::SignedOut {
                    note(&self.connection, Some(self.signed_out(&e)));
                }
                return Err(e);
            }
        };
        // What is only read often needs no sign-in, so it says nothing of one.
        if self.expect.is_none() && ["put", "attach", "detach"].contains(&op) {
            note(&self.connection, None);
        }
        if let Some(expect) = &self.expect {
            let Some(got) = protocol::identity_of(&v) else {
                bail!("{} did not say who it acts as", self.label)
            };
            let wrong = self.mismatch(expect, &got);
            note(&self.connection, wrong.as_deref().map(|w| self.wrong(w)));
            if let Some(w) = wrong {
                return Err(Refused::new(Kind::WrongIdentity, w).into());
            }
        }
        Ok(v)
    }

    fn signed_out(&self, e: &anyhow::Error) -> Problem {
        let who = self.expect.as_ref().and_then(|i| i.name.as_ref());
        let who = who.map(|n| format!(" as {n}")).unwrap_or_default();
        let says = format!(
            "{}: signed out where your pictures go. They can't be uploaded until you sign in{who}.",
            self.connection
        );
        let words = format!("{e:#}");
        let words = if words == protocol::NO_WORDS { "" } else { &words };
        self.problem(says, words.chars().take(600).collect())
    }

    fn mismatch(&self, expect: &Identity, got: &Identity) -> Option<String> {
        let (is, not) = (got.label(), expect.label());
        (got.id != expect.id)
            .then(|| format!("{}: signed in as {is} where your pictures go, not as {not}.", self.connection))
    }

    fn wrong(&self, mismatch: &str) -> Problem {
        self.problem(format!("{mismatch} They can't be uploaded until that is put right."), String::new())
    }

    fn problem(&self, says: String, detail: String) -> Problem {
        Problem {
            says,
            detail,
            connection: self.connection.clone(),
            signs_in: self.hello_for(|h| h.can("signin")).is_ok_and(|h| h.can("signin")),
            since: Instant::now(),
        }
    }

    /// The sites the person has to let the adapter reach before it can attach files or read them.
    pub fn blocked(&self) -> Result<Vec<String>> {
        Ok(protocol::blocked_of(&self.call("whoami", json!({}), Duration::from_secs(20))?))
    }

    /// Has the adapter open the page where the person allows what `blocked` names.
    pub fn allow(&self) -> Result<()> {
        self.call("allow", json!({}), Duration::from_secs(10)).map(drop)
    }

    /// Puts `file` up to be shown inside text (a description's picture), answering its address.
    pub fn put(&self, scope: &Scope, file: &Path) -> Result<String> {
        let (given, bytes) = read(file)?;
        self.send("put", scope, &given, &bytes)
    }

    /// Puts `file` on pull request `scope.pr` as a file of its own (an artifact's page), the
    /// way the host's own page attaches one, answering its address, or its place (`attached`) where
    /// the host gives it none.
    pub fn attach(&self, scope: &Scope, file: &Path) -> Result<String> {
        self.on_a_pull_request(scope)?;
        let (given, bytes) = read(file)?;
        self.send("attach", scope, &attached::name(&given, &bytes), &bytes)
    }

    /// Attaches `bytes` under `name`, which was made of them.
    pub fn attach_as(&self, scope: &Scope, name: &str, bytes: &[u8]) -> Result<()> {
        self.on_a_pull_request(scope)?;
        anyhow::ensure!(attached::holds(name, bytes), "{name} is not the name of what is in it");
        self.send("attach", scope, name, bytes).map(drop)
    }

    fn on_a_pull_request(&self, scope: &Scope) -> Result<()> {
        match scope.pr {
            Some(_) => Ok(()),
            None => Err(Refused::new(Kind::Unsupported, "a file is attached only to a pull request").into()),
        }
    }

    /// Every attachment of pull request `scope.pr`. Changes nothing.
    pub fn attachments(&self, scope: &Scope) -> Result<Vec<attached::File>> {
        self.does("attachments", scope, "list attachments")?;
        self.on_a_pull_request(scope)?;
        let v = self.as_expected("attachments", json!({"scope": scope}), Duration::from_secs(60))?;
        let all = v.get("attachments").context("the adapter's answer lists no attachments")?;
        serde_json::from_value(all.clone()).context("the adapter's list of attachments did not parse")
    }

    /// The bytes of the attachment `name` of pull request `scope.pr`, which are what its name says. `by`
    /// is the host's id of who put it up: a file of that name by somebody else is not theirs.
    pub fn attachment(&self, scope: &Scope, name: &str, by: Option<&str>) -> Result<Vec<u8>> {
        self.does("attachment", scope, "read attachments")?;
        let ask = json!({"scope": scope, "name": name, "by": by});
        let v = self.as_expected("attachment", ask, Duration::from_secs(60))?;
        let bytes = protocol::data_of(&v)?;
        anyhow::ensure!(
            attached::holds(name, &bytes),
            "the attachment {name} is not the file it was: somebody put another there under its name"
        );
        Ok(bytes)
    }

    /// Takes the attachment `name`, this account's own, off pull request `scope.pr`.
    pub fn detach(&self, scope: &Scope, name: &str) -> Result<()> {
        self.does("detach", scope, "take attachments off")?;
        self.acts_as_expected()?;
        self.as_expected("detach", json!({"scope": scope, "name": name}), Duration::from_secs(60)).map(drop)
    }

    /// Asks who the adapter acts as before it does what cannot be taken back: an answer says so only
    /// once it is done.
    fn acts_as_expected(&self) -> Result<()> {
        match &self.expect {
            Some(_) => self.as_expected("whoami", json!({}), Duration::from_secs(20)).map(drop),
            None => Ok(()),
        }
    }

    /// Whether the adapter does `op` for the host and account of `scope`; `does` says it in words.
    fn does(&self, op: &str, scope: &Scope, does: &str) -> Result<Hello> {
        if let (Some(theirs), Some(expect)) = (&scope.identity, &self.expect)
            && *theirs != expect.id
        {
            bail!(
                "{} is linked to {}, not to this repository's account",
                crate::text::capital(&self.label),
                expect.label()
            );
        }
        let hello = self.hello_for(|h| h.can(op))?;
        if !hello.can(op) {
            return Err(Refused::new(Kind::Unsupported, format!("{} does not {does}", self.label)).into());
        }
        if !hello.forges.is_empty() && !hello.forges.contains(&scope.forge) {
            return Err(Refused::new(
                Kind::Unsupported,
                format!("{} does this only for {}", self.label, hello.forges.join(", ")),
            )
            .into());
        }
        Ok(hello)
    }

    fn send(&self, op: &str, scope: &Scope, name: &str, bytes: &[u8]) -> Result<String> {
        let attaches = op == "attach";
        let hello = self.does(op, scope, if attaches { "attach files" } else { "put files up" })?;
        if let Some(max) = hello.max_bytes
            && bytes.len() as u64 > max
        {
            return Err(
                Refused::new(Kind::TooBig, format!("{} takes files up to {max} bytes", self.label)).into()
            );
        }
        if attaches {
            self.acts_as_expected()?;
        }
        let req = protocol::put(op, scope, name, protocol::mime(name), bytes);
        let v = self.as_expected(op, req, Duration::from_secs(120))?;
        match v.get("href").and_then(Value::as_str) {
            // A download link holds its reader's token after the `?`, and this goes in a comment.
            Some(href) if attaches && href.contains(['?', '#']) => {
                bail!(
                    "{} answered with an address that holds more than a place, which is not kept",
                    self.label
                )
            }
            Some(href) => Ok(href.to_string()),
            None if attaches => Ok(attached::place(name)),
            None => bail!("the upload gave no address"),
        }
    }

    pub fn get(&self, url: &str, timeout: Duration) -> Result<Vec<u8>> {
        if !self.hello_for(|h| h.serves(url))?.serves(url) {
            bail!("{} does not serve {url}", self.label);
        }
        protocol::data_of(&self.as_expected("get", json!({"url": url}), timeout)?)
    }

    fn check(&self) -> bool {
        // With nobody expected, it is asked only whether what went wrong is over.
        let asks =
            || known(&self.connection) && self.hello_for(|h| h.can("whoami")).is_ok_and(|h| h.can("whoami"));
        if self.expect.is_none() && !asks() {
            return false;
        }
        match self.whoami() {
            Ok(got) => {
                let wrong = self.expect.as_ref().and_then(|expect| self.mismatch(expect, &got));
                note(&self.connection, wrong.map(|w| self.wrong(&w)))
            }
            Err(e) if Refused::kind_of(&e) == Kind::SignedOut => {
                note(&self.connection, Some(self.signed_out(&e)))
            }
            Err(_) => false,
        }
    }
}

/// Why a connection's pictures cannot be uploaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub connection: String,
    pub says: String,
    /// The adapter's own words, which may name the command that signs in, or empty where it gave none.
    pub detail: String,
    /// Whether the adapter can open the sign-in itself.
    pub signs_in: bool,
    /// Tells it from one that says the same after it was solved.
    pub since: Instant,
}

/// By connection, each with whether the person put it off (`later`).
static PROBLEMS: Mutex<BTreeMap<String, (Problem, bool)>> = Mutex::new(BTreeMap::new());

/// Keeps what `connection`'s adapter said, answering whether that is news. One put off stays so while it says the same.
fn note(connection: &str, problem: Option<Problem>) -> bool {
    let mut all = PROBLEMS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(p) = problem else { return all.remove(connection).is_some() };
    match all.get_mut(connection).filter(|(was, _)| was.says == p.says) {
        Some((was, _)) => {
            *was = Problem { since: was.since, ..p };
            false
        }
        None => {
            all.insert(connection.to_string(), (p, false));
            true
        }
    }
}

fn known(connection: &str) -> bool {
    PROBLEMS.lock().unwrap_or_else(|e| e.into_inner()).contains_key(connection)
}

/// The first problem nobody put off.
pub fn problem() -> Option<Problem> {
    let all = PROBLEMS.lock().unwrap_or_else(|e| e.into_inner());
    all.values().find(|(_, later)| !later).map(|(p, _)| p.clone())
}

/// Puts `connection`'s problem off until it is solved and comes back, or is another one.
pub fn later(connection: &str) {
    if let Some((_, later)) = PROBLEMS.lock().unwrap_or_else(|e| e.into_inner()).get_mut(connection) {
        *later = true;
    }
}

pub fn check() -> bool {
    let Ok(cfg) = crate::config::Config::load() else { return false };
    let adapters: Vec<Adapter> = cfg.connections().iter().filter_map(for_connection).collect();
    let gone = {
        let mut all = PROBLEMS.lock().unwrap_or_else(|e| e.into_inner());
        let before = all.len();
        all.retain(|c, _| adapters.iter().any(|a| a.connection == *c));
        all.len() != before
    };
    adapters.iter().fold(gone, |changed, a| a.check() | changed)
}

/// Has `connection`'s adapter open its sign-in.
pub fn sign_in(connection: &str) -> Result<()> {
    let a = for_connection_id(connection).context("no adapter to sign in")?;
    a.call("signin", json!({}), Duration::from_secs(10)).map(drop)
}

/// Where to have another place set up, for whoever reads a refusal.
pub fn choose_a_place(connection: &str) -> String {
    format!(
        "Settings, under Artifacts, has a prompt for your agent that sets a place up, as `{CLI} artifact storage setup {}` does",
        crate::text::shell_arg(connection),
        CLI = crate::brand::CLI
    )
}

/// What is said of `conn` where only an adapter would do and it has none.
pub fn no_adapter(conn: &Connection) -> String {
    let id = conn.id();
    match conn.provider {
        crate::forge::ProviderKind::GitLab => {
            format!("`{id}` has no artifact adapter and needs none: GitLab takes pictures and files itself")
        }
        crate::forge::ProviderKind::GitHub if goes::is_public(conn) => {
            format!(
                "`{id}` has no artifact adapter and needs none: GitHub takes pictures and recordings itself"
            )
        }
        _ => format!("`{id}` has no artifact adapter. {}", choose_a_place(&id)),
    }
}

/// Where the files of `conn`'s repository `scope` go.
pub fn goes_of(conn: &Connection, scope: &Scope) -> goes::Goes {
    let repo = format!("{}/{}", scope.workspace, scope.repo);
    goes::of(conn, browser::linked().as_ref(), goes::At::Repository(&repo))
}

/// Puts the picture or recording `file` up for connection `connection`, the first way that takes it (`route`).
pub fn upload(
    connection: &str,
    scope: &Scope,
    file: &Path,
    downloads: impl FnOnce() -> Result<String>,
) -> Result<String> {
    let conn = crate::config::Config::load()?.connection(connection);
    let conn = conn.with_context(|| format!("no connection `{connection}`"))?;
    // A picture is shown inside the text, which an attachment cannot be.
    send(&conn, scope, file, &["put"], downloads).map_err(|e| match Refused::about_the_file(&e) {
        true => {
            let says = format!("{}. {}", format!("{e:#}").trim_end_matches('.'), choose_a_place(connection));
            Refused::new(Refused::kind_of(&e), says).into()
        }
        false => e,
    })
}

/// Puts `file`, a file of pull request `scope.pr`'s own (an artifact's page), up for connection
/// `connection` the first way that takes it (`route`), `downloads` being the repository's
/// Downloads. Fails with a refusal about the file when none does, so the caller can send text.
pub fn attach(
    connection: &str,
    scope: &Scope,
    file: &Path,
    downloads: impl FnOnce() -> Result<String>,
) -> Result<String> {
    let conn = crate::config::Config::load()?.connection(connection);
    let conn = conn.with_context(|| format!("no connection `{connection}`"))?;
    send(&conn, scope, file, &["attach", "put"], downloads)
}

/// `ops`: the adapter's that will do for this file, the first being the one that is wanted.
fn send(
    conn: &Connection,
    scope: &Scope,
    file: &Path,
    ops: &[&str],
    downloads: impl FnOnce() -> Result<String>,
) -> Result<String> {
    let there = match goes_of(conn, scope) {
        goes::Goes::Own { rest: Err(goes::Why::NoPlace), .. } => Err("there is no other place".into()),
        goes::Goes::Own { rest, .. } => rest.map_err(|why| why.to_string()),
        goes::Goes::Downloads { .. } => Ok(()),
        goes::Goes::Nowhere(why) => Err(why.to_string()),
        goes::Goes::Host(kind) => Err(format!("{} takes files itself", kind.label())),
    };
    let adapter = for_connection(conn);
    let hello = adapter.as_ref().map(|a| {
        let mut hello = a.hello_for(|h| h.can(ops[0]))?;
        hello.ops.retain(|op| ops.contains(&op.as_str()));
        Ok(hello)
    });
    let mut downloads = Some(downloads);
    route::send(hello, there, |way| match (way, &adapter) {
        (route::Way::Attach, Some(a)) => a.attach(scope, file),
        (route::Way::Put, Some(a)) => a.put(scope, file),
        (route::Way::Downloads, _) => downloads.take().context("Downloads tried twice")?(),
        (_, None) => Err(Refused::new(Kind::Unsupported, "no artifact adapter").into()),
    })
}

/// Refuses as `Unsupported` where `conn` has no adapter, so the caller can do without.
fn adapter_of(conn: Option<Adapter>) -> Result<Adapter> {
    conn.ok_or_else(|| Refused::new(Kind::Unsupported, "this connection has no artifact adapter").into())
}

/// The file of the attachment `name` that `by` put on pull request `scope.pr`, read through `conn`'s adapter.
pub fn attachment(conn: &Connection, scope: &Scope, name: &str, by: Option<&str>) -> Result<Vec<u8>> {
    adapter_of(for_connection(conn))?.attachment(scope, name, by)
}

pub fn read_attachment(connection: &str, scope: &Scope, name: &str) -> Result<Vec<u8>> {
    adapter_of(for_connection_id(connection))?.attachment(scope, name, None)
}

/// Attaches `bytes` to pull request `scope.pr` as `name`, and puts them nowhere else.
pub fn put_attachment(connection: &str, scope: &Scope, name: &str, bytes: &[u8]) -> Result<()> {
    adapter_of(for_connection_id(connection))?.attach_as(scope, name, bytes)
}

/// What a file is called, and what is in it.
fn read(file: &Path) -> Result<(String, Vec<u8>)> {
    let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    Ok((file.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string(), bytes))
}

pub fn attachments(connection: &str, scope: &Scope) -> Result<Vec<attached::File>> {
    adapter_of(for_connection_id(connection))?.attachments(scope)
}

pub fn detach(connection: &str, scope: &Scope, name: &str) -> Result<()> {
    adapter_of(for_connection_id(connection))?.detach(scope, name)
}

/// Reads into the cache what `urls` name and it has not: what is in the Downloads of `forge`'s repository with
/// the reader's own token, the rest through `conn`'s adapter. Says how many came.
pub fn fetch_all(
    forge: &dyn crate::forge::Forge,
    conn: &Connection,
    urls: impl IntoIterator<Item = String>,
) -> usize {
    let budget = Instant::now() + Duration::from_secs(15);
    let (ours, others) = urls.into_iter().partition(|url| forge.download_of(url).is_some());
    fetch_downloads(forge, ours, budget) + fetch_through_adapter(conn, others, budget)
}

/// Several at once, each address once, and none begun after `budget`.
fn fetch_downloads(forge: &dyn crate::forge::Forge, urls: Vec<String>, budget: Instant) -> usize {
    const AT_ONCE: usize = 8;
    let mut seen = HashSet::new();
    let missing = urls.into_iter().filter_map(|url| Some((cache_path(&url)?, url)));
    let missing: Vec<_> = missing.filter(|(path, _)| seen.insert(path.clone()) && !path.is_file()).collect();
    let workers = missing.len().min(AT_ONCE);
    let next = Mutex::new(missing.into_iter());
    // Not inside the loop's own line: the lock would be held while the picture is read.
    let take = || next.lock().unwrap_or_else(|e| e.into_inner()).next();
    let work = || {
        let mut got = 0;
        while let Some((path, url)) = take() {
            let left = budget.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let read = forge.read_download(&url, left).and_then(|b| b.context("not in Downloads"));
            match read.and_then(|bytes| crate::disk::write_whole(&path, &bytes)) {
                Ok(()) => got += 1,
                Err(e) => tracing::debug!(target: "murdock::http", "{url} not fetched: {e:#}"),
            }
        }
        got
    };
    let flow = crate::trace::current();
    std::thread::scope(|s| {
        let start = |_| {
            let (flow, work) = (flow.clone(), crate::forge::cache::as_here(&work));
            crate::work::spawn_scoped(s, "picture", move || {
                let _in = flow.map(crate::trace::attach);
                work()
            })
        };
        let jobs: Vec<_> = (0..workers).map(start).collect();
        jobs.into_iter().map(|job| job.join().unwrap_or(0)).sum()
    })
}

fn fetch_through_adapter(conn: &Connection, urls: Vec<String>, budget: Instant) -> usize {
    if urls.is_empty() {
        return 0;
    }
    let Some(a) = for_connection(conn) else { return 0 };
    let Ok(mut hello) = a.hello() else { return 0 };
    let mut got = 0;
    for url in urls {
        let left = budget.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        if !(hello.serves(&url) && hello.can("get")) {
            match a.hello_for(|h| h.serves(&url) && h.can("get")) {
                Ok(h) if h.serves(&url) && h.can("get") => hello = h,
                _ => continue,
            }
        }
        let Some(path) = cache_path(&url) else { continue };
        if path.is_file() {
            continue;
        }
        match a.get(&url, left).and_then(|bytes| crate::disk::write_whole(&path, &bytes)) {
            Ok(()) => got += 1,
            Err(e) => {
                tracing::debug!(target: "murdock::http", "{url} not fetched: {e:#}");
                if Refused::kind_of(&e) == Kind::Unreachable {
                    break;
                }
            }
        }
    }
    got
}

/// Bitbucket draws a picture with no width at the page's full width.
pub fn picture_markdown(href: &str, alt: &str, width_px: Option<u32>) -> String {
    let pct = width_pct(width_px);
    let (alt, href) = (clean(alt), scan::bare(href));
    format!("![{alt}]({href}){{: data-width='{pct}' data-layout='center' }}")
}

/// The line a host's description shows `file`, put up at `href`, with: Bitbucket's sized picture
/// (a local pull request's too, as its pictures go to Bitbucket's shape until pushed), else plain
/// markdown, and `caption` under it in the form the host shows (`caption.rs`). A recording is
/// named by its file, so it is known for one wherever it is read. Every line of a file a description
/// is given is written here.
pub fn description_line(
    host: crate::forge::ProviderKind,
    file: &Path,
    href: &str,
    alt: &str,
    caption: &str,
) -> String {
    let line = media_line(host, file, href, alt);
    match caption.trim().is_empty() {
        true => line,
        false => caption::set_chunk(&line, caption::Style::of(host), &caption::words(caption)),
    }
}

fn media_line(host: crate::forge::ProviderKind, file: &Path, href: &str, alt: &str) -> String {
    use crate::forge::ProviderKind;
    let bracketed = scan::bare(href);
    use crate::review::attachments::FileKind;
    match (host, FileKind::of(&file.to_string_lossy())) {
        (_, Some(FileKind::Video)) => {
            format!("![{}]({bracketed})", clean(&file.file_name().unwrap_or_default().to_string_lossy()))
        }
        (ProviderKind::Bitbucket | ProviderKind::Local, _) => {
            picture_markdown(href, alt, picture_size(file).map(|(w, _)| w))
        }
        _ => format!("![{}]({bracketed})", clean(alt)),
    }
}

/// A picture's words, less what would end them.
fn clean(words: &str) -> String {
    words.chars().filter(|c| !matches!(c, '[' | ']' | '\n' | '\r')).collect()
}

/// Whether a description's line of a file is a recording: its address or its words name a video file.
pub fn is_recording(alt: &str, href: &str) -> bool {
    use crate::review::attachments::FileKind;
    let path = href.split(['?', '#']).next().unwrap_or(href);
    FileKind::of(path) == Some(FileKind::Video) || FileKind::of(alt) == Some(FileKind::Video)
}

fn width_pct(width_px: Option<u32>) -> u32 {
    let Some(w) = width_px else { return 50 };
    let css = if w >= 1600 { w / 2 } else { w };
    (css / 8).clamp(15, 50)
}

pub fn picture_size(path: &Path) -> Option<(u32, u32)> {
    imagesize::size(path).ok().map(|s| (s.width as u32, s.height as u32))
}

pub fn picture_urls(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for shown in scan::scan_drawn(text).iter().filter(|s| s.syntax != scan::Syntax::Video) {
        let url = shown.target(text);
        if url.starts_with("https://") && !out.iter().any(|u| u == url) {
            out.push(url.to_string());
        }
    }
    out
}

pub fn cache_path(url: &str) -> Option<PathBuf> {
    Some(crate::brand::cache_dir()?.join("pictures").join(format!("{:016x}", crate::text::fnv(url))))
}

pub fn keep(url: &str, file: &Path) {
    if let Some(to) = cache_path(url) {
        let _ = std::fs::create_dir_all(to.parent().unwrap_or(Path::new(".")));
        let _ = std::fs::copy(file, to);
    }
}

pub fn cached(url: &str) -> Option<PathBuf> {
    if let Some(file) = url.strip_prefix("file://") {
        return Some(PathBuf::from(file)).filter(|p| p.is_file());
    }
    cache_path(url).filter(|p| p.is_file())
}

/// What an address that was asked for turned out to be, by what its file holds and not by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    Picture,
    Recording,
    /// It did not come, or is neither.
    Neither,
}

static FOUND: Mutex<BTreeMap<String, Found>> = Mutex::new(BTreeMap::new());

fn look(url: &str) -> Found {
    use crate::review::attachments::FileKind;
    match cached(url) {
        Some(file) if picture_size(&file).is_some() => Found::Picture,
        Some(file) if FileKind::sniffed(&file) == Some(FileKind::Video) => Found::Recording,
        _ => Found::Neither,
    }
}

/// What `url` is, and none until it was asked for. Nothing is asked for here: only a file of this computer, which
/// is here from the start, is looked into.
pub fn found(url: &str) -> Option<Found> {
    let known = FOUND.lock().unwrap_or_else(|e| e.into_inner()).get(url).copied();
    if known.is_some() || !url.starts_with("file://") {
        return known;
    }
    let is = look(url);
    FOUND.lock().unwrap_or_else(|e| e.into_inner()).insert(url.into(), is);
    Some(is)
}

/// Whether what is at `url` is a recording: by its file, and by its name where that says nothing or is not read.
pub fn films(alt: &str, url: &str) -> bool {
    match found(url) {
        Some(Found::Recording) => true,
        Some(Found::Picture) => false,
        Some(Found::Neither) | None => is_recording(alt, url),
    }
}

/// Whether what is at `url`, which is not here, may still come: it was not asked for yet.
pub fn coming(url: &str) -> bool {
    url.starts_with("https://") && found(url).is_none()
}

/// Notes what `urls` are, now that they were asked for.
pub fn asked_for(urls: &[String]) {
    let all: Vec<_> = urls.iter().map(|url| (url.clone(), look(url))).collect();
    FOUND.lock().unwrap_or_else(|e| e.into_inner()).extend(all);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_coming_until_it_was_asked_for() {
        let url = "https://example.invalid/asked-for.png".to_string();
        assert!(coming(&url) && !coming("http://example.invalid/a.png") && !coming("file:///nowhere.png"));
        asked_for(std::slice::from_ref(&url));
        assert!(!coming(&url));
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sign-in.png");
        std::fs::write(&file, "<html>").unwrap();
        let url = format!("file://{}", file.display());
        asked_for(std::slice::from_ref(&url));
        assert!(
            cached(&url).is_some() && found(&url) == Some(Found::Neither),
            "a sign-in page is no picture"
        );
    }

    #[test]
    fn what_a_file_holds_says_what_it_is_and_not_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let png =
            [b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(), &[0, 0, 0, 9, 0, 0, 0, 9, 8, 6, 0, 0, 0]].concat();
        for (name, bytes, is) in [
            ("7f3a", &b"\0\0\0\x18ftypisom"[..], Found::Recording),
            ("8c", b"\x1a\x45\xdf\xa3 webm", Found::Recording),
            ("run.mp4", &png, Found::Picture),
            ("page.mp4", b"<html>", Found::Neither),
        ] {
            let url = format!("file://{}", dir.path().join(name).display());
            assert_eq!(found(&url), Some(Found::Neither), "it is not here yet");
            std::fs::write(dir.path().join(name), bytes).unwrap();
            asked_for(std::slice::from_ref(&url));
            assert_eq!(found(&url), Some(is), "{name}");
            assert_eq!(films("", &url), is == Found::Recording || name == "page.mp4", "{name}");
        }
        assert_eq!(found("https://example.invalid/never-asked.mp4"), None);
    }

    #[test]
    fn only_a_host_that_takes_no_pictures_needs_an_adapter() {
        let says = |provider: &str| {
            no_adapter(&serde_json::from_value(json!({"name": "work", "provider": provider})).unwrap())
        };
        let bitbucket = says("bitbucket");
        assert!(bitbucket.contains("artifact storage setup work"), "{bitbucket}");
        for provider in ["github", "gitlab"] {
            let says = says(provider);
            assert!(says.contains("needs none") && !says.contains("artifact storage setup"), "{says}");
        }
    }

    /// Called by the one test here that notes problems: they are the program's.
    #[cfg(unix)]
    fn a_problem_put_off_is_told_again_once_it_was_solved_or_is_another() {
        let says = |c: &str, says: &str| Problem {
            connection: c.into(),
            says: says.into(),
            detail: String::new(),
            signs_in: true,
            since: Instant::now(),
        };
        let shown = || problem().map(|p| (p.connection, p.says));
        let is = |c: &str, says: &str| Some((c.to_string(), says.to_string()));
        assert!(note("a", Some(says("a", "out"))));
        assert_eq!(shown(), is("a", "out"));
        later("a");
        assert!(!note("a", Some(says("a", "out"))), "the same again is no news");
        assert_eq!(shown(), None);
        note("b", Some(says("b", "out")));
        assert_eq!(shown(), is("b", "out"), "another connection");
        assert!(note("b", None));
        note("a", Some(says("a", "as Bo")));
        assert_eq!(shown(), is("a", "as Bo"), "another problem");
        later("a");
        assert!(note("a", None));
        note("a", Some(says("a", "as Bo")));
        assert_eq!(shown(), is("a", "as Bo"), "solved, and back");
        note("a", None);
    }

    #[test]
    fn no_picture_is_begun_once_the_time_for_all_is_up() {
        use crate::forge::{Forge, ProviderKind, fake::FakeForge};
        let fake = FakeForge::new(ProviderKind::Bitbucket);
        let url = "https://bitbucket.org/acme/webapp/downloads/late.png".to_string();
        assert!(fake.download_of(&url).is_some());
        assert_eq!(fetch_downloads(&fake, vec![url], Instant::now()), 0);
        assert_eq!(fake.calls("read_download"), 0);
    }

    #[test]
    fn a_picture_is_written_at_a_width_that_does_not_fill_the_page() {
        let md = picture_markdown("https://bitbucket.org/x/y/images/1-a.png", "a", Some(2400));
        assert_eq!(
            md,
            "![a](https://bitbucket.org/x/y/images/1-a.png){: data-width='50' data-layout='center' }"
        );
        assert_eq!(width_pct(Some(320)), 40);
        assert_eq!(width_pct(Some(40)), 15);
        assert_eq!(width_pct(None), 50);
        assert_eq!(
            picture_markdown("h", "a [b](c)", None),
            "![a b(c)](h){: data-width='50' data-layout='center' }"
        );
    }

    #[test]
    fn every_https_picture_is_found_once_and_the_adapter_picks() {
        let text = "a ![](https://bitbucket.org/%7B%7D/x/images/1.png){: data-width='33' } b \
                    ![c](https://example.com/c.png) ![](https://bitbucket.org/%7B%7D/x/images/1.png) \
                    ![](file:///tmp/a.png) ![](http://plain/x)";
        assert_eq!(
            picture_urls(text),
            vec!["https://bitbucket.org/%7B%7D/x/images/1.png", "https://example.com/c.png"]
        );
        let shown = "<img width=\"400\" src=\"https://x.test/1.png\">\n\n![a](<https://x.test/a (b).png>)\n\n\
                     `![](https://x.test/code.png)` <video src=\"https://x.test/v.mp4\"></video>";
        assert_eq!(picture_urls(shown), ["https://x.test/1.png", "https://x.test/a (b).png"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_command_adapter_puts_a_file_up_as_the_account_it_must_be() {
        a_problem_put_off_is_told_again_once_it_was_solved_or_is_another();

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.png");
        std::fs::write(&file, b"png").unwrap();
        let script = r#"read l; case "$l" in
            *'"op":"hello"'*) echo '{"ok":true,"name":"t","ops":["put"],"serves":[]}';;
            *) echo '{"ok":true,"href":"https://cdn/x.png","identity":{"id":"me"}}';;
          esac"#;
        let a = Adapter {
            label: "test".into(),
            connection: "c".into(),
            transport: Transport::Command(script.into()),
            expect: Some(Identity { id: "me".into(), name: None }),
        };
        let scope =
            Scope { forge: "github".into(), workspace: "w".into(), repo: "r".into(), ..Default::default() };
        assert_eq!(a.put(&scope, &file).unwrap(), "https://cdn/x.png");
        let theirs = Scope { identity: Some("someone".into()), ..scope.clone() };
        assert!(a.put(&theirs, &file).is_err());
        let wrong = Adapter { expect: Some(Identity { id: "you".into(), name: None }), ..a };
        let e = wrong.put(&scope, &file).unwrap_err();
        assert_eq!(Refused::kind_of(&e), Kind::WrongIdentity);
        assert!(
            problem()
                .is_some_and(|p| p.says.starts_with("c: signed in as me ") && p.says.contains("not as you."))
        );
        let out = |e| wrong.signed_out(&Refused::new(Kind::SignedOut, e).into()).detail;
        assert_eq!((out(protocol::NO_WORDS), out("run this")), (String::new(), "run this".into()));
        let _ = std::fs::remove_dir_all(dir);
    }
}
