//! The window of what runs, and of how it ended: one line of what happens now, in one place, and under it, where
//! somebody asks, all that git and the host did. Of a merge it counts, and one that stopped can be opened again.

use super::*;
use crate::{
    app::{reload::Says, state::Cards, tabs::DetailKey},
    ui::modal_card,
};
use gpui::ScrollHandle;
use murdock_core::progress::CHECKING;
use murdock_core::stack::said::Told;

/// The part that never changes its size, with its padding.
const SHELL: f32 = 200.;
const PAD: f32 = 20.;
/// With what git and the host did under it.
const WHOLE: f32 = 520.;
/// A check between two steps takes the line only once it lasts.
const HOLDS: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub(super) struct Merge {
    /// The pull request it was started on.
    pr: u64,
    prs: Vec<u64>,
    merged: Vec<u64>,
    told: Option<Told>,
    resume: Option<Resume>,
}

/// What the window of anything that runs keeps between two looks.
#[derive(Clone)]
pub(super) struct Log {
    /// What happens now, as it was drawn last.
    line: String,
    log: ScrollHandle,
    /// The log goes on at its end. Whoever scrolls up from there stops that.
    ends: bool,
    /// Where the log was at the last look.
    at: gpui::Pixels,
}

impl Log {
    pub(super) fn new() -> Self {
        Self { line: String::new(), log: ScrollHandle::new(), ends: true, at: px(0.) }
    }
}

impl Merge {
    fn new(pr: u64, prs: Vec<u64>) -> Self {
        Self { pr, prs, merged: Vec::new(), told: None, resume: None }
    }

    fn is_of(&self, prs: &[u64]) -> bool {
        self.prs.iter().any(|pr| prs.contains(pr))
    }
}

/// What happens now. Between two steps it is the one before, for as long as nothing else takes a while.
fn now(steps: &[Step]) -> String {
    let named = |s: &&Step| s.title != CHECKING;
    let runs = |s: &&Step| s.state == State::Running;
    let at = (steps.iter().rev().filter(runs).find(named))
        .or_else(|| steps.iter().rev().filter(runs).find(|s| s.elapsed() >= HOLDS))
        .or_else(|| steps.iter().rev().filter(named).find(|s| s.state != State::Waiting))
        .or_else(|| steps.iter().find(named))
        .or(steps.first());
    let Some(at) = at else { return "Running…".into() };
    match at.note.as_deref().filter(|_| at.state == State::Running) {
        Some(note) => format!("{} · {}", at.title, notice::plain(note).replace('\n', " ")),
        None => at.title.clone(),
    }
}

impl FlowCard {
    fn steps(&self) -> Vec<Step> {
        self.progress.as_ref().map(|p| p.snapshot().1).unwrap_or_default()
    }

    /// Whether its line changed. A log that was read to its end goes on at its end.
    pub(super) fn follow(&mut self) -> bool {
        let line = now(&self.steps());
        let its = &mut self.log;
        let (at, end) = (its.log.offset().y, -its.log.max_offset().y);
        // It may have grown since: only a way up is a person's.
        its.ends = at <= end + px(4.) || (its.ends && at <= its.at);
        its.at = at;
        if self.commands && its.ends {
            its.log.scroll_to_bottom();
        }
        let changed = line != its.line;
        its.line = line;
        changed
    }
}

fn commands_button(on: bool, cx: &mut Context<Main>) -> crate::ui::Button {
    button("flow-commands", if on { "Hide git commands" } else { "Show git commands" })
        .icon(icon::Icon::fold(!on))
        .tone(crate::ui::Tone::Accent)
        .small()
        .unfolds(on)
        .tooltip("Every git command each step ran")
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            if let Some(c) = this.cards.flow_card.as_mut() {
                c.commands = !on;
                if !on {
                    (c.log.ends, c.log.at) = (true, px(0.));
                    c.log.log.scroll_to_bottom();
                }
            }
            crate::frames::notify(cx);
        }))
}

impl Cards {
    fn all_cards(&mut self) -> impl Iterator<Item = &mut FlowCard> {
        self.flow_card.iter_mut().chain(&mut self.cards_behind).chain(&mut self.stopped)
    }

    /// The card is of the merge of `prs`, started on `pr`.
    pub(in crate::app) fn is_merge(&mut self, card: Option<u64>, pr: u64, prs: Vec<u64>) {
        // Whoever was asked about another one said nothing of this.
        self.leaving = false;
        let card = self.all_cards().find(|c| Some(c.id) == card);
        card.into_iter().for_each(|c| c.merge = Some(Merge::new(pr, prs.clone())));
    }

    pub(in crate::app) fn started_on(&self, repo: usize, card: u64) -> Option<u64> {
        let mut all = self.flow_card.iter().chain(&self.cards_behind).chain(&self.stopped);
        all.find(|c| c.repo == repo && c.id == card)?.merge.as_ref().map(|m| m.pr)
    }

    /// The window of the merge that was started on this one is up.
    pub(in crate::app) fn merge_up(&self, repo: usize, pr: u64) -> bool {
        let of = |c: &FlowCard| c.repo == repo && c.merge.as_ref().is_some_and(|m| m.pr == pr);
        self.flow_card.as_ref().is_some_and(of)
    }

