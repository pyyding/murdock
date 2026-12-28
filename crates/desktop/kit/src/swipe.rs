//! Two fingers sideways on a trackpad take the page away and show the one before it. `Swipe` hears every step of
//! every scroll first and says whose it is: the page's, as ever, or the swipe's. It knows no page and draws nothing.
//!
//! The rule that matters most: **what goes up or down is never a swipe**. A gesture is judged from its first
//! movement on, and once it is a scroll it stays one until the fingers lift. So does one that a box scrolling
//! sideways under the pointer took (`takes`).

use crate::order::Glide;
use gpui::Pixels;
use std::cell::Cell;
use std::time::{Duration, Instant};

/// How it feels, all of it. "WebKit" is Safari's own source, read on 22 December 2026: `ViewGestureController.cpp`,
/// `mac/ViewGestureControllerMac.mm` and `mac/SwipeProgressTrackerMac.mm`, Apple's own following of the fingers
/// since March 2026.
pub mod feel {
    /// So far sideways, in points, the page stays where it is: only then is it a swipe. WebKit's
    /// `minimumHorizontalSwipeDistance`.
    pub const BEGINS: f32 = 15.;
    /// Up or down by this much of the way sideways, it is a scroll: more than about 27° off level. WebKit's
    /// `minimumScrollEventRatioForSwipe`.
    pub const SLANT: f32 = 0.5;
    /// Let go, the page is thought on for this many seconds at the speed it had, so a flick counts. WebKit's
    /// `kineticProjectionDuration`.
    pub const CARRIED: f32 = 0.3;
    /// It goes if that brings it so far, in points, or over this much of a narrow window; else it comes back.
    /// WebKit's `completionThresholdPoints` and `maximumCompletionThresholdRatio`.
    pub const GOES: f32 = 187.5;
    pub const GOES_PART: f32 = 0.5;
    /// The speed is that of the last tenth of a second: fingers that stopped before they lifted do not flick. Ours.
    pub const SPEED_OVER: f32 = 0.1;
    /// How hard the page is pulled to its end once let go: a spring that starts as fast as the fingers were and
    /// never swings past. At this it is there in 0.45 s and nearly there in 0.2. WebKit's takes 0.1 to 0.4 s but
    /// leaves the hand with a jolt; Firefox's spring is 15.8, which is slower. Between the two is ours.
    pub const PULL: f32 = 22.;
    /// The page below is this much darker, and clears as it is uncovered. WebKit's `swipeOverlayDimmingOpacity`.
    pub const DIM: f32 = 0.12;
    /// The moving page's shadow: how wide in points, how dark at the page, and how it falls off, as parts of the
    /// two. It fades out over the last stretch of its own width. WebKit's `swipeOverlayShadowWidth`,
    /// `swipeOverlayShadowOpacity` and its sixteen steps, of which these five draw the same curve.
    pub const SHADE_W: f32 = 81.;
    pub const SHADE: f32 = 0.06;
    pub const SHADE_FALLS: [(f32, f32); 5] = [(0., 1.), (0.25, 0.71), (0.5, 0.25), (0.75, 0.04), (1., 0.)];
}

/// What the trackpad sends on by itself after the fingers lift comes at least this often.
const RUNS_ON: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Fingers came down, moving or not.
    Began,
    Moved,
    Ended,
    Cancelled,
}

/// One scroll event.
#[derive(Debug, Clone, Copy)]
pub struct Step {
    pub phase: Phase,
    /// How far the content goes, in points: right and down are more than nothing.
    pub by: (f32, f32),
    /// It came from a wheel with notches, which never swipes.
    pub wheel: bool,
    /// A box that scrolls sideways took the step before this one.
    pub taken: bool,
    pub at: Instant,
}

/// Whose a step is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hears {
    Page,
    Swipe,
}

/// The page that can go: how wide it is, and whether it is to be at its end at once when let go.
#[derive(Debug, Clone, Copy)]
pub struct Room {
    pub width: f32,
    pub still: bool,
}

#[derive(Debug, Clone, Copy, Default)]
enum Hand {
    #[default]
    Off,
    /// Not known yet: how far it went, and when it last moved, which is when the page was asked if it takes it.
    Judges {
        gone: (f32, f32),
        asked: Option<Instant>,
        room: Option<Room>,
    },
    /// A scroll until the fingers lift.
    Scrolls,
    Follows,
    /// Fingers came down on a page on its way.
    Catches {
        gone: (f32, f32),
    },
}

