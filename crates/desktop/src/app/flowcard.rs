mod clean;
mod placed;
#[cfg(test)]
mod plan_still;
mod runs;

use super::activity::untimed;
use super::{AgentPrompt, Main, OrGone, Resume, ops::StackOp, plural};
use crate::off::Off;
use crate::settings::widgets::command;
use crate::typo::{Role, Size, Typeset};
use crate::{
    icon::Icon,
    select,
    session::Session,
    theme::{Theme, mono},
    ui::{
        Button, ButtonStyle, DialogWidth, Modal, Tips, button, copy_button, dialog, held_back,
        labeled_checkbox, meta, modal, muted, spinner_small,
    },
};
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Div, FontWeight, SharedString, div, px};
use murdock_core::{
    brand::NAME,
    config::SyncHow,
    flow::ByHand,
    notice,
    stack::BranchStatus,
    trace::{Outcome, timed},
};
use std::{sync::Arc, time::Duration};

use murdock_core::progress::{Progress, State, Step};
use murdock_core::stack::plan::{self as flow_plan, Plan};
use murdock_core::stack::{Take, newer};

use crate::icon;

#[derive(Debug, Clone)]
pub(super) enum Work {
    Stack(StackOp),
    Push { branch: (String, Option<String>), draft: bool },
    ForcePush { branch: String },
    PushStack { top: String },
    Cleanup,
}

impl Work {
    fn title(&self) -> String {
        match self {
            Work::Stack(StackOp::Update(b)) => format!("Restack {b}"),
            Work::Stack(StackOp::Pull { branch, .. }) => format!("Pull {branch}"),
            Work::Stack(StackOp::PushOver(b)) => format!("Push {b} over origin"),
            Work::Stack(StackOp::PushTrunk(b)) => format!("Push {b}"),
            Work::Stack(StackOp::Delete(b)) => format!("Delete {b}"),
            Work::Stack(StackOp::Rename { from, to, .. }) => {
                format!("Rename {from} to {to}, here and on the host")
            }
            Work::Stack(StackOp::CleanUp { .. }) => "Clean up merged branches on this computer".into(),
            Work::Stack(op) => notice::capitalised(&op.label()),
            Work::Push { branch: (b, Some(p)), .. } => format!("Push {b} and open its PR onto {p}"),
            Work::Push { branch: (b, None), .. } => format!("Push {b}"),
            Work::ForcePush { branch } => {
                format!("Force push {branch}: replace what origin holds with these commits")
            }
            Work::PushStack { top } => {
                format!("Push the stack up to {top}, opening a pull request for each local one")
            }
            Work::Cleanup => "Leave the merged branch: local only, the host is not touched".into(),
        }
    }

    /// By the plan it runs, where that is read.
    fn verb(&self, plan: Option<&Plan>) -> SharedString {
        if let Work::Stack(StackOp::Rename { approved: Some(p), .. }) = self
            && let Some(pr) = p.replaces()
        {
            return format!("Replace #{}", pr.id).into();
        }
        match self {
            Work::Stack(StackOp::Update(_)) => "Restack",
            Work::Stack(StackOp::SyncPr { how, .. }) => newer::verb(*how, plan),
            Work::Stack(StackOp::Pull { .. }) => "Pull",
            Work::Stack(StackOp::PushOver(_)) => "Force push",
            Work::Stack(StackOp::Delete(_)) => "Delete",
            Work::Stack(StackOp::PutOn { onto, .. }) => return format!("Put on {onto}").into(),
            Work::Stack(StackOp::Rename { .. }) => "Rename",
            Work::Stack(StackOp::CleanUp { .. }) => "Clean up",
            Work::ForcePush { .. } => "Force push",
            Work::Cleanup => "Switch",
            Work::Stack(_) | Work::Push { .. } | Work::PushStack { .. } => "Push",
        }
        .into()
    }

    /// The branch it pushes.
    fn pushes(&self) -> Option<&str> {
        match self {
            Work::Push { branch: (branch, _), .. }
            | Work::ForcePush { branch }
            | Work::PushStack { top: branch }
            | Work::Stack(StackOp::PushOver(branch)) => Some(branch),
            _ => None,
        }
    }

    pub(super) fn asks(op: &StackOp) -> bool {
        matches!(
            op,
            StackOp::Update(_)
                | StackOp::PutOn { .. }
                | StackOp::SyncPr { .. }
                | StackOp::Pull { .. }
                | StackOp::PushOver(_)
                | StackOp::PushTrunk(_)
                | StackOp::Delete(_)
                | StackOp::CleanUp { .. }
        ) || matches!(op, StackOp::Rename { approved: None, .. })
    }

    pub(super) fn shows(op: &StackOp) -> bool {
        matches!(op, StackOp::Sync { .. } | StackOp::Agree(_))
    }
}

#[derive(Clone)]
pub(super) struct Ended {
    ok: bool,
    text: SharedString,
    prompt: Option<AgentPrompt>,
    resume: Option<Resume>,
    left: Vec<String>,
    /// The host was asked and has not said how it went. Nothing failed, and nothing is to be run
    /// again: the card waits, with the pull request on the host to open.
    waits: Option<Option<(String, String)>>,
}

#[derive(Clone)]
pub(super) struct FlowCard {
    id: u64,
    pub(super) repo: usize,
    title: String,
    /// The names in the title are the whole of what it says, so they are not cut.
    whole: bool,
    work: Option<Work>,
    plan: Option<Result<Plan, String>>,
    was: Option<Result<Plan, String>>,
    /// The title and the button that `was` had, which stand for as long as it does.
    was_said: Option<(String, SharedString)>,
    /// What it acts on moved after it was shown, so it was read once more and nothing ran.
    again: bool,
    progress: Option<Arc<Progress>>,
    /// The write it is of waits (`Queued::id`): nothing that ends or reports meanwhile is its own.
    turn: Option<u64>,
    seen: u64,
    ended: Option<Ended>,
    commands: bool,
    /// The pull request whose Decline waits for this, and is asked again once it is done.
    pub(super) then_decline: Option<u64>,
    /// It is a merge, which is drawn its own way.
    merge: Option<runs::Merge>,
    log: runs::Log,
    /// How high its plan is and all that its button may say, by what is known as it opens.
    high: f32,
    may_say: Vec<SharedString>,
    /// Where the lines of its plan are.
    rows: gpui::ScrollHandle,
    /// A clean-up has a window of its own, where each branch can be ticked.
    clean: Option<clean::Clean>,
    /// What the row of its branch asks already, before the plan is read, and whether an answer was pressed.
    known: Option<murdock_core::stack::placed::Question>,
    answered: bool,
    /// What its button said as it was pressed.
    pressed: SharedString,
}

impl FlowCard {
    fn new(id: u64, repo: usize, title: String) -> Self {
        Self {
            id,
            repo,
            title,
            whole: false,
            work: None,
            plan: None,
            was: None,
            was_said: None,
            again: false,
            progress: None,
            turn: None,
            seen: 0,
            ended: None,
            commands: false,
            then_decline: None,
            merge: None,
            log: runs::Log::new(),
            high: 0.,
            may_say: Vec::new(),
            rows: Default::default(),
            clean: None,
            known: None,
            answered: false,
            pressed: SharedString::default(),
        }
    }

    fn said(&self) -> (String, SharedString) {
        if let Some(said) = self.was_said.as_ref().filter(|_| self.planning()) {
            return said.clone();
        }
        let plan = self.plan.as_ref().and_then(|p| p.as_ref().ok());
        (self.title.clone(), self.work.as_ref().map(|w| w.verb(plan)).unwrap_or_default())
    }

