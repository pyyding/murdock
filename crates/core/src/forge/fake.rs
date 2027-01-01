use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Condvar, Mutex};

use anyhow::{Context, Result, anyhow, bail};

use super::rules::{Check, MergeRules, Rule, Standing};
use super::{
    Asked, Build, BuildState, Capabilities, CarriedBuild, Comment, CommentOn, CreatePr, Forge, HostStack,
    InlineAnchor, Member, MergeAnswer, MergeRequest, MergeStrategy, Posting, PrState, ProviderKind,
    PullRequest, RanOn, Reviewer, Unasked, charts,
};

const COMMENT_IDS_PER_PR: u64 = 1000;
const FIRST_TALK_COMMENT: u64 = 500;
const FIRST_TEAMMATE_COMMENT: u64 = 900;

fn comment_id(pr: u64, nth: u64) -> u64 {
    pr * COMMENT_IDS_PER_PR + nth
}

fn pr_of_comment(comment: u64) -> u64 {
    comment / COMMENT_IDS_PER_PR
}

const MEMBERS: [(&str, &str); 3] = [("me", "me"), ("t1", "Teammate One"), ("t2", "Teammate Two")];

impl State {
    /// The workspace and the name of the repository it answers for.
    fn place(&self) -> (String, String) {
        match &self.repo {
            Some(r) => (r.workspace.clone(), r.repo.clone()),
            None => ("acme".into(), "webapp".into()),
        }
    }

    fn open_group(&self, n: u64) -> Vec<u64> {
        let mut group: Vec<_> = self
            .prs
            .iter()
            .filter(|p| p.state == PrState::Open)
            .filter_map(|p| p.stack.as_ref().filter(|g| g.number == n).map(|g| (g.position, p.id)))
            .collect();
        group.sort_unstable();
        group.into_iter().map(|(_, id)| id).collect()
    }

    /// GitHub's rule for a stack: every one open, each on the one below. It lands on the stack's
    /// base, which every member carries, whatever branch the member itself names as its base.
    fn group_of(&self, id: u64) -> Result<super::HostGroup> {
        let pr = self.prs.iter().find(|p| p.id == id).with_context(|| format!("no PR #{id}"))?;
        let open = match &pr.stack {
            Some(g) => self.open_group(g.number),
            None => (pr.state == PrState::Open).then_some(id).into_iter().collect(),
        };
        Ok(super::HostGroup {
            stack: pr.stack.as_ref().map(|g| g.number),
            base: pr.lands_on().to_string(),
            open,
        })
    }

    fn members(&self) -> &'static [(&'static str, &'static str)] {
        if self.me.is_some() { &showcase::MEMBERS } else { &MEMBERS }
    }
}

pub struct FakeForge {
    kind: ProviderKind,
    state: Mutex<State>,
    slow: std::sync::atomic::AtomicBool,
    /// It is being filled, which no network is needed for.
    making: bool,
}

/// A file on a pull request of the fake.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Attached {
    pub pr: u64,
    pub name: String,
    pub mine: Option<bool>,
    pub bytes: Vec<u8>,
}

/// What a test has happen just before a call is answered (`FakeForge::before_next`).
type Then = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct State {
    kind: Option<ProviderKind>,
    who: Option<crate::review::private::Owner>,
    prs: Vec<PullRequest>,
    uploads: u64,
    through_adapter: bool,
    /// The repository it answers for, where it was told: its Downloads are at that address.
    repo: Option<crate::config::RepoRef>,
    /// As `DOWNLOADS_ENV` says it.
    downloads_say: String,
    downloads: BTreeMap<String, Vec<u8>>,
    /// Whether it keeps attachments itself, and those it has.
    attaches: bool,
    attached: Vec<Attached>,
    comments: Vec<Comment>,
    builds: BTreeMap<u64, Vec<Build>>,
    /// Whose builds are all of a commit it had before.
    unbuilt: std::collections::BTreeSet<u64>,
    /// The one every build is, where a test set it.
    run: Option<super::CiRun>,
    scheduled: BTreeMap<u64, (String, MergeRequest)>,
    asked_to_wait: Vec<(u64, MergeRequest)>,
    declined: Vec<u64>,
    merges: Vec<(u64, MergeStrategy)>,
    merge_words: Vec<Option<String>>,
    merge_heads: Vec<Option<String>>,
    origin: Option<std::path::PathBuf>,
    headless: bool,
    strategies: Option<Vec<MergeStrategy>>,
    calls: BTreeMap<&'static str, usize>,
    failures: Vec<(String, usize, Refusal)>,
    holds: Vec<(String, usize, Arc<Gate>)>,
    befores: Vec<(String, usize, Then)>,
    stacks: bool,
    drops_why: bool,
    shared: Vec<String>,
    shared_unknown: bool,
    /// The branches it was told to leave as their pull request opened.
    told_stay: Vec<String>,
    ends: Option<String>,
    /// Merges the host took and has not made: `(when, the one asked for, a group, the request)`.
    pending: Vec<(Option<u32>, u64, bool, MergeRequest)>,
    writes: Vec<String>,
    clock: u32,
    me: Option<String>,
    talk: Option<(std::path::PathBuf, usize)>,
    required: Option<Required>,
    asked: Option<std::path::PathBuf>,
    ci: Option<std::cell::RefCell<Ci>>,
    teammate_pushes_after_merge: Vec<(usize, String, String)>,
    deletes_itself: bool,
    artifacts: BTreeMap<u64, Vec<super::artifacts::Artifact>>,
    keep: Option<std::path::PathBuf>,
    default_reviewers: Vec<Member>,
    left: Vec<String>,
}

/// The default reviewers the host has, names apart with commas. One it has no member for is someone
/// who left, and the host refuses them as Bitbucket does.
pub const REVIEWERS_ENV: &str = crate::env_var!("FAKE_REVIEWERS");

pub const KEEP_ENV: &str = crate::env_var!("FAKE_KEEP");

/// Set to `itself`: a Bitbucket takes pictures itself, which the real one does not: there files go through
/// the connection's artifact adapter and Downloads, as they do here where nothing is set. `adapter`: so on
/// every host. `attachments`: it keeps a pull request's attachments itself, with no adapter.
pub const PICTURES_ENV: &str = crate::env_var!("FAKE_PICTURES");

/// What Downloads answers. `free`: 402, as a workspace on the Free plan; `free:acme,beta`: those workspaces
/// alone. `scope`: the token lacks `write:repository`, so its scopes say so and a write is a 403.
pub const DOWNLOADS_ENV: &str = crate::env_var!("FAKE_DOWNLOADS");

const WRITES_DOWNLOADS: &str = "write:repository:bitbucket";

fn downloads_say() -> String {
    std::env::var(DOWNLOADS_ENV).unwrap_or_default()
}

/// What the fake says a Bitbucket token may do: everything, save what `DOWNLOADS_ENV` takes from it.
pub(crate) fn scopes(kind: ProviderKind) -> Option<Vec<String>> {
    scopes_when(kind, &downloads_say())
}

fn scopes_when(kind: ProviderKind, downloads: &str) -> Option<Vec<String>> {
    if kind != ProviderKind::Bitbucket {
        return None;
    }
    let mut all: Vec<String> = super::access::Action::all().map(|a| a.scope(kind).to_string()).collect();
    all.dedup();
    let lacks = downloads == "scope";
    all.retain(|s| !lacks || (s != WRITES_DOWNLOADS && !s.starts_with("admin:repository")));
    Some(all)
}

/// A file that carries what was written to the host to the next process that names it.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Kept {
    prs: Vec<PullRequest>,
    comments: Vec<Comment>,
    artifacts: BTreeMap<u64, Vec<super::artifacts::Artifact>>,
    /// Downloads, base64.
    downloads: BTreeMap<String, String>,
    attached: Vec<Attached>,
}

impl State {
    fn read_kept(&mut self) {
        let Some(file) = &self.keep else { return };
        let Ok(kept) =
            std::fs::read(file).map_err(drop).and_then(|b| serde_json::from_slice::<Kept>(&b).map_err(drop))
        else {
            return;
        };
        fn over<T>(here: &mut Vec<T>, kept: Vec<T>, id: impl Fn(&T) -> u64) {
            for one in kept {
                match here.iter_mut().find(|h| id(h) == id(&one)) {
                    Some(h) => *h = one,
                    None => here.push(one),
                }
            }
        }
        over(&mut self.prs, kept.prs, |p| p.id);
        over(&mut self.comments, kept.comments, |c| c.id);
        self.artifacts = kept.artifacts;
        self.attached = kept.attached;
        use base64::Engine as _;
        let b64 = base64::engine::general_purpose::STANDARD;
        self.downloads =
            kept.downloads.into_iter().filter_map(|(n, d)| Some((n, b64.decode(d).ok()?))).collect();
    }

    fn write_kept(&self) -> Result<()> {
        let Some(file) = &self.keep else { return Ok(()) };
        use base64::Engine as _;
        let b64 = base64::engine::general_purpose::STANDARD;
        let downloads = self.downloads.iter().map(|(n, d)| (n.clone(), b64.encode(d))).collect();
        let kept = Kept {
            prs: self.prs.clone(),
            comments: self.comments.clone(),
            artifacts: self.artifacts.clone(),
            downloads,
            attached: self.attached.clone(),
        };
        crate::disk::write_whole(file, &serde_json::to_vec_pretty(&kept)?)
    }
}

/// The host while it answers one call; a call that writes is kept as it ends.
struct Turn<'a> {
    state: std::sync::MutexGuard<'a, State>,
    /// What was there before a call that writes, when the host is kept in a file.
    before: Option<(Vec<PullRequest>, Vec<Comment>)>,
}

impl<'a> Turn<'a> {
    fn new(state: std::sync::MutexGuard<'a, State>, writes: bool) -> Self {
        let before = (writes && state.keep.is_some()).then(|| (state.prs.clone(), state.comments.clone()));
        Self { state, before }
    }
}

impl std::ops::Deref for Turn<'_> {
    type Target = State;
    fn deref(&self) -> &State {
        &self.state
    }
}

impl std::ops::DerefMut for Turn<'_> {
    fn deref_mut(&mut self) -> &mut State {
        &mut self.state
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let Some((prs, comments)) = self.before.take() else { return };
        // A reader asks a host what moved since it last asked, and goes by this date.
        let said = |all: &[Comment], id| all.iter().filter(|c| pr_of_comment(c.id) == id).cloned().collect();
        let moved = |p: &PullRequest| {
            let (was, is): (Vec<_>, Vec<_>) = (said(&comments, p.id), said(&self.state.comments, p.id));
            !prs.contains(p) || was != is
        };
        let moved: Vec<u64> = self.state.prs.iter().filter(|p| moved(p)).map(|p| p.id).collect();
        for p in self.state.prs.iter_mut().filter(|p| moved.contains(&p.id)) {
            p.updated_on = chrono::Utc::now().to_rfc3339();
        }
        if let Err(e) = self.state.write_kept() {
            tracing::warn!(target: "murdock::http", "the fake host could not keep what was written: {e:#}");
        }
    }
}

#[derive(Debug, Default)]
pub struct Ci {
    takes: u32,
    /// How long after its first look a commit has no build at all, and when that look was.
    late: u32,
    looked: BTreeMap<String, u32>,
    /// What the name of each of its builds begins with.
    named: String,
    started: BTreeMap<String, u32>,
    posted: BTreeMap<String, BTreeMap<String, Build>>,
    ran: Vec<String>,
    heads_seen: BTreeMap<u64, Vec<String>>,
    /// The commits whose build ends no other way than this.
    ends: BTreeMap<String, BuildState>,
}

impl Ci {
    /// Whether the build of `head` has started by `clock`.
    fn starts(&mut self, head: &str, clock: u32) -> bool {
        let looked = *self.looked.entry(head.to_string()).or_insert(clock);
        if !self.started.contains_key(head) {
            if clock < looked + self.late {
                return false;
            }
            self.started.insert(head.to_string(), clock);
            self.ran.push(head.to_string());
        }
        true
    }
}

fn default_reviewers(s: &State, said: &str) -> Vec<Member> {
    let one = |name: &str| {
        let id = s.members().iter().find(|(_, n)| *n == name).map(|(id, _)| id.to_string());
        let id = id.unwrap_or_else(|| name.to_lowercase().replace(' ', "-"));
        member(&id, name)
    };
    said.split(',').map(str::trim).filter(|n| !n.is_empty()).map(one).collect()
}

fn member(id: &str, name: &str) -> Member {
    Member { handle: format!("@{{{id}}}"), id: id.into(), name: name.into(), avatar: None }
}

/// A reviewer who has said nothing.
fn reviewer(id: &str, name: &str) -> Reviewer {
    Reviewer {
        id: Some(id.into()),
        name: name.into(),
        approved: false,
        changes_requested: false,
        asked_again: false,
        is_me: id == "me",
        avatar: None,
    }
}

/// `git` in the host's own repository.
fn git_there(origin: &std::path::Path, args: &[&str]) -> std::io::Result<std::process::Output> {
    std::process::Command::new("git").arg("-C").arg(origin).args(args).output()
}

/// What Bitbucket's adapter answers: whoever has no account is left out and named.
fn ask(s: &mut State, id: u64, ids: &[&str]) -> Result<Asked> {
    let (members, left) = (s.members(), s.left.clone());
    with_pr(s, id, |p| {
        let mut unasked = Vec::new();
        let mut now = Vec::new();
        for wanted in ids {
            if let Some(asked) = p.reviewers.iter().find(|r| r.id.as_deref() == Some(*wanted)) {
                now.push(asked.clone());
            } else if let Some((mid, name)) =
                members.iter().find(|(m, _)| m == wanted && !left.iter().any(|l| l == m))
            {
                now.push(reviewer(mid, name));
            } else {
                unasked.push(Unasked { id: wanted.to_string(), why: super::bitbucket::NOT_ACTIVE.into() });
            }
        }
        p.reviewers = now;
        p.reviewer_is_me = p.reviewers.iter().any(|r| r.is_me);
        p.approvals = p.reviewers.iter().filter(|r| r.approved).count() as u64;
        Asked { pr: p.clone(), unasked }
    })
}

