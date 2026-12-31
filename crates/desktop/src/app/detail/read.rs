use crate::off::Off;
use crate::select;
use crate::typo::{Role, Size, Typeset};
use crate::{
    app::{Load, Main, OrGone, guess::Landing, menu::MenuFor, plural, runner::OpKind, tabs::DetailKey},
    change::Change,
    icon::{self, Icon},
    markdown::Block,
    page, scroll,
    theme::{DESCRIPTION_LINE, FONT_PAGE, FONT_PROSE, Theme},
    ui::{Tips, Tone, button, dot},
};
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Div, FontWeight, MouseButton, ScrollEvent, Stateful, div, px};
use murdock_core::forge::unbuilt::Unbuilt;
use murdock_core::forge::{
    Build, BuildState, ErrorKind, PrState, PullRequest,
    rules::{Answer, Check, Judged, MergeRules, Rule, Standing, Word},
};
use murdock_core::git::Unfinished;
use murdock_core::stack::BranchState;
use murdock_core::text::capital;
use murdock_core::trace::timed;
use std::borrow::Cow;

/// Over the head, between the text, the list under it and the threads, and under the last of them.
pub(in crate::app) const TOP: f32 = 24.;
const PART_GAP: f32 = 40.;
pub(in crate::app) const END: f32 = 72.;
const RULES_HELD_MOST: usize = 24;
/// The title's line.
pub(super) const TITLE_LINE: f32 = FONT_PAGE * 1.25;
/// A line of where it stands, under the title.
const STATUS_LINE: f32 = crate::theme::FONT_UI * 1.6;

pub(in crate::app) const READY: &str = "Ready to merge";
const TOKEN_REFUSED: &str = "The host refused the token";
const NO_ANSWER: &str = "The host does not answer";
pub(in crate::app) const CHECKING: &str = "Checking whether it can merge";
/// How often a host that has not caught up with a write is asked again, and after how long at first.
const LATE_MOST: u32 = 3;
const LATE_FIRST: std::time::Duration = std::time::Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq)]
pub(in crate::app) struct Verdict {
    pub says: String,
    pub tone: Tone,
    /// It says how many builds fail, so the status line says nothing more of them.
    pub names_failed_builds: bool,
}

impl Verdict {
    fn plain(says: impl Into<String>, tone: Tone) -> Self {
        Verdict { says: says.into(), tone, names_failed_builds: false }
    }
}

pub(in crate::app) fn verdict(rules: &Judged, base: &str, builds: &[Build]) -> Verdict {
    let mut blocking: Vec<&Check> = rules.blocking().collect();
    if blocking.is_empty() {
        let unknown: Vec<String> = rules
            .checks
            .iter()
            .filter(|c| c.standing == Standing::Unknown)
            .map(|c| lower_first(&c.says()))
            .collect();
        if !unknown.is_empty() {
            return Verdict::plain(capital(&unknown.join(", ")), Tone::Neutral);
        }
        return Verdict::plain(READY, Tone::Success);
    }
    blocking.sort_by_key(|c| match c.rule {
        Rule::Conflicts => 0,
        Rule::Builds => 1,
        _ => 2,
    });
    let all_in = |c: &Check, states: &[BuildState]| -> Option<usize> {
        let is = |b: &&Build| states.contains(&b.state);
        let n = match c.about.is_empty() {
            true => builds.iter().filter(is).count(),
            false => match c.about.iter().all(|name| builds.iter().filter(is).any(|b| &b.name == name)) {
                true => c.about.len(),
                false => 0,
            },
        };
        (n > 0).then_some(n)
    };
    let why: Vec<String> = blocking
        .iter()
        .map(|c| {
            match (&c.rule, c.standing, c.needs) {
                (Rule::Conflicts, Standing::Unmet, _) => Some(format!("conflicts with {base}")),
                (Rule::Builds, Standing::Waiting, _) => {
                    all_in(c, &[BuildState::Running]).map(|n| format!("{n} build{} running", plural(n)))
                }
                (Rule::Builds, Standing::Unmet, _) => all_in(c, &[BuildState::Failed, BuildState::Stopped])
                    .map(|n| format!("{n} build{} failing", plural(n))),
                (Rule::Approvals, Standing::Unmet, Some((need, have))) => {
                    Some(format!("{have} of {need} approval{}", plural(need as usize)))
                }
                _ => None,
            }
            .unwrap_or_else(|| lower_first(&c.says()))
        })
        .collect();
    let names_failed_builds = blocking.iter().any(|c| {
        c.rule == Rule::Builds
            && c.standing == Standing::Unmet
            && all_in(c, &[BuildState::Failed, BuildState::Stopped]).is_some()
    });
    let word = rules.word();
    let tone = match word {
        Word::Blocked => Tone::Danger,
        Word::Waiting => Tone::Warning,
        Word::Ready | Word::Unknown => {
            return Verdict { says: capital(&why.join(", ")), tone: Tone::Neutral, names_failed_builds };
        }
    };
    Verdict { says: format!("{} · {}", word.says(), why.join(", ")), tone, names_failed_builds }
}

fn lower_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(f) => f.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::app) struct Cut {
    pub keep: usize,
    pub says: String,
}

/// About how tall a block is, without the gap over it.
fn block_h(b: &Block, width: f32) -> f32 {
    let per_line = |indent: f32, text: &str| {
        let fits = ((width - indent) / (FONT_PROSE * 0.52)).max(8.);
        let lines = text.lines().map(|l| (l.chars().count() as f32 / fits).ceil().max(1.)).sum::<f32>();
        lines.max(1.) * DESCRIPTION_LINE
    };
    match b {
        Block::Heading { level, .. } => match level {
            1 => 26.,
            2 => 22.,
            _ => 20.,
        },
        Block::Paragraph(p) => per_line(0., &p.text),
        Block::Item { under, text, .. } => per_line(22. * (under.len() as f32 + 1.), &text.text),
        Block::Quote(p) => per_line(12., &p.text),
        Block::Code(p) => p.text.lines().count().max(1) as f32 * 18. + 16.,
        Block::Diagram(_) => 320.,
        Block::Table { table, .. } => (table.rows.len() + 1) as f32 * 40.,
        Block::Picture { .. } => 240.,
        Block::Rule => 8.,
    }
}

/// What a description has of a window's height before the rest of it is behind a link.
fn most_of(window_h: f32) -> f32 {
    window_h * if window_h > 1100. { 0.62 } else { 0.46 }
}

/// The least that is hidden: a link that brings a line or two is not worth its press.
const HIDES: f32 = 160.;

/// Where a long description ends: between two blocks, never through one. `lines` says which blocks are one
/// line here, as what they show stands among the artifacts.
pub(in crate::app) fn cut(
    blocks: &[Block],
    lines: &dyn Fn(usize) -> bool,
    width: f32,
    window_h: f32,
) -> Option<Cut> {
    let most = most_of(window_h);
    let mut ends = Vec::with_capacity(blocks.len() + 1);
    ends.push(0.);
    let (mut starts, mut last) = (Vec::with_capacity(blocks.len()), None);
    for (i, b) in blocks.iter().enumerate() {
        let line = lines(i);
        let top = ends[i] + super::head::text_gap(last, b, line);
        starts.push(top);
        ends.push(top + if line { super::artifacts::MENTION_H } else { block_h(b, width) });
        last = Some((b, line));
    }
    let total = *ends.last()?;
    if total <= most + HIDES {
        return None;
    }
    let over = (0..blocks.len()).find(|&i| ends[i + 1] > most)?;
    // What begins in the upper part stands whole, but for a text that runs on and on.
    let words = matches!(blocks[over], Block::Paragraph(_) | Block::Item { .. } | Block::Quote(_));
    let whole = starts[over] < most * 0.67 && (!words || ends[over + 1] <= most + HIDES);
    let mut keep = if whole || over == 0 { over + 1 } else { over };
    // A chart is there to be seen at a glance, so the first is never behind the link.
    let chart = blocks.iter().position(|b| matches!(b, Block::Diagram(_)));
    keep = chart.map_or(keep, |at| keep.max(at + 1));
    // Nothing is left to announce what is hidden.
    let announces = |b: &Block| match b {
        Block::Heading { .. } => true,
        Block::Paragraph(text) => text.text.trim_end().ends_with(':'),
        _ => false,
    };
    while keep > 1 && keep < blocks.len() && announces(&blocks[keep - 1]) {
        keep -= 1;
    }
    if total - ends[keep] < HIDES {
        return None;
    }
    let hidden = &blocks[keep..];
    let items = hidden
        .iter()
        .take_while(|b| !matches!(b, Block::Heading { .. }))
        .filter(|b| matches!(b, Block::Item { depth: 0, .. }))
        .count();
    let mut parts: Vec<String> = Vec::new();
    if items > 0 {
        parts.push(format!("{items} more item{}", plural(items)));
    }
    parts.extend(hidden.iter().filter_map(|b| match b {
        Block::Heading { text, .. } => Some(text.text.to_string()),
        _ => None,
    }));
    let tables = hidden.iter().filter(|b| matches!(b, Block::Table { .. })).count();
    if tables > 0 {
        parts.push(format!("{tables} table{}", plural(tables)));
    }
    let charts = hidden.iter().filter(|b| matches!(b, Block::Diagram(_))).count();
    if charts > 0 {
        parts.push(format!("{charts} diagram{}", plural(charts)));
    }
    let says = match parts.is_empty() {
        true => "Full description".to_string(),
        false => format!("Full description · {}", parts.join(", ")),
    };
    Some(Cut { keep, says })
}

pub(in crate::app) fn text_link(
    t: &Theme,
    id: &'static str,
    says: impl Into<gpui::SharedString>,
    mark: Option<Icon>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .cursor_pointer()
        .whitespace_nowrap()
        .text_color(t.text_accent)
        .hover(|s| s.underline())
        .child(says.into())
        .children(mark.map(|m| icon::draw(m, t.text_accent).size(px(icon::SIZE_SM))))
}

/// `stands`: the host's answer is of now. One that is not keeps its row, in no colour of a verdict.
fn rule_row(t: &Theme, ix: usize, c: &Check, stands: bool) -> Stateful<Div> {
    let checked = !stands && c.rule != Rule::Draft;
    let (tone, says) = match c.standing {
        _ if checked => (Tone::Neutral, "Being checked again"),
        Standing::Met => (Tone::Success, "Met"),
        Standing::Waiting => (Tone::Warning, "Waiting: it settles by itself"),
        Standing::Unmet if c.blocks && c.own_word() == Word::Waiting => {
            (Tone::Warning, "Waiting: nothing here has to be fixed")
        }
        Standing::Unmet if c.blocks => (Tone::Danger, "Not met"),
        Standing::Unmet => (Tone::Warning, "Not met; the host merges it anyway"),
        Standing::Unknown => (Tone::Neutral, "The host could not say"),
    };
    super::side::Line::new(select::read(c.says()))
        .mark(dot(tone.color(t)))
        .wrap()
        .draw(t, ("rule", ix))
        .when(checked, |d| d.text_color(t.text_muted))
        .tip(says)
}

// grid: about "+45 -0" and "2 commits".
const SIZE_W: f32 = 44.;
const COMMITS_W: f32 = 76.;

