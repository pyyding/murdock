//! What a person is told once a push is done, in the window, the command line and on the phone, and of a restack or
//! a sync in the window and on the phone. The command line prints the log of those as it is.

use super::Submitted;
use super::alone::Last;
use super::effect::{Effect, named, named_in_log, restacked};
use crate::flow::{Left, Next, Report, Stopped};
use crate::forge::PullRequest;
use crate::git::{Commit, Git, twelve};
use crate::notice::Said;
use crate::text::{and, in_quotes, plural};

pub const NOTHING_NEW: &str = "Nothing new to push";

const STAYS_LOCAL: &str = "no code host is connected, so";

impl Submitted {
    /// Whether anything went to origin or changed on the host.
    fn did_something(&self) -> bool {
        !matches!(self, Submitted::Open { sent: false, .. } | Submitted::Kept { sent: false, .. })
    }

    pub fn says(&self) -> String {
        match self {
            Submitted::Created(o) => format!("Opened #{} onto {}", o.pr.id, o.pr.destination_branch),
            Submitted::Open { pr, sent: true } => format!("Pushed #{}", pr.id),
            Submitted::Open { pr, sent: false } => format!("{NOTHING_NEW} to #{}", pr.id),
            Submitted::Retargeted { pr, sent: true } => {
                format!("Pushed #{}, now onto {}", pr.id, pr.destination_branch)
            }
            Submitted::Retargeted { pr, sent: false } => {
                format!("#{} now targets {}", pr.id, pr.destination_branch)
            }
            Submitted::Kept { branch, sent, .. } => {
                let went =
                    if *sent { format!("Pushed {branch}") } else { format!("{NOTHING_NEW} from {branch}") };
                format!("{went}; {STAYS_LOCAL} it stays a local pull request")
            }
            Submitted::Words(w) => match w.what() {
                Some(what) => format!("Reviewers see the new {what} of #{}", w.id),
                None => String::new(),
            },
            Submitted::Linked { prs, refused: None } => format!("Linked {}", one_stack(prs)),
            Submitted::Linked { prs, refused: Some(why) } => {
                format!("The host did not link {}: {why}", one_stack(prs))
            }
        }
    }
}

/// A line for each pull request something was done with.
pub fn push_lines(done: &[Submitted]) -> Vec<String> {
    let line = |s: &Submitted| {
        let said = [&[s.says()], s.unasked()].concat();
        said.into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join(". ")
    };
    done.iter().filter(|s| s.did_something()).map(line).collect()
}

/// The whole push in one sentence: "Pushed #1 and #2, and opened #3". None where nothing went.
pub fn push_sentence(done: &[Submitted]) -> Option<String> {
    let did: Vec<&Submitted> = done.iter().filter(|s| s.did_something()).collect();
    if let [one @ Submitted::Retargeted { .. }] = did[..] {
        return Some(one.says());
    }
    let (mut pushed, mut opened, mut moved, mut kept) = (vec![], vec![], vec![], vec![]);
    let (mut linked, mut updated, mut refused) = (vec![], vec![], vec![]);
    for s in did {
        match s {
            Submitted::Created(o) => opened.push(format!("#{}", o.pr.id)),
            Submitted::Open { pr, .. } => pushed.push(format!("#{}", pr.id)),
            Submitted::Retargeted { pr, sent } => {
                pushed.extend(sent.then(|| format!("#{}", pr.id)));
                moved.push(format!("#{} onto {}", pr.id, pr.destination_branch));
            }
            Submitted::Kept { branch, .. } => kept.push(branch.clone()),
            Submitted::Linked { refused: Some(_), .. } => refused.push(s.says()),
            Submitted::Linked { prs, .. } if pushed.is_empty() && *prs == opened => {
                linked.push("them as one stack".into())
            }
            Submitted::Linked { prs, .. } => linked.push(one_stack(prs)),
            Submitted::Words(w) => {
                let Some(what) = w.what() else { continue };
                let id = format!("#{}", w.id);
                match pushed.iter_mut().find(|p| **p == id) {
                    Some(p) => p.push_str(&format!(" with its new {what}")),
                    None => updated.push(format!("the {what} of {id}")),
                }
            }
        }
    }
    let all = |of: &[String]| and(&of.iter().map(String::as_str).collect::<Vec<_>>());
    if !kept.is_empty() {
        let stay =
            if kept.len() == 1 { "it stays a local pull request" } else { "they stay local pull requests" };
        return Some(format!("Pushed {}; {STAYS_LOCAL} {stay}", all(&kept)));
    }
    let clauses =
        [("pushed", pushed), ("opened", opened), ("moved", moved), ("updated", updated), ("linked", linked)];
    let clauses: Vec<String> = clauses
        .iter()
        .filter(|(_, of)| !of.is_empty())
        .map(|(verb, of)| format!("{verb} {}", all(of)))
        .collect();
    let (last, rest) = clauses.split_last()?;
    let whole = if rest.is_empty() { last.clone() } else { format!("{}, and {last}", rest.join(", ")) };
    Some([vec![crate::notice::capitalised(&whole)], refused].concat().join(". "))
}

