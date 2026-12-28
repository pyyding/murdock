//! The question that comes by itself when code of a project is open and a yes would get exact clicks in it: a small card over
//! the end of the code. Nothing moves for it, the keyboard is not given to it, and it is not drawn where something of the
//! code's own that can be pressed is under it. It goes with its page.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{ClickEvent, Context, Div, SharedString, Task, div, px};
use murdock_core::intel::Lang;
use murdock_core::intel::exact;
use murdock_core::intel::ready::Pace;
use murdock_core::review::FileStatus;

use super::tabs::DetailKey;
use super::{Load, Main};
use crate::change::{CODE_LEFT, Change, FileEntry};
use crate::diffview::Column;
use crate::off::Off;
use crate::settings::exact_click;
use crate::theme::Theme;
use crate::typo::{Role, Typeset};
use crate::ui::{button, raised};

/// So long it is up at a stretch before it counts as asked: somebody who walks through a stack does not read it.
const READ: Duration = Duration::from_secs(3);
/// Of the code, where it ends beside the card.
const APART: f32 = 16.;
// grid: two lines of what it says.
const ASK_W: f32 = 392.;
// grid: the three buttons at the end of a hunk's line, and their air.
const HUNK_WAYS: f32 = 92.;
/// The least room for its words, or it is not drawn.
const LEAST_W: f32 = 230.;

#[derive(Default)]
pub(super) struct ExactAsk {
    page: Option<DetailKey>,
    /// The files of the page that were looked at, with the question for those that a yes would get exact answers in.
    looked: BTreeMap<SharedString, Option<Asks>>,
    is_answered: bool,
    looks: Vec<Task<()>>,
    /// While it is up.
    read: Option<Task<()>>,
    was_read: bool,
}

#[derive(Clone)]
struct Asks {
    root: PathBuf,
    path: SharedString,
    name: SharedString,
    around: Vec<String>,
}

impl ExactAsk {
    /// The person said yes or no in it.
    fn answered(&mut self) {
        *self = ExactAsk { page: self.page.take(), is_answered: true, ..ExactAsk::default() };
    }
}

impl Main {
    /// With each frame: a new page has a question of its own, and one that is up is on its way to be read.
    pub(super) fn ask_by_itself(&mut self, cx: &mut Context<Self>) {
        if self.peeking.by_itself.page != self.reading.detail_key {
            let page = self.reading.detail_key.clone();
            self.peeking.by_itself = ExactAsk { page, ..ExactAsk::default() };
        }
        self.look_for_a_tool(cx);
        let is_up = self.attended() && self.asks_in_front().is_some();
        let ask = &mut self.peeking.by_itself;
        match is_up {
            false => ask.read = None,
            true if ask.read.is_none() && !ask.was_read => self.wait_until_read(cx),
            true => {}
        }
    }

    /// Once for each file that comes to the front of a page, away from the window's thread.
    fn look_for_a_tool(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.code_to_ask_over() else { return };
        let ask = &self.peeking.by_itself;
        if ask.is_answered {
            return;
        }
        let Some(file) = self.file_asked_about(c) else { return };
        if ask.looked.contains_key(&file.path) {
            return;
        }
        let path = file.path.clone();
        let (Some(git), Some(session)) = (self.page_git(), self.detail_session()) else { return };
        let name: SharedString = session.repo.repo.clone().into();
        // What is asked on this page stays so for its other files.
        let is_open = ask.looked.values().any(Option::is_some);
        self.peeking.by_itself.looked.insert(path.clone(), None);
        let look = cx.background_executor().off(move || {
            let root = git().ok()?.root().to_path_buf();
            let t0 = std::time::Instant::now();
            let is_worth = match is_open {
                true => exact::would_answer(&root, &path),
                false => exact::is_worth_asking(&root, &path),
            };
            tracing::debug!(target: "murdock::timing", "worth asking {path} us={} is={is_worth}", t0.elapsed().as_micros());
            let around = is_worth.then(|| exact::around(&root))?;
            Some(Asks { root, path, name, around })
        });
        let look = cx.spawn(async move |this, cx| {
            let Some(asks) = look.await else { return };
            this.update(cx, |this, cx| {
                this.peeking.by_itself.looked.insert(asks.path.clone(), Some(asks));
                crate::frames::notify(cx);
            })
            .ok();
        });
        self.peeking.by_itself.looks.push(look);
    }

