//! Threads whose stack the app sized, for every piece of work that walks something.
//!
//! A stack is fixed when its thread starts, and running past it kills the process: no panic, no
//! unwinding, no crash report of ours. What a thread gets when nobody says:
//!
//! | thread                                   | macOS    | Linux                   |
//! |------------------------------------------|----------|-------------------------|
//! | the main thread (the CLI, the UI)         | 8 MiB    | 8 MiB (`ulimit -s`)     |
//! | `std::thread`, a test's thread           | 2 MiB    | 2 MiB                   |
//! | gpui's background executor               | 512 KiB (GCD) | 2 MiB (its own pool) |
//!
//! So a walk that a test and the CLI ran 190 deep on 2 and 8 MiB took the app down on a Mac
//! (2026-12-16). Work leaves gpui's executor for one of these threads, sized here, and tests run
//! on the smallest (`scripts/check.sh` sets `RUST_MIN_STACK`). A bigger stack is the backstop;
//! the fix is a walk that does not recurse (`scripts/recursion-ratchet.sh`).

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{JoinHandle, Scope, ScopedJoinHandle};
use std::time::Duration;

/// The least stack any of the app's threads has: a GCD worker's on macOS. Deep tests run on it.
pub const SMALLEST_STACK: usize = 512 * 1024;

/// A work thread's stack: the main thread's, which the CLI and the evals run on, so what they
/// prove holds in the app too. Untouched pages cost nothing.
pub const WORK_STACK: usize = 8 * 1024 * 1024;

/// Run `f` on a thread of `WORK_STACK` and wait for it. A panic in `f` goes on in the caller.
pub fn run<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    on_stack(WORK_STACK, "work", f)
}

/// `run`, as a future for an executor; the desktop's `Off::off` hands it gpui's.
pub async fn task<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    run(f)
}

/// A named thread of `WORK_STACK` that lives on its own. Panics, as `std::thread::spawn` does,
/// when the system has no thread to give.
pub fn spawn<T: Send + 'static>(
    name: impl Into<String>,
    f: impl FnOnce() -> T + Send + 'static,
) -> JoinHandle<T> {
    try_spawn(name, f).expect(NO_THREAD)
}

/// `spawn`, saying rather than panicking when the system has no thread to give.
#[allow(clippy::disallowed_methods)]
pub fn try_spawn<T: Send + 'static>(
    name: impl Into<String>,
    f: impl FnOnce() -> T + Send + 'static,
) -> std::io::Result<JoinHandle<T>> {
    std::thread::Builder::new().name(name.into()).stack_size(WORK_STACK).spawn(f)
}

/// A named thread of `WORK_STACK` in `scope`, as `Scope::spawn` makes one.
#[allow(clippy::disallowed_methods)]
pub fn spawn_scoped<'scope, 'env, T: Send + 'scope>(
    scope: &'scope Scope<'scope, 'env>,
    name: impl Into<String>,
    f: impl FnOnce() -> T + Send + 'scope,
) -> ScopedJoinHandle<'scope, T> {
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(WORK_STACK)
        .spawn_scoped(scope, f)
        .expect(NO_THREAD)
}

/// Whom a thread works for: the flow it is billed to, and the look it reads for (`git::look`).
#[derive(Clone)]
pub(crate) struct Asker(Option<std::sync::Arc<crate::trace::Cost>>, Option<crate::git::look::Look>);

impl Asker {
    pub fn here() -> Self {
        Self(crate::trace::current(), crate::git::look::now())
    }

    /// Until what this gives is dropped.
    #[must_use]
    pub fn attach(&self) -> impl Sized + use<> {
        (self.0.clone().map(crate::trace::attach), self.1.clone().map(crate::git::look::attach))
    }
}

/// `f` of each item, at most `at_once` at a time and billed to this flow: a thread that is done takes the next one, so
/// a slow item holds up no other. In the order of `items`; an error is a panic of that item alone.
pub fn each<T: Sync, R: Send>(
    name: &str,
    at_once: usize,
    items: &[T],
    f: impl Fn(&T) -> R + Sync,
) -> Vec<std::thread::Result<R>> {
    let (asker, next, f) = (Asker::here(), AtomicUsize::new(0), &f);
    let takes_the_next = || {
        let _for = asker.attach();
        let mut done = Vec::new();
        loop {
            let ix = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(ix) else { return done };
            done.push((ix, catch_unwind(AssertUnwindSafe(|| f(item)))));
        }
    };
    let mut out: Vec<_> = std::thread::scope(|scope| {
        let threads = at_once.max(1).min(items.len());
        let running: Vec<_> = (0..threads).map(|_| spawn_scoped(scope, name, takes_the_next)).collect();
        running.into_iter().flat_map(|r| r.join().expect("a panic is caught by its item")).collect()
    });
    out.sort_unstable_by_key(|(ix, _)| *ix);
    out.into_iter().map(|(_, r)| r).collect()
}