/// What a pull gets, as "get Carla’s 3 commits", or what it takes off where that is all: `gone` commits.
pub fn gets(came: &[Commit], gone: usize) -> String {
    let (n, mut who) = (came.len(), came.iter().map(|c| c.author.as_str()).collect::<Vec<_>>());
    who.sort_unstable();
    who.dedup();
    match who[..] {
        [] => format!("take off {gone} commit{} that origin has no more", plural(gone)),
        [one] => {
            format!("get {one}’s {}commit{}", if n == 1 { String::new() } else { format!("{n} ") }, plural(n))
        }
        [one, other] => format!("get {n} commits from {one} and {other}"),
        _ => format!("get {n} commits from {} people", who.len()),
    }
}

/// Commits by their titles, as a note names them.
fn titles(of: &[Commit]) -> String {
    const NAMED: usize = 10;
    let mut all: Vec<_> = of.iter().map(|c| crate::text::in_quotes(&c.message.subject)).take(NAMED).collect();
    if of.len() > NAMED {
        all.push(format!("and {} more", of.len() - NAMED));
    }
    all.join(", ")
}

/// What a pull or a restack leaves to the person of the submodules here: git moves none of them along.
pub fn submodules(git: &Git) -> Option<String> {
    let work = git.work_here().ok()?;
    let all = work.elsewhere();
    let (are, there) = match all[..] {
        [] => return None,
        [_] => ("is a submodule at another commit", "it"),
        _ => ("are submodules at other commits", "them"),
    };
    let says = "than the branch says: `git submodule update` brings";
    Some(format!("{} {are} {says} {there} there", crate::text::and(&all)))
}

/// What origin had and has no more, which a pull takes off here.
pub(super) fn gone_there(gone: &[Commit]) -> String {
    let n = gone.len();
    format!("Takes off {n} commit{} that origin had and has no more: {}", plural(n), titles(gone))
}

/// What was dropped or rewritten here, and a pull of only theirs has as it was.
pub(super) fn back(old: &[Commit]) -> String {
    let comes = crate::text::one_or(old.len(), "comes", "come");
    format!("{} {comes} back, which I dropped or rewrote here", titles(old))
}

/// What was made here and goes with a pull of only theirs. `unsent`: it is known that they never went up.
pub(super) fn leave(branch: &str, mine: &[Commit], unsent: bool) -> String {
    let (n, them) = (mine.len(), crate::text::one_or(mine.len(), "it", "them"));
    let leave = crate::text::one_or(n, "leaves", "leave");
    format!(
        "My {n} commit{}{} {leave} {branch}: {}. Undo brings {them} back",
        plural(n),
        if unsent { " never pushed" } else { "" },
        titles(mine)
    )
}

/// Why nobody but a person can say what becomes of `mine`.
pub(super) fn not_known(mine: &[Commit]) -> String {
    let n = mine.len();
    format!("My {n} commit{} may have been on origin and taken off: {}", plural(n), titles(mine))
}

/// The same for who pulls by a command, which leaves all of mine.
pub(super) fn has_still(branch: &str, n: usize, maybe: bool) -> String {
    let (cli, it) = (crate::brand::CLI, crate::text::one_or(n, "it", "them"));
    format!(
        "Somebody {} {n} commit{} off there that {branch} still has: `{cli} pull {branch} --theirs` \
         takes {it} off here too",
        if maybe { "may have taken" } else { "took" },
        plural(n)
    )
}

/// What somebody took off origin, and this branch has still, but not as it was there.
pub(super) fn reworded(there: &[Commit]) -> String {
    let n = there.len();
    let it = crate::text::one_or(n, "it", "them");
    format!(
        "Somebody took {n} commit{} off origin that I changed here since: {}. This takes {it} off here too",
        plural(n),
        titles(there)
    )
}

pub(super) fn waits(mine: usize) -> String {
    format!("my {mine} commit{} {}", plural(mine), crate::text::one_or(mine, "stays here", "stay here"))
}

/// What a pull did. `pushes`: something here is still to go up.
pub(super) fn pulled(
    branch: &str,
    (came, gone): (&[Commit], usize),
    (mine, unsent): (&[Commit], bool),
    pushes: bool,
) -> String {
    let did = match came {
        [] => format!("took off {gone} commit{} that origin has no more", plural(gone)),
        _ => {
            let off = format!(", took off {gone} commit{} that origin has no more", plural(gone));
            format!("got {}{}", &gets(came, gone)["get ".len()..], if gone > 0 { &off } else { "" })
        }
    };
    let left = (!mine.is_empty()).then(|| format!(". {}", leave(branch, mine, unsent)));
    let push = if pushes { ". Push when ready" } else { "" };
    format!("Pulled {branch}: {did}{}{push}", left.unwrap_or_default())
}

