use std::path::PathBuf;

use anyhow::Result;

use crate::config::SyncHow;
use crate::forge::{Forge, PrState, PullRequest, Stackable};
use crate::git::{Git, Holdings, Reach, Refs, Unfinished};
use crate::stack::Store;
use crate::stack::exact::{has_old, lost_under, news, own};
use crate::stack::newer::{has_new, preview_of, preview_whole, short};
use crate::text::plural;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchState {
    Branch {
        commits: usize,
    },
    Local {
        commits: usize,
    },
    /// Pushed, and the host did not say: it may have a pull request.
    NotKnown,
    Open {
        approved: bool,
        draft: bool,
    },
    TrunkAhead {
        ahead: usize,
    },
    Unpushed {
        ahead: usize,
    },
    NeedsUpdate,
    Unmergeable {
        onto: String,
    },
    Conflict,
    Outdated {
        onto: String,
        ahead: usize,
        draft: bool,
        /// How many commits `onto` has that it has not, where that is known.
        new: Option<usize>,
    },
    RemoteChanged,
    /// Origin has `by` commits on top of every one here.
    Behind {
        by: usize,
    },
    Diverged,
    /// What it sat on is neither here nor on origin. `onto` is where it can go.
    ParentGone {
        parent: String,
        onto: String,
    },
    Merged,
    Declined,
    Theirs {
        author: String,
        review_requested: bool,
        draft: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    NewPr,
    Submit,
    Push,
    Update,
    Sync,
    Merge,
    Resolve,
    Review,
    Retrack,
    PutOn,
    Delete,
    Pull,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::NewPr => "Create local PR",
            Action::Submit => "Push & create PR",
            Action::Push => "Push",
            Action::Update => "Restack",
            Action::Sync => "Preview rebase",
            Action::Merge => "Merge",
            Action::Resolve => "Resolve",
            Action::Review => "Review",
            Action::Retrack => "Re-track",
            Action::PutOn => "Put on another branch",
            Action::Delete => "Delete branch",
            Action::Pull => "Pull",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    NewPr { branch: String },
    Submit { branch: String, parent: String },
    Push { branch: String },
    PushTrunk { branch: String },
    Restack { branch: String },
    Sync { branch: String },
    Pull { branch: String },
    Retrack { branch: String, parent: String },
    PutOn { branch: String, onto: String },
    Delete { branch: String },
    OpenPr { pr: u64, merge: bool },
    Resolve { branch: String },
}

impl BranchState {
    pub fn chip(&self) -> Option<&'static str> {
        Some(match self {
            BranchState::Branch { .. } => return None,
            BranchState::Local { .. } => "local",
            BranchState::NotKnown => "not known",
            BranchState::Open { draft: true, .. } | BranchState::Theirs { draft: true, .. } => "draft",
            BranchState::Open { approved: true, .. } => "approved",
            BranchState::Open { .. } => "open",
            BranchState::TrunkAhead { .. } | BranchState::Unpushed { .. } => "unpushed",
            BranchState::NeedsUpdate => "restack",
            BranchState::Unmergeable { .. } => "conflict",
            BranchState::Conflict => "rebase",
            BranchState::Outdated { ahead: 1.., draft: true, .. } => "draft · unpushed",
            BranchState::Outdated { ahead: 1.., .. } => "unpushed",
            BranchState::Outdated { draft: true, .. } => "draft · outdated",
            BranchState::Outdated { .. } => "outdated",
            BranchState::RemoteChanged => "changed",
            BranchState::Behind { .. } => "behind",
            BranchState::Diverged => "diverged",
            BranchState::ParentGone { .. } => "parent gone",
            BranchState::Merged => "merged",
            BranchState::Declined => "declined",
            BranchState::Theirs { review_requested: true, .. } => "review",
            BranchState::Theirs { .. } => "open",
        })
    }

    pub fn pill(&self) -> String {
        match self {
            BranchState::Branch { commits } => format!("{commits} commit{}", plural(*commits)),
            BranchState::Local { commits } => format!("local · {commits} commit{}", plural(*commits)),
            BranchState::NotKnown => "not known · the host did not say".into(),
            BranchState::Open { draft: true, .. } => "draft".into(),
            BranchState::Open { approved: true, .. } => "approved".into(),
            BranchState::Open { approved: false, .. } => "open · waiting for review".into(),
            BranchState::TrunkAhead { ahead } | BranchState::Unpushed { ahead } => not_pushed(*ahead),
            BranchState::NeedsUpdate => "needs restack".into(),
            BranchState::Unmergeable { onto } => format!("conflicts with {onto}"),
            BranchState::Conflict => Unfinished::Rebase.short(),
            BranchState::Outdated { onto, ahead, draft, new } => {
                let (draft, has) = (if *draft { "draft · " } else { "" }, has_new(onto, *new));
                match ahead {
                    0 => format!("{draft}{has}"),
                    n => format!("{draft}{} · {has}", not_pushed(*n)),
                }
            }
            BranchState::RemoteChanged => "changed on origin".into(),
            BranchState::Behind { by } => format!("{by} commit{} behind origin", plural(*by)),
            BranchState::Diverged => "diverged".into(),
            BranchState::ParentGone { parent, .. } => format!("{parent} is gone"),
            BranchState::Merged => "merged".into(),
            BranchState::Declined => "declined".into(),
            BranchState::Theirs { draft: true, .. } => "draft".into(),
            BranchState::Theirs { review_requested: true, .. } => "review requested".into(),
            BranchState::Theirs { .. } => "open".into(),
        }
    }

    pub fn action(&self) -> Option<Action> {
        match self {
            BranchState::Branch { .. } => Some(Action::NewPr),
            BranchState::Local { .. } => Some(Action::Submit),
            BranchState::Open { draft: true, .. } | BranchState::NotKnown => None,
            BranchState::Open { approved: true, .. } => Some(Action::Merge),
            BranchState::Open { approved: false, .. } | BranchState::Merged => None,
            BranchState::TrunkAhead { .. } | BranchState::Unpushed { .. } => Some(Action::Push),
            BranchState::NeedsUpdate | BranchState::Unmergeable { .. } => Some(Action::Update),
            BranchState::Conflict => Some(Action::Resolve),
            BranchState::Outdated { ahead: 1.., .. } => Some(Action::Push),
            BranchState::Outdated { .. } => Some(Action::Sync),
            BranchState::RemoteChanged | BranchState::Behind { .. } => Some(Action::Pull),
            BranchState::Diverged => Some(Action::Retrack),
            BranchState::ParentGone { .. } => Some(Action::PutOn),
            BranchState::Declined => Some(Action::Delete),
            BranchState::Theirs { .. } => Some(Action::Review),
        }
    }

    pub fn action_label(&self) -> Option<String> {
        match self {
            BranchState::ParentGone { onto, .. } => Some(format!("Put on {onto}")),
            _ => match self.unsent() {
                Some(ahead) => Some(format!("Push {ahead} commit{}", plural(ahead))),
                None => self.action().map(|action| action.label().to_string()),
            },
        }
    }

    /// How many commits of an open pull request wait for a push, whether or not its parent moved meanwhile.
    pub fn unsent(&self) -> Option<usize> {
        match self {
            BranchState::Unpushed { ahead } | BranchState::Outdated { ahead: ahead @ 1.., .. } => {
                Some(*ahead)
            }
            _ => None,
        }
    }

    pub fn mine(&self) -> bool {
        !matches!(self, BranchState::Theirs { .. } | BranchState::NotKnown)
    }
}