    /// The merge of one pull request that the host has not answered yet, and whether it got as far as the host.
    pub(in crate::app) fn merges_one(&self) -> Option<(u64, bool)> {
        let waits = |c: &FlowCard| {
            let merge = c.merge.as_ref().filter(|m| m.told.is_none() && m.merged.is_empty())?;
            let asked = |s: &Step| s.title != CHECKING && s.state != State::Waiting;
            (c.runs() && merge.prs.len() == 1).then(|| (merge.pr, c.steps().iter().any(asked)))
        };
        self.flow_card.iter().chain(&self.cards_behind).find_map(waits)
    }

    pub(in crate::app) fn has_stopped(&self, repo: usize, pr: u64) -> bool {
        self.stopped.iter().any(|c| c.repo == repo && c.merge.as_ref().is_some_and(|m| m.pr == pr))
    }

    pub(in crate::app) fn merged_so_far(&mut self, card: u64, prs: Vec<u64>) {
        let its = self.all_cards().filter(|c| c.id == card);
        its.filter_map(|c| c.merge.as_mut()).for_each(|m| m.merged = prs.clone());
    }

    /// What the merge that was started on `on` came to, for its window.
    pub(in crate::app) fn merge_told(
        &mut self,
        on: (usize, u64),
        merged: &[u64],
        told: Told,
        resume: Option<Resume>,
    ) {
        let of = |c: &&mut FlowCard| c.merge.as_ref().is_some_and(|m| (c.repo, m.pr) == on);
        for merge in self.all_cards().filter(of).filter_map(|c| c.merge.as_mut()) {
            merge.merged = merged.to_vec();
            (merge.told, merge.resume) = (Some(told.clone()), resume.clone());
        }
    }

    /// Any of these is merged anew, so what an earlier try came to is not shown again. Says what those were started on.
    fn drop_tries(&mut self, repo: usize, prs: &[u64]) -> Vec<u64> {
        let old = |c: &FlowCard| c.repo == repo && c.merge.as_ref().is_some_and(|m| m.is_of(prs));
        let dropped = self.stopped.extract_if(.., |c| old(c)).filter_map(|c| c.merge.map(|m| m.pr)).collect();
        self.flow_card.take_if(|c| c.ended.is_some() && old(c));
        dropped
    }

