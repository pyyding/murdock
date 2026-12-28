//! Boxes that scroll, the bar of each, and the wheel over a box in a box.

mod bar;

use gpui::{
    AnyElement, App, Div, Element, Hsla, Pixels, Point, ScrollHandle, SharedString, Stateful, Window, div,
    prelude::*, px,
};

pub use bar::{BAR, Bar, HIT, Inks, PAD, ROOM, bar, bar_across};

/// Less than this is no more to see.
pub const EDGE: f32 = 1.;
/// How much of a sideways box's edge fades where more lies past it.
pub const FADE_W: f32 = 40.;

/// gpui scrolls every scrollable under the pointer at once, so a box inside a scrolling page moved
/// the page too, and went on moving it once the box reached its end.
#[derive(IntoElement)]
pub struct Area {
    el: Stateful<Div>,
    handle: Option<ScrollHandle>,
    axes: (bool, bool),
    fade: Option<(Ground, bool)>,
    inks: Option<fn(&Window) -> Inks>,
    hands_on: bool,
    runs_on: bool,
}

/// What a sideways box stands on, which its faded edges run into: the page's colour, and the colour
/// a group of the page turns under the pointer.
#[derive(Debug, Clone, PartialEq)]
pub struct Ground {
    page: Hsla,
    hovered: Option<(SharedString, Hsla)>,
}

impl Ground {
    pub fn of(page: Hsla) -> Self {
        Self { page, hovered: None }
    }

    /// While the pointer is on `group`, the box stands on `colour`.
    pub fn under(mut self, group: impl Into<SharedString>, colour: Hsla) -> Self {
        self.hovered = Some((group.into(), colour));
        self
    }

    /// The same ground with `tint` laid over it, for a box with a colour of its own.
    pub fn tinted(self, tint: Hsla) -> Self {
        Self { page: self.page.blend(tint), hovered: self.hovered.map(|(g, c)| (g, c.blend(tint))) }
    }
}

pub fn y(el: Stateful<Div>) -> Area {
    Area { el, handle: None, axes: (false, true), fade: None, inks: None, hands_on: false, runs_on: false }
}

pub fn x(el: Stateful<Div>) -> Area {
    Area { el, handle: None, axes: (true, false), fade: None, inks: None, hands_on: false, runs_on: false }
}

pub fn both(el: Stateful<Div>) -> Area {
    Area { el, handle: None, axes: (true, true), fade: None, inks: None, hands_on: false, runs_on: false }
}

impl Area {
    pub fn track(mut self, handle: &ScrollHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }

    /// It has bars, in the colours `inks` says. They lie over it and take no room, but for the one across where
    /// it `runs_on`.
    pub fn barred(mut self, inks: fn(&Window) -> Inks) -> Self {
        self.inks = Some(inks);
        self
    }

    /// Wheeled on at its end it moves the box round it, for the lists of one card. Else the wheel stays in it.
    pub fn hands_on(mut self) -> Self {
        self.hands_on = true;
        self
    }

    /// Its content is known to be wider than it: the bar across then stands clear of it, with `ROOM` at the foot
    /// from the first frame on.
    pub fn runs_on(mut self, runs_on: bool) -> Self {
        self.runs_on = runs_on;
        self
    }

    /// Says by its look that more lies to a side: that edge fades into `ground`, what the box stands
    /// on. `cut` is whether the content is known to run past the right edge, so the first frame,
    /// which has measured nothing yet, shows it too.
    pub fn fading(mut self, ground: Ground, cut: bool) -> Self {
        self.fade = Some((ground, cut));
        self.runs_on(cut)
    }
}

/// Which edges of a sideways box hide more: (left, right). Before the box is laid out it has no
/// measure of its own, and `cut` stands in for the right edge.
fn hides(laid: bool, at: Pixels, over: Pixels, cut: bool) -> (bool, bool) {
    match laid {
        true => (at < px(-EDGE), over + at > px(EDGE)),
        false => (false, cut),
    }
}

fn faded_edge(ground: &Ground, right: bool) -> Div {
    let (from, to) = if right { (0., 1.) } else { (1., 0.) };
    let into = move |c: Hsla| {
        gpui::linear_gradient(
            90.,
            gpui::linear_color_stop(c.opacity(from), 0.),
            gpui::linear_color_stop(c.opacity(to), 1.),
        )
    };
    let edge = div().absolute().top_0().bottom_0().w(px(FADE_W)).bg(into(ground.page));
    let edge = edge.debug_selector(|| format!("fades-{}", if right { "right" } else { "left" }));
    let edge = match ground.hovered.clone() {
        Some((group, colour)) => edge.group_hover(group, move |s| s.bg(into(colour))),
        None => edge,
    };
    if right { edge.right_0() } else { edge.left_0() }
}

impl Styled for Area {
    fn style(&mut self) -> &mut gpui::StyleRefinement {
        self.el.style()
    }
}

impl ParentElement for Area {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.el.extend(elements)
    }
}

impl InteractiveElement for Area {
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.el.interactivity()
    }
}

impl StatefulInteractiveElement for Area {}

