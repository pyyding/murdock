//! What the remote has now: where its branches are, asked with one question, and forgetting those it no longer has.
//! `refs/remotes/origin/x` is only what was last seen there, and nothing but a prune ever takes one away.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Result, ensure};

use super::{Git, args, not_a_rev};

/// As long as git keeps where a branch was (`gc.reflogExpire`). The undo refs go by number, which could take a commit
/// that was put here today.
const KEPT_FOR: Duration = Duration::from_hours(24 * 90);

/// The remote's branches as last seen here, each at its commit.
pub type Seen = BTreeMap<String, String>;

/// An answer of the remote, with what moved there brought in.
#[derive(Debug)]
pub struct Heard {
    /// As last seen here before it was asked.
    pub seen: Seen,
    pub there: HashMap<String, String>,
    /// Why what moved there could not be brought in, as where a branch that is gone holds the folder of a new one.
    pub unfetched: Option<String>,
}

impl Git {
    pub fn seen_on(&self, remote: &str) -> Result<Seen> {
        let under = format!("refs/remotes/{remote}/");
        let words = ["for-each-ref", "--format=%(refname) %(objectname) %(symref)", &under];
        let told = self.exec_plain(&words, &[], None)?;
        // `HEAD` is a name for another of them, and has a third word.
        let plain =
            told.lines().filter_map(|l| l.trim_end().split_once(' ')).filter(|(_, at)| !at.contains(' '));
        Ok(plain
            .filter_map(|(name, at)| Some((name.strip_prefix(&under)?.to_string(), at.to_string())))
            .collect())
    }

    /// Asks the remote where its branches are, and fetches those of `wanted` that are not where they were last seen.
    /// With none moved that is one question and no fetch.
    pub fn hear(&self, remote: &str, wanted: &HashSet<String>) -> Result<Heard> {
        let seen = self.seen_on(remote)?;
        let there = self.all_remote_heads(remote)?;
        let moved: BTreeSet<&str> = wanted
            .iter()
            .filter(|b| there.get(*b).is_some_and(|at| seen.get(*b) != Some(at)))
            .map(String::as_str)
            .collect();
        let fetched = match moved.is_empty() {
            true => Ok(()),
            false => self.fetch_branches(remote, &moved.into_iter().collect::<Vec<_>>()),
        };
        let unfetched = fetched.err().map(|e| format!("{e:#}"));
        Ok(Heard { seen, there: self.and_where_it_pushes(remote, there)?, unfetched })
    }

    /// Every branch on the remote now, also where it pushes to another address than it fetches from.
    pub fn there_now(&self, remote: &str) -> Result<HashMap<String, String>> {
        self.and_where_it_pushes(remote, self.all_remote_heads(remote)?)
    }

    /// The branches `there`, where it fetches from, and those where it pushes to over them.
    pub(crate) fn and_where_it_pushes(
        &self,
        remote: &str,
        mut there: HashMap<String, String>,
    ) -> Result<HashMap<String, String>> {
        let to = self.pushes_to(remote)?;
        if to != remote {
            there.extend(self.all_remote_heads(&to)?);
        }
        Ok(there)
    }

