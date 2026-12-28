use gpui::{Div, Hsla, ParentElement, SharedString, Styled, div, prelude::*, px};
use murdock_core::forge::BuildState;

use crate::{
    icon::{self, Icon},
    select,
    theme::Theme,
    typo::{Role, Typeset},
    ui::{Tone, shimmer, skeleton_block_at},
};

pub struct Held {
    pub repo: usize,
    pub target: String,
    pub data: Option<Data>,
    pub read_at: Option<std::time::Instant>,
    pub reading: bool,
}

pub const FRESH: std::time::Duration = std::time::Duration::from_secs(60);

impl Held {
    pub fn shown(&self, fallback: impl FnOnce() -> Data) -> Data {
        let mut d = self.data.clone().unwrap_or_else(fallback);
        let ago = self.read_at.map(|at| ago(at.elapsed())).unwrap_or_default();
        d.read = match (self.data.is_some(), self.reading) {
            (false, true) => Read::Loading,
            (false, false) => Read::Failed,
            (true, true) => Read::Refreshing(ago.into()),
            (true, false) => Read::Fresh(ago.into()),
        };
        d
    }
}

/// The answer to what was asked for the stack up to a branch of a repository.
pub fn land(card: &mut Option<Held>, asked: (usize, &str), read: anyhow::Result<Data>) {
    let Some(h) = card.as_mut().filter(|h| (h.repo, h.target.as_str()) == asked) else { return };
    h.reading = false;
    match read {
        Ok(data) => (h.data, h.read_at) = (Some(data), Some(std::time::Instant::now())),
        Err(e) => tracing::warn!(target: "murdock::ui", "stack card not read: {e:#}"),
    }
}

fn ago(d: std::time::Duration) -> String {
    match d.as_secs() {
        0..10 => "just now".into(),
        s @ 10..60 => format!("{s} s ago"),
        s @ 60..3600 => format!("{} min ago", s / 60),
        s => format!("{} h ago", s / 3600),
    }
}

pub fn from_plan(
    plan: &murdock_core::stack::MergePlan,
    infos: &[murdock_core::stack::BranchInfo],
    forge: &dyn murdock_core::forge::Forge,
) -> Data {
    use murdock_core::forge::{build_summary, unbuilt::not_older};
    let info = |b: &str| infos.iter().find(|i| i.branch == b);
    let reviews = |b: &str| -> Vec<Review> {
        info(b)
            .and_then(|i| i.pr.as_ref())
            .map(|pr| {
                pr.reviewers
                    .iter()
                    .map(|r| Review { approved: r.approved, changes_requested: r.changes_requested })
                    .collect()
            })
            .unwrap_or_default()
    };
    let said = |summary: Option<(String, BuildState)>| match summary {
        Some((says, state)) => Builds::Some { says: says.into(), state },
        None => Builds::None,
    };
    let builds_of = |list: &[murdock_core::forge::Build]| said(build_summary(list));
    let read_builds = |b: &str| match info(b).and_then(|i| i.pr.as_ref()).map(|p| (p, forge.builds(p.id))) {
        Some((p, Ok(list))) => builds_of(&not_older(&list, p.source_commit.as_deref())),
        _ => Builds::None,
    };
    let title = |b: &str| -> SharedString {
        info(b).map(|i| i.title.clone()).unwrap_or_else(|| b.to_string()).into()
    };
    let pr_of = |b: &str| info(b).and_then(|i| i.pr.as_ref()).map(|p| p.id);
    let mut rows: Vec<Member> = plan
        .steps
        .iter()
        .map(|s| Member {
            pr: s.pr,
            title: title(&s.branch),
            merged: false,
            builds: said(s.builds_said()),
            reviews: reviews(&s.branch),
            blocker: None,
        })
        .collect();
    if let Some(stop) = &plan.stop {
        let pr = pr_of(&stop.branch);
        rows.push(Member {
            pr: pr.unwrap_or_default(),
            title: title(&stop.branch),
            merged: false,
            // The list may hold the pass of a commit before.
            builds: match stop.why {
                murdock_core::stack::merge::Why::Unbuilt(_) => Builds::None,
                _ => read_builds(&stop.branch),
            },
            reviews: reviews(&stop.branch),
            blocker: Some(stop.reason().into()),
        });
    }
    for w in &plan.waiting {
        rows.push(Member {
            pr: w.pr.unwrap_or_default(),
            title: title(&w.branch),
            merged: false,
            builds: read_builds(&w.branch),
            reviews: reviews(&w.branch),
            blocker: w.why.as_ref().map(|y| y.describe().into()),
        });
    }
    let how = match (plan.one_request, &plan.note) {
        (true, _) => format!("{} · one merge", plan.strategy.label()),
        (false, Some(_)) => "rebase".to_string(),
        (false, None) => plan.strategy.label().to_string(),
    };
    Data { trunk: plan.trunk.clone().into(), how: how.into(), read: Read::Loading, rows }
}

