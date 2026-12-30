//! The page of a tag: who made it and when, its commit, the pull request that came in with, and what is different from
//! another tag or a branch. It asks nobody: what it says is what the last look at the tags read.

use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Div, Entity, SharedString, Subscription, Window, div, px};
use murdock_core::forge::PrState;
use murdock_core::git::tags::Tagged;
use murdock_core::session::tags::{Brings, Difference, NAMED, Other};
use murdock_core::text::plural;

use super::{Line, side::SECTION_GAP, side_group};
use crate::app::{Load, Main, tabs::DetailKey};
use crate::change::{Change, Long, TagPage, left_out};
use crate::field::{InputEvent, TextField};
use crate::icon::{self, Icon};
use crate::menu::{Item, Menu};
use crate::off::Off;
use crate::select;
use crate::theme::{Theme, mono};
use crate::typo::{Role, Size, Typeset};
use crate::ui::{Tips, button, control, list_row};
use crate::{popup, when};

/// So many rows more are listed at a press.
const MORE: usize = 100;
/// More tags and branches than this are not drawn in the menu: it says so, and its search looks through all.
const OFFERED: usize = 100;
// grid: fourteen of a menu's rows.
const PICK_ROOM: f32 = 14. * crate::menu::ROW_H;
/// At both sides of a row, by `list_row`.
const ROW_PAD: f32 = 12.;
/// A digit of a number, and what parts it from the title.
const DIGIT_W: f32 = 8.;
const NUMBER_GAP: f32 = 12.;
const SHA_W: f32 = 68.;
const DATE_W: f32 = 56.;
/// Of the tags a pull request is in, where not all are listed: the first and the last, since a tag that is moved
/// along stands late. Then the same once the rest was asked for.
const IN_FEW: (usize, usize) = (3, 2);
const IN_MOST: (usize, usize) = (50, 50);
/// Origin is asked for its tags again for a pull request's page after this long.
const ASKED_WITHIN: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// How far what is on its way out is dimmed.
const LEAVING: f32 = 0.5;

/// What the menu of "What is different from" holds.
pub(in crate::app) struct AgainstPick {
    input: Entity<TextField>,
    /// What it is compared with, as the menu was up.
    now: popup::Kept<Option<Other>>,
    _events: Subscription,
}

fn icon_of(other: &Other) -> Icon {
    match other {
        Other::Tag(_) => Icon::Tag,
        Other::Branch(_) => Icon::Branch,
    }
}

/// Those a menu offers for what was typed, and how many there are.
fn offered<'a>(page: &'a TagPage, typed: &str) -> (Vec<&'a Other>, usize) {
    let query = murdock_core::fuzzy::Query::new(typed);
    let found = page.detail.others.iter().filter(|other| query.held_by(&[other.name()]));
    let found: Vec<&Other> = found.collect();
    let all = found.len();
    (found.into_iter().take(OFFERED).collect(), all)
}

/// How many of `all` tags are named before and after the count of those left out.
fn ends(all: usize, unfolded: bool) -> (usize, usize) {
    let (oldest, newest) = if unfolded { IN_MOST } else { IN_FEW };
    if left_out(oldest + newest, all) == 0 { (all, 0) } else { (oldest, newest) }
}