    /// What its main button says before the press.
    fn verb(&self) -> SharedString {
        self.clean.as_ref().map_or_else(|| self.said().1, clean::Clean::verb)
    }

    /// Whether it is a plan that went on in its own window: that keeps its size, and its buttons their places.
    fn planned(&self) -> bool {
        self.high > 0. && self.merge.is_none()
    }

    /// All that its main button says from the plan to its end, `verb` as long as it is one.
    fn room(&self, verb: SharedString) -> Vec<SharedString> {
        self.may_say.iter().cloned().chain([verb, AGAIN.into(), "Close".into()]).collect()
    }

    fn live(&self) -> bool {
        self.progress.is_some() && self.ended.is_none()
    }

    fn runs(&self) -> bool {
        self.live() && self.turn.is_none()
    }

    pub(super) fn id(&self) -> u64 {
        self.id
    }

    /// The sentence of a card that waits for the host.
    #[cfg(test)]
    pub(super) fn waits(&self) -> Option<&str> {
        self.ended.as_ref().filter(|e| e.waits.is_some()).map(|e| &*e.text)
    }

    /// Its title, the steps reported on it, and how it ended, if it did.
    #[cfg(test)]
    pub(super) fn told(&self) -> (String, Vec<String>, Option<bool>) {
        let steps = self.progress.as_ref().map(|p| p.snapshot().1).unwrap_or_default();
        (self.title.clone(), steps.into_iter().map(|s| s.title).collect(), self.ended.as_ref().map(|e| e.ok))
    }

    #[cfg(test)]
    pub(super) fn ended_ok(&self) -> bool {
        self.ended.as_ref().is_some_and(|e| e.ok)
    }
}

fn asked_host(requests: usize) -> String {
    format!("{requests} request{} to the host", plural(requests))
}

fn transcript(steps: &[Step]) -> String {
    let mut out = String::new();
    for s in steps {
        let state = match s.state {
            State::Waiting => "waiting",
            State::Running => "running",
            State::Done => "done",
            State::Failed => "FAILED",
            State::Asked => "asked, not known yet",
            State::Skipped => "skipped",
        };
        out.push_str(&format!("- [{state}] {}", s.title));
        if let Some(ms) = s.ms {
            out.push_str(&format!(" ({ms} ms)"));
        }
        out.push('\n');
        if let Some(note) = &s.note {
            for line in note.lines() {
                out.push_str(&format!("    {line}\n"));
            }
        }
        for c in &s.commands {
            out.push_str(&format!("    $ {}{}\n", c.line, if c.ok { "" } else { "   # failed" }));
        }
        if s.requests > 0 {
            out.push_str(&format!("    {}\n", asked_host(s.requests)));
        }
    }
    out
}

const AGAIN: &str = "Resume";
/// What the button beside the main one says, from the plan to its end.
const LEAVES: [&str; 3] = ["Cancel", "Hide", "Close"];
const OK_LINGER: Duration = Duration::from_millis(2500);
const POLL: Duration = Duration::from_millis(100);

impl FlowCard {
    pub(super) fn planning(&self) -> bool {
        self.plan.is_none() && self.work.is_some()
    }
}

impl Main {
    pub(super) fn propose(&mut self, repo: usize, work: Work, cx: &mut Context<Self>) {
        if let Some(live) = self.cards.flow_card.as_ref().filter(|c| c.live()) {
            let says =
                format!("{}: {} is still running; try again when it is done", work.title(), live.title);
            self.warn(says, None);
            return;
        }
        if work.pushes().is_some_and(|branch| self.push_taken(repo, branch)) {
            return;
        }
        let Some(session) = self.repos.session(repo) else { return };
        tracing::info!(target: "murdock::ui", "propose: {}", work.title());
        self.cards.card_seq += 1;
        let id = self.cards.card_seq;
        let clean = matches!(work, Work::Stack(StackOp::CleanUp { .. })).then(|| clean::Clean::new(cx));
        self.cards.flow_card = Some(FlowCard {
            clean,
            whole: matches!(work, Work::Stack(StackOp::SyncPr { .. })),
            high: self.plan_high(repo, &work),
            may_say: self.may_say(repo, &work),
            known: self.asked_of(repo, &work),
            work: Some(work.clone()),
            ..FlowCard::new(id, repo, work.title())
        });
        let status = self.repos.get(repo).and_then(|r| r.branch.clone());
        cx.spawn(async move |this, cx| {
            let planned = cx
                .background_executor()
                .off(move || timed("flow plan", || read_plan(&session, &work, status.as_deref())))
                .await;
            this.update(cx, |this, cx| {
                if let Some(card) = this.cards.flow_card.as_mut().filter(|c| c.id == id) {
                    let planned = planned.map(|read| {
                        if let Some(work) = read.work
                            && card.work.is_some()
                        {
                            card.work = Some(work);
                        }
                        if let (Some(clean), Some(all)) = (&mut card.clean, read.clean) {
                            clean.read(all);
                            return clean.plan().unwrap_or(read.plan);
                        }
                        read.plan
                    });
                    let asks = planned.as_ref().map(|p| p.asks.clone()).unwrap_or_default();
                    card.plan = Some(planned.map_err(|e| format!("{e:#}")));
                    if card.is_done_by_its_answer() {
                        this.cards.close_card(cx);
                    }
                    this.draw_planned(repo, asks);
                    crate::frames::notify(cx);
                }
            })
            .or_gone();
        })
        .detach();
        crate::frames::notify(cx);
    }

    /// How high the plan of `work` is, in points: what it may be about is known before it is read, and more scrolls.
    fn plan_high(&self, repo: usize, work: &Work) -> f32 {
        let steps = match work {
            Work::Stack(StackOp::CleanUp { branches, stays, .. }) => {
                return clean::Clean::high(branches.len(), stays.len());
            }
            Work::PushStack { top } => 1 + self.home.stack_chain_at(repo, top).len(),
            Work::Stack(StackOp::Update(branch)) => 1 + self.home.whole_stack(repo, branch).len(),
            // It says besides what becomes of the branch it goes onto, and of origin's.
            Work::Stack(StackOp::SyncPr { .. }) => 3,
            // The answer may open what it sits on, point it there, and say what each of the two brings.
            _ if self.asked_of(repo, work).is_some() => 5,
            // It names what is gone and what leaves, over two lines each.
            Work::Stack(StackOp::Pull { .. }) => 7,
            _ => 2,
        };
        plan_height(steps)
    }

    fn may_say(&self, repo: usize, work: &Work) -> Vec<SharedString> {
        match work {
            Work::Stack(StackOp::SyncPr { .. }) => {
                let longest =
                    Plan { steps: vec![String::new()], moves: true, forces: true, ..Plan::default() };
                [SyncHow::Rebase, SyncHow::Merge].map(|how| newer::verb(how, Some(&longest)).into()).into()
            }
            Work::Stack(StackOp::Rename { from, .. }) => {
                let rows = self.home.branches(repo).unwrap_or_default();
                let pr = rows.iter().find(|i| i.branch == *from).and_then(|i| i.pr.as_ref());
                let replaces = pr.map(|pr| format!("Replace #{}", pr.id).into());
                std::iter::once(work.verb(None)).chain(replaces).collect()
            }
            Work::Stack(StackOp::CleanUp { branches, .. }) => clean::may_say(branches.len()),
            // An answer may turn it into the push of a stack.
            _ if work.pushes().is_some() => vec![work.verb(None)],
            _ => Vec::new(),
        }
    }

