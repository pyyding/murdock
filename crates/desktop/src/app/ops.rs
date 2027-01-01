use super::{
    Load, Main, OrGone, Read, Resume,
    guess::Guess,
    mergeasked::{Landing, Then},
    plural,
    runner::{OpKind, OpSpec},
    tabs::DetailKey,
};
use crate::off::Off;
use crate::typo::{Role, Size, Typeset};
use crate::{
    change::Change,
    field::{InputEvent, TextField},
    icon::Icon,
    select,
    theme::{Theme, mono},
    ui::{BRANCH_W, Button, DialogWidth, Modal, Tips, Tone, button, dialog, meta, modal, muted, tick_box},
};
use std::sync::{Arc, OnceLock};

use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Div, Entity, SharedString, Subscription, Window, div, px};
use murdock_core::config::{Config, SyncHow};
use murdock_core::forge::PullRequest;
use murdock_core::forge::unbuilt::{self, Newest, Told, Unbuilt};
use murdock_core::git::Unfinished;
use murdock_core::stack::asked::{self, Asks};
use murdock_core::stack::submit_local as publish_local;
use murdock_core::{
    flow::{Next, Report},
    forge::{
        MergeRequest, MergeStrategy, PrState, ProviderKind, objection,
        rules::{self, Judged, MergeRules},
    },
    stack::{
        BranchInfo, Op, Opened, PutsBack, Submitted, Take, Yes, clean_up_shown,
        cleanup::{Shown, Stay},
        cleanup_merged_branch, delete_seen, dismiss_offer, hop, hop_back, new_pr, pull_as, pull_trunk,
        push_trunk, pushed, resubmit, retire_worktree, sync_after_merge, sync_agreed, tidy_agreed, tops,
        untrack_with, update_seen, uploaded,
    },
    trace::timed,
};

use murdock_core::session::{PushShown, Session};
use murdock_core::stack::deed::{Act, Deed};
use murdock_core::stack::effect::{self, After, Agreed, Effect, There};
use murdock_core::stack::fold::{self as stack_fold, OpenTwice, Plan as FoldPlan, Shape as FoldShape};
use murdock_core::stack::merge::{self as stack_merge, Plan as MergePlan};
use murdock_core::stack::offers;
use murdock_core::stack::said::{Landed, NOTHING_NEW, push_sentence};

use murdock_core::stack::plan::{self, Moved, Pin, title};

use super::detail::build_tone;
use super::flowcard::Work;
use super::list::infos_of;
use super::menu::MenuAct;
use super::mergeasked::MergeSaid;
use super::stackrun::Pressed;
use super::undo;
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum StackOp {
    NewPr {
        branch: String,
        onto: String,
    },
    Update(String),
    Retrack {
        branch: String,
        parent: String,
    },
    /// For one whose parent is gone, where its button said it goes.
    PutOn {
        branch: String,
        onto: String,
    },
    Delete(String),
    DeleteMerged(String),
    /// `stays`: what is known to stay without a look. `shown`: what of `branches` was ticked, as it was seen, which is
    /// all that goes. None until then.
    CleanUp {
        trunk: String,
        branches: Vec<String>,
        stays: Vec<Stay>,
        shown: Option<Box<Shown>>,
    },
    /// `take`: what a person picked for commits of mine that were never sent. None opens with what goes by itself.
    Pull {
        branch: String,
        take: Option<Take>,
    },
    PushOver(String),
    PushTrunk(String),
    PullTrunk(String),
    Hop(String),
    HopBack(String),
    Dismiss(String),
    Undismiss(String),
    RemoveWorktree(String),
    Untrack {
        branch: String,
        above: Vec<String>,
    },
    /// `agreed`: what the card of the merge that it follows showed, which is all that this touches. None where a
    /// person asked for the sync itself.
    Sync {
        branch: String,
        agreed: Option<Box<Agreed>>,
        /// The merge from here that it follows, which is said first.
        after: Option<Box<MergeSaid>>,
    },
    /// One thing a sync left until somebody said yes to it.
    Agree(Deed),
    /// `onto` is what its pull request goes to.
    SyncPr {
        branch: String,
        onto: String,
        how: SyncHow,
    },
    /// `approved`: the plan the person saw, the only one that runs (`stack::rename`).
    Rename {
        from: String,
        to: String,
        approved: Option<Box<murdock_core::stack::rename::Plan>>,
    },
}

