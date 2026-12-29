use std::borrow::Cow;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};

use crate::config::RepoRef;
use crate::forge::ProviderKind;
use crate::text::{decode, decode_whole, encode};

pub const SCHEME: &str = crate::brand::LINK;
const NAME: &str = crate::brand::NAME;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    Diff {
        path: PathBuf,
        base: Option<String>,
        line: Option<u32>,
        land: Land,
    },
    /// The page of the repository checked out at `path`, or one file of it on its trunk.
    Trunk {
        path: PathBuf,
        file: Option<(String, Option<u32>)>,
    },
    /// A pull request of the host, or a local one, wherever its repository is on this computer.
    Pr {
        at: Place,
        which: Which,
    },
    Settings {
        section: String,
    },
    Sync {
        what: String,
        by: By,
    },
}

/// What stands for a host where a repository has none.
const NO_HOST: &str = "local";
/// The window's socket reads 8192 bytes (`hear_links`), so one that was cut there is never taken for a whole one.
const LONGEST: usize = 8191;

/// What a repository is on every computer: its host, workspace and name. One without a host is only on this computer,
/// and is its git folder here, which is the same from each of its worktrees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    host: String,
    pub repo: RepoRef,
}

/// Which of a repository's pull requests: one of the host by its number, a local one by its branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Which {
    Number(u64),
    Branch(String),
}

impl Place {
    pub fn on(host: &str, repo: RepoRef) -> Place {
        Place { host: host.to_ascii_lowercase(), repo }
    }

    pub fn local(repo: RepoRef) -> Place {
        Place { host: NO_HOST.into(), repo }
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn same(&self, other: &Place) -> bool {
        self.host == other.host && self.repo.same(&other.repo)
    }

    /// `pr/HOST/WORKSPACE/REPO/12`, or `pr/HOST/WORKSPACE/REPO:BRANCH`: git lets no branch have a colon.
    pub fn url(&self, which: &Which) -> String {
        let name = match self.repo.is_local() {
            true => encode(&self.repo.workspace),
            false => format!("/{}", encode(&self.repo.full_name())),
        };
        let which = match which {
            Which::Number(id) => format!("/{id}"),
            Which::Branch(branch) => format!(":{}", encode(branch)),
        };
        format!("{SCHEME}pr/{}{name}{which}", self.host)
    }
}

/// `rest` is what follows `pr` in a link. Whoever wrote it is not known, so each part is held to what it may be.
fn parse_pr(rest: &str) -> Result<Link> {
    let form = || format!("A pull request's link is {SCHEME}pr/HOST/WORKSPACE/REPO/NUMBER or …/REPO:BRANCH");
    ensure!(!rest.contains(|c: char| c.is_whitespace() || c.is_control() || "?#".contains(c)), form());
    let (name, branch) = match rest.split_once(':') {
        Some((name, branch)) => (name, Some(branch)),
        None => (rest, None),
    };
    let which = |branch: &str| {
        let branch = decode_whole(branch).filter(|b| may_be_branch(b));
        branch.map(Which::Branch).context("Git lets no branch have the name in this link")
    };
    let (host, name) = name.strip_prefix('/').and_then(|r| r.split_once('/')).with_context(form)?;
    if host == NO_HOST {
        let path = decode_whole(name).map(|name| format!("/{name}")).filter(|p| is_plain_path(p));
        let repo = RepoRef::local_named(Path::new(&path.with_context(form)?));
        return Ok(Link::Pr { at: Place::local(repo), which: which(branch.with_context(form)?)? });
    }
    let host_ok =
        |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let odd = host.starts_with('-') || host.eq_ignore_ascii_case(NO_HOST);
    ensure!(host.split('.').all(host_ok) && !odd, form());
    let mut names: Vec<&str> = name.split('/').collect();
    let which = match branch {
        Some(branch) => which(branch)?,
        None => {
            let id =
                names.pop().and_then(|n| n.parse().ok().filter(|id: &u64| *id > 0 && id.to_string() == n));
            Which::Number(id.with_context(form)?)
        }
    };
    let name_ok = |n: &&str| {
        !matches!(*n, "" | "." | "..") && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b))
    };
    ensure!(names.len() >= 2 && names.iter().all(name_ok), form());
    let repo = names.pop().with_context(form)?.to_string();
    let provider = ProviderKind::from_host(host);
    Ok(Link::Pr { at: Place::on(host, RepoRef { provider, workspace: names.join("/"), repo }), which })
}

