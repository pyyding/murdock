use anyhow::{Context, Result};

use super::read::{self, Reading, id_of};
use super::wire::*;
use super::{branch, moved, no, trouble};
use crate::brand::CLI;
use crate::flow::{Asked, Next, Report, Stopped};
use crate::forge::cache::as_here;
use crate::forge::unbuilt;
use crate::forge::{
    Before, BuildState, Comment, ErrorKind, Forge, InlineAnchor, MergeRequest, MergeStrategy, Moved,
    NewComment, PrState, PullRequest, Verdict, build_summary, rules, unsent,
};
use crate::git::Git;
use crate::git::journal::{self, By, Entry, Journal, Recording, Way};
use crate::git::undo::Undo;
use crate::review::{self, words};
use crate::session::{Answer, PartSent, Session, Shown};
use crate::stack::bases::Keep;
use crate::stack::decline::{self, Picks};
use crate::stack::effect::{self, After, Agreed, Effect, There, after_merge};
use crate::stack::offers::First;
use crate::stack::plan::{self as plans, Pin};
use crate::stack::{self, BranchInfo, Op, Store, Take, fold, merge, newer, said};
use crate::trace::{Flow, Outcome};
use crate::tracker;
use crate::usage;

pub(super) struct Ready {
    pub view: PlanView,
    run: Run,
    /// Whom the plan named, and all that its push asks.
    asks: stack::asked::Asks,
    pin: Option<Pin>,
    tasks: Vec<(u64, Vec<String>)>,
    /// What the merge it showed does to somebody else's pull requests.
    agreed: Agreed,
    /// Which branch a person said goes where, written down before it runs.
    answer: Option<(String, String)>,
}

#[derive(Default)]
struct Did {
    merged: Vec<u64>,
    agreed: Agreed,
}

pub(super) enum Run {
    Nothing,
    Push {
        parent: Option<String>,
    },
    Restack,
    /// The whole sync: what merged leaves the stack, and what sat on it moves on.
    Tidy,
    Sync,
    Pull {
        take: Take,
    },
    /// `again`: the plan said that a merge of it waits, and that this asks the host once more.
    Merge {
        id: u64,
        into: String,
        request: MergeRequest,
        shown: Option<merge::Shown>,
        again: bool,
    },
    MergeNumber {
        id: u64,
        into: String,
        request: MergeRequest,
        shown: Option<merge::Shown>,
        again: bool,
    },
    Schedule {
        id: u64,
        into: String,
        request: MergeRequest,
        shown: Option<merge::Shown>,
    },
    CancelAutoMerge(u64),
    MergeStack {
        plan: Box<merge::Plan>,
        again: bool,
    },
    Undo(Box<Entry>, Vec<stack::undo::Meets>),
    Open {
        parent: String,
    },
    Retarget {
        parent: String,
        shown: stack::WentTo,
    },
    PutOn {
        onto: String,
    },
    PushDraft {
        parent: String,
    },
    PushStack {
        top: String,
    },
    PushOver {
        seen: String,
    },
    PushTrunk,
    Fold(Box<fold::Plan>, Option<String>),
    Delete {
        seen: String,
    },
    Hide,
    Untrack {
        above: Vec<String>,
    },
    CleanUp {
        branches: Vec<String>,
    },
    Decline {
        plan: Box<decline::Plan>,
        picks: Picks,
        bases: Vec<String>,
    },
}

const THEIRS: &str = "theirs";
const BOTH: &str = "both";

fn take_as(take: Take) -> &'static str {
    match take {
        Take::Theirs => THEIRS,
        Take::Both => BOTH,
    }
}

fn take_of(how: &str) -> Result<Take> {
    match how {
        THEIRS => Ok(Take::Theirs),
        BOTH => Ok(Take::Both),
        _ => Err(no(400, "a pull knows no such choice")),
    }
}

const ONE: &str = "one";
const STACK: &str = "stack";
const KEEP: &str = "keep";
const DELETE: &str = "delete";

const TAKE_TREE: &str = "take_worktree";
const LEAVE_TREE: &str = "leave_worktree";

/// What was picked of a merge: the way it lands, whether its branches stay, and whether their worktrees go.
#[derive(Default, Clone, Copy)]
struct How<'a> {
    way: Option<&'a str>,
    keep: Option<bool>,
    trees: Option<bool>,
}

impl<'a> How<'a> {
    fn of(how: Option<&'a str>) -> Self {
        let mut picks = How::default();
        for word in how.into_iter().flat_map(|how| how.split(',')) {
            match word {
                KEEP => picks.keep = Some(true),
                DELETE => picks.keep = Some(false),
                TAKE_TREE => picks.trees = Some(true),
                LEAVE_TREE => picks.trees = Some(false),
                word => picks.way = Some(word),
            }
        }
        picks
    }

    fn id(self) -> String {
        let keep = self.keep.map(|keep| if keep { KEEP } else { DELETE });
        let trees = self.trees.map(|go| if go { TAKE_TREE } else { LEAVE_TREE });
        self.way.into_iter().chain(keep).chain(trees).collect::<Vec<_>>().join(",")
    }

    /// Whether a merge keeps its branches: as picked, else as the last one here was left.
    fn keeps(self, s: &Session) -> bool {
        self.keep.or(held_picks(s).keep_branches).unwrap_or(false)
    }

    /// Whether the worktrees of what merges go with it. No folder does that nobody ever ticked.
    fn takes_trees(self, s: &Session) -> bool {
        self.trees.or(held_picks(s).remove_worktree).unwrap_or(false)
    }

    fn remember(self, s: &Session) {
        let picks = {
            let mut held = s.merge_picks.lock().unwrap_or_else(|e| e.into_inner());
            let (was, held) = (held.clone(), &mut *held);
            // One that is as it was is not written.
            for (now, held) in [(self.keep, &mut held.keep_branches), (self.trees, &mut held.remove_worktree)]
            {
                *held = now.filter(|now| *now != held.unwrap_or(false)).or(*held);
            }
            if *held == was {
                return;
            }
            held.clone()
        };
        if let Err(e) = crate::config::Config::write_merge_picks(&s.repo, &picks) {
            tracing::warn!(target: "murdock::remote", "the merge picks were not kept: {e:#}");
        }
    }
}

