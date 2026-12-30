use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use murdock_http::urlencode;
use serde_json::{Value, json};

use super::answers::{self, MAX_PAGES, Transport, number, person, probe_error, string};
use super::directory::RepoSummary;
use super::filter::{Filter, Status};
use super::probe::{Identity, ProbeError};
use super::{
    Asked, Build, BuildState, Capabilities, Comment, CommentOn, CreatePr, Declined, Forge, InlineAnchor,
    Landed, Member, MergeAnswer, MergeRequest, MergeStrategy, NewComment, NewReview, Person, Posting,
    PrState, ProviderKind, PullRequest, RanOn, ReadAt, Reviewer, no_reason,
};
use crate::config::{ProviderAuth, RepoRef};
use crate::review::ahead::LineMap;
use crate::review::{self, Diff, FileDiff, LineKind, Scope};

#[derive(Debug)]
pub struct HttpError {
    pub status: u16,
    pub message: String,
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "gitlab {}: {}", self.status, self.message)
    }
}

impl std::error::Error for HttpError {}

/// GitLab's code for a classic token without the scope. `api` is the one that allows everything.
const LACKS_SCOPE: &str = "insufficient_scope";

impl HttpError {
    /// Whether GitLab says the token lacks a scope or a permission. Its other 403s are about the account.
    pub fn refuses_the_token(&self) -> bool {
        self.status == 403 && !self.required().is_empty()
    }

    pub fn required(&self) -> Vec<String> {
        if self.message.starts_with(LACKS_SCOPE) {
            return vec!["api".into()];
        }
        let Some(open) = self.message.rfind('[') else { return Vec::new() };
        let Some(close) = self.message[open..].find(']') else { return Vec::new() };
        let list = &self.message[open + 1..open + close];
        if !self.message.contains("permissions") {
            return Vec::new();
        }
        list.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
    }
}

fn unreached(error: ureq::Error) -> Transport {
    Transport { host: "GitLab", error }
}

pub struct GitLab {
    agent: ureq::Agent,
    api: String,
    web: String,
    token: String,
    repo: RepoRef,
    account: OnceLock<Option<Value>>,
    settings: OnceLock<Option<Value>>,
    /// What each commit a merged results pipeline ran on was made of, which never changes.
    parents: Mutex<HashMap<String, Vec<String>>>,
}

// GitLab before 17.11 knows only this parameter.
const MERGE_WHEN_PIPELINE_SUCCEEDS: &str = "merge_when_pipeline_succeeds";

impl GitLab {
    fn drop_stale_drafts(&self, path: &str, wanted: &[&Value]) -> Result<()> {
        for old in self.pages(path)?.iter().filter(|d| wanted.iter().any(|w| same_draft(w, d))) {
            self.request("DELETE", &format!("{path}/{}", number(old, "id")), None)?;
        }
        Ok(())
    }

    fn take_back_drafts(&self, id: u64, path: &str, drafts: Vec<u64>) {
        for d in drafts {
            if let Err(e) = self.request("DELETE", &format!("{path}/{d}"), None) {
                tracing::warn!(target: "murdock::http", "draft note {d} on !{id} not taken back: {e:#}");
            }
        }
    }

    pub fn from_auth(repo: RepoRef, auth: &ProviderAuth) -> Result<Self> {
        let token = auth.token.as_deref().filter(|s| !s.trim().is_empty()).context("gitlab: no token")?;
        let host = auth.host.as_deref().unwrap_or("gitlab.com").trim_end_matches('/');
        let web = if host.starts_with("http://") || host.starts_with("https://") {
            host.to_string()
        } else {
            format!("https://{host}")
        };
        Ok(Self::with_base_url(&format!("{web}/api/v4"), &web, repo, token))
    }

    pub fn probe_client(auth: &ProviderAuth) -> Result<Self> {
        Self::from_auth(
            RepoRef { provider: Some(ProviderKind::GitLab), workspace: String::new(), repo: String::new() },
            auth,
        )
    }

    pub fn with_base_url(api: &str, web: &str, repo: RepoRef, token: &str) -> Self {
        Self {
            agent: murdock_http::agent(Duration::from_secs(10), Duration::from_secs(60)),
            api: api.trim_end_matches('/').into(),
            web: web.trim_end_matches('/').into(),
            token: token.into(),
            repo,
            account: OnceLock::new(),
            settings: OnceLock::new(),
            parents: Mutex::default(),
        }
    }

    fn bearer(&self) -> String {
        format!("Bearer {}", self.token)
    }

