use super::{Load, Main, list::Row, toasts::ToastAct};
use crate::{
    field::{InputEvent, TextField},
    off::Off,
    settings::widgets::field,
    theme::Theme,
    ui::button,
};
use gpui::{Context, Div, Entity, SharedString, Window, div, prelude::*};
use murdock_core::{
    config::{Config, RepoRef},
    notice,
    stack::{
        BranchInfo,
        bases::{Choices, named, parse},
    },
};

#[derive(Clone)]
pub(super) struct Edit {
    add: Vec<String>,
    remove: Vec<String>,
}

impl Edit {
    pub(super) fn between(before: &[String], after: &[String]) -> Self {
        let difference = |a: &[String], b: &[String]| a.iter().filter(|n| !b.contains(n)).cloned().collect();
        Self { add: difference(after, before), remove: difference(before, after) }
    }

    fn apply(&self, names: &mut Vec<String>) {
        names.retain(|n| !self.remove.contains(n));
        for n in &self.add {
            if !names.contains(n) {
                names.push(n.clone());
            }
        }
    }
}

impl super::state::Home {
    pub(in crate::app) fn unstacked_by(&self, ix: usize, before: &[String], after: &[String]) -> usize {
        let Load::Ready(rows) = self.rows() else { return 0 };
        rows.iter()
            .filter_map(|r| match r {
                Row::Stack { repo, members } if *repo == ix => Some(members),
                _ => None,
            })
            .flatten()
            .filter(|m: &&BranchInfo| {
                m.parent.as_deref().is_some_and(|p| named(after, p) && !named(before, p))
            })
            .count()
    }
}

impl Main {
    pub(super) fn bases_of(&self, repo: &RepoRef) -> Vec<String> {
        match self.repos.iter().find(|r| r.session.repo.same(repo)) {
            Some(r) => r.session.bases.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            None => self.prefs.picked(repo).map(|p| p.bases.clone()).unwrap_or_default(),
        }
    }

    pub(super) fn base_items(&self, row: usize) -> Vec<(SharedString, super::menu::MenuAct)> {
        let Load::Ready(rows) = self.home.shown() else { return Vec::new() };
        let Some(Row::Stack { repo, members }) = rows.get(row) else { return Vec::new() };
        let Some(which) = self.repos.get(*repo).map(|r| r.session.repo.clone()) else { return Vec::new() };
        members
            .iter()
            .filter(|m| members.iter().any(|c| c.parent.as_deref() == Some(&m.branch) && !c.stacked))
            .map(|m| {
                (
                    format!("Add {} as a base", m.branch).into(),
                    super::menu::MenuAct::MarkBase(which.clone(), m.branch.clone()),
                )
            })
            .collect()
    }

    pub(crate) fn set_bases(&mut self, repo: &RepoRef, bases: Vec<String>, cx: &mut Context<Self>) {
        let edit = Edit::between(&self.bases_of(repo), &bases);
        self.apply_bases(repo, edit, true, cx);
    }

    /// The one way the bases reach the window: from the config as it was last read, whoever wrote it.
    /// A repository whose bases are other than the window held reads its rows again, and a note on
    /// the setup card about an earlier edit goes with what it described.
    pub(super) fn take_bases(&mut self, cx: &mut Context<Self>) {
        let mut changed = Vec::new();
        for (ix, r) in self.repos.iter().enumerate() {
            let now = self.prefs.picked(&r.session.repo).map(|p| p.bases.clone()).unwrap_or_default();
            let mut held = r.session.bases.lock().unwrap_or_else(|e| e.into_inner());
            if *held != now {
                *held = now;
                changed.push(ix);
            }
        }
        if changed.is_empty() {
            return;
        }
        if let Some(settings) = &mut self.settings {
            settings.picker.read_picked(&self.prefs);
        }
        for ix in changed {
            if let Some(setup) = self.running.stack_setup.as_mut().filter(|s| s.repo == ix) {
                setup.refreshing = true;
                setup.undo_bases = None;
            }
            self.after_write(ix, false, cx);
        }
        crate::frames::notify(cx);
    }

