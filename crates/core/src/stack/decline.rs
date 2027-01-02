//! Declining a pull request that others stand on: each of those goes onto what it went onto, and then it is declined.
//! No branch moves and nothing is pushed (`docs/stacking-model.md` 35).

mod whole;

use anyhow::{Context, Result, bail};

pub use self::whole::{One, Picks, Tick, goes_on};
use self::whole::{Origin, Taken};
use super::bases::{Keep, Stays};
use super::deed::{Changed, Deed};
use super::links::{self, Link};
use super::placed::OnHost;
use super::plan::title;
use super::{BranchInfo, Store, exact, offers};
use crate::flow::{Next, Report, Stopped};
use crate::forge::{Before, ErrorKind, Forge, NewComment, PrState, ProviderKind, PullRequest, post::post};
use crate::git::journal::Recording;
use crate::git::{Git, twelve};
use crate::progress;
use crate::text::{and, in_quotes, plural, some};

/// Of the commits of the declined one, those that another still has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holds {
    /// Still being counted.
    Reading,
    NotKnown,
    Of {
        has: usize,
        all: usize,
    },
}

/// What brings the newest commits of the declined one into one of mine on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum First {
    Restack,
    /// Its branch here has them.
    Push,
    /// Origin has commits of the declined one that are not here, and no restack takes those along.
    Pull,
    /// Its branch is on another computer.
    CheckOut,
    /// The declined one's branch is not here, and what is known of origin's is older.
    Fetch,
    /// Nobody knows what it has: origin does not answer.
    Unread,
}

/// Why nothing is declined yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Behind {
    pub says: String,
    pub first: First,
    /// The branch that is for.
    pub branch: String,
    /// The one that lacks them.
    pub on: String,
}

/// One that stands on the declined one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Goes {
    pub deed: Deed,
    pub title: String,
    pub holds: Holds,
    /// Where it lacks some, and is mine to bring up to date.
    first: Option<First>,
    from_fork: bool,
    /// In a stack of the host's own, of so many.
    linked: Option<u32>,
}

/// A branch here that sits on the declined one and has no pull request yet. Only our record says where it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Local {
    branch: String,
    holds: Holds,
    first: Option<First>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub pr: u64,
    /// Its branch, and what it went onto.
    pub branch: String,
    pub onto: String,
    /// The commit it is at on the host.
    head: Option<String>,
    /// Its commits that no other open pull request has, by number and title.
    alone: Vec<String>,
    /// Each that can go onto that instead.
    pub goes: Vec<Goes>,
    /// The branches with no pull request that go with them.
    local: Vec<Local>,
    /// Those that go to the branch and stay there, and why.
    stays: Option<(Vec<String>, String)>,
    /// Why nobody knows that moving them is right.
    unsure: Option<String>,
    links: Vec<Link>,
    /// The open ones of the stack it is in, itself among them, what is on top first.
    stack: Vec<One>,
    /// Why nobody knows that this is one stack.
    guessed: Option<String>,
    /// Every open one that goes to a branch of the stack or comes from one.
    near: Vec<One>,
    /// The branches here that have no pull request yet, each with the one of the stack that it sits on.
    sits: Vec<(String, String)>,
    /// What origin has of the branches of the stack.
    origin: Origin,
    /// What the person typed, for each that is declined. Empty: nothing goes to the host.
    why: String,
}

impl Goes {
    fn of(pr: &PullRequest, onto: &str) -> Self {
        Self {
            deed: Deed::moves(pr, onto),
            title: pr.title.clone(),
            holds: Holds::Reading,
            first: None,
            from_fork: pr.from_fork,
            linked: pr.stack.as_ref().map(|s| s.size),
        }
    }
}

impl Holds {
    fn has(&self, id: u64) -> Option<String> {
        match *self {
            Holds::Reading => Some(format!("Counting the commits of #{id} it has…")),
            Holds::NotKnown => {
                Some(format!("It may not have every commit of #{id}: that could not be read here."))
            }
            Holds::Of { all: 0, .. } => None,
            Holds::Of { has: 1, all: 1 } => Some(format!("It keeps the commit of #{id}.")),
            Holds::Of { has: 0, all: 1 } => Some(format!("It does not have the commit of #{id}.")),
            Holds::Of { has, all } if has == all => Some(format!("It keeps the {all} commits of #{id}.")),
            Holds::Of { has: 0, all } => Some(format!("It has none of the {all} commits of #{id}.")),
            Holds::Of { has, all } => Some(format!("It has only {has} of the {all} commits of #{id}.")),
        }
    }

    /// The same once it went there.
    fn went(&self, id: u64, what: &str, onto: &str) -> String {
        let has = match *self {
            Holds::Reading | Holds::NotKnown | Holds::Of { all: 0, .. } => String::new(),
            Holds::Of { has, all } if has == all => " and has its commits".into(),
            Holds::Of { has, all } => format!(" with {has} of the {all} commits of #{id}"),
        };
        format!("{what} goes onto {onto}{has}")
    }
}

