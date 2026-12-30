use std::collections::HashMap;
use std::sync::OnceLock;

use anyhow::{Context, Result};
use murdock_bitbucket::pull_requests::{
    self as pr, ListQuery, Merge, Merged, NewComment, NewPullRequest, PullRequestUpdate,
};
use murdock_bitbucket::types::{Account, Content, PassingBuild, Workspace};
use murdock_bitbucket::{Client, HostText, PullRequests};
pub use murdock_bitbucket::{DEFAULT_BASE_URL, HttpError, Timeouts};

use super::Capabilities;
use super::access::Role;
use super::directory::RepoSummary;
use super::filter::{Filter, Status};
use super::probe::{Identity, ProbeError};
use super::rules::MergeRules;
use super::{
    Asked, Build, BuildState, CarriedBuild, Comment, CommentOn, CreatePr, Declined, Forge, InlineAnchor,
    Member, MergeAnswer, MergeRequest, MergeStrategy, Person, Posting, PrState, ProviderKind, PullRequest,
    RanOn, Reviewer, Tracker, Unasked, charts, markup,
};
use crate::config::{ProviderAuth, RepoRef};

/// Bitbucket's list leaves out the participants, and with them the approvals, unless asked for. The head's
/// date says whether it came after a verdict.
const LIST_FIELDS: &str = "+values.participants,+values.source.commit.date";

const BRANCHES_PER_QUERY: usize = 15;

const MERGE_POLLS: usize = 10;

pub struct Bitbucket {
    client: Client,
    repo: RepoRef,
    email: String,
    account: OnceLock<Option<Account>>,
    workspace: OnceLock<Option<Workspace>>,
    repository: OnceLock<Option<String>>,
    rules: OnceLock<Option<murdock_bitbucket::types::BranchRules>>,
    learnt: OnceLock<super::access::Report>,
    role: OnceLock<Role>,
}

fn stands_for_branch_over(pr: &PullRequest, held: &PullRequest) -> bool {
    pr.state == PrState::Open && held.state != PrState::Open
}

fn summary(workspace: &str, r: murdock_bitbucket::types::Repository) -> RepoSummary {
    RepoSummary {
        repo: RepoRef {
            provider: Some(ProviderKind::Bitbucket),
            workspace: workspace.to_string(),
            repo: r.slug.clone(),
        },
        ssh_url: r.clone_url("ssh"),
        https_url: r.clone_url("https"),
        avatar: r.avatar(),
        name: r.name.clone().unwrap_or(r.slug),
        changed: r.updated_on,
    }
}

impl Bitbucket {
    /// Mine on the repository. One that may write is kept, a lesser or an unread one is asked for again.
    fn role(&self) -> Option<Role> {
        let (ws, slug) = (&self.repo.workspace, &self.repo.repo);
        if let Some(role) = self.role.get() {
            return Some(*role);
        }
        let said = self
            .client
            .repository_permission(ws, slug)
            .inspect_err(|e| tracing::debug!(target: "murdock::http", "role on {ws}/{slug} not read: {e:#}"));
        let role = Role::parse(&said.ok()??)?;
        if role >= Role::Write {
            let _ = self.role.set(role);
        }
        Some(role)
    }

    pub fn from_auth(repo: RepoRef, auth: &ProviderAuth) -> Result<Self> {
        let token = auth.token.as_deref().filter(|t| !t.is_empty()).context("bitbucket: no token")?;
        let email = auth
            .email
            .as_deref()
            .filter(|e| !e.is_empty())
            .context("bitbucket: `email` (the Atlassian account email) is required next to the token")?;
        let base = match &auth.host {
            Some(h) => format!("https://{}/2.0", h.trim_end_matches('/')),
            None => DEFAULT_BASE_URL.to_string(),
        };
        Ok(Self::with_base_url(&base, repo, email, token))
    }

    pub fn probe(auth: &ProviderAuth, repo: Option<&RepoRef>) -> Result<Identity, ProbeError> {
        let bb = match repo {
            Some(r) => Self::from_auth(r.clone(), auth),
            None => Self::probe_client(auth),
        }
        .map_err(|e| ProbeError::Incomplete(e.to_string().trim_start_matches("bitbucket: ").to_string()))?;
        bb.check(repo)
    }

    pub fn probe_client(auth: &ProviderAuth) -> Result<Self> {
        let placeholder = RepoRef {
            provider: Some(ProviderKind::Bitbucket),
            workspace: String::new(),
            repo: String::new(),
        };
        Self::from_auth(placeholder, auth)
    }

    pub fn check(&self, repo: Option<&RepoRef>) -> Result<Identity, ProbeError> {
        let name = match self.client.user() {
            Ok(me) => me.name(),
            Err(e) => {
                let error = probe_error(e);
                if repo.is_some() && matches!(error, ProbeError::MissingScopes { .. }) {
                    self.email.clone()
                } else {
                    return Err(error);
                }
            }
        };
        let (workspaces, workspaces_note) = match self.workspaces() {
            Ok(w) => (Some(w), None),
            Err(e) => (None, Some(probe_error(e).to_string())),
        };
        if let Some(repo) = repo {
            if let Some(seen) = &workspaces
                && !seen.iter().any(|w| w.eq_ignore_ascii_case(&repo.workspace))
            {
                return Err(ProbeError::WorkspaceHidden {
                    workspace: repo.workspace.clone(),
                    visible: seen.clone(),
                });
            }
            let one = ListQuery { pagelen: 1, max_pages: 1, ..ListQuery::default() };
            self.prs().list(&one).map_err(|e| match probe_error(e) {
                ProbeError::Other(_) => ProbeError::RepoHidden(repo.full_name()),
                other => other,
            })?;
        }
        let workspaces = workspaces.unwrap_or_else(|| repo.iter().map(|r| r.workspace.clone()).collect());
        Ok(Identity { name, workspaces, workspaces_note, scopes: self.client.granted_scopes() })
    }

