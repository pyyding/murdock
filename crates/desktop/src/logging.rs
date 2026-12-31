use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;

use murdock_core::{brand, logfile};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::FormatTime;
use tracing_subscriber::prelude::*;

pub const ENV: &str = murdock_core::env_var!("LOG");
const DEFAULT_FILTER: &str = "murdock=debug";

pub fn log_path() -> Option<PathBuf> {
    let dir = if cfg!(target_os = "macos") {
        murdock_core::brand::home()?.join("Library/Logs").join(brand::ID)
    } else {
        murdock_core::brand::system_data()?.join(brand::ID)
    };
    Some(dir.join(crate::instance::file(brand::ID, "log")))
}

pub fn init() {
    let explicit = std::env::var(ENV).ok();
    let filter = match explicit.as_deref() {
        None => EnvFilter::new(DEFAULT_FILTER),
        Some(v) if !v.contains('=') => EnvFilter::new(format!("murdock={v}")),
        Some(v) => EnvFilter::new(v),
    };
    let file = log_path().and_then(|p| {
        fs::create_dir_all(p.parent()?).ok()?;
        File::options().create(true).append(true).open(p).ok()
    });

    let to_file = file.and_then(logfile::open).map(|log| {
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_timer(LocalClock)
            .with_target(true)
            .with_writer(move || log)
    });
    let to_stderr = explicit.is_some().then(|| {
        tracing_subscriber::fmt::layer()
            .with_timer(LocalClock)
            .with_target(false)
            .with_writer(std::io::stderr)
    });
    tracing_subscriber::registry().with(filter).with(to_file).with(to_stderr).init();
}

struct LocalClock;

impl FormatTime for LocalClock {
    fn format_time(&self, w: &mut Writer<'_>) -> std::fmt::Result {
        write!(w, "{}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f"))
    }
}

/// Of a print that is not this program's own (`printed.rs`).
fn reader_left(info: &std::panic::PanicHookInfo) -> bool {
    info.payload()
        .downcast_ref::<String>()
        .is_some_and(|said| said.starts_with("failed printing to std") && said.contains("Broken pipe"))
}

pub fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if reader_left(info) {
            return crate::printed::ends_what_reads();
        }
        tracing::error!(target: "murdock", "panic: {info}");
        logfile::settle();
        let thread = std::thread::current();
        murdock_core::reports::crash::panicked(&info.to_string(), thread.name().unwrap_or("unnamed"), || {
            std::backtrace::Backtrace::force_capture().to_string()
        });
        let _ = std::io::stderr().flush();
        default(info);
    }));
}