impl Plan {
    /// What the pull requests at hand say of it, for a card that opens at once. `read` settles it.
    pub fn at_hand<'a>(pr: &PullRequest, open: impl IntoIterator<Item = &'a PullRequest>) -> Self {
        let stands = |p: &&PullRequest| {
            // A fork's branch is not the one of that name here, and nothing goes onto itself.
            !pr.from_fork
                && p.state == PrState::Open
                && p.id != pr.id
                && p.destination_branch == pr.source_branch
                && (p.from_fork || p.source_branch != pr.destination_branch)
        };
        let goes = open.into_iter().filter(stands).map(|p| Goes::of(p, &pr.destination_branch));
        Self {
            pr: pr.id,
            branch: pr.source_branch.clone(),
            onto: pr.destination_branch.clone(),
            head: pr.source_commit.clone(),
            alone: Vec::new(),
            goes: goes.collect(),
            local: Vec::new(),
            stays: None,
            unsure: None,
            links: Vec::new(),
            stack: vec![One::of(pr)],
            guessed: None,
            near: Vec::new(),
            sits: Vec::new(),
            origin: Origin::Reading,
            why: String::new(),
        }
    }

    /// With the reason a person gave.
    #[must_use]
    pub fn because(mut self, why: &str) -> Self {
        self.why(why);
        self
    }

    pub fn why(&mut self, why: &str) {
        self.why = why.replace("\r\n", "\n").trim().to_string();
    }

    /// With the branches of `rows` that sit on it and have no pull request.
    pub fn with_local<'a>(mut self, rows: impl IntoIterator<Item = &'a BranchInfo>) -> Self {
        let sits = |i: &&BranchInfo| {
            i.facts.tracked && i.facts.local && i.pr.is_none() && i.parent.as_ref() == Some(&self.branch)
        };
        let local = |i: &BranchInfo| Local { branch: i.branch.clone(), holds: Holds::Reading, first: None };
        self.local = rows.into_iter().filter(sits).map(local).collect();
        self.local.sort_by(|a, b| a.branch.cmp(&b.branch));
        self
    }

    pub fn ids(&self) -> Vec<u64> {
        self.goes.iter().map(|g| g.deed.pr).collect()
    }

    fn local_names(&self) -> String {
        and(&self.local.iter().map(|l| l.branch.as_str()).collect::<Vec<_>>())
    }

    fn names(&self) -> Vec<String> {
        let prs = self.goes.iter().map(|g| format!("#{}", g.deed.pr));
        prs.chain(self.local.iter().map(|l| l.branch.clone())).collect()
    }

    /// Whether moving them is for a person to say: one is somebody else's, or it may be no stack.
    pub fn asks(&self) -> bool {
        self.unsure.is_some() || self.goes.iter().any(|g| g.deed.asks())
    }

    /// Set where one of mine would go on without the newest commits. Nothing is declined until it has them. Of a whole
    /// stack nothing goes on.
    pub fn behind(&self, picks: impl Into<Picks>) -> Option<Behind> {
        let picks = picks.into();
        let moves = picks.moves && !picks.whole;
        let prs = self.goes.iter().map(|g| (format!("#{}", g.deed.pr), &g.deed.branch, g.first));
        let all = prs.chain(self.local.iter().map(|l| (l.branch.clone(), &l.branch, l.first)));
        let (name, branch, first) = all.filter(|_| moves).find_map(|(n, b, first)| Some((n, b, first?)))?;
        let (id, under, on) = (self.pr, &self.branch, branch.clone());
        let (then, branch) = match first {
            First::Restack => ("Restack first".to_string(), branch),
            First::Push => (format!("{branch} has them here: push it first"), branch),
            First::Pull => (format!("Pull {under} first, then restack"), under),
            First::CheckOut => (format!("{branch} is not here: check it out and restack it first"), branch),
            First::Fetch => (format!("{under} is not here: fetch first, then restack"), under),
            First::Unread => ("Try again once origin answers".to_string(), branch),
        };
        let lacks = match first {
            First::Unread => {
                format!("Whether {name} has every commit of #{id} could not be read from origin")
            }
            _ => format!("{name} does not have the newest commits of #{id} yet"),
        };
        let says = format!("{lacks}. {then}.");
        Some(Behind { says, first, branch: branch.clone(), on })
    }

    /// What the tick that moves them says.
    pub fn also(&self) -> Option<String> {
        Some(format!("Also move {} onto {}", self.those()?, self.onto))
    }

    fn those(&self) -> Option<String> {
        let ids = self.names();
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        match ids.len() {
            0 => None,
            1..=3 => Some(and(&ids)),
            n => Some(format!("all {n}")),
        }
    }

    /// What is declined and what becomes of what stands on it, a paragraph for each.
    pub fn says(&self, picks: impl Into<Picks>) -> Vec<String> {
        let picks = picks.into();
        [self.goes(picks), self.warns(picks), self.links(picks)].concat()
    }

    /// Where each goes or stays, and what it has of the commits. Of a whole stack, what is declined.
    pub fn goes(&self, picks: impl Into<Picks>) -> Vec<String> {
        let picks = picks.into();
        if picks.whole {
            return self.all_of_it(picks);
        }
        let moves = picks.moves;
        let (branch, onto) = (&self.branch, &self.onto);
        let mut out: Vec<String> = Vec::new();
        for g in &self.goes {
            let named = format!("{} {}", g.deed.named(), g.title);
            let goes = match moves {
                true => format!("{named} goes onto {onto} instead."),
                false => format!("{named} stays on {branch}."),
            };
            out.push([Some(goes), g.holds.has(self.pr)].into_iter().flatten().collect::<Vec<_>>().join(" "));
        }
        for l in &self.local {
            let goes = match moves {
                true => format!("{}, which has no pull request yet, goes onto {onto} too.", l.branch),
                false => format!("{}, which has no pull request yet, stays on {branch}.", l.branch),
            };
            out.push([Some(goes), l.holds.has(self.pr)].into_iter().flatten().collect::<Vec<_>>().join(" "));
        }
        out
    }

    /// What a person may not expect.
    pub fn warns(&self, picks: impl Into<Picks>) -> Vec<String> {
        let picks = picks.into();
        if picks.whole {
            return self.guessed.clone().into_iter().collect();
        }
        let moves = picks.moves;
        let branch = &self.branch;
        let mut out: Vec<String> = Vec::new();
        out.extend(self.stays.iter().map(|(ids, why)| {
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            let stay = if ids.len() == 1 { "stays" } else { "stay" };
            format!("{} {stay} on {branch}: {why}.", and(&ids))
        }));
        out.extend(self.unsure.clone());
        if !self.alone.is_empty() && self.behind(moves).is_none() {
            let (n, id) = (self.alone.len(), self.pr);
            let are = if n == 1 { "is" } else { "are" };
            let named = some(&self.alone, NAMED);
            out.push(format!("{n} commit{} of #{id} {are} in no other pull request: {named}.", plural(n)));
        }
        out
    }

    /// What becomes of the host's own stack.
    pub fn links(&self, picks: impl Into<Picks>) -> Vec<String> {
        let picks = picks.into();
        let mut out: Vec<String> = Vec::new();
        if picks.moves && !picks.whole {
            out.extend(self.links.iter().map(Link::plain));
            // The host takes the whole stack apart as one of it goes elsewhere.
            if self.links.is_empty() && self.goes.iter().any(|g| g.linked.is_some_and(|size| size > 2)) {
                out.push("The host takes the stack they are linked in apart.".into());
            }
        }
        out
    }
}

