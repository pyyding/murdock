//! Where the pictures and artifacts of a connection go, or why they go nowhere: the one answer that the
//! window, the command line and the upload itself (`artifact_files::upload`, `artifact_files::attach`) read.

use super::AdapterConfig;
use super::browser::Link;
use crate::config::{Connection, RepoRef};
use crate::forge::ProviderKind;
use crate::forge::access::{self, Action, Missing, Status};
use crate::text;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Goes {
    /// The host takes them itself. GitHub may still refuse this account or token (`may_be_refused`).
    Host(ProviderKind),
    /// The place its artifact adapter puts them. What that cannot take goes to Downloads, or stays for the reason.
    Own {
        place: String,
        rest: Result<(), Why>,
    },
    /// The repository's Downloads, save in the workspaces of `free`, which have none.
    Downloads {
        free: Vec<String>,
    },
    Nowhere(Why),
}

/// Why a file goes nowhere, or not to Downloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    Off,
    /// `artifacts` names no place that is there, on a host that would take them itself.
    Chosen,
    /// A server of one's own, which takes none.
    NoPlace,
    /// The host's own upload refused the account or the token in this repository.
    Access(String),
    /// Every workspace asked about is on the Free plan.
    Free(Vec<String>),
    Scope,
    /// The account only reads this repository.
    Role(String),
}

/// What helps, for the button beside the reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fix {
    NewToken,
    ChoosePlace,
}

