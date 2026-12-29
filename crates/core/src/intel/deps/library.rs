//! The code of a library that is not on this computer: which version the project's lock file has, whether its registry
//! may be asked (`registry`), and one archive of it, fetched, checked, unpacked and kept.
//!
//! Nothing of a library is ever run. What comes is a stranger's: it is held to the hash of the lock file before a byte is
//! unpacked, and only files that are read as code are written, each inside its own folder. Links are left out, and so is
//! what begins with a dot.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256, Sha512};

use super::link;
use super::lock::{self, Archive, Asked, Found, Hash, Kind, Locked};
use super::plain::{self, Text};
use super::registry::{self, May, Packed, Registry, is_name};
use super::{Ctx, Root, Spec, own_packages, stamp};
use crate::config::Config;
use crate::intel::exact::{Repository, Shell, Zipped, lock_at, remove_all, repository_of, zipped};
use crate::intel::pack_source::{Trouble, What};
use crate::text::{fnv, some};

/// The most that one archive may be, packed.
const MOST_PACKED: u64 = 64 << 20;
/// The most it may open into, all of it counted and not only what is kept.
const MOST_OPENED: u64 = 512 << 20;
/// A file that is longer is none that anybody reads as code.
const MOST_OF_A_FILE: u64 = 4 << 20;
const MOST_FILES: usize = 100_000;
/// For the answer and all of it.
const WITHIN: Duration = Duration::from_secs(60);
/// The most that is kept of all of them.
const MOST_KEPT: u64 = 500 << 20;
/// One that was read so lately stays, whatever is kept.
const FRESH: Duration = Duration::from_secs(10 * 60);

/// Where registries are asked for instead of their hosts, for a made-up run: `http://127.0.0.1:PORT` serves
/// `/registry.npmjs.org/…`. It is heeded in no other run, and only on this computer.
pub const HOST_ENV: &str = crate::env_var!("LIBRARIES_HOST");

/// What the project's lock file says of a library whose code is not here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InLock {
    /// The lock file, from the checkout.
    pub file: String,
    /// The library as its registry calls it.
    pub package: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The registry that may be asked for its code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
    /// Why nobody is asked for it, a sentence without its full stop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_asked: Option<String>,
    /// Its registry is told its name only once a person says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks: Option<Asks>,
    /// Why it did not come.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    /// How it is fetched, where it may be.
    #[serde(skip)]
    pub want: Option<Box<Want>>,
    /// Its name may be told to a public site: by a fetch, and by a link that the person follows.
    #[serde(skip)]
    pub may_be_told: bool,
}

/// What a person is asked before a name is told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asks {
    /// Why it is not told by itself: it goes on after "…would see its name, and".
    pub why: String,
    /// What the yes holds for in the project: the names of an owner, `github.com/acme`, or this one that has none.
    pub names: String,
}

impl InLock {
    /// In one line whom it would ask, and how far a yes goes.
    pub fn question(&self) -> Option<String> {
        let (asks, registry) = (self.asks.as_ref()?, self.registry.as_ref()?);
        let more = match asks.names == self.package {
            true => String::new(),
            false => format!(" Your yes holds for {} in this project.", asks.names),
        };
        Some(format!("{registry} would see its name, and {}.{more}", asks.why))
    }
}

/// A person's yes: these names of the repository may be told, each as `REGISTRY/OWNER`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    #[serde(flatten)]
    pub repository: Repository,
    pub names: Vec<String>,
}

impl Told {
    /// `proxy.golang.org may be told of github.com/acme and golang.zx2c4.com`
    pub fn says(&self) -> String {
        let mut all: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for (host, name) in self.names.iter().filter_map(|name| name.split_once('/')) {
            all.entry(host).or_default().push(name.to_string());
        }
        let one = |(host, names): (&str, Vec<String>)| {
            format!("{host} may be told of {}", some(&names, usize::MAX))
        };
        all.into_iter().map(one).collect::<Vec<_>>().join(" · ")
    }
}

/// What a yes to `asks` of the registry `host` is kept as.
fn kept_as(host: &str, names: &str) -> String {
    format!("{host}/{names}")
}

/// Whether a person let `name` be told, for the repository at `root`.
fn is_allowed(root: &Path, name: &str) -> bool {
    let told = told();
    let has_it = |told: &&Told| told.names.iter().any(|known| known == name);
    let mut told = told.iter().filter(has_it).peekable();
    if told.peek().is_none() {
        return false;
    }
    let repository = repository_of(root);
    told.any(|told| Some(&told.repository) == repository.as_ref())
}

/// Keeps a person's yes to the question that `lock` asks, for the repository at `root`. Only what they pressed or typed may
/// call it.
pub fn allow(root: &Path, lock: &InLock) -> Result<()> {
    let (asks, registry) = lock.asks.as_ref().zip(lock.registry.as_ref()).context("nothing is asked")?;
    let repository = repository_of(root).with_context(|| format!("{} is no repository", root.display()))?;
    Config::write_tells_names(&repository, Some(&kept_as(registry, &asks.names))).map(drop)
}

/// Every such yes.
pub fn told() -> Vec<Told> {
    Config::load().map(|cfg| cfg.tells_names).unwrap_or_default()
}

