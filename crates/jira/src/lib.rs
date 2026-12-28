//! Jira Cloud REST v3, one method per endpoint, answering with the tracker's own shapes.
//! <https://developer.atlassian.com/cloud/jira/platform/rest/v3/>
//!
//! Nothing here knows what Murdock makes of an answer: an issue comes back as Jira sends it
//! (`Issue`), and turning that into a tracker-neutral one is the caller's job. What *is* here is
//! what is true of Jira rather than of the app:
//!
//! - Auth is basic with the Atlassian account email and an API token. A **scoped** token is
//!   only taken by the gateway, `https://api.atlassian.com/ex/jira/<cloudId>`, and a classic
//!   one only by the site itself, `https://<site>.atlassian.net`; the cloud id is read off the
//!   site's `/_edge/tenant_info`, which asks for no credentials (`cloud_id`).
//! - Issues are read many at a time with `POST /issue/bulkfetch`, which answers for the keys
//!   it knows and lists the rest under `issueErrors` — a JQL `key in (…)` instead fails the
//!   whole search on one key that does not exist, and a word shaped like a key (`UTF-8`) is
//!   exactly that.
//! - A read is retried once on a transport error or a 5xx, a write never.
//!
//! Blocking calls over `ureq`; callers run them off any thread that draws.

pub use murdock_http::{Transport, urlencode};
use std::fmt;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use base64::Engine;
use serde::Deserialize;
use serde::de::DeserializeOwned;

/// The gateway a scoped API token is accepted at, with the site's cloud id after it.
pub const GATEWAY: &str = "https://api.atlassian.com/ex/jira";

/// The most keys one `bulkfetch` takes.
pub const BULK_MAX: usize = 100;

/// The fields Murdock reads off an issue. Asking for these and no more keeps an answer for a
/// handful of issues to a few kilobytes rather than every custom field the site has.
pub const FIELDS: &[&str] = &["summary", "status", "issuetype", "assignee"];

const CONNECT_WITHIN: Duration = Duration::from_secs(10);
const ANSWER_WITHIN: Duration = Duration::from_secs(30);
const RETRY_AFTER: Duration = Duration::from_millis(500);

/// A non-2xx answer, kept typed so a caller can tell a token the address does not take (401)
/// from anything else.
#[derive(Debug)]
pub struct HttpError {
    pub status: u16,
    pub url: String,
    pub body: String,
}

impl HttpError {
    /// What Jira wrote about it: `errorMessages`, the `errors` map, or a gateway's `message`.
    pub fn message(&self) -> Option<String> {
        let v: serde_json::Value = serde_json::from_str(&self.body).ok()?;
        let mut out: Vec<String> = v
            .get("errorMessages")
            .and_then(|m| m.as_array())
            .map(|m| m.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        if let Some(errors) = v.get("errors").and_then(|e| e.as_object()) {
            out.extend(errors.iter().filter_map(|(k, m)| m.as_str().map(|m| format!("{k}: {m}"))));
        }
        if let Some(m) = v.get("message").and_then(|m| m.as_str()) {
            out.push(m.to_string());
        }
        (!out.is_empty()).then(|| out.join("; "))
    }
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let detail = self.message().unwrap_or_else(|| self.body.chars().take(200).collect());
        let hint = match self.status {
            401 => "credentials rejected",
            403 => "token lacks scope",
            404 => "not found — check the site",
            _ => "request failed",
        };
        write!(f, "Jira {} ({hint}) on {}: {detail}", self.status, self.url)
    }
}

impl std::error::Error for HttpError {}

/// One account against one Jira address — the site or the gateway.
pub struct Client {
    base_url: String,
    authorization: String,
    agent: ureq::Agent,
}