    pub(super) fn run_modal(&self, card: &FlowCard, high: f32, t: &Theme, cx: &mut Context<Main>) -> Modal {
        let (steps, merge) = (card.steps(), card.merge.as_ref());
        let live = card.ended.is_none();
        let counts = merge.map(|merge| {
            let merged = self.merged_in(card.id).filter(|_| live);
            (merged.map_or(merge.merged.len(), |merged| merged.len()), merge.prs.len())
        });
        let count = counts.map(|(n, of)| format!("{n} of {of} merged"));
        let told = merge.and_then(|m| m.told.as_ref()).filter(|_| !live);
        let title = told.map_or(&card.title, |told| &told.title).clone();
        let line = now(&steps);

        let read = murdock_kit::text::Page::new(select::column::card("merge-run"));
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .h(px(26.)) // grid: a title's line, as in the window that merges.
            .child(
                div()
                    .id("flow-title")
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .typeset(t, Role::Heading)
                    .tip(title.clone())
                    .child(select::read(title.clone())),
            )
            .children(
                count
                    .clone()
                    .map(|count| div().flex_none().typeset(t, Role::SmallMuted).child(select::label(count))),
            );
        let meter = counts.map(|(n, of)| {
            let part = |ix| {
                let ink = if ix < n { t.success } else { t.border };
                div().flex_1().h_full().rounded_full().bg(ink)
            };
            div()
                .debug_selector(move || format!("merged {n} of {of}"))
                .flex()
                .flex_none()
                .gap_1()
                .h(px(3.)) // glyph: a line that fills.
                .children((0..of).map(part))
        });

        let (says, status) = match &card.ended {
            None => {
                let mark = div().w(px(icon::SIZE)).flex_none().child(spinner_small(t.accent));
                let says = div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis();
                let row = div().flex().items_center().gap_2().h_full().min_w_0().child(mark);
                let says_it = count.iter().fold(line.clone(), |line, count| format!("{line}, {count}"));
                (says_it, row.child(says.child(select::read(line))))
            }
            Some(ended) => {
                let (says, lines) = self.how_it_ended(card, ended, told, &title, t);
                (format!("{title}. {says}"), lines)
            }
        };
        let status = crate::scroll::y(div().id("merge-status").debug_selector(|| "merge-status".into()))
            .flex_1()
            .min_h_0()
            .child(status.typeset(t, Role::Small));

        let by_hand_too = match card.ended.as_ref().and_then(|e| e.prompt.as_ref()) {
            Some(AgentPrompt::FixBrief(_, how)) => Some(by_hand(t, how, cx)),
            _ => None,
        };
        let opened = card.commands || by_hand_too.is_some();
        let on = card.commands;
        let toggle = commands_button(on, cx);
        let ends = button("flow-close", if live { "Hide" } else { "Close" })
            .room_for(["Hide", "Close"])
            .shortcut("back")
            .style(match &card.ended {
                Some(e) if e.ok => ButtonStyle::Primary,
                _ => ButtonStyle::Outlined,
            })
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cards.close_card(cx)));
        let ends = match live {
            true => ends.tooltip("Put the card away; the write runs on and says how it ended"),
            false => ends.answers(),
        };
        let ways = card.ended.as_ref().map(|e| {
            let resume = e.resume.clone().or_else(|| merge?.resume.clone());
            ways_on(card, &Ended { resume, ..e.clone() }, cx)
        });
        let foot = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(t.border)
            // Its mark, not its box, starts under the words above.
            .child(div().ml(px(-crate::ui::SMALL_PAD)).child(toggle))
            .child(div().flex_1())
            .children(ways.into_iter().flatten())
            .child(ends);
        let shell = div()
            .debug_selector(|| "merge-shell".into())
            .flex()
            .flex_none()
            .flex_col()
            .gap_3()
            .h(px(SHELL - 2. * PAD))
            .child(head)
            .children(meter)
            .child(status)
            .child(foot)
            .child(div().absolute().child(Says("merge-says", says.into())));

        let log = opened.then(|| {
            let rows = steps.iter().enumerate().filter(|_| on);
            let rows = rows.map(|(ix, s)| step_row(t, ix, s));
            crate::scroll::y(div().id("merge-log").debug_selector(|| "merge-log".into()))
                .track(&card.log.log)
                .flex_1()
                .min_h_0()
                .mt_4()
                .child(div().flex().flex_col().gap_1().children(by_hand_too).children(rows))
        });
        let room = |share: f32| high * share;
        let height = if opened { WHOLE.min(room(0.85)) } else { SHELL };
        let body = modal_card(t)
            .debug_selector(|| "merge-window".into())
            .w(px(DialogWidth::Medium.px()))
            .max_w(gpui::relative(0.95))
            .h(px(height))
            .flex()
            .flex_col()
            .typeset(t, Role::Body)
            .child(select::piece(&read, shell))
            .children(log.map(|log| select::piece(&read, log)));
        // In the middle, or as much higher as what may open under it needs.
        let top = (high - SHELL).min(room(1.85) - 2. * WHOLE).max(room(0.15)) / 2.;
        modal(t, body, crate::layer::OVER_DIALOG)
            .stands()
            .room(move |room| room.items_start().pt(px(top)))
            .shuts(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| this.cards.close_card(cx)))
    }

    /// What was planned in a window of its own, as it runs and as it ended: that window is as high as it was, and its
    /// buttons stand where they stood.
    pub(super) fn planned_run(&self, card: &FlowCard, t: &Theme, cx: &mut Context<Main>) -> Modal {
        let (all, on) = (card.steps(), card.commands);
        let (says, status) = match &card.ended {
            None => {
                let line = now(&all);
                let mark = div().w(px(icon::SIZE)).flex_none().child(spinner_small(t.accent));
                let row = div().flex().items_center().gap_2().text_color(t.text_muted).child(mark);
                (
                    line.clone(),
                    row.child(div().flex_1().min_w_0().whitespace_normal().child(select::read(line))),
                )
            }
            Some(ended) => self.how_it_ended(card, ended, None, &card.title, t),
        };
        // What went wrong is said over them, and what git did only to whoever asks.
        let steps = all.into_iter().filter(|s| on || s.title != CHECKING).enumerate().map(|(ix, mut s)| {
            if !on {
                (s.note, s.requests) = (None, 0);
                s.commands.clear();
            }
            step_row(t, ix, &s).flex_none().pb_1()
        });
        let by_hand_too = match card.ended.as_ref().and_then(|e| e.prompt.as_ref()) {
            Some(AgentPrompt::FixBrief(_, how)) => Some(by_hand(t, how, cx)),
            _ => None,
        };
        let title = card.title.clone();
        let head = div()
            .id("flow-title")
            .min_w_0()
            .when(!card.whole, |head| head.overflow_hidden().whitespace_nowrap().text_ellipsis())
            .when(card.whole, |head| head.whitespace_normal())
            .tip(title.clone())
            .child(select::read(title.clone()));
        let toggle = commands_button(on, cx);

        let live = card.ended.is_none();
        // One with more to say than its room (`Open settings`) stands beside them.
        let resume = card.ended.as_ref().and_then(|e| e.resume.clone()).filter(|r| r.label() == AGAIN);
        let beside = card.ended.as_ref().map(|e| {
            let other = e.resume.clone().filter(|_| resume.is_none());
            ways_on(card, &Ended { resume: other, ..e.clone() }, cx)
        });
        let leaves = |id: &'static str, says: &'static str, cx: &mut Context<Main>| {
            button(id, says)
                .small()
                .outlined()
                .shortcut("back")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cards.close_card(cx)))
        };
        let hides = "Put the card away; the write runs on and says how it ended";
        // The button of a clean-up shows no key: Enter is its search's.
        let main = |b: crate::ui::Button| {
            let b = b.room_for(card.room(card.pressed.clone())).small();
            b.when(card.clean.is_none(), |b| b.kbd("enter"))
        };
        let (leave, act) = match (live, resume) {
            (true, _) => (
                Some(leaves("flow-close", "Hide", cx).room_for(LEAVES).tooltip(hides)),
                main(button("flow-run", card.pressed.clone()).primary().disabled(true)),
            ),
            (false, Some(resume)) => (
                Some(leaves("flow-close", "Close", cx).room_for(LEAVES)),
                main(goes_on(resume, cx).primary()),
            ),
            (false, None) => (None, main(leaves("flow-close", "Close", cx)).kbd_shown(false).answers()),
        };
        let status = status.debug_selector(|| "merge-status".into()).typeset(t, Role::Small);
        let rows = crate::scroll::y(div().id("flow-run-rows"))
            .track(&card.rows)
            .flex_1()
            .min_h_0()
            .child(status.flex_none().pb_3())
            .children(by_hand_too.map(|how| how.flex_none().pb_3()))
            .children(steps);
        let body = dialog("flow", DialogWidth::Medium)
            .high(card.high)
            .title(head)
            .child(crate::scroll::whole(t.elevated, rows, &card.rows))
            .child(div().absolute().child(Says("merge-says", format!("{title}. {says}").into())))
            .lead(div().ml(px(-crate::ui::SMALL_PAD)).child(toggle))
            .actions(beside.into_iter().flatten())
            .actions(leave)
            .action(act)
            .draw(t);
        modal(t, body, crate::layer::OVER_DIALOG)
            .stands()
            .shuts(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| this.cards.close_card(cx)))
    }

    /// How it ended: what a person has to know first, whole, and then what was done.
    fn how_it_ended(
        &self,
        card: &FlowCard,
        ended: &Ended,
        told: Option<&Told>,
        title: &str,
        t: &Theme,
    ) -> (String, Div) {
        let waits = ended.waits.is_some();
        let (first, rest) = match told.filter(|_| !waits) {
            _ if waits => {
                let says = self.asked_on(card.repo, card.id).map_or(ended.text.to_string(), |a| a.says());
                (says, format!("{NAME} looks again by itself, and cleans up here once it has merged."))
            }
            Some(told) => match (&told.wrong, &told.did[..]) {
                (Some(why), did) => (why.clone(), did.join(". ")),
                (None, [first, rest @ ..]) if ended.ok => (first.clone(), rest.join(". ")),
                (None, _) if ended.ok => (String::new(), String::new()),
                (None, did) => (ended.text.to_string(), did.join(". ")),
            },
            None => (ended.text.to_string(), String::new()),
        };
        // The host's own sentence, and under it what was being done.
        let (first, rest) = match notice::host_said(&first) {
            Some((doing, says)) => {
                let doing = notice::capitalised(doing.trim_end_matches([':', ' ']));
                let rest = [doing, rest].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(". ");
                (notice::capitalised(says), rest)
            }
            None => (notice::plain(&first).into_owned(), rest),
        };
        // One that landed can have a sync after it that did not come through.
        let ok = ended.ok && told.is_none_or(|t| t.wrong.is_none());
        let (mark, ink) = match (waits, ok) {
            (true, _) => (icon::draw(Icon::Running, t.warning), t.warning),
            (_, true) => (icon::draw(Icon::Passed, t.success), t.text),
            (_, false) => (icon::draw(Icon::Failed, t.error), t.error),
        };
        let lines = div().flex_1().min_w_0().flex().flex_col().gap_1().whitespace_normal();
        // What went as it should is no part of what did not.
        let calm = |line: &str| ended.left.iter().any(|left| left == line);
        let words = |says: String, ink| {
            let line = |l: &str| {
                div().when(calm(l), |d| d.text_color(t.text_muted)).child(select::read(l.to_string()))
            };
            let lines = says.lines().map(line).collect::<Vec<_>>();
            div().text_color(ink).children(lines)
        };
        let row = div().flex().items_start().gap_2();
        if first.is_empty() || first == title {
            return (rest.clone(), row.child(lines.child(words(rest, t.text_muted))));
        }
        let says = first.clone();
        let lines = lines.child(words(first, ink));
        let lines = lines.children((!rest.is_empty()).then(|| words(rest, t.text_muted)));
        // glyph: beside the middle of the first line.
        (says, row.child(div().flex_none().pt(px(2.)).child(mark)).child(lines))
    }
}