fn is_plain_path(path: &str) -> bool {
    path.len() > 1
        && !path.contains(char::is_control)
        && path[1..].split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// Git's own rules for a branch's name (`git check-ref-format --branch`), without starting it.
fn may_be_branch(name: &str) -> bool {
    let part = |p: &str| !p.is_empty() && !p.starts_with('.') && !p.ends_with(".lock");
    !matches!(name, "@" | "HEAD")
        && !name.starts_with('-')
        && !name.ends_with('.')
        && !name.contains("..")
        && !name.contains("@{")
        && !name.contains(|c: char| c.is_ascii_control() || " ~^:?*[\\".contains(c))
        && name.split('/').all(part)
}

/// Whose word it is that the window reads again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum By {
    Person,
    /// A command that wrote something, and the folder it ran in.
    Command(Option<PathBuf>),
}

/// A person asks the window to read `what` again.
pub fn sync_url(what: &str) -> String {
    format!("{SCHEME}sync/{}", encode(what))
}

/// A command that ran in `at` wrote `what`.
pub fn wrote_url(what: &str, at: Option<&Path>) -> String {
    let at = at.map(|at| encode(&at.to_string_lossy())).unwrap_or_default();
    format!("{}?wrote={at}", sync_url(what))
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Land {
    #[default]
    Page,
    Overview,
    Kept(usize),
    /// A teammate's or one's own artifact on the pull request, by name.
    Artifact(String),
}

impl Land {
    fn parse(fragment: &str) -> Land {
        let value = |k: &str| fragment.strip_prefix(k).filter(|v| !v.is_empty()).map(str::to_string);
        if fragment == "overview" {
            Land::Overview
        } else if let Some(n) = value("artifact=").and_then(|n| n.parse::<usize>().ok()) {
            Land::Kept(n)
        } else if let Some(name) = value("artifact=") {
            Land::Artifact(decode(&name))
        } else {
            Land::Page
        }
    }
}

pub fn is_link(text: &str) -> bool {
    text.starts_with(SCHEME)
}

/// `link` as an address on the web, whose page hands it to the app.
pub fn web(link: &str) -> String {
    format!("{}{}", crate::brand::WEB_LINK, link.strip_prefix(SCHEME).unwrap_or(link))
}

/// What a person pasted, as the app's own link. The web's form is only of pull requests, as its page is.
pub fn pasted(text: &str) -> Option<Cow<'_, str>> {
    let text = text.trim();
    if is_link(text) {
        return Some(text.into());
    }
    let rest = text.strip_prefix(crate::brand::WEB_LINK).filter(|rest| rest.starts_with("pr/"))?;
    Some(format!("{SCHEME}{rest}").into())
}