/// The page that is shown once the one from `branch` is declined: the first that stands on it, in the order of the
/// stack as `infos` has it.
pub fn next(infos: &[&BranchInfo], branch: &str) -> Option<u64> {
    offers::ways_on(infos, branch).into_iter().find_map(|i| Some(links::open(i)?.id))
}

/// `bases`: those of the settings, where there is no checkout to read them of.
pub fn plan(git: Option<&Git>, forge: &dyn Forge, id: u64, bases: &[String]) -> Result<Plan> {
    // What a restack or somebody else pushed meanwhile counts.
    forge.invalidate_cache();
    let pr = forge.get_pr(id)?;
    if pr.state != PrState::Open {
        bail!("#{id} is {} already", format!("{:?}", pr.state).to_lowercase());
    }
    let open = forge.list_open_prs()?;
    let keep = match git {
        Some(git) => Keep::of(git, forge)?,
        None => Keep::named(forge, Vec::new()),
    };
    let keep = keep.and(bases.to_vec());
    let trunk = git.and_then(|git| git.trunk().ok());
    let ends = |p: &PullRequest| {
        trunk.as_ref() == Some(&p.source_branch)
            || keep.why(&p.source_branch, Some(p.id)) == Some(Stays::Base)
    };
    let mut plan = Plan::at_hand(&pr, &open).with_stack(&pr, &open, &ends);
    let through = |one: &&One| plan.stack.iter().any(|on| on.onto == one.branch);
    plan.guessed =
        plan.stack.iter().filter(through).find_map(|one| match keep.why(&one.branch, Some(one.pr))? {
            Stays::NotKnown(host) => Some(not_known(host, &one.branch)),
            Stays::Base | Stays::Kept => None,
        });
    let Some(git) = git else {
        plan.what_goes(None, forge, (&pr, &open), &keep)?;
        return Ok(plan.in_no_checkout());
    };
    let names: Vec<String> =
        plan.stack.iter().filter_map(|one| one.on_origin().map(str::to_string)).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    plan.sits = only_here(git, forge, &names, &open)?;
    if !pr.from_fork {
        let on_it = plan.sits.iter().filter(|(_, on)| *on == plan.branch).map(|(b, _)| b.clone());
        let local = |branch| Local { branch, holds: Holds::Reading, first: None };
        plan.local = on_it.map(local).collect();
    }
    let ((), there) = {
        let (gone, there) = crate::work::beside(
            "decline",
            || git.remote_heads("origin", &names),
            || plan.what_goes(Some(git), forge, (&pr, &open), &keep),
        );
        (gone?, there.and_then(|there| there.ok()))
    };
    if let Some(there) = &there {
        plan.stack.iter_mut().for_each(|one| one.at(there));
    }
    plan.origin = whole::on_origin(git, forge, (id, &plan.stack), &keep, there);
    Ok(plan)
}

fn not_known(host: ProviderKind, branch: &str) -> String {
    format!("{} could not say whether others build on {branch}.", host.label())
}

