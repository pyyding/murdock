use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::protocol::Identity;
use super::transport::Transport;
use super::{Adapter, AdapterConfig};
use crate::brand::{CLI, ID, NAME};

pub const EXTENSION_ID: &str = "ladfbmeeghkmdjnfkbfojmlmecmdkood";

/// What a message to the extension is cut into: the browser refuses one over 1 MB.
const PART: usize = 512 * 1024;

pub fn host_name() -> String {
    format!("{}_browser", ID.replace('-', "_"))
}

pub fn socket_path() -> Option<PathBuf> {
    crate::brand::runtime_dir()
        .or_else(crate::brand::system_cache)
        .map(|dir| dir.join(format!("{ID}-browser.sock")))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub connection: String,
    pub account: Identity,
}

fn link_file() -> Option<PathBuf> {
    crate::brand::config_dir().map(|d| d.join("browser.json"))
}

pub fn linked() -> Option<Link> {
    serde_json::from_slice(&std::fs::read(link_file()?).ok()?).ok()
}

pub fn save_link(link: &Link) -> Result<()> {
    let path = link_file().context("no config directory")?;
    std::fs::create_dir_all(path.parent().context("no config directory")?)?;
    std::fs::write(&path, serde_json::to_vec_pretty(link)?)?;
    Ok(())
}

pub fn token_account(email: &str, token: &str) -> Option<String> {
    murdock_bitbucket::Client::new(email, token).user().ok()?.uuid
}

pub(super) const LABEL: &str = "the browser";

fn transport() -> Option<Transport> {
    Some(Transport::Socket(socket_path()?))
}

pub fn adapter() -> Option<Adapter> {
    let link = linked()?;
    Some(Adapter {
        label: LABEL.into(),
        connection: link.connection,
        transport: transport()?,
        expect: Some(link.account),
    })
}

fn unlinked() -> Result<Adapter> {
    Ok(Adapter {
        label: LABEL.into(),
        connection: String::new(),
        transport: transport().context("no runtime directory")?,
        expect: None,
    })
}

pub fn whoami() -> Result<Identity> {
    unlinked()?.whoami()
}

pub fn reload() -> Result<()> {
    unlinked()?.call("reload", json!({}), Duration::from_secs(10)).map(drop)
}

/// The browser adapter's failure `e`, saying what to do where nothing listens.
pub(super) fn not_running(e: anyhow::Error) -> anyhow::Error {
    if super::Refused::kind_of(&e) == super::Kind::Unreachable {
        let says = format!(
            "the browser link is not running: open the browser with the {NAME} extension in it (`{CLI} browser install` sets it up)"
        );
        super::Refused::new(super::Kind::Unreachable, says).into()
    } else {
        e
    }
}

pub fn takes_browser(artifacts: Option<&AdapterConfig>) -> bool {
    artifacts.is_none() || matches!(artifacts, Some(AdapterConfig::Named(n)) if n == "browser")
}

pub struct Installed {
    pub extension: PathBuf,
    pub hosts: Vec<PathBuf>,
}

pub fn extension_dir() -> Option<PathBuf> {
    crate::brand::data_dir().map(|d| d.join("browser-extension"))
}

pub fn install(exe: &Path, from: &Path) -> Result<Installed> {
    let dir = extension_dir().context("no data directory")?;
    std::fs::create_dir_all(&dir)?;
    let fill =
        |s: &str| s.replace("__NAME__", NAME).replace("__CLI__", CLI).replace("__HOST__", &host_name());
    anyhow::ensure!(
        from.join("manifest.json").is_file(),
        "{} has no manifest.json: point it at a checkout of the extension",
        from.display()
    );
    for entry in std::fs::read_dir(from)? {
        let path = entry?.path();
        let Some(name) = path.file_name() else { continue };
        if !path.is_file() {
            continue;
        }
        match std::fs::read_to_string(&path) {
            Ok(text) => std::fs::write(dir.join(name), fill(&text))?,
            Err(_) => drop(std::fs::copy(&path, dir.join(name))?),
        }
    }
    let manifest = serde_json::to_vec_pretty(&json!({
        "name": host_name(),
        "description": format!("{NAME} browser link"),
        "path": exe,
        "type": "stdio",
        "allowed_origins": [format!("chrome-extension://{EXTENSION_ID}/")],
    }))?;
    let mut hosts = Vec::new();
    for browser in browser_dirs() {
        if !browser.is_dir() {
            continue;
        }
        let d = browser.join("NativeMessagingHosts");
        std::fs::create_dir_all(&d)?;
        let file = d.join(format!("{}.json", host_name()));
        std::fs::write(&file, &manifest)?;
        hosts.push(file);
    }
    Ok(Installed { extension: dir, hosts })
}