pub(super) fn one_stack(prs: &[String]) -> String {
    format!("{} as one stack", and(&prs.iter().map(String::as_str).collect::<Vec<_>>()))
}

/// Pull request `id` goes `to` a branch, where `b` sits on another here, `to` is `gone` from origin, or it shows
/// `more` than `b` has of its own.
pub(super) fn astray(
    (id, to): (u64, &str),
    b: &str,
    sits: Option<&str>,
    (gone, more, lost): (bool, bool, bool),
    theirs: Option<&str>,
) -> String {
    let at = goes_to(id);
    let goes = match (gone, sits) {
        (true, _) => format!("{at}{to}, which is not on origin any more"),
        (false, Some(on)) => format!("{at}{to}, and {b} sits on {on} here"),
        (false, None) => format!("{at}{to}, which does not have all that {b} sits on"),
    };
    let goes = if more { format!("{goes}, so it shows commits that are not {b}'s own") } else { goes };
    match (gone, sits) {
        (true, None) if let Some(who) = theirs => {
            format!("{goes}. Ask {who} to put it back there, or decline #{id}")
        }
        (true, None) => format!("{goes}. Push {to} to put it back there, or decline #{id}"),
        (true, Some(on)) => format!("{goes}. Push {b} to move #{id} onto {on}"),
        (false, None) if lost => format!("{goes}. {}", pull_then_restack(to, b)),
        _ => goes,
    }
}

/// What the stack here followed the host in, before what `ran` did.
pub(super) fn first(followed: &[super::placed::Followed], mut ran: Report) -> Report {
    ran.done.splice(0..0, followed.iter().map(super::placed::Followed::to_string));
    ran
}

pub(super) fn pull_then_restack(parent: &str, b: &str) -> String {
    format!("Pull {parent}, then restack {b}")
}

/// `lost`, which `parent` has no more on origin, is still under `b`, and shows on `to` with a push of that.
pub(super) fn shows_lost(to: &super::plan::To, (b, parent): (&str, &str), lost: &[Commit]) -> String {
    let (n, s) = (lost.len(), plural(lost.len()));
    let (are, them) = if n == 1 { ("is", "it") } else { ("are", "them") };
    let titles: Vec<String> = lost.iter().map(|c| in_quotes(&c.message.subject)).collect();
    let titles = and(&titles.iter().map(String::as_str).collect::<Vec<_>>());
    format!(
        "{} shows {n} commit{s} that {are} not on {parent} any more on origin: {titles}. {}, to keep {them} out",
        to.first(),
        pull_then_restack(parent, b)
    )
}

fn goes_to(id: u64) -> String {
    format!("#{id} goes to ")
}

/// `pr`, which went to `merged`, was closed by a person or by the host as that merged.
pub(super) fn closed(pr: &PullRequest, merged: &str) -> String {
    let b = &pr.source_branch;
    format!(
        "#{} is closed, and went to {merged}, which merged; {b} stays here with no open pull request",
        pr.id
    )
}

/// `c`, which sat on `b`, keeps the commits of that as it is deleted.
pub(super) fn takes_along(c: &str, b: &str) -> String {
    format!("{c} keeps the commits of {b}")
}

/// Its branch sits on `to` from now on, which origin does not have.
pub(super) fn stays_onto(id: u64, from: &str, to: &str) -> String {
    format!("#{id} still goes to {from}, as origin has no {to}")
}

/// `b` merged, and origin gave no answer, or lost a commit of trunk, just before it would have gone.
pub(super) fn not_sure_now(b: &str) -> Left {
    Left::of(b, format!("{b} is kept: origin changed or did not answer while this ran. Sync again"))
}

/// A restack of `b` would drop the last copy of what merged.
pub(super) fn has_the_last(git: &Git, b: &str, last: &Last) -> Left {
    let what = the_last(git, &last.commits);
    let at: Vec<&str> = last.at.iter().map(|at| twelve(at)).collect();
    let says = match last.unsure {
        true => format!(
            "{b} is not restacked: origin did not answer, so nobody can tell that {what}, which merged, is anywhere \
             else. Try again once it does"
        ),
        false => format!(
            "{b} is not restacked: it has the last of {what}, which merged and is nowhere else now. Restack {b} to let \
             that go, or make a branch at {} to keep it",
            and(&at)
        ),
    };
    Left::of(b, says)
}