pub fn from_rows(trunk: &str, chain: &[murdock_core::stack::BranchInfo]) -> Data {
    Data {
        trunk: trunk.to_string().into(),
        how: "".into(),
        read: Read::Loading,
        rows: chain
            .iter()
            .map(|i| Member {
                pr: i.pr.as_ref().map(|p| p.id).unwrap_or_default(),
                title: i.title.clone().into(),
                merged: false,
                builds: Builds::Loading,
                reviews: Vec::new(),
                blocker: None,
            })
            .collect(),
    }
}

pub const W: f32 = 440.;

#[derive(Debug, Clone)]
pub struct Data {
    pub trunk: SharedString,
    pub how: SharedString,
    pub read: Read,
    pub rows: Vec<Member>,
}

#[derive(Debug, Clone)]
pub enum Read {
    Fresh(SharedString),
    Refreshing(SharedString),
    Loading,
    /// The host or git gave no answer. The next hover asks again.
    Failed,
}

#[derive(Debug, Clone)]
pub struct Member {
    pub pr: u64,
    pub title: SharedString,
    pub merged: bool,
    pub builds: Builds,
    pub reviews: Vec<Review>,
    pub blocker: Option<SharedString>,
}

#[derive(Debug, Clone)]
pub enum Builds {
    Loading,
    None,
    Some { says: SharedString, state: BuildState },
}

#[derive(Debug, Clone)]
pub struct Review {
    pub approved: bool,
    pub changes_requested: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Ready,
    Waiting,
    Blocked,
    Unknown,
}

impl Verdict {
    fn tone(self) -> Tone {
        match self {
            Verdict::Ready => Tone::Success,
            Verdict::Waiting => Tone::Warning,
            Verdict::Blocked => Tone::Danger,
            Verdict::Unknown => Tone::Neutral,
        }
    }
}

fn verdict(m: &Member) -> Verdict {
    let builds = match &m.builds {
        Builds::Loading => return Verdict::Unknown,
        Builds::None => BuildState::Passed,
        Builds::Some { state, .. } => *state,
    };
    if m.blocker.is_some() || builds == BuildState::Failed || m.reviews.iter().any(|r| r.changes_requested) {
        return Verdict::Blocked;
    }
    if builds != BuildState::Passed || !m.reviews.iter().any(|r| r.approved) {
        return Verdict::Waiting;
    }
    Verdict::Ready
}

/// What is on it. `ui::raised` is what it stands on.
pub fn card(t: &Theme, data: &Data) -> Div {
    let merged = data.rows.iter().filter(|m| m.merged).count();
    let open: Vec<&Member> = data.rows.iter().filter(|m| !m.merged).collect();
    let (loading, failed) = (matches!(data.read, Read::Loading), matches!(data.read, Read::Failed));

    let mut el = div().w(px(W)).flex().flex_col().p_1();

    el = el.child(head(t, data, open.len()));
    if merged > 0 {
        el = el.child(merged_line(t, merged, !open.is_empty()));
    }
    let stop = open.iter().position(|m| verdict(m) == Verdict::Blocked);
    for (k, m) in open.iter().enumerate() {
        let above_stop = stop.is_some_and(|s| k > s);
        el = el.child(row(t, m, merged > 0 || k > 0, k + 1 < open.len(), above_stop, (loading, failed)));
    }
    el.child(rule(t)).child(foot(t, data, &open, stop))
}