/// How many went and how one comes back, over the names of all.
fn cleaned_up(report: &Report) -> String {
    let gone: Vec<&str> = report.done.iter().filter_map(|l| l.strip_prefix("Deleted ")).collect();
    let rest = Report { done: Vec::new(), ..report.clone() }.told();
    let n = gone.len();
    let first = match n {
        0 => "No branch was deleted".to_string(),
        1 => "1 branch deleted. Undo, here or in History, brings it back".to_string(),
        _ => format!(
            "{n} branches deleted. Undo brings all of them back. For one: git branch NAME COMMIT, as History has them"
        ),
    };
    let names = gone.join(", ");
    [first, rest, names].into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

impl StackOp {
    pub(super) fn title(&self) -> String {
        match self {
            StackOp::Sync { .. } => "Clean up after merge".into(),
            other => other.label(),
        }
    }

    pub(super) fn label(&self) -> String {
        match self {
            StackOp::NewPr { branch, onto } => format!("open a local pull request from {branch} onto {onto}"),
            StackOp::Update(b) => format!("restack {b}"),
            StackOp::Retrack { branch, parent } => format!("stack {branch} on {parent}"),
            StackOp::PutOn { branch, onto } => format!("put {branch} on {onto}"),
            StackOp::Delete(b) | StackOp::DeleteMerged(b) => format!("delete {b}"),
            StackOp::CleanUp { branches, .. } => {
                format!("delete {} branch{}", branches.len(), if branches.len() == 1 { "" } else { "es" })
            }
            StackOp::Pull { branch, .. } => format!("pull {branch}"),
            StackOp::PushOver(b) => format!("push {b} over origin"),
            StackOp::PushTrunk(b) => format!("push {b} to origin"),
            StackOp::PullTrunk(b) => format!("pull origin/{b} into {b}"),
            StackOp::Hop(b) => format!("check out {b}"),
            StackOp::HopBack(b) => format!("back to {b}"),
            StackOp::Dismiss(b) => format!("dismiss the offer on {b}"),
            StackOp::Undismiss(b) => format!("show {b} again"),
            StackOp::RemoveWorktree(b) => format!("remove the worktree holding {b}"),
            StackOp::Untrack { branch, above } if above.is_empty() => format!("untrack {branch}"),
            StackOp::Untrack { branch, above } => format!("untrack {branch} and {} above it", above.len()),
            StackOp::Sync { .. } => "clean up after merge".into(),
            StackOp::Agree(deed) => match &deed.act {
                Act::Move { to } => format!("move #{} to {to}", deed.pr),
                Act::Close { .. } => format!("close #{}", deed.pr),
            },
            StackOp::Rename { from, to, .. } => format!("rename {from} to {to}"),
            StackOp::SyncPr { branch, onto, how: SyncHow::Rebase } => format!("rebase {branch} onto {onto}"),
            StackOp::SyncPr { branch, onto, how: SyncHow::Merge } => format!("merge {onto} into {branch}"),
        }
    }

    pub(super) fn flow(&self) -> &'static str {
        match self {
            StackOp::NewPr { .. } => "new-pr",
            StackOp::Update(_) => "restack",
            StackOp::Retrack { .. } | StackOp::PutOn { .. } => "retrack",
            StackOp::Delete(_) | StackOp::DeleteMerged(_) => "delete",
            StackOp::CleanUp { .. } => "clean-up",
            StackOp::Pull { .. } => "pull",
            StackOp::PushOver(_) => super::runner::PUSH_OVER,
            StackOp::PushTrunk(_) => "push-trunk",
            StackOp::PullTrunk(_) => "pull-trunk",
            StackOp::Hop(_) => "hop",
            StackOp::HopBack(_) => "hop-back",
            StackOp::Dismiss(_) => "dismiss",
            StackOp::Undismiss(_) => "undismiss",
            StackOp::RemoveWorktree(_) => "remove-worktree",
            StackOp::Untrack { .. } => "untrack",
            StackOp::Sync { .. } | StackOp::Agree(_) => "sync",
            StackOp::SyncPr { .. } => "sync-pr",
            StackOp::Rename { .. } => "rename",
        }
    }

    /// What running it again after `ran` starts from: a rename is planned again, since its first run moved things, and
    /// a sync takes a branch from where that left it.
    fn afresh(&self, ran: &Report) -> Self {
        match self {
            Self::Rename { from, to, .. } => {
                Self::Rename { from: from.clone(), to: to.clone(), approved: None }
            }
            Self::Sync { branch, agreed, after } => Self::Sync {
                branch: branch.clone(),
                agreed: agreed.as_ref().map(|a| Box::new(a.since(ran))),
                after: after.clone(),
            },
            other => other.clone(),
        }
    }

    pub(super) fn touches_host(&self) -> bool {
        matches!(
            self,
            StackOp::Update(_)
                | StackOp::PutOn { .. }
                | StackOp::Sync { .. }
                | StackOp::Agree(_)
                | StackOp::SyncPr { .. }
                | StackOp::Delete(_)
                | StackOp::DeleteMerged(_)
                | StackOp::CleanUp { .. }
                | StackOp::PushOver(_)
                | StackOp::PushTrunk(_)
        ) || matches!(self, StackOp::Rename { approved, .. } if approved.as_ref().is_none_or(|p| p.reaches_host()))
    }

    pub(super) fn branch(&self) -> &str {
        match self {
            StackOp::Update(b)
            | StackOp::Delete(b)
            | StackOp::DeleteMerged(b)
            | StackOp::Pull { branch: b, .. }
            | StackOp::PushOver(b)
            | StackOp::PushTrunk(b)
            | StackOp::PullTrunk(b)
            | StackOp::Hop(b)
            | StackOp::HopBack(b)
            | StackOp::Dismiss(b)
            | StackOp::Undismiss(b)
            | StackOp::RemoveWorktree(b)
            | StackOp::Sync { branch: b, .. }
            | StackOp::Agree(Deed { branch: b, .. }) => b,
            StackOp::Rename { from, .. } => from,
            StackOp::NewPr { branch, .. }
            | StackOp::Retrack { branch, .. }
            | StackOp::PutOn { branch, .. }
            | StackOp::Untrack { branch, .. }
            | StackOp::SyncPr { branch, .. } => branch,
            StackOp::CleanUp { trunk, .. } => trunk,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Review {
    Approve,
    Unapprove,
    RequestChanges,
    UnrequestChanges,
}

impl Review {
    fn verdict(self) -> Option<murdock_core::forge::Verdict> {
        match self {
            Review::Approve => Some(murdock_core::forge::Verdict::Approve),
            Review::Unapprove | Review::UnrequestChanges => None,
            Review::RequestChanges => Some(murdock_core::forge::Verdict::RequestChanges),
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Review::Approve => "approve",
            Review::Unapprove => "unapprove",
            Review::RequestChanges => "request changes",
            Review::UnrequestChanges => "take back the request for changes",
        }
    }

    pub(super) fn refused(self, id: u64) -> String {
        match self {
            Review::RequestChanges => format!("no changes were requested on #{id}"),
            _ => format!("#{id} is not approved"),
        }
    }

    pub(super) fn done(self) -> &'static str {
        match self {
            Review::Approve => "approved",
            Review::Unapprove => "approval withdrawn on",
            Review::RequestChanges => "changes requested on",
            Review::UnrequestChanges => "request for changes withdrawn on",
        }
    }
}

/// Where the branch was here as the card opened.
enum Here {
    /// No row said it, so it is asked of git, and nothing merges until that is heard.
    Reading,
    /// None for a stranger's, which is from no branch here.
    Read(Option<stack_merge::Shown>),
}

pub(super) struct MergePreview {
    head: Option<String>,
    here: Here,
    into: String,
    pub(super) repo: usize,
    pub(super) id: u64,
    pub(super) subject: Entity<TextField>,
    pub(super) body: Entity<TextField>,
    pub(super) _events: Vec<Subscription>,
    pub(super) stack: Option<StackMerge>,
    pub(super) fold: Option<FoldPreview>,
    /// The worktree that has its branch open, and whether that goes with it. Of a stack, `StackMerge::trees` has them.
    pub(super) worktree: Option<std::path::PathBuf>,
    pub(super) remove_worktree: bool,
    pub(super) tasks: Option<super::tasks::MergeTasks>,
    pub(super) branch: String,
    pub(super) top: Option<String>,
    pub(super) alone: bool,
    /// The card's "Ask again": a merge the host was asked for and has not made is asked for once more.
    pub(super) again: bool,
    after: Option<Ticked<Follows>>,
    /// The branches that merge stay, here and on the host.
    pub(super) keep: bool,
    /// Chosen as it opens, by what is known then: nothing that is read later makes it another.
    pub(super) high: f32,
    /// How far down its body is.
    rows: gpui::ScrollHandle,
    /// The ways to merge that have a place on it. One the host turns out not to take leaves its place empty.
    ways: Vec<MergeStrategy>,
}

/// What is so with the tick that deletes the branches on, and off: both are at hand as it is pressed.
#[derive(Default)]
struct Ticked<T> {
    goes: T,
    kept: T,
}

impl<T> Ticked<T> {
    fn as_ref<U>(&self, of: impl Fn(&T) -> &U) -> Ticked<&U> {
        Ticked { goes: of(&self.goes), kept: of(&self.kept) }
    }

    fn of(&self, keep: bool) -> &T {
        if keep { &self.kept } else { &self.goes }
    }
}

struct Follows {
    squash: AfterMerge,
    merge_commit: AfterMerge,
    fast_forward: AfterMerge,
}

/// What is so with the tick that takes the worktrees along off, and on.
#[derive(Default)]
struct AfterMerge {
    tree_stays: After,
    tree_goes: After,
}

impl AfterMerge {
    fn of(&self, tree_goes: bool) -> &After {
        if tree_goes { &self.tree_goes } else { &self.tree_stays }
    }
}

fn rows_of(session: &Session) -> anyhow::Result<Vec<BranchInfo>> {
    let refs = session.git().is_ok().then(|| session.refs()).transpose()?;
    Ok(session.branch_states_over(refs.as_ref())?.0)
}

impl Follows {
    /// What follows with each tick on and off and each way to merge, and the worktree one of them takes. It is one look:
    /// twelve answers that ask git nearly the same. `asks`: the host too, for what is open now.
    fn look(
        session: &Session,
        rows: Option<Vec<BranchInfo>>,
        asks: bool,
        branch: &str,
        whose: (bool, bool),
    ) -> (Ticked<Self>, Option<std::path::PathBuf>) {
        murdock_core::git::look::one(|| {
            let tree = trees_of(session, &[branch]).pop().filter(|_| whose.1);
            let after = match rows {
                Some(rows) if !asks => Self::held(session, &rows, branch, whose, tree.as_ref()),
                rows => Self::read(session, rows, branch, whose, tree.as_ref()),
            };
            (after, tree)
        })
    }

    /// By the rows as they are held: nothing is asked for the list of what is open.
    fn held(
        session: &Session,
        rows: &[BranchInfo],
        branch: &str,
        whose: (bool, bool),
        tree: Option<&std::path::PathBuf>,
    ) -> Ticked<Self> {
        Self::by((rows, &effect::open_of(rows)), None, session, branch, whose, tree)
    }

    fn read(
        session: &Session,
        rows: Option<Vec<BranchInfo>>,
        branch: &str,
        whose: (bool, bool),
        tree: Option<&std::path::PathBuf>,
    ) -> Ticked<Self> {
        let could_not = |e: anyhow::Error| format!("What follows here could not all be read: {e:#}");
        let (infos, mut unread) = match rows.map_or_else(|| rows_of(session), Ok) {
            Ok(infos) => (infos, None),
            Err(e) => (Vec::new(), Some(could_not(e))),
        };
        let open = session.forge.list_open_prs().unwrap_or_else(|e| {
            unread = Some(could_not(e));
            effect::open_of(&infos)
        });
        Self::by((&infos, &open), unread, session, branch, whose, tree)
    }

    fn by(
        (infos, open): (&[BranchInfo], &[PullRequest]),
        unread: Option<String>,
        session: &Session,
        branch: &str,
        whose: (bool, bool),
        tree: Option<&std::path::PathBuf>,
    ) -> Ticked<Self> {
        let of = |keep| Self::ticked((infos, open), unread.clone(), session, branch, (whose, keep), tree);
        // Not side by side: git locks its index even to say what a move would do.
        let goes = of(false);
        Ticked { goes, kept: of(true) }
    }

    fn ticked(
        (infos, open): (&[BranchInfo], &[PullRequest]),
        unread: Option<String>,
        session: &Session,
        branch: &str,
        ((fork, here), keep): ((bool, bool), bool),
        tree: Option<&std::path::PathBuf>,
    ) -> Self {
        let there = match (fork, keep) {
            (true, _) => There::Stays,
            (false, true) => There::Kept,
            (false, false) => There::Goes,
        };
        let git = session.git().is_ok().then(|| session.git_for(branch));
        let could_not = |e: anyhow::Error| format!("What follows here could not all be read: {e:#}");
        let landed: &[&str] = if here { &[branch] } else { &[] };
        let trees: Vec<_> = tree.cloned().into_iter().collect();
        let of = |way, trees: &[_]| {
            let here = git.as_ref().map(|git| match git {
                Ok(git) => {
                    effect::after_merge((git, session.forge.as_ref(), there), open, infos, landed, way, trees)
                }
                Err(e) => Err(anyhow::anyhow!("{e:#}")),
            });
            let mut left = After::default();
            for b in landed {
                let pr = open.iter().find(|p| p.is_of(b)).map(|p| p.id);
                match session.keep().map(|keep| keep.why_of(infos, b, pr)) {
                    Ok(None) if keep => left.notes.push(format!("{b} stays on the host")),
                    Ok(None) => left.effects.push(Effect::DeleteOnHost { branch: b.to_string() }),
                    Ok(Some(why)) => {
                        left.notes.push(why.says(b));
                        left.agreed.stay.insert(b.to_string(), why);
                    }
                    Err(e) => left.notes.push(could_not(e)),
                }
            }
            let mut after = match here {
                Some(Ok(after)) => after,
                Some(Err(e)) => {
                    left.notes.push(format!("What follows here could not be read: {e:#}"));
                    left
                }
                None => left,
            };
            after.notes.extend(unread.clone());
            after.effects.retain(|e| !fork || !matches!(e, Effect::DeleteOnHost { .. }));
            after
        };
        let both = |way| {
            let tree_stays = of(way, &[]);
            let tree_goes = if trees.is_empty() { tree_stays.clone() } else { of(way, &trees) };
            AfterMerge { tree_stays, tree_goes }
        };
        Follows {
            squash: both(MergeStrategy::Squash),
            merge_commit: both(MergeStrategy::MergeCommit),
            fast_forward: both(MergeStrategy::FastForward),
        }
    }

    fn of(&self, strategy: MergeStrategy) -> &AfterMerge {
        match strategy {
            MergeStrategy::Squash | MergeStrategy::Rebase => &self.squash,
            MergeStrategy::MergeCommit => &self.merge_commit,
            MergeStrategy::FastForward => &self.fast_forward,
        }
    }
}

/// A line of the small size, read or on its way.
const LINE: f32 = crate::theme::FONT_SM * 1.5;

/// Where git cannot say which worktrees have `branches` open, none has a tick, and none goes.
fn trees_of(session: &Session, branches: &[&str]) -> Vec<std::path::PathBuf> {
    session.git().and_then(|git| effect::trees_of(git, branches)).unwrap_or_else(|e| {
        tracing::warn!(target: "murdock::ui", "no worktree is offered: {e:#}");
        Vec::new()
    })
}

/// A tick of what follows a merge.
fn merge_tick(
    t: &Theme,
    id: &'static str,
    says: String,
    on: bool,
    turn: impl Fn(&mut MergePreview) + 'static,
    cx: &mut Context<Main>,
) -> crate::ui::Control {
    let row = div().id(id).debug_selector(move || id.into()).flex().items_center().gap_2().min_w_0();
    tick_box(t, row, on, says.clone()).child(div().flex_1().min_w_0().child(says)).on_click(cx.listener(
        move |this, _: &ClickEvent, _, cx| {
            if let Some(m) = this.running.merge.as_mut() {
                turn(m);
                crate::frames::notify(cx);
            }
        },
    ))
}

/// What follows the merge of `landed`: the tick that deletes them, the one that takes their worktrees along, what else
/// goes, then the rest. The rest stands in the room of what it is with each tick on and off, whichever needs most.
fn follows(
    t: &Theme,
    first: &[String],
    after: Ticked<&AfterMerge>,
    trees: &[std::path::PathBuf],
    (landed, m): (&[&str], &MergePreview),
    cx: &mut Context<Main>,
) -> Div {
    let (keep, takes) = (m.keep, m.remove_worktree && !trees.is_empty());
    let named = after.goes.of(takes).deletes_of(landed);
    let ours = |e: &Effect| match e {
        Effect::Delete { branch } | Effect::DeleteOnHost { branch } => Some(named.contains(&branch.as_str())),
        // Its tick says it.
        Effect::RemoveWorktree { path, .. } => Some(trees.contains(path)),
        _ => None,
    };
    let gone = after.goes.of(takes).effects.iter().filter(|e| ours(e) == Some(false)).map(|e| e.will());
    let does = |after: &After| {
        // What is done to somebody else's pull request is said before the rest.
        let (theirs, notes): (Vec<String>, Vec<String>) =
            after.notes.iter().cloned().partition(|n| after.agreed.deeds.iter().any(|d| d.says() == *n));
        let will = after.effects.iter().filter(|e| ours(e).is_none()).map(|e| e.will()).collect();
        // What stays comes first, as it is said of the ticks right above.
        [first.to_vec(), theirs, notes, will].concat()
    };
    let lines = |lines: Vec<String>| lines.into_iter().map(|l| div().child(select::read(l)));
    let tick = effect::delete_the(&named)
        .map(|says| merge_tick(t, "merge-delete-branches", says, !keep, |m| m.keep = !m.keep, cx));
    let folders = effect::remove_the(trees).map(|says| {
        let at = trees.iter().map(|path| path.display().to_string()).collect::<Vec<_>>().join("\n");
        let turn = |m: &mut MergePreview| m.remove_worktree = !m.remove_worktree;
        merge_tick(t, "merge-remove-worktree", says, takes, turn, cx).tip(at)
    });
    let deletes: Vec<Div> = lines(gone.collect()).collect();
    let deletes = (tick.is_some() || folders.is_some() || !deletes.is_empty()).then(|| {
        let ticks = tick.into_iter().chain(folders);
        div().debug_selector(|| "merge-deletes".into()).flex().flex_col().children(ticks).children(deletes)
    });
    let now = does(after.of(keep).of(takes));
    let turned = [(!keep, takes), (keep, !takes), (!keep, !takes)];
    let turned = turned.into_iter().filter(|(_, takes)| !takes || !trees.is_empty());
    let mut others: Vec<Vec<String>> = turned.map(|(keep, takes)| does(after.of(keep).of(takes))).collect();
    others.retain(|other| *other != now && !other.is_empty());
    let rest = (!now.is_empty() || !others.is_empty()).then(|| {
        let side = || div().flex().flex_col().flex_none().w_full();
        let others = others.into_iter().map(|other| {
            // Not `select::read`, which would copy what nobody sees.
            side().ml(gpui::relative(-1.)).invisible().children(other.into_iter().map(|l| div().child(l)))
        });
        div()
            .debug_selector(|| "merge-does".into())
            .flex()
            .child(side().children(lines(now)))
            .children(others)
    });
    div()
        .flex()
        .flex_col()
        .typeset(t, Role::SmallMuted)
        .line_height(px(LINE))
        .children(deletes)
        .children(rest)
}

/// Lines that are not read yet, each in the room it will have. In the first moment they are only that room.
pub(super) fn unread(id: &'static str, widths: &[f32], t: &Theme) -> impl IntoElement + use<> {
    let line = |w: &f32| {
        let ink = crate::ui::skeleton_block_at(t, "merge").w(px(*w)).h(px(9.)).max_w_full(); // glyph: as high as its letters.
        div().h(px(LINE)).flex().items_center().child(ink)
    };
    crate::ui::held_back(id, div().flex().flex_col().children(widths.iter().map(line)))
}

pub(super) struct MergeAsked {
    into: String,
    req: MergeRequest,
    shown: Option<stack_merge::Shown>,
    over_rules_told: bool,
    again: bool,
    /// What the card showed of what follows, where that was read by the press.
    agreed: Option<Agreed>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AutoMerge {
    Cancel,
    Schedule,
}

impl crate::app::state::Running {
    /// Whether the merge card of `id` in `repo` is up and shows what the host asks of it.
    pub(super) fn merge_card_of(&self, repo: usize, id: u64) -> bool {
        self.merge.as_ref().is_some_and(|m| m.repo == repo && m.id == id && m.asks_rules())
    }
}

/// Where the pull request on the page is.
#[derive(Debug, Default)]
struct Heads {
    on_host: Option<String>,
    here: Option<String>,
}

/// How high the window of a merge is, in points, by what is known as it opens. It has room for all that may be said of
/// the plan with each of its ticks on and off: what is read later moves no button, and a line that has no room is cut.
struct Room {
    /// The branches it draws, over the one they go into. None is drawn for one that stands alone.
    chain: usize,
    /// Those of them that stand over what it opens on, and stay open.
    above: usize,
    single: bool,
    /// It opens on the whole stack.
    whole: bool,
    /// The lines of the description, and the commits it names.
    lines: usize,
    commits: usize,
    /// The lines that say how it merges.
    says: usize,
    tasks: bool,
    /// The letters in the name and the path of each worktree that has one of those that merge open.
    trees: Vec<usize>,
    /// The lines it says over its body and over its buttons.
    told: usize,
    /// It ends in the ways to the host's own settings.
    links: bool,
}

impl Room {
    fn high(&self) -> f32 {
        const GAP: f32 = 12.;
        const ROW: f32 = 24.;
        // A line of the message, and of the commits under it.
        const WORDS: f32 = 21.;
        // The title, the buttons, and what is between them and the body.
        let ends = 152.;
        let extra = |on: bool, high: f32| if on { high + GAP } else { 0. };
        let told = (LINE + GAP) * self.told as f32;
        let tasks = extra(self.tasks, 46.);
        // The line that parts what stays open from what lands is one more.
        let rows = self.chain + 1 + usize::from(self.above > 0);
        let graph = extra(self.chain > 1, ROW * rows as f32 + 12.);
        let follows = LINE * self.follows() as f32;
        // Its sentence has two lines, and what the host adds to it stands under the rows.
        let stack = match self.chain > 1 {
            true => 3. * LINE + 2. * GAP + graph + follows + tasks + extra(self.links, ROW),
            false => 0.,
        };
        // The two fields stand under their name.
        let fields = LINE * self.says as f32 + 113. + WORDS * self.lines.clamp(1, 8) as f32 + GAP;
        let commits = extra(self.commits > 1, WORDS * self.commits.min(9) as f32);
        let single = match self.single {
            true => fields + graph + commits + follows + tasks,
            false => 0.,
        };
        // The other of the two scrolls in it, where somebody turns to it.
        ends + told + if self.whole { stack } else { stack.max(single) }
    }

    /// The lines under the plan: a tick for the branches and one for the worktrees, then what follows.
    fn follows(&self) -> usize {
        // About as many letters as a line has. Of a worktree it is said that it stays and why, or what goes with it.
        let of_a_tree = |letters: &usize| (letters + 130).div_ceil(95);
        let trees: usize = self.trees.iter().map(of_a_tree).sum();
        // One goes onto another base, and each is restacked.
        let above = if self.above > 0 { 1 + self.above } else { 0 };
        // That the branch stays, or that the checkout moves.
        1 + 1 + above + if trees > 0 { 1 + trees } else { 0 }
    }
}

impl MergePreview {
    /// Where its tasks are to go, where it has any.
    fn picked_tasks(&self) -> Option<Option<String>> {
        self.tasks.as_ref().map(|t| t.pick.clone())
    }

    /// `now`: the commit the host has it at, and where the branch is here.
    fn moved(&self, now: &Heads) -> Option<&'static str> {
        if self.stack.is_some() || self.fold.is_some() {
            return None;
        }
        if self.head.is_some() && now.on_host.is_some() && self.head != now.on_host {
            return Some("New commits came since this opened. Close it and open it again to merge them.");
        }
        let Here::Read(shown) = &self.here else { return Some("It is read where the branch is here") };
        let here = |s: &stack_merge::Shown| {
            now.here.is_some() && s.moved_to(now.here.as_deref(), self.head.as_deref())
        };
        shown
            .as_ref()
            .is_some_and(here)
            .then_some("The branch has other commits here since this opened. Close it and look again.")
    }

    /// Its stack's plan is on its way.
    fn reads_plan(&self) -> bool {
        self.stack.as_ref().is_some_and(|s| s.plan.is_none())
    }

    /// Whether the card shows what the host asks of this one pull request: a stack's plan says it for
    /// its own.
    fn asks_rules(&self) -> bool {
        self.stack.is_none() || self.alone
    }

    fn request(&self, strategy: MergeStrategy, cx: &gpui::App) -> MergeRequest {
        let message = (strategy != MergeStrategy::FastForward).then(|| self.message(cx));
        // A press before it was read is held to the same by `stack::merge::one`.
        let after = self.after.as_ref().map(|f| f.of(self.keep));
        let stays = after.is_some_and(|f| f.squash.tree_stays.agreed.stay.contains_key(&self.branch));
        let close_source_branch = !stays && !self.keep;
        MergeRequest {
            strategy,
            message,
            close_source_branch,
            kept: self.keep,
            head: self.head.clone(),
            ..MergeRequest::default()
        }
    }

    fn message(&self, cx: &gpui::App) -> String {
        let subject = self.subject.read(cx).text(cx).trim().to_string();
        let body = self.body.read(cx).text(cx).trim().to_string();
        if body.is_empty() { subject } else { format!("{subject}\n\n{body}") }
    }

    fn shown(&self) -> Option<stack_merge::Shown> {
        match &self.here {
            Here::Reading => None,
            Here::Read(shown) => shown.clone(),
        }
    }

    pub(super) fn lands_to(&self) -> Option<String> {
        let s = self.stack.as_ref()?;
        match (s.whole, &self.top) {
            (true, Some(top)) => Some(top.clone()),
            _ => Some(s.target.clone()),
        }
    }
}

fn auto_merge(rules: Option<&MergeRules>) -> Option<AutoMerge> {
    let r = rules?;
    if r.auto_merge == Some(true) {
        Some(AutoMerge::Cancel)
    } else {
        r.can_schedule().then_some(AutoMerge::Schedule)
    }
}

/// Why Merge is off until what the merge does is on the card.
const READS_AFTER: &str = "Reading which branches follow…";

/// What is wrong with it that holds nothing up, muted while the host is asked again (`stands`). What does hold it
/// up stands beside the button (`why_held`).
fn warnings(says: Vec<String>, stands: bool, t: &Theme) -> Option<Div> {
    let ink = if stands { Tone::Warning.color(t) } else { t.text_muted };
    let line = |says| div().typeset(t, Role::Small).text_color(ink).child(crate::select::read(says));
    (!says.is_empty()).then(|| div().flex().flex_col().gap_1().children(says.into_iter().map(line)))
}

pub(super) struct FoldPreview {
    pub(super) plan: Option<Result<FoldPlan, anyhow::Error>>,
}

pub(super) struct StackMerge {
    pub(super) target: String,
    pub(super) whole: bool,
    pub(super) plan: Option<Result<MergePlan, String>>,
    /// The worktrees that have those that land open.
    trees: Vec<std::path::PathBuf>,
    after: Ticked<AfterMerge>,
}

impl StackMerge {
    fn unread(target: &str, whole: bool) -> Self {
        StackMerge { target: target.into(), whole, plan: None, trees: Vec::new(), after: Ticked::default() }
    }
}

/// A dot and what it says of one row of the plan.
fn fact(says: String, tone: Tone, t: &Theme) -> Div {
    let ink = tone.color(t);
    div()
        .flex()
        .items_center()
        .gap_1()
        .type_size(Size::Meta)
        .text_color(ink)
        .child(crate::ui::dot(ink))
        .child(select::read(says).beside())
}

fn short_why(says: &str) -> String {
    says.split([';', '—']).next().unwrap_or(says).trim().trim_end_matches(',').to_string()
}

fn lone_commit(landing: usize, offered: &[MergeStrategy]) -> bool {
    landing <= 1 && offered.contains(&MergeStrategy::Squash)
}

pub(super) fn merge_summary(strategy: MergeStrategy, n: usize, src: &str, dst: &str) -> String {
    let commits = super::list::commit_count(n);
    match strategy {
        MergeStrategy::Squash if n <= 1 => format!("Merges as 1 commit on {dst}."),
        MergeStrategy::Squash => format!("Merges as 1 commit on {dst}: the {commits} below become one."),
        MergeStrategy::MergeCommit => format!("Adds the {commits} to {dst} under a merge commit."),
        MergeStrategy::FastForward => {
            format!("Moves {dst} to the tip of {src}; the {commits} land as they are, no new commit.")
        }
        MergeStrategy::Rebase => format!("Replays the {commits} onto {dst} one by one; no merge commit."),
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Stale {
    pub(super) dead: Vec<DetailKey>,
    pub(super) emptied: Vec<DetailKey>,
}

pub(super) fn push_leaves(repo: usize, pushed: &[Submitted], open: &[DetailKey]) -> Stale {
    let mut stale = Stale::default();
    for key in open {
        match key {
            DetailKey::Draft { repo: r, branch, .. } if *r == repo => {
                match pushed.iter().find(|s| s.branch() == Some(branch)) {
                    Some(Submitted::Kept { .. }) => stale.emptied.push(key.clone()),
                    Some(_) => stale.dead.push(key.clone()),
                    None => {}
                }
            }
            DetailKey::Pr { repo: r, id }
                if *r == repo && pushed.iter().filter_map(Submitted::pr).any(|p| p.id == *id) =>
            {
                stale.emptied.push(key.clone())
            }
            _ => {}
        }
    }
    stale
}

/// What the window of a merge says over its body, and how much it is to merge.
fn merge_head(says: String, reach: Option<Div>) -> Div {
    let title = div().flex_1().min_w_0().overflow_hidden().text_ellipsis().child(select::read(says));
    // grid: as high as the choice beside it, also where there is none.
    div().flex().items_center().gap_3().h(px(26.)).whitespace_nowrap().child(title).children(reach)
}

/// Leaves the card of a merge, while nothing was sent.
fn leave_card(says: &'static str, sent: bool, cx: &mut Context<Main>) -> Button {
    button("cancel-merge", says)
        .room_for(["Cancel", "Close"])
        .small()
        .outlined()
        .shortcut("back")
        .disabled(sent)
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.running.close_merge_preview(cx)))
}

fn merge_window(t: &Theme, card: Div, cx: &mut Context<Main>) -> Modal {
    modal(t, card, crate::layer::DIALOG).stands().waits().shuts(cx.listener(
        |this, _: &gpui::MouseDownEvent, _, cx| {
            if !this.ops.any() {
                this.running.close_merge_preview(cx);
            }
        },
    ))
}

impl Main {
    pub(super) fn stack_on_menu(
        &mut self,
        repo: usize,
        branch: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.repos.get(repo).map(|r| r.session.clone()) else { return };
        let Some(infos) = self.home.infos(repo) else { return };
        let at = crate::popup::pressed(window);
        let branch = branch.to_string();
        cx.spawn_in(window, async move |this, cx| {
            let read = branch.clone();
            let candidates = cx
                .background_executor()
                .off(move || {
                    let infos: Vec<&BranchInfo> = infos.iter().collect();
                    let git = session.git()?;
                    let onto = offers::targets(git, &infos, &read)?;
                    let why = onto.is_empty().then(|| offers::nowhere(git, &infos, &read));
                    anyhow::Ok((onto, why))
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                let (onto, why) = match candidates {
                    Ok(read) => read,
                    Err(e) => return this.fail(format!("reading where {branch} can go failed: {e:#}")),
                };
                let items: Vec<(SharedString, MenuAct)> = onto
                    .into_iter()
                    .map(|parent| {
                        let act = MenuAct::StackOn { repo, branch: branch.clone(), parent: parent.clone() };
                        (format!("Stack on {parent}").into(), act)
                    })
                    .collect();
                match why {
                    Some(why) => this.answer(why),
                    None => this.raise_menu(at, items, window, cx),
                }
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn act(&mut self, repo: usize, info: BranchInfo, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "{:?} on {}", info.state.action(), info.branch);
        let Some(op) = info.op() else { return };
        match op {
            Op::NewPr { branch } => self.answer(format!("pick a destination for {branch}")),
            Op::Submit { branch, parent } => self.submit_local(repo, (branch, Some(parent)), false, cx),
            Op::Push { branch } => self.submit_local(repo, (branch, None), false, cx),
            Op::PushTrunk { branch } => self.stack_op(repo, StackOp::PushTrunk(branch), cx),
            Op::Restack { branch } => self.stack_op(repo, StackOp::Update(branch), cx),
            Op::Sync { branch } => self.sync_pr(repo, branch, cx),
            Op::Pull { branch } => self.stack_op(repo, StackOp::Pull { branch, take: None }, cx),
            Op::Retrack { branch, parent } => self.stack_op(repo, StackOp::Retrack { branch, parent }, cx),
            Op::PutOn { branch, onto } => self.stack_op(repo, StackOp::PutOn { branch, onto }, cx),
            Op::Delete { branch } => self.delete_branch(repo, &info, branch, cx),
            Op::OpenPr { pr, merge } => {
                if merge {
                    self.running.pending_merge = Some((repo, pr));
                }
                self.open_pr(repo, pr, cx);
            }
            Op::Resolve { .. } => {
                self.answer(Unfinished::Rebase.says());
                crate::frames::notify(cx);
            }
        }
    }

    pub(super) fn forget_pushed(&mut self, repo: usize, settled: &[Submitted], cx: &mut Context<Self>) {
        if let Some(session) = self.repos.session(repo) {
            for done in settled {
                let Some(pr) = done.pr() else { continue };
                if !matches!(done, Submitted::Created(_)) {
                    session.forge.pushed(pr.id);
                }
                self.running.follow.pushed(repo, pr.id);
            }
            // Drawn below, with the rows that name them.
            let landed = settled.iter().filter_map(Submitted::pr).map(super::guess::Landing::Read);
            let _ = self.land_unseen(&session, landed);
        }
        let moved: Vec<(Option<u64>, Option<&str>)> =
            settled.iter().map(|s| (s.pr().map(|p| p.id), s.branch())).collect();
        self.reading.drop_kept(|k| {
            k.repo() == repo
                && match k {
                    DetailKey::Pr { id, .. } => moved.iter().any(|(i, _)| *i == Some(*id)),
                    DetailKey::Draft { branch, .. } => moved.iter().any(|(_, b)| *b == Some(branch)),
                    _ => true,
                }
        });
        if let Some(Load::Ready(rows)) = self.repos.get_mut(repo).map(|r| &mut r.read.state) {
            for done in settled {
                if let Some(info) = rows.iter_mut().find(|i| Some(&*i.branch) == done.branch()) {
                    match done.pr() {
                        Some(pr) => pushed(info, pr),
                        None => uploaded(info),
                    }
                }
            }
        }
        self.rebuild_list();
        self.drafts_are_prs(cx);
        let keys: Vec<DetailKey> = self.tabs.iter().map(|t| t.key.clone()).collect();
        let Stale { dead, emptied } = push_leaves(repo, settled, &keys);
        self.close_tabs_where(|k| dead.contains(k), cx);
        let front = self.active;
        for (ix, tab) in self.tabs.iter_mut().enumerate() {
            if emptied.contains(&tab.key) && Some(ix) != front {
                match tab.read.state {
                    Load::Ready(_) => tab.stale = true,
                    _ => tab.read = Read::new(),
                }
            }
        }
        if self.reading.detail_key.as_ref().is_some_and(|k| emptied.contains(k)) {
            self.reload_detail(cx);
        }
    }

    pub(super) fn submit_local(
        &mut self,
        repo: usize,
        branch: (String, Option<String>),
        draft: bool,
        cx: &mut Context<Self>,
    ) {
        let work = self.push_of(repo, branch, draft);
        self.propose(repo, work, cx);
    }

    fn push_of(&self, repo: usize, branch: (String, Option<String>), draft: bool) -> Work {
        let rewrites = branch.1.is_none() && self.info_of(repo, &branch.0).is_some_and(|i| i.facts.rewrites);
        match rewrites {
            true => Work::ForcePush { branch: branch.0 },
            false => Work::Push { branch, draft },
        }
    }

    /// `asks` is whom the card named, and `pin` where the branches stood in it: a choice made or a move
    /// since stops the push.
    pub(super) fn run_submit_local(
        &mut self,
        repo: usize,
        branch: (String, Option<String>),
        (draft, stack): (bool, bool),
        (asks, pin): (Asks, Option<Pin>),
        cx: &mut Context<Self>,
    ) {
        if self.push_taken(repo, &branch.0) {
            return;
        }
        let Some(session) = self.repos.session(repo) else { return };
        let mut spec = OpSpec {
            guesses: Vec::new(),
            also: Vec::new(),
            flow: "push",
            target: branch.0.clone(),
            label: format!("pushing {}", branch.0),
            kind: OpKind::Push,
            repo,
            branch: Some(branch.0.clone()),
        };
        spec.also = self.goes_along(repo, &branch.0, stack);
        let what = format!("push {}", branch.0);
        let resume = branch.clone();
        // A stack push sends each branch of it with something to send: those with an open pull request are guessed
        // pushed, as a push of one is. A forced one is not (`docs/optimistic.md`, rule 4).
        let forced = self.info_of(repo, &branch.0).is_some_and(|i| i.facts.rewrites);
        let going: Vec<String> = match (stack, &branch.1) {
            (true, _) => self.stack_going(repo, &branch.0),
            (false, None) if !forced => vec![branch.0.clone()],
            (false, _) => Vec::new(),
        };
        let guessed: Vec<(String, u64)> =
            going.into_iter().map(|b| (b.clone(), self.guess_pushed(repo, &b, cx))).collect();
        spec.guesses.extend(guessed.iter().map(|(_, g)| g));
        let mut shown = self.commits_shown(repo);
        // Their pages may be opened while it runs.
        guessed.iter().for_each(|(b, _)| {
            shown.entry(b.clone()).or_default();
        });
        let from = self.reading.detail_key.clone();
        self.run_op_judged(
            spec,
            move || {
                let (git, forge) = (session.git()?, session.forge.as_ref());
                let all = undo::recorded(git, what, |git| {
                    if let Some(pin) = &pin {
                        pin.check(git)?;
                    }
                    match &branch {
                        (b, _) if stack => murdock_core::stack::submit_stack(git, forge, b, draft, &asks),
                        (b, Some(parent)) => publish_local(git, forge, b, parent, draft, &asks),
                        (b, None) => resubmit(git, forge, b, false, &asks),
                    }
                })?;
                // As origin has them now: a press queued behind another write sends the branch as it is then, and one
                // that was stopped may have sent some.
                let went = shown.into_iter().filter_map(|(b, commits)| {
                    let tip = git.rev_parse(&murdock_core::git::on_origin(&b)).ok()?;
                    let shown = PushShown::of_push(git, &tip, commits);
                    Some((b, tip, shown))
                });
                let went: Vec<_> = went.collect();
                anyhow::Ok((all, went))
            },
            |(report, _)| report.outcome(),
            move |this, result, cx| match result {
                Ok((all, went)) => {
                    if all.stopped.is_some() {
                        guessed.iter().for_each(|(_, g)| this.take_back(*g));
                    }
                    let stood = if all.stopped.is_some() { Vec::new() } else { guessed };
                    // The refs moved: every page of the repository says so before the guesses are
                    // confirmed, so no read landing meanwhile takes one off a page still unread.
                    let sent: Vec<String> = went.iter().map(|(b, ..)| b.clone()).collect();
                    let then = this.went_up(repo, stood, went);
                    // A page opened or read again meanwhile has commits that were not asked about.
                    sent.iter().for_each(|b| this.learn_pushed(repo, b, cx));
                    this.read_refs(repo, then, cx);
                    let still_here = this.reading.detail_key == from;
                    let said = push_sentence(&all);
                    match &all.stopped {
                        Some(stopped) => {
                            let why = match said {
                                Some(said) => format!("{said}. Push {}", stopped.describe()),
                                None => format!("push {}", stopped.describe()),
                            };
                            match stopped.next {
                                Next::Again => {
                                    let again = Resume::Push { repo, branch: resume.clone(), draft, stack };
                                    this.stopped(why, again);
                                }
                                _ => this.fail(why),
                            }
                        }
                        None => {
                            let said = said.unwrap_or_else(|| NOTHING_NEW.into());
                            this.said_done(repo, said, None, cx)
                        }
                    }
                    let unasked: Vec<&str> =
                        all.iter().flat_map(Submitted::unasked).map(String::as_str).collect();
                    if !unasked.is_empty() {
                        this.warn(unasked.join(". "), None);
                    }
                    this.forget_pushed(repo, &all, cx);
                    if let Some(last) =
                        all.iter().filter_map(Submitted::pr).next_back().filter(|_| still_here)
                    {
                        let to = DetailKey::Pr { repo, id: last.id };
                        let there =
                            this.reading.detail_key.as_ref().is_some_and(|k| *k == to || k.is_kind_of(&to));
                        if !there {
                            this.open_key(to, cx);
                        }
                    }
                    this.after_write(repo, false, cx);
                    this.reads_drafts(repo, &sent, cx);
                }
                Err(e) => {
                    guessed.iter().for_each(|(_, g)| this.take_back(*g));
                    match e.is::<Moved>() || e.is::<PutsBack>() {
                        true => {
                            let work = match stack {
                                true => Work::PushStack { top: resume.0 },
                                false => this.push_of(repo, resume, draft),
                            };
                            this.plan_again(repo, work, cx)
                        }
                        false => this.fail_with("push", &e),
                    }
                    crate::frames::notify(cx);
                }
            },
            cx,
        );
    }

    pub(super) fn stack_op(&mut self, repo: usize, which: StackOp, cx: &mut Context<Self>) {
        if Work::asks(&which) {
            return self.propose(repo, Work::Stack(which), cx);
        }
        if Work::shows(&which) && !self.ops.busy_in(repo) {
            self.cards.show_running(repo, which.title(), Vec::new(), false, cx);
        }
        self.run_stack_op(repo, which, Default::default(), cx)
    }

    pub(super) fn sync_pr(&mut self, repo: usize, branch: String, cx: &mut Context<Self>) {
        let onto =
            self.info_of(repo, &branch).and_then(|i| i.pr.as_ref()).map(|p| p.destination_branch.clone());
        let (Some(onto), how) = (onto, self.sync_how(repo)) else { return };
        self.stack_op(repo, StackOp::SyncPr { branch, onto, how }, cx)
    }

    /// How a branch of `repo` is brought up to date with what its pull request goes to.
    pub(super) fn sync_how(&self, repo: usize) -> SyncHow {
        self.repos.session(repo).map(|s| s.sync_how()).unwrap_or_default()
    }

    /// `pin` is where the branches stood in the plan that was shown, and `asks` what that said it puts back: the
    /// op does that or nothing.
    pub(super) fn run_stack_op(
        &mut self,
        repo: usize,
        which: StackOp,
        (asks, pin): (Asks, Option<Pin>),
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.repos.session(repo) else { return };
        // The commit of one that is deleted: as its card had it, or its row where none was shown.
        let row = self.info_of(repo, which.branch()).and_then(|i| i.facts.head.clone());
        let seen = pin.as_ref().and_then(|p| p.here(which.branch())).cloned().or(row);
        let seen = seen.unwrap_or_default();
        if let StackOp::SyncPr { how, .. } = &which {
            let how = *how;
            let changed = {
                let mut held = session.sync.lock().unwrap_or_else(|e| e.into_inner());
                std::mem::replace(&mut *held, how) != how
            };
            if changed {
                let repo_ref = session.repo.clone();
                let what = format!("remember how {} syncs", repo_ref.full_name());
                self.save_quietly(None, what, move || Config::write_sync(&repo_ref, how), cx);
            }
        }
        let rewrite: Vec<String> = self
            .running
            .rewrite_ok
            .take()
            .filter(|(r, b, _)| *r == repo && b == which.branch())
            .map(|(_, _, ok)| ok)
            .unwrap_or_default();
        let label = which.label();
        let spec = OpSpec {
            guesses: Vec::new(),
            also: match &which {
                StackOp::Untrack { above, .. } => above.clone(),
                StackOp::CleanUp { branches, .. } => branches.clone(),
                _ => Vec::new(),
            },
            flow: which.flow(),
            target: which.branch().to_string(),
            label: label.clone(),
            kind: OpKind::Act,
            repo,
            branch: Some(which.branch().to_string()),
        };
        let op = which.clone();
        let goes = self.info_of(repo, which.branch()).map(|i| murdock_core::stack::WentTo::of(i.pr.as_ref()));
        let what = label.clone();
        let mut shown = self.cards.live_notes(repo);
        if let StackOp::Sync { agreed: Some(agreed), .. } = &which {
            shown.extend(agreed.left.iter().cloned());
        }
        let guess = match &which {
            StackOp::Dismiss(branch) => Some(self.guess(repo, Guess::Dismissed { branch: branch.clone() })),
            StackOp::RemoveWorktree(branch) | StackOp::DeleteMerged(branch) => {
                Some(self.guess(repo, Guess::Gone { prs: Vec::new(), branches: vec![branch.clone()] }))
            }
            StackOp::Untrack { branch, above } => {
                let branches = std::iter::once(branch).chain(above).cloned().collect();
                Some(self.guess(repo, Guess::Gone { prs: Vec::new(), branches }))
            }
            StackOp::CleanUp { branches, .. } => {
                Some(self.guess(repo, Guess::Gone { prs: Vec::new(), branches: branches.clone() }))
            }
            StackOp::NewPr { branch, onto } => {
                self.reading.patch_local_parent(branch, onto);
                Some(self.guess(repo, Guess::Tracked { branch: branch.clone(), parent: onto.clone() }))
            }
            _ => None,
        };
        let mut spec = spec;
        spec.guesses.extend(guess);
        if let StackOp::Untrack { branch, above } = &which {
            let gone: Vec<String> = std::iter::once(branch).chain(above).cloned().collect();
            self.close_tabs_where(
                |k| matches!(k, DetailKey::Draft { repo: r, branch } if *r == repo && gone.contains(branch)),
                cx,
            );
        }
        self.run_op_judged(
            spec,
            move || {
                // Worktrees: git will not rebase or check out a branch another working
                // directory holds, so the operation runs where its branch is — except the one
                // that removes that directory, whose branch delete has to run from outside it.
                let git = &match op {
                    StackOp::RemoveWorktree(_)
                    | StackOp::Delete(_)
                    | StackOp::DeleteMerged(_)
                    | StackOp::CleanUp { .. } => session.git()?.clone(),
                    StackOp::Sync { agreed: Some(ref agreed), .. } if !agreed.trees.is_empty() => {
                        session.git()?.clone()
                    }
                    _ => session.git_for(op.branch())?,
                };
                let was = git.rev_parse("HEAD").ok();
                undo::recorded(git, what, |git| {
                if let Some(pin) = &pin {
                    pin.check(git)?;
                }
                let shown = || plan::shown(pin.as_ref());
                let log = match op {
                    StackOp::Update(branch) => {
                        return update_seen(git, session.forge.as_ref(), &branch, shown()?);
                    }
                    StackOp::Sync { agreed, .. } => {
                        let forge = session.forge.as_ref();
                        return match agreed {
                            Some(agreed) => sync_after_merge(git, forge, &agreed, true),
                            None => sync_agreed(git, forge, &[]),
                        };
                    }
                    StackOp::Agree(deed) => return tidy_agreed(git, session.forge.as_ref(), &[deed]),
                    StackOp::SyncPr { branch, how, .. } => {
                        return murdock_core::stack::sync_pr(git, session.forge.as_ref(), &branch, how, shown()?);
                    }
                    StackOp::PutOn { branch, onto } => {
                        let forge = session.forge.as_ref();
                        return murdock_core::stack::put_on(git, forge, &branch, &onto, shown()?);
                    }
                    StackOp::CleanUp { shown, .. } => {
                        return clean_up_shown(git, session.forge.as_ref(), &shown.unwrap_or_default());
                    }
                    StackOp::NewPr { branch, onto } => new_pr(git, &branch, Some(&onto))
                        .map(|t| vec![format!("Local PR made: {branch} onto {}, not pushed", t.parent)])?,
                    StackOp::Retrack { branch, parent } => {
                        vec![murdock_core::stack::retarget(git, session.forge.as_ref(), &branch, &parent, plan::shown(goes.as_ref())?)?]
                    }
                    StackOp::Delete(branch) | StackOp::DeleteMerged(branch) => {
                        vec![delete_seen(git, session.forge.as_ref(), &branch, &seen)?]
                    }
                    StackOp::Pull { branch, take } => {
                        vec![pull_as(git, &branch, take, shown()?)?]
                    }
                    StackOp::PushOver(branch) => {
                        let seen = shown()?.on_origin(&branch).unwrap_or_default();
                        let yes = Yes { rewrite: &rewrite, puts_back: &asks.puts_back, ..Yes::default() };
                        let forge = Some(session.forge.as_ref());
                        vec![murdock_core::stack::push_over_seen(git, forge, &branch, seen, &yes)?]
                    }
                    StackOp::PushTrunk(branch) => vec![push_trunk(git, &branch, &asks.puts_back)?],
                    StackOp::Rename { from, to, approved } => {
                        let plan = approved.ok_or_else(|| anyhow::anyhow!("{from} to {to} was not shown"))?;
                        let ran = murdock_core::stack::rename::run(git, Some(session.forge.as_ref()), &plan, true)?;
                        return Ok(plan.told(ran));
                    }
                    StackOp::PullTrunk(branch) => {
                        pull_trunk(git, &branch)?;
                        vec![format!("Pulled {branch}: it is up to date with origin")]
                    }
                    StackOp::Hop(branch) => vec![hop(git, &branch)?],
                    StackOp::Dismiss(branch) => {
                        dismiss_offer(git, &branch).map(|_| vec![format!("Hid {branch} until its next commit")])?
                    }
                    StackOp::Undismiss(branch) => murdock_core::stack::undismiss(git, &branch)
                        .map(|_| vec![format!("Put {branch} back in the list")])?,
                    StackOp::RemoveWorktree(branch) => vec![retire_worktree(git, session.forge.as_ref(), &branch, &seen)?],
                    StackOp::Untrack { branch, above } => {
                        untrack_with(git, &branch, &above)?;
                        vec![if above.is_empty() {
                            format!("Untracked {branch}: hidden until its next commit; Branches still lists it")
                        } else {
                            format!(
                                "Untracked {branch}, {}: hidden until their next commit; Branches still lists them",
                                above.join(", ")
                            )
                        }]
                    }
                    StackOp::HopBack(_) => vec![hop_back(git)?],
                };
                anyhow::Ok(Report::ok(log))
                })
                .map(|report| {
                    let mut report = report.as_shown(&shown);
                    if git.rev_parse("HEAD").ok() != was {
                        report.done.extend(murdock_core::stack::said::submodules(git));
                    }
                    report
                })
            },
            |report| report.outcome(),
            move |this, result, cx| {
                if let Some(g) = guess {
                    match &result {
                        Ok(report) if report.stopped.is_none() => this.cards.guesses.confirm(g, std::time::Instant::now()),
                        _ => this.take_back(g),
                    }
                }
                match result {
                    Ok(report) => {
                        // Other work asks nothing, and answers no question either.
                        if Work::shows(&which) || !report.asks.is_empty() {
                            this.offer_deeds(repo, &report.asks, false, cx);
                        }
                        if let StackOp::Sync { after: Some(after), .. } = &which {
                            this.landed_and_synced(repo, after, &report, which.afresh(&report), cx);
                        } else {
                        let asked = label.split(": ").next().unwrap_or(&label);
                        let msg = match report.told() {
                            _ if matches!(which, StackOp::CleanUp { .. }) => cleaned_up(&report),
                            none if none.is_empty() && report.asks.is_empty() => {
                                format!("{asked}: everything is up to date")
                            }
                            none if none.is_empty() => format!("{asked}: nothing changed yet"),
                            told => told,
                        };
                        match &report.stopped {
                            Some(s) if s.next == Next::Again => this.stopped(msg, Resume::Op(repo, which.afresh(&report))),
                            Some(s @ murdock_core::flow::Stopped { next: Next::Resolve { .. }, .. }) => this.hand_off(msg, s),
                            Some(_) => this.fail(msg),
                            None => {
                                let made = match &which {
                                    StackOp::NewPr { branch, .. } => Some(branch.clone()),
                                    _ => None,
                                };
                                this.said_done(repo, msg, made, cx)
                            }
                        }
                        this.has_left(&report);
                        }
                        let gone = match &which {
                            StackOp::Delete(b) | StackOp::DeleteMerged(b) | StackOp::Untrack { branch: b, .. } => Some(b),
                            StackOp::Rename { from, .. } => Some(from),
                            _ => None,
                        };
                        if let Some(gone) = gone {
                            let gone = gone.clone();
                            this.close_tabs_where(
                                |k| matches!(k, DetailKey::Draft { repo: r, branch } if *r == repo && *branch == gone),
                                cx,
                            );
                        } else if this.reading.detail_is(repo, which.branch()) {
                            this.reload_detail(cx);
                        }
                    }
                    Err(e) => {
                        if e.is::<murdock_core::stack::deed::Changed>() || e.is::<Moved>() || e.is::<PutsBack>() {
                            this.plan_again(repo, Work::Stack(which.afresh(&Report::ok(Vec::new()))), cx);
                        } else if let StackOp::Sync { after: Some(after), .. } = &which {
                            let why = format!("the checkout could not follow: {e:#}");
                            let stop = murdock_core::flow::Stopped { at: None, reason: why, next: Next::Again };
                            let report = Report::stopped(Vec::new(), stop);
                            this.landed_and_synced(repo, after, &report, which.afresh(&report), cx);
                        } else {
                        match e.downcast_ref::<murdock_core::stack::RewritesShared>() {
                            Some(refused) => {
                                this.running.rewrite.open(super::stacksetup::RewriteAsk {
                                    repo,
                                    branch: refused.branch.clone(),
                                    refused: refused.clone(),
                                });
                            }
                            None => this.fail_with(&which.label(), &e),
                        }
                        }
                    }
                }
                this.after_write(repo, which.touches_host(), cx);
            },
            cx,
        );
    }

    pub(super) fn cleanup_branch(&mut self, repo: usize, cx: &mut Context<Self>) {
        self.propose(repo, Work::Cleanup, cx);
    }

    pub(super) fn run_cleanup(&mut self, repo: usize, cx: &mut Context<Self>) {
        let Some(r) = self.repos.get(repo) else { return };
        let (session, Some(status)) = (r.session.clone(), r.branch.clone()) else { return };
        let spec = OpSpec {
            guesses: Vec::new(),
            also: Vec::new(),
            flow: "cleanup",
            target: status.branch.clone(),
            label: "cleaning up".into(),
            kind: OpKind::Act,
            repo,
            branch: None,
        };
        let what = format!("clean up {}", status.branch);
        self.run_op(
            spec,
            move || undo::recorded(session.git()?, what, |git| cleanup_merged_branch(git, &status)),
            move |this, result, cx| {
                match result {
                    Ok(msg) => this.said_done(repo, msg, None, cx),
                    Err(e) => this.fail_with("cleanup", &e),
                }
                this.after_write(repo, false, cx);
            },
            cx,
        );
    }

    pub(super) fn review(&mut self, repo: usize, id: u64, action: Review, cx: &mut Context<Self>) {
        let Some(session) = self.repos.session(repo) else { return };
        let spec = OpSpec::on_pr(repo, id, "review", format!("{} #{id}", action.label()));
        let me = self.myself();
        let page = match self.reading.detail() {
            Some(Load::Ready(c)) if self.reading.detail_repo() == Some(repo) => {
                c.pr.as_ref().filter(|p| p.id == id).map(|p| (p.source_commit.clone(), c.shas()))
            }
            _ => None,
        };
        let (head, had) = page.unwrap_or_default();
        let ticket = self.edit_pr(repo, id, super::guess::PrEdit::Verdict { action, me });
        crate::frames::notify(cx);
        let from = session.clone();
        self.run_op(
            spec,
            move || {
                if action == Review::Approve
                    && let Ok(lib) = session.pending()
                {
                    let held = lib.load(&murdock_core::review::Scope::PullRequest(id))?;
                    if let Some(held) = held.filter(|b| !b.is_empty()) {
                        return Ok(Some(held));
                    }
                }
                session.answer(id, action.verdict(), head.as_deref()).map(|()| None)
            },
            move |this, result, cx| match result {
                Ok(Some(held)) => {
                    this.settle_pr(ticket, false);
                    let key = DetailKey::Pr { repo, id };
                    let waiting = format!("#{id} is not approved: your review has comments waiting");
                    if !this.still(&key, &from) {
                        return this.warn(waiting, None);
                    }
                    this.lay_pending(&from, &key, held, cx);
                    let verdict = Some(murdock_core::forge::Verdict::Approve);
                    match this.reading.detail_key.as_ref() == Some(&key) {
                        true => this.pending_review = Some((key, verdict)),
                        false => this.warn(waiting, Some(super::toasts::ToastAct::Review { key, verdict })),
                    }
                    crate::frames::notify(cx);
                }
                Ok(None) => {
                    this.settle_pr(ticket, true);
                    this.all_read(repo, id);
                    this.answer(format!("{} #{id}", action.done()));
                    this.after_write(repo, true, cx);
                    crate::frames::notify(cx);
                }
                Err(e) if let Some(by) = e.downcast_ref::<murdock_core::forge::Moved>().copied() => {
                    this.settle_pr(ticket, false);
                    this.verdict_refused((repo, id), (action, by), had, cx);
                    crate::frames::notify(cx);
                }
                Err(e) => {
                    this.settle_pr(ticket, false);
                    this.fail_with(action.label(), &e);
                    crate::frames::notify(cx);
                }
            },
            cx,
        );
    }

    fn myself(&self) -> murdock_core::forge::Person {
        let you = || murdock_core::forge::Person { name: "You".into(), avatar: None };
        self.who.me.clone().unwrap_or_else(you)
    }

    pub(super) fn show_verdict(&mut self, repo: usize, id: u64, verdict: murdock_core::forge::Verdict) {
        let action = match verdict {
            murdock_core::forge::Verdict::Approve => Review::Approve,
            murdock_core::forge::Verdict::RequestChanges => Review::RequestChanges,
        };
        let edit = super::guess::PrEdit::Verdict { action, me: self.myself() };
        let ticket = self.edit_pr(repo, id, edit);
        self.settle_pr(ticket, true);
        self.all_read(repo, id);
    }

    pub(super) fn open_whole_stack(&mut self, cx: &mut Context<Self>) {
        self.running.merge.shut();
        self.open_merge(true, cx);
    }

    pub(super) fn open_merge_preview(&mut self, cx: &mut Context<Self>) {
        self.open_merge(false, cx);
    }

    pub(super) fn open_merge(&mut self, whole: bool, cx: &mut Context<Self>) {
        let (Some(repo), Some(Load::Ready(c))) = (self.reading.detail_repo(), self.reading.detail()) else {
            return;
        };
        let Some(pr) = c.pr.as_ref().filter(|pr| pr.state == PrState::Open) else { return };
        if self.merging(repo, pr.id) {
            return;
        }
        if self.running.merge.as_ref().is_some_and(|m| m.repo == repo && m.id == pr.id) {
            self.running.close_merge_preview(cx);
            return;
        }
        if self.merge_waits(repo, pr.id) {
            // What it would land is known once the push on its way is in (`read_refs`).
            tracing::info!(target: "murdock::ui", "merge preview #{} waits for the push", pr.id);
            self.running.pending_merge = Some((repo, pr.id));
            self.answer("The merge opens once the push is in");
            // A read of it failed: this press asks again.
            cx.spawn(async move |this, cx| {
                this.update(cx, |this, cx| {
                    let unread = this.reading.detail().and_then(Load::ready).is_some_and(|c| c.opening);
                    if unread && !this.reading.reading_detail() {
                        this.reload_detail(cx);
                    }
                })
                .or_gone();
            })
            .detach();
            return crate::frames::notify(cx);
        }
        tracing::info!(target: "murdock::ui", "merge preview #{}", pr.id);
        let (repo_ix, id) = (repo, pr.id);
        let (fork, here) = (pr.from_fork, pr.is_of(&pr.source_branch));
        let chain = self.home.infos(repo).map_or_else(Vec::new, |infos| stack_merge::chain_of(&infos, pr));
        // A fold merges nothing, so it asks for no stack merges.
        let folds = self.running.pending_fold == Some((repo_ix, id));
        if chain.len() > 1 && !folds && !self.stack_merges_on(repo_ix) {
            let target = pr.source_branch.clone();
            self.open_stack_setup(repo_ix, Some(target), cx);
            if let Some(setup) = self.running.stack_setup.as_mut() {
                setup.merges = Some(id);
            }
            return;
        }
        let all = match here && self.stack_merges_on(repo_ix) {
            true => self.home.whole_stack(repo_ix, &pr.source_branch),
            false => chain.clone(),
        };
        let top = all.last().filter(|top| **top != pr.source_branch).cloned();
        let whole = whole && top.is_some();
        let stack = (chain.len() > 1 || whole).then(|| StackMerge {
            target: pr.source_branch.clone(),
            whole,
            plan: None,
            trees: Vec::new(),
            after: Ticked::default(),
        });
        let alone = chain.len() <= 1;
        let has_git = self.repos.session(repo).is_some_and(|s| s.git().is_ok());
        let stood = match self.shown_here(repo, pr) {
            None if has_git && !pr.is_strangers() => Here::Reading,
            shown => Here::Read(shown),
        };
        let to_read = matches!(stood, Here::Reading).then(|| pr.clone());
        let (subject, body) = murdock_core::forge::merge_words(pr);
        let field = |text: String, placeholder: &'static str, single: bool, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut input = TextField::new(placeholder, cx);
                if single {
                    input = input.single_line();
                }
                input.set_text(&text, cx);
                input
            })
        };
        let subject = field(subject, "Commit title", true, cx);
        let body = field(body, "Commit description", false, cx);
        let events = [&subject, &body]
            .map(|input| {
                cx.subscribe(input, move |this, _, ev: &InputEvent, cx| match ev {
                    InputEvent::Submit => this.submit_merge(cx),
                    InputEvent::Cancel => this.running.close_merge_preview(cx),
                    InputEvent::Changed | InputEvent::Complete(_) => {}
                })
            })
            .into();
        let planning = stack.is_some();
        let picks = self
            .repos
            .session(repo_ix)
            .map(|s| s.merge_picks.lock().unwrap_or_else(|e| e.into_inner()).clone());
        let picks = picks.unwrap_or_default();
        let offered =
            self.repos.session(repo_ix).map(|s| s.forge.capabilities().merge_strategies).unwrap_or_default();
        let by_pr: Vec<(u64, Vec<String>)> = match self.home.rows() {
            Load::Ready(rows) if all.len() > 1 => {
                let infos = infos_of(rows, repo);
                all.iter()
                    .filter_map(|b| infos.iter().find(|i| i.branch == *b).and_then(|i| i.pr.as_ref()))
                    .map(|p| {
                        let texts = [p.title.as_str(), p.description.as_str(), p.source_branch.as_str()];
                        (p.id, murdock_core::tracker::keys_in(texts))
                    })
                    .filter(|(_, keys)| !keys.is_empty())
                    .collect()
            }
            _ => {
                let keys: Vec<String> = c.tasks.issues.iter().map(|i| i.key.clone()).collect();
                if keys.is_empty() { Vec::new() } else { vec![(id, keys)] }
            }
        };
        if let Some(strategy) = picks.strategy().filter(|s| offered.contains(s)) {
            self.running.merge_strategy = strategy;
        }
        let tracked = self.repos.session(repo_ix).is_some_and(|s| s.tracker.is_some());
        let tasks = (tracked && !by_pr.is_empty()).then(|| super::tasks::MergeTasks {
            by_pr,
            targets: None,
            pick: picks.move_tasks.clone(),
            skip: Vec::new(),
        });
        let reading_targets = tasks.is_some();
        let chain = self.home.stack_chain_at(repo, &pr.source_branch);
        let at = |b: &String| chain.iter().position(|i| i.branch == *b);
        let above = at(&pr.source_branch).filter(|_| !whole).map_or(0, |at| chain.len() - 1 - at);
        let lands = |b: &String| {
            *b == pr.source_branch || planning && at(b).is_some_and(|at| at + above < chain.len())
        };
        let trees = |s: Arc<Session>| {
            let own = s.git().ok().map(|git| git.root());
            let held = s.checked_out().into_iter().filter(|(b, at)| lands(b) && Some(at.as_path()) != own);
            held.map(|(b, path)| b.len() + path.as_os_str().len()).collect()
        };
        let nothing = self.running.nothing_merged.as_ref().is_some_and(|(r, i, _)| (*r, *i) == (repo_ix, id));
        let mut room = Room {
            chain: chain.len(),
            above,
            single: alone,
            whole: planning,
            // About as many letters as its field has in a line.
            lines: murdock_core::forge::merge_words(pr).1.lines().map(|l| 1 + l.chars().count() / 78).sum(),
            commits: c.commits.len(),
            tasks: reading_targets,
            trees: self.repos.session(repo_ix).map(trees).unwrap_or_default(),
            told: usize::from(nothing) + usize::from(!planning && c.words.is_some()),
            says: 2,
            links: planning
                && self.repos.session(repo_ix).is_some_and(|s| !s.forge.settings_links().is_empty()),
        };
        self.running.merge.open(MergePreview {
            head: pr.source_commit.clone(),
            here: stood,
            into: pr.lands_on().to_string(),
            repo: repo_ix,
            id,
            subject,
            body,
            _events: events,
            stack,
            fold: None,
            worktree: None,
            remove_worktree: picks.remove_worktree.unwrap_or(false),
            tasks,
            branch: pr.source_branch.clone(),
            top,
            alone,
            again: self.running.ask_again.take() == Some((repo_ix, id)),
            after: None,
            keep: picks.keep_branches.unwrap_or(false),
            high: 0.,
            rows: gpui::ScrollHandle::new(),
            ways: Vec::new(),
        });
        let ways = self.merge_ways(repo_ix);
        // What the host warns of is known of the window that is up.
        if let Some(Load::Ready(c)) = self.reading.detail().filter(|_| !planning) {
            room.told += self.card_warnings(c, None).len();
        }
        if lone_commit(room.commits, &ways) {
            room.says = 1;
        }
        let m = self.running.merge.as_mut().expect("just made");
        (m.ways, m.high) = (ways, room.high());
        self.read_merge_after(repo_ix, id, (fork, here), cx);
        if let Some(pr) = to_read {
            self.read_here(repo_ix, pr, cx);
        }
        if !planning {
            self.follow_merge_rules(cx);
        }
        if planning {
            self.plan_stack_merge(repo_ix, cx);
        }
        if reading_targets {
            self.read_merge_targets(cx);
        }
        if self.running.pending_fold.take_if(|(r, i)| *r == repo_ix && *i == id).is_some() {
            self.pick_fold(cx);
        }
        crate::frames::notify(cx);
    }

    fn read_here(&mut self, repo: usize, pr: PullRequest, cx: &mut Context<Self>) {
        let Some(session) = self.repos.session(repo) else { return };
        cx.spawn(async move |this, cx| {
            let id = pr.id;
            let read = move || session.git().ok().and_then(|git| stack_merge::Shown::now(git, &pr));
            let shown = cx.background_executor().off(read).await;
            this.update(cx, |this, cx| {
                let card = this.running.merge.as_mut().filter(|m| m.repo == repo && m.id == id);
                if let Some(m) = card.filter(|m| matches!(m.here, Here::Reading)) {
                    m.here = Here::Read(shown);
                    crate::frames::notify(cx);
                }
            })
            .or_gone();
        })
        .detach();
    }

    fn read_merge_after(&mut self, repo: usize, id: u64, whose: (bool, bool), cx: &mut Context<Self>) {
        let Some(session) = self.repos.session(repo) else { return };
        let Some(m) = self.running.merge.as_ref() else { return };
        let branch = m.branch.clone();
        let rows = self.home.infos(repo);
        cx.spawn(async move |this, cx| {
            // At once by what the list shows, and then by what the host has open now.
            for asks in [false, true] {
                let (session, branch) = (session.clone(), branch.clone());
                let rows = rows.clone();
                if !asks && rows.is_none() {
                    continue;
                }
                let read = move || {
                    let of = format!("#{id} {}", if asks { "as the host has it" } else { "by the list" });
                    let flow = murdock_core::trace::Flow::start("merge window", of);
                    let read = Follows::look(&session, rows, asks, &branch, whose);
                    flow.end(murdock_core::trace::Outcome::Ok);
                    read
                };
                let read = cx.background_executor().off(read).await;
                this.update(cx, |this, cx| {
                    if let Some(m) = this.running.merge.as_mut().filter(|m| m.repo == repo && m.id == id) {
                        (m.after, m.worktree) = (Some(read.0), read.1);
                        crate::frames::notify(cx);
                    }
                })
                .or_gone();
            }
        })
        .detach();
    }

    /// While the merge card is up the host is asked again now and then: nobody here hears of a
    /// teammate's approval.
    pub(super) fn follow_merge_rules(&mut self, cx: &mut Context<Self>) {
        const AGAIN: std::time::Duration = std::time::Duration::from_secs(16);
        let Some((repo, id)) = self.running.merge.as_ref().filter(|m| m.asks_rules()).map(|m| (m.repo, m.id))
        else {
            return;
        };
        cx.spawn(async move |this, cx| {
            // As it opens the host is asked wherever the window is: a person pressed Merge.
            let mut opens = true;
            loop {
                let open = this.update(cx, |this, cx| {
                    let open = this.running.merge_card_of(repo, id);
                    if open && (std::mem::take(&mut opens) || this.attended()) {
                        this.ask_rules(repo, id, cx);
                    }
                    open
                });
                if !open.unwrap_or(false) {
                    return;
                }
                cx.background_executor().timer(AGAIN).await;
            }
        })
        .detach();
    }

    /// The way the merge card of `id` has picked is one the host offers.
    pub(super) fn fit_merge_strategy(&mut self, repo: usize, id: u64) {
        if !self.running.merge_card_of(repo, id) {
            return;
        }
        let ways = self.merge_ways(repo);
        if !ways.contains(&self.running.merge_strategy)
            && let Some(first) = ways.first()
        {
            self.running.merge_strategy = *first;
        }
    }

    /// The host's answer the merge card is drawn from, and whether it stands.
    pub(in crate::app) fn card_rules(&self) -> Option<(Judged<'_>, bool)> {
        let m = self.running.merge.drawn().filter(|m| m.asks_rules())?;
        self.rules_of(m.repo, self.card_pr()?)
    }

    /// What the merge card of one pull request was told of the builds of its newest commit.
    fn card_newest(&self) -> Option<Newest> {
        let m = self.running.merge.drawn().filter(|m| m.stack.is_none() && !m.again)?;
        self.rules_held(m.repo, m.id)?.answer.as_ref()?.newest_of(self.card_pr()?)
    }

    /// Why that commit has none to go by.
    pub(in crate::app) fn card_unbuilt(&self) -> Option<Unbuilt> {
        self.card_newest()?.without()
    }

    fn card_pr(&self) -> Option<&murdock_core::forge::PullRequest> {
        let m = self.running.merge.drawn()?;
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        c.pr.as_ref().filter(|pr| pr.id == m.id)
    }

    /// Why the merge card's button waits: the host is being asked. One that does not answer holds
    /// nothing up, as then nothing is known and the merge is sent.
    pub(in crate::app) fn card_checks(&self) -> Option<&'static str> {
        let m = self.running.merge.drawn().filter(|m| m.asks_rules())?;
        (!self.rules_stand(m.repo, self.card_pr()?)).then_some("The host is asked whether it can merge")
    }

    /// What the merge card says beside its button: what is in the way of this pull request, in the words of the
    /// line under the page's title.
    pub(in crate::app) fn why_held(&self, c: &Change, moved: Option<&str>) -> Option<(String, Tone)> {
        let neutral = |says: &str| (says.to_string(), Tone::Neutral);
        if let Some(says) = moved {
            return Some(neutral(says));
        }
        let checks = self.card_checks();
        let refused = self.card_rules().is_some_and(|(rules, _)| rules.refusal().is_some());
        // What is known without the host, a conflict or a draft, is said while it is asked too.
        let held = self
            .verdict_of(c)
            .filter(|v| (refused || checks.is_some()) && matches!(v.tone, Tone::Warning | Tone::Danger));
        let running = self.card_running(c);
        let unbuilt = self.card_unbuilt().map(|why| why.says().to_string());
        let over = self.card_rules().is_some_and(|(rules, _)| rules.over().is_some());
        let waited =
            self.card_rules().is_some_and(|(r, _)| r.blocking().any(|c| c.rule == rules::Rule::Builds));
        match (held, unbuilt.or(running.filter(|_| checks.is_none() && !waited))) {
            // One press goes over both, so both are read.
            (Some(v), Some(why)) if over => Some((format!("{}. {why}", v.says), v.tone)),
            (Some(v), _) => Some((v.says, v.tone)),
            (None, Some(why)) => Some((why, Tone::Warning)),
            (None, None) => checks.map(neutral),
        }
    }

    /// Said in the foot, which keeps its height, so nothing moves as the builds come in or end.
    fn card_running(&self, c: &Change) -> Option<String> {
        unbuilt::still_running(&c.builds, c.pr.as_ref()?.source_commit.as_deref())
    }

    /// What the card warns of over its `foot`. The builds that run are said once, and here where the foot is taken.
    pub(in crate::app) fn card_warnings(&self, c: &Change, foot: Option<&str>) -> Vec<String> {
        let said = self.card_running(c).is_some_and(|says| foot.is_some_and(|foot| foot.contains(&says)));
        match self.card_rules() {
            Some((rules, _)) if said => rules.warnings_but_running().collect(),
            Some((rules, _)) => rules.warnings().collect(),
            // The host has no rules to tell, so a failed build stops nothing.
            None => {
                let built = super::detail::read::builds_said(&c.builds);
                if built.names_failed_builds { vec![built.says] } else { Vec::new() }
            }
        }
    }

    /// The way on from a conflict: the restack of `pr`'s branch, whose plan the next card shows.
    fn restack_instead(&self, repo: usize, pr: &PullRequest, cx: &mut Context<Self>) -> Option<Button> {
        let info = self.row_of_pr(repo, pr)?;
        info.clashes_with().is_some().then(|| {
            let branch = info.branch.clone();
            button("restack-instead", "Restack…")
                .small()
                .outlined()
                .tooltip(format!("Rebase {branch} onto where it goes; a card says first what it does"))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.running.close_merge_preview(cx);
                    this.stack_op(repo, StackOp::Update(branch.clone()), cx)
                }))
        })
    }

    fn merge_ways(&self, repo: usize) -> Vec<MergeStrategy> {
        let known = self.card_rules();
        let own = known.as_ref().map(|(rules, _)| &**rules);
        self.repos.session(repo).map(|s| rules::offered(s.forge.as_ref(), own)).unwrap_or_default()
    }

    pub(super) fn pick_fold(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.running.merge.as_mut() else { return };
        if m.fold.is_some() {
            return;
        }
        m.fold = Some(FoldPreview { plan: None });
        self.plan_fold(cx);
    }

    /// A fold's card goes with the parent it folds into: it is not drawn without one, and would hold the keys.
    pub(super) fn shut_fold_of_no_parent(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.running.merge.as_ref().filter(|m| m.fold.is_some()) else { return };
        let Some(target) = m.stack.as_ref().map(|s| s.target.clone()) else { return };
        let is_read = matches!(self.home.rows(), Load::Ready(_));
        if !is_read || self.ops.busy_in(m.repo) || self.home.fold_parent(m.repo, &target).is_some() {
            return;
        }
        self.running.close_merge_preview(cx);
        self.answer(format!("{target} stands on no other branch now: nothing left to fold"));
    }

    /// Back from a terminal, where the card said to run something first.
    pub(super) fn fold_looks_again(&mut self, cx: &mut Context<Self>) {
        let fold = self.running.merge.as_ref().and_then(|m| m.fold.as_ref());
        if let Some(Err(e)) = fold.and_then(|f| f.plan.as_ref())
            && e.is::<OpenTwice>()
        {
            self.plan_fold(cx);
        }
    }

    fn plan_fold(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.running.merge.as_ref() else { return };
        let Some(target) = m.stack.as_ref().map(|s| s.target.clone()) else { return };
        let repo = m.repo;
        let Some(session) = self.repos.session(repo) else { return };
        let branch = target.clone();
        cx.spawn(async move |this, cx| {
            let planned = cx
                .background_executor()
                .off(move || {
                    let git = session.git_for(&branch)?;
                    timed("fold plan", || stack_fold::plan(&git, session.forge.as_ref(), &branch))
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(m) = this.running.merge.as_mut().filter(|m| m.repo == repo) else { return };
                if m.stack.as_ref().is_none_or(|s| s.target != target) {
                    return;
                }
                if let Ok(p) = &planned {
                    let (subject, body) = (p.message.subject.clone(), p.message.body.clone());
                    m.subject.update(cx, |input, cx| input.set_text(&subject, cx));
                    m.body.update(cx, |input, cx| input.set_text(&body, cx));
                }
                if let Some(f) = m.fold.as_mut() {
                    f.plan = Some(planned);
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
        crate::frames::notify(cx);
    }

    fn plan_stack_merge(&mut self, repo: usize, cx: &mut Context<Self>) {
        let Some(target) = self.running.merge.as_ref().and_then(MergePreview::lands_to) else {
            return;
        };
        let Some(session) = self.repos.session(repo) else { return };
        let Some(infos) = self.home.infos(repo) else { return };
        let branch = target.clone();
        let commits = self.stack_commits(repo);
        cx.spawn(async move |this, cx| {
            let planned = cx
                .background_executor()
                .off(move || {
                    let git = session.git_for(&branch)?;
                    let read = || {
                        let plan =
                            stack_merge::plan_as(&git, session.forge.as_ref(), &infos, &branch, commits)?;
                        if plan.is_empty() {
                            return anyhow::Ok((plan, Vec::new(), Ticked::default()));
                        }
                        let lands: Vec<&str> = plan.steps.iter().map(|s| s.branch.as_str()).collect();
                        let trees = trees_of(&session, &lands);
                        let with = |keep, trees: &[std::path::PathBuf]| {
                            let plan = MergePlan { keep, trees: trees.to_vec(), ..plan.clone() };
                            effect::after_plan(&git, session.forge.as_ref(), &infos, &plan)
                        };
                        let of = |keep| {
                            let tree_stays = with(keep, &[])?;
                            let tree_goes = match trees.is_empty() {
                                true => tree_stays.clone(),
                                false => with(keep, &trees)?,
                            };
                            anyhow::Ok(AfterMerge { tree_stays, tree_goes })
                        };
                        // Not side by side: git locks its index even to say what a move would do.
                        let goes = of(false)?;
                        let after = Ticked { goes, kept: of(true)? };
                        Ok((plan, trees, after))
                    };
                    timed("merge plan", || murdock_core::git::look::one(read))
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(m) = this.running.merge.as_mut().filter(|m| m.repo == repo) else { return };
                if m.lands_to().as_deref() != Some(target.as_str()) {
                    return;
                }
                let Some(s) = m.stack.as_mut() else { return };
                (s.plan, s.trees, s.after) = match planned {
                    Ok((plan, trees, after)) => (Some(Ok(plan)), trees, after),
                    Err(e) => (Some(Err(format!("{e:#}"))), Vec::new(), Ticked::default()),
                };
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    pub(super) fn read_stack_card(&mut self, repo: usize, target: &str, cx: &mut Context<Self>) {
        let held = self.reading.merge_card.as_ref().filter(|h| h.repo == repo && h.target == target);
        if held
            .is_some_and(|h| h.reading || h.read_at.is_some_and(|at| at.elapsed() < super::stackcard::FRESH))
        {
            return;
        }
        let (data, read_at) = held.map(|h| (h.data.clone(), h.read_at)).unwrap_or_default();
        let Some(session) = self.repos.session(repo) else { return };
        let Some(infos) = self.home.infos(repo) else { return };
        self.reading.merge_card =
            Some(super::stackcard::Held { repo, target: target.to_string(), data, read_at, reading: true });
        let (branch, asked) = (target.to_string(), target.to_string());
        let commits = self.stack_commits(repo);
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .off(move || {
                    let git = session.git_for(&branch)?;
                    let forge = session.forge.as_ref();
                    let plan =
                        timed("stack card", || stack_merge::plan_as(&git, forge, &infos, &branch, commits))?;
                    anyhow::Ok(super::stackcard::from_plan(&plan, &infos, forge))
                })
                .await;
            this.update(cx, |this, cx| {
                super::stackcard::land(&mut this.reading.merge_card, (repo, &asked), read);
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    fn page_heads(&self) -> Heads {
        let Some((repo, Load::Ready(c))) = self.reading.detail_repo().zip(self.reading.detail()) else {
            return Heads::default();
        };
        let Some(pr) = c.pr.as_ref() else { return Heads::default() };
        let here = self.shown_here(repo, pr).and_then(|s| s.here().map(str::to_string));
        Heads { on_host: pr.source_commit.clone(), here }
    }

    /// Where the branch of `pr` is here, by the row every button of its page goes by.
    fn shown_here(&self, repo: usize, pr: &PullRequest) -> Option<stack_merge::Shown> {
        let info = self.row_of_pr(repo, pr)?;
        stack_merge::Shown::of(pr, info.facts.head.clone())
    }

    pub(super) fn submit_merge(&mut self, cx: &mut Context<Self>) {
        if let Some(m) = self.running.merge.as_ref()
            && let Some(f) = m.fold.as_ref()
        {
            let Some(Ok(plan)) = &f.plan else { return };
            let plan = plan.clone();
            let message = matches!(plan.shape, FoldShape::Squash { .. }).then(|| m.message(cx));
            self.run_fold(m.repo, plan, message, cx);
            return;
        }
        if let Some((m, s)) = self.running.merge.as_ref().and_then(|m| Some((m, m.stack.as_ref()?)))
            && let Some(plan) = &s.plan
        {
            if let Ok(plan) = plan
                && !plan.is_empty()
            {
                let picked = m.picked_tasks();
                let moving = m.tasks.as_ref().and_then(|t| t.moving());
                let on = Pressed { pr: m.id, whole: s.whole, again: m.again };
                let plan = MergePlan { keep: m.keep, ..plan.clone() };
                let agreed = s.after.of(m.keep).of(m.remove_worktree).agreed.clone();
                let (repo, plan) = (m.repo, (plan, agreed));
                self.remember_merge_picks(repo, true, picked, cx);
                self.run_stack_merge(repo, plan, on, moving, cx);
            }
            return;
        }
        let landing = match self.reading.detail() {
            Some(Load::Ready(c)) => {
                let push = self.push_view(self.reading.detail_repo().unwrap_or_default(), c);
                c.commits.iter().filter(|r| !c.commit_unpushed(r, &push)).count()
            }
            _ => usize::MAX,
        };
        let Some(repo) = self.running.merge.as_ref().map(|m| m.repo) else { return };
        let offered = self.merge_ways(repo);
        let now = self.page_heads();
        if let Some(why) = self.card_checks() {
            self.answer(why);
            return crate::frames::notify(cx);
        }
        let known = self.card_rules();
        let rules = known.as_ref().map(|(rules, _)| &**rules);
        if auto_merge(rules).is_some() || rules.is_some_and(|r| r.stops().is_some()) {
            return;
        }
        if self.card_unbuilt().is_some_and(|why| !why.may_go()) {
            return;
        }
        if self.running.merge.as_ref().is_some_and(|m| m.after.is_none()) {
            self.answer(READS_AFTER);
            return crate::frames::notify(cx);
        }
        let told = self.card_newest().map(Told::of).unwrap_or_default();
        let over_rules_told = rules.is_some_and(|r| r.over().is_some());
        let Some(m) = self.running.merge.as_ref().filter(|m| m.moved(&now).is_none()) else { return };
        let strategy =
            if lone_commit(landing, &offered) { MergeStrategy::Squash } else { self.running.merge_strategy };
        let req = MergeRequest { told, ..m.request(strategy, cx) };
        let moving = m.tasks.as_ref().and_then(|t| t.moving()).and_then(|t| t.landed(&[m.id]));
        let (id, picks) = (m.id, (m.stack.is_some(), m.picked_tasks()));
        let agreed = m.after.as_ref().map(|f| f.of(m.keep).of(strategy).of(m.remove_worktree).agreed.clone());
        let (into, shown) = (m.into.clone(), m.shown());
        let asked = MergeAsked { into, req, shown, over_rules_told, again: m.again, agreed };
        self.remember_merge_picks(repo, picks.0, picks.1, cx);
        self.running.merge.shut();
        self.merge_pr(repo, id, asked, moving, cx);
    }

    fn set_auto_merge(&mut self, press: AutoMerge, strategy: MergeStrategy, cx: &mut Context<Self>) {
        let cancel = press == AutoMerge::Cancel;
        let now = self.page_heads();
        let known = self.card_rules();
        let offered = auto_merge(known.as_ref().map(|(rules, _)| &**rules)) == Some(press);
        let Some(m) = self.running.merge.as_ref().filter(|m| {
            m.stack.is_none()
                && m.fold.is_none()
                && offered
                && !self.own_work(m.repo, m.id, &m.branch)
                && (cancel || (self.card_checks().is_none() && m.moved(&now).is_none()))
        }) else {
            return;
        };
        let (repo, id, into, shown) = (m.repo, m.id, m.into.clone(), m.shown());
        let Some(session) = self.repos.session(repo) else { return };
        let mut req = m.request(strategy, cx);
        req.close_source_branch = false;
        let spec = OpSpec::on_pr(repo, id, "merge", format!("auto-merge #{id}"));
        self.run_op(
            spec,
            move || {
                if cancel {
                    stack_merge::cancel_schedule(session.git().ok(), session.forge.as_ref(), id)?;
                    Ok(rules::Scheduled::Cancelled)
                } else {
                    let forge = session.forge.as_ref();
                    stack_merge::schedule(session.git().ok(), forge, (id, &into), &req, shown.as_ref())
                }
            },
            move |this, result, cx| {
                match result {
                    Ok(outcome) => {
                        this.answer(outcome.says(id));
                        let answer = this.rules_held_mut(repo, id).and_then(|h| h.answer.as_mut());
                        if outcome == rules::Scheduled::Merged {
                            if this.running.merge.as_ref().is_some_and(|m| m.repo == repo && m.id == id) {
                                this.running.close_merge_preview(cx);
                            }
                        } else if let Some(r) = answer.and_then(|a| a.rules.as_mut()) {
                            r.auto_merge = Some(outcome == rules::Scheduled::Waiting);
                        }
                    }
                    Err(e) => this.fail_with("auto-merge", &e),
                }
                this.after_write(repo, true, cx);
                crate::frames::notify(cx);
            },
            cx,
        );
    }

    fn remember_merge_picks(
        &mut self,
        repo: usize,
        is_stack: bool,
        tasks: Option<Option<String>>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.repos.session(repo) else { return };
        let (keep, trees) = self.running.merge.as_ref().map(|m| (m.keep, m.remove_worktree)).unzip();
        let picks = {
            let mut held = session.merge_picks.lock().unwrap_or_else(|e| e.into_inner());
            let mut picks = match is_stack {
                true => held.clone(),
                false => held.clone().with_strategy(self.running.merge_strategy),
            };
            // One that was never touched is not written.
            for (now, held) in [(keep, &mut picks.keep_branches), (trees, &mut picks.remove_worktree)] {
                *held = now.filter(|now| *now != held.unwrap_or(false)).or(*held);
            }
            if let Some(tasks) = tasks {
                picks.move_tasks = tasks;
            }
            if *held == picks {
                return;
            }
            *held = picks.clone();
            picks
        };
        let repo = session.repo.clone();
        let what = format!("remember the merge picks of {}", repo.full_name());
        self.save_quietly(None, what, move || Config::write_merge_picks(&repo, &picks), cx);
    }

    pub(super) fn run_fold(
        &mut self,
        repo: usize,
        plan: FoldPlan,
        message: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.repos.session(repo) else { return };
        tracing::info!(target: "murdock::ui", "fold {} into {}", plan.branch, plan.parent);
        let spec = OpSpec {
            guesses: Vec::new(),
            also: vec![plan.parent.clone()],
            flow: "fold",
            target: plan.branch.clone(),
            label: format!("folding {} into {}", plan.branch, plan.parent),
            kind: OpKind::Act,
            repo,
            branch: Some(plan.branch.clone()),
        };
        let (branch, parent) = (plan.branch.clone(), plan.parent.clone());
        let (folded_pr, parent_pr) = (plan.pr, plan.parent_pr);
        let in_tree = branch.clone();
        let what = format!("fold {branch} into {parent}");
        let planned = plan.steps();
        let shown = plan.clone();
        self.running.merge.shut();
        let queued = self.running.queued;
        let title = format!("Fold {branch} into {parent}");
        let card = self.cards.show_running(repo, title, planned, self.ops.would_wait(&spec), cx);
        self.run_op_judged(
            spec,
            move || {
                let git = session.git_for(&in_tree)?;
                undo::recorded(&git, what, |git| {
                    stack_fold::run(git, session.forge.as_ref(), &plan, message.as_deref())
                })
            },
            |report| report.outcome(),
            move |this, result, cx| match result {
                Ok(report) => {
                    this.running.merge.shut();
                    if this.running.rows_here && report.gone {
                        let gone = Guess::Gone {
                            prs: folded_pr.into_iter().collect(),
                            branches: vec![branch.clone()],
                        };
                        let gone = this.guess(repo, gone);
                        this.cards.guesses.confirm(gone, std::time::Instant::now());
                    } else if let Some(r) = this.repos.get_mut(repo) {
                        r.read.outdated_by_write();
                        this.rebuild_list();
                    }
                    this.reading.drop_kept(|k| k.repo() == repo);
                    this.close_tabs_where(
                        |k| match k {
                            DetailKey::Pr { repo: r, id } => {
                                *r == repo && (Some(*id) == folded_pr || Some(*id) == parent_pr)
                            }
                            DetailKey::Draft { repo: r, branch: b } => {
                                *r == repo && (*b == branch || *b == parent)
                            }
                            _ => false,
                        },
                        cx,
                    );
                    let report = shown.told(report);
                    let told = report.told();
                    match &report.stopped {
                        Some(s @ murdock_core::flow::Stopped { next: Next::Resolve { .. }, .. }) => {
                            this.hand_off(told, s)
                        }
                        Some(_) => this.fail(told),
                        None => this.said_done(repo, told, None, cx),
                    }
                    match parent_pr {
                        Some(id) => this.open_pr(repo, id, cx),
                        None => this.open_draft(repo, parent.clone(), None, cx),
                    }
                    this.after_write(repo, true, cx);
                }
                Err(e) => {
                    this.fail_with("fold", &e);
                    if let Some(id) = folded_pr.filter(|_| e.is::<murdock_core::stack::deed::Changed>()) {
                        this.running.pending_merge = Some((repo, id));
                        this.running.pending_fold = Some((repo, id));
                        this.open_pr(repo, id, cx);
                    }
                    crate::frames::notify(cx);
                }
            },
            cx,
        );
        self.card_waits(card, queued);
    }

    fn run_stack_merge(
        &mut self,
        repo: usize,
        (plan, agreed): (MergePlan, Agreed),
        on: Pressed,
        moving: Option<super::tasks::TaskMove>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.repos.session(repo) else { return };
        let Some(top) = plan.steps.last().cloned() else { return };
        let n = plan.steps.len();
        tracing::info!(target: "murdock::ui", "merge stack: {n} pull requests up to #{}", top.pr);
        let spec = OpSpec {
            guesses: Vec::new(),
            also: plan.steps[..n - 1].iter().map(|s| s.branch.clone()).collect(),
            flow: super::runner::MERGE_STACK,
            target: top.branch.clone(),
            label: format!("merging {n} pull request{}", plural(n)),
            kind: OpKind::Act,
            repo,
            branch: Some(top.branch.clone()),
        };
        self.running.merge.shut();
        if self.ops.would_wait(&spec) {
            let start = move |this: &mut Self, cx: &mut Context<Self>| {
                this.run_stack_merge(repo, (plan, agreed), on, moving, cx)
            };
            return self.queue_op(spec, super::runner::Start::Now(Box::new(start)), cx);
        }
        let branch = top.branch.clone();
        if on.again {
            self.cards.let_go(repo, &plan.steps.iter().map(|s| s.pr).collect::<Vec<_>>());
        }
        let what = format!("merge the stack up to #{}", top.pr);
        let title = format!("Merge the stack into {}", plan.trunk);
        let prs: Vec<u64> = plan.steps.iter().map(|s| s.pr).collect();
        self.tries_again(repo, &prs);
        let (card, progress) = self.cards.run_behind(repo, title, plan.titles());
        self.cards.is_merge(Some(card), on.pr, prs);
        self.follow_run(repo, (&plan, agreed, on), (card, progress.clone()), moving, cx);
        self.run_op_into(
            spec,
            Some(progress),
            move || {
                let git = session.git_for(&branch)?;
                undo::recorded(&git, what, |git| {
                    stack_merge::run_as(git, session.forge.as_ref(), &plan, on.again)
                })
            },
            |report| report.outcome(),
            move |this, result, cx| this.run_ended(repo, result, cx),
            cx,
        );
    }

    pub(super) fn merge_pr(
        &mut self,
        repo: usize,
        id: u64,
        merge: MergeAsked,
        moving: Option<super::tasks::TaskMove>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.repos.session(repo) else { return };
        let guess = self.guess(repo, Guess::Gone { prs: vec![id], branches: Vec::new() });
        let spec = OpSpec {
            kind: OpKind::Act,
            guesses: vec![guess],
            ..OpSpec::on_pr(repo, id, "merge", format!("merging #{id}"))
        };
        let stands = self.still_stands(&spec);
        let agreed = Arc::new(OnceLock::new());
        if let Some(shown) = merge.agreed.clone() {
            let _ = agreed.set(shown);
        }
        let (pin, into) = (agreed.clone(), merge.into.clone());
        let queued = self.running.queued;
        if merge.again {
            self.cards.let_go(repo, &[id]);
        }
        let (title, step) = (format!("Merge #{id} into {}", merge.into), title::merge_pr(id, &merge.into));
        self.tries_again(repo, &[id]);
        let card = self.cards.show_running(repo, title, vec![step], self.ops.would_wait(&spec), cx);
        let its = card.or_else(|| self.cards.live_id(repo));
        self.cards.is_merge(its, id, vec![id]);
        self.run_op(
            spec,
            move || {
                stands()?;
                let MergeAsked { into: onto, mut req, shown, over_rules_told, again, .. } = merge;
                // `stack::merge::one` reads the settings of a checkout only.
                if req.close_source_branch && session.git().is_err() {
                    let source = session.forge.get_pr(id)?.source_branch;
                    req.close_source_branch = session.keep()?.stays(&source).is_none();
                }
                let merge = || {
                    // The step ends as the merge did: done, failed, or asked and not known yet.
                    rules::Merge::step(title::merge_pr(id, &onto), || {
                        // An admin's merge the host takes whatever its rules say.
                        if !over_rules_told
                            && let Some(over) = session
                                .forge
                                .get_pr(id)
                                .ok()
                                .and_then(|pr| rules::read(session.forge.as_ref(), &pr)?.over())
                        {
                            return rules::Merge::refused(anyhow::anyhow!(
                                "it would go over the branch's rules. {over}. Press Merge again to decide"
                            ));
                        }
                        murdock_core::stack::merge::one(
                            session.git().ok(),
                            session.forge.as_ref(),
                            (id, &onto),
                            &req,
                            shown.as_ref(),
                            again,
                        )
                    })
                    .one()
                };
                match session.git() {
                    Ok(git) => undo::recorded(git, format!("merge #{id}"), |_| {
                        pin.get_or_init(|| {
                            let goes = req.close_source_branch.then_some(id);
                            let stands = Agreed::standing(git, session.forge.as_ref(), goes);
                            Agreed { into: vec![into], ..stands.unwrap_or_default() }
                        });
                        merge()
                    }),
                    Err(_) => merge(),
                }
            },
            move |this, result, cx| match result {
                Ok(pr) => {
                    let after = (pr.state == PrState::Merged).then(|| MergeSaid {
                        landed: Landed::all(vec![pr.id], pr.lands_on()),
                        again: None,
                        on: id,
                    });
                    match after {
                        Some(_) => {
                            its.into_iter().for_each(|card| this.cards.merged_so_far(card, vec![id]));
                            this.mark_merged(repo, &[id])
                        }
                        None => this.answer(format!("told the host to merge #{}", pr.id)),
                    }
                    let landing =
                        Landing { target: format!("#{id}"), prs: vec![id], whole: None, gone: Some(guess) };
                    this.after_landing(repo, landing, moving, cx);
                    let agreed = agreed.get().cloned().unwrap_or_default();
                    this.catch_up(repo, Some(pr.source_branch.clone()), Some(agreed), after, cx);
                }
                Err(e) => {
                    this.take_back(guess);
                    // A merge the host may still make did not fail: it is kept, and looked at again.
                    match e.downcast_ref::<rules::NotKnown>() {
                        Some(rules::NotKnown { why, asked }) => {
                            let then = Then {
                                target: format!("#{id}"),
                                whole: None,
                                moving,
                                held_sync: None,
                                landed: Vec::new(),
                                agreed: agreed.get().cloned().unwrap_or_default(),
                            };
                            this.keep_asked(repo, asked.clone(), why.clone(), then, cx);
                        }
                        None => this.did_not_merge(repo, id, &e),
                    }
                    crate::frames::notify(cx);
                }
            },
            cx,
        );
        self.card_waits(card, queued);
    }

    pub(super) fn set_pr_draft(&mut self, repo: usize, id: u64, draft: bool, cx: &mut Context<Self>) {
        let Some(session) = self.repos.session(repo) else { return };
        let to_ask = if draft { Vec::new() } else { self.still_to_ask(repo, id) };
        // As it is on the screen, before the guess: the press was about that.
        let shown = self.shown_pr(repo, id).or_else(|| {
            let rows = self.repos.get(repo)?.read.ready()?;
            rows.iter().find_map(|i| i.pr.clone().filter(|p| p.id == id))
        });
        let spec = OpSpec::on_pr(
            repo,
            id,
            "draft",
            format!("marking #{id} {}", if draft { "a draft" } else { "ready for review" }),
        );
        let ticket = self.edit_pr(repo, id, super::guess::PrEdit::Draft(draft));
        let add = |m: &murdock_core::forge::Member| super::guess::PrEdit::Reviewer {
            add: true,
            id: m.id.clone(),
            name: m.name.clone(),
            avatar: m.avatar.clone(),
        };
        let names = asked::names_of(&to_ask);
        let asking: Vec<_> = to_ask.iter().map(|m| (m.id.clone(), self.edit_pr(repo, id, add(m)))).collect();
        crate::frames::notify(cx);
        self.run_op(
            spec,
            move || {
                let forge = session.forge.as_ref();
                if draft {
                    return Ok(Opened { pr: forge.set_draft(id, true)?, unasked: Vec::new() });
                }
                let named: Vec<&str> = to_ask.iter().map(|m| m.id.as_str()).collect();
                let pr = plan::shown(shown)?;
                match session.git() {
                    Ok(git) => undo::recorded(git, format!("mark #{id} ready"), |git| {
                        asked::ready(Some(git), forge, &pr, &named)
                    }),
                    Err(_) => asked::ready(None, forge, &pr, &named),
                }
            },
            move |this, result, cx| match result {
                Ok(Opened { pr, unasked }) => {
                    this.answer(match pr.draft {
                        true => format!("#{} is a draft", pr.id),
                        false if names.is_empty() || !unasked.is_empty() => {
                            format!("#{} is ready for review", pr.id)
                        }
                        false => format!("#{} is ready for review: asked {names}", pr.id),
                    });
                    if !unasked.is_empty() {
                        this.warn(unasked.join(". "), None);
                    }
                    for (who, ticket) in asking {
                        this.settle_pr(ticket, pr.asks(&who));
                    }
                    this.settle_draft(ticket, pr.draft);
                    this.after_write(repo, true, cx);
                }
                Err(e) => {
                    this.settle_pr(ticket, false);
                    this.fail_with("draft", &e);
                    if !asking.is_empty() {
                        // It may be ready with nobody asked.
                        this.after_write(repo, true, cx);
                        this.reload_detail(cx);
                    }
                    for (_, ticket) in asking {
                        this.settle_pr(ticket, false);
                    }
                    crate::frames::notify(cx);
                }
            },
            cx,
        );
    }

    pub(super) fn hop_back_button(&self, repo: usize, d: &Change, cx: &mut Context<Self>) -> Option<Button> {
        let r = self.repos.get(repo)?;
        r.session.git.as_ref()?;
        let mine = d.pr.as_ref().map(|p| p.author_is_me).unwrap_or(d.local.is_some());
        if !mine {
            return None;
        }
        let from = r.hop.as_ref()?.from.clone();
        Some(
            button("hop-back", format!("Back to {from}"))
                .small()
                .max_w(BRANCH_W)
                .tone(Tone::Warning)
                .tooltip("Return to the branch that was checked out before the hop")
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.stack_op(repo, StackOp::HopBack(from.clone()), cx)
                })),
        )
    }

    pub(super) fn hop_tops(&self, repo: usize, info: &BranchInfo) -> Vec<String> {
        let Some(r) = self.repos.get(repo) else { return Vec::new() };
        let mine = info.pr.as_ref().is_none_or(|p| p.author_is_me);
        if r.session.git.is_none() || r.hop.is_some() || !mine {
            return Vec::new();
        }
        let Some(infos) = self.home.infos(repo) else { return Vec::new() };
        let tops = tops(&infos, &info.branch);
        if r.branch.as_ref().is_some_and(|b| tops.contains(&b.branch)) {
            return Vec::new();
        }
        tops
    }

    pub(super) fn merge_modal(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Modal> {
        let m = self.running.merge.drawn()?;
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        let pr = c.pr.as_ref().filter(|pr| pr.id == m.id)?;
        let push = self.push_view(m.repo, c);
        if let Some(f) = m.fold.as_ref() {
            return self.fold_modal(m.repo, m, f, t, cx);
        }
        if let Some(s) = m.stack.as_ref() {
            return self.stack_merge_modal(m.repo, s, t, cx);
        }
        let known = self.card_rules();
        let rules = known.as_ref().map(|(rules, _)| &**rules);
        let checks = self.card_checks();
        let auto = auto_merge(rules);
        let queued = auto == Some(AutoMerge::Cancel);
        let offered = self.merge_ways(m.repo);
        let merging = self.own_work(m.repo, m.id, &pr.source_branch);
        let landing: Vec<&str> = c
            .commits
            .iter()
            .filter(|r| !c.commit_unpushed(r, &push))
            .map(|r| r.commit.message.subject.as_str())
            .collect();
        let n = landing.len();
        let (src, dst) = (pr.source_branch.as_str(), pr.destination_branch.as_str());
        let lone = lone_commit(n, &offered);
        let strategy = if lone { MergeStrategy::Squash } else { self.running.merge_strategy };
        let ways = if m.ways.len() > 1 && !lone && !queued { m.ways.clone() } else { Vec::new() };
        let select = (!ways.is_empty()).then(|| {
            let one = |(ix, s): (usize, MergeStrategy)| {
                let on = s == strategy;
                let way = button(("strategy", ix), s.label())
                    .selected(on)
                    .when_tone(on, Tone::Accent)
                    .small()
                    .disabled(merging)
                    .tooltip(match s {
                        MergeStrategy::Squash => "One commit on the parent, with the message below",
                        MergeStrategy::MergeCommit => {
                            "Every commit as it is, plus a merge commit with the message below"
                        }
                        MergeStrategy::FastForward => "Move the parent to the branch tip; no new commit",
                        MergeStrategy::Rebase => "Every commit replayed onto the parent; no merge commit",
                    })
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.running.set_strategy(s, cx)),
                    );
                match offered.contains(&s) {
                    true => way.into_any_element(),
                    // Its words alone, unseen, and nothing to press.
                    false => div()
                        .invisible()
                        .child(button(("no-strategy", ix), s.label()).small().disabled(true))
                        .into_any_element(),
                }
            };
            div().flex().flex_none().items_center().gap_1().children(ways.into_iter().enumerate().map(one))
        });
        let head = merge_head(format!("Merge #{} into {dst}", pr.id), self.merge_reach(m, merging, t, cx));
        // grid: two lines of the small size where the ways stand beside them, whichever is picked.
        let lines = if select.is_some() { 2. } else { 1. };
        let summary = div()
            .flex()
            .items_start()
            .gap_3()
            .line_height(px(LINE))
            .min_h(px(LINE * lines))
            .child(div().flex_1().min_w_0().typeset(t, Role::SmallMuted).child(select::read(if queued {
                "Auto-merge is on. New commits cancel it.".to_string()
            } else {
                merge_summary(strategy, n, src, dst)
            })))
            .children(select);
        let mut card = dialog("merge", DialogWidth::Medium)
            .high(m.high)
            .scrolls(&m.rows)
            .title(head)
            .children(self.running.nothing_merged_line(t))
            .children(c.words.as_ref().map(|w| {
                let says = format!("The new {} waits here for a push. The merge does not send it.", w.what());
                div().typeset(t, Role::Small).text_color(t.warning).child(select::read(says))
            }))
            .child(summary)
            .children(self.merge_graph(m, Vec::new(), t));
        if !queued && strategy != MergeStrategy::FastForward {
            card = card
                .child(div().typeset(t, Role::MetaFaint).child(select::label("Commit message")))
                .child(div().w_full().flex().child(m.subject.clone()))
                .child(div().w_full().flex().child(m.body.clone()));
        }
        if n > 1 {
            const SHOWN: usize = 8;
            let mut list = div().flex().flex_col();
            for subject in landing.iter().take(SHOWN) {
                list = list.child(muted(t, subject.to_string()));
            }
            if n > SHOWN {
                list = list.child(
                    div().typeset(t, Role::BodyMuted).child(select::label(format!("and {} more", n - SHOWN))),
                );
            }
            card = card.child(list);
        }
        if auto == Some(AutoMerge::Schedule) {
            card = card
                .child(muted(t, "New commits cancel auto-merge. The branch and checkout stay as they are."));
            card = card.children(m.keep.then(|| muted(t, stack_merge::stays_later(&m.branch))));
        }
        let moved = m.moved(&self.page_heads());
        let foot = self.why_held(c, moved);
        let wrong = self.card_warnings(c, foot.as_ref().map(|(says, _)| says.as_str()));
        // What is pressed under the lines that follow is drawn with them, so none slides.
        let reads = auto.is_none() && m.after.is_none();
        card = match m.after.as_ref().filter(|_| auto.is_none()) {
            Some(after) => {
                let after = after.as_ref(|after| after.of(strategy));
                card.child(follows(t, &[], after, m.worktree.as_slice(), (&[&m.branch], m), cx))
                    .children(self.merge_tasks_row(m, &[m.id], merging, t, cx))
            }
            None if reads => card.child(unread("merge-reads", &[158.], t)),
            None => card,
        };
        card = card.warns(warnings(wrong, checks.is_none(), t));
        let over = rules.is_some_and(|r| r.over().is_some());
        let stopped = moved.or(checks).map(str::to_string).or_else(|| rules.and_then(MergeRules::stops));
        let unbuilt = self.card_unbuilt().filter(|_| auto.is_none());
        let stopped = stopped.or_else(|| unbuilt.filter(|why| !why.may_go()).map(|why| why.says().into()));
        let stopped = stopped.or(reads.then(|| READS_AFTER.to_string()));
        let foot = foot.or(reads.then(|| (READS_AFTER.to_string(), Tone::Neutral)));
        let confirm = match (over, lone) {
            (true, _) => "Merge over the rules",
            _ if m.again => "Ask again",
            _ if unbuilt.is_some_and(Unbuilt::may_go) => unbuilt::ANYWAY,
            (_, true) => "Merge",
            _ => strategy.verb(),
        };
        // As wide as the widest of what it may say, whichever the host's answer makes it.
        let mut room = vec!["Merge", "Merge over the rules", "Ask again", unbuilt::ANYWAY];
        room.extend(m.ways.iter().map(|s| s.verb()));
        if self.schedules(m.repo) {
            room.extend(["Cancel auto-merge", "Merge when the builds pass"]);
        }
        let card = card
            .why(foot.map(|(says, tone)| (says, tone.color(t))))
            .actions(self.restack_instead(m.repo, pr, cx).filter(|_| stopped.is_some() && !merging))
            .action(leave_card(if queued { "Close" } else { "Cancel" }, merging, cx))
            .action(match auto {
                Some(press) => button(
                    if press == AutoMerge::Cancel { "cancel-auto" } else { "schedule-merge" },
                    if press == AutoMerge::Cancel {
                        "Cancel auto-merge"
                    } else {
                        "Merge when the builds pass"
                    },
                )
                .room_for(room)
                .kbd(super::shortcut("send").unwrap_or_default())
                .kbd_shown(false)
                .primary()
                .when_tone(press == AutoMerge::Cancel, Tone::Danger)
                .disabled_because(moved.or(checks).filter(|_| press == AutoMerge::Schedule))
                .pressed(merging)
                .on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.set_auto_merge(press, strategy, cx)),
                ),
                None => button("confirm-merge", confirm)
                    .room_for(room)
                    .primary()
                    .when_tone(over, Tone::Danger)
                    .disabled_because(stopped)
                    .sends()
                    .pressed(merging)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.submit_merge(cx))),
            });
        Some(merge_window(t, card.draw(t), cx))
    }

    fn merge_graph(&self, m: &MergePreview, says: Vec<(String, bool, AnyElement)>, t: &Theme) -> Option<Div> {
        use super::stacksetup::{LANE, lane};
        let mut full = self.home.stack_chain_at(m.repo, &m.branch);
        // One that merged before neither lands nor stays open.
        full.retain(|i| i.state != murdock_core::stack::BranchState::Merged);
        if full.len() < 2 {
            return None;
        }
        let foot = self.foot_of(m.repo, &m.branch);
        let to = m.lands_to().unwrap_or_else(|| m.branch.clone());
        let reach = full.iter().position(|i| i.branch == to).map_or(full.len(), |i| i + 1);
        let mut says = says;
        let planned = !says.is_empty();
        // Of a stack nothing is known to land before its plan is read.
        let ink = if m.reads_plan() { t.text_placeholder } else { Tone::Accent.color(t) };
        let row = |info: &BranchInfo, lands: bool, up: bool, down: bool, note: Option<AnyElement>| {
            let id = info.pr.as_ref().map(|p| format!("#{}", p.id)).unwrap_or_else(|| "—".to_string());
            let title = info.pr.as_ref().map(|p| p.title.clone()).unwrap_or_else(|| info.title.clone());
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .when(!lands || m.reads_plan(), |d| d.text_color(t.text_muted))
                .child(lane(t.text_placeholder, if lands { ink } else { t.text_placeholder }, up, down))
                .child(
                    div()
                        .w(px(32.)) // grid: a three-digit number and its #
                        .flex_none()
                        .font_family(mono())
                        .typeset(t, Role::Meta)
                        .text_color(if lands { ink } else { t.text_placeholder })
                        .child(select::read(id)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(select::read(title).beside()),
                )
                .children(note)
        };
        let mut landing = Vec::new();
        let mut open = Vec::new();
        for (ix, info) in full.iter().enumerate() {
            let at = says.iter().position(|(b, _, _)| *b == info.branch);
            let (lands, note) = match at {
                Some(at) => {
                    let (_, lands, el) = says.remove(at);
                    (lands, Some(el))
                }
                None => (!planned && ix < reach, None),
            };
            match lands {
                true => landing.push((info, note)),
                false => open.push((info, note)),
            }
        }
        let mut col = div().flex().flex_col().py_1();
        let n_open = open.len();
        open.reverse();
        for (i, (info, note)) in open.into_iter().enumerate() {
            col = col.child(row(info, false, i > 0, true, note));
        }
        if n_open > 0 {
            let said = match n_open {
                1 => "stays open, not merged".to_string(),
                n => format!("{n} stay open, not merged"),
            };
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_1()
                    .child(div().w(px(LANE)).flex_none())
                    .child(div().flex_none().typeset(t, Role::MetaFaint).child(select::read(said)))
                    .child(div().flex_1().border_t_1().border_color(t.border)),
            );
        }
        landing.reverse();
        for (i, (info, note)) in landing.into_iter().enumerate() {
            col = col.child(row(info, true, i > 0 || n_open > 0, true, note));
        }
        col = col.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(lane(t.text_placeholder, t.text_placeholder, true, false))
                .child(
                    div()
                        .debug_selector(|| format!("foot {foot}"))
                        .font_family(mono())
                        .typeset(t, Role::Meta)
                        .text_color(t.text_placeholder)
                        .child(select::read(foot.clone())),
                ),
        );
        Some(col)
    }

    /// Whether the host of `repo` can be asked to merge once the builds pass.
    fn schedules(&self, repo: usize) -> bool {
        self.repos.session(repo).is_some_and(|s| s.forge.kind() == ProviderKind::GitLab)
    }

    fn merge_reach(&self, m: &MergePreview, merging: bool, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let lands = self.home.merge_len(m.repo, m.top.as_ref()?);
        let whole = m.stack.as_ref().is_some_and(|s| s.whole);
        let pick = |id: &'static str, label: String, on: bool, to: bool| {
            button(id, label).small().selected(on).disabled(merging).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    if this.running.merge_whole(to, cx)
                        && let Some(repo) = this.running.merge.as_ref().map(|m| m.repo)
                    {
                        this.plan_stack_merge(repo, cx);
                    }
                },
            ))
        };
        let toggle = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .p(px(2.)) // glyph: the track's inset around its faces
            .rounded_md()
            .border_1()
            .border_color(t.border)
            .child(pick(
                "merge-up-to",
                format!("{} #{}", if m.alone { "Only" } else { "Up to" }, m.id),
                !whole,
                false,
            ))
            .child(pick("merge-whole", format!("Whole stack · {lands}"), whole, true));
        Some(toggle)
    }

    fn merge_tasks_row(
        &self,
        m: &MergePreview,
        landing: &[u64],
        merging: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let tasks = m.tasks.as_ref()?;
        let keys = tasks.keys(Some(landing));
        if keys.is_empty() {
            return None;
        }
        let (label, reading, error) = match &tasks.targets {
            None => (tasks.pick.clone().unwrap_or("Leave as is".into()), true, None),
            Some(Ok(_)) => (tasks.pick.clone().unwrap_or("Leave as is".into()), false, None),
            Some(Err(e)) => ("Leave as is".to_string(), false, Some(e.clone())),
        };
        let (says, tooltip) = match m.stack {
            Some(_) => (
                "When each merges, move the ticked tasks to",
                "Where the tasks each pull request names go in the tracker once it has merged",
            ),
            None => (
                "When merged, move the ticked tasks to",
                "Where the tasks this change names go in the tracker once it has merged",
            ),
        };
        let lines = keys.iter().map(|key| {
            let on = !tasks.skip.contains(key);
            let k = key.clone();
            let line = div()
                .id(gpui::SharedString::from(format!("merge-task-{key}")))
                .flex()
                .items_center()
                .gap_2()
                .type_size(Size::Small)
                .text_color(if on { t.text } else { t.text_muted });
            tick_box(t, line, on, key.clone()).child(key.clone()).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    if !this.ops.any() {
                        this.running.toggle_merge_task(&k, cx);
                    }
                },
            ))
        });
        let row = div()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .typeset(t, Role::SmallMuted)
            .child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(select::read(says)));
        let row = match error {
            None => row.child(
                button("merge-move-tasks", label)
                    .small()
                    .trailing(Icon::Unfolded)
                    .pressed(reading)
                    .disabled(merging || reading)
                    .tooltip(tooltip)
                    .raises()
                    .on_click(
                        cx.listener(|this, _: &ClickEvent, window, cx| this.merge_move_menu(window, cx)),
                    ),
            ),
            Some(e) => row.child(
                div()
                    .id("merge-move-tasks-error")
                    .text_color(Tone::Warning.color(t))
                    .child(select::read("the tracker did not answer").beside())
                    .tip(e),
            ),
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(row)
                .child(div().flex().flex_wrap().gap_x_4().gap_y_1().children(lines)),
        )
    }

    fn stack_merge_modal(
        &self,
        repo: usize,
        s: &StackMerge,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Modal> {
        let lands = s.plan.iter().flatten().flat_map(|p| p.steps.iter().map(|s| (s.pr, s.branch.as_str())));
        let merging = self.turn_of(repo, &s.target).is_some()
            || lands.into_iter().any(|(id, branch)| self.own_work(repo, id, branch));
        let planning = s.plan.is_none();
        let plan = s.plan.as_ref().and_then(|p| p.as_ref().ok());
        let failed = s.plan.as_ref().and_then(|p| p.as_ref().err());
        let (lands, total) = plan.map(|p| (p.steps.len(), p.chain_len())).unwrap_or((0, 0));
        let prs = |n: usize| format!("{n} pull request{}", plural(n));

        let m = self.running.merge.drawn()?;
        let foot = self.foot_of(repo, &m.branch);
        let full = self.home.stack_chain_at(repo, &m.branch).len();
        let trunk = plan.map_or(foot.as_str(), |p| p.trunk.as_str());
        let head = merge_head(format!("Merge the stack into {trunk}"), self.merge_reach(m, merging, t, cx));
        let sentence = match (plan, failed) {
            (None, None) => String::new(),
            (None, Some(e)) => format!("Could not read the stack: {e}"),
            (Some(_), _) if lands == 0 => "Nothing lands yet.".to_string(),
            (Some(p), _) => {
                let how = match p.one_request {
                    true => ", in one merge by the host",
                    false if lands > 1 => ", bottom first",
                    false => "",
                };
                let what = match p.stop.is_none() {
                    true => prs(lands),
                    false => format!("{lands} of {}", prs(total)),
                };
                format!(
                    "Lands {what} on {trunk}{how}. {}",
                    p.promise(s.after.of(m.keep).of(m.remove_worktree))
                )
            }
        };
        let nothing = self.running.nothing_merged_line(t);
        let sentence = match planning {
            true => unread("merge-reads-plan", &[430., 210.], t).into_any_element(),
            false => select::read(sentence).into_any_element(),
        };
        let mut card = dialog("merge", DialogWidth::Medium)
            .high(m.high)
            .scrolls(&m.rows)
            .title(head)
            .children(nothing)
            .child(
                div()
                    .typeset(t, Role::SmallMuted)
                    .line_height(px(LINE))
                    .min_h(px(2. * LINE))
                    .when(failed.is_some(), |says| says.text_color(t.error))
                    .child(sentence),
            );

        let mut says: Vec<(String, bool, AnyElement)> = Vec::new();
        if let Some(p) = plan {
            for step in &p.steps {
                let mut facts = div().flex().items_center().gap_2().flex_none();
                if step.lands.len() > 1 {
                    facts = facts.child(meta(t, format!("{} commits", step.lands.len())));
                }
                if !step.approvers.is_empty() {
                    facts = facts.child(meta(t, select::read(step.approvers.join(", ")).beside()));
                }
                let builds = step.builds_said().map(|(said, at)| (said, build_tone(at)));
                let asked = objection(&step.objectors).map(|said| (said, Tone::Danger));
                facts =
                    facts.children(asked.into_iter().chain(builds).map(|(said, tone)| fact(said, tone, t)));
                says.push((step.branch.clone(), true, facts.into_any_element()));
            }
            // One that does not land shows what a teammate asked of it too.
            let with_asked = |branch: &str, el: Div| {
                let pr = self.info_of(repo, branch).and_then(|i| i.pr.as_ref());
                let asked = pr.and_then(|p| objection(&p.objectors()));
                let row = div().flex().items_center().gap_2().flex_none();
                row.children(asked.map(|said| fact(said, Tone::Danger, t))).child(el).into_any_element()
            };
            if let Some(stop) = &p.stop {
                let el = div()
                    .flex_none()
                    .type_size(Size::Meta)
                    .text_color(Tone::Warning.color(t))
                    .child(select::read(format!("stops here · {}", short_why(&stop.reason()))).beside());
                says.push((stop.branch.clone(), false, with_asked(&stop.branch, el)));
            }
            for w in &p.waiting {
                let el = match &w.why {
                    Some(why) => {
                        meta(t, select::read(format!("waits · {}", short_why(&why.describe()))).beside())
                    }
                    None => meta(t, "waits"),
                };
                says.push((w.branch.clone(), false, with_asked(&w.branch, el)));
            }
        }
        if failed.is_none() {
            card = card.children(self.merge_graph(m, says, t));
            // Of any length, so it stands under the rows, which it would move.
            let note = plan.and_then(|p| p.note.as_ref());
            card = card.children(note.map(|note| {
                let line = div().typeset(t, Role::SmallMuted).line_height(px(LINE));
                line.child(select::read(format!("{note}.")))
            }));
        }
        if planning {
            let lines: Vec<f32> = [196., 164., 188., 144.].into_iter().cycle().take(full + 1).collect();
            card = card.child(unread("merge-reads-after", &lines, t));
            card = card.children(m.tasks.is_some().then(|| unread("merge-reads-tasks", &[320., 86.], t)));
        }
        let first: Vec<String> =
            plan.into_iter().flat_map(|p| p.steps.iter().filter_map(|s| p.before_said(s))).collect();
        if !first.is_empty() || !s.after.goes.tree_stays.effects.is_empty() {
            let landed: Vec<&str> =
                plan.into_iter().flat_map(|p| &p.steps).map(|s| s.branch.as_str()).collect();
            let after = s.after.as_ref(|after| after);
            card = card.child(follows(t, &first, after, &s.trees, (&landed, m), cx));
        }
        if let Some(p) = plan {
            let landing: Vec<u64> = p.steps.iter().map(|s| s.pr).collect();
            if let Some(row) = self.merge_tasks_row(m, &landing, merging, t, cx) {
                card = card.child(row);
            }
        }

        if let Some(p) = plan.filter(|p| !p.settings.is_empty()) {
            let lead = if p.strategies_read {
                "Merge checks and restrictions are on the host:"
            } else {
                "Could not read which merges this repository allows; check:"
            };
            let mut links =
                div().flex().flex_wrap().items_center().gap_1().child(meta(t, select::read(lead)));
            for (ix, (label, url)) in p.settings.iter().enumerate() {
                let url = url.clone();
                links = links.child(
                    button(("merge-rule", ix), *label)
                        .small()
                        .tooltip(url.clone())
                        .on_click(move |_: &ClickEvent, _, cx: &mut gpui::App| cx.open_url(&url)),
                );
            }
            card = card.child(links);
        }

        let why = match (plan.filter(|_| lands == 0), failed) {
            (Some(p), _) => p.stop.as_ref().map(|stop| {
                let pr = self.info_of(repo, &stop.branch).and_then(|i| i.pr.as_ref()).map(|p| p.id);
                let at = pr.map_or(stop.branch.clone(), |id| format!("#{id}"));
                (format!("Stops at {at} · {}", stop.reason()), Tone::Warning.color(t))
            }),
            (None, Some(_)) => Some(("The stack could not be read".to_string(), t.error)),
            (None, None) if planning => Some(("Reading the stack…".to_string(), t.text_muted)),
            (None, None) => None,
        };
        let stopped = why.as_ref().map(|(says, _)| says.clone());
        let unbuilt = plan.and_then(MergePlan::unbuilt_said);
        let anyway = unbuilt.is_some();
        let why = why.or(unbuilt.map(|says| (says, Tone::Warning.color(t))));
        let again = m.again;
        let label = match (plan, lands) {
            _ if again => "Ask again".to_string(),
            _ if anyway => unbuilt::ANYWAY.to_string(),
            (Some(p), n) if n == total && p.stop.is_none() && n > 1 => format!("Merge all {n} PRs"),
            (Some(_), 1) => "Merge 1 PR".to_string(),
            (Some(_), n) if n > 0 && n < total => format!("Merge {n} PRs"),
            _ => "Merge".to_string(),
        };
        let all = full.max(total);
        let room =
            ["Merge".into(), "Ask again".into(), unbuilt::ANYWAY.into(), format!("Merge all {all} PRs")];
        let clash = plan.and_then(|p| p.stop.as_ref()).filter(|_| lands == 0 && !merging);
        let card = card
            .why(why)
            .actions(clash.and_then(|stop| {
                let pr = self.info_of(repo, &stop.branch)?.pr.as_ref()?;
                self.restack_instead(repo, pr, cx)
            }))
            .action(leave_card("Cancel", merging, cx))
            .action(
                self.split(
                    "merge-split",
                    button("confirm-merge", label)
                        .room_for(room)
                        .primary()
                        .sends()
                        .pressed(merging)
                        .disabled(lands == 0)
                        .disabled_because(stopped)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.submit_merge(cx))),
                    self.merge_picks(repo, &s.target, trunk, false),
                    merging,
                    cx,
                )
                .0,
            );
        Some(merge_window(t, card.draw(t), cx))
    }

    fn merge_picks(&self, repo: usize, target: &str, trunk: &str, folding: bool) -> Vec<super::split::Pick> {
        use super::split::Pick;
        let Some((parent, pr)) = self.home.fold_parent(repo, target) else { return Vec::new() };
        let this = self.info_of(repo, target).and_then(|i| i.pr.as_ref()).map(|p| p.id);
        let one = match this {
            Some(id) => format!("Fold #{id}"),
            None => "Fold this one".to_string(),
        };
        let into = match pr {
            Some(id) => format!("{parent} (#{id})"),
            None => parent.clone(),
        };
        match folding {
            false => vec![Pick::new(
                format!("{one} into {into}"),
                format!("Fold its commits into {parent}: one change, one pull request; this one closes"),
                Icon::Merge,
                |this, _, cx| this.pick_fold(cx),
            )],
            true if !self.stack_merges_on(repo) => Vec::new(),
            true => vec![Pick::new(
                format!("Merge the stack into {trunk}"),
                "Land this pull request and the ones under it, bottom first",
                Icon::Merge,
                |this, _, cx| this.running.pick_stack(cx),
            )],
        }
    }

    fn fold_modal(
        &self,
        repo: usize,
        m: &MergePreview,
        f: &FoldPreview,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Modal> {
        let target = m.stack.as_ref()?.target.clone();
        let (parent, _) = self.home.fold_parent(repo, &target)?;
        let acting = self.own_work(repo, m.id, &target) || self.turn_of(repo, &parent).is_some();
        let planning = f.plan.is_none();
        let plan = f.plan.as_ref().and_then(|p| p.as_ref().ok());
        let failed = f.plan.as_ref().and_then(|p| p.as_ref().err());
        let trunk = self.foot_of(repo, &target);
        let head = div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(select::read(format!("Fold #{} into {parent}", m.id))),
            )
            .child(meta(
                t,
                match plan.map(|p| &p.shape) {
                    Some(FoldShape::Append) => "keeps the commits",
                    _ => "one commit",
                },
            ));
        let first = failed.and_then(|e| e.downcast_ref::<OpenTwice>());
        let failed = failed.map(|e| murdock_core::notice::plain_sentence(&format!("{e:#}")));
        let sentence = match (plan, first) {
            (Some(p), _) => p.sums_up(),
            (None, Some(first)) => first.why(),
            (None, None) => failed.clone().unwrap_or_else(|| "Reading what would fold…".to_string()),
        };
        let stuck = failed.is_some() && first.is_none();
        let sentence = div()
            .typeset(t, Role::SmallMuted)
            .when(stuck, |d| d.text_color(t.error))
            .child(select::read(sentence));
        let mut card = dialog("fold", DialogWidth::Medium).high(m.high).title(head).child(sentence);
        if planning {
            card = card.child(unread("fold-unread", &[320., 260., 200.], t));
        }
        if let Some(OpenTwice { run, .. }) = first {
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .typeset(t, Role::SmallMuted)
                            .child(select::read("First run this. It changes no file there.")),
                    )
                    .child(super::flowcard::to_run(t, "fold-first", run)),
            );
        }
        if let Some(p) = plan {
            if matches!(p.shape, FoldShape::Squash { .. }) {
                card = card
                    .child(div().w_full().flex().child(m.subject.clone()))
                    .child(div().w_full().flex().child(m.body.clone()));
            }
            let mut list = div().flex().flex_col();
            for subject in &p.commits {
                list = list.child(muted(t, subject.clone()));
            }
            card = card.child(list);
            let does = p.plain().into_iter().map(select::read);
            card = card.child(div().flex().flex_col().typeset(t, Role::Small).children(does));
        }
        let card = card
            .action(leave_card("Cancel", acting, cx))
            .action(
                self.split(
                    "merge-split",
                    button("confirm-fold", format!("Fold into {parent}"))
                        .primary()
                        .max_w(BRANCH_W)
                        .tone(Tone::Accent)
                        .sends()
                        .pressed(acting || planning)
                        .disabled(plan.is_none())
                        .disabled_because(failed)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.submit_merge(cx))),
                    self.merge_picks(repo, &target, &trunk, true),
                    acting,
                    cx,
                )
                .0,
            )
            .draw(t);
        Some(merge_window(t, card, cx))
    }
}