/// What a question is about.
#[derive(Debug, Clone, Copy)]
pub enum At<'a> {
    /// A repository, by its full name.
    Repository(&'a str),
    /// A connection as a whole: the workspaces its repositories are in.
    Workspaces(&'a [String]),
}

pub const STAY: &str = "pictures stay on this computer, where only you see them";

/// Who sees what is in Downloads, for how long, and how one is taken back.
pub const WHO: &str = "Whoever can read the repository can open them, and anyone if it is public. They stay there \
                       after the pull request closes. To take one back, delete it on Bitbucket, under Downloads.";

/// The place `conn` has of its own: what its `artifacts` names, or the browser linked to it.
fn own(conn: &Connection, link: Option<&Link>) -> Option<String> {
    match &conn.artifacts {
        named if super::browser::takes_browser(named.as_ref()) => link
            .filter(|l| l.connection == conn.id())
            .map(|l| format!("the browser, signed in as {}", l.account.label())),
        None | Some(AdapterConfig::Named(_)) => None,
        Some(AdapterConfig::Run { run, .. }) => Some(format!("`{run}`")),
        Some(AdapterConfig::Socket { socket, .. }) => Some(format!("`{}`", socket.display())),
    }
}

/// Whether `conn` puts files in Downloads, whatever its token or plan makes of it. Not said, it does only
/// where no other place was ever named: a page a private bucket refused is not shown to all who read the repository.
pub fn puts_in_downloads(conn: &Connection, link: Option<&Link>) -> bool {
    has_downloads(conn)
        && conn
            .downloads
            .unwrap_or_else(|| conn.artifacts.is_none() && link.is_none_or(|l| l.connection != conn.id()))
}

pub(super) fn is_public(conn: &Connection) -> bool {
    conn.provider.is_public(conn.auth.host.as_deref())
}

/// Whether `conn`'s host has Downloads: Bitbucket Cloud alone.
pub fn has_downloads(conn: &Connection) -> bool {
    conn.provider == ProviderKind::Bitbucket && is_public(conn)
}

fn downloads(conn: &Connection, link: Option<&Link>, at: At) -> Result<Vec<String>, Why> {
    if !has_downloads(conn) {
        return Err(Why::NoPlace);
    }
    if !puts_in_downloads(conn, link) {
        return Err(Why::Off);
    }
    let id = conn.id();
    let repo = match at {
        At::Repository(name) => Some(name),
        At::Workspaces(_) => None,
    };
    match access::status(conn.provider, &id, repo, Action::Downloads) {
        Status::Missing(Missing::Role { repo, .. }) => return Err(Why::Role(repo)),
        Status::Missing(Missing::Refused(r)) => {
            let covered = access::of(&id)
                .scopes
                .is_some_and(|s| access::covers(&s, Action::Downloads.scope(conn.provider)));
            return Err(match r.repo {
                Some(repo) if covered => Why::Role(repo),
                _ => Why::Scope,
            });
        }
        Status::Missing(Missing::Scope(_)) => return Err(Why::Scope),
        Status::Granted | Status::Untried => {}
    }
    let known = access::of(&id);
    let is_free = |w: &str| known.downloads_in(w) == Some(false);
    match at {
        At::Repository(name) => {
            let workspace = name.split('/').next().unwrap_or(name);
            if is_free(workspace) { Err(Why::Free(vec![workspace.into()])) } else { Ok(Vec::new()) }
        }
        At::Workspaces(all) => {
            let free: Vec<String> = all.iter().filter(|w| is_free(w)).cloned().collect();
            if !free.is_empty() && free.len() == all.len() { Err(Why::Free(free)) } else { Ok(free) }
        }
    }
}

pub fn of(conn: &Connection, link: Option<&Link>, at: At) -> Goes {
    if conn.provider == ProviderKind::GitLab {
        return Goes::Host(ProviderKind::GitLab);
    }
    match (own(conn, link), downloads(conn, link, at)) {
        (Some(place), there) => Goes::Own { place, rest: there.map(drop) },
        (None, Ok(free)) => Goes::Downloads { free },
        (None, Err(_)) if conn.provider == ProviderKind::GitHub && is_public(conn) => github(conn, link, at),
        (None, Err(why)) => Goes::Nowhere(why),
    }
}

fn github(conn: &Connection, link: Option<&Link>, at: At) -> Goes {
    if conn.artifacts.is_some() || link.is_some_and(|l| l.connection == conn.id()) {
        return Goes::Nowhere(Why::Chosen);
    }
    let At::Repository(name) = at else { return Goes::Host(ProviderKind::GitHub) };
    match access::status(conn.provider, &conn.id(), Some(name), Action::Pictures) {
        Status::Missing(_) => Goes::Nowhere(Why::Access(name.into())),
        Status::Granted | Status::Untried => Goes::Host(ProviderKind::GitHub),
    }
}

/// `of` for the connection as a whole, with the workspaces `cfg` has repositories of it in.
pub fn of_connection(cfg: &crate::config::Config, conn: &Connection, link: Option<&Link>) -> Goes {
    of(conn, link, At::Workspaces(&workspaces(cfg, conn)))
}

/// The repositories shown through `conn`, one in each workspace.
pub fn repositories(cfg: &crate::config::Config, conn: &Connection) -> Vec<RepoRef> {
    let mine = |r: &&RepoRef| cfg.binding(r, None).is_ok_and(|c| c.id() == conn.id());
    one_each(cfg.shown().map(|p| &p.repo).filter(mine))
}

/// The workspaces of the repositories shown through `conn`, each once.
pub fn workspaces(cfg: &crate::config::Config, conn: &Connection) -> Vec<String> {
    repositories(cfg, conn).into_iter().map(|r| r.workspace).collect()
}

/// The first of `repos` in each workspace, those on a host only.
fn one_each<'a>(repos: impl Iterator<Item = &'a RepoRef>) -> Vec<RepoRef> {
    let mut all: Vec<RepoRef> = Vec::new();
    for repo in repos.filter(|r| !r.is_local()) {
        if !all.iter().any(|r| r.workspace.eq_ignore_ascii_case(&repo.workspace)) {
            all.push(repo.clone());
        }
    }
    all
}

/// How many workspaces are asked about their plan at once, one small request each.
const ASKED: usize = 8;

