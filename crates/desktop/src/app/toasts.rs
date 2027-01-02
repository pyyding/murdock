use super::{Main, Resume, ops::StackOp, state::Notices, tabs::DetailKey};
use crate::typo::{Role, Size, Typeset};
use crate::{
    icon::Icon,
    select,
    theme::Theme,
    ui::{DialogWidth, Tip, Tips, button, dot, raised},
};
use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, ClipboardItem, Context, Div, FontWeight, SharedString, Stateful, Window, div, px,
};
use murdock_core::{
    forge::{ErrorKind, expiry},
    git::journal::{Entry, State},
    stack::{PrField, deed::Deed},
};

use gpui::{AnimationExt, SpringAnimation, SpringConfig, point};
use murdock_core::notice::{self, Button, Said, Tone};
use murdock_kit::toast::{MORE_H, Toast};
use std::time::Duration;

pub(super) const TOAST_W: f32 = 420.;
/// Beside a card it is as wide as fits there. Where that is less than this, it goes under the card.
const BESIDE_MIN: f32 = 340.;
const ROWS_MAX: usize = 4;
/// Of what a toast says under its title: why a merge stopped and what to do about it ends whole.
const DETAIL_ROWS_MAX: usize = 6;
pub(super) const LANDED: Duration = Duration::from_secs(6);
/// An answer's own padding.
const ANSWER_PAD: f32 = 14.;
const ANSWER_AIR: f32 = 9.;
const ANSWER_LINE: f32 = 18.;
/// From the window's edges.
const CORNER: f32 = 12.;
/// Above the buttons that write or drop struck lines, which stand in the same corner.
const OVER_STRIKES: f32 = 52.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// What the app has to tell.
    News,
    /// What a press did, in a few words: the next one takes its place.
    Answer,
    /// Until what it warns of no longer counts ([`Notices::settle`]).
    Stands,
}

/// What one toast says, and what its button does.
pub(super) struct Told {
    kind: Kind,
    tone: Tone,
    pub(super) said: Said,
    pub(super) full: String,
    prompt: Option<String>,
    pub(super) action: Option<ToastAct>,
    /// The merge it is about: its window, over the pull request it was started on.
    pub(super) open: Option<(usize, u64)>,
}

#[cfg(test)]
impl Told {
    pub(super) fn has_button(&self) -> bool {
        self.action.is_some()
    }
}

impl Notices {
    pub(super) fn tell(
        &mut self,
        tone: Tone,
        text: &str,
        said: Said,
        prompt: Option<String>,
        action: Option<ToastAct>,
    ) {
        self.tell_for(notice::lifetime, tone, text, said, prompt, action);
    }

    /// How a merge went, where no button keeps it up, stays long enough to read what the checkout did.
    pub(super) fn tell_landed(
        &mut self,
        tone: Tone,
        text: &str,
        said: Said,
        prompt: Option<String>,
        action: Option<ToastAct>,
    ) {
        let stays = |tone, button| notice::lifetime(tone, button).map(|_| LANDED);
        self.tell_for(stays, tone, text, said, prompt, action);
    }

    fn tell_for(
        &mut self,
        stays: impl Fn(Tone, Button) -> Option<Duration>,
        tone: Tone,
        text: &str,
        said: Said,
        prompt: Option<String>,
        action: Option<ToastAct>,
    ) {
        if let Some(repo) = action.as_ref().and_then(ToastAct::undo_in) {
            self.no_button(|t| {
                t.full != text && t.action.as_ref().is_some_and(|a| a.step_in() == Some(repo))
            });
        }
        // Told again without its button or its prompt, it keeps the ones it had.
        let was = self.toasts.told(text, |t| (t.prompt.clone(), t.action.clone()));
        let (had, could) = was.unwrap_or_default();
        let (prompt, action) = (prompt.or(had), action.or(could));
        let stays = stays(tone, action.as_ref().map_or(Button::None, ToastAct::button));
        let told = Told { kind: Kind::News, tone, said, full: text.into(), prompt, action, open: None };
        self.toasts.push(text.to_string(), stays, tone == Tone::Error, told);
    }

    fn plain(&mut self, kind: Kind, tone: Tone, text: &str, said: Said) {
        let stays = notice::lifetime(tone, Button::None).filter(|_| kind != Kind::Stands);
        let told = Told { kind, tone, said, full: text.into(), prompt: None, action: None, open: None };
        self.toasts.push(text.to_string(), stays, tone == Tone::Error, told);
    }

    pub(super) fn answer(&mut self, text: &str) {
        self.toasts.clear(|t| t.kind == Kind::Answer && t.full != text);
        let said = Said { title: notice::capitalised(text), detail: None };
        self.plain(Kind::Answer, Tone::Info, text, said);
    }

    /// A warning that stands for as long as it counts.
    pub(super) fn stand(&mut self, text: &str) {
        self.plain(Kind::Stands, Tone::Warning, text, notice::split(text));
    }

