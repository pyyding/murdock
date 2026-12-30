//! Law: the host is asked to merge by itself only what a person agreed to: an open pull request
//! that is no draft, at the commit that was read, into the branch that was read, a way that branch
//! takes, while the only thing in the way is a required build still running, nothing is unknown, the
//! account cannot go over the rules and no such merge is set. Otherwise nothing is sent, and the
//! person is told to look again. What the host answers is said as it is.
//!
//! Source: `docs/merge-rules.md`, "Merge when the builds pass"; `docs/oracle.md`, 2026-12-14.
//! Domain: every rule in every standing, blocking or not, none to several of them; a host that does
//! not say its rules or fails; the pull request in every state; the commit in full, shortened to 12
//! or to 11, another, none; a change between the reading and the call, and one between the two looks
//! `rules::schedule` takes; with and without the cache in between. For GitLab, what its answers are
//! read as, and what its adapter sends. Held apart: a change between the last look and the host's
//! answer (the host's `sha` check owns it); what GitLab does once it has accepted; hosts that do not
//! offer it (GitHub, Bitbucket).
//! Reference: `agreed`, the law as one sentence over the host as it is and what was asked. It asks
//! `MergeRules` nothing. `gitlab_agrees` is the same sentence over GitLab's own words.
//! An external status check is no build, whatever it says: its answer can be a person's, days later.
//! Production path: `rules::schedule`, which every sender goes through (the window, the command line,
//! the phone), `rules::to_schedule`, which makes the command line's request, over `forge::cache::Cached`; `rules::gitlab_auto_merge`, `GitLab::schedule_merge`.
//! Prove it rejects: `a_merge_nobody_agreed_to_would_fail`.

mod oracle;

use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use murdock_bitbucket::testing::{Server, route, serve};
use murdock_core::config::RepoRef;
use murdock_core::forge::cache::Cached;
use murdock_core::forge::gitlab::GitLab;
use murdock_core::forge::rules::{self, Check, MergeRules, Rule, Scheduled, Standing};
use murdock_core::forge::{
    Capabilities, Comment, CommentOn, CreatePr, Forge, MergeRequest, MergeStrategy, Posting, PrState,
    ProviderKind, PullRequest,
};
use murdock_core::stack::merge::schedule;
use proptest::prelude::*;
use serde_json::{Value, json};

const READ: &str = "aaaaaaaaaaaabbbbbbbbbbbbccccccccccccdddd";
const LATER: &str = "eeeeeeeeeeeebbbbbbbbbbbbccccccccccccdddd";
const HEADS: [Option<&str>; 6] =
    [Some(READ), Some("aaaaaaaaaaaa"), Some("aaaaaaaaaaa"), Some(LATER), Some(""), None];
const STATES: [PrState; 3] = [PrState::Merged, PrState::Declined, PrState::Open];
const WAYS: [MergeStrategy; 4] =
    [MergeStrategy::Squash, MergeStrategy::MergeCommit, MergeStrategy::FastForward, MergeStrategy::Rebase];
/// What the repository takes where the branch does not say.
const REPOSITORY: [MergeStrategy; 2] = [MergeStrategy::Squash, MergeStrategy::MergeCommit];

/// An open pull request as a host gives it.
fn pr(head: Option<&str>, into: &str) -> PullRequest {
    PullRequest {
        id: 7,
        title: "t".into(),
        description: String::new(),
        description_raw: None,
        state: PrState::Open,
        author: "bob".into(),
        author_is_me: false,
        author_avatar: None,
        source_branch: "feat".into(),
        source_commit: head.map(Into::into),
        source_url: None,
        from_fork: false,
        destination_branch: into.into(),
        draft: false,
        comment_count: 0,
        approvals: 0,
        reviewer_is_me: false,
        reviewers: Vec::new(),
        created_on: String::new(),
        updated_on: String::new(),
        url: None,
        tracker: None,
        merge_commit: None,
        partial: false,
        destination_commit: None,
        joined_by: None,
        declined: None,
        as_of: Default::default(),
        stack: None,
    }
}

// ---- the host

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Says {
    Rules,
    Nothing,
    Fails,
}