fn held_picks(s: &Session) -> crate::config::MergePicks {
    s.merge_picks.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The picks as the phone sends them back: each press names all of them as they are after it.
fn picks_as(picks: Picks) -> String {
    let also = [(picks.moves, "move"), (picks.theirs, "theirs"), (picks.deletes, DELETE)];
    let reach = if picks.whole { STACK } else { ONE };
    [reach]
        .into_iter()
        .chain(also.into_iter().filter(|(on, _)| *on).map(|(_, word)| word))
        .collect::<Vec<_>>()
        .join(",")
}

fn picks_of(how: &str) -> Result<Picks> {
    let mut picks = Picks::default();
    for word in how.split(',') {
        match word {
            ONE => picks.whole = false,
            STACK => picks.whole = true,
            "move" => picks.moves = true,
            "theirs" => picks.theirs = true,
            DELETE => picks.deletes = true,
            _ => return Err(no(400, "a decline knows no such choice")),
        }
    }
    Ok(picks)
}

/// The question of the window and the command, with the pull requests that stand on it.
fn declining(s: &Session, branch: &str, id: u64, how: Option<&str>) -> Result<Ready> {
    let pr = s.pr_now(id)?;
    if pr.state != PrState::Open || pr.source_branch != branch {
        return Err(moved(format!("#{id} is not open any more")));
    }
    let bases = s.bases.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let plan = decline::plan(s.git().ok(), s.forge.as_ref(), id, &bases)?;
    let first = Picks::from(!plan.asks());
    let picks = how.map_or(Ok(first), picks_of)?;
    // The stack it was picked for may be none by now.
    let picks = if picks.whole && plan.reach().is_none() { first } else { picks };
    let mut told = Told::default();
    told.pins.push(format!("{plan:?}"));
    let mut made = plans::Plan::default();
    if let Some([one, all]) = plan.reach() {
        let way = |label, whole| WayView {
            id: picks_as(Picks { whole, ..picks }),
            label,
            on: whole == picks.whole,
        };
        told.ways = vec![way(one, false), way(all, true)];
    }
    let mut tick = |after: Picks, label, on, can| {
        told.ticks.push(TickView { id: picks_as(after), label, on, can });
    };
    // The one that is there either way comes first, so that none moves as the way changes.
    if let Some(t) = plan.tick(picks) {
        tick(Picks { deletes: !picks.deletes, ..picks }, t.says, picks.deletes && t.can, t.can);
    }
    let (also, on, after) = match picks.whole {
        true => (plan.theirs(), picks.theirs, Picks { theirs: !picks.theirs, ..picks }),
        false => (plan.also(), picks.moves, Picks { moves: !picks.moves, ..picks }),
    };
    if let Some(says) = also {
        tick(after, says, on, true);
    }
    let title = match picks.whole {
        true => format!("Decline the stack of #{id}"),
        false => plans::title::decline(id),
    };
    if let Some(behind) = plan.behind(picks) {
        made.blocked = Some(match behind.first {
            decline::First::Unread => behind.says,
            _ => format!("{} Do that on your computer, then decline it here.", behind.says),
        });
    } else {
        made.steps = plan.steps(picks);
        let stays = match (picks.whole, picks.moves) {
            (true, _) => plan.stays(picks),
            (false, true) => Vec::new(),
            (false, false) => plan.goes(picks),
        };
        stays
            .into_iter()
            .chain(plan.stays_beside_the_tick(picks))
            .for_each(|line| told.note(line, Tone::Info));
        plan.warns(picks).into_iter().for_each(|line| told.note(line, Tone::Warn));
        plan.links(picks).into_iter().for_each(|line| told.note(line, Tone::Quiet));
        if !pr.author_is_me {
            told.note(format!("{} opened it", pr.author), Tone::Info);
        }
        told.note(plan.after(s.forge.kind(), picks), Tone::Quiet);
        let label = "Why (optional)".into();
        told.writes = Some(WritesView { label, text: String::new(), may_edit: true, optional: true });
    }
    let run = Run::Decline { plan: Box::new(plan), picks, bases };
    Ok(ready(branch, OpKind::Decline, title.clone(), (title, made, run), told))
}

fn last_write(s: &Session, branch: &str) -> Option<(Entry, Undo)> {
    let git = s.git_for(branch).ok()?;
    let entry = Journal::of(&git).ok()?.newest(git.root()).ok()??;
    let Way::Back(undo) = entry.way.clone() else { return None };
    let touches = |c: &crate::git::undo::Change| match c.name == crate::brand::DATA_REF {
        true => Store::touched(&git, c.before.as_deref(), c.after.as_deref())
            .is_ok_and(|all| all.iter().any(|b| b == branch)),
        false => {
            c.name == format!("refs/heads/{branch}") || c.name == format!("refs/remotes/origin/{branch}")
        }
    };
    let whole = git.trunk().is_ok_and(|t| t == branch);
    (whole || undo.changes.iter().any(touches)).then_some((entry, *undo))
}

pub(super) fn undo_button(s: &Session, branch: &str) -> Option<OpButton> {
    let (entry, _) = last_write(s, branch)?;
    entry.check(&s.git_for(branch).ok()?).ok()?;
    Some(OpButton { op: OpKind::Undo, label: label(&entry) })
}

fn label(Entry { what, by, .. }: &Entry) -> String {
    match what.strip_prefix(crate::brand::CLI).and_then(|w| w.strip_prefix(' ')) {
        Some(typed) if *by == By::Command => format!("Undo: {}", typed.split(" --").next().unwrap_or(typed)),
        _ => format!("Undo: {what} {by}"),
    }
}

fn undoing(s: &Session, branch: &str) -> Result<Ready> {
    let (entry, undo) = last_write(s, branch)
        .ok_or_else(|| moved(format!("there is nothing to undo on {branch} any more")))?;
    let git = s.git_for(branch)?;
    let met = entry.check(&git).and_then(|()| stack::undo::meets(&git, Some(s.forge.as_ref()), &entry));
    let mut view = PlanView {
        op: OpKind::Undo,
        branch: branch.into(),
        title: label(&entry),
        steps: entry.says(&git),
        notes: vec![],
        writes: None,
        moves: None,
        merges: None,
        waits: None,
        ways: vec![],
        ticks: vec![],
        blocked: met.as_ref().err().map(|e| format!("{e:#}")),
        confirm: "Undo".into(),
        schedules: false,
        fingerprint: String::new(),
    };
    if undo.pushes() {
        view.notes
            .push(note("It pushes to origin, and only if origin is still where this left it", Tone::Warn));
    }
    let met = met.unwrap_or_default();
    view.notes.extend(met.iter().map(|m| note(m.to_string(), Tone::Warn)));
    view.fingerprint = fingerprint(&view, &[entry.id(), serde_json::to_string(&undo)?]);
    let run = if view.blocked.is_some() { Run::Nothing } else { Run::Undo(Box::new(entry), met) };
    Ok(Ready {
        view,
        run,
        asks: Default::default(),
        pin: None,
        tasks: Vec::new(),
        agreed: Agreed::default(),
        answer: None,
    })
}

pub(super) fn plan(
    s: &Session,
    (branch, pr): (&str, Option<u64>),
    op: OpKind,
    read: Option<&str>,
    how_to: Option<&str>,
) -> Result<Ready> {
    if op == OpKind::CancelAutoMerge {
        let id = pr.ok_or_else(|| no(400, "Which pull request?"))?;
        let pr = s.pr_now(id)?;
        if pr.state != PrState::Open
            || pr.source_branch != branch
            || !s.forge.merge_rules(&pr)?.is_some_and(|r| r.auto_merge == Some(true))
        {
            return Err(moved("there is no automatic merge to cancel"));
        }
        let mut told = Told::default();
        told.pins.push(format!("#{id} {:?}", pr.source_commit));
        let made = plans::Plan {
            steps: vec![format!(
                "Leave #{id} open instead of merging into {} when the builds pass",
                pr.destination_branch
            )],
            ..Default::default()
        };
        return Ok(ready(
            branch,
            op,
            "Cancel auto-merge".into(),
            (format!("Cancel auto-merge for #{id}"), made, Run::CancelAutoMerge(id)),
            told,
        ));
    }
    if op == OpKind::Decline {
        return declining(s, branch, pr.ok_or_else(|| no(400, "Which pull request?"))?, how_to);
    }
    let (asked, known) = match pr.filter(|_| op == OpKind::Merge) {
        Some(id) => {
            let (pr, infos) = at_once(s, id);
            let pr = pr?;
            let known = infos.as_ref().and_then(|i| i.as_deref().ok()).unwrap_or_default();
            if lands_by_number(s, known, &pr) {
                return merging_number(s, &pr, infos, (read, how_to));
            }
            (Some(pr), infos)
        }
        None => (None, None),
    };
    if op == OpKind::Undo {
        return undoing(s, branch);
    }
    let infos = known.unwrap_or_else(|| read::branches(s))?;
    if op == OpKind::CleanUp {
        let mut told = Told::default();
        let made = branch::clean_up(s, &infos, &mut told)?;
        return Ok(ready(branch, op, "Clean up".into(), made, told));
    }
    let trunk = match infos.iter().any(|i| i.branch == branch) {
        true => None,
        false => branch::trunk_row(s).filter(|t| t.branch == branch),
    };
    let info = trunk
        .as_ref()
        .or_else(|| infos.iter().find(|i| i.branch == branch && i.state.mine()))
        .ok_or_else(|| no(404, format!("{} has no branch {branch} of yours here", id_of(s))))?;
    let own = read::page_op(s, &infos, info).filter(|b| b.op == op);
    let Some(button) = own.or_else(|| branch::more(s, &infos, info).into_iter().find(|b| b.op == op)) else {
        return Err(moved(format!("{branch} has changed: {}", info.says())));
    };
    let forge = s.forge.as_ref();
    let git = s.git_for(branch)?;
    let mut told = Told::default();
    let (title, made, run) = match op {
        OpKind::Push => {
            let parent = match info.op() {
                Some(Op::Submit { parent, .. }) => Some(parent),
                _ if info.pr.is_none() => info.parent.clone(),
                _ => None,
            };
            let made = plans::push(s.git()?, forge, branch, parent.as_deref())?;
            let title = match &parent {
                Some(p) => {
                    let (words, _) = stack::pr_text(s.git()?, &Store::load(s.git()?)?, branch, Some(p))?;
                    told.writes = Some(WritesView {
                        label: "The pull request will say".into(),
                        text: format!("{}\n\n{}", words.subject, words.body).trim().into(),
                        may_edit: false,
                        optional: false,
                    });
                    told.note("It opens ready for review", Tone::Quiet);
                    format!("Push {branch} and open a pull request")
                }
                None => format!("Push {branch}"),
            };
            (title, made, Run::Push { parent })
        }
        OpKind::Restack if matches!(read::first(s, &infos, info, false), Some(First::After { .. })) => {
            let title = format!("Restack {branch}");
            (title, branch::moving_on(&git, forge, &mut told)?, Run::Tidy)
        }
        OpKind::Restack => (format!("Restack {branch}"), plans::restack(&git, forge, branch)?, Run::Restack),
        OpKind::Sync => {
            let (how, made) = (s.sync_how(), plans::sync_pr(&git, forge, branch, s.sync_how())?);
            told.confirm = Some(newer::verb(how, Some(&made)).into());
            let onto = info.pr.as_ref().map_or("its base", |pr| &pr.destination_branch);
            (newer::title(how, branch, onto), made, Run::Sync)
        }
        OpKind::Pull => {
            let take = how_to.map(take_of).transpose()?;
            let made = plans::pull_as(&git, forge, branch, take)?;
            let keeps = made.keeps;
            if let Some(keeps) = keeps {
                let way = |&take: &Take| WayView {
                    id: take_as(take).into(),
                    label: keeps.label(take),
                    on: Some(take) == keeps.take,
                };
                told.ways = keeps.ways().iter().map(way).collect();
            }
            let take = keeps.and_then(|k| k.take).unwrap_or(Take::Both);
            (format!("Pull {branch}"), made, Run::Pull { take })
        }
        OpKind::Merge => merging(s, &infos, info, asked, (read, how_to), &mut told)?,
        _ => branch::plan(s, &infos, info, op, how_to, &mut told)?,
    };
    let (made, run) = match made.question.clone() {
        Some(asked) => branch::answered(s, branch, &asked, how_to, (made, run), &mut told)?,
        None => (made, run),
    };
    let pin = match made.pin.clone() {
        Some(pin) => pin,
        None => Pin::of(&git, branch, info.parent.as_deref())?,
    };
    told.pins.extend(pin.said());
    Ok(ready(branch, op, button.label, (title, made, run), told))
}

fn ready(
    branch: &str,
    op: OpKind,
    confirm: String,
    (title, made, run): (String, plans::Plan, Run),
    mut told: Told,
) -> Ready {
    let mut made = made;
    if made.blocked.is_none() && made.steps.is_empty() {
        made.blocked = Some("There is nothing to do".into());
    }
    if made.blocked.is_some() && op == OpKind::Merge {
        // What stops a merge stops each way to do it.
        told.ways.clear();
    }
    let run = if made.blocked.is_some() { Run::Nothing } else { run };
    let notes = made.says(matches!(run, Run::PushDraft { .. }));
    let mut view = PlanView {
        op,
        branch: branch.into(),
        title,
        steps: made.steps,
        notes: told.said(notes),
        writes: told.writes,
        ways: told.ways,
        ticks: told.ticks,
        moves: told.moves,
        merges: told.merges,
        waits: told.waits.map(|asked| asked.says("")),
        blocked: made.blocked,
        schedules: matches!(run, Run::Schedule { .. }),
        confirm: told.confirm.take().unwrap_or(confirm),
        fingerprint: String::new(),
    };
    view.fingerprint = fingerprint(&view, &told.pins);
    Ready {
        view,
        run,
        asks: made.asks,
        pin: made.pin,
        tasks: told.tasks,
        agreed: told.agreed,
        answer: told.answer,
    }
}

#[derive(Default)]
pub(super) struct Told {
    pub pins: Vec<String>,
    notes: Vec<NoteView>,
    pub writes: Option<WritesView>,
    pub ways: Vec<WayView>,
    pub answer: Option<(String, String)>,
    ticks: Vec<TickView>,
    tasks: Vec<(u64, Vec<String>)>,
    moves: Option<TaskMove>,
    merges: Option<MergesView>,
    confirm: Option<String>,
    agreed: Agreed,
    waits: Option<Asked>,
}

pub(super) const ASK_AGAIN: &str = "Ask again";

/// The merge of any of `ids` the host was asked for and has not answered.
pub(super) fn unanswered(s: &Session, ids: &[u64]) -> Option<Asked> {
    if let Ok(git) = s.git() {
        return merge::unanswered(git, s.forge.as_ref(), ids);
    }
    let noted = s.merges_asked.lock().unwrap_or_else(|e| e.into_inner()).clone();
    merge::still_open(s.forge.as_ref(), &noted, ids)
}

fn finishing(s: &Session, prs: &[&PullRequest], told: &mut Told) {
    let Some(tracker) = s.tracker.as_deref() else { return };
    let mut seen: Vec<String> = Vec::new();
    for pr in prs {
        let mut keys = tracker::keys_in([&*pr.title, &*pr.description, &*pr.source_branch]);
        keys.retain(|k| !seen.contains(k));
        seen.extend(keys.iter().cloned());
        told.tasks.push((pr.id, keys));
    }
    if seen.is_empty() {
        return;
    }
    let read = tracker.issues(&seen).and_then(|known| {
        let keys: Vec<String> = known.into_iter().map(|i| i.key).collect();
        Ok((tracker::targets(tracker, &keys)?, keys))
    });
    let (to, keys) = match read {
        Ok(x) => x,
        Err(e) => {
            tracing::warn!(target: "murdock::remote", "tasks not read: {e:#}");
            told.note("The task tracker did not answer, so its tasks stay where they are", Tone::Quiet);
            told.tasks.clear();
            return;
        }
    };
    told.tasks.iter_mut().for_each(|(_, k)| k.retain(|k| keys.contains(k)));
    let last = s.merge_picks.lock().unwrap_or_else(|e| e.into_inner()).move_tasks.clone();
    let to: Vec<String> = to.into_iter().map(|t| t.to).collect();
    let on = last.and_then(|l| to.iter().find(|t| t.eq_ignore_ascii_case(&l)).cloned());
    told.moves = (!to.is_empty()).then_some(TaskMove { keys, to, on });
}

fn move_tasks(s: &Session, tasks: &[(u64, Vec<String>)], merged: &[u64], to: &str) -> Vec<String> {
    let Some(tracker) = s.tracker.as_deref() else { return Vec::new() };
    let keys = tasks.iter().filter(|(id, _)| merged.contains(id)).flat_map(|(_, k)| k);
    keys.map(|k| match tracker::move_to(tracker, k, to) {
        Ok(Some(_)) => format!("{k} moved to {to}"),
        Ok(None) => format!("{k} stays, it cannot go to {to} from where it is"),
        Err(e) if ErrorKind::lost(&e) => format!("{k} may have moved to {to}: {}", trouble(&e)),
        Err(e) => format!("{k} could not be moved: {}", trouble(&e)),
    })
    .collect()
}

impl Told {
    pub fn note(&mut self, says: impl Into<String>, tone: Tone) {
        self.notes.push(note(says, tone));
    }

    /// Whether a merge of any of `ids` waits. A plan that asks again is another one than a plan that merges, so a
    /// press on either never does the other.
    fn asks_again(&mut self, s: &Session, ids: &[u64]) -> bool {
        self.waits = unanswered(s, ids);
        self.pins.extend(self.waits.as_ref().map(|asked| format!("asked {:?} {}", asked.prs, asked.at)));
        self.waits.is_some()
    }

    fn said(&mut self, plain: Vec<String>) -> Vec<NoteView> {
        let mut all = std::mem::take(&mut self.notes);
        all.extend(plain.into_iter().map(|n| {
            let warns = crate::stack::plan::rewrites(&n) || crate::stack::plan::asks_first(&n);
            let tone = if warns { Tone::Warn } else { Tone::Quiet };
            note(n, tone)
        }));
        all.sort_by_key(|n| match n.tone {
            Tone::Bad => 0,
            Tone::Warn => 1,
            Tone::Info => 2,
            Tone::Good => 3,
            Tone::Quiet => 4,
        });
        all
    }
}

fn note(says: impl Into<String>, tone: Tone) -> NoteView {
    NoteView { says: says.into(), tone }
}

fn tone_of_builds(worst: BuildState) -> Tone {
    match worst {
        BuildState::Passed => Tone::Good,
        BuildState::Failed => Tone::Bad,
        _ => Tone::Warn,
    }
}

pub(super) fn fingerprint(view: &PlanView, pins: &[String]) -> String {
    let said = serde_json::to_string(&(
        (&view.op, &view.branch, &view.title, &view.confirm),
        (&view.steps, &view.notes, &view.writes, &view.ways, &view.ticks, &view.blocked),
        (&view.merges, view.moves.as_ref().map(|m| &m.keys)),
        pins,
    ));
    crate::remote::hash(&said.unwrap_or_default())[..24].to_string()
}

fn merging(
    s: &Session,
    infos: &[BranchInfo],
    info: &BranchInfo,
    asked: Option<PullRequest>,
    (read, how): (Option<&str>, Option<&str>),
    told: &mut Told,
) -> Result<(String, plans::Plan, Run)> {
    let id = info.pr.as_ref().map(|p| p.id).ok_or_else(|| no(409, "it has no pull request"))?;
    let pr = asked.filter(|p| p.id == id).map_or_else(|| s.pr_now(id), Ok)?;
    if read.is_some() {
        same_head(read, &pr)?;
    }
    let chain = merge::chain(infos, &info.branch);
    if chain.len() > 1 {
        return merging_stack(s, infos, info, chain.len(), how, told);
    }
    let how = How::of(how);
    let trees = effect::trees_of(s.git()?, &[&info.branch])?;
    let git =
        if how.takes_trees(s) && !trees.is_empty() { s.git()?.clone() } else { s.git_for(&info.branch)? };
    let (open, keep) = (s.forge.list_open_prs()?, s.keep()?);
    let asked = ask(s, &pr, &keep, infos);
    let around = Around {
        git: Some(git),
        forge: s.forge.as_ref(),
        open,
        infos,
        how,
        trees,
        keep: how.keeps(s),
        takes: how.takes_trees(s),
        stays: keep.why_of(infos, &info.branch, Some(id)).map(|why| Some(why.says(&info.branch))),
    };
    let (made, request, schedule) = one(s, &pr, around, asked, told)?;
    let shown = shown(s, &pr, told);
    if schedule {
        return Ok((
            format!("Merge #{id} when the builds pass"),
            made,
            Run::Schedule { id, into: pr.lands_on().to_string(), request, shown },
        ));
    }
    let again = told.waits.is_some();
    let run = Run::Merge { id, into: pr.lands_on().to_string(), request, shown, again };
    Ok((format!("Merge #{id}"), made, run))
}

/// Whether the host merges `pr` with nothing of it here: it is not mine, or its branch is not in this checkout. One of
/// mine on another of mine lands with that one, wherever its branch is.
pub(super) fn lands_by_number(s: &Session, infos: &[BranchInfo], pr: &PullRequest) -> bool {
    let here = || s.git().is_ok_and(|git| git.branch_exists(&pr.source_branch));
    !pr.author_is_me || (!here() && merge::chain_of(infos, pr).len() < 2)
}

fn merging_number(
    s: &Session,
    pr: &PullRequest,
    infos: Option<Result<Vec<BranchInfo>>>,
    (read, how): (Option<&str>, Option<&str>),
) -> Result<Ready> {
    if read.is_some() {
        same_head(read, pr)?;
    }
    let mut told = Told::default();
    let infos = infos.transpose().unwrap_or_else(|e| {
        told.note(format!("What follows here could not all be read: {}", trouble(&e)), Tone::Warn);
        None
    });
    let infos = infos.as_deref().unwrap_or_default();
    if let Ok(git) = s.git() {
        git.fetch_branch("origin", &pr.destination_branch).ok();
    }
    let (open, keep) = (s.forge.list_open_prs()?, s.keep()?);
    let asked = ask(s, pr, &keep, infos);
    let stays = match pr.from_fork {
        true => Some(None),
        false => stays(&keep, pr, infos, &open).map(Some),
    };
    let around = Around {
        git: s.git.clone(),
        forge: s.forge.as_ref(),
        open: open.clone(),
        infos,
        how: How::of(how),
        trees: Vec::new(),
        keep: How::of(how).keeps(s),
        takes: false,
        stays,
    };
    let (mut made, request, schedule) = one(s, pr, around, asked, &mut told)?;
    if !pr.author_is_me {
        told.note(format!("{} opened it", pr.author), Tone::Info);
    }
    if pr.draft && made.blocked.is_none() {
        made.blocked = Some(format!("#{} is a draft", pr.id));
    }
    if made.blocked.is_none()
        && let Some(place) = pr.stack.as_ref().filter(|p| p.position > 1)
        && let Some(under) = open.iter().find(|p| {
            p.is_of(&pr.destination_branch)
                || p.stack.as_ref().is_some_and(|x| x.number == place.number && x.position < place.position)
        })
    {
        made.blocked =
            Some(format!("It sits on #{}, which would land with it. Merge that one first", under.id));
    }
    if made.blocked.is_none() && conflicts(s, pr) {
        made.blocked =
            Some(format!("It conflicts with {}, so the host would refuse it", pr.destination_branch));
    }
    let (id, into, shown) = (pr.id, pr.lands_on().to_string(), shown(s, pr, &mut told));
    let run = match schedule {
        true => Run::Schedule { id, into, request, shown },
        false => Run::MergeNumber { id, into, request, shown, again: told.waits.is_some() },
    };
    Ok(ready(
        &pr.source_branch,
        OpKind::Merge,
        "Merge".into(),
        (format!("Merge #{}", pr.id), made, run),
        told,
    ))
}

/// Where the branch of `pr` is here. A commit made on it by the tap makes it another plan.
fn shown(s: &Session, pr: &PullRequest, told: &mut Told) -> Option<merge::Shown> {
    let shown = merge::Shown::now(s.git().ok()?, pr)?;
    told.pins.extend(shown.here().map(str::to_string));
    Some(shown)
}

struct Around<'a> {
    git: Option<Git>,
    forge: &'a dyn Forge,
    open: Vec<PullRequest>,
    infos: &'a [BranchInfo],
    how: How<'a>,
    /// The worktrees that have what merges open.
    trees: Vec<std::path::PathBuf>,
    /// The person keeps the branches that merge.
    keep: bool,
    /// The person ticked that `trees` go.
    takes: bool,
    /// Why its branch stays on the host, a sentence. None in it: it is not in this repository.
    stays: Option<Option<String>>,
}

