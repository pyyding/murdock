use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use super::answers::{self, MAX_PAGES, Transport, number, person, probe_error, string};
use super::directory::RepoSummary;
use super::filter::{Filter, Status};
use super::probe::{Identity, ProbeError};
use super::{
    Asked, Build, BuildState, Capabilities, Comment, CommentOn, CreatePr, Declined, Forge, InlineAnchor,
    Landed, Member, MergeAnswer, MergeRequest, MergeStrategy, NewComment, NewReview, Person, Posting,
    PrState, ProviderKind, PullRequest, RanOn, ReadAt, Reviewer, Verdict, no_reason, still_at,
};
use crate::config::{ProviderAuth, RepoRef};

/// The most its upload takes, by its own command line.
const MOST_PICTURE: u64 = 10 << 20;
const MOST_RECORDING: u64 = 100 << 20;

#[derive(Debug, Clone)]
pub struct HttpError {
    pub status: u16,
    pub message: String,
}

impl HttpError {
    pub(super) fn rate_limited(&self) -> bool {
        self.status == 403 && self.message.to_ascii_lowercase().contains("rate limit")
    }

    pub(super) fn forbidden(&self) -> bool {
        self.status == 403 && !self.rate_limited()
    }

    /// The words GitHub documents for a token without the permission. They end in what kind of token it is.
    pub fn refuses_the_token(&self) -> bool {
        self.status == 403 && self.message.starts_with("Resource not accessible by ")
    }
}

fn token_may_not_read_checks(e: &anyhow::Error) -> bool {
    e.downcast_ref::<HttpError>().is_some_and(HttpError::forbidden)
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "github {}: {}", self.status, self.message)
    }
}

impl std::error::Error for HttpError {}

/// An error that more than one call of a page read was given.
#[derive(Debug)]
struct Again(std::sync::Arc<anyhow::Error>);

impl fmt::Display for Again {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for Again {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.0.source()
    }
}

fn unreached(error: ureq::Error) -> Transport {
    Transport { host: "GitHub", error }
}

pub struct GitHub {
    agent: ureq::Agent,
    api: String,
    web: String,
    /// Where files are put up, which is no part of the API's address.
    uploads: String,
    token: String,
    repo: RepoRef,
    account: OnceLock<Option<Value>>,
}

impl GitHub {
    pub fn from_auth(repo: RepoRef, auth: &ProviderAuth) -> Result<Self> {
        let token = auth.token.as_deref().filter(|s| !s.trim().is_empty()).context("github: no token")?;
        let host = auth.host.as_deref().unwrap_or("github.com").trim_end_matches('/');
        let (api, web) = if ProviderKind::GitHub.is_public(Some(host)) {
            ("https://api.github.com".to_string(), "https://github.com".to_string())
        } else {
            (format!("https://{host}/api/v3"), format!("https://{host}"))
        };
        Ok(Self::with_base_url(&api, &web, repo, token))
    }

    pub fn probe_client(auth: &ProviderAuth) -> Result<Self> {
        Self::from_auth(
            RepoRef { provider: Some(ProviderKind::GitHub), workspace: String::new(), repo: String::new() },
            auth,
        )
    }

    pub fn with_base_url(api: &str, web: &str, repo: RepoRef, token: &str) -> Self {
        Self {
            agent: murdock_http::agent(Duration::from_secs(10), Duration::from_secs(60)),
            api: api.trim_end_matches('/').into(),
            web: web.trim_end_matches('/').into(),
            uploads: api
                .trim_end_matches('/')
                .replace("https://api.github.com", "https://uploads.github.com"),
            token: token.into(),
            repo,
            account: OnceLock::new(),
        }
    }

