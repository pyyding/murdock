use anyhow::Result;

use super::newer::{newer, preview_of};
use super::{
    Action, BranchInfo, BranchState, Intent, Moves, Op, Store, destinations, intent_by, merge, swallowed,
};
use crate::config::SyncHow;
use crate::forge::{PrState, PullRequest};
use crate::git::Git;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offer {
    Restack,
    Untrack {
        above: Vec<String>,
    },
    NewPr {
        on_host: bool,
    },
    Submit,
    SubmitDraft,
    PushOver,
    /// By its name: the plan of a rebase onto where it goes, or of a merge of that into it.
    Sync {
        label: String,
    },
    Retarget,
    Fold {
        parent: String,
        pr: Option<u64>,
    },
    Delete {
        merged: bool,
    },
}

/// What `Offer::Fold` is called: no pull request is merged by it, and the host is asked for no merge.
pub fn fold_label(parent: &str, pr: Option<u64>) -> String {
    match pr {
        Some(n) => format!("Fold into {parent} (#{n})"),
        None => format!("Fold into {parent}"),
    }
}

#[derive(Debug, Clone, Default)]
pub struct Around {
    pub git: bool,
    pub local_only: bool,
    /// How a branch is brought up to date with where it goes.
    pub how: SyncHow,
}

pub fn offers(infos: &[&BranchInfo], info: &BranchInfo, around: &Around) -> Vec<Offer> {
    let mut out = Vec::new();
    if matches!(info.state, BranchState::TrunkAhead { .. }) {
        return out;
    }
    let open = info.pr.as_ref().is_some_and(|p| p.state == PrState::Open);
    let pushable = !around.local_only && info.parent.is_some() && wait_below(infos, &info.branch).is_none();
    if around.git
        && info.parent.is_some()
        && !open
        && !info.facts.landed
        && let Some(above) = untracked_with(infos, &info.branch)
    {
        out.push(Offer::Untrack { above });
    }
    if around.git && restacks_here(infos, info) {
        out.push(Offer::Restack);
    }
    let on_host = info.facts.on_origin && !around.local_only;
    match &info.state {
        _ if info.state.action() == Some(Action::NewPr) && info.facts.local && on_host => {
            out.push(Offer::NewPr { on_host: false })
        }
        BranchState::Local { .. } if pushable => out.push(Offer::SubmitDraft),
        BranchState::RemoteChanged if !around.local_only && info.another().is_none() => {
            out.push(Offer::PushOver)
        }
        _ => {}
    }
    if around.git
        && !around.local_only
        && let Some(newer) = newer(infos, info).filter(|n| n.offers)
    {
        out.push(Offer::Sync { label: preview_of(around.how, &newer.onto) });
    }
    let mine_open = open && info.pr.as_ref().is_some_and(|p| p.author_is_me) && !around.local_only;
    if around.git
        && (matches!(
            info.state,
            BranchState::Branch { .. } | BranchState::Local { .. } | BranchState::ParentGone { .. }
        ) || mine_open)
    {
        out.push(Offer::Retarget);
    }
    if matches!(info.state, BranchState::Open { .. })
        && info.stacked
        && info.pr.is_some()
        && let Some((parent, pr)) = fold_parent(infos, &info.branch)
    {
        out.push(Offer::Fold { parent, pr });
    }
    if info.can_delete() {
        out.push(Offer::Delete { merged: info.state == BranchState::Merged });
    }
    out
}

