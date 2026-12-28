//! A program with all it started, also what left its group: Gradle's daemon makes a session of its own.
//!
//! None outlives this app. One that ends in order, or by a signal it can hear, ends them (`end_at_a_signal`). Where it is
//! killed, the system ends the program itself on Linux, and what that had started is ended by the next that starts
//! (`end_what_is_left`): who they are is kept in a file while they run.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// How often it is looked who is new. All programs of the computer are gone through for it, in some milliseconds.
const LOOK: Duration = Duration::from_secs(1);
/// How long it is waited for what was killed.
const GOING: Duration = Duration::from_secs(2);

/// A process that runs. A number is given again, so when it started says which one is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct One {
    pid: u32,
    #[serde(skip)]
    parent: u32,
    started: u64,
    #[serde(skip)]
    memory: u64,
}

impl One {
    fn is(&self, other: &One) -> bool {
        (self.pid, self.started) == (other.pid, other.started)
    }

    /// As it is now, unless it is gone.
    fn now(&self) -> Option<One> {
        one(self.pid).filter(|now| now.is(self))
    }
}

/// Adds what those of `of` and `seen` started, and what that did. Whether there was any.
fn find(of: Option<&One>, seen: &mut Vec<One>, all: &[One]) -> bool {
    let had = seen.len();
    let mut left: Vec<One> = of.into_iter().chain(&*seen).copied().collect();
    while let Some(parent) = left.pop() {
        for o in all {
            if o.parent == parent.pid && o.started >= parent.started && !seen.iter().any(|s| s.is(o)) {
                seen.push(*o);
                left.push(*o);
            }
        }
    }
    seen.len() > had
}

/// What is kept of the programs that run, for the next that starts.
#[derive(Serialize, Deserialize)]
struct Kept {
    /// The start of the computer they are of: the numbers begin again with the next.
    boot: String,
    by: One,
    all: Vec<One>,
}

impl Kept {
    fn folder() -> Option<PathBuf> {
        Some(crate::brand::cache_dir()?.join("exact/running"))
    }

    fn write(at: &Path, all: Vec<One>) -> Option<()> {
        let kept = Kept { boot: boot(), by: one(std::process::id())?, all };
        crate::remote::write_private(at, &serde_json::to_string(&kept).ok()?).ok()
    }
}

/// In the environment of a tool or a build, which whoever they start inherits: the app they are of.
const MARK: &str = crate::env_var!("STARTED_BY");

impl One {
    fn mark(&self) -> String {
        format!("{}-{}", self.pid, self.started)
    }

    /// Whether it is of that app, where the system tells: Linux does.
    fn has(&self, mark: &str) -> bool {
        let env = std::fs::read(format!("/proc/{}/environ", self.pid)).unwrap_or_default();
        env.split(|b| *b == 0).any(|one| one == format!("{MARK}={mark}").as_bytes())
    }
}

/// Which start of the computer this is, where the time a process started does not say it.
fn boot() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default()
}

/// Ends what an app that was killed left running. One that still runs keeps its own.
pub(super) fn end_what_is_left() {
    let files =
        Kept::folder().and_then(|folder| std::fs::read_dir(folder).ok()).into_iter().flatten().flatten();
    // Any other is one that is being written.
    let is_whole = |file: &PathBuf| file.extension().is_some_and(|e| e == "json");
    for file in files.map(|file| file.path()).filter(is_whole) {
        let kept = std::fs::read(&file).ok().and_then(|text| serde_json::from_slice::<Kept>(&text).ok());
        let is_now = |kept: &Kept| kept.boot == boot();
        if kept.as_ref().is_some_and(|kept| is_now(kept) && kept.by.now().is_some()) {
            continue;
        }
        let kept = kept.filter(is_now);
        // What began in its last second is in no file.
        let marked = kept.iter().flat_map(|kept| {
            let mark = kept.by.mark();
            all().into_iter().filter(move |one| one.has(&mark))
        });
        let marked: Vec<One> = marked.collect();
        let mut seen: Vec<One> = kept.into_iter().flat_map(|kept| kept.all).chain(marked).collect();
        seen.retain(|s| s.now().is_some());
        if !seen.is_empty() {
            tracing::info!(target: "murdock::intel", "{} programs of a build are ended, whose app was killed", seen.len());
        }
        let began = Instant::now();
        let send = |seen: &[One], signal| {
            seen.iter().filter(|s| s.now().is_some()).for_each(|s| send(s.pid as i32, signal));
        };
        send(&seen, STOP);
        while find(None, &mut seen, &all()) && began.elapsed() < GOING {
            send(&seen, STOP);
        }
        send(&seen, KILL);
        let _ = std::fs::remove_file(file);
    }
}

