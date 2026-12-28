use chrono::{Local, TimeZone};
use gpui::{Context, Div, Hsla, SharedString, div, prelude::*, px};
use murdock_core::forge::ProviderKind;
use murdock_core::requests::{Ledger, hourly_limit};

use super::Section;
use super::Settings;
use crate::app::Main;
use crate::select;
use crate::settings::widgets::*;
use crate::theme::{Theme, mono};
use crate::typo::{Role, Typeset};
use crate::ui::*;

const HOURS: u64 = 48;
/// The chart's height. // grid: a bar's full height, room for the busiest hour.
const CHART_H: f32 = 120.;
const TOP: usize = 10;

impl Settings {
    pub(super) fn requests_pane(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let mut pane = pane()
            .child(pane_header(t, Section::Requests.title(), Section::Requests.about()))
            .child(button_line(
                button("requests-again", "Read again")
                    .icon(crate::icon::Icon::Refresh)
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.read_requests(cx))),
            ));
        let Some(ledger) = &self.requests else {
            return pane.child(note(t, "Reading…"));
        };
        if ledger.is_empty() {
            return pane.child(note(t, "No requests in the last week."));
        }
        for host in ProviderKind::ALL {
            if ledger.total(host) == 0 {
                continue;
            }
            pane = pane.child(host_block(t, ledger, host));
        }
        pane
    }
}

fn host_block(t: &Theme, l: &Ledger, host: ProviderKind) -> Div {
    let limit = hourly_limit(host);
    let now = l.this_hour(host);
    let (peak_hour, peak) = l.peak(host).unwrap_or((l.now, 0));
    let share = |n: usize| n * 100 / limit.max(1);
    let tone = |n: usize| match share(n) {
        0..60 => t.accent,
        60..85 => t.warning,
        _ => t.error,
    };
    let stats = div()
        .flex()
        .gap_6()
        .child(stat(t, "this hour", format!("{now}"), format!("{}% of {limit}", share(now)), tone(now)))
        .child(stat(t, "busiest hour", format!("{peak}"), hour_label(peak_hour), tone(peak)))
        .child(stat(t, "this week", format!("{}", l.total(host)), String::new(), t.text));
    let mut block = div()
        .flex()
        .flex_col()
        .gap_4()
        .pt_4()
        .child(group_label(t, host.label()))
        .child(stats)
        .child(chart(t, l, host, limit, &tone));
    for (heading, rows) in [("This hour", l.endpoints_now.get(&host)), ("This week", l.endpoints.get(&host))]
    {
        if let Some(rows) = rows.filter(|r| !r.is_empty()) {
            block = block.child(endpoints(t, heading, rows));
        }
    }
    block
}

pub(super) fn stat(t: &Theme, label: &str, value: String, under: String, color: Hsla) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(div().typeset(t, Role::Meta).child(select::label(label.to_string())))
        .child(
            div().typeset(t, Role::Heading).text_color(color).font_family(mono()).child(select::read(value)),
        )
        .child(
            div()
                .typeset(t, Role::MetaFaint)
                .children((!under.is_empty()).then(|| select::read(under).beside())),
        )
}

fn chart(t: &Theme, l: &Ledger, host: ProviderKind, limit: usize, tone: &dyn Fn(usize) -> Hsla) -> Div {
    let series = l.series(host, HOURS);
    let peak = series.iter().map(|(_, n)| *n).max().unwrap_or(0).max(1);
    let near = peak * 2 >= limit;
    let top = if near { peak.max(limit) } else { peak } as f32;
    let mut bars = div().flex().items_end().gap(px(2.)).h(px(CHART_H)).w_full(); // grid: hairline gap between hour bars
    for (ix, (hour, n)) in series.iter().copied().enumerate() {
        let h = if n == 0 { 1. } else { (n as f32 / top * CHART_H).max(2.) }; // grid: an empty hour is a 1 px tick, a busy one at least 2
        let color = if n == 0 { t.border_variant } else { tone(n) };
        let says: SharedString =
            format!("{} · {n} request{}", hour_label(hour), if n == 1 { "" } else { "s" }).into();
        bars = bars.child(
            div()
                .id(("req-hour", ix))
                .flex_1()
                .h_full()
                .flex()
                .items_end()
                .tip(says)
                .child(div().w_full().h(px(h)).rounded_t(px(2.)).bg(color).hover(|b| b.opacity(0.8))), // glyph: a bar's rounded cap
        );
    }
    let mut chart = div().relative().w_full().child(bars);
    if near {
        let y = CHART_H * (1. - limit as f32 / top);
        chart = chart.child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(y))
                .border_t_1()
                .border_dashed()
                .border_color(t.error)
                .child(
                    div()
                        .typeset(t, Role::MetaFaint)
                        .text_color(t.error)
                        .child(select::label(format!("limit {limit}/h"))),
                ),
        );
    }
    let first = series.first().map(|(h, _)| *h).unwrap_or(l.now);
    div().flex().flex_col().gap_1().child(chart).child(
        div()
            .flex()
            .justify_between()
            .typeset(t, Role::MetaFaint)
            .child(select::label(hour_label(first)))
            .child(div().children((!near).then(|| {
                let says = format!("peak {peak}, {}% of the {limit}/h limit", peak * 100 / limit);
                select::read(says)
            })))
            .child(select::label("now")),
    )
}

fn endpoints(t: &Theme, heading: &str, rows: &[(String, usize)]) -> Div {
    let mut list = card().heading(heading.to_string());
    for (endpoint, n) in rows.iter().take(TOP) {
        list = list.row(
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py_1()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_family(mono())
                        .typeset(t, Role::Small)
                        .child(select::read(endpoint.clone())),
                )
                .child(
                    div()
                        .flex_none()
                        .font_family(mono())
                        .typeset(t, Role::Meta)
                        .child(select::read(n.to_string()).cell()),
                ),
        );
    }
    list.draw(t)
}

fn hour_label(hour: u64) -> String {
    Local
        .timestamp_opt((hour * 3600) as i64, 0)
        .single()
        .map(|d| d.format("%a %H:00").to_string())
        .unwrap_or_default()
}