    pub fn with_base_url(base_url: &str, repo: RepoRef, email: &str, token: &str) -> Self {
        let client = Client::with_base_url(base_url, email, token)
            .on_request(crate::trace::count_bitbucket)
            .on_answer(crate::trace::http_took);
        Self {
            client,
            repo,
            email: email.to_string(),
            account: OnceLock::new(),
            workspace: OnceLock::new(),
            repository: OnceLock::new(),
            rules: OnceLock::new(),
            learnt: OnceLock::new(),
            role: OnceLock::new(),
        }
    }

    pub fn with_timeouts(mut self, timeouts: Timeouts) -> Self {
        self.client = self.client.with_timeouts(timeouts);
        self
    }

    fn prs(&self) -> PullRequests<'_> {
        self.client.pull_requests(&self.repo.workspace, &self.repo.repo)
    }

    fn account(&self) -> Option<&Account> {
        self.account.get_or_init(|| self.client.user().ok()).as_ref()
    }

    fn create(&self, req: &CreatePr, ids: &[&str]) -> Result<PullRequest> {
        let new = NewPullRequest {
            title: charts::left_out(&req.title),
            description: words(&req.description)?,
            source_branch: req.source_branch.clone(),
            destination_branch: req.destination_branch.clone(),
            close_source_branch: !req.stays,
            draft: req.draft,
            reviewers: ids.iter().map(|u| u.to_string()).collect(),
        };
        Ok(pull_request(&self.prs().create(&new)?, self.me()))
    }

    fn me(&self) -> &str {
        self.account().and_then(|a| a.uuid.as_deref()).unwrap_or(&self.email)
    }

    pub fn workspaces(&self) -> Result<Vec<String>> {
        Ok(self.client.workspaces()?.into_iter().map(|w| w.slug).collect())
    }

    pub fn repositories(&self, workspace: &str) -> Result<Vec<RepoSummary>> {
        let all = self.client.repositories(workspace, "member")?;
        Ok(all.into_iter().map(|r| summary(workspace, r)).collect())
    }

    pub fn search(&self, workspace: &str, query: &str, rows: usize) -> Result<(Vec<RepoSummary>, bool)> {
        let (found, more) = self.client.search_repositories(workspace, "member", query, rows)?;
        Ok((found.into_iter().map(|r| summary(workspace, r)).collect(), more))
    }

    pub fn repository(&self, workspace: &str, slug: &str) -> Result<RepoSummary> {
        Ok(summary(workspace, self.client.repository(workspace, slug)?))
    }

    /// The pull requests the person opened in a workspace, open and merged, newest first.
    pub fn touched(&self, workspace: &str) -> Result<Vec<super::lately::Touched>> {
        let me =
            self.account().and_then(|a| a.uuid.as_deref()).context("Bitbucket did not say who you are")?;
        let of = |p: murdock_bitbucket::pull_requests::PullRequest| {
            let name = p.destination.repository?.full_name?;
            let (workspace, repo) = name.split_once('/')?;
            Some(super::lately::Touched {
                repo: RepoRef {
                    provider: Some(ProviderKind::Bitbucket),
                    workspace: workspace.into(),
                    repo: repo.into(),
                },
                mine: true,
                state: if p.state == "OPEN" { PrState::Open } else { PrState::Merged },
                at: p.updated_on,
            })
        };
        Ok(self.client.pull_requests_of(workspace, me)?.into_iter().filter_map(of).collect())
    }

    fn branch_query(branches: &[&str], pagelen: u32) -> ListQuery {
        let q = branches
            .iter()
            .map(|b| format!("source.branch.name=\"{}\"", murdock_bitbucket::query_text(b)))
            .collect::<Vec<_>>()
            .join(" OR ");
        ListQuery {
            states: pr::STATES.iter().map(|s| s.to_string()).collect(),
            q: Some(q),
            sort: Some("-updated_on".into()),
            pagelen,
            fields: vec![LIST_FIELDS.into()],
            max_pages: 20,
        }
    }
}

fn probe_error(e: anyhow::Error) -> ProbeError {
    let Some(http) = e.downcast_ref::<HttpError>() else { return ProbeError::unanswered(&e) };
    match http.status {
        401 => ProbeError::Rejected,
        403 => {
            let (required, granted) = http.scopes().unwrap_or_default();
            ProbeError::MissingScopes { required, granted }
        }
        _ => ProbeError::unanswered(&e),
    }
}

fn is(a: &Account, me: &str) -> bool {
    a.uuid.as_deref() == Some(me)
}

fn text(c: &Content) -> String {
    read(c, markup::html_to_text)
}

fn read(c: &Content, convert: fn(&str) -> String) -> String {
    match c.html.as_deref().map(convert) {
        Some(text) if !text.is_empty() => text,
        _ => c.raw.clone().unwrap_or_default(),
    }
}

fn tracker(r: &pr::Rendered) -> Option<Tracker> {
    [&r.title, &r.description]
        .into_iter()
        .flatten()
        .filter_map(|c| c.html.as_deref())
        .flat_map(markup::anchors)
        .find_map(|(words, href)| Tracker::from_anchor(&words, &href))
}

/// Bitbucket asks nobody again. A head newer than the last thing a reviewer did is what they have not seen.
fn pushed_since(p: &pr::Participant, raw: &pr::PullRequest) -> bool {
    let seen = p.participated_on.as_deref();
    let head = raw.source.commit.as_ref().and_then(|c| c.date.as_deref());
    head.is_some_and(|at| super::seconds_between(seen, Some(at)).is_some_and(|s| s > 0))
}

/// A fork that is gone is null as the source's repository.
fn is_from_fork(raw: &pr::PullRequest) -> bool {
    let of = |at: &pr::Endpoint| at.repository.as_ref().and_then(|r| r.full_name.clone());
    match (of(&raw.source), of(&raw.destination)) {
        (Some(from), Some(to)) => !from.eq_ignore_ascii_case(&to),
        (from, to) => from.is_none() && to.is_some(),
    }
}

