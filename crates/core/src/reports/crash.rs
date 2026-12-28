use super::{Desk, Report, Scrub};
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant};

struct Armed {
    desk: Desk,
    version: &'static str,
    scrub: RwLock<Scrub>,
    since: Instant,
}

static ARMED: OnceLock<Armed> = OnceLock::new();
static CRASH_REPORTS_ON: AtomicBool = AtomicBool::new(true);
static LAST_PANIC_MS: AtomicU64 = AtomicU64::new(0);
const AFTERMATH: Duration = Duration::from_secs(10);
static SIGNAL_NOTE_FD: AtomicI32 = AtomicI32::new(-1);

pub fn arm(desk: Desk, version: &'static str, scrub: Scrub) {
    let running = desk.dir.join("running");
    let armed = Armed { desk, version, scrub: RwLock::new(scrub), since: Instant::now() };
    if ARMED.set(armed).is_err() {
        return;
    }
    if fs::create_dir_all(&running).is_ok()
        && let Ok(mut file) = fs::File::create(running.join(std::process::id().to_string()))
        && file.try_lock().is_ok()
        && std::io::Write::write_all(&mut file, format!("{version}\n").as_bytes()).is_ok()
    {
        SIGNAL_NOTE_FD.store(std::os::fd::IntoRawFd::into_raw_fd(file), Ordering::SeqCst);
        signals::watch();
    }
}

/// A fatal signal waits for the log even where no crash report is kept.
pub(crate) fn watch_signals() {
    signals::watch();
}

pub fn set(on: bool, scrub: Scrub) {
    CRASH_REPORTS_ON.store(on, Ordering::SeqCst);
    if let Some(armed) = ARMED.get() {
        *armed.scrub.write().unwrap_or_else(|e| e.into_inner()) = scrub;
    }
}

pub fn panicked(message: &str, thread: &str, backtrace: impl FnOnce() -> String) {
    let Some(armed) = ARMED.get() else { return };
    if !CRASH_REPORTS_ON.load(Ordering::SeqCst) || aftermath_signal_safe(armed) {
        return;
    }
    LAST_PANIC_MS.store(now(armed), Ordering::SeqCst);
    let Ok(scrub) = armed.scrub.try_read() else { return };
    let report = Report::crash(armed.version, &super::scrub::known(message), thread, &backtrace(), &scrub);
    if let Err(e) = armed.desk.crashed(&report) {
        eprintln!("the crash report was not written: {e:#}");
    }
}

fn now(armed: &Armed) -> u64 {
    armed.since.elapsed().as_millis() as u64 + 1
}

fn aftermath_signal_safe(armed: &Armed) -> bool {
    let last = LAST_PANIC_MS.load(Ordering::SeqCst);
    last != 0 && now(armed) - last < AFTERMATH.as_millis() as u64
}

