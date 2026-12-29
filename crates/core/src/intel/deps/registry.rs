//! Whether a registry may be asked for a library, and what its address there is.
//!
//! A name is told to no one but the public registry, and by itself only where its lock file says that it is from there.
//! Where a setting of the project or of the person names another place for it, nobody is asked. Where the lock file does
//! not say it, the name may be private with no sign of it, so a person says for which owner's names it may be told. No
//! address of a lock file is asked: it only tells which registry is meant, and the address is made here from the name
//! and the version.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;
use serde_json::Value;

use super::Ctx;
use super::link::Beside;
use super::locate;
use super::lock::{self, Archive, From, Kind, Locked, squeezed};
use super::plain::{self, Text};
use crate::intel::exact::Shell;

/// The public registry of one ecosystem.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registry {
    /// How its addresses begin where a lock file or a setting names it, without `https://` and with no `/` at the end.
    pub public: Vec<String>,
    /// Where an archive is: `{name}`, `{base}` (after the owner), `{version}`, `{file}`, `{tag}` and `{first}` (of a
    /// Python file), `{repository}` and `{commit}`, `{go-escape}`, `{go-version}`.
    /// Without one nothing is fetched, and the rest says which libraries a link may name (`link`).
    #[serde(default)]
    pub address: String,
    /// The only hosts that are asked, also after a redirect.
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub packed: Packed,
    /// The archive in the archive that holds the code: `data.tar.gz`.
    #[serde(default)]
    pub within: Option<String>,
    /// What all of it is in and is left out: `*` for any one folder, or a name with `{name}` and `{version}`.
    #[serde(default)]
    pub outer: Option<String>,
    /// Where in it a library is that is imported as `{package}`. Without any it is all of it.
    #[serde(default)]
    pub inside: Vec<String>,
    /// How names begin that are whoever's who runs the registry, for a lock file that does not say where they are from.
    /// None that others may use for their own: `github.com/` has private ones.
    #[serde(default)]
    pub known: Vec<String>,
    /// The packages whose import name is another: `yaml` is `PyYAML`'s.
    #[serde(default)]
    pub called: std::collections::BTreeMap<String, String>,
    #[serde(default, rename = "setting")]
    pub settings: Vec<Setting>,
    /// How a file says whose it is, as `name`: `package com.acme.orders`. A library of that owner gets no link.
    #[serde(default)]
    pub whose: Option<String>,
    #[serde(default)]
    pub beside: Vec<Beside>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Packed {
    /// `tar.gz`, also under another ending: `.crate`.
    TarGz,
    /// `tar`, as the outer one of `within`.
    Tar,
    Zip,
    /// As the ending of the file says.
    #[default]
    ByName,
}

/// Where a project or a person names another registry.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    /// Files, written as a source's `path`.
    #[serde(default)]
    pub file: Vec<String>,
    /// What stands in them. `address` is a registry's, or several with a `,`, a `|` or a `;` between, `scope` the owner that it
    /// is for, `private` names that are private, with `*` for any part of one, and `other` a place that is asked for
    /// some names, or that there is a sign-in for.
    #[serde(default)]
    pub pattern: Option<String>,
    /// In YAML files, a key and one under each owner in it that holds the address for that owner's names.
    #[serde(default)]
    pub by_owner: Option<(String, String)>,
    /// Variables that hold an address, or, where `private`, such names. They count in a `.env` of the project too.
    #[serde(default)]
    pub env: Vec<String>,
    #[serde(default)]
    pub private: bool,
}

/// Whether the registry may be told a name. Each reason is a sentence without its full stop, and that of `Ask` goes on
/// after an "and".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum May {
    Yes,
    /// Only once a person said so.
    Ask(String),
    No(String),
}

/// What the settings of a project and a person say of one name.
#[derive(Default)]
struct Heard {
    /// They send it elsewhere, or keep it.
    no: Option<String>,
    /// They name another place for something.
    names_another: bool,
    /// One that is there and was not read.
    unread: Option<String>,
}

/// The words in an address that are nobody's name.
pub(super) const NOBODY_S: [&str; 12] =
    ["com", "org", "net", "dev", "io", "github", "gitlab", "bitbucket", "git", "www", "ssh", "go"];

/// Whose name comes before a package's own: `@acme`, `acme`, `github.com/acme`, `go.acme.dev`.
pub(super) fn owner_of(kind: Kind, package: &str) -> Option<&str> {
    let parts = match kind {
        Kind::Npm | Kind::Pnpm | Kind::Yarn if package.starts_with('@') => 1,
        Kind::Composer => 1,
        // A host that is nobody's own has the owner's name after it.
        Kind::Go if package.split('/').count() > 2 => 2,
        Kind::Go => 1,
        _ => return None,
    };
    Some(package.match_indices('/').nth(parts - 1).map_or(package, |(at, _)| &package[..at]))
}

