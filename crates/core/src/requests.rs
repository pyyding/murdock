use crate::forge::{ProviderKind, registry};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const KEEP_HOURS: u64 = 24 * 7;

/// Without end where the host names no limit.
pub fn hourly_limit(host: ProviderKind) -> usize {
    registry::info(host).hourly_limit.unwrap_or(usize::MAX)
}

type HourFile = BTreeMap<ProviderKind, BTreeMap<String, usize>>;

static MINE: Mutex<(u64, HourFile)> = Mutex::new((0, BTreeMap::new()));

fn dir() -> Option<PathBuf> {
    Some(crate::brand::cache_dir()?.join("requests"))
}

fn this_hour() -> u64 {
    crate::now() / 3600
}

pub fn note(host: ProviderKind, method: &str, url: &str) {
    let hour = this_hour();
    let key = format!("{method} {}", endpoint(url));
    let (file, new_hour) = {
        let mut mine = MINE.lock().unwrap_or_else(|e| e.into_inner());
        let new_hour = mine.0 != hour;
        if new_hour {
            *mine = (hour, BTreeMap::new());
        }
        *mine.1.entry(host).or_default().entry(key).or_default() += 1;
        (mine.1.clone(), new_hour)
    };
    let Some(dir) = dir() else { return };
    if new_hour {
        let _ = std::fs::create_dir_all(&dir);
        prune(&dir, hour);
    }
    if let Ok(text) = serde_json::to_string(&file) {
        let _ = std::fs::write(dir.join(format!("{hour}-{}.json", std::process::id())), text);
    }
    if host == ProviderKind::Bitbucket {
        budget::note(hour, sent(&file, host));
    }
}

