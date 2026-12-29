use crate::ui::{Tip, Tips};
use gpui::{
    AnyElement, Hsla, ScrollStrategy, SharedString, UniformListScrollHandle, div, prelude::*, px, relative,
};
use murdock_core::review::LineKind;

use crate::{change::DiffRow, long_line::start, theme::Theme};

// grid: wide enough to point at, and to read as the scroll bar it stands in for.
pub const RAIL_W: f32 = 12.;
// glyph: the least a mark is tall, so a one-line change can still be pointed at.
const MARK_MIN: f32 = 4.;
/// How tall the code is taken to be before its first layout.
const UNMEASURED: f32 = 1000.;
/// So many bytes of the first line stand on the card.
const ON_CARD: usize = 200;

struct Run<'a> {
    from: usize,
    to: usize,
    /// How many changed places it stands for.
    places: usize,
    added: usize,
    removed: usize,
    line: Option<u32>,
    scope: Option<&'a SharedString>,
    first: &'a str,
}

/// The changed places of a file, those that start within `apart` rows of each other as one: a mark
/// is `MARK_MIN` tall at the least, so closer ones would lie on each other, and a file of fifty
/// thousand lines would draw thousands of them every frame.
fn runs<'a>(all: &'a [DiffRow], rows: &[usize], apart: f32) -> Vec<Run<'a>> {
    let mut out: Vec<Run> = Vec::new();
    let slot = |ix: usize| (ix as f32 / apart.max(1.)) as usize;
    let mut scope = None;
    let mut open = false;
    for (ix, row) in rows.iter().enumerate() {
        match all.get(*row) {
            Some(DiffRow::Hunk { context, .. }) => {
                scope = Some(context).filter(|c| !c.is_empty());
                open = false;
            }
            Some(DiffRow::Line {
                kind: kind @ (LineKind::Added | LineKind::Removed),
                old_no,
                new_no,
                text,
                ..
            }) => {
                let near = out.last().is_some_and(|r| slot(r.from) == slot(ix));
                if !open && near {
                    out.last_mut().expect("it is near").places += 1;
                } else if !open {
                    out.push(Run {
                        from: ix,
                        to: ix,
                        places: 1,
                        added: 0,
                        removed: 0,
                        line: new_no.or(*old_no),
                        scope,
                        first: start(text.shown().trim(), ON_CARD),
                    });
                }
                open = true;
                let r = out.last_mut().expect("opened above");
                r.to = ix;
                match kind {
                    LineKind::Added => r.added += 1,
                    _ => r.removed += 1,
                }
            }
            _ => open = false,
        }
    }
    out
}

fn tone(t: &Theme, r: &Run) -> Hsla {
    match (r.added, r.removed) {
        (_, 0) => t.created,
        (0, _) => t.deleted,
        _ => t.warning,
    }
}

fn counts(r: &Run) -> String {
    match (r.added, r.removed) {
        (a, 0) => format!("+{a}"),
        (0, d) => format!("−{d}"),
        (a, d) => format!("+{a} −{d}"),
    }
}

/// The changed places of a file as marks, for the scroll bar to lie over.
pub fn rail(
    t: &Theme,
    step: usize,
    all: &[DiffRow],
    rows: &[usize],
    scroll: Option<UniformListScrollHandle>,
) -> Option<AnyElement> {
    let n = rows.len();
    let tall = scroll.as_ref().map_or(0., |s| f32::from(s.0.borrow().base_handle.bounds().size.height));
    let tall = if tall > 0. { tall } else { UNMEASURED };
    let found = runs(all, rows, n as f32 * MARK_MIN / tall);
    if found.is_empty() || found.iter().map(|r| r.added + r.removed).sum::<usize>() >= n {
        return None;
    }
    let total: usize = found.iter().map(|r| r.places).sum();
    let mut before = 0;
    // tone: the hover wash of a ghost control.
    let hover = t.text.opacity(0.08);
    let marks = found.into_iter().enumerate().map(|(ix, r)| {
        let top = r.from as f32 / n as f32;
        let tall = (r.to + 1 - r.from) as f32 / n as f32;
        let (first, last) = (before + 1, before + r.places);
        before = last;
        let mut head = match r.places {
            1 => format!("Change {first} of {total}"),
            _ => format!("Changes {first}–{last} of {total}"),
        };
        if let Some(line) = r.line {
            head.push_str(&format!(" · line {line}"));
        }
        let mut more = Vec::new();
        more.extend(r.scope.map(|s| s.to_string()));
        more.push(format!("{}   {}", counts(&r), r.first));
        let scroll = scroll.clone();
        let at = r.from;
        div()
            .id(("rail", step * 100_000 + ix))
            .absolute()
            .top(relative(top))
            .left_0()
            .w_full()
            .h(relative(tall))
            .min_h(px(MARK_MIN))
            .px(px(2.)) // glyph: the mark's inset from the rail's edges
            .rounded_sm()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .tip(Tip::of(head).rows(more))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, _| {
                if let Some(s) = &scroll {
                    s.scroll_to_item(at, ScrollStrategy::Center);
                    window.refresh();
                }
            })
            .child(div().size_full().min_h(px(MARK_MIN)).rounded_sm().bg(tone(t, &r)))
            .into_any_element()
    });
    Some(
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(crate::scroll::HIT - RAIL_W))
            .w(px(RAIL_W))
            .py(px(crate::scroll::PAD))
            // tone: a track just visible on the code.
            .bg(t.text.opacity(0.03))
            .child(div().relative().size_full().children(marks))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::model::change_section;

    /// A file of `lines` lines with every `each`th changed.
    fn file(lines: usize, each: usize) -> crate::change::Change {
        let mut diff =
            format!("diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,{lines} +1,{lines} @@\n");
        for i in 0..lines {
            match i % each {
                0 => diff.push_str(&format!("-was {i}\n+is {i}\n")),
                _ => diff.push_str(&format!(" line {i}\n")),
            }
        }
        crate::page::tests::of_diff(&diff)
    }

    #[test]
    fn a_rail_holds_no_more_marks_than_can_be_told_apart_and_loses_no_change() {
        const TALL: f32 = 800.;
        for (lines, each, apart) in [(900, 6, true), (50_000, 6, false), (50_000, 500, true)] {
            let c = file(lines, each);
            let s = change_section(&c);
            let rows = &s.files[0].rows;
            let found = runs(&c.rows, rows, rows.len() as f32 * MARK_MIN / TALL);
            let changes = lines.div_ceil(each);
            assert_eq!(found.iter().map(|r| r.places).sum::<usize>(), changes);
            assert_eq!(
                found.iter().map(|r| (r.added, r.removed)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1)),
                (changes, changes)
            );
            assert!(found.len() <= (TALL / MARK_MIN) as usize + 1, "{} marks", found.len());
            assert_eq!(found.len() == changes, apart, "{lines} lines, every {each}th: one mark each");
            assert!(found.is_sorted_by_key(|r| r.from) && found.iter().all(|r| r.from <= r.to));
        }
    }
}
