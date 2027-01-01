//! One pull request, branch or stack of the list, on one line: its repository, whose it is, the word that
//! says whose move it is, its title, then what was said of it, who is asked to review it, and its age.
//! What it starts with has the same columns in every row. What it ends with stands against the right edge, so
//! what a row has not got leaves no hole.

use std::{path::Path, sync::Arc};

use gpui::{AnyElement, Div, FontWeight, Stateful, div, prelude::*, px};
use murdock_core::forge::{PrState, PullRequest, Tracker};
use murdock_core::stack::{
    Answer, Asked, BranchInfo, BranchState, Merging, Short, Stands, Turn, Word, asked_in, stands,
};

use super::coming::Late;
use super::list::{Fill, ROW_GUTTER};
use crate::icon::{self, Icon};
use crate::theme::{
    BRANCH_ROW_H, Theme,
    list_pane::{ListPane, Lying},
};
use crate::typo::{Role, Size, Typeset};
use crate::ui::{Tips, Tone, avatar, face_of, repo_mark, skeleton_block_at, spinner};
use crate::{select, when};

pub(super) const ROW_PAD: f32 = super::home::PANE_PAD - ROW_GUTTER;
/// Between two rows' fills, half of it over a row.
pub(super) const ROW_GAP: f32 = 2.;
/// The repository's column, its picture, and what parts it from the author.
const PLACE_W: f32 = 106.;
pub(super) const PLACE_PIC: f32 = 18.;
const PLACE_GAP: f32 = 10.;
/// The author's face.
const FACE: f32 = 20.;
/// The author and where it stands, so every title starts in one place.
const WORD_W: f32 = 104.;
/// The least between where it stands and the title.
#[cfg(test)]
const STANDS_APART: f32 = 6.;
const ASKED_FACE: f32 = 16.;
const ASKED_OVER: f32 = 4.;
/// What parts one face from the next.
const ASKED_RING: f32 = 2.;
/// How many reviewers have a face. With more than this, one fewer does and a number says the rest.
const ASKED_MOST: usize = 3;
const BADGE: f32 = 9.;
/// Between the title and what the row ends with, and between two of those.
const TRAIL_GAP: f32 = 12.;
/// A date still being read.
const AGE_W: f32 = 32.;
/// No taller than the letters it stands for.
const PENDING_WORDS_H: f32 = 8.;
/// In a row narrower than this the repository is its picture.
pub(super) const NAMED_FROM: f32 = 560.;
/// Narrower than these a title has no room beside the counts, and then beside the faces.
const MARKED_FROM: f32 = 520.;
const ASKED_FROM: f32 = 360.;

/// The repository of a row.
#[derive(Clone)]
pub(super) struct Place<'a> {
    pub(super) name: &'a str,
    pub(super) picture: Option<&'a Arc<Path>>,
    /// Every row is of this one: it steps back, and keeps its place.
    pub(super) alone: bool,
}

/// What a row is drawn from.
pub(super) struct Look<'a> {
    /// The branch, or the whole stack, its first branch first.
    pub(super) members: &'a [BranchInfo],
    pub(super) place: Place<'a>,
    pub(super) w: f32,
    pub(super) fill: Fill,
    pub(super) links: Option<&'a Tracker>,
    /// Something works on it.
    pub(super) busy: bool,
    /// The pull requests of it that have a failed build.
    pub(super) failed: Vec<u64>,
    /// How many comments of mine on it are not sent yet.
    pub(super) unsent: usize,
    /// How far its stack's merge is.
    pub(super) merging: Option<Merging>,
    /// The number it was searched for by, which it then says.
    pub(super) numbered: Option<u64>,
    /// The field its branch is renamed in.
    pub(super) renaming: Option<AnyElement>,
    /// What else this view says of it.
    pub(super) end: Option<Div>,
    /// What answers it, up while the pointer is on the row.
    pub(super) answers: Option<(gpui::SharedString, Div)>,
}

impl<'a> Look<'a> {
    pub(super) fn of(members: &'a [BranchInfo], place: Place<'a>, w: f32) -> Look<'a> {
        Look {
            members,
            place,
            w,
            fill: Fill::None,
            links: None,
            busy: false,
            failed: Vec::new(),
            unsent: 0,
            merging: None,
            numbered: None,
            renaming: None,
            end: None,
            answers: None,
        }
    }
}

pub(super) fn slot(id: impl Into<gpui::ElementId>) -> Stateful<Div> {
    div().id(id).w_full().h(px(BRANCH_ROW_H)).flex().px(px(ROW_GUTTER)).py(px(ROW_GAP / 2.))
}

pub(super) const FILL_ROUND: f32 = 10.;

/// `on` is the row's own ground, worked out once from the window's theme and never from the row's inks.
pub(super) fn ground(on: &Lying, fill: Fill) -> Stateful<Div> {
    div()
        .id("row-ground")
        .debug_selector(|| "row-fill".into())
        .relative()
        .flex()
        .items_center()
        .size_full()
        .min_w_0()
        .px(px(ROW_PAD))
        .rounded(px(FILL_ROUND))
        .when(fill.lit(), |r| r.bg(on.fill))
        .children(fill.keyed().then(|| crate::ui::key_ring(&on.inks).rounded(px(FILL_ROUND))))
}

/// The columns every kind of row starts with: they stand under each other.
fn column(name: &'static str, w: f32) -> Div {
    div().debug_selector(|| name.into()).flex().flex_none().items_center().gap_2().w(px(w))
}

