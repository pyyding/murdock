//! The turns of the writes of a repository, which run one at a time (`docs/optimistic.md`, rule 2): what a branch's own
//! buttons show of them, and the way to take one back that waits.

use gpui::{ClickEvent, Context, Div, div, prelude::*};

use murdock_core::stack::offers;

use super::Main;
use super::runner::{OpSpec, doing};
use crate::{
    select,
    ui::{Button, button},
};

/// Where a branch's own write is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Turn {
    Runs,
    Waits,
}

impl super::state::Running {
    /// The writes that wait, in the order they were pressed.
    pub(super) fn waiting(&self) -> impl Iterator<Item = &OpSpec> {
        self.queue.iter().map(|q| &q.spec)
    }
}

impl Main {
    /// Whether a write of `branch` runs or waits. One of another branch is not its own.
    pub(super) fn turn_of(&self, repo: usize, branch: &str) -> Option<Turn> {
        self.turn_like(|s| s.names(repo, branch))
    }

    fn turn_like(&self, its: impl Fn(&OpSpec) -> bool) -> Option<Turn> {
        let waits = || self.running.waiting().any(&its).then_some(Turn::Waits);
        self.ops.any_of(&its).then_some(Turn::Runs).or_else(waits)
    }

    /// The same of its pushes: one that waits behind a restack of the branch waits.
    fn push_turn(&self, repo: usize, branch: &str) -> Option<Turn> {
        self.turn_like(|s| s.pushes() && s.names(repo, branch))
    }

    /// Whether anything done to pull request `id` or its `branch` is on its way.
    pub(super) fn own_work(&self, repo: usize, id: u64, branch: &str) -> bool {
        self.turn_of(repo, branch).is_some()
            || self.merging(repo, id)
            || self.cards.run_of(repo, id).is_some_and(|r| r.going())
    }

    /// The other branches a push of `branch` sends, and with `stack` one of the stack up to it.
    pub(super) fn goes_along(&self, repo: usize, branch: &str, stack: bool) -> Vec<String> {
        if !stack {
            return Vec::new();
        }
        let rows = self.branches_of(repo);
        let going = offers::stack_push(&rows, branch).map(|push| push.going).unwrap_or_default();
        let under =
            offers::line_of(&rows, branch).into_iter().map(|i| &i.branch).take_while(|b| *b != branch);
        under.filter(|b| going.contains(b)).cloned().collect()
    }

    /// A button that pushes `branch`, as that push stands: it spins, or says that it waits and for what.
    pub(super) fn push_drawn(&self, push: Button, repo: usize, branch: &str) -> Button {
        let turn = self.push_turn(repo, branch);
        let after = (turn == Some(Turn::Waits)).then(|| {
            let mut waiting = self.running.waiting();
            let ahead =
                waiting.find(|s| s.pushes() && s.names(repo, branch)).and_then(|s| self.ops.holder(s));
            match ahead {
                Some(ahead) => format!("After {}, this starts by itself", ahead.spec.label),
                None => "This starts by itself".to_string(),
            }
        });
        push.pressed(self.turn_of(repo, branch).is_some()).loading(turn == Some(Turn::Runs)).waits(after)
    }

    /// Whether `branch` is pushed already, or waits to be. It says so.
    pub(super) fn push_taken(&mut self, repo: usize, branch: &str) -> bool {
        let says = match self.push_turn(repo, branch) {
            None => return false,
            Some(Turn::Runs) => format!("{branch} is being pushed already"),
            Some(Turn::Waits) => format!("{branch} waits to be pushed already"),
        };
        self.answer(says);
        true
    }

    /// `card` is of the write that was pressed since `queued` had waited: it waits too, if that does.
    pub(super) fn card_waits(&mut self, card: Option<u64>, queued: u64) {
        let waits = self.running.queue.last().filter(|q| q.id > queued).map(|q| q.id);
        if let Some((card, turn)) = card.zip(waits) {
            self.cards.waits_as(card, turn);
        }
    }

    /// The write `turn`, which waits, is not to run. One that has begun since stays.
    pub(super) fn take_turn_back(&mut self, turn: u64, cx: &mut Context<Self>) {
        let Some(ix) = self.running.queue.iter().position(|q| q.id == turn) else { return };
        let spec = self.running.queue.remove(ix).spec;
        tracing::info!(target: "murdock::ui", "{}: taken back", spec.label);
        self.cards.drop_waiting(turn);
        self.unanswered(&spec, cx);
        self.answer(format!("{} taken back: nothing was sent", doing(&spec.label)));
        crate::frames::notify(cx);
    }