impl Main {
    /// Its page, as the tags are known here: the list has asked for them. Read again, it asks first.
    pub(in crate::app) fn open_tag(&mut self, repo: usize, name: String, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "open tag {name}");
        let key = DetailKey::Tag { repo, name };
        if self.show_tab(key.clone(), cx) || self.serve_kept(&key, cx) {
            return;
        }
        let again = self.reading.rereading.as_ref() == Some(&key);
        self.read_tag(key, again, cx);
    }

    fn read_tag(&mut self, key: DetailKey, ask: bool, cx: &mut Context<Self>) {
        let DetailKey::Tag { repo, name } = key.clone() else { return };
        let Some(session) = self.repos.session(repo) else { return };
        let had = self.change_of(&key).and_then(|c| c.tag.as_deref());
        let chosen = had.and_then(|page| page.comparing.clone().or_else(|| page.chosen.clone()));
        let listed = had.map(|page| (page.prs, page.commits));
        self.reading.read_change(key, cx, move || {
            let unanswered = ask.then(|| session.ask_tags(std::time::Duration::ZERO, None).err()).flatten();
            let mut page = TagPage::new(session.load_tag(&name, chosen.as_ref())?, chosen);
            (page.prs, page.commits) = listed.unwrap_or((page.prs, page.commits));
            page.unanswered = unanswered.map(|e| crate::app::list::first_line(&format!("{e:#}")).into());
            Ok(Change::from_tag(page))
        });
    }

    /// Which tags the pull request of a page is in: those known here, then those origin has now.
    pub(in crate::app) fn read_tags_in(&mut self, key: &DetailKey, cx: &mut Context<Self>) {
        let DetailKey::Pr { repo, .. } = key else { return };
        let pr = self.change_of(key).and_then(|c| c.pr.clone()).filter(|pr| pr.state == PrState::Merged);
        let (Some(pr), Some(session)) = (pr, self.repos.session(*repo)) else { return };
        let key = key.clone();
        cx.spawn(async move |this, cx| {
            for ask in [false, true] {
                let (session, pr) = (session.clone(), pr.clone());
                let read = cx.background_executor().off(move || {
                    if ask {
                        session.ask_origin_tags(ASKED_WITHIN)?;
                    }
                    session.tags_of(&pr)
                });
                match read.await {
                    Ok(tags) => {
                        let landed = this.update(cx, |this, cx| {
                            if let Some(c) = this.change_of_mut(&key).filter(|c| c.in_tags != tags) {
                                c.in_tags = tags;
                                crate::frames::notify(cx);
                            }
                        });
                        if landed.is_err() {
                            return;
                        }
                    }
                    Err(e) => tracing::warn!(target: "murdock::ui", "tags of {}: {e:#}", key.target()),
                }
            }
        })
        .detach();
    }

    pub(super) fn tags_group(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let repo = self.reading.detail_repo()?;
        let all = c.in_tags.len();
        if all == 0 {
            return None;
        }
        let (oldest, newest) = ends(all, c.whole.contains(&Long::Tags));
        let row = |(ix, name): (usize, &String)| {
            let key = DetailKey::Tag { repo, name: name.clone() };
            Line::new(div().truncate().font_family(mono()).child(name.clone()))
                .mark(icon::draw(Icon::Tag, t.text_muted).size(px(icon::SIZE_SM)))
                .pressed(t, ("in-tag", ix), name.clone())
                .debug_selector(move || format!("in-tag-{ix}"))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.go_in_place(key.clone(), cx)))
        };
        let named = || c.in_tags.iter().enumerate();
        let first: Vec<_> = named().take(oldest).map(row).collect();
        let last: Vec<_> = named().skip(all - newest).map(row).collect();
        let left = all - oldest - newest;
        let between = (left > 0).then(|| {
            let more = format!("+{left}");
            if c.whole.contains(&Long::Tags) {
                return div().typeset(t, Role::SmallMuted).child(select::label(more)).into_any_element();
            }
            let more = button("more-tags", more).small().tooltip("Show the other tags").on_click(
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.flip_whole(Long::Tags, cx);
                }),
            );
            // Its words stand where the names do.
            div().flex().pl(px(super::side::INDENT - crate::ui::SMALL_PAD)).child(more).into_any_element()
        });
        Some(side_group(t, "In tags").children(first).children(between).children(last))
    }

    fn tag_in_front(&self) -> Option<&TagPage> {
        match self.reading.detail() {
            Some(Load::Ready(c)) => c.tag.as_deref(),
            _ => None,
        }
    }

    fn compare_with(&mut self, other: Other, cx: &mut Context<Self>) {
        let Some(key) = self.reading.detail_key.clone() else { return };
        let Some(page) = self.change_of_mut(&key).and_then(|c| c.tag.as_mut()) else { return };
        page.comparing = Some(other);
        self.reading.rereading = Some(key.clone());
        self.read_tag(key, false, cx);
        crate::frames::notify(cx);
    }

    pub(in crate::app) fn open_against(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| TextField::new("Find a tag or a branch…", cx).single_line().bare());
        let events = cx.subscribe(&input, |this, input, ev: &InputEvent, cx| {
            if let (InputEvent::Changed, Some(menu)) = (ev, this.against.menu()) {
                menu.wrote(!input.read(cx).text(cx).is_empty());
                crate::frames::notify(cx);
            }
        });
        let field = input.read(cx).focus_handle.clone();
        window.focus(&field, cx);
        let picks = crate::app::selector::move_to(cx, |this: &mut Main, ix: usize, _, cx| {
            let Some(pick) = this.against.get() else { return };
            let typed = pick.input.read(cx).text(cx);
            let taken =
                this.tag_in_front().and_then(|page| offered(page, &typed).0.get(ix).copied().cloned());
            this.close_against(cx);
            if let Some(other) = taken {
                this.compare_with(other, cx);
            }
        });
        let chosen = self.tag_in_front().and_then(|page| {
            let now = page.against()?;
            offered(page, "").0.iter().position(|other| **other == now)
        });
        let at = popup::pressed(window).for_height(PICK_ROOM);
        let menu = Menu::open(at, window, cx, picks).searched(field).starts_at(chosen);
        self.against.open(menu, AgainstPick { input, now: Default::default(), _events: events }, cx);
        crate::frames::notify(cx);
    }

    pub(in crate::app) fn close_against(&mut self, cx: &mut Context<Self>) {
        if self.against.shut(cx) {
            crate::frames::notify(cx);
        }
    }

    pub(in crate::app) fn against_menu(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (menu, pick) = self.against.drawn(cx)?;
        let typed = pick.input.read(cx).text(cx);
        let page = self.tag_in_front()?;
        let (found, all) = offered(page, &typed);
        menu.lists(found.iter().map(|o| Item::new(format!("{:?} {}", icon_of(o), o.name()))).collect());
        let now = pick.now.shows(menu.is_up(), || Some(page.against()))?;
        let mut rows = crate::menu::rows(menu);
        for (ix, other) in found.iter().enumerate() {
            let mark = crate::menu::mark(t, icon_of(other));
            let name = SharedString::from(other.name().to_string());
            let says = div().font_family(mono()).type_size(Size::Code).truncate().child(name.clone());
            let row = crate::menu::row_with(t, ("against", ix), Some(mark), says, menu.lit() == Some(ix));
            let row = row.aria_label(name).child(crate::menu::tick(t, (*now).as_ref() == Some(*other)));
            rows = rows.child(menu.item(ix, row));
        }
        let says = |says: String| {
            div().px_2().py_2().typeset(t, Role::SmallMuted).child(select::label(SharedString::from(says)))
        };
        // grid: wide enough for the name of a branch.
        let card =
            crate::menu::body(t).w(px(320.)).child(crate::menu::search(t, pick.input.clone())).child(rows);
        let card = card
            .children(found.is_empty().then(|| says("No tag or branch matches".into())))
            .children((all > OFFERED).then(|| says(format!("{OFFERED} of {all}. Type to find the others"))));
        Some(crate::menu::hung(t, menu, card))
    }

    pub(in crate::app) fn render_tag(&self, page: &TagPage, t: &Theme, cx: &mut Context<Self>) -> Div {
        let w = crate::page::stand(self.reading.window_w, false, None).frame();
        let column = div()
            .flex()
            .flex_col()
            .gap(px(SECTION_GAP))
            .pt(px(super::read::TOP))
            .pb(px(super::read::END))
            .child(self.tag_head(page, t, cx))
            .children(message(page, t))
            .child(self.tag_apart(page, t, cx));
        let sheet = self.read_scroller(column, w, t);
        div().relative().flex().justify_center().flex_1().min_h_0().bg(t.background).child(sheet).on_scroll(
            cx.listener(|this, ev: &gpui::ScrollEvent, window, cx| {
                this.reading.detail_view.scroll_overview(ev, window.line_height());
                cx.stop_propagation();
                crate::frames::notify(cx);
            }),
        )
    }

    /// Who tagged it and when, its name, its commit and what that came in with.
    fn tag_head(&self, page: &TagPage, t: &Theme, cx: &mut Context<Self>) -> Div {
        let detail = &page.detail;
        let repo = self.reading.detail_repo().unwrap_or_default();
        let whence = match &detail.tagged {
            Some(Tagged { by: Some(by), at, .. }) => {
                format!("Tagged by {by} · {}", when::exact(&when::stamp(*at)))
            }
            _ => format!("Its commit is of {}", when::exact(&detail.commit.date)),
        };
        let goes = |id: &'static str, words: Div, says: String, key: DetailKey, cx: &mut Context<Self>| {
            let link = words.id(id).debug_selector(move || id.into()).cursor_pointer().rounded_sm();
            let link = link.text_color(t.text_accent).hover(|s| s.underline());
            control(t, link).named(gpui::Role::Link, Some(says.into())).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.go_in_place(key.clone(), cx);
                },
            ))
        };
        let commit = goes(
            "tag-commit",
            div()
                .flex_none()
                .font_family(mono())
                .type_size(Size::Code)
                .child(detail.commit.short().to_string()),
            format!("Commit {} {}", detail.commit.short(), detail.commit.message.subject),
            DetailKey::Commit { repo, sha: detail.commit.sha.clone() },
            cx,
        );
        let line = div().flex().items_baseline().gap_2().min_w_0().type_size(Size::Body);
        let line = line.child(div().flex_none().child(select::read("On"))).child(commit);
        let line = match &detail.pr {
            Some(pr) => {
                let says = format!("#{} {}", pr.id, pr.title);
                let words = div().min_w_0().truncate().child(says.clone());
                let came =
                    div().flex_none().text_color(t.text_muted).child(select::read("which came in with"));
                line.child(came).child(goes("tag-pr", words, says, DetailKey::Pr { repo, id: pr.id }, cx))
            }
            None => {
                let subject = select::read(detail.commit.message.subject.clone());
                line.child(div().min_w_0().truncate().text_color(t.text_muted).child(subject))
            }
        };
        let title = Self::title_type(div()).debug_selector(|| "page-title".into()).text_color(t.text);
        let head = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().typeset(t, Role::SmallMuted).child(select::read(whence)))
            .child(title.child(select::read(detail.tag.name.clone())))
            .child(line);
        let unanswered = page.unanswered.clone().map(|why| {
            div().typeset(t, Role::SmallMuted).child(select::read(format!("As it was read last: {why}")))
        });
        div().child(select::page(select::column::FACTS, head.children(unanswered)))
    }

    /// What it has that the other has not.
    fn tag_apart(&self, page: &TagPage, t: &Theme, cx: &mut Context<Self>) -> Div {
        let against = page.against();
        let name = against.as_ref().map_or("Choose a tag or a branch", |other| other.name());
        let choose = button("tag-against", name.to_string())
            .small()
            .outlined()
            .trailing(Icon::Unfolded)
            .tooltip("Compare with another tag or a branch")
            .raises()
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_against(window, cx)));
        let own = page.chosen.is_none() && page.comparing.is_none() && against.is_some();
        let line = div()
            .flex()
            .items_center()
            .gap_3()
            .min_w_0()
            .type_size(Size::Body)
            .child(div().flex_none().child(select::label("What is different from")))
            .child(choose)
            .children(own.then(|| {
                div().flex_none().typeset(t, Role::SmallMuted).child(select::label("the tag before it"))
            }));
        let body = page.detail.apart.as_ref().map(|apart| {
            let body = self.tag_lists(page, apart, t, cx);
            // The lists of the one before stand until the new ones are read.
            if page.comparing.is_some() { body.opacity(LEAVING) } else { body }
        });
        div().flex().flex_col().gap(px(SECTION_GAP)).child(line).children(body)
    }

    fn tag_lists(&self, page: &TagPage, apart: &Difference, t: &Theme, cx: &mut Context<Self>) -> Div {
        let (name, other) = (&page.detail.tag.name, apart.other.name());
        let says = |says: String| div().typeset(t, Role::SmallMuted).child(select::read(says));
        let repo = self.reading.detail_repo().unwrap_or_default();
        let lacks = (apart.lacks > 0).then(|| {
            let n = apart.lacks;
            let line = format!("{other} has {n} commit{} that {name} does not have.", plural(n));
            says(line).debug_selector(|| "tag-lacks".into())
        });
        if apart.prs.is_empty() && apart.alone_in_all == 0 {
            let nothing = says(format!("{name} has nothing that {other} does not have."));
            return div().flex().flex_col().gap_1().child(nothing).children(lacks);
        }
        let mut body = div().flex().flex_col().gap(px(SECTION_GAP)).children(lacks);
        if !apart.prs.is_empty() {
            let shown = page.prs.min(apart.prs.len());
            let digits = apart.prs.iter().map(|b| b.pr.id.to_string().len()).max().unwrap_or(1);
            let rows =
                apart.prs.iter().take(shown).enumerate().map(|(ix, b)| pr_row(t, ix, b, digits, repo, cx));
            let rows: Vec<AnyElement> = rows.collect();
            let rest = more("tag-more-prs", apart.prs.len() - shown, |page| &mut page.prs, cx);
            body = body.child(group(t, "Pull requests", apart.prs.len()).children(rows).children(rest));
        }
        if apart.alone_in_all > 0 {
            let shown = page.commits.min(apart.alone.len());
            let rows =
                apart.alone.iter().take(shown).enumerate().map(|(ix, c)| commit_row(t, ix, c, repo, cx));
            let rows: Vec<AnyElement> = rows.collect();
            let rest = more("tag-more-commits", apart.alone.len() - shown, |page| &mut page.commits, cx);
            let cut = (rest.is_none() && apart.alone_in_all > shown)
                .then(|| says(format!("The {NAMED} newest of {}.", apart.alone_in_all)));
            let since = apart.known_since.map(|since| says(crate::change::merged_known(since)));
            let list = group(t, "Commits without a pull request", apart.alone_in_all);
            body = body.child(list.children(rows).children(rest).children(cut).children(since));
        }
        body
    }
}