    fn file_asked_about<'a>(&self, c: &'a Change) -> Option<&'a FileEntry> {
        let file = self.reading.detail_view.current_file(c).and_then(|file| c.file_list.get(file));
        file.filter(|file| !matches!(file.status, FileStatus::Deleted))
    }

    /// Where the code has the page's whole height. A commit's stands among its words.
    fn code_to_ask_over(&self) -> Option<&Change> {
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        let has_it = self.code_in_front() && self.reading.detail_view.column != Column::Steps;
        has_it.then_some(c)
    }

    /// The question for the file in front, where nothing keeps it from being drawn.
    fn asks_in_front(&self) -> Option<&Asks> {
        let c = self.code_to_ask_over()?;
        let asks = self.peeking.by_itself.looked.get(&self.file_asked_about(c)?.path)?.as_ref();
        asks.filter(|_| self.has_room_to_ask(c))
    }

    fn wait_until_read(&mut self, cx: &mut Context<Self>) {
        self.peeking.by_itself.read = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(READ).await;
            this.update(cx, |this, cx| {
                let asks = this.asks_in_front().filter(|_| this.attended()).cloned();
                let ask = &mut this.peeking.by_itself;
                (ask.read, ask.was_read) = (None, asks.is_some());
                let Some(asks) = asks else { return };
                let keep = move || {
                    if let Err(e) = exact::was_asked(&asks.root) {
                        tracing::warn!(target: "murdock::ui", "keeping that it was asked: {e:#}");
                    }
                };
                cx.background_executor().off(keep).detach();
            })
            .ok();
        }));
    }

    /// Whether nothing else is in that corner: a comment with its buttons, lines that wait to be deleted, a word from the app,
    /// or the same question in the card on a name.
    fn has_room_to_ask(&self, c: &Change) -> bool {
        let view = &self.reading.detail_view;
        let across = view.code_handle(c).map_or(0., |code| {
            f32::from(code.0.borrow().base_handle.bounds().size.width) - CODE_LEFT - HUNK_WAYS
        });
        // grid: a title, three lines of words, or twice as many where they are cut short, and the buttons, with its air.
        let high = if across >= ASK_W { 9 } else { 14 };
        let sight = view.rows_in_sight(c);
        let under = sight.end.saturating_sub(high).max(sight.start)..sight.end + 2;
        let rows = self.reading.rows_in_front(c);
        let mut under = rows.iter().skip(under.start).take(under.len());
        across >= LEAST_W
            && view.struck.is_empty()
            && self.notices.toasts.is_empty()
            && !self.peeking.asks()
            && !under.any(|row| c.rows.get(*row).is_some_and(|row| row.boxed()))
    }

    pub(super) fn exact_ask(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let asks = self.asks_in_front()?;
        let title: SharedString = format!("{} in {}?", exact_click(), asks.name).into();
        let yes = button("exact-yes", "Turn on").outlined();
        let no = button("exact-no", "Not now")
            .tooltip("Not asked here again. Settings › Repositories turns it on");
        let (yes_to, no_to) = (asks.clone(), asks.clone());
        let ways = div()
            .flex()
            .items_center()
            .gap_2()
            .pt_1()
            .child(yes.on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| this.turn_on_exact(yes_to.clone(), cx)),
            ))
            .child(no.on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| this.not_now_exact(no_to.clone(), cx)),
            ));
        let card = raised(t)
            .id("exact-ask")
            .debug_selector(|| "exact-ask".into())
            .role(gpui::Role::Group)
            .aria_label(title.clone())
            .block_mouse_except_scroll()
            .w(px(ASK_W))
            .max_w_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_4()
            .child(div().typeset(t, Role::Label).child(crate::select::read(title)))
            .child(
                div()
                    .typeset(t, Role::SmallMuted)
                    .child(crate::select::read(exact::asks_in_short("This", &asks.around))),
            )
            .child(ways);
        let left = crate::page::explorer_w() + CODE_LEFT;
        let place = div().absolute().left(px(left)).right(px(HUNK_WAYS)).bottom(px(APART));
        Some(place.flex().justify_end().child(card))
    }

    fn turn_on_exact(&mut self, asks: Asks, cx: &mut Context<Self>) {
        self.peeking.by_itself.answered();
        tracing::info!(target: "murdock::ui", repo = %asks.name, "exact clicks are turned on");
        let Asks { root, path, name, around } = asks;
        let kept = cx.background_executor().off(move || {
            exact::allow(&root, &around)?;
            anyhow::Ok(Lang::of_path_in(&root, &path).map(|lang| (root, lang.name().to_string())))
        });
        let says = format!("{} is on in {name}", exact_click());
        self.after_an_answer(kept, says, cx, |this, opened, cx| {
            this.languages.clicked.extend(opened);
            this.catch_up_languages(Pace::Now, cx);
        });
    }

    fn not_now_exact(&mut self, Asks { root, name, .. }: Asks, cx: &mut Context<Self>) {
        self.peeking.by_itself.answered();
        tracing::info!(target: "murdock::ui", repo = %name, "exact clicks are not asked about again");
        let kept = cx.background_executor().off(move || exact::not_now(&root));
        let says = format!("Not asked in {name} again. Settings › Repositories turns it on");
        self.after_an_answer(kept, says, cx, |_, (), _| {});
    }

    fn after_an_answer<T: 'static>(
        &mut self,
        kept: Task<anyhow::Result<T>>,
        says: String,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        cx.spawn(async move |this, cx| {
            let kept = kept.await;
            this.update(cx, |this, cx| {
                match kept {
                    Ok(kept) => {
                        this.answer(says);
                        then(this, kept, cx);
                    }
                    Err(e) => {
                        // It is still open, maybe with other names in it.
                        this.peeking.by_itself = ExactAsk::default();
                        this.fail_with("save that", &e);
                    }
                }
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
        crate::frames::notify(cx);
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, size};
    use murdock_core::forge::{Comment, InlineAnchor};

    use super::*;
    use crate::app::detail::read::follows_writes::page_up;
    use crate::app::{Pane, keyboard::tests::as_the_window};
    use crate::change::Struck;
    use crate::change::tests::{comment, pr_change_of};
    use crate::theme::DIFF_ROW_H;

    const FILE: &str = "dir/a.rs";

    /// A file of short hunks, whose buttons are all over the page.
    fn hunks() -> String {
        let one = |n: u32| {
            let at = n * 40 + 1;
            format!("@@ -{at},2 +{at},3 @@\n line\n+added {n}\n line\n")
        };
        let all: String = (0..40).map(one).collect();
        format!("diff --git a/{FILE} b/{FILE}\n--- a/{FILE}\n+++ b/{FILE}\n{all}")
    }

    fn shows(main: &Entity<Main>, cx: &mut VisualTestContext, said: Vec<Comment>) {
        main.update_in(cx, |m, window, cx| {
            let key = m.reading.detail_key.clone().unwrap();
            let mut page = pr_change_of(&hunks(), said);
            page.pr = match m.reading.detail() {
                Some(Load::Ready(c)) => c.pr.clone(),
                _ => None,
            };
            m.settings = None;
            m.leave_field(window, cx);
            m.reading.set_pane(Pane::Files);
            m.deliver(&key, Ok(page), cx);
            let asks = Asks {
                // No folder, so what is pressed is kept nowhere.
                root: "/no/such/folder".into(),
                path: FILE.into(),
                name: "orders".into(),
                around: Vec::new(),
            };
            let looked = [(FILE.into(), Some(asks))].into();
            let page = m.reading.detail_key.clone();
            m.peeking.by_itself = ExactAsk { page, looked, ..ExactAsk::default() };
        });
        draws(main, cx);
    }

    fn draws(main: &Entity<Main>, cx: &mut VisualTestContext) {
        main.update(cx, |_, cx| crate::frames::notify(cx));
        cx.run_until_parked();
    }

    fn parts(cx: &mut VisualTestContext) -> Vec<(String, Bounds<Pixels>)> {
        let names = (0..160).flat_map(|row| {
            ["line-", "button expand-up-", "button expand-down-", "button expand-file-"]
                .map(|part| format!("{part}{row}"))
        });
        names.filter_map(|name| Some((name.clone(), cx.debug_bounds(name.leak())?))).collect()
    }

    /// In a window of any size it is inside the code, moves nothing, takes no key, and is on none of the code's buttons.
    #[test]
    fn the_card_moves_nothing_and_covers_no_button() {
        as_the_window(|cx: &mut TestAppContext| {
            let (main, cx, _, _, _dir) = page_up(cx);
            let mut came = 0;
            let sizes =
                [(1440., 900.), (1440., 911.), (1000., 700.), (760., 620.), (760., 633.), (560., 480.)];
            for (w, h) in sizes {
                cx.simulate_resize(size(px(w), px(h)));
                shows(&main, cx, Vec::new());
                let with = (parts(cx), cx.update(|window, cx| window.focused(cx)));
                let card = cx.debug_bounds("exact-ask");
                let ways = ["button exact-yes", "button exact-no"].map(|name| cx.debug_bounds(name));
                cx.simulate_keystrokes("escape");
                let stays = cx.debug_bounds("exact-ask");
                let looked = main.update(cx, |m, _| std::mem::take(&mut m.peeking.by_itself.looked));
                draws(&main, cx);
                assert!(cx.debug_bounds("exact-ask").is_none());
                let without = (parts(cx), cx.update(|window, cx| window.focused(cx)));
                assert_eq!(with, without, "{w} by {h}");
                assert!(with.0.iter().any(|(name, _)| name.starts_with("button expand-up-")), "{w} by {h}");
                main.update(cx, |m, _| m.peeking.by_itself.looked = looked);
                let Some(card) = card else { continue };
                came += 1;
                assert_eq!(stays, Some(card), "Escape is not for it");
                let code = Bounds::from_corners(gpui::point(px(0.), px(0.)), gpui::point(px(w), px(h)));
                assert!(card.is_contained_within(&code), "{w} by {h}: {card:?}");
                assert!(ways.iter().flatten().filter(|way| way.is_contained_within(&card)).count() == 2);
                for (name, at) in with.0.iter().filter(|(name, _)| name.starts_with("button")) {
                    assert!(!at.intersects(&card), "{w} by {h}: {name} at {at:?} is under {card:?}");
                }
            }
            assert!(came >= 5, "{came}");
        });
    }

    /// Whatever else can be pressed or read there goes first, and in a file that no yes helps there is none.
    #[test]
    fn the_card_gives_way() {
        as_the_window(|cx: &mut TestAppContext| {
            let (main, cx, _, _, _dir) = page_up(cx);
            cx.simulate_resize(size(px(1440.), px(900.)));
            fn is_up(main: &Entity<Main>, cx: &mut VisualTestContext) -> bool {
                draws(main, cx);
                cx.debug_bounds("exact-ask").is_some()
            }
            shows(&main, cx, Vec::new());
            assert!(is_up(&main, cx));
            let rows = f32::from(cx.debug_bounds("exact-ask").unwrap().top()) / DIFF_ROW_H;
            // The hunks have four rows each, and their second line is the one that is added.
            for (nth, is_under) in [(0, false), (rows as u32 / 4 + 1, true)] {
                let on = InlineAnchor::line(FILE, Some(nth * 40 + 2), None);
                shows(&main, cx, vec![comment(5, "why?", None, Some(on))]);
                assert_eq!(is_up(&main, cx), !is_under, "a comment on hunk {nth}");
            }
            shows(&main, cx, Vec::new());
            let struck = Struck { path: FILE.into(), no: 2, text: "added 0".into() };
            main.update(cx, |m, _| m.reading.detail_view.struck.insert(struck.clone()));
            assert!(!is_up(&main, cx), "lines wait to be deleted");
            main.update(cx, |m, _| m.reading.detail_view.struck.remove(&struck));
            assert!(is_up(&main, cx));
            main.update(cx, |m, _| m.answer("Copied"));
            assert!(!is_up(&main, cx), "the app says something");
            shows(&main, cx, Vec::new());
            main.update(cx, |m, _| {
                m.notices.toasts = Default::default();
                m.peeking.by_itself.looked.insert(FILE.into(), None);
            });
            assert!(!is_up(&main, cx), "a yes gets nothing in this file");
        });
    }

    /// Either way it is gone at once. What could not be kept is told, and the page may ask anew.
    #[test]
    fn an_answer_takes_the_card_away() {
        as_the_window(|cx: &mut TestAppContext| {
            let (main, cx, _, _, _dir) = page_up(cx);
            cx.simulate_resize(size(px(1440.), px(900.)));
            for way in ["button exact-yes", "button exact-no"] {
                shows(&main, cx, Vec::new());
                let at = cx.debug_bounds(way).unwrap().center();
                cx.simulate_click(at, Default::default());
                cx.run_until_parked();
                draws(&main, cx);
                assert!(cx.debug_bounds("exact-ask").is_none(), "{way}");
                main.update(cx, |m, _| {
                    assert!(!m.notices.toasts.is_empty() && !m.peeking.by_itself.is_answered, "{way}");
                    m.notices.toasts = Default::default();
                });
            }
            shows(&main, cx, Vec::new());
            main.update(cx, |m, _| m.peeking.by_itself.answered());
            draws(&main, cx);
            assert!(cx.debug_bounds("exact-ask").is_none(), "it comes back on the page");
        });
    }

    /// Found by review: it was counted where it had been up for a moment, and on a commit's page, which never has it.
    #[test]
    fn it_counts_once_it_was_up_for_all_of_three_seconds() {
        as_the_window(|cx: &mut TestAppContext| {
            let (main, cx, _, _, _dir) = page_up(cx);
            cx.simulate_resize(size(px(1440.), px(900.)));
            main.update(cx, |m, _| m.window.window_active = true);
            fn after(secs: f32, main: &Entity<Main>, cx: &mut VisualTestContext) -> bool {
                cx.executor().advance_clock(READ.mul_f32(secs / 3.));
                draws(main, cx);
                main.read_with(cx, |m, _| m.peeking.by_itself.was_read)
            }
            shows(&main, cx, Vec::new());
            assert!(!after(2., &main, cx));
            main.update(cx, |m, _| m.reading.set_pane(Pane::Overview));
            assert!(!after(0.5, &main, cx));
            main.update(cx, |m, _| m.reading.set_pane(Pane::Files));
            assert!(!after(0.1, &main, cx) && !after(2., &main, cx), "it was away meanwhile");
            assert!(after(1.1, &main, cx));
            shows(&main, cx, Vec::new());
            main.update(cx, |m, _| m.reading.detail_view.column = Column::Steps);
            assert!(!after(4., &main, cx) && cx.debug_bounds("exact-ask").is_none());
        });
    }
}
