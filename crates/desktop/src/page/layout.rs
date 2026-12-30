use std::{
    cell::Cell,
    sync::atomic::{AtomicI32, Ordering},
};

/// The most a description is wide, and every block in it: text, a table, code, a picture. One width,
/// so no pull request moves what stands beside it.
pub const PROSE_W: f32 = 800.;

pub const PAD: f32 = 28.;

pub const SIDE_W: f32 = 320.;

/// Between the page's own column and its side column.
pub const SIDE_GAP: f32 = 48.;

/// A commit's page this wide or wider has the message beside the code, and one less wide has it over the code.
pub const WIDE_PAGE: f32 = 1600.;

pub fn is_wide(page_w: f32) -> bool {
    page_w >= WIDE_PAGE
}

/// How wide the head of a commit's page is, on a page `page_w` wide: all of a wide one, else `PROSE_W`, or the
/// room where the page leaves less.
pub fn head_w(page_w: f32) -> f32 {
    let room = page_w - 2. * PAD;
    if is_wide(page_w) { room } else { room.min(PROSE_W) }
}

pub const PAGE_TOP: f32 = 8.;

pub const SIDE_PAD: f32 = 12.;

const EXPLORER_MIN: i32 = 130;

const EXPLORER_MAX: i32 = 460;

/// Over and under a commit's editor, so the page scrolled to its end shows it with the same air on every side.
pub(super) const IDE_GAP: f32 = PAD;

/// The least of its full height a commit's editor has. Where a message leaves that much of the window it ends with
/// the window; else it has its full height, and the page scrolls to it.
pub(super) const IDE_LEAST: f32 = 0.85;

/// The same on a wide page, where only a title of many lines leaves less.
pub(super) const WIDE_LEAST: f32 = 0.5;

pub const IDE_RADIUS: f32 = 12.;

pub(super) const INNER_RADIUS: f32 = IDE_RADIUS - 1.;

pub const TREE_PAD: f32 = 8.;

pub const TREE_INDENT: f32 = 14.;

pub const CARET_W: f32 = 14.;

/// Between a row's caret and its name.
pub(super) const CARET_GAP: f32 = 4.;

/// From the end of a name to the end of its row.
pub(super) const ROW_END: f32 = 8.;

/// Between the rows of a repository's tree and the line beside it, for the scroll bar.
pub(super) const BAR_ROOM: f32 = 10.;

/// What the indent of a repository's tree leaves of a row for a name, however deep it is.
const NAME_LEAST: f32 = 112.;

/// What a folder's files are told from it by in a list with no such room.
const INDENT_LEAST: f32 = 12.;

/// How far in the names of a repository's tree start, `depth` folders down in a list `w` wide.
pub(super) fn indent_in(w: f32, depth: usize) -> f32 {
    let step = match w {
        w if w < 224. => 4.,
        w if w < 320. => 8.,
        _ => 12.,
    };
    let most = w - TREE_PAD - CARET_W - CARET_GAP - ROW_END - BAR_ROOM - NAME_LEAST;
    (depth as f32 * step).min(most.max(INDENT_LEAST))
}

/// Held by a test that changes the sizes: they are the whole program's.
#[cfg(test)]
pub static SIZES: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// None while nobody has dragged it.
static EXPLORER_PX: AtomicI32 = AtomicI32::new(NOT_DRAGGED);

const NOT_DRAGGED: i32 = 0;

thread_local! {
    static WINDOW_W: Cell<f32> = const { Cell::new(0.) };
}

/// Before every frame.
pub fn window_is(w: f32) {
    WINDOW_W.set(w);
}

static EDITOR_PX: AtomicI32 = AtomicI32::new(EDITOR_DEFAULT as i32);

pub const EDITOR_DEFAULT: f32 = 1400.;

const EDITOR_MIN: i32 = 640;

const EDITOR_LIMIT: i32 = 6000;

pub fn editor_w() -> f32 {
    EDITOR_PX.load(Ordering::Relaxed) as f32
}

pub fn editor_shown(page_w: f32) -> f32 {
    match page_w > 0. {
        true => editor_w().min(page_w - 2. * PAD),
        false => editor_w(),
    }
}

pub fn resize_editor(start: (i32, i32), x: i32) {
    let (start_x, start_w) = start;
    EDITOR_PX.store((start_w + 2 * (x - start_x)).clamp(EDITOR_MIN, EDITOR_LIMIT), Ordering::Relaxed);
}

/// As wide as it was dragged. By itself it goes by the window alone, so no change that is opened moves what stands
/// beside it.
pub fn explorer_w() -> f32 {
    match EXPLORER_PX.load(Ordering::Relaxed) {
        NOT_DRAGGED => (WINDOW_W.get() / 6.).round().clamp(190., 360.),
        dragged => dragged as f32,
    }
}

pub fn resize_explorer(start: (i32, i32), x: i32) {
    let (start_x, start_w) = start;
    EXPLORER_PX.store((start_w + x - start_x).clamp(EXPLORER_MIN, EXPLORER_MAX), Ordering::Relaxed);
}

/// The file list's width, where it was dragged, and the editor's.
pub fn dragged_sizes() -> (Option<u32>, u32) {
    let list = EXPLORER_PX.load(Ordering::Relaxed);
    ((list != NOT_DRAGGED).then_some(list as u32), EDITOR_PX.load(Ordering::Relaxed) as u32)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    FileList,
    Width,
}

pub fn reset_size(grip: Grip) {
    match grip {
        Grip::FileList => EXPLORER_PX.store(NOT_DRAGGED, Ordering::Relaxed),
        Grip::Width => EDITOR_PX.store(EDITOR_DEFAULT as i32, Ordering::Relaxed),
    }
}

/// Puts back what `dragged_sizes` said.
pub fn put_sizes((list, width): (Option<u32>, u32)) {
    EXPLORER_PX.store(list.map_or(NOT_DRAGGED, |w| w as i32), Ordering::Relaxed);
    EDITOR_PX.store(width as i32, Ordering::Relaxed);
}

pub fn load_sizes(ui: &murdock_core::config::Ui) {
    if let Some(w) = ui.editor_width {
        EDITOR_PX.store((w as i32).clamp(EDITOR_MIN, EDITOR_LIMIT), Ordering::Relaxed);
    }
    if let Some(w) = ui.file_list_width {
        EXPLORER_PX.store((w as i32).clamp(EXPLORER_MIN, EXPLORER_MAX), Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_deep_in_the_tree_keeps_its_room() {
        for w in EXPLORER_MIN..=EXPLORER_MAX {
            let w = w as f32;
            let name = |depth| w - TREE_PAD - indent_in(w, depth) - CARET_W - CARET_GAP - ROW_END - BAR_ROOM;
            for depth in 0..40 {
                assert!(name(depth) >= NAME_LEAST.min(name(0) - INDENT_LEAST), "{depth} deep at {w}");
                assert!(indent_in(w, depth + 1) >= indent_in(w, depth));
            }
            assert!(indent_in(w, 1) > 0., "a file stands under its folder at {w}");
        }
        assert_eq!([190., 240., 360.].map(|w| indent_in(w, 1)), [4., 8., 12.]);
    }
}
