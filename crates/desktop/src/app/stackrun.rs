use super::{
    Load, Main, Resume,
    mergeasked::{AskedMerge, Landing, MergeSaid, Then},
    runner::STUCK_AFTER,
    tabs::DetailKey,
    tasks::TaskMove,
    toasts::ToastAct,
};
use crate::{
    layer, select,
    theme::Theme,
    typo::{Role, Typeset},
    ui::{Button, DialogWidth, Modal, button, dialog, modal},
};
use gpui::prelude::*;
use gpui::{ClickEvent, Context, Div, div};
use murdock_core::{
    flow::{Next, Report, Stopped},
    forge::PrState,
    progress::{Progress, State},
    stack::{
        self, BranchInfo,
        effect::Agreed,
        merge::{Plan, STOPPED, Stage},
        said::Landed,
    },
    text::plural,
};
use std::{sync::Arc, time::Duration};

const LOOK: Duration = Duration::from_millis(200);

pub(super) struct StackRun {
    pub(super) repo: usize,
    id: u64,
    plan: Plan,
    rows: Vec<BranchInfo>,
    progress: Arc<Progress>,
    report: Option<Report>,
    moving: Option<TaskMove>,
    /// What the card showed of what follows.
    agreed: Agreed,
    on: Pressed,
    /// How what it stopped at stood once the sync after it was through.
    stood: Option<Stood>,
    /// What it stopped at was dealt with since, so its line goes.
    dealt: bool,
}

/// What a person or the host changes on a pull request that a run stopped at.
struct Stood {
    here: Option<String>,
    there: Option<String>,
    onto: String,
    draft: bool,
    approvals: u64,
}

impl Stood {
    /// A commit that one of them does not say is no change, and neither is a short one.
    fn differs(&self, now: &Self) -> bool {
        let moved = |was: &Option<String>, now: &Option<String>| {
            was.as_deref()
                .zip(now.as_deref())
                .is_some_and(|(was, now)| !murdock_core::git::same_commit(was, now))
        };
        moved(&self.here, &now.here)
            || moved(&self.there, &now.there)
            || (&self.onto, self.draft, self.approvals) != (&now.onto, now.draft, now.approvals)
    }
}

/// The page a merge was pressed on, whether it was for the whole stack or for what is under that page, and whether
/// it is asked for again.
#[derive(Clone, Copy)]
pub(super) struct Pressed {
    pub(super) pr: u64,
    pub(super) whole: bool,
    pub(super) again: bool,
}

impl StackRun {
    pub(super) fn going(&self) -> bool {
        self.report.is_none()
    }

    /// Reads off `rows` whether what it stopped at is dealt with: no longer open, or changed since, with what is here
    /// and on the host the same again. An approval is that only where the stop says so. A merge that is not known yet is looked at by itself (`look_asked`).
    fn look_at_stop(&mut self, rows: &[BranchInfo]) {
        let Some(report) = self.report.as_ref().filter(|r| r.asked().is_none()) else { return };
        let Some(stop) = report.stopped.as_ref() else { return };
        let row = rows.iter().find(|r| Some(&r.branch) == stop.at.as_ref());
        let Some((row, pr)) =
            row.and_then(|r| Some((r, r.pr.as_ref()?))).filter(|(_, p)| p.state == PrState::Open)
        else {
            self.dealt = true;
            return;
        };
        let now = Stood {
            here: row.facts.head.clone(),
            there: pr.source_commit.clone(),
            onto: pr.destination_branch.clone(),
            draft: pr.draft,
            approvals: if stop.reason.contains("approv") { pr.approvals } else { 0 },
        };
        // A list may leave out the commit a pull request is at.
        let same = now.here.is_none() || now.there.is_none() || pr.is_at(now.here.as_deref());
        let level = same && !row.facts.unpushed && row.facts.behind_origin == 0;
        match &self.stood {
            None => self.stood = Some(now),
            Some(was) => self.dealt |= was.differs(&now) && level && stop.reason != STOPPED,
        }
    }

