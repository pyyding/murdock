use std::fmt;
use std::sync::Arc;

use super::bitbucket::Bitbucket;
use super::cache::Cached;
use super::fake::FakeForge;
use super::github::GitHub;
use super::gitlab::GitLab;
use super::{Forge, ProviderKind, access};
use crate::config::{Config, Connection, NoConnection, RepoRef, Unusable};

pub const FORGE_ENV: &str = crate::env_var!("FORGE");

pub struct ProviderInfo {
    pub kind: ProviderKind,
    pub label: &'static str,
    pub api_host: Option<&'static str>,
    pub hourly_limit: Option<usize>,
    pub token_url: &'static str,
    hint: &'static str,
    copy: &'static str,
    search: &'static str,
    pub needs_email: bool,
    /// An account here is an Atlassian account, the one Jira signs in with too.
    pub atlassian: bool,
}

const SCOPES_PLACEHOLDER: &str = "{scopes}";

impl ProviderInfo {
    pub fn token_steps(&self) -> String {
        self.hint.replace(SCOPES_PLACEHOLDER, &access::asked(self.kind).join(", "))
    }

    pub fn token_hint(&self) -> String {
        format!("{} {}", self.token_steps(), self.copy).trim_end().to_string()
    }

    /// What the scope is for that asks for more than it is used for. Every push is the person's own `git`.
    pub fn scope_note(&self) -> Option<String> {
        (self.kind == ProviderKind::Bitbucket).then(|| {
            format!(
                "`write:repository` puts your pictures in the repository's Downloads. It also allows pushing code, \
                 which {} never does with a token. Without it, pictures stay on this computer.",
                crate::brand::NAME
            )
        })
    }

    pub fn scope_search(&self) -> String {
        self.search.replace(SCOPES_PLACEHOLDER, &access::asked(self.kind).join(","))
    }
}

pub const PROVIDERS: &[ProviderInfo] = &[
    ProviderInfo {
        kind: ProviderKind::Bitbucket,
        label: "Bitbucket",
        api_host: Some("api.bitbucket.org:443"),
        hourly_limit: Some(1000),
        token_url: "https://id.atlassian.com/manage-profile/security/api-tokens",
        hint: "\"Create API token with scopes\" → Bitbucket → {scopes}. Unscoped tokens are rejected.",
        copy: "Copy scope names gives them to the scope search.",
        search: SCOPES_PLACEHOLDER,
        needs_email: true,
        atlassian: true,
    },
    ProviderInfo {
        kind: ProviderKind::GitHub,
        label: "GitHub",
        api_host: Some("api.github.com:443"),
        hourly_limit: Some(5000),
        token_url: "https://github.com/settings/tokens?type=beta",
        hint: "Fine-grained token with {scopes}. Grant access to each repository you want to use.",
        copy: "",
        search: "",
        needs_email: false,
        atlassian: false,
    },
    ProviderInfo {
        kind: ProviderKind::GitLab,
        label: "GitLab",
        api_host: Some("gitlab.com:443"),
        hourly_limit: Some(7200),
        token_url: "https://gitlab.com/-/user_settings/personal_access_tokens",
        hint: "Fine-grained token: choose your group under Group and project access, then tick its \
               permissions. A classic token with the api scope covers them all.",
        copy: "Copy lists the permissions.",
        search: "Group and project: Group: Read; Project: Read; Code: Download, Push; Repository: Read; \
                 Branch: Read, Create, Delete; Commit: Read; Merge Request: Read, Create, Update, Delete, \
                 Approve, Merge, Subscribe; Approval Rule: Read; Work Item: Read, Create, Update, Delete; \
                 Label: Read; Member: Read; Markdown Upload: Create, Read; Pipeline: Read, Create, Update; \
                 Job: Read, Run. User: User: Read; Project: Read; Personal Access Token: Read; \
                 Merge Request: Read; Work Item: Read.",
        needs_email: false,
        atlassian: false,
    },
];

