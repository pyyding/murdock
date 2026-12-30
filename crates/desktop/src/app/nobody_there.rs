//! With nobody at the window the host is asked nothing by itself (`Main::attended`), and once somebody is back the list
//! catches up at once, once. What a command here wrote is read at once all the same, and a burst of them once.

use super::detail::read::follows_writes::page_up;
use super::line_written_on::git;
use super::{Load, Main};
use gpui::{Entity, TestAppContext, VisualTestContext};
use murdock_core::forge::cache::Cached;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Build, BuildState, Forge as _};
use murdock_core::git::Git;
use murdock_core::git::journal::{self, recorded};
use murdock_core::link::By;
use murdock_core::session::Session;
use murdock_core::stack::BranchState;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::time::Duration;

fn commit(at: &Path, says: &str) {
    git(at, &["-c", "user.name=a", "-c", "user.email=a@x", "commit", "-q", "--allow-empty", "-m", says], "");
}

pub(super) struct Desk<'a> {
    pub(super) main: Entity<Main>,
    pub(super) cx: &'a mut VisualTestContext,
    pub(super) fake: Arc<FakeForge>,
    pub(super) dir: tempfile::TempDir,
    clock: Arc<AtomicU64>,
}

/// The page of a pull request whose build runs, in front of a list that was read, of a repository with a branch `work`.
pub(super) fn desk(cx: &mut TestAppContext) -> Desk<'_> {
    let (main, cx, fake, id, dir) = page_up(cx);
    commit(dir.path(), "first");
    git(dir.path(), &["checkout", "-q", "-b", "work"], "");
    commit(dir.path(), "work 0");
    let mut running: Vec<Build> = fake.builds(id).unwrap();
    running.iter_mut().for_each(|b| b.state = BuildState::Running);
    fake.set_builds(id, running);
    let clock = Arc::new(AtomicU64::new(10_000));
    let read = clock.clone();
    let forge = Arc::new(Cached::new(fake.clone()).with_clock(move || read.load(SeqCst)));
    let session = Session::over(Git::open(dir.path()).unwrap(), forge).unwrap();
    main.update(cx, |m, cx| {
        m.repos[0].session = Arc::new(session);
        m.home.top = vec![0];
        m.reload_repo(0, cx);
    });
    let mut desk = Desk { main, cx, fake, dir, clock };
    desk.settle();
    assert!(desk.says("work 0"), "the list was read");
    desk
}

impl Desk<'_> {
    pub(super) fn settle(&mut self) {
        for _ in 0..20 {
            self.cx.run_until_parked();
            self.cx.executor().advance_clock(Duration::from_millis(20));
        }
        self.cx.run_until_parked();
    }

    /// `secs` of the two-second watch.
    fn watch(&mut self, secs: u64) {
        for _ in 0..secs / 2 {
            let probe = self.main.read_with(self.cx, |m, _| m.watch_probe());
            self.main.update(self.cx, |m, cx| {
                m.repos[0].outside.rested();
                m.watched(probe.look(), cx)
            });
            self.clock.fetch_add(2, SeqCst);
            self.cx.executor().advance_clock(Duration::from_secs(2));
            self.cx.run_until_parked();
        }
        self.settle();
    }

    fn active(&mut self, active: bool) {
        self.main.update(self.cx, |m, cx| m.window_turned(active, cx));
        self.settle();
    }

    /// Whether a row of the list has `subject` for its newest commit.
    fn says(&mut self, subject: &str) -> bool {
        self.has(|r| r.subject == subject)
    }

    fn lists_branch(&mut self, branch: &str) -> bool {
        self.has(|r| r.branch == branch)
    }

    fn has(&mut self, is: impl Fn(&murdock_core::stack::BranchInfo) -> bool) -> bool {
        self.main.read_with(self.cx, |m, _| m.repos[0].read.ready().is_some_and(|rows| rows.iter().any(is)))
    }

    /// A command that ran in the repository tells the window what it wrote.
    fn command(&mut self) {
        let at = By::Command(Some(self.dir.path().to_path_buf()));
        self.main.update(self.cx, |m, cx| m.sync_from_outside("pr", &at, cx));
        self.cx.run_until_parked();
    }

    fn lists(&self) -> usize {
        ["list_open_prs", "prs_updated_since"].map(|c| self.fake.calls(c)).iter().sum()
    }

    /// An hour of an agent at work: a commit each minute, and a command that tells the window every so many.
    fn hour(&mut self, name: &str, command: Option<usize>) -> usize {
        let before = self.fake.calls_in_all();
        for minute in 0..60 {
            commit(self.dir.path(), &format!("{name} {minute}"));
            self.watch(60);
            if command.is_some_and(|every| minute % every == 0) {
                self.command();
            }
        }
        self.fake.calls_in_all() - before
    }
}

