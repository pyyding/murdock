use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::{Context as _, Result};

use crate::brand;

pub const ITEM: &str = "tokens";

type Tokens = BTreeMap<String, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    Keyring,
    File,
    MadeUp,
    Memory,
}

impl std::fmt::Display for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Store::Keyring if cfg!(target_os = "macos") => "the Keychain",
            Store::Keyring => "the Secret Service",
            Store::File => "secrets.toml",
            Store::MadeUp => "a made-up keychain",
            Store::Memory => "memory",
        })
    }
}

pub fn forge_account(connection: &str) -> String {
    format!("connection/{connection}")
}

pub fn tracker_account(connection: &str) -> String {
    format!("connection/{connection}/tracker")
}

enum Kind {
    Keyring,
    File,
    MadeUp(PathBuf),
    Memory(Mutex<Tokens>),
}

impl Kind {
    fn store(&self) -> Store {
        match self {
            Kind::Keyring => Store::Keyring,
            Kind::File => Store::File,
            Kind::MadeUp(_) => Store::MadeUp,
            Kind::Memory(_) => Store::Memory,
        }
    }

    fn load(&self) -> Result<Tokens> {
        let text = match self {
            Kind::Keyring => match entry()?.get_password() {
                Ok(text) => Some(text),
                Err(keyring::Error::NoEntry) => None,
                Err(e) => return Err(e).with_context(|| format!("reading {}", Store::Keyring)),
            },
            Kind::File => return read_file(),
            Kind::MadeUp(dir) => made_up::read(dir)?,
            Kind::Memory(all) => return Ok(all.lock().unwrap_or_else(|e| e.into_inner()).clone()),
        };
        match text {
            Some(text) => serde_json::from_str(&text).with_context(|| format!("parsing the item {ITEM}")),
            None => Ok(Tokens::new()),
        }
    }

    fn save(&self, all: &Tokens) -> Result<()> {
        let text = serde_json::to_string(all)?;
        match self {
            Kind::Keyring if all.is_empty() => match entry()?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(e).with_context(|| format!("removing {ITEM} from {}", Store::Keyring)),
            },
            Kind::Keyring => {
                entry()?.set_password(&text).with_context(|| format!("writing {ITEM} to {}", Store::Keyring))
            }
            Kind::File => write_file(all),
            Kind::MadeUp(dir) if all.is_empty() => made_up::delete(dir),
            Kind::MadeUp(dir) => made_up::write(dir, &text),
            Kind::Memory(held) => {
                *held.lock().unwrap_or_else(|e| e.into_inner()) = all.clone();
                Ok(())
            }
        }
    }
}

fn entry() -> Result<keyring::Entry> {
    keyring::Entry::new(brand::ID, ITEM).context("secret store")
}

#[derive(Default)]
struct Held {
    tokens: Option<Tokens>,
    refused: Option<(String, std::time::Instant)>,
    seen: Seen,
}

#[derive(Debug, Default, PartialEq, Eq)]
enum Seen {
    #[default]
    NotYet,
    NoStamp,
    Stamp(String),
}

impl Seen {
    fn read(path: &Path) -> Self {
        std::fs::read_to_string(path).map_or(Seen::NoStamp, Seen::Stamp)
    }
}

const REFUSAL_LASTS: std::time::Duration = std::time::Duration::from_secs(60);

struct Vault {
    kind: Kind,
    stamp: Option<PathBuf>,
    held: Mutex<Held>,
    refusal_lasts: std::time::Duration,
}

mod lock_order {
    use std::ops::{Deref, DerefMut};
    use std::path::Path;
    use std::sync::MutexGuard;

    use anyhow::Result;

    use super::{Held, Vault};

    pub(super) struct Locked<'a> {
        held: MutexGuard<'a, Held>,
        _stamp_lock: Option<std::fs::File>,
    }

    impl Deref for Locked<'_> {
        type Target = Held;

        fn deref(&self) -> &Held {
            &self.held
        }
    }

    impl DerefMut for Locked<'_> {
        fn deref_mut(&mut self) -> &mut Held {
            &mut self.held
        }
    }

    impl Vault {
        pub(super) fn locked(&self) -> Result<Locked<'_>> {
            let stamp_lock = lock_stamp(self.stamp.as_deref())?;
            Ok(Locked { held: self.hold(), _stamp_lock: stamp_lock })
        }

        pub(super) fn locked_or_held(&self) -> Locked<'_> {
            let stamp_lock = lock_stamp(self.stamp.as_deref()).unwrap_or_else(|e| {
                tracing::warn!(target: "murdock::secrets", "{e:#}");
                None
            });
            Locked { held: self.hold(), _stamp_lock: stamp_lock }
        }
    }

    fn lock_stamp(stamp: Option<&Path>) -> Result<Option<std::fs::File>> {
        stamp.map(crate::disk::lock_beside).transpose()
    }
}