/// The message it was tagged with.
fn message(page: &TagPage, t: &Theme) -> Option<Div> {
    let said = page.detail.tagged.as_ref().map(|tagged| tagged.message.trim()).filter(|m| !m.is_empty())?;
    let lines = said.lines().map(|line| {
        // An empty line keeps its height.
        div().min_h(px(Role::Body.size() * 1.5)).child(select::read(line.to_string()))
    });
    let text = div().flex().flex_col().max_w(px(crate::page::PROSE_W)).typeset(t, Role::Body).children(lines);
    Some(div().debug_selector(|| "tag-message".into()).child(select::page(select::column::FACTS, text)))
}

/// Lists more of the `left` rows, which are drawn whether in sight or not: so not all at once.
fn more(
    id: &'static str,
    left: usize,
    listed: fn(&mut TagPage) -> &mut usize,
    cx: &mut Context<Main>,
) -> Option<AnyElement> {
    let more = left.min(MORE);
    (left > 0).then(|| {
        let press = cx.listener(move |this, _: &ClickEvent, _, cx| {
            if let Some(Load::Ready(c)) = this.reading.detail_mut()
                && let Some(page) = c.tag.as_mut()
            {
                *listed(page) += more;
            }
            crate::frames::notify(cx);
        });
        let more = button(id, format!("Show {more} more")).small().on_click(press);
        // Its words stand where the rows' do.
        div().flex().ml(px(-crate::ui::SMALL_PAD)).child(more).into_any_element()
    })
}