    // recursion: only a refused write asks who the token is, and that is a read, which
    // `action_refused` never asks about; cycle: GitHub::get, GitHub::request, GitHub::send;
    // deep test: a_refused_write_asks_who_the_token_is_once
    fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
        self.send(method, path, body, "2022-11-28")
    }

    fn send(&self, method: &str, path: &str, body: Option<Value>, version: &str) -> Result<Value> {
        let url = if path.starts_with("http://") || path.starts_with("https://") {
            path.to_string()
        } else {
            format!("{}{}", self.api, path)
        };
        let start = Instant::now();
        crate::trace::count_http();
        crate::requests::note(ProviderKind::GitHub, method, &url);
        let auth = format!("Bearer {}", self.token);
        let result = match (method, body) {
            ("GET", _) => signed(self.agent.get(&url), &auth, version).call(),
            ("DELETE", None) => signed(self.agent.delete(&url), &auth, version).call(),
            (_, Some(body)) => {
                let request = match method {
                    "POST" => self.agent.post(&url),
                    "PATCH" => self.agent.patch(&url),
                    "PUT" => self.agent.put(&url),
                    "DELETE" => self.agent.delete(&url).force_send_body(),
                    _ => bail!("unsupported GitHub request {method}"),
                };
                signed(request, &auth, version).send_json(&body)
            }
            _ => bail!("unsupported GitHub request {method}"),
        };
        crate::trace::http_took(start.elapsed().as_millis());
        murdock_http::log(start, method, &url, result.as_ref().ok().map(|r| r.status().as_u16()));
        let mut response = result.map_err(unreached).with_context(|| format!("github {method} {url}"))?;
        let status = response.status();
        // An answer that breaks off is no answer: the request may have been taken all the same.
        let data =
            response.body_mut().read_to_string().map_err(unreached).context("reading GitHub response")?;
        if !status.is_success() {
            let message = error_message(data);
            if murdock_http::action_refused(method, status.as_u16(), || {
                self.get("/user")
                    .is_err_and(|e| e.downcast_ref::<HttpError>().is_some_and(|h| h.status == 401))
            }) {
                return Err(
                    murdock_http::ActionRefused(format!("GitHub refused this action: {message}")).into()
                );
            }
            return Err(HttpError { status: status.as_u16(), message }.into());
        }
        if data.is_empty() { Ok(Value::Null) } else { serde_json::from_str(&data).context("GitHub JSON") }
    }

    fn get(&self, path: &str) -> Result<Value> {
        self.request("GET", path, None)
    }

    /// `get`, asked once in a page read. An error keeps its status and its cause.
    fn shared(&self, path: &str) -> Result<Value> {
        super::page::once(path, || self.get(path)).map_err(|e| match e.downcast_ref::<HttpError>() {
            Some(refused) => refused.clone().into(),
            None => Again(e).into(),
        })
    }

    fn get_text(&self, path: &str) -> Result<String> {
        let url = format!("{}{}", self.api, path);
        crate::trace::count_http();
        crate::requests::note(ProviderKind::GitHub, "GET", &url);
        let mut response = self
            .agent
            .get(&url)
            .header("Authorization", &format!("Bearer {}", self.token))
            .header("X-GitHub-Api-Version", "2022-11-28")
            .call()
            .map_err(unreached)
            .with_context(|| format!("github GET {url}"))?;
        let status = response.status();
        let data = response.body_mut().read_to_string().context("reading GitHub log")?;
        if !status.is_success() {
            return Err(HttpError { status: status.as_u16(), message: error_message(data) }.into());
        }
        Ok(data)
    }
    fn post(&self, path: &str, body: Value) -> Result<Value> {
        self.request("POST", path, Some(body))
    }
    fn patch(&self, path: &str, body: Value) -> Result<Value> {
        self.request("PATCH", path, Some(body))
    }
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        let url = self.graphql_url();
        let answer = self.post(&url, json!({"query": query, "variables": variables}))?;
        if let Some(errors) = answer.get("errors").and_then(Value::as_array).filter(|e| !e.is_empty()) {
            let message: Vec<&str> = errors.iter().filter_map(|e| string(e, "message")).collect();
            bail!("github graphql: {}", message.join("; "));
        }
        answer.get("data").cloned().context("GitHub GraphQL answered without data")
    }
    fn graphql_in_part(&self, query: &str, variables: Value) -> Result<Value> {
        let url = self.graphql_url();
        let mut answer = self.post(&url, json!({"query": query, "variables": variables}))?;
        if let Some(errors) = answer.get("errors").filter(|e| e.as_array().is_some_and(|e| !e.is_empty())) {
            tracing::debug!(target: "murdock::http", "github graphql answered in part: {errors}");
        }
        answer
            .get_mut("data")
            .map(Value::take)
            .filter(Value::is_object)
            .context("GitHub GraphQL answered without data")
    }
    fn graphql_url(&self) -> String {
        match self.api.strip_suffix("/v3") {
            Some(enterprise) => format!("{enterprise}/graphql"),
            None => format!("{}/graphql", self.api),
        }
    }
    /// Refuses where what GitHub would merge by this last read is not what was shown.
    fn last_look(named: &super::Named, into: &str, all: &[Value]) -> Result<()> {
        let last: Vec<super::Last> = all
            .iter()
            .map(|p| super::Last {
                id: number(p, "number"),
                open: string(p, "state") == Some("open"),
                draft: p.get("draft").and_then(Value::as_bool).unwrap_or(false),
                head: p.pointer("/head/sha").and_then(Value::as_str),
            })
            .collect();
        named.holds("GitHub", into, &last)
    }
    fn node_id(&self, id: u64) -> Result<String> {
        let raw = self.get(&self.pulls(id))?;
        string(&raw, "node_id").map(str::to_owned).context("pull request has no node id")
    }
    fn threads(&self, id: u64) -> Result<Vec<Thread>> {
        const QUERY: &str = "query($owner:String!,$name:String!,$number:Int!,$after:String){repository(owner:$owner,name:$name){pullRequest(number:$number){reviewThreads(first:100,after:$after){pageInfo{hasNextPage endCursor} nodes{id isResolved comments(first:100){nodes{databaseId lastEditedAt}}}}}}}";
        let mut out = Vec::new();
        let mut after = Value::Null;
        for _ in 0..MAX_PAGES {
            let data = self.graphql(
                QUERY,
                json!({"owner": self.repo.workspace, "name": self.repo.repo, "number": id, "after": after}),
            )?;
            let page = data
                .pointer("/repository/pullRequest/reviewThreads")
                .context("GitHub answered no review threads")?;
            out.extend(page.get("nodes").and_then(Value::as_array).into_iter().flatten().map(thread));
            match page
                .pointer("/pageInfo/endCursor")
                .filter(|_| page.pointer("/pageInfo/hasNextPage").and_then(Value::as_bool) == Some(true))
            {
                Some(cursor) => after = cursor.clone(),
                None => break,
            }
        }
        Ok(out)
    }
    fn root(&self) -> String {
        format!("/repos/{}/{}", self.repo.workspace, self.repo.repo)
    }
    fn pulls(&self, id: u64) -> String {
        format!("{}/pulls/{id}", self.root())
    }

    /// The head, where it is still the one `lines` and a verdict on `read` were read at.
    fn head_still(&self, id: u64, lines: &[(&InlineAnchor, &ReadAt)], read: Option<&str>) -> Result<String> {
        let pr = self.get(&self.pulls(id))?;
        let now = pr.pointer("/head/sha").and_then(Value::as_str);
        let into = pr.pointer("/base/ref").and_then(Value::as_str);
        lines.iter().try_for_each(|(a, read)| read.holds(a, now, into))?;
        read.map_or(Ok(()), |read| still_at(read, now))?;
        Ok(now.unwrap_or_default().to_string())
    }

    fn pages(&self, path: &str) -> Result<Vec<Value>> {
        self.pages_of(path, |page| page.as_array())
    }

    fn jobs(&self, run: &str) -> Result<Vec<Value>> {
        self.pages_of(&format!("{}/actions/runs/{run}/jobs", self.root()), |page| {
            page.get("jobs")?.as_array()
        })
    }

    fn pages_of(&self, path: &str, list: impl Fn(&Value) -> Option<&Vec<Value>>) -> Result<Vec<Value>> {
        answers::pages("GitHub", path, |path| self.get(path), list)
    }

    fn account(&self) -> Option<&Value> {
        self.account.get_or_init(|| self.get("/user").ok()).as_ref()
    }
    fn login(&self) -> Option<&str> {
        self.account().and_then(|v| string(v, "login"))
    }

    pub fn probe(auth: &ProviderAuth, repo: Option<&RepoRef>) -> Result<Identity, ProbeError> {
        let client = Self::probe_client(auth).map_err(|e| ProbeError::Incomplete(e.to_string()))?;
        let user = client.get("/user").map_err(probe_error)?;
        let name = string(&user, "name")
            .filter(|s| !s.is_empty())
            .or_else(|| string(&user, "login"))
            .unwrap_or("GitHub user")
            .to_string();
        if let Some(repo) = repo.filter(|r| r.provider.is_none() || r.provider == Some(ProviderKind::GitHub))
        {
            let path = format!("/repos/{}/{}/pulls?state=open&per_page=1", repo.workspace, repo.repo);
            client.get(&path).map_err(|e| match probe_error(e) {
                ProbeError::Other(_) => ProbeError::RepoHidden(repo.full_name()),
                other => other,
            })?;
        }
        let (workspaces, workspaces_note) = match client.workspaces() {
            Ok(names) => (names, None),
            Err(error) => (vec![string(&user, "login").unwrap_or("").to_string()], Some(error.to_string())),
        };
        Ok(Identity { name, workspaces, workspaces_note, scopes: None })
    }

    pub fn workspaces(&self) -> Result<Vec<String>> {
        let login = self
            .get("/user")?
            .get("login")
            .and_then(Value::as_str)
            .context("GitHub user has no login")?
            .to_string();
        let mut names = vec![login];
        for org in self.pages("/user/orgs")? {
            if let Some(login) = string(&org, "login") {
                names.push(login.to_string());
            }
        }
        names.sort_unstable();
        names.dedup();
        Ok(names)
    }

    pub fn all_repositories(&self) -> Result<Vec<RepoSummary>> {
        Ok(self
            .pages("/user/repos?affiliation=owner,collaborator,organization_member")?
            .iter()
            .filter_map(repository_summary)
            .collect())
    }

    pub fn search(
        &self,
        query: &str,
        named: &[String],
        listed: impl FnOnce() -> Result<Vec<String>>,
        rows: usize,
    ) -> Result<(Vec<RepoSummary>, bool)> {
        let own = self
            .get("/user/repos?affiliation=owner,collaborator,organization_member&sort=updated&per_page=100");
        let (mut found, whole): (Vec<_>, _) = match &own {
            Ok(list) => {
                let list = list.as_array().context("GitHub list was not an array")?;
                (list.iter().filter_map(repository_summary).collect(), list.len() < 100)
            }
            Err(_) => (Vec::new(), false),
        };
        found.retain(|r| super::directory::holds(r, query));
        if query.is_empty() || (whole && named.is_empty()) {
            own?;
            let more = !whole || found.len() > rows;
            found.truncate(rows);
            return Ok((found, more));
        }
        let mut owners = named.to_vec();
        match listed() {
            Ok(all) => owners.extend(all),
            Err(e) if owners.is_empty() => {
                own?;
                return Err(e);
            }
            Err(e) => tracing::debug!(target: "murdock::http", "github owners unread: {e:#}"),
        }
        owners.sort_unstable_by_key(|o| o.to_ascii_lowercase());
        owners.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        let from: String = owners.iter().map(|o| format!(" user:{o}")).collect();
        let q = murdock_http::urlencode(&format!("{query} in:name fork:true{from}"));
        let answer = self.get(&format!("/search/repositories?q={q}&sort=updated&per_page={rows}"))?;
        let items = answer.get("items").and_then(Value::as_array).context("GitHub search had no items")?;
        for r in items.iter().filter_map(repository_summary) {
            if !found.iter().any(|f| f.repo.same(&r.repo)) {
                found.push(r);
            }
        }
        let more = number(&answer, "total_count") as usize > items.len() || found.len() > rows;
        found.truncate(rows);
        Ok((found, more))
    }

    /// The pull requests the person opened and those they reviewed, last changed first: a search for each, as
    /// GitHub documents OR between the two for issues only.
    pub fn touched(&self) -> Result<Vec<super::lately::Touched>> {
        let ask = |who: &str, mine: bool| {
            let q = murdock_http::urlencode(&format!("is:pr {who}"));
            let answer = self.get(&format!("/search/issues?q={q}&sort=updated&per_page=100"))?;
            let items = answer.get("items").context("GitHub search had no items")?;
            let of = |v: &Value| {
                let (workspace, repo) =
                    string(v, "repository_url")?.split_once("/repos/")?.1.split_once('/')?;
                let merged = v.pointer("/pull_request/merged_at").and_then(Value::as_str);
                Some(super::lately::Touched {
                    repo: RepoRef {
                        provider: Some(ProviderKind::GitHub),
                        workspace: workspace.into(),
                        repo: repo.into(),
                    },
                    mine,
                    state: match (string(v, "state"), merged) {
                        (Some("open"), _) => PrState::Open,
                        (_, Some(_)) => PrState::Merged,
                        _ => PrState::Declined,
                    },
                    at: merged.or(string(v, "updated_at")).unwrap_or_default().into(),
                })
            };
            Ok(super::lately::list(items)?.iter().filter_map(of).collect::<Vec<_>>())
        };
        super::lately::both(|| ask("author:@me", true), || ask("reviewed-by:@me -author:@me", false))
    }

    pub fn repository(&self, workspace: &str, slug: &str) -> Result<RepoSummary> {
        let (workspace, slug) = (murdock_http::urlencode(workspace), murdock_http::urlencode(slug));
        repository_summary(&self.get(&format!("/repos/{workspace}/{slug}"))?)
            .context("GitHub's answer names no repository")
    }

    pub fn repositories(&self, workspace: &str) -> Result<Vec<RepoSummary>> {
        let mut repos: Vec<Value> = self
            .pages("/user/repos?affiliation=owner,collaborator,organization_member")?
            .into_iter()
            .filter(|v| {
                v.pointer("/owner/login")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s.eq_ignore_ascii_case(workspace))
            })
            .collect();
        if repos.is_empty() && self.login().is_some_and(|s| !s.eq_ignore_ascii_case(workspace)) {
            repos = self.pages(&format!("/orgs/{workspace}/repos?type=all"))?;
        }
        Ok(repos.iter().filter_map(repository_summary).collect())
    }

    fn reviews(&self, id: u64) -> Result<Vec<Value>> {
        let path = format!("{}/reviews", self.pulls(id));
        answers::pages("GitHub", &path, |path| self.shared(path), |page| page.as_array())
    }

    /// The stack's base and its open pull requests, bottom first. GitHub does not say in which order
    /// it lists them, so each is put on the one whose branch it names as its base. The bottom names
    /// none of them: under it is the stack's base, or a branch that merged.
    fn stack(&self, n: u64) -> Result<(String, Vec<Value>)> {
        let stack = self.send("GET", &format!("{}/stacks/{n}", self.root()), None, STACKS_API)?;
        let base = stack.pointer("/base/ref").and_then(Value::as_str).context("Missing stack base")?;
        let mut open: Vec<Value> = stack
            .get("pull_requests")
            .and_then(Value::as_array)
            .context("GitHub returned no stack members")?
            .iter()
            .filter(|p| string(p, "state") == Some("open"))
            .cloned()
            .collect();
        let head = |p: &Value| p.pointer("/head/ref").and_then(Value::as_str).map(str::to_owned);
        let onto = |p: &Value| p.pointer("/base/ref").and_then(Value::as_str).map(str::to_owned);
        let mut line: Vec<Value> = Vec::with_capacity(open.len());
        while !open.is_empty() {
            let on_top: Vec<usize> = match line.last().map(head) {
                Some(under) => {
                    (0..open.len()).filter(|&at| under.is_some() && onto(&open[at]) == under).collect()
                }
                None => {
                    let heads: Vec<_> = open.iter().filter_map(head).collect();
                    (0..open.len())
                        .filter(|&at| onto(&open[at]).is_none_or(|b| !heads.contains(&b)))
                        .collect()
                }
            };
            let [next] = on_top[..] else {
                bail!(
                    "GitHub stack {n} does not read as one line of pull requests onto {base}. Check it on GitHub."
                )
            };
            line.push(open.swap_remove(next));
        }
        Ok((base.to_owned(), line))
    }

    /// What merges with `raw`, a pull request as just read: its stack, or it alone.
    fn group(&self, raw: &Value) -> Result<(super::HostGroup, Vec<Value>)> {
        let stack = raw.pointer("/stack/number").and_then(Value::as_u64);
        let (base, open) = match stack {
            Some(n) => self.stack(n)?,
            None => {
                let base =
                    raw.pointer("/base/ref").and_then(Value::as_str).context("Missing pull request base")?;
                let open = (string(raw, "state") == Some("open")).then(|| raw.clone());
                (base.to_owned(), open.into_iter().collect())
            }
        };
        let ids = open.iter().map(|p| number(p, "number")).collect();
        Ok((super::HostGroup { stack, base, open: ids }, open))
    }

    fn parse_pr(&self, raw: &Value, reviews: &[Value]) -> PullRequest {
        let mut latest: HashMap<&str, &str> = HashMap::new();
        let faces: HashMap<&str, &str> = reviews
            .iter()
            .filter_map(|r| r.get("user"))
            .chain(raw.get("requested_reviewers").and_then(Value::as_array).into_iter().flatten())
            .filter_map(|u| Some((string(u, "login")?, string(u, "avatar_url")?)))
            .collect();
        for review in reviews {
            if let (Some(user), Some(state)) =
                (review.pointer("/user/login").and_then(Value::as_str), string(review, "state"))
                && matches!(state, "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED")
            {
                latest.insert(user, state);
            }
        }
        let me = self.login();
        let mut reviewers = Vec::new();
        let requested = raw.get("requested_reviewers").and_then(Value::as_array).into_iter().flatten();
        let asked: HashSet<&str> = requested.filter_map(|r| string(r, "login")).collect();
        let seen: HashSet<&str> = asked.iter().chain(latest.keys()).copied().collect();
        for name in seen {
            let state = latest.get(name).copied().unwrap_or("");
            reviewers.push(Reviewer {
                is_me: me == Some(name),
                avatar: faces.get(name).map(|a| a.to_string()),
                id: Some(name.into()),
                name: name.into(),
                approved: state == "APPROVED",
                changes_requested: state == "CHANGES_REQUESTED",
                // Once reviewed, a name is in the list of those asked only when asked once more.
                asked_again: asked.contains(name) && matches!(state, "APPROVED" | "CHANGES_REQUESTED"),
            });
        }
        reviewers.sort_by(|a, b| a.name.cmp(&b.name));
        let state = if raw.get("merged_at").is_some_and(|v| !v.is_null()) {
            PrState::Merged
        } else if string(raw, "state") == Some("open") {
            PrState::Open
        } else {
            PrState::Declined
        };
        let author = raw.pointer("/user/login").and_then(Value::as_str).unwrap_or("unknown");
        PullRequest {
            id: number(raw, "number"),
            title: string(raw, "title").unwrap_or("").into(),
            description: string(raw, "body").unwrap_or("").into(),
            description_raw: None,
            state,
            author: author.into(),
            author_is_me: me == Some(author),
            author_avatar: raw.pointer("/user/avatar_url").and_then(Value::as_str).map(str::to_owned),
            source_branch: raw.pointer("/head/ref").and_then(Value::as_str).unwrap_or("").into(),
            source_url: raw.pointer("/head/repo/clone_url").and_then(Value::as_str).map(str::to_owned),
            from_fork: self.is_from_fork(raw),
            source_commit: raw.pointer("/head/sha").and_then(Value::as_str).map(str::to_owned),
            destination_branch: raw.pointer("/base/ref").and_then(Value::as_str).unwrap_or("").into(),
            draft: raw.get("draft").and_then(Value::as_bool).unwrap_or(false),
            comment_count: number(raw, "comments") + number(raw, "review_comments"),
            approvals: reviewers.iter().filter(|r| r.approved).count() as u64,
            reviewer_is_me: reviewers.iter().any(|r| r.is_me),
            reviewers,
            created_on: string(raw, "created_at").unwrap_or("").into(),
            updated_on: string(raw, "updated_at").unwrap_or("").into(),
            url: string(raw, "html_url").map(str::to_owned),
            tracker: None,
            stack: raw.get("stack").and_then(host_stack),
            partial: false,
            destination_commit: None,
            joined_by: None,
            declined: None,
            as_of: Default::default(),
            merge_commit: string(raw, "merge_commit_sha")
                .filter(|_| state == PrState::Merged)
                .map(str::to_owned),
        }
    }

    /// The runs on commit `sha`, newest first.
    fn builds_on(&self, sha: &str) -> Result<Vec<Build>> {
        let (statuses, (checks, deployed)) = both(
            || self.get(&format!("{}/commits/{sha}/status", self.root())),
            || {
                both(
                    || self.get(&format!("{}/commits/{sha}/check-runs?per_page=100", self.root())),
                    || deployments(self, sha),
                )
            },
        );
        let statuses = statuses?;
        let mut out: Vec<Build> = statuses
            .get("statuses")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|v| Build {
                links: Vec::new(),
                ran_on: None,
                name: string(v, "context").unwrap_or("status").into(),
                state: match string(v, "state") {
                    Some("success") => BuildState::Passed,
                    Some("failure" | "error") => BuildState::Failed,
                    Some("pending") => BuildState::Running,
                    _ => BuildState::Unknown,
                },
                url: string(v, "target_url").map(str::to_owned),
                description: string(v, "description").map(str::to_owned),
                updated_on: string(v, "updated_at").unwrap_or("").into(),
            })
            .collect();
        match checks {
            Ok(checks) => out.extend(
                checks.get("check_runs").and_then(Value::as_array).into_iter().flatten().map(check_run),
            ),
            Err(e) if token_may_not_read_checks(&e) => {
                let runs = self.get(&format!("{}/actions/runs?head_sha={sha}&per_page=100", self.root()))?;
                out.extend(runs.get("workflow_runs").and_then(Value::as_array).into_iter().flatten().map(
                    |r| {
                        let mut build = check_run(r);
                        build.updated_on = string(r, "updated_at").unwrap_or("").into();
                        build
                    },
                ));
            }
            Err(e) => return Err(e),
        }
        out.extend(deployed);
        out.iter_mut().for_each(|b| b.ran_on = Some(RanOn::Commit(sha.into())));
        out.sort_by(|a, b| b.updated_on.cmp(&a.updated_on));
        Ok(out)
    }

    fn all_of_branch(&self, branch: &str, state: &str) -> Result<Vec<Value>> {
        let head = format!("{}:{branch}", self.repo.workspace);
        let encoded = head.replace(':', "%3A").replace('/', "%2F");
        self.pages(&format!("{}/pulls?state={state}&head={encoded}&sort=updated&direction=desc", self.root()))
    }

    /// Every one there is from `branch` of this repository.
    fn of_branch(&self, branch: &str, state: &str) -> Result<Option<PullRequest>> {
        let list = self.all_of_branch(branch, state)?;
        let Some(raw) = list.into_iter().find(|v| self.parse_pr(v, &[]).is_of(branch)) else {
            return Ok(None);
        };
        let reviews = self.reviews(number(&raw, "number"))?;
        Ok(Some(self.parse_pr(&raw, &reviews)))
    }

    /// A fork that is gone is null as the head's repository.
    fn is_from_fork(&self, raw: &Value) -> bool {
        if let Some(cross) = raw.get("is_cross_repository").and_then(Value::as_bool) {
            return cross;
        }
        let Some(head) = raw.pointer("/head/repo") else { return false };
        let Some(of) = string(head, "full_name") else { return true };
        let ours = self.repo.full_name();
        let base = raw.pointer("/base/repo/full_name").and_then(Value::as_str).unwrap_or(&ours);
        !of.eq_ignore_ascii_case(base)
    }

    fn rows(&self, raw: &[Value]) -> Vec<PullRequest> {
        let mut reviews = HashMap::new();
        for page in raw.chunks(100) {
            let ids: Vec<_> = page.iter().filter_map(|r| string(r, "node_id")).collect();
            if ids.is_empty() {
                continue;
            }
            let Some(data) = self.list_reviews(&ids) else { break };
            if let Some(viewer) = data.get("viewer").filter(|v| string(v, "login").is_some()) {
                let _ = self.account.set(Some(viewer.clone()));
            }
            for node in data.get("nodes").and_then(Value::as_array).into_iter().flatten() {
                if let Some(id) = string(node, "id")
                    && node.pointer("/reviews/pageInfo/hasNextPage") == Some(&Value::Bool(false))
                    && let Some(items) = node.pointer("/reviews/nodes").and_then(Value::as_array)
                    && items.iter().all(|r| {
                        string(r, "state").is_some() && r.pointer("/user/login").is_some_and(Value::is_string)
                    })
                {
                    let mut items = items.clone();
                    items.iter_mut().for_each(|r| r["user"]["login"] = rest_login(r.get("user")));
                    reviews.insert(id.to_owned(), items);
                }
            }
        }
        raw.iter()
            .map(|row| {
                let answers = string(row, "node_id").and_then(|id| reviews.get(id));
                PullRequest {
                    partial: answers.is_none(),
                    ..self.parse_pr(row, answers.map_or(&[], Vec::as_slice))
                }
            })
            .collect()
    }

    fn list_reviews(&self, ids: &[&str]) -> Option<Value> {
        static REFUSED: LazyLock<Mutex<HashSet<(String, String)>>> = LazyLock::new(Mutex::default);
        let refused = || REFUSED.lock().unwrap_or_else(|e| e.into_inner());
        let key = (self.api.clone(), sha1_smol::Sha1::from(&self.token).digest().to_string());
        if refused().contains(&key) {
            return None;
        }
        const QUERY: &str = "query($ids: [ID!]!) {
            viewer { login name avatar_url: avatarUrl id: databaseId }
            nodes(ids: $ids) {
                ... on PullRequest {
                    id
                    reviews: latestOpinionatedReviews(first: 100) {
                        pageInfo { hasNextPage }
                        nodes { state user: author { __typename login avatar_url: avatarUrl } }
                    }
                }
            }
        }";
        let result = self.post(&self.graphql_url(), json!({"query": QUERY, "variables": {"ids": ids}}));
        let never = match result {
            Ok(mut answer) => {
                if let Some(data) = answer.get_mut("data").filter(|v| v.is_object()) {
                    return Some(data.take());
                }
                graphql_refuses_for_good(&answer)
            }
            Err(e) => http_refuses_for_good(&e),
        };
        if never {
            refused().insert(key);
        }
        tracing::warn!(target: "murdock::http", disabled = never, "GitHub list reviews unavailable");
        None
    }

    fn parse_comment(&self, raw: &Value, review: bool) -> Comment {
        let author = raw.pointer("/user/login").and_then(Value::as_str).unwrap_or("unknown");
        let line = |key: &str, here: bool| Some(raw.get(key).filter(|_| here)?.as_u64()? as u32);
        // With no side said, a line is on the right one.
        let (side, start) = (string(raw, "side"), string(raw, "start_side"));
        Comment {
            author_id: None,
            id: number(raw, "id"),
            author: author.into(),
            author_is_me: self.login() == Some(author),
            author_avatar: raw.pointer("/user/avatar_url").and_then(Value::as_str).map(str::to_owned),
            body: string(raw, "body").unwrap_or("").into(),
            body_raw: None,
            kept: false,
            edited: !review && string(raw, "updated_at") > string(raw, "created_at"),
            created_on: string(raw, "created_at").unwrap_or("").into(),
            parent: raw.get("in_reply_to_id").and_then(Value::as_u64),
            deleted: false,
            inline: if review {
                string(raw, "path").map(|path| InlineAnchor {
                    path: path.into(),
                    to: line("line", side != Some("LEFT")),
                    from: line("line", side == Some("LEFT")),
                    start_to: line("start_line", start == Some("RIGHT")),
                    start_from: line("start_line", start == Some("LEFT")),
                })
            } else {
                None
            },
            pending: false,
            resolved: false,
        }
    }
}

