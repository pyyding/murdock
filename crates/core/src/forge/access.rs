use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{LazyLock, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use super::ProviderKind;
use crate::now;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    ReadPrs,
    Account,
    Repositories,
    Members,
    Builds,
    Approve,
    RequestChanges,
    Comment,
    EditText,
    Reviewers,
    Draft,
    CreatePr,
    Retarget,
    Merge,
    Decline,
    Stacks,
    StartCi,
    CiLogs,
    RepoRules,
    MergeChecks,
    BuildStatus,
    Downloads,
    Pictures,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Read,
    Write,
    Admin,
}

impl Role {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "read" => Some(Role::Read),
            "write" => Some(Role::Write),
            "admin" => Some(Role::Admin),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Role::Read => "read",
            Role::Write => "write",
            Role::Admin => "admin",
        }
    }
}

pub struct Need {
    pub action: Action,
    pub label: &'static str,
    pub what: &'static str,
    pub bitbucket: &'static str,
    pub github: &'static str,
    pub gitlab: &'static str,
    pub role: Role,
}

pub const NEEDS: &[Need] = &[
    Need {
        action: Action::ReadPrs,
        label: "Read pull requests",
        what: "the list, a pull request's page and its comments",
        bitbucket: "read:pullrequest:bitbucket",
        github: "Pull requests: Read",
        gitlab: "Merge Request: Read",
        role: Role::Read,
    },
    Need {
        action: Action::Account,
        label: "Read your account",
        what: "which pull requests are yours",
        bitbucket: "read:user:bitbucket",
        github: "",
        gitlab: "User: Read",
        role: Role::Read,
    },
    Need {
        action: Action::Repositories,
        label: "Read repositories",
        what: "the repositories to pick from",
        bitbucket: "read:repository:bitbucket",
        github: "",
        gitlab: "Project: Read",
        role: Role::Read,
    },
    Need {
        action: Action::Members,
        label: "Read members",
        what: "people to mention and to ask for review",
        bitbucket: "read:workspace:bitbucket",
        github: "Members: Read (organization)",
        gitlab: "Member: Read",
        role: Role::Read,
    },
    Need {
        action: Action::Builds,
        label: "Read builds",
        what: "the Builds list on a change",
        bitbucket: "read:pullrequest:bitbucket",
        github: "Commit statuses: Read",
        gitlab: "Pipeline: Read; Job: Read",
        role: Role::Read,
    },
    Need {
        action: Action::MergeChecks,
        label: "Read what a merge waits for",
        what: "the approvals, builds and other rules a pull request still has to meet",
        bitbucket: "read:pullrequest:bitbucket",
        github: "Pull requests: Read",
        gitlab: "Merge Request: Read",
        role: Role::Read,
    },
    Need {
        action: Action::Approve,
        label: "Approve",
        what: "approve and take an approval back",
        bitbucket: "write:pullrequest:bitbucket",
        github: "Pull requests: Read and write",
        gitlab: "Merge Request: Approve",
        role: Role::Read,
    },
    Need {
        action: Action::RequestChanges,
        label: "Request changes",
        what: "request changes and withdraw the request",
        bitbucket: "write:pullrequest:bitbucket",
        github: "Pull requests: Read and write",
        gitlab: "",
        role: Role::Read,
    },
    Need {
        action: Action::Comment,
        label: "Comment",
        what: "post, reply, edit, delete and resolve comments",
        bitbucket: "write:pullrequest:bitbucket",
        github: "Pull requests: Read and write",
        gitlab: "Merge Request: Create, Update; Work Item: Delete",
        role: Role::Read,
    },
    Need {
        action: Action::EditText,
        label: "Edit title and description",
        what: "the title and description of a pull request",
        bitbucket: "write:pullrequest:bitbucket",
        github: "Pull requests: Read and write",
        gitlab: "Merge Request: Update",
        role: Role::Read,
    },
    Need {
        action: Action::Reviewers,
        label: "Reviewers",
        what: "add and remove reviewers",
        bitbucket: "write:pullrequest:bitbucket",
        github: "Pull requests: Read and write",
        gitlab: "Merge Request: Update",
        role: Role::Read,
    },
    Need {
        action: Action::Draft,
        label: "Draft",
        what: "mark a pull request draft or ready",
        bitbucket: "write:pullrequest:bitbucket",
        github: "Pull requests: Read and write",
        gitlab: "Merge Request: Update",
        role: Role::Read,
    },
    Need {
        action: Action::CreatePr,
        label: "Open pull requests",
        what: "push a local PR to the host",
        bitbucket: "write:pullrequest:bitbucket",
        github: "Pull requests: Read and write",
        gitlab: "Merge Request: Create",
        role: Role::Read,
    },
    Need {
        action: Action::Retarget,
        label: "Change the base",
        what: "move a pull request onto another branch (restacks)",
        bitbucket: "write:pullrequest:bitbucket",
        github: "Pull requests: Read and write",
        gitlab: "Merge Request: Update",
        role: Role::Read,
    },
    Need {
        action: Action::Merge,
        label: "Merge",
        what: "merge, and delete the merged branch",
        bitbucket: "write:pullrequest:bitbucket",
        github: "Contents: Read and write",
        gitlab: "Merge Request: Merge; Branch: Delete",
        role: Role::Write,
    },
    Need {
        action: Action::Decline,
        label: "Decline",
        what: "decline (close) a pull request",
        bitbucket: "write:pullrequest:bitbucket",
        github: "Pull requests: Read and write",
        gitlab: "Merge Request: Update",
        role: Role::Read,
    },
    Need {
        action: Action::Stacks,
        label: "Stacks",
        what: "link a stack's pull requests and merge a stack",
        bitbucket: "write:pullrequest:bitbucket",
        github: "Pull requests: Read and write",
        gitlab: "",
        role: Role::Write,
    },
    Need {
        action: Action::StartCi,
        label: "Start CI",
        what: "run a failed pipeline or workflow again",
        bitbucket: "write:pipeline:bitbucket",
        github: "Actions: Read and write",
        gitlab: "Pipeline: Create; Job: Run",
        role: Role::Write,
    },
    Need {
        action: Action::CiLogs,
        label: "CI logs",
        what: "follow a run and read its steps, their logs and failed tests (on GitHub the tests \
               are check-run annotations, which need Checks: Read — a classic token's `repo`)",
        bitbucket: "read:pipeline:bitbucket",
        github: "Actions: Read",
        gitlab: "Job: Read; Pipeline: Read",
        role: Role::Read,
    },
    Need {
        action: Action::RepoRules,
        label: "Read merge rules",
        what: "the merge strategies the repository allows; without it every strategy is offered and \
               the host may refuse one, which is why its settings pages are linked instead",
        bitbucket: "admin:repository:bitbucket",
        github: "Administration: Read",
        gitlab: "Approval Rule: Read",
        role: Role::Admin,
    },
    Need {
        action: Action::BuildStatus,
        label: "Carry builds",
        what: "say on a restacked commit that its files passed their builds, so a stack merge does \
               not build them again where the branch requires passing builds",
        bitbucket: "write:repository:bitbucket",
        github: "",
        gitlab: "",
        role: Role::Write,
    },
    Need {
        action: Action::Downloads,
        label: "Put files in Downloads",
        what: "a pull request's pictures and artifacts, where the connection has no place of its own; \
               everyone who can read the repository reads them",
        bitbucket: "write:repository:bitbucket",
        github: "",
        gitlab: "",
        role: Role::Write,
    },
    Need {
        action: Action::Pictures,
        label: "Add pictures",
        what: "pictures and recordings in a description or a comment, where the connection has no place of its own",
        bitbucket: "",
        github: "Contents: Read and write",
        gitlab: "",
        role: Role::Write,
    },
];

