//! Laws of a person deciding on a phone while the work goes on without them. Between what they
//! read and what they press, an agent commits, a teammate pushes, trunk moves.
//!
//! 1. A comment lands on the line that was tapped, or nowhere: the line the host is given reads,
//!    in the host's own head, exactly as it read on the phone.
//! 2. A plan that is confirmed is the plan that runs: it goes ahead exactly while nothing it acts
//!    on has moved, and otherwise changes nothing.
//! 3. An approval is of the commits that were read: one given on a head that has moved is refused
//!    and never reaches the host.
//! 4. The answer on the pull request is the last one given, whatever was answered before it.
//! 5. Text written over is the text that was read: an edit made on anything else is refused and
//!    what stands stays, word for word.
//! 6. People asked and taken off by several phones, each from its own old page, come out as if
//!    each had pressed after reading the other: nobody is dropped by somebody else's press.
//!
//! 7. A picture can be fetched exactly when it is one the change shows and a stored file: never
//!    another file of this machine, whatever a description names.
//!
//! 8. Undo puts back every branch the write moved, here and on origin, and nothing else; once one of
//!    them has moved since, it changes nothing.
//!
//! 9. Whatever a branch's page offers can be planned, and run as it was read; then, where it says it
//!    can be undone, undoing it puts back every branch, origin and the stack's records.
//!
//! 10. A comment held back in a review reaches the host on the lines it was written on, whatever was
//!     pushed while it waited, or stays held when those lines have changed. None is lost or sent
//!     twice, and nobody hears of one before the review is sent.
//!
//! 11. Browsing shows every committed file of the change's head once, as git holds it, and no other file
//!     of this machine.
//!
//! 12. The tasks a merge names go where it was told once it has landed, and nowhere when it has not. Its
//!     worktree goes with it, unless something in there is nowhere else.
//!
//!     Before it is pressed it names every branch on origin, by its pull request where it has one, and every
//!     pull request that moves by it.
//!
//! 13. Somebody else's pull request merges by its number, as it was read. No branch of mine moves but
//!     trunk, not even one of the same name, and a fork keeps its branch.
//!
//! 14. An answer stands only once its words are said, and both are only of the commits that were read.
//!
//! 15. A branch sent by the phone is never a git option.
//! 16. Both names of a repository share one turn to write and forget the same readings.
//!
//! 17. A merge "when the builds pass" reaches the host only as it was read, and only while the host
//!     still holds everything the person agreed to. The rule itself is `oracle_forge_schedule`'s.
//!
//! 18. Whatever the phone sends to the host or to origin, no answer is never told as a refusal: it may have gone.
//!
//! 19. A merge without an answer is on the page each time it is read until it is known, and the host is asked
//!     again only by a press on "Ask again". A press on the merge read before it sends nothing.
//!
//! 20. What a page puts first can be planned, or says which branch under it comes first, and that one's page has
//!     a way on. That the window puts the same first is held by `facts.rs` in the desktop crate.
//!
//! 21. A list that was read once stays with its age, whatever fails and however often the daemon starts, and one
//!     that never was says so.
//!
//! 22. A held comment that moves leaves its old line in the write that gives it the new one.
//!
//! 23. After any plan that ran, the page and the list, asked plainly, have what the host says since: also what a push
//!     did there, which goes through git and tells the cache nothing.
//!
//! And two of the phone's own: a merge lands the way that was shown, with the words that were sent;
//! a file marked viewed stays so exactly until it is unmarked or its lines change.
//!
//! Source: `docs/mobile.md`, "What was read is what is written on".
//! Domain: a one-file change on `low`, with `high` on it, pushed or with commits only here, and
//! one thing happening between the read and the write, another base under the same commits among
//! them. Held apart: something that moves in the
//! moment between the daemon's own check and the host's answer, which is the lease's and the
//! host's head check to hold.
//! Reference: the file's text at the host's head, the refs, and the host's call counts, read with
//! plain git and from the fake host; never anything the daemon answered.
//! Production path: `Daemon::handle` on `/v1/change`, `/v1/file`, `/v1/plan`, `/v1/comment`,
//! `/v1/act` and `/v1/verdict`: the app's whole conversation but the socket.
//! Prove it rejects: `the_line_check_sees_a_line_off_by_one`.

mod oracle;
mod support;

use murdock_core::forge::fake::opens;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use murdock_core::config::RepoRef;
use murdock_core::forge::artifacts;
use murdock_core::forge::cache::Cached;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{
    Build, BuildState, CiRun, CiStep, CommentOn, CreatePr, Forge as _, HostStack, MergeRequest,
    MergeStrategy, Posting, PrState, ProviderKind, rules,
};
use murdock_core::git::Git;
use murdock_core::now;
use murdock_core::remote::grants::{Grants, Scope};
use murdock_core::remote::http::{Request, Response};
use murdock_core::remote::phone::wire::{Edit, OpKind};
use murdock_core::remote::server::{Daemon, Owned, Owner};
use murdock_core::session::Session;
use murdock_core::stack::{self, Store};
use murdock_core::tracker::{IssueTracker as _, fake::FakeTracker};
use proptest::prelude::*;
use serde_json::{Value, json};
use support::*;

struct Here(Vec<Arc<Session>>, Box<dyn Fn() + Send + Sync>);

impl Owner for Here {
    fn changed(&self, _: &str) {
        (self.1)()
    }

    fn repositories(&self) -> Vec<Owned> {
        Vec::new()
    }
    fn sessions(&self, _fresh: bool) -> Vec<Arc<Session>> {
        self.0.clone()
    }
}

struct World {
    _tmp: tempfile::TempDir,
    work: PathBuf,
    forge: Arc<FakeForge>,
    tracker: Arc<FakeTracker>,
    daemon: Daemon,
    session: Arc<Session>,
    token: String,
    repo: String,
    sent: std::cell::Cell<u32>,
}

/// What happens while the phone is in somebody's hand.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Meanwhile {
    Nothing,
    /// An agent commits on the branch here: lines go in over the ones being read.
    Commits,
    /// The branch is pushed, so the host's head moves too.
    Pushes,
    /// The last commit is written again with the same files in it.
    Rewords,
    /// Trunk moves here.
    TrunkMoves,
    /// Somebody says something on the pull request.
    Talks,
    /// A commit on a branch that has nothing to do with it.
    Elsewhere,
    /// Somebody points the pull request at another branch, and nothing of it moves: one at the same
    /// commit, as when the one it went into was merged and deleted, or one from before that has the
    /// file with fewer lines, so the removed lines have other numbers.
    Retargets(&'static str),
    /// Somebody puts the branch it goes into back to one from before, under the same name, and nothing
    /// here has heard of it.
    Rewinds,
}

fn noted(forge: Arc<FakeForge>) -> Arc<dyn murdock_core::forge::Forge> {
    let at_once = std::time::Duration::ZERO;
    Arc::new(Cached::with_ttl(forge, at_once).with_backoff(at_once))
}

#[derive(Debug, Clone, Copy, Default)]
struct Scene {
    ahead: bool,
    /// Trunk moved here.
    trunk: bool,
    /// A teammate pushed to `low`.
    theirs: bool,
    /// `high` has its pull request.
    up: bool,
    loose_up: bool,
    /// A commit made on trunk.
    own_trunk: bool,
    which: &'static str,
}

const ALL: [Meanwhile; 7] = [
    Meanwhile::Nothing,
    Meanwhile::Commits,
    Meanwhile::Pushes,
    Meanwhile::Rewords,
    Meanwhile::TrunkMoves,
    Meanwhile::Talks,
    Meanwhile::Elsewhere,
];

const OTHER_BASE: [Meanwhile; 3] =
    [Meanwhile::Retargets("same"), Meanwhile::Retargets("before"), Meanwhile::Rewinds];

/// Everything that can happen, what changes its base as often as the rest.
fn also_on_another_base() -> impl Strategy<Value = Meanwhile> {
    prop_oneof![prop::sample::select(&ALL[..]), prop::sample::select(&OTHER_BASE[..])]
}

fn lines(from: usize, to: usize) -> String {
    (from..to).map(|n| format!("line {n}\n")).collect()
}

impl World {
    /// `low` edits `code.txt` and is on the host as #1; `high` sits on it; `ahead` leaves another
    /// commit of `low` on this machine only.
    fn new(ahead: bool) -> World {
        World::on(ProviderKind::Bitbucket, ahead)
    }

    fn on(kind: ProviderKind, ahead: bool) -> World {
        Self::with_changes(kind, ahead, || {})
    }

    /// Over the host itself. The cache below takes no answer twice, so a second reader of a list waits for the
    /// first one's, and nothing can be seen beside a slow host.
    fn uncached() -> World {
        Self::with_host(ProviderKind::Bitbucket, false, || {}, |forge| forge, |_| {})
    }

    fn with_changes(kind: ProviderKind, ahead: bool, changed: impl Fn() + Send + Sync + 'static) -> World {
        // As `registry` hands one out: what it is told is noted there, for undo.
        Self::with_host(kind, ahead, changed, noted, |_| {})
    }

    /// A repository that has no checkout on the computer.
    fn without_a_checkout() -> World {
        Self::with_host(ProviderKind::Bitbucket, false, || {}, noted, |s| s.git = None)
    }

    fn with_host(
        kind: ProviderKind,
        ahead: bool,
        changed: impl Fn() + Send + Sync + 'static,
        host: impl FnOnce(Arc<FakeForge>) -> Arc<dyn murdock_core::forge::Forge>,
        shaped: impl FnOnce(&mut Session),
    ) -> World {
        static MADE: Made = Made::new();
        let (tmp, work, git) = MADE.repo(|work, git| {
            commit(work, "code.txt", &(lines(0, 3) + &lines(5, 30)), "The file, shorter");
            sh(work, &["push", "-q", "origin", "main:before"]);
            commit(work, "code.txt", &lines(0, 30), "The file");
            sh(work, &["push", "-q", "origin", "main", "main:same", "main:parent"]);
            sh(work, &["checkout", "-qb", "low"]);
            commit(work, "code.txt", &(lines(0, 8) + "low one\nlow two\n" + &lines(11, 30)), "Low");
            sh(work, &["push", "-q", "origin", "low"]);
            stack::track(git, "low", "main").unwrap();
            sh(work, &["checkout", "-qb", "high"]);
            commit(work, "high.txt", "high\n", "High");
            stack::track(git, "high", "low").unwrap();
            sh(work, &["branch", "elsewhere", "main"]);
            sh(work, &["checkout", "-q", "low"]);
        });

        let forge = Arc::new(FakeForge::new(kind));
        forge.create_pr(&CreatePr { title: "Low".into(), ..opens("low", "main") }).unwrap();
        forge.set_source_commit("low", &sh(&work, &["rev-parse", "low"]));
        if ahead {
            insert(&work, "only here\n");
        }
        let dir = tmp.path().join("machine");
        let code = Grants::at(&dir).issue_code(Scope::Act, 60, now()).unwrap();
        let (token, _) = Grants::at(&dir).redeem(&code, "phone", now()).unwrap();
        let mut session = Session::over(murdock_core::git::Git::clone(&git), host(forge.clone())).unwrap();
        let tracker = Arc::new(FakeTracker::seeded());
        session.tracker = Some(tracker.clone());
        session.repo = RepoRef { provider: Some(kind), workspace: "acme".into(), repo: "api".into() };
        // A team's branch that work lands on, where a test makes one of that name.
        *session.bases.lock().unwrap() = vec!["test".into()];
        shaped(&mut session);
        let repo = format!("{}/{}", session.repo.workspace, session.repo.repo);
        let session = Arc::new(session);
        let daemon = Daemon::new(dir, Box::new(Here(vec![session.clone()], Box::new(changed))));
        World { _tmp: tmp, work, forge, tracker, daemon, session, token, repo, sent: Default::default() }
    }

    /// The daemon anew, over what the one before left on the disk.
    fn restarts(&mut self) {
        let dir = self._tmp.path().join("machine");
        self.daemon = Daemon::new(dir, Box::new(Here(vec![self.session.clone()], Box::new(|| {}))));
    }

    fn ask(&self, method: &str, path: String, body: Vec<u8>) -> Response {
        self.daemon.handle(&Request {
            method: method.into(),
            path,
            bearer: Some(self.token.clone()),
            body,
            range: None,
            gzip: false,
            from_page: false,
        })
    }

    fn get(&self, what: &str) -> Value {
        let r = self.ask("GET", format!("/v1/{what}&repo={}", self.repo), vec![]);
        assert_eq!(r.status, 200, "{what}: {}", r.body);
        let said = serde_json::from_str(&r.body).unwrap();
        a_phone_can_count(&said);
        said
    }

