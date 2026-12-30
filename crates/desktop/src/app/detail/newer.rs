//! The page's line of what the branch it goes to has got since, and its button. It stands under where the change
//! stands, apart from the notice that floats over the page, which is of this branch's own commits.

use crate::app::{Load, Main, Reading, tabs::DetailKey};
use crate::change::Change;
use crate::select;
use crate::theme::Theme;
use crate::typo::{Role, Typeset};
use crate::ui::{button, spinner_small};
use gpui::prelude::*;
use gpui::{ClickEvent, Context, Div, div, px};
use murdock_core::stack::newer::{self, Newer};

/// As tall as its button, whether that is there or not.
const LINE_H: f32 = 20.;
/// What it takes of the page, with the air over it.
const ROOM: f32 = LINE_H + 8.;

/// The flow of its button (`StackOp::flow`), by which one that runs is known.
const UPDATES: &str = "sync-pr";

/// Whether a page has the line, or the room of one that went.
#[derive(Default)]
pub(in crate::app) struct Shown {
    of: Option<(DetailKey, bool)>,
    tall: std::rc::Rc<std::cell::Cell<f32>>,
}

impl Main {
    fn newer_of(&self, repo: usize, c: &Change) -> Option<Newer> {
        newer::newer(&self.branches_of(repo), &self.row_of_page(repo, c)?)
    }

    /// Before every frame. What is read stays where it is as the line comes or goes: the page scrolls by as much, and
    /// where it is too near its top for that, the room of a line that went stays empty until it is not.
    pub(super) fn newer_follows(&mut self) {
        let key = self.reading.detail_key.clone().filter(|k| matches!(k, DetailKey::Pr { .. }));
        let page = match self.reading.detail() {
            Some(Load::Ready(c)) => Some(c),
            _ => self.early(),
        };
        let Some((key, c)) = key.zip(page) else { return self.reading.newer.of = None };
        let now = self.newer_of(key.repo(), c).is_some();
        let Some((_, was)) = self.reading.newer.of.clone().filter(|(of, _)| *of == key) else {
            self.reading.newer.of = Some((key, now));
            return;
        };
        if was == now {
            return;
        }
        let page = &self.reading.detail_view.overview;
        let (at, tall) = (page.offset(), self.reading.newer.tall.get().max(ROOM));
        if !now && -f32::from(at.y) < tall {
            return;
        }
        page.set_offset(gpui::point(at.x, if now { at.y - px(ROOM) } else { at.y + px(tall) }));
        self.reading.newer.of = Some((key, now));
    }

