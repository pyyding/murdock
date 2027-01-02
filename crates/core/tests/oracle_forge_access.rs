//! Law: an action is off in a repository only when it is certain there, with the reason: the host said
//! the token's scopes and the action's is not among them, or said the account's role there and it is
//! too low, or refused the action there within the hour and has not carried it out there since. A
//! refused merge counts only where the host spoke of the token: any other is about the branch, or nobody knows.
//!
//! Source: `docs/permissions.md`, "Disabled only when certain, always with the reason"; the lapse and the
//! merge, 2026-12-18. What the hosts answer: `docs/permissions.md`, "A refused merge".
//! Domain: one connection of each kind; three repositories; every action, in a repository or with none;
//! minutes to hours between; a
//! Bitbucket token of any scopes, said by a header, by a refusal or not yet; a role per repository, said
//! or not yet; answers that did it, refused it (naming what is missing or not), rejected the token
//! or that one write; a refused merge in each host's own words for a token and for a branch, read by its real
//! adapter, or in words no host documents; answers that were a rate limit, a 404 or lost; a new token saved, `auth forget`, and the process starting
//! again. Held apart: two processes learning at the same moment, a scope in its old spelling, a
//! repository written in another case.
//! Reference: `Model`, written from the page: its table of needs and its three reasons. It knows
//! nothing of what is kept or in which order it is looked at: where two reasons hold, either will do.
//! Production path: `expiry::through_as`, as `Cached::host` calls it, and `Report::keep`, as
//! `Cached::warm` does; read by `access::status` and `blocked` (the buttons) and `matrix` (Settings,
//! the command line).
//! Prove it rejects: `an_answer_that_is_not_certain_or_not_said_would_fail`.

mod oracle;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};

use murdock_bitbucket::testing::{route, serve};
use murdock_core::config::RepoRef;
use murdock_core::forge::access::{self, Action, Missing, Outcome, Report, Role, Status};
use murdock_core::forge::bitbucket::Bitbucket;
use murdock_core::forge::{ErrorKind, Forge, MergeRequest, ProviderKind, expiry, github, gitlab};
use proptest::prelude::*;
use serde::{Deserialize, Serialize};

const REPOS: [&str; 3] = ["acme/app", "acme/api", "other/app"];
/// Minutes.
const HOUR: u64 = 60;
const SCOPES: [&str; 9] = [
    "read:pullrequest:bitbucket",
    "write:pullrequest:bitbucket",
    "read:user:bitbucket",
    "read:repository:bitbucket",
    "read:workspace:bitbucket",
    "read:pipeline:bitbucket",
    "write:pipeline:bitbucket",
    "write:repository:bitbucket",
    "admin:repository:bitbucket",
];

// ---- a week ----