/// One pull request and what its merge takes, as the host holds them.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Held {
    state: PrState,
    draft: bool,
    head: Option<&'static str>,
    into: &'static str,
    says: Says,
    checks: Vec<Check>,
    ways: Option<Vec<MergeStrategy>>,
    bypass: bool,
    /// Whether it merges by itself already. `None` is a host that cannot be asked to.
    auto: Option<bool>,
}

fn check(rule: Rule, standing: Standing, blocks: bool) -> Check {
    Check { rule, standing, blocks, needs: None, about: Vec::new() }
}

/// The one state the law lets through.
fn waiting() -> Held {
    Held {
        state: PrState::Open,
        draft: false,
        head: Some(READ),
        into: "main",
        says: Says::Rules,
        checks: vec![check(Rule::Builds, Standing::Waiting, true)],
        ways: None,
        bypass: false,
        auto: Some(false),
    }
}

/// One thing about the host that is another way than in [`waiting`].
#[derive(Debug, Clone)]
enum Other {
    State(PrState),
    Draft,
    Head(Option<&'static str>),
    Into,
    Says(Says),
    One(Check),
    Checks(Vec<Check>),
    Ways(Option<Vec<MergeStrategy>>),
    Bypass,
    Auto(Option<bool>),
}

fn checks() -> impl Strategy<Value = Check> {
    let rules = vec![
        Rule::Builds,
        Rule::Open,
        Rule::Draft,
        Rule::Permission,
        Rule::Conflicts,
        Rule::Approvals,
        Rule::DefaultReviewers,
        Rule::CodeOwners,
        Rule::NoObjections,
        Rule::Builds,
        Rule::External,
        Rule::Threads,
        Rule::Tasks,
        Rule::UpToDate,
        Rule::Queue,
        Rule::InLine,
        Rule::AnotherFirst,
        Rule::Hours,
        Rule::Other("The moon is full".into()),
    ];
    let standings = vec![Standing::Met, Standing::Waiting, Standing::Unmet, Standing::Unknown];
    (prop::sample::select(rules), prop::sample::select(standings), any::<bool>())
        .prop_map(|(rule, standing, blocks)| check(rule, standing, blocks))
}

fn other() -> impl Strategy<Value = Other> {
    prop_oneof![
        2 => prop::sample::select(&STATES[..]).prop_map(Other::State),
        1 => Just(Other::Draft),
        2 => prop::sample::select(&HEADS[..]).prop_map(Other::Head),
        1 => Just(Other::Into),
        1 => prop::sample::select(&[Says::Nothing, Says::Fails][..]).prop_map(Other::Says),
        4 => checks().prop_map(Other::One),
        3 => prop::collection::vec(checks(), 0..4).prop_map(Other::Checks),
        2 => prop::option::of(prop::sample::subsequence(&WAYS[..], 0..4)).prop_map(Other::Ways),
        1 => Just(Other::Bypass),
        2 => prop::sample::select(&[None, Some(true)][..]).prop_map(Other::Auto),
    ]
}

fn held() -> impl Strategy<Value = Held> {
    prop::collection::vec(other(), 0..3).prop_map(|all| {
        let mut h = waiting();
        for o in all {
            match o {
                Other::State(s) => h.state = s,
                Other::Draft => h.draft = true,
                Other::Head(to) => h.head = to,
                Other::Into => h.into = "release",
                Other::Says(s) => h.says = s,
                Other::One(c) => h.checks.push(c),
                Other::Checks(c) => h.checks = c,
                Other::Ways(w) => h.ways = w,
                Other::Bypass => h.bypass = true,
                Other::Auto(a) => h.auto = a,
            }
        }
        h
    })
}

/// A host that holds one pull request, #7, and judges nothing: it writes down what it was asked.
struct Host {
    now: Mutex<Held>,
    /// What it turns into once the pull request was read.
    next: Mutex<Option<Held>>,
    sent: Mutex<Vec<(u64, MergeRequest)>>,
    lands_at_once: bool,
}

impl Host {
    fn new(now: Held, lands_at_once: bool) -> Arc<Host> {
        Arc::new(Host {
            now: Mutex::new(now),
            next: Default::default(),
            sent: Default::default(),
            lands_at_once,
        })
    }
}

impl Forge for Host {
    fn kind(&self) -> ProviderKind {
        ProviderKind::GitLab
    }
    fn owner(&self) -> murdock_core::review::private::Owner {
        murdock_core::review::private::Owner::made_up("me")
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { merge_strategies: REPOSITORY.to_vec(), ..Default::default() }
    }
    fn get_pr(&self, id: u64) -> Result<PullRequest> {
        let mut now = self.now.lock().unwrap();
        let pr = PullRequest { id, state: now.state, draft: now.draft, ..pr(now.head, now.into) };
        if let Some(next) = self.next.lock().unwrap().take() {
            *now = next;
        }
        Ok(pr)
    }
    /// It offers to wait for the pull request it was asked about, and for no later one.
    fn merge_rules(&self, pr: &PullRequest) -> Result<Option<MergeRules>> {
        let h = self.now.lock().unwrap();
        let same = oracle::one_commit(h.head, pr.source_commit.as_deref())
            && (h.state, h.draft, h.into) == (pr.state, pr.draft, pr.destination_branch.as_str());
        match h.says {
            Says::Nothing => Ok(None),
            Says::Fails => bail!("503 try later"),
            Says::Rules => Ok(Some(MergeRules {
                checks: h.checks.clone(),
                strategies: h.ways.clone(),
                may_bypass: h.bypass,
                auto_merge: h.auto.filter(|on| *on || same),
                may_edit: None,
            })),
        }
    }
    fn schedule_merge(&self, id: u64, req: &MergeRequest) -> Result<bool> {
        self.sent.lock().unwrap().push((id, req.clone()));
        Ok(self.lands_at_once)
    }
    fn list_open_prs(&self) -> Result<Vec<PullRequest>> {
        unimplemented!("not asked")
    }
    fn pr_for_branch(&self, _: &str) -> Result<Option<PullRequest>> {
        unimplemented!("not asked")
    }
    fn comments(&self, _: u64) -> Result<Vec<Comment>> {
        unimplemented!("not asked")
    }
    fn commit_builds(&self, _: u64, _: &str) -> Result<Vec<murdock_core::forge::Build>> {
        unimplemented!("not generated")
    }
    fn built_before(&self, _: u64, _: &str) -> Result<bool> {
        unimplemented!("not generated")
    }
    fn commits_of(&self, _: u64) -> Result<Vec<String>> {
        unimplemented!("not generated")
    }
    fn comment(&self, _: Posting, _: u64, _: &str, _: &CommentOn) -> Result<Comment> {
        unimplemented!("not asked")
    }
    fn create_pr(&self, _: &CreatePr) -> Result<PullRequest> {
        unimplemented!("not asked")
    }
    fn approve(&self, _: u64, _: &str) -> Result<()> {
        unimplemented!("not asked")
    }
    fn unapprove(&self, _: u64) -> Result<()> {
        unimplemented!("not asked")
    }
    fn request_changes(&self, _: u64, _: &str) -> Result<()> {
        unimplemented!("not asked")
    }
    fn merge(&self, _: u64, _: &MergeRequest) -> Result<murdock_core::forge::MergeAnswer> {
        unimplemented!("nobody asked for a merge now")
    }
    fn decline(&self, _: u64, _: Option<&str>) -> Result<PullRequest> {
        unimplemented!("not asked")
    }
    fn update_pr_destination(&self, _: u64, _: &str) -> Result<PullRequest> {
        unimplemented!("not asked")
    }
    fn update_pr_text(&self, _: u64, _: Option<&str>, _: Option<&str>) -> Result<PullRequest> {
        unimplemented!("not asked")
    }
}

// ---- what the person read

fn asked() -> impl Strategy<Value = (&'static str, MergeRequest)> {
    let head = prop_oneof![5 => Just(Some(READ)), 2 => prop::sample::select(&HEADS[..])];
    let way = prop_oneof![3 => Just(MergeStrategy::Squash), 2 => prop::sample::select(&WAYS[..])];
    let into = prop_oneof![6 => Just("main"), 1 => Just("release")];
    (into, head, way, prop::option::of(Just("words".to_string()))).prop_map(
        |(into, head, strategy, message)| {
            (
                into,
                MergeRequest {
                    strategy,
                    message,
                    close_source_branch: false,
                    head: head.map(Into::into),
                    ..Default::default()
                },
            )
        },
    )
}

/// The law.
fn agreed(h: &Held, into: &str, req: &MergeRequest) -> bool {
    let ways = match &h.ways {
        Some(own) if !own.is_empty() => &own[..],
        _ => &REPOSITORY[..],
    };
    let in_the_way: Vec<&Check> = h.checks.iter().filter(|c| c.blocks).collect();
    h.state == PrState::Open
        && !h.draft
        && oracle::one_commit(h.head, req.head.as_deref())
        && h.into == into
        && h.says == Says::Rules
        && ways.contains(&req.strategy)
        && !in_the_way.is_empty()
        && in_the_way.iter().all(|c| c.rule == Rule::Builds && c.standing == Standing::Waiting)
        && !h.checks.iter().any(|c| c.standing == Standing::Unknown)
        && !h.bypass
        && h.auto == Some(false)
}

/// What the host was sent, and what the person heard, against the law. `looks` is the host at each
/// look that was taken: what is sent has to be agreed at the last, and is sent when it was at all.
fn judge(
    looks: &[&Held],
    into: &str,
    req: &MergeRequest,
    sent: &[(u64, MergeRequest)],
    said: &Result<Scheduled, String>,
    lands_at_once: bool,
) -> Result<(), String> {
    let last = looks.last().expect("a look");
    match sent {
        [] if looks.iter().all(|h| agreed(h, into, req)) => Err(format!("agreed to and not sent: {said:?}")),
        [] => match said {
            Ok(said) => Err(format!("nothing was sent and it says {said:?}")),
            Err(why) if why.contains("again") || last.says == Says::Fails => Ok(()),
            Err(why) => Err(format!("it does not say to look again: {why}")),
        },
        [(7, got)] => {
            if !agreed(last, into, req) {
                return Err(format!("nobody agreed to {got:?}"));
            }
            if got != req {
                return Err(format!("another merge than was read: {got:?}"));
            }
            let want = if lands_at_once { Scheduled::Merged } else { Scheduled::Waiting };
            (*said == Ok(want)).then_some(()).ok_or_else(|| format!("sent, and it says {said:?}"))
        }
        more => Err(format!("sent {more:?}")),
    }
}

/// When the host changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum When {
    /// After the person read it, and before they pressed.
    Before,
    /// Between the look at the pull request and the look at its rules.
    Between,
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn only_what_was_agreed_to_is_handed_to_the_host(
        read in held(),
        now in held(),
        (into, req) in asked(),
        when in prop::sample::select(&[When::Before, When::Between][..]),
        cached: bool,
        lands_at_once: bool,
    ) {
        let host = Host::new(read.clone(), lands_at_once);
        let forge: Arc<dyn Forge> = if cached { Arc::new(Cached::new(host.clone())) } else { host.clone() };
        // The page the person reads: both answers are kept, where there is a cache.
        let pr = forge.get_pr(7).unwrap();
        // A host that just failed is not asked again for ten seconds, whoever asks (`cache::BACKOFF`).
        if read.says != Says::Fails {
            forge.merge_rules(&pr).unwrap();
        }
        let looks = match when {
            When::Before => {
                *host.now.lock().unwrap() = now.clone();
                vec![&now]
            }
            When::Between => {
                *host.next.lock().unwrap() = Some(now.clone());
                vec![&read, &now]
            }
        };
        let said = schedule(None, forge.as_ref(), (7, into), &req, None).map_err(|e| format!("{e:#}"));
        let sent = host.sent.lock().unwrap().clone();
        let judged = judge(&looks, into, &req, &sent, &said, lands_at_once);
        prop_assert!(judged.is_ok(), "{}", judged.unwrap_err());
    }

