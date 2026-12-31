//! Rename from a branch row's menu: the row's branch name becomes a field, enter renames it and
//! escape puts it back. A name that cannot be is left in it, with why under it (`docs/ui-flow.md`). The write is
//! `stack::rename`, planned off the window's thread first: a branch only this clone has is renamed with that plan,
//! with Undo on its toast; one the plan takes to the host opens the flow card, which runs only the plan it showed.

use gpui::{AnyElement, Context, Entity, SharedString, Subscription, Window, div, prelude::*};
use murdock_core::{forge::PrState, stack::BranchInfo};

use super::{Load, Main, OrGone, flowcard::Work, menu::MenuAct, ops::StackOp};
use crate::field::{InputEvent, TextField};
use crate::off::Off as _;
use crate::theme::Theme;
use crate::typo::{Role, Typeset as _};

/// The branch whose name is open, and the field it is typed in.
pub(super) struct Renaming {
    repo: usize,
    branch: String,
    pub(super) input: Entity<TextField>,
    /// The name that is being planned.
    asked: Option<String>,
    /// Why the name in the field cannot be.
    wrong: Option<SharedString>,
    wrong_drawn: crate::popup::Kept<SharedString>,
    _events: Subscription,
}

impl Main {
    /// Rename… on a branch of this clone that is mine to rename: not trunk, and not someone
    /// else's pull request.
    pub(super) fn rename_item(&self, repo: usize, info: &BranchInfo) -> Option<(SharedString, MenuAct)> {
        let git = self.repos.get(repo).is_some_and(|r| r.session.git.is_some());
        let theirs = info.pr.as_ref().is_some_and(|p| p.state == PrState::Open && !p.author_is_me);
        if !git || !info.facts.local || theirs || self.repos.trunk_of(repo).as_ref() == Some(&info.branch) {
            return None;
        }
        Some(("Rename…".into(), MenuAct::Rename { repo, branch: info.branch.clone() }))
    }

    pub(super) fn open_rename(
        &mut self,
        repo: usize,
        branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            let mut field = TextField::new("New name", cx).single_line().submit_on_enter();
            field.set_text(&branch, cx);
            field.select_whole(cx);
            field
        });
        let events = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| match ev {
            InputEvent::Submit => this.take_rename(cx),
            InputEvent::Cancel => this.close_rename(cx),
            InputEvent::Changed => {
                if let Some(r) = this.editing.rename.as_mut()
                    && r.wrong.take().is_some()
                {
                    crate::frames::notify(cx);
                }
            }
            _ => {}
        });
        window.focus(&input.read(cx).focus_handle.clone(), cx);
        let (wrong, wrong_drawn) = (None, Default::default());
        self.editing.rename =
            Some(Renaming { repo, branch, input, asked: None, wrong, wrong_drawn, _events: events });
        crate::frames::notify(cx);
    }

    /// The same from a page or a card: the name is typed in the list, which comes to the front.
    pub(super) fn rename_in_list(
        &mut self,
        (repo, branch): (usize, String),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go_to_list(cx);
        self.open_rename(repo, branch, window, cx);
        self.drop_unshown_rename();
        if self.editing.rename.is_none() {
            self.answer("Its row is not in this list. Rename… is on the row's own menu");
        }
    }

    fn close_rename(&mut self, cx: &mut Context<Self>) {
        if self.editing.rename.take().is_some() {
            crate::frames::notify(cx);
        }
    }

    fn take_rename(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.editing.rename.as_mut() else { return };
        let to = r.input.read(cx).text(cx).trim().to_string();
        let Some(session) = self.repos.session(r.repo).filter(|_| !to.is_empty() && to != r.branch) else {
            return self.close_rename(cx);
        };
        if r.asked.as_ref() == Some(&to) {
            return;
        }
        r.asked = Some(to.clone());
        let (repo, from) = (r.repo, r.branch.clone());
        let (f, t) = (from.clone(), to.clone());
        let planned = cx.background_executor().off(move || {
            let git = session.git_for(&f)?;
            murdock_core::stack::rename::plan(&git, Some(session.forge.as_ref()), &f, &t)
        });
        cx.spawn(async move |this, cx| {
            let planned = planned.await;
            this.update(cx, |this, cx| {
                let mine =
                    |r: &&mut Renaming| r.repo == repo && r.branch == from && r.asked.as_ref() == Some(&to);
                // Put away, or asked for another name meanwhile.
                let Some(r) = this.editing.rename.as_mut().filter(mine) else { return };
                r.asked = None;
                if r.input.read(cx).text(cx).trim() != to {
                    return;
                }
                let plan = match planned {
                    Ok(plan) => plan,
                    Err(e) => {
                        r.wrong = Some(format!("{e:#}").into());
                        return crate::frames::notify(cx);
                    }
                };
                this.close_rename(cx);
                match plan.reaches_host() {
                    false => {
                        this.stack_op(repo, StackOp::Rename { from, to, approved: Some(Box::new(plan)) }, cx)
                    }
                    true => this.propose(repo, Work::Stack(StackOp::Rename { from, to, approved: None }), cx),
                }
            })
            .or_gone();
        })
        .detach();
    }

    /// A field whose row is no longer in the list is let go: nothing would show what is typed.
    pub(super) fn drop_unshown_rename(&mut self) {
        let Some(r) = self.editing.rename.as_ref() else { return };
        let shown = matches!(self.home.shown(), Load::Ready(rows) if rows.iter().any(
            |row| row.repo() == Some(r.repo) && row.branches().iter().any(|i| i.branch == r.branch)
        ));
        if !shown {
            self.editing.rename = None;
        }
    }
}

impl Renaming {
    pub(super) fn of(&self) -> (usize, &str) {
        (self.repo, &self.branch)
    }

    /// The field as the row of its branch draws it. Why its name cannot be hangs under it, so no row moves.
    pub(super) fn field_of(&self, t: &Theme, repo: usize, branch: &str) -> Option<AnyElement> {
        if self.repo != repo || self.branch != branch {
            return None;
        }
        let (t, up) = (*t, self.wrong.is_some());
        let why = self.wrong_drawn.shows(up, || self.wrong.clone());
        let why = crate::popup::under(("rename-wrong", self.input.entity_id()), up, move || {
            let says = div()
                .debug_selector(|| "rename-wrong".into())
                .px_2()
                .py_1()
                .typeset(&t, Role::Small)
                .text_color(t.error)
                .child(crate::select::read((*why?).clone()));
            Some((crate::ui::raised(&t), says))
        });
        let field = div().debug_selector(|| "rename-field".into()).relative().w_full().flex();
        Some(field.child(self.input.clone()).child(why).into_any_element())
    }
}
