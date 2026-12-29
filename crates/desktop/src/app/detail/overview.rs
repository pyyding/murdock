use crate::app::{
    home,
    strip::{self, Keep, Part},
};
use crate::typo::{Role, Size, Typeset};
use crate::{
    app::{
        Load, Main, Pane,
        menu::{MenuFor, comment_body},
        tabs::DetailKey,
        window_grip,
        writing::Slot,
    },
    change::{Change, CommentBlock, DiffRow, Long, RowAct, Stage, Thread, edited_mark, new_mark},
    diffview::Column,
    icon::Icon,
    page,
    select::{self, Place, Said, Tie, part},
    theme::{STRIP_ITEM_H, Theme},
    ui::{Tips, Tone, avatar, button, error_state, held_back, meta, skeleton_list},
};
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Div, FontWeight, MouseButton, SharedString, Stateful, div, px};
use murdock_core::{
    forge::{ErrorKind, PrState, PullRequest},
    stack::BranchState,
};
use std::cmp::Reverse;

#[derive(Default)]
pub(in crate::app) struct Known {
    pub(in crate::app) branch: String,
    pub(in crate::app) title: SharedString,
    /// `source → destination`, and who wrote it: the read page's crumb as the list has it.
    pub(in crate::app) branches: SharedString,
    pub(in crate::app) author: SharedString,
    pub(in crate::app) lines: Vec<SharedString>,
    /// Whether the host has it open, as the list read it: a merged or declined one says nowhere it stands.
    pub(in crate::app) open: bool,
    /// How it stood when the list was read.
    pub(in crate::app) state: Option<BranchState>,
    /// How many lines those asked to review it take in the page's list.
    pub(in crate::app) asked: usize,
    /// How many pictures and recordings its text shows.
    pub(in crate::app) pictures: usize,
    /// The pull request itself, where the list has one.
    pub(in crate::app) pr: Option<PullRequest>,
}

impl Main {
    pub(in crate::app) fn top_change(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let row = div().flex().items_center().flex_1().min_w_0().h_full();
        let rest = px(self.rest_least());
        let gone = self.nav.strip_gone.clone();
        let threes =
            |threads: Option<Div>, code: Option<crate::ui::Button>, submit: Option<crate::ui::Button>| {
                let threads = threads.map(|el| Part::new(Keep::Act(Reverse(1)), el));
                let code = code.map(|el| Part::of(Keep::Code, el));
                let submit = submit.map(|el| Part::of(Keep::Act(Reverse(0)), el));
                threads.into_iter().chain(code).chain(submit).collect()
            };
        // A repository's page has its name in the strip, and a file of it its path.
        if self.reading.on_repo().is_some() {
            return row.child(window_grip().flex_1().h_full());
        }
        if self.expanded()
            && self.reading.pane == Pane::Files
            && let Some(Load::Ready(c)) = self.reading.detail()
            && self.reading.detail_view.column != Column::Steps
            && let Some(s) = self.reading.detail_view.ide.section()
        {
            let (data, handlers) = self.change_page(c, t, cx);
            let number = c.pr.as_ref().map(|p| p.id);
            let page = match c.is_commit() {
                true => self.commit_named().map(|(hash, title)| (Some(hash), title)),
                false => Some((number.map(|id| format!("#{id}")), c.title().to_string())),
            };
            let tabs = page::window_tabs(t, &data, &handlers, s, 0).into_any_element();
            let (names, least) = self.code_names(page, Some(tabs), t, cx);
            let parts =
                threes(self.thread_controls(c, cx), self.code_way(c, cx), self.submit_review_button(c, cx));
            return row.min_w(rest).child(strip::holds(names, least, 12., parts, gone));
        }
        if self.expanded() && self.code_comes() {
            let number = match &self.reading.detail_key {
                Some(DetailKey::Pr { id, .. }) => Some(format!("#{id}")),
                _ => None,
            };
            let page = self.loading_preview().map(|known| (number, known.title.to_string()));
            let page = page.or_else(|| self.commit_named().map(|(hash, title)| (Some(hash), title)));
            let (names, least) = self.code_names(page, None, t, cx);
            // A commit's code has no such button.
            let commit = matches!(self.reading.detail_key, Some(DetailKey::Commit { .. }));
            let button = (!commit).then(|| self.code_button(true, cx));
            let parts = threes(None, button, None);
            return row.min_w(rest).child(strip::holds(names, least, 12., parts, gone));
        }
        let change = match self.reading.detail() {
            Some(Load::Ready(c))
                if self.reading.pane == Pane::Overview
                    && c.tag.is_none()
                    && self.settings.is_none()
                    && !self.history.history_view =>
            {
                c
            }
            _ => return row.child(window_grip().flex_1().h_full()),
        };
        let actions = self.change_bits(change, t, cx).actions;
        let title = div()
            .relative()
            .size_full()
            .child(window_grip().absolute().inset_0())
            .children(self.title_in_strip(change, t, cx));
        let ways = self.artifacts_way(change, cx).map(|el| Part::of(Keep::Artifacts, el));
        let ways = ways.into_iter().chain(self.code_way(change, cx).map(|el| Part::of(Keep::Code, el)));
        let parts = ways.chain(actions).collect();
        row.min_w(rest).pl(px(home::SHEET_GAP)).child(strip::holds(title, home::SHEET_GAP, 4., parts, gone))
    }

