//! One connected piece of a chart, set in rows along the way it flows. `x` goes across the flow and `y` along it:
//! a chart that goes from left to right is turned by whoever asked. The text of an arrow is an item of a row like
//! a box, so nothing can be drawn over it.

use super::Steps;
use super::simplex::{Arc, solve};
use std::collections::{BTreeMap, HashMap, VecDeque};

/// Room between two neighbours of a row.
const BESIDE: f32 = 22.;
/// Room beside a line.
const BY_LINE: f32 = 14.;
/// A row's distance from the next, before room for the lines that turn there.
const GAP: f32 = 22.;
/// Between two lines that run side by side across the flow.
pub const TRACK: f32 = 10.;
/// Between two arrows at one side of a box.
const PORT: f32 = 16.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    Anywhere,
    First,
    Last,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub w: f32,
    /// What its box takes of `w`, where arrows can meet it; the rest is the words of its loops.
    pub side: f32,
    pub h: f32,
    pub at: At,
}

#[derive(Debug, Clone, Default)]
pub struct Link {
    pub from: usize,
    pub to: usize,
    /// The label's width and height.
    pub label: Option<(f32, f32)>,
    /// Where it meets its two ends, from their middles, where that is settled.
    pub ports: (Option<f32>, Option<f32>),
}

#[derive(Debug, Default)]
pub struct Placed {
    pub w: f32,
    pub h: f32,
    /// The middle of each item.
    pub items: Vec<(f32, f32)>,
    /// From `from` to `to`, whichever way the rows go.
    pub paths: Vec<Vec<(f32, f32)>>,
    pub labels: Vec<Option<(f32, f32)>>,
}

/// The row of each item, two apart, so that a label has a row between. `upwards` turns every link first.
pub fn rank(items: &[Item], links: &[Link], upwards: bool, steps: &Steps) -> Vec<i64> {
    let n = items.len();
    let mut out = vec![Vec::new(); n];
    for l in links {
        let (a, b) = if upwards { (l.to, l.from) } else { (l.from, l.to) };
        if a != b {
            out[a].push(b);
        }
    }
    // Deep first from where things begin: a link back to what is still open closes a circle.
    let begins = |v: &usize| !out.iter().any(|to| to.contains(v));
    let mut roots: Vec<usize> = (0..n).filter(|v| items[*v].at == At::First).collect();
    roots.extend((0..n).filter(begins));
    roots.extend(0..n);
    let mut open = vec![0u8; n];
    let mut back = std::collections::HashSet::new();
    for root in roots {
        if open[root] != 0 {
            continue;
        }
        open[root] = 1;
        let mut stack = vec![(root, 0)];
        while let Some((v, next)) = stack.pop() {
            let Some(to) = out[v].get(next).copied() else {
                open[v] = 2;
                continue;
            };
            stack.push((v, next + 1));
            match open[to] {
                0 => {
                    open[to] = 1;
                    stack.push((to, 0));
                }
                1 => {
                    back.insert((v, to));
                }
                _ => {}
            }
        }
    }
    let mut arcs = Vec::new();
    for l in links.iter().filter(|l| l.from != l.to) {
        let (mut a, mut b) = if upwards { (l.to, l.from) } else { (l.from, l.to) };
        let turned = back.contains(&(a, b)) || items[a].at == At::Last || items[b].at == At::First;
        if turned {
            (a, b) = (b, a);
        }
        arcs.push(Arc { from: a, to: b, least: 2, weight: if turned { 1 } else { 2 } });
    }
    for (v, item) in items.iter().enumerate() {
        for u in (0..n).filter(|u| items[*u].at == At::Anywhere) {
            match item.at {
                At::First => arcs.push(Arc { from: v, to: u, least: 2, weight: 0 }),
                At::Last => arcs.push(Arc { from: u, to: v, least: 2, weight: 0 }),
                At::Anywhere => {}
            }
        }
    }
    let mut at = solve(n, &arcs, steps).unwrap_or_else(|| (0..n as i64).map(|i| i * 2).collect());
    let first = at.iter().copied().min().unwrap_or(0);
    at.iter_mut().for_each(|a| *a -= first);
    let ends = |kind: At, at: &[i64]| -> Vec<i64> {
        (0..n).filter(|v| items[*v].at == kind).map(|v| at[v]).collect()
    };
    // The ways in stand on one row, and so do the ways out.
    if let Some(row) = ends(At::First, &at).into_iter().min() {
        (0..n).filter(|v| items[*v].at == At::First).for_each(|v| at[v] = row);
    }
    if let Some(row) = ends(At::Last, &at).into_iter().max() {
        (0..n).filter(|v| items[*v].at == At::Last).for_each(|v| at[v] = row);
    }
    at
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum What {
    Item(usize),
    Bend(usize),
    Label(usize),
}

#[derive(Debug, Clone)]
struct Cell {
    what: What,
    row: usize,
    w: f32,
    side: f32,
    h: f32,
}

/// One step of a link, from a cell to one on the next row.
#[derive(Debug, Clone, Copy)]
struct Step {
    link: usize,
    a: usize,
    b: usize,
    /// How far from the cells' middles it starts and ends, where that is settled.
    off: (Option<f32>, Option<f32>),
}

struct Grid<'a> {
    left: &'a Steps,
    cells: Vec<Cell>,
    rows: Vec<Vec<usize>>,
    steps: Vec<Step>,
    /// The steps of each link, from its upper end down.
    chains: Vec<Vec<usize>>,
    /// Whether a link points up its chain.
    up: Vec<bool>,
}

