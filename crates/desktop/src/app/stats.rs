use super::{Handler, Main};
use crate::select;
use crate::typo::{Role, Size, Typeset};
use crate::{theme::Theme, ui::meta};
use gpui::prelude::*;
use gpui::{Context, Div, FontWeight, div, px};
use murdock_core::usage::{self, Event, Runs, Stats};
use std::sync::Arc;

use std::path::{Path, PathBuf};

use chrono::{Datelike, Duration, Local, NaiveDate};

use gpui::Hsla;

const WEEKS: i64 = 20;
const CELL: f32 = 10.;
const CELL_GAP: f32 = 3.;
const CARD_PAD: f32 = 14.;

impl Main {
    pub(super) fn record_usage(&mut self, repo: usize, event: Event) {
        let Some(dir) = self.repos.session(repo).and_then(|s| s.common_dir().map(Path::to_path_buf)) else {
            return;
        };
        usage::record(&dir, event);
        self.refresh_stats();
    }

    pub(super) fn refresh_stats(&mut self) {
        let dirs: Vec<PathBuf> =
            self.repos.iter().filter_map(|r| r.session.common_dir().map(Path::to_path_buf)).collect();
        self.history.stats = Stats::gather(dirs.iter().map(PathBuf::as_path));
    }

    pub(super) fn render_how(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let s = &self.history.stats;
        let Runs { ended: flows, unfinished } = s.flows_total();
        let tiles = [
            tile(t, s.stacks_merged, "stacks merged", None),
            tile(t, s.pull_requests_merged, "pull requests merged", None),
            tile(t, flows, "actions run", None),
            tile(
                t,
                unfinished,
                "did not get to the end",
                Some("failed, stopped halfway, or gave up waiting"),
            ),
        ];
        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_3()
            .p(px(CARD_PAD))
            .rounded_lg()
            .border_1()
            .border_color(t.border_variant)
            .child(day_grid(t, s, self.history.hovered_day, &self.on_day_hover(cx)))
            .child(meta(
                t,
                match self.history.hovered_day {
                    Some(day) => {
                        day_says(day, s.days.get(&day.format("%Y-%m-%d").to_string()).copied().unwrap_or(0))
                    }
                    None => days_says(s),
                },
            ))
            .child(div().flex().flex_wrap().gap_y_3().children(tiles))
    }

    fn on_day_hover(&self, cx: &mut Context<Self>) -> Handler<(NaiveDate, bool)> {
        Arc::new(cx.listener(|this, (day, over): &(NaiveDate, bool), _, cx| {
            let next = if *over {
                Some(*day)
            } else if this.history.hovered_day == Some(*day) {
                None
            } else {
                return;
            };
            if this.history.hovered_day != next {
                this.history.hovered_day = next;
                crate::frames::notify(cx);
            }
        }))
    }
}

fn day_grid(t: &Theme, s: &Stats, hovered: Option<NaiveDate>, on_hover: &Handler<(NaiveDate, bool)>) -> Div {
    let today = Local::now().date_naive();
    let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    let start = monday - Duration::weeks(WEEKS - 1);
    let max = s.days.values().copied().max().unwrap_or(0);
    let mut grid = div().flex().gap(px(CELL_GAP));
    for w in 0..WEEKS {
        let mut col = div().flex().flex_col().gap(px(CELL_GAP));
        for d in 0..7 {
            let date = start + Duration::days(w * 7 + d);
            let cell = div().size(px(CELL)).rounded(px(2.));
            if date > today {
                col = col.child(cell);
                continue;
            }
            let n = s.days.get(&date.format("%Y-%m-%d").to_string()).copied().unwrap_or(0);
            let ix = (w * 7 + d) as usize;
            let report = on_hover.clone();
            col = col.child(
                cell.id(("day", ix))
                    .bg(shade(t, n, max))
                    .when(hovered == Some(date), |c| c.border_2().border_color(t.text))
                    .hover(move |c| c.border_2().border_color(t.text))
                    .on_hover(move |over, window, cx| report(&(date, *over), window, cx)),
            );
        }
        grid = grid.child(col);
    }
    grid
}

fn shade(t: &Theme, n: u32, max: u32) -> Hsla {
    if n == 0 || max == 0 {
        // tone: an empty day of the heat map.
        return t.text_muted.opacity(0.12);
    }
    let step = (n * 4).div_ceil(max).clamp(1, 4);
    // tone: the heat map's four steps.
    t.accent.opacity([0.3, 0.5, 0.75, 1.0][step as usize - 1])
}

fn day_says(date: NaiveDate, n: u32) -> String {
    let day = date.format("%a %-d %b");
    match n {
        0 => format!("{day} · nothing"),
        1 => format!("{day} · one thing done"),
        n => format!("{day} · {n} things done"),
    }
}

fn days_says(s: &Stats) -> String {
    let today = Local::now().date_naive();
    let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    let start = (monday - Duration::weeks(WEEKS - 1)).format("%Y-%m-%d").to_string();
    let used = s.days.keys().filter(|d| **d >= start).count();
    let shown = (today - (monday - Duration::weeks(WEEKS - 1))).num_days() + 1;
    format!("used on {used} of the last {shown} days")
}

fn tile(t: &Theme, n: usize, label: &'static str, sub: Option<&'static str>) -> Div {
    div()
        .w(gpui::relative(1. / 3.))
        .pr_2()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(
            div()
                .type_size(Size::Title)
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text)
                .child(select::read(n.to_string())),
        )
        .child(div().child(select::label(label)).typeset(t, Role::Meta))
        .children(sub.map(|s| div().typeset(t, Role::MetaFaint).child(select::read(s))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_days_shade_steps_with_its_share_of_the_busiest_day() {
        let t = &crate::theme::PAPER;
        assert_eq!(shade(t, 0, 9), t.text_muted.opacity(0.12));
        assert_eq!(shade(t, 1, 8), t.accent.opacity(0.3));
        assert_eq!(shade(t, 4, 8), t.accent.opacity(0.5));
        assert_eq!(shade(t, 8, 8), t.accent.opacity(1.0));
        assert_eq!(shade(t, 1, 1), t.accent.opacity(1.0), "the only day used is the busiest");
    }

    #[test]
    fn a_day_says_how_many_things_in_words() {
        let d = NaiveDate::from_ymd_opt(2026, 9, 19).unwrap();
        assert_eq!(day_says(d, 0), "Sat 19 Sep · nothing");
        assert_eq!(day_says(d, 1), "Sat 19 Sep · one thing done");
        assert_eq!(day_says(d, 13), "Sat 19 Sep · 13 things done");
    }
}