fn error_message(data: String) -> String {
    let said = |v: &Value| {
        string(v, "message").or_else(|| v.pointer("/details/message")?.as_str()).map(str::to_owned)
    };
    serde_json::from_str::<Value>(&data).ok().and_then(|v| said(&v)).unwrap_or(data)
}

/// Of a check, a run of a workflow or a job.
fn ran(v: &Value) -> BuildState {
    match (string(v, "status"), string(v, "conclusion")) {
        (Some("completed"), Some("success" | "neutral" | "skipped")) => BuildState::Passed,
        (Some("completed"), Some("cancelled")) => BuildState::Stopped,
        (Some("completed"), _) => BuildState::Failed,
        (Some(_), _) => BuildState::Running,
        _ => BuildState::Unknown,
    }
}

fn check_run(v: &Value) -> Build {
    Build {
        links: Vec::new(),
        ran_on: None,
        name: string(v, "name").unwrap_or("check").into(),
        state: ran(v),
        url: string(v, "html_url").map(str::to_owned),
        description: v.pointer("/output/title").and_then(Value::as_str).map(str::to_owned),
        updated_on: string(v, "completed_at").or_else(|| string(v, "started_at")).unwrap_or("").into(),
    }
}

fn annotation(job: &str, a: &Value) -> super::TestFailure {
    let path = string(a, "path").filter(|p| !p.is_empty() && *p != ".github");
    let at = path.map(|p| match a.get("start_line").and_then(Value::as_u64) {
        Some(l) if l > 0 => format!("{p}:{l}"),
        _ => p.to_string(),
    });
    let message = string(a, "message").map(str::trim).filter(|m| !m.is_empty()).map(str::to_owned);
    super::TestFailure {
        step: job.to_string(),
        name: string(a, "title")
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .or_else(|| at.clone())
            .unwrap_or_else(|| "failure".into()),
        message,
        at,
    }
}

