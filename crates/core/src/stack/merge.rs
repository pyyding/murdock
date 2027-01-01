use anyhow::{Context, Result, bail};

use std::collections::{BTreeMap, HashMap};

use super::effect::{After, Agreed, Effect, named, open_of};
use super::plan::title;
use super::state::{BranchInfo, BranchState};
use super::{Planned, Store};
pub use crate::config::Commits;
use crate::flow::{Asked, Next, Report, Stopped};
use crate::forge::cache::{as_here, is_unasked};
use crate::forge::rules::Merge;
use crate::forge::unbuilt::{self, BUILDS_START, Newest, Told, Unbuilt, not_older};
use crate::forge::{
    Build, BuildState, Forge, MergeRequest, MergeStrategy, PrState, PullRequest, build_summary, rules,
};
use crate::git::journal::Recording;
use crate::git::{Git, on_origin, twelve};
use crate::progress;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub branch: String,
    pub onto: String,
    pub pr: u64,
    pub lands: Vec<String>,
    pub tip: String,
    pub approvers: Vec<String>,
    /// Who asks for changes on it. The host judges whether that stops a merge.
    pub objectors: Vec<String>,
    pub builds: Vec<Build>,
    /// Whether those are of `tip`, and what a person reads where it has none to go by.
    pub newest: Newest,
    pub title: String,
    pub restacks: Vec<Effect>,
}

impl Step {
    /// What its row says of its builds. An older commit's pass is not one of what merges.
    pub fn builds_said(&self) -> Option<(String, BuildState)> {
        match self.newest.without() {
            Some(why) => Some((why.short().into(), BuildState::Stopped)),
            None => build_summary(&not_older(&self.builds, Some(&self.tip)))
                .filter(|(_, state)| self.newest == Newest::Own || *state == BuildState::Passed),
        }
    }