pub fn approved_of(members: &[BranchInfo]) -> (usize, usize) {
    let live = members.iter().filter_map(BranchInfo::approval);
    live.fold((0, 0), |(n, of), approved| (n + usize::from(approved), of + 1))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchInfo {
    pub branch: String,
    pub parent: Option<String>,
    pub title: String,
    pub subject: String,
    pub updated: String,
    pub pr: Option<PullRequest>,
    pub state: BranchState,
    pub destinations: Vec<String>,
    pub offer: bool,
    pub worktree: Option<PathBuf>,
    pub behind: bool,
    pub current: bool,
    pub stacked: bool,
    pub base: bool,
    pub facts: Facts,
    pub origin_only: Vec<crate::git::Commit>,
}

impl Stackable for BranchInfo {
    fn source(&self) -> &str {
        &self.branch
    }
    fn destination(&self) -> &str {
        self.parent.as_deref().unwrap_or_default()
    }
    fn updated_sort_key(&self) -> &str {
        &self.updated
    }
    fn is_base(&self) -> bool {
        self.base
    }
    fn is_linked(&self) -> bool {
        self.stacked
    }
}

impl BranchInfo {
    /// The host may have a pull request for it that nobody here knows of, whatever else its state says first.
    pub fn pr_not_known(&self) -> bool {
        self.pr.is_none() && self.facts.pr_not_known
    }

    /// The pull request its page shows. Of one that was declined too, for as long as the branch says so.
    pub fn page_pr(&self) -> Option<&PullRequest> {
        self.pr.as_ref().filter(|p| match p.state {
            PrState::Open | PrState::Merged => true,
            PrState::Declined | PrState::Superseded => self.state == BranchState::Declined,
            PrState::Unknown => false,
        })
    }

    pub fn changes_requested(&self) -> bool {
        !matches!(self.state, BranchState::Merged | BranchState::Declined)
            && self.pr.as_ref().is_some_and(|p| p.reviewers.iter().any(|r| r.changes_requested))
    }

    fn up_for_review(&self) -> bool {
        self.in_review() && self.pr.as_ref().is_some_and(|p| p.state == PrState::Open && !p.draft)
    }

    pub fn approved(&self) -> bool {
        self.up_for_review() && !self.changes_requested() && self.pr.as_ref().is_some_and(|p| p.approvals > 0)
    }

    pub fn approval(&self) -> Option<bool> {
        self.in_review().then(|| self.approved())
    }

    /// Still to land. A closed pull request is not, however its branch here stands.
    pub fn in_review(&self) -> bool {
        let closed =
            self.pr.as_ref().is_some_and(|p| matches!(p.state, PrState::Declined | PrState::Superseded));
        match self.state {
            BranchState::Conflict => true,
            BranchState::Merged | BranchState::Declined => false,
            _ => !closed,
        }
    }

    /// The state its words, sign and colour are of. A teammate's that is approved stands as mine does.
    pub fn stands_as(&self) -> std::borrow::Cow<'_, BranchState> {
        let theirs = matches!(self.state, BranchState::Theirs { review_requested: false, .. });
        if theirs && self.theirs_changed() {
            return std::borrow::Cow::Owned(BranchState::RemoteChanged);
        }
        match theirs && self.approved() {
            true => std::borrow::Cow::Owned(BranchState::Open { approved: true, draft: false }),
            false => std::borrow::Cow::Borrowed(&self.state),
        }
    }

    /// What origin has under its name now that mine merged, where a person has to say what becomes of what is here.
    pub fn another(&self) -> Option<&super::reused::Another> {
        self.facts.another.as_ref().filter(|_| self.state == BranchState::RemoteChanged)
    }

    /// A teammate's with commits here that they took off or rewrote on origin: it is pulled as one of mine is.
    pub fn theirs_changed(&self) -> bool {
        matches!(self.state, BranchState::Theirs { .. }) && self.facts.local && self.facts.remote_changed
    }

    /// What is on the page to do for its branch here. A review I was asked for comes first only in the list.
    pub fn stands_here(&self) -> &BranchState {
        if self.theirs_changed() { &BranchState::RemoteChanged } else { &self.state }
    }

    /// The branch it sits on, where that lost commits on origin which are under this one still. They are gone from
    /// here with a pull of that one and a restack.
    pub fn on_lost(&self) -> Option<&str> {
        self.parent.as_deref().filter(|_| self.facts.lost_under > 0 && self.in_review())
    }

    pub fn says(&self) -> String {
        let says = self.stands_as_says();
        let says = match self.theirs_changed() && *self.stands_as() != BranchState::RemoteChanged {
            true => format!("{says} · {}", BranchState::RemoteChanged.pill()),
            false => says,
        };
        let says = match self.on_lost() {
            Some(parent) => format!("{says} · {parent} {}", BranchState::RemoteChanged.pill()),
            None => says,
        };
        match &self.facts.parent_gone {
            // Said beside a state that comes first; what merged or was given up needs no parent.
            Some(gone) if self.in_review() && !matches!(self.state, BranchState::ParentGone { .. }) => {
                format!("{says} · {} is gone", gone.parent)
            }
            _ => says,
        }
    }

    /// The state's own words, with what only the row knows of a push: that it rewrites, and what its parent clashes with.
    fn state_says(&self, state: &BranchState) -> String {
        let said = state.pill();
        let Some(ahead) = state.unsent() else { return said };
        let said = match self.facts.rewrites {
            true => {
                let what = format!("{}, not pushed", rewritten_with(&self.facts.new));
                said.replacen(&not_pushed(ahead), &what, 1)
            }
            false => said,
        };
        match self.clashes_with() {
            Some(onto) => format!("{said} · conflicts with {onto}"),
            None => said,
        }
    }

    fn stands_as_says(&self) -> String {
        if let Some(another) = self.another() {
            return another.short();
        }
        match (&*self.stands_as(), self.changes_requested()) {
            (BranchState::TrunkAhead { ahead }, _) if self.facts.no_origin => {
                format!("{ahead} commit{}, no origin", plural(*ahead))
            }
            (state, false) => self.state_says(state),
            (BranchState::Open { draft: false, .. }, true) => "changes requested".into(),
            (state, true) => format!("{} · changes requested", self.state_says(state)),
        }
    }

    /// What it would conflict with if it merged now, also where a push comes first.
    pub fn clashes_with(&self) -> Option<&str> {
        match &self.state {
            BranchState::Unmergeable { onto } => Some(onto),
            BranchState::Unpushed { .. } if self.facts.outdated && self.facts.conflicts => {
                // How somebody else's lands is theirs to settle.
                Some(&self.pr.as_ref().filter(|p| p.author_is_me)?.destination_branch)
            }
            _ => None,
        }
    }

    /// What its parent did meanwhile, said after the commits that wait for a push.
    pub fn moved_on(&self) -> Option<String> {
        self.state.unsent()?;
        match &self.state {
            BranchState::Outdated { onto, new, .. } => Some(has_new(onto, *new)),
            _ => self.clashes_with().map(|onto| format!("conflicts with {onto}")),
        }
    }

    /// `says`, with a long name of where it goes cut as one line has room for it.
    pub fn says_short(&self) -> String {
        let says = self.says();
        match &self.pr {
            Some(pr) => says.replacen(&pr.destination_branch, &short(&pr.destination_branch), 1),
            None => says,
        }
    }

    /// `action_label` with no name cut, for who copies it.
    pub fn next_step(&self, how: SyncHow) -> Option<String> {
        if self.another().is_some() {
            return Some(format!("Rename {}, or pull theirs", self.branch));
        }
        if let Some(parent) = self.on_lost()
            && !matches!(self.action(), Some(Action::Pull | Action::Resolve))
        {
            return Some(super::said::pull_then_restack(parent, &self.branch));
        }
        match &self.state {
            BranchState::Outdated { onto, ahead: 0, .. } => Some(preview_whole(how, onto)),
            _ => self.action_label(how),
        }
    }

    /// `how` it is brought up to date with where it goes.
    pub fn action_label(&self, how: SyncHow) -> Option<String> {
        match &self.state {
            state
                if self.facts.rewrites
                    && let Some(ahead) = state.unsent() =>
            {
                Some(format!("Force push {ahead} commit{}", plural(ahead)))
            }
            _ if self.action() == Some(Action::Delete) => Some(Action::Delete.label().to_string()),
            _ if self.action().is_none() => None,
            BranchState::Outdated { onto, ahead: 0, .. } => Some(preview_of(how, onto)),
            _ if self.action() == Some(Action::Pull) => Some(Action::Pull.label().to_string()),
            state => state.action_label(),
        }
    }

    pub fn action(&self) -> Option<Action> {
        if self.facts.landed && self.state == BranchState::Merged {
            return Some(Action::Delete);
        }
        let rebases = |a: &Action| matches!(a, Action::Update | Action::Sync | Action::Pull | Action::PutOn);
        let pushes = |a: &Action| matches!(a, Action::Push | Action::Submit);
        let refused =
            |a: &Action| (self.facts.rebase_here && rebases(a)) || (self.facts.no_origin && pushes(a));
        // A review I was asked for comes before a pull of what is here.
        let theirs = self.theirs_changed() && *self.stands_as() == BranchState::RemoteChanged;
        let acts = if theirs { &BranchState::RemoteChanged } else { &self.state };
        acts.action().filter(|a| !refused(a))
    }

    /// What Pull does, in a sentence. None where there is nothing to pull.
    pub fn pull_says(&self) -> Option<String> {
        if !matches!(self.stands_here(), BranchState::RemoteChanged | BranchState::Behind { .. }) {
            return None;
        }
        let gets = match (&self.origin_only[..], self.facts.gone_there) {
            ([], 0) => "get what is new on origin".into(),
            (came, gone) => super::said::gets(came, gone),
        };
        let mine = match self.facts.unsent {
            0 => String::new(),
            n => format!(". You pick what becomes of my {n} commit{} never pushed", plural(n)),
        };
        Some(crate::text::capital(&gets) + &mine)
    }

    /// Whether Force push stands beside Pull: only where something here was never on origin.
    pub fn pushes_over(&self) -> bool {
        self.state == BranchState::RemoteChanged && self.facts.unsent > 0 && self.another().is_none()
    }

    pub fn can_delete(&self) -> bool {
        self.facts.local
            && !self.base
            && self.state.mine()
            && self.pr.as_ref().is_none_or(|p| p.state != PrState::Open)
            && (matches!(self.state, BranchState::Merged | BranchState::Declined | BranchState::Diverged)
                || self.facts.gone
                || self.facts.landed)
    }

    pub fn op(&self) -> Option<Op> {
        let branch = self.branch.clone();
        Some(match self.action()? {
            Action::NewPr => Op::NewPr { branch },
            Action::Submit => Op::Submit { branch, parent: self.parent.clone()? },
            Action::Push => match self.state {
                BranchState::TrunkAhead { .. } => Op::PushTrunk { branch },
                _ => Op::Push { branch },
            },
            Action::Update => Op::Restack { branch },
            Action::Sync => Op::Sync { branch },
            Action::Pull => Op::Pull { branch },
            Action::Retrack => match self.parent.clone() {
                Some(parent) => Op::Retrack { branch, parent },
                None => Op::NewPr { branch },
            },
            Action::PutOn => match &self.state {
                BranchState::ParentGone { onto, .. } => Op::PutOn { branch, onto: onto.clone() },
                _ => return None,
            },
            Action::Delete => Op::Delete { branch },
            Action::Merge => Op::OpenPr { pr: self.pr.as_ref()?.id, merge: true },
            Action::Review => Op::OpenPr { pr: self.pr.as_ref()?.id, merge: false },
            Action::Resolve => Op::Resolve { branch },
        })
    }
}