    /// What was warned of `counts`, or the warnings go.
    pub(super) fn settle(&mut self, counts: bool) {
        if !counts {
            self.toasts.clear(|t| t.kind == Kind::Stands);
        }
    }

    /// What each Undo that is offered puts back in `repo`.
    pub(super) fn undos(&self, repo: usize) -> Vec<Entry> {
        let mut all = self.toasts.read(|t| t.action.as_ref()?.undoes(repo).cloned());
        all.extend(self.held.as_ref().and_then(|a| a.resume.as_ref()?.undoes(repo).cloned()));
        all
    }

    /// Takes the Undo of `gone` away wherever it is offered. What was done stays said, as long as it would have been
    /// with no button.
    pub(super) fn drop_undo(&mut self, repo: usize, gone: &str) {
        self.no_button(|t| t.action.as_ref().and_then(|a| a.undoes(repo)).is_some_and(|e| e.id() == gone));
        let undoes = |r: &Resume| r.undoes(repo).is_some_and(|e| e.id() == gone);
        self.held.take_if(|a| a.resume.as_ref().is_some_and(undoes));
    }

    /// Takes the button off `those`.
    fn no_button(&self, those: impl Fn(&Told) -> bool) {
        self.toasts.change(|t| {
            if !those(t) {
                return None;
            }
            t.action = None;
            if let Some(d) = t.said.detail.take() {
                let left: Vec<&str> = d.split(" · ").filter(|d| *d != super::undo::PUSHES).collect();
                t.said.detail = Some(left.join(" · ")).filter(|d| !d.is_empty());
            }
            let left = if t.open.is_some() { Button::WayOn } else { Button::None };
            Some(notice::lifetime(t.tone, left))
        });
    }

    /// What was told as `text` is about the merge started on this one, and stays until somebody has seen to it.
    pub(super) fn opens(&mut self, text: &str, on: (usize, u64)) {
        self.toasts.change(|t| {
            (t.full == text).then(|| {
                t.open = Some(on);
                notice::lifetime(t.tone, Button::WayOn)
            })
        });
    }

    pub(super) fn retract(&mut self, text: &str) {
        self.toasts.clear(|t| t.full == text);
    }

    /// What was told of the merge started on this one no longer stands.
    pub(super) fn settled(&mut self, on: (usize, u64)) {
        self.toasts.clear(|t| t.open == Some(on));
    }

    /// The comment is deleted on the host, and nothing takes that back.
    pub(super) fn deleted(&mut self, key: &DetailKey, comment: u64) {
        self.toasts.clear(|t| match &t.action {
            Some(ToastAct::KeepComment { key: of, comment: it }) => of == key && *it == comment,
            _ => false,
        });
    }
}

#[derive(Clone)]
pub(super) enum ToastAct {
    Resume(Resume),
    Refresh,
    WhatsNew,
    Undismiss {
        repo: usize,
        branch: String,
    },
    RestoreEdit {
        key: DetailKey,
        field: PrField,
        text: String,
    },
    /// To the page of what could not be saved, where it is opened (`app::unsaved`).
    EditAgain(DetailKey),
    CopyTyped(String),
    Bases {
        at: Option<usize>,
        repo: murdock_core::config::RepoRef,
        bases: super::bases::Edit,
    },
    StackPrefs {
        at: Option<usize>,
        repo: murdock_core::config::RepoRef,
        prefs: murdock_core::config::StackMergePrefs,
    },
    UndoWrite {
        repo: usize,
        what: String,
        entry: Box<murdock_core::git::journal::Entry>,
        made: Option<String>,
    },
    CopyBrief(String),
    Review {
        key: DetailKey,
        verdict: Option<murdock_core::forge::Verdict>,
    },
    Unhold {
        from: std::sync::Arc<crate::session::Session>,
        key: DetailKey,
        at: usize,
        comment: Box<murdock_core::forge::NewComment>,
    },
    KeepDraft {
        from: std::sync::Arc<crate::session::Session>,
        key: DetailKey,
        draft: Box<murdock_core::review::drafts::Draft>,
    },
    KeepComment {
        key: DetailKey,
        comment: u64,
    },
}

impl Resume {
    fn undoes(&self, repo: usize) -> Option<&Entry> {
        match self {
            Resume::Undo { repo: of, entry, .. } if *of == repo => Some(entry),
            _ => None,
        }
    }
}

impl ToastAct {
    /// What of `repo` its press puts back.
    fn undoes(&self, repo: usize) -> Option<&Entry> {
        match self {
            ToastAct::UndoWrite { repo: of, entry, .. } if *of == repo => Some(entry),
            ToastAct::Resume(r) => r.undoes(repo),
            _ => None,
        }
    }

    /// The repository it undoes a step in, which can be undone elsewhere too. What was cut off is no step: each
    /// waits for a person.
    fn step_in(&self) -> Option<usize> {
        match self {
            ToastAct::UndoWrite { repo, .. } | ToastAct::Undismiss { repo, .. } => Some(*repo),
            ToastAct::Bases { at, .. } | ToastAct::StackPrefs { at, .. } => *at,
            ToastAct::Resume(Resume::Undo { repo, entry, .. }) if entry.state == State::Done => Some(*repo),
            _ => None,
        }
    }

