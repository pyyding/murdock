//! Where a language pack that is asked for by name or address comes from: `murdock packs add NAME | URL`.
//!
//! A grammar's maintainers publish what a pack needs. Their release carries the parser built
//! to WebAssembly (`tree-sitter-<lang>.wasm`), and the repository at that release's commit
//! holds the queries (`queries/highlights.scm`, `queries/tags.scm`). Adding a pack downloads
//! those files and makes `pack.toml` for them, so nobody needs a toolchain to get a language.
//!
//! Two ways in, and the difference is what is pinned:
//!
//! - **The catalog** (`packs/catalog.toml`, carried in the binary) names a grammar's repository,
//!   release and commit, and the sha256 of every file. A download that hashes differently is
//!   refused, so a catalog pack is exactly the bytes Murdock's own repository reviewed.
//! - **A URL** to a GitHub repository is the same download with nothing pinned: the release
//!   (latest, or `--rev TAG`) is resolved to its commit, and the files are trusted at whatever
//!   they hash to when the user says yes. It is shown as an unknown source unless the catalog
//!   names that repository.
//!
//! Either way the result is a [`Pack`] in memory, validated, that `pack::install` writes and
//! trusts; nothing here writes anything.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use super::pack::{self, FORMAT, Manifest, Origin, Pack};

/// The biggest file a pack download reads. The largest parser there is has 22 MB.
const MAX_BYTES: u64 = 32 * 1024 * 1024;

/// One grammar the catalog knows, pinned. Either Murdock's own pack (`pack`: the manifest and
/// queries are `packs/<pack>/` of this repository, carried in the binary, and only the parser
/// is downloaded, checked against that manifest's `parser_sha256`), or the grammar's own
/// queries at `rev`, each pinned here.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub name: String,
    /// Murdock's own pack of this name.
    #[serde(default)]
    pub pack: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub grammar: Option<String>,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub indexed: bool,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub license: String,
    /// `owner/name` on GitHub.
    pub repo: String,
    /// The release's tag, whose asset `wasm` is.
    pub release: String,
    /// The full commit the tag names; the queries are read at it.
    pub rev: String,
    pub wasm: String,
    #[serde(default)]
    pub wasm_sha256: Option<String>,
    #[serde(default)]
    pub highlights: Option<String>,
    #[serde(default)]
    pub highlights_sha256: Option<String>,
    #[serde(default)]
    pub tags: Option<String>,
    #[serde(default)]
    pub tags_sha256: Option<String>,
    /// `injections.scm` in the repository, where the grammar has one: the languages inside it.
    #[serde(default)]
    pub injections: Option<String>,
    #[serde(default)]
    pub injections_sha256: Option<String>,
    /// What the fetched list says of it (`intel::listed`), in place of all that is pinned one by one here.
    #[serde(skip)]
    pub listed: Option<Listed>,
}

/// A language of the fetched list.
#[derive(Debug, Clone)]
pub struct Listed {
    pub title: String,
    /// The languages written inside its files, by the names of their packs.
    pub inside: Vec<String>,
    pub manifest: Manifest,
    /// Every file of its pack but the parser.
    pub files: BTreeMap<String, Vec<u8>>,
}

/// The manifest of Murdock's own catalog pack `own`, read once.
fn own_manifest(own: &str) -> Option<&'static Manifest> {
    static MANIFESTS: OnceLock<BTreeMap<String, Manifest>> = OnceLock::new();
    let all = MANIFESTS.get_or_init(|| {
        catalog()
            .iter()
            .filter_map(|e| e.pack.as_deref())
            .filter_map(|own| {
                let files = pack::catalog_pack(own)?;
                let m = toml::from_str::<Manifest>(&String::from_utf8_lossy(files.get("pack.toml")?)).ok()?;
                Some((own.to_string(), m))
            })
            .collect()
    });
    all.get(own)
}

/// Whether version `a` is newer than `b`: the release numbers compared as numbers (`0.23.10` >
/// `0.23.9`), and at equal numbers a release over its pre-release (`1.0.0` > `1.0.0-rc1`), as
/// semver orders them; build metadata after `+` is ignored.
pub fn newer(a: &str, b: &str) -> bool {
    let key = |v: &str| {
        let v = v.trim_start_matches('v');
        let v = v.split_once('+').map_or(v, |(v, _)| v);
        let (core, pre) = v.split_once('-').map_or((v, None), |(c, p)| (c, Some(p.to_string())));
        let nums: Vec<u64> = core.split('.').map(|p| p.parse().unwrap_or(0)).collect();
        // No pre-release sorts after any pre-release of the same numbers.
        (nums, pre.is_none(), pre)
    };
    key(a) > key(b)
}

impl Entry {
    /// The version `packs add NAME` installs.
    pub fn version(&self) -> String {
        if let Some(listed) = &self.listed {
            return listed.manifest.version.clone();
        }
        match &self.pack {
            Some(own) => own_manifest(own).map(|m| m.version.clone()).unwrap_or_default(),
            None => self.version.clone().unwrap_or_default(),
        }
    }

