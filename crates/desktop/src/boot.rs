use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
static PHASES: Mutex<Vec<(&'static str, u128)>> = Mutex::new(Vec::new());
static DONE: Mutex<bool> = Mutex::new(false);

pub fn start() {
    START.get_or_init(Instant::now);
}

fn since() -> u128 {
    START.get_or_init(Instant::now).elapsed().as_millis()
}

pub fn mark(phase: &'static str) {
    if *DONE.lock().unwrap_or_else(|e| e.into_inner()) {
        return;
    }
    let mut p = PHASES.lock().unwrap_or_else(|e| e.into_inner());
    if !p.iter().any(|(n, _)| *n == phase) {
        p.push((phase, since()));
    }
}

pub fn done() -> bool {
    *DONE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn finish(repos: usize, rows: usize) -> bool {
    {
        let mut done = DONE.lock().unwrap_or_else(|e| e.into_inner());
        if *done {
            return false;
        }
        *done = true;
    }
    let ms = since();
    let phases = PHASES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(n, t)| format!("{n}:{t}"))
        .collect::<Vec<_>>()
        .join(",");
    tracing::info!(
        target: "murdock::flow",
        flow = "boot",
        target = "app",
        outcome = "ok",
        steps = "-",
        ms,
        git = murdock_core::trace::git_total(),
        http = murdock_core::trace::http_total(),
        repos,
        rows,
        phases = %phases,
        "boot app: ok"
    );
    std::env::var(format!("{}EXIT_AFTER_BOOT", murdock_core::brand::ENV_PREFIX)).is_ok_and(|v| v == "1")
}