/// A refresh with a page up reads that page and its repository; one that a failed read offers reads them all.
#[gpui::test]
fn a_refresh_of_a_page_leaves_the_other_repositories_alone(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    let (other, there) = (
        Arc::new(FakeForge::new(murdock_core::forge::ProviderKind::Bitbucket)),
        tempfile::tempdir().unwrap(),
    );
    git(there.path(), &["init", "-q", "-b", "main"], "");
    commit(there.path(), "first");
    let session =
        Session::over(Git::open(there.path()).unwrap(), Arc::new(Cached::new(other.clone()))).unwrap();
    desk.main.update(desk.cx, |m, _| {
        m.repos.push(crate::app::Repo::of(Arc::new(session)));
        m.home.top = vec![0, 1];
    });
    let mine = desk.fake.calls("get_pr");
    desk.main.update(desk.cx, |m, cx| m.refresh_front(cx));
    desk.settle();
    assert!(desk.fake.calls("get_pr") > mine, "the page was read");
    assert_eq!(other.calls_in_all(), 0, "nothing of another repository");
    desk.main.update(desk.cx, |m, cx| m.refresh_front_and_list(cx));
    desk.settle();
    assert!(other.calls_in_all() > 0);
}

#[gpui::test]
fn an_hour_with_nobody_there_asks_the_host_nothing(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    desk.active(true);
    let there = desk.hour("there", Some(10));
    desk.active(false);
    let away = desk.hour("away", None);
    assert!(there > 0);
    assert_eq!(away, 0, "nobody is there");
    assert!(desk.says("away 59"), "the commits made here are in the list all the same");
    desk.main.read_with(desk.cx, |m, _| {
        let Load::Ready(rows) = &m.repos[0].read.state else { panic!("it is read") };
        assert!(rows.iter().any(|r| r.pr.is_some()), "with the pull requests last heard of");
        assert!(!rows.iter().any(|r| r.pr_not_known()));
    });
}

/// A teammate's pull request is there as soon as somebody is back, for one read of the list, and it is not read again.
#[gpui::test]
fn the_list_catches_up_at_once_and_once(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    desk.active(false);
    desk.hour("away", None);
    desk.fake.open_as("bo", "theirs", "main");
    desk.watch(60);
    assert!(!desk.lists_branch("theirs"));
    let before = desk.lists();
    desk.active(true);
    assert!(desk.lists_branch("theirs"), "caught up at once");
    let read = desk.lists();
    assert_eq!(read - before, 1);
    desk.watch(20);
    assert_eq!(desk.lists(), read, "and once");
}

/// The window stands beside a terminal: the pull request that a command opened there is in the list some seconds later.
#[gpui::test]
fn what_a_command_wrote_is_read_at_once_and_a_burst_once(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    desk.active(false);
    desk.watch(60);
    let long_ago = std::time::Instant::now().checked_sub(Duration::from_secs(60));
    desk.main.update(desk.cx, |m, _| m.repos[0].read.last_begun = long_ago);
    let before = desk.lists();
    for n in 0..8 {
        desk.fake.open_as("ann", &format!("opened-{n}"), "main");
        desk.command();
        desk.cx.executor().advance_clock(Duration::from_secs(1));
        desk.cx.run_until_parked();
    }
    assert_eq!(desk.lists(), before, "the burst goes on");
    desk.watch(4);
    assert!(desk.lists_branch("opened-0") && desk.lists_branch("opened-7"));
    assert_eq!(desk.lists() - before, 1);

    // The next one waits for its turn, and is not lost.
    desk.fake.open_as("ann", "later", "main");
    desk.command();
    desk.watch(20);
    assert!(!desk.lists_branch("later"));
    desk.watch(20);
    assert!(desk.lists_branch("later"));
    assert_eq!(desk.lists() - before, 2);

    // One that ran elsewhere wrote nothing the window shows.
    let other = tempfile::tempdir().unwrap();
    let at = By::Command(Some(other.path().to_path_buf()));
    let before = desk.fake.calls_in_all();
    desk.main.update(desk.cx, |m, cx| m.sync_from_outside("pr", &at, cx));
    desk.watch(60);
    assert_eq!(desk.fake.calls_in_all(), before);
}

