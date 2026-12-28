use std::cell::RefCell;
use std::fmt::Display;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::LocalKey;
use std::time::Instant;

pub fn timed<T>(what: impl Display, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = f();
    let ms = start.elapsed().as_millis();
    if ms >= SLOW_MS {
        tracing::warn!(target: "murdock::timing", ms, "{what} (slow)");
    } else {
        tracing::info!(target: "murdock::timing", ms, "{what}");
    }
    out
}

pub use murdock_http::SLOW_MS;

#[derive(Debug, Default)]
pub struct Cost {
    git: AtomicUsize,
    http: AtomicUsize,
    git_ms: AtomicUsize,
    http_ms: AtomicUsize,
}

impl Cost {
    pub fn git_ms(&self) -> usize {
        self.git_ms.load(Ordering::Relaxed)
    }

    pub fn http_ms(&self) -> usize {
        self.http_ms.load(Ordering::Relaxed)
    }

    pub fn git(&self) -> usize {
        self.git.load(Ordering::Relaxed)
    }

    pub fn http(&self) -> usize {
        self.http.load(Ordering::Relaxed)
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Arc<Cost>>> = const { RefCell::new(None) };
}

static HTTP_TOTAL: AtomicUsize = AtomicUsize::new(0);

pub const HTTP_BUDGET_WARN: usize = 800;
static LAST_SEEN_THIS_HOUR: AtomicUsize = AtomicUsize::new(0);

fn crosses_budget_warn(before: usize, now: usize) -> bool {
    before < HTTP_BUDGET_WARN && now >= HTTP_BUDGET_WARN
}

static GIT_TOTAL: AtomicUsize = AtomicUsize::new(0);

pub fn git_total() -> usize {
    GIT_TOTAL.load(Ordering::Relaxed)
}

/// To what `count` of the flow this thread works for holds.
fn add(count: impl Fn(&Cost) -> &AtomicUsize, n: usize) {
    CURRENT.with(|c| {
        if let Some(cost) = c.borrow().as_ref() {
            count(cost).fetch_add(n, Ordering::Relaxed);
        }
    });
}

pub fn git_took(ms: u128) {
    add(|cost| &cost.git_ms, ms as usize);
}

pub fn http_took(ms: u128) {
    add(|cost| &cost.http_ms, ms as usize);
}

pub fn count_git() {
    GIT_TOTAL.fetch_add(1, Ordering::Relaxed);
    noted("git");
    add(|cost| &cost.git, 1);
}

pub fn count_http() {
    HTTP_TOTAL.fetch_add(1, Ordering::Relaxed);
    noted("http");
    crate::progress::request();
    add(|cost| &cost.http, 1);
}

pub fn count_bitbucket(method: &str, url: &str) {
    count_http();
    let host = crate::forge::ProviderKind::Bitbucket;
    crate::requests::note(host, method, url);
    let (all, limit) = (crate::requests::bitbucket_this_hour(), crate::requests::hourly_limit(host));
    if crosses_budget_warn(LAST_SEEN_THIS_HOUR.swap(all, Ordering::Relaxed), all) {
        tracing::warn!(target: "murdock::http", requests = all, "{all} Bitbucket requests this hour, of about {limit} the host allows");
    }
}

pub fn http_total() -> usize {
    HTTP_TOTAL.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Partial,
    Failed,
    Timeout,
    Cancelled,
}

impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Outcome::Ok => "ok",
            Outcome::Partial => "partial",
            Outcome::Failed => "failed",
            Outcome::Timeout => "timeout",
            Outcome::Cancelled => "cancelled",
        }
    }
}

impl Display for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

pub struct Flow {
    name: &'static str,
    target: String,
    started: Instant,
    cost: Arc<Cost>,
    steps: Option<Steps>,
    ended: bool,
    _attached: Attached<Arc<Cost>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Steps {
    done: usize,
    of: usize,
}

impl Display for Steps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.done, self.of)
    }
}

impl Flow {
    pub fn start(name: &'static str, target: impl Display) -> Self {
        let cost = Arc::new(Cost::default());
        let _attached = attach(cost.clone());
        Self {
            name,
            target: target.to_string(),
            started: Instant::now(),
            cost,
            steps: None,
            ended: false,
            _attached,
        }
    }

    pub fn cost(&self) -> Arc<Cost> {
        self.cost.clone()
    }

    pub fn set_steps(&mut self, done: usize, of: usize) {
        self.steps = Some(Steps { done, of });
    }

    pub fn end(mut self, outcome: Outcome) {
        self.emit(outcome.label());
    }

    pub fn run<T, E>(
        name: &'static str,
        target: impl Display,
        f: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        Self::run_judged(name, target, f, |_| Outcome::Ok)
    }

    pub fn run_judged<T, E>(
        name: &'static str,
        target: impl Display,
        f: impl FnOnce() -> Result<T, E>,
        judge: impl FnOnce(&T) -> Outcome,
    ) -> Result<T, E> {
        let flow = Flow::start(name, target);
        let out = f();
        flow.end(match &out {
            Ok(v) => judge(v),
            Err(_) => Outcome::Failed,
        });
        out
    }

