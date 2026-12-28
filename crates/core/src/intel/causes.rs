//! A long list of front doors as the few fan-outs it is: doors grouped by the changed
//! declaration their chains end at (`docs/code-intelligence.md` §12, "How much Reach shows").
//!
//! On the changes measured (2026-12-15), one changed declaration accounted for 72–100% of every
//! list past a screen: `CommandWrapperBuilder` for 330 of Fineract's routes, the query builder
//! for 85 of twenty's. Grouped by that cause, the fan-out is one line with its count and the hop
//! most of them pass through; what reaches the change some other way stays a row of its own. `intel entrypoints` prints it above the
//! complete list.

use std::collections::{BTreeMap, BTreeSet};

use super::entrypoints::Door;

/// A list this long or shorter is read whole: a head would cost more than it saves.
pub const FLAT: usize = 8;
/// Doors one changed declaration must reach to be a group; one that reaches fewer leaves them as
/// rows of their own.
pub const GROUP_AT: usize = 4;
/// A hop is the one most chains pass through when more than this share of them do.
const MOST: (usize, usize) = (3, 4);

/// The doors of a list, grouped by what they reach. Every door is in exactly one group or among
/// the loose rows, each by its place in the list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Causes {
    /// Largest first.
    pub groups: Vec<Group>,
    /// The doors in no group, in the list's order.
    pub loose: Vec<usize>,
    /// Each door's cause as a number, the same for doors of one cause (`T.m` folded into `T`):
    /// what "through N changed declarations" counts.
    pub cause: Vec<usize>,
}

impl Causes {
    /// How many changed declarations `doors` (places in the list) reach.
    pub fn causes_of(&self, doors: impl IntoIterator<Item = usize>) -> usize {
        doors.into_iter().filter_map(|i| self.cause.get(i)).collect::<BTreeSet<_>>().len()
    }
}