pub fn parse(text: &str) -> Result<Link> {
    let rest = text.trim();
    let Some(rest) = rest.strip_prefix(SCHEME) else {
        bail!("not a {NAME} link: {rest}");
    };
    let (host, rest) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, ""),
    };
    if host == "settings" {
        let section = rest.trim_matches('/').split(['#', '?']).next().unwrap_or_default().to_string();
        return Ok(Link::Settings { section });
    }
    if host == "sync" {
        let (what, query) = rest.split_once('?').unwrap_or((rest, ""));
        let what = decode(what.trim_matches('/').split('#').next().unwrap_or_default());
        let what = if what.is_empty() { "all".into() } else { what };
        let by = match query.strip_prefix("wrote=") {
            Some(at) => By::Command(Some(at).filter(|at| !at.is_empty()).map(|at| decode(at).into())),
            None => By::Person,
        };
        return Ok(Link::Sync { what, by });
    }
    if host == "trunk" {
        let (path, file) = rest.split_once("?file=").unwrap_or((rest, ""));
        let path = PathBuf::from(decode(path));
        if !path.is_absolute() {
            bail!("a {NAME} link needs an absolute path: {text}");
        }
        let file = Some(split_line(&decode(file))).filter(|(file, _)| !file.is_empty());
        return Ok(Link::Trunk { path, file });
    }
    if host == "pr" {
        ensure!(text.len() <= LONGEST, "This link is too long");
        return parse_pr(rest);
    }
    if host != "diff" {
        bail!("{SCHEME}{host} is not a link this version knows; expected {SCHEME}diff/<path>");
    }
    let (rest, fragment) = rest.split_once('#').unwrap_or((rest, ""));
    let land = Land::parse(fragment);
    let (path, query) = match rest.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (rest, None),
    };
    // Before it is decoded: a colon of the path's own is written `%3A`.
    let (path, line) = split_line(path);
    let path = decode(&path);
    if !path.starts_with('/') {
        bail!("a {NAME} link needs an absolute path: {text}");
    }
    let mut base = None;
    for pair in query.unwrap_or_default().split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key {
            "base" => base = Some(decode(value)).filter(|v| !v.is_empty()),
            other => bail!("a {NAME} link has no `{other}`; the one option is `base`"),
        }
    }
    Ok(Link::Diff { path: PathBuf::from(path), base, line, land })
}

fn split_line(path: &str) -> (String, Option<u32>) {
    let Some((head, tail)) = path.rsplit_once(':') else { return (path.to_string(), None) };
    match tail.parse::<u32>() {
        Ok(line) if !head.is_empty() && !tail.is_empty() => (head.to_string(), Some(line)),
        _ => (path.to_string(), None),
    }
}

pub fn diff_url(path: &Path, base: Option<&str>, line: Option<u32>) -> String {
    let mut url = format!("{SCHEME}diff{}", encode(&path.to_string_lossy()));
    if let Some(line) = line {
        url.push_str(&format!(":{line}"));
    }
    if let Some(base) = base {
        url.push_str("?base=");
        url.push_str(&encode(base));
    }
    url
}

/// The page of the repository checked out at `path`, or `file` on its trunk, `:LINE` after it.
pub fn trunk_url(path: &Path, file: Option<&str>) -> String {
    let file = file.map(|file| format!("?file={}", encode(file))).unwrap_or_default();
    format!("{SCHEME}trunk{}{file}", encode(&path.to_string_lossy()))
}