    // recursion: only a refused write asks who the token is, and that is a read, which
    // `action_refused` never asks about; cycle: GitLab::answer, GitLab::get, GitLab::request;
    // deep test: a_refused_write_asks_who_the_token_is_once
    fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
        let url = format!("{}{}", self.api, path);
        let start = Instant::now();
        crate::trace::count_http();
        crate::requests::note(ProviderKind::GitLab, method, &url);
        let auth = self.bearer();
        let token = auth.as_str();
        let result = match (method, body) {
            ("GET", _) => self.agent.get(&url).header("Authorization", token).call(),
            ("DELETE", _) => self.agent.delete(&url).header("Authorization", token).call(),
            ("POST", Some(body)) => self.agent.post(&url).header("Authorization", token).send_json(&body),
            ("POST", None) => self.agent.post(&url).header("Authorization", token).send_empty(),
            ("PUT", Some(body)) => self.agent.put(&url).header("Authorization", token).send_json(&body),
            ("PUT", None) => self.agent.put(&url).header("Authorization", token).send_empty(),
            _ => bail!("unsupported GitLab request {method}"),
        };
        self.answer(method, &url, start, result)
    }

    fn answer(
        &self,
        method: &str,
        url: &str,
        start: Instant,
        result: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<Value> {
        crate::trace::http_took(start.elapsed().as_millis());
        murdock_http::log(start, method, url, result.as_ref().ok().map(|r| r.status().as_u16()));
        let mut response = result.map_err(unreached).with_context(|| format!("gitlab {method} {url}"))?;
        let status = response.status();
        // An answer that breaks off is no answer: the request may have been taken all the same.
        let data =
            response.body_mut().read_to_string().map_err(unreached).context("reading GitLab response")?;
        if !status.is_success() {
            let message = error_message(&data);
            if murdock_http::action_refused(method, status.as_u16(), || {
                self.get("/user")
                    .is_err_and(|e| e.downcast_ref::<HttpError>().is_some_and(|h| h.status == 401))
            }) {
                return Err(
                    murdock_http::ActionRefused(format!("GitLab refused this action: {message}")).into()
                );
            }
            return Err(HttpError { status: status.as_u16(), message }.into());
        }
        if data.trim().is_empty() {
            Ok(Value::Null)
        } else {
            serde_json::from_str(&data).context("GitLab JSON")
        }
    }

    fn get(&self, path: &str) -> Result<Value> {
        self.request("GET", path, None)
    }
    fn post(&self, path: &str, body: Value) -> Result<Value> {
        self.request("POST", path, Some(body))
    }
    fn approval(&self, id: u64, head: &str) -> Result<()> {
        match self.request("POST", &format!("{}/approve", self.mr(id)), Some(json!({"sha": head}))) {
            Err(e) if e.is::<murdock_http::ActionRefused>() => Err(e.context(
                "GitLab would not take this approval from you: the project may not let authors approve their own merge requests, or you have approved already"
            )),
            other => other.map(|_| ()),
        }
    }

    fn put(&self, path: &str, body: Value) -> Result<Value> {
        self.request("PUT", path, Some(body))
    }

    fn get_text(&self, path: &str) -> Result<String> {
        let url = format!("{}{}", self.api, path);
        crate::trace::count_http();
        crate::requests::note(ProviderKind::GitLab, "GET", &url);
        let mut response = self
            .agent
            .get(&url)
            .header("Authorization", self.bearer().as_str())
            .call()
            .map_err(unreached)
            .with_context(|| format!("gitlab GET {url}"))?;
        let status = response.status();
        let data = response.body_mut().read_to_string().context("reading GitLab log")?;
        if !status.is_success() {
            return Err(HttpError { status: status.as_u16(), message: error_message(&data) }.into());
        }
        Ok(data)
    }

    fn pages(&self, path: &str) -> Result<Vec<Value>> {
        answers::pages("GitLab", path, |path| self.get(path), Value::as_array)
    }

    fn project(&self) -> String {
        format!("/projects/{}", urlencode(&self.repo.full_name()))
    }
    fn mr(&self, id: u64) -> String {
        format!("{}/merge_requests/{id}", self.project())
    }

    /// Those of merge request `id`, the newest first; its own come before those of its branch.
    fn pipelines(&self, id: u64) -> Result<Vec<Value>> {
        let list = self.get(&format!("{}/pipelines?per_page=20", self.mr(id)))?;
        Ok(list.as_array().cloned().unwrap_or_default())
    }

    fn jobs_of(&self, pipeline: &Value) -> Result<Vec<Build>> {
        let pid = number(pipeline, "id");
        let sha = string(pipeline, "sha").unwrap_or("");
        let on = if on_a_merged_commit(pipeline) { RanOn::Merge } else { RanOn::Commit };
        let ran_on = (!sha.is_empty()).then(|| on(sha.to_string()));
        let jobs = self.pages(&format!("{}/pipelines/{pid}/jobs?include_retried=false", self.project()));
        let mut out: Vec<Build> = match jobs {
            Ok(jobs) if !jobs.is_empty() => jobs
                .iter()
                .filter(|j| ran(j))
                .map(|j| Build {
                    links: Vec::new(),
                    ran_on: ran_on.clone(),
                    name: job_name(j),
                    state: if let_fail(j) { BuildState::Passed } else { pipeline_state(string(j, "status")) },
                    url: string(j, "web_url").map(str::to_owned),
                    description: if let_fail(j) {
                        Some("failed, as the pipeline allows".into())
                    } else {
                        string(j, "failure_reason").map(str::to_owned)
                    },
                    updated_on: string(j, "finished_at")
                        .or_else(|| string(j, "started_at"))
                        .or_else(|| string(j, "created_at"))
                        .unwrap_or("")
                        .into(),
                })
                .collect(),
            _ if !ran(pipeline) => Vec::new(),
            _ => vec![Build {
                links: Vec::new(),
                ran_on: ran_on.clone(),
                name: format!("Pipeline #{pid}"),
                state: pipeline_state(string(pipeline, "status")),
                url: string(pipeline, "web_url").map(str::to_owned),
                description: string(pipeline, "source").map(str::to_owned),
                updated_on: string(pipeline, "updated_at").unwrap_or("").into(),
            }],
        };
        if let Ok(deployments) =
            self.get(&format!("{}/deployments?order_by=id&sort=desc&per_page=50", self.project()))
        {
            for d in deployments.as_array().into_iter().flatten().filter(|d| string(d, "sha") == Some(sha)) {
                let (Some(url), Some(job)) = (
                    d.pointer("/environment/external_url").and_then(Value::as_str).filter(|u| !u.is_empty()),
                    d.pointer("/deployable/web_url").and_then(Value::as_str),
                ) else {
                    continue;
                };
                let title = d.pointer("/environment/name").and_then(Value::as_str).unwrap_or("").to_string();
                let link = crate::forge::RunLink { url: url.into(), title };
                if let Some(b) = out.iter_mut().find(|b| b.url.as_deref() == Some(job))
                    && !b.links.contains(&link)
                {
                    b.links.push(link);
                }
            }
        }
        out.sort_by(|a, b| b.updated_on.cmp(&a.updated_on));
        Ok(out)
    }

    fn settings(&self) -> Option<&Value> {
        self.settings.get_or_init(|| self.get(&self.project()).ok()).as_ref()
    }

    fn account(&self) -> Option<&Value> {
        self.account.get_or_init(|| self.get("/user").ok()).as_ref()
    }
    fn username(&self) -> Option<&str> {
        self.account().and_then(|v| string(v, "username"))
    }

    pub fn probe(auth: &ProviderAuth, repo: Option<&RepoRef>) -> Result<Identity, ProbeError> {
        let client = Self::probe_client(auth).map_err(|e| ProbeError::Incomplete(e.to_string()))?;
        let user = client.get("/user").map_err(probe_error)?;
        let name = string(&user, "name")
            .filter(|s| !s.is_empty())
            .or_else(|| string(&user, "username"))
            .unwrap_or("GitLab user")
            .to_string();
        if let Some(repo) = repo.filter(|r| r.provider.is_none() || r.provider == Some(ProviderKind::GitLab))
        {
            let path =
                format!("/projects/{}/merge_requests?state=opened&per_page=1", urlencode(&repo.full_name()));
            client.get(&path).map_err(|e| match probe_error(e) {
                ProbeError::Other(_) => ProbeError::RepoHidden(repo.full_name()),
                other => other,
            })?;
        }
        let (workspaces, workspaces_note) = match client.workspaces() {
            Ok(names) => (names, None),
            Err(error) => {
                (vec![string(&user, "username").unwrap_or("").to_string()], Some(error.to_string()))
            }
        };
        Ok(Identity { name, workspaces, workspaces_note, scopes: None })
    }

    pub fn workspaces(&self) -> Result<Vec<String>> {
        let mut names: Vec<String> = self.all_repositories()?.into_iter().map(|r| r.repo.workspace).collect();
        if let Some(me) = self.username() {
            names.push(me.to_string());
        }
        names.sort_unstable();
        names.dedup();
        Ok(names)
    }

    pub fn all_repositories(&self) -> Result<Vec<RepoSummary>> {
        Ok(self
            .pages("/projects?membership=true&simple=true&archived=false&order_by=last_activity_at")?
            .iter()
            .filter_map(repository_summary)
            .collect())
    }

    pub fn search(&self, query: &str, rows: usize) -> Result<(Vec<RepoSummary>, bool)> {
        let mut path = format!(
            "/projects?membership=true&simple=true&archived=false&order_by=last_activity_at&per_page={rows}"
        );
        if !query.is_empty() {
            path.push_str(&format!("&search_namespaces=true&search={}", urlencode(query)));
        }
        let answer = self.get(&path)?;
        let list = answer.as_array().context("GitLab list was not an array")?;
        Ok((list.iter().filter_map(repository_summary).collect(), list.len() >= rows))
    }

    /// The merge requests the person opened and those they review, last changed first.
    pub fn touched(&self) -> Result<Vec<super::lately::Touched>> {
        let ask = |whose: String, mine: bool| {
            let answer = self.get(&format!("/merge_requests?{whose}&order_by=updated_at&per_page=100"))?;
            let of = |v: &Value| {
                let full = v.pointer("/references/full")?.as_str()?.rsplit_once('!')?.0;
                let (workspace, repo) = full.rsplit_once('/')?;
                let merged = string(v, "merged_at");
                Some(super::lately::Touched {
                    repo: RepoRef {
                        provider: Some(ProviderKind::GitLab),
                        workspace: workspace.into(),
                        repo: repo.into(),
                    },
                    mine,
                    state: match string(v, "state") {
                        Some("opened") => PrState::Open,
                        Some("merged") => PrState::Merged,
                        _ => PrState::Declined,
                    },
                    at: merged.or(string(v, "updated_at")).unwrap_or_default().into(),
                })
            };
            Ok(super::lately::list(&answer)?.iter().filter_map(of).collect::<Vec<_>>())
        };
        let reviewed = || {
            let me = self.username().context("GitLab did not say who you are")?;
            ask(format!("scope=all&reviewer_username={}", urlencode(me)), false)
        };
        super::lately::both(|| ask("scope=created_by_me".into(), true), reviewed)
    }

    pub fn repository(&self, workspace: &str, slug: &str) -> Result<RepoSummary> {
        repository_summary(&self.get(&format!("/projects/{}", urlencode(&format!("{workspace}/{slug}"))))?)
            .context("GitLab's answer names no project")
    }

    pub fn repositories(&self, workspace: &str) -> Result<Vec<RepoSummary>> {
        Ok(self
            .all_repositories()?
            .into_iter()
            .filter(|r| r.repo.workspace.eq_ignore_ascii_case(workspace))
            .collect())
    }

    fn verdicts(&self, id: u64) -> Result<Verdicts> {
        let v = self.get(&format!("{}/approvals", self.mr(id)))?;
        let approved = v
            .get("approved_by")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|a| a.pointer("/user/username").and_then(Value::as_str).map(str::to_owned))
            .collect();
        let changes = match self.get(&format!("{}/reviewers", self.mr(id))) {
            Ok(r) => r
                .as_array()
                .into_iter()
                .flatten()
                .filter(|r| string(r, "state") == Some("requested_changes"))
                .filter_map(|r| r.pointer("/user/username").and_then(Value::as_str).map(str::to_owned))
                .collect(),
            Err(e) => {
                tracing::debug!(target: "murdock::http", "!{id} reviewer states unread: {e:#}");
                Vec::new()
            }
        };
        Ok(Verdicts { approved, changes })
    }

    fn verdicts_of(&self, raw: &[Value]) -> HashMap<u64, Verdicts> {
        let mut out = HashMap::new();
        let asker = (self.api.clone(), sha1_smol::Sha1::from(&self.token).digest().to_string());
        if refused().contains(&asker) {
            return out;
        }
        for chunk in raw.chunks(VERDICTS_PER_QUERY) {
            let iids: Vec<String> = chunk.iter().map(|v| number(v, "iid").to_string()).collect();
            match self.graphql(VERDICTS, json!({"path": self.repo.full_name(), "iids": iids})) {
                Ok(data) => out.extend(
                    data.pointer("/project/mergeRequests/nodes")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|n| Some((string(n, "iid")?.parse().ok()?, Verdicts::of_graphql(n)?))),
                ),
                Err(e) => {
                    let never = will_not_run(&e);
                    let then = if never { ", and not asked again" } else { "" };
                    tracing::warn!(target: "murdock::http", "approvals of a GitLab list unread{then}: {e:#}");
                    if never {
                        refused().insert(asker);
                    }
                    break;
                }
            }
        }
        out
    }

    fn rows(&self, raw: &[Value]) -> Vec<PullRequest> {
        let mut verdicts = self.verdicts_of(raw);
        raw.iter().map(|v| self.parse_with(v, verdicts.remove(&number(v, "iid")))).collect()
    }

    fn parse_with(&self, raw: &Value, verdicts: Option<Verdicts>) -> PullRequest {
        let partial = verdicts.is_none();
        PullRequest { partial, ..self.parse_pr(raw, &verdicts.unwrap_or_default()) }
    }

    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        let url = format!("{}/graphql", self.api.strip_suffix("/v4").unwrap_or(&self.api));
        let start = Instant::now();
        crate::trace::count_http();
        crate::requests::note(ProviderKind::GitLab, "POST", &url);
        let body = json!({"query": query, "variables": variables});
        let sent = self.agent.post(&url).header("Authorization", self.bearer().as_str()).send_json(&body);
        let mut said = self.answer("POST", &url, start, sent)?;
        let errors = said.get("errors").map(Value::to_string).unwrap_or_default();
        match said.get_mut("data").map(Value::take) {
            Some(data) if data.is_object() => Ok(data),
            Some(_) => bail!("gitlab graphql answered nothing: {errors}"),
            None if errors.is_empty() => bail!("gitlab graphql answered without data"),
            None => Err(NotRun(errors).into()),
        }
    }

    fn parse_pr(&self, raw: &Value, verdicts: &Verdicts) -> PullRequest {
        let me = self.username();
        let approved_by = &verdicts.approved;
        let mut reviewers: Vec<Reviewer> = raw
            .get("reviewers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|r| {
                let username = string(r, "username")?;
                Some(Reviewer {
                    id: r.get("id").and_then(Value::as_u64).map(|n| n.to_string()),
                    name: username.into(),
                    approved: approved_by.iter().any(|a| a == username),
                    changes_requested: verdicts.changes.iter().any(|a| a == username),
                    asked_again: false,
                    is_me: me == Some(username),
                    avatar: string(r, "avatar_url").map(str::to_owned),
                })
            })
            .collect();
        for a in approved_by {
            if !reviewers.iter().any(|r| &r.name == a) {
                reviewers.push(Reviewer {
                    id: None,
                    name: a.clone(),
                    approved: true,
                    changes_requested: false,
                    asked_again: false,
                    is_me: me == Some(a.as_str()),
                    avatar: None,
                });
            }
        }
        reviewers.sort_by(|a, b| a.name.cmp(&b.name));
        let state = match string(raw, "state") {
            Some("opened" | "locked") => PrState::Open,
            Some("merged") => PrState::Merged,
            _ => PrState::Declined,
        };
        let author = raw.pointer("/author/username").and_then(Value::as_str).unwrap_or("unknown");
        let same_project = raw.get("source_project_id") == raw.get("target_project_id");
        PullRequest {
            id: number(raw, "iid"),
            title: strip_draft(string(raw, "title").unwrap_or("")).into(),
            description: string(raw, "description").unwrap_or("").into(),
            description_raw: None,
            state,
            author: author.into(),
            author_is_me: me == Some(author),
            author_avatar: raw.pointer("/author/avatar_url").and_then(Value::as_str).map(str::to_owned),
            source_branch: string(raw, "source_branch").unwrap_or("").into(),
            source_url: if same_project {
                Some(format!("{}/{}.git", self.web, self.repo.full_name()))
            } else {
                None
            },
            from_fork: !same_project,
            source_commit: string(raw, "sha").map(str::to_owned),
            destination_branch: string(raw, "target_branch").unwrap_or("").into(),
            draft: raw
                .get("draft")
                .or_else(|| raw.get("work_in_progress"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            comment_count: number(raw, "user_notes_count"),
            approvals: reviewers.iter().filter(|r| r.approved).count() as u64,
            reviewer_is_me: reviewers.iter().any(|r| r.is_me),
            reviewers,
            created_on: string(raw, "created_at").unwrap_or("").into(),
            updated_on: string(raw, "updated_at").unwrap_or("").into(),
            url: string(raw, "web_url").map(str::to_owned),
            tracker: None,
            stack: None,
            partial: false,
            destination_commit: None,
            declined: (state == PrState::Declined).then(|| Declined {
                by: raw.pointer("/closed_by/username").and_then(Value::as_str).map(str::to_owned),
                why: None,
            }),
            joined_by: string(raw, "merge_commit_sha")
                .filter(|_| state == PrState::Merged && string(raw, "squash_commit_sha").is_some())
                .map(str::to_owned),
            as_of: Default::default(),
            merge_commit: string(raw, "squash_commit_sha")
                .or_else(|| string(raw, "merge_commit_sha"))
                .filter(|_| state == PrState::Merged)
                .map(str::to_owned),
        }
    }

    fn parse_note(&self, note: &Value, parent: Option<u64>, resolved: bool) -> Comment {
        let author = note.pointer("/author/username").and_then(Value::as_str).unwrap_or("unknown");
        Comment {
            author_id: None,
            body_raw: None,
            kept: false,
            edited: false,
            id: number(note, "id"),
            author: author.into(),
            author_is_me: self.username() == Some(author),
            author_avatar: note.pointer("/author/avatar_url").and_then(Value::as_str).map(str::to_owned),
            body: string(note, "body").unwrap_or("").into(),
            created_on: string(note, "created_at").unwrap_or("").into(),
            parent,
            deleted: false,
            inline: note.get("position").and_then(anchor),
            pending: false,
            resolved,
        }
    }

    fn discussions(&self, id: u64) -> Result<Vec<Value>> {
        self.pages(&format!("{}/discussions", self.mr(id)))
    }

    fn discussion_of(&self, id: u64, note: u64) -> Result<Value> {
        self.discussions(id)?
            .into_iter()
            .find(|d| notes(d).any(|n| number(n, "id") == note))
            .with_context(|| format!("no discussion on !{id} holds comment {note}"))
    }

    fn shown(&self, id: u64) -> Result<Shown> {
        let raw = self.get(&self.mr(id))?;
        let refs = raw.get("diff_refs").filter(|r| !r.is_null()).context("merge request has no diff yet")?;
        let text = match self.get_text(&format!("{}/raw_diffs", self.mr(id))) {
            Err(e) if not_found(&e) => String::new(),
            said => said?,
        };
        let diff = review::parse(&text, Scope::PullRequest(id));
        let into = string(&raw, "target_branch").map(Into::into);
        Ok(Shown { refs: refs.clone(), into, lines: LineMap::from_diff(&diff), diff })
    }

    fn titled(title: &str, draft: bool) -> String {
        let bare = strip_draft(title);
        if draft { format!("Draft: {bare}") } else { bare.to_string() }
    }
}