fn not_pushed(ahead: usize) -> String {
    format!("{ahead} commit{} not pushed", plural(ahead))
}

/// What stands on a branch that a push rewrites, `new` being what it brings besides.
pub fn rewritten_with(new: &[String]) -> String {
    match new.len() {
        0 => "rewritten".into(),
        n => format!("rewritten and {n} new commit{}", plural(n)),
    }
}

pub fn branch_states(
    git: &Git,
    forge: &dyn Forge,
    store: &Store,
    live: &[String],
) -> Result<Vec<BranchInfo>> {
    Ok(in_flight(git, forge, store, live, Page::first())?.rows)
}

pub fn in_flight(
    git: &Git,
    forge: &dyn Forge,
    store: &Store,
    live: &[String],
    page: Page,
) -> Result<InFlight> {
    in_flight_over(git, forge, store, live, page, &super::refs_over_trunk(git)?)
}

pub fn in_flight_over(
    git: &Git,
    forge: &dyn Forge,
    store: &Store,
    live: &[String],
    page: Page,
    refs: &Refs,
) -> Result<InFlight> {
    let trunk = git.trunk()?;
    let current = git.branch_here().unwrap_or_default();
    let no_origin = super::no_origin(git, refs);
    let there;
    let mut w = Walk {
        rebased: git.rebased_branches(),
        rebase_here: git.rebase_in_progress(),
        git,
        store,
        current: &current,
        trunk: &trunk,
        refs,
        held: Holdings::default(),
        reach: Reach::default(),
        history: None,
        worktrees: Default::default(),
        fetched: Default::default(),
        away: forge.is_away(),
        no_origin,
        unplaced: Vec::new(),
        near: Default::default(),
        inside: Default::default(),
        tips: Default::default(),
    };
    let mut out = Vec::new();

    let tracked: Vec<String> = store.topological().into_iter().filter(|b| w.refs.exists(b)).collect();
    let (own, unexamined) = own_branches(&w, &tracked, live, page)?;
    let tracked = if page.offset == 0 { tracked } else { Vec::new() };
    let asked: Vec<&str> = tracked.iter().chain(&own).map(String::as_str).collect();
    let gone = super::gone::names(store, &tracked, |b| b == trunk || w.refs.anywhere(b));
    let cost = crate::trace::current();
    let (open, closed) = std::thread::scope(|scope| {
        let ask = crate::forge::cache::as_here(|| forge.list_open_prs());
        let billed = cost.clone();
        let open = crate::work::spawn_scoped(scope, "state", move || {
            let _billed = billed.map(crate::trace::attach);
            ask()
        });
        let closed = super::prs_beside(git, forge, &asked, &gone);
        (
            open.join().unwrap_or_else(|_| Err(anyhow::anyhow!("reading the open pull requests panicked"))),
            closed,
        )
    });
    let (open, closed) = (open?, closed?);
    let store = match super::placed::is_news(forge, store, &open) {
        true => {
            let mut now = store.clone();
            super::placed::hear(git, forge, &mut now, &open);
            there = now;
            &there
        }
        false => store,
    };
    w.store = store;
    let own: Vec<String> = own.into_iter().filter(|b| !open.iter().any(|p| p.source_branch == *b)).collect();

    w.history = history_of(&w, &tracked, &open, &closed);
    w.unplaced = own.iter().filter(|b| !closed.contains_key(*b)).cloned().collect();
    let mut placed = Vec::new();
    for b in tracked {
        let t = store.get(&b).expect("listed");
        let pr = match open.iter().find(|p| p.is_of(&b)) {
            Some(p) => Some(p.clone()),
            None => closed.get(&b).cloned(),
        };
        let parent_ref = w.newest(&t.parent);
        let (gone, parent_tip) = match w.refs.id_of(&parent_ref) {
            Some(tip) => (None, tip.to_string()),
            // It is where it was cut, for all that is asked of what it sits on.
            None => (Some(w.parent_gone(forge, &b, t)), t.base.clone()),
        };
        placed.push((b, t, pr, parent_ref, parent_tip, gone));
    }
    let asked: Vec<(String, String, String)> = placed
        .iter()
        .filter(|(_, _, pr, ..)| pr.is_none())
        .filter_map(|(b, t, _, parent_ref, parent_tip, gone)| match gone {
            // Where it would go may have it already.
            Some(gone) => {
                (w.refs.id(b) != gone.base).then(|| (b.clone(), w.newest(&gone.onto), gone.base.clone()))
            }
            None => (*parent_tip != t.base).then(|| (b.clone(), parent_ref.clone(), t.base.clone())),
        })
        .collect();
    let mut landed = std::collections::HashMap::new();
    for ((b, ..), answer) in asked.iter().zip(git.merged_among_over(&asked, w.history.as_ref())) {
        landed.insert(b.clone(), answer.unwrap_or_else(|e| super::unread(b, &e)));
    }
    for (b, t, pr, parent_ref, parent_tip, gone) in placed {
        let parent_moved = parent_tip != t.base
            && (!w.is_ancestor(&parent_tip, &w.refs.id(&b))
                || w.is_ancestor(&parent_tip, &t.base) && has_old(git, store, t, &parent_tip));
        let base_gone = parent_moved && !w.is_ancestor(&t.base, &w.refs.id(&parent_ref));
        let tip = w.refs.head(&b).map(|t| t.sha.clone()).unwrap_or_default();
        let open_of_mine = pr.as_ref().is_some_and(|p| p.state == PrState::Open && p.author_is_me);
        let remote_changed = match (&t.upstream, w.refs.origin_tip(&b)) {
            (Some(_), Some(remote)) => {
                *remote != tip && !w.is_ancestor(remote, &w.refs.id(&b)) && w.has_news(&b, remote)
            }
            (None, Some(remote)) => w.foreign_on_origin(&b, remote),
            _ => false,
        };
        let remote_changed = remote_changed || w.refs.origin_tip(&b).is_some_and(|at| w.has_gone(&b, at));
        // Where somebody else's goes is theirs to say.
        let theirs = pr.as_ref().is_some_and(|p| p.state == PrState::Open && !p.author_is_me);
        let gone = gone.filter(|_| !theirs);
        let conflicts = parent_moved && open_of_mine && w.conflicts(&b, Some(&parent_tip));
        let question = pr.as_ref().and_then(|p| super::placed::asks_now(git, store, &b, p));
        let facts = Facts {
            question,
            needs_update: parent_moved && (store.is_tracked(&t.parent) || base_gone),
            behind: parent_moved,
            outdated: parent_moved && !store.is_tracked(&t.parent) && !base_gone,
            base_new: parent_moved.then(|| w.known_new(&w.refs.id(&b), &parent_tip)).flatten(),
            conflicts,
            // One that holds its parent's tip was put there by hand, and the next sync writes that down (`heal`).
            diverged: (parent_moved || parent_tip == t.base) && !w.is_ancestor(&t.base, &w.refs.id(&b)),
            remote_changed,
            merged_by_git: landed.get(&b).copied().unwrap_or(false),
            parent_gone: gone,
            ..Facts::default()
        };
        let mut info = describe(&w, &b, Some(&t.parent), pr, facts);
        info.stacked = store.is_tracked(&t.parent) && info.facts.parent_gone.is_none();
        out.push(info);
    }
    for pr in open.iter().filter(|_| page.offset == 0) {
        let b = &pr.source_branch;
        // Also a stranger's: rows are told apart by their branch, so it cannot have one of its own.
        if store.is_tracked(b) && w.refs.exists(b) {
            continue;
        }
        if w.refs.exists(b) && !pr.is_strangers() {
            let dest = w.newest(&pr.destination_branch);
            let behind = !w.is_ancestor(&w.refs.id(&dest), &w.refs.id(b));
            let conflicts = behind && pr.author_is_me && w.conflicts(b, w.refs.id_of(&dest));
            let changed = |remote: &String| w.foreign_on_origin(b, remote) || w.has_gone(b, remote);
            let remote_changed = w.refs.origin_tip(b).is_some_and(changed);
            let base_new = behind.then(|| w.known_new(&w.refs.id(b), &w.refs.id(&dest))).flatten();
            let facts =
                Facts { behind, outdated: behind, base_new, conflicts, remote_changed, ..Facts::default() };
            out.push(describe(&w, b, Some(&pr.destination_branch), Some(pr.clone()), facts));
        } else {
            out.push(of_pull_request(pr, &current));
        }
    }
    // A squash merge leaves no ancestry: git reads a branch whose pull request landed as new work.
    let mut merged = 0;
    for branch in own {
        let done = closed
            .get(&branch)
            .filter(|p| matches!(p.state, PrState::Merged | PrState::Declined | PrState::Superseded));
        let landed = done.is_some_and(|p| p.state == PrState::Merged);
        if landed && !live.contains(&branch) && w.worktree_of(&branch).is_none() {
            merged += 1;
            continue;
        }
        let parent = done.map(|p| p.destination_branch.clone());
        out.push(describe(&w, &branch, parent.as_deref(), done.cloned(), Facts::default()));
    }
    if merged > 0 {
        tracing::info!(target: "murdock::ui", "{merged} branches whose pull request was merged are not shown");
    }
    mark_bases(&w, &mut out);
    offer_none_merged(&w, forge, &open, &mut out);
    Ok(InFlight { rows: out, unexamined })
}