    fn stages(&self) -> Vec<(u64, Stage)> {
        let stages = self.plan.stages(&self.progress.snapshot().1, self.report.as_ref());
        self.plan.steps.iter().map(|s| s.pr).zip(stages).collect()
    }

    fn has(&self, pr: u64) -> bool {
        self.plan.steps.iter().any(|s| s.pr == pr)
    }

    fn merged(&self) -> Vec<u64> {
        self.stages().into_iter().filter(|(_, s)| *s == Stage::Merged).map(|(pr, _)| pr).collect()
    }

    pub(super) fn count(&self) -> String {
        let of = self.plan.steps.len();
        match self.merged().len() {
            0 if self.plan.one_request => format!("merging {of} pull request{}", plural(of)),
            n if n == of => format!("{n} of {of} merged into {}", self.plan.trunk),
            n => format!("{n} of {of} merged"),
        }
    }

    pub(super) fn says(&self, pr: u64) -> Option<(String, Stage)> {
        let (_, stage) = self.stages().into_iter().find(|(id, _)| *id == pr)?;
        let says = match stage {
            Stage::Merged => "merged".to_string(),
            _ if !self.going() => return None,
            Stage::Merging => "merging".into(),
            Stage::Next => "open · next".into(),
            Stage::Open => "open".into(),
            Stage::Building(since) => match since.as_secs() / 60 {
                0 => "open · waiting for builds".into(),
                min => format!("open · waiting for builds · {min} min"),
            },
        };
        Some((says, stage))
    }

    pub(super) fn step(&self) -> Option<String> {
        let steps = self.progress.snapshot().1;
        self.going()
            .then(|| steps.into_iter().rev().find(|s| s.state == State::Running))
            .flatten()
            .map(|s| s.title)
    }

    /// A wait for builds asks the host all along, and a request has its own limit, but git
    /// asking a remote has none.
    pub(super) fn stuck(&self) -> bool {
        self.going() && self.progress.quiet() >= STUCK_AFTER
    }

    fn branch(&self, pr: u64) -> Option<&str> {
        self.plan.steps.iter().find(|s| s.pr == pr).map(|s| s.branch.as_str())
    }

    /// Whether it stopped at a merge the host still had, and this is that merge, whichever card holds
    /// it now.
    fn waits_for(&self, asked: &AskedMerge) -> bool {
        self.report.as_ref().is_some_and(|r| r.asked().is_some())
            && self.repo == asked.repo
            && asked.first().is_some_and(|pr| self.has(pr))
    }
}

#[derive(Clone)]
pub(super) struct Merging {
    repo: usize,
    branches: Vec<String>,
    pub(super) merged: Vec<String>,
    pub(super) so_far: stack::Merging,
}

impl Merging {
    pub(super) fn is_on(&self, repo: usize, members: &[BranchInfo]) -> bool {
        self.repo == repo && members.iter().any(|m| self.branches.contains(&m.branch))
    }
}

impl super::state::Cards {
    pub(super) fn run_of(&self, repo: usize, pr: u64) -> Option<&StackRun> {
        self.runs.iter().find(|r| r.repo == repo && r.has(pr))
    }

    pub(super) fn run_in(&mut self, repo: usize) -> Option<&mut StackRun> {
        self.runs.iter_mut().find(|r| r.repo == repo)
    }

    /// The merge a run stopped at as not known is known: landed, the stop goes; refused, it says so.
    pub(super) fn run_asked_settled(&mut self, kept: &AskedMerge, refused: Option<(u64, &str)>) {
        let Some(run) = self.runs.iter_mut().find(|r| r.waits_for(kept)) else { return };
        let stopped = refused.map(|(pr, why)| Stopped {
            at: run.branch(pr).map(str::to_string),
            reason: why.to_string(),
            next: Next::Again,
        });
        run.report.iter_mut().for_each(|r| r.stopped = stopped.clone());
    }

