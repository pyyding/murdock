//! The page's word that its new title or description waits for the push (`review::words`), and the two texts beside
//! each other.

use super::{DetailKey, Load, Main, detail::read::text_link, runner::OpSpec, toasts::ToastAct};
use crate::change::Change;
use crate::select;
use crate::theme::Theme;
use crate::typo::{Role, Typeset};
use crate::ui::{DialogWidth, Modal, Tips, Tone, button, dialog, modal};
use gpui::prelude::*;
use gpui::{ClickEvent, Context, Div, HighlightStyle, Hsla, div, px};
use murdock_core::review::words::{self, Beside, Seen, Unsent};
use murdock_core::stack::PrField;
use murdock_core::text::capital;

/// What a press does with the text that waits.
#[derive(Clone, Copy, PartialEq)]
enum Do {
    Send,
    /// Over what somebody else wrote.
    Mine,
}

impl Main {
    pub(super) fn waiting_band(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let u = c.words.as_ref()?;
        let tone = if u.changed() || !u.open { Tone::Warning } else { Tone::Accent };
        let link =
            |id, says, tip| text_link(t, id, says, None).role(gpui::Role::Button).aria_label(says).tip(tip);
        let row = div().flex().flex_wrap().items_center().gap_x_4().gap_y_1();
        let row = row.child(
            link(
                "words-compare",
                if u.changed() { "Compare" } else { "See what changed" },
                "Both texts beside each other",
            )
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_words(cx))),
        );
        let row = match (u.changed(), u.open) {
            (_, false) => row.child(
                link("words-discard", "Discard", "Throws away the text that waits here")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.drop_words(cx))),
            ),
            (true, _) => row
                .child(
                    link("words-mine", "Use mine", "Yours takes the place of what the host has")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.put_words(Do::Mine, cx))),
                )
                .child(
                    link("words-theirs", "Keep theirs", "Throws away yours, which waits here")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.drop_words(cx))),
                ),
            (false, _) => row
                .child(
                    link(
                        "words-send",
                        "Send now",
                        "Reviewers see it at once, before the commits it is about",
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.put_words(Do::Send, cx))),
                )
                .child(
                    link("words-discard", "Discard", "Back to what reviewers see")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.drop_words(cx))),
                ),
        };
        Some(
            div()
                .debug_selector(|| "words".into())
                .flex()
                .flex_col()
                .gap_1()
                .px_3()
                .py_2()
                .mt_2()
                .rounded_lg()
                .bg(tone.tint(t))
                .typeset(t, Role::Body)
                .child(select::read(u.says()))
                .child(row),
        )
    }

    fn new_words(&self) -> Option<(&DetailKey, &Unsent)> {
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        Some((self.reading.detail_key.as_ref()?, c.words.as_ref()?))
    }

    /// The texts whose two versions are open: gone once nothing waits, or its page is left.
    pub(super) fn words_shown(&self) -> Option<&Unsent> {
        let (key, words) = self.new_words()?;
        (self.running.words.as_ref() == Some(key)).then_some(words)
    }

    pub(super) fn open_words(&mut self, cx: &mut Context<Self>) {
        self.running.words = self.new_words().map(|(key, _)| key.clone());
        crate::frames::notify(cx);
    }

    pub(super) fn close_words(&mut self, cx: &mut Context<Self>) {
        self.running.words = None;
        crate::frames::notify(cx);
    }

    fn put_words(&mut self, how: Do, cx: &mut Context<Self>) {
        let (Some((key, u)), Some(session), Some(repo)) =
            (self.new_words(), self.detail_session(), self.reading.detail_repo())
        else {
            return;
        };
        let (key, id, u) = (key.clone(), u.id, u.clone());
        self.running.words = None;
        let what = format!("sending the new {} of #{id}", u.what());
        self.run_op(
            OpSpec::on_pr(repo, id, "pr-text", what),
            move || {
                let (git, forge) = (key.git(&session)?, session.forge.as_ref());
                let went = match how {
                    Do::Send => words::send(&git, forge, id)?,
                    Do::Mine => {
                        let seen: Vec<Seen> = u
                            .asks()
                            .into_iter()
                            .map(|(field, w)| Seen { field, mine: &w.text, host: &w.host })
                            .collect();
                        let pr = forge.get_pr(id)?;
                        words::use_mine(&git, forge, &pr, &seen)?
                    }
                };
                Ok(went.map(|w| w.lines().join(". ")))
            },
            move |this, result, cx| {
                match result {
                    Ok(Some(said)) => this.answer(said),
                    Ok(None) => this.answer("Yours goes out when you push"),
                    Err(e) => this.fail_with("send the new text", &e),
                }
                this.reload_detail(cx);
                this.after_write(repo, true, cx);
            },
            cx,
        );
    }

    /// Throws away what waits here, or of two texts mine. The line that says so gives it back.
    fn drop_words(&mut self, cx: &mut Context<Self>) {
        let (Some((key, u)), Some(session), Some(repo)) =
            (self.new_words(), self.detail_session(), self.reading.detail_repo())
        else {
            return;
        };
        let (key, id, open) = (key.clone(), u.id, u.open);
        let gone: Vec<(PrField, String)> = u.asks().into_iter().map(|(f, w)| (f, w.text.clone())).collect();
        self.running.words = None;
        let (texts, page) = (gone.clone(), key.clone());
        self.run_op(
            OpSpec::on_pr(repo, id, "pr-text", format!("throwing away the new text of #{id}")),
            move || {
                let seen: Vec<Seen> =
                    texts.iter().map(|(field, mine)| Seen { field: *field, mine, host: "" }).collect();
                words::discard(&page.git(&session)?, session.forge.as_ref(), id, &seen)
            },
            move |this, result, cx| {
                match result {
                    Ok(()) => {
                        for (field, text) in gone {
                            let act = match open {
                                true => ToastAct::RestoreEdit { key: key.clone(), field, text },
                                false => ToastAct::CopyTyped(text),
                            };
                            this.warn(
                                format!("The new {} of #{id} was thrown away", field.label()),
                                Some(act),
                            );
                        }
                    }
                    Err(e) => this.fail_with("throw away the new text", &e),
                }
                this.reload_detail(cx);
                this.after_write(repo, false, cx);
            },
            cx,
        );
    }

    pub(super) fn words_modal(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Modal> {
        if !self.draws_layer(super::Layer::Words, cx) {
            return None;
        }
        let up = self.words_shown();
        let u = &*self.running.words_drawn.shows(up.is_some(), || up.cloned())?;
        let texts = u.asks();
        let one = texts.len() == 1;
        let act = |id, says, run: fn(&mut Self, &mut Context<Self>)| {
            button(id, says).small().on_click(cx.listener(move |this, _: &ClickEvent, _, cx| run(this, cx)))
        };
        let close = act("words-close", "Close", |this, cx| this.close_words(cx))
            .outlined()
            .answers()
            .shortcut("back");
        let card = dialog("words", DialogWidth::Wide)
            .title(format!("The new {} of #{}", u.what(), u.id))
            .about(u.says())
            .child(columns(
                div().typeset(t, Role::SmallMuted).child(select::label("What reviewers see")),
                div().typeset(t, Role::SmallMuted).child(select::label("Yours, waiting here")),
            ))
            .children(texts.into_iter().map(|(field, w)| {
                let name = (!one)
                    .then(|| div().typeset(t, Role::Label).child(select::label(capital(field.label()))));
                div().flex().flex_col().children(name).children(w.beside().iter().map(|row| line(row, t)))
            }))
            .action(close);
        let card = match (u.changed(), u.open) {
            (_, false) => card.action(act("words-drop", "Discard", |this, cx| this.drop_words(cx))),
            (true, _) => card
                .action(act("words-keep", "Keep theirs", |this, cx| this.drop_words(cx)).outlined())
                .action(act("words-use", "Use mine", |this, cx| this.put_words(Do::Mine, cx)).primary()),
            (false, _) => card
                .action(act("words-drop", "Discard", |this, cx| this.drop_words(cx)).outlined())
                .action(act("words-go", "Send now", |this, cx| this.put_words(Do::Send, cx)).primary()),
        };
        Some(
            modal(t, card.draw(t), crate::layer::INTERRUPT)
                .shuts(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| this.close_words(cx))),
        )
    }
}

