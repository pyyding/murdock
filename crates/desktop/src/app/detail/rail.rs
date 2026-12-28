use super::side::side_group;
use crate::rule::{Along, Parts};
use crate::typo::{Size, Typeset};
use gpui::prelude::*;

use crate::{
    app::{
        Load, Main,
        list::{row_says, sign_of, tone_of},
    },
    change::Change,
    icon::Icon,
    theme::{FONT_SM, FONT_XS, Theme},
    ui::{Tip, Tips, Tone},
};
use gpui::{ClickEvent, Context, Div, FontWeight, div, px};
use murdock_core::{
    forge::{PrState, access::Action},
    stack::{
        BranchInfo, BranchState,
        merge::Stage,
        newer,
        offers::{self, Wait},
    },
};

const RAIL_ROW_H: f32 = 38.;

const RAIL_FOLD: usize = 9;
const RAIL_NEAR: usize = 2;

fn rail_fold(t: &Theme, n: usize) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .h(px(RAIL_ROW_H / 2.))
        // grid: the gutter's width and its line's place, as `rail_gutter` draws them.
        .child(div().relative().w(px(22.)).h_full().flex_none().children((0..3).map(|k| {
            // glyph: three dots down the line where the folded branches would be.
            div()
                .absolute()
                .left(px(9.5))
                .top(px(3. + 6. * k as f32))
                .size(px(2.))
                .rounded_full()
                .bg(t.text_placeholder)
        })))
        .child(div().type_size(Size::Meta).text_color(t.text_muted).child(format!("{n} more")))
}

const RAIL_DOT_Y: f32 = 9.;

pub(in crate::app) struct Blocked {
    pub(in crate::app) says: String,
    pub(in crate::app) tone: Tone,
    pub(in crate::app) restack: Option<String>,
}

pub(in crate::app) fn blocked(state: &BranchState, (branch, destination): (&str, &str)) -> Option<Blocked> {
    match state {
        BranchState::NeedsUpdate => Some(Blocked {
            says: format!("{destination} moved"),
            tone: Tone::Warning,
            restack: Some("Rebase onto the moved parent and push; then it can merge".into()),
        }),
        BranchState::Unmergeable { onto } => Some(Blocked {
            says: format!("conflicts with {onto}"),
            tone: Tone::Danger,
            restack: Some(newer::restack_tip(branch, onto)),
        }),
        BranchState::Unpushed { ahead } => Some(Blocked {
            says: format!("{ahead} commit{} not pushed", if *ahead == 1 { "" } else { "s" }),
            tone: Tone::Warning,
            restack: None,
        }),
        BranchState::RemoteChanged | BranchState::Behind { .. } => {
            Some(Blocked { says: "origin has commits not here".into(), tone: Tone::Warning, restack: None })
        }
        BranchState::Diverged => Some(Blocked {
            says: "branch moved outside its tracked stack".into(),
            tone: Tone::Warning,
            restack: None,
        }),
        BranchState::ParentGone { parent, .. } => {
            Some(Blocked { says: format!("{parent} is gone"), tone: Tone::Warning, restack: None })
        }
        BranchState::Conflict => Some(Blocked { says: state.pill(), tone: Tone::Danger, restack: None }),
        _ => None,
    }
}

/// Why the pull request is not merged yet: the page's button and its menu ask here.
pub(in crate::app) fn unmerged(state: &BranchState, (branch, destination): (&str, &str)) -> Option<String> {
    match state {
        BranchState::Outdated { ahead, .. } if *ahead > 0 => {
            Some(format!("{ahead} commit{} not pushed; push first", if *ahead == 1 { "" } else { "s" }))
        }
        state => {
            blocked(state, (branch, destination)).map(|b| format!("{}; resolve this before merging", b.says))
        }
    }
}

fn rail_gutter(t: &Theme, tone: Tone, first: bool, last: bool, open: bool) -> Div {
    let line = |top: f32, h: f32| {
        crate::rule::line(Along::Down, Parts::Spine)
            .absolute()
            .left(px(10.))
            .top(px(top))
            .h(px(h))
            .bg(t.border)
    };
    let mark = match open {
        true => div().w(px(9.)).h(px(9.)).left(px(6.)).top(px(RAIL_DOT_Y - 4.5)).bg(tone.color(t)),
        false => div()
            .w(px(7.))
            .h(px(7.))
            .left(px(7.))
            .top(px(RAIL_DOT_Y - 3.5))
            .bg(t.editor)
            .border_1()
            .border_color(tone.color(t)),
    };
    div()
        .relative()
        .w(px(22.))
        .h(px(RAIL_ROW_H))
        .when(!first, |g| g.child(line(0., RAIL_DOT_Y)))
        .when(!last, |g| g.child(line(RAIL_DOT_Y, RAIL_ROW_H - RAIL_DOT_Y)))
        .child(mark.absolute().rounded_full())
}