impl RenderOnce for Area {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Area { mut el, handle, axes: (x, y), fade, inks, hands_on, runs_on } = self;
        let id = Element::id(&el).unwrap_or_else(|| "scroll".into());
        let handle = handle.unwrap_or_else(|| {
            window.use_keyed_state((id.clone(), "scroll"), cx, |_, _| ScrollHandle::new()).read(cx).clone()
        });
        if x && !y {
            el.style().restrict_scroll_to_axis = Some(true);
        }
        // What scrolls down too would pass under a bar in its own padding, so there the room is below the box.
        let below = if x && y && runs_on && inks.is_some() { ROOM } else { 0. };
        if x && !y && runs_on && inks.is_some() {
            let foot = &mut el.style().padding.bottom;
            let has = match foot {
                Some(gpui::DefiniteLength::Absolute(has)) => has.to_pixels(window.rem_size()),
                _ => px(0.),
            };
            *foot = Some(has.max(px(ROOM)).into());
        } else if below > 0. && fade.is_none() {
            el = el.mb(px(below));
        }
        // As it was drawn: this push may have moved it already when it is heard here.
        let (mine, at) = (handle.clone(), handle.offset().y);
        let area = el
            .when(x, |el| el.overflow_x_scroll())
            .when(y, |el| el.overflow_y_scroll())
            .track_scroll(&handle)
            .on_scroll(move |ev, window, cx| {
                let d = ev.delta.pixel_delta(window.line_height());
                let over = mine.max_offset();
                if keeps(d, over, (x, y)) && !(hands_on && ends(d, at, over.y)) {
                    cx.stop_propagation();
                }
            });
        let mut over = Vec::new();
        if let Some((ground, cut)) = &fade {
            let laid = handle.bounds().size.width > px(0.);
            if !laid {
                // Its first frame cannot know whether it runs over; the next one can.
                window.request_animation_frame();
            }
            let (left, right) = hides(laid, handle.offset().x, handle.max_offset().x, *cut);
            let edges = div().size_full().relative();
            let edges = edges
                .when(left, |d| d.child(faded_edge(ground, false)))
                .when(right, |d| d.child(faded_edge(ground, true)));
            over.push(edges.into_any_element());
        }
        // The bars last, as their thumbs go to the very ends.
        if let Some(inks) = inks.map(|inks| inks(window)) {
            let mut bar = |down| {
                let below = if down { 0. } else { below };
                bar::of_box(inks, &handle, (down, below), id.clone(), window, cx)
            };
            over.extend(x.then(|| bar(false)));
            over.extend(y.then(|| bar(true)));
        }
        let across = x.then(|| handle.clone());
        let area = crate::edge::Within { inner: area.into_any_element(), up_down: y, across, over };
        if fade.is_none() {
            return area.into_any_element();
        }
        // One that scrolls down too is as high as what it stands in.
        div()
            .relative()
            .w_full()
            .when(y, |d| d.h_full().pb(px(below)))
            .min_w_0()
            .child(area)
            .into_any_element()
    }
}

fn keeps(d: Point<Pixels>, over: Point<Pixels>, (x, y): (bool, bool)) -> bool {
    match d.x.abs() > d.y.abs() {
        true => x && over.x > px(EDGE),
        false => y && over.y > px(EDGE),
    }
}

/// It stands at the end this push goes to.
fn ends(d: Point<Pixels>, at: Pixels, over: Pixels) -> bool {
    match d.y < px(0.) {
        _ if d.x.abs() > d.y.abs() => false,
        true => at <= px(EDGE) - over,
        false => at >= px(-EDGE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;

    /// A ground has both colours, and a box with a colour of its own lays it over both.
    #[test]
    fn a_ground_keeps_the_colour_it_turns_under_the_pointer() {
        let (page, lit, tint) =
            (gpui::hsla(0., 0., 0.9, 1.), gpui::hsla(0., 0., 1., 1.), gpui::hsla(0., 0., 0., 0.1));
        let ground = Ground::of(page).under("card", lit);
        assert_eq!(ground.hovered, Some(("card".into(), lit)));
        let tinted = ground.tinted(tint);
        assert_eq!(tinted.page, page.blend(tint));
        assert_eq!(tinted.hovered, Some(("card".into(), lit.blend(tint))), "the tint lies on both");
        assert_ne!(tinted.page, tinted.hovered.unwrap().1);
    }

    #[test]
    fn a_box_with_more_to_show_keeps_the_wheel_and_one_without_leaves_it() {
        let (down, across) = (point(px(0.), px(-40.)), point(px(-40.), px(0.)));
        let over = point(px(80.), px(200.));
        assert!(keeps(down, over, (false, true)), "at its end too: where it stands does not come into it");
        assert!(!keeps(down, point(px(0.), px(0.5)), (false, true)), "everything is on screen");
        assert!(!keeps(across, over, (false, true)));
        assert!(!keeps(down, over, (true, false)), "a wide table does not stop the page");
        assert!(keeps(across, over, (true, false)));
    }

    #[test]
    fn a_box_that_hands_on_does_so_at_the_end_it_is_pushed_to() {
        let (down, up, across) = (point(px(0.), px(-40.)), point(px(0.), px(40.)), point(px(-40.), px(0.)));
        let ends = |d| [0., -100., -200.].map(|at| super::ends(d, px(at), px(200.)));
        assert_eq!(ends(down), [false, false, true]);
        assert_eq!(ends(up), [true, false, false]);
        assert_eq!(ends(across), [false; 3]);
    }

    #[test]
    fn a_sideways_box_fades_the_edges_that_hide_more() {
        let (at_start, over) = (px(0.), px(300.));
        assert_eq!(hides(true, at_start, over, false), (false, true), "more to the right only");
        assert_eq!(hides(true, px(-120.), over, false), (true, true), "in the middle");
        assert_eq!(hides(true, px(-300.), over, true), (true, false), "at its end");
        assert_eq!(hides(true, at_start, px(0.), true), (false, false), "it fits, whatever was guessed");
        assert_eq!(hides(true, at_start, px(EDGE), false), (false, false), "a hair over is no more");
    }

    #[test]
    fn before_its_first_layout_a_box_fades_only_where_it_is_known_to_be_cut() {
        assert_eq!(hides(false, px(0.), px(0.), true), (false, true));
        assert_eq!(hides(false, px(0.), px(0.), false), (false, false));
    }
}