impl Around<'_> {
    /// What the tick that deletes the branches says, where there is one. `after`: what follows as it stands.
    fn tick(&self, landed: &[&str], strategy: MergeStrategy, after: &After) -> Option<String> {
        if self.stays.is_some() {
            return None;
        }
        let ticked = match (self.keep, &self.git) {
            (false, _) => None,
            (true, None) => return effect::delete_the(landed),
            (true, Some(git)) => {
                let there = (git, self.forge, There::Goes);
                after_merge(there, &self.open, self.infos, landed, strategy, &[]).ok()
            }
        };
        effect::delete_the(&ticked.as_ref().unwrap_or(after).deletes_of(landed))
    }

    /// Each names all that is picked as it is once it was pressed.
    fn ticks(&self, way: Option<&str>, deletes: Option<String>) -> Vec<TickView> {
        let how = How { way, ..self.how };
        let one = |how: How, label, on| TickView { id: how.id(), label, on, can: true };
        let deletes = deletes.map(|says| one(How { keep: Some(!self.keep), ..how }, says, !self.keep));
        let trees = effect::remove_the(&self.trees);
        let trees = trees.map(|says| one(How { trees: Some(!self.takes), ..how }, says, self.takes));
        deletes.into_iter().chain(trees).collect()
    }

    fn after(&self, landed: &[&str], strategy: MergeStrategy, told: &mut Told) -> After {
        let landed = if matches!(self.stays, Some(None)) { &[] } else { landed };
        let landed_there = if self.keep { &[] } else { landed };
        let on_host =
            || landed_there.iter().map(|b| Effect::DeleteOnHost { branch: b.to_string() }).collect();
        let trees = if self.takes { &self.trees[..] } else { &[] };
        let there = match (&self.stays, self.keep) {
            (Some(_), _) => There::Stays,
            (None, true) => There::Kept,
            (None, false) => There::Goes,
        };
        let (mut effects, notes): (Vec<Effect>, _) = match &self.git {
            None => (on_host(), Vec::new()),
            Some(git) => {
                match after_merge((git, self.forge, there), &self.open, self.infos, landed, strategy, trees) {
                    Ok(after) => {
                        // A branch that has other commits by the tap makes it another plan.
                        told.pins.extend(after.agreed.tips.iter().map(|(b, at)| format!("{b} {at}")));
                        told.agreed = after.agreed;
                        (after.effects, after.notes)
                    }
                    Err(e) => {
                        (on_host(), vec![format!("What follows here could not be read: {}", trouble(&e))])
                    }
                }
            }
        };
        notes.into_iter().for_each(|n| told.note(n, Tone::Warn));
        if let Some(why) = &self.stays {
            effects.retain(|e| !matches!(e, Effect::DeleteOnHost { .. }));
            if let Some(why) = why.as_ref().filter(|why| !told.notes.iter().any(|n| n.says == **why)) {
                told.note(why.clone(), Tone::Quiet);
            }
        }
        After { effects, ..After::default() }
    }
}