impl Action {
    pub fn need(self) -> &'static Need {
        NEEDS.iter().find(|n| n.action == self).expect("every action has a row")
    }

    pub fn label(self) -> &'static str {
        self.need().label
    }

    pub fn scope(self, kind: ProviderKind) -> &'static str {
        match kind {
            ProviderKind::GitHub => self.need().github,
            ProviderKind::GitLab => self.need().gitlab,
            _ => self.need().bitbucket,
        }
    }

    pub fn applies(self, kind: ProviderKind) -> bool {
        !self.scope(kind).is_empty()
    }

    pub fn is_extra(self) -> bool {
        matches!(self, Action::StartCi | Action::RepoRules)
    }

    /// Whether it lands pull requests on a branch, which has rules of its own about who may.
    pub fn lands(self) -> bool {
        matches!(self, Action::Merge | Action::Stacks)
    }

    pub fn is_baseline(self) -> bool {
        self == Action::ReadPrs
    }

    pub fn all() -> impl Iterator<Item = Action> {
        NEEDS.iter().map(|n| n.action)
    }
}

pub fn asked(kind: ProviderKind) -> Vec<&'static str> {
    let mut out: Vec<&str> = Vec::new();
    for action in Action::all().filter(|a| a.applies(kind) && !a.is_extra()) {
        for scope in action.scope(kind).split("; ") {
            if !out.contains(&scope) {
                out.push(scope);
            }
        }
    }
    out.iter().copied().filter(|s| !out.contains(&format!("{s} and write").as_str())).collect()
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

