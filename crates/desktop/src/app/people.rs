use super::undo;
use super::{Load, Main, OrGone, composer::Composer, runner::OpSpec, selector::move_to};
use crate::off::Off;
use crate::popup::{Kept, Popup};
use crate::select;
use crate::typo::{Role, Typeset};
use crate::{
    change::{Change, Long, left_out},
    field::{Completion, InputEvent, TextField},
    icon::{self, Icon},
    menu::{Item, Menu},
    theme::Theme,
    ui::{Tips, Tone, avatar, button, held_back, meta, pill, popover, spinner},
};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FontWeight, Stateful, Subscription, Window, div, px,
};
use murdock_core::forge::{Member, PrState, Reviewer, with_handles};
use murdock_core::git::journal::Recording;
use murdock_core::stack::asked::{self, ToAsk};
use murdock_kit::list::List;
use std::{collections::HashMap, sync::Arc};

const SHOWN: usize = 6;

/// So many reviewers stand on the page, after all who asked for changes.
const ON_PAGE: usize = 8;

fn few_of(reviewers: &[Reviewer]) -> usize {
    ON_PAGE + reviewers.iter().filter(|r| r.changes_requested).count()
}

/// The lines [`Main::reviewers_group`] draws for them.
pub(super) fn rows_of(reviewers: &[Reviewer]) -> usize {
    let all = reviewers.len();
    match left_out(few_of(reviewers), all) {
        0 => all,
        folded => all - folded + 1,
    }
}
// grid: fourteen of a menu's rows.
const PICK_ROOM: f32 = 14. * crate::menu::ROW_H;

pub(super) type Members = HashMap<usize, Load<Arc<Vec<Member>>>>;

pub(super) struct ReviewerPick {
    repo: usize,
    pr: Option<u64>,
    input: Entity<TextField>,
    often: HashMap<String, usize>,
    _events: Subscription,
}

/// What the card of a person said while it was up.
#[derive(Default)]
pub(super) struct PersonDrawn {
    asked: Kept<murdock_core::forge::Reviewer>,
    to_ask: Kept<(Member, String, &'static str)>,
}

/// What hangs under a text while somebody's name is typed in it.
pub(super) enum Mentions {
    Nobody,
    People { all: Vec<Member>, hidden: usize, lit: usize },
}

#[derive(Default)]
pub(super) struct Mentioning {
    nobody: bool,
    picked: Vec<Member>,
    /// The handles that stand in the text themselves, where a name would mean somebody else.
    written: Vec<String>,
    open: Option<(usize, usize)>,
    pub(super) drawn: Kept<Mentions>,
}

impl Mentioning {
    pub(super) fn keep(&mut self, who: Vec<Member>) {
        for m in who {
            if !self.picked.iter().any(|p| p.name == m.name) {
                self.picked.push(m);
            }
        }
    }

    /// What follows an `@` in the text that is a mention already.
    fn taken(&self) -> Vec<String> {
        let names = self.picked.iter().map(|p| p.name.clone());
        names.chain(self.written.iter().map(|h| h.trim_start_matches('@').to_string())).collect()
    }

    /// Picks `m`, and says how they are written into the text, which holds `around` beside it.
    fn take(&mut self, m: Member, around: [&str; 2]) -> String {
        let says = format!("@{}", m.name);
        let namesake = self.picked.iter().find(|p| p.name == m.name).is_some_and(|p| p.id != m.id);
        self.picked.retain(|p| p.id != m.id);
        if namesake && around.iter().any(|text| text.contains(&says)) {
            // The name stands for somebody else in this text.
            let says = m.handle.clone();
            self.written.push(says.clone());
            self.picked.push(m);
            return says;
        }
        self.picked.insert(0, m);
        says
    }
}

pub(super) fn mention_at(text: &str, caret: usize) -> Option<(usize, &str)> {
    let before = text.get(..caret)?;
    let at = before.rfind('@')?;
    let query = &before[at + 1..];
    let lead = before[..at].chars().next_back();
    let starts = lead.is_none_or(|c| c.is_whitespace() || "([{\"'".contains(c));
    let fits = query.len() <= 40
        && !query.contains('\n')
        && !query.contains("  ")
        && !query.starts_with(char::is_whitespace)
        && !query.ends_with(char::is_whitespace);
    (starts && fits).then_some((at, query))
}

/// The first of those who match, and how many more do.
fn suggestions<'a>(
    all: &'a [Member],
    query: &str,
    skip: impl Fn(&Member) -> bool,
) -> (Vec<&'a Member>, usize) {
    first_of(Member::find(all, query, all.len()).into_iter().filter(|m| !skip(m)).collect())
}

fn first_of(mut found: Vec<&Member>) -> (Vec<&Member>, usize) {
    let hidden = found.len().saturating_sub(SHOWN);
    found.truncate(SHOWN);
    (found, hidden)
}

/// A face the host knows nothing of yet.
const UNSENT: f32 = 0.6;

