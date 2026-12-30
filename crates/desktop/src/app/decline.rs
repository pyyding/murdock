//! Asks before a pull request is declined, as a host may never open it again, and moves what stands on it
//! (`stack::decline`).

use super::guess::Guess;
use super::ops::StackOp;
use super::runner::{OpKind, OpSpec};
use super::{DetailKey, Main, OrGone, undo};
use crate::off::Off;
use crate::{
    field::{InputEvent, TextField},
    theme::Theme,
    typo::{Role, Typeset as _},
    ui::{DialogWidth, Modal, Tone, button, checkbox, dialog, labeled_checkbox, modal, segments},
};
use gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, Div, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Styled as _, div, relative,
};
use murdock_core::config::RepoRef;
use murdock_core::flow::Report;
use murdock_core::forge::{PrState, ProviderKind, PullRequest};
use murdock_core::stack::BranchInfo;
use murdock_core::stack::decline::{self, Behind, First, Picks, Plan};
use murdock_core::stack::deed::Changed;

/// What was typed for the pull request `id`. It outlives the question, as the host may refuse the decline.
pub(super) struct Why {
    repo: RepoRef,
    id: u64,
    field: Entity<TextField>,
}

pub(super) struct DeclineAsk {
    repo: usize,
    id: u64,
    title: String,
    /// Its author, where that is somebody else.
    theirs: Option<String>,
    /// By the rows until it is read, so that the card opens whole and nothing in it moves.
    plan: Plan,
    /// Why it could not be read, once somebody tried.
    read: Option<Result<(), String>>,
    /// Whether what stands on it goes too, once the person said.
    ticked: Option<bool>,
    /// The rest of what the person picked.
    picked: Picks,
    /// How high the card is, by the rows: what is read later scrolls in it, and no button moves for it.
    high: f32,
    /// All that its button may say by the rows, which it goes on having room for.
    acts: Vec<String>,
    why: Entity<TextField>,
}

/// The two ticks of the question. Which the first is, goes by what is declined.
#[derive(Clone, Copy)]
enum Tick {
    Also,
    Deletes,
}

impl DeclineAsk {
    fn after(&self, host: ProviderKind, picks: Picks) -> String {
        let whose = self.theirs.as_ref().map(|who| format!("{who} opened it. ")).unwrap_or_default();
        format!("{whose}{}", self.plan.after(host, picks))
    }

    /// Room for the longest question by the rows, and for a paragraph that is only known once it is read.
    fn high(&self, host: ProviderKind) -> f32 {
        // grid: a line of the body, and how many letters it has at least.
        const LINE: f32 = 21.;
        const LETTERS: usize = 54;
        // The title and the buttons, and what is between them and the body.
        const ENDS: f32 = 176.;
        let lines = |says: &str| says.chars().count().div_ceil(LETTERS) as f32 * LINE;
        let of = |picks: &Picks| {
            let gap = if picks.whole { 4. } else { 12. };
            let says: f32 = self.says(*picks).iter().map(|s| lines(s) + gap).sum();
            let ticks: f32 = self.ticks(*picks).iter().map(|(_, says, ..)| lines(says) + 12.).sum();
            lines(&self.after(host, *picks)) + says + ticks
        };
        let choice = if self.plan.reach().is_some() { 40. } else { 0. };
        // The field for why, with its label.
        const WHY: f32 = 100.;
        ENDS + WHY + choice + 3. * LINE + self.others().iter().map(of).fold(0., f32::max)
    }

    /// Without a plan that was read, only the one is declined.
    fn picks(&self) -> Picks {
        if matches!(self.read, Some(Err(_))) {
            return Picks::default();
        }
        // The stack it was picked for may be none by now.
        let whole = self.picked.whole && self.plan.reach().is_some();
        Picks { whole, moves: self.ticked.unwrap_or(!self.plan.asks()), ..self.picked }
    }

    fn behind(&self) -> Option<Behind> {
        self.plan.behind(self.picks())
    }

    fn press(&mut self, tick: Tick) {
        let picks = self.picks();
        match tick {
            Tick::Also if picks.whole => self.picked.theirs = !picks.theirs,
            Tick::Also => self.ticked = Some(!picks.moves),
            Tick::Deletes => self.picked.deletes = !picks.deletes,
        }
    }

    /// Each question that a press on the choice or a tick leads to: the card has the room of the longest,
    /// so that nothing in it moves.
    fn others(&self) -> Vec<Picks> {
        let picks = self.picks();
        let both = |whole| {
            let of = |(on, deletes)| Picks { whole, moves: on, theirs: on, deletes };
            [(true, true), (true, false), (false, true), (false, false)].map(of)
        };
        match (&self.read, self.plan.reach()) {
            (Some(Err(_)), _) => vec![picks],
            (_, Some(_)) => [both(false), both(true)].concat(),
            (_, None) => both(false).to_vec(),
        }
    }

