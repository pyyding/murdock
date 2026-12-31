use super::in_step::{Reader, Reads};
use super::{Load, Main, OrGone, Resume, undo};
use crate::off::Off;
use gpui::{Context, Task, Window};
use murdock_core::{
    notice,
    trace::{Flow, Outcome},
    usage::Event,
};
use std::sync::Arc;

use std::time::{Duration, Instant};

use murdock_core::progress::Progress;
use murdock_core::stack::BranchInfo;

pub(super) const STUCK_AFTER: Duration = Duration::from_secs(60);
pub(super) const OP_DEADLINE: Duration = Duration::from_secs(5 * 60);
pub(super) const CANCEL_AFTER: Duration = Duration::from_secs(10);

pub(super) const MERGE_STACK: &str = "merge-stack";
pub(super) const PUSH_OVER: &str = "push-over";
pub(super) const COMMENT: &str = "comment";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OpKind {
    Push,
    Act,
    Host(u64),
}

impl OpKind {
    fn latch(self) -> Option<u64> {
        match self {
            OpKind::Host(id) => Some(id),
            _ => None,
        }
    }
}

pub(super) enum Start {
    Now(StartNow),
    InWindow(gpui::AnyWindowHandle, StartInWindow),
}

/// A write that waits for the one before it to end.
pub(super) struct Queued {
    pub(super) id: u64,
    pub(super) spec: OpSpec,
    pub(super) start: Start,
}

pub(super) type StartNow = Box<dyn FnOnce(&mut Main, &mut Context<Main>)>;
pub(super) type StartInWindow = Box<dyn FnOnce(&mut Main, &mut Window, &mut Context<Main>)>;

#[derive(Debug, Clone)]
pub(super) struct OpSpec {
    pub(super) flow: &'static str,
    pub(super) target: String,
    pub(super) label: String,
    pub(super) kind: OpKind,
    pub(super) repo: usize,
    pub(super) branch: Option<String>,
    /// The other branches it sends, merges or puts back.
    pub(super) also: Vec<String>,
    /// The guesses laid for this write (`app::guess`): they end with it, whichever way it ends.
    pub(super) guesses: Vec<u64>,
}

pub(super) struct Running {
    pub(super) id: u64,
    pub(super) spec: OpSpec,
    started: Instant,
    stuck_logged: bool,
    /// The wait for the result. Dropping it is Cancel: the blocking work runs on to its end on
    /// its thread, and what it returns is thrown away.
    task: Option<Task<()>>,
}

impl Running {
    pub(super) fn elapsed(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.started)
    }
}

#[derive(Default)]
pub(super) struct Ops {
    running: Vec<Running>,
    next: u64,
}

impl OpSpec {
    /// One write to a pull request of the host.
    pub(super) fn on_pr(repo: usize, id: u64, flow: &'static str, label: impl Into<String>) -> Self {
        Self {
            flow,
            target: format!("#{id}"),
            label: label.into(),
            kind: OpKind::Host(id),
            repo,
            branch: None,
            guesses: Vec::new(),
            also: Vec::new(),
        }
    }

    /// Whether it is that branch's own work.
    pub(super) fn names(&self, repo: usize, branch: &str) -> bool {
        self.repo == repo && self.branch.iter().chain(&self.also).any(|b| b == branch)
    }

    pub(super) fn pushes(&self) -> bool {
        self.kind == OpKind::Push || self.flow == PUSH_OVER
    }

    /// Whether the press changed nothing but its guesses and its card, so that it can be taken back while it waits.
    /// A comment, a verdict and a decline lay more, which only their answer takes off.
    pub(super) fn takes_back(&self) -> bool {
        self.pushes() || ["restack", "pull", "sync-pr", "fold", MERGE_STACK].contains(&self.flow)
    }

    fn ends_itself(&self) -> bool {
        self.flow == MERGE_STACK
    }
}

/// A label as what goes on: "approve #3" is "Approving #3".
pub(super) fn doing(label: &str) -> String {
    const DOING: [(&str, &str); 23] = [
        ("open", "Opening"),
        ("restack", "Restacking"),
        ("stack", "Stacking"),
        ("delete", "Deleting"),
        ("merge", "Merging"),
        ("pull", "Pulling"),
        ("push", "Pushing"),
        ("check", "Checking"),
        ("back", "Going back"),
        ("dismiss", "Dismissing"),
        ("show", "Showing"),
        ("remove", "Removing"),
        ("untrack", "Untracking"),
        ("rebase", "Rebasing"),
        ("clean", "Cleaning"),
        ("move", "Moving"),
        ("close", "Closing"),
        ("rename", "Renaming"),
        ("approve", "Approving"),
        ("unapprove", "Unapproving"),
        ("undo", "Undoing"),
        ("request", "Requesting"),
        ("take", "Taking"),
    ];
    let (first, rest) = label.split_once(' ').unwrap_or((label, ""));
    match DOING.iter().find(|(does, _)| *does == first) {
        Some((_, doing)) => format!("{doing} {rest}").trim_end().to_string(),
        None => notice::capitalised(label),
    }
}

