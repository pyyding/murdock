//! The list of languages that is fetched, so that one more needs no new app (`docs/packs.md`).
//!
//! Two files. `latest` is small and signed: a number that only goes up, and the sha256 of that number's list. The list
//! has each language's pack without its parser, which is fetched when a file needs it. Nothing the key did not sign is
//! read, and none with a lower number than the one that is here, wherever it came from.
//!
//! The languages this app knows by itself are read with or without it, and win over one of the same name in it.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock, RwLock};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use super::framework::{sign_with, verify_with};
use super::pack::{self, Manifest};
use super::pack_source::{self as source, Entry, Get, Listed};

/// The format of the list this app reads. One written for a later app is left alone.
const FORMAT: u32 = 1;

const LATEST: &str = "list-latest.toml";

fn list_file(number: u64) -> String {
    format!("list-{number}.json")
}

/// Where the list is, and whose word is taken for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    /// `owner/name` on GitHub.
    pub repo: String,
    pub key: [u8; 32],
    /// No number under this one is read, by a new install either: the newest there was when this app was made.
    pub least: u64,
}

/// `None` until the key is made and the repository is public: until then nothing is asked for.
const SITE: Option<(&str, [u8; 32], u64)> = None;

/// `OWNER/REPO KEY` for a test build: a made-up site and the public half of its key.
pub const SITE_ENV: &str = crate::env_var!("PACKS_LIST");

pub fn site() -> Option<&'static Site> {
    static HERE: OnceLock<Option<Site>> = OnceLock::new();
    let made_up = || {
        let said = std::env::var(SITE_ENV).ok().filter(|_| cfg!(debug_assertions))?;
        let (repo, key) = said.split_once(' ')?;
        let key = crate::text::unhex(key)?.try_into().ok()?;
        Some(Site { repo: repo.to_string(), key, least: 1 })
    };
    let real = || SITE.map(|(repo, key, least)| Site { repo: repo.to_string(), key, least });
    HERE.get_or_init(|| made_up().or_else(real)).as_ref()
}

/// `latest`: which list is the newest one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Latest {
    pub number: u64,
    /// Of the list.
    pub sha256: String,
    signature: String,
}

impl Latest {
    /// What is signed. It begins with what it is for: a signature on anything else is none for this.
    fn said(number: u64, sha256: &str) -> String {
        format!("{} languages\n{number}\n{sha256}\n", crate::brand::ID)
    }

    /// `seed` is the private half of the key, 32 bytes in hex.
    pub fn sign(number: u64, list: &[u8], seed: &str) -> Result<Latest> {
        read_list(list, "owner/name", number).context("the list")?;
        let sha256 = crate::text::sha256(list);
        let signature = sign_with(seed, Self::said(number, &sha256).as_bytes())?;
        Ok(Latest { number, sha256, signature })
    }

    /// Signs the list in `dir` as `number` and writes `latest.toml` beside it, which is what makes it the newest.
    pub fn write(dir: &Path, number: u64, seed: &str) -> Result<Latest> {
        let list = std::fs::read(dir.join("languages.json")).context("languages.json")?;
        let latest = Latest::sign(number, &list, seed)?;
        std::fs::write(dir.join("latest.toml"), toml::to_string(&latest)?)?;
        Ok(latest)
    }

    /// Read, if the key signed it and it is not older than `least`.
    fn read(text: &[u8], site: &Site, least: u64) -> Result<Latest> {
        let latest: Latest =
            toml::from_str(std::str::from_utf8(text)?).context("which list is the newest")?;
        verify_with(&site.key, Self::said(latest.number, &latest.sha256).as_bytes(), &latest.signature)?;
        let least = least.max(site.least);
        ensure!(latest.number >= least, "it is list {}, older than {least}", latest.number);
        Ok(latest)
    }
}

/// The list as it is served.
#[derive(Debug, Serialize, Deserialize)]
struct Served {
    format: u32,
    languages: Vec<Row>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Row {
    title: String,
    /// The number its parser was put out with: a file of the release `packs-NUMBER`.
    release: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    inside: Vec<String>,
    pack: BTreeMap<String, String>,
}

/// What of the list is held in memory.
struct Held {
    number: u64,
    /// But for the languages this app knows by itself.
    entries: Vec<Entry>,
}

fn read_list(bytes: &[u8], repo: &str, number: u64) -> Result<Vec<Entry>> {
    #[derive(Deserialize)]
    struct Of {
        format: u32,
    }
    // Before the rest, which a later format may write another way.
    let Of { format } = serde_json::from_slice(bytes)?;
    ensure!(format == FORMAT, "it is of format {format}, and this app reads {FORMAT}");
    let served: Served = serde_json::from_slice(bytes)?;
    let mut entries: Vec<Entry> = Vec::new();
    for Row { title, release, inside, pack } in served.languages {
        let files: BTreeMap<String, Vec<u8>> = pack.into_iter().map(|(n, t)| (n, t.into_bytes())).collect();
        let text = files.get("pack.toml").with_context(|| format!("{title}: no pack.toml"))?;
        let manifest: Manifest =
            toml::from_str(std::str::from_utf8(text)?).with_context(|| format!("{title}: pack.toml"))?;
        let name = manifest.name.clone();
        pack::check_name(&name)?;
        ensure!((1..=number).contains(&release), "{name}: its release {release} is not one up to {number}");
        ensure!(entries.iter().all(|e| e.name != name), "{name} is listed twice");
        entries.push(Entry {
            repo: repo.to_string(),
            release: format!("packs-{release}"),
            wasm: format!("tree-sitter-{name}.wasm"),
            indexed: manifest.indexed,
            listed: Some(Listed { title, inside, manifest, files }),
            name,
            ..Entry::default()
        });
    }
    Ok(entries)
}

/// The list kept in `dir`. One that is not whole, or was not signed, is none.
fn kept(dir: &Path, site: &Site) -> Result<Option<Held>> {
    let latest = match std::fs::read(dir.join(LATEST)) {
        Ok(text) => Latest::read(&text, site, 0)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).context(LATEST),
    };
    let file = list_file(latest.number);
    let list = std::fs::read(dir.join(&file)).with_context(|| file.clone())?;
    ensure!(crate::text::sha256(&list) == latest.sha256, "{file} is not the one that was signed");
    let mut entries = read_list(&list, &site.repo, latest.number).context(file)?;
    let is_own = |name: &str| pack::is_carried(name) || source::catalog().iter().any(|own| own.name == name);
    entries.retain(|e| !is_own(&e.name));
    Ok(Some(Held { number: latest.number, entries }))
}

