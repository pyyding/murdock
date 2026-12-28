//! What every client shares about sending a request: one way to build the agent, one line in the
//! log per request, one percent-encoding.

use std::time::{Duration, Instant};

/// Slow is two seconds: past it a request is logged as a warning, which is the first thing
/// asked about a hang.
pub const SLOW_MS: u128 = 2000;

/// One request's line under `murdock::http`. `status` is `None` when no answer came back at
/// all: a connection refused, a stalled read.
pub fn log(start: Instant, method: &str, url: &str, status: Option<u16>) {
    let ms = start.elapsed().as_millis();
    let status = status.unwrap_or(0);
    if ms >= SLOW_MS {
        tracing::warn!(target: "murdock::http", ms, status, "{method} {url} (slow)");
    } else {
        tracing::debug!(target: "murdock::http", ms, status, "{method} {url}");
    }
}

/// No answer came back: nothing connected, or the read stalled. Kept typed so a caller can tell
/// "the network" from "the host said no".
#[derive(Debug)]
pub struct Transport {
    /// What the host is called in the text.
    pub host: &'static str,
    pub timed_out: bool,
    pub detail: String,
}

impl Transport {
    pub fn of(host: &'static str, e: &ureq::Error) -> Self {
        Self { host, timed_out: matches!(e, ureq::Error::Timeout(_)), detail: e.to_string() }
    }
}

impl std::fmt::Display for Transport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.timed_out {
            true => write!(f, "no answer from {} in time ({})", self.host, self.detail),
            false => write!(f, "could not reach {} ({})", self.host, self.detail),
        }
    }
}

impl std::error::Error for Transport {}

/// An agent that hands every status back as an answer, bounded by `connect` and `total`.
pub fn agent(connect: Duration, total: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(connect))
        .timeout_global(Some(total))
        .build()
        .new_agent()
}

/// Files as `multipart/form-data`, each `(field, file name, bytes)`: the `Content-Type` to send it with, and the body.
pub fn form(files: &[(&str, &str, &[u8])]) -> (String, Vec<u8>) {
    let boundary = format!("murdock{:016x}", form_boundary());
    let mut form = Vec::new();
    for (field, name, bytes) in files {
        let name: String = name.chars().filter(|c| !matches!(c, '"' | '\r' | '\n')).collect();
        form.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        form.extend_from_slice(bytes);
        form.extend_from_slice(b"\r\n");
    }
    form.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), form)
}

fn form_boundary() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos(),
    );
    h.finish()
}

/// Percent-encode a path segment or query value.
pub fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Hosts can answer 401 for a particular action, including approving one's own change.
/// Only a fresh 401 on the account itself confirms a rejected token. Never retry the write.
/// A 403 on the account can just mean a repository token cannot read profiles.
pub fn action_refused(method: &str, status: u16, account_rejected: impl FnOnce() -> bool) -> bool {
    method != "GET" && status == 401 && !account_rejected()
}

/// A definite refusal of the write, without evidence that the token has expired.
#[derive(Debug)]
pub struct ActionRefused(pub String);

impl std::fmt::Display for ActionRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ActionRefused {}