/// Whether work that begins makes what a stopped one would carry on old: it moves branches of the same
/// repository. An approval or a comment does not.
fn overtakes(spec: &OpSpec, stopped: Option<&Resume>) -> bool {
    match stopped {
        Some(Resume::Op(repo, _))
        | Some(Resume::Merge { repo, .. } | Resume::Push { repo, .. } | Resume::Undo { repo, .. }) => {
            spec.repo == *repo && spec.kind.latch().is_none()
        }
        _ => true,
    }
}

impl Ops {
    pub(super) fn start(&mut self, spec: OpSpec, now: Instant) -> Option<u64> {
        if self.holder(&spec).is_some() {
            return None;
        }
        self.next += 1;
        let id = self.next;
        self.running.push(Running { id, spec, started: now, stuck_logged: false, task: None });
        Some(id)
    }

    pub(super) fn attach(&mut self, id: u64, task: Task<()>) {
        if let Some(r) = self.running.iter_mut().find(|r| r.id == id) {
            r.task = Some(task);
        }
    }

    pub(super) fn finish(&mut self, id: u64) -> Option<Running> {
        let ix = self.running.iter().position(|r| r.id == id)?;
        Some(self.running.remove(ix))
    }

    /// How many have started so far.
    pub(super) fn begun(&self) -> u64 {
        self.next
    }

    pub(super) fn any(&self) -> bool {
        !self.running.is_empty()
    }

    pub(super) fn holder(&self, spec: &OpSpec) -> Option<&Running> {
        self.running.iter().find(|r| r.spec.repo == spec.repo && r.spec.kind.latch() == spec.kind.latch())
    }

    pub(super) fn specs(&self) -> impl Iterator<Item = &OpSpec> {
        self.running.iter().map(|r| &r.spec)
    }

    pub(super) fn any_of(&self, like: impl Fn(&OpSpec) -> bool) -> bool {
        self.running.iter().any(|r| like(&r.spec))
    }

    pub(super) fn busy_in(&self, repo: usize) -> bool {
        self.running.iter().any(|r| r.spec.repo == repo && r.spec.kind.latch().is_none())
    }

    pub(super) fn kind_in(&self, repo: usize, kind: OpKind) -> bool {
        self.running.iter().any(|r| r.spec.repo == repo && r.spec.kind == kind)
    }

    pub(super) fn branches(&self) -> Vec<(usize, String)> {
        let of = |s: &OpSpec| s.branch.iter().chain(&s.also).map(|b| (s.repo, b.clone())).collect::<Vec<_>>();
        self.specs().flat_map(of).collect()
    }

    pub(super) fn cancellable(&self, now: Instant) -> Option<&Running> {
        let over = |r: &&Running| r.elapsed(now) >= CANCEL_AFTER && !r.spec.ends_itself();
        self.running.iter().filter(over).min_by_key(|r| r.started)
    }

    pub(super) fn merging_stack(&self, repo: usize) -> Option<&Running> {
        self.running.iter().find(|r| r.spec.repo == repo && r.spec.ends_itself())
    }

    pub(super) fn newly_stuck(&mut self, now: Instant) -> Vec<&Running> {
        let mut out = Vec::new();
        for r in &mut self.running {
            if !r.stuck_logged && r.elapsed(now) >= STUCK_AFTER && !r.spec.ends_itself() {
                r.stuck_logged = true;
                out.push(&*r);
            }
        }
        out
    }
}

impl Ops {
    pub(super) fn would_wait(&self, spec: &OpSpec) -> bool {
        self.holder(spec).is_some()
    }
}

impl crate::app::Main {
    /// Whether the merge of this one pull request is on its way, or waits for another write to end. A stack's is a run
    /// (`Cards::run_of`).
    pub(super) fn merging(&self, repo: usize, id: u64) -> bool {
        let target = format!("#{id}");
        let its = |s: &OpSpec| s.repo == repo && s.flow == "merge" && s.target == target;
        self.ops.any_of(its) || self.running.waiting().any(its)
    }
}