fn both<A: Send, B>(a: impl FnOnce() -> A + Send, b: impl FnOnce() -> B) -> (A, B) {
    std::thread::scope(|s| {
        let (cost, page) = (crate::trace::current(), super::page::here());
        let a = crate::work::spawn_scoped(s, "github", || {
            let _in = (cost.map(crate::trace::attach), super::page::attach(page));
            a()
        });
        let b = b();
        (a.join().unwrap_or_else(|e| std::panic::resume_unwind(e)), b)
    })
}

fn deployments(gh: &GitHub, sha: &str) -> Vec<Build> {
    let Ok(list) = gh.get(&format!("{}/deployments?sha={sha}&per_page=20", gh.root())) else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for d in list.as_array().into_iter().flatten() {
        let env = string(d, "environment").unwrap_or("deployment").to_string();
        if !seen.insert(env.clone()) {
            continue;
        }
        let id = d.get("id").and_then(Value::as_u64).unwrap_or_default();
        let Ok(statuses) = gh.get(&format!("{}/deployments/{id}/statuses?per_page=1", gh.root())) else {
            continue;
        };
        let Some(st) = statuses.as_array().and_then(|a| a.first()) else { continue };
        let state = string(st, "state");
        if state == Some("inactive") {
            continue;
        }
        out.push(Build {
            name: format!("Deploy · {env}"),
            state: match state {
                Some("success") => BuildState::Passed,
                Some("failure" | "error") => BuildState::Failed,
                Some("queued" | "pending" | "in_progress") => BuildState::Running,
                _ => BuildState::Unknown,
            },
            url: string(st, "log_url").or_else(|| string(st, "target_url")).map(str::to_owned),
            description: string(st, "description").filter(|d| !d.is_empty()).map(str::to_owned),
            updated_on: string(st, "updated_at").unwrap_or("").into(),
            ran_on: None,
            links: string(st, "environment_url")
                .filter(|u| !u.is_empty())
                .map(|u| crate::forge::RunLink { url: u.into(), title: env.clone() })
                .into_iter()
                .collect(),
        });
    }
    out
}

struct Thread {
    id: String,
    resolved: bool,
    comments: Vec<u64>,
    edited: Vec<u64>,
}

fn thread(v: &Value) -> Thread {
    let nodes = || v.pointer("/comments/nodes").and_then(Value::as_array).into_iter().flatten();
    let id = |c: &Value| c.get("databaseId").and_then(Value::as_u64);
    Thread {
        id: string(v, "id").unwrap_or("").into(),
        resolved: v.get("isResolved").and_then(Value::as_bool).unwrap_or(false),
        comments: nodes().filter_map(id).collect(),
        edited: nodes().filter(|c| string(c, "lastEditedAt").is_some()).filter_map(id).collect(),
    }
}

const PR_FIELDS: &str = "number title body state merged mergedAt isDraft createdAt updatedAt url \
    author{__typename login avatarUrl} headRefName headRefOid baseRefName headRepository{url} isCrossRepository \
    mergeCommit{oid} id comments{totalCount} \
    reviewRequests(first:50){nodes{requestedReviewer{... on User{login}}}} \
    latestReviews(first:50){nodes{author{__typename login} state}}";

/// REST calls an app's account `dependabot[bot]`, GraphQL only `dependabot`.
fn rest_login(account: Option<&Value>) -> Value {
    let Some(login) = account.and_then(|a| string(a, "login")) else { return Value::Null };
    match account.and_then(|a| string(a, "__typename")) {
        Some("Bot") => json!(format!("{login}[bot]")),
        _ => json!(login),
    }
}