#[derive(Debug, Clone)]
enum Place {
    /// Under the fingers: how far out, and where it was a moment ago.
    Held {
        x: f32,
        trail: Vec<(Instant, f32)>,
    },
    Goes(Glide),
}

#[derive(Debug, Clone)]
struct Page {
    room: Room,
    place: Place,
    /// Where it goes, or went when it was caught: out of the window, or back to its place.
    leaves: bool,
}

impl Page {
    fn end(&self) -> f32 {
        if self.leaves { self.room.width } else { 0. }
    }

    fn at(&self, now: Instant) -> f32 {
        let x = match &self.place {
            Place::Held { x, .. } => *x,
            Place::Goes(glide) => glide.at(now),
        };
        x.clamp(0., self.room.width)
    }

    fn rests(&self, now: Instant) -> bool {
        match &self.place {
            Place::Held { .. } => false,
            // Pushed hard it would swing past its end and come back: at its end it stays.
            Place::Goes(glide) => {
                glide.rests(now)
                    || if self.leaves { glide.at(now) >= self.end() } else { glide.at(now) <= 0. }
            }
        }
    }

    fn goes(&mut self, speed: f32, now: Instant) {
        let (x, end) = (self.at(now), self.end());
        self.place = Place::Goes(match self.room.still {
            true => Glide::at_rest(end, now),
            false => Glide::from(x, speed, end, feel::PULL, now),
        });
    }

    fn holds(&mut self, x: f32, now: Instant) {
        self.place = Place::Held { x, trail: vec![(now, x)] };
    }

    fn follows(&mut self, by: f32, now: Instant) {
        let width = self.room.width;
        if let Place::Held { x, trail } = &mut self.place {
            *x = (*x + by).clamp(0., width);
            trail.retain(|(at, _)| now.saturating_duration_since(*at).as_secs_f32() <= feel::SPEED_OVER);
            trail.push((now, *x));
        }
    }

    fn speed(&self, now: Instant) -> f32 {
        let Place::Held { trail, .. } = &self.place else { return 0. };
        let fresh = |at: &Instant| now.saturating_duration_since(*at).as_secs_f32() <= feel::SPEED_OVER;
        let mut trail = trail.iter().filter(|(at, _)| fresh(at));
        let (Some(first), Some(last)) = (trail.next(), trail.next_back()) else { return 0. };
        // Two steps of one moment say nothing of speed: no hand is faster than a step in 4 ms.
        (last.1 - first.1) / last.0.saturating_duration_since(first.0).as_secs_f32().max(0.004)
    }

    fn let_go(&mut self, cancelled: bool, now: Instant) {
        let speed = self.speed(now);
        let least = feel::GOES.min(self.room.width * feel::GOES_PART);
        self.leaves = !cancelled && self.at(now) + speed * feel::CARRIED >= least;
        self.goes(speed, now);
    }
}

/// It goes up or down, or the other way, rather than back.
fn is_scroll((x, y): (f32, f32)) -> bool {
    y.abs() >= x * feel::SLANT
}

#[derive(Debug, Clone, Default)]
pub struct Swipe {
    hand: Hand,
    page: Option<Page>,
    /// When the last step came that the trackpad sent on after a swipe was let go.
    ran_on: Option<Instant>,
}