impl super::state::OnScreen {
    pub(super) fn patch_local_parent(&mut self, branch: &str, onto: &str) {
        if let Some(Load::Ready(c)) = self.detail.as_mut().map(|d| &mut d.state)
            && let Some(l) = c.local.as_mut().filter(|l| l.branch == branch)
        {
            l.parent = Some(onto.to_string());
        }
    }
}

impl super::state::Running {
    pub(super) fn set_strategy(&mut self, strategy: MergeStrategy, cx: &mut Context<Main>) {
        self.merge_strategy = strategy;
        crate::frames::notify(cx);
    }

    pub(super) fn pick_stack(&mut self, cx: &mut Context<Main>) {
        if let Some(m) = self.merge.as_mut() {
            m.fold = None;
        }
        crate::frames::notify(cx);
    }

    pub(super) fn merge_whole(&mut self, whole: bool, cx: &mut Context<Main>) -> bool {
        let Some(m) = self.merge.as_mut() else { return false };
        if m.top.is_none() {
            return false;
        }
        m.fold = None;
        let alone = m.alone;
        match m.stack.as_mut() {
            Some(s) if s.whole == whole => return false,
            Some(_) if !whole && alone => m.stack = None,
            Some(s) => {
                s.whole = whole;
                s.plan = None;
            }
            None if whole => {
                let target = m.branch.clone();
                m.stack = Some(StackMerge::unread(&target, true))
            }
            None => return false,
        }
        crate::frames::notify(cx);
        m.stack.is_some()
    }