impl crate::app::Repos {
    pub(in crate::app) fn operation_context(&self, spec: &OpSpec) -> String {
        format!(
            "Attempted: {}\nFlow: {}\nTarget: {}\nBranch: {}\n{}",
            spec.label,
            spec.flow,
            spec.target,
            spec.branch.as_deref().unwrap_or("unspecified"),
            self.where_of(spec.repo)
        )
    }

    /// The same of a read, which no person started.
    pub(in crate::app) fn read_context(&self, repo: usize) -> String {
        let here = self[repo].branch.as_ref().map(|st| st.branch.as_str()).unwrap_or("unspecified");
        format!("Attempted: read the repository\nChecked out: {here}\n{}", self.where_of(repo))
    }

    fn where_of(&self, repo: usize) -> String {
        let session = &self[repo].session;
        format!(
            "Repository: {}\nGit directory: {}",
            session.repo.full_name(),
            session.git_dir().map(|p| p.display().to_string()).unwrap_or_else(|| "no local checkout".into())
        )
    }
}

impl Main {
    pub(super) fn queue_op(&mut self, spec: OpSpec, start: Start, cx: &mut Context<Self>) {
        let ahead = self.ops.holder(&spec).map(|r| r.spec.label.clone()).unwrap_or_default();
        tracing::info!(target: "murdock::ui", "{}: queued behind {ahead}", spec.label);
        self.notice(notice::Tone::Info, format!("Waiting for {ahead}: then {}", spec.label));
        self.running.queued += 1;
        self.running.queue.push(Queued { id: self.running.queued, spec, start });
        crate::frames::notify(cx);
    }

    pub(super) fn start_queued(&mut self, cx: &mut Context<Self>) {
        let mut ix = 0;
        while ix < self.running.queue.len() {
            if self.ops.holder(&self.running.queue[ix].spec).is_some() {
                ix += 1;
                continue;
            }
            let Queued { id, spec, start } = self.running.queue.remove(ix);
            self.cards.its_turn(id);
            tracing::info!(target: "murdock::ui", "{}: its turn", spec.label);
            match start {
                Start::Now(start) => start(self, cx),
                Start::InWindow(window, start) => {
                    cx.spawn(async move |this, cx| {
                        window
                            .update(cx, |_, window, cx| {
                                this.update(cx, |this, cx| start(this, window, cx)).ok();
                            })
                            .ok();
                    })
                    .detach();
                }
            }
        }
    }