    /// The line under `branch` where a run stopped. What the host still has is read again, so that line
    /// is the kept merge's: the report says only what it was at first.
    pub(super) fn stop_line(&self, repo: usize, branch: &str) -> Option<String> {
        let run = self.run_on(repo, branch).filter(|r| !r.dealt)?;
        let report = run.report.as_ref()?;
        if report.asked().is_some() {
            let asked = self.asked.iter().find(|a| run.waits_for(a))?;
            return (run.branch(asked.first()?) == Some(branch)).then(|| asked.says());
        }
        let stop = report.stopped.as_ref().filter(|s| s.at.as_deref() == Some(branch))?;
        Some(match stop.reason.as_str() {
            STOPPED => "You stopped it here".to_string(),
            why => format!("Stopped here: {why}"),
        })
    }

    /// How many of the run whose card is `id` have merged.
    pub(super) fn merged_in(&self, id: u64) -> Option<Vec<u64>> {
        self.runs.iter().find(|r| r.id == id).map(StackRun::merged)
    }

    pub(super) fn stop_of(&self, repo: usize, id: u64) -> Option<String> {
        let run = self.runs.iter().find(|r| r.repo == repo && r.id == id)?;
        Some(run.report.as_ref()?.stopped.as_ref()?.describe())
    }

    fn run_on(&self, repo: usize, branch: &str) -> Option<&StackRun> {
        self.runs.iter().find(|r| r.repo == repo && r.rows.iter().any(|i| i.branch == branch))
    }

    pub(super) fn leave_up(&self) -> bool {
        self.leaving && self.leaves_a_merge()
    }

    /// A merge runs that somebody who quits should know of.
    fn leaves_a_merge(&self) -> bool {
        self.runs.iter().any(StackRun::going) || self.merges_one().is_some()
    }

    pub(super) fn merging(&self) -> Vec<Merging> {
        let of = |r: &StackRun| {
            let merged = r.merged();
            let names = |of: &dyn Fn(u64) -> bool| {
                r.plan.steps.iter().filter(|s| of(s.pr)).map(|s| s.branch.clone()).collect()
            };
            Merging {
                repo: r.repo,
                branches: names(&|_| true),
                merged: names(&|pr| merged.contains(&pr)),
                so_far: match (merged.len(), r.plan.steps.len()) {
                    (0, of) if r.plan.one_request => stack::Merging::AllAtOnce { of },
                    (merged, of) => stack::Merging::Each { merged, of },
                },
            }
        };
        self.runs.iter().filter(|r| r.going()).map(of).collect()
    }
}

/// What asks before the window closes over a merge that goes on.
pub(super) struct LeaveSays {
    title: String,
    /// The host has all it needs, and goes on without us.
    one_request: bool,
}