    /// The lists once the host has said what is in them, which on a busy machine is not the first time.
    fn home_heard(&self) -> Value {
        for _ in 0..600 {
            let home = self.get("home?x=1");
            if home["repos"][0]["late"] == false {
                return home;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        panic!("the host never answered");
    }

    fn post(&self, what: &str, mut body: Value) -> Response {
        self.sent.set(self.sent.get() + 1);
        body["key"] = json!(format!("k{}", self.sent.get()));
        body["repo"] = json!(self.repo);
        self.ask("POST", format!("/v1/{what}"), serde_json::to_vec(&body).unwrap())
    }

    /// The branches a page is opened of, each as one case of `Scene` has it.
    fn scene(s: Scene) -> World {
        let w = World::new(s.ahead);
        let g = &w.work;
        if s.up {
            sh(g, &["push", "-q", "origin", "high"]);
            w.forge.create_pr(&CreatePr { title: "High".into(), ..opens("high", "low") }).unwrap();
            w.forge.set_source_commit("high", &sh(g, &["rev-parse", "high"]));
        }
        // Work nobody has given a destination, and a branch trunk holds whole.
        sh(g, &["checkout", "-q", "elsewhere"]);
        sh(g, &["branch", "-q", "done"]);
        sh(g, &["checkout", "-qb", "loose"]);
        commit(g, "loose.txt", "x\n", "Loose");
        if s.loose_up {
            sh(g, &["push", "-q", "origin", "loose"]);
        }
        if s.trunk {
            w.happens(Meanwhile::TrunkMoves);
        }
        if s.theirs {
            w.theirs();
        }
        if s.own_trunk {
            sh(g, &["checkout", "-q", "main"]);
            commit(g, "own.txt", "x\n", "On trunk");
        }
        sh(g, &["checkout", "-q", if s.which == "main" { "main" } else { "elsewhere" }]);
        w
    }

    /// The lines of `code.txt` as the change shows them.
    fn code(&self, rev: &str) -> Vec<Value> {
        let file = self.get(&format!("file?pr=1&path=code.txt&rev={rev}"));
        let hunks = file["hunks"].as_array().unwrap();
        hunks.iter().flat_map(|h| h["lines"].as_array().unwrap()).cloned().collect()
    }

    fn host_head(&self) -> String {
        self.forge.pr("low").source_commit.unwrap()
    }

    /// Every ref the plan for `low` could act on, here and as this checkout knows origin.
    fn stack(&self) -> String {
        sh(
            &self.work,
            &[
                "for-each-ref",
                "--format=%(refname) %(objectname)",
                "refs/heads/low",
                "refs/heads/high",
                "refs/heads/main",
                "refs/remotes/origin/low",
                "refs/remotes/origin/main",
            ],
        ) + &self.host_head()
    }

    fn refs(&self) -> String {
        sh(&self.work, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads", "refs/remotes"])
    }

    /// Somebody else's clone, on `low`.
    fn somebody(&self) -> PathBuf {
        let other = self.work.parent().unwrap().join("theirs");
        if !other.exists() {
            sh(&self.work, &["clone", "-q", "-b", "low", "../origin.git", other.to_str().unwrap()]);
        }
        other
    }

    /// Somebody else's commit on `low`, pushed from their own clone and fetched here.
    fn theirs(&self) {
        let g = &self.work;
        let other = self.somebody();
        commit(&other, "theirs.txt", "x\n", "Theirs");
        sh(&other, &["push", "-q", "origin", "low"]);
        sh(g, &["fetch", "-q"]);
        self.forge.set_source_commit("low", &sh(&other, &["rev-parse", "low"]));
    }

    fn happens(&self, m: Meanwhile) {
        let w = &self.work;
        match m {
            Meanwhile::Nothing => {}
            Meanwhile::Commits => insert(w, "meanwhile\n"),
            Meanwhile::Pushes => {
                insert(w, "pushed\n");
                sh(w, &["push", "-q", "-f", "origin", "low"]);
                self.forge.set_source_commit("low", &sh(w, &["rev-parse", "low"]));
            }
            Meanwhile::Rewords => {
                sh(w, &["commit", "-q", "--amend", "-m", "Said better"]);
            }
            Meanwhile::TrunkMoves => {
                sh(w, &["checkout", "-q", "main"]);
                let was = std::fs::read_to_string(w.join("trunk.txt")).unwrap_or_default();
                commit(w, "trunk.txt", &(was + "moved\n"), "Trunk moves");
                sh(w, &["push", "-q", "origin", "main"]);
                sh(w, &["checkout", "-q", "low"]);
            }
            Meanwhile::Talks => {
                self.forge.comment_as("Ann", 1, "Nice", None);
            }
            Meanwhile::Elsewhere => {
                sh(w, &["checkout", "-q", "elsewhere"]);
                commit(w, "else.txt", "x\n", "Elsewhere");
                sh(w, &["checkout", "-q", "low"]);
            }
            Meanwhile::Retargets(to) => {
                let was = self.forge.pr("low").destination_branch;
                self.forge.update_pr_destination(1, to).unwrap();
                if was == "parent" {
                    sh(w, &["push", "-q", "origin", ":parent"]);
                    sh(w, &["fetch", "-q", "--prune", "origin"]);
                }
            }
            Meanwhile::Rewinds => {
                let other = self.somebody();
                let into = self.forge.pr("low").destination_branch;
                sh(&other, &["push", "-q", "-f", "origin", &format!("origin/before:refs/heads/{into}")]);
            }
        }
    }

    /// The commit the host's removed lines are numbered on, by the host's own copy of the branches.
    fn base(&self) -> String {
        let into = self.forge.pr("low").destination_branch;
        sh(&self.work.parent().unwrap().join("origin.git"), &["merge-base", &into, &self.host_head()])
    }
}

const WAYS: [MergeStrategy; 4] =
    [MergeStrategy::Squash, MergeStrategy::MergeCommit, MergeStrategy::FastForward, MergeStrategy::Rebase];

/// What a line of a file says.
fn words(line: &Value) -> String {
    line["runs"].as_array().unwrap().iter().map(|r| r["t"].as_str().unwrap()).collect()
}

/// Paths that a list of them is easily read wrong for.
const ODD_PATHS: [&str; 7] =
    ["a b/c d.txt", "é/ü.rs", "deep/er/still/x", "deep/er/y", "deep.txt", "-dash", "q\"uote/t\tab"];

/// JavaScript has no whole numbers past 2^53: an id there comes back as its neighbour's.
fn a_phone_can_count(v: &Value) {
    match v {
        Value::Array(all) => all.iter().for_each(a_phone_can_count),
        Value::Object(all) => all.values().for_each(a_phone_can_count),
        Value::Number(n) => assert!(n.as_u64().is_none_or(|n| n < 1 << 53), "{n} is too big for the phone"),
        _ => {}
    }
}

/// A commit on `low` that puts a line at the top of the file, so every line under it moves.
fn insert(work: &Path, line: &str) {
    let was = std::fs::read_to_string(work.join("code.txt")).unwrap();
    commit(work, "code.txt", &(line.to_string() + &was), "More");
}

/// Which of the `shown` lines is tapped: a removed one as often as any, as they are few.
fn tapped(shown: &[Value], tap: prop::sample::Index, removed: bool) -> usize {
    let few: Vec<usize> = (0..shown.len()).filter(|i| !removed || shown[*i]["new"].is_null()).collect();
    few[tap.index(few.len())]
}

fn line_of(work: &Path, rev: &str, n: u64) -> String {
    sh(work, &["show", &format!("{rev}:code.txt")]).lines().nth(n as usize - 1).unwrap_or("").to_string()
}

fn cases() -> proptest::test_runner::Config {
    proptest::test_runner::Config { cases: 40, ..oracle::config() }
}

proptest! {
    // Each breach was seen in the first case or two, and a case is a whole daemon and three plans.
    #![proptest_config(proptest::test_runner::Config { cases: 12, ..oracle::config() })]

    #[test]
    fn what_a_plan_moved_is_on_the_next_page_and_list(
        ahead: bool,
        trunk: bool,
        theirs: bool,
        named: bool,
        undo: bool,
        // `high` has no pull request, so nothing but the list can tell of the one below it.
        on in prop::sample::select(&["low", "high"][..]),
    ) {
        let kept = |forge: Arc<FakeForge>| Arc::new(Cached::new(forge)) as Arc<dyn murdock_core::forge::Forge>;
        let w = World::with_host(ProviderKind::Bitbucket, ahead, || {}, kept, |_| {});
        w.forge.moves_refs(Path::new(&sh(&w.work, &["remote", "get-url", "origin"])));
        if trunk {
            w.happens(Meanwhile::TrunkMoves);
        }
        if theirs {
            w.theirs();
        }
        let hosts = || sh(&w.work, &["ls-remote", "origin", "refs/heads/low"]);
        let run = |op: &str, title: &str| -> Result<(), TestCaseError> {
            w.home_heard();
            let plan = w.get(&format!("plan?branch={on}&op={op}&head={}", w.host_head()));
            prop_assert_eq!(&plan["blocked"], &Value::Null);
            // Both are read again after the plan, which asks anew.
            w.home_heard();
            w.get("change?pr=1");
            let pr = (named && on == "low").then_some(1);
            let body = json!({ "branch": on, "pr": pr, "op": op, "fingerprint": plan["fingerprint"] });
            let r = w.post("act", body);
            prop_assert_eq!(r.status, 200, "{}", r.body);
            w.forge.update_pr_text(1, Some(title), None).unwrap();
            w.forge.moved_at(1, &chrono::Utc::now().to_rfc3339());
            if on == "low" {
                // The app asks for both at once, so the page may not wait for what the list hears.
                let page = w.get("change?pr=1");
                prop_assert_eq!(&page["title"], title, "the page after {}", op);
                if op == "push" {
                    prop_assert!(hosts().starts_with(page["head"].as_str().unwrap()), "{}", page["head"]);
                }
            }
            let home = w.home_heard();
            let row = home["mine"].as_array().unwrap().iter().find(|r| r["branch"] == "low");
            prop_assert_eq!(row.and_then(|r| r["title"].as_str()), (op != "merge").then_some(title), "the list after {}", op);
            Ok(())
        };
        let page = || w.get(if on == "low" { "change?pr=1" } else { "change?branch=high" });
        // What stands under it may have to go first.
        let Some(op) = page()["op"]["op"].as_str().map(str::to_string) else { return Ok(()) };
        run(&op, "Said first")?;
        if undo && page()["undo"] != Value::Null {
            run("undo", "Said second")?;
        }
    }
}

proptest! {
    #![proptest_config(cases())]

    #[test]
    fn a_comment_lands_on_the_line_tapped(ahead: bool, m in also_on_another_base(), tap: prop::sample::Index, removed: bool) {
        let w = World::new(ahead);
        let change = w.get("change?pr=1");
        let rev = change["rev"].as_str().unwrap();
        let shown = w.code(rev);
        let line = &shown[tapped(&shown, tap, removed)];
        let said = words(line);
        let read_at = w.host_head();

        w.happens(m);
        let at = json!({ "path": "code.txt", "new": line["new"], "old": line["old"] });
        let r = w.post("comment", json!({ "pr": 1, "body": "Why?", "at": at, "rev": rev }));

        let landed: Vec<_> = w.forge.comments(1).unwrap().into_iter().filter(|c| c.inline.is_some()).collect();
        let moved = w.host_head() != read_at;
        let only_here = line["unpushed"] == json!(true);
        let other_base = OTHER_BASE.contains(&m) && line["new"].is_null();
        if r.status == 200 {
            prop_assert_eq!(landed.len(), 1);
            prop_assert!(!moved && !only_here && !other_base);
            let a = landed[0].inline.clone().unwrap();
            let host = match (a.to, a.from) {
                (Some(n), _) => line_of(&w.work, &w.host_head(), n as u64),
                (None, Some(n)) => line_of(&w.work, &w.base(), n as u64),
                _ => unreachable!(),
            };
            prop_assert_eq!(host, said);
        } else {
            prop_assert_eq!(r.status, 409, "{}", r.body);
            prop_assert!(landed.is_empty());
            prop_assert!(moved || only_here || other_base, "refused with nothing in the way: {}", r.body);
        }
    }

    /// Two comments held back, on one line or several, and then the branch moves under them.
    #[test]
    fn a_review_lands_on_its_lines_or_waits(
        ahead: bool,
        stacked: bool,
        m in also_on_another_base(),
        rewritten: bool,
        read_again: bool,
        drop_one: bool,
        taps in prop::collection::vec((any::<prop::sample::Index>(), any::<bool>(), 0usize..4), 1..3),
    ) {
        let w = World::new(ahead);
        if stacked {
            w.forge.update_pr_destination(1, "parent").unwrap();
        }
        let rev = w.get("change?pr=1")["rev"].as_str().unwrap().to_string();
        let shown = w.code(&rev);
        // What each one was written on, by what it says.
        let mut written: Vec<(String, Vec<String>)> = Vec::new();
        for (n, (tap, removed, up)) in taps.iter().enumerate() {
            let last = tapped(&shown, *tap, *removed);
            let side = if shown[last]["new"].is_null() { "old" } else { "new" };
            let picked: Vec<&Value> =
                shown[last.saturating_sub(*up)..=last].iter().filter(|l| !l[side].is_null()).collect();
            let (new, old) = (&shown[last]["new"], &shown[last]["old"]);
            let at = json!({ "path": "code.txt", "new": new, "old": old, "start": picked[0][side] });
            let says = format!("note {n}");
            let r = w.post("review/add", json!({ "pr": 1, "body": says, "at": at, "rev": rev }));
            let only_here = picked.iter().any(|l| l["unpushed"] == json!(true));
            prop_assert_eq!(r.status, if only_here { 409 } else { 200 }, "{}", r.body);
            if !only_here {
                written.push((says, picked.into_iter().map(words).collect()));
            }
        }
        prop_assert!(w.forge.comments(1).unwrap().is_empty(), "nothing is told before it is sent");

        if drop_one && let Some((says, _)) = written.pop() {
            let c = w.get("change?pr=1");
            let held = c["threads"].as_array().unwrap().iter().map(|t| &t["comments"][0]);
            let id = held.clone().find(|k| k["body"] == json!(says)).unwrap()["id"].clone();
            let stale = w.post("review/edit", json!({ "pr": 1, "comment": id, "was": "else", "body": "x" }));
            prop_assert_eq!(stale.status, 409, "it was not what was read");
            let r = w.post("review/edit", json!({ "pr": 1, "comment": id, "was": says, "body": null }));
            prop_assert_eq!(r.status, 200, "{}", r.body);
        }

        w.happens(m);
        if rewritten {
            let was = std::fs::read_to_string(w.work.join("code.txt")).unwrap();
            commit(&w.work, "code.txt", &was.replace("low two", "low 2"), "Again");
            sh(&w.work, &["push", "-q", "-f", "origin", "low"]);
            w.forge.set_source_commit("low", &sh(&w.work, &["rev-parse", "low"]));
        }
        let read = |w: &World| -> Vec<Value> {
            let c = w.get("change?pr=1");
            let threads = c["threads"].as_array().unwrap();
            threads.iter().filter(|t| t["comments"][0]["pending"] == json!(true)).cloned().collect()
        };
        if read_again {
            prop_assert_eq!(read(&w).len(), written.len());
        }
        let sent = w.post("review/send", json!({ "pr": 1, "comments": written.len() }));

        let landed: Vec<_> = w.forge.comments(1).unwrap().into_iter().filter(|c| c.inline.is_some()).collect();
        let waits = read(&w);
        prop_assert_eq!(landed.len() + waits.len(), written.len(), "none is lost or sent twice: {}", sent.body);
        prop_assert_eq!(sent.status == 200, !landed.is_empty(), "{}", sent.body);
        if sent.status == 200 {
            let heard: Value = serde_json::from_str(&sent.body).unwrap();
            prop_assert_eq!(heard["held_left"].is_string(), !waits.is_empty(), "what stays is said: {}", sent.body);
        }
        for c in &landed {
            let on = &written.iter().find(|(says, _)| *says == c.body).unwrap().1;
            let a = c.inline.clone().unwrap();
            let (rev, last, first) = match (a.to, a.from) {
                (Some(n), _) => (w.host_head(), n, a.start_to),
                (None, Some(n)) => (w.base(), n, a.start_from),
                _ => unreachable!(),
            };
            prop_assert_eq!(&line_of(&w.work, &rev, last as u64), on.last().unwrap());
            if let Some(first) = first {
                prop_assert_eq!(&line_of(&w.work, &rev, first as u64), &on[0]);
            }
        }
        // A review goes whole or waits whole, and what it waits for is said.
        prop_assert!(landed.is_empty() || waits.is_empty(), "sent in part: {}", sent.body);
        let lost: Vec<_> = waits.iter().filter(|t| t["outdated"] == json!(true)).collect();
        prop_assert_eq!(lost.is_empty(), waits.is_empty(), "kept back for no reason: {}", sent.body);
        for t in lost {
            let says = t["comments"][0]["body"].as_str().unwrap();
            let on = &written.iter().find(|(s, _)| s == says).unwrap().1;
            prop_assert!(rewritten && on.last().unwrap() == "low two", "kept back with its line there: {t}");
        }
    }

    /// The repository around a change, walked folder by folder and read file by file.
    #[test]
    fn what_is_browsed_is_what_git_holds(
        ahead: bool,
        names in prop::collection::btree_set(prop::sample::select(&ODD_PATHS[..]), 1..6),
        text in prop::collection::vec(prop::sample::select(&["", "x", "  y", "é ", "a\tb", "z\r"][..]), 1..6),
    ) {
        let w = World::new(ahead);
        for n in &names {
            let at = w.work.join(n);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text.join("\n") + "\n").unwrap();
        }
        sh(&w.work, &["add", "-A"]);
        sh(&w.work, &["commit", "-qm", "Odd names"]);
        // Not committed, so no business of the phone's.
        std::fs::write(w.work.join("secret.txt"), "no").unwrap();
        let q = |p: &str| p.bytes().map(|b| format!("%{b:02X}")).collect::<String>();

        let (mut open, mut seen) = (vec![String::new()], std::collections::BTreeSet::new());
        while let Some(dir) = open.pop() {
            for row in w.get(&format!("tree?pr=1&dir={}", q(&dir)))["rows"].as_array().unwrap() {
                let path = row["path"].as_str().unwrap().to_string();
                if row["files"] != json!(0) {
                    open.push(path);
                } else {
                    prop_assert!(seen.insert(path), "a file is in one folder: {row}");
                }
            }
        }
        let held = sh(&w.work, &["ls-tree", "-r", "-z", "--name-only", "low"]);
        let held: std::collections::BTreeSet<String> =
            held.split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect();
        prop_assert_eq!(&seen, &held);

        for n in &names {
            let file = w.get(&format!("source?pr=1&path={}", q(n)));
            let lines = file["hunks"].as_array().unwrap().iter().flat_map(|h| h["lines"].as_array().unwrap());
            let read: Vec<String> = lines.map(words).collect();
            let want: Vec<&str> = text.iter().map(|l| l.trim_end_matches('\r')).collect();
            prop_assert_eq!(read, want);
        }
        let blamed = w.get("blame?pr=1&path=code.txt&line=1");
        let tip = sh(&w.work, &["log", "-1", "--format=%h", "--abbrev=7", "low", "--", "code.txt"]);
        let root = sh(&w.work, &["log", "--reverse", "--format=%h", "--abbrev=7", "low", "--", "code.txt"]);
        let wrote = if ahead { tip.trim() } else { root.lines().next().unwrap() };
        prop_assert_eq!(blamed["sha"].as_str().unwrap(), wrote);
        for path in ["secret.txt", "../origin.git/HEAD", ".git/config", "/etc/hostname"] {
            let r = w.ask("GET", format!("/v1/source?pr=1&repo={}&path={}", w.repo, q(path)), vec![]);
            prop_assert_eq!(r.status, 404, "{}: {}", path, r.body);
        }
    }

    #[test]
    fn the_plan_confirmed_is_the_plan_that_runs(
        ahead: bool,
        trunk: bool,
        m in prop::sample::select(&ALL[..]),
        twice: bool,
    ) {
        let w = World::new(ahead);
        if trunk {
            w.happens(Meanwhile::TrunkMoves);
        }
        let home = w.get("home?x=1");
        let row = home["mine"].as_array().unwrap().iter().find(|r| r["branch"] == "low").cloned().unwrap();
        let op = match row["op"]["op"].as_str() {
            Some(op) => op.to_string(),
            None => "merge".to_string(),
        };
        let plan = w.get(&format!("plan?branch=low&op={op}&head={}", w.host_head()));
        prop_assert_eq!(&plan["blocked"], &Value::Null);
        let (before, merges) = (w.stack(), w.forge.merges().len());

        w.happens(m);
        let (now, refs) = (w.stack(), w.refs());
        let body = json!({ "branch": "low", "op": op, "fingerprint": plan["fingerprint"] });
        let r = w.post("act", body.clone());
        if now == before {
            prop_assert_eq!(r.status, 200, "nothing moved and it was refused: {}", r.body);
            let did: Value = serde_json::from_str(&r.body).unwrap();
            prop_assert_eq!(&did["stopped"], &Value::Null);
            prop_assert!(w.refs() != refs || w.forge.merges().len() > merges, "it did what it said: {did}");
            if twice {
                // The same button pressed on the plan that has already run.
                let (after, n) = (w.refs(), w.forge.merges().len());
                let again = w.post("act", body);
                prop_assert!(again.status >= 400, "{}", again.body);
                prop_assert_eq!((w.refs(), w.forge.merges().len()), (after, n));
            }
        } else {
            prop_assert_eq!(r.status, 409, "{}", r.body);
            prop_assert_eq!(w.refs(), refs, "refused, and it changed something");
            prop_assert_eq!(w.forge.merges().len(), merges);
        }
    }

    #[test]
    fn an_undo_puts_back_what_the_write_moved_and_nothing_else(
        ahead: bool,
        trunk: bool,
        m in prop::sample::select(&ALL[..]),
        planned_after: bool,
    ) {
        prop_assume!(ahead || trunk);
        let w = World::new(ahead);
        if trunk {
            w.happens(Meanwhile::TrunkMoves);
        }
        let by_name = || -> std::collections::BTreeMap<String, String> {
            w.refs().lines().filter_map(|l| l.split_once(' ')).map(|(n, s)| (n.into(), s.into())).collect()
        };
        let change = w.get("change?pr=1");
        prop_assert_eq!(&change["undo"], &Value::Null, "nothing was written yet");
        let op = change["op"]["op"].as_str().unwrap().to_string();
        let first = by_name();
        let plan = w.get(&format!("plan?branch=low&op={op}&head={}", w.host_head()));
        let r = w.post("act", json!({ "branch": "low", "op": op, "fingerprint": plan["fingerprint"] }));
        prop_assert_eq!(r.status, 200, "{}", r.body);
        let wrote = by_name();
        let did: Value = serde_json::from_str(&r.body).unwrap();
        prop_assert_eq!(&did["undo"], &json!(op != "merge"), "{} {}", op, did);
        if op == "merge" {
            return Ok(());
        }
        let moved: Vec<&String> = wrote.keys().filter(|n| first.get(*n) != wrote.get(*n)).collect();
        let ask = || w.ask("GET", format!("/v1/plan?repo={}&branch=low&op=undo", w.repo), vec![]);
        let mut plan = ask();
        prop_assert_eq!(plan.status, 200, "{}", plan.body);
        w.happens(m);
        if planned_after {
            plan = ask();
        }
        let now = by_name();
        let touched = moved.iter().any(|n| now.get(*n) != wrote.get(*n));
        let plan: Value = serde_json::from_str(&plan.body).unwrap();
        prop_assert_eq!(plan["blocked"] != Value::Null, planned_after && touched, "{}", plan);
        let offered = w.get("change?pr=1")["undo"] != Value::Null;
        prop_assert_eq!(offered, !touched);
        let r = w.post("act", json!({ "branch": "low", "op": "undo", "fingerprint": plan["fingerprint"] }));
        prop_assert_eq!(r.status == 200, !touched, "{}", r.body);
        let after = by_name();
        for (name, sha) in &now {
            let want = if !touched && moved.contains(&name) { &first[name] } else { sha };
            prop_assert_eq!(&after[name], want, "{}", name);
        }
        prop_assert_eq!(after.len(), now.len());
        if !touched {
            prop_assert_eq!(&w.get("change?pr=1")["undo"], &Value::Null, "undone once");
        }
    }

    #[test]
    fn what_a_page_offers_runs_and_comes_back(
        ahead: bool,
        trunk: bool,
        theirs: bool,
        up: bool,
        loose_up: bool,
        own_trunk: bool,
        which in prop::sample::select(&["low", "high", "loose", "done", "main"][..]),
        op: prop::sample::Index,
        way: prop::sample::Index,
    ) {
        let w = World::scene(Scene { ahead, trunk, theirs, up, loose_up, own_trunk, which });
        let g = &w.work;
        let page = w.get(&format!("change?branch={which}"));
        let mut offered: Vec<Value> = page["more"].as_array().unwrap().clone();
        offered.extend(page["op"].as_object().map(|o| Value::Object(o.clone())));
        // What stands first is never a dead end, and what stands there instead is under it and has a way on.
        let first = page["op"]["op"].as_str().filter(|op| !["merge", "ready"].contains(op));
        if let Some(first) = first {
            let ask = |how: &str| w.get(&format!("plan?branch={which}&op={first}{how}"));
            let plan = ask("");
            let plan = match plan["ways"][0]["id"].as_str() {
                Some(how) => ask(&format!("&how={how}")),
                None => plan,
            };
            prop_assert_eq!(&plan["blocked"], &Value::Null, "{} is first on {}", first, which);
        }
        if let Some(below) = page["below"]["branch"].as_str() {
            prop_assert_eq!((which, below), ("high", "low"));
            prop_assert!(first.is_none() && !w.get("change?branch=low")["op"].is_null());
        }
        offered.retain(|o| o["op"] != "ready");
        let list = w.get("branches?x=1");
        // A hold on its row in a list offers what its page does.
        let home = w.get("home?x=1");
        let new = home["offers"].as_array().unwrap();
        prop_assert!(new.iter().any(|r| r["branch"] == "loose"), "new work is offered: {}", home["offers"]);
        let rows = home["mine"].as_array().unwrap().iter().chain(new).chain(list["rows"].as_array().unwrap());
        for row in rows.filter(|r| r["branch"] == *which) {
            prop_assert_eq!(&row["more"], &page["more"]);
        }
        if which == "main" {
            offered.extend(list["clean_up"].as_object().map(|o| Value::Object(o.clone())));
        }
        prop_assume!(!offered.is_empty());
        let op = offered[op.index(offered.len())]["op"].as_str().unwrap().to_string();
        // What the page of the pull request says its head is, which is what the app sends back.
        let head = match w.forge.list_open_prs().unwrap().iter().find(|p| p.source_branch == which) {
            Some(p) => w.get(&format!("change?pr={}", p.id))["head"].as_str().unwrap().to_string(),
            None => String::new(),
        };
        let ask = |how: &str| w.get(&format!("plan?branch={which}&op={op}&head={head}{how}"));
        let mut plan = ask("");
        let ways = plan["ways"].as_array().unwrap().clone();
        let mut how = Value::Null;
        if !ways.is_empty() && op != "merge" {
            how = ways[way.index(ways.len())]["id"].clone();
            plan = ask(&format!("&how={}", how.as_str().unwrap()));
        }
        if plan["blocked"] != Value::Null {
            return Ok(());
        }
        prop_assert!(!plan["steps"].as_array().unwrap().is_empty(), "{} {}", op, plan);
        let git = murdock_core::git::Git::open(g).unwrap();
        let records = || {
            let store = stack::Store::load(&git).unwrap();
            format!("{:?} {:?}", store.branches, store.dismissed)
        };
        let origin = || sh(g, &["ls-remote", "origin", "refs/heads/*"]);
        let hosts = || format!("{:?} {:?}", w.forge.list_open_prs().unwrap(), w.forge.merges().len());
        let stood = (w.refs(), records(), origin(), hosts());
        let r = w.post("act", json!({ "branch": which, "op": op, "fingerprint": plan["fingerprint"], "how": how }));
        prop_assert_eq!(r.status, 200, "{} on {}: {} {}", op, which, r.body, plan);
        let did: Value = serde_json::from_str(&r.body).unwrap();
        prop_assert!((w.refs(), records(), origin(), hosts()) != stood, "{} changed nothing: {}", op, did);
        prop_assert_eq!(&did["gone"], &json!(!git.branch_exists(which)));
        if which == "loose" && op != "undo" {
            let home = w.get("home?x=1");
            let in_list = |l: &str| home[l].as_array().unwrap().iter().any(|r| r["branch"] == "loose");
            prop_assert!(!in_list("offers"), "{} answers the offer", op);
            prop_assert_eq!(in_list("mine"), ["open", "open_on_host", "retarget"].contains(&op.as_str()), "{}", op);
        }
        if did["undo"] == json!(true) {
            prop_assert_eq!(hosts(), stood.3, "{} told the host and can still be undone", op);
            let plan = w.get(&format!("plan?branch={which}&op=undo"));
            let r = w.post("act", json!({ "branch": which, "op": "undo", "fingerprint": plan["fingerprint"] }));
            prop_assert_eq!(r.status, 200, "{} {}", op, r.body);
            prop_assert_eq!((w.refs(), records(), origin()), (stood.0, stood.1, stood.2), "{}", op);
        }
    }

    #[test]
    fn a_merge_is_of_what_was_read(m in prop::sample::select(&ALL[..]), silent: bool) {
        let w = World::new(false);
        if silent {
            w.forge.says_no_head();
        }
        let change = w.get("change?pr=1");
        let read = change["head"].as_str().unwrap().to_string();
        w.happens(m);
        let moved = !w.host_head().starts_with(&read) && !read.starts_with(&w.host_head());
        let path = format!("/v1/plan?repo={}&branch=low&op=merge&head={read}", w.repo);
        let r = w.ask("GET", path, vec![]);
        prop_assert!(!(moved && r.status == 200), "planned commits nobody read: {}", r.body);
        if m == Meanwhile::Nothing {
            prop_assert_eq!(r.status, 200, "{}", r.body);
        }
    }

    /// A merge lands the way that was shown and with the words that were sent, and no other way.
    #[test]
    fn a_merge_lands_as_it_was_confirmed(
        shown in prop::sample::select(&[None, Some("squash"), Some("merge"), Some("fast_forward")][..]),
        sent in prop::sample::select(&[None, Some("squash"), Some("merge"), Some("fast_forward")][..]),
        words in prop::option::of("[a-z]{1,8}( [a-zé🦀]{1,8}){0,2}"),
    ) {
        let w = World::new(false);
        let head = w.get("change?pr=1")["head"].as_str().unwrap().to_string();
        let how = shown.map(|h| format!("&how={h}")).unwrap_or_default();
        let plan = w.get(&format!("plan?branch=low&op=merge&head={head}{how}"));
        let on = plan["ways"].as_array().unwrap().iter().find(|x| x["on"] == true).unwrap()["id"].clone();
        if let Some(h) = shown { prop_assert_eq!(&on, h); }
        let r = w.post("act", json!({
            "branch": "low", "op": "merge", "fingerprint": plan["fingerprint"], "how": sent, "message": words,
        }));
        // Leaving the way out is the computer's own choice, which is a way like the others.
        let own = w.ask("GET", format!("/v1/plan?repo={}&branch=low&op=merge&head={head}", w.repo), vec![]);
        let merges = w.forge.merges();
        if r.status == 200 {
            let landed = match merges[0].1 {
                MergeStrategy::Squash => "squash",
                MergeStrategy::MergeCommit => "merge",
                MergeStrategy::FastForward => "fast_forward",
                MergeStrategy::Rebase => "rebase",
            };
            prop_assert_eq!(&on, landed);
            prop_assert!(sent.is_none_or(|x| on == x));
            let wrote = w.forge.merge_words().remove(0);
            match words {
                Some(x) => prop_assert_eq!(wrote.as_deref(), Some(x.as_str())),
                None => prop_assert_eq!(wrote.as_deref(), plan["writes"]["text"].as_str()),
            }
        } else {
            prop_assert!(merges.is_empty() && own.status == 200, "refused, and it merged");
            // Another way than the one shown, or words where that way writes none.
            prop_assert!(sent.is_some_and(|x| on != x) || (sent.is_none() && shown.is_some()) || (words.is_some() && on == "fast_forward"));
        }
    }

    /// A merge of a branch that sits in a worktree of its own and names tasks.
    #[test]
    fn a_merge_moves_its_tasks_and_takes_its_worktree(
        pick in prop::option::of(prop::sample::select(&["In Progress", "In Review", "Done", "Nowhere"][..])),
        held in prop::sample::select(&["clean", "changes", "none"][..]),
        refused: bool, ticked: bool,
    ) {
        let w = World::new(false);
        w.forge.update_pr_text(1, Some("KAN-1 and KAN-2, in UTF-8"), None).unwrap();
        sh(&w.work, &["checkout", "-q", "main"]);
        let tree = w.work.parent().unwrap().join("tree");
        if held != "none" {
            sh(&w.work, &["worktree", "add", "-q", tree.to_str().unwrap(), "low"]);
        }
        if held == "changes" {
            std::fs::write(tree.join("mine.txt"), "mine").unwrap();
        }
        let keys = ["KAN-1".to_string(), "KAN-2".to_string()];
        let stands = || -> Vec<String> { w.tracker.issues(&keys).unwrap().into_iter().map(|i| i.status).collect() };
        let before = stands();
        let head = w.host_head();
        let ask = |how: &str| w.get(&format!("plan?branch=low&op=merge&head={head}{how}"));
        let mut plan = ask("");
        let ticks = labels(&plan["ticks"]);
        let tick = ("Remove the worktree tree".to_string(), false);
        prop_assert_eq!(ticks.get(1), (held != "none").then_some(&tick), "off until somebody ticks it");
        prop_assert!(!plan["steps"].to_string().contains("worktree"), "{}", plan);
        let mut how = Value::Null;
        if ticked && held != "none" {
            how = plan["ticks"][1]["id"].clone();
            plan = ask(&format!("&how={}", how.as_str().unwrap()));
        }
        prop_assert_eq!(&plan["moves"]["keys"], &json!(keys));
        let goes = plan["steps"].to_string().contains("worktree");
        prop_assert_eq!(goes, held == "clean" && ticked);
        if refused {
            w.theirs();
        }
        let r = w.post("act", json!({
            "branch": "low", "op": "merge", "fingerprint": plan["fingerprint"], "move_to": pick, "how": how,
        }));
        let nowhere = pick == Some("Nowhere");
        prop_assert_eq!(r.status == 200, !refused && !nowhere, "{}", r.body);
        let moved = pick.filter(|_| r.status == 200);
        for (was, is) in before.iter().zip(stands()) {
            prop_assert_eq!(moved.unwrap_or(was), is, "{}", r.body);
        }
        prop_assert_eq!(tree.exists(), held != "none" && !(goes && r.status == 200), "{}", r.body);
        let here = !sh(&w.work, &["branch", "--list", "low"]).is_empty();
        prop_assert_eq!(here, r.status != 200 || tree.exists(), "the branch stays with its folder: {}", r.body);
        let kept = w.session.merge_picks.lock().unwrap().remove_worktree;
        prop_assert_eq!(kept, (r.status == 200 && how != Value::Null).then_some(true), "what was ticked is remembered");
        if held == "changes" {
            prop_assert!(tree.join("mine.txt").exists(), "nothing only here is lost");
        }
    }

    /// A merge names, before it is pressed, every branch its receipt then names: what it points
    /// elsewhere, deletes, restacks and pushes. And no branch on origin or pull request moves without its name
    /// there, also beside a stranger's of the same name and where nothing of mine is written down here.
    #[test]
    fn a_merge_names_every_branch_it_moves(
        way in prop::sample::select(&["squash", "merge", "fast_forward", "rebase"][..]),
        above in prop::sample::select(&["nothing", "here", "pushed"][..]),
        (top, beside, met, tree, dirty) in any::<(bool, bool, bool, bool, bool)>(),
        into in prop::sample::select(&["main", "test", "mine", "mine, unpushed", "mine, no request"][..]),
        kind in prop::sample::select(ProviderKind::ALL.to_vec()), strangers: bool,
    ) {
        let w = World::on(kind, false);
        let git = unkept(&w.work);
        w.forge.moves_refs(Path::new(&sh(&w.work, &["remote", "get-url", "origin"])));
        w.forge.set_strategies(&WAYS);
        let sits = |branch: &str, on: &str| {
            sh(&w.work, &["checkout", "-q", on]);
            sh(&w.work, &["checkout", "-qb", branch]);
            commit(&w.work, &format!("{branch}.txt"), "x\n", branch);
            stack::track(&git, branch, on).unwrap();
        };
        let opens = |branch: &str, on: &str| {
            sh(&w.work, &["push", "-q", "origin", branch]);
            w.forge.create_pr(&murdock_core::forge::fake::opens(branch, on)).unwrap();
            w.forge.set_source_commit(branch, &sh(&w.work, &["rev-parse", branch]));
        };
        match above {
            "nothing" => {
                stack::untrack(&git, "high").unwrap();
                sh(&w.work, &["branch", "-D", "high"]);
            }
            _ if top => sits("top", "high"),
            _ => {}
        }
        if above == "pushed" {
            opens("high", "low");
        }
        if beside {
            sits("beside", "low");
            opens("beside", "low");
        }
        // Into a branch that is not trunk: nobody's pull request, or one of mine.
        let (kept, mine) = (into == "mine, unpushed", into.starts_with("mine"));
        let (squashed, asks) = (kept && ["squash", "rebase"].contains(&way), into != "mine, no request");
        let into = if into == "main" { "main" } else { "test" };
        if into == "test" {
            sh(&w.work, &["branch", "-q", "test", "main"]);
            sh(&w.work, &["push", "-q", "origin", "test"]);
            sh(&w.work, &["fetch", "-q"]);
            w.forge.update_pr_destination(1, "test").unwrap();
            stack::track(&git, "low", "test").unwrap();
            if mine {
                stack::track(&git, "test", "main").unwrap();
                if asks {
                    opens("test", "main");
                }
            }
            if kept {
                // A commit of it that went up with `low` alone.
                sh(&w.work, &["checkout", "-q", "test"]);
                commit(&w.work, "kept.txt", "x\n", "Not pushed");
                sh(&w.work, &["rebase", "-q", "test", "low"]);
                sh(&w.work, &["push", "-qf", "origin", "low"]);
                w.forge.set_source_commit("low", &sh(&w.work, &["rev-parse", "low"]));
                stack::track(&git, "low", "test").unwrap();
            }
        }
        if !met {
            sh(&w.work, &["update-ref", "-d", "refs/murdock/data"]);
        }
        sh(&w.work, &["checkout", "-q", if tree { "main" } else { "low" }]);
        if tree {
            let path = w.work.parent().unwrap().join("tree");
            sh(&w.work, &["worktree", "add", "-q", path.to_str().unwrap(), "low"]);
        } else if dirty {
            std::fs::write(w.work.join("code.txt"), "mine").unwrap();
        }
        if strangers {
            w.forge.open_from_fork("bob", "low", "main");
            w.forge.open_from_fork("bob", "high", "low");
        }
        let origin = sh(&w.work, &["remote", "get-url", "origin"]);
        let heads = || tips(Path::new(&origin));
        let goes = || -> Vec<(u64, String)> {
            w.forge.list_open_prs().unwrap().into_iter().map(|p| (p.id, p.destination_branch)).collect()
        };
        let (heads_before, went) = (heads(), goes());
        let on = || sh(&w.work, &["symbolic-ref", "--short", "HEAD"]);
        let was_on = on();
        let ours = w.forge.list_open_prs().unwrap().into_iter().filter(|p| !p.from_fork);
        let opened: Vec<(u64, String)> = ours.map(|p| (p.id, p.source_branch)).collect();
        let plan = w.get(&format!("plan?branch=low&pr=1&op=merge&how={way}&head={}", w.host_head()));
        let r = w.post("act", json!({
            "branch": "low", "pr": 1, "op": "merge", "how": way, "fingerprint": plan["fingerprint"],
        }));
        prop_assert_eq!(r.status, 200, "{}", r.body);
        let did: Value = serde_json::from_str(&r.body).unwrap();
        let steps: Vec<&str> = plan["steps"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        let notes = plan["notes"].as_array().unwrap().iter().filter_map(|n| n["says"].as_str());
        let says: Vec<&str> = steps.into_iter().chain(notes).collect();
        let named = |word: &str| says.iter().any(|s| s.split(' ').any(|w| w == word));
        let heads_now = heads();
        let all = heads_before.keys().chain(heads_now.keys());
        for b in all.filter(|b| heads_before.get(*b) != heads_now.get(*b)) {
            let number = opened.iter().find(|(_, of)| of == b).map(|(id, _)| format!("#{id}"));
            let restacks = |id: &str| says.iter().any(|s| s.starts_with("Restack") && s.split(' ').any(|w| w == id));
            prop_assert!(named(b) || number.is_some_and(|id| restacks(&id)), "{b} moved on origin: {plan}");
        }
        for (id, to) in goes().iter().filter(|p| !went.contains(p)) {
            prop_assert!(named(&format!("#{id}")), "#{id} went to {to}: {plan}");
        }
        prop_assert_eq!(plan["steps"].to_string().contains(&format!("The checkout moves to {}\"", on())), on() != was_on, "{}", plan);
        let all = |v: &Value| -> Vec<String> {
            v.as_array().unwrap().iter().skip(1).map(|l| l.as_str().unwrap().to_string()).collect()
        };
        let mut told: Vec<String> = all(&plan["steps"]).iter().map(|l| {
            let words: Vec<&str> = l.split(' ').collect();
            match words[..] {
                ["Retarget", pr, "to", to] => format!("{pr} now targets {to}"),
                ["Delete", ..] => l.replacen("Delete", "Deleted", 1),
                // Where its own branch is deleted, said before and after.
                ["The", "checkout", "moves", "to", to] => format!("The checkout is on {to} now, as {was_on} is deleted"),
                ["Bring", ..] => l.replacen("Bring", "Brought", 1),
                ["Remove", ..] => l.replacen("Remove", "Removed", 1),
                _ => l.replacen("Restack", "Restacked", 1).replacen("ed and push ", "ed and pushed ", 1),
            }
        }).collect();
        // GitHub and GitLab moved it as the branch it went to was merged and deleted: the receipt has only the rest.
        let receipt = all(&did["lines"]);
        told.retain(|l| kind == ProviderKind::Bitbucket || !l.contains(" now targets ") || receipt.contains(l));
        // A branch the plan says stays is named too (`stacking-model.md` 31: uncommitted edits
        // keep only the checked-out branch whose files they are on).
        told.extend(plan["notes"].as_array().unwrap().iter().filter_map(|n| n["says"].as_str()).filter(|n| n.contains(" stays: ") || n.contains(" stays here: ")).map(str::to_string));
        let stays = plan["notes"].as_array().unwrap().iter().filter_map(|n| n["says"].as_str());
        told.extend(stays.filter_map(|n| n.split_once(" stays where it is: you have uncommitted changes in ")).map(|(b, file)| {
            format!("{b} stays where it is: you have uncommitted changes in {file}")
        }));
        // A commit a push shows for the first time is named before and after, with a way to keep it back only before.
        let notes = plan["notes"].as_array().unwrap().iter().filter_map(|n| n["says"].as_str());
        told.extend(notes.filter(|n| n.contains(" takes along ")).map(|n| n.split(". Push ").next().unwrap().to_string()));
        let mut lines = all(&did["lines"]);
        // `test` is not checked out anywhere: uncommitted edits in this checkout never keep it.
        prop_assert_eq!(told.contains(&"Brought test up to date here".into()), mine && (asks || met) && !squashed, "{}", plan);
        let left = lines.iter().position(|l| l.starts_with("test was not updated: "));
        prop_assert_eq!(left.is_some(), squashed, "{}", r.body);
        prop_assert_eq!(plan["notes"].to_string().contains("test is not brought up to date"), left.is_some(), "{}", plan);
        left.map(|at| lines.remove(at));
        // What `test` has here and not on origin, the pull request of what sits on it shows.
        let all_told = lines.len();
        lines.retain(|l| !l.contains("which does not have all that"));
        prop_assert!(lines.len() == all_told || kept, "{}", r.body);
        told.sort();
        lines.sort();
        let high = opened.iter().find(|(_, of)| of == "high").map(|(id, _)| format!("Restacked and pushed #{id}"));
        for l in lines.iter().filter(|l| !squashed && Some(*l) == high.as_ref()) {
            let origin = sh(&w.work, &["remote", "get-url", "origin"]);
            let on = std::process::Command::new("git")
                .args(["-C", &origin, "merge-base", "--is-ancestor", into, "high"]).status().unwrap();
            prop_assert!(on.success(), "{l}, and it is not on {into}");
        }
        prop_assert_eq!(told, lines, "{}\n{}", plan, r.body);
    }

    /// The same of a stack that landed, with one that had merged before and was not followed yet, or that merged, is
    /// gone from origin and has a commit since here, with what lands on it.
    #[test]
    fn what_follows_a_stacks_merge_is_what_the_sync_does(
        way in prop::sample::select(&WAYS[..]), both: bool,
        before in prop::sample::select(&["", "main", "test", "elsewhere", "since"][..]),
        kind in prop::sample::select(ProviderKind::ALL.to_vec()), strangers: bool, deletes: bool,
    ) {
        // Trunk has moved on by then, and `low` cannot be fast-forwarded into it.
        let moved_on = matches!(before, "since" | "main");
        let way = if moved_on && way == MergeStrategy::FastForward { MergeStrategy::Squash } else { way };
        let w = World::on(kind, false);
        let git = unkept(&w.work);
        w.forge.moves_refs(Path::new(&sh(&w.work, &["remote", "get-url", "origin"])));
        let sits = |branch: &str, on: &str, opens: bool| {
            if !git.branch_exists(branch) {
                sh(&w.work, &["checkout", "-q", on]);
                sh(&w.work, &["checkout", "-qb", branch]);
                commit(&w.work, &format!("{branch}.txt"), "x\n", branch);
                stack::track(&git, branch, on).unwrap();
            }
            if opens {
                sh(&w.work, &["push", "-q", "origin", branch]);
                let pr = w.forge.create_pr(&murdock_core::forge::fake::opens(branch, on)).unwrap();
                w.forge.set_source_commit(branch, &sh(&w.work, &["rev-parse", branch]));
                return pr.id;
            }
            0
        };
        let high = sits("high", "low", true);
        sits("top", "high", true);
        sits("last", "top", false);
        let lands = |id: u64| {
            let head = w.forge.get_pr(id).unwrap().source_commit;
            if id == 1 || id == high {
                w.forge.update_pr_destination(id, "main").ok();
            }
            let into = w.forge.get_pr(id).unwrap().destination_branch;
            let req = MergeRequest { strategy: way, head, close_source_branch: deletes, ..Default::default() };
            rules::merge_into(w.forge.as_ref(), id, &into, &req).one().unwrap();
        };
        if before == "since" {
            let under = sits("under", "main", true);
            let head = w.forge.get_pr(under).unwrap().source_commit;
            let req = MergeRequest { head, close_source_branch: true, ..Default::default() };
            w.forge.merge(under, &req).unwrap();
            sh(&w.work, &["checkout", "-q", "under"]);
            commit(&w.work, "since.txt", "x\n", "since");
            stack::sync(&git, w.forge.as_ref()).unwrap();
            stack::track(&git, "low", "under").unwrap();
        } else if !before.is_empty() {
            if before == "test" {
                sh(&w.work, &["branch", "-q", "test", "main"]);
                stack::track(&git, "test", "main").unwrap();
                sits("test", "main", true);
            }
            // `parent` is on origin alone: merged there, what sat on `old` belongs on main here.
            let old = sits("old", if before == "elsewhere" { "main" } else { before }, true);
            if before == "elsewhere" {
                w.forge.update_pr_destination(old, "parent").unwrap();
            }
            sits("on-old", "old", true);
            lands(old);
            sh(&w.work, &["fetch", "-q"]);
        }
        sh(&w.work, &["checkout", "-q", "main"]);
        if strangers {
            w.forge.open_from_fork("bob", "low", "main");
        }
        let store = stack::Store::load(&git).unwrap();
        let infos = stack::branch_states(&git, w.forge.as_ref(), &store, &[]).unwrap();
        let open = w.forge.list_open_prs().unwrap();
        let landed: &[&str] = if both { &["low", "high"] } else { &["low"] };
        let there = if deletes { stack::effect::There::Goes } else { stack::effect::There::Stays };
        let said = stack::effect::after_merge((&git, w.forge.as_ref(), there), &open, &infos, landed, way, &[]).unwrap();
        if both && kind == ProviderKind::GitHub {
            // One request merges both there.
            w.forge.update_pr_destination(high, "main").unwrap();
        }
        lands(1);
        if both {
            lands(high);
        }
        // What the host moved by itself as the branch it went to was merged and deleted.
        let moved = |e: &stack::effect::Effect| match e {
            stack::effect::Effect::Retarget { pr, to, .. } => w.forge.get_pr(*pr).unwrap().destination_branch == *to,
            _ => false,
        };
        let said: Vec<String> = said.effects.iter().filter(|e| !moved(e)).map(|e| e.will()).collect();
        let done = stack::sync(&git, w.forge.as_ref()).unwrap();
        prop_assert!(done.stopped.is_none(), "{:?}", done);
        let did = done.done.iter().filter_map(|l| stack::effect::Effect::of(l));
        prop_assert_eq!(said, did.map(|e| e.will()).collect::<Vec<_>>(), "{:?}", done);
    }

    /// A file stays viewed exactly until it is unmarked or its own lines change.
    #[test]
    fn a_mark_stands_until_the_file_changes(
        presses in prop::collection::vec(any::<bool>(), 1..5), m in prop::sample::select(&ALL[..]),
    ) {
        let w = World::new(false);
        let c = w.get("change?pr=1");
        let path = c["files"][0]["path"].as_str().unwrap().to_string();
        for on in &presses {
            let r = w.post("viewed", json!({ "pr": 1, "branch": null, "path": path, "rev": c["rev"], "on": on }));
            prop_assert_eq!(r.status, 200, "{}", r.body);
        }
        let lines = |c: &Value| w.get(&format!("file?pr=1&path={path}&rev={}", c["rev"].as_str().unwrap()))["hunks"].clone();
        let read = lines(&c);
        w.happens(m);
        let now = w.get("change?pr=1");
        let same = lines(&now) == read;
        let row = now["files"].as_array().unwrap().iter().find(|f| f["path"] == path.as_str()).unwrap().clone();
        prop_assert_eq!(&row["viewed"], presses.last().unwrap() & same);
    }

    #[test]
    fn an_approval_is_of_what_was_read(ahead: bool, m in prop::sample::select(&ALL[..]), silent: bool) {
        let w = World::new(ahead);
        if silent {
            w.forge.says_no_head();
        }
        w.forge.set_author("low", "Ann");
        let change = w.get("change?pr=1");
        let head = w.host_head();
        w.happens(m);
        let r = w.post("verdict", json!({ "pr": 1, "verdict": "approved", "head": change["head"] }));
        let moved = w.host_head() != head;
        prop_assert_eq!(r.status, if moved { 409 } else { 200 }, "{}", r.body);
        prop_assert_eq!(w.forge.calls("approve"), usize::from(!moved));
    }

    #[test]
    fn the_last_answer_is_the_one_that_stands(
        given in prop::collection::vec(
            prop::sample::select(&[None, Some("approved"), Some("changes_requested")][..]), 1..6),
    ) {
        let w = World::new(false);
        for verdict in given {
            let head = w.get("change?pr=1")["head"].clone();
            let r = w.post("verdict", json!({ "pr": 1, "verdict": verdict, "head": head }));
            prop_assert_eq!(r.status, 200, "{}", r.body);
            let pr = w.forge.get_pr(1).unwrap();
            let me = pr.reviewers.iter().find(|r| r.is_me);
            prop_assert_eq!(
                me.map_or((false, false), |r| (r.approved, r.changes_requested)),
                (verdict == Some("approved"), verdict == Some("changes_requested"))
            );
        }
    }

    #[test]
    fn text_is_written_over_only_as_it_was_read(
        what in prop::sample::select(&["title", "description", "comment"][..]),
        by_another: bool,
        was in "[a-z]{1,8}( [a-z]{1,8}){0,3}",
        now in "[a-z]{1,8}(\\n[a-zé🦀]{1,8}){0,3}",
        other in "[A-Z]{3,9}",
    ) {
        let w = World::new(false);
        let c = w.forge.comment(Posting::for_a_test(), 1, &was, &CommentOn::Change).unwrap();
        w.forge.update_pr_text(1, Some(&was), Some(&was)).unwrap();
        let stands = || {
            let pr = w.forge.get_pr(1).unwrap();
            match what {
                "title" => pr.title,
                "description" => pr.description,
                _ => w.forge.comments(1).unwrap().into_iter().find(|x| x.id == c.id).unwrap().body,
            }
        };
        if by_another {
            w.forge.update_pr_text(1, Some(&other), Some(&other)).unwrap();
            w.forge.update_comment(1, c.id, &other).unwrap();
        }
        let before = stands();
        let mut edit = json!({ "type": what, "was": was, "now": now });
        if what == "comment" {
            edit["comment"] = json!(c.id);
        }
        let r = w.post("edit", json!({ "pr": 1, "edit": edit }));
        prop_assert_eq!(r.status, if by_another { 409 } else { 200 }, "{}", r.body);
        prop_assert_eq!(stands(), if by_another { before } else { now });
    }

    #[test]
    fn nobody_is_dropped_by_another_press(
        presses in prop::collection::vec((prop::sample::select(&["ada", "grace", "linus"][..]), any::<bool>()), 1..8),
    ) {
        let w = World::new(false);
        let all = w.get("members?x=1");
        let ids: Vec<String> = all.as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap().into()).collect();
        let mut asked = std::collections::BTreeSet::new();
        for (who, on) in presses {
            // Names stand for places in the roster, so this holds for whoever the host has.
            let id = &ids[["ada", "grace", "linus"].iter().position(|x| *x == who).unwrap() % ids.len()];
            let one = json!([id]);
            let (add, remove) = if on { (one, json!([])) } else { (json!([]), one) };
            if on { asked.insert(id.clone()); } else { asked.remove(id); }
            let r = w.post("edit", json!({ "pr": 1, "edit": { "type": "reviewers", "add": add, "remove": remove } }));
            prop_assert_eq!(r.status, 200, "{}", r.body);
            let now = w.forge.get_pr(1).unwrap().reviewers.into_iter().filter_map(|r| r.id).collect::<std::collections::BTreeSet<_>>();
            prop_assert_eq!(&now, &asked);
        }
    }
}

/// Nothing says what was on origin before, so neither way is ticked and a press without one runs nothing.
#[test]
fn a_pull_that_cannot_tell_waits_for_a_pick() {
    let w = World::new(false);
    let g = &w.work;
    commit(g, "mine.txt", "mine\n", "Mine");
    let other = w.somebody();
    sh(&other, &["checkout", "-q", "-B", "low", "origin/low"]);
    commit(&other, "hers.txt", "hers\n", "Hers");
    sh(&other, &["push", "-q", "origin", "low"]);
    sh(g, &["fetch", "-q"]);
    sh(g, &["reflog", "expire", "--expire=now", "--expire-unreachable=now", "--all"]);
    let was = w.refs();
    let ask = |how: &str| w.get(&format!("plan?branch=low&op=pull{how}"));
    let press = |plan: &Value, how: Value| {
        let sent = json!({ "branch": "low", "op": "pull", "fingerprint": plan["fingerprint"], "how": how });
        w.post("act", sent).status
    };
    let opens = ask("");
    assert!(opens["blocked"].as_str().unwrap().starts_with("My 1 commit may have been on origin"), "{opens}");
    let ways = opens["ways"].as_array().unwrap();
    assert!(ways.len() == 2 && ways.iter().all(|x| x["on"] == false), "{opens}");
    assert_ne!(press(&opens, Value::Null), 200);
    assert_eq!(w.refs(), was);
    let how = ways[1]["id"].clone();
    let plan = ask(&format!("&how={}", how.as_str().unwrap()));
    assert_eq!((&plan["blocked"], press(&plan, how)), (&Value::Null, 200), "{plan}");
    assert_eq!(sh(g, &["log", "-2", "--format=%s", "low"]), "Mine\nHers");
}

/// A removed line is numbered on where the branch left its base, so another base numbers it anew
/// though the head is the one that was read.
#[test]
fn a_removed_line_is_not_commented_on_under_another_base() {
    let w = World::new(false);
    let rev = w.get("change?pr=1")["rev"].as_str().unwrap().to_string();
    let gone = w.code(&rev).into_iter().find(|l| l["new"].is_null()).unwrap();
    // `code.txt` is not in the new base at all.
    sh(&w.work, &["push", "-q", "origin", "main~2:refs/heads/bare"]);
    w.forge.update_pr_destination(1, "bare").unwrap();
    let at = json!({ "path": "code.txt", "new": null, "old": gone["old"] });
    let r = w.post("comment", json!({ "pr": 1, "body": "Why?", "at": at, "rev": rev }));
    assert_eq!(r.status, 409, "{}", r.body);
    assert!(w.forge.comments(1).unwrap().is_empty());
    // Back where it was read into, the line is the one that was read.
    w.forge.update_pr_destination(1, "main").unwrap();
    let r = w.post("comment", json!({ "pr": 1, "body": "Why?", "at": at, "rev": rev }));
    assert_eq!(r.status, 200, "{}", r.body);
}

/// A bundle or a source map is one line of many megabytes. Its start crosses and says so, also among the lines of the
/// whole file, and a comment on it is on the line all the same.
#[test]
fn a_line_of_many_megabytes_crosses_as_its_start() {
    let w = World::new(false);
    commit(&w.work, "app.js.map", &format!("{}\nlast\n", "ab1,".repeat(3_750_000)), "The map");
    sh(&w.work, &["push", "-q", "origin", "low"]);
    w.forge.set_source_commit("low", &sh(&w.work, &["rev-parse", "low"]));
    let rev = w.get("change?pr=1")["rev"].as_str().unwrap().to_string();
    for page in [format!("file?pr=1&path=app.js.map&rev={rev}"), "source?pr=1&path=app.js.map".into()] {
        let said = w.get(&page);
        assert!(said.to_string().len() < 200_000, "{page}");
        let lines = said["hunks"][0]["lines"].as_array().unwrap();
        assert_eq!(words(&lines[0]).len(), 10_000);
        assert_eq!(lines[0]["cut"], "First 10,000 characters of 15.0 MB");
        assert_eq!((words(&lines[1]).as_str(), &lines[1]["cut"]), ("last", &Value::Null));
        assert_eq!(said["note"], Value::Null, "every line is there");
    }
    let at = json!({ "path": "app.js.map", "new": 1, "old": null });
    let r = w.post("comment", json!({ "pr": 1, "body": "Why is it here?", "at": at, "rev": rev }));
    assert_eq!(r.status, 200, "{}", r.body);
    let said = w.forge.comments(1).unwrap();
    assert_eq!(said[0].inline.as_ref().map(|a| (a.path.as_str(), a.to)), Some(("app.js.map", Some(1))));
}

/// Nor while origin does not answer: what the base is now is not known, and that is said. A line the
/// change added asks origin nothing.
#[test]
fn a_removed_line_waits_for_a_base_that_cannot_be_read() {
    for held in [false, true] {
        let w = World::new(false);
        let rev = w.get("change?pr=1")["rev"].as_str().unwrap().to_string();
        let lines = w.code(&rev);
        let say = |old: bool| {
            let line = lines.iter().find(|l| l[if old { "new" } else { "old" }].is_null()).unwrap();
            let at = json!({ "path": "code.txt", "new": line["new"], "old": line["old"] });
            let body = json!({ "pr": 1, "body": "Why?", "at": at, "rev": rev });
            if !held {
                return w.post("comment", body);
            }
            assert_eq!(w.post("review/add", body).status, 200);
            w.post("review/send", json!({ "pr": 1, "comments": 1 }))
        };
        let origin = w.work.parent().unwrap().join("origin.git");
        let away = origin.with_extension("away");
        std::fs::rename(&origin, &away).unwrap();
        let r = say(false);
        assert_eq!(r.status, 200, "{}", r.body);
        let r = say(true);
        assert_eq!(r.status, 409, "{}", r.body);
        assert!(r.body.contains("origin/main could not be read"), "{}", r.body);
        assert_eq!(w.forge.comments(1).unwrap().len(), 1);
        std::fs::rename(&away, &origin).unwrap();
    }
}

/// The same of one held back in a review: it goes to the line it was written on, wherever that is
/// in the new base, or nothing is sent.
#[test]
fn a_held_comment_on_a_removed_line_follows_it_to_another_base_or_stays() {
    for (into, finds_it) in [("bare", false), ("taller", true)] {
        let w = World::new(false);
        let rev = w.get("change?pr=1")["rev"].as_str().unwrap().to_string();
        let gone = w.code(&rev).into_iter().find(|l| l["new"].is_null()).unwrap();
        let gone = gone["old"].as_u64().unwrap() as u32;
        let at = json!({ "path": "code.txt", "new": null, "old": gone });
        let r = w.post("review/add", json!({ "pr": 1, "body": "Why?", "at": at, "rev": rev }));
        assert_eq!(r.status, 200, "{}", r.body);
        // `bare` has no such file. `taller` has `low`'s change too, under two lines more.
        sh(&w.work, &["push", "-q", "origin", "main~2:refs/heads/bare"]);
        sh(&w.work, &["checkout", "-q", "main"]);
        commit(&w.work, "code.txt", &format!("above one\nabove two\n{}", lines(0, 30)), "Taller");
        sh(&w.work, &["push", "-q", "origin", "HEAD:refs/heads/taller"]);
        sh(&w.work, &["checkout", "-q", "low"]);
        sh(&w.work, &["rebase", "-q", "main"]);
        sh(&w.work, &["push", "-q", "-f", "origin", "low"]);
        w.forge.set_source_commit("low", &sh(&w.work, &["rev-parse", "low"]));
        w.forge.update_pr_destination(1, into).unwrap();
        let r = w.post("review/send", json!({ "pr": 1, "comments": 1 }));
        assert_eq!(r.status == 200, finds_it, "{into}: {}", r.body);
        let on: Vec<_> = w.forge.comments(1).unwrap().into_iter().filter_map(|c| c.inline?.from).collect();
        assert_eq!(on, if finds_it { vec![gone + 2] } else { vec![] }, "{into}");
    }
}

#[test]
fn a_branch_whose_parent_was_deleted_is_put_on_another() {
    let w = World::new(false);
    sh(&w.work, &["checkout", "-q", "main"]);
    sh(&w.work, &["branch", "-q", "-D", "low"]);
    sh(&w.work, &["push", "-q", "origin", ":low"]);
    let page = w.get("change?branch=high");
    assert_eq!(
        (&page["op"]["op"], &page["op"]["label"]),
        (&json!("retarget"), &json!("Put on main")),
        "{page}"
    );
    let plan = w.get("plan?branch=high&op=retarget");
    assert_eq!(plan["blocked"], Value::Null, "{plan}");
    assert!(plan.to_string().contains("of low along, as "), "{plan}");
    let r = w.post("act", json!({ "branch": "high", "op": "retarget", "fingerprint": plan["fingerprint"] }));
    assert_eq!(r.status, 200, "{}", r.body);
    assert_ne!(w.get("change?branch=high")["op"]["label"], "Put on main");
}

#[test]
fn a_branch_that_needs_a_restack_can_be_restacked() {
    let w = World::new(false);
    w.theirs();
    let page = w.get("change?branch=high");
    assert_eq!(page["op"]["op"], "restack");
    let plan = w.get("plan?branch=high&op=restack");
    assert_eq!(plan["blocked"], Value::Null);
    assert_eq!(plan["steps"][0], "Rebase high onto origin/low", "{plan}");
    assert!(plan.to_string().contains("high gets 1 commit from origin/low: Theirs"), "{plan}");
    let r = w.post("act", json!({ "branch": "high", "op": "restack", "fingerprint": plan["fingerprint"] }));
    assert_eq!(r.status, 200, "{}", r.body);
    let its = |b: &str| sh(&w.work, &["rev-parse", b]);
    assert_eq!(
        (its("high~1"), its("low")),
        (its("origin/low"), its("origin/low~1")),
        "low stays as it is here"
    );
    assert_ne!(w.get("change?branch=high")["op"]["op"], "restack");
}

/// Somebody took the newest commit of `low` off on origin. The plan says it comes back, and one that was read before
/// that does not run.
#[test]
fn a_push_that_puts_something_back_says_so_on_the_phone() {
    let w = World::new(false);
    for n in ["more", "here"] {
        commit(&w.work, &format!("{n}.txt"), "x\n", n);
        if n == "more" {
            sh(&w.work, &["push", "-q", "origin", "low"]);
            w.forge.set_source_commit("low", &sh(&w.work, &["rev-parse", "low"]));
        }
    }
    let plan = || w.get("plan?branch=low&op=push");
    let act = |plan: &Value| {
        w.post("act", json!({ "branch": "low", "op": "push", "fingerprint": plan["fingerprint"] }))
    };
    let origin = w.work.parent().unwrap().join("origin.git");
    let before = plan();
    assert!(!before.to_string().contains("back on low"), "{before}");
    takes_off(&origin, "low");
    let was = sh(&origin, &["rev-parse", "low"]);
    assert_ne!(act(&before).status, 200);
    assert_eq!(sh(&origin, &["rev-parse", "low"]), was);

    let told = plan();
    let gone = sh(&w.work, &["rev-parse", "low~1"]);
    let says = format!("Puts {} \"more\" back on low, which lost it on origin", &gone[..12]);
    let notes = told["notes"].as_array().unwrap();
    assert!(notes.iter().any(|n| n["says"] == json!(says) && n["tone"] == json!("warn")), "{told}");
    let r = act(&told);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(sh(&origin, &["rev-parse", "low"]), sh(&w.work, &["rev-parse", "low"]));
}

/// `stacking-model.md` 26. The window and the command line kept it, and the phone deleted it.
#[test]
fn clean_up_on_the_phone_keeps_a_branch_that_a_teammates_goes_to() {
    let w = World::scene(Scene { which: "main", ..Scene::default() });
    let label = |w: &World| w.get("branches?x=1")["clean_up"]["label"].clone();
    assert_eq!(label(&w), "Clean up 2 finished branches");
    w.forge.open_as("bo", "bos", "done");
    assert_eq!(label(&w), "Clean up 1 finished branch");
    let plan = w.get("plan?branch=main&op=clean_up&head=");
    let steps = plan["steps"].to_string();
    assert!(steps.contains("elsewhere") && !steps.contains("done"), "{plan}");
}

/// Ann's `over` on her `under`, which the host has as one stack. Both are at the commit it says.
fn anns_stack(w: &World) -> String {
    let head = sh(&w.work, &["rev-parse", "elsewhere"]);
    for (n, (branch, into)) in [("under", "main"), ("over", "under")].into_iter().enumerate() {
        sh(&w.work, &["push", "-q", "origin", &format!("elsewhere:refs/heads/{branch}")]);
        w.forge.create_pr(&opens(branch, into)).unwrap();
        w.forge.set_author(branch, "Ann");
        w.forge.set_source_commit(branch, &head);
        w.forge
            .set_stack(branch, HostStack { number: 1, position: n as u32 + 1, size: 2, base: "main".into() });
    }
    head
}

/// GitHub lands its own stacks from the bottom up to the one that is merged, and the sheet says so.
#[test]
fn a_teammates_stack_lands_from_the_bottom() {
    let w = World::new(false);
    let head = anns_stack(&w);
    let plan = |id: u64, b: &str| w.get(&format!("plan?branch={b}&pr={id}&op=merge&head={head}"));
    assert_eq!(plan(2, "under")["blocked"], Value::Null);
    let over = plan(3, "over");
    assert!(over["blocked"].as_str().unwrap().contains("#2"), "{}", over["blocked"]);
}

/// A member of a host's stack lands on the stack's base, whatever branch it still points at: once
/// the one under it has merged, it merges there by itself.
#[test]
fn a_stack_member_whose_lower_one_merged_lands_on_the_stacks_base() {
    let w = World::on(ProviderKind::GitHub, false);
    w.forge.links_stacks();
    let head = anns_stack(&w);
    w.forge.set_state("under", PrState::Merged);
    let over = w.forge.pr("over");
    assert_eq!((over.destination_branch.as_str(), over.lands_on()), ("under", "main"));
    let plan = w.get(&format!("plan?branch=over&pr={}&op=merge&head={head}", over.id));
    assert_eq!(plan["blocked"], Value::Null, "{plan}");
    let r = w.post(
        "act",
        json!({ "branch": "over", "pr": over.id, "op": "merge", "fingerprint": plan["fingerprint"] }),
    );
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(w.forge.pr("over").state, PrState::Merged);
}

/// Declined work leaves the list of what is moving for Other branches, where it can be deleted, and
/// stays while something on it is open.
#[test]
fn what_was_declined_is_under_other_branches() {
    for alone in [true, false] {
        let w = World::new(false);
        if alone {
            murdock_core::stack::delete_branch(&unkept(&w.work), w.forge.as_ref(), "high").unwrap();
        }
        w.forge.set_state("low", PrState::Declined);
        let has = |rows: &Value| rows.as_array().unwrap().iter().any(|r| r["branch"] == "low");
        assert_eq!(has(&w.get("home?x=1")["mine"]), !alone);
        assert_eq!(has(&w.get("branches?x=1")["rows"]), alone);
    }
}

/// The stack's own words for what it did are turned into a receipt's. A line nobody knows any more shows here.
#[test]
fn a_merge_says_what_moved_in_a_receipts_words() {
    for above in [false, true] {
        let w = World::new(false);
        if above {
            sh(&w.work, &["push", "-q", "origin", "high"]);
            w.forge.create_pr(&CreatePr { title: "High".into(), ..opens("high", "low") }).unwrap();
            w.forge.set_source_commit("high", &sh(&w.work, &["rev-parse", "high"]));
        }
        let plan = w.get(&format!("plan?branch=low&op=merge&head={}", w.host_head()));
        assert_eq!(plan["merges"], json!({ "title": "Low", "from": "low", "into": "main" }));
        let r = w.post("act", json!({ "branch": "low", "op": "merge", "fingerprint": plan["fingerprint"] }));
        assert_eq!(r.status, 200, "{}", r.body);
        let did: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(did["title"], "Merged #1");
        let moved = "The checkout is on main now, as low is deleted";
        let said = match above {
            false => json!(["Merged #1", "Deleted low", "Restacked high", moved]),
            true => {
                json!(["Merged #1", "#2 now targets main", "Deleted low", "Restacked and pushed #2", moved])
            }
        };
        assert_eq!(did["lines"], said);
    }
}

#[test]
fn a_fold_is_told_by_its_pull_requests_and_no_commit() {
    let w = World::new(false);
    sh(&w.work, &["push", "-q", "origin", "high"]);
    let req = CreatePr { title: "High".into(), ..opens("high", "low") };
    w.forge.create_pr(&req).unwrap();
    w.forge.set_source_commit("high", &sh(&w.work, &["rev-parse", "high"]));
    sh(&w.work, &["checkout", "-q", "main"]);
    let plan = w.get("plan?branch=high&op=fold");
    let r = w.post("act", json!({ "branch": "high", "op": "fold", "fingerprint": plan["fingerprint"] }));
    assert_eq!(r.status, 200, "{}", r.body);
    let did: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(did["lines"], json!(["Folded #2 into #1 and pushed it", "Declined #2"]));
}

/// The host took the merge and has not made it. The phone is told so, and nothing is counted, deleted
/// or restacked on the strength of it.
#[test]
fn a_merge_the_host_took_and_has_not_made_is_not_told_as_merged() {
    let w = World::new(false);
    let plan = w.get(&format!("plan?branch=low&op=merge&head={}", w.host_head()));
    w.forge.refuse_next("merge", 1, "later never");
    let r = w.post("act", json!({ "branch": "low", "op": "merge", "fingerprint": plan["fingerprint"] }));
    let said: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!((r.status, &said["waits"]), (200, &json!(true)), "{}", r.body);
    assert!(r.body.contains("Asked just now, and") && r.body.contains("#1 may still merge."), "{}", r.body);
    assert!(!r.body.contains("Merged #1"), "{}", r.body);
    assert_eq!(w.forge.get_pr(1).unwrap().state, PrState::Open);
    assert_eq!(w.forge.calls("merge"), 1);
    assert_eq!(w.forge.writes().last().map(String::as_str), Some("merge"), "nothing is written after it");
    assert!(sh(&w.work, &["branch", "--list", "low"]).contains("low"), "the branch stays");
}

/// 19. A merge without an answer stands on the page until it is known, and only a press on "Ask again" asks again.
#[test]
fn a_merge_without_an_answer_is_asked_again_by_its_own_press_alone() {
    for of in ["branch=low", "branch=low&pr=1"] {
        for ends in ["asked again", "merged there", "pushed since"] {
            let w = World::new(false);
            let pr = if of.contains("pr=") { json!(1) } else { Value::Null };
            let plan = || w.get(&format!("plan?{of}&op=merge&head={}", w.host_head()));
            let press = |plan: &Value| {
                let print = &plan["fingerprint"];
                w.post("act", json!({ "branch": "low", "pr": pr, "op": "merge", "fingerprint": print }))
            };
            let offers = |page: &Value| {
                let more = page["more"].as_array().unwrap().iter().chain([&page["op"]]);
                more.filter(|o| o["op"] == "merge").map(|o| o["label"].clone()).collect::<Vec<_>>()
            };
            let fresh = plan();
            assert_eq!((&fresh["waits"], &fresh["confirm"] == "Ask again"), (&Value::Null, false));
            w.forge.refuse_next("merge", 1, "timeout");
            assert!(press(&fresh).body.contains("#1 may still merge."));

            // The page says it each time it is read, and a press on what was read before sends nothing.
            for _ in 0..2 {
                let page = w.get("change?pr=1");
                assert!(page["waits"].as_str().unwrap().contains("#1 may still merge."), "{page}");
                assert_eq!(offers(&page), ["Ask again"], "{page}");
            }
            assert_eq!((press(&fresh).status, w.forge.calls("merge")), (409, 1));

            let again = plan();
            assert!(again["waits"].is_string() && again["confirm"] == "Ask again", "{again}");
            match ends {
                "asked again" => {
                    let r = press(&again);
                    assert!(r.status == 200 && r.body.contains("Merged #1"), "{}", r.body);
                    assert_eq!((r.body.contains("may still"), w.forge.calls("merge")), (false, 2));
                }
                "merged there" => {
                    w.forge.merge(1, &MergeRequest::default()).unwrap();
                    assert_eq!((press(&again).status, w.forge.calls("merge")), (409, 2));
                }
                _ => {
                    w.theirs();
                    assert_eq!((press(&again).status, w.forge.calls("merge")), (409, 1));
                }
            }
            let page = w.get("change?pr=1");
            assert_eq!(page["waits"], Value::Null, "{ends}: {page}");
            assert!(!offers(&page).contains(&json!("Ask again")), "{ends}: {page}");
        }
    }
}

/// 19 with no checkout, where nothing can be noted beside the undo records.
#[test]
fn a_merge_without_an_answer_or_a_checkout_is_not_sent_twice() {
    let w = World::without_a_checkout();
    let plan = || w.get(&format!("plan?branch=low&pr=1&op=merge&head={}", w.host_head()));
    let press = |plan: &Value| {
        w.post("act", json!({ "branch": "low", "pr": 1, "op": "merge", "fingerprint": plan["fingerprint"] }))
    };
    let fresh = plan();
    w.forge.refuse_next("merge", 1, "timeout");
    assert!(press(&fresh).body.contains("#1 may still merge."));
    assert_eq!((press(&fresh).status, w.forge.calls("merge")), (409, 1));
    let again = plan();
    assert!(again["waits"].is_string() && again["confirm"] == "Ask again", "{again}");
    assert!(press(&again).body.contains("Merged #1"));
    assert_eq!(w.forge.calls("merge"), 2);
}

/// The page of a pull request that would take another along says what waits of either.
#[test]
fn a_page_says_which_merge_below_it_waits() {
    let w = World::scene(Scene { up: true, ..LOW });
    let plan = w.get(&format!("plan?branch=low&op=merge&head={}", w.host_head()));
    w.forge.refuse_next("merge", 1, "timeout");
    w.post("act", json!({ "branch": "low", "op": "merge", "fingerprint": plan["fingerprint"] }));
    let page = w.get("change?pr=2");
    assert!(page["waits"].as_str().is_some_and(|w| w.contains("#1 may still merge.")), "{page}");
}

/// Neither a way over the rules nor a merge left to the host stands in for "Ask again".
#[test]
fn a_merge_that_waits_is_asked_for_in_no_other_way() {
    let asked = |kind, rules: &str| {
        let w = World::on(kind, false);
        w.forge.require(rules);
        let plan = || w.get(&format!("plan?branch=low&op=merge&head={}", w.host_head()));
        w.forge.refuse_next("merge", 1, "timeout");
        let print = &plan()["fingerprint"];
        let r = w.post("act", json!({ "branch": "low", "op": "merge", "fingerprint": print }));
        assert!(r.body.contains("#1 may still merge."), "{}", r.body);
        w.forge.require(if kind == ProviderKind::GitLab { "builds" } else { rules });
        w.forge.set_builds(1, vec![test_build(BuildState::Running)]);
        plan()
    };
    let over = asked(ProviderKind::Bitbucket, "approvals=1;bypass");
    assert_eq!((&over["confirm"], &over["blocked"]), (&json!("Ask again"), &Value::Null), "{over}");
    let left = asked(ProviderKind::GitLab, "approvals=0");
    assert!(left["blocked"].as_str().is_some_and(|b| b.contains("#1 may still merge.")), "{left}");
}

/// What was lost before the merge was asked for is no merge that may have gone.
#[test]
fn a_merge_that_was_never_sent_is_not_said_to_have_gone() {
    for nth in 1..=8 {
        never_sent(nth);
    }
}

/// The `nth` read of the pull request is lost.
fn never_sent(nth: usize) {
    let w = World::new(false);
    let plan = w.get(&format!("plan?branch=low&op=merge&head={}", w.host_head()));
    w.forge.refuse_next("get_pr", nth, "timeout");
    let r = w.post("act", json!({ "branch": "low", "op": "merge", "fingerprint": plan["fingerprint"] }));
    if w.forge.calls("merge") > 0 {
        return;
    }
    assert!(
        r.status != 200 && r.body.contains("it was not sent") && !r.body.contains("unsure"),
        "{}",
        r.body
    );
    assert_eq!(w.get("change?pr=1")["waits"], Value::Null);
}

/// What a merge is of and which tasks it moves is what was read: a new title is a new plan.
#[test]
fn a_merge_moves_no_task_that_was_not_shown() {
    let w = World::new(false);
    let head = w.host_head();
    let plan = w.get(&format!("plan?branch=low&op=merge&head={head}"));
    w.forge.update_pr_text(1, None, Some("Finishes KAN-1")).unwrap();
    let act = |plan: &Value, to: &Value| {
        w.post(
            "act",
            json!({ "branch": "low", "op": "merge", "fingerprint": plan["fingerprint"], "move_to": to }),
        )
    };
    let r = act(&plan, &json!("Done"));
    assert_eq!((r.status, w.forge.merges().len()), (409, 0), "{}", r.body);
    let plan = w.get(&format!("plan?branch=low&op=merge&head={head}"));
    assert_eq!(plan["moves"]["keys"], json!(["KAN-1"]));
    let r = act(&plan, &plan["moves"]["to"][0]);
    assert_eq!(r.status, 200, "{}", r.body);
}

#[test]
fn a_merge_is_offered_exactly_when_the_branch_takes_it() {
    for (rules, approved, blocked, confirm) in [
        ("approvals=1", false, json!("Needs 1 approval, has 0"), None),
        ("approvals=1", true, json!(null), None),
        ("approvals=1;bypass", false, json!(null), Some("Merge over the rules")),
        ("approvals=1;bypass", true, json!(null), None),
    ] {
        let w = World::new(false);
        w.forge.require(&format!("{rules};ways=rebase"));
        if approved {
            w.forge.approve(1, "abc").unwrap();
        }
        let head = w.get("change?pr=1")["head"].as_str().unwrap().to_string();
        let plan = w.get(&format!("plan?branch=low&op=merge&head={head}"));
        assert_eq!(plan["blocked"], blocked, "{rules} {approved}");
        assert_eq!(plan["confirm"] == "Merge over the rules", confirm.is_some(), "{plan}");
        assert_eq!(w.get("change?pr=1")["gates"].as_array().unwrap().is_empty(), approved);
        let r = w.post("act", json!({ "branch": "low", "op": "merge", "fingerprint": plan["fingerprint"] }));
        // The branch takes a rebase alone, whatever the repository allows elsewhere.
        match blocked.is_null() {
            true => assert_eq!(w.forge.merges(), [(1, MergeStrategy::Rebase)], "{}", r.body),
            false => assert!(r.status == 409 && w.forge.merges().is_empty(), "{}", r.body),
        }
    }
}

/// An earlier commit was built and the newest was not: no merge, and three minutes on only by a press of
/// "Merge anyway". The same words as the window and the command line.
#[test]
fn a_newest_commit_without_a_build_stops_a_merge_and_later_asks_for_a_yes() {
    let w = World::new(false);
    w.forge.require("");
    w.forge.set_builds(1, vec![test_build(BuildState::Passed)]);
    w.forge.newest_has_no_build(1, true);
    let plan = || {
        let head = w.get("change?pr=1")["head"].as_str().unwrap().to_string();
        w.get(&format!("plan?branch=low&op=merge&head={head}"))
    };
    let act = |plan: &Value| {
        w.post("act", json!({ "branch": "low", "op": "merge", "fingerprint": plan["fingerprint"] }))
    };
    let said = plan();
    assert_eq!(said["blocked"], "No build yet for the newest commit");
    let page = w.get("change?pr=1");
    assert_eq!(page["gates"], json!([{ "says": said["blocked"], "tone": "warn" }]), "the page says it too");
    assert_eq!(page["builds"], json!([]), "none of the commit before");
    assert_ne!(said["confirm"], "Merge anyway");
    assert_eq!((act(&said).status, w.forge.merges().len()), (409, 0));

    support::pushed_ago(&w.work, "low", 4);
    let said = plan();
    assert_eq!((&said["blocked"], &said["confirm"]), (&Value::Null, &json!("Merge anyway")), "{said}");
    assert!(said["notes"].to_string().contains("3 minutes after the push"), "{said}");
    assert_eq!((act(&said).status, w.forge.merges().len()), (200, 1));
}

#[test]
fn a_merge_takes_what_sits_on_it_along() {
    for met in [true, false] {
        let w = World::new(false);
        let git = unkept(&w.work);
        sh(&w.work, &["push", "-q", "origin", "high"]);
        w.forge.moves_refs(Path::new(&sh(&w.work, &["remote", "get-url", "origin"])));
        w.forge.create_pr(&CreatePr { title: "High".into(), ..opens("high", "low") }).unwrap();
        if !met {
            sh(&w.work, &["update-ref", "-d", "refs/murdock/data"]);
        }
        let plan = w.get(&format!("plan?branch=low&op=merge&head={}", w.host_head()));
        assert!(plan["steps"].to_string().contains("Restack and push #2"), "{plan}");
        let r = w.post("act", json!({ "branch": "low", "op": "merge", "fingerprint": plan["fingerprint"] }));
        assert_eq!(r.status, 200, "{}", r.body);
        assert!(!git.branch_exists("low"), "met {met}: {}", r.body);
        assert_eq!(sh(&w.work, &["rev-list", "--count", "main..high"]), "1", "met {met}: {}", r.body);
        assert!(git.is_ancestor("main", "high"), "met {met}: {}", r.body);
    }
}

proptest! {
    #![proptest_config(cases())]

    #[test]
    fn somebody_elses_merges_by_its_number_and_moves_nothing_of_mine(
        same_name: bool, fork: bool, pushed_meanwhile: bool, draft: bool, clash: bool, built_on: bool,
        here_meanwhile: bool,
    ) {
        let w = World::new(false);
        let origin = sh(&w.work, &["remote", "get-url", "origin"]);
        let guest = w.work.parent().unwrap().join("guest");
        sh(&w.work, &["clone", "-q", &origin, guest.to_str().unwrap()]);
        sh(&guest, &["checkout", "-qb", "guest"]);
        commit(&guest, "guest.txt", "x\n", "Guest");
        if clash {
            commit(&guest, "trunk.txt", "theirs\n", "Where trunk writes too");
            w.happens(Meanwhile::TrunkMoves);
        }
        sh(&guest, &["push", "-q", "origin", "guest"]);
        w.forge.moves_refs(Path::new(&origin));
        w.forge
            .create_pr(&CreatePr {
                source_branch: "guest".into(),
                destination_branch: "main".into(),
                title: "Guest".into(),
                description: String::new(),
                draft,
                stays: false,
            })
            .unwrap();
        w.forge.set_author("guest", "Ann");
        // Something else goes into it, which would lose where it goes.
        if built_on {
            w.forge
                .create_pr(&CreatePr { title: "On it".into(), ..opens("on-guest", "guest") })
                .unwrap();
            w.forge.set_author("on-guest", "Ann");
        }
        let stays = fork || built_on;
        w.forge.set_source_commit("guest", &sh(&guest, &["rev-parse", "guest"]));
        if fork {
            let theirs = guest.with_file_name("theirs.git");
            sh(&guest, &["clone", "-q", "--bare", ".", theirs.to_str().unwrap()]);
            w.forge.set_source_url("guest", theirs.to_str().unwrap());
        }
        if same_name {
            sh(&w.work, &["checkout", "-qb", "guest", "main"]);
            commit(&w.work, "mine.txt", "mine\n", "Mine, with a name Ann also had");
            if fork {
                stack::track(&unkept(&w.work), "guest", "main").unwrap();
            }
            sh(&w.work, &["checkout", "-q", "low"]);
        }
        let mine = || sh(&w.work, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads/low", "refs/heads/high", "refs/heads/guest"]);
        let (before, on_origin) = (mine(), |b: &str| sh(&guest, &["ls-remote", "origin", &format!("refs/heads/{b}")]));
        let (trunk, page) = (on_origin("main"), w.get("change?pr=2"));
        prop_assert_eq!(&page["op"], &Value::Null, "its next step is not mine to take");
        prop_assert_eq!(page["says"] == "conflicts with main", clash, "{}", page["says"]);
        let resolve = page["gates"].as_array().unwrap().iter().any(|g| g["says"].as_str().unwrap().contains("conflicts"));
        prop_assert_eq!(resolve, clash, "{}", page["gates"]);
        let offered = page["more"].as_array().unwrap().iter().any(|b| b["op"] == "merge");
        prop_assert_eq!(offered, !draft, "{}", page["more"]);

        let ask = format!("plan?branch=guest&pr=2&op=merge&head={}", page["head"].as_str().unwrap());
        let plan = w.get(&ask);
        prop_assert_eq!(plan["blocked"] != Value::Null, draft || clash, "{}", plan["blocked"]);
        prop_assert_eq!(plan["steps"].to_string().contains("Delete guest"), !stays, "{}", plan["steps"]);
        if pushed_meanwhile {
            commit(&guest, "guest.txt", "y\n", "More from the guest");
            sh(&guest, &["push", "-q", "origin", "guest"]);
            w.forge.set_source_commit("guest", &sh(&guest, &["rev-parse", "guest"]));
            prop_assert_eq!(w.ask("GET", format!("/v1/{ask}&repo={}", w.repo), vec![]).status, 409);
        }
        // One made here on it since it was shown would not be in it. A stranger's is none of mine.
        let left_out = here_meanwhile && same_name && !fork;
        let mut before = before;
        if here_meanwhile && same_name {
            sh(&w.work, &["checkout", "-q", "guest"]);
            commit(&w.work, "more.txt", "more\n", "More, made here");
            sh(&w.work, &["checkout", "-q", "low"]);
            before = mine();
        }
        let r = w.post("act", json!({ "branch": "guest", "pr": 2, "op": "merge", "fingerprint": plan["fingerprint"] }));
        prop_assert_eq!(r.status == 200, !draft && !pushed_meanwhile && !clash && !left_out, "{}", r.body);
        prop_assert_eq!(mine(), before, "a branch of mine moved");
        let landed = r.status == 200;
        prop_assert_eq!(w.forge.merges().len(), usize::from(landed));
        prop_assert_eq!(on_origin("main") != trunk, landed);
        prop_assert_eq!(on_origin("guest").is_empty(), landed && !stays);
        if landed {
            let did: Value = serde_json::from_str(&r.body).unwrap();
            prop_assert_eq!(&did["stopped"], &Value::Null, "{}", did);
            prop_assert_eq!(&did["gone"], false);
        }
    }
}

/// One way somebody's description can name a file of this machine, and whether it is theirs to show.
#[derive(Debug, Clone, Copy)]
enum Named {
    Stored,
    /// Stored, and shown by another branch alone.
    ElsewhereOnly,
    Outside,
    ClimbsOut,
    /// A store's name at another place.
    SameNameOutside,
    NoPicture,
    Gone,
}

proptest! {
    #![proptest_config(cases())]
    #[test]
    fn only_what_the_change_shows_is_handed_over(
        all in prop::collection::vec(prop::sample::select(&[
            Named::Stored, Named::ElsewhereOnly, Named::Outside, Named::ClimbsOut,
            Named::SameNameOutside, Named::NoPicture, Named::Gone,
        ][..]), 1..6),
    ) {
        let w = World::new(false);
        let git = unkept(&w.work);
        let store = murdock_core::review::attachments::Store::new(git.git_common_dir());
        let out = w._tmp.path().join("private");
        std::fs::create_dir_all(&out).unwrap();
        let ingest = |bytes: &[u8]| {
            let src = out.join("made.png");
            std::fs::write(&src, bytes).unwrap();
            store.path(&store.ingest(&src).unwrap()).unwrap()
        };
        let mut hrefs = Vec::new();
        for (n, named) in all.iter().enumerate() {
            let n = n as u8;
            let file = match named {
                Named::Stored => ingest(&png(n)),
                Named::ElsewhereOnly => {
                    let src = out.join("other.png");
                    std::fs::write(&src, png(100 + n)).unwrap();
                    murdock_core::review::kept_files::add(&git, "high", &src, None, false).unwrap();
                    continue;
                }
                Named::Outside => {
                    let f = out.join(format!("{n}.png"));
                    std::fs::write(&f, png(n)).unwrap();
                    f
                }
                Named::ClimbsOut => {
                    std::fs::write(out.join("up.png"), png(n)).unwrap();
                    store.dir().join("../../../../private/up.png")
                }
                Named::SameNameOutside => {
                    let inside = ingest(&png(n));
                    let f = out.join(inside.file_name().unwrap());
                    std::fs::write(&f, png(n)).unwrap();
                    f
                }
                Named::NoPicture => ingest(format!("password {n}").as_bytes()),
                Named::Gone => store.dir().join(format!("{}.png", "ab".repeat(32))),
            };
            hrefs.push((format!("file://{}", file.display()), matches!(named, Named::Stored), n));
        }
        let text: String = hrefs.iter().map(|(h, ..)| format!("![x]({h})\n\n")).collect();
        w.forge.update_pr_text(1, None, Some(&text)).unwrap();
        let offered = w.get("change?pr=1")["pictures"].clone();
        let offered = offered.as_array().unwrap();
        for (href, theirs, n) in &hrefs {
            let row = offered.iter().find(|r| r["href"] == json!(href));
            prop_assert_eq!(row.is_some(), *theirs, "{}", href);
            let Some(row) = row else { continue };
            let key = row["key"].as_str().unwrap();
            let r = w.ask("GET", format!("/v1/picture?repo={}&pr=1&key={key}", w.repo), vec![]);
            let sent = std::fs::read(r.file.unwrap().path).unwrap();
            prop_assert_eq!(sent, png(*n));
        }
        // What another branch keeps is not this one's, whatever it is asked by.
        for a in w.get("change?branch=high")["kept_files"].as_array().unwrap() {
            let key = a["key"].as_str().unwrap();
            let r = w.ask("GET", format!("/v1/picture?repo={}&pr=1&key={key}", w.repo), vec![]);
            prop_assert_eq!(r.status, 404);
        }
    }
}

#[test]
fn the_line_check_sees_a_line_off_by_one() {
    let w = World::new(false);
    let head = w.host_head();
    assert_eq!(line_of(&w.work, &head, 9), "low one");
    assert_ne!(line_of(&w.work, &head, 10), "low one");
}

/// Settings that do not read leave no repository open, which is not the same as having none.
#[test]
fn settings_that_do_not_read_are_said() {
    struct Broken;
    impl Owner for Broken {
        fn repositories(&self) -> Vec<Owned> {
            Vec::new()
        }
        fn unopened(&self) -> Option<String> {
            Some("the settings do not read: line 3".into())
        }
    }
    let mut w = World::new(false);
    let machine = w._tmp.path().join("machine");
    w.daemon = Daemon::new(machine, Box::new(Broken));
    for path in ["/v1/home".into(), "/v1/find?q=low".into(), format!("/v1/change?repo={}&pr=1", w.repo)] {
        let r = w.ask("GET", path, vec![]);
        assert_eq!(r.status, 500);
        assert!(r.body.contains("line 3"), "{}", r.body);
    }
}

/// A row says how its branch stands, in the list and in its stack.
#[test]
fn a_row_says_how_its_branch_stands() {
    let says = |w: &World| {
        let of = |rows: &Value| -> Vec<(String, String)> {
            let word = |r: &Value, key: &str| r[key].as_str().unwrap().to_string();
            let mut all: Vec<_> =
                rows.as_array().unwrap().iter().map(|r| (word(r, "branch"), word(r, "says"))).collect();
            all.sort();
            all
        };
        let listed = of(&w.home_heard()["mine"]);
        assert_eq!(
            of(&w.get("change?branch=low")["stack"]),
            listed,
            "a change's page and the list say the same"
        );
        listed.into_iter().map(|(_, says)| says).collect::<Vec<_>>()
    };
    let w = World::new(false);
    assert_eq!(says(&w), ["local · 1 commit", "open · waiting for review"]);
    w.happens(Meanwhile::Commits);
    assert_eq!(says(&w), ["needs restack", "1 commit not pushed"]);
    let w = World::new(false);
    w.theirs();
    assert_eq!(says(&w), ["needs restack", "1 commit behind origin"]);
}

/// A host that is slow does not hold up the lists: they answer with what it said last, and say so.
#[test]
fn a_slow_host_holds_up_no_list() {
    let w = World::new(false);
    let first = w.home_heard();
    assert_eq!(first["mine"].as_array().unwrap().len(), 2);
    let held = w.forge.hold_next("list_open_prs");
    let slow = w.get("home?x=1");
    held.came();
    assert_eq!(slow["repos"][0]["late"], true);
    assert_eq!(slow["mine"], first["mine"]);
    // Asked again while it is out, it is not asked twice, and what it says in the end is shown.
    let asked = w.forge.calls("list_open_prs");
    assert_eq!(w.get("home?x=1")["repos"][0]["late"], true);
    assert_eq!(w.forge.calls("list_open_prs"), asked);
    drop(held);
    assert_eq!(w.home_heard()["mine"], first["mine"]);
}

/// A host that fails empties no list: the rows stay, what is wrong is said, and the next answer clears it.
#[test]
fn a_host_that_fails_empties_no_list() {
    let w = World::new(false);
    let home = || w.get("home?x=1");
    let first = w.home_heard();
    assert_eq!(first["mine"].as_array().unwrap().len(), 2);
    // The second is of the same answer: the host spoke once, and not when asked about my branches.
    for (nth, list) in [(1, "mine"), (1, "review"), (2, "mine")] {
        w.forge.refuse_next("list_open_prs", nth, "503 try later");
        let failed = home();
        assert_eq!(failed[list], first[list]);
        let repo = &failed["repos"][0];
        let problem = repo["problem"].as_str().unwrap();
        assert!(!problem.is_empty() && !problem.contains("The list is"), "its age is told apart: {problem}");
        assert!(repo["read"].is_string(), "{repo}");
    }
    let after = home();
    assert_eq!((&after["mine"], &after["repos"][0]["problem"]), (&first["mine"], &Value::Null));
}

/// Nor does a start of the daemon while the host fails: what was read before is there, as old as it is. Where
/// nothing was ever read, that is said.
#[test]
fn a_start_with_an_expired_token_empties_no_list() {
    for heard in [true, false] {
        let mut w = World::new(false);
        w.forge.open_as("Carla", "hers", "main");
        let first = heard.then(|| w.home_heard());
        let refuse = |w: &World| (1..40).for_each(|n| w.forge.refuse_next("list_open_prs", n, "401 expired"));
        refuse(&w);
        w.restarts();
        let home = w.home_heard();
        let repo = &home["repos"][0];
        assert!(repo["problem"].as_str().unwrap().contains("expired"), "{repo}");
        assert_eq!(repo["read"].is_string(), heard, "{repo}");
        if let Some(first) = first {
            assert_eq!(repo["read"], first["repos"][0]["read"]);
            assert_eq!((&home["mine"], &home["review"]), (&first["mine"], &first["review"]));
            assert_eq!(home["review"].as_array().unwrap().len(), 1);
        }
    }
}

/// The same from a start where the host never said all of it at once.
#[test]
fn a_host_that_half_fails_first_empties_no_list() {
    let w = World::new(false);
    w.forge.set_author("low", "Carla");
    w.forge.refuse_next("list_open_prs", 2, "503 try later");
    let half = w.get("home?x=1");
    assert_eq!(half["review"].as_array().unwrap().len(), 1, "{half}");
    w.forge.refuse_next("list_open_prs", 1, "503 try later");
    assert_eq!(w.get("home?x=1")["review"], half["review"]);
}

/// An answer waits for its words: one that is refused has said nothing, one whose words stop halfway is
/// not given, and one that is pressed again says nothing twice.
#[test]
fn the_words_of_an_answer_go_with_it() {
    let w = World::new(false);
    let page = w.get("change?pr=1");
    let held = json!({ "pr": 1, "body": "Held", "at": null, "parent": null, "rev": null });
    assert_eq!(w.post("review/add", held).status, 200);
    let answer = |head: &Value, held: u64| {
        w.post(
            "verdict",
            json!({ "pr": 1, "verdict": "changes_requested", "head": head, "body": "Why", "held": held }),
        )
    };
    let said = || w.forge.comments(1).unwrap().into_iter().map(|c| c.body).collect::<Vec<_>>();
    let mine = || w.forge.pr("low").reviewers.iter().any(|r| r.is_me && r.changes_requested);
    assert_eq!(answer(&page["head"], 2).status, 400);
    w.theirs();
    assert_eq!(answer(&page["head"], 1).status, 409);
    assert!(said().is_empty() && !mine());
    let read = &w.get("change?pr=1")["head"];
    w.forge.refuse_next("comment", 2, "503 try later");
    let r = answer(read, 1);
    let heard: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(
        (
            r.status,
            heard["held_left"].is_null(),
            heard["body_left"].is_string(),
            heard["verdict_left"].as_str().is_some_and(|w| !w.contains("not sent"))
        ),
        (200, true, true, true),
        "{heard}"
    );
    assert!(!mine());
    assert_eq!(said(), ["Held"]);
    let heard: Value = serde_json::from_str(&answer(read, 0).body).unwrap();
    assert!(heard["verdict_left"].is_null() && mine(), "{heard}");
    assert_eq!(said(), ["Held", "Why"]);
}

#[test]
fn a_comment_nobody_can_tell_of_is_said_so() {
    for (how, look, unsure) in
        [("503 later", true, true), ("503 later", false, true), ("403 no", true, false)]
    {
        let w = World::new(false);
        w.forge.refuse_next("comment", 1, how);
        if !look {
            w.forge.refuse_next("comments", 2, "503 later");
        }
        let r = w.post("comment", json!({ "pr": 1, "body": "Why?" }));
        let said: Value = serde_json::from_str(&r.body).unwrap();
        assert_ne!(r.status, 200);
        assert_eq!(said["unsure"] == json!(true), unsure, "{how}: {said}");
    }
}

/// A pasted link finds the pull request it is about and no other, or says why it finds none.
#[test]
fn a_pasted_link_finds_its_own_pull_request() {
    let w = World::new(false);
    let find = |link: &str| w.get(&format!("find?q={}", link.replace(':', "%3A").replace('/', "%2F")));
    let high = w.forge.create_pr(&CreatePr { title: "High".into(), ..opens("high", "low") });
    for pr in [1, high.unwrap().id] {
        for rest in ["", "/overview", "/diff?at=1#x"] {
            let found =
                find(&format!("https://bitbucket.org/acme/api/pull-requests/{pr}{rest}").replace('#', "%23"));
            let rows = found["rows"].as_array().unwrap();
            assert_eq!(rows.len(), 1, "{pr}{rest}: {found}");
            assert_eq!(rows[0]["pr"], pr);
        }
    }
    assert!(find("https://bitbucket.org/acme/api/pull-requests/99")["repos"][0]["problem"].is_string());
    for elsewhere in ["https://github.com/nobody/nothing/pull/1", "https://bitbucket.org/a/b/pull-requests/1"]
    {
        let found = find(elsewhere);
        assert_eq!(found["rows"], json!([]));
        assert!(found["repos"][0]["problem"].as_str().unwrap().contains("not added"), "{found}");
    }
}

/// What was just answered or merged is never offered again, however long the host takes to say so.
#[test]
fn a_slow_host_does_not_bring_back_what_was_answered() {
    let w = World::uncached();
    let of = |home: &Value, list: &str, pr: u64| {
        home[list].as_array().unwrap().iter().find(|r| r["pr"] == pr).cloned()
    };
    let theirs = CreatePr { title: "Theirs".into(), ..opens("theirs", "main") };
    sh(&w.work, &["push", "-q", "origin", "high:theirs"]);
    let pr = w.forge.create_pr(&theirs).unwrap();
    w.forge.set_author("theirs", "Carla");
    assert_eq!(of(&w.home_heard(), "review", pr.id).unwrap()["verdict"], Value::Null);
    // Asked before the answer, and told after it.
    let held = w.forge.hold_next("list_open_prs");
    w.get("home?x=1");
    held.came();
    let said = w.post(
        "verdict",
        json!({ "pr": pr.id, "verdict": "approved", "head": w.get(&format!("change?pr={}", pr.id))["head"] }),
    );
    assert_eq!(said.status, 200, "{}", said.body);
    let slow = of(&w.get("home?x=1"), "review", pr.id).unwrap();
    assert_eq!((&slow["verdict"], &slow["waiting"]), (&json!("approved"), &json!(false)));
    let low = w.forge.pr("low");
    let head = w.get("change?pr=1")["head"].as_str().unwrap().to_string();
    let plan = w.get(&format!("plan?branch=low&op=merge&head={head}"));
    let said = w.post("act", json!({ "branch": "low", "op": "merge", "fingerprint": plan["fingerprint"] }));
    assert_eq!(said.status, 200, "{}", said.body);
    let stands = |home: &Value| {
        assert_eq!(of(home, "review", pr.id).unwrap()["verdict"], "approved");
        assert_eq!(of(home, "mine", low.id), None);
    };
    stands(&w.get("home?x=1"));
    drop(held);
    stands(&w.get("home?x=1"));
    stands(&w.home_heard());
}

/// The start of a picture of 9 by 7, each `n` another file.
fn png(n: u8) -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13];
    b.extend(b"IHDR");
    b.extend([0, 0, 0, 9, 0, 0, 0, 7, 8, 2, 0, 0, 0, n]);
    b
}

/// Whatever a phone sends as a picture: it is kept byte for byte or refused, under a name that
/// stays in the store, once however often it is sent, and it goes again by what the list calls it.
#[test]
fn a_picture_from_the_phone_is_kept_whole_or_refused() {
    use base64::Engine as _;
    let w = World::new(false);
    let code = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let listed = |which: &str| w.get(which)["kept_files"].as_array().unwrap().clone();
    let names = ["a.png", "../../etc/passwd", "", "....", "IMG 1.HEIC", "x\0y/z.svg", "é.jpg"];
    for (n, name) in names.iter().enumerate() {
        let n = n as u8 + 40;
        let body = json!({ "pr": 1, "branch": null, "name": name, "data": code(&png(n)), "caption": format!("c{n}"), "describe": false });
        let r = w.post("artifact/add", body.clone());
        assert_eq!(r.status, 200, "{name:?}: {}", r.body);
        let row = listed("change?pr=1").into_iter().find(|a| a["title"] == json!(format!("c{n}"))).unwrap();
        let key = row["key"].as_str().unwrap();
        let sent = w.ask("GET", format!("/v1/picture?repo={}&pr=1&key={key}", w.repo), vec![]);
        assert_eq!(std::fs::read(sent.file.unwrap().path).unwrap(), png(n), "{name:?}");
        // What one change keeps, another neither lists nor lets go.
        assert_ne!(
            w.post("artifact/remove", json!({ "pr": null, "branch": "high", "file": key })).status,
            200
        );
        let before = listed("change?pr=1").len();
        assert_eq!(w.post("artifact/remove", json!({ "pr": 1, "branch": null, "file": key })).status, 200);
        assert_eq!(listed("change?pr=1").len(), before - 1);
    }
    let before = listed("change?pr=1");
    for bad in [code(b"#!/bin/sh"), code(&png(1)[..12]), code(b""), "not base64!".into()] {
        let r = w.post("artifact/add", json!({ "pr": 1, "branch": null, "name": "a.png", "data": bad, "caption": null, "describe": false }));
        assert_ne!(r.status, 200, "{}", r.body);
    }
    assert_eq!(listed("change?pr=1"), before);

    // In the description, once: an unheard press is sent again under the same key.
    let body = serde_json::to_vec(&json!({ "key": "same", "repo": w.repo, "pr": 1, "branch": null, "name": "a.png", "data": code(&png(60)), "caption": "Once", "describe": true })).unwrap();
    for _ in 0..3 {
        let r = w.ask("POST", "/v1/artifact/add".into(), body.clone());
        assert_eq!(r.status, 200, "{}", r.body);
    }
    // Its caption is both the picture's words and, as the host shows it, its caption: one picture.
    assert_eq!(w.forge.pr("low").description.matches("data-caption='Once'").count(), 1);
    assert_eq!(w.forge.pr("low").description.matches("![").count(), 1, "one picture");
    assert_eq!(listed("change?pr=1").iter().filter(|a| a["title"] == json!("Once")).count(), 1);
}

/// A teammate's `guest`, which is not here, with a pull request whose earlier commit passed.
fn a_guest(w: &World, message: &str) -> (u64, String) {
    let there = w.work.parent().unwrap();
    let guest = there.join("guest");
    sh(there, &["clone", "-q", "origin.git", "guest"]);
    sh(&guest, &["checkout", "-qb", "guest", "origin/main"]);
    commit(&guest, "guest.txt", "x\n", message);
    sh(&guest, &["push", "-q", "origin", "guest"]);
    let head = sh(&guest, &["rev-parse", "guest"]);
    let id = w.forge.open_as("Carla", "guest", "main");
    w.forge.set_head(id, &head);
    w.forge.set_builds(id, vec![Build::new("test", BuildState::Passed)]);
    (id, head)
}

/// The builds of the newest commit, and what merged into its branch and from it, are asked at the same time.
#[test]
fn a_merge_plan_on_the_phone_asks_side_by_side() {
    let w = World::new(false);
    let (id, head) = a_guest(&w, "From the guest");
    let held = w.forge.hold_next("list_prs");
    std::thread::scope(|s| {
        let forge = w.forge.clone();
        murdock_core::work::spawn_scoped(s, "held", move || {
            held.came();
            // Once as the page is read, then the list and those of the commit.
            let till = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while forge.calls("builds") < 3 && std::time::Instant::now() < till {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let asked = forge.calls("builds");
            drop(held);
            assert_eq!(asked, 3, "the builds wait for what merged");
        });
        let plan = w.get(&format!("plan?branch=guest&pr={id}&op=merge&head={head}"));
        assert_eq!(plan["blocked"], Value::Null, "{plan}");
    });
    assert_eq!(w.forge.calls("list_prs"), 2, "and nothing twice");
}

/// The commit says itself that it is not to be built, which is read only once it is fetched.
#[test]
fn a_commit_that_is_not_here_yet_and_skips_ci_can_merge() {
    let w = World::new(false);
    let (id, head) = a_guest(&w, "From the guest [skip ci]");
    w.forge.newest_has_no_build(id, true);
    let plan = w.get(&format!("plan?branch=guest&pr={id}&op=merge&head={head}"));
    assert_eq!(plan["blocked"], Value::Null, "{plan}");
    assert_eq!(
        w.forge.calls("builds"),
        4,
        "those of the commit once, the list before it, by it and after it"
    );
}

/// Only the reviewed commit lands, once, and only after a green build. Scheduling never
/// performs the local cleanup of an immediate merge, even when a branch sits on this one.
#[test]
fn auto_merge_waits_for_the_reviewed_commit_and_can_be_cancelled() {
    for meanwhile in ["pass", "push", "cancel", "early", "bypass", "approval", "failure", "delete", "gone"] {
        let w = World::on(ProviderKind::GitLab, false);
        w.forge.require(match meanwhile {
            "bypass" => "builds;bypass",
            "approval" => "builds;approvals=1",
            _ => "builds",
        });
        let build = |state| w.forge.set_builds(1, vec![Build::new("test", state)]);
        build(BuildState::Running);
        if matches!(meanwhile, "delete" | "gone") {
            w.forge.moves_refs(&w.work.parent().unwrap().join("origin.git"));
        }
        let head = w.forge.get_pr(1).unwrap().source_commit.unwrap();
        let refs = w.refs();
        let plan = w.get(&format!("plan?branch=low&pr=1&op=merge&head={head}&how=squash"));
        if matches!(meanwhile, "bypass" | "approval") {
            assert_eq!(plan["schedules"], false);
            continue;
        }
        assert_eq!(plan["schedules"], true, "{plan}");
        assert!(plan["moves"].is_null());
        if meanwhile == "gone" {
            sh(&w.work, &["push", "-q", "origin", "--delete", "low"]);
        }
        if meanwhile == "early" {
            build(BuildState::Passed);
        }
        let r = w.post(
            "act",
            json!({"branch":"low", "pr":1, "op":"merge", "how":"squash",
            "message":"reviewed", "fingerprint":plan["fingerprint"]}),
        );
        if matches!(meanwhile, "early" | "gone") {
            assert_eq!(r.status, 409, "{}", r.body);
            assert!(w.forge.asked_to_wait().is_empty() && w.forge.merges().is_empty());
            continue;
        }
        assert_eq!(r.status, 200, "{}", r.body);
        assert!(w.forge.merges().is_empty());
        assert_eq!(w.refs(), refs);
        let page = w.get("change?pr=1");
        assert_eq!(page["auto_merge"], true);
        assert_ne!(page["op"]["op"], "merge");
        assert_eq!(page["cancel_auto_merge"]["op"], "cancel_auto_merge");
        match meanwhile {
            "push" => w.theirs(),
            "delete" => {
                sh(&w.work, &["push", "-q", "origin", "--delete", "low"]);
            }
            "cancel" => {
                let cancel = w.get("plan?branch=low&pr=1&op=cancel_auto_merge");
                let r = w.post(
                    "act",
                    json!({"branch":"low", "pr":1, "op":"cancel_auto_merge",
                    "fingerprint":cancel["fingerprint"]}),
                );
                assert_eq!(r.status, 200, "{}", r.body);
            }
            "failure" => {
                build(BuildState::Failed);
                assert_eq!(w.forge.get_pr(1).unwrap().state, PrState::Open);
            }
            _ => {}
        }
        build(BuildState::Passed);
        let lands = matches!(meanwhile, "pass" | "failure");
        assert_eq!(w.forge.get_pr(1).unwrap().state == PrState::Merged, lands);
        assert_eq!(w.forge.merge_heads(), if lands { vec![Some(head)] } else { vec![] });
        if lands {
            assert_eq!(w.forge.merge_words(), [Some("reviewed".into())]);
            assert_eq!(w.refs(), refs);
        }
    }
}

/// What can be another way about a pull request that waits for its builds and nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    NeedsApproval,
    MayBypass,
    /// The branch takes a rebase alone, or a squash too.
    Ways(&'static str),
    Passed,
    Failed,
    Draft,
    Pushed,
    Retargeted,
    Declined,
    /// Somebody set it on the host already.
    Set,
}

/// The law's own copy of what the host holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Waits(Vec<Turn>);

impl Waits {
    fn turn(&mut self, w: &World, t: Turn) {
        if self.0.contains(&t) {
            return;
        }
        self.0.push(t);
        let build = |state| w.forge.set_builds(1, vec![Build::new("test", state)]);
        match t {
            Turn::NeedsApproval | Turn::MayBypass | Turn::Ways(_) => w.forge.require(&self.rules()),
            Turn::Passed => build(BuildState::Passed),
            Turn::Failed => build(BuildState::Failed),
            Turn::Draft => w.forge.set_draft("low", true),
            Turn::Pushed => w.theirs(),
            Turn::Retargeted => w.forge.set_destination("low", "elsewhere"),
            Turn::Declined => w.forge.set_state("low", PrState::Declined),
            Turn::Set => {
                let head = Some(w.host_head());
                // Refused where it was declined first, which the law does not let through either.
                w.forge.schedule_merge(1, &MergeRequest { head, ..Default::default() }).ok();
            }
        }
    }

    fn rules(&self) -> String {
        let one = |t: &Turn| match t {
            Turn::NeedsApproval => "approvals=1;".into(),
            Turn::MayBypass => "bypass;".into(),
            Turn::Ways(w) => format!("ways={w};"),
            _ => String::new(),
        };
        format!("builds;{}", self.0.iter().map(one).collect::<String>())
    }

    fn ways(&self) -> &str {
        self.0
            .iter()
            .rev()
            .find_map(|t| if let Turn::Ways(w) = t { Some(*w) } else { None })
            .unwrap_or("squash")
    }

    /// A merge that was set still stands: the host drops it once the head or the branch it goes into moved.
    fn set(&self) -> bool {
        let moved = |t: &Turn| matches!(t, Turn::Pushed | Turn::Retargeted);
        self.0.iter().rposition(|t| *t == Turn::Set).is_some_and(|at| !self.0[at..].iter().any(moved))
    }

    /// The pull request waits for its builds and for nothing else, and takes a squash.
    fn agreed(&self) -> bool {
        let fine = |t: &Turn| matches!(t, Turn::Ways(_) | Turn::Pushed | Turn::Retargeted | Turn::Set);
        self.0.iter().all(fine) && !self.set() && self.ways().contains("squash")
    }
}

fn turns() -> impl Strategy<Value = Vec<Turn>> {
    let one = prop::sample::select(
        &[
            Turn::NeedsApproval,
            Turn::MayBypass,
            Turn::Ways("rebase"),
            Turn::Ways("squash,rebase"),
            Turn::Passed,
            Turn::Failed,
            Turn::Draft,
            Turn::Pushed,
            Turn::Retargeted,
            Turn::Declined,
            Turn::Set,
        ][..],
    );
    prop_oneof![2 => Just(vec![]), 3 => prop::collection::vec(one, 1..3)]
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: cases().cases.max(96), ..cases() })]

    #[test]
    fn a_merge_is_left_to_the_host_only_as_it_was_read(
        before in prop_oneof![Just(vec![]), turns()],
        meanwhile in turns(),
        theirs: bool,
    ) {
        let w = World::on(ProviderKind::GitLab, false);
        sh(&w.work, &["push", "-q", "origin", "elsewhere"]);
        if theirs {
            w.forge.set_author("low", "Carla");
        }
        w.forge.require("builds");
        w.forge.set_builds(1, vec![Build::new("test", BuildState::Running)]);
        let mut now = Waits::default();
        before.iter().for_each(|t| now.turn(&w, *t));
        let read = now.clone();
        let head = w.host_head();
        let asked = format!("/v1/plan?repo={}&branch=low&pr=1&op=merge&head={head}&how=squash", w.repo);
        let plan = w.ask("GET", asked, vec![]);
        let plan: Value = serde_json::from_str(&plan.body).unwrap();
        let offered = plan["schedules"] == true;
        prop_assert!(!offered || read.agreed(), "{plan}");
        // One of mine that moved on the host is first brought up to date here.
        let moved = |t: &Turn| matches!(t, Turn::Pushed | Turn::Retargeted);
        if read.agreed() && (theirs || !read.0.iter().any(moved)) {
            prop_assert!(offered, "{plan}");
        }

        meanwhile.iter().for_each(|t| now.turn(&w, *t));
        let already = w.forge.asked_to_wait().len();
        let r = w.post("act", json!({
            "branch": "low", "pr": 1, "op": "merge", "how": "squash", "message": "As read",
            "fingerprint": plan["fingerprint"].as_str().unwrap_or("none"),
        }));
        let sent = w.forge.asked_to_wait().split_off(already);
        let same = !now.0[read.0.len()..].iter().any(moved);
        if sent.is_empty() {
            prop_assert!(!offered || now != read, "agreed to and not sent: {}", r.body);
            prop_assert!(!offered || r.status == 409, "{}", r.body);
        } else {
            prop_assert!(offered && now.agreed() && same, "nobody agreed to {sent:?}");
            let (id, req) = &sent[0];
            prop_assert_eq!((sent.len(), *id, req.head.as_deref()), (1, 1, Some(&*head)));
            prop_assert_eq!((req.strategy, req.message.as_deref()), (MergeStrategy::Squash, Some("As read")));
            prop_assert!(!req.close_source_branch && r.status == 200, "{}", r.body);
        }
        // What was read as waiting is never merged now instead.
        prop_assert!(!offered || w.forge.calls("merge") == 0);
    }
}