/// What opens a plain pull request: titled as its branch, with no description.
pub fn opens(source: &str, destination: &str) -> CreatePr {
    CreatePr {
        source_branch: source.into(),
        destination_branch: destination.into(),
        title: source.into(),
        description: String::new(),
        draft: false,
        stays: false,
    }
}

/// A pull request of mine, open, that says nothing else.
pub fn plain() -> PullRequest {
    PullRequest {
        tracker: None,
        stack: None,
        merge_commit: None,
        partial: false,
        destination_commit: None,
        joined_by: None,
        declined: None,
        as_of: Default::default(),
        id: 0,
        title: String::new(),
        description: String::new(),
        description_raw: None,
        state: PrState::Open,
        author: String::new(),
        author_is_me: true,
        author_avatar: None,
        source_branch: String::new(),
        source_commit: None,
        source_url: None,
        from_fork: false,
        destination_branch: "main".into(),
        draft: false,
        comment_count: 0,
        approvals: 0,
        reviewer_is_me: false,
        reviewers: Vec::new(),
        created_on: String::new(),
        updated_on: String::new(),
        url: None,
    }
}

/// A pull request from `req` as the host would open it, numbered after the last.
fn new_pr(s: &State, req: &CreatePr) -> PullRequest {
    PullRequest {
        id: s.prs.len() as u64 + 1,
        title: req.title.clone(),
        description: req.description.clone(),
        author: "me".into(),
        source_branch: req.source_branch.clone(),
        destination_branch: req.destination_branch.clone(),
        draft: req.draft,
        created_on: FakeForge::stamp(s.clock),
        updated_on: FakeForge::stamp(s.clock),
        ..plain()
    }
}

pub const WRITES_ENV: &str = crate::env_var!("FAKE_WRITES");

const READS: [&str; 22] = [
    "commits_of",
    "shared_branches",
    "has_downloads",
    "read_attachment",
    "attached_files",
    "artifacts",
    "group_of",
    "list_open_prs",
    "list_prs",
    "pr_for_branch",
    "prs_for_branches",
    "prs_updated_since",
    "get_pr",
    "comments",
    "ci_run",
    "ci_log",
    "ci_tests",
    "builds",
    "merge_rules",
    "members",
    "default_reviewers",
    "read_download",
];

#[derive(Debug, Clone, Default)]
pub struct Required {
    pub approvals: u64,
    pub builds: bool,
    pub minimum_successful_builds: u64,
    /// The services outside the host that have to agree and have not answered.
    pub external: Vec<String>,
    pub threads: bool,
    pub bypass: bool,
    /// The branch takes merges through a queue: whether every pull request is in it.
    pub queue: Option<bool>,
    /// I may not merge.
    pub no_rights: bool,
    /// Whether I may write titles and descriptions, where the host says it.
    pub edits: Option<bool>,
    pub ways: Option<Vec<MergeStrategy>>,
}

/// Set: the host opens a draft that is asked for ready for review.
pub const DRAFTS_ENV: &str = crate::env_var!("FAKE_NO_DRAFTS");

pub const RULES_ENV: &str = crate::env_var!("FAKE_RULES");

fn required(said: &str) -> Required {
    let mut r = Required::default();
    for one in said.split(';').map(str::trim) {
        match one.split_once('=').unwrap_or((one, "")) {
            ("approvals", n) => r.approvals = n.parse().unwrap_or(1),
            ("builds", n) => {
                r.builds = true;
                r.minimum_successful_builds = n.parse().unwrap_or(1);
            }
            ("external", all) => r.external = all.split(',').map(|n| n.trim().to_string()).collect(),
            ("threads", _) => r.threads = true,
            ("bypass", _) => r.bypass = true,
            ("queue", how) => r.queue = Some(how == "in"),
            ("norights", _) => r.no_rights = true,
            ("edits", how) => r.edits = Some(how != "no"),
            ("ways", all) => {
                r.ways = Some(
                    all.split(',').filter_map(|w| crate::config::parse_strategy(w.trim()).ok()).collect(),
                )
            }
            _ => {}
        }
    }
    r
}

fn origin_head(s: &State, id: u64) -> Option<String> {
    s.origin.clone().and_then(|origin| {
        let p = s.prs.iter().find(|p| p.id == id && p.state == PrState::Open)?;
        if !p.is_of(&p.source_branch) {
            return p.source_commit.clone();
        }
        tip_there(&origin, &p.source_branch)
    })
}

/// A pull request as a host reads it out, in a list as alone: it names the commit its branch is at.
fn read_out(s: &State, pr: &PullRequest) -> PullRequest {
    let head = if s.headless { None } else { origin_head(s, pr.id).or_else(|| pr.source_commit.clone()) };
    PullRequest { source_commit: head, ..pr.clone() }
}

fn tip_there(origin: &std::path::Path, branch: &str) -> Option<String> {
    // Asked at every call, so a process each time: git only where the ref is no file of its own.
    if let Some(sha) = crate::git::layout::loose_tip(origin, branch) {
        return Some(sha);
    }
    let out = git_there(origin, &["rev-parse", "--verify", "-q", &format!("refs/heads/{branch}")]).ok()?;
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!sha.is_empty()).then_some(sha)
}

fn is_on(s: &State, pr: &PullRequest, head: Option<&str>) -> bool {
    let now = if s.origin.is_some() { origin_head(s, pr.id) } else { pr.source_commit.clone() };
    matches!((now, head), (Some(now), Some(head)) if crate::git::same_commit(&now, head))
}

fn teammate_pushes(origin: &std::path::Path, branch: &str, file: &str) -> Result<()> {
    let index = origin.join(format!("mate-{}.index", std::process::id()));
    let git = |args: &[&str], input: Option<&str>| -> Result<String> {
        use std::io::Write;
        let mut cmd = std::process::Command::new("git");
        cmd.arg("-C")
            .arg(origin)
            .args(["-c", "user.name=Mate", "-c", "user.email=mate@example.com"])
            .args(args);
        cmd.env("GIT_INDEX_FILE", &index);
        cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped());
        let mut child = cmd.spawn()?;
        if let Some(text) = input {
            child.stdin.take().unwrap().write_all(text.as_bytes())?;
        }
        drop(child.stdin.take());
        let out = child.wait_with_output()?;
        anyhow::ensure!(out.status.success(), "git {args:?} in {}", origin.display());
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let tip = git(&["rev-parse", &format!("refs/heads/{branch}")], None)?;
    git(&["read-tree", &tip], None)?;
    let blob = git(&["hash-object", "-w", "--stdin"], Some("theirs\n"))?;
    git(&["update-index", "--add", "--cacheinfo", &format!("100644,{blob},{file}")], None)?;
    let tree = git(&["write-tree"], None)?;
    let made = git(&["commit-tree", &tree, "-p", &tip, "-m", &format!("mate: {file}")], None)?;
    git(&["update-ref", &format!("refs/heads/{branch}"), &made], None)?;
    let _ = std::fs::remove_file(&index);
    Ok(())
}

/// The words of `FakeForge::take_merge`, apart from a status or a sentence the host refuses with.
fn ends_a_merge(words: &str) -> bool {
    let known = ["lost", "later", "done", "late", "never", "unfinished", "stop"];
    !words.is_empty() && words.split_whitespace().all(|w| known.contains(&w))
}

/// What the host does with a merge it took: one pull request, or `top` and every open one under it
/// in its stack, into the stack's base. A merged member keeps the branch under it as its
/// destination and stays in its stack, as GitHub answers for a stack it merged (`docs/hosts.md`).
fn merge_now(s: &mut State, top: u64, group: bool, req: &MergeRequest) -> Result<()> {
    let req =
        &MergeRequest { close_source_branch: req.close_source_branch || s.deletes_itself, ..req.clone() };
    if !group {
        if s.prs.iter().any(|p| p.id == top && p.state == PrState::Declined) {
            bail!("405 #{top} is not open");
        }
        if let Some(why) = s.rules(top).and_then(|r| r.stops()) {
            bail!("409 {why}");
        }
        if let (Some(head), Some(now)) = (req.head.as_deref(), origin_head(s, top))
            && !crate::git::same_commit(head, &now)
        {
            let (now, head) = (crate::git::twelve(&now), crate::git::twelve(head));
            bail!("#{top} has moved to {now} since it was read at {head}; look again before merging");
        }
        return land_alone(s, top, req);
    }
    let group = s.group_of(top)?;
    let ids = group.through(top).with_context(|| format!("405 #{top} is not open"))?.to_vec();
    if let (Some(head), Some(now)) = (req.head.as_deref(), origin_head(s, top)) {
        anyhow::ensure!(
            crate::git::same_commit(head, &now),
            "409 #{top} has moved to {}",
            crate::git::twelve(&now)
        );
    }
    for &id in &ids {
        if let Some(why) = s.rules(id).and_then(|r| r.stops()) {
            bail!("409 {why}");
        }
    }
    let held = |id: &u64| s.prs.iter().find(|p| p.id == *id).and_then(|p| p.source_commit.clone());
    let heads: Vec<_> = ids.iter().map(|id| held(id).or_else(|| origin_head(s, *id))).collect();
    let mut merged = Vec::new();
    for (i, &id) in ids.iter().enumerate() {
        let mut each = req.clone();
        if i + 1 < ids.len() {
            each.head.clone_from(&heads[i]);
        }
        merged.push(land(s, id, &each)?);
    }
    for merged in merged.iter().filter(|_| req.close_source_branch) {
        branch_gone(s, merged, true);
    }
    if let Some(&next) = group.open.get(ids.len()) {
        with_pr(s, next, |p| p.destination_branch.clone_from(&group.base))?;
    }
    Ok(())
}

fn land_alone(s: &mut State, id: u64, req: &MergeRequest) -> Result<()> {
    let merged = land(s, id, req)?;
    if req.close_source_branch {
        branch_gone(s, &merged, true);
    }
    Ok(())
}

/// The branch of `merged` is gone from the host, by its own setting or a person: GitHub moves every pull request that
/// goes to it, GitLab four of this project where the merge did it, and Bitbucket none (`docs/hosts.md`).
fn branch_gone(s: &mut State, merged: &PullRequest, by_the_merge: bool) {
    let most = match s.kind {
        Some(ProviderKind::GitHub) => usize::MAX,
        Some(ProviderKind::GitLab) if by_the_merge => 4,
        _ => 0,
    };
    let goes = |p: &&mut PullRequest| {
        p.state == PrState::Open
            && p.destination_branch == merged.source_branch
            && !(p.from_fork && s.kind == Some(ProviderKind::GitLab))
    };
    if !merged.from_fork {
        for p in s.prs.iter_mut().filter(goes).take(most) {
            p.destination_branch = merged.lands_on().to_string();
        }
    }
}

fn of_branch(prs: &[PullRequest], branch: &str) -> Option<PullRequest> {
    let all = || prs.iter().filter(|p| p.is_of(branch));
    all().find(|p| p.state == PrState::Open).or_else(|| all().next_back()).cloned()
}