impl Client {
    pub fn new(base_url: &str, email: &str, token: &str) -> Self {
        let credentials = base64::engine::general_purpose::STANDARD.encode(format!("{email}:{token}"));
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            authorization: format!("Basic {credentials}"),
            agent: agent(),
        }
    }

    /// `GET /rest/api/3/myself`: the account the token signs in as.
    pub fn myself(&self) -> Result<Myself> {
        self.get("/rest/api/3/myself")
    }

    /// `POST /rest/api/3/issue/bulkfetch`: the issues among `keys` that exist and the account
    /// may see, with `fields`. At most `BULK_MAX` keys; a key Jira does not know is left out, not a
    /// failure.
    pub fn bulk_fetch(&self, keys: &[String], fields: &[&str]) -> Result<BulkFetch> {
        let body = serde_json::json!({ "issueIdsOrKeys": keys, "fields": fields });
        self.post("/rest/api/3/issue/bulkfetch", &body)
    }

    /// `GET /rest/api/3/issue/{key}/transitions`: the moves the issue's workflow allows from
    /// where it stands now, each with the status it lands in.
    pub fn transitions(&self, key: &str) -> Result<Vec<Transition>> {
        #[derive(Deserialize)]
        struct Answer {
            #[serde(default)]
            transitions: Vec<Transition>,
        }
        let a: Answer = self.get(&format!("/rest/api/3/issue/{}/transitions", urlencode(key)))?;
        Ok(a.transitions)
    }

    /// `POST /rest/api/3/issue/{key}/transitions` with `{"transition": {"id": …}}`: move the
    /// issue. Jira answers 204 with no body.
    pub fn transition(&self, key: &str, id: &str) -> Result<()> {
        let url = self.url(&format!("/rest/api/3/issue/{}/transitions", urlencode(key)));
        let body = serde_json::json!({ "transition": { "id": id } });
        let mut resp = self.send("POST", &url, Some(&body))?;
        let status = resp.status().as_u16();
        if status >= 400 {
            let body = resp.body_mut().read_to_string().unwrap_or_default();
            return Err(HttpError { status, url, body }.into());
        }
        Ok(())
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url)
    }

    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = self.url(path);
        let resp = self.send("GET", &url, None)?;
        read_json(resp, &url)
    }

    /// A `POST` that only reads (`bulkfetch`) is still a `POST`, and is not retried.
    pub fn post<T: DeserializeOwned>(&self, path: &str, body: &serde_json::Value) -> Result<T> {
        let url = self.url(path);
        let resp = self.send("POST", &url, Some(body))?;
        read_json(resp, &url)
    }

    fn send(
        &self,
        method: &str,
        url: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<ureq::http::Response<ureq::Body>> {
        let first = self.send_once(method, url, body);
        let again = match &first {
            Ok(resp) => resp.status().is_server_error(),
            Err(_) => true,
        };
        if method != "GET" || !again {
            return first;
        }
        tracing::debug!(target: "murdock::http", "{method} {url}: retrying once");
        std::thread::sleep(RETRY_AFTER);
        self.send_once(method, url, body)
    }

    fn send_once(
        &self,
        method: &str,
        url: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<ureq::http::Response<ureq::Body>> {
        let start = Instant::now();
        let (auth, accept) = (("Authorization", self.authorization.as_str()), ("Accept", "application/json"));
        let sent = match (method, body) {
            ("GET", None) => self.agent.get(url).header(auth.0, auth.1).header(accept.0, accept.1).call(),
            ("POST", Some(b)) => {
                self.agent.post(url).header(auth.0, auth.1).header(accept.0, accept.1).send_json(b)
            }
            _ => unreachable!("{method} is not a request this client makes"),
        };
        match sent {
            Ok(resp) => {
                murdock_http::log(start, method, url, Some(resp.status().as_u16()));
                Ok(resp)
            }
            Err(e) => {
                murdock_http::log(start, method, url, None);
                Err(Transport::of("Jira", &e)).with_context(|| format!("{method} {url}"))
            }
        }
    }
}

/// `GET https://<site>/_edge/tenant_info`: the site's cloud id, which names it at the gateway.
/// It asks for no credentials, so it is a plain request rather than a `Client`'s.
pub fn cloud_id(site_url: &str) -> Result<String> {
    #[derive(Deserialize)]
    struct TenantInfo {
        #[serde(rename = "cloudId")]
        cloud_id: String,
    }
    let url = format!("{}/_edge/tenant_info", site_url.trim_end_matches('/'));
    let start = Instant::now();
    let resp = match agent().get(&url).header("Accept", "application/json").call() {
        Ok(resp) => resp,
        Err(e) => {
            murdock_http::log(start, "GET", &url, None);
            return Err(Transport::of("Jira", &e)).with_context(|| format!("GET {url}"));
        }
    };
    murdock_http::log(start, "GET", &url, Some(resp.status().as_u16()));
    let info: TenantInfo = read_json(resp, &url)?;
    Ok(info.cloud_id)
}

/// The gateway address for a site's cloud id.
pub fn gateway(cloud_id: &str) -> String {
    format!("{GATEWAY}/{cloud_id}")
}

fn read_json<T: DeserializeOwned>(mut resp: ureq::http::Response<ureq::Body>, url: &str) -> Result<T> {
    let status = resp.status().as_u16();
    if status >= 400 {
        let body = resp.body_mut().read_to_string().unwrap_or_default();
        return Err(HttpError { status, url: url.to_string(), body }.into());
    }
    resp.body_mut().read_json::<T>().with_context(|| format!("decoding {url}"))
}

// ── Jira's shapes ─────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Myself {
    pub account_id: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub email_address: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BulkFetch {
    #[serde(default)]
    pub issues: Vec<Issue>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Issue {
    pub key: String,
    #[serde(default)]
    pub fields: Fields,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Fields {
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub status: Option<Status>,
    #[serde(default)]
    pub issuetype: Option<Named>,
    #[serde(default)]
    pub assignee: Option<User>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub name: String,
    #[serde(default)]
    pub status_category: Option<StatusCategory>,
}

/// One move an issue's workflow allows: what the move is called (`Start progress`) and the
/// status it lands in (`In Progress`), which are often the same words and need not be.
#[derive(Debug, Clone, Deserialize)]
pub struct Transition {
    pub id: String,
    pub name: String,
    pub to: Status,
}

/// Every workflow's statuses fall into one of three categories, whatever a site calls them:
/// `new` (to do), `indeterminate` (in progress) and `done`.
#[derive(Debug, Clone, Deserialize)]
pub struct StatusCategory {
    pub key: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Named {
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    #[serde(default)]
    pub display_name: Option<String>,
}

fn agent() -> ureq::Agent {
    murdock_http::agent(CONNECT_WITHIN, ANSWER_WITHIN)
}

#[cfg(test)]
mod tests {
    use murdock_bitbucket::testing::{route, serve};

    use super::*;

    const BULK: &str = r#"{
        "expand": "schema,names",
        "issues": [{
            "id": "10002", "key": "PAY-34", "self": "https://x/rest/api/3/issue/10002",
            "fields": {
                "summary": "Sort the invoices",
                "status": { "name": "In Review", "statusCategory": { "id": 4, "key": "indeterminate", "colorName": "yellow", "name": "In Progress" } },
                "issuetype": { "name": "Story", "iconUrl": "https://x/story.svg" },
                "assignee": { "accountId": "abc", "displayName": "Astrid" },
                "priority": { "name": "Medium" }
            }
        }],
        "issueErrors": [{ "errorMessages": ["Issue does not exist or you do not have permission to see it."], "errors": {} }]
    }"#;

    #[test]
    fn bulk_fetch_asks_for_the_keys_and_fields_and_leaves_out_what_it_could_not_find() {
        let s = serve(|_| vec![route("POST", "/rest/api/3/issue/bulkfetch", 200, BULK)]);
        let c = Client::new(&s.base, "me@example.com", "tok");
        let got = c.bulk_fetch(&["PAY-34".into(), "UTF-8".into()], FIELDS).unwrap();
        assert_eq!(got.issues.len(), 1);
        let i = &got.issues[0];
        assert_eq!(i.key, "PAY-34");
        let status = i.fields.status.as_ref().unwrap();
        assert_eq!(status.name, "In Review");
        assert_eq!(status.status_category.as_ref().unwrap().key, "indeterminate");
        assert_eq!(i.fields.assignee.as_ref().unwrap().display_name.as_deref(), Some("Astrid"));

        let body = s.json("POST", "/rest/api/3/issue/bulkfetch");
        assert_eq!(body["issueIdsOrKeys"], serde_json::json!(["PAY-34", "UTF-8"]));
        assert_eq!(body["fields"], serde_json::json!(FIELDS));
        let auth = s.find("POST", "/rest/api/3/issue/bulkfetch").auth.unwrap();
        let basic = base64::engine::general_purpose::STANDARD.encode("me@example.com:tok");
        assert_eq!(auth, format!("Basic {basic}"));
    }

    #[test]
    fn an_error_says_what_jira_wrote() {
        let s = serve(|_| {
            vec![route(
                "GET",
                "/rest/api/3/myself",
                401,
                r#"{"errorMessages":["You are not authenticated."],"errors":{}}"#,
            )]
        });
        let e = Client::new(&s.base, "e", "t").myself().unwrap_err();
        let http = e.downcast_ref::<HttpError>().expect("typed");
        assert_eq!(http.status, 401);
        assert!(e.to_string().contains("You are not authenticated."), "{e}");
    }

    #[test]
    fn transitions_are_listed_and_one_is_taken() {
        let s = serve(|_| {
            vec![
                route(
                    "GET",
                    "/rest/api/3/issue/KAN-2/transitions",
                    200,
                    r#"{"expand":"transitions","transitions":[
                        {"id":"11","name":"To Do","to":{"name":"To Do","statusCategory":{"key":"new"}}},
                        {"id":"31","name":"Ship it","to":{"name":"Done","statusCategory":{"key":"done"}}}
                    ]}"#,
                ),
                route("POST", "/rest/api/3/issue/KAN-2/transitions", 204, ""),
            ]
        });
        let c = Client::new(&s.base, "e", "t");
        let ts = c.transitions("KAN-2").unwrap();
        assert_eq!(
            ts.iter().map(|t| (t.name.as_str(), t.to.name.as_str())).collect::<Vec<_>>(),
            [("To Do", "To Do"), ("Ship it", "Done")]
        );
        c.transition("KAN-2", "31").unwrap();
        assert_eq!(
            s.json("POST", "/rest/api/3/issue/KAN-2/transitions"),
            serde_json::json!({"transition": {"id": "31"}})
        );
    }

    #[test]
    fn the_cloud_id_is_read_without_credentials() {
        let s = serve(|_| vec![route("GET", "/_edge/tenant_info", 200, r#"{"cloudId":"c0ffee"}"#)]);
        assert_eq!(cloud_id(&s.base).unwrap(), "c0ffee");
        assert_eq!(s.find("GET", "/_edge/tenant_info").auth, None);
        assert_eq!(gateway("c0ffee"), "https://api.atlassian.com/ex/jira/c0ffee");
    }
}