    /// The same, of what a person wrote too. That has no other way back, so a later step leaves it its button.
    fn undo_in(&self) -> Option<usize> {
        match self {
            ToastAct::RestoreEdit { key, .. }
            | ToastAct::Unhold { key, .. }
            | ToastAct::KeepDraft { key, .. }
            | ToastAct::KeepComment { key, .. } => Some(key.repo()),
            _ => self.step_in(),
        }
    }

    fn button(&self) -> Button {
        match self {
            ToastAct::Resume(Resume::Undo { entry, .. }) if entry.half_undone() => Button::WayOn,
            ToastAct::UndoWrite { .. }
            | ToastAct::Undismiss { .. }
            | ToastAct::Bases { .. }
            | ToastAct::StackPrefs { .. }
            | ToastAct::Unhold { .. }
            | ToastAct::KeepDraft { .. }
            | ToastAct::Resume(Resume::CleanUp { .. } | Resume::Undo { .. })
            | ToastAct::WhatsNew => Button::TakesBack,
            // It goes as the host is asked ([`Notices::deleted`]), and never by a clock of its own.
            ToastAct::KeepComment { .. }
            | ToastAct::RestoreEdit { .. }
            | ToastAct::EditAgain(_)
            | ToastAct::CopyTyped(_)
            | ToastAct::CopyBrief(_)
            | ToastAct::Review { .. }
            | ToastAct::Refresh
            | ToastAct::Resume(_) => Button::WayOn,
        }
    }

    pub(super) fn label(&self) -> &'static str {
        match self {
            ToastAct::Resume(Resume::Settings) => "Settings",
            ToastAct::Resume(r) => r.label(),
            ToastAct::Refresh => "Refresh",
            ToastAct::WhatsNew => "What's new",
            ToastAct::Undismiss { .. }
            | ToastAct::RestoreEdit { .. }
            | ToastAct::Bases { .. }
            | ToastAct::Unhold { .. }
            | ToastAct::KeepComment { .. }
            | ToastAct::KeepDraft { .. }
            | ToastAct::StackPrefs { .. } => "Undo",
            ToastAct::UndoWrite { entry, .. } => entry.undo_label(),
            ToastAct::Review { .. } => "Open review",
            ToastAct::EditAgain(_) => "Edit again",
            ToastAct::CopyTyped(_) => "Copy what you typed",
            ToastAct::CopyBrief(_) => "Copy for agent",
        }
    }
}

impl Main {
    pub(crate) fn fail(&mut self, status: impl Into<SharedString>) {
        let status = status.into();
        self.record(status.clone(), true);
        self.toast_failure(Tone::Error, &status, None, None);
    }

    pub(crate) fn fail_with(&mut self, what: &str, e: &anyhow::Error) {
        self.fail_with_or(what, e, None);
    }

    /// `act` goes on its toast, unless the settings have to be seen to first.
    pub(super) fn fail_with_or(&mut self, what: &str, e: &anyhow::Error, act: Option<ToastAct>) {
        self.fail_kind_or(format!("{what} failed: {e:#}"), ErrorKind::of(e), act);
    }

    pub(super) fn fail_kind(&mut self, text: String, kind: ErrorKind) {
        self.fail_kind_or(text, kind, None);
    }

    fn fail_kind_or(&mut self, text: String, kind: ErrorKind, act: Option<ToastAct>) {
        let text: SharedString = text.into();
        self.record(text.clone(), true);
        let wanting = murdock_core::forge::access::wanting();
        let settings = kind.is_credentials().then(|| match (&expiry::all()[..], &wanting[..]) {
            ([one], _) => Resume::Token(one.connection.clone()),
            ([], [id]) if kind == ErrorKind::Scope => Resume::Token(id.clone()),
            _ => Resume::Settings,
        });
        if let Some(resume) = &settings {
            self.carry_on(resume.clone());
        }
        self.toast_failure(
            Tone::Error,
            &text,
            notice::kind_line(kind),
            settings.map(ToastAct::Resume).or(act),
        );
    }

    pub(super) fn stopped(&mut self, status: impl Into<SharedString>, resume: Resume) {
        let status = status.into();
        self.record(status.clone(), true);
        self.carry_on(resume.clone());
        self.toast_failure(Tone::Error, &status, None, Some(ToastAct::Resume(resume)));
    }

    /// One short line for what a host has not answered yet. Nothing failed, so no toast is raised.
    pub(super) fn waits(&mut self, status: String, merge: Option<(usize, u64)>) {
        self.record_on(status.into(), false, merge);
        if let Some(last) = self.history.activity.last_mut() {
            last.waits = true;
        }
    }

