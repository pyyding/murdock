//! A tag is a name for one commit. Which pull request a commit came in with, which tag lies behind another and what
//! two of them have apart, worked out from who sits on whom and what the host says merged. It reads nothing itself.

use std::collections::HashMap;

use crate::forge::PullRequest;
use crate::git::same_commit;

/// Bitbucket names a commit by this many hex digits, and nothing shorter is taken for one.
const NAMED_BY: usize = 12;

/// The commits under some tips: each stands before all it sits on.
#[derive(Debug, Default)]
pub struct Graph {
    listed: String,
    lines: Vec<usize>,
    at: HashMap<u128, u32>,
    parents: Vec<u32>,
    ends: Vec<usize>,
}

fn key(id: &str) -> Option<u128> {
    u128::from_str_radix(id.get(..32)?, 16).ok()
}

impl Graph {
    /// By what `git rev-list --topo-order --parents` prints.
    pub fn read(listed: String) -> Self {
        let mut graph = Self::default();
        let mut start = 0;
        for line in listed.lines() {
            if let Some(key) = line.split(' ').next().and_then(key) {
                graph.at.insert(key, graph.lines.len() as u32);
                graph.lines.push(start);
            }
            start += line.len() + 1;
        }
        for line in &graph.lines {
            let whole = listed[*line..].lines().next().unwrap_or_default();
            let on = whole.split(' ').skip(1).filter_map(|id| graph.at.get(&key(id)?).copied());
            graph.parents.extend(on);
            graph.ends.push(graph.parents.len());
        }
        graph.listed = listed;
        graph
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn id(&self, at: u32) -> &str {
        self.listed[self.lines[at as usize]..].split([' ', '\n']).next().unwrap_or_default()
    }

    pub fn find(&self, id: &str) -> Option<u32> {
        self.at.get(&key(id)?).copied()
    }

    pub fn parents(&self, at: u32) -> &[u32] {
        let at = at as usize;
        &self.parents[at.checked_sub(1).map_or(0, |before| self.ends[before])..self.ends[at]]
    }

    fn reach(&self, from: u32, seen: &mut [bool]) -> usize {
        let (mut todo, mut new) = (vec![from], 0);
        while let Some(at) = todo.pop() {
            if !std::mem::replace(&mut seen[at as usize], true) {
                new += 1;
                todo.extend(self.parents(at));
            }
        }
        new
    }

    fn under(&self, from: Option<u32>) -> Vec<bool> {
        let mut seen = vec![false; self.len()];
        from.map(|from| self.reach(from, &mut seen));
        seen
    }

    /// The commit and those under it, each on the first it was made on, newest first, down to one that is `seen`.
    fn line(&self, from: u32, seen: &[bool]) -> Vec<u32> {
        let next = |at: &u32| self.parents(*at).first().copied();
        std::iter::successors(Some(from), next).take_while(|at| !seen[*at as usize]).collect()
    }
}

/// Commits a merged pull request is known to have brought by more than the host's word: copies of its own.
pub type Copies = Vec<(usize, Vec<String>)>;

/// The pull request each commit came in with, as a place in `prs`. None is one that is not known for certain.
#[derive(Debug, Default)]
pub struct Came {
    with: Vec<Option<u32>>,
    named: Vec<Option<u32>>,
    /// Where each pull request that is under the tips landed, by the host's word.
    landed: Vec<Option<u32>>,
}

impl Came {
    /// `trunk` first: what it has came in by what is on it, whatever another line merged later. Then each of `tips`,
    /// the oldest first.
    pub fn read(
        graph: &Graph,
        trunk: Option<&str>,
        tips: &[&str],
        prs: &[PullRequest],
        copies: &Copies,
    ) -> Self {
        let landed = landed(graph, prs);
        let mut named = landed.clone();
        for (pr, ids) in copies {
            for at in ids.iter().filter_map(|id| graph.find(id)) {
                named[at as usize].get_or_insert(*pr as u32);
            }
        }
        let mut came = Self { with: vec![None; graph.len()], named, landed };
        let mut seen = vec![false; graph.len()];
        let mut tips: Vec<u32> = tips.iter().filter_map(|id| graph.find(id)).collect();
        tips.sort_unstable_by(|a, b| b.cmp(a));
        let trunk = trunk.and_then(|id| graph.find(id));
        trunk.into_iter().for_each(|at| came.walk(graph, prs, at, &mut seen));
        let on_trunk = seen.clone();
        tips.into_iter().for_each(|at| came.walk(graph, prs, at, &mut seen));
        // The commit a pull request was at when it merged, where no line holds it: it went in as another.
        let heads = named_heads(graph, prs);
        for (at, pr) in heads.into_iter().enumerate().filter(|(at, _)| !on_trunk[*at]) {
            came.with[at] = came.with[at].or(pr);
        }
        came
    }