fn word_column() -> Div {
    column("row-word", WORD_W)
}

fn place_column(named: bool) -> Div {
    column("row-place", if named { PLACE_W } else { PLACE_PIC }).mr(px(PLACE_GAP))
}

pub(super) fn row(t: &Theme, ix: usize, look: Look<'_>) -> Stateful<Div> {
    let pane = ListPane::of(t);
    let on = look.fill.lying(&pane);
    let t = &on.inks;
    let Some(says) = stands(look.members) else { return slot(("row", ix)) };
    let (first, stacked) = (&look.members[0], look.members.len() > 1);
    let asked = asked_in(look.members);
    let short = says.short(look.members, &look.failed, look.merging);
    let in_full = (stacked || look.merging.is_some()).then(|| short.in_full(&says));
    let late = late_draft(&says, short);
    let in_full = in_full.or_else(|| late.then(|| super::list::row_says(says.about)));
    let spoken = spoken(look.members, in_full.as_deref().unwrap_or(says.word.says()), &asked);
    let quiet = matches!(says.turn(), Turn::NotReady | Turn::NotKnown | Turn::Done);
    let links = look.links.or_else(|| first.pr.as_ref().and_then(|p| p.tracker.as_ref()));
    let newest = look.members.iter().map(|i| i.updated.as_str()).max().unwrap_or("");

    let word = word_of(t, &says, short, stacked, in_full);
    let number = look.numbered.map(|id| {
        let el = div().flex_none().type_size(Size::Body).font_weight(FontWeight::MEDIUM);
        el.text_color(t.text_accent).child(format!("#{id}"))
    });
    let name = match look.renaming {
        Some(field) => div().flex_1().min_w_0().child(field),
        None => title(t, &titled(first), look.members.iter().any(|i| i.current), links, quiet),
    };
    let age = when::short(newest);
    let age = (look.busy || !age.is_empty()).then(|| {
        let el = div().debug_selector(|| "row-age".into()).relative().whitespace_nowrap();
        let el = el.typeset(t, Role::SmallMuted);
        if !look.busy {
            return el.child(age).into_any_element();
        }
        // It turns where the date was, which keeps its room to the pixel, so nothing beside it moves.
        let turns = div().absolute().inset_0().flex().items_center().justify_end();
        let el = match age.is_empty() {
            true => el.size(px(icon::SIZE)),
            false => el.child(div().invisible().child(age)),
        };
        el.child(turns.child(spinner(t.text_muted))).into_any_element()
    });
    let room = |from: f32| look.w >= from;
    let said = room(MARKED_FROM).then(|| comments(t, look.members, look.unsent)).flatten();
    let end = look.end.filter(|_| room(MARKED_FROM));
    let asked = (room(ASKED_FROM) && !asked.is_empty()).then(|| faces(&pane, on, &asked));
    // What is read last, how much was said, stands first: it takes its room from the title alone.
    let trail: Vec<AnyElement> =
        [said, end, asked].into_iter().flatten().map(IntoElement::into_any_element).chain(age).collect();
    let last = trail.len();
    let trail = trail.into_iter().enumerate().map(|(n, el)| {
        // Counted from the right edge.
        div().debug_selector(move || format!("row-trail-{}", last - 1 - n)).flex_none().child(el)
    });
    let trail = (last > 0).then(|| {
        let el = div().flex().flex_none().items_center().ml(px(TRAIL_GAP)).gap(px(TRAIL_GAP));
        el.children(trail)
    });
    let line = ground(on, look.fill)
        .child(place_in(t, &look.place, look.w))
        .child(word)
        .child(
            div()
                .debug_selector(|| "row-title".into())
                .flex()
                .flex_1()
                .items_center()
                .gap_2()
                .min_w_0()
                .ml_2()
                .children(number)
                .child(name),
        )
        .children(trail);
    let line = match look.answers {
        Some((key, answers)) => {
            let over = div()
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(ROW_PAD))
                .flex()
                .items_center()
                .pl_4()
                .bg(on.fill)
                .child(answers);
            crate::reveal::over(line, key, over)
        }
        None => line,
    };
    slot(("row", ix)).role(gpui::Role::Button).aria_label(spoken).cursor_pointer().child(line)
}

/// What a row is called. Trunk's own commits have no title but how many there are.
pub(super) fn titled(info: &BranchInfo) -> std::borrow::Cow<'_, str> {
    match info.state {
        BranchState::TrunkAhead { ahead } => {
            format!("{} on {}", super::list::commit_count(ahead), info.branch).into()
        }
        _ => info.title.as_str().into(),
    }
}

/// What a screen reader says a row is: its title, where it stands, and who said what of it.
fn spoken(members: &[BranchInfo], says: &str, asked: &[Asked<'_>]) -> String {
    let (first, stacked) = (&members[0], members.len() > 1);
    let number = first.pr.as_ref().map(|p| format!("#{}, ", p.id)).unwrap_or_default();
    let mut out = format!("{number}{}, {}", titled(first), says);
    if stacked {
        out.push_str(&format!(", a stack of {}", members.len()));
    }
    for who in asked {
        out.push_str(&format!(", {} {}", who.name, answer_says(who.answer)));
    }
    out
}

pub(super) fn answer_says(answer: Answer) -> &'static str {
    match answer {
        Answer::Approved => "approved",
        Answer::Asked => "is asked",
        Answer::Changes => "asks for changes",
    }
}