    pub(super) fn run_op<T: Send + 'static>(
        &mut self,
        spec: OpSpec,
        work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.run_op_judged(spec, work, |_| Outcome::Ok, done, cx);
    }

    pub(super) fn run_op_judged<T: Send + 'static>(
        &mut self,
        spec: OpSpec,
        work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
        judge: impl FnOnce(&T) -> Outcome + Send + 'static,
        done: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.ops.would_wait(&spec) {
            let queued = spec.clone();
            let start = move |this: &mut Self, cx: &mut Context<Self>| {
                this.run_op_judged(spec, work, judge, done, cx)
            };
            return self.queue_op(queued, Start::Now(Box::new(start)), cx);
        }
        let progress = self.cards.card_progress(spec.repo);
        self.run_op_into(spec, progress, work, judge, done, cx);
    }

    pub(super) fn run_op_into<T: Send + 'static>(
        &mut self,
        spec: OpSpec,
        progress: Option<Arc<Progress>>,
        work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
        judge: impl FnOnce(&T) -> Outcome + Send + 'static,
        done: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let work = self.on_what_stands(&spec, work);
        let reads = self.reads_left(&spec);
        let (flow, target) = (spec.flow, spec.target.clone());
        let Some(id) = self.begin_op(spec, cx) else { return };
        let ledger_target = target.clone();
        let task = cx.spawn(async move |this, cx| {
            let ((result, outcome), back, left) = cx
                .background_executor()
                .off(move || {
                    let was = reads.as_ref().and_then(Reader::stamp);
                    let out = reported(progress, || judged(flow, target, work, judge));
                    (out, undo::way_back(), reads.map(|reads| reads.read(was)).unwrap_or_default())
                })
                .await;
            this.update(cx, |this, cx| {
                this.ended(id, (flow, ledger_target), (result, outcome), (back, left), done, cx);
            })
            .or_gone();
        });
        self.ops.attach(id, task);
    }

    pub(super) fn run_op_in<T: Send + 'static>(
        &mut self,
        spec: OpSpec,
        work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ops.would_wait(&spec) {
            let queued = spec.clone();
            let start = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.run_op_in(spec, work, done, window, cx)
            };
            return self.queue_op(queued, Start::InWindow(window.window_handle(), Box::new(start)), cx);
        }
        let progress = self.cards.card_progress(spec.repo);
        let work = self.on_what_stands(&spec, work);
        let reads = self.reads_left(&spec);
        let (flow, target) = (spec.flow, spec.target.clone());
        let Some(id) = self.begin_op(spec, cx) else { return };
        let ledger_target = target.clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            let ((result, outcome), back, left) = cx
                .background_executor()
                .off(move || {
                    let was = reads.as_ref().and_then(Reader::stamp);
                    let out = reported(progress, || judged(flow, target, work, |_| Outcome::Ok));
                    (out, undo::way_back(), reads.map(|reads| reads.read(was)).unwrap_or_default())
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                let done = |this: &mut Self, result, cx: &mut Context<Self>| done(this, result, window, cx);
                this.ended(id, (flow, ledger_target), (result, outcome), (back, left), done, cx);
            })
            .or_gone();
        });
        self.ops.attach(id, task);
    }

    fn ended<T>(
        &mut self,
        id: u64,
        (flow, target): (&'static str, String),
        (result, outcome): (anyhow::Result<T>, Outcome),
        (back, left): (Option<murdock_core::git::journal::Entry>, Reads),
        done: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) {
        if let Some((started, repo, host)) = self.finish_op(id) {
            self.record_flow(repo, flow, target, outcome, started);
            (self.running.op_started, self.running.op_repo) = (Some(started), Some(repo));
            if let Err(error) = &result
                && let Some(context) = &mut self.running.op_context
            {
                context.push_str(&format!("\n\nFull error:\n{error:?}"));
            }
            self.running.way_back = back.map(|entry| (repo, entry));
            let said = self.history.activity_seq;
            let whole = result.is_ok() && outcome == Outcome::Ok;
            let Reads { there, late } = left;
            let moved = there.is_some_and(|left| self.lay_left(repo, left, whole, cx));
            done(self, result, cx);
            self.running.rows_here = false;
            self.read_front(repo, moved, cx);
            if let Some(late) = late {
                self.lay_late(repo, late, whole, cx);
            }
            self.merge_answers_old(repo, cx);
            (self.running.op_started, self.running.op_repo) = (None, None);
            (self.running.op_context, self.running.way_back) = (None, None);
            if !host {
                self.settle_card(repo, said, outcome, cx);
            }
        }
        self.start_queued(cx);
    }

    /// `work`, which for a pull request shown as it was last read first asks the host whether it still is so.
    fn on_what_stands<T>(
        &self,
        spec: &OpSpec,
        work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
    ) -> impl FnOnce() -> anyhow::Result<T> + Send + 'static {
        let stands = self.still_stands(spec);
        move || {
            stands()?;
            work()
        }
    }

    /// What asks that. A write that closes its page first takes it before, while the page says how old it is.
    pub(super) fn still_stands(&self, spec: &OpSpec) -> impl FnOnce() -> anyhow::Result<()> + Send + 'static {
        let old = self.read_last(spec).zip(self.repos.session(spec.repo));
        move || old.map_or(Ok(()), |(read, session)| session.still_as_read(&read))
    }

    /// The pull request `spec` writes to, where what is shown of it is from before the host went away. A new
    /// comment rests on nothing of it.
    fn read_last(&self, spec: &OpSpec) -> Option<murdock_core::forge::PullRequest> {
        let id = match spec.kind {
            _ if spec.flow == COMMENT => return None,
            OpKind::Host(id) => id,
            _ => spec.target.strip_prefix('#')?.parse().ok()?,
        };
        let page = match self.reading.detail() {
            Some(Load::Ready(c)) if self.reading.detail_repo() == Some(spec.repo) => Some(c),
            _ => None,
        };
        if let Some(c) = page.filter(|c| c.pr.as_ref().is_some_and(|p| p.id == id)) {
            return c.last_read.and(c.pr.clone());
        }
        let Load::Ready(rows) = self.home.rows() else { return None };
        let of = |info: &&BranchInfo| info.pr.as_ref().is_some_and(|p| p.id == id);
        let row = super::list::infos_of(rows, spec.repo).into_iter().find(of);
        row.filter(|_| self.host_is_away(spec.repo)).and_then(|info| info.pr.clone())
    }

    /// A write to `repo` ended, refused ones included, as one with no answer may have been made. What
    /// it made old the cache says (`Forge::rules_old_since`); here it is asked for again.
    fn merge_answers_old(&mut self, repo: usize, cx: &mut Context<Self>) {
        self.reading.merge_card.take_if(|card| card.repo == repo);
        self.ask_old_rules(cx);
    }

    fn record_flow(
        &mut self,
        repo: usize,
        flow: &'static str,
        target: String,
        outcome: Outcome,
        started: Instant,
    ) {
        self.record_usage(
            repo,
            Event::Flow {
                flow: flow.to_string(),
                target,
                outcome: outcome.to_string(),
                ms: started.elapsed().as_millis() as u64,
            },
        );
    }

    pub(super) fn begin_op(&mut self, spec: OpSpec, cx: &mut Context<Self>) -> Option<u64> {
        tracing::info!(target: "murdock::ui", "{}", spec.label);
        let (label, timed) = (spec.label.clone(), !spec.ends_itself());
        let refused = spec.clone();
        let Some(id) = self.ops.start(spec, Instant::now()) else {
            tracing::info!(target: "murdock::ui", "{label}: refused, the repository has a write in flight");
            self.unanswered(&refused, cx);
            return None;
        };
        self.notices.held.take_if(|a| overtakes(&refused, a.resume.as_ref()));
        self.note(format!("{}…", doing(&label)));
        crate::frames::notify(cx);
        if timed {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(OP_DEADLINE).await;
                this.update(cx, |this, cx| this.op_deadline(id, cx)).or_gone();
            })
            .detach();
        }
        Some(id)
    }

    fn finish_op(&mut self, id: u64) -> Option<(Instant, usize, bool)> {
        let r = self.ops.finish(id)?;
        self.expire_guesses();
        self.running.op_context = Some(self.repos.operation_context(&r.spec));
        Some((r.started, r.spec.repo, r.spec.kind.latch().is_some()))
    }

    pub(super) fn op_deadline(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(r) = self.ops.finish(id) else { return };
        let ms = r.elapsed(Instant::now()).as_millis();
        tracing::warn!(
            target: "murdock::flow",
            flow = %r.spec.flow,
            target = %r.spec.target,
            outcome = %Outcome::Timeout,
            steps = "-",
            ms,
            git = 0,
            http = 0,
            "{} {}: no answer in {} min",
            r.spec.flow,
            r.spec.target,
            OP_DEADLINE.as_secs() / 60
        );
        let says = format!(
            "{} failed: no answer in {} minutes — the host or git may still be working; refresh to see",
            r.spec.label,
            OP_DEADLINE.as_secs() / 60
        );
        self.gave_up(r, Outcome::Timeout, says, cx);
    }

    pub(super) fn cancel_op(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(r) = self.ops.finish(id) else { return };
        let ms = r.elapsed(Instant::now()).as_millis();
        tracing::info!(
            target: "murdock::flow",
            flow = %r.spec.flow,
            target = %r.spec.target,
            outcome = %Outcome::Cancelled,
            steps = "-",
            ms,
            git = 0,
            http = 0,
            "{} {}: cancelled",
            r.spec.flow,
            r.spec.target
        );
        let says =
            format!("{} cancelled — whatever it had started may still finish; refresh to see", r.spec.label);
        self.gave_up(r, Outcome::Cancelled, says, cx);
    }

    /// Nothing waits for `r` any more. A run of a stack tells of itself, and reads the list as it ends.
    fn gave_up(&mut self, r: Running, outcome: Outcome, says: String, cx: &mut Context<Self>) {
        self.running.op_context = Some(self.repos.operation_context(&r.spec));
        self.running.op_repo = Some(r.spec.repo);
        let (repo, stack) = (r.spec.repo, r.spec.ends_itself());
        match stack {
            true => self.give_up_run(repo, cx),
            false => self.fail(says),
        }
        self.running.op_context = None;
        self.running.op_repo = None;
        self.unanswered(&r.spec, cx);
        drop(r);
        self.settle_card(repo, 0, outcome, cx);
        if !stack {
            self.after_write(repo, true, cx);
        }
        self.start_queued(cx);
    }

    pub(super) fn check_stuck(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let stuck: Vec<(&'static str, String, u128)> = self
            .ops
            .newly_stuck(now)
            .into_iter()
            .map(|r| (r.spec.flow, r.spec.target.clone(), r.elapsed(now).as_millis()))
            .collect();
        for (flow, target, ms) in stuck {
            tracing::warn!(target: "murdock::flow", stuck = true, flow = %flow, target = %target, ms, "{flow} {target}: stuck");
            crate::frames::notify(cx);
        }
    }
}