    fn other_way(&mut self, how: SyncHow, cx: &mut Context<Self>) {
        let work = self.cards.flow_card.as_ref().and_then(|card| card.work.as_ref());
        let Some(Work::Stack(StackOp::SyncPr { branch, onto, how: now })) = work else { return };
        if *now != how {
            let (branch, onto) = (branch.clone(), onto.clone());
            self.turn_card(Work::Stack(StackOp::SyncPr { branch, onto, how }), cx);
        }
    }

    fn other_take(&mut self, take: Take, cx: &mut Context<Self>) {
        let work = self.cards.flow_card.as_ref().and_then(|card| card.work.as_ref());
        let Some(Work::Stack(StackOp::Pull { branch, take: now })) = work else { return };
        if *now != Some(take) {
            self.turn_card(Work::Stack(StackOp::Pull { branch: branch.clone(), take: Some(take) }), cx);
        }
    }

    /// The choice on the card. What stood goes on standing until the other plan is read, so all of it turns at once.
    fn turn_card(&mut self, work: Work, cx: &mut Context<Self>) {
        let Some(card) = self.cards.flow_card.as_ref() else { return };
        let (repo, said) = (card.repo, card.said());
        let was = self.cards.flow_card.take().and_then(|c| c.plan.or(c.was));
        self.propose(repo, work, cx);
        if let Some(card) = self.cards.flow_card.as_mut() {
            (card.was, card.was_said) = (was, Some(said));
        }
    }

    pub(super) fn run_card(&mut self, cx: &mut Context<Self>) {
        let Some(card) = self.cards.flow_card.as_mut() else { return };
        let Some(Ok(plan)) = card.plan.as_ref() else { return };
        if plan.blocked.is_some() || card.progress.is_some() {
            return;
        }
        card.pressed = card.verb();
        card.rows.set_offset(gpui::point(px(0.), px(0.)));
        let Some(work) = card.work.take() else { return };
        let ticked = match (&work, &card.clean) {
            (Work::Stack(StackOp::CleanUp { trunk, .. }), Some(clean)) => clean.work(trunk),
            _ => None,
        };
        let work = ticked.unwrap_or(work);
        let held_to = (plan.asks.clone(), plan.pin.clone());
        let progress = Progress::planned(plan.steps.clone());
        card.progress = Some(progress);
        let (repo, id) = (card.repo, card.id);
        self.watch_card(id, cx);
        let (begun, queued) = (self.ops.begun(), self.running.queued);
        match work {
            Work::Stack(op) => self.run_stack_op(repo, op, held_to, cx),
            Work::Push { branch, draft } => self.run_submit_local(repo, branch, (draft, false), held_to, cx),
            Work::ForcePush { branch } => {
                self.run_submit_local(repo, (branch, None), (false, false), held_to, cx)
            }
            Work::PushStack { top } => self.run_submit_local(repo, (top, None), (false, true), held_to, cx),
            Work::Cleanup => self.run_cleanup(repo, cx),
        }
        self.card_waits(Some(id), queued);
        if (self.ops.begun(), self.running.queued) == (begun, queued)
            && let Some(card) = self.cards.flow_card.as_mut().filter(|c| c.id == id && c.ended.is_none())
        {
            card.ended = Some(Ended {
                ok: false,
                text: "Not started".into(),
                prompt: None,
                resume: None,
                left: Vec::new(),
                waits: None,
            });
        } else {
            self.cards.send_card_behind();
        }
        crate::frames::notify(cx);
    }

    /// Shows what `work` does now in place of the card that was to run it: something it acts on moved
    /// since it was read, and nothing was done.
    pub(super) fn plan_again(&mut self, repo: usize, work: Work, cx: &mut Context<Self>) {
        let (was, then) = self.cards.drop_live(repo).map_or((None, None), |c| (c.plan, c.then_decline));
        if self.cards.flow_card.is_some() {
            return self.fail(format!("{}: {}", work.title(), flow_plan::Moved));
        }
        self.note(format!("{}: a branch moved, so nothing was done", work.title()));
        self.propose(repo, work, cx);
        if let Some(card) = self.cards.flow_card.as_mut() {
            (card.was, card.again, card.then_decline) = (was, true, then);
        }
    }

    pub(super) fn show_steps(&mut self, cx: &mut Context<Self>) {
        if self.cards.flow_card.as_ref().is_some_and(|c| c.ended.is_none()) {
            return;
        }
        let Some(ix) = self.cards.cards_behind.iter().position(FlowCard::runs) else { return };
        let card = self.cards.cards_behind.remove(ix);
        let id = card.id;
        self.cards.flow_card = Some(card);
        self.watch_card(id, cx);
        crate::frames::notify(cx);
    }

    pub(super) fn settle_card(&mut self, repo: usize, seq: u64, outcome: Outcome, cx: &mut Context<Self>) {
        if self.ops.busy_in(repo) {
            return;
        }
        let said =
            (self.history.activity_seq != seq).then(|| self.history.activity.last().cloned()).flatten();
        let Some(card) = self.cards.live_card(repo) else { return };
        let failed_step =
            card.progress.as_ref().is_some_and(|p| p.snapshot().1.iter().any(|s| s.state == State::Failed));
        let id = card.id;
        let stop = self.cards.stop_of(repo, id);
        let waits = self.cards.asked_on(repo, id).map(|a| (a.says(), a.open.clone()));
        let Some(card) = self.cards.live_card(repo) else { return };
        let ok = stop.is_none()
            && outcome == Outcome::Ok
            && !said.as_ref().is_some_and(|a| a.failed)
            && !failed_step;
        let steps = card.progress.as_ref().map(|p| transcript(&p.snapshot().1)).unwrap_or_default();
        let mut ended = match said {
            Some(a) => Ended {
                ok,
                // Each step says how long it took.
                text: untimed(&a.text).into(),
                prompt: Some(match a.prompt {
                    Some(fix @ AgentPrompt::FixBrief(..)) => fix,
                    Some(AgentPrompt::Error(p)) => {
                        AgentPrompt::Error(format!("{p}\n\nSteps, as they ran:\n{steps}"))
                    }
                    None => AgentPrompt::Error(format!(
                        "Help me diagnose this {NAME} flow and suggest a fix.\n\nFlow: {}\nResult: {}\n\nSteps, as they ran:\n{steps}",
                        card.title, a.text
                    )),
                }),
                resume: a.resume.clone(),
                left: a.left,
                waits: None,
            },
            None => Ended {
                ok,
                text: "Finished".into(),
                prompt: None,
                resume: None,
                left: Vec::new(),
                waits: None,
            },
        };
        if let Some(stop) = &stop {
            ended.text = stop.clone().into();
        }
        // A merge the host may still make: its sentence once, no error to copy, nothing to resume.
        let waiting = waits.is_some();
        if let Some((says, open)) = waits {
            ended = Ended {
                ok: false,
                text: says.into(),
                prompt: None,
                resume: None,
                left: Vec::new(),
                waits: Some(open),
            };
        }
        card.ended = Some(ended);
        // Why comes first.
        card.rows.set_offset(gpui::point(px(0.), px(0.)));
        if let Some(pr) = card.then_decline.take().filter(|_| ok) {
            self.cards.drop_card(id);
            self.ask_decline(repo, pr, cx);
            return;
        }
        if card.merge.is_some() && !ok {
            return self.merge_stopped(id, waiting, cx);
        }
        if let Some(ix) = self.cards.cards_behind.iter().position(|c| c.id == id) {
            if ok {
                self.cards.cards_behind.remove(ix);
            } else {
                self.cards.raise_failed_card();
            }
            crate::frames::notify(cx);
            return;
        }
        let Some(card) = self.cards.flow_card.as_ref().filter(|c| c.id == id) else { return };
        if ok {
            let id = card.id;
            // One that merged says it here in place of its toast, and so as long.
            let lingers = if card.merge.is_some() { super::toasts::LANDED } else { OK_LINGER };
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(lingers).await;
                this.update(cx, |this, cx| {
                    // Somebody who reads what ran closes it themselves.
                    let reads = |c: &FlowCard| c.commands;
                    if this.cards.flow_card.as_ref().is_some_and(|c| c.id == id && !reads(c)) {
                        this.cards.flow_card = None;
                        crate::frames::notify(cx);
                    }
                })
                .or_gone();
            })
            .detach();
        }
        crate::frames::notify(cx);
    }

    fn watch_card(&mut self, id: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let going = this
                    .update(cx, |this, cx| {
                        let Some(card) = this.cards.flow_card.as_mut().filter(|c| c.id == id) else {
                            return false;
                        };
                        let version = card.progress.as_ref().map(|p| p.version()).unwrap_or(0);
                        if card.follow() | (version != card.seen) {
                            card.seen = version;
                            crate::frames::notify(cx);
                        }
                        card.ended.is_none()
                    })
                    .unwrap_or(false);
                if !going {
                    break;
                }
            }
        })
        .detach();
    }
}

