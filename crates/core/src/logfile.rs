//! The log file. A command writes each line itself. A window hands its lines to a thread, as a write waits for
//! the disk and held one frame for 378 ms.
//!
//! `tracing-appender` does the same but loses what is queued at `process::exit`, at a signal and after a panic, and
//! when full drops the newest lines, which are the ones a crash needs.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

/// About 25,000 lines. Past it the oldest go, and a line in the file says how many.
const MOST_WAITING: usize = 4 << 20;
/// How long an exit, a panic or a crash waits for the disk.
const LAST_WORDS: Duration = Duration::from_secs(2);

static LOG: OnceLock<Log> = OnceLock::new();

pub struct Log {
    to: Mutex<Box<dyn Write + Send>>,
    waiting: Mutex<Waiting>,
    more: Condvar,
    wrote: Condvar,
    has_thread: AtomicBool,
    given: AtomicU64,
    done: AtomicU64,
}

#[derive(Default)]
struct Waiting {
    lines: VecDeque<Box<[u8]>>,
    bytes: usize,
    lost: usize,
}

/// The process's one log. `None` when it has one already.
pub fn open(to: impl Write + Send + 'static) -> Option<&'static Log> {
    LOG.set(Log::new(to)).ok()?;
    LOG.get()
}

/// From here on no caller waits for the disk, and what ends the process waits for the log.
pub fn write_from_its_own_thread() {
    let Some(log) = LOG.get() else { return };
    if let Err(e) = log.start() {
        tracing::warn!(target: "murdock", "the log has no thread of its own: {e}");
        return;
    }
    #[cfg(unix)]
    crate::reports::crash::watch_signals();
    extern "C" fn at_exit() {
        settle();
    }
    // SAFETY: a function with nothing to free, which neither logs nor panics.
    unsafe { libc::atexit(at_exit) };
}

/// Wait until what was logged so far is in the file, or the disk has had its time.
pub fn settle() {
    if let Some(log) = LOG.get() {
        log.settle(LAST_WORDS);
    }
}

#[cfg(unix)]
pub(crate) fn settle_signal_safe() {
    let Some(log) = LOG.get() else { return };
    let given = log.given.load(Ordering::SeqCst);
    const STEP_MS: i32 = 5;
    for _ in 0..LAST_WORDS.as_millis() as i32 / STEP_MS {
        if log.done.load(Ordering::SeqCst) >= given {
            return;
        }
        // SAFETY: no file descriptors, only the wait.
        unsafe { libc::poll(std::ptr::null_mut(), 0, STEP_MS) };
    }
}

impl Log {
    fn new(to: impl Write + Send + 'static) -> Log {
        Log {
            to: Mutex::new(Box::new(to)),
            waiting: Mutex::default(),
            more: Condvar::new(),
            wrote: Condvar::new(),
            has_thread: AtomicBool::new(false),
            given: AtomicU64::new(0),
            done: AtomicU64::new(0),
        }
    }

    fn start(&'static self) -> io::Result<()> {
        if !self.has_thread.swap(true, Ordering::SeqCst)
            && let Err(e) = crate::work::try_spawn("log", || self.write_for_ever())
        {
            self.has_thread.store(false, Ordering::SeqCst);
            return Err(e);
        }
        Ok(())
    }

    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn put(&self, line: &[u8]) -> io::Result<()> {
        if !self.has_thread.load(Ordering::SeqCst) {
            return self.to.lock().unwrap_or_else(|e| e.into_inner()).write_all(line);
        }
        let line: Box<[u8]> = line.into();
        let mut gone = Vec::new();
        let mut waiting = self.waiting();
        waiting.bytes += line.len();
        waiting.lines.push_back(line);
        while waiting.bytes > MOST_WAITING
            && let Some(oldest) = waiting.lines.pop_front()
        {
            waiting.bytes -= oldest.len();
            waiting.lost += 1;
            gone.push(oldest);
        }
        self.given.fetch_add(1, Ordering::SeqCst);
        drop(waiting);
        self.more.notify_one();
        Ok(())
    }

    fn write_for_ever(&self) {
        let mut waiting = self.waiting();
        loop {
            while waiting.lines.is_empty() {
                waiting = self.more.wait(waiting).unwrap_or_else(|e| e.into_inner());
            }
            let Waiting { lines, bytes, lost } = std::mem::take(&mut *waiting);
            let upto = self.given.load(Ordering::SeqCst);
            drop(waiting);
            let mut text = Vec::with_capacity(bytes + 128);
            if lost > 0 {
                let at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
                let _ = writeln!(
                    text,
                    "{at}  WARN murdock: {lost} lines are missing here: the disk was too slow for them"
                );
            }
            lines.iter().for_each(|line| text.extend_from_slice(line));
            let _ = self.to.lock().unwrap_or_else(|e| e.into_inner()).write_all(&text);
            waiting = self.waiting();
            self.done.store(upto, Ordering::SeqCst);
            self.wrote.notify_all();
        }
    }

    fn settle(&self, at_most: Duration) {
        let waiting = self.waiting();
        let given = self.given.load(Ordering::SeqCst);
        let behind = |_: &mut Waiting| self.done.load(Ordering::SeqCst) < given;
        drop(self.wrote.wait_timeout_while(waiting, at_most, behind));
    }
}

impl Write for &Log {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        self.put(line).map(|()| line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Instant;

    /// A disk whose writes wait while the test holds `busy`.
    #[derive(Clone, Default)]
    struct Disk {
        busy: Arc<Mutex<()>>,
        has: Arc<Mutex<Vec<u8>>>,
    }

    impl Write for Disk {
        fn write(&mut self, text: &[u8]) -> io::Result<usize> {
            let _wait = self.busy.lock().unwrap();
            self.has.lock().unwrap().extend_from_slice(text);
            Ok(text.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Disk {
        fn lines(&self) -> Vec<String> {
            String::from_utf8(self.has.lock().unwrap().clone()).unwrap().lines().map(String::from).collect()
        }
    }

    const LONG: Duration = Duration::from_secs(30);

    fn log(disk: &Disk) -> &'static Log {
        Box::leak(Box::new(Log::new(disk.clone())))
    }

    #[test]
    fn every_line_lands_whole_and_in_its_threads_order() {
        let disk = Disk::default();
        let log = log(&disk);
        log.put(b"first, with no thread yet\n").unwrap();
        assert_eq!(disk.lines().len(), 1, "a command's line is in the file when the call returns");
        log.start().unwrap();
        std::thread::scope(|s| {
            for thread in 0..4 {
                crate::work::spawn_scoped(s, "lines", move || {
                    (0..500).for_each(|n| log.put(format!("{thread} {n}\n").as_bytes()).unwrap());
                });
            }
        });
        log.settle(LONG);
        let lines = disk.lines();
        assert_eq!(lines.len(), 2001);
        for thread in 0..4 {
            let its: Vec<_> = lines.iter().filter_map(|l| l.strip_prefix(&format!("{thread} "))).collect();
            assert_eq!(its, (0..500).map(|n| n.to_string()).collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_stuck_disk_holds_nobody_and_costs_the_oldest_lines() {
        let disk = Disk::default();
        let log = log(&disk);
        log.start().unwrap();
        let stuck = disk.busy.lock().unwrap();
        let line = |n: usize| format!("{n:01023}\n");
        let many = 3 * MOST_WAITING / 1024;
        (0..many).for_each(|n| log.put(line(n).as_bytes()).unwrap());
        assert!(log.waiting().bytes <= MOST_WAITING);
        let before = Instant::now();
        log.settle(Duration::from_millis(50));
        assert!(before.elapsed() >= Duration::from_millis(50), "nothing is written yet");
        drop(stuck);
        log.settle(LONG);

        let lines = disk.lines();
        let at = lines.iter().position(|l| l.contains("WARN")).unwrap();
        let lost: usize = lines[at].split_whitespace().nth(4).unwrap().parse().unwrap();
        let kept: Vec<usize> =
            lines.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, l)| l.parse().unwrap()).collect();
        assert_eq!(kept.len() + lost, many);
        assert_eq!(kept[..at], (0..at).collect::<Vec<_>>());
        assert_eq!(kept[at..], (at + lost..many).collect::<Vec<_>>(), "the last lines are there, in order");
        assert!(lost > 0);
    }
}