    /// Whether a build is to be waited for where its files change.
    fn builds(&self) -> bool {
        !self.builds.is_empty() || self.newest.without().is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stop {
    pub branch: String,
    pub why: Why,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    NoPullRequest,
    NotOpen(&'static str),
    HeadChanged,
    State(String),
    Retarget {
        onto: String,
        expected: String,
    },
    Behind {
        onto: String,
    },
    /// A stack the host merges in one request, on a base that moved under it.
    Stale {
        onto: String,
    },
    NoFastForward,
    Build(String),
    Unbuilt(Unbuilt),
    Rules(String),
}

impl Stop {
    pub fn describe(&self) -> String {
        format!("stops at {}: {}", self.branch, self.reason())
    }

    pub fn reason(&self) -> String {
        self.why.describe()
    }
}

impl Why {
    pub fn describe(&self) -> String {
        match self {
            Why::NoPullRequest => "no pull request yet — push it first".to_string(),
            Why::NotOpen(what) => format!("its pull request is {what}"),
            Why::HeadChanged => {
                "the pull request head differs from this checkout; fetch and refresh".to_string()
            }
            Why::State(says) | Why::Build(says) | Why::Rules(says) => says.clone(),
            Why::Unbuilt(why) => why.says().to_string(),
            Why::Retarget { onto, expected } => format!("its pull request goes to {onto}, not to {expected}"),
            Why::Behind { onto } => format!(
                "it does not descend from {onto}, so it cannot fast-forward; allowing the host's rebase merge (Bitbucket: Rebase, fast-forward) lets it land anyway"
            ),
            Why::Stale { onto } => stale(onto),
            Why::NoFastForward => {
                "the repository does not allow fast-forward merges; turn them on in its merge settings"
                    .to_string()
            }
        }
    }
}

/// Two or more that the host merges in one request land on whatever their base is by then. They wait
/// for a restack, so nothing lands that no build saw. One alone the host merges as it does any.
fn stale(onto: &str) -> String {
    format!("{onto} has commits the stack does not; restack onto it, let the builds pass and Merge again")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub trunk: String,
    pub strategy: MergeStrategy,
    pub fallback: Option<MergeStrategy>,
    pub one_request: bool,
    pub note: Option<String>,
    pub steps: Vec<Step>,
    pub stop: Option<Stop>,
    pub waiting: Vec<Waiting>,
    pub strategies_read: bool,
    pub settings: Vec<(&'static str, String)>,
    pub commits: Commits,
    pub stands: BTreeMap<String, String>,
    pub carry: Carry,
    pub rebuilds: std::collections::BTreeSet<String>,
    pub approvals_required: bool,
    /// Where every branch it lands stood when it was read, and every one on top, which is restacked with them. It is
    /// what a yes is a yes to: the look before the first merge, every restack and the sync after go by it.
    pub stood: BTreeMap<String, Stood>,
    /// The bases among what it lands, which no merge deletes.
    pub stay: std::collections::BTreeSet<String>,
    /// The person keeps every branch it lands, here and on the host.
    pub keep: bool,
    /// The worktrees that go with what lands, each named to the person.
    pub trees: Vec<std::path::PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stood {
    here: Option<String>,
    on_origin: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Carry {
    Off,
    UpToDate { post: bool },
    Behind { post: bool },
    Cannot(String),
}

impl Carry {
    pub fn carries(&self) -> bool {
        matches!(self, Carry::UpToDate { .. } | Carry::Behind { .. })
    }

    pub fn posts(&self) -> bool {
        matches!(self, Carry::UpToDate { post: true } | Carry::Behind { post: true })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Open,
    Next,
    Building(std::time::Duration),
    Merging,
    Merged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub branch: String,
    pub pr: Option<u64>,
    pub why: Option<Why>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// Where each was here. One at origin alone comes here as it is there.
    pub fn tips(&self) -> impl Iterator<Item = (String, String)> + '_ {
        let at = |s: &Stood| s.here.clone().or_else(|| s.on_origin.clone());
        self.stood.iter().filter_map(move |(b, s)| Some((b.clone(), at(s)?)))
    }

    /// The words the host is sent for the commit, where it makes one of the pull request.
    pub fn message(&self, step: &Step) -> Option<String> {
        let squashes = self.strategy == MergeStrategy::Squash && !self.one_request;
        squashes.then(|| format!("{} (pull request #{})", step.title, step.pr))
    }

    pub fn retargets(&self, step: &Step) -> Option<Effect> {
        (!self.one_request && step.onto != self.trunk).then(|| Effect::Retarget {
            pr: step.pr,
            branch: step.branch.clone(),
            from: step.onto.clone(),
            to: self.trunk.clone(),
        })
    }

    pub fn before_said(&self, step: &Step) -> Option<String> {
        let (mut up, mut here) = (Vec::new(), Vec::new());
        for e in &step.restacks {
            if let Effect::Restack { pr, branch, pushed } = e {
                if *pushed { &mut up } else { &mut here }.push((branch.as_str(), named(*pr, branch)));
            }
        }
        let first = self.steps.first().is_some_and(|s| s.branch == step.branch);
        let built = |s: &Step| s.builds() && up.iter().any(|(b, _)| *b == s.branch);
        let then = if first && matches!(self.carry, Carry::Behind { .. }) {
            match self.steps.iter().filter(|s| built(s)).count() {
                0 => String::new(),
                1 => ", then wait for its builds".into(),
                _ => ", then wait for their builds, once".into(),
            }
        } else if !built(step) {
            String::new()
        } else if self.carry.carries() && !self.rebuilds.contains(&step.branch) {
            format!(
                " — #{}'s files unchanged from the build that passed: merging without rebuilding",
                step.pr
            )
        } else {
            format!(", then wait for #{}'s builds", step.pr)
        };
        let and =
            |of: &[(&str, String)]| crate::text::and(&of.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>());
        let pushes = format!("restack and push {}{then}", and(&up));
        let stays = format!("restack {} here", and(&here));
        let what = match (up.is_empty(), here.is_empty()) {
            (true, true) => return None,
            (false, true) => pushes,
            (true, false) => stays,
            (false, false) => format!("{stays}, and {pushes}"),
        };
        Some(format!("Before #{} merges: {what}", step.pr))
    }

    /// What a person reads before they merge any of it anyway (`unbuilt::ANYWAY`).
    pub fn unbuilt_said(&self) -> Option<String> {
        let of = |why: Unbuilt| {
            let with = self.steps.iter().filter(|s| s.newest.without() == Some(why));
            let ids: Vec<String> = with.map(|s| format!("#{}", s.pr)).collect();
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            (!ids.is_empty()).then(|| format!("{}: {}", crate::text::and(&ids), why.says()))
        };
        let all: Vec<String> = [Unbuilt::Quiet, Unbuilt::Unread].into_iter().filter_map(of).collect();
        (!all.is_empty()).then(|| all.join(". "))
    }

    pub fn titles(&self) -> Vec<String> {
        let mut all = Vec::new();
        let mut pending: Vec<&str> = Vec::new();
        for (i, s) in self.steps.iter().enumerate() {
            if s.onto != self.trunk {
                all.push(title::retarget(s.pr, &self.trunk));
            }
            let pushed: Vec<&str> = s
                .restacks
                .iter()
                .filter(|e| matches!(e, Effect::Restack { pushed: true, .. }))
                .filter_map(Effect::restacks)
                .collect();
            if !pushed.is_empty() {
                all.push(title::replay(&s.branch, &self.trunk));
                all.push(title::upload_as(&[], &pushed));
                if i == 0 && matches!(self.carry, Carry::Behind { .. }) {
                    let waits = self.steps.iter().filter(|x| pushed.contains(&&*x.branch));
                    all.extend(waits.filter(|x| x.builds()).map(|x| title::wait_builds(x.pr)));
                } else {
                    pending.extend(pushed.iter().filter(|b| self.steps.iter().any(|x| x.branch == **b)));
                }
            }
            if let Some(at) = pending.iter().position(|b| *b == s.branch) {
                pending.remove(at);
                if s.builds() {
                    all.push(if self.carry.carries() && !self.rebuilds.contains(&s.branch) {
                        title::carry(s.pr)
                    } else {
                        title::wait_builds(s.pr)
                    });
                }
            }
            all.push(title::merge_pr(s.pr, &self.trunk));
        }
        all
    }

    pub fn carry_said(&self) -> Option<String> {
        let trunk = &self.trunk;
        let moves = format!("If somebody lands on {trunk} meanwhile, what lands after it builds first.");
        match &self.carry {
            Carry::Off => None,
            Carry::UpToDate { .. } => Some(format!(
                "Up to date with {trunk}: files unchanged from the build that passed, merging without rebuilding{}. {moves}",
                self.rebuilds_said()
            )),
            Carry::Behind { .. } => Some(format!(
                "Behind {trunk}: one build round first, then merging without rebuilding. {moves}{}",
                self.approvals_said()
            )),
            Carry::Cannot(why) => Some(format!("Restacked pull requests build again: {why}.")),
        }
    }

    fn rebuilds_said(&self) -> String {
        let ids: Vec<String> = self
            .steps
            .iter()
            .filter(|s| self.rebuilds.contains(&s.branch) && s.builds())
            .map(|s| format!("#{}", s.pr))
            .collect();
        match ids.len() {
            0 => String::new(),
            1 => format!(", except {}, whose files change: it builds", ids[0]),
            _ => format!(
                ", except {}, whose files change: they build",
                crate::text::and(&ids.iter().map(String::as_str).collect::<Vec<_>>())
            ),
        }
    }

    fn approvals_said(&self) -> String {
        if self.approvals_required && self.steps.iter().any(|s| !s.approvers.is_empty()) {
            format!(
                " Every pull request is pushed again first: where {} resets approvals on a push, the run stops at the first that lost them.",
                self.trunk
            )
        } else {
            String::new()
        }
    }

    pub fn stages(&self, ran: &[progress::Step], report: Option<&Report>) -> Vec<Stage> {
        use progress::State;
        if let Some(report) = report {
            let landed = self.landed(report);
            return (0..self.steps.len())
                .map(|i| if i < landed { Stage::Merged } else { Stage::Open })
                .collect();
        }
        let last = |title: String| ran.iter().rev().find(|s| s.title == title);
        let asked = |s: &Step| last(title::merge_pr(s.pr, &self.trunk)).map(|s| s.state);
        if self.one_request {
            let top = self.steps.last().and_then(asked);
            let all =
                if matches!(top, Some(State::Running | State::Done)) { Stage::Merging } else { Stage::Open };
            return vec![all; self.steps.len()];
        }
        let building = |s: &Step| {
            let wait = last(title::wait_builds(s.pr)).filter(|w| w.state == State::Running)?;
            Some(Stage::Building(wait.elapsed()))
        };
        let mut turn = true;
        let stage = |s: &Step| match asked(s) {
            Some(State::Done) => Stage::Merged,
            Some(State::Running) => Stage::Merging,
            _ => {
                let open = if std::mem::take(&mut turn) { Stage::Next } else { Stage::Open };
                building(s).unwrap_or(open)
            }
        };
        self.steps.iter().map(stage).collect()
    }

    pub fn rewrites<'a>(&'a self, after: &'a After) -> Vec<&'a str> {
        let mut all: Vec<&str> = Vec::new();
        for b in
            self.steps.iter().flat_map(|s| &s.restacks).chain(&after.effects).filter_map(Effect::restacks)
        {
            if !all.contains(&b) {
                all.push(b);
            }
        }
        all
    }

    pub fn promise(&self, after: &After) -> String {
        let n: usize = self.steps.iter().map(|s| s.lands.len()).sum();
        let (trunk, s) = (&self.trunk, crate::text::plural(n));
        let gets = match self.strategy {
            MergeStrategy::FastForward if self.fallback.is_some() => format!(
                "{trunk} gets the {n} commit{s} as written, or made again by the host if {trunk} moves meanwhile."
            ),
            MergeStrategy::FastForward => format!("{trunk} gets the {n} commit{s} as written."),
            MergeStrategy::Rebase => {
                format!("{trunk} gets the {n} commit{s}, made again on top of it by the host.")
            }
            MergeStrategy::Squash => match self.steps.len() {
                1 => format!("{trunk} gets 1 new commit."),
                n => format!("{trunk} gets {n} new commits, one for each pull request."),
            },
            MergeStrategy::MergeCommit => {
                format!("{trunk} gets the {n} commit{s} as written, and a merge commit.")
            }
        };
        let moved = self.rewrites(after);
        let rewritten = match moved.as_slice() {
            [] => format!("{gets} No branch is rewritten."),
            [one] => format!("{gets} {one} is rewritten on the way."),
            all => format!("{gets} {} are rewritten on the way.", crate::text::and(all)),
        };
        match self.carry_said() {
            Some(carry) => format!("{rewritten} {carry}"),
            None => rewritten,
        }
    }

    pub fn chain_len(&self) -> usize {
        self.steps.len() + usize::from(self.stop.is_some()) + self.waiting.len()
    }

    pub fn landed(&self, report: &Report) -> usize {
        match &report.stopped {
            None => self.steps.len(),
            Some(stop) => {
                stop.at.as_deref().and_then(|at| self.steps.iter().position(|s| s.branch == at)).unwrap_or(0)
            }
        }
    }
}

pub fn chain(infos: &[BranchInfo], target: &str) -> Vec<String> {
    let mut chain = vec![target.to_string()];
    let mut cur = target;
    while let Some(parent) = row_of(infos, cur).and_then(|i| i.parent.as_deref()) {
        let live = row_of(infos, parent).is_some_and(|i| i.state != BranchState::Merged && !i.base);
        if !live || chain.iter().any(|b| b == parent) {
            break;
        }
        chain.push(parent.to_string());
        cur = parent;
    }
    chain.reverse();
    chain
}

/// Whether the branch here of that name is the one `pr` is from: another may have the name.
pub fn stands_for(infos: &[BranchInfo], pr: &PullRequest) -> bool {
    row_of(infos, &pr.source_branch).and_then(|i| i.pr.as_ref()).is_some_and(|p| p.id == pr.id)
}

/// What merges with `pr`.
pub fn chain_of(infos: &[BranchInfo], pr: &PullRequest) -> Vec<String> {
    match stands_for(infos, pr) {
        true => chain(infos, &pr.source_branch),
        false => Vec::new(),
    }
}

pub fn whole(infos: &[BranchInfo], branch: &str) -> Vec<String> {
    whole_of(infos, branch, &|i| super::links::open(i).is_some())
}

/// The same by which of them have a pull request open, or will.
pub(super) fn whole_of(
    infos: &[BranchInfo],
    branch: &str,
    open: &dyn Fn(&BranchInfo) -> bool,
) -> Vec<String> {
    let mut speaks: HashMap<&str, &BranchInfo> = HashMap::new();
    for i in infos {
        speaks.entry(&i.branch).and_modify(|held| *held = speaker(held, i)).or_insert(i);
    }
    let rows: Vec<&BranchInfo> =
        infos.iter().filter(|i| std::ptr::eq(speaks[i.branch.as_str()], *i)).collect();
    let line = super::offers::stack_line(&rows, branch);
    let here = line.iter().position(|i| i.branch == branch).unwrap_or(line.len());
    let links = line[here..].windows(2).take_while(|w| open(w[1]));
    let top = links.last().map_or(branch, |w| &w[1].branch);
    let all = chain(infos, top);
    if all.iter().any(|b| b == branch) { all } else { chain(infos, branch) }
}

pub fn row_of<'a>(infos: &'a [BranchInfo], branch: &str) -> Option<&'a BranchInfo> {
    infos.iter().filter(|i| i.branch == branch).reduce(speaker)
}

fn speaker<'a>(held: &'a BranchInfo, next: &'a BranchInfo) -> &'a BranchInfo {
    let over = |i: &BranchInfo| matches!(i.state, BranchState::Merged | BranchState::Declined);
    if over(held) && !over(next) { next } else { held }
}

pub fn landing(infos: &[BranchInfo], chain: &[String], trunk: String) -> String {
    let mut at = chain.first().and_then(|b| row_of(infos, b));
    for _ in 0..=infos.len() {
        let Some(parent) = at.and_then(|i| i.parent.clone()) else { break };
        match row_of(infos, &parent) {
            Some(under) if !under.base => at = Some(under),
            _ => return parent,
        }
    }
    trunk
}

/// A local base can split a group that was linked on GitHub before the edit.
pub fn crosses_base(infos: &[BranchInfo], bottom: &PullRequest, base: &str) -> Option<String> {
    let group = bottom.stack.as_ref()?.number;
    let under = row_of(infos, base)?.pr.as_ref()?;
    (under.state == PrState::Open && under.stack.as_ref()?.number == group).then(|| {
        format!("GitHub stack {group} includes #{} from {base} to {}. Run `gh stack unstack {group}` before merging into {base}.", under.id, under.destination_branch)
    })
}

pub fn plan(git: &Git, forge: &dyn Forge, infos: &[BranchInfo], target: &str) -> Result<Plan> {
    plan_as(git, forge, infos, target, Commits::Every)
}

/// Setup previews the same choice the plan makes once the host has answered.
pub fn merge_method(native: bool, offered: &[MergeStrategy], commits: Commits) -> MergeStrategy {
    use MergeStrategy::{FastForward, MergeCommit, Rebase, Squash};
    if native {
        [Rebase, Squash, MergeCommit].into_iter().find(|s| offered.contains(s)).unwrap_or(FastForward)
    } else if commits == Commits::One && offered.contains(&Squash) {
        Squash
    } else if !offered.contains(&FastForward) && offered.contains(&Rebase) {
        Rebase
    } else {
        FastForward
    }
}

pub fn plan_as(
    git: &Git,
    forge: &dyn Forge,
    infos: &[BranchInfo],
    target: &str,
    commits: Commits,
) -> Result<Plan> {
    let store = Store::load(git)?;
    let chain = chain(infos, target);
    let trunk = landing(infos, &chain, git.trunk()?);

    forge.warm();
    let caps = forge.capabilities();
    let live =
        |b: &String| row_of(infos, b).filter(|i| i.state != BranchState::Merged).map(|i| i.pr.as_ref());
    let first = chain.iter().filter_map(|b| row_of(infos, b)).find(|i| i.state != BranchState::Merged);
    let bottom = first.and_then(|i| i.pr.as_ref()).filter(|p| p.state == PrState::Open);
    let keep = super::bases::Keep::of(git, forge)?;
    let crosses = bottom.filter(|_| caps.merges_stacks).and_then(|p| crosses_base(infos, p, &trunk));
    let read = || bottom.and_then(|pr| rules::read(forge, pr));
    let (rules, looked) = match crosses {
        // It stops at that, so nothing else is asked.
        Some(_) => (read(), None),
        None => {
            // None where the rows alone say that it stops there.
            let may = |i: &&BranchInfo| refuses(&i.state).is_none() || only_behind(&i.state).is_some();
            let merges = first.filter(may).and(bottom).filter(|p| p.destination_branch == trunk);
            let look = || look_at_builds(git, forge, infos, &chain, merges.is_some());
            let bases = || keep.ask_ahead(infos, merges.iter().map(|p| p.source_branch.as_str()));
            let ask = as_here(|| crate::work::beside("bases", as_here(bases), look).0);
            crate::work::beside("builds", ask, read)
        }
    };
    let offered = rules::offered(forge, rules.as_ref());
    let rebase = offered.contains(&MergeStrategy::Rebase);
    let mut strategy = merge_method(caps.merges_stacks, &offered, commits);
    let squash = strategy == MergeStrategy::Squash;
    let mut plan = Plan {
        trunk: trunk.clone(),
        strategy,
        fallback: (strategy == MergeStrategy::FastForward && rebase).then_some(MergeStrategy::Rebase),
        note: None,
        one_request: caps.merges_stacks && strategy != MergeStrategy::FastForward,
        steps: Vec::new(),
        stop: None,
        waiting: Vec::new(),
        strategies_read: caps.strategies_read || rules.as_ref().is_some_and(|r| r.strategies.is_some()),
        settings: forge.settings_links(),
        commits: if squash { Commits::One } else { Commits::Every },
        stands: BTreeMap::new(),
        carry: Carry::Off,
        rebuilds: Default::default(),
        approvals_required: false,
        stood: BTreeMap::new(),
        stay: Default::default(),
        keep: false,
        trees: Vec::new(),
    };
    if plan.one_request
        && let Some(reason) = crosses
    {
        plan.stop = Some(Stop { branch: chain[0].clone(), why: Why::State(reason) });
        plan.waiting = waiting(forge, chain.into_iter(), &trunk, infos, &[]);
        return Ok(plan);
    }
    let several = chain.iter().filter(|b| live(b).is_some()).count() > 1;
    let mut onto_ref = trunk_ref(git, &trunk, &chain);
    let mut chain = chain.into_iter();
    if !offered.contains(&strategy) {
        let branch = chain.next().unwrap_or_else(|| target.to_string());
        let below = branch.clone();
        plan.stop = Some(Stop { branch, why: Why::NoFastForward });
        plan.waiting = waiting(forge, chain, &below, infos, &[]);
        return Ok(plan);
    }

    let looked = looked.unwrap_or_default();
    let mut onto = trunk.clone();
    let mut rehearsal = match strategy {
        MergeStrategy::Squash if !plan.one_request => Rehearsal::new(git, forge, infos, &trunk)?,
        _ => None,
    };
    for branch in chain.by_ref() {
        let Some(info) = row_of(infos, &branch) else {
            plan.stop = Some(Stop { branch, why: Why::NoPullRequest });
            break;
        };
        if info.state == BranchState::Merged {
            continue;
        }
        if let Some(why) = lacks_fold(git, &store, &branch) {
            plan.stop = Some(Stop { branch, why: Why::State(why) });
            break;
        }
        let host_lands_it = only_behind(&info.state).is_some()
            && match plan.one_request {
                true => !several,
                false => plan.fallback == Some(MergeStrategy::Rebase) || strategy == MergeStrategy::Squash,
            };
        if let Some(moved) = only_behind(&info.state)
            && !host_lands_it
        {
            let onto = moved.to_string();
            let why = if plan.one_request { Why::Stale { onto } } else { Why::Behind { onto } };
            plan.stop = Some(Stop { branch, why });
            break;
        }
        if let Some(why) = refuses(&info.state).filter(|_| !host_lands_it) {
            plan.stop = Some(Stop { branch, why });
            break;
        }
        let Some(pr) = info.pr.as_ref().filter(|p| p.state == PrState::Open) else {
            plan.stop = Some(Stop { branch, why: Why::NoPullRequest });
            break;
        };
        if pr.destination_branch != onto {
            let why = Why::Retarget { onto: pr.destination_branch.clone(), expected: onto.clone() };
            plan.stop = Some(Stop { branch, why });
            break;
        }
        let remote_ref = on_origin(&branch);
        let local = git.rev_parse(&branch).ok();
        let remote = git.rev_parse(&remote_ref).ok();
        let matches_head =
            |tip: &str| pr.source_commit.as_deref().is_none_or(|head| crate::git::same_commit(head, tip));
        let source = match (local.as_ref(), remote.as_ref()) {
            (Some(tip), _) if matches_head(tip) => Some((branch.as_str(), tip.as_str())),
            (_, Some(tip)) if pr.source_commit.is_some() && matches_head(tip) => {
                Some((remote_ref.as_str(), tip.as_str()))
            }
            _ => None,
        };
        let Some((source_ref, tip)) = source else {
            plan.stop = Some(Stop { branch, why: Why::HeadChanged });
            break;
        };
        if strategy == MergeStrategy::FastForward && !git.is_ancestor(&onto_ref, source_ref) {
            if plan.fallback == Some(MergeStrategy::Rebase) {
                strategy = MergeStrategy::Rebase;
                plan.strategy = strategy;
                plan.note =
                    Some(format!("{onto} has moved under the stack; the host rebases each one onto it"));
            } else {
                plan.stop = Some(Stop { branch, why: Why::Behind { onto: onto.clone() } });
                break;
            }
        }
        // A head that a cut-off run pushed with CI skipped is judged below.
        let marked = caps.skip_ci.is_some() && skips_ci(git, tip);
        let (builds, newest) = match looked.iter().find(|(id, at, _)| *id == pr.id && at == tip) {
            _ if marked => {
                let listed = forge.builds(pr.id).with_context(|| format!("reading #{}'s builds", pr.id))?;
                (listed, Newest::Own)
            }
            Some((.., found)) => found.clone(),
            None => unbuilt::look(Some(git), forge, pr, tip),
        };
        if newest == Newest::Without(Unbuilt::Soon) {
            plan.stop = Some(Stop { branch, why: Why::Unbuilt(Unbuilt::Soon) });
            break;
        }
        // An earlier commit's failed or running build counts as little as its pass.
        let own = build_summary(&not_older(&builds, Some(tip))).filter(|_| newest == Newest::Own);
        if let Some((says, _)) = own.filter(|(_, state)| *state != BuildState::Passed) {
            plan.stop = Some(Stop { branch, why: Why::Build(says) });
            break;
        }
        // A head a cut-off run pushed with CI skipped, and said no build on. No build will ever start
        // there, so the missing one stops no plan: the run pushes the head again and waits for it
        // (`Ready::make`). The pull request's own list may still show the builds of earlier heads.
        let unbuilt = marked
            && !Noted::all(git).iter().any(|noted| noted.names(&[pr.id]))
            && forge
                .commit_builds(pr.id, tip)
                .with_context(|| format!("reading #{}'s builds", pr.id))?
                .is_empty();
        if unbuilt {
            let says = format!("#{}'s head skips CI and has no build: it is pushed again, and builds", pr.id);
            plan.note = Some(plan.note.map_or(says.clone(), |n| format!("{n}. {says}")));
        }
        if let Some(rules) = rules.as_ref().filter(|_| plan.steps.is_empty()) {
            let mut rules = rules.clone();
            rules.checks.retain(|c| !(unbuilt && c.rule == rules::Rule::Builds));
            if let Some(says) = rules.stops() {
                plan.stop = Some(Stop { branch, why: Why::Rules(says) });
                break;
            }
            if let Some(says) = rules.over() {
                let over = format!("This goes over the branch's rules. {says}");
                plan.note = Some(plan.note.map_or(over.clone(), |n| format!("{over}. {n}")));
            }
        }
        let under = plan.steps.last().map(|prev| {
            rehearsal
                .as_ref()
                .and_then(|r| r.moved.get(&prev.branch).cloned())
                .unwrap_or_else(|| prev.tip.clone())
        });
        let restacks = match rehearsal
            .as_mut()
            .map(|r| r.squash(git, infos, &branch, tip, under.as_deref(), Cause::Clash))
            .transpose()?
        {
            Some(Err(why)) => {
                plan.stop = Some(Stop { branch, why: Why::State(why.to_string()) });
                break;
            }
            restacks => restacks.and_then(Result::ok).unwrap_or_default(),
        };
        let lands = git.subjects(&onto_ref, source_ref).unwrap_or_default();
        let named = |who: Vec<&str>| who.into_iter().map(str::to_string).collect();
        let (approvers, objectors) = (named(pr.approvers()), named(pr.objectors()));
        plan.steps.push(Step {
            branch: branch.clone(),
            onto: onto.clone(),
            pr: pr.id,
            lands,
            tip: tip.to_string(),
            approvers,
            objectors,
            builds,
            newest,
            title: pr.title.clone(),
            restacks,
        });
        onto_ref = source_ref.to_string();
        onto = branch;
    }
    if let Some(r) = &rehearsal {
        for (branch, to) in &r.moved {
            let from = r.stands.get(branch);
            let same = from.is_some_and(|f| git.tree_of(f).ok() == git.tree_of(to).ok());
            let own = |s: &Step| s.branch != *branch || s.newest == Newest::Own;
            if !same || !plan.steps.iter().all(own) {
                plan.rebuilds.insert(branch.clone());
            }
        }
    }
    plan.stands = rehearsal.map(|r| r.stands).unwrap_or_default();
    let behind = plan
        .steps
        .first()
        .is_some_and(|first| trunk_tip(git, &trunk).is_ok_and(|at| !git.is_ancestor(&at, &first.tip)));
    plan.carry = carry_of(&caps, rules.as_ref(), &plan, behind);
    plan.approvals_required =
        rules.as_ref().is_some_and(|r| r.checks.iter().any(|c| c.rule == rules::Rule::Approvals));
    let below = plan.stop.as_ref().map(|s| s.branch.clone()).unwrap_or_default();
    let mut rest = waiting(forge, chain, &below, infos, &looked);
    if matches!(plan.carry, Carry::Behind { .. }) {
        let before = (plan.steps.clone(), std::mem::take(&mut plan.stands));
        match restack_first(git, forge, infos, &mut plan)? {
            Round::Planned => plan.rebuilds.clear(),
            Round::BottomConflicts(why) => {
                let mut held: Vec<Waiting> = plan
                    .steps
                    .drain(..)
                    .skip(1)
                    .map(|s| Waiting { branch: s.branch, pr: Some(s.pr), why: None })
                    .collect();
                let bottom = before.0[0].branch.clone();
                if let Some(stop) = plan.stop.take() {
                    let pr = row_of(infos, &stop.branch).and_then(|i| i.pr.as_ref()).map(|p| p.id);
                    held.push(Waiting { branch: stop.branch, pr, why: Some(stop.why) });
                }
                held.append(&mut rest);
                rest = held;
                plan.stop = Some(Stop { branch: bottom, why: Why::State(why) });
                plan.stands.clear();
                plan.carry = Carry::Off;
            }
            Round::Cannot(why) => {
                (plan.steps, plan.stands) = before;
                plan.carry = Carry::Cannot(why);
            }
        }
    }
    plan.waiting = rest;
    let at = |b: &String| Stood { here: tip_here(git, b), on_origin: git.remote_tip("origin", b) };
    let open = forge.list_open_prs()?;
    plan.stood = moved_with(git, forge, &open, &plan)?.iter().map(|b| (b.clone(), at(b))).collect();
    keep.ask_ahead(infos, plan.steps.iter().map(|s| s.branch.as_str()));
    let stays = plan.steps.iter().filter(|s| keep.why_of(infos, &s.branch, Some(s.pr)).is_some());
    plan.stay = stays.map(|s| s.branch.clone()).collect();
    Ok(plan)
}

/// What `unbuilt::look` found for a pull request at a commit.
type Looked = (u64, String, (Vec<Build>, Newest));

/// The builds of all of a stack, side by side. Of one alone where it `merges` as far as is known, and its head was not
/// pushed with CI skipped, which is judged by other builds.
fn look_at_builds(
    git: &Git,
    forge: &dyn Forge,
    infos: &[BranchInfo],
    chain: &[String],
    merges: bool,
) -> Vec<Looked> {
    if is_unasked() {
        return Vec::new();
    }
    let of = |b: &String| {
        let info = row_of(infos, b).filter(|i| i.state != BranchState::Merged)?;
        let pr = info.pr.as_ref().filter(|p| p.state == PrState::Open)?;
        // Where the host names no commit the plan goes by the branch as it is here.
        let tip = pr.source_commit.as_deref().map_or_else(|| git.rev_parse(b), |at| git.commit_id(at));
        Some((pr, tip.ok()?))
    };
    let all: Vec<(&PullRequest, String)> = chain.iter().filter_map(of).collect();
    if let [(_, tip)] = &all[..]
        && (!merges || (forge.capabilities().skip_ci.is_some() && skips_ci(git, tip)))
    {
        return Vec::new();
    }
    crate::work::each("builds", 8, &all, |(pr, tip)| {
        (pr.id, tip.clone(), unbuilt::look(Some(git), forge, pr, tip))
    })
    .into_iter()
    .filter_map(Result::ok)
    .collect()
}

/// Why `branch` may not merge yet: what sits on it has a fold that would not go in with it.
fn lacks_fold(git: &Git, store: &Store, branch: &str) -> Option<String> {
    let n = super::waits_for(git, store, branch).filter(|n| !super::has_there(git, branch, n))?;
    Some(super::waits_says(git, branch, n))
}

fn trunk_ref(git: &Git, trunk: &str, chain: &[String]) -> String {
    let origin = on_origin(trunk);
    let stack_here = chain.iter().all(|b| git.rev_parse(b).is_ok());
    match git.rev_parse(&origin) {
        Ok(_) if !stack_here || git.is_ancestor(trunk, &origin) => origin,
        _ => trunk.to_string(),
    }
}

fn trunk_tip(git: &Git, trunk: &str) -> Result<String> {
    git.rev_parse(&on_origin(trunk)).or_else(|_| git.rev_parse(trunk))
}

fn carry_of(
    caps: &crate::forge::Capabilities,
    rules: Option<&rules::MergeRules>,
    plan: &Plan,
    behind: bool,
) -> Carry {
    let restacked = plan
        .steps
        .iter()
        .flat_map(|s| &s.restacks)
        .any(|e| matches!(e, Effect::Restack { pushed: true, .. }));
    let built = plan.steps.iter().any(|s| !s.builds.is_empty());
    if plan.strategy != MergeStrategy::Squash
        || plan.one_request
        || caps.skip_ci.is_none()
        || !restacked
        || !built
    {
        return Carry::Off;
    }
    let Some(rules) = rules else {
        return Carry::Cannot(format!(
            "what {} requires before a merge could not be read, so whether a build said on a new commit would meet it is not known",
            plan.trunk
        ));
    };
    let post = rules.checks.iter().any(|c| c.rule == rules::Rule::Builds);
    if behind { Carry::Behind { post } } else { Carry::UpToDate { post } }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cause {
    Clash,
    Behind,
}

enum Blocked {
    Conflicts,
    Why(String),
}

impl std::fmt::Display for Blocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Blocked::Conflicts => f.write_str("it conflicts with what changed under it; restack it first"),
            Blocked::Why(why) => f.write_str(why),
        }
    }
}

enum Round {
    Planned,
    BottomConflicts(String),
    Cannot(String),
}

fn restack_first(git: &Git, forge: &dyn Forge, infos: &[BranchInfo], plan: &mut Plan) -> Result<Round> {
    let Some(mut rehearsal) = Rehearsal::new(git, forge, infos, &plan.trunk)? else {
        return Ok(Round::Planned);
    };
    let mut under: Option<String> = None;
    for (i, step) in plan.steps.iter_mut().enumerate() {
        let tip = step.tip.clone();
        let cause = if i == 0 { Cause::Behind } else { Cause::Clash };
        let squashed = rehearsal.squash(git, infos, &step.branch, &tip, under.as_deref(), cause)?;
        under = Some(rehearsal.moved.get(&step.branch).cloned().unwrap_or_else(|| step.tip.clone()));
        match squashed {
            Ok(restacks) => step.restacks = restacks,
            Err(why) => {
                let said = format!("restacking the stack onto {} first: {why}", plan.trunk);
                return Ok(match why {
                    Blocked::Conflicts if i == 0 => Round::BottomConflicts(said),
                    _ => Round::Cannot(said),
                });
            }
        }
    }
    plan.stands = rehearsal.stands;
    Ok(Round::Planned)
}

struct Rehearsal {
    trunk: String,
    store: Store,
    moved: HashMap<String, String>,
    stands: BTreeMap<String, String>,
    /// What a restack would take the last copy of something off.
    last: BTreeMap<String, super::alone::Last>,
}

impl Rehearsal {
    fn new(git: &Git, forge: &dyn Forge, infos: &[BranchInfo], trunk: &str) -> Result<Option<Self>> {
        let Ok(at) = trunk_tip(git, trunk) else { return Ok(None) };
        let mut store = Store::load(git)?;
        super::as_open(git, forge, &mut store, &open_of(infos))?;
        let all = store.topological();
        let last = super::alone::last_of((git, trunk), forge, &store, &all, &Default::default())?.last;
        Ok(Some(Rehearsal { trunk: at, store, moved: HashMap::new(), stands: BTreeMap::new(), last }))
    }

    fn squash(
        &mut self,
        git: &Git,
        infos: &[BranchInfo],
        branch: &str,
        tip: &str,
        under: Option<&str>,
        cause: Cause,
    ) -> Result<std::result::Result<Vec<Effect>, Blocked>> {
        let open = |b: &str| row_of(infos, b)?.pr.as_ref().filter(|p| p.state == PrState::Open);
        let mine = |b: &str| open(b).is_some_and(|p| p.author_is_me);
        let more =
            || Blocked::Why("it has commits here that its pull request does not; push them first".into());
        let moved = self.moved.get(branch).cloned();
        if moved.is_some() && self.stands.get(branch).is_some_and(|at| at != tip) {
            return Ok(Err(more()));
        }
        if moved.is_some() && !mine(branch) {
            let why = "what it sits on is restacked first, and only its author can restack it";
            return Ok(Err(Blocked::Why(why.into())));
        }
        let head = tip;
        let tip = moved.unwrap_or_else(|| tip.to_string());
        let mut drops = false;
        if cause == Cause::Clash
            && let Some(made) = git.squash_onto(&self.trunk, &tip)?
        {
            drops = match under {
                Some(under) => git.squash_drops(&self.trunk, &git.rev_parse(under)?, &tip)?,
                None => false,
            };
            if !drops {
                self.trunk = made;
                return Ok(Ok(Vec::new()));
            }
        }
        let clashes: &str = if cause == Cause::Behind {
            "it does not sit on trunk"
        } else if drops {
            "it puts back lines the one under it changed, which the host's squash would lose"
        } else {
            "it edits lines that were changed under it"
        };
        if !mine(branch) {
            return Ok(Err(Blocked::Why(format!("{clashes}, and only its author can restack it"))));
        }
        let Some(t) = self.store.branches.get_mut(branch).filter(|_| git.branch_exists(branch)) else {
            return Ok(Err(Blocked::Why(format!("{clashes}, and it is not here to restack"))));
        };
        t.parent = self.trunk.clone();
        let mut order = vec![branch.to_string()];
        order.extend(self.store.descendants(branch));
        let mut look = super::known(git, None, &order)?;
        look.knows(infos.iter().filter_map(|i| i.pr.as_ref()).filter(|p| p.state == PrState::Open));
        let left = super::may_move(git, &self.store, &order, &look, None)?.left;
        if !left.is_empty() {
            return Ok(Err(Blocked::Why(format!("{clashes}. {}", super::left_reason(&left, "Merge")))));
        }
        if let Some((b, last)) = order.iter().find_map(|b| self.last.get_key_value(b)) {
            let why = super::said::has_the_last(git, b, last).says;
            return Ok(Err(Blocked::Why(format!("{clashes}. {why}"))));
        }
        let planned = progress::unseen(|| {
            super::restack_in_memory(git, &self.store, &order, self.moved.clone(), &super::no_marks)
        })?;
        let (moves, bases) = match planned {
            Planned::Moves(moves, bases) => (moves, bases),
            Planned::Stop(super::Restacked::Conflict(c)) if cause == Cause::Behind && c.branch != branch => {
                return Ok(Err(Blocked::Why(format!(
                    "{}, stacked on it, conflicts with {}",
                    c.branch, c.parent
                ))));
            }
            Planned::Stop(_) => return Ok(Err(Blocked::Conflicts)),
        };
        for (b, base, _) in bases {
            if let Some(t) = self.store.branches.get_mut(&b) {
                t.base = base;
            }
        }
        let restacks = moves
            .iter()
            .map(|m| Effect::Restack {
                pr: open(&m.branch).map(|p| p.id),
                pushed: mine(&m.branch),
                branch: m.branch.clone(),
            })
            .collect();
        for m in &moves {
            self.stands.entry(m.branch.clone()).or_insert_with(|| m.from.clone());
        }
        if self.stands.get(branch).is_some_and(|at| at != head) {
            return Ok(Err(more()));
        }
        self.moved.extend(moves.into_iter().map(|m| (m.branch, m.to)));
        let tip = self.moved.get(branch).cloned().unwrap_or(tip);
        Ok(match git.squash_onto(&self.trunk, &tip)? {
            Some(made) => {
                self.trunk = made;
                Ok(restacks)
            }
            None => Err(Blocked::Conflicts),
        })
    }
}

fn waiting(
    forge: &dyn Forge,
    rest: impl Iterator<Item = String>,
    below: &str,
    infos: &[BranchInfo],
    looked: &[Looked],
) -> Vec<Waiting> {
    let mut under = below.to_string();
    rest.map(|branch| {
        let info = row_of(infos, &branch);
        let pr = info.and_then(|i| i.pr.as_ref());
        let why = match (info, pr) {
            (Some(info), Some(pr)) => refuses(&info.state)
                .or_else(|| (pr.state != PrState::Open).then_some(Why::NotOpen("not open")))
                .or_else(|| {
                    (pr.destination_branch != under).then(|| Why::Retarget {
                        onto: pr.destination_branch.clone(),
                        expected: under.clone(),
                    })
                })
                .or_else(|| {
                    let builds = match looked.iter().find(|(id, ..)| *id == pr.id) {
                        Some((.., (_, Newest::Without(Unbuilt::Soon)))) => {
                            return Some(Why::Unbuilt(Unbuilt::Soon));
                        }
                        Some((.., (builds, Newest::Own))) => builds.clone(),
                        Some(_) => return None,
                        None => not_older(&forge.builds(pr.id).ok()?, pr.source_commit.as_deref()),
                    };
                    build_summary(&builds)
                        .filter(|(_, s)| *s != BuildState::Passed)
                        .map(|(says, _)| Why::Build(says))
                }),
            _ => Some(Why::NoPullRequest),
        };
        under = branch.clone();
        Waiting { pr: pr.map(|p| p.id), branch, why }
    })
    .collect()
}

/// Where it goes, if that moving on is all there is to it: some hosts land it as it is.
fn only_behind(state: &BranchState) -> Option<&str> {
    match state {
        BranchState::Outdated { onto, ahead: 0, draft: false, .. } => Some(onto),
        _ => None,
    }
}

fn refuses(state: &BranchState) -> Option<Why> {
    match state {
        BranchState::Open { draft: false, .. } | BranchState::Theirs { draft: false, .. } => None,
        BranchState::Open { draft: true, .. }
        | BranchState::Theirs { draft: true, .. }
        | BranchState::Outdated { draft: true, .. } => Some(Why::NotOpen("still a draft")),
        BranchState::Declined => Some(Why::NotOpen("declined")),
        BranchState::Branch { .. } | BranchState::Local { .. } => Some(Why::NoPullRequest),
        other => Some(Why::State(other.pill())),
    }
}

fn restack_in_the_way(git: &Git, plan: &Plan) -> Result<Option<String>> {
    if let Err(e) = super::guard_rebase(git) {
        return Ok(Some(format!("{e:#}")));
    }
    if plan.stands.is_empty() {
        return Ok(None);
    }
    let mut revs: Vec<String> = vec![crate::git::on_origin(&plan.trunk)];
    revs.extend(plan.steps.iter().map(|s| s.tip.clone()));
    revs.extend(plan.stands.values().cloned());
    revs.retain(|r| git.rev_parse(r).is_ok());
    let revs: Vec<&str> = revs.iter().map(String::as_str).collect();
    let held = git.checkouts()?;
    for b in plan.stands.keys() {
        let Some(path) = held.get(b) else { continue };
        let there = Git::open(path)?;
        let at = path.display();
        if there.rebase_in_progress() || !there.is_clean()? {
            return Ok(Some(format!("{b} is checked out at {at} with uncommitted edits")));
        }
        if let Some(file) = there.in_the_way("HEAD", &revs)?.first() {
            return Ok(Some(format!(
                "{b} is checked out at {at}, where {file} is not tracked and the restack brings one in"
            )));
        }
    }
    Ok(None)
}

/// The merges the host was asked for and had not made when it was last read. They are kept in the
/// repository, so that the next press finds them, also from another window or after a restart.
struct Noted;

impl Noted {
    fn file(git: &Git) -> Result<std::path::PathBuf> {
        Ok(crate::brand::repo_dir(git.git_common_dir()).join("merges-asked.json"))
    }

    fn all(git: &Git) -> Vec<Asked> {
        Self::file(git).map(|file| crate::disk::read_kept(&file)).unwrap_or_default()
    }

    /// `now` in place of what was noted of `ids`.
    fn replace(git: &Git, ids: &[u64], now: Option<Asked>) {
        let mut all = Self::all(git);
        all.retain(|noted| !noted.names(ids));
        all.extend(now);
        let write = || crate::disk::write_whole(&Self::file(git)?, &serde_json::to_vec(&all)?);
        if let Err(e) = write() {
            tracing::warn!(target: "murdock::stack", "the merge asked of {ids:?} was not noted: {e:#}");
        }
    }
}

/// What a look at the host says of a merge of some pull requests that was asked for earlier.
enum Look {
    Nothing,
    /// It may still make it: what it was asked.
    Waits(Asked),
    /// Made, refused, or overtaken by another commit: the note is gone.
    Settled(Merge),
}

/// Before anything is written for a merge of `ids`: the one the host was asked for earlier and may
/// still make. The host is read and nothing is sent. A note goes once the host shows its merge made
/// or refused, or the pull request at another commit than the one that was asked for.
fn still_asked(git: &Git, forge: &dyn Forge, ids: &[u64]) -> Look {
    let mut look = Look::Nothing;
    for noted in Noted::all(git).into_iter().filter(|noted| noted.names(ids)) {
        let looked = match look_at(forge, &noted) {
            Ok(asked) => return Look::Waits(asked),
            Err(settled) => settled,
        };
        let was: Vec<u64> = noted.prs.iter().map(|(id, _)| *id).collect();
        Noted::replace(git, &was, None);
        look = Look::Settled(looked);
    }
    look
}

/// What is left of `noted` while the host may still make it, else how it ended.
fn look_at(forge: &dyn Forge, noted: &Asked) -> std::result::Result<Asked, Merge> {
    let asked = match rules::look_again(forge, noted) {
        Merge::Unknown { asked, .. } => asked,
        settled => return Err(settled),
    };
    let moved = asked
        .prs
        .first()
        .filter(|(id, head)| head.is_some() && forge.get_pr(*id).is_ok_and(|pr| !pr.is_at(head.as_deref())));
    match moved {
        None => Ok(asked),
        Some((id, _)) => Err(Merge::refused(anyhow::anyhow!(
            "#{id} is at another commit than the one that was asked for. Merge again for that one."
        ))),
    }
}

/// The merge of any of `ids` that waits for the host's answer, for a page or a plan to show. It only looks: a note
/// goes at the next press, as a page read beside one could drop the note that press just made.
pub fn unanswered(git: &Git, forge: &dyn Forge, ids: &[u64]) -> Option<Asked> {
    still_open(forge, &Noted::all(git), ids)
}

/// The first of `noted` that names any of `ids` and that the host may still make.
pub fn still_open(forge: &dyn Forge, noted: &[Asked], ids: &[u64]) -> Option<Asked> {
    noted.iter().filter(|noted| noted.names(ids)).find_map(|noted| look_at(forge, noted).ok())
}

const NOT_ASKED: &str =
    "No merge of it waits for an answer, so there is nothing to ask again. Merge it as usual.";

/// One pull request, merged apart from a run. A press while the host may still make the merge it was
/// asked for writes nothing and says so again, as `run` does. `again` is the explicit second request:
/// it is sent only while the host shows the merge open at the commit that was asked for, names that
/// commit, and where it is refused the first one is still waited for. It is held to what was `shown`, as a run is
/// to its plan.
pub fn one(
    git: Option<&Git>,
    forge: &dyn Forge,
    (id, into): (u64, &str),
    request: &MergeRequest,
    shown: Option<&Shown>,
    again: bool,
) -> Merge {
    let mut request = request.clone();
    if request.kept {
        request.close_source_branch = false;
    }
    if request.close_source_branch {
        // What goes to it may be another by now.
        forge.forget_list();
        use super::bases::Keep;
        let keep = git.map_or_else(|| Ok(Keep::named(forge, Vec::new())), |git| Keep::of(git, forge));
        match keep.and_then(|keep| Ok(keep.why(&forge.get_pr(id)?.source_branch, Some(id)))) {
            Ok(why) => request.close_source_branch = why.is_none(),
            Err(why) => return Merge::refused(why),
        }
    }
    let Some(git) = git else {
        return match builds_let(None, forge, id, &request, again) {
            Err(why) => Merge::refused(why),
            Ok(()) => rules::merge_into(forge, id, into, &request),
        };
    };
    match (still_asked(git, forge, &[id]), again) {
        (Look::Waits(asked), false) => {
            return Merge::Unknown { landed: Vec::new(), why: String::new(), asked };
        }
        (Look::Waits(asked), true) => {
            let noted = asked.prs.iter().find(|(pr, _)| *pr == id).and_then(|(_, head)| head.clone());
            request.head = noted.or(request.head);
        }
        (Look::Settled(merge), true) => return merge,
        (Look::Nothing, true) => return Merge::refused(anyhow::anyhow!(NOT_ASKED)),
        (_, false) => {}
    }
    match Store::load(git) {
        Ok(store) if store.branches.values().any(|t| t.not_here.is_some()) => {
            let why = forge.get_pr(id).map(|pr| lacks_fold(git, &store, &pr.source_branch));
            if let Some(why) = why.unwrap_or_else(|e| Some(format!("{e:#}"))) {
                return Merge::refused(anyhow::anyhow!(why));
            }
        }
        Ok(_) => {}
        Err(why) => return Merge::refused(why),
    }
    if let Err(why) = super::adopt(git, forge) {
        return Merge::refused(why);
    }
    if let Err(why) = builds_let(Some(git), forge, id, &request, again) {
        return Merge::refused(why);
    }
    // Before it is asked, as the merge may be made and never answered.
    if let Err(why) = note_kept(git, forge, id, request.kept) {
        return Merge::refused(why);
    }
    let was = if again { "it was not asked again" } else { "nothing was merged" };
    let still = || shown.map_or(Ok(()), |shown| shown.holds(git, request.head.as_deref(), was));
    let answer = match rules::merge_into_if(forge, id, into, &request, still) {
        Merge::Refused { landed, why } if again => match still_asked(git, forge, &[id]) {
            Look::Waits(asked) => return Merge::Unknown { landed, why: format!("{why:#}"), asked },
            _ => Merge::Refused { landed, why },
        },
        answer => answer,
    };
    match &answer {
        Merge::Unknown { asked, .. } => Noted::replace(git, &[id], Some(asked.clone())),
        Merge::Refused { .. } if request.kept => not_kept(git, note_kept(git, forge, id, false)),
        Merge::Refused { .. } => {}
        _ if again => Noted::replace(git, &[id], None),
        _ => {}
    }
    answer
}

/// What the host was told stands where this fails. The branch is then kept, which loses nothing.
fn not_kept(git: &Git, noted: Result<()>) {
    if let Err(e) = noted {
        tracing::warn!(target: "murdock::stack", "a branch is still noted as kept in {}: {e:#}", git.root().display());
    }
}

/// What a merge that waits for its builds says beside its button, which has no tick, where the branch is kept.
pub fn stays_later(branch: &str) -> String {
    format!("{branch} stays after the merge, as your last merge here kept its branch")
}

/// Whether the branch of `id` is to stay once that merged.
fn note_kept(git: &Git, forge: &dyn Forge, id: u64, keep: bool) -> Result<()> {
    let pr = forge.get_pr(id)?;
    match pr.is_strangers() {
        true => Ok(()),
        false => Store::note_kept(git, &[(&pr.source_branch, id)], keep),
    }
}

/// Whether the builds of the commit `request` names let it go out, by what the person was told of them. One asked for
/// again was let through before, at that commit.
fn builds_let(
    git: Option<&Git>,
    forge: &dyn Forge,
    id: u64,
    request: &MergeRequest,
    again: bool,
) -> Result<()> {
    let Some(head) = request.head.as_deref().filter(|_| !again && request.told != Told::Fine) else {
        return Ok(());
    };
    let pr = crate::forge::unsent(forge.get_pr(id))?;
    if pr.state != PrState::Open {
        return Ok(());
    }
    unbuilt::holds(git, forge, &pr, head, request.told).map_err(anyhow::Error::msg)
}

/// One pull request the host is to merge by itself once it may, held to what was `shown` as in `one`.
pub fn schedule(
    git: Option<&Git>,
    forge: &dyn Forge,
    (id, into): (u64, &str),
    request: &MergeRequest,
    shown: Option<&Shown>,
) -> Result<rules::Scheduled> {
    let still = || match git.zip(shown) {
        Some((git, shown)) => shown.holds(git, request.head.as_deref(), "the host was asked nothing"),
        None => Ok(()),
    };
    if let Some(git) = git {
        note_kept(git, forge, id, request.kept)?;
    }
    rules::schedule(forge, id, into, request, still)
}

/// Takes back `schedule`.
pub fn cancel_schedule(git: Option<&Git>, forge: &dyn Forge, id: u64) -> Result<()> {
    rules::cancel_schedule(forge, id)?;
    if let Some(git) = git {
        not_kept(git, note_kept(git, forge, id, false));
    }
    Ok(())
}

/// Merge what `plan` names, bottom first. Before its first write it looks: at a merge the host was
/// asked for and may still make, where it stops again in the same words, and at a plan whose pull
/// requests all merged since it was made. `again` is the explicit second request (`one`): it never moves
/// or pushes a branch that was already asked for, and any stop while the host still shows that merge open waits for it.
pub fn run_as(git: &Recording, forge: &dyn Forge, plan: &Plan, again: bool) -> Result<Report> {
    let ids: Vec<u64> = plan.steps.iter().map(|s| s.pr).collect();
    let stop = |step: usize, reason: String, next| {
        let at = plan.steps.get(step).map(|s| s.branch.clone());
        Report::stopped(Vec::new(), Stopped { at, reason, next })
    };
    let of = |asked: &Asked| ids.iter().position(|pr| asked.prs.iter().any(|(id, _)| id == pr)).unwrap_or(0);
    let mut held = Vec::new();
    match (still_asked(git, forge, &ids), again) {
        (Look::Waits(asked), false) => return Ok(stop(of(&asked), String::new(), Next::CheckHost(asked))),
        (Look::Waits(asked), true) => held = asked.prs,
        (Look::Settled(Merge::Landed(prs)), true) => {
            for pr in &prs {
                progress::step(title::merge_pr(pr.id, &plan.trunk)).done();
            }
            let on = prs.iter().filter_map(|pr| ids.iter().position(|id| *id == pr.id)).max();
            let names: Vec<String> = prs.iter().map(|pr| format!("#{}", pr.id)).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let says = format!(
                "{} merged into {} meanwhile, so nothing was sent.",
                crate::text::and(&names),
                plan.trunk
            );
            return Ok(match on.map_or(0, |on| on + 1) {
                all if all == ids.len() => Report::ok(vec![says]),
                next => stop(next, says, Next::Again),
            });
        }
        (Look::Settled(merge), true) => {
            let why = merge.one().err().map(|why| format!("{why:#}")).unwrap_or_default();
            return Ok(stop(0, why, Next::Again));
        }
        (Look::Nothing, true) => return Ok(stop(0, NOT_ASKED.into(), Next::Again)),
        (_, false) => {}
    }
    // One read of the list, and one of where origin has them.
    forge.forget_list();
    let open = forge.list_open_prs().context("reading the pull requests again before the first merge")?;
    if !open.iter().any(|pr| ids.contains(&pr.id))
        && let Some(says) = rules::already(forge, &ids, &plan.trunk)
    {
        return Ok(stop(0, says, Next::Again));
    }
    // What origin has is not in the host's list for some seconds after a push, so without it nothing is known.
    let there = match Origin::ask(git, plan) {
        Ok(there) => there,
        Err(e) => {
            let why =
                format!("nothing was merged, as origin could not be asked where the branches are: {e:#}");
            return Ok(stop(0, why, Next::Again));
        }
    };
    let mut moved = moved_since(git, forge, plan, (&open, &there))?;
    if moved.is_empty() {
        moved.extend(plan.steps.iter().filter_map(|s| began_meanwhile(forge, s)));
    }
    let mine = |s: &&Step| !open.iter().any(|pr| pr.id == s.pr && pr.is_strangers());
    let lands: Vec<_> = plan.steps.iter().filter(mine).map(|s| (s.branch.as_str(), s.pr)).collect();
    let mut report = match moved.is_empty() {
        true => {
            // Before the first is asked, as a merge may be made and never answered.
            Store::note_kept(git, &lands, plan.keep)?;
            ran(git, forge, plan, &held)?
        }
        false => stop(0, moved.join(". "), Next::PlanAgain),
    };
    match report.stopped.as_mut() {
        Some(Stopped { next: Next::CheckHost(asked), .. }) => {
            Noted::replace(git, &ids, Some(asked.clone()));
        }
        Some(stopped) if again => {
            if let Look::Waits(asked) = still_asked(git, forge, &ids) {
                stopped.next = Next::CheckHost(asked);
            }
        }
        None if again => Noted::replace(git, &ids, None),
        _ => {}
    }
    // By the last word on it: one the host may still merge stays noted.
    if plan.keep && !report.stopped.as_ref().is_none_or(|s| matches!(s.next, Next::CheckHost(_))) {
        let open = plan.steps.iter().skip(plan.landed(&report)).map(|s| s.pr);
        let open: Vec<u64> = open.collect();
        let left: Vec<_> = lands.into_iter().filter(|(_, pr)| open.contains(pr)).collect();
        not_kept(git, Store::note_kept(git, &left, false));
    }
    Ok(report)
}

/// Where the branches of a plan are at origin, asked just now of the address a push goes to.
struct Origin {
    at: HashMap<String, String>,
    /// Fetches come from another address, whose branches can be behind.
    apart: bool,
}

impl Origin {
    fn ask(git: &Git, plan: &Plan) -> Result<Self> {
        let names: Vec<&str> = plan.stood.keys().map(String::as_str).collect();
        let to = git.pushes_to("origin")?;
        Ok(Self { at: git.remote_heads(&to, &names)?, apart: to != "origin" })
    }

    /// Whether it has commits of `branch` that were not there, or lost some.
    fn moved(&self, git: &Git, branch: &str, was: &Stood) -> Option<&String> {
        let at = self.at.get(branch).filter(|at| was.on_origin.as_ref() != Some(at))?;
        // A clone that keeps no copy of it from there knows only its own.
        let known = !self.apart && was.on_origin.is_some();
        let had = |tip: &String| git.is_ancestor(at, tip);
        (known || !was.here.as_ref().is_some_and(had)).then_some(at)
    }
}

/// What became of `branch` here since it stood as it `was`.
fn moved_here(git: &Git, branch: &str, was: &Stood) -> Option<String> {
    match (&was.here, tip_here(git, branch)) {
        (Some(_), None) => Some(format!("{branch} is no longer here")),
        (Some(was), Some(now)) if *was != now => {
            Some(format!("{branch} has other commits since the plan was made"))
        }
        // It was at origin alone, and is brought here as it was there.
        (None, now) if now.is_some() && now != was.on_origin => {
            Some(format!("{branch} was made here meanwhile"))
        }
        _ => None,
    }
}

/// Where the branch of one pull request was here when its merge was shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    branch: String,
    here: Option<String>,
}

impl Shown {
    /// None for a stranger's, which is from no branch here.
    pub fn of(pr: &PullRequest, here: Option<String>) -> Option<Self> {
        Some(Self { branch: pr.branch_here().ok()?.to_string(), here })
    }

