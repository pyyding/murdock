pub mod crash;
pub mod scrub;

use anyhow::{Context as _, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub use scrub::Scrub;

pub const KEPT_DAYS: u64 = 14;
pub const KEPT: Duration = Duration::from_secs(KEPT_DAYS * 24 * 60 * 60);
pub const MESSAGE: usize = 8000;
const CRASH_MESSAGE_CHARS: usize = 2000;
const THREAD_CHARS: usize = 200;
const OS_CHARS: usize = 100;
pub const LOG: usize = 64 << 10;
const MAX_RETRY_AFTER: Duration = Duration::from_secs(24 * 60 * 60);
const BODY_BYTES: usize = 200 << 10;

#[derive(Debug, Clone)]
pub struct Channel {
    base: String,
    key: String,
}

impl Channel {
    pub fn here() -> Option<Channel> {
        use crate::update::built;
        let given = |name: &str, built: &str| {
            std::env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| built.into())
        };
        Self::new(
            &given(crate::env_var!("REPORTS_URL"), built::REPORTS_URL),
            &given(crate::env_var!("REPORTS_KEY"), built::REPORTS_KEY),
        )
    }

    pub fn new(base: &str, key: &str) -> Option<Channel> {
        let base = base.trim().trim_end_matches('/').to_string();
        let given = crate::update::allowed_url(&format!("{base}/")) && !key.trim().is_empty();
        given.then(|| Channel { base, key: key.trim().into() })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Feedback,
    Crash,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Feedback => "feedback",
            Kind::Crash => "crash",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub id: String,
    pub at: String,
    pub version: String,
    pub commit: String,
    pub platform: String,
    pub os: String,
    pub arch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backtrace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
}

impl Report {
    fn new(version: &str, message: String) -> Report {
        let (version, commit) = version.split_once('+').unwrap_or((version, ""));
        Report {
            id: uuid::Uuid::new_v4().to_string(),
            at: rfc3339(Utc::now()),
            version: version.into(),
            commit: commit.into(),
            platform: std::env::consts::OS.into(),
            os: os_version().chars().take(OS_CHARS).collect(),
            arch: std::env::consts::ARCH.into(),
            email: None,
            message,
            backtrace: None,
            thread: None,
            log: None,
        }
    }

    pub fn feedback(version: &str, message: &str, email: &str, log: Option<&str>, scrub: &Scrub) -> Report {
        let email = email.trim();
        Report {
            email: email_reads(email).then(|| email.into()),
            log: log.map(|l| scrub.clean(l)),
            ..Report::new(version, message.trim().into())
        }
        .fitted(MESSAGE)
    }

    pub fn crash(version: &str, message: &str, thread: &str, backtrace: &str, scrub: &Scrub) -> Report {
        Report {
            backtrace: Some(scrub.clean(backtrace)),
            thread: Some(scrub.clean(thread).chars().take(THREAD_CHARS).collect()),
            ..Report::new(version, scrub.clean(message))
        }
        .fitted(CRASH_MESSAGE_CHARS)
    }

    pub fn of_phone(self, os: &str) -> Report {
        let platform = if os.starts_with("Android") { "android" } else { "ios" };
        let os = os.chars().take(OS_CHARS).collect();
        Report { platform: platform.into(), os, arch: "arm64".into(), ..self }
    }

    fn fitted(mut self, message: usize) -> Report {
        self.message = self.message.chars().take(message).collect();
        self.backtrace = self.backtrace.map(|b| b[..b.floor_char_boundary(LOG)].to_string());
        let mut log = LOG;
        loop {
            self.log = self.log.map(|l| last(&l, log).to_string());
            if log == 0 || self.body().len() <= BODY_BYTES {
                return self;
            }
            log /= 2;
        }
    }

    pub fn body(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn shown(&self) -> String {
        let body = serde_json::to_value(self).unwrap_or_default();
        let fields: Vec<(&String, &str)> = body
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k, v.as_str()?)))
            .filter(|(_, v)| !v.is_empty())
            .collect();
        let long = |v: &str| v.contains('\n') || v.chars().count() > 60;
        let short = fields.iter().filter(|(_, v)| !long(v)).map(|(k, v)| format!("{k:<10}{v}\n"));
        let blocks = fields.iter().filter(|(_, v)| long(v)).map(|(k, v)| format!("\n{k}\n{v}\n"));
        short.chain(blocks).collect::<String>().trim_end().to_string()
    }
}

fn rfc3339(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

pub fn email_reads(email: &str) -> bool {
    static SHAPE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"^[^\s@<>"]{1,64}@[^\s@<>"]{1,185}\.[^\s@<>".]{2,63}$"#).expect("a shape")
    });
    SHAPE.is_match(email.trim())
}

