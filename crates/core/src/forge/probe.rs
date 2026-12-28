use std::fmt;

use super::bitbucket::Bitbucket;
use super::github::GitHub;
use super::gitlab::GitLab;
use super::{ErrorKind, ProviderKind};
use crate::config::{ProviderAuth, RepoRef};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub name: String,
    pub workspaces: Vec<String>,
    pub workspaces_note: Option<String>,
    /// What the token may do, on a host that says.
    pub scopes: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeError {
    Incomplete(String),
    Rejected,
    MissingScopes { required: Vec<String>, granted: Vec<String> },
    WorkspaceHidden { workspace: String, visible: Vec<String> },
    RepoHidden(String),
    Unanswered { says: &'static str, detail: String },
    Other(String),
}

impl ProbeError {
    pub(super) fn unanswered(e: &anyhow::Error) -> Self {
        let detail = format!("{e:#}");
        match ErrorKind::of(e) {
            ErrorKind::Network => ProbeError::Unanswered { says: "No connection to the host", detail },
            ErrorKind::Timeout => ProbeError::Unanswered { says: "The host did not answer in time", detail },
            ErrorKind::Host => ProbeError::Unanswered { says: "The host answered with an error", detail },
            _ => ProbeError::Other(detail),
        }
    }

    pub fn detail(&self) -> Option<&str> {
        match self {
            ProbeError::Unanswered { detail, .. } => Some(detail),
            _ => None,
        }
    }
}

impl fmt::Display for ProbeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProbeError::Incomplete(what) => write!(f, "{what}"),
            ProbeError::Rejected => write!(
                f,
                "credentials rejected: check the token, and that the email is the account it belongs to"
            ),
            ProbeError::MissingScopes { required, granted } => {
                if required.is_empty() {
                    write!(f, "the token is missing a scope; create it with the scopes listed above")
                } else {
                    write!(f, "the token has no `{}` scope", required.join("`, `"))?;
                    if !granted.is_empty() {
                        write!(f, " (it has: {})", granted.join(", "))?;
                    }
                    write!(f, "; create a token with the scopes listed above")
                }
            }
            ProbeError::WorkspaceHidden { workspace, visible } => {
                write!(f, "workspace `{workspace}` is not visible to this token")?;
                if !visible.is_empty() {
                    write!(f, " (it sees: {})", visible.join(", "))?;
                }
                Ok(())
            }
            ProbeError::RepoHidden(repo) => write!(f, "repository `{repo}` is not readable with this token"),
            ProbeError::Unanswered { says, .. } => write!(f, "{says}, so the token was not checked"),
            ProbeError::Other(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for ProbeError {}

pub fn probe(
    kind: ProviderKind,
    auth: &ProviderAuth,
    repo: Option<&RepoRef>,
) -> Result<Identity, ProbeError> {
    if let Some(team) = super::fake::team() {
        team.answers("probe").map_err(|e| ProbeError::unanswered(&e))?;
        let name = team.me.unwrap_or_else(|| "Ada".into());
        let scopes = super::fake::scopes(kind);
        return Ok(Identity { name, workspaces: vec!["acme".into()], workspaces_note: None, scopes });
    }
    if crate::brand::fake_host() {
        return match super::fake::arranged().iter().any(|(call, ..)| call == "probe") {
            true => Err(ProbeError::Rejected),
            false => Ok(Identity {
                name: "Ada".into(),
                workspaces: vec!["acme".into()],
                workspaces_note: None,
                scopes: super::fake::scopes(kind),
            }),
        };
    }
    match kind {
        ProviderKind::Bitbucket => Bitbucket::probe(auth, repo),
        ProviderKind::GitHub => GitHub::probe(auth, repo),
        ProviderKind::GitLab => GitLab::probe(auth, repo),
        ProviderKind::Local => Err(ProbeError::Incomplete("a local repository has no account".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_name_what_to_fix() {
        let e = ProbeError::MissingScopes {
            required: vec!["pullrequest".into()],
            granted: vec!["account".into()],
        };
        assert_eq!(
            e.to_string(),
            "the token has no `pullrequest` scope (it has: account); create a token with the scopes listed above"
        );
        let e = ProbeError::WorkspaceHidden { workspace: "acme".into(), visible: vec!["me".into()] };
        assert_eq!(e.to_string(), "workspace `acme` is not visible to this token (it sees: me)");
        assert!(matches!(
            probe(ProviderKind::Local, &ProviderAuth::default(), None),
            Err(ProbeError::Incomplete(_))
        ));
    }
}
