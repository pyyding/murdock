//! The window of a clean-up: what it touches, how many go and how many stay, and then every branch by why it may go,
//! each with a tick. What it says comes from the core (`stack::cleanup`), as in the command.

use super::*;
use gpui::{Entity, ScrollHandle};
use murdock_core::stack::cleanup::{Goes, Survey, Why};
use std::collections::HashSet;

use crate::field::{InputEvent, TextField};

/// What of the title, the facts, the search and the foot is there whatever is read.
const ENDS: f32 = 320.;
/// grid: the three facts, the last on two lines.
const FACTS: f32 = 80.;
const HIGH: f32 = 680.;

#[derive(Clone)]
pub(super) struct Clean {
    all: Option<Arc<Survey>>,
    picked: Arc<HashSet<String>>,
    find: Entity<TextField>,
    list: ScrollHandle,
}

fn matches(g: &Goes, words: &str) -> bool {
    let pr = g.pr.map(|id| format!("#{id}")).unwrap_or_default();
    has(&format!("{} {pr} {}", g.branch, g.pr_title.as_deref().unwrap_or("")), words)
}

/// `words` are in small letters.
fn has(says: &str, words: &str) -> bool {
    let says = says.to_lowercase();
    words.split_whitespace().all(|word| says.contains(word))
}

impl Clean {
    pub(super) fn new(cx: &mut Context<Main>) -> Self {
        let find = cx.new(|cx| TextField::new("Find a branch", cx).single_line().bare().submit_on_enter());
        cx.subscribe(&find, |this, find, ev: &InputEvent, cx| match ev {
            InputEvent::Changed => {
                let clean = this.cards.flow_card.as_ref().and_then(|c| c.clean.as_ref());
                clean.inspect(|clean| clean.list.set_offset(gpui::point(px(0.), px(0.))));
                crate::frames::notify(cx);
            }
            InputEvent::Cancel if find.read(cx).text(cx).is_empty() => this.cards.close_card(cx),
            InputEvent::Cancel => find.update(cx, |find, cx| find.set_text("", cx)),
            _ => {}
        })
        .detach();
        Self { all: None, picked: Arc::default(), find, list: ScrollHandle::new() }
    }

    /// How high its window is, by how many may go and how many are known to stay.
    pub(super) fn high(branches: usize, stays: usize) -> f32 {
        // Three groups have a line each, and a worktree one that goes with its branch. Why one stays takes two.
        let stays = if stays == 0 { 0 } else { 1 + 2 * stays };
        (ENDS + STEP * (branches + 4 + stays) as f32).clamp(440., HIGH)
    }

    pub(super) fn read(&mut self, all: Survey) {
        self.picked =
            Arc::new(all.goes.iter().filter(|g| g.why.picked()).map(|g| g.branch.clone()).collect());
        self.all = Some(Arc::new(all));
    }

    pub(super) fn plan(&self) -> Option<Plan> {
        Some(self.all.as_ref()?.plan(&|g| self.picked.contains(&g.branch)))
    }

    /// The work of what is ticked now.
    pub(super) fn work(&self, trunk: &str) -> Option<Work> {
        let shown = self.all.as_ref()?.shown(&|g| self.picked.contains(&g.branch));
        let branches = shown.tips.keys().cloned().collect();
        let op = StackOp::CleanUp {
            trunk: trunk.into(),
            branches,
            stays: Vec::new(),
            shown: Some(Box::new(shown)),
        };
        Some(Work::Stack(op))
    }

    #[cfg(test)]
    pub(super) fn list(&self) -> ScrollHandle {
        self.list.clone()
    }

    pub(super) fn verb(&self) -> SharedString {
        match self.picked.len() {
            0 => "Delete branches".into(),
            n => deletes(n),
        }
    }

    /// Ticks all of `branches`, or none of them where all are ticked.
    fn turn(&mut self, branches: &[String]) {
        let picked = Arc::make_mut(&mut self.picked);
        if branches.iter().all(|b| picked.contains(b)) {
            picked.retain(|b| !branches.contains(b));
        } else {
            picked.extend(branches.iter().cloned());
        }
    }
}

/// In digits: it counts as ticks are pressed, and words would make it longer and shorter.
fn deletes(n: usize) -> SharedString {
    format!("Delete {n} branch{}", if n == 1 { "" } else { "es" }).into()
}