#[derive(Debug, Clone, Serialize, Deserialize)]
enum Answer {
    Done,
    /// A refusal. `names` what the token lacks, `grants` lists the token's scopes. Of the answers a host
    /// has to a merge, `grants` picks one.
    Refused {
        names: bool,
        grants: bool,
    },
    Rejected,
    /// A 401 to a write, with the token still good: about that one write, so nothing is learnt.
    NotThisOne,
    RateLimit,
    NotFound,
    Lost,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
enum Step {
    /// An action, in a repository or with none.
    Call(Action, Option<usize>, Answer),
    /// A repository is opened: the host may say the scopes, the role there, and answer for the
    /// merge rules. Bitbucket alone does.
    Warm { repo: usize, scopes: bool, role: bool, rules: Option<bool> },
    /// Saved in Settings, with a token of other scopes.
    Save(BTreeSet<String>),
    /// `auth forget CONNECTION`.
    Forget,
    /// Another process, so many minutes later.
    Restart(u64),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Week {
    kind: ProviderKind,
    scopes: BTreeSet<String>,
    roles: [Role; 3],
    steps: Vec<Step>,
}

fn token() -> impl Strategy<Value = BTreeSet<String>> {
    prop::sample::subsequence(SCOPES.to_vec(), 1..=SCOPES.len())
        .prop_map(|s| s.into_iter().map(str::to_string).collect())
}

fn action() -> impl Strategy<Value = Action> {
    let all: Vec<Action> = Action::all().collect();
    // Few actions come back often enough to meet their own refusal in another repository.
    prop_oneof![
        3 => prop::sample::select(vec![Action::Merge, Action::Approve, Action::RepoRules]),
        2 => prop::sample::select(all),
    ]
}

fn step() -> impl Strategy<Value = Step> {
    let place = prop_oneof![6 => (0..REPOS.len()).prop_map(Some), 1 => Just(None)];
    let answer = prop_oneof![
        6 => Just(Answer::Done),
        8 => (any::<bool>(), any::<bool>()).prop_map(|(names, grants)| Answer::Refused { names, grants }),
        1 => Just(Answer::Rejected),
        1 => Just(Answer::NotThisOne),
        1 => Just(Answer::RateLimit),
        2 => Just(Answer::NotFound),
        2 => Just(Answer::Lost),
    ];
    let later = prop::sample::select(vec![0, 1, 20, HOUR - 1, HOUR, HOUR + 1, 10 * HOUR]);
    prop_oneof![
        24 => (action(), place, answer).prop_map(|(a, at, says)| Step::Call(a, at, says)),
        5 => (0..REPOS.len(), any::<bool>(), any::<bool>(), any::<Option<bool>>())
            .prop_map(|(repo, scopes, role, rules)| Step::Warm { repo, scopes, role, rules }),
        3 => token().prop_map(Step::Save),
        1 => Just(Step::Forget),
        3 => later.prop_map(Step::Restart),
    ]
}

fn week() -> impl Strategy<Value = Week> {
    let role = || prop::sample::select(vec![Role::Read, Role::Write, Role::Admin]);
    (
        prop::sample::select(vec![ProviderKind::Bitbucket, ProviderKind::GitHub, ProviderKind::GitLab]),
        token(),
        [role(), role(), role()],
        prop::collection::vec(step(), 1..16),
    )
        .prop_map(|(kind, scopes, roles, steps)| Week { kind, scopes, roles, steps })
}

// ---- the reference ----

/// The page's table: the scope Bitbucket wants for an action, and the role.
fn needs(a: Action) -> (&'static str, Role) {
    use Action::*;
    match a {
        ReadPrs | Builds | MergeChecks => ("read:pullrequest", Role::Read),
        Account => ("read:user", Role::Read),
        Repositories => ("read:repository", Role::Read),
        Members => ("read:workspace", Role::Read),
        Approve | RequestChanges | Comment | EditText | Reviewers | Draft | CreatePr | Retarget | Decline => {
            ("write:pullrequest", Role::Read)
        }
        Merge | Stacks => ("write:pullrequest", Role::Write),
        StartCi => ("write:pipeline", Role::Write),
        CiLogs => ("read:pipeline", Role::Read),
        RepoRules => ("admin:repository", Role::Admin),
        BuildStatus | Downloads => ("write:repository", Role::Write),
        // GitHub's own: no scope of Bitbucket's.
        Pictures => ("", Role::Write),
    }
}

/// Whether a token of these scopes has `need`, a scope that implies another counting as it.
fn has(scopes: &BTreeSet<String>, need: &str) -> bool {
    if need.is_empty() {
        return true;
    }
    let of = |s: &str| {
        let (level, what) = s.trim_end_matches(":bitbucket").split_once(':').unwrap();
        (["read", "write", "admin"].iter().position(|l| *l == level).unwrap(), what.to_string())
    };
    let (level, what) = of(need);
    scopes
        .iter()
        .map(|s| of(s))
        .any(|(l, w)| (w == what && l >= level) || (need == "read:repository" && w == "pullrequest"))
}

#[derive(Debug, Clone, PartialEq)]
enum Why {
    Scope(&'static str),
    Role(Role),
    /// What the host named as needed, its words, and the repository it was about.
    Refused(Vec<String>, String, Option<&'static str>),
}

/// What was said of an action in a repository, and at which minute.
type Refusals = BTreeMap<(Action, Option<&'static str>), (Vec<String>, String, u64)>;

#[derive(Debug, Clone)]
struct Model {
    kind: ProviderKind,
    token: BTreeSet<String>,
    roles: [Role; 3],
    /// What the host has said.
    said: Option<BTreeSet<String>>,
    roles_said: BTreeSet<usize>,
    refused: Refusals,
    /// Minutes since the week began.
    now: u64,
    /// Refused somewhere where that still stands, or pressed while it was off and not done since: what marks
    /// the connection.
    marked: BTreeSet<Action>,
    /// The token was rejected; the host asked for a pause. Either way nothing is asked.
    rejected: bool,
    paused: bool,
}

impl Model {
    fn new(w: &Week) -> Self {
        Model {
            kind: w.kind,
            token: w.scopes.clone(),
            roles: w.roles,
            said: None,
            roles_said: BTreeSet::new(),
            refused: Refusals::new(),
            now: 0,
            marked: BTreeSet::new(),
            rejected: false,
            paused: false,
        }
    }

    fn asks(&self) -> bool {
        !self.rejected && !self.paused
    }

    fn done(&mut self, a: Action, at: Option<&'static str>) {
        // Done once, the token as a whole is not refused it.
        self.refused.remove(&(a, None));
        self.refused.remove(&(a, at));
        if !self.refused.keys().any(|(refused, _)| *refused == a) {
            self.marked.remove(&a);
        }
    }

    fn refuse(&mut self, a: Action, at: Option<&'static str>, names: bool, grants: bool) {
        if lands(a) && !names {
            return;
        }
        let said = (required(self.kind, a, names, grants), words(self.kind, a, names, grants), self.now);
        self.refused.insert((a, at), said);
        self.marked.insert(a);
        if grants && self.kind == ProviderKind::Bitbucket {
            self.said = Some(self.token.clone());
        }
    }

    fn forget(&mut self) {
        self.said = None;
        self.roles_said.clear();
        self.refused.clear();
        self.marked.clear();
    }

    /// A refusal holds an hour. The marker goes with the last one, unless the host said another reason.
    fn wait(&mut self, minutes: u64) {
        self.now += minutes;
        let old: Vec<_> =
            self.refused.iter().filter(|(_, (_, _, at))| self.now - at >= HOUR).map(|(k, _)| *k).collect();
        for (a, at) in old {
            self.refused.remove(&(a, at));
            let mut repos = (0..REPOS.len()).map(Some).chain([None]);
            let off = repos.any(|r| self.off(a, r).iter().any(|w| !matches!(w, Why::Refused(..))));
            if !off && !self.refused.keys().any(|(refused, _)| *refused == a) {
                self.marked.remove(&a);
            }
        }
    }

    fn step(&mut self, s: &Step) {
        match s {
            Step::Call(a, at, says) if self.asks() => {
                let at = at.map(|i| REPOS[i]);
                match says {
                    Answer::Done => self.done(*a, at),
                    // Everything rests on reading pull requests: refused that, the token is of no use.
                    Answer::Refused { .. } if *a == Action::ReadPrs => self.rejected = true,
                    Answer::Refused { names, grants } => self.refuse(*a, at, *names, *grants),
                    Answer::Rejected => self.rejected = true,
                    Answer::RateLimit => self.paused = self.kind == ProviderKind::Bitbucket,
                    Answer::NotThisOne | Answer::NotFound | Answer::Lost => {}
                }
            }
            Step::Call(..) => {}
            Step::Warm { .. } if self.kind != ProviderKind::Bitbucket => {}
            Step::Warm { repo, scopes, role, rules } => {
                if *scopes {
                    self.said = Some(self.token.clone());
                }
                if *role {
                    self.roles_said.insert(*repo);
                }
                match rules {
                    Some(true) => self.done(Action::RepoRules, Some(REPOS[*repo])),
                    Some(false) => self.refuse(Action::RepoRules, Some(REPOS[*repo]), true, true),
                    None => {}
                }
            }
            Step::Save(scopes) => {
                self.token = scopes.clone();
                self.rejected = false;
                self.forget();
            }
            Step::Forget => self.forget(),
            // Only the pause is the process's own.
            Step::Restart(minutes) => {
                self.paused = false;
                self.wait(*minutes);
            }
        }
    }

    /// Every reason `a` is certain not to work in `repo`. None: it stays live.
    fn off(&self, a: Action, repo: Option<usize>) -> Vec<Why> {
        let (scope, role) = needs(a);
        let mut why = Vec::new();
        if self.said.as_ref().is_some_and(|s| !has(s, scope)) {
            why.push(Why::Scope(scope));
        }
        if let Some(r) = repo
            && self.roles_said.contains(&r)
            && self.roles[r] < role
        {
            why.push(Why::Role(self.roles[r]));
        }
        let at = repo.map(|r| REPOS[r]);
        for place in BTreeSet::from([None, at]) {
            if let Some((required, said, _)) = self.refused.get(&(a, place)) {
                why.push(Why::Refused(required.clone(), said.clone(), place));
            }
        }
        why
    }
}

/// Whether `status` is right where `certain` are the reasons.
fn agrees(certain: &[Why], status: &Status) -> bool {
    let said = match status {
        Status::Missing(m) => m,
        _ => return certain.is_empty(),
    };
    certain.iter().any(|w| match (w, said) {
        (Why::Scope(s), Missing::Scope(m)) => m.trim_end_matches(":bitbucket") == *s,
        (Why::Role(r), Missing::Role { has, .. }) => has == r,
        (Why::Refused(required, words, at), Missing::Refused(r)) => {
            r.required == *required && r.said == *words && r.repo.as_deref() == *at
        }
        _ => false,
    })
}

// ---- the host ----

fn lands(a: Action) -> bool {
    matches!(a, Action::Merge | Action::Stacks)
}

/// What a host answers a merge it refuses: its status and body. With `names` it speaks of the token.
fn refused_merge(
    kind: ProviderKind,
    names: bool,
    other: bool,
    granted: &[String],
) -> (u16, serde_json::Value) {
    use serde_json::json;
    match (kind, names) {
        (ProviderKind::GitHub, true) => (403, json!({"message": words(kind, Action::Merge, true, other)})),
        (ProviderKind::GitHub, false) if other => {
            let said = "You're not authorized to push to this branch. Visit \
                        https://docs.github.com/articles/about-protected-branches/ for more information.";
            (405, json!({"message": said}))
        }
        (ProviderKind::GitLab, true) if other => {
            let said = "The request requires higher privileges than provided by the access token.";
            (403, json!({"error": "insufficient_scope", "error_description": said, "scope": "api"}))
        }
        (ProviderKind::GitLab, true) => {
            let said = words(kind, Action::Merge, true, other);
            let said = said.split_once(": ").unwrap().1;
            (403, json!({"error": "insufficient_granular_scope", "error_description": said}))
        }
        (ProviderKind::GitLab, false) if other => (401, json!({"message": "401 Unauthorized"})),
        (ProviderKind::Bitbucket, true) => {
            let detail = json!({"required": required(kind, Action::Merge, true, other), "granted": granted});
            let said = words(kind, Action::Merge, true, other);
            (403, json!({"type": "error", "error": {"message": said, "detail": detail}}))
        }
        // The status is not documented, so it may be either.
        (ProviderKind::Bitbucket, false) => {
            let said = "newstatus: Merging a pull request requires write access to the destination branch.";
            (if other { 400 } else { 403 }, json!({"type": "error", "error": {"message": said}}))
        }
        _ => (403, json!({"message": "words nobody documents"})),
    }
}

/// The error the host's real adapter makes of that answer to a merge.
fn through_the_adapter(kind: ProviderKind, status: u16, body: &serde_json::Value) -> anyhow::Error {
    let server = serve(|_| {
        vec![
            route(
                "GET",
                "/user",
                200,
                r#"{"username":"a","login":"a","id":1,"uuid":"a","display_name":"a"}"#,
            ),
            route("GET", "/repos/w/r/pulls/7", 200, "{}"),
            route("PUT", "/repos/w/r/pulls/7/merge", status, body.to_string()),
            route("PUT", "/projects/w%2Fr/merge_requests/7/merge", status, body.to_string()),
            route("POST", "/repositories/w/r/pullrequests/7/merge", status, body.to_string()),
        ]
    });
    let (base, repo) =
        (&server.base, RepoRef { provider: Some(kind), workspace: "w".into(), repo: "r".into() });
    let forge: Box<dyn Forge> = match kind {
        ProviderKind::GitHub => Box::new(github::GitHub::with_base_url(base, base, repo, "test")),
        ProviderKind::GitLab => Box::new(gitlab::GitLab::with_base_url(base, base, repo, "test")),
        _ => Box::new(Bitbucket::with_base_url(base, repo, "a@example.com", "test")),
    };
    forge.merge(7, &MergeRequest::default()).unwrap_err()
}

/// What a refusal of `a` names as missing.
fn required(kind: ProviderKind, a: Action, names: bool, other: bool) -> Vec<String> {
    match kind {
        _ if !names => vec![],
        ProviderKind::Bitbucket => vec![needs(a).0.to_string()],
        ProviderKind::GitLab if lands(a) && other => vec!["api".into()],
        ProviderKind::GitLab if lands(a) => vec!["Merge Request: Merge".into()],
        ProviderKind::GitLab => vec![format!("Thing: {a:?}")],
        _ => vec![],
    }
}

/// The words kept with a refusal.
fn words(kind: ProviderKind, a: Action, names: bool, other: bool) -> String {
    let token = if other { "integration" } else { "personal access token" };
    match (kind, required(kind, a, names, other).first()) {
        (ProviderKind::GitLab, Some(p)) if p == "api" => {
            "insufficient_scope: The request requires higher privileges than provided by the access token."
                .into()
        }
        (ProviderKind::GitLab, Some(p)) => {
            format!(
                "insufficient_granular_scope: Access denied: This operation requires a fine-grained personal \
                 access token with the following project permissions: [{p}]."
            )
        }
        (ProviderKind::Bitbucket, Some(_)) => {
            "Your credentials lack one or more required privilege scopes.".into()
        }
        (ProviderKind::GitHub, _) if names => format!("Resource not accessible by {token}"),
        _ => format!("no {a:?}"),
    }
}

fn refuse(kind: ProviderKind, status: u16, message: String) -> anyhow::Error {
    match kind {
        ProviderKind::GitHub => github::HttpError { status, message }.into(),
        ProviderKind::GitLab => gitlab::HttpError { status, message }.into(),
        _ => murdock_bitbucket::HttpError { status, url: String::new(), body: message }.into(),
    }
}

fn answer(m: &Model, a: Action, says: &Answer) -> anyhow::Result<()> {
    let kind = m.kind;
    Err(match says {
        Answer::Done => return Ok(()),
        Answer::Refused { names, grants } if lands(a) => {
            let granted = if *grants { m.token.iter().cloned().collect() } else { vec![] };
            let (status, body) = refused_merge(kind, *names, *grants, &granted);
            through_the_adapter(kind, status, &body)
        }
        Answer::Refused { names, grants } if kind == ProviderKind::Bitbucket => {
            let granted = if *grants { m.token.iter().cloned().collect() } else { vec![] };
            let body = serde_json::json!({"error": {"message": words(kind, a, *names, *grants),
                "detail": {"required": required(kind, a, *names, *grants), "granted": granted}}});
            refuse(kind, 403, body.to_string())
        }
        Answer::Refused { names, grants } => refuse(kind, 403, words(kind, a, *names, *grants)),
        Answer::Rejected => refuse(kind, 401, "Unauthorized".into()),
        Answer::NotThisOne => murdock_http::ActionRefused("not yours to approve".into()).into(),
        Answer::RateLimit => match kind {
            ProviderKind::Bitbucket => {
                murdock_bitbucket::RateLimited { url: String::new(), retry_after: Some(3600) }.into()
            }
            ProviderKind::GitHub => refuse(kind, 403, "API rate limit exceeded".into()),
            _ => refuse(kind, 429, "Retry later".into()),
        },
        Answer::NotFound => refuse(kind, 404, "no".into()),
        Answer::Lost => anyhow::anyhow!("connection reset"),
    })
}

/// Carry `s` out as the app does. `m` is the model before it.
fn act(id: &str, m: &Model, s: &Step) -> Result<(), String> {
    match s {
        Step::Call(a, at, says) => {
            let mut asked = false;
            let out = expiry::through_as(Some(id), at.map(|i| REPOS[i]), Some(*a), || {
                asked = true;
                answer(m, *a, says)
            });
            if let (Err(e), true, Answer::Refused { names: false, .. }) = (&out, asked && lands(*a), says)
                && (ErrorKind::of(e).is_credentials() || !ErrorKind::refused(e))
            {
                return Err(format!("a refused merge reads as a matter of the token: {e:#}"));
            }
            if asked != m.asks() {
                return Err(format!("asked the host: {asked}, the law says {}", m.asks()));
            }
        }
        Step::Warm { .. } if m.kind != ProviderKind::Bitbucket => {}
        Step::Warm { repo, scopes, role, rules } => {
            let at = REPOS[*repo].to_string();
            let says = |ok| if ok { Answer::Done } else { Answer::Refused { names: true, grants: true } };
            let rules =
                rules.and_then(|ok| Outcome::of(&answer(m, Action::RepoRules, &says(ok)), Action::RepoRules));
            Report {
                scopes: scopes.then(|| m.token.iter().cloned().collect()),
                role: role.then(|| (at.clone(), m.roles[*repo])),
                outcomes: rules.into_iter().map(|o| (Action::RepoRules, o)).collect(),
            }
            .keep(id, Some(&at));
        }
        Step::Save(_) => {
            expiry::clear(id);
            access::forget(id);
        }
        Step::Forget => {
            access::forget(id);
        }
        Step::Restart(_) => unreachable!("the week goes on in another process"),
    }
    Ok(())
}

/// Everything that can be read about the connection is what the law says.
fn judge(id: &str, m: &Model) -> Result<(), String> {
    for a in Action::all() {
        for repo in [None, Some(0), Some(1), Some(2)] {
            let (certain, at) = (m.off(a, repo), repo.map(|r| REPOS[r]));
            let status = access::status(m.kind, id, at, a);
            if !agrees(&certain, &status) {
                return Err(format!("{a:?} in {at:?} is {status:?}, the law says {certain:?}"));
            }
            let tip = access::blocked(m.kind, id, at, a);
            if tip.is_some() == certain.is_empty() {
                return Err(format!("the button of {a:?} in {at:?} says {tip:?}, the law {certain:?}"));
            }
        }
    }
    // Settings and the command line: every refusal is listed with its repository, and once.
    let mut listed: Vec<_> = access::matrix(m.kind, id, None)
        .into_iter()
        .filter_map(|(a, s)| match s {
            Status::Missing(Missing::Refused(r)) => Some((a, r.repo, r.said)),
            _ => None,
        })
        .collect();
    let said = |a: Action| m.said.as_ref().is_some_and(|s| !has(s, needs(a).0));
    let mut kept: Vec<_> = (m.refused.iter())
        // What the token has no scope for is listed as that, once; what a kind has not, not at all.
        .filter(|((a, _), _)| a.applies(m.kind) && (!said(*a) || m.refused.contains_key(&(*a, None))))
        .map(|((a, at), (_, said, _))| (*a, at.map(str::to_string), said.clone()))
        .collect();
    listed.sort();
    kept.sort();
    if listed != kept {
        return Err(format!("listed {listed:?}, the law says {kept:?}"));
    }
    if access::wanting().contains(&id.to_string()) == m.marked.is_empty() {
        return Err(format!("the connection's mark, where the law says {:?}", m.marked));
    }
    Ok(())
}

// ---- running it ----

const TEST: &str = "an_action_is_off_only_where_it_is_certain";
const HOME: &str = "ORACLE_ACCESS_HOME";
const REST: &str = "ORACLE_ACCESS_REST";

/// What is kept is said to be so much older, as the clock cannot be moved on.
fn age(id: &str, minutes: u64) {
    let file = murdock_core::brand::hosts_said_dir().unwrap().join("access.json");
    let Ok(text) = std::fs::read(&file) else { return };
    let mut all: serde_json::Value = serde_json::from_slice(&text).unwrap();
    for r in all.pointer_mut(&format!("/{id}/refusals")).and_then(|r| r.as_array_mut()).into_iter().flatten()
    {
        r["at"] = (r["at"].as_u64().unwrap() - minutes * 60).into();
    }
    std::fs::write(&file, all.to_string()).unwrap();
}

/// The week from step `from`, up to where the process starts again; another one goes on from there
/// with nothing but the file.
fn live(id: &str, w: &Week, from: usize) -> Result<(), String> {
    let mut m = Model::new(w);
    w.steps[..from].iter().for_each(|s| m.step(s));
    judge(id, &m).map_err(|e| format!("as step {from} begins: {e}"))?;
    for (i, s) in w.steps.iter().enumerate().skip(from) {
        if let Step::Restart(minutes) = s {
            age(id, *minutes);
            let rest = serde_json::to_string(&(id, w, i + 1)).unwrap();
            let out = std::process::Command::new(murdock_core::brand::program().unwrap())
                .env(REST, rest)
                .args(["--exact", TEST, "--nocapture"])
                .output()
                .unwrap();
            return match out.status.success() {
                true => Ok(()),
                false => Err(format!(
                    "in the next process: {}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                )),
            };
        }
        act(id, &m, s)
            .and_then(|()| {
                m.step(s);
                judge(id, &m)
            })
            .map_err(|e| format!("step {i}, {s:?}: {e}"))?;
    }
    Ok(())
}

// What a token may do and whether it is rejected are kept on disk. Give this test its own home.
#[test]
fn an_action_is_off_only_where_it_is_certain() {
    if let Ok(rest) = std::env::var(REST) {
        assert_eq!(std::env::var_os(HOME), std::env::var_os("HOME"));
        let (id, w, from): (String, Week, usize) = serde_json::from_str(&rest).unwrap();
        if let Err(e) = live(&id, &w, from) {
            panic!("{e}");
        }
        return;
    }
    if std::env::var_os(HOME).is_none() {
        let home = tempfile::tempdir().unwrap();
        let status = std::process::Command::new(murdock_core::brand::program().unwrap())
            .env("HOME", home.path())
            .env(HOME, home.path())
            .args(["--exact", TEST])
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    static CASE: AtomicU64 = AtomicU64::new(0);
    proptest!(oracle::config(), |(w in week())| {
        let id = format!("case-{}", CASE.fetch_add(1, Ordering::Relaxed));
        let judged = live(&id, &w, 0);
        expiry::clear(&id);
        access::forget(&id);
        prop_assert!(judged.is_ok(), "{}", judged.unwrap_err());
    });
}

#[test]
fn an_answer_that_is_not_certain_or_not_said_would_fail() {
    let mut m = Model::new(&Week {
        kind: ProviderKind::Bitbucket,
        scopes: BTreeSet::from(["read:pullrequest:bitbucket".to_string()]),
        roles: [Role::Read, Role::Read, Role::Admin],
        steps: vec![],
    });
    let no = |at: usize, required: &[&str], said: &str| {
        Status::Missing(Missing::Refused(access::Refusal {
            action: Action::Merge,
            repo: Some(REPOS[at].into()),
            required: required.iter().map(|s| s.to_string()).collect(),
            said: said.into(),
            at: 0,
        }))
    };
    let refused = no(0, &["write:pullrequest"], &words(m.kind, Action::Merge, true, false));
    let refuse = Step::Call(Action::Merge, Some(0), Answer::Refused { names: true, grants: false });
    m.step(&refuse);
    assert!(agrees(&m.off(Action::Merge, Some(0)), &refused));
    assert!(!agrees(&m.off(Action::Merge, Some(0)), &Status::Untried), "a refusal left out");
    assert!(!agrees(&m.off(Action::Merge, Some(0)), &no(0, &[], "other words")), "another reason");
    assert!(!agrees(&m.off(Action::Merge, Some(1)), &refused), "off where it was not refused");

    let elsewhere = no(1, &["write:pullrequest"], &words(m.kind, Action::Merge, true, false));
    assert!(!agrees(&m.off(Action::Merge, Some(0)), &elsewhere), "the reason of another repository");

    let role = Status::Missing(Missing::Role { repo: REPOS[1].into(), has: Role::Read, needs: Role::Write });
    assert!(!agrees(&m.off(Action::Merge, Some(1)), &role), "a role nobody said");
    m.step(&Step::Warm { repo: 1, scopes: false, role: true, rules: None });
    assert!(agrees(&m.off(Action::Merge, Some(1)), &role));

    let scope = Status::Missing(Missing::Scope("write:pullrequest:bitbucket".into()));
    assert!(!agrees(&m.off(Action::Merge, Some(2)), &scope), "scopes nobody said");
    m.step(&Step::Warm { repo: 1, scopes: true, role: false, rules: None });
    assert!(agrees(&m.off(Action::Merge, Some(2)), &scope));
    m.step(&Step::Save(m.token.clone()));
    assert!(!agrees(&m.off(Action::Merge, Some(0)), &refused), "kept after a new token");

    let branch = Step::Call(Action::Merge, Some(0), Answer::Refused { names: false, grants: false });
    m.step(&branch);
    assert!(m.off(Action::Merge, Some(0)).is_empty(), "a branch's refusal switched the repository off");

    m.step(&refuse);
    m.step(&Step::Restart(HOUR - 1));
    assert!(agrees(&m.off(Action::Merge, Some(0)), &refused));
    m.step(&Step::Restart(1));
    assert!(m.off(Action::Merge, Some(0)).is_empty() && m.marked.is_empty(), "off for good");
}
