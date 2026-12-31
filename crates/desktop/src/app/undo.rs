use std::cell::RefCell;

use gpui::Context;
use murdock_core::git::Git;
use murdock_core::git::journal::{self, By, Entry, Journal, Recording};
use murdock_core::notice::{self, Tone};

use super::runner::{OpKind, OpSpec};
use super::toasts::ToastAct;
use super::{Main, OrGone, Resume};
use crate::off::Off;

pub(super) const PUSHES: &str = "Undo puts the commits from before back on origin";

thread_local! {
    static LEFT: RefCell<Option<Entry>> = const { RefCell::new(None) };
}

/// Runs work of the window and writes down what it moves. Its way back is for what is said once it ends, however
/// that is: `way_back`, on the same thread.
pub(super) fn recorded<T>(
    git: &Git,
    what: impl Into<String>,
    work: impl FnOnce(&Recording) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let (out, record) = journal::recorded(git, By::Window, what, work)?;
    LEFT.set(record.back());
    out
}

/// What can be undone of the last work this thread ran.
pub(super) fn way_back() -> Option<Entry> {
    LEFT.take()
}

impl Main {
    /// Says what was done, with an Undo where there is a way back.
    pub(super) fn said_done(
        &mut self,
        repo: usize,
        msg: String,
        made: Option<String>,
        cx: &mut Context<Self>,
    ) {
        match self.running.way_back.take() {
            Some((_, entry)) => self.said_with_undo(repo, msg, entry, made, cx),
            None => self.answer(msg),
        }
    }

    /// Says what was cut off in a repository before this window opened it, with the one way on.
    pub(super) fn name_cut_off(&mut self, repo: usize, cx: &mut Context<Self>) {
        let Some(session) = self.repos.session(repo) else { return };
        cx.spawn(async move |this, cx| {
            let look = move || Journal::of(session.git()?)?.cut_off();
            let found = cx.background_executor().off(look).await;
            this.update(cx, |this, cx| {
                // One with no checkout has none.
                for entry in found.unwrap_or_default() {
                    let Some(said) = entry.cut_off() else { continue };
                    if !entry.can_go_back() {
                        this.warn(said, None);
                        continue;
                    }
                    // Beside the words at the foot as well, which stay when the toast has gone.
                    let undo = Resume::Undo { repo, what: entry.what.clone(), entry: Box::new(entry) };
                    this.warn(said, Some(ToastAct::Resume(undo.clone())));
                    this.carry_on(undo);
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    /// Takes away each Undo of `repo` that a later step, here or outside, made not fit.
    pub(super) fn settle_undos(&mut self, repo: usize, cx: &mut Context<Self>) {
        let offered = self.notices.undos(repo);
        let Some(session) = self.repos.session(repo).filter(|_| !offered.is_empty()) else { return };
        cx.spawn(async move |this, cx| {
            let look = move || {
                let Ok(git) = session.git() else { return Vec::new() };
                let gone = offered.iter().filter_map(|e| Some((e.id(), journal::overtaken(git, e)?)));
                gone.collect::<Vec<_>>()
            };
            let gone = cx.background_executor().off(look).await;
            if gone.is_empty() {
                return;
            }
            this.update(cx, |this, cx| {
                for (id, why) in &gone {
                    tracing::info!(target: "murdock::ui", "undo {id} is not offered any more: {why}");
                    this.notices.drop_undo(repo, id);
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    fn said_with_undo(
        &mut self,
        repo: usize,
        msg: String,
        entry: Entry,
        made: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.record(msg.clone().into(), false);
        let mut said = notice::split(&msg);
        if entry.pushes() {
            said.detail = Some(match said.detail.take() {
                Some(d) => format!("{d} · {PUSHES}"),
                None => PUSHES.into(),
            });
        }
        let act = ToastAct::UndoWrite { repo, what: said.title.clone(), entry: Box::new(entry), made };
        self.notices.tell(Tone::Success, &msg, said, None, Some(act));
        crate::frames::notify(cx);
    }

    pub(super) fn undo_write(
        &mut self,
        repo: usize,
        what: String,
        entry: Entry,
        made: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.repos.session(repo) else { return };
        let (host, branches) = (entry.pushes(), entry.branches());
        let named = |b: &str| match self.info_of(repo, b).and_then(|i| i.pr.as_ref()) {
            Some(pr) => format!("#{}", pr.id),
            None => b.to_string(),
        };
        let undone = entry.undone(named);
        let spec = OpSpec {
            guesses: Vec::new(),
            also: branches.iter().skip(1).cloned().collect(),
            flow: "undo",
            target: branches.join(","),
            label: format!("undo {what}"),
            kind: OpKind::Act,
            repo,
            branch: branches.into_iter().next(),
        };
        self.run_op(
            spec,
            move || {
                murdock_core::stack::undo::undo(session.git()?, Some(session.forge.as_ref()), &entry, &[])
            },
            move |this, result, cx| {
                match result {
                    Ok(lines) => {
                        let said = match &made {
                            Some(branch) => format!("{branch} is a branch without a pull request again"),
                            None => {
                                let left = lines.iter().filter(|l| murdock_core::git::undo::fell_short(l));
                                let said = std::iter::once(&undone).chain(left).filter(|l| !l.is_empty());
                                said.cloned().collect::<Vec<_>>().join(". ")
                            }
                        };
                        this.notice(Tone::Info, format!("Undone: {said}"))
                    }
                    Err(e) => this.fail_with("undo", &e),
                }
                this.after_write(repo, host, cx);
                this.reload_detail(cx);
            },
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::ops::asked_merge_wiring::window;

    /// The Undo goes with the step that makes it not fit, and what was done stays said.
    #[gpui::test]
    fn an_undo_that_fits_no_longer_goes_from_its_toast(cx: &mut gpui::TestAppContext) {
        let (main, cx, _fake, _id, dir) = window(cx);
        let sh = |args: &[&str]| {
            let who = ["-c", "user.name=T", "-c", "user.email=t@example.invalid"];
            crate::app::line_written_on::git(dir.path(), &[&who, args].concat(), "");
        };
        sh(&["commit", "-q", "--allow-empty", "-m", "first"]);
        sh(&["branch", "a"]);
        let git = Git::open(dir.path()).unwrap();
        let (_, record) =
            journal::recorded(&git, By::Window, "rename a to b", |git| git.rename_branch("a", "b")).unwrap();
        let said = "Renamed a to b";
        let button = |m: &Main| m.notices.toasts.told(said, |t| t.has_button());
        main.update(cx, |m, cx| m.said_with_undo(0, said.into(), record.back().unwrap(), None, cx));
        main.update(cx, |m, cx| m.settle_undos(0, cx));
        cx.run_until_parked();
        main.update(cx, |m, _| assert_eq!(button(m), Some(true), "it still fits"));
        sh(&["branch", "-q", "-m", "b", "c"]);
        main.update(cx, |m, cx| m.settle_undos(0, cx));
        cx.run_until_parked();
        main.update(cx, |m, _| assert_eq!(button(m), Some(false)));
    }
}
