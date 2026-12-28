//! A long list on the page shows a few of its rows and says how many more there are. Unfolded, nothing over the
//! row that was pressed moves, nor does that row.

use super::{Load, Main, Read, detail::read::follows_writes::page_up, tabs::DetailKey};
use crate::change::{Long, left_out, tests::pr_change};
use gpui::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext, px, size};
use murdock_core::forge::{Build, BuildState, Comment, Reviewer};

const ASKED: usize = 15;
const FOR_CHANGES: usize = 11;
const PASSED: usize = 9;
const ANSWERS: usize = 10;

struct Page<'a> {
    main: Entity<Main>,
    cx: &'a mut VisualTestContext,
    /// The first comment of the thread, then its answers.
    said: Vec<Comment>,
    _dir: tempfile::TempDir,
}

fn page(cx: &mut TestAppContext) -> Page<'_> {
    let (main, cx, fake, id, dir) = page_up(cx);
    let mut said = vec![fake.comment_as("bo", id, "First words.", None)];
    for n in 0..ANSWERS {
        let mut answer = fake.comment_as("ann", id, &format!("Answer {n}."), None);
        answer.parent = Some(said[0].id);
        said.push(answer);
    }
    let mut change = pr_change(said.clone());
    change.pr.as_mut().unwrap().reviewers = (0..ASKED)
        .map(|n| Reviewer {
            id: Some(format!("{{{n}}}")),
            name: format!("Person {n}"),
            approved: false,
            changes_requested: n == FOR_CHANGES,
            asked_again: false,
            is_me: false,
            avatar: None,
        })
        .collect();
    let build = |n: usize| {
        let state = if n == PASSED { BuildState::Failed } else { BuildState::Passed };
        Build::new(&format!("build {n}"), state)
    };
    change.builds = (0..=PASSED).map(build).collect();
    main.update(cx, |m, cx| {
        let key = DetailKey::Pr { repo: 0, id };
        m.reading.detail_key = Some(key.clone());
        m.reading.detail = Some(Read::new());
        m.deliver(&key, Ok(change), cx);
        m.open_thread(said[0].id, cx);
    });
    cx.simulate_resize(size(px(1440.), px(2400.)));
    cx.run_until_parked();
    Page { main, cx, said, _dir: dir }
}

impl Page<'_> {
    fn at(&mut self, name: String) -> Option<Bounds<Pixels>> {
        self.cx.debug_bounds(Box::leak(name.into_boxed_str()))
    }

    fn rows(&mut self, of: &str, all: usize) -> Vec<usize> {
        (0..all).filter(|n| self.at(format!("side-words {of}-{n}")).is_some()).collect()
    }

    fn press(&mut self, name: &str) {
        let at = self.at(name.into()).unwrap_or_else(|| panic!("{name} is drawn")).center();
        self.cx.simulate_click(at, Modifiers::none());
        self.cx.run_until_parked();
    }

    fn whole(&self, list: Long) -> bool {
        self.main.read_with(self.cx, |m, _| match m.reading.detail() {
            Some(Load::Ready(c)) => c.whole.contains(&list),
            _ => false,
        })
    }
}

#[gpui::test]
fn who_asked_for_changes_stands_first_and_the_rest_of_the_reviewers_unfold(cx: &mut TestAppContext) {
    let mut page = page(cx);
    let first = page.main.read_with(page.cx, |m, _| match m.reading.detail() {
        Some(Load::Ready(c)) => super::people::rows_of(&c.pr.as_ref().unwrap().reviewers),
        _ => 0,
    });
    assert_eq!(page.rows("reviewer", ASKED), (0..9).collect::<Vec<_>>(), "one for changes, and eight");
    assert_eq!(first, 10, "with the row that folds the others");
    let fold = page.at("side-words reviewers-more".into());
    page.press("side-words reviewers-more");
    assert_eq!(page.rows("reviewer", ASKED).len(), ASKED);
    assert_eq!(page.at("side-words reviewers-more".into()), fold, "it stays under the pointer");
    let last = page.at("side-words reviewer-9".into()).unwrap();
    assert!(last.top() > fold.unwrap().top(), "they come under it");
    page.press("side-words reviewers-more");
    assert_eq!(page.rows("reviewer", ASKED).len(), 9);
}

#[gpui::test]
fn the_builds_that_passed_are_one_row_until_it_is_pressed(cx: &mut TestAppContext) {
    let mut page = page(cx);
    assert_eq!(page.rows("build", PASSED + 1), [PASSED], "the one that failed");
    let fold = page.at("side-words builds-passed".into());
    page.press("side-words builds-passed");
    assert_eq!(page.rows("build", PASSED + 1).len(), PASSED + 1);
    assert_eq!(page.at("side-words builds-passed".into()), fold);
}

#[gpui::test]
fn a_long_thread_shows_its_first_comment_and_its_last_answers(cx: &mut TestAppContext) {
    let mut page = page(cx);
    let (root, hidden, last) = (page.said[0].id, page.said[4].id, page.said[ANSWERS].id);
    let shown = |page: &mut Page| {
        let ids: Vec<u64> = page.said.iter().map(|c| c.id).collect();
        let copies = ids.iter().map(|id| format!("said-{id}"));
        copies.map(|name| page.at(name).is_some()).collect::<Vec<_>>()
    };
    let few: Vec<bool> = (0..=ANSWERS).map(|n| n == 0 || n > ANSWERS - 3).collect();
    assert_eq!(shown(&mut page), few);
    let more = format!("button more-answers-{root}");
    let fold = page.at(more.clone());
    page.press(&more);
    assert_eq!(shown(&mut page), [true; ANSWERS + 1]);
    assert_eq!(page.at(more.clone()), fold, "it stays under the pointer");
    page.press(&more);
    assert_eq!(shown(&mut page), few);
    page.main.update(page.cx, |m, cx| m.open_thread(last, cx));
    assert!(!page.whole(Long::Answers(root)), "one that is shown unfolds nothing");
    page.main.update(page.cx, |m, cx| m.open_thread(hidden, cx));
    page.cx.run_until_parked();
    assert_eq!(shown(&mut page), [true; ANSWERS + 1], "one that is gone to is shown");
}

#[test]
fn a_list_leaves_out_more_than_a_few_or_none() {
    for (few, all) in (0..12).flat_map(|few| (0..40).map(move |all| (few, all))) {
        let out = left_out(few, all);
        assert!(out == 0 || out > 3, "a row that says so stands for more than itself");
        assert!(all - out <= few + 3 && all - out >= few.min(all), "{few} of {all} leaves out {out}");
    }
}