#[derive(Clone)]
struct Choice {
    who: Member,
    on: bool,
    /// One who reviews here often, or anybody where nobody does.
    regular: bool,
}

impl Choice {
    fn does(&self, pr: Option<u64>) -> String {
        let name = &self.who.name;
        match (self.on, pr) {
            (false, None) => format!("Ask {name} when you push"),
            (false, Some(n)) => format!("Ask {name} to review #{n}"),
            (true, _) => format!("Take {name} off the reviewers"),
        }
    }
}

const FACE: f32 = 22.;

fn person_row(t: &Theme, id: impl Into<gpui::ElementId>, m: &Member, lit: bool) -> Stateful<Div> {
    let face = avatar(t, &m.name, 18., crate::ui::face_of(m.avatar.as_deref()).as_ref()).into_any_element();
    crate::menu::row(t, id, Some(face), m.name.clone(), lit)
}

impl Composer {
    fn close_mentions(&mut self, cx: &mut Context<Main>) {
        self.mentioning.nobody = false;
        self.mentioning.open = None;
        self.input.update(cx, |input, _| input.set_completing(false));
        crate::frames::notify(cx);
    }

    fn take_mention(&mut self, m: Member, cx: &mut Context<Main>) {
        let Some((at, _)) = self.mentioning.open else { return };
        self.mentioning.open = None;
        self.input.update(cx, |input, cx| {
            input.set_completing(false);
            let (text, caret) = (input.text(cx), input.caret(cx));
            let apart = text[caret..].chars().next().is_some_and(char::is_alphanumeric);
            let says = self.mentioning.take(m, [&text[..at], &text[caret..]]);
            input.replace(at..caret, &format!("{says}{}", if apart { " " } else { "" }), cx);
        });
        crate::frames::notify(cx);
    }

    pub(super) fn to_send(&self, cx: &App) -> String {
        with_handles(&self.said(cx), &self.mentioning.picked)
    }

    pub(super) fn said(&self, cx: &App) -> String {
        super::pasted::lengthen(self.input.read(cx).text(cx).trim(), &self.pictures)
    }
}

impl crate::app::Repos {
    pub(in crate::app) fn reviewer_counts(&self, repo: usize) -> std::collections::HashMap<&str, usize> {
        let mut out = std::collections::HashMap::new();
        let infos = self.get(repo).and_then(|r| r.read.ready()).map(|i| i.as_slice()).unwrap_or(&[]);
        for r in infos.iter().filter_map(|i| i.pr.as_ref()).flat_map(|p| &p.reviewers) {
            if let Some(id) = r.id.as_deref() {
                *out.entry(id).or_default() += 1;
            }
        }
        out
    }
}

/// Whose card it is, and where their review stands.
fn person_head(t: &Theme, name: &str, face: Option<&str>, says: &'static str, tone: Tone) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(avatar(t, name, FACE, crate::ui::face_of(face).as_ref()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(t.text)
                .font_weight(FontWeight::MEDIUM)
                .child(select::read(name.to_string())),
        )
        .child(pill(says, tone).no_dot())
}

