use super::{
    data::{PageData, PageHandlers, column},
    explorer::explorer,
    layout::{
        Grip, IDE_GAP, IDE_LEAST, IDE_RADIUS, INNER_RADIUS, PAD, WIDE_LEAST, editor_w, explorer_w, is_wide,
    },
    lines::{Lines, line},
    model::{PageItem, Section, across},
    prose::beside,
    tabs::{outside_strip, tab_bar},
};
use crate::rule::{Along, Parts};
use crate::theme::*;
use crate::typo::{Size, Typeset};
use crate::{
    app::{Handler, StepAction},
    change::CODE_LEFT,
    diffview::DiffView,
    find,
    scroll::{self, Editor},
    ui::Tips,
};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, CursorStyle, Div, MouseButton, MouseDownEvent, Pixels, SharedString, Stateful,
    Window, canvas, div, point, px, relative, uniform_list,
};
use std::rc::Rc;

pub fn editors(v: &DiffView, ch: Pixels) -> Vec<Editor> {
    let (page, m) = (&v.page, &v.page_model);
    let dy = page.offset().y;
    m.items
        .iter()
        .enumerate()
        .filter_map(|(ix, item)| {
            let PageItem::Ide(step) = item else { return None };
            let (step, at) = (*step, page.bounds_for_item(ix)?);
            let message = m.beside(at.size.width.into()).map_or(0., |wide| wide + PAD);
            let card = Bounds::from_corners(
                point(at.left() + px(PAD), at.top() + px(IDE_GAP) + dy),
                point(at.right() - px(PAD + message), at.bottom() - px(IDE_GAP) + dy),
            );
            let edge = px(explorer_w());
            let list = Bounds::from_corners(card.origin, point(card.left() + edge, card.bottom()));
            Some(Editor {
                step,
                card,
                files: list,
                ends_page: true,
                code: v.code_scroll.get(step)?.0.borrow().base_handle.clone(),
                list: v.files_scroll.get(step)?.clone(),
                across: v.code_across.get(step)?.clone(),
                across_max: across(m, &v.panes, &v.code_scroll, &v.code_across, step, ch).max,
            })
        })
        .collect()
}

/// A commit's editor, as high as the page has room for however long the message over it is. On a wide page it ends
/// with the window and has all the width that the message beside it leaves, wherever its edge was dragged to.
#[derive(IntoElement)]
pub(super) struct Ide {
    pub d: Rc<PageData>,
    pub h: Rc<PageHandlers>,
    pub step: usize,
}

impl RenderOnce for Ide {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let Self { d, h, step } = &self;
        let t = Theme::of(window);
        let code = t.code();
        let wide = is_wide(d.page_w);
        // Only which of the two it is hangs on these. How high it is, the layout says.
        let page = window.viewport_size().height - px(STRIP_H + crate::app::SHEET_GAP);
        let full = page - px(2. * IDE_GAP);
        let ends_with_window = wide || full - d.head_h.get() >= full * IDE_LEAST;
        div()
            .w_full()
            .flex_shrink_0()
            .map(|d| match ends_with_window {
                true => d.flex_grow(1.).flex_basis(px(0.)).min_h(relative(if wide {
                    WIDE_LEAST
                } else {
                    IDE_LEAST
                })),
                false => d.h_full(),
            })
            .py(px(IDE_GAP))
            .flex()
            .flex_col()
            .children(d.model.sections.get(*step).map(|s| {
                let editor = editor(code, d, h, s, *step);
                if wide {
                    let message = d.model.beside(d.page_w).map(|wide| beside(t, d, h, wide));
                    let row = div().flex().flex_1().min_h_0().w_full().pl(px(PAD));
                    let row = if message.is_none() { row.pr(px(PAD)) } else { row };
                    return row.child(editor.flex_1().min_w_0()).children(message);
                }
                let editor = div()
                    .relative()
                    .flex()
                    .child(editor.w_full().min_w_0())
                    .child(width_grip(code, *step, &h.step));
                column(editor_w(), editor).flex_1().min_h_0()
            }))
    }
}

const EDGE_GRAB: f32 = 4.;

fn grabbed(grip: Grip, ev: &MouseDownEvent) -> StepAction {
    let at = (f32::from(ev.position.x) as i32, f32::from(ev.position.y) as i32);
    StepAction::Grab { grip, at }
}

