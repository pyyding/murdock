//! Law:              what goes up or down is never a swipe, nor is a wheel, nor what a sideways box took; and once a
//!                   gesture is a scroll it stays one until the fingers lift. A page that is swiped goes with the
//!                   fingers point for point, and let go it always comes to an end: away or in its place.
//! Source:           decided 22 December 2026: a swipe goes back a page as in a native Mac app, and up-down scrolling is never caught.
//! Domain:           whole streams of scroll events, gestures one after the other, with fingers that come down on a
//!                   page still on its way, momentum after them, steps in no order a trackpad sends, and a wheel.
//!                   What GPUI makes of a real trackpad's events is not covered.
//! Reference:        `Judge`, written from the sentences above: it sees a whole gesture and knows neither the
//!                   states nor the numbers of `Swipe`, only the least a swipe must have done.
//! Production path:  `Swipe::hears`, called for every scroll event by `app/swipe.rs`.
//! Prove it rejects: `the_judge_can_fail`.

use murdock_kit::swipe::{Hears, Phase, Room, Step, Swipe, feel};
use proptest::prelude::*;
use std::time::{Duration, Instant};

const ROOM: Room = Room { width: 1200., still: false };

#[derive(Debug, Clone, Copy)]
struct Sent {
    phase: Phase,
    by: (f32, f32),
    wheel: bool,
    taken: bool,
    after: u64,
}

/// One gesture: where it mostly heads, how it wavers, whether something takes it, and what runs on after it.
fn gesture() -> impl Strategy<Value = Vec<Sent>> {
    let way = prop_oneof![
        4 => Just((1., 0.)),
        3 => prop_oneof![Just((0., 1.)), Just((0., -1.))],
        2 => (-1f32..1., -1f32..1.),
        1 => Just((-1., 0.)),
        2 => (0.7f32..1., -0.6f32..0.6),
    ];
    let steps = prop::collection::vec((0f32..40., -3f32..3., -3f32..3., 1u64..40), 0..25);
    let ends = prop_oneof![8 => Just(Some(Phase::Ended)), 1 => Just(Some(Phase::Cancelled)), 1 => Just(None)];
    let taken = prop_oneof![5 => Just(None), 1 => (0usize..4).prop_map(Some)];
    (way, steps, ends, taken, 0usize..6, any::<bool>()).prop_map(
        |((x, y), steps, ends, taken, runs, rests)| {
            let sent = |phase, by, after| Sent { phase, by, wheel: false, taken: false, after };
            let mut out = vec![sent(Phase::Began, (0., 0.), 5)];
            out.extend(steps.iter().enumerate().map(|(n, (far, dx, dy, after))| Sent {
                taken: taken == Some(n),
                ..sent(Phase::Moved, (x * far + dx, y * far + dy), *after)
            }));
            out.extend(ends.map(|phase| sent(phase, (0., 0.), if rests { 200 } else { 5 })));
            out.extend((0..runs).map(|n| sent(Phase::Moved, (x * 9. / (n + 1) as f32, y * 9.), 16)));
            out
        },
    )
}

fn stream() -> impl Strategy<Value = Vec<Sent>> {
    let any_phase = prop::sample::select(vec![Phase::Began, Phase::Moved, Phase::Ended, Phase::Cancelled]);
    let stray = (any_phase, -30f32..60., -30f32..30., any::<bool>(), any::<bool>(), 0u64..300);
    let stray = stray
        .prop_map(|(phase, x, y, wheel, taken, after)| vec![Sent { phase, by: (x, y), wheel, taken, after }]);
    let gap = (0u64..900)
        .prop_map(|after| vec![Sent { phase: Phase::Moved, by: (0., 0.), wheel: true, taken: false, after }]);
    prop::collection::vec(prop_oneof![6 => gesture(), 1 => stray, 1 => gap], 1..6)
        .prop_map(|all| all.concat())
}

/// What the sentences of the law allow the gesture that is under way.
#[derive(Debug, Clone, Default)]
struct Judge {
    /// The fingers are down, and how far they went.
    down: bool,
    gone: (f32, f32),
    /// It may never be a swipe any more.
    scroll: bool,
    /// They came down on a page on its way.
    caught: bool,
}