    pub fn now(git: &Git, pr: &PullRequest) -> Option<Self> {
        Self::of(pr, tip_here(git, &pr.source_branch))
    }

    pub fn here(&self) -> Option<&str> {
        self.here.as_deref()
    }

    /// Whether the branch stands at `now` for another reason than that it was brought to `head`, which is what
    /// merges: nothing here is then left out of it.
    pub fn moved_to(&self, now: Option<&str>, head: Option<&str>) -> bool {
        now != self.here.as_deref()
            && !now.zip(head).is_some_and(|(now, head)| crate::git::same_commit(now, head))
    }

    /// The last thing asked before a host is told of a merge at `head`: what it reads on the way takes time.
    fn holds(&self, git: &Git, head: Option<&str>, not_done: &str) -> Result<()> {
        let now = tip_here(git, &self.branch);
        let was = Stood { here: self.here.clone(), on_origin: None };
        let moved =
            self.moved_to(now.as_deref(), head).then(|| moved_here(git, &self.branch, &was)).flatten();
        moved.map_or(Ok(()), |moved| Err(anyhow::anyhow!("{not_done}, as {moved}. Look again")))
    }
}

/// What is otherwise now than `plan` read it, bottom first, with who did it where that is known. `open` is what
/// the host lists now. Its commits can be some seconds behind a push (`docs/hosts.md`), so origin is asked too.
/// What origin has now is noted, for the plan that is made next.
fn moved_since(
    git: &Git,
    forge: &dyn Forge,
    plan: &Plan,
    (open, there): (&[PullRequest], &Origin),
) -> Result<Vec<String>> {
    let moved_here = |b: &str, was: &Stood| moved_here(git, b, was);
    let mut moved = Vec::new();
    let mut looked: Vec<&str> = Vec::new();
    for step in &plan.steps {
        looked.push(&step.branch);
        let (id, branch) = (step.pr, step.branch.as_str());
        let listed = open.iter().find(|pr| pr.id == id).cloned();
        let pr = listed.map_or_else(
            || {
                forge.invalidate_pr(id);
                forge.get_pr(id).with_context(|| format!("reading #{id} again before the first merge"))
            },
            Ok,
        )?;
        let home = at_origin(&pr, step);
        let on_origin = home.map(|_| there.at.get(branch));
        let was = plan.stood.get(branch);
        if pr.state != PrState::Open {
            moved.push(match pr.state {
                PrState::Merged => format!("#{id} is already merged into {}", pr.lands_on()),
                _ => format!("#{id} is closed"),
            });
        } else if let Some(Some(at)) = on_origin
            && !crate::git::same_commit(at, &step.tip)
        {
            moved.push(pushed(git, home, &format!("#{id}"), Some(&step.tip), at));
        } else if on_origin == Some(None) && was.is_some_and(|was| was.on_origin.is_some()) {
            moved.push(deleted(git, branch));
        } else if let Some(at) = pr.source_commit.as_deref().filter(|_| !pr.is_at(Some(&step.tip))) {
            moved.push(pushed(git, home, &format!("#{id}"), Some(&step.tip), at));
        } else if pr.destination_branch != step.onto {
            moved.push(format!("#{id} goes to {} now, not to {}", pr.destination_branch, step.onto));
        } else if pr.draft {
            moved.push(format!("#{id} is a draft now"));
        }
        moved.extend(was.and_then(|was| moved_here(branch, was)));
    }
    let restacks = || plan.steps.iter().flat_map(|s| &s.restacks);
    for (branch, was) in plan.stood.iter().filter(|(b, _)| !looked.contains(&b.as_str())) {
        let pr = restacks().find_map(|e| match e {
            Effect::Restack { pr, branch: b, .. } if b == branch => *pr,
            _ => None,
        });
        if let Some(at) = there.moved(git, branch, was) {
            moved.push(pushed(git, Some(branch), &named(pr, branch), was.on_origin.as_deref(), at));
        } else if was.on_origin.is_some() && !there.at.contains_key(branch) {
            moved.push(deleted(git, branch));
        }
        moved.extend(moved_here(branch, was));
    }
    if let Some(joined) = moved_with(git, forge, open, plan)?.iter().find(|b| !plan.stood.contains_key(*b)) {
        moved.push(format!("{joined} was stacked on them since the plan was made"));
    }
    Ok(moved)
}

/// What `plan` lands or restacks on the way, and what sits on any of it now: also a branch that nothing here has in a
/// stack yet, and whose pull request among `open` says so.
fn moved_with(
    git: &Git,
    forge: &dyn Forge,
    open: &[PullRequest],
    plan: &Plan,
) -> Result<std::collections::BTreeSet<String>> {
    let mut store = Store::load(git)?;
    super::as_open(git, forge, &mut store, open)?;
    let named = plan.steps.iter().map(|s| &s.branch).chain(plan.stands.keys());
    Ok(named.flat_map(|b| std::iter::once(b.clone()).chain(store.descendants(b))).collect())
}

fn tip_here(git: &Git, branch: &str) -> Option<String> {
    git.branch_exists(branch).then(|| git.rev_parse(branch).ok()).flatten()
}

fn deleted(git: &Git, branch: &str) -> String {
    git.note_fetched("origin", branch, None);
    format!("Somebody deleted {branch} on origin")
}

/// Who pushed to it, where the host refused `step` and it is at none of `ours`, the commits this run had there.
fn pushed_since(git: &Git, forge: &dyn Forge, step: &Step, ours: &[String]) -> Option<String> {
    forge.invalidate_pr(step.pr);
    let pr = forge.get_pr(step.pr).ok().filter(|pr| pr.state == PrState::Open)?;
    let at = pr.source_commit.as_deref().filter(|at| !is_ours(ours, at))?;
    Some(pushed(git, at_origin(&pr, step), "it", ours.last().map(String::as_str), at))
}

/// A stranger's branch is not the one of that name on origin.
fn at_origin<'a>(pr: &PullRequest, step: &'a Step) -> Option<&'a str> {
    (!pr.is_strangers()).then_some(&*step.branch)
}