/// What a drag resizes, lit while the pointer is on it. Two clicks reset it.
fn grip(code: &Theme, id: &'static str, step: usize, of: Grip, on: &Handler<StepAction>) -> Stateful<Div> {
    let grab = on.clone();
    let group: SharedString = format!("{id}-grip-{step}").into();
    div()
        .id((id, step))
        .absolute()
        .flex()
        .justify_center()
        .cursor(CursorStyle::ResizeLeftRight)
        .group(group.clone())
        .child(
            crate::rule::line(Along::Down, Parts::Handle)
                .h_full()
                .when(of == Grip::Width, |d| d.rounded_full())
                .group_hover(group, |s| s.bg(code.border_focused)),
        )
        .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
            cx.stop_propagation();
            let act = match ev.click_count {
                2 => StepAction::ResetSize(of),
                _ => grabbed(of, ev),
            };
            grab(&act, window, cx)
        })
}

fn width_grip(code: &Theme, step: usize, on: &Handler<StepAction>) -> Stateful<Div> {
    grip(code, "width", step, Grip::Width, on)
        .debug_selector(|| "width-grip".into())
        .top(px(INNER_RADIUS))
        .bottom(px(INNER_RADIUS))
        .right(px(-EDGE_GRAB))
        .w(px(EDGE_GRAB * 2.))
        .tip("Drag to resize every editor · double-click to reset")
}

pub fn editor(
    code: &Theme,
    d: &Rc<PageData>,
    h: &Rc<PageHandlers>,
    s: &Section,
    step: usize,
) -> Stateful<Div> {
    let open = d.panes.get(step).cloned().unwrap_or_default();
    let focused = d.focused == Some(step);
    let pane = div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .when(!d.fills, |p| p.child(tab_bar(code, d, h, s, &open, step)))
        .children(outside_strip(code, s, &open, step, &h.step))
        .child(code_pane(code, d, h, s, step, open.active));
    let files = explorer(code, d, h, s, &open, step);
    let mut frame = div()
        .id(("ide", step))
        .debug_selector(move || format!("editor-{step}"))
        .relative()
        .flex()
        .items_stretch()
        // A repository's files stand beside the card, and not in it.
        .when(d.in_repo.is_none(), |f| f.rounded(px(IDE_RADIUS)).overflow_hidden().bg(code.editor))
        .map(|f| match d.fills {
            true => f.flex_1().min_h_0(),
            // grid: the card's 1 px border, kept inside it.
            false => f.p(px(1.)),
        });
    let line = crate::rule::line(Along::Down, Parts::Panes).bg(code.border);
    frame = match d.in_repo.is_some() {
        true => {
            let pane = pane.bg(code.editor).rounded_r(px(IDE_RADIUS)).overflow_hidden();
            // Down to where the page beside a README ends, so the tree stands still as a file opens.
            frame.child(files.mb(px(-crate::app::SHEET_GAP))).child(line).child(pane)
        }
        false => frame.child(files).child(line).child(pane),
    };
    let edge = px(explorer_w() + if d.fills { 0. } else { 1. } - (HANDLE_W - 1.) / 2.);
    let grip = handle(code, step, &h.step);
    frame = frame.child(grip.left(edge));
    // Drawn last: no fill covers it. Alone in the window it has no other to be told from.
    let edge = if focused && !d.fills { code.border_focused } else { code.border };
    let edge = div().absolute().inset_0().border_1().border_color(edge);
    frame = frame.child(match d.in_repo.is_some() {
        // Its left side is the line beside the tree.
        true => edge.left(px(explorer_w())).rounded_r(px(IDE_RADIUS)),
        false => edge.rounded(px(IDE_RADIUS)),
    });
    let focus = h.step.clone();
    frame.interactivity().capture_any_mouse_down(move |ev, window, cx| {
        if !crate::popup::taken(ev, window) {
            focus(&StepAction::Focus(step), window, cx);
            if ev.button == MouseButton::Left {
                focus(&StepAction::Pressed(step), window, cx)
            }
        }
    });
    let (over, off) = (h.step.clone(), h.step.clone());
    frame.interactivity().capture_any_mouse_up(move |ev, window, cx| {
        if ev.button == MouseButton::Left {
            over(&StepAction::Released { step, inside: true }, window, cx)
        }
    });
    frame.interactivity().on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
        off(&StepAction::Released { step, inside: false }, window, cx)
    });
    frame
}

/// The files of a repository with `page` right of them.
pub fn beside_files(code: &Theme, d: &PageData, h: &PageHandlers, s: &Section, page: Div) -> Div {
    let open = d.panes.first().cloned().unwrap_or_default();
    let line = crate::rule::line(Along::Down, Parts::Panes).bg(code.border);
    let grip = handle(code, 0, &h.step).left(px(explorer_w() - (HANDLE_W - 1.) / 2.));
    let files = explorer(code, d, h, s, &open, 0);
    div().relative().flex().items_stretch().child(files).child(line).child(page).child(grip)
}

const HANDLE_W: f32 = 5.;