impl Main {
    pub(super) fn ensure_members(&mut self, repo: usize, cx: &mut Context<Self>) {
        if matches!(self.members.get(&repo), Some(Load::Loading | Load::Ready(_))) {
            return;
        }
        let Some(session) = self.repos.session(repo) else { return };
        self.members.insert(repo, Load::Loading);
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().off(move || session.forge.members()).await;
            let faces: Vec<String> =
                found.iter().flatten().filter_map(|m: &Member| m.avatar.clone()).collect();
            this.update(cx, |this, cx| {
                this.members.insert(
                    repo,
                    match found {
                        Ok(all) => Load::Ready(Arc::new(all)),
                        Err(e) => Load::Failed(format!("{e:#}")),
                    },
                );
                let fields: Vec<_> = this.writers().map(|c| c.input.clone()).collect();
                for field in fields {
                    this.composer_typed(&field, cx);
                }
                crate::frames::notify(cx);
            })
            .or_gone();
            for some in faces.chunks(32) {
                let some = some.to_vec();
                let got =
                    cx.background_executor().off(move || murdock_core::forge::avatar::fetch(some)).await;
                if got > 0 {
                    this.update(cx, |_, cx| crate::frames::notify(cx)).or_gone();
                }
            }
        })
        .detach();
    }

    pub(super) fn members_of(&self, repo: usize) -> &[Member] {
        match self.members.get(&repo) {
            Some(Load::Ready(all)) => all,
            _ => &[],
        }
    }

    /// Who reviews it, a line each, at the top of the page's list.
    pub(super) fn reviewers_group(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        use super::detail::{FACE, LINE_H, Line, side_group_with};
        if c.is_commit() {
            return None;
        }
        let repo = self.reading.detail_repo()?;
        let pr = c.pr.as_ref();
        let (id, draft) = (pr.map(|p| p.id), pr.is_some_and(|p| p.draft));
        let open = pr.is_none_or(|p| p.state == PrState::Open);
        let held = draft && self.repos.session(repo).is_some_and(|s| !s.forge.kind().tells_on_drafts());
        let local = self.asks_when_pushed(repo, c);
        let to_ask = local.and_then(|l| self.to_ask(repo, l));
        let still_read = local.is_some() && to_ask.is_none();
        let unsent = match id {
            Some(id) => self.still_to_ask(repo, id),
            None => to_ask.map_or_else(Vec::new, |a| a.people),
        };
        let reviewers = pr.map_or(&[][..], |p| &p.reviewers);
        let few = few_of(reviewers);
        let (first, then): (Vec<_>, Vec<_>) = reviewers.iter().partition(|r| r.changes_requested);
        let asked = first.into_iter().chain(then).map(|r| {
            let (word, tone) = match (r.approved, r.changes_requested) {
                (true, _) => ("Approved", Tone::Success),
                (_, true) => ("Asked for changes", Tone::Danger),
                _ if held => ("Once it is ready", Tone::Neutral),
                _ => ("Asked", Tone::Neutral),
            };
            let card = r.id.clone().filter(|_| open && !r.is_me);
            (r.name.clone(), r.avatar.clone(), word, tone, draft && r.unanswered(), card)
        });
        let unsent = unsent.into_iter().map(|m| {
            let word = match id {
                None => "When you push",
                Some(_) if draft => "Once it is ready",
                Some(_) => "Not asked yet",
            };
            (m.name, m.avatar, word, Tone::Neutral, true, Some(m.id))
        });
        let rows = asked.chain(unsent).enumerate().map(|(i, (name, face, word, tone, faint, card))| {
            let face = avatar(t, &name, FACE, crate::ui::face_of(face.as_deref()).as_ref());
            let ink = if tone == Tone::Neutral { t.text_muted } else { tone.color(t) };
            let line = Line::new(name.clone())
                .face(div().flex_none().when(faint, |d| d.opacity(UNSENT)).child(face))
                .trail(div().whitespace_nowrap().text_color(ink).child(word));
            match card {
                Some(who) => line
                    .pressed(t, ("reviewer", i), name)
                    .opens(0., t.text)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.open_person(who.clone(), window, cx)
                    }))
                    .into_any_element(),
                None => line.draw(t, ("reviewer", i)).into_any_element(),
            }
        });
        let mut rows: Vec<AnyElement> = rows.collect();
        let folded = left_out(few, rows.len());
        if folded > 0 {
            let shown = c.whole.contains(&Long::Reviewers);
            let rest = rows.split_off(few);
            let says = format!("{folded} more");
            let fold = Line::new(says.clone())
                .face(div())
                .folds(t, "reviewers-more", says, shown)
                .text_color(t.text_muted)
                .tip(if shown { "List fewer" } else { "List every reviewer" })
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.flip_whole(Long::Reviewers, cx)));
            rows.push(fold.into_any_element());
            rows.extend(rest.into_iter().filter(|_| shown));
        }
        if rows.is_empty() && !open {
            return None;
        }
        let nobody = rows.is_empty().then(|| {
            let unknown = id.is_none() && c.branch().is_some_and(|b| self.pr_not_known(repo, b));
            let says = match (unknown, still_read) {
                (true, _) => "Not known",
                (_, true) => "\u{a0}",
                _ => "Nobody yet",
            };
            div().py_1().line_height(px(LINE_H)).typeset(t, Role::SmallMuted).child(select::label(says))
        });
        let add = open.then(|| {
            super::detail::hung(
                button("add-reviewer", "Add")
                    .small()
                    .tone(Tone::Accent)
                    .tooltip("Add or remove reviewers")
                    .disabled_because(self.repos.denied(repo, murdock_core::forge::access::Action::Reviewers))
                    .raises()
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.open_reviewer_pick(repo, id, window, cx)
                    })),
            )
        });
        Some(side_group_with(t, "Reviewers", add).children(rows).children(nobody))
    }

    pub(super) fn open_person(&mut self, who: String, window: &mut Window, cx: &mut Context<Self>) {
        let card = Popup::open(crate::popup::pressed(window), cx);
        self.reading.person_open.open(card, who, cx);
        crate::frames::notify(cx);
    }

    pub(super) fn person_popover(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (popup, rid) = self.reading.person_open.drawn(cx).map(|(p, who)| (p.clone(), who.clone()))?;
        let repo = self.reading.detail_repo()?;
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        let asked =
            || c.pr.as_ref()?.reviewers.iter().find(|r| r.id.as_deref() == Some(rid.as_str())).cloned();
        let r = self.reading.person_drawn.asked.shows(popup.is_up(), asked);
        let (Some(pr), Some(r)) = (c.pr.as_ref(), r) else {
            return self.to_ask_popover(repo, c, &rid, &popup, t, cx);
        };
        let (said, tone) = if r.approved {
            ("Approved", Tone::Success)
        } else if r.changes_requested {
            ("Requested changes", Tone::Danger)
        } else {
            ("Has not reviewed yet", Tone::Neutral)
        };
        let reviewed = r.approved || r.changes_requested;
        let (id, name) = (pr.id, r.name.clone());
        let denied = self.repos.denied(repo, murdock_core::forge::access::Action::Reviewers);
        let head = person_head(t, &r.name, r.avatar.as_deref(), said, tone);
        let (off, again) = (rid.clone(), rid.clone());
        let rerequests = self.repos.session(repo).is_some_and(|s| s.forge.capabilities().rerequests);
        let foot = div()
            .flex()
            .items_center()
            .gap_1()
            .child(div().flex_1())
            .child(button("person-off", "Remove reviewer").small().disabled_because(denied.clone()).on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.reading.person_open.shut(cx);
                    this.change_reviewers(repo, id, &off, false, cx);
                }),
            ))
            .when(rerequests, |row| {
                row.child(
                    button("person-again", "Ask again")
                        .small()
                        .style(crate::ui::ButtonStyle::Primary)
                        .icon(Icon::Refresh)
                        .tooltip("Ask them to review the change as it is now")
                        .disabled_because(
                            denied.or_else(|| (!reviewed).then(|| format!("{name} has not reviewed it yet"))),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.reading.person_open.shut(cx);
                            this.rerequest_review(repo, id, (&again, name.clone()), cx);
                        })),
                )
            });
        let card = div().w(px(280.)).flex().flex_col().gap_3().p_3().child(head).child(foot);
        Some(popover(t, &popup, card))
    }

    fn to_ask_popover(
        &self,
        repo: usize,
        c: &Change,
        id: &str,
        popup: &Popup,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let now = || {
            let (to_ask, when) = match &c.pr {
                None => (self.to_ask(repo, self.asks_when_pushed(repo, c)?)?, "Asked when you push"),
                Some(pr) => {
                    let when = if pr.draft { "Asked once it is marked ready" } else { "Not asked yet" };
                    (ToAsk::chosen(&self.still_to_ask(repo, pr.id)), when)
                }
            };
            let who = to_ask.people.iter().find(|m| m.id == id)?.clone();
            let why = murdock_core::text::capital(&to_ask.why(self.repos.session(repo)?.forge.kind()));
            Some((who, why, when))
        };
        let pr = c.pr.as_ref().map(|p| p.id);
        let (who, why, when) = (*self.reading.person_drawn.to_ask.shows(popup.is_up(), now)?).clone();
        let head = person_head(t, &who.name, who.avatar.as_deref(), when, Tone::Neutral);
        let off = button("to-ask-off", "Remove reviewer").small().on_click(cx.listener(
            move |this, _: &ClickEvent, _, cx| {
                this.reading.person_open.shut(cx);
                match pr {
                    Some(pr) => this.change_reviewers(repo, pr, &who.id, false, cx),
                    None => this.choose_to_ask(repo, who.clone(), false, cx),
                }
            },
        ));
        let foot = div()
            .flex()
            .items_center()
            .gap_1()
            .child(div().flex_1().child(meta(t, select::read(why).pressed().beside())))
            .child(off);
        // grid: as wide as its two lines need.
        let card = div().w(px(340.)).flex().flex_col().gap_3().p_3().child(head).child(foot);
        Some(popover(t, popup, card))
    }

    fn rerequest_review(
        &mut self,
        repo: usize,
        pr: u64,
        (who, name): (&str, String),
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.repos.session(repo) else { return };
        tracing::info!(target: "murdock::ui", "rerequest review on #{pr}");
        let spec = OpSpec::on_pr(repo, pr, "rerequest", format!("asking {name} again"));
        let who = who.to_string();
        self.run_op(
            spec,
            move || session.forge.rerequest_review(pr, &who),
            move |this, result, cx| {
                match result {
                    Ok(()) => {
                        this.after_write(repo, true, cx);
                        this.answer(format!("Asked {name} to review again"));
                    }
                    Err(e) => this.fail_with("rerequest", &e),
                }
                crate::frames::notify(cx);
            },
            cx,
        );
    }

    fn change_reviewers(&mut self, repo: usize, pr: u64, who: &str, add: bool, cx: &mut Context<Self>) {
        let Some(session) = self.repos.session(repo) else { return };
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let Some(current) = c.pr.as_ref().filter(|p| p.id == pr) else { return };
        let named = current
            .reviewers
            .iter()
            .find(|r| r.id.as_deref() == Some(who))
            .map(|r| r.name.clone())
            .or_else(|| self.members_of(repo).iter().find(|m| m.id == who).map(|m| m.name.clone()))
            .or_else(|| c.waiting.iter().find(|m| m.id == who).map(|m| m.name.clone()));
        let name = named.unwrap_or_else(|| who.to_string());
        let member = self.members_of(repo).iter().find(|m| m.id == who).cloned();
        if add && current.asks(who) {
            return;
        }
        let current = current.clone();
        // Kept here until it is ready, so it is no edit of the host's pull request.
        let later = !current.asks(who) && (!add || current.draft && session.forge.kind().tells_on_drafts());
        let when = if later { "is asked once it is marked ready" } else { "asked to review" };
        tracing::info!(target: "murdock::ui", "{} reviewer on #{pr}", if add { "add" } else { "remove" });
        let spec = OpSpec::on_pr(
            repo,
            pr,
            "reviewers",
            format!("{} {name}", if add { "asking" } else { "taking off" }),
        );
        let avatar = member.as_ref().and_then(|m| m.avatar.clone());
        let edit = super::guess::PrEdit::Reviewer { add, id: who.to_string(), name: name.clone(), avatar };
        let ticket = (!later).then(|| self.edit_pr(repo, pr, edit));
        if let Some(Load::Ready(c)) = self.reading.detail_mut().filter(|_| later) {
            c.waiting.retain(|m| m.id != who);
            c.waiting.extend(member.filter(|_| add));
        }
        let who = who.to_string();
        crate::frames::notify(cx);
        self.run_op(
            spec,
            move || {
                let (add, off) = if add { (vec![&*who], vec![]) } else { (vec![], vec![&*who]) };
                let change = |git: Option<&Recording>| {
                    asked::change(git, session.forge.as_ref(), &current, &add, &off)
                };
                match session.git() {
                    Ok(git) => {
                        undo::recorded(git, format!("change who reviews #{pr}"), |git| change(Some(git)))
                    }
                    Err(_) => change(None),
                }
            },
            move |this, result, cx| match result {
                Ok(done) => {
                    if let Some(ticket) = ticket {
                        this.settle_pr(ticket, done.unasked.is_empty());
                    }
                    this.after_write(repo, true, cx);
                    match done.unasked {
                        none if none.is_empty() => this.note(if add {
                            format!("{name} {when}")
                        } else {
                            format!("{name} taken off the reviewers")
                        }),
                        said => this.warn(said.join(". "), None),
                    }
                    crate::frames::notify(cx);
                }
                Err(e) => {
                    match ticket {
                        Some(ticket) => this.settle_pr(ticket, false),
                        None => this.reload_detail(cx),
                    }
                    this.fail_with("reviewers", &e);
                    crate::frames::notify(cx);
                }
            },
            cx,
        );
    }

    pub(super) fn open_reviewer_pick(
        &mut self,
        repo: usize,
        pr: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ensure_members(repo, cx);
        let input = cx.new(|cx| TextField::new("Find someone…", cx).single_line().bare());
        let events = cx.subscribe(&input, |this, input, ev: &InputEvent, cx| {
            if let (InputEvent::Changed, Some(menu)) = (ev, this.reviewer_pick.menu()) {
                menu.wrote(!input.read(cx).text(cx).is_empty());
                crate::frames::notify(cx);
            }
        });
        window.focus(&input.read(cx).focus_handle.clone(), cx);
        let often = self.repos.reviewer_counts(repo).into_iter().map(|(id, n)| (id.to_string(), n)).collect();
        let picks = move_to(cx, |this: &mut Main, ix: usize, window, cx| this.pick_reviewer(ix, window, cx));
        let at = crate::popup::pressed(window).for_height(PICK_ROOM);
        let menu = Menu::open(at, window, cx, picks).searched(input.read(cx).focus_handle.clone());
        self.reviewer_pick.open(menu, ReviewerPick { repo, pr, input, often, _events: events }, cx);
        crate::frames::notify(cx);
    }

    pub(super) fn close_reviewer_pick(&mut self, cx: &mut Context<Self>) {
        if self.reviewer_pick.shut(cx) {
            crate::frames::notify(cx);
        }
    }

    /// It stays up, for the next one.
    fn pick_reviewer(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pick) = self.reviewer_pick.get() else { return };
        let Some(choice) = self.reviewer_choices(pick, cx).0.into_iter().nth(ix) else { return };
        let (repo, pr) = (pick.repo, pick.pr);
        let input = pick.input.clone();
        input.update(cx, |input, cx| input.set_text("", cx));
        window.focus(&input.read(cx).focus_handle.clone(), cx);
        let Choice { who, on, .. } = choice;
        match pr {
            Some(pr) => self.change_reviewers(repo, pr, &who.id, !on, cx),
            None => self.choose_to_ask(repo, who, !on, cx),
        }
        crate::frames::notify(cx);
    }

    /// Whom a local pull request asks is not known yet.
    fn defaults_unread(&self, pick: &ReviewerPick) -> bool {
        let Some(Load::Ready(c)) = self.reading.detail() else { return false };
        self.asks_when_pushed(pick.repo, c).is_some_and(|l| self.to_ask(pick.repo, l).is_none())
    }

    fn reviewer_choices(&self, pick: &ReviewerPick, cx: &App) -> (Vec<Choice>, usize) {
        let Some(Load::Ready(c)) = self.reading.detail() else { return Default::default() };
        let pr = c.pr.as_ref().filter(|p| Some(p.id) == pick.pr);
        let query = pick.input.read(cx).text(cx);
        if self.defaults_unread(pick) {
            return Default::default();
        }
        let to_ask = self.asks_when_pushed(pick.repo, c).and_then(|l| self.to_ask(pick.repo, l));
        let to_ask = to_ask.map(|a| a.people).unwrap_or_default();
        let asked = |m: &Member| match pr {
            Some(p) => p.asks(&m.id) || c.waiting.contains(m),
            None => to_ask.iter().any(|a| a.id == m.id),
        };
        let defaults = self.default_reviewers.get(&pick.repo).and_then(Option::as_ref);
        let author = |m: &Member| match pr {
            Some(p) => m.name == p.author,
            None => defaults.is_some_and(|d| d.me.as_ref() == Some(&m.id)),
        };
        let count = |m: &Member| pick.often.get(m.id.as_str()).copied().unwrap_or(0);
        let mut members: Vec<Member> = self.members_of(pick.repo).to_vec();
        members.sort_by_key(|m| std::cmp::Reverse(count(m)));
        let nobody = members.iter().all(|m| count(m) == 0);
        let choice = |m: &Member| Choice { who: m.clone(), on: asked(m), regular: nobody || count(m) > 0 };
        let (found, hidden) = suggestions(&members, &query, author);
        let mut out: Vec<Choice> = found.into_iter().map(choice).collect();
        out.sort_by_key(|c| !c.regular);
        (out, hidden)
    }

    pub(super) fn reviewer_popover(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (menu, pick) = self.reviewer_pick.drawn(cx)?;
        let (choices, hidden) = self.reviewer_choices(pick, cx);
        menu.lists(choices.iter().map(|c| Item::new(c.who.id.clone())).collect());
        let written = pick.input.read(cx).text(cx);
        let people = self.members.get(&pick.repo).filter(|_| !self.defaults_unread(pick));
        let body: AnyElement = match people {
            None | Some(Load::Loading) if choices.is_empty() => {
                let waits = div().py_2().px_3().child(spinner(t.text_muted));
                held_back("members-loading", waits.debug_selector(|| "people-loading".into()))
                    .into_any_element()
            }
            Some(Load::Failed(e)) if choices.is_empty() => {
                let says = div().py_2().px_3().text_color(t.error).child(select::read(e.clone()));
                select::plain_page(select::column::card("reviewers"), says).into_any_element()
            }
            _ if choices.is_empty() => {
                let said = if written.trim().is_empty() {
                    "Nobody else can review here. Add a collaborator on the host first"
                } else {
                    "Nobody else matches"
                };
                let says = div().py_2().px_3().text_color(t.text_placeholder).child(select::label(said));
                says.into_any_element()
            }
            _ => {
                let mut rows = crate::menu::rows(menu);
                for (ix, choice) in choices.iter().enumerate() {
                    if ix == 0 || choices[ix - 1].regular != choice.regular {
                        let says = if ix == 0 { "Ask a person" } else { "Ask someone else" };
                        rows = rows.child(div().px_2().pt_2().pb_1().typeset(t, Role::Overline).child(says));
                    }
                    let Choice { who, on, .. } = choice;
                    let row = person_row(t, ("reviewer-choice", ix), who, menu.lit() == Some(ix))
                        .when(*on, |d| {
                            d.child(meta(t, if pick.pr.is_some() { "requested" } else { "on push" }))
                        })
                        .child(crate::menu::tick(t, *on))
                        .tip(choice.does(pick.pr));
                    rows = rows.child(menu.item(ix, row));
                }
                rows.children(crate::menu::more(t, hidden, "narrow")).into_any_element()
            }
        };
        let does = menu.lit().and_then(|ix| choices.get(ix)).map(|c| {
            let says = c.does(pick.pr);
            div()
                .px_2()
                .pt_2()
                .pb_1()
                .typeset(t, Role::MetaFaint)
                .child(format!("{} {says}", crate::keys::enter()))
        });
        // grid: wide enough for a name beside "requested" and the tick.
        let card =
            crate::menu::body(t).w(px(280.)).child(crate::menu::search(t, pick.input.clone())).child(body);
        Some(crate::menu::hung(t, menu, card.children(does)))
    }

    pub(super) fn composer_typed(&mut self, field: &Entity<TextField>, cx: &mut Context<Self>) {
        let Some(repo) = self.reading.detail_repo() else { return };
        let (text, caret) = {
            let input = field.read(cx);
            (input.text(cx).to_string(), input.caret(cx))
        };
        let typing = mention_at(&text, caret);
        if typing.is_some() {
            self.ensure_members(repo, cx);
        }
        let taken_words = self.writer_mut(field).map(|c| c.mentioning.taken()).unwrap_or_default();
        let taken = |q: &str| {
            let after = |says: &String| q.strip_prefix(says.as_str()).map(|rest| rest.chars().next());
            taken_words.iter().filter_map(after).any(|next| next.is_none_or(|c| !c.is_alphanumeric()))
        };
        let open = typing
            .filter(|(_, q)| !taken(q) && !Member::mentioned(self.members_of(repo), q, 1).is_empty())
            .map(|(at, _)| at);
        let word = |q: &str| !q.is_empty() && !q.contains(char::is_whitespace);
        let nobody = open.is_none()
            && !self.members_of(repo).is_empty()
            && typing.is_some_and(|(_, q)| word(q) && !taken(q));
        let Some(comp) = self.writer_mut(field) else { return };
        comp.mentioning.nobody = nobody;
        let lit = match (comp.mentioning.open, open) {
            (Some((was, lit)), Some(at)) if was == at => lit,
            _ => 0,
        };
        comp.mentioning.open = open.map(|at| (at, lit));
        comp.input.update(cx, |input, _| input.set_completing(open.is_some()));
        crate::frames::notify(cx);
    }

    fn mention_choices(&self, field: &Entity<TextField>, cx: &App) -> (Vec<Member>, usize) {
        let Some(repo) = self.reading.detail_repo() else { return Default::default() };
        let input = field.read(cx);
        let text = input.text(cx);
        let Some((_, query)) = mention_at(&text, input.caret(cx)) else { return Default::default() };
        let all = self.members_of(repo);
        let (found, hidden) = first_of(Member::mentioned(all, query, all.len()));
        (found.into_iter().cloned().collect(), hidden)
    }

    pub(super) fn mention_key(&mut self, field: &Entity<TextField>, key: Completion, cx: &mut Context<Self>) {
        match key {
            Completion::Move(step) => {
                // All of them are seen at once.
                let len = self.mention_choices(field, cx).0.len();
                let list = List { len, lands: &|_| true, stands: &|_| 0. ..0., seen: 1. };
                if let Some((_, lit)) = self.writer_mut(field).and_then(|c| c.mentioning.open.as_mut())
                    && let Some(to) = list.step(Some(*lit), step)
                {
                    *lit = to;
                }
                crate::frames::notify(cx);
            }
            Completion::Accept | Completion::Inside => {
                let lit = self.writer_mut(field).and_then(|c| c.mentioning.open).map(|(_, l)| l).unwrap_or(0);
                if let Some(m) = self.mention_choices(field, cx).0.into_iter().nth(lit)
                    && let Some(c) = self.writer_mut(field)
                {
                    c.take_mention(m, cx);
                }
            }
            Completion::Dismiss => {
                if let Some(c) = self.writer_mut(field) {
                    c.close_mentions(cx);
                }
            }
            Completion::Erase => {}
        }
    }

    pub(super) fn mentions(&self, c: &Composer, cx: &App) -> Option<Mentions> {
        if c.mentioning.nobody {
            return Some(Mentions::Nobody);
        }
        let lit = c.mentioning.open?.1;
        let (all, hidden) = self.mention_choices(&c.input, cx);
        (!all.is_empty()).then_some(Mentions::People { all, hidden, lit })
    }
}

