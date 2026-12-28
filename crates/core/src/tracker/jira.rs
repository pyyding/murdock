//! Jira Cloud as an `IssueTracker`: the `murdock-jira` client, which speaks Jira's shapes, read
//! into Murdock's. What is here is what Murdock makes of an answer — that a status's category is
//! where the task stands, that a task's page is `<site>/browse/<key>` — and which of Jira's two
//! addresses the token is taken at.

use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use murdock_jira::{BULK_MAX, Client, FIELDS, HttpError};

use super::{Issue, IssueTracker, Stage, TrackerKind, Transition};
use crate::config::TrackerConfig;
use crate::forge::Tracker;

pub struct Jira {
    /// `https://acme.atlassian.net`, whatever form the config wrote it in.
    site: String,
    email: String,
    token: String,
    /// The address that took the token, once one has. A scoped token is taken only at the
    /// gateway and a classic one only at the site; which this is is learned on the first
    /// request and kept, so it costs one extra round trip a session at most.
    at: Mutex<Option<Arc<Client>>>,
}

/// `acme.atlassian.net`, `https://acme.atlassian.net/` or `https://acme.atlassian.net/browse/X-1`
/// all name the same site.
pub fn site_url(site: &str) -> Option<String> {
    let s = site.trim();
    let s = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")).unwrap_or(s);
    let host = s.split('/').next().unwrap_or_default().trim();
    (!host.is_empty()).then(|| format!("https://{host}"))
}

impl Jira {
    pub fn from_config(cfg: &TrackerConfig, email: Option<&str>) -> Result<Self> {
        let site =
            cfg.site.as_deref().and_then(site_url).context("jira: no site (e.g. acme.atlassian.net)")?;
        let email = cfg.email.as_deref().or(email).filter(|e| !e.trim().is_empty()).context(
            "jira: no account email — the connection has none, so the tracker needs its own `email`",
        )?;
        let token = cfg.token.as_deref().filter(|t| !t.trim().is_empty()).context("jira: no token")?;
        Ok(Self { site, email: email.into(), token: token.into(), at: Mutex::new(None) })
    }

    /// A tracker at one address and no other — a test server standing in for the site.
    pub fn at(base_url: &str, email: &str, token: &str) -> Self {
        let client = Client::new(base_url, email, token);
        Self {
            site: base_url.trim_end_matches('/').to_string(),
            email: email.into(),
            token: token.into(),
            at: Mutex::new(Some(Arc::new(client))),
        }
    }

    /// Run `call` against the address that takes the token: the one already learned, else the
    /// gateway and then the site, keeping whichever answered. Only a 401 moves on to the next —
    /// anything else is the answer, from an address that took the token.
    fn call<T>(&self, call: impl Fn(&Client) -> Result<T>) -> Result<T> {
        if let Some(c) = self.at.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            return call(&c);
        }
        let mut addresses = Vec::new();
        match murdock_jira::cloud_id(&self.site) {
            Ok(id) => addresses.push(murdock_jira::gateway(&id)),
            Err(e) => tracing::debug!(target: "murdock::tracker", "no cloud id for {}: {e:#}", self.site),
        }
        addresses.push(self.site.clone());
        let mut last = None;
        for base in addresses {
            let client = Client::new(&base, &self.email, &self.token);
            match call(&client) {
                Ok(v) => {
                    tracing::info!(target: "murdock::tracker", "jira: the token is taken at {base}");
                    *self.at.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(client));
                    return Ok(v);
                }
                Err(e) if e.downcast_ref::<HttpError>().is_some_and(|h| h.status == 401) => last = Some(e),
                Err(e) => return Err(e),
            }
        }
        Err(last.unwrap_or_else(|| anyhow::anyhow!("jira: no address answered")))
    }
}

fn stage(category: Option<&murdock_jira::StatusCategory>) -> Stage {
    match category.map(|c| c.key.as_str()) {
        Some("new") => Stage::Todo,
        Some("indeterminate") => Stage::Doing,
        Some("done") => Stage::Done,
        _ => Stage::Unknown,
    }
}

fn issue(site: &str, raw: murdock_jira::Issue) -> Issue {
    let f = raw.fields;
    let (status, stage) = match f.status {
        Some(s) => {
            let stage = stage(s.status_category.as_ref());
            (s.name, stage)
        }
        None => (String::new(), Stage::Unknown),
    };
    Issue {
        url: format!("{site}/browse/{}", raw.key),
        key: raw.key,
        summary: f.summary.unwrap_or_default(),
        status,
        stage,
        kind: f.issuetype.map(|t| t.name),
        assignee: f.assignee.and_then(|a| a.display_name),
    }
}

