//! The colours of the kit's scroll bars, and the wheel over a page with editors in it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::theme::Theme;
use gpui::{
    Bounds, Div, Pixels, Point, ScrollEvent, ScrollHandle, Stateful, TouchPhase, Window, div, point,
    prelude::*, px,
};

pub use murdock_kit::edge::{from_here_own, new_frame, page};
pub use murdock_kit::scroll::{Area, BAR, Bar, FADE_W, Ground, HIT, PAD, ROOM, bar, bar_across};
use murdock_kit::scroll::{EDGE, Inks};

impl From<&Theme> for Inks {
    fn from(t: &Theme) -> Inks {
        Inks { rest: t.text_placeholder, strong: t.text_muted }
    }
}

fn inks(window: &Window) -> Inks {
    Theme::of(window).into()
}

/// The bar of the page an editor, a description or a commit is read on.
pub const PAGE_BAR: &str = "page-bar";

/// A box that scrolls up and down, with its bar.
pub fn y(el: Stateful<Div>) -> Area {
    murdock_kit::scroll::y(el).barred(inks)
}

pub fn x(el: Stateful<Div>) -> Area {
    murdock_kit::scroll::x(el).barred(inks)
}

pub fn both(el: Stateful<Div>) -> Area {
    murdock_kit::scroll::both(el).barred(inks)
}

/// How much at the end of what is seen a row stands in with a part of itself alone, while nobody has scrolled.
pub fn cut(h: &ScrollHandle) -> Pixels {
    let view = h.bounds();
    if h.offset().y != px(0.) || view.size.height <= px(0.) {
        return px(0.);
    }
    let rows = (0..h.children_count()).filter_map(|ix| h.bounds_for_item(ix));
    let half = rows.filter(|row| row.top() < view.bottom() && row.bottom() > view.bottom() + px(0.5));
    // One higher than all that is seen has to be cut.
    half.filter(|row| row.top() > view.top()).map(|row| view.bottom() - row.top()).fold(px(0.), Pixels::max)
}

/// A box of rows that shows no row in half as it opens: that one is covered until somebody scrolls. `area` is tracked
/// by `h`, and the rows are its own children.
pub fn whole(ground: gpui::Hsla, area: impl IntoElement, h: &ScrollHandle) -> gpui::Div {
    let h = h.clone();
    let cover = gpui::canvas(
        move |bounds, window, _| {
            let cut = cut(&h);
            let at = gpui::Bounds::from_corners(
                gpui::point(bounds.left(), bounds.bottom() - cut),
                bounds.bottom_right(),
            );
            // Nobody presses what they do not see.
            (cut > px(0.)).then(|| {
                window.insert_hitbox(at, gpui::HitboxBehavior::BlockMouseExceptScroll);
                at
            })
        },
        move |_, at, window, _| {
            if let Some(at) = at {
                window.paint_quad(gpui::fill(at, ground));
            }
        },
    );
    let room = div().relative().flex_1().min_h_0().flex().flex_col();
    room.child(area).child(cover.absolute().inset_0())
}

/// A box whose foot fades into `ground` while there is more under it. `area` is tracked by `h`.
pub fn goes_on(ground: gpui::Hsla, area: impl IntoElement, h: &ScrollHandle) -> gpui::Div {
    let h = h.clone();
    let fade = gpui::canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            if room(&h, px(-1.)) {
                window.paint_quad(gpui::fill(bounds, crate::ui::fading(ground)));
            }
        },
    );
    // grid: a line and a half of the small size.
    let high = px(crate::theme::FONT_SM * 1.5 * 1.5);
    let room = div().relative().flex_1().min_h_0().flex().flex_col();
    room.child(area).child(fade.absolute().left_0().right_0().bottom_0().h(high))
}

/// The window's half of every drag, the first thing in it.
pub fn watch() -> impl IntoElement {
    div()
        .absolute()
        .size_0()
        .child(murdock_kit::edge::watch())
        .children(crate::drag::shield(crate::layer::TIP))
}

const GAP: Duration = Duration::from_millis(160);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Page,
    Code(usize),
    Files(usize),
}

pub struct Editor {
    pub step: usize,
    pub card: Bounds<Pixels>,
    pub files: Bounds<Pixels>,
    /// The page ends in it: they scroll as one, the page to its end and then what is in the editor.
    pub ends_page: bool,
    pub code: ScrollHandle,
    pub list: ScrollHandle,
    pub across: Rc<Cell<Pixels>>,
    pub across_max: Pixels,
}

#[derive(Default)]
pub struct Wheel {
    last: Option<Instant>,
    owner: Option<Surface>,
    held: bool,
    across: bool,
}