impl crate::app::state::Home {
    pub(in crate::app) fn wait_below(&self, repo: usize, branch: &str) -> Option<Wait> {
        offers::wait_below(&self.branches(repo)?, branch)
    }

    pub(in crate::app) fn stack_chain_at(&self, repo: usize, branch: &str) -> Vec<BranchInfo> {
        let infos = self.branches(repo).unwrap_or_default();
        offers::stack_line(&infos, branch).into_iter().cloned().collect()
    }

    pub(in crate::app) fn ways_on(&self, repo: usize, branch: &str) -> Vec<BranchInfo> {
        let infos = self.branches(repo).unwrap_or_default();
        offers::ways_on(&infos, branch).into_iter().cloned().collect()
    }
}

/// How one of a stack stands, in the words and with the sign that every list of a stack has.
pub(in crate::app) struct Standing {
    pub(in crate::app) tone: Tone,
    pub(in crate::app) sign: Icon,
    pub(in crate::app) says: String,
}

/// The number of one of a stack.
pub(in crate::app) fn numbered(info: &BranchInfo) -> Option<u64> {
    info.page_pr().map(|pr| pr.id)
}

impl Main {
    pub(in crate::app) fn push_also_updates(&self, repo: usize, branch: &str) -> Vec<String> {
        let says = |i: &BranchInfo| match &i.pr {
            Some(pr) => format!("#{}", pr.id),
            None => i.branch.clone(),
        };
        self.goes_under(repo, branch).into_iter().map(says).collect()
    }

    /// The branches under `branch` that a push of it sends too.
    pub(in crate::app) fn goes_under(&self, repo: usize, branch: &str) -> Vec<&BranchInfo> {
        let chain = self.home.push_chain(repo, branch).into_iter().filter(|b| b != branch);
        chain.filter_map(|b| self.info_of(repo, &b)).filter(|i| i.facts.unpushed).collect()
    }

    pub(in crate::app) fn stack_chain(&self, c: &Change) -> Vec<BranchInfo> {
        match (self.reading.detail_repo(), c.branch()) {
            (Some(repo), Some(branch)) => self.home.stack_chain_at(repo, branch),
            _ => Vec::new(),
        }
    }

    pub(in crate::app) fn standing_in_stack(&self, repo: usize, info: &BranchInfo) -> Standing {
        let run = info.pr.as_ref().and_then(|p| self.cards.run_of(repo, p.id)?.says(p.id));
        match run {
            Some((says, Stage::Merged)) => Standing { tone: Tone::Purple, sign: Icon::PrMerged, says },
            Some((says, _)) => Standing { tone: tone_of(info), sign: sign_of(info), says },
            None => match numbered(info).and_then(|id| self.build_failed(repo, id)) {
                Some(failed) if info.in_review() => {
                    let says = format!("{} · {failed}", info.says_short());
                    Standing { tone: Tone::Danger, sign: Icon::Bang, says }
                }
                _ => Standing { tone: tone_of(info), sign: sign_of(info), says: info.says_short() },
            },
        }
    }

    pub(in crate::app) fn stack_ladder(
        &self,
        c: &Change,
        under: Option<Div>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let (repo, branch) = (self.reading.detail_repo()?, c.branch()?);
        let rail = self.stack_rail_with(repo, branch, under, t, cx)?;
        Some(rail.children(self.whole_stack(repo, branch, c, cx)))
    }