fn stays(keep: &Keep, pr: &PullRequest, infos: &[BranchInfo], open: &[PullRequest]) -> Option<String> {
    let b = &pr.source_branch;
    let on = || open.iter().find(|p| p.destination_branch == *b);
    let base = keep.why_of(infos, b, Some(pr.id)).map(|why| why.says(b));
    base.or_else(|| Some(format!("{b} stays on the host, because #{} goes into it", on()?.id)))
}

pub(super) fn conflicts(s: &Session, pr: &PullRequest) -> bool {
    let (Ok(git), Some(head)) = (s.git(), pr.source_commit.as_deref()) else { return false };
    let into = &pr.destination_branch;
    let Ok(head) = git.commit_id(head) else { return false };
    git.would_conflict(&crate::git::on_origin(into), &head).unwrap_or(false)
}

/// What the host says of a merge of `pr`.
struct HostSaid {
    rules: Result<Option<rules::MergeRules>>,
    /// Of its newest commit.
    built: Option<unbuilt::Newest>,
}

/// Asks all of it at the same time, and what `keep` needs to say whether its branch stays.
fn ask(s: &Session, pr: &PullRequest, keep: &Keep, infos: &[BranchInfo]) -> HostSaid {
    let forge = s.forge.as_ref();
    let bases = || {
        if !pr.from_fork {
            keep.ask_ahead(infos, std::iter::once(pr.source_branch.as_str()));
        }
    };
    let look = || {
        let tip = pr.source_commit.as_ref().filter(|_| pr.state == PrState::Open)?;
        // The commit itself may say that it is not to be built. One of a fork is not on origin.
        if let Some(git) = s.git().ok().filter(|_| !pr.from_fork) {
            bring(git, pr, tip);
        }
        Some(unbuilt::look(s.git().ok(), forge, pr, tip).1)
    };
    let both = || crate::work::beside("builds", as_here(look), || forge.merge_rules(pr));
    let ((rules, built), _) = crate::work::beside("bases", as_here(bases), both);
    HostSaid { rules, built: built.flatten() }
}

fn one(
    s: &Session,
    pr: &PullRequest,
    around: Around,
    asked: HostSaid,
    told: &mut Told,
) -> Result<(plans::Plan, MergeRequest, bool)> {
    let id = pr.id;
    let rules = asked.rules.unwrap_or_else(|e| {
        let says = format!("What it takes to merge could not be read: {}", trouble(&e));
        told.note(says, Tone::Warn);
        None
    });
    let offered = rules::offered(s.forge.as_ref(), rules.as_ref());
    let how = around.how;
    let strategy = match how.way {
        None => read::strategy(s, &offered, commits_of(s, pr)),
        Some(id) => offered
            .iter()
            .copied()
            .find(|m| way(*m) == id)
            .ok_or_else(|| moved("the host no longer merges that way here"))?,
    };
    if offered.len() > 1 {
        let row = |m: &MergeStrategy| WayView {
            id: How { way: Some(way(*m)), ..how }.id(),
            label: crate::text::capital(m.label()),
            on: *m == strategy,
        };
        told.ways = offered.iter().map(row).collect();
    }
    told.pins.push(format!("#{id} {:?} {:?} {strategy:?}", pr.source_commit, pr.state));
    let into = &pr.destination_branch;
    told.merges =
        Some(MergesView { title: pr.title.clone(), from: pr.source_branch.clone(), into: into.clone() });
    let schedule = rules.as_ref().is_some_and(rules::MergeRules::can_schedule);
    let keep = around.keep;
    let goes = !schedule && !keep && around.stays.is_none();
    told.pins.push(format!("keeps {keep}"));
    let mut made =
        plans::Plan { steps: vec![format!("{} #{id} into {into}", strategy.verb())], ..Default::default() };
    let again = told.asks_again(s, &[id]);
    if schedule {
        told.confirm = Some("Merge when the builds pass".into());
        told.note("New commits cancel auto-merge. The branch and checkout stay as they are.", Tone::Info);
        if keep {
            told.note(merge::stays_later(&pr.source_branch), Tone::Info);
        }
    } else {
        told.confirm = Some(match again {
            true => ASK_AGAIN.into(),
            false => format!("Merge #{id} into {into}"),
        });
        let landed = [pr.source_branch.as_str()];
        let after = around.after(&landed, strategy, told);
        let tick = around.tick(&landed, strategy, &after);
        told.ticks = around.ticks(Some(way(strategy)), tick);
        made.steps.extend(after.effects.iter().map(Effect::will));
        finishing(s, &[pr], told);
    }
    if pr.state != PrState::Open {
        made.blocked = Some(format!("#{id} is not open any more"));
    } else if rules.as_ref().is_some_and(|r| r.auto_merge == Some(true)) {
        made.blocked = Some("Auto-merge is on. Cancel it from the change first.".into());
    } else if let Some(asked) = told.waits.take_if(|_| schedule) {
        made.blocked = Some(asked.says(""));
    } else if let Some(rules) = &rules
        && !schedule
    {
        match rules.over() {
            Some(why) => {
                told.note(format!("This goes over the branch's rules. {why}"), Tone::Bad);
                if !again {
                    told.confirm = Some("Merge over the rules".into());
                }
            }
            None if rules.refusal().is_some() => {
                made.blocked = Some(rules.blocking().map(|c| c.says()).collect::<Vec<_>>().join("\n"));
            }
            None => rules.warnings().for_each(|w| told.note(w, Tone::Warn)),
        }
    }
    // The host itself waits for the builds of one it merges later, and one asked for again was let through before.
    let newest = match &pr.source_commit {
        Some(tip) if pr.state == PrState::Open && !schedule && !again => {
            asked.built.unwrap_or_else(|| unbuilt::look(s.git().ok(), s.forge.as_ref(), pr, tip).1)
        }
        _ => unbuilt::Newest::Own,
    };
    if let Some(why) = newest.without() {
        if !why.may_go() && made.blocked.is_none() {
            made.blocked = Some(why.says().into());
        }
        told.note(why.says(), Tone::Warn);
        let over = rules.as_ref().is_some_and(|r| r.over().is_some());
        if why.may_go() && !over {
            told.confirm = Some(unbuilt::ANYWAY.into());
        }
    }
    if pr.approvers().is_empty() {
        told.note("Nobody has approved it", Tone::Warn);
    } else {
        told.note(format!("Approved by {}", pr.approvers().join(", ")), Tone::Good);
    }
    told.notes.extend(warnings(s, pr, newest.without().is_none()));
    if pr.state == PrState::Open && made.blocked.is_some() {
        told.notes.clear();
    }
    let message: Option<String> = match strategy {
        MergeStrategy::FastForward => None,
        _ => {
            let (subject, body) = crate::forge::merge_words(pr);
            Some(if body.is_empty() { subject } else { format!("{subject}\n\n{body}") })
        }
    };
    told.writes = message.clone().map(|text| WritesView {
        label: "Commit message".into(),
        text,
        may_edit: true,
        optional: false,
    });
    let head = pr.source_commit.clone();
    let request = MergeRequest {
        strategy,
        message,
        head,
        close_source_branch: goes,
        kept: keep,
        named: None,
        told: unbuilt::Told::of(newest),
    };
    Ok((made, request, schedule))
}

