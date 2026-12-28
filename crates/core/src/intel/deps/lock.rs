//! What a project's lock file says of one library: which version, from where, and what its archive hashes to.
//!
//! One small reader for each kind of file. None of them guesses: a name that stands there in two versions, with nothing
//! that says which one is meant, is `Found::Several`. A text that is no lock file at all has nobody in it.

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use serde::Deserialize;
use serde_json::Value;

/// How a lock file is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Npm,
    Pnpm,
    Yarn,
    Cargo,
    Go,
    /// `uv.lock` and `poetry.lock`.
    Python,
    Bundler,
    Composer,
    Hex,
}

/// The library a name in the code leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked {
    /// As its registry calls it.
    pub package: String,
    pub version: String,
    pub from: From,
    /// What may be fetched of it. More than one only where a registry has several archives of a version.
    pub files: Vec<Archive>,
    /// The folders of it that hold what starts so: `Illuminate\` in `src/Illuminate`.
    pub holds: Vec<(String, String)>,
}

/// Where a lock file says that a library is from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum From {
    /// The registry at this address.
    Registry(String),
    /// A registry, and the file does not say which.
    Unsaid,
    /// None: what it is instead, as `it is …` goes on.
    Private(&'static str),
}

impl Locked {
    /// One whose version has one archive.
    fn one(package: impl Into<String>, version: &str, from: From, hash: Option<Hash>) -> Locked {
        let files = vec![Archive { name: String::new(), hash }];
        Locked { package: package.into(), version: version.to_string(), from, files, holds: Vec::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Archive {
    /// What it is called, where the version alone does not say so: `flask-3.1.3-py3-none-any.whl`, or the commit
    /// `laravel/framework/bc2c3c7…`.
    pub name: String,
    pub hash: Option<Hash>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hash {
    Sha1(Vec<u8>),
    Sha256(Vec<u8>),
    Sha512(Vec<u8>),
    /// Go's own, over the names and the hashes of what is in it.
    GoFiles(Vec<u8>),
    /// One stands there that is of no kind known here, or is not whole.
    Unread,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    One(Box<Locked>),
    /// It is there in these versions, and nothing says which one the code means.
    Several(String, Vec<String>),
    Nobody,
}

/// A name in the code, and what else says which library it is.
pub struct Asked<'a> {
    /// As the code writes it: `@scope/name`, `serde_json`, `github.com/spf13/cobra/doc`, `Illuminate\Support\Str`.
    pub name: &'a str,
    /// The folder of the file it is in, from the lock file's. Empty for that one.
    pub folder: &'a str,
    /// The library whose code asks, where that is not the project's own.
    pub by: Option<&'a str>,
    /// A file of the project, by its path from the lock file's folder.
    pub read: &'a dyn Fn(&str) -> Option<String>,
}

const GIT: &str = "from a git repository";
const PATH: &str = "a folder of this computer";
const OWN: &str = "part of this project";
const ELSEWHERE: &str = "from an address of its own";
const CHANGED: &str = "changed by this project";

/// Whether a lock file of this kind has a hash of every library that comes from a registry, so that one without is not as
/// its tool wrote it. The newer Yarn's are of its own archives, and others need not have any.
pub fn has_every_hash(kind: Kind, text: &str) -> bool {
    match kind {
        Kind::Npm | Kind::Pnpm | Kind::Cargo | Kind::Go | Kind::Python => true,
        // Hex began to write that of the whole archive in 2020, for all of a file at once.
        Kind::Hex => text.lines().any(|line| hex_end(line).len() > 1),
        Kind::Yarn | Kind::Bundler | Kind::Composer => false,
    }
}

pub fn find(kind: Kind, text: &str, asked: &Asked) -> Found {
    match kind {
        Kind::Npm => npm(text, asked),
        Kind::Pnpm => pnpm(text, asked),
        Kind::Yarn => yarn(text, asked),
        Kind::Cargo => cargo(text, asked),
        Kind::Go => go(text, asked),
        Kind::Python => python(text, asked),
        Kind::Bundler => bundler(text, asked),
        Kind::Composer => composer(text, asked),
        Kind::Hex => hex(text, asked),
    }
}

/// The folders from `folder` up to the lock file's own, which is the empty one.
fn up(folder: &str) -> impl Iterator<Item = &str> {
    fn above<'a>(at: &&'a str) -> Option<&'a str> {
        (!at.is_empty()).then(|| at.rsplit_once('/').map_or("", |(up, _)| up))
    }
    std::iter::successors(Some(folder.trim_matches('/')), above)
}

fn join(folder: &str, file: &str) -> String {
    if folder.is_empty() { file.to_string() } else { format!("{folder}/{file}") }
}

/// The one of `all`, or their versions.
fn only(name: &str, all: Vec<Locked>) -> Found {
    let mut different: Vec<Locked> = Vec::new();
    for locked in all {
        if !different.contains(&locked) {
            different.push(locked);
        }
    }
    match different.len() {
        0 => Found::Nobody,
        1 => Found::One(Box::new(different.remove(0))),
        _ => {
            let versions: BTreeSet<String> = different.into_iter().map(|l| l.version).collect();
            Found::Several(name.to_string(), versions.into_iter().collect())
        }
    }
}

fn hash_of(kind: &str, bytes: Option<Vec<u8>>) -> Hash {
    match (kind, bytes) {
        ("sha1", Some(sum)) if sum.len() == 20 => Hash::Sha1(sum),
        ("sha256", Some(sum)) if sum.len() == 32 => Hash::Sha256(sum),
        ("sha512", Some(sum)) if sum.len() == 64 => Hash::Sha512(sum),
        _ => Hash::Unread,
    }
}

/// None where nothing stands there at all.
fn hex_hash(kind: &str, text: &str) -> Option<Hash> {
    (!text.trim().is_empty()).then(|| hash_of(kind, crate::text::unhex(text)))
}

fn unbase64(text: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(text).ok()
}

/// The strongest of an `integrity`: `sha512-… sha1-…`. One that does not read spoils the others.
fn integrity(text: &str) -> Option<Hash> {
    let one = |part: &str| match part.split_once('-') {
        Some((kind, sum)) => hash_of(kind, unbase64(sum.split('?').next().unwrap_or_default())),
        None => Hash::Unread,
    };
    let strength = |hash: &Hash| match hash {
        Hash::Unread => 3,
        Hash::Sha512(_) => 2,
        Hash::Sha256(_) | Hash::GoFiles(_) => 1,
        Hash::Sha1(_) => 0,
    };
    text.split_whitespace().map(one).max_by_key(strength)
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str()
}

/// JSON with a comma after the last of a list, as pnpm and Bun write it.
pub fn loose_json(text: &str) -> Option<Value> {
    let mut out = String::with_capacity(text.len());
    let (mut quoted, mut escaped) = (false, false);
    let mut comma: Option<usize> = None;
    for c in text.chars() {
        if quoted {
            quoted = escaped || c != '"';
            escaped = !escaped && c == '\\';
        } else if matches!(c, '}' | ']')
            && let Some(at) = comma.take()
        {
            out.replace_range(at..=at, " ");
        } else if !c.is_whitespace() {
            comma = (c == ',').then_some(out.len());
            quoted = c == '"';
        }
        out.push(c);
    }
    serde_json::from_str(&out).ok()
}

/// The part of YAML that lock files are written in, as JSON: keys by indentation, `key: value` with every value a text,
/// and `{a: b, c: d}` on one line. Lists are left out. `yarn.lock` of the first version has no colon before a value.
pub fn indented(text: &str) -> Value {
    fn unquoted(text: &str) -> &str {
        let text = text.trim();
        ['"', '\''].into_iter().find_map(|q| text.strip_prefix(q)?.strip_suffix(q)).unwrap_or(text)
    }
    /// Where the key ends: at the colon after its quotes.
    fn split(line: &str) -> Option<(&str, &str)> {
        let after = |q: char| line.strip_prefix(q).and_then(|rest| rest.find(q)).map(|at| at + 2);
        let from = after('"').or_else(|| after('\'')).unwrap_or(0);
        let colon = line[from..].match_indices(':').map(|(at, _)| from + at);
        let ends = |at: &usize| line[at + 1..].is_empty() || line[at + 1..].starts_with(' ');
        if let Some(at) = colon.into_iter().find(ends) {
            return Some((&line[..at], &line[at + 1..]));
        }
        let space = from + line[from..].find(' ')?;
        Some((&line[..space], &line[space + 1..]))
    }
    fn put(into: &mut Value, path: &[String], value: Value) {
        let mut at = into;
        for key in path {
            if !at.is_object() {
                *at = Value::Object(Default::default());
            }
            at = &mut at[key.as_str()];
        }
        if !(at.is_object() && value.as_object().is_some_and(|new| new.is_empty())) {
            *at = value;
        }
    }
    let mut all = Value::Object(Default::default());
    let mut path: Vec<(usize, String)> = Vec::new();
    for line in text.lines() {
        let said = line.trim();
        if said.is_empty() || said.starts_with('#') || said.starts_with('-') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let Some((key, value)) = split(said) else { continue };
        path.retain(|(at, _)| *at < indent);
        path.push((indent, unquoted(key).to_string()));
        let keys: Vec<String> = path.iter().map(|(_, key)| key.clone()).collect();
        let value = value.trim();
        let value = match value.strip_prefix('{').and_then(|v| v.strip_suffix('}')) {
            Some(inner) => {
                let pairs = inner.split(", ").filter_map(split);
                let pairs = pairs.map(|(k, v)| (unquoted(k).to_string(), Value::from(unquoted(v))));
                Value::Object(pairs.collect())
            }
            None if value.is_empty() => Value::Object(Default::default()),
            None => Value::from(unquoted(value)),
        };
        put(&mut all, &keys, value);
    }
    all
}

/// The name in an npm address: `@scope/name` of `https://registry.npmjs.org/@scope/name/-/name-1.2.3.tgz`, and the
/// registry before it.
fn npm_address(address: &str) -> Option<(String, String)> {
    let (before, _) = address.split_once("/-/")?;
    let before = before.replace("%2f", "/").replace("%2F", "/");
    let (registry, name) = before.rsplit_once('/')?;
    match registry.rsplit_once('/') {
        Some((registry, scope)) if scope.starts_with('@') => {
            Some((registry.to_string(), format!("{scope}/{name}")))
        }
        _ => Some((registry.to_string(), name.to_string())),
    }
}

/// Where what npm or Yarn noted as `resolved` is from, and the name it has there.
fn resolved(address: &str) -> (From, Option<String>) {
    if address.starts_with("git") || address.contains(".git#") {
        return (From::Private(GIT), None);
    }
    if address.starts_with("file:") {
        return (From::Private(PATH), None);
    }
    match npm_address(address) {
        Some((registry, name)) => (From::Registry(registry), Some(name)),
        None => (From::Private(ELSEWHERE), None),
    }
}

/// `package-lock.json`: what lies in which `node_modules`, or, in the first version, what is in what.
fn npm(text: &str, asked: &Asked) -> Found {
    let Ok(all) = serde_json::from_str::<Value>(text) else { return Found::Nobody };
    let read = |entry: &Value| -> Found {
        if entry.get("link").and_then(Value::as_bool) == Some(true) {
            return private(asked.name, OWN);
        }
        // The first version has the address of what no registry has in the version's place.
        let version = self::text(entry, "version").unwrap_or_default();
        let address = self::text(entry, "resolved").or(version.contains(':').then_some(version));
        let (from, real) = match address {
            Some(address) => resolved(address),
            None => (From::Unsaid, None),
        };
        let package = self::text(entry, "name").map(str::to_string).or(real);
        let package = package.unwrap_or_else(|| asked.name.to_string());
        let hash = self::text(entry, "integrity").and_then(integrity);
        Found::One(Box::new(Locked::one(package, version, from, hash)))
    };
    if let Some(packages) = all.get("packages").filter(|p| p.is_object()) {
        let place = |from: &str, name: &str| {
            let mut at = up(from).map(|f| join(f, &format!("node_modules/{name}")));
            at.find(|key| packages.get(key).is_some())
        };
        // One in the `node_modules` of the library that asks comes before the project's.
        let from = asked.by.and_then(|by| place(asked.folder, by)).unwrap_or(asked.folder.to_string());
        return place(&from, asked.name).map_or(Found::Nobody, |key| read(&packages[&key]));
    }
    let all = all.get("dependencies");
    let its_own = all.zip(asked.by).and_then(|(all, by)| all.get(by)?.get("dependencies")?.get(asked.name));
    its_own.or_else(|| all?.get(asked.name)).map_or(Found::Nobody, read)
}

fn private(name: &str, what: &'static str) -> Found {
    Found::One(Box::new(Locked {
        package: name.to_string(),
        version: String::new(),
        from: From::Private(what),
        files: Vec::new(),
        holds: Vec::new(),
    }))
}

/// `pnpm-lock.yaml`, in YAML or, since its version 13, in JSON after the YAML of pnpm itself.
fn pnpm(text: &str, asked: &Asked) -> Found {
    let parts = text.split("\n---\n").map(|part| part.trim().trim_start_matches("---").trim());
    let parts: Vec<Value> = parts
        .map(|part| if part.starts_with('{') { loose_json(part).unwrap_or_default() } else { indented(part) })
        .collect();
    // The one of the project comes last.
    parts.iter().rev().map(|all| pnpm_part(all, asked)).find(|f| *f != Found::Nobody).unwrap_or(Found::Nobody)
}

fn pnpm_part(all: &Value, asked: &Asked) -> Found {
    let Some(packages) = all.get("packages").and_then(Value::as_object) else { return Found::Nobody };
    let kinds = ["dependencies", "devDependencies", "optionalDependencies"];
    let projects = all.get("projects").or_else(|| all.get("importers"));
    let project = |folder: &str| match projects {
        Some(projects) => projects.get(if folder.is_empty() { "." } else { folder }),
        // One project alone has its own at the top.
        None => folder.is_empty().then_some(all),
    };
    let folders = up(asked.folder).filter(|_| asked.by.is_none());
    let chosen = folders.filter_map(project).find_map(|project| {
        let one = kinds.iter().find_map(|kind| project.get(kind)?.get(asked.name))?;
        self::text(one, "version").or(one.as_str())
    });
    let entry = |key: &str, package: &str, version: &str| {
        // `/name@1.2.3` in the versions up to 6, `/name/1.2.3` before that.
        let keys = [key.to_string(), format!("/{key}"), format!("/{package}/{version}")];
        let entry = keys.iter().find_map(|key| packages.get(key))?;
        let resolution = entry.get("resolution").unwrap_or(entry);
        let from = match self::text(resolution, "tarball").map(resolved) {
            Some((from, _)) => from,
            None if resolution.get("integrity").is_some() => From::Unsaid,
            None if version.starts_with("file:") || version.starts_with("link:") => From::Private(OWN),
            None => From::Private(ELSEWHERE),
        };
        let hash = self::text(resolution, "integrity").and_then(integrity);
        Some(Locked::one(package, version, from, hash))
    };
    if let Some(chosen) = chosen {
        if chosen.starts_with("link:") || chosen.starts_with("file:") || chosen.starts_with("workspace:") {
            return private(asked.name, OWN);
        }
        // `1.2.3(peer@4)`, `/real@1.2.3`, `real@1.2.3` and `1.2.3_peer@4`.
        let plain = chosen.split(['(', '_']).next().unwrap_or(chosen).trim_start_matches('/');
        let (package, version) = match plain.char_indices().rfind(|(at, c)| *at > 0 && *c == '@') {
            Some((at, _)) => (&plain[..at], &plain[at + 1..]),
            None => (asked.name, plain),
        };
        let found = entry(&format!("{package}@{version}"), package, version);
        return found.map_or_else(|| private(asked.name, ELSEWHERE), |l| Found::One(Box::new(l)));
    }
    // Nobody of the project asks for it by itself: another library does.
    let starts = format!("{}@", asked.name);
    let versions = packages.keys().filter_map(|key| {
        let version = key.trim_start_matches('/').strip_prefix(&starts)?;
        Some(version.split('(').next().unwrap_or(version).to_string())
    });
    let versions: BTreeSet<String> = versions.collect();
    let key = |version: &String| entry(&format!("{starts}{version}"), asked.name, version);
    only(asked.name, versions.iter().filter_map(key).collect())
}

/// `yarn.lock`, of the first version and of those since.
fn yarn(text: &str, asked: &Asked) -> Found {
    let all = indented(text);
    let Some(entries) = all.as_object() else { return Found::Nobody };
    // The nearest package that says it needs it, and which versions it takes.
    let wanted = up(asked.folder).filter(|_| asked.by.is_none()).find_map(|folder| {
        let manifest: Value = serde_json::from_str(&(asked.read)(&join(folder, "package.json"))?).ok()?;
        let kinds = ["dependencies", "devDependencies", "optionalDependencies", "peerDependencies"];
        kinds.iter().find_map(|kind| Some(manifest.get(kind)?.get(asked.name)?.as_str()?.to_string()))
    });
    let mut wanted_one = None;
    let mut all_of_it = Vec::new();
    for (keys, entry) in entries {
        for key in keys.split(',').map(|key| key.trim().trim_matches('"')) {
            let Some(at) = key.char_indices().find(|(at, c)| *at > 0 && *c == '@').map(|(at, _)| at) else {
                continue;
            };
            let (name, range) = (&key[..at], &key[at + 1..]);
            if name != asked.name {
                continue;
            }
            let Some(locked) = yarn_entry(asked.name, range, entry) else { continue };
            let is_it = |w: &String| w == range || range.strip_prefix("npm:") == Some(w);
            if wanted.as_ref().is_some_and(is_it) {
                wanted_one = Some(locked.clone());
            }
            all_of_it.push(locked);
        }
    }
    match wanted_one {
        Some(one) => Found::One(Box::new(one)),
        None => only(asked.name, all_of_it),
    }
}

fn yarn_entry(name: &str, range: &str, entry: &Value) -> Option<Locked> {
    let version = self::text(entry, "version")?;
    let plain = |package: String, from: From, hash: Option<Hash>| Locked::one(package, version, from, hash);
    if let Some(is) = self::text(entry, "resolution") {
        // `real@npm:1.2.3`. Its checksum is of Yarn's own archive, not of the registry's.
        let at = is.char_indices().find(|(at, c)| *at > 0 && *c == '@').map(|(at, _)| at)?;
        let (package, how) = (&is[..at], &is[at + 1..]);
        let from = match how.split(':').next().unwrap_or_default() {
            "npm" => From::Unsaid,
            "workspace" => From::Private(OWN),
            "patch" => From::Private(CHANGED),
            "portal" | "link" | "file" => From::Private(PATH),
            _ => From::Private(ELSEWHERE),
        };
        return Some(plain(package.to_string(), from, None));
    }
    let Some(address) = self::text(entry, "resolved") else {
        let local = range.starts_with("file:") || range.starts_with("link:");
        let from = if local { From::Private(PATH) } else { From::Unsaid };
        return Some(plain(name.to_string(), from, None));
    };
    let (bare, sha1) = address.split_once('#').unwrap_or((address, ""));
    let (from, real) = resolved(if bare.contains("/-/") { bare } else { address });
    let hash = self::text(entry, "integrity").and_then(integrity).or_else(|| hex_hash("sha1", sha1));
    Some(plain(real.unwrap_or_else(|| name.to_string()), from, hash))
}

/// `-` and `_` the same, and no capitals: a crate is `tree-sitter` where its registry has it and `tree_sitter` in the code.
fn is_same(a: &str, b: &str) -> bool {
    super::locate::fold(a) == super::locate::fold(b)
}

/// `Cargo.lock`.
fn cargo(text: &str, asked: &Asked) -> Found {
    #[derive(Deserialize)]
    struct File {
        #[serde(default)]
        package: Vec<Package>,
        /// Where the first version of the file has the hashes: `checksum rand 0.8.5 (registry+…)`.
        #[serde(default)]
        metadata: toml::Table,
    }
    #[derive(Deserialize)]
    struct Package {
        name: String,
        version: String,
        source: Option<String>,
        checksum: Option<String>,
        #[serde(default)]
        dependencies: Vec<String>,
    }
    let Ok(file) = toml::from_str::<File>(text) else { return Found::Nobody };
    // The package the file is of, and the crate's real name where that package gave it another.
    let manifest = up(asked.folder).find_map(|folder| {
        let all: toml::Table = toml::from_str(&(asked.read)(&join(folder, "Cargo.toml"))?).ok()?;
        all.get("package").and_then(|p| p.get("name")).is_some().then_some(all)
    });
    let mut name = asked.name.to_string();
    if let Some(manifest) = manifest.as_ref().filter(|_| asked.by.is_none()) {
        let kinds = ["dependencies", "dev-dependencies", "build-dependencies"];
        let targets = manifest.get("target").and_then(toml::Value::as_table);
        let tables = targets.into_iter().flat_map(|t| t.values()).filter_map(toml::Value::as_table);
        let tables = std::iter::once(manifest).chain(tables);
        let mut needed = tables.flat_map(|t| kinds.iter().filter_map(|k| t.get(*k)?.as_table()));
        let real = needed.find_map(|all| {
            let (_, one) = all.iter().find(|(key, _)| is_same(key, &name))?;
            if one.get("workspace").and_then(toml::Value::as_bool) != Some(true) {
                return Some(one.get("package")?.as_str()?.to_string());
            }
            // The workspace says what it is.
            up(asked.folder).find_map(|folder| {
                let all: toml::Table = toml::from_str(&(asked.read)(&join(folder, "Cargo.toml"))?).ok()?;
                let all = all.get("workspace")?.get("dependencies")?.as_table()?;
                let (_, one) = all.iter().find(|(key, _)| is_same(key, &name))?;
                Some(one.get("package")?.as_str()?.to_string())
            })
        });
        name = real.unwrap_or(name);
    }
    let of_it: Vec<&Package> = file.package.iter().filter(|p| is_same(&p.name, &name)).collect();
    let own = manifest.as_ref().and_then(|m| m.get("package")?.get("name")?.as_str());
    let own: Vec<&Package> = match asked.by {
        Some(by) => file.package.iter().filter(|p| is_same(&p.name, by)).collect(),
        None => file.package.iter().filter(|p| own == Some(p.name.as_str()) && p.source.is_none()).collect(),
    };
    // `rand 0.8.5` where there are several, or `rand` alone.
    let needs = |one: &&Package| {
        let is_it = |d: &String| {
            let mut words = d.split(' ');
            words.next() == Some(one.name.as_str()) && words.next().is_none_or(|v| v == one.version)
        };
        own.iter().any(|own| own.dependencies.iter().any(is_it))
    };
    let mut chosen: Vec<&Package> = of_it.iter().copied().filter(needs).collect();
    // What a library calls so and does not need is another crate under that name.
    if chosen.is_empty() && !(asked.by.is_some() && !own.is_empty()) {
        chosen = of_it;
    }
    let apart = |p: &Package| {
        let source = p.source.as_deref().unwrap_or_default();
        file.metadata.get(&format!("checksum {} {} ({source})", p.name, p.version))?.as_str()
    };
    let locked = |p: &Package| {
        let from = match p.source.as_deref() {
            None => From::Private(OWN),
            Some(source) => match source.strip_prefix("registry+").or(source.strip_prefix("sparse+")) {
                Some(address) => From::Registry(address.to_string()),
                None => From::Private(GIT),
            },
        };
        let hash = p.checksum.as_deref().or_else(|| apart(p)).and_then(|sum| hex_hash("sha256", sum));
        Locked::one(p.name.as_str(), &p.version, from, hash)
    };
    only(&name, chosen.into_iter().map(locked).collect())
}

/// `go.mod`, whose versions are exact, with the hashes of the `go.sum` beside it.
fn go(text: &str, asked: &Asked) -> Found {
    let mut needed: BTreeMap<&str, &str> = BTreeMap::new();
    let mut replaced: Vec<(&str, Option<&str>, &str, Option<&str>)> = Vec::new();
    let mut block: Option<&str> = None;
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or(line).trim();
        let words: Vec<&str> = line.split_whitespace().map(|w| w.trim_matches(['"', '`'])).collect();
        let (verb, words) = match (block, words.as_slice()) {
            (_, []) => continue,
            (_, [")", ..]) => {
                block = None;
                continue;
            }
            (None, [verb, "(", ..]) => {
                block = Some(verb);
                continue;
            }
            (Some(verb), words) => (verb, words),
            (None, [verb, words @ ..]) => (*verb, words),
        };
        match (verb, words) {
            ("require", [name, version, ..]) => _ = needed.insert(name, version),
            ("replace", words) => {
                let Some(at) = words.iter().position(|w| *w == "=>") else { continue };
                if let (Some(old), Some(new)) = (words.first(), words.get(at + 1)) {
                    let was = (at > 1).then(|| words[1]);
                    replaced.push((old, was, new, words.get(at + 2).copied()));
                }
            }
            _ => {}
        }
    }
    let under = |module: &str| {
        asked.name.strip_prefix(module).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    let Some((module, version)) = needed.into_iter().filter(|(m, _)| under(m)).max_by_key(|(m, _)| m.len())
    else {
        return Found::Nobody;
    };
    let other = replaced.iter().find(|(old, was, ..)| *old == module && was.is_none_or(|was| was == version));
    match other {
        Some((_, _, _, None)) => private(module, PATH),
        // Another module stands under its name, so its own code is not what is built.
        Some((_, _, new, Some(_))) if *new != module => private(module, CHANGED),
        other => {
            let version = other.and_then(|(_, _, _, new)| *new).unwrap_or(version);
            let sums = (asked.read)("go.sum").unwrap_or_default();
            let hash = sums.lines().find_map(|line| {
                let mut words = line.split_whitespace();
                let is_it = words.next() == Some(module) && words.next() == Some(version);
                let sum = words.next().filter(|_| is_it)?.strip_prefix("h1:").and_then(unbase64);
                Some(sum.filter(|sum| sum.len() == 32).map_or(Hash::Unread, Hash::GoFiles))
            });
            Found::One(Box::new(Locked::one(module, version, From::Unsaid, hash)))
        }
    }
}

/// `uv.lock` and `poetry.lock`.
fn python(text: &str, asked: &Asked) -> Found {
    let Ok(all) = toml::from_str::<toml::Table>(text) else { return Found::Nobody };
    let is_uv = all.contains_key("requires-python") || all.contains_key("revision");
    let text = |value: &toml::Value, key: &str| value.get(key)?.as_str().map(str::to_string);
    // Before its version 2, poetry kept the files of all of them in one table.
    let apart = |name: &str| all.get("metadata")?.get("files")?.get(name)?.as_array();
    let one = |package: &toml::Value| -> Option<Locked> {
        let name = text(package, "name")?;
        // `-`, `_` and `.` are the same in the name of a package.
        if !is_same(&name.replace('.', "-"), &asked.name.replace('.', "-")) {
            return None;
        }
        let from = match package.get("source") {
            Some(source) => match text(source, "registry")
                .or_else(|| text(source, "url").filter(|_| text(source, "type").as_deref() == Some("legacy")))
            {
                Some(address) => From::Registry(address),
                None if source.get("git").is_some() || text(source, "type").as_deref() == Some("git") => {
                    From::Private(GIT)
                }
                None if source.get("editable").is_some() || source.get("virtual").is_some() => {
                    From::Private(OWN)
                }
                None if source.get("url").is_some() && source.get("type").is_none() => {
                    From::Private(ELSEWHERE)
                }
                None => From::Private(PATH),
            },
            // uv says it of every one.
            None if is_uv => From::Private(ELSEWHERE),
            // Poetry says it of every other one.
            None => From::Registry("https://pypi.org/simple".to_string()),
        };
        let listed = package.get("wheels").and_then(toml::Value::as_array).into_iter().flatten();
        let listed = listed.chain(package.get("sdist"));
        let files = package.get("files").and_then(toml::Value::as_array).or_else(|| apart(&name));
        let files = listed.chain(files.into_iter().flatten()).filter_map(|file| {
            let called = text(file, "file").or_else(|| text(file, "url"))?;
            let hash = text(file, "hash").and_then(|h| match h.split_once(':') {
                Some((kind, sum)) => hex_hash(kind, sum),
                None => Some(Hash::Unread),
            });
            Some(Archive { name: called.rsplit('/').next()?.to_string(), hash })
        });
        Some(Locked {
            version: text(package, "version")?,
            from,
            files: files.collect(),
            package: name,
            holds: Vec::new(),
        })
    };
    let packages = all.get("package").and_then(toml::Value::as_array).into_iter().flatten();
    only(asked.name, packages.filter_map(one).collect())
}

/// The letters and digits of a name alone: `ActiveRecord`, `active_record` and `activerecord` are the same.
pub(super) fn squeezed(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The longest of `names` that the words of `path` start with: `phoenix_live_view` for `Phoenix.LiveView.Socket`, and not
/// `phoenix`. A word that goes on after it is another one, so `Echo` is no `ech`, and `StripeWebhooks` is the project's own.
fn by_words<'a>(path: &str, names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let mut words: Vec<String> = Vec::new();
    let mut in_first = None;
    for part in path.split(['.', ':']).filter(|p| !p.is_empty()) {
        if !part.starts_with(char::is_uppercase) {
            return None;
        }
        let mut before = ' ';
        for c in part.chars() {
            if c.is_uppercase() && !before.is_uppercase() || words.is_empty() || before == ' ' {
                words.push(String::new());
            }
            if c.is_alphanumeric() {
                words.last_mut()?.extend(c.to_lowercase());
            }
            before = c;
        }
        in_first.get_or_insert(words.len());
    }
    let starts: BTreeSet<String> = words
        .iter()
        .scan(String::new(), |all, word| {
            all.push_str(word);
            Some(all.clone())
        })
        .skip(in_first.unwrap_or(1) - 1)
        .collect();
    names.filter(|name| starts.contains(&squeezed(name))).max_by_key(|name| squeezed(name).len())
}

/// `Gemfile.lock`.
fn bundler(text: &str, asked: &Asked) -> Found {
    let mut section = "";
    let mut remotes: Vec<&str> = Vec::new();
    let mut gems: Vec<(&str, &str, From)> = Vec::new();
    let mut sums: BTreeMap<(&str, &str), &str> = BTreeMap::new();
    let named = |line: &'_ str| -> Option<(usize, usize)> { Some((line.find(" (")?, line.find(')')?)) };
    for line in text.lines() {
        let indent = line.len() - line.trim_start().len();
        let said = line.trim();
        match (indent, section) {
            (0, _) => {
                section = said;
                remotes.clear();
            }
            (2, "CHECKSUMS") | (4, "GEM" | "GIT" | "PATH" | "PLUGIN SOURCE") => {
                let Some((open, close)) = named(said).filter(|(open, close)| open + 2 <= *close) else {
                    continue;
                };
                let (name, version) = (&said[..open], &said[open + 2..close]);
                if section == "CHECKSUMS" {
                    let all = said[close + 1..].split([' ', ',']);
                    if let Some(sum) = all.filter_map(|s| s.strip_prefix("sha256=")).next() {
                        sums.insert((name, version), sum);
                    }
                    continue;
                }
                let from = match (section, remotes.as_slice()) {
                    ("GEM", [one]) => From::Registry(one.to_string()),
                    ("GIT", _) => From::Private(GIT),
                    ("PATH", _) => From::Private(OWN),
                    // Which of several it is from is not said.
                    _ => From::Private("from one of several places"),
                };
                gems.push((name, version, from));
            }
            (2, _) => remotes.extend(said.strip_prefix("remote: ")),
            _ => {}
        }
    }
    let same = gems.iter().find(|(name, ..)| *name == asked.name).map(|(name, ..)| *name);
    let Some(name) = same.or_else(|| by_words(asked.name, gems.iter().map(|(name, ..)| *name))) else {
        return Found::Nobody;
    };
    let of_it: Vec<_> = gems.iter().filter(|(n, ..)| *n == name).collect();
    // `1.19.0` for every computer, or `1.19.0-x86_64-linux-gnu`: the code in Ruby is the same.
    let plain = of_it.iter().find(|(_, version, _)| !version.contains('-')).or(of_it.first());
    let Some((_, version, from)) = plain else { return Found::Nobody };
    let hash = sums.get(&(name, *version)).and_then(|sum| hex_hash("sha256", sum));
    Found::One(Box::new(Locked::one(name, version, from.clone(), hash)))
}