/// More files than this in a conflict are counted.
const FILES_MAX: usize = 6;

fn beside(what: AnyElement, act: Button) -> Div {
    div().flex().items_center().gap_2().child(div().flex_1().min_w_0().child(what)).child(act)
}

/// A command for a terminal, with its Copy.
pub(super) fn to_run(t: &Theme, id: &'static str, line: &str) -> Div {
    beside(command(t, line.to_string()).into_any_element(), copy_button(id, "Copy", line.to_string()))
}

/// How a person resolves a conflict with git: the same commands and the same clash as the terminal prints.
fn by_hand(t: &Theme, how: &ByHand, cx: &mut Context<Main>) -> Div {
    let says = |text: String| div().typeset(t, Role::SmallMuted).child(select::read_ticked(text));
    let part = |says: Div| div().flex().flex_col().gap_1().child(says);
    let editor = crate::editor::picked().name;
    let files = how.files.iter().take(FILES_MAX).enumerate().map(|(ix, file)| {
        let (root, name) = (how.path.clone(), file.clone());
        let open = button(("flow-open-file", ix), format!("Open in {editor}")).small().outlined().on_click(
            cx.listener(move |this, _: &ClickEvent, _, cx| this.open_in_checkout(&root, &name, cx)),
        );
        beside(command(t, file.clone()).into_any_element(), open)
    });
    let more = how.files.len().saturating_sub(FILES_MAX);
    let clash = crate::scroll::y(div().id("flow-clash"))
        .max_h(px(200.))
        .p_2()
        .rounded_md()
        .bg(t.code_ground())
        .font_family(mono())
        .type_size(Size::Meta)
        .children(how.clash.trim_end().lines().map(|line| div().child(select::read(line.to_string()))));
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            part(says(format!("1. Begin in `{}`, with nothing uncommitted there:", how.path.display())))
                .child(to_run(t, "flow-begin", &how.begin)),
        )
        .child(
            part(says("2. Keep what both sides meant in each file, then `git add` it:".into()))
                .children(files)
                .children((more > 0).then(|| muted(t, format!("and {more} more"))))
                .child(clash),
        )
        .child(part(says("3. Go on:".into())).child(to_run(t, "flow-go-on", &how.go_on)))
}

/// grid: a step of a plan or a log, with what is under it.
const STEP: f32 = 28.;

fn plan_height(steps: usize) -> f32 {
    // The title, its sentence, a line of what it says besides, and the buttons.
    const ENDS: f32 = 224.;
    ENDS + STEP * steps.clamp(2, 10) as f32
}

/// All there is of a step: one that failed says why as git and the host did, the code and the address with it.
fn step_row(t: &Theme, ix: usize, s: &Step) -> Div {
    let mark: AnyElement = match s.state {
        State::Running => {
            div().w(px(icon::SIZE)).flex().justify_center().child(spinner_small(t.accent)).into_any_element()
        }
        State::Waiting => icon::draw(Icon::Running, t.text_muted).into_any_element(),
        State::Done => icon::draw(Icon::Passed, t.success).into_any_element(),
        State::Failed => icon::draw(Icon::Failed, t.error).into_any_element(),
        // Asked of the host and not answered: it waits, and nothing failed.
        State::Asked => icon::draw(Icon::Running, t.warning).into_any_element(),
        State::Skipped => icon::draw(Icon::Stopped, t.text_muted).into_any_element(),
    };
    let dim = matches!(s.state, State::Waiting | State::Skipped);
    let mut facts = Vec::new();
    if let Some(ms) = s.ms.filter(|_| s.state != State::Skipped) {
        facts.push(if ms >= 1000 { format!("{:.1} s", ms as f32 / 1000.) } else { format!("{ms} ms") });
    }
    if s.state == State::Skipped {
        facts.push("skipped".into());
    }
    let line = div()
        .id(("flow-step", ix))
        .debug_selector(move || format!("step {ix}"))
        .flex()
        .items_center()
        .gap_2()
        .min_h(px(24.))
        .child(div().flex_none().child(mark))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .text_color(if dim { t.text_muted } else { t.text })
                .child(select::read(s.title.clone())),
        )
        .child(meta(t, facts.join(" · ")));
    let mut row = div().flex().flex_col().child(line);
    let indent = px(icon::SIZE + 8.);
    let failed = s.state == State::Failed;
    if let Some(note) = &s.note {
        let note = if failed { note.into() } else { notice::plain(note) };
        row = row.child(
            div()
                .pl(indent)
                .type_size(Size::Meta)
                .whitespace_normal()
                .text_color(if failed { t.error } else { t.text_muted })
                .child(select::read(note.into_owned())),
        );
    }
    if !s.commands.is_empty() || s.requests > 0 {
        let line = |c: &murdock_core::progress::Command| {
            let ink = if c.ok { t.text_muted } else { t.error };
            div().whitespace_normal().text_color(ink).child(select::read(c.line.clone()))
        };
        let asked = (s.requests > 0)
            .then(|| div().text_color(t.text_muted).child(select::label(asked_host(s.requests))));
        let list = div().pl(indent).flex().flex_col().font_family(mono()).type_size(Size::Meta);
        row = row.child(list.children(s.commands.iter().map(line)).children(asked));
    }
    row
}

/// What a card that ended offers besides its Close.
fn ways_on(card: &FlowCard, e: &Ended, cx: &mut Context<Main>) -> Vec<AnyElement> {
    let mut acts: Vec<AnyElement> = Vec::new();
    if let Some(Some((label, url))) = e.waits.clone() {
        acts.push(
            (button("flow-open-host", label)
                .small()
                .primary()
                .tooltip("See there whether it merged")
                .on_click(move |_: &ClickEvent, _, cx| cx.open_url(&url)))
            .into_any_element(),
        );
    }
    if e.waits.is_some() {
        let (repo, id) = (card.repo, card.id);
        acts.push(
            (button("flow-ask-again", "Ask again")
                .small()
                .tooltip("If the host never got it. It is read first, and the plan is shown before anything is sent")
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.merge_again(repo, id, cx))))
            .into_any_element(),
        );
    }
    if let Some(prompt) = e.prompt.clone().filter(|_| !e.ok) {
        let fix = matches!(prompt, AgentPrompt::FixBrief(..));
        let prompt = prompt.text().to_string();
        let (label, tip, what) = match fix {
            true => (
                "Copy for agent",
                "What clashed, how to see it again and fix it, for an agent",
                "the fix brief",
            ),
            false => (
                "Copy error prompt",
                "The steps, their commands and the error, for an agent",
                "the error prompt",
            ),
        };
        acts.push(
            (button("flow-copy-prompt", label).small().when(fix, |b| b.primary()).tooltip(tip).on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.copy_text(what, prompt.clone(), cx);
                    crate::frames::notify(cx);
                }),
            ))
            .into_any_element(),
        );
    }
    if let Some(resume) = e.resume.clone() {
        acts.push(goes_on(resume, cx).into_any_element());
    }
    acts
}

