//! A list: which of its rows is marked, where a key takes the mark, and how far that scrolls. It is told how many
//! rows there are, which of them can be marked and where each stands; whoever draws them knows what they are.

use std::ops::Range;

use gpui::ScrollHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Next,
    Back,
    First,
    Last,
    PageDown,
    PageUp,
}

impl Step {
    /// It goes down the list.
    pub fn on(self) -> bool {
        matches!(self, Step::Next | Step::Last | Step::PageDown)
    }
}

/// A list as it stands now.
pub struct List<'a> {
    pub len: usize,
    /// Whether a row can be marked: a heading cannot.
    pub lands: &'a dyn Fn(usize) -> bool,
    /// Where a row stands in what scrolls. One that was never laid out stands nowhere: `0..0`.
    pub stands: &'a dyn Fn(usize) -> Range<f32>,
    /// How much of it is seen at once, 0 where it was never drawn.
    pub seen: f32,
}

impl List<'_> {
    fn next(&self, from: usize) -> Option<usize> {
        (from..self.len).find(|ix| (self.lands)(*ix))
    }

    fn back(&self, before: usize) -> Option<usize> {
        (0..before.min(self.len)).rev().find(|ix| (self.lands)(*ix))
    }

    /// Where `step` takes the mark from `at`. It stops at the ends, and a page is what is seen, with the row that
    /// was at its edge still in it. None where no row can be marked.
    pub fn step(&self, at: Option<usize>, step: Step) -> Option<usize> {
        let (first, last) = (self.next(0)?, self.back(self.len)?);
        let Some(at) = at.map(|at| at.min(self.len - 1)) else {
            return Some(if matches!(step, Step::Next | Step::First | Step::PageDown) {
                first
            } else {
                last
            });
        };
        let by_one = |on: bool| if on { self.next(at + 1) } else { self.back(at) };
        let to = match step {
            Step::First => return Some(first),
            Step::Last => return Some(last),
            Step::PageDown | Step::PageUp if self.seen <= 0. => by_one(step.on()),
            Step::Next | Step::Back => by_one(step.on()),
            Step::PageDown => {
                let start = (self.stands)(at).start;
                // A row not laid out yet stands at the top, over this one.
                let sees = |row: Range<f32>| row.start >= start && row.end <= start + self.seen;
                let far = (at + 1..self.len).take_while(|ix| sees((self.stands)(*ix)));
                far.filter(|ix| (self.lands)(*ix)).last().or_else(|| by_one(true))
            }
            Step::PageUp => {
                let start = (self.stands)(at).end - self.seen;
                let far = (0..at).rev().take_while(|ix| (self.stands)(*ix).start >= start);
                far.filter(|ix| (self.lands)(*ix)).last().or_else(|| by_one(false))
            }
        };
        // At an end it rests where it is, if that can be marked.
        Some(to.unwrap_or(if (self.lands)(at) {
            at
        } else if step.on() {
            last
        } else {
            first
        }))
    }
}

/// How far down to scroll so that what stands at `row` is seen whole, and no further. Of one higher than what is
/// seen, its start is.
pub fn bring(row: Range<f32>, down: f32, seen: f32) -> f32 {
    down.max(row.end - seen).min(row.start).max(0.)
}

/// The list among what `scroll` scrolls: its rows stand as they were laid out last. `child`: which of the box's
/// children a row is in.
pub fn laid(scroll: &ScrollHandle, child: impl Fn(usize) -> usize) -> (impl Fn(usize) -> Range<f32>, f32) {
    let (scroll, view) = (scroll.clone(), scroll.bounds());
    let stands = move |ix| {
        let at = scroll.bounds_for_item(child(ix)).map(|b| b.top() - view.top()..b.bottom() - view.top());
        at.map_or(0. ..0., |at| f32::from(at.start)..f32::from(at.end))
    };
    (stands, f32::from(view.size.height))
}

/// Where the mark goes when a list has other rows than before. `now` says where a row of before stands now. With
/// its own row gone it goes to the neighbour: the next one that is still there, else the one before.
pub fn kept(at: usize, before: usize, now: impl Fn(usize) -> Option<usize>) -> Option<usize> {
    let at = at.min(before);
    (at..before).chain((0..at).rev()).find_map(now)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    /// The list's own doing: where it starts, and where a new set of rows puts it.
    Nobody,
    Pointer,
    Keys,
}