/// Nothing new is offered to go onto a branch whose pull request merged. One that others still go into, as a release
/// branch, takes more.
fn offer_none_merged(w: &Walk<'_>, forge: &dyn Forge, open: &[PullRequest], out: &mut [BranchInfo]) {
    let takes = |b: &str| {
        b == w.trunk
            || w.store.opens_onto.as_deref() == Some(b)
            || open.iter().any(|p| p.destination_branch == b || p.source_branch == b)
    };
    let offered: std::collections::BTreeSet<String> =
        out.iter().flat_map(|i| &i.destinations).filter(|b| !takes(b)).cloned().collect();
    if offered.is_empty() {
        return;
    }
    let Ok(prs) = forge.prs_for_branches(&offered.iter().map(String::as_str).collect::<Vec<_>>()) else {
        return;
    };
    let merged = |b: &String| {
        prs.get(b).is_some_and(|p| p.state == PrState::Merged && super::covers(w.git, p, &w.newest(b)))
    };
    for info in out.iter_mut().filter(|i| i.destinations.iter().any(|b| !merged(b))) {
        info.destinations.retain(|b| !merged(b));
    }
}

pub const MAX_STACK_RUN: usize = 20;

fn mark_bases(w: &Walk<'_>, out: &mut [BranchInfo]) {
    let mut landed_on: std::collections::BTreeSet<String> =
        out.iter().filter_map(|i| i.parent.clone()).filter(|p| out.iter().any(|i| i.branch == *p)).collect();
    // How long it is only guesses, and who put it there by hand knows.
    out.iter().filter(|i| i.stacked).filter_map(|i| i.parent.as_ref()).for_each(|parent| {
        if w.store.is_by_hand(parent) {
            landed_on.remove(parent);
        }
    });
    // Its own are among those over trunk, but where trunk holds it: that is 0, and it may still have many.
    let few = |b: &String| w.refs.ahead.get(b).is_some_and(|ahead| (1..=MAX_STACK_RUN).contains(ahead));
    let asked: Vec<String> = landed_on.into_iter().filter(|b| !few(b)).collect();
    // One that is not here would have the rest asked for one by one.
    let here: Vec<String> = asked.iter().filter(|b| w.refs.exists(b)).cloned().collect();
    w.held.ask_all(w.git, &here);
    for info in out.iter_mut().filter(|i| asked.contains(&i.branch)) {
        info.base = w.held.of(w.git, &info.branch).is_ok_and(runs_long);
    }
}