fn group(t: &Theme, title: &'static str, count: usize) -> Div {
    side_group(t, format!("{title}  {count}"))
}

/// A row as wide as the page, its words where the page's stand.
fn row(t: &Theme, id: (&'static str, usize)) -> gpui::Stateful<Div> {
    list_row(t, id, false).mx(px(-ROW_PAD)).rounded_md().min_w_0()
}

fn date(t: &Theme, stamp: &str) -> Div {
    let says = div().w(px(DATE_W)).flex_none().text_right();
    says.typeset(t, Role::SmallMuted).child(when::short(stamp))
}

fn title(t: &Theme, says: &str) -> Div {
    div().flex_1().min_w_0().truncate().typeset(t, Role::Body).child(says.to_string())
}

fn pr_row(
    t: &Theme,
    ix: usize,
    b: &Brings,
    digits: usize,
    repo: usize,
    cx: &mut Context<Main>,
) -> AnyElement {
    let key = DetailKey::Pr { repo, id: b.pr.id };
    let number = div().flex_none().w(px((digits + 1) as f32 * DIGIT_W + NUMBER_GAP - 8.));
    let part = (!b.whole).then(|| {
        let says = div().id(("tag-part", ix)).flex_none().typeset(t, Role::SmallMuted).child("in part");
        says.tip("Not all of what it merged is in this tag")
    });
    let el = row(t, ("tag-pr-row", ix))
        .debug_selector(move || format!("tag-pr-{ix}"))
        .child(number.type_size(Size::Body).text_color(t.text_muted).child(format!("#{}", b.pr.id)))
        .child(title(t, &b.pr.title))
        .children(part)
        .child(div().flex_none().typeset(t, Role::SmallMuted).child(b.pr.author.clone()))
        .child(date(t, &when::stamp(b.at)));
    let says = format!("#{} {}", b.pr.id, b.pr.title);
    control(t, el)
        .named(gpui::Role::Button, Some(says.into()))
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.go_in_place(key.clone(), cx)))
        .into_any_element()
}