    /// Forgets those of `seen` that are not `there`, which the remote was asked for after they were read. One that a
    /// branch here has the name of stays, as that is told by it what was sent, and so does one that moved since.
    /// Commits nothing else holds are kept under a ref of this app's own, for `KEPT_FOR`. Says which it forgot.
    pub fn forget_gone(
        &self,
        remote: &str,
        seen: &Seen,
        there: &HashMap<String, String>,
        trunk: &str,
    ) -> Result<Vec<String>> {
        ensure!(there.contains_key(trunk), "{remote} did not name {trunk}, so its answer is not trusted");
        if seen.keys().all(|b| there.contains_key(b)) || !self.names_match(remote)? {
            return Ok(Vec::new());
        }
        let words = ["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads", "refs/remotes"];
        let told = self.exec_plain(&words, &[], None)?;
        let now: HashMap<&str, &str> = told.lines().filter_map(|l| l.split_once(' ')).collect();
        let full = |b: &str| format!("refs/remotes/{remote}/{b}");
        let gone: Vec<(&String, &String)> = seen
            .iter()
            .filter(|(b, _)| !there.contains_key(*b) && !now.contains_key(format!("refs/heads/{b}").as_str()))
            .filter(|(b, at)| now.get(full(b).as_str()) == Some(&at.as_str()))
            .collect();
        if gone.is_empty() {
            return Ok(Vec::new());
        }
        let names: HashSet<String> = gone.iter().map(|(b, _)| full(b)).collect();
        let mut asked: String = gone.iter().map(|(_, at)| format!("{at}\n")).collect();
        for (_, at) in now.iter().filter(|(name, _)| !names.contains(**name)) {
            asked.push_str(&format!("^{at}\n"));
        }
        let alone = self.exec_plain(&["rev-list", "--stdin"], &[], Some(&asked))?;
        let mut alone: HashSet<&str> = alone.lines().collect();
        let mut writes = String::new();
        let kept = format!("{}{}/", crate::brand::GONE_REFS, crate::now());
        for (b, at) in &gone {
            // Two may be at one commit, and git takes one write to a ref at a time.
            if alone.remove(at.as_str()) {
                writes.push_str(&format!("update {kept}{at} {at}\n"));
            }
            writes.push_str(&format!("delete {} {at}\n", full(b)));
        }
        // Not a move of the operation this is part of: an undo of it could not bring the branch back there.
        self.exec_plain(&["update-ref", "-m", "gone from the remote", "--stdin"], &[], Some(&writes))?;
        Ok(gone.into_iter().map(|(b, _)| b.clone()).collect())
    }

    /// Lets go of the commits that [`forget_gone`](Self::forget_gone) kept longer ago than `KEPT_FOR`. One whose time
    /// cannot be read stays.
    pub fn let_go_of_old(&self) -> Result<usize> {
        let words = ["for-each-ref", "--format=%(refname) %(objectname)", crate::brand::GONE_REFS];
        let told = self.exec_plain(&words, &[], None)?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
        let old = |name: &str| {
            let (at, _) = name.strip_prefix(crate::brand::GONE_REFS)?.split_once('/')?;
            Some(now.checked_sub(Duration::from_secs(at.parse().ok()?))? > KEPT_FOR)
        };
        let old: Vec<&str> = told
            .lines()
            .filter(|l| l.split_once(' ').and_then(|(name, _)| old(name)) == Some(true))
            .collect();
        if !old.is_empty() {
            let writes: String = old.iter().map(|l| format!("delete {l}\n")).collect();
            self.exec_plain(&["update-ref", "--stdin"], &[], Some(&writes))?;
        }
        Ok(old.len())
    }

    /// Which branches of the remote a plain fetch brings here, as patterns, one it leaves out with `^` before it. A
    /// clone of one branch has that one alone, and no `origin/x` says nothing of any other.
    pub fn fetches(&self, remote: &str) -> Vec<String> {
        let key = format!("remote.{remote}.fetch");
        let told = self.run(&args!["config", "--get-all", not_a_rev(key)]).unwrap_or_default();
        let branch = |spec: &str| {
            if let Some(not) = spec.strip_prefix('^') {
                return Some(format!("^{}", not.strip_prefix("refs/heads/")?));
            }
            let (from, _) = spec.trim_start_matches('+').split_once(':')?;
            from.strip_prefix("refs/heads/").map(str::to_string)
        };
        told.lines().filter_map(branch).collect()
    }

    /// Whether every name under `refs/remotes/<remote>/` is that of a branch there: a fetch may be set up to put pull
    /// requests, or another remote's branches, there too.
    fn names_match(&self, remote: &str) -> Result<bool> {
        let told = self.run(&args!["config", "--get-regexp", not_a_rev(r"^remote\..*\.fetch$")]);
        let under = format!("refs/remotes/{remote}/");
        let own = format!("remote.{remote}.fetch");
        Ok(told.unwrap_or_default().lines().filter_map(|l| l.split_once(' ')).all(|(key, spec)| {
            let Some((from, to)) = spec.trim_start_matches('+').split_once(':') else { return true };
            let Some(name) = to.strip_prefix(&under) else {
                return !under.starts_with(to.trim_end_matches('*'));
            };
            key.eq_ignore_ascii_case(&own) && from.strip_prefix("refs/heads/") == Some(name)
        }))
    }
}