/// Takes every such yes of a repository back.
pub fn take_back(repository: &Repository) -> Result<()> {
    Config::write_tells_names(repository, None).map(drop)
}

/// One archive, and what becomes of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Want {
    pub package: String,
    pub version: String,
    /// The lock file's name.
    pub lock: String,
    pub address: String,
    /// The only hosts that are asked.
    pub hosts: Vec<String>,
    pub hash: Option<Hash>,
    packed: Packed,
    within: Option<String>,
    outer: Option<String>,
    /// The endings of the files that are kept.
    extensions: Vec<String>,
    /// Its folder in the shelf.
    folder: String,
}

impl Want {
    /// The registry that is asked.
    pub fn host(&self) -> &str {
        self.address.split('/').nth(2).unwrap_or_default()
    }
}

/// Of a library that was fetched, how it came.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fetched {
    /// The lock file that names its version, from the checkout.
    pub lock: String,
    pub registry: String,
    /// The lock file has a hash of it, and it is that.
    pub checked: bool,
}

/// One GET over https, of the hosts named and no other: the address, the hosts, and the most it may send.
pub type Get<'a> = &'a dyn Fn(&str, &[String], u64) -> Result<Vec<u8>>;

/// What a lock file has for `name`, and the lock file, from the checkout.
struct Held {
    lock: PathBuf,
    kind: Kind,
    said: InFile,
}

#[derive(Clone)]
struct InFile {
    found: Found,
    /// The file has a hash of all of them (`lock::has_every_hash`).
    has_every_hash: bool,
    /// It is there, and was not read (`plain`).
    is_unread: bool,
    /// The same of a file beside it that it is read with: `go.sum`.
    unread_beside: Option<String>,
}

/// The nearest lock file above the reading file that has `name`, as the library `by` needs it or else the project.
fn held(ctx: &Ctx, spec: &Spec, name: &str, by: Option<&str>) -> Option<Held> {
    /// A lock file is asked for one name several times in one click, and reading a long one takes some milliseconds.
    const FRESH: Duration = Duration::from_secs(5);
    type Key = (PathBuf, PathBuf, String, Option<String>);
    type Known = HashMap<Key, (Instant, (u64, u64), InFile)>;
    static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
    let memory = || KNOWN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    let from =
        |dir: &Path| ctx.from_dir.strip_prefix(dir).ok().map(|f| f.to_string_lossy().replace('\\', "/"));
    let called = spec.file.registry.as_ref().and_then(|r| r.called.get(name)).map_or(name, String::as_str);
    for dir in ctx.from_dir.ancestors().take_while(|dir| dir.starts_with(&ctx.root)) {
        for rule in &spec.file.locks {
            for file in &rule.file {
                let path = dir.join(file);
                let Some(stamp) = stamp(&path) else { continue };
                let key = (path.clone(), ctx.from_dir.clone(), called.to_string(), by.map(str::to_string));
                let known =
                    memory().get(&key).filter(|(at, was, _)| at.elapsed() < FRESH && *was == stamp).cloned();
                let said = match known {
                    Some((_, _, said)) => said,
                    None => {
                        let unread_beside = RefCell::new(None);
                        let read = |file: &str| {
                            let text = plain::read(&ctx.root, &dir.join(file), plain::MOST_OF_A_LOCK);
                            if text == Text::Unread {
                                *unread_beside.borrow_mut() = Some(file.to_string());
                            }
                            text.is()
                        };
                        let folder = from(dir).unwrap_or_default();
                        let asked = Asked { name: called, folder: &folder, by, read: &read };
                        let said = match plain::read(&ctx.root, &path, plain::MOST_OF_A_LOCK) {
                            Text::Nowhere => continue,
                            Text::Unread => {
                                let found = Found::Nobody;
                                InFile { found, has_every_hash: true, is_unread: true, unread_beside: None }
                            }
                            Text::Is(text) => InFile {
                                found: lock::find(rule.kind, &text, &asked),
                                has_every_hash: lock::has_every_hash(rule.kind, &text),
                                is_unread: false,
                                unread_beside: unread_beside.take(),
                            },
                        };
                        let mut all = memory();
                        if all.len() > 2000 {
                            all.clear();
                        }
                        all.insert(key, (Instant::now(), stamp, said.clone()));
                        said
                    }
                };
                if said.found != Found::Nobody || said.is_unread {
                    let lock = path.strip_prefix(&ctx.root).unwrap_or(&path).to_path_buf();
                    return Some(Held { lock, kind: rule.kind, said });
                }
            }
        }
    }
    None
}

/// The library that `path`, as the code writes it, is in, for a spec whose lock file says so.
pub fn whose(ctx: &Ctx, spec: &Spec, path: &str) -> Option<Locked> {
    match held(ctx, spec, path, None)?.said.found {
        Found::One(locked) => Some(*locked),
        _ => None,
    }
}