fn prune(dir: &std::path::Path, hour: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let old = hour_of(&e.file_name().to_string_lossy()).is_none_or(|h| h + KEEP_HOURS < hour);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn hour_of(name: &str) -> Option<u64> {
    name.split('-').next()?.parse().ok()
}

pub fn endpoint(url: &str) -> String {
    let path = url.split("://").nth(1).map_or(url, |rest| rest.find('/').map_or("/", |i| &rest[i..]));
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let mut out: Vec<String> = Vec::new();
    let mut next: &[&str] = &[];
    for seg in path.split('/').filter(|s| !s.is_empty()) {
        if let Some((name, rest)) = next.split_first() {
            out.push(name.to_string());
            next = rest;
            continue;
        }
        let looks_id = seg.chars().all(|c| c.is_ascii_digit())
            || (seg.len() >= 7 && seg.len() <= 64 && seg.chars().all(|c| c.is_ascii_hexdigit()))
            || seg.starts_with('{');
        out.push(if looks_id { "{id}".to_string() } else { seg.to_string() });
        if matches!(seg, "repositories" | "repos") {
            next = &["{owner}", "{repo}"];
        } else if matches!(seg, "workspaces" | "users" | "orgs") {
            next = &["{owner}"];
        }
    }
    format!("/{}", out.join("/"))
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ledger {
    pub now: u64,
    pub hourly: BTreeMap<ProviderKind, BTreeMap<u64, usize>>,
    pub endpoints: BTreeMap<ProviderKind, Vec<(String, usize)>>,
    pub endpoints_now: BTreeMap<ProviderKind, Vec<(String, usize)>>,
}

impl Ledger {
    pub fn series(&self, host: ProviderKind, hours: u64) -> Vec<(u64, usize)> {
        let by = self.hourly.get(&host);
        (0..hours)
            .rev()
            .map(|back| {
                let h = self.now.saturating_sub(back);
                (h, by.and_then(|b| b.get(&h)).copied().unwrap_or(0))
            })
            .collect()
    }

    pub fn this_hour(&self, host: ProviderKind) -> usize {
        self.hourly.get(&host).and_then(|b| b.get(&self.now)).copied().unwrap_or(0)
    }

    pub fn peak(&self, host: ProviderKind) -> Option<(u64, usize)> {
        self.hourly.get(&host)?.iter().max_by_key(|(h, n)| (**n, **h)).map(|(h, n)| (*h, *n))
    }

    pub fn total(&self, host: ProviderKind) -> usize {
        self.hourly.get(&host).map_or(0, |b| b.values().sum())
    }

    pub fn is_empty(&self) -> bool {
        self.hourly.values().all(|b| b.is_empty())
    }
}

pub fn bitbucket_this_hour() -> usize {
    let hour = this_hour();
    let mine = {
        let mine = MINE.lock().unwrap_or_else(|e| e.into_inner());
        if mine.0 == hour { sent(&mine.1, ProviderKind::Bitbucket) } else { 0 }
    };
    budget::shared(hour).unwrap_or(0).max(mine)
}

fn sent(file: &HourFile, host: ProviderKind) -> usize {
    file.get(&host).map_or(0, |by_endpoint| by_endpoint.values().sum())
}

mod budget {
    use std::path::PathBuf;

    fn dir() -> Option<PathBuf> {
        Some(crate::brand::cache_dir()?.join("http"))
    }

    pub(super) fn note(hour: u64, count: usize) {
        let Some(dir) = dir() else { return };
        if count == 1 {
            let _ = std::fs::create_dir_all(&dir);
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for e in entries.flatten() {
                    let old = super::hour_of(&e.file_name().to_string_lossy()).is_none_or(|h| h + 1 < hour);
                    if old {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
        }
        let _ = std::fs::write(dir.join(format!("{hour}-{}", std::process::id())), count.to_string());
    }

    pub(super) fn shared(hour: u64) -> Option<usize> {
        let entries = std::fs::read_dir(dir()?).ok()?;
        let prefix = format!("{hour}-");
        Some(
            entries
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
                .filter_map(|e| std::fs::read_to_string(e.path()).ok()?.trim().parse::<usize>().ok())
                .sum(),
        )
    }
}

pub fn read() -> Ledger {
    let now = this_hour();
    match dir() {
        Some(dir) => read_in(&dir, now),
        None => Ledger { now, ..Ledger::default() },
    }
}

fn read_in(dir: &Path, now: u64) -> Ledger {
    let mut ledger = Ledger { now, ..Ledger::default() };
    let Ok(entries) = std::fs::read_dir(dir) else { return ledger };
    let mut week: BTreeMap<ProviderKind, BTreeMap<String, usize>> = BTreeMap::new();
    let mut hour_now: BTreeMap<ProviderKind, BTreeMap<String, usize>> = BTreeMap::new();
    for e in entries.flatten() {
        let Some(hour) = hour_of(&e.file_name().to_string_lossy()) else { continue };
        if hour + KEEP_HOURS < now {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
        let Ok(file) = serde_json::from_str::<HourFile>(&text) else { continue };
        for (host, by_endpoint) in file {
            for (endpoint, n) in by_endpoint {
                *ledger.hourly.entry(host).or_default().entry(hour).or_default() += n;
                *week.entry(host).or_default().entry(endpoint.clone()).or_default() += n;
                if hour == now {
                    *hour_now.entry(host).or_default().entry(endpoint).or_default() += n;
                }
            }
        }
    }
    let ranked = |m: BTreeMap<ProviderKind, BTreeMap<String, usize>>| {
        m.into_iter()
            .map(|(h, by)| {
                let mut v: Vec<_> = by.into_iter().collect();
                v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                (h, v)
            })
            .collect()
    };
    ledger.endpoints = ranked(week);
    ledger.endpoints_now = ranked(hour_now);
    ledger
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_endpoint_is_its_path_with_what_varies_as_placeholders() {
        assert_eq!(
            endpoint(
                "https://api.bitbucket.org/2.0/repositories/acme/pay/pullrequests/1187/comments?pagelen=50"
            ),
            "/2.0/repositories/{owner}/{repo}/pullrequests/{id}/comments"
        );
        assert_eq!(
            endpoint("https://api.github.com/repos/o/r/commits/0123abcd9/status"),
            "/repos/{owner}/{repo}/commits/{id}/status"
        );
        for commit in ["0123abcd".repeat(5), "0123abcd".repeat(8)] {
            let url = format!("https://api.github.com/repos/o/r/commits/{commit}/status");
            assert_eq!(endpoint(&url), "/repos/{owner}/{repo}/commits/{id}/status");
        }
        assert_eq!(
            endpoint("https://api.bitbucket.org/2.0/workspaces/acme/members"),
            "/2.0/workspaces/{owner}/members"
        );
        assert_eq!(endpoint("https://api.github.com/user"), "/user");
    }

    #[test]
    fn a_series_ends_at_the_current_hour_with_empty_hours_as_zero() {
        let mut l = Ledger { now: 100, ..Ledger::default() };
        l.hourly.entry(ProviderKind::Bitbucket).or_default().insert(99, 7);
        l.hourly.entry(ProviderKind::Bitbucket).or_default().insert(100, 3);
        assert_eq!(l.series(ProviderKind::Bitbucket, 3), vec![(98, 0), (99, 7), (100, 3)]);
        assert_eq!(l.peak(ProviderKind::Bitbucket), Some((99, 7)));
        assert_eq!(l.total(ProviderKind::Bitbucket), 10);
    }

    #[test]
    fn the_ledger_sums_every_process_over_the_week_and_ranks_endpoints_most_first() {
        let dir = tempfile::tempdir().unwrap();
        let now = 1000;
        let file = |pairs: &[(&str, usize)]| {
            let by: BTreeMap<String, usize> = pairs.iter().map(|(e, n)| (e.to_string(), *n)).collect();
            serde_json::to_string(&HourFile::from([(ProviderKind::Bitbucket, by)])).unwrap()
        };
        std::fs::write(dir.path().join(format!("{now}-1.json")), file(&[("GET /a", 1), ("GET /b", 4)]))
            .unwrap();
        std::fs::write(dir.path().join(format!("{now}-2.json")), file(&[("GET /a", 2)])).unwrap();
        std::fs::write(dir.path().join(format!("{}-1.json", now - 1)), file(&[("GET /a", 5)])).unwrap();
        let too_old = now - KEEP_HOURS - 1;
        std::fs::write(dir.path().join(format!("{too_old}-1.json")), file(&[("GET /c", 9)])).unwrap();
        let l = read_in(dir.path(), now);
        assert_eq!(l.this_hour(ProviderKind::Bitbucket), 7);
        assert_eq!(l.total(ProviderKind::Bitbucket), 12);
        assert_eq!(
            l.endpoints[&ProviderKind::Bitbucket],
            [("GET /a".to_string(), 8), ("GET /b".to_string(), 4)]
        );
        assert_eq!(
            l.endpoints_now[&ProviderKind::Bitbucket],
            [("GET /b".to_string(), 4), ("GET /a".to_string(), 3)]
        );
    }
}
