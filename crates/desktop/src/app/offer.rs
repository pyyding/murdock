use super::{Main, menu::new_pr_items, ops::StackOp, toasts::ToastAct};
use crate::off::Off;
use crate::{
    icon::Icon,
    ui::{BRANCH_W, Button, button},
};
use gpui::{Context, ElementId, Window};
use murdock_core::{
    notice,
    stack::{BranchInfo, BranchState, destinations},
};
use serde::{Deserialize, Serialize};

use std::sync::atomic::{AtomicBool, Ordering};

static SHOW_BRANCHES: AtomicBool = AtomicBool::new(false);
static SUGGEST_PRS: AtomicBool = AtomicBool::new(false);
static SUGGEST_WORKTREES: AtomicBool = AtomicBool::new(false);

pub fn load_suggestions(s: &murdock_core::config::Suggestions) {
    SHOW_BRANCHES.store(s.branches, Ordering::Relaxed);
    SUGGEST_PRS.store(s.pull_requests, Ordering::Relaxed);
    SUGGEST_WORKTREES.store(s.remove_worktrees, Ordering::Relaxed);
}

#[derive(Debug, Clone, Copy)]
pub struct Suggests {
    pub branches: bool,
    pub prs: bool,
    pub worktrees: bool,
}

impl Suggests {
    pub fn now() -> Self {
        Self {
            branches: SHOW_BRANCHES.load(Ordering::Relaxed),
            prs: SUGGEST_PRS.load(Ordering::Relaxed),
            worktrees: SUGGEST_WORKTREES.load(Ordering::Relaxed),
        }
    }