impl Main {
    /// Asks the host for the artifacts it keeps of a pull request: as the page is opened, beside the read of
    /// it, so the two land together, and again whenever it is read again.
    pub(in crate::app) fn read_artifacts(&mut self, key: DetailKey, cx: &mut Context<Self>) {
        if !self.asks_for_artifacts(&key) || self.reading.arts.asking.as_ref() == Some(&key) {
            return;
        }
        let DetailKey::Pr { repo, id } = key else { return };
        let Some(session) = self.repos.session(repo) else { return };
        self.reading.arts.asking = Some(key.clone());
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .off(move || {
                    timed(format!("artifacts #{id}"), || session.forge.artifacts(id))
                        .map(crate::change::shown_artifacts)
                })
                .await;
            this.update(cx, |this, cx| {
                this.reading.arts.asking.take_if(|asked| *asked == key);
                this.reading.arts.early = Some((key.clone(), read));
                if this.land_artifacts(&key) && this.reading.detail_key.as_ref() == Some(&key) {
                    this.reveal_pending(cx);
                }
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Gives what was read to its page, where that landed. Otherwise it waits for it.
    pub(in crate::app) fn land_artifacts(&mut self, key: &DetailKey) -> bool {
        if self.reading.rereading.as_ref() == Some(key) {
            return false;
        }
        let shown = match self.reading.detail_key.as_ref() == Some(key) {
            true => self.reading.detail.as_mut().map(|read| &mut read.state),
            false => self.tabs.iter_mut().find(|t| t.key == *key).map(|t| &mut t.read.state),
        };
        let Some(Load::Ready(c)) = shown else { return false };
        let Some((_, read)) = self.reading.arts.early.take_if(|(of, _)| of == key) else { return false };
        match read {
            Ok(all) => (c.artifacts, c.artifacts_unread) = (Some(all), None),
            Err(e) => {
                tracing::warn!(target: "murdock::ui", "artifacts of {}: {e:#}", key.target());
                c.artifacts_unread = Some(format!("{e:#}"));
            }
        }
        true
    }

    /// The host's answer about `id` of `repo`, as last given, whether or not it still stands.
    pub(in crate::app) fn rules_held(&self, repo: usize, id: u64) -> Option<&crate::app::state::RulesHeld> {
        self.reading.rules.iter().find(|(k, _)| *k == (repo, id)).map(|(_, h)| h)
    }

    pub(in crate::app) fn rules_held_mut(
        &mut self,
        repo: usize,
        id: u64,
    ) -> Option<&mut crate::app::state::RulesHeld> {
        self.reading.rules.iter_mut().find(|(k, _)| *k == (repo, id)).map(|(_, h)| h)
    }

    /// Whether the host has said it, or is being asked, and nothing done here since made that old. Whoever shows it
    /// asks `rules_stand` as well.
    pub(in crate::app) fn rules_known_of(&self, repo: usize, id: u64) -> bool {
        let Some(h) = self.rules_held(repo, id) else { return false };
        let old = |a: &Answer| self.repos.session(repo).is_some_and(|s| a.is_old(s.forge.as_ref(), id));
        h.reading || h.answer.as_ref().is_some_and(|a| !old(a))
    }

    /// Whether the answer held about `pr`, as it is shown, is what the host says now: no write to it
    /// is on its way and `Answer::stands`.
    pub(in crate::app) fn rules_stand(&self, repo: usize, pr: &PullRequest) -> bool {
        let Some(answer) = self.rules_held(repo, pr.id).and_then(|h| h.answer.as_ref()) else { return false };
        !self.ops.kind_in(repo, OpKind::Host(pr.id))
            && self.repos.session(repo).is_none_or(|s| answer.stands(s.forge.as_ref(), pr))
    }

    /// Git found that `pr` conflicts with where it goes, which holds whatever the host says or has yet to. Git
    /// tried the branch as it is here on its parent here, so of any other commit or destination it says nothing.
    pub(in crate::app) fn clashes(&self, repo: usize, pr: &PullRequest) -> bool {
        let Some(info) = self.row_of_pr(repo, pr).filter(|_| pr.state == PrState::Open) else { return false };
        let tried = info.facts.head.as_deref().zip(pr.source_commit.as_deref());
        matches!(&info.state, BranchState::Unmergeable { onto } if *onto == pr.destination_branch)
            && info.parent.as_ref() == Some(&pr.destination_branch)
            && tried.is_some_and(|(here, there)| murdock_core::git::same_commit(here, there))
    }

    /// The row of `pr` itself: a stranger's may have the name of a branch here that is another's.
    pub(in crate::app) fn row_of_pr(
        &self,
        repo: usize,
        pr: &PullRequest,
    ) -> Option<&murdock_core::stack::BranchInfo> {
        let info = self.info_of(repo, &pr.source_branch)?;
        info.pr.as_ref().is_some_and(|own| own.id == pr.id).then_some(info)
    }

    /// The rules of `pr` to show, and whether they stand. Of ones that do not, whether it is a draft
    /// is what the pull request says. A conflict is one of them also where the host has no rules to tell.
    pub(in crate::app) fn rules_of(&self, repo: usize, pr: &PullRequest) -> Option<(Judged<'_>, bool)> {
        let held = self.rules_held(repo, pr.id).and_then(|h| h.answer.as_ref()?.rules.as_ref());
        let (stands, clashes) = (self.rules_stand(repo, pr), self.clashes(repo, pr));
        let own = |rules: MergeRules| match clashes {
            true => rules.with_conflict(),
            false => rules,
        };
        Some(match held {
            None if !clashes => return None,
            None => (Judged::of(Cow::Owned(own(MergeRules::default())), pr), true),
            Some(rules) if stands && !clashes => (rules.judged(pr), true),
            Some(rules) if stands => (Judged::of(Cow::Owned(own(rules.clone())), pr), true),
            Some(rules) => (Judged::of(Cow::Owned(own(rules.clone().with_draft(pr.draft))), pr), false),
        })
    }

    /// Asks the host again what the pull request in front takes to merge, where the answer held does
    /// not stand. Called after every write, as a page comes up and on every watch, so
    /// whatever made the answer old is followed, also where nobody here heard of it. Behind another window only a
    /// merge card that waits for the answer has it asked for.
    pub(crate) fn follow_rules(&mut self, cx: &mut Context<Self>) {
        if self.attended() || self.card_checks().is_some() {
            self.ask_old_rules(cx);
        }
    }

    /// The same wherever the window is, for after a write: a person who was refused can try again.
    pub(in crate::app) fn ask_old_rules(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.reading.detail_repo() else { return };
        let Some(Load::Ready(Change { pr: Some(pr), .. })) = self.reading.detail() else { return };
        let id = pr.id;
        if pr.state != PrState::Open || self.ops.kind_in(repo, OpKind::Host(id)) {
            return;
        }
        match self.rules_held(repo, id) {
            Some(h) if h.reading || h.again.is_some_and(|at| std::time::Instant::now() < at) => {}
            Some(h) if h.again.is_none() && self.rules_stand(repo, pr) => {}
            _ => self.ask_rules(repo, id, cx),
        }
    }

    pub(in crate::app) fn reads_rules(&self, repo: usize, id: u64) -> bool {
        self.rules_held(repo, id).is_some_and(|h| h.reading)
    }

    pub(in crate::app) fn ask_rules(&mut self, repo: usize, id: u64, cx: &mut Context<Self>) {
        let Some(session) = self.repos.session(repo) else { return };
        if self.rules_held(repo, id).is_none() {
            let front = self.reading.detail_repo().zip(self.reading.detail_pr());
            let held = &mut self.reading.rules;
            held.push(((repo, id), Default::default()));
            if held.len() > RULES_HELD_MOST
                && let Some(oldest) = held.iter().position(|(of, _)| Some(*of) != front)
            {
                held.remove(oldest);
            }
        }
        let shown = self.shown_pr(repo, id);
        let to_merge = self.running.merge_card_of(repo, id);
        let Some(h) = self.rules_held_mut(repo, id).filter(|h| !h.reading) else { return };
        h.reading = true;
        if let Some(answer) = &h.answer {
            let old = answer.is_old(session.forge.as_ref(), id);
            if old {
                h.late = 0;
            }
            // The pull request moved elsewhere, or the host had not caught up: nothing here dropped
            // what the cache keeps.
            if !old
                && (h.again.is_some() || shown.is_some_and(|pr| !answer.stands(session.forge.as_ref(), &pr)))
            {
                session.forge.invalidate_pr(id);
            }
        }
        cx.spawn(async move |this, cx| {
            let asked = session.clone();
            let ask = move || match to_merge {
                true => Answer::ask_to_merge(asked.git().ok(), asked.forge.as_ref(), id),
                false => Answer::ask(asked.forge.as_ref(), id),
            };
            let (pr, answer) = cx.background_executor().off(move || timed("merge rules", ask)).await;
            this.update(cx, |this, cx| {
                if !this.repos.session(repo).is_some_and(|s| std::sync::Arc::ptr_eq(&s, &session)) {
                    return;
                }
                if let Some(pr) = &pr {
                    this.land(&session, [Landing::Read(pr)]);
                }
                let shown = this.shown_pr(repo, id).or(pr);
                let Some(h) = this.rules_held_mut(repo, id) else { return };
                h.settle(answer, shown.as_ref(), session.forge.as_ref());
                this.fit_merge_strategy(repo, id);
                // The card came up while the page was asking, which reads no builds.
                if !to_merge && this.running.merge_card_of(repo, id) {
                    this.ask_rules(repo, id, cx);
                }
                // A write ended while the host was asked, and could not ask itself.
                match this.rules_known_of(repo, id) {
                    true => this.follow_rules(cx),
                    false => this.ask_old_rules(cx),
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    /// The pull request `id` of `repo` as a page of it shows it.
    pub(in crate::app) fn shown_pr(&self, repo: usize, id: u64) -> Option<PullRequest> {
        let front = self.reading.detail_key.as_ref().zip(self.reading.detail());
        let tabs = self.tabs.iter().map(|t| (&t.key, &t.read.state));
        front.into_iter().chain(tabs).find_map(|(key, load)| match load {
            Load::Ready(Change { pr: Some(pr), .. }) if key.repo() == repo && pr.id == id => Some(pr.clone()),
            _ => None,
        })
    }

    fn flip_met_rules(&mut self, cx: &mut Context<Self>) {
        if let (Some(repo), Some(id)) = (self.reading.detail_repo(), self.reading.detail_pr())
            && let Some(h) = self.rules_held_mut(repo, id)
        {
            h.met_open = !h.met_open;
        }
        crate::frames::notify(cx);
    }

    pub(in crate::app) fn set_builds(
        &mut self,
        (builds, unbuilt): (Vec<Build>, Option<Unbuilt>),
        cx: &mut Context<Self>,
    ) {
        if let Some(key) = self.reading.detail_repo().zip(self.reading.detail_pr()) {
            self.home.builds.heard(key, &builds, cx.background_executor().now());
        }
        let Some(Load::Ready(c)) = self.reading.detail_mut() else { return };
        (c.builds, c.unbuilt) = (builds, unbuilt);
        let id = c.pr.as_ref().map(|p| p.id);
        if let (Some(id), Some(session)) =
            (id, self.reading.detail_repo().and_then(|repo| self.repos.session(repo)))
        {
            session.forge.forget_builds(id);
        }
        self.follow_rules(cx);
    }

    /// The rules the read page shows of an open pull request, and whether they stand.
    pub(super) fn rules_known(&self, c: &Change) -> Option<(Judged<'_>, bool)> {
        let pr = c.pr.as_ref().filter(|p| p.state == PrState::Open)?;
        self.rules_of(self.reading.detail_repo()?, pr)
    }

    /// `rules_known`, where they are what the host says now.
    fn rules_now(&self, c: &Change) -> Option<Judged<'_>> {
        self.rules_known(c).and_then(|(rules, stands)| stands.then_some(rules))
    }

    /// The read page's column as it scrolls, `inner` being `measure` wide, and the page's bar. The
    /// box has room past the text on both sides for the description's box, which its clip would
    /// cut, and the bar stands in that room at the right: beside the text, not over a table's end.
    pub(in crate::app) fn read_scroller(&self, inner: Div, measure: f32, t: &Theme) -> Div {
        let view = &self.reading.detail_view;
        let column = div()
            .id("overview")
            .flex()
            .flex_col()
            // grid: the room past the text.
            .w(px(measure + 2. * super::head::OUTSET))
            .px(px(super::head::OUTSET))
            .flex_none()
            .min_h_0()
            .overflow_y_hidden()
            .track_scroll(&view.overview)
            .child(inner);
        div()
            .relative()
            // grid: the room is taken back here, so the text stands where the page's column does.
            .mx(px(-super::head::OUTSET))
            .flex()
            .flex_none()
            .min_h_0()
            .child(scroll::page(column))
            .child(scroll::bar(t, &view.overview, scroll::PAGE_BAR))
    }

    /// The pull request's page: its head, its text and its threads under each other, and the list of where it
    /// stands right of them, or between the text and the threads where the room is less (`page::stand`).
    pub(in crate::app) fn render_read(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Div {
        if self.reading.artifact_fills()
            && let Some(filling) = self.artifact_filling(c, t, cx)
        {
            return filling.flex_1().bg(t.background);
        }
        let stand = self.reading.stand();
        let side = stand.beside.then(|| self.pr_side(c, t, cx).into_any_element());
        let under = (!stand.beside).then(|| self.list_under(c, &stand, t, cx));
        let says = !c.description.trim().is_empty() || self.pr_text_editable(c) || c.files == 0;
        let column = div()
            .flex()
            .flex_col()
            .gap(px(PART_GAP))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(super::side::SECTION_GAP))
                    .child(self.read_head(c, t, cx))
                    .children(self.artifacts_closed(stand.text, t, cx))
                    .children(says.then(|| self.read_text(c, stand.text, t, cx))),
            )
            .children(under)
            .children(self.threads_under(c, t, cx));
        let sheet = self.read_sheet(t, column, side).on_scroll(cx.listener(
            move |this, ev: &ScrollEvent, window, cx| {
                this.reading.detail_view.scroll_overview(ev, window.line_height());
                cx.stop_propagation();
                crate::frames::notify(cx);
            },
        ));
        self.beside_panel(sheet, Some(c), t, cx)
    }

    /// The page with the artifacts panel right of it, where that is open.
    fn beside_panel(&self, sheet: Div, c: Option<&Change>, t: &Theme, cx: &mut Context<Self>) -> Div {
        let panel = self.artifacts_panel(c, t, cx);
        div().flex().flex_1().min_h_0().bg(t.background).child(sheet.min_w_0()).children(panel)
    }

    /// The read page's frame, in the middle of its room. The page and its skeleton are both set in it, so a
    /// read landing fills the skeleton in without moving it.
    fn read_sheet(&self, t: &Theme, column: Div, side: Option<AnyElement>) -> Div {
        let stand = self.reading.stand();
        let column = column.pt(px(TOP)).pb(px(END));
        div().relative().flex().justify_center().flex_1().min_h_0().bg(t.background).child(
            div()
                .flex()
                .flex_none()
                .min_h_0()
                .w(px(stand.frame()))
                .gap(px(page::SIDE_GAP))
                .child(self.read_scroller(column, stand.text, t))
                .children(side),
        )
    }

    /// The read page's head, loading or loaded alike: the crumb, the title, where it stands (where it
    /// is open). One set of slots, so a read landing fills them in and moves nothing.
    pub(super) fn head_of(
        crumb: Div,
        title: AnyElement,
        status: Option<Div>,
        newer: Option<Div>,
    ) -> Stateful<Div> {
        let page = select::Page::new(select::column::FACTS);
        div()
            .id("change-head")
            .flex()
            .flex_col()
            .gap_2()
            .child(page.reads(crumb))
            .child(title)
            .children(status.map(|s| page.reads(s)))
            .children(newer.map(|n| page.reads(n)))
    }

    /// The crumb's row: where the change is, then its facts. As tall as a pill whether it holds one
    /// or not, the tallest fact it can hold. The number stays beside the names: facts go to the next line,
    /// and names too long for one are cut.
    pub(super) fn crumb_row(t: &Theme, at: Option<String>, names: Option<AnyElement>) -> Div {
        // Where it is, in the list's own words and weight: the number is meta, not a link or a heading.
        let at = at.map(|at| div().typeset(t, Role::Meta).flex_none().child(select::read(at)));
        let whole = div().flex().items_center().gap_x_3().min_w_0().max_w_full();
        let whole = whole.debug_selector(|| "crumb".into());
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .gap_y_1()
            .min_h(px(crate::ui::PILL_H))
            .type_size(Size::Meta)
            .child(whole.children(at).children(names))
    }

    /// Branch names as the crumb sets them, "a → b": where they do not fit, each is cut and none goes.
    pub(super) fn crumb_names(t: &Theme, names: &str) -> Div {
        let row = div().flex().gap_x_2().min_w_0().font_family(crate::theme::mono()).text_color(t.text_muted);
        names.split(" → ").enumerate().fold(row, |row, (ix, name)| {
            let arrow = (ix > 0).then(|| div().flex_none().child(select::read("→").beside().pressed()));
            let name = select::read(name.to_string()).beside().pressed();
            row.children(arrow).child(div().min_w_0().truncate().child(name))
        })
    }

    /// The change's number, once it has one: the window's strip names its repository.
    pub(super) fn crumb_at(&self, id: Option<u64>) -> Option<String> {
        Some(format!("#{}", id?))
    }

    /// The page's title, as every page of the app sets one: the page step, semibold.
    pub(super) fn title_type(el: Div) -> Div {
        el.type_size(Size::Page).line_height(px(TITLE_LINE)).font_weight(FontWeight::SEMIBOLD)
    }

    /// Where it stands, in running text: the state's colour on its dot alone, the way the list marks
    /// a row, so the title stays the first thing read.
    fn status_row(t: &Theme, ink: gpui::Hsla, says: impl Into<gpui::SharedString>) -> Div {
        // One item of the row, so a long line wraps beside its dot and not under it.
        let says = div().min_w_0().font_weight(FontWeight::MEDIUM).child(select::read_ticked(says));
        let mark = div().h(px(STATUS_LINE)).flex().flex_none().items_center().child(dot(ink));
        let line = div().flex().gap_x_2().min_w_0().max_w_full().child(mark).child(says);
        div().flex().flex_wrap().gap_x_2().typeset(t, Role::Body).line_height(px(STATUS_LINE)).child(line)
    }

    /// A page's head before its read lands, in the page's own slots (`head_of`): the crumb and the
    /// title as the list knows them, or a bar for each in the box its text will take. `stands` is
    /// whether the page will say where the change stands under its title, and `reading` whether the rest is on its way.
    pub(super) fn known_head(
        &self,
        known: Option<&super::overview::Known>,
        measure: f32,
        stands: bool,
        reading: bool,
        newer: Option<Div>,
        t: &Theme,
    ) -> Stateful<Div> {
        let bar = |w: f32, h: f32| crate::ui::skeleton_block_at(t, "change").h(px(h)).w(gpui::relative(w));
        // glyph: a bar as tall as its text's letters, in a box the height of the text's own line.
        let line = |el: Div, w: f32, size: f32| el.flex().items_center().child(bar(w, (size * 0.8).round()));
        let id = match &self.reading.detail_key {
            Some(DetailKey::Pr { id, .. }) => Some(*id),
            _ => None,
        };
        let names = known.map(|k| Self::crumb_names(t, &k.branches).into_any_element());
        let crumb = Self::crumb_row(t, self.crumb_at(id), names);
        let crumb = match known {
            Some(k) => {
                // The size and the commits go on a line of their own where the names are long: so do their bars.
                let coming = |w: f32| {
                    crate::ui::skeleton_block_at(t, "change")
                        .flex_none()
                        .h(px(8.))
                        .w(px(w))
                        .debug_selector(|| "coming".into())
                };
                let author = div().typeset(t, Role::Meta).child(select::read(k.author.clone()).beside());
                crumb
                    .child(author)
                    .children(reading.then(|| coming(SIZE_W)))
                    .children(reading.then(|| coming(COMMITS_W)))
            }
            None => line(crumb.w(px(measure)), 0.4, crate::theme::FONT_XS),
        };
        let title = match known {
            Some(k) => Self::title_type(div()).text_color(t.text).child(select::read(k.title.clone())),
            None => line(Self::title_type(div()).h(px(TITLE_LINE)), 0.6, FONT_PAGE),
        };
        let title = title.debug_selector(|| "known-title".into());
        // Where it stands waits for the builds and the rules: its line is held by a space.
        let status = stands.then(|| {
            Self::status_row(t, t.skeleton(), "\u{a0}").child(bar(0.3, (crate::theme::FONT_UI * 0.8).round()))
        });
        Self::head_of(crumb, title.into_any_element(), status, newer)
    }

    /// The description's first lines before the read lands, as the list knows them, or a bar for
    /// each: every one in the description's own line.
    pub(super) fn known_lines(known: Option<&super::overview::Known>, t: &Theme) -> Vec<AnyElement> {
        let bar = |w: f32, h: f32| crate::ui::skeleton_block_at(t, "change").h(px(h)).w(gpui::relative(w));
        let prose = |el: Div| el.type_size(Size::Prose).line_height(px(DESCRIPTION_LINE));
        match known {
            Some(k) if !k.lines.is_empty() => k
                .lines
                .iter()
                .map(|l| {
                    prose(div())
                        .text_color(t.text_muted)
                        .truncate()
                        .child(select::read(l.clone()))
                        .into_any_element()
                })
                .collect(),
            _ => [1., 0.94, 0.62]
                .into_iter()
                .map(|w| {
                    // glyph: a bar as tall as the text's letters, in a box as tall as its line.
                    let bar = bar(w, (crate::theme::FONT_PROSE * 0.8).round());
                    prose(div()).h(px(DESCRIPTION_LINE)).flex().items_center().child(bar).into_any_element()
                })
                .collect(),
        }
    }

    /// The read page before its read lands: what the list knows of it set where the page puts it —
    /// the crumb, the title, the description's first lines — and a bar for each line only the read
    /// brings, each in the box its text will take.
    pub(in crate::app) fn read_skeleton(
        &self,
        known: Option<super::overview::Known>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let stand = self.reading.stand();
        let open = known.as_ref().is_none_or(|k| k.open);
        let declined = |k: &super::overview::Known| {
            k.pr.as_ref().is_some_and(|pr| pr.state.is_declined()) || k.state == Some(BranchState::Declined)
        };
        let stands = open || known.as_ref().is_some_and(declined);
        let newer = self.early().and_then(|c| self.newer_line(c, t, cx));
        let head = self.known_head(known.as_ref(), stand.text, stands, true, newer, t);
        // The page's own text, where the list has it: a preview of it would be laid out again as the read lands.
        let written = self.early().filter(|c| !c.description.trim().is_empty());
        let lines = match written {
            Some(c) => self.described(c, stand.text, t, cx),
            None => div().flex().flex_col().mt_2().children(Self::known_lines(known.as_ref(), t)),
        };
        let column = div()
            .flex()
            .flex_col()
            .gap(px(super::side::SECTION_GAP))
            .child(head)
            .children(self.artifacts_closed(stand.text, t, cx).map(super::early::still))
            .child(super::early::still(lines.debug_selector(|| "known-lines".into())));
        let side = stand.beside.then(|| {
            // Of an open one the list may not have them yet.
            let has = |c: &&Change| !open || c.pr.as_ref().is_some_and(|pr| !pr.reviewers.is_empty());
            let asked = match self.early().filter(has) {
                Some(c) => self.reviewers_group(c, t, cx),
                None => {
                    let lines = known.as_ref().map_or(1, |k| k.asked).max(1);
                    let bars = super::early::bars(t, lines, "change");
                    Some(super::side_group(t, "Reviewers").children(bars))
                }
            };
            let pr = matches!(self.reading.detail_key, Some(DetailKey::Pr { .. }));
            let rules = (pr && open && self.laid().rules > 0).then(|| self.rules_coming(t));
            let branch = known.as_ref().map(|k| k.branch.as_str());
            let stacked = self.reading.detail_repo().zip(branch);
            let stacked = stacked.filter(|(repo, branch)| self.chain_shown(*repo, branch).len() > 1);
            let (stack, rules) = match (stacked, self.early()) {
                (Some(_), Some(c)) => (self.stack_ladder(c, rules, t, cx), None),
                (Some((repo, branch)), None) => (self.stack_rail_with(repo, branch, rules, t, cx), None),
                (None, _) => (None, rules.map(|rows| super::side_group(t, "Merge rules").child(rows))),
            };
            let reviewers = asked.map(super::early::still);
            let groups = super::side::Groups { reviewers, stack, rules, ..self.groups_coming(pr && open, t) };
            div()
                .flex()
                .flex_col()
                .w(px(page::SIDE_W))
                .flex_none()
                .pt(px(TOP))
                .gap(px(super::side::SECTION_GAP))
                .type_size(Size::Small)
                .children(groups.in_order().map(|(_, group)| group))
                .into_any_element()
        });
        let sheet = self.read_sheet(t, column, side);
        self.beside_panel(sheet, None, t, cx)
    }

    fn read_head(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let raise = self.on_context(cx);
        let crumb = self.change_bits(c, t, cx).facts;
        let title = self.change_title(c, t, cx, Self::title_type).debug_selector(|| "page-title".into());
        let title = title.relative().child(self.title_ends());
        let head = Self::head_of(
            crumb,
            title.into_any_element(),
            self.verdict_line(c, t),
            self.newer_line(c, t, cx),
        );
        head.children(self.waiting_band(c, t, cx)).on_mouse_down(MouseButton::Right, move |ev, window, cx| {
            cx.stop_propagation();
            raise(&(MenuFor::Change, ev.position), window, cx)
        })
    }

    /// A page the host was silent about before it was ever read: what the list says of it, and that this is not all.
    /// Nothing on it is sent anywhere.
    pub(super) fn unread_page(
        &self,
        known: super::overview::Known,
        kind: ErrorKind,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let stand = self.reading.stand();
        let why = match self.reading.detail_repo() {
            _ if kind.is_credentials() => TOKEN_REFUSED,
            Some(repo) => self.why_not_read(repo),
            None => NO_ANSWER,
        };
        let state = known.state.as_ref().map(|state| {
            let read =
                self.reading.detail_repo().and_then(|repo| self.repos.get(repo)?.offline.as_ref()?.read_at);
            let read = read.map(|at| format!(" · read {}", crate::when::ago_secs(at)));
            let says = crate::app::list::state_says(state) + &read.unwrap_or_default();
            div().typeset(t, Role::Meta).child(select::read(says))
        });
        let says = format!("{why}. The rest of this page was never read, and comes when the host answers");
        let retry = button("retry-detail", "Retry")
            .small()
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.reload_detail(cx)));
        let says = Self::status_row(t, Tone::Warning.color(t), says).items_center().child(retry);
        let says = says.debug_selector(|| "never-read".into());
        let head =
            self.known_head(Some(&known), stand.text, false, false, None, t).children(state).child(says);
        let lines = (!known.lines.is_empty()).then(|| Self::known_lines(Some(&known), t));
        let column = div()
            .flex()
            .flex_col()
            .gap(px(super::side::SECTION_GAP))
            .child(head)
            .children(lines.map(|lines| div().flex().flex_col().children(lines)));
        let side = stand.beside.then(|| {
            let repo = self.reading.detail_repo();
            let stack = repo.and_then(|repo| self.stack_rail_with(repo, &known.branch, None, t, cx));
            let side = div().flex().flex_col().w(px(page::SIDE_W)).flex_none().pt(px(TOP));
            side.type_size(Size::Small).children(stack).into_any_element()
        });
        div().flex().flex_1().min_h_0().child(self.read_sheet(t, column, side).min_w_0())
    }

    /// Why the host's answer of now is not there.
    pub(super) fn why_not_read(&self, repo: usize) -> &'static str {
        match repo {
            _ if self.host_unasked(repo) => "No connection reads this repository",
            _ if self.token_refused(repo) => TOKEN_REFUSED,
            _ => NO_ANSWER,
        }
    }

    pub(in crate::app) fn verdict_of(&self, c: &Change) -> Option<Verdict> {
        let why = self.reading.detail_repo().map_or(NO_ANSWER, |repo| self.why_not_read(repo));
        let old = c.pr.as_ref().filter(|p| p.state == PrState::Open).and(c.last_read);
        if let Some(at) = old {
            return Some(Verdict::plain(format!("Read {}. {why}", crate::when::ago_secs(at)), Tone::Warning));
        }
        let here = self.reading.detail_repo().zip(c.branch());
        if let Some((repo, branch)) = here.filter(|_| c.pr.as_ref().is_some_and(|p| p.state == PrState::Open))
            && self.info_of(repo, branch).is_some_and(|i| i.state == BranchState::Conflict)
        {
            let says = format!("{} · {}", Word::Blocked.says(), Unfinished::Rebase.says());
            return Some(Verdict::plain(says, Tone::Danger));
        }
        let row = here.and_then(|(repo, branch)| self.info_of(repo, branch));
        let over = c.pr.as_ref().is_some_and(|p| p.state != PrState::Open);
        if let Some(gone) = row.filter(|i| !over && i.in_review()).and_then(|i| i.facts.parent_gone.as_ref())
        {
            let says = match gone.landed {
                true => {
                    format!("It sat on {}, which is gone. {} has all it was built on", gone.parent, gone.onto)
                }
                false => format!("It sat on {}, which is gone", gone.parent),
            };
            return Some(Verdict::plain(says, Tone::Warning));
        }
        let not_known = || here.is_some_and(|(repo, branch)| self.pr_not_known(repo, branch));
        let clashes =
            self.reading.detail_repo().zip(c.pr.as_ref()).is_some_and(|(r, pr)| self.clashes(r, pr));
        Some(match &c.pr {
            None if not_known() => Verdict::plain(
                format!("{why}, so whether this has a pull request is not known"),
                Tone::Warning,
            ),
            None => Verdict::plain(
                match self.reading.detail_repo().is_some_and(|repo| self.repos.no_origin(repo)) {
                    true => "This repository has no origin, so nothing can be pushed",
                    false => "Not on the host yet",
                },
                Tone::Warning,
            ),
            Some(pr) if pr.state != PrState::Open => return None,
            Some(pr) => match self.rules_known(c) {
                // Known without the host: neither a draft nor a conflict merges, whatever else is being checked.
                Some((_, false)) if pr.draft || clashes => {
                    let own = MergeRules::default().with_draft(pr.draft);
                    let own = if clashes { own.with_conflict() } else { own };
                    verdict(&Judged::of(Cow::Owned(own), pr), &pr.destination_branch, &c.builds)
                }
                Some((_, false)) => Verdict::plain(CHECKING, Tone::Neutral),
                // A rule in the way is said first: it holds the merge longer.
                Some((rules, true)) => match c.unbuilt.filter(|_| rules.blocking().next().is_none()) {
                    Some(why) => Verdict::plain(why.says(), Tone::Warning),
                    None => verdict(&rules, &pr.destination_branch, &c.builds),
                },
                None => match c.unbuilt {
                    Some(why) => Verdict::plain(why.says(), Tone::Warning),
                    None => builds_said(&c.builds),
                },
            },
        })
    }

    pub(super) fn merge_held(&self, c: &Change) -> Option<String> {
        let v = self.verdict_of(c)?;
        match self.rules_known(c) {
            Some(_) => (v.says != READY).then_some(v.says),
            None if matches!(v.tone, Tone::Warning | Tone::Danger) => Some(v.says),
            None => Some(match self.rules_answered() {
                true => "The host's merge rules are not known".to_string(),
                false => "The host's merge rules are not read yet".to_string(),
            }),
        }
    }

    pub(super) fn rules_answered(&self) -> bool {
        let at = self.reading.detail_repo().zip(self.reading.detail_pr());
        at.and_then(|(repo, id)| self.rules_held(repo, id)).is_some_and(|h| h.answer.is_some())
    }

    pub(super) fn review_said(&self, c: &Change) -> Option<(String, Tone)> {
        let named = self.rules_now(c).is_some_and(|r| {
            r.blocking().any(|c| {
                matches!(
                    c.rule,
                    Rule::Approvals | Rule::DefaultReviewers | Rule::CodeOwners | Rule::NoObjections
                )
            })
        });
        c.pr.as_ref().filter(|_| !named).and_then(|pr| {
            let asked = pr.reviewers.len();
            if asked == 0 && !pr.author_is_me {
                return None;
            }
            match pr.reviewers.iter().any(|r| r.changes_requested) {
                true => Some(("Changes requested".to_string(), Tone::Danger)),
                false => Some((approved_said(pr), Tone::Neutral)),
            }
        })
    }

    /// Where an open change stands, or who declined it and why; none for one merged.
    pub(super) fn verdict_line(&self, c: &Change, t: &Theme) -> Option<Div> {
        if let Some(pr) = c.pr.as_ref().filter(|pr| pr.state.is_declined()) {
            let declined = pr.declined.clone().unwrap_or_default();
            let why = declined.why.as_ref().map(|why| {
                let says = div().min_w_0().child(select::read_ticked(self.read_names(why)));
                says.debug_selector(|| "declined-why".into())
            });
            let who = Self::status_row(t, Tone::Neutral.color(t), declined.who());
            return Some(div().flex().flex_col().gap_1().typeset(t, Role::Body).child(who).children(why));
        }
        let Verdict { says, tone, names_failed_builds } = self.verdict_of(c)?;
        let review = self.review_said(c);
        let failed = murdock_core::forge::build_summary(&c.builds)
            .filter(|(_, state)| *state == BuildState::Failed && !names_failed_builds)
            .map(|(said, _)| said);
        Some(
            Self::status_row(t, tone.color(t), says)
                .children(review.map(|(r, tone)| {
                    let ink = if tone == Tone::Danger { tone.color(t) } else { t.text_muted };
                    div().text_color(ink).child(select::label(format!("· {r}")))
                }))
                .children(
                    failed.map(|f| {
                        div().text_color(Tone::Danger.color(t)).child(select::label(format!("· {f}")))
                    }),
                ),
        )
    }

    /// The description, cut where it is long, and what is said of a change with nothing in it.
    fn read_text(&self, c: &Change, measure: f32, t: &Theme, cx: &mut Context<Self>) -> Div {
        let col = self.described(c, measure, t, cx);
        if c.files > 0 {
            return col;
        }
        let says = match c.unknown {
            true => {
                "What it changed is not known: its commits are part of the branch it merged into, and nothing says which ones came with it."
            }
            false => "No changes against its destination — everything here is already there.",
        };
        col.child(div().typeset(t, Role::SmallFaint).child(select::label(says)))
    }

    /// The description, cut where it is long.
    fn described(&self, c: &Change, measure: f32, t: &Theme, cx: &mut Context<Self>) -> Div {
        let editing =
            self.editing.pr_edit.as_ref().is_some_and(|e| Some(&e.key) == self.reading.detail_key.as_ref());
        let cut = cut(c.description.blocks(), &|n| self.reading.one_line(n), measure, self.reading.window_h)
            .filter(|_| !editing);
        let whole = self.reading.description_whole;
        let upto = cut.as_ref().filter(|_| !whole).map(|cut| cut.keep);
        let raise = self.on_context(cx);
        let description = self
            .change_description(div().id("change-description").flex().flex_col(), c, upto, t, cx)
            .on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                cx.stop_propagation();
                raise(&(MenuFor::Change, ev.position), window, cx)
            });
        let link = cut.map(|cut| {
            let says = if whole { "Show less".to_string() } else { cut.says };
            let mark = if whole { Icon::Unfolded } else { Icon::ChevronRight };
            let link = text_link(t, "description-whole", says, Some(mark))
                .tip("Opens in place, and stays open on every pull request until you close it");
            div().flex().type_size(Size::Body).child(link.on_click(cx.listener(
                |this, _: &ClickEvent, _, cx| {
                    this.reading.description_whole = !this.reading.description_whole;
                    crate::frames::notify(cx);
                },
            )))
        });
        div().flex().flex_col().gap_4().child(description).children(link)
    }

    /// Whether the side column lists the merge rules: they are known, or asked for the first time.
    pub(super) fn lists_rules(&self, c: &Change) -> bool {
        let Some(pr) = c.pr.as_ref().filter(|p| p.state == PrState::Open) else { return false };
        let held = self.reading.detail_repo().and_then(|repo| self.rules_held(repo, pr.id));
        let coming = |asks: bool| asks && self.laid().rules > 0;
        held.map_or(coming(c.opening), |h| {
            h.answer.as_ref().map_or(coming(h.reading || c.opening), |a| a.rules.is_some())
        })
    }

    /// The rules while the host is asked, in as many lines as they had on the page read last.
    fn rules_coming(&self, t: &Theme) -> Div {
        let lines = self.laid().rules.max(1);
        div().flex().flex_col().children(super::early::bars(t, lines, "merge-rules"))
    }

    /// The rules, each on its row. While the host is asked again each keeps its place, in no colour of
    /// a verdict, but for whether it is a draft, which the pull request says.
    pub(super) fn rule_rows(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Div {
        let mut col = div().flex().flex_col();
        let known = self.rules_known(c).filter(|(rules, _)| !rules.checks.is_empty());
        let Some((rules, stands)) = known else {
            let held = self.reading.detail_repo().zip(c.pr.as_ref());
            let asked = held.and_then(|(repo, pr)| self.rules_held(repo, pr.id)).is_some_and(|h| h.reading);
            if c.opening && !asked && !self.reading.reading_detail() {
                return col.child(super::side::not_read(t, "rules-not-read"));
            }
            return self.rules_coming(t);
        };
        let mut open: Vec<(usize, &Check)> =
            rules.checks.iter().enumerate().filter(|(_, c)| c.standing != Standing::Met).collect();
        open.sort_by_key(|(_, c)| {
            (!c.blocks, !matches!(c.rule, Rule::Conflicts), !matches!(c.rule, Rule::Builds))
        });
        for (ix, check) in open {
            col = col.child(rule_row(t, ix, check, stands));
        }
        let met: Vec<(usize, &Check)> =
            rules.checks.iter().enumerate().filter(|(_, c)| c.standing == Standing::Met).collect();
        if !met.is_empty() {
            let held = self.reading.detail_repo().zip(c.pr.as_ref());
            let shown = held.and_then(|(repo, pr)| self.rules_held(repo, pr.id)).is_some_and(|h| h.met_open);
            let ink = if stands { Tone::Success.color(t) } else { t.text_muted };
            let says = format!("{} rule{} met", met.len(), plural(met.len()));
            col = col.child(
                super::side::Line::new(says.clone())
                    .mark(icon::draw(Icon::Check, ink).size(px(icon::SIZE_SM)))
                    .folds(t, "rules-met", says, shown)
                    .when(!stands, |d| d.text_color(t.text_muted))
                    .tip(if shown { "List fewer" } else { "List the rules that hold" })
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.flip_met_rules(cx);
                    })),
            );
            if shown {
                col = col.children(met.into_iter().map(|(ix, c)| rule_row(t, ix, c, stands)));
            }
        }
        col
    }
}

