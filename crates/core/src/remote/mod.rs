pub mod api;
pub mod bring;
pub mod client;
pub mod contract;
pub mod grants;
pub mod http;
pub mod machine;
pub mod phone;
mod routes;
pub mod server;
pub mod tailnet;
pub mod usage;

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

pub(crate) use crate::disk::write_private;

pub fn default_dir() -> Option<PathBuf> {
    crate::brand::machine_dir()
}

pub fn device_names(dir: &Path) -> Result<Vec<String>> {
    let mut names: Vec<String> = machine::Machine::load(dir)?.map(|m| m.name).into_iter().collect();
    for r in client::Remotes::at(dir).list_file()? {
        let host = r.url.split_once("://").map_or(&*r.url, |(_, at)| at);
        let host = host.split(['/', '?', '#']).next().unwrap_or_default();
        let host = host.rsplit('@').next().unwrap_or_default();
        names.push(host.rsplit_once(':').map_or(host, |(host, _)| host).to_string());
        names.push(r.name);
    }
    names.extend(grants::Grants::at(dir).list()?.into_iter().map(|g| g.client_name));
    Ok(names)
}

/// What the JSON file at `path` holds, and None where there is no such file.
fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    serde_json::from_str(&text).map(Some).with_context(|| format!("parse {}", path.display()))
}

pub fn hash(secret: &str) -> String {
    crate::text::sha256(secret)
}

pub(crate) fn secret(prefix: &str) -> String {
    format!("{prefix}{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

#[cfg(test)]
mod tests;

pub fn the_one<T>(
    all: impl IntoIterator<Item = T>,
    asked: &str,
    named: impl Fn(&T) -> (Option<String>, String),
) -> Result<T, (u16, String)> {
    let mut hits = all.into_iter().filter(|x| {
        let (account, plain) = named(x);
        asked == plain || account.is_some_and(|a| asked == format!("{a}:{plain}"))
    });
    match (hits.next(), hits.next()) {
        (Some(x), None) => Ok(x),
        (Some(_), _) => {
            Err((409, format!("{asked} is here from more than one account; say ACCOUNT:{asked}")))
        }
        _ => Err((404, format!("{asked} is not on this machine"))),
    }
}

#[cfg(test)]
mod one_tests {
    #[test]
    fn a_name_on_two_hosts_is_never_guessed() {
        let all = [(Some("gh"), "a/x"), (Some("gl"), "a/x"), (Some("gh"), "a/y"), (None, "/p/.git/x")];
        let one = |asked: &str| {
            super::the_one(all, asked, |(a, n)| (a.map(str::to_string), n.to_string())).map_err(|e| e.0)
        };
        for (account, plain) in all {
            let whole = account.map_or(plain.to_string(), |a| format!("{a}:{plain}"));
            assert_eq!(one(&whole), Ok((account, plain)));
        }
        assert_eq!(one("a/y"), Ok((Some("gh"), "a/y")));
        assert_eq!(one("a/x"), Err(409));
        for none in ["a/z", "gl:a/y", "", ":a/x"] {
            assert_eq!(one(none), Err(404), "{none}");
        }
    }
}