#[test]
fn a_prefix_of_the_reviewed_commit_cannot_authorize_an_answer_or_merge() {
    let w = World::new(false);
    let head = w.host_head();
    for short in [&head[..1], &head[..head.len() - 1]] {
        let r = w.post("verdict", json!({"pr": 1, "verdict": "approved", "head": short}));
        assert_eq!(r.status, 409);
        let path = format!("/v1/plan?repo={}&branch=low&op=merge&head={short}", w.repo);
        assert_eq!(w.ask("GET", path, vec![]).status, 409);
    }
    assert_eq!(w.forge.calls("approve"), 0);
}

#[test]
fn phone_names_never_become_git_options() {
    use murdock_core::trace;
    let w = World::new(false);
    // Every route that takes a branch from a phone: named in what it asks, or in what it is sent with a
    // key. The contract is written from the daemon's own table, and a test holds the two together.
    let contract: Value = serde_json::from_str(include_str!("../../../testdata/contract/next.json")).unwrap();
    let takes = |route: &str, asks: &str| match contract["sends"][route].as_str() {
        Some(sent) => ["branch", "key"].iter().all(|k| contract["shapes"][sent].get(*k).is_some()),
        None => asks.split(' ').any(|a| a.trim_end_matches('?') == "branch"),
    };
    let asks = contract["asks"].as_object().unwrap();
    let routes: Vec<&String> =
        asks.iter().filter(|(r, a)| takes(r, a.as_str().unwrap())).map(|(r, _)| r).collect();
    assert!(["/v1/plan", "/v1/act", "/v1/artifact/add"].iter().all(|r| routes.iter().any(|x| x == r)));
    trace::watch_thread();
    for branch in ["--upload-pack=x", "-x", "-"] {
        let mut bad = Vec::new();
        for route in &routes {
            let r = match contract["sends"].get(route) {
                None => w.ask("GET", format!("{route}?repo={}&branch={branch}", w.repo), vec![]),
                Some(_) => w.post(route.trim_start_matches("/v1/"), json!({ "branch": branch })),
            };
            let git: Vec<_> = trace::thread_io().into_iter().filter(|s| s.starts_with("git ")).collect();
            // Its name is what it is refused for, not what else the route asks.
            if r.status != 400 || !r.body.contains("a branch needs a name") || !git.is_empty() {
                bad.push((route, r.status, r.body, git));
            }
        }
        assert!(bad.is_empty(), "{branch}: {bad:?}");
    }
}