impl Swipe {
    /// Whose this step is. `room` is asked once, on a gesture's first movement, whether the page in front can be
    /// swiped away.
    pub fn hears(&mut self, step: Step, room: impl FnOnce() -> Option<Room>) -> Hears {
        let Step { phase, by, at, .. } = step;
        let over = |page: &Option<Page>| if page.is_some() { Hears::Swipe } else { Hears::Page };
        if step.wheel {
            return over(&self.page);
        }
        match phase {
            Phase::Began => {
                self.ran_on = None;
                self.hand = match &mut self.page {
                    Some(page) => {
                        page.holds(page.at(at), at);
                        Hand::Catches { gone: (0., 0.) }
                    }
                    None => Hand::Judges { gone: (0., 0.), asked: None, room: None },
                };
            }
            Phase::Moved => {}
            Phase::Ended | Phase::Cancelled => {
                let hand = std::mem::take(&mut self.hand);
                match (hand, &mut self.page) {
                    (Hand::Follows, Some(page)) => page.let_go(phase == Phase::Cancelled, at),
                    // Held for a moment and not moved, it goes on where it was going.
                    (Hand::Catches { .. }, Some(page)) => page.goes(0., at),
                    _ => return over(&self.page),
                }
                self.ran_on = Some(at);
                return over(&self.page);
            }
        }
        match &mut self.hand {
            Hand::Off => {
                let on = self.ran_on.is_some_and(|last| at.saturating_duration_since(last) < RUNS_ON);
                self.ran_on = on.then_some(at);
                if on { Hears::Swipe } else { over(&self.page) }
            }
            Hand::Scrolls => over(&self.page),
            _ if by == (0., 0.) => over(&self.page),
            Hand::Judges { gone, asked, room: known } => {
                *gone = (gone.0 + by.0, gone.1 + by.1);
                let Some(last) = asked.replace(at) else {
                    *known = if is_scroll(*gone) { None } else { room() };
                    if known.is_none() {
                        self.hand = Hand::Scrolls;
                    }
                    // Whatever scrolls sideways there hears this one, and says if it takes it.
                    return Hears::Page;
                };
                let room = known.filter(|_| !step.taken && !is_scroll(*gone));
                let Some(room) = room else {
                    self.hand = Hand::Scrolls;
                    return Hears::Page;
                };
                if gone.0 >= feel::BEGINS {
                    let trail = vec![(last, 0.)];
                    let mut page = Page { room, place: Place::Held { x: 0., trail }, leaves: false };
                    page.follows(by.0, at);
                    (self.page, self.hand) = (Some(page), Hand::Follows);
                }
                Hears::Swipe
            }
            Hand::Follows => {
                if let Some(page) = &mut self.page {
                    page.follows(by.0, at);
                }
                Hears::Swipe
            }
            Hand::Catches { gone } => {
                *gone = (gone.0 + by.0, gone.1 + by.1);
                let Some(page) = &mut self.page else { return Hears::Page };
                // Whoever scrolls the page they are going to does not stop it on its way.
                if is_scroll((gone.0.abs(), gone.1)) {
                    page.goes(0., at);
                    self.hand = Hand::Scrolls;
                } else {
                    page.follows(by.0, at);
                    self.hand = Hand::Follows;
                }
                Hears::Swipe
            }
        }
    }

    /// How far right the page in front stands, as long as the one below it shows.
    pub fn out(&self, now: Instant) -> Option<f32> {
        self.page.as_ref().map(|page| page.at(now))
    }

    /// Let go, it has come to its end, and `land` says which.
    pub fn rests(&self, now: Instant) -> bool {
        self.page.as_ref().is_some_and(|page| page.rests(now))
    }

    /// It moves by itself and wants another frame.
    pub fn goes(&self) -> bool {
        matches!(&self.page, Some(Page { place: Place::Goes(_), .. }))
    }

    pub fn width(&self) -> Option<f32> {
        self.page.as_ref().map(|page| page.room.width)
    }

    /// Ends it here and now, and says whether that is one page back: where it was going, and under the fingers
    /// where it came from.
    pub fn land(&mut self) -> bool {
        if matches!(self.hand, Hand::Follows | Hand::Catches { .. }) {
            self.hand = Hand::Scrolls;
        }
        let page = self.page.take();
        page.is_some_and(|page| page.leaves && matches!(page.place, Place::Goes(_)))
    }
}

thread_local! {
    static TAKEN: Cell<bool> = const { Cell::new(false) };
}

/// What is under the pointer scrolls sideways by itself, so the gesture is its own.
pub fn takes() {
    TAKEN.set(true);
}

/// The same of a box that stands at `offset` and hears a step of `by`: where it still has some of itself to show
/// at its left. Said by everything that scrolls sideways, while it hears the step.
pub fn takes_back(by: Pixels, offset: Pixels) {
    if by > Pixels::ZERO && offset < Pixels::ZERO {
        takes();
    }
}

/// Whether anything said so since this was last asked.
pub fn taken() -> bool {
    TAKEN.take()
}