    fn whole_stack(&self, repo: usize, branch: &str, c: &Change, cx: &mut Context<Self>) -> Option<Div> {
        let mine = c.pr.as_ref().is_some_and(|p| p.state == PrState::Open && p.author_is_me && !p.draft);
        let merging = c.pr.as_ref().and_then(|p| self.cards.run_of(repo, p.id)).is_some_and(|r| r.going());
        if !mine || merging || !self.stack_merges_on(repo) || self.repos.denied(repo, Action::Merge).is_some()
        {
            return None;
        }
        let all = self.home.whole_stack(repo, branch);
        all.last().filter(|top| *top != branch)?;
        let n = all.len();
        Some(
            div().flex().mt_2().child(
                crate::ui::button("merge-whole-stack", format!("Merge whole stack ({n})"))
                    .icon(crate::icon::Icon::Merge)
                    .small()
                    .outlined()
                    .disabled(!matches!(self.reading.detail(), Some(Load::Ready(_))))
                    .tooltip("Preview the merge of them all, bottom first; nothing lands until you confirm")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_whole_stack(cx))),
            ),
        )
    }

    pub(in crate::app) fn stack_rail_with(
        &self,
        repo: usize,
        branch: &str,
        mut under: Option<Div>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let chain = self.chain_shown(repo, branch);
        if chain.len() < 2 {
            return None;
        }
        let here = chain.iter().position(|i| i.branch == branch)?;
        let last = chain.len() - 1;
        let mut col = side_group(t, format!("Stack · {} of {}", here + 1, chain.len()));
        let near = |ix: usize| ix == 0 || ix == last || ix.abs_diff(here) <= RAIL_NEAR;
        let long = chain.len() > RAIL_FOLD;
        let mut skipped = 0;
        for (ix, info) in chain.iter().enumerate() {
            if long && !near(ix) {
                skipped += 1;
                if ix + 1 < chain.len() && !near(ix + 1) {
                    continue;
                }
                col = col.child(rail_fold(t, skipped));
                skipped = 0;
                continue;
            }
            let open = ix == here;
            let Standing { tone, says, .. } = self.standing_in_stack(repo, info);
            let says = match numbered(info) {
                Some(id) => format!("#{id} · {says}"),
                None => says,
            };
            let mut row = div()
                .id(("rail", ix))
                .flex()
                .items_start()
                .gap_2()
                .h(px(RAIL_ROW_H))
                .child(rail_gutter(t, tone, ix == 0, ix == last, open))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .line_height(px(FONT_SM * 1.5))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_color(if open { t.text } else { t.text_placeholder })
                                .when(open, |d| d.font_weight(FontWeight::MEDIUM))
                                .child(info.title.clone()),
                        )
                        .child(
                            div()
                                .type_size(Size::Meta)
                                .line_height(px(FONT_XS * 1.5))
                                .text_color(t.text_muted)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(says),
                        ),
                )
                .relative();
            row = row.tip(Tip::of(info.branch.clone()).rows([row_says(info)]).beside());
            if !open {
                let info = (*info).clone();
                row =
                    row.cursor_pointer().hover(|s| s.text_color(t.text)).on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| this.open_in_place(repo, info.clone(), cx),
                    ));
            }
            col = col.child(row);
            if open && let Some(under) = under.take() {
                // grid: under the row's words, past the gutter and its gap, with the gutter's
                // line carried on to the next branch.
                let line = crate::rule::line(Along::Down, Parts::Spine)
                    .absolute()
                    .left(px(10.))
                    .top_0()
                    .bottom_0()
                    .bg(t.border);
                // grid: the same 30 px as the run's stop under a row.
                let hung = div().relative().pl(px(30.)).pb_1();
                col = col.child(hung.when(ix != last, |d| d.child(line)).child(under));
            }
            if let Some(stop) = self.run_stop(repo, &info.branch, t, cx) {
                // grid: under the row's words, past the gutter and its gap.
                col = col.child(stop.pl(px(30.)));
            }
        }
        if self.offers_stack_merges(repo) {
            col = col.child(self.stack_offer(repo, branch, t, cx));
        }
        Some(col)
    }

    fn stack_offer(&self, repo: usize, branch: &str, t: &Theme, cx: &mut Context<Self>) -> Div {
        let target = branch.to_string();
        div()
            .mt_2()
            .flex()
            .items_center()
            .gap_2()
            .child(crate::app::stackhelp::offer(
                self.repos[repo].session.forge.kind(),
                &self.reading.stack_help,
                t,
                cx,
            ))
            .child(
                crate::ui::button("stack-offer-setup", "Set up")
                    .small()
                    .tone(crate::ui::Tone::Accent)
                    .tooltip("Choose how stacks merge in this repository")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.open_stack_setup(repo, Some(target.clone()), cx)
                    })),
            )
            .child(
                crate::ui::button("stack-offer-close", "")
                    .icon(crate::icon::Icon::Close)
                    .small()
                    .tooltip("Not now: Settings › Repositories keeps it")
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.dismiss_stack_banner(repo, cx)),
                    ),
            )
    }
}

impl crate::app::state::Home {
    pub(super) fn push_chain(&self, repo: usize, branch: &str) -> Vec<String> {
        let Some(infos) = self.branches(repo) else { return vec![branch.to_string()] };
        let find = |b: &str| infos.iter().copied().find(|i| i.branch == b);
        let mut chain = vec![branch.to_string()];
        let mut cur = find(branch);
        while let Some(up) = cur.and_then(|i| i.parent.as_deref()).and_then(find) {
            let stop = chain.contains(&up.branch)
                || matches!(
                    up.state,
                    BranchState::Theirs { .. }
                        | BranchState::TrunkAhead { .. }
                        | BranchState::Branch { .. }
                        | BranchState::Local { .. }
                );
            if stop {
                break;
            }
            chain.insert(0, up.branch.clone());
            cur = Some(up);
        }
        chain
    }
}