fn grid<'a>(items: &[Item], links: &[Link], rank: &[i64], left: &'a Steps) -> Grid<'a> {
    let rows = rank.iter().copied().max().unwrap_or(0) as usize + 1;
    let mut cells: Vec<Cell> = (0..items.len())
        .map(|i| {
            let Item { w, side, h, .. } = items[i];
            Cell { what: What::Item(i), row: rank[i] as usize, w, side, h }
        })
        .collect();
    let mut load = vec![0f32; rows];
    let mut up = Vec::new();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for l in links {
        let turned = rank[l.from] > rank[l.to];
        let (a, b) = if turned { (l.to, l.from) } else { (l.from, l.to) };
        up.push(turned);
        spans.push((a, b));
    }
    // The shortest choose first, as they have the least choice of rows.
    let mut order: Vec<usize> = (0..links.len()).filter(|i| links[*i].label.is_some()).collect();
    order.sort_by_key(|i| rank[spans[*i].1] - rank[spans[*i].0]);
    let mut label_row = vec![None; links.len()];
    for i in order {
        let (a, b) = (rank[spans[i].0] as usize, rank[spans[i].1] as usize);
        let Some((w, _)) = links[i].label else { continue };
        let mid = (a + b) as f32 / 2.;
        let cost = |r: &usize| load[*r] + (*r as f32 - mid).abs() * 12.;
        let row = (a + 1..b).filter(|r| r % 2 == 1).min_by(|x, y| cost(x).total_cmp(&cost(y)));
        if let Some(row) = row {
            load[row] += w + BESIDE;
            label_row[i] = Some(row);
        }
    }
    // A row with nothing but lines passing through is no row.
    let mut used = vec![false; rows];
    cells.iter().for_each(|c| used[c.row] = true);
    label_row.iter().flatten().for_each(|r| used[*r] = true);
    let mut new = vec![0; rows];
    let mut count = 0;
    for r in 0..rows {
        new[r] = count;
        count += usize::from(used[r]);
    }
    cells.iter_mut().for_each(|c| c.row = new[c.row]);
    let mut steps = Vec::new();
    let mut chains = Vec::new();
    for (i, l) in links.iter().enumerate() {
        let (a, b) = spans[i];
        let (pa, pb) = if up[i] { (l.ports.1, l.ports.0) } else { l.ports };
        let label = label_row[i].map(|r: usize| new[r]);
        let mut chain = Vec::new();
        let mut last = a;
        for row in cells[a].row + 1..=cells[b].row {
            let next = match row == cells[b].row {
                true => b,
                false => {
                    let (what, w, h) = match l.label.filter(|_| label == Some(row)) {
                        Some((w, h)) => (What::Label(i), w, h),
                        None => (What::Bend(i), 2., 0.),
                    };
                    cells.push(Cell { what, row, w, side: w, h });
                    cells.len() - 1
                }
            };
            let off = (pa.filter(|_| last == a), pb.filter(|_| next == b));
            steps.push(Step { link: i, a: last, b: next, off });
            chain.push(steps.len() - 1);
            last = next;
        }
        chains.push(chain);
    }
    left.take(20 * steps.len());
    Grid { left, cells, rows: vec![Vec::new(); count], steps, chains, up }
}