fn rest_shape(v: &Value) -> (Value, Vec<Value>) {
    let s = |k: &str| v.get(k).cloned().unwrap_or(Value::Null);
    let state = match string(v, "state") {
        Some("OPEN") => "open",
        _ => "closed",
    };
    let requested: Vec<Value> = v
        .pointer("/reviewRequests/nodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|n| n.pointer("/requestedReviewer/login"))
        .map(|login| json!({"login": login}))
        .collect();
    let reviews: Vec<Value> = v
        .pointer("/latestReviews/nodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|n| json!({"user": {"login": rest_login(n.get("author"))}, "state": n.get("state")}))
        .collect();
    let raw = json!({
        "number": s("number"),
        "node_id": s("id"),
        "title": s("title"),
        "body": s("body"),
        "state": state,
        "merged_at": if v.get("merged").and_then(Value::as_bool) == Some(true) { s("mergedAt") } else { Value::Null },
        "draft": s("isDraft"),
        "created_at": s("createdAt"),
        "updated_at": s("updatedAt"),
        "html_url": s("url"),
        "user": {"login": rest_login(v.get("author")), "avatar_url": v.pointer("/author/avatarUrl")},
        "head": {"ref": s("headRefName"), "sha": s("headRefOid"),
                 "repo": {"clone_url": v.pointer("/headRepository/url").and_then(Value::as_str).map(|u| format!("{u}.git"))}},
        "is_cross_repository": s("isCrossRepository"),
        "base": {"ref": s("baseRefName")},
        "merge_commit_sha": v.pointer("/mergeCommit/oid"),
        "comments": v.pointer("/comments/totalCount"),
        "requested_reviewers": requested,
    });
    (raw, reviews)
}

fn host_stack(v: &Value) -> Option<super::HostStack> {
    Some(super::HostStack {
        number: v.get("number")?.as_u64()?,
        position: u32::try_from(v.get("position")?.as_u64()?).ok()?,
        size: u32::try_from(v.get("size")?.as_u64()?).ok()?,
        base: v.pointer("/base/ref")?.as_str()?.to_owned(),
    })
}

fn review_line(a: &InlineAnchor, body: &str) -> Result<Value> {
    let (line, side, start) = match (a.to, a.from) {
        (Some(line), _) => (line, "RIGHT", a.start_to),
        (_, Some(line)) => (line, "LEFT", a.start_from),
        _ => bail!("inline comment needs a line"),
    };
    let mut v = json!({"path": a.path, "line": line, "side": side, "body": body});
    if let Some(start) = start.filter(|s| *s != line) {
        v["start_line"] = json!(start);
        v["start_side"] = json!(side);
    }
    Ok(v)
}

fn merge_method(strategy: MergeStrategy) -> Result<&'static str> {
    Ok(match strategy {
        MergeStrategy::Squash => "squash",
        MergeStrategy::MergeCommit => "merge",
        MergeStrategy::Rebase => "rebase",
        MergeStrategy::FastForward => bail!("GitHub does not offer fast-forward pull request merges"),
    })
}

fn not_found(e: &anyhow::Error) -> bool {
    e.downcast_ref::<HttpError>().is_some_and(|h| h.status == 404)
}

fn repository_summary(v: &Value) -> Option<RepoSummary> {
    let name = string(v, "name")?;
    let owner = v.pointer("/owner/login")?.as_str()?;
    Some(RepoSummary {
        repo: RepoRef { provider: Some(ProviderKind::GitHub), workspace: owner.into(), repo: name.into() },
        name: name.into(),
        ssh_url: string(v, "ssh_url").map(str::to_owned),
        https_url: string(v, "clone_url").map(str::to_owned),
        avatar: v.pointer("/owner/avatar_url").and_then(Value::as_str).map(str::to_owned),
        changed: string(v, "updated_at").map(str::to_owned),
    })
}

fn signed<B>(request: ureq::RequestBuilder<B>, auth: &str, version: &str) -> ureq::RequestBuilder<B> {
    request
        .header("Authorization", auth)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", version)
}

const STACKS_API: &str = "2026-03-10";

impl GitHub {
    fn actions_run(&self, b: &Build) -> Option<u64> {
        let url = b.url.as_deref()?;
        let here = format!("/{}/{}/actions/runs/", self.repo.workspace, self.repo.repo);
        url.contains(&here).then(|| super::run_number(url, "/actions/runs/")).flatten()
    }
}

/// One of a pull request's artifacts as GitHub's REST answers it.
fn artifact(v: &Value) -> super::artifacts::Artifact {
    use super::artifacts::{Artifact, Kind};
    let login = |key: &str| v.get(key).and_then(|a| string(a, "login")).map(str::to_owned);
    Artifact {
        author_id: None,
        name: string(v, "name").unwrap_or_default().to_string(),
        kind: if string(v, "type") == Some("embedded_html") { Kind::Html } else { Kind::Markdown },
        body: string(v, "body").unwrap_or_default().to_string(),
        commit: string(v, "commit_oid").map(str::to_owned),
        author: login("updated_by_actor").or_else(|| login("creator")).unwrap_or_default(),
        updated: string(v, "updated_at").unwrap_or_default().to_string(),
        page: None,
        comment: None,
        mine: false,
    }
}

impl Forge for GitHub {
    fn kind(&self) -> ProviderKind {
        ProviderKind::GitHub
    }
    fn native_artifacts(&self) -> bool {
        true
    }
    fn artifacts(&self, id: u64) -> Result<Vec<super::artifacts::Artifact>> {
        // Every commit's, not only the head's (GitHub's default leaves an artifact of an earlier
        // commit out): the page marks it as possibly out of date instead. `all` may give a name
        // more than once; its newest stands for it.
        let me = self.login().map(str::to_owned);
        let mut out: Vec<super::artifacts::Artifact> = Vec::new();
        for mut a in self.pages(&format!("{}/artifacts?commit_oid=all", self.pulls(id)))?.iter().map(artifact)
        {
            a.mine = me.as_deref() == Some(a.author.as_str());
            match out.iter_mut().find(|o| o.name == a.name) {
                Some(o) if a.updated > o.updated => *o = a,
                Some(_) => {}
                None => out.push(a),
            }
        }
        Ok(out)
    }
    fn put_artifact(&self, id: u64, a: &super::artifacts::NewArtifact) -> Result<super::artifacts::Artifact> {
        let mut body = json!({
            "type": match a.kind {
                super::artifacts::Kind::Html => "embedded_html",
                super::artifacts::Kind::Markdown => "generic",
            },
            "body": a.body,
        });
        if let Some(c) = &a.commit {
            body["commit_oid"] = json!(c);
        }
        let path = format!("{}/artifacts/{}", self.pulls(id), murdock_http::urlencode(&a.name));
        let v = self.request("PUT", &path, Some(body))?;
        let mut out = artifact(&v);
        out.mine = true;
        if out.name.is_empty() {
            out = super::artifacts::Artifact {
                author_id: None,
                name: a.name.clone(),
                kind: a.kind,
                body: a.body.clone(),
                commit: a.commit.clone(),
                author: self.login().unwrap_or_default().to_string(),
                updated: String::new(),
                page: None,
                comment: None,
                mine: true,
            };
        }
        Ok(out)
    }
    fn delete_artifact(&self, id: u64, name: &str) -> Result<()> {
        self.request(
            "DELETE",
            &format!("{}/artifacts/{}", self.pulls(id), murdock_http::urlencode(name)),
            None,
        )
        .map(|_| ())
    }
    fn tries_pictures(&self) -> bool {
        self.web == "https://github.com"
    }
    /// The call GitHub's own command line makes, which its REST pages do not have. An address it gives cannot
    /// be taken back. Which tokens it takes is not written down, so a refusal is of `Action::Pictures` alone
    /// (`Refused::access`): one that comments well may still be refused here.
    fn upload_picture(&self, file: &std::path::Path) -> Result<String> {
        use crate::artifact_files::{Kind, Refused, protocol::mime};
        let refuse = |kind, says: String| anyhow::Error::from(Refused::new(kind, says));
        let no_access = |says: String, said: &str| {
            let access = Some(said.to_string());
            anyhow::Error::from(Refused { access, ..Refused::new(Kind::Unsupported, says) })
        };
        if !self.tries_pictures() {
            return Err(refuse(Kind::Unsupported, "a GitHub server of your own takes no pictures".into()));
        }
        let name = file.file_name().and_then(|n| n.to_str()).context("the file has no name")?;
        let kind = mime(name);
        let most = match kind.split('/').next() {
            Some("image") => MOST_PICTURE,
            Some("video") => MOST_RECORDING,
            _ => {
                return Err(refuse(
                    Kind::Unsupported,
                    format!("GitHub takes pictures and recordings, not {name}"),
                ));
            }
        };
        let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
        if bytes.is_empty() {
            return Err(refuse(Kind::Unsupported, format!("{name} is empty")));
        }
        if bytes.len() as u64 > most {
            return Err(refuse(
                Kind::TooBig,
                format!("GitHub takes a file like {name} up to {} MB", most >> 20),
            ));
        }
        let place = format!("{}/{}", self.repo.workspace, self.repo.repo);
        let id = self.get(&format!("/repos/{place}"))?.get("id").and_then(Value::as_u64);
        let id = id.context("GitHub did not say the repository's number")?;
        let encode = murdock_http::urlencode;
        let at = format!("{}/user-attachments/assets", self.uploads);
        let url = format!("{at}?name={}&content_type={}&repository_id={id}", encode(name), encode(kind));
        let start = Instant::now();
        crate::trace::count_http();
        crate::requests::note(ProviderKind::GitHub, "POST", &at);
        let result = self
            .agent
            .post(&url)
            .config()
            .timeout_global(Some(Duration::from_secs(300)))
            .build()
            .header("Authorization", &format!("Bearer {}", self.token))
            .header("Accept", "application/vnd.github+json")
            .header("Content-Type", "application/octet-stream")
            .send(&bytes[..]);
        crate::trace::http_took(start.elapsed().as_millis());
        murdock_http::log(start, "POST", &at, result.as_ref().ok().map(|r| r.status().as_u16()));
        let mut answer = result.map_err(unreached).with_context(|| format!("github POST {at}"))?;
        let status = answer.status().as_u16();
        let after = answer.headers().get("Retry-After").and_then(|v| v.to_str().ok()).map(str::to_owned);
        let said =
            answer.body_mut().read_to_string().map_err(unreached).context("reading GitHub response")?;
        let said = serde_json::from_str::<Value>(&said).unwrap_or_default();
        let message = string(&said, "message").unwrap_or("no reason given");
        // Its secondary limits are a 403.
        let slow_down = status == 429
            || status == 403 && (after.is_some() || message.to_ascii_lowercase().contains("rate limit"));
        match status {
            200..=299 => {
                Ok(string(&said, "url").context("GitHub answered the upload with no address")?.to_string())
            }
            // It hides a repository that may not be written to.
            404 => Err(no_access(
                format!(
                    "GitHub did not take {name}: that needs write access to {place}, of the account and of the token"
                ),
                message,
            )),
            _ if slow_down => {
                let when = after.map_or("later".into(), |s| match s.parse::<u64>() {
                    Ok(secs) => format!("in {secs} seconds"),
                    Err(_) => format!("after {s}"),
                });
                Err(refuse(Kind::Other, format!("GitHub asks for a pause: try {name} again {when}")))
            }
            401 | 403 => {
                Err(no_access(format!("GitHub does not take {name} with this token: {message}"), message))
            }
            422 => Err(refuse(Kind::Unsupported, format!("GitHub did not take {name}: {message}"))),
            _ => Err(HttpError { status, message: message.into() }.into()),
        }
    }
    fn file_scope(&self) -> Option<crate::artifact_files::Scope> {
        let enterprise = self.web != "https://github.com";
        Some(crate::artifact_files::Scope {
            forge: if enterprise { "github-enterprise" } else { "github" }.into(),
            workspace: self.repo.workspace.clone(),
            repo: self.repo.repo.clone(),
            pr: None,
            identity: None,
        })
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            decline_takes_why: false,
            merge_strategies: vec![MergeStrategy::Squash, MergeStrategy::MergeCommit, MergeStrategy::Rebase],
            request_changes: true,
            deletes_source_on_merge: false,
            merges_stacks: true,
            merge_after_squash: false,
            strategies_read: false,
            authors_approve: false,
            rerequests: true,
            skip_ci: None,
        }
    }
    fn owner(&self) -> crate::review::private::Owner {
        answers::owner(&self.web, self.account(), || self.get("/user"), &self.token)
    }
    fn my_id(&self) -> Option<String> {
        self.login().map(Into::into)
    }
    fn me(&self) -> Option<Person> {
        Some(person("GitHub", self.account()?, "login"))
    }
    fn signs_as(&self) -> Option<Person> {
        Some(Person { name: self.login()?.into(), ..self.me()? })
    }
    fn merge_rules(&self, pr: &PullRequest) -> Result<Option<super::rules::MergeRules>> {
        let branch =
            format!("{}/rules/branches/{}", self.root(), murdock_http::urlencode(&pr.destination_branch));
        let (data, rules) = std::thread::scope(|t| {
            let rules = crate::work::spawn_scoped(t, "github", || self.get(&branch).unwrap_or_default());
            let about = json!({"owner": self.repo.workspace, "name": self.repo.repo, "number": pr.id});
            (self.graphql_in_part(super::rules::GITHUB, about), rules.join().unwrap_or_default())
        });
        let data = data?;
        let builds = match super::rules::builds_hidden(&data) {
            true => Some(self.builds(pr.id).unwrap_or_default()),
            false => None,
        };
        Ok(super::rules::of_github(&data, &rules, builds.as_deref()))
    }
    fn workspace_picture(&self) -> Option<String> {
        self.get(&format!("/orgs/{}", self.repo.workspace))
            .ok()
            .and_then(|v| string(&v, "avatar_url").map(str::to_owned))
            .or_else(|| {
                self.get(&format!("/users/{}", self.repo.workspace))
                    .ok()
                    .and_then(|v| string(&v, "avatar_url").map(str::to_owned))
            })
    }
    fn repository_picture(&self) -> Option<String> {
        self.workspace_picture()
    }
    fn commit_url(&self, sha: &str) -> Option<String> {
        Some(format!("{}/{}/commit/{sha}", self.web, self.repo.full_name()))
    }
    fn file_url(&self, sha: &str, path: &str, line: Option<u32>) -> Option<String> {
        let at = line.map(|n| format!("#L{n}")).unwrap_or_default();
        Some(format!("{}/{}/blob/{sha}/{path}{at}", self.web, self.repo.full_name()))
    }
    fn list_open_prs(&self) -> Result<Vec<PullRequest>> {
        Ok(self.rows(&self.pages(&format!("{}/pulls?state=open", self.root()))?))
    }
    fn list_prs(&self, filter: &Filter, limit: usize) -> Result<Vec<PullRequest>> {
        let state = match filter.states.as_slice() {
            [Status::Open] => "open",
            s if !s.is_empty() && !s.contains(&Status::Open) => "closed",
            _ => "all",
        };
        let mut out = Vec::new();
        for page in 1..=MAX_PAGES {
            let value = self.get(&format!(
                "{}/pulls?state={state}&sort=updated&direction=desc&per_page=100&page={page}",
                self.root()
            ))?;
            let items = value.as_array().context("GitHub list was not an array")?;
            out.extend(self.rows(items).into_iter().filter(|p| filter.matches(p)));
            if items.len() < 100 || out.len() >= limit {
                break;
            }
        }
        out.truncate(limit);
        Ok(out)
    }
    fn pr_for_branch(&self, branch: &str) -> Result<Option<PullRequest>> {
        Ok(self.prs_for_branches(&[branch])?.remove(branch))
    }
    fn warm(&self) {
        let _ = self.account();
    }

    fn get_pr(&self, id: u64) -> Result<PullRequest> {
        let (raw, reviews) = both(|| self.shared(&self.pulls(id)), || self.reviews(id));
        let mut pr = self.parse_pr(&raw?, &reviews?);
        if pr.state == PrState::Declined {
            // Only its issue says who closed it.
            let issue = self.get(&format!("{}/issues/{id}", self.root())).unwrap_or_default();
            let by = issue.pointer("/closed_by/login").and_then(Value::as_str).map(str::to_owned);
            pr.declined = Some(Declined { by, why: None });
        }
        Ok(pr)
    }
    fn comments(&self, id: u64) -> Result<Vec<Comment>> {
        let ((said, reviews), on_lines) = both(
            || both(|| self.pages(&format!("{}/issues/{id}/comments", self.root())), || self.reviews(id)),
            || self.pages(&format!("{}/comments", self.pulls(id))),
        );
        let mut out: Vec<_> = said?.iter().map(|v| self.parse_comment(v, false)).collect();
        let words = |v: &&Value| {
            string(v, "state") != Some("PENDING") && string(v, "body").is_some_and(|b| !b.trim().is_empty())
        };
        out.extend(reviews?.iter().filter(|v| words(v)).map(|v| Comment {
            created_on: string(v, "submitted_at").unwrap_or_default().into(),
            kept: true,
            ..self.parse_comment(v, false)
        }));
        out.extend(on_lines?.iter().map(|v| self.parse_comment(v, true)));
        out.sort_by(|a, b| a.created_on.cmp(&b.created_on).then(a.id.cmp(&b.id)));
        let anchors: HashMap<u64, InlineAnchor> =
            out.iter().filter_map(|c| c.inline.clone().map(|a| (c.id, a))).collect();
        for c in &mut out {
            if c.inline.is_none() {
                c.inline = c.parent.and_then(|id| anchors.get(&id).cloned());
            }
        }
        if out.iter().any(|c| c.inline.is_some()) {
            let threads = self.threads(id)?;
            let edited: HashSet<u64> = threads.iter().flat_map(|t| &t.edited).copied().collect();
            let resolved: HashSet<u64> =
                threads.into_iter().filter(|t| t.resolved).flat_map(|t| t.comments).collect();
            for c in &mut out {
                c.edited |= edited.contains(&c.id);
                c.resolved = c.inline.is_some() && resolved.contains(&c.id);
            }
        }
        Ok(out)
    }

    fn ci_run(&self, id: &str) -> Result<super::CiRun> {
        let r = self.get(&format!("{}/actions/runs/{id}", self.root()))?;
        let jobs = self.jobs(id)?;
        let steps = jobs.iter().map(|j| super::CiStep {
            id: j.get("id").and_then(Value::as_u64).unwrap_or_default().to_string(),
            name: string(j, "name").unwrap_or("job").to_string(),
            state: ran(j),
            done: string(j, "status") == Some("completed"),
            seconds: super::seconds_between(string(j, "started_at"), string(j, "completed_at")),
        });
        Ok(super::CiRun {
            id: id.to_string(),
            name: string(&r, "name").unwrap_or("Workflow").to_string(),
            state: ran(&r),
            done: string(&r, "status") == Some("completed"),
            url: string(&r, "html_url").map(str::to_string),
            steps: steps.collect(),
        })
    }

    fn ci_log(&self, _id: &str, step: &str) -> Result<String> {
        self.get_text(&format!("{}/actions/jobs/{step}/logs", self.root()))
    }

    fn ci_run_of(&self, b: &Build) -> Result<Option<String>> {
        Ok(self.actions_run(b).map(|n| n.to_string()))
    }

    fn ci_tests(&self, id: &str, step: Option<&str>) -> Result<Vec<super::TestFailure>> {
        let jobs = self.jobs(id)?;
        let mut out = Vec::new();
        for j in &jobs {
            let name = string(j, "name").unwrap_or("job");
            let jid = j.get("id").and_then(Value::as_u64).unwrap_or_default();
            if step.is_some_and(|w| w != name && w != jid.to_string()) {
                continue;
            }
            let notes = match self.get(&format!("{}/check-runs/{jid}/annotations?per_page=100", self.root()))
            {
                Ok(n) => n,
                Err(e) if token_may_not_read_checks(&e) => bail!(
                    "GitHub keeps failed tests as check-run annotations, which this token cannot read \
                     (Checks: Read; a fine-grained token cannot have it) — the job's log has them"
                ),
                Err(e) => return Err(e),
            };
            out.extend(
                notes
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|a| string(a, "annotation_level") == Some("failure"))
                    .map(|a| annotation(name, a)),
            );
        }
        Ok(out)
    }

    fn can_rerun(&self, b: &Build) -> bool {
        self.actions_run(b).is_some()
    }

    fn rerun_build(&self, b: &Build) -> Result<()> {
        let run = self.actions_run(b).context("that build is not a GitHub Actions run of this repository")?;
        let what = if b.state == BuildState::Failed { "rerun-failed-jobs" } else { "rerun" };
        self.post(&format!("{}/actions/runs/{run}/{what}", self.root()), json!({}))?;
        Ok(())
    }

    fn builds(&self, id: u64) -> Result<Vec<Build>> {
        let heard = super::page::here().and_then(super::page::Page::commit);
        let early = || heard.as_deref().map(|sha| self.builds_on(sha));
        let (early, pr) = both(early, || self.shared(&self.pulls(id)));
        let pr = pr?;
        let sha = pr.pointer("/head/sha").and_then(Value::as_str).context("pull request has no head")?;
        early.filter(|_| heard.as_deref() == Some(sha)).unwrap_or_else(|| self.builds_on(sha))
    }

    fn commit_builds(&self, _id: u64, sha: &str) -> Result<Vec<Build>> {
        self.builds_on(sha)
    }

    /// `builds` is of the head alone. A push over it leaves the commit it had out of the list of commits.
    fn built_before(&self, id: u64, sha: &str) -> Result<bool> {
        const QUERY: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){commits(last:50){nodes{commit{...Ran}}} timelineItems(itemTypes:[HEAD_REF_FORCE_PUSHED_EVENT],last:10){nodes{... on HeadRefForcePushedEvent{beforeCommit{...Ran}}}}}}} fragment Ran on Commit{oid statusCheckRollup{contexts(first:1){nodes{__typename}}}}";
        let about = json!({"owner": self.repo.workspace, "name": self.repo.repo, "number": id});
        // A token that may not read them is told null, which alone reads as never built.
        let data = self.graphql(QUERY, about)?;
        let pr = data.pointer("/repository/pullRequest").filter(|p| p.is_object());
        let pr = pr.with_context(|| format!("GitHub did not say what #{id} was built on before"))?;
        let of = |list: &str, commit: &'static str| {
            let nodes = pr.pointer(list).and_then(Value::as_array).into_iter().flatten();
            nodes.filter_map(move |n| n.get(commit)).filter(|c| string(c, "oid") != Some(sha))
        };
        let mut all = of("/commits/nodes", "commit").chain(of("/timelineItems/nodes", "beforeCommit"));
        Ok(all.any(|c| c.get("statusCheckRollup").is_some_and(Value::is_object)))
    }

    /// Its list of all closed ones has no end.
    fn declined_from(&self, branch: &str) -> Result<Vec<PullRequest>> {
        let all = self.all_of_branch(branch, "closed")?;
        let all = all.iter().map(|v| self.parse_pr(v, &[]));
        Ok(all
            .filter(|p| p.state == PrState::Declined && p.source_branch == branch && !p.from_fork)
            .collect())
    }

    fn commits_of(&self, id: u64) -> Result<Vec<String>> {
        let all = self.pages(&format!("{}/commits", self.pulls(id)))?;
        Ok(all.iter().filter_map(|c| string(c, "sha")).map(str::to_owned).collect())
    }

    fn comment(&self, _: Posting, id: u64, body: &str, on: &CommentOn) -> Result<Comment> {
        let raw = match on {
            CommentOn::Reply(parent) => {
                let path = format!("{}/comments/{parent}/replies", self.pulls(id));
                match self.post(&path, json!({"body": body})) {
                    // The comment replied to is gone: the reply goes on the change instead.
                    Err(e) if not_found(&e) && self.said_on_change(id, *parent) => {
                        let path = format!("{}/issues/{id}/comments", self.root());
                        return Ok(self.parse_comment(&self.post(&path, json!({"body": body}))?, false));
                    }
                    raw => raw?,
                }
            }
            CommentOn::Line { anchor, head } => {
                let mut payload = review_line(anchor, body)?;
                payload["commit_id"] = json!(self.head_still(id, &[(anchor, head)], None)?);
                self.post(&format!("{}/comments", self.pulls(id)), payload)?
            }
            CommentOn::Change => {
                self.post(&format!("{}/issues/{id}/comments", self.root()), json!({"body": body}))?
            }
        };
        let mut comment = self.parse_comment(&raw, *on != CommentOn::Change);
        if let (None, CommentOn::Line { anchor, .. }) = (&comment.inline, on) {
            comment.inline = Some(anchor.clone());
        }
        Ok(comment)
    }
    fn create_pr(&self, req: &CreatePr) -> Result<PullRequest> {
        let raw = self.post(&format!("{}/pulls", self.root()), json!({"title": req.title, "body": req.description, "head": req.source_branch, "base": req.destination_branch, "draft": req.draft}))?;
        Ok(self.parse_pr(&raw, &[]))
    }
    fn approve(&self, id: u64, head: &str) -> Result<()> {
        self.post(&format!("{}/reviews", self.pulls(id)), json!({"event":"APPROVE", "commit_id":head}))?;
        Ok(())
    }
    fn request_changes(&self, id: u64, head: &str) -> Result<()> {
        self.post(
            &format!("{}/reviews", self.pulls(id)),
            json!({"event":"REQUEST_CHANGES", "body":"Changes requested", "commit_id":head}),
        )?;
        Ok(())
    }
    fn unapprove(&self, id: u64) -> Result<()> {
        self.dismiss_mine(id, "APPROVED", "no approval to dismiss")
    }
    fn merge(&self, id: u64, req: &MergeRequest) -> Result<MergeAnswer> {
        let mut payload = json!({"merge_method": merge_method(req.strategy)?});
        if let Some(message) = &req.message {
            set_message(&mut payload, message);
        }
        if let Some(head) = &req.head {
            payload["sha"] = json!(head);
        }
        let raw = super::unsent(self.send("GET", &self.pulls(id), None, STACKS_API))?;
        if raw.get("stack").is_some_and(|v| !v.is_null()) {
            return self.merge_stack(id, req);
        }
        let text = |at: &str| raw.pointer(at).and_then(Value::as_str);
        if let Some(named) = &req.named {
            Self::last_look(named, text("/base/ref").unwrap_or_default(), std::slice::from_ref(&raw))?;
        }
        self.request("PUT", &format!("{}/merge", self.pulls(id)), Some(payload))?;
        Ok(MergeAnswer::Done)
    }

    fn open_into(&self, branch: &str) -> Result<Vec<u64>> {
        let into = murdock_http::urlencode(branch);
        let open = self.get(&format!("{}/pulls?state=open&base={into}&per_page=10", self.root()))?;
        Ok(open
            .as_array()
            .context("GitHub list was not an array")?
            .iter()
            .map(|p| number(p, "number"))
            .collect())
    }

    /// The REST answer has it for some tokens only.
    fn deletes_merged_itself(&self) -> Result<bool> {
        const QUERY: &str =
            "query($owner:String!,$name:String!){repository(owner:$owner,name:$name){deleteBranchOnMerge}}";
        let about = json!({"owner": self.repo.workspace, "name": self.repo.repo});
        let says = self.graphql(QUERY, about)?;
        let says = says.pointer("/repository/deleteBranchOnMerge").and_then(Value::as_bool);
        says.context("GitHub did not say whether it deletes what merged")
    }

    /// The REST call takes no commit, and would delete with the branch what somebody pushed since.
    fn delete_merged(&self, id: u64, head: &str) -> Result<()> {
        const QUERY: &str = "mutation($repository:ID!,$refs:[RefUpdate!]!){updateRefs(input:{repositoryId:$repository,refUpdates:$refs}){clientMutationId}}";
        let raw = self.get(&self.pulls(id))?;
        let text = |at: &str| raw.pointer(at).and_then(Value::as_str).filter(|t| !t.is_empty());
        anyhow::ensure!(text("/head/repo/full_name") == text("/base/repo/full_name"), "it is a fork's");
        let branch = text("/head/ref").context("GitHub did not name it")?;
        let repository = text("/base/repo/node_id").context("GitHub did not say where it is")?;
        let of = json!({"name": format!("refs/heads/{branch}"), "beforeOid": head, "afterOid": "0".repeat(head.len())});
        let Err(why) = self.graphql(QUERY, json!({"repository": repository, "refs": [of]})) else {
            return Ok(());
        };
        // GitHub may delete it itself as it merges.
        let left = self.get(&format!("{}/git/ref/heads/{branch}", self.root()));
        if left.is_err_and(|e| not_found(&e)) { Ok(()) } else { Err(why) }
    }

    fn group_of(&self, id: u64) -> Result<Option<super::HostGroup>> {
        let raw = self.send("GET", &self.pulls(id), None, STACKS_API)?;
        Ok(Some(self.group(&raw)?.0))
    }

    fn merge_stack(&self, top: u64, req: &MergeRequest) -> Result<MergeAnswer> {
        let before = super::unsent(self.send("GET", &self.pulls(top), None, STACKS_API))?;
        let (group, mut under) = super::unsent(self.group(&before))?;
        let would = group.through(top).with_context(|| format!("#{top} is no longer open."))?;
        under.truncate(would.len());
        // GitHub is sent the top commit alone, so what is under it is held to the plan here.
        if let Some(named) = &req.named {
            let ids: Vec<u64> = named.prs.iter().map(|(id, _)| *id).collect();
            if would != ids || group.base != named.into {
                return Err(group.differs("GitHub", &ids, &named.into));
            }
            Self::last_look(named, &group.base, &under)?;
        }
        let mut payload = json!({"merge_method": merge_method(req.strategy)?});
        if let Some(head) = &req.head {
            payload["sha"] = json!(head);
        } else if let Some(sha) = before.pointer("/head/sha") {
            payload["sha"] = sha.clone();
        }
        if under.len() == 1
            && let Some(message) = &req.message
        {
            set_message(&mut payload, message);
        }
        let path = format!("{}/merge-async", self.pulls(top));
        // From here GitHub has the request: whatever goes wrong after it, the merge may still land.
        let later = |says: String| Ok(MergeAnswer::Later(says));
        let mut answer = match self.send("PUT", &path, Some(payload), STACKS_API) {
            Err(e) if e.downcast_ref::<HttpError>().is_some_and(|h| h.status == 409) => {
                return later(format!("GitHub is still merging #{top}."));
            }
            other => other?,
        };
        let started = Instant::now();
        loop {
            match string(&answer, "status") {
                Some("merged") => break,
                Some("pending") => {}
                Some("enqueued") => return Ok(MergeAnswer::Queued),
                Some("failed") => bail!(
                    "GitHub did not merge #{top}: {}",
                    answer.pointer("/details/message").and_then(Value::as_str).unwrap_or("no reason given")
                ),
                other => return later(format!("GitHub answered the merge of #{top} with {other:?}.")),
            }
            if started.elapsed() > Duration::from_secs(300) {
                return later(format!("GitHub was still merging #{top} after five minutes."));
            }
            let Some(uuid) = answer.pointer("/details/uuid").and_then(Value::as_str) else {
                return later(format!("GitHub took the merge of #{top} and gave no way to follow it."));
            };
            std::thread::sleep(Duration::from_millis(1500));
            answer = match self.send("GET", &format!("{path}/{uuid}"), None, STACKS_API) {
                Ok(answer) => answer,
                Err(e) => {
                    return later(format!(
                        "GitHub took the merge of #{top}, then did not say how it went ({e:#})."
                    ));
                }
            };
        }
        Ok(MergeAnswer::Done)
    }
    fn decline(&self, id: u64, why: Option<&str>) -> Result<PullRequest> {
        no_reason(self.kind(), why)?;
        self.patch(&self.pulls(id), json!({"state":"closed"}))?;
        self.get_pr(id)
    }
    fn update_pr_destination(&self, id: u64, branch: &str) -> Result<PullRequest> {
        let raw = self.send("GET", &self.pulls(id), None, STACKS_API)?;
        if let Some(n) = raw.pointer("/stack/number").and_then(Value::as_u64)
            && raw.pointer("/base/ref").and_then(Value::as_str) != Some(branch)
        {
            self.send("POST", &format!("{}/stacks/{n}/unstack", self.root()), Some(json!({})), STACKS_API)?;
        }
        self.patch(&self.pulls(id), json!({"base":branch}))?;
        self.get_pr(id)
    }
    fn link_stack(&self, ids: &[u64], base: &str) -> Result<bool> {
        let mut line = Vec::with_capacity(ids.len());
        for &id in ids {
            let raw = self.send("GET", &self.pulls(id), None, STACKS_API)?;
            let text = |at: &str, what: &'static str| {
                raw.pointer(at).and_then(Value::as_str).map(str::to_owned).context(what)
            };
            line.push(super::Linkable {
                id,
                open: string(&raw, "state") == Some("open"),
                into: text("/base/ref", "Missing pull request base")?,
                branch: text("/head/ref", "Missing pull request head")?,
                stack: raw.pointer("/stack/number").and_then(Value::as_u64),
            });
        }
        let held = |n| {
            let (base, open) = self.stack(n)?;
            let open = open.iter().map(|p| number(p, "number")).collect();
            Ok(super::HostGroup { stack: Some(n), base, open })
        };
        let (group, new) = super::to_link("GitHub", &line, base, held)?;
        if !new.is_empty() {
            let path = match group {
                Some(n) => format!("{}/stacks/{n}/add", self.root()),
                None => format!("{}/stacks", self.root()),
            };
            self.send("POST", &path, Some(json!({"pull_requests": new})), STACKS_API)?;
        }
        Ok(!new.is_empty())
    }
    fn update_pr_text(&self, id: u64, title: Option<&str>, description: Option<&str>) -> Result<PullRequest> {
        let mut payload = json!({});
        if let Some(title) = title {
            payload["title"] = json!(title);
        }
        if let Some(description) = description {
            payload["body"] = json!(description);
        }
        self.patch(&self.pulls(id), payload)?;
        self.get_pr(id)
    }

    fn shared_branches(&self) -> Result<Vec<String>> {
        Ok(self
            .pages(&format!("{}/branches?protected=true", self.root()))?
            .iter()
            .filter_map(|v| string(v, "name").map(str::to_owned))
            .collect())
    }

    fn members(&self) -> Result<Vec<Member>> {
        Ok(self
            .pages(&format!("{}/assignees", self.root()))?
            .iter()
            .filter(|v| string(v, "type") != Some("Bot"))
            .filter_map(|v| {
                let login = string(v, "login")?;
                Some(Member {
                    id: login.into(),
                    name: login.into(),
                    avatar: string(v, "avatar_url").map(str::to_owned),
                    handle: format!("@{login}"),
                })
            })
            .collect())
    }

    fn set_reviewers(&self, id: u64, ids: &[&str]) -> Result<Asked> {
        let raw = self.get(&self.pulls(id))?;
        let requested: HashSet<&str> = raw
            .get("requested_reviewers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|r| string(r, "login"))
            .collect();
        let reviews = self.reviews(id)?;
        let reviewed: HashSet<&str> =
            reviews.iter().filter_map(|r| r.pointer("/user/login").and_then(Value::as_str)).collect();
        let wanted: HashSet<&str> = ids.iter().copied().collect();
        if let Some(gone) = reviewed.iter().find(|l| !wanted.contains(*l) && !requested.contains(*l)) {
            bail!("{gone} has already reviewed this; GitHub keeps a submitted review");
        }
        let add: Vec<&str> =
            ids.iter().copied().filter(|l| !requested.contains(l) && !reviewed.contains(l)).collect();
        let remove: Vec<&str> = requested.iter().copied().filter(|l| !wanted.contains(l)).collect();
        let path = format!("{}/requested_reviewers", self.pulls(id));
        if !add.is_empty() {
            self.post(&path, json!({ "reviewers": add }))?;
        }
        if !remove.is_empty() {
            self.request("DELETE", &path, Some(json!({ "reviewers": remove })))?;
        }
        Ok(self.get_pr(id)?.into())
    }

    /// Added to the code owners it has asked by itself.
    fn ask(&self, pr: &PullRequest, ids: &[&str]) -> Result<Asked> {
        self.post(&format!("{}/requested_reviewers", self.pulls(pr.id)), json!({ "reviewers": ids }))?;
        Ok(self.get_pr(pr.id)?.into())
    }

    fn rerequest_review(&self, id: u64, who: &str) -> Result<()> {
        self.post(&format!("{}/requested_reviewers", self.pulls(id)), json!({ "reviewers": [who] }))?;
        Ok(())
    }

    fn prs_for_branches(&self, branches: &[&str]) -> Result<HashMap<String, PullRequest>> {
        let mut out = HashMap::new();
        for chunk in branches.chunks(40) {
            let mut query =
                String::from("query($owner:String!,$name:String!){repository(owner:$owner,name:$name){");
            for (i, branch) in chunk.iter().enumerate() {
                query.push_str(&format!(
                    "b{i}:pullRequests(headRefName:{},first:5,orderBy:{{field:UPDATED_AT,direction:DESC}}){{pageInfo{{hasNextPage}} nodes{{{PR_FIELDS}}}}} ",
                    Value::String((*branch).to_string())
                ));
            }
            query.push_str("}}");
            let data = self.graphql(&query, json!({"owner": self.repo.workspace, "name": self.repo.repo}))?;
            for (i, branch) in chunk.iter().enumerate() {
                let page = data.pointer(&format!("/repository/b{i}"));
                let more = page.and_then(|p| p.pointer("/pageInfo/hasNextPage")).and_then(Value::as_bool);
                let mut prs: Vec<PullRequest> = page
                    .and_then(|p| p.get("nodes")?.as_array())
                    .into_iter()
                    .flatten()
                    .map(|n| {
                        let (raw, reviews) = rest_shape(n);
                        self.parse_pr(&raw, &reviews)
                    })
                    .filter(|p: &PullRequest| !p.is_strangers())
                    .collect();
                let mut pick =
                    prs.iter().position(|p| p.state == PrState::Open).map(|at| prs.swap_remove(at));
                if pick.is_none() && more == Some(true) {
                    pick = self.of_branch(branch, "open")?;
                }
                pick = pick.or_else(|| (!prs.is_empty()).then(|| prs.swap_remove(0)));
                if pick.is_none() && more == Some(true) {
                    pick = self.of_branch(branch, "closed")?;
                }
                out.extend(pick.map(|pr| ((*branch).to_string(), pr)));
            }
        }
        Ok(out)
    }

    fn submit_review(
        &self,
        id: u64,
        review: &NewReview,
        landed: &mut dyn FnMut(Landed) -> Result<()>,
    ) -> Result<()> {
        let NewReview { comments, summary, verdict } = *review;
        if comments.is_empty() && summary.is_none() {
            return Ok(());
        }
        let on = comments.iter().map(NewComment::on).collect::<Result<Vec<_>>>()?;
        let (mut items, mut lines) = (Vec::new(), Vec::new());
        for (c, on) in comments.iter().zip(&on) {
            if let CommentOn::Line { anchor, head } = on {
                items.push(review_line(anchor, &c.body)?);
                lines.push((anchor, head));
            }
        }
        if items.len() < comments.len() {
            for (c, on) in comments.iter().zip(&on) {
                self.comment(Posting::new(), id, &c.body, on)?;
                landed(Landed::Comment(c))?;
            }
            if let Some(summary) = summary {
                self.comment(Posting::new(), id, summary, &CommentOn::Change)?;
                landed(Landed::Summary)?;
            }
            return Ok(());
        }
        let sha = self.head_still(id, &lines, verdict.map(|(_, head)| head))?;
        let event = match verdict {
            Some((Verdict::Approve, _)) => "APPROVE",
            Some((Verdict::RequestChanges, _)) => "REQUEST_CHANGES",
            None => "COMMENT",
        };
        let body = summary.or(verdict.filter(|(v, _)| *v == Verdict::RequestChanges).map(|(v, _)| v.done()));
        self.post(
            &format!("{}/reviews", self.pulls(id)),
            json!({"commit_id": sha, "event": event, "body": body.unwrap_or_default(), "comments": items}),
        )?;
        comments.iter().try_for_each(|c| landed(Landed::Comment(c)))?;
        summary.iter().try_for_each(|_| landed(Landed::Summary))?;
        verdict.iter().try_for_each(|_| landed(Landed::Verdict))
    }

    fn unrequest_changes(&self, id: u64) -> Result<()> {
        self.dismiss_mine(id, "CHANGES_REQUESTED", "no request for changes to take back")
    }

    fn set_draft(&self, id: u64, draft: bool) -> Result<PullRequest> {
        let node = self.node_id(id)?;
        let mutation = if draft {
            "mutation($id:ID!){convertPullRequestToDraft(input:{pullRequestId:$id}){clientMutationId}}"
        } else {
            "mutation($id:ID!){markPullRequestReadyForReview(input:{pullRequestId:$id}){clientMutationId}}"
        };
        self.graphql(mutation, json!({"id": node}))?;
        self.get_pr(id)
    }

    fn update_comment(&self, id: u64, comment: u64, body: &str) -> Result<Comment> {
        let said = json!({"body": body});
        // The address of a comment does not name its pull request, so it is read first.
        for (of, field, inline) in [("pulls", "pull_request_url", true), ("issues", "issue_url", false)] {
            let at = format!("{}/{of}/comments/{comment}", self.root());
            let there = match self.get(&at) {
                Err(e) if not_found(&e) => continue,
                there => there?,
            };
            let on = string(&there, field).and_then(|url| url.rsplit_once('/')?.1.parse().ok());
            anyhow::ensure!(on == Some(id), "comment {comment} is not on #{id}");
            let raw = self.patch(&at, said)?;
            let c = self.parse_comment(&raw, inline);
            return Ok(Comment { edited: inline || c.edited, ..c });
        }
        let raw = self.request("PUT", &format!("{}/reviews/{comment}", self.pulls(id)), Some(said))?;
        Ok(self.parse_comment(&raw, false))
    }
    fn delete_comment(&self, id: u64, comment: u64) -> Result<()> {
        let gone =
            |of: &str| self.request("DELETE", &format!("{}/{of}/comments/{comment}", self.root()), None);
        match gone("pulls").or_else(|e| if not_found(&e) { gone("issues") } else { Err(e) }) {
            Err(e) if not_found(&e) && self.get(&format!("{}/reviews/{comment}", self.pulls(id))).is_ok() => {
                bail!("GitHub keeps what a review says: it can be edited, not deleted")
            }
            gone => gone.map(|_| ()),
        }
    }
    fn resolve_comment(&self, id: u64, comment: u64, resolved: bool) -> Result<()> {
        let thread = self
            .threads(id)?
            .into_iter()
            .find(|t| t.comments.contains(&comment))
            .context("that comment opens no review thread on GitHub; only comments on lines resolve")?;
        let mutation = if resolved {
            "mutation($id:ID!){resolveReviewThread(input:{threadId:$id}){thread{isResolved}}}"
        } else {
            "mutation($id:ID!){unresolveReviewThread(input:{threadId:$id}){thread{isResolved}}}"
        };
        self.graphql(mutation, json!({"id": thread.id}))?;
        Ok(())
    }
}