    /// A line of the running card for each write that waits.
    pub(super) fn next_lines(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let line = |turn: u64, spec: &OpSpec, cx: &mut Context<Self>| {
            let back =
                button(("take-back", turn), "Take back").small().outlined().tooltip("Nothing was sent");
            let back =
                back.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.take_turn_back(turn, cx)));
            let says = div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap();
            let says = says.child(select::read(format!("Next: {}", spec.label)));
            div().flex().items_center().gap_2().child(says).children(spec.takes_back().then_some(back))
        };
        self.running.queue.iter().map(|q| line(q.id, &q.spec, cx)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::detail::read::follows_writes::{lists, page_up};
    use crate::app::flowcard::Work;
    use crate::app::guess::Guess;
    use crate::app::list::tests::info;
    use crate::app::runner::{OpKind, Start};
    use crate::app::tabs::DetailKey;
    use crate::app::{Load, Read};
    use crate::change::Change;
    use gpui::{Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext};
    use murdock_core::forge::{PullRequest, fake::FakeForge};
    use murdock_core::git::Git;
    use murdock_core::git::journal::{By, recorded};
    use murdock_core::progress::step;
    use murdock_core::stack::{BranchInfo, Facts, of_pull_request, restate};
    use proptest::prelude::*;
    use proptest::strategy::ValueTree as _;
    use proptest::test_runner::TestRunner;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const NAMES: [&str; 5] = ["a", "b", "c", "d", "e"];

    fn push(branch: &str) -> OpSpec {
        OpSpec {
            guesses: Vec::new(),
            also: Vec::new(),
            flow: "push",
            target: branch.into(),
            label: format!("pushing {branch}"),
            kind: OpKind::Push,
            repo: 0,
            branch: Some(branch.into()),
        }
    }

    fn waits(m: &mut Main, spec: OpSpec, cx: &mut Context<Main>) {
        m.queue_op(spec, Start::Now(Box::new(|_, _| ())), cx);
    }

    fn runs(m: &mut Main, spec: OpSpec) -> u64 {
        m.ops.start(spec, Instant::now()).expect("nothing else runs")
    }

    fn at_rest(m: &mut Main) {
        (m.ops, m.cards.guesses) = Default::default();
        m.running.queue.clear();
    }

    fn told(m: &Main) -> Vec<String> {
        m.history.activity.iter().map(|a| a.text.to_string()).collect()
    }

    /// Law 1. Whatever runs and waits, a branch is busy by what names it and by nothing else.
    #[gpui::test]
    fn a_branch_is_busy_by_its_own_writes_alone(cx: &mut TestAppContext) {
        let (main, cx, ..) = page_up(cx);
        let write = (0..2usize, 0..5usize, prop::sample::subsequence(&NAMES[..], 0..3), 0..3u8);
        let all = prop::collection::vec(write, 0..7);
        let runner = &mut TestRunner::default();
        main.update(cx, |m, cx| {
            for _ in 0..500 {
                let writes = all.new_tree(runner).unwrap().current();
                at_rest(m);
                let (mut running, mut waiting) = (Vec::new(), Vec::new());
                for (repo, branch, also, kind) in &writes {
                    let also: Vec<String> = also.iter().map(|b| b.to_string()).collect();
                    let kind = [OpKind::Push, OpKind::Act, OpKind::Host(1)][*kind as usize];
                    let named: Vec<&str> =
                        std::iter::once(NAMES[*branch]).chain(also.iter().map(String::as_str)).collect();
                    let named = (*repo, named.iter().map(|b| b.to_string()).collect::<Vec<_>>());
                    let spec = OpSpec { repo: *repo, kind, also, ..push(NAMES[*branch]) };
                    match m.ops.start(spec.clone(), Instant::now()) {
                        Some(_) => running.push(named),
                        None => {
                            waits(m, spec, cx);
                            waiting.push(named);
                        }
                    }
                }
                for repo in 0..2 {
                    for b in NAMES {
                        let has = |of: &[(usize, Vec<String>)]| {
                            of.iter().any(|(r, named)| *r == repo && named.iter().any(|n| n == b))
                        };
                        let is = match (has(&running), has(&waiting)) {
                            (true, _) => Some(Turn::Runs),
                            (false, true) => Some(Turn::Waits),
                            (false, false) => None,
                        };
                        assert_eq!(m.turn_of(repo, b), is, "{b} of {repo}: {writes:?}");
                    }
                }
            }
            at_rest(m);
        });
    }

    /// Laws 2 and 3. A push of a stack is the push of each branch it sends and of no other, and no top is pushed twice.
    #[gpui::test]
    fn a_stack_s_push_is_each_of_its_branches_own(cx: &mut TestAppContext) {
        let (main, cx, ..) = page_up(cx);
        let facts = prop::collection::vec((any::<bool>(), prop::bool::weighted(0.25)), 1..5);
        let all = (facts, prop::collection::vec((0..5usize, any::<bool>()), 1..5));
        let runner = &mut TestRunner::default();
        let mut stacks = 0;
        main.update(cx, |m, cx| {
            for _ in 0..200 {
                let (facts, presses) = all.new_tree(runner).unwrap().current();
                let mut under = "main";
                let rows: Vec<BranchInfo> = facts
                    .iter()
                    .zip(NAMES)
                    .zip(20..)
                    .map(|((&(sent, opened), name), id)| {
                        let mut row = info(name, under, opened.then_some(id), "2026-10-17T00:00:00Z");
                        row.facts = Facts {
                            local: true,
                            tracked: true,
                            on_origin: opened,
                            unpushed: !sent || !opened,
                            ahead: 1,
                            ..Facts::default()
                        };
                        row.pr.iter_mut().for_each(|pr| pr.author_is_me = true);
                        restate(&mut row);
                        under = name;
                        row
                    })
                    .collect();
                at_rest(m);
                lists(m, rows.clone(), None);
                runs(m, OpSpec { kind: OpKind::Act, flow: "restack", ..push("other") });
                for (top, stack) in presses {
                    let top = top % rows.len();
                    let was: Vec<_> = rows.iter().map(|r| m.turn_of(0, &r.branch)).collect();
                    let queued = m.running.queue.len();
                    let to = (NAMES[top].to_string(), None);
                    m.run_submit_local(0, to, (false, stack), (Default::default(), None), cx);
                    if was[top].is_some() {
                        assert_eq!(m.running.queue.len(), queued, "it is pushed once");
                        assert!(rows.iter().zip(&was).all(|(r, was)| m.turn_of(0, &r.branch) == *was));
                        continue;
                    }
                    assert_eq!(m.running.queue.len(), queued + 1);
                    let spec = &m.running.queue[queued].spec;
                    // Down to the first open one, which stays as it is.
                    let low = rows[..top].iter().rposition(|r| r.pr.is_some()).map_or(0, |at| at + 1);
                    let of_stack = stack && low < top;
                    stacks += usize::from(of_stack);
                    for (at, row) in rows.iter().enumerate() {
                        let sends = at == top || of_stack && (low..top).contains(&at);
                        // One pressed before is guessed pushed, and its own push names it.
                        if stack && queued == 0 {
                            assert_eq!(spec.names(0, &row.branch), sends, "{}: {facts:?}", row.branch);
                        }
                        let named = m.running.waiting().any(|s| s.names(0, &row.branch));
                        assert_eq!(m.turn_of(0, &row.branch), named.then_some(Turn::Waits));
                    }
                }
                let tops: Vec<_> = m.running.waiting().map(|s| s.branch.clone()).collect();
                let once: std::collections::BTreeSet<_> = tops.iter().collect();
                assert_eq!(once.len(), tops.len());
            }
            at_rest(m);
        });
        assert!(stacks > 15, "{stacks}");
    }

    #[derive(Debug, Clone)]
    enum Event {
        /// Whether it goes well, and whether it has a card.
        Press(bool, bool),
        TakeBack(usize),
        Cancel,
        Timeout,
        /// Whatever runs and waits ends, one after the other.
        All,
    }

    fn event() -> impl Strategy<Value = Event> {
        prop_oneof![
            5 => (any::<bool>(), any::<bool>()).prop_map(|(ok, card)| Event::Press(ok, card)),
            2 => (0..5usize).prop_map(Event::TakeBack),
            1 => Just(Event::Cancel),
            1 => Just(Event::Timeout),
            1 => Just(Event::All),
        ]
    }

    /// Laws 4 and 5, and whose card is whose. Whatever is pressed, taken back and given up on: each write starts once, in
    /// the order of the presses, but for the one taken back, which never does; that takes its own guess and card and
    /// nothing else; and no card tells of another write.
    #[gpui::test]
    fn each_waits_its_turn_and_starts_once(cx: &mut TestAppContext) {
        let (main, cx, ..) = page_up(cx);
        let runner = &mut TestRunner::default();
        let all = prop::collection::vec(event(), 1..14);
        for _ in 0..120 {
            let events = all.new_tree(runner).unwrap().current();
            let ran: Arc<Mutex<Vec<usize>>> = Arc::default();
            main.update(cx, |m, _| {
                at_rest(m);
                (m.cards.flow_card, m.cards.cards_behind) = (None, Vec::new());
            });
            let (mut pressed, mut guesses) = (Vec::new(), Vec::new());
            // By the law: what runs is the first of them.
            let mut line: Vec<usize> = Vec::new();
            let (mut started, mut never_told, mut stays) = (Vec::new(), Vec::new(), Vec::new());
            for event in events.iter().chain([&Event::All]) {
                main.update(cx, |m, cx| match event {
                    Event::Press(ok, card) => {
                        let n = pressed.len();
                        let guess = m.guess(0, Guess::Dismissed { branch: format!("none-{n}") });
                        let label = format!("pushing {n}");
                        let spec =
                            OpSpec { guesses: vec![guess], label: label.clone(), ..push(&format!("{n}")) };
                        let queued = m.running.queued;
                        let waits = m.ops.would_wait(&spec);
                        let shown =
                            card.then(|| m.cards.show_running(0, label.clone(), Vec::new(), waits, cx));
                        let (ran, ok) = (ran.clone(), *ok);
                        m.run_op(
                            spec,
                            move || {
                                ran.lock().unwrap().push(n);
                                step(label).done();
                                anyhow::ensure!(ok, "no");
                                Ok(())
                            },
                            move |m, out, _| match out {
                                Ok(()) => m.cards.guesses.confirm(guess, Instant::now()),
                                Err(e) => {
                                    m.take_back(guess);
                                    m.fail_with("push", &e);
                                }
                            },
                            cx,
                        );
                        m.card_waits(shown.flatten(), queued);
                        pressed.push((ok, *card));
                        guesses.push(guess);
                        line.push(n);
                    }
                    Event::TakeBack(at) if line.len() > 1 => {
                        let at = 1 + at % (line.len() - 1);
                        let n = line.remove(at);
                        let (before, begun) = (m.cards.guesses.standing(), m.ops.begun());
                        let runs = m.ops.specs().map(|s| s.label.clone()).collect::<Vec<_>>();
                        m.take_turn_back(m.running.queue[at - 1].id, cx);
                        let left: Vec<u64> = before.into_iter().filter(|g| *g != guesses[n]).collect();
                        assert_eq!(m.cards.guesses.standing(), left, "{events:?}");
                        assert_eq!(m.ops.begun(), begun);
                        assert_eq!(m.ops.specs().map(|s| s.label.clone()).collect::<Vec<_>>(), runs);
                        never_told.push(n);
                    }
                    Event::Cancel | Event::Timeout if !line.is_empty() => {
                        let n = line.remove(0);
                        let id = m.ops.begun();
                        match event {
                            Event::Cancel => m.cancel_op(id, cx),
                            _ => m.op_deadline(id, cx),
                        }
                        started.push(n);
                        stays.extend(pressed[n].1.then_some(n));
                        assert!(!m.cards.guesses.standing().contains(&guesses[n]));
                    }
                    _ => {}
                });
                if matches!(event, Event::All) {
                    cx.run_until_parked();
                    let ended = ran.lock().unwrap().clone();
                    assert_eq!(
                        ended.iter().rev().take(line.len()).rev().collect::<Vec<_>>(),
                        line.iter().collect::<Vec<_>>(),
                        "{events:?}"
                    );
                    started.extend(&line);
                    stays.extend(line.drain(..).filter(|n| pressed[*n] == (false, true)));
                }
                main.read_with(cx, |m, _| {
                    let now: Vec<String> = m.ops.specs().map(|s| s.label.clone()).collect();
                    assert_eq!(
                        now,
                        line.first().map(|n| format!("pushing {n}")).into_iter().collect::<Vec<_>>()
                    );
                    let next: Vec<String> = m.running.waiting().map(|s| s.label.clone()).collect();
                    let then: Vec<String> = line.iter().skip(1).map(|n| format!("pushing {n}")).collect();
                    assert_eq!(next, then, "{events:?}");
                });
            }
            assert!(started.is_sorted(), "{started:?} of {events:?}");
            let mut all: Vec<usize> = started.iter().chain(&never_told).copied().collect();
            all.sort();
            assert_eq!(all, (0..pressed.len()).collect::<Vec<_>>(), "{events:?}");
            main.read_with(cx, |m, _| {
                let mut left = Vec::new();
                for card in m.cards.flow_card.iter().chain(&m.cards.cards_behind) {
                    let (title, steps, ended) = card.told();
                    assert!(
                        steps.iter().all(|s| *s == title || s == murdock_core::progress::STOPPED),
                        "{title}: {steps:?}"
                    );
                    assert_ne!(ended, None, "{title} goes on for ever: {events:?}");
                    left.push((title, ended));
                }
                left.retain(|(_, ok)| *ok == Some(false));
                left.sort();
                let mut stays: Vec<_> = stays.iter().map(|n| (format!("pushing {n}"), Some(false))).collect();
                stays.sort();
                assert_eq!(left, stays, "{events:?}: {:?}", told(m));
            });
            // One that ended well goes after a moment, and a guess it confirmed with the next read.
            main.update(cx, |m, _| guesses.iter().for_each(|g| m.take_back(*g)));
        }
    }

    /// The row of `feat`, which waits for a push that replaces what origin holds, or sends `ahead` more commits.
    fn unpushed(fake: &FakeForge, rewrites: bool, ahead: usize) -> BranchInfo {
        let mut row = of_pull_request(&PullRequest { author_is_me: true, ..fake.pr("feat") }, "main");
        row.facts =
            Facts { local: true, on_origin: true, unpushed: true, rewrites, ahead, ..Facts::default() };
        restate(&mut row);
        row
    }

    fn drawn(
        main: &gpui::Entity<Main>,
        cx: &mut VisualTestContext,
        at: &'static str,
    ) -> Option<Bounds<Pixels>> {
        main.update(cx, |_, cx| crate::frames::notify(cx));
        cx.run_until_parked();
        cx.debug_bounds(at)
    }

    /// Law 6: at rest, waiting and running, and with another's push running, it has one place and one size.
    #[gpui::test]
    fn a_push_button_never_changes_its_width(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        fake.set_draft("feat", false);
        main.update(cx, |m, _| m.settings = None);
        let local = |onto: &str, on_origin: bool| {
            let mut row = info("feat", "main", None, "2026-10-17T00:00:00Z");
            row.parent = (!on_origin).then(|| "main".to_string());
            row.destinations = vec![onto.into()];
            row.facts = Facts {
                local: true,
                tracked: !on_origin,
                on_origin,
                unpushed: !on_origin,
                ..Facts::default()
            };
            row
        };
        let long = "release/2026/q4/enterprise/billing-v2/and-more";
        let mut theirs = unpushed(&fake, false, 1);
        theirs.facts.remote_changed = true;
        // All that is here was on origin once: Pull stands alone.
        let mut gone = theirs.clone();
        restate(&mut gone);
        theirs.facts.unsent = 1;
        let mut behind = theirs.clone();
        behind.facts.behind_origin = 1;
        restate(&mut theirs);
        restate(&mut behind);
        for row in [behind, gone] {
            main.update(cx, |m, _| lists(m, vec![row.clone()], row.pr.clone()));
            assert!(drawn(&main, cx, "button pull").is_some());
            assert!(
                drawn(&main, cx, "button push-over").is_none(),
                "nothing of one's own to push over theirs"
            );
        }
        for (at, row) in [
            ("button push", unpushed(&fake, true, 1)),
            ("button push", unpushed(&fake, false, 1)),
            ("button push", unpushed(&fake, false, 12)),
            ("button push-over", theirs),
            ("button push-local", local("main", false)),
            ("button new-pr", local("m", true)),
            ("button new-pr", local(long, true)),
        ] {
            main.update(cx, |m, _| {
                lists(m, vec![row.clone()], row.pr.clone());
                if row.pr.is_none() {
                    let of = murdock_core::stack::LocalPr {
                        parent: row.parent.clone(),
                        ..crate::change::tests::local_pr()
                    };
                    let diff = murdock_core::review::parse("", murdock_core::review::Scope::Staged);
                    let page =
                        Change::from_local_pr(crate::session::DraftDetail::of(of, diff, Default::default()));
                    m.reading.detail_key = Some(DetailKey::Draft { repo: 0, branch: "feat".into() });
                    m.reading.detail = Some(Read::held(Load::Ready(page)));
                }
            });
            let rest = drawn(&main, cx, at).unwrap_or_else(|| panic!("no {at}: {:?}", row.state));
            let other = main.update(cx, |m, _| runs(m, push("other")));
            assert_eq!(drawn(&main, cx, at), Some(rest), "{at}: another's runs");
            main.update(cx, |m, cx| waits(m, push("feat"), cx));
            assert_eq!(drawn(&main, cx, at), Some(rest), "{at}: it waits");
            main.update(cx, |m, _| {
                m.running.queue.clear();
                m.ops.finish(other);
                runs(m, push("feat"));
            });
            assert_eq!(drawn(&main, cx, at), Some(rest), "{at}: it runs");
            main.update(cx, |m, _| at_rest(m));
        }
    }

    /// Law 7: another branch's push runs, and the push of the page in front can be pressed. It waits
    /// then, and runs when the other ends.
    #[gpui::test]
    fn a_push_is_at_rest_while_another_branch_s_runs(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        fake.set_draft("feat", false);
        let other = main.update(cx, |m, _| {
            m.settings = None;
            let row = unpushed(&fake, true, 1);
            lists(m, vec![row.clone()], row.pr.clone());
            runs(m, push("other"))
        });
        let at = drawn(&main, cx, "button push").expect("it waits for a push");
        let press = |cx: &mut VisualTestContext| {
            cx.simulate_click(at.center(), Modifiers::none());
            main.update(cx, |m, _| m.cards.flow_card.take().is_some())
        };
        assert!(press(cx), "the press is taken");
        main.update(cx, |m, cx| {
            let to = ("feat".to_string(), None);
            m.run_submit_local(0, to, (false, false), (Default::default(), None), cx);
            // The guess of a push would take the button away; one that forces keeps it.
            assert_eq!(m.turn_of(0, "feat"), Some(Turn::Waits));
        });
        cx.run_until_parked();
        assert!(!press(cx), "it waits");
        main.update(cx, |m, cx| {
            m.cancel_op(other, cx);
            assert_eq!(m.turn_of(0, "feat"), Some(Turn::Runs), "its turn has come");
        });
    }

    /// Take back stands by what waits and can be taken back whole, and a comment is not such a thing.
    #[gpui::test]
    fn only_what_goes_back_whole_is_offered_to_be_taken_back(cx: &mut TestAppContext) {
        let (main, cx, ..) = page_up(cx);
        main.update(cx, |m, cx| {
            m.settings = None;
            runs(m, push("a"));
            runs(m, OpSpec::on_pr(0, 7, "review", "approve #7"));
            waits(m, push("b"), cx);
            waits(m, OpSpec::on_pr(0, 7, crate::app::runner::COMMENT, "commenting on #7"), cx);
            waits(m, OpSpec { kind: OpKind::Act, ..OpSpec::on_pr(0, 8, "decline", "declining #8") }, cx);
            assert_eq!(m.next_lines(cx).len(), 3);
            let whole: Vec<bool> = m.running.waiting().map(OpSpec::takes_back).collect();
            assert_eq!(whole, [true, false, false]);
        });
    }

    struct World {
        main: gpui::Entity<Main>,
        fake: Arc<FakeForge>,
        git: Git,
        _dir: tempfile::TempDir,
    }

    /// `branches`, each a commit on main that origin does not have.
    fn world<'a>(cx: &'a mut TestAppContext, branches: &[&str]) -> (World, &'a mut VisualTestContext) {
        let (main, cx, fake, _, dir) = crate::app::ops::asked_merge_wiring::window(cx);
        let sh = |args: &[&str]| crate::app::line_written_on::git(dir.path(), args, "");
        let git = Git::open(dir.path()).unwrap();
        let bare = dir.path().join("origin.git");
        sh(&["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
        sh(&["remote", "add", "origin", bare.to_str().unwrap()]);
        let commit = |says: &str| {
            sh(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", says])
        };
        commit("main");
        sh(&["push", "-q", "origin", "main"]);
        for b in branches {
            sh(&["checkout", "-q", "-b", b, "main"]);
            commit(b);
            let tracked =
                recorded(&git, By::Window, "track", |git| murdock_core::stack::track(git, b, "main"));
            tracked.unwrap().0.unwrap();
        }
        fake.moves_refs(&bare);
        (World { main, fake, git, _dir: dir }, cx)
    }

    impl World {
        fn on_origin(&self, branch: &str) -> bool {
            self.git.rev_parse(&murdock_core::git::on_origin(branch)).is_ok()
        }

        /// The card of a first push of `branch`, read.
        fn proposed(&self, branch: &str, cx: &mut VisualTestContext) {
            let work = Work::Push { branch: (branch.into(), Some("main".into())), draft: false };
            self.main.update(cx, |m, cx| m.propose(0, work, cx));
            cx.run_until_parked();
        }
    }

    /// The end of a write that has no card is not told on the card of the push that waits behind it.
    #[gpui::test]
    fn an_end_settles_no_card_that_waits(cx: &mut TestAppContext) {
        let (w, cx) = world(cx, &["b"]);
        w.proposed("b", cx);
        w.main.update(cx, |m, cx| {
            let first = OpSpec { kind: OpKind::Act, ..OpSpec::on_pr(0, 9, "decline", "declining #9") };
            let failed = |m: &mut Main, out: anyhow::Result<()>, _: &mut Context<Main>| {
                m.fail_with("decline", &out.unwrap_err())
            };
            m.run_op(first, || anyhow::bail!("no"), failed, cx);
            m.run_card(cx);
            assert_eq!(m.running.queue.len(), 1);
        });
        cx.run_until_parked();
        w.main.read_with(cx, |m, _| {
            assert!(w.on_origin("b"), "{:?}", told(m));
            assert_eq!(w.fake.calls("create_pr"), 1);
            assert!(!m.cards.flow_card_up(), "no card says that the push failed: {:?}", told(m));
        });
    }

    /// Cancel lets go of the window, not of git: what it stopped waiting for still holds the repository when the next push
    /// starts, which waits for it and then goes, once.
    #[gpui::test]
    fn a_push_after_a_cancelled_one_waits_for_its_git(cx: &mut TestAppContext) {
        let (w, cx) = world(cx, &["a", "b"]);
        w.proposed("b", cx);
        let still = holds(&w.git, |_| ());
        w.main.update(cx, |m, cx| {
            let first = runs(m, push("a"));
            m.run_card(cx);
            m.cancel_op(first, cx);
            assert_eq!(m.turn_of(0, "b"), Some(Turn::Runs));
        });
        cx.run_until_parked();
        still.join().unwrap();
        w.main.read_with(cx, |m, _| {
            assert!(w.on_origin("b"), "{:?}", told(m));
            assert_eq!((w.fake.calls("create_pr"), m.turn_of(0, "b")), (1, None));
        });
    }

    /// The same branch pressed again after a Cancel, while the first push of it still goes on: it is opened once, and
    /// the second says which it is.
    #[gpui::test]
    fn a_push_pressed_again_after_a_cancel_opens_one_pull_request(cx: &mut TestAppContext) {
        let (w, cx) = world(cx, &["a"]);
        w.proposed("a", cx);
        let fake = w.fake.clone();
        let still = holds(&w.git, move |git| {
            murdock_core::stack::submit_local(git, fake.as_ref(), "a", "main", false, &Default::default())
                .unwrap();
        });
        w.main.update(cx, |m, cx| m.run_card(cx));
        cx.run_until_parked();
        still.join().unwrap();
        assert_eq!(w.fake.calls("create_pr"), 1);
        w.main.read_with(cx, |m, _| {
            assert_eq!(m.turn_of(0, "a"), None);
            assert_eq!(told(m).last().map(|t| t.starts_with("Opened #2")), Some(true), "{:?}", told(m));
        });
    }

    /// Another thread that has the repository for a while and then does `work`, as a git nobody waits for any more.
    fn holds(
        git: &Git,
        work: impl FnOnce(&murdock_core::git::journal::Recording) + Send + 'static,
    ) -> std::thread::JoinHandle<()> {
        let (git, (has, had)) = (git.clone(), std::sync::mpsc::channel());
        let still = murdock_core::work::spawn("still", move || {
            let held = recorded(&git, By::Window, "pushing a", |git| {
                has.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(300));
                work(git);
            });
            held.unwrap();
        });
        had.recv().unwrap();
        still
    }
}
