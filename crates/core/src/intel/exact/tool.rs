//! Which tools there are, and the folder of one: fetched as its makers publish it, held to the hashes of `servers.toml`
//! when it comes and again, all of it, before it is run.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::mine::Mine;
use super::session::{Leash, Over};
use super::setup::{Env, Needs};
use crate::intel::pack_source::{self as source, Get};

/// The most a tool may open into. Java's opens into 322 MB.
const MOST_OPENED: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    /// What every tool that runs as the person has in its environment too, unless its own row says otherwise.
    #[serde(default)]
    as_person: BTreeMap<String, String>,
    server: Vec<Server>,
}

/// One tool. The fields are described in `servers.toml`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    pub name: String,
    pub title: String,
    pub version: String,
    pub licence: String,
    pub languages: BTreeMap<String, String>,
    #[serde(default)]
    pub also: BTreeMap<String, String>,
    #[serde(default)]
    pub libraries: Vec<String>,
    #[serde(default)]
    pub told: Vec<String>,
    #[serde(default)]
    pub from_disk: bool,
    /// In its folder.
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub init: Option<String>,
    #[serde(default)]
    pub settings: Option<String>,
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    #[serde(default)]
    pub leaves: Vec<String>,
    #[serde(default)]
    pub as_person: bool,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub theirs: BTreeMap<String, Theirs>,
    #[serde(default)]
    pub needs: Option<Needs>,
    #[serde(default)]
    pub build: Option<Build>,
    #[serde(default)]
    pub measured: bool,
    pub most_memory_mb: u64,
    #[serde(default)]
    pub slowest_secs: Option<u64>,
    /// How long it may be quiet between two parts of its work, where that is more than usual.
    #[serde(default)]
    pub settles_secs: Option<u64>,
    #[serde(default)]
    pub reads: Option<Reads>,
    /// What it says where it does not know the whole project.
    #[serde(default)]
    pub complains: Vec<Complaint>,
    #[serde(default)]
    pub parts: Vec<Part>,
    pub fetch: BTreeMap<String, Fetch>,
    #[serde(default)]
    pub own: BTreeMap<String, Own>,
    /// Whose row it is, where that is the person's and no part of this app.
    #[serde(skip)]
    pub mine: Option<Mine>,
    /// It is a program that the person may have, of the public list (`listed`).
    #[serde(skip)]
    pub listed: bool,
}

/// A folder that a variable of the person's names, and what stands for it where there is none.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theirs {
    pub var: String,
    pub or: String,
}

/// How a program of the person's is started that a row of this app holds for as well.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Own {
    pub other: bool,
    pub args: Option<Vec<String>>,
    pub init: Option<String>,
    pub settings: Option<String>,
}

/// How its program is made of what was fetched, with the toolchain it `needs`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Build {
    pub from: String,
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// How the text is read of a library whose address is no file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reads {
    pub method: String,
    pub address: String,
    pub ending: String,
}

/// `says`: a pattern in what it says to a person. `means`: that in a sentence without its full stop, with what the
/// pattern found as `{}`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Complaint {
    pub says: String,
    pub means: String,
}

/// What it is made of on one system.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fetch {
    /// Of all that is in its folder (`hash_of`).
    pub sha256: String,
    #[serde(default)]
    pub words: BTreeMap<String, String>,
    #[serde(default)]
    pub parts: Vec<Part>,
}

/// A package of its makers.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub url: String,
    pub sha256: String,
    pub bytes: u64,
    /// The folder it opens into, or the file it is.
    #[serde(default)]
    pub into: String,
    /// It is a file, and no archive.
    #[serde(default)]
    pub plain: bool,
    /// The kind of archive, where it is no `tar.gz`.
    #[serde(default)]
    pub archive: Archive,
    /// How many folders all of it is in, which are left out.
    #[serde(default = "one")]
    pub outer: usize,
    /// The one folder in it that is wanted, which is left out too.
    #[serde(default)]
    pub under: String,
    /// The files that are wanted of it, where not all are.
    #[serde(default)]
    pub only: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Archive {
    #[default]
    TarGz,
    Zip,
    /// One file, which `into` names.
    Gz,
}