/// The doors a list is grouped over: reached through shared code (not intended).
pub fn reached(doors: &[Door]) -> Vec<Door> {
    doors.iter().filter(|d| !d.intended).cloned().collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// The changed declaration the chains end at: `UserService.fetchUser`, or its type when
    /// the change edits the type itself as well (`WorkspaceSelectQueryBuilder`).
    pub cause: String,
    /// Where the cause is written, as the chains give it.
    pub path: String,
    pub line: u32,
    /// Its doors, in the list's order.
    pub doors: Vec<usize>,
    /// How many of each kind, most first: `[("graphql", 56), ("job", 26), ("route", 3)]`.
    pub kinds: Vec<(String, usize)>,
    /// The hop farthest from the cause that more than ¾ of the chains pass through, never the
    /// cause's own type: `Screen` for 71 of 72 screens.
    pub through: Option<Through>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Through {
    pub at: String,
    /// The chains that pass through it.
    pub count: usize,
}

/// The changed declaration at the end of a door's chain: its file and its name. Two packages
/// that each declare a `start` are two causes.
pub fn cause_of(door: &Door) -> (&str, &str) {
    door.chain.last().map_or((door.path.as_str(), door.at.as_str()), |h| (h.path.as_str(), h.at.as_str()))
}

/// The kind a door reads as: its pack's, or the first word of its label.
pub fn kind_of(door: &Door) -> &str {
    if door.kind.is_empty() { door.label.split(' ').next().unwrap_or("") } else { &door.kind }
}

/// `doors` grouped by cause. A list of `FLAT` doors or fewer has no groups.
pub fn by_cause(doors: &[Door]) -> Causes {
    let raw: Vec<(&str, &str)> = doors.iter().map(cause_of).collect();
    let all: BTreeSet<(&str, &str)> = raw.iter().copied().collect();
    // `T.m` where `T` of the same file is itself a cause: one cause, the type.
    let cause: Vec<(&str, &str)> = raw
        .iter()
        .map(|&(path, c)| match c.rsplit_once('.') {
            Some((ty, _)) if all.contains(&(path, ty)) => (path, ty),
            _ => (path, c),
        })
        .collect();
    let ids: BTreeMap<(&str, &str), usize> =
        cause.iter().copied().collect::<BTreeSet<_>>().into_iter().enumerate().map(|(n, c)| (c, n)).collect();
    let numbered: Vec<usize> = cause.iter().map(|c| ids[c]).collect();
    if doors.len() <= FLAT {
        return Causes { groups: Vec::new(), loose: (0..doors.len()).collect(), cause: numbered };
    }
    let mut by: BTreeMap<(&str, &str), Vec<usize>> = BTreeMap::new();
    for (i, &c) in cause.iter().enumerate() {
        by.entry(c).or_default().push(i);
    }
    let mut groups: Vec<Group> =
        by.into_iter().filter(|(_, ix)| ix.len() >= GROUP_AT).map(|(c, ix)| group(doors, c, ix)).collect();
    groups.sort_by_key(|g| (std::cmp::Reverse(g.doors.len()), g.doors[0]));
    let grouped: BTreeSet<usize> = groups.iter().flat_map(|g| g.doors.iter().copied()).collect();
    let loose = (0..doors.len()).filter(|i| !grouped.contains(i)).collect();
    Causes { groups, loose, cause: numbered }
}

fn group(doors: &[Door], (path, cause): (&str, &str), ix: Vec<usize>) -> Group {
    // Where the cause is written: the last hop of a chain that ends at it by that name.
    let line = ix
        .iter()
        .filter_map(|&i| doors[i].chain.last())
        .find(|h| h.at == cause && h.path == path)
        .or_else(|| ix.first().and_then(|&i| doors[i].chain.last()))
        .map_or(0, |h| h.line);
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for &i in &ix {
        *kinds.entry(kind_of(&doors[i])).or_default() += 1;
    }
    let mut kinds: Vec<(String, usize)> = kinds.into_iter().map(|(k, n)| (k.to_string(), n)).collect();
    kinds.sort_by_key(|(k, n)| (std::cmp::Reverse(*n), k.clone()));
    Group {
        cause: cause.to_string(),
        path: path.to_string(),
        line,
        through: through(doors, cause, &ix),
        kinds,
        doors: ix,
    }
}

/// The hops between a door and its cause, nearest the door first: neither the door's own row
/// nor the changed declaration.
pub fn between(door: &Door) -> &[super::entrypoints::Hop] {
    door.chain.get(1..door.chain.len().saturating_sub(1)).unwrap_or_default()
}

fn through(doors: &[Door], cause: &str, ix: &[usize]) -> Option<Through> {
    let ty = cause.split('.').next().unwrap_or(cause);
    let own = |at: &str| at == ty || at.strip_prefix(ty).is_some_and(|r| r.starts_with('.'));
    // Per hop: the chains through it, and the fewest hops it ever sits from the cause.
    let mut seen: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for &i in ix {
        let hops = between(&doors[i]);
        let mut once = BTreeSet::new();
        for (k, h) in hops.iter().enumerate() {
            if h.at.is_empty() || own(&h.at) || !once.insert(h.at.as_str()) {
                continue;
            }
            let far = hops.len() - k;
            let e = seen.entry(&h.at).or_insert((0, usize::MAX));
            e.0 += 1;
            e.1 = e.1.min(far);
        }
    }
    seen.into_iter()
        .filter(|(_, (n, _))| n * MOST.1 > ix.len() * MOST.0)
        .max_by(|a, b| (a.1.1, a.1.0, std::cmp::Reverse(a.0)).cmp(&(b.1.1, b.1.0, std::cmp::Reverse(b.0))))
        .map(|(at, (count, _))| Through { at: at.to_string(), count })
}

/// `330 routes`, `85 front doors (56 GraphQL, 26 jobs, 3 routes)`: a group's doors by kind, as
/// its head counts them.
pub fn counted(kinds: &[(String, usize)]) -> String {
    let total: usize = kinds.iter().map(|(_, n)| n).sum();
    match kinds {
        [(k, n)] => format!("{n} {}", noun(k, *n)),
        _ => {
            let parts: Vec<String> = kinds.iter().map(|(k, n)| format!("{n} {}", short(k, *n))).collect();
            format!("{total} front doors ({})", parts.join(", "))
        }
    }
}

/// A kind as a noun: `routes`, `GraphQL fields`, `IPC channels`, `app roots`.
pub fn noun(kind: &str, n: usize) -> String {
    let one = n == 1;
    match kind {
        "graphql" => if one { "GraphQL field" } else { "GraphQL fields" }.to_string(),
        "ipc" => if one { "IPC channel" } else { "IPC channels" }.to_string(),
        "app" => if one { "app root" } else { "app roots" }.to_string(),
        k if one => k.to_string(),
        k => format!("{k}s"),
    }
}

/// The same inside a mixed count, where `56 GraphQL` says enough.
fn short(kind: &str, n: usize) -> String {
    if kind == "graphql" { "GraphQL".to_string() } else { noun(kind, n) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intel::entrypoints::{Evidence, Hop};

    fn door(label: &str, chain: &[&str]) -> Door {
        Door {
            label: label.into(),
            at: chain[0].into(),
            path: "a.ts".into(),
            line: 1,
            framework: "x".into(),
            kind: match label.split(' ').next().unwrap() {
                w if w.chars().all(|c| c.is_ascii_uppercase()) => "route".into(),
                w => w.into(),
            },
            intended: false,
            contract: Vec::new(),
            clients: Vec::new(),
            chain: chain
                .iter()
                .map(|at| Hop { at: (*at).into(), path: "a.ts".into(), line: 1, evidence: Evidence::Typed })
                .collect(),
            state: Default::default(),
            not_read: None,
            asks: None,
        }
    }

    #[test]
    fn the_fan_out_is_one_group_with_the_hop_most_chains_share() {
        let mut doors: Vec<Door> = (0..10)
            .map(|i| {
                door(&format!("screen S{i}"), &[&format!("S{i}"), "Screen", "Context.metric", "M.start"])
            })
            .collect();
        doors.push(door("screen Feeds", &["Feeds", "FeedsScreen", "List"]));
        let c = by_cause(&doors);
        assert_eq!(c.groups.len(), 1);
        let g = &c.groups[0];
        assert_eq!((g.cause.as_str(), g.doors.len()), ("M.start", 10));
        assert_eq!(g.through, Some(Through { at: "Screen".into(), count: 10 }));
        assert_eq!(c.loose, vec![10]);
        assert_eq!(counted(&g.kinds), "10 screens");
    }

    #[test]
    fn a_short_list_is_read_whole() {
        let doors: Vec<Door> = (0..FLAT).map(|i| door(&format!("GET /x{i}"), &["h", "C.m"])).collect();
        let c = by_cause(&doors);
        assert!(c.groups.is_empty());
        assert_eq!(c.loose.len(), FLAT);
    }

    #[test]
    fn a_member_of_a_changed_type_is_that_type() {
        let mut doors: Vec<Door> =
            (0..6).map(|i| door(&format!("job J{i}"), &["h", "B.run", "Q.where"])).collect();
        doors.extend((0..4).map(|i| door(&format!("GET /q{i}"), &["h", "Q"])));
        let c = by_cause(&doors);
        assert_eq!(c.groups.len(), 1);
        assert_eq!(c.groups[0].cause, "Q");
        assert_eq!(counted(&c.groups[0].kinds), "10 front doors (6 jobs, 4 routes)");
    }
}