impl Main {
    /// What an earlier try of any of these came to goes, and with it what was told of it.
    pub(in crate::app) fn tries_again(&mut self, repo: usize, prs: &[u64]) {
        self.cards.drop_tries(repo, prs).into_iter().for_each(|pr| self.notices.settled((repo, pr)));
    }

    /// The merge that the work now ending is of.
    pub(in crate::app) fn merge_at_work(&self) -> Option<(usize, u64)> {
        let repo = self.running.op_repo?;
        Some((repo, self.cards.started_on(repo, self.cards.live_id(repo)?)?))
    }

    /// A merge that did not come to its end is kept, for whoever asks. By itself it comes up only over its own page, and
    /// only where the host has not answered: a toast says the rest.
    pub(super) fn merge_stopped(&mut self, id: u64, waits: bool, cx: &mut Context<Self>) {
        let Some(card) = self.cards.all_cards().find(|c| c.id == id).cloned() else { return };
        let Some(pr) = card.merge.as_ref().map(|m| m.pr) else { return };
        let on = (card.repo, pr);
        self.cards.cards_behind.retain(|c| c.id != id);
        self.cards.stopped.retain(|c| (c.repo, c.merge.as_ref().map(|m| m.pr)) != (on.0, Some(pr)));
        self.cards.stopped.push(card.clone());
        if waits && !self.cards.merge_up(on.0, on.1) {
            let here = self.reading.detail_key == Some(DetailKey::Pr { repo: on.0, id: pr });
            match here && self.cards.flow_card.is_none() {
                true => self.cards.flow_card = Some(card),
                false => {
                    let says = self.cards.asked_on(on.0, id).map(|a| a.says()).unwrap_or_default();
                    self.notices.tell(notice::Tone::Warning, &says, notice::split(&says), None, None);
                    self.notices.opens(&says, on);
                }
            }
        }
        self.cards.raise_failed_card();
        crate::frames::notify(cx);
    }

