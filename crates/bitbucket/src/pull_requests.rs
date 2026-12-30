//! The endpoints the app asks under `/repositories/{workspace}/{repo_slug}/pullrequests`, as the host documents them —
//! <https://developer.atlassian.com/cloud/bitbucket/rest/api-group-pullrequests/>.
//!
//! Reviewers have no endpoint of their own: they are the `reviewers` list on the pull request,
//! rewritten whole through `update`. A comment is resolved by a call on it, not by a field.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::types::{Account, Branch, CommitRef, Content, Href, Repository};
use crate::{Answer, Client, HostText, MAX_PAGES, urlencode};

/// Bitbucket's pull request states, as the `state` field spells them.
pub const STATES: [&str; 4] = ["OPEN", "MERGED", "DECLINED", "SUPERSEDED"];

/// What a list is asked for. `fields` is Bitbucket's partial-response syntax: `+values.x` adds
/// a field the list leaves out (the list drops `participants`, probed 2026-09-18), `-values.x`
/// drops one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListQuery {
    /// Each `state=` repeats; none means the host's default, which is `OPEN`.
    pub states: Vec<String>,
    /// A BBQL filter, `source.branch.name="feat" OR source.branch.name="fix"`.
    pub q: Option<String>,
    /// `-updated_on` for newest first.
    pub sort: Option<String>,
    pub pagelen: u32,
    pub fields: Vec<String>,
    pub max_pages: usize,
}

impl Default for ListQuery {
    fn default() -> Self {
        Self {
            states: Vec::new(),
            q: None,
            sort: None,
            pagelen: 50,
            fields: Vec::new(),
            max_pages: MAX_PAGES,
        }
    }
}

impl ListQuery {
    /// The query string, `?` included, in a fixed order so a recorded request matches.
    pub fn query_string(&self) -> String {
        let mut parts: Vec<String> = self.states.iter().map(|s| format!("state={s}")).collect();
        if let Some(sort) = &self.sort {
            parts.push(format!("sort={}", urlencode(sort)));
        }
        parts.push(format!("pagelen={}", self.pagelen));
        if let Some(q) = &self.q {
            parts.push(format!("q={}", urlencode(q)));
        }
        if !self.fields.is_empty() {
            parts.push(format!("fields={}", urlencode(&self.fields.join(","))));
        }
        format!("?{}", parts.join("&"))
    }
}

/// `POST /pullrequests`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewPullRequest {
    pub title: HostText,
    pub description: HostText,
    pub source_branch: String,
    pub destination_branch: String,
    pub close_source_branch: bool,
    pub draft: bool,
    /// By uuid.
    pub reviewers: Vec<String>,
}

impl NewPullRequest {
    pub fn body(&self) -> serde_json::Value {
        let mut v = json!({
            "title": self.title,
            "description": self.description,
            "source": { "branch": { "name": self.source_branch } },
            "destination": { "branch": { "name": self.destination_branch } },
            "close_source_branch": self.close_source_branch,
            "draft": self.draft,
        });
        if !self.reviewers.is_empty() {
            v["reviewers"] = by_uuid(&self.reviewers);
        }
        v
    }
}

/// `PUT /pullrequests/{id}`: each `Some` is rewritten, each `None` left as it is. `reviewers`
/// is the whole list — the host replaces it, so removing one means sending the rest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullRequestUpdate {
    pub title: Option<HostText>,
    pub description: Option<HostText>,
    pub destination_branch: Option<String>,
    pub draft: Option<bool>,
    /// By uuid.
    pub reviewers: Option<Vec<String>>,
}

impl PullRequestUpdate {
    pub fn body(&self) -> serde_json::Value {
        let mut v = serde_json::Map::new();
        if let Some(t) = &self.title {
            v.insert("title".into(), json!(t));
        }
        if let Some(d) = &self.description {
            v.insert("description".into(), json!(d));
        }
        if let Some(b) = &self.destination_branch {
            v.insert("destination".into(), json!({ "branch": { "name": b } }));
        }
        if let Some(d) = self.draft {
            v.insert("draft".into(), json!(d));
        }
        if let Some(r) = &self.reviewers {
            v.insert("reviewers".into(), by_uuid(r));
        }
        serde_json::Value::Object(v)
    }
}