impl crate::app::state::RulesHeld {
    /// An answer is in, and `shown` is the pull request as its page shows it. A host that has not
    /// caught up with a write yet is asked again a few times; after that its word is taken.
    pub(in crate::app) fn settle(
        &mut self,
        mut answer: Answer,
        shown: Option<&PullRequest>,
        forge: &dyn murdock_core::forge::Forge,
    ) {
        let working = answer.rules.as_ref().is_some_and(MergeRules::still_worked_out);
        let differs = shown.filter(|pr| !answer.is_old(forge, pr.id) && !answer.stands(forge, pr));
        (self.reading, self.again) = (false, None);
        if !working && differs.is_none() {
            self.late = 0;
        } else if self.late < LATE_MOST {
            self.again = Some(std::time::Instant::now() + LATE_FIRST * (1 << self.late));
            self.late += 1;
        } else if let Some(pr) = differs {
            answer.taken_for(pr);
        }
        self.answer = Some(answer);
    }
}

/// How many of the people asked have approved.
pub(in crate::app) fn approved_said(pr: &PullRequest) -> String {
    match (pr.reviewers.len(), pr.approvals) {
        (0, 0) => "Nobody asked yet".into(),
        (0, n) => format!("{n} approved"),
        (asked, _) => format!("{} of {asked} approved", pr.reviewers.iter().filter(|r| r.approved).count()),
    }
}