impl Wheel {
    pub fn scroll(
        &mut self,
        ev: &ScrollEvent,
        line_height: Pixels,
        page: &ScrollHandle,
        editors: &[Editor],
    ) -> bool {
        // Fingers often come down before they move, and what they do next is a scroll of its own.
        if matches!(ev.touch_phase, TouchPhase::Started) {
            self.last = None;
        }
        let d = ev.delta.pixel_delta(line_height);
        if d.x == px(0.) && d.y == px(0.) {
            return false;
        }
        let now = Instant::now();
        let fresh = self.last.is_none_or(|t| now - t > GAP);
        self.last = Some(now);
        if fresh {
            self.across = d.x.abs() > d.y.abs();
        }
        if self.across {
            return self.push_across(d.x, ev.position, editors);
        }
        let dy = d.y;
        if dy == px(0.) {
            return false;
        }
        if fresh {
            let owner = pick(ev.position, dy, page, editors);
            tracing::debug!(
                target: "murdock::ui",
                ?owner,
                over = ?editors.iter().position(|e| e.card.contains(&ev.position)),
                editors = editors.len(),
                "wheel"
            );
            (self.held, self.owner) = (false, Some(owner));
        }
        if self.held {
            return false;
        }
        let owner = self.owner.unwrap_or(Surface::Page);
        let from = page.offset().y;
        let (mut moved, left) = self.push(owner, dy, page, editors);
        if left != px(0.) && !self.held {
            // The editors stand where they were laid out, before the page moved.
            let at = ev.position - point(px(0.), page.offset().y - from);
            let next = pick(at, dy, page, editors);
            if next != owner {
                self.owner = Some(next);
                moved |= self.push(next, left, page, editors).0;
            }
        }
        moved
    }

    fn push_across(&mut self, dx: Pixels, at: Point<Pixels>, editors: &[Editor]) -> bool {
        let Some(e) = editors.iter().find(|e| e.code.bounds().contains(&at)) else { return false };
        murdock_kit::swipe::takes_back(dx, e.across.get());
        let want = e.across.get() + dx;
        let x = want.clamp(-e.across_max, px(0.));
        let moved = x != e.across.get();
        tracing::debug!(
            target: "murdock::ui",
            step = e.step, to = f32::from(x), max = f32::from(e.across_max),
            "file pushed sideways"
        );
        e.across.set(x);
        self.held = moved && x != want;
        moved
    }

    /// Whether it moved, and what is left of `dy` at its end.
    fn push(
        &mut self,
        owner: Surface,
        dy: Pixels,
        page: &ScrollHandle,
        editors: &[Editor],
    ) -> (bool, Pixels) {
        let (Surface::Code(step) | Surface::Files(step)) = owner else { return shift(page, dy) };
        let Some(e) = editors.iter().find(|e| e.step == step) else { return (false, dy) };
        let inner = match owner {
            Surface::Files(_) => &e.list,
            _ => &e.code,
        };
        let (moved, left) = shift(inner, dy);
        // Beside a page of its own, one gesture moves one of the two.
        self.held = !e.ends_page && moved && left != px(0.);
        (moved, left)
    }
}

fn pick(at: Point<Pixels>, dy: Pixels, page: &ScrollHandle, editors: &[Editor]) -> Surface {
    let Some(e) = editors.iter().find(|e| e.card.contains(&at)) else { return Surface::Page };
    if e.ends_page && dy < px(0.) && room(page, dy) {
        return Surface::Page;
    }
    if e.files.contains(&at) {
        return match room(&e.list, dy) {
            true => Surface::Files(e.step),
            false => Surface::Page,
        };
    }
    match room(&e.code, dy) {
        true => Surface::Code(e.step),
        false => Surface::Page,
    }
}

/// Whether it goes on that way.
pub fn room(h: &ScrollHandle, dy: Pixels) -> bool {
    let y = h.offset().y;
    let up = dy > px(0.);
    match up {
        true => y < -px(EDGE),
        false => y + h.max_offset().y > px(EDGE),
    }
}

fn shift(h: &ScrollHandle, dy: Pixels) -> (bool, Pixels) {
    let mut at = h.offset();
    let want = at.y + dy;
    let y = want.clamp(-h.max_offset().y, px(0.));
    let moved = y != at.y;
    at.y = y;
    h.set_offset(at);
    (moved, want - y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(step: usize) -> Editor {
        Editor {
            step,
            card: Bounds::default(),
            files: Bounds::default(),
            ends_page: true,
            code: ScrollHandle::new(),
            list: ScrollHandle::new(),
            across: Rc::new(Cell::new(px(0.))),
            across_max: px(0.),
        }
    }

    fn laid_out() -> Editor {
        let mut e = editor(0);
        e.card = Bounds::from_corners(point(px(0.), px(0.)), point(px(400.), px(200.)));
        e.files = Bounds::from_corners(point(px(0.), px(0.)), point(px(100.), px(200.)));
        e
    }

    #[test]
    fn a_wheel_over_the_file_list_moves_the_list_or_the_page_and_never_the_code() {
        let (editors, page) = ([laid_out()], ScrollHandle::new());
        let (over_files, over_code) = (point(px(50.), px(100.)), point(px(300.), px(100.)));
        let up = px(1.);
        editors[0].code.set_offset(point(px(0.), px(-50.)));
        assert_eq!(pick(over_files, up, &page, &editors), Surface::Page);
        assert_eq!(pick(over_code, up, &page, &editors), Surface::Code(0));
        editors[0].list.set_offset(point(px(0.), px(-50.)));
        assert_eq!(pick(over_files, up, &page, &editors), Surface::Files(0));
        assert_eq!(pick(over_files, px(-1.), &page, &editors), Surface::Page, "and not the one past its end");
    }
}
