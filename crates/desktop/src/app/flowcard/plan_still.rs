//! The law of the window that shows a plan: from its first frame to the press its buttons stand where they stood, whatever
//! it is a plan of and whatever is read.

use super::*;
use crate::app::{keyboard::tests::Still, ops::asked_merge_wiring as wiring};
use gpui::{TestAppContext, VisualTestContext, size};
use murdock_core::stack::placed::Question;

const FOOT: [&str; 2] = ["button flow-run", "button flow-cancel"];
const WINDOWS: [(f32, f32); 3] = [(1440., 900.), (792., 792.), (700., 420.)];

fn works() -> Vec<Work> {
    let on = |of: fn(String) -> StackOp| Work::Stack(of("feat".into()));
    let sync = |how| Work::Stack(StackOp::SyncPr { branch: "feat".into(), onto: "main".into(), how });
    let clean = |n: usize| StackOp::CleanUp {
        trunk: "main".into(),
        branches: (0..n).map(|i| format!("old-{i}")).collect(),
        stays: Vec::new(),
        shown: None,
    };
    vec![
        Work::Push { branch: ("feat".into(), Some("main".into())), draft: true },
        Work::Push { branch: ("feat".into(), None), draft: false },
        Work::ForcePush { branch: "feat".into() },
        Work::PushStack { top: "feat".into() },
        Work::Cleanup,
        on(StackOp::Update),
        on(|branch| StackOp::Pull { branch, take: None }),
        on(StackOp::PushOver),
        on(StackOp::PushTrunk),
        on(StackOp::Delete),
        sync(SyncHow::Rebase),
        sync(SyncHow::Merge),
        Work::Stack(StackOp::PutOn { branch: "feat".into(), onto: "main".into() }),
        Work::Stack(StackOp::Rename { from: "feat".into(), to: "a-longer-name".into(), approved: None }),
        Work::Stack(clean(1)),
        Work::Stack(clean(40)),
    ]
}

/// Each way that reading a plan can end.
fn plans() -> Vec<Result<Plan, String>> {
    let long = "origin has commits that are not here, and one of them changes the same lines. ".repeat(12);
    let of = |steps: usize, notes: usize| Plan {
        steps: (0..steps).map(|i| format!("Push branch-{i} to origin")).collect(),
        notes: (0..notes).map(|_| long.clone()).collect(),
        moves: true,
        forces: true,
        ..Plan::default()
    };
    vec![
        Ok(of(0, 0)),
        Ok(of(1, 0)),
        Ok(of(2, 3)),
        Ok(of(60, 0)),
        Ok(Plan { blocked: Some(long.clone()), ..Plan::default() }),
        // One that asks a person first, with its two answers.
        Ok(Plan { blocked: Some(long.clone()), question: Some(question()), ..Plan::default() }),
        Err("no".into()),
        Err(format!("{long}\n{long}")),
    ]
}

fn question() -> Question {
    let long = "a-branch-with-a-name-of-its-own".repeat(3);
    Question { pr: 7, branch: "feat".into(), here: long, there: "main".into(), unfetched: false }
}