fn goes_on(resume: Resume, cx: &mut Context<Main>) -> crate::ui::Button {
    button("flow-resume", resume.label()).small().tooltip("Carry on from where it stopped").on_click(
        cx.listener(move |this, _: &ClickEvent, window, cx| {
            this.cards.flow_card = None;
            this.resume(resume.clone(), window, cx);
        }),
    )
}

/// What it would do, before the press. Its size and its buttons are there from the first frame, and what is read scrolls
/// between them.
fn plan_modal(card: &FlowCard, t: &Theme, cx: &mut Context<Main>) -> Modal {
    let shown = card.plan.as_ref().or(card.was.as_ref());
    let plan = shown.and_then(|p| p.as_ref().ok());
    let (sentence, bad) = match shown {
        _ if card.asks().is_some() => (card.asks().unwrap_or_default(), false),
        None => ("Reading what this would do…".to_string(), false),
        Some(Err(e)) => (format!("Could not read what this would do: {e}"), true),
        Some(Ok(Plan { blocked: Some(why), keeps: Some(k), .. })) if k.take.is_none() => {
            (format!("{why}. Pick what becomes of mine."), false)
        }
        Some(Ok(Plan { blocked: Some(why), .. })) => {
            (format!("Would stop before writing anything: {why}"), true)
        }
        Some(Ok(p)) if p.steps.is_empty() => ("Nothing to do.".to_string(), false),
        Some(Ok(_)) if card.again => {
            let says = "A branch moved since you read this, so nothing was done. This is what it does now.";
            (says.to_string(), false)
        }
        Some(Ok(_)) => ("Nothing is written until you run it.".to_string(), false),
    };
    let lines = notice::plain(&sentence)
        .lines()
        .map(|l| div().child(select::read(l.to_string())))
        .collect::<Vec<_>>();
    let line = div()
        .debug_selector(|| "flow-says".into())
        .typeset(t, if card.asks().is_some() { Role::Body } else { Role::Small })
        .text_color(match (bad, card.asks()) {
            (true, _) => t.error,
            (false, Some(_)) => t.text,
            (false, None) => t.text_muted,
        })
        .whitespace_normal()
        .children(lines);
    let line = match shown {
        None if card.asks().is_none() => held_back("flow-planning", line).into_any_element(),
        _ => line.into_any_element(),
    };
    let draft = matches!(card.work, Some(Work::Push { draft: true, .. }));
    let notes = plan.map(|p| p.says(draft)).unwrap_or_default();
    let notes = (!notes.is_empty()).then(|| {
        let last = notes.len() - 1;
        notes.into_iter().enumerate().map(move |(ix, n)| {
            let warns = flow_plan::asks_first(&n);
            let line = muted(t, n).when(warns, |line| line.text_color(t.warning));
            line.flex_none().map(|line| if ix == last { line.pb_3() } else { line.pb_1() })
        })
    });
    let steps = plan.map(|p| p.steps.iter().map(Step::waiting).collect::<Vec<_>>()).unwrap_or_default();
    let steps = steps.iter().enumerate().map(|(ix, s)| step_row(t, ix, s).flex_none().pb_1());
    // One box of rows, so that none of them stands cut in half.
    let rows = crate::scroll::y(div().id("flow-plan").debug_selector(|| "flow-plan".into()))
        .track(&card.rows)
        .flex_1()
        .min_h_0()
        .child(div().flex_none().pb_3().child(line))
        .children(
            (shown.is_none() && card.asks().is_none())
                .then(|| super::ops::unread("flow-unread", &[260., 320., 200.], t)),
        )
        .children(placed::answers(card, t, cx))
        .children(notes.into_iter().flatten())
        .children(steps);

    let (title, verb) = card.said();
    let head = div()
        .id("flow-title")
        .type_size(Size::Title)
        .font_weight(FontWeight::MEDIUM)
        .min_w_0()
        .when(!card.whole, |head| head.overflow_hidden().whitespace_nowrap().text_ellipsis())
        .when(card.whole, |head| head.whitespace_normal())
        .tip(title.clone())
        .child(select::read(title));
    let drafts = match &card.work {
        Some(Work::Push { branch: (_, Some(_)), draft }) => {
            let press = |this: &mut Main, _: &ClickEvent, _: &mut gpui::Window, cx: &mut Context<Main>| {
                let work = this.cards.flow_card.as_mut().and_then(|c| c.work.as_mut());
                if let Some(Work::Push { draft, .. }) = work {
                    *draft = !*draft;
                }
                crate::frames::notify(cx);
            };
            Some(labeled_checkbox(t, "flow-draft", *draft, "As draft").on_click(cx.listener(press)))
        }
        _ => None,
    };
    let ways = match &card.work {
        Some(Work::Stack(StackOp::SyncPr { how, .. })) => {
            let ways = [
                (SyncHow::Rebase, "flow-rebase", "Rebase"),
                (SyncHow::Merge, "flow-merge-in", "Merge into this branch"),
            ];
            let ways = ways.map(|(way, id, label)| {
                let press = cx.listener(move |this, _: &ClickEvent, _, cx| this.other_way(way, cx));
                button(id, label).small().selected(way == *how).on_click(press)
            });
            Some(crate::ui::segments(t, ways.into()).into_any_element())
        }
        Some(Work::Stack(StackOp::Pull { branch, take: picked })) => {
            plan.and_then(|p| p.keeps).filter(|k| !k.ways().is_empty()).map(|keeps| {
                let ways = keeps.ways().iter().map(|&take| {
                    let id = if take == Take::Theirs { "flow-theirs" } else { "flow-both" };
                    let press = cx.listener(move |this, _: &ClickEvent, _, cx| this.other_take(take, cx));
                    button(id, keeps.label(take))
                        .small()
                        .selected(Some(take) == picked.or(keeps.take))
                        .on_click(press)
                });
                // Its name belongs to another branch on origin, so another name for mine comes before both.
                let rename = keeps.renames.then(|| {
                    let of = (card.repo, branch.clone());
                    button("flow-rename-mine", "Rename mine…")
                        .small()
                        .primary()
                        .tooltip("Mine gets a name of its own, and theirs is left alone")
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.cards.close_card(cx);
                            this.rename_in_list(of.clone(), window, cx)
                        }))
                });
                let ways = crate::ui::segments(t, ways.collect());
                div().flex().items_center().gap_2().children(rename).child(ways).into_any_element()
            })
        }
        _ => None,
    };
    let ready = matches!(&card.plan, Some(Ok(p)) if p.blocked.is_none() && !p.steps.is_empty());
    let run = card.work.is_some().then(|| {
        let room = card.room(verb.clone());
        button("flow-run", verb)
            .room_for(room)
            .primary()
            .small()
            .kbd("enter")
            .pressed(card.plan.is_none())
            .disabled(!ready)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.run_card(cx)))
    });
    let body = dialog("flow", DialogWidth::Medium)
        .high(card.high)
        .title(head)
        .child(crate::scroll::whole(t.elevated, rows, &card.rows))
        .leads(drafts)
        .leads(ways)
        .action(
            button("flow-cancel", "Cancel")
                .room_for(LEAVES)
                .small()
                .outlined()
                .shortcut("back")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cards.close_card(cx))),
        )
        .actions(run)
        .draw(t);
    modal(t, body, crate::layer::OVER_DIALOG)
        .stands()
        .shuts(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| this.cards.close_card(cx)))
}