#[test]
fn phone_names_share_a_turn() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Barrier, mpsc};
    use std::time::Duration;

    let (entered, turns) = mpsc::channel();
    let release = Arc::new(Barrier::new(2));
    let gate = release.clone();
    let first_turn = AtomicBool::new(true);
    let w = World::with_changes(ProviderKind::GitHub, false, move || {
        // The owner hears of the change while the write still holds its turn.
        let first = first_turn.swap(false, Ordering::SeqCst);
        entered.send(()).unwrap();
        if first {
            gate.wait();
        }
    });
    let qualified = format!("github:{}", w.repo);
    let daemon = &w.daemon;
    let token = &w.token;
    let write = |repo: &str| {
        daemon.handle(&Request {
            method: "POST".into(),
            path: "/v1/comment".into(),
            bearer: Some(token.clone()),
            body: json!({"repo":repo,"key":repo,"pr":1,"body":"hello"}).to_string().into_bytes(),
            range: None,
            gzip: false,
            from_page: false,
        })
    };
    let plain = &w.repo;
    std::thread::scope(|scope| {
        let first = murdock_core::work::spawn_scoped(scope, "oracle_remote_phone", || write(plain));
        turns.recv_timeout(Duration::from_secs(5)).unwrap();
        let second = murdock_core::work::spawn_scoped(scope, "oracle_remote_phone", || write(&qualified));
        let overlap = turns.recv_timeout(Duration::from_millis(250)).is_ok();
        release.wait();
        for r in [first.join().unwrap(), second.join().unwrap()] {
            assert_eq!(r.status, 200, "{}", r.body);
        }
        assert!(!overlap);
    });
}