fn pull_request(raw: &pr::PullRequest, me: &str) -> PullRequest {
    let mut reviewers: Vec<Reviewer> = raw
        .participants
        .iter()
        .filter(|p| p.role == "REVIEWER" || p.approved || p.changes_requested())
        .filter_map(|p| {
            let a = p.user.as_ref()?;
            Some(Reviewer {
                id: a.uuid.clone(),
                name: a.name(),
                approved: p.approved,
                changes_requested: p.changes_requested(),
                asked_again: (p.approved || p.changes_requested()) && pushed_since(p, raw),
                is_me: is(a, me),
                avatar: a.avatar(),
            })
        })
        .collect();
    for a in &raw.reviewers {
        if !reviewers.iter().any(|r| r.name == a.name()) {
            reviewers.push(Reviewer {
                id: a.uuid.clone(),
                name: a.name(),
                approved: false,
                changes_requested: false,
                asked_again: false,
                is_me: is(a, me),
                avatar: a.avatar(),
            });
        }
    }
    let reviewer_is_me = reviewers.iter().any(|r| r.is_me);
    PullRequest {
        id: raw.id,
        tracker: raw.rendered.as_ref().and_then(tracker),
        stack: None,
        partial: false,
        destination_commit: raw.destination.commit.as_ref().map(|c| c.hash.clone()),
        joined_by: None,
        declined: matches!(raw.state.as_str(), "DECLINED" | "SUPERSEDED").then(|| Declined {
            by: raw.closed_by.as_ref().map(Account::name),
            why: raw.reason.clone().filter(|why| !why.trim().is_empty()),
        }),
        as_of: Default::default(),
        merge_commit: raw.merge_commit.as_ref().map(|c| c.hash.clone()),
        title: raw.title.clone(),
        description: raw
            .rendered
            .as_ref()
            .and_then(|r| r.description.as_ref())
            .map(|c| read(c, markup::html_to_markdown))
            .unwrap_or_else(|| raw.description.clone()),
        description_raw: Some(raw.description.clone()).filter(|d| !d.is_empty()),
        state: match raw.state.as_str() {
            "OPEN" => PrState::Open,
            "MERGED" => PrState::Merged,
            "DECLINED" => PrState::Declined,
            "SUPERSEDED" => PrState::Superseded,
            _ => PrState::Unknown,
        },
        author: raw.author.as_ref().map(Account::name).unwrap_or_else(|| "?".into()),
        author_is_me: raw.author.as_ref().is_some_and(|a| is(a, me)),
        author_avatar: raw.author.as_ref().and_then(Account::avatar),
        source_branch: raw.source.branch_name().to_string(),
        source_commit: raw.source.commit.as_ref().map(|c| c.hash.clone()),
        source_url: raw.source.repository.as_ref().and_then(|r| {
            r.clone_url("ssh").or_else(|| r.full_name.as_ref().map(|n| format!("git@bitbucket.org:{n}.git")))
        }),
        from_fork: is_from_fork(raw),
        destination_branch: raw.destination.branch_name().to_string(),
        draft: raw.draft,
        comment_count: raw.comment_count,
        approvals: raw.participants.iter().filter(|p| p.approved).count() as u64,
        reviewer_is_me,
        reviewers,
        created_on: raw.created_on.clone(),
        updated_on: raw.updated_on.clone(),
        url: raw.links.as_ref().and_then(|l| l.html.as_ref()).map(|h| h.href.clone()),
    }
}

fn comment(raw: &pr::Comment, me: &str) -> Comment {
    Comment {
        author_id: raw.user.as_ref().and_then(|a| a.uuid.clone()),
        id: raw.id,
        author: raw.user.as_ref().map(Account::name).unwrap_or_else(|| "?".into()),
        author_is_me: raw.user.as_ref().is_some_and(|a| is(a, me)),
        author_avatar: raw.user.as_ref().and_then(Account::avatar),
        body: raw.content.as_ref().map(text).unwrap_or_default(),
        body_raw: raw.content.as_ref().and_then(|c| c.raw.clone()),
        kept: false,
        edited: false,
        created_on: raw.created_on.clone(),
        parent: raw.parent.as_ref().map(|p| p.id),
        deleted: raw.deleted,
        pending: false,
        resolved: raw.resolved(),
        inline: raw.inline.as_ref().map(|i| InlineAnchor {
            path: i.path.clone(),
            to: i.to,
            from: i.from,
            start_to: i.start_to,
            start_from: i.start_from,
        }),
    }
}

fn member(a: &Account) -> Option<Member> {
    let name = a.name();
    Some(Member {
        id: a.uuid.clone()?,
        handle: a.mention().unwrap_or_else(|| format!("@{name}")),
        avatar: a.avatar(),
        name,
    })
}

fn inherit_thread_anchors(comments: &mut [Comment]) {
    let by_id: HashMap<u64, usize> = comments.iter().enumerate().map(|(i, c)| (c.id, i)).collect();
    for i in 0..comments.len() {
        let mut root = i;
        let mut seen = std::collections::HashSet::new();
        while let Some(parent) = comments[root].parent {
            if !seen.insert(parent) {
                break;
            }
            let Some(&next) = by_id.get(&parent) else { break };
            root = next;
        }
        if root != i && comments[root].inline.is_some() {
            comments[i].inline = comments[root].inline.clone();
        }
    }
}

fn build(raw: &pr::CommitStatus) -> Build {
    let named = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
    let commit = raw.commit.as_ref().and_then(|c| named(&c.hash));
    Build {
        links: Vec::new(),
        ran_on: commit.map(RanOn::Commit),
        name: named(&raw.name).or_else(|| named(&raw.key)).unwrap_or_else(|| "build".into()),
        state: match raw.state.as_str() {
            "SUCCESSFUL" => BuildState::Passed,
            "FAILED" => BuildState::Failed,
            "INPROGRESS" => BuildState::Running,
            "STOPPED" => BuildState::Stopped,
            _ => BuildState::Unknown,
        },
        url: raw.url.as_deref().and_then(named),
        description: raw.description.as_deref().and_then(named),
        updated_on: named(&raw.updated_on).or_else(|| named(&raw.created_on)).unwrap_or_default(),
    }
}

fn inline(a: &InlineAnchor) -> pr::Inline {
    pr::Inline {
        path: a.path.clone(),
        to: a.to,
        from: a.from,
        start_to: a.start_to,
        start_from: a.start_from,
    }
}

/// A description as Bitbucket shows it best. Its charts go first: what is put in a text can make words of a fence.
fn words(text: &str) -> Result<HostText> {
    let text = charts::sent(text)?;
    charts::sent(&markup::blank_line_before_lists(text.as_str()))
}

