//! Declining a pull request that others stand on: each of those goes onto what it went onto, and then it is declined.
//! No branch moves and nothing is pushed (`docs/stacking-model.md` 35).

use anyhow::{Context, Result, bail};

use super::bases::{Keep, Stays};
use super::deed::{Changed, Deed};
use super::links::{self, Link};
use super::plan::title;
use super::{BranchInfo, Store, offers};
use crate::flow::{Next, Report, Stopped};
use crate::forge::{ErrorKind, Forge, PrState, PullRequest};
use crate::git::Git;
use crate::git::journal::Recording;
use crate::progress;
use crate::text::and;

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

/// One that stands on the declined one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Goes {
    pub deed: Deed,
    pub title: String,
    pub holds: Holds,
    from_fork: bool,
    /// In a stack of the host's own, of so many.
    linked: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub pr: u64,
    /// Its branch, and what it went onto.
    pub branch: String,
    pub onto: String,
    /// Each that can go onto that instead.
    pub goes: Vec<Goes>,
    /// Those that go to the branch and stay there, and why.
    stays: Option<(Vec<u64>, String)>,
    /// Why nobody knows that moving them is right.
    unsure: Option<String>,
    links: Vec<Link>,
}

impl Goes {
    fn of(pr: &PullRequest, onto: &str) -> Self {
        Self {
            deed: Deed::moves(pr, onto),
            title: pr.title.clone(),
            holds: Holds::Reading,
            from_fork: pr.from_fork,
            linked: pr.stack.as_ref().map(|s| s.size),
        }
    }