fn is_ours(ours: &[String], at: &str) -> bool {
    ours.iter().any(|o| crate::git::same_commit(o, at))
}

/// "Carla Mendes pushed to #8": who made the commit that is there now, where that is not whoever commits here.
/// Of a branch that only lost commits nothing says who took them.
fn pushed(git: &Git, branch: Option<&str>, name: &str, from: Option<&str>, to: &str) -> String {
    if let Some(branch) = branch
        && !git.has_commit(to)
        && let Err(e) = git.fetch_commits("origin", &[branch])
    {
        tracing::warn!(target: "murdock::stack", "{branch}: what was pushed is not here: {e:#}");
    }
    if let Some((branch, at)) = branch.zip(git.commit_id(to).ok()) {
        git.note_fetched("origin", branch, Some(&at));
    }
    if from.is_some_and(|from| git.is_ancestor(to, from)) {
        return format!("Somebody took commits off {name}");
    }
    let who = git.made_elsewhere(to);
    format!("{} pushed to {name}", who.as_deref().unwrap_or("Somebody"))
}

/// `held` is what Ask again may not move: the pull requests already asked for, at those commits.
fn ran(git: &Recording, forge: &dyn Forge, plan: &Plan, held: &[(u64, Option<String>)]) -> Result<Report> {
    let store = Store::load(git)?;
    for step in &plan.steps {
        if let Some(why) = lacks_fold(git, &store, &step.branch) {
            return Ok(Report::stopped(Vec::new(), Stopped::at(&step.branch, why, Next::ByHand)));
        }
        let asked = held.iter().find(|(id, _)| *id == step.pr).and_then(|(_, head)| head.as_deref());
        if asked.is_some_and(|head| !crate::git::same_commit(head, &step.tip)) {
            let why = format!("#{} is at another commit here than the one that was asked for", step.pr);
            return Ok(Report::stopped(Vec::new(), Stopped::at(&step.branch, why, Next::Again)));
        }
    }
    if plan.one_request {
        super::adopt(git, forge)?;
        // The base can move after the plan was made.
        if let [bottom, _, ..] = &plan.steps[..] {
            let why = match trunk_moved(git, &plan.trunk, &bottom.tip) {
                Ok(false) => None,
                Ok(true) => Some(stale(&plan.trunk)),
                Err(e) => Some(format!("{} at origin could not be read: {e:#}", plan.trunk)),
            };
            if let Some(why) = why {
                return Ok(Report::stopped(Vec::new(), Stopped::at(&bottom.branch, why, Next::Again)));
            }
        }
        return run_on_host(forge, plan);
    }
    if plan.strategy == MergeStrategy::Squash
        && plan.steps.len() > 1
        && let Some(why) = restack_in_the_way(git, plan)?
    {
        let first = &plan.steps[0].branch;
        let reason = format!("{why}: a pull request of the stack needs restacking on the way");
        return Ok(Report::stopped(Vec::new(), Stopped::at(first, reason, Next::Again)));
    }
    super::adopt(git, forge)?;
    let mut r = Run {
        git,
        forge,
        plan,
        tips: plan.steps.iter().map(|s| s.tip.clone()).collect(),
        stands: plan.stands.clone(),
        held: plan
            .steps
            .iter()
            .filter(|s| held.iter().any(|(id, _)| *id == s.pr))
            .map(|s| &*s.branch)
            .collect(),
        log: Vec::new(),
    };
    let mut report = one_by_one(&mut r)?;
    report.moved = r.stands;
    Ok(report)
}

