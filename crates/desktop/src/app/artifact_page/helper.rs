//! Linux without WPE WebKit: the page runs in `crates/page`, a program of its own started for it, in a
//! window of its own and with no network until asked. The app links no web engine here.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use murdock_page_lines::{DARK, LIGHT, NO_SANDBOX, PROXY, REMOTE, TRY};

use super::{READY_WITHIN, policy, scheme, with_policy};

/// Why a page gets no window of its own.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum NoWindow {
    /// WebKitGTK, which the program is linked with, or a part of it is not installed.
    Engine,
    Sandbox,
    /// bubblewrap is there and does not start, as where the system lets no program make a sandbox: its words.
    Walls(String),
    /// No X programs run here.
    Screen,
    Other(String),
}

impl std::error::Error for NoWindow {}

impl std::fmt::Display for NoWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            NoWindow::Engine => f.write_str("no web engine it can use is installed"),
            NoWindow::Sandbox => f.write_str(NO_SANDBOX),
            NoWindow::Walls(why) => {
                write!(f, "bubblewrap, which keeps a page cut off, does not start here: {why}")
            }
            NoWindow::Screen => {
                f.write_str("this desktop runs no X programs (no Xwayland), which the page's window needs")
            }
            NoWindow::Other(why) => f.write_str(why),
        }
    }
}

impl NoWindow {
    /// From a page program's words of why it ended.
    fn from(why: String) -> NoWindow {
        match why.split_once("bwrap: ") {
            _ if why == NO_SANDBOX => NoWindow::Sandbox,
            Some((_, words)) => NoWindow::Walls(format!("bwrap: {words}")),
            None => NoWindow::Other(why),
        }
    }
}

/// What a program ends with whose libraries the system does not find.
const NOT_LOADED: i32 = 127;

/// The page's own program, running one page in a window of its own. Dropped, it is stopped.
pub(in crate::app) struct Helper {
    child: Option<Child>,
    /// Open while the page runs: the program ends when it closes.
    stdin: ChildStdin,
    said: Receiver<String>,
    /// The last error it wrote: its warnings say nothing of why it stopped.
    last: Arc<Mutex<String>>,
}

impl Drop for Helper {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            let_go(child);
        }
    }
}

/// The app is done with a page program. It ends as the app's side of its pipes closes, with every process
/// of the page. Killed at once it could not end those, and one in a loop stayed for half a minute.
pub(super) fn let_go(mut child: Child) {
    murdock_core::work::spawn("page-reap", move || {
        let since = Instant::now();
        while matches!(child.try_wait(), Ok(None)) && since.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
    });
}

/// The program called after the app and `name`, wherever this build keeps what it starts.
pub(super) fn beside_the_app(name: &str) -> Option<PathBuf> {
    let name = format!("{}-{name}{}", murdock_core::brand::CLI, std::env::consts::EXE_SUFFIX);
    Some(murdock_core::brand::program()?.parent()?.join(name)).filter(|p| p.is_file())
}

/// Any program needs these, and they are nobody's secret.
const PLAIN: [&str; 2] = ["PATH", "LANG"];
/// And a window its screen, its looks, its fonts, its sound and its input method. It has the person's files
/// and session anyway, so when in doubt a name belongs here. The input method ibus names its address after
/// `WAYLAND_DISPLAY`.
const WINDOW: [&str; 9] = [
    "DBUS_SESSION_BUS_ADDRESS",
    "DISPLAY",
    // no folder: handed on as it is, to a program that asks `brand` whose it is.
    "HOME",
    "LANGUAGE",
    "LD_LIBRARY_PATH",
    "TZ",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "XMODIFIERS",
];
const WINDOW_KINDS: [&str; 10] =
    ["GDK_", "GIO_", "GSETTINGS_", "GTK_", "IBUS_", "LC_", "PIPEWIRE_", "PULSE_", "XCURSOR_", "XDG_"];

/// `program`, which runs what a page brings, with none of the app's environment but the names it needs:
/// the rest has the person's tokens in it, and a page that breaks out could read them. Every program for
/// a page is started through this.
pub(super) fn page_command(program: &Path, window: bool, remote: bool) -> Command {
    // A check's own, which a release of these programs does not look at.
    let checks = |name: &str| cfg!(debug_assertions) && name.starts_with("PAGE_INLINE_TEST_");
    let made_up = murdock_core::brand::made_up_by();
    let mut cmd = Command::new(program);
    cmd.env_clear().envs(std::env::vars_os().filter(|(name, _)| {
        name.to_str().is_some_and(|name| {
            PLAIN.contains(&name)
                || checks(name)
                || remote && PROXY.contains(&name)
                || window
                    && (WINDOW.contains(&name)
                        || WINDOW_KINDS.iter().any(|kind| name.starts_with(kind))
                        || made_up.contains(&name))
        })
    }));
    cmd
}

