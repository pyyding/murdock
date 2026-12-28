//! The card of a row: all that its one line leaves out, and the pull requests of other repositories that name
//! the same task. It comes up where the pointer rests, or from the keyboard.

use std::{path::Path, rc::Rc, sync::Arc};

use gpui::{AnyElement, Div, FontWeight, Hsla, Stateful, Window, div, prelude::*, px};
use murdock_core::stack::{Answer, BranchInfo, BranchState, Stands, Word, asked_in, stands, word_in};

use super::list::row_says;
use super::row::{opened_by, who, word_tone};
use crate::hover::Hover;
use crate::icon::{self, Icon};
use crate::select;
use crate::theme::Theme;
use crate::typo::{Role, Size, Typeset};
use crate::ui::{Tone, avatar, face_of, hover_card, repo_mark};

const ALIGN: f32 = 8.;
pub(super) const FLOAT_W: f32 = 360.;
/// The narrowest the card is beside its row: under it, a title says too little.
const FLOAT_MIN: f32 = 280.;
/// Between it and the row, and the window.
const ROUND: f32 = crate::popup::GAP + 8.;
/// Under its row, the card starts where the author does.
const UNDER_IN: f32 = 114.;

/// Where the card stands, so it never lies on its own row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Spot {
    Beside(f32),
    Under,
}

impl Spot {
    /// With this much of the window free to the right of the row.
    pub(super) fn with(room: f32) -> Spot {
        let w = (room - ROUND).min(FLOAT_W);
        if w < FLOAT_MIN { Spot::Under } else { Spot::Beside(w) }
    }
}