    /// The file name suffixes it reads, for matching a repository's files to what can be added.
    pub fn claims(&self) -> &[String] {
        if let Some(listed) = &self.listed {
            return &listed.manifest.extensions;
        }
        match &self.pack {
            Some(own) => own_manifest(own).map(|m| m.extensions.as_slice()).unwrap_or_default(),
            None => &self.extensions,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    pack: Vec<Entry>,
    without: Vec<Without>,
}

/// A language nobody publishes a parser for that can be fetched: its files stay plain, and are said to.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Without {
    pub name: String,
    /// What its files' names end in, or a file's whole name where it begins with a capital (`Dockerfile`).
    pub files: Vec<String>,
}

fn read() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let text = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/catalog.toml"));
        toml::from_str(text).unwrap_or_else(|e| {
            tracing::error!(target: "murdock::intel", "packs/catalog.toml: {e}");
            Catalog { pack: Vec::new(), without: Vec::new() }
        })
    })
}

/// The grammars this app knows by itself, as `packs/catalog.toml` lists them.
pub fn catalog() -> &'static [Entry] {
    &read().pack
}

/// The languages that are known and that no pack reads.
pub fn without() -> &'static [Without] {
    &read().without
}

/// Every grammar that is not read here and can be: those this app knows, those of the list it fetched, and those that
/// are in the app and were taken away.
pub fn every() -> impl Iterator<Item = &'static Entry> {
    let away = super::Lang::away().into_iter().filter_map(taken_away);
    catalog().iter().chain(super::listed::entries()).chain(away)
}

/// A language of the app as one that can be had, where no other row of `every` is it. Nothing of it is fetched.
fn taken_away(name: &'static str) -> Option<&'static Entry> {
    static MADE: Mutex<BTreeMap<&str, Option<&Entry>>> = Mutex::new(BTreeMap::new());
    let make = || {
        let manifest = pack::inside(name).filter(|_| catalog().iter().all(|e| e.name != name))?;
        let title = manifest.source.get("title").cloned().unwrap_or_else(|| name.to_string());
        let (indexed, version) = (manifest.indexed, Some(manifest.version.clone()));
        let listed = Some(Listed { title, inside: Vec::new(), manifest, files: BTreeMap::new() });
        let entry = Entry { name: name.to_string(), version, indexed, listed, ..Entry::default() };
        Some(&*Box::leak(Box::new(entry)))
    };
    *MADE.lock().unwrap_or_else(|e| e.into_inner()).entry(name).or_insert_with(make)
}

/// Whether a language that is missing may be fetched at all: not where every one of them is in the app.
pub fn has_more() -> bool {
    super::listed::site().is_some() || catalog().iter().any(|e| !pack::is_inside(&e.name))
}

/// The entry of that name.
pub fn known(name: &str) -> Option<&'static Entry> {
    every().find(|e| e.name == name)
}

/// Why a file did not come, short enough to stand beside a name. The whole reason is under it in the error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    pub what: What,
    host: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// No connection, or it ended before the file did.
    NoAnswer,
    /// It had not ended after so many seconds.
    TooSlow(u64),
    /// It is longer than so many MB.
    TooBig(u64),
    /// It led to an address without https.
    NotSafe,
    OtherBytes,
    Gone,
    Refused(u16),
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let host = &self.host;
        match self.what {
            What::NoAnswer => write!(f, "{host} did not answer"),
            What::TooSlow(secs) => write!(f, "{host} did not send all of it in {secs} seconds"),
            What::TooBig(mb) => {
                write!(f, "what {host} sends is over {mb} MB, the most that is fetched in one file")
            }
            What::NotSafe => write!(f, "{host} leads to an address without https, which is not followed"),
            What::OtherBytes => write!(f, "what {host} sent is not the file this app knows"),
            What::Gone => write!(f, "the file is not on {host} any more"),
            What::Refused(status) => write!(f, "{host} answered {status}"),
        }
    }
}

impl What {
    pub(super) fn of(self, url: &str) -> Trouble {
        let host = url.split("://").nth(1).and_then(|rest| rest.split('/').next()).unwrap_or(url);
        Trouble { what: self, host: host.to_string() }
    }
}

/// Reads one URL: `Ok(None)` for a file that is not there (404), the bytes otherwise. The
/// network is a parameter so the rules here are tested without one.
pub type Get<'a> = &'a dyn Fn(&str) -> Result<Option<Vec<u8>>>;

/// A pack ready to be shown and installed, with what can be said about where it came from.
pub struct Fetched {
    pub pack: Pack,
    /// The catalog names its repository (and, for `packs add NAME`, pinned every file).
    pub known: bool,
    /// The release and commit it was read at: `v0.23.1 (71bd32fb…)`.
    pub at: String,
}