impl Plan {
    /// What stands on it goes where, with what of its commits.
    fn what_goes(
        &mut self,
        git: Option<&Git>,
        forge: &dyn Forge,
        (pr, open): (&PullRequest, &[PullRequest]),
        keep: &Keep,
    ) -> Result<()> {
        let (plan, id) = (self, pr.id);
        if plan.goes.is_empty() && plan.local.is_empty() {
            plan.alone =
                git.filter(|_| !pr.from_fork).map(|git| left_over(git, pr, open)).unwrap_or_default();
            return Ok(());
        }
        let also = open.iter().find(|p| p.id != id && !p.from_fork && p.source_branch == pr.source_branch);
        let why = match (also, keep.why(&plan.branch, Some(id))) {
            (Some(p), _) => Some(format!("#{} is open from it too", p.id)),
            (None, Some(Stays::Base | Stays::Kept)) => Some("others build on it".to_string()),
            (None, Some(Stays::NotKnown(host))) => {
                plan.unsure = Some(not_known(host, &plan.branch));
                None
            }
            (None, None) => None,
        };
        let heads: Vec<&PullRequest> =
            plan.goes.iter().filter_map(|g| open.iter().find(|p| p.id == g.deed.pr)).collect();
        let work = git.and_then(|git| Work::of(git, pr, &heads));
        for (g, p) in plan.goes.iter_mut().zip(&heads) {
            (g.holds, g.first) = work.as_ref().map_or((Holds::NotKnown, None), |work| work.held_by(p));
            // With no checkout nobody can ever know, and a fork's is not at origin.
            if g.holds == Holds::NotKnown && git.is_some() && p.author_is_me && !p.from_fork {
                g.first = Some(First::Unread);
            }
        }
        for l in &mut plan.local {
            let at = format!("refs/heads/{}", l.branch);
            (l.holds, l.first) =
                work.as_ref().map_or((Holds::NotKnown, None), |work| work.held_here(&l.branch, &at));
            if l.holds == Holds::NotKnown {
                l.first = Some(First::Unread);
            }
        }
        plan.alone = work.map(|work| work.alone(&heads, open)).unwrap_or_default();
        if let Some(why) = why {
            plan.stays = Some((plan.names(), why));
            plan.goes.clear();
            plan.local.clear();
            return Ok(());
        }
        if let Some(git) = git {
            plan.links = linked(git, forge, pr, plan, heads)?;
        }
        Ok(())
    }
}

/// More of the commits that are nowhere else are counted.
pub(super) const NAMED: usize = 5;

/// The commits of the declined one, those that are only here too.
struct Work<'a> {
    git: &'a Git,
    pr: &'a PullRequest,
    /// Where it is, and where its work begins in that. Two where origin has something else than the branch here.
    tips: Vec<(String, String)>,
    own: Vec<String>,
    /// Origin has some that are not here.
    to_pull: bool,
}

/// The commit `p` is at on the host, where that is here, by its whole ID: Bitbucket says the first 12 digits.
fn sent(git: &Git, p: &PullRequest) -> Option<String> {
    match p.source_commit.clone().filter(|sha| !sha.is_empty()) {
        Some(sha) => git.has_commit(&sha).then(|| git.rev_parse(&sha).ok()).flatten(),
        None if p.from_fork => None,
        None => git.remote_tip("origin", &p.source_branch).or_else(|| git.rev_parse(&p.source_branch).ok()),
    }
}

fn bring(git: &Git, prs: &[&PullRequest]) {
    let lacks = prs.iter().filter(|p| !p.from_fork && sent(git, p).is_none());
    let lacks: Vec<&str> = lacks.map(|p| p.source_branch.as_str()).collect();
    if !lacks.is_empty()
        && let Err(e) = git.fetch_commits("origin", &lacks)
    {
        tracing::debug!(target: "murdock::ui", "fetching {}: {e:#}", lacks.join(", "));
    }
}

impl<'a> Work<'a> {
    fn of(git: &'a Git, pr: &'a PullRequest, on_it: &[&PullRequest]) -> Option<Self> {
        bring(git, &[&[pr], on_it].concat());
        let store = Store::load(git).unwrap_or_default();
        let (branch, onto) = (pr.source_branch.as_str(), pr.destination_branch.as_str());
        let there = sent(git, pr)?;
        if !git.branch_exists(onto)
            && git.remote_tip("origin", onto).is_none()
            && let Err(e) = git.fetch_branch("origin", onto)
        {
            tracing::debug!(target: "murdock::ui", "fetching {onto}: {e:#}");
        }
        let here = git.rev_parse(&format!("refs/heads/{branch}")).ok().filter(|_| !pr.from_fork);
        let (at, to_pull) = match here {
            Some(here) if here != there => {
                if git.is_ancestor(&here, &there) {
                    (vec![there], true)
                } else if exact::news(git, &store, branch, &here, &there).is_ok_and(|n| n.is_empty()) {
                    // Rewritten or gone on with here, and not pushed yet.
                    (vec![here], false)
                } else {
                    (vec![there, here], true)
                }
            }
            _ => (vec![there], false),
        };
        let mut work = Self { git, pr, tips: Vec::new(), own: Vec::new(), to_pull };
        for tip in at {
            let from = began(git, &store, (branch, onto), &tip).unwrap_or_else(|| git.newest(onto));
            let new = git.commits_between(&from, &tip).ok()?;
            work.own.extend(new.into_iter().filter(|c| !work.own.contains(c)).collect::<Vec<_>>());
            work.tips.push((from, tip));
        }
        Some(work)
    }

    /// Those of its commits that none of `heads` has.
    fn lacking(&self, heads: &[&str]) -> Option<Vec<String>> {
        let mut out = Vec::new();
        for (_, tip) in &self.tips {
            out.extend(self.git.only_in(tip, heads, None).ok()?);
        }
        Some(self.own.iter().filter(|c| out.contains(c)).cloned().collect())
    }

    fn held_by(&self, p: &PullRequest) -> (Holds, Option<First>) {
        let Some(at) = sent(self.git, p) else { return (Holds::NotKnown, None) };
        let (holds, first) = self.held_here(&p.source_branch, &at);
        (holds, first.filter(|_| p.author_is_me && !p.from_fork))
    }

    /// What `branch` has of them at `at`, and what brings it the rest.
    fn held_here(&self, branch: &str, at: &str) -> (Holds, Option<First>) {
        let Some(lacks) = self.lacking(&[at]) else { return (Holds::NotKnown, None) };
        let holds = Holds::Of { has: self.own.len() - lacks.len(), all: self.own.len() };
        (holds, (!lacks.is_empty()).then(|| self.first(branch)))
    }