    fn says(&self, picks: Picks) -> Vec<String> {
        let failed = self.read.as_ref().and_then(|read| read.as_ref().err());
        let failed =
            failed.map(|e| format!("What stands on it could not be read, so nothing else moves: {e}"));
        let stop = self.plan.behind(picks).map(|b| b.says);
        let says = self.plan.says(picks).into_iter().chain(self.plan.stays_beside_the_tick(picks));
        says.chain(failed).chain(stop).collect()
    }

    /// Each tick with its words, whether it is on and whether it can be pressed.
    fn ticks(&self, picks: Picks) -> Vec<(Tick, String, bool, bool)> {
        if matches!(self.read, Some(Err(_))) {
            return Vec::new();
        }
        let also = match picks.whole {
            true => self.plan.theirs().map(|says| (Tick::Also, says, picks.theirs, true)),
            false => self.plan.also().map(|says| (Tick::Also, says, picks.moves, true)),
        };
        let deletes = self.plan.tick(picks).map(|t| (Tick::Deletes, t.says, picks.deletes && t.can, t.can));
        also.into_iter().chain(deletes).collect()
    }

    fn acts(&self) -> Vec<String> {
        self.others().iter().filter_map(|picks| self.act(*picks)).collect()
    }

    fn act(&self, picks: Picks) -> Option<String> {
        Some(match self.plan.behind(picks).map(|b| b.first) {
            None if picks.whole => "Decline the stack".into(),
            None => format!("Decline #{}", self.id),
            Some(First::Restack) => "Restack…".into(),
            Some(First::Push) => "Push…".into(),
            Some(First::Pull) => "Pull…".into(),
            Some(First::Unread) => "Try again".into(),
            Some(First::CheckOut | First::Fetch) => return None,
        })
    }
}

/// `shown`, with the room of the highest of `others`, which lie unseen over it.
fn steady(shown: Div, others: impl IntoIterator<Item = Div>) -> Div {
    let over = |el: Div| el.flex_none().w_full().ml(relative(-1.)).invisible();
    div().flex().child(shown.flex_none().w_full()).children(others.into_iter().map(over))
}

/// The plan by the rows alone.
fn at_hand(pr: &PullRequest, rows: &[&BranchInfo], in_checkout: bool) -> Plan {
    let prs = || rows.iter().filter_map(|i| i.pr.as_ref());
    let ends = |p: &PullRequest| rows.iter().any(|i| i.branch == p.source_branch && i.base);
    let plan = Plan::at_hand(pr, prs())
        .with_stack(pr, prs(), &ends)
        .with_local(rows.iter().copied().filter(|_| !pr.from_fork));
    if in_checkout { plan } else { plan.in_no_checkout() }
}