fn one_by_one(r: &mut Run) -> Result<Report> {
    let (git, forge, plan) = (r.git, r.forge, r.plan);
    let mut strategy = plan.strategy;
    let ready = match Ready::new(git, forge, plan) {
        Ok(ready) => ready,
        Err(e) => {
            let at = plan.steps.first().map(|s| s.branch.clone());
            return Ok(Report::stopped(
                Vec::new(),
                Stopped { at, reason: format!("{e:#}"), next: Next::Again },
            ));
        }
    };
    let mut landed = 0;
    // Every stop leaves through here. After a merge the host may still make nothing is written, here
    // or on origin: the branch it was asked to merge stays as it was asked, skip-CI line and all.
    macro_rules! halt {
        ($at:expr) => {{
            let mut at: Stopped = $at;
            if let Some(asked) = ready.elsewhere.take() {
                (at.reason, at.next) = (String::new(), Next::CheckHost(asked));
            }
            if !matches!(at.next, Next::CheckHost(_)) {
                ready.leave(r, landed);
            }
            return Ok(Report::stopped(std::mem::take(&mut r.log), at));
        }};
    }
    if matches!(plan.carry, Carry::Behind { .. })
        && let Some(first) = plan.steps.first()
    {
        if progress::stop_asked() {
            halt!(Stopped::at(&first.branch, STOPPED, Next::Again));
        }
        let restacked = r.restack_onto_trunk(0, &ready.marks(), Cause::Behind);
        ready.saw_all(&r.tips);
        if let Err(held) = restacked {
            if progress::stop_asked() {
                halt!(Stopped::at(&first.branch, STOPPED, Next::Again));
            }
            let reason = held.behind().said(first, plan);
            halt!(Stopped::at(&first.branch, reason, Next::Again));
        }
        for j in 0..plan.steps.len() {
            if let Err(why) = ready.make(r, j) {
                let why = if progress::stop_asked() { STOPPED.to_string() } else { why };
                halt!(Stopped::at(&first.branch, why, Next::Again));
            }
        }
    }
    for (i, step) in plan.steps.iter().enumerate() {
        let asked_to_stop = || Stopped::at(&step.branch, STOPPED, Next::Again);
        if progress::stop_asked() {
            halt!(asked_to_stop());
        }
        if let Err(why) = r.point_at_trunk(i) {
            halt!(Stopped::at(&step.branch, why, Next::Again));
        }
        let mut rounds = 0;
        loop {
            if strategy == MergeStrategy::Squash {
                let on = on_origin(&plan.trunk);
                let tip = &r.tips[i];
                let asked = git.fetch_branch("origin", &plan.trunk).and_then(|()| {
                    if git.would_conflict(&on, tip)? {
                        return Ok(Some(Cause::Clash));
                    }
                    if let Some(under) = i.checked_sub(1).map(|u| &r.tips[u])
                        && git.squash_drops(&git.rev_parse(&on)?, under, tip)?
                    {
                        return Ok(Some(Cause::Clash));
                    }
                    Ok(ready.lands_unbuilt(r, i, &on)?.then_some(Cause::Behind))
                });
                let restack = match asked {
                    Ok(cause) => cause,
                    Err(e) => {
                        let reason =
                            format!("checking #{} ({}) against {}: {e:#}", step.pr, step.branch, plan.trunk);
                        halt!(Stopped::at(&step.branch, reason, Next::Again));
                    }
                };
                if rounds > 0 && restack.is_none() {
                    break;
                }
                if rounds == ROUNDS {
                    let reason = format!(
                        "{} kept moving while #{} built; Merge again once it is still",
                        plan.trunk, step.pr
                    );
                    halt!(Stopped::at(&step.branch, reason, Next::Again));
                }
                if progress::stop_asked() {
                    halt!(asked_to_stop());
                }
                if let Some(cause) = restack {
                    if let Err(why) = ready.refresh(r, i) {
                        halt!(Stopped::at(&step.branch, why, Next::Again));
                    }
                    let restacked = r.restack_onto_trunk(i, &ready.marks(), cause);
                    ready.saw_all(&r.tips);
                    if let Err(held) = restacked {
                        if progress::stop_asked() {
                            halt!(asked_to_stop());
                        }
                        let held = if cause == Cause::Behind { held.behind() } else { held };
                        halt!(Stopped::at(&step.branch, held.said(step, plan), Next::Again));
                    }
                    if cause == Cause::Behind {
                        r.log.push(format!(
                            "#{}: {} had commits the stack did not, so it was restacked onto them and builds",
                            step.pr, plan.trunk
                        ));
                    }
                }
            }
            if let Err(why) = ready.make(r, i) {
                if progress::stop_asked() {
                    halt!(asked_to_stop());
                }
                halt!(Stopped::at(&step.branch, why, Next::Again));
            }
            if strategy != MergeStrategy::Squash || !plan.carry.carries() {
                break;
            }
            rounds += 1;
        }
        let tip = r.tips[i].clone();
        if progress::stop_asked() {
            halt!(asked_to_stop());
        }
        let req = |strategy| MergeRequest {
            strategy,
            message: plan.message(step),
            close_source_branch: !plan.stay.contains(&step.branch) && !plan.keep,
            kept: plan.keep,
            head: Some(tip.clone()),
            named: None,
            told: Told::Fine,
        };
        let attempt = |strategy| {
            Merge::step(title::merge_pr(step.pr, &plan.trunk), || {
                rules::merge_into(forge, step.pr, &plan.trunk, &req(strategy))
            })
        };
        // Only a refusal is tried another way. A merge the host may still make ends the run here, and
        // so does a refusal of one asked for again: the first request may be why.
        let mut answer = attempt(strategy);
        if matches!(answer, Merge::Refused { .. })
            && !r.held.contains(&&*step.branch)
            && strategy == MergeStrategy::FastForward
            && plan.fallback == Some(MergeStrategy::Rebase)
            && trunk_moved(git, &plan.trunk, &tip).unwrap_or(false)
        {
            if progress::stop_asked() {
                halt!(asked_to_stop());
            }
            tracing::info!(target: "murdock::stack", "#{}: fast-forward refused; {} moved, rebasing", step.pr, plan.trunk);
            strategy = MergeStrategy::Rebase;
            r.log.push(format!("{} moved under the stack; the rest land by the host's rebase", plan.trunk));
            answer = attempt(strategy);
        }
        let merged = match answer {
            Merge::Landed(mut landed) => landed.pop().map_or(step.pr, |pr| pr.id),
            Merge::Unknown { why, asked, .. } => {
                halt!(Stopped::at(&step.branch, why, Next::CheckHost(asked)))
            }
            Merge::Refused { why, .. } => {
                let moved = strategy == MergeStrategy::FastForward
                    && trunk_moved(git, &plan.trunk, &tip).unwrap_or(false);
                // Leaving the run writes to the heads.
                let ours = ready.heads.borrow()[i].clone();
                let why = if moved {
                    format!(
                        "{} moved under the stack, so it cannot fast-forward; restack onto it, let the builds pass and Merge again — or allow the host's rebase merge (Bitbucket: Rebase, fast-forward) and the run carries on by itself",
                        plan.trunk
                    )
                } else if let Some(pushed) = pushed_since(git, forge, step, &ours) {
                    halt!(Stopped::at(&step.branch, pushed, Next::Again));
                } else {
                    format!("{why:#}")
                };
                let by = if strategy == MergeStrategy::Rebase && plan.strategy != strategy {
                    " by rebase"
                } else {
                    ""
                };
                let reason = format!("merging #{} ({} → {}){by}: {why}", step.pr, step.branch, step.onto);
                halt!(Stopped::at(&step.branch, reason, Next::Again));
            }
        };
        landed = i + 1;
        // What sits on it goes where it went, whatever becomes here of the one it sat on.
        if git.branch_exists(&step.branch)
            && let Err(e) = r.sits_on_trunk(i)
        {
            tracing::warn!(target: "murdock::stack", "{}: where it sits is not saved: {e:#}", step.branch);
        }
        let n = if strategy == MergeStrategy::Squash { 1 } else { step.lands.len() };
        r.log.push(format!(
            "{MERGED}{} {} → {} ({} commit{}{})",
            merged,
            step.branch,
            plan.trunk,
            n,
            crate::text::plural(n),
            match strategy {
                MergeStrategy::Rebase => ", rebased",
                MergeStrategy::Squash => ", squashed",
                _ => "",
            }
        ));
    }
    Ok(Report::ok(std::mem::take(&mut r.log)))
}