impl Judge {
    fn hears(&mut self, sent: &Sent, shown: bool) {
        if sent.wheel {
            return;
        }
        match sent.phase {
            Phase::Began => *self = Judge { down: true, caught: shown, ..Default::default() },
            Phase::Ended | Phase::Cancelled => *self = Judge::default(),
            Phase::Moved => {}
        }
        if !self.down || sent.by == (0., 0.) {
            return;
        }
        self.gone = (self.gone.0 + sent.by.0, self.gone.1 + sent.by.1);
        // As steep as half its way, or the other way: up, down or on, not back.
        self.scroll |= !shown && (self.gone.0 <= 0. || self.gone.1.abs() >= self.gone.0 / 2.);
        self.scroll |= !shown && sent.taken && self.gone != sent.by;
    }

    fn may_begin(&self, sent: &Sent) -> bool {
        self.down && !self.caught && !self.scroll && !sent.wheel && self.gone.0 > 0.
    }
}

fn runs(sent: &[Sent], mut judge: impl FnMut(&mut Judge, &Sent, bool)) -> Result<(), TestCaseError> {
    let (mut swipe, mut now, mut rule) = (Swipe::default(), Instant::now(), Judge::default());
    for (n, one) in sent.iter().enumerate() {
        now += Duration::from_millis(one.after);
        if swipe.rests(now) {
            swipe.land();
        }
        let was = swipe.out(now);
        let step = Step { phase: one.phase, by: one.by, wheel: one.wheel, taken: one.taken, at: now };
        let whose = swipe.hears(step, || Some(ROOM));
        let is = swipe.out(now);
        judge(&mut rule, one, was.is_some());
        let said = format!("step {n} of {sent:?}: {rule:?}, out {was:?} then {is:?}");
        if was.is_none() && is.is_some() {
            prop_assert!(rule.may_begin(one), "a scroll was caught: {said}");
        }
        if one.wheel || rule.scroll && was.is_none() {
            prop_assert_eq!(was, is, "only a swipe moves the page: {}", said);
            prop_assert!(was.is_some() || whose == Hears::Page, "a scroll was kept from the page: {said}");
        }
        prop_assert!(is.is_none() || whose == Hears::Swipe, "the page scrolls while it moves: {said}");
        if let (Some(was), Some(is), true) = (was, is, rule.down && !swipe.goes()) {
            let asked = if one.wheel { 0. } else { one.by.0 };
            let there = (was + asked).clamp(0., ROOM.width);
            prop_assert!((there - is).abs() < 0.01, "not with the fingers: {said}");
        }
        if let Some(out) = is {
            prop_assert!((0. ..=ROOM.width).contains(&out), "{said}");
        }
    }
    // Every page let go is at an end within a second, and none is moving with no finger on it.
    if !rule.down && swipe.width().is_some() {
        prop_assert!(swipe.goes(), "it hangs: {sent:?}");
        now += Duration::from_secs(1);
        prop_assert!(swipe.rests(now), "it never lands: {sent:?}");
        let out = swipe.out(now).unwrap_or_default();
        let back = swipe.land();
        prop_assert!((out - if back { ROOM.width } else { 0. }).abs() < 1., "it lands at {out}, back {back}");
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: ProptestConfig::default().cases.max(2048), ..Default::default() })]

    #[test]
    fn a_scroll_is_never_a_swipe(sent in stream()) {
        runs(&sent, |judge, one, shown| judge.hears(one, shown))?;
    }

    /// The other half: sideways and level it is one, whatever came before, so that the law is not kept by a swipe
    /// that never begins.
    #[test]
    fn level_and_far_enough_it_is_one(by in prop::collection::vec((2f32..40., -0.4f32..0.4), 2..30)) {
        let (mut swipe, mut now) = (Swipe::default(), Instant::now());
        let mut step = |phase, by| {
            now += Duration::from_millis(8);
            swipe.hears(Step { phase, by, wheel: false, taken: false, at: now }, || Some(ROOM));
            swipe.out(now).is_some()
        };
        step(Phase::Began, (0., 0.));
        let shows = by.iter().fold(false, |_, (x, part)| step(Phase::Moved, (*x, x * part)));
        let gone: f32 = by.iter().map(|(x, _)| x).sum();
        prop_assert_eq!(shows, gone >= feel::BEGINS, "gone {}", gone);
    }
}

#[test]
fn the_judge_can_fail() {
    let sent = |phase, by| Sent { phase, by, wheel: false, taken: false, after: 8 };
    let mut across = vec![sent(Phase::Began, (0., 0.))];
    across.extend([sent(Phase::Moved, (20., 0.)); 4]);
    runs(&across, |judge, one, shown| judge.hears(one, shown)).unwrap();
    // A judge that calls every gesture a scroll finds the swipe that begins in this one.
    let caught = runs(&across, |judge, one, shown| {
        judge.hears(one, shown);
        judge.scroll = true;
    });
    assert!(caught.unwrap_err().to_string().contains("a scroll was caught"));
}