fn one() -> usize {
    1
}

/// The tools this app knows, each with a program for this system.
pub fn servers() -> &'static [Server] {
    static ALL: OnceLock<Vec<Server>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = read_servers(include_str!("servers.toml")).unwrap_or_else(|e| {
            tracing::error!(target: "murdock::intel", "servers.toml: {e:#}");
            Vec::new()
        });
        all.retain(|s| s.fetched().is_some());
        all
    })
}

/// Has a person's own tool told what every tool is told that runs as the person: to install no version by itself. Here that
/// stands over the row.
pub(super) fn never_installs(server: &mut Server) {
    let ours: Option<File> = toml::from_str(include_str!("servers.toml")).ok();
    let told = ours.map(|file| file.as_person).unwrap_or_default();
    if let Some(needs) = &mut server.needs {
        needs.env.extend(told.clone());
    }
    server.env.extend(told);
}

/// What a `servers.toml` says.
pub fn read_servers(text: &str) -> Result<Vec<Server>> {
    let file: File = toml::from_str(text)?;
    let mut all = file.server;
    for server in all.iter_mut().filter(|server| server.as_person) {
        let needs = server.needs.as_mut().map(|needs| &mut needs.env);
        let build = server.build.as_mut().map(|build| &mut build.env);
        for env in [Some(&mut server.env), needs, build].into_iter().flatten() {
            for (name, is) in &file.as_person {
                env.entry(name.clone()).or_insert_with(|| is.clone());
            }
        }
    }
    Ok(all)
}

impl Server {
    /// One that is started as `program` and told nothing.
    pub(super) fn nothing(program: &str) -> Server {
        Server {
            name: String::new(),
            title: String::new(),
            version: String::new(),
            licence: String::new(),
            languages: BTreeMap::new(),
            also: BTreeMap::new(),
            libraries: Vec::new(),
            told: Vec::new(),
            from_disk: false,
            program: program.to_string(),
            args: Vec::new(),
            init: None,
            settings: None,
            files: BTreeMap::new(),
            leaves: Vec::new(),
            as_person: false,
            env: BTreeMap::new(),
            theirs: BTreeMap::new(),
            needs: None,
            build: None,
            measured: false,
            most_memory_mb: 0,
            slowest_secs: None,
            settles_secs: None,
            reads: None,
            complains: Vec::new(),
            parts: Vec::new(),
            fetch: BTreeMap::new(),
            own: BTreeMap::new(),
            mine: None,
            listed: false,
        }
    }

