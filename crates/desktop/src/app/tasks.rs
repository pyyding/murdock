use super::{Load, Main, OrGone};
use crate::off::Off;
use gpui::{Context, SharedString, Window};
use murdock_core::forge::ErrorKind;
use std::sync::Arc;

use murdock_core::tracker::{self, IssueTracker, Transition};

use super::menu::MenuAct;
pub(super) struct MergeTasks {
    pub(super) by_pr: Vec<(u64, Vec<String>)>,
    pub(super) targets: Option<Result<Vec<Transition>, String>>,
    pub(super) pick: Option<String>,
    pub(super) skip: Vec<String>,
}

impl MergeTasks {
    pub(super) fn keys(&self, prs: Option<&[u64]>) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (_, keys) in self.by_pr.iter().filter(|(id, _)| prs.is_none_or(|p| p.contains(id))) {
            for k in keys {
                if !out.contains(k) {
                    out.push(k.clone());
                }
            }
        }
        out
    }

    pub(super) fn moving(&self) -> Option<TaskMove> {
        let to = self.pick.clone()?;
        let by_pr: Vec<(u64, Vec<String>)> = self
            .by_pr
            .iter()
            .map(|(id, keys)| (*id, keys.iter().filter(|k| !self.skip.contains(k)).cloned().collect()))
            .filter(|(_, keys): &(u64, Vec<String>)| !keys.is_empty())
            .collect();
        (!by_pr.is_empty()).then_some(TaskMove { by_pr, to })
    }
}

#[derive(Debug, Clone)]
pub(super) struct TaskMove {
    pub(super) by_pr: Vec<(u64, Vec<String>)>,
    pub(super) to: String,
}

impl TaskMove {
    pub(super) fn landed(mut self, landed: &[u64]) -> Option<Self> {
        self.by_pr.retain(|(id, _)| landed.contains(id));
        let mut seen: Vec<String> = Vec::new();
        for (_, keys) in &mut self.by_pr {
            keys.retain(|k| !seen.contains(k));
            seen.extend(keys.iter().cloned());
        }
        self.by_pr.retain(|(_, keys)| !keys.is_empty());
        (!self.by_pr.is_empty()).then_some(self)
    }
}

impl Main {
    fn tasks_here(&self) -> Option<(usize, Arc<dyn IssueTracker>)> {
        let repo = self.reading.detail_repo()?;
        let tracker = self.repos.session(repo)?.tracker.clone()?;
        Some((repo, tracker))
    }

