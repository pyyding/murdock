use super::{
    Load, Main,
    composer::{Composer, ComposerKind},
    menu::MenuAct,
    ops::Review,
    runner::{OpKind, OpSpec},
    tabs::DetailKey,
    toasts::ToastAct,
};
use crate::change::{Change, anchor_at};
use crate::field::TextField;
use crate::off::Off;
use crate::rule::{Parts, Ruled as _, Side};
use crate::theme::{Theme, mono};
use crate::typo::{Role, Size, Typeset};
use crate::ui::{Button, DialogWidth, Modal, Tone, button, dialog, modal};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FocusHandle, FontWeight, KeyDownEvent, SharedString,
    Stateful, Task, Window, div, px,
};
use murdock_core::forge::{Capabilities, Comment, Moved, PrState, Verdict};
use murdock_core::review::kept_files::{PictureStayed, stayed_for};
use murdock_core::session::{Answer, LinesChanged, PartSent, Shown, pushed_since};
use murdock_core::text::plural;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

const SUBMIT: &str = "review-submit";

pub(super) const SETTLED: Duration = Duration::from_millis(400);

pub(super) struct Sheet {
    pub(super) key: DetailKey,
    repo: usize,
    pub(super) summary: Composer,
    pub(super) edit: Option<Composer>,
    choice: Choice,
    /// New commits or another base stopped it, and nothing was chosen since.
    moved: Option<Moved>,
    told: Option<Told>,
    owed: bool,
    verdicts: FocusHandle,
    go: FocusHandle,
    saving: Option<Task<()>>,
}

/// What a review says of the change as somebody read it.
#[derive(Clone, Default)]
pub(super) struct Choice {
    verdict: Option<Verdict>,
    /// A push cleared the verdict: none is chosen, and to only comment has to be chosen as well.
    again: bool,
    read: Option<String>,
    had: HashSet<String>,
}

impl Choice {
    fn of(verdict: Option<Verdict>, c: &Change) -> Self {
        let read = c.pr.as_ref().and_then(|p| p.source_commit.clone());
        Self { verdict, again: false, read, had: c.shas() }
    }
}

/// An Approve or a request for changes that was refused, as there are commits its page had not shown. The page is
/// being read again, and says so then.
pub(super) struct Refused {
    pub(super) key: DetailKey,
    action: Review,
}

#[derive(Clone, Default)]
pub(in crate::app) struct Told {
    pub says: SharedString,
    pub detail: Option<SharedString>,
    pub open: bool,
    pub stayed: bool,
}

impl Told {
    pub(in crate::app) fn new(says: impl Into<SharedString>, e: &anyhow::Error) -> Self {
        Told { says: says.into(), detail: Some(format!("{e:#}").into()), open: false, stayed: false }
    }

    pub(in crate::app) fn plain(says: &'static str) -> Self {
        Told { says: says.into(), ..Default::default() }
    }

    pub(in crate::app) fn draw(
        &self,
        t: &Theme,
        code: bool,
        toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        let says =
            div().typeset(t, Role::Small).text_color(t.error).child(crate::select::read(self.says.clone()));
        let more = self.detail.as_ref().map(|_| {
            let b = button("told-detail", if self.open { "Hide details" } else { "Details" }).small();
            b.when(code, |b| b.on_code()).on_click(toggle)
        });
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().flex().items_center().gap_2().child(says).children(more))
            .children(
                self.detail
                    .clone()
                    .filter(|_| self.open)
                    .map(|d| div().typeset(t, Role::Meta).child(crate::select::read(d))),
            )
    }
}

#[derive(Clone)]
pub(in crate::app) struct Item {
    pub id: u64,
    pub body: String,
    pub at: SharedString,
    pub reply: Option<SharedString>,
    pub lost: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Act {
    Close,
    Send,
    Pick(Option<Verdict>),
    Goto(u64),
    Edit(u64),
    Save,
    Cancel,
    Discard(u64),
    Lines(u64),
    Drafts,
    Detail,
}

#[derive(Clone)]
pub(super) struct Choosing {
    pub(super) key: DetailKey,
    pub(super) id: u64,
    pub(super) body: String,
}

pub(in crate::app) type Press = Rc<dyn Fn(Act, &mut Window, &mut App)>;

pub(in crate::app) struct View {
    pub items: Vec<Item>,
    pub edit: Option<(u64, AnyElement)>,
    pub summary: AnyElement,
    pub has_summary: bool,
    pub verdict: Option<Verdict>,
    /// No verdict is chosen, not even to only comment.
    pub again: bool,
    pub offered: Vec<Option<Verdict>>,
    pub drafts: usize,
    pub sending: bool,
    pub told: Option<Told>,
    pub owed: bool,
    pub denied: Option<String>,
    pub focus: Option<(FocusHandle, FocusHandle)>,
}

/// Why a review stopped, what of it went, and what to do now.
fn stopped_by(by: Moved, pushed: &str, went: &str, again: bool) -> String {
    let what = match by {
        Moved::Commits => pushed,
        Moved::Base => "It goes to another base now",
        Moved::Closed => return format!("It is not open any more. {went}"),
    };
    let next = if again { "Choose your verdict again." } else { "Check your review." };
    format!("{what}. {went} {next}")
}

fn comments(n: usize) -> String {
    format!("{n} comment{}", plural(n))
}

pub(in crate::app) fn verb(verdict: Option<Verdict>, n: usize, summary: bool) -> String {
    let what = match (n, summary) {
        (0, false) => None,
        (0, true) => Some("send summary".to_string()),
        (n, false) => Some(format!("send {}", comments(n))),
        (n, true) => Some(format!("send summary + {}", comments(n))),
    };
    match (verdict, what) {
        (None, None) => "Send".into(),
        (None, Some(what)) => what.replacen('s', "S", 1),
        (Some(v), None) => name(Some(v)).into(),
        (Some(v), Some(what)) => format!("{} and {what}", name(Some(v))),
    }
}

pub(in crate::app) fn stops(v: &View) -> Option<String> {
    let said = !v.items.is_empty() || v.has_summary;
    if v.edit.is_some() {
        return Some("Save or cancel the comment you are editing.".into());
    }
    if v.items.iter().any(|i| i.lost) {
        return Some("Choose the lines again, or discard the comment.".into());
    }
    if v.again {
        return Some("Choose a verdict.".into());
    }
    match v.verdict {
        None if !said => Some("Write a summary or a comment.".into()),
        Some(Verdict::RequestChanges) if !said && !v.owed => Some("Add a summary or comment.".into()),
        _ => v.denied.clone(),
    }
}

fn name(v: Option<Verdict>) -> &'static str {
    match v {
        None => "Comment",
        Some(Verdict::Approve) => "Approve",
        Some(Verdict::RequestChanges) => "Request changes",
    }
}

fn heading(t: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .type_size(Size::Small)
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.text)
        .child(crate::select::label(text))
}