/// `path` as a `file://` address, whatever stands in its name.
pub fn file_url(path: &Path) -> String {
    format!("file://{}", encode(&path.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_a_checkout() {
        let link = parse("murdock://diff/Users/me/work/repo").unwrap();
        assert_eq!(
            link,
            Link::Diff {
                path: PathBuf::from("/Users/me/work/repo"),
                base: None,
                line: None,
                land: Land::Page
            }
        );
    }

    #[test]
    fn a_path_deeper_than_the_checkout_is_a_file_and_a_line() {
        let link = parse("murdock://diff/Users/me/repo/src/app.rs:12").unwrap();
        assert_eq!(
            link,
            Link::Diff {
                path: PathBuf::from("/Users/me/repo/src/app.rs"),
                base: None,
                line: Some(12),
                land: Land::Page
            }
        );
        let link = parse("murdock://diff/Users/me/repo/odd:name/app.rs").unwrap();
        assert_eq!(
            link,
            Link::Diff {
                path: PathBuf::from("/Users/me/repo/odd:name/app.rs"),
                base: None,
                line: None,
                land: Land::Page
            }
        );
    }

    #[test]
    fn a_folder_that_ends_like_a_line_comes_back_whole() {
        for (path, line) in [("/work/app:8080", None), ("/work/app:8080", Some(12)), ("/work/a b", Some(3))] {
            let is = Link::Diff { path: path.into(), base: None, line, land: Land::Page };
            assert_eq!(parse(&diff_url(Path::new(path), None, line)).unwrap(), is);
        }
    }

    #[test]
    fn a_base_may_hold_a_slash() {
        let link = parse("murdock://diff/Users/me/repo?base=feat/thing").unwrap();
        assert_eq!(
            link,
            Link::Diff {
                path: PathBuf::from("/Users/me/repo"),
                base: Some("feat/thing".into()),
                line: None,
                land: Land::Page
            }
        );
    }

    #[test]
    fn a_space_survives_the_url() {
        let url = diff_url(Path::new("/Users/me/my work/repo/a b.rs"), Some("master"), Some(9));
        assert_eq!(url, "murdock://diff/Users/me/my%20work/repo/a%20b.rs:9?base=master");
        assert_eq!(
            parse(&url).unwrap(),
            Link::Diff {
                path: PathBuf::from("/Users/me/my work/repo/a b.rs"),
                base: Some("master".into()),
                line: Some(9),
                land: Land::Page
            }
        );
    }

    #[test]
    fn a_fragment_names_what_to_open() {
        let at = |f: &str| match parse(&format!("murdock://diff/r#{f}")).unwrap() {
            Link::Diff { land, .. } => land,
            _ => unreachable!(),
        };
        assert_eq!(at("artifact=2"), Land::Kept(2));
        assert_eq!(at("artifact=load%20test"), Land::Artifact("load test".into()));
        assert_eq!(at("artifact=0"), Land::Kept(0), "the window says there is no artifact 0");
        assert_eq!(parse("murdock://settings/agents").unwrap(), Link::Settings { section: "agents".into() });
    }

    #[test]
    fn a_fragment_is_not_an_error() {
        let link = parse("murdock://diff/Users/me/repo#anchor").unwrap();
        assert_eq!(
            link,
            Link::Diff { path: PathBuf::from("/Users/me/repo"), base: None, line: None, land: Land::Page }
        );
        let link = parse("murdock://diff/Users/me/repo#overview").unwrap();
        assert_eq!(
            link,
            Link::Diff {
                path: PathBuf::from("/Users/me/repo"),
                base: None,
                line: None,
                land: Land::Overview
            }
        );
    }

    #[test]
    fn a_trunk_link_is_a_repository_or_a_file_of_it() {
        let at = Path::new("/Users/me/my work/a?b#c%d");
        let link = |file: Option<&str>| parse(&trunk_url(at, file)).unwrap();
        let to = |file| Link::Trunk { path: at.to_path_buf(), file };
        assert_eq!(link(None), to(None));
        assert_eq!(link(Some("src/a b?.rs:9")), to(Some(("src/a b?.rs".into(), Some(9)))));
        assert_eq!(link(Some("src/a:b")), to(Some(("src/a:b".into(), None))));
        assert!(parse(&format!("{SCHEME}trunk")).is_err(), "of no repository");
    }

    #[test]
    fn only_our_scheme_is_a_link() {
        assert!(is_link(&format!("{SCHEME}settings/actions")) && !is_link("https://x"));
    }

    #[test]
    fn a_sync_link_names_its_writer() {
        assert_eq!(
            parse(&sync_url("reviewers")).unwrap(),
            Link::Sync { what: "reviewers".into(), by: By::Person }
        );
        for at in [None, Some(Path::new("/Users/me/my work/a?b#c%d"))] {
            let by = By::Command(at.map(Path::to_path_buf));
            assert_eq!(parse(&wrote_url("pr", at)).unwrap(), Link::Sync { what: "pr".into(), by });
        }
        assert_eq!(
            parse(&format!("{SCHEME}sync")).unwrap(),
            Link::Sync { what: "all".into(), by: By::Person }
        );
    }

    #[test]
    fn what_is_refused() {
        for text in [
            "https://bitbucket.org/acme/webapp",
            "murdock://pr/12",
            "murdock://diff",
            "murdock://diff/Users/me/repo?onto=master",
        ] {
            assert!(parse(text).is_err(), "{text} should not parse");
        }
    }
}