struct Near {
    up: Vec<Vec<usize>>,
    down: Vec<Vec<usize>>,
}

impl Grid<'_> {
    fn near(&self) -> Near {
        let mut near =
            Near { up: vec![Vec::new(); self.cells.len()], down: vec![Vec::new(); self.cells.len()] };
        for (i, s) in self.steps.iter().enumerate() {
            near.down[s.a].push(i);
            near.up[s.b].push(i);
        }
        near
    }

    /// Where a step meets its cell, in places of the row.
    fn key(&self, pos: &[usize], cell: usize, off: Option<f32>) -> f32 {
        pos[cell] as f32 + off.map_or(0., |o| (o / self.cells[cell].w.max(1.)).clamp(-0.45, 0.45))
    }

    fn crossed(&self, pos: &[usize], near: &Near, row: usize) -> usize {
        let mut ends: Vec<(f32, f32)> = self.rows[row]
            .iter()
            .flat_map(|c| &near.down[*c])
            .map(|s| {
                let s = self.steps[*s];
                (self.key(pos, s.a, s.off.0), self.key(pos, s.b, s.off.1))
            })
            .collect();
        ends.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        self.left.take(10 + 10 * ends.len() + ends.len() * ends.len() / 2);
        let mut count = 0;
        for (i, a) in ends.iter().enumerate() {
            count += ends[i + 1..].iter().filter(|b| a.0 < b.0 && a.1 > b.1).count();
        }
        count
    }

    fn order(&mut self, near: &Near) {
        let mut seen = vec![false; self.cells.len()];
        let mut first: Vec<usize> = (0..self.cells.len()).collect();
        first.sort_by_key(|c| self.cells[*c].row);
        for root in first {
            let mut open = VecDeque::from([root]);
            while let Some(c) = open.pop_front() {
                if std::mem::replace(&mut seen[c], true) {
                    continue;
                }
                self.rows[self.cells[c].row].push(c);
                open.extend(near.down[c].iter().map(|s| self.steps[*s].b));
                open.extend(near.up[c].iter().map(|s| self.steps[*s].a));
            }
        }
        let mut pos = vec![0; self.cells.len()];
        let number = |rows: &[Vec<usize>], pos: &mut Vec<usize>| {
            rows.iter().for_each(|r| r.iter().enumerate().for_each(|(i, c)| pos[*c] = i));
        };
        number(&self.rows, &mut pos);
        let total =
            |g: &Grid, pos: &[usize]| (0..g.rows.len()).map(|r| g.crossed(pos, near, r)).sum::<usize>();
        let mut best = (total(self, &pos), self.rows.clone());
        let sweeps = (200_000 / (self.steps.len() + 1)).clamp(2, 24);
        for sweep in 0..sweeps {
            if !self.left.take(20 * self.steps.len()) {
                break;
            }
            let down = sweep % 2 == 0;
            let count = self.rows.len();
            for i in 1..count {
                let row = if down { i } else { count - 1 - i };
                let mut keyed: Vec<(f32, usize)> = Vec::new();
                for c in &self.rows[row] {
                    let steps = if down { &near.up[*c] } else { &near.down[*c] };
                    let mut at: Vec<f32> =
                        steps
                            .iter()
                            .map(|s| self.steps[*s])
                            .map(|s| {
                                if down { self.key(&pos, s.a, s.off.0) } else { self.key(&pos, s.b, s.off.1) }
                            })
                            .collect();
                    at.sort_by(f32::total_cmp);
                    let mid = match at.len() {
                        0 => pos[*c] as f32,
                        n if sweep % 4 < 2 => (at[(n - 1) / 2] + at[n / 2]) / 2.,
                        n => at.iter().sum::<f32>() / n as f32,
                    };
                    keyed.push((mid, *c));
                }
                keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
                self.rows[row] = keyed.into_iter().map(|(_, c)| c).collect();
                self.rows[row].iter().enumerate().for_each(|(i, c)| pos[*c] = i);
            }
            if self.steps.len() < 400 {
                self.swap(near, &mut pos);
            }
            let now = total(self, &pos);
            if now < best.0 {
                best = (now, self.rows.clone());
            }
            if best.0 == 0 {
                break;
            }
        }
        self.rows = best.1;
    }

    /// Neighbours change places where that takes a crossing away.
    fn swap(&mut self, near: &Near, pos: &mut [usize]) {
        for _ in 0..4 {
            let mut better = false;
            for row in 0..self.rows.len() {
                let around = |g: &Grid, pos: &[usize]| {
                    g.crossed(pos, near, row) + row.checked_sub(1).map_or(0, |r| g.crossed(pos, near, r))
                };
                let mut now = around(self, pos);
                for i in 1..self.rows[row].len() {
                    if !self.left.take(1) {
                        return;
                    }
                    let (a, b) = (self.rows[row][i - 1], self.rows[row][i]);
                    self.rows[row].swap(i - 1, i);
                    (pos[a], pos[b]) = (i, i - 1);
                    let then = around(self, pos);
                    if then < now {
                        (now, better) = (then, true);
                    } else {
                        self.rows[row].swap(i - 1, i);
                        (pos[a], pos[b]) = (i - 1, i);
                    }
                }
            }
            if !better {
                break;
            }
        }
    }

    /// A link's cells between its ends stand under each other, so it runs straight; `apart` gives each a place of
    /// its own.
    fn places(&self, apart: bool) -> (Vec<usize>, usize) {
        let mut var = vec![usize::MAX; self.cells.len()];
        let mut count = 0;
        let mut pos = vec![0; self.cells.len()];
        self.rows.iter().for_each(|r| r.iter().enumerate().for_each(|(i, c)| pos[*c] = i));
        let mut broken = vec![false; self.steps.len()];
        let inner = |c: usize| !matches!(self.cells[c].what, What::Item(_));
        let mut all: Vec<Vec<usize>> = vec![Vec::new(); self.rows.len()];
        for (i, s) in self.steps.iter().enumerate().filter(|(_, s)| inner(s.a) && inner(s.b)) {
            all[self.cells[s.a].row].push(i);
        }
        for runs in all {
            if !self.left.take(runs.len() * runs.len() / 2) {
                break;
            }
            for (n, i) in runs.iter().enumerate() {
                for j in &runs[n + 1..] {
                    let (a, b) = (self.steps[*i], self.steps[*j]);
                    let crosses = (pos[a.a] < pos[b.a]) != (pos[a.b] < pos[b.b]);
                    if crosses && !broken[*i] && !broken[*j] {
                        broken[*j] = true;
                    }
                }
            }
        }
        for chain in &self.chains {
            for (n, i) in chain.iter().enumerate() {
                let s = self.steps[*i];
                for c in [s.a, s.b] {
                    if var[c] != usize::MAX {
                        continue;
                    }
                    let joined = c == s.b && n > 0 && inner(s.a) && inner(c) && !broken[*i] && !apart;
                    var[c] = if joined { var[s.a] } else { count };
                    count += usize::from(!joined);
                }
            }
        }
        for v in var.iter_mut().filter(|v| **v == usize::MAX) {
            *v = count;
            count += 1;
        }
        (var, count)
    }

    fn apart(&self, a: usize, b: usize) -> f32 {
        let line = |c: usize| matches!(self.cells[c].what, What::Bend(_));
        let room = match (line(a), line(b)) {
            (false, false) => BESIDE,
            (true, true) => TRACK + 2.,
            _ => BY_LINE,
        };
        (self.cells[a].w + self.cells[b].w) / 2. + room
    }

    /// The middle of every cell across the flow.
    fn across(&self) -> Vec<f32> {
        for apart in [false, true] {
            let (var, count) = self.places(apart);
            let mut arcs = Vec::new();
            for row in &self.rows {
                for two in row.windows(2) {
                    let least = self.apart(two[0], two[1]).ceil() as i64;
                    arcs.push(Arc { from: var[two[0]], to: var[two[1]], least, weight: 0 });
                }
            }
            let mut n = count;
            for s in self.steps.iter().filter(|s| var[s.a] != var[s.b]) {
                let weight = if self.up[s.link] { 1 } else { 2 };
                let off = |o: Option<f32>| -(o.unwrap_or(0.).round() as i64);
                arcs.push(Arc { from: n, to: var[s.a], least: off(s.off.0), weight });
                arcs.push(Arc { from: n, to: var[s.b], least: off(s.off.1), weight });
                n += 1;
            }
            let Some(at) = solve(n, &arcs, self.left) else { continue };
            let mut x: Vec<f32> = var.iter().map(|v| at[*v] as f32).collect();
            self.centre(&mut x);
            return x;
        }
        let mut x = vec![0.; self.cells.len()];
        for row in &self.rows {
            for two in row.windows(2) {
                x[two[1]] = x[two[0]] + self.apart(two[0], two[1]);
            }
        }
        x
    }

    /// Between two places that serve a box's arrows as well as each other, the middle is the calm one.
    fn centre(&self, x: &mut [f32]) {
        let near = self.near();
        for _ in 0..6 {
            if !self.left.take(10 * self.steps.len()) {
                return;
            }
            for row in &self.rows {
                for (i, c) in row.iter().enumerate() {
                    if !matches!(self.cells[*c].what, What::Item(_)) {
                        continue;
                    }
                    let mut pulls: Vec<f32> = Vec::new();
                    for s in near.up[*c].iter().chain(&near.down[*c]).map(|s| self.steps[*s]) {
                        let (other, theirs, ours) = match s.a == *c {
                            true => (s.b, s.off.1, s.off.0),
                            false => (s.a, s.off.0, s.off.1),
                        };
                        let at = x[other] + theirs.unwrap_or(0.) - ours.unwrap_or(0.);
                        pulls.extend(std::iter::repeat_n(at, if self.up[s.link] { 1 } else { 2 }));
                    }
                    if pulls.is_empty() {
                        continue;
                    }
                    pulls.sort_by(f32::total_cmp);
                    let want = (pulls[(pulls.len() - 1) / 2] + pulls[pulls.len() / 2]) / 2.;
                    let low = i.checked_sub(1).map_or(f32::MIN, |j| x[row[j]] + self.apart(row[j], *c));
                    let high = row.get(i + 1).map_or(f32::MAX, |r| x[*r] - self.apart(*c, *r));
                    if low <= high {
                        x[*c] = want.clamp(low, high).round();
                    }
                }
            }
        }
    }

    /// Where each step leaves and enters, across the flow.
    fn ports(&self, x: &[f32]) -> Vec<(f32, f32)> {
        let mut ends: Vec<(f32, f32)> = self.steps.iter().map(|s| (x[s.a], x[s.b])).collect();
        let near = self.near();
        for (c, cell) in self.cells.iter().enumerate() {
            if !matches!(cell.what, What::Item(_)) {
                continue;
            }
            for below in [true, false] {
                let steps = if below { &near.down[c] } else { &near.up[c] };
                let mut side: Vec<(f32, Option<f32>, usize)> = steps
                    .iter()
                    .map(|i| {
                        let s = self.steps[*i];
                        let (mine, other, theirs) = match below {
                            true => (s.off.0, s.b, s.off.1),
                            false => (s.off.1, s.a, s.off.0),
                        };
                        (x[other] + theirs.unwrap_or(0.), mine.map(|o| x[c] + o), *i)
                    })
                    .collect();
                side.sort_by(|a, b| (a.1.unwrap_or(a.0)).total_cmp(&b.1.unwrap_or(b.0)));
                let half = (cell.side / 2. - 12.).max(0.);
                let edge = half * 0.5;
                let want: Vec<(f32, f32)> = side
                    .iter()
                    .map(|(to, fixed, _)| match fixed {
                        Some(at) => (*at, 1000.),
                        None if side.len() == 1 && (to - x[c]).abs() > half => (x[c], 1.),
                        None if (to - x[c]).abs() > half => (x[c] + edge * (to - x[c]).signum(), 1.),
                        None => (*to, 4.),
                    })
                    .collect();
                let room = PORT.min(2. * half / (side.len().max(2) - 1) as f32);
                let placed = spread(&want, room);
                for ((_, fixed, i), at) in side.iter().zip(placed) {
                    let at = if fixed.is_some() { at } else { at.clamp(x[c] - half, x[c] + half) };
                    if below { ends[*i].0 = at } else { ends[*i].1 = at }
                }
            }
        }
        // A step too short to see as one only looks like a mistake.
        for (i, s) in self.steps.iter().enumerate() {
            let (a, b) = ends[i];
            let free =
                |c: usize, off: Option<f32>| off.is_none() && matches!(self.cells[c].what, What::Item(_));
            if (a - b).abs() <= 8. {
                match (free(s.a, s.off.0), free(s.b, s.off.1)) {
                    (_, true) => ends[i].1 = a,
                    (true, false) => ends[i].0 = b,
                    _ => {}
                }
            }
        }
        ends
    }
}