fn item(t: &Theme, i: &Item, first: bool, edit: Option<AnyElement>, frozen: bool, press: &Press) -> Div {
    let on = |act: Act| {
        let press = press.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| press(act, window, cx)
    };
    let id = i.id as usize;
    let editing = edit.is_some();
    let head = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .id(("held-at", id))
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .typeset(t, Role::Meta)
                .font_family(mono())
                .text_color(t.text)
                .cursor_pointer()
                .hover(|s| s.underline())
                .on_click(on(Act::Goto(i.id)))
                .child(crate::select::read(i.at.clone()).pressed().apart()),
        )
        .children(i.reply.clone().map(|to| {
            div().flex_none().typeset(t, Role::Meta).child(crate::select::label(format!("Reply to {to}")))
        }))
        .child(div().flex_1())
        .when(!frozen && !editing, |d| {
            d.when(i.lost, |d| {
                d.child(button(("held-lines", id), "Choose lines").small().on_click(on(Act::Lines(i.id))))
            })
            .when(!i.lost, |d| {
                d.child(button(("held-edit", id), "Edit").small().on_click(on(Act::Edit(i.id))))
            })
            .child(button(("held-discard", id), "Discard").small().on_click(on(Act::Discard(i.id))))
        });
    let body = match edit {
        Some(field) => div().flex().flex_col().gap_2().child(field).child(
            div()
                .flex()
                .gap_2()
                .child(div().flex_1())
                .child(button("held-cancel", "Cancel").small().on_click(on(Act::Cancel)))
                .child(button("held-save", "Save").small().outlined().sends().on_click(on(Act::Save))),
        ),
        None => div().typeset(t, Role::Body).children(
            i.body
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| crate::select::read_prose(crate::inline::parse(l))),
        ),
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .when(!first, |d| d.pt_3().rule(Side::Top, Parts::InCard, t.border_variant))
        .child(head)
        .child(body)
        .when(i.lost, |d| {
            d.child(
                div()
                    .typeset(t, Role::Meta)
                    .text_color(t.warning)
                    .child(crate::select::read("This line changed.")),
            )
        })
}

pub(in crate::app) fn card(t: &Theme, mut v: View, press: &Press) -> Div {
    let on = |act: Act| {
        let press = press.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| press(act, window, cx)
    };
    let stops = stops(&v);
    let n = v.items.len();
    let mut edit = v.edit.take();
    let editing = edit.is_some();
    let held = (n > 0).then(|| {
        div().flex().flex_col().gap_3().pb_1().children(v.items.iter().enumerate().map(|(ix, i)| {
            let field = edit.take_if(|(id, _)| *id == i.id).map(|(_, f)| f);
            item(t, i, ix == 0, field, v.sending, press)
        }))
    });
    let says = v.has_summary || !v.sending;
    let summary = div().flex().flex_col().gap_2().child(heading(t, "Summary")).child(v.summary);
    let radio = |ix: usize, choice: Option<Verdict>| {
        let on_it = !v.again && v.verdict == choice;
        div()
            .id(("verdict", ix))
            .on_mouse_down(gpui::MouseButton::Left, crate::select::keep_off)
            .flex()
            .items_center()
            .gap_2()
            .h(px(28.)) // grid: a control's height
            .px_2()
            .rounded_md()
            .typeset(t, Role::Small)
            .text_color(t.text)
            .when(on_it, |d| d.bg(t.ghost_selected))
            .when(!v.sending, |d| {
                d.cursor_pointer().hover(|s| s.bg(t.ghost_hover)).on_click(on(Act::Pick(choice)))
            })
            .child(
                div()
                    .flex_none()
                    .size(px(12.)) // glyph: a radio's ring
                    .rounded_full()
                    .border_1()
                    .border_color(if on_it { t.accent } else { t.text_muted })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(on_it, |d| d.child(crate::ui::dot(t.accent))),
            )
            .child(name(choice))
    };
    let picks = div().flex().flex_col().children(v.offered.iter().enumerate().map(|(ix, c)| radio(ix, *c)));
    let picks = match &v.focus {
        Some((verdicts, _)) => {
            let (offered, now, press) = (v.offered.clone(), v.verdict, press.clone());
            let again = v.again;
            picks
                .track_focus(verdicts)
                .rounded_md()
                .border_1()
                .border_color(gpui::transparent_black())
                .focus(|s| s.border_color(t.border_focused))
                .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                    let by = match ev.keystroke.key.as_str() {
                        "down" | "right" => 1,
                        "up" | "left" => offered.len() - 1,
                        _ => return,
                    };
                    cx.stop_propagation();
                    let at = offered.iter().position(|o| *o == now).unwrap_or(0);
                    let to = match again {
                        true => (by - 1) % offered.len(),
                        false => (at + by) % offered.len(),
                    };
                    press(Act::Pick(offered[to]), window, cx);
                })
        }
        None => picks,
    };
    let verdicts = div().flex().flex_col().gap_1().child(heading(t, "Verdict")).child(picks);
    let label = if v.sending { "Sending review…".into() } else { verb(v.verdict, n, v.has_summary) };
    let go = button("review-go", label)
        .primary()
        // Over a comment that is being changed the key is its Save's.
        .when(!editing, |b| b.sends())
        .pressed(v.sending)
        .disabled(stops.is_some())
        .on_click(on(Act::Send))
        .map(|b| match &v.focus {
            Some((_, go)) => b.focus(go),
            None => b,
        });
    let told = v.told.as_ref().map(|told| told.draw(t, false, on(Act::Detail)));
    let drafts = (v.drafts > 0).then(|| {
        let says = match v.drafts {
            1 => "1 draft won’t be sent.".to_string(),
            n => format!("{n} drafts won’t be sent."),
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().typeset(t, Role::SmallMuted).child(crate::select::read(says)))
            .child(button("review-drafts", "View drafts").small().on_click(on(Act::Drafts)))
    });
    dialog("review", DialogWidth::Medium)
        .title("Submit review")
        .when(n > 0, |d| {
            d.about(div().child(crate::select::label(format!("{n} pending comment{}", plural(n)))))
        })
        .children(held)
        .children(drafts)
        .children(says.then_some(summary))
        .child(verdicts)
        .children(told)
        .lead(button("review-close", "Close").on_click(on(Act::Close)))
        .leads(
            stops
                .filter(|_| !v.sending && (n > 0 || v.again || v.verdict.is_some()))
                .map(|why| div().typeset(t, Role::Meta).child(crate::select::read(why))),
        )
        .action(go)
        .draw(t)
}

