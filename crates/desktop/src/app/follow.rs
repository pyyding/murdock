use super::tabs::ChangeKey;
use super::{DetailKey, Load, Main};
use crate::change::{Change, NotPushed};
use crate::off::Off;
use gpui::Context;
use murdock_core::forge::unbuilt::Unbuilt;
use murdock_core::forge::{Build, BuildState, PullRequest};
use murdock_core::git::same_commit;
use murdock_core::trace::timed;
use std::collections::HashMap;
use std::time::{Duration, Instant};

fn builds_first() -> Duration {
    murdock_core::forge::cache::Fresh::default().builds
}

const BUILDS_MOST: Duration = Duration::from_secs(60);

const EXPECT_FOR: Duration = Duration::from_secs(3 * 60);

#[derive(Default)]
pub(super) struct Follow {
    pushed: HashMap<(usize, u64), Instant>,
    on: Option<(usize, u64)>,
    next: Option<Instant>,
    wait: Duration,
    asking: bool,
    pub(super) moved: std::collections::HashSet<DetailKey>,
}

impl Follow {
    pub(super) fn pushed(&mut self, repo: usize, id: u64) {
        self.pushed.insert((repo, id), Instant::now());
        if self.on == Some((repo, id)) {
            self.next = Some(Instant::now() + builds_first());
            self.wait = builds_first();
        }
    }
}

fn reads_now(own: bool, busy: bool, reading: bool) -> bool {
    !reading && (own || !busy)
}

fn running(builds: &[Build]) -> bool {
    builds.iter().any(|b| b.state == BuildState::Running)
}

impl crate::app::state::Running {
    pub(super) fn reading_builds(&self) -> bool {
        self.follow.asking
    }
}

impl Main {
    /// The builds of the page in front are being read for a person.
    pub(super) fn reads_builds(&self) -> bool {
        self.running.reading_builds() || self.reloads_page()
    }

    pub(super) fn pages_moved(&mut self, cx: &mut Context<Self>) {
        let moved: Vec<(usize, u64)> = self
            .repos
            .iter()
            .enumerate()
            .flat_map(|(ix, r)| r.session.forge.take_changed().into_iter().map(move |id| (ix, id)))
            .collect();
        self.read_moved(&moved, false, cx);
    }

    /// The pages shown as they were last read, and those never read, once their host answers.
    pub(super) fn old_pages_again(&mut self, cx: &mut Context<Self>) {
        let front = self.reading.detail_key.as_ref().zip(self.reading.detail());
        let tabs = self.tabs.iter().map(|t| (&t.key, &t.read.state));
        let shown = front.into_iter().chain(tabs).filter_map(|(key, page)| Some((key, page.ready()?)));
        let kept = self.reading.kept.iter().map(|(key, page, _)| (key, page));
        let old =
            shown.chain(kept).filter(|(key, c)| c.last_read.is_some() && !self.host_is_away(key.repo()));
        let mut old: Vec<DetailKey> = old.map(|(key, _)| key.clone()).collect();
        let front = self.reading.detail_key.as_ref().zip(self.reading.detail.as_ref());
        let unheard = front.into_iter().chain(self.tabs.iter().map(|t| (&t.key, &t.read)));
        let unheard =
            unheard.filter(|(key, page)| page.unheard().is_some() && !self.host_is_away(key.repo()));
        old.extend(unheard.map(|(key, _)| key.clone()));
        self.read_pages(&old, false, cx);
    }

    /// Whether the rows know more than `c`, a page read before now: another commit is the branch, or it was pushed.
    pub(super) fn outrun(&self, key: &DetailKey, c: &Change) -> bool {
        let Some(info) = c.branch().and_then(|b| self.info_of(key.repo(), b)) else { return false };
        match key {
            DetailKey::Draft { repo, .. } => DetailKey::of_info(*repo, info) != *key,
            DetailKey::Pr { .. } => {
                let mine = info.facts.local && info.pr.as_ref().is_some_and(|p| p.author_is_me);
                let moved = info
                    .facts
                    .head
                    .as_deref()
                    .zip(c.read_at())
                    .is_some_and(|(is, was)| !same_commit(is, was));
                let ahead = matches!(c.not_pushed(&self.push_view(key.repo(), c)), NotPushed::Lines(_));
                // One that origin is ahead of is read at origin.
                mine && !info.facts.remote_changed
                    && info.facts.behind_origin == 0
                    && (moved || ahead != info.facts.unpushed)
            }
            _ => false,
        }
    }

    /// The pages held of branches that have a pull request now, opened here or by a push from somewhere else, are
    /// that pull request's.
    pub(super) fn drafts_opened(&mut self, cx: &mut Context<Self>) {
        if self.drafts_are_prs(cx) {
            self.reload_detail(cx);
        }
    }