/// So that the next that starts knows all of it, where this app is killed. Never for a login shell of the person's: what
/// that starts and leaves running, such as `ssh-agent`, is theirs.
pub(super) fn mark(cmd: &mut Command) {
    if cfg!(target_os = "linux") {
        one(std::process::id()).map(|app| cmd.env(MARK, app.mark()));
    }
}

/// Linux ends it with the thread that starts it, also where this program is killed, unless it starts itself anew from
/// another thread, as Go does for a newer Go (`end_what_is_left`). Elsewhere it ends by itself once
/// nobody holds the other end of its input, as TypeScript's does within 50 ms.
#[cfg(target_os = "linux")]
pub(super) fn dies_with_us(cmd: &mut Command) {
    use std::os::unix::process::CommandExt as _;
    let us = std::process::id();
    // SAFETY: between fork and exec, plain calls on values of its own.
    unsafe {
        cmd.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            // One whose parent ended is handed to it, so that it is found below it.
            if libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            // This program may have ended before that was said.
            if libc::getppid() as u32 == us { Ok(()) } else { Err(std::io::ErrorKind::NotFound.into()) }
        });
    }
}

#[cfg(not(target_os = "linux"))]
pub(super) fn dies_with_us(_: &mut Command) {}

/// Where a signal would end this app, `stop` comes first. One that is ignored stays so, as `nohup` wants it, and the
/// same signal again ends the app at once.
pub(super) fn end_at_a_signal(stop: fn()) {
    use std::io::Read as _;
    use std::os::fd::IntoRawFd as _;
    use std::sync::atomic::{AtomicI32, Ordering};
    static TO: AtomicI32 = AtomicI32::new(-1);
    extern "C" fn heard(signal: i32) {
        let byte = signal as u8;
        // SAFETY: one plain call, which a signal may make, on a pipe that is never closed.
        unsafe { libc::write(TO.load(Ordering::SeqCst), (&raw const byte).cast(), 1) };
    }
    let Ok((mut from, to)) = std::io::pipe() else { return };
    let waits = crate::work::try_spawn("exact-signal", move || {
        let mut signal = [0];
        if from.read_exact(&mut signal).is_ok() {
            stop();
            let signal = i32::from(signal[0]);
            // SAFETY: plain calls. It ends as it would have without us.
            unsafe {
                libc::signal(signal, libc::SIG_DFL);
                libc::kill(libc::getpid(), signal);
            }
        }
    });
    if waits.is_err() {
        return;
    }
    TO.store(to.into_raw_fd(), Ordering::SeqCst);
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: the structs are plain values, and `heard` makes one plain call.
        unsafe {
            let mut was: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(signal, std::ptr::null(), &mut was) == 0 && was.sa_sigaction == libc::SIG_DFL {
                let mut new: libc::sigaction = std::mem::zeroed();
                new.sa_sigaction = heard as *const () as usize;
                new.sa_flags = libc::SA_RESTART | libc::SA_RESETHAND;
                libc::sigaction(signal, &new, std::ptr::null_mut());
            }
        }
    }
}

pub(super) struct Family {
    child: Child,
    /// All it started that was seen. Where the system does not hand it one whose parent ended (`dies_with_us`), or it
    /// ended itself, that one is known by this alone.
    seen: Vec<One>,
    looked: Option<Instant>,
    kept: Option<PathBuf>,
}

impl Drop for Family {
    fn drop(&mut self) {
        self.kept.take().map(std::fs::remove_file);
    }
}

impl Family {
    pub fn of(child: Child) -> Family {
        let name = format!("{}-{}.json", std::process::id(), child.id());
        let kept = Kept::folder().map(|folder| folder.join(name));
        let family = Family { child, seen: Vec::new(), looked: None, kept };
        family.keep();
        family
    }

    fn keep(&self) {
        let own = one(self.child.id());
        self.kept
            .as_ref()
            .map(|at| Kept::write(at, own.into_iter().chain(self.seen.iter().copied()).collect()));
    }

    pub fn child(&mut self) -> &mut Child {
        &mut self.child
    }