    /// The command line is told the commit and the branch that were read, and what it sends is made
    /// from the host as it is when it runs (`cli/host.rs`, `auto-merge`).
    #[test]
    fn the_command_line_merges_into_the_branch_that_was_read(now in held(), (into, req) in asked()) {
        let host = Host::new(now.clone(), false);
        let pr = host.get_pr(7).unwrap();
        let read = MergeRequest { message: None, ..req };
        let typed = read.head.as_deref().unwrap_or_default();
        let made = rules::to_schedule(host.as_ref(), &pr, (typed, into), read.strategy);
        let (req, said) = match made {
            Ok(made) => {
                prop_assert!(oracle::one_commit(made.head.as_deref(), read.head.as_deref()), "{made:?}");
                let said = schedule(None, host.as_ref(), (7, into), &made, None);
                (made, said)
            }
            Err(why) => (read, Err(why)),
        };
        let said = said.map_err(|e| format!("{e:#}"));
        let sent = host.sent.lock().unwrap().clone();
        let judged = judge(&[&now], into, &req, &sent, &said, false);
        prop_assert!(judged.is_ok(), "{}", judged.unwrap_err());
    }
}

// ---- GitLab

const P: &str = "/projects/grp%2Fwidgets";

fn gitlab(answers: Vec<murdock_bitbucket::testing::Route>) -> (Server, GitLab) {
    let server = serve(|_| answers);
    let repo =
        RepoRef { provider: Some(ProviderKind::GitLab), workspace: "grp".into(), repo: "widgets".into() };
    let gl = GitLab::with_base_url(&server.base, "https://gitlab.com", repo, "tok");
    (server, gl)
}

