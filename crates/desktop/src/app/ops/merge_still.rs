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

/// A stack of `names` on main and on origin, a pull request each, with the page of the one at `at` in front. Each in
/// `trees` is open in a worktree of its own that no scan has seen, with files in it that git ignores.
fn real<'a>(
    cx: &'a mut TestAppContext,
    names: &[&str],
    trees: &[&str],
    at: usize,
) -> (Entity<Main>, &'a mut VisualTestContext, tempfile::TempDir) {
    let (main, cx, fake, _, dir) = asked_merge_wiring::window(cx);
    let git = asked_merge_wiring::stacked_here(&dir, names);
    let sh = |args: &[&str]| crate::app::line_written_on::git(dir.path(), args, "");
    sh(&["init", "-q", "--bare", "origin.git"]);
    sh(&["remote", "add", "origin", "origin.git"]);
    sh(&["push", "-q", "origin", "--all"]);
    if !trees.is_empty() {
        sh(&["checkout", "-q", "main"]);
    }
    std::fs::write(dir.path().join(".git/info/exclude"), "target\nnode_modules\n").unwrap();
    for b in trees {
        let at = dir.path().join(".hidden/worktrees").join(b);
        sh(&["worktree", "add", "-q", at.to_str().unwrap(), b]);
        for ignored in ["target", "node_modules"] {
            std::fs::create_dir(at.join(ignored)).unwrap();
            std::fs::write(at.join(ignored).join("a"), "a").unwrap();
        }
    }
    fake.moves_refs(&dir.path().join("origin.git"));
    fake.require("");
    for (ix, b) in names.iter().enumerate() {
        if ix > 0 {
            fake.open_as("ann", b, names[ix - 1]);
        }
        fake.set_source_commit(b, &git.rev_parse(b).unwrap());
        fake.set_draft(b, false);
    }
    let rows: Vec<_> =
        names.iter().map(|b| murdock_core::stack::of_pull_request(&fake.pr(b), "main")).collect();
    main.update(cx, |m, _| m.prefs.repos = tests::merges_stacks(m, true));
    tests::shows(&main, cx, &rows, at);
    (main, cx, dir)
}

/// The law: the window has room for all it says of a plan of `n`, with each tick on and off, though nobody scanned the
/// folder of a worktree. Where the window is too low the plan scrolls, and the buttons stand all the same.
fn no_line_is_cut(cx: &mut TestAppContext, n: usize) {
    let names = &["feat", "second", "third"][..n];
    // The first alone, up to the second, and all of them from the first.
    let opens = [(0, false), (1, false), (0, true)].into_iter().take(if n == 1 { 1 } else { 3 });
    let mut cut = Vec::new();
    for (at, whole) in opens {
        for trees in 0..=n {
            let (main, cx, _dir) = real(cx, names, &names[..trees], at);
            for (commits, high) in [(1, 900.), (2, 900.), (2, 420.)] {
                let of = format!(
                    "{} of {n}, whole: {whole}, {trees} in worktrees, {commits} commits, {high}",
                    at + 1
                );
                cx.simulate_resize(size(px(1440.), px(high)));
                main.update(cx, |m, cx| {
                    m.running.merge.shut();
                    let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!("no page") };
                    c.commits = (0..commits).map(crate::app::steps::commit).collect();
                    c.pr.as_mut().unwrap().description = "- one\n- two".into();
                    m.open_merge(whole, cx);
                });
                let mut still = Still::of(&["button confirm-merge", "button cancel-merge"]);
                cx.run_until_parked();
                main.read_with(cx, |m, _| {
                    let m = m.running.merge.as_ref().unwrap();
                    let read = m.stack.as_ref().map_or(m.after.is_some(), |s| matches!(s.plan, Some(Ok(_))));
                    assert_eq!((read, m.stack.is_some()), (true, whole || at > 0), "{of}");
                });
                let mut fits = |cx: &mut VisualTestContext, when: &str| {
                    still.holds(cx, format!("{of}, {when}"));
                    let list = main.read_with(cx, |m, _| m.running.merge.as_ref().unwrap().rows.clone());
                    let last = cx.debug_bounds("merge-does").or(cx.debug_bounds("merge-deletes")).unwrap();
                    let (over, spare) = (list.max_offset().y, list.bounds().bottom() - last.bottom());
                    if high > 500. && (over > px(0.) || spare < px(0.)) {
                        cut.push(format!("{of}, {when}: too low by {over:?}"));
                    }
                };
                fits(cx, "as it opens");
                let ticks = ["merge-delete-branches", "merge-remove-worktree"];
                for tick in ticks.repeat(2).into_iter().filter(|_| high > 500.) {
                    if let Some(at) = cx.debug_bounds(tick) {
                        cx.simulate_click(at.center(), gpui::Modifiers::none());
                        cx.run_until_parked();
                        fits(cx, tick);
                    }
                }
            }
        }
    }
    assert!(cut.is_empty(), "{}", cut.join("\n"));
}