/// What follows a run in the checkout: it catches up with what merged (`stack::sync`). After a
/// merge the host may still make it writes nothing, here or on origin, and says so. After one that did not begin, as
/// its plan is another now, it does nothing either.
pub fn sync_after(git: &Recording, forge: &dyn Forge, ran: &Report, agreed: &Agreed) -> Result<Report> {
    if ran.asked().is_some() {
        return Ok(Report::ok(vec!["Nothing else was changed, here or on the host.".to_string()]));
    }
    if ran.plan_again().is_some() {
        return Ok(Report::ok(Vec::new()));
    }
    super::sync_after_merge(git, forge, &agreed.since(ran), ran.stopped.is_none())
}

/// What a line of the log about a landed pull request starts with.
pub const MERGED: &str = "merged #";
pub const STOPPED: &str = "you stopped it";

const ROUNDS: usize = 3;

struct Run<'a> {
    git: &'a Recording,
    forge: &'a dyn Forge,
    plan: &'a Plan,
    tips: Vec<String>,
    stands: BTreeMap<String, String>,
    held: Vec<&'a str>,
    log: Vec<String>,
}

enum Held {
    Unseen(String),
    Clash(String),
    Behind(String),
    Left(String),
}

impl From<String> for Held {
    fn from(why: String) -> Self {
        Held::Clash(why)
    }
}

impl From<&str> for Held {
    fn from(why: &str) -> Self {
        Held::Clash(why.into())
    }
}

impl Held {
    fn behind(self) -> Self {
        match self {
            Held::Clash(why) => Held::Behind(why),
            other => other,
        }
    }

    fn said(self, step: &Step, plan: &Plan) -> String {
        match self {
            Held::Unseen(what) => format!(
                "{what} since the plan was made, and #{} cannot merge before it is restacked; Merge again to see what moves",
                step.pr
            ),
            Held::Left(why) => why,
            Held::Behind(why) => format!(
                "#{} ({}) could not be restacked onto {}, which has commits the stack did not: {why}; restack it onto {} and Merge again",
                step.pr, step.branch, plan.trunk, plan.trunk
            ),
            Held::Clash(why) => format!(
                "#{} ({}) edits lines the one under it changed, so it no longer merges cleanly into {}: {why}; restack it onto {} and Merge again",
                step.pr, step.branch, plan.trunk, plan.trunk
            ),
        }
    }
}