/// What the lock file says of the library that the code calls `name`, and whether its code may be fetched. `by`: the library
/// whose code calls it so.
pub fn in_lock(ctx: &Ctx, spec: &Spec, name: &str, by: Option<&str>) -> Option<InLock> {
    let held = held(ctx, spec, name, by)?;
    let file = held.lock.to_string_lossy().replace('\\', "/");
    let its_name = file.rsplit('/').next().unwrap_or(&file).to_string();
    let plain = |package: &str, version: Option<String>, not_asked: Option<String>| InLock {
        file: file.clone(),
        package: package.to_string(),
        version,
        registry: None,
        not_asked,
        asks: None,
        failed: None,
        want: None,
        may_be_told: false,
    };
    if held.said.is_unread {
        return Some(plain(name, None, Some(was_not_read(&its_name))));
    }
    let locked = match held.said.found.clone() {
        Found::One(locked) => *locked,
        Found::Several(package, versions) => {
            let many = versions.len();
            let all = versions.into_iter().take(4).collect::<Vec<_>>().join(", ");
            let why = match many {
                0 | 1 => {
                    format!("{its_name} has it from several places, and nothing says which one is meant here")
                }
                many => {
                    format!(
                        "{its_name} has it in {many} versions ({all}), and nothing says which one is meant here"
                    )
                }
            };
            return Some(plain(&package, None, Some(why)));
        }
        Found::Nobody => return None,
    };
    let version = Some(locked.version.clone()).filter(|v| !v.is_empty());
    let its = plain(&locked.package, version, None);
    let Some(registry) = &spec.file.registry else { return Some(its) };
    let names = registry::owner_of(held.kind, &locked.package).unwrap_or(&locked.package);
    let may = registry.may_be_told(ctx, (held.kind, &its_name), &locked, &owners(ctx, spec));
    let is_open = match &may {
        May::No(why) => return Some(InLock { not_asked: Some(why.clone()), ..its }),
        May::Ask(_) => true,
        // What the person's shell would say is not known before a fetch, so until then no link tells it either.
        May::Yes => locked.from == lock::From::Unsaid && ctx.shell == Shell::NotAsked,
    };
    let has_a_yes = is_open && is_allowed(&ctx.root, &kept_as(&registry.host(), names));
    let asks = match may {
        May::Ask(why) if !has_a_yes => Some(Asks { why, names: names.to_string() }),
        _ => None,
    };
    let its = InLock { may_be_told: !is_open || has_a_yes, asks, ..its };
    Some(fetched_by(spec, registry, &held, &its_name, &locked, its))
}

fn was_not_read(file: &str) -> String {
    format!("{file} is no plain file, or too long, and was not read")
}

/// `its`, with how it is fetched, or why it is not.
fn fetched_by(
    spec: &Spec,
    registry: &Registry,
    held: &Held,
    lock: &str,
    locked: &Locked,
    its: InLock,
) -> InLock {
    let not = |why: String| InLock { not_asked: Some(why), asks: None, ..its.clone() };
    let hashes = if held.kind == Kind::Go { "go.sum" } else { lock };
    match best(&locked.files).map(|file| &file.hash) {
        Some(Some(Hash::Unread)) => return not(format!("Its hash in {hashes} cannot be read")),
        Some(None) if let Some(file) = &held.said.unread_beside => return not(was_not_read(file)),
        Some(None) if held.said.has_every_hash => return not(format!("{hashes} has no hash of it")),
        _ => {}
    }
    match wanted(spec, registry, lock, locked) {
        Some(want) => InLock { registry: Some(registry.host()), want: Some(Box::new(want)), ..its },
        None => not(format!("{lock} does not say which file of it to fetch")),
    }
}

/// Whether a public site may be told the name of a library by a link: where its registry may be too, or, with no kind of
/// lock file to say it, as `link` has it. `by`: the library that it was reached through.
pub fn may_be_told(ctx: &Ctx, spec: &Spec, of: &link::Library, by: Option<&str>) -> bool {
    match &spec.file.registry {
        Some(registry) if spec.file.locks.is_empty() => link::may_name(ctx, spec, registry, of),
        _ => in_lock(ctx, spec, of.package, by).is_some_and(|lock| lock.may_be_told),
    }
}

/// The names of whoever has the project: its remotes' owners, and the owners in the names of its own packages.
pub(super) fn owners(ctx: &Ctx, spec: &Spec) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let mut add = |name: &str| {
        let name = name.trim_start_matches('@');
        if !name.is_empty() && !registry::NOBODY_S.contains(&name) && !all.iter().any(|a| a == name) {
            all.push(name.to_string());
        }
    };
    for package in own_packages(spec, ctx) {
        let parts: Vec<&str> = package.split(['/', '\\']).collect();
        // The last is the package's own name. A host has its owner's name in it.
        for part in &parts[..parts.len() - 1] {
            part.split('.').for_each(&mut add);
        }
    }
    let git = crate::git::Git::open(&ctx.root);
    for address in git.and_then(|git| git.remote_urls()).unwrap_or_default() {
        let rest = address.split_once("://").map_or(address.as_str(), |(_, rest)| rest);
        let rest = rest.split_once('@').map_or(rest, |(_, rest)| rest);
        let parts: Vec<&str> = rest.split(['/', ':']).filter(|p| !p.is_empty()).collect();
        // A folder of this computer says nothing of who has it.
        if address.starts_with(['/', '.']) || address.starts_with("file:") || parts.is_empty() {
            continue;
        }
        // `github-work` is a name in the person's ssh settings for the host.
        if !parts[0].split(['-', '_']).next().is_some_and(|word| registry::NOBODY_S.contains(&word)) {
            parts[0].split('.').for_each(&mut add);
        }
        parts[1..parts.len() - 1].iter().for_each(|part| add(part));
    }
    all
}