fn line(title: &str, html: &str, remote: bool, dark: bool) -> Result<String> {
    let page = serde_json::json!({
        "title": title,
        "scheme": scheme(),
        "policy": policy(remote),
        "html": with_policy(html, remote),
        "dark": dark,
    });
    Ok(format!("{}\n", serde_json::to_string(&page)?))
}

impl Helper {
    /// Start the page and wait until it shows, at most `READY_WITHIN`, or until `stop` is set.
    /// Without `remote` it runs with no network at all (`crates/page`).
    pub(super) fn start(
        title: &str,
        html: &str,
        remote: bool,
        dark: bool,
        stop: &AtomicBool,
    ) -> Result<Helper, NoWindow> {
        let page = line(title, html, remote, dark).map_err(|e| NoWindow::Other(format!("{e:#}")))?;
        Self::begin(remote.then_some(REMOTE), &page, stop)
    }

    /// Whether the window is dark now. One that is gone says so by itself.
    pub(super) fn look(&mut self, dark: bool) {
        let word = if dark { DARK } else { LIGHT };
        let _ = writeln!(self.stdin, "{word}").and_then(|()| self.stdin.flush());
    }

    /// Whether a page would get a window: the program loads its engine and goes into its sandbox, and no
    /// window opens.
    pub(super) fn would_run() -> Result<(), NoWindow> {
        match Self::begin(Some(TRY), "", &AtomicBool::new(false)) {
            // A package would mend that only where the sandbox works.
            Err(NoWindow::Engine) => sandbox_starts().and(Err(NoWindow::Engine)),
            done => done.map(drop),
        }
    }

    fn begin(arg: Option<&str>, page: &str, stop: &AtomicBool) -> Result<Helper, NoWindow> {
        #[cfg(target_os = "linux")]
        if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
            return Err(NoWindow::Screen);
        }
        let mut helper = Self::spawn(arg).map_err(|e| NoWindow::Other(format!("{e:#}")))?;
        // One that is gone already says below why it is.
        let _ = helper.stdin.write_all(page.as_bytes()).and_then(|()| helper.stdin.flush());
        let deadline = Instant::now() + READY_WITHIN;
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(NoWindow::Other("closed before it started".into()));
            }
            match helper.said.recv_timeout(Duration::from_millis(100)) {
                Ok(l) if l == "ready" => return Ok(helper),
                Ok(l) => {
                    if let Some(why) = l.strip_prefix("refused ") {
                        return Err(NoWindow::from(why.into()));
                    }
                }
                Err(RecvTimeoutError::Timeout) if Instant::now() > deadline => {
                    let secs = READY_WITHIN.as_secs();
                    return Err(NoWindow::Other(format!("the page did not show within {secs} s")));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(match helper.ended() {
                        Some(NOT_LOADED) => {
                            // Which library, as a person is not told.
                            tracing::info!(target: "murdock::ui", "{}", helper.last_words());
                            NoWindow::Engine
                        }
                        _ => NoWindow::from(helper.last_words()),
                    });
                }
            }
        }
    }

    fn spawn(arg: Option<&str>) -> Result<Helper> {
        let path = beside_the_app("page").context("the page program is not installed beside the app")?;
        let mut cmd = page_command(&path, true, arg == Some(REMOTE));
        cmd.args(arg);
        // The page goes by the look of the app, not by one this names.
        cmd.env_remove("GTK_THEME");
        // Its window goes through X, Xwayland on a Wayland desktop: WebKitGTK on Wayland
        // breaks on some drivers, and X is there wherever the desktop runs X programs.
        #[cfg(target_os = "linux")]
        cmd.env("GDK_BACKEND", "x11").env("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("starting {}", path.display()))?;
        let stdin = child.stdin.take().context("no way to talk to the page program")?;
        let out = child.stdout.take().context("no answer from the page program")?;
        let err = child.stderr.take().context("no answer from the page program")?;
        let (tx, said) = channel();
        murdock_core::work::spawn("page-said", move || {
            for l in BufReader::new(out).lines() {
                let Ok(l) = l else { break };
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
        Ok(Helper { child: Some(child), stdin, said, last: last_error(err) })
    }

    /// The code it ended with, once it says no more: it ends a moment after.
    fn ended(&mut self) -> Option<i32> {
        let (child, since) = (self.child.as_mut()?, Instant::now());
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status.code(),
                Ok(None) if since.elapsed() < Duration::from_secs(1) => {
                    std::thread::sleep(Duration::from_millis(5))
                }
                _ => return None,
            }
        }
    }

    /// What the panel says while it runs.
    pub(in crate::app) fn runs(&self, remote: bool) -> &'static str {
        if remote {
            "The page runs in a window of its own, with what other sites serve it. Its text is below."
        } else {
            "The page runs in a window of its own, cut off from the network. Its text is below."
        }
    }

    /// Why the running page stopped, once it has: its process ended, its window was closed.
    pub(in crate::app) fn news(&mut self) -> Option<String> {
        loop {
            match self.said.try_recv() {
                Ok(l) if l == "closed" => return Some("its window was closed".into()),
                Ok(l) => {
                    if let Some(why) = l.strip_prefix("refused ") {
                        return Some(why.to_string());
                    }
                }
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => return Some(self.last_words()),
            }
        }
    }

    fn last_words(&mut self) -> String {
        last_words(&self.last, self.child.as_mut())
    }
}