pub fn untracked_with(infos: &[&BranchInfo], branch: &str) -> Option<Vec<String>> {
    let mut going = vec![branch.to_string()];
    let mut at = 0;
    while let Some(under) = going.get(at).cloned() {
        at += 1;
        for i in infos.iter().filter(|i| i.stacked && i.parent.as_deref() == Some(under.as_str())) {
            if i.pr.as_ref().is_some_and(|p| p.state == PrState::Open) {
                return None;
            }
            if !going.contains(&i.branch) {
                going.push(i.branch.clone());
            }
        }
    }
    going.remove(0);
    Some(going)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wait {
    NoDestination(String),
    NotPushed(String),
    ParentGone(String),
}

impl Wait {
    pub fn branch(&self) -> &str {
        match self {
            Wait::NoDestination(b) | Wait::NotPushed(b) | Wait::ParentGone(b) => b,
        }
    }

    pub fn why(&self) -> &'static str {
        match self {
            Wait::NoDestination(_) => "no destination chosen",
            Wait::NotPushed(_) => "not pushed yet",
            Wait::ParentGone(_) => "what it sat on is gone",
        }
    }

    pub fn hint(&self) -> &'static str {
        match self {
            Wait::NoDestination(_) => "Give that branch a destination first; then this one can be pushed",
            Wait::NotPushed(_) => "Push that branch first, from its own page; then this one can be pushed",
            Wait::ParentGone(_) => "Put that branch on another one first; then this one can be pushed",
        }
    }
}

pub fn wait_below(infos: &[&BranchInfo], branch: &str) -> Option<Wait> {
    let find = |b: &str| infos.iter().copied().find(|i| i.branch == b);
    let mut seen = vec![branch.to_string()];
    let mut cur = find(branch);
    while let Some(up) = cur.and_then(|i| i.parent.as_deref()).and_then(find) {
        if seen.contains(&up.branch) {
            return None;
        }
        match up.state {
            BranchState::Branch { .. } => return Some(Wait::NoDestination(up.branch.clone())),
            BranchState::Local { .. } => return Some(Wait::NotPushed(up.branch.clone())),
            BranchState::ParentGone { .. } => return Some(Wait::ParentGone(up.branch.clone())),
            BranchState::Theirs { .. } | BranchState::TrunkAhead { .. } => return None,
            _ => {}
        }
        seen.push(up.branch.clone());
        cur = Some(up);
    }
    None
}

/// Whether Restack is what moves `info` on, and starts at none under it (`restacks_from`).
pub fn restacks_here(infos: &[&BranchInfo], info: &BranchInfo) -> bool {
    info.action() == Some(Action::Update) && restacks_from(infos, &info.branch).is_none()
}

/// Where a restack of `branch` starts, if under it: at the lowest whose parent moved, where that one is more than
/// behind trunk. The plan of a restack says the same. Where the one it sits on lost commits on origin, it is that one,
/// as it is pulled first.
pub fn restacks_from<'a>(infos: &[&'a BranchInfo], branch: &str) -> Option<&'a BranchInfo> {
    let mine = |i: &&BranchInfo| !matches!(i.state, BranchState::Merged | BranchState::Theirs { .. });
    let info = infos.iter().copied().find(|i| i.branch == branch);
    if let Some(lost) = info.and_then(|info| lost(infos, info)) {
        return Some(lost);
    }
    let line = line_of(infos, branch).into_iter().take_while(|i| i.branch != branch);
    let low = line.filter(mine).find(|i| i.facts.behind)?;
    let f = &low.facts;
    let more = f.needs_update || f.behind_origin > 0 || f.remote_changed || f.diverged || f.in_conflict;
    more.then_some(low)
}

/// The one `info` sits on, where that lost commits on origin which `info` has still.
fn lost<'a>(infos: &[&'a BranchInfo], info: &BranchInfo) -> Option<&'a BranchInfo> {
    let parent = info.on_lost()?;
    infos.iter().copied().find(|i| i.branch == parent)
}

pub fn fold_parent(infos: &[&BranchInfo], target: &str) -> Option<(String, Option<u64>)> {
    let infos: Vec<BranchInfo> = infos.iter().map(|i| (*i).clone()).collect();
    let chain = merge::chain(&infos, target);
    let parent = chain.len().checked_sub(2).map(|i| chain[i].clone())?;
    let pr = merge::row_of(&infos, &parent).and_then(|i| i.pr.as_ref()).map(|p| p.id);
    Some((parent, pr))
}