pub fn last(text: &str, bytes: usize) -> &str {
    if text.len() <= bytes {
        return text;
    }
    let end = &text[text.ceil_char_boundary(text.len() - bytes)..];
    end.split_once('\n').map_or(end, |(_, whole)| whole)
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

#[derive(Debug, Clone)]
pub struct Desk {
    dir: PathBuf,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sent {
    pub sent: usize,
    pub refused: usize,
    pub left: usize,
    pub expired: usize,
    pub wait: Option<Duration>,
}

impl Desk {
    pub fn here() -> Option<Desk> {
        Some(Desk::at(crate::brand::data_dir()?.join("reports")))
    }

    pub fn at(dir: PathBuf) -> Desk {
        Desk { dir }
    }

    fn outbox(&self, kind: Kind, id: &str) -> PathBuf {
        self.dir.join("outbox").join(format!("{}-{id}.json", kind.name()))
    }

    fn waiting(&self) -> PathBuf {
        self.dir.join("crash.json")
    }

    pub fn post(&self, kind: Kind, report: &Report) -> Result<()> {
        crate::disk::write_private(&self.outbox(kind, &report.id), &report.body())?;
        match kind {
            Kind::Feedback => gone(&self.dir.join("shown.json")),
            Kind::Crash => Ok(()),
        }
    }

    pub fn show(&self, report: &Report) -> Result<()> {
        crate::disk::write_private(&self.dir.join("shown.json"), &report.body())
    }

    pub fn shown(&self) -> Option<Report> {
        serde_json::from_slice(&fs::read(self.dir.join("shown.json")).ok()?).ok()
    }

    pub fn crashed(&self, report: &Report) -> Result<()> {
        if self.asks().is_some() {
            return Ok(());
        }
        crate::disk::write_private(&self.waiting(), &report.body())
    }

    pub fn asks(&self) -> Option<Report> {
        serde_json::from_slice(&fs::read(self.waiting()).ok()?).ok()
    }

    pub fn answered(&self, report: &Report, send: bool) -> Result<()> {
        if send {
            self.post(Kind::Crash, report)?;
        }
        match self.asks() {
            Some(other) if other.id != report.id => Ok(()),
            _ => gone(&self.waiting()),
        }
    }

    pub fn forget_crashes(&self) -> Result<()> {
        for file in self.outbox_files() {
            if file.file_name().is_some_and(|n| n.to_string_lossy().starts_with(Kind::Crash.name())) {
                gone(&file)?;
            }
        }
        gone(&self.waiting())
    }

    fn outbox_files(&self) -> Vec<PathBuf> {
        let files = fs::read_dir(self.dir.join("outbox")).into_iter().flatten().flatten().map(|f| f.path());
        let mut files: Vec<PathBuf> = files.filter(|f| f.extension().is_some_and(|e| e == "json")).collect();
        files.sort();
        files
    }

    pub fn send(&self, to: &Channel, now: DateTime<Utc>) -> Sent {
        let mut out = Sent::default();
        for file in self.outbox_files() {
            let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let kind = [Kind::Feedback, Kind::Crash].into_iter().find(|k| name.starts_with(k.name()));
            let Ok(body) = fs::read(&file) else {
                out.left += usize::from(file.exists());
                continue;
            };
            let (Some(kind), Ok(_)) = (kind, serde_json::from_slice::<Report>(&body)) else {
                let _ = fs::remove_file(&file);
                continue;
            };
            if waited_in_outbox(&file, now).is_some_and(|waited| waited > KEPT) {
                tracing::info!(target: "murdock::reports", "{name} was never sent and is too old now");
                out.expired += 1;
                let _ = fs::remove_file(&file);
                continue;
            }
            if out.wait.is_some() {
                out.left += 1;
                continue;
            }
            match hand_over(to, kind, &body) {
                Ok(Answer::Taken) => {
                    out.sent += 1;
                    let _ = fs::remove_file(&file);
                }
                Ok(Answer::Refused(why)) => {
                    tracing::warn!(target: "murdock::reports", "{name} was refused: {why}");
                    out.refused += 1;
                    let _ = fs::remove_file(&file);
                }
                Ok(Answer::Later(wait)) => {
                    out.left += 1;
                    out.wait = wait;
                }
                Err(e) => {
                    tracing::info!(target: "murdock::reports", "{name} waits: {e:#}");
                    out.left += 1;
                    out.wait = Some(Duration::ZERO);
                }
            }
        }
        out
    }
}

enum Answer {
    Taken,
    Refused(String),
    Later(Option<Duration>),
}

fn hand_over(to: &Channel, kind: Kind, body: &[u8]) -> Result<Answer> {
    let url = format!("{}/api/v1/{}", to.base, kind.name());
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .https_only(url.starts_with("https://"))
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .new_agent();
    let start = Instant::now();
    let answer = agent
        .post(&url)
        .header("Authorization", format!("Bearer {}", to.key))
        .header("Content-Type", "application/json")
        .send(body);
    murdock_http::log(start, "POST", &url, answer.as_ref().ok().map(|r| r.status().as_u16()));
    let mut answer = answer.context("no answer")?;
    let status = answer.status().as_u16();
    const BAD_REQUEST: u16 = 400;
    const TOO_LARGE: u16 = 413;
    Ok(match status {
        200..300 => Answer::Taken,
        BAD_REQUEST | TOO_LARGE => Answer::Refused(answer.body_mut().read_to_string().unwrap_or_default()),
        _ => {
            let after = answer.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse().ok());
            tracing::info!(target: "murdock::reports", "the site answered {status}");
            let after = after.map(|s: u64| Duration::from_secs(s).min(MAX_RETRY_AFTER));
            Answer::Later(after.or((status == 429).then_some(Duration::ZERO)))
        }
    })
}

fn waited_in_outbox(file: &Path, now: DateTime<Utc>) -> Option<Duration> {
    let entered: DateTime<Utc> = fs::metadata(file).and_then(|m| m.modified()).ok()?.into();
    (now - entered).to_std().ok()
}

fn gone(file: &Path) -> Result<()> {
    match fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}