    pub fn fetched(&self) -> Option<&Fetch> {
        let own = self.fetch.get(&format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH));
        own.or_else(|| self.fetch.get("any"))
    }

    /// It is a program of the person's own, and nothing of it is fetched.
    pub fn is_theirs(&self) -> bool {
        self.listed || self.mine.is_some() && self.fetch.is_empty()
    }

    /// Its folder in `tools`.
    pub fn folder(&self, tools: &Path) -> PathBuf {
        match &self.mine {
            // Every row that fetches the same has the same.
            Some(mine) => tools.join(format!("own-{}-{}", mine.language, self.version)),
            None => tools.join(format!("{}-{}", self.name, self.version)),
        }
    }

    /// Where the hash is kept of one that was built here.
    pub(super) fn built(&self, tools: &Path) -> PathBuf {
        tools.join(format!("{}-{}.built", self.name, self.version))
    }

    /// What is fetched of it, in millions of bytes.
    pub fn megabytes(&self) -> u64 {
        let own = self.fetched().map(|f| f.parts.as_slice()).unwrap_or_default();
        self.parts.iter().chain(own).map(|p| p.bytes).sum::<u64>().div_ceil(1_000_000)
    }

    /// Whether it is in `tools`. What it is, is asked before it is run.
    pub fn is_here(&self, tools: &Path) -> bool {
        self.is_theirs() || self.folder(tools).join(&self.program).is_file()
    }

    /// Its folder, all of which is what this app knows.
    pub fn checked(&self, tools: &Path) -> Result<PathBuf> {
        if self.is_theirs() {
            return Ok(self.folder(tools));
        }
        let fetch = self.fetched().context("it is not made for this system")?;
        let folder = self.folder(tools);
        for left in &self.leaves {
            let _ = remove_all(&folder.join(left));
        }
        let known = match self.build {
            Some(_) => std::fs::read_to_string(self.built(tools)).context("it was not built")?,
            None => fetch.sha256.clone(),
        };
        let is_known = hash_of(&folder).map(|hash| hash == known);
        let mut was = was_known();
        match is_known {
            Ok(true) => _ = was.insert(folder.clone()),
            _ => _ = was.remove(&folder),
        }
        ensure!(is_known?, "it is not the one this app knows any more");
        Ok(folder)
    }

    /// The same, as this process found it the last time it looked: reading a third of a gigabyte takes a while.
    pub fn was_checked(&self, tools: &Path) -> bool {
        self.is_here(tools) && was_known().contains(&self.folder(tools))
    }

    /// What its lock and what is half unpacked are called: one name for all of the person's own, whose rows come and go.
    pub(super) fn held_as(&self) -> &str {
        if self.mine.is_some() { "own" } else { &self.name }
    }

    /// Fetches it into `tools`. What does not hash to its pins is thrown away. One that is built needs `with`.
    pub fn bring(&self, tools: &Path, get: Get, with: Option<&With>) -> Result<()> {
        let fetch = self.fetched().context("it is not made for this system")?;
        std::fs::create_dir_all(tools).with_context(|| tools.display().to_string())?;
        let _alone = alone_in(tools, self.held_as(), true)?;
        let mut new = tempfile_in(tools, self.held_as())?;
        let mut left = MOST_OPENED;
        let mut put = |part: &Part| -> Result<()> {
            let bytes = match self.mine {
                Some(_) => source::pinned_by_a_row(get, &part.url, &part.sha256)?,
                None => source::pinned(get, &part.url, &part.sha256)?,
            };
            let into = new.0.join(&part.into);
            if part.plain {
                return std::fs::write(&into, &bytes).with_context(|| into.display().to_string());
            }
            unpack(&bytes, part, &into, &mut left)
        };
        let put = self.parts.iter().chain(&fetch.parts).try_for_each(&mut put);
        let done = put.and_then(|()| {
            let mut built = None;
            if let Some(build) = &self.build {
                ensure!(hash_of(&new.0)? == fetch.sha256, "what is in it is not what this app knows");
                let with = with.context("the toolchain it is built with is not here")?;
                let made = tempfile_in(tools, self.held_as())?;
                self.make(build, &new.0, &made.0, with)?;
                built = Some(hash_of(&made.0)?);
                new = made;
            }
            let program = new.0.join(&self.program);
            let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
            std::fs::set_permissions(&program, mode).context("its program is not in it")?;
            if built.is_none() {
                let is = hash_of(&new.0)?;
                let whose = if self.mine.is_some() { "its row says" } else { "this app knows" };
                ensure!(is == fetch.sha256, "what is in it is not what {whose}: its sha256 is {is}");
            }
            let to = self.folder(tools);
            if to.exists() {
                remove_all(&to).with_context(|| to.display().to_string())?;
            }
            if let Some(built) = built {
                crate::remote::write_private(&self.built(tools), &built)?;
            }
            std::fs::rename(&new.0, &to).with_context(|| to.display().to_string())?;
            was_known().insert(to);
            Ok(())
        });
        done.with_context(|| format!("{} {}", self.title, self.version))
    }

    /// Builds what is in `from` into `to`. All that the toolchain fetches and keeps for it is in `from`, and goes with it.
    fn make(&self, build: &Build, from: &Path, to: &Path, with: &With) -> Result<()> {
        let word = |text: &str| {
            let program = to.join(&self.program);
            text.replace("{program}", &program.to_string_lossy())
                .replace("{tmp}", &from.join("tmp").to_string_lossy())
        };
        std::fs::create_dir_all(from.join("tmp"))?;
        let said = from.join("said");
        let mut cmd = Command::new(&with.toolchain);
        cmd.args(build.args.iter().map(|a| word(a)))
            .current_dir(from.join(&build.from))
            .env_clear()
            .envs(&with.env)
            .envs(build.env.iter().map(|(name, value)| (name, word(value))))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&said)?);
        let may = with.may.clone();
        let done = Leash::new(Box::new(move || may())).run(cmd, with.limit);
        let said = std::fs::read(&said).unwrap_or_default();
        let said = String::from_utf8_lossy(&said);
        let last = said.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("it says nothing");
        let last = crate::text::without_secrets(last);
        match done {
            Ok(well) => ensure!(well, "it could not be built: {last}"),
            Err(Over::Stopped) => bail!("the building of it was stopped"),
            Err(Over::Late) => {
                bail!("the building of it took more than {} minutes", with.limit.as_secs() / 60)
            }
            Err(Over::Ended(why) | Over::Lacks(why)) => bail!("it could not be built: {why}"),
            Err(Over::TooBig) => bail!("the building of it took too much memory"),
        }
        Ok(())
    }
}