/// The archive that is fetched of `locked`: of a Python package's the one for every computer, or else one that is built,
/// as its folders are those that an import names, or else the source.
fn best(files: &[Archive]) -> Option<&Archive> {
    let rank = |archive: &&Archive| match archive.name.as_str() {
        name if name.ends_with("-none-any.whl") => 0,
        name if name.ends_with(".whl") => 1,
        _ => 2,
    };
    files.iter().filter(|f| !f.name.ends_with(".egg") && !f.name.ends_with(".exe")).min_by_key(rank)
}

fn wanted(spec: &Spec, registry: &Registry, lock: &str, locked: &Locked) -> Option<Want> {
    let archive = best(&locked.files)?;
    let folder = folder_of(spec, locked)?;
    Some(Want {
        package: locked.package.clone(),
        version: locked.version.clone(),
        lock: lock.to_string(),
        address: registry.address_of(locked, archive)?,
        hosts: registry.hosts.clone(),
        hash: archive.hash.clone(),
        packed: match registry.packed {
            Packed::ByName if archive.name.ends_with(".whl") || archive.name.ends_with(".zip") => Packed::Zip,
            Packed::ByName => Packed::TarGz,
            packed => packed,
        },
        within: registry.within.clone(),
        outer: match &registry.outer {
            // All of a wheel lies side by side, and a source archive is in one folder.
            Some(_) if archive.name.ends_with(".whl") => None,
            outer => outer
                .as_ref()
                .map(|outer| outer.replace("{name}", &locked.package).replace("{version}", &locked.version)),
        },
        extensions: spec.file.extensions.clone(),
        folder,
    })
}

/// Where a library is kept in the shelf. The end of it is another for another hash, and for a name in other capitals,
/// which not every disk tells apart.
fn folder_of(spec: &Spec, locked: &Locked) -> Option<String> {
    if !is_name(&locked.package) || !is_name(&locked.version) || !is_name(&spec.file.name) {
        return None;
    }
    let named = format!("{}@{}", locked.package.replace('/', "+"), locked.version.replace('/', "+"));
    let file = best(&locked.files).map(|f| format!("{f:?}")).unwrap_or_default();
    // Whoever can make two that end alike could have their own code read under another's name.
    let end = Sha256::digest(format!("{}\n{}\n{file}", locked.package, locked.version));
    let named: String = named.chars().take(150).collect();
    Some(format!("{}/{named}-{}", spec.file.name, crate::text::hex(&end)))
}

/// Where the fetched libraries are.
#[derive(Debug, Clone)]
pub struct Shelf {
    at: PathBuf,
    most: u64,
    fresh: Duration,
}

impl Shelf {
    pub fn of(ctx: &Ctx) -> Shelf {
        Shelf::at(&ctx.cache.join("libraries"))
    }

    pub fn at(folder: &Path) -> Shelf {
        Shelf { at: folder.to_path_buf(), most: MOST_KEPT, fresh: FRESH }
    }

    /// The same, with other limits.
    pub fn with_limits(self, most: u64, fresh: Duration) -> Shelf {
        Shelf { most, fresh, ..self }
    }

    /// Where the code of `want` is once it is here.
    pub fn code(&self, want: &Want) -> PathBuf {
        self.at.join(&want.folder).join("code")
    }

    /// Fetches one library, checks it, unpacks it and keeps it. Two programs that want the same one wait for each other.
    pub fn fetch(&self, want: &Want, get: Get) -> Result<()> {
        let home = self.at.join(&want.folder);
        let shelf = home.parent().context("it has no place")?;
        std::fs::create_dir_all(shelf).context(NOT_KEPT)?;
        let lock = shelf.join(format!(".{:02x}.lock", fnv(&want.folder) % 32));
        let _alone = lock_at(&lock).and_then(|file| Ok(file.lock().map(|()| file)?)).context(NOT_KEPT)?;
        if home.join("code").is_dir() {
            return Ok(());
        }
        let bytes = get(&want.address, &want.hosts, MOST_PACKED)?;
        let mut left = Budget::new();
        ensure!(is_it(want, &bytes, &mut left)?, What::OtherBytes.of(&want.address));
        let part = Part(shelf.join(format!(".part-{}", uuid::Uuid::new_v4().simple())));
        std::fs::create_dir(&part.0).context(NOT_KEPT)?;
        let mut left = Budget::new();
        let size = unpack(want, &bytes, &part.0.join("code"), &mut left)?;
        std::fs::write(part.0.join("size"), size.to_string()).context(NOT_KEPT)?;
        std::fs::write(part.0.join("used"), "").context(NOT_KEPT)?;
        // Only half of one can be there: no other program is at it, and a whole one was looked for above.
        remove_all(&home).context(NOT_KEPT)?;
        std::fs::rename(&part.0, &home).context(NOT_KEPT)?;
        self.tidy();
        Ok(())
    }

