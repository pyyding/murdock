use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::trace::Attached;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Waiting,
    Running,
    Done,
    Failed,
    Skipped,
    /// The host was asked and has not said how it went. Nothing failed.
    Asked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub line: String,
    pub ok: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub title: String,
    pub state: State,
    pub note: Option<String>,
    pub commands: Vec<Command>,
    pub requests: usize,
    pub ms: Option<u64>,
    implicit: bool,
    started: Option<Instant>,
}

impl Step {
    pub fn waiting(title: impl Into<String>) -> Self {
        Self::new(title.into(), State::Waiting, false)
    }

    fn new(title: String, state: State, implicit: bool) -> Self {
        let started = (state == State::Running).then(Instant::now);
        Self { title, state, note: None, commands: Vec::new(), requests: 0, ms: None, implicit, started }
    }

    pub fn elapsed(&self) -> std::time::Duration {
        match (self.ms, self.started) {
            (Some(ms), _) => std::time::Duration::from_millis(ms),
            (None, Some(since)) => since.elapsed(),
            (None, None) => std::time::Duration::ZERO,
        }
    }

    fn end(&mut self, state: State) {
        self.state = state;
        self.ms = self.started.map(|s| s.elapsed().as_millis() as u64);
    }
}

pub const CHECKING: &str = "Check the repository";
pub const STOPPED: &str = "Stopped";

#[derive(Default)]
struct Inner {
    steps: Vec<Step>,
    running: Vec<usize>,
    version: u64,
    finished: bool,
    stop: bool,
    at: Option<Instant>,
}

impl Inner {
    fn moved(&mut self) {
        self.version += 1;
        self.at = Some(Instant::now());
    }
}

#[derive(Default)]
pub struct Progress {
    inner: Mutex<Inner>,
}