/// The same as a person restacks it.
pub(super) fn lets_the_last_go(git: &Git, b: &str, last: &Last) -> String {
    let at: Vec<&str> = last.at.iter().map(|at| twelve(at)).collect();
    let now =
        if last.unsure { "may be nowhere else, as origin did not answer" } else { "is nowhere else now" };
    format!("{b} lets go of {}, which merged and {now}, at {}", the_last(git, &last.commits), and(&at))
}

fn the_last(git: &Git, commits: &[String]) -> String {
    let title =
        |at: &String| git.head_message_of(at).map_or_else(|_| twelve(at).into(), |m| in_quotes(&m.subject));
    let titles: Vec<String> = commits.iter().take(3).map(title).collect();
    match commits.len() {
        n if n > 3 => format!("{n} commits, the newest {}", titles[0]),
        _ => and(&titles.iter().map(String::as_str).collect::<Vec<_>>()),
    }
}

/// Somebody deleted `b` on origin, and a sync leaves it here `with` what sits on it. `open`: its pull request, without
/// which it could be deleted here. Nobody can put back the branch of somebody else's.
pub(super) fn deleted_there(b: &str, with: &[String], open: Option<&PullRequest>) -> Left {
    let with: Vec<&str> = with.iter().map(String::as_str).collect();
    let with = if with.is_empty() { String::new() } else { format!(" with {}", and(&with)) };
    let (then, short) = match open {
        Some(PullRequest { id, author, author_is_me: false, .. }) => (
            format!("Ask {author} to put it back there, or decline #{id}"),
            format!("ask {author}, or decline #{id}"),
        ),
        Some(PullRequest { id, .. }) => (
            format!("Push {b} to put it back there, which asks first, or decline #{id}"),
            format!("push it, or decline #{id}"),
        ),
        None => (super::plan::send_again_or_delete(&[b]), "push it, or delete it here too".to_string()),
    };
    let long = format!("{b} stays as it is here{with}: somebody deleted it on origin. {then}");
    let says = format!("Somebody deleted {b} on origin. It stays here: {short}");
    Left { at_length: Some(long), ..Left::of(b, says) }
}

/// `b` merged as pull request `id` with commits that are not here, and has others since.
pub(super) fn since_it_merged(b: &str, id: u64) -> Left {
    let why = format!("#{id} merged with commits that are not here, and {b} has some since");
    Left::of(b, format!("{why}. Push {b}, or delete it if nobody needs them"))
}

/// `b` has commits that its pull request `id`, which was declined, did not have.
pub(super) fn since_it_was_declined(b: &str, id: u64) -> Left {
    let why = format!("#{id} was declined, and {b} has commits since, so all of it stays as it is");
    Left::of(b, format!("{why}. Push {b} for a new pull request, or delete it"))
}

/// The checkout is not on the branch it was on, which may be `gone`.
pub(super) fn on_another(now: &str, gone: Option<&String>) -> String {
    let why = gone.map(|b| went(b)).unwrap_or_default();
    format!("{ON}{now} now{why}")
}

/// The same read back: where the checkout is now, and which branch it left as that is deleted.
pub(super) fn left_for(line: &str) -> Option<(&str, &str)> {
    line.strip_prefix(ON)?.strip_suffix(" is deleted")?.split_once(" now, as ")
}

const ON: &str = "The checkout is on ";

fn went(b: &str) -> String {
    format!(", as {b} is deleted")
}

/// What a merge came to, as the window says it: what merged first, then what stopped it, then the rest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landed {
    pub prs: Vec<u64>,
    pub into: String,
    /// Which pull request it stopped at, that one's branch, and why.
    pub stopped: Option<(u64, String, String)>,
    /// What else the run did, as its log has it.
    pub also: Vec<String>,
}

/// [`Landed`] as it is told: what went wrong, whole, and what was done, a sentence each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    pub title: String,
    pub wrong: Option<String>,
    pub did: Vec<String>,
}

/// More numbers than this are counted in the title and named under it.
const NAMED: usize = 3;

impl Landed {
    pub fn all(prs: Vec<u64>, into: impl Into<String>) -> Self {
        Self { prs, into: into.into(), stopped: None, also: Vec::new() }
    }

    /// `ran` of `plan`, which merged `prs`.
    pub fn of(plan: &super::merge::Plan, prs: Vec<u64>, ran: &Report) -> Self {
        let stopped = ran.stopped.as_ref().map(|s| {
            let at = plan.steps.iter().find(|x| s.at.as_deref() == Some(&x.branch)).or(plan.steps.first());
            at.map_or((0, String::new(), s.why()), |x| (x.pr, x.branch.clone(), s.why()))
        });
        let also = ran.done.iter().filter(|l| !l.starts_with(super::merge::MERGED)).cloned().collect();
        Self { prs, into: plan.trunk.clone(), stopped, also }
    }

