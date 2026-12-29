//! The other end of `crates/page-inline`: the program that draws a page off screen, started for one
//! page. Nothing it says is believed. A frame is read only where `Turns` and `Memory` allow, a line has
//! a longest length, what comes is bounded, and the first thing that is wrong ends the page.

use std::io::{BufReader, Write as _};
use std::os::fd::{AsFd as _, AsRawFd as _};
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use image::RgbaImage;
use murdock_page_lines::{
    Asked, CARD, Frame, LONGEST, MEMORY_FD, Memory, OVER_MEMORY, OVER_PROCESSES, Page, REMOTE, Rect, Said,
    Size, Turns, line, next_line,
};

use super::helper::{last_error, last_words, let_go, page_command, shown};
use super::still::{AT_LAST, SHOWS_WITHIN, STILL, one_colour};
use super::{policy, scheme, with_policy};

/// What a page is started from.
pub(in crate::app) struct New {
    /// The program that draws it.
    pub(super) program: PathBuf,
    pub(super) title: String,
    pub(super) html: String,
    pub(super) remote: bool,
    /// Whether the person lets it draw on the graphics card.
    pub(super) card: bool,
    /// About the size it will have.
    pub(super) size: Size,
    /// Whether the window is dark.
    pub(super) dark: bool,
}

/// Why the page is not drawn in the window. All of it comes before the page is in the engine, so no page
/// can bring it about, and the window of its own is the way out.
#[derive(Debug, PartialEq)]
pub(super) enum NotHere {
    /// WPE WebKit, which the program draws with, is not installed.
    Missing(String),
    /// The one installed is older than the program knows: its version.
    TooOld(String),
    /// It is there, and does not work.
    Broken(String),
    /// Not wanted any more.
    Closed,
}

/// Whether a page that ended with the card, and says `why`, is worth one more start without: before it was
/// ready or after. One that took more than it may would take it again.
pub(super) fn may_be_the_cards(why: &str) -> bool {
    ![OVER_MEMORY, OVER_PROCESSES, NOT_SHOWN].iter().any(|its| why.contains(its))
}

/// How much it may say in a second besides frames, whose pace the app sets: words, and their bytes. The
/// longest a person copies is one line of `LONGEST`.
const WORDS: u32 = 2_000;
const BYTES: usize = 2 * LONGEST as usize;

/// Why a page has no picture whose program lives and draws nothing.
const NOT_SHOWN: &str = "the page did not show in time";
/// Why a page ends whose program lives and does not take what it is told.
pub(super) const DEAF: &str = "its program does not listen";
/// How long one that takes nothing more has to say why, or to end.
const LAST_WORD_WITHIN: Duration = Duration::from_secs(3);

/// A running page program. Dropped, it is stopped, and the page's processes with it.
pub(in crate::app) struct Program {
    child: Option<Child>,
    asks: SyncSender<Asked>,
    /// What it says, and last why it ended.
    pub(super) heard: async_channel::Receiver<Result<Said, String>>,
    pub(super) memory: Memory,
    turns: Arc<Mutex<Turns>>,
    /// Whether it was given the graphics card.
    pub(super) card: bool,
}

impl Drop for Program {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            let_go(child);
        }
    }
}

impl Program {
    /// Start `new` and wait until its engine works, at most `within`, or until `stop` is set. With `card` it
    /// draws on the graphics card. Where that does not work, says so, crashes or hangs, it is started once
    /// more, on the processor.
    pub(super) fn start(new: &New, within: Duration, stop: &AtomicBool) -> Result<Program, NotHere> {
        match Self::begin(new, new.card, within, stop) {
            Err(NotHere::Broken(why)) if new.card && may_be_the_cards(&why) => {
                tracing::info!(target: "murdock::ui", "the graphics card draws no artifact page: {why}");
                Self::begin(new, false, within, stop)
            }
            done => done,
        }
    }