    /// Megabytes that all of them have in memory, where the system says. What they share counts for each.
    pub fn memory(&mut self) -> Option<u64> {
        if self.looked.is_none_or(|at| at.elapsed() >= LOOK) {
            if self.look() {
                self.keep();
            }
            self.looked = Some(Instant::now());
        }
        let own = one(self.child.id())?.memory;
        Some((own + self.seen.iter().filter_map(One::now).map(|o| o.memory).sum::<u64>()) / (1024 * 1024))
    }

    /// Finds what they started since. Whether there was any.
    fn look(&mut self) -> bool {
        // One that was waited for has no number any more.
        let own = matches!(self.child.try_wait(), Ok(None)).then(|| self.child.id());
        let all = all();
        self.seen.retain(|s| all.iter().any(|o| o.is(s)));
        let first = own.and_then(|pid| all.iter().find(|o| o.pid == pid));
        find(first, &mut self.seen, &all)
    }

    fn send(&mut self, signal: i32) {
        // Its group has its number, which is still its until somebody waited for it.
        if matches!(self.child.try_wait(), Ok(None)) {
            send(-(self.child.id() as i32), signal);
        }
        self.seen.iter().filter(|s| s.now().is_some()).for_each(|s| send(s.pid as i32, signal));
    }

    /// Kills them all, and returns once they are gone.
    pub fn end(mut self) {
        let began = Instant::now();
        // One that is stopped starts no other between the look and the end.
        self.send(STOP);
        while self.look() && began.elapsed() < GOING {
            self.send(STOP);
        }
        self.send(KILL);
        let _ = self.child.kill();
        let _ = self.child.wait();
        while began.elapsed() < GOING && self.seen.iter().any(|s| s.now().is_some()) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

const STOP: i32 = libc::SIGSTOP;
const KILL: i32 = libc::SIGKILL;

fn send(pid: i32, signal: i32) {
    // SAFETY: a plain call. It was just seen that the number is still its.
    unsafe {
        libc::kill(pid, signal);
    }
}

/// All that run and that it may look at.
fn all() -> Vec<One> {
    pids().into_iter().filter_map(one).collect()
}

#[cfg(target_os = "linux")]
fn pids() -> Vec<u32> {
    let all = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    all.filter_map(|entry| entry.file_name().to_str()?.parse().ok()).collect()
}

/// None where it is gone, also where only its parent has not asked how it ended.
#[cfg(target_os = "linux")]
fn one(pid: u32) -> Option<One> {
    let stat = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
    // Its name stands in brackets and may have any letter in it.
    let after = stat.iter().rposition(|b| *b == b')')? + 1;
    let rest: Vec<&str> = std::str::from_utf8(&stat[after..]).ok()?.split_ascii_whitespace().collect();
    let number = |at: usize| rest.get(at)?.parse::<u64>().ok();
    if matches!(*rest.first()?, "Z" | "X") {
        return None;
    }
    // SAFETY: asks for one of the system's numbers.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
    Some(One { pid, parent: number(1)? as u32, started: number(19)?, memory: number(21)? * page })
}

#[cfg(target_os = "macos")]
fn pids() -> Vec<u32> {
    // SAFETY: with no room it says how many there are, and it writes no more than it has room for.
    unsafe {
        let many = libc::proc_listallpids(std::ptr::null_mut(), 0).max(0) as usize;
        // Some may start meanwhile.
        let mut all = vec![0i32; many + 256];
        let room = std::mem::size_of_val(&all[..]) as i32;
        let wrote = libc::proc_listallpids(all.as_mut_ptr().cast(), room).max(0) as usize;
        all.truncate(wrote);
        all.into_iter().filter(|pid| *pid > 0).map(|pid| pid as u32).collect()
    }
}

/// None where it is gone, also where only its parent has not asked how it ended, and where it is another person's.
#[cfg(target_os = "macos")]
fn one(pid: u32) -> Option<One> {
    // SAFETY: the struct is plain numbers, and as many bytes as it has are written.
    let info = unsafe {
        let mut info: libc::proc_taskallinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_taskallinfo>() as i32;
        let into = (&raw mut info).cast();
        let read = libc::proc_pidinfo(pid as i32, libc::PROC_PIDTASKALLINFO, 0, into, size);
        (read == size).then_some(info)?
    };
    let (own, task) = (info.pbsd, info.ptinfo);
    let started = own.pbi_start_tvsec * 1_000_000 + own.pbi_start_tvusec;
    let one = One { pid, parent: own.pbi_ppid, started, memory: task.pti_resident_size };
    (own.pbi_status != libc::SZOMB).then_some(one)
}
