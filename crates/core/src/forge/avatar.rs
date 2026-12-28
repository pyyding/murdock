use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use anyhow::Context;

const MAX_BYTES: u64 = 2 * 1024 * 1024;

fn known() -> &'static Mutex<HashMap<String, Option<PathBuf>>> {
    static KNOWN: OnceLock<Mutex<HashMap<String, Option<PathBuf>>>> = OnceLock::new();
    KNOWN.get_or_init(Default::default)
}

fn remember(url: &str, path: Option<PathBuf>) {
    known().lock().unwrap_or_else(|e| e.into_inner()).insert(url.to_string(), path);
}

pub fn cached(url: &str) -> Option<PathBuf> {
    if let Some(answer) = known().lock().unwrap_or_else(|e| e.into_inner()).get(url) {
        return answer.clone();
    }
    let path = path(url)?;
    let answer = crate::trace::metadata(&path).is_ok_and(|m| m.is_file()).then_some(path);
    remember(url, answer.clone());
    answer
}

pub fn fetch(urls: impl IntoIterator<Item = String>) -> usize {
    const AT_ONCE: usize = 8;
    let mut seen = HashSet::new();
    let mut missing = Vec::new();
    for url in urls {
        let Some(path) = path(&url) else { continue };
        if !seen.insert(url.clone()) {
            continue;
        }
        if path.is_file() {
            remember(&url, Some(path));
        } else if !super::cache::is_unasked() {
            missing.push((url, path));
        }
    }
    let flow = crate::trace::current();
    let mut got = 0;
    for batch in missing.chunks(AT_ONCE) {
        got += std::thread::scope(|s| {
            let jobs: Vec<_> = batch
                .iter()
                .map(|(url, path)| {
                    let flow = flow.clone();
                    crate::work::spawn_scoped(s, "avatar", move || {
                        let _in = flow.map(crate::trace::attach);
                        (url, path, download(url, path))
                    })
                })
                .collect();
            let mut got = 0;
            for job in jobs {
                let Ok((url, path, done)) = job.join() else { continue };
                match done {
                    Ok(()) => {
                        remember(url, Some(path.clone()));
                        got += 1;
                    }
                    Err(e) => tracing::debug!(target: "murdock::http", "avatar {url} not fetched: {e:#}"),
                }
            }
            got
        });
    }
    got
}

fn download(url: &str, path: &std::path::Path) -> anyhow::Result<()> {
    let start = Instant::now();
    let parent = path.parent().context("no cache directory")?;
    std::fs::create_dir_all(parent)?;
    crate::trace::count_http();
    let mut resp = ureq::get(url).call()?;
    let status = resp.status().as_u16();
    let body = resp.body_mut().with_config().limit(MAX_BYTES).read_to_vec()?;
    let ms = start.elapsed().as_millis();
    crate::trace::http_took(ms);
    tracing::debug!(target: "murdock::http", ms, status, "GET {url} (avatar, {} bytes)", body.len());
    anyhow::ensure!(status == 200, "status {status}");
    anyhow::ensure!(!body.is_empty(), "empty");
    crate::disk::write_whole(path, &body)
}

fn path(url: &str) -> Option<PathBuf> {
    Some(dir()?.join(file_name(url)?))
}

fn file_name(url: &str) -> Option<String> {
    url.starts_with("https://").then(|| format!("{:016x}", crate::text::fnv(url)))
}

fn dir() -> Option<PathBuf> {
    Some(crate::brand::cache_dir()?.join("avatars"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_maps_to_one_file_and_a_different_url_to_another() {
        let a = file_name("https://avatars.example/712020:0000/one-photo/128").unwrap();
        let b = file_name("https://avatars.example/712020:0000/other-photo/128").unwrap();
        assert_ne!(a, b, "a new photograph is a new address, so it is a new file");
        assert_eq!(a, file_name("https://avatars.example/712020:0000/one-photo/128").unwrap());
        assert!(a.len() == 16, "hex of the hash, nothing else");
    }

    #[test]
    fn only_an_https_address_is_cached() {
        assert!(file_name("http://avatars.example/x").is_none(), "a picture is not worth a plain request");
        assert!(file_name("/etc/passwd").is_none());
        assert!(file_name("").is_none());
    }
}
