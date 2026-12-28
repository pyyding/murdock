//! Asks before a pull request is declined, as a host may never open it again, and moves what stands on it
//! (`stack::decline`).

use super::guess::Guess;
use super::runner::{OpKind, OpSpec};
use super::{DetailKey, Main, OrGone, undo};
use crate::off::Off;
use crate::{
    theme::Theme,
    ui::{DialogWidth, Modal, Tone, button, dialog, labeled_checkbox, modal},
};
use gpui::{ClickEvent, Context, InteractiveElement as _, ParentElement as _, div};
use murdock_core::flow::Report;
use murdock_core::forge::{PrState, PullRequest};
use murdock_core::stack::decline::{self, Plan};
use murdock_core::stack::deed::Changed;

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
}

impl DeclineAsk {
    fn moves(&self) -> bool {
        !matches!(self.read, Some(Err(_))) && self.ticked.unwrap_or(!self.plan.asks())
    }
}

impl Main {
    pub(super) fn ask_decline(&mut self, repo: usize, id: u64, cx: &mut Context<Self>) {
        let Some(pr) = self.pr_shown(repo, id) else { return };
        let Some(session) = self.repos.session(repo) else { return };
        let rows = self.home.branches(repo).unwrap_or_default();
        let ask = DeclineAsk {
            repo,
            id,
            title: pr.title.clone(),
            theirs: (!pr.author_is_me).then(|| pr.author.clone()),
            plan: Plan::at_hand(pr, rows.iter().filter_map(|i| i.pr.as_ref())),
            read: None,
            ticked: None,
        };
        self.running.decline = Some(ask);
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
        self.running.decline = None;
        crate::frames::notify(cx);
    }

    fn decline_asked(&mut self, cx: &mut Context<Self>) {
        let Some(ask) = self.running.decline.take_if(|ask| ask.read.is_some()) else { return };
        let moves = ask.moves();
        self.decline_pr(ask.repo, ask.plan, moves, cx);
    }

    /// Declines what `plan` is of. Where its page is in front, the one that stood on it comes in its place.
    pub(super) fn decline_pr(&mut self, repo: usize, plan: Plan, moves: bool, cx: &mut Context<Self>) {
        let Some(session) = self.repos.session(repo) else { return };
        let id = plan.pr;
        let key = DetailKey::Pr { repo, id };
        let in_front = self.reading.detail_key.as_ref() == Some(&key);
        let was_open = in_front || self.tabs.iter().any(|t| t.key == key);
        let rows = self.home.branches(repo).unwrap_or_default();
        let next = decline::next(&rows, &plan.branch).or(plan.ids().first().copied());
        let next = next.filter(|_| in_front).map(|id| DetailKey::Pr { repo, id });
        let was_next = next.as_ref().is_some_and(|next| self.tabs.iter().any(|t| t.key == *next));
        let goes: Vec<_> = plan.goes.iter().filter(|_| moves).map(|g| g.deed.clone()).collect();

        let mut guesses = vec![self.guess(repo, Guess::Declined { pr: id })];
        guesses.extend(goes.iter().map(|d| {
            self.guess(repo, Guess::Goes { pr: d.pr, onto: plan.onto.clone(), was: d.onto.clone() })
        }));
        let spec = OpSpec {
            kind: OpKind::Act,
            guesses: guesses.clone(),
            also: goes.iter().map(|d| d.branch.clone()).collect(),
            ..OpSpec::on_pr(repo, id, "decline", format!("declining #{id}"))
        };
        let stands = self.still_stands(&spec);
        if let Some(next) = next.clone() {
            self.go_in_place(next, cx);
        }
        self.close_tabs_where(|k| *k == key, cx);

        let bases = self.bases_of(&session.repo);
        self.run_op_judged(
            spec,
            move || {
                stands()?;
                let forge = session.forge.as_ref();
                match session.git() {
                    Ok(git) => undo::recorded(git, format!("decline #{id}"), |git| {
                        decline::run(Some(git), forge, &plan, moves, &bases)
                    }),
                    Err(_) => decline::run(None, forge, &plan, moves, &bases),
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
                        this.said_done(repo, report.told(), None, cx);
                        this.close_tabs_where(|k| *k == key, cx);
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
        let ask = self.running.decline.as_ref()?;
        let after = self.repos.get(ask.repo)?.session.forge.kind().after_decline();
        let whose = ask.theirs.as_ref().map(|who| format!("{who} opened it. ")).unwrap_or_default();
        let (moves, reading) = (ask.moves(), ask.read.is_none());
        let failed = ask.read.as_ref().and_then(|read| read.as_ref().err());
        let failed =
            failed.map(|e| format!("What stands on it could not be read, so nothing else moves: {e}"));
        let also = ask.plan.also().filter(|_| failed.is_none()).map(|says| {
            labeled_checkbox(t, "decline-also", moves, says).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    if let Some(ask) = this.running.decline.as_mut() {
                        ask.ticked = Some(!moves);
                    }
                    crate::frames::notify(cx);
                },
            ))
        });
        let says = ask.plan.says(moves).into_iter().chain(failed).map(crate::select::read);
        let says = says.map(|line| div().child(line));
        let card = dialog("decline", DialogWidth::Narrow)
            .title(format!("Decline #{}?", ask.id))
            .about(ask.title.clone())
            .child(crate::select::read(format!("{whose}{after}")))
            .children(says)
            .children(also.map(|tick| div().debug_selector(|| "decline-also".into()).child(tick)))
            .action(
                button("decline-cancel", "Cancel")
                    .small()
                    .outlined()
                    .answers()
                    .shortcut("back")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_decline(cx))),
            )
            .action(
                button("decline-go", format!("Decline #{}", ask.id))
                    .small()
                    .primary()
                    .tone(Tone::Danger)
                    .pressed(reading)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.decline_asked(cx))),
            )
            .draw(t);
        Some(
            modal(t, card, crate::layer::INTERRUPT)
                .shuts(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| this.close_decline(cx))),
        )
    }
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
            Forge as _, PrState, ProviderKind,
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
        assert!(ProviderKind::Bitbucket.after_decline().contains("cannot reopen"));
        for host in [ProviderKind::GitHub, ProviderKind::GitLab] {
            assert!(host.after_decline().contains("can be reopened"));
        }
    }

    /// Two open pull requests of mine, `two` on `one`, on their rows and with the page of `one` in front.
    fn stack_up(
        cx: &mut gpui::TestAppContext,
        theirs: bool,
    ) -> (gpui::Entity<Main>, &mut gpui::VisualTestContext, Arc<FakeForge>, [u64; 2], tempfile::TempDir) {
        let (main, cx, fake, id, dir) = page_up(cx);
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
                    assert!(!ask.moves());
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
}