/// `of` for `conn` in the workspaces of `repos`, after asking the host about each plan nobody knows yet, through
/// one repository in each.
pub fn look(conn: &Connection, link: Option<&Link>, repos: &[RepoRef]) -> Goes {
    let repos = one_each(repos.iter());
    let all: Vec<String> = repos.iter().map(|r| r.workspace.clone()).collect();
    if let Goes::Downloads { .. } | Goes::Own { rest: Ok(()), .. } = of(conn, link, At::Workspaces(&all)) {
        let known = access::of(&conn.id());
        let unknown = repos.iter().filter(|r| known.downloads_in(&r.workspace).is_none()).take(ASKED);
        std::thread::scope(|s| {
            for repo in unknown {
                crate::work::spawn_scoped(s, "downloads", move || {
                    let asked = crate::forge::registry::connect_with(conn, repo).map_err(anyhow::Error::from);
                    if let Err(e) = asked.and_then(|forge| forge.has_downloads()) {
                        tracing::debug!(target: "murdock::http", "whether {} has Downloads: {e:#}", repo.workspace);
                    }
                });
            }
        });
    }
    of(conn, link, At::Workspaces(&all))
}

/// "acme is", "acme and beta are".
fn on_free(all: &[String]) -> String {
    let names: Vec<&str> = all.iter().map(String::as_str).collect();
    format!("{} {} on Bitbucket's Free plan", text::and(&names), if names.len() == 1 { "is" } else { "are" })
}

impl Why {
    /// The reason alone, a sentence.
    fn reason(&self) -> String {
        match self {
            Why::Off => "Downloads is off for this connection.".into(),
            Why::Chosen => "Pictures are off for this connection, by `artifacts` in its settings.".into(),
            Why::NoPlace => {
                "This server takes no pictures or recordings. They need a place of your own.".into()
            }
            Why::Access(repo) => format!(
                "GitHub took no picture from you in {repo}. Your account and the token both need write access there (`{}`). Then save the token again in Settings.",
                Action::Pictures.scope(ProviderKind::GitHub)
            ),
            Why::Free(all) => format!("{}, whose Downloads take no files.", on_free(all)),
            Why::Scope => {
                let bb = ProviderKind::Bitbucket;
                format!(
                    "This token cannot write to Downloads: it lacks `{}`. Make a new one with all {} scopes.",
                    Action::Downloads.scope(bb),
                    text::count(access::asked(bb).len())
                )
            }
            Why::Role(repo) => {
                format!("You cannot write to {repo}, so its Downloads take no files from you.")
            }
        }
    }

    pub fn fix(&self) -> Fix {
        match self {
            Why::Scope | Why::Access(_) => Fix::NewToken,
            _ => Fix::ChoosePlace,
        }
    }

    /// What a description's editor says of `files` its host was not sent, which are kept as the change's artifacts.
    pub fn not_in_text(&self, files: &str) -> String {
        format!("{} Nothing went into the text. {files} stays with this change's artifacts.", self.reason())
    }

    /// Where a picture was not added for it.
    pub fn not_added(&self) -> String {
        match self {
            Why::NoPlace => "Pictures aren’t available here. Paste a link instead.".into(),
            why => format!("{} Nothing was added.", why.reason()),
        }
    }
}

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.reason().trim_end_matches('.'))
    }
}

impl Goes {
    /// Whether a picture added here goes up.
    pub fn takes(&self) -> bool {
        !matches!(self, Goes::Nowhere(_))
    }

    /// Whether the host may still refuse one, which it does not say before it is asked.
    pub fn may_be_refused(&self) -> bool {
        matches!(self, Goes::Host(ProviderKind::GitHub))
    }

    /// Why no picture goes up.
    pub fn why_not(&self) -> Option<&Why> {
        match self {
            Goes::Nowhere(why) => Some(why),
            _ => None,
        }
    }

