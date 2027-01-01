use std::collections::HashMap;

use anyhow::{Context, Result, bail};

use super::deed::{Act, Changed, Deed};
use super::effect::{Effect, in_log, named};
use super::links::{self, Link};
use super::placed::Followed;
use super::plan::{Sent, To, news, open_of, title};
use super::{
    Back, Look, MayLand, NotHere, Planned, Restacked, Store, Tracked, Yes, exact, hold_back, ids, lacks_fold,
    left_reason, move_all, no_marks, pr_of, restack_in_memory, strs, upload, waits_for, waits_says,
};
use crate::brand::CLI;
use crate::flow::{Next, Report, Stopped};
use crate::forge::{Before, ErrorKind, Forge, NewComment, PrState, post::post};
use crate::git::journal::Recording;
use crate::git::{CommitMessage, Git, Move, twelve};
use crate::notice::GitSaid;
use crate::progress::{self, Progress};
use crate::review::words::{self, Unsent};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    Squash { onto: String },
    Append,
}

/// A branch a fold moves, and where it was when that was shown: here and on origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    pub branch: String,
    /// The open pull request it has.
    pub pr: Option<u64>,
    /// What it sits on once it moved.
    pub onto: String,
    pub tip: String,
    pub over: Option<String>,
    pub pushed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub branch: String,
    pub parent: String,
    pub tip: String,
    pub parent_tip: String,
    pub pr: Option<u64>,
    pub parent_pr: Option<u64>,
    pub commits: Vec<String>,
    pub shape: Shape,
    pub message: CommitMessage,
    pub children: Vec<String>,
    pub checked_out: bool,
    /// What it does to pull requests: its own closes, and what goes to the branch moves to the parent.
    pub deeds: Vec<Deed>,
    /// How often the parent's pull request was approved without this code.
    pub approvals: u64,
    /// Every branch it moves, the parent first and then each after the one it sits on.
    pub moves: Vec<Moved>,
    /// What was taken off a branch on origin and comes back there with the folded one.
    pub puts_back: Vec<Back>,
    /// Somebody deleted the folded one on origin.
    pub deleted: bool,
    /// The commits it sends that were never pushed, a sentence for what gets them.
    pub news: Vec<String>,
    /// The new titles and descriptions that go with what it pushes, or stay.
    pub words: Vec<Unsent>,
    /// What the host is told is one stack afterwards.
    pub link: Option<Link>,
    /// What sits elsewhere here first, as its pull request does.
    pub followed: Vec<Followed>,
    /// What merged before and is on nothing but a branch it moves.
    pub drops: Vec<String>,
}

impl Plan {
    pub fn message_text(&self) -> String {
        if self.message.body.is_empty() {
            self.message.subject.clone()
        } else {
            format!("{}\n\n{}", self.message.subject, self.message.body)
        }
    }

    /// Whether it does what somebody has to say yes to.
    pub fn asks(&self) -> bool {
        !self.deeds.is_empty()
            || !self.drops.is_empty()
            || self.approvals > 0
            || !self.puts_back.is_empty()
            || self.deleted
            || self.pushes()
    }

    pub fn pushes(&self) -> bool {
        self.moves.iter().any(|m| m.pushed)
    }

    fn sends(&self) -> Vec<&str> {
        self.moves.iter().filter(|m| m.pushed).map(|m| m.branch.as_str()).collect()
    }

    /// The steps of a run, in order.
    pub fn steps(&self) -> Vec<String> {
        let mut steps = Vec::new();
        if self.pushes() {
            steps.push(title::upload(&self.sends()));
        }
        steps.push(title::fold(&self.branch, &self.parent));
        steps.extend(self.moves[1..].iter().map(|m| title::rebase(&m.branch, &m.onto)));
        steps.push(title::delete_branch(&self.branch));
        steps.extend(self.deeds.iter().map(|d| match &d.act {
            Act::Move { to } => title::retarget(d.pr, to),
            _ => title::close_folded(d.pr),
        }));
        steps.extend(self.words.iter().filter_map(Unsent::step));
        steps.extend(self.link.as_ref().map(Link::title));
        steps
    }

    /// What that is, a line each.
    pub fn costs(&self) -> Vec<String> {
        let first = self.deeds.iter().map(Deed::says).chain(self.approved());
        let deleted = self.deleted.then(|| {
            format!("{} is gone from origin, and what it has goes into {}", self.branch, self.parent)
        });
        let first = first.chain(self.puts_back.iter().map(Back::to_string)).chain(deleted);
        let followed = self.followed.iter().map(Followed::to_string);
        followed
            .chain(first)
            .chain(self.drops.iter().cloned())
            .chain(self.news.iter().cloned())
            .chain(self.of_words())
            .chain(self.link.as_ref().map(Link::title))
            .collect()
    }