    /// Into the code, which is a page of its own, and out of it again.
    fn code_way(&self, c: &Change, cx: &mut Context<Self>) -> Option<crate::ui::Button> {
        let there = self.reading.pane == Pane::Files;
        let shown = c.files > 0 && !(there && c.is_commit());
        shown.then(|| self.code_button(there, cx))
    }

    fn code_button(&self, there: bool, cx: &mut Context<Self>) -> crate::ui::Button {
        button("code", "Code")
            .small()
            .selected(there)
            .tooltip(if there { "Back to the page" } else { "Read the diff, and comment on its lines" })
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.reading.fill_pane(!there);
                crate::frames::notify(cx);
            }))
    }

    /// Whose code it is, the way to one of its commits and the tabs of its files, and how far they can be cut: to
    /// the number.
    fn code_names(
        &self,
        page: Option<(Option<String>, String)>,
        tabs: Option<AnyElement>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> (Div, f32) {
        let number = page.as_ref().and_then(|(number, _)| Some(SharedString::from(number.clone()?)));
        let (switch, switch_w) = self.all_changes_switch(t, cx).unzip();
        let least = number.as_ref().map_or(0., |n| self.word_w(n, cx) + NAMED_PAD)
            + switch_w.map_or(0., |w| w + NAMES_GAP);
        let names = div().absolute().inset_0().flex().items_center().gap(px(NAMES_GAP));
        let names = names
            .children(page.map(|(_, title)| self.named_page(number, title, t, cx)))
            .children(switch)
            .children(tabs)
            .child(window_grip().flex_1().h_full());
        (div().relative().size_full().child(names), home::SHEET_GAP + least)
    }

    /// Whose code it is, at the head of the code's page. A press goes back to it.
    fn named_page(
        &self,
        number: Option<SharedString>,
        title: String,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id("code-of")
            .debug_selector(|| "code-of".into())
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            // grid: the files' tabs have the rest.
            .max_w(px(320.))
            .h(px(STRIP_ITEM_H))
            .ml(px(home::SHEET_GAP))
            .px(px(NAMED_PAD / 2.))
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(crate::ui::column_hover(t)))
            .type_size(Size::Body)
            .children(number.map(|n| div().flex_none().text_color(t.text_muted).child(n)))
            .child(div().min_w_0().truncate().child(title))
            .tip("Back to the page")
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.reading.fill_pane(false);
                crate::frames::notify(cx);
            }))
    }

    /// Which pull request this is, once its own title has gone up out of the page.
    fn title_in_strip(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let view = &self.reading.detail_view;
        let gone = view.title_end.get().is_some_and(|end| end <= -f32::from(view.overview.offset().y));
        if !gone {
            return None;
        }
        let number = c.pr.as_ref().map(|p| format!("#{}", p.id));
        let narrow = self.reading.window_w < TITLE_FITS && number.is_some();
        let title = (!narrow).then(|| {
            div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(c.title().to_string())
        });
        let says = [number.clone(), Some(c.title().to_string())].into_iter().flatten();
        let way = div()
            .id("title-in-strip")
            // It lies on the grip that moves the window.
            .block_mouse_except_scroll()
            .debug_selector(|| "title-in-strip".into())
            .role(gpui::Role::Button)
            .aria_label(says.collect::<Vec<_>>().join(" "))
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .h(px(STRIP_ITEM_H))
            .px(px(NAMED_PAD / 2.))
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(crate::ui::column_hover(t)))
            .type_size(Size::Body)
            .children(number.map(|n| div().flex_none().text_color(t.text_muted).child(n)))
            .children(title)
            .tip("To the top")
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.reading.detail_view.overview.set_offset(gpui::Point::default());
                crate::frames::notify(cx);
            }));
        Some(div().absolute().inset_0().flex().items_center().child(way))
    }

    /// Picture or recording `n` of comment `id`.
    pub(in crate::app) fn comment_shows(
        &self,
        of: (u64, usize),
        url: &str,
        shown: crate::app::writing::Shown,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match shown {
            crate::app::writing::Shown::Picture(picture) => {
                self.comment_picture_frame(of, url, picture, t, &cx.entity())
            }
            crate::app::writing::Shown::Film(alt) => {
                crate::ui::film_frame(self.comment_recording(of, url, alt, t, cx)).into_any_element()
            }
        }
    }

    /// Picture `n` of comment `id`, which a press opens among the comment's others.
    pub(in crate::app) fn comment_picture_frame(
        &self,
        (id, n): (u64, usize),
        url: &str,
        picture: AnyElement,
        t: &Theme,
        me: &gpui::Entity<Self>,
    ) -> AnyElement {
        let name = gpui::ElementId::Name(format!("picture-{id}-{n}").into());
        let held = self.picture_held(name, picture, url.to_string(), me);
        let (view, shows) = (me.clone(), url.to_string());
        crate::ui::control(t, held.debug_selector(move || format!("picture-{id}-{n}")))
            .named(gpui::Role::Button, Some(crate::change::PICTURE.into()))
            .on_click(move |_: &ClickEvent, _, cx| {
                cx.stop_propagation();
                view.update(cx, |this, cx| this.view_picture(&shows, Some(id), cx))
            })
            .into_any_element()
    }

    /// A conversation on the page itself, with no box round it.
    pub(in crate::app) fn thread_flat(
        &self,
        c: &Change,
        (nth, thread): (usize, &Thread),
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let on_text = self.on_select(cx);
        let within =
            select::Within { column: select::column::PAGE, sel: self.code.selection.as_ref(), on: &on_text };
        let on_ctx = self.on_context(cx);
        let commentable = c.pr.is_some();
        let mut card = div().flex().flex_col().flex_shrink_0();
        let between = thread.between();
        let whole = self.shows_whole(c, thread);
        for (n, cm) in thread.comments.iter().enumerate() {
            if n == between.start && !between.is_empty() {
                card = card.child(self.answers_fold(c, thread, whole, t, cx));
            }
            if between.contains(&n) && !whole {
                continue;
            }
            let item = part::in_thread(nth, n);
            let indent = px(WORDS_AT * cm.depth.min(1) as f32);
            let words_at = indent + px(WORDS_AT);
            let mut head = div()
                .group("comment-head")
                .flex()
                .items_center()
                .gap_2()
                .pl(indent)
                .when(n > 0, |d| d.pt_2())
                .child(avatar(t, &cm.author, super::FACE, cm.picture.as_ref()))
                .child(
                    select::prose(
                        t,
                        within,
                        Place::new(part::THREAD, item, 0),
                        Said { tie: Tie::Apart, ..cm.author.clone().into() },
                    )
                    .type_size(Size::Body)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text),
                )
                .child(
                    div().id(("comment-when", cm.head)).typeset(t, Role::Meta).tip(cm.exact.clone()).child({
                        let at = Place::new(part::THREAD, item, 1);
                        select::read_at(within.column, at, cm.when.clone()).beside()
                    }),
                );
            let at = c.rows.get(cm.head);
            if matches!(at, Some(DiffRow::Comment { edited: true, .. })) {
                head = head.child(edited_mark(t));
            }
            if cm.pending {
                head = head.child(
                    div().typeset(t, Role::Meta).text_color(t.warning).child(select::label("Pending")),
                );
            }
            if matches!(c.rows.get(cm.head), Some(DiffRow::Comment { new: true, .. })) {
                head = head.child(new_mark(t).child(crate::sight::of(cm.id)));
            }
            let sending = Stage::of(cm.id) == Stage::Sending;
            let mine = sending || matches!(at, Some(DiffRow::Comment { mine: true, rewriting: false, .. }));
            let removing = matches!(c.rows.get(cm.head), Some(DiffRow::Comment { removing: true, .. }));
            if removing {
                let row = cm.head;
                head =
                    head.child(div().flex_1()).child(button(("undo-delete", row), "Undo").small().on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.delete_comment(row, cx)),
                    ));
            } else {
                let id = cm.id;
                let copy = crate::change::copy_button(t, id, "comment-head").on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.copy_comment(id, false, cx)),
                );
                head = head.child(div().flex_1()).child(copy);
            }
            if mine && commentable && !removing {
                let row = cm.head;
                head = head.child(
                    button(("more-own", row), "")
                        .icon(Icon::More)
                        .small()
                        .disabled(sending)
                        .tooltip("Edit, delete or copy this comment")
                        .raises()
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.own_row(row, RowAct::More, window, cx)
                        })),
                );
            }
            if n == 0 {
                head = head.child(
                    button("thread-close", "")
                        .icon(Icon::Close)
                        .small()
                        .tooltip("Close this thread")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_thread(cx))),
                );
            }
            let (at, id, raise) = (cm.head, cm.id, on_ctx.clone());
            let says = comment_body(c, id);
            let stands = |block| Place::new(part::THREAD, item, part::SAYS + block);
            let shows = std::cell::RefCell::new(&mut *cx);
            let words = crate::app::writing::comment_text(
                t,
                &says,
                Some(&|n, url, shown| self.comment_shows((id, n), url, shown, t, &mut shows.borrow_mut())),
                |block, p, said| select::written(t, within, (stands(block), said), p),
                |drawn, block, said| select::says(drawn, within.column, stands(block), Some(said)),
            );
            let body =
                div().pl(words_at).child(words.on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                    cx.stop_propagation();
                    raise(&(MenuFor::Row(select::column::PAGE, at), ev.position), window, cx)
                }));
            let (said, body) = match self.composer_in_thread(cm.head, true, t, cx) {
                Some(writing) => (div(), div().pl(words_at).pt_1().child(field_box(t, writing))),
                None => (select::ground(div(), within.column, &on_text), body),
            };
            let said = said.debug_selector(move || format!("said-{id}"));
            card = card.child(said.flex().flex_col().child(head).child(body));
        }
        if !commentable {
            return card;
        }
        let mut answers = thread.comments.iter();
        if let Some(writing) = answers.find_map(|cm| self.composer_in_thread(cm.head, false, t, cx)) {
            return card.child(div().pl(px(WORDS_AT)).pt_3().child(field_box(t, writing)));
        }
        let mut actions = div().flex().items_center().gap_1().pl(px(WORDS_AT)).pt_3();
        let says = thread.spot.clone().unwrap_or_else(|| "Code".into());
        let in_code = match thread.line {
            Some(_) => {
                let id = thread.id;
                let code = button(("thread-code", id as usize), says)
                    .small()
                    .tooltip("Read it on its line of the code")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.show_in_code(id, cx)));
                Some(code.into_any_element())
            }
            None => thread.spot.is_some().then(|| meta(t, says).into_any_element()),
        };
        let outdated = thread.outdated.then(|| meta(t, "Outdated"));
        let place = in_code.into_iter().chain(outdated.map(|o| o.into_any_element()));
        match thread.comments.iter().find(|cm| cm.pending) {
            Some(cm) => {
                let row = cm.head;
                let id = cm.id;
                let body = c
                    .source
                    .as_ref()
                    .and_then(|s| s.comments.iter().find(|x| x.id == id))
                    .map(|x| x.body.clone());
                actions = actions
                    .child(
                        button(("edit-pending", row), "Edit")
                            .small()
                            .tooltip("Rewrite this comment before the review is submitted")
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.open_composer(Some(row), window, cx)
                            })),
                    )
                    .child(
                        button(("discard-pending", row), "Discard")
                            .small()
                            .tone(Tone::Danger)
                            .tooltip("Remove this comment from the review")
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                if let Some(body) = body.clone() {
                                    this.discard_pending(id, body, window, cx)
                                }
                            })),
                    )
                    .children(place);
            }
            None => {
                let row = thread.comments.first().map(|cm| cm.head).unwrap_or(0);
                let resolved = thread.resolved;
                let begun = thread.comments.iter().find_map(|cm| {
                    let drafts = &c.source.as_ref()?.drafts;
                    let answers = |on: &murdock_core::review::drafts::Place| {
                        matches!(on, murdock_core::review::drafts::Place::Reply { parent, .. } if *parent == cm.id)
                    };
                    drafts.iter().find(|d| answers(&d.on) && !d.on_its_way())
                });
                let begun = begun.map(|d| format!("Draft · {}", self.read_names(d.first_line())));
                let spoken = match (&begun, thread.comments.first()) {
                    (Some(draft), _) => draft.clone(),
                    (None, Some(first)) => format!("Reply to {}", first.author),
                    (None, None) => "Reply".into(),
                };
                let reply = crate::ui::control(t, div().id(("reply", row)));
                let reply = reply.named(gpui::Role::Button, Some(spoken.into()));
                let reply = match self.answer_keys(thread.id) {
                    Some(keys) => reply.focus(keys),
                    None => reply,
                };
                actions = actions
                    .child(
                        reply
                            .debug_selector(|| "reply".into())
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .rounded_md()
                            .border_1()
                            .border_color(t.border_variant)
                            .bg(t.background)
                            .px_2()
                            .py_1()
                            .typeset(t, Role::SmallFaint)
                            .cursor_pointer()
                            .hover(|s| s.border_color(t.border))
                            .truncate()
                            .child(begun.unwrap_or_else(|| "Reply…".into()))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.open_composer(Some(row), window, cx)
                            })),
                    )
                    .children(place)
                    .children(resolved.then(|| meta(t, "resolved")))
                    .children(
                        thread
                            .comments
                            .first()
                            .filter(|_| !resolved && self.front_thread().is_some())
                            .filter(|_| {
                                let mine = |id: u64| {
                                    c.source.as_ref().is_some_and(|s| s.comments.iter().any(|x| x.id == id && x.author_is_me))
                                };
                                thread.comments.iter().any(|b| !b.pending && !mine(b.id))
                            })
                            .map(|first| {
                                let root = first.id;
                                button(("comment-t3", row), "Send to thread")
                                    .small()
                                    .icon(Icon::T3)
                                    .tooltip("Ask the T3 thread that built this whether the comment is right. It changes nothing before you say yes")
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        this.comment_to_thread(root, cx)
                                    }))
                            }),
                    )
                    .children(thread.comments.first().map(|first| {
                        let id = first.id;
                        button(("copy-thread", row), "Copy")
                            .small()
                            .tooltip("Copy the thread with the code it is about")
                            .on_click(
                                cx.listener(move |this, _: &ClickEvent, _, cx| this.copy_comment(id, true, cx)),
                            )
                    }))
                    .child(
                        button(("resolve", row), if resolved { "Reopen" } else { "Resolve" })
                            .small()
                            .tooltip(if resolved {
                                "Open this thread again"
                            } else {
                                "Close this thread: what it asked for is done"
                            })
                            .disabled(Stage::of(thread.id) == Stage::Sending)
                            .disabled_because(self.denied_here(murdock_core::forge::access::Action::Comment))
                            .on_click(
                                cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_resolved(row, cx)),
                            ),
                    );
            }
        }
        card.child(actions)
    }

    /// The answers between the first comment and the last few are shown too: unfolded, or one is being written in.
    fn shows_whole(&self, c: &Change, thread: &Thread) -> bool {
        c.whole.contains(&Long::Answers(thread.id))
            || match self.composer_slot() {
                Some(Slot::Thread(row)) => thread.comments[thread.between()].iter().any(|cm| cm.head == row),
                _ => false,
            }
    }

    /// Over the answers it folds, so it stays where it is pressed.
    fn answers_fold(
        &self,
        c: &Change,
        thread: &Thread,
        whole: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let (id, between) = (thread.id, &thread.comments[thread.between()]);
        let new = |cm: &CommentBlock| matches!(c.rows.get(cm.head), Some(DiffRow::Comment { new: true, .. }));
        let fold = button(("more-answers", id as usize), format!("{} more", between.len()))
            .icon(if whole { Icon::Unfolded } else { Icon::ChevronRight })
            .small()
            .tooltip(if whole { "List fewer" } else { "Show the answers in between" })
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.flip_whole(Long::Answers(id), cx)));
        // grid: its words start where the answers' do.
        let sign = crate::ui::SMALL_PAD + crate::icon::SIZE_SM + 6.;
        let row = div().flex().items_center().gap_2().pt_2().pl(px(2. * WORDS_AT - sign));
        row.child(fold).children((!whole && between.iter().any(new)).then(|| new_mark(t)))
    }

    pub(in crate::app) fn render_detail(
        &self,
        detail: &Load<Change>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let body = match detail {
            Load::Loading if self.code_comes() => {
                let rows = div().child(skeleton_list(t, CODE_ROWS, crate::app::ITEM_H, "change"));
                let ground = div().flex_1().min_h_0().overflow_hidden();
                let ground = ground.rounded(px(page::IDE_RADIUS)).border_1().border_color(t.code().border);
                let ground = ground.bg(t.code().editor);
                ground.child(held_back("code-loading", rows)).into_any_element()
            }
            Load::Loading if self.reading.on_repo().is_some() => self.repo_loading(t),
            // The read page's skeleton is that page's own frame (`read_skeleton`), so nothing moves
            // when the read lands.
            Load::Loading => {
                let known = self.loading_preview();
                let unknown = known.is_none();
                let skeleton = self.read_skeleton(known, t, cx);
                match unknown {
                    true => held_back("change-loading", skeleton).into_any_element(),
                    false => skeleton.into_any_element(),
                }
            }
            Load::Failed(_) if let Some((known, why)) = self.known_unheard() => {
                self.unread_page(known, why, t, cx).into_any_element()
            }
            Load::Failed(msg) => {
                let text = msg.clone();
                error_state(
                    t,
                    match self.reading.on_repo() {
                        Some(_) => "Could not read this repository",
                        None => "Could not read this change",
                    },
                    msg,
                    vec![
                        button("retry-detail", "Retry")
                            .primary()
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.reload_detail(cx))),
                        button("copy-error", "Copy the message").on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| {
                                this.copy_text("the message", text.clone(), cx)
                            },
                        )),
                    ],
                    self.code.selection.as_ref(),
                    &self.on_select(cx),
                )
                .into_any_element()
            }
            Load::Ready(Change { tag: Some(tag), .. }) => self.render_tag(tag, t, cx).into_any_element(),
            Load::Ready(d) => match self.reading.pane {
                Pane::Overview if d.repo.is_some() => self.render_repo(d, t, cx).into_any_element(),
                Pane::Overview => self.render_read(d, t, cx).into_any_element(),
                Pane::Files => self.render_diff(d, t, cx).into_any_element(),
            },
        };
        let page = div().flex().flex_col().flex_1().min_h_0().child(body);
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .child(self.beside_threads(page, t, cx))
            .children(self.moved_on_pill(t, cx))
    }

    pub(in crate::app) fn moved_on_pill(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let (key, _, waved) = self.reading.moved_on.as_ref()?;
        if *waved
            || self.reading.detail_key.as_ref() != Some(key)
            || !matches!(self.reading.detail(), Some(Load::Ready(_)))
        {
            return None;
        }
        let reading = self.reading.reading_detail();
        Some(
            div().absolute().top_2().left_0().right_0().flex().justify_center().child(
                crate::ui::raised(t)
                    .id("moved-on")
                    .occlude()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pl_3()
                    .pr_1()
                    .py_1()
                    .type_size(Size::Small)
                    .text_color(t.text)
                    .child(crate::select::label("This branch has new commits"))
                    .child(
                        button("moved-on-update", "Refresh page")
                            .small()
                            .primary()
                            .loading(reading)
                            .tooltip("Show the latest commits here. No branches change.")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.take_moved_on(cx))),
                    )
                    .child(
                        button("moved-on-later", "")
                            .icon(Icon::Close)
                            .small()
                            .tooltip("Keep reading this version")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                if let Some((_, _, waved)) = this.reading.moved_on.as_mut() {
                                    *waved = true;
                                }
                                crate::frames::notify(cx);
                            })),
                    ),
            ),
        )
    }
}