impl Run<'_> {
    /// Where the plan found each branch, or this put it since.
    fn shown(&self) -> super::Shown {
        let mut tips: super::effect::Tips = self.plan.tips().collect();
        tips.extend(self.stands.clone());
        super::Shown::of(self.git, &self.plan.trunk, tips)
    }

    /// The one under it merged, and the host may have deleted that branch. This comes before all of a step that can
    /// stop, and before the store says that it sits on trunk: a sync finds what is left by the parent it has here.
    fn point_at_trunk(&mut self, at: usize) -> std::result::Result<(), String> {
        let (forge, plan) = (self.forge, self.plan);
        let step = &plan.steps[at];
        let Some(moves) = plan.retargets(step).map(|e| e.to_string()) else { return Ok(()) };
        progress::run(title::retarget(step.pr, &plan.trunk), || {
            if !rules::destination(forge, step.pr, &step.onto, &plan.trunk)? {
                forge.update_pr_destination(step.pr, &plan.trunk)?;
            }
            Ok::<_, anyhow::Error>(())
        })
        .map_err(|e| format!("pointing #{} ({}) at {}: {e:#}", step.pr, step.branch, plan.trunk))?;
        self.log.push(moves);
        Ok(())
    }

    /// The words of [`super::left_reason`], and where all that is in the way was committed here since, what to do about
    /// that: a merge stops at what is not pushed of what lands.
    fn left_said(&self, left: &[super::Leaving]) -> String {
        let made = |l: &super::Leaving| match &l.why {
            super::Stays::Unshown { joined: false, made, sent } if !made.is_empty() => {
                Some((super::plan::made_since(&l.branch, made, *sent), !sent))
            }
            _ => None,
        };
        let Some(said) = left.iter().map(made).collect::<Option<Vec<_>>>() else {
            return super::left_reason(left, "Merge");
        };
        let lands = |b: &str| self.plan.steps.iter().any(|s| s.branch == b);
        let push = left.iter().zip(&said).filter(|(l, (_, unsent))| *unsent && lands(&l.branch));
        let push: Vec<&str> = push.map(|(l, _)| l.branch.as_str()).collect();
        let said: Vec<String> = said.into_iter().map(|(said, _)| said).collect();
        let then = match push[..] {
            [] => "Merge the rest to go on".to_string(),
            _ => format!("Push {}, then merge the rest", crate::text::and(&push)),
        };
        format!("{}. {then}", said.join(". "))
    }

    fn sits_on_trunk(&self, at: usize) -> Result<super::Store> {
        let (branch, trunk) = (&self.plan.steps[at].branch, &self.plan.trunk);
        let mut store = super::Store::load(self.git)?;
        let Some(t) = store.branches.get_mut(branch) else {
            bail!("{} does not track the branch", crate::brand::NAME);
        };
        if t.parent != *trunk {
            t.parent = trunk.clone();
            let why = format!("merge: {branch} moves onto {trunk}, the ones under it landed");
            store.save(self.git, &why)?;
        }
        Ok(store)
    }

    fn restack_onto_trunk(
        &mut self,
        at: usize,
        marks: &super::Marks,
        cause: Cause,
    ) -> std::result::Result<(), Held> {
        let (git, plan) = (self.git, self.plan);
        let step = &plan.steps[at];
        if !git.branch_exists(&step.branch) {
            return Err("this checkout does not have the branch".into());
        }
        if !git.branch_exists(&plan.trunk) {
            return Err(format!("this checkout has no {} to restack onto", plan.trunk).into());
        }
        git.fetch_branch("origin", &plan.trunk).map_err(|e| format!("{e:#}"))?;
        let store = self.sits_on_trunk(at).map_err(|e| format!("{e:#}"))?;
        let mut order = vec![step.branch.clone()];
        order.extend(store.descendants(&step.branch));
        if let Some(h) = super::would_leave(git, Some(self.forge), &store, &order, Some(&self.shown()))
            .map_err(|e| format!("{e:#}"))?
        {
            return Err(Held::Left(self.left_said(&h.left)));
        }
        let restacked = self.follow(&step.branch, marks, true)?;
        for (j, s) in plan.steps.iter().enumerate().skip(at) {
            if let Some(now) = self.stands.get(&s.branch) {
                if *now != self.tips[j] {
                    self.forge.pushed(s.pr);
                }
                self.tips[j] = now.clone();
            }
        }
        if self.tips[at] == step.tip && cause == Cause::Clash {
            return Err(format!(
                "it conflicts with what landed on {} meanwhile, which only a restack by hand settles",
                plan.trunk
            )
            .into());
        }
        self.log.extend(restacked.done);
        let on = on_origin(&plan.trunk);
        match git.would_conflict(&on, &self.tips[at]) {
            Ok(false) => Ok(()),
            Ok(true) => Err("it conflicts with it even restacked".into()),
            Err(e) => Err(format!("{e:#}").into()),
        }
    }

    fn follow(
        &mut self,
        branch: &str,
        marks: &super::Marks,
        heed_stop: bool,
    ) -> std::result::Result<Report, Held> {
        let shown = self.shown();
        let (plan, stands, held) = (self.plan, &mut self.stands, &self.held);
        let (mut unseen, mut asked, mut going) = (None, None, Vec::new());
        let restacked = super::update_if(
            self.git,
            self.forge,
            branch,
            &mut |moves| {
                if heed_stop && progress::stop_asked() {
                    unseen = Some(STOPPED.into());
                    return Err(STOPPED.into());
                }
                // The host may read the branch only when it merges, so one it was asked for stays.
                asked = moves.iter().find(|m| held.contains(&&*m.branch)).map(|m| {
                    format!("{} was asked for as it is, and asking again moves no such branch. Restack it and Merge again: its new commit settles the first request", m.branch)
                });
                if let Some(why) = &asked {
                    return Err(why.clone());
                }
                let unnamed = moves.iter().find(|m| !stands.contains_key(&m.branch));
                unseen = unnamed.map(|m| match m.branch == branch {
                    true => format!("{} changed under {}", plan.trunk, m.branch),
                    false => format!("{} was stacked on {}", m.branch, branch),
                });
                if let Some(what) = &unseen {
                    return Err(what.clone());
                }
                going = moves.to_vec();
                Ok(())
            },
            marks,
            Some(&shown),
        );
        // Git may have refused a move that was to be made. One with a commit since did move.
        going.retain(|m| self.git.is_ancestor(&m.to, &m.branch));
        stands.extend(going.into_iter().map(|m| (m.branch, m.to)));
        let restacked = restacked.map_err(|e| format!("{e:#}"))?;
        if let Some(why) = asked {
            return Err(Held::Left(why));
        }
        if let Some(what) = unseen {
            return Err(Held::Unseen(what));
        }
        if let Some(stopped) = restacked.stopped {
            return Err(match stopped.next {
                Next::Resolve { .. } => Held::Clash(stopped.reason),
                _ => Held::Left(stopped.reason),
            });
        }
        Ok(restacked)
    }
}

#[derive(Debug, Clone)]
struct Built {
    sha: String,
    tree: String,
    passed: Vec<(String, Option<String>)>,
}

impl Built {
    fn of(git: &Git, sha: &str, builds: &[Build]) -> Option<Built> {
        let (_, BuildState::Passed) = build_summary(builds)? else { return None };
        let passed = builds
            .iter()
            .filter(|b| b.state == BuildState::Passed)
            .map(|b| (b.name.clone(), b.url.clone()))
            .collect();
        Some(Built { sha: sha.to_string(), tree: git.tree_of(sha).ok()?, passed })
    }
}

fn skips_ci(git: &Git, tip: &str) -> bool {
    git.message_of(tip).is_ok_and(|m| super::carry::carried(&m).is_some())
}

fn retried<T>(mut ask: impl FnMut() -> Result<T>) -> Result<T> {
    ask().or_else(|_| ask())
}

struct Ready {
    built: std::cell::RefCell<Vec<Option<Built>>>,
    heads: std::cell::RefCell<Vec<Vec<String>>>,
    carrying: std::cell::Cell<bool>,
    skip: Option<&'static str>,
    branches: Vec<String>,
    /// The merges that were asked for and not made when this began.
    noted: Vec<Asked>,
    /// One that somebody asked for from elsewhere while this waited for a build.
    elsewhere: std::cell::Cell<Option<Asked>>,
}

impl Ready {
    /// Where a build may be carried they are read again: one may have been run again since the plan. That is one request
    /// for each that has any, once.
    fn new(git: &Git, forge: &dyn Forge, plan: &Plan) -> Result<Self> {
        let skip = forge.capabilities().skip_ci;
        let of = |s: &Step| {
            if s.newest != Newest::Own || s.builds.is_empty() || skips_ci(git, &s.tip) {
                return Ok(None);
            }
            let builds = match skip.filter(|_| plan.carry.carries()) {
                Some(_) => forge
                    .commit_builds(s.pr, &s.tip)
                    .with_context(|| format!("#{}: reading its builds", s.pr))?,
                None => s.builds.clone(),
            };
            Ok(Built::of(git, &s.tip, &builds))
        };
        let built = plan.steps.iter().map(of).collect::<Result<Vec<_>>>()?;
        Ok(Self {
            noted: Noted::all(git),
            elsewhere: Default::default(),
            built: built.into(),
            heads: plan.steps.iter().map(|s| vec![s.tip.clone()]).collect::<Vec<_>>().into(),
            carrying: plan.carry.carries().into(),
            skip,
            branches: plan.steps.iter().map(|s| s.branch.clone()).collect(),
        })
    }