/// Whether two owners are likely the same one: `acme`, `acme-inc` and `acmehq`, and not `vite` and `vitest`.
fn is_likely(a: &str, b: &str) -> bool {
    /// What a company or a project puts behind its name.
    const BEHIND: [&str; 20] = [
        "inc", "hq", "corp", "co", "io", "dev", "labs", "lab", "js", "team", "org", "app", "apps", "tech",
        "group", "ltd", "gmbh", "ab", "oss", "ai",
    ];
    let first =
        |name: &str| squeezed(name.trim_start_matches('@').split(['-', '_', '.']).next().unwrap_or_default());
    let (first_a, first_b) = (first(a), first(b));
    let (a, b) = (squeezed(a), squeezed(b));
    let (short, long) = if a.len() <= b.len() { (&a, &b) } else { (&b, &a) };
    let behind = long.strip_prefix(short.as_str());
    a == b && !a.is_empty()
        || first_a == first_b && first_a.len() >= 3
        || short.len() >= 3 && behind.is_some_and(|rest| BEHIND.contains(&rest))
        || short.len() >= 6 && behind.is_some()
}

/// Whether `owner` has the name of one of `owners` in any of its parts: `github.com/acme`, `go.acme.dev`.
pub(super) fn is_own(owner: &str, owners: &[String]) -> bool {
    let parts = owner.split(['/', '.']).filter(|part| !NOBODY_S.contains(part));
    let mut parts = parts.chain(Some(owner).filter(|owner| !owner.contains('/')));
    parts.any(|part| owners.iter().any(|own| is_likely(own, part)))
}

/// The host and what follows, with no sign-in, no port of https and nothing after `?`.
fn bare(address: &str) -> String {
    let rest = address.trim().trim_matches(['"', '\'']);
    let rest = rest.split_once("://").map_or(rest, |(_, rest)| rest).trim_start_matches("//");
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.rsplit('@').next().unwrap_or(host).to_lowercase();
    let host = host.strip_suffix(":443").unwrap_or(&host).to_string();
    let path = path.trim_end_matches('/');
    if path.is_empty() { host } else { format!("{host}/{path}") }
}

/// Only the host, which is all of an address that is ever said to a person: the rest may hold a password.
fn host(address: &str) -> String {
    let bare = bare(address);
    let host = bare.split('/').next().unwrap_or_default();
    let is_one =
        !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
    if is_one { host.to_string() } else { "another registry".to_string() }
}

/// Whether `package` is one of `private`: `github.com/acme/*, go.acme.dev`. A `*` is any part of one word of the path, and
/// what lies under a private name is private too.
fn is_listed(package: &str, private: &str) -> bool {
    let words: Vec<&str> = package.split('/').collect();
    private.split(',').map(|one| one.trim().trim_matches(['"', '\''])).filter(|one| !one.is_empty()).any(
        |one| {
            let wanted: Vec<&str> = one.trim_end_matches('/').split('/').collect();
            // `$(ORG)/*`, `${{ vars.PRIVATE }}`: what it stands for is not known, so it may be any.
            if one.contains('$') {
                return true;
            }
            let fits = |(pattern, word): (&&str, &&str)| {
                let pattern = regex::escape(pattern).replace(r"\*", ".*").replace(r"\?", ".");
                // One that is no pattern after all may mean anything.
                Regex::new(&format!("^(?i:{pattern})$")).map_or(true, |re| re.is_match(word))
            };
            wanted.len() <= words.len() && wanted.iter().zip(&words).all(fits)
        },
    )
}

/// The most files that one kind of setting is looked for in.
const MOST_FILES: usize = 200;

/// The variables that an `.envrc` sets, a script with several to a line. One may stand there twice, and both count.
fn set_by(script: &str) -> Vec<(String, String)> {
    static SETS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?:^|[\s;&|(])(\w+)\+?=(?:"([^"]*)"|'([^']*)'|([^\s;&|)]*))"#).expect("a pattern")
    });
    let lines = script.lines().map(str::trim).filter(|line| !line.starts_with('#'));
    let all = lines.flat_map(|line| SETS.captures_iter(line));
    all.map(|m| (m[1].to_string(), (2..5).find_map(|i| m.get(i)).map_or("", |v| v.as_str()).to_string()))
        .collect()
}