    fn of_words(&self) -> impl Iterator<Item = String> + '_ {
        self.words.iter().flat_map(|u| u.step().into_iter().chain(u.stays()))
    }

    /// Every branch it moves with where that is, a line each.
    pub fn says_where(&self) -> Vec<String> {
        self.moves.iter().map(|m| m.says(&self.parent)).collect()
    }

    /// The whole of it for a person who reads and does not type: a sentence each, with no commit. A code or a pin is
    /// of [`Self::costs`] and [`Self::says_where`], which name the commits.
    pub fn plain(&self) -> Vec<String> {
        let link = self.link.as_ref().map(Link::plain).into_iter().collect();
        [self.plain_costs(), self.plain_moves(), link].concat()
    }

    pub fn plain_costs(&self) -> Vec<String> {
        let deeds = self.deeds.iter().map(|d| match &d.act {
            Act::Close { .. } => d.in_words("with a note that says where its code went"),
            Act::Move { .. } => d.in_words(""),
        });
        let approved = self.parent_pr.filter(|_| self.approvals > 0).map(|id| {
            let s = crate::text::plural(self.approvals as usize);
            format!("#{id} was approved before this code was in it ({} approval{s}).", self.approvals)
        });
        let back = self.puts_back.iter().map(Back::plain);
        let deleted = self.deleted.then(|| {
            let (branch, parent) = (&self.branch, &self.parent);
            format!("Somebody deleted {branch} on origin. What it has still goes into {parent}.")
        });
        let new =
            self.drops.iter().chain(&self.news).cloned().chain(self.words.iter().filter_map(Unsent::step));
        let new = new.map(|n| format!("{n}.")).chain(self.words.iter().filter_map(Unsent::stays));
        let followed = self.followed.iter().map(|f| format!("{f}."));
        followed.chain(deeds).chain(approved).chain(back).chain(deleted).chain(new).collect()
    }

    pub fn plain_moves(&self) -> Vec<String> {
        let (branch, parent) = (&self.branch, &self.parent);
        let went = match self.pr.filter(|_| !self.deleted) {
            Some(_) => format!("{branch} is deleted here, and stays on origin."),
            None => format!("{branch} is deleted here."),
        };
        self.moves.iter().flat_map(|m| m.plain(parent)).chain([went]).collect()
    }

    /// What comes of it, in one sentence.
    pub fn sums_up(&self) -> String {
        let (branch, parent) = (&self.branch, &self.parent);
        let here = match self.checked_out {
            true => format!(" {parent} is checked out instead, and no file changes."),
            false => String::new(),
        };
        format!("What {branch} changes goes into {parent}, and the two are one change from then on.{here}")
    }

    /// The log of a run as a person is told it: by the numbers of the pull requests, with no commit. What the fold
    /// does each time, deleting its own branch, is left out.
    pub fn told(&self, mut report: Report) -> Report {
        let (what, into) = (named(self.pr, &self.branch), named(self.parent_pr, &self.parent));
        let gone = format!("{} deleted (was ", self.branch);
        let mut log = std::mem::take(&mut report.done).into_iter();
        // The commits it went from and to.
        log.next();
        report.done = log
            .filter(|line| !line.starts_with(&gone))
            .map(|line| {
                if let Some(did) = line.strip_prefix(&format!("{}: ", self.parent)) {
                    return match did.strip_prefix("folded") {
                        Some(" and pushed") => format!("Folded {what} into {into} and pushed it"),
                        Some(rest) => format!("Folded {what} into {into}{rest}"),
                        None => format!("{what} is not folded into {into} here"),
                    };
                }
                if line
                    .split_once(": ")
                    .is_some_and(|(_, did)| did.trim_start_matches("not ").starts_with("restacked"))
                {
                    return line;
                }
                let deed = self.deeds.iter().find_map(|d| {
                    let id = d.pr;
                    let rest = line.strip_prefix(&format!("#{id} "))?;
                    Some(match &d.act {
                        Act::Move { to } => format!("#{id} now targets {to}"),
                        _ if rest.starts_with("declined") => format!("Declined #{id}"),
                        _ => format!("The host closed #{id}"),
                    })
                });
                deed.unwrap_or(line)
            })
            .collect();
        report
    }

    fn approved(&self) -> Option<String> {
        let (id, n) = (self.parent_pr?, self.approvals);
        let s = crate::text::plural(n as usize);
        (n > 0).then(|| format!("#{id} was approved without this code ({n} approval{s})"))
    }

    pub fn describe(&self) -> String {
        let n = self.commits.len();
        let commits = if n == 1 { "1 commit".to_string() } else { format!("{n} commits") };
        match self.shape {
            Shape::Squash { .. } => {
                format!("{} becomes one commit with {}'s {commits} folded in", self.parent, self.branch)
            }
            Shape::Append => format!("{} gains {}'s {commits} as they are", self.parent, self.branch),
        }
    }
}

impl Moved {
    fn plain(&self, parent: &str) -> Vec<String> {
        let Self { branch, onto, tip, over, pushed, .. } = self;
        let does = match (branch == parent, pushed) {
            (true, true) => format!("{branch} gets its code, here and on origin."),
            (true, false) => format!("{branch} gets its code here. It is not pushed."),
            (false, true) => format!("{branch} moves on top of {onto}, here and on origin."),
            (false, false) => format!("{branch} moves on top of {onto} here. It is not pushed."),
        };
        let more = match over {
            Some(over) if *pushed && over != tip => {
                Some(format!("What origin has of {branch} now is replaced by what is here."))
            }
            None if *pushed => Some(format!("Origin does not have {branch} yet.")),
            _ => None,
        };
        [does].into_iter().chain(more).collect()
    }