/// Somebody who comes back does not wait for the read that a command's write is due.
#[gpui::test]
fn a_write_that_waits_for_its_read_is_read_once_somebody_is_back(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    for (what, reads) in [("pr", 1), ("config", 1)] {
        desk.active(false);
        desk.watch(60);
        let before = desk.lists();
        let at = By::Command(Some(desk.dir.path().to_path_buf()));
        desk.main.update(desk.cx, |m, cx| {
            m.repos[0].read.last_begun = Some(std::time::Instant::now());
            m.sync_from_outside(what, &at, cx)
        });
        desk.settle();
        assert_eq!(desk.lists(), before, "{what} waits");
        desk.active(true);
        assert_eq!(desk.lists() - before, reads, "{what}");
        desk.watch(40);
        assert_eq!(desk.lists() - before, reads, "{what} is read once");
    }
}

/// An agent that runs commands all night does not use up what the host allows in an hour.
#[gpui::test]
fn commands_all_the_time_read_about_twice_a_minute_at_most(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    desk.active(false);
    let lists = desk.lists();
    for _ in 0..300 {
        desk.command();
        desk.watch(2);
    }
    assert!((10..=21).contains(&(desk.lists() - lists)), "{} in ten minutes", desk.lists() - lists);
    let hour = desk.hour("minute", Some(1));
    assert!(hour <= 300, "{hour} requests");
}

/// What a person asks for by name is read whoever is there, and a merge card left open asks nothing.
#[gpui::test]
fn asking_by_name_reads_and_an_open_card_waits(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    desk.active(true);
    desk.main.update(desk.cx, |m, cx| m.open_merge_preview(cx));
    desk.settle();
    desk.active(false);
    let before = desk.fake.calls_in_all();
    desk.watch(600);
    assert_eq!(desk.fake.calls_in_all(), before, "the card waits");
    desk.main.update(desk.cx, |m, cx| m.sync_from_outside("pr", &By::Person, cx));
    desk.settle();
    assert!(desk.fake.calls_in_all() > before);
}

/// The tests of a pull request are a page of it too, and rows that a write left outdated wait like the rest.
#[gpui::test]
fn no_page_and_no_outdated_row_asks(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    desk.active(true);
    desk.main.update(desk.cx, |m, cx| {
        let of = m.reading.detail_key.clone().unwrap().change();
        m.open_kind(of, murdock_core::review::kinds::Kind::Tests, cx);
    });
    desk.settle();
    desk.active(false);
    let before = desk.fake.calls_in_all();
    desk.main.update(desk.cx, |m, _| {
        m.repos[0].read.reading = super::Reading::OutdatedByWrite;
        m.repos[0].read.last_begun = std::time::Instant::now().checked_sub(super::PLACEHOLDER_DEADLINE);
    });
    desk.settle();
    commit(desk.dir.path(), "after the write");
    desk.watch(20);
    assert_eq!(desk.fake.calls_in_all(), before);
    assert!(desk.says("after the write"));
}

