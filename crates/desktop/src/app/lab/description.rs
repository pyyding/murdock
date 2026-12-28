use gpui::{Div, FontWeight, Window, div, prelude::*, px, relative};
use std::sync::Arc;

use crate::{
    app::detail::head::{markdown_gap, prose_block},
    inline::Prose,
    markdown::{self, Block},
    page, select,
    theme::{FONT_PAGE, FONT_PROSE, FONT_SM, FONT_XS, Theme},
    ui::meta,
};

pub(super) const TITLE: &str = "PAY-412 Per-workspace rate limits on the usage endpoints";

pub(super) const SHORT: &str = "Usage endpoints had no limit per workspace, so one noisy integration could starve everyone else. This adds a token bucket per workspace in front of `/v2/usage/*` and answers `429` with `Retry-After` when it is empty.";

pub(super) const BODY: &str = r#"Usage endpoints had no limit per workspace, so one noisy integration could starve everyone else on the shard. This adds a token bucket per workspace in front of `/v2/usage/*`, answers `429` with a `Retry-After` header when it is empty, and shows the limit in the admin panel.

## What changed

- `RateLimiter` middleware keyed on the workspace id, backed by the Redis counters from PAY-411
- Limits come from the plan: `free` 60/min, `team` 600/min, `enterprise` configurable per contract
- `429` responses carry `Retry-After` and `X-RateLimit-Remaining`, so the SDKs can back off without guessing
  - the Python and TS SDKs already honour `Retry-After` (checked against `sdk-py@4.2` and `sdk-ts@3.9`)
- New `usage.rate_limited` metric, tagged by plan and endpoint

| Plan | Limit | Burst | Notes |
|:--|--:|--:|:--|
| free | 60/min | 10 | unchanged for anonymous keys |
| team | 600/min | 100 | |
| enterprise | per contract | 1000 | read from `contracts.rate_limit` |

```
HTTP/1.1 429 Too Many Requests
Retry-After: 12
X-RateLimit-Remaining: 0
```

> The limiter fails open: if Redis is unreachable the request goes through and we log a warning, rather than taking billing down with the cache.

## Testing

- [x] Unit tests for the bucket refill and the plan lookup
- [x] Load test on staging: 2k req/s from one workspace, other workspaces' p95 unchanged (41 ms → 43 ms)
- [ ] Watch `usage.rate_limited` for a day after deploy before raising the free tier's burst

Closes PAY-412. Follow-up for the dashboard banner is in #2238."#;

pub(super) fn scene(t: &Theme, window: &Window, cx: &gpui::App) -> Div {
    let width = f32::from(window.viewport_size().width);
    let reading = div()
        .flex()
        .flex_col()
        .gap_3()
        .pt(px(page::PAGE_TOP))
        .child(
            div()
                .text_size(px(FONT_PAGE))
                .line_height(px(FONT_PAGE * 1.25))
                .font_weight(FontWeight::SEMIBOLD)
                .child(TITLE),
        )
        .child(facts(t))
        .child(description(
            t,
            if std::env::var("MURDOCK_LAB_BODY").is_ok_and(|v| v == "short") { SHORT } else { BODY },
            cx,
        ));
    let page_w = width - page::SIDE_W;
    let label =
        std::env::var_os("MURDOCK_LAB_BARE").is_none().then(|| meta(t, format!("window {width:.0} px")));
    let end = div().px(px(page::PAD)).pt(px(24.)).children(label);
    let col = div().flex_1().min_w_0().flex().flex_col();
    let body = if std::env::var("MURDOCK_LAB_FIT").is_ok_and(|v| v == "comments") {
        let editor_w = page_w - 2. * page::PAD;
        let prose = page::PROSE_W.min(editor_w);
        let body = match editor_w >= page::PROSE_W + GUTTER + CONVO_MIN {
            true => col.child(
                div()
                    .flex()
                    .gap(px(GUTTER))
                    .px(px(page::PAD))
                    .child(reading.w(px(page::PROSE_W)).flex_none())
                    .child(div().flex_1().min_w_0().pt(px(page::PAGE_TOP + 4.)).child(slot(t, true))),
            ),
            false => {
                col.child(page::column(prose, reading)).child(page::column(prose, slot(t, false)).pt(px(28.)))
            }
        };
        body.child(div().px(px(page::PAD)).pt(px(28.)).child(editor(t)))
    } else {
        col.child(page::column(page::PROSE_W, reading))
            .child(page::column(page::editor_shown(page_w), editor(t)).pt(px(28.)))
    };
    div().size_full().flex().child(body.child(end)).child(side(t))
}