    fn first(&self, branch: &str) -> First {
        let here = format!("refs/heads/{branch}");
        match self.to_pull {
            _ if !self.git.branch_exists(branch) => First::CheckOut,
            true => First::Pull,
            false if self.lacking(&[&here]).is_some_and(|lacks| lacks.is_empty()) => First::Push,
            false if self.is_old_here() => First::Fetch,
            false => First::Restack,
        }
    }

    /// A restack takes the declined one as origin was last known to have it, where it is not here.
    fn is_old_here(&self) -> bool {
        let branch = &self.pr.source_branch;
        let known = self.git.remote_tip("origin", branch);
        !self.git.branch_exists(branch) && !self.tips.iter().any(|(_, tip)| known.as_ref() == Some(tip))
    }

    fn alone(&self, on_it: &[&PullRequest], open: &[PullRequest]) -> Vec<String> {
        let heads = |of: &[&PullRequest]| of.iter().filter_map(|p| sent(self.git, p)).collect::<Vec<_>>();
        let lacking = |heads: &[String]| {
            self.lacking(&heads.iter().map(String::as_str).collect::<Vec<_>>()).unwrap_or_default()
        };
        if lacking(&heads(on_it)).is_empty() {
            return Vec::new();
        }
        let others: Vec<&PullRequest> = open.iter().filter(|p| p.id != self.pr.id).collect();
        bring(self.git, &others);
        titled(self.git, &lacking(&heads(&others)))
    }
}

/// The commits of one that nothing stands on, where another has the rest of them by now: what stood on it went at a
/// decline that stopped half way, and it got more since.
fn left_over(git: &Git, pr: &PullRequest, open: &[PullRequest]) -> Vec<String> {
    let beside: Vec<&PullRequest> =
        open.iter().filter(|p| p.id != pr.id && p.destination_branch == pr.destination_branch).collect();
    if beside.is_empty() {
        return Vec::new();
    }
    let Some(work) = Work::of(git, pr, &beside) else { return Vec::new() };
    let heads: Vec<String> = beside.iter().filter_map(|p| sent(git, p)).collect();
    let lacks = work.lacking(&heads.iter().map(String::as_str).collect::<Vec<_>>()).unwrap_or_default();
    if lacks.len() == work.own.len() { Vec::new() } else { work.alone(&beside, open) }
}

/// Commits as a sentence names them, oldest first.
pub(super) fn titled(git: &Git, commits: &[String]) -> Vec<String> {
    let ids: Vec<String> = commits.iter().rev().cloned().collect();
    let known = git.read_commits(&ids[..ids.len().min(NAMED)]).unwrap_or_default();
    let title = |sha: &String| {
        let known = known.iter().find(|c| c.sha == *sha);
        known.map_or_else(
            || twelve(sha).to_string(),
            |c| format!("{} {}", c.short(), in_quotes(&c.message.subject)),
        )
    };
    ids.iter().map(title).collect()
}

/// Where the work of `branch` begins in `tip`, where our record knows it better than git does: `onto` was rewritten since,
/// and `tip` still has the commits it had then.
fn began(git: &Git, store: &Store, (branch, onto): (&str, &str), tip: &str) -> Option<String> {
    let noted = &store.get(branch).filter(|t| t.parent == onto)?.base;
    let met = git.merge_base(&git.newest(onto), tip).ok()?;
    (*noted != met && git.is_ancestor(&met, noted) && git.is_ancestor(noted, tip)).then(|| noted.clone())
}

/// What the host is told is one stack afterwards, where it links them: it takes one apart as its base changes.
fn linked(
    git: &Git,
    forge: &dyn Forge,
    pr: &PullRequest,
    plan: &Plan,
    mut on_it: Vec<&PullRequest>,
) -> Result<Vec<Link>> {
    if !forge.capabilities().merges_stacks {
        return Ok(Vec::new());
    }
    let was = Store::load(git)?;
    let mut store = was.clone();
    for g in on_it_here(plan, &was) {
        if let Some(t) = store.branches.get_mut(&g.deed.branch) {
            t.parent = plan.onto.clone();
        }
    }
    let mut out: Vec<Link> = Vec::new();
    // The one it was linked with comes first, or one beside it would take its place on what is under them.
    let number = |p: &PullRequest| p.stack.as_ref().map(|s| s.number);
    on_it.sort_by_key(|p| (p.stack.is_none(), number(p) != number(pr)));
    for p in on_it.into_iter().filter(|p| !p.from_fork) {
        let through = Some(p.source_branch.as_str());
        let does =
            links::Does { from: &plan.branch, to: &plan.onto, closes: Some(pr), replaced: None, through };
        // A pull request is in one stack.
        out.extend(links::after(git, forge, &was, &store, &does).filter(|l| !out.iter().any(|o| o.meets(l))));
    }
    Ok(out)
}

/// The branches here that our record has on one of `on` and that never had a pull request, each with that one.
fn only_here(
    git: &Git,
    forge: &dyn Forge,
    on: &[&str],
    open: &[PullRequest],
) -> Result<Vec<(String, String)>> {
    let store = Store::load(git)?;
    let sits = on.iter().flat_map(|on| store.children(on).into_iter().map(|b| (b, on.to_string())));
    let mut all: Vec<(String, String)> =
        sits.filter(|(b, _)| git.branch_exists(b) && !open.iter().any(|p| p.is_of(b))).collect();
    if all.is_empty() {
        return Ok(all);
    }
    let had = forge.prs_for_branches(&all.iter().map(|(b, _)| b.as_str()).collect::<Vec<_>>())?;
    all.retain(|(b, _)| !had.contains_key(b));
    all.sort();
    Ok(all)
}

