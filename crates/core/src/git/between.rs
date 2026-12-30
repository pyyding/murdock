//! How far many refs are ahead of a few commits, and which of them have those: one listing of the commits that lie
//! between, counted here. `for-each-ref` says it with `%(ahead-behind)`, which many a Mac's git does not know and which
//! reads the whole history where git keeps no commit graph: that is asked only past what is read here.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

use anyhow::{Context, Result, anyhow, bail, ensure};

use super::{Git, Holds, args, is_full_id, not_a_rev, on_origin};

/// Commits: 8 MB of git's words, and half a second of its time.
pub(super) const READ_AT_MOST: usize = 100_000;

/// A ref that takes more than one in this many of those is left out where the others may fit without it.
const SHARE: usize = 100;

/// Whatever is read, one with this few is not left out.
const FEW: usize = 3;

/// Refs that did not fit are each asked about apart, while they are no more than this.
const ALONE_AT_MOST: usize = 4;

/// A ref by its whole name, at its commit.
type At = (String, String);

/// What of a ref is asked, against one commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Want {
    /// By how many commits it is ahead, where it has the commit.
    Over,
    /// Whether the commit has all of it: 0 where it does.
    Inside,
}

/// What came of reading all that was asked in one go.
enum Fits {
    All(Between),
    /// Not with these, which are far from the others.
    Without(HashSet<String>),
}

#[derive(Debug, Default)]
pub(super) struct Listing {
    pub(super) at: HashMap<String, usize>,
    parents: Vec<Vec<usize>>,
    /// The place of the commit under all that were asked, of which nothing beneath is listed.
    floor: Option<usize>,
}

impl Listing {
    pub(super) fn read(listed: &str, floor: Option<&str>) -> Self {
        let lines = || listed.lines().map(|l| l.split(' '));
        let mut at: HashMap<String, usize> =
            lines().enumerate().filter_map(|(ix, mut l)| Some((l.next()?.to_string(), ix))).collect();
        let next = at.len();
        let floor = floor.map(|f| *at.entry(f.to_string()).or_insert(next));
        let up = |l: std::str::Split<'_, char>| l.skip(1).filter_map(|p| at.get(p).copied()).collect();
        let mut parents: Vec<Vec<usize>> = lines().map(up).collect();
        parents.resize_with(at.len(), Vec::new);
        Self { at, parents, floor }
    }

    /// Which of the listed commits any of `from` has. One not listed is under the floor, and has none of them.
    fn reached<'a>(&self, from: impl IntoIterator<Item = &'a str>) -> Vec<bool> {
        self.reached_from(from.into_iter().filter_map(|id| self.at.get(id).copied()).collect())
    }

    pub(super) fn reached_from(&self, mut todo: Vec<usize>) -> Vec<bool> {
        let mut seen = vec![false; self.parents.len()];
        while let Some(c) = todo.pop() {
            if !std::mem::replace(&mut seen[c], true) {
                todo.extend(self.parents[c].iter().filter(|p| !seen[**p]));
            }
        }
        seen
    }
}

fn many(seen: &[bool]) -> usize {
    seen.iter().filter(|s| **s).count()
}

pub(super) struct Between {
    refs: Vec<At>,
    /// What was asked about.
    asked: Vec<String>,
    listing: Listing,
    /// Of the commits of refs that did not fit.
    beyond: HashMap<String, Beyond>,
}

struct Beyond {
    /// Which of the listed commits it has.
    has: Vec<bool>,
    /// How many it has over the floor.
    over: usize,
}

impl Git {
    /// The refs under `globs` between them and `asked`, for all of it at once: which of `asked`, by their places, and
    /// what was read of them, or an error where more lies there than is read. One far from the rest is read apart.
    /// Of a ref that did not fit, `counted` says that nobody will ask what it has.
    pub(super) fn between(
        &self,
        asked: &[&str],
        globs: &[&str],
        counted: bool,
    ) -> Result<Vec<(Vec<usize>, Result<Between>)>> {
        ensure!(!self.unread.load(Ordering::Relaxed), "more lies between the refs than is read");
        // What is an ID already takes no question, and one that is not here is refused below.
        let id = |a: &&str| if is_full_id(a) { Ok(a.to_string()) } else { self.rev_parse(a) };
        let asked: Vec<String> = asked.iter().map(id).collect::<Result<_>>()?;
        let refs = self.refs_under(globs)?;
        let mut groups = vec![(0..asked.len()).collect::<Vec<_>>()];
        let mut out = Vec::new();
        while let Some(places) = groups.pop() {
            let these: Vec<&String> = places.iter().map(|ix| &asked[*ix]).collect();
            match self.between_all(&these, &refs, counted) {
                Ok(Fits::All(read)) => out.push((places, Ok(read))),
                Ok(Fits::Without(_)) if out.len() + groups.len() >= ALONE_AT_MOST => {
                    out.push((places, Err(anyhow!("they are far from each other"))));
                }
                Ok(Fits::Without(others)) => {
                    let (far, near) = places.into_iter().partition(|ix| others.contains(&asked[*ix]));
                    groups.extend([far, near]);
                }
                Err(e) => out.push((places, Err(e))),
            }
        }
        Ok(out)
    }