impl Main {
    pub(super) fn ask_decline(&mut self, repo: usize, id: u64, cx: &mut Context<Self>) {
        let Some(pr) = self.pr_shown(repo, id) else { return };
        let Some(session) = self.repos.session(repo) else { return };
        let rows = self.home.branches(repo).unwrap_or_default();
        let mut ask = DeclineAsk {
            repo,
            id,
            title: pr.title.clone(),
            theirs: (!pr.author_is_me).then(|| pr.author.clone()),
            plan: at_hand(pr, &rows, session.git.is_some()),
            read: None,
            ticked: None,
            picked: Picks::default(),
            high: 0.,
            acts: Vec::new(),
            why: self.why_of(&session.repo, id, cx),
        };
        ask.acts = ask.acts();
        ask.high = ask.high(session.forge.kind());
        self.running.decline.open(ask);
        crate::frames::notify(cx);
        let bases = self.bases_of(&session.repo);
        let read = cx
            .background_executor()
            .off(move || decline::plan(session.git.as_ref(), session.forge.as_ref(), id, &bases));
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                let asks = |ask: &&mut DeclineAsk| (ask.repo, ask.id) == (repo, id) && ask.read.is_none();
                let Some(ask) = this.running.decline.as_mut().filter(asks) else { return };
                ask.read = Some(match read {
                    Ok(plan) => {
                        ask.plan = plan;
                        Ok(())
                    }
                    Err(e) => Err(format!("{e:#}")),
                });
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    fn why_of(&mut self, repo: &RepoRef, id: u64, cx: &mut Context<Self>) -> Entity<TextField> {
        if let Some(why) = self.running.whys.iter().find(|why| why.id == id && why.repo.same(repo)) {
            return why.field.clone();
        }
        // As many at least as at most: it grows under nobody's hands.
        let field = cx.new(|cx| TextField::new("", cx).at_least(2).at_most(2));
        cx.subscribe(&field, |this, _, ev, cx| {
            if let InputEvent::Cancel = ev {
                this.close_decline(cx);
            }
        })
        .detach();
        self.running.whys.push(Why { repo: repo.clone(), id, field: field.clone() });
        field
    }

    /// The open pull request `id` as the page has it, the list in view or In flight.
    fn pr_shown(&self, repo: usize, id: u64) -> Option<&PullRequest> {
        let on_page = match self.reading.detail() {
            Some(super::Load::Ready(c)) if self.reading.detail_repo() == Some(repo) => c.pr.as_ref(),
            _ => None,
        };
        let listed = [self.home.shown(), self.home.rows()].into_iter().filter_map(super::Load::ready);
        let listed = listed.flat_map(|rows| super::list::infos_of(rows, repo)).filter_map(|i| i.pr.as_ref());
        on_page.into_iter().chain(listed).find(|p| p.id == id && p.state == PrState::Open)
    }

    pub(super) fn close_decline(&mut self, cx: &mut Context<Self>) {
        self.running.decline.shut();
        crate::frames::notify(cx);
    }

    fn decline_asked(&mut self, cx: &mut Context<Self>) {
        let ready = |ask: &DeclineAsk| ask.read.is_some() && ask.behind().is_none();
        if !self.running.decline.as_ref().is_some_and(ready) {
            return;
        }
        let Some(ask) = self.running.decline.shut() else { return };
        let plan = ask.plan.clone().because(&ask.why.read(cx).text(cx));
        let (repo, picks) = (ask.repo, ask.picks());
        self.decline_pr(repo, plan, picks, cx);
    }

    /// Brings the one that lacks the newest commits up to date, by its own plan, and then asks again.
    fn first_asked(&mut self, cx: &mut Context<Self>) {
        if !self.running.decline.as_ref().is_some_and(|ask| ask.behind().is_some()) {
            return;
        }
        let Some(ask) = self.running.decline.shut() else { return };
        let Some(Behind { first, branch, .. }) = ask.behind() else { return };
        let (repo, id) = (ask.repo, ask.id);
        match first {
            First::Restack => self.stack_op(repo, StackOp::Update(branch), cx),
            First::Push => self.submit_local(repo, (branch, None), false, cx),
            First::Pull => self.stack_op(repo, StackOp::Pull { branch, take: None }, cx),
            First::Unread => self.ask_decline(repo, id, cx),
            First::CheckOut | First::Fetch => {}
        }
        if let Some(card) = self.cards.flow_card.as_mut().filter(|card| card.planning()) {
            card.then_decline = Some(id);
        }
        crate::frames::notify(cx);
    }

    /// Declines what `plan` is of. Where its page is in front, the one that stood on it comes in its place, if that is
    /// still open.
    pub(super) fn decline_pr(
        &mut self,
        repo: usize,
        plan: Plan,
        picks: impl Into<Picks>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.repos.session(repo) else { return };
        let (id, picks) = (plan.pr, picks.into());
        let key = DetailKey::Pr { repo, id };
        let closes: Vec<u64> = plan.declines(picks).iter().map(|one| one.pr).collect();
        let closed = {
            let closes = closes.clone();
            move |k: &DetailKey| closes.iter().any(|id| *k == DetailKey::Pr { repo, id: *id })
        };
        let in_front = self.reading.detail_key.as_ref() == Some(&key);
        let was_open = in_front || self.tabs.iter().any(|t| t.key == key);
        let rows = self.home.branches(repo).unwrap_or_default();
        let next = decline::next(&rows, &plan.branch).or(plan.ids().first().copied());
        let next = next.filter(|id| in_front && !closes.contains(id)).map(|id| DetailKey::Pr { repo, id });
        let was_next = next.as_ref().is_some_and(|next| self.tabs.iter().any(|t| t.key == *next));
        let moves = picks.moves && !picks.whole;
        let goes: Vec<_> = plan.goes.iter().filter(|_| moves).map(|g| g.deed.clone()).collect();

        let mut guesses: Vec<u64> =
            closes.iter().map(|pr| self.guess(repo, Guess::Declined { pr: *pr })).collect();
        guesses.extend(goes.iter().map(|d| {
            self.guess(repo, Guess::Goes { pr: d.pr, onto: plan.onto.clone(), was: d.onto.clone() })
        }));
        let what = if picks.whole { format!("the stack of #{id}") } else { format!("#{id}") };
        let others =
            plan.declines(picks).into_iter().filter(|one| one.pr != id).map(|one| one.branch.clone());
        let also = goes.iter().map(|d| d.branch.clone()).chain(others);
        let spec = OpSpec {
            kind: OpKind::Act,
            guesses: guesses.clone(),
            also: also.collect(),
            ..OpSpec::on_pr(repo, id, "decline", format!("declining {what}"))
        };
        let stands = self.still_stands(&spec);
        if let Some(next) = next.clone() {
            self.go_in_place(next, cx);
        }
        self.close_tabs_where(&closed, cx);

        let bases = self.bases_of(&session.repo);
        let of = session.repo.clone();
        self.run_op_judged(
            spec,
            move || {
                stands()?;
                let forge = session.forge.as_ref();
                match session.git() {
                    Ok(git) => undo::recorded(git, format!("decline {what}"), |git| {
                        decline::run(Some(git), forge, &plan, picks, &bases)
                    }),
                    Err(_) => decline::run(None, forge, &plan, picks, &bases),
                }
            },
            Report::outcome,
            move |this, result, cx| {
                let went = matches!(&result, Ok(report) if !report.is_partial());
                for guess in guesses {
                    match went {
                        true => this.cards.guesses.confirm(guess, std::time::Instant::now()),
                        false => this.take_back(guess),
                    }
                }
                let moved = |k: &DetailKey| goes.iter().any(|d| *k == DetailKey::Pr { repo, id: d.pr });
                this.reading.drop_kept(moved);
                for tab in this.tabs.iter_mut().filter(|t| moved(&t.key)) {
                    tab.stale = true;
                }
                // Back to where it was pressed, unless the person went on meanwhile.
                let still = match &next {
                    Some(next) => this.reading.detail_key.as_ref() == Some(next),
                    None => this.reading.detail_key.is_none(),
                };
                match result {
                    Ok(report) if went => {
                        this.running.whys.retain(|why| why.id != id || !why.repo.same(&of));
                        this.said_done(repo, report.told(), None, cx);
                        this.close_tabs_where(&closed, cx);
                    }
                    ended => {
                        if was_open && (still || !in_front) {
                            if let Some(next) = next.as_ref().filter(|_| !was_next) {
                                this.close_tabs_where(|k| k == next, cx);
                            }
                            this.open_pr(repo, id, cx);
                        }
                        match ended {
                            Ok(report) => this.fail(report.told()),
                            Err(e) => {
                                this.fail_with("decline", &e);
                                if e.is::<Changed>() {
                                    this.ask_decline(repo, id, cx);
                                }
                            }
                        }
                    }
                }
                this.after_write(repo, true, cx);
                // It was read as it stood before.
                if this.reading.detail_key.as_ref().is_some_and(moved) {
                    this.reload_detail(cx);
                }
                crate::frames::notify(cx);
            },
            cx,
        );
    }

    pub(super) fn decline_modal(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Modal> {
        let ask = self.running.decline.drawn()?;
        let host = self.repos.get(ask.repo)?.session.forge.kind();
        let (picks, reading) = (ask.picks(), ask.read.is_none());
        let others = ask.others();
        let after = |picks| ask.after(host, picks);
        let unread = others.iter().map(|picks| div().child(after(*picks)));
        let choice = ask.plan.reach().filter(|_| !matches!(ask.read, Some(Err(_)))).map(|labels| {
            let ways = [("decline-one", false), ("decline-stack", true)].into_iter().zip(labels);
            let ways = ways.map(|((id, whole), label)| {
                button(id, label).small().selected(whole == picks.whole).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        if let Some(ask) = this.running.decline.as_mut() {
                            ask.picked.whole = whole;
                        }
                        crate::frames::notify(cx);
                    },
                ))
            });
            div().flex().child(segments(t, ways.collect()))
        });
        let column = || div().flex().flex_col().gap_3();
        // The pull requests of a stack are a list, and what becomes of one is a paragraph.
        let lines = |picks: Picks| if picks.whole { column().gap_1() } else { column() };
        let says = lines(picks)
            .children(ask.says(picks).into_iter().map(|line| div().child(crate::select::read(line))));
        let unsaid = others
            .iter()
            .map(|picks| lines(*picks).children(ask.says(*picks).into_iter().map(|line| div().child(line))));
        let ticks = ask.ticks(picks).into_iter().map(|(tick, says, on, can)| -> AnyElement {
            let (id, seen) = match tick {
                Tick::Also => ("decline-tick", "decline-also"),
                Tick::Deletes => ("decline-off-tick", "decline-off-origin"),
            };
            let el = match can {
                false => tick_at_rest(t, says).into_any_element(),
                true => labeled_checkbox(t, id, on, says)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(ask) = this.running.decline.as_mut() {
                            ask.press(tick);
                        }
                        crate::frames::notify(cx);
                    }))
                    .into_any_element(),
            };
            div().debug_selector(|| seen.into()).child(el).into_any_element()
        });
        let ticks = column().children(ticks);
        let unticked = others.iter().map(|picks| {
            column().children(ask.ticks(*picks).into_iter().map(|(_, says, ..)| tick_at_rest(t, says)))
        });
        let act = ask.act(picks);
        let room = [&ask.acts[..], &ask.acts()].concat();
        let act = act.map(|label| {
            let act = |id| button(id, label).small().primary().room_for(room);
            match ask.behind() {
                Some(_) => act("decline-first")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.first_asked(cx))),
                None => act("decline-go")
                    .tone(Tone::Danger)
                    .pressed(reading)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.decline_asked(cx))),
            }
        });
        let title = match picks.whole {
            true => format!("Decline the stack of #{}?", ask.id),
            false => format!("Decline #{}?", ask.id),
        };
        let card = dialog("decline", DialogWidth::Narrow)
            .high(ask.high)
            .title(title)
            .about(ask.title.clone())
            .child(steady(div().child(crate::select::read(after(picks))), unread).items_start())
            .children(choice)
            .child(steady(says, unsaid).items_start())
            .child(steady(ticks, unticked).items_end())
            .child(crate::settings::widgets::field("Why (optional)", &ask.why).draw(t))
            .action(
                button("decline-cancel", "Cancel")
                    .small()
                    .outlined()
                    .answers()
                    .shortcut("back")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_decline(cx))),
            )
            .actions(act)
            .draw(t);
        Some(
            modal(t, card, crate::layer::INTERRUPT)
                .stands()
                .shuts(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| this.close_decline(cx))),
        )
    }
}