/// Those that our own record has on it too.
fn on_it_here<'a>(plan: &'a Plan, store: &Store) -> Vec<&'a Goes> {
    let sits = |g: &&Goes| store.get(&g.deed.branch).is_some_and(|t| t.parent == plan.branch);
    plan.goes.iter().filter(|g| !g.from_fork).filter(sits).collect()
}

/// With `moves`, what stands on it goes first, each onto what it went onto. Where the host refuses one, it is not declined.
/// One that came to stand on it since is `Changed` too.
/// An error says that nothing was changed.
pub fn run(
    git: Option<&Recording>,
    forge: &dyn Forge,
    shown: &Plan,
    picks: impl Into<Picks>,
    bases: &[String],
) -> Result<Report> {
    let (id, picks) = (shown.pr, picks.into());
    // Before one that stands on it is moved.
    crate::review::typed::none(&shown.why, "")?;
    let changed = || {
        Changed(format!(
            "#{id} or what stands on it changed since this was shown, so nothing was done; look again"
        ))
    };
    if picks == Picks::default() {
        // The question named its commits.
        forge.invalidate_pr(id);
        let now = forge.get_pr(id)?;
        if now.state != PrState::Open
            || now.source_commit != shown.head
            || now.destination_branch != shown.onto
        {
            bail!(changed());
        }
        return match declined(forge, id, &Words::of(shown)) {
            Ok(untold) => Ok(Report::ok([vec![format!("Declined #{id}")], untold].concat())),
            Err(NotDone { e, may: false }) => Err(e),
            Err(NotDone { e, may: true }) => Ok(stopped(id, Vec::new(), unanswered(&e))),
        };
    }
    let mut now = plan(git.map(|g| &**g), forge, id, bases)?.because(&shown.why);
    if now.seen(picks) != shown.seen(picks) {
        bail!(changed());
    }
    if picks.whole {
        return whole::run(git.map(|g| &**g), forge, &now, picks);
    }
    let off = now.off_origin(picks);
    if !picks.moves {
        (now.goes, now.local, now.links) = Default::default();
    }
    if let Some(behind) = now.behind(picks) {
        bail!("{} Nothing was changed", behind.says);
    }
    let record = match git {
        Some(git) => Some((git, noted_after(git, &now)?)),
        None => None,
    };

    let (mut done, mut refused) = (Vec::<&Goes>::new(), None);
    for g in &now.goes {
        if let Err(e) = moved(forge, &g.deed) {
            refused = Some((&g.deed, e));
            break;
        }
        done.push(g);
    }
    let onto = &now.onto;
    let refused = match refused {
        Some((deed, NotDone { e, may: false })) if done.is_empty() => {
            let what = format!("nothing was changed: the host did not move #{} onto {onto}", deed.pr);
            return Err(e.context(format!("#{id} was not declined, and {what}")));
        }
        Some((deed, NotDone { e, may: false })) => Some(format!("the host did not move #{}: {e:#}", deed.pr)),
        Some((deed, NotDone { e, may: true })) => {
            Some(format!("the host gave no answer, and #{} may go onto {onto} by now: {e:#}", deed.pr))
        }
        None => None,
    };
    let mut log: Vec<String> =
        done.iter().map(|g| g.holds.went(id, &format!("#{}", g.deed.pr), onto)).collect();
    // What the host has by now is noted whatever came after it.
    let went = |pr: Option<u64>| pr.is_some_and(|pr| done.iter().any(|g| g.deed.pr == pr));
    let noted = match &record {
        Some((git, records)) => write_down(git, &now, records, &went),
        None => Ok(()),
    };
    let noted = noted.err().map(|e| format!("where they go could not be noted here: {e:#}"));
    let wrong: Vec<String> = refused.into_iter().chain(noted).collect();
    if !wrong.is_empty() {
        return Ok(stopped(id, log, format!("it is still open, as {}", wrong.join(", and "))));
    }
    let since = moved_since(git.map(|g| &**g), forge, &now, &done);
    if let Some(why) = since.unwrap_or_else(|e| Some(format!("what it has now could not be read: {e:#}"))) {
        return Ok(stopped(id, log, format!("it is still open, as {why}")));
    }
    let words = Words { note: gone_on(&now, forge), ..Words::of(&now) };
    let untold = match declined(forge, id, &words) {
        Ok(untold) => untold,
        Err(NotDone { e, may: false }) if log.is_empty() => return Err(e),
        Err(NotDone { e, may: false }) => {
            return Ok(stopped(id, log, still_open(&e)));
        }
        Err(NotDone { e, may: true }) => return Ok(stopped(id, log, unanswered(&e))),
    };
    log.insert(0, format!("Declined #{id}"));
    if let Some((git, records)) = record.as_ref().filter(|_| !now.local.is_empty()) {
        // These follow no pull request, so they stay where they are for as long as it is open.
        match write_down(git, &now, records, &|pr| pr.is_none()) {
            Ok(()) => log.extend(now.local.iter().map(|l| l.holds.went(id, &l.branch, onto))),
            Err(e) => {
                log.push(format!("Where {} goes could not be noted here: {e:#}", now.local_names()));
            }
        }
    }
    log.extend(untold);
    log.extend(note(forge, &now));
    log.extend(now.links.iter().filter_map(|l| links::told(forge, Some(l), None)));
    let mut taken = Taken::default();
    for (branch, at) in &off {
        if let Some(git) = git {
            taken.take(git, forge, (branch, at), &[id]);
        }
    }
    Ok(taken.told(Report::ok(log)))
}

