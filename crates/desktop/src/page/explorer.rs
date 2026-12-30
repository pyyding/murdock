use super::{
    data::{PageData, PageHandlers},
    layout::{
        BAR_ROOM, CARET_GAP, CARET_W, INNER_RADIUS, ROW_END, TREE_INDENT, TREE_PAD, explorer_w, indent_in,
    },
    model::{FileRow, Section, StepPane},
    tree::{shown_rows, stands_at},
};
use crate::rule::{Parts, Ruled as _, Side};
use crate::theme::*;
use crate::typo::{Size, Typeset};
use crate::{
    app::{Handler, MenuFor, StepAction, counts},
    change::{status_name, status_tag},
    icon::{self, Icon},
    scroll,
    ui::{Tips, Tone, control, dot, fade_top, key_ring},
};
use gpui::prelude::*;
use gpui::{
    Div, FocusHandle, MouseButton, Pixels, Point, Role, ScrollHandle, Stateful, canvas, div, point, px,
};
use murdock_core::{review::FileStatus, text::plural};

pub(super) fn explorer(
    code: &Theme,
    d: &PageData,
    h: &PageHandlers,
    s: &Section,
    open: &StepPane,
    step: usize,
) -> Div {
    let repo = d.in_repo.as_ref();
    let code = repo.map_or(code, |repo| &repo.page);
    let scroll = d.files_scroll.get(step).cloned();
    let mut list = div()
        .id(("files", step))
        .role(Role::Tree)
        .aria_label(if d.browsing || repo.is_some() { "Repository files" } else { "Changed files" })
        .size_full()
        .flex()
        .flex_col()
        .py_1()
        // Its bar stands beside the rows.
        .when(repo.is_some(), |l| l.pr(px(BAR_ROOM)))
        .overflow_y_hidden()
        .when_some(scroll.clone(), |l, h| l.track_scroll(&h))
        .type_size(Size::Small);
    let rows = shown_rows(&s.tree, open);
    let stands = d.in_tree.and_then(|_| stands_at(s, open, &rows)).map(|at| rows[at]);
    let (down, height) =
        scroll.as_ref().map_or((0., 0.), |h| (-f32::from(h.offset().y), f32::from(h.bounds().size.height)));
    let window = tree_window(down, height, rows.len());
    let (drawn, len) = (window.end, rows.len());
    // The rows were picked for the height the list had. Where it has room for more now, they come next frame.
    let grown = canvas(
        move |now, window, _| {
            if tree_window(down, now.size.height.into(), len).end > drawn {
                window.on_next_frame(|window, _| window.refresh());
            }
        },
        |_, _, _, _| {},
    );
    list = list.child(div().flex_shrink_0().h(px(window.start as f32 * ROW_H)));
    for &row in &rows[window.clone()] {
        let Some(node) = s.tree.get(row) else { continue };
        let indent = match repo {
            Some(_) => indent_in(explorer_w(), node.depth),
            None => node.depth as f32 * TREE_INDENT,
        };
        let active = node.file.is_some() && node.file == open.active;
        let stands = stands == Some(row);
        let keyed = stands && d.in_tree.is_some_and(|by_keys| by_keys || !active);
        let drawn = match node.file {
            None if node.leaf => {
                let lit = repo.is_some_and(|r| r.front.as_ref() == Some(&node.path));
                path_row(code, node, row, lit, step, &h.step)
            }
            Some(file) => {
                let (status, unpushed, outside) =
                    s.files.get(file).map_or((FileStatus::Modified, false, false), |f| {
                        (f.status, f.unpushed && !d.pushed.file(&f.path), f.outside)
                    });
                let statuses = d.statuses && !outside;
                file_row(
                    code,
                    node,
                    row,
                    file,
                    (status, unpushed, outside),
                    statuses,
                    open,
                    step,
                    &h.step,
                    &h.menu,
                )
            }
            None => dir_row(code, node, row, open.folded.contains(&row), step, &h.step),
        };
        let drawn = drawn.pl(px(TREE_PAD + indent)).when(stands, |row| row.aria_active_descendant());
        let drawn = drawn.when(repo.is_some(), |row| row.rounded_md());
        list = list.child(drawn.relative().children(keyed.then(|| key_ring(code).left(px(1.)).rounded_sm())));
    }
    list = list.child(div().flex_shrink_0().h(px((rows.len() - window.end) as f32 * ROW_H)));
    div()
        .w(px(explorer_w()))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .when(repo.is_none(), |e| {
            e.bg(code.surface)
                .rounded_l(px(INNER_RADIUS))
                .child(browse_tabs(code, d.browsing, &d.switch, &h.step))
        })
        .children(repo.filter(|_| s.tree.is_empty()).map(|repo| {
            let says = crate::select::label(format!("No files on {}", repo.branch));
            div()
                .debug_selector(|| "no-files".into())
                .flex()
                .items_center()
                .h(px(TREE_TOP + ROW_H))
                .pt(px(TREE_TOP))
                .pl(px(TREE_PAD + CARET_W + CARET_GAP))
                .type_size(Size::Small)
                .text_color(code.text_muted)
                .child(says)
        }))
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(list)
                .child(grown.absolute().size_full())
                .children(repo.filter(|_| down > 0.).map(|repo| fade_top(repo.page.background, TREE_FADE)))
                .children(scroll.map(|h| scroll::bar(code, &h, ("files-bar", step)))),
        )
}

