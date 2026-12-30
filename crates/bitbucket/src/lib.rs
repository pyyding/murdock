//! Bitbucket Cloud 2.0 REST, one method per endpoint, answering with the host's own shapes.
//! <https://developer.atlassian.com/cloud/bitbucket/rest/>
//!
//! Nothing here knows what Murdock makes of an answer: a pull request comes back as Bitbucket
//! sends it (`pull_requests::PullRequest`), and turning that into a host-neutral one is the
//! caller's job. What *is* here is everything that is true of the host rather than of the
//! app — auth is basic with the Atlassian account email and a scoped API token, a list is
//! paged with an absolute `next` link, a read is retried once and a write never, an error
//! body is `{"error": {"message": …}}`, and the rate limit is about 1000 authenticated calls an
//! hour per user, so callers cache rather than poll.
//!
//! Blocking calls over `ureq`; callers run them off any thread that draws.

pub mod pipelines;
pub mod pull_requests;
#[cfg(feature = "testing")]
pub mod testing;
pub mod types;

pub use murdock_host_text::HostText;
pub use murdock_http::{Transport, urlencode};
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use base64::Engine;
use serde::de::DeserializeOwned;

pub use pull_requests::PullRequests;
use types::{Account, BranchRules, Page, Repository, UserWorkspace, Workspace, WorkspaceMembership};

pub const DEFAULT_BASE_URL: &str = "https://api.bitbucket.org/2.0";

/// The most pages one list is followed for: a host that keeps saying `next` is not read to the
/// end of the rate limit.
pub const MAX_PAGES: usize = 100;

/// How long the client waits on the host. Without a bound a connection that stalls mid-body
/// holds a thread for as long as the process lives. `retry_after` is the pause before the one
/// retry a read gets on a transport error or a 5xx.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    pub connect: Duration,
    /// The whole request, headers to last byte of the body.
    pub total: Duration,
    pub retry_after: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(10),
            total: Duration::from_secs(60),
            retry_after: Duration::from_millis(500),
        }
    }
}

/// A 429: the host's hourly limit is spent. `retry_after` is what its `Retry-After` header said,
/// in seconds, where it said anything. Never retried here: asking again inside the window is
/// only another refusal counted against the same hour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimited {
    pub url: String,
    pub retry_after: Option<u64>,
}

impl fmt::Display for RateLimited {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bitbucket 429 (hourly request limit reached) on {}", self.url)?;
        if let Some(s) = self.retry_after {
            write!(f, "; it asks to wait {s} s")?;
        }
        Ok(())
    }
}

impl std::error::Error for RateLimited {}

/// A non-2xx answer, kept typed so a caller can tell a bad token from a missing scope; the
/// message is what everything else shows.
#[derive(Debug)]
pub struct HttpError {
    pub status: u16,
    pub url: String,
    pub body: String,
}

impl HttpError {
    /// `error.message` of the body, where the host wrote one.
    pub fn message(&self) -> Option<String> {
        error_message(&self.body)
    }

    /// `detail.required` / `detail.granted` of a 403 scope error.
    pub fn scopes(&self) -> Option<(Vec<String>, Vec<String>)> {
        let v: serde_json::Value = serde_json::from_str(&self.body).ok()?;
        let detail = v.get("error")?.get("detail")?;
        let list = |key: &str| -> Vec<String> {
            detail
                .get(key)
                .and_then(|l| l.as_array())
                .map(|l| l.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect())
                .unwrap_or_default()
        };
        Some((list("required"), list("granted")))
    }

    /// Whether the host says the token lacks a scope. A 403 that names none may be about anything.
    pub fn refuses_the_token(&self) -> bool {
        self.status == 403 && self.scopes().is_some_and(|(required, _)| !required.is_empty())
    }
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let detail = self.message().unwrap_or_else(|| self.body.clone());
        let hint = match self.status {
            401 => "credentials rejected",
            403 if self.refuses_the_token() => "token lacks scope",
            403 => "refused",
            404 => "not found — check workspace/repo",
            _ => "request failed",
        };
        write!(f, "Bitbucket {} ({hint}) on {}: {detail}", self.status, self.url)
    }
}

