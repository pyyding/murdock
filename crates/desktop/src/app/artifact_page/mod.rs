//! An HTML artifact's page (`docs/artifacts.md`, "Showing a page"): what every platform shares,
//! the page's policy, how it is read, and the states the panel shows.
//!
//! The page runs inside the panel: on macOS in the system's WKWebView (`inline`), on Linux drawn off
//! screen by a program of its own (`linux`), since the app links no web engine there. A Linux without
//! that engine runs it in a window of its own (`helper`).

#[cfg(not(target_os = "macos"))]
mod drawn;
#[cfg(not(target_os = "macos"))]
mod helper;
#[cfg(target_os = "macos")]
mod inline;
#[cfg(not(target_os = "macos"))]
mod keys;
#[cfg(not(target_os = "macos"))]
mod linux;
#[cfg(not(target_os = "macos"))]
mod picture;
#[cfg(not(target_os = "macos"))]
pub(super) mod program;
pub(crate) mod setup;
pub(super) mod still;

#[cfg(target_os = "macos")]
pub(super) use inline::Page;
#[cfg(not(target_os = "macos"))]
pub(super) use linux::Page;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context as _, Result};
pub(super) use murdock_core::forge::artifacts::page::{not_allowed, runs};
use murdock_core::forge::artifacts::{on_the_web, page};

use crate::change::ShownArtifact;

/// What a page may do in the panel: its scripts run, and other sites answer only where that was asked for.
fn allowed(remote: bool) -> page::Allowed {
    page::Allowed { scripts: true, remote }
}

pub(super) fn policy(remote: bool) -> String {
    page::policy(allowed(remote))
}

pub(super) fn with_policy(html: &str, remote: bool) -> String {
    page::with_policy(html, allowed(remote))
}

/// How long a page may take to show before it is stopped.
const READY_WITHIN: Duration = Duration::from_secs(15);

/// Set once the graphics card did not draw a page: until the app closes, every page is drawn on the
/// processor.
static CARD_FAILED: AtomicBool = AtomicBool::new(false);

pub(super) fn card_failed() -> bool {
    CARD_FAILED.load(Ordering::Relaxed)
}

pub(super) fn give_up_the_card() {
    if !CARD_FAILED.swap(true, Ordering::Relaxed) {
        tracing::warn!(target: "murdock::ui", "artifact pages are drawn on the processor until the app closes");
    }
}

pub(super) enum Shown {
    /// Being read and started. Setting the flag stops it, the program with it.
    Starting(Arc<AtomicBool>),
    /// Started. It may still be loading (`Page::shows`).
    Running(Page),
    /// It could not start: the reason.
    Refused(String),
    /// The browser has not let the artifact adapter reach where the page is kept: what it says. The
    /// person is asked for that where it stands.
    NotAllowed(String),
    /// It ran and stopped: the reason.
    Stopped(String),
}

/// Whether something in `html` comes from another site, and would load in the panel once that is asked for.
pub(super) fn from_other_sites(html: &str) -> bool {
    page::from_other_sites(html, allowed(true).scripts)
}

const ELSEWHERE: &str = "Parts of this page come from other sites.";

/// What is said of a run: above the page, or above its text. Nothing of a page that stands for itself.
pub(super) fn says(r: &PageRun) -> Option<String> {
    Some(match &r.shown {
        Shown::Starting(_) => return r.remote.then(|| Page::STARTING.into()),
        Shown::Running(p) => match p.runs(r.remote) {
            None => return r.elsewhere.then(|| ELSEWHERE.into()),
            Some(_) if !p.shows() => Page::STARTING.into(),
            Some(runs) if r.offers_the_web() => format!("{runs} {ELSEWHERE}"),
            Some(runs) => runs,
        },
        Shown::Refused(why) if r.unread.is_some() => format!("The page could not be read: {why}"),
        Shown::Refused(why) => format!("The page cannot run here ({why}). Its text is below."),
        Shown::NotAllowed(why) => why.clone(),
        Shown::Stopped(why) => format!("The page stopped ({why}). Its text is below."),
    })
}

/// What stands in the page's place until it shows, where the line over it does not say so.
pub(super) fn starts(r: &PageRun) -> Option<&'static str> {
    let quiet = match &r.shown {
        Shown::Starting(_) => !r.remote,
        Shown::Running(p) => !p.shows() && p.runs(r.remote).is_none(),
        _ => false,
    };
    quiet.then_some(Page::STARTING)
}

/// Whether the system lacks what would show it better, or at all: Settings says what.
pub(super) fn lacks_something(r: &PageRun) -> bool {
    match &r.shown {
        Shown::Running(p) => p.inside().is_none(),
        Shown::Refused(_) => r.no_engine,
        _ => false,
    }
}