fn merge_request(req: &MergeRequest) -> Merge {
    Merge {
        strategy: match req.strategy {
            MergeStrategy::Squash => pr::MergeStrategy::Squash,
            MergeStrategy::MergeCommit => pr::MergeStrategy::MergeCommit,
            MergeStrategy::FastForward => pr::MergeStrategy::FastForward,
            MergeStrategy::Rebase => pr::MergeStrategy::RebaseFastForward,
        },
        message: req.message.as_deref().map(charts::left_out),
        close_source_branch: req.close_source_branch,
    }
}

pub fn parse_page(json: &str, me: &str) -> Result<(Vec<PullRequest>, Option<String>)> {
    let page: murdock_bitbucket::types::Page<pr::PullRequest> = serde_json::from_str(json)?;
    Ok((page.values.iter().map(|raw| pull_request(raw, me)).collect(), page.next))
}

pub fn parse_comments_page(json: &str, me: &str) -> Result<(Vec<Comment>, Option<String>)> {
    let page: murdock_bitbucket::types::Page<pr::Comment> = serde_json::from_str(json)?;
    Ok((page.values.iter().map(|c| comment(c, me)).collect(), page.next))
}

pub fn parse_builds_page(json: &str) -> Result<(Vec<Build>, Option<String>)> {
    let page: murdock_bitbucket::types::Page<pr::CommitStatus> = serde_json::from_str(json)?;
    Ok((page.values.iter().map(build).collect(), page.next))
}

impl Bitbucket {
    fn unread(&self) -> Capabilities {
        Capabilities {
            authors_approve: false,
            decline_takes_why: true,
            skip_ci: self.client.is_cloud().then_some("[skip ci]"),
            ..Capabilities::default()
        }
    }

    fn pipeline_of(&self, b: &Build) -> Option<u64> {
        let url = b.url.as_deref()?;
        let here = format!("bitbucket.org/{}/{}/", self.repo.workspace, self.repo.repo);
        url.contains(&here).then(|| super::run_number(url, "/pipelines/results/")).flatten()
    }
}

fn strategies(rules: &murdock_bitbucket::types::BranchRules) -> Vec<MergeStrategy> {
    [
        (MergeStrategy::Squash, "squash"),
        (MergeStrategy::MergeCommit, "merge_commit"),
        (MergeStrategy::FastForward, "fast_forward"),
        (MergeStrategy::Rebase, "rebase_fast_forward"),
    ]
    .into_iter()
    .filter(|(_, name)| rules.merge_strategies.iter().any(|s| s == name))
    .map(|(s, _)| s)
    .collect()
}

fn bad_request(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.downcast_ref::<HttpError>().is_some_and(|h| h.status == 400))
}

pub(super) const NOT_ACTIVE: &str = "their Bitbucket account is not active";

/// Why it would not take a reviewer, which it says of the list (BCLOUD-20266).
fn refusal(e: &anyhow::Error) -> String {
    let said = format!("{e:#}");
    let plain = [
        ("Malformed reviewers list", NOT_ACTIVE),
        ("is not a member of this workspace", "they are not in the workspace"),
        ("is the author", "it is their own pull request"),
    ];
    plain.iter().find(|(raw, _)| said.contains(raw)).map_or(said.clone(), |(_, plain)| plain.to_string())
}