/// What was read before the press.
#[derive(Default)]
struct Read {
    plan: Plan,
    work: Option<Work>,
    clean: Option<murdock_core::stack::cleanup::Survey>,
}

/// The plan to show, and the work as planned where running it takes what was read: a rename runs
/// the plan the person saw and no other.
fn read_plan(session: &Session, work: &Work, status: Option<&BranchStatus>) -> anyhow::Result<Read> {
    if let Work::Stack(StackOp::CleanUp { branches, stays, .. }) = work {
        let forge = session.forge.as_ref();
        let all = murdock_core::stack::cleanup::survey(session.git()?, forge, branches, stays.clone())?;
        return Ok(Read { clean: Some(all), ..Read::default() });
    }
    if let Work::Stack(StackOp::Rename { from, to, .. }) = work {
        let (shown, planned) = flow_plan::rename(&session.git_for(from)?, session.forge.as_ref(), from, to);
        let approved = planned.map(Box::new);
        let work = Work::Stack(StackOp::Rename { from: from.clone(), to: to.clone(), approved });
        return Ok(Read { plan: shown, work: Some(work), clean: None });
    }
    let plan = read_plan_of(session, work, status)?;
    // What it opens with is what runs.
    let opened = match (work, plan.keeps) {
        (Work::Stack(StackOp::Pull { branch, .. }), Some(keeps)) => {
            Some(Work::Stack(StackOp::Pull { branch: branch.clone(), take: keeps.take }))
        }
        _ => None,
    };
    Ok(Read { plan, work: opened, clean: None })
}

fn read_plan_of(session: &Session, work: &Work, status: Option<&BranchStatus>) -> anyhow::Result<Plan> {
    let forge = session.forge.as_ref();
    match work {
        Work::Stack(op) => {
            let git = &match op {
                StackOp::Delete(_) => session.git()?.clone(),
                _ => session.git_for(op.branch())?,
            };
            match op {
                StackOp::Update(b) => flow_plan::restack(git, forge, b),
                StackOp::SyncPr { branch, how, .. } => flow_plan::sync_pr(git, forge, branch, *how),
                StackOp::PutOn { branch, onto } => flow_plan::put_on(git, forge, branch, onto),
                StackOp::Pull { branch, take } => flow_plan::pull_as(git, forge, branch, *take),
                StackOp::PushOver(b) => flow_plan::push_over(git, Some(forge), b),
                StackOp::PushTrunk(b) => flow_plan::push_trunk(git, b),
                StackOp::Delete(b) => flow_plan::delete(git, forge, b),
                StackOp::Rename { .. } | StackOp::CleanUp { .. } => unreachable!("planned above"),
                other => Ok(Plan { steps: vec![notice::capitalised(&other.label())], ..Plan::default() }),
            }
        }
        Work::Push { branch: (b, parent), .. } => {
            flow_plan::push(session.git()?, forge, b, parent.as_deref())
        }
        Work::ForcePush { branch } => flow_plan::push(session.git()?, forge, branch, None),
        Work::PushStack { top } => flow_plan::push_stack(session.git()?, forge, top),
        Work::Cleanup => match status {
            Some(st) => Ok(flow_plan::cleanup(st)),
            None => anyhow::bail!("the checked-out branch has not been read yet"),
        },
    }
}

impl super::state::Cards {
    pub(super) fn raise_failed_card(&mut self) {
        if self.flow_card.is_some() {
            return;
        }
        if let Some(ix) = self.cards_behind.iter().position(|c| c.ended.is_some()) {
            self.flow_card = Some(self.cards_behind.remove(ix));
        }
    }

    pub(super) fn steps_behind(&self) -> bool {
        self.cards_behind.iter().any(FlowCard::runs)
    }

    pub(super) fn live_id(&self, repo: usize) -> Option<u64> {
        let live = || self.flow_card.iter().chain(&self.cards_behind).filter(|c| c.repo == repo && c.runs());
        let runs = |c: &&FlowCard| c.progress.as_ref().is_some_and(|p| p.started());
        live().find(runs).or_else(|| live().next()).map(|c| c.id)
    }

    pub(super) fn live_card(&mut self, repo: usize) -> Option<&mut FlowCard> {
        let id = self.live_id(repo)?;
        self.flow_card.iter_mut().chain(self.cards_behind.iter_mut()).find(|c| c.id == id)
    }

    /// Its write is in the queue, as `turn`.
    pub(super) fn waits_as(&mut self, card: u64, turn: u64) {
        let mut all = self.flow_card.iter_mut().chain(&mut self.cards_behind);
        all.find(|c| c.id == card).into_iter().for_each(|c| c.turn = Some(turn));
    }

    pub(super) fn its_turn(&mut self, turn: u64) {
        let all = self.flow_card.iter_mut().chain(&mut self.cards_behind);
        all.filter(|c| c.turn == Some(turn)).for_each(|c| c.turn = None);
    }

    /// Its write was taken back.
    pub(super) fn drop_waiting(&mut self, turn: u64) {
        self.flow_card.take_if(|c| c.turn == Some(turn));
        self.cards_behind.retain(|c| c.turn != Some(turn));
    }

    /// What the card of the work pressed now said it would leave, or do besides.
    pub(super) fn live_notes(&mut self, repo: usize) -> Vec<String> {
        let pressed = |c: &&FlowCard| c.repo == repo && c.runs() && !c.progress.as_ref().unwrap().started();
        let id = self.flow_card.as_ref().filter(pressed).map(|c| c.id).or_else(|| self.live_id(repo));
        let mut all = self.flow_card.iter().chain(&self.cards_behind);
        let plan = all.find(|c| Some(c.id) == id).and_then(|c| c.plan.as_ref()?.as_ref().ok());
        plan.map(|p| p.notes.clone()).unwrap_or_default()
    }

    /// Whether the failed card in front says already that origin does not answer.
    pub(super) fn says_origin_away(&self) -> bool {
        let ended = self.flow_card.as_ref().and_then(|c| c.ended.as_ref());
        ended.is_some_and(|e| !e.ok && notice::origin_away(&e.text))
    }

    fn drop_card(&mut self, id: u64) {
        self.cards_behind.retain(|c| c.id != id);
        self.flow_card.take_if(|c| c.id == id);
    }

    pub(super) fn drop_live(&mut self, repo: usize) -> Option<FlowCard> {
        let id = self.live_id(repo)?;
        match self.cards_behind.iter().position(|c| c.id == id) {
            Some(ix) => Some(self.cards_behind.remove(ix)),
            None => self.flow_card.take(),
        }
    }

    pub(super) fn card_progress(&self, repo: usize) -> Option<Arc<Progress>> {
        let id = self.live_id(repo)?;
        self.flow_card.iter().chain(&self.cards_behind).find(|c| c.id == id)?.progress.clone()
    }

    pub(super) fn flow_card_up(&self) -> bool {
        self.flow_card.is_some()
    }

    pub(super) fn send_card_behind(&mut self) {
        if let Some(card) = self.flow_card.take_if(|c| c.live()) {
            self.cards_behind.push(card);
        }
        self.raise_failed_card();
    }

    /// A write that `waits` has a card of its own, which is returned. Any other goes on in the one that runs.
    pub(super) fn show_running(
        &mut self,
        repo: usize,
        title: String,
        steps: Vec<String>,
        waits: bool,
        cx: &mut Context<Main>,
    ) -> Option<u64> {
        if let Some(card) = self.live_card(repo).filter(|_| !waits) {
            if let Some(p) = &card.progress {
                p.plan_more(steps);
            }
            return None;
        }
        crate::frames::notify(cx);
        Some(self.run_behind(repo, title, steps).0)
    }

