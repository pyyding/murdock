use std::cell::Cell;
use std::time::{Duration, Instant};

use gpui::{IntoElement, Styled, canvas};

const SLOW_FRAME: Duration = Duration::from_millis(50);

#[derive(Default, Clone, Copy)]
struct Sums {
    frames: u32,
    build: Duration,
    total: Duration,
    worst: Duration,
    over_16: u32,
}

thread_local! {
    static SKELETONS: Cell<u32> = const { Cell::new(0) };
    static SITES: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
    static SPAN_SITES: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
    static SPAN: Cell<Option<(Instant, u32)>> = const { Cell::new(None) };
    static STARTED: Cell<Option<Instant>> = const { Cell::new(None) };
    static BUILT: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    static SUMS: Cell<Sums> = Cell::new(Sums::default());
}

pub fn skeleton(site: &'static str) {
    SKELETONS.set(SKELETONS.get() + 1);
    SITES.with(|s| {
        let mut s = s.borrow_mut();
        if !s.contains(&site) {
            s.push(site);
        }
    });
}

pub fn begin() {
    trace_begin();
    SKELETONS.set(0);
    SITES.with(|s| s.borrow_mut().clear());
    STARTED.set(Some(Instant::now()));
}

pub fn built() {
    if let Some(at) = STARTED.get() {
        BUILT.set(at.elapsed());
    }
}

pub fn marker() -> impl IntoElement {
    canvas(|_, _, _| (), |_, _, _, _| painted()).absolute().size_0()
}

fn skeleton_span() {
    let n = SKELETONS.get();
    if n > 0 {
        let now: Vec<&'static str> = SITES.with(|s| s.borrow().clone());
        SPAN_SITES.with(|s| {
            let mut s = s.borrow_mut();
            for site in now {
                if !s.contains(&site) {
                    s.push(site);
                }
            }
        });
    }
    match (SPAN.get(), n) {
        (None, 0) => {}
        (None, n) => SPAN.set(Some((Instant::now(), n))),
        (Some((since, most)), 0) => {
            SPAN.set(None);
            let sites = SPAN_SITES.with(|s| std::mem::take(&mut *s.borrow_mut())).join("+");
            tracing::info!(
                target: "murdock::timing",
                ms = since.elapsed().as_millis() as u64,
                most,
                sites = %sites,
                "skeletons"
            );
        }
        (Some((since, most)), n) => SPAN.set(Some((since, most.max(n)))),
    }
}

fn painted() {
    skeleton_span();
    let Some(at) = STARTED.take() else { return };
    let total = at.elapsed();
    let build = BUILT.get();
    trace_painted(build, total);
    if total >= SLOW_FRAME {
        tracing::warn!(
            target: "murdock::timing",
            ms = total.as_millis() as u64,
            build_ms = build.as_millis() as u64,
            "frame (slow frame)"
        );
    }
    let mut s = SUMS.get();
    s.frames += 1;
    s.build += build;
    s.total += total;
    s.worst = s.worst.max(total);
    s.over_16 += (total > Duration::from_millis(16)) as u32;
    SUMS.set(s);
}

pub fn report() {
    let s = SUMS.replace(Sums::default());
    if s.frames == 0 {
        return;
    }
    let mean = |d: Duration| d.as_secs_f64() * 1000. / s.frames as f64;
    tracing::debug!(
        target: "murdock::timing",
        frames = s.frames,
        build_ms = format!("{:.1}", mean(s.build)),
        frame_ms = format!("{:.1}", mean(s.total)),
        worst_ms = s.worst.as_millis() as u64,
        over_16ms = s.over_16,
        "frames"
    );
}

static TRACE: std::sync::OnceLock<Option<std::sync::Mutex<std::fs::File>>> = std::sync::OnceLock::new();

fn trace() -> Option<&'static std::sync::Mutex<std::fs::File>> {
    TRACE
        .get_or_init(|| {
            let path = std::env::var(format!("{}FRAME_TRACE", murdock_core::brand::ENV_PREFIX)).ok()?;
            std::fs::File::create(path).ok().map(std::sync::Mutex::new)
        })
        .as_ref()
}

thread_local! {
    static REGIONS: std::cell::RefCell<Vec<(&'static str, Duration)>> = const { std::cell::RefCell::new(Vec::new()) };
    static ASKED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    static THIS_FRAME: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    static EPOCH: Cell<Option<Instant>> = const { Cell::new(None) };
    static PHASE: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

pub fn mark(phase: &str) {
    PHASE.with(|p| *p.borrow_mut() = phase.to_string());
}

pub fn region<R>(name: &'static str, build: impl FnOnce() -> R) -> R {
    if trace().is_none() {
        return build();
    }
    let at = Instant::now();
    let out = build();
    REGIONS.with(|r| r.borrow_mut().push((name, at.elapsed())));
    out
}

#[track_caller]
pub fn notify<T: 'static>(cx: &mut gpui::Context<T>) {
    if trace().is_some() {
        let at = std::panic::Location::caller();
        let file = at.file().rsplit("src/").next().unwrap_or(at.file());
        ASKED.with(|a| a.borrow_mut().push(format!("{file}:{}", at.line())));
    }
    cx.notify();
}

fn since_epoch() -> u64 {
    let epoch = EPOCH.get().unwrap_or_else(|| {
        let now = Instant::now();
        EPOCH.set(Some(now));
        now
    });
    epoch.elapsed().as_millis() as u64
}

fn write(t: &std::sync::Mutex<std::fs::File>, line: serde_json::Value) {
    use std::io::Write as _;
    if let Ok(mut f) = t.lock() {
        let _ = writeln!(f, "{line}");
    }
}

fn trace_begin() {
    if trace().is_none() {
        return;
    }
    REGIONS.with(|r| r.borrow_mut().clear());
    murdock_core::trace::watch_thread();
    let between = murdock_core::trace::thread_io();
    if !between.is_empty() {
        write(
            trace().expect("on"),
            serde_json::json!({ "t": since_epoch(), "between": between, "phase": PHASE.with(|p| p.borrow().clone()) }),
        );
    }
    let asked = ASKED.with(|a| std::mem::take(&mut *a.borrow_mut()));
    THIS_FRAME.with(|f| *f.borrow_mut() = asked);
}

fn trace_painted(build: Duration, total: Duration) {
    let Some(t) = trace() else { return };
    let regions: serde_json::Map<String, serde_json::Value> = REGIONS.with(|r| {
        r.borrow().iter().map(|(n, d)| (n.to_string(), serde_json::json!(d.as_micros() as u64))).collect()
    });
    let asked = THIS_FRAME.with(|f| std::mem::take(&mut *f.borrow_mut()));
    write(
        t,
        serde_json::json!({
            "t": since_epoch(),
            "build_us": build.as_micros() as u64,
            "total_us": total.as_micros() as u64,
            "regions": regions,
            "asked": asked,
            "io": murdock_core::trace::thread_io(),
            "phase": PHASE.with(|p| p.borrow().clone()),
        }),
    );
}