pub fn line_of<'a>(infos: &[&'a BranchInfo], branch: &str) -> Vec<&'a BranchInfo> {
    let find = |b: &str| infos.iter().copied().find(|i| i.branch == b);
    let mut chain: Vec<&BranchInfo> = Vec::new();
    let Some(mut cur) = find(branch) else { return Vec::new() };
    loop {
        chain.insert(0, cur);
        match cur.parent.as_deref().and_then(find) {
            Some(p) if !chain.iter().any(|i| i.branch == p.branch) => cur = p,
            _ => break,
        }
    }
    let Some(mut top) = find(branch) else { return Vec::new() };
    while let Some(child) = infos.iter().copied().find(|i| {
        i.parent.as_deref() == Some(top.branch.as_str()) && !chain.iter().any(|c| c.branch == i.branch)
    }) {
        chain.push(child);
        top = child;
    }
    chain
}

/// The stack `branch` belongs to, bottom first: its line, cut where a base ends one stack and what
/// sits on it starts the next. A base is the top of the stack under it.
pub fn stack_line<'a>(infos: &[&'a BranchInfo], branch: &str) -> Vec<&'a BranchInfo> {
    let line = line_of(infos, branch);
    let Some(here) = line.iter().position(|i| i.branch == branch) else { return line };
    let from = line[..here].iter().rposition(|i| i.base).map_or(0, |under| under + 1);
    let to = line[here..].iter().position(|i| i.base).map_or(line.len(), |top| here + top + 1);
    line[from..to].to_vec()
}

/// What stands straight on `branch` in its stack. More than one, and the stack goes on more than one way; the
/// first is the one [`stack_line`] follows. On a base others start stacks of their own.
pub fn ways_on<'a>(infos: &[&'a BranchInfo], branch: &str) -> Vec<&'a BranchInfo> {
    let line = line_of(infos, branch);
    let Some(here) = line.iter().position(|i| i.branch == branch).filter(|at| !line[*at].base) else {
        return Vec::new();
    };
    let on_it = infos.iter().copied().filter(|i| i.parent.as_deref() == Some(branch));
    // A loop of parents comes back to what is under it.
    on_it.filter(|i| !line[..=here].iter().any(|under| under.branch == i.branch)).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackPush {
    pub top: String,
    pub going: Vec<String>,
    pub opens: usize,
    pub forced: bool,
}

impl StackPush {
    pub fn label(&self) -> String {
        let verb = if self.forced { "Force push" } else { "Push" };
        format!("{verb} the stack ({})", self.going.len())
    }
}

/// The push of the stack `branch` is in, by what its plan does with each: what is under the top goes with it down to
/// where one has an open pull request, and what needs a restack first stays, with what sits on it. None where nothing
/// but `branch` goes, where something of `branch` would stay, or where the push is refused.
pub fn stack_push(infos: &[&BranchInfo], branch: &str) -> Option<StackPush> {
    let line = line_of(infos, branch);
    let here = line.iter().position(|i| i.branch == branch)?;
    let low = line[..=here].iter().rposition(|i| !i.facts.tracked).map_or(0, |under| under + 1);
    // Whether it opens one, and none where it is refused.
    let opens = |i: &BranchInfo| -> Option<bool> {
        let refused = i.facts.behind_origin > 0 || i.facts.remote_changed || i.facts.parent_gone.is_some();
        let intent = intent_by(i.pr.clone(), &i.branch, i.parent.as_deref()?).ok().filter(|_| !refused)?;
        Some(matches!(intent, Intent::Create) && !i.pr_not_known())
    };
    let goes = |i: &BranchInfo| opens(i).map(|opens| opens || i.facts.unpushed);
    let above =
        line[here + 1..].iter().take_while(|i| i.facts.tracked && !i.facts.behind && goes(i).is_some());
    let last = here + above.count();
    let is_open = |i: &&BranchInfo| i.pr.as_ref().is_some_and(|p| p.state == PrState::Open);
    let from = |top: usize| line[..top].iter().rposition(is_open).map_or(low, |at| low.max(at + 1));
    if low > here {
        return None;
    }
    let own = goes(line[here]) == Some(true);
    let tops = || (from(here)..=last).rev().filter(|at| goes(line[*at]) == Some(true));
    // One that goes with `branch` comes before one above an open pull request.
    let top = tops().find(|at| from(*at) <= here).or_else(|| tops().next().filter(|_| !own))?;
    let sent = &line[from(top)..=top];
    let is_new = |i: &BranchInfo| opens(i) == Some(true);
    // What the lowest is on does not go along (`missing_destinations`).
    if sent.iter().any(|i| goes(i).is_none()) || sent[0].facts.parent_only_here && !is_open(&sent[0]) {
        return None;
    }
    let going: Vec<&BranchInfo> = sent.iter().copied().filter(|i| goes(i) == Some(true)).collect();
    going.iter().any(|i| i.branch != branch).then(|| StackPush {
        top: line[top].branch.clone(),
        opens: going.iter().filter(|i| is_new(i)).count(),
        forced: going.iter().any(|i| i.facts.rewrites),
        going: going.iter().map(|i| i.branch.clone()).collect(),
    })
}