/// A toolchain of the person's, and their environment.
pub struct With {
    pub toolchain: PathBuf,
    pub env: Env,
    /// Whether it is still wanted. What builds ends soon after it is not.
    pub may: Arc<dyn Fn() -> bool + Send + Sync>,
    /// How long it may build.
    pub limit: Duration,
}

/// The folders that were what this app knows.
fn was_known() -> MutexGuard<'static, BTreeSet<PathBuf>> {
    static KNOWN: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    KNOWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Takes a folder away with all that is in it, also where nobody may write in it, as Go makes the ones it fetches. What
/// a link leads to stays as it is.
pub(in crate::intel) fn remove_all(folder: &Path) -> std::io::Result<()> {
    if std::fs::remove_dir_all(folder).is_err() {
        use std::os::unix::fs::PermissionsExt as _;
        let mut left = vec![folder.to_path_buf()];
        while let Some(at) = left.pop() {
            if std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_dir()) {
                let _ = std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o700));
                left.extend(std::fs::read_dir(&at).into_iter().flatten().flatten().map(|e| e.path()));
            }
        }
    }
    match std::fs::remove_dir_all(folder) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// A folder that goes when it was not renamed.
struct New(PathBuf);

impl Drop for New {
    fn drop(&mut self) {
        let _ = remove_all(&self.0);
    }
}

/// Opens the file at `path` to lock it. What it has stays, and one that is a link is refused: it may lead to a file of the person's.
pub(in crate::intel) fn lock_at(path: &Path) -> Result<std::fs::File> {
    let mut how = std::fs::File::options();
    how.write(true).create(true).truncate(false);
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut how, libc::O_NOFOLLOW);
    how.open(path).with_context(|| path.display().to_string())
}

/// What one that was killed while it unpacked or built a tool left of it.
fn left(tools: &Path, name: &str) -> impl Iterator<Item = PathBuf> {
    let its = format!(".{name}-");
    let all = std::fs::read_dir(tools).into_iter().flatten().flatten();
    all.filter(move |part| part.file_name().to_string_lossy().starts_with(&its)).map(|part| part.path())
}

pub(super) fn has_left(tools: &Path, name: &str) -> bool {
    left(tools, name).next().is_some()
}