fn bitbucket_scope_in_one_spelling(scope: &str) -> String {
    let s = scope.trim().trim_end_matches(":bitbucket");
    let rename = |r: &str| match r {
        "account" => "user".to_string(),
        "team" => "workspace".to_string(),
        r => r.to_string(),
    };
    let mut parts = s.split(':');
    match (parts.next(), parts.next()) {
        (Some(l @ ("read" | "write" | "admin" | "delete")), Some(r)) => format!("{l}:{}", rename(r)),
        (Some(r), Some(l @ ("write" | "admin" | "delete"))) => format!("{l}:{}", rename(r)),
        (Some(r), None) => format!("read:{}", rename(r)),
        _ => s.to_string(),
    }
}

pub fn covers(granted: &[String], needed: &str) -> bool {
    if needed.is_empty() {
        return true;
    }
    let needed = bitbucket_scope_in_one_spelling(needed);
    let held: BTreeSet<String> = granted.iter().map(|g| bitbucket_scope_in_one_spelling(g)).collect();
    let (level, resource) = needed.split_once(':').unwrap_or(("read", needed.as_str()));
    let any = |levels: &[&str], resources: &[&str]| {
        levels.iter().any(|l| resources.iter().any(|r| held.contains(&format!("{l}:{r}"))))
    };
    match level {
        "read" => {
            any(&["read", "write", "admin"], &[resource])
                || (resource == "repository" && any(&["read", "write"], &["pullrequest"]))
        }
        "write" => any(&["write", "admin"], &[resource]),
        "admin" => any(&["admin"], &[resource]),
        _ => held.contains(&needed),
    }
}

/// How long a refusal is taken to hold. Nothing asks again by itself: after this the button is live, and
/// the next press asks. A person who got the right in between is let through, and one who did not costs
/// the host one request an hour at most.
pub const REFUSED_FOR: u64 = 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub action: Action,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required: Vec<String>,
    pub said: String,
    pub at: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scopes: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub roles: BTreeMap<String, Role>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refusals: Vec<Refusal>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub worked: BTreeSet<Action>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub wanted: BTreeSet<Action>,
    /// Per workspace, whether its plan has Downloads, and when the host said so.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub plans: BTreeMap<String, Plan>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub downloads: bool,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Granted,
    Missing(Missing),
    Untried,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    Scope(String),
    Role { repo: String, has: Role, needs: Role },
    Refused(Refusal),
}

impl Known {
    fn refusal(&self, repo: Option<&str>, action: Action) -> Option<&Refusal> {
        self.refusals.iter().find(|r| r.action == action && (r.repo.is_none() || r.repo.as_deref() == repo))
    }

    /// Whether `workspace`'s plan has Downloads, where the host said so within the hour.
    pub fn downloads_in(&self, workspace: &str) -> Option<bool> {
        self.plans.get(&workspace.to_lowercase()).map(|p| p.downloads)
    }

    fn is_off_somewhere(&self, action: Action) -> bool {
        self.refusals.iter().any(|r| r.action == action)
            || self.scopes.as_ref().is_some_and(|s| !covers(s, action.need().bitbucket))
            || self.roles.values().any(|has| *has < action.need().role)
    }