/// The variables that a `.env` sets, one to a line.
fn set_in(text: &str) -> impl Iterator<Item = (String, String)> {
    text.lines().filter_map(|line| {
        let line = line.trim();
        let (name, value) = line.strip_prefix("export ").unwrap_or(line).split_once('=')?;
        let (name, value) = (name.trim(), value.trim());
        let value = match value.chars().next().filter(|c| matches!(c, '"' | '\'')) {
            Some(quote) => value[1..].split(quote).next()?,
            None => value.split(" #").next()?.trim(),
        };
        let is_one = !name.is_empty() && !name.contains([' ', '#', '$', '(']);
        is_one.then(|| (name.to_string(), value.to_string()))
    })
}

/// A file as a person calls it: from the checkout, or from their home.
fn shown(ctx: &Ctx, file: &std::path::Path) -> String {
    match file.strip_prefix(&ctx.root) {
        Ok(rest) => rest.display().to_string(),
        Err(_) => crate::config::home_short(file),
    }
}

impl Heard {
    /// A setting keeps the names of `private` to the person.
    fn keeps(&mut self, package: &str, private: &str) {
        self.names_another = true;
        if is_listed(package, private) {
            self.no.get_or_insert_with(|| "A setting here says that it is private".to_string());
        }
    }
}

impl Registry {
    /// Whether an address is this registry's.
    pub fn is_public(&self, address: &str) -> bool {
        if address.trim().trim_matches(['"', '\'']).to_lowercase().starts_with("http://") {
            return false;
        }
        let said = bare(address);
        let is_in = |public: &String| {
            said.strip_prefix(public.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('/'))
        };
        self.public.iter().any(is_in)
    }

    /// The host that is asked.
    pub fn host(&self) -> String {
        host(&self.address)
    }

    /// Whether the name is one of whoever runs the registry: `System.Text` where `System` is known.
    pub(super) fn is_known(&self, name: &str) -> bool {
        let under = |rest: &str| rest.is_empty() || rest.starts_with('.');
        self.known.iter().any(|known| name.strip_prefix(known.as_str()).is_some_and(under))
    }

    /// Whether every setting was read, and none names another place for any library.
    pub(super) fn names_no_other(&self, ctx: &Ctx, name: &str) -> bool {
        let heard = self.hear(ctx, name, None);
        heard.no.is_none() && !heard.names_another && heard.unread.is_none()
    }

    /// Whether it may be told the name of `locked`, which `lock` names. `owners` are the names of whoever has the project.
    pub fn may_be_told(
        &self,
        ctx: &Ctx,
        (kind, lock): (Kind, &str),
        locked: &Locked,
        owners: &[String],
    ) -> May {
        match &locked.from {
            From::Private(what) => return May::No(format!("It is {what}")),
            From::Registry(address) if !self.is_public(address) => {
                let host = host(address);
                return May::No(match self.is_public(&format!("https://{}", bare(address))) {
                    true => format!("{lock} names {host} without https"),
                    false => format!("It comes from {host}, a private place"),
                });
            }
            From::Registry(_) | From::Unsaid => {}
        }
        let owner = owner_of(kind, &locked.package);
        let heard = self.hear(ctx, &locked.package, owner);
        if let Some(why) = heard.no {
            return May::No(why);
        }
        if let Some(file) = heard.unread {
            return May::Ask(format!("{file}, which may name another place for it, was not read"));
        }
        if ctx.shell == Shell::Silent {
            return May::Ask("your login shell, which may name another place for it, did not answer".into());
        }
        let is_unsaid = locked.from == From::Unsaid;
        let is_own = match owner {
            Some(owner) => is_own(owner, owners),
            None => {
                let first = locked.package.split(['-', '_', '.']).next().unwrap_or_default();
                let mut long = owners.iter().filter(|owner| squeezed(owner).len() >= 4);
                is_unsaid && long.any(|owner| is_likely(owner, first))
            }
        };
        let is_known = self.known.iter().any(|known| locked.package.starts_with(known.as_str()));
        match owner {
            _ if is_own => May::Ask("it begins like this project’s own".into()),
            Some(_) if is_unsaid && !is_known => {
                May::Ask(format!("{lock} does not say whether it is private"))
            }
            None if is_unsaid && heard.names_another => {
                May::Ask("a setting here names another place, which it may be from".into())
            }
            _ => May::Yes,
        }
    }