impl IssueTracker for Jira {
    fn kind(&self) -> TrackerKind {
        TrackerKind::Jira
    }

    fn links(&self) -> Tracker {
        Tracker { url: format!("{}/browse/{{key}}", self.site) }
    }

    fn issues(&self, keys: &[String]) -> Result<Vec<Issue>> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let mut got = Vec::new();
        for chunk in keys.chunks(BULK_MAX) {
            let answer = self.call(|c| c.bulk_fetch(chunk, FIELDS))?;
            got.extend(answer.issues.into_iter().map(|i| issue(&self.site, i)));
        }
        // Jira answers in its own order; the change named them in this one.
        Ok(keys
            .iter()
            .filter_map(|k| got.iter().position(|i| &i.key == k).map(|at| got.remove(at)))
            .collect())
    }

    fn whoami(&self) -> Result<String> {
        let me = self.call(|c| c.myself())?;
        Ok(me.display_name.or(me.email_address).unwrap_or(me.account_id))
    }

    fn transitions(&self, key: &str) -> Result<Vec<Transition>> {
        let raw = self.call(|c| c.transitions(key))?;
        Ok(raw
            .into_iter()
            .map(|t| Transition {
                stage: stage(t.to.status_category.as_ref()),
                id: t.id,
                name: t.name,
                to: t.to.name,
            })
            .collect())
    }

    fn transition(&self, key: &str, id: &str) -> Result<()> {
        self.call(|c| c.transition(key, id))
    }
}

#[cfg(test)]
mod tests {
    use murdock_bitbucket::testing::{route, serve};

    use super::*;

    #[test]
    fn a_site_is_a_host_however_it_was_written() {
        for s in
            ["acme.atlassian.net", "https://acme.atlassian.net/", "https://acme.atlassian.net/browse/X-1"]
        {
            assert_eq!(site_url(s).as_deref(), Some("https://acme.atlassian.net"), "{s}");
        }
        assert_eq!(site_url("  "), None);
    }

    #[test]
    fn issues_come_back_in_the_order_asked_with_where_they_stand() {
        let s = serve(|_| {
            vec![route(
                "POST",
                "/rest/api/3/issue/bulkfetch",
                200,
                r#"{"issues":[
                    {"id":"2","key":"WEB-2","fields":{"summary":"Second","status":{"name":"Done","statusCategory":{"key":"done"}},"issuetype":{"name":"Bug"}}},
                    {"id":"1","key":"WEB-1","fields":{"summary":"First","status":{"name":"In Review","statusCategory":{"key":"indeterminate"}},"assignee":{"displayName":"Astrid"}}}
                ],"issueErrors":[{"errorMessages":["Issue does not exist"]}]}"#,
            )]
        });
        let j = Jira::at(&s.base, "e", "t");
        let got = j.issues(&["WEB-1".into(), "UTF-8".into(), "WEB-2".into()]).unwrap();
        assert_eq!(got.iter().map(|i| i.key.as_str()).collect::<Vec<_>>(), ["WEB-1", "WEB-2"]);
        assert_eq!((got[0].status.as_str(), got[0].stage), ("In Review", Stage::Doing));
        assert_eq!(got[0].assignee.as_deref(), Some("Astrid"));
        assert_eq!(got[1].stage, Stage::Done);
        assert_eq!(got[1].kind.as_deref(), Some("Bug"));
        assert_eq!(got[1].url, format!("{}/browse/WEB-2", s.base));
        assert_eq!(j.links().url_for("WEB-9"), format!("{}/browse/WEB-9", s.base));
    }

    #[test]
    fn nothing_to_ask_is_no_request() {
        let s = serve(|_| Vec::new());
        assert!(Jira::at(&s.base, "e", "t").issues(&[]).unwrap().is_empty());
        assert!(s.seen.lock().unwrap().is_empty());
    }

    #[test]
    fn the_email_is_the_connections_unless_the_tracker_names_its_own() {
        let cfg = |email: Option<&str>| TrackerConfig {
            provider: TrackerKind::Jira,
            site: Some("acme.atlassian.net".into()),
            email: email.map(Into::into),
            token: Some("t".into()),
        };
        assert_eq!(Jira::from_config(&cfg(None), Some("conn@x")).unwrap().email, "conn@x");
        assert_eq!(Jira::from_config(&cfg(Some("own@x")), Some("conn@x")).unwrap().email, "own@x");
        assert!(Jira::from_config(&cfg(None), None).is_err());
        let no_site = TrackerConfig { site: None, ..cfg(None) };
        assert!(Jira::from_config(&no_site, Some("e")).is_err());
    }
}