    /// What still holds at `now`.
    fn at(mut self, now: u64) -> Self {
        let (hold, lapsed): (Vec<_>, Vec<_>) =
            self.refusals.into_iter().partition(|r| now.abs_diff(r.at) < REFUSED_FOR);
        self.refusals = hold;
        self.plans.retain(|_, p| now.abs_diff(p.at) < REFUSED_FOR);
        for r in lapsed {
            if !self.is_off_somewhere(r.action) {
                self.wanted.remove(&r.action);
            }
        }
        self
    }
}

impl Status {
    pub fn is_missing(&self) -> bool {
        matches!(self, Status::Missing(_))
    }
}

static KNOWN: LazyLock<Mutex<BTreeMap<String, Known>>> = LazyLock::new(|| Mutex::new(load()));

fn store() -> Option<std::path::PathBuf> {
    crate::brand::hosts_said_dir().map(|d| d.join("access.json"))
}

fn load() -> BTreeMap<String, Known> {
    store().map(|p| crate::disk::read_kept(&p)).unwrap_or_default()
}

fn save(all: &BTreeMap<String, Known>) {
    let Some(path) = store() else { return };
    if let Err(e) = crate::disk::write_whole(&path, &serde_json::to_vec_pretty(all).unwrap_or_default()) {
        tracing::warn!(target: "murdock::http", "keeping what tokens may do: {e:#}");
    }
}

fn known() -> MutexGuard<'static, BTreeMap<String, Known>> {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner())
}

fn update_on_disk(connection: &str, f: impl Fn(&mut Known)) {
    let mut all = known();
    let before = all.get(connection).cloned().unwrap_or_default();
    let mut now = before.clone().at(crate::now());
    f(&mut now);
    if now != before {
        let _lock = store().and_then(|p| crate::disk::lock_beside(&p).ok());
        if store().is_some() {
            *all = load();
            now = all.get(connection).cloned().unwrap_or_default().at(crate::now());
            f(&mut now);
        }
        all.insert(connection.to_string(), now);
        save(&all);
    }
}

pub fn of(connection: &str) -> Known {
    known().get(connection).cloned().unwrap_or_default().at(now())
}

pub fn worked(connection: &str, repo: Option<&str>, action: Action) {
    update_on_disk(connection, |k| {
        k.worked.insert(action);
        k.refusals.retain(|r| r.action != action || (r.repo.is_some() && r.repo.as_deref() != repo));
        if !k.refusals.iter().any(|r| r.action == action) {
            k.wanted.remove(&action);
        }
    });
}

pub fn refused(
    connection: &str,
    repo: Option<&str>,
    action: Action,
    required: Vec<String>,
    granted: Option<Vec<String>>,
    said: &str,
) {
    let place = repo.map(|r| format!(" in {r}")).unwrap_or_default();
    tracing::warn!(target: "murdock::http", "{connection}: the host refused {action}{place}: {said}");
    update_on_disk(connection, |k| {
        k.wanted.insert(action);
        k.refusals.retain(|r| r.action != action || r.repo.as_deref() != repo);
        k.refusals.push(Refusal {
            action,
            repo: repo.map(str::to_string),
            required: required.clone(),
            said: said.to_string(),
            at: now(),
        });
        if let Some(g) = granted.clone().filter(|g| !g.is_empty()) {
            k.scopes = Some(g);
        }
    });
}

pub fn scopes(connection: &str, granted: Vec<String>) {
    update_on_disk(connection, |k| k.scopes = Some(granted.clone()));
}

pub fn role(connection: &str, repo: &str, role: Role) {
    update_on_disk(connection, |k| {
        k.roles.insert(repo.to_string(), role);
    });
}

/// The host said whether `workspace`'s plan has Downloads.
pub fn downloads(connection: &str, workspace: &str, has: bool) {
    update_on_disk(connection, |k| {
        k.plans.insert(workspace.to_lowercase(), Plan { downloads: has, at: now() });
    });
}

pub fn forget(connection: &str) -> bool {
    let mut all = known();
    let _lock = store().and_then(|p| crate::disk::lock_beside(&p).ok());
    if store().is_some() {
        *all = load();
    }
    let had = all.remove(connection).is_some();
    if had {
        save(&all);
    }
    had
}