#[gpui::test]
fn no_line_of_one_is_cut(cx: &mut TestAppContext) {
    no_line_is_cut(cx, 1);
}

#[gpui::test]
fn no_line_of_two_is_cut(cx: &mut TestAppContext) {
    no_line_is_cut(cx, 2);
}

#[gpui::test]
fn no_line_of_three_is_cut(cx: &mut TestAppContext) {
    no_line_is_cut(cx, 3);
}

/// What the host warned of before the window opened stands over its buttons and takes nothing from the plan.
#[gpui::test]
fn what_the_host_warns_of_has_its_room(cx: &mut TestAppContext) {
    use murdock_core::forge::rules::{Check, MergeRules, Rule, Standing};
    let (main, cx, _dir) = real(cx, &["feat"], &[], 0);
    let mut highs = Vec::new();
    for warns in [0, 2] {
        main.update(cx, |m, cx| {
            m.running.merge.shut();
            let id = m.reading.detail().and_then(Load::ready).unwrap().pr.as_ref().unwrap().id;
            let check =
                |n| Check { blocks: false, ..Check::new(Rule::Other(format!("Rule {n}")), Standing::Unmet) };
            let rules = MergeRules { checks: (0..warns).map(check).collect(), ..Default::default() };
            let held = RulesHeld { answer: Some(Answer::of(Some(rules))), ..Default::default() };
            m.reading.rules = vec![((0, id), held)];
            m.open_merge(false, cx);
            highs.push(m.running.merge.as_ref().unwrap().high);
        });
        cx.run_until_parked();
    }
    assert!(highs[1] - highs[0] >= 2. * super::LINE + 16., "{highs:?}");
}

/// The window asked git the same for each of its ticks and ways to merge, so that Merge could be pressed after seconds.
#[gpui::test]
fn the_window_costs_a_handful_of_gits_however_many_branches_are_beside_it(cx: &mut TestAppContext) {
    use murdock_core::trace::{Flow, Outcome};
    let (main, cx, dir) = real(cx, &["feat", "second"], &["feat"], 0);
    let session = main.read_with(cx, |m, _| m.repos[0].session.clone());
    let sh = |args: &[&str]| crate::app::line_written_on::git(dir.path(), args, "");
    let (mut costs, mut asked) = (Vec::new(), Vec::new());
    for beside in [2, 12] {
        for n in 0..beside {
            sh(&["branch", "-f", &format!("beside-{beside}-{n}"), "main"]);
        }
        let rows = main.read_with(cx, |m, _| m.home.infos(0));
        murdock_core::trace::watch_thread();
        murdock_core::trace::thread_io();
        let flow = Flow::start("test", "merge window");
        let (after, tree) = Follows::look(&session, rows, false, "feat", (false, true));
        costs.push(flow.cost().git());
        flow.end(Outcome::Ok);
        asked = murdock_core::trace::thread_io();
        assert!(tree.is_some() && after.goes.squash.tree_goes.agreed.known);
    }
    assert!(costs[0] <= 24 && costs[1] <= costs[0], "{costs:?}: {asked:#?}");
}