impl Forge for Bitbucket {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Bitbucket
    }

    fn commit_url(&self, sha: &str) -> Option<String> {
        self.client.is_cloud().then(|| {
            format!("https://bitbucket.org/{}/{}/commits/{sha}", self.repo.workspace, self.repo.repo)
        })
    }

    fn file_url(&self, sha: &str, path: &str, line: Option<u32>) -> Option<String> {
        self.client.is_cloud().then(|| {
            let at = line.map(|n| format!("#lines-{n}")).unwrap_or_default();
            format!("https://bitbucket.org/{}/{}/src/{sha}/{path}{at}", self.repo.workspace, self.repo.repo)
        })
    }

    fn owner(&self) -> crate::review::private::Owner {
        let id = self.account().and_then(|a| a.uuid.as_deref());
        crate::review::private::Owner::with_email("bitbucket.org", id, &self.email)
    }

    fn my_id(&self) -> Option<String> {
        self.account()?.uuid.clone()
    }

    fn me(&self) -> Option<Person> {
        self.account().map(|a| Person { name: a.name(), avatar: a.avatar() })
    }

    fn workspace_picture(&self) -> Option<String> {
        self.workspace
            .get_or_init(|| self.client.workspace(&self.repo.workspace).ok())
            .as_ref()
            .and_then(Workspace::avatar)
    }

    fn repository_picture(&self) -> Option<String> {
        self.repository
            .get_or_init(|| {
                self.client.repository(&self.repo.workspace, &self.repo.repo).ok().and_then(|r| r.avatar())
            })
            .clone()
    }

    fn list_open_prs(&self) -> Result<Vec<PullRequest>> {
        let open = ListQuery {
            states: vec!["OPEN".into()],
            fields: vec![LIST_FIELDS.into()],
            ..ListQuery::default()
        };
        Ok(self.prs().list(&open)?.iter().map(|raw| pull_request(raw, self.me())).collect())
    }

    fn list_prs(&self, filter: &Filter, limit: usize) -> Result<Vec<PullRequest>> {
        let states = if filter.states.is_empty() { &Status::ALL[..] } else { &filter.states[..] };
        let pagelen = limit.clamp(1, 50) as u32;
        let query = ListQuery {
            states: states
                .iter()
                .flat_map(|s| match s {
                    Status::Open => &["OPEN"][..],
                    Status::Merged => &["MERGED"][..],
                    Status::Declined => &["DECLINED", "SUPERSEDED"][..],
                })
                .map(|s| s.to_string())
                .collect(),
            q: filter.bbql(self.account().and_then(|a| a.uuid.as_deref())),
            sort: Some("-updated_on".into()),
            pagelen,
            fields: vec![LIST_FIELDS.into()],
            max_pages: limit.div_ceil(pagelen as usize).max(1),
        };
        let mut prs: Vec<PullRequest> = self
            .prs()
            .first(&query)?
            .iter()
            .map(|raw| pull_request(raw, self.me()))
            .filter(|p| filter.matches(p))
            .collect();
        prs.truncate(limit);
        Ok(prs)
    }

    fn prs_updated_since(&self, since: u64) -> Result<Option<Vec<PullRequest>>> {
        const CATCH_UP_PAGES: usize = 2;
        let Some(at) = chrono::DateTime::<chrono::Utc>::from_timestamp(since as i64, 0) else {
            return Ok(None);
        };
        let query = ListQuery {
            states: pr::STATES.iter().map(|s| s.to_string()).collect(),
            q: Some(format!("updated_on > {}", at.format("%Y-%m-%dT%H:%M:%S+00:00"))),
            sort: Some("-updated_on".into()),
            pagelen: 50,
            fields: vec![LIST_FIELDS.into()],
            max_pages: CATCH_UP_PAGES + 1,
        };
        let raw = self.prs().first(&query)?;
        if raw.len() > CATCH_UP_PAGES * 50 {
            return Ok(None);
        }
        Ok(Some(raw.iter().map(|raw| pull_request(raw, self.me())).collect()))
    }

    fn pr_for_branch(&self, branch: &str) -> Result<Option<PullRequest>> {
        Ok(self.prs_for_branches(&[branch])?.remove(branch))
    }

    fn prs_for_branches(&self, branches: &[&str]) -> Result<HashMap<String, PullRequest>> {
        let mut out: HashMap<String, PullRequest> = HashMap::new();
        let chunks: Vec<_> = branches.chunks(BRANCHES_PER_QUERY).collect();
        let pages = crate::work::each("bitbucket", usize::MAX, &chunks, |chunk| {
            self.prs().list(&Self::branch_query(chunk, 50))
        });
        for page in pages {
            let page = page.unwrap_or_else(|_| Err(anyhow::anyhow!("a query panicked")));
            for pr in page?.iter().map(|raw| pull_request(raw, self.me())).filter(|p| !p.is_strangers()) {
                match out.get(&pr.source_branch) {
                    Some(held) if !stands_for_branch_over(&pr, held) => {}
                    _ => {
                        out.insert(pr.source_branch.clone(), pr);
                    }
                }
            }
        }
        Ok(out)
    }

    fn warm(&self) {
        use super::access::{Action, Outcome, Report};
        let _ = self.account();
        let (ws, slug) = (&self.repo.workspace, &self.repo.repo);
        let mut rules_outcome = None;
        self.rules.get_or_init(|| {
            let read = self.client.repository(ws, slug).and_then(|r| {
                let main = r.mainbranch.map(|b| b.name).unwrap_or_else(|| "main".into());
                self.client.branch_rules(ws, slug, &main)
            });
            rules_outcome = Outcome::of(&read, Action::RepoRules);
            read.inspect_err(
                |e| tracing::warn!(target: "murdock::http", "merge strategies of {ws}/{slug} not read: {e:#}"),
            )
            .ok()
        });
        self.learnt.get_or_init(|| Report {
            scopes: self.client.granted_scopes(),
            role: self.role().map(|r| (format!("{ws}/{slug}"), r)),
            outcomes: rules_outcome.map(|o| (Action::RepoRules, o)).into_iter().collect(),
        });
    }

    fn access_report(&self) -> super::access::Report {
        let mut r = self.learnt.get().cloned().unwrap_or_default();
        r.scopes = self.client.granted_scopes().or(r.scopes);
        r
    }

    fn capabilities(&self) -> Capabilities {
        let Some(Some(rules)) = self.rules.get() else { return self.unread() };
        let merge_strategies = strategies(rules);
        Capabilities { merge_strategies, strategies_read: true, ..self.unread() }
    }

    fn merge_rules(&self, pr: &PullRequest) -> Result<Option<MergeRules>> {
        let (ws, slug) = (&self.repo.workspace, &self.repo.repo);
        let (said, branch) = std::thread::scope(|t| {
            let branch = crate::work::spawn_scoped(t, "bitbucket", || {
                self.client.branch_rules(ws, slug, &pr.destination_branch)
            });
            (self.client.merge_checks(ws, slug, pr.id), branch.join())
        });
        let strategies =
            branch.ok().and_then(Result::ok).map(|r| strategies(&r)).filter(|offered| !offered.is_empty());
        Ok(Some(MergeRules {
            checks: super::rules::of_bitbucket(&said?),
            strategies,
            may_bypass: false,
            auto_merge: None,
            // It says this of no pull request. Whoever may push edits any on its page, and who opened one edits that.
            may_edit: match pr.author_is_me {
                true => Some(true),
                false => self.role().map(|role| role >= Role::Write),
            },
        }))
    }

    fn settings_links(&self) -> Vec<(&'static str, String)> {
        if !self.client.is_cloud() {
            return Vec::new();
        }
        let base = format!("https://bitbucket.org/{}/{}/admin", self.repo.workspace, self.repo.repo);
        vec![
            ("Merge strategies", format!("{base}/merge-strategies")),
            ("Merge checks", format!("{base}/merge-checks")),
            ("Branch restrictions", format!("{base}/branch-restrictions")),
        ]
    }

    fn get_pr(&self, id: u64) -> Result<PullRequest> {
        Ok(pull_request(&self.prs().get(id)?, self.me()))
    }

    fn comments(&self, id: u64) -> Result<Vec<Comment>> {
        let mut comments: Vec<_> = self.prs().comments(id)?.iter().map(|c| comment(c, self.me())).collect();
        inherit_thread_anchors(&mut comments);
        Ok(comments)
    }

    fn can_rerun(&self, b: &Build) -> bool {
        self.pipeline_of(b).is_some()
    }

    fn rerun_build(&self, b: &Build) -> Result<()> {
        let n = self.pipeline_of(b).context("that build is not one of this repository's pipelines")?;
        self.client.pipelines(&self.repo.workspace, &self.repo.repo).rerun(&n.to_string())?;
        Ok(())
    }

    fn ci_run(&self, id: &str) -> Result<super::CiRun> {
        let api = self.client.pipelines(&self.repo.workspace, &self.repo.repo);
        let p = api.resolve(id)?;
        let steps = api
            .steps(&p.uuid)?
            .into_iter()
            .map(|s| super::CiStep {
                id: s.uuid,
                name: s.name.unwrap_or_else(|| "step".into()),
                state: pipeline_state(&s.state),
                done: s.state.name == "COMPLETED",
                seconds: s.duration_in_seconds.or_else(|| {
                    (s.state.name == "IN_PROGRESS")
                        .then(|| super::seconds_between(s.started_on.as_deref(), None))
                        .flatten()
                }),
            })
            .collect();
        let n = p.build_number.map(|n| format!("#{n}")).unwrap_or_default();
        Ok(super::CiRun {
            url: p.build_number.map(|n| {
                format!(
                    "https://bitbucket.org/{}/{}/pipelines/results/{n}",
                    self.repo.workspace, self.repo.repo
                )
            }),
            name: format!("Pipeline {n}").trim().to_string(),
            state: pipeline_state(&p.state),
            done: p.state.name == "COMPLETED",
            id: p.uuid,
            steps,
        })
    }

    fn ci_log(&self, id: &str, step: &str) -> Result<String> {
        self.client.pipelines(&self.repo.workspace, &self.repo.repo).log(id, step)
    }

    fn ci_run_of(&self, b: &Build) -> Result<Option<String>> {
        Ok(self.pipeline_of(b).map(|n| n.to_string()))
    }

    fn ci_tests(&self, id: &str, step: Option<&str>) -> Result<Vec<super::TestFailure>> {
        let api = self.client.pipelines(&self.repo.workspace, &self.repo.repo);
        let p = api.resolve(id)?;
        let mut out = Vec::new();
        for s in api.steps(&p.uuid)? {
            let name = s.name.clone().unwrap_or_else(|| "step".into());
            if step.is_some_and(|w| w != name && w != s.uuid) {
                continue;
            }
            let cases = match api.test_cases(&p.uuid, &s.uuid) {
                Ok(c) => c,
                Err(e) if e.downcast_ref::<HttpError>().is_some_and(|h| h.status == 404) => continue,
                Err(e) => return Err(e),
            };
            for c in cases.into_iter().filter(|c| matches!(c.status.as_deref(), Some("FAILED" | "ERROR"))) {
                let message = (out.len() < 30)
                    .then(|| api.test_case_reasons(&p.uuid, &s.uuid, &c.uuid).ok())
                    .flatten()
                    .and_then(|r| r.message.or(r.stack_trace))
                    .filter(|m| !m.trim().is_empty());
                out.push(super::TestFailure {
                    step: name.clone(),
                    name: c.fully_qualified_name.or(c.name).unwrap_or_else(|| c.uuid.clone()),
                    message,
                    at: None,
                });
            }
        }
        Ok(out)
    }

    fn builds(&self, id: u64) -> Result<Vec<Build>> {
        Ok(self.prs().statuses(id)?.iter().map(build).collect())
    }

    fn commit_builds(&self, _id: u64, sha: &str) -> Result<Vec<Build>> {
        Ok(self
            .client
            .commit_statuses(&self.repo.workspace, &self.repo.repo, sha)?
            .iter()
            .map(build)
            .collect())
    }

    /// `builds` lists what any commit of it ran.
    fn built_before(&self, _id: u64, _sha: &str) -> Result<bool> {
        Ok(false)
    }

    fn commits_of(&self, id: u64) -> Result<Vec<String>> {
        Ok(self.prs().commits(id)?.into_iter().map(|c| c.hash).collect())
    }

    fn set_build_status(&self, _pr: u64, sha: &str, carried: &CarriedBuild) -> Result<()> {
        let passed = PassingBuild {
            key: carried.key.clone(),
            name: charts::left_out(&carried.name),
            description: charts::left_out(&carried.description),
            url: carried.url.clone(),
        };
        self.client.post_build_status(&self.repo.workspace, &self.repo.repo, sha, &passed)
    }

    fn comment(&self, _: Posting, id: u64, body: &str, on: &CommentOn) -> Result<Comment> {
        let raw = charts::sent(body)?;
        let new = |inline| self.prs().add_comment(id, &NewComment { raw: raw.clone(), inline, parent: None });
        let posted = match on {
            CommentOn::Reply(parent) => self.prs().reply(id, *parent, raw.clone())?,
            CommentOn::Change => new(None)?,
            CommentOn::Line { anchor, head } => {
                let now = self.get_pr(id)?;
                head.holds(anchor, now.source_commit.as_deref(), Some(&now.destination_branch))?;
                new(Some(inline(anchor)))?
            }
        };
        let mut posted = comment(&posted, self.me());
        if let (None, CommentOn::Line { anchor, .. }) = (&posted.inline, on) {
            posted.inline = Some(anchor.clone());
        }
        Ok(posted)
    }

    fn create_pr(&self, req: &CreatePr) -> Result<PullRequest> {
        self.create(req, &[])
    }

    fn open_pr(&self, req: &CreatePr, ids: &[&str]) -> Result<Asked> {
        match self.create(req, ids) {
            // It opened nothing, so it can be opened without them.
            Err(e) if !ids.is_empty() && bad_request(&e) => {}
            opened => return Ok(opened?.into()),
        }
        let pr = self.create(req, &[])?;
        let asked = self.set_reviewers(pr.id, ids);
        Ok(Asked::once_open(self, pr, ids, asked))
    }

    fn approve(&self, id: u64, _head: &str) -> Result<()> {
        self.prs().approve(id).map(drop)
    }

    fn unapprove(&self, id: u64) -> Result<()> {
        self.prs().unapprove(id)
    }

    fn request_changes(&self, id: u64, _head: &str) -> Result<()> {
        self.prs().request_changes(id).map(drop)
    }

    fn decline(&self, id: u64, why: Option<&str>) -> Result<PullRequest> {
        let why = why.map(words).transpose()?;
        Ok(pull_request(&self.prs().decline(id, why.as_ref())?, self.me()))
    }

    fn update_pr_destination(&self, id: u64, branch: &str) -> Result<PullRequest> {
        let update = PullRequestUpdate { destination_branch: Some(branch.to_string()), ..Default::default() };
        Ok(pull_request(&self.prs().update(id, &update)?, self.me()))
    }

    fn has_downloads(&self) -> Result<Option<bool>> {
        let (w, r) = (&self.repo.workspace, &self.repo.repo);
        let path = format!("/repositories/{w}/{r}/downloads?pagelen=1");
        match self.client.get::<serde_json::Value>(&path) {
            Ok(_) => Ok(Some(true)),
            Err(e) if super::downloads::not_in_the_plan(&e) => Ok(Some(false)),
            Err(e) => Err(e),
        }
    }

    fn put_download(&self, pr: Option<u64>, file: &std::path::Path) -> Result<String> {
        let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
        if bytes.len() as u64 > super::downloads::MOST {
            return Err(crate::artifact_files::Refused::new(
                crate::artifact_files::Kind::TooBig,
                format!("Downloads takes files here up to {} MB", super::downloads::MOST >> 20),
            )
            .into());
        }
        let given = file.file_name().and_then(|n| n.to_str()).unwrap_or("file");
        let name = super::downloads::name(pr, given, &bytes);
        let (w, r) = (&self.repo.workspace, &self.repo.repo);
        self.client.post_files(&format!("/repositories/{w}/{r}/downloads"), &[("files", &name, &bytes)])?;
        Ok(super::downloads::address(w, r, &name))
    }

    fn download_of(&self, url: &str) -> Option<String> {
        super::downloads::named(url, &self.repo.workspace, &self.repo.repo).map(str::to_owned)
    }

    fn delete_download(&self, name: &str) -> Result<()> {
        let (w, r) = (&self.repo.workspace, &self.repo.repo);
        anyhow::ensure!(
            super::downloads::named(&super::downloads::address(w, r, name), w, r) == Some(name),
            "`{name}` is no file name in Downloads"
        );
        self.client.delete(&format!("/repositories/{w}/{r}/downloads/{name}"))
    }

    fn read_download(&self, url: &str, within: std::time::Duration) -> Result<Option<Vec<u8>>> {
        let (w, r) = (&self.repo.workspace, &self.repo.repo);
        let Some(name) = self.download_of(url) else {
            return Ok(None);
        };
        let path = format!("/repositories/{w}/{r}/downloads/{name}");
        self.client.get_bytes(&path, super::downloads::MOST, within).map(Some)
    }

    fn file_scope(&self) -> Option<crate::artifact_files::Scope> {
        Some(crate::artifact_files::Scope {
            forge: if self.client.is_cloud() { "bitbucket" } else { "bitbucket-server" }.into(),
            workspace: self.repo.workspace.clone(),
            repo: self.repo.repo.clone(),
            pr: None,
            identity: self.account().and_then(|a| a.uuid.clone()),
        })
    }

    fn update_pr_text(&self, id: u64, title: Option<&str>, description: Option<&str>) -> Result<PullRequest> {
        let text = description.map(words);
        let update = PullRequestUpdate {
            title: title.map(charts::left_out),
            description: text.transpose()?,
            ..Default::default()
        };
        Ok(pull_request(&self.prs().update(id, &update)?, self.me()))
    }

    fn unrequest_changes(&self, id: u64) -> Result<()> {
        self.prs().unrequest_changes(id)
    }

    fn set_draft(&self, id: u64, draft: bool) -> Result<PullRequest> {
        let update = PullRequestUpdate { draft: Some(draft), ..Default::default() };
        Ok(pull_request(&self.prs().update(id, &update)?, self.me()))
    }

    fn shared_branches(&self) -> Result<Vec<String>> {
        let model: serde_json::Value = self
            .client
            .get(&format!("/repositories/{}/{}/branching-model", self.repo.workspace, self.repo.repo))?;
        let mut out = Vec::new();
        for env in ["development", "production"] {
            if model.pointer(&format!("/{env}/enabled")).and_then(|v| v.as_bool()) == Some(false) {
                continue;
            }
            let name = model
                .pointer(&format!("/{env}/branch/name"))
                .or_else(|| model.pointer(&format!("/{env}/name")));
            if let Some(name) = name.and_then(|v| v.as_str()) {
                out.push(name.to_string());
            }
        }
        for t in model.get("branch_types").and_then(|v| v.as_array()).into_iter().flatten() {
            if t.get("kind").and_then(|v| v.as_str()) == Some("release")
                && let Some(prefix) = t.get("prefix").and_then(|v| v.as_str()).filter(|p| !p.is_empty())
            {
                out.push(format!("{prefix}*"));
            }
        }
        Ok(out)
    }

    fn members(&self) -> Result<Vec<Member>> {
        Ok(self
            .client
            .members(&self.repo.workspace)?
            .iter()
            .filter(|m| m.user.kind.as_deref() != Some("app_user"))
            .filter_map(|m| member(&m.user))
            .collect())
    }

    fn default_reviewers(&self) -> Result<Vec<Member>> {
        let all = self.client.default_reviewers(&self.repo.workspace, &self.repo.repo)?;
        Ok(all.iter().filter_map(|d| member(&d.user)).collect())
    }

    /// It refuses a whole list for one of them and does not say which, so then the new ones are asked
    /// one at a time, beside those it has.
    fn set_reviewers(&self, id: u64, ids: &[&str]) -> Result<Asked> {
        let put = |ids: &[&str]| {
            let reviewers = ids.iter().map(|u| u.to_string()).collect();
            let update = PullRequestUpdate { reviewers: Some(reviewers), ..Default::default() };
            Ok(pull_request(&self.prs().update(id, &update)?, self.me()))
        };
        match put(ids) {
            Err(e) if bad_request(&e) => {}
            done => return Ok(done?.into()),
        }
        let mut now = self.get_pr(id)?;
        let (mut kept, new): (Vec<&str>, Vec<&str>) = ids.iter().partition(|i| now.asks(i));
        let has = kept.len();
        let mut unasked: Vec<Unasked> = Vec::new();
        let mut silent = None;
        for who in new {
            let why = match &silent {
                Some(why) => String::clone(why),
                None => match put(&[&kept[..], &[who]].concat()) {
                    Ok(pr) => {
                        now = pr;
                        kept.push(who);
                        continue;
                    }
                    Err(e) if bad_request(&e) => refusal(&e),
                    // No answer is no word about this one, and the next would wait for it too.
                    Err(e) => silent.insert(format!("{e:#}")).clone(),
                },
            };
            unasked.push(Unasked { id: who.into(), why });
        }
        if kept.len() == has && has > 0 && silent.is_none() {
            now = put(&kept).map_err(|e| anyhow::anyhow!("one who is asked already: {}", refusal(&e)))?;
        }
        Ok(Asked { pr: now, unasked })
    }

    fn update_comment(&self, id: u64, comment_id: u64, body: &str) -> Result<Comment> {
        Ok(comment(&self.prs().update_comment(id, comment_id, &charts::sent(body)?)?, self.me()))
    }

    fn delete_comment(&self, id: u64, comment: u64) -> Result<()> {
        self.prs().delete_comment(id, comment)
    }

    fn resolve_comment(&self, id: u64, comment: u64, resolved: bool) -> Result<()> {
        if resolved {
            self.prs().resolve_comment(id, comment)
        } else {
            self.prs().reopen_comment(id, comment)
        }
    }

    fn merge(&self, id: u64, req: &MergeRequest) -> Result<MergeAnswer> {
        let prs = self.prs();
        // The request names no commit and no destination, so this read is what holds the plan. What changes after
        // it Bitbucket merges as it is then (`docs/hosts.md`).
        if req.head.is_some() || req.named.is_some() {
            let now = super::unsent(self.get_pr(id))?;
            let into = now.destination_branch.clone();
            let shown = || super::Named { into: into.clone(), prs: vec![(id, req.head.clone())] };
            let last = super::Last {
                id,
                open: now.state == super::PrState::Open,
                draft: now.draft,
                head: now.source_commit.as_deref(),
            };
            req.named.clone().unwrap_or_else(shown).holds("Bitbucket", &into, &[last])?;
        }
        // 202: the merge outlasted Bitbucket's time limit, or went into a merge queue.
        let Merged::Queued { poll } = prs.merge(id, &merge_request(req))? else {
            return Ok(MergeAnswer::Done);
        };
        for _ in 0..poll.as_ref().map_or(0, |_| MERGE_POLLS) {
            std::thread::sleep(self.client.timeouts().retry_after);
            // The request is in: a poll that fails takes nothing back.
            match poll.as_deref().map(|at| prs.poll_merge(at)) {
                Some(Ok(task)) if task.task_status == "PENDING" => {}
                Some(Ok(task)) if task.merge_result.is_some() => return Ok(MergeAnswer::Done),
                // "If the merge task failed, an error will be returned": Bitbucket's no, in its words.
                Some(Ok(task)) if task.task_status == "FAILED" => {
                    anyhow::bail!("Bitbucket took #{id} and then did not merge it: the merge failed.")
                }
                Some(Err(e))
                    if super::ErrorKind::of(&e) == super::ErrorKind::Host
                        && super::ErrorKind::refused(&e) =>
                {
                    return Err(e.context(format!("Bitbucket took #{id} and then did not merge it")));
                }
                _ => break,
            }
        }
        Ok(MergeAnswer::Later(format!("Bitbucket took #{id} but has not merged it yet.")))
    }
}