impl Known {
    fn of(pr: &PullRequest) -> Self {
        let text = pr.description_raw.as_deref().unwrap_or(&pr.description);
        Self {
            open: pr.state == PrState::Open,
            state: None,
            asked: crate::app::people::rows_of(&pr.reviewers),
            branch: pr.source_branch.clone(),
            title: pr.title.clone().into(),
            branches: format!("{} → {}", pr.source_branch, pr.goes_to()).into(),
            author: pr.author.clone().into(),
            lines: preview_lines(text),
            pictures: text.matches("![").count(),
            pr: Some(pr.clone()),
        }
    }
}

impl Main {
    /// What the list knows of the page in front that was never read, as its host says nothing, and why.
    fn known_unheard(&self) -> Option<(Known, ErrorKind)> {
        Some((self.loading_preview()?, self.reading.detail.as_ref()?.unheard()?))
    }

    pub(super) fn loading_preview(&self) -> Option<Known> {
        let key = self.reading.detail_key.as_ref()?;
        // The rows on screen first, a filter's or the merged ones, where it was opened from.
        let lists = [self.home.shown(), self.home.rows()];
        let info = lists.into_iter().filter_map(|rows| match rows {
            Load::Ready(rows) => Some(rows),
            _ => None,
        });
        let info = info.flat_map(|rows| crate::app::list::infos_of(rows, key.repo())).find(|i| match key {
            DetailKey::Pr { id, .. } => i.pr.as_ref().is_some_and(|p| p.id == *id),
            DetailKey::Draft { branch, .. } => i.branch == *branch,
            _ => false,
        });
        if let Some(info) = info {
            let said = match &info.pr {
                Some(pr) if matches!(key, DetailKey::Pr { .. }) => Known::of(pr),
                _ => Known {
                    open: true,
                    branches: format!("{} → {}", info.branch, info.parent.as_deref().unwrap_or_default())
                        .into(),
                    ..Known::default()
                },
            };
            return Some(Known {
                state: Some(info.state.clone()),
                branch: info.branch.clone(),
                title: info.title.clone().into(),
                ..said
            });
        }
        let DetailKey::Pr { repo, id } = key else { return None };
        let pr = self
            .repos
            .get(*repo)?
            .read
            .ready()?
            .iter()
            .find_map(|b| b.pr.as_ref().filter(|p| p.id == *id))?;
        Some(Known::of(pr))
    }
}

fn preview_lines(text: &str) -> Vec<SharedString> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("![") && !l.starts_with('<'))
        .take(4)
        .map(|l| SharedString::from(l.trim_start_matches(['#', '-', '*', ' ']).replace('`', "")))
        .collect()
}

/// What is written in, on the page itself.
fn field_box(t: &Theme, writing: Div) -> Div {
    div().rounded_lg().border_1().border_color(t.border).bg(t.surface).overflow_hidden().child(writing)
}

/// Where a comment's words start, after its face.
const WORDS_AT: f32 = super::FACE + 8.;

/// Of the code before it is read.
const CODE_ROWS: usize = 12;
const NAMES_GAP: f32 = 12.;
/// On both sides of the name at the head of the code's page.
const NAMED_PAD: f32 = 12.;
/// A window this wide has room in its strip for a title, and a narrower one for the number alone.
const TITLE_FITS: f32 = 1000.;