fn way(m: MergeStrategy) -> &'static str {
    match m {
        MergeStrategy::Squash => "squash",
        MergeStrategy::MergeCommit => "merge",
        MergeStrategy::FastForward => "fast_forward",
        MergeStrategy::Rebase => "rebase",
    }
}

/// Fetches `head`, the commit `pr` is at, where it is not here.
fn bring(git: &Git, pr: &PullRequest, head: &str) -> Option<()> {
    if !git.has_commit(head) {
        git.fetch_branch("origin", &pr.source_branch).ok()?;
    }
    Some(())
}

fn commits_of(s: &Session, pr: &PullRequest) -> Option<usize> {
    let git = s.git().ok()?;
    let head = pr.source_commit.as_deref()?;
    bring(git, pr, head)?;
    let head = git.commit_id(head).ok()?;
    git.commits_between(&crate::git::on_origin(&pr.destination_branch), &head).ok().map(|c| c.len())
}

fn warnings(s: &Session, pr: &PullRequest, builds: bool) -> Vec<NoteView> {
    let mut out = Vec::new();
    let objectors = pr.objectors();
    if !objectors.is_empty() {
        out.push(note(format!("{} requested changes", objectors.join(", ")), Tone::Bad));
    }
    if builds {
        match s.forge.builds(pr.id) {
            Ok(b) => out.extend(
                build_summary(&unbuilt::not_older(&b, pr.source_commit.as_deref()))
                    .map(|(says, at)| note(crate::text::capital(&says), tone_of_builds(at))),
            ),
            Err(e) => out.push(note(format!("Its builds could not be read: {}", trouble(&e)), Tone::Warn)),
        }
    }
    match s.forge.comments(pr.id) {
        Ok(all) => {
            let open = |c: &&Comment| c.parent.is_none() && c.inline.is_some() && !c.resolved && !c.deleted;
            match all.iter().filter(open).count() {
                0 => {}
                1 => out.push(note("1 open thread", Tone::Warn)),
                n => out.push(note(format!("{n} open threads"), Tone::Warn)),
            }
        }
        Err(e) => out.push(note(format!("Its comments could not be read: {}", trouble(&e)), Tone::Warn)),
    }
    out
}

fn merging_stack(
    s: &Session,
    infos: &[BranchInfo],
    info: &BranchInfo,
    n: usize,
    how: Option<&str>,
    told: &mut Told,
) -> Result<(String, plans::Plan, Run)> {
    let prefs = crate::config::Config::load()
        .ok()
        .and_then(|c| c.picked(&s.repo).and_then(|p| p.stack_merge.clone()))
        .filter(|p| p.on);
    let Some(prefs) = prefs else {
        let why = format!(
            "It sits on other pull requests, and stack merges are not set up here. Merge the bottom one first, or run `{CLI} merge setup` on your computer."
        );
        let made = plans::Plan { blocked: Some(why), ..Default::default() };
        return Ok((format!("Merge {n} pull requests"), made, Run::Nothing));
    };
    let git = s.git_for(&info.branch)?;
    let mut plan = merge::plan_as(&git, s.forge.as_ref(), infos, &info.branch, prefs.commits)?;
    let how = How::of(how);
    plan.keep = how.keeps(s);
    let mut made = plans::Plan::default();
    let mut prs = Vec::new();
    told.pins.extend(plan.stands.iter().map(|(branch, at)| format!("{branch} {at}")));
    for st in &plan.steps {
        told.pins.push(format!("#{} {}", st.pr, st.tip));
        told.pins.extend(plan.message(st));
        made.steps.extend(plan.retargets(st).map(|e| e.will()));
        made.steps.extend(plan.before_said(st));
        made.steps.push(format!("{} #{} into {}", plan.strategy.verb(), st.pr, plan.trunk));
        if let Some(why) = st.newest.without() {
            told.note(format!("#{}: {}", st.pr, why.says()), Tone::Warn);
        } else if let Some((says, state)) = st.builds_said()
            && state != BuildState::Passed
        {
            told.note(format!("#{}: {says}", st.pr), tone_of_builds(state));
        }
        match st.approvers.is_empty() {
            true => told.note(format!("#{}: nobody has approved it", st.pr), Tone::Warn),
            false => told.note(format!("#{}: approved by {}", st.pr, st.approvers.join(", ")), Tone::Good),
        }
        let pr = s.forge.get_pr(st.pr)?;
        for w in warnings(s, &pr, false) {
            told.note(format!("#{}: {}", st.pr, w.says), w.tone);
        }
        prs.push(pr);
    }
    let landed: Vec<&str> = plan.steps.iter().map(|st| st.branch.as_str()).collect();
    let around = Around {
        git: Some(git),
        forge: s.forge.as_ref(),
        open: s.forge.list_open_prs()?,
        infos,
        how,
        trees: effect::trees_of(s.git()?, &landed)?,
        keep: plan.keep,
        takes: how.takes_trees(s),
        stays: None,
    };
    let after = around.after(&landed, plan.strategy, told);
    told.ticks = around.ticks(None, around.tick(&landed, plan.strategy, &after));
    told.agreed.tips.extend(plan.tips());
    made.steps.extend(after.effects.iter().map(Effect::will));
    if !plan.is_empty() {
        made.notes.push(plan.promise(&after));
    }
    finishing(s, &prs.iter().collect::<Vec<_>>(), told);
    made.notes.extend(plan.note.clone());
    match &plan.stop {
        Some(stop) if plan.is_empty() => made.blocked = Some(stop.describe()),
        Some(stop) => told.note(format!("It stops there: {}", stop.describe()), Tone::Warn),
        None => {}
    }
    let ids: Vec<u64> = plan.steps.iter().map(|st| st.pr).collect();
    let again = told.asks_again(s, &ids);
    if made.blocked.is_none() {
        let what = match ids.as_slice() {
            [one] => format!("#{one}"),
            all => format!("{} pull requests", all.len()),
        };
        told.confirm = Some(match again {
            true => ASK_AGAIN.into(),
            false if plan.unbuilt_said().is_some() => unbuilt::ANYWAY.into(),
            false => format!("Merge {what} into {}", plan.trunk),
        });
    }
    let title = match plan.steps.len() {
        0 => format!("Merge {n} pull requests"),
        1 => format!("Merge #{}", plan.steps[0].pr),
        n => format!("Merge {n} pull requests"),
    };
    Ok((title, made, Run::MergeStack { plan: Box::new(plan), again }))
}

fn may_take_its_worktree_away(op: OpKind) -> bool {
    matches!(op, OpKind::Delete | OpKind::CleanUp | OpKind::Fold | OpKind::Merge)
}