pub fn info(kind: ProviderKind) -> &'static ProviderInfo {
    if kind == ProviderKind::Local {
        return &ProviderInfo {
            kind: ProviderKind::Local,
            label: "local",
            api_host: None,
            hourly_limit: None,
            token_url: "",
            hint: "Local repositories do not use an account",
            copy: "",
            search: "",
            needs_email: false,
            atlassian: false,
        };
    }
    PROVIDERS.iter().find(|p| p.kind == kind).expect("every hosted ProviderKind has an entry")
}

#[derive(Debug)]
pub enum ConnectError {
    NoProviderConfigured,
    ProviderNotConfigured(ProviderKind),
    Invalid(String, String),
    Ambiguous(Vec<String>),
    /// The repository's own connection cannot read it now; no other is asked in its place.
    Unusable(RepoRef, String, Unusable),
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConnectError::NoProviderConfigured => write!(f, "no provider configured"),
            ConnectError::ProviderNotConfigured(k) => write!(f, "no credentials for {k} in config"),
            ConnectError::Invalid(id, why) => write!(f, "connection `{id}` is incomplete: {why}"),
            ConnectError::Ambiguous(ids) => write!(
                f,
                "several connections could read this repository ({}); set `connection` on its [[repos]] entry",
                ids.join(", ")
            ),
            ConnectError::Unusable(repo, id, why) => {
                f.write_str(&NoConnection::Unusable(id.clone(), *why).says(repo))
            }
        }
    }
}

impl std::error::Error for ConnectError {}

/// What reads `repo` where no host is asked: git alone.
pub fn local(repo: &RepoRef) -> Arc<dyn Forge> {
    Arc::new(super::local::LocalForge { unasked: !repo.is_local() })
}

pub fn connect_checkout(cfg: &Config, repo: &RepoRef) -> Result<Arc<dyn Forge>, ConnectError> {
    match connect(cfg, repo) {
        Err(
            ConnectError::NoProviderConfigured
            | ConnectError::ProviderNotConfigured(_)
            | ConnectError::Ambiguous(_)
            | ConnectError::Unusable(..),
        ) => Ok(local(repo)),
        other => other,
    }
}

pub fn connect(cfg: &Config, repo: &RepoRef) -> Result<Arc<dyn Forge>, ConnectError> {
    if repo.is_local() {
        return Ok(local(repo));
    }
    if crate::brand::fake_host() {
        let fake = FakeForge::of_repo(repo.provider.unwrap_or(ProviderKind::Bitbucket), repo);
        return Ok(match cfg.connection_of(repo) {
            Ok(conn) => fake_through(fake, &conn, repo),
            Err(NoConnection::Unusable(id, why)) => {
                return Err(ConnectError::Unusable(repo.clone(), id, why));
            }
            Err(_) => Arc::new(fake_cached(fake).of(repo)),
        });
    }
    let conn = match cfg.connection_of(repo) {
        Ok(c) => c,
        Err(NoConnection::Missing) => {
            return Err(match repo.provider.or_else(|| cfg.picked(repo).and_then(|r| r.repo.provider)) {
                Some(kind) => ConnectError::ProviderNotConfigured(kind),
                None => ConnectError::NoProviderConfigured,
            });
        }
        Err(NoConnection::Ambiguous(candidates)) => {
            return Err(ConnectError::Ambiguous(candidates.iter().map(Connection::id).collect()));
        }
        Err(NoConnection::Unusable(id, why)) => return Err(ConnectError::Unusable(repo.clone(), id, why)),
    };
    connect_with(&conn, repo)
}