    pub(super) fn newer_line(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let repo = self.reading.detail_repo()?;
        let line = || div().min_h(px(LINE_H)).debug_selector(|| "newer".into());
        let Some(Newer { onto, says, offers, asks }) = self.newer_of(repo, c) else {
            let held = self.reading.newer.of.as_ref()?;
            return (held.1 && Some(&held.0) == self.reading.detail_key.as_ref())
                .then(|| line().h(px(self.reading.newer.tall.get().max(ROOM) - 8.)));
        };
        let info = self.row_of_page(repo, c)?;
        let id = info.pr.as_ref()?.id;
        let (how, branch) = (self.sync_how(repo), info.branch.clone());
        let tip = newer::tip(how, (&branch, &onto), info.facts.rewrites);
        let runs = self.ops.any_of(|s| s.repo == repo && s.flow == UPDATES && s.target == branch);
        let again = self.repos.get(repo).is_some_and(|r| r.read.reading == Reading::OutdatedByWrite);
        let busy = again || self.own_work(repo, id, &branch);
        let asks = asks.map(|q| {
            let (branch, tip) = (q.branch.clone(), newer::asks_first(&q));
            let press = cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.submit_local(repo, (branch.clone(), None), false, cx)
            });
            button("choose", newer::CHOOSE).small().outlined().pressed(busy).tooltip(tip).on_click(press)
        });
        let press = offers.then(|| {
            button("sync", newer::preview(how))
                .small()
                .outlined()
                .room_for([newer::preview(how)])
                .pressed(busy)
                .tooltip(tip)
                .on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.sync_pr(repo, branch.clone(), cx)),
                )
        });
        let spins = div().w(px(LINE_H)).h(px(LINE_H)).flex().flex_none().items_center().justify_center();
        let tall = self.reading.newer.tall.clone();
        let measure = gpui::canvas(move |b, _, _| tall.set(f32::from(b.size.height) + 8.), |_, _, _, _| {});
        let words =
            div().min_w_0().typeset(t, Role::Body).line_height(px(LINE_H)).child(select::read(says).beside());
        Some(
            line()
                .relative()
                .flex()
                .items_center()
                .gap_x_3()
                .child(measure.absolute().inset_0())
                .child(words)
                .children(press)
                .children(asks)
                .child(spins.children(runs.then(|| spinner_small(t.text_muted)))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Read;
    use crate::app::detail::read::follows_writes::{lists, page_up};
    use gpui::{Bounds, Pixels, TestAppContext, VisualTestContext};
    use murdock_core::config::SyncHow;
    use murdock_core::forge::{PullRequest, fake::FakeForge};
    use murdock_core::stack::{BranchInfo, Facts, of_pull_request, restate};

    const LONG: &str = "release/2026/q4/enterprise/billing-v2";

    /// The row of `feat`, whose base got `new` commits, 0 for none.
    fn row(fake: &FakeForge, onto: &str, new: Option<usize>, change: impl Fn(&mut Facts)) -> BranchInfo {
        let mine = PullRequest { author_is_me: true, destination_branch: onto.into(), ..fake.pr("feat") };
        let mut row = of_pull_request(&mine, "main");
        let late = new != Some(0);
        row.facts = Facts {
            local: true,
            on_origin: true,
            outdated: late,
            behind: late,
            base_new: new.filter(|n| *n > 0),
            ..Facts::default()
        };
        change(&mut row.facts);
        restate(&mut row);
        row
    }

    fn shows(main: &gpui::Entity<Main>, cx: &mut VisualTestContext, row: &BranchInfo) {
        main.update(cx, |m, cx| {
            m.settings = None;
            lists(m, vec![row.clone()], row.pr.clone());
            m.reading.description_whole = true;
            if let Some(Load::Ready(c)) = m.reading.detail_mut() {
                c.description = "It is said at length.\n\n".repeat(60).into();
            }
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
    }

    fn at(cx: &mut VisualTestContext, what: &'static str) -> Option<Bounds<Pixels>> {
        cx.debug_bounds(what)
    }

    fn says(main: &gpui::Entity<Main>, cx: &mut VisualTestContext) -> Option<(String, bool)> {
        main.read_with(cx, |m, _| {
            let Some(Load::Ready(c)) = m.reading.detail() else { panic!("the page is up") };
            m.newer_of(0, c).map(|n| (n.says, n.offers))
        })
    }

    /// Push or Force push stands in the header and nothing beside it is of the base, which has its line under the title.
    #[gpui::test]
    fn the_base_has_its_own_line_whatever_waits_for_a_push(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        fake.set_draft("feat", false);
        for rewrites in [false, true] {
            let row = row(&fake, "main", Some(3), |f| {
                (f.unpushed, f.rewrites, f.ahead) = (true, rewrites, 1);
            });
            shows(&main, cx, &row);
            assert_eq!(says(&main, cx), Some(("main has 3 new commits".into(), true)));
            let (push, sync) = (at(cx, "button push").unwrap(), at(cx, "button sync").unwrap());
            let (title, text) = (at(cx, "page-title").unwrap(), at(cx, "described-0").unwrap());
            assert!(push.bottom() <= title.top() && title.bottom() < sync.top(), "{push:?} {sync:?}");
            assert!(sync.bottom() < text.top());
        }
    }

    #[gpui::test]
    fn the_button_keeps_its_place_and_size_by_a_long_name(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        let mut wide = None;
        for (onto, new, said) in [
            ("main", Some(1), "main has 1 new commit"),
            ("main", Some(50), "main has 50 new commits"),
            ("main", None, "main has new commits"),
            (LONG, Some(3), "release/…/billing-v2 has 3 new commits"),
            (LONG, None, "release/…/billing-v2 has new commits"),
        ] {
            for w in [1600., 700., 420.] {
                cx.simulate_resize(gpui::size(px(w), px(900.)));
                shows(&main, cx, &row(&fake, onto, new, |_| {}));
                assert_eq!(says(&main, cx), Some((said.into(), true)));
                let (line, button) = (at(cx, "newer").unwrap(), at(cx, "button sync").unwrap());
                assert!(button.right() <= line.right() && button.right() <= px(w), "{onto} {w}: {button:?}");
                assert_eq!(*wide.get_or_insert(button.size), button.size, "{onto} {w}");
            }
        }
    }

    /// While it runs, and while the rows are read again after it, all of the page stays where it is and no second press
    /// is taken.
    #[gpui::test]
    fn nothing_moves_while_it_works(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        shows(&main, cx, &row(&fake, "main", Some(3), |_| {}));
        let all = ["page-title", "newer", "button sync", "described-0"];
        let stood = all.map(|w| at(cx, w));
        assert!(stood.iter().all(Option::is_some), "{stood:?}");
        let press = |cx: &mut VisualTestContext| {
            cx.simulate_click(stood[2].unwrap().center(), gpui::Modifiers::none());
            cx.run_until_parked();
            main.update(cx, |m, _| m.cards.flow_card.take().is_some())
        };
        assert!(press(cx), "a press shows the steps");
        let run = main.update(cx, |m, cx| {
            let spec = crate::app::runner::OpSpec {
                guesses: Vec::new(),
                also: Vec::new(),
                flow: UPDATES,
                target: "feat".into(),
                label: "rebase feat onto main".into(),
                kind: crate::app::runner::OpKind::Act,
                repo: 0,
                branch: Some("feat".into()),
            };
            let run = m.ops.start(spec, std::time::Instant::now());
            crate::frames::notify(cx);
            run.expect("nothing else runs")
        });
        cx.run_until_parked();
        assert_eq!(all.map(|w| at(cx, w)), stood, "it runs");
        assert!(!press(cx));
        main.update(cx, |m, cx| {
            m.ops.finish(run).expect("it ran");
            m.repos[0].read.reading = Reading::OutdatedByWrite;
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        assert_eq!(all.map(|w| at(cx, w)), stood, "the rows are read again");
        assert!(!press(cx));
    }

    #[gpui::test]
    fn the_line_is_there_before_the_page_is_read(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = page_up(cx);
        let row = row(&fake, "main", Some(3), |_| {});
        shows(&main, cx, &row);
        let all = ["newer", "button sync"];
        let read = main.update(cx, |m, cx| {
            let was = m.reading.detail.replace(Read::new()).map(|r| r.state);
            let mut pr = row.pr.clone().unwrap();
            pr.as_of = murdock_core::forge::AsOf::asked();
            let session = m.repos[0].session.clone();
            m.land(&session, [crate::app::guess::Landing::Read(&pr)]);
            lists(m, vec![row.clone()], None);
            crate::frames::notify(cx);
            was
        });
        cx.run_until_parked();
        assert!(at(cx, "known-title").is_some(), "it is being read");
        let early = all.map(|w| at(cx, w));
        assert!(early.iter().all(Option::is_some), "{early:?}");
        let Some(Load::Ready(c)) = read else { panic!("no page") };
        main.update(cx, |m, cx| m.deliver(&DetailKey::Pr { repo: 0, id }, Ok(c), cx));
        cx.run_until_parked();
        assert!(at(cx, "page-title").is_some());
        assert_eq!(all.map(|w| at(cx, w)), early);
    }

    /// The line comes and goes under somebody who reads: their text stays under their eyes.
    #[gpui::test]
    fn what_is_read_stays_put_as_the_line_comes_and_goes(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        cx.simulate_resize(gpui::size(px(1200.), px(300.)));
        for down in [0., 200.] {
            let (none, some) = (row(&fake, "main", Some(0), |_| {}), row(&fake, "main", Some(2), |_| {}));
            main.update(cx, |m, _| m.reading.newer = Shown::default());
            shows(&main, cx, &none);
            main.update(cx, |m, cx| {
                m.reading.detail_view.overview.set_offset(gpui::point(px(0.), px(-down)));
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            let stood = at(cx, "described-0").expect("the text").origin;
            shows(&main, cx, &some);
            assert!(at(cx, "newer").is_some());
            assert_eq!(at(cx, "described-0").unwrap().origin, stood, "{down}: it came");
            shows(&main, cx, &none);
            assert_eq!(at(cx, "described-0").unwrap().origin, stood, "{down}: it went");
        }
        // At the very top its room stays, as there is nothing to scroll by.
        let some = row(&fake, "main", Some(2), |_| {});
        shows(&main, cx, &some);
        main.update(cx, |m, cx| {
            m.reading.detail_view.overview.set_offset(gpui::Point::default());
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        let stood = at(cx, "described-0").unwrap().origin;
        shows(&main, cx, &row(&fake, "main", Some(0), |_| {}));
        assert_eq!(at(cx, "described-0").unwrap().origin, stood);
        assert!(at(cx, "button sync").is_none());
    }

    /// New commits here and on the base are said at once, in two places, and what waits on origin is pulled first.
    #[gpui::test]
    fn both_notices_stand_apart(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = page_up(cx);
        fake.set_draft("feat", false);
        shows(&main, cx, &row(&fake, "main", Some(3), |_| {}));
        let line = at(cx, "newer").unwrap();
        main.update(cx, |m, cx| {
            m.reading.moved_on = Some((DetailKey::Pr { repo: 0, id }, "f00d".into(), false));
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        let refresh = at(cx, "button moved-on-update").expect("Refresh page");
        assert!(at(cx, "button moved-on-later").is_some());
        assert_eq!(at(cx, "newer"), Some(line), "it floats, and moves nothing");
        assert!(refresh.bottom() <= at(cx, "button sync").unwrap().top());

        let row = row(&fake, "main", Some(3), |f| (f.remote_changed, f.behind_origin) = (true, 2));
        shows(&main, cx, &row);
        assert!(at(cx, "button pull").is_some());
        assert_eq!(says(&main, cx), Some(("main has 3 new commits".into(), false)));
        assert!(at(cx, "button sync").is_none(), "Pull comes first");
    }

    /// A question comes before what the base has got, on the same line, and its button opens the push that asks it.
    #[gpui::test]
    fn a_question_of_where_it_goes_stands_on_the_line(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        for unpushed in [false, true] {
            let row = row(&fake, "main", Some(3), |f| {
                (f.unpushed, f.ahead) = (unpushed, usize::from(unpushed));
                f.question = Some(murdock_core::stack::placed::Question {
                    pr: 1,
                    branch: "feat".into(),
                    here: LONG.into(),
                    there: "main".into(),
                    unfetched: false,
                });
            });
            shows(&main, cx, &row);
            let said = "Goes to main on the host, sits on release/…/billing-v2 here";
            assert_eq!(says(&main, cx), Some((said.into(), false)));
            assert!(at(cx, "button sync").is_none());
            let choose = at(cx, "button choose").expect("its button");
            cx.simulate_click(choose.center(), gpui::Modifiers::none());
            cx.run_until_parked();
            let up = main.update(cx, |m, _| m.cards.flow_card.take());
            assert!(up.is_some(), "the push that asks");
        }
    }

    #[gpui::test]
    fn the_button_says_which_way_it_goes(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        shows(&main, cx, &row(&fake, "main", Some(3), |_| {}));
        let rebase = at(cx, "button sync").unwrap().size.width;
        main.update(cx, |m, cx| {
            *m.repos[0].session.sync.lock().unwrap() = SyncHow::Merge;
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        assert!(at(cx, "button sync").unwrap().size.width > rebase, "Preview merge into this branch");
    }
}
