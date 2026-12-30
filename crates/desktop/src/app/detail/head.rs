use crate::rule::{Along, Parts, Ruled as _, Side};
use crate::typo::{Size, Typeset};
use crate::{
    app::{
        Handler, Main,
        composer::{MovedPicture, chip},
        film::{Spot, film_title},
        pasted::drop_line,
    },
    change::Change,
    field::TextField,
    icon::{self, Icon},
    inline::Prose,
    markdown::{self, Block, Marker},
    page,
    select::{self, Place, part},
    theme::{DESCRIPTION_LINE, FONT_PROSE, FONT_STEP, Theme, mono},
    ui::{Tips, Tone, button, meta},
};
use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, Context, Div, Entity, FontWeight, MouseButton, SharedString, Stateful, Window,
    div, px, relative,
};
use murdock_core::stack::PrField;
use std::sync::Arc;

const LIST_INDENT: f32 = 22.;

pub(in crate::app) fn markdown_gap(above: Option<&Block>, b: &Block) -> f32 {
    match (above, b) {
        (None, _) => 0.,
        (Some(Block::Item { .. }), Block::Item { .. }) => 0.,
        (Some(Block::Heading { .. }), _) => 12.,
        (Some(_), Block::Heading { .. }) => 32.,
        _ => DESCRIPTION_LINE,
    }
}

/// The same in a description, where a block may be one line: those stand close, as a list does.
pub(super) fn text_gap(above: Option<(&Block, bool)>, b: &Block, line: bool) -> f32 {
    match above {
        Some((_, true)) if line => 4.,
        _ => markdown_gap(above.map(|(b, _)| b), b),
    }
}

fn list_marker(t: &Theme, m: &Marker, k: f32) -> Div {
    let slot = div().flex_shrink_0().w(px(LIST_INDENT * k)).h(px(DESCRIPTION_LINE * k)).flex().items_center();
    match m {
        // grid: the mark's place in its indent, which grows with the letters.
        Marker::Bullet => slot.child(div().ml(px(6. * k)).size(px(5. * k)).rounded_full().bg(t.text_muted)),
        Marker::Number(n, digits) => crate::ui::list_mark(t, n.clone(), *digits, LIST_INDENT * k, 8. * k),
        Marker::Task { done } => {
            let tick =
                div().size(px(14. * k)).rounded(px(3. * k)).border_1().flex().items_center().justify_center();
            slot.child(match done {
                true => tick
                    .border_color(t.accent)
                    .bg(t.accent)
                    .child(icon::draw(Icon::Check, t.text_on_accent).size(px(icon::SIZE_SM * k))),
                false => tick.border_color(t.text_muted),
            })
        }
    }
}