    pub(super) fn task_status_menu(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let at = crate::popup::pressed(window);
        let Some((repo, tracker)) = self.tasks_here() else { return };
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let Some(issue) = c.tasks.issues.get(ix).cloned() else { return };
        let key = self.reading.detail_key.clone();
        tracing::info!(target: "murdock::ui", "task {} transitions", issue.key);
        let asked = issue.key.clone();
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx.background_executor().off(move || tracker.transitions(&asked)).await;
            this.update_in(cx, |this, window, cx| {
                if this.reading.detail_key != key {
                    return;
                }
                let moves: Vec<Transition> = match answer {
                    Ok(moves) => {
                        moves.into_iter().filter(|t| !t.to.eq_ignore_ascii_case(&issue.status)).collect()
                    }
                    Err(e) => {
                        this.fail_with(&format!("read where {} can move", issue.key), &e);
                        return crate::frames::notify(cx);
                    }
                };
                if moves.is_empty() {
                    this.answer(format!("{}: its workflow goes nowhere from {}", issue.key, issue.status));
                    crate::frames::notify(cx);
                    return;
                }
                let items = moves
                    .into_iter()
                    .map(|t| {
                        let label = match t.name.eq_ignore_ascii_case(&t.to) {
                            true => t.to.clone(),
                            false => format!("{} · {}", t.to, t.name),
                        };
                        (label.into(), MenuAct::MoveTask { repo, key: issue.key.clone(), to: t })
                    })
                    .collect();
                this.raise_menu(at, items, window, cx);
            })
            .or_gone();
        })
        .detach();
    }

    pub(super) fn move_task(&mut self, repo: usize, key: String, to: Transition, cx: &mut Context<Self>) {
        let Some(tracker) = self.repos.session(repo).and_then(|s| s.tracker.clone()) else { return };
        let was = self.reading.set_task_status(&key, &to.to, to.stage);
        tracing::info!(target: "murdock::ui", "move task {key} to {}", to.to);
        crate::frames::notify(cx);
        let (id, sent) = (to.id.clone(), key.clone());
        cx.spawn(async move |this, cx| {
            let done = cx.background_executor().off(move || tracker.transition(&sent, &id)).await;
            this.update(cx, |this, cx| {
                match done {
                    Ok(()) => this.answer(format!("{key} → {}", to.to)),
                    Err(e) => {
                        if let Some((status, stage)) = was {
                            this.reading.set_task_status(&key, &status, stage);
                        }
                        this.fail_with(&format!("move {key} to {}", to.to), &e);
                    }
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    pub(super) fn read_merge_targets(&mut self, cx: &mut Context<Self>) {
        let Some((repo, tracker)) = self.tasks_here() else { return };
        let Some((id, keys)) =
            self.running.merge.as_ref().and_then(|m| Some((m.id, m.tasks.as_ref()?.keys(None))))
        else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_executor()
                .off(move || {
                    let known: Vec<String> = tracker.issues(&keys)?.into_iter().map(|i| i.key).collect();
                    let targets = tracker::targets(tracker.as_ref(), &known)?;
                    anyhow::Ok((known, targets))
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(m) = this.running.merge.as_mut().filter(|m| m.repo == repo && m.id == id) else {
                    return;
                };
                let Some(t) = m.tasks.as_mut() else { return };
                match answer {
                    Ok((known, targets)) => {
                        for (_, keys) in &mut t.by_pr {
                            keys.retain(|k| known.contains(k));
                        }
                        t.by_pr.retain(|(_, keys)| !keys.is_empty());
                        t.targets = Some(Ok(targets));
                        if t.by_pr.is_empty() {
                            m.tasks = None;
                        }
                    }
                    Err(e) => t.targets = Some(Err(format!("{e:#}"))),
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    pub(super) fn merge_move_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = crate::popup::pressed(window);
        let Some(t) = self.running.merge.as_ref().and_then(|m| m.tasks.as_ref()) else { return };
        let mut items: Vec<(SharedString, MenuAct)> =
            vec![("Leave as is".into(), MenuAct::MergeMoveTasks(None))];
        let mut names: Vec<String> = match &t.targets {
            Some(Ok(targets)) => targets.iter().map(|t| t.to.clone()).collect(),
            _ => Vec::new(),
        };
        if let Some(pick) = &t.pick
            && !names.iter().any(|n| n.eq_ignore_ascii_case(pick))
        {
            names.push(pick.clone());
        }
        items.extend(names.into_iter().map(|n| (n.clone().into(), MenuAct::MergeMoveTasks(Some(n)))));
        self.raise_menu(at, items, window, cx);
    }

    pub(super) fn move_merged_tasks(&mut self, repo: usize, moving: TaskMove, cx: &mut Context<Self>) {
        let Some(tracker) = self.repos.session(repo).and_then(|s| s.tracker.clone()) else { return };
        let prs: Vec<String> = moving.by_pr.iter().map(|(id, _)| format!("#{id}")).collect();
        let merged = prs.join(", ");
        let keys: Vec<String> = moving.by_pr.iter().flat_map(|(_, k)| k.iter().cloned()).collect();
        tracing::info!(target: "murdock::ui", "{merged} merged: move {} to {}", keys.join(", "), moving.to);
        let to = moving.to;
        cx.spawn(async move |this, cx| {
            let target = to.clone();
            let results = cx
                .background_executor()
                .off(move || {
                    keys.iter()
                        .map(|k| (k.clone(), tracker::move_to(tracker.as_ref(), k, &target)))
                        .collect::<Vec<_>>()
                })
                .await;
            this.update(cx, |this, cx| {
                let named = |pick: fn(&anyhow::Result<Option<Transition>>) -> bool| -> Vec<&str> {
                    results.iter().filter(|(_, r)| pick(r)).map(|(k, _)| k.as_str()).collect()
                };
                let moved = named(|r| matches!(r, Ok(Some(_))));
                let stayed = named(|r| matches!(r, Ok(None)));
                let failed = named(|r| r.is_err());
                let mut says = Vec::new();
                if !moved.is_empty() {
                    says.push(format!("{} → {to}", moved.join(", ")));
                }
                if !stayed.is_empty() {
                    says.push(format!("{} already {to} or no way there", stayed.join(", ")));
                }
                if !says.is_empty() {
                    this.note(format!("{merged} merged · {}", says.join(" · ")));
                }
                let why: Vec<String> = results
                    .iter()
                    .filter_map(|(k, r)| Some(format!("{k}: {:#}", r.as_ref().err()?)))
                    .collect();
                if let Some((_, Err(first))) = results.iter().find(|(_, r)| r.is_err()) {
                    this.fail_kind(
                        format!(
                            "{merged} merged, but moving {} to {to} failed: {}",
                            failed.join(", "),
                            why.join("; ")
                        ),
                        ErrorKind::of(first),
                    );
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }
}

impl super::state::Running {
    pub(super) fn toggle_merge_task(&mut self, key: &str, cx: &mut Context<Main>) {
        if let Some(t) = self.merge.as_mut().and_then(|m| m.tasks.as_mut()) {
            match t.skip.iter().position(|k| k == key) {
                Some(i) => {
                    t.skip.remove(i);
                }
                None => t.skip.push(key.to_string()),
            }
        }
        crate::frames::notify(cx);
    }

    pub(super) fn pick_merge_move(&mut self, to: Option<String>, cx: &mut Context<Main>) {
        if let Some(t) = self.merge.as_mut().and_then(|m| m.tasks.as_mut()) {
            t.pick = to;
        }
        crate::frames::notify(cx);
    }
}

impl super::state::OnScreen {
    pub(super) fn set_task_status(
        &mut self,
        key: &str,
        status: &str,
        stage: tracker::Stage,
    ) -> Option<(String, tracker::Stage)> {
        let Some(Load::Ready(c)) = self.detail_mut() else { return None };
        let issue = c.tasks.issues.iter_mut().find(|i| i.key == key)?;
        let was = (std::mem::replace(&mut issue.status, status.to_string()), issue.stage);
        issue.stage = stage;
        Some(was)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by_pr(rows: &[(u64, &[&str])]) -> Vec<(u64, Vec<String>)> {
        rows.iter().map(|(id, keys)| (*id, keys.iter().map(|k| k.to_string()).collect())).collect()
    }

    /// No task of the fake tracker: it refuses to say where it moves.
    #[gpui::test]
    fn a_tracker_that_does_not_answer_is_said_at_once(cx: &mut gpui::TestAppContext) {
        use murdock_core::tracker::{Issue, fake::FakeTracker};
        let (main, cx, _fake, _, dir) = crate::app::detail::read::follows_writes::page_up(cx);
        main.update_in(cx, |m, window, cx| {
            m.settings = None;
            let git = murdock_core::git::Git::open(dir.path()).unwrap();
            let mut session =
                murdock_core::session::Session::over(git, m.repos[0].session.forge.clone()).unwrap();
            session.tracker = Some(Arc::new(FakeTracker::new(Vec::new())));
            m.repos[0].session = Arc::new(session);
            let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!("it is read") };
            c.tasks.issues = vec![Issue {
                key: "KAN-9".into(),
                summary: "Gone".into(),
                status: "To Do".into(),
                stage: murdock_core::tracker::Stage::Todo,
                kind: None,
                assignee: None,
                url: "https://example.invalid/KAN-9".into(),
            }];
            m.task_status_menu(0, window, cx);
        });
        let drawn = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = drawn.clone();
        let _watch = cx.update(|_, cx| cx.observe(&main, move |_, _| count.set(count.get() + 1)));
        cx.run_until_parked();
        main.read_with(cx, |m, _| {
            assert!(m.history.activity.iter().any(|a| a.text.contains("read where KAN-9 can move")));
        });
        assert!(drawn.get() > 0, "the window was asked to draw it");
    }

    #[test]
    fn a_stack_moves_only_what_landed_and_a_shared_key_once() {
        let moving = TaskMove {
            by_pr: by_pr(&[(1, &["KAN-1"]), (2, &["KAN-1", "KAN-2"]), (3, &["KAN-3"])]),
            to: "Done".into(),
        };
        let landed = moving.clone().landed(&[1, 2]).unwrap();
        assert_eq!(landed.by_pr, by_pr(&[(1, &["KAN-1"]), (2, &["KAN-2"])]));
        assert!(moving.landed(&[4]).is_none(), "nothing landed, nothing moves");
    }

    #[test]
    fn the_card_lists_the_keys_of_what_lands() {
        let t = MergeTasks {
            by_pr: by_pr(&[(1, &["KAN-1"]), (2, &["KAN-2", "KAN-1"]), (3, &["KAN-3"])]),
            targets: None,
            pick: None,
            skip: Vec::new(),
        };
        assert_eq!(t.keys(None), ["KAN-1", "KAN-2", "KAN-3"]);
        assert_eq!(t.keys(Some(&[2])), ["KAN-2", "KAN-1"]);
        assert!(t.moving().is_none(), "Leave as is moves nothing");
        let t = MergeTasks { pick: Some("Done".into()), skip: vec!["KAN-1".into()], ..t };
        let moving = t.moving().expect("the ticked ones move");
        assert_eq!(moving.by_pr, by_pr(&[(2, &["KAN-2"]), (3, &["KAN-3"])]), "an unticked key stays");
    }
}