/// A catalog grammar, every file checked against its pin.
pub fn from_catalog(entry: &Entry, get: Get) -> Result<Fetched> {
    let wasm_url = release_url(&entry.repo, &entry.release, &entry.wasm);
    let at = format!("{} ({})", entry.release, &entry.rev[..12.min(entry.rev.len())]);
    let own = entry.pack.as_ref().map(|own| {
        pack::catalog_pack(own).with_context(|| format!("{}: no pack {own} in this build", entry.name))
    });
    if let Some(files) = entry.listed.as_ref().map(|l| Ok(l.files.clone())).or(own) {
        let (mut files, own) = (files?, &entry.name);
        let manifest =
            files.get("pack.toml").with_context(|| format!("{own} is in the app and is not fetched"))?;
        let manifest: Manifest =
            toml::from_str(&String::from_utf8_lossy(manifest)).with_context(|| format!("{own}/pack.toml"))?;
        files.insert("parser.wasm".to_string(), pinned(get, &wasm_url, &manifest.parser_sha256)?);
        let pack = pack::from_files(files, Origin::Downloaded(format!("https://github.com/{}", entry.repo)))?;
        return Ok(Fetched { pack, known: true, at });
    }
    let need = |what: &Option<String>, field: &str| {
        what.clone().with_context(|| format!("{}: catalog entry has no {field}", entry.name))
    };
    let raw = |path: &str| raw_url(&entry.repo, &entry.rev, path);
    let mut files = BTreeMap::new();
    files.insert(
        "parser.wasm".to_string(),
        pinned(get, &wasm_url, &need(&entry.wasm_sha256, "wasm_sha256")?)?,
    );
    files.insert(
        "highlights.scm".to_string(),
        pinned(
            get,
            &raw(&need(&entry.highlights, "highlights")?),
            &need(&entry.highlights_sha256, "highlights_sha256")?,
        )?,
    );
    if let Some(inj) = &entry.injections {
        files.insert(
            "injections.scm".to_string(),
            pinned(get, &raw(inj), &need(&entry.injections_sha256, "injections_sha256")?)?,
        );
    }
    if let Some(tags) = &entry.tags {
        files.insert(
            "tags.scm".to_string(),
            pinned(get, &raw(tags), &need(&entry.tags_sha256, "tags_sha256")?)?,
        );
    }
    let manifest = Manifest {
        format: FORMAT,
        name: entry.name.clone(),
        version: need(&entry.version, "version")?,
        grammar: need(&entry.grammar, "grammar")?,
        parser_sha256: crate::text::sha256(&files["parser.wasm"]),
        extensions: entry.extensions.clone(),
        indexed: entry.indexed,
        text_nodes: Vec::new(),
        conventions: Default::default(),
        note: entry.note.clone(),
        source: source(&entry.repo, &entry.release, &entry.rev, &wasm_url, &entry.license),
    };
    Ok(Fetched { pack: assemble(manifest, files, &entry.repo)?, known: true, at })
}

/// What to add: a catalog name or a repository, as `packs add` and Settings take it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ask {
    pub what: String,
    /// A release tag; the latest release when absent.
    pub rev: Option<String>,
    /// The file name suffixes the pack claims, when the repository's `tree-sitter.json` does
    /// not say (or says something else than wanted).
    pub extensions: Vec<String>,
    /// The pack's name; the repository's name less `tree-sitter-` when absent.
    pub name: Option<String>,
    /// The release's `.wasm` to take, where it ships several (PHP ships `php` and `php_only`).
    pub wasm: Option<String>,
}

/// Reads the language that `ask` names by the app's own pack of it, where that is all it asks for. The version, and None
/// where it is to be fetched.
pub fn from_app(ask: &Ask, dir: &std::path::Path) -> Result<Option<String>> {
    let is_a_name = *ask == Ask { what: ask.what.clone(), rev: ask.rev.clone(), ..Ask::default() };
    let own =
        pack::inside(&ask.what).filter(|m| is_a_name && ask.rev.as_ref().is_none_or(|rev| *rev == m.version));
    own.map(|_| pack::bring_back(&ask.what, dir)).transpose()
}

/// Fetch what `ask` names: a catalog name at its pins, a catalog name at another release
/// (`rev`) through its repository, or any repository by URL.
pub fn fetch(ask: &Ask, get: Get) -> Result<Fetched> {
    match known(&ask.what) {
        Some(entry) if ask.rev.is_none() => from_catalog(entry, get),
        Some(Entry { name, listed: Some(listed), .. })
            if ask.rev.as_ref() != Some(&listed.manifest.version) =>
        {
            bail!(
                "the list of languages has {name} at version {} and at no other; give its GitHub repository instead",
                listed.manifest.version
            )
        }
        Some(entry) if entry.listed.is_some() => from_catalog(entry, get),
        Some(entry) => from_repo(
            &Ask {
                what: entry.repo.clone(),
                rev: ask.rev.clone(),
                extensions: if ask.extensions.is_empty() {
                    entry.claims().to_vec()
                } else {
                    ask.extensions.clone()
                },
                name: Some(entry.name.clone()),
                wasm: Some(entry.wasm.clone()),
            },
            get,
        ),
        None if !ask.what.contains('/') => bail!(
            "no pack named {} in the catalog ({}); give its GitHub repository instead",
            ask.what,
            catalog().iter().map(|e| e.name.as_str()).collect::<Vec<_>>().join(", ")
        ),
        None => from_repo(ask, get),
    }
}

/// A newer pack for an installed one: the catalog's pin where the catalog names the language,
/// else the latest release of the repository it was added from.
#[derive(Debug, Clone)]
pub struct Update {
    pub name: String,
    pub from: String,
    pub to: String,
    pub ask: Ask,
}

/// The newer packs there are for `installed` (name, version, the repository it came from),
/// asking only for release names — nothing large is downloaded to find out.
pub fn updates(installed: &[(String, String, Option<String>)], get: Get) -> Vec<Result<Update>> {
    let mut out = Vec::new();
    for (name, version, git) in installed {
        // The list counts by whole numbers: another version came from the grammar's own repository, which goes on.
        let is_the_lists = |e: &&Entry| e.listed.is_none() || version.parse::<u64>().is_ok();
        if let Some(entry) = known(name).filter(is_the_lists) {
            let to = entry.version();
            if newer(&to, version) {
                out.push(Ok(Update {
                    name: name.clone(),
                    from: version.clone(),
                    to,
                    ask: Ask { what: name.clone(), ..Ask::default() },
                }));
            }
            continue;
        }
        let Some(git) = git else { continue };
        let latest = github_repo(git).and_then(|repo| {
            let release: Release = json(get, &api_url(&repo, "releases/latest"))?
                .with_context(|| format!("{repo} has no release"))?;
            Ok((repo, release.tag_name))
        });
        match latest {
            Ok((repo, tag)) => {
                let to = tag.trim_start_matches('v').to_string();
                if newer(&to, version) {
                    out.push(Ok(Update {
                        name: name.clone(),
                        from: version.clone(),
                        to,
                        ask: Ask { what: repo, rev: Some(tag), name: Some(name.clone()), ..Ask::default() },
                    }));
                }
            }
            Err(e) => out.push(Err(e.context(format!("{name}: could not ask for a newer release")))),
        }
    }
    out
}