/// One stop of Tab, on the one that is chosen: the arrows go from one to the other.
fn browse_tabs(code: &Theme, browsing: bool, keys: &FocusHandle, on: &Handler<StepAction>) -> Stateful<Div> {
    let tab = |id: &'static str, label: &'static str, want: bool, tip_text: &'static str| {
        let (go, mine) = (on.clone(), want == browsing);
        let tab = div()
            .id(id)
            .debug_selector(move || id.into())
            .flex()
            .items_center()
            .h_full()
            .px_2()
            .rule(
                Side::Bottom,
                Parts::Chosen,
                if mine { code.text_accent } else { gpui::transparent_black() },
            )
            .type_size(Size::Small)
            .text_color(if mine { code.text } else { code.text_muted })
            .when(!mine, |d| d.cursor_pointer().hover(|s| s.text_color(code.text)))
            .tip(tip_text)
            .child(label);
        let at = 1 + usize::from(want);
        if mine {
            let tab = control(code, tab).named(Role::Tab, Some(label.into())).chosen(true, at, 2).focus(keys);
            return tab.on_click(|_, _, _| {}).into_any_element();
        }
        tab.role(Role::Tab)
            .aria_label(label)
            .aria_selected(false)
            .aria_position_in_set(at)
            .aria_size_of_set(2)
            .on_click(move |_, window, cx| go(&StepAction::Browse { whole_repo: want }, window, cx))
            .into_any_element()
    };
    div()
        .id("file-view")
        .role(Role::TabList)
        .aria_label("File view")
        .flex()
        .items_stretch()
        .gap_1()
        .px_1()
        .h(px(TAB_H))
        .flex_shrink_0()
        .rule(Side::Bottom, Parts::Bar, code.border)
        .child(tab("browse-changes", "Changes", false, "The files this change touches"))
        .child(tab("browse-files", "Files", true, "Every file of the repository at this change"))
}

const TREE_OVERSCAN: usize = 12;

const TREE_TOP: f32 = 4.;

/// Less than the air over a name in its row: the first one that is whole is not dimmed.
const TREE_FADE: f32 = 8.;

fn tree_window(top: f32, height: f32, len: usize) -> std::ops::Range<usize> {
    let height = if height > 0. { height } else { 1200. };
    let first = ((top - TREE_TOP).max(0.) / ROW_H) as usize;
    let start = first.saturating_sub(TREE_OVERSCAN).min(len);
    let end = (first + (height / ROW_H).ceil() as usize + TREE_OVERSCAN).min(len);
    start..end.max(start)
}

/// Where the row at `at` of the tree stands in what scrolls.
pub fn tree_row_stands(at: usize) -> std::ops::Range<f32> {
    let top = TREE_TOP + at as f32 * ROW_H;
    top..top + ROW_H
}

pub fn reveal_tree_row(scroll: &ScrollHandle, at: usize) {
    let (down, seen) = (-f32::from(scroll.offset().y), f32::from(scroll.bounds().size.height));
    let row = tree_row_stands(at);
    if seen > 0. {
        let down = murdock_kit::list::bring(row.start - TREE_TOP..row.end + TREE_TOP, down, seen);
        scroll.set_offset(point(px(0.), px(-down)));
    }
}

fn tree_row(code: &Theme, step: usize, row: usize, node: &FileRow, caret: Option<Icon>) -> Stateful<Div> {
    div()
        .id(("tree", step * FILE_IDS + row))
        .role(Role::TreeItem)
        .aria_label(node.path.clone())
        .aria_level(node.depth + 1)
        .aria_position_in_set(node.among.0)
        .aria_size_of_set(node.among.1)
        .debug_selector(move || format!("tree-{row}"))
        .flex()
        .items_center()
        .gap(px(CARET_GAP))
        .pr(px(ROW_END))
        .h(px(ROW_H))
        .flex_shrink_0()
        .cursor_pointer()
        .hover(|s| s.bg(code.ghost_hover))
        .child(
            div()
                .w(px(CARET_W))
                .flex_shrink_0()
                .flex()
                .items_center()
                .children(caret.map(|i| icon::draw(i, code.text_muted).size(px(icon::SIZE_SM)))),
        )
}