/// `composer.lock`, which says what each package's own `composer.json` says of where its classes are.
fn composer(text: &str, asked: &Asked) -> Found {
    let Ok(all) = serde_json::from_str::<Value>(text) else { return Found::Nobody };
    let packages = ["packages", "packages-dev"].iter().filter_map(|k| all.get(k)?.as_array()).flatten();
    let holds = |package: &Value| -> Vec<(String, String)> {
        let Some(all) = package.get("autoload").and_then(|a| a.get("psr-4")?.as_object()) else {
            return Vec::new();
        };
        let folders = |to: &Value| match to {
            Value::String(one) => vec![one.clone()],
            Value::Array(all) => all.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
            _ => Vec::new(),
        };
        let pairs = all.iter().flat_map(|(space, to)| {
            folders(to).into_iter().map(move |to| (space.clone(), to.trim_matches('/').to_string()))
        });
        pairs.collect()
    };
    let mut best: Option<(usize, &Value)> = None;
    for package in packages {
        if self::text(package, "name") == Some(asked.name) {
            best = Some((usize::MAX, package));
            break;
        }
        let spaces = holds(package).into_iter().map(|(space, _)| space);
        let fits =
            spaces.filter(|s| !s.is_empty() && asked.name.starts_with(s.as_str())).map(|s| s.len()).max();
        if let Some(long) = fits
            && best.is_none_or(|(was, _)| long > was)
        {
            best = Some((long, package));
        }
    }
    let Some((_, package)) = best else { return Found::Nobody };
    let (Some(name), Some(version)) = (self::text(package, "name"), self::text(package, "version")) else {
        return Found::Nobody;
    };
    let dist = package.get("dist");
    let commit = dist.and_then(|dist| self::text(dist, "url")).and_then(|address| {
        let rest = address.strip_prefix("https://api.github.com/repos/")?;
        let (repository, commit) = rest.split_once("/zipball/")?;
        let is_one = crate::git::is_full_id(commit);
        (is_one && repository.split('/').count() == 2).then(|| format!("{repository}/{commit}"))
    });
    let sum = dist.and_then(|dist| self::text(dist, "shasum")).and_then(|sum| hex_hash("sha1", sum));
    let is_path = dist.and_then(|dist| self::text(dist, "type")) == Some("path");
    let from = match (self::text(package, "notification-url"), &commit) {
        _ if is_path => From::Private(OWN),
        (Some(address), Some(_)) => From::Registry(address.to_string()),
        (Some(address), None) if !address.contains("packagist.org") => From::Registry(address.to_string()),
        _ => From::Private(ELSEWHERE),
    };
    Found::One(Box::new(Locked {
        package: name.to_string(),
        version: version.to_string(),
        from,
        files: commit.map(|name| Archive { name, hash: sum }).into_iter().collect(),
        holds: holds(package),
    }))
}