/// The places nearest to those wanted, in their order and at least `room` apart.
fn spread(want: &[(f32, f32)], room: f32) -> Vec<f32> {
    let mut blocks: Vec<(f32, f32, usize)> = Vec::new();
    for (i, (at, weight)) in want.iter().enumerate() {
        blocks.push((at - i as f32 * room, *weight, 1));
        while let [.., a, b] = blocks[..] {
            if a.0 <= b.0 {
                break;
            }
            let weight = a.1 + b.1;
            blocks.truncate(blocks.len() - 2);
            blocks.push(((a.0 * a.1 + b.0 * b.1) / weight, weight, a.2 + b.2));
        }
    }
    let flat = blocks.iter().flat_map(|b| std::iter::repeat_n(b.0, b.2));
    flat.enumerate().map(|(i, at)| at + i as f32 * room).collect()
}

/// The track of each line that turns between two rows, nearest the upper row first, so that they cross the least.
fn tracks(runs: &[(f32, f32)], steps: &Steps) -> (Vec<usize>, usize) {
    let span = |i: usize| (runs[i].0.min(runs[i].1), runs[i].0.max(runs[i].1));
    let within = |x: f32, (a, b): (f32, f32)| x > a - 3. && x < b + 3.;
    // With `a` above, the upper end of `b` and the lower end of `a` may cross the other's run.
    let cost = |a: usize, b: usize| {
        usize::from(within(runs[b].0, span(a))) + usize::from(within(runs[a].1, span(b)))
    };
    let meets = |a: usize, b: usize| span(a).0 < span(b).1 + TRACK && span(b).0 < span(a).1 + TRACK;
    let n = runs.len();
    if !steps.take(5 * n * n) {
        return (vec![0; n], 0);
    }
    let mut above = vec![vec![false; n]; n];
    for a in 0..n {
        for b in (a + 1..n).filter(|b| meets(a, *b)) {
            let first = cost(a, b) <= cost(b, a);
            let (a, b) = if first { (a, b) } else { (b, a) };
            above[a][b] = true;
        }
    }
    let mut track = vec![0; n];
    let mut left: Vec<usize> = (0..n).collect();
    while !left.is_empty() && steps.take(left.len() * left.len()) {
        let waits = |v: usize| left.iter().filter(|u| above[**u][v]).count();
        let Some((i, v)) = left.iter().copied().enumerate().min_by_key(|(_, v)| waits(*v)) else { break };
        left.remove(i);
        for u in &left {
            if meets(v, *u) {
                track[*u] = track[*u].max(track[v] + 1);
            }
        }
    }
    (track.clone(), track.iter().max().map_or(0, |t| t + 1))
}

