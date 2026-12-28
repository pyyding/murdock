//! Crashes that really happen, in a process of their own, and what they leave to be asked about.

use murdock_core::logfile;
use murdock_core::reports::{Desk, Report, Scrub, crash};
use std::io::Write;
use std::path::Path;
use std::process::Command;

#[test]
fn a_crash_asks_until_it_is_answered() {
    let dir = tempfile::tempdir().unwrap();
    let desk = Desk::at(dir.path().into());
    let first = Report::crash("0.2.0", "one", "main", "", &Scrub::default());
    let second = Report::crash("0.2.0", "two", "main", "", &Scrub::default());
    desk.crashed(&first).unwrap();
    // What comes after the first does not take its place.
    desk.crashed(&second).unwrap();
    assert_eq!(desk.asks().unwrap(), first);
    desk.answered(&first).unwrap();
    assert_eq!(desk.asks(), None);
    // An answer to one that is gone is no answer to the next.
    desk.crashed(&second).unwrap();
    desk.answered(&first).unwrap();
    assert_eq!(desk.asks().unwrap(), second);
    desk.forget().unwrap();
    assert_eq!(desk.asks(), None);
}

#[test]
fn a_report_is_never_endless() {
    let long = "\u{1}/é\n".repeat(60_000);
    let r = Report::crash("0.2.0", &long, "main", &long, &Scrub::default());
    assert!(r.message.chars().count() <= 2000 && r.backtrace.len() <= 64 << 10);
}

const DIR: &str = "REPORTS_TEST_DIR";

/// Not a test: what [`crashing`] runs in another process.
#[test]
fn child() {
    let Ok(dir) = std::env::var(DIR) else { return };
    let dir = Path::new(&dir);
    // Nobody is told of these crashes by their system, and no core of them is kept.
    #[cfg(target_os = "linux")]
    // SAFETY: a plain call about this process.
    unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0)
    };
    crash::arm(Desk::at(dir.into()), "0.2.0+bb8a6d7", Scrub::new(["acme"]));
    if std::env::var("OFF").is_ok() {
        crash::set(false, Scrub::default());
    }
    if std::env::var("LOGS").is_ok() {
        let mut log = logfile::open(SlowDisk(std::fs::File::create(dir.join("log")).unwrap())).unwrap();
        logfile::write_from_its_own_thread();
        (0..50).for_each(|n| writeln!(log, "{n}").unwrap());
    }
    match std::env::var("HOW").as_deref() {
        Ok("exit") => std::process::exit(0),
        Ok("panic") => {
            std::panic::set_hook(Box::new(|info| {
                crash::panicked(&info.to_string(), "main", || {
                    std::backtrace::Backtrace::force_capture().to_string()
                });
            }));
            panic!("lost acme/web in /home/person/code");
        }
        Ok("slice") => {
            std::panic::set_hook(Box::new(|info| crash::panicked(&info.to_string(), "main", String::new)));
            let _ = std::panic::catch_unwind(|| {
                &"fix the zq\u{e9}bra's `stripes` (now)"[..11 + std::hint::black_box(0)]
            });
            let _ = std::panic::catch_unwind(|| "quick zq".parse::<u8>().map_err(|_| "quick zq").unwrap());
        }
        Ok("sent") => {
            // SAFETY: a plain call. The default would end this process.
            unsafe { libc::kill(std::process::id() as i32, libc::SIGSEGV) };
        }
        Ok("fault") => {
            let nowhere = std::hint::black_box(8 as *const u32);
            // SAFETY: none. It is the crash.
            println!("{}", unsafe { nowhere.read_volatile() });
        }
        Ok("overflow") => {
            fn down(n: u64) -> u64 {
                let here = std::hint::black_box([n; 512]).iter().sum::<u64>();
                if n == u64::MAX { here } else { here + down(n + 1) }
            }
            println!("{}", down(0));
        }
        _ => std::process::abort(),
    }
}

struct SlowDisk(std::fs::File);

impl Write for SlowDisk {
    fn write(&mut self, text: &[u8]) -> std::io::Result<usize> {
        std::thread::sleep(std::time::Duration::from_millis(200));
        self.0.write(text)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_last_lines_are_in_the_log_however_the_app_ends() {
    for how in ["exit", "panic", "fault", "abort", "overflow"] {
        let dir = tempfile::tempdir().unwrap();
        ending(how, dir.path()).env("LOGS", "1").output().unwrap();
        let log = std::fs::read_to_string(dir.path().join("log")).unwrap();
        assert_eq!(log, (0..50).map(|n| format!("{n}\n")).collect::<String>(), "{how}");
    }
}

/// This program again, as one that ends that way.
fn ending(how: &str, dir: &std::path::Path) -> Command {
    let mut child = Command::new(murdock_core::brand::program().unwrap());
    child.args(["--exact", "child", "--test-threads=1"]).env(DIR, dir).env("HOW", how);
    child
}

fn crashing(how: &str, off: bool) -> (tempfile::TempDir, Desk, std::process::ExitStatus) {
    let dir = tempfile::tempdir().unwrap();
    let mut child = ending(how, dir.path());
    if off {
        child.env("OFF", "1");
    }
    let status = child.output().unwrap().status;
    let desk = Desk::at(dir.path().into());
    (dir, desk, status)
}

#[test]
fn a_panic_leaves_a_whole_report() {
    let (_dir, desk, _) = crashing("panic", false);
    let r = desk.asks().unwrap();
    assert!(r.message.contains("reports.rs:") && r.message.ends_with("\n<text>"), "{}", r.message);
    assert!(r.backtrace.contains("reports::child"));
}

/// And a panic that was caught says so too, once for all that followed it.
#[test]
fn the_text_a_panic_was_about_is_not_in_it() {
    let (_dir, desk, status) = crashing("slice", false);
    assert!(status.success());
    let r = desk.asks().unwrap();
    assert!(!r.message.contains("zq") && !r.message.contains("stripes"), "{}", r.message);
    assert!(r.message.contains("char boundary"), "{}", r.message);
}

#[cfg(unix)]
#[test]
fn a_signal_somebody_sent_is_no_crash() {
    let (_dir, desk, status) = crashing("sent", false);
    crash::ended(&desk);
    assert!(status.success());
    assert_eq!(desk.asks(), None);
}

#[cfg(unix)]
#[test]
fn a_signal_leaves_its_name_and_ends_the_app_as_it_would_have() {
    use std::os::unix::process::ExitStatusExt as _;
    for (how, name, signal) in [
        ("fault", "SIGSEGV", libc::SIGSEGV),
        ("abort", "SIGABRT", libc::SIGABRT),
        ("overflow", "SIG", libc::SIGABRT),
    ] {
        let (_dir, desk, status) = crashing(how, false);
        assert_eq!(status.signal(), Some(signal), "{how}");
        assert_eq!(desk.asks(), None);
        crash::ended(&desk);
        let r = desk.asks().unwrap();
        assert!(r.message.starts_with("ended by") && r.message.contains(name), "{}", r.message);
        assert_eq!((r.version.as_str(), r.commit.as_str()), ("0.2.0", "bb8a6d7"));
        // Asked once.
        desk.answered(&desk.asks().unwrap()).unwrap();
        crash::ended(&desk);
        assert_eq!(desk.asks(), None);
    }
}

#[test]
fn turned_off_nothing_is_written_down() {
    for how in ["panic", "abort"] {
        let (_dir, desk, _) = crashing(how, true);
        crash::ended(&desk);
        assert_eq!(desk.asks(), None, "{how}");
    }
}
