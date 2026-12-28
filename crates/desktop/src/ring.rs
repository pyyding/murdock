//! A ring round an icon that fills with what has come of a download. It is open at the top: gray for what is still to
//! come, and over it the accent, from the gap's right end clockwise to its left.

use crate::theme::{Theme, contrast::over};
use gpui::{Hsla, IntoElement, canvas, div, prelude::*, px};
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

/// How often a download is asked how far it is.
pub const ASKED: Duration = Duration::from_millis(250);
/// A little longer than a report is old, so one report's glide runs into the next's.
const GLIDE: Duration = Duration::from_millis(300);
const FADE: Duration = Duration::from_millis(180);

/// As high as a small button: it lies over the button and takes no room.
const SIDE: f32 = 20.;
const STROKE: f32 = 1.5;
/// From the top to either end of the ring, in turns.
const HALF_GAP: f32 = 0.07;

/// How much of it is full, and how it comes, fills and goes. Nobody knows the share before the first report, and
/// then it is the gray ring alone.
#[derive(Clone, Debug)]
pub struct Filling {
    from: f32,
    to: f32,
    since: Instant,
    came: Instant,
    ended: Option<Instant>,
}

impl Filling {
    pub fn new(now: Instant) -> Filling {
        Filling { from: 0., to: 0., since: now, came: now, ended: None }
    }

    /// A report, which never takes back what an earlier one said. One with no known whole says nothing.
    pub fn reached(&mut self, got: u64, whole: u64, now: Instant) {
        let share = (got as f64 / whole.max(1) as f64).min(1.) as f32;
        if whole > 0 && share > self.to {
            (self.from, self.to, self.since) = (self.share(now, false), share, now);
        }
    }

    pub fn ends(&mut self, now: Instant) {
        self.ended = Some(now);
    }

    fn share(&self, now: Instant, still: bool) -> f32 {
        if still { self.to } else { self.from + (self.to - self.from) * gone(self.since, GLIDE, now) }
    }

    fn opacity(&self, now: Instant, still: bool) -> f32 {
        match (self.ended, still) {
            (Some(_), true) => 0.,
            (None, true) => 1.,
            (Some(ended), false) => 1. - gone(ended, FADE, now),
            (None, false) => gone(self.came, FADE, now),
        }
    }

    /// Whether the next frame would show another picture.
    fn moves(&self, now: Instant) -> bool {
        let glides = self.from != self.to && gone(self.since, GLIDE, now) < 1.;
        match self.ended {
            Some(ended) => gone(ended, FADE, now) < 1.,
            None => glides || gone(self.came, FADE, now) < 1.,
        }
    }

    /// `still` is Reduce Motion: it changes, and nothing moves.
    pub fn draw(&self, t: &Theme, now: Instant, still: bool) -> Option<impl IntoElement + use<>> {
        if !still && self.moves(now) {
            crate::ui::looping();
        }
        let opacity = self.opacity(now, still);
        (opacity > 0. || self.ended.is_none()).then(|| ring(t, self.share(now, still)).opacity(opacity))
    }
}

fn gone(since: Instant, whole: Duration, now: Instant) -> f32 {
    (now.saturating_duration_since(since).as_secs_f32() / whole.as_secs_f32()).min(1.)
}

/// The gray, with nothing of what is under it showing through where the accent crosses it.
fn track(t: &Theme) -> Hsla {
    // tone: the muted ink, quiet enough to be what is not there yet.
    over(t.text_muted.opacity(0.4), t.background.into()).into()
}

/// The accent's part of the ring, in turns from the top. None while nothing has come.
fn filled(share: f32) -> Option<(f32, f32)> {
    (share > 0.).then(|| (HALF_GAP, HALF_GAP + share.min(1.) * (1. - 2. * HALF_GAP)))
}

