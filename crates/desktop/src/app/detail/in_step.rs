//! The law of what a write shows (`docs/optimistic.md`, "In step"): in the update that says what it did, the row, the
//! tab, the page's head, its first button and its side column are what they are once everything is read. Nothing is
//! read between the two here: a test runs one step at a time, and looks at the first where the write is over.

use crate::app::flowcard::Work;
use crate::app::line_written_on::git;
use crate::app::ops::StackOp;
use crate::app::ops::asked_merge_wiring as wiring;
use crate::app::tabs::DetailKey;
use crate::app::{Load, Main};
use gpui::{Entity, TestAppContext, VisualTestContext};
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Build, BuildState};
use murdock_core::git::Git;
use std::sync::Arc;

struct World {
    main: Entity<Main>,
    fake: Arc<FakeForge>,
    git: Git,
    dir: tempfile::TempDir,
}

/// What a person sees that has to agree.
type Row = (String, Option<u64>, String, String, Option<String>);

#[derive(Debug, Default, Clone, PartialEq)]
struct Seen {
    front: Option<DetailKey>,
    tabs: Vec<DetailKey>,
    title: String,
    from_to: String,
    author: String,
    description: String,
    state: Option<murdock_core::forge::PrState>,
    reviewers: Vec<String>,
    buttons: Vec<String>,
    unpushed: Vec<String>,
    /// Where the parts of the page stand.
    places: Vec<(&'static str, Option<(i32, i32)>)>,
    rows: Vec<Row>,
}

const PLACES: [&str; 6] = [
    "side-heading Reviewers",
    "side-heading Stack",
    "side-heading Merge rules",
    "side-heading Builds",
    "side-heading Code",
    "button view-code",
];

const WHO: [&str; 4] = ["-c", "user.name=T", "-c", "user.email=t@example.com"];

impl Seen {
    /// Where the two are not the same. A page that is only now opened has nothing yet. What code a pull request has is
    /// the host's to say, and comes with the page: `code` where git here knows it.
    fn apart(&self, read: &Seen, code: bool) -> Vec<String> {
        let places = |s: &Seen| {
            let of =
                |(part, _): &&(&str, _)| code || !["side-heading Code", "button view-code"].contains(part);
            format!("{:?}", s.places.iter().filter(of).collect::<Vec<_>>())
        };
        let page = |s: &Seen| {
            let words =
                format!("{:?}", (&s.title, &s.from_to, &s.author, &s.description, &s.state, &s.reviewers));
            [words, format!("{:?}", s.buttons), format!("{:?}", s.unpushed), places(s)]
        };
        let around = |s: &Seen| [format!("{:?}", (&s.front, &s.tabs)), format!("{:?}", s.rows)];
        let pages = page(self).into_iter().zip(page(read)).filter(|_| !self.title.is_empty());
        let all = around(self).into_iter().zip(around(read)).chain(pages);
        all.filter(|(said, then)| said != then)
            .map(|(said, then)| format!("{said}\n  and then {then}"))
            .collect()
    }
}

/// All that was asked for lands. The rows are looked for every few milliseconds.
fn settles(cx: &mut VisualTestContext) {
    for _ in 0..12 {
        cx.run_until_parked();
        cx.executor().advance_clock(std::time::Duration::from_millis(20));
    }
    cx.run_until_parked();
}

impl World {
    /// `one` and `two` on it are mine and here alone; `main` is on origin.
    fn new(cx: &mut TestAppContext) -> (Self, &mut VisualTestContext) {
        let (main, cx, fake, _, dir) = wiring::window(cx);
        let here = wiring::stacked_here(&dir, &["one", "two"]);
        let bare = dir.path().join("origin.git");
        let w = Self { main, fake, git: here, dir };
        w.sh(&["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
        w.sh(&["remote", "add", "origin", bare.to_str().unwrap()]);
        w.sh(&["push", "-q", "origin", "main"]);
        w.fake.moves_refs(&bare);
        // Files for the code to have, and another pull request to read before.
        w.commits("one", "first.rs");
        w.sh(&["rebase", "-q", "one", "two"]);
        w.commits("two", "second.rs");
        w.sh(&["checkout", "-q", "-b", "feat", "main"]);
        w.commits("feat", "other.rs");
        w.sh(&["push", "-q", "origin", "feat"]);
        w.sh(&["checkout", "-q", "two"]);
        w.fake.set_source_commit("feat", &w.git.rev_parse("feat").unwrap());
        w.fake.require("approvals=1;builds");
        w.main.update(cx, |m, _| {
            m.settings = None;
            m.nav.place = crate::app::selector::Place::repo(0);
            m.home.top = vec![0];
        });
        w.reads(cx);
        // The room of what a host says last is that of the page read before.
        w.opens("feat", cx);
        w.closes(cx);
        (w, cx)
    }

    fn sh(&self, args: &[&str]) {
        git(self.dir.path(), &[&WHO, args].concat(), "");
    }

    /// Another commit on `branch`, with a file of its own.
    fn commits(&self, branch: &str, file: &str) {
        self.sh(&["checkout", "-q", branch]);
        std::fs::write(self.dir.path().join(file), file).unwrap();
        self.sh(&["add", file]);
        self.sh(&["commit", "-q", "-m", file]);
    }

    /// The rows are read, host and all.
    fn reads(&self, cx: &mut VisualTestContext) {
        self.main.update(cx, |m, cx| m.read_repo_again(0, cx));
        settles(cx);
    }

    fn closes(&self, cx: &mut VisualTestContext) {
        self.main.update(cx, |m, cx| m.close_tabs_where(|_| true, cx));
        settles(cx);
    }

    fn opens(&self, branch: &str, cx: &mut VisualTestContext) {
        self.main.update(cx, |m, cx| {
            let info = m.info_of(0, branch).unwrap_or_else(|| panic!("no row of {branch}")).clone();
            m.open_key(DetailKey::of_info(0, &info), cx);
        });
        settles(cx);
    }

    /// Mine and open on the host, each onto the one under it.
    fn published(&self, cx: &mut VisualTestContext) {
        self.begins(cx, |m, cx| m.propose(0, Work::PushStack { top: "two".into() }, cx));
        settles(cx);
        for (branch, onto) in [("one", "main"), ("two", "one")] {
            assert!(self.fake.calls("create_pr") == 2, "{}", self.last_said(cx));
            let pr = self.fake.pr(branch);
            assert_eq!(pr.destination_branch, onto);
            let passed = Build::new("ci", BuildState::Passed);
            self.fake.set_builds(pr.id, vec![passed]);
        }
        self.closes(cx);
        self.reads(cx);
    }

    fn last_said(&self, cx: &mut VisualTestContext) -> String {
        self.main.read_with(cx, |m, _| {
            m.history.activity.iter().map(|a| a.text.to_string()).collect::<Vec<_>>().join(" | ")
        })
    }

    fn seen(&self, cx: &mut VisualTestContext) -> Seen {
        let at = |p: gpui::Bounds<gpui::Pixels>| (f32::from(p.left()) as i32, f32::from(p.top()) as i32);
        let places = PLACES.map(|part| (part, cx.debug_bounds(part).map(at))).to_vec();
        self.main.update(cx, |m, cx| {
            let mut rows: Vec<_> =
                m.home.infos(0).unwrap().into_iter().filter(|i| i.branch != "feat").collect();
            rows.sort_by(|a, b| a.branch.cmp(&b.branch));
            let rows = rows
                .iter()
                .map(|i| {
                    let head = i.facts.head.clone();
                    let id = i.pr.as_ref().map(|p| p.id);
                    (i.branch.clone(), id, format!("{:?}", i.state), i.title.clone(), head)
                })
                .collect();
            let tabs = m.tabs.iter().map(|t| t.key.clone()).collect();
            let front = m.reading.detail_key.clone();
            if front.is_none() {
                return Seen { tabs, rows, ..Seen::default() };
            }
            let Some(Load::Ready(c)) = m.reading.detail() else {
                return Seen { front, tabs, rows, ..Seen::default() };
            };
            let push = m.push_view(0, c);
            Seen {
                front,
                tabs,
                rows,
                places,
                title: c.title().to_string(),
                from_to: c.subtitle().to_string(),
                author: c.author.to_string(),
                description: c.description.to_string(),
                state: c.pr.as_ref().map(|p| p.state),
                reviewers: c.pr.iter().flat_map(|p| &p.reviewers).map(|r| r.name.clone()).collect(),
                buttons: m.change_bits(c, &crate::theme::GITHUB_DARK, cx).named,
                unpushed: c
                    .commits
                    .iter()
                    .filter(|r| c.commit_unpushed(r, &push))
                    .map(|r| r.commit.message.subject.clone())
                    .collect(),
            }
        })
    }

    /// `press`, and the button of the window that shows its plan, where it has one.
    fn begins(&self, cx: &mut VisualTestContext, press: impl FnOnce(&mut Main, &mut gpui::Context<Main>)) {
        self.main.update(cx, |m, cx| press(m, cx));
        if !self.main.read_with(cx, |m, _| m.ops.any()) {
            settles(cx);
            self.main.update(cx, |m, cx| m.run_card(cx));
        }
        assert!(self.main.read_with(cx, |m, _| m.ops.any()), "it runs: {}", self.last_said(cx));
    }

    /// `press`, and what is seen in the update that ends it and once all is read.
    fn goes(
        &self,
        cx: &mut VisualTestContext,
        press: impl FnOnce(&mut Main, &mut gpui::Context<Main>),
    ) -> (Seen, Seen) {
        let said = self.main.read_with(cx, |m, _| m.history.activity.len());
        self.begins(cx, press);
        while self.main.read_with(cx, |m, _| m.ops.any()) {
            assert!(cx.executor().tick(), "it ends");
        }
        assert!(self.main.read_with(cx, |m, _| m.history.activity.len()) > said, "it is told");
        let told = self.seen(cx);
        settles(cx);
        // What is offered over the page is somebody else's commits.
        assert!(self.main.read_with(cx, |m, _| m.reading.moved_on.is_none()), "it knows its own write");
        (told, self.seen(cx))
    }
}

type Press = fn(&World, &mut Main, &mut gpui::Context<Main>);

struct Action {
    name: &'static str,
    /// Whether `one` and `two` have pull requests before.
    published: bool,
    /// What makes there something to do.
    before: fn(&World),
    /// The branches with a page, the last in front.
    pages: &'static [&'static str],
    press: Press,
}

fn op(m: &mut Main, op: StackOp, cx: &mut gpui::Context<Main>) {
    m.stack_op(0, op, cx);
}

fn pushes(m: &mut Main, branch: &str, onto: Option<&str>, stack: bool, cx: &mut gpui::Context<Main>) {
    match stack {
        true => m.propose(0, Work::PushStack { top: branch.into() }, cx),
        false => m.submit_local(0, (branch.to_string(), onto.map(str::to_string)), false, cx),
    }
}

/// A write that is not here yet is a line more.
const ACTIONS: &[Action] = &[
    Action {
        name: "create one",
        published: false,
        before: |_| {},
        pages: &["one"],
        press: |_, m, cx| pushes(m, "one", Some("main"), false, cx),
    },
    Action {
        name: "create one with a tab behind",
        published: false,
        before: |_| {},
        pages: &["one", "two"],
        press: |_, m, cx| pushes(m, "one", Some("main"), false, cx),
    },
    Action {
        name: "create one from the list",
        published: false,
        before: |_| {},
        pages: &[],
        press: |_, m, cx| pushes(m, "one", Some("main"), false, cx),
    },
    Action {
        name: "create a stack",
        published: false,
        before: |_| {},
        pages: &["one", "two"],
        press: |_, m, cx| pushes(m, "two", None, true, cx),
    },
    Action {
        name: "push",
        published: true,
        before: |w| w.commits("two", "more"),
        pages: &["one", "two"],
        press: |_, m, cx| pushes(m, "two", None, false, cx),
    },
    Action {
        name: "force push",
        published: true,
        before: |w| w.sh(&["commit", "-q", "--amend", "--allow-empty", "-m", "two, better"]),
        pages: &["two"],
        press: |_, m, cx| pushes(m, "two", None, false, cx),
    },
    Action {
        name: "push a stack",
        published: true,
        before: |w| {
            w.commits("one", "more");
            w.sh(&["rebase", "-q", "one", "two"]);
        },
        pages: &["one", "two"],
        press: |_, m, cx| pushes(m, "two", None, true, cx),
    },
    Action {
        name: "restack a draft",
        published: false,
        before: |w| w.commits("one", "more"),
        pages: &["two"],
        press: |_, m, cx| op(m, StackOp::Update("two".into()), cx),
    },
    Action {
        name: "restack",
        published: true,
        before: |w| w.commits("one", "more"),
        pages: &["two"],
        press: |_, m, cx| op(m, StackOp::Update("two".into()), cx),
    },
    Action {
        name: "restack the one under it",
        published: true,
        before: |w| {
            w.commits("main", "more");
            w.sh(&["push", "-q", "origin", "main"]);
        },
        pages: &["two"],
        press: |_, m, cx| op(m, StackOp::Update("one".into()), cx),
    },
    Action {
        name: "sync",
        published: true,
        before: |w| {
            w.commits("main", "more");
            w.sh(&["push", "-q", "origin", "main"]);
        },
        pages: &["one"],
        press: |_, m, cx| m.sync_pr(0, "one".into(), cx),
    },
    Action {
        name: "fold",
        published: true,
        before: |_| {},
        pages: &["one", "two"],
        press: |w, m, cx| {
            let plan = murdock_core::stack::fold::plan(&w.git, w.fake.as_ref(), "two").unwrap();
            m.run_fold(0, plan, None, cx);
        },
    },
    Action {
        name: "pull",
        published: true,
        before: |w| {
            w.commits("two", "more");
            w.sh(&["push", "-q", "origin", "two"]);
            w.sh(&["reset", "-q", "--hard", "HEAD~1"]);
        },
        pages: &["two"],
        press: |_, m, cx| op(m, StackOp::Pull { branch: "two".into(), take: None }, cx),
    },
    Action {
        name: "put a draft on another",
        published: false,
        before: |w| w.sh(&["rebase", "-q", "--onto", "main", "one", "two"]),
        pages: &["two"],
        press: |_, m, cx| op(m, StackOp::Retrack { branch: "two".into(), parent: "main".into() }, cx),
    },
    Action {
        name: "rename a draft",
        published: false,
        before: |_| {},
        pages: &["one", "two"],
        press: |w, m, cx| {
            let (from, to) = ("one".to_string(), "uno".to_string());
            let plan = murdock_core::stack::rename::plan(&w.git, Some(w.fake.as_ref()), &from, &to).unwrap();
            op(m, StackOp::Rename { from, to, approved: Some(Box::new(plan)) }, cx);
        },
    },
];

#[gpui::test]
fn what_is_shown_is_in_step_with_what_is_said(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for action in ACTIONS {
        let (w, cx) = World::new(cx);
        if action.published {
            w.published(cx);
        }
        (action.before)(&w);
        w.reads(cx);
        action.pages.iter().for_each(|branch| w.opens(branch, cx));
        let was = w.seen(cx);
        let (told, read) = w.goes(cx, |m, cx| (action.press)(&w, m, cx));
        assert!(read.title.is_empty() || read.places.iter().any(|(_, at)| at.is_some()), "the page is drawn");
        if was == read {
            wrong.push(format!("{}: it did nothing: {}", action.name, w.last_said(cx)));
        }
        wrong.extend(
            told.apart(&read, !action.published).into_iter().map(|line| format!("{}: {line}", action.name)),
        );
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

/// Where git here takes longer than the words wait, what it says is shown as soon as it is there: before the read that
/// asks the host has landed, which waits here for a clock that stands still.
#[gpui::test]
fn what_git_says_late_waits_for_no_host(cx: &mut TestAppContext) {
    let late = ["restack a draft", "restack", "sync", "pull", "put a draft on another", "rename a draft"];
    let mut wrong = Vec::new();
    for action in ACTIONS.iter().filter(|a| late.contains(&a.name)) {
        let (w, cx) = World::new(cx);
        if action.published {
            w.published(cx);
        }
        (action.before)(&w);
        w.reads(cx);
        action.pages.iter().for_each(|branch| w.opens(branch, cx));
        w.main.update(cx, |m, _| m.running.within = std::time::Duration::ZERO);
        w.begins(cx, |m, cx| (action.press)(&w, m, cx));
        while w.main.read_with(cx, |m, _| m.ops.any()) {
            assert!(cx.executor().tick(), "it ends");
        }
        cx.run_until_parked();
        assert!(
            w.main.read_with(cx, |m, _| m.repos[0].read.reading()),
            "{}: the host was heard",
            action.name
        );
        let told = w.seen(cx);
        settles(cx);
        let read = w.seen(cx);
        wrong.extend(told.apart(&read, true).into_iter().map(|line| format!("{}: {line}", action.name)));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

/// The page of a draft is laid as soon as git says it, though it is being read again by then, and stays where it stood
/// once that one lands. A read from before the write is not let land on it.
#[gpui::test]
fn a_page_that_is_read_again_shows_what_is_known_meanwhile(cx: &mut TestAppContext) {
    use crate::app::runner::{OpKind, OpSpec};
    for before in [false, true] {
        let (w, cx) = World::new(cx);
        w.opens("two", cx);
        let mut spec = OpSpec::on_pr(0, 1, "restack", "restack two");
        spec.kind = OpKind::Act;
        w.commits("two", "newer.rs");
        let was = w.seen(cx);
        w.main.update(cx, |m, cx| {
            if before {
                m.reload_detail(cx);
            }
            let left = m.reads_left(&spec).expect("a reader").read(None).there.expect("it reads");
            if !before {
                m.reload_detail(cx);
            }
            assert!(m.reading.reading_detail());
            m.lay_left(0, left, true, cx);
            assert_eq!(
                m.reading.reading_detail(),
                !before,
                "the later one is waited for, the earlier one is not"
            );
        });
        let laid = w.seen(cx);
        assert_ne!(laid, was);
        settles(cx);
        assert_eq!(w.seen(cx), laid, "read before: {before}");
        assert!(w.main.read_with(cx, |m, _| !m.reading.reading_detail() && m.reading.rereading.is_none()));
    }
}

/// What was read before the rows and the page that are shown is never laid over them.
#[gpui::test]
fn what_git_said_before_is_not_laid_over_what_is_newer(cx: &mut TestAppContext) {
    use crate::app::runner::{OpKind, OpSpec};
    let (w, cx) = World::new(cx);
    w.opens("two", cx);
    let mut spec = OpSpec::on_pr(0, 1, "restack", "restack two");
    spec.kind = OpKind::Act;
    let reads = |cx: &mut VisualTestContext| {
        let reader = w.main.read_with(cx, |m, _| m.reads_left(&spec)).expect("a reader");
        reader.read(None).there.expect("it reads")
    };
    let (before, was) = (reads(cx), w.seen(cx));
    w.commits("two", "newer.rs");
    let after = reads(cx);
    w.main.update(cx, |m, cx| m.lay_left(0, after, true, cx));
    let newer = w.seen(cx);
    assert_ne!(newer, was, "the later one is laid");
    w.main.update(cx, |m, cx| m.lay_left(0, before, true, cx));
    assert_eq!(w.seen(cx), newer);
    // A read of the host that was begun before them is asked again, and not laid.
    w.main.update(cx, |m, cx| m.read_repo_again(0, cx));
    let (began, left) = (w.main.read_with(cx, |m, _| m.repos[0].read.last_begun), reads(cx));
    w.main.update(cx, |m, cx| m.lay_left(0, left, true, cx));
    settles(cx);
    assert!(w.main.read_with(cx, |m, _| m.repos[0].read.last_begun) > began, "it is asked again");
    assert_eq!(w.seen(cx), newer);
}

/// One of mine is created, up to the update that says so.
fn told_of_one(w: &World, cx: &mut VisualTestContext) {
    w.begins(cx, |m, cx| pushes(m, "one", Some("main"), false, cx));
    while w.main.read_with(cx, |m, _| m.ops.any()) {
        assert!(cx.executor().tick(), "it ends");
    }
}

fn page(m: &Main) -> &crate::change::Change {
    match m.reading.detail() {
        Some(Load::Ready(c)) => c,
        _ => panic!("no page"),
    }
}

/// The host refuses the pull request. The branch went up all the same, and the row and the page say that and no more,
/// also where origin had some of it.
#[gpui::test]
fn what_a_refused_one_did_is_shown_too(cx: &mut TestAppContext) {
    for had_some in [false, true] {
        refused(had_some, cx);
    }
}

fn refused(had_some: bool, cx: &mut TestAppContext) {
    let (w, cx) = World::new(cx);
    if had_some {
        w.sh(&["push", "-q", "origin", "one"]);
        w.commits("one", "more");
        w.reads(cx);
    }
    w.opens("one", cx);
    let was = w.seen(cx);
    w.fake.refuse_next("create_pr", 1, "the title is too long");
    let (told, read) = w.goes(cx, |m, cx| pushes(m, "one", Some("main"), false, cx));
    assert_eq!(told.apart(&read, true), Vec::<String>::new());
    assert_eq!(
        (&told.front, &told.buttons, told.state),
        (&was.front, &was.buttons, None),
        "it is no pull request"
    );
    assert_eq!(was.unpushed.len(), usize::from(had_some));
    assert_eq!((told.unpushed.len(), read.unpushed.len()), (0, 0), "origin has them");
    assert!(w.main.read_with(cx, |m, _| m.info_of(0, "one").unwrap().facts.on_origin));
    // And the window of its plan says why.
    let says = w.main.read_with(cx, |m, _| m.cards.flow_card.as_ref().and_then(|c| c.told().2));
    assert_eq!(says, Some(false));
}

/// What needs the newest head waits for the page: the merge card does, and opens as it is read.
#[gpui::test]
fn a_merge_waits_for_the_page_of_what_was_opened(cx: &mut TestAppContext) {
    for fails in [false, true] {
        let (w, cx) = World::new(cx);
        w.fake.require("");
        w.opens("one", cx);
        told_of_one(&w, cx);
        w.main.update(cx, |m, cx| {
            assert!(page(m).opening && m.reading.reading_detail());
            m.open_merge_preview(cx);
            assert!(m.running.merge.is_none(), "it counts what the host will merge");
        });
        if fails {
            let id = w.fake.pr("one").id;
            w.main.read_with(cx, |m, _| m.repos[0].session.forge.invalidate_pr(id));
            w.fake.fail_next("get_pr", 1, "no");
            w.main.update(cx, |m, _| m.running.pending_fold = Some((0, id)));
        }
        settles(cx);
        let seen = w.seen(cx);
        assert_eq!((seen.title.as_str(), seen.state), ("one", Some(murdock_core::forge::PrState::Open)));
        assert_eq!(seen.buttons, ["merge"], "what the host confirmed stands: {fails}");
        w.main.read_with(cx, |m, _| {
            assert_eq!(
                (m.running.merge.is_some(), m.running.pending_merge),
                (!fails, None),
                "failed: {fails}"
            );
            assert_eq!(m.running.pending_fold, None, "no later merge folds instead");
        });
        // Words written before the push: a page that was never read is not asked for at every look.
        w.main.update(cx, |m, cx| {
            let mut stamp = m.repos[0].session.repo_stamp().unwrap();
            stamp.words = Some(std::time::SystemTime::now());
            m.follow_words(&[(0, Some(stamp), None)], cx);
            assert_eq!(m.reading.reading_detail(), !fails, "failed: {fails}");
        });
    }
}

/// What somebody writes on it goes on under their hands, and is the pull request's.
#[gpui::test]
fn what_is_written_stays(cx: &mut TestAppContext) {
    use murdock_core::stack::PrField;
    let (w, cx) = World::new(cx);
    w.opens("one", cx);
    w.main.update_in(cx, |m, window, cx| m.open_pr_edit(PrField::Description, window, cx));
    let input = w.main.read_with(cx, |m, _| m.editing.pr_edit.as_ref().expect("it is open").input.clone());
    input.update(cx, |f, cx| f.set_text("half a sente", cx));
    told_of_one(&w, cx);
    for step in ["told", "read"] {
        w.main.read_with(cx, |m, cx| {
            let edit = m.editing.pr_edit.as_ref().unwrap_or_else(|| panic!("{step}: it is gone"));
            assert_eq!(
                (edit.text(cx), Some(&edit.key)),
                ("half a sente".into(), m.reading.detail_key.as_ref())
            );
            assert!(matches!(edit.key, DetailKey::Pr { .. }), "{step}");
        });
        settles(cx);
    }
}

/// Who went on to another page stays there, and the tab they left is the pull request.
#[gpui::test]
fn whoever_went_elsewhere_stays_there(cx: &mut TestAppContext) {
    let (w, cx) = World::new(cx);
    w.opens("one", cx);
    w.begins(cx, |m, cx| pushes(m, "one", Some("main"), false, cx));
    let feat = w.main.update(cx, |m, cx| {
        let feat = DetailKey::of_info(0, m.info_of(0, "feat").unwrap());
        m.open_key(feat.clone(), cx);
        feat
    });
    settles(cx);
    let seen = w.seen(cx);
    let one = DetailKey::Pr { repo: 0, id: w.fake.pr("one").id };
    assert_eq!((seen.front, seen.tabs), (Some(feat.clone()), vec![one, feat]));
}
