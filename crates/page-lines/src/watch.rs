//! The part of a page program that waits outside. It starts the rest, and ends all of it when the app is
//! gone or when the page takes too much memory. Both page programs use it.

use std::fs::File;
use std::os::fd::AsRawFd as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

/// Why a page that took too much is ended, as the app shows it.
pub const OVER_MEMORY: &str = "the page's process used more memory than it may";
pub const OVER_PROCESSES: &str = "the page started more processes than it may";

/// What all processes of a page may have together. WebKit itself ends the one the page's scripts run in
/// at 2 GB, but looks only between two things a page does, which a loop without an end never lets it.
const MOST: u64 = 3 << 30;
/// A page has about ten. Each is held open here, of which a process may have 1024.
const MOST_PROCESSES: usize = 500;
/// How fast a page is taken to fill memory, in bytes a second: the less it has left, the sooner is looked.
/// One with many threads can be faster for a moment. Then the kernel's own choice stands behind this.
const FASTEST: u64 = 8 << 30;
const SOONEST: Duration = Duration::from_millis(10);
const LATEST: Duration = Duration::from_millis(250);
/// How often new processes are looked for, which takes longer: every process of the machine is asked for
/// its parent. Far from the limit, and near it.
const COUNTED: Duration = Duration::from_secs(1);
const COUNTED_NEAR: Duration = Duration::from_millis(100);

/// Run `page` until it ends, and say how: its exit code, or why it was ended. Nothing it started stays,
/// also what it started and no longer waits for.
pub fn run_watched(page: &mut Command) -> Result<i32, String> {
    // When the machine runs out of memory the page goes, not the app: its processes take this over.
    let _ = std::fs::write("/proc/self/oom_score_adj", "1000");
    // SAFETY: plain calls, the last between fork and exec. What loses its parent becomes this process's
    // child, which stays on the kernel's list until it is waited for, and the page does not outlive this
    // process.
    let mut started = unsafe {
        libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1);
        libc::signal(libc::SIGCHLD, libc::SIG_DFL);
        page.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
        page.spawn().map_err(|e| format!("no sandbox for the page: {e}"))?
    };
    let ended = watch(&started);
    let code = match ended {
        Ended::ByItself => started.wait().ok().and_then(|s| s.code()),
        Ended::AppGone | Ended::Over(_) => None,
    };
    end_all();
    match ended {
        Ended::Over(why) => Err(why.into()),
        Ended::ByItself | Ended::AppGone => Ok(code.unwrap_or(1)),
    }
}

enum Ended {
    ByItself,
    /// Nobody writes to the page or reads what it says any more. The program inside sees that too, unless
    /// it hangs or is no longer its own.
    AppGone,
    Over(&'static str),
}

fn watch(page: &Child) -> Ended {
    const UNSEEN: Ended = Ended::Over("its end could not be watched for");
    let most = most();
    // SAFETY: a plain call; the descriptor lives as long as this process, which ends soon after.
    let ended = unsafe { libc::syscall(libc::SYS_pidfd_open, page.id(), 0) } as libc::c_int;
    let (mut next, mut counted, mut all) = (SOONEST, None::<Instant>, Vec::new());
    if ended < 0 {
        return UNSEEN;
    }
    loop {
        let mut on = [(0, 0), (1, 0), (ended, libc::POLLIN)].map(|(fd, events)| libc::pollfd {
            fd,
            events,
            revents: 0,
        });
        // SAFETY: an array of three that outlives the call.
        match unsafe { libc::poll(on.as_mut_ptr(), 3, next.as_millis() as libc::c_int) } {
            0 => {}
            n if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => {
                continue;
            }
            n if n < 0 => return UNSEEN,
            _ if on[2].revents != 0 => return Ended::ByItself,
            _ => return Ended::AppGone,
        }
        let again = if next < LATEST { COUNTED_NEAR } else { COUNTED };
        if counted.is_none_or(|at| at.elapsed() > again) {
            (all, counted) = (below(Path::new("/proc")), Some(Instant::now()));
            if all.len() > MOST_PROCESSES {
                return Ended::Over(OVER_PROCESSES);
            }
        }
        let Some(left) = most.checked_sub(used(&all, most)) else {
            return Ended::Over(OVER_MEMORY);
        };
        next = Duration::from_millis(left * 1000 / FASTEST).clamp(SOONEST, LATEST);
    }
}

/// One process, by its folder in `/proc`. Opened, that stays this one's, for reading and for a signal: once
/// the process has ended it is nobody's, also after its number went to another.
struct Process {
    pid: u32,
    at: PathBuf,
    open: File,
}

impl Process {
    fn open(proc: &Path, pid: u32) -> Option<Process> {
        let open = File::open(proc.join(pid.to_string())).ok()?;
        Some(Process { pid, at: format!("/proc/self/fd/{}", open.as_raw_fd()).into(), open })
    }