    /// The same, read again by who calls. Whether the page in front was one. What the row has of the pull request is on
    /// the page at once, and what is written on it stays.
    pub(super) fn drafts_are_prs(&mut self, cx: &mut Context<Self>) -> bool {
        let opened = |this: &Self, key: &DetailKey| -> Option<(DetailKey, PullRequest)> {
            let (repo, branch, kind) = match key {
                DetailKey::Draft { repo, branch } => (*repo, branch, None),
                DetailKey::Kind { of: ChangeKey::Draft { repo, branch }, kind } => {
                    (*repo, branch, Some(*kind))
                }
                _ => return None,
            };
            let pr = this.info_of(repo, branch)?.page_pr()?.clone();
            let to = match kind {
                Some(kind) => DetailKey::Kind { of: ChangeKey::Pr { repo, id: pr.id }, kind },
                None => DetailKey::Pr { repo, id: pr.id },
            };
            Some((to, pr))
        };
        let found: Vec<(DetailKey, (DetailKey, PullRequest))> =
            self.tabs.iter().filter_map(|t| Some((t.key.clone(), opened(self, &t.key)?))).collect();
        let mut turned = false;
        for (from, (to, pr)) in found {
            if let Some(ix) = self.tabs.iter().position(|t| t.key == to) {
                if self.reading.detail_key.as_ref() == Some(&from) {
                    self.switch_tab(Some(ix), cx);
                }
                self.close_tabs_where(|k| *k == from, cx);
                continue;
            }
            tracing::info!(target: "murdock::ui", "{} is {} now", from.target(), to.target());
            let keys = self.repos.session(from.repo()).map_or_else(Vec::new, |s| s.task_keys(&pr));
            if let Some(page) = self.change_of_mut(&from) {
                page.opens(pr, keys);
            }
            let front = self.reading.detail_key.as_ref() == Some(&from);
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.key == from) {
                tab.key = to.clone();
                tab.stale = !front;
            }
            self.editing.goes_on(&from, &to);
            if front {
                self.reading.detail_key = Some(to);
                turned = true;
            }
        }
        turned
    }

    pub(super) fn read_moved(&mut self, moved: &[(usize, u64)], settled: bool, cx: &mut Context<Self>) {
        let keys: Vec<DetailKey> = moved.iter().map(|&(repo, id)| DetailKey::Pr { repo, id }).collect();
        self.read_pages(&keys, settled, cx);
    }

    /// When the page in front was last begun to be read, which brings its builds: those asked for before are older.
    fn page_begun(&self) -> Option<Instant> {
        self.reading.detail.as_ref().and_then(|page| page.last_begun)
    }

    pub(super) fn read_pages(&mut self, keys: &[DetailKey], settled: bool, cx: &mut Context<Self>) {
        self.reading.drop_kept(|k| keys.contains(k));
        let front = self.active;
        for (ix, tab) in self.tabs.iter_mut().enumerate() {
            if Some(ix) != front && keys.contains(&tab.key) && !matches!(tab.read.state, Load::Loading) {
                tab.stale = true;
            }
        }
        self.running.follow.moved.extend(keys.iter().cloned());
        let Some(key) = self.reading.detail_key.clone().filter(|k| self.running.follow.moved.contains(k))
        else {
            return;
        };
        let busy = self.ops.busy_in(key.repo());
        if !reads_now(settled && keys.contains(&key), busy, self.reading.reading_detail()) {
            return;
        }
        tracing::info!(target: "murdock::ui", "host says {} moved: reading it again", key.target());
        self.reload_detail(cx);
    }

    pub(super) fn follow_builds(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let f = &mut self.running.follow;
        f.pushed.retain(|_, t| now.saturating_duration_since(*t) < EXPECT_FOR);
        let Some(DetailKey::Pr { repo, id }) = self.reading.detail_key.clone() else { return };
        if f.on != Some((repo, id)) {
            f.on = Some((repo, id));
            f.wait = builds_first();
            f.next = Some(now + builds_first());
        }
        let expected = f.pushed.contains_key(&(repo, id));
        if f.asking || f.next.is_some_and(|t| now < t) {
            return;
        }
        // It brings them.
        if self.reading.reading_detail() {
            return;
        }
        if !self.attended() {
            return;
        }
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        // Only as long as one may still begin by itself: after that a push or the button asks.
        let soon = c.unbuilt == Some(Unbuilt::Soon);
        if !running(&c.builds) && !expected && !soon {
            return;
        }
        let Some(pr) = c.pr.clone() else { return };
        let Some(session) = self.repos.session(repo) else { return };
        let page = self.page_begun();
        let f = &mut self.running.follow;
        f.asking = true;
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .off(move || {
                    if expected || soon {
                        session.forge.forget_builds(id);
                    }
                    let listed = timed(format!("builds #{id}"), || session.forge.builds(id))?;
                    let begun = running(&listed);
                    anyhow::Ok((session.newest_builds(&pr, Ok(listed))?, begun))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let f = &mut this.running.follow;
                f.asking = false;
                let (read, begun) = match read {
                    Ok(b) => b,
                    Err(e) => {
                        tracing::debug!(target: "murdock::ui", "builds #{id}: {e:#}");
                        f.wait = BUILDS_MOST;
                        f.next = Some(Instant::now() + BUILDS_MOST);
                        return;
                    }
                };
                if f.on != Some((repo, id)) || this.reading.detail_key != Some(DetailKey::Pr { repo, id }) {
                    return;
                }
                if begun {
                    f.pushed.remove(&(repo, id));
                }
                if this.page_begun() != page {
                    return;
                }
                let Some(Load::Ready(c)) = this.reading.detail_mut() else { return };
                let changed = (&c.builds, c.unbuilt) != (&read.0, read.1);
                let f = &mut this.running.follow;
                f.wait = if changed { builds_first() } else { (f.wait * 2).min(BUILDS_MOST) };
                f.next = Some(Instant::now() + f.wait);
                if changed {
                    tracing::info!(target: "murdock::ui", "builds #{id} changed");
                    this.set_builds(read, cx);
                    crate::frames::notify(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn reread_builds(&mut self, cx: &mut Context<Self>) {
        let Some(DetailKey::Pr { repo, id }) = self.reading.detail_key.clone() else { return };
        let Some(session) = self.repos.session(repo) else { return };
        let Some(Load::Ready(Change { pr: Some(pr), .. })) = self.reading.detail() else { return };
        let pr = pr.clone();
        if self.reads_builds() {
            return;
        }
        let page = self.page_begun();
        self.running.follow.asking = true;
        crate::frames::notify(cx);
        cx.spawn(async move |this, cx| {
            let read = cx.background_executor().off(move || session.reread_builds(&pr)).await;
            let _ = this.update(cx, |this, cx| {
                let f = &mut this.running.follow;
                f.asking = false;
                f.wait = builds_first();
                f.next = Some(Instant::now() + builds_first());
                match read {
                    Ok(builds) => {
                        if this.reading.detail_key == Some(DetailKey::Pr { repo, id })
                            && this.page_begun() == page
                        {
                            this.set_builds(builds, cx);
                        }
                        this.answer(format!("#{id}: builds read again"));
                    }
                    Err(e) => this.fail_with("read the builds", &e),
                }
                crate::frames::notify(cx);
            });
        })
        .detach();
    }

    pub(super) fn rerun_build(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(DetailKey::Pr { repo, id }) = self.reading.detail_key.clone() else { return };
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let Some(build) = c.builds.get(ix).cloned() else { return };
        let Some(session) = self.repos.session(repo) else { return };
        tracing::info!(target: "murdock::ui", "rerun build on #{id}");
        let spec =
            super::runner::OpSpec::on_pr(repo, id, "rerun-build", format!("running {} again", build.name));
        let name = build.name.clone();
        self.run_op(
            spec,
            move || {
                session.forge.rerun_build(&build)?;
                session.forge.forget_builds(id);
                Ok(())
            },
            move |this, result: anyhow::Result<()>, cx| {
                match result {
                    Ok(()) => {
                        this.running.follow.pushed(repo, id);
                        this.running.follow.next = None;
                        this.follow_builds(cx);
                        this.answer(format!("Running {name} again"));
                    }
                    Err(e) => this.fail_with("rerun-build", &e),
                }
                crate::frames::notify(cx);
            },
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_running_build_keeps_them_followed() {
        let b = |state| Build::new("ci", state);
        assert!(running(&[b(BuildState::Passed), b(BuildState::Running)]));
        assert!(!running(&[b(BuildState::Passed), b(BuildState::Failed)]));
        assert!(!running(&[]));
    }

    #[test]
    fn a_moved_page_waits_for_a_write_unless_the_write_is_its_own_merge() {
        assert!(reads_now(false, false, false), "nothing in the way");
        assert!(!reads_now(false, true, false), "a write in its repository holds it");
        assert!(reads_now(true, true, false), "the stack merge that moved it does not");
        assert!(!reads_now(true, false, true) && !reads_now(false, false, true), "one read at a time");
    }
}