    /// The title and the rest, with what `synced` did in the checkout after it.
    pub fn says(&self, synced: Option<&Report>) -> Said {
        let Told { title, wrong, did } = self.told(synced);
        let rest = match (&self.stopped, wrong) {
            (_, None) => did,
            (Some(_), Some(why)) => [vec![why], did].concat(),
            (None, Some(why)) => {
                let at = did.iter().take_while(|l| l.starts_with("Merged ")).count();
                [&did[..at], &[why], &did[at..]].concat()
            }
        };
        Said { title, detail: (!rest.is_empty()).then(|| rest.join(". ")) }
    }

    /// The same in its parts, for a window that has room for each.
    pub fn told(&self, synced: Option<&Report>) -> Told {
        let names: Vec<String> = self.prs.iter().map(|id| format!("#{id}")).collect();
        let named = and(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let merged = match names.len() {
            0 => "Nothing merged".to_string(),
            1..=NAMED => format!("Merged {named}"),
            n => format!("Merged {n} PRs"),
        };
        let title = match &self.stopped {
            None => format!("{merged} into {}", self.into),
            Some((id, ..)) => format!("{merged}. Stopped at #{id}"),
        };
        let mut did: Vec<String> =
            (names.len() > NAMED).then(|| format!("Merged {named}")).into_iter().collect();
        let mut wrong = self.stopped.as_ref().map(|(.., why)| why.clone());
        match synced {
            None => did.extend(receipts(&still_open(&self.prs, &self.also))),
            Some(report) => {
                let (stop, rest) = self.after(report);
                match &wrong {
                    None => wrong = stop,
                    Some(_) => did.extend(stop),
                }
                did.extend(rest);
            }
        }
        let plain = |s: String| crate::notice::plain_sentence(s.trim_end_matches('.'));
        Told { title, wrong: wrong.map(plain), did: did.into_iter().map(plain).collect() }
    }

    /// Whether it stopped over a commit made here, which is said whole with what to do about it. The rest is on the page.
    fn over_mine(&self) -> bool {
        self.stopped.as_ref().is_some_and(|(.., why)| why.contains(super::plan::DURING))
    }

    /// What the sync could not do, where the checkout is, what it did, and at the end the branches that went. A toast
    /// has room for only so much: beside a problem, what went as planned is on the page and not here.
    fn after(&self, synced: &Report) -> (Option<String>, Vec<String>) {
        let lines: Vec<String> = still_open(&self.prs, self.also.iter().chain(&synced.done));
        let (on, lines): (Vec<_>, Vec<_>) = lines.into_iter().partition(|l| l.starts_with(ON));
        let (mut gone, did): (Vec<_>, Vec<_>) =
            lines.into_iter().partition(|l| matches!(Effect::of(l), Some(Effect::Delete { .. })));
        if self.over_mine() {
            return (None, on);
        }
        // The one the checkout was on is named there.
        let left = |l: &str| on.iter().any(|on| on.ends_with(&went(l.split(": ").next().unwrap_or(l))));
        gone.retain(|l| !left(l));
        // What the one it stopped at shows is put right with what stopped it.
        let astray = self.stopped.as_ref().map(|(id, ..)| goes_to(*id));
        let did: Vec<_> =
            did.into_iter().filter(|l| !astray.as_ref().is_some_and(|a| l.starts_with(a))).collect();
        // It is not restacked for the commit that kept it from merging, which is said.
        let theirs = |why: &str| why.contains(" pushed to it") || why.contains(" commits off it");
        let same = |s: &&Stopped| {
            let at =
                self.stopped.as_ref().is_some_and(|(_, b, why)| s.at.as_deref() == Some(b) && theirs(why));
            at && s.next == Next::ByHand
        };
        // The same stop once more, with another button's name at its end, and what else the sync stopped at after it.
        let again = |s: &&Stopped| {
            let first = |why: &str| {
                why.lines().next().and_then(|l| l.split(". ").next()).unwrap_or_default().to_string()
            };
            self.stopped.as_ref().is_some_and(|(_, b, why)| {
                s.at.as_deref() == Some(b.as_str()) && first(why) == first(&s.reason)
            })
        };
        let stop = synced.stopped.as_ref().filter(|s| !same(s)).and_then(|s| match again(&s) {
            true => crate::notice::plain(&s.reason).split_once('\n').map(|(_, more)| more.to_string()),
            false => Some(s.told()),
        });
        let left: Vec<String> = synced.left.iter().map(|l| l.says.clone()).collect();
        if self.stopped.is_none() && synced.stopped.is_none() && left.is_empty() {
            return (None, [on, receipts(&did), receipts(&gone)].concat());
        }
        let odd: Vec<String> = did.into_iter().filter(|l| Effect::of(l).is_none()).collect();
        (stop, [left, on, receipts(&odd)].concat())
    }
}

/// The lines without where one of `merged` was pointed on its way.
fn still_open<'a>(merged: &[u64], lines: impl IntoIterator<Item = &'a String>) -> Vec<String> {
    let on_its_way =
        |l: &str| matches!(Effect::of(l), Some(Effect::Retarget { pr, .. }) if merged.contains(&pr));
    lines.into_iter().filter(|l| !on_its_way(l)).cloned().collect()
}