    fn nothing_merged_line(&self, t: &Theme) -> Option<Div> {
        let card = self.merge.drawn()?;
        let of = |(repo, pr, _): &&(usize, u64, String)| (*repo, *pr) == (card.repo, card.id);
        let (.., says) = self.nothing_merged.as_ref().filter(of)?;
        let line = div().type_size(Size::Small).text_color(Tone::Warning.color(t));
        Some(line.child(select::read(says.clone())))
    }

    pub(super) fn close_merge_preview(&mut self, cx: &mut Context<Main>) {
        self.merge.shut();
        self.nothing_merged = None;
        crate::frames::notify(cx);
    }
}

impl super::state::Home {
    pub(super) fn merge_len(&self, repo: usize, target: &str) -> usize {
        self.infos(repo).map_or(1, |infos| stack_merge::chain(&infos, target).len().max(1))
    }

    pub(super) fn whole_stack(&self, repo: usize, branch: &str) -> Vec<String> {
        let Some(infos) = self.infos(repo) else { return vec![branch.to_string()] };
        stack_merge::whole(&infos, branch)
    }

    pub(super) fn fold_parent(&self, repo: usize, target: &str) -> Option<(String, Option<u64>)> {
        offers::fold_parent(&self.branches(repo)?, target)
    }
}

