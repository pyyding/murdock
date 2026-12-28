//! Places on a line, as whole points: every arc keeps its least length, and the weighted sum of what they are longer
//! is as small as the pivots allowed reach (Gansner et al., "A technique for drawing directed graphs").

use super::Steps;
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy)]
pub struct Arc {
    pub from: usize,
    pub to: usize,
    pub least: i64,
    pub weight: i64,
}

/// None where the arcs go round in a circle.
fn longest(n: usize, arcs: &[Arc]) -> Option<Vec<i64>> {
    let mut waits = vec![0; n];
    let mut out = vec![Vec::new(); n];
    for (i, a) in arcs.iter().enumerate() {
        waits[a.to] += 1;
        out[a.from].push(i);
    }
    let mut at = vec![0; n];
    let mut ready: VecDeque<usize> = (0..n).filter(|v| waits[*v] == 0).collect();
    let mut done = 0;
    while let Some(v) = ready.pop_front() {
        done += 1;
        for i in &out[v] {
            let a = arcs[*i];
            at[a.to] = at[a.to].max(at[v] + a.least);
            waits[a.to] -= 1;
            if waits[a.to] == 0 {
                ready.push_back(a.to);
            }
        }
    }
    (done == n).then_some(at)
}

struct Tree {
    /// For each place, the arc to what it hangs from; none for the root.
    up: Vec<Option<usize>>,
    /// Each before what hangs from it.
    order: Vec<usize>,
}

fn slack(a: &Arc, at: &[i64]) -> i64 {
    at[a.to] - at[a.from] - a.least
}

/// A tree of arcs at their least length over all of them, moving places to make one.
fn tight(n: usize, arcs: &[Arc], at: &mut [i64], steps: &Steps) -> Option<Vec<usize>> {
    let mut within = vec![false; n];
    within[0] = true;
    let mut tree = Vec::with_capacity(n - 1);
    while tree.len() + 1 < n {
        if !steps.take(n + arcs.len()) {
            return None;
        }
        let across = arcs.iter().enumerate().filter(|(_, a)| within[a.from] != within[a.to]);
        let (i, a) = across.min_by_key(|(_, a)| slack(a, at))?;
        let by = if within[a.from] { slack(a, at) } else { -slack(a, at) };
        if by != 0 {
            (0..n).filter(|v| within[*v]).for_each(|v| at[v] += by);
        }
        (within[a.from], within[a.to]) = (true, true);
        tree.push(i);
    }
    Some(tree)
}

fn hang(n: usize, arcs: &[Arc], tree: &[usize]) -> Tree {
    let mut near = vec![Vec::new(); n];
    for i in tree {
        near[arcs[*i].from].push(*i);
        near[arcs[*i].to].push(*i);
    }
    let mut up = vec![None; n];
    let mut order = vec![0];
    let mut next = 0;
    while next < order.len() {
        let v = order[next];
        next += 1;
        for i in &near[v] {
            if up[v] == Some(*i) {
                continue;
            }
            let other = arcs[*i].from + arcs[*i].to - v;
            up[other] = Some(*i);
            order.push(other);
        }
    }
    Tree { up, order }
}

pub fn solve(n: usize, arcs: &[Arc], steps: &Steps) -> Option<Vec<i64>> {
    let mut at = longest(n, arcs)?;
    if n < 2 {
        return Some(at);
    }
    let Some(mut tree) = tight(n, arcs, &mut at, steps) else { return Some(at) };
    let mut net = vec![0i64; n];
    for a in arcs {
        net[a.from] += a.weight;
        net[a.to] -= a.weight;
    }
    let pivots = (4_000_000 / (n + arcs.len())).min(4 * n + 50);
    for _ in 0..pivots {
        if !steps.take(4 * (n + arcs.len())) {
            break;
        }
        let hung = hang(n, arcs, &tree);
        let mut sum = net.clone();
        let mut worst: Option<(i64, usize)> = None;
        for v in hung.order.iter().skip(1).rev() {
            let Some(i) = hung.up[*v] else { continue };
            let a = arcs[i];
            let cut = if a.from == *v { sum[*v] } else { -sum[*v] };
            if cut < 0 && worst.is_none_or(|(w, _)| cut < w) {
                worst = Some((cut, *v));
            }
            let above = a.from + a.to - v;
            sum[above] += sum[*v];
        }
        let Some((_, v)) = worst else { break };
        let Some(leaves) = hung.up[v] else { break };
        let mut below = vec![false; n];
        below[v] = true;
        for u in &hung.order {
            if let Some(i) = hung.up[*u]
                && below[arcs[i].from + arcs[i].to - u]
            {
                below[*u] = true;
            }
        }
        let tail = arcs[leaves].from == v;
        // What comes in points from the head's side to the tail's.
        let enters = arcs
            .iter()
            .enumerate()
            .filter(|(i, a)| *i != leaves && below[a.from] != below[a.to] && below[a.to] == tail);
        let Some((i, a)) = enters.min_by_key(|(_, a)| slack(a, &at)) else { break };
        let by = if tail { -slack(a, &at) } else { slack(a, &at) };
        (0..n).filter(|u| below[*u]).for_each(|u| at[u] += by);
        if let Some(t) = tree.iter_mut().find(|t| **t == leaves) {
            *t = i;
        }
    }
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_finds_the_shortest_sum() {
        let arc = |from, to, least, weight| Arc { from, to, least, weight };
        let arcs = [arc(0, 1, 1, 1), arc(1, 2, 1, 1), arc(2, 3, 1, 1), arc(0, 4, 1, 1), arc(4, 3, 1, 5)];
        let steps = Steps(std::cell::Cell::new(1_000_000));
        let at = solve(5, &arcs, &steps).unwrap();
        assert_eq!((at[3] - at[0], at[3] - at[4]), (3, 1));
        assert!(solve(2, &[arc(0, 1, 1, 1), arc(1, 0, 1, 1)], &steps).is_none(), "a circle has no places");
    }
}