/// The lines of a stack's merge into `into` with the window's sentence for those it merged, in place of the log's.
pub fn merged_in_one(prs: &[u64], into: &str, done: &[String]) -> Vec<String> {
    let said = (!prs.is_empty()).then(|| Landed::all(prs.to_vec(), into).says(None));
    let rest = still_open(prs, done.iter().filter(|l| !l.starts_with(super::merge::MERGED)));
    said.into_iter().flat_map(|s| [Some(s.title), s.detail]).flatten().chain(rest).collect()
}

const ADOPTED: &str = ": tracked onto ";

/// How a line of a run ends for a branch that was restacked and whose push did not go through.
pub(crate) const NOT_PUSHED: &str = ", not pushed";

/// A line of a run as a person is told it, or none where only what is written down here changed.
pub fn receipt(line: &str) -> Option<String> {
    if let Some(effect) = Effect::of(line) {
        return Some(effect.did());
    }
    // It did not get everywhere, and `why` says how far.
    if let Some((of, why)) = line.split_once(": restacked") {
        return Some(format!("Restacked {}{why}", named_in_log(of)));
    }
    if let Some((of, why)) = line.split_once(": not restacked") {
        return Some(format!("{} is not restacked{why}", named_in_log(of)));
    }
    if line.ends_with(", base updated") || line.contains(ADOPTED) {
        return None;
    }
    Some(line.into())
}