    fn says(&self, parent: &str) -> String {
        let Self { branch, tip, over, pushed, .. } = self.clone();
        let at = twelve(&tip);
        let will = match (branch == parent, pushed) {
            (true, true) => format!("Fold into {branch} at {at} and push it"),
            (true, false) => format!("Fold into {branch} at {at}"),
            // By its name: the commit it is at is the branch's.
            (false, pushed) => format!("{} at {at}", Effect::Restack { pr: None, branch, pushed }.will()),
        };
        let over = match over {
            Some(over) if pushed && over != tip => format!(", over {} on origin", twelve(&over)),
            None if pushed => ", which origin does not have".to_string(),
            _ => String::new(),
        };
        will + &over
    }
}

/// The branch is checked out here and its parent in another worktree: after a fold both would be on the parent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenTwice {
    pub parent: String,
    /// Takes the other one off the branch, with every file as it is. Not `checkout`, which ends a merge begun there.
    pub run: String,
}

impl OpenTwice {
    pub fn why(&self) -> String {
        format!("{} is open in another worktree, and folding here would put both on it.", self.parent)
    }
}

impl std::fmt::Display for OpenTwice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} First run `{}`: it changes no file there.", self.why(), self.run)
    }
}

impl std::error::Error for OpenTwice {}

/// The same for somebody who asked for the fold, not only for its plan.
pub fn tried(e: anyhow::Error) -> anyhow::Error {
    if e.is::<OpenTwice>() { anyhow::anyhow!("Nothing was changed. {e}") } else { e }
}

/// What a run needs beside the plan. It is of the same commits.
struct Ready {
    look: Look,
    store: Store,
    /// What the parent becomes.
    folded: String,
    moves: Vec<Move>,
    bases: Vec<(String, String, String)>,
}

/// The checkout that has the parent goes with it, as in a restack, and where it cannot nothing is folded. Nor where
/// this one would go to the parent too: of two checkouts of one branch, a commit in one takes back the other's.
fn refuse_in_the_way(git: &Git, Plan { branch, checked_out, .. }: &Plan, into: &Move) -> Result<()> {
    let held = git.checkouts()?;
    let Some(path) = held.get(&into.branch) else { return Ok(()) };
    if *checked_out && Git::open(path)?.in_progress()?.is_none() {
        let at = crate::text::shell_arg(&path.display().to_string());
        bail!(OpenTwice { parent: into.branch.clone(), run: format!("git -C {at} switch --detach") })
    }
    let Some(why) = Git::cannot_follow(path, &into.from, &into.to)? else { return Ok(()) };
    bail!(
        "{branch} was not folded; nothing was changed: {} is checked out at {}, and {why}. Commit it or put it \
         aside, or finish what is in progress there, then fold again",
        into.branch,
        path.display()
    )
}

/// Asks the host and origin anew, so that a second one finds what changed since the first was shown. What would
/// stop the run is said here already.
pub fn plan(git: &Git, forge: &dyn Forge, branch: &str) -> Result<Plan> {
    Ok(read(git, forge, branch, None)?.0)
}

/// Refuses a fold that would put back what somebody took off a branch on origin. What such a branch has dropped
/// here too, and gets again from one it sits on, nobody can drop there any more: that is said and goes on.
/// `folded`: what the parent becomes. One that sits on another that stays where it is gets none of that.
fn refuse_taken_off(
    git: &Git,
    look: &Look,
    plan: &Plan,
    stack: &Store,
    (folded, moves): (&str, &[Move]),
) -> Result<Vec<Back>> {
    let (branch, parent) = (plan.branch.as_str(), plan.parent.as_str());
    let sent = plan.moves.iter().filter(|m| m.pushed || m.branch == parent).map(|m| m.branch.as_str());
    let mut back = Vec::new();
    for b in [branch].into_iter().chain(sent) {
        if b == branch && look.is_gone(b) {
            continue;
        }
        let lost = look.refuse_taken_off(git, stack, b)?;
        let moved = moves.iter().find(|m| m.branch == b);
        let (mut comes, rest) = match moved.is_none_or(|m| git.is_ancestor(folded, &m.to)) {
            true => lost.part(git, &plan.tip)?,
            false => (Vec::new(), lost),
        };
        if let Some(m) = moved {
            comes.extend(rest.part(git, &m.to)?.0);
        }
        back.extend(comes.into_iter().map(|c| Back {
            branch: b.to_string(),
            commit: Some(c),
            theirs: None,
            maybe: super::exact::is_kept(stack, b),
        }));
    }
    Ok(back)
}

