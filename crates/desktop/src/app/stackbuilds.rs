//! The builds of every stack in the list. A row and a page speak of the whole stack, and one read page knows only
//! its own builds.

use super::list::{Row, mixed, rows_of};
use super::{Load, Main, OrGone};
use crate::off::Off;
use gpui::Context;
use murdock_core::forge::unbuilt::not_older;
use murdock_core::forge::{Build, BuildState, PrState, PullRequest, build_summary};
use murdock_core::stack::BranchInfo;
use murdock_core::trace::{self, Cost};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How soon one pull request is asked about again, while a build of it runs and once all have ended.
const RUNNING_AGAIN: Duration = Duration::from_secs(2 * 60);
const ENDED_AGAIN: Duration = Duration::from_secs(5 * 60);

/// What all of it may ask of the hosts: this many requests at once, and what is saved up again in an hour. So no
/// hour has more than both together, 200, however often the list is read. Bitbucket allows 1,000 for everything.
const AT_ONCE: f64 = 40.;
const AN_HOUR: f64 = 160.;

/// A pull request: its repository and its number.
type Key = (usize, u64);

struct Heard {
    at: Instant,
    running: bool,
    /// Those that failed.
    failed: Vec<Build>,
}

#[derive(Default)]
pub(super) struct StackBuilds {
    heard: BTreeMap<Key, Heard>,
    /// How many requests were left, and when that was.
    left: Option<(f64, Instant)>,
    reading: bool,
    /// The list changed while they were read.
    again: bool,
}

impl StackBuilds {
    /// How many requests may go out now.
    fn left(&self, now: Instant) -> f64 {
        let Some((had, at)) = self.left else { return AT_ONCE };
        let since = now.saturating_duration_since(at).as_secs_f64();
        (had + since * AN_HOUR / 3600.).min(AT_ONCE)
    }

    fn spent(&mut self, requests: usize, now: Instant) {
        self.left = Some((self.left(now) - requests as f64, now));
    }

    /// Which of `listed` to ask about now, the first ones first: those never asked about, then whoever waited
    /// longest. The wait of one the list shows counts double, so it comes sooner and the others still get their turn.
    fn due(&self, listed: &[(Key, bool)], now: Instant) -> Vec<Key> {
        let wait = |(key, shown): &(Key, bool)| {
            let Some(heard) = self.heard.get(key) else { return Some((u64::MAX, *key)) };
            let waited = now.saturating_duration_since(heard.at);
            let over = waited >= if heard.running { RUNNING_AGAIN } else { ENDED_AGAIN };
            over.then(|| (waited.as_secs() * if *shown { 2 } else { 1 }, *key))
        };
        let mut due: Vec<_> = listed.iter().filter_map(wait).collect();
        due.sort_by_key(|(waited, _)| std::cmp::Reverse(*waited));
        due.into_iter().map(|(_, key)| key).collect()
    }

    /// The builds of `key` as the host just said them, to this reading or to its page.
    pub(super) fn heard(&mut self, key: Key, builds: &[Build], now: Instant) {
        let running = builds.iter().any(|b| b.state == BuildState::Running);
        let failed = builds.iter().filter(|b| b.state == BuildState::Failed).cloned().collect();
        self.heard.insert(key, Heard { at: now, running, failed });
    }

    #[cfg(test)]
    pub(super) fn heard_at(&self, key: Key) -> Option<Instant> {
        self.heard.get(&key).map(|h| h.at)
    }

    /// A host that did not answer takes back nothing it said, and is left alone as long as after an answer.
    fn unheard(&mut self, key: Key, now: Instant) {
        let failed = self.heard.remove(&key).map(|h| h.failed).unwrap_or_default();
        self.heard.insert(key, Heard { at: now, running: true, failed });
    }

    /// "1 build failed", in the words of a row, of the commit `head`: one of a commit before it counts for nothing.
    fn failed(&self, key: Key, head: Option<&str>) -> Option<String> {
        failure(&not_older(&self.heard.get(&key)?.failed, head))
    }
}

/// What failed of these builds, in the words of a row.
fn failure(builds: &[Build]) -> Option<String> {
    build_summary(builds).filter(|(_, state)| *state == BuildState::Failed).map(|(says, _)| says)
}