fn commit_row(
    t: &Theme,
    ix: usize,
    c: &murdock_core::git::Commit,
    repo: usize,
    cx: &mut Context<Main>,
) -> AnyElement {
    let key = DetailKey::Commit { repo, sha: c.sha.clone() };
    let sha =
        div().w(px(SHA_W)).flex_none().font_family(mono()).type_size(Size::Meta).text_color(t.text_accent);
    let el = row(t, ("tag-commit-row", ix))
        .debug_selector(move || format!("tag-alone-{ix}"))
        .child(sha.child(c.short().to_string()))
        .child(title(t, &c.message.subject))
        .child(div().flex_none().typeset(t, Role::SmallMuted).child(c.author.clone()))
        .child(date(t, &c.date));
    let says = format!("{} {}", c.short(), c.message.subject);
    control(t, el)
        .named(gpui::Role::Button, Some(says.into()))
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.go_in_place(key.clone(), cx)))
        .into_any_element()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::{
        detail::read::follows_writes::page_up,
        filter::View,
        keyboard::tests::{as_the_window, later},
    };
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use murdock_core::git::{Commit, tags::Tag};
    use murdock_core::session::tags::TagDetail;

    /// The page of a tag that nothing is compared with.
    pub(in crate::app) fn tag_change(name: &str) -> Change {
        let commit = Commit { author: "Astrid".into(), ..crate::app::steps::commit(1).commit };
        let (at, from) = (1_765_000_000, format!("refs/tags/{name}"));
        let tag = Tag { name: name.into(), commit: commit.sha.clone(), at, subject: "A commit".into(), from };
        let detail = TagDetail { tag, tagged: None, commit, pr: None, apart: None, others: Vec::new() };
        Change::from_tag(TagPage::new(detail, None))
    }

    fn git(at: &std::path::Path, args: &[&str]) {
        let who = ["-c", "user.name=Astrid", "-c", "user.email=astrid@example.invalid"];
        crate::app::line_written_on::git(at, &[&who, args].concat(), "");
    }

    fn press(cx: &mut VisualTestContext, what: &'static str) {
        let there = cx.debug_bounds(what).unwrap_or_else(|| panic!("no {what}")).center();
        cx.simulate_click(there, Modifiers::none());
        cx.run_until_parked();
    }

    /// From the list to a tag's page, to another it is compared with, to a commit, and up again by the path.
    fn walks(cx: &mut TestAppContext) {
        let (main, cx, _fake, _, dir) = page_up(cx);
        for (title, tag) in [("One", "api-v1"), ("Two", "api-v2"), ("Three", "prod")] {
            git(dir.path(), &["commit", "-q", "--allow-empty", "-m", title]);
            git(dir.path(), &["tag", "-a", "-m", "What it is", tag]);
        }
        main.update(cx, |m, cx| {
            m.settings = None;
            m.switch_tab(None, cx);
            m.nav.place = crate::app::place::Place::repo(0);
            m.set_view(View::Tags, cx);
        });
        cx.run_until_parked();
        let front = |cx: &mut VisualTestContext| {
            main.read_with(cx, |m, _| {
                let page = m.tag_in_front()?;
                let alone = page.detail.apart.as_ref().map(|a| (a.alone.len(), a.lacks));
                Some((page.detail.tag.name.clone(), page.against().map(|o| o.name().to_string()), alone))
            })
        };
        let is =
            |name: &str, other: &str, alone| Some((name.to_string(), Some(other.to_string()), Some(alone)));
        main.update(cx, |m, cx| m.open_tag(0, "api-v2".into(), cx));
        cx.run_until_parked();
        assert_eq!(front(cx), is("api-v2", "api-v1", (1, 0)));
        assert!(cx.debug_bounds("tag-message").is_some() && cx.debug_bounds("tag-lacks").is_none());

        press(cx, "button tag-against");
        later(cx, 300);
        let field = "field Find a tag or a branch…";
        let stood = cx.debug_bounds(field);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(stood.is_some() && cx.debug_bounds(field) == stood, "the picker goes with its field");
        press(cx, "button tag-against");
        cx.simulate_input("prod");
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(front(cx), is("api-v2", "prod", (0, 1)));
        assert!(cx.debug_bounds("tag-lacks").is_some());
        main.update(cx, |m, cx| m.reload_detail(cx));
        cx.run_until_parked();
        assert_eq!(front(cx), is("api-v2", "prod", (0, 1)), "read again, it keeps what was chosen");
        main.update(cx, |m, cx| m.compare_with(Other::Branch("gone".into()), cx));
        cx.run_until_parked();
        assert_eq!(front(cx), is("api-v2", "prod", (0, 1)), "what cannot be read changes nothing");

        press(cx, "tag-commit");
        let key = |cx: &mut VisualTestContext| main.read_with(cx, |m, _| m.reading.detail_key.clone());
        assert!(matches!(key(cx), Some(DetailKey::Commit { .. })));
        press(cx, "path-part-1");
        assert_eq!(front(cx), is("api-v2", "prod", (0, 1)));
        press(cx, "path-part-0");
        main.read_with(cx, |m, _| {
            assert!(m.at_home() && m.home.list_filter.tags_view());
            assert_eq!(m.home.tag_at(m.home.cursor.resting()), Some((0, "api-v2".to_string())));
        });
    }

    /// A pull request's page names the tags that have what it merged as, a few first, and leads to each.
    fn is_in(cx: &mut TestAppContext) {
        let (main, cx, _fake, id, dir) = page_up(cx);
        let commit = |title: &str| git(dir.path(), &["commit", "-q", "--allow-empty", "-m", title]);
        commit("Before");
        git(dir.path(), &["tag", "v0"]);
        commit("Merged");
        for n in 1..=9 {
            git(dir.path(), &["tag", &format!("v{n}")]);
        }
        let head = crate::app::line_written_on::git(dir.path(), &["rev-parse", "HEAD"], "");
        let head = head.trim().to_string();
        let key = DetailKey::Pr { repo: 0, id };
        main.update(cx, |m, cx| {
            m.settings = None;
            let mut c = crate::change::tests::pr_change(Vec::new());
            let open = m.change_of(&key).unwrap().pr.clone().unwrap();
            c.pr = Some(murdock_core::forge::PullRequest {
                state: PrState::Merged,
                merge_commit: Some(head),
                ..open
            });
            // It is read after the person went on to the list.
            m.tabs.push(crate::app::tabs::Tab::new(key.clone(), crate::app::Pane::Overview));
            m.active = Some(0);
            m.switch_tab(None, cx);
            m.deliver(&key, Ok(c), cx);
        });
        cx.run_until_parked();
        assert!(main.update(cx, |m, cx| m.show_tab(key.clone(), cx)));
        cx.run_until_parked();
        let names = |cx: &VisualTestContext| {
            main.read_with(cx, |m, _| m.change_of(&key).map(|c| c.in_tags.clone())).unwrap_or_default()
        };
        assert_eq!(names(cx), ["v1", "v2", "v3", "v4", "v5", "v6", "v7", "v8", "v9"]);
        let shown = |cx: &mut VisualTestContext| {
            let row = |n: usize| -> &'static str { Box::leak(format!("in-tag-{n}").into_boxed_str()) };
            (0..9).map(|n| cx.debug_bounds(row(n)).is_some()).collect::<Vec<_>>()
        };
        assert_eq!(shown(cx), [true, true, true, false, false, false, false, true, true]);
        press(cx, "button more-tags");
        assert_eq!(shown(cx), [true; 9]);
        assert!(cx.debug_bounds("button more-tags").is_none());
        press(cx, "in-tag-2");
        let front = main.read_with(cx, |m, _| m.reading.detail_key.clone());
        assert_eq!(front, Some(DetailKey::Tag { repo: 0, name: "v3".into() }));
    }

    #[test]
    fn all_are_named_or_more_than_a_few_are_left_out() {
        let ends = |all| [super::ends(all, false), super::ends(all, true)];
        assert_eq!(ends(8), [(8, 0), (8, 0)]);
        assert_eq!(ends(9), [(3, 2), (9, 0)]);
        assert_eq!(ends(104), [(3, 2), (50, 50)]);
    }

    #[test]
    fn a_pull_request_names_the_tags_it_is_in() {
        as_the_window(is_in);
    }

    #[test]
    fn a_tag_is_compared_and_left_by_its_path() {
        as_the_window(walks);
    }
}