    /// Takes away the ones that nobody read for the longest time, until no more is kept than may be.
    pub fn tidy(&self) {
        let list = |at: &Path| std::fs::read_dir(at).into_iter().flatten().flatten().map(|e| e.path());
        let age = |at: &Path| {
            let changed = std::fs::metadata(at).and_then(|m| m.modified()).ok()?;
            Some(SystemTime::now().duration_since(changed).unwrap_or_default())
        };
        let mut all = Vec::new();
        for home in list(&self.at).filter(|shelf| shelf.is_dir()).flat_map(|shelf| list(&shelf)) {
            let name = home.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if name.starts_with(".part-") {
                // Of a program that was ended: one that is at it needs no hour.
                if age(&home).is_some_and(|age| age > Duration::from_secs(3600)) {
                    let _ = remove_all(&home);
                }
                continue;
            }
            if name.starts_with('.') {
                continue;
            }
            let size = std::fs::read_to_string(home.join("size")).ok().and_then(|s| s.parse::<u64>().ok());
            all.push((age(&home.join("used")).unwrap_or(Duration::MAX), size.unwrap_or(0), home));
        }
        let mut kept: u64 = all.iter().map(|(_, size, _)| size).sum();
        all.sort_by_key(|(age, ..)| std::cmp::Reverse(*age));
        for (age, size, home) in all {
            if kept <= self.most || age < self.fresh {
                break;
            }
            // At once out of the way, so that nobody reads one that is half gone.
            let gone = home.with_file_name(format!(".part-{}", uuid::Uuid::new_v4().simple()));
            if std::fs::rename(&home, &gone).is_ok() {
                let _ = remove_all(&gone);
                kept -= size;
            }
        }
    }
}

/// The version of `package` from a registry that the lock file means for the reading file, or for the library `by`.
pub(super) fn meant(ctx: &Ctx, spec: &Spec, package: &str, by: Option<&str>) -> Option<String> {
    match held(ctx, spec, package, by)?.said.found {
        Found::One(one) if !matches!(one.from, lock::From::Private(_)) => Some(one.version),
        _ => None,
    }
}

/// The library `package` as it was fetched, at the version of the lock file.
pub(super) fn kept(ctx: &Ctx, spec: &Spec, package: &str, by: Option<&str>) -> Option<Root> {
    let registry = spec.file.registry.as_ref()?;
    let shelf = Shelf::of(ctx);
    // Without any fetched library no lock file is read.
    let _any = std::fs::read_dir(shelf.at.join(&spec.file.name)).ok()?.next()?;
    let held = held(ctx, spec, package, by)?;
    let Found::One(locked) = held.said.found else { return None };
    // A folder in a module is not the module.
    let registered = registry.called.get(package).map_or(package, String::as_str);
    if spec.file.nested && locked.package != registered {
        return None;
    }
    let home = shelf.at.join(folder_of(spec, &locked)?);
    let code = home.join("code");
    if !code.is_dir() {
        return None;
    }
    let used = home.join("used");
    if std::fs::metadata(&used)
        .and_then(|m| m.modified())
        .is_ok_and(|at| at.elapsed().is_ok_and(|a| a.as_secs() > 60))
    {
        let _ = std::fs::write(&used, "");
    }
    let mut places = registry.inside.iter().map(|at| code.join(at.replace("{package}", package)));
    let path = match registry.inside.is_empty() {
        true => code.clone(),
        false => places.find(|at| at.exists()).unwrap_or(code),
    };
    Some(Root {
        path,
        archive: false,
        package: locked.package.clone(),
        version: Some(locked.version.clone()),
        group: None,
        inner: String::new(),
        fetched: Some(Fetched {
            lock: held.lock.to_string_lossy().replace('\\', "/"),
            registry: registry.host(),
            checked: best(&locked.files).is_some_and(|f| f.hash.is_some()),
        }),
    })
}

/// What else lies beside a fetched library in its archive and is imported as `package`: `_pytest` of `pytest`.
pub(super) fn beside(spec: &Spec, library: &Root, package: &str) -> Option<Root> {
    let registry =
        spec.file.registry.as_ref().filter(|r| !r.inside.is_empty() && library.fetched.is_some())?;
    let code = library.path.ancestors().find(|at| at.file_name().is_some_and(|name| name == "code"))?;
    let mut places = registry.inside.iter().map(|at| code.join(at.replace("{package}", package)));
    Some(Root { path: places.find(|at| at.exists())?, ..library.clone() })
}

/// A folder that goes when it was not renamed.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = remove_all(&self.0);
    }
}

/// What an archive may still take.
struct Budget {
    bytes: u64,
    files: usize,
    until: Instant,
}

impl Budget {
    fn new() -> Budget {
        Budget { bytes: MOST_OPENED, files: MOST_FILES, until: Instant::now() + WITHIN }
    }

    fn file(&mut self) -> Result<()> {
        self.files = self.files.checked_sub(1).context("its archive holds far too many files")?;
        ensure!(Instant::now() < self.until, "its archive takes too long to open");
        Ok(())
    }

    fn take(&mut self, bytes: u64) -> Result<()> {
        self.bytes =
            self.bytes.checked_sub(bytes).context("its archive opens into far more than a library is")?;
        Ok(())
    }
}

/// Reads through, and no further than the budget goes.
struct Within<'b, R> {
    from: R,
    left: &'b std::cell::RefCell<&'b mut Budget>,
}

impl<R: Read> Read for Within<'_, R> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        let read = self.from.read(into)?;
        let mut left = self.left.borrow_mut();
        left.take(read as u64).map_err(|e| std::io::Error::other(e.to_string()))?;
        if Instant::now() >= left.until {
            return Err(std::io::Error::other("its archive takes too long to open"));
        }
        Ok(read)
    }
}