    pub fn offers(self, info: &BranchInfo) -> bool {
        info.offer && if info.worktree.is_some() { self.worktrees } else { self.prs && self.branches }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Answered {
    #[serde(default, rename = "offers_after", skip_serializing_if = "Option::is_none")]
    newest: Option<String>,
    #[serde(default, rename = "offers_answered", skip_serializing_if = "Vec::is_empty")]
    branches: Vec<String>,
}

impl Answered {
    const KEEP: usize = 50;

    pub(super) fn take(&mut self, repo: &str, branch: &str, updated: &str) {
        let name = format!("{repo}:{branch}");
        self.branches.retain(|b| *b != name);
        self.branches.push(name);
        self.branches.drain(..self.branches.len().saturating_sub(Self::KEEP));
        if self.newest.as_deref().is_none_or(|a| updated > a) {
            self.newest = Some(updated.to_string());
        }
    }

    pub(super) fn leaves(&self, repo: &str, info: &BranchInfo) -> bool {
        self.newest.as_deref().is_none_or(|a| info.updated.as_str() > a)
            || self.branches.contains(&format!("{repo}:{}", info.branch))
    }
}

pub(super) fn key_of(repo: &murdock_core::config::RepoRef) -> String {
    format!("{}/{}", repo.workspace, repo.repo)
}

pub(super) fn only_destination(onto: &[String]) -> Option<&String> {
    match onto {
        [one] => Some(one),
        _ => None,
    }
}

/// Trunk takes any branch but one with the commits of others, and those take one that has all of theirs in one line.
fn no_place(branch: &str) -> String {
    format!("{branch} has the commits of branches that are not on each other: stack them first")
}

pub(super) fn new_pr_button(
    id: impl Into<ElementId>,
    branch: &str,
    onto: &[String],
    on_host: bool,
    busy: bool,
) -> Button {
    let what = if on_host { "PR" } else { "local PR" };
    let (label, says) = match (only_destination(onto), onto.first()) {
        (Some(one), _) if on_host => {
            (format!("Create PR onto {one}"), format!("Open {branch}'s pull request onto {one} on the host"))
        }
        (Some(one), _) => (
            format!("Create local PR onto {one}"),
            format!("Make {branch} a pull request onto {one} here; nothing is pushed"),
        ),
        (None, Some(first)) if on_host => (
            "Create PR".to_string(),
            format!("Open {branch}'s pull request on the host, onto {first} or another base"),
        ),
        (None, Some(first)) => (
            "Create local PR".to_string(),
            format!("Pick {branch}'s destination, {first} or another; nothing is pushed"),
        ),
        (None, None) => (format!("Create {what}"), no_place(branch)),
    };
    let icon = if on_host { Icon::PrOpen } else { Icon::PrLocal };
    button(id, label)
        .raises_if(only_destination(onto).is_none())
        .icon(icon)
        .small()
        .max_w(BRANCH_W)
        .pressed(busy)
        .disabled(onto.is_empty())
        .tooltip(says)
}

pub(super) fn more(n: usize) -> String {
    format!("{n} more branch{}", if n == 1 { "" } else { "es" })
}

pub(super) fn opens_on_host(info: &BranchInfo, local_only: bool) -> bool {
    info.facts.on_origin && !local_only
}

impl crate::app::Repos {
    pub(super) fn no_origin(&self, repo: usize) -> bool {
        self.get(repo).and_then(|r| r.branch.as_ref()).is_some_and(|b| b.no_origin)
    }

    pub(super) fn local_only(&self, repo: usize) -> bool {
        self.get(repo).is_some_and(|r| r.session.local_only())
    }
}

impl Main {
    pub(super) fn take_offer(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((repo, info)) = self.home.branch_at(row) else { return };
        self.offers.offer_pending = Some((repo, info.clone()));
        if info.state == BranchState::Merged {
            self.offer_taken();
            self.stack_op(repo, StackOp::RemoveWorktree(info.branch), cx);
            return;
        }
        if info.lands_on.is_some() {
            self.offer_taken();
            self.stack_op(repo, StackOp::Land(info.branch), cx);
            return;
        }
        let on_host = opens_on_host(&info, self.repos.local_only(repo));
        self.new_pr_for(repo, &info.branch, &info.destinations, on_host, window, cx);
    }

    pub(super) fn new_pr_for(
        &mut self,
        repo: usize,
        branch: &str,
        onto: &[String],
        on_host: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if only_destination(onto).is_some() {
            self.offer_taken();
        }
        match only_destination(onto) {
            Some(one) if on_host => {
                self.submit_local(repo, (branch.to_string(), Some(one.clone())), false, cx);
                return;
            }
            Some(one) => {
                let op = StackOp::NewPr { branch: branch.to_string(), onto: one.clone() };
                self.stack_op(repo, op, cx);
                return;
            }
            None => {}
        }
        let items = new_pr_items(repo, branch, onto, on_host);
        if items.is_empty() {
            self.answer(no_place(branch));
            crate::frames::notify(cx);
            return;
        }
        self.raise_menu(crate::popup::pressed(window), items, window, cx);
        crate::frames::notify(cx);
    }

    pub(super) fn dismiss_offer(&mut self, repo: usize, info: BranchInfo, cx: &mut Context<Self>) {
        self.answered(repo, &info);
        let branch = info.branch.clone();
        self.stack_op(repo, StackOp::Dismiss(info.branch), cx);
        let said = notice::Said {
            title: format!("Hidden {branch}"),
            detail: Some("Until its next commit. Branches still lists it".into()),
        };
        self.notices.tell(
            notice::Tone::Info,
            &format!("hidden {branch}"),
            said,
            None,
            Some(ToastAct::Undismiss { repo, branch }),
        );
        crate::frames::notify(cx);
    }

    pub(super) fn offer_taken(&mut self) {
        if let Some((repo, info)) = self.offers.offer_pending.take() {
            self.answered(repo, &info);
        }
    }

    fn answered(&mut self, repo: usize, info: &BranchInfo) {
        let Some(session) = self.repos.session(repo) else { return };
        self.offers.answered.take(&key_of(&session.repo), &info.branch, &info.updated);
        crate::window_state::save_answered(&self.offers.answered);
        self.rebuild_list();
    }

    pub(super) fn toggle_all_offers(&mut self, cx: &mut Context<Self>) {
        self.offers.all_offers = !self.offers.all_offers;
        self.rebuild_list();
        crate::frames::notify(cx);
    }

    pub(super) fn take_branch(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((repo, info)) = self.home.branch_at(row) else { return };
        self.new_pr_read(repo, info.branch, window, cx);
    }

    pub(super) fn new_pr_read(
        &mut self,
        repo: usize,
        branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.repos.session(repo) else { return };
        let local_only = self.repos.local_only(repo);
        cx.spawn_in(window, async move |this, cx| {
            let asked = branch.clone();
            let read = cx
                .background_executor()
                .off(move || {
                    let git = session.git()?;
                    let on_origin = git.remote_tip("origin", &asked).is_some();
                    destinations(git, &asked).map(|onto| (onto, on_origin))
                })
                .await;
            this.update_in(cx, |this, window, cx| match read {
                Ok((onto, on_origin)) => {
                    this.new_pr_for(repo, &branch, &onto, on_origin && !local_only, window, cx)
                }
                Err(e) => {
                    this.fail(format!("{branch}: {e:#}"));
                    crate::frames::notify(cx);
                }
            })
            .ok();
        })
        .detach();
    }
}