    fn has(&self, id: u64) -> Option<String> {
        match self.holds {
            Holds::Reading => Some(format!("Counting the commits of #{id} it still has…")),
            Holds::NotKnown => Some(format!("It may still have commits of #{id}.")),
            Holds::Of { has: 0, .. } => None,
            Holds::Of { has: 1, all: 1 } => Some(format!("It still has the commit of #{id}.")),
            Holds::Of { has, all } if has == all => Some(format!("It still has the {all} commits of #{id}.")),
            Holds::Of { has, all } => Some(format!("It still has {has} of the {all} commits of #{id}.")),
        }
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
            goes: goes.collect(),
            stays: None,
            unsure: None,
            links: Vec::new(),
        }
    }

    pub fn ids(&self) -> Vec<u64> {
        self.goes.iter().map(|g| g.deed.pr).collect()
    }

    /// Whether moving them is for a person to say: one is somebody else's, or it may be no stack.
    pub fn asks(&self) -> bool {
        self.unsure.is_some() || self.goes.iter().any(|g| g.deed.asks())
    }

    /// What the tick that moves them says.
    pub fn also(&self) -> Option<String> {
        let ids: Vec<String> = self.goes.iter().map(|g| format!("#{}", g.deed.pr)).collect();
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let them = match ids.len() {
            0 => return None,
            1..=3 => and(&ids),
            n => format!("all {n}"),
        };
        Some(format!("Also move {them} onto {}", self.onto))
    }

    /// What becomes of what stands on it, a paragraph for each.
    pub fn says(&self, moves: bool) -> Vec<String> {
        let (branch, onto) = (&self.branch, &self.onto);
        let mut out: Vec<String> = Vec::new();
        for g in &self.goes {
            let named = format!("{} {}", g.deed.named(), g.title);
            let goes = match moves {
                true => format!("{named} goes onto {onto} instead."),
                false => format!("{named} stays on {branch}."),
            };
            out.push([Some(goes), g.has(self.pr)].into_iter().flatten().collect::<Vec<_>>().join(" "));
        }
        out.extend(self.stays.iter().map(|(ids, why)| {
            let ids: Vec<String> = ids.iter().map(|id| format!("#{id}")).collect();
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            let stay = if ids.len() == 1 { "stays" } else { "stay" };
            format!("{} {stay} on {branch}: {why}.", and(&ids))
        }));
        out.extend(self.unsure.clone());
        if moves {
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
    let pr = forge.get_pr(id)?;
    if pr.state != PrState::Open {
        bail!("#{id} is {} already", format!("{:?}", pr.state).to_lowercase());
    }
    let open = forge.list_open_prs()?;
    let mut plan = Plan::at_hand(&pr, &open);
    if plan.goes.is_empty() {
        return Ok(plan);
    }
    let also = open.iter().find(|p| p.id != id && !p.from_fork && p.source_branch == pr.source_branch);
    let keep = match git {
        Some(git) => Keep::of(git, forge)?,
        None => Keep::named(forge, Vec::new()),
    };
    let why = match (also, keep.and(bases.to_vec()).why(&plan.branch, Some(id))) {
        (Some(p), _) => Some(format!("#{} is open from it too", p.id)),
        (None, Some(Stays::Base)) => Some("others build on it".to_string()),
        (None, Some(Stays::NotKnown(host))) => {
            let host = host.label();
            plan.unsure = Some(format!("{host} could not say whether others build on {}.", plan.branch));
            None
        }
        (None, None) => None,
    };
    if let Some(why) = why {
        plan.stays = Some((plan.ids(), why));
        plan.goes.clear();
        return Ok(plan);
    }
    let heads: Vec<&PullRequest> =
        plan.goes.iter().filter_map(|g| open.iter().find(|p| p.id == g.deed.pr)).collect();
    let holds: Vec<Holds> = match git {
        Some(git) => counted(git, &pr, &heads),
        None => heads.iter().map(|_| Holds::NotKnown).collect(),
    };
    plan.goes.iter_mut().zip(holds).for_each(|(g, holds)| g.holds = holds);
    if let Some(git) = git {
        plan.links = linked(git, forge, &pr, &plan, heads)?;
    }
    Ok(plan)
}

/// How much of `pr` each of `on_it` has, by the commits the host has them at.
fn counted(git: &Git, pr: &PullRequest, on_it: &[&PullRequest]) -> Vec<Holds> {
    let here = |p: &PullRequest| {
        let sent = p.source_commit.clone().filter(|sha| !sha.is_empty());
        match sent {
            Some(sha) => git.has_commit(&sha).then_some(sha),
            None if p.from_fork => None,
            None => {
                git.remote_tip("origin", &p.source_branch).or_else(|| git.rev_parse(&p.source_branch).ok())
            }
        }
    };
    let all = [&[pr], on_it].concat();
    let lacks: Vec<&str> =
        all.iter().filter(|p| !p.from_fork && here(p).is_none()).map(|p| p.source_branch.as_str()).collect();
    if !lacks.is_empty()
        && let Err(e) = git.fetch_commits("origin", &lacks)
    {
        tracing::debug!(target: "murdock::ui", "fetching what stands on #{}: {e:#}", pr.id);
    }
    let store = Store::load(git).unwrap_or_default();
    let own = here(pr).and_then(|head| {
        let from = git.newest(&pr.destination_branch);
        let from = began(git, &store, (&pr.source_branch, &pr.destination_branch), &head).unwrap_or(from);
        Some((git.commits_between(&from, &head).ok()?, head))
    });
    let count = |p: &&PullRequest| {
        let (own, head) = own.as_ref()?;
        let lacks = git.commits_between(&here(p)?, head).ok()?;
        let has = own.iter().filter(|c| !lacks.contains(c)).count();
        Some(Holds::Of { has, all: own.len() })
    };
    on_it.iter().map(|p| count(p).unwrap_or(Holds::NotKnown)).collect()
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

/// Those that our own record has on it too.
fn on_it_here<'a>(plan: &'a Plan, store: &Store) -> Vec<&'a Goes> {
    let sits = |g: &&Goes| store.get(&g.deed.branch).is_some_and(|t| t.parent == plan.branch);
    plan.goes.iter().filter(|g| !g.from_fork).filter(sits).collect()
}