    fn emit(&mut self, outcome: &str) {
        self.ended = true;
        let ms = self.started.elapsed().as_millis();
        let (git, http) = (self.cost.git(), self.cost.http());
        let (git_ms, http_ms) = (self.cost.git_ms(), self.cost.http_ms());
        let steps = self.steps.map_or_else(|| "-".into(), |s| s.to_string());
        tracing::info!(
            target: "murdock::flow",
            flow = %self.name,
            target = %self.target,
            outcome = %outcome,
            steps = %steps,
            ms,
            git,
            http,
            git_ms,
            http_ms,
            "{} {}: {outcome}",
            self.name,
            self.target
        );
    }
}

impl Drop for Flow {
    fn drop(&mut self) {
        if !self.ended {
            self.emit("abandoned");
        }
    }
}

pub fn attach(cost: Arc<Cost>) -> Attached<Arc<Cost>> {
    Attached::to(&CURRENT, Some(cost))
}

pub fn current() -> Option<Arc<Cost>> {
    CURRENT.with(|c| c.borrow().clone())
}

type OfThread<T> = LocalKey<RefCell<Option<T>>>;

/// What runs on this thread until it is dropped, which puts back what ran before.
pub struct Attached<T: 'static> {
    cell: &'static OfThread<T>,
    previous: Option<T>,
}

impl<T> Attached<T> {
    pub(crate) fn to(cell: &'static OfThread<T>, now: Option<T>) -> Self {
        Self { cell, previous: cell.replace(now) }
    }
}

impl<T> Drop for Attached<T> {
    fn drop(&mut self) {
        self.cell.set(self.previous.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_budget_warning_fires_once_on_crossing_however_far_the_count_jumps() {
        let w = HTTP_BUDGET_WARN;
        assert!(crosses_budget_warn(w - 1, w));
        assert!(crosses_budget_warn(w - 3, w + 5), "other processes moved it past the mark");
        assert!(!crosses_budget_warn(w, w + 1), "once");
        assert!(!crosses_budget_warn(w - 2, w - 1));
        assert!(!crosses_budget_warn(w + 40, w + 41));
        assert!(crosses_budget_warn(3, w), "a new hour starts from little again");
    }

    #[test]
    fn a_flow_counts_what_its_thread_and_attached_threads_do() {
        let flow = Flow::start("test", "x");
        count_git();
        count_http();
        let cost = flow.cost();
        crate::work::spawn("trace", move || {
            let _in = attach(cost);
            count_git();
            count_git();
        })
        .join()
        .unwrap();
        assert_eq!((flow.cost().git(), flow.cost().http()), (3, 1));
        flow.end(Outcome::Ok);
        count_git();
        assert!(current().is_none());
    }

    #[test]
    fn a_flow_inside_a_flow_gives_the_outer_one_back() {
        let outer = Flow::start("outer", "a");
        {
            let inner = Flow::start("inner", "b");
            count_git();
            assert_eq!(inner.cost().git(), 1);
            inner.end(Outcome::Ok);
        }
        count_git();
        assert_eq!(outer.cost().git(), 1, "the inner flow's work is its own");
        outer.end(Outcome::Ok);
    }

    #[test]
    fn a_flow_logs_its_steps_as_done_of_planned() {
        assert_eq!(Steps { done: 3, of: 4 }.to_string(), "3/4");
    }

    #[test]
    fn a_watched_thread_says_what_it_did_since_it_was_last_asked() {
        crate::work::spawn("trace", || {
            count_git();
            assert!(thread_io().is_empty(), "an unwatched thread notes nothing");
            watch_thread();
            count_git();
            note_command(&["log", "--format=%H", "-n", "1"]);
            count_http();
            note_read("config");
            assert_eq!(thread_io(), ["git log --format=%H -n", "http", "read config"]);
            assert!(thread_io().is_empty());
        })
        .join()
        .unwrap();
    }
}

thread_local! {
    static ON_THREAD: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

pub fn watch_thread() {
    ON_THREAD.with(|t| {
        let mut t = t.borrow_mut();
        if t.is_none() {
            *t = Some(Vec::new());
        }
    });
}

pub fn thread_io() -> Vec<String> {
    ON_THREAD.with(|t| t.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default())
}

fn noted(kind: &str) {
    ON_THREAD.with(|t| {
        if let Some(v) = t.borrow_mut().as_mut() {
            v.push(kind.to_string());
        }
    });
}

pub fn note_command(args: &[&str]) {
    ON_THREAD.with(|t| {
        if let Some(v) = t.borrow_mut().as_mut()
            && let Some(last) = v.last_mut()
            && last == "git"
        {
            *last = format!("git {}", args.iter().take(3).copied().collect::<Vec<_>>().join(" "));
        }
    });
}

pub fn note_read(what: &str) {
    noted(&format!("read {what}"));
}

pub fn read_to_string(path: impl AsRef<std::path::Path>) -> std::io::Result<String> {
    note_path(path.as_ref());
    std::fs::read_to_string(path)
}

pub fn read(path: impl AsRef<std::path::Path>) -> std::io::Result<Vec<u8>> {
    note_path(path.as_ref());
    std::fs::read(path)
}

pub fn metadata(path: impl AsRef<std::path::Path>) -> std::io::Result<std::fs::Metadata> {
    note_path(path.as_ref());
    std::fs::metadata(path)
}

pub(crate) fn note_path(path: &std::path::Path) {
    let watched = ON_THREAD.with(|t| t.borrow().is_some());
    if watched {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        noted(&format!("read file {name}"));
    }
}