/// Why it is not what the ones that stood on it were moved for any more: somebody pushed, or pointed it elsewhere, as they
/// were moved. The host is asked for the declined one, and origin once for all of them.
fn moved_since(git: Option<&Git>, forge: &dyn Forge, now: &Plan, went: &[&Goes]) -> Result<Option<String>> {
    let (id, branch) = (now.pr, now.branch.as_str());
    let own = now.stack.iter().find(|one| one.pr == id);
    // Not every host says it with the pull request; `One` has it from origin then.
    let head = now.head.as_deref().or(own.and_then(One::head));
    let again = format!("Look at #{id}, then decline it again");
    let more =
        || format!("somebody pushed to {branch} meanwhile, which no other pull request may have. {again}");
    let same = |a: Option<&str>, b: &str| a.is_some_and(|a| crate::git::same_commit(a, b));
    forge.invalidate_pr(id);
    let pr = forge.get_pr(id)?;
    if pr.state != PrState::Open {
        return Ok(None);
    }
    if head.is_some() && pr.source_commit.is_some() && !pr.is_at(head) {
        return Ok(Some(more()));
    }
    if pr.destination_branch != now.onto {
        return Ok(Some(format!("somebody pointed it at {} meanwhile. {again}", pr.destination_branch)));
    }
    let git = git.filter(|_| !went.is_empty() || !now.local.is_empty());
    let (Some(git), Some(head)) = (git, head) else { return Ok(None) };
    let on: Vec<&One> = now.near.iter().filter(|one| went.iter().any(|g| g.deed.pr == one.pr)).collect();
    let names: Vec<&str> = on.iter().filter_map(|one| one.on_origin()).chain([branch]).collect();
    let heads = git.remote_heads("origin", &names)?;
    let at = |b: &str| heads.get(b).map(String::as_str);
    // One that somebody deleted has nothing more.
    if at(branch).is_some() && !same(at(branch), head) {
        return Ok(Some(more()));
    }
    for one in on {
        let (Some(b), Some(was)) = (one.on_origin(), one.head()) else { continue };
        let Some(is) = at(b).filter(|is| !same(Some(is), was)) else { continue };
        if !git.has_commit(is) {
            git.fetch_commits("origin", &[b])?;
        }
        if !git.is_ancestor(&git.rev_parse(was)?, is) {
            return Ok(Some(format!(
                "somebody rewrote {b} meanwhile, and {} may not have its commits any more. {again}",
                one.named()
            )));
        }
    }
    Ok(None)
}

const GOES_ON: &str = "Declined. Its commits go on in ";

/// Those that have all its commits, for whoever reads the declined one. `name`: how each is named.
fn goes_on_in(now: &Plan, name: &dyn Fn(u64) -> String) -> Option<String> {
    let has_all = |g: &&Goes| matches!(g.holds, Holds::Of { has, all } if has == all && all > 0);
    let on: Vec<String> = now.goes.iter().filter(has_all).map(|g| name(g.deed.pr)).collect();
    let on: Vec<&str> = on.iter().map(String::as_str).collect();
    (!on.is_empty()).then(|| and(&on))
}

fn gone_on(now: &Plan, forge: &dyn Forge) -> Option<String> {
    Some(format!("{GOES_ON}{}.", goes_on_in(now, &|id| forge.kind().links_to(id))?))
}

/// Writes `body` once, however often this runs: whether it is there is asked by `is_it`. The comment, where it is new.
fn comment_once(forge: &dyn Forge, id: u64, body: &str, is_it: &dyn Fn(&str) -> bool) -> Result<Option<u64>> {
    if forge.comments(id)?.iter().any(|c| c.author_is_me && !c.deleted && is_it(&c.body)) {
        return Ok(None);
    }
    post(forge, id, &NewComment::general(body), Before::Unread).map(|c| Some(c.id))
}

fn not_taken(e: &anyhow::Error) -> &'static str {
    if ErrorKind::lost(e) { "may have gone through" } else { "was not taken" }
}

/// A line where the host did not take the note. One that went with the reason is there already.
fn note(forge: &dyn Forge, now: &Plan) -> Option<String> {
    let body = gone_on(now, forge)?;
    let e = comment_once(forge, now.pr, &body, &|said| said.contains(&body)).err()?;
    let on = goes_on_in(now, &|id| format!("#{id}"))?;
    Some(format!("The note on #{} that its commits go on in {on} {}: {e:#}", now.pr, not_taken(&e)))
}

/// What the host is told of one as it is declined.
#[derive(Debug, Default)]
struct Words<'a> {
    why: &'a str,
    /// Goes along where the reason is a comment.
    note: Option<String>,
}

impl<'a> Words<'a> {
    fn of(plan: &'a Plan) -> Self {
        Self { why: &plan.why, note: None }
    }

    /// The reason as a comment, once. The comment, where it is new.
    fn comment(&self, forge: &dyn Forge, id: u64) -> Result<Option<u64>> {
        let body = [Some(self.why), self.note.as_deref()].into_iter().flatten().collect::<Vec<_>>();
        let is_it = |said: &str| {
            let rest = said.trim().strip_prefix(self.why);
            rest.is_some_and(|rest| rest.is_empty() || rest.trim_start().starts_with(GOES_ON))
        };
        comment_once(forge, id, &body.join("\n\n"), &is_it)
    }
}

fn stopped(id: u64, log: Vec<String>, why: String) -> Report {
    Report::stopped(log, Stopped::at(format!("#{id}"), why, Next::ByHand))
}

fn still_open(e: &anyhow::Error) -> String {
    format!("it is still open, as the host did not decline it: {e:#}")
}

