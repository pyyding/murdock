use super::{Main, ops::StackOp};
use crate::select;
use crate::typo::{Size, Typeset};
use crate::{
    theme::Theme,
    ui::{button, meta},
};
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, SharedString, div, px};
use murdock_core::{
    forge::PrState,
    stack::{BranchInfo, BranchState, residue},
};

use murdock_core::config::{Config, Land, RepoRef};
use murdock_core::stack::land_label;

use super::menu::MenuAct;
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

    pub(super) fn residue_of(&self, repo: usize) -> Vec<String> {
        // What was read, and not the rows of the list: those leave out what the person hid or filtered away.
        let Some(r) = self.repos.get(repo) else { return Vec::new() };
        let Some(mut infos) = r.read.ready().cloned() else { return Vec::new() };
        self.cards.guesses.apply(r.facts.held(), repo, &mut infos);
        residue(&infos, r.branch.as_deref()).goes
    }

    pub(super) fn clean_up_all(&mut self, repo: usize, cx: &mut Context<Self>) {
        let branches = self.residue_of(repo);
        let Some(trunk) = self.repos.trunk_of(repo) else { return };
        if branches.is_empty() {
            return;
        }
        self.stack_op(repo, StackOp::CleanUp { trunk, branches }, cx)
    }

    pub(super) fn clean_up_item(&self, repo: usize) -> Option<(SharedString, MenuAct)> {
        let n = self.residue_of(repo).len();
        (n > 0 && self.repos.trunk_of(repo).is_some()).then(|| {
            let label = format!("Clean up {n} finished branch{}…", if n == 1 { "" } else { "es" });
            (label.into(), MenuAct::CleanUp(repo))
        })
    }

    pub(super) fn ask_land_default(&mut self, repo: usize, cx: &mut Context<Self>) {
        if self.repos.session(repo).is_some_and(|s| s.land().is_none()) {
            self.running.land_ask = Some(repo);
            crate::frames::notify(cx);
        }
    }

    pub(super) fn set_land(&mut self, repo: usize, land: Land, cx: &mut Context<Self>) {
        if self.running.land_ask == Some(repo) {
            self.running.land_ask = None;
        }
        if let Some(settings) = &mut self.settings
            && let Some(which) = self.repos.get(repo).map(|r| r.session.repo.clone())
            && let Some(p) = settings.picker.picked.iter_mut().find(|p| p.repo.same(&which))
        {
            p.land = Some(land);
        }
        let Some(session) = self.repos.session(repo) else { return };
        *session.land.lock().unwrap_or_else(|e| e.into_inner()) = Some(land);
        let which = session.repo.clone();
        tracing::info!(target: "murdock::ui", "{} lands on {}", which.full_name(), land.as_str());
        let what = format!("remember where {} lands", which.full_name());
        self.save_quietly(None, what, move || Config::write_land(&which, land), cx);
        self.after_write(repo, false, cx);
        crate::frames::notify(cx);
    }

    pub(crate) fn set_land_of(&mut self, repo: &RepoRef, land: Land, cx: &mut Context<Self>) {
        if let Some(settings) = &mut self.settings
            && let Some(p) = settings.picker.picked.iter_mut().find(|p| p.repo.same(repo))
        {
            p.land = Some(land);
        }
        match self.repos.iter().position(|r| r.session.repo.same(repo)) {
            Some(ix) => self.set_land(ix, land, cx),
            None => {
                let which = repo.clone();
                self.save(
                    move || Config::write_land(&which, land),
                    cx,
                    |this, wrote, _| {
                        if let Err(e) = wrote {
                            this.fail_with("save where branches land", &e);
                        }
                    },
                );
                crate::frames::notify(cx);
            }
        }
    }

    pub(super) fn tell_settings_trunks(&mut self) {
        let trunks: Vec<(RepoRef, String)> = self
            .repos
            .iter()
            .filter_map(|r| Some((r.session.repo.clone(), r.branch.as_ref()?.trunk.clone())))
            .collect();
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
            settings.picker.trunks = trunks;
            settings.picker.found = found;
        }
    }

    pub(super) fn land_ask_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let repo = self.running.land_ask?;
        let trunk = self.repos.trunk_of(repo)?;
        let name = self.repos.repo_label(repo);
        Some(
            select::page(
                select::column::card("land-ask"),
                crate::ui::raised(t)
                    .id("land-ask")
                    .occlude()
                    .absolute()
                    .right(px(12.))
                    .top(px(56.))
                    .w(px(360.))
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .type_size(Size::Small)
                    .child(div().text_color(t.text).font_weight(FontWeight::MEDIUM).child(select::read(
                        format!("Land branches in {name} straight on {trunk} by default?"),
                    )))
                    .child(meta(
                        t,
                        select::read(format!(
                            "Their button becomes {} instead of Push & create PR, which moves to the menu. \
                         Settings › Repositories changes it",
                            land_label(&trunk)
                        )),
                    ).whitespace_normal())
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(button("land-ask-no", "Not now").small().on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| this.set_land(repo, Land::Pr, cx),
                            )))
                            .child(button("land-ask-yes", "Yes").small().primary().on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| this.set_land(repo, Land::Trunk, cx),
                            ))),
                    ),
            )
            .into_any_element(),
        )
    }
}