    pub(super) fn apply_bases(&mut self, repo: &RepoRef, edit: Edit, undo: bool, cx: &mut Context<Self>) {
        let of = repo.clone();
        let write = move || {
            let mut before = Vec::new();
            let bases = Config::edit_bases(&of, |names| {
                before.clone_from(names);
                edit.apply(names);
            })?;
            anyhow::Ok((before, bases))
        };
        // Written to the config. From there they reach the window as a change from anywhere does.
        let repo = repo.clone();
        self.save_and_reread(write, cx, move |this, wrote, cx| match wrote {
            Ok((before, bases)) => this.bases_kept(&repo, &before, &bases, undo, cx),
            Err(e) => this.fail_with("save bases", &e),
        });
    }

    fn bases_kept(
        &mut self,
        repo: &RepoRef,
        before: &[String],
        bases: &[String],
        undo: bool,
        cx: &mut Context<Self>,
    ) {
        tracing::info!(target: "murdock::ui", "{} work lands on: {}", repo.full_name(), bases.join(", "));
        let ix = self.repos.iter().position(|r| r.session.repo.same(repo));
        let moved = ix.map_or(0, |ix| self.home.unstacked_by(ix, before, bases));
        let inverse = undo.then(|| Edit::between(bases, before));
        let added: Vec<&String> = bases.iter().filter(|b| !before.contains(b)).collect();
        let removed: Vec<&String> = before.iter().filter(|b| !bases.contains(b)).collect();
        let list = |v: &[&String]| v.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ");
        let title = match (added.is_empty(), removed.is_empty()) {
            (false, _) => format!("Added to bases: {}", list(&added)),
            (true, false) => format!("Removed from bases: {}", list(&removed)),
            (true, true) => return,
        };
        let detail = match moved {
            0 if !added.is_empty() => "A base’s own pull request stays open.".to_string(),
            0 => "You can stack pull requests on this branch again.".to_string(),
            1 => "1 pull request now starts a new stack.".to_string(),
            n => format!("{n} pull requests now start new stacks."),
        };
        self.record(title.clone().into(), false);
        let said = notice::Said { title: title.clone(), detail: Some(detail) };
        if let Some(setup) = self.running.stack_setup.as_mut()
            && Some(setup.repo) == ix
        {
            setup.refreshing = true;
            setup.undo_bases = inverse.map(|edit| (edit, said));
            crate::frames::notify(cx);
            return;
        }
        self.base_notice(repo, inverse, said);
        crate::frames::notify(cx);
    }

    pub(super) fn base_notice(&mut self, repo: &RepoRef, before: Option<Edit>, said: notice::Said) {
        let at = self.repos.iter().position(|r| r.session.repo.same(repo));
        let act = before.map(|bases| ToastAct::Bases { at, repo: repo.clone(), bases });
        let title = said.title.clone();
        self.notices.tell(notice::Tone::Info, &title, said, None, act);
    }
}

pub(crate) struct Editor {
    pub repo: RepoRef,
    pub(super) input: Entity<TextField>,
    _events: gpui::Subscription,
    before: Vec<String>,
    trunk: String,
    ranked: Vec<String>,
    adding: bool,
}

impl Editor {
    pub fn draw(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let label = if self.adding { "Add a base" } else { "Bases" };
        let text = self.input.read(cx).text(cx);
        let mut parts = parse(&text, &self.trunk);
        let mut prefix = String::new();
        if !text.ends_with([',', ' ']) && parts.last().is_some_and(|b| !self.before.contains(b)) {
            prefix = parts.pop().unwrap_or_default();
        }
        let matches = self
            .ranked
            .iter()
            .filter(|b| b.starts_with(&prefix) && !named(&parts, b) && !named(&self.before, b));
        let mut suggestions = div().flex().flex_wrap().gap_1();
        for (i, name) in matches.take(5).enumerate() {
            let mut selected = parts.clone();
            selected.push(name.clone());
            let input = self.input.clone();
            let adding = self.adding;
            suggestions =
                suggestions.child(button(("suggest-base", i), name.clone()).mono().outlined().on_click(
                    cx.listener(move |this, _, window, cx| {
                        input.update(cx, |f, cx| f.set_text(&selected.join(", "), cx));
                        if adding {
                            this.save_bases(window, cx);
                        } else {
                            window.focus(&input.read(cx).focus_handle.clone(), cx);
                            crate::frames::notify(cx);
                        }
                    }),
                ));
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(field(label, &self.input).hint("Branch names or patterns, separated by commas").draw(t))
            .child(suggestions)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button("save-bases", if self.adding { "Add" } else { "Save" })
                            .small()
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| this.save_bases(window, cx))),
                    )
                    .child(
                        button("cancel-bases", "Cancel")
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.edit_bases(None, window, cx))),
                    ),
            )
    }
}