fn columns(left: Div, right: Div) -> Div {
    div().flex().gap_2().child(left.flex_1().min_w_0()).child(right.flex_1().min_w_0())
}

/// One line of both: a changed one on its colour, with the words that changed on a stronger one.
fn line(row: &Beside, t: &Theme) -> Div {
    let differs = row.differs();
    let side = |text: &Option<String>, marks: &[std::ops::Range<usize>], ground: Hsla, word: Hsla| {
        let cell = div().px_2().rounded_sm().typeset(t, Role::Body).min_h(px(LINE));
        let Some(text) = text else { return cell };
        let lit = HighlightStyle { background_color: Some(word), ..Default::default() };
        let marks = marks.iter().map(|r| (r.clone(), lit)).collect();
        cell.when(differs, |d| d.bg(ground)).child(select::read(text.clone()).coloured(marks))
    };
    columns(
        side(&row.host, &row.host_marks, t.diff_removed_bg, t.diff_removed_word),
        side(&row.mine, &row.mine_marks, t.diff_added_bg, t.diff_added_word),
    )
}

/// grid: an empty line is as tall as one of the body.
const LINE: f32 = 20.;

#[cfg(test)]
mod tests {
    use crate::app::{
        Layer, Load, Main, keyboard::tests::as_the_window, line_written_on::git, ops::asked_merge_wiring,
    };
    use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};
    use murdock_core::{
        forge::{
            Forge as _,
            fake::{FakeForge, opens},
        },
        review::words,
        stack::PrField::{self, Description, Title},
    };
    use std::sync::Arc;

    struct Page<'a> {
        main: Entity<Main>,
        cx: &'a mut VisualTestContext,
        fake: Arc<FakeForge>,
        id: u64,
        dir: tempfile::TempDir,
    }

    impl<'a> Page<'a> {
        /// The page of my own pull request, whose newest commit is not pushed.
        fn up(cx: &'a mut TestAppContext) -> Self {
            let (main, cx, fake, _, dir) = asked_merge_wiring::window(cx);
            let of = asked_merge_wiring::stacked_here(&dir, &["mine"]);
            let bare = dir.path().join("origin.git");
            let sh = |args: &[&str]| git(dir.path(), args, "");
            sh(&["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
            sh(&["remote", "add", "origin", bare.to_str().unwrap()]);
            sh(&["push", "-q", "origin", "main", "mine"]);
            let id = fake.create_pr(&opens("mine", "main")).unwrap().id;
            fake.update_pr_text(id, Some("What they see"), Some("What they see")).unwrap();
            fake.set_source_commit("mine", &of.rev_parse("mine").unwrap());
            let mut page = Self { main, cx, fake, id, dir };
            page.commits();
            page.cx.update(|window, _| window.activate_window());
            page.main.update(page.cx, |m, cx| {
                m.settings = None;
                m.open_pr(0, id, cx);
            });
            page.settles();
            page
        }

        fn commits(&self) {
            let who = ["-c", "user.name=T", "-c", "user.email=t@example.com"];
            let commit = ["commit", "-q", "--allow-empty", "-m", "more"];
            git(self.dir.path(), &[&who[..], &commit].concat(), "");
        }

        fn settles(&mut self) {
            for _ in 0..500 {
                self.cx.run_until_parked();
                let done = self.main.read_with(self.cx, |m, _| {
                    !m.ops.any_of(|_| true)
                        && m.reading.rereading.is_none()
                        && matches!(m.reading.detail(), Some(Load::Ready(_)))
                });
                if done {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("it never settles");
        }

        fn writes(&mut self, field: PrField, text: &str) {
            self.main.update_in(self.cx, |m, window, cx| {
                m.open_pr_edit(field, window, cx);
                m.editing.pr_edit.as_ref().unwrap().input.update(cx, |f, cx| f.set_text(text, cx));
                m.save_pr_edit(window, cx);
            });
            self.settles();
        }

        fn band(&mut self) -> Option<String> {
            self.main.read_with(self.cx, |m, _| m.new_words().map(|(_, u)| u.says()))
        }

        fn shows(&mut self) -> (String, String) {
            self.main.read_with(self.cx, |m, _| match m.reading.detail() {
                Some(Load::Ready(c)) => (c.title().to_string(), c.description.trim().to_string()),
                _ => panic!("no page"),
            })
        }

        fn host(&self) -> (String, String) {
            let pr = self.fake.get_pr(self.id).unwrap();
            (pr.title.clone(), pr.written().to_string())
        }
    }

    fn both(a: &str, b: &str) -> (String, String) {
        (a.into(), b.into())
    }

    fn waits(cx: &mut TestAppContext) {
        let mut p = Page::up(cx);
        assert_eq!(p.band(), None);
        p.writes(Description, "What the new commit does");
        let says = "Reviewers don’t see this description yet. It goes out when you push.";
        assert_eq!(p.band().as_deref(), Some(says));
        assert_eq!(p.shows(), both("What they see", "What the new commit does"));
        assert_eq!(p.host(), both("What they see", "What they see"));
        assert!(p.cx.debug_bounds("words").is_some(), "it stands on the page");

        p.main.update(p.cx, |m, cx| m.open_words(cx));
        p.cx.run_until_parked();
        p.main.read_with(p.cx, |m, _| assert!(m.top_layer() == Some(Layer::Words)));
        p.main.update(p.cx, |m, cx| m.put_words(super::Do::Send, cx));
        p.settles();
        assert_eq!(p.host(), both("What they see", "What the new commit does"));
        assert_eq!(p.band(), None);
        p.main.read_with(p.cx, |m, _| assert!(m.top_layer().is_none(), "with nothing left, it closed"));
    }

    #[test]
    fn a_new_description_waits_on_its_page_and_can_go_now() {
        as_the_window(waits);
    }

    fn two(cx: &mut TestAppContext) {
        let mut p = Page::up(cx);
        p.writes(Description, "Mine");
        p.fake.update_pr_text(p.id, None, Some("Theirs")).unwrap();
        p.main.update(p.cx, |m, cx| {
            m.repos[0].session.forge.invalidate_pr(p.id);
            m.reload_detail(cx);
        });
        p.settles();
        let says = "Somebody changed the description after you wrote yours. Yours stays here.";
        assert_eq!(p.band().as_deref(), Some(says));
        p.main.update(p.cx, |m, cx| m.put_words(super::Do::Mine, cx));
        p.settles();
        assert_eq!(p.host().1, "Theirs", "mine goes with the push");
        p.main.update(p.cx, |m, cx| m.drop_words(cx));
        p.settles();
        assert_eq!((p.band(), p.shows().1), (None, "Theirs".into()));
        let offers = |m: &Main| m.notices.toasts.read(|t| t.action.as_ref().map(|a| a.label()));
        let given = p.main.read_with(p.cx, |m, _| offers(m));
        assert!(!given.is_empty(), "what was thrown away can be had again");
    }

    #[test]
    fn of_two_texts_a_person_picks_one() {
        as_the_window(two);
    }

    /// A click beside the title, with something typed: it is not sent, and it is not lost.
    fn left(cx: &mut TestAppContext) {
        let mut p = Page::up(cx);
        let open = |p: &mut Page, text: Option<&str>| {
            p.main.update_in(p.cx, |m, window, cx| {
                m.open_pr_edit(Title, window, cx);
                if let Some(text) = text {
                    m.editing.pr_edit.as_ref().unwrap().input.update(cx, |f, cx| f.set_text(text, cx));
                }
            });
            p.cx.run_until_parked();
            p.main.update_in(p.cx, |m, window, cx| m.leave_field(window, cx));
            p.settles();
            p.main.read_with(p.cx, |m, cx| m.editing.pr_edit.as_ref().map(|e| e.text(cx)))
        };
        let before = p.fake.calls("update_pr_text");
        assert_eq!(open(&mut p, None), None, "with nothing typed it closes");
        assert_eq!(open(&mut p, Some("Half a ti")).as_deref(), Some("Half a ti"));
        assert_eq!((p.fake.calls("update_pr_text"), p.band()), (before, None));
        let save = p.cx.debug_bounds("button title-save").expect("its button stands beside it");
        p.cx.simulate_click(save.center(), Modifiers::none());
        p.settles();
        assert_eq!((p.shows().0.as_str(), p.host().0.as_str()), ("Half a ti", "What they see"));
    }

    #[test]
    fn leaving_the_title_sends_nothing() {
        as_the_window(left);
    }

    /// With the title half typed, the key that closes the tab gives the text back for as long as nobody answers.
    fn closed(cx: &mut TestAppContext) {
        let mut p = Page::up(cx);
        p.cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
        let typed = |p: &Page| p.main.read_with(p.cx, |m, cx| m.editing.pr_edit.as_ref().map(|e| e.text(cx)));
        p.main.update_in(p.cx, |m, window, cx| {
            m.open_pr_edit(Title, window, cx);
            m.editing.pr_edit.as_ref().unwrap().input.update(cx, |f, cx| f.set_text("Half a ti", cx));
        });
        p.settles();
        let (windows, sent) = (p.cx.windows().len(), p.fake.calls("update_pr_text"));
        p.cx.simulate_keystrokes("secondary-w");
        p.cx.run_until_parked();
        assert!(p.main.read_with(p.cx, |m, _| m.tabs.is_empty()));
        assert_eq!((p.cx.windows().len(), typed(&p)), (windows, None));
        p.cx.executor().advance_clock(std::time::Duration::from_secs(120));
        p.cx.run_until_parked();
        let gives = p.main.read_with(p.cx, |m, _| m.notices.toasts.read(|t| t.action.clone()));
        let gives = gives.into_iter().find(|a| matches!(a, crate::app::toasts::ToastAct::RestoreEdit { .. }));
        p.main.update_in(p.cx, |m, window, cx| m.toast_act(gives.expect("it is offered"), window, cx));
        p.settles();
        assert_eq!(typed(&p).as_deref(), Some("Half a ti"), "and stands in its editor again");
        assert_eq!(p.fake.calls("update_pr_text"), sent);
    }

    #[test]
    fn closing_the_tab_gives_a_typed_title_back() {
        as_the_window(closed);
    }

    /// The commits went up some other way and somebody added one: there is nothing to push, and the text still goes.
    fn behind(cx: &mut TestAppContext) {
        let mut p = Page::up(cx);
        p.writes(Description, "Mine");
        p.commits();
        let sh = |args: &[&str]| git(p.dir.path(), args, "");
        sh(&["push", "-q", "origin", "mine"]);
        sh(&["reset", "-q", "--hard", "HEAD~1"]);
        let head = p.main.read_with(p.cx, |m, _| m.page_git().unwrap())().unwrap();
        p.fake.set_source_commit("mine", &head.rev_parse("origin/mine").unwrap());
        p.main.update(p.cx, |m, cx| {
            m.repos[0].session.forge.invalidate_pr(p.id);
            m.reload_detail(cx);
        });
        p.settles();
        let mine = murdock_core::forge::PullRequest { author_is_me: true, ..p.fake.pr("mine") };
        let mut row = murdock_core::stack::of_pull_request(&mine, "main");
        (row.facts.host_only, row.facts.local, row.facts.on_origin) = (false, true, true);
        (row.facts.remote_changed, row.facts.behind_origin) = (true, 1);
        murdock_core::stack::state::restate(&mut row);
        p.main.update(p.cx, |m, cx| {
            crate::app::detail::read::follows_writes::lists(m, vec![row], Some(mine));
            crate::frames::notify(cx);
        });
        p.cx.run_until_parked();
        assert!(p.cx.debug_bounds("button pull").is_some());
        for push in ["button push", "button push-over"] {
            assert!(p.cx.debug_bounds(push).is_none(), "{push}");
        }
        assert!(p.cx.debug_bounds("words").is_some(), "the way out for the text stands on the page");
        let says = "Reviewers don’t see this description yet. The commits are pushed already.";
        assert_eq!(p.band().as_deref(), Some(says));
        p.main.update(p.cx, |m, cx| m.put_words(super::Do::Send, cx));
        p.settles();
        assert_eq!((p.host().1.as_str(), p.band()), ("Mine", None));
    }

    #[test]
    fn a_text_that_waits_can_go_where_there_is_nothing_to_push() {
        as_the_window(behind);
    }

    /// The page read a teammate's text under the open editor.
    fn under(cx: &mut TestAppContext) {
        let mut p = Page::up(cx);
        p.main.update_in(p.cx, |m, window, cx| {
            m.open_pr_edit(Description, window, cx);
            m.editing.pr_edit.as_ref().unwrap().input.update(cx, |f, cx| f.set_text("Mine", cx));
        });
        p.fake.update_pr_text(p.id, None, Some("Theirs")).unwrap();
        p.main.update(p.cx, |m, cx| {
            m.repos[0].session.forge.invalidate_pr(p.id);
            m.reload_detail(cx);
        });
        p.settles();
        assert_eq!(p.shows().1, "Theirs");
        p.main.update_in(p.cx, |m, window, cx| m.save_pr_edit_as(true, window, cx));
        p.settles();
        assert_eq!(p.host().1, "Theirs");
        assert!(p.band().unwrap().starts_with("Somebody changed the description"));
    }

    #[test]
    fn a_text_read_under_the_editor_is_not_written_over() {
        as_the_window(under);
    }

    /// Written from a terminal while its page is open.
    fn outside(cx: &mut TestAppContext) {
        let mut p = Page::up(cx);
        let session = p.main.read_with(p.cx, |m, _| m.repos[0].session.clone());
        p.main.update(p.cx, |m, _| m.repos[0].read.stamp = session.repo_stamp());
        let git = p.main.read_with(p.cx, |m, _| m.page_git().unwrap())().unwrap();
        let edit =
            words::Edit { field: Description, text: "By an agent", read: &[], now: false, cwd: p.dir.path() };
        words::write(&git, session.forge.as_ref(), p.id, &edit, &mut |_| ()).unwrap();
        let looks = |p: &mut Page| {
            let seen = p.main.update(p.cx, |m, _| m.watch_probe()).look();
            p.main.update(p.cx, |m, cx| m.watched(seen, cx));
            let reads = p.main.read_with(p.cx, |m, _| m.reading.rereading.is_some());
            p.settles();
            reads
        };
        assert!(looks(&mut p));
        assert_eq!(p.shows().1, "By an agent");
        assert!(!looks(&mut p), "read once, not at every look");
    }

    #[test]
    fn a_text_written_outside_shows_on_the_open_page() {
        as_the_window(outside);
    }
}