impl Progress {
    pub fn planned(titles: impl IntoIterator<Item = String>) -> Arc<Self> {
        let p = Self::default();
        p.lock().steps = titles.into_iter().map(|t| Step::new(t, State::Waiting, false)).collect();
        Arc::new(p)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn snapshot(&self) -> (u64, Vec<Step>) {
        let inner = self.lock();
        (inner.version, inner.steps.clone())
    }

    pub fn version(&self) -> u64 {
        self.lock().version
    }

    pub fn attach(self: &Arc<Self>) -> Attached<Arc<Self>> {
        Attached::to(&CURRENT, Some(self.clone()))
    }

    pub fn plan_more(&self, titles: impl IntoIterator<Item = String>) {
        let mut inner = self.lock();
        inner.finished = false;
        inner.steps.extend(titles.into_iter().map(|t| Step::new(t, State::Waiting, false)));
        inner.moved();
    }

    pub fn reopen(&self) {
        let mut inner = self.lock();
        inner.finished = false;
        inner.moved();
    }

    pub fn ask_stop(&self) {
        let mut inner = self.lock();
        inner.stop = true;
        inner.moved();
    }

    pub fn quiet(&self) -> std::time::Duration {
        self.lock().at.map(|at| at.elapsed()).unwrap_or_default()
    }

    pub fn started(&self) -> bool {
        self.lock().steps.iter().any(|s| s.state != State::Waiting)
    }

    pub fn stopping(&self) -> bool {
        self.lock().stop
    }

    /// The one place a run's end colours its steps. `error` fails the step it left running, or the check
    /// whose last git command failed. What ended well stays so, and the error has a line of its own.
    pub fn finish(&self, error: Option<&str>) {
        let mut inner = self.lock();
        // A request the host still holds did not fail, whatever error carried the news.
        let error = error.filter(|_| !inner.steps.iter().any(|s| s.state == State::Asked));
        let running: Vec<usize> = std::mem::take(&mut inner.running);
        for &ix in &running {
            inner.steps[ix].end(if error.is_some() { State::Failed } else { State::Done });
        }
        let open_implicit = inner.steps.iter().position(|s| s.implicit && s.state == State::Running);
        if let Some(ix) = open_implicit {
            let broke = inner.steps[ix].commands.last().is_some_and(|c| !c.ok);
            let failed = error.is_some() && running.is_empty() && broke;
            inner.steps[ix].end(if failed { State::Failed } else { State::Done });
        }
        if let Some(error) = error {
            let failed = inner.steps.iter().rposition(|s| s.state == State::Failed);
            let ix = running.last().copied().or(failed).unwrap_or_else(|| {
                let at =
                    inner.steps.iter().position(|s| s.state == State::Waiting).unwrap_or(inner.steps.len());
                inner.steps.insert(at, Step::new(STOPPED.into(), State::Failed, true));
                at
            });
            inner.steps[ix].note.get_or_insert_with(|| error.to_string());
        }
        for s in &mut inner.steps {
            if s.state == State::Waiting {
                s.state = State::Skipped;
            }
        }
        inner.finished = true;
        inner.moved();
    }

    /// What became of the request a step was left `Asked` at: it landed, or the host's no.
    pub fn settle_asked(&self, refused: Option<&str>) {
        let mut inner = self.lock();
        inner.moved();
        for s in inner.steps.iter_mut().filter(|s| s.state == State::Asked) {
            s.state = if refused.is_some() { State::Failed } else { State::Done };
            s.note = refused.map(str::to_string);
        }
    }

    fn begin(&self, title: String) -> usize {
        let mut inner = self.lock();
        inner.moved();
        if let Some(ix) = inner.steps.iter().position(|s| s.implicit && s.state == State::Running) {
            inner.steps[ix].end(State::Done);
        }
        let planned = inner.steps.iter().position(|s| s.state == State::Waiting && s.title == title);
        let ix = match planned {
            Some(ix) => {
                inner.steps[ix] = Step::new(title, State::Running, false);
                ix
            }
            None => {
                let at =
                    inner.steps.iter().position(|s| s.state == State::Waiting).unwrap_or(inner.steps.len());
                inner.steps.insert(at, Step::new(title, State::Running, false));
                for r in &mut inner.running {
                    if *r >= at {
                        *r += 1;
                    }
                }
                at
            }
        };
        inner.running.push(ix);
        ix
    }

    fn end(&self, ix: usize, state: State, note: Option<String>) {
        let mut inner = self.lock();
        inner.moved();
        inner.running.retain(|r| *r != ix);
        if let Some(s) = inner.steps.get_mut(ix) {
            s.end(state);
            if note.is_some() {
                s.note = note;
            }
        }
    }

    fn note(&self, ix: usize, note: String) {
        let mut inner = self.lock();
        inner.moved();
        if let Some(s) = inner.steps.get_mut(ix) {
            s.note = Some(note);
        }
    }

    fn current(inner: &mut Inner) -> usize {
        if let Some(&ix) = inner.running.last() {
            return ix;
        }
        if let Some(ix) = inner.steps.iter().position(|s| s.implicit && s.state == State::Running) {
            return ix;
        }
        let at = inner.steps.iter().position(|s| s.state == State::Waiting).unwrap_or(inner.steps.len());
        inner.steps.insert(at, Step::new(CHECKING.into(), State::Running, true));
        at
    }

    fn command(&self, line: String, ok: bool) {
        let mut inner = self.lock();
        if inner.finished {
            return;
        }
        inner.moved();
        let ix = Self::current(&mut inner);
        inner.steps[ix].commands.push(Command { line, ok });
    }

    fn request(&self) {
        let mut inner = self.lock();
        if inner.finished {
            return;
        }
        inner.moved();
        let ix = Self::current(&mut inner);
        inner.steps[ix].requests += 1;
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Arc<Progress>>> = const { RefCell::new(None) };
}

fn current() -> Option<Arc<Progress>> {
    CURRENT.with(|c| c.borrow().clone())
}

pub fn step(title: impl Into<String>) -> Running {
    let progress = current();
    let ix = progress.as_ref().map(|p| p.begin(title.into()));
    Running { at: progress.zip(ix) }
}

/// Said under the step that runs now, if one does.
pub fn note(note: impl Into<String>) {
    let Some(p) = current() else { return };
    let running = p.lock().running.last().copied();
    if let Some(ix) = running {
        p.note(ix, note.into());
    }
}

pub fn stop_asked() -> bool {
    current().is_some_and(|p| p.stopping())
}

pub(crate) fn unseen<T>(f: impl FnOnce() -> T) -> T {
    let _shown = Attached::to(&CURRENT, None);
    f()
}

pub fn run<T>(title: impl Into<String>, f: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    let s = step(title);
    match f() {
        Ok(v) => {
            s.done();
            Ok(v)
        }
        Err(e) => {
            s.fail(format!("{e:#}"));
            Err(e)
        }
    }
}

pub struct Running {
    at: Option<(Arc<Progress>, usize)>,
}

impl Running {
    pub fn note(&self, note: impl Into<String>) {
        if let Some((p, ix)) = &self.at {
            p.note(*ix, note.into());
        }
    }

    pub fn done(mut self) {
        if let Some((p, ix)) = self.at.take() {
            p.end(ix, State::Done, None);
        }
    }

    pub fn done_with(mut self, note: impl Into<String>) {
        if let Some((p, ix)) = self.at.take() {
            p.end(ix, State::Done, Some(note.into()));
        }
    }

    pub fn fail(mut self, reason: impl Into<String>) {
        if let Some((p, ix)) = self.at.take() {
            p.end(ix, State::Failed, Some(reason.into()));
        }
    }

    /// The host has the request and no answer says how it went.
    pub fn asked(mut self) {
        if let Some((p, ix)) = self.at.take() {
            p.end(ix, State::Asked, None);
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some((p, ix)) = self.at.take() {
            p.end(ix, State::Failed, None);
        }
    }
}

pub fn command(args: &[&str], ok: bool) {
    if let Some(p) = current() {
        p.command(format!("git {}", args.join(" ")), ok);
    }
}

pub fn request() {
    if let Some(p) = current() {
        p.request();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn states(p: &Progress) -> Vec<(String, State)> {
        p.snapshot().1.into_iter().map(|s| (s.title, s.state)).collect()
    }

    #[test]
    fn a_step_that_runs_takes_its_planned_line_and_the_rest_are_skipped() {
        let p = Progress::planned(["Rebase b onto a".to_string(), "Push b".to_string()]);
        let _on = p.attach();
        command(&["status"], true);
        let s = step("Rebase b onto a");
        command(&["rebase", "--onto", "a"], true);
        s.done();
        p.finish(None);
        let steps = p.snapshot().1;
        assert_eq!(
            states(&p),
            [
                (CHECKING.to_string(), State::Done),
                ("Rebase b onto a".to_string(), State::Done),
                ("Push b".to_string(), State::Skipped),
            ]
        );
        assert_eq!(steps[0].commands, [Command { line: "git status".into(), ok: true }]);
        assert_eq!(steps[1].commands, [Command { line: "git rebase --onto a".into(), ok: true }]);
    }

    #[test]
    fn a_step_left_by_an_error_fails_and_carries_the_reason() {
        let p = Progress::planned(["Upload b".to_string(), "Open a pull request".to_string()]);
        let _on = p.attach();
        let result: anyhow::Result<()> = (|| {
            let _s = step("Upload b");
            command(&["push"], false);
            anyhow::bail!("origin refused b")
        })();
        p.finish(result.err().map(|e| e.to_string()).as_deref());
        let steps = p.snapshot().1;
        assert_eq!(steps[0].state, State::Failed);
        assert_eq!(steps[0].note.as_deref(), Some("origin refused b"));
        assert_eq!(steps[1].state, State::Skipped);
    }

    #[test]
    fn an_unplanned_step_goes_before_what_waits_and_an_early_error_is_shown() {
        let p = Progress::planned(["Push b".to_string()]);
        let _on = p.attach();
        run("Fetch origin/b", || Ok(())).unwrap();
        assert_eq!(states(&p)[0], ("Fetch origin/b".to_string(), State::Done));

        let early = Progress::planned(["Push b".to_string()]);
        let _on = early.attach();
        early.finish(Some("the working tree has uncommitted changes"));
        let steps = early.snapshot().1;
        assert_eq!((steps[0].title.as_str(), steps[0].state), (STOPPED, State::Failed));
        assert_eq!(steps[1].state, State::Skipped);
    }

    #[test]
    fn an_error_after_every_step_ended_has_a_line_of_its_own() {
        let p = Progress::planned(["Push a".to_string(), "Push b".to_string(), "Push c".to_string()]);
        let _on = p.attach();
        run("Push a", || Ok(())).unwrap();
        run("Push b", || Ok(())).unwrap();
        p.finish(Some("the host went away"));
        let steps = p.snapshot().1;
        assert_eq!([0, 1, 3].map(|ix| steps[ix].state), [State::Done, State::Done, State::Skipped]);
        assert_eq!((steps[2].title.as_str(), steps[2].state), (STOPPED, State::Failed));
        assert_eq!(steps[2].note.as_deref(), Some("the host went away"));
    }

    /// Whatever ended the run, a step whose git commands all succeeded is not red, unless it is the
    /// one the error left.
    #[test]
    fn no_git_command_that_succeeded_is_shown_as_failed() {
        for (asked, ok) in [(true, true), (true, false), (false, true), (false, false)] {
            let p = Progress::planned(["Merge #1 into main".to_string()]);
            let _on = p.attach();
            let merge = step("Merge #1 into main");
            command(&["fetch"], true);
            if asked {
                merge.asked()
            } else {
                merge.done()
            }
            command(&["update-ref", "--stdin"], ok);
            p.finish(Some("not merged"));
            let steps = p.snapshot().1;
            let red: Vec<_> = steps.iter().filter(|s| s.state == State::Failed).collect();
            assert!(red.iter().all(|s| s.commands.iter().all(|c| !c.ok)), "{steps:?}");
            assert_eq!(red.len(), usize::from(!asked), "{steps:?}");
            assert!(red.iter().all(|s| s.note.as_deref() == Some("not merged")), "{steps:?}");
        }
    }

    #[test]
    fn a_step_left_asked_did_not_fail_whatever_error_carried_the_news_and_is_settled_later() {
        for refused in [None, Some("the pull request was declined")] {
            let p = Progress::planned(["Merge #1 into main".to_string(), "Merge #2 into main".to_string()]);
            {
                let _on = p.attach();
                step("Merge #1 into main").asked();
            }
            p.finish(Some("the host took #1 but has not merged it yet"));
            let steps = p.snapshot().1;
            assert_eq!((steps[0].state, steps[0].note.as_deref()), (State::Asked, None));
            assert_eq!(steps[1].state, State::Skipped);

            p.settle_asked(refused);
            let steps = p.snapshot().1;
            let ended = if refused.is_some() { State::Failed } else { State::Done };
            assert_eq!((steps[0].state, steps[0].note.as_deref()), (ended, refused));
        }
    }

    #[test]
    fn with_nobody_listening_a_step_is_nothing() {
        let s = step("Rebase b onto a");
        command(&["status"], true);
        s.done();
    }
}
