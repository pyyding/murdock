use gpui::prelude::*;
use gpui::{Bounds, IntoElement, Window, canvas};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

pub const ENOUGH: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Sight {
    now: HashSet<u64>,
    since: HashMap<u64, Instant>,
}

thread_local! {
    static SIGHT: RefCell<Sight> = RefCell::default();
}

pub fn of(id: u64) -> impl IntoElement {
    canvas(
        move |bounds, window: &mut Window, _| {
            let whole = Bounds { origin: Default::default(), size: window.viewport_size() };
            if window.content_mask().bounds.intersect(&whole).contains(&bounds.center()) {
                SIGHT.with_borrow_mut(|s| {
                    s.now.insert(id);
                    s.since.entry(id).or_insert_with(Instant::now);
                });
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}

pub fn begin() {
    SIGHT.with_borrow_mut(|s| {
        let Sight { now, since } = s;
        since.retain(|id, _| now.contains(id));
        now.clear();
    });
}

pub fn restart_clocks() {
    let now = Instant::now();
    SIGHT.with_borrow_mut(|s| s.since.values_mut().for_each(|at| *at = now));
}

pub struct Seen {
    pub any_on_screen: bool,
    pub long_enough: Vec<u64>,
}

pub fn seen() -> Seen {
    SIGHT.with_borrow(|s| {
        let long = s.since.iter().filter(|(id, at)| s.now.contains(id) && at.elapsed() >= ENOUGH);
        Seen { any_on_screen: !s.now.is_empty(), long_enough: long.map(|(id, _)| *id).collect() }
    })
}