/// The open pull requests of the rows that are stacks.
fn stacked_in(rows: &[Row]) -> Vec<Key> {
    let of = |row: &Row| {
        let Row::Stack { repo, members } = row else { return Vec::new() };
        let open = members.iter().filter_map(|i| i.pr.as_ref()).filter(|p| p.state == PrState::Open);
        open.map(|p| (*repo, p.id)).collect()
    };
    rows.iter().flat_map(of).collect()
}

impl super::state::Home {
    /// How many comments of mine on a row are not sent yet.
    pub(super) fn unsent_in(&self, repo: usize, members: &[BranchInfo]) -> usize {
        members.iter().filter_map(|i| self.unsent.get(&(repo, i.pr.as_ref()?.id))).sum()
    }

    /// The pull requests of a row that have a failed build.
    pub(super) fn failed_in(&self, repo: usize, members: &[BranchInfo]) -> Vec<u64> {
        let open = members.iter().filter_map(|i| i.pr.as_ref()).filter(|p| p.state == PrState::Open);
        let failed =
            |p: &&PullRequest| self.builds.failed((repo, p.id), p.source_commit.as_deref()).is_some();
        open.filter(failed).map(|p| p.id).collect()
    }
}

impl Main {
    /// "1 build failed", of a pull request in a stack. The page in front has the newest answer of its own.
    pub(super) fn build_failed(&self, repo: usize, id: u64) -> Option<String> {
        match self.reading.detail() {
            Some(Load::Ready(c))
                if self.reading.detail_repo() == Some(repo) && self.reading.detail_pr() == Some(id) =>
            {
                failure(&c.builds)
            }
            _ => {
                let prs = self.repos.get(repo).and_then(|r| r.read.ready()).into_iter().flatten();
                let pr = prs.filter_map(|i| i.pr.as_ref()).find(|p| p.id == id);
                self.home.builds.failed((repo, id), pr.and_then(|p| p.source_commit.as_deref()))
            }
        }
    }