#[cfg(test)]
mod merge_still;

#[cfg(test)]
mod lone_commit_tests {
    use super::*;

    #[test]
    fn one_commit_is_not_a_choice_where_it_can_be_squashed() {
        let both = [MergeStrategy::Squash, MergeStrategy::MergeCommit];
        assert!(lone_commit(1, &both));
        assert!(!lone_commit(2, &both), "two commits are a real choice");
        assert!(!lone_commit(1, &[MergeStrategy::MergeCommit]), "the host's own pick stands");
    }
}

/// A merge the host takes and makes later, end to end on a window: it is kept, said once in the
/// colour of a warning, looked at again, and followed up once when the host shows it merged.
#[cfg(test)]
pub(super) mod asked_merge_wiring {
    use super::super::{DetailKey, Load, Main, Repo, line_written_on::git};
    use super::{MergeAsked, Pressed};
    use crate::app::Read;
    use gpui::{TestAppContext, VisualTestContext};
    use murdock_core::forge::{Forge, MergeRequest, PrState, ProviderKind, cache::Cached, fake::FakeForge};
    use murdock_core::git::Git;
    use murdock_core::session::Session;
    use std::sync::Arc;

    pub(in crate::app) fn window(
        cx: &mut TestAppContext,
    ) -> (gpui::Entity<Main>, &mut VisualTestContext, Arc<FakeForge>, u64, tempfile::TempDir) {
        cx.update(crate::field::init);
        let (main, cx): (_, &mut VisualTestContext) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q", "-b", "main"], "");
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        let id = fake.open_as("ann", "feat", "main");
        let forge: Arc<dyn Forge> = Arc::new(Cached::new(fake.clone()));
        let session = Session::over(Git::open(dir.path()).unwrap(), forge).unwrap();
        main.update(cx, |m, _| {
            m.repos.push(Repo { read: Read::held(Load::Ready(Vec::new())), ..Repo::of(Arc::new(session)) });
        });
        (main, cx, fake, id, dir)
    }

