//! What is picked up in the window and let go over a place that takes it. Files are taken alike whether they
//! come from this window or another one.

use std::path::PathBuf;

use gpui::{
    AnyElement, App, Context, DragMoveEvent, ExternalPaths, InteractiveElement, Pixels, Point, Render,
    StatefulInteractiveElement, StyleRefinement, Window, div, prelude::*, px,
};

use crate::drag;

/// Files picked up in this window. Those of another one come as `ExternalPaths`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files(pub Vec<PathBuf>);

/// `el` takes files. `over` is how it looks while they are held above it.
pub fn takes_files<E: InteractiveElement>(
    el: E,
    over: impl Fn(StyleRefinement) -> StyleRefinement + Clone + 'static,
    on: impl Fn(&[PathBuf], &mut Window, &mut App) + Clone + 'static,
) -> E {
    let (ours, theirs) = (over.clone(), over);
    let (on_ours, on_theirs) = (on.clone(), on);
    el.drag_over::<Files>(move |style, _, _, _| ours(style))
        .drag_over::<ExternalPaths>(move |style, _, _, _| theirs(style))
        .on_drop(move |files: &Files, window, cx| on_ours(&files.0, window, cx))
        .on_drop(move |files: &ExternalPaths, window, cx| on_theirs(files.paths(), window, cx))
}

/// Hears where files are held above `el`.
pub fn aims<E: InteractiveElement>(
    el: E,
    on: impl Fn(Point<Pixels>, &mut Window, &mut App) + Clone + 'static,
) -> E {
    fn inside<T: 'static>(
        on: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> impl Fn(&DragMoveEvent<T>, &mut Window, &mut App) + 'static {
        move |ev, window, cx| {
            if ev.bounds.contains(&ev.event.position) {
                on(ev.event.position, window, cx)
            }
        }
    }
    el.on_drag_move(inside::<Files>(on.clone())).on_drag_move(inside::<ExternalPaths>(on))
}

/// Between the pointer's tip and the chip, so that what is under the tip is seen.
const CLEAR: f32 = 12.;

struct Chip {
    draw: Box<dyn Fn() -> AnyElement>,
    /// Where the pointer took hold of what was picked up. gpui draws the chip that far up and left of it.
    grab: Point<Pixels>,
}

impl Render for Chip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().pl(self.grab.x + px(CLEAR)).pt(self.grab.y + px(CLEAR)).child((self.draw)())
    }
}

/// `el` can be picked up, and carries `load`. `chip` is drawn beside the pointer. `picked` hears it begin and
/// gives what puts back all that the drag changes before the drop.
pub fn picks_up<T: 'static, E: StatefulInteractiveElement>(
    el: E,
    load: T,
    chip: impl Fn() -> AnyElement + Clone + 'static,
    picked: impl Fn(&mut Window, &mut App) -> Box<dyn FnOnce(&mut Window, &mut App)> + 'static,
) -> E {
    el.on_drag(load, move |_, grab, window, cx| {
        drag::start("a thing to drop", picked(window, cx));
        let draw = Box::new(chip.clone());
        cx.new(|_| Chip { draw, grab })
    })
}