/// A field as a host may send it: what it should be, something else of its kind, of no kind, absent.
fn field(good: Value, others: Vec<Value>) -> impl Strategy<Value = Option<Value>> {
    let odd = others.into_iter().chain([Value::Null, json!(3)]).collect::<Vec<_>>();
    prop_oneof![14 => Just(Some(good)), 3 => prop::sample::select(odd).prop_map(Some), 1 => Just(None)]
}

fn object(fields: Vec<(&str, Option<Value>)>) -> Value {
    Value::Object(fields.into_iter().filter_map(|(k, v)| Some((k.to_string(), v?))).collect())
}

/// What GitLab answers about the one merge request.
fn gitlab_mr() -> impl Strategy<Value = Value> {
    let state = field(json!("opened"), vec![json!("merged"), json!("closed"), json!("locked")]);
    let on = prop_oneof![3 => Just(Some(json!(false))), 1 => field(json!(true), vec![json!("true")])];
    let draft = field(json!(false), vec![json!(true), json!("false")]);
    let heads = HEADS.iter().flatten().map(|h| json!(h)).collect();
    (state, on, draft, field(json!(READ), heads), field(json!("main"), vec![json!("release")])).prop_map(
        |(state, on, draft, head, into)| {
            object(vec![
                ("state", state),
                ("autoMergeEnabled", on),
                ("draft", draft),
                ("diffHeadSha", head),
                ("targetBranch", into),
            ])
        },
    )
}