    pub(super) fn warn(&mut self, status: impl Into<SharedString>, action: Option<ToastAct>) {
        let status = status.into();
        self.record(status.clone(), true);
        self.toast_failure(Tone::Warning, &status, None, action);
    }

    pub(super) fn notice(&mut self, tone: Tone, status: impl Into<SharedString>) {
        self.notice_with(tone, status, None);
    }

    pub(super) fn notice_with(
        &mut self,
        tone: Tone,
        status: impl Into<SharedString>,
        action: Option<ToastAct>,
    ) {
        let status = status.into();
        self.record(status.clone(), false);
        self.notices.tell(tone, &status, notice::split(&status), None, action);
    }

    /// Offers what a sync left until somebody says yes: beside the words at the foot as well, which stay when the
    /// toast has gone. A refresh offers each once.
    pub(super) fn offer_deeds(&mut self, repo: usize, asks: &[Deed], refresh: bool, cx: &mut Context<Self>) {
        let was: Vec<_> = self.notices.offered.extract_if(.., |(r, _)| *r == repo).map(|(_, d)| d).collect();
        for deed in asks.iter().filter(|d| !refresh || !was.contains(d)) {
            let resume = Resume::Op(repo, StackOp::Agree(deed.clone()));
            self.notice_with(Tone::Info, deed.offer(), Some(ToastAct::Resume(resume.clone())));
            self.carry_on(resume);
            self.notices.mark(super::state::Dot::Asks, self.history.history_view);
            crate::frames::notify(cx);
        }
        self.notices.offered.extend(asks.iter().map(|d| (repo, d.clone())));
    }

    /// The lines of the newest that say what a run left.
    pub(super) fn has_left(&mut self, report: &murdock_core::flow::Report) {
        if let Some(last) = self.history.activity.last_mut() {
            last.left =
                report.left.iter().map(|l| notice::plain(&l.says).trim_end_matches('.').into()).collect();
        }
    }

    pub(super) fn carry_on(&mut self, resume: Resume) {
        if let Some(last) = self.history.activity.last_mut() {
            let asks = matches!(resume, Resume::Op(_, StackOp::Agree(_)));
            last.resume = Some(resume);
            if !asks {
                self.notices.held = Some(last.clone());
            }
        }
    }

    pub(super) fn toast_failure(
        &mut self,
        tone: Tone,
        text: &str,
        line: Option<&str>,
        mut action: Option<ToastAct>,
    ) {
        // Work that failed may have done a part of it.
        let back = self.running.way_back.take();
        let by_hand = back.as_ref().and_then(|(_, entry)| match action.is_some() {
            true => Some(entry.undone_by()),
            false => entry.pushes().then(|| super::undo::PUSHES.into()),
        });
        if let Some((repo, entry)) = back.filter(|_| action.is_none()) {
            let undo = Resume::Undo { repo, what: entry.what.clone(), entry: Box::new(entry) };
            self.carry_on(undo.clone());
            action = Some(ToastAct::Resume(undo));
        }
        let merge = self.merge_at_work();
        // The card says it: one that is up already, or one of other work, which comes up as that fails.
        let on_card = match merge {
            Some((repo, pr)) => self.cards.merge_up(repo, pr),
            None => self.running.op_repo.is_some_and(|r| self.cards.live_id(r).is_some()),
        };
        if on_card {
            return;
        }
        // The card in front has said it: the reads that fail after it have nothing to add.
        let away = notice::origin_away(text)
            || line.is_some_and(|l| Some(l) == notice::kind_line(ErrorKind::Network));
        if away && self.cards.says_origin_away() {
            return;
        }
        if self.notices.quiet_offline(tone, text, line, matches!(action, Some(ToastAct::Refresh))) {
            return;
        }
        let mut said = notice::split(text);
        // A host says no for more than the token, and says itself what for.
        let own = line == notice::kind_line(ErrorKind::Scope) && notice::host_said(text).is_some();
        if let Some(line) = line.filter(|_| !own) {
            said.detail = Some(line.to_string());
        }
        if let Some(by_hand) = by_hand {
            said.detail = Some(said.detail.map_or(by_hand.clone(), |d| format!("{d} · {by_hand}")));
        }
        let prompt =
            self.history.activity.last().and_then(|a| a.prompt.as_ref().map(|p| p.text().to_string()));
        self.notices.tell(tone, text, said, prompt, action);
        if let Some(on) = merge {
            self.notices.opens(text, on);
        }
    }