fn pipeline_state(s: &murdock_bitbucket::pipelines::PipelineState) -> super::BuildState {
    use super::BuildState as B;
    match (s.name.as_str(), s.result.as_ref().map(|r| r.name.as_str())) {
        ("COMPLETED", Some("SUCCESSFUL")) => B::Passed,
        ("COMPLETED", Some("STOPPED")) => B::Stopped,
        ("COMPLETED", _) => B::Failed,
        ("IN_PROGRESS" | "PENDING", _) => B::Running,
        _ => B::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_tracker_comes_from_the_rendered_title_or_description() {
        let rendered: pr::Rendered = serde_json::from_value(json!({
            "title": { "raw": "PAY-34 Sort the invoices", "html": "<p><a href=\"https://acme.atlassian.net/browse/PAY-34\" data-module-key=\"dvcs-connector-issue-key-linker\">PAY-34</a> Sort the invoices</p>" },
            "description": { "raw": "", "html": "" }
        }))
        .expect("rendered");
        assert_eq!(
            tracker(&rendered).map(|t| t.url),
            Some("https://acme.atlassian.net/browse/{key}".to_string())
        );
        let plain: pr::Rendered = serde_json::from_value(json!({
            "title": { "raw": "Fix it", "html": "<p>Fix it</p>" },
            "description": { "raw": "see https://example.com", "html": "<p>see <a href=\"https://example.com\">https://example.com</a></p>" }
        }))
        .expect("rendered");
        assert_eq!(tracker(&plain), None, "a pull request that mentions no key has no tracker to learn");
    }

    #[test]
    fn a_head_newer_than_a_verdict_asks_its_giver_again() {
        let asked_again = |state: Option<&str>, head: Option<&str>| {
            let mut raw = json!({
                "id": 1, "title": "T", "state": "OPEN", "created_on": "", "updated_on": "",
                "source": { "branch": { "name": "a" }, "commit": { "hash": "abc" } },
                "destination": { "branch": { "name": "main" } },
                "participants": [{ "user": { "display_name": "Ada", "uuid": "{1}" }, "role": "REVIEWER",
                    "approved": state == Some("approved"), "state": state,
                    "participated_on": "2026-12-18T12:00:00.5+00:00" }],
            });
            if let Some(at) = head {
                raw["source"]["commit"]["date"] = json!(at);
            }
            let raw: pr::PullRequest = serde_json::from_value(raw).expect("a pull request");
            pull_request(&raw, "{1}").reviewers[0].asked_again
        };
        let (before, after) = (Some("2026-12-18T11:00:00+00:00"), Some("2026-12-18T13:00:00+00:00"));
        assert!(asked_again(Some("changes_requested"), after));
        assert!(asked_again(Some("approved"), after));
        assert!(!asked_again(Some("changes_requested"), before));
        assert!(!asked_again(Some("changes_requested"), None), "the host did not date it");
        assert!(!asked_again(None, after), "no verdict yet, so not again");
    }
}