pub fn ring(t: &Theme, share: f32) -> impl IntoElement + Styled + use<> {
    let (gray, blue) = (track(t), t.accent);
    let arcs = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            // Its nought is the top.
            let ring = crate::ui::Ring::new(bounds, -TAU / 4., STROKE);
            let mut arc = |(from, to): (f32, f32), ink| ring.arc(from * TAU, to * TAU, ink, window);
            arc((HALF_GAP, 1. - HALF_GAP), gray);
            if let Some(part) = filled(share) {
                arc(part, blue);
            }
        },
    );
    // A canvas takes no opacity itself.
    div().flex_none().size(px(SIDE)).debug_selector(|| "ring round".into()).child(arcs.size_full())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{THEMES, contrast::ratio};

    fn after(now: Instant, ms: u64) -> Instant {
        now + Duration::from_millis(ms)
    }

    #[test]
    fn it_fills_from_the_gaps_right_end_clockwise_to_its_left() {
        assert_eq!(filled(0.), None, "nothing has come");
        let (from, small) = filled(0.01).expect("a little has");
        assert_eq!(from, HALF_GAP);
        assert!(small > from && small < 0.1, "right of the top: {small}");
        assert!((filled(0.5).unwrap().1 - 0.5).abs() < 1e-6, "half is the bottom");
        for whole in [1., 7.] {
            assert!((filled(whole).unwrap().1 - (1. - HALF_GAP)).abs() < 1e-6, "the gap stays open");
        }
    }

    /// Whatever is reported and whenever it is looked at, it only ever goes on, and never beyond the whole.
    #[test]
    fn it_never_goes_back() {
        let start = Instant::now();
        let mut ring = Filling::new(start);
        let (mut now, mut last) = (start, 0.);
        for (got, whole) in
            [(0, 0), (9, 0), (0, 100), (1, 100), (50, 100), (20, 100), (70, 100), (0, 0), (400, 100)]
        {
            ring.reached(got, whole, now);
            for _ in 0..4 {
                let share = ring.share(now, false);
                assert!(share >= last && share <= 1., "{got} of {whole}: {last} then {share}");
                last = share;
                now = after(now, 40);
            }
        }
        assert_eq!(ring.share(after(now, 400), false), 1.);

        let mut unknown = Filling::new(start);
        unknown.reached(9, 0, start);
        assert_eq!(unknown.share(after(start, 400), false), 0., "no whole, no share");
    }

    #[test]
    fn it_glides_fades_and_then_asks_for_no_frame() {
        let start = Instant::now();
        let mut ring = Filling::new(start);
        assert!(ring.moves(start) && ring.opacity(start, false) == 0.);
        let rest = after(start, 200);
        assert!(!ring.moves(rest) && ring.opacity(rest, false) == 1.);

        ring.reached(40, 100, rest);
        let halfway = ring.share(after(rest, 150), false);
        assert!(halfway > 0. && halfway < 0.4 && ring.moves(after(rest, 150)), "{halfway}");
        assert!(!ring.moves(after(rest, 300)), "it stands until the next report");
        assert_eq!(ring.share(rest, true), 0.4, "Reduce Motion is there at once");

        let end = after(rest, 1000);
        ring.ends(end);
        assert!(ring.moves(end) && ring.opacity(after(end, 90), false) < 1.);
        assert_eq!(ring.opacity(end, true), 0., "Reduce Motion takes it away at once");
        assert!(!ring.moves(after(end, 180)) && ring.opacity(after(end, 180), false) == 0.);
    }

    #[test]
    fn it_reads_in_every_theme() {
        for named in THEMES.iter() {
            let t = named.palette;
            let [page, gray, blue] = [t.background, track(t), t.accent].map(gpui::Rgba::from);
            let (quiet, full) = (ratio(gray, page), ratio(blue, page));
            assert!(quiet >= 1.5, "{}: the gray shows at {quiet:.2}", named.id);
            assert!(full >= 3., "{}: the accent shows at {full:.2}", named.id);
            assert!(ratio(blue, gray) >= 1.5, "{}: on the gray at {:.2}", named.id, ratio(blue, gray));
        }
    }
}
