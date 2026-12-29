use super::{
    data::{PageData, PageHandlers},
    model::FileBlock,
};
use crate::theme::*;

use crate::{
    app::{FileAction, Handler, LineDrag, MenuFor},
    change::{DiffRow, RowStyle, RowText, diff_row, row_tokens, seen_at},
    drag, find,
    icon::{self, Icon},
    select,
    ui::{Tips, button, key_ring},
};
use gpui::prelude::*;
use gpui::{Div, MouseButton, Pixels, Stateful, Window, div, px};
use std::rc::Rc;

/// What draws the lines of one file, in a frame's own time.
pub(super) struct Lines {
    d: Rc<PageData>,
    h: Rc<PageHandlers>,
    step: usize,
    file: usize,
    across: Pixels,
    find: Option<find::Lit>,
    code: Theme,
}

/// `view`: how many columns of code the window has room for.
pub(super) fn line(l: &Lines, row: usize, view: usize, window: &Window) -> Stateful<Div> {
    let Some(diff) = l.d.rows.get(row) else { return div().id(("gone", row)) };
    let lit = l.d.lit.contains(&row);
    let picked = l.d.span.is_some_and(|(a, b)| (a..=b).contains(&row));
    let tokens = row_tokens(&l.d.highlights, l.d.row_file.get(row).copied().flatten(), diff);
    let t = l.code;
    let column = select::column::code_of(&l.d.row_file, row);
    let rt = RowText { column, sel: l.d.sel.as_ref(), on: &l.h.text, link: &l.h.peek };
    let link = l.d.link.as_ref().filter(|(c, at, _)| *c == column && at.line == row).map(|(_, _, r)| r);
    let act = l.d.commentable.then_some(&l.h.line);
    let seen = seen_at(diff, l.across, l.d.ch, view, window);
    let (found, current) = match &l.find {
        Some(f) => f.in_row(row, seen.at.clone()),
        None => (Vec::new(), None),
    };
    let element = diff_row(
        &t,
        row,
        diff,
        RowStyle {
            lit,
            picked,
            struck: l.d.struck.contains(&row),
            pushed: l.d.pushed.row(row),
            across: l.across,
            ch: l.d.ch,
            seen,
            found: &found,
            current,
            link,
            answer: l.d.answer.as_ref().map(|(head, keys)| (*head, keys)),
            plain: l.d.in_repo.is_some(),
            pictures: Some(&l.h.own),
        },
        tokens,
        &rt,
        act,
        l.d.commentable.then_some(&l.h.resolve),
        l.d.commentable.then_some(&l.h.own),
    );
    let raise = l.h.menu.clone();
    let element = element.on_mouse_down(MouseButton::Right, move |ev, window, cx| {
        cx.stop_propagation();
        raise(&(MenuFor::Row(column, row), ev.position), window, cx)
    });
    match diff {
        DiffRow::Hunk { file, hunk, grow: (up, down), .. } if l.d.expandable && (*up || *down) => {
            let (file, hunk, up, down) = (*file, *hunk, *up, *down);
            let grow = |id: &'static str, icon: Icon, tip: &'static str, act: FileAction| {
                let on = l.h.file.clone();
                button((id, row), "")
                    .small()
                    .icon(icon)
                    .on_code()
                    .tooltip(tip)
                    .on_click(move |_, window, cx| on(&act, window, cx))
            };
            element.child(
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .when(up, |d| {
                        d.child(grow(
                            "expand-up",
                            Icon::MoreAbove,
                            "Show 20 more lines before this hunk",
                            FileAction::Expand { file, hunk, above: true },
                        ))
                    })
                    .when(down, |d| {
                        d.child(grow(
                            "expand-down",
                            Icon::MoreBelow,
                            "Show 20 more lines after this hunk",
                            FileAction::Expand { file, hunk, above: false },
                        ))
                    })
                    .child(grow(
                        "expand-file",
                        Icon::WholeFile,
                        "Show the whole file",
                        FileAction::ExpandFile { file },
                    )),
            )
        }
        DiffRow::Line { old_no, new_no, .. } => {
            let no = new_no.or(*old_no).unwrap_or_default();
            let (down, over, up) = (l.h.drag.clone(), l.h.drag.clone(), l.h.drag.clone());
            let plus = l.d.commentable.then(|| {
                let write = l.h.drag.clone();
                let plus = div()
                    .id(("comment-here", row))
                    .absolute()
                    .top(px(1.))
                    .left(px(crate::change::CODE_LEFT - 24.))
                    .size(px(18.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .bg(t.accent)
                    // harmless: opens an empty comment field.
                    .invisible()
                    .group_hover("line", |s| s.visible())
                    .cursor_pointer()
                    .child(icon::draw(Icon::Plus, t.background).size(px(icon::SIZE_SM)))
                    .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                        cx.stop_propagation();
                        starts(&write);
                        write(
                            &LineDrag::Start { ix: row, extend: ev.modifiers.shift, write: true },
                            window,
                            cx,
                        )
                    });
                plus.tip(format!("Comment on line {no}, or drag for more"))
            });
            element
                .relative()
                .debug_selector(move || format!("line-{row}"))
                .group("line")
                .children(plus)
                .children((l.d.at == Some(row)).then(|| key_ring(&t).rounded_sm()))
                .cursor_pointer()
                .hover(move |s| s.bg(t.ghost_hover))
                .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    starts(&down);
                    down(&LineDrag::Start { ix: row, extend: ev.modifiers.shift, write: false }, window, cx)
                })
                .on_mouse_move(move |ev, window, cx| {
                    let pressed = drag::over(LINES, ev);
                    if pressed || drag::hovers(ev) {
                        over(&LineDrag::Over { ix: row, pressed }, window, cx)
                    }
                })
                .on_mouse_up(MouseButton::Left, move |_, window, cx| up(&LineDrag::End, window, cx))
        }
        _ => element,
    }
}

const LINES: &str = "lines";

fn starts(on: &Handler<LineDrag>) {
    let on = on.clone();
    drag::start(LINES, move |window, cx| on(&LineDrag::Stop, window, cx));
}

impl Lines {
    pub(super) fn of(
        code: &Theme,
        (d, h): (&Rc<PageData>, &Rc<PageHandlers>),
        (step, file): (usize, usize),
        across: Pixels,
        find: Option<find::Lit>,
    ) -> Lines {
        Lines { d: d.clone(), h: h.clone(), step, file, across, find, code: *code }
    }

    pub(super) fn block(&self) -> Option<&FileBlock> {
        self.d.model.sections.get(self.step).and_then(|s| s.files.get(self.file))
    }
}