impl GitHub {
    fn said_on_change(&self, id: u64, comment: u64) -> bool {
        self.get(&format!("{}/issues/comments/{comment}", self.root())).is_ok()
            || self.get(&format!("{}/reviews/{comment}", self.pulls(id))).is_ok()
    }

    /// Dismisses my last review of that state; `none` is said where there is none.
    fn dismiss_mine(&self, id: u64, state: &str, none: &'static str) -> Result<()> {
        let me = self.login().context("GitHub account unavailable")?;
        let is_it = |v: &&Value| {
            v.pointer("/user/login").and_then(Value::as_str) == Some(me) && string(v, "state") == Some(state)
        };
        let reviews = self.reviews(id)?;
        self.put_review_dismissal(id, number(reviews.iter().rfind(is_it).context(none)?, "id"))
    }

    fn put_review_dismissal(&self, id: u64, review: u64) -> Result<()> {
        self.request(
            "PUT",
            &format!("{}/reviews/{review}/dismissals", self.pulls(id)),
            Some(json!({"message": format!("Dismissed in {}", crate::brand::NAME), "event":"DISMISS"})),
        )?;
        Ok(())
    }
}

fn set_message(payload: &mut serde_json::Value, message: &str) {
    let (title, body) = message.split_once('\n').unwrap_or((message, ""));
    payload["commit_title"] = json!(title.trim());
    let body = body.trim();
    if !body.is_empty() {
        payload["commit_message"] = json!(body);
    }
}