/// The one right under `branch` whose commits go up with it, as they are not pushed and its own pull request stays.
pub fn comes_along<'a>(infos: &[&'a BranchInfo], branch: &str) -> Option<&'a str> {
    let find = |b: &str| infos.iter().find(|i| i.branch == b);
    let info = find(branch).filter(|i| !i.facts.needs_update)?;
    let is_sent =
        |i: &&&BranchInfo| i.facts.unpushed && i.pr.as_ref().is_some_and(|p| p.state == PrState::Open);
    find(info.parent.as_deref()?).filter(is_sent).map(|i| i.branch.as_str())
}

/// What a page puts first, in the window and on the phone alike.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum First {
    /// What the branch itself waits for.
    Own(Op),
    PushStack(StackPush),
    /// Nothing starts here before this one, under it, is dealt with.
    Below(String),
    /// Its parent merged, so it moves on to where that went.
    After {
        parent: String,
    },
    Ready,
    Ask,
    Merge,
}

/// `unasked` is whether somebody is still to be asked for review. None where there is nothing to press.
pub fn first(infos: &[&BranchInfo], info: &BranchInfo, local_only: bool, unasked: bool) -> Option<First> {
    let own = info.op();
    if info.pr.as_ref().is_some_and(|p| p.state == PrState::Open && !p.author_is_me) {
        let pull = || info.theirs_changed().then(|| Op::Pull { branch: info.branch.clone() });
        let does = own.filter(|op| matches!(op, Op::Push { .. } | Op::Pull { .. })).or_else(pull);
        return does.filter(|_| !local_only && !info.facts.rebase_here).map(First::Own);
    }
    let late_draft = matches!(info.state, BranchState::Outdated { draft: true, .. });
    let sent_first = match own {
        Some(Op::Pull { .. } | Op::Resolve { .. }) => true,
        // Where its parent moved as it merged, the way on is where that went.
        Some(Op::Push { .. }) => info.moved_on().is_none(),
        _ => false,
    };
    if let Some(parent) = parent_merged(infos, info).filter(|_| !sent_first) {
        // Nothing here moves one whose branch is not here.
        return (info.facts.local && !info.facts.rebase_here).then_some(First::After { parent });
    }
    // Out of date or not, what a draft waits for is its author's word that it is ready.
    if late_draft {
        return first_of(info.pr.as_ref()?, unasked);
    }
    match own {
        Some(Op::Resolve { .. }) => None,
        Some(Op::OpenPr { .. }) | None if !local_only && lost(infos, info).is_some() => {
            lost(infos, info).map(|parent| First::Below(parent.branch.clone()))
        }
        Some(Op::OpenPr { .. }) | None => first_of(info.pr.as_ref().filter(|_| up_as_it_is(info))?, unasked),
        Some(Op::Delete { .. }) if info.page_pr().is_some() => None,
        Some(Op::Delete { branch }) => Some(First::Own(Op::Delete { branch })),
        Some(_) if info.pr_not_known() => None,
        Some(Op::Submit { .. } | Op::Push { .. } | Op::PushTrunk { .. } | Op::Pull { .. }) if local_only => {
            None
        }
        Some(Op::Restack { branch }) => Some(match restacks_from(infos, &branch) {
            Some(low) => First::Below(low.branch.clone()),
            None => First::Own(Op::Restack { branch }),
        }),
        Some(op @ Op::Submit { .. }) => {
            Some(match (wait_below(infos, &info.branch), stack_push(infos, &info.branch)) {
                (None, _) => First::Own(op),
                (Some(Wait::NotPushed(_)), Some(push)) => First::PushStack(push),
                (Some(wait), _) => First::Below(wait.branch().into()),
            })
        }
        Some(op) => Some(First::Own(op)),
    }
}