pub fn connect_with(conn: &Connection, repo: &RepoRef) -> Result<Arc<dyn Forge>, ConnectError> {
    if repo.is_local() {
        return Ok(local(repo));
    }
    if crate::brand::fake_host() {
        return Ok(fake_through(FakeForge::of_repo(conn.provider, repo), conn, repo));
    }
    let kind = conn.provider;
    let forge: Arc<dyn Forge> = match kind {
        ProviderKind::Bitbucket => Arc::new(
            Bitbucket::from_auth(repo.clone(), &conn.auth)
                .map_err(|e| ConnectError::Invalid(conn.id(), format!("{e:#}")))?,
        ),
        ProviderKind::Local => local(repo),
        ProviderKind::GitHub => Arc::new(
            GitHub::from_auth(repo.clone(), &conn.auth)
                .map_err(|e| ConnectError::Invalid(conn.id(), format!("{e:#}")))?,
        ),
        ProviderKind::GitLab => Arc::new(
            GitLab::from_auth(repo.clone(), &conn.auth)
                .map_err(|e| ConnectError::Invalid(conn.id(), format!("{e:#}")))?,
        ),
    };
    Ok(Arc::new(Cached::new(forge).for_connection(conn.id(), repo)))
}

fn fake_through(fake: FakeForge, conn: &Connection, repo: &RepoRef) -> Arc<dyn Forge> {
    Arc::new(fake_cached(fake).for_connection(conn.id(), repo))
}

/// Through the cache like any host, as the cache dates what it serves and the window takes the copy
/// asked for last (`AsOf`): an undated one is older than all it holds, so a write would never show.
fn fake_cached(fake: FakeForge) -> Cached {
    if super::fake::measuring() {
        return Cached::new(Arc::new(fake));
    }
    let zero = std::time::Duration::ZERO;
    Cached::with_ttl(Arc::new(fake), zero).with_backoff(zero)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(text: &str) -> Config {
        Config::parse(text).unwrap()
    }

    fn repo(provider: Option<ProviderKind>) -> RepoRef {
        RepoRef { provider, workspace: "acme".into(), repo: "widgets".into() }
    }

    #[test]
    fn a_hint_names_the_scopes_to_tick_only_through_the_placeholder() {
        for p in PROVIDERS.iter().filter(|p| p.kind != ProviderKind::GitLab) {
            for scope in access::asked(p.kind) {
                for text in [p.hint, p.copy, p.search] {
                    assert!(!text.contains(scope), "{:?} writes {scope} itself: {text}", p.kind);
                }
            }
        }
    }

    #[test]
    fn no_provider_is_a_setup_error() {
        assert!(matches!(connect(&cfg(""), &repo(None)), Err(ConnectError::NoProviderConfigured)));
    }

    #[test]
    fn remote_provider_without_credentials() {
        let c = cfg("[[connections]]\nprovider = \"bitbucket\"\nemail = \"e\"\ntoken = \"t\"\n");
        assert!(matches!(
            connect(&c, &repo(Some(ProviderKind::GitHub))),
            Err(ConnectError::ProviderNotConfigured(ProviderKind::GitHub))
        ));
    }

    #[test]
    fn github_is_registered_and_connects() {
        let c = cfg("[[connections]]\nprovider = \"github\"\ntoken = \"t\"\n");
        assert_eq!(connect(&c, &repo(None)).unwrap().kind(), ProviderKind::GitHub);
    }

    #[test]
    fn repos_entry_disambiguates() {
        let c = cfg(
            "[[connections]]\nprovider = \"bitbucket\"\nemail = \"e\"\ntoken = \"t\"\n[[connections]]\nprovider = \"github\"\ntoken = \"t\"\n\
             [[repos]]\nprovider = \"bitbucket\"\nworkspace = \"acme\"\nrepo = \"widgets\"\n",
        );
        assert!(connect(&c, &repo(None)).is_ok());
        let other = RepoRef { provider: None, workspace: "x".into(), repo: "y".into() };
        assert!(matches!(connect(&c, &other), Err(ConnectError::Ambiguous(_))));
    }

    #[test]
    fn bitbucket_without_email_is_invalid() {
        let c = cfg("[[connections]]\nprovider = \"bitbucket\"\ntoken = \"t\"\n");
        assert!(matches!(connect(&c, &repo(None)), Err(ConnectError::Invalid(_, _))));
    }
}
