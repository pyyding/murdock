//! What a clean-up shows before it is pressed: which branches of this computer may go, why, and where their work stays.
//! The window and the command line say the same from here (`docs/stacking-model.md` 26). Whether a branch may go is not
//! decided here but in `alone`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use anyhow::Result;

use super::plan::{self, Plan, title};
use super::{Residue, Store, alone, bases, pr_of, said};
use crate::forge::{Forge, PrState};
use crate::git::Git;
use crate::text::{and, plural};

/// Why a branch may go, in the order they are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Why {
    Merged,
    /// No pull request of it merged, and trunk has it.
    OnTrunk,
    Declined,
    /// Neither: somebody deleted it on origin, say.
    Elsewhere,
    /// Any of these, and its folder goes too: that is the person's, or their tool's.
    InWorktree,
}

impl Why {
    pub const ALL: [Why; 5] = [Why::Merged, Why::OnTrunk, Why::Declined, Why::Elsewhere, Why::InWorktree];

    pub fn title(self, trunk: &str) -> String {
        match self {
            Why::Merged => "Merged".into(),
            Why::OnTrunk => format!("On {trunk}, without a merged pull request"),
            Why::Declined => "Declined, and the commits are kept".into(),
            Why::Elsewhere => "The commits are on another branch".into(),
            Why::InWorktree => "Open in a worktree".into(),
        }
    }

    /// Only what plainly merged goes unless somebody picks it.
    pub fn picked(self) -> bool {
        self == Why::Merged
    }
}

/// A branch that may go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Goes {
    pub branch: String,
    pub tip: String,
    pub why: Why,
    pub pr: Option<u64>,
    pub pr_title: Option<String>,
    /// The branch that has its work, where one can be named.
    pub kept_in: Option<String>,
    /// Of its last commit: as git writes it, and in seconds since 1970.
    pub date: String,
    pub committed: i64,
    pub worktree: Option<PathBuf>,
    /// What git ignores in that worktree, which goes for good.
    pub ignored: Option<String>,
    /// It is checked out here, and trunk is once it goes.
    pub here: bool,
    /// The branches on it that have its commits alone from then on.
    pub along: Vec<String>,
    /// The open pull requests that go to it.
    pub into_it: Vec<u64>,
    /// What it sits on, which gets what sits on it.
    pub under: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Hold {
    OnlyCopy,
    Uncommitted,
    Theirs,
    Base,
    Kept,
    InUse,
    Unheard,
}

impl Hold {
    fn says(self, n: usize) -> String {
        let one = n == 1;
        let what = match self {
            Hold::OnlyCopy if one => "may have the only copy of its work",
            Hold::OnlyCopy => "may have the only copy of their work",
            Hold::Uncommitted if one => "has changes that are not committed",
            Hold::Uncommitted => "have changes that are not committed",
            Hold::Theirs if one => "has somebody else's pull request going to it",
            Hold::Theirs => "have somebody else's pull request going to them",
            Hold::Base if one => "has others that build on it",
            Hold::Base => "have others that build on them",
            Hold::Kept if one => "was kept by you",
            Hold::Kept => "were kept by you",
            Hold::InUse if one => "is in use",
            Hold::InUse => "are in use",
            Hold::Unheard => "could not be checked, as origin did not answer",
        };
        format!("{n} {what}")
    }
}

/// A finished branch that stays, with the whole sentence that says why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stay {
    pub branch: String,
    pub hold: Hold,
    pub says: String,
}

impl Residue<'_> {
    /// Those that stay for a teammate's sake, for a survey.
    pub fn theirs(&self) -> Vec<Stay> {
        let of = |(b, pr): &(String, &crate::forge::PullRequest)| Stay {
            branch: b.clone(),
            hold: Hold::Theirs,
            says: format!("{b} is kept: {}'s #{} still goes there", pr.author, pr.id),
        };
        self.kept.iter().map(of).collect()
    }
}