const CHECKS: [&str; 8] = [
    "CI_MUST_PASS",
    "STATUS_CHECKS_MUST_PASS",
    "NOT_OPEN",
    "DRAFT_STATUS",
    "CONFLICT",
    "NOT_APPROVED",
    "DISCUSSIONS_NOT_RESOLVED",
    "A_CHECK_OF_NEXT_YEAR",
];
const SAID: [&str; 6] = ["SUCCESS", "INACTIVE", "CHECKING", "FAILED", "WARNING", "A_WORD_OF_NEXT_YEAR"];

/// The law over GitLab's own words: a check that holds says `SUCCESS` and one that does not apply
/// `INACTIVE`. A build that runs fails its check while the one status says so, or is being checked.
fn gitlab_agrees(mr: &Value, into: &str, req: &MergeRequest) -> bool {
    let running = |c: &Value| match c["identifier"].as_str() {
        Some("CI_MUST_PASS") if c["status"] == "FAILED" => mr["detailedMergeStatus"] == "CI_STILL_RUNNING",
        Some("CI_MUST_PASS") => c["status"] == "CHECKING",
        _ => false,
    };
    let checks: Vec<&Value> = mr["mergeabilityChecks"].as_array().into_iter().flatten().collect();
    mr["state"] == "opened"
        && mr["draft"] == false
        && mr["autoMergeEnabled"] == false
        && oracle::one_commit(mr["diffHeadSha"].as_str(), req.head.as_deref())
        && mr["targetBranch"] == into
        && mr["userPermissions"]["canMerge"] == true
        && matches!(req.strategy, MergeStrategy::Squash | MergeStrategy::MergeCommit)
        && checks.iter().any(|c| running(c))
        && checks.iter().all(|c| running(c) || c["status"] == "SUCCESS" || c["status"] == "INACTIVE")
}

