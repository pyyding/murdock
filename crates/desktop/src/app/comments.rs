use super::Main;
use crate::select;
use crate::typo::{Role, Size, Typeset};
use crate::{
    change::{Change, DiffRow, Show, Thread},
    moved::Moved,
    theme::Theme,
    ui::{button, meta},
};
use gpui::prelude::*;
use gpui::{ClickEvent, Context, Div, Stateful, div, px};

const ROW_H: f32 = 36.;

impl Main {
    pub(super) fn fit_boxes(&mut self) {
        let Some((c, view)) = self.reading.front_mut() else { return };
        let Some(at) = c.fit_boxes() else { return };
        view.rows_refit(c, &at);
        let row = |r: &mut usize| *r = at.get(*r).copied().unwrap_or(0);
        let both = |p: &mut (usize, usize)| {
            row(&mut p.0);
            row(&mut p.1);
        };
        self.code.lines.iter_mut().for_each(both);
        self.code.drag.iter_mut().for_each(both);
        self.code.at.iter_mut().for_each(row);
        self.code.hovered_line = None;
        self.code.link_over = None;
        if self.code.selected_rows().is_some() {
            self.code.selection = None;
        }
        self.place_composer();
    }

    pub(super) fn rows_moved(&mut self, before: &[DiffRow]) {
        let Some((c, _)) = self.reading.front() else { return };
        if !std::ptr::eq(before, c.rows.as_slice()) {
            self.code.rows_moved(&Moved::laid(before, c));
        }
    }