/// All that the button of a clean-up of `n` may say: which digits are the widest is the font's to know.
pub(super) fn may_say(n: usize) -> Vec<SharedString> {
    let digits = n.to_string().len();
    let all = (1..=9).filter_map(|digit: u8| digit.to_string().repeat(digits).parse().ok());
    all.map(deletes).chain(["Delete branches".into()]).collect()
}

/// A press on the tick of these.
fn turns(
    branches: Vec<String>,
    cx: &mut Context<Main>,
) -> impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    cx.listener(move |this, _: &ClickEvent, _, cx| {
        if let Some(card) = this.cards.flow_card.as_mut().filter(|c| c.progress.is_none())
            && let Some(clean) = card.clean.as_mut()
        {
            clean.turn(&branches);
            card.plan = clean.plan().map(Ok);
            crate::frames::notify(cx);
        }
    })
}

/// What a branch says of itself, on its line and under it.
fn row(t: &Theme, all: &Survey, g: &Goes, on: bool, cx: &mut Context<Main>) -> Div {
    let kept = g.kept_in.as_ref().filter(|_| g.why != Why::Merged).map(|at| format!("kept in {at}"));
    let end = kept.into_iter().chain([crate::when::ago(&g.date)]).collect::<Vec<_>>().join(" · ");
    let pr = match (g.pr, &g.pr_title) {
        (Some(id), Some(title)) => format!("#{id} {title}"),
        (Some(id), None) => format!("#{id}"),
        (None, _) => String::new(),
    };
    let cut = || div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis();
    let of = g.branch.clone();
    let line = div()
        .id(SharedString::from(format!("clean {of}")))
        .debug_selector(move || format!("clean {of}"))
        .flex()
        .items_center()
        .gap_2()
        .h(px(STEP))
        .rounded_sm()
        .tip([g.branch.as_str(), pr.as_str()].join("\n").trim_end().to_string());
    let line = crate::ui::tick_box(t, line, on, g.branch.clone())
        .child(cut().flex_initial().max_w(gpui::relative(0.5)).child(select::label(g.branch.clone())))
        .child(cut().flex_1().typeset(t, Role::SmallMuted).child(select::label(pr)))
        .child(div().flex_none().child(meta(t, end)))
        .on_click(turns(vec![g.branch.clone()], cx));
    let beside = all.beside(g).into_iter().map(|says| {
        let line = div().pl(px(22.)).pb_1().typeset(t, Role::SmallMuted).whitespace_normal(); // grid: under the name
        line.child(select::read(says))
    });
    div().flex().flex_col().child(line).children(beside)
}