impl Main {
    pub(super) fn follow_run(
        &mut self,
        repo: usize,
        (plan, agreed, on): (&Plan, Agreed, Pressed),
        (id, progress): (u64, Arc<Progress>),
        moving: Option<TaskMove>,
        cx: &mut Context<Self>,
    ) {
        let Some(top) = plan.steps.last() else { return };
        let rows = self.home.stack_chain_at(repo, &top.branch);
        self.cards.runs.retain(|r| r.repo != repo);
        self.cards.runs.push(StackRun {
            repo,
            id,
            plan: plan.clone(),
            rows,
            progress,
            report: None,
            moving,
            agreed,
            on,
            stood: None,
            dealt: false,
        });
        cx.spawn(async move |this, cx| {
            let (mut shown, mut stepped) = (None, None);
            loop {
                cx.background_executor().timer(LOOK).await;
                let going = this
                    .update(cx, |this, cx| {
                        let Some(run) = this.cards.run_in(repo).filter(|r| r.id == id && r.going()) else {
                            return false;
                        };
                        let now: Vec<_> = run.plan.steps.iter().map(|s| run.says(s.pr)).collect();
                        let (now, merged) = ((now, run.step()), run.merged());
                        let left: Vec<(usize, u64)> = run
                            .plan
                            .steps
                            .iter()
                            .filter(|s| !merged.contains(&s.pr))
                            .map(|s| (repo, s.pr))
                            .collect();
                        let step = (merged.clone(), run.step());
                        if shown.as_ref() != Some(&now) {
                            shown = Some(now);
                            this.mark_merged(repo, &merged);
                            crate::frames::notify(cx);
                        }
                        if stepped.as_ref() != Some(&step) {
                            if stepped.is_some() {
                                this.read_moved(&left, true, cx);
                            }
                            stepped = Some(step);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !going {
                    break;
                }
            }
        })
        .detach();
    }

    /// The host said it merged these: no read takes Merged back, so a list read already under way does
    /// not bring Open back.
    pub(super) fn mark_merged(&mut self, repo: usize, prs: &[u64]) {
        for &id in prs {
            self.reading.drop_kept(|k| *k == DetailKey::Pr { repo, id });
        }
        if let Some(session) = self.repos.session(repo) {
            self.land(&session, prs.iter().map(|&id| super::guess::Landing::Merged(id)));
        }
    }

    pub(super) fn run_ended(&mut self, repo: usize, result: anyhow::Result<Report>, cx: &mut Context<Self>) {
        let Some(run) = self.cards.run_in(repo).filter(|r| r.going()) else { return };
        let report = result.unwrap_or_else(|e| {
            Report::stopped(Vec::new(), Stopped::at(&run.plan.steps[0].branch, format!("{e:#}"), Next::Again))
        });
        run.report = Some(report.clone());
        let (plan, merged, moving, on) = (run.plan.clone(), run.merged(), run.moving.take(), run.on);
        let agreed = std::mem::take(&mut run.agreed);
        let card = run.id;
        self.cards.merged_so_far(card, merged.clone());
        self.running.merge.shut();
        self.running.nothing_merged = None;
        self.cards.leaving = false;
        self.mark_merged(repo, &merged);
        self.drop_runs();
        let Some(top) = plan.steps.last() else { return };
        if let Some(moved) = report.plan_again() {
            return self.merge_anew(repo, on, moved, cx);
        }
        let (n, landed) = (plan.steps.len(), merged.len());
        let asked = report.asked().cloned();
        if landed > 0 {
            let whole = (report.stopped.is_none() && n >= 2).then_some(n);
            let landing = Landing { target: top.branch.clone(), prs: merged.clone(), whole, gone: None };
            self.after_landing(repo, landing, moving.clone(), cx);
        }
        let agreed = agreed.since(&report);
        let mut after = None;
        match (&report.stopped, &asked) {
            // The host has the request: it is kept and looked at again, and nothing is written.
            (Some(s), Some(asked)) => {
                let then = Then {
                    target: top.branch.clone(),
                    whole: (landed + asked.prs.len() == n && n >= 2).then_some(n),
                    moving,
                    held_sync: landed.checked_sub(1).map(|last| plan.steps[last].branch.clone()),
                    landed: merged,
                    agreed: agreed.clone(),
                };
                self.keep_asked(repo, asked.clone(), s.reason.clone(), then, cx);
            }
            (stop, _) => {
                let again = stop.is_some().then_some(top.pr);
                after = Some(MergeSaid { landed: Landed::of(&plan, merged, &report), again, on: on.pr });
            }
        }
        // After a merge that is not known yet the list is read again and nothing is synced.
        let synced = landed.checked_sub(1).filter(|_| asked.is_none());
        self.catch_up(repo, synced.map(|last| plan.steps[last].branch.clone()), Some(agreed), after, cx);
    }

    /// Nothing ran, as `moved` says. The run goes, and the card comes back with the plan as it is now where its page
    /// is still open.
    fn merge_anew(&mut self, repo: usize, on: Pressed, moved: &str, cx: &mut Context<Self>) {
        self.cards.runs.retain(|r| r.repo != repo);
        self.cards.drop_live(repo);
        let said = format!("Nothing was merged. {moved}");
        if self.reading.detail_key == Some(DetailKey::Pr { repo, id: on.pr }) {
            self.running.nothing_merged = Some((repo, on.pr, said.clone()));
            self.running.merge_anew = Some((repo, on));
            self.warn(said, None);
        } else {
            self.warn(said, Some(ToastAct::Resume(Resume::Merge { repo, pr: on.pr })));
        }
        self.after_write(repo, false, cx);
    }

    /// The list of `repo` was read again. While something runs there, the sync after a merge above all, it says nothing.
    pub(super) fn look_at_stop(&mut self, repo: usize) {
        if let Some(run) = self.cards.runs.iter_mut().find(|r| r.repo == repo && !self.ops.busy_in(repo))
            && let Some(Load::Ready(rows)) = self.repos.get(repo).map(|r| &r.read.state)
        {
            run.look_at_stop(rows);
        }
    }

    pub(super) fn show_merge_anew(&mut self, cx: &mut Context<Self>) {
        let read = |(repo, _): &mut (usize, Pressed)| self.repos.get(*repo).is_none_or(|r| !r.read.reading());
        let Some((repo, Pressed { pr, whole, .. })) = self.running.merge_anew.take_if(read) else { return };
        if self.reading.detail_key == Some(DetailKey::Pr { repo, id: pr }) && self.running.merge.is_none() {
            self.open_merge(whole, cx);
        }
    }

    pub(super) fn give_up_run(&mut self, repo: usize, cx: &mut Context<Self>) {
        let Some(run) = self.cards.run_in(repo).filter(|r| r.going()) else { return };
        run.progress.ask_stop();
        let next = run.stages().iter().position(|(_, s)| *s != Stage::Merged).unwrap_or(0);
        let why = "cancelled while it waited for an answer, which may still come; refresh to see";
        let stop = Stopped::at(&run.plan.steps[next].branch, why, Next::Again);
        self.run_ended(repo, Ok(Report::stopped(Vec::new(), stop)), cx);
    }

    pub(super) fn drop_runs(&mut self) {
        let shown: Vec<DetailKey> =
            self.tabs.iter().map(|t| t.key.clone()).chain(self.reading.detail_key.clone()).collect();
        self.cards.runs.retain(|r| {
            r.going()
                || shown
                    .iter()
                    .any(|k| matches!(k, DetailKey::Pr { repo, id } if *repo == r.repo && r.has(*id)))
        });
    }

    pub(in crate::app) fn chain_shown(&self, repo: usize, branch: &str) -> Vec<BranchInfo> {
        let listed = |b: &str| self.info_of(repo, b).is_some();
        let Some(run) = self.cards.run_on(repo, branch) else {
            return self.home.stack_chain_at(repo, branch);
        };
        let on = match listed(branch) {
            true => Some(branch),
            false => run.rows.iter().map(|i| i.branch.as_str()).find(|b| listed(b)),
        };
        let live = on.map(|b| self.home.stack_chain_at(repo, b)).unwrap_or_default();
        if live.is_empty() {
            return run.rows.clone();
        }
        let merged = run.merged();
        let gone = |i: &&BranchInfo| {
            let took = run.going() || i.pr.as_ref().is_some_and(|p| merged.contains(&p.id));
            took && !live.iter().any(|l| l.branch == i.branch)
        };
        run.rows.iter().filter(gone).cloned().chain(live.iter().cloned()).collect()
    }

    pub(in crate::app) fn run_head(&self, repo: usize, pr: u64, t: &Theme) -> Option<Div> {
        let run = self.cards.run_of(repo, pr)?;
        let whole = run.merged().len() == run.plan.steps.len();
        if !run.going() && !whole {
            return None;
        }
        let says = div()
            .typeset(t, Role::Small)
            .text_color(t.text_muted)
            .whitespace_nowrap()
            .child(select::label(run.count()));
        Some(says)
    }

    pub(in crate::app) fn stop_button(&self, repo: usize, cx: &mut Context<Self>) -> Option<Button> {
        let run = self.cards.runs.iter().find(|r| r.repo == repo && r.going() && !r.plan.one_request)?;
        let stopping = run.progress.stopping();
        Some(
            button("stop-run", if stopping { "Stopping…" } else { "Stop" })
                .room_for(["Stopping…"])
                .small()
                .outlined()
                .disabled(stopping)
                .tooltip(match stopping {
                    true => "Ends when the host has answered what it was asked",
                    false => "End it after what it is doing now; what has not merged stays open",
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(run) = this.cards.run_in(repo) {
                        tracing::info!(target: "murdock::ui", "merge stack: stop asked");
                        run.progress.ask_stop();
                    }
                    crate::frames::notify(cx);
                })),
        )
    }

    pub(in crate::app) fn run_stop(
        &self,
        repo: usize,
        branch: &str,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let run = self.cards.run_on(repo, branch)?;
        let says = self.cards.stop_line(repo, branch)?;
        let top = run.plan.steps.last()?.pr;
        let on = run.on.pr;
        let onward =
            matches!(&self.reading.detail_key, Some(DetailKey::Pr { id, .. }) if run.merged().contains(id));
        Some(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap_1()
                .pb_2()
                .child(
                    div()
                        .id("run-stop")
                        .typeset(t, Role::Meta)
                        .text_color(t.warning)
                        .whitespace_normal()
                        .child(select::read(says)),
                )
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .when(onward, |d| {
                            d.child(
                                button("run-resume", "Merge the rest")
                                    .small()
                                    .outlined()
                                    .tooltip(
                                        "Preview the merge of what is left; nothing lands until you confirm",
                                    )
                                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                        this.resume(Resume::Merge { repo, pr: top }, window, cx)
                                    })),
                            )
                        })
                        .when(self.cards.has_stopped(repo, on), |d| {
                            d.child(
                                button("run-open", "Open")
                                    .small()
                                    .tooltip("What ran, and where it stopped")
                                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                        this.open_merge_of(repo, on, window, cx)
                                    })),
                            )
                        }),
                ),
        )
    }

    pub(super) fn may_leave(&mut self, cx: &mut Context<Self>) -> bool {
        self.cards.leaving = self.cards.leaves_a_merge();
        crate::frames::notify(cx);
        !self.cards.leaving
    }

    /// What closes the window from in here: gpui asks its own handler only where the system closes it.
    pub(super) fn close_window(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        self.keep_for_good(cx);
        if self.may_leave(cx) {
            crate::window_state::save(window.bounds());
            window.remove_window();
        }
    }

    pub(super) fn leave_modal(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Modal> {
        if !self.draws_layer(super::Layer::Leave, cx) {
            return None;
        }
        let now = || match self.cards.runs.iter().find(|r| r.going()) {
            Some(run) => Some(LeaveSays {
                title: format!("A stack is merging: {}", run.count()),
                one_request: run.plan.one_request,
            }),
            None => self.cards.merges_one().map(|(pr, asked)| LeaveSays {
                title: format!("A pull request is merging: #{pr}"),
                one_request: asked,
            }),
        };
        let says = self.cards.leave_drawn.shows(self.cards.leave_up(), now)?;
        let stay = |this: &mut Self, cx: &mut Context<Self>| {
            this.cards.leaving = false;
            crate::frames::notify(cx);
        };
        let about = match says.one_request {
            true => "The host was asked, and goes on without this window.",
            false => "Quitting ends it here. What has not merged stays open.",
        };
        let body = dialog("leave", DialogWidth::Narrow)
            .title(says.title.clone())
            .about(div().typeset(t, Role::Small).whitespace_normal().child(select::read(about)))
            .actions([
                button("leave-quit", "Quit")
                    .small()
                    .outlined()
                    .on_click(|_: &ClickEvent, _, cx| cx.quit())
                    .into_any_element(),
                button("leave-stay", "Keep merging")
                    .small()
                    .primary()
                    .shortcut("back")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| stay(this, cx)))
                    .into_any_element(),
            ])
            .draw(t);
        Some(
            modal(t, body, layer::OVER_DIALOG)
                .shuts(cx.listener(move |this, _: &gpui::MouseDownEvent, _, cx| stay(this, cx))),
        )
    }
}