fn browser_dirs() -> Vec<PathBuf> {
    let names: &[&str] = if cfg!(target_os = "macos") {
        &[
            "Google/Chrome",
            "Google/Chrome Beta",
            "Chromium",
            "net.imput.helium",
            "BraveSoftware/Brave-Browser",
            "Arc/User Data",
        ]
    } else {
        &[
            "google-chrome",
            "google-chrome-beta",
            "google-chrome-unstable",
            "chromium",
            "net.imput.helium",
            "BraveSoftware/Brave-Browser",
        ]
    };
    let base = if cfg!(target_os = "macos") {
        crate::brand::home().map(|h| h.join("Library/Application Support"))
    } else {
        crate::brand::system_config()
    };
    base.map(|b| names.iter().map(|n| b.join(n)).collect()).unwrap_or_default()
}

static OWNER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn run_host() -> Result<()> {
    use std::os::unix::net::{UnixListener, UnixStream};

    let path = socket_path().context("no runtime directory")?;
    let waiting: Arc<Mutex<HashMap<u64, mpsc::Sender<Value>>>> = Arc::default();
    let out = Arc::new(Mutex::new(std::io::stdout()));

    {
        let waiting = waiting.clone();
        let path = path.clone();
        crate::work::spawn("browser", move || {
            let mut stdin = std::io::stdin().lock();
            loop {
                let mut len = [0u8; 4];
                if stdin.read_exact(&mut len).is_err() {
                    break;
                }
                let mut buf = vec![0u8; u32::from_ne_bytes(len) as usize];
                if stdin.read_exact(&mut buf).is_err() {
                    break;
                }
                let Ok(v) = serde_json::from_slice::<Value>(&buf) else { continue };
                let Some(id) = v.get("id").and_then(Value::as_u64) else { continue };
                if let Some(tx) = waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) {
                    let _ = tx.send(v);
                }
            }
            if OWNER.load(std::sync::atomic::Ordering::SeqCst) {
                let _ = std::fs::remove_file(&path);
            }
            std::process::exit(0);
        });
    }

    if path.exists() {
        if UnixStream::connect(&path).is_ok() {
            tracing::info!(target: "murdock::browser", "another browser holds the link");
            loop {
                std::thread::park();
            }
        }
        let _ = std::fs::remove_file(&path);
    }
    let listener = UnixListener::bind(&path).with_context(|| format!("binding {}", path.display()))?;
    OWNER.store(true, std::sync::atomic::Ordering::SeqCst);
    tracing::info!(target: "murdock::browser", "browser link listening at {}", path.display());
    let next = Arc::new(std::sync::atomic::AtomicU64::new(1));
    for stream in listener.incoming().flatten() {
        let (waiting, out, next) = (waiting.clone(), out.clone(), next.clone());
        crate::work::spawn("browser", move || {
            let mut line = String::new();
            let mut reader = BufReader::new((&stream).take(64 * 1024 * 1024));
            if reader.read_line(&mut line).is_err() {
                return;
            }
            let id = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let (tx, rx) = mpsc::channel();
            waiting.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tx);
            let text = line.trim_end();
            let answer = match send(&out, id, text) {
                Err(e) => json!({"ok": false, "error": format!("the browser link failed: {e}")}),
                Ok(()) => rx
                    .recv_timeout(Duration::from_secs(150))
                    .unwrap_or_else(|_| json!({"ok": false, "error": "the browser did not answer"})),
            };
            waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            let mut w = &stream;
            let _ = w.write_all(format!("{answer}\n").as_bytes());
        });
    }
    Ok(())
}

fn send(out: &Mutex<std::io::Stdout>, id: u64, text: &str) -> std::io::Result<()> {
    let mut out = out.lock().unwrap_or_else(|e| e.into_inner());
    let mut start = 0;
    loop {
        let mut end = (start + PART).min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let last = end == text.len();
        let msg = serde_json::to_vec(&json!({"id": id, "part": &text[start..end], "last": last}))?;
        out.write_all(&(msg.len() as u32).to_ne_bytes())?;
        out.write_all(&msg)?;
        out.flush()?;
        if last {
            return Ok(());
        }
        start = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_name_is_one_a_browser_takes() {
        assert!(
            host_name().chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.')
        );
    }
}