    pub(in crate::app) fn merge(m: &mut Main, id: u64, cx: &mut gpui::Context<Main>) {
        press(m, id, false, cx);
    }

    fn press(m: &mut Main, id: u64, again: bool, cx: &mut gpui::Context<Main>) {
        let forge = &m.repos[0].session.forge;
        forge.invalidate_pr(id);
        let head = forge.get_pr(id).unwrap().source_commit.or_else(|| Some("a".repeat(40)));
        let asked = MergeAsked {
            into: "main".into(),
            req: MergeRequest { head, ..MergeRequest::default() },
            shown: None,
            over_rules_told: true,
            again,
            agreed: None,
        };
        m.merge_pr(0, id, asked, None, cx);
    }

    /// `main` and `feat` here and on an origin.
    pub(in crate::app) fn pushed(dir: &tempfile::TempDir) -> Git {
        let git = stacked_here(dir, &["feat"]);
        let bare = dir.path().join("origin.git");
        let sh = |args: &[&str]| self::git(dir.path(), args, "");
        sh(&["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
        sh(&["remote", "add", "origin", bare.to_str().unwrap()]);
        sh(&["push", "-q", "origin", "main", "feat"]);
        git
    }

    /// The page a merge was pressed on stays open and says that it merged, and one that did not merge stays as it was.
    #[gpui::test]
    fn a_merge_leaves_its_page_open(cx: &mut TestAppContext) {
        for refused in [false, true] {
            let (main, cx, fake, id, dir) = crate::app::detail::read::follows_writes::page_up(cx);
            let git = pushed(&dir);
            fake.moves_refs(&dir.path().join("origin.git"));
            fake.set_source_commit("feat", &git.rev_parse("feat").unwrap());
            fake.set_draft("feat", false);
            fake.require("");
            if refused {
                fake.refuse_next("merge", 1, "no");
            }
            main.update(cx, |m, cx| {
                merge(m, id, cx);
                assert!(m.merging(0, id), "its page says so");
                assert_eq!(m.reading.detail_key, Some(DetailKey::Pr { repo: 0, id }), "on its way");
            });
            cx.run_until_parked();
            main.update(cx, |m, _| {
                assert!(!m.merging(0, id));
                assert_eq!(m.reading.detail_key, Some(DetailKey::Pr { repo: 0, id }), "refused: {refused}");
                let page = match m.reading.detail() {
                    Some(Load::Ready(page)) => page,
                    Some(Load::Failed(why)) => panic!("{why}"),
                    _ => panic!("the page is not read"),
                };
                let state = if refused { PrState::Open } else { PrState::Merged };
                let told: Vec<_> = m.history.activity.iter().map(|a| &a.text).collect();
                assert_eq!(page.pr.as_ref().unwrap().state, state, "{told:?}");
            });
        }
    }

    /// The tick that deletes the branch: off, the branch stays here and on the host after the merge and the sync behind
    /// it, and the next window opens with it off.
    #[gpui::test]
    fn a_branch_that_is_not_ticked_stays_and_the_tick_is_remembered(cx: &mut TestAppContext) {
        for keep in [false, true] {
            let (main, cx, fake, id, dir) = crate::app::detail::read::follows_writes::page_up(cx);
            let git = pushed(&dir);
            sh_main(&dir);
            fake.moves_refs(&dir.path().join("origin.git"));
            fake.set_source_commit("feat", &git.rev_parse("feat").unwrap());
            fake.set_draft("feat", false);
            fake.require("");
            main.update(cx, |m, cx| {
                m.repos[0].session.forge.invalidate_pr(id);
                m.reload_detail(cx);
            });
            cx.run_until_parked();
            main.update(cx, |m, cx| m.open_merge(false, cx));
            cx.run_until_parked();
            let press = |cx: &mut VisualTestContext, what: &'static str| {
                let at = cx.debug_bounds(what).unwrap_or_else(|| panic!("no {what}")).center();
                cx.simulate_click(at, gpui::Modifiers::none());
                cx.run_until_parked();
            };
            if keep {
                press(cx, "merge-delete-branches");
            }
            press(cx, "button confirm-merge");
            assert_eq!(fake.get_pr(id).unwrap().state, PrState::Merged);
            assert_eq!(git.branch_exists("feat"), keep, "here");
            assert_eq!(git.remote_heads("origin", &["feat"]).unwrap().contains_key("feat"), keep, "there");
            let picks = main.read_with(cx, |m, _| m.repos[0].session.merge_picks.lock().unwrap().clone());
            assert_eq!(picks.keep_branches, keep.then_some(true));
        }
    }

    /// The tick that takes a worktree along is off until somebody ticks it: the folder stays with its branch, and the
    /// next window opens with it as it was left.
    #[gpui::test]
    fn a_worktree_goes_only_where_it_is_ticked(cx: &mut TestAppContext) {
        for takes in [false, true] {
            let (main, cx, fake, id, dir) = crate::app::detail::read::follows_writes::page_up(cx);
            let git = pushed(&dir);
            sh_main(&dir);
            let tree = dir.path().join("tree-feat");
            self::git(dir.path(), &["worktree", "add", "-q", tree.to_str().unwrap(), "feat"], "");
            fake.moves_refs(&dir.path().join("origin.git"));
            fake.set_source_commit("feat", &git.rev_parse("feat").unwrap());
            fake.set_draft("feat", false);
            fake.require("");
            main.update(cx, |m, cx| {
                m.repos[0].session.forge.invalidate_pr(id);
                m.reload_detail(cx);
            });
            cx.run_until_parked();
            main.update(cx, |m, cx| m.open_merge(false, cx));
            cx.run_until_parked();
            let press = |cx: &mut VisualTestContext, what: &'static str| {
                let at = cx.debug_bounds(what).unwrap_or_else(|| panic!("no {what}")).center();
                cx.simulate_click(at, gpui::Modifiers::none());
                cx.run_until_parked();
            };
            assert!(!main.read_with(cx, |m, _| m.running.merge.as_ref().unwrap().remove_worktree));
            if takes {
                press(cx, "merge-remove-worktree");
            }
            press(cx, "button confirm-merge");
            assert_eq!(fake.get_pr(id).unwrap().state, PrState::Merged);
            let said: Vec<String> =
                main.read_with(cx, |m, _| m.history.activity.iter().map(|a| a.text.to_string()).collect());
            assert_eq!((tree.exists(), git.branch_exists("feat")), (!takes, !takes), "{said:?}");
            assert!(!git.remote_heads("origin", &["feat"]).unwrap().contains_key("feat"), "there it goes");
            let picks = main.read_with(cx, |m, _| m.repos[0].session.merge_picks.lock().unwrap().clone());
            assert_eq!(picks.remove_worktree, takes.then_some(true));
        }
    }

