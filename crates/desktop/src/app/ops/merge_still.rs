//! The law of the window that merges: from its first frame to the press its buttons stand where they stood, whatever is
//! read meanwhile and in whichever order.

use super::super::{Load, stackswitch::tests};
use super::{After, Follows, Main, MergePlan, Ticked, asked_merge_wiring};
use crate::app::{keyboard::tests::Still, state::RulesHeld, tasks::MergeTasks};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use murdock_core::forge::rules::Answer;
use murdock_core::stack::effect::Effect;
use murdock_core::stack::merge::{Stop, Why};

/// What is read after the window opened, each by itself.
#[derive(Debug, Clone, Copy)]
enum Comes {
    Follows,
    Plan,
    Rules,
    Tasks,
}

const ALL: [Comes; 4] = [Comes::Follows, Comes::Plan, Comes::Rules, Comes::Tasks];

fn orders() -> Vec<Vec<Comes>> {
    let mut all = vec![Vec::new()];
    for one in ALL {
        let put = |order: &Vec<Comes>| {
            (0..=order.len()).map(|at| [&order[..at], &[one], &order[at..]].concat()).collect::<Vec<_>>()
        };
        all = all.iter().flat_map(put).collect();
    }
    all
}

/// The answers of one world: how many of `n` land, what the host asks for, and how much follows.
struct World {
    n: u64,
    lands: usize,
    asks: &'static str,
    follows: usize,
}

fn after(world: &World) -> After {
    let goes = |i| Effect::Delete { branch: format!("s{}", i + 1) };
    let moves = |i| Effect::Restack { pr: None, branch: format!("over-{i}"), pushed: true };
    let effects = (0..world.n as usize).map(goes).chain((0..world.follows).map(moves)).collect();
    After { effects, ..After::default() }
}

/// The same with the branches kept: they are said to stay.
fn kept(world: &World) -> After {
    let mut after = after(world);
    after.effects.retain(|e| !matches!(e, Effect::Delete { .. }));
    after.notes.push("They stay here. GitHub deletes them there, as this repository is set to. ".repeat(3));
    after
}

/// And with the worktree of the lowest gone.
fn with_tree(mut after: After) -> After {
    after.effects.push(Effect::RemoveWorktree { branch: "s1".into(), path: "/work/s1".into() });
    after.notes.push("Files git ignores in /work/s1 go with it, and nothing brings them back: target".into());
    after
}

fn plan(world: &World) -> MergePlan {
    let names: Vec<(String, u64)> = (1..=world.n).map(|i| (format!("s{i}"), 100 + i)).collect();
    let lands: Vec<(&str, u64)> = names[..world.lands].iter().map(|(b, id)| (b.as_str(), *id)).collect();
    let why = "the branch needs two approvals, and only one person has approved it. ".repeat(3);
    let stop = names.get(world.lands).map(|(b, _)| Stop { branch: b.clone(), why: Why::Rules(why) });
    let note = Some("main gets a commit for each of them, and no branch is rewritten".to_string());
    MergePlan { stop, note, ..asked_merge_wiring::planned(&lands) }
}