/// What somebody saw before they pressed: a branch goes only at the commit it had, and only where they read what
/// becomes of each pull request that goes to it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shown {
    pub tips: BTreeMap<String, String>,
    pub prs: BTreeSet<u64>,
    /// The worktrees that go, by the branch each has open.
    pub trees: BTreeMap<String, PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Survey {
    pub trunk: String,
    /// By why they may go, and in that the newest first.
    pub goes: Vec<Goes>,
    pub stays: Vec<Stay>,
    /// Of what they sit on, what origin has not.
    off_origin: BTreeSet<String>,
}

/// `branches`: what may be finished. `stays`: what is known to stay without a look.
pub fn survey(git: &Git, forge: &dyn Forge, branches: &[String], stays: Vec<Stay>) -> Result<Survey> {
    let (store, trunk, refs) = (Store::load(git)?, git.trunk()?, git.refs()?);
    let keep = bases::Keep::of(git, forge)?;
    let cleans = alone::placed(git, forge, branches)?;
    let names: Vec<&str> = branches.iter().map(String::as_str).collect();
    let prs = forge.prs_for_branches(&names)?;
    let worktrees = git.linked_worktrees()?;
    let out = git.branch_here().ok();
    let anywhere = git.worktrees()?;
    let mut all = Survey { trunk: trunk.clone(), goes: Vec::new(), stays, off_origin: BTreeSet::new() };
    for b in branches {
        let mut stay = |hold, says: String| all.stays.push(Stay { branch: b.clone(), hold, says });
        if let Some(why) = keep.told(b) {
            let hold = if why == bases::Stays::Kept { Hold::Kept } else { Hold::Base };
            stay(hold, why.says(b));
            continue;
        }
        if let Some(why) = cleans.kept.get(b) {
            stay(if cleans.unheard { Hold::Unheard } else { Hold::OnlyCopy }, why.typed());
            continue;
        }
        let Some(tip) = refs.heads.get(b) else { continue };
        let waits =
            super::refuse_while_it_waits(git, &store, b).and_then(|_| super::refuse_while_kept(git, b));
        if let Err(why) = waits {
            stay(Hold::InUse, format!("{b} is kept: {why:#}"));
            continue;
        }
        let here = out.as_deref() == Some(b.as_str());
        if here && let Some(why) = stuck_on(git, b, &trunk)? {
            stay(Hold::InUse, format!("{b} is kept: it is checked out here, and {why}"));
            continue;
        }
        let worktree = worktrees.get(b).cloned();
        let main =
            anywhere.iter().find(|(_, of)| of.as_ref() == Some(b)).filter(|_| !here && worktree.is_none());
        if let Some((path, _)) = main {
            stay(Hold::InUse, format!("{b} is kept: it is checked out at {}", path.display()));
            continue;
        }
        if let Some(path) = &worktree
            && let Some(why) = Git::uncommitted_in(path)?
        {
            stay(Hold::Uncommitted, format!("{b} is kept: {why}"));
            continue;
        }
        let pr = prs.get(b);
        let kept_in = cleans.places.get(b).cloned();
        let why = match pr.map(|p| p.state) {
            _ if worktree.is_some() => Why::InWorktree,
            Some(PrState::Merged) => Why::Merged,
            Some(PrState::Declined) => Why::Declined,
            _ if kept_in.as_ref() == Some(&trunk) => Why::OnTrunk,
            _ => Why::Elsewhere,
        };
        let mut into_it = Vec::new();
        for c in store.children(b).iter().filter(|c| !branches.contains(c)) {
            let pr = pr_of(git, forge, c)?;
            into_it
                .extend(pr.filter(|p| p.state == PrState::Open && p.destination_branch == *b).map(|p| p.id));
        }
        let sits = !store.children(b).is_empty();
        let gone = if sits { super::parent_gone(git, Some(forge), &store, b)? } else { None };
        let under = gone.map(|gone| gone.onto).or_else(|| store.get(b).map(|t| t.parent.clone()));
        all.goes.push(Goes {
            branch: b.clone(),
            tip: tip.sha.clone(),
            why,
            pr: pr.map(|p| p.id),
            pr_title: pr.map(|p| p.title.clone()),
            kept_in,
            date: tip.date.clone(),
            committed: tip.committed,
            ignored: worktree.as_deref().map(plan::goes_with).transpose()?.flatten(),
            worktree,
            here,
            along: cleans.along.get(b).cloned().unwrap_or_default(),
            into_it,
            under: under.unwrap_or_else(|| trunk.clone()),
        });
    }
    all.goes.sort_by(|a, b| (a.why, b.committed, &a.branch).cmp(&(b.why, a.committed, &b.branch)));
    if all.goes.iter().any(|g| !g.into_it.is_empty()) && git.has_origin()? {
        let under: BTreeSet<&str> =
            all.goes.iter().map(|g| g.under.as_str()).filter(|b| *b != trunk).collect();
        // Where it does not answer, a pull request may move, and the person reads that it does.
        let there = git.remote_heads("origin", &under.iter().copied().collect::<Vec<_>>());
        let lacks = |b: &&str| there.as_ref().is_ok_and(|there| !there.contains_key(*b));
        all.off_origin = under.iter().filter(|b| lacks(b)).map(|b| b.to_string()).collect();
    }
    Ok(all)
}