    fn begin(new: &New, card: bool, within: Duration, stop: &AtomicBool) -> Result<Program, NotHere> {
        let program = Self::spawn(new, card).map_err(|e| NotHere::Broken(format!("{e:#}")))?;
        let deadline = Instant::now() + within;
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(NotHere::Closed);
            }
            match program.heard.try_recv() {
                Ok(Ok(Said::Ready(with))) => {
                    let how = match (program.card, new.card) {
                        (true, _) => "on the graphics card",
                        (false, true) => "on the processor, as the graphics card does not draw it",
                        (false, false) => "on the processor",
                    };
                    tracing::info!(target: "murdock::ui", "artifact page drawn {how}: {}", shown(&with));
                    return Ok(program);
                }
                Ok(Ok(Said::Missing(why))) => return Err(NotHere::Missing(shown(&why))),
                Ok(Ok(Said::TooOld(version))) => return Err(NotHere::TooOld(shown(&version))),
                Ok(Ok(Said::NoCard(why))) if card => return Err(NotHere::Broken(shown(&why))),
                Ok(Ok(_)) => return Err(NotHere::Broken("it spoke before it was ready".into())),
                Ok(Err(why)) => return Err(NotHere::Broken(why)),
                Err(async_channel::TryRecvError::Closed) => return Err(NotHere::Broken("it ended".into())),
                Err(async_channel::TryRecvError::Empty) if Instant::now() > deadline => {
                    let secs = within.as_secs();
                    return Err(NotHere::Broken(format!("its engine drew nothing within {secs} s")));
                }
                Err(async_channel::TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    }

    fn spawn(new: &New, card: bool) -> Result<Program> {
        let memory = Memory::create().context("no memory for the page's frames")?;
        let mut cmd = page_command(&new.program, false, new.remote);
        if new.remote {
            cmd.arg(REMOTE);
        }
        if card {
            cmd.arg(CARD);
        }
        let fd = memory.as_fd().as_raw_fd();
        // SAFETY: between fork and exec, two plain calls on descriptors that outlive the spawn.
        unsafe {
            cmd.pre_exec(move || {
                let done = if fd == MEMORY_FD {
                    libc::fcntl(fd, libc::F_SETFD, 0)
                } else {
                    libc::dup2(fd, MEMORY_FD)
                };
                if done < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
            });
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("starting {}", new.program.display()))?;
        let mut to = child.stdin.take().context("no way to talk to the page program")?;
        let out = child.stdout.take().context("no answer from the page program")?;
        let last = last_error(child.stderr.take().context("no answer from the page program")?);

        // A program that does not read must not hold the window up: a thread writes, and `ask` gives up.
        let (asks, asked) = sync_channel::<Asked>(1024);
        let page = line(&Page {
            scheme: scheme(),
            policy: policy(new.remote),
            html: with_policy(&new.html, new.remote),
            size: new.size,
            dark: new.dark,
        });
        let (says, heard) = async_channel::bounded(64);
        let deaf = says.clone();
        murdock_core::work::spawn("page-asks", move || {
            let mut next = Some(page);
            while let Some(words) = next {
                if to.write_all(words.as_bytes()).is_err() {
                    drop(asked);
                    // Most often it has ended, and why is on its way: only the first reason counts.
                    std::thread::sleep(LAST_WORD_WITHIN);
                    let _ = deaf.send_blocking(Err(DEAF.into()));
                    return;
                }
                next = asked.recv().ok().map(|ask| line(&ask));
            }
        });

        let mut turns = Turns::default();
        turns.asked(new.size);
        let turns = Arc::new(Mutex::new(turns));
        let theirs = turns.clone();
        murdock_core::work::spawn("page-said", move || {
            let mut out = BufReader::new(out);
            let mut pace = Pace::default();
            let ended = loop {
                match next_line::<Said>(&mut out) {
                    Ok(Some((Said::Refused(why), _))) => break shown(&why),
                    Ok(Some((said, bytes))) => {
                        let wrong = match &said {
                            Said::Frame(f) => {
                                let mut turns = theirs.lock().unwrap_or_else(PoisonError::into_inner);
                                turns.frame(f).err().map(|bad| bad.to_string())
                            }
                            _ => pace.over(bytes).then(|| "it says too much".into()),
                        };
                        if let Some(wrong) = wrong {
                            break wrong;
                        }
                        if says.send_blocking(Ok(said)).is_err() {
                            return;
                        }
                    }
                    Ok(None) => break last_words(&last, None),
                    Err(why) => break why,
                }
            };
            let _ = says.send_blocking(Err(ended));
        });
        Ok(Program { child: Some(child), asks, heard, memory, turns, card })
    }

    /// Tell it. False when it is so far behind that it does not listen. Of one that is gone `heard` says why.
    pub(super) fn ask(&self, ask: Asked) -> bool {
        if let Asked::Size(size) = ask {
            self.turns.lock().unwrap_or_else(PoisonError::into_inner).asked(size);
        }
        !matches!(self.asks.try_send(ask), Err(TrySendError::Full(_)))
    }

    /// The last frame was read: the memory is the program's again.
    pub(super) fn took(&self) -> bool {
        self.turns.lock().unwrap_or_else(PoisonError::into_inner).took();
        self.ask(Asked::Took)
    }
}

/// How long after a frame the next one may be drawn where no screen sets the pace.
const FRAME: Duration = Duration::from_millis(16);

impl Program {
    /// The page once it stands still, or as it is after a while.
    pub(super) fn stands_still(&self) -> Result<RgbaImage, String> {
        let started = Instant::now();
        let (mut picture, mut first, mut last) = (RgbaImage::new(0, 0), None::<Instant>, started);
        loop {
            match self.heard.try_recv() {
                Ok(Ok(Said::Frame(f))) => {
                    let changed = self.memory.changed(&f).ok_or("its frame is not whole")?;
                    if picture.dimensions() != (f.w, f.h) {
                        picture = RgbaImage::new(f.w, f.h);
                    }
                    put(&mut picture, &f, changed);
                    last = Instant::now();
                    first.get_or_insert(last);
                    std::thread::sleep(FRAME);
                    if !self.took() {
                        return Err(DEAF.into());
                    }
                }
                Ok(Ok(Said::NoCard(why))) => return Err(shown(&why)),
                // Its pointer, its fields, what it copies: nobody is there for them.
                Ok(Ok(_)) => {}
                Ok(Err(why)) => return Err(why),
                Err(async_channel::TryRecvError::Closed) => return Err("it ended".into()),
                Err(async_channel::TryRecvError::Empty) => {
                    if first.is_none() && started.elapsed() > SHOWS_WITHIN {
                        return Err(NOT_SHOWN.into());
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            let Some(first) = first else { continue };
            // One that shows nothing yet may still be about to.
            let still = last.elapsed() > STILL && !one_colour(&picture);
            if still || first.elapsed() > AT_LAST {
                return Ok(picture);
            }
        }
    }
}

/// Put the changed pixels of `f`, blue first as a screen has them, into `picture`.
fn put(picture: &mut RgbaImage, f: &Frame, changed: &[u8]) {
    let Rect { x, y, w, .. } = f.changed;
    for (row, from) in (y..).zip(changed.chunks(f.stride())) {
        for (col, p) in (x..x + w).zip(from.as_chunks::<4>().0) {
            picture.put_pixel(col, row, image::Rgba([p[2], p[1], p[0], 255]));
        }
    }
}

/// What was heard in this second.
#[derive(Default)]
struct Pace {
    since: Option<Instant>,
    words: u32,
    bytes: usize,
}

impl Pace {
    fn over(&mut self, bytes: usize) -> bool {
        let now = Instant::now();
        if self.since.is_none_or(|s| now.duration_since(s) > Duration::from_secs(1)) {
            *self = Pace { since: Some(now), ..Pace::default() };
        }
        self.words += 1;
        self.bytes += bytes;
        self.words > WORDS || self.bytes > BYTES
    }
}

#[cfg(test)]
#[path = "../../../../core/tests/support/program.rs"]
pub(in crate::app) mod write;

#[cfg(test)]
mod tests {
    use super::*;

    const WITHIN: Duration = Duration::from_secs(2);

    /// A page for a program that runs `script`, in a folder that lives as long as the first value.
    fn page(script: &str, card: bool) -> (tempfile::TempDir, New) {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("page");
        write::write_program(&program, &format!("#!/bin/sh\n{script}\n"));
        let size = Size { w: 10, h: 10, scale: 1. };
        (
            dir,
            New {
                program,
                title: "t".into(),
                html: "<p>hi</p>".into(),
                remote: false,
                card,
                size,
                dark: false,
            },
        )
    }

    /// What the app hears of a program that runs `script`, up to the first thing it does not take.
    fn says(script: &str) -> Result<Vec<Said>, String> {
        let (_dir, new) = page(script, false);
        let program = Program::spawn(&new, false).unwrap();
        let mut said = Vec::new();
        while let Ok(one) = program.heard.recv_blocking() {
            match one {
                Ok(one) => said.push(one),
                Err(why) => return Err(format!("after {}: {why}", said.len())),
            }
        }
        Ok(said)
    }

    fn frame(w: u32, h: u32, changed: Rect) -> String {
        format!("echo '{}'", line(&Said::Frame(Frame { w, h, changed, input: 0 })).trim())
    }

    #[test]
    fn a_program_that_lies_about_a_frame_is_not_heard_again() {
        let part = |x, w| Rect { x, y: 0, w, h: 10 };
        let next = "echo '{\"Typing\":true}'; sleep 5";
        for (lie, why) in [
            (frame(u32::MAX, u32::MAX, part(0, u32::MAX)), "after 0: it sent a frame of an impossible size"),
            (
                frame(8192, 8192, Rect { x: 0, y: 0, w: 8192, h: 8192 }),
                "after 0: it sent a frame of an impossible size",
            ),
            (
                frame(8192, 4320, Rect { x: 0, y: 0, w: 8192, h: 4320 }),
                "after 0: it sent a bigger frame than it was asked for",
            ),
            (frame(10, 10, part(u32::MAX, 2)), "after 0: it sent a frame of an impossible size"),
            (frame(10, 10, part(0, 5)), "after 0: it sent a part of a frame there is no rest of"),
            (format!("{0}; {0}", frame(10, 10, part(0, 10))), "after 1: it sent a frame out of turn"),
            ("echo '{\"Frame\":{\"w\":-1}}'".into(), "after 0: it wrote what is no message"),
            ("echo hello".into(), "after 0: it wrote what is no message"),
            ("head -c 5000000 /dev/zero".into(), "after 0: it wrote a line without an end"),
        ] {
            assert_eq!(says(&format!("{lie}; {next}")).unwrap_err(), why, "{lie}");
        }
    }

    #[test]
    fn a_picture_is_of_the_page_once_it_stands_still() {
        let last = Rect { x: 0, y: 9, w: 10, h: 1 };
        let script = format!(
            "echo '{{\"Ready\":\"x\"}}'
            dots() {{ i=0; while [ $i -lt $1 ]; do printf \"$2\"; i=$((i+1)); done; }}
            {{ dots 90 '\\001\\002\\003\\377'; dots 10 '\\0\\0\\0\\377'; }} >&3
            {}
            while read -r l; do case $l in *Took*) break;; esac; done
            dots 10 '\\007\\010\\011\\377' | dd of=/proc/self/fd/3 bs=4 seek=90 conv=notrunc 2>/dev/null
            {}
            sleep 9",
            frame(10, 10, Rect { x: 0, y: 0, w: 10, h: 10 }),
            frame(10, 10, last),
        );
        let (_dir, new) = page(&script, false);
        let started = Instant::now();
        let picture = Program::start(&new, WITHIN, &AtomicBool::new(false)).unwrap().stands_still().unwrap();
        assert_eq!(picture.dimensions(), (10, 10));
        assert_eq!(picture.get_pixel(4, 8).0, [3, 2, 1, 255], "red first, as a picture has it");
        assert_eq!(picture.get_pixel(4, 9).0, [9, 8, 7, 255], "with what came after");
        assert!(started.elapsed() < AT_LAST, "nothing is waited for once it stands");

        let (_dir, new) = page("echo '{\"Ready\":\"x\"}'; exit 0", false);
        assert!(Program::start(&new, WITHIN, &AtomicBool::new(false)).unwrap().stands_still().is_err());
    }

    #[test]
    fn a_program_that_floods_is_stopped_and_one_that_dies_says_its_last_words() {
        let flood = says("yes '{\"Cursor\":\"text\"}'").unwrap_err();
        assert_eq!(flood, format!("after {WORDS}: it says too much"));
        let long = "head -c 4000000 /dev/zero | tr '\\0' a";
        let flood =
            says(&format!("while printf '{{\"Cursor\":\"'; do {long}; echo '\"}}'; done")).unwrap_err();
        assert_eq!(flood, "after 2: it says too much");
        let died =
            says("echo '{\"Typing\":true}'; echo 'bwrap: no room' >&2; sleep 0.3; exit 1").unwrap_err();
        assert!(died.starts_with("after 1: ") && died.contains("no room"), "{died}");
        assert!(says("exit 0").unwrap_err().starts_with("after 0: "));
    }

    #[test]
    fn what_is_told_to_one_that_is_gone_does_not_hide_why_it_ended() {
        let why = |then: &str| {
            let (_dir, new) =
                page(&format!("echo '{{\"Ready\":\"x\"}}'; exec <&-; sleep 0.3; {then}"), false);
            let program = Program::start(&new, WITHIN, &AtomicBool::new(false)).unwrap();
            loop {
                assert!(program.ask(Asked::Show(true)), "given up before its last word");
                match program.heard.try_recv() {
                    Ok(said) => return said.unwrap_err(),
                    Err(e) => assert!(e.is_empty(), "it ended without a word"),
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        assert_eq!(why("echo '{\"Refused\":\"too late\"}'; exit 2"), "too late");
        assert_eq!(why("exec sleep 9"), DEAF);
    }

    /// Up to the first word that says the engine works, the page is not in it: whatever goes wrong goes to
    /// the window. From then on nothing does.
    #[test]
    fn only_an_engine_that_never_worked_sends_the_page_to_a_window() {
        let start = |script: &str, card| {
            let (_dir, new) = page(script, card);
            Program::start(&new, WITHIN, &AtomicBool::new(false)).map(|p| p.card)
        };
        let broken = |got: Result<bool, NotHere>, why: &str| {
            assert!(matches!(&got, Err(NotHere::Broken(w)) if w.contains(why)), "{why}: {got:?}");
        };
        let missing = NotHere::Missing("no library".into());
        assert_eq!(start("echo '{\"Missing\":\"no library\"}'", false), Err(missing));
        let old = NotHere::TooOld("2.48".into());
        assert_eq!(start("echo '{\"TooOld\":\"2.48\"}'", false), Err(old));
        broken(start("exit 139", false), "the page program stopped");
        broken(start("echo '{\"Refused\":\"no display\"}'", false), "no display");
        broken(start("echo '\"Took\"'", false), "no message");
        broken(start("echo '{\"Cursor\":\"text\"}'; sleep 5", false), "before it was ready");
        broken(start("echo '{\"NoCard\":\"x\"}'; sleep 5", false), "before it was ready");

        let ready = "echo '{\"Ready\":\"x\"}'";
        for after in
            ["{\"Missing\":\"x\"}", "{\"Refused\":\"x\"}", "{\"NoCard\":\"x\"}", "nothing it may say"]
        {
            assert_eq!(start(&format!("{ready}; echo '{after}'"), false), Ok(false), "{after}");
        }
        for with_card in ["echo '{\"NoCard\":\"no driver\"}'", "kill -SEGV $$", "sleep 30", "echo '\"Took\"'"]
        {
            let script = format!("case \"$1\" in --card) {with_card};; *) {ready}; sleep 5;; esac");
            assert_eq!(start(&script, true), Ok(false), "{with_card}: it starts again on the processor");
        }
        broken(start("exit 139", true), "the page program stopped");
        for over in [OVER_MEMORY, OVER_PROCESSES] {
            let said = line(&Said::Refused(over.into())).trim().replace('"', "\\\"");
            let script = format!("case \"$1\" in --card) echo \"{said}\";; *) {ready}; sleep 5;; esac");
            broken(start(&script, true), over);
        }
        assert_eq!(start(&format!("{ready}; sleep 5"), true), Ok(true));
        let (_dir, new) = page("sleep 5", false);
        assert_eq!(Program::start(&new, WITHIN, &AtomicBool::new(true)).err(), Some(NotHere::Closed));
    }
}
