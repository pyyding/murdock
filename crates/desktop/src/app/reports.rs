use super::Main;
use crate::field::{InputEvent, TextField};
use crate::off::Off;
use crate::reports::{Crashes, channel, crashes, recent_log, scrub};
use crate::select::{self, Said, Tie};
use crate::settings::widgets::field;
use crate::theme::{Theme, mono};
use crate::typo::{Role, Typeset};
use crate::ui::{DialogWidth, Modal, button, dialog, labeled_checkbox, modal};
use gpui::prelude::*;
use gpui::{App, ClickEvent, Context, Div, Entity, Window, div, px, uniform_list};
use murdock_core::brand::NAME;
use murdock_core::notice::Tone;
use murdock_core::reports::{Desk, KEPT_DAYS, Kind, MESSAGE, Report, email_reads};
use std::rc::Rc;
use std::time::{Duration, Instant};

const FIRST: Duration = Duration::from_secs(3);
const EVERY: Duration = Duration::from_secs(15 * 60);
// grid: a crash's text, enough of it to see what kind of text it is.
const TEXT_H: f32 = 300.;
// grid: a feedback's log, which is the smaller part of its card.
const LOG_H: f32 = 160.;
// scale: a line of the text, as high as small text is in a list of it.
const LINE_H: f32 = 16.;
const BOX_PAD_AND_BORDER: f32 = 18.;
const WIDE: usize = 86;
const NARROW: usize = 56;

#[derive(Default)]
pub(super) struct Reports {
    card: Option<Card>,
    quiet: Option<Instant>,
}

enum Card {
    Feedback(Form),
    Crash(Report, Lines),
}

pub(super) struct Form {
    pub message: Entity<TextField>,
    pub email: Entity<TextField>,
    pub ticked: bool,
    pub log: Option<(String, Lines)>,
    pub seen: bool,
    _events: Vec<gpui::Subscription>,
}

pub(super) type Lines = std::sync::Arc<Vec<Said>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Act {
    Close,
    Send,
    Always,
    Tick,
    See,
}

pub(super) type Press = Rc<dyn Fn(Act, &mut Window, &mut App)>;

pub(super) fn lines(text: &str, width: usize) -> Lines {
    let mut line = None;
    let rows = murdock_kit::wrap::wrap(text, width, false).into_iter().map(|row| {
        let tie = if line.replace(row.line) == Some(row.line) { Tie::Cut } else { Tie::Line };
        Said { tie, ..text[row.from..row.to].to_string().into() }
    });
    std::sync::Arc::new(rows.collect())
}

fn text_box(t: &Theme, id: &'static str, lines: &Lines, h: f32) -> impl IntoElement {
    let (rows, ink) = (lines.clone(), t.text_muted);
    let list = uniform_list(id, rows.len(), move |range, _, _| {
        range
            .map(|i| {
                div().h(px(LINE_H)).whitespace_nowrap().text_color(ink).child(select::read_at(
                    select::column::LOG,
                    i,
                    rows[i].clone(),
                ))
            })
            .collect::<Vec<_>>()
    });
    let text = div()
        .flex_none()
        .h(px((lines.len() as f32 * LINE_H + BOX_PAD_AND_BORDER).min(h)))
        .p_2()
        .rounded_md()
        .bg(t.background)
        .border_1()
        .border_color(t.border)
        .typeset(t, Role::Meta)
        .font_family(mono())
        .child(list.size_full());
    select::page(select::column::LOG, text)
}