/// The mark of a list that the pointer moves too.
#[derive(Debug, Clone, Copy)]
pub struct Cursor {
    at: usize,
    by: By,
    lit: bool,
}

impl Cursor {
    pub const fn new() -> Self {
        Cursor { at: 0, by: By::Nobody, lit: true }
    }

    pub fn at(&self) -> Option<usize> {
        self.lit.then_some(self.at)
    }

    pub fn resting(&self) -> usize {
        self.at
    }

    pub fn is(&self, ix: usize) -> bool {
        self.lit && self.at == ix
    }

    /// Whether it is on that row because the keys put it there, and not the pointer.
    pub fn keyed(&self, ix: usize) -> bool {
        self.is(ix) && self.by == By::Keys
    }

    /// Where the list itself put it, and neither the pointer nor a key.
    pub fn started(&self, ix: usize) -> bool {
        self.is(ix) && self.by == By::Nobody
    }

    /// It is where the list put it, lit or not.
    pub fn untouched(&self) -> bool {
        self.by == By::Nobody
    }

    /// Its row stands elsewhere now. Under the pointer it stays: that is where the pointer is.
    pub fn follow(&mut self, ix: usize) {
        if self.by != By::Pointer || !self.lit {
            self.at = ix;
        }
    }

    pub fn point(&mut self, ix: usize) -> bool {
        let moved = !self.lit || self.at != ix || self.by != By::Pointer;
        (self.at, self.by, self.lit) = (ix, By::Pointer, true);
        moved
    }

    pub fn leave(&mut self) -> bool {
        if self.by != By::Pointer || !self.lit {
            return false;
        }
        self.lit = false;
        true
    }

    /// Put out, an arrow lights it where it rests and does not move it.
    pub fn step(&mut self, step: Step, list: &List) -> Option<usize> {
        let rests = self.at.min(list.len.checked_sub(1)?);
        let lights = !self.lit && matches!(step, Step::Next | Step::Back) && (list.lands)(rests);
        let ix = if lights { rests } else { list.step(Some(rests), step)? };
        self.take(ix);
        Some(ix)
    }

    /// A key put it there.
    pub fn take(&mut self, ix: usize) {
        (self.at, self.by, self.lit) = (ix, By::Keys, true);
    }

    /// Back on the row somebody left the list from: lit until the pointer or a key names another.
    pub fn land(&mut self, ix: usize) {
        if !self.keyed(ix) {
            self.by = By::Nobody;
        }
        (self.at, self.lit) = (ix, true);
    }

    /// Put there by the list itself, so it is no longer where a key left it.
    pub fn set(&mut self, ix: usize) {
        self.at = ix;
        if self.by == By::Keys {
            self.by = By::Nobody;
        }
    }
}