/// `f`, with `other` run beside it and billed to this flow. No answer of `other` where it panicked.
/// It takes as long as the slower one, also where `f` fails.
pub fn beside<A, B: Send>(
    name: &str,
    other: impl FnOnce() -> B + Send,
    f: impl FnOnce() -> A,
) -> (A, Option<B>) {
    let asker = Asker::here();
    std::thread::scope(|scope| {
        let other = spawn_scoped(scope, name, move || {
            let _for = asker.attach();
            other()
        });
        (f(), other.join().ok())
    })
}

/// This thread gives way to every other from here on: for work nobody waits for, on every core. What the person
/// does meanwhile, in this window or another program, comes first.
pub fn give_way() {
    // SAFETY: both name the calling thread alone, and a refusal leaves it as it was.
    #[cfg(target_os = "linux")]
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
    }
    #[cfg(target_os = "macos")]
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
    }
}

/// How long this thread has run, without the time it stood waiting for a core.
pub fn thread_ran() -> Duration {
    clock(libc::CLOCK_THREAD_CPUTIME_ID)
}

/// Nothing where there is no such clock, as of a thread that has ended.
fn clock(id: libc::clockid_t) -> Duration {
    let mut ran = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: writes the one timespec it is given.
    unsafe { libc::clock_gettime(id, &mut ran) };
    Duration::new(ran.tv_sec as u64, ran.tv_nsec as u32)
}

/// One thread's `thread_ran`, which any other may read while it lives.
#[derive(Debug, Clone, Copy)]
pub struct Ran {
    #[cfg(not(target_os = "macos"))]
    clock: libc::clockid_t,
    #[cfg(target_os = "macos")]
    port: libc::mach_port_t,
}

impl Ran {
    #[cfg(not(target_os = "macos"))]
    pub fn of_this_thread() -> Ran {
        let mut clock = libc::CLOCK_THREAD_CPUTIME_ID;
        // SAFETY: of the calling thread, which is alive, into the one id it is given.
        unsafe { libc::pthread_getcpuclockid(libc::pthread_self(), &mut clock) };
        Ran { clock }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn get(self) -> Duration {
        clock(self.clock)
    }

    #[cfg(target_os = "macos")]
    pub fn of_this_thread() -> Ran {
        // SAFETY: of the calling thread, which is alive; the port stays the thread's own.
        Ran { port: unsafe { libc::pthread_mach_thread_np(libc::pthread_self()) } }
    }

    #[cfg(target_os = "macos")]
    pub fn get(self) -> Duration {
        // SAFETY: whole numbers alone, for which zero is a value.
        let mut info: libc::thread_basic_info = unsafe { std::mem::zeroed() };
        let mut count = libc::THREAD_BASIC_INFO_COUNT;
        // SAFETY: `count` is how many whole numbers `info` has room for. One that has ended is refused.
        unsafe {
            libc::thread_info(self.port, libc::THREAD_BASIC_INFO as _, (&raw mut info).cast(), &mut count)
        };
        let of = |t: libc::time_value_t| Duration::new(t.seconds as u64, t.microseconds as u32 * 1000);
        of(info.user_time) + of(info.system_time)
    }
}

const NO_THREAD: &str = "a thread for work: the process is out of threads or memory";

/// Run `f` on a thread of the smallest stack the app has anywhere: a deep test's ground.
pub fn on_smallest_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    on_stack(SMALLEST_STACK, "smallest stack", f)
}

/// Run `f` on a named thread of `size` and wait for it: for work that needs more than `WORK_STACK`.
#[allow(clippy::disallowed_methods)]
pub fn on_stack<T: Send>(size: usize, name: &str, f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        let thread = std::thread::Builder::new()
            .name(name.into())
            .stack_size(size)
            .spawn_scoped(s, f)
            .expect(NO_THREAD);
        match thread.join() {
            Ok(out) => out,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `n` calls deep, each frame over a KiB.
    fn depth(n: usize) -> usize {
        let pad = std::hint::black_box([0u8; 1024]);
        if n == 0 { pad[0] as usize } else { depth(n - 1) + std::hint::black_box(pad[n % 1024]) as usize }
    }

    #[test]
    fn work_runs_deeper_than_the_smallest_stack_would() {
        // 1500 frames of over a KiB each is past 512 KiB and inside 8 MiB.
        assert_eq!(run(|| depth(1500)), 0);
    }

    #[test]
    fn a_panic_reaches_the_caller() {
        let caught = std::panic::catch_unwind(|| run(|| panic!("inside")));
        assert!(caught.is_err());
    }

    #[test]
    fn borrows_need_not_be_static() {
        let here = String::from("abc");
        assert_eq!(run(|| here.len()), 3);
    }
}