    pub(super) fn run_behind(
        &mut self,
        repo: usize,
        title: String,
        steps: Vec<String>,
    ) -> (u64, Arc<Progress>) {
        self.card_seq += 1;
        let id = self.card_seq;
        let progress = Progress::planned(steps);
        self.cards_behind.push(FlowCard {
            plan: Some(Ok(Plan::default())),
            progress: Some(progress.clone()),
            ..FlowCard::new(id, repo, title)
        });
        (id, progress)
    }

    /// `high`: the window's height.
    pub(super) fn flow_modal(&self, t: &Theme, high: f32, cx: &mut Context<Main>) -> Option<Modal> {
        let card = &*self.flow_drawn.shows(self.flow_card.is_some(), || self.flow_card.clone())?;
        Some(match card.progress.is_some() || card.ended.is_some() {
            true if card.planned() => self.planned_run(card, t, cx),
            true => self.run_modal(card, high, t, cx),
            false => match &card.clean {
                Some(clean) => clean::clean_modal(card, clean, t, cx),
                None => plan_modal(card, t, cx),
            },
        })
    }

    /// The merge a card waited for is known: it reads as landed, or as refused with the host's no.
    pub(super) fn end_asked(&mut self, id: u64, refused: Option<&str>, says: &str) {
        let behind = self.cards_behind.iter_mut();
        for card in self.flow_card.iter_mut().chain(behind).chain(&mut self.stopped).filter(|c| c.id == id) {
            if let Some(progress) = &card.progress {
                progress.settle_asked(refused);
            }
            let ok = refused.is_none();
            card.ended = Some(Ended {
                ok,
                text: says.to_string().into(),
                prompt: None,
                resume: None,
                left: Vec::new(),
                waits: None,
            });
        }
        if refused.is_none() {
            self.cards_behind.retain(|c| c.id != id);
            self.stopped.retain(|c| c.id != id);
        }
    }