    fn between_all(&self, asked: &[&String], refs: &[At], counted: bool) -> Result<Fits> {
        let floor = self.under_all(asked)?;
        let mut tips: Vec<&str> =
            refs.iter().map(|(_, at)| at).chain(asked.iter().copied()).map(String::as_str).collect();
        tips.sort_unstable();
        tips.dedup();
        let read = |listing, beyond| {
            let asked = asked.iter().map(|a| a.to_string()).collect();
            Ok(Fits::All(Between { refs: refs.to_vec(), asked, listing, beyond }))
        };
        let (listing, whole) = self.list(&tips, floor.as_deref(), None)?;
        if whole {
            return read(listing, HashMap::new());
        }
        if floor.is_none() {
            // Where one begins at a commit of its own, nothing is under all of them.
            let first = listing.reached([asked[0].as_str()]);
            let apart = |a: &&&String| {
                let here = listing.reached([a.as_str()]);
                !here.iter().zip(&first).any(|(a, b)| *a && *b)
            };
            let others = asked.iter().filter(|a| **a != asked[0]);
            let apart: HashSet<String> = others.filter(apart).map(|a| a.to_string()).collect();
            if !apart.is_empty() {
                return Ok(Fits::Without(apart));
            }
        }
        let (large, small): (Vec<&str>, Vec<&str>) =
            tips.iter().partition(|tip| many(&listing.reached([**tip])) > (self.reads / SHARE).max(FEW));
        drop(listing);
        let far = asked.iter().filter(|a| large.contains(&a.as_str())).count();
        if (1..asked.len()).contains(&far) {
            return Ok(Fits::Without(large.into_iter().map(str::to_string).collect()));
        }
        ensure!(far == 0 && large.len() <= ALONE_AT_MOST, "{} refs are too far ahead", large.len());
        let (listing, whole) = self.list(&small, floor.as_deref(), None)?;
        ensure!(whole, "more lies between the refs than is read");
        let mut beyond = HashMap::new();
        for at in large {
            let mut has = vec![false; listing.parents.len()];
            if !counted {
                let (lacks, _) = self.list(&small, floor.as_deref(), Some(at))?;
                listing.at.iter().for_each(|(id, ix)| has[*ix] = !lacks.at.contains_key(id));
                // It stands in both listings, whoever has it.
                if let (Some(id), Some(ix)) = (&floor, listing.floor) {
                    has[ix] = self.has_ancestor(id, at).context("git did not say what a ref has")?;
                }
            }
            let over = match &floor {
                Some(floor) => self.range(floor, at)?,
                None => self.rev(at)?,
            };
            let over = self.run(&args!["rev-list", "--count", over])?.trim().parse()?;
            beyond.insert(at.to_string(), Beyond { has, over });
        }
        read(listing, beyond)
    }

    /// Each ref under `globs` with its commit, by name.
    fn refs_under(&self, globs: &[&str]) -> Result<Vec<At>> {
        const READ: [&str; 2] = ["refs/heads", "refs/remotes/origin"];
        if globs.iter().all(|g| READ.contains(g))
            && let Some(known) = self.snapshot().filter(|s| s.all_commits)
        {
            let under = |name: &str| {
                globs.iter().any(|g| name.strip_prefix(g).is_some_and(|rest| rest.starts_with('/')))
            };
            let ids = known.ids.iter().filter(|(name, _)| under(name));
            let mut refs: Vec<At> = ids.map(|(name, at)| (name.clone(), at.clone())).collect();
            refs.sort_unstable();
            return Ok(refs);
        }
        // A fetch may be set up to put tags among them. What is at no commit, such a tag or not, has none to count.
        let peeled =
            "--format=%(objecttype) %(objectname) %(refname)%0a%(*objecttype) %(*objectname) %(refname)";
        let mut words = args!["for-each-ref", peeled].to_vec();
        words.extend(globs.iter().map(|g| not_a_rev(*g)));
        let at = |line: &str| {
            let (at, name) = line.strip_prefix("commit ")?.split_once(' ')?;
            Some((name.to_string(), at.to_string()))
        };
        Ok(self.run(&words)?.lines().filter_map(at).collect())
    }

    /// One commit that all of `asked` have. None where they begin at different ones.
    fn under_all(&self, asked: &[&String]) -> Result<Option<String>> {
        if let [first, rest @ ..] = asked
            && rest.iter().all(|a| a == first)
        {
            return Ok(Some(first.to_string()));
        }
        let mut words = args!["merge-base", "--octopus"].to_vec();
        words.extend(asked.iter().map(|a| not_a_rev(a.as_str())));
        let out = self.output(&words)?;
        match out.status.code() {
            Some(0) => Ok(Some(String::from_utf8_lossy(&out.stdout).trim().to_string())),
            Some(1) => Ok(None),
            _ => bail!("git merge-base failed: {}", String::from_utf8_lossy(&out.stderr).trim()),
        }
    }