/// The lines of a run as the window tells them: what was restacked together is in one, and a branch the stack took
/// in by itself is named.
pub fn receipts(done: &[String]) -> Vec<String> {
    let restack = |line: &String| match Effect::of(line)? {
        Effect::Restack { pr, branch, pushed } => Some((named(pr, &branch), pushed)),
        _ => None,
    };
    let as_one = |a: &String, b: &String| restack(a).zip(restack(b)).is_some_and(|((_, a), (_, b))| a == b);
    let say = |run: &[String]| match run {
        [one] => match one.split_once(ADOPTED) {
            Some((b, onto)) => Some(format!("{b} stacks on {onto}")),
            None => receipt(one),
        },
        many => {
            let of: Vec<(String, bool)> = many.iter().filter_map(restack).collect();
            let names: Vec<&str> = of.iter().map(|(b, _)| b.as_str()).collect();
            Some(restacked(&and(&names), of.first()?.1))
        }
    };
    done.chunk_by(as_one).filter_map(say).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge::fake::FakeForge;
    use crate::forge::fake::opens;
    use crate::forge::{CreatePr, Forge, ProviderKind, PullRequest};
    use crate::stack::Opened;

    fn prs(n: usize) -> Vec<PullRequest> {
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        let open = |i| {
            let req = CreatePr { title: format!("Title {i}"), ..opens(&format!("feat-{i}"), "main") };
            forge.create_pr(&req).unwrap()
        };
        (1..=n).map(open).collect()
    }

    /// What merged is in the title, whole, and the branches that went are at the end.
    #[test]
    fn a_merge_says_what_merged_before_all_else() {
        let done = [
            "export-1: merged, branch deleted",
            "#8 export-2: destination export-1 → main",
            "#8 goes to main, which does not have all that export-2 sits on",
        ];
        let on = on_another("main", Some(&"export-1".to_string()));
        let stop = Stopped::at("export-2", "export-2 is not restacked", Next::ByHand);
        let synced = Report::stopped(done.map(String::from).into_iter().chain([on]).collect(), stop);
        let stopped = Some((8, "export-2".to_string(), "Carla Mendes pushed to it".to_string()));
        let said = Landed { stopped, ..Landed::all(vec![7], "main") }.says(Some(&synced));
        assert_eq!(said.title, "Merged #7. Stopped at #8");
        assert_eq!(
            said.detail.unwrap(),
            "Carla Mendes pushed to it. The checkout is on main now, as export-1 is deleted"
        );
        let moved = ["#8 export-2: destination export-1 → test", "#9 export-3: destination export-2 → test"]
            .map(String::from)
            .to_vec();
        let both = Landed { also: moved.clone(), ..Landed::all(vec![7, 8], "test") };
        let one = "#9 now targets test";
        assert_eq!(both.says(None).detail.unwrap(), one, "#8 merged, and #9 is open");
        assert_eq!(both.says(Some(&Report::ok(Vec::new()))).detail.unwrap(), one);
        let all = Landed::all(vec![7, 8, 9, 10], "main").says(None);
        assert_eq!(
            (&*all.title, all.detail.as_deref()),
            ("Merged 4 PRs into main", Some("Merged #7, #8, #9 and #10"))
        );
        let one = Landed::all(vec![7], "main").says(Some(&synced));
        assert_eq!(one.title, "Merged #7 into main");
        assert!(one.detail.unwrap().contains("Stopped at export-2: export-2 is not restacked"));
        let mut agreed = synced.clone();
        let stays = format!("export-2{}Carla pushed to it. Pull export-2 first", super::super::STAYS);
        agreed.left.push(crate::flow::Left::of("export-2", stays));
        agreed.stopped = None;
        let all = Landed::all(vec![7], "main").says(Some(&agreed)).detail.unwrap();
        assert!(all.starts_with("export-2 is not restacked: "), "{all}");
        assert!(all.contains("The checkout is on main now, as export-1 is deleted"), "{all}");
        let refused = Some((8, "export-2".to_string(), "it needs 1 approval".to_string()));
        let said = Landed { stopped: refused, ..Landed::all(vec![7], "main") }.says(Some(&synced));
        assert!(
            said.detail.unwrap().contains("Stopped at export-2: export-2 is not restacked"),
            "another reason"
        );
        let left = "export-2 is not restacked. Pull export-2 first, then Merge again".to_string();
        let left = Landed { stopped: Some((8, "export-2".into(), left)), ..Landed::all(vec![7], "main") };
        assert!(!left.says(Some(&synced)).detail.unwrap().contains("Stopped at"), "said twice");
        let mut both = synced.clone();
        both.stopped = both.stopped.map(|s| s.and(Stopped::at("other", "it conflicts", Next::ByHand)));
        let both = left.says(Some(&both)).detail.unwrap();
        assert!(both.contains("Stopped at other: it conflicts"), "{both}");
        assert_eq!(both.matches("export-2 is not restacked").count(), 1, "{both}");
        let why = format!("“Fix it” was committed to export-2{}", super::super::plan::DURING);
        let mine =
            Landed { stopped: Some((8, "export-2".into(), why.clone())), ..Landed::all(vec![7], "main") };
        let on = "The checkout is on main now, as export-1 is deleted";
        assert_eq!(mine.says(Some(&synced)).detail.unwrap(), format!("{why}. {on}"));
    }

    /// The headline, and at most about two lines beside it.
    #[test]
    fn a_merge_beside_what_somebody_deleted_says_that_and_the_way_out() {
        use crate::forge::fake::{FakeForge, opens};
        use crate::forge::{Forge, ProviderKind};
        let done =
            ["#2 mid: destination low → main", "low: merged, branch deleted"].map(String::from).to_vec();
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        forge.create_pr(&opens("low", "main")).unwrap();
        let open = forge.create_pr(&opens("mid", "low")).unwrap();
        let left = vec![deleted_there("mid", &["top".to_string()], Some(&open))];
        let said = Landed::all(vec![1], "main").says(Some(&Report { left, ..Report::ok(done) }));
        assert_eq!(said.title, "Merged #1 into main");
        let short = "Somebody deleted mid on origin. It stays here: push it, or decline #2";
        assert_eq!(said.detail.unwrap(), short);
    }

    #[test]
    fn a_stacks_merge_is_told_the_phone_in_the_windows_words() {
        let log = |id: u64| format!("merged #{id} b{id} → main (1 commit)");
        let moved = "#9 b9: destination b8 → main".to_string();
        let done = [log(7), "#8 b8: destination b7 → main".to_string(), log(8), moved.clone()];
        let said = merged_in_one(&[7, 8], "main", &done);
        assert_eq!(said, ["Merged #7 and #8 into main".to_string(), moved]);
        let many: Vec<u64> = (7..=10).collect();
        let done: Vec<String> = many.iter().map(|id| log(*id)).collect();
        let said = merged_in_one(&many, "main", &done);
        assert_eq!(said, ["Merged 4 PRs into main", "Merged #7, #8, #9 and #10"]);
        assert!(merged_in_one(&[], "main", &[]).is_empty());
    }

    #[test]
    fn a_push_says_what_went_and_nothing_of_what_did_not() {
        let [a, b, c, d]: [PullRequest; 4] = prs(4).try_into().unwrap();
        let open = |pr: &PullRequest, sent| Submitted::Open { pr: pr.clone(), sent };
        let moved = |pr: &PullRequest, sent| Submitted::Retargeted { pr: pr.clone(), sent };
        let made = |pr: &PullRequest| Submitted::Created(Opened { pr: pr.clone(), unasked: Vec::new() });
        let kept =
            |branch: &str, sent| Submitted::Kept { branch: branch.into(), destination: "main".into(), sent };
        let link = |refused| Submitted::Linked { prs: vec!["#1".into(), "#2".into()], refused };
        for (done, says) in [
            (vec![open(&a, true)], Some("Pushed #1")),
            (vec![open(&a, false)], None),
            (vec![], None),
            (vec![open(&a, false), open(&b, true)], Some("Pushed #2")),
            (vec![open(&a, true), open(&b, true), open(&c, true)], Some("Pushed #1, #2 and #3")),
            (vec![made(&d)], Some("Opened #4")),
            (vec![open(&a, true), open(&b, true), made(&c)], Some("Pushed #1 and #2, and opened #3")),
            (vec![moved(&a, true)], Some("Pushed #1, now onto main")),
            (vec![made(&a), made(&b), link(None)], Some("Opened #1 and #2, and linked them as one stack")),
            (vec![open(&b, true), link(None)], Some("Pushed #2, and linked #1 and #2 as one stack")),
            (
                vec![open(&b, true), link(Some("409 Conflict".into()))],
                Some("Pushed #2. The host did not link #1 and #2 as one stack: 409 Conflict"),
            ),
            (vec![moved(&a, false)], Some("#1 now targets main")),
            (vec![moved(&a, false), open(&b, true)], Some("Pushed #2, and moved #1 onto main")),
            (
                vec![open(&a, true), moved(&b, true), made(&c)],
                Some("Pushed #1 and #2, opened #3, and moved #2 onto main"),
            ),
            (
                vec![kept("feat-1", true)],
                Some("Pushed feat-1; no code host is connected, so it stays a local pull request"),
            ),
            (
                vec![kept("feat-0", false), kept("feat-1", true), kept("feat-2", true)],
                Some("Pushed feat-1 and feat-2; no code host is connected, so they stay local pull requests"),
            ),
        ] {
            assert_eq!(push_sentence(&done).as_deref(), says, "{done:?}");
            assert_eq!(push_lines(&done).is_empty(), says.is_none(), "{done:?}");
        }
        assert_eq!(
            push_lines(&[open(&a, false), open(&b, true), made(&c)]),
            ["Pushed #2", "Opened #3 onto main"]
        );
        assert_eq!(open(&a, false).says(), "Nothing new to push to #1");
    }

    /// Every push of up to three pull requests: each is named exactly when something was done with it.
    #[test]
    fn a_push_names_each_pull_request_it_did_something_with_and_no_other() {
        let prs: [PullRequest; 3] = prs(3).try_into().unwrap();
        for kinds in (0..=3u32).flat_map(|n| (0..5usize.pow(n)).map(move |code| (n, code))) {
            let (n, mut code) = kinds;
            let mut done = Vec::new();
            for pr in prs.iter().take(n as usize).cloned() {
                done.push(match code % 5 {
                    0 => Submitted::Created(Opened { pr, unasked: Vec::new() }),
                    kind @ (1 | 2) => Submitted::Open { pr, sent: kind == 1 },
                    kind => Submitted::Retargeted { pr, sent: kind == 3 },
                });
                code /= 5;
            }
            let (said, lines) = (push_sentence(&done).unwrap_or_default(), push_lines(&done).join("\n"));
            for s in &done {
                let id = format!("#{}", s.pr().unwrap().id);
                let went = matches!(
                    s,
                    Submitted::Open { sent: true, .. } | Submitted::Retargeted { sent: true, .. }
                );
                let idle = matches!(s, Submitted::Open { sent: false, .. });
                assert_eq!(said.contains(&id), !idle, "{said}: {done:?}");
                assert_eq!(lines.contains(&id), !idle, "{lines}: {done:?}");
                let pushed = said.split(", and ").next().unwrap().split(", opened").next().unwrap();
                assert_eq!(pushed.starts_with("Pushed") && pushed.contains(&id), went, "{said}: {done:?}");
            }
        }
    }

    #[test]
    fn a_run_is_told_without_what_is_only_written_down_here() {
        let done = [
            "feat-z: tracked onto main, as #9 says",
            "feat-a: already rebased onto main, base updated",
            "#2 feat-b: destination feat-a → main",
            "feat-a: merged, branch deleted",
            "#2 feat-b: restacked and pushed",
            "feat-c: restacked and pushed",
            "#4 feat-d: restacked",
            "#5 feat-e: restacked, not pushed",
            "#6 feat-f: not restacked here",
        ]
        .map(String::from);
        let told = [
            "feat-z stacks on main, as #9 says",
            "#2 now targets main",
            "Deleted feat-a",
            "Restacked and pushed #2 and feat-c",
            "Restacked #4",
            "Restacked #5, not pushed",
            "#6 is not restacked here",
        ];
        assert_eq!(receipts(&done), told);
    }
}
