mod fetch;
mod manifest;
mod news;
mod place;

pub use manifest::{FORMAT, File, Manifest, platform};
pub use news::{KEPT, News, bundled, collect, lines};
pub use place::{Off, Shape};

use crate::brand;
use anyhow::{Context as _, Result, bail};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const MAX_ARCHIVE: u64 = 1 << 30;

const MAX_UNPROVEN_STARTS: usize = 2;

pub mod built {
    pub const RELEASE: bool = !env!("BUILT_RELEASE").is_empty();
    pub const VERSION: &str = env!("BUILT_VERSION");
    pub const MANIFEST_URL: &str = env!("BUILT_MANIFEST_URL");
    pub const PUBLIC_KEY: &str = env!("BUILT_PUBLIC_KEY");
    pub const TEAM_ID: &str = env!("BUILT_TEAM_ID");
    pub const REPORTS_URL: &str = env!("BUILT_REPORTS_URL");
    pub const REPORTS_KEY: &str = env!("BUILT_REPORTS_KEY");
}

pub fn allowed_url(url: &str) -> bool {
    if url.starts_with("https://") {
        return true;
    }
    let Some(rest) = url.strip_prefix("http://127.0.0.1") else { return false };
    matches!(rest.as_bytes().first(), Some(b':' | b'/'))
}

