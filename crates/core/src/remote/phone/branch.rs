use anyhow::Result;

use super::act::{Run, Told};
use super::read;
use super::wire::*;
use super::{moved, no};
use crate::forge::PrState;
use crate::session::Session;
use crate::stack::offers::{self, Around, Offer};
use crate::stack::{self, BranchInfo, BranchState, fold, plan as plans, plan::title};

pub(super) fn trunk_row(s: &Session) -> Option<BranchInfo> {
    let st = stack::branch_status(s.git().ok()?, s.forge.as_ref()).ok()?;
    stack::trunk_ahead(&st)
}

pub(super) fn is_offer(i: &BranchInfo) -> bool {
    i.offer && matches!(i.state, BranchState::Branch { .. })
}

/// Without those that a worktree has open: nothing on the phone picks them.
fn residue(s: &Session, infos: &[BranchInfo]) -> Result<Vec<String>> {
    let git = s.git()?;
    let st = stack::branch_status(git, s.forge.as_ref())?;
    let mut goes = stack::residue(infos, Some(&st)).goes;
    if !goes.is_empty() {
        let held = git.linked_worktrees()?;
        goes.retain(|b| !held.contains_key(b));
    }
    Ok(goes)
}

pub(super) fn more(s: &Session, infos: &[BranchInfo], info: &BranchInfo) -> Vec<OpButton> {
    offered(s, infos, info)
}

pub(super) fn offered(s: &Session, infos: &[BranchInfo], info: &BranchInfo) -> Vec<OpButton> {
    if s.git.is_none() {
        return Vec::new();
    }
    let all: Vec<&BranchInfo> = infos.iter().collect();
    let how = s.sync_how();
    let around = Around { git: true, local_only: s.local_only(), how };
    let own = read::page_op(s, infos, info).map(|b| b.op);
    let mut out = Vec::new();
    if !s.local_only()
        && own != Some(OpKind::PushStack)
        && let Some(p) = offers::stack_push(&all, &info.branch)
    {
        out.push(OpButton { op: OpKind::PushStack, label: p.label() });
    }
    match info.action_label(how) {
        // Something else is first, and what is here can still go up as it is.
        Some(label) if info.moved_on().is_some() => {
            if !s.local_only() && own != Some(OpKind::Push) {
                out.push(OpButton { op: OpKind::Push, label })
            }
        }
        _ if matches!(info.state, BranchState::Outdated { draft: false, .. }) => {
            out.push(OpButton { op: OpKind::Merge, label: "Merge".into() })
        }
        _ => {}
    }
    if is_offer(info) {
        out.push(OpButton { op: OpKind::Hide, label: "Hide".into() });
    }
    for offer in offers::offers(&all, info, &around) {
        let button = match offer {
            Offer::Restack => (OpKind::Restack, "Restack".to_string()),
            Offer::Untrack { .. } => (OpKind::Untrack, "Untrack".to_string()),
            Offer::NewPr { on_host: true } => (OpKind::OpenOnHost, "Create PR".into()),
            Offer::NewPr { on_host: false } => (OpKind::Open, "Create local PR".into()),
            Offer::Submit => (OpKind::Push, "Push & create PR".into()),
            Offer::SubmitDraft => (OpKind::PushDraft, "Push as draft".into()),
            Offer::PushOver => (OpKind::PushOver, "Force push".into()),
            Offer::Sync { label } => (OpKind::Sync, label),
            Offer::Retarget => (OpKind::Retarget, "Switch target".into()),
            Offer::Fold { parent, pr } => (OpKind::Fold, offers::fold_label(&parent, pr)),
            Offer::Delete { .. } => (OpKind::Delete, "Delete branch".into()),
        };
        if Some(button.0) != own && !out.iter().any(|b| b.op == button.0) {
            out.push(OpButton { op: button.0, label: button.1 });
        }
    }
    out
}