    /// False when it has ended before.
    fn end(&self) -> bool {
        let none = std::ptr::null::<libc::siginfo_t>();
        // SAFETY: a plain call on a descriptor that lives as long as `self`.
        unsafe {
            libc::syscall(libc::SYS_pidfd_send_signal, self.open.as_raw_fd(), libc::SIGKILL, none, 0) == 0
        }
    }
}

/// The processes below this one, whoever started them. A number may go to another at any time, so none is
/// kept from one look to the next, and one found by its number is opened and then asked again. What is below
/// this process stays so: it gets the children of those that end.
fn below(proc: &Path) -> Vec<Process> {
    let all = parents(proc);
    let mut found: Vec<Process> = Process::open(proc, std::process::id()).into_iter().collect();
    let mut next = 0;
    while let Some(above) = found.get(next) {
        let under = all.iter().filter(|(_, of)| *of == above.pid);
        // In this order: `above` is still there after its number was read, so the number was its own.
        let is_under = |p: &Process| parent(&p.at) == Some(above.pid) && parent(&above.at).is_some();
        let under: Vec<_> = under.filter_map(|(pid, _)| Process::open(proc, *pid)).filter(is_under).collect();
        found.extend(under);
        next += 1;
    }
    found.into_iter().skip(1).collect()
}

/// Every process in `proc` but this one, and its parent.
fn parents(proc: &Path) -> Vec<(u32, u32)> {
    let names = std::fs::read_dir(proc).into_iter().flatten().flatten().map(|e| e.file_name());
    let pids =
        names.filter_map(|name| name.to_str()?.parse::<u32>().ok()).filter(|pid| *pid != std::process::id());
    pids.filter_map(|pid| Some((pid, parent(&proc.join(pid.to_string()))?))).collect()
}

fn parent(at: &Path) -> Option<u32> {
    // The name before it may hold anything, also a bracket.
    let stat = std::fs::read_to_string(at.join("stat")).ok()?;
    stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

/// End every process below this one. Done when the kernel knows of no child: what was left alone by its
/// parent is one.
fn end_all() {
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(5) {
        // SAFETY: a plain call, which takes a child that has ended off the kernel's list.
        match unsafe { libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) } {
            0 => {}
            n if n < 0 => return,
            _ => continue,
        }
        for process in below(Path::new("/proc")) {
            process.end();
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// What `all` have in memory and in swap. Memory they share is counted once for each, which costs little
/// to read, and when that is over `most` by its share.
fn used(all: &[Process], most: u64) -> u64 {
    let whole = |p: &Process| sum(&p.at.join("status"), ["VmRSS:", "VmSwap:"]).unwrap_or(0);
    let quick = all.iter().map(whole).sum();
    if quick <= most {
        return quick;
    }
    let share = |p: &Process| sum(&p.at.join("smaps_rollup"), ["Pss:", "SwapPss:"]);
    all.iter().map(|p| share(p).unwrap_or_else(|| whole(p))).sum()
}

/// The lines `names` of `file` together, in bytes. None when it has the first of them not.
fn sum(file: &Path, names: [&str; 2]) -> Option<u64> {
    let text = std::fs::read_to_string(file).ok()?;
    Some((line(&text, names[0])? + line(&text, names[1]).unwrap_or(0)) * 1024)
}

/// The number in the line `name` of `text`.
fn line(text: &str, name: &str) -> Option<u64> {
    text.lines().find_map(|l| l.strip_prefix(name))?.trim().trim_end_matches("kB").trim().parse().ok()
}

/// A check asks for less, so that it never fills the machine it runs on. A release has no such door.
fn most() -> u64 {
    let asked = cfg!(debug_assertions).then(|| std::env::var("PAGE_INLINE_TEST_MEMORY_MB").ok()).flatten();
    asked.and_then(|mb| mb.parse::<u64>().ok()).map_or(MOST, |mb| mb << 20)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt as _;
    use std::process::Stdio;

    /// A folder like `/proc` for one test, gone with the value.
    struct Proc(tempfile::TempDir);

    impl Proc {
        fn new() -> Proc {
            Proc(tempfile::tempdir().unwrap())
        }

        fn has(&self, pid: u32, file: &str, text: String) {
            let at = self.0.path().join(pid.to_string());
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join(file), text).unwrap();
        }

        /// `pid` is the process that started at `since`, a child of `parent`, and no other.
        fn is(&self, pid: u32, parent: u32, since: u64) {
            let _ = std::fs::remove_dir_all(self.0.path().join(pid.to_string()));
            let stat = format!("{pid} (a) 1 (b)) S {parent} 1 1 0 -1 4194560 {}{since} 0 0", "0 ".repeat(12));
            self.has(pid, "stat", stat);
        }

        /// The numbers of those found below this process.
        fn below(&self) -> Vec<u32> {
            let mut found: Vec<u32> = below(self.0.path()).iter().map(|p| p.pid).collect();
            found.sort();
            found
        }
    }

    #[test]
    fn shared_memory_counts_once_and_swapped_memory_counts() {
        // Of each what it has, what of that is its share, and what is swapped out.
        let used = |all: &[(u64, Option<u64>, u64)], most: u64| {
            let proc = Proc::new();
            proc.is(std::process::id(), 1, 1);
            for (pid, (rss, pss, swap)) in (1..).zip(all) {
                proc.is(pid, std::process::id(), 1);
                proc.has(pid, "status", format!("Name:\tpage\nVmRSS:\t  {rss} kB\nVmSwap:\t {swap} kB\n"));
                if let Some(pss) = pss {
                    let maps =
                        format!("5-7 ---p [rollup]\nRss: {rss} kB\nPss:  {pss} kB\nSwapPss: {swap} kB\n");
                    proc.has(pid, "smaps_rollup", maps);
                }
            }
            // One that has just ended: it has a name and no memory.
            proc.is(99, std::process::id(), 1);
            proc.has(99, "status", "Name:\tgone\n".into());
            used(&below(proc.0.path()), most * 1024) / 1024
        };
        let forked = [(100, Some(40), 0), (100, Some(40), 0), (90, Some(30), 0)];
        assert_eq!(used(&forked, 290), 290, "under the limit the quick number does");
        assert_eq!(used(&forked, 289), 110, "ten pages of three are not thirty");
        assert_eq!(used(&[(10, Some(10), 500)], 100), 510, "pushed out to the disk is not gone");
        assert_eq!(used(&[(300, None, 0), (10, Some(5), 0)], 100), 305, "unreadable counts whole");
        assert_eq!(used(&[], 100), 0);
    }

    const N: u32 = 5_000_000;

    #[test]
    fn every_process_below_is_found_whatever_its_number_and_no_other() {
        let (proc, me) = (Proc::new(), std::process::id());
        proc.is(1, 0, 1);
        proc.is(me, 1, 2);
        proc.is(N + 1, 1, 3);
        proc.is(N + 9, me, 3);
        proc.is(N + 5, N + 9, 4);
        proc.is(N + 2, N + 5, 5);
        proc.is(N + 3, N + 1, 5);
        assert_eq!(proc.below(), [N + 2, N + 5, N + 9], "a child may have a lower number than its parent");
        std::fs::remove_dir_all(proc.0.path().join((N + 5).to_string())).unwrap();
        assert_eq!(proc.below(), [N + 9], "its parent ended while the list was read: not found yet");
        proc.is(N + 2, me, 5);
        proc.is(N + 4, N + 2, 6);
        assert_eq!(proc.below(), [N + 2, N + 4, N + 9], "and the next look finds it, and what it starts");
    }

    #[test]
    fn a_number_that_comes_back_is_another_process() {
        let (proc, me) = (Proc::new(), std::process::id());
        proc.is(me, 1, 2);
        proc.is(N + 1, me, 3);
        proc.is(N + 2, 1, 3);
        proc.has(N + 1, "status", "VmRSS: 7 kB\n".into());
        let kept = below(proc.0.path());
        assert_eq!((proc.below(), used(&kept, 1 << 30)), (vec![N + 1], 7 * 1024));
        // The page's has ended and a stranger has its number, and the other way round.
        proc.is(N + 1, 1, 400);
        proc.has(N + 1, "status", "VmRSS: 900 kB\n".into());
        proc.is(N + 2, me, 400);
        assert_eq!(proc.below(), [N + 2]);
        assert_eq!(used(&kept, 1 << 30), 0, "what was found before is not the stranger");
    }

    #[test]
    fn a_signal_reaches_the_process_that_was_found_and_never_its_number() {
        let mut cat = Command::new("cat").stdin(Stdio::piped()).spawn().unwrap();
        let found = below(Path::new("/proc")).into_iter().find(|p| p.pid == cat.id()).unwrap();
        assert!(found.end());
        assert_eq!(cat.wait().unwrap().signal(), Some(libc::SIGKILL));
        assert!(!found.end(), "waited for, its number is free, and nobody is told");
        // A process that is there and not below this one, as a stranger with the number of one would be.
        // SAFETY: a plain call.
        let stranger = unsafe { libc::getppid() } as u32;
        assert!(below(Path::new("/proc")).iter().all(|p| p.pid != stranger));
    }
}