/// A teammate's push to a branch of mine is on its row after one refresh, whoever began it, with no page read and no
/// look at the folder after it.
#[gpui::test]
fn one_refresh_shows_a_teammates_push(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    let theirs = tempfile::tempdir().unwrap();
    git(theirs.path(), &["init", "-q", "--bare", "-b", "main"], "");
    git(desk.dir.path(), &["remote", "add", "origin", &theirs.path().display().to_string()], "");
    git(desk.dir.path(), &["push", "-q", "-u", "origin", "main", "work"], "");
    let mine = murdock_core::forge::CreatePr {
        source_branch: "work".into(),
        destination_branch: "main".into(),
        title: "Work".into(),
        description: String::new(),
        draft: false,
        stays: false,
    };
    desk.fake.create_pr(&mine).unwrap();
    let state = |desk: &mut Desk| {
        desk.main.read_with(desk.cx, |m, _| match &m.repos[0].read.state {
            Load::Ready(rows) => rows.iter().find(|r| r.branch == "work").map(|r| r.state.clone()),
            _ => None,
        })
    };
    let refresh = |desk: &mut Desk| {
        desk.main.update(desk.cx, |m, cx| m.refresh(cx));
        desk.settle();
    };
    let pushes = |n: usize| {
        let who = ["-c", "user.name=carla", "-c", "user.email=c@x"];
        let words = ["commit-tree", "work^{tree}", "-p", "work", "-m", &format!("theirs {n}")];
        let new = git(theirs.path(), &[&who[..], &words[..]].concat(), "");
        git(theirs.path(), &["update-ref", "refs/heads/work", new.trim()], "");
    };
    refresh(&mut desk);
    assert_eq!(state(&mut desk), Some(BranchState::Open { approved: false, draft: false }));
    pushes(1);
    refresh(&mut desk);
    assert_eq!(state(&mut desk), Some(BranchState::Behind { by: 1 }), "asked for");

    pushes(2);
    let hour = std::time::Instant::now().checked_sub(Duration::from_secs(3600));
    desk.main.update(desk.cx, |m, cx| {
        m.repos[0].read.settled = hour;
        m.window.window_active = true;
        m.check_idle(cx);
    });
    desk.settle();
    assert_eq!(state(&mut desk), Some(BranchState::Behind { by: 2 }), "by itself");

    // A page that is opened fetches it, and the rows follow what it brought.
    pushes(3);
    git(desk.dir.path(), &["fetch", "-q", "origin"], "");
    desk.main.update(desk.cx, |m, _| m.repos[0].outside.own_read());
    let probe = desk.main.read_with(desk.cx, |m, _| m.watch_probe());
    desk.main.update(desk.cx, |m, cx| m.watched(probe.look(), cx));
    desk.settle();
    assert_eq!(state(&mut desk), Some(BranchState::Behind { by: 3 }), "with a page");
}

/// A page read ahead asks origin, and git notes a fetch that fails too. That is no change to read the rows again for,
/// which would read the page ahead again, and so on for as long as origin is away.
#[gpui::test]
fn a_page_read_ahead_while_origin_is_away_reads_no_rows_again(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    desk.active(true);
    let theirs = desk.fake.open_as("bo", "theirs", "main");
    let asked = desk.dir.path().join(".git/asked");
    let away = format!("echo >>'{}'; exit 1;", asked.display());
    git(desk.dir.path(), &["remote", "add", "origin", "/nowhere/at/all"], "");
    git(desk.dir.path(), &["config", "remote.origin.uploadpack", &away], "");
    desk.main.update(desk.cx, |m, cx| m.reload_repo(0, cx));
    desk.settle();
    let begun = |desk: &mut Desk| desk.main.read_with(desk.cx, |m, _| m.repos[0].read.last_begun);
    let before = begun(&mut desk);
    desk.main.update(desk.cx, |m, cx| m.warm(0, vec![super::tabs::Warm::Pr(theirs)], cx));
    desk.settle();
    assert!(asked.exists(), "origin was asked");
    desk.watch(10);
    assert!(begun(&mut desk) == before, "its rows were read again");
}

/// A page that was opened fetches, and in the same moment an agent puts a branch on another parent.
#[gpui::test]
fn a_new_parent_is_seen_while_a_page_fetches(cx: &mut TestAppContext) {
    let mut desk = desk(cx);
    desk.active(true);
    let track = |desk: &Desk, on: &str| {
        let git = Git::open(desk.dir.path()).unwrap();
        recorded(&git, journal::By::Command, "track", |git| murdock_core::stack::track(git, "work", on))
            .unwrap()
            .0
            .unwrap();
    };
    git(desk.dir.path(), &["branch", "under", "work^"], "");
    track(&desk, "main");
    desk.watch(10);
    assert!(desk.has(|r| r.branch == "work" && r.parent.as_deref() == Some("main")));
    desk.main.update(desk.cx, |m, _| {
        m.repos[0].outside.rested();
        m.repos[0].outside.own_read()
    });
    // Two writes within one tick of the file system's clock are one to the watch.
    std::thread::sleep(Duration::from_millis(20));
    track(&desk, "under");
    let probe = desk.main.read_with(desk.cx, |m, _| m.watch_probe());
    desk.main.update(desk.cx, |m, cx| m.watched(probe.look(), cx));
    desk.watch(10);
    assert!(desk.has(|r| r.branch == "work" && r.parent.as_deref() == Some("under")));
}