/// Why the branch checked out here cannot be left for trunk.
fn stuck_on(git: &Git, branch: &str, trunk: &str) -> Result<Option<String>> {
    if let Err(begun) = super::guard_unfinished(git) {
        return Ok(Some(format!("{begun:#}")));
    }
    Ok(super::cannot_leave(git, branch, trunk, trunk)?.map(|why| why.to_string()))
}

/// For the tests of what shows one.
#[doc(hidden)]
impl Goes {
    pub fn plain(branch: String, why: Why) -> Self {
        Goes {
            tip: format!("tip of {branch}"),
            branch,
            why,
            pr: None,
            pr_title: None,
            kept_in: None,
            date: String::new(),
            committed: 0,
            worktree: None,
            ignored: None,
            here: false,
            along: Vec::new(),
            into_it: Vec::new(),
            under: String::new(),
        }
    }
}

impl Survey {
    #[doc(hidden)]
    pub fn plain(trunk: &str, goes: Vec<Goes>, stays: Vec<Stay>) -> Self {
        Survey { trunk: trunk.into(), goes, stays, off_origin: BTreeSet::new() }
    }

    fn picked(&self, picked: &dyn Fn(&Goes) -> bool) -> Vec<&Goes> {
        self.goes.iter().filter(|g| picked(g)).collect()
    }

    /// The pull requests that go to one that goes, each with where it goes then.
    fn moves(&self, picked: &dyn Fn(&Goes) -> bool) -> Vec<(u64, &Goes, &str)> {
        let going = self.picked(picked);
        let under: HashMap<&str, &str> =
            going.iter().map(|g| (g.branch.as_str(), g.under.as_str())).collect();
        let mut all = Vec::new();
        for g in going.iter().filter(|g| !g.into_it.is_empty()) {
            let (mut to, mut seen) = (g.under.as_str(), BTreeSet::new());
            while let Some(next) = under.get(to).filter(|_| seen.insert(to)) {
                to = next;
            }
            all.extend(g.into_it.iter().map(|id| (*id, *g, to)));
        }
        all
    }

    fn lands(&self, onto: &str) -> bool {
        !self.off_origin.contains(onto)
    }

    pub fn shown(&self, picked: &dyn Fn(&Goes) -> bool) -> Shown {
        Shown {
            tips: self.picked(picked).iter().map(|g| (g.branch.clone(), g.tip.clone())).collect(),
            prs: self.moves(picked).into_iter().map(|(id, ..)| id).collect(),
            trees: self
                .picked(picked)
                .iter()
                .filter_map(|g| Some((g.branch.clone(), g.worktree.clone()?)))
                .collect(),
        }
    }