/// The host is asked first, then origin in one look, and what is read here after that is read of the commits
/// that look saw.
fn read(git: &Git, forge: &dyn Forge, branch: &str, text: Option<&str>) -> Result<(Plan, Ready)> {
    forge.invalidate_cache();
    let mut stack = Store::load(git)?;
    let followed = super::placed::hear_of(git, forge, &mut stack, branch);
    let mut store = stack.clone();
    let Some(t) = store.get(branch) else {
        bail!("{branch} is not tracked; there is nothing under it to fold into");
    };
    let parent = t.parent.clone();
    let Some((parent_of, parent_base)) = store.get(&parent).map(|t| (t.parent.clone(), t.base.clone()))
    else {
        bail!("{branch} sits on {parent}, which is not a branch of the stack; merge it instead");
    };
    let pr = pr_of(git, forge, branch)?.filter(|p| p.state == PrState::Open);
    if let Some(p) = &pr
        && !p.author_is_me
    {
        bail!("#{} from {branch} is {}'s pull request, not mine to fold", p.id, p.author);
    }
    if super::bases::named(&super::shared_branches(git), &parent) {
        bail!("{parent} is a branch other work lands on; merge {branch} into it instead");
    }
    let parent_pr = pr_of(git, forge, &parent)?;
    if let Some(p) = parent_pr.as_ref().filter(|p| p.state == PrState::Merged) {
        bail!(
            "#{} from {parent} has merged, so nothing goes into it any more; {} first",
            p.id,
            super::AFTER_MERGE
        );
    }
    let parent_pr = parent_pr.filter(|p| p.state == PrState::Open);
    if let Some(p) = &parent_pr
        && !p.author_is_me
    {
        bail!("#{} from {parent} is {}'s pull request; nothing of mine folds into it", p.id, p.author);
    }
    let mut deeds = Vec::new();
    let closes = pr.clone();
    if let Some(p) = &pr {
        deeds.push(Deed::closes(&forge.get_pr(p.id)?, "it is folded".into()));
    }
    let onto = forge.list_open_prs()?.into_iter().filter(|p| p.destination_branch == branch);
    deeds.extend(onto.map(|p| Deed::moves(&p, &parent)));
    let approvals = match &parent_pr {
        Some(p) => forge.get_pr(p.id)?.approvals,
        None => 0,
    };
    let children = store.children(branch);
    let mut order = vec![parent.clone()];
    order.extend(store.descendants(&parent).into_iter().filter(|b| b != branch));
    let open = open_of(git, forge, &strs(&order))?;
    let number = |b: &str| open.iter().find(|(of, _)| *of == b).map(|(_, pr)| pr.id);
    let mine: Vec<&str> = open.iter().filter(|(_, pr)| pr.author_is_me).map(|(b, _)| *b).collect();
    let all = [&[branch], &*strs(&order)].concat();
    let mut look = Look::before_moving(git, &[&*all, &*strs(&stack.ancestors(&parent))].concat())?;
    look.hear(git, forge);
    look.refuse_unpulled(git, &all)?;
    // The same fold again has what the first had.
    let again = |of: &str, n: &NotHere| of == parent && n.folded == branch;
    for of in &all {
        if let Some(n) = waits_for(git, &stack, of).filter(|n| !again(of, n)) {
            bail!("{branch} was not folded; nothing was changed: {}", waits_says(git, of, n));
        }
    }
    let seen = |b: &str| look.pair(b).map(|(at, over)| (at.to_string(), over.map(str::to_string)));
    let (tip, _) = seen(branch).with_context(|| format!("{branch}: no such branch here"))?;
    let (base, over) = seen(&parent).with_context(|| format!("{parent}: no such branch here"))?;
    if !git.is_ancestor(&base, &tip) {
        bail!("{branch} does not descend from {parent}'s tip; restack it first");
    }
    if git.rebased_branches().iter().any(|b| b == branch) {
        bail!("{branch} was not folded; nothing was changed: {}", crate::git::Unfinished::Rebase.says());
    }
    if let Some(path) = git.worktree_of(branch)? {
        bail!(
            "{branch} is checked out in the worktree at {}, and a fold deletes it: remove that worktree first",
            path.display()
        );
    }
    let mut commits = git.subjects(&base, &tip)?;
    if commits.is_empty() {
        bail!("{branch} has no commits of its own over {parent}; nothing to fold");
    }
    commits.reverse();
    let shape = match git.subjects(&parent_base, &base)?.len() {
        0 => Shape::Squash { onto: base.clone() },
        1 => Shape::Squash { onto: git.rev_parse(&format!("{base}^"))? },
        _ => Shape::Append,
    };
    let mut message = git.head_message_of(&base)?;
    let listed = commits.iter().map(|s| format!("- {s}")).collect::<Vec<_>>().join("\n");
    message.body = if message.body.is_empty() { listed } else { format!("{}\n\n{listed}", message.body) };
    let mut plan = Plan {
        deeds,
        approvals,
        moves: vec![Moved {
            branch: parent.clone(),
            pr: parent_pr.as_ref().map(|p| p.id),
            onto: parent_of.clone(),
            tip: base.clone(),
            over,
            pushed: parent_pr.is_some(),
        }],
        puts_back: Vec::new(),
        deleted: look.is_gone(branch),
        news: Vec::new(),
        words: Vec::new(),
        link: None,
        followed,
        drops: Vec::new(),
        tip,
        parent_tip: base,
        branch: branch.to_string(),
        pr: pr.map(|p| p.id),
        parent_pr: parent_pr.map(|p| p.id),
        commits,
        shape,
        message,
        children,
        checked_out: git.current_branch().ok().as_deref() == Some(branch),
        parent: parent.clone(),
    };
    let folded = match &plan.shape {
        Shape::Squash { onto } => {
            let text = text.map(str::to_string).unwrap_or_else(|| plan.message_text());
            git.commit_tree(&git.tree_of(&plan.tip)?, onto, &text)?
        }
        Shape::Append => plan.tip.clone(),
    };
    let into = Move { branch: parent.clone(), from: plan.parent_tip.clone(), to: folded.clone() };
    refuse_in_the_way(git, &plan, &into)?;
    for c in &plan.children {
        if let Some(t) = store.branches.get_mut(c) {
            t.parent = parent.clone();
        }
    }
    store.branches.remove(branch);
    let mut tips: HashMap<String, String> =
        order.iter().filter_map(|b| Some((b.clone(), seen(b)?.0))).collect();
    tips.insert(parent.clone(), folded.clone());
    // Nothing moves yet, so no step of it is shown as done.
    let quiet = Progress::planned([]).attach();
    let worked_out = restack_in_memory(git, &store, &order[1..], tips, &no_marks);
    drop(quiet);
    let (mut moves, mut bases) = match worked_out? {
        Planned::Moves(moves, bases) => (moves, bases),
        Planned::Stop(Restacked::Conflict(c)) => {
            let onto = if c.parent == parent { branch } else { &c.parent };
            bail!(
                "{branch} was not folded; nothing was changed: {b} does not go onto {} with that in it. {}. \
                 Rebase {b} onto {onto} first",
                c.parent,
                c.clashes(),
                b = c.branch
            )
        }
        Planned::Stop(r) => bail!("{branch} was not folded; nothing was changed: {r:?}"),
    };
    if let Some(held) = hold_back(git, &store, &mut moves, &mut bases)? {
        bail!("{branch} was not folded; nothing was changed: {}", left_reason(&held.left, "fold"));
    }
    let moved: Vec<String> = moves.iter().map(|m| m.branch.clone()).collect();
    plan.drops = super::alone::drops(git, forge, &store, &moved)?;
    plan.moves.extend(moves.iter().map(|m| Moved {
        branch: m.branch.clone(),
        pr: number(&m.branch),
        onto: store.get(&m.branch).map(|t| t.parent.clone()).unwrap_or_default(),
        tip: m.from.clone(),
        over: seen(&m.branch).and_then(|(_, over)| over),
        pushed: mine.contains(&m.branch.as_str()),
    }));
    plan.puts_back = refuse_taken_off(git, &look, &plan, &stack, (&folded, &moves))?;
    if plan.pushes() {
        plan.puts_back.extend(look.theirs(git, &stack, branch, false)?);
        for m in plan.moves.iter().filter(|m| m.pushed) {
            plan.puts_back.extend(look.theirs(git, &stack, &m.branch, true)?);
        }
    }
    let sent: Vec<Sent<'_>> = plan
        .moves
        .iter()
        .filter_map(|m| {
            let to = To::Pr(m.pr.filter(|_| m.pushed)?);
            let folded = (m.branch == parent).then(|| seen(branch).and_then(|(_, over)| over)).flatten();
            Some(Sent { branch: &m.branch, to, over: m.over.iter().cloned().chain(folded).collect() })
        })
        .collect();
    plan.news = news(git, &store, &sent, Some((&parent, branch)))?;
    let gets = plan.moves.iter().filter(|m| m.pushed).filter_map(|m| m.pr);
    plan.words = words::planned_all(git, forge, gets)?;
    if plan.moves.len() > 1 {
        let does =
            links::Does { from: branch, to: &parent, closes: closes.as_ref(), replaced: None, through: None };
        plan.link = links::after(git, forge, &stack, &store, &does);
    }
    // Without origin nobody knows whether a teammate's commit is on one of them.
    if let Some(why) = look.unasked().filter(|_| plan.asks()) {
        bail!("{branch} was not folded; nothing was changed: {why}");
    }
    let to_parent = plan.deeds.iter().find(|d| matches!(d.act, Act::Move { .. }));
    if let Some(d) = to_parent.filter(|_| !plan.moves[0].pushed && plan.moves[0].over.is_none()) {
        bail!(
            "{branch} was not folded; nothing was changed: #{} would go to {parent}, which is not on origin. Push {parent} first",
            d.pr
        );
    }
    Ok((plan, Ready { look, store, folded, moves, bases }))
}