/// A word's colour. Success is said of a stack only when all of it is approved.
pub(super) fn word_tone(says: &Stands<'_>) -> Tone {
    match says.word {
        Word::Review => Tone::Accent,
        Word::Resolve | Word::Rebasing | Word::Fix | Word::Changes => Tone::Danger,
        Word::Push | Word::Pull | Word::Restack | Word::Retrack | Word::ParentGone => Tone::Warning,
        Word::Merge | Word::Approved if says.all_approved => Tone::Success,
        Word::Merge => Tone::Accent,
        Word::Merged => Tone::Purple,
        Word::Approved
        | Word::Waiting
        | Word::Open
        | Word::Draft
        | Word::Local
        | Word::Branch
        | Word::NotKnown
        | Word::Declined => Tone::Neutral,
    }
}

pub(super) fn place_in(t: &Theme, place: &Place<'_>, w: f32) -> Div {
    let named = w >= NAMED_FROM;
    let picture = div().flex_none().child(repo_mark(place.name, place.picture, PLACE_PIC));
    place_column(named)
        // scale: the one repository there is says nothing new in each row.
        .child(picture.when(place.alone, |p| p.opacity(0.45)))
        .children(named.then(|| {
            let name = words().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis();
            match place.alone {
                true => name.typeset(t, Role::SmallFaint),
                false => name.typeset(t, Role::Small).font_weight(FontWeight::MEDIUM),
            }
            .child(place.name.to_string())
        }))
}

/// Whose a branch is: its author, or a glyph, so no row has a hole there.
pub(super) fn who(t: &Theme, info: &BranchInfo, size: f32) -> AnyElement {
    match &info.pr {
        Some(pr) => avatar(t, &pr.author, size, face_of(pr.author_avatar.as_deref()).as_ref()),
        None if info.facts.placed => glyph_face(t, Icon::Laptop, size),
        None => glyph_face(t, Icon::Branch, size),
    }
}

fn glyph_face(t: &Theme, glyph: Icon, size: f32) -> AnyElement {
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(t.text_muted.opacity(0.14)) // scale: the faint disc an initials avatar sits in
        .child(icon::draw(glyph, t.text_muted).size(px(size * 0.6))) // glyph: icon within the disc
        .into_any_element()
}

/// Text that is no column of numbers: the figures those are set in (`theme::font`) part words at their hyphens.
fn words() -> Div {
    div().font_features(gpui::FontFeatures::default())
}

fn title(t: &Theme, text: &str, current: bool, links: Option<&Tracker>, quiet: bool) -> Div {
    let ink = if quiet { t.text_muted } else { t.text };
    let prose = crate::inline::Prose::plain(text.to_string()).linked(links);
    let el = words()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .type_size(Size::Body)
        .text_color(ink)
        // The one thing in the row that speaks; the branch that is checked out, a step more.
        .font_weight(if current { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM });
    match prose.links.is_empty() {
        true => el.child(prose.text),
        false => el.child(select::linked_line(&select::in_title(t, ink), &prose)),
    }
}

/// The word is of a draft that is out of date, which a sign beside it says.
fn late_draft(says: &Stands<'_>, short: Short) -> bool {
    short == Short::Word(Word::Draft) && matches!(says.about.state, BranchState::Outdated { .. })
}

/// Whose it is, and where it stands.
fn word_of(t: &Theme, says: &Stands<'_>, short: Short, stacked: bool, in_full: Option<String>) -> Div {
    let face = match short {
        Short::Word(of) if stacked && is_long(of) => glyph_face(t, Icon::Stacks, FACE),
        _ => who(t, says.about, FACE),
    };
    word_column().child(face).child(where_it_stands(t, says, short, stacked, in_full))
}

/// Beside these there is no room for the stack's mark, which then stands where the face does.
fn is_long(word: Word) -> bool {
    matches!(word, Word::NotKnown | Word::Rebasing | Word::ParentGone)
}

/// Where it stands, as short as it goes. What is said of a stack has the stack's mark before it, and in full in
/// its tooltip.
fn where_it_stands(
    t: &Theme,
    says: &Stands<'_>,
    short: Short,
    stacked: bool,
    in_full: Option<String>,
) -> AnyElement {
    let el = div().debug_selector(|| "row-stands".into());
    let el = el.flex().flex_none().items_center().gap_1().whitespace_nowrap();
    let el = el.typeset(t, Role::Small).font_weight(FontWeight::MEDIUM);
    let word = word_tone(says).color(t);
    let Some(in_full) = in_full else {
        return el.text_color(word).child(says.word.says()).into_any_element();
    };
    let sign = |glyph: Icon, ink| icon::draw(glyph, ink).size(px(icon::SIZE_SM));
    let of_stack = |ink| icon::draw(Icon::Stacks, ink).size(px(icon::SIZE));
    let el =
        match short {
            Short::Word(of) if is_long(of) => el.text_color(word).child(of.says()),
            Short::Word(of) => el
                .children(stacked.then(|| of_stack(t.text_muted)))
                .text_color(word)
                .child(of.says())
                .children(late_draft(says, short).then(|| {
                    div().debug_selector(|| "row-late".into()).child(sign(Icon::Refresh, t.warning))
                })),
            Short::Merging(so_far) => {
                let says = match so_far {
                    Merging::Each { merged, of } => format!("{merged} of {of}"),
                    Merging::AllAtOnce { .. } => "Merging".into(),
                };
                el.child(of_stack(t.text_muted)).text_color(t.text).child(says)
            }
            Short::Reviews { approved, of, wrong, .. } => {
                let all = approved == of && wrong == 0;
                let (mark, ink) = if all { (t.success, t.success) } else { (t.text_muted, t.text) };
                // As wide as when all are approved: a digit more moves nothing after it.
                let count = div()
                    .relative()
                    .child(div().invisible().child(format!("{of}/{of}")))
                    .child(div().absolute().top_0().right_0().child(format!("{approved}/{of}")));
                let objects = (wrong > 0).then(|| {
                    let el = div().debug_selector(|| "row-objects".into());
                    let el = el.flex().flex_none().items_center().text_color(t.error);
                    // Two digits have no room in the column beside a count of two.
                    el.child(sign(Icon::Bang, t.error)).children((wrong < 10).then(|| wrong.to_string()))
                });
                el.child(of_stack(mark))
                    .text_color(ink)
                    .child(count)
                    .children(all.then(|| {
                        div().debug_selector(|| "row-tick".into()).child(sign(Icon::Tick, t.success))
                    }))
                    .children(objects)
            }
        };
    el.id("row-stands").tip(in_full).into_any_element()
}