impl Vault {
    fn new(kind: Kind, stamp: Option<PathBuf>) -> Self {
        Vault { kind, stamp, held: Mutex::default(), refusal_lasts: REFUSAL_LASTS }
    }

    fn hold(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn forget_stale(&self, held: &mut Held) {
        if held.refused.as_ref().is_some_and(|(_, at)| at.elapsed() >= self.refusal_lasts) {
            held.refused = None;
        }
        let Some(path) = &self.stamp else { return };
        let now = Seen::read(path);
        let was = std::mem::replace(&mut held.seen, now);
        if was != Seen::NotYet && was != held.seen {
            held.tokens = None;
            held.refused = None;
        }
    }

    fn load(&self, held: &mut Held) -> Result<()> {
        match crate::trace::timed("secret read", || self.kind.load()) {
            Ok(tokens) => {
                held.tokens = Some(tokens);
                held.refused = None;
                Ok(())
            }
            Err(e) => {
                held.tokens = None;
                held.refused = Some((format!("{e:#}"), std::time::Instant::now()));
                Err(e)
            }
        }
    }

    fn get(&self, account: &str) -> Result<Option<String>> {
        let answer = |held: &Held| match (&held.tokens, &held.refused) {
            (Some(all), _) => Some(Ok(all.get(account).cloned())),
            (None, Some((why, _))) => Some(Err(anyhow::anyhow!("{why}"))),
            (None, None) => None,
        };
        {
            let mut held = self.hold();
            self.forget_stale(&mut held);
            if let Some(found) = answer(&held) {
                return found;
            }
        }
        let mut held = self.locked_or_held();
        self.forget_stale(&mut held);
        if let Some(found) = answer(&held) {
            return found;
        }
        self.load(&mut held)?;
        answer(&held).unwrap_or(Ok(None))
    }

    fn put(&self, account: &str, value: Option<&str>) -> Result<()> {
        self.put_all(&[(account.to_string(), value.map(str::to_string))]).map(drop)
    }

    fn put_all(&self, values: &[Kept]) -> Result<Vec<Kept>> {
        let mut held = self.locked()?;
        self.forget_stale(&mut held);
        self.load(&mut held)?;
        let all = held.tokens.get_or_insert_default();
        let before = all.clone();
        for (account, value) in values {
            match value {
                Some(v) => all.insert(account.clone(), v.clone()),
                None => all.remove(account),
            };
        }
        let was = values.iter().map(|(account, _)| (account.clone(), before.get(account).cloned())).collect();
        if *all == before {
            return Ok(was);
        }
        if let Err(e) = self.kind.save(all) {
            held.tokens = None;
            return Err(e);
        }
        self.changed(&mut held);
        Ok(was)
    }

    fn changed(&self, held: &mut Held) {
        let Some(path) = &self.stamp else { return };
        let text = format!(
            "{} {}",
            chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true),
            std::process::id()
        );
        let touch = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(path, &text)
        };
        if let Err(e) = touch() {
            tracing::warn!(target: "murdock::secrets", "touching {}: {e}", path.display());
        }
        held.seen = Seen::Stamp(text);
    }

    fn refused(&self) -> Option<String> {
        let mut held = self.hold();
        self.forget_stale(&mut held);
        held.refused.as_ref().map(|(why, _)| why.clone())
    }

    fn ask_again(&self) {
        self.hold().refused = None;
    }
}