    fn sh_main(dir: &tempfile::TempDir) {
        self::git(dir.path(), &["checkout", "-q", "main"], "");
    }

    /// A merge that waits for another write to end is on its way too: nothing offers a second one, or Decline.
    #[gpui::test]
    fn a_merge_that_waits_is_not_offered_again(cx: &mut TestAppContext) {
        use crate::app::menu::{MenuAct, MenuFor};
        use crate::app::runner::{OpKind, OpSpec};
        let (main, cx, fake, id, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        fake.set_draft("feat", false);
        fake.require("");
        main.update(cx, |m, cx| {
            m.settings = None;
            let offers = |m: &Main| {
                let acts = m.menu_items(MenuFor::Change).into_iter().map(|(_, act)| act);
                acts.filter(|a| matches!(a, MenuAct::MergePreview | MenuAct::Decline { .. })).count()
            };
            let pr = m.repos[0].session.forge.get_pr(id).unwrap();
            for listed in [false, true] {
                let row = murdock_core::stack::of_pull_request(&pr, "main");
                let rows = if listed { vec![row] } else { Vec::new() };
                crate::app::detail::read::follows_writes::lists(m, rows, Some(pr.clone()));
                assert!(offers(m) > 0, "listed: {listed}");
                let other =
                    OpSpec { kind: OpKind::Act, ..OpSpec::on_pr(0, id + 1, "decline", "declining another") };
                let held = m.ops.start(other, std::time::Instant::now()).unwrap();
                merge(m, id, cx);
                assert!(!m.running.queue.is_empty() && m.merging(0, id), "it waits");
                assert_eq!(offers(m), 0, "listed: {listed}");
                m.open_merge_preview(cx);
                assert!(m.running.merge.is_none(), "no second card");
                m.running.queue.clear();
                m.ops.finish(held);
            }
        });
    }

    fn said(m: &Main, words: &str) -> usize {
        m.history.activity.iter().filter(|a| a.text.contains(words)).count()
    }

    /// A merge from the window keeps a base, here and on the host, whether what follows it was read by the press or not,
    /// and the card says so.
    #[gpui::test]
    fn a_merge_keeps_a_base(cx: &mut TestAppContext) {
        use murdock_core::forge::{MergeStrategy, fake::opens};
        for read in [true, false] {
            let (main, cx, fake, _, dir) = window(cx);
            let at = dir.path();
            let bare = at.join("origin.git");
            git(
                at,
                &[
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@example.com",
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    "first",
                ],
                "",
            );
            git(at, &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()], "");
            git(at, &["remote", "add", "origin", bare.to_str().unwrap()], "");
            git(at, &["checkout", "-q", "-b", "develop"], "");
            git(
                at,
                &[
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@example.com",
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    "on develop",
                ],
                "",
            );
            git(at, &["push", "-q", "origin", "main", "develop"], "");
            git(at, &["checkout", "-q", "main"], "");
            fake.moves_refs(&bare);
            for old in ["old-a", "old-b"] {
                fake.create_pr(&opens(old, "develop")).unwrap();
                fake.set_state(old, PrState::Merged);
            }
            let id = fake.create_pr(&opens("develop", "main")).unwrap().id;
            let here = Git::open(at).unwrap();
            fake.set_source_commit("develop", &here.rev_parse("develop").unwrap());
            main.update(cx, |m, cx| {
                let session = m.repos[0].session.clone();
                session.forge.invalidate_pr(id);
                let agreed = read.then(|| {
                    let follows = super::Follows::read(&session, None, "develop", (false, true), None);
                    let after = follows.of(false).of(MergeStrategy::Squash).of(false).clone();
                    let says = "develop stays, because others build on it".to_string();
                    assert!(after.notes.contains(&says), "{after:?}");
                    after.agreed
                });
                let req = MergeRequest { head: here.rev_parse("develop").ok(), ..MergeRequest::default() };
                let into = "main".into();
                let asked =
                    MergeAsked { into, req, shown: None, over_rules_told: true, again: false, agreed };
                m.merge_pr(0, id, asked, None, cx);
            });
            cx.run_until_parked();
            assert_eq!(fake.get_pr(id).unwrap().state, PrState::Merged, "it merged");
            let there = here.remote_heads("origin", &["develop"]).unwrap();
            assert!(there.contains_key("develop"), "read {read}: on the host");
            assert!(here.branch_exists("develop"), "read {read}: here");
        }
    }

    /// Ctrl+Enter folds, as its button says, with the keyboard in a field or on another button. While the button is
    /// off it does nothing.
    #[test]
    fn ctrl_enter_folds() {
        crate::app::keyboard::tests::as_the_window(folds_by_key);
    }