pub fn status(kind: ProviderKind, connection: &str, repo: Option<&str>, action: Action) -> Status {
    status_in(&of(connection), kind, repo, action)
}

fn says_its_scopes_and_roles(kind: ProviderKind) -> bool {
    kind == ProviderKind::Bitbucket
}

pub fn status_in(k: &Known, kind: ProviderKind, repo: Option<&str>, action: Action) -> Status {
    if let Some(r) = k.refusal(repo, action) {
        return Status::Missing(Missing::Refused(r.clone()));
    }
    let need = action.need();
    if says_its_scopes_and_roles(kind) {
        if let Some(granted) = &k.scopes
            && !covers(granted, need.bitbucket)
        {
            return Status::Missing(Missing::Scope(need.bitbucket.to_string()));
        }
        if let Some(repo) = repo
            && let Some(&has) = k.roles.get(repo)
            && has < need.role
        {
            return Status::Missing(Missing::Role { repo: repo.to_string(), has, needs: need.role });
        }
        if k.scopes.is_some() {
            return Status::Granted;
        }
    }
    if k.worked.contains(&action) { Status::Granted } else { Status::Untried }
}

pub fn blocked(kind: ProviderKind, connection: &str, repo: Option<&str>, action: Action) -> Option<String> {
    match status(kind, connection, repo, action) {
        Status::Missing(m) => Some(format!("{} · Settings", why(kind, action, &m))),
        _ => None,
    }
}

pub fn why(kind: ProviderKind, action: Action, m: &Missing) -> String {
    match m {
        Missing::Scope(s) => format!("Your token has no {} scope", short(s)),
        Missing::Role { repo, has, needs } => {
            format!("You have {} access to {repo}; {} needs {}", has.label(), action.label(), needs.label())
        }
        Missing::Refused(r) => {
            let place = r.repo.as_ref().map(|r| format!(" in {r}")).unwrap_or_default();
            let needs = r.required.first().map_or(action.scope(kind), |s| short(s));
            format!("{} refused this token{place}: it needs {needs}", kind.label())
        }
    }
}

pub fn fix(kind: ProviderKind, action: Action, m: &Missing) -> String {
    match m {
        Missing::Scope(s) => s.clone(),
        Missing::Role { repo, needs, .. } => format!("{} access to {repo} (ask an admin)", needs.label()),
        Missing::Refused(r) => r.required.first().cloned().unwrap_or_else(|| action.scope(kind).to_string()),
    }
}

fn short(s: &str) -> &str {
    s.trim_end_matches(":bitbucket")
}

pub fn matrix(kind: ProviderKind, connection: &str, repo: Option<&str>) -> Vec<(Action, Status)> {
    let k = of(connection);
    let mut out = Vec::new();
    for a in Action::all().filter(|a| a.applies(kind)) {
        let here = status_in(&k, kind, repo, a);
        let elsewhere: Vec<_> = match here {
            Status::Missing(Missing::Scope(_)) => Vec::new(),
            _ => k
                .refusals
                .iter()
                .filter(|r| r.action == a && r.repo.is_some() && r.repo.as_deref() != repo)
                .map(|r| (a, Status::Missing(Missing::Refused(r.clone()))))
                .collect(),
        };
        if repo.is_some() || here != Status::Untried || elsewhere.is_empty() {
            out.push((a, here));
        }
        out.extend(elsewhere);
    }
    out
}

pub fn wanting() -> Vec<String> {
    let (all, now) = (known(), now());
    all.iter().filter(|(_, k)| !(*k).clone().at(now).wanted.is_empty()).map(|(id, _)| id.clone()).collect()
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub scopes: Option<Vec<String>>,
    pub role: Option<(String, Role)>,
    pub outcomes: Vec<(Action, Outcome)>,
}

#[derive(Debug, Clone)]
pub enum Outcome {
    Worked,
    Refused { required: Vec<String>, granted: Option<Vec<String>>, said: String },
}

impl Outcome {
    pub fn of<T>(r: &anyhow::Result<T>, action: Action) -> Option<Self> {
        match r {
            Ok(_) => Some(Outcome::Worked),
            Err(e) => read_refusal(e, action).map(|(required, granted, said)| Outcome::Refused {
                required,
                granted,
                said,
            }),
        }
    }
}

