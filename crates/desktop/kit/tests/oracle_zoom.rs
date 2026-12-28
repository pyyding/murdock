//! Law:              a picture zoomed by two fingers keeps the point under them where it is, unless an edge of it
//!                   would come into its frame; it never leaves its frame, is never smaller than it fits nor larger
//!                   than its limit; moved, it goes with the fingers and stops at its edges; zoomed out it always ends
//!                   as it fits; and in a frame of another size the middle of it stays the middle. In a text whose
//!                   letters grow, what is under the fingers is the same place of the same paragraph after its lines
//!                   wrapped again, and a table's cell stays there unless an end of the table is in the way.
//! Source:           decided 22 December 2026: an artifact beside the change can be zoomed with a pinch.
//! Domain:           pictures and rooms of any shape, and whole streams of pinches, moves, double presses and new
//!                   frames; texts of any paragraphs that each grow by an amount of their own. How far GPUI says
//!                   two fingers went is a unit test of `Pinch`.
//! Reference:        `Seen`, which knows only the drawn rectangle, and asks of it what a person sees.
//! Production path:  `Frame`, `stays` and `side`, asked by the artifact shown large (`detail/artifacts/zoomed.rs`) and by the viewer.
//! Prove it rejects: `the_judge_can_fail`.

use murdock_kit::zoom::{Frame, MOST, Stand, side, stays};
use proptest::prelude::*;

type Pair = (f32, f32);

/// Proptest's own range of `f32` panics once in some ten million numbers.
fn span(from: f32, to: f32) -> impl Strategy<Value = f32> {
    (0u16..=60_000).prop_map(move |n| from + (to - from) * n as f32 / 60_000.)
}

#[derive(Debug, Clone, Copy)]
enum Does {
    Pinch { by: f32, at: Pair },
    Moves(Pair),
    Twice(Pair),
    Room(Pair),
}

fn frame() -> impl Strategy<Value = Frame> {
    let room = (span(80., 2500.), span(80., 1400.));
    (room, span(0.05, 1.), span(0.05, 1.), any::<bool>(), span(1., 8.), any::<bool>()).prop_map(
        |(room, w, h, wide, own, top)| {
            // As large as it fits: at the room's edge one way, or smaller than it both ways where it is small.
            let fit = if own > 1.5 {
                if wide { (room.0, room.1 * h) } else { (room.0 * w, room.1) }
            } else {
                (room.0 * w, room.1 * h)
            };
            Frame { room, fit, own: if own > 1.5 { own } else { 1. }, top }
        },
    )
}

fn does() -> impl Strategy<Value = Does> {
    let part = || (span(0., 1.), span(0., 1.));
    prop_oneof![
        5 => (span(0.7, 1.5), part()).prop_map(|(by, at)| Does::Pinch { by, at }),
        4 => (span(-400., 400.), span(-400., 400.)).prop_map(Does::Moves),
        1 => part().prop_map(Does::Twice),
        1 => (span(80., 2500.), span(80., 1400.)).prop_map(Does::Room),
    ]
}

/// The picture as it is drawn: one side of it in one side of the room.
#[derive(Debug, Clone, Copy)]
struct Seen {
    room: f32,
    from: f32,
    size: f32,
}

impl Seen {
    fn of(f: &Frame, s: Stand) -> [Seen; 2] {
        let (at, size) = (f.place(s), f.size(s.times));
        [Seen { room: f.room.0, from: at.0, size: size.0 }, Seen { room: f.room.1, from: at.1, size: size.1 }]
    }

    fn slack(&self) -> f32 {
        0.05 + self.size * 2e-5
    }

    /// Larger than the room it fills it, and smaller it is all there.
    fn in_its_frame(&self) -> bool {
        let (left, right) = (self.from, self.room - self.from - self.size);
        match self.size > self.room {
            true => left <= self.slack() && right <= self.slack(),
            false => left >= -self.slack() && right >= -self.slack(),
        }
    }

    /// It could not go further this way: an edge is at the room's, or it is smaller than the room.
    fn stopped(&self) -> bool {
        let right = self.room - self.from - self.size;
        self.size <= self.room + self.slack()
            || self.from.abs() <= self.slack()
            || right.abs() <= self.slack()
    }

    fn part_at(&self, at: f32) -> f32 {
        (at - self.from) / self.size
    }

    /// How far on the screen what was at `at` is from there now.
    fn strays(&self, now: &Seen, at: f32) -> f32 {
        (now.from + self.part_at(at) * now.size - at).abs()
    }
}

fn judge(was: [Seen; 2], now: [Seen; 2], did: Does) -> Result<(), String> {
    for (was, now, n) in [(was[0], now[0], 0), (was[1], now[1], 1)] {
        let side = |p: Pair| if n == 0 { p.0 } else { p.1 };
        let slack = now.slack() + was.slack() * now.size / was.size;
        if !now.in_its_frame() {
            return Err(format!("{did:?}: it left its frame: {now:?}"));
        }
        let (gone, may) = match did {
            Does::Pinch { at, .. } => (was.strays(&now, side(at) * was.room), was.stopped() || now.stopped()),
            Does::Moves(by) => ((now.from - was.from - side(by)).abs(), now.stopped()),
            Does::Room(_) => {
                let middle = was.part_at(was.room / 2.) * now.size + now.from;
                ((middle - now.room / 2.).abs(), was.stopped() || now.stopped())
            }
            Does::Twice(_) => (0., true),
        };
        if gone > slack && !may {
            return Err(format!("{did:?}: {gone} from where it belongs: {was:?} {now:?}"));
        }
    }
    Ok(())
}