fn runs_long(holds: crate::git::Holds) -> bool {
    holds.own > MAX_STACK_RUN
}

/// Whether what the store has stacked on `branch` starts a stack of its own, as its row says (`mark_bases`).
pub(super) fn ends_by_length(git: &Git, store: &Store, branch: &str) -> bool {
    store.is_tracked(branch) && !store.is_by_hand(branch) && git.holds(branch).is_ok_and(runs_long)
}

pub const OFFER_WINDOW: std::time::Duration = std::time::Duration::from_secs(3 * 24 * 60 * 60);

fn fresh(committed: i64) -> bool {
    crate::now() as i64 - committed < OFFER_WINDOW.as_secs() as i64
}

pub const DRAFT_WINDOW: std::time::Duration = std::time::Duration::from_secs(30 * 24 * 60 * 60);

fn own_branches(w: &Walk<'_>, known: &[String], live: &[String], page: Page) -> Result<(Vec<String>, usize)> {
    let (git, trunk, held) = (w.git, w.trunk, &w.held);
    let now = crate::now() as i64;
    let mut tips: Vec<&crate::git::BranchTip> = w.refs.heads.values().collect();
    tips.sort_by(|a, b| (b.committed, &a.branch).cmp(&(a.committed, &b.branch)));
    let ahead = &w.refs.ahead;
    let (mut skipped, mut level) = (0, 0);
    let (mut checked_out, mut candidates) = (Vec::new(), Vec::new());
    for t in tips {
        if t.branch == trunk || known.contains(&t.branch) {
            continue;
        }
        if live.contains(&t.branch) {
            checked_out.push(t.branch.clone());
        } else if now - t.committed >= DRAFT_WINDOW.as_secs() as i64 {
            skipped += 1;
        } else if ahead.get(&t.branch) == Some(&0) {
            level += 1;
        } else {
            candidates.push(t.branch.clone());
        }
    }
    let (asked, unexamined) = page.of(&candidates);
    let mut out: Vec<String> = if page.offset == 0 { checked_out } else { Vec::new() };
    held.ask_all(git, &asked.iter().chain(&out).cloned().collect::<Vec<_>>());
    let mut landed = 0;
    for b in asked {
        // One that cannot be read has its row: nobody can say that there is nothing on it.
        match held.of(git, b) {
            Ok(holds) if holds.landed || holds.own == 0 => landed += 1,
            Ok(_) => out.push(b.clone()),
            Err(e) => {
                super::unread(b, &e);
                out.push(b.clone())
            }
        }
    }
    if skipped > 0 {
        tracing::info!(target: "murdock::ui", "{skipped} branches older than 30 days not shown");
    }
    if landed + level > 0 {
        tracing::info!(target: "murdock::ui", "{} branches hold no commits of their own and are not shown", landed + level);
    }
    if unexamined > 0 {
        tracing::info!(target: "murdock::ui", "{unexamined} older branches not looked at (past {} of them)", page.offset + page.limit);
    }
    Ok((out, unexamined))
}

pub const IN_FLIGHT_ASKED: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    pub offset: usize,
    pub limit: usize,
}

impl Page {
    pub const fn first() -> Self {
        Page { offset: 0, limit: IN_FLIGHT_ASKED }
    }

    pub const fn next(self) -> Self {
        Page { offset: self.offset + self.limit, limit: self.limit }
    }

    pub fn of<T>(self, all: &[T]) -> (&[T], usize) {
        let from = self.offset.min(all.len());
        let to = from.saturating_add(self.limit).min(all.len());
        (&all[from..to], all.len() - to)
    }
}

#[derive(Debug, Clone, Default)]
pub struct InFlight {
    pub rows: Vec<BranchInfo>,
    pub unexamined: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub needs_update: bool,
    pub behind: bool,
    pub outdated: bool,
    /// How many commits where it goes has that it has not. `None` is not known.
    pub base_new: Option<usize>,
    /// A rebase of it is unfinished, here or in another checkout.
    pub in_conflict: bool,
    /// One is unfinished in this checkout, whichever branch it is of: nothing here rebases another meanwhile.
    pub rebase_here: bool,
    pub diverged: bool,
    /// What it sat on, where that is neither here nor on origin.
    pub parent_gone: Option<super::ParentGone>,
    /// Its pull request goes elsewhere on the host, and only a person knows which is right.
    pub question: Option<super::placed::Question>,
    pub remote_changed: bool,
    /// What origin has of it is another branch of that name.
    pub another: Option<super::reused::Another>,
    pub conflicts: bool,
    pub merged_by_git: bool,
    /// It merged, and a person kept it then.
    pub kept: bool,
    /// How many commits origin has on top of every one here.
    pub behind_origin: usize,
    pub unpushed: bool,
    pub rewrites: bool,
    /// Where origin changed: how many here were never sent, and how many were there and are gone.
    pub unsent: usize,
    pub gone_there: usize,
    /// How many of its parent's are under it that were on origin and are there no more.
    pub lost_under: usize,
    /// What a push that rewrites brings besides, by title.
    pub new: Vec<String>,
    pub on_origin: bool,
    pub fast_forward_pr: bool,
    pub ahead: usize,
    pub commits: usize,
    pub placed: bool,
    pub tracked: bool,
    /// What it is on is not on origin, so nothing opens onto it before it is pushed too.
    pub parent_only_here: bool,
    pub local: bool,
    pub landed: bool,
    pub gone: bool,
    pub dismissed: bool,
    /// The commit the branch was at here when it was read, if it is here.
    pub head: Option<String>,
    /// Read from the host alone, with no checkout here: an open pull request is one to read, not push.
    pub host_only: bool,
    /// The repository has none, so nothing of it can be pushed.
    pub no_origin: bool,
    /// It was pushed and the host did not say, so whether it has a pull request is not known.
    pub pr_not_known: bool,
}

/// `info` after its pull request changed (`forge::PrStore::show`, a press laid on): its title and
/// state say what the pull request says now, by the rule every row is read with (`state_of`).
pub fn restate(info: &mut BranchInfo) {
    let Some(pr) = info.pr.as_ref() else { return };
    info.title.clone_from(&pr.title);
    if !matches!(info.state, BranchState::TrunkAhead { .. }) {
        info.state = state_of(&info.facts, Some(pr));
    }
}

pub fn pushed(info: &mut BranchInfo, pr: &PullRequest) {
    info.parent = Some(pr.destination_branch.clone());
    info.title = pr.title.clone();
    info.updated = pr.updated_on.clone();
    info.pr = Some(pr.clone());
    info.facts.placed = true;
    uploaded(info);
}

pub fn uploaded(info: &mut BranchInfo) {
    info.facts.on_origin = true;
    info.facts.gone = false;
    info.facts.unpushed = false;
    info.facts.rewrites = false;
    info.facts.new.clear();
    info.facts.ahead = 0;
    info.facts.remote_changed = false;
    info.facts.behind_origin = 0;
    info.state = state_of(&info.facts, info.pr.as_ref());
}