    /// Down one line from its oldest commit up. What a merge on it brought is under its other parents and under
    /// nothing older, and came in with the pull request that was at that parent, unless it has a nearer one. A merge
    /// that a pull request had itself brought it only what it caught up with.
    fn walk(&mut self, graph: &Graph, prs: &[PullRequest], tip: u32, seen: &mut [bool]) {
        let mut lines = vec![(graph.line(tip, seen), None)];
        while let Some((line, over)) = lines.last_mut() {
            let (next, over) = (line.pop(), *over);
            let Some(at) = next else {
                lines.pop();
                continue;
            };
            if std::mem::replace(&mut seen[at as usize], true) {
                continue;
            }
            let with = self.named[at as usize].or(over);
            self.with[at as usize] = with;
            for side in graph.parents(at).iter().skip(1).rev().filter(|p| !seen[**p as usize]) {
                let was_at = |pr: &u32| prs[*pr as usize].was_at(graph.id(*side));
                lines.push((graph.line(*side, seen), self.landed[at as usize].filter(was_at).or(over)));
            }
        }
    }

    pub fn of(&self, graph: &Graph, id: &str) -> Option<usize> {
        self.with[graph.find(id)? as usize].map(|pr| pr as usize)
    }
}

/// The pull request that merged as each commit.
pub fn landed(graph: &Graph, prs: &[PullRequest]) -> Vec<Option<u32>> {
    named(graph, prs, |pr| [pr.merge_commit.as_deref(), pr.joined_by.as_deref()])
}

/// The pull request each commit is named by. One that two name is the one's that was at it, else nobody's.
fn named<'a, const N: usize>(
    graph: &Graph,
    prs: &'a [PullRequest],
    names: impl Fn(&'a PullRequest) -> [Option<&'a str>; N],
) -> Vec<Option<u32>> {
    let short = |id: &'a str| id.get(..NAMED_BY);
    let mut by: HashMap<&str, Vec<u32>> = HashMap::new();
    for (ix, pr) in prs.iter().enumerate() {
        for name in names(pr).into_iter().flatten().filter_map(short) {
            let of = by.entry(name).or_default();
            if of.last() != Some(&(ix as u32)) {
                of.push(ix as u32);
            }
        }
    }
    let mut out = vec![None; graph.len()];
    for at in 0..graph.len() as u32 {
        let id = graph.id(at);
        let Some(of) = id.get(..NAMED_BY).and_then(|short| by.get(short)) else { continue };
        let is =
            |ix: &&u32| names(&prs[**ix as usize]).into_iter().flatten().any(|name| same_commit(name, id));
        let of: Vec<&u32> = of.iter().filter(is).collect();
        let was_at = |ix: &&&u32| prs[***ix as usize].was_at(id);
        out[at as usize] = match of[..] {
            [one] => Some(*one),
            _ => match of.iter().filter(was_at).collect::<Vec<_>>()[..] {
                [one] => Some(**one),
                _ => None,
            },
        };
    }
    out
}