fn quoted(line: &str) -> Vec<String> {
    line.split('"').skip(1).step_by(2).map(str::to_string).collect()
}

/// What stands on a line of `mix.lock` after the lists of what a package needs: its repository, and the hash of all of it.
fn hex_end(line: &str) -> Vec<String> {
    line.rsplit_once(']').map(|(_, end)| quoted(end)).unwrap_or_default()
}

/// `mix.lock`: a package on each line.
fn hex(text: &str, asked: &Asked) -> Found {
    let mut all: BTreeMap<String, Locked> = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim().trim_end_matches(',');
        let Some((app, rest)) = line.strip_prefix('"').and_then(|l| l.split_once("\": {")) else { continue };
        let one = match rest.strip_prefix(":hex, :") {
            Some(rest) => {
                let Some((package, rest)) = rest.split_once(", ") else { continue };
                let words = quoted(rest);
                let Some(version) = words.first() else { continue };
                // After the lists of what it needs: `"hexpm", "HASH"`, and only the first where it is old.
                let end = hex_end(rest);
                let from = match end.first() {
                    Some(repository) => From::Registry(repository.clone()),
                    None => From::Unsaid,
                };
                let hash = end.get(1).and_then(|sum| hex_hash("sha256", sum));
                Locked::one(package.trim_matches('"'), version, from, hash)
            }
            None if rest.starts_with(":git") => Locked::one(app, "", From::Private(GIT), None),
            None => Locked::one(app, "", From::Private(ELSEWHERE), None),
        };
        all.insert(app.to_string(), one);
    }
    let app = all.get_key_value(asked.name).map(|(app, _)| app.clone());
    let app = app.or_else(|| by_words(asked.name, all.keys().map(String::as_str)).map(str::to_string));
    app.and_then(|app| all.remove(&app)).map_or(Found::Nobody, |one| Found::One(Box::new(one)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The version that `kind` has of `name`, asked by the project or by the library `by`.
    fn version(kind: Kind, text: &str, files: &[(&str, &str)], name: &str, by: Option<&str>) -> String {
        let read = |file: &str| files.iter().find(|(f, _)| *f == file).map(|(_, text)| text.to_string());
        match find(kind, text, &Asked { name, folder: "a", by, read: &read }) {
            Found::One(locked) => format!("{} {}", locked.package, locked.version),
            Found::Several(_, versions) => versions.join(" or "),
            Found::Nobody => "nobody".into(),
        }
    }

    /// A library may need another version than the project does, and is asked for as it needs it.
    #[test]
    fn what_a_library_needs_is_told_from_what_the_project_needs() {
        let npm = r#"{"packages": {
            "node_modules/b": {"version": "2.0.0"}, "node_modules/c": {"version": "1.0.0"},
            "node_modules/x": {"version": "1.0.0"}, "node_modules/x/node_modules/b": {"version": "1.0.0"}}}"#;
        let old = r#"{"dependencies": {"b": {"version": "2.0.0"}, "c": {"version": "1.0.0"},
            "x": {"version": "1.0.0", "dependencies": {"b": {"version": "1.0.0"}}}}}"#;
        let pnpm = "lockfileVersion: '9.0'\nimporters:\n  a:\n    dependencies:\n      b:\n        version: 2.0.0\n\
                    packages:\n  b@1.0.0:\n    resolution: {integrity: sha1-AAAA}\n  \
                    b@2.0.0:\n    resolution: {integrity: sha1-AAAA}\n  c@1.0.0:\n    resolution: {integrity: sha1-AAAA}\n";
        let yarn = "b@^1.0.0:\n  version \"1.0.0\"\nb@^2.0.0:\n  version \"2.0.0\"\nc@^1.0.0:\n  version \"1.0.0\"\n";
        let needs = [("a/package.json", r#"{"dependencies": {"b": "^2.0.0"}}"#)];
        for (kind, text, by_x) in [
            (Kind::Npm, npm, "b 1.0.0"),
            (Kind::Npm, old, "b 1.0.0"),
            (Kind::Pnpm, pnpm, "1.0.0 or 2.0.0"),
            (Kind::Yarn, yarn, "1.0.0 or 2.0.0"),
        ] {
            assert_eq!(version(kind, text, &needs, "b", None), "b 2.0.0", "{kind:?}");
            assert_eq!(version(kind, text, &needs, "b", Some("x")), by_x, "{kind:?}");
            assert_eq!(version(kind, text, &needs, "c", Some("x")), "c 1.0.0", "{kind:?}");
        }
    }

    /// A crate's own name is what its workspace gives it too, and a library's name for one is not the project's.
    #[test]
    fn a_renamed_crate_is_the_one_its_manifest_names() {
        let lock = r#"
[[package]]
name = "shop"
version = "0.1.0"
dependencies = ["fs-err", "x"]
[[package]]
name = "fs-err"
version = "3.0.0"
[[package]]
name = "fs"
version = "1.0.0"
[[package]]
name = "x"
version = "1.0.0"
dependencies = ["y 1.0.0"]
[[package]]
name = "y"
version = "1.0.0"
[[package]]
name = "y"
version = "2.0.0"
"#;
        let member = "[package]\nname = \"shop\"\n[dependencies]\nfs = { workspace = true }\n";
        let root = "[workspace.dependencies]\nfs = { package = \"fs-err\", version = \"3\" }\n";
        let files = [("a/Cargo.toml", member), ("Cargo.toml", root)];
        for (name, by, is) in
            [("fs", None, "fs-err 3.0.0"), ("y", Some("x"), "y 1.0.0"), ("fs", Some("x"), "nobody")]
        {
            assert_eq!(version(Kind::Cargo, lock, &files, name, by), is, "{name} {by:?}");
        }
    }

    #[test]
    fn a_constant_that_only_begins_with_a_gem_s_name_is_not_the_gem_s() {
        let gems = ["stripe", "phoenix", "phoenix_live_view", "active_record", "rspec-core"];
        for (path, is) in [
            ("Stripe::Charge", Some("stripe")),
            ("StripeWebhookController", None),
            ("ActiveRecord::Base", Some("active_record")),
            ("Phoenix.LiveView.Socket", Some("phoenix_live_view")),
            ("Phoenix.LiveViewTest", Some("phoenix_live_view")),
            ("Phoenix.Router", Some("phoenix")),
            ("stripe", None),
        ] {
            assert_eq!(by_words(path, gems.into_iter()), is, "{path}");
        }
    }
}