/// The same of a pull request of mine whose branch is not here, or waits for nothing.
pub fn first_of(pr: &PullRequest, unasked: bool) -> Option<First> {
    (pr.state == PrState::Open && pr.author_is_me).then_some(match (pr.draft, unasked) {
        (true, _) => First::Ready,
        (false, true) => First::Ask,
        (false, false) => First::Merge,
    })
}

fn up_as_it_is(info: &BranchInfo) -> bool {
    matches!(info.state, BranchState::Open { .. } | BranchState::Theirs { .. })
}

/// The branch its open pull request goes to, where that one's own has merged. A deleted one has `Op::PutOn` instead.
pub(super) fn parent_merged(infos: &[&BranchInfo], info: &BranchInfo) -> Option<String> {
    if matches!(info.state, BranchState::ParentGone { .. }) {
        return None;
    }
    let into = &info.pr.as_ref().filter(|p| p.state == PrState::Open)?.destination_branch;
    infos.iter().any(|i| i.branch == *into && went_in(i)).then(|| into.clone())
}

/// Whether what sits on `info` is to move on: it merged. One with nothing of its own yet only reads so.
pub fn went_in(info: &BranchInfo) -> bool {
    info.facts.merged_by_git || info.pr.as_ref().is_some_and(|p| p.state == PrState::Merged)
}

/// Why `targets` has none for `branch`.
pub fn nowhere(git: &Git, infos: &[&BranchInfo], branch: &str) -> String {
    let holds = || swallowed(git, &Store::load(git)?, branch, &git.trunk()?);
    let there = |b: &String| infos.iter().any(|i| i.branch == branch && i.parent.as_ref() == Some(b));
    match holds().ok().flatten() {
        Some(other) if !there(&other) && git.remote_tip("origin", &other).is_none() => {
            format!("{branch} has {other}'s commits, so it can only sit on {other}. Push {other} first")
        }
        Some(other) => format!("{branch} has {other}'s commits, so it can only sit on {other}"),
        None => format!("There is nowhere else {branch} can go"),
    }
}