    /// Every thread under the page's text, by file, and the field for another.
    pub(super) fn threads_under(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        c.pr.as_ref()?;
        let all = self.reading.threads(c);
        let field = div()
            .rounded_lg()
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .overflow_hidden()
            .child(self.composer_in_box(t, cx).unwrap_or_else(|| self.comment_field(t, cx)));
        let list = div().relative().flex().flex_col().type_size(Size::Small);
        if all.is_empty() {
            return Some(list.children(self.loose_drafts(c, t, cx)).child(field));
        }
        let on = self.reading.threads_shown();
        let count = |show: Show| all.iter().filter(|th| show.takes(th)).count();
        let filters = Show::EACH.map(|each| (each, count(each))).into_iter();
        let filters = filters.filter(|(each, n)| *n > 0 || *each == on || *each == Show::All);
        let filters = filters.map(|(each, n)| {
            button(each.name(), format!("{} {n}", each.name()))
                .small()
                .selected(each == on)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.show_threads(each, cx)))
        });
        let head = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().type_size(Size::Body).text_color(t.text).child(select::label("Threads")))
            .child(meta(t, format!("{} open", count(Show::Open))))
            .child(div().flex_1())
            .child(div().flex().gap_1().children(filters));
        let (rows, n) = self.thread_rows(Some(c), &all, t, cx);
        let none = (n == 0)
            .then(|| div().py_3().typeset(t, Role::SmallFaint).child(select::label("No matching threads.")));
        // grid: a row keeps its own padding and stands out by it, so its words are flush with the text.
        let flush = div().flex().flex_col().mx(px(-12.));
        let drafts = self.loose_drafts(c, t, cx);
        Some(
            list.child(head)
                .child(flush.children(rows).children(drafts))
                .children(none)
                .child(div().pt_4().child(field)),
        )
    }

    pub(super) fn opened_thread(
        &self,
        c: &Change,
        (nth, th): (usize, &Thread),
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(("thread-opened", th.id as usize))
            .debug_selector(move || format!("thread-{nth}"))
            .relative()
            .px_3()
            .py_2()
            .child(self.scrolled_to_card())
            .child(self.stands_on_page(th))
            .child(self.thread_flat(c, (nth, th), t, cx))
    }

    fn comment_field(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let says = "Write a comment…";
        let field = div()
            .id("write-comment")
            .debug_selector(|| "write-comment".into())
            .role(gpui::Role::Button)
            .aria_label(says)
            .flex()
            .h(px(ROW_H))
            .px_3()
            .items_center()
            .text_color(t.text_placeholder)
            .cursor_text()
            .hover(|s| s.bg(t.ghost_hover))
            .child(says);
        let field = crate::ui::control(t, field).named(gpui::Role::Button, Some(says.into()));
        div().child(
            field.on_click(
                cx.listener(|this, _: &ClickEvent, window, cx| this.open_composer(None, window, cx)),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        Load, Main, Pane, Read,
        detail::read::follows_writes::page_up,
        keyboard::tests::{Still, as_the_window},
        tabs::DetailKey,
    };
    use crate::app::film::Spot;
    use crate::change::{Change, DiffRow, Stage, tests::pr_change_of};
    use gpui::{Context, TestAppContext, VisualTestContext, Window, px, size};
    use murdock_core::forge::{AsOf, Comment, Forge as _, InlineAnchor, NewComment, fake::FakeForge};
    use murdock_core::review::{
        drafts::Place,
        pending::{PENDING_ID_BASE, PendingComments},
    };
    use std::sync::Arc;

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Where {
        /// On a line of the code.
        Code,
        /// In the threads under the page's text.
        Page,
    }

    #[derive(Debug, Clone, Copy)]
    struct Says {
        on: Where,
        reply: bool,
        /// The thread it is in was opened while it was sent.
        opened: bool,
        /// The page was read again, whole, while it was sent.
        reread: bool,
    }

    const LINE: u32 = 30;
    const BODY: &str = "First words.\n\n- one\n- two";

    fn theirs(fake: &FakeForge, id: u64) -> Vec<Comment> {
        fake.comments(id).unwrap()
    }

    fn change(comments: Vec<Comment>, fake: &FakeForge, id: u64) -> Change {
        let lines: String = (1..=80).map(|n| format!("+line {n}\n")).collect();
        let head = "diff --git a/dir/a.rs b/dir/a.rs\n--- a/dir/a.rs\n+++ b/dir/a.rs\n@@ -0,0 +1,80 @@\n";
        let mut c = pr_change_of(&format!("{head}{lines}"), comments);
        c.pr = Some(fake.get_pr(id).unwrap());
        let source = c.source.as_mut().unwrap();
        (source.me, source.read_at) = (fake.signs_as(), Some("abc123".into()));
        source.comments_as_of = AsOf::asked();
        source.comments_asked = source.comments_as_of;
        c
    }

    /// Held for a review, on the line and on the change: they stand after what the host has.
    fn held() -> Vec<Comment> {
        let one = |n: u64, inline| Comment {
            id: PENDING_ID_BASE + n,
            author: "me".into(),
            author_is_me: true,
            body: "Held.".into(),
            inline,
            pending: true,
            ..Default::default()
        };
        vec![one(0, Some(InlineAnchor::line("dir/a.rs", Some(LINE), None))), one(1, None)]
    }

    fn read(m: &Main) -> &Change {
        match m.reading.detail() {
            Some(Load::Ready(c)) => c,
            _ => panic!("the page is up"),
        }
    }

    /// The rows as they are laid: all of what is read in them but whose it is at the host, and when.
    fn laid(c: &Change) -> Vec<String> {
        let says = |r: &DiffRow| match r {
            DiffRow::Comment { by, depth, at, .. } => format!("{} {depth} {at:?}", by.author),
            DiffRow::CommentFoot { head, at, .. } => format!("foot of {head} {at:?}"),
            r => format!("{:?} {:?}", std::mem::discriminant(r), crate::change::row_text(r)),
        };
        c.rows.iter().map(says).collect()
    }

    fn named(name: String) -> &'static str {
        Box::leak(name.into_boxed_str())
    }

    fn draws(cx: &mut VisualTestContext) {
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn sent(m: &Main) -> usize {
        let is = |r: &DiffRow| matches!(r, DiffRow::Comment { id, .. } if Stage::of(*id) == Stage::Sending);
        read(m).rows.iter().position(is).expect("it is shown at once")
    }

    /// The law: from the press on, a comment stands where it will stay, at the size it will have, and so does all
    /// round it. The host's answer and the read after it move nothing.
    fn stays(cx: &mut TestAppContext, says: Says) {
        let (main, cx, fake, id, _dir) = page_up(cx);
        let on = |line| Some(InlineAnchor::line("dir/a.rs", Some(line), None));
        fake.comment_as("bo", id, "On the change.", None);
        let first = fake.comment_as("bo", id, "On the line.", on(LINE));
        fake.comment_as("bo", id, "Under it.", on(LINE + 2));
        let key = DetailKey::Pr { repo: 0, id };
        main.update(cx, |m, cx| {
            m.settings = None;
            m.reading.detail_key = Some(key.clone());
            m.reading.detail = Some(Read::new());
            let c = change(theirs(&fake, id).into_iter().chain(held()).collect(), &fake, id);
            m.deliver(&key, Ok(c), cx);
            m.reading.set_pane(if says.on == Where::Code { Pane::Files } else { Pane::Overview });
        });
        cx.simulate_resize(size(px(1440.), px(700.)));
        cx.run_until_parked();
        let line = main.read_with(cx, |m, _| {
            let at = |r: &DiffRow| matches!(r, DiffRow::Line { new_no: Some(LINE), .. });
            read(m).rows.iter().position(at).unwrap()
        });
        main.update_in(cx, |m, window, cx| {
            if says.on == Where::Code {
                m.goto_row(line, cx);
            }
            let row = match (says.reply, says.on) {
                (true, _) => read(m).row_of(first.id),
                (false, Where::Code) => Some(line),
                (false, _) => None,
            };
            if says.reply && says.on != Where::Code {
                m.open_thread(first.id, cx);
            }
            m.open_composer(row, window, cx);
        });
        cx.run_until_parked();
        main.update(cx, |m, cx| {
            let field = m.composer.as_ref().expect("it is being written").input.clone();
            field.update(cx, |f, cx| f.set_text(BODY, cx));
        });
        cx.run_until_parked();
        main.update_in(cx, |m, window, cx| m.post_comment(window, cx));
        if says.opened {
            main.update(cx, |m, cx| {
                let Some(DiffRow::Comment { id, .. }) = read(m).rows.get(sent(m)) else { unreachable!() };
                let id = *id;
                m.open_thread(id, cx);
            });
        }
        // A frame finds how far the page scrolls now, and the next one stands there.
        (0..2).for_each(|_| draws(cx));
        let (mine, laid_first) = main.read_with(cx, |m, _| (sent(m), laid(read(m))));
        let rows = main.read_with(cx, |m, _| read(m).rows.clone());
        let mut parts = Vec::new();
        if says.on == Where::Code {
            let foot = (mine..rows.len()).find(|r| matches!(rows[*r], DiffRow::CommentFoot { .. }));
            let foot = foot.expect("its thread is answered from here");
            let under = (foot..rows.len()).find(|r| matches!(rows[*r], DiffRow::Line { .. })).unwrap();
            parts.push(format!("line-{line}"));
            parts.push(format!("line-{under}"));
            parts.extend(["reply", "resolve", "copy"].map(|b| format!("button {b}-thread-{foot}")));
        }
        if says.on == Where::Page {
            parts.push("write-comment".into());
            let n = main.read_with(cx, |m, _| m.reading.threads(read(m)).len());
            parts.extend((0..n).map(|n| format!("thread-{n}")));
            parts.extend(["All", "Open"].map(|b| format!("button {b}")));
        }
        let read_whole = says.reply || says.opened;
        if says.on == Where::Code || read_whole {
            parts.push(format!("button more-own-{mine}"));
        }
        if says.on == Where::Page && read_whole {
            parts.push("button thread-close".into());
        }
        let parts: Vec<_> = parts.into_iter().map(named).collect();
        let mut still = Still::of(&parts);
        let scrolled = |m: &Main| {
            let view = &m.reading.detail_view;
            let code = view.code_handle(read(m)).map(|h| h.0.borrow().base_handle.offset());
            (view.overview.offset(), code, m.reading.thread_open.is_some(), view.lit.clone())
        };
        let at_first = main.read_with(cx, |m, _| scrolled(m));
        let (mut landed, mut again) = (false, says.reread);
        for step in 0.. {
            draws(cx);
            let when = format!("{says:?}, step {step}, landed: {landed}");
            main.read_with(cx, |m, _| {
                assert_eq!(laid(read(m)), laid_first, "the rows, {when}");
                assert_eq!(scrolled(m), at_first, "the scroll and what is open, {when}");
                let sending = |c: &Comment| Stage::of(c.id) == Stage::Sending;
                landed = !read(m).source.as_ref().unwrap().comments.iter().any(sending);
            });
            still.holds(cx, &when);
            if std::mem::take(&mut again) {
                let page = change(theirs(&fake, id).into_iter().chain(held()).collect(), &fake, id);
                main.update(cx, |m, cx| {
                    m.reading.rereading = Some(key.clone());
                    m.deliver(&key, Ok(page), cx);
                });
                continue;
            }
            if !cx.executor().tick() {
                break;
            }
        }
        assert!(landed, "{says:?}: the host answered");
        assert_eq!(fake.calls("comments"), 1 + usize::from(says.reread) + 2, "{says:?}: all is read again");
    }

    fn everywhere(on: Where, reread: bool) {
        for (reply, opened) in [(false, false), (true, false), (false, true)] {
            as_the_window(move |cx| stays(cx, Says { on, reply, opened, reread }));
        }
    }

    #[test]
    fn a_comment_in_the_code_stands_where_it_stays_from_the_press_on() {
        everywhere(Where::Code, false);
    }

    #[test]
    fn a_comment_on_the_page_stands_where_it_stays_from_the_press_on() {
        everywhere(Where::Page, false);
    }

    #[test]
    fn a_page_read_again_while_a_comment_is_sent_keeps_it() {
        for on in [Where::Code, Where::Page] {
            as_the_window(move |cx| stays(cx, Says { on, reply: false, opened: false, reread: true }));
        }
    }

    #[test]
    fn a_slow_read_from_before_a_comment_takes_it_off_no_more() {
        as_the_window(|cx| {
            let (main, cx, fake, id, _dir) = page_up(cx);
            let (asked, stale) = (AsOf::asked(), theirs(&fake, id));
            main.update_in(cx, |m, window, cx| {
                m.settings = None;
                m.reread_comments(cx);
                sends(m, false, BODY, window, cx);
            });
            cx.run_until_parked();
            let has = |m: &Main| read(m).source.as_ref().unwrap().comments.len();
            assert_eq!(main.read_with(cx, |m, _| has(m)), 2);
            main.update(cx, |m, cx| m.comments_read(&DetailKey::Pr { repo: 0, id }, asked, stale, cx));
            assert_eq!(main.read_with(cx, |m, _| has(m)), 2, "the read asked for first came last");
        });
    }

    #[test]
    fn a_page_read_from_before_a_comment_takes_it_off_no_more() {
        for heard in [true, false] {
            as_the_window(move |cx| {
                let (main, cx, fake, id, _dir) = page_up(cx);
                let key = DetailKey::Pr { repo: 0, id };
                let before = change(theirs(&fake, id), &fake, id);
                main.update_in(cx, |m, window, cx| {
                    m.settings = None;
                    sends(m, false, BODY, window, cx);
                });
                if !heard {
                    fake.fail_next("comments", 1, "the host did not answer");
                }
                cx.run_until_parked();
                let there = main.read_with(cx, |m, _| shown(m));
                assert_eq!(there.len(), 2, "it was posted");
                main.update(cx, |m, cx| m.deliver(&key, Ok(before), cx));
                assert_eq!(main.read_with(cx, |m, _| shown(m)), there, "read again after it: {heard}");
                fake.comment_as("bo", id, "Later.", None);
                let after = change(theirs(&fake, id), &fake, id);
                main.update(cx, |m, cx| m.deliver(&key, Ok(after), cx));
                assert_eq!(main.read_with(cx, |m, _| shown(m)).len(), 3, "a later read is shown");
            });
        }
    }

    /// It heard what the page has not, and the read that should have brought it failed: it is asked for again.
    #[test]
    fn what_a_page_read_heard_before_a_write_is_not_lost() {
        as_the_window(|cx| {
            let (main, cx, fake, id, dir) = page_up(cx);
            let key = DetailKey::Pr { repo: 0, id };
            fake.comment_as("bo", id, "And this?", None);
            let page = change(theirs(&fake, id), &fake, id);
            fake.fail_next("comments", 1, "the host did not answer");
            main.update(cx, |m, cx| {
                m.settings = None;
                // Without the cache, which asks no more for 10 seconds after a failure.
                let git = murdock_core::git::Git::open(dir.path()).unwrap();
                let bare = murdock_core::session::Session::over(git, fake.clone()).unwrap();
                m.repos.get_mut(0).unwrap().session = Arc::new(bare);
                m.reread_comments(cx);
            });
            cx.run_until_parked();
            assert_eq!(main.read_with(cx, |m, _| shown(m)).len(), 1, "it could not be read");
            main.update(cx, |m, cx| m.deliver(&key, Ok(page), cx));
            cx.run_until_parked();
            assert_eq!(main.read_with(cx, |m, _| shown(m)).len(), 2);
        });
    }

    #[test]
    fn a_page_read_from_before_a_review_was_sent_brings_nothing_held_back() {
        as_the_window(|cx| {
            let (main, cx, fake, id, _dir) = page_up(cx);
            let key = DetailKey::Pr { repo: 0, id };
            let before = change(theirs(&fake, id).into_iter().chain(held()).collect(), &fake, id);
            fake.comment_as("me", id, "Held.", None);
            main.update(cx, |m, cx| {
                m.settings = None;
                m.repos.session(0).unwrap().forge.invalidate_cache();
                m.reread_comments(cx);
            });
            cx.run_until_parked();
            let there = main.read_with(cx, |m, _| shown(m));
            assert_eq!(there.len(), 2);
            main.update(cx, |m, cx| m.deliver(&key, Ok(before), cx));
            assert_eq!(main.read_with(cx, |m, _| shown(m)), there);
        });
    }

    #[test]
    fn a_page_left_while_its_comment_was_sent_is_read_again() {
        as_the_window(|cx| {
            let (main, cx, _fake, id, _dir) = page_up(cx);
            let key = DetailKey::Pr { repo: 0, id };
            main.update_in(cx, |m, window, cx| {
                m.settings = None;
                sends(m, false, BODY, window, cx);
                m.reading.keep_front();
                m.reading.detail_key = None;
            });
            cx.run_until_parked();
            main.update(cx, |m, cx| assert!(!m.serve_kept(&key, cx), "it is kept without the comment"));
        });
    }

    /// The pictures' host takes its time: what is up is not said to be on its way until that answers.
    #[cfg(unix)]
    #[test]
    fn a_comment_that_is_up_waits_for_no_picture() {
        as_the_window(|cx| {
            let (main, cx, _fake, _id, dir) = page_up(cx);
            let (script, log) = (dir.path().join("pictures.sh"), dir.path().join("asked"));
            let answer = r#"{"ok":true,"name":"t","ops":["get"],"serves":["https://pictures.example/*"]}"#;
            let says = format!("read -r l\necho asked >> '{}'\necho '{answer}'\n", log.display());
            std::fs::write(&script, says).unwrap();
            let artifacts = serde_json::json!({ "run": format!("sh {}", script.display()) });
            let work = serde_json::json!({ "name": "work", "provider": "bitbucket", "email": "e", "token": "t", "artifacts": artifacts });
            main.update_in(cx, |m, window, cx| {
                m.settings = None;
                let s = m.repos.session(0).unwrap();
                let git = murdock_core::git::Git::open(dir.path()).unwrap();
                let mut slow = murdock_core::session::Session::over(git, s.forge.clone()).unwrap();
                slow.config.connections = vec![serde_json::from_value(work).unwrap()];
                slow.repo = murdock_core::config::RepoRef {
                    provider: Some(murdock_core::forge::ProviderKind::Bitbucket),
                    workspace: "acme".into(),
                    repo: "app".into(),
                };
                m.repos.get_mut(0).unwrap().session = Arc::new(slow);
                sends(m, false, "![the row](https://pictures.example/row.png)", window, cx);
            });
            let sending = |m: &Main| shown(m).iter().any(|id| Stage::of(*id) == Stage::Sending);
            while main.read_with(cx, |m, _| sending(m)) {
                assert!(cx.executor().tick(), "it is posted");
            }
            assert!(!log.exists(), "it is up, and still said to be sent while its picture is read");
            cx.run_until_parked();
            assert!(log.exists(), "its picture is read then");
        });
    }

    /// `body` is sent, on `LINE` of the code or on the change, and the host has not answered yet.
    fn sends(m: &mut Main, on_line: bool, body: &str, window: &mut Window, cx: &mut Context<Main>) -> u64 {
        let at = |r: &DiffRow| matches!(r, DiffRow::Line { new_no: Some(LINE), .. });
        let row = on_line.then(|| read(m).rows.iter().position(at).unwrap());
        m.open_composer(row, window, cx);
        let field = m.composer.as_ref().unwrap().input.clone();
        field.update(cx, |f, cx| f.set_text(body, cx));
        m.post_comment(window, cx);
        *m.running.sending.keys().next_back().unwrap()
    }

    fn shown(m: &Main) -> Vec<u64> {
        read(m).source.as_ref().unwrap().comments.iter().map(|c| c.id).collect()
    }

    fn mine(id: u64, body: &str) -> Comment {
        Comment { id, body: body.into(), pending: false, ..held().remove(1) }
    }

    #[test]
    fn a_read_that_has_what_is_still_sent_shows_it_once() {
        as_the_window(|cx| {
            let (main, cx, fake, id, _dir) = page_up(cx);
            let key = DetailKey::Pr { repo: 0, id };
            main.update_in(cx, |m, window, cx| {
                m.settings = None;
                m.deliver(&key, Ok(change(vec![mine(1, "Yes.")], &fake, id)), cx);
                let picture = "![the row](file:///tmp/row.png)";
                let sent = ["Yes.", "Yes.", picture].map(|says| sends(m, false, says, window, cx));
                let mut reads = |host: Vec<Comment>| {
                    m.comments_read(&key, AsOf::asked(), host.clone(), cx);
                    let one = shown(m);
                    m.deliver(&key, Ok(change(host, &fake, id)), cx);
                    assert_eq!(shown(m), one, "either read shows the same");
                    one
                };
                let had = || mine(1, "Yes.");
                assert_eq!(reads(vec![had()]), [1, sent[0], sent[1], sent[2]], "said before is another");
                assert_eq!(reads(vec![had(), mine(2, "Yes.")]), [1, 2, sent[1], sent[2]], "one is there");
                let up = mine(3, "![the row](https://host.example/files/9f.png)");
                assert_eq!(reads(vec![had(), up]), [1, 3, sent[0], sent[1]], "its picture has its address");
            });
        });
    }

    #[test]
    fn a_comment_that_failed_while_its_page_was_away_is_not_sent_for_good() {
        as_the_window(|cx| {
            let (main, cx, fake, id, _dir) = page_up(cx);
            let key = DetailKey::Pr { repo: 0, id };
            main.update_in(cx, |m, window, cx| {
                m.settings = None;
                m.deliver(&key, Ok(change(Vec::new(), &fake, id)), cx);
                let sent = sends(m, false, BODY, window, cx);
                assert_eq!(shown(m), [sent]);
                // Its failure is said to a page that is not up, and this one comes back as it was.
                let kept = || change(vec![mine(sent, BODY)], &fake, id);
                m.deliver(&key, Ok(kept()), cx);
                assert_eq!(shown(m), [sent], "it is still sent, and shown once");
                m.running.sending.remove(&sent);
                m.deliver(&key, Ok(kept()), cx);
                assert_eq!(shown(m), [0; 0]);
            });
        });
    }

    #[test]
    fn a_held_comment_is_shown_on_the_line_it_is_sent_for() {
        as_the_window(|cx| {
            let (main, cx, fake, id, _dir) = page_up(cx);
            let key = DetailKey::Pr { repo: 0, id };
            let line =
                |m: &Main| read(m).source.as_ref().unwrap().comments[0].inline.as_ref().and_then(|a| a.to);
            main.update_in(cx, |m, window, cx| {
                m.settings = None;
                let mut page = change(Vec::new(), &fake, id);
                (page.here.known, page.here.read) = (true, Some("before".into()));
                m.deliver(&key, Ok(page), cx);
                m.reading.rereading = Some(key.clone());
                sends(m, true, BODY, window, cx);
                assert_eq!((line(m), m.running.held_posts.len()), (Some(LINE), 1));
                let on = |line, head: &str| Place::Lines {
                    anchor: InlineAnchor::line("dir/a.rs", Some(line), None),
                    head: Some(head.into()),
                };
                let mut page = change(Vec::new(), &fake, id);
                let source = page.source.as_mut().unwrap();
                source.read_at = Some("def456".into());
                source.beside.places = vec![(on(LINE, "abc123"), on(LINE + 5, "def456"))];
                m.deliver(&key, Ok(page), cx);
                assert_eq!((line(m), m.running.held_posts.len()), (Some(LINE + 5), 0));
            });
            cx.run_until_parked();
            assert_eq!(theirs(&fake, id).last().unwrap().inline.as_ref().and_then(|a| a.to), Some(LINE + 5));
        });
    }

    #[test]
    fn an_answer_in_a_resolved_thread_is_seen() {
        as_the_window(|cx| {
            let (main, cx, fake, id, _dir) = page_up(cx);
            let first =
                fake.comment_as("bo", id, "On it.", Some(InlineAnchor::line("dir/a.rs", Some(LINE), None)));
            fake.resolve_comment(id, first.id, true).unwrap();
            main.update_in(cx, |m, window, cx| {
                let key = DetailKey::Pr { repo: 0, id };
                m.deliver(&key, Ok(change(theirs(&fake, id), &fake, id)), cx);
                m.reading.set_pane(Pane::Files);
                m.open_composer(read(m).row_of(first.id), window, cx);
                let field = m.composer.as_ref().unwrap().input.clone();
                field.update(cx, |f, cx| f.set_text(BODY, cx));
                m.post_comment(window, cx);
                sent(m);
            });
        });
    }

    /// The law: a box between two lines of code has as much free over it as under it, whatever is in it.
    #[test]
    fn a_box_between_lines_of_code_stands_in_the_middle_of_its_room() {
        use crate::change::{BOX_END, BOX_GAP, InBox};
        const ENDS: u32 = 80;
        let on = |line| Some(InlineAnchor::line("dir/a.rs", Some(line), None));
        // Every open box on the page: free over it, free under it.
        fn boxes(main: &gpui::Entity<Main>, cx: &mut VisualTestContext) -> Vec<(f32, f32)> {
            draws(cx);
            let rows = main.read_with(cx, |m, _| read(m).rows.clone());
            let ends = rows.iter().enumerate().filter_map(|(n, r)| match r {
                DiffRow::Air { at: at @ (InBox::Top | InBox::Bottom), .. } => Some((n, *at)),
                _ => None,
            });
            let ends: Vec<_> = ends.collect();
            let free = ends.chunks(2).map(|both| {
                let [(top, InBox::Top), (bottom, InBox::Bottom)] = both else { panic!("{both:?}") };
                let mut at = |name: &str, n: &usize| {
                    cx.debug_bounds(named(format!("{name}-{n}"))).unwrap_or_else(|| panic!("{name} {n}"))
                };
                let (over, under) = (at("box-end", top), at("box-end", bottom));
                assert_eq!((over.size.height, under.size.height), (px(BOX_END), px(BOX_END)), "inside it");
                let free = (over.top() - at("row", top).top(), at("row", bottom).bottom() - under.bottom());
                (f32::from(free.0), f32::from(free.1))
            });
            free.collect()
        }
        let settles = |cx: &mut VisualTestContext| {
            for _ in 0..4 {
                draws(cx);
                cx.update(|window, cx| window.simulate_next_frame(cx));
                cx.run_until_parked();
            }
        };
        as_the_window(|cx| {
            let (main, cx, fake, id, dir) = page_up(cx);
            let url = picture(&dir, "c.png", (400, 190));
            let one = fake.comment_as("bo", id, "One line.", on(2));
            fake.comment_as("cy", id, BODY, on(2));
            fake.comment_as("bo", id, &format!("![it]({url})"), on(4));
            page_with(&main, cx, &fake, id, Pane::Files);
            // Only rows in sight are drawn.
            cx.simulate_resize(size(px(1440.), px(2400.)));
            // The page comes with one of its own on the same line.
            assert_eq!(boxes(&main, cx), [(BOX_GAP, BOX_GAP); 4], "three on one line, and a picture");

            let row = main.read_with(cx, |m, _| read(m).row_of(one.id).unwrap());
            main.update_in(cx, |m, window, cx| m.open_composer(Some(row), window, cx));
            settles(cx);
            assert_eq!(boxes(&main, cx), [(BOX_GAP, BOX_GAP); 4], "while one is answered");
            let card = cx.debug_bounds("composer-card").expect("it is drawn");
            let end = main.read_with(cx, |m, _| {
                let rows = &read(m).rows;
                (row..).find(|n| matches!(rows[*n], DiffRow::Air { at: InBox::Bottom, .. })).unwrap()
            });
            let end = cx.debug_bounds(named(format!("box-end-{end}"))).unwrap();
            assert_eq!(card.bottom(), end.bottom() - px(1.), "it goes down to the border of the box");
            main.update(cx, |m, cx| m.close_composer(cx));

            main.update(cx, |m, cx| {
                let mut said = theirs(&fake, id);
                said.iter_mut().filter(|c| c.id == one.id).for_each(|c| c.resolved = true);
                said.push(Comment {
                    parent: Some(one.id),
                    ..said.iter().find(|c| c.id == one.id).unwrap().clone()
                });
                said.last_mut().unwrap().id += 1000;
                said.extend(held().into_iter().map(|c| Comment { inline: c.inline.and(on(6)), ..c }));
                m.deliver(&DetailKey::Pr { repo: 0, id }, Ok(change(said, &fake, id)), cx);
            });
            assert_eq!(
                boxes(&main, cx),
                [(BOX_GAP, BOX_GAP); 4],
                "one is folded, and one waits for its review"
            );
            main.update(cx, |m, cx| {
                let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!() };
                assert!(c.unfold(one.id, true));
                crate::frames::notify(cx);
            });
            assert_eq!(boxes(&main, cx), [(BOX_GAP, BOX_GAP); 5], "resolved, with an answer, and open again");
        });
        as_the_window(|cx| {
            let (main, cx, fake, id, _dir) = page_up(cx);
            for line in [2, ENDS] {
                page_with(&main, cx, &fake, id, Pane::Files);
                cx.simulate_resize(size(px(1440.), px(2400.)));
                let row = main.read_with(cx, |m, _| {
                    let is = |r: &DiffRow| matches!(r, DiffRow::Line { new_no, .. } if *new_no == Some(line));
                    read(m).rows.iter().position(is).unwrap()
                });
                main.update_in(cx, |m, window, cx| m.open_composer(Some(row), window, cx));
                let first = main.read_with(cx, |m, _| m.composer.as_ref().unwrap().rows);
                let mut stood = None;
                for says in ["", "a", "a\nb\nc\nd\ne", "a\nb\nc\nd\ne\nf\ng"] {
                    main.update(cx, |m, cx| {
                        m.composer.as_ref().unwrap().input.update(cx, |f, cx| f.set_text(says, cx));
                    });
                    settles(cx);
                    let (room, rows) = main
                        .read_with(cx, |m, _| (read(m).room().unwrap(), m.composer.as_ref().unwrap().rows));
                    if says.is_empty() {
                        assert_eq!(rows, first, "it opens as high as it stays");
                    }
                    let mut at =
                        |n: usize| cx.debug_bounds(named(format!("row-{n}"))).expect("the row is drawn");
                    let (over, under) = (at(room).top(), at(room + rows - 1).bottom());
                    let card = cx.debug_bounds("composer-card").expect("it is drawn");
                    let free = (card.top() - over, under - card.bottom());
                    assert_eq!(free, (px(BOX_GAP), px(BOX_GAP)), "line {line}, {says:?}");
                    if line != ENDS {
                        assert_eq!(*stood.get_or_insert(card.top()), card.top(), "it grows downwards");
                    }
                }
                main.update(cx, |m, cx| m.close_composer(cx));
            }
        });
    }

    /// A file that says it is a picture of this size, which is all that is read of it before it is drawn.
    fn picture(dir: &tempfile::TempDir, name: &str, (w, h): (u32, u32)) -> String {
        let file = dir.path().join(name);
        let head = [b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(), &w.to_be_bytes(), &h.to_be_bytes()].concat();
        std::fs::write(&file, [head, vec![8, 6, 0, 0, 0]].concat()).unwrap();
        format!("file://{}", file.display())
    }

    fn page_with(main: &gpui::Entity<Main>, cx: &mut VisualTestContext, fake: &FakeForge, id: u64, on: Pane) {
        let key = DetailKey::Pr { repo: 0, id };
        main.update(cx, |m, cx| {
            m.settings = None;
            m.deliver(&key, Ok(change(theirs(fake, id), fake, id)), cx);
            m.reading.set_pane(on);
        });
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.run_until_parked();
        draws(cx);
    }

    #[test]
    fn a_picture_is_seen_in_a_thread_nobody_opened_and_a_press_opens_it_large() {
        as_the_window(|cx| {
            let (main, cx, fake, id, dir) = page_up(cx);
            let (a, b) = (picture(&dir, "a.png", (400, 200)), picture(&dir, "b.png", (90, 3000)));
            let said = fake.comment_as("bo", id, &format!("![]({a}) then ![b]({b})"), None);
            page_with(&main, cx, &fake, id, Pane::Overview);
            let at = |cx: &mut VisualTestContext, n: usize| {
                cx.debug_bounds(named(format!("picture-{}-{n}", said.id))).expect("it is drawn")
            };
            let (first, second) = (at(cx, 0), at(cx, 2));
            assert_eq!((first.size.width, first.size.height), (px(400.), px(200.)), "as large as it is");
            assert!(second.size.height <= px(450.), "{second:?}: no higher than half the window");
            assert!(first.bottom() <= second.top(), "in the order they were written");
            let stood = main.read_with(cx, |m, _| m.reading.detail_view.overview.offset());
            cx.simulate_click(second.center(), gpui::Modifiers::none());
            main.read_with(cx, |m, _| {
                let large = m.media.viewer.as_ref().expect("the viewer is open");
                assert_eq!((large.len(), large.nth()), (2, 1), "among the comment's own");
                assert_eq!(m.reading.thread_open, None, "the press was the picture's alone");
            });
            cx.simulate_keystrokes("escape");
            main.read_with(cx, |m, _| {
                assert!(m.media.viewer.is_none());
                assert_eq!(m.reading.detail_view.overview.offset(), stood);
            });
            main.update(cx, |m, cx| m.open_thread(said.id, cx));
            cx.run_until_parked();
            draws(cx);
            assert_eq!(at(cx, 0).size, first.size, "as large in the open thread");
        });
    }

    #[test]
    fn a_picture_beside_the_code_opens_large_from_any_of_its_rows() {
        as_the_window(|cx| {
            let (main, cx, fake, id, dir) = page_up(cx);
            let url = picture(&dir, "c.png", (400, 200));
            let on = Some(InlineAnchor::line("dir/a.rs", Some(LINE), None));
            fake.comment_as("bo", id, &format!("See ![it]({url}) here"), on);
            page_with(&main, cx, &fake, id, Pane::Files);
            let rows = main.read_with(cx, |m, _| {
                let rows = read(m).rows.iter().enumerate();
                rows.filter(|(_, r)| r.picture().is_some()).map(|(n, _)| n).collect::<Vec<_>>()
            });
            assert_eq!(rows.len(), (200. / crate::theme::DIFF_ROW_H).ceil() as usize);
            for row in [rows[0], *rows.last().unwrap()] {
                main.update_in(cx, |m, window, cx| {
                    m.own_row(row, crate::change::RowAct::Picture, window, cx);
                    assert!(m.media.viewer.is_some());
                    m.media.close_viewer(cx);
                    m.own_row(row, crate::change::RowAct::PictureMenu, window, cx);
                    assert!(m.menu.is_up(), "the menu a picture of the description has");
                });
            }
        });
    }

    #[test]
    fn room_is_held_for_a_picture_until_it_is_known_not_to_come() {
        as_the_window(|cx| {
            let (main, cx, fake, id, dir) = page_up(cx);
            let on = Some(InlineAnchor::line("dir/a.rs", Some(LINE), None));
            fake.comment_as("bo", id, "![it](https://example.invalid/never-comes.png)", on.clone());
            let late = format!("file://{}", dir.path().join("late.png").display());
            fake.comment_as("bo", id, &format!("![late]({late})"), on);
            let page = change(theirs(&fake, id), &fake, id);
            let held = |c: &Change| c.rows.iter().filter(|r| r.picture().is_some()).count();
            assert!(held(&page) > 5, "the page shows before its pictures are read");
            page_with(&main, cx, &fake, id, Pane::Files);
            main.read_with(cx, |m, _| {
                assert_eq!(held(read(m)), 0);
                let says = read(m).rows.iter().filter_map(crate::change::row_text);
                assert_eq!(says.filter(|s| *s == "it · could not be read here").count(), 1);
            });
            // Another read brings one later: the next look at the comments finds room for it.
            let _ = picture(&dir, "late.png", (400, 200));
            main.update(cx, |m, cx| m.read_comment_pictures(&DetailKey::Pr { repo: 0, id }, cx));
            cx.run_until_parked();
            main.read_with(cx, |m, _| {
                assert_eq!(held(read(m)), (200. / crate::theme::DIFF_ROW_H).ceil() as usize);
            });
        });
    }

    #[test]
    fn a_comment_that_waits_for_its_review_holds_no_room_for_ever() {
        as_the_window(|cx| {
            let (main, cx, fake, id, _dir) = page_up(cx);
            page_with(&main, cx, &fake, id, Pane::Files);
            let on = Some(InlineAnchor::line("dir/a.rs", Some(LINE), None));
            let body = "![it](https://example.invalid/pending.png)".to_string();
            let waits = NewComment { inline: on, ..NewComment::general(body) };
            let batch = PendingComments { comments: vec![waits], ..Default::default() };
            main.update(cx, |m, cx| {
                let from = m.repos.session(0).unwrap();
                m.lay_pending(&from, &DetailKey::Pr { repo: 0, id }, batch, cx);
                assert!(read(m).rows.iter().any(|r| r.picture().is_some()));
            });
            cx.run_until_parked();
            main.read_with(cx, |m, _| assert!(read(m).rows.iter().all(|r| r.picture().is_none())));
        });
    }

    /// A made recording of half a minute, which its name does not say.
    fn recording(dir: &tempfile::TempDir, name: &str) -> String {
        let file = dir.path().join(name);
        let source = "testsrc=s=320x180:r=10:d=30";
        let made = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-nostdin", "-f", "lavfi", "-i", source, "-c:v", "mpeg4", "-f", "mp4"])
            .arg(&file)
            .status();
        assert!(made.expect("these tests need ffmpeg").success());
        format!("file://{}", file.display())
    }

    /// Waits for what other threads make: a first frame, and the ones that are played.
    fn until(main: &gpui::Entity<Main>, cx: &mut VisualTestContext, what: &str, is: impl Fn(&Main) -> bool) {
        let since = std::time::Instant::now();
        while !main.read_with(cx, |m, _| is(m)) {
            assert!(since.elapsed().as_secs() < 20, "{what}");
            std::thread::sleep(std::time::Duration::from_millis(10));
            cx.executor().advance_clock(std::time::Duration::from_millis(20));
            cx.run_until_parked();
            draws(cx);
        }
    }

    fn made(url: &str) -> bool {
        let face = crate::app::media::face_of(url.strip_prefix("file://").unwrap());
        matches!(face, Some(crate::app::media::Face::Made { .. }))
    }

    fn plays(m: &Main, at: Spot) -> bool {
        m.media.film.as_ref().is_some_and(|f| f.at == at && f.player.playing && f.player.shown().is_some())
    }

    fn film_at(cx: &mut VisualTestContext, id: u64, n: usize) -> gpui::Bounds<gpui::Pixels> {
        cx.debug_bounds(named(format!("film-{id}-{n}"))).expect("it is drawn")
    }

    /// In its corner: a test has no home to keep a first frame in, so the words for that stand in the middle.
    fn edge(film: gpui::Bounds<gpui::Pixels>) -> gpui::Point<gpui::Pixels> {
        film.origin + gpui::point(px(20.), px(20.))
    }

    #[test]
    fn a_recording_in_a_comment_plays_where_it_stands_and_one_at_a_time() {
        as_the_window(|cx| {
            let (main, cx, fake, id, dir) = page_up(cx);
            cx.update(|_, cx| {
                cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default())))
            });
            let url = recording(&dir, "7f3a");
            let poster = picture(&dir, "poster.png", (400, 200));
            let a = fake.comment_as("bo", id, &format!("![]({url})"), None).id;
            let b = fake.comment_as("bo", id, &format!("So [![it]({poster})]({url}) goes"), None).id;
            page_with(&main, cx, &fake, id, Pane::Overview);
            main.read_with(cx, |m, _| {
                let says: Vec<_> =
                    crate::change::threads(read(m)).iter().map(|t| t.says.to_string()).collect();
                assert!(says.contains(&"Recording".into()) && !says.contains(&"Picture".into()), "{says:?}");
            });
            // The poster's address leads to a file with no name, which only what was read says is a recording.
            let (first, second) = (film_at(cx, a, 0), film_at(cx, b, 1));
            assert_eq!(first.size, second.size, "in one frame, whatever is in it");
            assert!(cx.debug_bounds(named(format!("picture-{b}-1"))).is_none(), "no photo beside it");
            until(&main, cx, "its file is looked into", |_| made(&url));
            main.read_with(cx, |m, _| assert!(m.media.film.is_none(), "nothing plays by itself"));
            assert_eq!(film_at(cx, a, 0), first, "nothing moved");
            cx.simulate_click(edge(first), gpui::Modifiers::none());
            until(&main, cx, "it plays", |m| plays(m, Spot::Comment(a, 0)));
            main.read_with(cx, |m, _| {
                assert_eq!(m.reading.thread_open, None, "the press was the recording's")
            });
            assert_eq!(film_at(cx, a, 0), first, "it plays where it stood");
            cx.simulate_keystrokes("space");
            main.read_with(cx, |m, _| assert!(!m.media.film.as_ref().unwrap().player.playing));
            cx.simulate_keystrokes("f");
            main.read_with(cx, |m, _| assert!(m.media.film_full));
            cx.simulate_keystrokes("escape");
            main.read_with(cx, |m, _| assert!(!m.media.film_full && m.media.film.is_some()));
            draws(cx);
            let other = edge(film_at(cx, b, 1));
            cx.simulate_click(other, gpui::Modifiers::none());
            until(&main, cx, "the other plays", |m| plays(m, Spot::Comment(b, 1)));
            cx.simulate_keystrokes("escape");
            main.read_with(cx, |m, _| assert!(m.media.film.is_none(), "Escape ends it"));
        });
    }

    #[test]
    fn a_recording_beside_the_code_plays_over_its_rows_and_pauses_out_of_sight() {
        as_the_window(|cx| {
            let (main, cx, fake, id, dir) = page_up(cx);
            cx.update(|_, cx| {
                cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default())))
            });
            let url = recording(&dir, "8b");
            let on = Some(InlineAnchor::line("dir/a.rs", Some(LINE), None));
            let said = fake.comment_as("bo", id, &format!("See ![it]({url}) here"), on).id;
            page_with(&main, cx, &fake, id, Pane::Files);
            let films = main.read_with(cx, |m, _| read(m).films.clone());
            assert_eq!((films.len(), films[0].of), (1, (said, 1)));
            let at = film_at(cx, said, 1);
            until(&main, cx, "its file is looked into", |_| made(&url));
            cx.simulate_click(edge(at), gpui::Modifiers::none());
            until(&main, cx, "it plays", |m| plays(m, Spot::Comment(said, 1)));
            assert_eq!(film_at(cx, said, 1), at);
            cx.simulate_keystrokes("space");
            main.read_with(cx, |m, _| {
                assert!(!m.media.film.as_ref().unwrap().player.playing, "Space is its key")
            });
            cx.simulate_keystrokes("space");
            until(&main, cx, "it goes on", |m| plays(m, Spot::Comment(said, 1)));
            main.update(cx, |m, cx| {
                let c = read(m);
                let last = m.reading.rows_in_front(c).len() - 1;
                let code = m.reading.detail_view.code_handle(c).unwrap();
                code.scroll_to_item_strict(last, gpui::ScrollStrategy::Bottom);
                crate::frames::notify(cx);
            });
            until(&main, cx, "it pauses", |m| m.media.film.as_ref().is_some_and(|f| !f.player.playing));
            // A test has no next frame of its own.
            main.update(cx, |_, cx| crate::frames::notify(cx));
            draws(cx);
            main.read_with(cx, |m, _| assert!(!m.film_has_keys(), "the code has its own again"));
        });
    }

    #[test]
    fn a_recording_that_cannot_be_read_or_played_says_so_in_one_line() {
        as_the_window(|cx| {
            let (main, cx, fake, id, dir) = page_up(cx);
            let broken = dir.path().join("broken.mp4");
            std::fs::write(&broken, b"\0\0\0\x18ftypisom and nothing more").unwrap();
            let url = format!("file://{}", broken.display());
            let on = Some(InlineAnchor::line("dir/a.rs", Some(LINE), None));
            let said = fake.comment_as("bo", id, &format!("![it]({url})"), on.clone()).id;
            let gone = fake.comment_as("bo", id, "![that](https://example.invalid/gone.mp4)", on).id;
            page_with(&main, cx, &fake, id, Pane::Files);
            main.read_with(cx, |m, _| {
                assert_eq!(read(m).films.iter().map(|f| f.of.0).collect::<Vec<_>>(), [said], "not {gone}");
                let says = read(m).rows.iter().filter_map(crate::change::row_text);
                let says = says.filter(|s| s.starts_with("that · ")).collect::<Vec<_>>();
                assert_eq!(says, ["that · could not be read here"]);
            });
            let stood = film_at(cx, said, 0);
            until(&main, cx, "its file is looked into", |_| made(&url));
            assert!(cx.debug_bounds("film-link").is_some(), "its name leads to it");
            assert_eq!(film_at(cx, said, 0), stood, "nothing moved");
        });
    }
}
