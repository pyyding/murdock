//! A start that cannot reach the host shows what the host said last, says how old it is, and calls nothing
//! unsent that may have a pull request (`docs/ui-flow.md`, "Offline"). Every way a host stays away is run
//! over every kind of branch, with and without something kept.

mod support;

use murdock_core::forge::fake::opens;
use std::path::Path;
use std::sync::Arc;

use murdock_core::config::RepoRef;
use murdock_core::forge::cache::Cached;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::local::LocalForge;
use murdock_core::forge::{
    Build, BuildState, CommentOn, CreatePr, Forge, MergeRequest, NewComment, Posting, PrState, ProviderKind,
    Verdict, post,
};
use murdock_core::git::journal::Recording;
use murdock_core::session::Session;
use murdock_core::stack::{Action, BranchInfo, BranchState, Store, local_prs, merge, track};
use support::{commit, sh};

/// How a host is away: no answer, a broken one, a token it refuses.
const AWAY: [&str; 3] = ["timeout", "503 Service Unavailable", "401 Unauthorized"];
const CALLS: [&str; 6] =
    ["list_open_prs", "pr_for_branch", "prs_for_branches", "get_pr", "comments", "builds"];

/// Branches `sent` (open), `asked` (a teammate's, on the host alone), `merged`, `bare` (pushed, no pull
/// request) and `mine` (never pushed).
struct World {
    _tmp: tempfile::TempDir,
    git: Recording,
    host: Arc<FakeForge>,
    name: String,
    sent: u64,
}

fn world(name: &str) -> World {
    support::own_home();
    let (tmp, work, git) = support::repo();
    let host = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
    for branch in ["sent", "merged", "bare", "mine"] {
        sh(&work, &["checkout", "-q", "-b", branch, "main"]);
        commit(&work, &format!("{branch}.txt"), "x\n", branch);
        track(&git, branch, "main").unwrap();
        if branch != "mine" {
            sh(&work, &["push", "-q", "-u", "origin", branch]);
        }
    }
    let open = |branch: &str| {
        let req = CreatePr { title: format!("Title of {branch}"), ..opens(branch, "main") };
        let id = host.create_pr(&req).unwrap().id;
        host.set_source_commit(branch, &tip(&work, branch));
        id
    };
    let sent = open("sent");
    host.comment(Posting::for_a_test(), sent, "Looks right.", &CommentOn::Change).unwrap();
    let merged = open("merged");
    host.ended(merged, PrState::Merged, &tip(&work, "merged"));
    host.open_as("Ann", "asked", "main");
    World { _tmp: tmp, git, host, name: name.into(), sent }
}

fn tip(work: &Path, branch: &str) -> String {
    sh(work, &["rev-parse", branch])
}

impl World {
    /// The app started now, with nothing in memory.
    fn start(&self) -> Session {
        let repo = RepoRef {
            provider: Some(ProviderKind::Bitbucket),
            workspace: "acme".into(),
            repo: self.name.clone(),
        };
        let forge = Cached::new(self.host.clone())
            .with_backoff(std::time::Duration::ZERO)
            .for_connection(self.name.clone(), &repo);
        Session::over(self.git.clone(), Arc::new(forge)).unwrap()
    }

    fn goes_away(&self, how: &str) {
        for call in CALLS {
            (1..=20).for_each(|nth| self.host.refuse_next(call, nth, how));
        }
    }

    /// It answers again, and a refused token was put right.
    fn comes_back(&self) {
        self.host.forget_failures();
        murdock_core::forge::expiry::clear(&self.name);
    }

    fn list(&self, session: &Session) -> (Vec<BranchInfo>, murdock_core::session::Down) {
        session.branch_states_over(Some(&session.refs().unwrap())).unwrap()
    }
}

fn row<'a>(rows: &'a [BranchInfo], branch: &str) -> &'a BranchInfo {
    rows.iter().find(|r| r.branch == branch).unwrap_or_else(|| panic!("{branch} is not in the list"))
}