    pub(super) fn close_card(&mut self, cx: &mut Context<Main>) {
        if self.flow_card.as_ref().is_some_and(FlowCard::live) {
            self.send_card_behind();
        } else {
            self.flow_card = None;
            self.raise_failed_card();
        }
        crate::frames::notify(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_transcript_names_every_step_with_its_commands_and_the_failure() {
        let p = Progress::planned(["Push b to origin".to_string(), "Open the pull request".to_string()]);
        {
            let _on = p.attach();
            let s = murdock_core::progress::step("Push b to origin");
            murdock_core::progress::command(&["push", "origin", "b"], false);
            s.fail("origin refused b: protected branch");
        }
        p.finish(None);
        let text = transcript(&p.snapshot().1);
        assert!(text.contains("- [FAILED] Push b to origin"));
        assert!(text.contains("origin refused b: protected branch"));
        assert!(text.contains("$ git push origin b   # failed"));
        assert!(text.contains("- [skipped] Open the pull request"));
    }

    #[test]
    fn only_the_writes_of_several_steps_ask_first() {
        assert!(Work::asks(&StackOp::Update("b".into())));
        assert!(!Work::asks(&StackOp::Retrack { branch: "b".into(), parent: "a".into() }));
        assert!(!Work::asks(&StackOp::Hop("b".into())));
        assert!(Work::shows(&StackOp::Sync { branch: "b".into(), agreed: Default::default(), after: None }));
    }

    #[gpui::test]
    fn the_enter_that_opened_a_card_does_not_run_it(cx: &mut gpui::TestAppContext) {
        cx.update(crate::field::init);
        let (main, cx): (_, &mut gpui::VisualTestContext) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        use crate::held::tests::{down, up};
        let ran = |main: &gpui::Entity<Main>, cx: &mut gpui::VisualTestContext| {
            main.read_with(cx, |m, _| m.cards.flow_card.as_ref().is_none_or(|c| c.work.is_none()))
        };
        for marked in [true, false] {
            main.update(cx, |m, _| m.window.enter.marked = marked);
            down(cx, "enter", false);
            main.update(cx, |m, cx| {
                m.cards.flow_card = Some(FlowCard {
                    work: Some(Work::Stack(StackOp::Update("b".into()))),
                    plan: Some(Ok(Plan { steps: vec!["Update b".into()], ..Plan::default() })),
                    ..FlowCard::new(1, 0, String::new())
                });
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            for _ in 0..3 {
                down(cx, "enter", marked);
            }
            // macOS may say nothing of the key let go.
            if !marked {
                up(cx, "enter");
            }
            assert!(!ran(&main, cx), "a repeat ran it (marked: {marked})");
            down(cx, "enter", false);
            up(cx, "enter");
            assert!(ran(&main, cx), "its own Enter runs it (marked: {marked})");
        }
    }

    /// So it is where a pull cannot tell what becomes of mine: no choice is made for them.
    #[gpui::test]
    fn enter_does_nothing_until_one_way_is_picked(cx: &mut gpui::TestAppContext) {
        cx.update(crate::field::init);
        let (main, cx): (_, &mut gpui::VisualTestContext) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        let shows = |take, plan: Plan| FlowCard {
            work: Some(Work::Stack(StackOp::Pull { branch: "b".into(), take })),
            plan: Some(Ok(plan)),
            ..FlowCard::new(1, 0, String::new())
        };
        let open = Plan { blocked: Some("My 1 commit may have been on origin".into()), ..Plan::default() };
        let picked = Plan { steps: vec!["Get 1 commit into b".into()], ..Plan::default() };
        for (take, plan, runs) in [(None, open, false), (Some(Take::Theirs), picked, true)] {
            main.update(cx, |m, cx| {
                m.cards.flow_card = Some(shows(take, plan));
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            crate::held::tests::down(cx, "enter", false);
            crate::held::tests::up(cx, "enter");
            let ran = main.read_with(cx, |m, _| m.cards.flow_card.as_ref().is_none_or(|c| c.work.is_none()));
            assert_eq!(ran, runs, "{take:?}");
        }
    }

    /// Where origin's is another branch now the card has a new name for mine, and nowhere else.
    #[gpui::test]
    fn a_pull_of_another_branch_has_a_new_name_for_mine(cx: &mut gpui::TestAppContext) {
        cx.update(crate::field::init);
        let (main, cx): (_, &mut gpui::VisualTestContext) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        for renames in [true, false] {
            let mut keeps = flow_plan::Keeps::default();
            keeps.renames = renames;
            let plan = Plan { blocked: Some("another".into()), keeps: Some(keeps), ..Plan::default() };
            main.update(cx, |m, cx| {
                m.cards.flow_card = Some(FlowCard {
                    work: Some(Work::Stack(StackOp::Pull { branch: "b".into(), take: None })),
                    plan: Some(Ok(plan)),
                    ..FlowCard::new(1, 0, String::new())
                });
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            assert_eq!(cx.debug_bounds("button flow-rename-mine").is_some(), renames);
        }
    }

    /// Origin that does not answer is told once, on the card of the write, and in no words of git's.
    #[gpui::test]
    fn a_card_that_says_origin_is_away_is_not_repeated_in_a_toast(cx: &mut gpui::TestAppContext) {
        cx.update(crate::field::init);
        let (main, cx): (_, &mut gpui::VisualTestContext) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        let again = "reading #8 again failed: git fetch --quiet origin failed: fatal: Could not read from remote \
                     repository.";
        for (text, quiet) in [("Stopped: pushing b: origin does not answer", true), ("Stopped: no", false)] {
            main.update(cx, |m, _| {
                let ended = Ended {
                    ok: false,
                    text: text.into(),
                    prompt: None,
                    resume: None,
                    left: Vec::new(),
                    waits: None,
                };
                m.cards.run_behind(0, "Sync b".into(), Vec::new());
                m.cards.live_card(0).unwrap().ended = Some(ended);
                m.cards.raise_failed_card();
                m.warn(again, Some(super::super::toasts::ToastAct::Refresh));
                assert_eq!(m.notices.toasts.is_empty(), quiet, "{text}");
                m.cards.flow_card = None;
            });
        }
    }

    /// The title, the steps and the button are of one way, or of the other: never of both.
    #[test]
    fn the_card_turns_to_the_other_way_all_at_once() {
        let op = |how| Work::Stack(StackOp::SyncPr { branch: "limits".into(), onto: "main".into(), how });
        let plan = |moves, forces| Plan { steps: vec!["a step".into()], moves, forces, ..Plan::default() };
        let card = |how, plan: Option<Plan>| FlowCard {
            work: Some(op(how)),
            plan: plan.map(Ok),
            ..FlowCard::new(1, 0, op(how).title())
        };
        let said = |c: &FlowCard| {
            let (title, verb) = c.said();
            (title, verb.to_string())
        };
        let (rebase, merge) = ("Rebase limits onto main", "Merge main into limits");
        for (how, title, forces, verb) in [
            (SyncHow::Rebase, rebase, true, "Rebase and force push"),
            (SyncHow::Merge, merge, false, "Merge and push"),
            (SyncHow::Merge, merge, true, "Merge and force push"),
        ] {
            assert_eq!(said(&card(how, Some(plan(true, forces)))), (title.into(), verb.into()));
        }
        assert_eq!(said(&card(SyncHow::Rebase, Some(plan(false, true)))).1, "Force push");

        let before = card(SyncHow::Rebase, Some(plan(true, true))).said();
        let mut turned = FlowCard { was_said: Some(before.clone()), ..card(SyncHow::Merge, None) };
        assert_eq!(turned.said(), before, "its plan is not read yet");
        turned.plan = Some(Ok(plan(true, false)));
        assert_eq!(said(&turned), (merge.into(), "Merge and push".into()));
    }

    /// Whatever else it offers: what the way on does is not what somebody wants who puts the card away.
    #[gpui::test]
    fn enter_puts_a_card_away_that_has_ended(cx: &mut gpui::TestAppContext) {
        cx.update(crate::field::init);
        let (main, cx): (_, &mut gpui::VisualTestContext) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        let brief = Some(AgentPrompt::FixBrief(
            "what clashed".into(),
            Box::new(ByHand {
                path: "/work".into(),
                files: vec!["a.txt".into()],
                clash: "<<<<<<<".into(),
                begin: "git rebase".into(),
                go_on: "git rebase --continue".into(),
            }),
        ));
        let host = Some(Some(("Open it".to_string(), "https://host".to_string())));
        for (ok, prompt, waits) in [(false, brief, None), (true, None, host), (true, None, None)] {
            main.update(cx, |m, cx| {
                let ended =
                    Ended { ok, text: "It ended".into(), prompt, resume: None, left: Vec::new(), waits };
                m.cards.flow_card =
                    Some(FlowCard { ended: Some(ended), ..FlowCard::new(1, 0, String::new()) });
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            crate::held::tests::down(cx, "enter", false);
            crate::held::tests::up(cx, "enter");
            main.read_with(cx, |m, _| assert!(m.cards.flow_card.is_none(), "ok: {ok}"));
        }
        assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()), None);
    }

    /// A teammate pushes between the plan and the press: nothing runs, the plan is shown again with
    /// what they pushed named, and the next press runs that one.
    #[gpui::test]
    fn a_plan_that_no_longer_holds_is_shown_again_and_not_run(cx: &mut gpui::TestAppContext) {
        use super::super::{Read, Repo, load::OutsideWatch};
        use murdock_core::forge::{ProviderKind, fake::FakeForge};
        use murdock_core::{
            git::{Git, journal::Recording},
            stack::track,
        };

        cx.update(crate::field::init);
        let (main, cx): (_, &mut gpui::VisualTestContext) = cx.add_window_view(Main::new);
        cx.run_until_parked();

        let tmp = tempfile::tempdir().unwrap();
        let at = |d: &str| tmp.path().join(d);
        let sh = |dir: &str, args: &[&str]| -> String {
            let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
            let out =
                std::process::Command::new("git").args(who).args(args).current_dir(at(dir)).output().unwrap();
            assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        let commit = |dir: &str, file: &str, says: &str| {
            std::fs::write(at(dir).join(file), says).unwrap();
            sh(dir, &["add", "-A"]);
            sh(dir, &["commit", "-qm", says]);
        };
        sh(".", &["init", "-q", "--bare", "-b", "main", "origin.git"]);
        sh(".", &["init", "-q", "-b", "main", "work"]);
        sh("work", &["remote", "add", "origin", "../origin.git"]);
        commit("work", "a.txt", "first");
        for b in ["feat-a", "feat-b"] {
            sh("work", &["checkout", "-qb", b]);
            commit("work", &format!("{b}.txt"), b);
        }
        sh("work", &["push", "-q", "origin", "main", "feat-a", "feat-b"]);
        let git = Recording::unkept(Git::open(&at("work")).unwrap());
        track(&git, "feat-a", "main").unwrap();
        track(&git, "feat-b", "feat-a").unwrap();
        sh(".", &["clone", "-q", "-b", "feat-a", "origin.git", "theirs"]);
        let they_push = |says: &str| {
            commit("theirs", "theirs.txt", says);
            sh("theirs", &["push", "-q", "origin", "feat-a"]);
            sh("work", &["fetch", "-q"]);
        };

        they_push("Theirs 1");
        let git = Git::open(&at("work")).unwrap();
        let session = Session::over(git, Arc::new(FakeForge::new(ProviderKind::GitHub))).unwrap();
        main.update(cx, |m, cx| {
            m.repos.push(Repo {
                session: Arc::new(session),
                branch: None,
                hop: None,
                read: Read::new(),
                tidying: false,
                outside: OutsideWatch::default(),
                offline: None,
                facts: Default::default(),
            });
            m.propose(0, Work::Stack(StackOp::Update("feat-b".into())), cx);
        });
        cx.run_until_parked();
        let card = |m: &Main| {
            let c = m.cards.flow_card.as_ref().expect("a card is up");
            (c.again, c.plan.clone().expect("it is read").unwrap().notes[0].clone())
        };
        let says = |n, all: &str| format!("feat-b gets {n} from origin/feat-a: {all}");
        main.update(cx, |m, _| assert_eq!(card(m), (false, says("1 commit", "Theirs 1"))));

        they_push("Theirs 2");
        let was = sh("work", &["rev-parse", "feat-b"]);
        main.update(cx, |m, cx| m.run_card(cx));
        cx.run_until_parked();
        assert_eq!(sh("work", &["rev-parse", "feat-b"]), was, "nothing ran");
        main.update(cx, |m, _| {
            assert_eq!(card(m), (true, says("2 commits", "Theirs 2 · Theirs 1")));
            assert!(m.cards.cards_behind.is_empty(), "the one that did not run is gone");
            let last = m.history.activity.last().unwrap();
            assert!(
                last.text.starts_with("Restack feat-b: a branch moved, so nothing was done"),
                "{}",
                last.text
            );
        });

        main.update(cx, |m, cx| m.run_card(cx));
        cx.run_until_parked();
        assert_eq!(sh("work", &["log", "-3", "--format=%s", "feat-b"]), "feat-b\nTheirs 2\nTheirs 1");
    }
}
