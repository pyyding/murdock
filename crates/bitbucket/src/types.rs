//! The shapes Bitbucket answers with outside the pull request group: accounts, workspaces,
//! repositories, and the page every list comes wrapped in. Fields are what the host sends,
//! with the ones a response may leave out optional — a list entry carries less than a `GET`
//! of the same thing, and an older record less than a new one.

use murdock_host_text::HostText;
use serde::{Deserialize, Serialize};

/// One page of a list. Bitbucket paginates with an absolute `next` URL.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page<T> {
    #[serde(default = "Vec::new")]
    pub values: Vec<T>,
    pub next: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Href {
    pub href: String,
}

/// A user or a team account. Bitbucket never sends an email; `uuid` is how the same account is
/// recognised across responses, and `account_id` is what a mention is written with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub uuid: Option<String>,
    pub account_id: Option<String>,
    pub display_name: Option<String>,
    pub nickname: Option<String>,
    /// `user`, `team`, or `app_user`.
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    pub links: Option<AccountLinks>,
}

impl Account {
    /// The name the host shows for the account.
    pub fn name(&self) -> String {
        self.display_name.clone().or_else(|| self.nickname.clone()).unwrap_or_else(|| "?".into())
    }

    /// Where the picture is. Bitbucket always answers with one — an uploaded photograph, a
    /// Gravatar, or its own initials PNG — so "has no picture" is not a state that arrives.
    pub fn avatar(&self) -> Option<String> {
        Some(self.links.as_ref()?.avatar.as_ref()?.href.clone())
    }

    /// The text that mentions this account in a comment or description, `@{account_id}`: what
    /// Bitbucket's markdown takes and renders as the name, and what notifies the person. A
    /// response without the account id (an old comment's author) cannot be mentioned from.
    pub fn mention(&self) -> Option<String> {
        self.account_id.as_ref().map(|id| format!("@{{{id}}}"))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountLinks {
    pub avatar: Option<Href>,
}

/// One entry of `GET …/effective-default-reviewers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefaultReviewer {
    pub user: Account,
}

/// One entry of `GET /workspaces`, and the answer to `GET /workspaces/{slug}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub slug: String,
    pub links: Option<AccountLinks>,
}

impl Workspace {
    /// The workspace's logo, where one was uploaded; Bitbucket serves an initials picture
    /// otherwise, so like an account's this always answers.
    pub fn avatar(&self) -> Option<String> {
        Some(self.links.as_ref()?.avatar.as_ref()?.href.clone())
    }
}

/// One entry of `GET /workspaces/{slug}/members`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceMembership {
    pub user: Account,
}

/// One entry of `GET /repositories/{workspace}`, and the answer to `GET /repositories/{ws}/{slug}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repository {
    /// Empty on the short form a pull request's endpoint carries, which names the repository
    /// by `full_name` alone.
    #[serde(default)]
    pub slug: String,
    pub name: Option<String>,
    pub full_name: Option<String>,
    pub updated_on: Option<String>,
    pub mainbranch: Option<Branch>,
    pub links: Option<RepositoryLinks>,
}

impl Repository {
    pub fn avatar(&self) -> Option<String> {
        Some(self.links.as_ref()?.avatar.as_ref()?.href.clone())
    }

    /// The clone address of one protocol, `ssh` or `https`.
    pub fn clone_url(&self, protocol: &str) -> Option<String> {
        self.links.as_ref()?.clone.iter().find(|c| c.name == protocol).map(|c| c.href.clone())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryLinks {
    #[serde(default)]
    pub clone: Vec<CloneLink>,
    pub avatar: Option<Href>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloneLink {
    pub name: String,
    pub href: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Branch {
    pub name: String,
}

/// `GET /refs/branches/{name}`: a branch with the merge strategies the repository allows into
/// it (`merge_commit`, `squash`, `fast_forward`, `squash_fast_forward`, `rebase_fast_forward`,
/// `rebase_merge`). Readable with `read:repository`, unlike
/// the branch restrictions, which take admin.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchRules {
    #[serde(default)]
    pub merge_strategies: Vec<String>,
}

/// `GET /pullrequests/{id}/mergeability/checks`: what the merge endpoint looks at before it
/// merges, each with whether it stands in the way now. Takes `read:pullrequest`, no admin.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MergeChecks {
    #[serde(default)]
    pub values: Vec<MergeCheck>,
}

/// One of them. `kind` says which: `pullrequest_state_check`, `current_user_permission_check`,
/// `git_mergeability_check`, `standard_merge_check` (one per branch restriction, named by
/// `check.kind`), `custom_pre_merge_check`, `custom_on_merge_check`, `merge_queue_check`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MergeCheck {
    #[serde(rename = "type")]
    pub kind: String,
    /// `PASSED`, `FAILED`, `PENDING`, `SKIPPED` or `UNKNOWN`.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub blocking: bool,
    pub state: Option<String>,
    pub check: Option<serde_json::Value>,
    pub requirement: Option<serde_json::Value>,
    pub observed: Option<serde_json::Value>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitRef {
    pub hash: String,
    /// Only where `fields` asked for it.
    pub date: Option<String>,
}

/// Something a person wrote, two ways: the markdown they typed (`raw`) and the host's own
/// rendering of it (`html`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Content {
    pub raw: Option<String>,
    pub html: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mention_is_the_account_id_in_braces() {
        let a: Account = serde_json::from_str(
            r#"{"uuid":"{1-2}","account_id":"712020:00000000","display_name":"Grace Hopper","type":"user"}"#,
        )
        .unwrap();
        assert_eq!(a.mention().as_deref(), Some("@{712020:00000000}"));
        assert_eq!(a.name(), "Grace Hopper");
        let anonymous: Account = serde_json::from_str(r#"{"display_name":"Old Author"}"#).unwrap();
        assert_eq!(anonymous.mention(), None, "no account id, no mention");
    }
}

/// One row of `GET /user/workspaces`: a workspace the account is in, and its role there.
#[derive(Debug, Clone, Deserialize)]
pub struct UserWorkspace {
    pub workspace: Workspace,
}

#[cfg(test)]
mod user_workspaces {
    use super::*;

    /// The shape Bitbucket answers `GET /user/workspaces` with, read off a real answer
    /// (2026-12-07): the workspace nested under each row.
    #[test]
    fn reads_the_nested_workspace() {
        let page: Page<UserWorkspace> = serde_json::from_str(
            r#"{"values":[{"type":"workspace_access","administrator":true,"workspace":{"type":"workspace_base","uuid":"{x}","slug":"acme","links":{}}}],"pagelen":10,"size":1,"page":1}"#,
        )
        .unwrap();
        assert_eq!(page.values[0].workspace.slug, "acme");
    }
}

/// `POST /commit/{sha}/statuses/build`, for a build that passed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PassingBuild {
    pub key: String,
    pub name: HostText,
    pub description: HostText,
    pub url: String,
}

impl PassingBuild {
    pub fn body(&self) -> serde_json::Value {
        serde_json::json!({
            "key": self.key,
            "state": "SUCCESSFUL",
            "name": self.name,
            "description": self.description,
            "url": self.url,
        })
    }
}