fn comes(main: &Entity<Main>, cx: &mut VisualTestContext, what: Comes, world: &World) {
    let rules = {
        let fake = murdock_core::forge::fake::FakeForge::new(murdock_core::forge::ProviderKind::Bitbucket);
        let id = fake.open_as("ann", "s1", "main");
        fake.require(world.asks);
        let mut held = RulesHeld::default();
        held.settle(Answer::ask(&fake, id).1, None, &fake);
        held
    };
    main.update(cx, |m, cx| {
        let id = m.running.merge.as_ref().unwrap().id;
        if let Comes::Rules = what {
            m.reading.rules = vec![((0, id), rules)];
        }
        let m = m.running.merge.as_mut().unwrap();
        match what {
            Comes::Rules => {}
            Comes::Follows => {
                let ways = |of: fn(&World) -> After| {
                    let both =
                        || super::AfterMerge { tree_stays: of(world), tree_goes: with_tree(of(world)) };
                    Follows { squash: both(), merge_commit: both(), fast_forward: both() }
                };
                m.after = Some(Ticked { goes: ways(after), kept: ways(kept) })
            }
            Comes::Plan => {
                if let Some(s) = m.stack.as_mut() {
                    let both = |one: fn(&World) -> After| super::AfterMerge {
                        tree_stays: one(world),
                        tree_goes: with_tree(one(world)),
                    };
                    let after = Ticked { goes: both(after), kept: both(kept) };
                    s.trees = vec!["/work/s1".into()];
                    (s.plan, s.after) = (Some(Ok(plan(world))), after);
                }
            }
            Comes::Tasks => {
                if let Some(tasks) = m.tasks.as_mut() {
                    tasks.targets = Some(Err("the tracker did not answer".into()));
                }
            }
        }
        crate::frames::notify(cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn nothing_that_is_read_moves_the_buttons(cx: &mut TestAppContext) {
    let (main, cx, _, _, _dir) = asked_merge_wiring::window(cx);
    main.update(cx, |m, _| m.prefs.repos = tests::merges_stacks(m, true));
    let worlds = [
        World { n: 1, lands: 1, asks: "", follows: 0 },
        World { n: 1, lands: 1, asks: "approvals=2;builds;threads;bypass;ways=squash", follows: 30 },
        World { n: 3, lands: 3, asks: "", follows: 0 },
        World { n: 3, lands: 1, asks: "approvals=2", follows: 9 },
        World { n: 3, lands: 0, asks: "builds", follows: 2 },
        World { n: 12, lands: 12, asks: "", follows: 0 },
        World { n: 12, lands: 5, asks: "ways=merge_commit", follows: 12 },
    ];
    let windows = [size(px(1440.), px(900.)), size(px(792.), px(792.)), size(px(700.), px(420.))];
    for world in &worlds {
        for (window, order) in orders().iter().enumerate().map(|(ix, order)| (windows[ix % 3], order)) {
            cx.simulate_resize(window);
            tests::shows(&main, cx, &tests::stack(world.n), 0);
            main.update(cx, |m, cx| {
                m.running.merge.shut();
                m.reading.rules.clear();
                m.open_merge(world.n > 1, cx);
                // Nothing is read yet.
                let card = m.running.merge.as_mut().expect("the window");
                let by_pr = vec![(101, vec!["PAY-412".to_string()])];
                card.tasks = Some(MergeTasks { by_pr, targets: None, pick: None, skip: Vec::new() });
            });
            cx.run_until_parked();
            main.update(cx, |m, cx| {
                m.reading.rules.clear();
                let card = m.running.merge.as_mut().unwrap();
                card.worktree = Some("/work/s1".into());
                card.after = None;
                card.stack.iter_mut().for_each(|s| (s.plan, s.after) = (None, Ticked::default()));
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            let mut still = Still::of(&["button confirm-merge", "button cancel-merge"]);
            let of = format!("{} of {}, {window:?}, {order:?}", world.lands, world.n);
            let merge = still.holds(cx, &of)[0];
            assert!(merge.bottom() < window.height && merge.right() < window.width, "in the window: {of}");
            // Its rows stand too, under a sentence that has its two lines.
            let mut rows = Still::of(&["foot main"]);
            let rows_stand = world.n > 1 && world.asks.is_empty() && window.width > px(1000.);
            for what in order {
                if rows_stand {
                    rows.holds(cx, &of);
                }
                comes(&main, cx, *what, world);
                if rows_stand {
                    rows.holds(cx, format!("{of}: {what:?}"));
                }
                still.holds(cx, format!("{of}: {what:?}"));
            }
            // The tick that deletes the branches is read both ways before it is pressed.
            if world.n <= 3 && world.asks.is_empty() && window.width > px(1000.) {
                let at = cx.debug_bounds("merge-delete-branches").expect("the tick");
                let mut around = Still::of(&["merge-deletes", "merge-does"]);
                around.holds(cx, &of);
                let tree = cx.debug_bounds("merge-remove-worktree").expect("the other tick");
                let presses =
                    [(at, true, false), (tree, true, true), (at, false, true), (tree, false, false)];
                for (at, keeps, takes) in presses {
                    cx.simulate_click(at.center(), gpui::Modifiers::none());
                    cx.run_until_parked();
                    let now = main.read_with(cx, |m, _| {
                        let m = m.running.merge.as_ref().unwrap();
                        (m.keep, m.remove_worktree)
                    });
                    assert_eq!(now, (keeps, takes), "{of}");
                    still.holds(cx, format!("{of}: kept {keeps}, folder {takes}"));
                    around.holds(cx, format!("{of}: kept {keeps}, folder {takes}"));
                }
            }
            if world.n <= 3 && world.asks.is_empty() && window.width > px(1000.) {
                let last = cx.debug_bounds("merge-deletes").expect("what goes").bottom();
                assert!(last < merge.top(), "all of a plain one shows without scrolling: {of}");
            }
            assert!(
                main.read_with(cx, |m, _| m.reading.detail().is_some_and(|d| matches!(d, Load::Ready(_))))
            );
        }
    }
}