pub(super) fn handle(code: &Theme, step: usize, on: &Handler<StepAction>) -> Stateful<Div> {
    grip(code, "grip", step, Grip::FileList, on)
        .debug_selector(|| "files-grip".into())
        .top_0()
        .bottom_0()
        .w(px(HANDLE_W))
        .tip("Drag to resize the file list; every editor follows · double-click to reset")
}

fn code_pane(
    code: &Theme,
    d: &Rc<PageData>,
    h: &Rc<PageHandlers>,
    s: &Section,
    step: usize,
    active: Option<usize>,
) -> AnyElement {
    let find = d.finds.get(step).cloned().flatten();
    let over = |what: AnyElement| match &find {
        Some(f) => div()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(what)
            .child(find::bar(code, step, f, &h.step))
            .into_any_element(),
        None => what,
    };
    let Some((f, file)) = active.and_then(|f| Some((f, s.files.get(f)?))) else {
        let says = match s.files.is_empty() {
            true => d.bare,
            false => "No file open — pick one from the list",
        };
        return over(empty_pane(code, crate::select::label(says)));
    };
    if let Some(note) = &file.note {
        return over(empty_pane(code, crate::select::read(note.clone())));
    }
    let a = across(&d.model, &d.panes, &d.code_scroll, &d.code_across, step, d.ch);
    let lines = Lines::of(code, (d, h), (step, f), a.at, find.clone());
    let scroll = d.code_scroll.get(step).cloned();
    let base = scroll.as_ref().map(|s| s.0.borrow().base_handle.clone());
    let scrolls =
        base.as_ref().is_some_and(|h| px(file.rows.len() as f32 * DIFF_ROW_H) > h.bounds().size.height);
    let marks = scrolls.then(|| super::rail::rail(code, step, &d.rows, &file.rows, scroll.clone())).flatten();
    let focus = |bar: scroll::Bar| {
        let on = h.step.clone();
        bar.on_press(move |window, cx| on(&StepAction::Focus(step), window, cx))
    };
    let down = base.as_ref().map(|h| focus(scroll::bar(code, h, ("code-bar", step))));
    let down = match marks {
        // grid: under the sticky hunk header that rides the top of the code.
        Some(marks) => down.map(|bar| (px(DIFF_ROW_H), bar.over(code.text, marks))),
        None => down.map(|bar| (px(0.), bar)),
    };
    let sideways = d.code_across.get(step);
    let sideways = sideways
        .map(|at| focus(scroll::bar_across(code, at, (a.max, a.view), px(CODE_LEFT), ("across-bar", step))));
    let lies = d.films.iter().chain(d.room.as_ref().map(|r| &r.over));
    let lies = lies.filter(|r| r.step == step).filter_map(|r| {
        let at = file.rows.iter().position(|x| *x == r.row)?;
        let y = base.as_ref()?.offset().y + px(at as f32 * DIFF_ROW_H);
        let (handle, card) = (base.clone()?, r.card.take()?);
        let check = canvas(
            move |_, window, _| {
                if handle.offset().y + px(at as f32 * DIFF_ROW_H) != y {
                    window.on_next_frame(|window, _| window.refresh());
                }
            },
            |_, _, _, _| {},
        );
        let over = div().absolute().inset_0().overflow_hidden().font_family(SANS);
        Some(over.child(div().absolute().left_0().right_0().top(y).child(card)).child(check))
    });
    let lies: Vec<_> = lies.collect();
    let ch = d.ch;
    let list = uniform_list(("code", step), file.rows.len(), move |range, window, _| {
        let Some(file) = lines.block() else {
            return Vec::new();
        };
        let view = (window.viewport_size().width / ch) as usize + 1;
        range.filter_map(|i| file.rows.get(i).copied()).map(|row| line(&lines, row, view, window)).collect()
    })
    .pb_1()
    .size_full()
    .overflow_y_hidden()
    .text_color(code.text)
    .font_family(mono())
    .type_size(Size::Code)
    .when_some(scroll, |list, scroll| list.track_scroll(&scroll));
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .child(
            canvas(
                {
                    let ch = d.ch;
                    move |b, window, _| crate::change::box_room(b.size.width, ch, window)
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .child(list)
        .child(scroll::from_here_own(base.clone()))
        .children(lies)
        .when(file.outside, |d| {
            d.child(
                crate::rule::line(Along::Down, Parts::Marks)
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .bg(code.warning.opacity(0.7)),
            )
        })
        .children(sideways)
        .children(down.map(|(top, bar)| div().absolute().top(top).bottom_0().right_0().child(bar)))
        .children(find.as_ref().map(|f| find::bar(code, step, f, &h.step)))
        .into_any_element()
}

fn empty_pane(code: &Theme, what: impl IntoElement) -> AnyElement {
    div()
        .flex_1()
        .py_4()
        .px_3()
        .type_size(Size::Small)
        .text_color(code.text_muted)
        .child(what)
        .into_any_element()
}