pub(super) fn feedback_card(t: &Theme, form: &Form, press: &Press, cx: &App) -> Div {
    let on = |act: Act| {
        let press = press.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| press(act, window, cx)
    };
    let blank = crate::settings::widgets::blank(&form.message, cx);
    let wrong = !form.email_reads(cx);
    let email = field("Email, if you want an answer", &form.email);
    let over = form.message.read(cx).text(cx).chars().count().saturating_sub(MESSAGE);
    let email = if wrong { email.hint("That is not an email address") } else { email };
    let log = div()
        .flex()
        .items_center()
        .gap_2()
        .child(labeled_checkbox(t, "feedback-log", form.ticked, "Add the recent log").on_click(on(Act::Tick)))
        .child(
            div()
                .flex_1()
                .typeset(t, Role::MetaFaint)
                .child(select::read("without names, paths and addresses")),
        )
        .children(form.log.as_ref().map(|_| {
            button("feedback-see", if form.seen { "Hide it" } else { "See it" })
                .small()
                .on_click(on(Act::See))
        }));
    dialog("feedback", DialogWidth::Narrow)
        .title("Send feedback")
        .about(format!(
            "What went wrong, or what {NAME} should do better. It goes to the people who make it."
        ))
        .child(div().flex().w_full().child(form.message.clone()))
        .when(over > 0, |d| {
            d.child(
                div()
                    .typeset(t, Role::Meta)
                    .text_color(t.error)
                    .child(select::read(format!("{over} characters too long"))),
            )
        })
        .child(email.draw(t))
        .child(log)
        .children(
            form.log.as_ref().filter(|_| form.seen).map(|(_, l)| text_box(t, "feedback-log-text", l, LOG_H)),
        )
        .action(button("feedback-cancel", "Cancel").small().outlined().on_click(on(Act::Close)))
        .action(
            button("feedback-send", "Send")
                .small()
                .primary()
                .sends()
                .disabled(blank || wrong || over > 0)
                .on_click(on(Act::Send)),
        )
        .draw(t)
}

pub(super) fn crash_card(t: &Theme, lines: &Lines, press: &Press) -> Div {
    let on = |act: Act| {
        let press = press.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| press(act, window, cx)
    };
    dialog("crash", DialogWidth::Medium)
        .title(format!("Something went wrong in {NAME} last time"))
        .about("A report helps to mend it. This is all of it, with names, paths and addresses taken out, and it is sent only if you say so.")
        .child(text_box(t, "crash-text", lines, TEXT_H))
        .lead(
            button("crash-always", "Always send")
                .small()
                .tooltip("Send this one and the next ones without asking. Settings › Feedback changes it back.")
                .on_click(on(Act::Always)),
        )
        .action(button("crash-no", "Don't send").small().outlined().on_click(on(Act::Close)))
        .action(button("crash-send", "Send").small().primary().on_click(on(Act::Send)))
        .draw(t)
}

fn answer(report: Report, send: bool, cx: &App) -> gpui::Task<anyhow::Result<()>> {
    cx.background_executor().off(move || Desk::here().map_or(Ok(()), |d| d.answered(&report, send)))
}

impl Form {
    pub(super) fn new(cx: &mut App) -> Form {
        Form {
            message: cx.new(|cx| TextField::new("Write it as you would say it", cx).at_least(4)),
            email: cx.new(|cx| TextField::new("you@example.com", cx).single_line()),
            ticked: false,
            log: None,
            seen: false,
            _events: Vec::new(),
        }
    }

    fn email_reads(&self, cx: &App) -> bool {
        let email = self.email.read(cx).text(cx);
        email.trim().is_empty() || email_reads(&email)
    }
}

impl Reports {
    pub(super) fn lines(&self) -> Option<&Lines> {
        match self.card.as_ref()? {
            Card::Feedback(form) => form.log.as_ref().map(|(_, lines)| lines),
            Card::Crash(_, lines) => Some(lines),
        }
    }

    pub(super) fn up(&self) -> bool {
        self.card.is_some()
    }
}