    /// The pull request a merge was started on, with the window of that merge over it where one is kept.
    pub(in crate::app) fn open_merge_of(
        &mut self,
        repo: usize,
        pr: u64,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.is_some() {
            self.close_settings(window, cx);
        }
        // The page may be the one under History, which opening it again leaves there.
        self.leave_history(cx);
        self.running.close_merge_preview(cx);
        self.open_pr(repo, pr, cx);
        let of = |c: &&FlowCard| c.repo == repo && c.merge.as_ref().is_some_and(|m| m.pr == pr);
        // The sync after it may still run.
        let runs = self.cards.cards_behind.iter().position(|c| of(&c) && c.ended.is_none());
        let runs = runs.map(|ix| self.cards.cards_behind.remove(ix));
        let Some(card) = runs.or_else(|| self.cards.stopped.iter().find(of).cloned()) else { return };
        self.cards.send_card_behind();
        // Another that failed waits for its turn.
        if let Some(other) = self.cards.flow_card.take().filter(|c| c.merge.is_none() && c.ended.is_some()) {
            self.cards.cards_behind.push(other);
        }
        let id = card.id;
        self.cards.flow_card = Some(card);
        self.watch_card(id, cx);
        crate::frames::notify(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{keyboard::tests::Still, ops::asked_merge_wiring as wiring};
    use gpui::{Entity, TestAppContext, VisualTestContext, size};
    use murdock_core::progress;

    fn ran(steps: usize) -> Arc<Progress> {
        let p = Progress::planned(["Merge #1 into main".to_string()]);
        let _on = p.attach();
        for i in 0..steps {
            let step = progress::step(format!("Step {i}"));
            progress::command(&["push", "origin", "a-branch-with-quite-a-long-name-that-has-to-wrap"], true);
            step.done();
        }
        drop(_on);
        p
    }

    fn up(main: &Entity<Main>, cx: &mut VisualTestContext, change: impl FnOnce(&mut FlowCard)) {
        main.update(cx, |m, cx| {
            change(m.cards.flow_card.as_mut().expect("it is up"));
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
    }

    fn ended(ok: bool, waits: Option<Option<(String, String)>>) -> Option<Ended> {
        Some(Ended { ok, text: "It ended".into(), prompt: None, resume: None, left: Vec::new(), waits })
    }

    const TOP: [&str; 4] = ["merge-shell", "merge-status", "button flow-close", "button flow-commands"];

    /// A hundred steps, any end, and what git did shown or not: only the log changes its size.
    #[gpui::test]
    fn only_the_log_changes_its_size(cx: &mut TestAppContext) {
        let (main, cx, ..) = wiring::window(cx);
        // None of them is a merge.
        for of in [0, 1, 3, 12] {
            for (w, h) in [(1440., 900.), (792., 792.), (700., 420.)] {
                cx.simulate_resize(size(px(w), px(h)));
                main.update(cx, |m, cx| {
                    m.settings = None;
                    let prs: Vec<u64> = (1..=of).collect();
                    let (id, _) = m.cards.run_behind(0, "Merge the stack into main".into(), Vec::new());
                    if of > 0 {
                        m.cards.is_merge(Some(id), 1, prs);
                    }
                    m.show_steps(cx);
                });
                cx.run_until_parked();
                let mut top = Still::of(&TOP[..3]);
                let shell = top.holds(cx, "as it opens")[0];
                assert!(shell.bottom() <= px(h), "in the window");
                let left = cx.debug_bounds(TOP[3]).unwrap().origin;
                for steps in [1, 100] {
                    up(&main, cx, |c| c.progress = Some(ran(steps)));
                    top.holds(cx, format!("{steps} steps"));
                }
                let window = cx.debug_bounds("merge-window").unwrap();
                up(&main, cx, |c| c.commands = true);
                top.holds(cx, "with the log");
                let whole = cx.debug_bounds("merge-window").unwrap();
                assert_eq!((whole.origin, whole.size.width), (window.origin, window.size.width));
                assert!(whole.size.height > window.size.height && whole.bottom() <= px(h), "{whole:?}");
                up(&main, cx, |c| c.progress = Some(ran(100)));
                assert_eq!(cx.debug_bounds("merge-window"), Some(whole), "more steps");
                let why = "The branch needs two approvals, and only one person has approved it. ".repeat(20);
                let told = Told { title: "Stopped".into(), wrong: Some(why), did: vec!["Deleted a".into()] };
                for end in [ended(true, None), ended(false, None), ended(false, Some(None))] {
                    up(&main, cx, |c| {
                        c.ended = end;
                        c.merge.iter_mut().for_each(|m| m.told = Some(told.clone()));
                    });
                    top.holds(cx, "as it ends");
                    assert_eq!(cx.debug_bounds(TOP[3]).unwrap().origin, left);
                    assert_eq!(cx.debug_bounds("merge-window"), Some(whole), "as it ends");
                }
                main.update(cx, |m, cx| m.cards.close_card(cx));
            }
        }
    }

    /// The log goes on at its end, also where it was painted longer between two looks, until somebody scrolls up.
    #[gpui::test]
    fn the_log_follows_its_end_until_somebody_scrolls_up(cx: &mut TestAppContext) {
        let (main, cx, ..) = wiring::window(cx);
        cx.simulate_resize(size(px(1440.), px(900.)));
        main.update(cx, |m, cx| {
            m.settings = None;
            let (id, _) = m.cards.run_behind(0, "Merge the stack into main".into(), Vec::new());
            m.cards.is_merge(Some(id), 1, vec![1]);
            m.show_steps(cx);
        });
        up(&main, cx, |c| (c.commands, c.progress) = (true, Some(ran(40))));
        let look = |cx: &mut VisualTestContext| {
            up(&main, cx, |c| {
                c.follow();
            });
            main.read_with(cx, |m, _| {
                let log = &m.cards.flow_card.as_ref().unwrap().log.log;
                (log.offset().y, -log.max_offset().y)
            })
        };
        for steps in [40, 60, 100] {
            up(&main, cx, |c| c.progress = Some(ran(steps)));
            let (at, end) = look(cx);
            assert_eq!(at, end, "{steps} steps");
        }
        up(&main, cx, |c| c.log.log.set_offset(gpui::point(px(0.), px(-200.))));
        for steps in [100, 120] {
            up(&main, cx, |c| c.progress = Some(ran(steps)));
            assert_eq!(look(cx).0, px(-200.), "{steps} steps");
        }
    }

    /// Whatever ran, the host's own sentence comes first, and what was being done is under it. The code and the address
    /// are with the git commands and in what the copy takes.
    #[gpui::test]
    fn a_refusal_is_said_in_the_hosts_words(cx: &mut TestAppContext) {
        let (main, cx, ..) = wiring::window(cx);
        let why = "The branch main needs two approvals. Only one person has approved this pull request";
        let no = format!("Bitbucket 403 (refused) on fake://merge: {why}");
        for merge in [false, true] {
            let says = main.update_in(cx, |m, window, _| {
                let (id, _) = m.cards.run_behind(0, "Push feat".into(), Vec::new());
                if merge {
                    m.cards.is_merge(Some(id), 1, vec![1]);
                    let e = anyhow::anyhow!("merging #1 (feat → main): {no}");
                    m.did_not_merge(0, 1, &e);
                }
                let card = m.cards.live_card(0).unwrap();
                let text = format!("opening the pull request from feat onto main: {no}").into();
                card.ended = ended(false, None).map(|e| Ended { text, ..e });
                let card = card.clone();
                let told = card.merge.as_ref().and_then(|m| m.told.as_ref());
                let t = *Theme::of(window);
                let says = m.cards.how_it_ended(&card, card.ended.as_ref().unwrap(), told, &card.title, &t).0;
                m.cards.drop_live(0);
                m.cards.cards_behind.clear();
                says
            });
            assert_eq!(says, why, "a merge: {merge}");
        }
        let toast =
            main.read_with(cx, |m, _| m.notices.toasts.read(|t| Some((t.said.clone(), t.full.clone()))));
        let (said, full) = &toast[0];
        assert_eq!((said.title.as_str(), said.detail.as_deref()), ("#1 did not merge", Some(why)));
        assert!(full.contains("fake://merge"), "the copy has all of it");
    }

    /// A quit while one pull request merges is asked about, until the host has answered.
    #[gpui::test]
    fn a_merge_of_one_asks_before_the_app_quits(cx: &mut TestAppContext) {
        let (main, cx, _, id, _dir) = wiring::window(cx);
        main.update(cx, |m, cx| {
            m.settings = None;
            assert!(m.may_leave(cx), "nothing runs");
            wiring::merge(m, id, cx);
            assert!(!m.may_leave(cx) && m.cards.leave_up());
        });
        main.update_in(cx, |m, window, cx| {
            m.close_layer(crate::app::Layer::Leave, window, cx);
            assert!(!m.cards.leave_up(), "it goes on merging");
            assert!(!m.may_leave(cx), "and asks again");
        });
        cx.run_until_parked();
        main.update(cx, |m, cx| {
            assert!(!m.cards.leave_up(), "the question goes with the merge");
            assert!(m.may_leave(cx));
            // The sync after it is ours, and the host has nothing to go on with.
            let (id, _) = m.cards.run_behind(0, "Merge #1 into main".into(), Vec::new());
            m.cards.is_merge(Some(id), 1, vec![1]);
            assert!(!m.may_leave(cx));
            assert_eq!(m.cards.merges_one(), Some((1, false)), "nothing was sent");
            let progress = m.cards.flow_card.iter().chain(&m.cards.cards_behind).find(|c| c.id == id);
            let progress = progress.unwrap().progress.clone().unwrap();
            let on = progress.attach();
            progress::step(CHECKING).done();
            assert_eq!(m.cards.merges_one(), Some((1, false)), "a check asks for nothing");
            let _merge = progress::step("Merge #1 into main");
            drop(on);
            assert_eq!(m.cards.merges_one(), Some((1, true)));
            m.cards.merged_so_far(id, vec![1]);
            assert!(m.may_leave(cx));
        });
    }

    #[test]
    fn the_line_holds_over_the_short_checks_between_two_steps() {
        let p = Progress::planned(["Merge #1 into main".to_string(), "Merge #2 into main".to_string()]);
        let says = |p: &Progress| now(&p.snapshot().1);
        assert_eq!(says(&p), "Merge #1 into main", "nothing runs yet");
        let _on = p.attach();
        progress::command(&["fetch"], true);
        assert_eq!(says(&p), "Merge #1 into main", "a check comes first");
        progress::step("Merge #1 into main").done();
        progress::command(&["fetch"], true);
        assert_eq!(says(&p), "Merge #1 into main", "a check in between");
        let two = progress::step("Merge #2 into main");
        assert_eq!(says(&p), "Merge #2 into main");
        two.done();
    }

    /// A merge the host refuses, after its page was left by `leave`.
    fn refused(
        cx: &mut TestAppContext,
        leave: impl Fn(&mut Main, &mut Context<Main>),
    ) -> (Entity<Main>, &mut VisualTestContext, u64, tempfile::TempDir) {
        let (main, cx, fake, id, dir) = crate::app::detail::read::follows_writes::page_up(cx);
        fake.set_draft("feat", false);
        fake.require("");
        fake.refuse_next("merge", 1, "The branch main needs two approvals");
        main.update(cx, |m, cx| {
            m.settings = None;
            wiring::merge(m, id, cx);
            leave(m, cx);
        });
        cx.run_until_parked();
        (main, cx, id, dir)
    }

    fn press(cx: &mut VisualTestContext, button: &'static str) {
        let at = cx.debug_bounds(button).unwrap_or_else(|| panic!("no {button}")).center();
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
    }

    /// A merge that was refused comes up over no page. Open on its toast and in History goes to its pull request with
    /// its window up, as often as somebody asks, until it is tried again.
    #[gpui::test]
    fn a_merge_that_failed_is_opened_from_wherever_it_is_said(cx: &mut TestAppContext) {
        let elsewhere = |m: &mut Main, cx: &mut Context<Main>| m.switch_tab(None, cx);
        let (main, cx, id, _dir) = refused(cx, elsewhere);
        let page = Some(DetailKey::Pr { repo: 0, id });
        let window = |cx: &mut VisualTestContext| {
            main.read_with(cx, |m, _| {
                let card = m.cards.flow_card.as_ref()?;
                let told = card.merge.as_ref()?.told.clone()?;
                Some((m.reading.detail_key.clone(), told.title, told.wrong?))
            })
        };
        assert_eq!(window(cx), None, "nothing comes up by itself");
        let toast = main.read_with(cx, |m, _| m.notices.toasts.read(|t| t.open));
        assert_eq!(toast, [(0, id)], "one toast says it");
        for _ in 0..2 {
            main.update_in(cx, |m, window, cx| m.open_merge_of(0, id, window, cx));
            cx.run_until_parked();
            let (on, title, why) = window(cx).expect("its window is up");
            assert_eq!((on, title), (page.clone(), format!("#{id} did not merge")));
            assert!(why.contains("needs two approvals"), "{why}");
            assert!(
                cx.debug_bounds("button flow-copy-prompt").is_some(),
                "with what a person can do about it"
            );
            press(cx, "button flow-close");
            assert_eq!(window(cx), None);
            main.update(cx, |m, cx| m.switch_tab(None, cx));
        }
        main.update_in(cx, |m, window, cx| m.open_history(window, cx));
        cx.run_until_parked();
        press(cx, "button open-merge-0");
        assert!(window(cx).is_some(), "from History");
        main.update_in(cx, |m, window, cx| {
            assert!(!m.history.history_view, "and its page is under it");
            m.cards.close_card(cx);
            m.open_settings(None, window, cx);
            m.open_merge_of(0, id, window, cx);
            assert!(m.settings.is_none() && m.cards.merge_up(0, id), "over its page from Settings");
        });

        main.update(cx, |m, cx| {
            m.cards.close_card(cx);
            wiring::merge(m, id, cx);
            assert!(!m.cards.has_stopped(0, id), "tried again");
            assert!(m.notices.toasts.is_empty(), "and no toast says the old");
        });
        cx.run_until_parked();
    }

    /// Not known yet, with another page in front: one toast and History open its window, and no toast says it once it
    /// is known.
    #[gpui::test]
    fn a_merge_that_is_not_known_yet_is_opened_too_until_it_is(cx: &mut TestAppContext) {
        use murdock_core::forge::PrState;
        let (main, cx, fake, id, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        fake.set_draft("feat", false);
        fake.require("");
        fake.set_source_commit("feat", &"a".repeat(40));
        fake.refuse_next("merge", 1, "later never");
        main.update(cx, |m, cx| {
            m.settings = None;
            wiring::merge(m, id, cx);
            m.switch_tab(None, cx);
        });
        cx.run_until_parked();
        let toasts = |cx: &mut VisualTestContext| {
            main.read_with(cx, |m, _| m.notices.toasts.read(|t| Some((t.full.clone(), t.open))))
        };
        assert_eq!(toasts(cx).iter().filter_map(|t| t.1).collect::<Vec<_>>(), [(0, id)], "{:?}", toasts(cx));
        main.update_in(cx, |m, window, cx| m.open_history(window, cx));
        cx.run_until_parked();
        press(cx, "button open-merge-0");
        main.update(cx, |m, cx| {
            assert!(m.cards.flow_card.as_ref().is_some_and(|c| c.waits().is_some()), "its window");
            m.cards.close_card(cx);
            m.switch_tab(None, cx);
        });
        fake.set_state("feat", PrState::Merged);
        main.update(cx, |m, cx| m.look_asked(0, cx));
        cx.run_until_parked();
        assert!(toasts(cx).iter().all(|t| !t.0.contains("may still")), "{:?}", toasts(cx));
    }

    /// Whatever somebody goes to while it merges, it merges.
    #[gpui::test]
    fn a_merge_goes_on_when_its_page_is_left(cx: &mut TestAppContext) {
        use murdock_core::forge::{Forge, PrState};
        for way in 0..4 {
            let mut app = cx.clone();
            let (main, cx, fake, id, dir) = crate::app::detail::read::follows_writes::page_up(&mut app);
            fake.set_draft("feat", false);
            fake.require("");
            main.update_in(cx, |m, window, cx| {
                m.settings = None;
                wiring::merge(m, id, cx);
                m.show_steps(cx);
                match way {
                    0 => m.switch_tab(None, cx),
                    1 => m.open_pr(0, id + 1, cx),
                    2 => m.open_history(window, cx),
                    _ => m.cards.close_card(cx),
                }
            });
            cx.run_until_parked();
            assert_eq!(fake.get_pr(id).unwrap().state, PrState::Merged, "way {way}");
            assert_eq!(fake.calls("merge"), 1, "way {way}");
            drop(dir);
        }
    }

    /// It is said in its window or in a toast, and never in both. One that landed is said so, also where the checkout
    /// could not follow it.
    #[gpui::test]
    fn a_merge_is_said_in_its_window_or_in_a_toast(cx: &mut TestAppContext) {
        for (watched, lands, follows) in
            [true, false].into_iter().flat_map(|w| [(w, true, true), (w, true, false), (w, false, true)])
        {
            let of = format!("watched: {watched}, lands: {lands}, follows: {follows}");
            let mut app = cx.clone();
            let (main, cx, fake, id, dir) = crate::app::detail::read::follows_writes::page_up(&mut app);
            fake.set_draft("feat", false);
            fake.require("");
            // Without a `main` here there is nothing to go on to.
            let _git = follows.then(|| wiring::pushed(&dir));
            if !lands {
                fake.refuse_next("merge", 1, "no");
            }
            main.update(cx, |m, cx| {
                m.settings = None;
                wiring::merge(m, id, cx);
                if watched {
                    m.show_steps(cx);
                }
            });
            cx.run_until_parked();
            main.read_with(cx, |m, _| {
                let title =
                    |c: &FlowCard| (c.ended_ok(), c.merge.as_ref().unwrap().told.clone().unwrap().title);
                let says =
                    if lands { format!("Merged #{id} into main") } else { format!("#{id} did not merge") };
                let up = m.cards.flow_card.as_ref().map(title);
                assert_eq!(up, watched.then_some((lands && follows, says)), "{of}");
                assert_eq!(m.notices.toasts.is_empty(), watched, "{of}");
                assert_eq!(m.cards.has_stopped(0, id), !(lands && follows), "{of}");
            });
        }
    }

    /// A stack that stopped halfway: what landed, why it stopped and the way on stay when the sync after it is through.
    #[gpui::test]
    fn what_stopped_a_stack_outlives_the_sync_after_it(cx: &mut TestAppContext) {
        use crate::app::mergeasked::MergeSaid;
        use murdock_core::{flow::Report, stack::said::Landed};
        let (main, cx, ..) = wiring::window(cx);
        main.update_in(cx, |m, window, cx| {
            let (id, _) = m.cards.run_behind(0, "Merge the stack into main".into(), Vec::new());
            m.cards.is_merge(Some(id), 1, vec![1, 2, 3]);
            m.open_merge_of(0, 1, window, cx);
            assert!(m.cards.merge_up(0, 1), "also while the sync after it runs");
            m.cards.close_card(cx);
            m.cards.live_card(0).unwrap().ended = ended(false, None);
            m.merge_stopped(id, false, cx);
            let stopped = Some((2, "two".to_string(), "it needs two approvals".to_string()));
            let landed = Landed { stopped, ..Landed::all(vec![1], "main") };
            let after = MergeSaid { landed, again: Some(3), on: 1 };
            let synced = Report::ok(vec!["one: deleted, main has all of it".into()]);
            let again = StackOp::Sync { branch: "one".into(), agreed: None, after: None };
            m.landed_and_synced(0, &after, &synced, again, cx);
            m.open_merge_of(0, 1, window, cx);
            let merge = m.cards.flow_card.as_ref().unwrap().merge.clone().unwrap();
            let told = merge.told.unwrap();
            assert_eq!(told.title, "Merged #1. Stopped at #2");
            assert_eq!(told.wrong.as_deref(), Some("It needs two approvals"));
            assert_eq!(merge.merged, [1]);
            assert!(matches!(merge.resume, Some(Resume::Merge { repo: 0, pr: 3 })));
        });
    }
}