pub fn place(items: &[Item], links: &[Link], rank: &[i64], steps: &Steps) -> Placed {
    let mut g = grid(items, links, rank, steps);
    let near = g.near();
    g.order(&near);
    let x = g.across();
    let ends = g.ports(&x);
    let left = g.cells.iter().enumerate().map(|(i, c)| x[i] - c.w / 2.).fold(f32::MAX, f32::min);
    let right = g.cells.iter().enumerate().map(|(i, c)| x[i] + c.w / 2.).fold(f32::MIN, f32::max);

    let mut turns: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    // An arrow's point needs a straight end under the last turn.
    let mut lands = vec![false; g.rows.len()];
    for (i, s) in g.steps.iter().enumerate() {
        if (ends[i].0 - ends[i].1).abs() > 1. {
            turns.entry(g.cells[s.a].row).or_default().push(i);
            lands[g.cells[s.b].row] |= matches!(g.cells[s.b].what, What::Item(_));
        }
    }
    let mut y = Vec::with_capacity(g.rows.len());
    let mut turn_y: HashMap<usize, f32> = HashMap::new();
    let mut at = 0.;
    for (r, row) in g.rows.iter().enumerate() {
        let h = row.iter().map(|c| g.cells[*c].h).fold(0., f32::max);
        y.push(at + h / 2.);
        at += h;
        if r + 1 == g.rows.len() {
            break;
        }
        let here = turns.get(&r).map(Vec::as_slice).unwrap_or_default();
        let runs: Vec<(f32, f32)> = here.iter().map(|i| ends[*i]).collect();
        let (track, count) = tracks(&runs, steps);
        for (i, t) in here.iter().zip(&track) {
            turn_y.insert(*i, at + GAP / 2. + *t as f32 * TRACK);
        }
        at += GAP + count.saturating_sub(1) as f32 * TRACK + if lands[r + 1] { 6. } else { 0. };
    }
    let edge = |c: usize, below: bool| {
        let half = if matches!(g.cells[c].what, What::Item(_)) { g.cells[c].h / 2. } else { 0. };
        y[g.cells[c].row] + if below { half } else { -half }
    };
    let mut out = Placed { w: right - left, h: at, ..Placed::default() };
    out.items = (0..items.len()).map(|i| (x[i] - left, y[g.cells[i].row])).collect();
    out.labels = vec![None; links.len()];
    for (i, c) in g.cells.iter().enumerate() {
        if let What::Label(l) = c.what {
            out.labels[l] = Some((x[i] - left, y[c.row]));
        }
    }
    for (l, chain) in g.chains.iter().enumerate() {
        let mut points: Vec<(f32, f32)> = Vec::new();
        for i in chain {
            let (s, (a, b)) = (g.steps[*i], ends[*i]);
            points.push((a - left, edge(s.a, true)));
            if let Some(y) = turn_y.get(i) {
                points.push((a - left, *y));
                points.push((b - left, *y));
            }
            points.push((b - left, edge(s.b, false)));
        }
        if g.up[l] {
            points.reverse();
        }
        out.paths.push(straight(points));
    }
    out
}

/// Without the points a line goes straight through.
pub fn straight(points: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = Vec::with_capacity(points.len());
    for mut p in points {
        if let Some(last) = out.last()
            && (last.0 - p.0).abs() < 1.5
        {
            p.0 = last.0;
        }
        if let Some(last) = out.last()
            && (last.0 - p.0).abs() < 1.
            && (last.1 - p.1).abs() < 1.
        {
            continue;
        }
        if let [.., a, b] = out[..] {
            let upright = (a.0 - b.0).abs() < 1.5 && (b.0 - p.0).abs() < 1.5;
            let flat = (a.1 - b.1).abs() < 0.5 && (b.1 - p.1).abs() < 0.5;
            if upright || flat {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}
