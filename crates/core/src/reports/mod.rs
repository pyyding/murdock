pub mod crash;
pub mod issue;
pub mod scrub;

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

pub use scrub::Scrub;

const MESSAGE_CHARS: usize = 2000;
const THREAD_CHARS: usize = 200;
const OS_CHARS: usize = 100;
const BACKTRACE_BYTES: usize = 64 << 10;

/// A crash, with what is private taken out already.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub at: String,
    pub version: String,
    pub commit: String,
    pub platform: String,
    pub os: String,
    pub arch: String,
    pub thread: String,
    pub message: String,
    pub backtrace: String,
}

impl Report {
    pub fn crash(version: &str, message: &str, thread: &str, backtrace: &str, scrub: &Scrub) -> Report {
        let (version, commit) = version.split_once('+').unwrap_or((version, ""));
        let backtrace = scrub.clean(backtrace);
        Report {
            at: rfc3339(Utc::now()),
            version: version.into(),
            commit: commit.into(),
            platform: std::env::consts::OS.into(),
            os: os_version().chars().take(OS_CHARS).collect(),
            arch: std::env::consts::ARCH.into(),
            thread: scrub.clean(thread).chars().take(THREAD_CHARS).collect(),
            message: scrub.clean(message).chars().take(MESSAGE_CHARS).collect(),
            backtrace: backtrace[..backtrace.floor_char_boundary(BACKTRACE_BYTES)].into(),
        }
    }

    pub fn shown(&self) -> String {
        let short = [
            ("version", &self.version),
            ("commit", &self.commit),
            ("platform", &self.platform),
            ("os", &self.os),
            ("arch", &self.arch),
            ("at", &self.at),
            ("thread", &self.thread),
        ];
        let short = short.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k:<10}{v}\n"));
        let blocks = [("message", &self.message), ("backtrace", &self.backtrace)];
        let blocks = blocks.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("\n{k}\n{v}\n"));
        short.chain(blocks).collect::<String>().trim_end().to_string()
    }
}

fn rfc3339(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

pub(crate) fn os_version() -> String {
    let read = |path: &str| fs::read_to_string(path).unwrap_or_default();
    let found = if cfg!(target_os = "macos") {
        let plist = read("/System/Library/CoreServices/SystemVersion.plist");
        let after = plist.split("<key>ProductVersion</key>").nth(1).unwrap_or_default();
        after.split("<string>").nth(1).and_then(|v| v.split('<').next()).map(str::to_string)
    } else {
        let release = read("/etc/os-release");
        release.lines().find_map(|l| Some(l.strip_prefix("PRETTY_NAME=")?.trim_matches('"').to_string()))
    };
    found.filter(|v| !v.is_empty()).unwrap_or_else(|| "unknown".into())
}

/// Where a crash waits for the person's answer.
#[derive(Debug, Clone)]
pub struct Desk {
    dir: PathBuf,
}

impl Desk {
    pub fn here() -> Option<Desk> {
        Some(Desk::at(crate::brand::data_dir()?.join("reports")))
    }

    pub fn at(dir: PathBuf) -> Desk {
        Desk { dir }
    }

    fn waiting(&self) -> PathBuf {
        self.dir.join("crash.json")
    }

    /// Two crashes before an answer are one question, about the first.
    pub fn crashed(&self, report: &Report) -> Result<()> {
        if self.asks().is_some() {
            return Ok(());
        }
        crate::disk::write_private(&self.waiting(), &serde_json::to_string_pretty(report)?)
    }

    pub fn asks(&self) -> Option<Report> {
        serde_json::from_slice(&fs::read(self.waiting()).ok()?).ok()
    }

    /// Another window may have answered it, and crashed since: that one still asks.
    pub fn answered(&self, report: &Report) -> Result<()> {
        match self.asks() {
            Some(other) if other != *report => Ok(()),
            _ => self.forget(),
        }
    }

    pub fn forget(&self) -> Result<()> {
        match fs::remove_file(self.waiting()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}
