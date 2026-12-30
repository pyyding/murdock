use super::Main;
use crate::off::Off;
use crate::reports::issues;
use crate::select::{self, Said, Tie};
use crate::theme::{Theme, mono};
use crate::typo::{Role, Typeset};
use crate::ui::{DialogWidth, Modal, button, dialog, modal};
use gpui::prelude::*;
use gpui::{App, ClickEvent, ClipboardItem, Context, Div, Window, div, px, uniform_list};
use murdock_core::brand::NAME;
use murdock_core::config::Config;
use murdock_core::reports::issue::Of;
use murdock_core::reports::{Desk, Report};
use std::rc::Rc;
use std::time::Duration;

const FIRST: Duration = Duration::from_secs(3);
// grid: a crash's text, enough of it to see what kind of text it is.
const TEXT_H: f32 = 300.;
// scale: a line of the text, as high as small text is in a list of it.
const LINE_H: f32 = 16.;
const BOX_PAD_AND_BORDER: f32 = 18.;
const WIDE: usize = 86;

#[derive(Default)]
pub(super) struct Reports {
    crash: murdock_kit::dialog::Held<(Report, Lines)>,
}

pub(super) type Lines = std::sync::Arc<Vec<Said>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Act {
    Close,
    Open,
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

fn text_box(t: &Theme, lines: &Lines) -> impl IntoElement {
    let (rows, ink) = (lines.clone(), t.text_muted);
    let list = uniform_list("crash-text", rows.len(), move |range, _, _| {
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
        .h(px((lines.len() as f32 * LINE_H + BOX_PAD_AND_BORDER).min(TEXT_H)))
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

pub(super) fn crash_card(t: &Theme, lines: &Lines, press: &Press) -> Div {
    let on = |act: Act| {
        let press = press.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| press(act, window, cx)
    };
    dialog("crash", DialogWidth::Medium)
        .title(format!("Something went wrong in {NAME} last time"))
        .about("An issue helps to mend it. This is all we know, with names, paths and addresses taken out.")
        .child(text_box(t, lines))
        .child(div().typeset(t, Role::Small).child(select::read(
            "An issue is public: anyone can read it. Nothing is posted before you press Submit there.",
        )))
        .child(div().typeset(t, Role::Meta).child(select::read(
            "All of the above goes on your clipboard too, as a long report is cut to fit in the address.",
        )))
        .action(button("crash-no", "Don't report").small().outlined().on_click(on(Act::Close)))
        .action(button("crash-open", "Open an issue on GitHub").small().primary().on_click(on(Act::Open)))
        .draw(t)
}

impl Reports {
    pub(super) fn sweep(&mut self, leaves: bool) {
        self.crash.sweep(leaves);
    }

    pub(super) fn lines(&self) -> Option<&Lines> {
        self.crash.drawn().map(|(_, lines)| lines)
    }

    pub(super) fn up(&self) -> bool {
        self.crash.is_some()
    }
}

impl Main {
    pub(super) fn start_reports(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(_), Some(desk)) = (issues(), Desk::here()) else { return };
        cx.spawn_in(window, async move |this, cx| {
            let clock = cx.background_executor().clone();
            for _ in 0..4 {
                clock.timer(FIRST).await;
                if crate::boot::done() {
                    break;
                }
            }
            loop {
                let desk = desk.clone();
                let waiting = clock.off(move || desk.asks().map(|r| (lines(&r.shown(), WIDE), r)));
                let Some((lines, report)) = waiting.await else { return };
                let asked = this.update_in(cx, |this, window, cx| {
                    let writing = window.focused(cx).is_some_and(|f| f != this.focus);
                    let free = !writing && this.top_layer().is_none() && this.settings.is_none();
                    if free && crate::reports::asks() {
                        this.reports.crash.open((report, lines));
                        crate::frames::notify(cx);
                    }
                    free || !crate::reports::asks()
                });
                match asked {
                    Ok(false) => clock.timer(FIRST).await,
                    _ => return,
                }
            }
        })
        .detach();
    }

    /// The form of a new issue, in the browser.
    pub(crate) fn open_issue(&mut self, of: Of, cx: &mut Context<Self>) {
        let Some(issues) = issues() else { return };
        let system = cx.background_executor().off(murdock_core::about::system);
        cx.spawn(async move |_, cx| {
            let url = issues.form(of, crate::version(), &system.await, "");
            cx.update(|cx| url.iter().for_each(|url| cx.open_url(url)));
        })
        .detach();
    }

    /// Esc answers nothing, and the next start asks again.
    pub(super) fn escape_report(&mut self, cx: &mut Context<Self>) {
        self.reports.crash.shut();
        crate::frames::notify(cx);
    }

    fn report_act(&mut self, act: Act, cx: &mut Context<Self>) {
        let (Some((report, _)), Some(issues)) = (self.reports.crash.shut(), issues()) else { return };
        let report = report.clone();
        if act == Act::Open {
            cx.write_to_clipboard(ClipboardItem::new_string(report.shown()));
            cx.open_url(&issues.crash(&report));
        }
        cx.background_executor()
            .off(move || Desk::here().map_or(Ok(()), |d| d.answered(&report)))
            .detach_and_log_err(cx);
        crate::frames::notify(cx);
    }

    pub(crate) fn pick_crash_reports(&mut self, asks: bool, cx: &mut Context<Self>) {
        let word = if asks { "ask" } else { "never" };
        let shows = |cfg: &mut Config| cfg.ui.crash_reports = Some(word.into());
        let write = move || Config::write_crash_reports(word);
        self.save_setting(format!("crash reports: {word}"), shows, write, cx, |_, _| {});
        if !asks {
            let forget = || Desk::here().map_or(Ok(()), |d| d.forget());
            self.save(forget, cx, |this, gone, _| {
                if let Err(e) = gone {
                    this.fail(format!("a crash report is still there: {e:#}"));
                }
            });
        }
    }

    pub(super) fn report_modal(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Modal> {
        let main = cx.entity().downgrade();
        let press: Press = Rc::new(move |act, _, cx| {
            main.update(cx, |this, cx| this.report_act(act, cx)).ok();
        });
        Some(modal(t, crash_card(t, self.reports.lines()?, &press), crate::layer::INTERRUPT))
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