/// Holds off any other program that unpacks this tool here, so that what is half unpacked is what a killed one left. `waits`: until the other is done.
pub(super) fn alone_in(tools: &Path, name: &str, waits: bool) -> Result<std::fs::File> {
    let path = tools.join(format!(".{name}.lock"));
    let lock = lock_at(&path)?;
    match waits {
        true => lock.lock().with_context(|| path.display().to_string())?,
        false => lock.try_lock().with_context(|| path.display().to_string())?,
    }
    for part in left(tools, name) {
        if let Err(e) = remove_all(&part) {
            tracing::warn!(target: "murdock::intel", "{} stays: {e}", part.display());
        }
    }
    Ok(lock)
}

fn tempfile_in(tools: &Path, name: &str) -> Result<New> {
    let part = New(tools.join(format!(".{name}-{}", uuid::Uuid::new_v4().simple())));
    std::fs::create_dir(&part.0).with_context(|| part.0.display().to_string())?;
    Ok(part)
}

/// The files that are wanted of it. `left` is how much they may still open into.
fn unpack(archive: &[u8], part: &Part, into: &Path, left: &mut u64) -> Result<()> {
    let mut put = |path: PathBuf, size: u64, runs: bool, from: &mut dyn std::io::Read| -> Result<()> {
        let Ok(path) = path.strip_prefix(&part.under) else { return Ok(()) };
        let named = path.components().filter(|c| *c != Component::CurDir);
        let inner: PathBuf = named.skip(part.outer).collect();
        if inner.as_os_str().is_empty() || inner.components().any(|c| !matches!(c, Component::Normal(_))) {
            bail!("the archive has a path that is not in its folder: {}", path.display());
        }
        if !part.only.is_empty() && !part.only.iter().any(|o| Path::new(o) == inner) {
            return Ok(());
        }
        *left = left.checked_sub(size).context("the archive opens into far more than it should")?;
        let to = into.join(&inner);
        std::fs::create_dir_all(to.parent().unwrap_or(into))?;
        let mut open = std::fs::OpenOptions::new();
        open.write(true).create_new(true);
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, if runs { 0o755 } else { 0o644 });
        let mut out = open.open(&to).with_context(|| path.display().to_string())?;
        // No more than it said, whatever it says.
        let wrote = std::io::copy(&mut from.take(size), &mut out).context("the archive does not open")?;
        ensure!(wrote == size, "the archive does not open");
        out.sync_all()?;
        Ok(())
    };
    match part.archive {
        Archive::TarGz => {
            let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
            for entry in tar.entries().context("the archive does not open")? {
                let mut entry = entry.context("the archive does not open")?;
                if entry.header().entry_type().is_file() {
                    let (path, size) = (entry.path()?.into_owned(), entry.size());
                    let runs = entry.header().mode().is_ok_and(|mode| mode & 0o100 != 0);
                    put(path, size, runs, &mut entry)?;
                }
            }
            Ok(())
        }
        Archive::Zip => {
            for file in zipped(archive).context("the archive does not open")? {
                match file.is_deflated {
                    true => {
                        put(file.path, file.size, false, &mut flate2::read::DeflateDecoder::new(file.bytes))?
                    }
                    false => put(file.path, file.size, false, &mut { file.bytes })?,
                }
            }
            Ok(())
        }
        Archive::Gz => {
            std::fs::create_dir_all(into.parent().unwrap_or(into))?;
            let mut from = flate2::read::GzDecoder::new(archive).take(*left + 1);
            let mut out = std::fs::File::create_new(into).with_context(|| into.display().to_string())?;
            let wrote = std::io::copy(&mut from, &mut out).context("the archive does not open")?;
            *left = left.checked_sub(wrote).context("the archive opens into far more than it should")?;
            Ok(out.sync_all()?)
        }
    }
}

/// A file in a zip.
pub(in crate::intel) struct Zipped<'a> {
    pub path: PathBuf,
    pub size: u64,
    pub is_deflated: bool,
    /// Its text is only where it leads.
    pub is_link: bool,
    pub bytes: &'a [u8],
}

