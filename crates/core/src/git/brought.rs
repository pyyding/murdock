//! Which commits a push from here brought to origin first.

use std::collections::{BTreeSet, HashMap, HashSet};

use anyhow::Result;

use super::{Git, args, layout, not_a_rev, on_origin};

/// Where origin had a branch, and whether a push from here took it there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stood {
    pub at: String,
    pub pushed: bool,
}

const BY_PUSH: &str = "update by push";

impl Git {
    /// Every place origin had `branch` at, as far as git's own record of it goes, oldest first.
    pub(crate) fn stood_there(&self, branch: &str) -> Vec<Stood> {
        let there = on_origin(branch);
        let log = args!["reflog", "show", "--format=%H %gs", not_a_rev(&there), "--"];
        let log = self.standing_text(&log, "").unwrap_or_default();
        let mut all: Vec<Stood> = log
            .lines()
            .filter_map(|l| l.split_once(' ').or(Some((l, ""))))
            .map(|(at, said)| Stood { at: at.to_string(), pushed: said.starts_with(BY_PUSH) })
            .collect();
        // A clone notes nothing of where it found it. The first push from it does.
        if all.last().is_some_and(|first| first.pushed) {
            let before = format!("{there}@{{{}}}", all.len());
            let before =
                self.standing_text(&args!["rev-parse", "--verify", "--quiet", not_a_rev(before)], "");
            all.extend(before.ok().map(|at| Stood { at: at.trim_end().to_string(), pushed: false }));
        }
        all.reverse();
        all
    }

    /// Whether what is written down of where origin had `branch` goes back, without a gap, to a push from here or to one
    /// of `known`. Where it does not, nobody can say what was there before it.
    pub(crate) fn record_reaches(&self, branch: &str, known: &[&str]) -> bool {
        let Some(tip) = self.remote_tip("origin", branch) else { return false };
        let log = layout::reflog(&self.common_dir, &on_origin(branch)).unwrap_or_default();
        let (mut at, mut stood) = (tip.as_str(), vec![tip.as_str()]);
        for line in log.lines().rev() {
            let (ids, said) = line.split_once('\t').unwrap_or((line, ""));
            let mut ids = ids.split(' ');
            let (Some(old), Some(new)) = (ids.next(), ids.next()) else { break };
            if new != at {
                break;
            }
            if said.starts_with(BY_PUSH) {
                return true;
            }
            stood.push(old);
            at = old;
        }
        let made = self.made_from_origin(branch);
        known.iter().copied().chain(made.as_deref()).any(|at| stood.contains(&at))
    }

    /// The commit origin has `branch` at, as known here, and when it came to be: seconds since 1970.
    pub(crate) fn origin_came_to(&self, branch: &str) -> Option<(u64, String)> {
        let there = on_origin(branch);
        let log = args!["reflog", "show", "-1", "--date=unix", "--format=%H %gd", not_a_rev(&there), "--"];
        let log = self.run(&log).ok()?;
        let (at, when) = log.trim().split_once(' ')?;
        let (_, when) = when.trim_end_matches('}').rsplit_once("@{")?;
        (at == self.rev_parse(&there).ok()?).then_some((when.parse().ok()?, at.to_string()))
    }

    /// The commits of `over` that `here` lacks and that no push from here brought to origin first, newest first. Each
    /// of `told` is one account of where origin was, oldest first, and one that says a push from here did is enough.
    pub(crate) fn brought_by_others(
        &self,
        over: &str,
        here: &str,
        told: &[Vec<Stood>],
    ) -> Result<Vec<String>> {
        let ends = told.iter().flatten().map(|s| s.at.as_str()).chain([over]);
        // In one order, so that the same question is the same words.
        let ends: BTreeSet<&str> = ends.collect();
        let asked: String = ends.iter().map(|at| format!("{at}\n")).chain([format!("^{here}\n")]).collect();
        let walk = self.standing_text(&args!["rev-list", "--topo-order", "--parents", "--stdin"], &asked);
        // One that is not here is left out, which is true only until it comes.
        let but_missing = args!["rev-list", "--topo-order", "--parents", "--ignore-missing", "--stdin"];
        let walk = walk.or_else(|_| self.exec(&but_missing, &[], Some(&asked)))?;
        let lines = walk.lines().filter_map(|l| {
            let mut ids = l.split(' ');
            Some((ids.next()?, ids.collect::<Vec<_>>()))
        });
        let lines: Vec<(&str, Vec<&str>)> = lines.collect();
        let parents: HashMap<&str, &[&str]> = lines.iter().map(|(id, up)| (*id, &up[..])).collect();
        let mut mine = HashSet::new();
        for account in told {
            let mut seen = HashSet::new();
            for s in account {
                let new = reached(&parents, &s.at, &mut seen);
                mine.extend(new.into_iter().filter(|_| s.pushed));
            }
        }
        let of_it: HashSet<&str> = reached(&parents, over, &mut HashSet::new()).into_iter().collect();
        let left = lines.iter().map(|(id, _)| *id).filter(|id| of_it.contains(id) && !mine.contains(id));
        Ok(left.map(str::to_string).collect())
    }
}

/// What `from` has that is not `seen` yet, which it is then.
fn reached<'a>(
    parents: &HashMap<&'a str, &[&'a str]>,
    from: &str,
    seen: &mut HashSet<&'a str>,
) -> Vec<&'a str> {
    let mut next: Vec<&'a str> = parents.get_key_value(from).map(|(id, _)| *id).into_iter().collect();
    let mut new = Vec::new();
    while let Some(id) = next.pop() {
        if let Some(up) = parents.get(id)
            && seen.insert(id)
        {
            new.push(id);
            next.extend(up.iter());
        }
    }
    new
}