/// The catalog's languages a set of file names would be read by and is not now: what a
/// repository is missing, counted by files.
/// An extension more than one language writes (`lang::AMBIGUOUS`) is left out: a change's
/// files are too few to say which, and the repository survey decides it (`survey`).
pub fn missing_for<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<(&'static Entry, usize)> {
    let ambiguous = |p: &str| {
        let file = p.rsplit('/').next().unwrap_or(p);
        file.rsplit_once('.').is_some_and(|(_, e)| super::lang::AMBIGUOUS.iter().any(|(a, _)| *a == e))
    };
    missing_among(
        paths,
        |path| ambiguous(path) || super::Lang::of_path(path).is_some() && closer(path).is_none(),
        &BTreeMap::new(),
        here,
    )
}

/// The entry that claims `path` more closely than what reads it here: `.blade.php` over PHP's `.php`.
pub fn closer(path: &str) -> Option<&'static Entry> {
    let here = super::Lang::of_path(path)?.pack().manifest.extensions.as_slice();
    let claimants = std::iter::once((None, here)).chain(every().map(|e| (Some(e), e.claims())));
    super::lang::best_claim(path, claimants)?.filter(|e| super::Lang::named(&e.name).is_none())
}

/// Whether this machine reads the language called `name`.
fn here(name: &str) -> bool {
    super::Lang::named(name).is_some()
}

/// `missing_for` with what the registry reads and `has` given, so it is tested whatever a machine has.
/// `prefer` is what a repository decides for its ambiguous extensions (`lang::decide`).
fn missing_among<'a>(
    paths: impl IntoIterator<Item = &'a str>,
    read: impl Fn(&str) -> bool,
    prefer: &BTreeMap<String, String>,
    has: impl Fn(&str) -> bool,
) -> Vec<(&'static Entry, usize)> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for path in paths {
        let file = path.rsplit('/').next().unwrap_or(path);
        let preferred = file.rsplit_once('.').and_then(|(_, e)| prefer.get(e));
        if let Some(name) = preferred {
            // Decided by the repository: offered when that language is not read here.
            if !has(name)
                && let Some(entry) = known(name)
            {
                *counts.entry(entry.name.as_str()).or_default() += 1;
            }
            continue;
        }
        if read(path) {
            continue;
        }
        let claimants = every().map(|e| (e, e.claims()));
        if let Some(entry) = super::lang::best_claim(path, claimants) {
            *counts.entry(entry.name.as_str()).or_default() += 1;
        }
    }
    let mut out: Vec<(&'static Entry, usize)> =
        counts.into_iter().filter_map(|(name, n)| Some((known(name)?, n))).collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.name.cmp(&b.0.name)));
    out
}