fn named_heads(graph: &Graph, prs: &[PullRequest]) -> Vec<Option<u32>> {
    let mut by: HashMap<&str, u32> = HashMap::new();
    for pr in prs {
        *by.entry(pr.source_commit.as_deref().unwrap_or_default()).or_default() += 1;
    }
    named(graph, prs, |pr| [pr.source_commit.as_deref().filter(|head| by.get(head) == Some(&1))])
}

/// What sort of name it is: its letters, whatever it counts or dates.
pub fn sort_of(name: &str) -> String {
    name.chars().filter(|c| c.is_alphabetic()).flat_map(char::to_lowercase).collect()
}

/// The nearest tag behind `name`: of those on a commit under its own, the one it is the fewest commits ahead of,
/// first among names of its own sort. `tags` are names with their commits, and of two as near the first is taken.
pub fn behind<'a>(graph: &Graph, name: &str, commit: &str, tags: &[(&'a str, &str)]) -> Option<&'a str> {
    let tip = graph.find(commit)?;
    let under = graph.under(Some(tip));
    let there = |(_, id): &(&str, &str)| graph.find(id).filter(|at| *at != tip && under[*at as usize]);
    let sort = sort_of(name);
    let near = |only: bool| {
        let mut candidates: Vec<(u32, usize)> = tags
            .iter()
            .enumerate()
            .filter(|(_, tag)| !only || sort_of(tag.0) == sort)
            .filter_map(|(ix, tag)| Some((there(tag)?, ix)))
            .collect();
        candidates.sort_unstable();
        // What sits under one that was looked at is farther than that one.
        let (mut covered, mut best): (Vec<bool>, Option<(usize, usize)>) = (vec![false; graph.len()], None);
        for (at, ix) in candidates {
            if covered[at as usize] {
                continue;
            }
            let mut seen = vec![false; graph.len()];
            let has = graph.reach(at, &mut seen);
            covered.iter_mut().zip(&seen).for_each(|(all, one)| *all |= one);
            if best.is_none_or(|(most, first)| has > most || (has == most && ix < first)) {
                best = Some((has, ix));
            }
        }
        best.map(|(_, ix)| tags[ix].0)
    };
    near(true).or_else(|| near(false))
}

/// A pull request that brought something `this` has and `that` has not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Brought {
    /// Its place in the list asked with.
    pub pr: usize,
    /// It went in whole: the commit it merged as is there too.
    pub whole: bool,
    /// The newest commit of it there, by its place in the graph.
    pub newest: u32,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Apart {
    /// Newest first.
    pub brought: Vec<Brought>,
    /// The commits that came in with no pull request that is known, newest first.
    pub alone: Vec<String>,
    /// How many commits the other has that this one has not.
    pub lacks: usize,
}

/// What `this` has and `that` has not.
pub fn apart(graph: &Graph, came: &Came, this: &str, that: &str) -> Apart {
    let (here, there) = (graph.under(graph.find(this)), graph.under(graph.find(that)));
    let mut out = Apart::default();
    let mut place: HashMap<u32, usize> = HashMap::new();
    for at in 0..graph.len() {
        match (here[at], there[at]) {
            (true, false) => {}
            (false, true) => {
                out.lacks += 1;
                continue;
            }
            _ => continue,
        }
        let Some(pr) = came.with[at] else {
            out.alone.push(graph.id(at as u32).to_string());
            continue;
        };
        let ix = *place.entry(pr).or_insert_with(|| {
            out.brought.push(Brought { pr: pr as usize, whole: false, newest: at as u32 });
            out.brought.len() - 1
        });
        out.brought[ix].whole |= came.landed[at] == Some(pr);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_count_or_date_the_same_thing_are_of_one_sort() {
        for (a, b, one) in [
            ("api-v1.4.0", "api-v1.3.2", true),
            ("api-v1.4.0", "web-v1.3.2", false),
            ("v1.4.0", "v1.4.0-rc1", false),
            ("2026-11-02", "2026.12", true),
            ("V2", "v1", true),
            ("prod", "before-redis", false),
        ] {
            assert_eq!(sort_of(a) == sort_of(b), one, "{a} and {b}");
        }
    }
}