/// `moves`: what stands on it goes first, each onto what it went onto. Where the host refuses one, it is not declined.
/// One that came to stand on it since is `Changed` too.
/// An error says that nothing was changed.
pub fn run(
    git: Option<&Recording>,
    forge: &dyn Forge,
    shown: &Plan,
    moves: bool,
    bases: &[String],
) -> Result<Report> {
    let id = shown.pr;
    if !moves {
        return match declined(forge, id) {
            Ok(()) => Ok(Report::ok(vec![format!("Declined #{id}")])),
            Err(NotDone { e, may: false }) => Err(e),
            Err(NotDone { e, may: true }) => Ok(stopped(id, Vec::new(), unanswered(&e))),
        };
    }
    forge.invalidate_cache();
    let now = plan(git.map(|g| &**g), forge, id, bases)?;
    if now != *shown {
        bail!(Changed(format!(
            "#{id} or what stands on it changed since this was shown, so nothing was done; look again"
        )));
    }
    let record = match git {
        Some(git) => Some((git, noted_after(git, &now)?)),
        None => None,
    };

    let (mut done, mut refused) = (Vec::<&Deed>::new(), None);
    for g in &now.goes {
        if let Err(e) = moved(forge, &g.deed) {
            refused = Some((&g.deed, e));
            break;
        }
        done.push(&g.deed);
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
    let ids: Vec<String> = done.iter().map(|d| format!("#{}", d.pr)).collect();
    let mut log: Vec<String> = ids.iter().map(|d| format!("{d} now goes onto {onto}")).collect();
    // What the host has by now is noted whatever came after it.
    let went = |pr: u64| done.iter().any(|d| d.pr == pr);
    let noted = match &record {
        Some((git, records)) => write_down(git, &now, records, &went),
        None => Ok(()),
    };
    let noted = noted.err().map(|e| format!("where they go could not be noted here: {e:#}"));
    let wrong: Vec<String> = refused.into_iter().chain(noted).collect();
    if !wrong.is_empty() {
        return Ok(stopped(id, log, format!("it is still open, as {}", wrong.join(", and "))));
    }
    match declined(forge, id) {
        Ok(()) => {}
        Err(NotDone { e, may: false }) if log.is_empty() => return Err(e),
        Err(NotDone { e, may: false }) => {
            let why = format!("it is still open, as the host did not decline it: {e:#}");
            return Ok(stopped(id, log, why));
        }
        Err(NotDone { e, may: true }) => return Ok(stopped(id, log, unanswered(&e))),
    }
    log.push(format!("Declined #{id}"));
    log.extend(now.links.iter().filter_map(|l| links::told(forge, Some(l), None)));
    Ok(Report::ok(log))
}

fn stopped(id: u64, log: Vec<String>, why: String) -> Report {
    Report::stopped(log, Stopped::at(format!("#{id}"), why, Next::ByHand))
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

fn declined(forge: &dyn Forge, id: u64) -> std::result::Result<(), NotDone> {
    let Err(e) = progress::run(title::decline(id), || forge.decline(id)) else { return Ok(()) };
    let is_declined = || {
        forge.invalidate_pr(id);
        Ok(forge.get_pr(id)?.state != PrState::Open)
    };
    match lost_or(&e, is_declined) {
        Some(true) => Ok(()),
        known => Err(NotDone { e, may: known.is_none() }),
    }
}

fn moved(forge: &dyn Forge, deed: &Deed) -> std::result::Result<(), NotDone> {
    let Err(e) = deed.run(forge, None) else { return Ok(()) };
    match lost_or(&e, || deed.is_done(forge)) {
        Some(true) => Ok(()),
        known => Err(NotDone { e, may: known.is_none() }),
    }
}

struct Noted {
    pr: u64,
    branch: String,
    base: String,
}

/// The base each of them has here afterwards. They keep the commits of the declined one, so those are theirs now, or
/// the next restack would drop them.
fn noted_after(git: &Git, plan: &Plan) -> Result<Vec<Noted>> {
    let store = Store::load(git)?;
    let here = on_it_here(plan, &store);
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
    let noted = |g: &&Goes| -> Result<Noted> {
        let branch = g.deed.branch.clone();
        let tip = tip(&branch).with_context(|| format!("nothing was changed: {branch} could not be read"))?;
        let base = match began(git, &store, (&plan.branch, onto), &tip) {
            Some(base) => base,
            None => git.merge_base(&git.newest(onto), &tip)?,
        };
        Ok(Noted { pr: g.deed.pr, branch, base })
    };
    here.iter().map(noted).collect()
}

fn write_down(git: &Git, plan: &Plan, records: &[Noted], went: &dyn Fn(u64) -> bool) -> Result<()> {
    let mut store = Store::load(git)?;
    let mut names = Vec::new();
    for Noted { branch, base, .. } in records.iter().filter(|n| went(n.pr)) {
        if let Some(t) = store.branches.get_mut(branch).filter(|t| t.parent == plan.branch) {
            t.parent = plan.onto.clone();
            t.base = base.clone();
            names.push(branch.as_str());
        }
    }
    if names.is_empty() {
        return Ok(());
    }
    let go = if names.len() == 1 { "goes" } else { "go" };
    store.save(git, &format!("decline #{}: {} {go} onto {}", plan.pr, and(&names), plan.onto))
}