pub fn state_of(facts: &Facts, pr: Option<&PullRequest>) -> BranchState {
    let open = pr.filter(|p| p.state == PrState::Open);
    if facts.in_conflict {
        BranchState::Conflict
    } else if pr.is_some_and(|p| p.state == PrState::Merged)
        || facts.merged_by_git
        || (facts.landed && open.is_none())
    {
        BranchState::Merged
    } else if let Some(p) = open.filter(|p| {
        p.author_is_me
            && facts.unpushed
            && facts.ahead > 0
            && facts.outdated
            && !facts.conflicts
            && !facts.diverged
            && !facts.remote_changed
            && facts.parent_gone.is_none()
    }) {
        let (onto, ahead) = (p.destination_branch.clone(), facts.ahead);
        BranchState::Outdated { onto, ahead, draft: p.draft, new: facts.base_new }
    } else if open.is_some_and(|p| {
        // A conflict with where it goes stops no push of what was rewritten here.
        facts.fast_forward_pr || p.author_is_me && facts.rewrites && facts.outdated && facts.conflicts
    }) && facts.unpushed
        && facts.ahead > 0
        && !facts.diverged
        && !facts.remote_changed
        // A push would go to what is gone.
        && facts.parent_gone.is_none()
    {
        BranchState::Unpushed { ahead: facts.ahead }
    } else if let Some(p) = open.filter(|p| !p.author_is_me || facts.host_only) {
        let author = if p.author_is_me { "your".to_string() } else { p.author.clone() };
        BranchState::Theirs { author, review_requested: p.waits_on_my_review(), draft: p.draft }
    } else if facts.diverged && facts.parent_gone.is_none() {
        BranchState::Diverged
    } else if pr.is_some_and(|p| matches!(p.state, PrState::Declined | PrState::Superseded)) {
        BranchState::Declined
    } else if facts.behind_origin > 0 {
        BranchState::Behind { by: facts.behind_origin }
    } else if facts.remote_changed {
        BranchState::RemoteChanged
    } else if let Some(gone) = &facts.parent_gone {
        BranchState::ParentGone { parent: gone.parent.clone(), onto: gone.onto.clone() }
    } else if open.is_some_and(|p| facts.gone && (!facts.placed || facts.commits > 0) && !p.from_fork) {
        // Somebody deleted it on origin: nothing but a push or a decline goes on from there.
        BranchState::Unpushed { ahead: facts.commits }
    } else if facts.needs_update {
        BranchState::NeedsUpdate
    } else if let Some(p) = open.filter(|_| facts.conflicts) {
        BranchState::Unmergeable { onto: p.destination_branch.clone() }
    } else if let Some(p) = open {
        let approved = p.approvals > 0;
        if facts.unpushed {
            BranchState::Unpushed { ahead: facts.ahead }
        } else if facts.outdated && (p.draft || !approved) {
            let onto = p.destination_branch.clone();
            BranchState::Outdated { onto, ahead: 0, draft: p.draft, new: facts.base_new }
        } else {
            BranchState::Open { approved, draft: p.draft }
        }
    } else if facts.pr_not_known && pr.is_none() {
        BranchState::NotKnown
    } else if facts.placed {
        BranchState::Local { commits: facts.commits }
    } else {
        BranchState::Branch { commits: facts.commits }
    }
}

fn counted(
    w: &Walk<'_>,
    branch: &str,
    parent: Option<&str>,
    pr: Option<&PullRequest>,
    facts: Facts,
) -> Facts {
    let git = w.git;
    let tip = w.refs.head(branch).map(|t| t.sha.as_str());
    let (unpushed, ahead) = match w.refs.origin_tip(branch) {
        Some(remote) if facts.behind_origin == 0 && tip.is_some_and(|tip| tip != remote) => {
            (true, w.count(remote, branch))
        }
        _ => (false, 0),
    };
    let gone = facts.parent_gone.as_ref();
    let commits = match parent {
        Some(_) if let Some(gone) = gone => w.count(&gone.base, branch),
        Some(p) => w.count(&w.newest(p), branch),
        None => w.held.of(git, branch).map(|h| h.own).unwrap_or(0),
    };
    let fast_forward_pr = unpushed
        && ahead > 0
        && pr.is_some_and(|pr| {
            pr.state == PrState::Open
                && w.refs.origin_tip(branch).is_some_and(|remote| {
                    (pr.source_commit.as_deref().is_some_and(|head| crate::git::same_commit(head, remote))
                        || (pr.source_commit.is_none() && pr.author_is_me))
                        && w.is_ancestor(remote, &w.refs.id(branch))
                })
        });
    let on_origin = w.refs.origin_tip(branch).is_some();
    let landed = commits == 0 && tip.is_some_and(|tip| w.is_ancestor(tip, &w.refs.id(&w.newest(w.trunk))));
    let rewrites = unpushed
        && !fast_forward_pr
        && w.refs.origin_tip(branch).is_some_and(|remote| !w.is_ancestor(remote, &w.refs.id(branch)));
    let new = |remote: &String| {
        let under = parent.filter(|_| gone.is_none()).map(|p| w.newest(p));
        let base = w.store.get(branch).map(|t| &*t.base);
        let under: Vec<&str> = base.into_iter().chain(under.as_deref()).collect();
        git.commits_added(remote, branch, &under).unwrap_or_default()
    };
    let new = w.refs.origin_tip(branch).filter(|_| rewrites).map(new).unwrap_or_default();
    Facts {
        unpushed,
        rewrites,
        new,
        on_origin,
        fast_forward_pr,
        ahead,
        commits,
        placed: parent.is_some(),
        landed,
        ..facts
    }
}

struct Walk<'a> {
    git: &'a Git,
    store: &'a Store,
    current: &'a str,
    trunk: &'a str,
    refs: &'a Refs,
    held: Holdings,
    reach: Reach,
    history: Option<crate::git::History>,
    rebased: Vec<String>,
    rebase_here: bool,
    /// The host did not answer, or is not asked.
    away: bool,
    no_origin: bool,
    unplaced: Vec<String>,
    near: std::cell::OnceCell<std::collections::HashMap<String, Vec<String>>>,
    /// Which branches here each of `unplaced` has all of.
    inside: std::cell::OnceCell<std::collections::HashMap<String, Vec<String>>>,
    /// Of the places the rows may go, and of what they hold.
    tips: std::cell::OnceCell<std::rc::Rc<super::Tips<'a>>>,
    worktrees: std::cell::OnceCell<std::collections::HashMap<String, std::path::PathBuf>>,
    /// What a fetch brings here, by pattern.
    fetched: std::cell::OnceCell<Vec<String>>,
}