    pub(super) fn toast_act(&mut self, act: ToastAct, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            ToastAct::Resume(r) => self.resume(r, window, cx),
            ToastAct::Refresh => self.refresh_front_and_list(cx),
            ToastAct::WhatsNew => self.open_updates(window, cx),
            ToastAct::Undismiss { repo, branch } => {
                self.stack_op(repo, super::ops::StackOp::Undismiss(branch), cx)
            }
            ToastAct::Bases { repo, bases, .. } => self.apply_bases(&repo, bases, false, cx),
            ToastAct::StackPrefs { repo, prefs, .. } => self.restore_stack_prefs(&repo, prefs, cx),
            ToastAct::UndoWrite { repo, what, entry, made } => self.undo_write(repo, what, *entry, made, cx),
            ToastAct::CopyBrief(brief) => self.copy_text("the fix brief", brief, cx),
            ToastAct::Review { key, verdict } => {
                self.pending_review = Some((key.clone(), verdict));
                self.go_in_place(key, cx);
                crate::frames::notify(cx);
            }
            ToastAct::Unhold { from, key, at, comment } => self.hold_again(from, key, at, *comment, cx),
            ToastAct::KeepDraft { from, key, draft } => {
                self.edit_drafts(&from, &key, cx, move |d| d.keep((*draft).clone()))
            }
            ToastAct::KeepComment { key, comment } => {
                if !self.keep_comment(&key, comment, cx) {
                    self.warn("The comment is already deleted", None);
                }
            }
            ToastAct::EditAgain(key) => self.edit_again(key, cx),
            ToastAct::CopyTyped(text) => self.copy_text("what you typed", text, cx),
            ToastAct::RestoreEdit { key, field, text } => {
                self.text_waits(key.clone(), field, text);
                self.edit_again(key, cx);
            }
        }
    }

    pub(super) fn toast_layer(
        &mut self,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // Nothing is told over what stands there while the window starts.
        if self.home.boot.is_some() {
            return None;
        }
        let (toasts, t) = (self.notices.toasts.clone(), *t);
        let up = if self.reading.detail_view.struck.is_empty() { CORNER } else { OVER_STRIKES };
        // It never lies over the buttons of a card.
        let up_there = self.cards.flow_card_up() || self.running.merge.is_some();
        let beside = (f32::from(window.viewport_size().width) - DialogWidth::Medium.px()) / 2. - 2. * CORNER;
        let (wide, over) = match up_there {
            true => (beside.clamp(BESIDE_MIN, TOAST_W), beside >= BESIDE_MIN),
            false => (TOAST_W, true),
        };
        let card = move |toast: &Toast<Told>, cx: &mut Context<Self>| match toast.about.kind {
            Kind::Answer => Self::answer_card(&t, toast, wide, cx),
            _ => Self::toast_card(&t, toast, wide, cx),
        };
        // The dot is that of the worst of them, so a failure is seen behind what came after it.
        let pile = toasts.clone();
        let more = move |n: usize| {
            let fails = pile.hides(|told| told.tone == Tone::Error);
            let red = dot(t.deleted);
            let chip = raised(&t).h(px(MORE_H - 8.)).px_2().flex().items_center().gap_1p5();
            let says = chip.typeset(&t, Role::Meta).children(fails.then_some(red));
            div().h(px(MORE_H)).child(says.child(select::label(format!("{n} more")))).into_any_element()
        };
        toasts.draw(point(px(CORNER), px(up)), over, window, cx, card, more)
    }

    /// A few words and nothing to press, no wider than they are: a press on it puts it away.
    fn answer_card(t: &Theme, toast: &Toast<Told>, wide: f32, cx: &mut Context<Self>) -> AnyElement {
        let id = toast.id;
        let says: SharedString = toast.about.said.title.clone().into();
        let away = cx.listener(move |this, _: &ClickEvent, _, cx| {
            this.notices.toasts.dismiss(id);
            crate::frames::notify(cx);
        });
        let words = div()
            .min_w_0()
            .typeset(t, Role::Small)
            .line_height(px(ANSWER_LINE))
            .line_clamp(ROWS_MAX)
            .text_ellipsis()
            .child(select::read(says.clone()).pressed());
        let face = raised(t)
            .id(("toast", id as usize))
            .debug_selector(|| "answer".into())
            .role(gpui::Role::Status)
            .aria_label(says)
            .flex()
            .max_w(px(wide))
            // grid: a line of words in the middle of it, as high as a button and its air.
            .px(px(ANSWER_PAD))
            .py(px(ANSWER_AIR))
            .child(words)
            .on_click(away);
        select::plain_page(select::column::toast(id), face).into_any_element()
    }

    fn toast_card(t: &Theme, toast: &Toast<Told>, wide: f32, cx: &mut Context<Self>) -> AnyElement {
        let (id, told) = (toast.id, &toast.about);
        let tone = match told.tone {
            Tone::Error => t.error,
            Tone::Warning => t.warning,
            Tone::Success => t.success,
            Tone::Info => t.info,
        };
        let title: SharedString = told.said.title.clone().into();
        let count = toast.count;
        let bump = (count > 1).then(|| {
            div()
                .flex_none()
                .px_1()
                .rounded_sm()
                .type_size(Size::Meta)
                .font_weight(FontWeight::MEDIUM)
                .child(format!("×{count}"))
                .with_spring(
                    ("toast-bump", ((id as usize) << 16) | count as usize),
                    SpringAnimation::new(SpringConfig::new(120., 22., 1.)).to(0.).from(1.),
                    move |pill, lit: f32| pill.bg(tone.opacity(0.45 * lit.clamp(0., 1.))),
                )
                .into_any_element()
        });
        let detail = told.said.detail.as_deref().and_then(|d| d.lines().next()).filter(|d| !d.is_empty());
        let detail: Option<SharedString> = detail.map(|d| d.to_string().into());
        let copied = told.prompt.clone().unwrap_or_else(|| told.full.clone());
        let failed = matches!(told.tone, Tone::Error | Tone::Warning);
        let action = told.action.clone().map(|act| {
            button(("toast-act", id as usize), act.label()).small().outlined().on_click(cx.listener(
                move |this, _: &ClickEvent, window, cx| {
                    this.notices.toasts.dismiss(id);
                    this.toast_act(act.clone(), window, cx);
                    crate::frames::notify(cx);
                },
            ))
        });
        let open = told.open.map(|(repo, pr)| {
            button(("toast-open", id as usize), "Open").small().outlined().on_click(cx.listener(
                move |this, _: &ClickEvent, window, cx| {
                    this.notices.toasts.dismiss(id);
                    this.open_merge_of(repo, pr, window, cx);
                },
            ))
        });
        let copy = failed.then(|| {
            button(("toast-copy", id as usize), "")
                .icon(Icon::Copy)
                .small()
                .tooltip("Copy the error, with what was being done, for an agent")
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                    this.answer("error copied");
                    crate::frames::notify(cx);
                }))
        });
        let close =
            button(("toast-close", id as usize), "").icon(Icon::Close).small().tooltip("Dismiss").on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.notices.toasts.dismiss(id);
                    crate::frames::notify(cx);
                }),
            );
        let buttons = action
            .into_iter()
            .chain(open)
            .chain(copy)
            .chain(Some(close))
            .map(|b| b.into_any_element())
            .collect();
        let full = notice::plain(&told.full).into_owned().into();
        let face = toast_face(t, id as usize, tone, title, detail, bump, full, buttons).w(px(wide));
        select::page(select::column::toast(id), face).into_any_element()
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn toast_face(
    t: &Theme,
    id: usize,
    tone: gpui::Hsla,
    title: SharedString,
    detail: Option<SharedString>,
    bump: Option<AnyElement>,
    full: SharedString,
    buttons: Vec<AnyElement>,
) -> Stateful<Div> {
    raised(t)
        .id(("toast", id))
        .w(px(TOAST_W))
        .flex()
        .items_start()
        .gap_2p5()
        .py_2()
        .pl_3()
        .pr_1p5()
        .tip(Tip::of(title.clone()).rows([full]))
        .child(div().flex_none().h_6().flex().items_center().child(dot(tone)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .min_h_6()
                        .min_w_0()
                        .child(
                            div()
                                .min_w_0()
                                .type_size(Size::Small)
                                .font_weight(FontWeight::MEDIUM)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(select::read(title)),
                        )
                        .children(bump)
                        .child(div().flex_1())
                        .child(div().flex().flex_none().items_center().gap_0p5().children(buttons)),
                )
                // Under the buttons too, which else leave it a narrow column.
                .children(detail.map(|d| {
                    div()
                        .pr_1p5()
                        .typeset(t, Role::Meta)
                        .line_clamp(DETAIL_ROWS_MAX)
                        .text_ellipsis()
                        .child(select::read(d))
                })),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use murdock_core::forge::{Forge, ProviderKind, fake::FakeForge};

    /// A refresh that finds the same thing left says nothing, and a press that does says it again.
    #[gpui::test]
    fn a_refresh_offers_once_and_a_press_each_time(cx: &mut gpui::TestAppContext) {
        cx.update(crate::field::init);
        let (main, cx): (_, &mut gpui::VisualTestContext) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        let forge = FakeForge::new(ProviderKind::GitHub);
        let id = forge.open_as("alice", "theirs", "mine");
        let asks = [Deed::moves(&forge.get_pr(id).unwrap(), "main")];
        main.update(cx, |main, cx| {
            let mut offered = |refresh| {
                main.history.activity.clear();
                main.offer_deeds(0, &asks, refresh, cx);
                main.history
                    .activity
                    .last()
                    .and_then(|a| Some((a.text.to_string(), a.resume.as_ref()?.label())))
            };
            let says = format!("mine merged, and alice's #{id} still goes there. Move it to main?");
            assert_eq!(offered(true), Some((says.clone(), "Move it")));
            assert_eq!(offered(true), None);
            assert_eq!(offered(false), Some((says, "Move it")));
        });
    }

    /// A branch that a worktree has, and one that merged earlier: the toast is that of a merge that worked, with the
    /// way to clean up, and nothing to copy for a diagnosis.
    #[gpui::test]
    fn what_a_merge_leaves_is_no_failure(cx: &mut gpui::TestAppContext) {
        use crate::app::mergeasked::MergeSaid;
        use murdock_core::flow::{Left, Next, Report, Stopped};
        use murdock_core::stack::said::Landed;
        let (main, cx, _fake, _id, _dir) = crate::app::ops::asked_merge_wiring::window(cx);
        let stays = "typed-api stays: it is open in another worktree";
        let earlier = "event-scope merged earlier and is still here";
        let left =
            vec![Left::of("typed-api", stays), Left { cleans: true, ..Left::of("event-scope", earlier) }];
        let after = MergeSaid { landed: Landed::all(vec![1, 2], "test"), again: None, on: 1 };
        let again = StackOp::Sync { branch: "error-changes".into(), agreed: None, after: None };
        let title = "Merged #1 and #2 into test";
        main.update(cx, |m, cx| {
            let ok = Report { left: left.clone(), ..Report::ok(Vec::new()) };
            m.landed_and_synced(0, &after, &ok, again.clone(), cx);
            let all = format!("{title}. {stays}. {earlier}");
            let told = m
                .notices
                .toasts
                .told(&all, |t| (t.tone, t.prompt.is_some(), t.action.as_ref().map(ToastAct::label)));
            assert_eq!(told, Some((Tone::Success, false, Some("Clean up"))));
            assert!(m.history.activity.iter().all(|a| !a.failed));

            let stop = Stopped::at("error-changes", "the host said no", Next::ByHand);
            let broke = Report { left, ..Report::stopped(Vec::new(), stop) };
            m.landed_and_synced(0, &after, &broke, again, cx);
            let all = format!("{title}. Stopped at error-changes: the host said no. {stays}. {earlier}");
            let told = m.notices.toasts.told(&all, |t| (t.tone, t.prompt.is_some()));
            assert_eq!(told, Some((Tone::Error, true)), "what broke is still a failure");
        });
    }

    /// What an answer, a warning and a button that can do nothing more make way for.
    #[gpui::test]
    fn each_goes_once_it_counts_no_longer(cx: &mut gpui::TestAppContext) {
        cx.update(crate::field::init);
        let (main, cx): (_, &mut gpui::VisualTestContext) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        main.update(cx, |main, _| {
            let key = DetailKey::Pr { repo: 0, id: 1 };
            let news = ["push failed: no", "Comment deleted."];
            let keep = ToastAct::KeepComment { key: key.clone(), comment: 7 };
            let n = &mut main.notices;
            let said = |text| notice::split(text);
            n.tell(Tone::Error, news[0], said(news[0]), Some("prompt".into()), Some(ToastAct::Refresh));
            n.tell(Tone::Error, news[0], said(news[0]), None, None);
            n.tell(Tone::Info, news[1], said(news[1]), None, Some(keep));
            n.stand("two lines are not written");
            n.answer("copied the branch");
            n.answer("copied the link");
            let up = |n: &Notices, text| n.toasts.told(text, |_| ()).is_some();
            assert!(!up(n, "copied the branch") && up(n, "copied the link"), "an answer follows another");
            assert_eq!(
                n.toasts.told("copied the link", |t| t.said.title.clone()).unwrap(),
                "Copied the link"
            );
            let kept = n.toasts.told(news[0], |t| (t.prompt.is_some(), t.action.is_some()));
            assert_eq!(kept, Some((true, true)), "told again it keeps its button");
            n.settle(true);
            assert!(up(n, "two lines are not written"));
            n.settle(false);
            assert!(!up(n, "two lines are not written") && up(n, news[0]));
            n.deleted(&key, 8);
            assert!(up(n, news[1]));
            n.deleted(&key, 7);
            assert!(!up(n, news[1]), "an Undo that can undo nothing goes");
            assert!(n.went_offline() && up(n, "offline"));
            main.back_online();
            assert!(!up(&main.notices, "offline"));
        });
    }

    /// What went right goes with its Undo. What asks, what stopped and a deletion that waits have no clock.
    #[gpui::test]
    fn an_undo_goes_by_itself_and_a_question_does_not(cx: &mut gpui::TestAppContext) {
        let (main, cx, fake, id, dir) = crate::app::ops::asked_merge_wiring::window(cx);
        let git = murdock_core::git::Git::open(dir.path()).unwrap();
        let who = ["-c", "user.name=T", "-c", "user.email=t@example.invalid"];
        let first = ["commit", "-q", "--allow-empty", "-m", "first"];
        crate::app::line_written_on::git(dir.path(), &[&who[..], &first].concat(), "");
        crate::app::line_written_on::git(dir.path(), &["branch", "a"], "");
        let by = murdock_core::git::journal::By::Window;
        let rename = |git: &murdock_core::git::journal::Recording| git.rename_branch("a", "b");
        let (_, record) = murdock_core::git::journal::recorded(&git, by, "rename a to b", rename).unwrap();
        let entry = Box::new(record.back().unwrap());
        let key = DetailKey::Pr { repo: 0, id };
        let draft = Box::new(murdock_core::review::drafts::Draft {
            id: 1,
            on: murdock_core::review::drafts::Place::Change,
            body: "typed".into(),
            caret: 0,
            failed: false,
            stayed: false,
            sending: None,
            known: None,
            over: None,
        });
        let asks = Resume::Op(0, StackOp::Agree(Deed::moves(&fake.get_pr(id).unwrap(), "main")));
        let goes = ["Renamed a to b", "Draft discarded."];
        let stays = ["Comment deleted.", "Move it to main?", "merge stopped"];
        main.update_in(cx, |main, window, cx| {
            window.activate_window();
            let from = main.session_of(&key).unwrap();
            let keep = ToastAct::KeepComment { key: key.clone(), comment: 7 };
            main.notice_with(Tone::Info, stays[0], Some(keep));
            main.notice_with(Tone::Info, goes[1], Some(ToastAct::KeepDraft { from, key, draft }));
            let undo = ToastAct::UndoWrite { repo: 0, what: goes[0].into(), entry, made: None };
            main.notice_with(Tone::Success, goes[0], Some(undo));
            main.notice_with(Tone::Info, stays[1], Some(ToastAct::Resume(asks)));
            main.stopped(stays[2], Resume::Merge { repo: 0, pr: id });
            crate::frames::notify(cx);
        });
        let wait = |ms: u64| {
            for _ in 0..ms / 100 {
                cx.executor().advance_clock(Duration::from_millis(100));
                cx.run_until_parked();
            }
            let up = |text: &&str| main.read_with(cx, |m, _| m.notices.toasts.told(text, |_| ()).is_some());
            (goes.map(|t| up(&t)), stays.map(|t| up(&t)))
        };
        assert_eq!(wait(4_500), ([true; 2], [true; 3]));
        assert_eq!(wait(1_000), ([false; 2], [true; 3]));
        assert_eq!(wait(60_000), ([false; 2], [true; 3]));
    }

    /// A question keeps its button in History until it is answered, whatever else runs or fails meanwhile, and
    /// work that stopped keeps its own until branches of its repository move.
    #[gpui::test]
    fn a_line_in_history_keeps_its_button(cx: &mut gpui::TestAppContext) {
        use crate::app::runner::{OpKind, OpSpec};
        cx.update(crate::field::init);
        let (main, cx): (_, &mut gpui::VisualTestContext) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        let forge = FakeForge::new(ProviderKind::GitHub);
        let asks = ["one", "two"].map(|b| {
            let id = forge.open_as("alice", b, "mine");
            Deed::moves(&forge.get_pr(id).unwrap(), "main")
        });
        main.update(cx, |main, cx| {
            main.history.activity.clear();
            let buttons = |m: &mut Main, cx: &mut Context<Main>| {
                let lines = 0..m.history.activity.len();
                lines.filter(|i| m.resume_way(&m.history.activity[*i], cx).is_some()).count()
            };
            let begin = |m: &mut Main, repo: usize, kind: OpKind, cx: &mut Context<Main>| {
                let id = m.begin_op(
                    OpSpec {
                        flow: "x",
                        target: String::new(),
                        label: "approve #3".into(),
                        kind,
                        repo,
                        branch: None,
                        guesses: Vec::new(),
                        also: Vec::new(),
                    },
                    cx,
                );
                m.ops.finish(id.unwrap());
            };
            main.offer_deeds(0, &asks, true, cx);
            main.offer_deeds(0, &asks, false, cx);
            assert_eq!(buttons(main, cx), 2, "each on its newest line alone");
            main.stopped("merge stopped", Resume::Merge { repo: 0, pr: 1 });
            main.fail("something else failed");
            begin(main, 0, OpKind::Host(3), cx);
            begin(main, 1, OpKind::Act, cx);
            assert_eq!(buttons(main, cx), 3);
            begin(main, 0, OpKind::Act, cx);
            assert_eq!(buttons(main, cx), 2, "branches moved: what stopped is old");
            main.offer_deeds(0, &asks[..1], false, cx);
            assert_eq!(buttons(main, cx), 1, "one is answered");
        });
    }

    /// A button of a toast that goes is pressed once: the keyboard is the window's before it is gone.
    #[gpui::test]
    fn the_keyboard_is_out_of_a_toast_that_goes(cx: &mut gpui::TestAppContext) {
        cx.update(crate::field::init);
        let (main, cx): (_, &mut gpui::VisualTestContext) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        main.update_in(cx, |m, window, cx| {
            m.settings = None;
            m.home.boot = None;
            window.activate_window();
            window.focus(&m.focus, cx);
            m.notice_with(Tone::Success, "Renamed a to b", None);
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        // Its one button is the last thing in the window.
        cx.simulate_keystrokes("shift-tab enter");
        crate::held::tests::up(cx, "enter");
        cx.run_until_parked();
        main.update_in(cx, |m, window, _| {
            assert!(m.notices.toasts.is_empty(), "it was put away");
            assert!(m.focus.is_focused(window), "it still fades, and the keys are the window's");
        });
    }
}