/// A list stays in memory once read, like the packs: what was taken from it is held elsewhere.
fn held() -> &'static RwLock<Option<&'static Held>> {
    static HELD: OnceLock<RwLock<Option<&'static Held>>> = OnceLock::new();
    HELD.get_or_init(|| RwLock::new(from_disk(None)))
}

fn from_disk(now: Option<&'static Held>) -> Option<&'static Held> {
    let (site, dir) = (site()?, pack::installed_dir()?);
    // Most often it is the one that is held already, and the small file says so.
    let same = |held: &&Held| {
        let text = std::fs::read(dir.join(LATEST)).ok()?;
        Latest::read(&text, site, 0).ok().filter(|l| l.number == held.number)
    };
    if now.as_ref().and_then(same).is_some() {
        return now;
    }
    match kept(&dir, site) {
        Ok(read) => read.map(|held| &*Box::leak(Box::new(held))),
        Err(e) => {
            tracing::warn!(target: "murdock::intel", "the list of languages in {} is not read: {e:#}", dir.display());
            None
        }
    }
}

/// Reads again what is on disk, as another program may have fetched a newer one.
pub fn reload() {
    // Two at once: the one that read the folder first must not be the last to say what is in it.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let now = *held().read().unwrap_or_else(|e| e.into_inner());
    let read = from_disk(now);
    *held().write().unwrap_or_else(|e| e.into_inner()) = read;
}

/// The languages of the list that is here, but for those this app knows by itself.
pub fn entries() -> impl Iterator<Item = &'static Entry> {
    let held = *held().read().unwrap_or_else(|e| e.into_inner());
    held.into_iter().flat_map(|h| &h.entries)
}

/// The number of the list that is here, 0 for none.
pub fn number() -> u64 {
    held().read().unwrap_or_else(|e| e.into_inner()).map_or(0, |h| h.number)
}

fn latest_url(site: &Site) -> String {
    format!("https://raw.githubusercontent.com/{}/main/packs/lists/latest.toml", site.repo)
}

fn list_url(site: &Site, number: u64) -> String {
    format!("https://github.com/{}/releases/download/packs-{number}/languages.json", site.repo)
}

/// Asks which list is the newest, and fetches it where that is another than the one that is here. Whether it was. What
/// is here stays as it is until the whole new one is checked.
///
/// Another program may have fetched it meanwhile: then it is new to this one all the same.
pub fn renew(site: &Site, dir: &Path, get: Get) -> Result<bool> {
    let before = number();
    reload();
    // Known from the small file alone: a list that was lost is no reason to take an older one.
    let had = std::fs::read(dir.join(LATEST)).ok().and_then(|text| Latest::read(&text, site, 0).ok());
    let had = had.map_or(0, |latest| latest.number);
    let url = latest_url(site);
    let text =
        get(&url)?.with_context(|| format!("{url} is not there")).context(source::What::Gone.of(&url))?;
    let other = |url: &str| source::What::OtherBytes.of(url);
    let latest = Latest::read(&text, site, had).with_context(|| url.clone()).context(other(&url))?;
    if latest.number == number() {
        return Ok(number() != before);
    }
    let url = list_url(site, latest.number);
    let list = source::pinned(get, &url, &latest.sha256)?;
    read_list(&list, &site.repo, latest.number).with_context(|| url.clone())?;
    keep(dir, latest.number, &text, &list)?;
    reload();
    match number() {
        now if now >= latest.number => Ok(true),
        now => bail!("list {} was fetched and list {now} is read", latest.number),
    }
}

/// The list beside the one before, then the small file that names it: a stop in between leaves the one before.
fn keep(dir: &Path, number: u64, latest: &[u8], list: &[u8]) -> Result<()> {
    let file = list_file(number);
    crate::remote::write_private(&dir.join(&file), std::str::from_utf8(list)?)?;
    crate::remote::write_private(&dir.join(LATEST), std::str::from_utf8(latest)?)?;
    for old in std::fs::read_dir(dir)?.flatten() {
        let name = old.file_name().to_string_lossy().into_owned();
        if name.starts_with("list-") && name.ends_with(".json") && name != file {
            let _ = std::fs::remove_file(old.path());
        }
    }
    Ok(())
}