/// Whether these are the bytes that the lock file names. Without a hash there it is the word of the registry, which was
/// asked over https for that one version.
fn is_it(want: &Want, bytes: &[u8], left: &mut Budget) -> Result<bool> {
    Ok(match &want.hash {
        None => true,
        Some(Hash::Sha1(sum)) => sha1_smol::Sha1::from(bytes).digest().bytes().as_slice() == sum,
        Some(Hash::Sha256(sum)) => Sha256::digest(bytes).as_slice() == sum,
        Some(Hash::Sha512(sum)) => Sha512::digest(bytes).as_slice() == sum,
        Some(Hash::GoFiles(sum)) => go_hash(bytes, left)? == *sum,
        Some(Hash::Unread) => false,
    })
}

/// Go's hash of a module: of a line `HASH  NAME` for each file, by name.
fn go_hash(zip: &[u8], left: &mut Budget) -> Result<Vec<u8>> {
    let mut lines: BTreeMap<String, String> = BTreeMap::new();
    for file in zipped(zip).context(OPENS_NOT)? {
        left.file()?;
        let text = zip_text(&file, u64::MAX, left)?.unwrap_or_default();
        let name = file.path.to_str().context(OPENS_NOT)?.to_string();
        ensure!(!name.contains('\n'), OPENS_NOT);
        // Of two with one name the hash would be of one, and the other could be the one that is kept.
        let is_twice = lines.insert(name, crate::text::sha256(&text)).is_some();
        ensure!(!is_twice, OPENS_NOT);
    }
    let all: String = lines.iter().map(|(name, sum)| format!("{sum}  {name}\n")).collect();
    Ok(Sha256::digest(all.as_bytes()).to_vec())
}

const OPENS_NOT: &str = "its archive does not open";
const NOT_KEPT: &str = "it could not be kept on this computer";

/// What is in one file of a zip, or none where it is longer than `most`.
fn zip_text(file: &Zipped, most: u64, left: &mut Budget) -> Result<Option<Vec<u8>>> {
    if file.size > most {
        return Ok(None);
    }
    left.take(file.size)?;
    let mut text = Vec::new();
    let read = match file.is_deflated {
        true => flate2::read::DeflateDecoder::new(file.bytes).take(file.size + 1).read_to_end(&mut text),
        false => file.bytes.take(file.size + 1).read_to_end(&mut text),
    };
    ensure!(read.is_ok() && text.len() as u64 == file.size, OPENS_NOT);
    Ok(Some(text))
}

/// Where a file of an archive goes in the library's folder. None: it is left out. A path that leads out of its folder is
/// an error, as no honest archive has one.
fn place(want: &Want, path: &Path) -> Result<Option<PathBuf>> {
    let Some(text) = path.to_str() else { return Ok(None) };
    let is_out = text.starts_with('/')
        || text.contains('\\')
        || path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)));
    ensure!(!is_out, "its archive has a path that leads out of its folder");
    let text = text.trim_start_matches("./");
    let inner = match want.outer.as_deref() {
        None => text,
        Some("*") => match text.split_once('/') {
            Some((_, inner)) => inner,
            None => return Ok(None),
        },
        Some(outer) => match text.strip_prefix(outer).and_then(|rest| rest.strip_prefix('/')) {
            Some(inner) => inner,
            None => return Ok(None),
        },
    };
    let parts: Vec<&str> = inner.split('/').filter(|part| !part.is_empty() && *part != ".").collect();
    let is_plain = |part: &&str| {
        !part.starts_with('.') && part.len() <= 200 && !part.chars().any(|c| c.is_control() || c == ':')
    };
    let is_code = want.extensions.iter().any(|e| inner.ends_with(&format!(".{e}")));
    let is_kept = is_code && !parts.is_empty() && parts.len() <= 40 && parts.iter().all(is_plain);
    Ok(is_kept.then(|| parts.iter().collect()))
}

/// Writes the code of an archive into `into`, and says how much it is.
fn unpack(want: &Want, bytes: &[u8], into: &Path, left: &mut Budget) -> Result<u64> {
    std::fs::create_dir(into).context(NOT_KEPT)?;
    let mut size = 0;
    let mut put = |path: &Path, text: &[u8]| -> Result<()> {
        let to = into.join(path);
        // Two of one name, or a file where another has a folder: the first one stays.
        if std::fs::create_dir_all(to.parent().unwrap_or(into)).is_err() {
            return Ok(());
        }
        let mut file = match std::fs::File::create_new(&to) {
            Ok(file) => file,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::IsADirectory
                ) =>
            {
                return Ok(());
            }
            Err(e) => return Err(e).context(NOT_KEPT),
        };
        std::io::Write::write_all(&mut file, text).context(NOT_KEPT)?;
        size += text.len() as u64;
        Ok(())
    };
    let inner;
    let (packed, bytes) = match &want.within {
        None => (want.packed, bytes),
        Some(within) => {
            let mut found = None;
            each_in_tar(want.packed, bytes, left, &mut |path, size, from| {
                if path == Path::new(within) && found.is_none() {
                    ensure!(size <= MOST_PACKED, "its archive opens into far more than a library is");
                    let mut text = Vec::new();
                    from.read_to_end(&mut text).context(OPENS_NOT)?;
                    found = Some(text);
                }
                Ok(())
            })?;
            inner = found.context(OPENS_NOT)?;
            (Packed::TarGz, inner.as_slice())
        }
    };
    if packed == Packed::Zip {
        for file in zipped(bytes).context(OPENS_NOT)? {
            left.file()?;
            if let Some(path) = place(want, &file.path)?
                && !file.is_link
                && let Some(text) = zip_text(&file, MOST_OF_A_FILE, left)?
            {
                put(&path, &text)?;
            }
        }
        return Ok(size);
    }
    each_in_tar(packed, bytes, left, &mut |path, size, from| {
        if let Some(path) = place(want, path)?
            && size <= MOST_OF_A_FILE
        {
            let mut text = Vec::new();
            from.read_to_end(&mut text).context(OPENS_NOT)?;
            put(&path, &text)?;
        }
        Ok(())
    })?;
    Ok(size)
}