fn by_uuid(accounts: &[String]) -> serde_json::Value {
    accounts.iter().map(|uuid| json!({ "uuid": uuid })).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeStrategy {
    Squash,
    MergeCommit,
    FastForward,
    /// The host rebases the source onto the destination, then fast-forwards: one commit per
    /// commit, and patches the destination already holds (a stack's merged parent) dropped.
    RebaseFastForward,
}

/// `POST /pullrequests/{id}/merge`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merge {
    pub strategy: MergeStrategy,
    /// The host fills in its default when `None`.
    pub message: Option<HostText>,
    pub close_source_branch: bool,
}

impl Merge {
    pub fn body(&self) -> serde_json::Value {
        let mut body = json!({
            "merge_strategy": self.strategy,
            "close_source_branch": self.close_source_branch,
        });
        if let Some(m) = &self.message {
            body["message"] = json!(m);
        }
        body
    }
}

/// What a merge call came back with. Bitbucket answers 200 when it merged at once, and 202 with
/// a poll handle when it queued the merge.
#[derive(Debug, Clone)]
pub enum Merged {
    Done,
    /// `poll` is the `Location` header, a `merge/task-status/{task_id}` address, when the host
    /// sent one.
    Queued {
        poll: Option<String>,
    },
}

/// `GET /pullrequests/{id}/merge/task-status/{task_id}`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MergeTask {
    /// `PENDING`, then `SUCCESS` with the pull request, or `FAILED`.
    #[serde(default)]
    pub task_status: String,
    pub merge_result: Option<PullRequest>,
}

/// `POST /pullrequests/{id}/comments`. Bitbucket wants exactly one of `to` (new-side line) or
/// `from` (old-side line) in `inline`; `start_*` makes it a range ending at that line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewComment {
    pub raw: HostText,
    pub inline: Option<Inline>,
    pub parent: Option<u64>,
}

impl NewComment {
    pub fn body(&self) -> serde_json::Value {
        let mut v = json!({ "content": { "raw": self.raw } });
        if let Some(a) = &self.inline {
            let mut i = json!({ "path": a.path });
            match (a.to, a.from) {
                (Some(to), _) => {
                    i["to"] = json!(to);
                    if let Some(s) = a.start_to {
                        i["start_to"] = json!(s);
                    }
                }
                (None, Some(from)) => {
                    i["from"] = json!(from);
                    if let Some(s) = a.start_from {
                        i["start_from"] = json!(s);
                    }
                }
                (None, None) => {}
            }
            v["inline"] = i;
        }
        if let Some(p) = self.parent {
            v["parent"] = json!({ "id": p });
        }
        v
    }
}

// ── responses ───────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PullRequest {
    pub id: u64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// `OPEN`, `MERGED`, `DECLINED` or `SUPERSEDED`.
    #[serde(default)]
    pub state: String,
    pub author: Option<Account>,
    #[serde(default)]
    pub source: Endpoint,
    #[serde(default)]
    pub destination: Endpoint,
    pub merge_commit: Option<CommitRef>,
    /// Why it was declined, as it was typed.
    pub reason: Option<String>,
    /// Who merged or declined it.
    pub closed_by: Option<Account>,
    #[serde(default)]
    pub comment_count: u64,
    #[serde(default)]
    pub created_on: String,
    #[serde(default)]
    pub updated_on: String,
    #[serde(default)]
    pub draft: bool,
    /// Everyone who has acted on it or was assigned, with their verdict. The list leaves this
    /// out unless asked for with `fields=+values.participants`.
    #[serde(default)]
    pub participants: Vec<Participant>,
    /// The assigned set. A reviewer who has not acted yet may be here and not in
    /// `participants`.
    #[serde(default)]
    pub reviewers: Vec<Account>,
    pub links: Option<PullRequestLinks>,
    /// The host's own rendering of the title and description. Only the single-PR `GET` carries
    /// it (probed 2026-09-02: the list does not).
    pub rendered: Option<Rendered>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub branch: Option<Branch>,
    pub commit: Option<CommitRef>,
    pub repository: Option<Repository>,
}