pub(in crate::app) fn builds_said(builds: &[Build]) -> Verdict {
    let failed =
        builds.iter().filter(|b| matches!(b.state, BuildState::Failed | BuildState::Stopped)).count();
    let running = builds.iter().filter(|b| b.state == BuildState::Running).count();
    let (says, tone) = match (builds.len(), failed, running) {
        (0, _, _) => ("No builds".into(), Tone::Neutral),
        (_, f, _) if f > 0 => (format!("{f} build{} failing", plural(f)), Tone::Danger),
        (_, _, r) if r > 0 => ("Builds running".into(), Tone::Warning),
        _ => ("Builds pass".into(), Tone::Success),
    };
    Verdict { says, tone, names_failed_builds: failed > 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use murdock_core::forge::{Forge, ProviderKind, fake::FakeForge};

    pub(super) fn build(name: &str, state: BuildState) -> Build {
        Build::new(name, state)
    }

    fn rules(checks: Vec<Check>) -> Judged<'static> {
        let fake = FakeForge::new(ProviderKind::GitHub);
        let pr = fake.get_pr(fake.open_as("bo", "feat", "main")).unwrap();
        Judged::of(Cow::Owned(MergeRules { checks, ..Default::default() }), &pr)
    }

    #[test]
    fn nothing_in_the_way_is_ready() {
        let r =
            rules(vec![Check::new(Rule::Conflicts, Standing::Met), Check::new(Rule::Builds, Standing::Met)]);
        assert_eq!(
            verdict(&r, "main", &[]),
            Verdict { says: "Ready to merge".into(), tone: Tone::Success, names_failed_builds: false }
        );
    }

    #[test]
    fn conflicts_come_before_builds_and_block() {
        let failing =
            Check { about: vec!["Check".into(), "Lint".into()], ..Check::new(Rule::Builds, Standing::Unmet) };
        let r = rules(vec![failing, Check::new(Rule::Conflicts, Standing::Unmet)]);
        let v =
            verdict(&r, "main", &[build("Check", BuildState::Failed), build("Lint", BuildState::Stopped)]);
        assert_eq!(v.says, "Blocked · conflicts with main, 2 builds failing");
        assert_eq!(v.tone, Tone::Danger);
        assert!(v.names_failed_builds, "the status line says nothing more of them");
    }

    #[test]
    fn a_verdict_with_no_word_of_builds_leaves_them_to_the_status_line() {
        let r = rules(vec![
            Check::new(Rule::Conflicts, Standing::Unmet),
            Check::new(Rule::Builds, Standing::Met),
        ]);
        assert!(!verdict(&r, "main", &[build("test", BuildState::Failed)]).names_failed_builds);
        assert!(builds_said(&[build("test", BuildState::Failed)]).names_failed_builds);
        assert!(!builds_said(&[build("test", BuildState::Running)]).names_failed_builds);
    }

    #[test]
    fn a_build_still_running_is_waiting() {
        let running =
            Check { about: vec!["deploy-preview".into()], ..Check::new(Rule::Builds, Standing::Waiting) };
        let v = verdict(&rules(vec![running]), "main", &[build("deploy-preview", BuildState::Running)]);
        assert_eq!(
            v,
            Verdict {
                says: "Waiting · 1 build running".into(),
                tone: Tone::Warning,
                names_failed_builds: false
            }
        );
    }

    #[test]
    fn missing_approvals_wait_until_somebody_has_to_fix_something() {
        let running = Check::new(Rule::Builds, Standing::Waiting);
        let approvals = Check { needs: Some((2, 1)), ..Check::new(Rule::Approvals, Standing::Unmet) };
        let says = |more: Option<Rule>| {
            let mut all = vec![approvals.clone(), running.clone()];
            all.extend(more.map(|r| Check::new(r, Standing::Unmet)));
            let v = verdict(&rules(all), "main", &[build("test", BuildState::Running)]);
            (v.says, v.tone)
        };
        assert_eq!(says(None), ("Waiting · 1 build running, 1 of 2 approvals".into(), Tone::Warning));
        let (said, tone) = says(Some(Rule::Permission));
        assert!(
            said.starts_with("Waiting · ") && said.ends_with("somebody with the right must merge it"),
            "{said}"
        );
        assert_eq!(tone, Tone::Warning);
        for wrong in [Rule::Conflicts, Rule::NoObjections, Rule::Draft, Rule::Threads] {
            let (said, tone) = says(Some(wrong));
            assert!(said.starts_with("Blocked · ") && tone == Tone::Danger, "{said}");
        }
    }

    #[test]
    fn a_required_build_that_never_reported_is_not_called_failing() {
        let missing = Check { about: vec!["e2e".into()], ..Check::new(Rule::Builds, Standing::Unmet) };
        let v = verdict(&rules(vec![missing]), "main", &[build("test", BuildState::Passed)]);
        assert_eq!(v.says, "Blocked · a required build has not passed: e2e");
    }

    #[test]
    fn what_the_host_could_not_say_is_not_a_refusal() {
        let unknown = Check { blocks: true, ..Check::new(Rule::Approvals, Standing::Unknown) };
        let v = verdict(&rules(vec![unknown]), "main", &[]);
        assert_eq!(
            v,
            Verdict {
                says: "Not known yet: approvals".into(),
                tone: Tone::Neutral,
                names_failed_builds: false
            }
        );
    }

    #[test]
    fn nothing_blocking_is_not_ready_while_a_check_is_unknown() {
        let unknown = Check { blocks: false, ..Check::new(Rule::Conflicts, Standing::Unknown) };
        let v = verdict(&rules(vec![unknown, Check::new(Rule::Builds, Standing::Met)]), "main", &[]);
        assert_ne!(v.says, READY);
        assert_eq!(v.tone, Tone::Neutral);
    }

    #[test]
    fn what_stops_nothing_is_not_in_the_way() {
        let threads = Check { blocks: false, ..Check::new(Rule::Threads, Standing::Unmet) };
        assert_eq!(verdict(&rules(vec![threads]), "main", &[]).says, "Ready to merge");
    }

    fn blocks(src: &str) -> Vec<Block> {
        crate::markdown::blocks(src)
    }

    fn cut_at(blocks: &[Block], width: f32, window_h: f32) -> Option<Cut> {
        cut(blocks, &|_| false, width, window_h)
    }

    #[test]
    fn a_short_description_is_whole() {
        assert_eq!(cut_at(&blocks("One line.\n\n- a\n- b"), 600., 1000.), None);
    }

    #[test]
    fn a_long_one_ends_after_whole_items_and_names_the_rest() {
        let long = "x ".repeat(160);
        let src = format!(
            "## Problem\n\n{long}\n\n## Change\n\nIt does this:\n\n- {long}\n- {long}\n- {long}\n- two\n\n## Scope\n\n{long}\n\n## Verification\n\n| a | b |\n|---|---|\n| 1 | 2 |\n"
        );
        let b = blocks(&src);
        let cut = cut_at(&b, 540., 1000.).expect("cut");
        assert!(matches!(b[cut.keep - 1], Block::Item { .. }), "{:?}", b[cut.keep - 1]);
        assert_eq!(cut.says, "Full description · 3 more items, Scope, Verification, 1 table");
    }

    #[test]
    fn it_ends_before_a_heading_and_not_after_one() {
        let para = "y ".repeat(60);
        let src = format!("## A\n\n{para}\n\n## B\n\n{para}\n\n## C\n\n{}", "z ".repeat(2000));
        let b = blocks(&src);
        let cut = cut_at(&b, 680., 1000.).expect("cut");
        assert!(matches!(&b[cut.keep], Block::Heading { text, .. } if &*text.text == "C"), "{cut:?}");
        assert_eq!(cut.says, "Full description · C");
    }

    #[test]
    fn pictures_that_stand_among_the_artifacts_leave_room_for_the_text() {
        let src = "![a](https://h/a.png)\n\n".repeat(6) + &"Some words.\n\n".repeat(4);
        let b = blocks(&src);
        assert!(cut_at(&b, 800., 900.).is_some());
        assert_eq!(cut(&b, &|n| matches!(b[n], Block::Picture { .. }), 800., 900.), None);
    }

    proptest::proptest! {
        #[test]
        fn a_cut_hides_enough_and_leaves_nothing_hanging(
            parts in proptest::collection::vec(0usize..8, 1..40), width in 300f32..800., window_h in 400f32..1600.,
        ) {
            let parts = parts.into_iter().map(|p| match p {
                0 => "## Heading".to_string(),
                1 => "Some words ".repeat(30),
                2 => "It does this:".into(),
                3 => "- one\n- two\n- three".into(),
                4 => "| a | b |\n|---|---|\n| 1 | 2 |".into(),
                5 => "```\nlet a = 1;\nlet b = 2;\n```".into(),
                6 => "![a](https://h/a.png)".into(),
                _ => "A line.".into(),
            });
            let b = blocks(&parts.collect::<Vec<_>>().join("\n\n"));
            if let Some(cut) = cut_at(&b, width, window_h) {
                proptest::prop_assert!((1..b.len()).contains(&cut.keep));
                let hidden: f32 = b[cut.keep..].iter().map(|b| block_h(b, width) + DESCRIPTION_LINE * 2.).sum();
                proptest::prop_assert!(hidden >= HIDES, "a link for {hidden} pixels");
                let hangs = matches!(b[cut.keep - 1], Block::Heading { .. });
                proptest::prop_assert!(cut.keep == 1 || !hangs);
            }
        }
    }
}