/// A tick that cannot be pressed, or is not seen.
fn tick_at_rest(t: &Theme, says: String) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .typeset(t, Role::SmallMuted)
        .child(checkbox(t, false).opacity(0.5))
        .child(div().min_w_0().child(says))
}

#[cfg(test)]
mod tests {
    use crate::app::{
        DetailKey, Load, Main, MenuFor,
        detail::read::follows_writes::{lists, page_up},
        guess::Guess,
        keyboard::tests::as_the_window,
        list::Row,
    };
    use murdock_core::{
        forge::{
            Declined, Forge as _, PrState, ProviderKind,
            fake::{FakeForge, opens},
        },
        stack::{BranchInfo, of_pull_request},
    };
    use std::sync::Arc;

    /// Every Decline of the window goes through the menus. Each asks, and only the card's own button declines.
    #[test]
    fn decline_asks_first() {
        as_the_window(|cx| {
            let (main, cx, fake, id, _dir) = page_up(cx);
            cx.update(|_, cx| {
                cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default())))
            });
            let press = |cx: &mut gpui::VisualTestContext| {
                main.update_in(cx, |m, window, cx| {
                    m.settings = None;
                    let items = m.menu_items(MenuFor::Change);
                    let item = items.into_iter().find(|(says, _)| says == "Decline…");
                    m.run_menu(item.expect("Decline is in the menu").1, window, cx);
                });
                cx.run_until_parked();
                assert!(main.read_with(cx, |m, _| m.running.decline.is_some()), "it asks");
            };
            for no in ["escape", "enter"] {
                press(cx);
                cx.simulate_keystrokes(no);
                cx.run_until_parked();
                assert!(main.read_with(cx, |m, _| m.running.decline.is_none()), "{no} closes it");
                assert_eq!(fake.calls("decline"), 0, "{no} declines nothing");
            }
            press(cx);
            let at = cx.debug_bounds("button decline-go").expect("the card's button").center();
            cx.simulate_click(at, gpui::Modifiers::default());
            cx.run_until_parked();
            assert_eq!(fake.declined(), [id]);
            assert!(main.read_with(cx, |m, _| m.running.decline.is_none()));