// A Secret Service says an item is missing without unlocking; reading ITEM may ask to, or be refused.
fn keyring_probe() -> Result<()> {
    match keyring::Entry::new(brand::ID, "probe").context("secret store")?.get_password() {
        Ok(_) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

static VAULT: OnceLock<Vault> = OnceLock::new();

fn vault() -> &'static Vault {
    VAULT.get_or_init(|| {
        let asked = std::env::var(format!("{}SECRETS", brand::ENV_PREFIX)).ok();
        let kind = kind_for(brand::whose(), asked.as_deref());
        let stamp = match kind {
            Kind::Memory(_) => None,
            _ => brand::machine_dir().map(|d| d.join("secrets.stamp")),
        };
        Vault::new(kind, stamp)
    })
}

fn kind_for(whose: brand::Whose, asked: Option<&str>) -> Kind {
    match asked {
        Some("file") => return Kind::File,
        Some("keyring") if whose == brand::Whose::Theirs => return Kind::Keyring,
        Some("fake") if whose == brand::Whose::Given => {
            if let Some(dir) = made_up::dir() {
                return Kind::MadeUp(dir);
            }
        }
        _ => {}
    }
    match whose {
        brand::Whose::Theirs => {}
        brand::Whose::Given => return Kind::File,
        brand::Whose::Nobodys => return Kind::Memory(Mutex::default()),
    }
    if cfg!(target_os = "macos") {
        return Kind::Keyring;
    }
    match keyring_probe() {
        Ok(()) => Kind::Keyring,
        Err(e) => {
            tracing::warn!(target: "murdock::secrets", "no secret store ({e:#}); tokens go to {}", file_path().map(|p| p.display().to_string()).unwrap_or_default());
            Kind::File
        }
    }
}

pub fn store() -> Store {
    vault().kind.store()
}

pub fn refused() -> Option<String> {
    VAULT.get()?.refused()
}

pub fn ask_again() {
    if let Some(v) = VAULT.get() {
        v.ask_again();
    }
}

pub fn get(account: &str) -> Result<Option<String>> {
    vault().get(account)
}

pub fn set(account: &str, value: &str) -> Result<Store> {
    vault().put(account, Some(value).filter(|v| !v.is_empty()))?;
    Ok(store())
}

pub fn delete(account: &str) -> Result<()> {
    vault().put(account, None)
}

/// An account and its token, or none.
pub type Kept = (String, Option<String>);

/// All of them in one write, or none of them. Gives back what each was, to put it back.
pub fn set_all(values: &[Kept]) -> Result<Vec<Kept>> {
    vault().put_all(values)
}

pub mod made_up {
    use std::io::Write as _;
    use std::path::{Path, PathBuf};

    use anyhow::{Context as _, Result};

    use super::ITEM;
    use crate::brand;

    pub fn dir() -> Option<PathBuf> {
        brand::config_dir().map(|d| d.join("made-up-keychain"))
    }

    fn item(dir: &Path) -> PathBuf {
        dir.join(format!("{}--{ITEM}", brand::ID))
    }

    fn note(dir: &Path, what: &str) -> Result<()> {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let mut log = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(ASKED))?;
        writeln!(log, "{} {what}", std::process::id())?;
        Ok(())
    }

    const ASKED: &str = "asked.log";

    const DENY: &str = "deny";

    pub fn deny(dir: &Path, refuse: bool) {
        std::fs::create_dir_all(dir).unwrap_or_default();
        match refuse {
            true => std::fs::write(dir.join(DENY), "").unwrap_or_default(),
            false => std::fs::remove_file(dir.join(DENY)).unwrap_or_default(),
        }
    }

    pub(super) fn read(dir: &Path) -> Result<Option<String>> {
        note(dir, "read")?;
        if dir.join(DENY).exists() {
            anyhow::bail!("the person did not allow reading {ITEM}");
        }
        match std::fs::read_to_string(item(dir)) {
            Ok(v) => Ok(Some(v)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn write(dir: &Path, value: &str) -> Result<()> {
        note(dir, "write")?;
        Ok(std::fs::write(item(dir), value)?)
    }

    pub(super) fn delete(dir: &Path) -> Result<()> {
        note(dir, "delete")?;
        match std::fs::remove_file(item(dir)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Asked {
        pub pid: u32,
        pub what: String,
    }

    pub fn asked(dir: &Path) -> Vec<Asked> {
        let text = std::fs::read_to_string(dir.join(ASKED)).unwrap_or_default();
        text.lines()
            .filter_map(|l| {
                let (pid, what) = l.split_once(' ')?;
                Some(Asked { pid: pid.parse().ok()?, what: what.into() })
            })
            .collect()
    }

    pub fn items(dir: &Path) -> Vec<String> {
        let mut all: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n != ASKED && n != DENY)
            .collect();
        all.sort();
        all
    }
}

pub fn file_path() -> Option<PathBuf> {
    brand::config_dir().map(|d| d.join("secrets.toml"))
}

fn read_file() -> Result<BTreeMap<String, String>> {
    let path = file_path().with_context(crate::brand::no_home)?;
    match std::fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).with_context(|| format!("parsing {}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

fn write_file(all: &BTreeMap<String, String>) -> Result<()> {
    let path = file_path().with_context(crate::brand::no_home)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let text = format!(
        "# {}'s tokens, kept here because this machine has no secret store. Never share this file.\n{}",
        brand::NAME,
        toml::to_string(all)?
    );
    write_private(&path, &text)
}

pub(crate) fn write_private(path: &std::path::Path, text: &str) -> Result<()> {
    use std::io::Write as _;
    replace_private(path, |f| f.write_all(text.as_bytes()))
}

fn replace_private(
    path: &std::path::Path,
    fill: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> Result<()> {
    let path = &std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let tmp = path.with_extension("toml.tmp");
    let write = || -> Result<()> {
        let mut open = std::fs::OpenOptions::new();
        open.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        let mut f = open.open(&tmp)?;
        #[cfg(unix)]
        f.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        fill(&mut f)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    };
    write().with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partial_write_never_replaces_the_original() {
        use std::io::Write as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        write_private(&path, "original").unwrap();
        let result = replace_private(&path, |f| {
            f.write_all(b"partial")?;
            Err(std::io::ErrorKind::WriteZero.into())
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
        write_private(&path, "next").unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "next");
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[cfg(unix)]
    #[test]
    fn a_temporary_file_a_crash_left_lends_the_new_file_none_of_its_mode() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secrets.toml");
        let left = dir.path().join("secrets.toml.tmp");
        std::fs::write(&left, "half").unwrap();
        std::fs::set_permissions(&left, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_private(&path, "whole").unwrap();
        assert_eq!(mode(&path), 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_keeps_pointing_where_it_did_and_its_target_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("kept/secrets.toml");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, "old").unwrap();
        let link = dir.path().join("secrets.toml");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        write_private(&link, "new").unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
        assert_eq!(mode(&target), 0o600);
    }

    fn process(dir: &std::path::Path) -> Vault {
        Vault::new(Kind::MadeUp(dir.join("keychain")), Some(dir.join("machine/secrets.stamp")))
    }

    fn asked(dir: &std::path::Path, what: &str) -> usize {
        made_up::asked(&dir.join("keychain")).iter().filter(|a| a.what == what).count()
    }

    const ACCOUNTS: [&str; 5] =
        ["connection/work", "connection/work/tracker", "connection/home", "remote/m1", "remote/m2"];

    #[test]
    fn every_token_is_one_item_and_a_process_reads_it_once() {
        let dir = tempfile::tempdir().unwrap();
        let settings = process(dir.path());
        for (i, account) in ACCOUNTS.iter().enumerate() {
            settings.put(account, Some(&format!("t{i}"))).unwrap();
        }
        assert_eq!(made_up::items(&dir.path().join("keychain")), [format!("{}--{ITEM}", brand::ID)]);
        assert_eq!(asked(dir.path(), "read"), ACCOUNTS.len(), "every save reads the item again first");

        for _ in ["app", "serve", "cli"] {
            let before = asked(dir.path(), "read");
            let started = process(dir.path());
            for _ in 0..3 {
                for (i, account) in ACCOUNTS.iter().enumerate() {
                    assert_eq!(started.get(account).unwrap(), Some(format!("t{i}")));
                }
                assert_eq!(started.get("connection/gone").unwrap(), None);
            }
            assert_eq!(asked(dir.path(), "read") - before, 1, "one read per process");
        }
        assert_eq!(asked(dir.path(), "write"), ACCOUNTS.len());
    }

    #[test]
    fn a_save_keeps_what_another_process_saved_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let (app, settings) = (process(dir.path()), process(dir.path()));
        app.put("connection/work", Some("w")).unwrap();
        settings.put("remote/m1", Some("m")).unwrap();
        app.put("connection/home", Some("h")).unwrap();
        let fresh = process(dir.path());
        for (account, token) in [("connection/work", "w"), ("remote/m1", "m"), ("connection/home", "h")] {
            assert_eq!(fresh.get(account).unwrap().as_deref(), Some(token), "{account}");
        }
    }

    #[test]
    fn a_token_another_process_keeps_in_the_same_clock_tick_is_read_once_more() {
        let dir = tempfile::tempdir().unwrap();
        let (app, settings) = (process(dir.path()), process(dir.path()));
        settings.put("connection/work", Some("old")).unwrap();
        assert_eq!(app.get("connection/work").unwrap().as_deref(), Some("old"));
        let reads = asked(dir.path(), "read");
        settings.put("connection/work", Some("new")).unwrap();
        assert_eq!(asked(dir.path(), "read"), reads + 1, "the save read the item again");
        assert_eq!(app.get("connection/work").unwrap().as_deref(), Some("new"));
        assert_eq!(app.get("connection/work").unwrap().as_deref(), Some("new"));
        assert_eq!(asked(dir.path(), "read"), reads + 2);
    }

    #[test]
    fn a_refusal_is_one_question_until_a_token_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        process(dir.path()).put("connection/work", Some("w")).unwrap();
        let keychain = dir.path().join("keychain");
        made_up::deny(&keychain, true);
        let app = process(dir.path());
        let before = asked(dir.path(), "read");
        for _ in 0..3 {
            for account in ACCOUNTS {
                assert!(app.get(account).is_err(), "{account}");
            }
        }
        assert_eq!(asked(dir.path(), "read") - before, 1, "Deny once, and nothing asks again");
        made_up::deny(&keychain, false);
        app.put("connection/home", Some("h")).unwrap();
        assert_eq!(app.get("connection/work").unwrap().as_deref(), Some("w"));
        assert_eq!(asked(dir.path(), "read") - before, 2);
    }

    #[test]
    fn a_refusal_is_asked_again_after_a_while_or_when_asked_to() {
        let dir = tempfile::tempdir().unwrap();
        process(dir.path()).put("connection/work", Some("w")).unwrap();
        made_up::deny(&dir.path().join("keychain"), true);
        let mut app = process(dir.path());
        let before = asked(dir.path(), "read");
        assert!(app.get("connection/work").is_err());
        assert!(app.refused().is_some_and(|why| why.contains("did not allow")), "Settings says why");
        app.ask_again();
        assert_eq!(app.refused(), None);
        assert!(app.get("connection/work").is_err());
        assert_eq!(asked(dir.path(), "read") - before, 2, "`refresh` asked again");
        app.refusal_lasts = std::time::Duration::ZERO;
        assert!(app.get("connection/work").is_err());
        assert_eq!(asked(dir.path(), "read") - before, 3, "an old refusal is asked again");
        made_up::deny(&dir.path().join("keychain"), false);
        assert_eq!(app.get("connection/work").unwrap().as_deref(), Some("w"));
        assert_eq!(app.refused(), None);
    }

    #[test]
    fn keeping_what_is_kept_or_forgetting_what_is_not_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let p = process(dir.path());
        p.put("connection/work", Some("t")).unwrap();
        p.put("connection/work", Some("t")).unwrap();
        p.put("connection/none", None).unwrap();
        assert_eq!(asked(dir.path(), "write"), 1);
        p.put("connection/work", None).unwrap();
        assert_eq!(asked(dir.path(), "delete"), 1);
        assert!(
            made_up::items(&dir.path().join("keychain")).is_empty(),
            "the last token takes the item along"
        );
        assert_eq!(process(dir.path()).get("connection/work").unwrap(), None);
    }

    #[test]
    fn tests_never_touch_a_real_store() {
        assert_eq!(store(), Store::Memory);
        assert_eq!(set("connection/t", "s").unwrap(), Store::Memory);
        assert_eq!(get("connection/t").unwrap().as_deref(), Some("s"));
        delete("connection/t").unwrap();
        assert_eq!(get("connection/t").unwrap(), None);
        set("connection/e", "s").unwrap();
        set("connection/e", "").unwrap();
        assert_eq!(get("connection/e").unwrap(), None, "an empty token forgets it");
    }

    #[test]
    fn the_accounts_keyring_is_only_for_the_app_in_its_own_home() {
        assert_eq!(kind_for(brand::Whose::Given, None).store(), Store::File);
        assert_eq!(kind_for(brand::Whose::Nobodys, None).store(), Store::Memory);
        assert_eq!(kind_for(brand::Whose::Nobodys, Some("fake")).store(), Store::Memory);
        assert_eq!(kind_for(brand::Whose::Given, Some("keyring")).store(), Store::File);
        assert_eq!(kind_for(brand::Whose::Nobodys, Some("keyring")).store(), Store::Memory);
    }
}