#[test]
fn phone_names_forget_the_same_readings() {
    let mut w = World::on(ProviderKind::GitHub, false);
    let plain = w.repo.clone();
    let qualified = format!("github:{plain}");
    for (read, write) in [(&plain, &qualified), (&qualified, &plain)] {
        w.repo.clone_from(read);
        let page = w.get("change?branch=low");
        let rev = page["rev"].as_str().unwrap();
        insert(&w.work, "new line\n");
        let file = || format!("/v1/file?repo={read}&branch=low&path=code.txt&rev={rev}");
        assert_eq!(w.ask("GET", file(), vec![]).status, 200);
        w.repo.clone_from(write);
        let r = w.post("comment", json!({"pr":1,"body":"hello"}));
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(w.ask("GET", file(), vec![]).status, 409);
    }
}

#[test]
fn a_local_pull_request_shows_whom_its_push_asks_and_the_push_asks_them() {
    let w = World::new(false);
    w.forge.asks_by_default("Teammate One");
    let page = w.get("change?branch=high");
    let shown: Vec<&str> =
        page["reviewers"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(shown, ["Teammate One"]);

    let stale = w.get("plan?branch=high&op=push");
    w.forge.asks_by_default("Teammate Two");
    let push = |plan: &Value| {
        w.post("act", json!({ "branch": "high", "op": "push", "fingerprint": plan["fingerprint"] }))
    };
    assert_eq!(push(&stale).status, 409, "the list it named has changed");
    let r = push(&w.get("plan?branch=high&op=push"));
    assert_eq!(r.status, 200, "{}", r.body);
    let pr = w.forge.pr("high");
    assert_eq!(pr.reviewers.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Teammate Two"]);
}

/// The phone says what the store keeps of a draft, and asks them by name once it is ready.
#[test]
fn a_draft_shows_whom_nobody_has_asked_and_the_phone_asks_them_once_it_is_ready() {
    let w = World::on(ProviderKind::GitHub, false);
    w.forge.asks_by_default("Teammate One");
    let plan = w.get("plan?branch=high&op=push_draft");
    assert!(plan["notes"].to_string().contains("to review it once it is marked ready"), "{plan}");
    let drafted =
        w.post("act", json!({ "branch": "high", "op": "push_draft", "fingerprint": plan["fingerprint"] }));
    assert_eq!(drafted.status, 200, "{}", drafted.body);
    let id = w.forge.pr("high").id;
    let shown = || w.get(&format!("change?pr={id}"))["reviewers"].clone();
    let edit = |edit: Value| assert_eq!(w.post("edit", json!({ "pr": id, "edit": edit })).status, 200);
    let one = |unasked: bool| {
        let said = shown();
        assert_eq!(said.as_array().unwrap().len(), 1, "{said}");
        assert_eq!(
            (said[0]["name"].as_str(), said[0]["unasked"].as_bool()),
            (Some("Teammate One"), Some(unasked))
        );
    };
    one(true);
    assert!(w.forge.pr("high").reviewers.is_empty());
    edit(json!({ "type": "draft", "on": false }));
    one(true);
    edit(json!({ "type": "reviewers", "add": [shown()[0]["id"]], "remove": [] }));
    one(false);
    assert_eq!(w.forge.calls("set_reviewers"), 1);
}

fn artifact(name: &str, kind: artifacts::Kind, body: &str, commit: &str) -> artifacts::NewArtifact {
    artifacts::NewArtifact { name: name.into(), kind, body: body.into(), commit: Some(commit.into()) }
}

/// One write: it leaves its old line as it takes the new one, and one that changed meanwhile stays where it is.
#[test]
fn a_held_comment_that_moves_never_stands_twice() {
    let w = World::new(false);
    let rev = w.get("change?pr=1")["rev"].as_str().unwrap().to_string();
    let at = |new: u32| json!({ "path": "code.txt", "new": new, "old": null, "start": null });
    let add = |n: u32, says: &str| {
        let r = w.post("review/add", json!({ "pr": 1, "body": says, "at": at(n), "rev": rev }));
        assert_eq!(r.status, 200, "{}", r.body);
    };
    add(9, "First");
    add(10, "Second");
    let held = || -> Vec<(Value, Value, Value)> {
        let page = w.get("change?pr=1");
        let all = page["threads"].as_array().unwrap().iter();
        let row = |t: &Value| {
            (t["comments"][0]["id"].clone(), t["at"]["new"].clone(), t["comments"][0]["body"].clone())
        };
        all.filter(|t| t["comments"][0]["pending"] == true).map(row).collect()
    };
    let (id, ..) = held().into_iter().find(|h| h.2 == "First").unwrap();
    let to = |was: &str, n: u32| json!({ "pr": 1, "comment": id, "was": was, "body": "Better", "at": at(n), "rev": rev });
    let stood = held();
    assert_eq!(w.post("review/move", to("Other words", 8)).status, 409);
    assert_ne!(w.post("review/move", to("First", 9_000)).status, 200);
    assert_eq!(held(), stood);
    let r = w.post("review/move", to("First", 8));
    assert_eq!(r.status, 200, "{}", r.body);
    let mut now: Vec<_> = held().into_iter().map(|(_, n, says)| (n.as_u64().unwrap(), says)).collect();
    now.sort_by_key(|(n, _)| *n);
    assert_eq!(now, [(8, json!("Better")), (10, json!("Second"))]);
}

/// A restack that stops before anything moved is told as not done, with git's reason alone.
#[test]
fn a_restack_that_meets_a_conflict_is_not_told_as_partly_done() {
    let w = World::new(false);
    commit(&w.work, "high.txt", "another\n", "The same file");
    let stood = w.refs();
    let plan = w.get("plan?branch=high&op=restack");
    let r = w.post("act", json!({ "branch": "high", "op": "restack", "fingerprint": plan["fingerprint"] }));
    assert_eq!(r.status, 200, "{}", r.body);
    let said: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!((&said["title"], &said["lines"]), (&json!("Not restacked"), &json!([])), "{said}");
    assert!(said["stopped"].as_str().unwrap().contains("high.txt"), "{said}");
    assert_eq!(w.refs(), stood);
}

/// The host merged `low` in one commit.
fn squashed(w: &World) {
    sh(&w.work, &["checkout", "-q", "main"]);
    sh(&w.work, &["merge", "-q", "--squash", "low"]);
    sh(&w.work, &["commit", "-qm", "Low (#1)"]);
    sh(&w.work, &["push", "-q", "origin", "main"]);
    sh(&w.work, &["checkout", "-q", "elsewhere"]);
    w.forge.set_state("low", PrState::Merged);
}

/// Where the branch of a pull request of mine stands here.
fn stands(w: &World, branch: &str, how: &str) {
    if how != "tracked" {
        stack::untrack(&unkept(&w.work), branch).unwrap();
    }
    if how == "not here" {
        sh(&w.work, &["branch", "-qD", branch]);
    }
}

const STANDS: [&str; 3] = ["tracked", "untracked", "not here"];

/// What sat on a branch that the host merged moves on to where it went, whatever is beside it, and is offered no merge
/// into it. Where its branch is not here nothing is offered, as nothing here moves it.
#[test]
fn what_sat_on_a_merged_branch_moves_on() {
    for (how, clash) in STANDS.into_iter().flat_map(|how| [(how, false), (how, true)]) {
        let w = World::scene(Scene { up: true, ..HIGH });
        stands(&w, "high", how);
        if clash {
            clashing(&w);
        }
        squashed(&w);
        let page = w.get("change?pr=2");
        if how == "not here" {
            assert_eq!((&page["op"], &page["below"]), (&Value::Null, &Value::Null), "{clash}");
            continue;
        }
        assert_eq!(page["op"], json!({ "op": "restack", "label": "Restack" }), "{how} {clash}");
        let plan = w.get("plan?branch=high&op=restack");
        assert_eq!(plan["blocked"], Value::Null, "{how} {clash} {plan}");
        let r =
            w.post("act", json!({ "branch": "high", "op": "restack", "fingerprint": plan["fingerprint"] }));
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(w.forge.pr("high").destination_branch, "main", "{how} {clash} {}", r.body);
    }
}

/// `loose` cannot go onto trunk as it is there.
fn clashing(w: &World) {
    stack::track(&unkept(&w.work), "loose", "main").unwrap();
    sh(&w.work, &["checkout", "-q", "main"]);
    commit(&w.work, "loose.txt", "another\n", "Another");
    sh(&w.work, &["push", "-q", "origin", "main"]);
    sh(&w.work, &["checkout", "-q", "elsewhere"]);
}

/// One of mine on another of mine lands with it, also where neither branch is here.
#[test]
fn one_of_mine_on_another_is_never_merged_alone() {
    for how in STANDS {
        let w = World::scene(Scene { up: true, ..HIGH });
        stands(&w, "high", how);
        let page = w.get("change?pr=2");
        let plan =
            w.get(&format!("plan?branch=high&pr=2&op=merge&head={}", page["head"].as_str().unwrap_or("")));
        assert_eq!(page["op"]["op"], "merge", "{how}");
        assert_eq!(plan["title"], "Merge 2 pull requests", "{how} {plan}");
        assert!(plan["blocked"].as_str().is_some_and(|b| b.starts_with("It sits on other")), "{how} {plan}");
    }
}

/// Nothing new goes onto a branch that is merged, whose pull request nobody will look at again.
#[test]
fn a_merged_branch_is_no_place_for_new_work() {
    let w = World::new(false);
    let git = unkept(&w.work);
    sh(&w.work, &["checkout", "-qb", "next", "low"]);
    commit(&w.work, "next.txt", "x\n", "Next");
    stack::untrack(&git, "high").unwrap();
    stack::untrack(&git, "low").unwrap();
    let ways = || {
        let ways = w.get("plan?branch=next&op=open")["ways"].clone();
        ways.as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    assert!(ways().contains(&"low".to_string()), "{:?}", ways());
    squashed(&w);
    assert!(!ways().contains(&"low".to_string()) && ways().contains(&"main".to_string()), "{:?}", ways());
}

/// What the change lists, each opened with nothing let.
fn opened_artifacts(w: &World) -> Vec<(Value, Value)> {
    let listed = w.get("change?pr=1")["artifacts"].as_array().unwrap().clone();
    let open = |a: &Value| w.get(&format!("artifact?pr=1&key={}", a["key"].as_str().unwrap()));
    listed.iter().map(|a| (a.clone(), open(a))).collect()
}

/// Kept as comments: each author's is listed as theirs, and says when it is of an earlier commit.
#[test]
fn the_artifacts_of_the_comments_are_listed_and_read() {
    use artifacts::Kind::Markdown;
    let w = World::new(false);
    let head = w.host_head();
    let text = |body, at| artifacts::comment_text(&artifact("Perf", Markdown, body, at), None);
    w.forge.comment(Posting::for_a_test(), 1, &text("# Faster", &head), &CommentOn::Change).unwrap();
    w.forge.comment_as("Ann", 1, &text("Slower", "abc1234def"), None);
    w.forge.comment_as("Ann", 1, "Only words", None);
    let threads = || {
        let page = w.get("change?pr=1");
        let all = page["threads"].as_array().unwrap().iter();
        all.map(|t| t["comments"][0]["body"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    assert_eq!(threads(), ["Only words"], "an artifact is among the artifacts and waits for no answer");
    let mine = w.forge.comments_of(1).into_iter().find(|c| c.author_is_me).unwrap();
    w.forge.comment(Posting::for_a_test(), 1, "Which run?", &CommentOn::Reply(mine.id)).unwrap();
    // My own is written anew by the words that were shown, and stays the artifact it is.
    let said = threads();
    assert_eq!(said.len(), 2, "one that is answered is a talk: {said:?}");
    let was = said.iter().find(|b| b.contains("Faster")).unwrap();
    assert!(!was.contains("_Murdock artifact"), "{was}");
    let edit =
        json!({ "type": "comment", "comment": mine.id, "was": was, "now": was.replace("Faster", "Quicker") });
    let r = w.post("edit", json!({ "pr": 1, "edit": edit }));
    assert_eq!(r.status, 200, "{}", r.body);
    let all = opened_artifacts(&w);
    let row = |(a, _): &(Value, Value)| {
        ["name", "kind", "author", "at", "stale"].map(|k| a[k].to_string().trim_matches('"').to_string())
    };
    assert_eq!(
        all.iter().map(row).collect::<Vec<_>>(),
        [["Perf", "MD", "you", &head[..7], "false"], ["Perf", "MD", "Ann", "abc1234", "true"]]
    );
    assert_eq!(all[0].1, json!({ "markdown": "# Quicker", "page": null, "note": null }));
    assert_eq!(all[1].1["markdown"], "Slower");
    let gone = w.ask("GET", format!("/v1/artifact?pr=1&key=none&repo={}", w.repo), vec![]);
    assert_eq!(gone.status, 404);
}

/// A page comes with the policy of what was asked for in it, and nothing more is let by itself.
#[test]
fn a_page_is_cut_off_until_more_is_asked_for() {
    let w = World::on(ProviderKind::GitHub, false);
    let page = "<!doctype html><link rel=preconnect href=//a.test><h1>Chart</h1><script>draw()</script>";
    w.forge.artifact_as("Ann", 1, "ui.html", page);
    let all = opened_artifacts(&w);
    let (row, read) = &all[0];
    assert_eq!((&row["kind"], &row["author"], all.len()), (&json!("HTML"), &json!("Ann"), 1));
    assert_eq!(read["markdown"], "# Chart");
    assert_eq!(read["page"]["scripts"], true);
    let key = row["key"].as_str().unwrap();
    for (more, remote) in [("", false), ("&remote=1", true)] {
        let html = w.get(&format!("artifact?pr=1&key={key}{more}"))["page"]["html"].clone();
        let html = html.as_str().unwrap();
        let policy = artifacts::page::policy(artifacts::page::Allowed { scripts: false, remote });
        assert!(html.contains(&format!("content=\"{policy}\"")), "{more}: {html}");
        assert_eq!(html.contains("<link"), remote, "{more}: {html}");
    }
}

/// The text shown in a page's place loads no more than the page: each picture in it is a link.
#[test]
fn the_text_of_a_page_has_no_pictures_to_fetch() {
    let w = World::on(ProviderKind::GitHub, false);
    let page = "<p><img src=\"https://a.test/images/a.png\" alt=\"A\"></p><p>![b](https://a.test/b.png)</p>";
    w.forge.artifact_as("Ann", 1, "ui.html", page);
    let read = opened_artifacts(&w).remove(0).1["markdown"].as_str().unwrap().to_string();
    assert!(read.contains("a.test/images/a.png") && read.contains("a.test/b.png"), "{read}");
    assert!(!read.contains("!["), "{read}");
}

/// What a person allowed for one page is not asked for again for what is put in its place.
#[test]
fn an_artifact_written_anew_is_another_one() {
    let w = World::on(ProviderKind::GitHub, false);
    let put = |body: &str| {
        let was = artifact("ui", artifacts::Kind::Html, body, &w.host_head());
        w.forge.put_artifact(1, &was).unwrap();
        opened_artifacts(&w).remove(0).0["key"].as_str().unwrap().to_string()
    };
    let (first, again, second) = (put("<p>one</p>"), put("<p>one</p>"), put("<p>two</p>"));
    assert_eq!(first, again);
    let gone = w.ask("GET", format!("/v1/artifact?pr=1&key={first}&remote=1&repo={}", w.repo), vec![]);
    assert_eq!(gone.status, 404, "{}", gone.body);
    assert!(w.get(&format!("artifact?pr=1&key={second}"))["page"]["html"].to_string().contains("two"));
}

/// A page only the browser's adapter could read: what it is, why it is not here and where it is.
#[test]
fn a_page_that_cannot_be_read_says_where_it_is() {
    let w = World::new(false);
    let name = murdock_core::artifact_files::attached::name("ui.html", b"a page nobody here has");
    let at = murdock_core::artifact_files::attached::place(&name);
    let ui = artifact("ui", artifacts::Kind::Html, "", "abc1234");
    w.forge.comment_as("Ann", 1, &artifacts::comment_text(&ui, Some(&at)), None);
    let (row, read) = opened_artifacts(&w).remove(0);
    assert_eq!((&row["kind"], &read["page"]), (&json!("HTML"), &Value::Null));
    let note = read["note"].as_str().unwrap();
    assert!(note.starts_with("The page could not be read: "), "{note}");
    assert!(note.ends_with(&format!(". It is among the pull request's attachments: {name}")), "{note}");
}

/// Artifacts the host refuses or is slow to say take nothing else of the change with them.
#[test]
fn artifacts_that_are_not_read_leave_the_change_as_it_is() {
    let w = World::on(ProviderKind::GitHub, false);
    w.forge.artifact_as("Ann", 1, "Perf", "Faster");
    w.forge.refuse_next("artifacts", 1, "403 the preview is off");
    let page = w.get("change?pr=1");
    assert_eq!((&page["title"], &page["artifacts"]), (&json!("Low"), &json!([])));
    assert!(page["artifacts_unread"].as_str().unwrap().contains("the preview is off"), "{page}");
    let key = || w.get("change?pr=1")["artifacts"][0]["key"].as_str().unwrap().to_string();
    let key = key();
    // Opened while the host does not say them, it is not said to be gone.
    w.forge.refuse_next("artifacts", 1, "403 the preview is off");
    assert_eq!(w.get("change?pr=1")["artifacts"], json!([]));
    let opened = w.ask("GET", format!("/v1/artifact?pr=1&key={key}&repo={}", w.repo), vec![]);
    assert_ne!(opened.status, 404, "{}", opened.body);
    assert!(opened.body.to_string().contains("the preview is off"), "{}", opened.body);
}

type Press = Box<dyn Fn(&World) -> Response>;
type Make = Box<dyn Fn() -> World>;

/// An act of the phone on a page of `which`, as the app sends it.
fn acts(w: &World, which: &str, pr: Option<u64>, op: OpKind) -> Response {
    let op = json!(op);
    let head = w.forge.list_open_prs().unwrap().into_iter().find(|p| p.source_branch == which);
    let head = head.and_then(|p| p.source_commit).unwrap_or_default();
    let of = pr.map(|id| format!("&pr={id}")).unwrap_or_default();
    let ask =
        |how: &str| w.get(&format!("plan?branch={which}{of}&op={}&head={head}{how}", op.as_str().unwrap()));
    let mut plan = ask("");
    if plan["fingerprint"] == Value::Null {
        panic!("{op}: {plan} {}", w.get(&format!("change?branch={which}")));
    }
    let mut how = Value::Null;
    if plan["blocked"] != Value::Null {
        how = plan["ways"][0]["id"].clone();
        plan = ask(&format!("&how={}", how.as_str().unwrap_or_default()));
    }
    assert_eq!(plan["blocked"], Value::Null, "{op} {plan}");
    let print = &plan["fingerprint"];
    w.post("act", json!({ "branch": which, "pr": pr, "op": op, "fingerprint": print, "how": how }))
}

fn labels(of: &Value) -> Vec<(String, bool)> {
    let one = |v: &Value| (v["label"].as_str().unwrap().to_string(), v["on"].as_bool().unwrap());
    of.as_array().unwrap().iter().map(one).collect()
}

/// The tick of a merge deletes the branch unless it was left off: an untouched one is on, what was pressed holds for the
/// next one here, and each way to merge keeps it as it is.
#[test]
fn a_merge_from_the_phone_keeps_its_branch_where_that_is_picked() {
    let id = |v: &Value| v["id"].as_str().unwrap().to_string();
    for keep in [false, true] {
        let w = World::new(false);
        let git = unkept(&w.work);
        let bare = sh(&w.work, &["remote", "get-url", "origin"]);
        w.forge.moves_refs(Path::new(&bare));
        let head = w.host_head();
        let ask = |how: &str| w.get(&format!("plan?branch=low&op=merge&head={head}{how}"));
        let plan = ask("");
        assert_eq!(labels(&plan["ticks"]), [("Delete the branch low".into(), true)], "{plan}");
        let how = id(&plan["ticks"][0]);
        let off = ask(&format!("&how={how}"));
        assert_eq!(labels(&off["ticks"]), [("Delete the branch low".into(), false)], "{off}");
        assert_ne!(plan["fingerprint"], off["fingerprint"]);
        assert!(!off["steps"].to_string().contains("Delete low"), "{off}");
        let other = ask(&format!("&how={}", id(&off["ways"][1])));
        assert_eq!(other["ticks"][0]["on"], false, "another way to merge keeps the tick: {other}");
        let (print, how) = match keep {
            true => (&off["fingerprint"], json!(how)),
            false => (&plan["fingerprint"], Value::Null),
        };
        let wrong = if keep { &plan["fingerprint"] } else { &off["fingerprint"] };
        let act = |print: &Value| {
            w.post("act", json!({ "branch": "low", "op": "merge", "fingerprint": print, "how": how }))
        };
        assert_ne!(act(wrong).status, 200, "it was shown another plan");
        let r = act(print);
        assert_eq!(r.status, 200, "{}", r.body);
        let there = !sh(Path::new(&bare), &["for-each-ref", "refs/heads/low"]).is_empty();
        assert_eq!((git.branch_exists("low"), there), (keep, keep), "{}", r.body);
        let held = w.session.merge_picks.lock().unwrap().keep_branches;
        assert_eq!(held, keep.then_some(true), "what nobody touched is not written");
    }
}

/// Each press sends back all that is picked: the whole stack, then its branches.
#[test]
fn a_whole_stack_is_declined_from_the_phone() {
    let w = World::scene(Scene { up: true, ..LOW });
    let high = w.forge.pr("high").id;
    let ask = |how: &str| w.get(&format!("plan?branch=low&pr=1&op=decline&how={how}"));
    let id = |v: &Value| v["id"].as_str().unwrap().to_string();
    let plan = ask(&id(&w.get("plan?branch=low&pr=1&op=decline")["ways"][1]));
    assert_eq!(labels(&plan["ways"])[1], ("The whole stack (2)".into(), true), "{plan}");
    assert_eq!(labels(&plan["ticks"]), [("Also delete high and low on origin".into(), false)]);
    assert_eq!(plan["steps"].as_array().unwrap().len(), 2, "{plan}");
    let how = id(&plan["ticks"][0]);
    let plan = ask(&how);
    assert_eq!(
        plan["writes"],
        json!({ "label": "Why (optional)", "text": "", "may_edit": true, "optional": true })
    );
    let steps = plan["steps"].as_array().unwrap();
    assert!(steps[0].as_str().unwrap().starts_with(&format!("Decline #{high} ")), "{plan}");
    assert_eq!(steps[2..], [json!("Delete high on origin"), json!("Delete low on origin")]);
    let did = w.post(
        "act",
        json!({ "branch": "low", "pr": 1, "op": "decline", "fingerprint": plan["fingerprint"], "how": how,
            "message": "Not now" }),
    );
    let did: Value = serde_json::from_str(&did.body).unwrap();
    assert_eq!(did["title"], format!("Declined #{high} and #1"), "{did}");
    assert_eq!(did["lines"][1], "Deleted high and low on origin. They are still on this computer");
    for one in ["low", "high"].map(|b| w.forge.pr(b)) {
        assert_eq!(one.state, PrState::Declined);
        let kept = one.declined.and_then(|d| d.why).is_some_and(|why| why == "Not now");
        assert!(kept || w.forge.comments_of(one.id).iter().any(|c| c.body == "Not now"));
    }

    // Picked, and by then there is no stack: only the one is asked about.
    let w = World::scene(Scene { up: true, ..LOW });
    w.forge.set_state("high", PrState::Merged);
    let plan = w.get("plan?branch=low&pr=1&op=decline&how=stack,delete");
    assert_eq!(
        (&plan["confirm"], plan["ways"].as_array().map(Vec::len)),
        (&json!("Decline #1"), Some(0)),
        "{plan}"
    );
}

/// The question names what stands on it, and all of it happens: the same as the window and the command.
#[test]
fn a_decline_from_the_phone_moves_what_stands_on_it() {
    let w = World::scene(Scene { up: true, ..LOW });
    let high = w.forge.pr("high").id;
    let plan = w.get("plan?branch=low&pr=1&op=decline");
    let steps: Vec<&str> = plan["steps"].as_array().unwrap().iter().map(|s| s.as_str().unwrap()).collect();
    assert!(
        steps[0].starts_with(&format!("#{high} ")) && steps[0].contains("goes onto main instead."),
        "{plan}"
    );
    assert!(steps[0].contains("It keeps the "), "{plan}");
    assert_eq!((steps.last(), &plan["confirm"]), (Some(&"Decline #1"), &json!("Decline #1")));
    assert_eq!(labels(&plan["ways"]), [("Only #1".into(), true), ("The whole stack (2)".into(), false)]);
    assert_eq!(
        labels(&plan["ticks"]),
        [("Also delete low on origin".into(), false), (format!("Also move #{high} onto main"), true)]
    );
    let did = acts(&w, "low", Some(1), OpKind::Decline);
    let did: Value = serde_json::from_str(&did.body).unwrap();
    assert_eq!(did["title"], "Declined #1");
    assert!(did["lines"][1].as_str().unwrap().ends_with("goes onto main and has its commits"), "{did}");
    assert_eq!(
        (w.forge.pr("low").state, &*w.forge.pr("high").destination_branch),
        (PrState::Declined, "main")
    );
}

/// The computer is where a restack happens, and a teammate's is left unless the person picks it.
#[test]
fn a_decline_from_the_phone_stops_and_asks_as_the_window_does() {
    let w = World::scene(Scene { up: true, ..LOW });
    w.forge.set_author("high", "Astrid");
    let ask = |how: &str| w.get(&format!("plan?branch=low&pr=1&op=decline{how}"));
    assert_eq!(
        (&ask("")["ticks"][1]["on"], &ask("&how=one,move")["ticks"][1]["on"]),
        (&json!(false), &json!(true))
    );
    let w = World::scene(Scene { up: true, ahead: true, ..LOW });
    let plan = w.get("plan?branch=low&pr=1&op=decline");
    let why = plan["blocked"].as_str().unwrap();
    assert!(
        why.contains("does not have the newest commits of #1 yet. Restack first. Do that on your computer"),
        "{why}"
    );
    // Left where it is, nothing stops it.
    assert_eq!(plan["ticks"][1]["id"], "one", "{plan}");
    let plan = w.get("plan?branch=low&pr=1&op=decline&how=one");
    assert_eq!((&plan["blocked"], &plan["ticks"][1]["on"]), (&Value::Null, &json!(false)), "{plan}");
}

/// high sits on low or mid here and its pull request goes to main, and nothing says which came first. Both answers stand on the
/// phone, no command does, and the one picked is written down as the push goes.
#[test]
fn a_push_that_asks_where_it_goes_is_answered_on_the_phone() {
    for (keeps, op, on) in [
        (true, OpKind::Push, "low"),
        (false, OpKind::Push, "low"),
        (true, OpKind::Push, "mid"),
        (true, OpKind::PushStack, "mid"),
    ] {
        let w = World::scene(Scene { up: true, ..HIGH });
        let git = Git::open(&w.work).unwrap();
        // mid was put between and never pushed, so high goes up with it.
        if on == "mid" {
            sh(&w.work, &["checkout", "-q", "-b", "mid", "low"]);
            commit(&w.work, "mid.txt", "x\n", "Mid");
            sh(&w.work, &["rebase", "-q", "--onto", "mid", "low", "high"]);
            for (b, on) in [("mid", "low"), ("high", "mid")] {
                stack::track(&unkept(&w.work), b, on).unwrap();
            }
        }
        let mut store = Store::load(&git).unwrap();
        store.branches.get_mut("high").unwrap().on_host = None;
        store.save(&git, "as an older record has it").unwrap();
        w.forge.set_destination("high", "main");
        sh(&w.work, &["checkout", "-q", "high"]);
        commit(&w.work, "more.txt", "x\n", "More");
        sh(&w.work, &["checkout", "-q", "elsewhere"]);
        let parent = || Store::load(&git).unwrap().get("high").unwrap().parent.clone();
        let id = w.forge.pr("high").id;
        let op = json!(op).as_str().unwrap().to_string();
        let ask = |how: &str| w.get(&format!("plan?branch=high&pr={id}&op={op}{how}"));

        let plan = ask("");
        let asks = format!("#{id} goes to main on the host, and high sits on {on} here. Which one is right?");
        assert_eq!(plan["blocked"], json!(asks), "{op}");
        let ways = [(format!("Keep it on {on}"), false), ("Follow the host: main".to_string(), false)];
        assert_eq!(labels(&plan["ways"]), ways);
        let how = if keeps { on } else { "main" };
        let plan = ask(&format!("&how={how}"));
        assert_eq!((&plan["blocked"], parent().as_str()), (&Value::Null, on), "{plan}");
        let points = plan["steps"].as_array().unwrap().contains(&json!(format!("Point #{id} at {on}")));
        assert_eq!(points, keeps, "{plan}");
        let act =
            json!({ "branch": "high", "pr": id, "op": op, "fingerprint": plan["fingerprint"], "how": how });
        let did = w.post("act", act);
        assert_eq!(did.status, 200, "{}", did.body);
        assert_eq!((parent().as_str(), w.forge.pr("high").destination_branch.as_str()), (how, how));
        assert_eq!(git.remote_tip("origin", "high"), git.rev_parse("high").ok());
    }
}

/// Half done, the phone says what was and what was not.
#[test]
fn a_decline_that_stops_halfway_says_so_on_the_phone() {
    let w = World::scene(Scene { up: true, ..LOW });
    w.forge.refuse_next("decline", 1, "422 not now");
    let did = acts(&w, "low", Some(1), OpKind::Decline);
    let did: Value = serde_json::from_str(&did.body).unwrap();
    assert_eq!(did["title"], "Stopped partway");
    assert!(did["stopped"].as_str().unwrap().contains("it is still open"), "{did}");
    assert!(did["lines"][0].as_str().unwrap().contains("goes onto main"), "{did}");
}

/// A draft out of date: the phone puts Ready first, has Sync in the menu and no Merge, and both do what they say.
#[test]
fn a_draft_out_of_date_is_synced_from_the_phone_and_stays_a_draft() {
    let w = World::scene(Scene { trunk: true, up: true, ..LOW });
    w.forge.set_draft("low", true);
    let ops = |page: &Value| -> Vec<String> {
        let more = page["more"].as_array().unwrap().iter();
        more.map(|b| b["op"].as_str().unwrap().to_string()).collect()
    };
    let page = w.get("change?pr=1");
    assert_eq!(
        (&page["op"]["op"], &page["says"]),
        (&json!("ready"), &json!("draft · main has 1 new commit"))
    );
    let offered = ops(&page);
    assert!(offered.contains(&"sync".into()) && !offered.contains(&"merge".into()), "{offered:?}");
    assert_eq!(acts(&w, "low", Some(1), OpKind::Sync).status, 200);
    let page = w.get("change?pr=1");
    assert_eq!((&page["draft"], &page["says"]), (&json!(true), &json!("draft")));
    assert!(!ops(&page).iter().any(|op| op == "sync" || op == "merge"), "{page}");
}

/// Rewritten here while trunk moved: the phone puts Force push first and has the sync in its menu. A draft has Ready
/// first and both there. The push sends what the computer has.
#[test]
fn a_rewritten_branch_is_force_pushed_from_the_phone_though_trunk_moved() {
    for draft in [false, true] {
        let w = World::scene(Scene { trunk: true, ..LOW });
        w.forge.set_draft("low", draft);
        sh(&w.work, &["checkout", "-q", "low"]);
        sh(&w.work, &["commit", "-q", "--amend", "-m", "Better words"]);
        let tip = sh(&w.work, &["rev-parse", "low"]);
        let page = w.get("change?pr=1");
        let more: Vec<_> =
            page["more"].as_array().unwrap().iter().map(|b| b["label"].as_str().unwrap()).collect();
        assert!(more.contains(&"Preview rebase onto main"), "{more:?}");
        assert_eq!(more.contains(&"Force push 1 commit"), draft, "{more:?}");
        let first = if draft { "ready" } else { "push" };
        assert_eq!(page["op"]["op"], json!(first));
        let says = page["says"].as_str().unwrap();
        assert_eq!(says.trim_start_matches("draft · "), "rewritten, not pushed · main has 1 new commit");
        assert_eq!(acts(&w, "low", Some(1), OpKind::Push).status, 200);
        assert_eq!(sh(&w.work, &["ls-remote", "origin", "refs/heads/low"]).split('\t').next(), Some(&*tip));
        assert!(w.get("change?pr=1")["says"].as_str().unwrap().ends_with("main has 1 new commit"));
    }
}

macro_rules! every_op {
    ($($op:ident => $made:expr,)*) => {
        /// Every act there is and where it is offered. A new one does not compile until it stands here.
        fn every_op() -> Vec<(OpKind, Make, Press)> {
            let _stands_here = |op: OpKind| match op {
                $(OpKind::$op => (),)*
                // `every_edit` has it: taken out of draft, and somebody asked.
                OpKind::Ready => (),
            };
            vec![$({
                let (make, which, pr): (Make, &'static str, Option<u64>) = $made;
                (OpKind::$op, make, Box::new(move |w: &World| acts(w, which, pr, OpKind::$op)) as Press)
            }),*]
        }
    };
}

fn on(s: Scene) -> (Make, &'static str, Option<u64>) {
    (Box::new(move || World::scene(s)), s.which, None)
}

const LOW: Scene = Scene {
    ahead: false,
    trunk: false,
    theirs: false,
    up: false,
    loose_up: false,
    own_trunk: false,
    which: "low",
};
const HIGH: Scene = Scene { which: "high", ..LOW };
const LOOSE: Scene = Scene { which: "loose", ..LOW };

every_op! {
    Push => on(HIGH),
    Restack => on(Scene { ahead: true, up: true, ..HIGH }),
    Sync => on(Scene { trunk: true, up: true, ..LOW }),
    Pull => on(Scene { theirs: true, ..LOW }),
    Merge => on(Scene { up: true, ..LOW }),
    CancelAutoMerge => (Box::new(|| {
        let w = World::on(ProviderKind::GitLab, false);
        w.forge.require("builds");
        w.forge.set_builds(1, vec![test_build(BuildState::Running)]);
        assert_eq!(acts(&w, "low", Some(1), OpKind::Merge).status, 200);
        w
    }), "low", Some(1)),
    Undo => (Box::new(|| {
        let w = World::scene(Scene { ahead: true, ..LOW });
        assert_eq!(acts(&w, "low", None, OpKind::Push).status, 200);
        w
    }), "low", None),
    Open => on(LOOSE),
    Retarget => on(LOW),
    PushDraft => on(HIGH),
    PushStack => on(LOW),
    PushOver => on(Scene { ahead: true, theirs: true, ..LOW }),
    PushTrunk => on(Scene { own_trunk: true, which: "main", ..LOW }),
    Fold => on(Scene { up: true, ..HIGH }),
    Delete => (Box::new(|| {
        let w = World::scene(LOW);
        w.forge.merge(1, &MergeRequest::default()).unwrap();
        w
    }), "low", None),
    Untrack => on(HIGH),
    CleanUp => on(LOW),
    OpenOnHost => on(Scene { loose_up: true, ..LOOSE }),
    Hide => on(LOOSE),
    Decline => (Box::new(|| World::scene(Scene { up: true, ..LOW })), "low", Some(1)),
}

macro_rules! every_edit {
    ($($edit:ident => $body:expr,)*) => {
        fn every_edit() -> Vec<(&'static str, fn(&World) -> Value)> {
            let _stands_here = |e: Edit| match e { $(Edit::$edit { .. } => (),)* };
            vec![$((stringify!($edit), $body)),*]
        }
    };
}

fn my_comment(w: &World) -> u64 {
    w.forge.comments(1).unwrap().iter().find(|c| c.author_is_me).unwrap().id
}

/// Somebody changed the description after I wrote mine, which stays here.
fn two_texts(w: &World) -> Value {
    use murdock_core::review::words::{Edit, write};
    let git = w.session.git().unwrap();
    let edit = Edit {
        field: stack::PrField::Description,
        text: "Mine",
        read: &["What I read"],
        now: false,
        cwd: git.root(),
    };
    write(git, w.session.forge.as_ref(), 1, &edit, &mut |_| {}).unwrap();
    json!([{ "what": "description", "mine": "Mine", "host": w.forge.pr("low").written() }])
}

every_edit! {
    Waiting => |w| json!({ "type": "waiting", "act": "use_mine", "texts": two_texts(w) }),
    Title => |_| json!({ "type": "title", "was": "Low", "now": "Lower" }),
    Description => |_| json!({ "type": "description", "was": "", "now": "Why" }),
    Draft => |_| json!({ "type": "draft", "on": true }),
    Reviewers => |_| json!({ "type": "reviewers", "add": ["t2"], "remove": [] }),
    AskAgain => |w| json!({ "type": "ask_again", "who": w.forge.pr("low").reviewers[0].id }),
    Comment => |w| json!({ "type": "comment", "comment": my_comment(w), "was": "Mine", "now": "Ours" }),
    DeleteComment => |w| json!({ "type": "delete_comment", "comment": my_comment(w) }),
    Task => |_| json!({ "type": "task", "task": "KAN-3", "to": "Done" }),
}

/// `call` was never answered, or `call` is a push and origin went away as it took it: what the phone may say of it.
fn not_refused(w: &World, call: &str, how: &str, r: &Response) -> Result<(), String> {
    let said: Value = serde_json::from_str(&r.body).unwrap();
    let words = r.body.to_string();
    if r.status != 200 {
        return if said["unsure"] == true { Ok(()) } else { Err("it is told as an error".into()) };
    }
    if let Some(stopped) = said["stopped"].as_str() {
        let silent = ["no answer from the host", "503", "may have taken", "may still"];
        let refuses = ["not done:", "refused", "not sent"].iter().find(|no| stopped.contains(**no));
        return match (silent.iter().any(|s| stopped.contains(s)), refuses) {
            (true, None) => Ok(()),
            _ => Err("it does not say that the host was silent".into()),
        };
    }
    // The host was read again, so what is not there was not sent.
    let read_again = call == "comment" && said["said"].is_string();
    let mine = || w.forge.comments(1).unwrap().iter().filter(|c| c.author_is_me).count();
    let sent = usize::from(!words.contains("0 of 1")) + usize::from(!words.contains("Summary not sent"));
    match how == "lost" || words.contains("may have gone through") || (read_again && mine() == 1 + sent) {
        true => Ok(()),
        false => Err("it is told as done, or as not sent".into()),
    }
}

/// Loses the answer to each write that `press` makes, one at a time. Gives the writes.
fn never_refused(what: &str, make: &Make, press: &Press) -> Vec<&'static str> {
    let holds = |w: &World, call: &str, how: &str| {
        let r = press(w);
        eprintln!("{what}: {call}={how}: {} {}", r.status, r.body);
        if let Err(why) = not_refused(w, call, how, &r) {
            panic!("{what}, {call} ended in {how}: {why}: {} {}", r.status, r.body);
        }
    };
    let w = make();
    let before = w.forge.asked_to_write();
    let origin = w.work.with_file_name("origin.git");
    let refs = || sh(&origin, &["for-each-ref"]);
    let was = refs();
    let r = press(&w);
    assert_eq!(r.status, 200, "{what}: {}", r.body);
    let mut wrote = Vec::new();
    for (call, n) in w.forge.asked_to_write() {
        for nth in 1..=n - before.get(call).unwrap_or(&0) {
            wrote.push(call);
            for how in ["timeout", "503 later", "lost"] {
                let w = make();
                w.forge.refuse_next(call, nth, how);
                holds(&w, call, how);
            }
        }
    }
    if refs() != was && !wrote.contains(&"merge") {
        wrote.push("push");
        let takes = "git receive-pack --stateless-rpc \"$1\"";
        for (how, takes, then) in [
            ("origin going away", takes, "mv \"$1\" \"$1.away\"\n"),
            ("lost", takes, ""),
            ("cut off", "cat", ""),
        ] {
            let w = make();
            let answer = w.work.with_file_name("answer");
            let hook =
                format!("git receive-pack --advertise-refs \"$1\"\n{takes} > /dev/null\n{then}exit 1\n");
            write_hook(&answer, &format!("#!/bin/sh\n{hook}"));
            sh(&w.work, &["config", "remote.origin.receivepack", answer.to_str().unwrap()]);
            holds(&w, "push", how);
        }
    }
    eprintln!("{what} wrote {wrote:?}");
    wrote
}

/// 18. The host's answer to any write of any act is lost: the phone never hears that it was refused.
fn no_answer_to_an_act(part: usize) {
    for (op, make, press) in every_op().into_iter().skip(part).step_by(4) {
        let wrote = never_refused(&format!("{op:?}"), &make, &press);
        let here = matches!(
            op,
            OpKind::Pull | OpKind::Open | OpKind::Hide | OpKind::Untrack | OpKind::Delete | OpKind::CleanUp
        );
        assert_eq!(wrote.is_empty(), here, "{op:?} wrote {wrote:?}");
    }
}

#[test]
fn no_answer_to_an_act_is_never_a_refusal_1() {
    no_answer_to_an_act(0);
}

#[test]
fn no_answer_to_an_act_is_never_a_refusal_2() {
    no_answer_to_an_act(1);
}

#[test]
fn no_answer_to_an_act_is_never_a_refusal_3() {
    no_answer_to_an_act(2);
}

#[test]
fn no_answer_to_an_act_is_never_a_refusal_4() {
    no_answer_to_an_act(3);
}

/// 18, for an edit of the pull request.
#[test]
fn no_answer_to_an_edit_is_never_a_refusal() {
    for (edit, body) in every_edit() {
        let make: Make = Box::new(|| {
            let w = World::on(ProviderKind::GitHub, false);
            w.forge.comment(Posting::for_a_test(), 1, "Mine", &CommentOn::Change).unwrap();
            w.forge.set_reviewers(1, &["t1"]).unwrap();
            w
        });
        let press: Press = Box::new(move |w| w.post("edit", json!({ "pr": 1, "edit": body(w) })));
        let wrote = never_refused(edit, &make, &press);
        assert_eq!(wrote.is_empty(), edit == "Task", "{edit} wrote {wrote:?}");
    }
}

/// The phone says the same of a text that waits as the page and the command line do.
#[test]
fn a_text_waits_for_the_push_on_the_phone_too() {
    let w = World::new(true);
    let edit = |edit: Value| {
        let r = w.post("edit", json!({ "pr": 1, "edit": edit }));
        (r.status, serde_json::from_str::<Value>(&r.body).unwrap())
    };
    let host = || w.forge.pr("low").written().to_string();
    let (status, said) = edit(json!({ "type": "description", "was": "", "now": "Two lines more" }));
    assert_eq!((status, &said["said"]), (200, &json!("Description saved here. It goes out when you push")));
    let page = w.get("change?pr=1");
    assert_eq!(page["written"], "Two lines more");
    assert_eq!(page["words"]["says"], "Reviewers don’t see this description yet. It goes out when you push.");
    assert_eq!(host(), "");
    let plan = w.get("plan?pr=1&branch=low&op=push");
    assert!(plan["steps"].to_string().contains("Update the description of #1"), "{plan}");

    w.forge.update_pr_text(1, None, Some("Astrid was here")).unwrap();
    w.session.forge.invalidate_pr(1);
    let page = w.get("change?pr=1");
    let two = page["words"]["texts"].clone();
    assert_eq!((&page["words"]["changed"], &two[0]["host"]), (&json!(true), &json!("Astrid was here")));
    let act = |act: &str| edit(json!({ "type": "waiting", "act": act, "texts": two }));
    let (_, said) = act("send");
    assert!(said["said"].to_string().contains("somebody changed the description"), "{said}");
    assert_eq!(host(), "Astrid was here");
    assert_eq!(act("use_mine").0, 200);
    assert_eq!(host(), "Astrid was here", "it goes with the push");
    assert_eq!(act("send").0, 200);
    assert_eq!(host(), "Two lines more");
    assert_eq!(w.get("change?pr=1")["words"], json!(null));
    assert_eq!(act("discard").0, 409, "nothing waits any more");
}

#[test]
fn the_phone_edits_the_words_of_a_teammates_where_the_host_lets_it() {
    let w = World::new(false);
    w.forge.set_author("low", "Astrid");
    let look = |says: &str| {
        w.forge.require(says);
        w.session.forge.invalidate_pr(1);
        let page = w.get("change?pr=1");
        (page["can"]["words"].clone(), page["can"]["edit"].clone())
    };
    let edit = |was: &str, now: &str| {
        let edit = json!({ "type": "description", "was": was, "now": now });
        w.post("edit", json!({ "pr": 1, "edit": edit })).status
    };
    let host = || w.forge.pr("low").written().to_string();
    assert_eq!(look("edits"), (json!(true), json!(false)));
    assert_eq!((edit("", "Two lines more"), host().as_str()), (200, "Two lines more"));
    assert_eq!(look("edits=no"), (json!(false), json!(false)));
    assert_ne!(edit("Two lines more", "Mine"), 200);
    assert_eq!(look(""), (json!(true), json!(false)), "it did not say");
    assert_eq!(edit("What was there before", "Mine"), 409);
    assert_eq!(host(), "Two lines more");
}

/// 18, for every other route of the contract that writes.
#[test]
fn no_answer_to_what_else_is_sent_is_never_a_refusal() {
    let contract: Value = serde_json::from_str(include_str!("../../../testdata/contract/next.json")).unwrap();
    for route in contract["sends"].as_object().unwrap().keys() {
        for body in sends(route) {
            let answers = route == "/v1/verdict";
            let make: Make = Box::new(move || {
                let w = World::new(false);
                w.forge.comment(Posting::for_a_test(), 1, "Mine", &CommentOn::Change).unwrap();
                let held = json!({ "pr": 1, "body": "Held", "at": null, "parent": null, "rev": null });
                assert_eq!(w.post("review/add", held).status, 200);
                w.forge.set_builds(1, vec![test_build(BuildState::Failed)]);
                if answers && body(&w)["verdict"].is_null() {
                    let head = w.host_head();
                    assert_eq!(
                        w.post("verdict", json!({ "pr": 1, "verdict": "approved", "head": head })).status,
                        200
                    );
                }
                w
            });
            let to = route.trim_start_matches("/v1/").to_string();
            let press: Press = Box::new(move |w| w.post(&to, body(w)));
            assert!(!never_refused(route, &make, &press).is_empty(), "{route} wrote nothing");
        }
    }
}

/// What the phone sends to each route that writes to the host. A new route has to say so here.
fn sends(route: &str) -> Vec<fn(&World) -> Value> {
    match route {
        // `every_op` and `every_edit`.
        "/v1/act" | "/v1/edit" => vec![],
        // Written on this computer alone.
        "/v1/review/add" | "/v1/review/edit" | "/v1/review/move" | "/v1/viewed" | "/v1/pair" | "/v1/push" => {
            vec![]
        }
        // A picture in a description goes up by the adapter, which `forge_artifacts` and `artifact_attach` hold.
        "/v1/artifact/add" | "/v1/artifact/remove" => vec![],
        "/v1/comment" => vec![|_| json!({ "pr": 1, "body": "Why?" })],
        "/v1/resolve" => vec![|w| json!({ "pr": 1, "thread": my_comment(w), "resolved": true })],
        "/v1/review/send" => vec![|_| json!({ "pr": 1, "comments": 1, "body": "All in all" })],
        "/v1/verdict" => vec![
            |w| json!({ "pr": 1, "verdict": "approved", "head": w.host_head(), "body": null, "held": null }),
            |w| json!({ "pr": 1, "verdict": "changes_requested", "head": w.host_head(), "body": "Why", "held": 1 }),
            |_| json!({ "pr": 1, "verdict": null, "head": null, "body": null, "held": null }),
        ],
        "/v1/build/rerun" => vec![|w| json!({ "pr": 1, "build": w.get("change?pr=1")["builds"][0]["key"] })],
        other => panic!("{other}: say here what it writes to the host"),
    }
}

fn test_build(state: BuildState) -> Build {
    let url = Some("https://example.invalid/pipelines/1".into());
    Build {
        name: "test".into(),
        state,
        url,
        description: None,
        updated_on: String::new(),
        links: vec![],
        ran_on: None,
    }
}

/// Whatever its steps are at: the host is asked for failed tests only where there can be some to show, and
/// then the page has them, those of this run alone.
#[test]
fn a_build_page_asks_for_failed_tests_once_a_step_failed_or_the_run_ended() {
    use BuildState::*;
    let w = World::new(false);
    w.forge.set_builds(1, vec![test_build(Running)]);
    let key = w.get("change?pr=1")["builds"][0]["key"].as_str().unwrap().to_string();
    let states = [Passed, Failed, Running, Stopped, Unknown];
    let runs = states.iter().flat_map(|a| states.iter().flat_map(move |b| [(*a, *b, false), (*a, *b, true)]));
    for (n, (a, b, done)) in runs.enumerate() {
        let step = |id: &str, state| CiStep {
            id: id.into(),
            name: id.into(),
            state,
            done: !matches!(state, Running | Unknown),
            seconds: None,
        };
        let id = format!("run {n}");
        let steps = vec![step("one", a), step("two", b)];
        w.forge.set_run(CiRun { id: id.clone(), name: id.clone(), state: Running, done, url: None, steps });
        let asked = w.forge.calls("ci_tests");
        let page = w.get(&format!("build?pr=1&build={key}"));
        let failed = [("one", a), ("two", b)].into_iter().filter(|(_, s)| *s == Failed);
        let want: Vec<_> = failed.map(|(s, _)| json!(format!("{s} of {id}"))).collect();
        let shown: Vec<_> = page["tests"].as_array().unwrap().iter().map(|t| t["name"].clone()).collect();
        assert_eq!(shown, want, "{a:?} {b:?} {done}");
        let due = done || !want.is_empty();
        assert_eq!(w.forge.calls("ci_tests") - asked, due as usize, "{a:?} {b:?} {done}");
    }
}

/// The phone stops asking at `done`, so what came with it is all of the log.
#[test]
fn a_log_that_says_it_is_done_is_whole() {
    let w = World::new(false);
    w.forge.set_builds(1, vec![test_build(BuildState::Running)]);
    let key = w.get("change?pr=1")["builds"][0]["key"].as_str().unwrap().to_string();
    let (id, name, state) = ("one".to_string(), "one".to_string(), BuildState::Running);
    let steps = vec![CiStep { id, name, state, done: false, seconds: None }];
    w.forge.set_run(CiRun { id: "1".into(), name: "1".into(), state, done: false, url: None, steps });
    let read = || w.get(&format!("build/log?pr=1&build={key}&step=one"));
    assert_eq!(read(), json!({ "lines": [{ "text": "compiled" }], "omitted": 0, "done": false }));
    assert_eq!(
        read(),
        json!({ "lines": [{ "text": "compiled" }, { "text": "ok" }], "omitted": 0, "done": true })
    );
}

/// As a merge does: what the builds pass on would not have it.
#[test]
fn a_commit_made_here_since_an_auto_merge_was_shown_needs_another_look() {
    let w = World::on(ProviderKind::GitLab, false);
    w.forge.set_author("low", "Ann");
    w.forge.require("builds");
    w.forge.set_builds(1, vec![test_build(BuildState::Running)]);
    let head = w.forge.get_pr(1).unwrap().source_commit.unwrap();
    let plan = w.get(&format!("plan?branch=low&pr=1&op=merge&head={head}&how=squash"));
    assert_eq!(plan["schedules"], true, "{plan}");
    commit(&w.work, "new", "late\n", "new work");
    let r = w.post(
        "act",
        json!({"branch":"low", "pr":1, "op":"merge", "how":"squash",
        "message":"reviewed", "fingerprint":plan["fingerprint"]}),
    );
    assert!(
        r.status == 409 && w.forge.asked_to_wait().is_empty(),
        "{} {}, waiting {:?}",
        r.status,
        r.body,
        w.forge.asked_to_wait()
    );
}

/// Pushed, reworded, and then looked at on the phone: it is not offered a Pull, which took the commit off the branch.
/// With a teammate's commit there too it is, and the plan and the answer say what is done.
#[test]
fn a_pull_from_the_phone_keeps_what_was_reworded_here() {
    let w = World::new(false);
    let ops = |page: &Value| {
        let more = page["more"].as_array().unwrap().iter();
        let all = more.chain([&page["op"]]).filter_map(|b| b["op"].as_str().map(str::to_string));
        all.collect::<Vec<_>>()
    };
    sh(&w.work, &["commit", "-q", "--amend", "-m", "Low, said better"]);
    let mine = sh(&w.work, &["rev-parse", "low"]);
    let page = w.get("change?branch=low");
    assert!(!ops(&page).contains(&"pull".into()) && ops(&page).contains(&"push".into()), "{page}");
    // A page read before that asks all the same.
    let stale = w.ask("GET", format!("/v1/plan?branch=low&op=pull&repo={}", w.repo), vec![]);
    assert_eq!(stale.status, 409, "{}", stale.body);
    assert!(stale.body.to_string().contains("low has changed: rewritten, not pushed"), "{}", stale.body);
    let act = |plan: &Value| {
        w.post("act", json!({ "branch": "low", "op": "pull", "fingerprint": plan["fingerprint"] }))
    };
    assert_eq!(
        (act(&json!({ "fingerprint": "of a page read before" })).status, sh(&w.work, &["rev-parse", "low"])),
        (409, mine.clone())
    );

    let origin = sh(&w.work, &["remote", "get-url", "origin"]);
    mate_pushes(Path::new(&origin), "low", ("theirs.txt", "theirs\n"), "A teammate's");
    sh(&w.work, &["fetch", "-q"]);
    let page = w.get("change?branch=low");
    assert!(ops(&page).contains(&"pull".into()), "{page}");
    let plan = w.get("plan?branch=low&op=pull");
    assert_eq!(plan["steps"][1], "Get t’s commit into low", "{plan}");
    assert_eq!(plan["steps"][2], "Keep my 1 commit under theirs, as low was rewritten here", "{plan}");
    let on = |id: &str| plan["ways"].as_array().unwrap().iter().any(|w| w["id"] == id && w["on"] == true);
    assert!(on("both") && !on("theirs"), "{plan}");
    let done = act(&plan);
    assert_eq!(done.status, 200, "{}", done.body);
    assert!(done.body.to_string().contains("Pulled low: got t’s commit"), "{}", done.body);
    assert_eq!(sh(&w.work, &["log", "--format=%s", "main..low"]), "A teammate's\nLow, said better");
    assert_eq!(sh(&w.work, &["rev-parse", "low~1"]), mine);
}

/// Only theirs, picked on the phone: the plan names what leaves, and it is that plan that runs.
#[test]
fn a_pull_from_the_phone_can_take_only_theirs() {
    let w = World::new(false);
    commit(&w.work, "mine.txt", "mine\n", "Not sent yet");
    let origin = sh(&w.work, &["remote", "get-url", "origin"]);
    mate_pushes(Path::new(&origin), "low", ("theirs.txt", "theirs\n"), "A teammate's");
    sh(&w.work, &["fetch", "-q"]);
    let shown = w.get("plan?branch=low&op=pull");
    let plan = w.get("plan?branch=low&op=pull&how=theirs");
    assert_ne!(shown["fingerprint"], plan["fingerprint"], "one is not a yes to the other");
    assert!(plan["notes"].to_string().contains("“Not sent yet”"), "{plan}");
    let act = json!({ "branch": "low", "op": "pull", "fingerprint": plan["fingerprint"], "how": "theirs" });
    let done = w.post("act", act);
    assert_eq!(done.status, 200, "{}", done.body);
    assert_eq!(sh(&w.work, &["rev-parse", "low"]), sh(&w.work, &["rev-parse", "origin/low"]));
    assert!(!done.body.to_string().contains("Push when ready"), "{}", done.body);
}

/// A merge from the phone keeps a base, here and on the host, and its plan says so in the words of the window and the
/// command. `mine`: the branch is here too.
#[test]
fn a_merge_keeps_a_base() {
    const SAYS: &str = "develop stays, because others build on it";
    for (mine, by_life) in [(true, true), (true, false), (false, true), (false, false)] {
        let w = World::new(false);
        let origin = sh(&w.work, &["remote", "get-url", "origin"]);
        w.forge.moves_refs(Path::new(&origin));
        match by_life {
            true => ["old-a", "old-b"].into_iter().for_each(|old| {
                w.forge.create_pr(&opens(old, "develop")).unwrap();
                w.forge.set_state(old, PrState::Merged);
            }),
            false => w.forge.set_shared(&["dev*"]),
        }
        sh(&w.work, &["checkout", "-qb", "develop", "main"]);
        commit(&w.work, "d.txt", "x\n", "Develop");
        sh(&w.work, &["push", "-q", "origin", "develop"]);
        let id = w.forge.create_pr(&opens("develop", "main")).unwrap().id;
        w.forge.set_source_commit("develop", &sh(&w.work, &["rev-parse", "develop"]));
        sh(&w.work, &["checkout", "-q", "low"]);
        if !mine {
            sh(&w.work, &["branch", "-qD", "develop"]);
        }
        let head = sh(&w.work, &["rev-parse", "origin/develop"]);
        let plan = w.get(&format!("plan?branch=develop&pr={id}&op=merge&head={head}"));
        let how = format!("mine {mine}, by its life {by_life}");
        assert_eq!(plan["blocked"], Value::Null, "{how}: {plan}");
        let act = json!({ "branch": "develop", "pr": id, "op": "merge", "fingerprint": plan["fingerprint"] });
        let r = w.post("act", act);
        assert_eq!(r.status, 200, "{how}: {}", r.body);
        assert_eq!(w.forge.get_pr(id).unwrap().state, PrState::Merged, "{how}: {}", r.body);
        let there = sh(&w.work, &["ls-remote", "origin", "refs/heads/develop"]);
        assert!(!there.is_empty(), "{how}: gone from the host: {}", r.body);
        assert_eq!(
            !sh(&w.work, &["branch", "--list", "develop"]).is_empty(),
            mine,
            "{how}: here: {}",
            r.body
        );
        assert!(plan["notes"].to_string().contains(SAYS), "{how}: {}", plan["notes"]);
        assert!(!plan["steps"].to_string().contains("Delete develop"), "{how}: {}", plan["steps"]);
    }
}