    fn marks(&self) -> impl Fn(&str, &str) -> Option<String> + '_ {
        move |branch, tree| {
            let skip = self.skip.filter(|_| self.carrying.get())?;
            let j = self.branches.iter().position(|b| b == branch)?;
            let built = self.built.borrow();
            let b = built[j].as_ref().filter(|b| b.tree == tree)?;
            Some(super::carry::marker(skip, &b.sha))
        }
    }

    fn lands_unbuilt(&self, r: &Run, i: usize, on: &str) -> Result<bool> {
        let (git, tip) = (r.git, &r.tips[i]);
        if !r.plan.carry.carries() || !self.has_builds(r, i) {
            return Ok(false);
        }
        Ok(match git.squash_onto(&git.rev_parse(on)?, tip)? {
            Some(made) => git.tree_of(&made)? != git.tree_of(tip)?,
            None => false,
        })
    }

    fn has_builds(&self, r: &Run, i: usize) -> bool {
        let step = &r.plan.steps[i];
        self.built.borrow()[i].is_some() || step.builds() || skips_ci(r.git, &step.tip)
    }

    fn make(&self, r: &mut Run, i: usize) -> std::result::Result<(), String> {
        let (git, step) = (r.git, &r.plan.steps[i]);
        self.saw(i, &r.tips[i]);
        // A head is asked for once its build was seen or said, also one that skips CI.
        if r.held.contains(&&*step.branch) {
            return Ok(());
        }
        let built = self.built.borrow()[i].clone();
        // One that no build ever ran for waits for none, and in a run that carries nothing it is the host's to judge.
        let as_read = r.tips[i] == step.tip && !skips_ci(git, &step.tip);
        // Nor does one that was not meant to have any, or that a person merges anyway.
        if as_read && step.newest != Newest::Own {
            return began_meanwhile(r.forge, step).map_or(Ok(()), Err);
        }
        if (as_read && (step.builds.is_empty() || !r.plan.carry.carries()))
            || built.as_ref().is_some_and(|b| b.sha == r.tips[i])
        {
            return Ok(());
        }
        let git_err = |e: anyhow::Error| format!("{e:#}");
        let carried = match &built {
            Some(b) if self.carrying.get() => {
                let message = git.message_of(&r.tips[i]).map_err(git_err)?;
                super::carry::carried(&message).is_some_and(|named| b.sha.starts_with(&named))
                    && git.tree_of(&r.tips[i]).map_err(git_err)? == b.tree
            }
            _ => false,
        };
        if let Some(b) = built.filter(|_| carried) {
            let mut not = None;
            let tip = r.tips[i].clone();
            let went = progress::run(title::carry(step.pr), || {
                self.carry(r, i, &tip, &b).map_err(|c| {
                    let said = anyhow::anyhow!("{}", c.words());
                    not = Some(c);
                    said
                })
            });
            match went.map_err(|_| not.take().unwrap_or(Carrying::Stopped(STOPPED.into()))) {
                Ok(()) => {
                    r.log.push(format!(
                        "#{}: files unchanged from {}, whose builds passed; not built again",
                        step.pr,
                        twelve(&b.sha)
                    ));
                    self.built.borrow_mut()[i] = Some(Built { sha: tip, ..b });
                    return Ok(());
                }
                Err(Carrying::Stopped(why)) => return Err(format!("#{}: {why}", step.pr)),
                Err(Carrying::NotSaid(why)) => {
                    self.carrying.set(false);
                    r.log.push(format!(
                        "#{}: its build could not be said on the new commit ({why}); it builds again",
                        step.pr
                    ));
                    self.unmark(r, i, true)?;
                }
            }
        }
        if skips_ci(git, &r.tips[i]) {
            r.log.push(format!("#{}: its head skips CI and no build is said on it; it builds", step.pr));
            self.unmark(r, i, true)?;
        }
        self.wait(r, i, &r.tips[i].clone())
    }

    fn carry(&self, r: &Run, i: usize, tip: &str, b: &Built) -> std::result::Result<(), Carrying> {
        let (forge, plan) = (r.forge, r.plan);
        let step = &plan.steps[i];
        let stopped = |e: anyhow::Error| Carrying::Stopped(format!("{e:#}"));
        let heads = self.heads.borrow()[i].clone();
        self.wait_builds(r, step, tip, &heads, false).map_err(stopped)?;
        forge.forget_builds(step.pr);
        if !forge.commit_builds(step.pr, tip).map_err(stopped)?.is_empty() {
            self.wait_builds(r, step, tip, &heads, true).map_err(stopped)?;
        }
        if !plan.carry.posts() {
            return Ok(());
        }
        let short = twelve(&b.sha);
        let needs = forge
            .get_pr(step.pr)
            .and_then(|pr| forge.merge_rules(&pr))
            .ok()
            .flatten()
            .and_then(|r| r.checks.into_iter().find(|c| c.rule == rules::Rule::Builds))
            .and_then(|c| c.needs)
            .map_or(1, |(n, _)| n);
        if needs > b.passed.len() as u64 {
            return Err(Carrying::NotSaid(format!(
                "{} requires {needs} passing builds, and {} passed on {short}",
                plan.trunk,
                b.passed.len()
            )));
        }
        for (k, (name, url)) in b.passed.iter().enumerate() {
            let Some(url) = url.clone().or_else(|| forge.commit_url(&b.sha)) else {
                return Err(Carrying::NotSaid("the build that passed has no page to point at".into()));
            };
            // Before its name is put in a line, where a chart's fence would be words.
            let left_out = crate::forge::charts::left_out;
            let said = crate::forge::CarriedBuild {
                key: format!("{}-carried-{}-{k}", crate::brand::ID, step.pr),
                name: format!("{}: {}, carried from {short}", crate::brand::NAME, left_out(name).as_str()),
                description: format!("Files unchanged from {short}, where this build passed"),
                url,
            };
            retried(|| forge.set_build_status(step.pr, tip, &said))
                .map_err(|e| Carrying::NotSaid(format!("{e:#}")))?;
        }
        forge.forget_builds(step.pr);
        Ok(())
    }

    fn wait(&self, r: &Run, i: usize, tip: &str) -> std::result::Result<(), String> {
        let step = &r.plan.steps[i];
        self.saw(i, tip);
        let has = self.has_builds(r, i);
        let heads = self.heads.borrow()[i].clone();
        let said = |e: anyhow::Error| format!("#{}: {e:#}", step.pr);
        if !has {
            return self.wait_builds(r, step, tip, &heads, false).map(|_| ()).map_err(said);
        }
        let builds =
            progress::run(title::wait_builds(step.pr), || self.wait_builds(r, step, tip, &heads, true))
                .map_err(said)?;
        if let Some(b) = Built::of(r.git, tip, &builds) {
            self.built.borrow_mut()[i] = Some(b);
        }
        Ok(())
    }

    fn wait_builds(
        &self,
        r: &Run,
        step: &Step,
        tip: &str,
        ours: &[String],
        built: bool,
    ) -> Result<Vec<Build>> {
        let (git, forge, id) = (r.git, r.forge, step.pr);
        let start = std::time::Instant::now();
        loop {
            anyhow::ensure!(!progress::stop_asked(), "{STOPPED}");
            forge.forget_builds(id);
            forge.invalidate_pr(id);
            let pr = forge.get_pr(id);
            let at = pr.as_ref().is_ok_and(|p| p.is_at(Some(tip)));
            if let Ok(Some(head)) = pr.as_ref().map(|p| p.source_commit.as_deref())
                && !at
                && !is_ours(ours, head)
            {
                let home = pr.as_ref().ok().and_then(|p| at_origin(p, step));
                anyhow::bail!(
                    "{} meanwhile; look at it and Merge again",
                    pushed(git, home, "it", Some(tip), head)
                );
            }
            if at && !built {
                return Ok(Vec::new());
            }
            if at {
                // The commit's own: a pull request's list may hold a pass of a head it had before.
                let builds = forge.commit_builds(id, tip)?;
                match build_summary(&builds) {
                    Some((_, BuildState::Passed)) => return Ok(builds),
                    Some((says, BuildState::Failed | BuildState::Stopped)) => anyhow::bail!("{says}"),
                    None if start.elapsed() > BUILDS_START => anyhow::bail!(
                        "no build started on {} within {} minutes, though it had builds before; its files are new, so it does not merge unbuilt. Start its build on the host, or Merge again once one runs",
                        twelve(tip),
                        BUILDS_START.as_secs() / 60
                    ),
                    _ => {}
                }
            }
            // Its head moves no more, and no build of it lets anything merge.
            match pr.as_ref().map(|p| p.state) {
                Ok(PrState::Declined | PrState::Superseded) => anyhow::bail!("it was declined meanwhile"),
                Ok(PrState::Merged) => anyhow::bail!("it merged meanwhile; look at it and Merge again"),
                _ => {}
            }
            // The host never shows a commit of a branch that is gone. Right after a push it is only late.
            let ours = pr.as_ref().is_ok_and(|p| !p.from_fork);
            if !at && ours && start.elapsed() >= builds_poll() {
                let there = git.remote_heads("origin", &[&step.branch]);
                if there.is_ok_and(|there| !there.contains_key(&step.branch)) {
                    anyhow::bail!("somebody deleted {} on origin meanwhile", step.branch);
                }
            }
            if start.elapsed() > BUILDS_TIMEOUT {
                anyhow::bail!("its builds did not finish within {} minutes", BUILDS_TIMEOUT.as_secs() / 60);
            }
            let asked = std::time::Instant::now();
            crate::git::journal::let_go(|| {
                while asked.elapsed() < builds_poll() && !progress::stop_asked() {
                    std::thread::sleep(builds_poll().min(std::time::Duration::from_millis(200)));
                }
            })?;
            // Others could merge here meanwhile, and nothing is written over a merge the host may still make.
            let ids: Vec<u64> = r.plan.steps.iter().map(|s| s.pr).collect();
            let now = Noted::all(git).into_iter().find(|n| n.names(&ids) && !self.noted.contains(n));
            if let Some(asked) = now {
                let why = format!("#{} was asked to merge from elsewhere meanwhile", asked.prs[0].0);
                self.elsewhere.set(Some(asked));
                anyhow::bail!(why);
            }
        }
    }

    fn refresh(&self, r: &Run, i: usize) -> std::result::Result<(), String> {
        if !self.carrying.get() {
            return Ok(());
        }
        let (git, forge, tips) = (r.git, r.forge, &r.tips);
        for (j, step) in r.plan.steps.iter().enumerate().skip(i) {
            let known = self.built.borrow()[j].as_ref().is_some_and(|b| b.sha == tips[j]);
            if known || step.builds.is_empty() && tips[j] == step.tip {
                continue;
            }
            let unread = |e: anyhow::Error| format!("#{}: reading its builds: {e:#}", step.pr);
            forge.forget_builds(step.pr);
            forge.invalidate_pr(step.pr);
            if !forge.get_pr(step.pr).map_err(unread)?.is_at(Some(&tips[j])) {
                continue;
            }
            let builds = forge.commit_builds(step.pr, &tips[j]).map_err(unread)?;
            if let Some(b) = Built::of(git, &tips[j], &builds) {
                self.built.borrow_mut()[j] = Some(b);
            }
        }
        Ok(())
    }

    fn leave(&self, r: &mut Run, landed: usize) {
        let (git, forge, plan) = (r.git, r.forge, r.plan);
        if !plan.carry.carries() {
            return;
        }
        for (j, step) in plan.steps.iter().enumerate().skip(landed) {
            forge.invalidate_pr(step.pr);
            let Ok(pr) = forge.get_pr(step.pr) else { continue };
            let head = pr.source_commit.as_deref().and_then(|h| git.rev_parse(h).ok());
            let (Some(head), Ok(here)) = (head, git.rev_parse(&step.branch)) else { continue };
            if pr.state != PrState::Open || !skips_ci(git, &head) || r.held.contains(&&*step.branch) {
                continue;
            }
            if here != head {
                r.log.push(format!(
                    "{}: its head on the host skips CI, and here it is at another commit; push it, and it builds",
                    step.branch
                ));
                continue;
            }
            r.tips[j] = here;
            let went = progress::run(title::unskip(step.pr), || {
                self.unmark(r, j, false).map_err(anyhow::Error::msg)
            });
            if let Err(why) = went {
                r.log.push(format!(
                    "taking the line that skips CI off {} and what is stacked on it stopped: {why:#}",
                    step.branch
                ));
            }
        }
    }

    fn unmark(&self, r: &mut Run, i: usize, heed_stop: bool) -> std::result::Result<(), String> {
        let (git, forge, plan) = (r.git, r.forge, r.plan);
        let step = &plan.steps[i];
        let e = |e: anyhow::Error| format!("#{}: pushing it again to build: {e:#}", step.pr);
        let marked = r.tips[i].clone();
        let plain =
            git.reworded(&marked, &super::carry::strip(&git.message_of(&marked).map_err(e)?)).map_err(e)?;
        let moved = crate::git::Move { branch: step.branch.clone(), from: marked, to: plain.clone() };
        let mut look = super::Look::before_moving(git, &[&step.branch]).map_err(e)?;
        look.refuse_taken_off(git, &Store::load(git).map_err(e)?, &step.branch).map_err(e)?;
        git.move_branches(std::slice::from_ref(&moved)).map_err(e)?;
        look.moved(&step.branch, &moved.to).map_err(e)?;
        r.stands.insert(step.branch.clone(), plain.clone());
        r.tips[i] = plain;
        let pushed = super::push_restacked(
            git,
            forge,
            &mut look,
            std::slice::from_ref(&step.branch),
            super::Words::Stay,
        );
        if let Some(stopped) = pushed.stopped {
            return Err(format!("#{}: {}", step.pr, stopped.reason));
        }
        forge.pushed(step.pr);
        let restacked =
            r.follow(&step.branch, &super::no_marks, heed_stop).map_err(|h| h.said(step, plan))?;
        r.log.extend(restacked.done);
        for (j, s) in plan.steps.iter().enumerate().skip(i + 1) {
            if let Some(now) = r.stands.get(&s.branch).filter(|now| **now != r.tips[j]) {
                forge.pushed(s.pr);
                r.tips[j] = now.clone();
            }
        }
        self.saw_all(&r.tips);
        Ok(())
    }

    fn saw_all(&self, tips: &[String]) {
        for (i, tip) in tips.iter().enumerate() {
            self.saw(i, tip);
        }
    }

    fn saw(&self, i: usize, tip: &str) {
        let mut heads = self.heads.borrow_mut();
        if !heads[i].iter().any(|h| h == tip) {
            heads[i].push(tip.to_string());
        }
    }
}

enum Carrying {
    Stopped(String),
    NotSaid(String),
}

impl Carrying {
    fn words(&self) -> &str {
        match self {
            Carrying::Stopped(w) | Carrying::NotSaid(w) => w,
        }
    }
}

/// What became of the builds of a step that a person merges without one, since they read that it has none.
fn began_meanwhile(forge: &dyn Forge, step: &Step) -> Option<String> {
    unbuilt::began_since(forge, step.pr, &step.tip, step.newest.without()?)
}

const BUILDS_POLL: std::time::Duration = std::time::Duration::from_secs(15);
const BUILDS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30 * 60);

fn builds_poll() -> std::time::Duration {
    std::env::var("MURDOCK_BUILDS_POLL_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(BUILDS_POLL, std::time::Duration::from_millis)
}

fn trunk_moved(git: &Git, trunk: &str, tip: &str) -> Result<bool> {
    git.fetch_branch("origin", trunk)?;
    Ok(!git.is_ancestor(&on_origin(trunk), tip))
}

fn run_on_host(forge: &dyn Forge, plan: &Plan) -> Result<Report> {
    let Some(top) = plan.steps.last() else { return Ok(Report::ok(Vec::new())) };
    let ids: Vec<u64> = plan.steps.iter().map(|s| s.pr).collect();
    let stop = |landed: usize, reason: String, next| {
        let log = plan.steps[..landed].iter().map(|step| {
            format!(
                "{MERGED}{} {} → {} ({} commit{}, {})",
                step.pr,
                step.branch,
                plan.trunk,
                step.lands.len(),
                crate::text::plural(step.lands.len()),
                plan.strategy.label()
            )
        });
        let log: Vec<String> = log.collect();
        match plan.steps.get(landed) {
            Some(at) => Report::stopped(log, Stopped::at(&at.branch, reason, next)),
            None => Report::ok(log),
        }
    };
    if ids.len() > 1
        && let Err(e) = forge.link_stack(&ids, &plan.trunk)
    {
        let reason =
            format!("Couldn’t link the pull requests on {}. Nothing merged. {e:#}", forge.kind().label());
        return Ok(stop(0, reason, Next::Again));
    }
    let req = MergeRequest {
        strategy: plan.strategy,
        message: None,
        close_source_branch: plan.stay.is_empty() && !plan.keep,
        kept: plan.keep,
        head: Some(top.tip.clone()),
        named: None,
        told: Told::Fine,
    };
    let named: Vec<(u64, Option<&str>)> = plan.steps.iter().map(|s| (s.pr, Some(s.tip.as_str()))).collect();
    let answer = Merge::step(title::merge_pr(top.pr, &plan.trunk), || {
        rules::merge_stack(forge, &named, &plan.trunk, &req)
    });
    Ok(match answer {
        Merge::Landed(landed) => stop(landed.len(), String::new(), Next::Again),
        Merge::Unknown { landed, why, asked } => stop(landed.len(), why, Next::CheckHost(asked)),
        Merge::Refused { landed, why } => {
            let reason = format!("Merging through #{} into {}: {why:#}", top.pr, plan.trunk);
            stop(landed.len(), reason, Next::Again)
        }
    })
}