fn land(s: &mut State, id: u64, req: &MergeRequest) -> Result<PullRequest> {
    let made = match (&s.origin, req.strategy, req.head.as_deref()) {
        (Some(origin), MergeStrategy::Squash | MergeStrategy::MergeCommit, Some(head)) => {
            let pr = s.prs.iter().find(|p| p.id == id).ok_or_else(|| anyhow!("no PR #{id}"))?;
            let out = |args: &[&str]| git_there(origin, args);
            // Two that went to each other leave one on itself as the other merges. No host lands that.
            anyhow::ensure!(pr.from_fork || pr.source_branch != pr.lands_on(), "405 #{id} goes to itself");
            let dest = format!("refs/heads/{}", pr.lands_on());
            let tree = out(&["merge-tree", "--write-tree", &dest, head])?;
            if !tree.status.success() {
                bail!("409 the pull request has conflicts with {}", pr.lands_on());
            }
            let tree = String::from_utf8_lossy(&tree.stdout).lines().next().unwrap_or_default().to_string();
            let message = req
                .message
                .clone()
                .unwrap_or_else(|| format!("Merged in {} (pull request #{id})", pr.source_branch));
            let mut args = vec!["-c", "user.name=Host", "-c", "user.email=host@example.com", "commit-tree"];
            args.extend([&*tree, "-p", &dest, "-m", &message]);
            if req.strategy == MergeStrategy::MergeCommit {
                args.extend(["-p", head]);
            }
            let made = out(&args)?;
            Some(String::from_utf8_lossy(&made.stdout).trim().to_string())
        }
        (Some(origin), MergeStrategy::Rebase, Some(head)) => {
            let pr = s.prs.iter().find(|p| p.id == id).ok_or_else(|| anyhow!("no PR #{id}"))?;
            let made = |args: &[&str], env: &mut dyn Iterator<Item = (&str, &str)>| -> Result<String> {
                let who = ["-c", "user.name=Host", "-c", "user.email=host@example.com"];
                let mut git = std::process::Command::new("git");
                let git = git.arg("-C").arg(origin).args(who).args(args).envs(env).output()?;
                if !git.status.success() {
                    bail!("409 the pull request has conflicts with {}", pr.lands_on());
                }
                Ok(String::from_utf8_lossy(&git.stdout).trim().to_string())
            };
            let out = |args: &[&str]| made(args, &mut std::iter::empty());
            let mut on = out(&["rev-parse", &format!("refs/heads/{}", pr.lands_on())])?;
            for c in out(&["rev-list", "--reverse", &format!("{on}..{head}")])?.lines() {
                // The files of `on` right over what `c` stands on: a git before 2.40 takes no base by name.
                let beside =
                    out(&["commit-tree", &format!("{on}^{{tree}}"), "-p", &format!("{c}^"), "-m", "beside"])?;
                let tree = out(&["merge-tree", "--write-tree", &beside, c])?;
                let words = out(&["log", "-1", "--format=%B", c])?;
                // Who wrote it and when goes along, as on every host.
                let author = out(&["log", "-1", "--format=%an%n%ae%n%at +0000", c])?;
                let of = ["GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL", "GIT_AUTHOR_DATE"];
                on = made(
                    &["commit-tree", &tree, "-p", &on, "-m", &words],
                    &mut of.into_iter().zip(author.lines()),
                )?;
            }
            Some(on)
        }
        _ => None,
    };
    let dest = s.prs.iter().find(|p| p.id == id).map(|p| p.lands_on().to_string());
    let stood = s.origin.as_deref().zip(dest).and_then(|(at, dest)| tip_there(at, &dest));
    s.merges.push((id, req.strategy));
    s.merge_words.push(req.message.clone());
    s.merge_heads.push(req.head.clone());
    let head = req.head.clone();
    let commit = made.clone().or_else(|| head.clone());
    let bitbucket = s.kind == Some(ProviderKind::Bitbucket);
    let merged = with_pr(s, id, |p| {
        p.state = PrState::Merged;
        p.merge_commit = commit;
        // Bitbucket says where that was (`docs/hosts.md`).
        p.destination_commit = stood.filter(|_| bitbucket);
        if head.is_some() {
            p.source_commit = head;
        }
        p.clone()
    })?;
    if let (Some(origin), Some(head)) = (s.origin.clone(), req.head.as_deref()) {
        let to = made.as_deref().unwrap_or(head);
        git_there(&origin, &["update-ref", &format!("refs/heads/{}", merged.lands_on()), to])?;
        if req.close_source_branch && !merged.from_fork {
            git_there(&origin, &["update-ref", "-d", &format!("refs/heads/{}", merged.source_branch)])?;
        }
        for p in s.prs.iter_mut() {
            if p.state == PrState::Open && p.is_of(merged.lands_on()) {
                p.source_commit = Some(to.to_string());
            }
        }
        let n = s.merges.len();
        for (_, branch, file) in s.teammate_pushes_after_merge.iter().filter(|(at, ..)| *at == n) {
            teammate_pushes(&origin, branch, file)?;
        }
    }
    Ok(merged)
}

impl State {
    fn comment(&mut self, id: u64, comment: u64) -> Result<&mut Comment> {
        let mut all = self.comments.iter_mut();
        all.find(|c| c.id == comment && pr_of_comment(c.id) == id)
            .ok_or_else(|| anyhow!("no comment {comment} on #{id}"))
    }

    /// In the place of the one of its name.
    fn put(&mut self, id: u64, made: super::artifacts::Artifact) {
        let all = self.artifacts.entry(id).or_default();
        match all.iter_mut().find(|o| o.name == made.name) {
            Some(o) => *o = made,
            None => all.push(made),
        }
    }

    fn said(
        &mut self,
        author: &str,
        id: u64,
        body: &str,
        inline: Option<InlineAnchor>,
        parent: Option<u64>,
    ) -> Result<Comment> {
        let n = self.comments.iter().filter(|c| pr_of_comment(c.id) == id).count() as u64 + 1;
        let mine = author == "me";
        let c = Comment {
            id: comment_id(id, n),
            author: self.me.as_deref().filter(|_| mine).unwrap_or(author).into(),
            author_is_me: mine,
            body: body.to_string(),
            created_on: match self.me {
                Some(_) => chrono::Utc::now().to_rfc3339(),
                None => FakeForge::stamp(self.clock),
            },
            parent,
            inline,
            ..Default::default()
        };
        with_pr(self, id, |p| p.comment_count += 1)?;
        self.comments.push(c.clone());
        Ok(c)
    }

    fn runs(&self, id: u64) -> Vec<Build> {
        if let Some(ci) = &self.ci {
            return self.pipeline(&mut ci.borrow_mut(), id);
        }
        let mut out = self.builds.get(&id).cloned().unwrap_or_default();
        if let Some(secs) = std::env::var(format!("{}FAKE_CI", crate::brand::ENV_PREFIX))
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
        {
            static STARTED: std::sync::Mutex<Vec<(u64, std::time::Instant)>> =
                std::sync::Mutex::new(Vec::new());
            let mut started = STARTED.lock().unwrap_or_else(|e| e.into_inner());
            let at = match started.iter().find(|(i, _)| *i == id) {
                Some((_, at)) => *at,
                None => {
                    started.push((id, std::time::Instant::now()));
                    std::time::Instant::now()
                }
            };
            let state = if at.elapsed().as_secs() < secs { BuildState::Running } else { BuildState::Passed };
            out.push(Build {
                links: Vec::new(),
                ran_on: None,
                name: "ci".into(),
                state,
                url: None,
                description: None,
                updated_on: String::new(),
            });
        }
        out
    }

    fn is_unbuilt(&self, id: u64) -> bool {
        let said = || std::env::var(UNBUILT_ENV).unwrap_or_default();
        self.unbuilt.contains(&id) || said().split(',').any(|n| n.trim().parse() == Ok(id))
    }

    fn head_of(&self, id: u64) -> Option<String> {
        let given = self.prs.iter().find(|p| p.id == id).and_then(|p| p.source_commit.clone());
        origin_head(self, id).or(given)
    }