/// A grammar from its GitHub repository, nothing pinned beforehand.
fn from_repo(ask: &Ask, get: Get) -> Result<Fetched> {
    let repo = github_repo(&ask.what)?;
    let release_path = match &ask.rev {
        Some(tag) => format!("releases/tags/{tag}"),
        None => "releases/latest".to_string(),
    };
    let mut release: Option<Release> = json(get, &api_url(&repo, &release_path))?;
    // A version pinned as `0.21.0` is tagged `v0.21.0` by most grammars, and the other way round.
    if release.is_none()
        && let Some(tag) = &ask.rev
    {
        let other = match tag.strip_prefix('v') {
            Some(bare) => bare.to_string(),
            None => format!("v{tag}"),
        };
        release = json(get, &api_url(&repo, &format!("releases/tags/{other}")))?;
    }
    let release = release
        .with_context(|| format!("{repo} has no release {}", ask.rev.as_deref().unwrap_or("published")))?;
    let wasm: Vec<&Asset> = release.assets.iter().filter(|a| a.name.ends_with(".wasm")).collect();
    // Several parsers: the one asked for, else the one named for the repository
    // (`tree-sitter-php` → `tree-sitter-php.wasm`), else ask.
    let named_for_repo = format!("{}.wasm", repo.rsplit('/').next().unwrap_or(&repo)).replace('-', "_");
    let asset = match (&ask.wasm, wasm.len()) {
        (_, 0) => bail!(
            "{repo} {} publishes no .wasm parser; build one with `tree-sitter build --wasm` and \
             `packs install DIR`",
            release.tag_name
        ),
        (Some(want), _) => *wasm
            .iter()
            .find(|a| a.name == *want || a.name == format!("{want}.wasm"))
            .with_context(|| format!("{repo} {} has no {want}", release.tag_name))?,
        (None, 1) => wasm[0],
        (None, _) => {
            *wasm.iter().find(|a| a.name.replace('-', "_") == named_for_repo).with_context(|| {
                format!(
                    "{repo} {} publishes several parsers ({}); pick one with --wasm NAME",
                    release.tag_name,
                    wasm.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")
                )
            })?
        }
    };
    let commit: Commit = json(get, &api_url(&repo, &format!("commits/{}", release.tag_name)))?
        .with_context(|| format!("{repo}: tag {} names no commit", release.tag_name))?;
    let rev = commit.sha;

    let raw = |path: &str| raw_url(&repo, &rev, path);
    let mut files = BTreeMap::new();
    files.insert(
        "parser.wasm".to_string(),
        download(get, &release_url(&repo, &release.tag_name, &asset.name))?,
    );
    // `tree-sitter-ruby.wasm` exports `tree_sitter_ruby`: the parser's own file name is the
    // grammar's, whatever the repository is called.
    let grammar = asset.name.trim_start_matches("tree-sitter-").trim_end_matches(".wasm").replace('-', "_");
    // `tree-sitter.json` says which query files make each query, in order — PHP's injections
    // are two files, C++'s highlights are C's then its own. The grammar the parser is, else the
    // first. A file of another package (`node_modules/…`) is not this release's and is left out.
    let mut described = get(&raw("tree-sitter.json"))?
        .and_then(|b| serde_json::from_slice::<Described>(&b).ok())
        .map(|d| d.grammars)
        .unwrap_or_default();
    let at = described.iter().position(|g| g.name.replace('-', "_") == grammar).unwrap_or(0);
    let described = (!described.is_empty()).then(|| described.swap_remove(at));
    let paths = |of: Option<&Paths>, default: &str| -> Vec<String> {
        match of {
            Some(Paths::One(p)) => vec![p.clone()],
            Some(Paths::Many(ps)) => ps.clone(),
            None => vec![default.to_string()],
        }
    };
    let mut left_out = Vec::new();
    let mut query = |list: Vec<String>| -> Result<Option<Vec<u8>>> {
        let mut out: Option<Vec<u8>> = None;
        for path in list {
            if path.starts_with("node_modules/") || path.starts_with("..") {
                left_out.push(path);
                continue;
            }
            if let Some(bytes) = get(&raw(&path))? {
                let buf = out.get_or_insert_with(Vec::new);
                if !buf.is_empty() {
                    buf.push(b'\n');
                }
                buf.extend(bytes);
            }
        }
        Ok(out)
    };
    let highlights =
        query(paths(described.as_ref().and_then(|d| d.highlights.as_ref()), "queries/highlights.scm"))?
            .with_context(|| format!("{repo} has no highlight query at {}", release.tag_name))?;
    files.insert("highlights.scm".to_string(), highlights);
    if let Some(tags) = query(paths(described.as_ref().and_then(|d| d.tags.as_ref()), "queries/tags.scm"))? {
        files.insert("tags.scm".to_string(), tags);
    }
    if let Some(inj) =
        query(paths(described.as_ref().and_then(|d| d.injections.as_ref()), "queries/injections.scm"))?
    {
        files.insert("injections.scm".to_string(), inj);
    }
    let note = match left_out.is_empty() {
        true => String::new(),
        false => format!("Left out, being another package's: {}.", left_out.join(", ")),
    };
    let name = match &ask.name {
        Some(n) => n.to_string(),
        None => repo.rsplit('/').next().unwrap_or(&repo).trim_start_matches("tree-sitter-").to_string(),
    };
    let extensions = if !ask.extensions.is_empty() {
        ask.extensions.clone()
    } else {
        described.as_ref().map(|d| d.file_types.clone()).unwrap_or_default()
    };
    if extensions.is_empty() {
        bail!("{repo} does not say which files it reads; name them with --ext rb,rake");
    }
    let version = release.tag_name.trim_start_matches('v').to_string();
    let manifest = Manifest {
        format: FORMAT,
        name,
        version,
        grammar,
        parser_sha256: crate::text::sha256(&files["parser.wasm"]),
        extensions,
        indexed: files.contains_key("tags.scm"),
        text_nodes: Vec::new(),
        conventions: Default::default(),
        note,
        source: source(
            &repo,
            &release.tag_name,
            &rev,
            &release_url(&repo, &release.tag_name, &asset.name),
            "",
        ),
    };
    let known = catalog().iter().any(|e| e.repo.eq_ignore_ascii_case(&repo));
    let at = format!("{} ({})", release.tag_name, &rev[..12.min(rev.len())]);
    Ok(Fetched { pack: assemble(manifest, files, &repo)?, known, at })
}

/// `owner/name` from what a person pastes: `https://github.com/o/n`, `…/n.git`, `github.com/o/n/tree/…`
/// or `o/n` itself.
fn github_repo(url: &str) -> Result<String> {
    let rest = url
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.")
        .trim_start_matches("github.com/");
    let mut parts = rest.split('/').filter(|p| !p.is_empty());
    let (Some(owner), Some(name)) = (parts.next(), parts.next()) else {
        bail!("{url} is not a GitHub repository (https://github.com/OWNER/REPO)");
    };
    let name = name.trim_end_matches(".git");
    let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    if url.contains("://") && !url.contains("github.com/") || !ok(owner) || !ok(name) {
        bail!("{url} is not a GitHub repository (https://github.com/OWNER/REPO)");
    }
    Ok(format!("{owner}/{name}"))
}

fn api_url(repo: &str, path: &str) -> String {
    format!("https://api.github.com/repos/{repo}/{path}")
}

fn raw_url(repo: &str, rev: &str, path: &str) -> String {
    format!("https://raw.githubusercontent.com/{repo}/{rev}/{path}")
}

fn release_url(repo: &str, tag: &str, asset: &str) -> String {
    format!("https://github.com/{repo}/releases/download/{tag}/{asset}")
}