pub(super) fn mention_list(
    t: &Theme,
    says: &Mentions,
    field: &Entity<TextField>,
    main: &gpui::WeakEntity<Main>,
) -> Div {
    let Mentions::People { all, hidden, lit } = says else {
        let says = div().px_2().py_1().typeset(t, Role::Meta).child("No matching people");
        return crate::menu::body(t).child(says);
    };
    crate::menu::body(t)
        .children(all.iter().cloned().enumerate().map(|(ix, m)| {
            let (field, main) = (field.clone(), main.clone());
            person_row(t, ("mention", ix), &m, ix == *lit)
                .when(ix == *lit, |row| {
                    row.child(icon::draw(Icon::Enter, t.text_muted).size(px(icon::SIZE_SM)).flex_none())
                })
                .on_click(move |_: &ClickEvent, window, cx| {
                    main.update(cx, |this, cx| {
                        if let Some(c) = this.writer_mut(&field) {
                            c.take_mention(m.clone(), cx);
                        }
                        window.focus(&field.read(cx).focus_handle.clone(), cx);
                    })
                    .ok();
                })
        }))
        .children(crate::menu::more(t, *hidden, "narrow"))
        .child(
            div()
                .px_2()
                .pt_1()
                .typeset(t, Role::MetaFaint)
                .child(format!("↑↓ · {} mention · Esc", crate::keys::enter())),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::detail::read::follows_writes::page_up;

    /// Until the default reviewers of a local pull request are read, the list waits: it does not say
    /// that nobody can review here.
    #[gpui::test]
    fn the_people_to_ask_wait_for_the_default_ones(cx: &mut gpui::TestAppContext) {
        let (main, cx, _fake, _, _dir) = page_up(cx);
        main.update_in(cx, |m, window, cx| {
            m.members.insert(0, Load::Ready(Arc::new(vec![ada()])));
            m.default_reviewers.insert(0, None);
            let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!("it is read") };
            c.pr = None;
            c.local = Some(crate::change::tests::local_pr());
            m.open_reviewer_pick(0, None, window, cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("people-loading").is_some());
        main.update(cx, |m, cx| {
            let to_ask = murdock_core::stack::asked::ToAsk::chosen(&[]);
            m.default_reviewers.insert(0, Some(Arc::new(crate::app::asked::ByDefault { to_ask, me: None })));
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("people-loading").is_none());
        assert_eq!(
            main.read_with(cx, |m, cx| m.reviewer_choices(m.reviewer_pick.get().unwrap(), cx).0.len()),
            1
        );
    }

    fn ada() -> Member {
        Member { id: "{a}".into(), name: "Ada Lovelace".into(), avatar: None, handle: "@{a}".into() }
    }

    #[test]
    fn a_mention_starts_at_an_at_sign_that_starts_a_word() {
        assert_eq!(mention_at("hi @ad", 6), Some((3, "ad")));
        assert_eq!(mention_at("@", 1), Some((0, "")));
        assert_eq!(mention_at("(@Ada Lo", 8), Some((1, "Ada Lo")));
        assert_eq!(mention_at("me@ad", 5), None);
    }

    #[test]
    fn a_finished_word_or_a_new_line_ends_the_mention() {
        assert_eq!(mention_at("@Ada ", 5), None);
        assert_eq!(mention_at("@Ada\nx", 6), None);
        assert_eq!(mention_at("@ Ada", 5), None);
        assert_eq!(mention_at("@ad more", 3), Some((0, "ad")));
    }

    #[test]
    fn a_picked_name_is_sent_as_the_handle() {
        let grace = Member { id: "{g}".into(), name: "Ada".into(), avatar: None, handle: "@{g}".into() };
        let body = "@Ada Lovelace and @Ada, have a look";
        assert_eq!(with_handles(body, &[grace, ada()]), "@{a} and @{g}, have a look");
        assert_eq!(with_handles("@Bob hi", &[ada()]), "@Bob hi");
    }

    #[test]
    fn whoever_an_edit_opened_on_is_still_mentioned_unless_two_share_the_name() {
        let bob =
            |id: &str| Member { id: id.into(), name: "Bob".into(), avatar: None, handle: format!("@{id}") };
        let all = [ada(), bob("b1"), bob("b2")];
        let mut open = Mentioning::default();
        open.keep(murdock_core::forge::named_in("@Ada Lovelace and @Bob, look", &all));
        assert_eq!(
            with_handles("@Ada Lovelace and @Bob, look again", &open.picked),
            "@{a} and @Bob, look again"
        );
    }

    /// Picks people one after another, each time beside what is left of the text, and says what is sent.
    #[test]
    fn of_two_with_one_name_the_one_picked_is_mentioned() {
        let bob = |handle: &str| Member {
            id: handle.into(),
            name: "Bob".into(),
            avatar: None,
            handle: handle.into(),
        };
        let (one, two) = (|| bob("@bob"), || bob("@Bob2"));
        let mut open = Mentioning::default();
        assert_eq!(open.take(one(), ["", ""]), "@Bob");
        assert_eq!(open.take(two(), ["", ""]), "@Bob", "the first was erased");
        assert_eq!(with_handles("@Bob look", &open.picked), "@Bob2 look");
        assert_eq!(open.take(two(), ["@Bob and ", ""]), "@Bob", "the same one twice");
        let says = open.take(one(), ["@Bob and ", " look"]);
        assert_eq!(with_handles(&format!("@Bob and {says} look"), &open.picked), "@Bob2 and @bob look");
        let mut open = Mentioning::default();
        open.take(one(), ["", ""]);
        assert_eq!(open.taken(), ["Bob"], "a handle that is not written shuts no menu");
        let says = open.take(two(), ["@Bob and ", ""]);
        assert_eq!(with_handles(&format!("@Bob and {says}"), &open.picked), "@bob and @Bob2");
    }

    #[test]
    fn an_empty_query_suggests_everyone_but_the_skipped() {
        let all =
            vec![ada(), Member { id: "b".into(), name: "Bob".into(), avatar: None, handle: "@b".into() }];
        assert_eq!(suggestions(&all, "", |_| false).0.len(), 2);
        assert_eq!(suggestions(&all, "", |m| m.id == "b").0.len(), 1);
        assert_eq!(suggestions(&all, "love", |_| false).0[0].name, "Ada Lovelace");
        let many: Vec<Member> = (0..9).map(|n| Member { id: n.to_string(), ..ada() }).collect();
        let (shown, hidden) = suggestions(&many, "", |m| m.id == "0");
        assert_eq!((shown.len(), hidden), (SHOWN, 2), "the rest are counted, without the skipped");
        let mentioned = |q: &str| Member::mentioned(&all, q, 6).len();
        assert_eq!((mentioned(""), mentioned("ada love"), mentioned("adalove")), (2, 1, 1));
        assert_eq!(mentioned("Ada Lovelace a"), 0, "the sentence goes on past the name");
        assert_eq!(mentioned("alace"), 0, "letters apart are a word, and no person");
    }
}
