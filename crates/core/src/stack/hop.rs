use anyhow::{Result, bail};

use super::state::BranchInfo;
use super::store::{Hop, Store};
use crate::git::Git;
use crate::git::journal::Recording;

pub fn tops(infos: &[BranchInfo], branch: &str) -> Vec<String> {
    let mut leaves: Vec<(usize, String)> = Vec::new();
    let mut frontier = vec![(0usize, branch.to_string())];
    while let Some((depth, b)) = frontier.pop() {
        let children: Vec<&BranchInfo> =
            infos.iter().filter(|i| i.parent.as_deref() == Some(b.as_str()) && i.branch != b).collect();
        if children.is_empty() {
            leaves.push((depth, b));
        } else if depth < infos.len() {
            frontier.extend(children.iter().map(|c| (depth + 1, c.branch.clone())));
        }
    }
    leaves.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    leaves.dedup_by(|a, b| a.1 == b.1);
    leaves.into_iter().map(|(_, b)| b).collect()
}

pub fn hop(git: &Recording, to: &str) -> Result<String> {
    let current = git.current_branch()?;
    if current == to {
        return Ok(format!("already on {to}"));
    }
    refuse_dirty(git, &current)?;
    let mut store = Store::load(git)?;
    let from = store.hop.as_ref().map(|h| h.from.clone()).unwrap_or(current);
    git.checkout(to)?;
    store.hop = Some(Hop { from: from.clone(), to: to.to_string() });
    store.save(git, &format!("hop to {to} from {from}"))?;
    Ok(format!("checked out {to}; back to {from} when you are done"))
}

pub fn hop_back(git: &Recording) -> Result<String> {
    let mut store = Store::load(git)?;
    let Some(hop) = store.hop.clone() else { bail!("no hop to go back from") };
    let current = git.current_branch()?;
    if current != hop.from {
        refuse_dirty(git, &current)?;
        git.checkout(&hop.from)?;
    }
    store.hop = None;
    store.save(git, &format!("back to {} from {}", hop.from, hop.to))?;
    Ok(format!("back on {}", hop.from))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Up,
    Down,
    Top,
    Bottom,
}

pub fn toward(store: &Store, branch: &str, step: Step, named: Option<&str>) -> Result<String> {
    let mut at = branch.to_string();
    let mut seen = vec![at.clone()];
    loop {
        let next = match step {
            Step::Down | Step::Bottom => match store.get(&at) {
                Some(t) if step == Step::Down || store.is_tracked(&t.parent) => t.parent.clone(),
                Some(_) => return Ok(at),
                None => bail!("{at} is not tracked, so nothing is under it"),
            },
            Step::Up | Step::Top => {
                let kids = store.children(&at);
                match (kids.as_slice(), named) {
                    (_, Some(n)) if kids.iter().any(|k| k == n) => n.to_string(),
                    (_, Some(n)) if step == Step::Up => bail!("{n} does not sit on {at}"),
                    ([], _) if step == Step::Top && at != branch => return Ok(at),
                    ([], _) => bail!("nothing sits on {at}"),
                    ([one], _) => one.clone(),
                    (many, _) => bail!("{at} forks into {}; name one", many.join(", ")),
                }
            }
        };
        if matches!(step, Step::Up | Step::Down) {
            return Ok(next);
        }
        if seen.contains(&next) {
            bail!("the branches on {next} sit on each other");
        }
        seen.push(next.clone());
        at = next;
    }
}

pub fn go(git: &Recording, to: &str) -> Result<()> {
    refuse_dirty(git, &git.current_branch()?)?;
    if let Some(path) = git.holder_of(to)? {
        bail!("{to} is checked out at {}; work on it there", path.display());
    }
    git.checkout(to)
}

pub fn create(git: &Recording, name: &str, message: Option<&str>) -> Result<String> {
    let parent = git.current_branch()?;
    if git.branch_exists(name) {
        bail!("{name} already exists");
    }
    if message.is_some() && git.staged_files()? == 0 {
        bail!("nothing is staged to commit; `git add` first, or leave the message out");
    }
    git.checkout_new(name)?;
    super::track(git, name, &parent)?;
    if let Some(m) = message {
        git.commit(m)?;
    }
    Ok(parent)
}

fn refuse_dirty(git: &Git, branch: &str) -> Result<()> {
    super::guard_unfinished(git)?;
    let work = git.work_here()?;
    let dirty = work.files;
    if dirty > 0 {
        bail!("{dirty} uncommitted file{} on {branch}; commit or stash first", crate::text::plural(dirty));
    }
    work.refuses().map_or(Ok(()), |why| Err(anyhow::anyhow!(why)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(of: &[(&str, &str)]) -> Store {
        let mut s = Store::default();
        for (b, p) in of {
            let t: crate::stack::Tracked =
                serde_json::from_value(serde_json::json!({ "parent": p, "base": "0" })).unwrap();
            s.branches.insert(b.to_string(), t);
        }
        s
    }

    #[test]
    fn steps_through_a_stack() {
        let s = store(&[("a", "main"), ("b", "a"), ("c", "b"), ("d", "b")]);
        let go = |from: &str, step, named| toward(&s, from, step, named).map_err(|e| e.to_string());
        assert_eq!(go("a", Step::Up, None).unwrap(), "b");
        assert_eq!(go("main", Step::Up, None).unwrap(), "a");
        assert_eq!(go("a", Step::Down, None).unwrap(), "main");
        assert_eq!(go("c", Step::Bottom, None).unwrap(), "a");
        assert_eq!(go("a", Step::Bottom, None).unwrap(), "a");
        assert_eq!(go("b", Step::Up, None).unwrap_err(), "b forks into c, d; name one");
        assert_eq!(go("a", Step::Top, Some("d")).unwrap(), "d");
        assert_eq!(go("b", Step::Up, Some("a")).unwrap_err(), "a does not sit on b");
        assert_eq!(go("c", Step::Top, None).unwrap_err(), "nothing sits on c");
        assert!(go("main", Step::Down, None).is_err());
        let round = store(&[("a", "b"), ("b", "a")]);
        assert!(toward(&round, "a", Step::Top, None).is_err());
        assert!(toward(&round, "a", Step::Bottom, None).is_err());
    }
}