pub(super) fn keys_of<'a>(infos: impl IntoIterator<Item = &'a BranchInfo>) -> Vec<String> {
    let infos: Vec<&BranchInfo> = infos.into_iter().collect();
    murdock_core::tracker::keys_in(infos.iter().flat_map(|i| [i.title.as_str(), i.branch.as_str()]))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pick {
    Own(usize),
    Line(usize),
}

pub(super) type Open = Rc<dyn Fn(&Pick, &mut Window, &mut gpui::App)>;

/// A pull request of another repository that names the same task.
pub(super) struct Line {
    pub(super) repo: String,
    pub(super) picture: Option<Arc<Path>>,
    /// Its repository, as the app counts them.
    pub(super) at: usize,
    pub(super) info: BranchInfo,
}

pub(super) struct Card {
    pub(super) repo: String,
    pub(super) picture: Option<Arc<Path>>,
    /// The branch, or the stack, its first branch first.
    pub(super) own: Vec<BranchInfo>,
    pub(super) lines: Vec<Line>,
}

pub(super) const COLUMN: select::Column = select::column::card("related");

/// The card, for the slot of its row.
pub(super) fn float(t: &Theme, ix: usize, hover: &Hover, spot: Spot, says: Card, open: Open) -> AnyElement {
    let says = select::grounded(COLUMN, card(t, ix, says, open));
    hung(t, hover, spot, |w| select::plain_page(COLUMN, says.w(px(w))))
}

fn hung<E: IntoElement>(t: &Theme, hover: &Hover, spot: Spot, card: impl FnOnce(f32) -> E) -> AnyElement {
    let at = crate::popup::Spot::default();
    let slot = div().absolute().inset_0().child(at.measures());
    let (slot, at, w) = match spot {
        Spot::Beside(w) => (slot.top(px(-ALIGN)), at.beside(), w),
        Spot::Under => (slot.left(px(UNDER_IN)), at, FLOAT_W),
    };
    slot.child(hover_card(t, hover, Some(at), "related-card", card(w))).into_any_element()
}

/// How many of a stack the card shows before it only counts them, and how many of other repositories.
const SHOWN: usize = 8;
const RELATIVES: usize = 4;
/// The picture or glyph a line starts with.
const MARK: f32 = 14.;
const LINE_H: f32 = 24.;

pub(super) fn card(t: &Theme, ix: usize, card: Card, open: Open) -> Stateful<Div> {
    let el = div()
        .id(("related", ix))
        .debug_selector(|| "row-card".into())
        .w(px(FLOAT_W))
        .flex()
        .flex_col()
        .px_4()
        .py(px(14.)) // grid: a line's own height is the rest of it.
        .font_features(gpui::FontFeatures::default());
    let Some(says) = stands(&card.own) else { return el };
    let first = &card.own[0];
    let title = div()
        .pb_2()
        .type_size(Size::Body)
        .text_color(t.text)
        .font_weight(FontWeight::MEDIUM)
        .child(select::read(super::row::titled(first).into_owned()));
    let mark = repo_mark(&card.repo, card.picture.as_ref(), MARK);
    let place = line(t, mark)
        .child(div().min_w_0().truncate().text_color(t.text).child(select::read(card.repo.clone())))
        .children(
            first.pr.as_ref().map(|pr| div().flex_none().child(select::read(format!("#{}", pr.id)).beside())),
        );
    let el = el
        .child(title)
        .child(place)
        .child(line(t, glyph(Icon::Branch, t.text_muted)).child(cut(&first.branch)))
        .child(line(t, who(t, first, MARK)).child(cut(&owner(first))))
        .child(rule(t));
    let el = match card.own.len() {
        1 => el.children(asked_lines(t, &card.own)),
        _ => stack_lines(t, ix, el, &card.own, &says, &open),
    };
    let trouble = (!says.word.about_reviews()).then(|| {
        let ink = word_tone(&says).color(t);
        div().py_1().typeset(t, Role::SmallMuted).text_color(ink).child(select::label(row_says(says.about)))
    });
    let said: u64 = card.own.iter().filter_map(|i| i.pr.as_ref()).map(|p| p.comment_count).sum();
    let newest = card.own.iter().map(|i| i.updated.as_str()).max().unwrap_or("");
    let el = el
        .children(trouble)
        .children((said > 0).then(|| {
            let says = format!("{said} comment{}", super::plural(said as usize));
            line(t, glyph(Icon::Comment, t.text_muted)).child(select::label(says))
        }))
        .child(line(t, glyph(Icon::History, t.text_muted)).child(select::read(crate::when::exact(newest))));
    if card.lines.is_empty() {
        return el;
    }
    let past = card.lines.len().saturating_sub(RELATIVES);
    let others = card.lines.into_iter().take(RELATIVES).enumerate().map(|(n, l)| {
        let says = stands(std::slice::from_ref(&l.info)).map(|s| word(t, &s, s.word.says()));
        let open = open.clone();
        pressed(t, ("related-line", ix * 100 + n), format!("{}, {}", l.repo, l.info.title))
            .on_click(move |_, window, cx| open(&Pick::Line(n), window, cx))
            .child(repo_mark(&l.repo, l.picture.as_ref(), MARK))
            .child(div().flex_none().text_color(t.text).child(l.repo.clone()))
            .child(cut(&l.info.title).flex_1())
            .children(says)
    });
    el.child(rule(t))
        .child(div().pb_1().typeset(t, Role::SmallFaint).child(select::label("Also in other repositories")))
        .children(others)
        .children((past > 0).then(|| line(t, div()).child(select::label(format!("+{past} more")))))
}

fn rule(t: &Theme) -> Div {
    // grid: a hairline between the card's parts.
    div().flex_none().h(px(1.)).my_2().bg(t.border_variant)
}

fn glyph(i: Icon, ink: Hsla) -> AnyElement {
    let glyph = icon::draw(i, ink).size(px(icon::SIZE_SM));
    div().flex_none().w(px(MARK)).flex().justify_center().child(glyph).into_any_element()
}

fn line(t: &Theme, mark: impl IntoElement) -> Div {
    let el = div().flex().flex_none().items_center().gap_2().h(px(LINE_H)).min_w_0();
    el.whitespace_nowrap().typeset(t, Role::SmallMuted).child(mark)
}

/// A line that opens what it says.
fn pressed(t: &Theme, id: impl Into<gpui::ElementId>, says: String) -> Stateful<Div> {
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(says)
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .h(px(LINE_H))
        // Its words start where the others do, and its ground a little before them.
        .mx(px(-PRESS_PAD))
        .px(px(PRESS_PAD))
        .rounded_md()
        .whitespace_nowrap()
        .typeset(t, Role::SmallMuted)
        .cursor_pointer()
        .on_mouse_down(gpui::MouseButton::Left, select::keep_off)
        .hover(|s| s.bg(t.ghost_hover))
}

const PRESS_PAD: f32 = 6.;

fn cut(text: &str) -> Div {
    div().min_w_0().truncate().child(select::read(text.to_string()).pressed())
}

fn owner(info: &BranchInfo) -> String {
    match (&info.pr, &info.state) {
        (Some(pr), _) => opened_by(pr),
        (None, BranchState::Local { commits } | BranchState::Branch { commits }) if info.facts.local => {
            format!("Yours, {commits} commit{}, only on this computer", super::plural(*commits))
        }
        (None, _) if !info.facts.local => "Only on origin".into(),
        _ => "Yours, on this computer".into(),
    }
}

fn word(t: &Theme, says: &Stands<'_>, text: &str) -> Div {
    div().flex_none().text_color(word_tone(says).color(t)).child(text.to_string())
}

/// Who was asked, and what they said, one to a line.
fn asked_lines(t: &Theme, own: &[BranchInfo]) -> Vec<Div> {
    let people = asked_in(own).into_iter().map(|who| {
        let (says, tone) = match (who.answer, who.is_me) {
            (Answer::Approved, true) => ("You approved".into(), Tone::Success),
            (Answer::Approved, _) => (format!("{} approved", who.name), Tone::Success),
            (Answer::Changes, true) => ("You ask for changes".into(), Tone::Danger),
            (Answer::Changes, _) => (format!("{} asks for changes", who.name), Tone::Danger),
            (Answer::Asked, true) => ("You are asked to review".into(), Tone::Accent),
            (Answer::Asked, _) => (format!("Waits for {}", who.name), Tone::Neutral),
        };
        let face = avatar(t, who.name, MARK, face_of(who.avatar).as_ref());
        line(t, face).child(cut(&says).text_color(tone.color(t)))
    });
    let lines: Vec<Div> = people.collect();
    let open = own.iter().any(|i| i.pr.as_ref().is_some_and(|p| !super::row::is_over(p)));
    match lines.is_empty() && open {
        true => {
            vec![
                line(t, glyph(Icon::ReviewRequested, t.text_muted))
                    .child(select::label("Nobody is asked to review it")),
            ]
        }
        false => lines,
    }
}

/// Each pull request of a stack with its own word, the one the row speaks of in front, then who said what of
/// which.
fn stack_lines(
    t: &Theme,
    ix: usize,
    el: Stateful<Div>,
    own: &[BranchInfo],
    says: &Stands<'_>,
    open: &Open,
) -> Stateful<Div> {
    let wide = own.iter().filter_map(|i| i.pr.as_ref()).map(|p| p.id).max().unwrap_or(0);
    // glyph: as wide as the longest number, a digit at a time.
    let number_w = 12. + 8. * wide.to_string().len() as f32;
    let from = own.iter().position(|i| std::ptr::eq(i, says.about)).unwrap_or(0);
    // The one it speaks of is always among those shown.
    let from = from.saturating_sub(SHOWN - 1).min(own.len().saturating_sub(SHOWN));
    let shown = own.iter().enumerate().skip(from).take(SHOWN).map(|(m, info)| {
        let one = Stands { word: word_in(own, m), about: info, all_approved: info.approved() };
        let front = std::ptr::eq(info, says.about);
        let text = match one.word {
            Word::Merge => Word::Approved.says(),
            w => w.says(),
        };
        let open = open.clone();
        let number = info.pr.as_ref().map(|p| format!("#{}", p.id));
        let spoken = format!(
            "{}{}, {text}",
            number.as_ref().map(|n| format!("{n}, ")).unwrap_or_default(),
            info.title
        );
        pressed(t, ("related-member", ix * 100 + m), spoken)
            .when(front, |d| d.text_color(t.text))
            .on_click(move |_, window, cx| open(&Pick::Own(m), window, cx))
            .child(div().flex_none().w(px(number_w)).children(number))
            .child(cut(&info.title).flex_1())
            .child(word(t, &one, text))
    });
    let past = own.len().saturating_sub(SHOWN);
    let said = own.iter().filter(|i| i.in_review());
    let mut by: Vec<(String, Answer, Vec<u64>)> = Vec::new();
    for pr in said.filter_map(|i| i.pr.as_ref()) {
        for r in pr.reviewers.iter().filter(|r| !r.unanswered()) {
            let answer = if r.changes_requested { Answer::Changes } else { Answer::Approved };
            match by.iter_mut().find(|(n, a, _)| *n == r.name && *a == answer) {
                Some((_, _, of)) => of.push(pr.id),
                None => by.push((r.name.clone(), answer, vec![pr.id])),
            }
        }
    }
    by.sort_by_key(|(_, answer, _)| *answer != Answer::Changes);
    let by = by.into_iter().map(|(name, answer, of)| {
        let of: Vec<String> = of.iter().map(|id| format!("#{id}")).collect();
        let (icon, says, tone) = match answer {
            Answer::Changes => (Icon::Edit, "asks for changes in", Tone::Danger),
            _ => (Icon::Passed, "approved", Tone::Success),
        };
        let ink = tone.color(t);
        let words = format!("{name} {says} {}", of.join(", "));
        line(t, glyph(icon, ink)).child(cut(&words).text_color(ink))
    });
    el.children(shown)
        .children(
            (past > 0).then(|| line(t, div()).child(select::label(format!("{past} more in this stack")))),
        )
        .child(rule(t))
        .children(by)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::BRANCH_ROW_H;
    use gpui::{Bounds, Context, Pixels, Render, TestAppContext, size};

    #[test]
    fn the_card_never_lies_on_its_own_row() {
        for room in (0..1000).map(|r| r as f32) {
            match Spot::with(room) {
                Spot::Beside(w) => assert!((FLOAT_MIN..=FLOAT_W).contains(&w) && w + ROUND <= room),
                Spot::Under => assert!(room < FLOAT_MIN + ROUND),
            }
        }
    }

    const LIST: f32 = 800.;

    /// A list in the middle of its window, the row with a card this far down, and how high the card is.
    struct OnRow(Hover, f32, f32);

    impl Render for OnRow {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let all = f32::from(window.viewport_size().width);
            let list = LIST.min(all);
            let row = div().w_full().h(px(BRANCH_ROW_H)).debug_selector(|| "row".into());
            let card = |w| div().w(px(w)).h(px(self.2)).debug_selector(|| "card".into());
            let row = row.child(hung(Theme::of(window), &self.0, Spot::with((all - list) / 2.), card));
            let list = div().w(px(list)).flex_none().pt(px(self.1)).child(row);
            div().size_full().flex().justify_center().child(list)
        }
    }

    /// Whatever pixels the window has: right of the list if it fits there, else under the row, and over it at the
    /// window's foot.
    #[gpui::test]
    fn the_card_is_drawn_right_of_its_row_or_under_it(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, _| OnRow(Hover::soon(), 0., 40.));
        let (tall, high) = (600., [40., 240.]);
        for scale in [1., 1.25, 1.5, 2.] {
            cx.simulate_scale_factor_change(scale);
            for wide in (500..=1600).step_by(51).chain(1384..1390) {
                cx.simulate_resize(size(px(wide as f32), px(tall)));
                for (top, high) in high.into_iter().flat_map(|h| [0., 301., 562.].map(|top| (top, h))) {
                    view.update(cx, |v, cx| {
                        (v.1, v.2) = (top, high);
                        v.0.clone().pin(0, cx);
                        cx.notify();
                    });
                    cx.run_until_parked();
                    let at = |cx: &mut gpui::VisualTestContext, name| -> Bounds<Pixels> {
                        cx.debug_bounds(name).unwrap()
                    };
                    let (row, card) = (at(cx, "row"), at(cx, "card"));
                    let says = format!("{high} at {top} in {wide}, scale {scale}: {card:?} of {row:?}");
                    assert!(card.top() >= px(0.) && card.bottom() <= px(tall), "{says}");
                    match Spot::with((wide as f32 - LIST.min(wide as f32)) / 2.) {
                        Spot::Beside(_) => assert!(card.left() >= row.right(), "{says}"),
                        Spot::Under => {
                            assert!(card.top() >= row.bottom() || card.bottom() <= row.top(), "{says}")
                        }
                    }
                }
            }
        }
    }
}