impl Walk<'_> {
    fn is_fetched(&self, branch: &str) -> bool {
        let is_in = |p: &str| match p.split_once('*') {
            Some((from, to)) => branch.starts_with(from) && branch.ends_with(to),
            None => p == branch,
        };
        let all = self.fetched.get_or_init(|| self.git.fetches("origin"));
        let not = all.iter().filter_map(|p| p.strip_prefix('^')).any(is_in);
        !not && all.iter().any(|p| is_in(p))
    }

    fn is_ancestor(&self, ancestor: &str, descendant: &str) -> bool {
        match self.history.as_ref().and_then(|h| h.is_ancestor(ancestor, descendant)) {
            Some(known) => known,
            None => self.git.is_ancestor(ancestor, descendant),
        }
    }

    fn count(&self, base: &str, head: &str) -> usize {
        let (base_id, head_id) = (self.refs.id(base), self.refs.id(head));
        match self.history.as_ref().and_then(|h| h.count(&base_id, &head_id)) {
            Some(n) => n,
            None => self.git.subjects(base, head).map(|s| s.len()).unwrap_or(0),
        }
    }

    /// How many commits `onto` has that `tip` has not, by what is in memory already: git is not asked for a number.
    fn known_new(&self, tip: &str, onto: &str) -> Option<usize> {
        self.history.as_ref()?.count(tip, onto).filter(|n| *n > 0)
    }

    fn newest(&self, branch: &str) -> String {
        let (local, origin) =
            (self.refs.heads.get(branch).map(|t| t.sha.as_str()), self.refs.origin_tip(branch));
        match (local, origin) {
            (Some(l), Some(o)) if l != o && self.is_ancestor(l, o) => crate::git::on_origin(branch),
            (None, Some(_)) => crate::git::on_origin(branch),
            _ => branch.to_string(),
        }
    }

    fn holding(&self, branch: &str) -> Option<Vec<String>> {
        let near = self.near.get_or_init(|| {
            let owned: Vec<(&str, usize)> = self
                .unplaced
                .iter()
                .filter_map(|b| Some((b.as_str(), self.held.of(self.git, b).ok()?.own)))
                .filter(|(_, own)| *own > 0)
                .collect();
            let forks = self.git.fork_points(&owned);
            let cut: Vec<(&str, String)> =
                owned.iter().zip(forks).filter_map(|((b, _), fork)| Some((*b, fork?))).collect();
            if cut.is_empty() {
                return Default::default();
            }
            let shas: Vec<&str> = cut.iter().map(|(_, fork)| fork.as_str()).collect();
            match self.git.containing_each(&shas) {
                Ok(held) => cut.iter().map(|(b, _)| b.to_string()).zip(held).collect(),
                Err(_) => Default::default(),
            }
        });
        near.get(branch).cloned()
    }

    fn moves<'a>(&'a self, branch: &'a str) -> super::Moves<'a> {
        let inside = self.inside.get_or_init(|| {
            let asked: Vec<(&String, &str)> =
                self.unplaced.iter().filter_map(|b| Some((b, self.refs.head(b)?.sha.as_str()))).collect();
            if self.store.branches.is_empty() || asked.is_empty() {
                return Default::default();
            }
            let inside = self.git.inside_each(&asked.iter().map(|(_, sha)| *sha).collect::<Vec<_>>());
            asked.iter().map(|(b, _)| b.to_string()).zip(inside.unwrap_or_default()).collect()
        });
        let tips = self.tips.get_or_init(|| {
            let near = self.near.get().into_iter().flat_map(|near| near.values());
            let places = near.flat_map(|places| places.iter().take(PLACES_READ)).map(String::as_str);
            let held: std::collections::HashSet<&str> =
                inside.values().flatten().map(String::as_str).collect();
            // Where git did not say what is inside, it is all of the tracked in all of the others.
            let others = self.unplaced.iter().filter(|_| inside.is_empty()).map(String::as_str);
            let held = self.store.branches.keys().filter(|b| inside.is_empty() || held.contains(&***b));
            let leads = [Some(self.trunk), self.store.opens_onto.as_deref()].into_iter().flatten();
            let about = places.chain(held.map(String::as_str)).chain(others).chain(leads);
            super::Tips::read(self.git, std::borrow::Cow::Borrowed(self.refs), about).into()
        });
        let held = match inside.get(branch) {
            Some(inside) => super::held_by(self.store, branch, |b| inside.iter().any(|i| i == b)),
            None => tips.held(self.store, branch),
        };
        super::Moves { git: self.git, store: self.store, branch, held, tips: tips.clone(), open: None }
    }

    fn conflicts(&self, branch: &str, onto: Option<&str>) -> bool {
        let tip = self.refs.head(branch);
        tip.zip(onto).is_some_and(|(tip, onto)| self.git.would_conflict_at(onto, &tip.sha).unwrap_or(false))
    }

    fn foreign_on_origin(&self, branch: &str, remote: &str) -> bool {
        self.refs.head(branch).is_none_or(|t| t.sha != remote)
            && !self.is_ancestor(remote, &self.refs.id(branch))
            && !self.git.is_ancestor(branch, remote)
            && self.has_news(branch, remote)
            && !self.git.same_commits(branch, remote).unwrap_or(false)
    }

    /// Whether somebody else has something in what origin has of `branch`. What cannot be read counts as that.
    fn has_news(&self, branch: &str, remote: &str) -> bool {
        !news(self.git, self.store, branch, &self.refs.id(branch), remote).is_ok_and(|n| n.is_empty())
    }

    /// Whether something here was on origin and is gone there: a pull takes it off here too.
    fn has_gone(&self, branch: &str, remote: &str) -> bool {
        let here = self.refs.id(branch);
        // Most often what is not there was never sent, and no old version of it counts from before my last push.
        let was_past = || {
            let all = self.git.stood_there(branch);
            let since = all.iter().rposition(|s| s.pushed).unwrap_or(0);
            let noted = self.store.get(branch).map(|t| t.once_there()).unwrap_or_default();
            all[since..].iter().map(|s| &*s.at).chain(noted).any(|at| !self.is_ancestor(at, remote))
        };
        here != remote
            && self.refs.head(branch).is_some()
            && !self.is_ancestor(&here, remote)
            && was_past()
            && own(self.git, self.store, branch, &here, remote)
                // One that a person has just picked to keep is asked about by the push.
                .is_ok_and(|own| !own.gone.is_empty() || !own.reworded.is_empty() && !own.unknown)
    }

    /// How many commits under `branch` its parent lost on origin, by what is here.
    fn lost_under(&self, branch: &str, parent: &str) -> usize {
        let Some(there) = self.refs.origin_tip(parent).filter(|_| parent != self.trunk) else { return 0 };
        if !self.has_gone(parent, there) {
            return 0;
        }
        lost_under(self.git, self.store, (branch, parent), Some(there)).map_or(0, |lost| lost.len())
    }

    /// How many commits origin has on top of every one here.
    fn behind_origin(&self, branch: &str) -> usize {
        let tips = self.refs.head(branch).map(|t| t.sha.as_str()).zip(self.refs.origin_tip(branch));
        match tips {
            Some((here, there)) if here != there && self.is_ancestor(here, there) => {
                self.count(branch, there)
            }
            _ => 0,
        }
    }

    /// What a row says of a parent that is gone, also where it cannot be read where the branch goes.
    fn parent_gone(&self, forge: &dyn Forge, branch: &str, t: &super::Tracked) -> super::ParentGone {
        match super::parent_gone(self.git, Some(forge), self.store, branch) {
            Ok(Some(gone)) => gone,
            read => {
                if let Err(e) = read {
                    tracing::warn!(target: "murdock::stack", "where {branch} can go could not be read: {e:#}");
                }
                let (parent, base) = (t.parent.clone(), t.base.clone());
                super::ParentGone { parent, base, onto: self.trunk.to_string(), landed: false }
            }
        }
    }

    fn worktree_of(&self, branch: &str) -> Option<std::path::PathBuf> {
        self.worktrees.get_or_init(|| self.git.linked_worktrees().unwrap_or_default()).get(branch).cloned()
    }
}

/// More than are offered, as some of the nearest may be refused.
const PLACES_READ: usize = 2 * super::DESTINATIONS_OFFERED;