fn head(t: &Theme, data: &Data, n: usize) -> Div {
    let when = |w: &SharedString| div().typeset(t, Role::MetaFaint).child(select::label(format!("read {w}")));
    let reading = || div().typeset(t, Role::Meta).child(shimmer("reading", t.text_placeholder, t.text_muted));
    let fresh = match &data.read {
        Read::Fresh(w) => div().child(when(w)),
        Read::Refreshing(w) => div().flex().items_center().gap_1().child(when(w)).child(reading()),
        Read::Loading => div().child(reading()),
        Read::Failed => div().typeset(t, Role::MetaFaint).child(select::label("not read")),
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .pt_1p5()
        .pb_1()
        .child(
            div()
                .flex_1()
                .typeset(t, Role::Body)
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(select::read(format!("{n} to land on {}", data.trunk))),
        )
        .child(div().typeset(t, Role::Meta).child(select::read(data.how.clone()).beside()))
        .child(div().typeset(t, Role::MetaFaint).child("·"))
        .child(fresh)
}

fn merged_line(t: &Theme, n: usize, more: bool) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .child(stop(t, Tone::Purple.color(t), true, false, more))
        .child(div().typeset(t, Role::SmallMuted).child(select::label(format!("{n} merged"))))
}

fn row(t: &Theme, m: &Member, up: bool, down: bool, waits: bool, (loading, failed): (bool, bool)) -> Div {
    let v = verdict(m);
    let ink = if waits { t.text_placeholder } else { v.tone().color(t) };
    let title_role = if waits { Role::SmallMuted } else { Role::Small };
    let line = div()
        .flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .child(div().flex_none().typeset(t, Role::MetaFaint).child(select::read(format!("#{}", m.pr))))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .typeset(t, title_role)
                .child(select::read(m.title.clone()).beside()),
        )
        .when(!failed, |line| {
            line.child(builds(t, &m.builds, loading)).child(reviews(t, &m.reviews, loading))
        });
    let why: Option<(SharedString, Hsla)> = match (&m.blocker, waits) {
        (Some(b), _) => Some((b.clone(), Tone::Danger.color(t))),
        (None, true) => Some(("waits on the one under it".into(), t.text_placeholder)),
        (None, false) => None,
    };
    div()
        .flex()
        .gap_2()
        .px_2()
        .rounded_md()
        .hover(|s| s.bg(t.ghost_hover))
        .child(stop(t, ink, v == Verdict::Ready && !waits, up, down))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .justify_center()
                // grid: a row is as tall as a stop, so the rail runs straight through.
                .min_h(px(STOP_H))
                .child(line)
                .children(
                    why.map(|(w, c)| {
                        div().pb_1().typeset(t, Role::Small).text_color(c).child(select::read(w))
                    }),
                ),
        )
}

fn builds(t: &Theme, b: &Builds, loading: bool) -> Div {
    let el = div().flex_none().flex().items_center().gap_1();
    match b {
        Builds::Loading => el.child(placeholder(t, 14.)),
        _ if loading => el.child(placeholder(t, 14.)),
        Builds::None => el.typeset(t, Role::SmallMuted).child(select::label("no builds")),
        Builds::Some { state: BuildState::Passed, .. } => {
            el.child(icon::draw(Icon::Passed, Tone::Success.color(t)).size(px(icon::SIZE_SM)))
        }
        Builds::Some { says, state } => {
            use crate::app::detail::side::{build_icon, build_tone};
            let c = build_tone(*state).color(t);
            el.child(icon::draw(build_icon(*state), c).size(px(icon::SIZE_SM))).child(
                div()
                    .typeset(t, Role::Small)
                    .text_color(c)
                    .whitespace_nowrap()
                    .child(select::label(says.clone())),
            )
        }
    }
}

fn reviews(t: &Theme, rs: &[Review], loading: bool) -> Div {
    // grid: a column as wide as its longest words, so the build words line up.
    let el = div().w(px(REVIEWS_W)).flex_none().flex().items_center().justify_end().whitespace_nowrap();
    if loading {
        return el.child(placeholder(t, 16.));
    }
    let approved = rs.iter().filter(|r| r.approved).count();
    let (says, c) = match (rs.len(), rs.iter().any(|r| r.changes_requested)) {
        (0, _) => ("no review".to_string(), t.text_muted),
        (_, true) => ("changes requested".to_string(), Tone::Danger.color(t)),
        (n, false) if approved == n => {
            (if n == 1 { "approved".to_string() } else { format!("{n} approved") }, t.text)
        }
        (n, false) => (format!("{approved} of {n} approved"), t.text_muted),
    };
    el.typeset(t, Role::Small).text_color(c).child(select::label(says))
}

