use murdock_core::config::Config;
use murdock_core::remote;
use murdock_core::reports::{Channel, Desk, Scrub, crash};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{LazyLock, RwLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Crashes {
    Ask,
    Always,
    Never,
}

impl Crashes {
    pub const ALL: [Crashes; 3] = [Crashes::Ask, Crashes::Always, Crashes::Never];

    pub fn word(self) -> &'static str {
        match self {
            Crashes::Ask => "ask",
            Crashes::Always => "always",
            Crashes::Never => "never",
        }
    }
}

static CRASHES: AtomicU8 = AtomicU8::new(0);
static SCRUB: LazyLock<RwLock<Scrub>> = LazyLock::new(|| RwLock::new(Scrub::shut()));

pub fn crashes() -> Crashes {
    Crashes::ALL[CRASHES.load(Ordering::Relaxed) as usize]
}

pub fn scrub() -> Scrub {
    SCRUB.read().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn channel() -> Option<&'static Channel> {
    static HERE: LazyLock<Option<Channel>> = LazyLock::new(Channel::here);
    HERE.as_ref()
}

pub fn load(config: &Config) {
    if channel().is_none() {
        return;
    }
    let said = config.ui.crash_reports.as_deref();
    let at = Crashes::ALL.iter().position(|c| Some(c.word()) == said).unwrap_or(0);
    CRASHES.store(at as u8, Ordering::Relaxed);
    let names = remote::default_dir().map_or_else(Scrub::shut, |dir| Scrub::of(config, &dir));
    crash::set(crashes() != Crashes::Never, names.clone());
    *SCRUB.write().unwrap_or_else(|e| e.into_inner()) = names;
}

pub fn relearn_names() {
    if channel().is_some()
        && !remote::default_dir().is_some_and(|dir| scrub().knows(&dir))
        && let Ok(config) = Config::load()
    {
        load(&config);
    }
}

pub fn starting(config: &Config) {
    murdock_core::work::spawn("people", murdock_core::people::tidy);
    load(config);
    let (Some(to), Some(desk)) = (channel(), Desk::here()) else { return };
    crash::ended(&desk);
    let waiting = (crashes() != Crashes::Ask).then(|| desk.asks()).flatten();
    crash::arm(desk.clone(), crate::version(), scrub());
    let Some(report) = waiting else { return };
    let kept = match crashes() {
        Crashes::Never => desk.forget_crashes(),
        _ => desk.answered(&report, true),
    };
    if let Err(e) = kept {
        tracing::warn!(target: "murdock::reports", "a waiting crash report: {e:#}");
    }
    murdock_core::work::spawn("reports", move || desk.send(to, chrono::Utc::now()));
}

pub fn keep_sending() {
    let (Some(to), Some(desk)) = (channel(), Desk::here()) else { return };
    murdock_core::work::spawn("reports", move || {
        loop {
            desk.send(to, chrono::Utc::now());
            std::thread::sleep(std::time::Duration::from_secs(15 * 60));
        }
    });
}

pub fn recent_log() -> String {
    murdock_core::logfile::settle();
    let log = crate::logging::log_path().as_deref().and_then(crash::tail).unwrap_or_default();
    let names = Config::load().ok().zip(remote::default_dir());
    let names = names.map_or_else(Scrub::shut, |(config, dir)| Scrub::of_a_log(&config, &dir));
    let line = |l: &str| format!("{}\n", l.split_once(" args=[").map_or(l, |(before, _)| before));
    names.clean(&log.lines().map(line).collect::<String>())
}