fn unanswered(e: &anyhow::Error) -> String {
    format!("the host gave no answer, and it may be declined by now: {e:#}")
}

struct NotDone {
    e: anyhow::Error,
    /// Nobody knows.
    may: bool,
}

/// Whether a write that failed was made all the same. An answer that was lost is looked up by `is_done`, and `None`
/// where that is not known either.
fn lost_or(e: &anyhow::Error, is_done: impl FnOnce() -> Result<bool>) -> Option<bool> {
    if ErrorKind::lost(e) { is_done().ok() } else { Some(false) }
}

/// Declines it with the reason. Where the host keeps none apart, that is a comment right before, and without it nothing is
/// declined. Where the decline is refused then, it is taken back. A line where the reason could not be left.
fn declined(forge: &dyn Forge, id: u64, words: &Words) -> std::result::Result<Vec<String>, NotDone> {
    let why = Some(words.why).filter(|why| !why.is_empty());
    let along = why.filter(|_| forge.capabilities().decline_takes_why);
    let mut left = None;
    if why.is_some() && along.is_none() {
        forge.invalidate_pr(id);
        let no = |e: anyhow::Error| e.context("why it is declined could not be left on it");
        left = words.comment(forge, id).map_err(|e| NotDone { e: no(e), may: false })?;
    }
    let mut now = None;
    if let Err(e) = progress::run(title::decline(id), || forge.decline(id, along).map(|pr| now = Some(pr))) {
        let is_declined = || {
            forge.invalidate_pr(id);
            let pr = forge.get_pr(id)?;
            let is = pr.state != PrState::Open;
            now = Some(pr);
            Ok(is)
        };
        match lost_or(&e, is_declined) {
            Some(true) => {}
            None => return Err(NotDone { e, may: true }),
            Some(false) => {
                let stays = left.is_some_and(|left| forge.delete_comment(id, left).is_err());
                let e =
                    if stays { e.context("why it was to be declined stays on it as a comment") } else { e };
                return Err(NotDone { e, may: false });
            }
        }
    }
    let Some(why) = along else { return Ok(Vec::new()) };
    let has = now.and_then(|pr| pr.declined?.why);
    // A host may set the lines otherwise.
    if has.is_some_and(|has| has.split_whitespace().eq(why.split_whitespace())) {
        return Ok(Vec::new());
    }
    let Err(e) = words.comment(forge, id) else { return Ok(Vec::new()) };
    Ok(vec![format!("Why #{id} was declined {}: {e:#}. It was: {why}", not_taken(&e))])
}

fn moved(forge: &dyn Forge, deed: &Deed) -> std::result::Result<(), NotDone> {
    let Err(e) = deed.run(forge, None) else { return Ok(()) };
    match lost_or(&e, || deed.is_done(forge)) {
        Some(true) => Ok(()),
        known => Err(NotDone { e, may: known.is_none() }),
    }
}

struct Noted {
    /// None for a branch without one.
    pr: Option<u64>,
    branch: String,
    base: String,
}

/// The base each of them has here afterwards. They keep the commits of the declined one, so those are theirs now, or
/// the next restack would drop them.
fn noted_after(git: &Git, plan: &Plan) -> Result<Vec<Noted>> {
    let store = Store::load(git)?;
    let prs = on_it_here(plan, &store).into_iter().map(|g| (Some(g.deed.pr), &g.deed.branch));
    let here: Vec<_> = prs.chain(plan.local.iter().map(|l| (None, &l.branch))).collect();
    if here.is_empty() {
        return Ok(Vec::new());
    }
    let onto = &plan.onto;
    if !git.branch_exists(onto) && git.remote_tip("origin", onto).is_none() {
        git.fetch_branch("origin", onto)
            .with_context(|| format!("nothing was changed: {onto}, where they would go, is not on origin"))?;
    }
    let tip = |b: &str| -> Result<String> {
        if let Ok(tip) = git.rev_parse(&format!("refs/heads/{b}")) {
            return Ok(tip);
        }
        if git.remote_tip("origin", b).is_none() {
            git.fetch_branch("origin", b)?;
        }
        git.remote_tip("origin", b).context("it is not on origin")
    };
    let noted = |(pr, branch): &(Option<u64>, &String)| -> Result<Noted> {
        let (pr, branch) = (*pr, branch.to_string());
        let tip = tip(&branch).with_context(|| format!("nothing was changed: {branch} could not be read"))?;
        let base = match began(git, &store, (&plan.branch, onto), &tip) {
            Some(base) => base,
            None => git.merge_base(&git.newest(onto), &tip)?,
        };
        Ok(Noted { pr, branch, base })
    };
    here.iter().map(noted).collect()
}

fn write_down(git: &Git, plan: &Plan, records: &[Noted], went: &dyn Fn(Option<u64>) -> bool) -> Result<()> {
    let mut store = Store::load(git)?;
    let mut names = Vec::new();
    for Noted { pr, branch, base } in records.iter().filter(|n| went(n.pr)) {
        if let Some(t) = store.branches.get_mut(branch).filter(|t| t.parent == plan.branch) {
            t.parent = plan.onto.clone();
            t.base = base.clone();
            t.on_host = pr.map(|pr| OnHost { pr, onto: plan.onto.clone() });
            names.push(branch.as_str());
        }
    }
    if names.is_empty() {
        return Ok(());
    }
    let go = if names.len() == 1 { "goes" } else { "go" };
    store.save(git, &format!("decline #{}: {} {go} onto {}", plan.pr, and(&names), plan.onto))
}