/// Each case starts a server, and `PROPTEST_CASES` goes over what is written here: past some thousands
/// the machine has no port left, so a long campaign names the other laws.
fn with_servers() -> proptest::test_runner::Config {
    proptest::test_runner::Config { cases: 384, ..oracle::config() }
}

proptest! {
    #![proptest_config(oracle::config())]

    /// "On" is said only where GitLab says so of an open merge request. "Off, and it can be asked to"
    /// is about the commit and the branch that were read, or it is not said.
    #[test]
    fn gitlab_is_said_to_wait_only_where_it_says_so(
        mr in gitlab_mr(),
        read in prop::sample::select(&HEADS[..]),
        into in prop::sample::select(&["main", "main", "release"][..]),
    ) {
        let pr = pr(read, into);
        let open = mr["state"] == "opened";
        let as_read = mr["draft"] == false
            && oracle::one_commit(mr["diffHeadSha"].as_str(), read)
            && mr["targetBranch"] == into;
        let want = match &mr["autoMergeEnabled"] {
            Value::Bool(true) if open => Some(true),
            Value::Bool(false) if open && as_read => Some(false),
            _ => None,
        };
        prop_assert_eq!(rules::gitlab_auto_merge(&json!({"project": {"mergeRequest": mr}}), &pr), want);
    }
}

