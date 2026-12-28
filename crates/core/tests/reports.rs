//! Reports from being written to being sent, against a site on this machine, and crashes that
//! really happen, in a process of their own.

use chrono::{DateTime, Duration, Utc};
use murdock_core::logfile;
use murdock_core::reports::{Channel, Desk, Kind, Report, Scrub, crash};
use std::io::{BufRead as _, BufReader, Read as _, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};

/// A site that answers each request with the next of `answers` and hands over what it was sent.
fn site(answers: &'static [&'static str]) -> (Channel, Receiver<(String, serde_json::Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (tell, told) = channel();
    murdock_core::work::spawn("reports", move || {
        for answer in answers {
            let (stream, _) = listener.accept().unwrap();
            let mut read = BufReader::new(stream.try_clone().unwrap());
            let (mut head, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                read.read_line(&mut line).unwrap();
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                head.push_str(&line);
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            read.read_exact(&mut body).unwrap();
            let body = serde_json::from_slice(&body).unwrap();
            tell.send((head, body)).unwrap();
            write!(&stream, "HTTP/1.1 {answer}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}")
                .unwrap();
        }
    });
    (Channel::new(&base, "a-key").unwrap(), told)
}

fn feedback(message: &str) -> Report {
    Report::feedback("0.2.0+bb8a6d7", message, " me@mail.example ", None, &Scrub::default())
}

#[test]
fn a_report_is_sent_once_and_as_the_site_wants_it() {
    let dir = tempfile::tempdir().unwrap();
    let desk = Desk::at(dir.path().into());
    let (to, told) = site(&["202 Accepted"]);
    let log = "one /home/person/x\n".repeat(10_000);
    let r = Report::feedback("0.2.0+bb8a6d7", " Hello \n", "me@mail.example", Some(&log), &Scrub::default());
    desk.post(Kind::Feedback, &r).unwrap();
    assert_eq!(desk.send(&to, Utc::now()).sent, 1);
    let (head, body) = told.recv().unwrap();
    assert!(head.starts_with("POST /api/v1/feedback "), "{head}");
    assert!(head.to_lowercase().contains("authorization: bearer a-key"), "{head}");
    assert_eq!((body["version"].as_str(), body["commit"].as_str()), (Some("0.2.0"), Some("bb8a6d7")));
    assert_eq!((body["message"].as_str(), body["email"].as_str()), (Some("Hello"), Some("me@mail.example")));
    DateTime::parse_from_rfc3339(body["at"].as_str().unwrap()).unwrap();
    let log = body["log"].as_str().unwrap();
    assert!(log.starts_with("one <path>\n") && log.len() <= 64 << 10, "{}", log.len());
    assert_eq!(desk.send(&to, Utc::now()).sent, 0);
}

#[test]
fn what_could_not_be_sent_waits_and_what_never_can_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let desk = Desk::at(dir.path().into());
    let (to, told) =
        site(&["429 Too Many\r\nRetry-After: 90", "500 Oh", "401 Who", "400 Bad", "202 Accepted"]);
    desk.post(Kind::Feedback, &feedback("a")).unwrap();
    desk.post(Kind::Feedback, &feedback("b")).unwrap();
    // Asked to wait, it does not go on with the second.
    let first = desk.send(&to, Utc::now());
    assert_eq!((first.sent, first.left, first.wait), (0, 2, Some(std::time::Duration::from_secs(90))));
    // A no that is not about the report keeps it, and holds nothing else back.
    assert_eq!(desk.send(&to, Utc::now()).left, 2);
    let last = desk.send(&to, Utc::now());
    assert_eq!((last.sent, last.left), (1, 0));
    assert_eq!(told.try_iter().count(), 5);
    // Nobody there at all, and then too late.
    let nobody = Channel::new("http://127.0.0.1:1", "a-key").unwrap();
    desk.post(Kind::Crash, &feedback("c")).unwrap();
    assert_eq!(desk.send(&nobody, Utc::now()).left, 1);
    let too_late = desk.send(&nobody, Utc::now() + Duration::days(15));
    assert_eq!((too_late.left, too_late.expired), (0, 1));
}

#[test]
fn a_crash_said_yes_to_late_is_sent_all_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let desk = Desk::at(dir.path().into());
    let (to, told) = site(&["202 Accepted"]);
    let mut old = Report::crash("0.2.0", "long ago", "main", "", &Scrub::default());
    old.at = (Utc::now() - Duration::days(15)).to_rfc3339();
    desk.crashed(&old).unwrap();
    desk.answered(&old, true).unwrap();
    let sent = desk.send(&to, Utc::now());
    assert_eq!((sent.sent, sent.expired), (1, 0));
    assert_eq!(told.recv().unwrap().1["message"].as_str(), Some("long ago"));
}

#[test]
fn a_crash_is_sent_only_after_a_yes() {
    let dir = tempfile::tempdir().unwrap();
    let desk = Desk::at(dir.path().into());
    let first = Report::crash("0.2.0", "one", "main", "", &Scrub::default());
    let second = Report::crash("0.2.0", "two", "main", "", &Scrub::default());
    let outbox = || std::fs::read_dir(dir.path().join("outbox")).into_iter().flatten().count();
    desk.crashed(&first).unwrap();
    assert_eq!(desk.asks().unwrap(), first);
    assert_eq!(outbox(), 0);
    // What comes after the first does not take its place.
    desk.crashed(&second).unwrap();
    assert_eq!(desk.asks().unwrap(), first);
    desk.answered(&first, true).unwrap();
    assert_eq!((outbox(), desk.asks()), (1, None));
    desk.crashed(&second).unwrap();
    desk.answered(&second, false).unwrap();
    assert_eq!((outbox(), desk.asks()), (1, None));
    // And a yes can be taken back for as long as it has not gone.
    desk.post(Kind::Feedback, &feedback("mine")).unwrap();
    desk.forget_crashes().unwrap();
    assert_eq!(outbox(), 1);
}

#[test]
fn a_report_is_never_longer_than_the_site_takes() {
    let long = "\u{1}/é\n".repeat(60_000);
    let r = Report::crash("0.2.0", &long, "main", &long, &Scrub::default());
    assert!(r.body().len() <= 200 << 10, "{}", r.body().len());
    assert!(r.message.chars().count() <= 2000 && r.backtrace.unwrap().len() <= 64 << 10);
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
    assert!(r.backtrace.unwrap().contains("reports::child"));
    assert_eq!(r.log, None);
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
        desk.answered(&desk.asks().unwrap(), false).unwrap();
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