impl Endpoint {
    pub fn branch_name(&self) -> &str {
        self.branch.as_ref().map(|b| b.name.as_str()).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Rendered {
    pub title: Option<Content>,
    pub description: Option<Content>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Participant {
    pub user: Option<Account>,
    /// `REVIEWER` or `PARTICIPANT`.
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub approved: bool,
    /// `approved`, `changes_requested`, or null: the one verdict a participant holds, where
    /// the `approved` flag is only the first of them.
    pub state: Option<String>,
    pub participated_on: Option<String>,
}

impl Participant {
    pub fn changes_requested(&self) -> bool {
        self.state.as_deref() == Some("changes_requested")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestLinks {
    pub html: Option<Href>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Comment {
    pub id: u64,
    pub content: Option<Content>,
    pub user: Option<Account>,
    #[serde(default)]
    pub created_on: String,
    #[serde(default)]
    pub deleted: bool,
    /// A comment that was created but not published — Bitbucket's own draft, which no API
    /// publishes.
    #[serde(default)]
    pub pending: bool,
    pub parent: Option<IdRef>,
    pub inline: Option<Inline>,
    /// Present on a thread's first comment once someone resolved it.
    pub resolution: Option<Resolution>,
}

impl Comment {
    pub fn resolved(&self) -> bool {
        self.resolution.is_some()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdRef {
    pub id: u64,
}

/// Where an inline comment sits: a file line on one side of the diff, or a range ending there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inline {
    pub path: String,
    pub to: Option<u32>,
    pub from: Option<u32>,
    pub start_to: Option<u32>,
    pub start_from: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolution {}

/// One commit build status: what Bitbucket Pipelines, or any CI posting through the statuses
/// API, publishes against the pull request's head commit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitStatus {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub name: String,
    /// `SUCCESSFUL`, `FAILED`, `INPROGRESS` or `STOPPED`.
    #[serde(default)]
    pub state: String,
    pub url: Option<String>,
    pub description: Option<String>,
    #[serde(default)]
    pub created_on: String,
    /// Empty while the run has not finished.
    #[serde(default)]
    pub updated_on: String,
    /// The one it was posted on: a pull request lists those of every commit it has.
    #[serde(default)]
    pub commit: Option<StatusCommit>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusCommit {
    #[serde(default)]
    pub hash: String,
}

// ── the endpoints ───────────────────────────────────────────────────────────────────────────

/// `/repositories/{workspace}/{repo_slug}/pullrequests` and everything under it.
pub struct PullRequests<'a> {
    client: &'a Client,
    base: String,
}

impl<'a> PullRequests<'a> {
    pub(crate) fn new(client: &'a Client, workspace: &str, slug: &str) -> Self {
        let base = format!("/repositories/{}/{}/pullrequests", urlencode(workspace), urlencode(slug));
        Self { client, base }
    }

    fn at(&self, id: u64, rest: &str) -> String {
        format!("{}/{id}{rest}", self.base)
    }

    /// `GET`: every pull request the query matches, across pages.
    pub fn list(&self, query: &ListQuery) -> Result<Vec<PullRequest>> {
        let url = self.client.url(&format!("{}{}", self.base, query.query_string()));
        self.client.paged(&url, query.max_pages)
    }

    /// `GET`: the first `max_pages` pages of what the query matches, however many more there are.
    pub fn first(&self, query: &ListQuery) -> Result<Vec<PullRequest>> {
        let url = self.client.url(&format!("{}{}", self.base, query.query_string()));
        self.client.first_pages(&url, query.max_pages)
    }

    pub fn get(&self, id: u64) -> Result<PullRequest> {
        self.client.get(&self.at(id, "?fields=%2Bsource.commit.date"))
    }

    pub fn create(&self, req: &NewPullRequest) -> Result<PullRequest> {
        self.client.post(&self.base, &req.body())
    }

    pub fn update(&self, id: u64, update: &PullRequestUpdate) -> Result<PullRequest> {
        self.client.put(&self.at(id, ""), &update.body())
    }

    /// `GET /{id}/statuses`: the build statuses of the head commit, which is what the host's
    /// own pull request page lists.
    pub fn statuses(&self, id: u64) -> Result<Vec<CommitStatus>> {
        self.client.paged(&self.client.url(&self.at(id, "/statuses?pagelen=50")), 20)
    }

    /// `GET /{id}/commits`: those it brings in, or brought in as it merged.
    pub fn commits(&self, id: u64) -> Result<Vec<CommitRef>> {
        self.client.paged(&self.client.url(&self.at(id, "/commits?pagelen=100&fields=next,values.hash")), 20)
    }

    pub fn approve(&self, id: u64) -> Result<Participant> {
        self.client.post(&self.at(id, "/approve"), &json!({}))
    }

    pub fn unapprove(&self, id: u64) -> Result<()> {
        self.client.delete(&self.at(id, "/approve"))
    }

    pub fn request_changes(&self, id: u64) -> Result<Participant> {
        self.client.post(&self.at(id, "/request-changes"), &json!({}))
    }

    pub fn unrequest_changes(&self, id: u64) -> Result<()> {
        self.client.delete(&self.at(id, "/request-changes"))
    }

    /// `message` comes back as `reason`. It is not in the published description of the API (tried 2026-12-30).
    pub fn decline(&self, id: u64, message: Option<&HostText>) -> Result<PullRequest> {
        let body = message.map_or_else(|| json!({}), |message| json!({ "message": message }));
        self.client.post(&self.at(id, "/decline"), &body)
    }

    /// `POST /{id}/merge`. 200 means it merged; 202 means the host queued the
    /// merge and `poll_merge` says when it is done.
    pub fn merge(&self, id: u64, req: &Merge) -> Result<Merged> {
        let Answer { status, location, .. } = self.client.post_raw(&self.at(id, "/merge"), &req.body())?;
        Ok(if status == 202 { Merged::Queued { poll: location } } else { Merged::Done })
    }

    /// `GET /{id}/merge/task-status/{task_id}`, by the address a queued merge answered with.
    pub fn poll_merge(&self, poll: &str) -> Result<MergeTask> {
        self.client.get(poll)
    }

    /// `GET /{id}/comments`: every comment, deleted ones flagged, oldest first.
    pub fn comments(&self, id: u64) -> Result<Vec<Comment>> {
        self.client.paged(&self.client.url(&self.at(id, "/comments?pagelen=100")), MAX_PAGES)
    }

    pub fn add_comment(&self, id: u64, req: &NewComment) -> Result<Comment> {
        self.client.post(&self.at(id, "/comments"), &req.body())
    }

    /// Answer an existing conversation. The parent identifies the thread; Bitbucket needs no
    /// second inline anchor on the reply.
    pub fn reply(&self, id: u64, parent: u64, raw: HostText) -> Result<Comment> {
        self.add_comment(id, &NewComment { raw, parent: Some(parent), ..Default::default() })
    }

    /// `PUT /{id}/comments/{comment_id}`: rewrite what it says.
    pub fn update_comment(&self, id: u64, comment: u64, raw: &HostText) -> Result<Comment> {
        self.client.put(&self.at(id, &format!("/comments/{comment}")), &json!({ "content": { "raw": raw } }))
    }

    pub fn delete_comment(&self, id: u64, comment: u64) -> Result<()> {
        self.client.delete(&self.at(id, &format!("/comments/{comment}")))
    }

    /// `POST /{id}/comments/{comment_id}/resolve`: close the thread the comment starts.
    pub fn resolve_comment(&self, id: u64, comment: u64) -> Result<()> {
        self.client
            .post::<serde_json::Value>(&self.at(id, &format!("/comments/{comment}/resolve")), &json!({}))?;
        Ok(())
    }

    /// `DELETE /{id}/comments/{comment_id}/resolve`: reopen it.
    pub fn reopen_comment(&self, id: u64, comment: u64) -> Result<()> {
        self.client.delete(&self.at(id, &format!("/comments/{comment}/resolve")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> HostText {
        HostText::take_out(text, |_| String::new())
    }

    #[test]
    fn a_list_query_spells_its_parts_in_a_fixed_order() {
        let q = ListQuery {
            states: vec!["OPEN".into(), "MERGED".into()],
            q: Some("source.branch.name=\"feat\"".into()),
            sort: Some("-updated_on".into()),
            pagelen: 20,
            fields: vec!["+values.participants".into()],
            max_pages: 1,
        };
        assert_eq!(
            q.query_string(),
            "?state=OPEN&state=MERGED&sort=-updated_on&pagelen=20&q=source.branch.name%3D%22feat%22&fields=%2Bvalues.participants"
        );
        assert_eq!(ListQuery::default().query_string(), "?pagelen=50");
    }

    #[test]
    fn a_comment_body_anchors_on_one_side_only() {
        let to = Inline { path: "src/a.rs".into(), to: Some(42), ..Inline::default() };
        let v = NewComment { raw: said("hi"), inline: Some(to), parent: None }.body();
        assert_eq!(v["content"]["raw"], "hi");
        assert_eq!(v["inline"]["path"], "src/a.rs");
        assert_eq!(v["inline"]["to"], 42);
        assert!(v["inline"].get("from").is_none());
        assert!(v.get("parent").is_none());

        let from = Inline { path: "src/a.rs".into(), from: Some(7), ..Inline::default() };
        let v = NewComment { raw: said("reply"), inline: Some(from), parent: Some(501) }.body();
        assert_eq!(v["inline"]["from"], 7);
        assert_eq!(v["parent"]["id"], 501);

        let ranged = Inline { path: "a.rs".into(), to: Some(9), start_to: Some(4), ..Inline::default() };
        let v = NewComment { raw: said("range"), inline: Some(ranged), parent: None }.body();
        assert_eq!((v["inline"]["to"].as_u64(), v["inline"]["start_to"].as_u64()), (Some(9), Some(4)));

        assert!(NewComment { raw: said("general"), ..NewComment::default() }.body().get("inline").is_none());
    }

    #[test]
    fn a_new_pull_request_sends_what_was_set() {
        let body = NewPullRequest {
            title: said("Add thing"),
            description: said("Why."),
            source_branch: "feature".into(),
            destination_branch: "main".into(),
            close_source_branch: true,
            draft: false,
            reviewers: vec!["{u-1}".into()],
        }
        .body();
        assert_eq!(body["source"]["branch"]["name"], "feature");
        assert_eq!(body["destination"]["branch"]["name"], "main");
        assert_eq!(body["title"], "Add thing");
        assert_eq!(body["description"], "Why.");
        assert_eq!(body["close_source_branch"], true);
        assert_eq!(body["draft"], false);
        assert_eq!(body["reviewers"], json!([{ "uuid": "{u-1}" }]));
    }

    #[test]
    fn an_update_rewrites_only_what_is_some_and_reviewers_whole() {
        let body =
            PullRequestUpdate { destination_branch: Some("parent".into()), ..Default::default() }.body();
        assert_eq!(body["destination"]["branch"]["name"], "parent");
        assert_eq!(body.as_object().unwrap().len(), 1);

        let body =
            PullRequestUpdate { reviewers: Some(Vec::new()), draft: Some(true), ..Default::default() }.body();
        assert_eq!(body["reviewers"], json!([]), "an empty list clears the reviewers");
        assert_eq!(body["draft"], true);
    }

    #[test]
    fn merge_bodies_match_the_documented_shapes() {
        let body = Merge { strategy: MergeStrategy::Squash, message: None, close_source_branch: true }.body();
        assert_eq!(body["merge_strategy"], "squash");
        assert_eq!(body["close_source_branch"], true);
        assert!(body.get("message").is_none());
        let body = Merge {
            strategy: MergeStrategy::MergeCommit,
            message: Some(said("msg")),
            close_source_branch: false,
        }
        .body();
        assert_eq!(body["merge_strategy"], "merge_commit");
        assert_eq!(body["message"], "msg");
        assert_eq!(
            Merge { strategy: MergeStrategy::FastForward, message: None, close_source_branch: false }.body()
                ["merge_strategy"],
            "fast_forward"
        );
    }
}