/// How much was said of it, with what I have not sent yet, which gives it the colour of what waits.
fn comments(t: &Theme, members: &[BranchInfo], unsent: usize) -> Option<Div> {
    let there: u64 = members.iter().filter_map(|i| i.pr.as_ref()).map(|p| p.comment_count).sum();
    let said = there + unsent as u64;
    let ink = if unsent > 0 { t.warning } else { t.text_muted };
    (said > 0).then(|| {
        let el = div().flex().flex_none().items_center().gap_1().typeset(t, Role::SmallMuted);
        let el = el.text_color(ink).child(icon::draw(Icon::Comment, ink).size(px(icon::SIZE_SM)));
        let el = el.child(said.to_string());
        match unsent {
            0 => el,
            n => {
                let says = format!("{n} comment{} of mine not sent yet", murdock_core::text::plural(n));
                div().child(el.id("row-unsent").tip(says))
            }
        }
    })
}

/// Who is asked to review it, on top of each other from the right, the first at the top so no mark is hidden.
fn faces(pane: &ListPane, on: &Lying, asked: &[Asked<'_>]) -> Div {
    let t = &on.inks;
    let shown = if asked.len() > ASKED_MOST { ASKED_MOST - 1 } else { asked.len() };
    let rest = asked.len() - shown;
    // The ground around one, which parts it from what it lies on.
    let ring = |el: AnyElement| {
        let ring = div().p(px(ASKED_RING)).rounded_full().bg(on.fill).child(el); // glyph: the ring around a face.
        div().flex_none().m(px(-ASKED_RING)).child(ring) // glyph: it takes no room.
    };
    let pill = (rest > 0).then(|| {
        let says = div()
            .h(px(ASKED_FACE))
            .flex()
            .items_center()
            .rounded_full()
            .pl(px(5.)) // glyph: what the face over it leaves free.
            .pr(px(3.)) // glyph: as its round end.
            .bg(t.border.alpha(1.))
            .text_size(px(BADGE)) // glyph: a number inside a face's height.
            .text_color(t.text_muted)
            .child(format!("+{rest}"));
        ring(says.into_any_element()).into_any_element()
    });
    let people = asked[..shown].iter().rev().map(|who| {
        let face = avatar(t, who.name, ASKED_FACE, face_of(who.avatar).as_ref());
        let badge = match who.answer {
            Answer::Asked => None,
            Answer::Approved => Some((pane.approved, Icon::Tick)),
            Answer::Changes => Some((pane.objects, Icon::Bang)),
        };
        let badge = badge.map(|(ground, glyph)| {
            div()
                .absolute()
                // glyph: on the face's shoulder.
                .right(px(-1.))
                .bottom(px(-1.))
                .size(px(BADGE))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(ground)
                .child(icon::draw(glyph, gpui::white()).size(px(BADGE - 2.)))
        });
        ring(face).relative().children(badge).into_any_element()
    });
    let mut el =
        div().debug_selector(|| "row-asked".into()).flex().flex_row_reverse().flex_none().items_center();
    for (k, face) in pill.into_iter().chain(people).enumerate() {
        // glyph: each lies on the one to its right.
        el = el.child(div().flex_none().when(k > 0, |d| d.mr(px(-ASKED_OVER))).child(face));
    }
    el
}

/// A row still being read: what it will say, where it will stand.
pub(super) fn pending(t: &Theme, ix: usize, w: f32, site: &'static str) -> Stateful<Div> {
    let block = || skeleton_block_at(t, site).flex_none();
    let words = |w: f32| block().h(px(PENDING_WORDS_H)).w(px(w));
    let named = w >= NAMED_FROM;
    let place =
        place_column(named).child(block().size(px(PLACE_PIC))).children(named.then(|| words(PLACE_W * 0.55)));
    let word = word_column()
        .child(block().size(px(FACE)).rounded_full())
        .child(words(WORD_W * 0.4).debug_selector(|| "row-stands".into()));
    // Titles are not all as long as each other.
    let long = [0.62, 0.8, 0.5, 0.7, 0.56][ix % 5];
    let name = div()
        .debug_selector(|| "row-title".into())
        .flex_1()
        .min_w_0()
        .ml_2()
        .child(words(0.).w(gpui::relative(long)));
    let age = div().debug_selector(|| "row-age".into()).flex_none().ml(px(TRAIL_GAP)).child(words(AGE_W));
    let line = ground(&ListPane::of(t).rest, Fill::None);
    slot(("pending", ix)).child(line.child(place).child(word).child(name).child(age))
}

/// A repository's line while no row of it is there.
pub(super) struct LateLook<'a> {
    pub(super) place: Place<'a>,
    pub(super) w: f32,
}