fn acts(f: &mut Frame, s: Stand, did: Does) -> Stand {
    let point = |f: &Frame, p: Pair| (p.0 * f.room.0, p.1 * f.room.1);
    match did {
        Does::Pinch { by, at } => f.zoomed(s, by, point(f, at)),
        Does::Moves(by) => f.moved(s, by),
        Does::Twice(at) => f.pressed_twice(s, point(f, at)),
        Does::Room(room) => {
            let was = *f;
            let k = (room.0 / was.fit.0).min(room.1 / was.fit.1).min(was.own);
            *f = Frame { room, fit: (was.fit.0 * k, was.fit.1 * k), own: was.own / k, top: was.top };
            f.after(&was, s)
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn a_picture_goes_with_the_fingers_and_never_leaves_its_frame(
        frame in frame(),
        all in prop::collection::vec(does(), 1..30),
    ) {
        let (mut f, mut s) = (frame, Stand::FITS);
        for did in all {
            let was = (f, s);
            s = acts(&mut f, s, did);
            prop_assert!(s.times >= 1. && s.times <= (MOST * f.own).max(2.) * 1.0001, "{:?}", s);
            judge(Seen::of(&was.0, was.1), Seen::of(&f, s), did).map_err(TestCaseError::fail)?;
        }
        let mut out = s;
        for _ in 0..40 {
            out = f.zoomed(out, 0.8, (f.room.0 * 0.3, f.room.1 * 0.9));
        }
        prop_assert_eq!(out, Stand::FITS, "zoomed out it fits");
        prop_assert!(f.pressed_twice(Stand::FITS, (1., 1.)).times > 1.4, "two presses do something");
        prop_assert_eq!(f.pressed_twice(f.zoomed(s, 1.5, (1., 1.)), (1., 1.)), Stand::FITS);
    }
}

/// Which paragraph is at `y` of the box, and how far into it, from its top.
fn read(parts: &[Pair], down: f32, y: f32) -> (usize, f32) {
    let n = parts.iter().rposition(|p| p.0 <= down + y).unwrap_or(0);
    (n, (down + y - parts[n].0) / parts[n].1)
}

fn under(parts: &[(f32, f32, f32)], grown: bool) -> Vec<Pair> {
    let mut top = 22.;
    let each = parts.iter().map(|(gap, high, k)| {
        let at = (top + gap, high * if grown { *k } else { 1. });
        top = at.0 + at.1;
        at
    });
    each.collect()
}

proptest! {
    #[test]
    fn the_words_under_the_fingers_stay_there_as_the_lines_wrap_again(
        parts in prop::collection::vec((span(0., 24.), span(20., 900.), span(0.3, 5.)), 1..40),
        part in 0usize..40,
        // Not on the seam of two, where a rounding says which it is.
        into in span(0.01, 0.99),
        y in span(0., 900.),
    ) {
        let (was, now) = (under(&parts, false), under(&parts, true));
        let at = was[part % was.len()];
        let down = at.0 + into * at.1 - y;
        let to = stays(&was, &now, down, y);
        let ((n, before), (m, after)) = (read(&was, down, y), read(&now, to, y));
        prop_assert_eq!(n, m, "another paragraph is there");
        prop_assert!((before - after).abs() < 0.01, "{} is now {}", before, after);
        prop_assert!((stays(&was, &was, down, y) - down).abs() < 0.05, "nothing changed and it moved");
        prop_assert_eq!(stays(&was, &now, 0., 0.), 0., "at its top it stays at its top");
    }

    #[test]
    fn a_cell_under_the_fingers_stays_there_unless_an_end_of_the_table_is_in_the_way(
        room in span(80., 1500.),
        long in span(20., 9000.),
        (at, from) in (span(0., 1.), span(0., 1.)),
        k in span(0.4, 2.5),
    ) {
        let (at, from) = (at * room, -from * (long - room).max(0.));
        let all = long * k;
        let to = side(k, at, from, (room, all));
        prop_assert!(to <= 0. && to >= -(all - room).max(0.) - 0.01, "it left its box");
        let stopped = to == 0. || (to + (all - room).max(0.)).abs() < 0.01;
        prop_assert!(stopped || ((at - to) / k - (at - from)).abs() < 0.05);
    }
}

#[test]
fn the_judge_can_fail() {
    let f = Frame { room: (400., 300.), fit: (400., 200.), own: 4., top: false };
    let s = f.zoomed(Stand::FITS, 3., (200., 150.));
    let seen = Seen::of(&f, s);
    let pinch = Does::Pinch { by: 1.2, at: (0.25, 0.75) };
    let good = f.zoomed(s, 1.2, (100., 225.));
    assert!(judge(seen, Seen::of(&f, good), pinch).is_ok());
    let middle = f.zoomed(s, 1.2, (200., 150.));
    assert!(judge(seen, Seen::of(&f, middle), pinch).is_err(), "zoomed round the middle");
    assert!(judge(seen, Seen::of(&f, s), Does::Moves((30., 0.))).is_err(), "it did not go with them");
    let gone = Stand { at: (20., s.at.1), ..s };
    assert!(judge(seen, Seen::of(&f, gone), Does::Moves((900., 0.))).is_err(), "it left its left edge");
}