    fn folds_by_key(cx: &mut TestAppContext) {
        use super::{FoldPlan, FoldPreview, FoldShape, OpenTwice, StackMerge};
        use crate::held::tests::{SENDS, down, up};
        use murdock_core::stack::of_pull_request;
        let (main, cx, fake, _, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        fake.set_draft("feat", false);
        let over = fake.open_as("ann", "over", "feat");
        let plan = FoldPlan {
            branch: "over".into(),
            parent: "feat".into(),
            tip: "a".repeat(40),
            parent_tip: "b".repeat(40),
            pr: None,
            parent_pr: None,
            commits: vec!["One".into()],
            shape: FoldShape::Squash { onto: "c".repeat(40) },
            message: murdock_core::git::CommitMessage { subject: "One".into(), body: String::new() },
            children: Vec::new(),
            checked_out: false,
            deeds: Vec::new(),
            approvals: 0,
            moves: vec![murdock_core::stack::fold::Moved {
                branch: "feat".into(),
                pr: None,
                onto: "main".into(),
                tip: "b".repeat(40),
                over: None,
                pushed: false,
            }],
            puts_back: Vec::new(),
            news: Vec::new(),
            words: Vec::new(),
            link: None,
            followed: Vec::new(),
            drops: Vec::new(),
            deleted: false,
        };
        let begun = |cx: &mut VisualTestContext| {
            main.read_with(cx, |m, _| m.history.activity.iter().filter(|a| a.text.contains("olding")).count())
        };
        for (at, in_field) in [true, false].into_iter().enumerate() {
            main.update(cx, |m, cx| {
                m.settings = None;
                m.cards.close_card(cx);
                let mut infos = vec![
                    of_pull_request(&fake.pr("feat"), "main"),
                    of_pull_request(&fake.get_pr(over).unwrap(), "main"),
                ];
                infos[1].stacked = true;
                m.repos[0].read = Read::held(Load::Ready(infos));
                m.nav.place = crate::app::selector::Place::repo(0);
                m.home.top = vec![0];
                m.reread_list();
                m.open_merge_preview(cx);
                let card = m.running.merge.as_mut().expect("the card");
                let stack = StackMerge::unread("over", false);
                (card.stack, card.fold) = (Some(stack), Some(FoldPreview { plan: None }));
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            let mut still =
                crate::app::keyboard::tests::Still::of(&["button confirm-fold", "button cancel-merge"]);
            still.holds(cx, "as it opens");
            down(cx, SENDS, false);
            up(cx, "enter");
            cx.run_until_parked();
            assert!(main.read_with(cx, |m, _| m.running.merge.is_some()), "the button is still off");
            assert_eq!(begun(cx), at);
            // It said to run something first: back in the window, it looks again.
            main.update(cx, |m, cx| {
                let first = OpenTwice { parent: "feat".into(), run: "git switch".into() };
                m.running.merge.as_mut().unwrap().fold = Some(FoldPreview { plan: Some(Err(first.into())) });
                m.window_turned(true, cx);
            });
            cx.run_until_parked();
            still.holds(cx, "with a command to run first");
            main.read_with(cx, |m, _| {
                let plan = m.running.merge.as_ref().unwrap().fold.as_ref().unwrap().plan.as_ref().unwrap();
                assert!(plan.as_ref().err().is_none_or(|e| !e.is::<OpenTwice>()), "it says the same still");
            });
            main.update(cx, |m, cx| {
                let card = m.running.merge.as_mut().unwrap();
                card.fold = Some(FoldPreview { plan: Some(Ok(plan.clone())) });
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            still.holds(cx, "with its plan");
            main.update_in(cx, |m, window, cx| {
                let title = m.running.merge.as_ref().unwrap().subject.read(cx).focus_handle.clone();
                window.focus(&title, cx);
            });
            if !in_field {
                cx.simulate_keystrokes("tab tab");
            }
            cx.run_until_parked();
            down(cx, SENDS, false);
            up(cx, "enter");
            assert!(
                main.read_with(cx, |m, _| m.running.merge.is_none()),
                "it folds (in a field: {in_field})"
            );
            cx.run_until_parked();
            assert_eq!(begun(cx), at + 1);
        }
    }

    /// The card draws the base under a stack that goes into one, and not trunk.
    #[gpui::test]
    fn a_stack_is_drawn_on_the_branch_it_goes_into(cx: &mut TestAppContext) {
        use murdock_core::stack::of_pull_request;
        let (main, cx, fake, ..) = crate::app::detail::read::follows_writes::page_up(cx);
        fake.set_draft("feat", false);
        let feat = fake.pr("feat").id;
        fake.open_as("ann", "over", "feat");
        for into in ["test", "main"] {
            fake.update_pr_destination(feat, into).unwrap();
            let mut infos = ["feat", "over"].map(|b| of_pull_request(&fake.pr(b), "main")).to_vec();
            infos[1].stacked = true;
            main.update(cx, |m, cx| {
                m.settings = None;
                m.repos[0].read = Read::held(Load::Ready(infos));
                m.nav.place = crate::app::selector::Place::repo(0);
                m.home.top = vec![0];
                m.reread_list();
                assert_eq!(m.foot_of(0, "over"), into);
                m.running.merge.shut();
                m.open_merge_preview(cx);
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            let drawn = ["foot test", "foot main"].map(|foot| cx.debug_bounds(foot).is_some());
            assert_eq!(drawn, [into == "test", into == "main"]);
        }
    }

    /// The parent merges while the card is up: a card that is not drawn would hold every key of the page.
    #[gpui::test]
    fn the_fold_card_goes_with_the_parent_it_folds_into(cx: &mut TestAppContext) {
        use super::{FoldPreview, StackMerge};
        use murdock_core::stack::of_pull_request;
        let (main, cx, fake, _, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        fake.set_draft("feat", false);
        let over = fake.open_as("ann", "over", "feat");
        let mut infos = ["feat", "over"].map(|b| of_pull_request(&fake.pr(b), "main")).to_vec();
        infos[1].stacked = true;
        main.update(cx, |m, cx| {
            m.settings = None;
            m.repos[0].read = Read::held(Load::Ready(infos.clone()));
            m.nav.place = crate::app::selector::Place::repo(0);
            m.home.top = vec![0];
            m.reread_list();
            m.open_merge_preview(cx);
            let card = m.running.merge.as_mut().expect("the card");
            let stack = StackMerge::unread("over", false);
            (card.stack, card.fold) = (Some(stack), Some(FoldPreview { plan: None }));
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("button confirm-fold").is_some(), "the card is up");
        fake.update_pr_destination(over, "main").unwrap();
        main.update(cx, |m, cx| {
            m.repos[0].read = Read::held(Load::Ready(vec![of_pull_request(&fake.pr("over"), "main")]));
            m.reread_list();
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        main.read_with(cx, |m, _| {
            assert!(m.running.merge.is_none());
            assert_eq!(said(m, "nothing left to fold"), 1);
        });
    }

    /// A commit made here while the card of one pull request is up would not be in the merge: Merge goes off and
    /// says why. A branch that was brought to the commit that merges holds nothing up.
    #[gpui::test]
    fn the_card_of_one_pull_request_notices_a_commit_made_here(cx: &mut TestAppContext) {
        use crate::app::state::RulesHeld;
        use murdock_core::forge::rules::Answer;
        let (main, cx, fake, id, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        let sha = |at: &str| at.repeat(40);
        fake.set_draft("feat", false);
        fake.set_source_commit("feat", &sha("a"));
        fake.require("");
        let forge = main.read_with(cx, |m, _| m.repos.session(0).unwrap().forge.clone());
        forge.invalidate_pr(id);
        let row = |here: &str| {
            let mut row = murdock_core::stack::of_pull_request(&forge.get_pr(id).unwrap(), "main");
            row.facts.head = Some(sha(here));
            row
        };
        // Where it is here as the card opens and at the press, and whether that merges.
        // With no row nothing says where it is: Merge waits until that was read.
        for (opened, pressed, merges) in
            [("a", "b", false), ("b", "c", false), ("b", "a", true), ("", "b", false), ("", "a", false)]
        {
            main.update(cx, |m, cx| {
                m.settings = None;
                let rows = if opened.is_empty() { vec![] } else { vec![row(opened)] };
                m.repos[0].read = Read::held(Load::Ready(rows));
                m.home.top = vec![0];
                m.rebuild_list();
                let mut page = crate::change::tests::pr_change(Vec::new());
                page.pr = Some(forge.get_pr(id).unwrap());
                m.deliver(&DetailKey::Pr { repo: 0, id }, Ok(page), cx);
                m.running.merge.shut();
                m.open_merge_preview(cx);
                let mut held = RulesHeld::default();
                held.settle(Answer::ask(&*fake, id).1, None, &*fake);
                m.reading.rules = vec![((0, id), held)];
                let session = m.repos[0].session.clone();
                let after = super::Follows::read(&session, None, "feat", (false, true), None);
                m.running.merge.as_mut().unwrap().after = Some(after);
                m.repos[0].read = Read::held(Load::Ready(vec![row(pressed)]));
                m.rebuild_list();
                assert!(m.card_checks().is_none(), "the host is heard");
                let says = m.running.merge.as_ref().unwrap().moved(&m.page_heads());
                assert_eq!(says.is_none(), merges, "{opened} to {pressed}: {says:?}");
                m.submit_merge(cx);
                assert_eq!(m.running.merge.is_none(), merges, "{opened} to {pressed}");
            });
            cx.run_until_parked();
        }
    }

    /// The newest commit has no build and one before it had: Merge goes off and says so. Three minutes on it reads
    /// "Merge anyway", and merges.
    #[gpui::test]
    fn the_card_stops_at_a_commit_without_a_build_and_later_lets_a_person_go_on(cx: &mut TestAppContext) {
        use murdock_core::forge::{Build, BuildState, unbuilt::Unbuilt};
        let (main, cx, fake, id, dir) = crate::app::detail::read::follows_writes::page_up(cx);
        let head = "a".repeat(40);
        fake.set_draft("feat", false);
        fake.set_source_commit("feat", &head);
        fake.require("");
        fake.set_builds(id, vec![Build::new("ci", BuildState::Passed)]);
        fake.newest_has_no_build(id, true);
        let open = |cx: &mut VisualTestContext| {
            main.update(cx, |m, cx| {
                let forge = m.repos.session(0).unwrap().forge.clone();
                forge.invalidate_pr(id);
                let pr = forge.get_pr(id).unwrap();
                let mut row = murdock_core::stack::of_pull_request(&pr, "main");
                row.facts.head = None;
                m.repos[0].read = Read::held(Load::Ready(vec![row]));
                m.home.top = vec![0];
                m.rebuild_list();
                let mut page = crate::change::tests::pr_change(Vec::new());
                (page.builds, page.unbuilt) =
                    m.repos.session(0).unwrap().newest_builds(&pr, forge.builds(id)).unwrap();
                page.pr = Some(pr);
                m.deliver(&DetailKey::Pr { repo: 0, id }, Ok(page), cx);
                m.running.merge.shut();
                m.reading.rules = Vec::new();
                m.open_merge_preview(cx);
            });
            cx.run_until_parked();
        };
        let page_says = |m: &Main| {
            let Some(Load::Ready(c)) = m.reading.detail() else { panic!("the page") };
            assert!(c.builds.is_empty(), "none of the commit before");
            m.verdict_of(c).unwrap().says
        };
        let why = |m: &Main| {
            let Some(Load::Ready(c)) = m.reading.detail() else { panic!("the page") };
            m.why_held(c, None).map(|(says, _)| says).unwrap_or_default()
        };
        open(cx);
        main.update(cx, |m, cx| {
            assert_eq!(m.card_unbuilt(), Some(Unbuilt::Soon));
            assert_eq!(why(m), "No build yet for the newest commit");
            assert_eq!(page_says(m), why(m));
            m.submit_merge(cx);
            assert!(m.running.merge.is_some(), "the card stays");
        });
        cx.run_until_parked();
        assert_eq!(fake.calls("merge"), 0);

        let seen = murdock_core::brand::repo_dir(&dir.path().join(".git")).join("unbuilt-seen.json");
        let mut all: Vec<(String, u64)> = serde_json::from_slice(&std::fs::read(&seen).unwrap()).unwrap();
        all.iter_mut().for_each(|(_, at)| *at -= 180);
        std::fs::write(&seen, serde_json::to_vec(&all).unwrap()).unwrap();
        fake.require("approvals=1;bypass");
        open(cx);
        main.update(cx, |m, _| {
            let says = why(m);
            assert!(
                says.contains("approval") && says.ends_with(Unbuilt::Quiet.says()),
                "one press, both read: {says}"
            );
        });
        fake.require("");
        open(cx);
        main.update(cx, |m, cx| {
            assert_eq!(m.card_unbuilt(), Some(Unbuilt::Quiet));
            assert_eq!(why(m), "No build yet for the newest commit, 3 minutes after the push");
            assert_eq!(page_says(m), why(m));
            m.submit_merge(cx);
        });
        cx.run_until_parked();
        assert_eq!(fake.calls("merge"), 1);
    }

    #[gpui::test]
    fn a_merge_not_known_yet_is_kept_and_followed_up_once_when_it_lands(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = window(cx);
        fake.set_source_commit("feat", &"a".repeat(40));
        fake.refuse_next("merge", 1, "later never");
        main.update(cx, |m, cx| {
            m.reading.detail_key = Some(DetailKey::Pr { repo: 0, id });
            merge(m, id, cx)
        });
        cx.run_until_parked();
        main.update(cx, |m, _| {
            assert_eq!(m.cards.asked.len(), 1, "the asked merge is kept");
            let last = m.history.activity.last().expect("one line");
            assert!(last.waits && !last.failed, "{}", last.text);
            assert!(
                last.text.starts_with(&format!("#{id}: not known yet whether it merged")),
                "{}",
                last.text
            );
            assert_eq!(said(m, "may still merge"), 0, "the sentence is the card's alone");
            assert!(m.notices.toasts.is_empty(), "nothing failed: no toast");
            let card = m.cards.flow_card.as_ref().expect("the card is up");
            assert!(card.waits().is_some_and(|says| says.ends_with("may still merge.")));
        });
        assert_eq!(fake.calls("merge"), 1);

        // The card closed and Merge pressed again while the host has it: nothing is sent, and the new
        // card says the same.
        let writes = fake.writes();
        main.update(cx, |m, cx| {
            m.cards.close_card(cx);
            assert!(!m.cards.flow_card_up());
            merge(m, id, cx);
        });
        cx.run_until_parked();
        assert_eq!((fake.calls("merge"), fake.writes()), (1, writes));
        main.update(cx, |m, _| {
            assert_eq!(m.cards.asked.len(), 1, "kept once");
            let card = m.cards.flow_card.as_ref().expect("the card is up");
            assert!(card.waits().is_some_and(|says| says.ends_with("may still merge.")));
            assert!(m.notices.toasts.is_empty(), "nothing failed: no toast");
        });

        // Looked at again, as a refresh of the list and the open card do, until the host shows it.
        for looks in 0..3 {
            if looks == 1 {
                fake.set_state("feat", PrState::Merged);
            }
            main.update(cx, |m, cx| m.look_asked(0, cx));
            cx.run_until_parked();
        }
        assert_eq!(fake.calls("merge"), 1, "a look sends nothing");
        main.update(cx, |m, _| {
            assert!(m.cards.asked.is_empty(), "settled");
            assert_eq!(said(m, &format!("Merged #{id} into main")), 1, "followed up once");
            let card = m.cards.flow_card.as_ref().expect("the card stays up");
            assert!(card.waits().is_none() && card.ended_ok(), "it turned into landed");
        });
    }

    #[gpui::test]
    fn ask_again_reads_the_host_and_then_opens_the_pull_request(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = window(cx);
        fake.set_source_commit("feat", &"a".repeat(40));
        fake.refuse_next("merge", 1, "timeout");
        main.update(cx, |m, cx| {
            m.reading.detail_key = Some(DetailKey::Pr { repo: 0, id });
            merge(m, id, cx)
        });
        cx.run_until_parked();
        main.update(cx, |m, cx| {
            let card = m.cards.flow_card.as_ref().expect("the card waits").id();
            m.merge_again(0, card, cx);
        });
        cx.run_until_parked();
        assert_eq!(fake.calls("merge"), 1, "the button itself sends nothing");
        main.update(cx, |m, cx| {
            assert!(!m.cards.flow_card_up(), "the waiting card made way");
            // Its page comes up, and with it the merge card, which asks again.
            assert_eq!(m.reading.detail_key, Some(DetailKey::Pr { repo: 0, id }));
            assert_eq!(m.running.ask_again, Some((0, id)));
            assert_eq!(m.cards.asked.len(), 1, "still followed until it is sent");
            m.running.merge.shut();
            press(m, id, true, cx);
            assert!(m.cards.asked.is_empty(), "the second request follows it now");
        });
        cx.run_until_parked();
        assert_eq!((fake.calls("merge"), fake.pr("feat").state), (2, PrState::Merged));
        main.update(cx, |m, _| assert!(m.cards.asked.is_empty()));
    }

    /// `branches`, one on the other over main, each with a commit, and the last checked out.
    pub(in crate::app) fn stacked_here(dir: &tempfile::TempDir, branches: &[&str]) -> Git {
        use murdock_core::git::journal::{By, recorded};
        let git = Git::open(dir.path()).unwrap();
        let who = ["-c", "user.name=T", "-c", "user.email=t@example.com"];
        let sh = |args: &[&str]| {
            super::super::line_written_on::git(dir.path(), &[&who, args].concat(), "");
        };
        sh(&["commit", "-q", "--allow-empty", "-m", "main"]);
        let mut under = "main";
        for b in branches {
            sh(&["checkout", "-q", "-b", b]);
            sh(&["commit", "-q", "--allow-empty", "-m", b]);
            recorded(&git, By::Window, "track", |git| murdock_core::stack::track(git, b, under))
                .unwrap()
                .0
                .unwrap();
            under = b;
        }
        git
    }

    /// The branch that merged was checked out here. One toast says both, and offers no Undo, as what merged stays
    /// merged.
    #[gpui::test]
    fn a_merge_is_told_once_with_what_the_checkout_did_and_no_undo(cx: &mut TestAppContext) {
        let (main, cx, fake, id, dir) = window(cx);
        let git = stacked_here(&dir, &["feat"]);
        fake.set_source_commit("feat", &git.rev_parse("feat").unwrap());
        main.update(cx, |m, cx| merge(m, id, cx));
        cx.run_until_parked();
        assert_eq!(git.current_branch().unwrap(), "main");
        main.update(cx, |m, _| {
            let first = format!("Merged #{id} into main");
            let all = format!("{first}. The checkout is on main now, as feat is deleted");
            assert_eq!(
                m.notices.toasts.told(&all, |t| t.has_button()),
                Some(false),
                "{:?}",
                m.history.activity.iter().map(|a| a.text.clone()).collect::<Vec<_>>()
            );
            assert!(m.notices.toasts.told(&first, |_| ()).is_none(), "one toast, and not two");
        });
    }

    /// One look shows the bottom one merged, and a later one that the next is not going to. The end says both in one
    /// toast, with no Undo.
    #[gpui::test]
    fn what_landed_at_an_earlier_look_is_said_at_the_end(cx: &mut TestAppContext) {
        use crate::app::mergeasked::Then;
        use murdock_core::flow::Asked;
        let (main, cx, fake, one, dir) = window(cx);
        let two = fake.open_as("ann", "next", "feat");
        let git = stacked_here(&dir, &["feat", "next"]);
        let agreed = super::Agreed::standing(&git, &*fake, None).unwrap();
        assert_eq!(agreed.tips.keys().collect::<Vec<_>>(), ["feat", "next"]);
        main.update(cx, |m, cx| {
            let asked = Asked {
                prs: vec![(one, None), (two, None)],
                base: "main".into(),
                at: murdock_core::now(),
                yet: "Bitbucket has not answered".into(),
            };
            let then = Then {
                target: "next".into(),
                whole: Some(2),
                moving: None,
                held_sync: None,
                landed: Vec::new(),
                agreed,
            };
            m.keep_asked(0, asked, String::new(), then, cx);
        });
        let look = |cx: &mut VisualTestContext| {
            main.update(cx, |m, cx| m.look_asked(0, cx));
            cx.run_until_parked();
        };
        fake.merge(one, &MergeRequest::default()).unwrap();
        look(cx);
        assert!(git.branch_exists("feat"), "nothing is done here while the host has the rest");
        fake.decline(two, None).unwrap();
        look(cx);
        assert!(!git.branch_exists("feat"), "the checkout followed");
        main.update(cx, |m, _| {
            assert!(m.cards.asked.is_empty(), "settled");
            let all = format!(
                "Merged #{one}. Stopped at #{two}: #{two} is no longer open. #{two} is closed, and went to feat, \
                 which merged; next stays here with no open pull request"
            );
            let said: Vec<_> = m.history.activity.iter().map(|a| a.text.clone()).collect();
            assert_eq!(m.notices.toasts.told(&all, |t| t.has_button()), Some(false), "{said:?}");
        });
    }

    /// Trying the sync after a merge again is still about that merge, and takes each branch from where it is now.
    #[test]
    fn a_sync_after_a_merge_that_is_tried_again_follows_the_same_merge() {
        use super::{Agreed, Landed, MergeSaid, Report, StackOp};
        let tips = |at: &str| [("next".to_string(), at.to_string())].into();
        let after = Some(Box::new(MergeSaid { landed: Landed::all(vec![7], "main"), again: None, on: 7 }));
        let of = |at| Some(Box::new(Agreed { tips: tips(at), ..Agreed::default() }));
        let op = StackOp::Sync { branch: "feat".into(), agreed: of("a"), after: after.clone() };
        let ran = Report { moved: tips("b"), ..Report::ok(Vec::new()) };
        assert_eq!(op.afresh(&ran), StackOp::Sync { branch: "feat".into(), agreed: of("b"), after });
    }

    pub(super) fn planned(steps: &[(&str, u64)]) -> murdock_core::stack::merge::Plan {
        use murdock_core::stack::merge::{Carry, Plan, Step};
        let step = |branch: &str, pr| Step {
            branch: branch.into(),
            onto: "main".into(),
            pr,
            lands: Vec::new(),
            tip: String::new(),
            approvers: Vec::new(),
            objectors: Vec::new(),
            builds: Vec::new(),
            newest: murdock_core::forge::unbuilt::Newest::Own,
            title: String::new(),
            restacks: Vec::new(),
        };
        Plan {
            trunk: "main".into(),
            strategy: murdock_core::forge::MergeStrategy::Squash,
            fallback: None,
            one_request: true,
            note: None,
            steps: steps.iter().map(|(branch, pr)| step(branch, *pr)).collect(),
            stop: None,
            waiting: Vec::new(),
            strategies_read: true,
            settings: Vec::new(),
            commits: Default::default(),
            stands: Default::default(),
            carry: Carry::Off,
            rebuilds: Default::default(),
            approvals_required: false,
            stood: Default::default(),
            stay: Default::default(),
            keep: false,
            trees: Vec::new(),
        }
    }

    /// A teammate moves a pull request while the card is up. The press merges nothing, says so in one toast, and
    /// the card is up again with a plan of what is there now, also on a page above what the plan could land.
    #[gpui::test]
    fn a_stack_that_moved_before_the_press_shows_its_card_again(cx: &mut TestAppContext) {
        let (main, cx, fake, one, dir) = window(cx);
        for args in [&["init", "-q", "--bare", "origin.git"][..], &["remote", "add", "origin", "origin.git"]]
        {
            git(dir.path(), args, "");
        }
        let two = fake.open_as("ann", "next", "feat");
        let rows = ["feat", "next"].map(|b| murdock_core::stack::of_pull_request(&fake.pr(b), "main"));
        main.update(cx, |m, _| {
            m.prefs.repos = crate::app::stackswitch::tests::merges_stacks(m, true);
            m.repos[0].read = Read::held(Load::Ready(rows.to_vec()));
            m.home.top = vec![0];
            m.rebuild_list();
            let mut page = crate::change::tests::pr_change(Vec::new());
            page.pr = Some(fake.pr("next"));
            m.reading.detail_key = Some(DetailKey::Pr { repo: 0, id: two });
            m.reading.detail = Some(Read::held(Load::Ready(page)));
        });
        let plan = planned(&[("feat", one)]);
        fake.update_pr_destination(one, "release").unwrap();
        main.update(cx, |m, cx| {
            m.run_stack_merge(
                0,
                (plan, Default::default()),
                Pressed { pr: two, whole: false, again: false },
                None,
                cx,
            )
        });
        cx.run_until_parked();
        // The list is looked for on a timer.
        cx.executor().advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
        assert!(fake.merges().is_empty());
        main.update(cx, |m, _| {
            assert!(m.running.merge.is_some(), "the card is up again");
            let says = format!("Nothing was merged. #{one} goes to release now, not to main");
            let (repo, pr, why) = m.running.nothing_merged.clone().expect("and says why");
            assert!((repo, pr) == (0, two) && why.starts_with(&says), "{why}");
            assert!(m.cards.runs.is_empty() && m.cards.live_card(0).is_none(), "nothing ran");
            assert_eq!(said(m, &format!("Nothing was merged. #{one} goes to release now, not to main")), 1);
            assert!(m.running.merge_anew.is_none());
        });

        // The card takes the key its button shows, as the card of one pull request does.
        main.update_in(cx, |m, window, cx| {
            m.settings = None;
            m.running.nothing_merged = None;
            m.running.merge.as_mut().unwrap().stack.as_mut().unwrap().plan =
                Some(Ok(planned(&[("feat", one)])));
            window.focus(&m.focus.clone(), cx);
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-enter");
        cx.run_until_parked();
        cx.executor().advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
        main.read_with(cx, |m, _| assert!(m.running.nothing_merged.is_some(), "it was pressed"));
    }

    /// The window's X and its close key end a merge that goes on step by step, as Quit does, so they ask as well.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_window_that_merges_a_stack_asks_before_it_closes() {
        crate::app::keyboard::tests::as_the_window(asks_to_close);
    }

    #[cfg(target_os = "linux")]
    fn asks_to_close(cx: &mut TestAppContext) {
        use crate::app::Layer;
        use murdock_core::flow::Report;
        for by_key in [false, true] {
            let mut app = cx.clone();
            let (main, cx, fake, one, _dir) = window(&mut app);
            cx.update(|_, cx| {
                cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default())))
            });
            let two = fake.open_as("ann", "next", "feat");
            let mut plan = planned(&[("feat", one), ("next", two)]);
            plan.one_request = false;
            main.update_in(cx, |m, window, cx| {
                m.settings = None;
                let run = m.cards.run_behind(0, "Merge the stack".into(), Vec::new());
                let on = Pressed { pr: two, whole: false, again: false };
                m.follow_run(0, (&plan, Default::default(), on), run, None, cx);
                window.focus(&m.focus.clone(), cx);
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            let here = cx.windows().len();
            let close = |cx: &mut VisualTestContext| {
                match by_key {
                    true => cx.dispatch_action(crate::CloseWindow),
                    false => {
                        let at = cx.debug_bounds("button window-close").expect("the X").center();
                        cx.simulate_click(at, gpui::Modifiers::none());
                    }
                }
                cx.run_until_parked();
            };
            close(cx);
            assert_eq!(cx.windows().len(), here, "closed in the middle of a merge, by key: {by_key}");
            assert!(main.read_with(cx, |m, _| m.is_up(Layer::Leave)));
            cx.simulate_keystrokes("escape");
            main.update(cx, |m, cx| m.run_ended(0, Ok(Report::ok(Vec::new())), cx));
            cx.run_until_parked();
            cx.simulate_keystrokes("escape");
            assert_eq!(main.read_with(cx, |m, _| m.top_layer()), None, "what the run says is put away");
            close(cx);
            assert_eq!(cx.windows().len(), here - 1, "nothing merges now, by key: {by_key}");
        }
    }

    /// A run that stopped at two the host still had says so under the lowest one still open, also when
    /// it merged meanwhile, was pressed again under another card, or was refused in the end.
    #[gpui::test]
    fn the_line_where_a_run_stopped_follows_what_the_host_shows(cx: &mut TestAppContext) {
        use murdock_core::flow::{Asked, Next, Report, Stopped};
        let (main, cx, fake, one, _dir) = window(cx);
        let two = fake.open_as("ann", "next", "feat");
        let rows = ["feat", "next"].map(|b| murdock_core::stack::of_pull_request(&fake.pr(b), "main"));
        let plan = planned(&[("feat", one), ("next", two)]);
        let lines = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            main.read_with(cx, |m, _| ["feat", "next"].map(|b| m.cards.stop_line(0, b).unwrap_or_default()))
        };
        let says = |id| format!("Asked just now, and Bitbucket has not answered. #{id} may still merge.");
        main.update(cx, |m, cx| {
            m.repos[0].read = Read::held(Load::Ready(rows.to_vec()));
            m.home.top = vec![0];
            m.rebuild_list();
            m.reading.detail_key = Some(DetailKey::Pr { repo: 0, id: two });
            let run = m.cards.run_behind(0, "Merge the stack".into(), Vec::new());
            let on = Pressed { pr: two, whole: false, again: false };
            m.follow_run(0, (&plan, Default::default(), on), run, None, cx);
            let asked = Asked {
                prs: vec![(one, None), (two, None)],
                base: "main".into(),
                at: murdock_core::now(),
                yet: "Bitbucket has not answered".into(),
            };
            let stop = Stopped::at("feat", "", Next::CheckHost(asked));
            m.run_ended(0, Ok(Report::stopped(Vec::new(), stop)), cx);
        });
        let both =
            format!("Asked just now, and Bitbucket has not answered. #{one} and #{two} may still merge.");
        assert_eq!(lines(cx), [both, String::new()]);

        fake.merge(one, &MergeRequest::default()).unwrap();
        fake.update_pr_destination(two, "main").unwrap();
        main.update(cx, |m, cx| m.look_asked(0, cx));
        assert_eq!(lines(cx), [String::new(), says(two)]);

        fake.refuse_next("merge", 1, "lost never");
        main.update(cx, |m, cx| merge(m, two, cx));
        cx.run_until_parked();
        main.update(cx, |m, _| m.reading.detail_key = Some(DetailKey::Pr { repo: 0, id: two }));
        assert_eq!(lines(cx), [String::new(), says(two)], "pressed again, under another card");

        fake.decline(two, None).unwrap();
        main.update(cx, |m, cx| m.look_asked(0, cx));
        let refused = format!("Stopped here: #{two} did not merge: #{two} is no longer open.");
        assert_eq!(lines(cx), [String::new(), refused]);
    }

    /// The line goes once what stopped the run is dealt with: pulled, restacked and pushed, or merged some other way.
    #[gpui::test]
    fn the_line_where_a_run_stopped_goes_once_that_is_dealt_with(cx: &mut TestAppContext) {
        use murdock_core::flow::{Next, Report, Stopped};
        let (main, cx, fake, one, _dir) = window(cx);
        let two = fake.open_as("ann", "next", "feat");
        let plan = planned(&[("feat", one), ("next", two)]);
        let mut row = murdock_core::stack::of_pull_request(&fake.pr("next"), "main");
        let nods = std::cell::Cell::new(0);
        let mut read = |cx: &mut VisualTestContext, here: &str, there: &str, open: bool| {
            row.facts.head = Some(here.repeat(40));
            row.facts.behind_origin = usize::from(here != there);
            let pr = row.pr.as_mut().unwrap();
            // As short as Bitbucket gives it.
            pr.source_commit = (!there.is_empty()).then(|| there.repeat(12));
            pr.state = if open { PrState::Open } else { PrState::Merged };
            pr.approvals = nods.get();
            main.update(cx, |m, _| {
                m.repos[0].read = Read::held(Load::Ready(vec![row.clone()]));
                m.look_at_stop(0);
                m.cards.stop_line(0, "next")
            })
        };
        let stop_at = |cx: &mut VisualTestContext, why: &str| {
            main.update(cx, |m, cx| {
                let rows =
                    ["feat", "next"].map(|b| murdock_core::stack::of_pull_request(&fake.pr(b), "main"));
                m.repos[0].read = Read::held(Load::Ready(rows.to_vec()));
                m.home.top = vec![0];
                m.rebuild_list();
                m.reading.detail_key = Some(DetailKey::Pr { repo: 0, id: two });
                let run = m.cards.run_behind(0, "Merge the stack".into(), Vec::new());
                let on = Pressed { pr: two, whole: false, again: false };
                m.follow_run(0, (&plan, Default::default(), on), run, None, cx);
                m.run_ended(0, Ok(Report::stopped(Vec::new(), Stopped::at("next", why, Next::ByHand))), cx);
            });
            cx.run_until_parked();
        };
        let says = Some("Stopped here: Carla pushed to it".to_string());
        stop_at(cx, "Carla pushed to it");
        assert_eq!(read(cx, "a", "b", true), says);
        assert_eq!(read(cx, "a", "b", true), says, "nothing changed");
        assert_eq!(read(cx, "a", "c", true), says, "it still lacks hers here");
        assert_eq!(read(cx, "d", "c", true), says, "not pushed");
        assert_eq!(read(cx, "d", "d", true), None);

        // A list that says no commit of it.
        stop_at(cx, "Carla pushed to it");
        assert_eq!(read(cx, "a", "", true), says);
        assert_eq!(read(cx, "a", "a", true), says, "a list that says it now is no change");
        assert_eq!(read(cx, "d", "d", true), None);

        stop_at(cx, "Carla pushed to it");
        assert_eq!(read(cx, "a", "b", true), says);
        assert_eq!(read(cx, "a", "b", false), None, "it merged later");

        for (why, goes) in [("a build failed", false), ("it needs 1 approval", true)] {
            stop_at(cx, why);
            assert!(read(cx, "a", "a", true).is_some());
            nods.set(nods.get() + 1);
            assert_eq!(read(cx, "a", "a", true).is_none(), goes, "{why}");
        }

        stop_at(cx, murdock_core::stack::merge::STOPPED);
        let mine = Some("You stopped it here".to_string());
        assert_eq!(read(cx, "a", "a", true), mine);
        assert_eq!(read(cx, "b", "b", true), mine, "a push does not undo that");
    }

    #[gpui::test]
    fn a_merge_not_known_yet_that_the_host_then_refuses_says_so(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = window(cx);
        fake.refuse_next("merge", 1, "later never");
        main.update(cx, |m, cx| {
            m.reading.detail_key = Some(DetailKey::Pr { repo: 0, id });
            merge(m, id, cx)
        });
        cx.run_until_parked();
        fake.decline(id, None).unwrap();
        main.update(cx, |m, cx| m.look_asked(0, cx));
        cx.run_until_parked();
        main.update(cx, |m, _| {
            assert!(m.cards.asked.is_empty(), "settled");
            let last = m.history.activity.last().expect("one line");
            assert!(last.failed, "{}", last.text);
            assert!(
                last.text.starts_with(&format!("#{id} did not merge: #{id} is no longer open.")),
                "{}",
                last.text
            );
            let card = m.cards.flow_card.as_ref().expect("the card stays up");
            assert!(card.waits().is_none() && !card.ended_ok(), "it turned into refused");
        });
    }
}