pub fn tail(path: &std::path::Path) -> Option<String> {
    use std::io::{Read as _, Seek as _};
    let mut file = fs::File::open(path).ok()?;
    let from = file.metadata().ok()?.len().saturating_sub(super::LOG as u64);
    file.seek(std::io::SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    file.take(super::LOG as u64).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    Some(if from == 0 { text.into_owned() } else { text.split_once('\n').map_or("", |(_, t)| t).into() })
}

pub fn ended(desk: &Desk) {
    for file in fs::read_dir(desk.dir.join("running")).into_iter().flatten().flatten() {
        let path = file.path();
        let Ok(open) = fs::File::open(&path) else { continue };
        if open.try_lock().is_err() {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap_or_default();
        if text.is_empty() {
            continue;
        }
        let _ = fs::remove_file(&path);
        let mut lines = text.lines();
        let (Some(version), Some(signal)) = (lines.next(), lines.next()) else { continue };
        let message = format!("ended by {}", name(signal.trim()));
        let mut report = Report::crash(version, &message, "unknown", "", &Scrub::default());
        if let Ok(at) = open.metadata().and_then(|m| m.modified()) {
            report.at = super::rfc3339(at.into());
        }
        if let Err(e) = desk.crashed(&report) {
            tracing::warn!(target: "murdock::reports", "writing down a crash: {e:#}");
        }
    }
}

fn name(signal: &str) -> String {
    let known = [
        (libc::SIGSEGV, "SIGSEGV"),
        (libc::SIGBUS, "SIGBUS"),
        (libc::SIGILL, "SIGILL"),
        (libc::SIGFPE, "SIGFPE"),
        (libc::SIGABRT, "SIGABRT"),
        (libc::SIGTRAP, "SIGTRAP"),
    ];
    let n = signal.parse::<i32>().unwrap_or(-1);
    known.iter().find(|(k, _)| *k == n).map_or(format!("signal {signal}"), |(_, s)| s.to_string())
}

#[deny(clippy::undocumented_unsafe_blocks)]
mod signals {
    use super::{ARMED, CRASH_REPORTS_ON, SIGNAL_NOTE_FD, aftermath_signal_safe};
    use std::sync::OnceLock;
    use std::sync::atomic::Ordering;

    /// SIGTRAP is how the libraries of an Apple silicon Mac give up.
    const WATCHED: [i32; 6] =
        [libc::SIGTRAP, libc::SIGSEGV, libc::SIGBUS, libc::SIGILL, libc::SIGFPE, libc::SIGABRT];

    const MACOS_SI_USER: i32 = 0x10001;

    static BEFORE: OnceLock<[Option<libc::sigaction>; WATCHED.len()]> = OnceLock::new();

    /// Before wasmtime's handlers, which handle their own traps and pass the rest on to these.
    pub(super) fn watch() {
        let before = BEFORE.get_or_init(|| WATCHED.map(current_action));
        for (signal, was) in WATCHED.into_iter().zip(before) {
            if was.is_some() {
                install(signal);
            }
        }
    }

    fn current_action(signal: i32) -> Option<libc::sigaction> {
        // SAFETY: a null new action only reads the current one into `was`, plain data zeroed first.
        unsafe {
            let mut was: libc::sigaction = std::mem::zeroed();
            (libc::sigaction(signal, std::ptr::null(), &mut was) == 0).then_some(was)
        }
    }

    fn install(signal: i32) {
        // SAFETY: plain data zeroed, then every field the kernel reads is set before it is handed over.
        unsafe {
            let mut new: libc::sigaction = std::mem::zeroed();
            new.sa_sigaction = note_async_signal_safe as *const () as usize;
            new.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
            libc::sigemptyset(&mut new.sa_mask);
            libc::sigaction(signal, &new, std::ptr::null_mut());
        }
    }

    extern "C" fn note_async_signal_safe(signal: i32, info: *mut libc::siginfo_t, _: *mut libc::c_void) {
        // SAFETY: the kernel's own, for as long as this runs.
        let code = if info.is_null() { 0 } else { unsafe { (*info).si_code } };
        // A Mac may give a fault the code 0; on Linux every code at or below 0 is not a fault's.
        let sent_by_another_process =
            if cfg!(target_os = "macos") { code == MACOS_SI_USER } else { code <= 0 };
        if signal != libc::SIGABRT && sent_by_another_process {
            return;
        }
        if CRASH_REPORTS_ON.load(Ordering::SeqCst) && !ARMED.get().is_some_and(aftermath_signal_safe) {
            let text = [b'0' + (signal / 10) as u8, b'0' + (signal % 10) as u8, b'\n'];
            // SAFETY: a file descriptor nobody closes, and three bytes on this stack.
            unsafe { libc::write(SIGNAL_NOTE_FD.load(Ordering::SeqCst), text.as_ptr().cast(), text.len()) };
        }
        crate::logfile::settle_signal_safe();
        let Some(i) = WATCHED.iter().position(|s| *s == signal) else { return };
        let Some(Some(was)) = BEFORE.get().map(|b| &b[i]) else { return };
        // SAFETY: the action read before this handler; a fault recurs on return and an abort is raised again, to it.
        unsafe {
            libc::sigaction(signal, was, std::ptr::null_mut());
            if signal == libc::SIGABRT {
                libc::raise(signal);
            }
        }
    }
}