fn items(c: &Change) -> Vec<Item> {
    let Some(s) = c.source.as_ref() else { return Vec::new() };
    let file = |p: &str| c.file_list.iter().position(|f| f.path.as_ref() == p).unwrap_or(usize::MAX);
    let line = |x: &Comment| x.inline.as_ref().and_then(|a| a.to.or(a.from));
    let mut held: Vec<&Comment> = s.comments.iter().filter(|x| x.pending).collect();
    held.sort_by_key(|x| (x.inline.as_ref().map(|a| file(&a.path)), line(x)));
    held.into_iter()
        .map(|x| {
            let parent = x.parent.and_then(|p| s.comments.iter().find(|y| y.id == p));
            let anchor = x.inline.as_ref().or(parent.and_then(|p| p.inline.as_ref()));
            Item {
                id: x.id,
                body: x.body.clone(),
                at: anchor.map_or_else(|| "On the change".into(), anchor_at),
                reply: parent.map(|p| p.author.clone().into()),
                lost: x.parent.is_none() && x.inline.is_some() && line(x).is_none(),
            }
        })
        .collect()
}

/// What a person may say of a pull request on this host.
fn verdicts(own: bool, caps: &Capabilities) -> impl Iterator<Item = Verdict> + use<> {
    let approve = (!own || caps.authors_approve).then_some(Verdict::Approve);
    let changes = (!own && caps.request_changes).then_some(Verdict::RequestChanges);
    approve.into_iter().chain(changes)
}

impl Change {
    pub(super) fn review_summary(&self) -> bool {
        self.source.as_ref().is_some_and(|s| !s.summary.trim().is_empty())
    }
}

impl Main {
    pub(super) fn review_out(&self, key: &DetailKey) -> Option<(&[Item], Option<Verdict>)> {
        let &DetailKey::Pr { repo, id } = key else { return None };
        let its = |s: &OpSpec| s.flow == SUBMIT && s.repo == repo && s.kind == OpKind::Host(id);
        let (_, items, verdict) = self.reviews_out.iter().find(|(out, ..)| out == key)?;
        (self.ops.any_of(its) || self.running.waiting().any(its)).then_some((items.as_slice(), *verdict))
    }

    pub(super) fn review_up(&self) -> bool {
        self.sheet.as_ref().is_some_and(|s| Some(&s.key) == self.reading.detail_key.as_ref())
    }

    pub(super) fn in_sheet(&self, field: &Entity<TextField>) -> bool {
        self.sheet
            .as_ref()
            .is_some_and(|s| &s.summary.input == field || s.edit.as_ref().is_some_and(|e| &e.input == field))
    }

    fn review_waits(&self, c: &Change, cx: &App) -> bool {
        self.held_back(c) > 0 || c.review_summary() || self.drafts_waiting(c, cx) > 0
    }

    pub(super) fn held_back(&self, c: &Change) -> usize {
        c.source.as_ref().map_or(0, |s| s.comments.iter().filter(|c| c.pending).count())
    }