pub(super) fn clean_modal(card: &FlowCard, clean: &Clean, t: &Theme, cx: &mut Context<Main>) -> Modal {
    let words = clean.find.read(cx).text(cx).to_lowercase();
    let picked = |g: &Goes| clean.picked.contains(&g.branch);
    let mut facts = Vec::new();
    let mut rows: Vec<AnyElement> = Vec::new();
    // A heading and its first row are one: neither shows without the other where the window ends.
    match (&clean.all, &card.plan) {
        (_, Some(Err(e))) => facts.push((format!("Could not read what this would do: {e}"), t.error)),
        (None, _) => facts.push(("Looking where the work of each branch is…".into(), t.text_muted)),
        (Some(all), _) => {
            let [touches, goes, stays] = all.says(&picked);
            facts.extend([(touches, t.text), (goes, t.text), (stays, t.text_muted)]);
            for (ix, why) in Why::ALL.into_iter().enumerate() {
                let group: Vec<&Goes> =
                    all.goes.iter().filter(|g| g.why == why && matches(g, &words)).collect();
                if group.is_empty() {
                    continue;
                }
                let on = group.iter().filter(|g| picked(g)).count();
                let title = why.title(&all.trunk);
                let head = div()
                    .id(("clean-group", ix))
                    .debug_selector(move || format!("clean group {ix}"))
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(STEP))
                    .when(!rows.is_empty(), |head| head.mt_3())
                    .rounded_sm();
                let head = crate::ui::tick_box(t, head, on == group.len(), title.clone())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::MEDIUM)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(select::label(title)),
                    )
                    .child(meta(t, format!("{on} of {}", group.len())))
                    .on_click(turns(group.iter().map(|g| g.branch.clone()).collect(), cx));
                let mut of = group.into_iter().map(|g| row(t, all, g, picked(g), cx).into_any_element());
                rows.push(div().child(head).children(of.next()).into_any_element());
                rows.extend(of);
            }
            let stays: Vec<_> = all.stays.iter().filter(|s| has(&s.says, &words)).collect();
            if !stays.is_empty() {
                let head = div().h(px(STEP)).flex().items_center().font_weight(FontWeight::MEDIUM);
                let head = head.when(!rows.is_empty(), |head| head.mt_3()).child(select::read("Stays here"));
                let mut of = stays.into_iter().map(|s| {
                    let line = div().pb_1().typeset(t, Role::SmallMuted).whitespace_normal();
                    line.child(select::read(s.says.clone())).into_any_element()
                });
                rows.push(div().child(head).children(of.next()).into_any_element());
                rows.extend(of);
            }
            if rows.is_empty() {
                rows.push(muted(t, "No branch has these words").into_any_element());
            }
        }
    }
    let facts = facts.into_iter().map(|(says, ink)| div().text_color(ink).child(select::read(says)));
    let facts = crate::scroll::y(div().id("clean-facts").debug_selector(|| "flow-says".into()))
        .h(px(FACTS))
        .flex_none()
        .whitespace_normal()
        .children(facts);
    let list = crate::scroll::y(div().id("clean-list").debug_selector(|| "clean-list".into()))
        .track(&clean.list)
        .flex_1()
        .min_h_0()
        .children(rows);
    let ready = card.work.is_some() && clean.all.is_some() && !clean.picked.is_empty();
    let find = crate::ui::search_field(t, false, clean.find.clone());
    let body = dialog("flow", DialogWidth::Medium)
        .high(card.high)
        .title(card.title.clone())
        .about(div().flex().flex_col().gap_2().child(facts).child(find))
        .children(
            (clean.all.is_none() && card.plan.is_none())
                .then(|| super::super::ops::unread("flow-unread", &[260., 320., 200., 280., 240.], t)),
        )
        .child(crate::scroll::whole(t.elevated, list, &clean.list))
        .action(
            button("flow-cancel", "Cancel")
                .room_for(LEAVES)
                .small()
                .outlined()
                .shortcut("back")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cards.close_card(cx))),
        )
        .action(
            button("flow-run", clean.verb())
                .room_for(card.room(clean.verb()))
                .primary()
                .small()
                .pressed(clean.all.is_none() && card.plan.is_none())
                .disabled(!ready)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.run_card(cx))),
        )
        .draw(t);
    modal(t, body, crate::layer::OVER_DIALOG)
        .stands()
        .shuts(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| this.cards.close_card(cx)))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::app::{keyboard::tests::Still, ops::asked_merge_wiring as wiring};
    use gpui::{TestAppContext, VisualTestContext};
    use murdock_core::stack::cleanup::{Hold, Stay};

    const FOOT: [&str; 2] = ["button flow-run", "button flow-cancel"];

    fn goes(i: usize, why: Why) -> Goes {
        let why_not = why != Why::OnTrunk;
        Goes {
            pr: why_not.then_some(100 + i as u64),
            pr_title: why_not.then(|| format!("Tidy part {i}")),
            kept_in: Some("main".into()),
            date: "2026-11-02T10:00:00Z".into(),
            worktree: (i == 0).then(|| "/work/tidy-0".into()),
            ..Goes::plain(format!("tidy-{i}"), why)
        }
    }

    /// `n` that may go, of which one is open in a worktree and every sixth did not merge, and one that stays.
    fn survey(n: usize) -> Survey {
        let why = |i| match i {
            0 => Why::InWorktree,
            i if i % 6 == 5 => Why::Declined,
            _ => Why::Merged,
        };
        let mut all: Vec<Goes> = (0..n).map(|i| goes(i, why(i))).collect();
        all.sort_by_key(|g| g.why);
        let says =
            "old-draft is kept: 1 commit on it is nowhere else. Push old-draft, or delete it".to_string();
        Survey::plain("main", all, vec![Stay { branch: "old-draft".into(), hold: Hold::OnlyCopy, says }])
    }

    fn propose(main: &Entity<Main>, cx: &mut VisualTestContext, n: usize) {
        main.update(cx, |m, cx| {
            let branches = (0..n).map(|i| format!("tidy-{i}")).collect();
            let op = StackOp::CleanUp { trunk: "main".into(), branches, stays: Vec::new(), shown: None };
            m.propose(0, Work::Stack(op), cx);
        });
    }

    fn read(main: &Entity<Main>, cx: &mut VisualTestContext, all: Option<Survey>) {
        cx.run_until_parked();
        main.update(cx, |m, cx| {
            let card = m.cards.flow_card.as_mut().unwrap();
            let clean = card.clean.as_mut().unwrap();
            match all {
                Some(all) => clean.read(all),
                None => clean.all = None,
            }
            card.plan = clean.plan().map(Ok);
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
    }

    /// The window of a clean-up of `n`, read. What comes back scrolls its rows.
    pub(in crate::app::flowcard) fn opened(
        main: &Entity<Main>,
        cx: &mut VisualTestContext,
        n: usize,
    ) -> ScrollHandle {
        propose(main, cx, n);
        read(main, cx, Some(survey(n)));
        main.read_with(cx, |m, _| m.cards.flow_card.as_ref().unwrap().clean.as_ref().unwrap().list())
    }

    fn press(cx: &mut VisualTestContext, what: &'static str) {
        let at = cx.debug_bounds(what).unwrap_or_else(|| panic!("{what} is there")).center();
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
    }

    fn card<T>(main: &Entity<Main>, cx: &mut VisualTestContext, of: impl Fn(&FlowCard) -> T) -> T {
        main.read_with(cx, |m, _| of(m.cards.flow_card.as_ref().expect("it is up")))
    }

    /// What merged is ticked and nothing else, each press takes that one or its group, and what is ticked is what goes.
    #[gpui::test]
    fn only_what_is_ticked_goes_and_no_press_moves_a_button(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = wiring::window(cx);
        main.update(cx, |m, _| m.settings = None);
        propose(&main, cx, 12);
        read(&main, cx, None);
        let mut still = Still::of(&FOOT);
        still.holds(cx, "as it opens");
        read(&main, cx, Some(survey(12)));
        still.holds(cx, "as it is read");
        let ticked = |main: &Entity<Main>, cx: &mut VisualTestContext| {
            card(main, cx, |c| {
                let Some(Work::Stack(StackOp::CleanUp { branches, shown: Some(shown), .. })) =
                    c.clean.as_ref().unwrap().work("main")
                else {
                    panic!("its work")
                };
                assert_eq!(branches, shown.tips.keys().cloned().collect::<Vec<_>>());
                let steps = &c.plan.as_ref().unwrap().as_ref().unwrap().steps;
                assert_eq!(steps.iter().filter(|s| s.starts_with("Delete")).count(), branches.len());
                branches
            })
        };
        assert_eq!(ticked(&main, cx).len(), 9, "the declined ones are not, nor what a worktree has open");
        press(cx, "clean tidy-3");
        still.holds(cx, "one is unticked");
        let left = ticked(&main, cx);
        assert!(left.len() == 8 && !left.contains(&"tidy-3".to_string()), "{left:?}");
        press(cx, "clean group 0");
        assert_eq!(ticked(&main, cx).len(), 9, "a group with one unticked is ticked whole");
        press(cx, "clean group 0");
        still.holds(cx, "none is ticked");
        assert_eq!(ticked(&main, cx), [""; 0]);
        let press_run = |main: &Entity<Main>, cx: &mut VisualTestContext| {
            press(cx, FOOT[0]);
            card(main, cx, |c| c.progress.is_some())
        };
        assert!(!press_run(&main, cx), "nothing goes where nothing is ticked");
    }

    /// The search shows fewer and unticks none, a group's tick is of what is shown, and Enter in it deletes nothing.
    #[gpui::test]
    fn a_search_changes_what_is_seen_and_not_what_goes(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = wiring::window(cx);
        main.update(cx, |m, _| m.settings = None);
        opened(&main, cx, 12);
        let find = card(&main, cx, |c| c.clean.as_ref().unwrap().find.clone());
        let field = find.read_with(cx, |f, _| f.focus_handle.clone());
        cx.update(|window, cx| window.focus(&field, cx));
        cx.simulate_input("tidy-1");
        cx.run_until_parked();
        let n = |main: &Entity<Main>, cx: &mut VisualTestContext| {
            card(main, cx, |c| c.clean.as_ref().unwrap().picked.len())
        };
        assert!(cx.debug_bounds("clean tidy-1").is_some() && cx.debug_bounds("clean tidy-2").is_none());
        assert_eq!(n(&main, cx), 9);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(card(&main, cx, |c| c.progress.is_none()), "nothing ran");
        press(cx, "clean group 0");
        assert_eq!(n(&main, cx), 7, "tidy-1 and tidy-10, which are what it shows");
        cx.update(|window, cx| window.focus(&field, cx));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(cx.debug_bounds("clean tidy-2").is_some(), "the first Escape shows all again");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(main.read_with(cx, |m, _| m.cards.flow_card.is_none()), "the next one closes it");
    }
}