    /// The commits of `tips` that neither `floor` nor `without` has, and whether that is all of them.
    fn list(&self, tips: &[&str], floor: Option<&str>, without: Option<&str>) -> Result<(Listing, bool)> {
        let most = format!("--max-count={}", self.reads + 1);
        let words = args!["rev-list", "--parents", not_a_rev(most), "--stdin"];
        let mut asked: String = tips.iter().map(|t| format!("{t}\n")).collect();
        asked.extend(floor.iter().chain(&without).map(|f| format!("^{f}\n")));
        let listed = self.run_with_stdin(&words, &asked)?;
        let whole = listed.lines().count() <= self.reads;
        Ok((Listing::read(&listed, floor), whole))
    }

    /// By how many commits each ref under `glob` is ahead of `rev`.
    pub(super) fn ahead_by_listing(&self, rev: &str, glob: &str) -> Result<HashMap<String, usize>> {
        let (_, read) = self.between(&[rev], &[glob], true)?.remove(0);
        let read = read?;
        let mut known: HashMap<&str, usize> = HashMap::new();
        for (_, at) in &read.refs {
            if !known.contains_key(at.as_str()) {
                let ahead = read.beyond.get(at).map_or_else(
                    || {
                        let has = read.listing.reached([at.as_str()]);
                        many(&has) - read.listing.floor.is_some_and(|b| has[b]) as usize
                    },
                    |beyond| beyond.over,
                );
                known.insert(at, ahead);
            }
        }
        Ok(read.refs.iter().map(|(name, at)| (name.clone(), known[at.as_str()])).collect())
    }

    /// What each of `branches` holds, `read` being asked about their tips and every branch here and on a remote.
    pub(super) fn holds_between(&self, read: &Between, branches: &[&str]) -> Vec<Result<Holds>> {
        let above = read.each(Want::Over);
        self.holds_above(branches, &read.asked, above, |branch, tip, above| {
            match read.own(branch, tip, above) {
                Some(own) => Ok(Holds { own, landed: self.landed_under(branch, tip, above) }),
                None => self.holds_under(branch, tip, above),
            }
        })
    }
}

impl Between {
    /// For each of what was asked the refs that are as wanted, each with its count.
    pub(super) fn each(&self, want: Want) -> Vec<Vec<(String, usize)>> {
        let list = &self.listing;
        let places: Vec<Option<usize>> = self.asked.iter().map(|a| list.at.get(a).copied()).collect();
        let has = self.asked.iter().map(|a| list.reached([a.as_str()]));
        let mut out = vec![Vec::new(); self.asked.len()];
        let mut known: HashMap<&str, Vec<Option<usize>>> = HashMap::new();
        let mut each = |count: &dyn Fn(&str) -> Vec<Option<usize>>| {
            for (name, at) in &self.refs {
                for (to, n) in out.iter_mut().zip(known.entry(at).or_insert_with(|| count(at))) {
                    to.extend(n.map(|n| (name.clone(), n)));
                }
            }
        };
        match want {
            Want::Over => {
                // One that has another has all of it, so what it has more is the rest.
                let size: Vec<usize> = has.map(|has| many(&has)).collect();
                each(&|at| {
                    let near;
                    let (has, all) = match self.beyond.get(at) {
                        Some(far) => (&far.has, far.over + list.floor.is_some_and(|f| far.has[f]) as usize),
                        None => {
                            near = list.reached([at]);
                            (&near, many(&near))
                        }
                    };
                    let over = |(place, size): (&Option<usize>, &usize)| {
                        place.is_some_and(|place| has[place]).then(|| all.saturating_sub(*size))
                    };
                    places.iter().zip(&size).map(over).collect()
                });
            }
            Want::Inside => {
                let has: Vec<Vec<bool>> = has.collect();
                // One not listed is under them all, or was left out for what it has besides.
                each(&|at| {
                    let place = list.at.get(at);
                    let left_out = place.is_none() && self.beyond.contains_key(at);
                    let inside = |has: &Vec<bool>| !left_out && place.is_none_or(|place| has[*place]);
                    has.iter().map(|has| inside(has).then_some(0)).collect()
                });
            }
        }
        out
    }

    /// How many commits of `tip` no ref has but `branch`, on origin too, and those `above` it. None where that goes
    /// deeper than what was listed.
    fn own(&self, branch: &str, tip: &str, above: &str) -> Option<usize> {
        let (here, there) = (format!("refs/heads/{branch}"), on_origin(branch));
        let above: HashSet<&str> = above.lines().collect();
        let others = self
            .refs
            .iter()
            .filter(|(name, _)| *name != here && *name != there && !above.contains(name.as_str()));
        let others: HashSet<&str> = others.map(|(_, at)| at.as_str()).collect();
        let mut theirs = self.listing.reached(others.iter().copied());
        for far in others.iter().filter_map(|at| self.beyond.get(*at)) {
            theirs.iter_mut().zip(&far.has).for_each(|(theirs, has)| *theirs |= has);
        }
        if self.listing.floor.is_some_and(|f| !theirs[f]) {
            return None;
        }
        let mine = self.listing.reached([tip]);
        Some(mine.iter().zip(&theirs).filter(|(mine, theirs)| **mine && !**theirs).count())
    }
}