            // One that only the list in view has: Open asks the host for its own rows.
            let other = fake.open_as("bo", "other", "main");
            main.update(cx, |m, cx| {
                let info = Box::new(of_pull_request(&fake.get_pr(other).unwrap(), "main"));
                m.home.list_filter.drawn = Some(Load::Ready(vec![Row::Branch { repo: 0, info }].into()));
                m.ask_decline(0, other, cx);
                assert!(m.running.decline.is_some(), "it asks there too");
            });
        });
    }

    #[test]
    fn it_says_whether_the_host_opens_it_again() {
        assert!(ProviderKind::Bitbucket.after_decline(false, false).contains("cannot reopen"));
        for host in [ProviderKind::GitHub, ProviderKind::GitLab] {
            assert!(host.after_decline(true, true).contains("can be reopened"));
        }
    }

    fn git(at: &std::path::Path, args: &[&str]) {
        crate::app::line_written_on::git(at, args, "");
    }

    /// `two` on `feat` on main, here and on an origin.
    fn pushed(at: &std::path::Path) {
        use murdock_core::{
            git::{Git, journal::Recording},
            stack::track,
        };
        let commit = |says: &str| git(at, &["commit", "-q", "--allow-empty", "-m", says]);
        git(at, &["config", "user.name", "t"]);
        git(at, &["config", "user.email", "t@example.com"]);
        commit("first");
        let bare = at.join("origin.git");
        git(at, &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
        git(at, &["remote", "add", "origin", bare.to_str().unwrap()]);
        for (branch, under) in [("feat", "main"), ("two", "feat")] {
            git(at, &["checkout", "-q", "-b", branch]);
            commit(branch);
            track(&Recording::unkept(Git::open(at).unwrap()), branch, under).unwrap();
        }
        git(at, &["push", "-q", "-u", "origin", "main", "feat", "two"]);
    }

    /// Two open pull requests of mine, `two` on `one`, on their rows and with the page of `one` in front.
    fn stack_up(
        cx: &mut gpui::TestAppContext,
        theirs: bool,
    ) -> (gpui::Entity<Main>, &mut gpui::VisualTestContext, Arc<FakeForge>, [u64; 2], tempfile::TempDir) {
        let (main, cx, fake, id, dir) = page_up(cx);
        pushed(dir.path());
        let two = match theirs {
            true => fake.open_as("Astrid", "two", "feat"),
            false => fake.create_pr(&opens("two", "feat")).unwrap().id,
        };
        fake.set_draft("feat", false);
        main.update(cx, |m, cx| {
            let rows: Vec<BranchInfo> = [id, two]
                .map(|id| BranchInfo {
                    stacked: id == two,
                    ..of_pull_request(&fake.get_pr(id).unwrap(), "main")
                })
                .into();
            lists(m, rows, None);
            m.tabs
                .push(crate::app::tabs::Tab::new(DetailKey::Pr { repo: 0, id }, crate::app::Pane::Overview));
            m.active = Some(0);
            crate::frames::notify(cx);
        });
        (main, cx, fake, [id, two], dir)
    }

    fn press(cx: &mut gpui::VisualTestContext, id: &'static str) {
        let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id} is there")).center();
        cx.simulate_click(at, gpui::Modifiers::default());
    }

    fn goes(fake: &FakeForge, id: u64) -> (PrState, String) {
        let pr = fake.get_pr(id).unwrap();
        (pr.state, pr.destination_branch)
    }

    /// The page of what stood on it comes at once, with where it goes, and nothing is under it in its stack.
    #[test]
    fn what_stood_on_it_comes_in_its_place() {
        as_the_window(|cx| {
            for refused in [None, Some("update_pr_destination"), Some("decline")] {
                let (main, cx, fake, [one, two], _dir) = stack_up(cx, false);
                if let Some(call) = refused {
                    fake.refuse_next(call, 1, "422 not that one");
                }
                main.update(cx, |m, cx| m.ask_decline(0, one, cx));
                cx.run_until_parked();
                main.update(cx, |m, cx| {
                    m.decline_asked(cx);
                    // Nothing has reached the host yet.
                    assert_eq!(fake.calls("update_pr_destination") + fake.calls("decline"), 0);
                    assert_eq!(m.reading.detail_key, Some(DetailKey::Pr { repo: 0, id: two }));
                    assert!(!m.tabs.iter().any(|t| t.key == DetailKey::Pr { repo: 0, id: one }));
                    let line = m.home.stack_chain_at(0, "two");
                    let line: Vec<_> =
                        line.iter().map(|i| (i.branch.as_str(), i.parent.as_deref())).collect();
                    assert_eq!(line, [("two", Some("main"))]);
                });
                cx.run_until_parked();
                let front = main.read_with(cx, |m, _| m.reading.detail_key.clone());
                match refused {
                    None => {
                        assert_eq!(goes(&fake, one).0, PrState::Declined);
                        assert_eq!(goes(&fake, two), (PrState::Open, "main".into()));
                        assert_eq!(front, Some(DetailKey::Pr { repo: 0, id: two }));
                    }
                    Some(call) => {
                        assert_eq!(goes(&fake, one).0, PrState::Open, "{call}");
                        let onto = if call == "decline" { "main" } else { "feat" };
                        assert_eq!(goes(&fake, two), (PrState::Open, onto.into()), "{call}");
                        assert_eq!(
                            front,
                            Some(DetailKey::Pr { repo: 0, id: one }),
                            "back where it was pressed"
                        );
                        assert!(main.read_with(cx, |m, _| m.history.activity.last().unwrap().failed));
                    }
                }
            }
        });
    }

    /// What a page held says of where it goes is put back too: no read of the list does that.
    #[gpui::test]
    fn a_page_says_where_it_goes_and_takes_it_back(cx: &mut gpui::TestAppContext) {
        let (main, cx, _fake, id, _dir) = page_up(cx);
        main.update(cx, |m, _| {
            let onto = |m: &Main| {
                m.reading.detail().and_then(Load::ready).unwrap().pr.clone().unwrap().destination_branch
            };
            let was = onto(m);
            let goes = Guess::Goes { pr: id, onto: "release".into(), was: was.clone() };
            let guess = m.guess(0, goes);
            assert_eq!(onto(m), "release");
            m.take_back(guess);
            assert_eq!(onto(m), was);
        });
    }

    /// A teammate's goes only where the person ticks it. What stands on it is shown either way.
    #[test]
    fn a_teammates_stays_unless_it_is_ticked() {
        as_the_window(|cx| {
            for ticks in [false, true] {
                let (main, cx, fake, [one, two], _dir) = stack_up(cx, true);
                main.update(cx, |m, cx| m.ask_decline(0, one, cx));
                cx.run_until_parked();
                main.read_with(cx, |m, _| {
                    let ask = m.running.decline.as_ref().unwrap();
                    assert!(!ask.picks().moves);
                    assert!(ask.plan.says(true)[0].starts_with(&format!("Astrid's #{two} ")));
                });
                if ticks {
                    press(cx, "decline-also");
                    cx.run_until_parked();
                }
                press(cx, "button decline-go");
                cx.run_until_parked();
                let onto = if ticks { "main" } else { "feat" };
                assert_eq!(goes(&fake, two), (PrState::Open, onto.into()));
                assert_eq!(goes(&fake, one).0, PrState::Declined);
                let front = main.read_with(cx, |m, _| m.reading.detail_key.clone());
                assert_eq!(front, Some(DetailKey::Pr { repo: 0, id: two }));
            }
        });
    }

    /// What is read after the card opened moves none of its buttons, however it ends.
    #[test]
    fn what_is_read_moves_no_button() {
        as_the_window(|cx| {
            for (theirs, of) in [(false, 0), (true, 0), (false, 1)] {
                let (main, cx, _fake, ids, _dir) = stack_up(cx, theirs);
                main.update(cx, |m, cx| m.ask_decline(0, ids[of], cx));
                cx.run_until_parked();
                let mut still =
                    crate::app::keyboard::tests::Still::of(&["button decline-go", "button decline-cancel"]);
                let shown =
                    |cx: &mut gpui::VisualTestContext, plan: murdock_core::stack::decline::Plan, read| {
                        main.update(cx, |m, cx| {
                            let ask = m.running.decline.as_mut().unwrap();
                            (ask.plan, ask.read) = (plan, read);
                            crate::frames::notify(cx);
                        });
                        cx.run_until_parked();
                    };
                let (rows, plan) = main.read_with(cx, |m, _| {
                    let rows = m.home.branches(0).unwrap();
                    let rows = super::at_hand(m.pr_shown(0, ids[of]).unwrap(), &rows, true);
                    (rows, m.running.decline.as_ref().unwrap().plan.clone())
                });
                shown(cx, rows.clone(), None);
                still.holds(cx, "by the rows");
                shown(cx, plan, Some(Ok(())));
                still.holds(cx, "as it was read");
                shown(cx, rows, Some(Err("the host said nothing for a long while. ".repeat(20))));
                still.holds(cx, "where it could not be read");
            }
        });
    }

    /// The choice and the ticks move nothing in the card, and what is picked is what is done.
    #[test]
    fn a_whole_stack_and_its_branches() {
        as_the_window(|cx| {
            for theirs in [false, true] {
                let (main, cx, fake, [one, two], dir) = stack_up(cx, theirs);
                main.update(cx, |m, cx| m.ask_decline(0, one, cx));
                cx.run_until_parked();
                let places = |cx: &mut gpui::VisualTestContext| {
                    ["button decline-one", "button decline-stack", "decline-off-origin", "button decline-go"]
                        .map(|id| cx.debug_bounds(id).unwrap_or_else(|| panic!("{id} is there")))
                };
                let at = places(cx);
                let picks = |cx: &mut gpui::VisualTestContext| {
                    main.read_with(cx, |m, _| m.running.decline.as_ref().unwrap().picks())
                };
                assert!(!picks(cx).whole && !picks(cx).deletes, "off until somebody picks it");
                press(cx, "button decline-stack");
                cx.run_until_parked();
                assert_eq!(places(cx), at);
                if theirs {
                    assert!(!picks(cx).theirs);
                    press(cx, "decline-also");
                    cx.run_until_parked();
                    assert_eq!(places(cx), at);
                }
                press(cx, "decline-off-origin");
                cx.run_until_parked();
                assert_eq!(places(cx), at);
                press(cx, "button decline-go");
                cx.run_until_parked();
                assert_eq!([goes(&fake, one).0, goes(&fake, two).0], [PrState::Declined; 2]);
                assert_eq!(fake.calls("update_pr_destination"), 0);
                let left = crate::app::line_written_on::git(
                    &dir.path().join("origin.git"),
                    &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
                    "",
                );
                let left: Vec<&str> = left.lines().collect();
                assert_eq!(left, if theirs { vec!["main", "two"] } else { vec!["main"] });
                assert_eq!(
                    main.read_with(cx, |m, _| m.reading.detail_key.clone()),
                    None,
                    "nothing is left to open"
                );
            }
        });
    }

    /// It is typed on the card, is kept for as long as nothing was declined, and moves nothing.
    #[test]
    fn why_is_kept_until_it_is_declined() {
        as_the_window(|cx| {
            let (main, cx, fake, [one, two], _dir) = stack_up(cx, false);
            let words = |cx: &mut gpui::VisualTestContext| {
                main.read_with(cx, |m, cx| m.running.decline.as_ref().unwrap().why.read(cx).text(cx))
            };
            let go = |cx: &mut gpui::VisualTestContext| cx.debug_bounds("button decline-go").unwrap();
            main.update(cx, |m, cx| m.ask_decline(0, one, cx));
            cx.run_until_parked();
            let at = go(cx);
            main.update(cx, |m, cx| {
                let why = m.running.decline.as_ref().unwrap().why.clone();
                why.update(cx, |f, cx| f.set_text("Not now.\nLater.\nOr never.", cx));
            });
            cx.run_until_parked();
            assert_eq!(go(cx), at, "it takes its room from the start");
            press(cx, "field ");
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(main.read_with(cx, |m, _| m.running.decline.is_none()), "Escape in it is Cancel too");
            fake.refuse_next("decline", 1, "422 not that one");
            for _ in 0..2 {
                main.update(cx, |m, cx| m.ask_decline(0, one, cx));
                cx.run_until_parked();
                assert_eq!(words(cx), "Not now.\nLater.\nOr never.");
                assert_eq!(goes(&fake, one).0, PrState::Open);
                press(cx, "button decline-go");
                cx.run_until_parked();
            }
            assert_eq!(goes(&fake, one).0, PrState::Declined);
            let has = fake.get_pr(one).unwrap().declined.and_then(|d| d.why);
            let said = fake.comments_of(one).into_iter().map(|c| c.body);
            assert!(said.chain(has).any(|s| s.starts_with("Not now.\nLater.\nOr never.")));
            main.update(cx, |m, cx| m.ask_decline(0, two, cx));
            assert_eq!(words(cx), "", "of another one");
        });
    }

    #[test]
    fn the_page_of_a_declined_one_says_why() {
        as_the_window(|cx| {
            let (main, cx, fake, [one, _], _dir) = stack_up(cx, false);
            assert!(cx.debug_bounds("declined-why").is_none());
            let mut pr = fake.get_pr(one).unwrap();
            pr.state = PrState::Declined;
            pr.declined = Some(Declined { by: Some("bo".into()), why: Some("Not now".into()) });
            main.update(cx, |m, cx| {
                let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!("the page is read") };
                c.pr = Some(pr);
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("declined-why").is_some());
        });
    }

    /// Picked before the host was read, and by then there is no stack: only the one is asked about.
    #[test]
    fn a_stack_that_is_none_by_now_is_only_the_one() {
        as_the_window(|cx| {
            let (main, cx, fake, [one, _], _dir) = stack_up(cx, false);
            main.update(cx, |m, cx| {
                m.ask_decline(0, one, cx);
                let ask = m.running.decline.as_mut().unwrap();
                ask.picked.whole = true;
                assert!(ask.picks().whole);
            });
            fake.set_state("two", PrState::Merged);
            cx.run_until_parked();
            main.read_with(cx, |m, _| {
                let ask = m.running.decline.as_ref().unwrap();
                assert!(ask.plan.reach().is_none() && !ask.picks().whole);
                assert_eq!(ask.act(ask.picks()), Some(format!("Decline #{one}")));
            });
        });
    }

    /// With nothing on it, its page closes and the list is there, as always.
    #[test]
    fn with_nothing_on_it_the_list_comes() {
        as_the_window(|cx| {
            let (main, cx, fake, [one, two], _dir) = stack_up(cx, false);
            main.update(cx, |m, cx| {
                m.go_in_place(DetailKey::Pr { repo: 0, id: two }, cx);
                m.ask_decline(0, two, cx);
            });
            cx.run_until_parked();
            main.read_with(cx, |m, _| assert!(m.running.decline.as_ref().unwrap().plan.goes.is_empty()));
            press(cx, "button decline-go");
            cx.run_until_parked();
            assert_eq!((goes(&fake, one).0, goes(&fake, two).0), (PrState::Open, PrState::Declined));
            assert_eq!(main.read_with(cx, |m, _| m.reading.detail_key.clone()), None);
        });
    }

    /// One that lacks the newest commits gets a Restack in the place of the Decline, and the question is there again
    /// once that is done. Put away, the restack asks nothing.
    #[test]
    fn a_restack_comes_first_and_the_question_comes_back() {
        as_the_window(|cx| {
            let (main, cx, fake, [one, two], dir) = stack_up(cx, false);
            let at = dir.path();
            git(at, &["checkout", "-q", "feat"]);
            git(at, &["commit", "-q", "--allow-empty", "-m", "better"]);
            git(at, &["push", "-q", "origin", "feat"]);

            main.update(cx, |m, cx| m.ask_decline(0, one, cx));
            cx.run_until_parked();
            assert!(cx.debug_bounds("button decline-go").is_none(), "nothing to decline with yet");
            press(cx, "button decline-first");
            cx.run_until_parked();
            main.update(cx, |m, cx| {
                assert!(m.running.decline.is_none());
                assert_eq!(m.cards.flow_card.as_ref().unwrap().then_decline, Some(one));
                m.run_card(cx);
            });
            cx.run_until_parked();
            main.read_with(cx, |m, _| {
                assert!(m.cards.flow_card.is_none(), "the restack's card made room");
                let ask = m.running.decline.as_ref().expect("it asks again");
                assert_eq!((ask.id, ask.behind()), (one, None));
            });
            assert_eq!(fake.calls("decline"), 0, "nothing was declined yet");
            press(cx, "button decline-go");
            cx.run_until_parked();
            assert_eq!(goes(&fake, one).0, PrState::Declined);
            assert_eq!(goes(&fake, two), (PrState::Open, "main".into()));
        });
    }
}