fn plays(swipe: &mut Swipe, now: &mut Instant, steps: &[(Phase, f32, u64)]) {
    for (phase, x, after) in steps {
        *now += Duration::from_millis(*after);
        swipe
            .hears(Step { phase: *phase, by: (*x, 0.), wheel: false, taken: false, at: *now }, || Some(ROOM));
    }
}

#[test]
fn it_goes_by_how_far_and_how_fast_and_can_be_caught() {
    use Phase::{Began, Cancelled, Ended, Moved};
    let lands = |steps: &[(Phase, f32, u64)]| {
        let (mut swipe, mut now) = (Swipe::default(), Instant::now());
        plays(&mut swipe, &mut now, steps);
        swipe.rests(now + Duration::from_secs(1)).then(|| swipe.land())
    };
    let to = |far: f32, lifts: u64| {
        [(Began, 0., 8), (Moved, 20., 8), (Moved, 0.01, 8), (Moved, far, 300), (Ended, 0., lifts)]
    };
    assert_eq!(lands(&to(feel::GOES + 5., 200)), Some(true), "far enough and still");
    assert_eq!(lands(&to(feel::GOES - 5., 200)), Some(false), "not far enough and still");
    let flick = [(Began, 0., 8), (Moved, 12., 8), (Moved, 15., 8), (Moved, 20., 8), (Ended, 0., 4)];
    assert_eq!(lands(&flick), Some(true), "short and fast");
    let turned =
        [&to(500., 8)[..4], &[(Moved, -40., 8), (Moved, -60., 8), (Moved, -60., 8), (Ended, 0., 4)]].concat();
    assert_eq!(lands(&turned), Some(false), "thrown back from far out");
    assert_eq!(lands(&[&to(600., 8)[..4], &[(Cancelled, 0., 200)]].concat()), Some(false));

    let (mut swipe, mut now) = (Swipe::default(), Instant::now());
    plays(&mut swipe, &mut now, &to(400., 200));
    now += Duration::from_millis(40);
    let out = swipe.out(now).unwrap();
    assert!(out > 400. && out < 1190., "on its way at {out}");
    plays(&mut swipe, &mut now, &[(Began, 0., 0)]);
    let caught = swipe.out(now + Duration::from_millis(500)).unwrap();
    assert!((caught - out).abs() < 1., "it stands still under the fingers");
    plays(&mut swipe, &mut now, &[(Moved, -30., 8)]);
    assert!((swipe.out(now).unwrap() - (caught - 30.)).abs() < 1., "and goes with them");
}

#[test]
fn whoever_scrolls_the_page_it_goes_to_does_not_stop_it() {
    use Phase::{Began, Ended, Moved};
    let (mut swipe, mut now) = (Swipe::default(), Instant::now());
    plays(&mut swipe, &mut now, &[(Began, 0., 8), (Moved, 20., 8), (Moved, 300., 80), (Ended, 0., 200)]);
    plays(&mut swipe, &mut now, &[(Began, 0., 60)]);
    now += Duration::from_millis(8);
    swipe.hears(Step { phase: Moved, by: (0., -20.), wheel: false, taken: false, at: now }, || Some(ROOM));
    assert!(swipe.goes(), "it goes on");
    now += Duration::from_secs(1);
    assert!(swipe.rests(now) && swipe.land(), "and is one page back");
    let step = Step { phase: Moved, by: (0., -20.), wheel: false, taken: false, at: now };
    assert_eq!(swipe.hears(step, || Some(ROOM)), Hears::Page, "which then scrolls");
}

#[test]
fn with_reduce_motion_it_is_there_at_once() {
    use Phase::{Began, Ended, Moved};
    let (mut swipe, mut now) = (Swipe::default(), Instant::now());
    for (phase, x) in [(Began, 0.), (Moved, 20.), (Moved, 300.), (Ended, 0.)] {
        now += Duration::from_millis(8);
        let step = Step { phase, by: (x, 0.), wheel: false, taken: false, at: now };
        swipe.hears(step, || Some(Room { still: true, ..ROOM }));
    }
    assert!(swipe.rests(now) && swipe.land());
}