impl Report {
    pub fn keep(self, connection: &str, repo: Option<&str>) {
        if let Some(g) = self.scopes {
            scopes(connection, g);
        }
        if let Some((repo, r)) = self.role {
            role(connection, &repo, r);
        }
        for (action, o) in self.outcomes {
            match o {
                Outcome::Worked => worked(connection, repo, action),
                Outcome::Refused { required, granted, said } => {
                    refused(connection, repo, action, required, granted, &said)
                }
            }
        }
    }
}

pub fn wanting_said(connection: &str) -> Option<String> {
    let k = of(connection);
    if k.wanted.is_empty() {
        return None;
    }
    let mut scope = false;
    let names: Vec<String> = (k.wanted.iter())
        .map(|a| {
            let lacks = k.scopes.as_ref().is_some_and(|g| !covers(g, a.need().bitbucket));
            let refused: Vec<&Refusal> = k.refusals.iter().filter(|r| r.action == *a).collect();
            let places: Option<Vec<&str>> = refused.iter().map(|r| r.repo.as_deref()).collect();
            match places.as_deref() {
                Some([only]) if !lacks => format!("{a} in {only}"),
                Some([first, rest @ ..]) if !lacks => format!("{a} in {first} and {} more", rest.len()),
                _ => {
                    scope = true;
                    a.label().to_string()
                }
            }
        })
        .collect();
    let way = if scope { "Settings has the scope to add" } else { "Settings says why" };
    Some(format!("{connection}'s token cannot: {}. {way}", names.join(", ")))
}