fn error_message(data: &str) -> String {
    let Ok(v) = serde_json::from_str::<Value>(data) else { return data.to_string() };
    let flat = |m: &Value| -> Option<String> {
        match m {
            Value::String(s) => Some(s.clone()),
            Value::Array(a) => Some(a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("; ")),
            Value::Object(o) => Some(
                o.iter()
                    .map(|(k, v)| match v {
                        Value::Array(a) => format!(
                            "{k} {}",
                            a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
                        ),
                        other => format!("{k} {other}"),
                    })
                    .collect::<Vec<_>>()
                    .join("; "),
            ),
            _ => None,
        }
    };
    v.get("message")
        .and_then(flat)
        .or_else(|| {
            let code = string(&v, "error").map(|e| format!("{e}: ")).unwrap_or_default();
            Some(format!("{code}{}", string(&v, "error_description")?))
        })
        .or_else(|| string(&v, "error").map(str::to_owned))
        .unwrap_or_else(|| data.to_string())
}

fn job_name(j: &Value) -> String {
    let name = string(j, "name").unwrap_or("job");
    match string(j, "stage") {
        Some(stage) if stage != name => format!("{stage} · {name}"),
        _ => name.into(),
    }
}

#[derive(Default)]
struct Verdicts {
    approved: Vec<String>,
    changes: Vec<String>,
}