fn graphql_refuses_for_good(answer: &Value) -> bool {
    answer.get("errors").and_then(Value::as_array).is_some_and(|errors| {
        errors.iter().any(|e| {
            matches!(
                e.pointer("/extensions/code").and_then(Value::as_str),
                Some("undefinedField" | "GRAPHQL_VALIDATION_FAILED")
            ) || string(e, "type") == Some("FORBIDDEN")
        })
    })
}

fn http_refuses_for_good(e: &anyhow::Error) -> bool {
    e.downcast_ref::<HttpError>()
        .is_some_and(|h| matches!(h.status, 400 | 403 | 404 | 422) && !h.rate_limited())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_write_asks_who_the_token_is_once() {
        use murdock_bitbucket::testing::{route, serve};
        let reviews = "/repos/acme/widgets/pulls/7/reviews";
        let refused = r#"{"message":"Bad credentials"}"#;
        let server =
            serve(|_| vec![route("POST", reviews, 401, refused), route("GET", "/user", 401, refused)]);
        let repo = RepoRef {
            provider: Some(ProviderKind::GitHub),
            workspace: "acme".into(),
            repo: "widgets".into(),
        };
        let g = GitHub::with_base_url(&server.base, "https://github.com", repo, "secret");
        let body = json!({"event": "APPROVE"});
        crate::work::on_smallest_stack(|| assert!(g.request("POST", reviews, Some(body)).is_err()));
        assert_eq!(server.seen.lock().unwrap().len(), 2, "the write, and one look at who the token is");
    }

    #[test]
    fn a_spent_rate_limit_is_never_taken_for_a_token_that_may_not_read_checks() {
        let http = |status, message: &str| anyhow::Error::new(HttpError { status, message: message.into() });
        assert!(token_may_not_read_checks(&http(403, "Resource not accessible by personal access token")));
        assert!(!token_may_not_read_checks(&http(403, "API rate limit exceeded for user")));
        assert!(!token_may_not_read_checks(&http(403, "You have exceeded a secondary rate limit")));
        assert!(!token_may_not_read_checks(&http(404, "Not Found")));
    }

    #[test]
    fn a_spent_rate_limit_or_a_lost_connection_never_switches_review_reads_off() {
        let http = |status, message: &str| anyhow::Error::new(HttpError { status, message: message.into() });
        assert!(http_refuses_for_good(&http(403, "Resource not accessible by personal access token")));
        assert!(http_refuses_for_good(&http(422, "unprocessable")));
        assert!(!http_refuses_for_good(&http(403, "API rate limit exceeded for user")));
        assert!(!http_refuses_for_good(&http(429, "too many")));
        assert!(!http_refuses_for_good(&http(502, "bad gateway")));
        assert!(!http_refuses_for_good(&anyhow::anyhow!("connection reset")));
    }

    #[test]
    fn a_graphql_pull_request_reads_like_the_rest_one() {
        let v = json!({
            "number": 4, "title": "T", "body": "B", "state": "MERGED", "merged": true,
            "mergedAt": "2026-11-14T00:00:00Z", "isDraft": false, "createdAt": "c", "updatedAt": "u",
            "url": "https://github.com/o/r/pull/4", "author": {"__typename": "Bot", "login": "dependabot", "avatarUrl": "a"},
            "headRefName": "feat", "headRefOid": "abc", "baseRefName": "main",
            "headRepository": {"url": "https://github.com/o/r"}, "mergeCommit": {"oid": "def"},
            "id": "PR_x", "comments": {"totalCount": 2},
            "reviewRequests": {"nodes": [{"requestedReviewer": {"login": "bob"}}, {"requestedReviewer": {"login": "dee"}}]},
            "latestReviews": {"nodes": [{"author": {"login": "cat"}, "state": "APPROVED"},
                                        {"author": {"login": "dee"}, "state": "APPROVED"}]},
        });
        let (raw, reviews) = rest_shape(&v);
        let repo = RepoRef { provider: Some(ProviderKind::GitHub), workspace: "o".into(), repo: "r".into() };
        let gh = GitHub::with_base_url("http://x", "http://x", repo, "t");
        let _ = gh.account.set(None);
        let pr = gh.parse_pr(&raw, &reviews);
        assert_eq!(pr.author, "dependabot[bot]");
        assert_eq!(pr.state, PrState::Merged);
        assert_eq!(pr.source_branch, "feat");
        assert_eq!(pr.destination_branch, "main");
        assert_eq!(pr.merge_commit.as_deref(), Some("def"));
        assert_eq!(pr.source_url.as_deref(), Some("https://github.com/o/r.git"));
        assert_eq!(pr.approvals, 2, "an approval counts while its giver is asked again");
        let unanswered: Vec<_> = pr.reviewers.iter().map(|r| (r.name.as_str(), r.unanswered())).collect();
        assert_eq!(unanswered, [("bob", true), ("cat", false), ("dee", true)]);
    }

    #[test]
    fn a_pull_request_names_its_native_stack() {
        let v = json!({"number": 5, "position": 2, "size": 4, "base": {"ref": "main"}});
        assert_eq!(
            host_stack(&v),
            Some(super::super::HostStack { number: 5, position: 2, size: 4, base: "main".into() })
        );
        assert_eq!(host_stack(&json!(null)), None);
    }

    #[test]
    fn a_probe_reads_the_status_and_not_the_words() {
        let probe = |status, message: &str| probe_error(HttpError { status, message: message.into() }.into());
        assert!(matches!(probe(401, "Bad credentials"), ProbeError::Rejected));
        assert!(matches!(probe(403, "Resource not accessible"), ProbeError::MissingScopes { .. }));
        assert!(matches!(probe(500, "upstream said 401 and 403"), ProbeError::Unanswered { .. }));
    }

    #[test]
    fn merge_strategies_are_github_words() {
        assert_eq!(merge_method(MergeStrategy::Rebase).unwrap(), "rebase");
        assert_eq!(merge_method(MergeStrategy::Squash).unwrap(), "squash");
        assert_eq!(merge_method(MergeStrategy::MergeCommit).unwrap(), "merge");
        assert!(merge_method(MergeStrategy::FastForward).is_err());
    }

    #[test]
    fn a_check_run_is_a_build() {
        let b = check_run(&json!({"name": "test", "status": "completed", "conclusion": "failure",
            "html_url": "h", "completed_at": "t"}));
        assert_eq!(b.state, BuildState::Failed);
        assert_eq!(check_run(&json!({"status": "in_progress"})).state, BuildState::Running);
    }

    #[test]
    fn a_thread_names_its_comments_first_to_last() {
        let t = thread(&json!({"id": "T", "isResolved": true,
            "comments": {"nodes": [{"databaseId": 1}, {"databaseId": 2, "lastEditedAt": "2026-12-14T00:00:00Z"}]}}));
        assert!(t.resolved);
        assert_eq!(t.comments, vec![1, 2]);
        assert_eq!(t.edited, vec![2]);
    }
}