/// Every plain file of a tar, with its length. Links, devices and folders are passed over.
fn each_in_tar(
    packed: Packed,
    bytes: &[u8],
    left: &mut Budget,
    of: &mut dyn FnMut(&Path, u64, &mut dyn Read) -> Result<()>,
) -> Result<()> {
    let left = std::cell::RefCell::new(left);
    let plain: Box<dyn Read> = match packed {
        Packed::Tar => Box::new(bytes),
        _ => Box::new(flate2::read::MultiGzDecoder::new(bytes)),
    };
    let mut tar = tar::Archive::new(Within { from: plain, left: &left });
    // What the budget says is the reason, and not only that it does not open.
    let why = |e: std::io::Error| match e.to_string() {
        said if said.starts_with("its archive") => anyhow::anyhow!(said),
        _ => anyhow::Error::new(e).context(OPENS_NOT),
    };
    for entry in tar.entries().map_err(why)? {
        let mut entry = entry.map_err(why)?;
        left.borrow_mut().file()?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = match entry.path() {
            Ok(path) => path.into_owned(),
            Err(_) => continue,
        };
        let size = entry.size();
        of(&path, size, &mut entry)?;
    }
    Ok(())
}

/// Whether a library's code is fetched on a click: the person has not turned it off, and this is no test without a
/// registry of its own.
pub fn may_fetch() -> bool {
    let is_on = Config::load().is_ok_and(|cfg| cfg.ui.fetch_libraries());
    is_on && (!crate::brand::rehearsed() || made_up_host().is_some())
}

fn made_up_host() -> Option<String> {
    made_up(std::env::var(HOST_ENV).ok(), crate::brand::rehearsed())
}

/// The host of a made-up run, where `said` names one: in any other run whoever sets a variable would choose who is asked.
fn made_up(said: Option<String>, is_rehearsed: bool) -> Option<String> {
    let host = said.filter(|_| is_rehearsed)?;
    let port = host.strip_prefix("http://127.0.0.1:")?;
    port.parse::<u16>().is_ok().then_some(host)
}

/// Fetches `want` into the shelf of this computer. `Err`: why it did not come, in words that end no sentence.
pub fn fetch(want: &Want, ctx: &Ctx) -> Result<(), String> {
    let started = Instant::now();
    let done = Shelf::of(ctx).fetch(want, &https);
    tracing::debug!(target: "murdock::intel", "library {} {}: {:?} in {} ms", want.package, want.version, done.as_ref().err(), started.elapsed().as_millis());
    done.map_err(|e| match e.downcast_ref::<Trouble>() {
        Some(trouble) if trouble.what == What::OtherBytes => {
            format!("what {} sent is not what {} says it is", want.host(), want.lock)
        }
        Some(trouble) => trouble.to_string(),
        None => e.to_string(),
    })
}