pub(super) fn description(t: &Theme, text: &str, cx: &gpui::App) -> Div {
    let on: crate::app::Handler<select::Drag> = Arc::new(|_, _, _| {});
    let within = select::Within { column: select::column::PAGE, sel: None, on: &on };
    let blocks = markdown::blocks(text);
    let mut col = div()
        .flex()
        .flex_col()
        .pt_2()
        .text_size(px(FONT_PROSE))
        .line_height(px(crate::theme::DESCRIPTION_LINE));
    let mut last: Option<&Block> = None;
    for (n, b) in blocks.iter().enumerate() {
        let written = |p: &Prose| select::prose(t, within, n, p.text.clone());
        let el = match b {
            Block::Table { table, .. } => table_view(t, table, cx),
            _ => prose_block(t, n, b, &written, &crate::scroll::Ground::of(t.background), |s| s)
                .unwrap_or_else(div),
        };
        col = col.child(el.mt(px(markdown_gap(last, b))));
        last = Some(b);
    }
    col
}

fn table_view(t: &Theme, tb: &markdown::Table, cx: &gpui::App) -> Div {
    let widths = crate::app::tables::natural(tb, cx);
    let rows = std::iter::once(&tb.head).chain(tb.rows.iter()).enumerate().map(|(r, row)| {
        div()
            .flex()
            .when(r > 0, |d| d.border_t_1().border_color(t.border))
            .when(r == 0, |d| d.bg(t.surface).font_weight(FontWeight::MEDIUM))
            .children(widths.iter().enumerate().map(|(c, w)| {
                div()
                    .w(px(*w))
                    .flex_shrink_0()
                    .px_3()
                    .py(px(6.))
                    .when(c > 0, |d| d.border_l_1().border_color(t.border))
                    .text_color(if r == 0 { t.text } else { t.text_muted })
                    .children(row.get(c).map(|p| select::linked_line(t, p)))
            }))
    });
    div().flex().child(
        div()
            .flex()
            .flex_col()
            .rounded_md()
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .text_size(px(FONT_SM))
            .line_height(relative(1.45))
            .children(rows),
    )
}

fn facts(t: &Theme) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap_x_3()
        .gap_y_1()
        .text_size(px(FONT_XS))
        .text_color(t.text_muted)
        .child("Astrid")
        .child("pay-412-usage-rate-limits → main")
        .child("#1187")
        .child("6 comments")
        .child("updated 2h ago")
}

fn side(t: &Theme) -> Div {
    let group = |title: &'static str, lines: &[&'static str]| {
        crate::app::detail::side::side_group(t, title).children(lines.iter().enumerate().map(|(i, l)| {
            crate::app::detail::side::Line::new(*l)
                .draw(t, gpui::SharedString::from(format!("lab-side-{title}-{i}")))
        }))
    };
    div()
        .w(px(page::SIDE_W))
        .flex_none()
        .flex()
        .flex_col()
        .gap_5()
        .pt(px(page::PAGE_TOP + 4.))
        .pr(px(page::SIDE_PAD))
        .text_size(px(FONT_SM))
        .child(group("Reviewers", &["Carla Mendes · approved", "Jonas Berg"]))
        .child(group("Builds", &["✓ test · 6m 12s", "✓ lint · 48s", "● deploy-preview"]))
        .child(group(
            "Commits",
            &["Token bucket per workspace", "429 with Retry-After", "Plan limits from contracts", "Metric"],
        ))
        .child(group("Tasks", &["PAY-412 · In review"]))
}

fn editor(t: &Theme) -> Div {
    const LINES: [&str; 10] = [
        "  impl RateLimiter {",
        "+     pub async fn check(&self, ws: WorkspaceId) -> Result<Remaining, Limited> {",
        "+         let plan = self.plans.of(ws).await?;",
        "+         let bucket = self.redis.bucket(ws, plan.limit(), plan.burst());",
        "+         match bucket.take(1).await {",
        "+             Ok(left) => Ok(Remaining(left)),",
        "+             Err(wait) => Err(Limited { retry_after: wait }),",
        "+         }",
        "+     }",
        "  }",
    ];
    div()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(t.border)
        .bg(t.editor)
        .py_2()
        .font_family(crate::theme::mono())
        .text_size(px(crate::theme::FONT_MONO))
        .line_height(relative(1.6))
        .child(div().px_3().pb_2().text_color(t.text_muted).child("src/limits/rate_limiter.rs"))
        .children(
            LINES.iter().map(|l| div().px_3().when(l.starts_with('+'), |d| d.bg(t.element_hover)).child(*l)),
        )
}

const GUTTER: f32 = 56.;
const CONVO_MIN: f32 = 380.;

const SLOT_H: f32 = 700.;

fn slot(t: &Theme, beside: bool) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .when(beside, |d| d.max_h(px(SLOT_H)).overflow_hidden())
        .child(conversation(t))
        .child(files(t))
}