impl std::error::Error for HttpError {}

/// Bitbucket error bodies look like `{"type":"error","error":{"message":"..."}}`.
fn error_message(body: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    v.get("error")?.get("message")?.as_str().map(str::to_owned)
}

/// Called with the method and the URL of each request sent.
type Hook = Arc<dyn Fn(&str, &str) + Send + Sync>;
type TimeHook = Arc<dyn Fn(u128) + Send + Sync>;

/// One signed-in account against one host. Cheap to clone the handles off (`pull_requests`);
/// the agent inside pools connections.
pub struct Client {
    base_url: String,
    authorization: String,
    timeouts: Timeouts,
    agent: ureq::Agent,
    /// Called once per request sent, before the answer: how a caller counts what a flow cost.
    on_request: Option<Hook>,
    /// Called once per request when it is answered (or fails), with its milliseconds: how a
    /// caller measures how long a flow waited on the host.
    on_answer: Option<TimeHook>,
    /// The scopes the token has, from the last answer that said (`X-OAuth-Scopes`).
    granted: std::sync::Mutex<Option<Vec<String>>>,
}

impl Client {
    pub fn new(email: &str, token: &str) -> Self {
        Self::with_base_url(DEFAULT_BASE_URL, email, token)
    }

    pub fn with_base_url(base_url: &str, email: &str, token: &str) -> Self {
        let credentials = base64::engine::general_purpose::STANDARD.encode(format!("{email}:{token}"));
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            authorization: format!("Basic {credentials}"),
            timeouts: Timeouts::default(),
            agent: agent(Timeouts::default()),
            on_request: None,
            on_answer: None,
            granted: std::sync::Mutex::new(None),
        }
    }

    pub fn with_timeouts(mut self, timeouts: Timeouts) -> Self {
        self.timeouts = timeouts;
        self.agent = agent(timeouts);
        self
    }

    pub fn on_request(mut self, hook: impl Fn(&str, &str) + Send + Sync + 'static) -> Self {
        self.on_request = Some(Arc::new(hook));
        self
    }

    pub fn on_answer(mut self, hook: impl Fn(u128) + Send + Sync + 'static) -> Self {
        self.on_answer = Some(Arc::new(hook));
        self
    }

    pub fn timeouts(&self) -> Timeouts {
        self.timeouts
    }

    /// Whether this client talks to Bitbucket Cloud itself rather than a stand-in (a test
    /// server), which is what decides whether `bitbucket.org` pages can be named for it.
    pub fn is_cloud(&self) -> bool {
        self.base_url == DEFAULT_BASE_URL
    }

    /// The scopes the token has, once an answer has said (`X-OAuth-Scopes`); `None` until then,
    /// or when the host does not say for this kind of credential.
    pub fn granted_scopes(&self) -> Option<Vec<String>> {
        self.granted.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// `GET /user/workspaces/{workspace}/permissions/repositories?q=…`: the account's role on one repository —
    /// `read`, `write` or `admin` — or `None` when the host lists none for it.
    pub fn repository_permission(&self, workspace: &str, slug: &str) -> Result<Option<String>> {
        let q = format!("repository.full_name=\"{workspace}/{slug}\"");
        let of = format!("/user/workspaces/{}/permissions/repositories", urlencode(workspace));
        let url = self.url(&format!("{of}?q={}", urlencode(&q)));
        let rows: Vec<serde_json::Value> = self.paged(&url, 1)?;
        Ok(rows.first().and_then(|r| r.get("permission")).and_then(|p| p.as_str()).map(str::to_owned))
    }

    /// `GET /user`: the account the token signs in as.
    // recursion: only a refused write asks who the token is, and that is a read, which
    // `action_refused` never asks about; cycle: Client::get, Client::send, Client::user; deep
    // test: a_refused_bitbucket_write_asks_who_once
    pub fn user(&self) -> Result<Account> {
        self.get("/user")
    }

    /// Every workspace the account is in. `GET /user/workspaces` is the one Bitbucket hosts
    /// for an Atlassian API token (read:workspace); the older `GET /workspaces` answers 404
    /// "no API hosted at this URL" for one, and is asked only where the newer is not there
    /// (an app password, a self-hosted proxy). A caller with other ways of learning the slugs
    /// treats a failure of both as one of them being short, not as the token being bad.
    pub fn workspaces(&self) -> Result<Vec<Workspace>> {
        match self.paged::<UserWorkspace>(&self.url("/user/workspaces?pagelen=100"), MAX_PAGES) {
            Ok(mine) => Ok(mine.into_iter().map(|m| m.workspace).collect()),
            // Of the two refusals, the one that says why (a missing scope) over "not hosted".
            Err(first) => self.paged(&self.url("/workspaces?pagelen=100"), MAX_PAGES).map_err(|second| {
                match format!("{first:#}").contains("404") {
                    true => second,
                    false => first,
                }
            }),
        }
    }

    pub fn workspace(&self, slug: &str) -> Result<Workspace> {
        self.get(&format!("/workspaces/{}", urlencode(slug)))
    }

    /// `GET /workspaces/{workspace}/members`: everyone in the workspace, with the account id a
    /// mention is written with (`Account::mention`). There is no user search on Bitbucket Cloud
    /// any more, so this list is where a name is looked up.
    pub fn members(&self, slug: &str) -> Result<Vec<WorkspaceMembership>> {
        self.paged(&self.url(&format!("/workspaces/{}/members?pagelen=100", urlencode(slug))), MAX_PAGES)
    }

    /// `GET …/effective-default-reviewers`: the repository's own and those its project hands down.
    /// Only the host's page adds them to a new pull request; one made here is sent them.
    pub fn default_reviewers(&self, workspace: &str, slug: &str) -> Result<Vec<types::DefaultReviewer>> {
        let path = format!(
            "/repositories/{}/{}/effective-default-reviewers?pagelen=100",
            urlencode(workspace),
            urlencode(slug)
        );
        self.paged(&self.url(&path), MAX_PAGES)
    }

    /// `GET /repositories/{workspace}`: repositories of the workspace the account has `role` in
    /// (`member`, `contributor`, `admin`, `owner`), by slug.
    pub fn repositories(&self, workspace: &str, role: &str) -> Result<Vec<Repository>> {
        let url = self.url(&format!(
            "/repositories/{}?role={}&sort=slug&pagelen=100",
            urlencode(workspace),
            urlencode(role)
        ));
        self.paged(&url, MAX_PAGES)
    }

    /// `GET /repositories/{workspace}` narrowed to names holding `query`, last changed first: one
    /// page of `rows`, and whether the host has more.
    pub fn search_repositories(
        &self,
        workspace: &str,
        role: &str,
        query: &str,
        rows: usize,
    ) -> Result<(Vec<Repository>, bool)> {
        let mut url = self.url(&format!(
            "/repositories/{}?role={}&sort=-updated_on&pagelen={rows}",
            urlencode(workspace),
            urlencode(role)
        ));
        if !query.is_empty() {
            let quoted = query_text(query);
            url.push_str(&format!("&q={}", urlencode(&format!("name ~ \"{quoted}\""))));
        }
        let page: Page<Repository> = self.get(&url)?;
        Ok((page.values, page.next.is_some()))
    }

    /// `GET /workspaces/{workspace}/pullrequests/{selected_user}`: the open and merged ones that account opened
    /// there, last changed first; one page.
    pub fn pull_requests_of(&self, workspace: &str, user: &str) -> Result<Vec<pull_requests::PullRequest>> {
        let query = pull_requests::ListQuery {
            states: vec!["OPEN".into(), "MERGED".into()],
            sort: Some("-updated_on".into()),
            fields: vec![
                "values.id,values.state,values.updated_on,values.destination.repository.full_name".into(),
            ],
            ..Default::default()
        };
        let (workspace, user) = (urlencode(workspace), urlencode(user));
        let page: Page<pull_requests::PullRequest> =
            self.get(&format!("/workspaces/{workspace}/pullrequests/{user}{}", query.query_string()))?;
        Ok(page.values)
    }

    pub fn repository(&self, workspace: &str, slug: &str) -> Result<Repository> {
        self.get(&format!("/repositories/{}/{}", urlencode(workspace), urlencode(slug)))
    }

    /// A branch and the merge strategies the repository allows into it.
    pub fn branch_rules(&self, workspace: &str, slug: &str, branch: &str) -> Result<BranchRules> {
        self.get(&format!(
            "/repositories/{}/{}/refs/branches/{}",
            urlencode(workspace),
            urlencode(slug),
            urlencode(branch)
        ))
    }

    /// `GET /commit/{sha}/statuses`: the build statuses on one commit.
    pub fn commit_statuses(
        &self,
        workspace: &str,
        slug: &str,
        sha: &str,
    ) -> Result<Vec<pull_requests::CommitStatus>> {
        let path = format!(
            "/repositories/{}/{}/commit/{}/statuses?pagelen=50",
            urlencode(workspace),
            urlencode(slug),
            urlencode(sha)
        );
        self.paged(&self.url(&path), 20)
    }

    /// `POST /commit/{sha}/statuses/build`: a passing build status on `sha`, under `key`, which
    /// replaces one posted before under the same key. Takes `write:repository`.
    pub fn post_build_status(
        &self,
        workspace: &str,
        slug: &str,
        sha: &str,
        status: &types::PassingBuild,
    ) -> Result<()> {
        self.post::<serde_json::Value>(
            &format!(
                "/repositories/{}/{}/commit/{}/statuses/build",
                urlencode(workspace),
                urlencode(slug),
                urlencode(sha)
            ),
            &status.body(),
        )?;
        Ok(())
    }

    /// What stands between a pull request and its merge, as the merge itself would find it.
    pub fn merge_checks(&self, workspace: &str, slug: &str, id: u64) -> Result<types::MergeChecks> {
        self.get(&format!(
            "/repositories/{}/{}/pullrequests/{id}/mergeability/checks",
            urlencode(workspace),
            urlencode(slug)
        ))
    }

    pub fn pull_requests(&self, workspace: &str, slug: &str) -> PullRequests<'_> {
        PullRequests::new(self, workspace, slug)
    }

    /// `path` under the base URL, or an absolute URL (a `next` link) as it is.
    pub fn url(&self, path: &str) -> String {
        if path.starts_with("http://") || path.starts_with("https://") {
            path.to_string()
        } else {
            format!("{}{path}", self.base_url)
        }
    }

    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = self.url(path);
        let resp = self.send("GET", &url, None)?;
        Self::read_json(resp, &url)
    }

    /// `GET`, as the text the host sent (a log).
    pub fn get_text(&self, path: &str) -> Result<String> {
        let url = self.url(path);
        let mut resp = accepted(self.send("GET", &url, None)?, &url)?;
        resp.body_mut().read_to_string().with_context(|| format!("reading {url}"))
    }

    // Only this crate sends a body, so that every text in one is a `HostText`.
    pub(crate) fn post<T: DeserializeOwned>(&self, path: &str, body: &serde_json::Value) -> Result<T> {
        let url = self.url(path);
        let resp = self.send("POST", &url, Some(Body::Json(body)))?;
        Self::read_json(resp, &url)
    }

    /// `POST` whose answer is the status and the `Location` header, for endpoints that answer
    /// with a body one time and a poll handle another (a merge).
    pub(crate) fn post_raw(&self, path: &str, body: &serde_json::Value) -> Result<Answer> {
        let url = self.url(path);
        let resp = accepted(self.send("POST", &url, Some(Body::Json(body)))?, &url)?;
        let location = resp.headers().get("Location").and_then(|v| v.to_str().ok()).map(str::to_owned);
        Ok(Answer { status: resp.status().as_u16(), location })
    }

    /// `POST` of files as `multipart/form-data`, each `(field, file name, bytes)`.
    pub fn post_files(&self, path: &str, files: &[(&str, &str, &[u8])]) -> Result<()> {
        let url = self.url(path);
        let (kind, bytes) = murdock_http::form(files);
        let form = Body::Form { kind: &kind, bytes: &bytes };
        accepted(self.send("POST", &url, Some(form))?, &url).map(drop)
    }

    /// `GET` of a file's bytes, at most `most`, following the host's redirect to where it is kept
    /// (which is not sent the token). It gives up after `within`, or sooner where every request does.
    pub fn get_bytes(&self, path: &str, most: u64, within: Duration) -> Result<Vec<u8>> {
        let url = self.url(path);
        let mut resp = accepted(self.send("GET", &url, Some(Body::None { within }))?, &url)?;
        resp.body_mut().with_config().limit(most).read_to_vec().with_context(|| format!("reading {url}"))
    }

    pub(crate) fn put<T: DeserializeOwned>(&self, path: &str, body: &serde_json::Value) -> Result<T> {
        let url = self.url(path);
        let resp = self.send("PUT", &url, Some(Body::Json(body)))?;
        Self::read_json(resp, &url)
    }

    pub fn delete(&self, path: &str) -> Result<()> {
        let url = self.url(path);
        accepted(self.send("DELETE", &url, None)?, &url).map(drop)
    }

    /// Every page of a list, following the absolute `next` link Bitbucket paginates with, for
    /// at most `max_pages` pages.
    pub fn paged<T: DeserializeOwned>(&self, url: &str, max_pages: usize) -> Result<Vec<T>> {
        let mut url = url.to_string();
        let mut out = Vec::new();
        for _ in 0..max_pages {
            let page: Page<T> = self.get(&url)?;
            out.extend(page.values);
            match page.next {
                Some(next) => url = next,
                None => return Ok(out),
            }
        }
        bail!("gave up after {max_pages} pages of {url}");
    }

    /// The first `pages` pages and no more: for a list that is read as far as it is shown, where
    /// more beyond them is the next page of the list rather than a list too long to trust.
    pub fn first_pages<T: DeserializeOwned>(&self, url: &str, pages: usize) -> Result<Vec<T>> {
        let mut url = url.to_string();
        let mut out = Vec::new();
        for _ in 0..pages {
            let page: Page<T> = self.get(&url)?;
            out.extend(page.values);
            match page.next {
                Some(next) => url = next,
                None => break,
            }
        }
        Ok(out)
    }

    /// Every request leaves through here: counted for the caller and logged with its duration,
    /// whether or not an answer came back. A **read** that gets no answer, or a 5xx, is asked
    /// once more after a pause; a write never is — a retried merge is a second merge, and the
    /// host may well have done the first.
    fn send(
        &self,
        method: &str,
        url: &str,
        body: Option<Body<'_>>,
    ) -> Result<ureq::http::Response<ureq::Body>> {
        let start = Instant::now();
        let mut first = self.send_once(method, url, body);
        if let Ok(resp) = &first {
            not_limited(method, url, resp)?;
        }
        if let Ok(response) = &mut first
            && murdock_http::action_refused(method, response.status().as_u16(), || {
                self.user().is_err_and(|e| e.downcast_ref::<HttpError>().is_some_and(|h| h.status == 401))
            })
        {
            let body = response.body_mut().read_to_string().unwrap_or_default();
            let detail = HttpError { status: 401, url: url.into(), body };
            return Err(murdock_http::ActionRefused(format!(
                "Bitbucket refused this action: {}",
                detail.message().unwrap_or(detail.body)
            ))
            .into());
        }
        let again = match &first {
            Ok(resp) => resp.status().is_server_error(),
            Err(_) => true,
        };
        if method != "GET" || !again {
            return first;
        }
        let body = match body {
            Some(Body::None { within }) => {
                match within.checked_sub(start.elapsed() + self.timeouts.retry_after) {
                    Some(left) if !left.is_zero() => Some(Body::None { within: left }),
                    _ => return first,
                }
            }
            other => other,
        };
        tracing::debug!(target: "murdock::http", "{method} {url}: retrying once");
        std::thread::sleep(self.timeouts.retry_after);
        let second = self.send_once(method, url, body)?;
        not_limited(method, url, &second)?;
        Ok(second)
    }

    fn send_once(
        &self,
        method: &str,
        url: &str,
        body: Option<Body<'_>>,
    ) -> Result<ureq::http::Response<ureq::Body>> {
        if let Some(hook) = &self.on_request {
            hook(method, url);
        }
        let start = Instant::now();
        let (auth, accept) = (("Authorization", self.authorization.as_str()), ("Accept", "application/json"));
        let sent = match (method, body) {
            ("GET", None) => self.agent.get(url).header(auth.0, auth.1).header(accept.0, accept.1).call(),
            ("GET", Some(Body::None { within })) => self
                .agent
                .get(url)
                .config()
                .timeout_global(Some(within.min(self.timeouts.total)))
                .build()
                .header(auth.0, auth.1)
                .header(accept.0, accept.1)
                .call(),
            ("DELETE", None) => {
                self.agent.delete(url).header(auth.0, auth.1).header(accept.0, accept.1).call()
            }
            ("POST", Some(Body::Json(b))) => {
                self.agent.post(url).header(auth.0, auth.1).header(accept.0, accept.1).send_json(b)
            }
            ("POST", Some(Body::Form { kind, bytes })) => self
                .agent
                .post(url)
                .header(auth.0, auth.1)
                .header(accept.0, accept.1)
                .header("Content-Type", kind)
                .send(bytes),
            ("PUT", Some(Body::Json(b))) => {
                self.agent.put(url).header(auth.0, auth.1).header(accept.0, accept.1).send_json(b)
            }
            _ => unreachable!(
                "{method} with{} a body is not a request this client makes",
                if body.is_some() { "" } else { "out" }
            ),
        };
        let resp = match sent {
            Ok(resp) => resp,
            Err(e) => {
                murdock_http::log(start, method, url, None);
                if let Some(hook) = &self.on_answer {
                    hook(start.elapsed().as_millis());
                }
                return Err(Transport::of("the host", &e)).with_context(|| format!("{method} {url}"));
            }
        };
        murdock_http::log(start, method, url, Some(resp.status().as_u16()));
        if let Some(scopes) = resp.headers().get("X-OAuth-Scopes").and_then(|v| v.to_str().ok()) {
            let list: Vec<String> = scopes
                .split([',', ' '])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            if !list.is_empty() {
                *self.granted.lock().unwrap_or_else(|e| e.into_inner()) = Some(list);
            }
        }
        if let Some(hook) = &self.on_answer {
            hook(start.elapsed().as_millis());
        }
        Ok(resp)
    }

    fn read_json<T: DeserializeOwned>(resp: ureq::http::Response<ureq::Body>, url: &str) -> Result<T> {
        accepted(resp, url)?.body_mut().read_json::<T>().with_context(|| format!("decoding {url}"))
    }
}