/// Whether bubblewrap starts and cuts a program off, as it does for a page.
fn sandbox_starts() -> Result<(), NoWindow> {
    let mut bwrap = page_command(Path::new("bwrap"), false, false);
    bwrap.args(["--dev-bind", "/", "/", "--unshare-net", "--die-with-parent", "true"]);
    match bwrap.stdin(Stdio::null()).output() {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(NoWindow::Walls(shown(&String::from_utf8_lossy(&out.stderr)))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(NoWindow::Sandbox),
        Err(e) => Err(NoWindow::Walls(e.to_string())),
    }
}

/// The last error a page program writes, kept as it runs.
pub(super) fn last_error(err: ChildStderr) -> Arc<Mutex<String>> {
    let last = Arc::new(Mutex::new(String::new()));
    let kept = last.clone();
    murdock_core::work::spawn("page-stderr", move || {
        // The page's own processes write here too: what one line may take is bounded.
        let (mut err, mut line) = (BufReader::new(err), Vec::new());
        while matches!(err.by_ref().take(4096).read_until(b'\n', &mut line), Ok(n) if n > 0) {
            let l = String::from_utf8_lossy(&line);
            if says_why(&l) {
                *kept.lock().unwrap_or_else(|e| e.into_inner()) = shown(&l);
            }
            line.clear();
        }
    });
    last
}

/// How much of a page program's own words is shown.
const WHY: usize = 200;

/// A page program's own words, as much as is fit to show.
pub(super) fn shown(words: &str) -> String {
    words.trim().chars().filter(|c| !c.is_control()).take(WHY).collect()
}

/// Why a page program that says no more ended, as far as can be told.
pub(super) fn last_words(last: &Mutex<String>, child: Option<&mut Child>) -> String {
    let last = last.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if !last.is_empty() {
        return format!("the page program stopped: {last}");
    }
    let status = child.and_then(|c| c.try_wait().ok().flatten());
    #[cfg(unix)]
    if let Some(signal) = status.and_then(|s| std::os::unix::process::ExitStatusExt::signal(&s)) {
        return format!("the page program was stopped by signal {signal}");
    }
    match status.and_then(|s| s.code()) {
        Some(code) => format!("the page program ended with code {code}"),
        None => "the page program stopped".into(),
    }
}

/// A line of the page program's that tells why it stopped: an error, not one of the warnings
/// GTK and WebKit write as they run. Bubblewrap speaks only when it gives up.
fn says_why(line: &str) -> bool {
    ["-ERROR **", "CRITICAL **", "panicked", "error while loading", "bwrap: "]
        .iter()
        .any(|w| line.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_for_a_page_gets_none_of_the_apps_environment() {
        // Cargo gives every test these: they stand for what the person exported.
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        for window in [false, true] {
            let out = page_command(Path::new("/usr/bin/env"), window, false).output().unwrap();
            let out = String::from_utf8(out.stdout).unwrap();
            let names: Vec<&str> = out.lines().filter_map(|l| Some(l.split_once('=')?.0)).collect();
            assert!(names.contains(&"PATH"), "{names:?}");
            assert!(
                !names.iter().any(|n| n.starts_with("CARGO_") && !n.starts_with("CARGO_BIN_EXE_")),
                "{names:?}"
            );
            let only = |n: &&str| PLAIN.contains(n) || n.starts_with("PAGE_INLINE_TEST_");
            assert!(window || names.iter().all(only), "{names:?}");
        }
    }

    #[test]
    fn why_there_is_no_window_is_told_apart_by_what_mends_it() {
        assert_eq!(NoWindow::from(NO_SANDBOX.into()), NoWindow::Sandbox);
        let blocked = "the page program stopped: bwrap: setting up uid map: Permission denied";
        let words = "bwrap: setting up uid map: Permission denied";
        assert_eq!(NoWindow::from(blocked.into()), NoWindow::Walls(words.into()));
        assert!(matches!(NoWindow::from("no display".into()), NoWindow::Other(_)));
    }

    #[test]
    fn a_stopped_page_names_its_error_and_not_a_warning() {
        let gdk =
            "(murdock-page:7): Gdk-ERROR **: 20:49:38.6: The program received an X Window System error.";
        assert!(says_why(gdk));
        assert!(!says_why(
            "** (process:2): WARNING **: 20:43:56.801: Can't connect to a11y bus: Error receiving data"
        ));
        assert!(!says_why("  backtrace from your debugger if you break on the gdk_x_error() function.)"));
        assert!(!says_why("MESA-EGL: warning: DRI3 error: Could not get DRI3 device"));
    }
}