/// One GET over https. A redirect is followed by hand, and only to one of `hosts`, over https too. Nothing of the
/// person's goes with it: no sign-in, no cookie.
fn https(address: &str, hosts: &[String], most: u64) -> Result<Vec<u8>> {
    let made_up = made_up_host();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .https_only(made_up.is_none())
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(WITHIN))
        .build()
        .into();
    let until = Instant::now() + WITHIN;
    let mut at = address.to_string();
    for _ in 0..4 {
        let host = at.strip_prefix("https://").and_then(|rest| rest.split('/').next()).unwrap_or_default();
        ensure!(
            hosts.iter().any(|known| known == host),
            "it was sent on to a place that is not its registry"
        );
        ensure!(Instant::now() < until, What::NoAnswer.of(&at));
        let asked = match &made_up {
            Some(made_up) => format!("{made_up}/{}", at.trim_start_matches("https://")),
            None => at.clone(),
        };
        let started = Instant::now();
        crate::trace::count_http();
        let mut answer = agent
            .get(&asked)
            .header("User-Agent", crate::brand::CLI)
            .header("Accept-Encoding", "identity")
            .call()
            .with_context(|| format!("GET {asked}"))
            .context(What::NoAnswer.of(&at))?;
        let status = answer.status().as_u16();
        let ms = started.elapsed().as_millis();
        crate::trace::http_took(ms);
        tracing::debug!(target: "murdock::http", ms, status, "GET {asked} (for a library)");
        match status {
            200 => {
                let read = answer.body_mut().with_config().limit(most).read_to_vec();
                return read.map_err(|e| match e {
                    ureq::Error::BodyExceedsLimit(_) => {
                        anyhow::anyhow!("its archive is larger than {} MB", most >> 20)
                    }
                    e => anyhow::Error::new(e).context(What::NoAnswer.of(&at)),
                });
            }
            301 | 302 | 303 | 307 | 308 => {
                let to = answer.headers().get("location").and_then(|v| v.to_str().ok()).unwrap_or_default();
                at = match to.strip_prefix('/').filter(|rest| !rest.starts_with('/')) {
                    Some(rest) => format!("https://{host}/{rest}"),
                    None => to.to_string(),
                };
            }
            404 | 410 => bail!("archive not found"),
            status => bail!(What::Refused(status).of(&at)),
        }
    }
    bail!("it was sent on too often")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(packed: Packed) -> Want {
        Want {
            package: "left".into(),
            version: "1.0.0".into(),
            lock: "x.lock".into(),
            address: "https://registry.example/left".into(),
            hosts: vec!["registry.example".into()],
            hash: None,
            packed,
            within: None,
            outer: None,
            extensions: vec!["rs".into()],
            folder: "rust/left".into(),
        }
    }

    fn tar_of(files: &[(&str, usize)]) -> Vec<u8> {
        let mut tar =
            tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
        for (name, size) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(*size as u64);
            header.set_cksum();
            tar.append_data(&mut header, name, std::io::repeat(0).take(*size as u64)).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn an_archive_that_opens_into_too_much_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let within = |bytes: u64, files: usize, until: u64| Budget {
            bytes,
            files,
            until: Instant::now() + Duration::from_secs(until),
        };
        // What is left out counts too, as it is opened all the same.
        let bytes = tar_of(&[("a.rs", 100), ("b.bin", 3 << 20), ("c.rs", 100)]);
        assert!(bytes.len() < 100_000, "it is far smaller than what it holds");
        let mut at = 0;
        let mut opened = |mut left: Budget| {
            at += 1;
            unpack(&want(Packed::TarGz), &bytes, &dir.path().join(at.to_string()), &mut left)
                .map_err(|e| e.to_string())
        };
        assert_eq!(opened(within(4 << 20, 3, 60)), Ok(200));
        assert_eq!(
            opened(within(2 << 20, 3, 60)),
            Err("its archive opens into far more than a library is".into())
        );
        assert_eq!(opened(within(4 << 20, 2, 60)), Err("its archive holds far too many files".into()));
        assert_eq!(opened(within(4 << 20, 3, 0)), Err("its archive takes too long to open".into()));
    }

    #[test]
    fn a_file_that_nobody_reads_as_code_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = tar_of(&[("long.rs", MOST_OF_A_FILE as usize + 1), ("a.rs", 9)]);
        let into = dir.path().join("code");
        assert_eq!(unpack(&want(Packed::TarGz), &bytes, &into, &mut Budget::new()).unwrap(), 9);
        assert!(!into.join("long.rs").exists() && into.join("a.rs").exists());
    }

    #[test]
    fn only_a_made_up_run_asks_another_host() {
        let said = |host: &str| Some(host.to_string());
        assert_eq!(made_up(said("http://127.0.0.1:80"), true), said("http://127.0.0.1:80"));
        assert_eq!(made_up(said("http://127.0.0.1:80"), false), None);
        for other in ["http://127.0.0.1:80/x", "http://127.0.0.1.example:80", "https://evil.example", ""] {
            assert_eq!(made_up(said(other), true), None, "{other}");
        }
    }

    /// The end of a folder's name is one that nobody can make for another library.
    #[test]
    fn a_folder_ends_in_the_sha256_of_what_it_is_of() {
        let spec = super::super::spec::load(None).0.into_iter().find(|s| s.file.name == "rust").unwrap();
        let locked = |package: &str, version: &str, sum: u8| Locked {
            package: package.into(),
            version: version.into(),
            from: lock::From::Unsaid,
            files: vec![Archive { name: "x".into(), hash: Some(Hash::Sha256(vec![sum; 32])) }],
            holds: Vec::new(),
        };
        let all = [("left", "1.0.0", 1), ("left", "1.0.0", 2), ("Left", "1.0.0", 1), ("left", "1.0.1", 1)];
        let ends = all.map(|(package, version, sum)| {
            let folder = folder_of(&spec, &locked(package, version, sum)).unwrap();
            let end = folder.rsplit('-').next().unwrap().to_string();
            assert!(end.len() == 64 && end.bytes().all(|b| b.is_ascii_hexdigit()), "{folder}");
            end
        });
        assert_eq!(ends.iter().collect::<std::collections::BTreeSet<_>>().len(), all.len());
    }

    #[test]
    fn what_comes_first_is_what_every_computer_has() {
        let named = |name: &str| Archive { name: name.into(), hash: None };
        let all = [named("x-1.tar.gz"), named("x-1-cp312-win_amd64.whl"), named("x-1-py3-none-any.whl")];
        assert_eq!(best(&all).unwrap().name, "x-1-py3-none-any.whl");
        assert_eq!(best(&all[..2]).unwrap().name, "x-1-cp312-win_amd64.whl");
        assert_eq!(best(&all[..1]).unwrap().name, "x-1.tar.gz");
    }
}