fn source(repo: &str, release: &str, rev: &str, wasm: &str, license: &str) -> BTreeMap<String, String> {
    let mut source = BTreeMap::from([
        ("git".to_string(), format!("https://github.com/{repo}")),
        ("release".to_string(), release.to_string()),
        ("rev".to_string(), rev.to_string()),
        ("wasm".to_string(), wasm.to_string()),
    ]);
    if !license.is_empty() {
        source.insert("license".to_string(), license.to_string());
    }
    source
}

/// The files with their `pack.toml`, read back through the same checks as a pack on disk.
fn assemble(manifest: Manifest, mut files: BTreeMap<String, Vec<u8>>, from: &str) -> Result<Pack> {
    let toml = toml::to_string(&manifest).context("pack.toml")?;
    files.insert("pack.toml".to_string(), toml.into_bytes());
    pack::from_files(files, Origin::Downloaded(format!("https://github.com/{from}")))
}

fn download(get: Get, url: &str) -> Result<Vec<u8>> {
    get(url)?.with_context(|| format!("{url} is not there")).context(What::Gone.of(url))
}

/// The same for a file that a row of the person's own names, which the catalog knows nothing of.
pub(super) fn pinned_by_a_row(get: Get, url: &str, want: &str) -> Result<Vec<u8>> {
    let bytes = download(get, url)?;
    let is = crate::text::sha256(&bytes);
    let host = What::OtherBytes.of(url).host;
    anyhow::ensure!(is == want, "what {host} sent is not the file its row says: the sha256 of {url} is {is}");
    Ok(bytes)
}

pub(super) fn pinned(get: Get, url: &str, want: &str) -> Result<Vec<u8>> {
    let bytes = download(get, url)?;
    let got = crate::text::sha256(&bytes);
    if got != want {
        return Err(anyhow::anyhow!(
            "{url} hashes to {got}, not the {want} the catalog pins; nothing was installed"
        )
        .context(What::OtherBytes.of(url)));
    }
    Ok(bytes)
}