    /// What every setting says of the name of this package: those of the files, and those of the variables this app has,
    /// a new terminal of the person's has, and a `.env` of the project sets.
    fn hear(&self, ctx: &Ctx, package: &str, whose: Option<&str>) -> Heard {
        let mut heard = Heard::default();
        let mut views = vec![ctx.clone()];
        if let Shell::Said(env) = &ctx.shell {
            views.push(Ctx { env: env.clone(), ..ctx.clone() });
        }
        let mut variables: Vec<(String, String)> = views.iter().flat_map(|view| view.env.clone()).collect();
        for file in ["{up}/.env", "{up}/.envrc", "{above}/.envrc"].iter().flat_map(|file| ctx.fixed(file)) {
            match plain::read(&ctx.root, file.as_ref(), plain::MOST_OF_A_SETTING) {
                Text::Is(text) if file.ends_with(".envrc") => variables.extend(set_by(&text)),
                Text::Is(text) => variables.extend(set_in(&text)),
                Text::Unread => _ = heard.unread.get_or_insert_with(|| shown(ctx, file.as_ref())),
                Text::Nowhere => {}
            }
        }
        let mut texts: BTreeMap<String, String> = BTreeMap::new();
        for setting in &self.settings {
            for (name, value) in variables.iter().filter(|(_, value)| !value.is_empty()) {
                let scope = setting.env.iter().find_map(|wanted| match wanted.split_once('*') {
                    Some((before, after)) => {
                        let rest =
                            name.get(..before.len()).filter(|start| start.eq_ignore_ascii_case(before))?;
                        let rest = name.get(rest.len()..)?;
                        let end = rest.len().checked_sub(after.len())?;
                        rest.get(end..).filter(|end| end.eq_ignore_ascii_case(after))?;
                        Some(rest.get(..end).filter(|scope| !scope.is_empty()))
                    }
                    None => name.eq_ignore_ascii_case(wanted).then_some(None),
                });
                let Some(scope) = scope else { continue };
                match setting {
                    Setting { private: true, .. } => heard.keeps(package, value),
                    _ => self.sends(&mut heard, value, scope, whose),
                }
            }
            let re = setting.pattern.as_deref().and_then(|p| Regex::new(p).ok());
            let mut files: Vec<String> = Vec::new();
            for file in views.iter().flat_map(|view| setting.file.iter().flat_map(|file| view.fixed(file))) {
                let all = match file.contains('*') {
                    true => locate::glob_all(std::path::Path::new(&file)),
                    false => vec![file.into()],
                };
                for file in all.iter().filter_map(|file| file.to_str()) {
                    if !files.iter().any(|known| known == file) {
                        files.push(file.to_string());
                    }
                }
            }
            // Nobody has so many, and each is read whole.
            if files.len() > MOST_FILES {
                heard.unread.get_or_insert_with(|| shown(ctx, files[MOST_FILES].as_ref()));
                files.truncate(MOST_FILES);
            }
            for file in files {
                if !texts.contains_key(&file) {
                    match plain::read(&ctx.root, file.as_ref(), plain::MOST_OF_A_SETTING) {
                        Text::Is(text) => _ = texts.insert(file.clone(), text),
                        Text::Unread => {
                            heard.unread.get_or_insert_with(|| shown(ctx, file.as_ref()));
                        }
                        Text::Nowhere => {}
                    }
                }
                let Some(text) = texts.get(&file) else { continue };
                if let Some((all, address)) = &setting.by_owner {
                    let all = lock::indented(text).get(all).and_then(Value::as_object).cloned();
                    for (owner, its) in all.unwrap_or_default() {
                        // One written on a single line may be read as a text, which is no public address.
                        let is_in = |text: &&str| text.contains(address.as_str());
                        let its = its.get(address).and_then(Value::as_str).or(its.as_str().filter(is_in));
                        let its = its.map(|its| its.split(" #").next().unwrap_or(its));
                        its.into_iter().for_each(|its| self.sends(&mut heard, its, Some(&owner), whose));
                    }
                }
                for m in re.iter().flat_map(|re| re.captures_iter(text)) {
                    let get = |name: &str| m.name(name).map(|g| g.as_str());
                    if let Some(value) = get("private") {
                        heard.keeps(package, value);
                    }
                    if let Some(value) = get("address") {
                        self.sends(&mut heard, value, get("scope"), whose);
                    }
                    heard.names_another |= get("other").is_some_and(|place| !self.is_public(place));
                }
            }
        }
        heard
    }