pub fn run(git: &Recording, forge: &dyn Forge, plan: &Plan, message: Option<&str>) -> Result<Report> {
    let (branch, parent) = (plan.branch.as_str(), plan.parent.as_str());
    let (now, ready) = read(git, forge, branch, message).map_err(tried)?;
    if now != *plan {
        bail!(Changed(format!(
            "{branch}, {parent} or what sits on them changed since this was shown, so nothing was done; look again"
        )));
    }
    super::placed::follow(git, forge, branch)?;
    let Ready { mut look, mut store, folded: new_tip, moves, bases } = ready;
    let before = Store::load(git)?.get(branch).cloned();
    let kept_as = before.clone().map(|t| Tracked { base: plan.tip.clone(), ..t });
    look.note(git);
    let folded = Move { branch: parent.to_string(), from: plan.parent_tip.clone(), to: new_tip.clone() };
    let moves: Vec<Move> = [folded].into_iter().chain(moves).collect();
    moves.iter().try_for_each(|m| look.moved(&m.branch, &m.to))?;
    let stood = moves.iter().map(|m| (m.branch.as_str(), m.from.as_str())).chain([(branch, &*plan.tip)]);
    for (b, at) in stood {
        if let Some(why) = since(git, b, at) {
            bail!(Changed(format!("{branch} was not folded; nothing was changed: {b} {why}; look again")));
        }
    }

    look.while_still(branch);
    let goes = plan.sends();
    let known = plan.moves.iter().filter(|m| goes.contains(&&*m.branch)).map(|m| (m.branch.as_str(), m.pr));
    if let Some(who) = look.taken_over(known) {
        bail!(Changed(format!("{branch} was not folded; nothing was changed: {who}; look again")));
    }
    let new = |look: &Look, b: &str| look.pair(b).is_some_and(|(at, over)| over != Some(at));
    let asked = goes.iter().filter(|b| new(&look, b)).count();
    let was = look.pair(parent).and_then(|(_, over)| over.map(str::to_string));
    let yes = Yes { puts_back: &plan.puts_back, ..Yes::default() };
    let sent = match goes.is_empty() {
        true => Ok(()),
        false => progress::run(title::upload(&goes), || upload(git, &mut look, &goes, &yes)),
    };
    let went = asked - goes.iter().filter(|b| new(&look, b)).count();
    let unsure = match sent {
        Err(e) if went == 0 && !e.is::<MayLand>() => {
            return Err(e.context(format!("{branch} was not folded; nothing was changed")));
        }
        // It went, and that could not be written down.
        Err(_) if went == asked => None,
        sent => sent.err(),
    };

    let folding = progress::step(title::fold(branch, parent));
    let steps: Vec<_> =
        plan.moves[1..].iter().map(|m| progress::step(title::rebase(&m.branch, &m.onto))).collect();
    let (stays, mut wrong) = match goes.is_empty() {
        // Nothing went anywhere, so it is all of it or nothing.
        true => match move_all(git, &moves)? {
            None => Default::default(),
            Some(busy) => {
                let why = busy.split("fold").1.map(|s| s.reason).unwrap_or_default();
                bail!("{branch} was not folded; nothing was changed: {why}");
            }
        },
        false => move_here(git, &moves),
    };
    folding.done();
    steps.into_iter().for_each(progress::Running::done);
    let is_here = |b: &str| !stays.iter().any(|(m, _)| m.branch == b);
    let on_origin = |b: &str| unsure.is_none() && goes.contains(&b);

    let mut log: Vec<String> = plan.followed.iter().map(Followed::to_string).collect();
    log.push(format!("{}: {} → {}", plan.describe(), twelve(&plan.parent_tip), twelve(&new_tip)));
    let pushed = |b: &str| match goes.contains(&b) {
        true if unsure.is_some() => ", and it is not known whether origin took it",
        true => " and pushed",
        false => "",
    };
    let did = |b: &str, what: &str| match is_here(b) {
        true => format!("{what}{}", pushed(b)),
        false if on_origin(b) => format!("{what} on origin, and not here"),
        false => format!("not {what} here"),
    };
    log.push(format!("{parent}: {}", did(parent, "folded")));
    log.extend(bases.iter().map(|(b, ..)| {
        let number = plan.moves.iter().find(|m| m.branch == *b).and_then(|m| m.pr);
        format!("{}: {}", in_log(number, b), did(b, "restacked"))
    }));
    log.extend(look.unasked().map(super::unasked_note));
    wrong.extend(stays.iter().map(|(m, why)| {
        let (b, to) = (&m.branch, twelve(&m.to));
        let there =
            if on_origin(b) { format!("{b} is at {to} on origin") } else { format!("{b} goes to {to}") };
        let then = match b == parent {
            // What it got goes on top of the fold, and what sits on it follows.
            true => {
                let rebase = super::onto_fold(git, b, &m.to, &m.from);
                format!("{rebase}, then `{CLI} restack {b}`, brings it level")
            }
            false => format!("`{CLI} restack {b}` brings it level"),
        };
        format!("{there} and was not moved here: it {why}. {then}")
    }));
    let by_hand = |log: Vec<String>, what: &str, e: anyhow::Error, deeds: &[Deed]| {
        let left: Vec<String> = deeds.iter().map(Deed::says).collect();
        let left =
            if left.is_empty() { String::new() } else { format!(". Not done either: {}", left.join("; ")) };
        let mut raw = GitSaid::default();
        let why = format!("{what}: {}{left}", raw.plain(&e));
        Ok(Report::stopped(log, Stopped::at(branch, raw.after(why), Next::ByHand)))
    };
    let meanwhile = match unsure.is_none() && !goes.is_empty() {
        true => changed_there(git, forge, &look, plan),
        false => None,
    };
    // A commit made on it while that went up is nowhere else, and what is not in the parent here is on it.
    let late = since(git, branch, &plan.tip);
    // Somebody may have checked out another since, or the parent in another worktree.
    let on_it = git.current_branch().ok().as_deref() == Some(branch);
    let taken = on_it.then(|| git.checkouts().ok()?.remove(parent)).flatten();
    let mut gone = false;
    let kept = late.is_some() || meanwhile.is_some() || taken.is_some() || !is_here(parent);
    if !kept
        && on_it
        && let Err(e) = git.point_head_at(parent)
    {
        return by_hand(log, &format!("moving HEAD to {parent}"), e, &plan.deeds);
    }
    if let Some(t) = before.filter(|_| kept) {
        let base = if is_here(parent) { plan.tip.clone() } else { t.base.clone() };
        store.branches.insert(branch.to_string(), Tracked { base, ..t });
    }
    for (b, base, _) in bases.into_iter().filter(|(b, ..)| is_here(b)) {
        if let Some(t) = store.branches.get_mut(&b) {
            t.base = base;
        }
    }
    // What the push wrote down.
    let sent = Store::load(git)?;
    for (b, t) in &mut store.branches {
        let sent = sent.get(b);
        t.upstream = sent.and_then(|t| t.upstream.clone());
        t.pushed = sent.map(|t| t.pushed.clone()).unwrap_or_default();
        (t.seen, t.kept) = sent.map(|t| (t.seen.clone(), t.kept.clone())).unwrap_or_default();
    }
    let earlier = lacks_fold(git, &store, parent).map(|n| [&*n.had, std::slice::from_ref(&n.fold)].concat());
    if let Some(t) = store.branches.get_mut(parent) {
        let from = plan.parent_tip.clone();
        // A push of it takes nothing back.
        if !is_here(parent) && on_origin(parent) {
            t.in_sync(parent, &was.unwrap_or_else(|| from.clone()));
        }
        let had = earlier.into_iter().flatten().chain([plan.tip.clone()]).collect();
        let folded = branch.to_string();
        t.not_here = (!is_here(parent)).then(|| NotHere { fold: new_tip.clone(), from, folded, had });
    }
    if let Err(e) = store.save(git, &format!("fold {branch} into {parent}")) {
        return by_hand(log, "recording the fold in the stack store", e, &plan.deeds);
    }
    if late.is_some() && meanwhile.is_none() && is_here(parent) {
        log.push(format!("{branch} kept, on {parent}: it has a commit since. Restack it"));
    } else if let Some(path) = taken.filter(|_| meanwhile.is_none() && is_here(parent)) {
        log.push(format!("{branch} kept: {parent} was checked out at {} meanwhile", path.display()));
    } else if kept {
        log.push(format!("{branch} kept"));
    } else {
        let deleted = progress::run(title::delete_branch(branch), || git.delete_branch(branch, &plan.tip));
        // Somebody took it up in the moment since that was asked.
        let taken_up = || match since(git, branch, &plan.tip) {
            Some(_) if git.branch_exists(branch) => {
                Some(format!(", on {parent}: it has a commit since. Restack it"))
            }
            _ => {
                let path = git.checkouts().ok()?.remove(branch)?;
                Some(format!(": it was checked out at {} meanwhile", path.display()))
            }
        };
        match deleted {
            Ok(()) => {
                gone = true;
                log.push(format!("{branch} deleted (was {})", twelve(&plan.tip)));
            }
            Err(e) => {
                let Some(why) = taken_up() else {
                    return by_hand(log, &format!("deleting {branch}"), e, &plan.deeds);
                };
                store.branches.extend(kept_as.map(|t| (branch.to_string(), t)));
                if let Err(e) = store.save(git, &format!("keep {branch}")) {
                    return by_hand(log, "recording the fold in the stack store", e, &plan.deeds);
                }
                log.push(format!("{branch} kept{why}"));
            }
        }
    }
    let stops = |mut why: Vec<String>, wrong: Vec<String>| {
        why.extend(wrong);
        Stopped::at(branch, why.join(". "), Next::ByHand)
    };
    let left: Vec<String> = plan.deeds.iter().map(Deed::says).collect();
    let left = if left.is_empty() { String::new() } else { format!(" Not done: {}.", left.join("; ")) };
    if let Some(e) = unsure {
        let mut raw = GitSaid::default();
        let why = format!(
            "{}. The fold is kept here, and no pull request was touched.{}",
            raw.plain(&e),
            left.trim_end_matches('.')
        );
        let then = format!(
            "`{CLI} push --all` then sends it, or finds it there; do the rest on the host after that"
        );
        let why = why.trim_end_matches('.').to_string();
        let mut stop = stops(vec![why], [wrong, vec![then]].concat());
        stop.reason = raw.after(stop.reason);
        return Ok(Report::stopped(log, stop));
    }
    // A pull request closed now would say that its code is in a parent that has it nowhere.
    let meanwhile = meanwhile.or_else(|| {
        let nowhere = !is_here(parent) && !on_origin(parent);
        nowhere.then(|| format!("{parent} has the fold neither here nor on origin"))
    });
    if let Some(why) = meanwhile {
        let why = format!("{why}. No pull request was touched.{left}");
        return Ok(Report::stopped(log, stops(vec![why.trim_end_matches('.').to_string()], wrong)));
    }

    let body = folded_body(plan.parent_pr, parent, &new_tip);
    for (i, deed) in plan.deeds.iter().enumerate() {
        let id = deed.pr;
        let closes = matches!(deed.act, Act::Close { .. });
        let done = deed.run(forge, Some(&body)).and_then(|already| {
            // A host may call it merged once the pushed parent holds its head.
            if closes && already.is_some() {
                post(forge, id, &NewComment::general(&body), Before::Unread)?;
            }
            Ok(already.is_none())
        });
        log.push(match done {
            Err(e) => {
                let so = if ErrorKind::lost(&e) { "may have been done" } else { "was not done" };
                let what = format!("{}, which {so}", deed.says());
                return by_hand(log, &what, e, &plan.deeds[i + 1..]);
            }
            Ok(_) if !closes => format!("#{id} ({}) now goes to {parent}", deed.branch),
            Ok(true) => format!("#{id} declined: {body}"),
            Ok(false) => format!("#{id} closed by the host: {body}"),
        });
    }
    let went = plan.words.iter().filter_map(|u| words::send_along(git, forge, u.id));
    log.extend(went.flat_map(|w| w.lines()));
    log.extend(links::told(forge, plan.link.as_ref(), None));
    Ok(match wrong.is_empty() {
        // Every pull request it closes was closed by now.
        true => Report { gone, ..Report::ok(log) },
        false => Report::stopped(log, stops(Vec::new(), wrong)),
    })
}