#[derive(Debug)]
struct NotRun(String);

impl fmt::Display for NotRun {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "gitlab does not run this graphql question: {}", self.0)
    }
}

impl std::error::Error for NotRun {}

fn will_not_run(e: &anyhow::Error) -> bool {
    e.downcast_ref::<NotRun>().is_some()
        || e.downcast_ref::<HttpError>().is_some_and(|h| matches!(h.status, 400 | 403 | 404 | 422))
}

fn refused() -> MutexGuard<'static, HashSet<(String, String)>> {
    static REFUSED: LazyLock<Mutex<HashSet<(String, String)>>> = LazyLock::new(Mutex::default);
    REFUSED.lock().unwrap_or_else(|e| e.into_inner())
}

const VERDICTS_PER_QUERY: usize = 100;

const VERDICTS: &str = "query($path:ID!,$iids:[String!]){project(fullPath:$path){\
    mergeRequests(iids:$iids,first:100){nodes{iid approvedBy{nodes{username}} \
    reviewers{nodes{username mergeRequestInteraction{reviewState}}}}}}}";

impl Verdicts {
    fn of_graphql(mr: &Value) -> Option<Self> {
        let people = |at: &str| mr.pointer(at).and_then(Value::as_array).map(|all| all.iter());
        let name = |u: &Value| string(u, "username").map(str::to_owned);
        let asked = |u: &&Value| {
            u.pointer("/mergeRequestInteraction/reviewState") == Some(&json!("REQUESTED_CHANGES"))
        };
        Some(Self {
            approved: people("/approvedBy/nodes")?.filter_map(name).collect(),
            changes: people("/reviewers/nodes")?.filter(asked).filter_map(name).collect(),
        })
    }
}

fn merge_payload(req: &MergeRequest) -> Result<Value> {
    let squash = match req.strategy {
        MergeStrategy::Squash => true,
        MergeStrategy::MergeCommit | MergeStrategy::FastForward => false,
        other => {
            bail!("GitLab merges by its project's merge method; {other:?} is not available here")
        }
    };
    let mut payload = json!({"squash": squash, "should_remove_source_branch": req.close_source_branch});
    if let Some(message) = &req.message {
        payload[if squash { "squash_commit_message" } else { "merge_commit_message" }] = json!(message);
    }
    if let Some(head) = &req.head {
        payload["sha"] = json!(head);
    }
    Ok(payload)
}

fn strategies(project: &Value) -> Vec<MergeStrategy> {
    let plain = match string(project, "merge_method") {
        Some("ff") => MergeStrategy::FastForward,
        _ => MergeStrategy::MergeCommit,
    };
    match string(project, "squash_option") {
        Some("never") => vec![plain],
        Some("always") => vec![MergeStrategy::Squash],
        Some("default_on") => vec![MergeStrategy::Squash, plain],
        _ => vec![plain, MergeStrategy::Squash],
    }
}

pub(crate) fn is_bot(username: &str) -> bool {
    username.contains("_bot_") || username.starts_with("duo-") || username == "ghost"
}

fn strip_draft(title: &str) -> &str {
    let t = title.trim_start();
    for prefix in ["Draft:", "[Draft]", "(Draft)", "draft:", "WIP:", "[WIP]"] {
        if let Some(rest) = t.strip_prefix(prefix) {
            return rest.trim_start();
        }
    }
    t
}

fn notes(d: &Value) -> impl Iterator<Item = &Value> {
    d.get("notes").and_then(Value::as_array).into_iter().flatten()
}

struct Shown {
    refs: Value,
    into: Option<String>,
    diff: Diff,
    lines: LineMap,
}

impl Shown {
    fn position(&self, a: &InlineAnchor, read: &ReadAt) -> Result<Value> {
        read.holds(a, string(&self.refs, "head_sha"), self.into.as_deref())?;
        if a.is_on_the_base()
            && let (Some(read), Some(now)) = (&read.base, string(&self.refs, "base_sha"))
            && !crate::git::same_commit(read, now)
        {
            return Err(super::Moved::Base.into());
        }
        let (last, start, new) = match (a.to, a.from) {
            (Some(line), _) => (line, a.start_to, true),
            (_, Some(line)) => (line, a.start_from, false),
            _ => bail!("inline comment needs a line"),
        };
        let file = self.diff.files.iter().find(|f| f.path == a.path);
        let end = self.point(file, &a.path, last, new);
        let mut p = json!({
            "position_type": "text",
            "base_sha": self.refs.get("base_sha"),
            "start_sha": self.refs.get("start_sha"),
            "head_sha": self.refs.get("head_sha"),
            "new_path": a.path,
            "old_path": file.and_then(|f| f.old_path.as_ref()).unwrap_or(&a.path),
        });
        for side in ["old_line", "new_line"] {
            if !end[side].is_null() {
                p[side] = end[side].clone();
            }
        }
        if let Some(start) = start.filter(|s| *s != last) {
            p["line_range"] = json!({"start": self.point(file, &a.path, start, new), "end": end});
        }
        Ok(p)
    }

    fn point(&self, file: Option<&FileDiff>, path: &str, n: u32, new: bool) -> Value {
        let one_side = || if new { (None, Some(n)) } else { (Some(n), None) };
        let (mut old, mut now) = one_side();
        let mut code = None;
        if let Some(file) = file {
            let hit = file.hunks.iter().find_map(|h| {
                let i = h.lines.iter().position(|l| if new { l.new_no == now } else { l.old_no == old })?;
                let before = |not: LineKind| h.lines[..i].iter().filter(|l| l.kind != not).count() as u32;
                let at = (h.old_start + before(LineKind::Added), h.new_start + before(LineKind::Removed));
                Some((&h.lines[i], at))
            });
            let outside = || {
                let there = if new {
                    self.lines.back(path, n)
                } else {
                    self.lines.forward(file.old_path.as_deref().unwrap_or(path), n)
                };
                there.map(|(_, m)| if new { (m, n) } else { (n, m) })
            };
            if let Some((line, at)) = hit {
                (old, now, code) = (line.old_no, line.new_no, Some(at));
            } else if let Some(at) = outside() {
                (old, now, code) = (Some(at.0), Some(at.1), Some(at));
            }
        }
        let mut p = json!({"old_line": old, "new_line": now});
        match (old, now) {
            (None, _) => p["type"] = json!("new"),
            (_, None) => p["type"] = json!("old"),
            _ => {}
        }
        if let Some((o, n)) = code {
            p["line_code"] = json!(format!("{}_{o}_{n}", sha1_smol::Sha1::from(path).digest()));
        }
        p
    }
}

fn same_draft(wanted: &Value, there: &Value) -> bool {
    let line = |v: &Value, k: &str| v.pointer(&format!("/position/{k}")).and_then(Value::as_u64);
    let file = |v: &Value| v.pointer("/position/new_path").and_then(Value::as_str).map(str::to_owned);
    string(wanted, "note") == string(there, "note")
        && string(wanted, "in_reply_to_discussion_id") == string(there, "discussion_id")
        && file(wanted) == file(there)
        && ["new_line", "old_line"].iter().all(|k| line(wanted, k) == line(there, k))
}

fn unplaced(a: &InlineAnchor) -> anyhow::Error {
    let line = a.to.or(a.from).unwrap_or_default();
    anyhow::anyhow!("GitLab takes no comment on {}:{line}: its own diff does not show that line", a.path)
}

fn anchor(p: &Value) -> Option<InlineAnchor> {
    if p.is_null() {
        return None;
    }
    let line = |v: &Value, k: &str| v.get(k).and_then(Value::as_u64).map(|n| n as u32);
    let to = line(p, "new_line");
    let from = if to.is_none() { line(p, "old_line") } else { None };
    let path = string(p, "new_path").or_else(|| string(p, "old_path"))?;
    let (mut start_to, mut start_from) = match p.pointer("/line_range/start") {
        Some(s) => (line(s, "new_line"), line(s, "old_line")),
        None => (None, None),
    };
    match to {
        Some(_) if start_to.is_some() => start_from = None,
        None if start_from.is_some() => start_to = None,
        _ => {}
    }
    Some(InlineAnchor {
        path: path.into(),
        to,
        from,
        start_to: start_to.filter(|s| Some(*s) != to),
        start_from: start_from.filter(|s| Some(*s) != from),
    })
}

fn ran(v: &Value) -> bool {
    !matches!(string(v, "status"), Some("manual" | "skipped"))
}

/// A merged results pipeline: its commit is on neither branch.
fn on_a_merged_commit(pipeline: &Value) -> bool {
    string(pipeline, "ref").is_some_and(|r| r.starts_with("refs/merge-requests/") && r.ends_with("/merge"))
}