impl Main {
    pub(super) fn start_reports(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(_), Some(desk)) = (channel(), Desk::here()) else { return };
        cx.spawn_in(window, async move |this, cx| {
            let clock = cx.background_executor().clone();
            for _ in 0..4 {
                clock.timer(FIRST).await;
                if crate::boot::done() {
                    break;
                }
            }
            let waiting = match crashes() {
                Crashes::Ask => clock.off(move || desk.asks()).await,
                _ => None,
            };
            if let Some(report) = waiting {
                let lines = lines(&report.shown(), WIDE);
                loop {
                    let still = clock.off(|| Desk::here().is_some_and(|d| d.asks().is_some()));
                    if !still.await {
                        break;
                    }
                    let asked = this.update_in(cx, |this, window, cx| {
                        let writing = window.focused(cx).is_some_and(|f| f != this.focus);
                        let free = !writing && this.top_layer().is_none() && this.settings.is_none();
                        if crashes() != Crashes::Ask {
                            return true;
                        }
                        if free {
                            this.reports.card = Some(Card::Crash(report.clone(), lines.clone()));
                            crate::frames::notify(cx);
                        }
                        free
                    });
                    match asked {
                        Ok(true) => break,
                        Ok(false) => clock.timer(FIRST).await,
                        Err(_) => return,
                    }
                }
            }
            while this.update(cx, |this, cx| this.send_reports(false, cx)).is_ok() {
                clock.timer(EVERY).await;
            }
        })
        .detach();
    }

    fn send_reports(&mut self, said: bool, cx: &mut Context<Self>) {
        let (Some(to), Some(desk)) = (channel(), Desk::here()) else { return };
        if self.reports.quiet.is_some_and(|until| until > Instant::now()) {
            if said {
                self.answer("feedback is kept and goes out in a while");
            }
            return;
        }
        let sent = cx.background_executor().off(move || desk.send(to, chrono::Utc::now()));
        cx.spawn(async move |this, cx| {
            let sent = sent.await;
            this.update(cx, |this, cx| {
                this.reports.quiet = sent.wait.map(|w| Instant::now() + w);
                match said {
                    true if sent.refused > 0 && sent.sent == 0 => {
                        this.fail("the site did not take the report; the log says why")
                    }
                    true if sent.left > 0 => {
                        this.notice(Tone::Info, "Kept, and sent when the network is back. Thank you")
                    }
                    true if sent.sent > 0 => this.notice(Tone::Success, "Sent. Thank you"),
                    true if sent.expired > 0 => this.notice(
                        Tone::Info,
                        format!(
                            "Not sent: it waited more than {KEPT_DAYS} days to go out, so it was dropped"
                        ),
                    ),
                    true => this.notice(Tone::Info, "Not sent: nothing was waiting to go out"),
                    false => {}
                }
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn open_feedback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if channel().is_none() || self.reports.up() {
            return;
        }
        let mut form = Form::new(cx);
        for input in [&form.message, &form.email] {
            let on = cx.subscribe_in(input, window, |this, _, ev: &InputEvent, _, cx| match ev {
                InputEvent::Submit => this.report_act(Act::Send, cx),
                InputEvent::Cancel => this.escape_report(cx),
                InputEvent::Changed => crate::frames::notify(cx),
                InputEvent::Complete(_) => {}
            });
            form._events.push(on);
        }
        window.focus(&form.message.read(cx).focus_handle.clone(), cx);
        let email = form.email.clone();
        self.reports.card = Some(Card::Feedback(form));
        let host = self.prefs.connections().into_iter().find_map(|c| c.auth.email);
        let known = cx
            .background_executor()
            .off(move || super::onboarding::git_email().or(host).filter(|e| email_reads(e)));
        cx.spawn(async move |_, cx| {
            let Some(known) = known.await else { return };
            email.update(cx, |input, cx| {
                if input.text(cx).is_empty() {
                    input.set_text(&known, cx);
                }
            });
        })
        .detach();
        crate::frames::notify(cx);
    }

    pub(super) fn escape_report(&mut self, cx: &mut Context<Self>) {
        let written = match &self.reports.card {
            Some(Card::Feedback(form)) => !crate::settings::widgets::blank(&form.message, cx),
            _ => false,
        };
        if !written {
            self.reports.card = None;
        }
        crate::frames::notify(cx);
    }

    fn close_report(&mut self, cx: &mut Context<Self>) {
        if let Some(Card::Crash(report, _)) = self.reports.card.take() {
            answer(report, false, cx).detach_and_log_err(cx);
        }
        crate::frames::notify(cx);
    }

    fn report_act(&mut self, act: Act, cx: &mut Context<Self>) {
        match (act, &mut self.reports.card) {
            (Act::Close, _) => return self.close_report(cx),
            (Act::Tick, Some(Card::Feedback(form))) => match form.ticked {
                true => (form.ticked, form.log, form.seen) = (false, None, false),
                false => {
                    form.ticked = true;
                    let read = cx.background_executor().off(|| {
                        let log = recent_log();
                        (lines(&log, NARROW), log)
                    });
                    cx.spawn(async move |this, cx| {
                        let (shown, log) = read.await;
                        this.update(cx, |this, cx| {
                            if let Some(Card::Feedback(form)) = &mut this.reports.card
                                && form.ticked
                            {
                                form.log = Some((log, shown));
                                crate::frames::notify(cx);
                            }
                        })
                        .ok();
                    })
                    .detach();
                }
            },
            (Act::See, Some(Card::Feedback(form))) => form.seen = !form.seen,
            (Act::Send, Some(Card::Feedback(form))) => {
                let (message, email) = (form.message.read(cx).text(cx), form.email.read(cx).text(cx));
                if message.trim().is_empty()
                    || message.chars().count() > MESSAGE
                    || !form.email_reads(cx)
                    || form.ticked != form.log.is_some()
                {
                    return;
                }
                let log = form.log.as_ref().map(|(log, _)| log.as_str());
                let report = Report::feedback(crate::version(), &message, &email, log, &scrub());
                match Desk::here().map(|d| d.post(Kind::Feedback, &report)) {
                    Some(Ok(())) => {
                        self.reports.card = None;
                        self.send_reports(true, cx);
                    }
                    Some(Err(e)) => self.fail(format!("feedback was not kept: {e:#}")),
                    None => {}
                }
            }
            (Act::Send | Act::Always, Some(Card::Crash(..))) => {
                let Some(Card::Crash(report, _)) = self.reports.card.take() else { return };
                if act == Act::Always {
                    self.pick_crash_reports(Crashes::Always, cx);
                }
                let answered = answer(report, true, cx);
                cx.spawn(async move |this, cx| {
                    let kept = answered.await;
                    this.update(cx, |this, cx| match kept {
                        Ok(()) => this.send_reports(true, cx),
                        Err(e) => this.fail(format!("the report was not kept: {e:#}")),
                    })
                    .ok();
                })
                .detach();
            }
            _ => {}
        }
        crate::frames::notify(cx);
    }

    pub(crate) fn pick_crash_reports(&mut self, pick: Crashes, cx: &mut Context<Self>) {
        let wrote = murdock_core::config::Config::write_crash_reports(pick.word());
        if pick == Crashes::Never
            && let Some(Err(e)) = Desk::here().map(|d| d.forget_crashes())
        {
            self.fail(format!("a crash report is still there: {e:#}"));
        }
        self.after_config_write(wrote, format!("crash reports: {}", pick.word()), cx);
        self.reload_prefs(cx);
        crate::frames::notify(cx);
    }

    pub(super) fn report_modal(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Modal> {
        let main = cx.entity().downgrade();
        let press: Press = Rc::new(move |act, _, cx| {
            main.update(cx, |this, cx| this.report_act(act, cx)).ok();
        });
        let card = match self.reports.card.as_ref()? {
            Card::Feedback(form) => feedback_card(t, form, &press, cx),
            Card::Crash(_, lines) => crash_card(t, lines, &press),
        };
        Some(modal(t, card, crate::layer::INTERRUPT))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_long_line_goes_on_on_the_next_and_loses_nothing() {
        let text = "one two three\n\n    averylongwordindeed é é é é é é";
        let rows = super::lines(text, 8);
        let goes_on = |r: &super::Said| r.tie == super::Tie::Cut;
        assert_eq!(rows.iter().filter(|r| !goes_on(r)).count(), text.lines().count());
        let rows: Vec<_> = rows.iter().map(|r| r.text.clone()).collect();
        assert_eq!(rows.concat(), text.replace('\n', ""));
        assert!(rows.iter().all(|r| r.strip_suffix(' ').unwrap_or(r).chars().count() <= 8), "{rows:?}");
        assert_eq!((rows[0].as_ref(), rows[2].as_ref()), ("one two ", ""));
    }
}
