use super::{Main, ops::StackOp};
use gpui::{Context, SharedString};
use murdock_core::{
    forge::PrState,
    stack::{BranchInfo, BranchState, cleanup::Stay, residue},
};

use super::menu::MenuAct;

/// How many go, and which, is for its window to say.
pub(super) const CLEAN_UP: &str = "Clean up merged branches…";

impl crate::app::Repos {
    pub(super) fn trunk_of(&self, repo: usize) -> Option<String> {
        self.get(repo)?.branch.as_ref().map(|st| st.trunk.clone())
    }

    pub(super) fn host_row_delete(&self, repo: usize, info: &BranchInfo) -> Option<(SharedString, MenuAct)> {
        let pr = info.pr.as_ref().filter(|p| matches!(p.state, PrState::Merged | PrState::Declined))?;
        let session = self.session(repo)?;
        session.git.as_ref()?;
        if Some(&info.branch) == self.trunk_of(repo).as_ref() || !session.has_local(&info.branch) {
            return None;
        }
        let merged = pr.state == PrState::Merged;
        Some(("Delete branch".into(), MenuAct::DeleteBranch { repo, branch: info.branch.clone(), merged }))
    }
}

impl Main {
    pub(super) fn delete_branch(
        &mut self,
        repo: usize,
        info: &BranchInfo,
        branch: String,
        cx: &mut Context<Self>,
    ) {
        let op = match info.state {
            BranchState::Merged => StackOp::DeleteMerged(branch),
            _ => StackOp::Delete(branch),
        };
        self.stack_op(repo, op, cx)
    }

    /// The finished branches here, and those of them that stay for a teammate's sake.
    pub(super) fn residue_of(&self, repo: usize) -> (Vec<String>, Vec<Stay>) {
        // What was read, and not the rows of the list: those leave out what the person hid or filtered away.
        let Some(r) = self.repos.get(repo) else { return Default::default() };
        let Some(mut infos) = r.read.ready().cloned() else { return Default::default() };
        self.cards.guesses.apply(r.facts.held(), repo, &mut infos);
        let found = residue(&infos, r.branch.as_deref());
        let theirs = found.theirs();
        (found.goes, theirs)
    }

    pub(super) fn clean_up_all(&mut self, repo: usize, cx: &mut Context<Self>) {
        let (branches, stays) = self.residue_of(repo);
        let Some(trunk) = self.repos.trunk_of(repo) else { return };
        if branches.is_empty() {
            return;
        }
        self.stack_op(repo, StackOp::CleanUp { trunk, branches, stays, shown: None }, cx)
    }

    /// Whether a clean-up would find a branch to delete.
    pub(super) fn cleans_up(&self, repo: usize) -> bool {
        self.repos.trunk_of(repo).is_some() && !self.residue_of(repo).0.is_empty()
    }

    pub(super) fn clean_up_item(&self, repo: usize) -> Option<(SharedString, MenuAct)> {
        self.cleans_up(repo).then(|| (CLEAN_UP.into(), MenuAct::CleanUp(repo)))
    }

    pub(super) fn tell_settings_repos(&mut self) {
        let found: Vec<_> =
            self.repos.iter().map(|r| (r.session.repo.clone(), r.session.found_bases())).collect();
        let pictures = self.repos.iter().filter_map(|r| {
            Some((
                r.session.repo.clone(),
                self.who.repo_logos.get(&r.session.repo.full_name().to_ascii_lowercase())?.clone(),
            ))
        });
        let pictures = pictures.collect();
        if let Some(settings) = &mut self.settings {
            settings.picker.pictures = pictures;
            settings.picker.found = found;
        }
    }
}