    /// Why nothing goes to Downloads, where a place of one's own takes the pictures too.
    pub fn not_in_downloads(&self) -> Option<&Why> {
        match self {
            Goes::Own { rest: Err(why), .. } => Some(why),
            _ => self.why_not(),
        }
    }

    pub fn fix(&self) -> Option<Fix> {
        self.why_not().map(Why::fix)
    }

    /// The whole of it, for the connection's row and the command line.
    pub fn says(&self) -> String {
        let stay = crate::notice::capitalised(STAY);
        match self {
            Goes::Host(kind) => {
                format!("Nothing to set up: {} takes pictures and recordings itself.", kind.label())
            }
            Goes::Own { place, rest } => match rest {
                Ok(()) => format!("Your own place: {place}. Files it cannot take go to Downloads."),
                Err(Why::Off | Why::NoPlace) => format!("Your own place: {place}."),
                Err(why) => format!(
                    "Your own place: {place}. Files it cannot take do not go to Downloads. {}",
                    why.reason()
                ),
            },
            Goes::Downloads { free } if free.is_empty() => {
                "Pictures and artifacts go to the repository's Downloads.".into()
            }
            Goes::Downloads { free } => format!(
                "Pictures and artifacts go to the repository's Downloads. Not in {}, on Bitbucket's Free plan: there {STAY}.",
                text::and(&free.iter().map(String::as_str).collect::<Vec<_>>())
            ),
            Goes::Nowhere(Why::Off | Why::Chosen) => format!("Off. {stay}."),
            Goes::Nowhere(why @ (Why::Scope | Why::NoPlace | Why::Access(_))) => why.reason(),
            Goes::Nowhere(why) => format!("{} {stay}.", why.reason()),
        }
    }

    /// One line, for the first run.
    pub fn line(&self) -> String {
        match self {
            Goes::Downloads { free } if free.is_empty() => {
                "Pictures and artifacts you add go to the repository's Downloads, for whoever can read it."
                    .into()
            }
            Goes::Downloads { free } => format!(
                "Pictures and artifacts you add go to the repository's Downloads, but not on the Free plan of {}.",
                text::and(&free.iter().map(String::as_str).collect::<Vec<_>>())
            ),
            Goes::Nowhere(Why::Free(all)) => {
                let on = on_free(all).replace("Bitbucket's", "the");
                format!("{on}, so {STAY}.")
            }
            Goes::Nowhere(Why::Scope) => {
                "This token cannot write to Downloads, so pictures stay on this computer.".into()
            }
            Goes::Nowhere(Why::Off | Why::Chosen) => format!("{}.", crate::notice::capitalised(STAY)),
            other => other.says(),
        }
    }