pub(super) fn act(s: &Session, q: ActRequest) -> Result<(ActAnswer, Vec<u64>)> {
    let mut ready = unsent(plan(s, (&q.branch, q.pr), q.op, None, q.how.as_deref()))?;
    if ready.view.fingerprint != q.fingerprint {
        return Err(moved("something changed since you read this; look again"));
    }
    if let Some(why) = ready.view.blocked {
        return Err(no(409, why));
    }
    if let Some(words) = q.message.as_deref() {
        let words = match ready.run {
            Run::Decline { .. } => words,
            _ => filled(words, "the commit message")?,
        };
        match &mut ready.run {
            Run::Decline { plan, .. } => plan.why(words),
            Run::Schedule { request: MergeRequest { message: Some(text), .. }, .. }
            | Run::Merge { request: MergeRequest { message: Some(text), .. }, .. }
            | Run::MergeNumber { request: MergeRequest { message: Some(text), .. }, .. } => {
                *text = words.into()
            }
            Run::Fold(f, text) if matches!(f.shape, fold::Shape::Squash { .. }) => *text = Some(words.into()),
            _ => return Err(no(400, "this writes no words of yours")),
        }
    }
    if let Some(to) = &q.move_to
        && !ready.view.moves.as_ref().is_some_and(|m| m.to.contains(to))
    {
        return Err(no(400, format!("no task here can go to {to}")));
    }
    let name = match q.op {
        OpKind::Push => "push",
        OpKind::Restack => "restack",
        OpKind::Sync => "sync-pr",
        OpKind::Pull => "pull",
        OpKind::Merge | OpKind::CancelAutoMerge => "merge",
        OpKind::Undo => "undo",
        OpKind::Open => "new-pr",
        OpKind::Retarget => "retrack",
        OpKind::PushDraft | OpKind::PushStack => "push",
        OpKind::PushOver => "push-over",
        OpKind::PushTrunk => "push-trunk",
        OpKind::Fold => "fold",
        OpKind::Delete => "delete",
        OpKind::Untrack => "untrack",
        OpKind::CleanUp => "clean-up",
        OpKind::OpenOnHost => "push",
        OpKind::Hide => "dismiss",
        OpKind::Decline => "decline",
        OpKind::Ready => return Err(no(400, "that is an edit, and has no plan")),
    };
    if q.op == OpKind::Merge {
        How::of(q.how.as_deref()).remember(s);
    }
    let before = std::time::Instant::now();
    let host_only = matches!(ready.run, Run::Schedule { .. } | Run::CancelAutoMerge(_));
    let by_number = host_only || matches!(ready.run, Run::MergeNumber { .. } | Run::Decline { .. });
    let git = match q.op {
        _ if host_only => None,
        _ if by_number => s.git.clone(),
        op if may_take_its_worktree_away(op) => Some(s.git()?.clone()),
        _ => Some(s.git_for(&q.branch)?),
    };
    let mut did = Did { agreed: std::mem::take(&mut ready.agreed), ..Did::default() };
    let mut carry = |rec: Option<&Recording>, run: Run| {
        Flow::run_judged(
            name,
            &q.branch,
            || {
                let merges =
                    matches!(run, Run::Merge { .. } | Run::MergeNumber { .. } | Run::MergeStack { .. });
                if let (Some(rec), Some((of, onto))) = (rec, &ready.answer) {
                    stack::track_known(&rec.at(s.git()?.clone())?, Some(s.forge.as_ref()), of, onto)?;
                }
                carry_out(s, &q.branch, rec, (run, &ready.asks, ready.pin.as_ref()), &mut did)
                    .or_else(|e| may_still_merge(e, merges))
            },
            Report::outcome,
        )
    };
    let (out, back) = match (git, ready.run) {
        // Taking a write back drops its record, and makes none.
        (_, Run::Undo(it, met)) => {
            let undone =
                Flow::run_judged(name, &q.branch, || put_back(s, &q.branch, &it, &met), Report::outcome);
            (undone, false)
        }
        (None, run) => (carry(None, run), false),
        (Some(git), run) => {
            let (out, record) =
                journal::recorded(&git, By::Phone, &ready.view.title, |rec| carry(Some(rec), run))?;
            (out, record.back().is_some())
        }
    };
    if let Some(dir) = s.common_dir() {
        let outcome = match &out {
            Ok(r) => r.outcome(),
            Err(_) => Outcome::Failed,
        };
        usage::record(
            dir,
            usage::Event::Flow {
                flow: name.into(),
                target: q.branch.clone(),
                outcome: outcome.label().into(),
                ms: before.elapsed().as_millis() as u64,
            },
        );
    }
    let mut report = out?;
    if let Some(to) = &q.move_to {
        report.done.extend(move_tasks(s, &ready.tasks, &did.merged, to));
    }
    let nothing = report.done.is_empty() && did.merged.is_empty();
    let waits = report.asked().is_some();
    let title = match &did.merged[..] {
        _ if waits => None,
        _ if report.stopped.is_some() && nothing => Some(not_done(q.op).into()),
        _ if report.stopped.is_some() => Some("Stopped partway".into()),
        [] => (q.op == OpKind::Decline).then(|| report.done.first().cloned()).flatten(),
        [id] => Some(format!("Merged #{id}")),
        many => Some(format!("Merged {} pull requests", many.len())),
    };
    let answer = ActAnswer {
        title,
        stopped: report.stopped.as_ref().map(|x| match &x.at {
            Some(at) if nothing && !waits && *at != q.branch => format!("{at}: {}", x.why()),
            _ if waits || nothing => x.why(),
            _ => x.describe(),
        }),
        waits,
        lines: (report.done.iter().filter_map(|l| said::receipt(l)))
            .chain(report.asks.iter().map(|deed| deed.waits()))
            .chain(report.left.iter().map(|left| crate::notice::plain(&left.says).into_owned()))
            .collect(),
        undo: back && undo_button(s, &q.branch).is_some(),
        gone: !by_number && s.git().is_ok_and(|g| !g.branch_exists(&q.branch)),
    };
    Ok((answer, did.merged))
}

/// A merge the host may still make is no failure: it stops there, as one inside a stack does, and nothing follows.
/// Whatever else keeps silent on the way to a merge was read before it was asked for.
fn may_still_merge(e: anyhow::Error, merges: bool) -> Result<Report> {
    let rules::NotKnown { why, asked } = match e.downcast() {
        Ok(not_known) => not_known,
        Err(e) => return if merges { unsent(Err(e)) } else { Err(e) },
    };
    Ok(Report::stopped(Vec::new(), Stopped { at: None, reason: why, next: Next::CheckHost(asked) }))
}

fn not_done(op: OpKind) -> &'static str {
    match op {
        OpKind::Restack => "Not restacked",
        OpKind::Merge => "Not merged",
        OpKind::Decline => "Not declined",
        // Its commits may be up, with no pull request opened.
        OpKind::Push | OpKind::PushStack | OpKind::PushDraft | OpKind::OpenOnHost => "Not finished",
        _ => "Not done",
    }
}

/// `undoing` was made again for this very run, and asked the host what is open.
fn put_back(s: &Session, branch: &str, entry: &Entry, met: &[stack::undo::Meets]) -> Result<Report> {
    Ok(Report::ok(stack::undo::undo_met(&s.git_for(branch)?, entry, met)?))
}

fn carry_out(
    s: &Session,
    branch: &str,
    rec: Option<&Recording>,
    (run, asks, pin): (Run, &stack::asked::Asks, Option<&Pin>),
    did: &mut Did,
) -> Result<Report> {
    let forge = s.forge.as_ref();
    let keeping = |git: Git| rec.context("this needs a checkout")?.at(git);
    let own = || keeping(s.git()?.clone());
    let there = || keeping(s.git_for(branch)?);
    // Nothing runs in a folder that goes.
    let outside = |did: &Did| if did.agreed.trees.is_empty() { there() } else { own() };
    let pushed = |r: Report<stack::Submitted>| {
        let mut done = said::push_lines(&r.done);
        if done.is_empty() && r.stopped.is_none() {
            done.push(said::NOTHING_NEW.into());
        }
        Report { done, stopped: r.stopped, asks: r.asks, left: r.left, moved: r.moved, gone: r.gone }
    };
    match run {
        Run::Nothing => Err(no(409, "there is nothing to run")),
        Run::Push { parent: Some(parent) } => {
            Ok(pushed(stack::submit_local(&own()?, forge, branch, &parent, false, asks)?))
        }
        Run::Push { parent: None } => Ok(pushed(stack::resubmit(&own()?, forge, branch, false, asks)?)),
        Run::Restack => stack::update_seen(&there()?, forge, branch, plans::shown(pin)?),
        Run::Tidy => stack::sync(&own()?, forge),
        Run::Sync => stack::sync_pr(&there()?, forge, branch, s.sync_how(), plans::shown(pin)?),
        Run::Pull { take } => {
            Ok(Report::ok(vec![stack::pull_as(&there()?, branch, Some(take), plans::shown(pin)?)?]))
        }
        Run::Open { parent } => {
            stack::new_pr(&own()?, branch, Some(&parent))?;
            Ok(Report::ok(vec![format!("{branch} goes to {parent}. It is not pushed yet")]))
        }
        Run::Retarget { parent, shown } => {
            Ok(Report::ok(vec![stack::retarget(&there()?, forge, branch, &parent, &shown)?]))
        }
        Run::PutOn { onto } => stack::put_on(&there()?, forge, branch, &onto, plans::shown(pin)?),
        Run::PushDraft { parent } => {
            Ok(pushed(stack::submit_local(&own()?, forge, branch, &parent, true, asks)?))
        }
        Run::PushStack { top } => {
            stack::submit_stack(&own()?, forge, &top, false, asks).map(pushed).map_err(branch::shared)
        }
        Run::PushOver { seen } => {
            let yes = stack::Yes { puts_back: &asks.puts_back, ..stack::Yes::default() };
            let said = stack::push_over_seen(&there()?, Some(forge), branch, &seen, &yes);
            Ok(Report::ok(vec![said.map_err(branch::shared)?]))
        }
        Run::PushTrunk => Ok(Report::ok(vec![stack::push_trunk(&own()?, branch, &asks.puts_back)?])),
        Run::Fold(plan, words) => {
            let git = own()?;
            stack::adopt(&git, forge)?;
            Ok(plan.told(fold::run(&git, forge, &plan, words.as_deref())?))
        }
        Run::Delete { seen } => Ok(Report::ok(vec![stack::delete_seen(&own()?, forge, branch, &seen)?])),
        Run::Hide => {
            stack::dismiss_offer(&own()?, branch)?;
            Ok(Report::ok(vec![format!("Hid {branch} until its next commit")]))
        }
        Run::Untrack { above } => {
            stack::untrack_with(&there()?, branch, &above)?;
            Ok(Report::ok(vec![branch::said(branch, &above)]))
        }
        Run::CleanUp { branches } => stack::clean_up(&own()?, forge, &branches),
        Run::Decline { plan, picks, bases } => decline::run(rec, forge, &plan, picks, &bases),
        Run::Undo(it, met) => put_back(s, branch, &it, &met),
        Run::Schedule { id, into, request, shown } => {
            let done = merge::schedule(s.git().ok(), forge, (id, &into), &request, shown.as_ref())?;
            Ok(Report::ok(vec![done.says(id)]))
        }
        Run::CancelAutoMerge(id) => {
            merge::cancel_schedule(s.git().ok(), forge, id)?;
            Ok(Report::ok(vec![format!("Cancelled auto-merge for #{id}")]))
        }
        Run::MergeNumber { id, into, request, shown, again } => {
            merge_one(s, s.git().ok(), branch, (id, &into, &request, shown.as_ref(), again), did)?;
            let mut done = Report::ok(vec![format!("Merged #{id}")]);
            if s.git.is_some() {
                done = then_sync(s, &own()?, done, did);
            }
            if request.close_source_branch {
                gone_on_host(s, &mut done, 1, &[branch]);
            }
            Ok(done)
        }
        Run::Merge { id, into, request, shown, again } => {
            let git = outside(did)?;
            merge_one(s, Some(&git), branch, (id, &into, &request, shown.as_ref(), again), did)?;
            let mut done = then_sync(s, &git, Report::ok(vec![format!("Merged #{id}")]), did);
            if request.close_source_branch {
                gone_on_host(s, &mut done, 1, &[branch]);
            }
            Ok(done)
        }
        Run::MergeStack { plan, again } => {
            let git = outside(did)?;
            let prs: Vec<u64> = plan.steps.iter().map(|x| x.pr).collect();
            let mut done = merge::run_as(&git, forge, &plan, again)?;
            let n = plan.landed(&done);
            done.done = said::merged_in_one(&prs[..n], &plan.trunk, &done.done);
            if n > 0 {
                did.merged.extend(prs.iter().take(n));
                landed(s, branch, n);
            }
            let at = done.done.len();
            let mut done = then_sync(s, &git, done, did);
            let merged: Vec<&str> = plan.steps.iter().take(n).map(|x| x.branch.as_str()).collect();
            gone_on_host(s, &mut done, at, &merged);
            Ok(done)
        }
    }
}