/// Each row's branch, its state and its pull request.
fn said(rows: &[BranchInfo]) -> Vec<(String, BranchState, Option<u64>)> {
    let mut all: Vec<_> =
        rows.iter().map(|r| (r.branch.clone(), r.state.clone(), r.pr.as_ref().map(|p| p.id))).collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

#[test]
fn a_start_without_the_host_shows_what_it_said_last_and_heals() {
    for (n, how) in AWAY.into_iter().enumerate() {
        let w = world(&format!("kept-{n}"));
        let (before, down) = w.list(&w.start());
        assert!(down.is_none());
        w.goes_away(how);
        let session = w.start();
        let (rows, down) = w.list(&session);
        let down = down.expect("it is told that the host is away");
        assert!(down.read_at.is_some(), "{how}: how old it is");
        let of =
            |rows: &[BranchInfo]| said(rows).into_iter().filter(|(b, ..)| b != "bare").collect::<Vec<_>>();
        assert_eq!(of(&rows), of(&before), "{how}");
        assert_eq!(row(&rows, "bare").state, BranchState::NotKnown, "{how}: one may have been opened since");
        w.comes_back();
        let (healed, down) = w.list(&session);
        assert!(down.is_none(), "{how}");
        assert_eq!(said(&healed), said(&before), "{how}");
    }
}

#[test]
fn with_nothing_kept_a_pushed_branch_is_not_known_and_never_offered_as_a_new_pull_request() {
    for (n, how) in AWAY.into_iter().enumerate() {
        let w = world(&format!("empty-{n}"));
        w.goes_away(how);
        let session = w.start();
        let (rows, down) = w.list(&session);
        assert_eq!(down.expect("told").read_at, None, "{how}");
        for branch in ["sent", "bare"] {
            assert_eq!(row(&rows, branch).state, BranchState::NotKnown, "{how}: {branch}");
            assert_eq!(row(&rows, branch).action(), None, "{how}: {branch}");
        }
        assert_eq!(row(&rows, "mine").action(), Some(Action::Submit), "git knows it was never sent");
        assert!(session.load_pr_or_last(w.sent).is_err(), "nothing of it was ever read");
        let away = murdock_core::forge::kept::Away::of(session.forge.as_ref());
        let local = local_prs(&w.git, &away, &Store::load(&w.git).unwrap()).unwrap();
        let local: Vec<_> = local.into_iter().map(|l| l.branch).collect();
        assert_eq!(local, ["mine"], "{how}");
    }
}

#[test]
fn a_page_read_before_opens_as_it_was_while_the_host_is_away() {
    for (n, how) in AWAY.into_iter().enumerate() {
        let w = world(&format!("page-{n}"));
        let before = w.start().load_pr(w.sent).unwrap();
        w.goes_away(how);
        let session = w.start();
        let page = session.load_pr_or_last(w.sent).unwrap_or_else(|e| panic!("{how}: {e:#}"));
        assert!(page.last_read.is_some() && before.last_read.is_none());
        assert_eq!((&page.pr.title, page.pr.state), (&before.pr.title, before.pr.state));
        let bodies = |p: &murdock_core::session::PrDetail| {
            p.comments.iter().map(|c| c.body.clone()).collect::<Vec<_>>()
        };
        assert_eq!(bodies(&page), ["Looks right."]);
        assert_eq!(page.diff.files.len(), before.diff.files.len());
        w.comes_back();
        assert_eq!(session.load_pr_or_last(w.sent).unwrap().last_read, None, "{how}: the host's again");
    }
}

/// What a command reads is what the page shows: as it was last read, with its age and the reason.
#[test]
fn a_command_reads_what_was_read_last_and_is_told_why() {
    for (n, how) in AWAY.into_iter().enumerate() {
        let w = world(&format!("read-{n}"));
        w.start().load_pr(w.sent).unwrap();
        let open = |s: &Session| s.of_the_host(|forge| forge.list_open_prs());
        let ids = |prs: &[murdock_core::forge::PullRequest]| prs.iter().map(|p| p.id).collect::<Vec<_>>();
        w.list(&w.start());
        let (before, _) = open(&w.start()).unwrap();
        w.goes_away(how);
        let session = w.start();
        let (now, down) = open(&session).unwrap();
        assert_eq!(ids(&now), ids(&before), "{how}");
        let mut downs = vec![down];
        let (pr, down) = session.pr_or_last(w.sent).unwrap();
        assert_eq!((pr.id, pr.title.as_str()), (w.sent, "Title of sent"), "{how}");
        downs.push(down);
        let (comments, down) = session.comments_or_last(w.sent).unwrap();
        assert_eq!(comments.iter().map(|c| c.body.as_str()).collect::<Vec<_>>(), ["Looks right."], "{how}");
        downs.push(down);
        downs.push(session.load_pr_or_told(w.sent).unwrap().1);
        for down in downs {
            let down = down.expect("told");
            assert!(down.read_at.is_some(), "{how}: how old it is");
            assert_eq!(down.kind.is_credentials(), how.starts_with("401"), "{how}");
        }
        assert!(session.pr_or_last(w.sent + 1).is_err(), "{how}: one never read");

        let never = world(&format!("never-read-{n}"));
        never.goes_away(how);
        assert!(open(&never.start()).is_err(), "{how}: an empty list would say there are none");
    }
}

/// A repository on a host that no connection reads is asked nothing, so what was pushed is not known. One that has
/// no host, only a folder, has nobody to ask.
#[test]
fn with_no_connection_a_pushed_branch_is_not_known_and_in_a_folder_it_is_local() {
    let w = world("unasked");
    for unasked in [true, false] {
        let forge = LocalForge { unasked };
        let session = Session::over(w.git.clone(), Arc::new(forge)).unwrap();
        let (rows, down) = w.list(&session);
        assert!(down.is_none(), "it is no host that is away");
        for branch in ["sent", "bare"] {
            let known = row(&rows, branch).state != BranchState::NotKnown;
            assert_eq!(known, !unasked, "{branch}");
            assert_eq!(row(&rows, branch).action().is_none(), unasked, "{branch}");
        }
        assert_eq!(row(&rows, "mine").action(), Some(Action::Submit));
    }
}

/// The host answered: the pull request is gone, and an old page would hide that.
#[test]
fn an_answer_about_the_pull_request_itself_is_not_read_around() {
    let w = world("gone");
    w.start().load_pr(w.sent).unwrap();
    (1..=5).for_each(|nth| w.host.refuse_next("get_pr", nth, "404 Not Found"));
    assert!(w.start().load_pr_or_last(w.sent).is_err());
}

#[test]
fn a_repository_with_no_checkout_shows_its_last_list_too() {
    let w = world("no-checkout");
    let without = |mut s: Session| {
        s.git = None;
        s
    };
    let (before, _) = without(w.start()).branch_states_over(None).unwrap();
    w.goes_away("timeout");
    let (rows, down) = without(w.start()).branch_states_over(None).unwrap();
    assert!(down.is_some_and(|d| d.read_at.is_some()));
    assert_eq!(said(&rows), said(&before));
    let never = world("no-checkout-never-read");
    never.goes_away("timeout");
    assert!(
        without(never.start()).branch_states_over(None).is_err(),
        "an empty list would say there are none"
    );
}

/// A page read before shows Merge and the verdicts while the host is away. Each reads the pull request again
/// first, so with that refused nothing is sent, though the host would take the write itself.
#[test]
fn nothing_is_decided_on_what_was_read_last() {
    for (n, how) in AWAY.into_iter().enumerate() {
        let w = world(&format!("writes-{n}"));
        let (rows, _) = w.list(&w.start());
        w.start().load_pr(w.sent).unwrap();
        w.goes_away(how);
        let session = w.start();
        let page = session.load_pr_or_last(w.sent).unwrap();
        let head = page.pr.source_commit.clone();
        let (git, forge) = (session.git().unwrap(), session.forge.as_ref());
        let before = w.host.writes();

        let ask = MergeRequest { head: head.clone(), ..MergeRequest::default() };
        let one = merge::one(session.git().ok(), forge, (w.sent, "main"), &ask, None, false).one();
        assert!(one.is_err(), "{how}: merged");
        let planned = merge::plan_as(git, forge, &rows, "sent", merge::Commits::Every);
        if let Ok(plan) = planned.as_ref().map_err(|_| ()) {
            let ran = merge::run_as(&w.git, forge, plan, false);
            assert!(ran.is_err() || ran.is_ok_and(|r| r.stopped.is_some()), "{how}: merged the stack");
        }
        for verdict in [Some(Verdict::Approve), Some(Verdict::RequestChanges), None] {
            assert!(session.answer(w.sent, verdict, head.as_deref()).is_err(), "{how}: {verdict:?}");
        }
        let words = NewComment::general("Late.");
        assert!(session.post(w.sent, &words, post::Before::Unread).is_err(), "{how}: commented");

        assert_eq!(w.host.writes(), before, "{how}");
        for call in ["merge", "approve", "unapprove", "request_changes", "unrequest_changes"] {
            assert_eq!(w.host.calls(call), 0, "{how}: {call}");
        }
        assert_eq!(w.host.pr("sent").state, PrState::Open, "{how}");
    }
}

/// What is not known is said whatever else a branch's state says first, here that its parent moved.
#[test]
fn a_branch_that_needs_a_restack_is_not_known_either() {
    let w = world("restack");
    let work = w.git.root().to_path_buf();
    sh(&work, &["checkout", "-q", "-b", "over", "sent"]);
    commit(&work, "over.txt", "x\n", "over");
    track(&w.git, "over", "sent").unwrap();
    sh(&work, &["push", "-q", "-u", "origin", "over"]);
    sh(&work, &["checkout", "-q", "sent"]);
    commit(&work, "more.txt", "x\n", "more");
    w.goes_away("timeout");
    let (rows, _) = w.list(&w.start());
    assert_eq!(row(&rows, "over").state, BranchState::NeedsUpdate);
    assert!(row(&rows, "over").pr_not_known());
    assert!(!row(&rows, "mine").pr_not_known());
}

/// A process that asks only for the open ones, or that cannot read the builds, writes over nothing it did not read.
#[test]
fn what_was_kept_stays_until_it_is_read_again() {
    let w = world("stays");
    let failed = Build::new("ci", BuildState::Failed);
    w.host.set_builds(w.sent, vec![failed]);
    let (before, _) = w.list(&w.start());
    assert_eq!(row(&before, "merged").state, BranchState::Merged);
    w.start().load_pr(w.sent).unwrap();

    w.start().forge.list_open_prs().unwrap();
    (1..=5).for_each(|nth| w.host.refuse_next("builds", nth, "timeout"));
    let _ = w.start().load_pr(w.sent);

    w.goes_away("timeout");
    let (rows, _) = w.list(&w.start());
    assert_eq!(row(&rows, "merged").state, BranchState::Merged);
    let page = w.start().load_pr_or_last(w.sent).unwrap();
    assert_eq!(page.builds.len(), 1, "the failed build");
}

/// What was read last may be older than what a branch here has followed since.
#[test]
fn an_old_answer_moves_no_branch() {
    let w = world("old-answer");
    let work = w.git.root().to_path_buf();
    sh(&work, &["push", "-q", "origin", "main:refs/heads/release"]);
    sh(&work, &["fetch", "-q"]);
    let onto = |rows: &[BranchInfo]| row(rows, "sent").parent.clone().unwrap();
    assert_eq!(onto(&w.list(&w.start()).0), "main");
    murdock_core::stack::sync(&w.git, &*w.host).unwrap();
    w.host.set_destination("sent", "release");
    murdock_core::stack::sync(&w.git, &*w.host).unwrap();
    w.goes_away("timeout");
    assert_eq!(onto(&w.list(&w.start()).0), "release");
}