    /// A setting names `value` for the names of `scope`, or for all.
    fn sends(&self, heard: &mut Heard, value: &str, scope: Option<&str>, owner: Option<&str>) {
        let all = value
            .split([',', '|', ';'])
            .map(|one| one.trim().trim_matches(['"', '\'']))
            .filter(|a| !a.is_empty());
        let mut all = all.peekable();
        let first = all.peek().copied();
        let is_no_place = |one: &str| matches!(one, "direct" | "off" | "false");
        heard.names_another |= all.any(|one| !is_no_place(one) && !self.is_public(one));
        let is_its = |scope: &str| {
            let plain = |name: &str| name.trim_start_matches('@').to_lowercase();
            owner.is_some_and(|owner| plain(owner) == plain(scope))
        };
        if scope.is_some_and(|scope| !is_its(scope)) {
            return;
        }
        // Of several the first is asked first.
        let why = match first {
            None => return,
            Some(first) if self.is_public(first) => return,
            Some(first) if is_no_place(first) => "A setting here says to ask no registry".to_string(),
            Some(first) => format!("A setting here names {} for it", host(first)),
        };
        heard.no.get_or_insert(why);
    }

    /// The address of an archive of `locked`. None where a name has anything in it that no package's has.
    pub fn address_of(&self, locked: &Locked, archive: &Archive) -> Option<String> {
        let (repository, commit) = archive.name.rsplit_once('/').unwrap_or_default();
        let parts = [locked.package.as_str(), locked.version.as_str(), archive.name.as_str()];
        if !is_name(&locked.package)
            || !is_name(&locked.version)
            || !parts.iter().all(|p| p.is_empty() || is_name(p))
        {
            return None;
        }
        let base = locked.package.rsplit('/').next()?;
        // `flask-3.1.3-py3-none-any.whl` is for `py3`, and what is no wheel is the source.
        let tag = match archive.name.strip_suffix(".whl") {
            Some(wheel) => wheel.rsplit('-').nth(2)?,
            None => "source",
        };
        let address = self
            .address
            .replace("{name}", &locked.package)
            .replace("{go-escape}", &locate::transformed(&locked.package, "go-escape")?)
            .replace("{go-version}", &locate::transformed(&locked.version, "go-escape")?)
            .replace("{base}", base)
            .replace("{version}", &locked.version)
            .replace("{tag}", tag)
            .replace("{first}", &locked.package[..1])
            .replace("{file}", &archive.name)
            .replace("{repository}", repository)
            .replace("{commit}", commit);
        (!address.contains('{')).then_some(address)
    }
}

/// Whether every part of it could be a package's or a version's, and nothing that an address or a folder reads otherwise.
pub fn is_name(text: &str) -> bool {
    let is_part = |part: &str| {
        let mut all = part.chars();
        let first = all.next().is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '_'));
        first && all.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+' | '~' | '!'))
    };
    text.len() <= 300 && text.split('/').all(is_part)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_owner_is_told_from_another_by_whole_words() {
        for (a, b) in [
            ("acme", "@acme"),
            ("acme", "acme-inc"),
            ("acme", "acmehq"),
            ("Acme_Corp", "acme"),
            ("example", "examplecloud"),
        ] {
            assert!(is_likely(a, b) && is_likely(b, a), "{a} {b}");
        }
        for (a, b) in [("vite", "vitest"), ("cli", "clipperhouse"), ("go", "google"), ("", "acme"), ("", "")]
        {
            assert!(!is_likely(a, b) && !is_likely(b, a), "{a} {b}");
        }
    }

    #[test]
    fn a_host_that_is_everybody_s_makes_no_owner() {
        let owners = ["github-work".to_string(), "acme".to_string()];
        for (owner, own) in
            [("github.com/spf13", false), ("github.com/acme-inc", true), ("go.acme.dev", true)]
        {
            assert_eq!(is_own(owner, &owners), own, "{owner}");
        }
    }

    #[test]
    fn a_private_setting_with_a_variable_may_mean_any_name() {
        for private in ["$(ORG)/*", "${{", "github.com/acme,$OTHERS"] {
            assert!(is_listed("github.com/spf13/cobra", private), "{private}");
        }
        assert!(!is_listed("github.com/spf13/cobra", "github.com/acme,go.acme.dev"));
    }

    #[test]
    fn no_name_that_reads_otherwise_in_an_address_is_one() {
        for good in ["left-pad", "@types/node", "github.com/a/b/v2", "1.2.3+build.4", "v0.0.0-2026-abc"] {
            assert!(is_name(good), "{good}");
        }
        for bad in
            ["", "..", "a/../b", "/a", "a//b", "a?b", "a#b", "a%2fb", "a b", "a@b", ".a", "a\\b", "a:80", "é"]
        {
            assert!(!is_name(bad), "{bad}");
        }
    }
}