fn merge_one(
    s: &Session,
    git: Option<&Git>,
    branch: &str,
    (id, into, request, shown, again): (u64, &str, &MergeRequest, Option<&merge::Shown>, bool),
    did: &mut Did,
) -> Result<()> {
    // Nothing is counted and nothing follows a merge that is not known yet (`may_still_merge`).
    let merge = merge::one(git, s.forge.as_ref(), (id, into), request, shown, again);
    if let (None, rules::Merge::Unknown { asked, .. }) = (git, &merge) {
        let mut noted = s.merges_asked.lock().unwrap_or_else(|e| e.into_inner());
        noted.retain(|was| !was.names(&[id]));
        noted.push(asked.clone());
    }
    merge.one()?;
    did.merged.push(id);
    // Where what follows was not read, the merge itself says what it went into.
    if did.agreed.into.is_empty() {
        did.agreed.into.push(into.to_string());
    }
    landed(s, branch, 1);
    Ok(())
}

fn gone_on_host(s: &Session, done: &mut Report, at: usize, branches: &[&str]) {
    let said = |e: Effect| done.done.contains(&e.to_string());
    let here = |b: &str| {
        let branch = b.to_string();
        said(Effect::Delete { branch: branch.clone() }) || said(Effect::DeleteOnHost { branch })
    };
    let only: Vec<&str> = branches.iter().copied().filter(|b| !here(b)).collect();
    if only.is_empty() {
        return;
    }
    let left = match s.git() {
        Ok(git) => git.remote_heads("origin", &only),
        Err(_) => Ok(Default::default()),
    };
    let Ok(left) = left else { return };
    for b in only.iter().rev() {
        if !left.contains_key(*b) {
            done.done.insert(at, Effect::DeleteOnHost { branch: b.to_string() }.to_string());
        }
    }
}

fn landed(s: &Session, branch: &str, n: usize) {
    let Some(dir) = s.common_dir() else { return };
    usage::record(dir, usage::Event::Merged { target: branch.into(), pull_requests: n });
}

fn then_sync(s: &Session, git: &Recording, mut done: Report, did: &Did) -> Report {
    match merge::sync_after(git, s.forge.as_ref(), &done, &did.agreed) {
        Ok(r) if done.stopped.is_none() => done.extend(r),
        Ok(r) => done.extend(Report { stopped: None, ..r }),
        Err(e) => {
            let why = format!("it has merged, but your checkout could not follow: {}", trouble(&e));
            match &mut done.stopped {
                Some(at) => at.reason = crate::notice::joined(&at.reason, &crate::notice::capitalised(&why)),
                None => done.stopped = Some(Stopped { at: None, reason: why, next: Next::ByHand }),
            }
        }
    }
    done
}

pub(super) fn comment(s: &Session, q: CommentRequest, on: Option<&Reading>) -> Result<CommentRow> {
    let w = written(s, &q, on)?;
    let c: Comment = s.post(q.pr, &w, Before::Unread)?;
    Ok(CommentRow {
        id: c.id,
        author: c.author,
        face: super::read::face(&c.author_avatar),
        mine: true,
        body: c.body,
        created: c.created_on,
        pending: false,
    })
}

fn written(s: &Session, q: &CommentRequest, on: Option<&Reading>) -> Result<NewComment> {
    let body = q.body.trim();
    if body.is_empty() {
        return Err(no(400, "the comment is empty"));
    }
    let (inline, head) = match (&q.at, on) {
        (Some(at), Some(reading)) if q.parent.is_none() => {
            (Some(anchor(at, reading)?), Some(reading.read_at.clone().ok_or(Moved::Commits)?))
        }
        _ => (None, None),
    };
    Ok(NewComment { body: named(s, body), inline, parent: q.parent, head })
}

pub(super) fn review_add(s: &Session, q: CommentRequest, on: Option<&Reading>) -> Result<Done> {
    let w = written(s, &q, on)?;
    let (_, batch) = s.pending()?.edit(&review::Scope::PullRequest(q.pr), |b| {
        b.comments.push(w);
        Ok(())
    })?;
    Ok(Done { said: format!("Added to your review · {} not sent", batch.comments.len()) })
}

pub(super) fn review_edit(s: &Session, q: KeptRequest) -> Result<Done> {
    let now = q.body.as_deref().map(|b| filled(b, "comment")).transpose()?.map(|b| named(s, b));
    s.pending()?.edit(&review::Scope::PullRequest(q.pr), |b| {
        let i = b.find(read::from_phone_id(q.comment), &q.was).map_err(|e| moved(e.to_string()))?;
        match &now {
            Some(now) => b.comments[i].body = now.clone(),
            None => drop(b.comments.remove(i)),
        }
        Ok(())
    })?;
    Ok(Done { said: if now.is_some() { "Saved" } else { "Taken out of your review" }.into() })
}

/// It leaves its old line as it takes the new one, so it never stands twice and its words are never nowhere.
pub(super) fn review_move(s: &Session, q: MoveRequest, on: &Reading) -> Result<Done> {
    let to = CommentRequest {
        key: q.key,
        repo: q.repo,
        pr: q.pr,
        body: q.body,
        at: Some(q.at),
        parent: None,
        rev: Some(q.rev),
    };
    let w = written(s, &to, Some(on))?;
    s.pending()?.edit(&review::Scope::PullRequest(q.pr), |b| {
        let i = b.find(read::from_phone_id(q.comment), &q.was).map_err(|e| moved(e.to_string()))?;
        b.comments[i] = w;
        Ok(())
    })?;
    Ok(Done { said: "Moved".into() })
}

pub(super) fn review_send(s: &Session, q: SendRequest) -> Result<Answered> {
    let held = held_back(s, q.pr)?;
    if held != q.comments as usize {
        return Err(moved(held_differs(held, q.comments)));
    }
    let words = said_with(s, q.body.as_deref());
    send_review(s, q.pr, &Answer { held: Some(Shown::Count(held)), words, ..Default::default() })
}

fn held_back(s: &Session, pr: u64) -> Result<usize> {
    Ok(s.pending()?.load(&review::Scope::PullRequest(pr))?.unwrap_or_default().comments.len())
}

fn held_differs(held: usize, shown: u32) -> String {
    format!("your review has {held} comments now, and you were shown {shown}")
}

const NOT_PUSHED: &str = "that line is not pushed yet; push it and the comment has somewhere to go";

pub(super) fn anchor(at: &At, reading: &Reading) -> Result<InlineAnchor> {
    let mut here = InlineAnchor::line(&at.path, at.new, at.old.filter(|_| at.new.is_none()));
    let in_change = |a: &InlineAnchor| reading.diff.locate(&a.path, a.to, a.from).is_some();
    if !in_change(&here) {
        return Err(no(400, "that line is not in the change"));
    }
    if let (Some(start), Some(last)) = (at.start, here.to.or(here.from))
        && start != last
    {
        let side = |n: u32| match here.to {
            Some(_) => InlineAnchor::line(&at.path, Some(n), None),
            None => InlineAnchor::line(&at.path, None, Some(n)),
        };
        if start > last || !in_change(&side(start)) {
            return Err(no(400, "those lines are not in the change"));
        }
        if let Some(ahead) = &reading.ahead
            && (start..last).any(|n| ahead.to_host(&side(n)).is_none())
        {
            return Err(no(409, NOT_PUSHED));
        }
        match here.to {
            Some(_) => here.start_to = Some(start),
            None => here.start_from = Some(start),
        }
    }
    match &reading.ahead {
        Some(ahead) => ahead.to_host(&here).ok_or_else(|| no(409, NOT_PUSHED)),
        None => Ok(here),
    }
}

fn at_once(s: &Session, id: u64) -> (Result<PullRequest>, Option<Result<Vec<BranchInfo>>>) {
    s.forge.invalidate_pr(id);
    std::thread::scope(|all| {
        crate::work::spawn_scoped(all, "act", || s.forge.builds(id).is_ok());
        crate::work::spawn_scoped(all, "act", || s.forge.comments(id).is_ok());
        crate::work::spawn_scoped(all, "act", || {
            s.forge.get_pr(id).and_then(|pr| s.forge.merge_rules(&pr)).is_ok()
        });
        let infos = s.git.is_some().then(|| crate::work::spawn_scoped(all, "act", || read::branches(s)));
        let pr = s.pr_read(id);
        (
            pr,
            infos
                .map(|h| h.join().unwrap_or_else(|_| Err(anyhow::anyhow!("the branches could not be read")))),
        )
    })
}

fn same_head(read: Option<&str>, pr: &PullRequest) -> Result<()> {
    if pr.is_at(read) { Ok(()) } else { Err(Moved::Commits.into()) }
}

pub(super) fn resolve(s: &Session, q: ResolveRequest) -> Result<Done> {
    s.forge.resolve_comment(q.pr, q.thread, q.resolved)?;
    Ok(Done { said: if q.resolved { "Resolved".into() } else { "Reopened".into() } })
}