pub(super) fn late(
    t: &Theme,
    ix: usize,
    says: &Late,
    look: LateLook<'_>,
    way: Option<AnyElement>,
) -> Stateful<Div> {
    let sign = |icon, ink| icon::draw(icon, ink).size(px(icon::SIZE)).into_any_element();
    let (mark, word, text) = match says {
        Late::Reading => (spinner(t.text_muted).into_any_element(), "Reading", None),
        Late::Nothing => (sign(Icon::Check, t.text_muted), "Read", Some("Nothing in flight".to_string())),
        Late::Offline => (
            sign(Icon::RemoteChanged, t.warning),
            "Not read",
            Some("Read as soon as you are back online".to_string()),
        ),
        Late::Failed(why) => (sign(Icon::Conflict, t.warning), "Not read", Some(why.clone())),
    };
    let mark = div().flex_none().size(px(FACE)).flex().items_center().justify_center().child(mark);
    let word = word_column()
        .child(mark)
        .child(div().flex_none().whitespace_nowrap().typeset(t, Role::SmallMuted).child(word));
    let name = div().debug_selector(|| "row-title".into()).flex_1().min_w_0().ml_2();
    let name = match text {
        Some(text) => name
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .typeset(t, Role::BodyMuted)
            .child(select::read(text)),
        None => {
            let long = [0.42, 0.4][ix % 2];
            name.child(skeleton_block_at(t, "list-late").h(px(PENDING_WORDS_H)).w(gpui::relative(long)))
        }
    };
    let line = ground(&ListPane::of(t).rest, Fill::None);
    let line = line.child(place_in(t, &look.place, look.w)).child(word).child(name);
    slot(("late", ix)).child(line.children(way.map(|way| div().flex_none().ml(px(TRAIL_GAP)).child(way))))
}

/// Over the rows whose move is the same, how many there are.
pub(super) fn head(t: &Theme, ix: usize, head: &super::groups::Head) -> Stateful<Div> {
    div()
        .id(("head", ix))
        .debug_selector(|| "row-head".into())
        .w_full()
        .h(px(head.height()))
        .flex()
        .items_end()
        .px(px(super::home::PANE_PAD))
        .pb(px(HEAD_FOOT))
        .gap(px(7.)) // grid: a word's space, as the count is said with it.
        .child(div().typeset(t, Role::SmallMuted).font_weight(FontWeight::MEDIUM).child(head.says()))
        .children(head.turn.map(|_| div().typeset(t, Role::SmallFaint).child(head.count.to_string())))
}

/// The last row of a group that has more than are shown.
pub(super) fn view_all(t: &Theme, ix: usize, all: &super::groups::ViewAll, fill: Fill) -> Stateful<Div> {
    let pane = ListPane::of(t);
    let on = fill.lying(&pane);
    let words = div().typeset(&on.inks, Role::Small).text_color(on.inks.text_accent).child(all.says());
    slot(("row", ix))
        .role(gpui::Role::Button)
        .aria_label(format!("{}, {}", all.says(), all.turn.title()))
        .cursor_pointer()
        .child(ground(on, fill).child(words))
}

/// A heading still being read.
pub(super) fn pending_head(t: &Theme, site: &'static str) -> Div {
    let words = skeleton_block_at(t, site).h(px(PENDING_WORDS_H)).w(px(PLACE_W * 0.6));
    let el = div().w_full().h(px(BRANCH_ROW_H)).flex().items_end().px(px(super::home::PANE_PAD));
    // glyph: on the heading's letters.
    el.pb(px(HEAD_FOOT + PENDING_WORDS_H / 2.)).child(words)
}

/// Under a heading's words.
const HEAD_FOOT: f32 = 3.;

/// Who opened a pull request, or whose branch it is, in words.
pub(super) fn opened_by(pr: &PullRequest) -> String {
    match pr.author_is_me {
        true => "You opened it".into(),
        false => format!("Opened by {}", pr.author),
    }
}

/// Nothing of it is left to land.
pub(super) fn is_over(pr: &PullRequest) -> bool {
    pr.state != PrState::Open
}

