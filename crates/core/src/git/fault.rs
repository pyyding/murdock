//! Where a test stops the app as a kill would, or has a step fail as a full disk does: each is asked for just
//! before it. A step is a git that changes something, a write to the record undo reads, or the
//! end of a look at origin (`stack::exact`). Nothing in a release.

use std::any::Any;

/// What becomes of the step about to be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    Go,
    /// Nothing of this app runs after, as where it is killed.
    Stop,
    Fail,
}

/// What a thread unwinds with that was stopped: no code of the app may act on it.
pub struct Stopped;

#[cfg(debug_assertions)]
type Asked = Box<dyn FnMut(&str) -> Fate>;

#[cfg(debug_assertions)]
thread_local! {
    static ASKED: std::cell::RefCell<Option<Asked>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn is_stop(panic: &(dyn Any + Send)) -> bool {
    panic.is::<Stopped>()
}

#[cfg(not(debug_assertions))]
pub(crate) fn step(_: impl FnOnce() -> String) -> std::io::Result<()> {
    Ok(())
}

#[cfg(debug_assertions)]
pub(crate) fn step(what: impl FnOnce() -> String) -> std::io::Result<()> {
    // Taken while it answers: what it does itself is no step.
    let Some(mut asked) = ASKED.take() else { return Ok(()) };
    let fate = asked(&what());
    ASKED.set(Some(asked));
    match fate {
        Fate::Go => Ok(()),
        Fate::Stop => std::panic::resume_unwind(Box::new(Stopped)),
        Fate::Fail => Err(std::io::ErrorKind::StorageFull.into()),
    }
}

/// Runs `work` with each of this thread's steps asked of `fate` first. `None` where it was stopped.
#[cfg(debug_assertions)]
pub fn during<T>(fate: impl FnMut(&str) -> Fate + 'static, work: impl FnOnce() -> T) -> Option<T> {
    ASKED.set(Some(Box::new(fate)));
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
    ASKED.set(None);
    match out {
        Ok(out) => Some(out),
        Err(panic) if is_stop(&*panic) => None,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}
