//! The list a reviewer reads: the front doors a change reaches, nearest first, with the doors of
//! one route in one row (`docs/code-intelligence.md` §12, "How much Reach shows").
//!
//! Thirteen phone screens that read one answer are one thing to look at, the route and who asks
//! for it, not thirteen with the same way down. Every door is in exactly one row.

use std::collections::BTreeMap;

use super::entrypoints::{Door, State};

/// Calls away up to which a row is shown without being asked for. On 30 breaks picked before
/// anything was measured, every right door lay within four.
pub const NEAR: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Its doors by their place in the list: the route first where it is listed itself (each handler of
    /// it), then who asks for it, nearest first.
    pub doors: Vec<usize>,
    /// The doors ask for one route, or are it.
    pub route: bool,
    /// The change edits every door in it. One with a door the author was not in is for the reader.
    pub intended: bool,
    /// Calls to its nearest door.
    pub calls: usize,
    /// The change takes a door away that one in here still asks for.
    pub left_behind: bool,
}

impl Row {
    pub fn is_near(&self) -> bool {
        self.calls <= NEAR
    }
}

/// `doors` in rows, those the change does not edit first. Nearest first in each half, and of one
/// distance the row with a door left behind.
pub fn rows(doors: &[Door]) -> Vec<Row> {
    let mut asked: BTreeMap<(&str, &str), Vec<usize>> = BTreeMap::new();
    for (i, d) in doors.iter().enumerate() {
        if let Some(r) = &d.asks {
            asked.entry((&r.path, &r.label)).or_default().push(i);
        }
    }
    let mut out = Vec::new();
    for (i, d) in doors.iter().enumerate() {
        // A route goes with those who ask for it, below.
        if d.asks.is_none() && !asked.contains_key(&(d.path.as_str(), d.label.as_str())) {
            out.push(row(doors, vec![i], false));
        }
    }
    for ((path, label), mut askers) in asked {
        askers.sort_by(|a, b| {
            let key = |i: usize| (doors[i].calls(), &doors[i].label);
            key(*a).cmp(&key(*b))
        });
        let mut all: Vec<usize> = (0..doors.len())
            .filter(|&i| doors[i].asks.is_none() && doors[i].path == path && doors[i].label == label)
            .collect();
        all.append(&mut askers);
        out.push(row(doors, all, true));
    }
    out.sort_by(|a, b| {
        let key = |r: &Row| (r.intended, r.calls, !r.left_behind);
        let label = |r: &Row| &doors[r.doors[0]].label;
        key(a).cmp(&key(b)).then_with(|| label(a).cmp(label(b))).then_with(|| a.doors.cmp(&b.doors))
    });
    out
}

fn row(doors: &[Door], all: Vec<usize>, route: bool) -> Row {
    let intended = all.iter().all(|&i| doors[i].intended);
    let calls = all.iter().map(|&i| doors[i].calls()).min();
    let left_behind = all.iter().any(|&i| doors[i].left_behind());
    Row { doors: all, route, intended, calls: calls.unwrap_or_default(), left_behind }
}

/// What the change does to a door, in the word its row ends with: nothing for one only reached.
pub fn state(door: &Door) -> Option<&'static str> {
    match door.state {
        State::New => Some("new"),
        State::Removed => Some("removed"),
        State::Edited => Some("edited"),
        State::Reached => None,
    }
}