pub(super) fn plan(
    s: &Session,
    infos: &[BranchInfo],
    info: &BranchInfo,
    op: OpKind,
    how: Option<&str>,
    told: &mut Told,
) -> Result<(String, plans::Plan, Run)> {
    let branch = info.branch.as_str();
    let forge = s.forge.as_ref();
    let git = s.git()?;
    let all: Vec<&BranchInfo> = infos.iter().collect();
    Ok(match op {
        OpKind::Open | OpKind::OpenOnHost => {
            let onto = match info.destinations.is_empty() {
                true => stack::destinations(git, branch)?,
                false => info.destinations.clone(),
            };
            let Some(parent) = pick(onto, how, told)? else {
                return Ok(stuck(&format!("Create a pull request from {branch}"), unpicked(told)));
            };
            if op == OpKind::OpenOnHost {
                let mut made = plans::push(git, forge, branch, Some(&parent))?;
                if made.blocked.is_none() {
                    made.blocked = refused(git, info, &parent)?;
                }
                told.note("It opens ready for review", Tone::Quiet);
                return Ok((format!("Pull request onto {parent}"), made, Run::Push { parent: Some(parent) }));
            }
            let made = plans::Plan {
                steps: vec![title::track(branch, &parent)],
                notes: vec!["Nothing is sent to the host until you push".into()],
                blocked: refused(git, info, &parent)?,
                ..Default::default()
            };
            (format!("Local PR onto {parent}"), made, Run::Open { parent })
        }
        OpKind::Retarget => {
            let mut onto = offers::targets(git, &all, branch)?;
            let again = info.parent.clone().filter(|_| info.state == BranchState::Diverged);
            let again = info.facts.parent_gone.as_ref().map(|g| g.onto.clone()).or(again);
            onto.retain(|o| Some(o) != again.as_ref());
            onto.splice(0..0, again.clone());
            let Some(parent) = pick(onto, how.or(again.as_deref()), told)? else {
                let why = match told.ways.is_empty() {
                    true => offers::nowhere(git, &all, branch),
                    false => unpicked(told).into(),
                };
                return Ok(stuck(&format!("Where {branch} goes"), &why));
            };
            if info.facts.parent_gone.is_some() && again.as_ref() == Some(&parent) {
                let mut made = plans::put_on(git, forge, branch, &parent)?;
                made.blocked = made.blocked.or(refused(git, info, &parent)?);
                let seen = made.pin.clone();
                return Ok((format!("Put {branch} on {parent}"), made, Run::PutOn { onto: parent, seen }));
            }
            let mut made = plans::Plan {
                steps: vec![title::track(branch, &parent)],
                notes: Vec::new(),
                blocked: refused(git, info, &parent)?,
                ..Default::default()
            };
            match info.pr.as_ref().filter(|p| p.state == PrState::Open && p.destination_branch != parent) {
                Some(pr) => made.steps.push(title::retarget(pr.id, &parent)),
                None => made.notes.push("Nothing is sent to the host".into()),
            }
            (
                format!("{branch} onto {parent}"),
                made,
                Run::Retarget { parent, shown: stack::WentTo::of(info.pr.as_ref()) },
            )
        }
        OpKind::PushDraft => {
            let parent = info.parent.clone().ok_or_else(|| moved("it has no destination any more"))?;
            let made = plans::push(git, forge, branch, Some(&parent))?;
            told.note("It opens as a draft", Tone::Quiet);
            (format!("Push {branch} as a draft"), made, Run::PushDraft { parent })
        }
        OpKind::PushStack => {
            let push =
                offers::stack_push(&all, branch).ok_or_else(|| moved("the stack has nothing to send"))?;
            let made = plans::push_stack(git, forge, &push.top)?;
            if push.opens > 0 {
                told.note("What it opens is ready for review", Tone::Quiet);
            }
            (push.label(), made, Run::PushStack { top: push.top })
        }
        OpKind::PushOver => {
            let mut made = plans::push_over(git, Some(forge), branch)?;
            std::mem::take(&mut made.notes).into_iter().for_each(|gone| told.note(gone, Tone::Warn));
            let seen = made.pin.as_ref().and_then(|p| p.on_origin(branch)).unwrap_or_default().to_string();
            (format!("Force push {branch}"), made, Run::PushOver { seen })
        }
        OpKind::PushTrunk => (format!("Push {branch}"), plans::push_trunk(git, branch)?, Run::PushTrunk),
        OpKind::Fold => match fold::plan(git, forge, branch) {
            Err(e) => stuck("Fold into the branch under it", &format!("{e:#}")),
            Ok(f) => folding(f, told),
        },
        OpKind::Delete => {
            let made = plans::delete(git, forge, branch)?;
            let seen = made.pin.as_ref().and_then(|p| p.here(branch)).cloned().unwrap_or_default();
            (format!("Delete {branch}"), made, Run::Delete { seen })
        }
        OpKind::Untrack => {
            let above = offers::untracked_with(&all, branch)
                .ok_or_else(|| moved("a pull request is open on a branch above it"))?;
            let going = || std::iter::once(branch).chain(above.iter().map(String::as_str));
            let made = plans::Plan {
                steps: going().map(|b| format!("Take {b} out of the stack")).collect(),
                notes: vec![
                    "The branches and their commits stay. A new commit brings one back to the list".into(),
                ],
                ..Default::default()
            };
            (format!("Untrack {branch}"), made, Run::Untrack { above })
        }
        OpKind::Hide => {
            let made = plans::Plan {
                steps: vec![format!("Hide {branch} from the lists")],
                notes: vec!["The branch stays under Other branches. A new commit brings it back".into()],
                ..Default::default()
            };
            (format!("Hide {branch}"), made, Run::Hide)
        }
        _ => return Err(no(400, "that is the branch's own button")),
    })
}