fn foot(t: &Theme, data: &Data, open: &[&Member], stop: Option<usize>) -> Div {
    let (says, c) = match (&data.read, stop) {
        (Read::Loading, _) => ("Reading builds and reviews…".to_string(), t.text_muted),
        (Read::Failed, _) => {
            ("Builds and reviews could not be read. Point at Merge again to retry.".to_string(), t.error)
        }
        (_, None) if open.iter().all(|m| verdict(m) == Verdict::Ready) => {
            (format!("All {} ready. Merge opens the preview.", open.len()), Tone::Success.color(t))
        }
        (_, None) => (
            "Nothing blocks it; some are still waiting on builds or a review.".to_string(),
            Tone::Warning.color(t),
        ),
        (_, Some(0)) => (format!("Stops at #{}: nothing lands yet.", open[0].pr), Tone::Danger.color(t)),
        (_, Some(s)) => (
            format!("{} of {} would land; it stops at #{}.", s, open.len(), open[s].pr),
            Tone::Warning.color(t),
        ),
    };
    div()
        .px_2()
        .pt_0p5()
        .pb_1()
        .typeset(t, Role::Body)
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(c)
        .child(select::read(says))
}

fn placeholder(t: &Theme, w: f32) -> Div {
    // grid: a placeholder the height of the meta text it stands in for.
    skeleton_block_at(t, "stack-card").w(px(w)).h(px(10.)).rounded_sm()
}

fn rule(t: &Theme) -> Div {
    crate::rule::line(crate::rule::Along::Across, crate::rule::Parts::InCard)
        .mx_2()
        .my_1()
        .bg(t.border_variant)
}

fn stop(t: &Theme, ink: Hsla, filled: bool, up: bool, down: bool) -> Div {
    // grid: a stop is a dot on the stack's spine.
    let spine = || crate::rule::line(crate::rule::Along::Down, crate::rule::Parts::Spine);
    let rail = |on: bool| spine().flex_1().when(on, |d| d.bg(t.text_placeholder.opacity(0.5)));
    let dot = div()
        .size(px(8.))
        .flex_none()
        .rounded_full()
        .when(filled, |d| d.bg(ink))
        .when(!filled, |d| d.border_1().border_color(ink));
    div()
        .w(px(STOP_W))
        .min_h(px(STOP_H))
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        // grid: the rail above the dot is half a line, so the dot sits on the row's first line
        // however many lines the row has.
        .child(div().h(px((STOP_H - 8.) / 2.)).flex_none().flex().justify_center().child(rail(up).h_full()))
        .child(dot)
        .child(rail(down))
}

// glyph: the rail's column, as wide as its dot with room either side.
const STOP_W: f32 = 10.;
// grid: a row of small text with its padding.
const STOP_H: f32 = 26.;
// grid: "changes requested" at the small size.
const REVIEWS_W: f32 = 108.;

#[cfg(test)]
mod tests {
    use super::*;

    fn held(target: &str) -> Option<Held> {
        Some(Held { repo: 0, target: target.into(), data: None, read_at: None, reading: true })
    }

    #[test]
    fn an_answer_lands_on_the_card_that_asked() {
        let mut card = held("b");
        land(&mut card, (0, "a"), Ok(from_rows("main", &[])));
        let h = card.as_ref().unwrap();
        assert!(h.data.is_none() && h.reading, "it is another stack's");
        land(&mut card, (0, "b"), Ok(from_rows("main", &[])));
        assert!(card.unwrap().data.is_some());
    }

    #[test]
    fn a_card_that_could_not_be_read_says_so_and_is_asked_again() {
        let mut card = held("a");
        land(&mut card, (0, "a"), Err(anyhow::anyhow!("no network")));
        let h = card.unwrap();
        assert!(!matches!(h.shown(|| from_rows("main", &[])).read, Read::Loading));
        assert!(h.read_at.is_none(), "nothing was read");
    }
}