fn judged<T>(
    flow: &'static str,
    target: String,
    work: impl FnOnce() -> anyhow::Result<T>,
    judge: impl FnOnce(&T) -> Outcome,
) -> (anyhow::Result<T>, Outcome) {
    let mut outcome = Outcome::Failed;
    let result = Flow::run_judged(flow, target, work, |v| {
        outcome = judge(v);
        outcome
    });
    (result, outcome)
}

fn reported<T>(
    progress: Option<Arc<Progress>>,
    work: impl FnOnce() -> (anyhow::Result<T>, Outcome),
) -> (anyhow::Result<T>, Outcome) {
    let Some(progress) = progress else { return work() };
    progress.reopen();
    let out = {
        let _on = progress.attach();
        work()
    };
    progress.finish(out.0.as_ref().err().map(|e| format!("{e:#}")).as_deref());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(repo: usize, kind: OpKind) -> OpSpec {
        OpSpec {
            guesses: Vec::new(),
            also: Vec::new(),
            flow: "restack",
            target: "feat".into(),
            label: "restacking".into(),
            kind,
            repo,
            branch: Some("feat".into()),
        }
    }

    #[test]
    fn every_verdict_is_told_as_what_goes_on() {
        use crate::app::ops::Review;
        for r in [Review::Approve, Review::Unapprove, Review::RequestChanges, Review::UnrequestChanges] {
            let says = doing(&format!("{} #3", r.label()));
            assert!(says.split(' ').next().is_some_and(|w| w.ends_with("ing")), "{says}");
        }
    }

    #[test]
    fn one_write_per_repository_and_another_repository_is_not_held() {
        let now = Instant::now();
        let mut ops = Ops::default();
        let first = ops.start(spec(0, OpKind::Act), now).expect("nothing running");
        assert!(ops.start(spec(0, OpKind::Push), now).is_none(), "the same repository is held");
        assert!(ops.start(spec(1, OpKind::Push), now).is_some(), "another repository is not");
        assert!(ops.busy_in(0) && !ops.kind_in(0, OpKind::Push));
        assert_eq!(ops.branches(), [(0, "feat".to_string()), (1, "feat".to_string())]);

        let comment = ops.start(spec(0, OpKind::Host(7)), now).expect("a host write is not held by git work");
        assert!(ops.start(spec(0, OpKind::Host(7)), now).is_none(), "the same pull request is held");
        assert!(ops.start(spec(0, OpKind::Host(8)), now).is_some(), "another pull request is not");
        assert!(ops.finish(comment).is_some());

        assert!(ops.finish(first).is_some());
        assert!(ops.finish(first).is_none(), "a latch releases once");
        assert!(!ops.busy_in(0));
        assert!(ops.start(spec(0, OpKind::Act), now).is_some(), "the next op starts");
    }

    #[test]
    fn a_stack_s_merge_is_not_given_up_on_while_it_waits_for_builds() {
        let t0 = Instant::now();
        let mut ops = Ops::default();
        ops.start(OpSpec { guesses: Vec::new(), flow: MERGE_STACK, ..spec(0, OpKind::Act) }, t0).unwrap();
        assert!(ops.cancellable(t0 + OP_DEADLINE).is_none());
        assert!(ops.newly_stuck(t0 + OP_DEADLINE).is_empty());
    }

    #[test]
    fn a_long_run_is_offered_a_cancel_then_reported_stuck_once() {
        let t0 = Instant::now();
        let mut ops = Ops::default();
        let id = ops.start(spec(0, OpKind::Act), t0).unwrap();
        assert!(ops.cancellable(t0 + Duration::from_secs(5)).is_none());
        assert_eq!(ops.cancellable(t0 + CANCEL_AFTER).map(|r| r.id), Some(id));
        assert!(ops.newly_stuck(t0 + Duration::from_secs(30)).is_empty());
        assert_eq!(ops.newly_stuck(t0 + STUCK_AFTER).len(), 1);
        assert!(ops.newly_stuck(t0 + STUCK_AFTER * 2).is_empty(), "reported once, not every tick");
        assert!(ops.finish(id).is_some());
        assert!(ops.finish(id).is_none());
        assert!(!ops.any());
    }
}
