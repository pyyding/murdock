use murdock_core::config::Config;
use murdock_core::remote;
use murdock_core::reports::issue::Issues;
use murdock_core::reports::{Desk, Scrub, crash};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, RwLock};

static ASKS: AtomicBool = AtomicBool::new(true);
static SCRUB: LazyLock<RwLock<Scrub>> = LazyLock::new(|| RwLock::new(Scrub::shut()));

/// Whether a crash writes a report, which the next start asks about.
pub fn asks() -> bool {
    ASKS.load(Ordering::Relaxed)
}

pub fn issues() -> Option<&'static Issues> {
    static HERE: LazyLock<Option<Issues>> = LazyLock::new(Issues::here);
    HERE.as_ref()
}

pub fn load(config: &Config) {
    if issues().is_none() {
        return;
    }
    ASKS.store(config.ui.crash_reports.as_deref() != Some("never"), Ordering::Relaxed);
    let names = remote::default_dir().map_or_else(Scrub::shut, |dir| Scrub::of(config, &dir));
    crash::set(asks(), names.clone());
    *SCRUB.write().unwrap_or_else(|e| e.into_inner()) = names;
}

fn scrub() -> Scrub {
    SCRUB.read().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn relearn_names() {
    if issues().is_some()
        && !remote::default_dir().is_some_and(|dir| scrub().knows(&dir))
        && let Ok(config) = Config::load()
    {
        load(&config);
    }
}

pub fn starting(config: &Config) {
    load(config);
    let (Some(_), Some(desk)) = (issues(), Desk::here()) else { return };
    crash::ended(&desk);
    crash::arm(desk.clone(), crate::version(), scrub());
    if !asks()
        && let Err(e) = desk.forget()
    {
        tracing::warn!(target: "murdock::reports", "a waiting crash report: {e:#}");
    }
}