    fn skips_ci(&self, commit: &str) -> bool {
        let Some(origin) = &self.origin else { return false };
        let out = git_there(origin, &["log", "-1", "--format=%B", commit]);
        out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("[skip ci]"))
    }

    fn see_pushes(&self) {
        let Some(ci) = &self.ci else { return };
        let open: Vec<u64> = self.prs.iter().filter(|p| p.state == PrState::Open).map(|p| p.id).collect();
        for id in open {
            let Some(head) = self.head_of(id) else { continue };
            if ci.borrow().started.contains_key(&head) || self.skips_ci(&head) {
                continue;
            }
            ci.borrow_mut().starts(&head, self.clock);
        }
    }

    fn pipeline(&self, ci: &mut Ci, id: u64) -> Vec<Build> {
        let Some(head) = self.head_of(id) else { return Vec::new() };
        let had = ci.heads_seen.entry(id).or_default();
        if !had.contains(&head) {
            had.push(head.clone());
        }
        self.statuses_of(ci, &head)
    }

    fn statuses_of(&self, ci: &mut Ci, head: &str) -> Vec<Build> {
        let head = head.to_string();
        let mut all: Vec<Build> =
            ci.posted.get(&head).map(|p| p.values().cloned().collect()).unwrap_or_default();
        all.iter_mut().for_each(|b| b.ran_on = Some(RanOn::Commit(head.clone())));
        if self.skips_ci(&head) || !ci.starts(&head, self.clock) {
            return all;
        }
        let state = match ci.ends.get(&head) {
            Some(state) => *state,
            None if self.clock > ci.started[&head] + ci.takes => BuildState::Passed,
            None => BuildState::Running,
        };
        all.push(Build {
            links: Vec::new(),
            ran_on: Some(RanOn::Commit(head.clone())),
            name: format!("{}Pipeline for {}", ci.named, crate::git::twelve(&head)),
            state,
            url: Some(format!("https://ci.example/{head}")),
            description: None,
            updated_on: String::new(),
        });
        all
    }

    fn rules(&self, id: u64) -> Option<MergeRules> {
        let (r, pr) = (self.required.as_ref()?, self.prs.iter().find(|p| p.id == id)?);
        let met = |yes: bool| if yes { Standing::Met } else { Standing::Unmet };
        let mut checks = vec![Check::new(Rule::Open, met(pr.state == PrState::Open))];
        if pr.draft {
            checks.push(Check::new(Rule::Draft, Standing::Unmet));
        }
        if r.approvals > 0 {
            let needs = Some((r.approvals, pr.approvals));
            checks.push(Check { needs, ..Check::new(Rule::Approvals, met(pr.approvals >= r.approvals)) });
        }
        if r.builds {
            let builds = self.runs(id);
            let ran = builds.iter();
            let at = |bad: &[BuildState]| -> Vec<String> {
                ran.clone().filter(|b| bad.contains(&b.state)).map(|b| b.name.clone()).collect()
            };
            let (failed, running) =
                (at(&[BuildState::Failed, BuildState::Stopped]), at(&[BuildState::Running]));
            let (standing, about) = match (failed.is_empty(), running.is_empty()) {
                (false, _) => (Standing::Unmet, failed),
                (_, false) => (Standing::Waiting, running),
                _ if self.ci.is_some() && (builds.len() as u64) < r.minimum_successful_builds => {
                    (Standing::Unmet, Vec::new())
                }
                _ => (Standing::Met, Vec::new()),
            };
            let needs = self.ci.is_some().then_some((r.minimum_successful_builds, builds.len() as u64));
            checks.push(Check { about, needs, ..Check::new(Rule::Builds, standing) });
        }
        if !r.external.is_empty() {
            let about = r.external.clone();
            checks.push(Check { about, ..Check::new(Rule::External, Standing::Waiting) });
        }
        if r.threads {
            let open = self.comments.iter().any(|c| {
                pr_of_comment(c.id) == id
                    && c.parent.is_none()
                    && c.inline.is_some()
                    && !c.resolved
                    && !c.deleted
            });
            checks.push(Check::new(Rule::Threads, met(!open)));
        }
        match r.queue {
            Some(true) => checks.push(Check::new(Rule::InLine, Standing::Waiting)),
            Some(false) => checks.push(Check::new(Rule::Queue, Standing::Unmet)),
            None => {}
        }
        if r.no_rights {
            checks.push(Check::new(Rule::Permission, Standing::Unmet));
        }
        Some(MergeRules {
            checks,
            strategies: r.ways.clone(),
            may_bypass: r.bypass,
            auto_merge: None,
            may_edit: r.edits,
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Refusal {
    Says(String),
    Host(String),
}

pub const FAIL_ENV: &str = crate::env_var!("FAKE_FAIL");

/// `1,3`: the builds of these pull requests are of a commit they had before, and the newest has none.
pub const UNBUILT_ENV: &str = crate::env_var!("FAKE_UNBUILT");
pub const LATENCY_ENV: &str = crate::env_var!("FAKE_LATENCY");

pub fn measuring() -> bool {
    latency().is_some()
}

fn latency() -> Option<u64> {
    static MS: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *MS.get_or_init(|| std::env::var(LATENCY_ENV).ok().and_then(|v| v.parse().ok()).filter(|ms| *ms > 0))
}

pub const SAYS_ENV: &str = crate::env_var!("FAKE_SAYS");

fn teammate(id: u64, clock: u32) -> Vec<Comment> {
    let Ok(said) = std::env::var(SAYS_ENV) else { return Vec::new() };
    said.split(';')
        .filter_map(|one| {
            let (at, body) = one.split_once('=')?;
            let (who, place) = at.trim().split_once('@')?;
            let (path, line) = place.rsplit_once(':')?;
            Some((
                who.to_string(),
                InlineAnchor::line(path.to_string(), line.parse().ok(), None),
                body.trim(),
            ))
        })
        .enumerate()
        .map(|(i, (author, at, body))| Comment {
            id: comment_id(id, FIRST_TEAMMATE_COMMENT + i as u64),
            author,
            body: body.to_string(),
            created_on: FakeForge::stamp(clock),
            inline: Some(at),
            ..Default::default()
        })
        .collect()
}

pub const ORIGIN_ENV: &str = crate::env_var!("FAKE_ORIGIN");

pub const THEIRS_ENV: &str = crate::env_var!("FAKE_THEIRS");

pub(crate) fn arranged() -> Vec<(String, usize, Refusal)> {
    std::env::var(FAIL_ENV).map(|v| parse_arranged(&v)).unwrap_or_default()
}

fn parse_arranged(v: &str) -> Vec<(String, usize, Refusal)> {
    v.split(';')
        .filter_map(|one| {
            let (call, message) = one.split_once('=')?;
            let (call, nth) = match call.trim().split_once(':') {
                Some((c, n)) => (c, n.parse().ok()?),
                None => (call.trim(), 1),
            };
            Some((call.to_string(), nth, Refusal::Host(message.trim().to_string())))
        })
        .collect()
}

#[derive(Default)]
pub(crate) struct Gate(Mutex<(bool, bool)>, Condvar);

const FORGOTTEN: std::time::Duration = std::time::Duration::from_secs(120);

impl Gate {
    fn turn(&self, f: impl FnOnce(&mut (bool, bool))) {
        f(&mut self.0.lock().unwrap());
        self.1.notify_all();
    }

    fn until(&self, f: impl Fn(&(bool, bool)) -> bool) -> bool {
        let held = self.1.wait_timeout_while(self.0.lock().unwrap(), FORGOTTEN, |at| !f(at));
        !held.unwrap().1.timed_out()
    }

    fn wait(&self) {
        self.turn(|at| at.0 = true);
        if !self.until(|at| at.1) {
            self.turn(|at| at.1 = true);
        }
    }
}

pub struct Hold(Arc<Gate>);

impl Hold {
    pub fn came(&self) {
        assert!(self.0.until(|at| at.0), "the call never came");
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut forgotten = false;
        self.0.turn(|at| forgotten = std::mem::replace(&mut at.1, true));
        // Without this such a test passes, 120 s late: the host is slow for nothing that comes after.
        assert!(!forgotten || std::thread::panicking(), "what the test did waited for the call it held");
    }
}

fn slow(refusal: &Refusal) -> Option<std::time::Duration> {
    let Refusal::Host(m) = refusal else { return None };
    let secs = m.strip_prefix("slow")?.trim().parse::<f64>().ok()?;
    Some(std::time::Duration::from_secs_f64(secs))
}

pub(crate) fn refused(call: &str, refusal: Refusal, tracker: bool) -> anyhow::Error {
    let message = match refusal {
        Refusal::Says(m) => return anyhow!("{m}"),
        Refusal::Host(m) => m,
    };
    let timed_out = message.eq_ignore_ascii_case("timeout");
    if timed_out || message.eq_ignore_ascii_case("offline") {
        let detail =
            format!("fake {call}: {}", if timed_out { "no answer in time" } else { "no connection" });
        let host = if tracker { "Jira" } else { "the host" };
        return murdock_http::Transport { host, timed_out, detail }.into();
    }
    let status = message.split_whitespace().next().and_then(|s| s.parse::<u16>().ok()).filter(|s| *s >= 400);
    let Some(status) = status else { return anyhow!("{message}") };
    // The code is the answer's own, and is not in what a host says.
    let message = message.split_once(' ').map_or(message.as_str(), |(_, says)| says);
    let body = serde_json::json!({ "error": { "message": message }, "errorMessages": [message] }).to_string();
    let url = format!("fake://{call}");
    match tracker {
        false => anyhow::Error::new(murdock_bitbucket::HttpError { status, url, body }),
        true => anyhow::Error::new(murdock_jira::HttpError { status, url, body }),
    }
}

pub mod showcase;
mod talk;
mod team;

pub use team::{TEAM_ENV, team};

impl FakeForge {
    pub fn from_env(kind: ProviderKind) -> Self {
        match std::env::var(showcase::SEED_ENV).as_deref() {
            Ok("showcase") => showcase::seed(kind),
            Ok(file) if file.ends_with(".json") && talk::alone(file.as_ref()) => {
                let fake = Self::new(kind);
                fake.state.lock().unwrap().stacks = kind == ProviderKind::GitHub;
                fake.told(file.into())
            }
            Ok(file) if file.ends_with(".json") => showcase::seed(kind).told(file.into()),
            _ => Self::seeded(kind),
        }
        .on_origin(std::env::var_os(ORIGIN_ENV))
        .theirs(&std::env::var(THEIRS_ENV).unwrap_or_default())
    }

    fn theirs(self, said: &str) -> Self {
        for (who, branch, title) in said.split(';').filter_map(|one| {
            let (at, title) = one.split_once('=')?;
            let (who, branch) = at.trim().split_once('@')?;
            Some((who, branch, title.trim()))
        }) {
            let mut s = self.state.lock().unwrap();
            let me = |p: &PullRequest| p.reviewers.iter().find(|r| r.is_me).cloned();
            let (Some(me), Some(like)) = (s.prs.iter().find_map(me), s.prs.last().cloned()) else { break };
            let id = like.id + 1;
            s.prs.push(PullRequest {
                id,
                title: title.into(),
                description: String::new(),
                author: who.into(),
                author_is_me: false,
                state: PrState::Open,
                source_branch: branch.into(),
                destination_branch: "main".into(),
                reviewers: vec![me],
                reviewer_is_me: true,
                ..like
            });
        }
        self
    }

    fn on_origin(self, origin: Option<std::ffi::OsString>) -> Self {
        if let Some(origin) = origin {
            self.moves_refs(std::path::Path::new(&origin));
        }
        self
    }

    pub fn new(kind: ProviderKind) -> Self {
        let state = Mutex::new(State { kind: Some(kind), ..State::default() });
        Self { kind, state, slow: std::sync::atomic::AtomicBool::new(true), making: false }
    }

    /// Takes no file itself, as Bitbucket Cloud: files go through the connection's artifact adapter.
    pub fn through_adapter(self) -> Self {
        self.state.lock().unwrap().through_adapter = true;
        self
    }

    /// Keeps a pull request's attachments itself, as an adapter would on Bitbucket Cloud.
    pub fn with_attachments(self) -> Self {
        let mut s = self.state.lock().unwrap();
        (s.through_adapter, s.attaches) = (true, true);
        drop(s);
        self
    }

    pub fn attached(&self) -> Vec<Attached> {
        self.state.lock().unwrap().attached.clone()
    }

    /// A file somebody else put on a pull request.
    pub fn attach(&self, file: Attached) {
        self.state.lock().unwrap().attached.push(file);
    }

    /// The files put in Downloads, by name.
    pub fn downloads(&self) -> Vec<String> {
        self.state.lock().unwrap().downloads.keys().cloned().collect()
    }

    /// From here on the host does not take this member as a reviewer.
    pub fn leaves(&self, id: &str) {
        self.state.lock().unwrap().left.push(id.into());
    }

    /// As `REVIEWERS_ENV` says it.
    pub fn asks_by_default(&self, said: &str) {
        let mut s = self.state.lock().unwrap();
        s.default_reviewers = default_reviewers(&s, said);
    }

    pub fn sign_in(&self, who: crate::review::private::Owner) {
        self.state.lock().unwrap().who = Some(who);
    }

    pub fn arranged(self) -> Self {
        let mut s = self.state.lock().unwrap();
        s.calls.clear();
        s.failures.extend(arranged());
        s.required = std::env::var(RULES_ENV).ok().map(|said| required(&said));
        s.asked = std::env::var_os(WRITES_ENV).map(Into::into);
        s.keep = std::env::var_os(KEEP_ENV).map(Into::into);
        s.default_reviewers = default_reviewers(&s, &std::env::var(REVIEWERS_ENV).unwrap_or_default());
        drop(s);
        self.takes_files_as_told()
    }

    fn takes_files_as_told(self) -> Self {
        let mut s = self.state.lock().unwrap();
        let pictures = std::env::var(PICTURES_ENV).unwrap_or_default();
        s.attaches = pictures == "attachments";
        s.through_adapter = s.attaches
            || pictures == "adapter"
            || (pictures.is_empty() && self.kind == ProviderKind::Bitbucket);
        s.downloads_say = downloads_say();
        drop(s);
        self
    }

    fn for_repo(self, repo: &crate::config::RepoRef) -> Self {
        self.state.lock().unwrap().repo = Some(repo.clone());
        self
    }

    /// What Downloads answers from here on, as `DOWNLOADS_ENV` says it.
    pub fn downloads_say(&self, said: &str) {
        self.state.lock().unwrap().downloads_say = said.into();
    }

    /// The host's own answer to a call on Downloads, where it refuses one.
    fn downloads_open(&self, s: &State, writes: bool) -> Result<()> {
        let (workspace, repo) = s.place();
        let url = format!("https://api.bitbucket.org/2.0/repositories/{workspace}/{repo}/downloads");
        let refuse = |status, body: &str| {
            Err(murdock_bitbucket::HttpError { status, url: url.clone(), body: body.into() }.into())
        };
        let free = match s.downloads_say.split_once(':') {
            Some(("free", names)) => names.split(',').any(|w| w.trim().eq_ignore_ascii_case(&workspace)),
            _ => s.downloads_say == "free",
        };
        if free {
            return refuse(
                402,
                r#"{"type":"error","error":{"message":"A workspace on a Free plan does not support uploading or downloading files. Upgrade to a Standard or Premium plan"}}"#,
            );
        }
        if writes && s.downloads_say == "scope" {
            return refuse(
                403,
                r#"{"type":"error","error":{"message":"Your credentials lack one or more required privilege scopes.","detail":{"required":["write:repository:bitbucket"],"granted":["write:pullrequest:bitbucket"]}}}"#,
            );
        }
        Ok(())
    }

    fn attachments(&self, call: &'static str) -> Result<Turn<'_>> {
        let s = self.tick(call)?;
        if !s.attaches {
            let says = "no artifact adapter";
            return Err(
                crate::artifact_files::Refused::new(crate::artifact_files::Kind::Unsupported, says).into()
            );
        }
        Ok(s)
    }

    fn rules(&self, s: &State, read: &PullRequest) -> Option<MergeRules> {
        let mut rules = s.rules(read.id)?;
        if self.kind == ProviderKind::GitLab && rules.checks.iter().any(|c| c.rule == Rule::Builds) {
            let on = s.scheduled.contains_key(&read.id);
            let as_read = s.prs.iter().any(|p| {
                p.id == read.id
                    && p.state == PrState::Open
                    && !p.draft
                    && p.destination_branch == read.destination_branch
                    && is_on(s, p, read.source_commit.as_deref())
            });
            rules.auto_merge = (on || as_read).then_some(on);
        }
        Some(rules)
    }

    pub fn seeded(kind: ProviderKind) -> Self {
        let f = Self::new(kind);
        f.slow.store(false, std::sync::atomic::Ordering::Relaxed);
        let a = f
            .create_pr(&CreatePr {
                title: "KAN-2 Add the thing".into(),
                description: "Why the thing is needed. Follows KAN-1.".into(),
                ..opens("feature-a", "main")
            })
            .unwrap();
        let b = CreatePr { title: "KAN-3 Use the thing".into(), ..opens("feature-b", "feature-a") };
        let b = f.create_pr(&b).unwrap();
        for (branch, title, state) in [
            ("fix-login-redirect", "Fix the login redirect", PrState::Merged),
            ("second-cache", "Try a second cache", PrState::Declined),
        ] {
            f.create_pr(&CreatePr { title: title.into(), ..opens(branch, "main") }).unwrap();
            f.set_state(branch, state);
        }
        f.comment(Posting::new(), a.id, "Looks good overall.", &CommentOn::Change).unwrap();
        let pipeline = |n: u32, branch: &str, state, description: Option<&str>| Build {
            links: Vec::new(),
            ran_on: None,
            name: format!("Pipeline #{n} for {branch}"),
            state,
            url: Some(format!("https://example.invalid/pipelines/{n}")),
            description: description.map(Into::into),
            updated_on: "2026-01-01T00:10:00+00:00".into(),
        };
        f.set_builds(
            a.id,
            vec![
                pipeline(480, "feature-a", BuildState::Passed, None),
                Build {
                    links: Vec::new(),
                    ran_on: None,
                    name: "Lint".into(),
                    state: BuildState::Passed,
                    url: Some("https://example.invalid/pipelines/481".into()),
                    description: None,
                    updated_on: "2026-01-01T00:09:00+00:00".into(),
                },
            ],
        );
        f.set_builds(
            b.id,
            vec![pipeline(482, "feature-b", BuildState::Failed, Some("2 of 118 tests failed"))],
        );
        f.slow.store(true, std::sync::atomic::Ordering::Relaxed);
        f
    }

    /// The repository is set to delete each branch that merges.
    pub fn deletes_what_merges(&self) {
        self.state.lock().unwrap().deletes_itself = true;
    }

    pub fn require(&self, said: &str) {
        self.state.lock().unwrap().required = Some(required(said));
    }

    fn answer<T>(mut s: Turn<'_>, call: &str, out: Result<T>) -> Result<T> {
        if out.is_ok() {
            s.writes.push(call.to_string());
        }
        match s.ends.take() {
            None => out,
            Some(how) if how == "lost stop" => {
                drop(s);
                std::panic::resume_unwind(Box::new("the sender stopped"));
            }
            Some(_) => Err(refused(call, Refusal::Host("timeout".into()), false)),
        }
    }

    /// A merge as the host answers it. `refuse_next(call, n, WORDS)` chooses the answer (`lost`: none
    /// in time, `later`: taken and not merged yet, else done) and when it lands (`late`: a few calls
    /// on, `never`, else at once). `unfinished` is `later never`.
    fn take_merge(
        &self,
        mut s: Turn<'_>,
        call: &str,
        top: u64,
        group: bool,
        req: &MergeRequest,
    ) -> Result<MergeAnswer> {
        let host = self.kind.label();
        if s.pending.iter().any(|(_, at, ..)| *at == top) {
            return Ok(MergeAnswer::Later(format!("{host} is still merging #{top}.")));
        }
        let how = s.ends.take().unwrap_or_default();
        let has = |word: &str| how.split_whitespace().any(|w| w == word);
        let never = has("never") || has("unfinished");
        if never || has("late") {
            let due = (!never).then(|| s.clock + 3);
            s.pending.push((due, top, group, req.clone()));
        } else {
            merge_now(&mut s, top, group, req)?;
        }
        s.writes.push(call.to_string());
        if has("lost") && has("stop") {
            drop(s);
            std::panic::resume_unwind(Box::new("the sender stopped"));
        }
        if has("lost") {
            return Err(refused(call, Refusal::Host("timeout".into()), false));
        }
        if has("later") || has("unfinished") {
            return Ok(MergeAnswer::Later(format!("{host} took #{top} but has not merged it yet.")));
        }
        Ok(MergeAnswer::Done)
    }

    /// A write the host made and whose answer was lost (`refuse_next(call, n, "lost")`).
    fn kept<T>(mut s: Turn<'_>, call: &str, out: Result<T>) -> Result<T> {
        if out.is_ok() {
            s.writes.push(call.to_string());
        }
        match s.ends.take() {
            Some(_) if out.is_ok() => Err(refused(call, Refusal::Host("timeout".into()), false)),
            _ => out,
        }
    }

    pub fn comments_of(&self, id: u64) -> Vec<Comment> {
        self.state.lock().unwrap().comments.iter().filter(|c| pr_of_comment(c.id) == id).cloned().collect()
    }

    /// Edited on the host's page, with no call of ours.
    pub fn edits_comment(&self, comment: u64, body: &str) {
        let mut s = self.state.lock().unwrap();
        s.comments.iter_mut().filter(|c| c.id == comment).for_each(|c| c.body = body.into());
    }

    pub fn writes(&self) -> Vec<String> {
        self.state.lock().unwrap().writes.clone()
    }

    /// `text` as this host is sent it, by the one way Bitbucket's own client has to make it.
    fn sent(&self, text: &str) -> Result<String> {
        Ok(match self.kind.draws_charts() {
            true => text.to_string(),
            false => charts::sent(text)?.into(),
        })
    }

    fn sent_bare(&self, text: &str) -> String {
        if self.kind.draws_charts() { text.to_string() } else { charts::left_out(text).into() }
    }

    fn sent_merge(&self, req: &MergeRequest) -> MergeRequest {
        let message = req.message.as_deref().map(|m| self.sent_bare(m));
        MergeRequest { message, ..req.clone() }
    }

    fn opened(&self, req: &CreatePr, ids: &[&str]) -> Result<Asked> {
        let mut s = self.tick("create_pr")?;
        let req = &CreatePr {
            title: self.sent_bare(&req.title),
            description: self.sent(&req.description)?,
            ..req.clone()
        };
        if s.prs.iter().any(|p| p.is_of(&req.source_branch) && p.state == PrState::Open) {
            bail!("a pull request from {} is already open", req.source_branch);
        }
        let mut pr = new_pr(&s, req);
        pr.draft &= std::env::var(DRAFTS_ENV).is_err();
        s.prs.push(pr.clone());
        s.told_stay.extend(req.stays.then(|| req.source_branch.clone()));
        let asked = ask(&mut s, pr.id, ids);
        Self::kept(s, "create_pr", asked)
    }

    fn tick(&self, call: &'static str) -> Result<Turn<'_>> {
        if let Some(ms) = latency().filter(|_| self.slow.load(std::sync::atomic::Ordering::Relaxed)) {
            crate::trace::count_http();
            tracing::debug!(target: "murdock::http", call, "fake {call} start");
            std::thread::sleep(std::time::Duration::from_millis(ms));
            crate::trace::http_took(ms as u128);
            tracing::debug!(target: "murdock::http", call, "fake {call} end");
        }
        if !self.making {
            team::away()?;
        }
        let wrote = !READS.contains(&call);
        let mut s = self.state.lock().unwrap();
        s.read_kept();
        *s.calls.entry(call).or_default() += 1;
        s.clock += 1;
        let count = s.calls[call];
        if let Some(file) = s.asked.as_ref().filter(|_| wrote) {
            use std::io::Write as _;
            let mut log = std::fs::OpenOptions::new().create(true).append(true).open(file)?;
            writeln!(log, "{call}")?;
        }
        if let Some(ix) = s.befores.iter().position(|(c, at, _)| c == call && *at == count) {
            let (_, _, then) = s.befores.remove(ix);
            drop(s);
            then();
            s = self.state.lock().unwrap();
        }
        if let Some(ix) = s.holds.iter().position(|(c, at, _)| c == call && *at == count) {
            let (_, _, gate) = s.holds.remove(ix);
            drop(s);
            gate.wait();
            return Ok(Turn::new(self.state.lock().unwrap(), wrote));
        }
        if let Some(ix) = s.failures.iter().position(|(c, at, _)| c == call && *at == count) {
            let (_, _, refusal) = s.failures.remove(ix);
            if let Some(wait) = slow(&refusal) {
                drop(s);
                std::thread::sleep(wait);
                return Ok(Turn::new(self.state.lock().unwrap(), wrote));
            }
            match &refusal {
                Refusal::Host(m) if m == "stop" => {
                    drop(s);
                    std::panic::resume_unwind(Box::new("the sender stopped"));
                }
                Refusal::Host(m) if ["merge", "merge_stack"].contains(&call) && ends_a_merge(m) => {
                    s.ends = Some(m.clone());
                }
                Refusal::Host(m) if m.starts_with("lost") => {
                    if ![
                        "comment",
                        "update_comment",
                        "approve",
                        "request_changes",
                        "create_pr",
                        "decline",
                        "update_pr_destination",
                        "set_reviewers",
                        "link_stack",
                    ]
                    .contains(&call)
                    {
                        return Err(refused(call, Refusal::Host("timeout".into()), false));
                    }
                    s.ends = Some(m.clone());
                }
                _ => return Err(refused(call, refusal, false)),
            }
        }
        let lands = !s.scheduled.is_empty() || !s.pending.is_empty();
        let mut s = Turn::new(s, wrote || lands);
        s.see_pushes();
        let now = s.clock;
        let due = |at: &usize| s.pending[*at].0.is_some_and(|due| due <= now);
        for at in (0..s.pending.len()).rev().filter(due).collect::<Vec<_>>() {
            let (_, top, group, req) = s.pending.remove(at);
            // Late, the host does what it would have done at once, or nothing if it no longer can.
            let _ = merge_now(&mut s, top, group, &req);
        }
        for id in s.scheduled.keys().copied().collect::<Vec<_>>() {
            let (into, req) = &s.scheduled[&id];
            let unchanged = s.prs.iter().any(|p| {
                p.id == id
                    && p.state == PrState::Open
                    && p.destination_branch == *into
                    && is_on(&s, p, req.head.as_deref())
            });
            if !unchanged {
                s.scheduled.remove(&id);
            } else if s.rules(id).is_some_and(|r| r.refusal().is_none()) {
                let (_, req) = s.scheduled.remove(&id).unwrap();
                land_alone(&mut s, id, &req)?;
            }
        }
        Ok(s)
    }

    pub fn refuse_next(&self, call: &'static str, nth: usize, message: &str) {
        let mut s = self.state.lock().unwrap();
        let so_far = s.calls.get(call).copied().unwrap_or(0);
        s.failures.push((call.to_string(), so_far + nth, Refusal::Host(message.to_string())));
    }

    /// Run `then` just before the `nth` next `call` is answered: what a teammate does meanwhile.
    pub fn before_next(&self, call: &'static str, nth: usize, then: impl FnOnce() + Send + 'static) {
        let mut s = self.state.lock().unwrap();
        let so_far = s.calls.get(call).copied().unwrap_or(0);
        s.befores.push((call.to_string(), so_far + nth, Box::new(then)));
    }

    /// Bitbucket, once it answers a decline and keeps no reason.
    pub fn drops_why(&self) {
        self.state.lock().unwrap().drops_why = true;
    }

    /// A host that links stacked pull requests (`Capabilities::merges_stacks`).
    pub fn links_stacks(&self) {
        self.state.lock().unwrap().stacks = true;
    }

    /// The pull requests there now are in no stack.
    pub fn unlink(&self) {
        self.state.lock().unwrap().prs.iter_mut().for_each(|p| p.stack = None);
    }

    /// A pull request someone else opened, without a call of ours to count.
    pub fn open_as(&self, author: &str, source: &str, destination: &str) -> u64 {
        let mut s = self.state.lock().unwrap();
        let req = CreatePr { title: format!("{author}'s work"), ..opens(source, destination) };
        let mut pr = new_pr(&s, &req);
        pr.author = author.into();
        pr.author_is_me = false;
        s.prs.push(pr.clone());
        pr.id
    }

    /// One of mine, also where another is open from `source`: a host takes that onto another branch.
    pub fn open_another(&self, source: &str, destination: &str) -> u64 {
        let mut s = self.state.lock().unwrap();
        let pr = new_pr(&s, &opens(source, destination));
        s.prs.push(pr.clone());
        pr.id
    }

    /// One of theirs from a branch of that name in the author's fork.
    pub fn open_from_fork(&self, author: &str, source: &str, destination: &str) -> u64 {
        let id = self.open_as(author, source, destination);
        let mut s = self.state.lock().unwrap();
        with_pr(&mut s, id, |p| p.from_fork = true).expect("just opened");
        id
    }

    /// The one `id` ended so, long ago.
    pub fn ended(&self, id: u64, state: PrState, at: &str) {
        let mut s = self.state.lock().unwrap();
        with_pr(&mut s, id, |p| (p.state, p.source_commit) = (state, Some(at.into()))).expect("opened");
    }

    /// Somebody deletes the merged `branch` on the host.
    pub fn deletes(&self, branch: &str) {
        let mut s = self.state.lock().unwrap();
        let merged = s.prs.iter().rfind(|p| p.is_of(branch) && p.state == PrState::Merged).cloned();
        if let Some(origin) = &s.origin {
            let name = format!("refs/heads/{branch}");
            let _ = git_there(origin, &["update-ref", "-d", &name]);
        }
        if let Some(merged) = merged {
            branch_gone(&mut s, &merged, false);
        }
    }

    pub fn hold_next(&self, call: &'static str) -> Hold {
        let mut s = self.state.lock().unwrap();
        let so_far = s.calls.get(call).copied().unwrap_or(0);
        let gate = Arc::new(Gate::default());
        s.holds.push((call.to_string(), so_far + 1, gate.clone()));
        Hold(gate)
    }

    pub fn fail_next(&self, call: &'static str, nth: usize, message: &str) {
        let mut s = self.state.lock().unwrap();
        let so_far = s.calls.get(call).copied().unwrap_or(0);
        s.failures.push((call.to_string(), so_far + nth, Refusal::Says(message.to_string())));
    }

    /// Nothing arranged fails any more.
    pub fn forget_failures(&self) {
        self.state.lock().unwrap().failures.clear();
    }

    /// Nobody acts just before a call any more.
    pub fn forget_befores(&self) {
        self.state.lock().unwrap().befores.clear();
    }

    /// Every pull request, with no call of ours to count.
    pub fn all_now(&self) -> Vec<PullRequest> {
        self.state.lock().unwrap().prs.clone()
    }

    /// How often each call that writes was asked for, answered or not.
    pub fn asked_to_write(&self) -> std::collections::BTreeMap<&'static str, usize> {
        let s = self.state.lock().unwrap();
        s.calls.iter().filter(|(c, _)| !READS.contains(c)).map(|(c, n)| (*c, *n)).collect()
    }

    pub fn calls(&self, call: &str) -> usize {
        self.state.lock().unwrap().calls.get(call).copied().unwrap_or(0)
    }

    /// Everything it was asked and told.
    pub fn calls_in_all(&self) -> usize {
        self.state.lock().unwrap().calls.values().sum()
    }

    pub fn declined(&self) -> Vec<u64> {
        self.state.lock().unwrap().declined.clone()
    }

    pub fn merge_words(&self) -> Vec<Option<String>> {
        self.state.lock().unwrap().merge_words.clone()
    }

    pub fn asked_to_wait(&self) -> Vec<(u64, MergeRequest)> {
        self.state.lock().unwrap().asked_to_wait.clone()
    }

    pub fn merges(&self) -> Vec<(u64, MergeStrategy)> {
        self.state.lock().unwrap().merges.clone()
    }

    pub fn says_no_head(&self) {
        self.state.lock().unwrap().headless = true;
    }

    pub fn moves_refs(&self, origin: &std::path::Path) {
        self.state.lock().unwrap().origin = Some(origin.to_path_buf());
    }

    pub fn merge_heads(&self) -> Vec<Option<String>> {
        self.state.lock().unwrap().merge_heads.clone()
    }

    pub fn set_shared(&self, names: &[&str]) {
        self.state.lock().unwrap().shared = names.iter().map(|s| s.to_string()).collect();
    }

    /// It cannot say which branches it protects.
    pub fn shared_unknown(&self) {
        self.state.lock().unwrap().shared_unknown = true;
    }

    /// The branches it was told to leave as their pull request opened.
    pub fn told_stay(&self) -> Vec<String> {
        self.state.lock().unwrap().told_stay.clone()
    }

    /// The commit pull request `id` is at.
    pub fn set_head(&self, id: u64, head: &str) {
        with_pr(&mut self.state.lock().unwrap(), id, |p| p.source_commit = Some(head.into()))
            .expect("known pr");
    }

    pub fn set_strategies(&self, strategies: &[MergeStrategy]) {
        self.state.lock().unwrap().strategies = Some(strategies.to_vec());
    }

    pub fn set_state(&self, branch: &str, state: PrState) {
        let mut s = self.state.lock().unwrap();
        s.prs.iter_mut().find(|p| p.source_branch == branch).expect("known branch").state = state;
    }

    /// Where the pull request points, changed by the host itself: a linked one keeps its stack, which
    /// lands there from then on, as when GitHub moves a stack whose base branch was deleted.
    pub fn set_destination(&self, branch: &str, onto: &str) {
        let mut s = self.state.lock().unwrap();
        let pr = s.prs.iter_mut().rev().find(|p| p.source_branch == branch).expect("pr");
        pr.destination_branch = onto.to_string();
        if let Some(n) = pr.stack.as_ref().map(|g| g.number) {
            let members = s.prs.iter_mut().filter_map(|p| p.stack.as_mut()).filter(|g| g.number == n);
            members.for_each(|g| g.base = onto.to_string());
        }
    }

    pub fn set_draft(&self, branch: &str, draft: bool) {
        let mut s = self.state.lock().unwrap();
        s.prs.iter_mut().find(|p| p.source_branch == branch).expect("known branch").draft = draft;
    }

    /// What somebody writes of `id` on the host's page.
    pub fn edits(&self, id: u64, edit: impl FnOnce(&mut PullRequest)) {
        with_pr(&mut self.state.lock().unwrap(), id, edit).expect("known pr");
    }

    /// The date the host gives `id` from now on: only a host kept in a file moves it by itself.
    pub fn moved_at(&self, id: u64, at: &str) {
        with_pr(&mut self.state.lock().unwrap(), id, |p| p.updated_on = at.to_string()).expect("known pr");
    }

    pub fn set_author(&self, branch: &str, author: &str) {
        let mut s = self.state.lock().unwrap();
        let pr = s.prs.iter_mut().find(|p| p.source_branch == branch).expect("known branch");
        pr.author = author.to_string();
        pr.author_is_me = false;
    }

    pub fn set_stack(&self, branch: &str, at: HostStack) {
        let mut s = self.state.lock().unwrap();
        s.prs.iter_mut().filter(|p| p.source_branch == branch).for_each(|p| p.stack = Some(at.clone()));
    }

    pub fn set_source_url(&self, branch: &str, url: &str) {
        let mut s = self.state.lock().unwrap();
        s.prs.iter_mut().filter(|p| p.source_branch == branch).for_each(|p| {
            p.source_url = Some(url.into());
            p.from_fork = true;
        });
    }

    pub fn set_source_commit(&self, branch: &str, sha: &str) {
        let mut s = self.state.lock().unwrap();
        let pr = s.prs.iter_mut().find(|p| p.source_branch == branch).expect("known branch");
        pr.source_commit = Some(crate::git::twelve(sha).to_string());
    }

    pub fn set_merge_commit(&self, branch: &str, sha: &str) {
        let mut s = self.state.lock().unwrap();
        let pr = s.prs.iter_mut().find(|p| p.source_branch == branch).expect("known branch");
        pr.merge_commit = Some(crate::git::twelve(sha).to_string());
    }

    pub fn ci_per_commit(&self, takes: u32) {
        self.state.lock().unwrap().ci = Some(std::cell::RefCell::new(Ci { takes, ..Ci::default() }));
    }

    /// The build of `commit` is run again, and stays at `state`.
    pub fn build_ran_again(&self, commit: &str, state: BuildState) {
        self.state.lock().unwrap().ci.as_ref().unwrap().borrow_mut().ends.insert(commit.into(), state);
    }

    /// From here on a new commit has no build for a while, as on a host that is slow to start one.
    pub fn builds_start_late(&self, after: u32) {
        self.state.lock().unwrap().ci.as_ref().unwrap().borrow_mut().late = after;
    }

    pub fn name_builds(&self, named: &str) {
        self.state.lock().unwrap().ci.as_ref().unwrap().borrow_mut().named = named.into();
    }

    pub fn ran(&self) -> Vec<String> {
        self.state.lock().unwrap().ci.as_ref().map(|c| c.borrow().ran.clone()).unwrap_or_default()
    }

    pub fn passed(&self) -> Vec<String> {
        self.ran_at().into_iter().filter(|(_, _, passed)| *passed <= self.clock()).map(|(c, ..)| c).collect()
    }

    /// (commit, clock it started at, clock it passes at)
    pub fn ran_at(&self) -> Vec<(String, u32, u32)> {
        let s = self.state.lock().unwrap();
        let Some(ci) = s.ci.as_ref().map(|c| c.borrow()) else { return Vec::new() };
        ci.ran.iter().map(|c| (c.clone(), ci.started[c], ci.started[c] + ci.takes + 1)).collect()
    }

    fn clock(&self) -> u32 {
        self.state.lock().unwrap().clock
    }

    pub fn posted(&self) -> BTreeMap<String, Vec<Build>> {
        let s = self.state.lock().unwrap();
        let Some(ci) = s.ci.as_ref().map(|c| c.borrow()) else { return BTreeMap::new() };
        ci.posted.iter().map(|(c, all)| (c.clone(), all.values().cloned().collect())).collect()
    }

    pub fn push_after_merge(&self, nth: usize, branch: &str, file: &str) {
        self.state.lock().unwrap().teammate_pushes_after_merge.push((
            nth,
            branch.to_string(),
            file.to_string(),
        ));
    }

    pub fn set_run(&self, run: super::CiRun) {
        self.state.lock().unwrap().run = Some(run);
    }

    /// Whether the builds `id` has are of a commit it had before, and its newest has none.
    pub fn newest_has_no_build(&self, id: u64, none: bool) {
        let mut s = self.state.lock().unwrap();
        _ = if none { s.unbuilt.insert(id) } else { s.unbuilt.remove(&id) };
    }

    pub fn set_builds(&self, id: u64, builds: Vec<Build>) {
        self.state.lock().unwrap().builds.insert(id, builds);
    }

    /// Playing GitHub: `author` puts up a version of artifact `name` on pull request `id`, as the
    /// newest of that name.
    pub fn artifact_as(&self, author: &str, id: u64, name: &str, body: &str) {
        let mut s = self.state.lock().unwrap();
        let made = super::artifacts::Artifact {
            name: name.into(),
            kind: super::artifacts::Kind::of(name.as_ref()),
            body: body.into(),
            commit: None,
            author: author.into(),
            author_id: Some(author.into()),
            updated: FakeForge::stamp(s.clock),
            page: None,
            comment: None,
            mine: false,
        };
        s.put(id, made);
    }

    pub fn comment_as(&self, author: &str, id: u64, body: &str, inline: Option<InlineAnchor>) -> Comment {
        self.tick("comment").and_then(|mut s| s.said(author, id, body, inline, None)).expect("known pr")
    }

    pub fn pr(&self, branch: &str) -> PullRequest {
        let s = self.state.lock().unwrap();
        let found = s.prs.iter().find(|p| p.is_of(branch));
        found.or_else(|| s.prs.iter().find(|p| p.source_branch == branch)).expect("known branch").clone()
    }

    fn stamp(clock: u32) -> String {
        format!("2026-01-01T00:{:02}:{:02}+00:00", clock / 60, clock % 60)
    }
}

fn mine(p: &mut PullRequest) -> &mut Reviewer {
    if !p.reviewers.iter().any(|r| r.is_me) {
        p.reviewers.push(reviewer("me", "me"));
    }
    p.reviewers.iter_mut().find(|r| r.is_me).expect("just added")
}

fn with_pr<T>(s: &mut State, id: u64, f: impl FnOnce(&mut PullRequest) -> T) -> Result<T> {
    let pr = s
        .prs
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or_else(|| super::github::HttpError { status: 404, message: format!("no PR #{id}") })?;
    Ok(f(pr))
}

impl Forge for FakeForge {
    fn kind(&self) -> ProviderKind {
        self.kind
    }

    fn my_id(&self) -> Option<String> {
        Some("me".into())
    }

    fn me(&self) -> Option<super::Person> {
        let name = self.state.lock().unwrap().me.clone().unwrap_or_else(|| "me".into());
        Some(super::Person { name, avatar: None })
    }

    fn owner(&self) -> crate::review::private::Owner {
        let who = self.state.lock().unwrap().who.clone();
        who.unwrap_or_else(|| crate::review::private::Owner::made_up("me"))
    }

    fn file_scope(&self) -> Option<crate::artifact_files::Scope> {
        let s = self.state.lock().unwrap();
        let (workspace, repo) = s.place();
        (!s.attaches).then(|| crate::artifact_files::Scope {
            forge: self.kind.to_string(),
            workspace,
            repo,
            ..Default::default()
        })
    }

    fn capabilities(&self) -> Capabilities {
        let strategies = self.state.lock().unwrap().strategies.clone();
        let caps = match strategies {
            Some(merge_strategies) => Capabilities { merge_strategies, ..Capabilities::default() },
            None => Capabilities::default(),
        };
        let skip_ci = (self.kind == ProviderKind::Bitbucket).then_some("[skip ci]");
        let merges_stacks = self.state.lock().unwrap().stacks;
        let merge_after_squash =
            self.kind == ProviderKind::GitLab && caps.merge_strategies.contains(&MergeStrategy::MergeCommit);
        Capabilities {
            deletes_source_on_merge: self.kind != ProviderKind::GitHub,
            authors_approve: self.kind == ProviderKind::GitLab,
            rerequests: self.kind == ProviderKind::GitHub,
            skip_ci,
            decline_takes_why: self.kind == ProviderKind::Bitbucket,
            merges_stacks,
            merge_after_squash,
            ..caps
        }
    }

    fn shared_branches(&self) -> Result<Vec<String>> {
        let s = self.tick("shared_branches")?;
        anyhow::ensure!(!s.shared_unknown, "503 the host does not say which branches it protects");
        Ok(s.shared.clone())
    }

    fn link_stack(&self, ids: &[u64], base: &str) -> Result<bool> {
        let mut s = self.tick("link_stack")?;
        let mut line = Vec::with_capacity(ids.len());
        for &id in ids {
            let pr = s.prs.iter().find(|p| p.id == id).with_context(|| format!("404 no PR #{id}"))?;
            line.push(super::Linkable {
                id,
                open: pr.state == PrState::Open,
                into: pr.destination_branch.clone(),
                branch: pr.source_branch.clone(),
                stack: pr.stack.as_ref().map(|g| g.number),
            });
        }
        let held = |n| {
            let member = s.prs.iter().find(|p| p.stack.as_ref().is_some_and(|g| g.number == n));
            s.group_of(member.context("404 no such stack")?.id)
        };
        let (group, new) = super::to_link("GitHub", &line, base, held)?;
        if new.is_empty() {
            return Ok(false);
        }
        let number = group.unwrap_or_else(|| {
            s.prs.iter().filter_map(|p| p.stack.as_ref().map(|g| g.number)).max().unwrap_or(0) + 1
        });
        let size = ids.len() as u32;
        for (i, &id) in ids.iter().enumerate() {
            let at = HostStack { number, position: i as u32 + 1, size, base: base.to_string() };
            with_pr(&mut s, id, |p| p.stack = Some(at))?;
        }
        Self::answer(s, "link_stack", Ok(true))
    }

    fn group_of(&self, id: u64) -> Result<Option<super::HostGroup>> {
        let s = self.tick("group_of")?;
        if !s.stacks {
            return Ok(None);
        }
        s.group_of(id).map(Some)
    }

    /// As GitHub merges a stack: the top takes every open one under it, into the stack's base, or none.
    fn merge_stack(&self, top: u64, req: &MergeRequest) -> Result<MergeAnswer> {
        let s = self.tick("merge_stack")?;
        self.take_merge(s, "merge_stack", top, true, &self.sent_merge(req))
    }

    fn list_open_prs(&self) -> Result<Vec<PullRequest>> {
        let s = self.tick("list_open_prs")?;
        Ok(s.prs.iter().filter(|p| p.state == PrState::Open).map(|p| read_out(&s, p)).collect())
    }

    fn list_prs(&self, filter: &super::filter::Filter, limit: usize) -> Result<Vec<PullRequest>> {
        let s = self.tick("list_prs")?;
        let mut prs: Vec<PullRequest> =
            s.prs.iter().filter(|p| filter.matches(p)).map(|p| read_out(&s, p)).collect();
        prs.sort_by(|a, b| b.updated_on.cmp(&a.updated_on).then(b.id.cmp(&a.id)));
        prs.truncate(limit);
        Ok(prs)
    }

    fn pr_for_branch(&self, branch: &str) -> Result<Option<PullRequest>> {
        let s = self.tick("pr_for_branch")?;
        Ok(of_branch(&s.prs, branch).map(|p| read_out(&s, &p)))
    }

    fn prs_for_branches(&self, branches: &[&str]) -> Result<HashMap<String, PullRequest>> {
        let s = self.tick("prs_for_branches")?;
        let mut out = HashMap::new();
        for b in branches {
            out.extend(of_branch(&s.prs, b).map(|p| ((*b).to_string(), read_out(&s, &p))));
        }
        Ok(out)
    }

    fn prs_updated_since(&self, _since: u64) -> Result<Option<Vec<PullRequest>>> {
        let s = self.tick("prs_updated_since")?;
        let mut prs: Vec<PullRequest> = s.prs.iter().map(|p| read_out(&s, p)).collect();
        prs.sort_by(|a, b| b.updated_on.cmp(&a.updated_on).then(b.id.cmp(&a.id)));
        Ok(Some(prs))
    }

    fn get_pr(&self, id: u64) -> Result<PullRequest> {
        let mut s = self.tick("get_pr")?;
        let head = origin_head(&s, id);
        with_pr(&mut s, id, |p| {
            if head.is_some() {
                p.source_commit = head;
            }
            p.clone()
        })
        .map(|mut p| {
            if s.headless {
                p.source_commit = None;
            }
            p
        })
    }

    fn comments(&self, id: u64) -> Result<Vec<Comment>> {
        let mut s = self.tick("comments")?;
        talk::catch_up(&mut s);
        let mut mine: Vec<Comment> =
            s.comments.iter().filter(|c| pr_of_comment(c.id) == id).cloned().collect();
        if s.calls["comments"] > 1 && id == 1 {
            mine.extend(teammate(id, s.clock));
        }
        Ok(mine)
    }

    fn ci_run(&self, id: &str) -> Result<super::CiRun> {
        if let Some(run) = &self.tick("ci_run")?.run {
            return Ok(run.clone());
        }
        let state = match id.split(':').next() {
            Some("fail") => BuildState::Failed,
            Some("run") => BuildState::Running,
            _ => BuildState::Passed,
        };
        let done = state != BuildState::Running;
        Ok(super::CiRun {
            id: id.into(),
            name: "Pipeline #1".into(),
            state,
            done,
            url: Some("https://ci.example/1".into()),
            steps: vec![super::CiStep {
                id: "s1".into(),
                name: "build".into(),
                state,
                done,
                seconds: Some(42),
            }],
        })
    }

    fn ci_log(&self, id: &str, step: &str) -> Result<String> {
        let mut s = self.tick("ci_log")?;
        if let Some(st) = s.run.as_mut().and_then(|r| r.steps.iter_mut().find(|x| x.id == step)) {
            // It ends the moment a part of its log is read.
            let whole = std::mem::replace(&mut st.done, true);
            return Ok(if whole { "compiled\nok" } else { "compiled" }.into());
        }
        Ok(if id.starts_with("fail") {
            "compiled\nrunning 2 tests\ntest cache::reads ... ok\ntest cache::expires ... FAILED\nerror: 1 test failed".into()
        } else {
            "compiled\nok".into()
        })
    }

    fn ci_run_of(&self, b: &Build) -> Result<Option<String>> {
        let what = match b.state {
            BuildState::Failed | BuildState::Stopped => "fail",
            BuildState::Running => "run",
            _ => "pass",
        };
        Ok(b.url.as_ref().map(|u| format!("{what}:{u}")))
    }

    fn ci_tests(&self, id: &str, step: Option<&str>) -> Result<Vec<super::TestFailure>> {
        if let Some(run) = &self.tick("ci_tests")?.run {
            let failed = run.steps.iter().filter(|s| s.state == BuildState::Failed);
            let of = |s: &super::CiStep| (s.name.clone(), format!("{} of {}", s.name, run.id));
            return Ok(failed
                .map(of)
                .map(|(step, name)| super::TestFailure { step, name, message: None, at: None })
                .collect());
        }
        if !id.starts_with("fail") || step.is_some_and(|s| s != "build" && s != "s1") {
            return Ok(Vec::new());
        }
        Ok(vec![super::TestFailure {
            step: "build".into(),
            name: "cache::expires".into(),
            message: Some("assertion `left == right` failed\n  left: 2\n right: 1".into()),
            at: Some("src/cache.rs:14".into()),
        }])
    }

    fn can_rerun(&self, b: &Build) -> bool {
        b.url.is_some()
    }

    fn rerun_build(&self, b: &Build) -> Result<()> {
        let mut s = self.tick("rerun_build")?;
        let mut found = false;
        for run in s.builds.values_mut().flatten().filter(|r| r.url.is_some() && r.url == b.url) {
            run.state = BuildState::Running;
            found = true;
        }
        anyhow::ensure!(found, "no such build");
        Ok(())
    }

    fn builds(&self, id: u64) -> Result<Vec<Build>> {
        let s = self.tick("builds")?;
        if self.kind == ProviderKind::GitHub && s.is_unbuilt(id) {
            return Ok(Vec::new());
        }
        let mut out = s.runs(id);
        if s.ci.is_none() {
            let on = if s.is_unbuilt(id) { Some("0".repeat(40)) } else { s.head_of(id) };
            out.iter_mut().for_each(|b| b.ran_on = on.clone().map(RanOn::Commit));
        }
        // GitHub lists the head's alone (`built_before`).
        if let Some(ci) = s.ci.as_ref().filter(|_| self.kind != ProviderKind::GitHub) {
            let mut ci = ci.borrow_mut();
            let head = s.head_of(id);
            let earlier_heads: Vec<String> = ci
                .heads_seen
                .get(&id)
                .into_iter()
                .flatten()
                .filter(|h| Some(*h) != head.as_ref())
                .cloned()
                .collect();
            for h in earlier_heads {
                out.extend(s.statuses_of(&mut ci, &h));
            }
        }
        Ok(out)
    }

    fn commit_builds(&self, id: u64, sha: &str) -> Result<Vec<Build>> {
        let s = self.tick("builds")?;
        let Some(ci) = &s.ci else {
            let at_head = s.head_of(id).is_none_or(|head| crate::git::same_commit(&head, sha));
            return Ok(if at_head && !s.is_unbuilt(id) { s.runs(id) } else { Vec::new() });
        };
        let mut ci = ci.borrow_mut();
        if s.head_of(id).as_deref() == Some(sha) {
            return Ok(s.pipeline(&mut ci, id));
        }
        Ok(s.statuses_of(&mut ci, sha))
    }

    fn built_before(&self, id: u64, sha: &str) -> Result<bool> {
        if self.kind != ProviderKind::GitHub {
            return Ok(false);
        }
        let s = self.tick("built_before")?;
        if s.is_unbuilt(id) {
            return Ok(!s.runs(id).is_empty());
        }
        let Some(ci) = &s.ci else { return Ok(false) };
        let ci = ci.borrow();
        let had = ci.heads_seen.get(&id).into_iter().flatten();
        Ok(had.filter(|h| *h != sha).any(|h| ci.started.contains_key(h)))
    }

    fn commits_of(&self, id: u64) -> Result<Vec<String>> {
        let s = self.tick("commits_of")?;
        let pr = s.prs.iter().find(|p| p.id == id).with_context(|| format!("no #{id}"))?;
        let Some(head) = pr.source_commit.clone() else { return Ok(Vec::new()) };
        let Some(origin) = &s.origin else { return Ok(vec![head]) };
        // What it went into had, as it merged.
        let into = match &pr.merge_commit {
            Some(made) => format!("^{made}^1"),
            None => format!("^refs/heads/{}", pr.lands_on()),
        };
        let out = git_there(origin, &["rev-list", &head, &into])?;
        let all = String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect::<Vec<_>>();
        anyhow::ensure!(out.status.success(), "the commits of #{id} are not there");
        Ok(all)
    }

    fn set_build_status(&self, pr: u64, sha: &str, carried: &CarriedBuild) -> Result<()> {
        let s = self.tick("set_build_status")?;
        anyhow::ensure!(self.kind == ProviderKind::Bitbucket, "{} has no build statuses to post", self.kind);
        let head = s.head_of(pr);
        anyhow::ensure!(
            head.as_deref() == Some(sha),
            "a status for #{pr} on {sha}, which is not its head ({head:?})"
        );
        if let Some(ci) = &s.ci {
            let b = Build {
                links: Vec::new(),
                ran_on: None,
                name: self.sent_bare(&carried.name),
                state: BuildState::Passed,
                url: Some(carried.url.clone()),
                description: Some(self.sent_bare(&carried.description)),
                updated_on: String::new(),
            };
            ci.borrow_mut().posted.entry(sha.to_string()).or_default().insert(carried.key.clone(), b);
        }
        Ok(())
    }

    fn comment(&self, _: Posting, id: u64, body: &str, on: &CommentOn) -> Result<Comment> {
        let mut s = self.tick("comment")?;
        let body = &self.sent(body)?;
        let (inline, parent) = match on {
            CommentOn::Change => (None, None),
            CommentOn::Reply(parent) => {
                let root = s.comments.iter().find(|c| c.id == *parent);
                (root.and_then(|c| c.inline.clone()), Some(*parent))
            }
            CommentOn::Line { anchor, head } => {
                let given = s.prs.iter().find(|p| p.id == id).and_then(|p| p.source_commit.clone());
                let now = origin_head(&s, id).or(given);
                if s.headless {
                    head.holds(anchor, None, None)?;
                } else if now.is_some() {
                    let into = s.prs.iter().find(|p| p.id == id).map(|p| p.destination_branch.as_str());
                    head.holds(anchor, now.as_deref(), into)?;
                }
                (Some(anchor.clone()), None)
            }
        };
        let said = s.said("me", id, body, inline, parent);
        Self::answer(s, "comment", said)
    }

    fn create_pr(&self, req: &CreatePr) -> Result<PullRequest> {
        Ok(self.opened(req, &[])?.pr)
    }

    fn open_pr(&self, req: &CreatePr, ids: &[&str]) -> Result<Asked> {
        match self.kind {
            ProviderKind::Bitbucket => self.opened(req, ids),
            _ => super::open_then_ask(self, req, ids),
        }
    }

    fn approve(&self, id: u64, _head: &str) -> Result<()> {
        let mut s = self.tick("approve")?;
        let given = with_pr(&mut s, id, |p| {
            let me = mine(p);
            (me.approved, me.asked_again) = (true, false);
            p.approvals = p.reviewers.iter().filter(|r| r.approved).count() as u64;
        });
        Self::answer(s, "approve", given)
    }

    fn unapprove(&self, id: u64) -> Result<()> {
        let mut s = self.tick("unapprove")?;
        with_pr(&mut s, id, |p| {
            if let Some(r) = p.reviewers.iter_mut().find(|r| r.is_me) {
                r.approved = false;
            }
            p.approvals = p.reviewers.iter().filter(|r| r.approved).count() as u64;
        })
    }

    fn request_changes(&self, id: u64, _head: &str) -> Result<()> {
        let mut s = self.tick("request_changes")?;
        let given = with_pr(&mut s, id, |p| {
            let me = mine(p);
            (me.changes_requested, me.asked_again) = (true, false);
        });
        Self::answer(s, "request_changes", given)
    }

    fn merge(&self, id: u64, req: &MergeRequest) -> Result<MergeAnswer> {
        let s = self.tick("merge")?;
        if s.stacks && s.prs.iter().any(|p| p.id == id && p.stack.is_some()) {
            drop(s);
            return self.merge_stack(id, req);
        }
        self.take_merge(s, "merge", id, false, &self.sent_merge(req))
    }

    fn deletes_merged_itself(&self) -> Result<bool> {
        Ok(self.tick("deletes_merged_itself")?.deletes_itself)
    }

    /// Closes what goes to it, the worst GitHub may do (`docs/hosts.md`).
    fn delete_merged(&self, id: u64, head: &str) -> Result<()> {
        let mut s = self.tick("delete_merged")?;
        let pr = s.prs.iter().find(|p| p.id == id).with_context(|| format!("404 no PR #{id}"))?.clone();
        if let Some(origin) = &s.origin {
            let name = format!("refs/heads/{}", pr.source_branch);
            let out = git_there(origin, &["update-ref", "-d", &name, head])?;
            anyhow::ensure!(out.status.success(), "422 {} is at another commit", pr.source_branch);
        }
        let goes = |p: &&mut PullRequest| {
            p.state == PrState::Open && !pr.from_fork && p.destination_branch == pr.source_branch
        };
        s.prs.iter_mut().filter(goes).for_each(|p| p.state = PrState::Declined);
        Self::answer(s, "delete_merged", Ok(()))
    }

    fn schedule_merge(&self, id: u64, req: &MergeRequest) -> Result<bool> {
        let mut s = self.tick("schedule_merge")?;
        let req = &self.sent_merge(req);
        s.asked_to_wait.push((id, req.clone()));
        let pr = s.prs.iter().find(|p| p.id == id).ok_or_else(|| anyhow!("no PR #{id}"))?;
        anyhow::ensure!(pr.state == PrState::Open, "405 Method Not Allowed");
        anyhow::ensure!(is_on(&s, pr, req.head.as_deref()), "409 SHA does not match HEAD of source branch");
        let target = pr.destination_branch.clone();
        s.scheduled.insert(id, (target, req.clone()));
        Ok(false)
    }

    fn cancel_auto_merge(&self, id: u64) -> Result<()> {
        let mut s = self.tick("cancel_auto_merge")?;
        anyhow::ensure!(s.scheduled.remove(&id).is_some(), "No auto-merge for #{id}");
        Ok(())
    }

    fn merge_rules(&self, pr: &PullRequest) -> Result<Option<MergeRules>> {
        let s = self.tick("merge_rules")?;
        Ok(self.rules(&s, pr))
    }

    fn decline(&self, id: u64, why: Option<&str>) -> Result<PullRequest> {
        super::no_reason(self.kind, why.filter(|_| self.kind != ProviderKind::Bitbucket))?;
        let mut s = self.tick("decline")?;
        if s.prs.iter().any(|p| p.id == id && p.state == PrState::Merged) {
            bail!("409 #{id} is merged");
        }
        s.declined.push(id);
        let why = why.filter(|_| !s.drops_why).map(str::to_string);
        let out = with_pr(&mut s, id, |p| {
            p.state = PrState::Declined;
            p.declined = Some(super::Declined { by: Some("me".into()), why });
            p.clone()
        });
        Self::kept(s, "decline", out)
    }

    fn update_pr_destination(&self, id: u64, branch: &str) -> Result<PullRequest> {
        let mut s = self.tick("update_pr_destination")?;
        if s.prs.iter().any(|p| p.id == id && p.state != PrState::Open && p.destination_branch != branch) {
            bail!("422 #{id} is not open, so its destination stays");
        }
        // As on every host.
        if let Some(origin) = &s.origin
            && tip_there(origin, branch).is_none()
        {
            bail!("422 there is no branch {branch}");
        }
        if let Some(group) =
            s.prs.iter().find(|p| p.id == id && p.destination_branch != branch).and_then(|p| p.stack.clone())
        {
            for member in s.open_group(group.number) {
                with_pr(&mut s, member, |p| p.stack = None)?;
            }
        }
        let out = with_pr(&mut s, id, |p| {
            p.destination_branch = branch.to_string();
            p.clone()
        });
        Self::kept(s, "update_pr_destination", out)
    }

    fn takes_pictures(&self) -> bool {
        !self.state.lock().unwrap().through_adapter
    }

    /// As `github.rs`: asked without a promise.
    fn tries_pictures(&self) -> bool {
        self.takes_pictures() || self.kind == ProviderKind::GitHub
    }

    fn put_attachment(&self, pr: u64, name: &str, bytes: &[u8]) -> Result<()> {
        let (name, bytes) = (name.to_string(), bytes.to_vec());
        let mut s = self.attachments("put_attachment")?;
        if !s.attached.iter().any(|a| a.pr == pr && a.name == name && a.mine == Some(true)) {
            s.attached.push(Attached { pr, name, mine: Some(true), bytes });
        }
        Ok(())
    }

    fn read_attachment(&self, pr: u64, name: &str) -> Result<Vec<u8>> {
        let s = self.attachments("read_attachment")?;
        let found = s.attached.iter().find(|a| a.pr == pr && a.name == name);
        Ok(found.context("no such attachment")?.bytes.clone())
    }

    fn attached_files(&self, pr: u64) -> Result<Vec<crate::artifact_files::attached::File>> {
        let s = self.attachments("attached_files")?;
        let file =
            |a: &Attached| crate::artifact_files::attached::File { name: Some(a.name.clone()), mine: a.mine };
        Ok(s.attached.iter().filter(|a| a.pr == pr).map(file).collect())
    }

    fn detach_file(&self, pr: u64, name: &str) -> Result<()> {
        let mut s = self.attachments("detach_file")?;
        s.attached.retain(|a| a.pr != pr || a.name != name || a.mine != Some(true));
        Ok(())
    }

    fn has_downloads(&self) -> Result<Option<bool>> {
        if self.kind != ProviderKind::Bitbucket {
            return Ok(None);
        }
        let s = self.tick("has_downloads")?;
        match self.downloads_open(&s, false) {
            Err(e) if super::downloads::not_in_the_plan(&e) => Ok(Some(false)),
            answer => answer.map(|()| Some(true)),
        }
    }

    fn access_report(&self) -> super::access::Report {
        let lacks = self.state.lock().unwrap().downloads_say == "scope";
        super::access::Report {
            scopes: scopes_when(self.kind, if lacks { "scope" } else { "" }).filter(|_| lacks),
            ..Default::default()
        }
    }

    fn put_download(&self, pr: Option<u64>, file: &std::path::Path) -> Result<String> {
        let bytes = std::fs::read(file)?;
        let mut s = self.tick("put_download")?;
        self.downloads_open(&s, true)?;
        let (w, r) = s.place();
        let given = file.file_name().and_then(|n| n.to_str()).unwrap_or("file");
        let name = super::downloads::name(pr, given, &bytes);
        s.downloads.insert(name.clone(), bytes);
        Ok(super::downloads::address(&w, &r, &name))
    }

    fn download_of(&self, url: &str) -> Option<String> {
        let (w, r) = self.state.lock().unwrap().place();
        super::downloads::named(url, &w, &r).map(str::to_owned)
    }

    fn delete_download(&self, name: &str) -> Result<()> {
        let mut s = self.tick("delete_download")?;
        self.downloads_open(&s, true)?;
        s.downloads.remove(name).context("no such file in Downloads")?;
        Ok(())
    }

    fn read_download(&self, url: &str, _within: std::time::Duration) -> Result<Option<Vec<u8>>> {
        let Some(name) = self.download_of(url) else { return Ok(None) };
        let s = self.tick("read_download")?;
        self.downloads_open(&s, false)?;
        Ok(Some(s.downloads.get(&name).cloned().context("no such file in Downloads")?))
    }

    fn upload_picture(&self, file: &std::path::Path) -> Result<String> {
        let mut s = self.tick("upload_picture")?;
        s.uploads += 1;
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("picture");
        Ok(format!("https://bitbucket.org/%7B%7D/%7Bfake%7D/images/{}-{name}", s.uploads))
    }

    fn update_pr_text(&self, id: u64, title: Option<&str>, description: Option<&str>) -> Result<PullRequest> {
        let mut s = self.tick("update_pr_text")?;
        if s.required.as_ref().is_some_and(|r| r.edits == Some(false)) {
            bail!("403 you may not change #{id}");
        }
        let description = description.map(|d| self.sent(d)).transpose()?;
        with_pr(&mut s, id, |p| {
            if let Some(t) = title {
                p.title = self.sent_bare(t);
            }
            if let Some(d) = description {
                p.description = d;
            }
            p.clone()
        })
    }

    fn unrequest_changes(&self, id: u64) -> Result<()> {
        let mut s = self.tick("unrequest_changes")?;
        with_pr(&mut s, id, |p| {
            if let Some(r) = p.reviewers.iter_mut().find(|r| r.is_me) {
                r.changes_requested = false;
            }
        })
    }

    fn set_draft(&self, id: u64, draft: bool) -> Result<PullRequest> {
        let mut s = self.tick("set_draft")?;
        with_pr(&mut s, id, |p| {
            p.draft = draft;
            p.clone()
        })
    }

    fn members(&self) -> Result<Vec<Member>> {
        Ok(self.tick("members")?.members().iter().map(|(id, name)| member(id, name)).collect())
    }

    fn default_reviewers(&self) -> Result<Vec<Member>> {
        Ok(self.tick("default_reviewers")?.default_reviewers.clone())
    }

    fn rerequest_review(&self, id: u64, who: &str) -> Result<()> {
        anyhow::ensure!(
            self.kind == ProviderKind::GitHub,
            "{} has no way to ask a reviewer again",
            self.kind
        );
        let mut s = self.tick("rerequest_review")?;
        let member = s.members().iter().any(|(m, _)| *m == who);
        let asked = with_pr(&mut s, id, |p| {
            let found = p.reviewers.iter_mut().find(|r| r.id.as_deref() == Some(who));
            found.map(|r| r.asked_again = r.approved || r.changes_requested).is_some()
        })?;
        anyhow::ensure!(member || asked, "{who} is not in this workspace");
        Ok(())
    }

    fn set_reviewers(&self, id: u64, ids: &[&str]) -> Result<Asked> {
        let mut s = self.tick("set_reviewers")?;
        let out = ask(&mut s, id, ids);
        Self::answer(s, "set_reviewers", out)
    }

    fn update_comment(&self, id: u64, comment: u64, body: &str) -> Result<Comment> {
        let mut s = self.tick("update_comment")?;
        let body = self.sent(body)?;
        let c = s.comment(id, comment)?;
        c.body = body;
        c.edited = true;
        let c = c.clone();
        match s.ends.take() {
            None => Ok(c),
            Some(_) => Err(refused("update_comment", Refusal::Host("timeout".into()), false)),
        }
    }

    fn delete_comment(&self, id: u64, comment: u64) -> Result<()> {
        let mut s = self.tick("delete_comment")?;
        let c = s.comment(id, comment)?;
        c.deleted = true;
        with_pr(&mut s, id, |p| p.comment_count = p.comment_count.saturating_sub(1))?;
        Ok(())
    }

    /// Playing GitHub, it keeps artifacts itself; as anything else they are comments.
    fn native_artifacts(&self) -> bool {
        self.kind == ProviderKind::GitHub
    }

    fn artifacts(&self, id: u64) -> Result<Vec<super::artifacts::Artifact>> {
        if !self.native_artifacts() {
            return super::unsupported(self.kind, "artifacts of its own");
        }
        let mut s = self.tick("artifacts")?;
        with_pr(&mut s, id, |_| ())?;
        Ok(s.artifacts.get(&id).cloned().unwrap_or_default())
    }

    fn put_artifact(&self, id: u64, a: &super::artifacts::NewArtifact) -> Result<super::artifacts::Artifact> {
        if !self.native_artifacts() {
            return super::unsupported(self.kind, "artifacts of its own");
        }
        let mut s = self.tick("put_artifact")?;
        with_pr(&mut s, id, |_| ())?;
        let made = super::artifacts::Artifact {
            author_id: None,
            name: a.name.clone(),
            kind: a.kind,
            body: a.body.clone(),
            commit: a.commit.clone(),
            author: s.me.clone().unwrap_or_else(|| "me".into()),
            updated: match s.me {
                Some(_) => chrono::Utc::now().to_rfc3339(),
                None => FakeForge::stamp(s.clock),
            },
            page: None,
            comment: None,
            mine: true,
        };
        // The kind is the one it was made with, as on GitHub.
        if let Some(o) =
            s.artifacts.get(&id).and_then(|all| all.iter().find(|o| o.name == a.name && o.kind != a.kind))
        {
            bail!("artifact `{}` is {:?}, and stays so", a.name, o.kind);
        }
        s.put(id, made.clone());
        Self::answer(s, "put_artifact", Ok(made))
    }

    fn delete_artifact(&self, id: u64, name: &str) -> Result<()> {
        if !self.native_artifacts() {
            return super::unsupported(self.kind, "artifacts of its own");
        }
        let mut s = self.tick("delete_artifact")?;
        let all = s.artifacts.entry(id).or_default();
        let before = all.len();
        all.retain(|a| a.name != name);
        if all.len() == before {
            bail!("#{id} has no artifact `{name}`");
        }
        Ok(())
    }

    fn resolve_comment(&self, id: u64, comment: u64, resolved: bool) -> Result<()> {
        let mut s = self.tick("resolve_comment")?;
        let c = s.comment(id, comment)?;
        c.resolved = resolved;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge::fake::opens;

    #[test]
    fn failures_arranged_from_outside_fail_as_the_host_would() {
        let arranged = parse_arranged("approve=401 token expired; comment:2=timeout;merge=conflict");
        assert_eq!(arranged.len(), 3);
        assert_eq!((arranged[1].0.as_str(), arranged[1].1), ("comment", 2));
        let f = FakeForge::seeded(ProviderKind::Bitbucket);
        f.state.lock().unwrap().failures.extend(arranged);
        let e = f.approve(1, "abc").unwrap_err();
        assert_eq!(super::super::ErrorKind::of(&e), super::super::ErrorKind::Auth);
        assert!(f.approve(1, "abc").is_ok(), "an arranged failure is spent when it fires");
        let e = f.merge(1, &MergeRequest::default()).unwrap_err();
        assert_eq!(super::super::ErrorKind::of(&e), super::super::ErrorKind::Other);
    }

    fn pr(source: &str) -> CreatePr {
        opens(source, "main")
    }

    #[test]
    fn an_arranged_failure_fires_once_at_the_call_it_names_and_changes_nothing() {
        let f = FakeForge::new(ProviderKind::Bitbucket);
        f.create_pr(&pr("a")).unwrap();
        f.fail_next("create_pr", 2, "the host said no");

        f.create_pr(&pr("b")).expect("the first call from now is fine");
        let err = f.create_pr(&pr("c")).expect_err("the second is the arranged one");
        assert_eq!(err.to_string(), "the host said no");
        assert!(
            f.list_open_prs().unwrap().iter().all(|p| p.source_branch != "c"),
            "a refused call writes nothing"
        );
        f.create_pr(&pr("c")).expect("the failure was spent; the retry lands");
        assert_eq!(f.calls("create_pr"), 4);
    }

    #[test]
    fn a_build_run_again_is_running() {
        let f = FakeForge::seeded(ProviderKind::Bitbucket);
        let pr = f.list_open_prs().unwrap()[0].id;
        let b = f.builds(pr).unwrap().into_iter().find(|b| b.url.is_some()).unwrap();
        assert!(f.can_rerun(&b));
        f.rerun_build(&b).unwrap();
        let again = f.builds(pr).unwrap().into_iter().find(|x| x.url == b.url).unwrap();
        assert_eq!(again.state, BuildState::Running);
    }

    #[test]
    fn a_run_is_named_by_the_number_after_its_marker() {
        use crate::forge::run_number;
        assert_eq!(
            run_number("https://bitbucket.org/w/r/pipelines/results/482", "/pipelines/results/"),
            Some(482)
        );
        assert_eq!(
            run_number("https://github.com/o/r/actions/runs/91827/job/3", "/actions/runs/"),
            Some(91827)
        );
        assert_eq!(run_number("https://ci.example/x", "/actions/runs/"), None);
    }

    #[test]
    fn only_a_host_with_a_rerequest_asks_again_and_nothing_is_posted() {
        let f = FakeForge::new(ProviderKind::Bitbucket);
        let a = f.create_pr(&pr("a")).unwrap();
        assert!(!f.capabilities().rerequests);
        assert!(f.rerequest_review(a.id, "t1").is_err());
        let g = FakeForge::new(ProviderKind::GitHub);
        let b = g.create_pr(&pr("b")).unwrap();
        assert!(g.capabilities().rerequests);
        g.rerequest_review(b.id, "t1").unwrap();
        assert!(g.comments(b.id).unwrap().is_empty(), "a re-request is not a comment");
        assert!(g.rerequest_review(b.id, "nobody").is_err());
    }

    #[test]
    fn reviewers_are_rewritten_whole_and_tasks_and_threads_are_kept_per_pull_request() {
        let f = FakeForge::new(ProviderKind::Bitbucket);
        let a = f.create_pr(&pr("a")).unwrap();
        f.approve(a.id, "abc").unwrap();
        let pr = f.set_reviewers(a.id, &["me", "t1"]).unwrap().pr;
        assert_eq!(pr.reviewers.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["me", "Teammate One"]);
        assert!(pr.approved_by_me(), "a reviewer who stays keeps their verdict");
        let pr = f.set_reviewers(a.id, &["t1"]).unwrap().pr;
        assert_eq!(pr.approvals, 0, "a reviewer left out takes their approval with them");
        assert!(!Forge::set_draft(&f, a.id, false).unwrap().draft);

        let c = f.comment(Posting::new(), a.id, "hm", &CommentOn::Change).unwrap();
        f.resolve_comment(a.id, c.id, true).unwrap();
        assert!(f.comments(a.id).unwrap()[0].resolved);
        assert_eq!(f.update_comment(a.id, c.id, "ok").unwrap().body, "ok");
        f.delete_comment(a.id, c.id).unwrap();
        assert!(f.comments(a.id).unwrap()[0].deleted);

        assert_eq!(f.members().unwrap().len(), 3);
    }

    #[test]
    fn what_one_process_wrote_the_next_and_one_still_running_read() {
        let dir = tempfile::tempdir().unwrap();
        let process = || {
            let f = FakeForge::seeded(ProviderKind::Bitbucket);
            f.state.lock().unwrap().keep = Some(dir.path().join("host.json"));
            f
        };
        let (app, cli) = (process(), process());
        let id = app.list_open_prs().unwrap()[0].id;
        assert!(!dir.path().join("host.json").exists(), "reading keeps nothing");
        cli.update_pr_text(id, Some("A title"), Some("From the command line.")).unwrap();
        let opened = cli.create_pr(&pr("opened")).unwrap().id;
        app.comment(Posting::new(), id, "From the app.", &CommentOn::Change).unwrap();
        for f in [app, cli, process()] {
            let read = f.get_pr(id).unwrap();
            assert_eq!((&*read.title, &*read.description), ("A title", "From the command line."));
            assert!(read.updated_on.as_str() > "2026-01-02", "a write moves the date, as a host's does");
            assert_eq!(f.get_pr(opened).unwrap().source_branch, "opened");
            assert!(f.comments(id).unwrap().iter().any(|c| c.body == "From the app."));
        }
    }
}