    /// What it touches, how many go and where their work is, and how many stay and why. A line each.
    pub fn says(&self, picked: &dyn Fn(&Goes) -> bool) -> [String; 3] {
        let (moves, stays): (Vec<_>, Vec<_>) =
            self.moves(picked).into_iter().partition(|(.., to)| self.lands(to));
        let moves: Vec<String> =
            moves.iter().map(|(id, _, to)| format!("#{id} goes to {to} instead")).collect();
        let moves: Vec<&str> = moves.iter().map(String::as_str).collect();
        let touches = match moves.is_empty() {
            true => "Only branches on this computer go. Nothing on the host changes.".to_string(),
            false => format!("Only branches on this computer go. On the host, {}.", and(&moves)),
        };
        let left = stays.iter().map(|(id, g, to)| format!("{}.", said::stays_onto(*id, &g.branch, to)));
        let touches = [touches].into_iter().chain(left).collect::<Vec<_>>().join(" ");
        let n = self.picked(picked).len();
        let goes = match n {
            0 if self.goes.is_empty() => "No branch may go.".to_string(),
            0 => "None is picked, so none goes.".to_string(),
            1 => format!("1 branch goes. Its work is on {}.", self.places(picked)),
            _ => format!("{n} branches go. Their work is on {}.", self.places(picked)),
        };
        let mut holds: BTreeMap<Hold, usize> = BTreeMap::new();
        self.stays.iter().for_each(|s| *holds.entry(s.hold).or_default() += 1);
        let holds: Vec<String> = holds.into_iter().map(|(hold, n)| hold.says(n)).collect();
        let stays = match (self.stays.len(), holds.as_slice()) {
            (0, _) => "No finished branch has to stay.".to_string(),
            (n, holds) => {
                let holds: Vec<&str> = holds.iter().map(String::as_str).collect();
                format!(
                    "{n} finished one{} stay{}: {}.",
                    plural(n),
                    if n == 1 { "s" } else { "" },
                    and(&holds)
                )
            }
        };
        [touches, goes, stays]
    }

    /// The branches that have the work of those picked, the one that has most of it first.
    fn places(&self, picked: &dyn Fn(&Goes) -> bool) -> String {
        const NAMED: usize = 2;
        let mut places: BTreeMap<&str, usize> = BTreeMap::new();
        let mut unnamed = false;
        for g in self.picked(picked) {
            match &g.kept_in {
                Some(at) => *places.entry(at).or_default() += 1,
                None => unnamed = true,
            }
        }
        let mut places: Vec<(&str, usize)> = places.into_iter().collect();
        places.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        unnamed |= places.len() > NAMED;
        let mut names: Vec<&str> = places.iter().take(NAMED).map(|(at, _)| *at).collect();
        match (unnamed, names.is_empty()) {
            (true, true) => names.push("branches that stay"),
            (true, false) => names.push("others that stay"),
            _ => {}
        }
        and(&names)
    }

    /// What goes with a branch, or becomes of others as it goes.
    pub fn beside(&self, g: &Goes) -> Vec<String> {
        let mut all = Vec::new();
        if let Some(path) = &g.worktree {
            all.push(format!("Its worktree at {} goes too", path.display()));
        }
        all.extend(g.ignored.clone());
        if g.here {
            all.push(format!("It is checked out here, and {} is after", self.trunk));
        }
        all.extend(g.along.iter().map(|c| said::takes_along(c, &g.branch)));
        all
    }

    pub fn plan(&self, picked: &dyn Fn(&Goes) -> bool) -> Plan {
        let (mut steps, mut notes) = (Vec::new(), Vec::new());
        notes.extend(self.stays.iter().map(|s| s.says.clone()));
        for (id, g, to) in self.moves(picked) {
            match self.lands(to) {
                true => steps.push(title::retarget(id, to)),
                false => notes.push(said::stays_onto(id, &g.branch, to)),
            }
        }
        let host = !steps.is_empty();
        for g in self.picked(picked) {
            notes.extend(g.along.iter().map(|c| said::takes_along(c, &g.branch)));
            notes.extend(g.ignored.clone());
            steps.extend(g.worktree.as_deref().map(title::remove_worktree));
            steps.push(title::delete_branch(&g.branch));
        }
        if steps.is_empty() && notes.is_empty() {
            return Plan::blocked("nothing to clean up");
        }
        notes.push(match host {
            false => "Local only: the host and origin are not touched".into(),
            true => "Origin is not touched".into(),
        });
        Plan { steps, notes, ..Plan::default() }
    }
}