    pub(super) fn approve_or_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(repo), Some(Load::Ready(c))) = (self.reading.detail_repo(), self.reading.detail()) else {
            return;
        };
        let Some(id) = c.pr.as_ref().map(|p| p.id) else { return };
        match self.review_waits(c, cx) {
            true => self.open_review(Some(Verdict::Approve), window, cx),
            false => self.review(repo, id, Review::Approve, cx),
        }
    }

    pub(super) fn open_review(
        &mut self,
        verdict: Option<Verdict>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(repo), Some(key), Some(Load::Ready(c))) =
            (self.reading.detail_repo(), self.reading.detail_key.clone(), self.reading.detail())
        else {
            return;
        };
        let Some(pr) = c.pr.as_ref().filter(|p| p.state == PrState::Open) else { return };
        let id = pr.id;
        let written = c.source.as_ref().map(|s| s.summary.clone()).unwrap_or_default();
        let out = self.review_out(&key).map(|(_, verdict)| verdict);
        // One chosen before the lines of a comment were looked for is still chosen.
        let kept = self.chosen.take().filter(|(of, _)| verdict.is_none() && of == &key).map(|(_, kept)| kept);
        let choice = kept.unwrap_or_else(|| Choice::of(out.unwrap_or(verdict), c));
        self.ensure_members(repo, cx);
        let written = self.read_names(&written);
        let Some(summary) =
            self.new_composer(&written, ComposerKind::Summary, "Write a summary…", |f| f, window, cx)
        else {
            return;
        };
        let stop = || cx.focus_handle().tab_stop(true);
        let (verdicts, go) = (stop(), stop());
        tracing::info!(target: "murdock::ui", "review sheet #{id}");
        self.sheet.open(Sheet {
            key,
            repo,
            summary,
            edit: None,
            choice,
            moved: None,
            told: None,
            owed: false,
            verdicts,
            go,
            saving: None,
        });
        crate::frames::notify(cx);
    }

    pub(super) fn drop_sheet(&mut self, cx: &mut Context<Self>) -> bool {
        self.keep_summary(Duration::ZERO, cx);
        if let Some(saving) = self.sheet.as_mut().and_then(|sheet| sheet.saving.take()) {
            saving.detach();
        }
        self.sheet.shut().is_some()
    }

    pub(super) fn close_review(&mut self, cx: &mut Context<Self>) {
        self.drop_sheet(cx);
        crate::frames::notify(cx);
    }

    pub(super) fn escape_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.sheet.as_ref().is_some_and(|s| s.edit.is_some()) {
            true => self.review_act(Act::Cancel, window, cx),
            false => self.close_review(cx),
        }
    }

    pub(super) fn keep_summary(&mut self, after: Duration, cx: &mut Context<Self>) {
        if !self.review_up() {
            return;
        }
        let Some((lib, scope, _)) = self.pending_batch() else { return };
        if self.reading.detail_key.as_ref().is_some_and(|key| self.review_out(key).is_some()) {
            return;
        }
        let Some(sheet) = self.sheet.as_mut() else { return };
        let text = sheet.summary.to_send(cx);
        if let Some((c, _)) = self.reading.front_mut()
            && let Some(source) = c.source.as_mut()
        {
            if source.summary == text {
                return;
            }
            source.summary = text.clone();
        }
        let wait = cx.background_executor().timer(after);
        let keep = move || {
            let kept = lib.edit(&scope, |b| {
                b.summary = text;
                Ok(())
            });
            if let Err(e) = kept {
                tracing::warn!(target: "murdock::ui", "the summary was not kept: {e:#}");
            }
        };
        sheet.saving = Some(cx.spawn(async move |_, cx| {
            wait.await;
            cx.background_executor().off(keep).await;
        }));
    }

    pub(super) fn review_act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let body = |id: u64| {
            let all = &c.source.as_ref()?.comments;
            all.iter().find(|x| x.id == id).map(|x| (x.body.clone(), x.inline.clone()))
        };
        match act {
            Act::Close => self.close_review(cx),
            Act::Send => self.send_review(window, cx),
            Act::Pick(verdict) => {
                let now = Choice::of(verdict, c);
                if let Some(s) = self.sheet.as_mut() {
                    let anew = std::mem::take(&mut s.choice.again) | s.moved.take().is_some();
                    s.choice = if anew { now } else { Choice { verdict, ..std::mem::take(&mut s.choice) } };
                    s.told = None;
                }
            }
            Act::Goto(id) => {
                self.close_review(cx);
                self.open_thread(id, cx);
            }
            Act::Edit(id) => {
                let Some((was, _)) = body(id) else { return };
                let kind = ComposerKind::PendingEdit { id, body: was.clone() };
                let text = self.read_names(&was);
                let Some(edit) = self.new_composer(&text, kind, "Write a comment…", |f| f, window, cx)
                else {
                    return;
                };
                window.focus(&edit.input.read(cx).focus_handle.clone(), cx);
                if let Some(s) = self.sheet.as_mut() {
                    s.edit = Some(edit);
                }
            }
            Act::Save => {
                let Some(edit) = self.sheet.as_mut().and_then(|s| s.edit.take()) else { return };
                self.focus_summary(window, cx);
                let kind = edit.kind.clone();
                if let ComposerKind::PendingEdit { id, body: was } = kind {
                    let body = edit.to_send(cx);
                    self.rewrite_pending(id, was, body, Some(edit), window, cx);
                }
            }
            Act::Cancel => {
                if let Some(s) = self.sheet.as_mut() {
                    s.edit = None;
                }
                self.focus_summary(window, cx);
            }
            Act::Discard(id) => {
                let Some((was, _)) = body(id) else { return };
                self.discard_pending(id, was, window, cx);
            }
            Act::Lines(id) => {
                let Some((was, anchor)) = body(id) else { return };
                let Some(key) = self.reading.detail_key.clone() else { return };
                self.chosen = self.sheet.as_ref().map(|s| (key.clone(), s.choice.clone()));
                self.close_review(cx);
                self.choosing = Some(Choosing { key, id, body: was });
                if let Some(a) = anchor {
                    // Also where the file is gone: a line of another one can be chosen.
                    self.reading.show_code();
                    self.open_path(a.path, None, cx);
                }
            }
            Act::Drafts => {
                self.close_review(cx);
                self.show_drafts(window, cx);
            }
            Act::Detail => {
                if let Some(told) = self.sheet.as_mut().and_then(|s| s.told.as_mut()) {
                    told.open = !told.open;
                }
            }
        }
        crate::frames::notify(cx);
    }

    /// The lines are looked for no longer, and what was chosen in the review goes with that.
    pub(super) fn drop_choosing(&mut self, left: impl Fn(&Self, &Choosing) -> bool) {
        if self.choosing.as_ref().is_some_and(|c| left(self, c)) {
            (self.choosing, self.chosen) = (None, None);
        }
    }

    pub(super) fn stop_choosing(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.choosing.take().is_none() {
            return false;
        }
        self.open_review(None, window, cx);
        true
    }

    pub(super) fn choosing_strip(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let c = self.choosing.as_ref().filter(|c| self.reading.detail_key.as_ref() == Some(&c.key))?;
        let says = crate::change::first_line(&self.read_names(&c.body));
        Some(
            div()
                .id("choosing-lines")
                .occlude()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .w_full()
                .px_3()
                .py_1()
                .mb_2()
                .bg(t.surface)
                .rounded_lg()
                .border_1()
                .border_color(t.border)
                .typeset(t, Role::Small)
                .text_color(t.text)
                .child(div().flex_shrink_0().child(crate::select::label("Choose lines for")))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_weight(FontWeight::MEDIUM)
                        .child(crate::select::read(format!("“{says}”"))),
                )
                .child(button("choosing-cancel", "Cancel").small().shortcut("back").on_click(cx.listener(
                    |this, _: &ClickEvent, window, cx| {
                        this.stop_choosing(window, cx);
                        crate::frames::notify(cx);
                    },
                ))),
        )
    }

    fn focus_summary(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = self.sheet.as_ref() {
            window.focus(&s.summary.input.read(cx).focus_handle.clone(), cx);
        }
    }

    fn send_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((lib, scope, id)) = self.pending_batch() else { return };
        let (Some(session), Some(Load::Ready(c))) = (self.detail_session(), self.reading.detail()) else {
            return;
        };
        let head = c.pr.as_ref().and_then(|p| p.source_commit.clone());
        let shown = items(c);
        let held_texts: Vec<String> =
            c.source.iter().flat_map(|s| &s.comments).filter(|x| x.pending).map(|x| x.body.clone()).collect();
        let Some(view) = self.review_view(cx) else { return };
        if stops(&view).is_some() || view.sending {
            return;
        }
        let Some(sheet) = self.sheet.as_mut() else { return };
        if sheet.choice.verdict.is_some() && sheet.choice.read != head {
            sheet.told = Some(Told { says: "Nothing was sent.".into(), ..Default::default() });
            return self.review_moved(Moved::Commits, cx);
        }
        let (key, repo, verdict) = (sheet.key.clone(), sheet.repo, sheet.choice.verdict);
        sheet.saving = None;
        sheet.told = None;
        let words = sheet.summary.to_send(cx);
        let answer = Answer {
            held: Some(Shown::of(&held_texts)),
            words: Some(words.clone()).filter(|w| !w.is_empty()),
            verdict,
            read: sheet.choice.read.clone(),
        };
        let spec = OpSpec::on_pr(repo, id, SUBMIT, "sending review");
        self.reviews_out.retain(|(out, ..)| out != &key);
        self.reviews_out.push((key.clone(), shown, verdict));
        crate::frames::notify(cx);
        let (held, from) = (lib.clone(), session.clone());
        self.run_op_in(
            spec,
            move || {
                held.edit(&scope, |b| {
                    b.summary = words;
                    Ok(())
                })?;
                let sent = session.send_review(id, &answer);
                Ok((sent, held.load(&scope)?.unwrap_or_default()))
            },
            move |this, result, window, cx| {
                let (sent, left) = match result {
                    Ok((sent, left)) => (sent, Some(left)),
                    Err(e) => (Err(e), None),
                };
                if !this.still(&key, &from) {
                    return match sent {
                        Ok(_) => this.answer("Review sent."),
                        Err(e) => this.fail_with("sending the review", &e),
                    };
                }
                if let Some(left) = left {
                    let summary = left.summary.clone();
                    this.lay_pending(&from, &key, left, cx);
                    // Sent, the sheet goes with what was written on it.
                    let empties = sent.is_err() && summary.trim().is_empty();
                    if let Some(s) = this.sheet.as_mut().filter(|s| s.key == key && empties) {
                        s.summary.input.update(cx, |f, cx| f.set_text("", cx));
                        s.summary.blank = true;
                    }
                }
                this.reread_comments_of(&key, cx);
                this.reviews_out.retain(|(out, ..)| out != &key);
                let up = this.sheet.as_ref().is_some_and(|s| s.key == key);
                match sent {
                    Ok(_) => {
                        if up {
                            this.sheet.shut();
                        }
                        if let Some(v) = verdict {
                            this.show_verdict(repo, id, v);
                            this.after_write(repo, true, cx);
                        }
                        this.answer("Review sent.");
                    }
                    Err(e) => this.review_stopped(&key, (up, verdict), &e, window, cx),
                }
                crate::frames::notify(cx);
            },
            window,
            cx,
        );
    }

    fn review_moved(&mut self, by: Moved, cx: &mut Context<Self>) {
        let Some(s) = self.sheet.as_mut() else { return };
        s.moved = Some(by);
        if by == Moved::Closed {
            return crate::frames::notify(cx);
        }
        s.choice.again |= s.choice.verdict.take().is_some();
        let had = std::sync::Arc::new(s.choice.had.clone());
        if let Some((c, _)) = self.reading.front_mut() {
            c.had = Some(had);
        }
        crate::frames::notify(cx);
    }

    /// `action` was refused over commits the page of #`id` does not show: it is read again, once, and marks them.
    pub(super) fn verdict_refused(
        &mut self,
        (repo, id): (usize, u64),
        (action, by): (Review, Moved),
        had: HashSet<String>,
        cx: &mut Context<Self>,
    ) {
        let key = DetailKey::Pr { repo, id };
        if self.reading.detail_key.as_ref() == Some(&key)
            && let Some((c, _)) = self.reading.front_mut()
        {
            c.had = Some(std::sync::Arc::new(had));
            self.reading.refused = Some(Refused { key, action });
            return self.reload_detail(cx);
        }
        self.warn(format!("{}: {by}", action.refused(id)), None);
    }

    /// Says that a verdict was refused once its page is read again, or could not be, or was left.
    pub(super) fn say_refused(&mut self) {
        let Some(Refused { key: DetailKey::Pr { id, .. }, action }) = self.reading.refused.take() else {
            return;
        };
        let what = match self.reading.detail() {
            Some(Load::Ready(Change { pr: Some(pr), commits, had: Some(had), .. })) if pr.id == id => {
                match pr.state {
                    PrState::Open => {
                        let new = commits.iter().any(|r| !r.unpushed && !had.contains(&r.commit.sha));
                        let what = pushed_since(had, commits, pr.source_commit.as_deref());
                        if new { format!("{what}, marked under Commits") } else { what }
                    }
                    _ => "it is not open any more".into(),
                }
            }
            _ => "there are new commits you have not read".into(),
        };
        self.warn(format!("{}: {what}", action.refused(id)), None);
    }

    /// I gave my verdict on what the page of #`id` shows: nothing on it is new to me.
    pub(super) fn all_read(&mut self, repo: usize, id: u64) {
        if self.reading.detail_key == Some(DetailKey::Pr { repo, id })
            && let Some((c, _)) = self.reading.front_mut()
        {
            c.had = None;
        }
    }

    fn review_stopped(
        &mut self,
        key: &DetailKey,
        (up, verdict): (bool, Option<Verdict>),
        e: &anyhow::Error,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let part = e.downcast_ref::<PartSent>();
        let moved = e.downcast_ref::<Moved>().copied().or_else(|| part.and_then(PartSent::moved));
        let lines = e.is::<LinesChanged>();
        let named = stayed_for(e).filter(|_| part.is_none());
        let says: SharedString = match part {
            _ if named.is_some() => named.unwrap_or_default().into(),
            Some(part) => part.says().into(),
            None if moved.is_some() => "Nothing was sent.".into(),
            None if lines => "Some lines have changed. Nothing was sent.".into(),
            None if e.is::<PictureStayed>() => "Couldn’t upload picture. Nothing was sent.".into(),
            None if self.reading.detail().is_some_and(
                |d| matches!(d, Load::Ready(c) if self.held_back(c) == 0 && !c.review_summary()),
            ) =>
            {
                "Verdict not sent.".into()
            }
            None => "Review not sent.".into(),
        };
        self.record(format!("sending the review: {e:#}").into(), true);
        if !up {
            let Some(by) = moved else {
                return self.warn(says, Some(ToastAct::Review { key: key.clone(), verdict }));
            };
            // Where it is not open there is no review to go back to.
            let act = (by != Moved::Closed).then(|| ToastAct::Review { key: key.clone(), verdict: None });
            let again = verdict.is_some() && act.is_some();
            if again {
                self.chosen = Some((key.clone(), Choice { again, ..Default::default() }));
            }
            self.warn(stopped_by(by, "New commits were pushed", &says, again), act);
            return;
        }
        let why = part.map_or_else(|| format!("{e:#}"), |p| p.why());
        let Some(s) = self.sheet.as_mut() else { return };
        let owed = s.owed;
        window.focus(&s.go.clone(), cx);
        let owed = part.is_some_and(|p| p.verdict_left.is_some() && p.left == 0 && !p.summary_left)
            || (part.is_none() && owed);
        s.owed = owed;
        let detail = (!lines && moved.is_none()).then(|| why.into());
        s.told = Some(Told { says, detail, ..Default::default() });
        if let Some(by) = moved {
            self.review_moved(by, cx);
        }
        if moved.is_some() || lines {
            self.reload_detail(cx);
        }
    }

    fn review_view(&self, cx: &mut Context<Self>) -> Option<View> {
        let sheet = self.sheet.drawn()?;
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        if self.reading.detail_key.as_ref() != Some(&sheet.key) {
            return None;
        }
        let pr = c.pr.as_ref()?;
        let caps = self.detail_session()?.forge.capabilities();
        let own = pr.author_is_me;
        let offered = std::iter::once(None).chain(verdicts(own, &caps).map(Some)).collect();
        let out = self.review_out(&sheet.key).map(|(items, _)| items);
        let members = self.members_of(sheet.repo);
        let now = || {
            let mut items = out.map_or_else(|| items(c), <[Item]>::to_vec);
            for i in &mut items {
                i.body = murdock_core::forge::with_names(&i.body, members);
            }
            Some((items, out.is_some()))
        };
        let shown = self.sheet_drawn.shows(self.sheet.is_some(), now)?;
        let (items, sending) = (shown.0.clone(), shown.1);
        use murdock_core::forge::access::Action;
        let mut told = sheet.told.clone();
        if let (Some(by), Some(told)) = (sheet.moved, &mut told) {
            let pushed = pushed_since(&sheet.choice.had, &c.commits, pr.source_commit.as_deref());
            told.says = stopped_by(by, &pushed, &told.says, sheet.choice.again).into();
        }
        let action = match sheet.choice.verdict {
            None => Action::Comment,
            Some(Verdict::Approve) => Action::Approve,
            Some(Verdict::RequestChanges) => Action::RequestChanges,
        };
        Some(View {
            items,
            edit: sheet.edit.as_ref().and_then(|e| match e.kind {
                ComposerKind::PendingEdit { id, .. } => Some((id, gpui::Empty.into_any_element())),
                _ => None,
            }),
            summary: gpui::Empty.into_any_element(),
            has_summary: !sheet.summary.blank,
            verdict: sheet.choice.verdict,
            again: sheet.choice.again,
            offered,
            drafts: self.drafts_waiting(c, cx),
            sending,
            owed: sheet.owed,
            told,
            denied: self.repos.denied(sheet.repo, action).map(|w| w.to_string()),
            focus: Some((sheet.verdicts.clone(), sheet.go.clone())),
        })
    }

    pub(super) fn review_modal(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Modal> {
        let mut view = self.review_view(cx)?;
        let sheet = self.sheet.drawn()?;
        let field = |c: &Composer, pasted: Option<Div>, cx: &mut Context<Self>| {
            let words = self.with_mentions(c, t, cx);
            let column = self.takes_pasted(div().flex().flex_col(), &c.input, t, cx);
            column.child(words).children(pasted.map(|row| row.pt_2())).into_any_element()
        };
        view.summary = match view.sending {
            true => {
                div().typeset(t, Role::Body).child(sheet.summary.input.read(cx).text(cx)).into_any_element()
            }
            false => {
                let c = &sheet.summary;
                field(c, self.pasted_row(c, t, false, cx), cx)
            }
        };
        if let (Some(edit), Some((_, slot))) = (&sheet.edit, &mut view.edit) {
            let told = edit.told.as_ref().map(|told| {
                told.draw(
                    t,
                    false,
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        let edit = this.sheet.as_mut().and_then(|s| s.edit.as_mut());
                        if let Some(told) = edit.and_then(|e| e.told.as_mut()) {
                            told.open = !told.open;
                        }
                        crate::frames::notify(cx);
                    }),
                )
            });
            let pasted = self.pasted_row(edit, t, false, cx);
            let written = field(edit, pasted, cx);
            *slot = div().flex().flex_col().gap_1().child(written).children(told).into_any_element();
        }
        let main = cx.entity().downgrade();
        let press: Press = Rc::new(move |act, window, cx| {
            main.update(cx, |this, cx| this.review_act(act, window, cx)).ok();
        });
        Some(modal(t, card(t, view, &press), crate::layer::DIALOG))
    }

    /// A verdict with words, whether or not anything is held back, for the page's menu. Each opens the sheet.
    pub(super) fn verdict_items(&self, d: &Change) -> Vec<(SharedString, MenuAct)> {
        let Some(pr) = d.pr.as_ref().filter(|p| p.state == PrState::Open) else {
            return Vec::new();
        };
        let caps = self.detail_session().map(|s| s.forge.capabilities()).unwrap_or_default();
        let item = |v| match v {
            Verdict::RequestChanges if pr.changes_requested_by_me() && !pr.waits_on_my_review() => None,
            Verdict::RequestChanges => Some(("Request changes…".into(), MenuAct::WriteReview(v))),
            Verdict::Approve if pr.approved_by_me() => None,
            Verdict::Approve => Some(("Approve with a summary…".into(), MenuAct::WriteReview(v))),
        };
        let back = |v| {
            let (repo, review) = (self.reading.detail_repo()?, Review::UnrequestChanges);
            let mine = v == Verdict::RequestChanges && pr.changes_requested_by_me();
            let act = MenuAct::Review { repo, id: pr.id, review };
            mine.then(|| ("Withdraw my request for changes".into(), act))
        };
        let own = pr.author_is_me;
        verdicts(own, &caps).filter_map(back).chain(verdicts(own, &caps).filter_map(item)).collect()
    }

    /// Only while something waits to be sent. A verdict with words and nothing held back is in the page's menu
    /// (`verdict_items`).
    pub(super) fn submit_review_button(&self, d: &Change, cx: &mut Context<Self>) -> Option<Button> {
        d.pr.as_ref().filter(|p| p.state == PrState::Open)?;
        let n = self.held_back(d);
        if n == 0 && !d.review_summary() {
            return None;
        }
        let label = if n > 0 { format!("Submit review · {n}") } else { "Submit review".into() };
        Some(
            button("submit-review", label)
                .room_for(["Submit review · 99"])
                .small()
                .outlined()
                .tone(Tone::Accent)
                .tooltip("What is held back, a summary and a verdict, sent together")
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_review(None, window, cx))),
        )
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    use crate::app::line_written_on::git;
    use crate::app::nobody_there::{Desk, desk};
    use crate::app::{MenuFor, Pane, detail::read::follows_writes::page_up, keyboard::tests::as_the_window};

    /// The button stands there only while something waits. What else its sheet does is in the page's menu. The
    /// threads' button is the code's alone, and their key steps through them on the page as well.
    #[test]
    fn a_review_is_offered_only_while_something_waits() {
        as_the_window(|cx| {
            let (main, cx, _, _, _dir) = page_up(cx);
            cx.update(|_, cx| {
                cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default())))
            });
            main.update_in(cx, |m, window, cx| {
                m.settings = None;
                window.focus(&m.focus.clone(), cx);
            });
            let shown = |cx: &mut gpui::VisualTestContext, pane| {
                main.update(cx, |m, cx| {
                    m.reading.set_pane(pane);
                    crate::frames::notify(cx);
                });
                cx.run_until_parked();
                ["button submit-review", "button threads"].map(|b| cx.debug_bounds(b).is_some())
            };
            let holds = |cx: &mut gpui::VisualTestContext, change: &dyn Fn(&mut Change)| {
                main.update(cx, |m, _| match m.reading.detail_mut() {
                    Some(Load::Ready(c)) => change(c),
                    _ => panic!("the page is read"),
                });
            };
            assert_eq!(shown(cx, Pane::Overview), [false, false], "nothing waits");
            assert_eq!(shown(cx, Pane::Files), [false, true], "nothing waits, over its code");

            assert_eq!(shown(cx, Pane::Overview), [false, false]);
            assert!(main.read_with(cx, |m, _| m.reading.thread_open.is_none()));
            cx.simulate_keystrokes("shift-n");
            cx.run_until_parked();
            assert!(main.read_with(cx, |m, _| m.reading.thread_open.is_some()), "the key goes to a thread");

            for (label, verdict) in
                [("Approve with a summary…", Verdict::Approve), ("Request changes…", Verdict::RequestChanges)]
            {
                main.update_in(cx, |m, window, cx| {
                    let items = m.menu_items(MenuFor::Change);
                    let item = items.into_iter().find(|(says, _)| says == label);
                    m.run_menu(item.unwrap_or_else(|| panic!("{label} is in the menu")).1, window, cx);
                    assert_eq!(m.sheet.as_ref().expect("the sheet").choice.verdict, Some(verdict));
                    m.drop_sheet(cx);
                });
            }

            holds(cx, &|c| c.source.as_mut().unwrap().comments[0].pending = true);
            assert_eq!(shown(cx, Pane::Overview), [true, false], "a comment waits");
            assert_eq!(shown(cx, Pane::Files), [true, true], "a comment waits, over its code");
            holds(cx, &|c| {
                let source = c.source.as_mut().unwrap();
                source.comments[0].pending = false;
                source.summary = "Nearly there.".into();
            });
            assert_eq!(shown(cx, Pane::Overview), [true, false], "a summary waits");

            holds(cx, &|c| c.pr.as_mut().unwrap().author_is_me = true);
            main.read_with(cx, |m, _| {
                let items: Vec<_> = m.menu_items(MenuFor::Change).into_iter().map(|(says, _)| says).collect();
                assert!(
                    !items.iter().any(|i| i.starts_with("Approve")),
                    "Bitbucket counts none of mine: {items:?}"
                );
                assert!(!items.iter().any(|i| i.starts_with("Request")), "nobody asks themselves: {items:?}");
            });
            let own = |authors_approve| {
                let caps = Capabilities { authors_approve, ..Capabilities::default() };
                verdicts(true, &caps).collect::<Vec<_>>()
            };
            assert_eq!((own(true), own(false)), (vec![Verdict::Approve], vec![]));

            // A tab with nothing in it is no filter.
            main.update(cx, |m, _| {
                use crate::app::filter::{Reach, View};
                (m.home.list_filter.view, m.home.list_filter.reach) = (View::Branches, Reach::All);
                m.home.list_filter.refine = Default::default();
                assert!(!m.nothing().2, "nothing to reset");
                m.home.list_filter.reach = Reach::Remote;
                assert!(m.nothing().2);
            });
        });
    }

    /// The page of a teammate's pull request, read from an origin its author pushes to.
    pub(in crate::app) fn theirs(cx: &mut gpui::TestAppContext) -> (Desk<'_>, tempfile::TempDir) {
        let mut desk = desk(cx);
        let origin = tempfile::tempdir().unwrap();
        git(origin.path(), &["init", "-q", "--bare", "-b", "main"], "");
        git(desk.dir.path(), &["remote", "add", "origin", &origin.path().display().to_string()], "");
        git(desk.dir.path(), &["push", "-q", "origin", "main", "work:feat"], "");
        desk.fake.moves_refs(origin.path());
        desk.fake.set_draft("feat", false);
        let id = desk.fake.pr("feat").id;
        push(&desk, origin.path(), "Carla Mendes", "one");
        desk.main.update(desk.cx, |m, cx| {
            m.reading.detail_key = Some(DetailKey::Pr { repo: 0, id });
            m.reload_detail(cx);
        });
        desk.settle();
        (desk, origin)
    }

    fn push(desk: &Desk, origin: &std::path::Path, who: &str, says: &str) {
        let (name, email) = (format!("user.name={who}"), "user.email=c@x");
        let words = ["commit-tree", "feat^{tree}", "-p", "feat", "-m", says];
        let new = git(origin, &[&["-c", &name, "-c", email][..], &words[..]].concat(), "");
        git(origin, &["update-ref", "refs/heads/feat", new.trim()], "");
        desk.fake.set_source_commit("feat", new.trim());
    }

    fn read_again_now(desk: &mut Desk) {
        let id = desk.fake.pr("feat").id;
        desk.main.update(desk.cx, |m, cx| {
            m.repos[0].session.forge.invalidate_pr(id);
            m.reload_detail(cx);
        });
        desk.settle();
    }

    fn sheet_says(desk: &mut Desk) -> (Option<Verdict>, bool, Option<String>, Option<String>) {
        desk.main.update(desk.cx, |m, cx| {
            let v = m.review_view(cx).expect("the sheet is up");
            (v.verdict, v.again, v.told.as_ref().map(|t| t.says.to_string()), stops(&v))
        })
    }

    /// A push takes the verdict that was chosen before it, says who pushed and that it is to be chosen again, and
    /// nothing goes before it is: `docs/ui-flow.md`, "Sending a review".
    #[gpui::test]
    fn a_push_clears_the_verdict_aloud_and_nothing_goes_until_one_is_chosen(cx: &mut gpui::TestAppContext) {
        for read_again in [false, true] {
            let (mut desk, origin) = theirs(cx);
            desk.main.update_in(desk.cx, |m, window, cx| {
                m.open_review(Some(Verdict::RequestChanges), window, cx);
                let summary = m.sheet.as_ref().unwrap().summary.input.clone();
                summary.update(cx, |f, cx| f.set_text("Not yet.", cx));
                m.sheet.as_mut().unwrap().summary.blank = false;
            });
            push(&desk, origin.path(), "Carla Mendes", "two");
            if read_again {
                read_again_now(&mut desk);
            }
            let send = |desk: &mut Desk| {
                desk.main.update_in(desk.cx, |m, window, cx| m.review_act(Act::Send, window, cx));
                desk.settle();
            };
            send(&mut desk);
            let says = "Carla Mendes pushed 1 new commit. Nothing was sent. Choose your verdict again.";
            let cleared = (None, true, Some(says.to_string()), Some("Choose a verdict.".to_string()));
            assert_eq!(sheet_says(&mut desk), cleared, "read again before: {read_again}");
            send(&mut desk);
            assert_eq!(sheet_says(&mut desk), cleared, "a second press sends nothing");
            assert!(desk.fake.writes().is_empty(), "{:?}", desk.fake.writes());

            desk.main.update_in(desk.cx, |m, window, cx| {
                m.review_act(Act::Pick(Some(Verdict::RequestChanges)), window, cx);
            });
            assert_eq!(sheet_says(&mut desk), (Some(Verdict::RequestChanges), false, None, None));
            let wrote = desk.main.read_with(desk.cx, |m, _| m.sheet.as_ref().unwrap().summary.input.clone());
            send(&mut desk);
            assert!(desk.main.read_with(desk.cx, |m, _| m.sheet.is_none()), "it went");
            assert_eq!(
                wrote.read_with(desk.cx, |f, cx| f.text(cx)),
                "Not yet.",
                "the sheet goes with its words"
            );
            assert!(desk.fake.pr("feat").changes_requested_by_me());
        }
    }

    /// The person went elsewhere while the review was sent: the toast says why it stopped and what went, and no verdict
    /// waits for commits nobody read. One that was merged is not told as a push.
    #[gpui::test]
    fn a_review_stopped_behind_the_page_is_told_whole(cx: &mut gpui::TestAppContext) {
        let (desk, _origin) = theirs(cx);
        let key = desk.main.read_with(desk.cx, |m, _| m.reading.detail_key.clone().unwrap());
        let mut stopped = |by: Moved| {
            desk.main.update_in(desk.cx, |m, window, cx| {
                m.chosen = None;
                m.sheet.shut();
                m.reading.detail_key = Some(DetailKey::Pr { repo: 0, id: 99 });
                m.review_stopped(&key, (false, Some(Verdict::Approve)), &by.into(), window, cx);
                let again = m.chosen.as_ref().map(|(of, c)| (of == &key, c.verdict, c.again));
                (m.history.activity.last().unwrap().text.to_string(), again)
            })
        };
        let again = Some((true, None, true));
        let says = "New commits were pushed. Nothing was sent. Choose your verdict again.";
        assert_eq!(stopped(Moved::Commits), (says.to_string(), again));
        let says = "It is not open any more. Nothing was sent.";
        assert_eq!(stopped(Moved::Closed), (says.to_string(), None));
        let part =
            stopped_by(Moved::Commits, "New commits were pushed", "2 comments sent. Verdict not sent.", true);
        assert_eq!(
            part,
            "New commits were pushed. 2 comments sent. Verdict not sent. Choose your verdict again."
        );
    }

    #[gpui::test]
    fn a_review_of_one_merged_meanwhile_says_so_and_asks_for_no_verdict(cx: &mut gpui::TestAppContext) {
        let (mut desk, _origin) = theirs(cx);
        desk.main.update_in(desk.cx, |m, window, cx| m.open_review(Some(Verdict::Approve), window, cx));
        desk.fake.set_state("feat", PrState::Merged);
        desk.main.update_in(desk.cx, |m, window, cx| m.review_act(Act::Send, window, cx));
        desk.settle();
        let says = "It is not open any more. Nothing was sent.".to_string();
        assert_eq!(sheet_says(&mut desk), (Some(Verdict::Approve), false, Some(says), None));
    }

    /// Whoever leaves the code gives up looking for the lines, and a later review starts with no verdict.
    #[gpui::test]
    fn leaving_the_lines_leaves_the_verdict(cx: &mut gpui::TestAppContext) {
        let (mut desk, _origin) = theirs(cx);
        let key = desk.main.read_with(desk.cx, |m, _| m.reading.detail_key.clone().unwrap());
        desk.main.update_in(desk.cx, |m, window, cx| {
            m.open_review(Some(Verdict::Approve), window, cx);
            m.chosen = m.sheet.as_ref().map(|s| (key.clone(), s.choice.clone()));
            m.close_review(cx);
            m.choosing = Some(Choosing { key, id: 1, body: "why?".into() });
            m.reading.show_pane(crate::app::Pane::Overview, cx);
            m.leave_picked();
            m.open_review(None, window, cx);
        });
        assert_eq!(sheet_says(&mut desk).0, None);
    }

    /// What was chosen before a comment looked for its lines is chosen after it, and for the commits read then.
    #[gpui::test]
    fn choosing_lines_keeps_the_verdict(cx: &mut gpui::TestAppContext) {
        let (mut desk, origin) = theirs(cx);
        let key = desk.main.read_with(desk.cx, |m, _| m.reading.detail_key.clone().unwrap());
        desk.main.update_in(desk.cx, |m, window, cx| {
            m.open_review(Some(Verdict::Approve), window, cx);
            m.chosen = m.sheet.as_ref().map(|s| (key.clone(), s.choice.clone()));
            m.close_review(cx);
            m.reading.show_code();
            m.choosing = Some(Choosing { key, id: 1, body: "why?".into() });
        });
        push(&desk, origin.path(), "Carla Mendes", "two");
        read_again_now(&mut desk);
        desk.main.update_in(desk.cx, |m, window, cx| {
            assert!(m.stop_choosing(window, cx));
            assert_eq!(m.sheet.as_ref().unwrap().choice.verdict, Some(Verdict::Approve));
            m.review_act(Act::Send, window, cx);
        });
        assert!(sheet_says(&mut desk).1, "it was for the commits before the push");
    }

    /// An Approve that new commits refuse reads the page again, once, marks them, and works when pressed again.
    #[gpui::test]
    fn a_refused_approve_shows_what_is_new_and_then_works(cx: &mut gpui::TestAppContext) {
        let (mut desk, origin) = theirs(cx);
        let id = desk.fake.pr("feat").id;
        push(&desk, origin.path(), "Carla Mendes", "two");
        let approve = |desk: &mut Desk| {
            desk.main.update(desk.cx, |m, cx| m.review(0, id, Review::Approve, cx));
            desk.settle();
        };
        let new = |desk: &mut Desk| {
            desk.main.read_with(desk.cx, |m, _| {
                let Some(Load::Ready(c)) = m.reading.detail() else { panic!("the page is read") };
                let new = c.commits.iter().filter(|r| c.is_new(r));
                new.map(|r| r.commit.message.subject.clone()).collect::<Vec<_>>()
            })
        };
        assert!(new(&mut desk).is_empty());
        let before = desk.fake.calls("get_pr");
        approve(&mut desk);
        assert!(!desk.fake.pr("feat").approved_by_me());
        assert_eq!(new(&mut desk), ["two"]);
        assert!(desk.fake.calls("get_pr") <= before + 2, "it is read again once");
        let said: Vec<String> = desk
            .main
            .read_with(desk.cx, |m, _| m.history.activity.iter().map(|a| a.text.to_string()).collect());
        let says = format!("#{id} is not approved: Carla Mendes pushed 1 new commit, marked under Commits");
        assert_eq!(said.iter().filter(|s| **s == says).count(), 1, "{said:?}");
        assert!(!said.iter().any(|s| s.contains("failed")), "{said:?}");

        approve(&mut desk);
        assert!(desk.fake.pr("feat").approved_by_me());
        assert!(new(&mut desk).is_empty(), "I have read them");
    }

    /// What I asked for is taken back where it was given, as an approval is.
    #[test]
    fn a_request_for_changes_is_taken_back_from_the_menu() {
        as_the_window(|cx| {
            let (main, cx, fake, id, _dir) = page_up(cx);
            let offers = |cx: &mut gpui::VisualTestContext| {
                main.read_with(cx, |m, _| {
                    let items = m.menu_items(MenuFor::Change);
                    ["Request changes…", "Withdraw my request for changes"]
                        .map(|says| items.iter().any(|(label, _)| label == says))
                })
            };
            assert_eq!(offers(cx), [true, false]);
            fake.set_source_commit("feat", "a1b2c3d4e5f6");
            main.update(cx, |m, cx| {
                let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!("the page is read") };
                c.pr.as_mut().unwrap().source_commit = Some("a1b2c3d4e5f6".into());
                m.review(0, id, Review::RequestChanges, cx)
            });
            cx.run_until_parked();
            let said: Vec<_> =
                main.read_with(cx, |m, _| m.history.activity.iter().map(|a| a.text.to_string()).collect());
            assert!(fake.pr("feat").changes_requested_by_me(), "{said:?}");
            assert_eq!(offers(cx), [false, true]);
            main.update_in(cx, |m, window, cx| {
                let items = m.menu_items(MenuFor::Change);
                let back = items.into_iter().find(|(says, _)| says.starts_with("Withdraw")).unwrap();
                m.run_menu(back.1, window, cx);
            });
            cx.run_until_parked();
            assert!(!fake.pr("feat").changes_requested_by_me());
            assert_eq!(offers(cx), [true, false]);
        });
    }

    #[test]
    fn the_button_says_what_goes() {
        use Verdict::*;
        assert_eq!(verb(None, 1, false), "Send 1 comment");
        assert_eq!(verb(None, 2, true), "Send summary + 2 comments");
        assert_eq!(verb(None, 0, true), "Send summary");
        assert_eq!(verb(Some(Approve), 0, false), "Approve");
        assert_eq!(verb(Some(Approve), 0, true), "Approve and send summary");
        assert_eq!(verb(Some(RequestChanges), 2, true), "Request changes and send summary + 2 comments");
    }
}