impl Main {
    fn base_editor(&mut self) -> Option<&mut Option<Editor>> {
        if let Some(setup) = self.running.stack_setup.as_mut() {
            return Some(&mut setup.editor);
        }
        self.settings.as_mut().map(|s| &mut s.bases)
    }

    pub(crate) fn edit_bases(&mut self, repo: Option<RepoRef>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = repo else {
            if let Some(editor) = self.base_editor() {
                *editor = None;
            }
            self.leave_field(window, cx);
            crate::frames::notify(cx);
            return;
        };
        let ix = self.repos.iter().position(|r| r.session.repo.same(&repo));
        let mut choices = if let Some(s) = self.running.stack_setup.as_ref() {
            s.choices.clone()
        } else if let Some(ix) = ix {
            let rows = self.home.branches(ix).unwrap_or_default();
            Choices::from_rows(self.repos.trunk_of(ix).unwrap_or_default(), rows)
        } else {
            Choices::default()
        };
        let adding = self.running.stack_setup.is_some();
        let before = self.bases_of(&repo);
        let input = cx.new(|cx| TextField::new("test, release/*", cx).single_line());
        if !adding {
            input.update(cx, |f, cx| f.set_text(&before.join(", "), cx));
        }
        let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Submit => this.save_bases(window, cx),
            InputEvent::Cancel => this.edit_bases(None, window, cx),
            InputEvent::Changed => crate::frames::notify(cx),
            InputEvent::Complete(_) => {}
        });
        let Some(editor) = self.base_editor() else { return };
        *editor = Some(Editor {
            input: input.clone(),
            repo,
            before,
            adding,
            _events: events,
            trunk: choices.trunk.clone(),
            ranked: choices.ranked(),
        });
        window.focus(&input.read(cx).focus_handle.clone(), cx);
        crate::frames::notify(cx);
        let Some(session) = ix.and_then(|i| self.repos.session(i)) else { return };
        let Some(git) = session.git.clone() else { return };
        cx.spawn(async move |this, cx| {
            let ranked = cx
                .background_executor()
                .off(move || {
                    choices.include_refs(git.refs().ok()?);
                    if !adding
                        && let Ok(history) = murdock_core::stack::setup::history(&git, session.forge.as_ref())
                    {
                        choices.include_history(&history);
                    }
                    Some(choices.ranked())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(ranked) = ranked
                    && let Some(Some(e)) = this.base_editor()
                    && e.input == input
                {
                    e.ranked = ranked;
                    crate::frames::notify(cx);
                }
            });
        })
        .detach();
    }

    fn save_bases(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.base_editor().and_then(Option::take) else { return };
        let mut bases = parse(&editor.input.read(cx).text(cx), &editor.trunk);
        if editor.adding {
            let mut current = self.bases_of(&editor.repo);
            bases.retain(|b| !named(&current, b));
            current.extend(bases);
            bases = current;
        }
        self.leave_field(window, cx);
        self.set_bases(&editor.repo, bases, cx);
        crate::frames::notify(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::Edit;

    #[test]
    fn undo_preserves_bases_changed_elsewhere() {
        let before = ["test", "release/*"].map(String::from);
        let after = ["develop", "release/*"].map(String::from);
        let mut current = ["develop", "staging"].map(String::from).to_vec();
        Edit::between(&after, &before).apply(&mut current);
        assert_eq!(current, ["staging", "test"]);
    }
}