/// The answer, unless it is a refusal.
fn accepted(
    mut resp: ureq::http::Response<ureq::Body>,
    url: &str,
) -> Result<ureq::http::Response<ureq::Body>> {
    let status = resp.status().as_u16();
    if status < 400 {
        return Ok(resp);
    }
    let body = resp.body_mut().read_to_string().unwrap_or_default();
    Err(HttpError { status, url: url.to_string(), body }.into())
}

fn not_limited(method: &str, url: &str, resp: &ureq::http::Response<ureq::Body>) -> Result<()> {
    if resp.status().as_u16() != 429 {
        return Ok(());
    }
    let retry_after = resp
        .headers()
        .get("Retry-After")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    tracing::warn!(target: "murdock::http", "{method} {url}: rate limited (Retry-After {retry_after:?})");
    Err(RateLimited { url: url.to_string(), retry_after }.into())
}

/// What a request carries.
#[derive(Debug, Clone, Copy)]
enum Body<'a> {
    /// Nothing, and an answer in this time or none.
    None {
        within: Duration,
    },
    Json(&'a serde_json::Value),
    Form {
        kind: &'a str,
        bytes: &'a [u8],
    },
}

/// A 2xx answer, for the caller to read by status.
#[derive(Debug, Clone)]
pub struct Answer {
    pub status: u16,
    pub location: Option<String>,
}

fn agent(t: Timeouts) -> ureq::Agent {
    murdock_http::agent(t.connect, t.total)
}

/// `s` as it stands between two quotes of a query. Git allows a `"` in a branch's name.
pub fn query_text(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}