pub(in crate::app) fn prose_block(
    t: &Theme,
    n: usize,
    b: &Block,
    written: &dyn Fn(&Prose) -> Div,
    ground: &crate::scroll::Ground,
    slot: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> Option<Div> {
    lettered_block(t, n, b, written, ground, 1., slot)
}

/// The same in letters `k` times as large.
pub(in crate::app) fn lettered_block(
    t: &Theme,
    n: usize,
    b: &Block,
    written: &dyn Fn(&Prose) -> Div,
    ground: &crate::scroll::Ground,
    k: f32,
    slot: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> Option<Div> {
    Some(match b {
        Block::Heading { level, text } => {
            let size = match level {
                1 => FONT_STEP,
                2 => FONT_PROSE + 2.,
                _ => FONT_PROSE,
            };
            written(text)
                // scale: a heading's step, picked above.
                .text_size(px(size * k))
                .line_height(px((size * 1.3).round() * k))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text)
        }
        Block::Paragraph(text) => written(text).text_color(t.text),
        Block::Item { under, marker, text, .. } => div()
            .flex()
            .items_start()
            .children(under.iter().map(|digits| crate::ui::list_slot(*digits, LIST_INDENT * k, 8. * k)))
            .child(slot(list_marker(t, marker, k).id(("task", n))))
            .child(written(text).flex_1().min_w_0().text_color(t.text)),
        Block::Quote(text) => div()
            .rule(Side::Left, Parts::Quote, t.border)
            // grid: its air, which grows with the letters.
            .pl(px(12. * k))
            .child(written(text).text_color(t.text_muted)),
        // Code keeps its lines: a long one scrolls inside the block, whose edge then fades.
        Block::Code(text) | Block::Diagram(text) => div()
            .rounded_md()
            .overflow_hidden()
            .bg(t.code_ground())
            .font_family(mono())
            .type_grown(Size::Code, k)
            .line_height(relative(1.5))
            .child(
                // A flex box, so the text keeps its own width and the block has something to scroll.
                crate::scroll::x(div().id(("code", n)))
                    .fading(ground.clone().tinted(t.code_ground()), false)
                    .flex()
                    // grid: its air, which grows with the letters.
                    .px(px(12. * k))
                    // grid: the same, and under the smallest ones still the bar's.
                    .pt(px(8. * k))
                    .pb(px((8. * k).max(crate::scroll::BAR)))
                    .child(written(text).flex_none().whitespace_nowrap().text_color(t.text)),
            ),
        Block::Rule => crate::rule::line(Along::Across, Parts::Authored).my_1().bg(t.border),
        Block::Table { .. } | Block::Picture { .. } => return None,
    })
}

impl Main {
    /// Laid over the title: notes where it ends in the page, for the strip to name the page once it is gone.
    pub(super) fn title_ends(&self) -> impl IntoElement + use<> {
        let view = &self.reading.detail_view;
        let (page, end) = (view.overview.clone(), view.title_end.clone());
        let ends = move |b: gpui::Bounds<gpui::Pixels>, _: &mut _, _: &mut _| {
            end.set(Some(f32::from(b.bottom() - page.bounds().top() - page.offset().y)))
        };
        gpui::canvas(ends, |_, _, _, _| {}).absolute().inset_0()
    }

    pub(in crate::app) fn change_title(
        &self,
        d: &Change,
        t: &Theme,
        cx: &mut Context<Self>,
        face: impl Fn(Div) -> Div,
    ) -> Div {
        let on_text = self.on_select(cx);
        let tracker = d.pr.as_ref().and_then(|p| p.tracker.as_ref());
        let within =
            select::Within { column: select::column::PAGE, sel: self.code.selection.as_ref(), on: &on_text };
        let editable = self.pr_text_editable(d);
        let editing = self
            .editing
            .pr_edit
            .as_ref()
            .filter(|e| e.field == PrField::Title && Some(&e.key) == self.reading.detail_key.as_ref())
            .map(|e| e.input.clone());
        let buttons =
            editing.is_some().then(|| {
                // As tall as the title's first line.
                let row = div().flex().flex_none().items_center().gap_1().h(px(super::read::TITLE_LINE));
                row.child(button("title-cancel", "Cancel").small().shortcut("back").on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.escape_pr_edit(window, cx)),
                ))
                .child(
                    button("title-save", "Save").primary().small().on_click(
                        cx.listener(|this, _: &ClickEvent, window, cx| this.save_pr_edit(window, cx)),
                    ),
                )
            });
        let opener = Self::text_opener(editable, PrField::Title, cx);
        // grid: the box is as high as its letters, and the ring stands round it.
        let by_key =
            opener.as_ref().map(|open| opens_by_key(t, "edit-title", "Edit the title", open).inset(px(-2.)));
        let title_text = match editing {
            Some(input) => {
                // grid: the box's 6 px padding taken back, so its text stays flush with the page.
                let open_box = div().rounded_md().bg(written_on(t)).px_1p5().mx(px(-6.));
                face(open_box.flex().flex_1().min_w_0().child(input))
            }
            None => face(
                hoverable(
                    t,
                    editable,
                    select::written_with(
                        &select::in_title(t, t.text),
                        within,
                        (Place::new(part::TITLE, 0, 0), d.title().to_string().into()),
                        &Prose::plain(d.title()).linked(tracker),
                        opener,
                    ),
                )
                .relative()
                .children(by_key)
                .flex_1()
                .min_w_0(),
            )
            .text_color(t.text),
        };
        div().flex().items_start().gap_2().child(title_text).children(buttons)
    }

    pub(in crate::app) fn change_description(
        &self,
        head: Stateful<Div>,
        d: &Change,
        upto: Option<usize>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let editing = self
            .editing
            .pr_edit
            .as_ref()
            .filter(|e| e.field == PrField::Description && Some(&e.key) == self.reading.detail_key.as_ref())
            .map(|e| e.input.clone());
        if let Some(input) = editing {
            self.description_editor(head, input, t, cx)
        } else if d.description.trim().is_empty() && self.pr_text_editable(d) {
            self.description_invitation(head, t, cx)
        } else {
            self.description_prose(head, d, upto, t, cx)
        }
    }

    fn text_opener(editable: bool, field: PrField, cx: &Context<Self>) -> Option<Handler<()>> {
        editable.then(|| {
            let entity = cx.entity();
            Arc::new(move |_: &(), window: &mut Window, cx: &mut gpui::App| {
                entity.update(cx, |this, cx| this.open_pr_edit(field, window, cx))
            }) as Handler<()>
        })
    }

    fn description_editor(
        &self,
        head: Stateful<Div>,
        input: Entity<TextField>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let asking = self.editing.pr_edit.as_ref().is_some_and(|e| e.asking);
        let waits = matches!(self.reading.detail(), Some(crate::app::Load::Ready(c))
            if Self::text_waits_for_push(c, PrField::Description));
        let note = self.editing.pr_edit.as_ref().and_then(|e| {
            let (key, note) = self.editing.media_note.as_ref()?;
            (key == &e.key).then(|| note.clone())
        });
        let actions = match asking {
            true => div()
                .flex()
                .items_center()
                .gap_1()
                .child(meta(t, "Discard your changes?"))
                .child(div().flex_1())
                .child(
                    button("describe-keep", "Keep editing")
                        .small()
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.editing.keep_pr_edit(cx))),
                )
                .child(
                    button("describe-discard", "Discard")
                        .small()
                        .tone(Tone::Danger)
                        .shortcut("back")
                        .on_click(
                            cx.listener(|this, _: &ClickEvent, window, cx| this.close_pr_edit(window, cx)),
                        ),
                ),
            false => div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().flex_1())
                .child(button("describe-cancel", "Cancel").small().shortcut("back").on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.escape_pr_edit(window, cx)),
                ))
                .children(waits.then(|| {
                    button("describe-now", "Send now")
                        .small()
                        .tooltip("Reviewers see it at once, before the commits it is about")
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.save_pr_edit_as(true, window, cx)
                        }))
                }))
                .child({
                    let save = button("describe-save", "Save").primary().small().sends();
                    save.when(waits, |b| b.tooltip("Kept here, and goes out when you push")).on_click(
                        cx.listener(|this, _: &ClickEvent, window, cx| this.save_pr_edit(window, cx)),
                    )
                }),
        };
        head.child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                // grid: the frame stands outside the text's box — its 12 px padding and 1 px
                // border — so the text stays where it was read, 8 px under the facts.
                .mx(px(-OUTSET))
                .max_w(px(BOX_W))
                .mt(px(-1.)) // grid: the frame's border
                .child(
                    self.drops_where_aimed(div().id("describe-drop"), t, cx)
                        .flex()
                        .flex_col()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(written_on(t))
                        .border_1()
                        .border_color(t.border_focused)
                        .capture_action(cx.listener(|this, _: &crate::field::Paste, _, cx| {
                            if this.paste_picture(cx) {
                                cx.stop_propagation();
                            }
                        }))
                        .type_size(Size::Prose)
                        .line_height(px(DESCRIPTION_LINE))
                        .text_color(t.text)
                        // grid: the library's field keeps 10 px free at its right for the caret;
                        // given back, its lines wrap where the prose's do.
                        .child(self.edit_parts(input, t, cx).mr(px(-10.))),
                )
                .children(note.map(|note| {
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            meta(t, select::read_ticked(note))
                                .text_color(t.warning)
                                .whitespace_normal()
                                .flex_1()
                                .min_w_0(),
                        )
                        .children(self.files_fix("describe-files", cx))
                }))
                .child(actions),
        )
    }

    /// Pictures dropped on the description's editor go where the caret is, which goes with the pointer.
    fn drops_where_aimed(&self, el: Stateful<Div>, t: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let (accent, me) = (t.accent, cx.entity());
        let el = Self::takes_dropped(el, move |s| s.border_color(accent).border_2(), Self::drop_pictures, cx);
        murdock_kit::drop::aims(el, move |at, window, cx| {
            me.update(cx, |this, cx| this.aim_drop(at, window, cx))
        })
    }

    fn description_invitation(
        &self,
        head: Stateful<Div>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let open = Self::text_opener(true, PrField::Description, cx);
        let by_key = open.as_ref().map(|open| {
            opens_by_key(t, "edit-description", "Add a description", open).inset(px(-1.)) // grid: the box's border
        });
        let invites = outset(t, true, div()).max_w(px(BOX_W)).children(by_key).id("describe");
        head.child(
            Self::takes_dropped(invites, drop_line(t, Side::Bottom), Self::drop_pictures, cx)
                .pt_2()
                .cursor_text()
                .type_size(Size::Prose)
                .line_height(px(DESCRIPTION_LINE))
                .text_color(t.text_muted)
                .child("Add a description…")
                .on_click(move |_, window, cx| {
                    if let Some(open) = &open {
                        open(&(), window, cx)
                    }
                }),
        )
    }

    pub(in crate::app) fn description_prose(
        &self,
        head: Stateful<Div>,
        d: &Change,
        upto: Option<usize>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let editable = self.pr_text_editable(d);
        let tracker = d.pr.as_ref().and_then(|p| p.tracker.as_ref());
        let on_text = self.on_select(cx);
        let within =
            select::Within { column: select::column::PAGE, sel: self.code.selection.as_ref(), on: &on_text };
        let me = cx.entity();
        let blocks = d.description.blocks();
        let room = self.reading.stand().text;
        // The box turns the editor's colour under the pointer, and what fades in it fades into that.
        let ground = crate::scroll::Ground::of(t.background);
        let ground = if editable { ground.under(DESCRIBE, written_on(t)) } else { ground };
        let mut tables: std::collections::HashMap<usize, Div> = blocks
            .iter()
            .enumerate()
            .filter_map(|(n, b)| match b {
                Block::Table { table, .. } => {
                    let place = crate::app::tables::Place {
                        editable,
                        full: false,
                        room: Some(room),
                        letters: 1.,
                        tracker,
                        ground: ground.clone(),
                        within,
                        at: (part::BODY, n),
                    };
                    Some((table.nth, self.editing.table_view(table, place, t, cx)))
                }
                _ => None,
            })
            .collect();
        let mut recordings: std::collections::HashMap<usize, Stateful<Div>> = blocks
            .iter()
            .enumerate()
            .filter_map(|(n, b)| match b {
                Block::Picture { url, fallback, .. } if !self.reading.one_line(n) => {
                    Some((n, self.description_recording(("recording", n), url, &fallback.text, t, cx)?))
                }
                _ => None,
            })
            .collect();
        let mut block = div().flex().flex_col().pt_2();
        let mut last: Option<(&Block, bool)> = None;
        let mut tasks = 0;
        // What stands under a block: a picture's caption, a chart's note.
        let beside = |n, line, says: SharedString| {
            select::read_at(within.column, Place::new(part::BODY, n, line), says)
        };
        for (n, b) in blocks.iter().enumerate().take(upto.unwrap_or(usize::MAX)) {
            let fills = recordings.contains_key(&n);
            let written = |p: &Prose| {
                let said = crate::markdown::said(blocks, n).unwrap_or_default();
                select::written_with(
                    t,
                    within,
                    (Place::new(part::BODY, n, 0), said),
                    &p.clone().linked(tracker),
                    Self::text_opener(editable, PrField::Description, cx),
                )
                .debug_selector(move || format!("described-{n}"))
            };
            let el = match b {
                Block::Item { marker: Marker::Task { done }, .. } => {
                    let (nth, done) = (tasks, *done);
                    tasks += 1;
                    prose_block(t, n, b, &written, &ground, |slot| match editable {
                        true => slot
                            .cursor_pointer()
                            .tip(if done { "Mark not done" } else { "Mark done" })
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                this.toggle_task(nth, cx);
                            })),
                        false => slot,
                    })
                    .unwrap_or_else(div)
                }
                Block::Paragraph(text) if let Some(says) = murdock_core::forge::charts::says(&text.text) => {
                    crate::app::diagrams::aside(t, beside(n, 1, says.into()))
                }
                Block::Heading { .. }
                | Block::Paragraph(_)
                | Block::Item { .. }
                | Block::Quote(_)
                | Block::Code(_)
                | Block::Rule => prose_block(t, n, b, &written, &ground, |s| s).unwrap_or_else(div),
                Block::Diagram(text) => match self.diagram_block(n, &text.text, t, &me) {
                    Ok(chart) => div().child(chart),
                    Err(no) if no.too_large && no.picture.is_none() => crate::app::diagrams::too_large(
                        t,
                        &text.text,
                        beside(n, 1, crate::app::diagrams::TOO_LARGE.into()),
                        || prose_block(t, n, b, &written, &ground, |s| s).unwrap_or_else(div),
                    ),
                    Err(no) => {
                        let picture = no.picture.clone().and_then(|p| self.chart_picture(n, p, &me));
                        let said = if picture.is_none() {
                            prose_block(t, n, b, &written, &ground, |s| s)
                        } else {
                            None
                        };
                        let why = format!("Not drawn: {}", no.why);
                        div()
                            .children(picture)
                            .children(said)
                            .child(crate::app::diagrams::aside(t, beside(n, 1, why.into())))
                    }
                }
                .children(
                    murdock_core::forge::charts::stays(&text.text)
                        .map(|s| crate::app::diagrams::aside(t, beside(n, 2, s.into()))),
                ),
                Block::Table { table, .. } => tables.remove(&table.nth).unwrap_or_else(|| div()),
                Block::Picture { url, .. } if self.reading.one_line(n) => {
                    let line = self.mention(n, t, cx).map(|line| match editable {
                        // Beside the name, not over a picture's corner.
                        true => {
                            self.movable(line, n, url, |bin| bin.relative().top_0().right_0().size_6(), t, cx)
                        }
                        false => line,
                    });
                    div().flex().children(line)
                }
                Block::Picture { url, fallback, caption, asked } => {
                    match recordings.remove(&n).or_else(|| {
                        // A README says how large its pictures are, as its hosts have it.
                        let picture = match asked.filter(|_| d.repo.is_some()) {
                            Some(asked) => crate::ui::asked_picture(t, url, asked)?,
                            None => crate::ui::hosted_picture(t, url, None)?,
                        };
                        Some(self.picture_frame(("picture", n), picture, url.clone(), &me))
                    }) {
                        Some(frame) => {
                            let frame = match editable {
                                true => self.movable(frame, n, url, |bin| bin, t, cx),
                                false => frame,
                            };
                            let caption = caption
                                .as_ref()
                                .map(|c| picture_caption(t, ("caption", n), beside(n, 1, c.clone().into())));
                            // A part of the column needs the column to be a part of.
                            let part = d.repo.is_some() && matches!(asked, Some(markdown::Asked::Part(_)));
                            pictured(frame.into_any_element(), caption, fills || part)
                        }
                        None => written(fallback).text_color(t.text),
                    }
                }
            };
            // The gap above a block is padding round it, so a drag over the gap lands before it. It is
            // not the block's own: a code block's colour, a quote's bar and a table's buttons start
            // where the block does.
            let line = self.reading.one_line(n);
            let el = div().pt(px(text_gap(last, b, line))).child(el);
            let said = crate::markdown::said(blocks, n);
            let el = select::says(el, within.column, Place::new(part::BODY, n, 0), said);
            let el = if editable {
                let accent = t.accent;
                let el = el
                    .drag_over::<MovedPicture>(move |style, from, _, _| match from.0 < n {
                        true => style.rule(Side::Bottom, Parts::DropHere, accent),
                        false => style.rule(Side::Top, Parts::DropHere, accent),
                    })
                    .on_drop(
                        cx.listener(move |this, from: &MovedPicture, _, cx| this.move_picture(from.0, n, cx)),
                    );
                // One dropped on a block goes in before it, where the line shows.
                let put = move |this: &mut Self, files, cx: &mut Context<Self>| {
                    this.drop_pictures_at(files, Some(n), cx)
                };
                Self::takes_dropped(el, drop_line(t, Side::Top), put, cx)
            } else {
                el
            };
            block = block.child(el);
            last = Some((b, line));
        }
        let block = if editable {
            // Under the last block, a drop goes at the end; its line shows only there. It stands below the
            // blocks' box, so it takes its own drops.
            let end = div().absolute().left_0().right_0().top(gpui::relative(1.)).h_4();
            let end = Self::takes_dropped(end, drop_line(t, Side::Top), Self::drop_pictures, cx);
            let block = block.id("describe-read-drop").relative().child(end);
            Self::takes_dropped(block, |s| s, Self::drop_pictures, cx).into_any_element()
        } else {
            block.into_any_element()
        };
        let cut =
            upto.is_some_and(|keep| keep < blocks.len() && !matches!(blocks[keep - 1], Block::Diagram(_)));
        let by_key = Self::text_opener(editable, PrField::Description, cx).map(|open| {
            opens_by_key(t, "edit-description", "Edit the description", &open).inset(px(-1.)) // grid: the box's border
        });
        let read = div().relative().children(by_key).child(block);
        head.child(
            // Its gaps and its edges are its text's: a drag may begin in them.
            select::ground(outset(t, editable, read), within.column, &on_text)
                .max_w(px(if editable { BOX_W } else { page::PROSE_W }))
                .type_size(Size::Prose)
                .line_height(px(DESCRIPTION_LINE))
                .children(cut.then(|| {
                    let foot = crate::ui::fade(t.background, px(DESCRIPTION_LINE)).rounded_b_lg();
                    foot.when(editable, |f| f.group_hover(DESCRIBE, |s| s.bg(crate::ui::fading(t.editor))))
                })),
        )
    }

    fn edit_parts(&self, input: Entity<TextField>, t: &Theme, cx: &mut Context<Self>) -> Div {
        let mut col = div().flex().flex_col().gap_2().child(input);
        let Some(edit) = self.editing.pr_edit.as_ref() else { return col };
        for (i, p) in edit.pictures.iter().enumerate() {
            let (line, field) = (&p.line, &p.text);
            let (alt, url) =
                markdown::picture_line(line).map(|(a, u)| (a.to_string(), u.to_string())).unwrap_or_default();
            let recording = self.description_recording(("edit-recording", i), &url, &alt, t, cx);
            let fills = recording.is_some();
            let face = recording.or_else(|| {
                let picture = crate::ui::hosted_picture(t, &url, None)?;
                Some(self.picture_frame(("edit-picture", i), picture, url.clone(), &cx.entity()))
            });
            let picture = match face {
                Some(frame) => {
                    let key = SharedString::from(format!("edit-picture-{i}-{url}"));
                    let bin = self.picture_bin(
                        ("edit-picture", i),
                        &key,
                        t,
                        cx.listener(move |this, _: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.editing.remove_edit_picture(i, window, cx)
                        }),
                    );
                    crate::reveal::over(frame, key, bin).into_any_element()
                }
                None => meta(t, select::read(line.clone())).into_any_element(),
            };
            // The caption is set on the picture itself, in the field just under it.
            let caption = picture_caption(t, ("edit-caption", i), p.caption.clone());
            col = col.child(pictured(picture, Some(caption), fills)).child(field.clone());
        }
        col
    }

    /// A recording in the description, where it stands in the text and as wide: its first frames with the
    /// play mark, and after a press itself, playing.
    pub(super) fn description_recording(
        &self,
        (name, n): (&'static str, usize),
        url: &str,
        alt: &str,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let film = murdock_core::artifact_files::is_recording(alt, url);
        film.then(|| {
            let (el, plays) = self.recording((name, n).into(), Spot::Text, url, alt, t, cx);
            if plays { el } else { el.on_click(Self::plays(Spot::Text, url, alt, cx.entity())) }
        })
    }

    /// Recording `n` of comment `id`, on the page and beside the code alike.
    pub(in crate::app) fn comment_recording(
        &self,
        (id, n): (u64, usize),
        url: &str,
        alt: &str,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = format!("film-{id}-{n}");
        let spot = Spot::Comment(id, n);
        let (el, plays) = self.recording(SharedString::from(&name).into(), spot, url, alt, t, cx);
        let el = el.debug_selector(move || name);
        if plays {
            return el.into_any_element();
        }
        crate::ui::control(t, el)
            .named(gpui::Role::Button, Some(format!("Play {}", film_title(alt)).into()))
            .on_click(Self::plays(spot, url, alt, cx.entity()))
            .into_any_element()
    }

    /// A press on the recording at `url`, which plays it at `spot`.
    fn plays(
        spot: Spot,
        url: &str,
        alt: &str,
        me: Entity<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + use<> {
        let (url, title) = (url.to_string(), film_title(alt).to_string());
        move |_, _, cx| {
            cx.stop_propagation();
            me.update(cx, |this, cx| this.press_film(&url, &title, spot, cx));
        }
    }

    /// A recording where it stands: its first frames with the play mark, and after a press itself, playing. Whether
    /// it does is said beside it: until then the press that starts it is the caller's.
    fn recording(
        &self,
        id: gpui::ElementId,
        spot: Spot,
        url: &str,
        alt: &str,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> (Stateful<Div>, bool) {
        use super::super::media::{Face, face_of};
        let source = url.strip_prefix("file://").unwrap_or(url).to_string();
        let known = face_of(&source);
        let frame = div()
            .id(id)
            .relative()
            .w_full()
            .aspect_ratio(16. / 9.) // scale: a recording's frame
            .rounded_lg()
            .overflow_hidden()
            .border_1()
            .border_color(t.border)
            .bg(t.background);
        if let Some(Face::Made { file, .. }) = &known
            && let Some(plays) = self.film_in_text(file, spot, t, cx)
        {
            return (frame.child(plays), true);
        }
        let face = match known {
            Some(Face::Missing) => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(icon::draw(Icon::Play, t.text_muted).size(px(icon::SIZE)))
                .into_any_element(),
            Some(Face::Made { frame: None, .. }) if spot != Spot::Text => {
                let (says, to) = (SharedString::from(film_title(alt).to_string()), url.to_string());
                let link = div()
                    .id("film-link")
                    .debug_selector(|| "film-link".into())
                    .text_color(t.accent)
                    .cursor_pointer()
                    .child(says);
                let link = link.tip("Open it in the browser").on_click(move |_: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    cx.open_url(&to)
                });
                let why = meta(t, select::label(format!("· {}", markdown::UNPLAYED)));
                let line = div().flex().items_center().gap_1().type_size(Size::Small).child(link).child(why);
                div().size_full().flex().items_center().justify_center().child(line).into_any_element()
            }
            _ => self.recording_face(&source, gpui::ObjectFit::Contain, t, cx),
        };
        (frame.cursor_pointer().tip(format!("Play {}", film_title(alt))).child(face), false)
    }

    /// A picture that a press opens large. `of` is the comment it stands in, none for the description.
    fn picture_frame(
        &self,
        id: impl Into<gpui::ElementId>,
        picture: AnyElement,
        url: String,
        me: &Entity<Self>,
    ) -> Stateful<Div> {
        let (view, shows) = (me.clone(), url.clone());
        self.picture_held(id, picture, url, me).on_click(move |_: &ClickEvent, _, cx| {
            cx.stop_propagation();
            view.update(cx, |this, cx| this.view_picture(&shows, None, cx))
        })
    }

    /// A picture with the menu of its file, which what shows it opens large.
    pub(in crate::app) fn picture_held(
        &self,
        id: impl Into<gpui::ElementId>,
        picture: AnyElement,
        url: String,
        me: &Entity<Self>,
    ) -> Stateful<Div> {
        div().id(id).relative().child(picture).cursor_pointer().on_mouse_down(MouseButton::Right, {
            let me = me.clone();
            move |ev: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                // The file is looked for on the click, never while drawing.
                let Some(path) = murdock_core::artifact_files::cached(&url) else { return };
                me.update(cx, |this, cx| this.picture_menu(path, ev.position, window, cx))
            }
        })
    }

    /// A picture of a text that can be changed: dragged to another place in it, or taken out.
    fn movable(
        &self,
        picture: Stateful<Div>,
        n: usize,
        url: &str,
        place: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let key = SharedString::from(format!("picture-{n}-{url}"));
        let bin = self.picture_bin(
            ("picture", n),
            &key,
            t,
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.delete_picture(n, cx)
            }),
        );
        murdock_kit::drop::picks_up(
            crate::reveal::over(picture, key, place(bin)),
            MovedPicture(n),
            chip(t, "Move picture"),
            |_, _| Box::new(|_, _| ()),
        )
    }

    fn picture_bin(
        &self,
        (name, n): (&'static str, usize),
        key: &SharedString,
        t: &Theme,
        on: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> Stateful<Div> {
        let key = key.clone();
        div()
            .id(gpui::ElementId::NamedInteger(format!("{name}-bin").into(), n as u64))
            .absolute()
            .top(px(6.))
            .right(px(6.))
            .size(px(26.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .bg(gpui::black().opacity(0.6))
            .hover(|s| s.bg(t.error))
            .cursor_pointer()
            .tip("Remove from the description")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(
                move |ev, window, cx| {
                    if crate::reveal::meant(&key) { on(ev, window, cx) } else { cx.stop_propagation() }
                },
            )
            .child(icon::draw(Icon::Delete, gpui::white()))
    }
}

/// The ground of the title and of the description, under the pointer and open for editing.
fn written_on(t: &Theme) -> gpui::Hsla {
    t.editor
}

/// The description's box, where a click opens it for editing: drawn outside the text — the open
/// editor's own frame — so the text stays on the page's edge and the editor opens where the box was.
fn outset(t: &Theme, editable: bool, el: Div) -> Div {
    match editable {
        true => lights(DESCRIBE, el)
            .group(DESCRIBE)
            .relative()
            .rounded_lg()
            .px_3()
            .pb_2()
            .border_1()
            .border_color(gpui::transparent_black())
            .mx(px(-OUTSET))
            .mt(px(-1.)) // grid: the border over the text's own 8 px
            .mb(px(-9.)) // grid: the 8 px padding and border under the text
            .hover(|s| s.bg(written_on(t))),
        false => el,
    }
}

const DESCRIBE: &str = "describe-box";

/// How far the description's box and editor stand out past the text on each side: 12 px of
/// padding and a 1 px border. A column that clips leaves this much room round its text.
pub(in crate::app) const OUTSET: f32 = 13.;

/// The description's box, read or open for editing: the column and its standing out on both sides,
/// so the text is as wide open as it was read.
const BOX_W: f32 = page::PROSE_W + 2. * OUTSET;

/// Named, as gpui draws what has no name again only when something else does: its fill stayed as it was when the
/// page opened under the pointer.
fn lights(name: &'static str, mut el: Div) -> Div {
    el.interactivity().element_id = Some(name.into());
    el
}

/// The way into a text for whoever has no pointer, laid over the box that lights up under one. The text under it is
/// pressed and selected as ever.
fn opens_by_key(t: &Theme, id: &'static str, name: &'static str, open: &Handler<()>) -> crate::ui::Control {
    let open = open.clone();
    crate::ui::control(t, div().id(id).debug_selector(move || id.into()).absolute().inset_0())
        .named(gpui::Role::Button, Some(name.into()))
        .by_keys_alone()
        .on_click(move |_, window, cx| open(&(), window, cx))
}

fn hoverable(t: &Theme, editable: bool, el: Div) -> Div {
    match editable {
        // grid: the box's 6 px padding taken back, so its text stays flush with the page.
        true => lights("title-box", el).rounded_md().px_1p5().mx(px(-6.)).hover(|s| s.bg(written_on(t))),
        false => el,
    }
}

/// A picture's caption, under it, as the hosts that show one set it: the words in the page, the
/// field in the editor, in the same place.
fn picture_caption(t: &Theme, id: (&'static str, usize), caption: impl IntoElement) -> Stateful<Div> {
    div().id(id).pt_1().type_size(Size::Small).text_color(t.text_muted).child(caption)
}

/// A picture with its caption in one box as wide as the picture: the caption takes the picture's
/// width and wraps in it, rather than widening the box. A recording `fills` the text's width: it has none
/// of its own.
fn pictured(picture: AnyElement, caption: Option<Stateful<Div>>, fills: bool) -> Div {
    let caption = caption.map(|c| c.w_0().min_w_full());
    let column = div().flex().flex_col().when(fills, |d| d.w_full());
    div().flex().child(column.child(picture).children(caption))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Load, Read, Repo, tabs::DetailKey};
    use gpui::{Bounds, Modifiers, Pixels, Point, Render, TestAppContext, VisualTestContext, point};
    use murdock_core::forge::{ProviderKind, fake::FakeForge};
    use murdock_core::git::Git;
    use murdock_core::session::Session;

    /// A recording and its caption in a column of 300.
    struct Captioned;

    impl Render for Captioned {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let recording = div().w_full().aspect_ratio(16. / 9.).debug_selector(|| "recording".into());
            let caption = div().id("caption").child("What it shows");
            div().w(px(300.)).child(pictured(recording.into_any_element(), Some(caption), true))
        }
    }

    #[gpui::test]
    fn a_picture_is_as_large_as_it_is_asked_to_be_and_no_larger_than_it_is(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("logo.gif");
        std::fs::write(&file, b"GIF89a\xf0\0\xf0\0\0\0\0").unwrap();
        let (_, cx) = cx.add_window_view(|_, _| Half(file));
        let mut tall = |name| cx.debug_bounds(name).unwrap().size.height;
        assert_eq!((tall("half"), tall("high"), tall("wide")), (px(150.), px(60.), px(240.)));
    }

    #[gpui::test]
    fn a_recording_with_a_caption_is_as_wide_as_the_text(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| Captioned);
        assert_eq!(cx.debug_bounds("recording").unwrap().size.width, px(300.));
    }

    /// A picture of 240 by 240 in a column of 300, asked to be half of it.
    struct Half(std::path::PathBuf);

    impl Render for Half {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let t = Theme::of(window);
            let url = format!("file://{}", self.0.display());
            let sized = |asked| crate::ui::asked_picture(t, &url, asked).expect("the file is there");
            let one = |asked, fills, name: &'static str| {
                pictured(
                    div()
                        .child(div().flex().child(sized(asked)).debug_selector(move || name.into()))
                        .into_any_element(),
                    None,
                    fills,
                )
            };
            use crate::markdown::Asked;
            div()
                .w(px(300.))
                .flex()
                .flex_col()
                .child(one(Asked::Part(50), true, "half"))
                .child(one(Asked::High(60), false, "high"))
                .child(one(Asked::Wide(900), false, "wide"))
        }
    }

    /// A block of code with one line far longer than the 300 it stands in.
    struct Code;

    impl Render for Code {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let t = Theme::of(window);
            let on: Handler<select::Drag> = Arc::new(|_, _, _| {});
            let within = select::Within { column: select::column::PAGE, sel: None, on: &on };
            let written =
                |p: &Prose| select::prose(t, within, 0, p.text.clone()).debug_selector(|| "code-text".into());
            let block = Block::Code(Prose::plain("a line of code that runs on past its block ".repeat(6)));
            let ground = crate::scroll::Ground::of(t.background);
            let code = prose_block(t, 0, &block, &written, &ground, |s| s);
            div()
                .size_full()
                .child(crate::scroll::watch())
                .child(div().debug_selector(|| "code-block".into()).w(px(300.)).children(code))
        }
    }

    /// Text only as wide as its block leaves nothing to scroll, and the line's end out of reach.
    #[gpui::test]
    fn a_long_line_of_code_keeps_its_width_and_scrolls_inside_its_block(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| Code);
        cx.run_until_parked();
        let (block, text) = (cx.debug_bounds("code-block").unwrap(), cx.debug_bounds("code-text").unwrap());
        assert!(text.size.width > block.size.width * 2., "the line keeps its width: {text:?} in {block:?}");
        cx.simulate_event(gpui::ScrollEvent {
            position: block.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(-120.), px(0.))),
            ..Default::default()
        });
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let moved = cx.debug_bounds("code-text").unwrap();
        assert_eq!(moved.left(), text.left() - px(120.), "and the wheel takes it along");
    }

    const TEXT: &str = "The text above the table.\n\n| Plan | Limit |\n|---|---|\n| free | 60/min |\n\
                        | team | 600/min |\n\nThe text under it.\n";

    /// What of the window's pull request a test's own window draws.
    #[derive(Clone, Copy)]
    enum Draws {
        /// The description, by the window's own code.
        Description,
        /// The description in a page this high that scrolls.
        Within(f32),
        /// The read page's scrolling column, 400 of text and far taller than its 300.
        Column,
        /// The same text as a Markdown file on the page's paper.
        Paper,
    }

    struct Page {
        main: Entity<Main>,
        draws: Draws,
    }

    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let t = Theme::of(window);
            let draws = self.draws;
            crate::scroll::new_frame();
            let drawn = self.main.update(cx, |m, cx| {
                let m: &Main = m;
                let Some(Load::Ready(c)) = m.reading.detail() else { return div().into_any_element() };
                match draws {
                    Draws::Description | Draws::Within(_) => {
                        m.change_description(div().id("head"), c, None, t, cx).into_any_element()
                    }
                    Draws::Column => {
                        // A card that clips, as code stands in, with text a drag may start on.
                        let card = div().relative().h(px(100.)).overflow_hidden();
                        let on: Handler<select::Drag> = Arc::new(|_, _, _| {});
                        let within = select::Within { column: select::column::PAGE, sel: None, on: &on };
                        let card = card.child(select::prose(t, within, 0, "The text."));
                        let text =
                            div().debug_selector(|| "text".into()).w(px(400.)).h(px(3000.)).child(card);
                        let column = m.read_scroller(text, 400., t);
                        div().h(px(300.)).flex().px_8().child(column).into_any_element()
                    }
                    Draws::Paper => {
                        let lines = Default::default();
                        let on = crate::app::media::Paper { measure: 800., letters: 1., lines: &lines };
                        m.artifact_prose(0, c.description.blocks(), on, t, cx)
                            .debug_selector(|| "paper".into())
                            .into_any_element()
                    }
                }
            });
            // Wider than the description's own 800, which is the room the window's code counts on.
            let framed = div().w(px(880.)).p_4().child(drawn);
            let page = match draws {
                Draws::Within(high) => {
                    let page = div().id("page").debug_selector(|| "page".into()).h(px(high));
                    crate::scroll::y(page.child(framed)).into_any_element()
                }
                _ => framed.into_any_element(),
            };
            div().size_full().child(crate::scroll::watch()).child(page)
        }
    }

    /// A window that holds `text` as the description of my own pull request on a fake host.
    fn held(cx: &mut TestAppContext, text: &str) -> (Entity<Main>, Arc<FakeForge>, tempfile::TempDir) {
        cx.update(|cx| {
            crate::field::init(cx);
        });
        let dir = tempfile::tempdir().unwrap();
        let made = std::process::Command::new("git")
            .args(["init", "-q", "-b", "main"])
            .current_dir(dir.path())
            .status()
            .unwrap();
        assert!(made.success());
        let forge = Arc::new(FakeForge::new(ProviderKind::GitHub));
        let asked = murdock_core::forge::CreatePr {
            title: "feat".into(),
            description: text.into(),
            ..murdock_core::forge::fake::opens("feat", "main")
        };
        let id = murdock_core::forge::Forge::create_pr(&*forge, &asked).unwrap().id;
        let session = Arc::new(Session::over(Git::open(dir.path()).unwrap(), forge.clone()).unwrap());
        let mut first = cx.clone();
        let (main, app) = first.add_window_view(Main::new);
        app.run_until_parked();
        let key = DetailKey::Pr { repo: 0, id };
        main.update(app, |m, cx| {
            m.repos.push(Repo::of(session));
            let mut page = crate::change::tests::pr_change(Vec::new());
            let pr = page.pr.as_mut().unwrap();
            (pr.id, pr.description) = (id, text.into());
            page.description = text.to_string().into();
            // Of two kinds, so the page's size stands over the dashed rule that opens them.
            let count = murdock_core::review::kinds::Count { files: 1, added: 1, removed: 0 };
            page.kinds = murdock_core::review::kinds::Kind::ALL.iter().take(2).map(|k| (*k, count)).collect();
            m.reading.detail_key = Some(key.clone());
            m.reading.detail = Some(Read::new());
            m.deliver(&key, Ok(page), cx);
        });
        app.run_until_parked();
        (main, forge, dir)
    }

    /// A window of its own that draws `draws` of what `main` holds, and again whenever that changes.
    fn shown<'a>(
        window: &'a mut TestAppContext,
        main: &Entity<Main>,
        draws: Draws,
    ) -> &'a mut VisualTestContext {
        let (_, cx) = window.add_window_view(|_, cx| {
            cx.observe(main, |_, _, cx| cx.notify()).detach();
            Page { main: main.clone(), draws }
        });
        cx.run_until_parked();
        cx
    }

    fn drawn(cx: &mut VisualTestContext, of: &'static str) -> Bounds<Pixels> {
        cx.debug_bounds(of).unwrap_or_else(|| panic!("{of} is drawn"))
    }

    #[gpui::test]
    fn the_text_of_a_numbered_list_starts_at_one_line(cx: &mut TestAppContext) {
        let list: String = (1..=100).map(|n| format!("{n}. Item\n")).collect();
        let (main, _, _dir) = held(cx, &list);
        let page = shown(cx, &main, Draws::Description);
        let [one, ten, hundred] = [(0, "mark 1."), (9, "mark 10."), (99, "mark 100.")].map(|(n, mark)| {
            let text = page.debug_bounds(Box::leak(format!("described-{n}").into_boxed_str())).unwrap();
            assert_eq!(drawn(page, mark).top(), text.top(), "{mark} stands on the line of its text");
            (text.left(), text.left() - drawn(page, mark).right(), drawn(page, mark).left())
        });
        assert_eq!((one.0, one.1), (ten.0, ten.1));
        assert_eq!((one.0, one.1), (hundred.0, hundred.1));
        assert_eq!(one.1, px(8.));
        assert!(hundred.2 >= px(16.), "the widest starts inside the text's own edge");
    }

    #[gpui::test]
    fn an_item_under_a_number_starts_where_its_text_does(cx: &mut TestAppContext) {
        for (number, deep) in [("1", "   "), ("10", "  "), ("10", "    "), ("100", "     ")] {
            let (main, _, _dir) = held(cx, &format!("{number}. Item\n{deep}- Under it"));
            let page = shown(cx, &main, Draws::Description);
            let [over, under] = ["described-0", "described-1"].map(|text| drawn(page, text).left());
            assert_eq!(under - px(LIST_INDENT), over, "the mark under {number}., {} spaces in", deep.len());
        }
    }

    /// The pointer held at `at` with the button down for `ticks` frames of the clock.
    fn hold(cx: &mut VisualTestContext, at: Point<Pixels>, ticks: usize) {
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        for _ in 0..ticks {
            cx.executor().advance_clock(std::time::Duration::from_millis(16));
            cx.run_until_parked();
        }
    }

    fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        for part in [0.3, 0.7, 1.] {
            let at = point(from.x + (to.x - from.x) * part, from.y + (to.y - from.y) * part);
            cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
            cx.run_until_parked();
        }
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
    }

    /// Reading it again as it is drawn would hold up the window's thread.
    #[gpui::test]
    fn a_description_is_read_when_it_arrives_and_a_chart_too_large_is_one_line(cx: &mut TestAppContext) {
        let chart = format!("```mermaid\nflowchart TD\n  A[{}] --> B\n```", "w".repeat(40_000));
        let (main, _forge, _dir) =
            held(cx, &format!("Why.\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n{chart}\n\nHow."));
        let read = crate::markdown::READS.get();
        let cx = shown(cx, &main, Draws::Within(600.));
        cx.update(|_, cx| main.update(cx, |m, cx| m.diagrams_follow(cx)));
        cx.run_until_parked();
        for _ in 0..3 {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
        drawn(cx, "described-3");
        assert!(cx.debug_bounds("described-2").is_none(), "its text is behind a press");
        let press = drawn(cx, "too-large").center();
        cx.simulate_click(press, Modifiers::none());
        cx.run_until_parked();
        drawn(cx, "described-2");
        assert_eq!(crate::markdown::READS.get(), read, "no text is read again to draw it");
    }

    /// However many it has: with fewer kept than a page shows, they would be laid out again for ever.
    #[gpui::test]
    fn every_chart_of_a_page_is_laid_out_once(cx: &mut TestAppContext) {
        let text = |name: &str, n: usize| -> String {
            (0..n).map(|n| format!("```{name}\nflowchart TD\n  A{n} --> B\n```\n\n")).collect()
        };
        let (main, _forge, _dir) = held(cx, &text("mermaid", 24));
        let mut settled = |text: Option<String>| {
            main.update(cx, |m, cx| {
                if let Some(text) = text {
                    let mut page = crate::change::tests::pr_change(Vec::new());
                    page.description = text.into();
                    let key = m.reading.detail_key.clone().unwrap();
                    m.reading.detail = Some(Read::new());
                    m.deliver(&key, Ok(page), cx);
                }
                m.diagrams_follow(cx);
            });
            cx.run_until_parked();
            let mut again = |_: &i32| {
                main.update(cx, |m, cx| m.diagrams_follow(cx));
                let again = main.read_with(cx, |m, _| m.diagrams.drawing.is_some());
                cx.run_until_parked();
                again
            };
            let again = (0..4).filter(&mut again).count();
            (again, main.read_with(cx, |m, _| m.diagrams.kept.len()))
        };
        assert_eq!(settled(None), (0, 24));
        assert_eq!(settled(Some(text("mermaid", 25))), (0, 25), "one more is no reason to begin again");
        assert_eq!(settled(Some(text("Mermaid", 30))), (0, 30), "by any name");
    }

    /// A cell opened by the drag that ends in it would be saved to the host by the next click, with nothing
    /// typed. Counted here: what is opened, and what the fake host is sent.
    #[gpui::test]
    fn a_drag_between_texts_opens_nothing_and_only_a_changed_cell_is_sent_to_the_host(
        cx: &mut TestAppContext,
    ) {
        let (main, forge, _dir) = held(cx, TEXT);
        let mut second = cx.clone();
        let cx = shown(&mut second, &main, Draws::Description);

        let open = |cx: &mut VisualTestContext| {
            main.read_with(cx, |m, _| (m.editing.table_cell.is_some(), m.editing.pr_edit.is_some()))
        };
        let sent = |cx: &mut VisualTestContext, wait: bool| {
            // A write runs off the main thread: give it its time before saying what was sent.
            for _ in 0..if wait { 250 } else { 10 } {
                cx.run_until_parked();
                if wait && forge.calls("update_pr_text") > 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            cx.run_until_parked();
            forge.calls("update_pr_text")
        };
        let (text, cell, next) = (
            drawn(cx, "described-0").center(),
            drawn(cx, "cell-0-1-0").center(),
            drawn(cx, "cell-0-2-1").center(),
        );
        let under = cx.debug_bounds("described-2").expect("the last paragraph is drawn");
        let away = point(under.left() + px(8.), under.bottom() + px(80.));

        // The table's buttons, with the pointer on it: between the text above and the table, over
        // the table alone, which is as wide as its cells and not as the column.
        cx.simulate_mouse_move(cell, None, Modifiers::none());
        cx.run_until_parked();
        let (above, table, bar) = (drawn(cx, "described-0"), drawn(cx, "table-0"), drawn(cx, "table-bar-0"));
        let last = drawn(cx, "cell-0-0-1");
        assert!(bar.top() >= above.bottom(), "the buttons cover no text above: {bar:?} under {above:?}");
        assert!(bar.left() >= table.left(), "and begin where the table does: {bar:?} on {table:?}");
        assert!(table.right() - last.right() <= px(2.), "the table ends with its last cell: {table:?}");
        assert!(table.size.width < px(400.), "and is not as wide as the column: {table:?}");

        drag(cx, text, cell);
        assert_eq!(open(cx), (false, false), "a drag from the text into a cell opens nothing");
        drag(cx, cell, text);
        assert_eq!(open(cx), (false, false), "nor one from a cell into the text");
        drag(cx, cell, next);
        assert_eq!(open(cx), (false, false), "nor one from a cell into another");
        cx.simulate_click(away, Modifiers::none());
        assert_eq!(sent(cx, false), 0, "and the host is sent nothing");

        cx.simulate_click(cell, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(open(cx), (true, false), "a click on a cell opens it");
        cx.simulate_click(away, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(open(cx), (false, false), "and a click beside it closes it");
        assert_eq!(sent(cx, false), 0, "with nothing typed, nothing is sent");

        cx.simulate_click(cell, Modifiers::none());
        cx.run_until_parked();
        // The test's second window does not give a field the keyboard, so the text is set as typed.
        main.update(cx, |m, cx| {
            m.editing.table_cell.as_ref().expect("the cell is open").write("free tier", cx)
        });
        cx.run_until_parked();
        cx.simulate_click(away, Modifiers::none());
        let got = sent(cx, true);
        let said = main.read_with(cx, |m, _| {
            m.history.activity.iter().map(|a| a.text.to_string()).collect::<Vec<_>>().join("; ")
        });
        assert_eq!(got, 1, "a cell that was changed is sent, once; the window said {said}");
    }

    /// A page 240 high that scrolls: a paragraph, a block of code of two lines and one of sixty.
    struct Scrolls;

    impl Render for Scrolls {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let t = Theme::of(window);
            crate::scroll::new_frame();
            let on: Handler<select::Drag> = Arc::new(|_, _, _| {});
            let within = select::Within { column: select::column::PAGE, sel: None, on: &on };
            let long = (0..60).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n");
            let blocks = [
                Block::Paragraph(Prose::plain("A paragraph over the code.")),
                Block::Code(Prose::plain("one\ntwo")),
                Block::Code(Prose::plain(long)),
            ];
            let ground = crate::scroll::Ground::of(t.background);
            let page = div().id("page").debug_selector(|| "page".into()).w(px(300.)).h(px(240.));
            // scrolls: as the pages do, a box of its own that is said to show its text.
            let page = page.overflow_y_scroll().children(blocks.iter().enumerate().map(|(n, b)| {
                let written = |p: &Prose| {
                    select::prose(t, within, n, p.text.clone()).debug_selector(move || format!("block-{n}"))
                };
                div().pt_4().children(prose_block(t, n, b, &written, &ground, |s| s))
            }));
            div().size_full().child(crate::scroll::watch()).child(crate::scroll::page(page))
        }
    }

    /// Text in a block of code stands in a box that scrolls sideways, which is not what shows the text.
    #[gpui::test]
    fn a_drag_in_code_scrolls_the_page_and_only_past_the_pages_edge(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| Scrolls);
        cx.run_until_parked();
        let (page, above, short) = (drawn(cx, "page"), drawn(cx, "block-0"), drawn(cx, "block-1"));
        cx.simulate_mouse_down(
            point(short.left() + px(8.), short.top() + px(4.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        hold(cx, point(short.left() + px(8.), short.bottom() - px(3.)), 12);
        assert_eq!(
            drawn(cx, "block-0").top(),
            above.top(),
            "a drag to the block's last line leaves the page still"
        );
        cx.simulate_mouse_up(
            point(short.left() + px(8.), short.bottom() - px(3.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        cx.run_until_parked();

        let long = drawn(cx, "block-2");
        assert!(long.bottom() > page.bottom() + px(600.), "the long block runs far past the page: {long:?}");
        let pressed = point(long.left() + px(8.), long.top() + px(30.));
        assert!(page.contains(&pressed), "its first lines show: {long:?} in {page:?}");
        cx.simulate_mouse_down(pressed, MouseButton::Left, Modifiers::none());
        hold(cx, point(pressed.x, page.bottom() + px(60.)), 400);
        let long = drawn(cx, "block-2");
        assert!(long.bottom() <= page.bottom(), "a drag held under the page reaches the last line: {long:?}");
        cx.simulate_mouse_up(point(pressed.x, page.bottom() + px(60.)), MouseButton::Left, Modifiers::none());
    }

    /// The same for a table, whose grid is marked once: a drag to its last row leaves the page
    /// still, and one held under the page goes on over the rows' padding to the last row.
    #[gpui::test]
    fn a_drag_in_a_table_scrolls_the_page_and_only_past_the_pages_edge(cx: &mut TestAppContext) {
        let rows: String = (1..=40).map(|n| format!("| row {n} | value {n} |\n")).collect();
        let text = format!(
            "Above.\n\n| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n\nBetween.\n\n| Name | Value |\n|---|---|\n{rows}\nUnder.\n"
        );
        let (main, _forge, _dir) = held(cx, &text);
        let mut second = cx.clone();
        let cx = shown(&mut second, &main, Draws::Within(300.));
        let (page, above) = (drawn(cx, "page"), drawn(cx, "described-0"));
        let (first, last) = (drawn(cx, "cell-0-0-0"), drawn(cx, "cell-0-2-0"));
        assert!(last.bottom() < page.bottom() - px(40.), "the short table shows whole: {last:?} in {page:?}");
        cx.simulate_mouse_down(first.center(), MouseButton::Left, Modifiers::none());
        hold(cx, point(last.center().x, last.bottom() - px(3.)), 12);
        assert_eq!(
            drawn(cx, "described-0").top(),
            above.top(),
            "a drag to the last row leaves the page still"
        );
        cx.simulate_mouse_up(
            point(last.center().x, last.bottom() - px(3.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        cx.run_until_parked();

        let pressed = drawn(cx, "cell-1-1-0").center();
        assert!(page.contains(&pressed), "the long table's first row shows");
        cx.simulate_mouse_down(pressed, MouseButton::Left, Modifiers::none());
        hold(cx, point(pressed.x, page.bottom() + px(60.)), 400);
        let end = drawn(cx, "cell-1-40-0");
        assert!(end.bottom() <= page.bottom(), "a drag held under the page reaches the last row: {end:?}");
        cx.simulate_mouse_up(point(pressed.x, page.bottom() + px(60.)), MouseButton::Left, Modifiers::none());
        assert_eq!(
            main.read_with(cx, |m, _| (m.editing.table_cell.is_some(), m.editing.pr_edit.is_some())),
            (false, false),
            "and opens nothing"
        );
    }

    /// The cell's field is bare and wraps as the text did, and a cell whose source is shorter than
    /// what it draws, three lines by two `<br>`, keeps its height.
    #[gpui::test]
    fn opening_a_cell_moves_nothing(cx: &mut TestAppContext) {
        let long = "a sentence that runs on and on over the lines of its cell ".repeat(4);
        let text = format!(
            "Above.\n\n| Name | What it does | Count | Mid |\n|---|---|--:|:-:|\n| alpha | {long} | 4,000 | one<br>two |\n\
             | beta | short | 12 | yes |\n| gamma | a<br>b<br>c | 7 | no |\n\nUnder.\n"
        );
        let (main, _forge, _dir) = held(cx, &text);
        let mut second = cx.clone();
        let cx = shown(&mut second, &main, Draws::Description);
        let cells = ["cell-0-2-1", "cell-0-1-1", "cell-0-2-2", "cell-0-2-3", "cell-0-0-2", "cell-0-3-1"];
        let line = f32::from(drawn(cx, "cell-0-2-1").size.height);
        let tall = f32::from(drawn(cx, "cell-0-1-1").size.height);
        assert!(tall >= line + 2. * 19., "the sentence stands on three lines or more: {tall} against {line}");
        let places = |cx: &mut VisualTestContext| {
            let mut all: Vec<Bounds<Pixels>> = cells.iter().map(|c| drawn(cx, c)).collect();
            all.push(drawn(cx, "described-2"));
            all
        };
        let before = places(cx);
        let away = point(before[6].left() + px(8.), before[6].bottom() + px(80.));
        let kinds = ["one line", "three lines", "set right", "centred", "a heading", "lines of its own"];
        for (of, what) in cells.iter().zip(kinds) {
            let at = drawn(cx, of).center();
            cx.simulate_click(at, Modifiers::none());
            cx.run_until_parked();
            assert!(
                main.read_with(cx, |m, _| m.editing.table_cell.is_some()),
                "a click opens the cell of {what}"
            );
            assert_eq!(places(cx), before, "and moves nothing: {what}");
            cx.simulate_click(away, Modifiers::none());
            cx.run_until_parked();
            assert_eq!(places(cx), before, "nor does closing it: {what}");
        }
        // A break in a cell copies as a space, so the row is one line where it is pasted.
        let copied = murdock_kit::text::said(select::column::PAGE, Place::new(part::BODY, 1, 4 + 3));
        assert_eq!(copied.map(|s| s.text).as_deref(), Some("one two"));
    }

    /// They stand over the table's edge, so the pointer leaves the table for them.
    #[gpui::test]
    fn the_pointer_comes_from_the_table_to_its_buttons(cx: &mut TestAppContext) {
        // One narrower than its buttons, and one that fills the column.
        let wide = TEXT.replace("team", &"a plan for a team that says more than fits ".repeat(6));
        for text in [TEXT, &wide] {
            let mut second = cx.clone();
            let (main, _forge, _dir) = held(&mut second, text);
            let mut third = cx.clone();
            let cx = shown(&mut third, &main, Draws::Description);
            let table = drawn(cx, "table-0");
            cx.simulate_mouse_move(table.center(), None, Modifiers::none());
            cx.run_until_parked();
            let to = drawn(cx, "button md-table-expand-0").center();
            assert!(to.y < table.top(), "it stands past the edge: {to:?} on {table:?}");
            let from = table.center();
            for step in 1..=20 {
                let along = step as f32 / 20.;
                let at = point(from.x + (to.x - from.x) * along, from.y + (to.y - from.y) * along);
                cx.simulate_mouse_move(at, None, Modifiers::none());
                cx.run_until_parked();
            }
            cx.simulate_click(to, Modifiers::none());
            assert_eq!(
                main.read_with(cx, |m, _| m.editing.table_full.as_ref().map(|(_, nth)| *nth)),
                Some(0),
                "{table:?}"
            );
        }
    }

    /// The room for a table's buttons does not move it down.
    #[gpui::test]
    fn a_table_in_a_file_stands_one_line_under_the_text(cx: &mut TestAppContext) {
        let (main, _forge, _dir) = held(cx, TEXT);
        let mut second = cx.clone();
        let cx = shown(&mut second, &main, Draws::Paper);
        let (paper, table) = (drawn(cx, "paper"), drawn(cx, "table-0"));
        assert_eq!(table.top() - paper.top(), px(2. * DESCRIPTION_LINE), "{table:?} on {paper:?}");
    }

    /// Over the text's column it would hide the end of a table that fills it.
    #[gpui::test]
    fn the_read_pages_bar_stands_beside_the_text(cx: &mut TestAppContext) {
        let (main, _forge, _dir) = held(cx, TEXT);
        let mut second = cx.clone();
        let cx = shown(&mut second, &main, Draws::Column);
        let (text, bar) = (drawn(cx, "text"), drawn(cx, "page-bar"));
        assert_eq!(bar.right() - text.right(), px(OUTSET), "the bar ends past the text: {bar:?}, {text:?}");
        assert!(
            bar.right() - px(crate::scroll::HIT) >= text.right() - px(1.),
            "and all it draws is beside it"
        );
    }

    /// The read page scrolls by the app's own hand, with no wheel of the library's. It says that it
    /// shows the text in it: a drag there scrolls at the page's edge, not at a card's that clips.
    #[gpui::test]
    fn the_read_page_is_what_shows_its_text(cx: &mut TestAppContext) {
        let (main, _forge, _dir) = held(cx, TEXT);
        let mut second = cx.clone();
        let cx = shown(&mut second, &main, Draws::Column);
        let bar = drawn(cx, "page-bar");
        let text = murdock_kit::text::nearest(select::column::PAGE, bar.center()).expect("text is drawn");
        assert_eq!((text.view.top(), text.view.size.height), (bar.top(), px(300.)));
    }
}