/// Law: from a press on, the page, its Merge button and the merge card say what the host says now, or
/// that it is being checked, or that the pull request is a draft where it is shown as one; and once the
/// write is over they say what the host says. Checked at every step the window takes, on a host that
/// takes the write, refuses it or never says. What a write makes old is `oracle_forge_answer`'s.
#[cfg(test)]
pub(in crate::app) mod follows_writes {
    use super::{tests::build, *};
    use crate::app::{Read, ops::Review};
    use gpui::{TestAppContext, VisualTestContext};
    use murdock_core::forge::{Forge, InlineAnchor, ProviderKind, RunLink, fake::FakeForge};
    use std::sync::Arc;

    const DRAFT: &str = "Blocked · it is a draft";
    type Press = fn(&mut Main, &FakeForge, u64, &mut Context<Main>);

    fn page(m: &Main) -> &Change {
        match m.reading.detail() {
            Some(Load::Ready(c)) => c,
            _ => panic!("the page is up"),
        }
    }

    fn host_rules(fake: &FakeForge, id: u64) -> Judged<'static> {
        let pr = fake.get_pr(id).unwrap();
        fake.merge_rules(&pr).unwrap().unwrap().judged(&pr).kept()
    }

    fn host_says(fake: &FakeForge, id: u64) -> String {
        verdict(&host_rules(fake, id), "main", &fake.builds(id).unwrap()).says
    }

    fn says(m: &Main) -> String {
        m.verdict_of(page(m)).unwrap().says
    }

    fn resolve(m: &mut Main, _: &FakeForge, _: u64, cx: &mut Context<Main>) {
        let row = (0..page(m).rows.len()).find(|r| page(m).comment_at(*r).is_some());
        m.toggle_resolved(row.expect("the thread's row"), cx);
    }

    /// `heard` is false for what happens on the host alone, until the window's own read of it.
    fn holds(m: &Main, fake: &FakeForge, id: u64, before: &str, heard: bool, at: &str) {
        let (now, drawn) = (says(m), page(m).pr.as_ref().unwrap());
        let host = host_says(fake, id);
        let draft = now == DRAFT && drawn.draft;
        let ok = now == host || now == CHECKING || draft || (!heard && now == before);
        assert!(ok, "{at}: the page says {now:?}, the host {host:?}");
        assert!(now != READY || host == READY, "{at}: a wrong can-merge");
        if m.running.merge_card_of(0, id) {
            let off = m.card_checks().is_some() || m.card_rules().is_some_and(|(r, _)| r.stops().is_some());
            assert!(
                !off || m.why_held(page(m), None).is_some(),
                "{at}: a grey Merge with no reason beside it"
            );
        }
        if m.running.merge_card_of(0, id) && m.card_checks().is_none() && heard {
            let offers = m.card_rules().is_none_or(|(r, _)| r.stops().is_none());
            assert!(
                !offers || host_rules(fake, id).stops().is_none(),
                "{at}: the card offers what is refused"
            );
        }
    }

    /// The repository has these rows, and the page is of `pr`.
    pub(in crate::app) fn lists(
        m: &mut Main,
        rows: Vec<murdock_core::stack::BranchInfo>,
        pr: Option<PullRequest>,
    ) {
        m.repos[0].read = Read::held(Load::Ready(rows));
        m.home.top = vec![0];
        m.rebuild_list();
        if let (Some(pr), Some(Load::Ready(c))) = (pr, m.reading.detail_mut()) {
            c.pr = Some(pr);
        }
    }

    /// The page of `ann`'s draft from `feat`, on a host that asks for an approval, builds and threads.
    pub(in crate::app) fn page_up(
        cx: &mut TestAppContext,
    ) -> (gpui::Entity<Main>, &mut VisualTestContext, Arc<FakeForge>, u64, tempfile::TempDir) {
        let (main, cx, fake, id, dir) = crate::app::ops::asked_merge_wiring::window(cx);
        fake.set_draft("feat", true);
        fake.require("approvals=1;builds;threads");
        fake.set_builds(id, vec![build("ci", BuildState::Passed)]);
        fake.comment_as("bo", id, "why?", Some(InlineAnchor::line("dir/a.rs", Some(2), None)));
        main.update(cx, |m, cx| {
            let forge = m.repos[0].session.forge.clone();
            let mut c = crate::change::tests::pr_change(forge.comments(id).unwrap());
            (c.pr, c.builds) = (Some(forge.get_pr(id).unwrap()), forge.builds(id).unwrap());
            let key = DetailKey::Pr { repo: 0, id };
            m.reading.detail_key = Some(key.clone());
            m.reading.detail = Some(Read::new());
            m.deliver(&key, Ok(c), cx);
        });
        cx.run_until_parked();
        (main, cx, fake, id, dir)
    }

    /// A merge card takes the keyboard only where no text field has it: what somebody types goes on into
    /// their field, and their Enter merges nothing. A click takes it from the field, so a press on Merge
    /// gives it to the card.
    #[gpui::test]
    fn a_card_that_opens_by_itself_leaves_the_keyboard_to_whoever_types(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        fake.set_draft("feat", false);
        main.update_in(cx, |m, window, cx| m.open_composer(None, window, cx));
        let comment = main.read_with(cx, |m, _| m.composer.as_ref().unwrap().input.clone());
        for clicks in [false, true] {
            comment.update(cx, |f, cx| f.set_text("so far", cx));
            main.update(cx, |m, cx| {
                m.running.merge.shut();
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            if clicks {
                cx.simulate_click(gpui::point(gpui::px(500.), gpui::px(300.)), gpui::Modifiers::none());
            }
            assert_eq!(cx.update(|window, cx| crate::field::typing(window, cx)), !clicks);
            main.update(cx, |m, cx| m.open_merge_preview(cx));
            cx.run_until_parked();
            cx.simulate_input("xyz");
            let title = main.read_with(cx, |m, _| m.running.merge.as_ref().unwrap().subject.clone());
            let in_title = title.read_with(cx, |f, cx| f.text(cx)).contains("xyz");
            let in_comment = comment.read_with(cx, |f, cx| f.text(cx)).contains("xyz");
            assert_eq!((in_title, in_comment), (clicks, !clicks));
            if !clicks {
                cx.simulate_keystrokes("enter");
                cx.run_until_parked();
                assert_eq!(fake.calls("merge"), 0, "their Enter merged");
            }
        }
    }

    /// Nobody touches the window: the merge rules see the pull request move first, and then the list is read.
    #[gpui::test]
    fn a_teammates_comment_comes_where_the_merge_rules_saw_it_first(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = page_up(cx);
        let forge = main.read_with(cx, |m, _| m.repos.session(0).unwrap().forge.clone());
        forge.list_open_prs().unwrap();
        fake.comment_as("bo", id, "And this?", None);
        fake.moved_at(id, "2026-01-02T00:00:00+00:00");
        main.update(cx, |m, cx| {
            // As where the host had not worked out yet what the merge takes.
            m.rules_held_mut(0, id).unwrap().again = Some(std::time::Instant::now());
            m.follow_rules(cx);
        });
        cx.run_until_parked();
        forge.list_open_prs().unwrap();
        main.update(cx, |m, cx| {
            m.pages_moved(cx);
            assert_eq!(m.reading.rereading, Some(DetailKey::Pr { repo: 0, id }), "the page is read again");
        });
    }

    /// What the window set out to do, whatever came of it: this clone has no origin to fetch from.
    fn begun(main: &gpui::Entity<Main>, cx: &VisualTestContext, what: &str) -> usize {
        main.read_with(cx, |m, _| m.history.activity.iter().filter(|a| *a.text == *what).count())
    }

    /// The merge card opens with the keyboard in its title, where Enter merges, and Ctrl+Enter sends the review
    /// from anywhere in its sheet. Neither takes the rest of the Enter that brought it there.
    #[gpui::test]
    fn a_held_enter_neither_merges_nor_sends(cx: &mut TestAppContext) {
        use crate::held::tests::{SENDS, down, up};
        use murdock_core::forge::Verdict;
        let (main, cx, fake, _, _dir) = page_up(cx);
        fake.set_draft("feat", false);
        fake.require("");
        main.update_in(cx, |m, window, cx| m.open_review(Some(Verdict::Approve), window, cx));
        cx.run_until_parked();
        for marked in [true, false] {
            main.update_in(cx, |m, window, cx| {
                m.window.enter.marked = marked;
                let summary = m.sheet.as_ref().unwrap().summary.input.read(cx).focus_handle.clone();
                window.focus(&summary, cx);
            });
            down(cx, "enter", false);
            for _ in 0..3 {
                down(cx, SENDS, marked);
            }
            up(cx, "enter");
            assert_eq!(begun(&main, cx, "Sending review…"), 0, "a repeat sent it (marked: {marked})");
        }
        down(cx, SENDS, false);
        for _ in 0..3 {
            down(cx, SENDS, true);
        }
        up(cx, "enter");
        assert_eq!(begun(&main, cx, "Sending review…"), 1, "its own Ctrl+Enter sends it, once");

        main.update(cx, |m, cx| m.drop_sheet(cx));
        for marked in [true, false] {
            main.update(cx, |m, cx| {
                m.window.enter.marked = marked;
                m.running.merge.shut();
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            down(cx, "enter", false);
            main.update(cx, |m, cx| m.open_merge_preview(cx));
            cx.run_until_parked();
            for _ in 0..3 {
                down(cx, "enter", marked);
            }
            up(cx, "enter");
            assert!(
                main.read_with(cx, |m, _| m.running.merge.is_some()),
                "a repeat merged (marked: {marked})"
            );
        }
        down(cx, "enter", false);
        assert!(main.read_with(cx, |m, _| m.running.merge.is_none()), "its own Enter merges");
    }

    /// A page from before the host went away still shows Merge, Decline and the comment box. Each press asks the
    /// host first: with no answer, or where the pull request changed since, nothing is written, it is said, and
    /// what was typed stays.
    #[test]
    fn nothing_is_written_from_an_old_page_that_the_host_does_not_stand_by() {
        crate::app::keyboard::tests::as_the_window(old_page_writes);
    }

    fn old_page_writes(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = page_up(cx);
        fake.set_draft("feat", false);
        fake.require("");
        let forge = main.read_with(cx, |m, _| m.repos[0].session.forge.clone());
        fake.set_source_commit("feat", "a1b2c3d4e5f6");
        let old_page = |cx: &mut VisualTestContext| {
            main.update(cx, |m, cx| {
                m.settings = None;
                let mut c = crate::change::tests::pr_change(forge.comments(id).unwrap());
                forge.invalidate_pr(id);
                (c.pr, c.last_read) = (Some(forge.get_pr(id).unwrap()), Some(1));
                let key = DetailKey::Pr { repo: 0, id };
                m.reading.detail_key = Some(key.clone());
                m.reading.detail = Some(Read::new());
                m.deliver(&key, Ok(c), cx);
            });
            cx.run_until_parked();
        };
        let writes: [(&str, Press); 6] = [
            ("decline", |m, fake, _, cx| {
                let plan = murdock_core::stack::decline::Plan::at_hand(&fake.pr("feat"), []);
                m.decline_pr(0, plan, true, cx)
            }),
            ("draft", |m, _, id, cx| m.set_pr_draft(0, id, true, cx)),
            ("approve", |m, _, id, cx| m.review(0, id, Review::Approve, cx)),
            ("changes", |m, _, id, cx| m.review(0, id, Review::RequestChanges, cx)),
            ("resolve", resolve),
            ("merge", |m, _, _, cx| m.submit_merge(cx)),
        ];
        for (day, (what, write)) in writes.into_iter().enumerate() {
            for changed in [false, true] {
                old_page(cx);
                let before = fake.pr("feat");
                let wrote = |fake: &FakeForge| {
                    ["decline", "set_draft", "approve", "request_changes", "resolve_comment", "merge"]
                        .map(|call| fake.calls(call))
                };
                let calls = wrote(&fake);
                let failed = |m: &Main| m.history.activity.iter().filter(|a| a.failed).count();
                let told = main.read_with(cx, |m, _| failed(m));
                if what == "merge" {
                    main.update(cx, |m, cx| m.open_merge_preview(cx));
                    cx.run_until_parked();
                }
                match changed {
                    true => fake.moved_at(id, &format!("2026-02-{:02}T00:00:00+00:00", day + 1)),
                    false => (1..=20).for_each(|nth| fake.refuse_next("get_pr", nth, "timeout")),
                }
                main.update(cx, |m, cx| write(m, &fake, id, cx));
                cx.run_until_parked();
                assert_eq!(wrote(&fake), calls, "{what}, changed: {changed}");
                let now = fake.pr("feat");
                assert_eq!((now.state, now.draft), (before.state, before.draft), "{what}");
                assert!(main.read_with(cx, |m, _| failed(m)) > told, "{what} says so, changed: {changed}");
                fake.forget_failures();
                main.update(cx, |m, cx| {
                    m.running.merge.shut();
                    m.cards.close_card(cx)
                });
            }
        }

        old_page(cx);
        for call in ["comment", "comments", "get_pr"] {
            (1..=20).for_each(|nth| fake.refuse_next(call, nth, "timeout"));
        }
        main.update_in(cx, |m, window, cx| {
            m.open_composer(None, window, cx);
            m.composer.as_ref().unwrap().input.clone().update(cx, |f, cx| f.set_text("Why so late?", cx));
            m.submit_composer(window, cx);
        });
        cx.run_until_parked();
        let kept = main.read_with(cx, |m, cx| m.composer.as_ref().map(|c| c.input.read(cx).text(cx)));
        assert_eq!(kept.as_deref(), Some("Why so late?"));
    }

    /// The pull request of `feat` as the list has it, on a page that was never read, as the host said `how`.
    fn never_read<'a>(
        cx: &'a mut TestAppContext,
        how: &str,
    ) -> (gpui::Entity<Main>, &'a mut VisualTestContext, Arc<FakeForge>, u64, tempfile::TempDir) {
        use crate::app::line_written_on::git;
        let (main, cx, fake, id, dir) = page_up(cx);
        let work = dir.path();
        git(work, &["init", "-q", "--bare", "origin.git"], "");
        git(work, &["remote", "add", "origin", work.join("origin.git").to_str().unwrap()], "");
        for branch in ["main", "feat"] {
            git(work, &["checkout", "-q", "-B", branch], "");
            let by = ["-c", "user.name=a", "-c", "user.email=a@x"];
            git(work, &[&by[..], &["commit", "-q", "--allow-empty", "-m", branch]].concat(), "");
            git(work, &["push", "-q", "origin", branch], "");
        }
        let pr = main.read_with(cx, |m, _| m.repos[0].session.forge.get_pr(id).unwrap());
        for call in ["get_pr", "comments", "builds"] {
            (1..=20).for_each(|nth| fake.refuse_next(call, nth, how));
        }
        main.update(cx, |m, cx| {
            m.settings = None;
            m.repos[0].session.forge.invalidate_pr(id);
            lists(m, vec![murdock_core::stack::of_pull_request(&pr, "main")], None);
            m.reading.kept.clear();
            m.reading.detail = Some(Read::new());
            m.reload_detail(cx);
        });
        cx.run_until_parked();
        (main, cx, fake, id, dir)
    }

    /// A pull request never opened before says what the list knows of it, and offers nothing to send. An answer about
    /// the pull request itself is an error page still.
    #[gpui::test]
    fn a_page_never_read_says_what_the_list_knows_and_heals(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = never_read(cx, "401 Unauthorized");
        assert!(cx.debug_bounds("known-title").is_some(), "its title");
        assert!(cx.debug_bounds("never-read").is_some(), "and that this is not all");
        assert!(cx.debug_bounds("coming").is_none(), "nothing is on its way");
        for write in ["button approve", "button merge", "button decline", "button copy-error"] {
            assert!(cx.debug_bounds(write).is_none(), "{write}");
        }
        // As a read of the list does it, some time later.
        let list_read = |cx: &mut VisualTestContext| {
            main.update(cx, |m, cx| {
                m.repos[0].session.forge.invalidate_pr(id);
                m.old_pages_again(cx)
            });
            cx.run_until_parked();
        };
        let calls = fake.calls("get_pr");
        list_read(cx);
        assert!(fake.calls("get_pr") > calls, "asked again as the list is read");
        assert!(cx.debug_bounds("never-read").is_some(), "and it goes on standing meanwhile");
        fake.forget_failures();
        list_read(cx);
        main.read_with(cx, |m, _| {
            let c = match m.reading.detail() {
                Some(Load::Ready(c)) => c,
                Some(Load::Failed(why)) => panic!("it is read: {why}"),
                _ => panic!("it is read"),
            };
            assert_eq!(c.pr.as_ref().map(|p| p.id), Some(id));
        });
        assert!(cx.debug_bounds("never-read").is_none());
    }

    /// The list has the text and the people, and the rest has the room it took on the page read last there.
    #[gpui::test]
    fn a_read_that_lands_moves_nothing(cx: &mut TestAppContext) {
        let (main, cx, _fake, _id, _dir) = page_up(cx);
        let words = "## What changed\n\n- one\n- two\n\n".to_string() + &"It is said at length. ".repeat(40);
        let pictured = format!("Before\n\n![shot](https://h/a.png)\n\n{words}");
        for (wide, text, names) in [
            (1600., &words, "feat"),
            (1600., &words, "stacked"),
            (900., &words, "feat"),
            (
                1600.,
                &words,
                "pay-412-honour-retry-after-in-the-sdk-client-and-everywhere-else-it-is-read-from",
            ),
            (1600., &words, "linked"),
            (1600., &pictured, "feat"),
            (900., &pictured, "feat"),
            // Last, as nothing merged opens again.
            (1600., &words, "merged"),
            (1600., &words, "merged, nobody asked"),
        ] {
            cx.simulate_resize(gpui::size(gpui::px(wide), gpui::px(1200.)));
            let page = main.update(cx, |m, cx| {
                m.settings = None;
                let Some(Load::Ready(mut c)) = m.reading.detail.replace(Read::new()).map(|r| r.state) else {
                    panic!("no page")
                };
                let pr = c.pr.as_mut().unwrap();
                (pr.description, pr.source_branch) = (text.clone(), names.to_string());
                pr.reviewers = ["Bo", "Cy"]
                    .map(|name| murdock_core::forge::Reviewer {
                        id: Some(name.into()),
                        name: name.into(),
                        approved: false,
                        changes_requested: false,
                        asked_again: false,
                        is_me: false,
                        avatar: None,
                    })
                    .to_vec();
                let merged = names.starts_with("merged");
                if names.ends_with("nobody asked") {
                    pr.reviewers.clear();
                }
                pr.as_of = murdock_core::forge::AsOf::asked();
                pr.state = if merged { PrState::Merged } else { PrState::Open };
                // What the page before this one had is another's.
                m.reading.arts = Default::default();
                // As the read of the list that has it.
                let session = m.repos[0].session.clone();
                m.land(&session, [crate::app::guess::Landing::Read(pr)]);
                let link = RunLink { url: "https://ci/report".into(), title: "Report".into() };
                let links = if names == "linked" { vec![link.clone(), link] } else { Vec::new() };
                c.builds = if merged { Vec::new() } else { vec![build("ci", BuildState::Passed)] };
                c.builds.iter_mut().for_each(|b| b.links = links.clone());
                // As the page read before it in this repository was.
                let before = m.reading.laid.get_mut(&0).expect("a page was read");
                (before.builds, before.links) = (1, links.len());
                c.description = text.clone().into();
                let mut rows = vec![murdock_core::stack::of_pull_request(pr, "main")];
                if names == "stacked" {
                    let above = PullRequest { id: 99, source_branch: "above".into(), ..pr.clone() };
                    rows.push(murdock_core::stack::of_pull_request(&above, names));
                }
                lists(m, rows, None);
                crate::frames::notify(cx);
                c
            });
            cx.run_until_parked();
            let places = |cx: &mut VisualTestContext, title| {
                let sides = ["Reviewers", "Stack", "Merge rules", "Builds", "Code"]
                    .map(|g| format!("side-heading {g}"));
                let text = (0..5).map(|n| format!("described-{n}"));
                let all = ["crumb".to_string(), title].into_iter().chain(text).chain(sides);
                all.map(|name| cx.debug_bounds(Box::leak(name.into_boxed_str())).map(|b| b.origin))
                    .collect::<Vec<_>>()
            };
            let before = places(cx, "known-title".to_string());
            assert!(before.iter().flatten().count() > 4, "{wide} {names}: {before:?}");
            // Pressed too early, it does nothing, now or once the page is read.
            if let Some(tiles) = cx.debug_bounds("artifacts-closed") {
                let tile = tiles.origin + gpui::point(gpui::px(20.), tiles.size.height - gpui::px(20.));
                cx.simulate_click(tile, gpui::Modifiers::none());
                cx.run_until_parked();
                assert!(main.read_with(cx, |m, _| m.reading.stand().panel.is_none()), "{wide} {names}");
            }
            main.update(cx, |m, cx| {
                let key = m.reading.detail_key.clone().unwrap();
                m.deliver(&key, Ok(page), cx);
            });
            cx.run_until_parked();
            let after = places(cx, "page-title".to_string());
            for (n, (was, now)) in before.iter().zip(&after).enumerate() {
                // Under the text a narrow window lists the groups once they are read: the crumb, the title and the
                // text come first here.
                assert!(was == now || n >= 7 && wide < 1000., "{wide} {names} {n}: {was:?} {now:?}");
            }
        }
    }

    #[gpui::test]
    fn a_pull_request_that_is_gone_is_an_error_page(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = never_read(cx, "404 Not Found");
        assert!(cx.debug_bounds("never-read").is_none() && cx.debug_bounds("button copy-error").is_some());
        let calls = fake.calls("get_pr");
        main.update(cx, |m, cx| {
            m.repos[0].session.forge.invalidate_pr(id);
            m.old_pages_again(cx)
        });
        cx.run_until_parked();
        assert_eq!(fake.calls("get_pr"), calls, "asking again would say the same");
    }

    /// Once the host answers, what was read before it went away is read again: a page of one kind of files too, and
    /// a page that was left is not shown again as it was.
    #[gpui::test]
    fn every_old_page_is_read_again_once_the_host_answers(cx: &mut TestAppContext) {
        use crate::app::tabs::ChangeKey;
        let (main, cx, _fake, id, _dir) = page_up(cx);
        let forge = main.read_with(cx, |m, _| m.repos[0].session.forge.clone());
        let of = ChangeKey::Pr { repo: 0, id };
        let docs = DetailKey::Kind { of, kind: murdock_core::review::kinds::Kind::Docs };
        main.update(cx, |m, cx| {
            let old = || {
                let mut c = crate::change::tests::pr_change(Vec::new());
                (c.pr, c.last_read) = (Some(forge.get_pr(id).unwrap()), Some(1));
                c
            };
            m.reading.detail_key = Some(docs.clone());
            m.reading.detail = Some(Read::held(Load::Ready(old())));
            let left = DetailKey::Pr { repo: 0, id };
            m.reading.kept.push((left, old(), std::time::Instant::now()));
            m.old_pages_again(cx);
            assert!(m.reading.kept.is_empty(), "the one that was left");
            assert_eq!(m.reading.rereading, Some(docs.clone()));
        });
    }

    /// Every menu is the kit's, which has the law for all of them. This is the press that did harm.
    #[gpui::test]
    fn the_click_that_closes_a_menu_approves_nothing(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = page_up(cx);
        main.update(cx, |m, cx| {
            m.settings = None;
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        let approve = cx.debug_bounds("button approve").expect("Approve is on the page").center();
        main.update_in(cx, |m, window, cx| {
            let items = m.menu_items(crate::app::MenuFor::Filter);
            m.raise_menu(gpui::point(gpui::px(300.), gpui::px(300.)), items, window, cx);
        });
        cx.run_until_parked();
        assert!(main.read_with(cx, |m, _| m.menu.is_up()));
        cx.simulate_click(approve, gpui::Modifiers::none());
        assert!(main.read_with(cx, |m, _| !m.menu.is_up()), "the menu is closed");
        assert_eq!(begun(&main, cx, "Approving #1…"), 0, "and approved");
        cx.simulate_click(approve, gpui::Modifiers::none());
        assert_eq!(begun(&main, cx, "Approving #1…"), 1, "the next click approves");
    }

    /// The number and the names stay on one line however long the names are: what follows them goes under it.
    #[gpui::test]
    fn long_names_leave_the_number_beside_them(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = page_up(cx);
        main.update(cx, |m, cx| {
            m.settings = None;
            let Some(Load::Ready(c)) = m.reading.detail.as_mut().map(|r| &mut r.state) else {
                panic!("no page")
            };
            let pr = c.pr.as_mut().unwrap();
            pr.source_branch = "pay-412-honour-retry-after-".repeat(6);
            pr.destination_branch = "pay-412-usage-rate-limits-".repeat(6);
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        let (crumb, title) = (cx.debug_bounds("crumb").unwrap(), cx.debug_bounds("page-title").unwrap());
        assert!(crumb.size.height <= gpui::px(crate::ui::PILL_H), "{crumb:?}");
        assert!(crumb.right() <= title.right(), "{crumb:?} {title:?}");
    }

    /// A card without a field has the keyboard whoever was typing, so Escape closes it and not what is
    /// written behind it.
    #[gpui::test]
    fn escape_closes_the_card_on_top_and_not_the_field_behind_it(cx: &mut TestAppContext) {
        use murdock_core::stack::{RewritesShared, Shared};
        let (main, cx, _, _, _dir) = page_up(cx);
        cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
        main.update_in(cx, |m, window, cx| m.open_composer(None, window, cx));
        cx.run_until_parked();
        main.update(cx, |m, cx| {
            m.composer.as_ref().unwrap().input.clone().update(cx, |f, cx| f.set_text("so far", cx));
            let refused = RewritesShared { branch: "main".into(), kind: Shared::Trunk, lost: Vec::new() };
            let branch = "main".into();
            m.running.rewrite.open(crate::app::stacksetup::RewriteAsk { repo: 0, branch, refused });
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        main.read_with(cx, |m, _| {
            assert!(m.running.rewrite.is_none(), "the card is still up");
            assert!(m.composer.is_some(), "the comment behind it was put away");
        });
    }

    #[gpui::test]
    fn from_a_press_on_the_page_says_what_the_host_says_or_that_it_is_checked(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = page_up(cx);
        assert_eq!(
            main.read_with(cx, |m, _| says(m)),
            "Blocked · it is a draft, 0 of 1 approval, open threads have to be resolved"
        );

        let approve: Press = |m, _, id, cx| m.review(0, id, Review::Approve, cx);
        let unapprove: Press = |m, _, id, cx| m.review(0, id, Review::Unapprove, cx);
        let object: Press = |m, _, id, cx| m.review(0, id, Review::RequestChanges, cx);
        let ready: Press = |m, _, id, cx| m.set_pr_draft(0, id, false, cx);
        let draft: Press = |m, _, id, cx| m.set_pr_draft(0, id, true, cx);
        let refused_ready: Press = |m, fake, id, cx| {
            fake.refuse_next("set_draft", 1, "403 not yours");
            m.set_pr_draft(0, id, false, cx)
        };
        let lost_approval: Press = |m, fake, id, cx| {
            fake.refuse_next("approve", 1, "lost");
            m.review(0, id, Review::Approve, cx)
        };
        let fails: Press = |m, fake, id, cx| {
            fake.set_builds(id, vec![build("ci", BuildState::Failed)]);
            m.reread_builds(cx)
        };
        let passes: Press = |m, fake, id, cx| {
            fake.set_builds(id, vec![build("ci", BuildState::Passed)]);
            m.reread_builds(cx)
        };
        let card: Press = |m, _, _, cx| m.open_merge_preview(cx);
        let presses: [(&str, Press, bool); 18] = [
            ("made ready", ready, true),
            ("approved", approve, true),
            ("resolved", resolve, true),
            ("a build fails", fails, false),
            ("a build passes", passes, false),
            ("made a draft", draft, true),
            ("refused", refused_ready, true),
            ("made ready again", ready, true),
            ("approval withdrawn", unapprove, true),
            ("approved, the answer lost", lost_approval, true),
            ("reopened", resolve, true),
            ("resolved again", resolve, true),
            ("the merge card", card, true),
            ("made a draft under the card", draft, true),
            ("made ready under it", ready, true),
            ("changes asked for", object, true),
            ("a build fails under it", fails, false),
            ("a build passes under it", passes, false),
        ];
        for (what, press, heard) in presses {
            let before = main.read_with(cx, |m, _| says(m));
            main.update(cx, |m, cx| press(m, &fake, id, cx));
            if heard && what != "the merge card" {
                let now = main.read_with(cx, |m, _| says(m));
                assert!([CHECKING, DRAFT].contains(&now.as_str()), "{what}, just pressed: {now:?}");
            }
            for _ in 0..4 {
                loop {
                    main.read_with(cx, |m, _| holds(m, &fake, id, &before, heard, what));
                    if !cx.executor().tick() {
                        break;
                    }
                }
                cx.executor().advance_clock(std::time::Duration::from_millis(50));
            }
            let (now, host) = (main.read_with(cx, |m, _| says(m)), host_says(&fake, id));
            assert_eq!(now, host, "{what}, and all of it over");
            if what == "the merge card" {
                // Nobody pressed in the window, and its first field has the keyboard all the same.
                let title = main.read_with(cx, |m, cx| {
                    m.running.merge.as_ref().unwrap().subject.read(cx).focus_handle.clone()
                });
                assert!(cx.update(|window, cx| title.contains_focused(window, cx)));
            }
        }
    }

    /// Git here found a conflict: the page and the card say it and Merge is off, before the host is heard,
    /// while it is asked and where it has no rules to tell.
    #[gpui::test]
    fn a_conflict_is_said_and_holds_the_merge_whatever_the_host_knows(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = page_up(cx);
        fake.set_draft("feat", false);
        fake.set_builds(id, vec![build("ci", BuildState::Passed)]);
        fake.set_source_commit("feat", "0123456789abcdef");
        let mine = || PullRequest { author_is_me: true, ..fake.pr("feat") };
        let mut row = murdock_core::stack::of_pull_request(&mine(), "main");
        (row.facts.host_only, row.facts.conflicts) = (false, true);
        row.facts.head = mine().source_commit;
        murdock_core::stack::state::restate(&mut row);
        assert_eq!(row.state, BranchState::Unmergeable { onto: "main".into() });
        let clash = "Blocked · conflicts with main";
        for host in ["", "not heard", "asked again"] {
            main.update(cx, |m, cx| {
                lists(m, vec![row.clone()], Some(mine()));
                match host {
                    "" => m.reading.rules.clear(),
                    "not heard" => {
                        m.reading.rules = vec![((0, id), crate::app::state::RulesHeld::default())];
                    }
                    _ => {
                        let mut held = crate::app::state::RulesHeld::default();
                        held.settle(Answer::ask(&*fake, id).1, None, &*fake);
                        m.reading.rules = vec![((0, id), held)];
                        fake.approve(id, "abc").unwrap();
                    }
                }
                let v = m.verdict_of(page(m)).unwrap();
                assert!(v.says.starts_with(clash) && v.tone == Tone::Danger, "{host}: {v:?}");
                if !m.running.merge_card_of(0, id) {
                    m.open_merge_preview(cx);
                }
                let why = m.why_held(page(m), None);
                assert!(why.as_ref().is_some_and(|(says, _)| says.starts_with(clash)), "{host}: {why:?}");
                m.submit_merge(cx);
            });
            cx.run_until_parked();
            assert_eq!(fake.calls("merge"), 0, "{host}: nothing is sent");
        }
        main.update(cx, |m, _| {
            assert!(m.clashes(0, &mine()));
            let other = |pr: PullRequest| !m.clashes(0, &pr);
            assert!(other(PullRequest { id: id + 1, ..mine() }), "a stranger's branch of the same name");
            assert!(other(PullRequest { destination_branch: "test".into(), ..mine() }), "it goes elsewhere");
            assert!(other(PullRequest { source_commit: Some("f00d".into()), ..mine() }), "another commit");
        });
    }

    /// A branch rewritten here has nothing to pull: origin has it as it was before. Only Force push stands there.
    #[gpui::test]
    fn no_pull_stands_beside_the_force_push_of_a_rewritten_branch(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        let mine = PullRequest { author_is_me: true, ..fake.pr("feat") };
        let mut row = murdock_core::stack::of_pull_request(&mine, "main");
        (row.facts.host_only, row.facts.local, row.facts.on_origin) = (false, true, true);
        (row.facts.unpushed, row.facts.rewrites, row.facts.ahead) = (true, true, 1);
        murdock_core::stack::state::restate(&mut row);
        assert_eq!(row.state, BranchState::Unpushed { ahead: 1 });
        main.update(cx, |m, cx| {
            m.settings = None;
            lists(m, vec![row], Some(mine));
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("button push").is_some(), "Force push is there");
        assert!(cx.debug_bounds("button pull").is_none(), "Pull would bring the old commits back");
    }

    /// A build that failed where the host has no rules holds nothing up, so it is not said as why Merge is off.
    #[gpui::test]
    fn only_what_holds_the_merge_stands_beside_its_button(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = page_up(cx);
        fake.set_draft("feat", false);
        main.update(cx, |m, cx| {
            m.open_merge_preview(cx);
            if let Some(Load::Ready(c)) = m.reading.detail_mut() {
                (c.pr, c.builds) = (Some(fake.pr("feat")), vec![build("ci", BuildState::Failed)]);
            }
            let mut held = crate::app::state::RulesHeld::default();
            held.settle(Answer::ask(&*fake, id).1, None, &*fake);
            m.reading.rules = vec![((0, id), held)];
            assert!(m.why_held(page(m), None).is_some(), "an approval is missing");
            m.reading.rules[0].1.answer.as_mut().unwrap().rules = None;
            assert!(m.card_checks().is_none(), "Merge is on");
            assert_eq!(m.why_held(page(m), None), None);
        });
    }

    /// The card says how many builds run, Merge is on over them, and nothing of it moves as they come and end.
    #[gpui::test]
    fn builds_that_run_are_said_beside_a_merge_that_is_on(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = page_up(cx);
        fake.set_draft("feat", false);
        fake.require("");
        cx.simulate_resize(gpui::size(gpui::px(1440.), gpui::px(900.)));
        let mut stood = None;
        for (running, says) in [
            (0, None),
            (1, Some("1 build is still running")),
            (3, Some("3 builds are still running")),
            (0, None),
        ] {
            let builds: Vec<Build> = (0..running)
                .map(|n| build(&format!("ci-{n}"), BuildState::Running))
                .chain([build("lint", BuildState::Passed)])
                .collect();
            fake.set_builds(id, builds.clone());
            main.update(cx, |m, cx| {
                m.settings = None;
                if m.running.merge.is_none() {
                    m.open_merge_preview(cx);
                }
                if let Some(Load::Ready(c)) = m.reading.detail_mut() {
                    (c.pr, c.builds) = (Some(fake.pr("feat")), builds);
                }
                let mut held = crate::app::state::RulesHeld::default();
                held.settle(Answer::ask(&*fake, id).1, None, &*fake);
                m.reading.rules = vec![((0, id), held)];
                assert!(m.card_checks().is_none(), "Merge is on");
                assert_eq!(m.why_held(page(m), None).map(|(says, _)| says).as_deref(), says);
                crate::frames::notify(cx);
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let merge = cx.debug_bounds("button confirm-merge").expect("the card is up");
            assert_eq!(*stood.get_or_insert(merge), merge, "{running} run");
        }
        // With an approval missing they are still said, once: beside it where Merge goes over it, else above.
        fake.set_builds(id, vec![build("ci", BuildState::Running)]);
        for (needs, beside) in [("approvals=1;builds=1;bypass", true), ("approvals=1;builds=1", false)] {
            fake.require(needs);
            main.update(cx, |m, _| {
                if let Some(Load::Ready(c)) = m.reading.detail_mut() {
                    c.builds = vec![build("ci", BuildState::Running)];
                }
                let mut rules = Answer::ask(&*fake, id).1;
                let known = rules.rules.as_mut().unwrap();
                let builds = known.checks.iter_mut().find(|c| c.rule == Rule::Builds).unwrap();
                builds.blocks = false;
                let mut held = crate::app::state::RulesHeld::default();
                held.settle(rules, None, &*fake);
                m.reading.rules = vec![((0, id), held)];
                let foot = m.why_held(page(m), None).map(|(says, _)| says).unwrap();
                assert_eq!(foot.contains("1 build is still running"), beside, "{foot}");
                let above = m.card_warnings(page(m), Some(&foot));
                assert_eq!(above.iter().any(|w| w.contains("has not finished")), !beside, "{above:?}");
            });
        }
    }

    /// The host said no to a merge. The page and the card then say what they said before it, and Merge is on again
    /// with nobody pressing Refresh, also where the window is behind another meanwhile.
    #[gpui::test]
    fn a_refused_merge_can_be_tried_again(cx: &mut TestAppContext) {
        for behind in [false, true] {
            let (main, cx, fake, id, _dir) = page_up(cx);
            fake.set_draft("feat", false);
            fake.set_source_commit("feat", &"a".repeat(40));
            fake.require("");
            fake.set_builds(id, vec![build("ci", BuildState::Running)]);
            let opens = |cx: &mut VisualTestContext| {
                main.update(cx, |m, cx| {
                    m.settings = None;
                    m.open_merge_preview(cx);
                });
                cx.run_until_parked();
                main.read_with(cx, |m, _| (says(m), m.why_held(page(m), None), m.card_checks()))
            };
            main.update(cx, |m, cx| {
                let forge = m.repos[0].session.forge.clone();
                forge.invalidate_pr(id);
                let pr = forge.get_pr(id).unwrap();
                let mut row = murdock_core::stack::of_pull_request(&pr, "main");
                row.facts.head = None;
                lists(m, vec![row], Some(pr));
                m.reread_builds(cx);
            });
            cx.run_until_parked();
            let before = opens(cx);
            assert_eq!(before.2, None, "Merge is on: {before:?}");
            for again in 0..2 {
                fake.refuse_next("merge", 1, "a check has not passed");
                main.update(cx, |m, cx| {
                    m.submit_merge(cx);
                    assert!(m.running.merge.is_none(), "it is sent");
                    m.window.window_active = !behind;
                });
                cx.run_until_parked();
                let told = main.read_with(cx, |m, _| {
                    m.history.activity.iter().map(|a| a.text.to_string()).collect::<Vec<_>>()
                });
                assert_eq!(fake.calls("merge"), again + 1, "{told:?}");
                assert_eq!(main.read_with(cx, |m, _| says(m)), before.0, "the page, behind: {behind}");
                assert_eq!(opens(cx), before, "behind: {behind}, refused {} times", again + 1);
            }
        }
    }

    /// Merge on one that sits on another asks for stack merges and says of which; Fold merges nothing and asks for none.
    #[gpui::test]
    fn merge_up_a_stack_asks_for_stack_merges_and_fold_does_not(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = page_up(cx);
        fake.set_draft("feat", false);
        fake.open_as("ann", "low", "main");
        fake.update_pr_destination(id, "low").unwrap();
        main.update(cx, |m, cx| {
            let mine = |branch: &str| PullRequest { author_is_me: true, ..fake.pr(branch) };
            let rows = ["low", "feat"].map(|b| murdock_core::stack::of_pull_request(&mine(b), "main"));
            lists(m, rows.to_vec(), Some(mine("feat")));
            m.open_merge_preview(cx);
            assert_eq!(m.running.stack_setup.shut().and_then(|s| s.merges), Some(id));
            assert!(m.running.merge.is_none());
            m.running.pending_fold = Some((0, id));
            m.open_merge_preview(cx);
            assert!(m.running.stack_setup.is_none() && m.running.pending_fold.is_none());
            assert!(m.running.merge.as_ref().is_some_and(|c| c.fold.is_some()));
        });
    }

    /// A host whose rules still call it a draft after it said it is none: never shown as what it says
    /// now, asked again a few times, then taken at its word.
    #[test]
    fn a_host_that_has_not_caught_up_is_asked_again_and_then_believed() {
        let fake = FakeForge::new(ProviderKind::Bitbucket);
        let id = fake.open_as("ann", "feat", "main");
        fake.set_draft("feat", true);
        fake.require("approvals=1");
        let shown = PullRequest { draft: false, ..fake.pr("feat") };
        let mut held = crate::app::state::RulesHeld::default();
        let stands = |h: &crate::app::state::RulesHeld| h.answer.as_ref().unwrap().stands(&fake, &shown);
        for _ in 0..LATE_MOST {
            held.settle(Answer::ask(&fake, id).1, Some(&shown), &fake);
            assert!(held.again.is_some() && !stands(&held));
        }
        held.settle(Answer::ask(&fake, id).1, Some(&shown), &fake);
        assert!(held.again.is_none() && stands(&held));
        fake.set_draft("feat", false);
        held.settle(Answer::ask(&fake, id).1, Some(&shown), &fake);
        assert!(held.late == 0 && stands(&held), "caught up");
    }
}