/// The push of `branch` that asks where something of it goes: both answers, and what it does after the one picked.
pub(super) fn answered(
    s: &Session,
    branch: &str,
    asked: &stack::placed::Question,
    how: Option<&str>,
    (made, mut run): (plans::Plan, Run),
    told: &mut Told,
) -> Result<(plans::Plan, Run)> {
    let answers = asked.answers();
    if how.is_some_and(|how| !answers.iter().any(|(onto, _)| onto == how)) {
        return Err(moved("where it goes changed on the host"));
    }
    let way = |(id, label): (String, String)| WayView { on: how == Some(id.as_str()), id, label };
    told.ways = answers.into_iter().map(way).collect();
    let Some(onto) = how else {
        return Ok((plans::Plan { blocked: Some(asked.asks()), ..made }, Run::Nothing));
    };
    if stack::placed::goes_with(s.git()?, s.forge.as_ref(), onto)? && !matches!(run, Run::PushStack { .. }) {
        run = Run::PushStack { top: branch.into() };
    }
    let (top, whole) = match &run {
        Run::PushStack { top } => (top.as_str(), true),
        _ => (branch, false),
    };
    let mut made = plans::push_answered(s.git()?, s.forge.as_ref(), (top, whole), (asked, onto))?;
    if let Some(next) = &made.question {
        made.blocked = Some(format!("{}. Answer that one on the computer first", next.says()));
    }
    told.answer = Some((asked.branch.clone(), onto.into()));
    Ok((made, run))
}

/// What a sync does now that something under it merged, as a run of it on a copy says.
pub(super) fn moving_on(
    git: &crate::git::Git,
    forge: &dyn crate::forge::Forge,
    told: &mut Told,
) -> Result<plans::Plan> {
    let would = stack::rehearse::rehearse_sync(git, forge)?.report;
    let done = would.done.iter().filter_map(|l| {
        stack::effect::Effect::of(l).map_or_else(|| stack::said::receipt(l), |e| Some(e.will()))
    });
    let steps = done.collect();
    would.asks.iter().for_each(|deed| told.note(deed.waits(), Tone::Warn));
    would.left.iter().for_each(|left| told.note(crate::notice::plain(&left.says), Tone::Warn));
    Ok(plans::Plan { steps, blocked: would.stopped.map(|s| s.describe()), ..Default::default() })
}

pub(super) fn clean_up(
    s: &Session,
    infos: &[BranchInfo],
    told: &mut Told,
) -> Result<(String, plans::Plan, Run)> {
    let branches = residue(s, infos)?;
    let git = s.git()?;
    let made = plans::clean_up(git, s.forge.as_ref(), &branches)?;
    for b in &branches {
        told.pins.push(format!("{b} {}", git.rev_parse(b).unwrap_or_default()));
    }
    Ok((clean_up_label(branches.len()), made, Run::CleanUp { branches }))
}