fn composer(t: &Theme) -> Div {
    div()
        .h(px(34.))
        .px(px(12.))
        .flex()
        .items_center()
        .rounded_lg()
        .border_1()
        .border_color(t.border)
        .text_size(px(FONT_SM))
        .text_color(t.text_placeholder)
        .child("Leave a comment…")
}

fn section_head(t: &Theme, title: &'static str, note: &'static str) -> Div {
    div()
        .flex()
        .items_baseline()
        .gap_2()
        .child(div().text_size(px(FONT_SM)).font_weight(FontWeight::SEMIBOLD).child(title))
        .child(div().text_size(px(FONT_XS)).text_color(t.text_muted).child(note))
}

fn files(t: &Theme) -> Div {
    const FILES: [(&str, u32, u32, bool); 4] = [
        ("src/limits/", 0, 0, true),
        ("rate_limiter.rs", 96, 4, false),
        ("plans.rs", 38, 12, false),
        ("mod.rs", 6, 1, false),
    ];
    let bar = |kind: &'static str, add: u32, del: u32, share: f32| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(FONT_XS))
            .child(div().w(px(44.)).text_color(t.text_muted).child(kind))
            .child(
                div()
                    .flex_1()
                    .h(px(5.))
                    .rounded_full()
                    .bg(t.element_hover)
                    .child(div().h_full().w(relative(share)).rounded_full().bg(t.created.opacity(0.7))),
            )
            .child(div().w(px(70.)).flex().justify_end().gap_1().children([
                div().text_color(t.created).child(format!("+{add}")),
                div().text_color(t.deleted).child(format!("−{del}")),
            ]))
    };
    let rows = FILES.iter().map(|(name, add, del, dir)| {
        let row =
            div().flex().items_center().gap_2().h(px(24.)).px(px(6.)).rounded(px(4.)).text_size(px(FONT_SM));
        match dir {
            true => row.text_color(t.text_muted).child(*name),
            false => row
                .pl(px(20.))
                .child(div().flex_1().min_w_0().truncate().text_color(t.text).child(*name))
                .child(div().text_size(px(FONT_XS)).text_color(t.created).child(format!("+{add}")))
                .child(div().text_size(px(FONT_XS)).text_color(t.deleted).child(format!("−{del}"))),
        }
    });
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(section_head(t, "Files changed", "6 files · +214 −38"))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(bar("code", 162, 30, 0.76))
                .child(bar("tests", 44, 8, 0.2))
                .child(bar("docs", 8, 0, 0.04)),
        )
        .child(div().flex().flex_col().children(rows))
        .child(meta(t, "5 more · open the file list"))
}

fn comment(t: &Theme, who: &'static str, when: &'static str, text: &'static str) -> Div {
    div()
        .flex()
        .gap(px(10.))
        .child(div().flex_none().pt(px(2.)).child(crate::ui::avatar(t, who, 22., None)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .max_w(px(640.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .items_baseline()
                        .text_size(px(FONT_SM))
                        .child(div().font_weight(FontWeight::MEDIUM).child(who))
                        .child(div().text_color(t.text_muted).text_size(px(FONT_XS)).child(when)),
                )
                .child(div().text_size(px(FONT_SM)).line_height(relative(1.55)).child(text)),
        )
}

fn thread(t: &Theme, at: Option<&'static str>, first: Div, reply: Option<Div>) -> Div {
    let head = at.map(|a| {
        div().flex().pb(px(8.)).child(
            div()
                .px(px(6.))
                .py(px(1.))
                .rounded(px(4.))
                .bg(t.element_hover)
                .font_family(crate::theme::mono())
                .text_size(px(FONT_XS))
                .text_color(t.text_muted)
                .child(a),
        )
    });
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(12.))
        .rounded_lg()
        .border_1()
        .border_color(t.border)
        .children(head)
        .child(first)
        .children(reply)
}

fn conversation(t: &Theme) -> Div {
    let c = |who, when, text| comment(t, who, when, text);
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(section_head(t, "Conversation", "3 comments · 2 open"))
        .child(composer(t))
        .child(thread(
            t,
            Some("src/limits/rate_limiter.rs:42"),
            c(
                "Jonas Berg",
                "2h ago",
                "If Redis is slow rather than down we wait the full timeout on every request. Should the check have its own 50 ms budget?",
            ),
            Some(c(
                "Astrid",
                "1h ago",
                "Good catch. Adding a 30 ms budget that fails open, same as the down case.",
            )),
        ))
        .child(thread(
            t,
            None,
            c(
                "Carla Mendes",
                "3h ago",
                "Looks good overall. Can we get the free tier's numbers from the plan table instead of hard-coding 60? Sales keeps asking for bespoke limits.",
            ),
            None,
        ))
}