/// What a row's marks and numbers say, after the path.
fn spoken(node: &FileRow, more: impl IntoIterator<Item = Option<&'static str>>) -> String {
    let count = |n: usize, what: &str| (n > 0).then(|| format!("{n} {what}{}", plural(n)));
    let counts = [count(node.added, "addition"), count(node.removed, "deletion")];
    let more = more.into_iter().flatten().map(String::from);
    [node.path.to_string()]
        .into_iter()
        .chain(more)
        .chain(counts.into_iter().flatten())
        .collect::<Vec<_>>()
        .join(", ")
}

/// `tail`: the end of a name too long for its row is what tells it from others.
fn name_of(node: &FileRow, tail: bool) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .map(|d| if tail { d.text_ellipsis_start() } else { d.text_ellipsis_middle() })
        .font_family(mono())
        .child(node.label.clone())
}

#[allow(clippy::too_many_arguments)]
fn file_row(
    code: &Theme,
    node: &FileRow,
    row: usize,
    file: usize,
    (status, unpushed, outside): (FileStatus, bool, bool),
    statuses: bool,
    open: &StepPane,
    step: usize,
    on: &Handler<StepAction>,
    menu: &Handler<(MenuFor, Point<Pixels>)>,
) -> Stateful<Div> {
    let (opened, active) = (open.open.contains(&file), open.active == Some(file));
    let (go, raise) = (on.clone(), menu.clone());
    let says = match unpushed {
        true => format!("{} · has lines not pushed yet", node.path).into(),
        false => node.path.clone(),
    };
    let marks = [
        outside.then_some("outside this change"),
        statuses.then(|| status_name(status)),
        unpushed.then_some("not pushed"),
        opened.then_some("open"),
    ];
    tree_row(code, step, row, node, None)
        .aria_label(spoken(node, marks))
        .aria_selected(active)
        .when(active, |d| d.bg(code.ghost_selected))
        .tip(says)
        .child(
            name_of(node, node.tail)
                .text_color(match (outside, opened) {
                    (true, _) => code.warning,
                    (false, true) => code.text,
                    (false, false) => code.text_muted,
                })
                .when(status == FileStatus::Deleted, |d| d.line_through()),
        )
        .when(unpushed, |d| d.child(dot(Tone::Warning.color(code))))
        .when(statuses, |d| {
            let (tag, tone) = status_tag(status);
            d.child(div().flex_shrink_0().text_color(tone.color(code)).child(tag))
        })
        .when(node.added + node.removed > 0 || !outside, |d| d.child(counts(code, node.added, node.removed)))
        .on_click(move |_, window, cx| go(&StepAction::OpenFile { step, file }, window, cx))
        .on_mouse_down(MouseButton::Right, move |ev, window, cx| {
            cx.stop_propagation();
            raise(&(MenuFor::StepFile(step, file), ev.position), window, cx)
        })
}

fn path_row(
    code: &Theme,
    node: &FileRow,
    row: usize,
    lit: bool,
    step: usize,
    on: &Handler<StepAction>,
) -> Stateful<Div> {
    let (go, path) = (on.clone(), node.path.clone());
    tree_row(code, step, row, node, None)
        .aria_selected(lit)
        .when(lit, |d| d.bg(code.ghost_selected))
        .tip(node.path.clone())
        .child(name_of(node, node.tail).text_color(if lit { code.text } else { code.text_muted }))
        .on_click(move |_, window, cx| go(&StepAction::OpenPath(path.clone()), window, cx))
}

fn dir_row(
    code: &Theme,
    node: &FileRow,
    row: usize,
    folded: bool,
    step: usize,
    on: &Handler<StepAction>,
) -> Stateful<Div> {
    let fold = on.clone();
    tree_row(code, step, row, node, Some(Icon::fold(folded)))
        .aria_label(if folded { spoken(node, []) } else { node.path.to_string() })
        .aria_expanded(!folded)
        .tip(node.path.clone())
        .child(name_of(node, true).text_color(code.text_muted))
        .when(folded && node.added + node.removed > 0, |d| d.child(counts(code, node.added, node.removed)))
        .on_click(move |_, window, cx| fold(&StepAction::ToggleDir { step, row }, window, cx))
}

pub(super) const FILE_IDS: usize = 1 << 24;