fn clean_up_label(n: usize) -> String {
    format!("Clean up {n} finished branch{}", if n == 1 { "" } else { "es" })
}

fn folding(f: fold::Plan, told: &mut Told) -> (String, plans::Plan, Run) {
    told.pins.push(f.tip.clone());
    told.pins.extend(f.costs().into_iter().chain(f.says_where()));
    let mut made = plans::Plan { steps: f.steps(), ..Default::default() };
    made.notes.push(f.sums_up());
    f.plain_costs().into_iter().for_each(|c| told.note(c, Tone::Warn));
    f.plain_moves().into_iter().for_each(|c| told.note(c, Tone::Info));
    if matches!(f.shape, fold::Shape::Squash { .. }) {
        told.writes = Some(WritesView {
            label: "Commit message".into(),
            text: f.message_text(),
            may_edit: true,
            optional: false,
        });
    }
    (format!("Fold {} into {}", f.branch, f.parent), made, Run::Fold(Box::new(f), None))
}

fn unpicked(told: &Told) -> &'static str {
    match told.ways.is_empty() {
        true => "There is no other branch it could go to",
        false => "Pick the branch it goes to",
    }
}

fn stuck(title: &str, why: &str) -> (String, plans::Plan, Run) {
    (title.into(), plans::Plan { blocked: Some(why.into()), ..Default::default() }, Run::Nothing)
}

fn refused(git: &crate::git::Git, info: &BranchInfo, parent: &str) -> Result<Option<String>> {
    let store = stack::Store::load(git)?;
    Ok(stack::can_track(git, &store, &info.branch, parent, info.pr.as_ref()).err().map(|e| format!("{e:#}")))
}

fn pick(onto: Vec<String>, how: Option<&str>, told: &mut Told) -> Result<Option<String>> {
    let picked = match how {
        Some(h) => Some(
            onto.iter()
                .find(|o| *o == h)
                .cloned()
                .ok_or_else(|| moved(format!("it cannot go to {h} now")))?,
        ),
        None if onto.len() == 1 => onto.first().cloned(),
        None => None,
    };
    told.ways = onto
        .into_iter()
        .map(|o| WayView { on: Some(&o) == picked.as_ref(), id: o.clone(), label: o })
        .collect();
    Ok(picked)
}

pub(super) fn list(s: &Session, can_act: bool) -> Result<BranchesView> {
    s.git()?;
    let infos = read::branches(s)?;
    let trunk = s.git()?.trunk()?;
    let row = |i: &BranchInfo| crate::remote::phone::wire::MineRow {
        more: if can_act { offered(s, &infos, i) } else { Vec::new() },
        ..read::mine_row(s, &infos, 0, i, can_act)
    };
    let shown = read::shown(&infos);
    let above = |i: &BranchInfo| shown.iter().any(|(_, x)| (&x.branch, &x.state) == (&i.branch, &i.state));
    let mut rest: Vec<&BranchInfo> = infos.iter().filter(|i| read::listed(i) && !above(i)).collect();
    rest.sort_by(|a, b| b.updated.cmp(&a.updated));
    let done = if can_act { residue(s, &infos)?.len() } else { 0 };
    Ok(BranchesView {
        rows: trunk_row(s).iter().chain(rest).map(row).collect(),
        clean_up: (done > 0).then(|| OpButton { op: OpKind::CleanUp, label: clean_up_label(done) }),
        undo: match can_act {
            true => super::act::undo_button(s, &trunk),
            false => None,
        },
        trunk,
    })
}

pub(super) fn said(b: &str, above: &[String]) -> String {
    match above.len() {
        0 => format!("{b} is out of the stack"),
        _ => format!("{b} and {} are out of the stack", above.join(", ")),
    }
}

pub(super) fn shared(e: anyhow::Error) -> anyhow::Error {
    match e.downcast_ref::<stack::RewritesShared>() {
        Some(r) => no(
            409,
            format!("{} is {} other work lands on. Force push it from your computer", r.branch, r.kind),
        ),
        None => e,
    }
}