pub(super) fn verdict(s: &Session, q: VerdictRequest) -> Result<Answered> {
    if let Some(shown) = q.held {
        let held = held_back(s, q.pr)?;
        if held != shown as usize {
            return Err(no(400, held_differs(held, shown)));
        }
    }
    let Some(verdict) = q.verdict else {
        s.answer(q.pr, None, None)?;
        return Ok(Answered { said: "Taken back".into(), ..Default::default() });
    };
    let a = Answer {
        held: q.held.map(|n| Shown::Count(n as usize)),
        words: said_with(s, q.body.as_deref()),
        verdict: Some(match verdict {
            VerdictKind::Approved => Verdict::Approve,
            VerdictKind::ChangesRequested => Verdict::RequestChanges,
        }),
        read: q.head,
    };
    send_review(s, q.pr, &a)
}

fn said_with(s: &Session, body: Option<&str>) -> Option<String> {
    body.map(str::trim).filter(|b| !b.is_empty()).map(|b| named(s, b))
}

fn send_review(s: &Session, pr: u64, a: &Answer) -> Result<Answered> {
    match s.send_review(pr, a) {
        Ok(sent) => Ok(Answered { said: sent.says(), ..Default::default() }),
        Err(e) => match e.downcast_ref::<PartSent>() {
            Some(stopped) => {
                let why = || Some(trouble(stopped.stopped_by()));
                Ok(Answered {
                    said: stopped.says(),
                    held_left: (stopped.left > 0).then(why).flatten(),
                    body_left: stopped.summary_left.then(why).flatten(),
                    verdict_unsure: stopped.verdict_left.is_some() && stopped.verdict_unsure,
                    verdict_left: stopped.verdict_left.and(why()),
                })
            }
            None => Err(e),
        },
    }
}

pub(super) fn rerun(s: &Session, q: RerunRequest) -> Result<Done> {
    let builds = unsent(s.forge.builds(q.pr))?;
    let b = read::find_build(&builds, &q.build)?;
    if !s.forge.can_rerun(b) {
        return Err(no(409, "this build belongs to another service, which has to run it again"));
    }
    s.forge.rerun_build(b)?;
    s.forge.forget_builds(q.pr);
    Ok(Done { said: format!("{} started again", b.name) })
}

fn named(s: &Session, body: &str) -> String {
    if !body.contains('@') {
        return body.into();
    }
    let all = s.forge.members().unwrap_or_default();
    crate::forge::with_handles(body, &crate::forge::named_in(body, &all))
}

const SINCE: &str = "somebody changed this since you opened it; look again";

fn still(was: &str, now: &str) -> Result<()> {
    match words::same(was, now) {
        true => Ok(()),
        false => Err(moved(SINCE)),
    }
}

fn filled<'a>(text: &'a str, what: &str) -> Result<&'a str> {
    match text.trim() {
        "" => Err(no(400, format!("{what} cannot be empty"))),
        t => Ok(t),
    }
}

/// Read before a write.
fn now_of(s: &Session, id: u64) -> Result<PullRequest> {
    unsent(s.pr_now(id))
}

fn write_words(s: &Session, id: u64, field: stack::PrField, was: &str, text: &str) -> Result<String> {
    let (git, f, pr) = (s.review_git()?, s.forge.as_ref(), now_of(s, id)?);
    let held = words::unsent(&git, f, &pr)?;
    let stands = held.as_ref().map_or_else(|| words::on_host(&pr, field), |u| u.stands(&pr, field));
    still(was, stands)?;
    let edit = words::Edit { field, text, read: &[was], now: false, cwd: git.root() };
    let wrote = words::write(&git, f, id, &edit, &mut |_| {}).map_err(moved_text)?;
    let saved = format!("{} saved", crate::text::capital(field.label()));
    Ok(match wrote {
        words::Wrote::Waits(u) if u.changed() => u.says(),
        words::Wrote::Waits(_) => format!("{saved} here. It goes out when you push"),
        words::Wrote::Sent { pr, .. } if field == stack::PrField::Description => {
            [&[saved], &*crate::forge::charts::left_here(pr.written())].concat().join(". ")
        }
        words::Wrote::Sent { .. } | words::Wrote::Same(_) => saved,
    })
}

/// Another text was written, here or on the host, since the one the phone showed.
fn moved_text(e: anyhow::Error) -> anyhow::Error {
    match () {
        () if e.is::<words::WrittenSince>() => moved(format!("{e:#}")),
        () if e.is::<words::CommentChanged>() => moved(SINCE),
        () => e,
    }
}

fn waiting(s: &Session, id: u64, act: WaitingAct, texts: &[WaitingText]) -> Result<String> {
    let (git, f) = (s.review_git()?, s.forge.as_ref());
    let field = |what: &str| words::BOTH.into_iter().find(|f| f.label() == what);
    let seen = texts.iter().map(|t| {
        let field = field(&t.what).ok_or_else(|| no(400, format!("no text is called {}", t.what)))?;
        Ok(words::Seen { field, mine: &t.mine, host: &t.host })
    });
    let seen: Vec<words::Seen> = seen.collect::<Result<_>>()?;
    let went = match act {
        WaitingAct::Discard => {
            words::discard(&git, f, id, &seen).map_err(moved_text)?;
            return Ok("Thrown away. It says what reviewers see".into());
        }
        WaitingAct::Send => words::send(&git, f, id)?,
        WaitingAct::UseMine => {
            let pr = now_of(s, id)?;
            words::use_mine(&git, f, &pr, &seen).map_err(moved_text)?
        }
    };
    Ok(went.map_or_else(|| "Yours goes out when you push".into(), |w| w.lines().join(". ")))
}

pub(super) fn edit(s: &Session, q: EditRequest) -> Result<Done> {
    let Some(id) = q.pr else { return edit_local(s, q) };
    let f = s.forge.as_ref();
    let said = match q.edit {
        Edit::Title { was, now } => {
            write_words(s, id, stack::PrField::Title, &was, filled(&now, "the title")?)?
        }
        Edit::Description { was, now } => write_words(s, id, stack::PrField::Description, &was, now.trim())?,
        Edit::Waiting { act, texts } => waiting(s, id, act, &texts)?,
        Edit::Draft { on } => match f.set_draft(id, on)?.draft {
            true => "It is a draft".into(),
            false => "Ready for review".into(),
        },
        Edit::Reviewers { add, remove } => {
            let [add, remove] = [&add, &remove].map(|of| of.iter().map(String::as_str).collect::<Vec<_>>());
            let pr = now_of(s, id)?;
            let change = |git: Option<&Recording>| stack::asked::change(git, f, &pr, &add, &remove);
            let done = match s.git() {
                Ok(git) => {
                    let what = format!("change who reviews #{id}");
                    journal::recorded(git, By::Phone, what, |git| change(Some(git)))?.0?
                }
                Err(_) => change(None)?,
            };
            match done.unasked {
                none if none.is_empty() => "Reviewers saved".into(),
                said => said.join(". "),
            }
        }
        Edit::AskAgain { who } => {
            if !now_of(s, id)?.reviewers.iter().any(|r| r.id.as_ref() == Some(&who)) {
                return Err(moved("that person is not a reviewer any more"));
            }
            f.rerequest_review(id, &who)?;
            "Asked again".into()
        }
        Edit::Comment { comment, was, now } => {
            let now = filled(&now, "the comment")?;
            let is = mine(s, id, comment)?;
            words::rewrite_read(f, id, is, words::Was::Read(&was), &named(s, now)).map_err(moved_text)?;
            "Comment saved".into()
        }
        Edit::DeleteComment { comment } => {
            mine(s, id, comment)?;
            f.delete_comment(id, comment)?;
            "Comment deleted".into()
        }
        Edit::Task { task, to } => {
            let tracker = s.tracker.as_ref().ok_or_else(|| no(409, "no task tracker is set up here"))?;
            match crate::tracker::move_to(tracker.as_ref(), &task, &to)? {
                Some(t) => format!("{task} is {}", t.to),
                None => return Err(moved(format!("{task} cannot go to {to} from where it is now"))),
            }
        }
    };
    Ok(Done { said })
}

fn mine(s: &Session, pr: u64, comment: u64) -> Result<Comment> {
    s.forge.invalidate_pr(pr);
    let all = unsent(s.forge.comments(pr))?;
    let c = all.into_iter().find(|c| c.id == comment && !c.deleted);
    let c = c.ok_or_else(|| moved("that comment is gone"))?;
    if !c.author_is_me {
        return Err(no(403, "only your own comments can be changed"));
    }
    Ok(c)
}

fn edit_local(s: &Session, q: EditRequest) -> Result<Done> {
    let branch = q.branch.as_deref().ok_or_else(|| no(400, "which change? pr or branch"))?;
    let now = super::read::Reading::load(s, &super::Which::Branch(branch.into()))?;
    let parent = now.destination().ok_or_else(|| no(409, "pick where it lands on your computer first"))?;
    let (field, read, text, standing) = match &q.edit {
        Edit::Title { was, now: text } => {
            (stack::PrField::Title, was, filled(text, "the title")?, now.title())
        }
        Edit::Description { was, now: text } => {
            (stack::PrField::Description, was, text.trim(), now.description())
        }
        _ => return Err(no(409, format!("{branch} has no pull request yet"))),
    };
    still(read, standing)?;
    stack::refuse_open(s.git()?, s.forge.as_ref(), branch)?;
    let what = format!("write the {} of {branch}", field.label());
    let write = |git: &Recording| stack::set_pr_text(git, branch, parent, field, text);
    journal::recorded(s.git()?, By::Phone, what, write)?.0?;
    Ok(Done { said: "Saved".into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_command_is_undone_without_its_flags() {
        let typed = format!("{} track low --title Two words --yes", crate::brand::CLI);
        let entry = |what: &str, by| Entry::of_a_test(what, by);
        assert_eq!(label(&entry(&typed, By::Command)), "Undo: track low");
        assert_eq!(label(&entry("restack a -- b", By::Window)), "Undo: restack a -- b in the window");
    }
}