/// The rows as gpui lays them out.
#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        Bounds, Context, Entity, Modifiers, Pixels, Render, TestAppContext, VisualTestContext, Window, point,
    };
    use proptest::{prelude::*, test_runner::TestRunner};
    use std::{cell::Cell, rc::Rc};

    type Draws = Rc<dyn Fn(&Theme) -> AnyElement>;

    struct Page {
        w: f32,
        draws: Draws,
    }

    impl Render for Page {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(self.w)).child((self.draws)(Theme::of(window)))
        }
    }

    fn place() -> Place<'static> {
        Place { name: "billing-api", picture: None, alone: false }
    }

    fn of(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
        cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}"))
    }

    /// Every sample of the lab, then one in each thing that can happen to a row, then one still being read.
    fn kinds(w: f32) -> Vec<(String, Draws)> {
        let samples = || {
            let all = crate::app::lab::rows::samples().into_iter().chain(crate::app::lab::rows::stacks());
            all.map(|(_, members)| members)
        };
        let mut all: Vec<(String, Draws)> = samples()
            .map(|members| {
                let says = members[0].title.clone();
                (
                    says,
                    Rc::new(move |t: &Theme| row(t, 0, Look::of(&members, place(), w)).into_any_element())
                        as Draws,
                )
            })
            .collect();
        type Change = fn(&mut Look<'_>);
        let changes: [(&str, Change); 9] = [
            ("a failed build", |l| {
                l.failed = l.members.iter().filter_map(|i| Some(i.pr.as_ref()?.id)).collect()
            }),
            ("merging in one go", |l| l.merging = Some(Merging::AllAtOnce { of: 4 })),
            ("busy", |l| l.busy = true),
            ("merging", |l| l.merging = Some(Merging::Each { merged: 1, of: 4 })),
            ("found by its number", |l| l.numbered = Some(1205)),
            ("the only repository", |l| l.place.alone = true),
            ("with the keys on it", |l| l.fill = Fill::Keys),
            ("with a button", |l| l.end = Some(div().w(px(150.)).child("Create PR"))),
            ("answered", |l| l.answers = Some(("answers".into(), div().child("Create PR")))),
        ];
        for (says, change) in changes {
            let members = samples().next().expect("a sample");
            let draws = move |t: &Theme| {
                let mut look = Look::of(&members, place(), w);
                change(&mut look);
                row(t, 0, look).into_any_element()
            };
            all.push((says.to_string(), Rc::new(draws)));
        }
        all.push((
            "being read".into(),
            Rc::new(move |t| pending(t, 0, w, "list-loading").into_any_element()),
        ));
        all
    }

    /// What a row has to say at its right end.
    #[derive(Debug, Clone)]
    struct Ends {
        w: f32,
        title: usize,
        stacked: usize,
        comments: u64,
        asked: usize,
        merging: bool,
        end: bool,
        busy: bool,
        updated: String,
    }

    fn ends() -> impl Strategy<Value = Ends> {
        let one = (300f32..900., 1usize..160, 1usize..5, prop_oneof![Just(0u64), 1u64..1300], 0usize..6);
        // None, or so many minutes ago: from "now" over "3h" to a date with its year.
        let ago = prop_oneof![0i64..60, 60i64..1440, 1440i64..10080, 10080i64..3_000_000];
        let stamp = |mins| (when::now() - chrono::Duration::minutes(mins)).to_rfc3339();
        let updated = prop::option::of(ago).prop_map(move |ago| ago.map(stamp).unwrap_or_default());
        (one, any::<[bool; 3]>(), updated).prop_map(
            |((w, title, stacked, comments, asked), [merging, end, busy], updated)| Ends {
                w: w.floor(),
                title,
                stacked,
                comments,
                asked,
                // Only the view of every branch has something of its own there, and nothing merges in it.
                merging: merging && !end,
                end,
                busy,
                updated,
            },
        )
    }

    impl Ends {
        fn draws(&self) -> Draws {
            let mut first = crate::app::list::tests::info("b", "main", Some(1), &self.updated);
            first.title = "Round invoice lines ".repeat(9)[..self.title].into();
            let pr = first.pr.as_mut().expect("a pull request");
            pr.comment_count = self.comments;
            let person = |n: usize| murdock_core::forge::Reviewer {
                id: None,
                name: format!("Person {n}"),
                approved: n.is_multiple_of(2),
                changes_requested: false,
                asked_again: false,
                is_me: false,
                avatar: None,
            };
            pr.reviewers = (0..self.asked).map(person).collect();
            let more = (1..self.stacked)
                .map(|n| crate::app::list::tests::info(&format!("b{n}"), "b", None, &self.updated));
            let members: Vec<BranchInfo> = [first].into_iter().chain(more).collect();
            let has = self.clone();
            Rc::new(move |t| {
                let mut look = Look::of(&members, place(), has.w);
                look.merging = has.merging.then_some(Merging::Each { merged: 1, of: 4 });
                look.end = has.end.then(|| div().w(px(60.)).h(px(20.)));
                look.busy = has.busy;
                row(t, 0, look).into_any_element()
            })
        }

        /// How many things stand at its end.
        fn many(&self) -> usize {
            let marked = [self.comments > 0, self.end];
            let marked = if self.w >= MARKED_FROM { marked.iter().filter(|has| **has).count() } else { 0 };
            let asked = self.w >= ASKED_FROM && self.asked > 0;
            marked + usize::from(asked) + usize::from(self.busy || !self.updated.is_empty())
        }

        /// Its title, and what stands at its end from the right edge on.
        fn lies(
            &self,
            page: &Entity<Page>,
            cx: &mut VisualTestContext,
        ) -> (Bounds<Pixels>, Vec<Bounds<Pixels>>) {
            page.update(cx, |page, cx| {
                (page.w, page.draws) = (self.w, self.draws());
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            let trail = ["row-trail-0", "row-trail-1", "row-trail-2", "row-trail-3"];
            (of(cx, "row-title"), trail.iter().map_while(|n| cx.debug_bounds(n)).collect())
        }
    }

    /// The laws of a row's right end, for whatever is in it. Nothing is left open: each thing stands one gap from
    /// the next, the last at the edge, and the title has the rest. A count that comes later, or work that starts,
    /// moves none of the others.
    #[gpui::test]
    fn a_row_ends_at_the_right_edge_with_no_hole(cx: &mut TestAppContext) {
        let (page, cx) =
            cx.add_window_view(|_, _| Page { w: 800., draws: Rc::new(|_| div().into_any_element()) });
        cx.simulate_resize(gpui::size(px(1000.), px(200.)));
        let cx = std::cell::RefCell::new(cx);
        let config = ProptestConfig { cases: 200, failure_persistence: None, ..Default::default() };
        let held = TestRunner::new(config).run(&ends(), |row| {
            let cx = &mut **cx.borrow_mut();
            let near = |a: Pixels, b: Pixels| (f32::from(a) - f32::from(b)).abs() < 1.01;
            let (title, trail) = row.lies(&page, cx);
            let fill = of(cx, "row-fill");
            prop_assert_eq!(f32::from(fill.size.height), BRANCH_ROW_H - ROW_GAP);
            prop_assert_eq!(trail.len(), row.many());
            let mut edge = fill.right() - px(ROW_PAD);
            for (n, at) in trail.iter().enumerate() {
                prop_assert!(near(at.right(), edge), "thing {} ends at {:?}, not {:?}", n, at.right(), edge);
                prop_assert!(at.size.width > px(0.), "thing {} is a hole", n);
                edge = at.left() - px(TRAIL_GAP);
            }
            let asked = (row.asked > 0 && row.w >= ASKED_FROM).then(|| of(cx, "row-asked"));
            let dated = usize::from(row.busy || !row.updated.is_empty());
            let beside = asked.and(trail.get(dated));
            prop_assert_eq!(asked, beside.copied(), "the faces stand next to the date");
            let free = trail.last().map_or(edge, |at| at.left() - px(TRAIL_GAP));
            prop_assert!(near(title.right(), free), "the title ends at {:?}, not {:?}", title.right(), free);

            let (_, idle) = Ends { busy: false, ..row.clone() }.lies(&page, cx);
            let (_, works) = Ends { busy: true, ..row.clone() }.lies(&page, cx);
            prop_assert!(row.updated.is_empty() || idle == works, "work moves something");
            let (_, silent) = Ends { comments: 0, ..row.clone() }.lies(&page, cx);
            prop_assert_eq!(&trail[..silent.len()], &silent[..], "a count moves what stands there");
            Ok(())
        });
        held.unwrap_or_else(|why| panic!("{why}"));
    }

    /// What a stack says keeps to its column whatever the counts are, and one digit more moves nothing beside it.
    #[gpui::test]
    fn a_count_that_changes_moves_nothing(cx: &mut TestAppContext) {
        let (page, cx) =
            cx.add_window_view(|_, _| Page { w: 800., draws: Rc::new(|_| div().into_any_element()) });
        let mut lies = |approved, of, changes, merging| {
            let members = crate::app::lab::rows::reviewed(approved, of, changes);
            page.update(cx, |page, cx| {
                page.draws = Rc::new(move |t| {
                    let look = Look { merging, ..Look::of(&members, place(), 800.) };
                    row(t, 0, look).into_any_element()
                });
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            let (stands, title) = (self::of(cx, "row-stands"), self::of(cx, "row-title"));
            let says = format!("{approved}/{of} ! {changes}, {merging:?}: {stands:?} beside {title:?}");
            assert!(stands.right() + px(STANDS_APART) <= title.left(), "{says}");
            (title.left(), cx.debug_bounds("row-objects").map(|at| at.left()), cx.debug_bounds("row-tick"))
        };
        let (title, ..) = lies(0, 2, 0, None);
        for of in [2, 3, 9, 10, 12, 40] {
            let mut stood = None;
            // Each side of a digit more, and the ends.
            for approved in [0, 1, 9, 10, of - 1, of].into_iter().filter(|n| *n <= of) {
                let (now, _, tick) = lies(approved, of, 0, None);
                assert_eq!((now, tick.is_some()), (title, approved == of), "a tick says all are approved");
                assert_eq!(lies(approved, of, 0, Some(Merging::Each { merged: approved, of })).0, title);
                for changes in [1, of - approved].into_iter().filter(|n| *n > 0 && approved < of) {
                    let (now, objects, _) = lies(approved, of, changes, None);
                    assert_eq!(now, title);
                    let objects = objects.expect("a mark where changes are asked for");
                    assert_eq!(objects, *stood.get_or_insert(objects), "{approved} of {of}");
                }
            }
        }
    }

    /// No word reaches the title, alone or of a stack. The letters here are a sixth wider than a Mac's, so 4 px here
    /// are more there.
    #[gpui::test]
    fn no_word_touches_the_title(cx: &mut TestAppContext) {
        assert!(Word::ALL.iter().enumerate().all(|(at, word)| *word as usize == at), "each word once");
        assert_eq!(Word::Declined as usize + 1, Word::ALL.len(), "Declined is the last of them");
        let (page, cx) =
            cx.add_window_view(|_, _| Page { w: 800., draws: Rc::new(|_| div().into_any_element()) });
        let (mut wrong, mut title) = (Vec::new(), None);
        for word in Word::ALL {
            for (stacked, late) in [(false, false), (true, false), (false, true), (true, true)] {
                let mut about = crate::app::list::tests::info("b", "main", Some(1), "2026-09-01");
                if late {
                    about.state =
                        BranchState::Outdated { onto: "main".into(), ahead: 1, draft: true, new: None };
                }
                page.update(cx, |page, cx| {
                    page.draws = Rc::new(move |t| {
                        let says = Stands { word, about: &about, all_approved: false };
                        let in_full = (stacked || late).then(String::new);
                        let word = word_of(t, &says, Short::Word(word), stacked, in_full);
                        let title = div().debug_selector(|| "row-title".into()).flex_1().ml_2();
                        div().flex().child(word).child(title).into_any_element()
                    });
                    crate::frames::notify(cx);
                });
                cx.run_until_parked();
                let (stands, at) = (of(cx, "row-stands").right(), of(cx, "row-title").left());
                assert_eq!(at, *title.get_or_insert(at), "every title starts in one place");
                if stands + px(4.) > at {
                    wrong.push(format!("{} {stacked} {late}: {stands:?}, {at:?}", word.says()));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// A stack all of which is approved is not ticked off while a build of it fails.
    #[gpui::test]
    fn a_failed_build_in_a_stack_takes_the_tick_and_puts_a_mark(cx: &mut TestAppContext) {
        for (failed, marks) in [(vec![], [true, false]), (vec![41], [false, true])] {
            let members = crate::app::lab::rows::reviewed(3, 3, 0);
            let draws: Draws = Rc::new(move |t| {
                let look = Look { failed: failed.clone(), ..Look::of(&members, place(), 800.) };
                row(t, 0, look).into_any_element()
            });
            let cx = &mut cx.clone();
            let (_, cx) = cx.add_window_view(|_, _| Page { w: 800., draws });
            cx.run_until_parked();
            assert_eq!(["row-tick", "row-objects"].map(|n| cx.debug_bounds(n).is_some()), marks);
        }
    }

    /// A draft that is out of date says so beside its word, alone or as what its stack waits for, and no other does.
    #[gpui::test]
    fn a_draft_out_of_date_has_a_sign_beside_its_word(cx: &mut TestAppContext) {
        let mut seen = 0;
        for (_, members) in
            crate::app::lab::rows::samples().into_iter().chain(crate::app::lab::rows::stacks())
        {
            let late = members.iter().all(|i| matches!(i.state, BranchState::Outdated { draft: true, .. }));
            seen += usize::from(late);
            let draws: Draws =
                Rc::new(move |t| row(t, 0, Look::of(&members, place(), 800.)).into_any_element());
            let cx = &mut cx.clone();
            let (_, cx) = cx.add_window_view(|_, _| Page { w: 800., draws });
            cx.run_until_parked();
            assert_eq!(cx.debug_bounds("row-late").is_some(), late);
        }
        assert_eq!(seen, 2);
    }

    #[gpui::test]
    fn every_row_starts_with_the_same_columns(cx: &mut TestAppContext) {
        when::tests::hold("2026-11-18T20:00:00Z");
        for w in [300., 372., 440., 480., 712., 800.] {
            let mut first: Option<[Pixels; 4]> = None;
            for (says, draws) in kinds(w) {
                let cx = &mut cx.clone();
                let (_, cx) = cx.add_window_view(|_, _| Page { w, draws });
                cx.run_until_parked();
                let [fill, place, word, title, age] =
                    ["row-fill", "row-place", "row-word", "row-title", "row-age"].map(|n| of(cx, n));
                assert_eq!(f32::from(fill.size.height), BRANCH_ROW_H - ROW_GAP, "{says} at {w}");
                assert!(title.right() < age.left(), "{says} at {w}: the title ends before the date");
                assert!(f32::from(title.size.width) >= 75., "{says} at {w}: room for a title, {title:?}");
                let stands = of(cx, "row-stands");
                assert!(stands.right() + px(STANDS_APART) <= title.left(), "{says} at {w}: {stands:?}");
                let edges = [place.left(), word.left(), title.left(), age.right()];
                let wanted = *first.get_or_insert(edges);
                assert_eq!(edges, wanted, "{says} at {w}");
            }
        }
    }

    #[gpui::test]
    fn a_press_on_the_key_opens_the_issue_and_one_on_the_words_opens_the_row(cx: &mut TestAppContext) {
        let opened = Rc::new(Cell::new(0));
        let count = opened.clone();
        let mut members = vec![crate::app::list::tests::info("b", "main", Some(1), "2026-09-01")];
        members[0].title = "PAY-431 Round invoice lines".into();
        let tracker = Tracker { url: "https://issues.example/browse/{key}".into() };
        let draws = move |t: &Theme| {
            let mut look = Look::of(&members, place(), 600.);
            look.links = Some(&tracker);
            let count = count.clone();
            row(t, 0, look).on_click(move |_, _, _| count.set(count.get() + 1)).into_any_element()
        };
        let (_, cx) = cx.add_window_view(|_, _| Page { w: 600., draws: Rc::new(draws) });
        cx.run_until_parked();
        let at = of(cx, "row-title");
        cx.simulate_click(point(at.left() + px(10.), at.center().y), Modifiers::none());
        assert_eq!(cx.opened_url().as_deref(), Some("https://issues.example/browse/PAY-431"));
        assert_eq!(opened.get(), 0, "the key's own press");
        cx.simulate_click(point(at.left() + px(120.), at.center().y), Modifiers::none());
        assert_eq!(opened.get(), 1);
    }
}