fn history_of(
    w: &Walk<'_>,
    tracked: &[String],
    open: &[PullRequest],
    closed: &std::collections::HashMap<String, PullRequest>,
) -> Option<crate::git::History> {
    let mut ids: Vec<&str> = Vec::new();
    let mut both = |name: &str| {
        let local = w.refs.heads.get(name).map(|t| t.sha.as_str());
        let origin = w.refs.origin.get(name).map(String::as_str);
        ids.extend(local.into_iter().chain(origin));
    };
    both(w.trunk);
    for b in tracked {
        both(b);
    }
    for pr in open.iter().chain(closed.values()).filter(|pr| w.refs.exists(&pr.source_branch)) {
        both(&pr.source_branch);
        both(&pr.destination_branch);
    }
    for t in tracked.iter().filter_map(|b| w.store.get(b)) {
        both(&t.parent);
    }
    ids.extend(tracked.iter().filter_map(|b| w.store.get(b)).map(|t| t.base.as_str()));
    w.git.history(&ids)
}

pub fn of_pull_request(pr: &PullRequest, current: &str) -> BranchInfo {
    let state = match pr.state {
        PrState::Merged => BranchState::Merged,
        PrState::Declined | PrState::Superseded => BranchState::Declined,
        _ if pr.author_is_me => BranchState::Open { approved: pr.approvals > 0, draft: pr.draft },
        _ => BranchState::Theirs {
            author: pr.author.clone(),
            review_requested: pr.waits_on_my_review(),
            draft: pr.draft,
        },
    };
    BranchInfo {
        branch: pr.source_branch.clone(),
        parent: Some(pr.destination_branch.clone()),
        title: pr.title.clone(),
        subject: String::new(),
        updated: pr.updated_on.clone(),
        state,
        pr: Some(pr.clone()),
        destinations: Vec::new(),
        offer: false,
        worktree: None,
        behind: false,
        current: pr.is_of(current),
        stacked: false,
        base: false,
        facts: Facts::default(),
        origin_only: Vec::new(),
    }
}

fn describe(
    w: &Walk<'_>,
    branch: &str,
    parent: Option<&str>,
    pr: Option<PullRequest>,
    facts: Facts,
) -> BranchInfo {
    let (git, store, current, held) = (w.git, w.store, w.current, &w.held);
    let refs = &w.refs;
    let behind = facts.behind;
    let pushed_once = store.get(branch).is_some_and(|t| t.upstream.is_some());
    let facts = Facts {
        tracked: store.is_tracked(branch),
        kept: match &pr {
            Some(p) => p.state == PrState::Merged && store.keeps(branch, Some(p.id)),
            None => store.keeps(branch, None),
        },
        parent_only_here: parent.is_some_and(|p| refs.exists(p) && refs.origin_tip(p).is_none()),
        local: refs.exists(branch),
        gone: (refs.head(branch).is_some_and(|t| t.gone)
            || (pushed_once && refs.origin_tip(branch).is_none()))
            && w.is_fetched(branch),
        head: refs.head(branch).map(|t| t.sha.clone()),
        behind_origin: w.behind_origin(branch),
        in_conflict: w.rebased.iter().any(|b| b == branch),
        // One in a checkout of its own moves there.
        rebase_here: w.rebase_here && w.worktree_of(branch).is_none_or(|at| at == git.root()),
        no_origin: w.no_origin,
        pr_not_known: w.away && pr.is_none() && (pushed_once || refs.origin_tip(branch).is_some()),
        ..facts
    };
    let uncounted = state_of(&facts, pr.as_ref());
    let moved_here = pr.as_ref().is_some_and(|p| p.state == PrState::Open)
        && refs.head(branch).zip(refs.origin_tip(branch)).is_some_and(|(local, remote)| local.sha != *remote);
    let count = moved_here
        || matches!(
            uncounted,
            BranchState::Open { .. }
                | BranchState::Unpushed { .. }
                | BranchState::Outdated { .. }
                | BranchState::Local { .. }
                | BranchState::ParentGone { .. }
                | BranchState::NotKnown
                | BranchState::Branch { .. }
        );
    let facts = if count { counted(w, branch, parent, pr.as_ref(), facts) } else { facts };
    let state = state_of(&facts, pr.as_ref());
    let (title, updated) = match &pr {
        Some(p) => (p.title.clone(), p.updated_on.clone()),
        None => (
            store.get(branch).and_then(|t| t.title.clone()).unwrap_or_else(|| branch.to_string()),
            refs.head(branch).map(|t| t.date.clone()).unwrap_or_default(),
        ),
    };
    let subject = match &pr {
        Some(_) => String::new(),
        None => refs.head(branch).map(|t| t.subject.clone()).unwrap_or_default(),
    };
    let is_open = pr.as_ref().is_none_or(|p| p.state == PrState::Open);
    let facts = match parent.filter(|_| state.mine() && state != BranchState::Merged && is_open) {
        Some(parent) => Facts { lost_under: w.lost_under(branch, parent), ..facts },
        None => facts,
    };
    let theirs_changed = matches!(state, BranchState::Theirs { .. }) && facts.remote_changed;
    let changed = state == BranchState::RemoteChanged || theirs_changed;
    let origin_only = match state {
        _ if changed || matches!(state, BranchState::Behind { .. }) => {
            let there = crate::git::on_origin(branch);
            let here = refs.id(branch);
            // What was rewritten here since is no news.
            let changed = refs.origin_tip(branch).filter(|_| changed);
            match changed.map(|at| news(git, store, branch, &here, at)) {
                Some(news) => news.and_then(|n| git.read_commits(&n)).unwrap_or_default(),
                None => git.commits(&here, &there).unwrap_or_default(),
            }
        }
        _ => Vec::new(),
    };
    let facts = match refs.origin_tip(branch).filter(|_| changed) {
        Some(at) => {
            let own = own(git, store, branch, &refs.id(branch), at).unwrap_or_default();
            let reworded = own.reworded.len();
            let another = super::reused::another(git, store, branch, (&refs.id(branch), at), &[]);
            let another = another.unwrap_or_else(|e| {
                tracing::warn!(target: "murdock::stack", "whether {branch} is another branch on origin: {e:#}");
                None
            });
            Facts { unsent: own.rest().len(), gone_there: own.gone.len() + reworded, another, ..facts }
        }
        None => facts,
    };
    let says_trunk_moved =
        matches!(
            state,
            BranchState::NeedsUpdate | BranchState::Unmergeable { .. } | BranchState::Outdated { .. }
        ) || matches!(state, BranchState::Unpushed { .. }) && facts.outdated && facts.conflicts;
    let destinations = match state {
        BranchState::Branch { .. } => {
            let holding = match w.holding(branch) {
                Some(holding) => Ok(holding),
                None => super::holding_fork(git, branch, held, &w.reach),
            };
            holding
                .map(|holding| super::destinations_among(&w.moves(branch), holding, refs, w.trunk))
                .unwrap_or_default()
        }
        _ => Vec::new(),
    };
    let worktree = match state {
        BranchState::Merged => w.worktree_of(branch),
        _ => None,
    };
    let tip = refs.head(branch);
    let answered = tip.is_some_and(|t| store.is_dismissed(branch, &t.sha));
    let offer = !answered
        && match state {
            BranchState::Branch { .. } => tip.is_some_and(|t| fresh(t.committed)),
            BranchState::Merged => worktree.is_some(),
            _ => false,
        };
    BranchInfo {
        branch: branch.to_string(),
        parent: parent.map(str::to_string),
        title,
        subject,
        updated,
        pr,
        state,
        destinations,
        offer,
        worktree,
        behind: behind && !says_trunk_moved,
        current: branch == current,
        stacked: false,
        base: false,
        facts,
        origin_only,
    }
}