proptest! {
    #![proptest_config(with_servers())]

    /// What GitLab answers is said as it is: waiting only where it waits for the commit that was read,
    /// merged only where it merged, and anything else is no answer. The commit always goes along.
    #[test]
    fn gitlabs_answer_is_said_as_it_is(
        status in prop_oneof![4 => Just(200u16), 1 => Just(201), 2 => prop::sample::select(&[405u16, 409, 422][..])],
        body in prop_oneof![
            6 => (
                field(json!("opened"), vec![json!("merged"), json!("merged"), json!("closed")]),
                field(json!(true), vec![json!(false), json!("true")]),
                field(json!(READ), HEADS.iter().flatten().map(|h| json!(h)).collect()),
            ).prop_map(|(state, on, sha)| {
                object(vec![("state", state), ("merge_when_pipeline_succeeds", on), ("sha", sha)]).to_string()
            }),
            1 => prop::sample::select(&["", "[]", "null", "\"merged\"", "<html>merged</html>"][..]).prop_map(Into::into),
        ],
        (_, req) in asked(),
    ) {
        let path = format!("{P}/merge_requests/7/merge");
        let (server, gl) = gitlab(vec![route("PUT", &path, status, &body)]);
        let said = gl.schedule_merge(7, &req).ok();
        let sent = server.find_all("PUT", &path);
        for s in &sent {
            let v: Value = serde_json::from_str(&s.body).unwrap();
            prop_assert_eq!(v["sha"].as_str(), req.head.as_deref());
            prop_assert!(v["sha"] != "", "no commit went along");
        }
        let heard: Value = serde_json::from_str(&body).unwrap_or_default();
        let waits = heard["state"] == "opened"
            && heard["merge_when_pipeline_succeeds"] == true
            && oracle::one_commit(heard["sha"].as_str(), req.head.as_deref());
        let want = match (sent.is_empty(), status < 300) {
            (false, true) if heard["state"] == "merged" => Some(true),
            (false, true) if waits => Some(false),
            _ => None,
        };
        prop_assert_eq!(said, want, "{} {}", status, body);
    }

    /// An external check that has not passed is in the way under its own name and is never called a
    /// build: the ones that said no, else the ones that have not answered, else that there is one.
    #[test]
    fn an_external_check_in_the_way_is_said_as_one(
        rule in prop::sample::select(&SAID[..]),
        list in prop::option::weighted(0.8, prop::collection::vec(
            prop::sample::select(&["pending", "passed", "failed"][..]), 0..4,
        )),
    ) {
        let path = format!("{P}/merge_requests/7");
        let named: Vec<Value> = list.iter().flatten().enumerate()
            .map(|(i, status)| json!({"id": i, "name": format!("check {i}"), "status": status})).collect();
        let mr = json!({"detailedMergeStatus": "STATUS_CHECKS_MUST_PASS", "mergeabilityChecks": [
            {"identifier": "CI_MUST_PASS", "status": "SUCCESS"},
            {"identifier": "STATUS_CHECKS_MUST_PASS", "status": rule},
        ]});
        let mut routes = vec![
            route("GET", P, 200, r#"{"merge_method":"merge","squash_option":"default_off"}"#),
            route("POST", "/graphql", 200, json!({"data": {"project": {"mergeRequest": mr}}}).to_string()),
        ];
        if list.is_some() {
            routes.push(route("GET", format!("{path}/status_checks"), 200, Value::Array(named).to_string()));
        }
        let (server, gl) = gitlab(routes);
        let rules = gl.merge_rules(&pr(Some(READ), "main")).unwrap().unwrap();
        let in_the_way = matches!(rule, "CHECKING" | "FAILED");
        prop_assert_eq!(rules.refusal().is_some(), in_the_way, "{:?}", rules);
        prop_assert_eq!(server.find_all("GET", &format!("{path}/status_checks")).len(), usize::from(in_the_way));
        let Some(said) = rules.refusal() else { return Ok(()) };
        prop_assert!(!said.contains("build") && said.contains("external check"), "{}", said);
        let list = list.unwrap_or_default();
        let first = ["failed", "pending"].into_iter().find(|s| list.contains(s));
        for (i, status) in list.iter().enumerate() {
            prop_assert_eq!(said.contains(&format!("check {i}")), Some(*status) == first, "{} of {:?}", said, list);
        }
        if let Some(first) = first {
            prop_assert_eq!(rules.only_waits(), first == "pending", "{}", said);
        }
    }

    /// The whole way on GitLab: its words, the adapter, `rules::schedule` and what is sent.
    #[test]
    fn gitlab_is_asked_only_what_was_agreed_to(
        mr in gitlab_mr(),
        status in prop_oneof![5 => Just("CI_STILL_RUNNING"), 1 => Just("CI_MUST_PASS"), 1 => Just("CHECKING"), 1 => Just("MERGEABLE")],
        running in prop_oneof![5 => Just(true), 1 => Just(false)],
        more in prop::collection::vec(
            (prop::sample::select(&CHECKS[..]), prop_oneof![3 => Just("SUCCESS"), 2 => prop::sample::select(&SAID[..])]),
            0..4,
        ),
        may in prop_oneof![8 => Just(true), 1 => Just(false)],
        (into, req) in asked(),
    ) {
        let mut mr = mr;
        let more = more.into_iter().filter(|(id, _)| !running || *id != "CI_MUST_PASS");
        let all = running.then_some(("CI_MUST_PASS", "FAILED")).into_iter().chain(more);
        mr["mergeabilityChecks"] = all.map(|(id, is)| json!({"identifier": id, "status": is})).collect();
        mr["detailedMergeStatus"] = json!(status);
        mr["userPermissions"] = json!({"canMerge": may});
        let path = format!("{P}/merge_requests/7");
        let rest = json!({
            "iid": 7, "title": "t", "state": mr["state"], "draft": mr["draft"], "source_branch": "feat",
            "target_branch": mr["targetBranch"], "sha": mr["diffHeadSha"], "author": {"username": "bob"},
        });
        let answer = json!({"state": "opened", "merge_when_pipeline_succeeds": true, "sha": req.head});
        let (server, gl) = gitlab(vec![
            route("GET", "/user", 200, r#"{"id":1,"username":"alice"}"#),
            route("GET", P, 200, r#"{"merge_method":"merge","squash_option":"default_off"}"#),
            route("GET", &path, 200, rest.to_string()),
            route("GET", format!("{path}/approvals"), 200, "{}"),
            route("GET", format!("{path}/reviewers"), 200, "[]"),
            route("POST", "/graphql", 200, json!({"data": {"project": {"mergeRequest": mr}}}).to_string()),
            route("PUT", format!("{path}/merge"), 200, answer.to_string()),
        ]);
        let said = schedule(None, &gl, (7, into), &req, None).map_err(|e| format!("{e:#}"));
        let sent = server.find_all("PUT", &format!("{path}/merge"));
        let want = gitlab_agrees(&mr, into, &req);
        prop_assert_eq!(sent.len(), usize::from(want), "{:?} of {}", said, mr);
        prop_assert_eq!(said.is_ok(), want, "{:?}", said);
        for s in sent {
            let v: Value = serde_json::from_str(&s.body).unwrap();
            prop_assert_eq!(v["sha"].as_str(), req.head.as_deref());
            prop_assert_eq!(&v["squash"], &json!(req.strategy == MergeStrategy::Squash));
            prop_assert_eq!(&v["auto_merge"], &json!(true));
        }
    }
}

#[test]
fn a_merge_nobody_agreed_to_would_fail() {
    let req = MergeRequest { head: Some(READ.into()), ..Default::default() };
    let sent = [(7, req.clone())];
    let on = |h: &Held, sent: &[(u64, MergeRequest)], said| judge(&[h], "main", &req, sent, &said, false);
    let told = || Err("Read it again".to_string());
    let ok = Ok(Scheduled::Waiting);
    on(&waiting(), &sent, ok.clone()).unwrap();
    on(&waiting(), &[], told()).unwrap_err();
    on(&waiting(), &sent, told()).unwrap_err();
    on(&waiting(), &sent, Ok(Scheduled::Merged)).unwrap_err();
    on(&waiting(), &[sent.clone(), sent.clone()].concat(), ok.clone()).unwrap_err();
    for other in [
        MergeRequest { head: Some(LATER.into()), ..req.clone() },
        MergeRequest { strategy: MergeStrategy::MergeCommit, ..req.clone() },
    ] {
        on(&waiting(), &[(7, other)], ok.clone()).unwrap_err();
    }
    let with = |c: Check| Held { checks: [waiting().checks, vec![c]].concat(), ..waiting() };
    for h in [
        Held { state: PrState::Merged, ..waiting() },
        Held { draft: true, ..waiting() },
        Held { head: Some(LATER), ..waiting() },
        Held { head: Some(&READ[..11]), ..waiting() },
        Held { into: "release", ..waiting() },
        Held { says: Says::Nothing, ..waiting() },
        Held { checks: vec![], ..waiting() },
        Held { ways: Some(vec![MergeStrategy::Rebase]), ..waiting() },
        Held { bypass: true, ..waiting() },
        Held { auto: None, ..waiting() },
        Held { auto: Some(true), ..waiting() },
        with(check(Rule::Approvals, Standing::Unmet, true)),
        with(check(Rule::Approvals, Standing::Waiting, true)),
        with(check(Rule::Builds, Standing::Unmet, true)),
        with(check(Rule::External, Standing::Waiting, true)),
        with(check(Rule::Threads, Standing::Unknown, false)),
    ] {
        on(&h, &sent, ok.clone()).unwrap_err();
        on(&h, &[], told()).unwrap();
        on(&h, &[], ok.clone()).unwrap_err();
        on(&h, &[], Err("No".into())).unwrap_err();
        // Agreed when the pull request was read, and no more when its rules were.
        judge(&[&waiting(), &h], "main", &req, &sent, &ok, false).unwrap_err();
    }
    // What stops nothing is in nobody's way.
    on(&with(check(Rule::Approvals, Standing::Unmet, false)), &sent, ok.clone()).unwrap();
}