impl Default for Cursor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// Rows of one height, all of them seen.
    fn step(c: &mut Cursor, step: Step, len: usize, lands: impl Fn(usize) -> bool) -> Option<usize> {
        c.step(step, &List { len, lands: &lands, stands: &|ix| ix as f32..ix as f32 + 1., seen: 1e6 })
    }

    const STEPS: [Step; 6] = [Step::Next, Step::Back, Step::First, Step::Last, Step::PageDown, Step::PageUp];

    /// A list of rows of these heights, under each other, and which of them can be marked.
    fn rows() -> impl Strategy<Value = Vec<(f32, bool)>> {
        prop::collection::vec((prop_oneof![Just(20f32), 5f32..60.], prop::bool::weighted(0.8)), 0..30)
    }

    fn tops(rows: &[(f32, bool)]) -> Vec<f32> {
        let mut at = 0.;
        let ends = rows.iter().map(|(h, _)| {
            at += h;
            at
        });
        std::iter::once(0.).chain(ends).collect()
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 1024, failure_persistence: None, ..Default::default() })]

        /// The law of the keys: whatever the rows, the mark is on one that can be marked, it goes the way the key
        /// says or rests at the end, one is one and a page is the furthest row that is seen together with this one.
        #[test]
        fn a_key_takes_the_mark_where_the_rules_say(
            rows in rows(), seen in prop_oneof![Just(0f32), 20f32..400.],
            from in prop::option::of(0..32usize), steps in prop::collection::vec(prop::sample::select(STEPS.to_vec()), 1..12),
        ) {
            let tops = tops(&rows);
            let marks: Vec<usize> = (0..rows.len()).filter(|ix| rows[*ix].1).collect();
            let list = List {
                len: rows.len(), lands: &|ix| rows[ix].1, stands: &|ix| tops[ix]..tops[ix + 1], seen,
            };
            let mut at = from;
            for step in steps {
                let to = list.step(at, step);
                let (Some(first), Some(last)) = (marks.first().copied(), marks.last().copied()) else {
                    prop_assert_eq!(to, None);
                    return Ok(());
                };
                let was = at.map(|at| at.min(rows.len() - 1));
                let after: Vec<usize> = marks.iter().copied().filter(|ix| was.is_none_or(|at| *ix > at)).collect();
                let before: Vec<usize> = marks.iter().copied().filter(|ix| was.is_none_or(|at| *ix < at)).collect();
                // Seen in one view with the row the mark was on.
                let beside = |ix: &&usize| was.is_some_and(|at| {
                    let (top, end) = (tops[at].min(tops[**ix]), tops[at + 1].max(tops[**ix + 1]));
                    end - top <= seen
                });
                let rests = |end: usize| was.filter(|at| marks.contains(at)).unwrap_or(end);
                let want = match step {
                    Step::First => first,
                    Step::Last => last,
                    Step::Next => after.first().copied().unwrap_or_else(|| rests(last)),
                    Step::Back => before.last().copied().unwrap_or_else(|| rests(first)),
                    Step::PageDown => after.iter().rfind(beside).or(after.first()).copied().unwrap_or_else(|| rests(last)),
                    Step::PageUp => before.iter().find(beside).or(before.last()).copied().unwrap_or_else(|| rests(first)),
                };
                prop_assert_eq!(to, Some(want), "{:?} from {:?}", step, at);
                at = to;
            }
        }

        /// The law of the view: what is marked is seen whole, or from its start where it is higher than the view,
        /// and what was seen already scrolls nothing.
        #[test]
        fn what_is_marked_comes_into_view_and_no_further(
            top in 0f32..2000., h in 1f32..300., down in 0f32..2000., seen in 20f32..600.,
        ) {
            let to = bring(top..top + h, down, seen);
            prop_assert!(to <= top && to >= 0.);
            prop_assert!(h > seen && to == top || top + h <= to + seen + 1e-3);
            if top >= down && top + h <= down + seen {
                prop_assert_eq!(to, down);
            } else if h <= seen {
                prop_assert!(to == top || (to - (top + h - seen)).abs() < 1e-3, "an edge of it is at an edge");
            }
        }

        /// The law of a list that changes: the mark goes with its row, and from one that is gone to the neighbour
        /// that is left, the next one before the one before.
        #[test]
        fn a_row_that_is_gone_gives_its_mark_to_its_neighbour(
            stay in prop::collection::vec(any::<bool>(), 1..20), at in 0..22usize, new in 0..4usize, turned: bool,
        ) {
            let mut now: Vec<usize> = (0..stay.len()).filter(|ix| stay[*ix]).collect();
            if turned {
                now.reverse();
            }
            now.splice(0..0, 100..100 + new);
            let to = kept(at, stay.len(), |ix| now.iter().position(|n| *n == ix));
            let at = at.min(stay.len());
            let next = (at..stay.len()).find(|ix| stay[*ix]);
            let want = next.or_else(|| (0..at).rev().find(|ix| stay[*ix]));
            prop_assert_eq!(to.map(|to| now[to]), want);
        }
    }

    #[test]
    fn a_row_put_out_is_lit_by_an_arrow_and_left_by_a_page() {
        let mut c = Cursor::new();
        c.point(3);
        c.leave();
        assert_eq!(step(&mut c, Step::Last, 9, |_| true), Some(8));
        c.point(3);
        c.leave();
        assert_eq!(step(&mut c, Step::Back, 9, |_| true), Some(3));
    }

    #[test]
    fn keys_walk_past_rows_that_cannot_be_lit() {
        let mut c = Cursor::new();
        let lands = |i: usize| matches!(i, 1 | 3);
        assert_eq!(step(&mut c, Step::Next, 4, lands), Some(1));
        assert_eq!(step(&mut c, Step::Next, 4, lands), Some(3), "the note between is walked over");
        assert_eq!(step(&mut c, Step::Next, 4, lands), Some(3), "at the edge it rests where it is");
        assert_eq!(step(&mut c, Step::Back, 4, lands), Some(1));
        assert_eq!(step(&mut c, Step::Back, 4, lands), Some(1), "nothing above it can be lit");
        assert_eq!(c.at(), Some(1));
        assert_eq!(c.by, By::Keys);
    }

    #[test]
    fn the_pointer_takes_it_and_says_only_when_that_changed_anything() {
        let mut c = Cursor::new();
        assert!(c.point(2), "onto a row from the keys");
        assert!(!c.point(2), "the pointer travelling within the row");
        assert!(c.point(3));
        assert_eq!(c.by, By::Pointer);
        step(&mut c, Step::Next, 5, |_| true);
        assert_eq!(c.by, By::Keys, "and the keys take it back");
        assert!(c.point(4), "the pointer on the row the keys left it on still takes it");
    }

    #[test]
    fn a_row_is_keyed_only_once_a_key_put_the_cursor_there() {
        let mut c = Cursor::new();
        assert!(c.is(0) && !c.keyed(0), "a list just drawn: nobody pressed a key");
        step(&mut c, Step::Next, 5, |_| true);
        assert!(c.keyed(1) && !c.keyed(0));
        c.point(1);
        assert!(!c.keyed(1), "the pointer took it");
        step(&mut c, Step::Next, 5, |_| true);
        c.set(0);
        assert!(c.is(0) && !c.keyed(0), "another tab's first row: no key put it there");
    }

    #[test]
    fn leaving_a_list_puts_out_the_row_the_pointer_lit() {
        let mut c = Cursor::new();
        c.point(2);
        assert!(c.leave());
        assert_eq!(c.at(), None);
        assert!(!c.is(2));
        assert_eq!(c.resting(), 2, "but it is remembered");
        assert!(!c.leave(), "leaving again changes nothing");
        assert!(c.point(2), "coming back onto the same row lights it, so it redraws");
    }

    #[test]
    fn leaving_never_puts_out_a_row_the_keys_lit() {
        let mut c = Cursor::new();
        step(&mut c, Step::Next, 5, |_| true);
        assert!(!c.leave(), "the pointer never took it");
        assert_eq!(c.at(), Some(1));
        c.point(3);
        step(&mut c, Step::Next, 5, |_| true);
        assert!(!c.leave(), "the keys took it back before the pointer left");
        assert_eq!(c.at(), Some(4));
    }

    #[test]
    fn the_keys_relight_an_unlit_cursor_where_it_rested() {
        let mut c = Cursor::new();
        c.point(2);
        c.leave();
        assert_eq!(
            step(&mut c, Step::Next, 5, |_| true),
            Some(2),
            "the first press lights it, not the row after"
        );
        assert_eq!(step(&mut c, Step::Next, 5, |_| true), Some(3), "the next one walks");
        c.point(0);
        c.leave();
        let lands = |i: usize| i != 0;
        assert_eq!(step(&mut c, Step::Next, 5, lands), Some(1), "resting on a header, it walks to a row");
    }

    #[test]
    fn set_moves_it_without_lighting_or_putting_out() {
        let mut c = Cursor::new();
        c.point(2);
        c.leave();
        c.set(4);
        assert_eq!(c.at(), None, "a reload's clamp does not light a list nobody is looking at");
        assert_eq!(c.resting(), 4);
        let mut c = Cursor::new();
        c.set(9);
        assert_eq!(c.at(), Some(9));
    }

    #[test]
    fn it_goes_with_its_row_unless_the_pointer_is_on_it() {
        let mut c = Cursor::new();
        c.point(2);
        c.follow(4);
        assert_eq!(c.resting(), 2, "where the pointer is");
        c.leave();
        c.follow(4);
        assert_eq!(c.resting(), 4, "the pointer is elsewhere by now");
        assert_eq!(c.at(), None, "and the row stays unlit");
    }

    #[test]
    fn an_empty_list_has_nowhere_to_go() {
        let mut c = Cursor::new();
        assert_eq!(step(&mut c, Step::Next, 0, |_| true), None);
        c.set(9);
        assert_eq!(step(&mut c, Step::Next, 3, |_| true), Some(2), "clamped into the list first");
    }
}