fn let_fail(job: &Value) -> bool {
    job["allow_failure"] == true && matches!(string(job, "status"), Some("failed" | "canceled"))
}

fn pipeline_state(status: Option<&str>) -> BuildState {
    match status {
        Some("success") => BuildState::Passed,
        Some("failed") => BuildState::Failed,
        Some("canceled" | "skipped") => BuildState::Stopped,
        Some("running" | "pending" | "created" | "preparing" | "waiting_for_resource" | "scheduled") => {
            BuildState::Running
        }
        _ => BuildState::Unknown,
    }
}

fn repository_summary(v: &Value) -> Option<RepoSummary> {
    let full = string(v, "path_with_namespace")?;
    let (workspace, slug) = full.rsplit_once('/')?;
    Some(RepoSummary {
        repo: RepoRef {
            provider: Some(ProviderKind::GitLab),
            workspace: workspace.into(),
            repo: slug.into(),
        },
        name: string(v, "name").unwrap_or(slug).into(),
        ssh_url: string(v, "ssh_url_to_repo").map(str::to_owned),
        https_url: string(v, "http_url_to_repo").map(str::to_owned),
        avatar: string(v, "avatar_url")
            .or_else(|| v.pointer("/namespace/avatar_url").and_then(Value::as_str))
            .map(str::to_owned),
        changed: string(v, "last_activity_at").map(str::to_owned),
    })
}

fn test_failures(report: &Value, step: Option<&str>) -> Vec<super::TestFailure> {
    let mut out = Vec::new();
    for suite in report.get("test_suites").and_then(Value::as_array).into_iter().flatten() {
        let job = string(suite, "name").unwrap_or("tests");
        if step.is_some_and(|w| w != job) {
            continue;
        }
        for c in suite.get("test_cases").and_then(Value::as_array).into_iter().flatten() {
            if !matches!(string(c, "status"), Some("failed" | "error")) {
                continue;
            }
            let name = string(c, "name").unwrap_or("test");
            out.push(super::TestFailure {
                step: job.to_string(),
                name: match string(c, "classname") {
                    Some(class) if !class.is_empty() => format!("{class} › {name}"),
                    _ => name.to_string(),
                },
                message: string(c, "system_output")
                    .or_else(|| string(c, "stack_trace"))
                    .map(str::trim)
                    .filter(|m| !m.is_empty())
                    .map(str::to_owned),
                at: string(c, "file").filter(|f| !f.is_empty()).map(str::to_owned),
            });
        }
    }
    out
}

fn not_found(e: &anyhow::Error) -> bool {
    e.downcast_ref::<HttpError>().is_some_and(|h| h.status == 404)
}

/// It leaves out whoever it does not take, and answers as if all were well.
const LEFT_OUT: &str = "GitLab left them out; they may not be in the project any more";

fn user_ids(ids: &[&str]) -> Result<Vec<u64>> {
    ids.iter().map(|s| s.parse::<u64>().with_context(|| format!("`{s}` is not a GitLab user id"))).collect()
}

/// GitLab answers 200 to a change of a merge request that merged meanwhile, and leaves it as it was.
fn not_done(why: String) -> anyhow::Error {
    murdock_http::ActionRefused(why).into()
}