fn set(main: &gpui::Entity<Main>, cx: &mut VisualTestContext, change: impl FnOnce(&mut FlowCard)) {
    main.update(cx, |m, cx| {
        change(m.cards.flow_card.as_mut().expect("it is up"));
        crate::frames::notify(cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn no_plan_that_is_read_moves_the_buttons(cx: &mut TestAppContext) {
    let (main, cx, _, _, dir) = wiring::window(cx);
    wiring::pushed(&dir);
    main.update(cx, |m, _| m.settings = None);
    for (work, (w, h)) in works().iter().flat_map(|work| WINDOWS.map(|window| (work, window))) {
        cx.simulate_resize(size(px(w), px(h)));
        main.update(cx, |m, cx| m.propose(0, work.clone(), cx));
        cx.run_until_parked();
        let read = main.read_with(cx, |m, _| {
            let card = m.cards.flow_card.as_ref().unwrap();
            (card.plan.clone(), card.work.clone())
        });
        set(&main, cx, |c| (c.plan, c.work) = (None, Some(work.clone())));
        let mut still = Still::of(&FOOT);
        let of = format!("{} at {w}", work.title());
        let run = still.holds(cx, format!("{of}: as it opens"))[0];
        assert!(run.right() < px(w) && run.bottom() < px(h), "in the window: {of}");
        set(&main, cx, |c| c.known = Some(question()));
        still.holds(cx, format!("{of}: its row asks already"));
        set(&main, cx, |c| (c.plan, c.work) = read);
        still.holds(cx, format!("{of}: as it was read"));
        for (ix, plan) in plans().into_iter().enumerate() {
            for again in [false, true] {
                set(&main, cx, |c| (c.plan, c.again) = (Some(plan.clone()), again));
                still.holds(cx, format!("{of}: plan {ix}, again: {again}"));
            }
            // The other way is chosen, or a branch moved: what stood stands until it is read.
            set(&main, cx, |c| c.was = c.plan.take());
            still.holds(cx, format!("{of}: plan {ix} is read once more"));
        }
        main.update(cx, |m, cx| m.cards.close_card(cx));
    }
}

/// A plain push shows all it does without scrolling.
#[gpui::test]
fn a_plain_plan_shows_whole(cx: &mut TestAppContext) {
    let (main, cx, _, _, dir) = wiring::window(cx);
    wiring::pushed(&dir);
    cx.simulate_resize(size(px(1440.), px(900.)));
    main.update(cx, |m, cx| {
        m.settings = None;
        m.propose(0, works().remove(0), cx);
    });
    cx.run_until_parked();
    let steps =
        ["Push feat to origin", "Open the pull request from feat onto main"].map(str::to_string).to_vec();
    let notes = vec!["Ann is asked to review feat".to_string()];
    set(&main, cx, |c| c.plan = Some(Ok(Plan { steps, notes, ..Plan::default() })));
    let last = cx.debug_bounds("step 1").expect("its last step").bottom();
    assert!(last < cx.debug_bounds(FOOT[0]).unwrap().top() - px(16.), "over the buttons' line");
}

/// The rows of `list` that stand in what is seen of it with a part alone, though nothing covers them.
fn cut_rows(list: &gpui::ScrollHandle) -> Vec<usize> {
    let ends = list.bounds().bottom() - crate::scroll::cut(list);
    let rows = (0..list.children_count()).filter_map(|ix| Some((ix, list.bounds_for_item(ix)?)));
    rows.filter(|(_, row)| row.top() < ends - px(0.5) && row.bottom() > ends + px(0.5))
        .map(|(ix, _)| ix)
        .collect()
}

/// As they open, whatever they are of and however much that is: no line is cut, and a few are all there.
#[gpui::test]
fn no_plan_opens_with_a_line_cut_in_half(cx: &mut TestAppContext) {
    let (main, cx, _, _, dir) = wiring::window(cx);
    wiring::pushed(&dir);
    main.update(cx, |m, _| m.settings = None);
    for (w, h) in WINDOWS {
        cx.simulate_resize(size(px(w), px(h)));
        for n in [1, 2, 3, 12, 198] {
            let of = format!("{n} at {w}");
            main.update(cx, |m, cx| {
                m.propose(0, Work::Stack(StackOp::PushTrunk("main".into())), cx);
                let card = m.cards.flow_card.as_mut().unwrap();
                let top = Work::PushStack { top: "feat".into() };
                card.high = plan_height(n).max(card.high);
                card.work = Some(top);
            });
            cx.run_until_parked();
            let steps = (0..n).map(|i| format!("Push branch-{i} to origin")).collect();
            let notes = vec!["Local only: the host and origin are not touched".to_string()];
            set(&main, cx, |c| c.plan = Some(Ok(Plan { steps, notes, ..Plan::default() })));
            let list = main.read_with(cx, |m, _| m.cards.flow_card.as_ref().unwrap().rows.clone());
            assert_eq!(cut_rows(&list), [0; 0], "a plan of {of}");
            if n <= 3 && h > 500. {
                assert_eq!(list.max_offset().y, px(0.), "all of it is there: a plan of {of}");
            }
            main.update(cx, |m, cx| m.cards.close_card(cx));

            let list = clean::tests::opened(&main, cx, n);
            assert_eq!(cut_rows(&list), [0; 0], "a clean-up of {of}");
            if n <= 3 && h > 500. {
                assert_eq!(list.max_offset().y, px(0.), "all of it is there: a clean-up of {of}");
            }
            main.update(cx, |m, cx| m.cards.close_card(cx));
        }
    }
}

/// Each way that what was planned can end. `again`: whether it can be run again.
fn ends() -> Vec<(bool, Ended)> {
    let long = "The host said no: the title is too long, and so is this sentence about it. ".repeat(12);
    let of = |ok, text: &str, resume| Ended {
        ok,
        text: text.to_string().into(),
        prompt: Some(AgentPrompt::Error("why".into())),
        resume,
        left: Vec::new(),
        waits: None,
    };
    let again = || Some(Resume::Push { repo: 0, branch: ("feat".into(), None), draft: false, stack: false });
    vec![
        (true, of(false, "no", again())),
        (true, of(false, &long, again())),
        (false, of(false, "no", None)),
        (false, of(false, &long, None)),
        (false, of(true, "Done", None)),
        (false, of(false, "no", Some(Resume::Settings))),
    ]
}

/// The window of what runs, and of how it ended, is the one of its plan: as high, at the same place, with its buttons
/// where they were. The main one runs it again, or closes it where nothing is left to run.
#[gpui::test]
fn no_end_moves_the_buttons(cx: &mut TestAppContext) {
    let (main, cx, _, _, dir) = wiring::window(cx);
    wiring::pushed(&dir);
    main.update(cx, |m, _| m.settings = None);
    let at = |cx: &mut VisualTestContext, part| cx.debug_bounds(part).unwrap_or_else(|| panic!("no {part}"));
    for (work, (w, h)) in works().iter().flat_map(|work| WINDOWS.map(|window| (work, window))) {
        cx.simulate_resize(size(px(w), px(h)));
        main.update(cx, |m, cx| m.propose(0, work.clone(), cx));
        cx.run_until_parked();
        set(&main, cx, |c| {
            c.plan = Some(Ok(Plan { steps: vec!["Push feat".into(), "Open it".into()], ..Plan::default() }));
            c.work = Some(work.clone());
        });
        let of = format!("{} at {w}", work.title());
        let [run, cancel] = FOOT.map(|part| at(cx, part));
        set(&main, cx, |c| {
            (c.pressed, c.work) = (c.verb(), None);
            c.progress = Some(Progress::planned(["Push feat".to_string(), "Open it".to_string()]));
        });
        assert_eq!((at(cx, FOOT[0]), at(cx, "button flow-close")), (run, cancel), "{of}: it runs");
        for commands in [false, true] {
            for (ix, (again, end)) in ends().into_iter().enumerate() {
                set(&main, cx, |c| (c.commands, c.ended) = (commands, Some(end)));
                let close = at(cx, "button flow-close");
                let stands = match again {
                    true => (at(cx, "button flow-resume"), close) == (run, cancel),
                    false => close == run,
                };
                assert!(
                    stands,
                    "{of}: end {ix}, commands: {commands}: {close:?}, not {run:?} and {cancel:?}"
                );
                let list = main.read_with(cx, |m, _| m.cards.flow_card.as_ref().unwrap().rows.clone());
                // What went wrong comes first, and may be longer than the window.
                let cut: Vec<usize> = cut_rows(&list).into_iter().filter(|row| *row > 0).collect();
                assert_eq!(cut, [0; 0], "{of}: end {ix}");
            }
        }
        main.update(cx, |m, cx| m.cards.close_card(cx));
    }
}