    /// The picture button's tooltip.
    pub fn on_button(&self) -> String {
        match self {
            Goes::Host(_) => "Add a picture".into(),
            Goes::Own { .. } => "Add a picture. It goes to your own place.".into(),
            Goes::Downloads { .. } => "Add a picture. It goes to the repository's Downloads.".into(),
            Goes::Nowhere(Why::NoPlace) => "Pictures aren’t available here".into(),
            Goes::Nowhere(why) => why.reason(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn conn(name: &str, more: serde_json::Value) -> Connection {
        let mut c = json!({"name": name, "provider": "bitbucket"});
        c.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value(c).unwrap()
    }

    fn at(c: &Connection) -> Goes {
        of(c, None, At::Repository("acme/webapp"))
    }

    /// Nothing the person did not choose sends a file anywhere they did not name.
    #[test]
    fn downloads_is_the_default_only_where_no_other_place_was_named() {
        let puts = |more| puts_in_downloads(&conn("goes-default", more), None);
        assert!(puts(json!({})));
        assert!(!puts(json!({"downloads": false})));
        assert!(!puts(json!({"artifacts": {"run": "up"}})), "a page the own place refuses is not made wider");
        assert!(puts(json!({"artifacts": {"run": "up"}, "downloads": true})));
        assert!(!puts(json!({"artifacts": "none"})));
        assert!(!puts(json!({"artifacts": "browser"})));
        assert!(!puts(json!({"provider": "github", "downloads": true})));
        assert!(!puts(json!({"host": "git.acme.test"})), "a Bitbucket server is not Bitbucket Cloud");
        assert!(puts(json!({"host": "api.bitbucket.org"})), "named, it is the same host");
        let link: Link =
            serde_json::from_value(json!({"connection": "goes-default", "account": {"id": "{a}"}})).unwrap();
        assert!(!puts_in_downloads(&conn("goes-default", json!({})), Some(&link)));
        assert!(puts_in_downloads(&conn("goes-other", json!({})), Some(&link)));
    }

    #[test]
    fn each_cause_has_its_words_and_its_button() {
        let id = "goes-causes";
        let c = conn(id, json!({}));
        access::forget(id);
        assert!(at(&c).takes() && at(&c).fix().is_none());
        assert!(at(&c).on_button().contains("Downloads"));

        access::scopes(id, vec!["write:pullrequest:bitbucket".into()]);
        let lacks = at(&c);
        assert_eq!(lacks, Goes::Nowhere(Why::Scope));
        assert_eq!(
            lacks.says(),
            "This token cannot write to Downloads: it lacks `write:repository:bitbucket`. Make a new one with all seven scopes."
        );
        assert_eq!(lacks.fix(), Some(Fix::NewToken));

        access::scopes(id, vec!["write:repository:bitbucket".into()]);
        assert!(at(&c).takes());
        access::downloads(id, "acme", false);
        let free = at(&c);
        assert_eq!(free, Goes::Nowhere(Why::Free(vec!["acme".into()])));
        assert_eq!(free.fix(), Some(Fix::ChoosePlace));
        assert!(free.says().contains("Free plan") && free.says().contains("where only you see them"));
        assert!(of(&c, None, At::Repository("beta/app")).takes(), "another workspace has its own plan");
        let both = ["acme".to_string(), "beta".to_string()];
        let mixed = of(&c, None, At::Workspaces(&both));
        assert!(mixed.takes() && mixed.says().contains("Not in acme"), "{}", mixed.says());
        assert!(!of(&c, None, At::Workspaces(&both[..1])).takes());

        access::downloads(id, "acme", true);
        access::role(id, "acme/webapp", access::Role::Read);
        assert_eq!(at(&c), Goes::Nowhere(Why::Role("acme/webapp".into())));
        access::forget(id);

        let off = at(&conn(id, json!({"downloads": false})));
        assert_eq!(off.says(), "Off. Pictures stay on this computer, where only you see them.");
        let gh = at(&conn(id, json!({"provider": "github"})));
        assert!(gh.takes() && gh.fix().is_none());
        for named in ["none", "browser"] {
            let off = at(&conn(id, json!({"provider": "github", "artifacts": named})));
            assert_eq!(off, Goes::Nowhere(Why::Chosen), "an upload to GitHub cannot be taken back");
        }
        assert!(at(&conn(id, json!({"provider": "github", "host": "github.com"}))).takes());
        assert!(!at(&conn(id, json!({"provider": "github", "host": "git.acme.test"}))).takes());
    }

    #[test]
    fn an_own_place_says_what_becomes_of_what_it_refuses() {
        let id = "goes-own";
        access::forget(id);
        let says = |more| at(&conn(id, more)).says();
        assert_eq!(says(json!({"artifacts": {"run": "up shots"}})), "Your own place: `up shots`.");
        let both = json!({"artifacts": {"run": "up shots"}, "downloads": true});
        assert_eq!(says(both.clone()), "Your own place: `up shots`. Files it cannot take go to Downloads.");
        access::downloads(id, "acme", false);
        assert!(says(both).contains("do not go to Downloads. acme is on Bitbucket's Free plan"));
        access::forget(id);
    }
}