/// What a refusal of `action` says of the token or the account's role, or None where it says nothing of
/// them. A 403 is taken for that, but not for a merge: who may merge is decided per branch, so that counts
/// only where the host spoke of the token.
pub fn read_refusal(e: &anyhow::Error, action: Action) -> Option<(Vec<String>, Option<Vec<String>>, String)> {
    for cause in e.chain() {
        if let Some(r) = cause.downcast_ref::<crate::artifact_files::Refused>() {
            return r.access.clone().map(|said| (Vec::new(), None, said));
        }
        if let Some(h) = cause.downcast_ref::<murdock_bitbucket::HttpError>() {
            let counts = if action.lands() { h.refuses_the_token() } else { h.status == 403 };
            if !counts {
                return None;
            }
            let (required, granted) = h.scopes().unwrap_or_default();
            let granted = (!granted.is_empty()).then_some(granted);
            return Some((required, granted, h.message().unwrap_or_else(|| h.body.clone())));
        }
        if let Some(h) = cause.downcast_ref::<super::github::HttpError>() {
            let counts = if action.lands() { h.refuses_the_token() } else { h.forbidden() };
            return counts.then(|| (Vec::new(), None, h.message.clone()));
        }
        if let Some(h) = cause.downcast_ref::<super::gitlab::HttpError>() {
            let counts = if action.lands() { h.refuses_the_token() } else { h.status == 403 };
            return counts.then(|| (h.required(), None, h.message.clone()));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_one_row() {
        let mut seen = BTreeSet::new();
        for n in NEEDS {
            assert!(seen.insert(n.action), "{:?} twice", n.action);
        }
        let actions = serde_json::from_str::<Action>("\"?\"").unwrap_err().to_string();
        assert_eq!(actions.matches('`').count() / 2, seen.len() + 1, "one has no row: {actions}");
        assert!(!Action::RequestChanges.applies(ProviderKind::GitLab));
        assert!(Action::RequestChanges.applies(ProviderKind::GitHub));
    }

    #[test]
    fn a_new_token_is_asked_for_what_the_actions_need() {
        use crate::forge::registry;
        let bb = ProviderKind::Bitbucket;
        let copied = registry::info(bb).scope_search();
        let granted: Vec<String> = copied.split(',').map(str::to_string).collect();
        let hint = registry::info(bb).token_hint();
        for a in Action::all() {
            assert_eq!(covers(&granted, a.scope(bb)), !a.is_extra(), "{a}: {copied}");
            assert_eq!(hint.contains(a.scope(bb)), !a.is_extra(), "{a}: {hint}");
        }
        let hint = registry::info(ProviderKind::GitHub).token_hint();
        assert!(hint.contains("Contents: Read and write") && hint.contains("Actions: Read"), "{hint}");
        assert!(!hint.contains("Pull requests: Read,"), "one choice per permission: {hint}");

        let list = registry::info(ProviderKind::GitLab).scope_search();
        for a in Action::all().filter(|a| a.applies(ProviderKind::GitLab)) {
            for need in a.scope(ProviderKind::GitLab).split("; ") {
                let (resource, verbs) = need.split_once(": ").unwrap();
                for verb in verbs.split(", ") {
                    let has = list.split(['.', ';']).any(|part| {
                        part.rsplit_once(&format!("{resource}: "))
                            .is_some_and(|(_, held)| held.split(", ").any(|v| v.trim() == verb))
                    });
                    assert!(has, "{a}: {resource}: {verb}");
                }
            }
        }
    }

    #[test]
    fn a_scope_is_asked_for_once_and_never_beside_its_read_and_write_form() {
        let asked = asked(ProviderKind::GitHub);
        assert!(asked.contains(&"Pull requests: Read and write"), "{asked:?}");
        assert!(!asked.contains(&"Pull requests: Read"), "{asked:?}");
        let unique: BTreeSet<_> = asked.iter().collect();
        assert_eq!(unique.len(), asked.len(), "{asked:?}");
    }

    #[test]
    fn scopes_match_in_either_spelling_and_implied_ones_count() {
        let api = vec!["read:pullrequest:bitbucket".to_string(), "write:pullrequest:bitbucket".into()];
        assert!(covers(&api, "write:pullrequest:bitbucket"));
        assert!(covers(&api, "read:repository:bitbucket"), "a pull request scope reads its repository");
        assert!(!covers(&api, "write:repository:bitbucket"), "a pull request scope posts no build status");
        assert!(!covers(&api, "admin:repository:bitbucket"));
        assert!(!covers(&api, "read:pipeline:bitbucket"));
        let legacy = vec!["pullrequest:write".to_string(), "account".into(), "team".into()];
        assert!(covers(&legacy, "write:pullrequest:bitbucket"));
        assert!(covers(&legacy, "read:pullrequest:bitbucket"));
        assert!(covers(&legacy, "read:user:bitbucket"));
        assert!(covers(&legacy, "read:workspace:bitbucket"));
    }

    #[test]
    fn bitbucket_is_certain_once_it_has_said_and_github_waits_for_a_refusal() {
        let mut k = Known::default();
        let bb = ProviderKind::Bitbucket;
        assert_eq!(status_in(&k, bb, None, Action::Approve), Status::Untried, "nothing said yet");
        k.scopes = Some(vec!["read:pullrequest:bitbucket".into()]);
        assert_eq!(status_in(&k, bb, None, Action::ReadPrs), Status::Granted);
        assert_eq!(
            status_in(&k, bb, None, Action::Approve),
            Status::Missing(Missing::Scope("write:pullrequest:bitbucket".into()))
        );
        k.scopes = Some(vec!["write:pullrequest:bitbucket".into(), "admin:repository:bitbucket".into()]);
        k.roles.insert("acme/app".into(), Role::Write);
        assert!(matches!(
            status_in(&k, bb, Some("acme/app"), Action::RepoRules),
            Status::Missing(Missing::Role { needs: Role::Admin, .. })
        ));
        assert_eq!(status_in(&k, bb, Some("acme/app"), Action::Merge), Status::Granted);
        assert_eq!(status_in(&k, bb, Some("other/repo"), Action::RepoRules), Status::Granted);

        let gh = ProviderKind::GitHub;
        assert_eq!(status_in(&k, gh, None, Action::Approve), Status::Untried);
        k.refusals.push(Refusal {
            action: Action::Approve,
            repo: Some("acme/app".into()),
            required: vec![],
            said: "Resource not accessible".into(),
            at: 0,
        });
        assert_eq!(status_in(&k, gh, Some("acme/api"), Action::Approve), Status::Untried);
        let m = status_in(&k, gh, Some("acme/app"), Action::Approve);
        let Status::Missing(m) = m else { panic!("{m:?}") };
        assert_eq!(
            why(gh, Action::Approve, &m),
            "GitHub refused this token in acme/app: it needs Pull requests: Read and write"
        );
    }

    #[test]
    fn a_refusal_is_remembered_and_a_success_or_a_new_token_forgets_it() {
        let c = "access-test-a";
        refused(
            c,
            None,
            Action::Merge,
            vec!["write:pullrequest".into()],
            Some(vec!["read:pullrequest".into()]),
            "no",
        );
        assert_eq!(
            blocked(ProviderKind::Bitbucket, c, None, Action::Merge).as_deref(),
            Some("Bitbucket refused this token: it needs write:pullrequest · Settings")
        );
        assert!(of(c).scopes.is_some(), "the granted list is the token's whole set");
        assert!(wanting().contains(&c.to_string()));
        worked(c, None, Action::Merge);
        assert!(of(c).refusals.is_empty() && !wanting().contains(&c.to_string()));
        assert!(forget(c));
        assert_eq!(of(c), Known::default());
    }

    #[test]
    fn settings_lists_a_refusal_with_the_repository_it_was_in() {
        let (c, gh) = ("access-test-list", ProviderKind::GitHub);
        refused(c, Some("acme/app"), Action::Merge, vec![], None, "no");
        let of = |repo| -> Vec<String> {
            let rows = matrix(gh, c, repo).into_iter().filter(|(a, _)| *a == Action::Merge);
            rows.map(|(a, s)| match s {
                Status::Missing(m) => why(gh, a, &m),
                s => format!("{s:?}"),
            })
            .collect()
        };
        let there = "GitHub refused this token in acme/app: it needs Contents: Read and write";
        assert_eq!(of(None), [there]);
        assert_eq!(of(Some("acme/app")), [there]);
        assert_eq!(of(Some("acme/api")), ["Untried", there]);
        worked(c, Some("acme/api"), Action::Merge);
        assert_eq!(of(None), ["Granted", there]);
        forget(c);
    }

    #[test]
    fn the_marker_says_where_an_action_was_refused() {
        let c = "access-test-marker";
        let no = |repo, action, granted| refused(c, repo, action, vec![], granted, "no");
        let says = |what: &str| assert_eq!(wanting_said(c), Some(format!("{c}'s token cannot: {what}")));
        no(Some("acme/app"), Action::Merge, None);
        says("Merge in acme/app. Settings says why");
        no(Some("acme/api"), Action::Merge, None);
        no(Some("acme/api"), Action::Approve, None);
        says("Approve in acme/api, Merge in acme/app and 1 more. Settings says why");
        worked(c, Some("acme/api"), Action::Approve);
        worked(c, Some("acme/api"), Action::Merge);
        says("Merge in acme/app. Settings says why");
        worked(c, Some("acme/app"), Action::Merge);
        assert_eq!(wanting_said(c), None);

        no(Some("acme/app"), Action::Merge, Some(vec!["read:pullrequest".into()]));
        says("Merge. Settings has the scope to add");
        forget(c);
        no(None, Action::Merge, None);
        says("Merge. Settings has the scope to add");
        forget(c);
    }

    #[test]
    fn a_403_is_a_refusal_and_a_rate_limit_is_not() {
        let e: anyhow::Error = murdock_bitbucket::HttpError {
            status: 403,
            url: String::new(),
            body: r#"{"error":{"message":"no","detail":{"required":["pullrequest:write"],"granted":["pullrequest"]}}}"#
                .into(),
        }
        .into();
        let (required, granted, said) = read_refusal(&e, Action::Merge).unwrap();
        assert_eq!(
            (required, granted, said.as_str()),
            (vec!["pullrequest:write".to_string()], Some(vec!["pullrequest".to_string()]), "no")
        );
        let limited: anyhow::Error =
            super::super::github::HttpError { status: 403, message: "API rate limit exceeded".into() }.into();
        assert!(read_refusal(&limited, Action::Approve).is_none());
        let expired: anyhow::Error =
            murdock_bitbucket::HttpError { status: 401, url: String::new(), body: String::new() }.into();
        assert!(read_refusal(&expired, Action::Approve).is_none());
    }
}