    /// Asked after each read of the list and when somebody comes back to the window, of the stacks of every
    /// repository: the list may show one of them now and all of them next. With nobody there it asks nothing.
    pub(super) fn read_stack_builds(&mut self, cx: &mut Context<Self>) {
        if !self.attended() {
            return;
        }
        if self.home.builds.reading {
            self.home.builds.again = true;
            return;
        }
        let now = cx.background_executor().now();
        let shown = match self.home.rows() {
            Load::Ready(rows) => stacked_in(rows),
            _ => Vec::new(),
        };
        let mut listed: Vec<(Key, bool)> = shown.iter().map(|key| (*key, true)).collect();
        let all = stacked_in(&mixed(rows_of(self.found(), &[])));
        listed.extend(all.into_iter().filter(|key| !shown.contains(key)).map(|key| (key, false)));
        let held = &mut self.home.builds;
        held.heard.retain(|key, h| {
            now.saturating_duration_since(h.at) < ENDED_AGAIN || listed.iter().any(|(k, _)| k == key)
        });
        let (due, mut left) = (held.due(&listed, now), held.left(now));
        let asks: Vec<_> =
            due.into_iter().filter_map(|key| Some((key, self.repos.session(key.0)?))).collect();
        if asks.is_empty() || left < 1. {
            return;
        }
        self.home.builds.reading = true;
        cx.spawn(async move |this, cx| {
            let read = move || {
                let mut out = Vec::new();
                for (key, session) in asks {
                    if left < 1. {
                        break;
                    }
                    let cost = Arc::new(Cost::default());
                    let counted = trace::attach(cost.clone());
                    let answer = session.forge.builds(key.1);
                    drop(counted);
                    let requests = cost.http().max(1);
                    left -= requests as f64;
                    out.push((key, answer, requests));
                }
                out
            };
            let read = cx.background_executor().off(read).await;
            this.update(cx, |this, cx| {
                let now = cx.background_executor().now();
                let held = &mut this.home.builds;
                held.reading = false;
                let mut changed = false;
                for (key, answer, requests) in read {
                    let was = held.failed(key, None);
                    held.spent(requests, now);
                    match answer {
                        Ok(builds) => held.heard(key, &builds, now),
                        Err(e) => {
                            tracing::debug!(target: "murdock::ui", "builds #{}: {e:#}", key.1);
                            held.unheard(key, now);
                        }
                    }
                    changed |= held.failed(key, None) != was;
                }
                if changed {
                    crate::frames::notify(cx);
                }
                if std::mem::take(&mut held.again) {
                    this.read_stack_builds(cx);
                }
            })
            .or_gone();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::super::detail::read::follows_writes::page_up;
    use super::*;
    use crate::app::Read;
    use gpui::TestAppContext;
    use murdock_core::forge::{Forge, RanOn, cache::Cached};
    use murdock_core::{git::Git, session::Session};
    use std::sync::atomic::{AtomicU64, Ordering};

    fn build(state: BuildState) -> Build {
        Build::new("pipeline", state)
    }

    /// A stack that lands while builds are read is asked about next, and one the list does not show keeps its mark.
    #[gpui::test]
    fn no_stack_is_missed_or_forgotten(cx: &mut TestAppContext) {
        let (main, cx, fake, feat, _dir) = page_up(cx);
        let failed = |id| {
            let mut builds: Vec<Build> = fake.builds(feat).unwrap();
            builds.iter_mut().for_each(|b| b.state = BuildState::Failed);
            fake.set_builds(id, builds);
        };
        let ids = ["low", "top", "late"].map(|b| fake.open_as("ann", b, "main"));
        fake.update_pr_destination(ids[1], "low").unwrap();
        fake.update_pr_destination(ids[2], "top").unwrap();
        let row = |branch: &str| {
            let pr = PullRequest { author_is_me: true, ..fake.pr(branch) };
            murdock_core::stack::of_pull_request(&pr, "main")
        };
        ids.iter().skip(1).for_each(|id| failed(*id));
        let show = |m: &mut Main, branches: &[&str], cx: &mut Context<Main>| {
            m.repos[0].read = Read::held(Load::Ready(branches.iter().map(|b| row(b)).collect()));
            m.home.top = vec![0];
            m.rebuild_list();
            m.read_stack_builds(cx);
        };
        let marked = |m: &Main| {
            let members = m.repos[0].read.ready().unwrap();
            m.home.failed_in(0, members)
        };
        main.update(cx, |m, cx| {
            show(m, &["low", "top"], cx);
            show(m, &["low", "top", "late"], cx);
        });
        cx.run_until_parked();
        assert_eq!(main.read_with(cx, |m, _| marked(m)), ids[1..], "the one that landed meanwhile too");

        main.update(cx, |m, cx| {
            m.home.list = Read::held(Load::Ready(Default::default()));
            m.read_stack_builds(cx);
        });
        cx.run_until_parked();
        assert_eq!(main.read_with(cx, |m, _| marked(m)), ids[1..], "the list shows another repository");
    }

    /// However often the list is read, however many pull requests it has and whatever one answer costs: no hour has
    /// more than 200 requests but for the last answer's, none is asked about sooner than it may be, and each gets
    /// its turn.
    #[test]
    fn the_ceiling_holds_whatever_the_list_does() {
        for (stacked, every, cost) in
            [(1, 5, 1), (10, 5, 1), (40, 1, 1), (40, 60, 4), (150, 5, 1), (150, 300, 6)]
        {
            let of = format!("{stacked} pull requests, read every {every} s, {cost} requests each");
            let start = Instant::now();
            let mut held = StackBuilds::default();
            let mut asked: Vec<(Key, u64)> = Vec::new();
            for at in (0..6 * 3600).step_by(every) {
                let now = start + Duration::from_secs(at);
                // Every fifth is shown, every third has a build that runs.
                let listed: Vec<_> = (0..stacked).map(|n| ((0, n), n % 5 == 0)).collect();
                let mut left = held.left(now);
                for key in held.due(&listed, now) {
                    if left < 1. {
                        break;
                    }
                    left -= cost as f64;
                    held.spent(cost, now);
                    let state = if key.1 % 3 == 0 { BuildState::Running } else { BuildState::Failed };
                    held.heard(key, &[build(state)], now);
                    asked.push((key, at));
                }
            }
            for (_, from) in &asked {
                let hour = asked.iter().filter(|(_, at)| (*from..from + 3600).contains(at)).count() * cost;
                assert!(hour <= 200 + cost, "{of}: {hour} in an hour");
            }
            for n in 0..stacked {
                let turns: Vec<u64> = asked.iter().filter(|(key, _)| key.1 == n).map(|(_, at)| *at).collect();
                let least = if n % 3 == 0 { RUNNING_AGAIN } else { ENDED_AGAIN }.as_secs();
                assert!(turns.windows(2).all(|t| t[1] - t[0] >= least), "{of}: #{n} too soon");
                // Twice what a round takes when all of them stand in line, and what one read of the list is late.
                let round = 2 * stacked * cost as u64 * 3600 / AN_HOUR as u64;
                let most = round.max(ENDED_AGAIN.as_secs()) + 2 * every as u64;
                let ends = [turns[0], 6 * 3600 - turns[turns.len() - 1]];
                let longest = turns.windows(2).map(|t| t[1] - t[0]).chain(ends).max().unwrap();
                assert!(longest <= most, "{of}: #{n} waited {longest} s of at most {most}");
            }
        }
    }

    /// What a page heard is used, and asks nothing.
    #[test]
    fn what_a_page_heard_is_asked_of_nobody() {
        let now = Instant::now();
        let mut held = StackBuilds::default();
        let failed = build(BuildState::Failed);
        held.heard((0, 1), &[failed], now);
        assert_eq!(held.failed((0, 1), None).as_deref(), Some("1 build failed"));
        let on = |sha: &str| RanOn::Commit(sha.repeat(40));
        held.heard((0, 3), &[Build { ran_on: Some(on("a")), ..build(BuildState::Failed) }], now);
        assert!(held.failed((0, 3), Some(&"a".repeat(12))).is_some());
        assert_eq!(held.failed((0, 3), Some(&"b".repeat(12))), None, "that was a commit before");
        assert_eq!(held.due(&[((0, 1), true), ((0, 2), false)], now), [(0, 2)]);
        assert_eq!(held.left(now), AT_ONCE);
        held.unheard((0, 1), now);
        assert!(held.failed((0, 1), None).is_some(), "a host that does not answer takes nothing back");
    }

    /// Agents that commit have the list read every 5 s: an hour of it, with every build of 40 stacked pull requests
    /// running, stays under what the host is asked at most. While nobody is there it asks nothing.
    #[gpui::test]
    fn an_hour_of_list_reads_stays_under_the_ceiling(cx: &mut TestAppContext) {
        let (main, cx, fake, feat, dir) = page_up(cx);
        let mut running: Vec<Build> = fake.builds(feat).unwrap();
        running.iter_mut().for_each(|b| b.state = BuildState::Running);
        let clock = Arc::new(AtomicU64::new(10_000));
        let (read, mut under) = (clock.clone(), "main".to_string());
        let mut rows = Vec::new();
        for n in 0..40 {
            let branch = format!("b{n}");
            let id = fake.open_as("ann", &branch, "main");
            fake.update_pr_destination(id, &under).unwrap();
            fake.set_builds(id, running.clone());
            let pr = PullRequest { author_is_me: true, ..fake.pr(&branch) };
            rows.push(murdock_core::stack::of_pull_request(&pr, "main"));
            under = branch;
        }
        let forge = Arc::new(Cached::new(fake.clone()).with_clock(move || read.load(Ordering::SeqCst)));
        let session = Session::over(Git::open(dir.path()).unwrap(), forge).unwrap();
        main.update(cx, |m, _| {
            m.window.window_active = true;
            m.repos[0].session = Arc::new(session);
            m.repos[0].read = Read::held(Load::Ready(rows));
            m.home.top = vec![0];
            m.rebuild_list();
        });
        let hour = |cx: &mut gpui::VisualTestContext| {
            let before = fake.calls("builds");
            for _ in 0..720 {
                main.update(cx, |m, cx| m.read_stack_builds(cx));
                cx.run_until_parked();
                cx.executor().advance_clock(Duration::from_secs(5));
                clock.fetch_add(5, Ordering::SeqCst);
            }
            fake.calls("builds") - before
        };
        let asked = hour(cx);
        assert!((160..=200).contains(&asked), "{asked}");
        main.update(cx, |m, _| m.window.window_active = false);
        assert_eq!(hour(cx), 0, "nobody is there");
        main.update(cx, |m, cx| {
            m.window.window_active = true;
            m.on_focus(cx);
        });
        let before = fake.calls("builds");
        cx.run_until_parked();
        assert_eq!(fake.calls("builds") - before, 40, "asked as somebody comes back");
    }
}