fn json<T: serde::de::DeserializeOwned>(get: Get, url: &str) -> Result<Option<T>> {
    get(url)?
        .map(|b| serde_json::from_slice(&b).with_context(|| format!("{url}: not the answer expected")))
        .transpose()
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

#[derive(Deserialize)]
struct Commit {
    sha: String,
}

/// `tree-sitter.json`, the part of it read: which files each grammar claims.
#[derive(Deserialize)]
struct Described {
    #[serde(default)]
    grammars: Vec<DescribedGrammar>,
}

#[derive(Deserialize)]
struct DescribedGrammar {
    #[serde(default)]
    name: String,
    #[serde(default, rename = "file-types")]
    file_types: Vec<String>,
    #[serde(default)]
    highlights: Option<Paths>,
    #[serde(default)]
    injections: Option<Paths>,
    #[serde(default)]
    tags: Option<Paths>,
}

/// A query's files in `tree-sitter.json`: one path or several, read in order.
#[derive(Deserialize)]
#[serde(untagged)]
enum Paths {
    One(String),
    Many(Vec<String>),
}

/// Where downloads are asked for instead of their hosts, for a made-up run: `http://127.0.0.1:PORT` serves
/// `/github.com/…` and `/raw.githubusercontent.com/…`. Every file is still checked against its pin.
pub const HOST_ENV: &str = crate::env_var!("PACKS_HOST");

/// The network: one GET, no credentials, a size limit, a 404 as `None`. Counted and logged like
/// every request Murdock makes.
pub fn http_get(url: &str) -> Result<Option<Vec<u8>>> {
    http_get_within(url, std::time::Duration::from_secs(60), MAX_BYTES)
}

/// What is asked for over https comes over https, also after a redirect.
fn agent(url: &str, limit: std::time::Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(url.starts_with("https://"))
        .http_status_as_error(false)
        .timeout_connect(Some(std::time::Duration::from_secs(20)))
        .timeout_recv_response(Some(std::time::Duration::from_secs(60)))
        .timeout_global(Some(limit))
        .build()
        .into()
}

pub(super) fn http_get_within(url: &str, limit: std::time::Duration, most: u64) -> Result<Option<Vec<u8>>> {
    let made_up = std::env::var(HOST_ENV).ok();
    let moved = made_up.and_then(|host| Some(format!("{host}/{}", url.strip_prefix("https://")?)));
    let asked = url;
    let url = moved.as_deref().unwrap_or(url);
    let started = std::time::Instant::now();
    crate::trace::count_http();
    let trouble = |e: &ureq::Error| {
        let what = match e {
            ureq::Error::BodyExceedsLimit(_) => What::TooBig(most >> 20),
            ureq::Error::RequireHttpsOnly(_) => What::NotSafe,
            ureq::Error::Timeout(ureq::Timeout::Global) => What::TooSlow(limit.as_secs()),
            _ => What::NoAnswer,
        };
        what.of(asked)
    };
    let mut resp = agent(url, limit)
        .get(url)
        .header("User-Agent", crate::brand::CLI)
        .header("Accept", "application/vnd.github+json, */*")
        .call()
        .map_err(|e| {
            let what = trouble(&e);
            anyhow::Error::new(e).context(format!("GET {url}")).context(what)
        })?;
    let status = resp.status().as_u16();
    let ms = started.elapsed().as_millis();
    crate::trace::http_took(ms);
    tracing::debug!(target: "murdock::http", ms, status, "GET {url} (for a language)");
    match status {
        200 => Ok(Some(resp.body_mut().with_config().limit(most).read_to_vec().map_err(|e| {
            let what = trouble(&e);
            anyhow::Error::new(e).context(format!("GET {url}")).context(what)
        })?)),
        404 => Ok(None),
        403 | 429 => Err(anyhow::anyhow!(
            "GET {url}: {status}; GitHub limits unsigned requests to 60 an hour, try again later"
        )
        .context(What::Refused(status).of(asked))),
        _ => Err(anyhow::anyhow!("GET {url}: {status}").context(What::Refused(status).of(asked))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A redirect goes the way of any request, which the agent refuses before it connects.
    #[test]
    fn what_is_asked_for_over_https_never_comes_without() {
        let here = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        here.set_nonblocking(true).unwrap();
        let plain = format!("http://{}/a", here.local_addr().unwrap());
        let limit = std::time::Duration::from_millis(300);
        let e = agent("https://example.org/a", limit).get(&plain).call().unwrap_err();
        assert!(matches!(e, ureq::Error::RequireHttpsOnly(_)), "{e}");
        assert!(here.accept().is_err(), "nobody was asked");
        // The made-up host of a test is not one of those.
        let e = agent(&plain, limit).get(&plain).call().unwrap_err();
        assert!(matches!(e, ureq::Error::Timeout(_)), "{e}");
    }

    #[test]
    fn a_file_that_is_too_big_is_said_to_be() {
        let says = What::TooBig(32).of("https://example.org/a").to_string();
        assert_eq!(says, "what example.org sends is over 32 MB, the most that is fetched in one file");
        let here = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/a", here.local_addr().unwrap());
        let served = crate::work::spawn("test host", move || {
            use std::io::{Read as _, Write as _};
            let (mut to, _) = here.accept().unwrap();
            let _ = to.read(&mut [0; 1024]);
            let _ =
                to.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\nConnection: close\r\n\r\n123456789");
        });
        let e = http_get_within(&url, std::time::Duration::from_secs(20), 8).unwrap_err();
        served.join().unwrap();
        assert_eq!(e.downcast_ref::<Trouble>().map(|t| t.what), Some(What::TooBig(0)));
    }

    #[test]
    fn the_catalog_reads_and_every_entry_is_whole() {
        assert!(!catalog().is_empty());
        let mut names = std::collections::HashSet::new();
        for e in catalog() {
            assert!(names.insert(&e.name), "{} is listed twice", e.name);
            assert_eq!(e.rev.len(), 40, "{}: rev must be a full commit", e.name);
            match &e.pack {
                Some(own) => {
                    assert!(pack::catalog_pack(own).is_some(), "{}: no pack {own} in this build", e.name)
                }
                None => {
                    assert!(
                        e.version.is_some() && e.grammar.is_some() && e.wasm_sha256.is_some(),
                        "{}",
                        e.name
                    );
                    assert!(e.highlights.is_some() && e.highlights_sha256.is_some(), "{}", e.name);
                }
            }
            for sha in [e.wasm_sha256.as_ref(), e.highlights_sha256.as_ref(), e.tags_sha256.as_ref()]
                .into_iter()
                .flatten()
            {
                assert_eq!(sha.len(), 64, "{}: {sha} is not a sha256", e.name);
            }
            assert_eq!(
                e.tags.is_some(),
                e.tags_sha256.is_some(),
                "{}: tags and tags_sha256 go together",
                e.name
            );
            assert_eq!(
                e.injections.is_some(),
                e.injections_sha256.is_some(),
                "{}: injections need their sha256",
                e.name
            );
            assert!(!e.claims().is_empty(), "{} claims no files", e.name);
            assert!(!e.version().is_empty(), "{} has no version", e.name);
            assert!(github_repo(&e.repo).is_ok(), "{}: repo {}", e.name, e.repo);
        }
    }

    #[test]
    fn a_repository_is_read_from_what_people_paste() {
        for url in [
            "https://github.com/tree-sitter/tree-sitter-ruby",
            "https://github.com/tree-sitter/tree-sitter-ruby.git",
            "github.com/tree-sitter/tree-sitter-ruby/tree/master",
            "tree-sitter/tree-sitter-ruby",
        ] {
            assert_eq!(github_repo(url).unwrap(), "tree-sitter/tree-sitter-ruby", "{url}");
        }
        for url in ["https://gitlab.com/a/b", "ruby", "https://github.com/a", "a/b c"] {
            assert!(github_repo(url).is_err(), "{url}");
        }
    }

    /// A served repository built from a bundled pack's own files, so the whole add runs
    /// without a network.
    fn served(rust: &Path) -> impl Fn(&str) -> Result<Option<Vec<u8>>> + '_ {
        move |url: &str| {
            let file = |n: &str| Ok(Some(std::fs::read(rust.join(n))?));
            Ok(match url {
                u if u.ends_with("/releases/latest") => Some(br#"{"tag_name":"v1.2.0","assets":[{"name":"tree-sitter-rust.wasm"},{"name":"x.tar.xz"}]}"#.to_vec()),
                u if u.ends_with("/commits/v1.2.0") => Some(format!(r#"{{"sha":"{}"}}"#, "a".repeat(40)).into_bytes()),
                u if u.ends_with("/tree-sitter-rust.wasm") => return file("parser.wasm"),
                u if u.ends_with("/queries/highlights.scm") => return file("highlights.scm"),
                u if u.ends_with("/queries/tags.scm") => return file("tags.scm"),
                u if u.ends_with("/tree-sitter.json") => Some(br#"{"grammars":[{"file-types":["rs"]}]}"#.to_vec()),
                _ => None,
            })
        }
    }

    use std::path::Path;

    fn rust_pack() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/rust")
    }

    #[test]
    fn a_repository_url_becomes_a_pack_that_loads() {
        let dir = rust_pack();
        let get = served(&dir);
        let ask = Ask { what: "https://github.com/someone/tree-sitter-rust".into(), ..Ask::default() };
        let got = from_repo(&ask, &get).unwrap();
        let m = &got.pack.manifest;
        assert_eq!((m.name.as_str(), m.version.as_str(), m.grammar.as_str()), ("rust", "1.2.0", "rust"));
        assert_eq!(m.extensions, ["rs"]);
        assert!(got.pack.tags.is_some() && m.indexed);
        assert!(!got.known, "someone/tree-sitter-rust is not in the catalog");
        assert_eq!(m.source["rev"], "a".repeat(40));
        got.pack.validate().unwrap();
    }

    #[test]
    fn a_catalog_pin_refuses_other_bytes() {
        let dir = rust_pack();
        let get = served(&dir);
        let sha = |n: &str| crate::text::sha256(std::fs::read(dir.join(n)).unwrap());
        let mut entry = Entry {
            name: "rust".into(),
            pack: None,
            version: Some("1.2.0".into()),
            grammar: Some("rust".into()),
            extensions: vec!["rs".into()],
            indexed: true,
            note: String::new(),
            license: "MIT".into(),
            repo: "someone/tree-sitter-rust".into(),
            release: "v1.2.0".into(),
            rev: "a".repeat(40),
            wasm: "tree-sitter-rust.wasm".into(),
            wasm_sha256: Some(sha("parser.wasm")),
            highlights: Some("queries/highlights.scm".into()),
            highlights_sha256: Some(sha("highlights.scm")),
            tags: Some("queries/tags.scm".into()),
            tags_sha256: Some(sha("tags.scm")),
            injections: None,
            injections_sha256: None,
            listed: None,
        };
        let got = from_catalog(&entry, &get).unwrap();
        assert!(got.known);
        got.pack.validate().unwrap();

        entry.highlights_sha256 = Some("0".repeat(64));
        let err = format!("{:#}", from_catalog(&entry, &get).err().unwrap());
        assert!(err.contains("not the") && err.contains("catalog pins"), "{err}");
    }

    #[test]
    fn a_change_is_told_which_catalog_language_would_read_it() {
        let paths = ["app/models/user.rb", "Rakefile.rake", "README.md", "x.unknownext"];
        let offered = missing_among(paths, |p| p.ends_with(".md"), &BTreeMap::new(), here);
        assert_eq!(offered.len(), 1);
        assert_eq!((offered[0].0.name.as_str(), offered[0].1), ("ruby", 2));
        // A file the registry reads is never offered a language.
        assert!(missing_among(paths, |_| true, &BTreeMap::new(), here).is_empty());
    }

    /// A C++ repository's headers ask for C++, not for the C that claims `.h`; a change alone
    /// never decides an ambiguous extension.
    #[test]
    fn a_repositorys_headers_ask_for_its_own_language() {
        let paths = ["src/a.cpp", "src/a.h", "src/b.h"];
        let prefer = super::super::lang::decide(paths);
        let names = |has: bool| -> Vec<(&str, usize)> {
            let offered = missing_among(paths, |_| has, &prefer, |_| has);
            offered.iter().map(|(e, n)| (e.name.as_str(), *n)).collect()
        };
        assert_eq!(names(false), vec![("cpp", 3)]);
        assert!(names(true).is_empty(), "{:?}", names(true));
        assert!(missing_for(["include/x.h"]).is_empty(), "a lone header decides nothing");
    }

    #[test]
    fn an_update_is_only_ever_newer() {
        assert!(newer("0.23.10", "0.23.9") && newer("v1.0.0", "0.23.5"));
        assert!(!newer("0.23.1", "0.23.1") && !newer("0.21.0", "0.23.1"), "a pin back is not an update");
        assert!(newer("1.0.0", "1.0.0-rc1") && !newer("1.0.0-rc1", "1.0.0"), "a release follows its rc");
        assert!(newer("1.0.0-rc2", "1.0.0-rc1") && !newer("1.0.0+build5", "1.0.0"));
    }

    #[test]
    fn a_pinned_version_is_found_with_or_without_its_v() {
        let dir = rust_pack();
        let served = served(&dir);
        let get = |url: &str| -> Result<Option<Vec<u8>>> {
            if url.ends_with("/releases/tags/1.2.0") {
                return Ok(None);
            }
            if url.ends_with("/releases/tags/v1.2.0") {
                return served(&url.replace("releases/tags/v1.2.0", "releases/latest"));
            }
            served(url)
        };
        let ask = Ask { what: "o/tree-sitter-rust".into(), rev: Some("1.2.0".into()), ..Ask::default() };
        assert_eq!(from_repo(&ask, &get).unwrap().pack.manifest.version, "1.2.0");
    }

    #[test]
    fn a_release_without_a_parser_says_how_to_build_one() {
        let get = |url: &str| -> Result<Option<Vec<u8>>> {
            Ok(url.ends_with("/releases/latest").then(|| br#"{"tag_name":"v1","assets":[]}"#.to_vec()))
        };
        let ask = Ask { what: "o/tree-sitter-x".into(), ..Ask::default() };
        let err = format!("{:#}", from_repo(&ask, &get).err().unwrap());
        assert!(err.contains("no .wasm parser") && err.contains("packs install"), "{err}");
    }
}