#[derive(Debug, Clone)]
pub struct Updater {
    unit: PathBuf,
    shape: Shape,
    running: Version,
    url: String,
    key: String,
    watch: fn(&'static str) -> Result<()>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: Version,
    pub date: String,
    pub news: Vec<News>,
    file: File,
}

impl Offer {
    pub fn sha256(&self) -> &str {
        &self.file.sha256
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Trial {
    from: Version,
    to: Version,
    starts: Vec<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Refused {
    version: Version,
    told: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Start {
    Fine,
    PutBack { program: PathBuf, unit: PathBuf },
}

/// The licences of the work this copy carries. A build from a checkout has none.
pub fn notices() -> Option<PathBuf> {
    Shape::here().notices_beside(&crate::brand::program()?)
}

impl Updater {
    pub fn here() -> Result<Updater, Off> {
        if !built::RELEASE {
            return Err(Off::Dev);
        }
        if built::MANIFEST_URL.is_empty() || built::PUBLIC_KEY.is_empty() {
            return Err(Off::NoChannel);
        }
        let running = built::VERSION.parse().map_err(|_| Off::NoChannel)?;
        Self::at(
            &crate::brand::program().ok_or(Off::NotInstalled)?,
            Shape::here(),
            running,
            built::MANIFEST_URL.into(),
            built::PUBLIC_KEY.into(),
        )
    }

    pub fn at(
        program: &Path,
        shape: Shape,
        running: Version,
        url: String,
        key: String,
    ) -> Result<Updater, Off> {
        Ok(Updater { unit: place::unit(program, shape)?, shape, running, url, key, watch: |_| Ok(()) })
    }

    #[doc(hidden)]
    pub fn watched(mut self, watch: fn(&'static str) -> Result<()>) -> Updater {
        self.watch = watch;
        self
    }

    pub fn unit(&self) -> &Path {
        &self.unit
    }

    pub fn program(&self) -> PathBuf {
        self.shape.program(&self.unit)
    }

    pub fn running(&self) -> &Version {
        &self.running
    }

    fn dir(&self) -> PathBuf {
        self.unit.with_file_name(format!(".{}-update", brand::ID))
    }

    fn slot(&self) -> PathBuf {
        self.dir().join("other").join("copy")
    }

    pub fn installed(&self) -> Option<Version> {
        Some(self.shape.release(&self.unit)?.version)
    }

    fn other(&self) -> Option<Version> {
        Some(self.shape.release(&self.slot())?.version)
    }

    pub fn ready(&self) -> Option<Version> {
        let next = self.other()?;
        (next > self.installed()? && self.refused().is_none_or(|r| r.version != next)).then_some(next)
    }

    pub fn previous(&self) -> Option<Version> {
        let other = self.other()?;
        (other < self.installed()?).then_some(other)
    }

    pub fn look(&self, by_hand: bool) -> Result<Option<Offer>> {
        let manifest = fetch::manifest(&self.url, &self.key)?;
        let installed = self.installed().unwrap_or_else(|| self.running.clone());
        if manifest.version <= installed || manifest.version <= self.running {
            return Ok(None);
        }
        if !by_hand && self.refused().is_some_and(|r| r.version == manifest.version) {
            return Ok(None);
        }
        let Some(file) = manifest.files.get(&platform()) else { return Ok(None) };
        let file = file.clone();
        let news = manifest.news.into_iter().filter(|n| n.version > installed).collect();
        Ok(Some(Offer { version: manifest.version, date: manifest.date, news, file }))
    }

    pub fn prepare(&self, offer: &Offer, mut progress: impl FnMut(u64, u64)) -> Result<()> {
        let _one = self.only("download.lock", Duration::from_secs(1))?;
        if self.installed().is_some_and(|v| v >= offer.version) {
            return Ok(());
        }
        if self.refused().is_some_and(|r| r.version == offer.version) {
            let _alone = self.alone()?;
            remove(&self.dir().join("refused.json"))?;
        }
        if self.other().is_some_and(|v| v == offer.version) {
            return Ok(());
        }
        self.can_trade()?;
        let work = self.dir().join("work");
        remove(&work)?;
        fs::create_dir_all(work.join("opened"))?;
        (self.watch)("fetch")?;
        let archive = work.join("archive");
        let size = offer.file.size;
        fetch::archive(&offer.file, &archive, &mut |got| progress(got, size))?;
        (self.watch)("unpack")?;
        let root = fetch::unpack(&archive, &work.join("opened"))?;
        let release = self.shape.release(&root).context("the archive is not a Murdock release")?;
        if release.version != offer.version {
            bail!("the archive holds {}, not {}", release.version, offer.version);
        }
        let named = work.join("opened").join(self.unit.file_name().context("no name")?);
        if root != named {
            fs::rename(&root, &named)?;
        }
        let works = signed(&named)
            .and_then(|()| fits(&named))
            .and_then(|()| runs(&self.shape.program(&named), &offer.version));
        if let Err(e) = works {
            let _alone = self.alone()?;
            self.write("refused.json", &Refused { version: offer.version.clone(), told: true })?;
            return Err(e);
        }
        sync_all(&work.join("opened"));
        let _alone = self.alone()?;
        if self.installed().is_some_and(|v| v >= offer.version) {
            return remove(&work);
        }
        (self.watch)("clear the slot")?;
        let other = self.dir().join("other");
        remove(&other)?;
        (self.watch)("fill the slot")?;
        fs::create_dir_all(&other)?;
        fs::rename(&named, self.slot())?;
        sync(&self.dir());
        remove(&work)
    }

    pub fn swap(&self) -> Result<Version> {
        let _alone = self.alone()?;
        let next = self.ready().context("no update is ready")?;
        let from = self.installed().context("this copy is not whole")?;
        self.write("trial.json", &Trial { from, to: next.clone(), starts: vec![] })?;
        self.trade()?;
        tracing::info!(target: "murdock::update", "{next} is installed");
        Ok(next)
    }

    pub fn back(&self) -> Result<Version> {
        let _alone = self.alone()?;
        let previous = self.previous().context("there is no earlier version here to go back to")?;
        let version = self.installed().context("this copy is not whole")?;
        self.write("refused.json", &Refused { version, told: true })?;
        self.trade()?;
        remove(&self.dir().join("trial.json"))?;
        Ok(previous)
    }

    pub fn starting(&self, pid: u32, alive: impl Fn(u32) -> bool) -> Result<Start> {
        if !self.dir().join("trial.json").exists() {
            return Ok(Start::Fine);
        }
        let _alone = self.alone()?;
        let Some(mut trial) = self.read::<Trial>("trial.json") else {
            remove(&self.dir().join("trial.json"))?;
            return Ok(Start::Fine);
        };
        if trial.to != self.running || self.installed().as_ref() != Some(&self.running) {
            if self.installed().as_ref() != Some(&trial.to) {
                remove(&self.dir().join("trial.json"))?;
            }
            return Ok(Start::Fine);
        }
        let failed = trial.starts.iter().filter(|p| **p != pid && !alive(**p)).count();
        if failed >= MAX_UNPROVEN_STARTS && self.other().as_ref() == Some(&trial.from) {
            self.write("refused.json", &Refused { version: trial.to.clone(), told: false })?;
            self.trade()?;
            remove(&self.dir().join("trial.json"))?;
            tracing::warn!(target: "murdock::update", "{} did not start twice; {} is back", trial.to, trial.from);
            return Ok(Start::PutBack { program: self.shape.program(&self.unit), unit: self.unit.clone() });
        }
        trial.starts.push(pid);
        self.write("trial.json", &trial)?;
        Ok(Start::Fine)
    }

    pub fn proven(&self) -> Option<Version> {
        let trial = self.read::<Trial>("trial.json")?;
        if trial.to != self.running {
            return None;
        }
        let _alone = self.alone().ok()?;
        remove(&self.dir().join("trial.json")).ok()?;
        Some(trial.from)
    }

    pub fn put_back(&self) -> Option<Version> {
        let refused = self.refused().filter(|r| !r.told)?;
        let _alone = self.alone().ok()?;
        self.write("refused.json", &Refused { version: refused.version.clone(), told: true }).ok()?;
        Some(refused.version)
    }

    fn refused(&self) -> Option<Refused> {
        self.read("refused.json")
    }

    fn read<T: serde::de::DeserializeOwned>(&self, name: &str) -> Option<T> {
        serde_json::from_slice(&fs::read(self.dir().join(name)).ok()?).ok()
    }

    fn write<T: Serialize>(&self, name: &str, value: &T) -> Result<()> {
        (self.watch)("write")?;
        let (to, new) = (self.dir().join(name), self.dir().join(format!("{name}.new")));
        let mut file = fs::File::create(&new).with_context(|| new.display().to_string())?;
        serde_json::to_writer(&mut file, value)?;
        file.sync_all()?;
        fs::rename(&new, &to)?;
        sync(&self.dir());
        Ok(())
    }

    fn alone(&self) -> Result<fs::File> {
        self.only("lock", Duration::from_secs(3))
    }

    fn only(&self, name: &str, patience: Duration) -> Result<fs::File> {
        fs::create_dir_all(self.dir()).with_context(|| self.dir().display().to_string())?;
        let file =
            fs::OpenOptions::new().create(true).truncate(false).write(true).open(self.dir().join(name))?;
        let since = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(fs::TryLockError::WouldBlock) if since.elapsed() < patience => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(fs::TryLockError::WouldBlock) => bail!("another Murdock is updating this copy"),
                Err(fs::TryLockError::Error(e)) => return Err(e.into()),
            }
        }
    }

    fn trade(&self) -> Result<()> {
        (self.watch)("trade")?;
        exchange(&self.unit, &self.slot()).with_context(|| {
            let unit = self.unit.display();
            match cfg!(target_os = "macos") {
                true => format!(
                    "could not replace {unit}: if macOS asked or refused, allow it in System Settings \
                     › Privacy & Security › App Management"
                ),
                false => format!("could not replace {unit}"),
            }
        })?;
        for dir in [self.unit.parent(), self.slot().parent()].into_iter().flatten() {
            sync(dir);
        }
        (self.watch)("traded")
    }

    fn can_trade(&self) -> Result<()> {
        let (a, b) = (self.dir().join("try-a"), self.dir().join("try-b"));
        fs::create_dir_all(&a)?;
        fs::create_dir_all(&b)?;
        let tried = exchange(&a, &b);
        remove(&a)?;
        remove(&b)?;
        tried.context(
            "this disk cannot replace the app in one step; download the new version and install it by hand",
        )
    }
}

fn remove(path: &Path) -> Result<()> {
    let gone = match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(e) => Err(e),
    };
    match gone {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("could not remove {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// Every folder under `dir`, the deepest first, then `dir`.
fn sync_all(dir: &Path) {
    let mut found = vec![dir.to_path_buf()];
    let mut next = 0;
    while let Some(d) = found.get(next).cloned() {
        next += 1;
        for entry in fs::read_dir(&d).into_iter().flatten().flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                found.push(entry.path());
            }
        }
    }
    for d in found.iter().rev() {
        sync(d);
    }
}

fn sync(dir: &Path) {
    if let Ok(d) = fs::File::open(dir) {
        let _ = d.sync_all();
    }
}

fn runs(program: &Path, version: &Version) -> Result<()> {
    let since = Instant::now();
    let mut child = loop {
        let started = Command::new(program)
            .args(["version", "--check"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        match started {
            // ETXTBSY: a process another thread forked holds the file until it execs.
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && since.elapsed().as_secs() < 5 => {
                std::thread::sleep(Duration::from_millis(20));
            }
            started => break started.context("the new version does not start on this machine")?,
        }
    };
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if since.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("the new version hangs on this machine");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut said = String::new();
    if let Some(mut out) = child.stdout.take() {
        std::io::Read::read_to_string(&mut out, &mut said)?;
    }
    let says = said.split_whitespace().nth(1).map(|v| v.split('+').next().unwrap_or(v).to_string());
    if !status.success() || says != Some(version.to_string()) {
        bail!("the new version does not run on this machine");
    }
    Ok(())
}

fn signed(unit: &Path) -> Result<()> {
    if !cfg!(target_os = "macos") || built::TEAM_ID.is_empty() {
        return Ok(());
    }
    let out = Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict", "-R"])
        .arg(format!(
            "=identifier \"{}\" and anchor apple generic and certificate leaf[subject.OU] = \"{}\"",
            brand::BUNDLE_ID,
            built::TEAM_ID
        ))
        .arg(unit)
        .output()
        .context("codesign")?;
    if !out.status.success() {
        bail!("the new version's signature is not right: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

fn fits(unit: &Path) -> Result<()> {
    if !cfg!(target_os = "macos") {
        return Ok(());
    }
    let said = |cmd: &mut Command| -> Result<Vec<u32>> {
        let out = cmd.stdin(Stdio::null()).output()?;
        let text = String::from_utf8_lossy(&out.stdout);
        Ok(text.trim().split('.').map(|n| n.parse().unwrap_or(0)).collect())
    };
    let wants = said(
        Command::new("/usr/bin/plutil")
            .args(["-extract", "LSMinimumSystemVersion", "raw", "-o", "-"])
            .arg(unit.join("Contents/Info.plist")),
    )?;
    let has = said(Command::new("/usr/bin/sw_vers").arg("-productVersion"))?;
    if wants > has {
        let wants = wants.iter().map(u32::to_string).collect::<Vec<_>>().join(".");
        bail!("the new version needs macOS {wants}");
    }
    Ok(())
}

pub fn opens(archive: &Path, platform: &str, version: &Version) -> Result<()> {
    let into = std::env::temp_dir().join(brand::temp_name(&format!("opens-{}", std::process::id())));
    remove(&into)?;
    fs::create_dir_all(&into)?;
    let shape = if platform.starts_with("macos") { Shape::Bundle } else { Shape::Folder };
    let release = fetch::unpack(archive, &into).map(|root| shape.release(&root));
    remove(&into)?;
    let release = release?.context("there is no program and release.json where an installed copy looks")?;
    if release.version != *version {
        bail!("it holds {}", release.version);
    }
    Ok(())
}

fn exchange(a: &Path, b: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt as _;
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes());
    let (a, b) = (c(a)?, c(b)?);
    #[cfg(target_os = "linux")]
    let done = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            a.as_ptr(),
            libc::AT_FDCWD,
            b.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    };
    #[cfg(target_os = "macos")]
    let done = unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) };
    if done == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

pub fn alive(pid: u32) -> bool {
    let Ok(pid) = i32::try_from(pid) else { return false };
    let there = unsafe { libc::kill(pid, 0) } == 0;
    there || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}