/// Where `branch` can go from where it is: each one that is known here and that `retarget` does not refuse.
pub fn targets(git: &Git, infos: &[&BranchInfo], branch: &str) -> Result<Vec<String>> {
    let parent_of = |b: &str| infos.iter().find(|i| i.branch == b).and_then(|i| i.parent.clone());
    let above = |b: &str| -> bool {
        let mut cur = b.to_string();
        for _ in 0..infos.len() {
            match parent_of(&cur) {
                Some(p) if p == branch => return true,
                Some(p) => cur = p,
                None => return false,
            }
        }
        false
    };
    let mut out = destinations(git, branch).unwrap_or_default();
    let mine = infos.iter().filter(|i| i.state.mine()).map(|i| i.branch.clone());
    for b in std::iter::once(git.trunk()?).chain(mine) {
        if !out.contains(&b) {
            out.push(b);
        }
    }
    let now = parent_of(branch);
    let pr = infos.iter().find(|i| i.branch == branch).and_then(|i| i.pr.as_ref());
    let open = pr.filter(|p| p.state == PrState::Open).map(|p| p.destination_branch.as_str());
    let store = Store::load(git)?;
    let moves = Moves::of(git, &store, branch, open)?;
    out.retain(|b| Some(b) != now.as_ref() && !above(b) && moves.refuse(b).is_ok());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stack::{BranchStatus, Facts, trunk_ahead};
    use proptest::prelude::*;

    fn trunk_row() -> BranchInfo {
        let status = BranchStatus {
            branch: "main".into(),
            trunk: "main".into(),
            trunk_behind: 0,
            trunk_unpushed: vec!["on main".into()],
            no_origin: false,
            dirty: 0,
            unfinished: None,
            pr: None,
            merged_away: Vec::new(),
            keeps: None,
        };
        trunk_ahead(&status).unwrap()
    }

    #[test]
    fn trunk_ahead_offers_nothing_but_its_push() {
        let trunk = trunk_row();
        let around = Around { git: true, local_only: false, ..Default::default() };
        assert_eq!(offers(&[&trunk], &trunk, &around), Vec::new());
    }

    #[test]
    fn a_push_brings_what_its_parent_has_not_pushed() {
        let open = |unpushed: bool, state| {
            let pr = PullRequest { state, ..crate::forge::fake::plain() };
            let facts = Facts { unpushed, ..Default::default() };
            BranchInfo { branch: "low".into(), pr: Some(pr), facts, ..trunk_row() }
        };
        let on_it = |needs_update| {
            let facts = Facts { needs_update, ..Default::default() };
            BranchInfo { branch: "top".into(), parent: Some("low".into()), facts, ..trunk_row() }
        };
        let says = |low: BranchInfo, top: BranchInfo| comes_along(&[&low, &top], "top").map(String::from);
        assert_eq!(says(open(true, PrState::Open), on_it(false)).as_deref(), Some("low"));
        assert_eq!(says(open(false, PrState::Open), on_it(false)), None, "all of it is there");
        assert_eq!(says(open(true, PrState::Open), on_it(true)), None, "it has none of them");
        assert_eq!(says(open(true, PrState::Declined), on_it(false)), None, "that one goes up itself");
    }

    #[test]
    fn one_whose_parent_is_gone_can_go_elsewhere() {
        let state = BranchState::ParentGone { parent: "low".into(), onto: "main".into() };
        let row = BranchInfo { branch: "top".into(), state, ..trunk_row() };
        let around = Around { git: true, local_only: false, ..Default::default() };
        assert!(offers(&[&row], &row, &around).contains(&Offer::Retarget));
    }

    /// A row for each parent: up to seven are other rows, loops and itself among them, and the rest are trunk.
    fn rows() -> impl Strategy<Value = Vec<BranchInfo>> {
        let row = trunk_row();
        prop::collection::vec((0..9usize, prop::bool::weighted(0.15)), 1..8).prop_map(move |of| {
            let named = |(n, (parent, base))| BranchInfo {
                branch: format!("b{n}"),
                parent: Some(format!("b{parent}")),
                base,
                ..row.clone()
            };
            of.into_iter().enumerate().map(named).collect()
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..Default::default() })]

        /// The way up the line of a stack is the first of the ways on from where one is, there is none where the
        /// line ends, and every way stands straight on that branch and is not under it.
        #[test]
        fn a_line_goes_on_by_the_first_of_its_ways(rows in rows()) {
            let all: Vec<&BranchInfo> = rows.iter().collect();
            let names = |of: Vec<&BranchInfo>| of.iter().map(|i| i.branch.clone()).collect::<Vec<_>>();
            for row in &rows {
                let (line, ways) = (names(stack_line(&all, &row.branch)), names(ways_on(&all, &row.branch)));
                let here = line.iter().position(|b| *b == row.branch).unwrap();
                prop_assert_eq!(line.get(here + 1), ways.first(), "from {}", row.branch);
                let whole = names(line_of(&all, &row.branch));
                let under: Vec<_> = whole.iter().take_while(|b| **b != row.branch).chain([&row.branch]).collect();
                let on = |b: &String| rows.iter().any(|r| r.branch == *b && r.parent.as_ref() == Some(&row.branch));
                prop_assert!(ways.iter().all(|b| on(b) && !under.contains(&b)), "{:?}", ways);
                let others = rows.iter().filter(|r| on(&r.branch) && !under.contains(&&r.branch));
                prop_assert_eq!(ways.len(), if row.base { 0 } else { others.count() });
            }
        }
    }
}