/// What the list at the end of a zip names. Only what makers' packages are: no zip64, nothing encrypted.
pub(in crate::intel) fn zipped(zip: &[u8]) -> Option<Vec<Zipped<'_>>> {
    let short = |at: usize| Some(u16::from_le_bytes(zip.get(at..at + 2)?.try_into().ok()?) as usize);
    let long = |at: usize| Some(u32::from_le_bytes(zip.get(at..at + 4)?.try_into().ok()?) as usize);
    // After the end's own 22 bytes comes no more than a comment.
    let last = zip.len().checked_sub(22)?;
    let end = (last.saturating_sub(u16::MAX as usize)..=last)
        .rev()
        .find(|at| zip[*at..].starts_with(b"PK\x05\x06"))?;
    let (many, mut at) = (short(end + 10)?, long(end + 16)?);
    let mut all = Vec::new();
    for _ in 0..many {
        if !zip.get(at..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (flags, how, packed, size) = (short(at + 8)?, short(at + 10)?, long(at + 20)?, long(at + 24)?);
        let (name, extra, comment, local) =
            (short(at + 28)?, short(at + 30)?, short(at + 32)?, long(at + 42)?);
        let path = std::str::from_utf8(zip.get(at + 46..at + 46 + name)?).ok()?;
        // The upper half is what a Unix has as the file's mode.
        let is_link = (long(at + 38)? >> 16) & 0o170_000 == 0o120_000;
        at += 46 + name + extra + comment;
        if path.ends_with('/') {
            continue;
        }
        if flags & 1 != 0 || !matches!(how, 0 | 8) || !zip.get(local..)?.starts_with(b"PK\x03\x04") {
            return None;
        }
        let from = local + 30 + short(local + 26)? + short(local + 28)?;
        let bytes = zip.get(from..from.checked_add(packed)?)?;
        all.push(Zipped { path: path.into(), size: size as u64, is_deflated: how == 8, is_link, bytes });
    }
    Some(all)
}

/// The hash of a line `HASH PATH` for each file in `folder`, in the order of the bytes of their paths. A link is as
/// good as a file that nobody knows.
pub fn hash_of(folder: &Path) -> Result<String> {
    let (mut files, mut folders) = (Vec::new(), vec![folder.to_path_buf()]);
    while let Some(at) = folders.pop() {
        for entry in std::fs::read_dir(&at).with_context(|| at.display().to_string())? {
            let entry = entry?;
            match entry.file_type()?.is_dir() {
                true => folders.push(entry.path()),
                false => files.push(entry.path()),
            }
        }
    }
    let said = |file: &PathBuf| -> Result<(Vec<u8>, String)> {
        let path = file.strip_prefix(folder)?.to_string_lossy().replace('\\', "/");
        let is_file = std::fs::symlink_metadata(file)?.is_file();
        Ok((path.into_bytes(), if is_file { hash(file)? } else { "link".to_string() }))
    };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let some = || -> Result<Vec<_>> {
        let at = || files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        std::iter::from_fn(at).map(said).collect()
    };
    let parts = std::thread::scope(|s| {
        let all: Vec<_> = (0..4).map(|_| crate::work::spawn_scoped(s, "exact-hash", some)).collect();
        all.into_iter().map(|t| t.join().unwrap_or_else(|_| bail!("it was not read"))).collect::<Vec<_>>()
    });
    let mut all = Vec::new();
    for part in parts {
        all.append(&mut part?);
    }
    all.sort();
    let mut hasher = Sha256::new();
    for (path, hash) in all {
        hasher.update(hash);
        hasher.update(b" ");
        hasher.update(path);
        hasher.update(b"\n");
    }
    Ok(crate::text::hex(&hasher.finalize()))
}

fn hash(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path).with_context(|| path.display().to_string())?;
    let (mut hasher, mut part) = (Sha256::new(), vec![0; 256 * 1024]);
    loop {
        match file.read(&mut part).with_context(|| path.display().to_string())? {
            0 => return Ok(crate::text::hex(&hasher.finalize())),
            n => hasher.update(&part[..n]),
        }
    }
}