/// Whether a page did not start for what the system lacks, and not for what the page is.
pub(super) fn for_the_system(_why: &anyhow::Error) -> bool {
    #[cfg(not(target_os = "macos"))]
    return _why
        .downcast_ref::<helper::NoWindow>()
        .is_some_and(|no| !matches!(no, helper::NoWindow::Other(_)));
    #[cfg(target_os = "macos")]
    false
}

/// Whether a running page has the keyboard: then Murdock acts on Escape alone.
pub(super) fn has_keyboard(run: Option<&PageRun>, window: &gpui::Window, cx: &gpui::App) -> bool {
    run.is_some_and(|r| matches!(&r.shown, Shown::Running(p) if p.has_keyboard(window, cx)))
}

pub(super) struct PageRun {
    pub(super) key: u64,
    pub(super) remote: bool,
    /// Whether parts of it come from other sites: known once it is read, before it runs.
    pub(super) elsewhere: bool,
    /// This run, apart from every earlier one of the same page.
    pub(super) run: u64,
    pub(super) shown: Shown,
    /// Whether the page was last told that the window is dark.
    pub(super) dark: bool,
    /// What the page says, where its comment only names it: read with the page.
    pub(super) text: Option<Arc<Vec<crate::markdown::Block>>>,
    /// Where the page is, when neither it nor its text is here: its comment only names it, and it could
    /// not be read.
    pub(super) unread: Option<String>,
    /// It did not start for what the system lacks.
    pub(super) no_engine: bool,
}

impl PageRun {
    pub(super) fn new(key: u64, remote: bool) -> (PageRun, Arc<AtomicBool>) {
        static RUNS: AtomicU64 = AtomicU64::new(0);
        let stop = Arc::new(AtomicBool::new(false));
        let run = RUNS.fetch_add(1, Ordering::Relaxed);
        let shown = Shown::Starting(stop.clone());
        let (text, unread) = (None, None);
        let fresh = PageRun {
            key,
            remote,
            elsewhere: false,
            run,
            shown,
            dark: false,
            text,
            unread,
            no_engine: false,
        };
        (fresh, stop)
    }

    /// Whether it runs without something of another site that it would load.
    pub(super) fn offers_the_web(&self) -> bool {
        self.elsewhere && !self.remote && matches!(self.shown, Shown::Running(_))
    }

    /// The window is dark now, or light: a running page is told once.
    pub(super) fn look(&mut self, dark: bool, cx: &mut gpui::App) {
        if let Shown::Running(page) = &mut self.shown
            && std::mem::replace(&mut self.dark, dark) != dark
        {
            page.look(dark, cx);
        }
    }
}

impl Drop for PageRun {
    fn drop(&mut self) {
        if let Shown::Starting(stop) = &self.shown {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

/// The scheme a page is served under, from memory.
fn scheme() -> String {
    format!("{}-artifact", murdock_core::brand::ID)
}

/// Where a page that is not in its artifact is read from.
#[derive(Clone)]
pub(super) struct Through {
    pub(super) forge: Option<Arc<dyn murdock_core::forge::Forge>>,
    pub(super) conn: Option<murdock_core::config::Connection>,
    pub(super) pr: Option<u64>,
}

/// `s`'s page as it runs: of its own file alone, or as the host has it.
pub(super) fn html_of(s: &ShownArtifact, through: &Through) -> Result<String> {
    match &s.file {
        Some(file) => page::of_file(file),
        None => page::html(&s.a, through.forge.as_deref().zip(through.pr), through.conn.as_ref()),
    }
}

/// Where `s`'s page is, for a person who cannot be shown it here.
pub(super) fn whereabouts(s: &ShownArtifact) -> Option<String> {
    match &s.file {
        Some(file) => Some(format!("Its file: {}", file.display())),
        None => page::whereabouts(&s.a),
    }
}

pub(super) enum Opened {
    Url(String),
    File(PathBuf),
}

/// `s`'s page for the system's browser: its address, or for a page without one a copy of it.
pub(super) fn open_page(s: &ShownArtifact, through: &Through) -> Result<Opened> {
    use std::hash::{Hash, Hasher};
    if let Some(url) = s.a.page.as_ref().filter(|p| on_the_web(p)) {
        return Ok(Opened::Url(url.clone()));
    }
    let html = html_of(s, through)?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    html.hash(&mut h);
    let dir = murdock_core::brand::cache_dir().context("no cache folder")?.join("artifacts");
    std::fs::create_dir_all(&dir)?;
    // The name of one kept here is a caption, of any length and in any letters.
    let kept = s.file.as_deref().and_then(|f| f.file_stem()).map(|f| f.to_string_lossy());
    let name = kept.unwrap_or(s.a.name.as_str().into()).replace(['/', '\\', ' '], "-");
    let file = dir.join(format!("{name}-{:016x}.html", h.finish()));
    std::fs::write(&file, with_policy(&html, false))?;
    Ok(Opened::File(file))
}
