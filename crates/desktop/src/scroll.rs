//! The colours of the kit's scroll bars, and the wheel over a page with editors in it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::theme::Theme;
use gpui::{
    Bounds, Div, Pixels, Point, ScrollEvent, ScrollHandle, Stateful, TouchPhase, Window, div, prelude::*, px,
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

/// The window's half of every drag, the first thing in it.
pub fn watch() -> impl IntoElement {
    div()
        .absolute()
        .size_0()
        .child(murdock_kit::edge::watch())
        .children(crate::drag::shield(crate::layer::TIP))
}

const GAP: Duration = Duration::from_millis(160);
const SLACK: f32 = 8.;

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
    pub rest_down: Pixels,
    pub rest_up: Pixels,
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
    sticky: bool,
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
            self.sticky = page.bounds().contains(&ev.position);
            let owner = pick(ev.position, dy, page.offset().y, editors);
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
        let mut owner = self.owner.unwrap_or(Surface::Page);
        let mut moved = self.push(owner, dy, page, editors);
        if !moved && owner != Surface::Page {
            (owner, self.owner, self.held) = (Surface::Page, Some(Surface::Page), false);
            moved = self.push(owner, dy, page, editors);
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

    fn push(&mut self, owner: Surface, dy: Pixels, page: &ScrollHandle, editors: &[Editor]) -> bool {
        let (Surface::Code(step) | Surface::Files(step)) = owner else {
            return self.scroll_page(dy, page, editors);
        };
        let Some(e) = editors.iter().find(|e| e.step == step) else { return false };
        let inner = match owner {
            Surface::Files(_) => &e.list,
            _ => &e.code,
        };
        let (moved, spent) = shift(inner, dy);
        self.held = moved && spent;
        moved
    }

    fn scroll_page(&mut self, dy: Pixels, page: &ScrollHandle, editors: &[Editor]) -> bool {
        let mut at = page.offset();
        let want = (at.y + dy).clamp(-page.max_offset().y, px(0.));
        let stop = stop_between(at.y, want, dy, self.sticky, editors);
        if let Some(stop) = stop {
            tracing::debug!(
                target: "murdock::ui",
                from = f32::from(at.y), to = f32::from(want), stop = f32::from(stop),
                "page stops on an editor"
            );
        }
        self.held = stop.is_some();
        let y = stop.unwrap_or(want);
        let moved = y != at.y;
        at.y = y;
        page.set_offset(at);
        moved
    }
}

fn pick(at: Point<Pixels>, dy: Pixels, page_y: Pixels, editors: &[Editor]) -> Surface {
    let Some(e) = editors.iter().find(|e| e.card.contains(&at)) else { return Surface::Page };
    if dy < px(0.) && e.rest_down < page_y - px(SLACK) {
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

fn shift(h: &ScrollHandle, dy: Pixels) -> (bool, bool) {
    let mut at = h.offset();
    let want = at.y + dy;
    let y = want.clamp(-h.max_offset().y, px(0.));
    let moved = y != at.y;
    at.y = y;
    h.set_offset(at);
    (moved, y != want)
}

fn stop_between(from: Pixels, to: Pixels, dy: Pixels, sticky: bool, editors: &[Editor]) -> Option<Pixels> {
    if !sticky {
        return None;
    }
    let down = dy < px(0.);
    editors
        .iter()
        .map(|e| if down { e.rest_down } else { e.rest_up })
        .filter(|s| match down {
            true => *s < from - px(SLACK) && *s > to,
            false => *s > from + px(SLACK) && *s < to,
        })
        .reduce(|a, b| if down { a.max(b) } else { a.min(b) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;

    fn editor(step: usize, down: f32, up: f32) -> Editor {
        Editor {
            step,
            card: Bounds::default(),
            files: Bounds::default(),
            rest_down: px(down),
            rest_up: px(up),
            code: ScrollHandle::new(),
            list: ScrollHandle::new(),
            across: Rc::new(Cell::new(px(0.))),
            across_max: px(0.),
        }
    }

    fn laid_out() -> Editor {
        let mut e = editor(0, 0., 0.);
        e.card = Bounds::from_corners(point(px(0.), px(0.)), point(px(400.), px(200.)));
        e.files = Bounds::from_corners(point(px(0.), px(0.)), point(px(100.), px(200.)));
        e
    }

    #[test]
    fn a_wheel_over_the_file_list_moves_the_list_or_the_page_and_never_the_code() {
        let editors = [laid_out()];
        let (over_files, over_code) = (point(px(50.), px(100.)), point(px(300.), px(100.)));
        let up = px(1.);
        editors[0].code.set_offset(point(px(0.), px(-50.)));
        assert_eq!(pick(over_files, up, px(0.), &editors), Surface::Page);
        assert_eq!(pick(over_code, up, px(0.), &editors), Surface::Code(0));
        editors[0].list.set_offset(point(px(0.), px(-50.)));
        assert_eq!(pick(over_files, up, px(0.), &editors), Surface::Files(0));
        assert_eq!(
            pick(over_files, px(-1.), px(0.), &editors),
            Surface::Page,
            "and not the one past its end"
        );
    }

    #[test]
    fn a_card_the_page_has_yet_to_park_takes_nothing_of_a_downward_gesture() {
        let mut editors = [laid_out()];
        editors[0].rest_down = px(-300.);
        editors[0].code.set_offset(point(px(0.), px(-50.)));
        editors[0].list.set_offset(point(px(0.), px(-50.)));
        let (over_files, over_code, down) = (point(px(50.), px(100.)), point(px(300.), px(100.)), px(-1.));
        assert_eq!(pick(over_code, down, px(0.), &editors), Surface::Page);
        assert_eq!(pick(over_files, down, px(0.), &editors), Surface::Page, "the file list too");
        assert_eq!(pick(over_code, px(1.), px(-300.), &editors), Surface::Code(0));
        assert_eq!(pick(over_code, px(1.), px(0.), &editors), Surface::Code(0));
    }

    #[test]
    fn the_page_stops_at_the_first_place_it_would_pass_going_that_way() {
        let editors = [editor(0, -100., -40.), editor(1, -900., -700.)];
        let (down, up) = (px(-1.), px(1.));
        let stop_between = |from, to, dy, editors: &[Editor]| stop_between(from, to, dy, true, editors);
        assert_eq!(stop_between(px(0.), px(-2000.), down, &editors), Some(px(-100.)));
        assert_eq!(stop_between(px(-100.), px(-2000.), down, &editors), Some(px(-900.)));
        assert_eq!(stop_between(px(0.), px(-40.), down, &editors), None);
        assert_eq!(stop_between(px(-2000.), px(0.), up, &editors), Some(px(-700.)));
        assert_eq!(stop_between(px(-800.), px(0.), up, &editors), Some(px(-700.)));
        assert_eq!(stop_between(px(-600.), px(0.), up, &editors), Some(px(-40.)));
        assert_eq!(stop_between(px(-100.), px(-800.), down, &editors), None);
        assert_eq!(stop_between(px(-700.), px(0.), up, &editors), Some(px(-40.)));
        assert_eq!(stop_between(px(-99.9), px(-800.), down, &editors), None);
        assert_eq!(stop_between(px(-700.1), px(-690.), up, &editors), None);
    }

    #[test]
    fn a_gesture_from_outside_the_reading_column_parks_nowhere() {
        let editors = [editor(0, -100., -40.), editor(1, -900., -700.)];
        assert_eq!(super::stop_between(px(0.), px(-2000.), px(-1.), false, &editors), None);
        assert_eq!(super::stop_between(px(-2000.), px(0.), px(1.), false, &editors), None);
    }
}