impl Forge for GitLab {
    fn kind(&self) -> ProviderKind {
        ProviderKind::GitLab
    }
    fn capabilities(&self) -> Capabilities {
        let read = self.settings.get().and_then(Option::as_ref);
        Capabilities {
            decline_takes_why: false,
            merge_strategies: match read {
                Some(p) => strategies(p),
                None => vec![MergeStrategy::Squash, MergeStrategy::MergeCommit],
            },
            request_changes: false,
            rerequests: false,
            skip_ci: None,
            deletes_source_on_merge: true,
            merges_stacks: false,
            merge_after_squash: read.and_then(|p| string(p, "merge_method")).is_some_and(|m| m != "ff"),
            strategies_read: read.is_some(),
            authors_approve: read
                .and_then(|p| p.get("merge_requests_author_approval"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }
    }
    fn owner(&self) -> crate::review::private::Owner {
        answers::owner(&self.web, self.account(), || self.get("/user"), &self.token)
    }
    fn my_id(&self) -> Option<String> {
        Some(self.account()?.get("id")?.as_u64()?.to_string())
    }
    fn me(&self) -> Option<Person> {
        Some(person("GitLab", self.account()?, "username"))
    }
    fn signs_as(&self) -> Option<Person> {
        Some(Person { name: self.username()?.into(), ..self.me()? })
    }
    fn repository_picture(&self) -> Option<String> {
        self.get(&self.project()).ok().and_then(|v| {
            string(&v, "avatar_url")
                .or_else(|| v.pointer("/namespace/avatar_url").and_then(Value::as_str))
                .map(str::to_owned)
        })
    }
    fn merge_rules(&self, pr: &PullRequest) -> Result<Option<super::rules::MergeRules>> {
        use super::rules::{self, MergeRules};
        let ask = |approvals: bool| {
            let about = json!({"path": self.repo.full_name(), "iid": pr.id.to_string()});
            let data = &self.graphql(&rules::gitlab_query(approvals), about).ok()?;
            Some((rules::of_gitlab(data)?, rules::gitlab_auto_merge(data, pr), rules::gitlab_may_edit(data)))
        };
        let (mut checks, auto_merge, may_edit) = match ask(true).or_else(|| ask(false)) {
            Some(read) => read,
            None => {
                let raw = self.get(&self.mr(pr.id))?;
                let on = raw[MERGE_WHEN_PIPELINE_SUCCEEDS] == true && string(&raw, "state") == Some("opened");
                let status = string(&raw, "detailed_merge_status").unwrap_or_default();
                (rules::of_gitlab_status(status), on.then_some(true), None)
            }
        };
        if checks.iter().any(|c| c.rule == rules::Rule::External && c.blocks)
            && let Ok(list) = self.get(&format!("{}/status_checks", self.mr(pr.id)))
        {
            rules::name_external(&mut checks, &list);
        }
        let strategies = self.settings.get().and_then(Option::as_ref).map(strategies);
        Ok(Some(MergeRules { checks, strategies, may_bypass: false, auto_merge, may_edit }))
    }
    fn workspace_picture(&self) -> Option<String> {
        self.get(&format!("/namespaces/{}", urlencode(&self.repo.workspace)))
            .ok()
            .and_then(|v| string(&v, "avatar_url").map(str::to_owned))
            .map(|a| if a.starts_with('/') { format!("{}{a}", self.web) } else { a })
    }
    fn commit_url(&self, sha: &str) -> Option<String> {
        Some(format!("{}/{}/-/commit/{sha}", self.web, self.repo.full_name()))
    }
    fn file_url(&self, sha: &str, path: &str, line: Option<u32>) -> Option<String> {
        let at = line.map(|n| format!("#L{n}")).unwrap_or_default();
        Some(format!("{}/{}/-/blob/{sha}/{path}{at}", self.web, self.repo.full_name()))
    }
    fn settings_links(&self) -> Vec<(&'static str, String)> {
        let base = format!("{}/{}/-/settings", self.web, self.repo.full_name());
        vec![
            ("Merge requests", format!("{base}/merge_requests")),
            ("Protected branches", format!("{base}/repository#js-protected-branches-settings")),
        ]
    }

    fn prs_updated_since(&self, since: u64) -> Result<Option<Vec<PullRequest>>> {
        let Some(at) = chrono::DateTime::from_timestamp(since as i64, 0) else { return Ok(None) };
        let list = self.get(&format!(
            "{}/merge_requests?state=all&updated_after={}&order_by=updated_at&per_page=100",
            self.project(),
            urlencode(&at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        ))?;
        let items = list.as_array().context("GitLab list was not an array")?;
        if items.len() >= 100 {
            return Ok(None);
        }
        Ok(Some(self.rows(items)))
    }
    fn list_open_prs(&self) -> Result<Vec<PullRequest>> {
        let path = format!("{}/merge_requests?state=opened&order_by=updated_at", self.project());
        Ok(self.rows(&self.pages(&path)?))
    }
    fn list_prs(&self, filter: &Filter, limit: usize) -> Result<Vec<PullRequest>> {
        let state = match filter.states.as_slice() {
            [Status::Open] => "opened",
            [Status::Merged] => "merged",
            [Status::Declined] => "closed",
            _ => "all",
        };
        // Who answered is not in GitLab's list. It is asked of the rows that the rest of the filter leaves.
        let but_answers = Filter {
            reviewer: None,
            not_reviewer: None,
            waits_on: None,
            not_waits_on: None,
            ..filter.clone()
        };
        let asks = but_answers != *filter;
        let head =
            filter.head.as_ref().map(|b| format!("&source_branch={}", urlencode(b))).unwrap_or_default();
        let (mut out, mut unasked) = (Vec::new(), Vec::new());
        for page in 1..=MAX_PAGES {
            let value = self.get(&format!(
                "{}/merge_requests?state={state}{head}&order_by=updated_at&sort=desc&per_page=100&page={page}",
                self.project()
            ))?;
            let items = value.as_array().context("GitLab list was not an array")?;
            let could = |v: &&Value| but_answers.matches(&self.parse_pr(v, &Verdicts::default()));
            let could: Vec<Value> = items.iter().filter(could).cloned().collect();
            match asks {
                true => out.extend(self.rows(&could).into_iter().filter(|p| filter.matches(p))),
                false => unasked.extend(could),
            }
            if items.len() < 100 || out.len() + unasked.len() >= limit {
                break;
            }
        }
        unasked.truncate(limit);
        out.extend(self.rows(&unasked));
        out.truncate(limit);
        Ok(out)
    }
    fn pr_for_branch(&self, branch: &str) -> Result<Option<PullRequest>> {
        let of = |state: &str| {
            format!(
                "{}/merge_requests?state={state}&source_branch={}&order_by=updated_at&sort=desc",
                self.project(),
                urlencode(branch)
            )
        };
        let ours = |raw: &Value| self.parse_with(raw, None).is_of(branch);
        let is_open = |raw: &Value| string(raw, "state") == Some("opened");
        let list = self.get(&format!("{}&per_page=20", of("all")))?;
        let items = list.as_array().context("GitLab list was not an array")?;
        let full = items.len() == 20;
        let mut pick = items.iter().find(|v| is_open(v) && ours(v)).cloned();
        if pick.is_none() && full {
            pick = self.pages(&of("opened"))?.into_iter().find(ours);
        }
        pick = pick.or_else(|| items.iter().find(|v| ours(v)).cloned());
        if pick.is_none() && full {
            pick = self.pages(&of("all"))?.into_iter().find(ours);
        }
        Ok(pick.map(|raw| self.parse_with(&raw, self.verdicts(number(&raw, "iid")).ok())))
    }
    fn warm(&self) {
        let _ = self.account();
        let _ = self.settings();
    }

    fn get_pr(&self, id: u64) -> Result<PullRequest> {
        let raw = self.get(&self.mr(id))?;
        let mut pr = self.parse_pr(&raw, &self.verdicts(id)?);
        if pr.source_url.is_none()
            && let Some(fork) = raw.get("source_project_id").and_then(Value::as_u64)
        {
            pr.source_url = self
                .get(&format!("/projects/{fork}"))
                .ok()
                .and_then(|p| string(&p, "http_url_to_repo").map(str::to_owned));
        }
        Ok(pr)
    }

    fn comments(&self, id: u64) -> Result<Vec<Comment>> {
        let mut out = Vec::new();
        for d in self.discussions(id)? {
            let human: Vec<&Value> =
                notes(&d).filter(|n| n.get("system") != Some(&Value::Bool(true))).collect();
            let Some(first) = human.first() else { continue };
            let root = number(first, "id");
            let resolved = human.iter().any(|n| n.get("resolvable") == Some(&Value::Bool(true)))
                && human
                    .iter()
                    .filter(|n| n.get("resolvable") == Some(&Value::Bool(true)))
                    .all(|n| n.get("resolved") == Some(&Value::Bool(true)));
            let thread_anchor = first.get("position").and_then(anchor);
            for (i, n) in human.iter().enumerate() {
                let mut c = self.parse_note(n, (i > 0).then_some(root), resolved);
                if c.inline.is_none() {
                    c.inline = thread_anchor.clone();
                }
                out.push(c);
            }
        }
        out.sort_by(|a, b| a.created_on.cmp(&b.created_on).then(a.id.cmp(&b.id)));
        Ok(out)
    }

    fn builds(&self, id: u64) -> Result<Vec<Build>> {
        self.pipelines(id)?.first().map_or(Ok(Vec::new()), |latest| self.jobs_of(latest))
    }

    fn commit_builds(&self, id: u64, sha: &str) -> Result<Vec<Build>> {
        let pipelines = self.pipelines(id)?;
        // Only the newest on a merged commit is looked up: each costs a request, and the others are of earlier heads.
        let merged = pipelines.iter().position(on_a_merged_commit);
        for (i, p) in pipelines.iter().enumerate() {
            let on = string(p, "sha").unwrap_or_default();
            if on == sha || merged == Some(i) && self.is_merge_of(on, sha)? {
                let jobs = self.jobs_of(p)?;
                // One with nothing but manual jobs says nothing, and the branch's own may stand below it.
                if !jobs.is_empty() {
                    return Ok(jobs);
                }
            }
        }
        Ok(Vec::new())
    }

    /// `builds` lists what any commit of it ran.
    fn built_before(&self, _id: u64, _sha: &str) -> Result<bool> {
        Ok(false)
    }

    fn commits_of(&self, id: u64) -> Result<Vec<String>> {
        let all = self.pages(&format!("{}/commits", self.mr(id)))?;
        Ok(all.iter().filter_map(|c| string(c, "id")).map(str::to_owned).collect())
    }

    /// The target is the first parent.
    fn is_merge_of(&self, merged: &str, head: &str) -> Result<bool> {
        let kept = || self.parents.lock().unwrap_or_else(|e| e.into_inner());
        let of = |parents: &[String]| parents.iter().skip(1).any(|p| super::unbuilt::same(p, head));
        if let Some(parents) = kept().get(merged) {
            return Ok(of(parents));
        }
        match self.get(&format!("{}/repository/commits/{merged}", self.project())) {
            Ok(commit) => {
                let all = commit["parent_ids"].as_array().into_iter().flatten();
                let parents: Vec<String> = all.filter_map(Value::as_str).map(str::to_owned).collect();
                let is = of(&parents);
                kept().insert(merged.into(), parents);
                Ok(is)
            }
            Err(e) if not_found(&e) => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn ci_run(&self, id: &str) -> Result<super::CiRun> {
        let p = self.get(&format!("{}/pipelines/{id}", self.project()))?;
        let jobs = self.pages(&format!("{}/pipelines/{id}/jobs", self.project()))?;
        let done =
            |s: Option<&str>| matches!(s, Some("success" | "failed" | "canceled" | "skipped" | "manual"));
        Ok(super::CiRun {
            id: id.to_string(),
            name: format!("Pipeline #{id}"),
            state: pipeline_state(string(&p, "status")),
            done: done(string(&p, "status")),
            url: string(&p, "web_url").map(str::to_owned),
            steps: jobs
                .iter()
                .map(|j| super::CiStep {
                    id: number(j, "id").to_string(),
                    name: string(j, "name").unwrap_or("job").into(),
                    state: pipeline_state(string(j, "status")),
                    done: done(string(j, "status")),
                    seconds: j.get("duration").and_then(Value::as_f64).map(|d| d as u64),
                })
                .collect(),
        })
    }

    fn ci_log(&self, _id: &str, step: &str) -> Result<String> {
        self.get_text(&format!("{}/jobs/{step}/trace", self.project()))
    }

    fn ci_run_of(&self, b: &Build) -> Result<Option<String>> {
        let Some(url) = b.url.as_deref() else { return Ok(None) };
        if let Some(n) = super::run_number(url, "/-/pipelines/") {
            return Ok(Some(n.to_string()));
        }
        let Some(job) = super::run_number(url, "/-/jobs/") else { return Ok(None) };
        let j = self.get(&format!("{}/jobs/{job}", self.project()))?;
        Ok(j.pointer("/pipeline/id").and_then(Value::as_u64).map(|n| n.to_string()))
    }

    fn ci_tests(&self, id: &str, step: Option<&str>) -> Result<Vec<super::TestFailure>> {
        let report = self.get(&format!("{}/pipelines/{id}/test_report", self.project()))?;
        Ok(test_failures(&report, step))
    }

    fn comment(&self, _: Posting, id: u64, body: &str, on: &CommentOn) -> Result<Comment> {
        let raw = match on {
            CommentOn::Reply(parent) => {
                let d = self.discussion_of(id, *parent)?;
                let did = string(&d, "id").context("discussion has no id")?;
                let raw =
                    self.post(&format!("{}/discussions/{did}/notes", self.mr(id)), json!({"body": body}))?;
                let mut c = self.parse_note(&raw, Some(*parent), false);
                if c.inline.is_none() {
                    c.inline = notes(&d).next().and_then(|n| n.get("position")).and_then(anchor);
                }
                return Ok(c);
            }
            CommentOn::Line { anchor, head } => {
                let position = self.shown(id)?.position(anchor, head)?;
                let d = self
                    .post(
                        &format!("{}/discussions", self.mr(id)),
                        json!({"body": body, "position": position}),
                    )
                    .map_err(|e| {
                        let refused = e.downcast_ref::<HttpError>();
                        let lost =
                            refused.is_some_and(|h| h.status == 400 && h.message.contains("line_code"));
                        if lost { unplaced(anchor) } else { e }
                    })?;
                notes(&d).next().cloned().context("GitLab answered a discussion with no note")?
            }
            CommentOn::Change => self.post(&format!("{}/notes", self.mr(id)), json!({"body": body}))?,
        };
        let mut c = self.parse_note(&raw, None, false);
        if let (None, CommentOn::Line { anchor, .. }) = (&c.inline, on) {
            c.inline = Some(anchor.clone());
        }
        Ok(c)
    }

    fn submit_review(
        &self,
        id: u64,
        review: &NewReview,
        landed: &mut dyn FnMut(Landed) -> Result<()>,
    ) -> Result<()> {
        let comments = review.comments;
        let summary = review.summary.map(NewComment::general);
        if comments.is_empty() && summary.is_none() {
            return Ok(());
        }
        let discussions =
            if comments.iter().any(|c| c.parent.is_some()) { self.discussions(id)? } else { Vec::new() };
        let shown = comments.iter().any(|c| c.inline.is_some()).then(|| self.shown(id)).transpose()?;
        let payload = |c: &NewComment| -> Result<Value> {
            let mut payload = json!({"note": c.body});
            match c.on()? {
                CommentOn::Reply(parent) => {
                    let d = discussions
                        .iter()
                        .find(|d| notes(d).any(|n| number(n, "id") == parent))
                        .with_context(|| format!("no discussion on !{id} holds comment {parent}"))?;
                    payload["in_reply_to_discussion_id"] = json!(string(d, "id"));
                }
                CommentOn::Line { anchor, head } => {
                    let shown = shown.as_ref().context("a line comment with no line")?;
                    payload["position"] = shown.position(&anchor, &head)?;
                }
                CommentOn::Change => {}
            }
            Ok(payload)
        };
        let wanted =
            comments.iter().chain(&summary).map(|c| Ok((c, payload(c)?))).collect::<Result<Vec<_>>>()?;
        let path = format!("{}/draft_notes", self.mr(id));
        let payloads: Vec<&Value> = wanted.iter().map(|(_, w)| w).collect();
        self.drop_stale_drafts(&path, &payloads)?;
        let mut drafts = Vec::new();
        let draft = |(c, payload): (&NewComment, Value)| -> Result<()> {
            let made = self.post(&path, payload)?;
            drafts.push(number(&made, "id"));
            let gitlab_took_it_unplaced = made.get("line_code") == Some(&Value::Null);
            match &c.inline {
                Some(a) if c.parent.is_none() && gitlab_took_it_unplaced => Err(unplaced(a)),
                _ => Ok(()),
            }
        };
        let sent = wanted
            .into_iter()
            .try_for_each(draft)
            .and_then(|()| self.request("POST", &format!("{path}/bulk_publish"), None));
        if let Err(e) = sent {
            self.take_back_drafts(id, &path, drafts);
            return Err(e);
        }
        comments.iter().try_for_each(|c| landed(Landed::Comment(c)))?;
        summary.iter().try_for_each(|_| landed(Landed::Summary))
    }

    fn create_pr(&self, req: &CreatePr) -> Result<PullRequest> {
        Ok(self.open_pr(req, &[])?.pr)
    }
    fn open_pr(&self, req: &CreatePr, ids: &[&str]) -> Result<Asked> {
        let mut new = json!({
            "source_branch": req.source_branch,
            "target_branch": req.destination_branch,
            "title": Self::titled(&req.title, req.draft),
            "description": req.description,
        });
        if !ids.is_empty() {
            new["reviewer_ids"] = user_ids(ids)?.into();
        }
        let raw = self.post(&format!("{}/merge_requests", self.project()), new)?;
        Ok(Asked::named(self.parse_pr(&raw, &Verdicts::default()), ids, LEFT_OUT))
    }
    fn approve(&self, id: u64, head: &str) -> Result<()> {
        self.approval(id, head)
    }
    fn unapprove(&self, id: u64) -> Result<()> {
        self.request("POST", &format!("{}/unapprove", self.mr(id)), None)?;
        Ok(())
    }
    fn request_changes(&self, _id: u64, _head: &str) -> Result<()> {
        bail!("GitLab's API has no request for changes; comment, or leave the approval off")
    }
    fn merge(&self, id: u64, req: &MergeRequest) -> Result<MergeAnswer> {
        let payload = merge_payload(req)?;
        self.put(&format!("{}/merge", self.mr(id)), payload)?;
        Ok(MergeAnswer::Done)
    }
    fn schedule_merge(&self, id: u64, req: &MergeRequest) -> Result<bool> {
        anyhow::ensure!(req.head.as_deref().is_some_and(|h| !h.is_empty()), "A reviewed commit is required");
        let mut payload = merge_payload(req)?;
        payload[MERGE_WHEN_PIPELINE_SUCCEEDS] = json!(true);
        payload["auto_merge"] = json!(true);
        let mr = self.put(&format!("{}/merge", self.mr(id)), payload)?;
        let merged = string(&mr, "state") == Some("merged");
        let waits = string(&mr, "state") == Some("opened")
            && mr[MERGE_WHEN_PIPELINE_SUCCEEDS] == true
            && matches!((string(&mr, "sha"), &req.head), (Some(on), Some(read)) if crate::git::same_commit(on, read));
        anyhow::ensure!(merged || waits, "GitLab did not confirm auto-merge. Check #{id} again");
        Ok(merged)
    }

    fn cancel_auto_merge(&self, id: u64) -> Result<()> {
        let cancel = |suffix: &str| self.request("POST", &format!("{}/{suffix}", self.mr(id)), None);
        match cancel("cancel_auto_merge") {
            Err(e) if e.downcast_ref::<HttpError>().is_some_and(|h| h.status == 404) => {
                let reply = cancel("cancel_merge_when_pipeline_succeeds")?;
                anyhow::ensure!(
                    string(&reply, "status") == Some("success"),
                    "{}",
                    string(&reply, "message").unwrap_or("GitLab did not cancel auto-merge")
                );
            }
            result => anyhow::ensure!(
                result?[MERGE_WHEN_PIPELINE_SUCCEEDS] == false,
                "GitLab did not confirm cancellation. Check #{id} again"
            ),
        }
        Ok(())
    }

    fn decline(&self, id: u64, why: Option<&str>) -> Result<PullRequest> {
        no_reason(self.kind(), why)?;
        self.put(&self.mr(id), json!({"state_event": "close"}))?;
        let pr = self.get_pr(id)?;
        if pr.state == PrState::Open {
            return Err(not_done(format!("GitLab did not close !{id}")));
        }
        Ok(pr)
    }
    fn update_pr_destination(&self, id: u64, branch: &str) -> Result<PullRequest> {
        self.put(&self.mr(id), json!({"target_branch": branch}))?;
        let pr = self.get_pr(id)?;
        if pr.destination_branch != branch {
            return Err(not_done(format!("GitLab left !{id} going to {}", pr.destination_branch)));
        }
        Ok(pr)
    }
    fn update_pr_text(&self, id: u64, title: Option<&str>, description: Option<&str>) -> Result<PullRequest> {
        let mut payload = json!({});
        if let Some(title) = title {
            let draft = self.get(&self.mr(id))?.get("draft").and_then(Value::as_bool).unwrap_or(false);
            payload["title"] = json!(Self::titled(title, draft));
        }
        if let Some(description) = description {
            payload["description"] = json!(description);
        }
        self.put(&self.mr(id), payload)?;
        self.get_pr(id)
    }
    fn set_draft(&self, id: u64, draft: bool) -> Result<PullRequest> {
        let raw = self.get(&self.mr(id))?;
        let title = string(&raw, "title").unwrap_or("");
        self.put(&self.mr(id), json!({"title": Self::titled(title, draft)}))?;
        self.get_pr(id)
    }

    fn shared_branches(&self) -> Result<Vec<String>> {
        Ok(self
            .pages(&format!("{}/protected_branches", self.project()))?
            .iter()
            .filter_map(|v| string(v, "name").map(str::to_owned))
            .collect())
    }

    fn members(&self) -> Result<Vec<Member>> {
        Ok(self
            .pages(&format!("{}/members/all", self.project()))?
            .iter()
            .filter(|v| string(v, "state") != Some("blocked") && !string(v, "username").is_some_and(is_bot))
            .filter_map(|v| {
                let username = string(v, "username")?;
                Some(Member {
                    id: number(v, "id").to_string(),
                    name: string(v, "name").filter(|s| !s.is_empty()).unwrap_or(username).into(),
                    avatar: string(v, "avatar_url").map(str::to_owned),
                    handle: format!("@{username}"),
                })
            })
            .collect())
    }
    fn set_reviewers(&self, id: u64, ids: &[&str]) -> Result<Asked> {
        self.put(&self.mr(id), json!({ "reviewer_ids": user_ids(ids)? }))?;
        Ok(Asked::named(self.get_pr(id)?, ids, LEFT_OUT))
    }

    fn update_comment(&self, id: u64, comment: u64, body: &str) -> Result<Comment> {
        let raw = self.put(&format!("{}/notes/{comment}", self.mr(id)), json!({"body": body}))?;
        Ok(self.parse_note(&raw, None, false))
    }
    fn delete_comment(&self, id: u64, comment: u64) -> Result<()> {
        match self.request("DELETE", &format!("{}/notes/{comment}", self.mr(id)), None) {
            Err(e) if not_found(&e) => Ok(()),
            other => other.map(|_| ()),
        }
    }
    fn resolve_comment(&self, id: u64, comment: u64, resolved: bool) -> Result<()> {
        let d = self.discussion_of(id, comment)?;
        let did = string(&d, "id").context("discussion has no id")?;
        if !notes(&d).any(|n| n.get("resolvable") == Some(&Value::Bool(true))) {
            bail!("that comment opens no thread GitLab can resolve");
        }
        self.request("PUT", &format!("{}/discussions/{did}?resolved={resolved}", self.mr(id)), None)?;
        Ok(())
    }

    fn takes_pictures(&self) -> bool {
        true
    }

    fn upload_picture(&self, file: &std::path::Path) -> Result<String> {
        let name = file.file_name().and_then(|n| n.to_str()).context("picture has no file name")?;
        let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
        let (kind, body) = murdock_http::form(&[("file", name, &bytes)]);
        let url = format!("{}{}/uploads", self.api, self.project());
        let start = Instant::now();
        crate::trace::count_http();
        crate::requests::note(ProviderKind::GitLab, "POST", &url);
        let result = self
            .agent
            .post(&url)
            .header("Authorization", self.bearer().as_str())
            .header("Content-Type", &kind)
            .send(&body[..]);
        let v = self.answer("POST", &url, start, result)?;
        let path = string(&v, "full_path").context("GitLab answered the upload with no address")?;
        Ok(format!("{}{path}", self.web))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_write_asks_who_the_token_is_once() {
        use murdock_bitbucket::testing::{route, serve};
        let approve = "/projects/grp%2Fwidgets/merge_requests/7/approve";
        let server = serve(|_| {
            vec![
                route("POST", approve, 401, r#"{"message":"401 Unauthorized"}"#),
                route("GET", "/user", 200, r#"{"id":1,"username":"me"}"#),
            ]
        });
        let repo =
            RepoRef { provider: Some(ProviderKind::GitLab), workspace: "grp".into(), repo: "widgets".into() };
        let g = GitLab::with_base_url(&server.base, "https://gitlab.com", repo, "glpat-secret");
        crate::work::on_smallest_stack(|| assert!(g.request("POST", approve, None).is_err()));
        assert_eq!(server.seen.lock().unwrap().iter().filter(|r| r.path == "/user").count(), 1);
    }

    fn client() -> GitLab {
        let repo = RepoRef {
            provider: Some(ProviderKind::GitLab),
            workspace: "grp/sub".into(),
            repo: "proj".into(),
        };
        let gl = GitLab::with_base_url("http://x/api/v4", "http://x", repo, "t");
        let _ = gl.account.set(Some(json!({"username": "me"})));
        gl
    }

    #[test]
    fn whatever_a_stack_merge_needs_has_its_page_of_the_settings() {
        use crate::{config::Commits, stack::setup::needs};
        let gl = client();
        for commits in [Commits::One, Commits::Every] {
            for need in needs(&gl.capabilities(), None, &[], commits) {
                assert!(need.link(&gl.settings_links()).is_some(), "{}", need.title);
            }
        }
    }

    #[test]
    fn a_nested_project_is_one_encoded_id() {
        assert_eq!(client().mr(4), "/projects/grp%2Fsub%2Fproj/merge_requests/4");
    }

    #[test]
    fn a_merge_request_reads_as_a_pull_request() {
        let raw = json!({
            "iid": 7, "title": "Draft: T", "description": "B", "state": "merged", "draft": true,
            "author": {"username": "ann"}, "source_branch": "feat", "target_branch": "main",
            "sha": "abc", "squash_commit_sha": "def", "source_project_id": 1, "target_project_id": 1,
            "user_notes_count": 3, "reviewers": [{"id": 9, "username": "me"}, {"id": 10, "username": "bob"}],
        });
        let verdicts = Verdicts { approved: vec!["me".into(), "cat".into()], changes: vec!["bob".into()] };
        let pr = client().parse_pr(&raw, &verdicts);
        assert!(pr.reviewers.iter().find(|r| r.name == "bob").unwrap().changes_requested);
        assert_eq!((pr.id, pr.state, pr.draft), (7, PrState::Merged, true));
        assert_eq!(pr.merge_commit.as_deref(), Some("def"));
        assert_eq!(pr.source_url.as_deref(), Some("http://x/grp/sub/proj.git"));
        assert_eq!(pr.approvals, 2);
        assert!(pr.reviewer_is_me);
        assert_eq!(pr.reviewers.iter().find(|r| r.name == "bob").unwrap().id.as_deref(), Some("10"));
    }

    #[test]
    fn a_note_on_a_line_keeps_its_side_and_range() {
        let a = anchor(&json!({"new_path": "a.rs", "old_path": "a.rs", "new_line": 12,
            "line_range": {"start": {"new_line": 10}, "end": {"new_line": 12}}}))
        .unwrap();
        assert_eq!((a.to, a.from, a.start_to), (Some(12), None, Some(10)));
        let removed = anchor(&json!({"new_path": "a.rs", "old_line": 4})).unwrap();
        assert_eq!((removed.to, removed.from), (None, Some(4)));
        assert!(anchor(&Value::Null).is_none());
    }

    #[test]
    fn a_refusal_names_the_permission_it_wants() {
        let e = HttpError {
            status: 403,
            message: "Access denied: This operation requires a fine-grained personal access token with the following project permissions: [Work Item: Delete].".into(),
        };
        assert_eq!(e.required(), vec!["Work Item: Delete".to_string()]);
    }

    #[test]
    fn the_project_says_how_it_merges() {
        use MergeStrategy::*;
        assert_eq!(
            strategies(&json!({"merge_method": "merge", "squash_option": "default_off"})),
            vec![MergeCommit, Squash]
        );
        assert_eq!(
            strategies(&json!({"merge_method": "ff", "squash_option": "default_on"})),
            vec![Squash, FastForward]
        );
        assert_eq!(
            strategies(&json!({"merge_method": "rebase_merge", "squash_option": "never"})),
            vec![MergeCommit]
        );
        assert_eq!(strategies(&json!({"merge_method": "ff", "squash_option": "always"})), vec![Squash]);
    }

    #[test]
    fn gitlabs_own_accounts_are_not_people() {
        assert!(is_bot("duo-code-review-murdock"));
        assert!(is_bot("project_89313647_bot_3f2a"));
        assert!(!is_bot("ada.byron"));
    }

    #[test]
    fn a_job_named_for_its_stage_says_it_once() {
        assert_eq!(job_name(&json!({"name": "test", "stage": "test"})), "test");
        assert_eq!(job_name(&json!({"name": "unit", "stage": "test"})), "test · unit");
    }

    #[test]
    fn draft_lives_in_the_title() {
        assert_eq!(GitLab::titled("Draft: x", false), "x");
        assert_eq!(GitLab::titled("x", true), "Draft: x");
        assert_eq!(GitLab::titled("[Draft] x", true), "Draft: x");
    }

    #[test]
    fn errors_read_in_any_of_gitlabs_shapes() {
        assert_eq!(error_message(r#"{"message":"401 Unauthorized"}"#), "401 Unauthorized");
        assert_eq!(
            error_message(r#"{"message":["Another open merge request already exists"]}"#),
            "Another open merge request already exists"
        );
        assert_eq!(error_message(r#"{"message":{"title":["can't be blank"]}}"#), "title can't be blank");
        assert!(
            error_message(r#"{"error":"insufficient_granular_scope","error_description":"needs X"}"#)
                .contains("needs X")
        );
    }
}