/// What `branch` got here since it was at `at`.
pub(super) fn since(git: &Git, branch: &str, at: &str) -> Option<String> {
    match git.rev_parse(branch) {
        Ok(now) if now == at => None,
        Ok(now) => Some(match git.commits(at, &now) {
            Ok(new) if !new.is_empty() && git.is_ancestor(at, &now) => {
                format!("got {} here meanwhile", ids(&new).join(", "))
            }
            _ => format!("moved to {} here meanwhile", twelve(&now)),
        }),
        Err(_) => Some("is gone here".to_string()),
    }
}

/// Moves here what went to origin, each that still stands where it was. Those that stay, with why; and what is
/// wrong with any that moved.
fn move_here<'a>(git: &Git, moves: &'a [Move]) -> (Vec<(&'a Move, String)>, Vec<String>) {
    let is_there = |m: &Move| git.rev_parse(&m.branch).is_ok_and(|at| at == m.to);
    let (mut stay, mut wrong) = (Vec::new(), Vec::new());
    match git.move_branches(moves) {
        Ok(()) => return (stay, wrong),
        Err(e) if moves.iter().all(is_there) => wrong.push(format!("{e:#}")),
        Err(_) => {}
    }
    for m in moves.iter().filter(|m| !is_there(m)) {
        match git.move_branches(std::slice::from_ref(m)) {
            Ok(()) => {}
            Err(e) if is_there(m) => wrong.push(format!("{e:#}")),
            Err(e) => stay.push((
                m,
                since(git, &m.branch, &m.from).unwrap_or_else(|| format!("could not move: {e:#}")),
            )),
        }
    }
    (stay, wrong)
}

/// What somebody did to the folded branch on origin while the fold went there.
fn changed_there(git: &Git, forge: &dyn Forge, look: &Look, plan: &Plan) -> Option<String> {
    let (branch, parent) = (plan.branch.as_str(), plan.parent.as_str());
    let did = match exact::since(git, look, branch) {
        Ok(did) => did?,
        Err(e) => {
            return Some(format!(
                "the fold is on origin, and origin could not be asked after it whether somebody changed {branch} meanwhile: {e:#}"
            ));
        }
    };
    if did.deleted {
        // A host that finds its head in the parent calls it merged, and may delete it.
        forge.invalidate_cache();
        let merged = plan.pr.is_some_and(|id| forge.get_pr(id).is_ok_and(|p| p.state == PrState::Merged));
        return (!merged).then(|| {
            format!("somebody deleted {branch} on origin while the fold went, and {parent} has what it had")
        });
    }
    let mut says = Vec::new();
    if !did.put_on.is_empty() {
        says.push(format!(
            "somebody put {} on {branch} on origin while the fold went, and it is not in {parent}. `{CLI} pull {branch}`, then `{CLI} restack {branch}`, puts it on {parent} here",
            ids(&did.put_on).join(", ")
        ));
    }
    if !did.taken_off.is_empty() {
        says.push(format!(
            "somebody took {} off {branch} on origin while the fold went, and {parent} has it now",
            ids(&did.taken_off).join(", ")
        ));
    }
    Some(match says.is_empty() {
        true => format!("somebody moved {branch} on origin while the fold went"),
        false => says.join(". "),
    })
}

fn folded_body(parent_pr: Option<u64>, parent: &str, sha: &str) -> String {
    let short = &sha[..sha.len().min(7)];
    match parent_pr {
        Some(id) => format!("folded into #{id} in {short}"),
        None => format!("folded into {parent} in {short}"),
    }
}
