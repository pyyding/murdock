use murdock_core::update::{self, News, Off, Offer, Start, Updater};
use semver::Version;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

pub fn updater() -> Result<&'static Updater, &'static Off> {
    static HERE: OnceLock<Result<Updater, Off>> = OnceLock::new();
    HERE.get_or_init(|| match crate::instance::name() {
        Some(_) => Err(Off::Dev),
        None => Updater::here(),
    })
    .as_ref()
}

static AUTO: AtomicBool = AtomicBool::new(true);

static CHECKOUT: AtomicBool = AtomicBool::new(true);

pub fn from_checkout() -> bool {
    CHECKOUT.load(Ordering::Relaxed)
}

pub fn load_auto(ui: &murdock_core::config::Ui) {
    CHECKOUT.store(ui.updates_from_checkout(), Ordering::Relaxed);
    AUTO.store(ui.auto_update(), Ordering::Relaxed);
}

pub fn auto() -> bool {
    AUTO.load(Ordering::Relaxed)
}

pub fn starting() {
    let Ok(updater) = updater() else { return };
    if !screen() {
        return;
    }
    match updater.starting(std::process::id(), update::alive) {
        Ok(Start::Fine) if updater.ready().is_some() => match updater.swap() {
            Ok(_) => become_it(&updater.program(), updater.unit()),
            Err(e) => tracing::warn!(target: "murdock::update", "putting the update in place: {e:#}"),
        },
        Ok(Start::Fine) => {}
        Ok(Start::PutBack { program, unit }) => become_it(&program, &unit),
        Err(e) => tracing::warn!(target: "murdock::update", "counting this start: {e:#}"),
    }
}

fn screen() -> bool {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::net::UnixStream;
        use std::path::PathBuf;
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        let wayland = var("WAYLAND_DISPLAY").map(|name| {
            // no folder: the display's own socket.
            let dir = var("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_default();
            UnixStream::connect(dir.join(name)).is_ok()
        });
        let x11 = || {
            var("DISPLAY").is_some_and(|d| match d.strip_prefix(':') {
                Some(n) => {
                    let n = n.split('.').next().unwrap_or_default();
                    UnixStream::connect(format!("/tmp/.X11-unix/X{n}")).is_ok()
                }
                None => true,
            })
        };
        // gpui takes Wayland when it is named, and does not fall back.
        wayland.unwrap_or_else(x11)
    }
    #[cfg(not(target_os = "linux"))]
    true
}

fn become_it(program: &std::path::Path, unit: &std::path::Path) {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    #[cfg(target_os = "macos")]
    {
        let _ = program;
        let mut open = std::process::Command::new("/usr/bin/open");
        open.arg("-n").arg(unit);
        if !args.is_empty() {
            open.arg("--args").args(&args);
        }
        if open.status().is_ok_and(|s| s.success()) {
            std::process::exit(0);
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = unit;
        murdock_core::logfile::settle();
        let e = std::os::unix::process::CommandExt::exec(std::process::Command::new(program).args(&args));
        tracing::error!(target: "murdock::update", "starting {}: {e}", program.display());
    }
}

pub fn quitting() {
    let Ok(updater) = updater() else { return };
    updater.proven();
    if updater.ready().is_some() {
        match updater.swap() {
            Ok(version) => tracing::info!(target: "murdock::update", "{version} put in place at quit"),
            Err(e) => tracing::warn!(target: "murdock::update", "putting the update in place: {e:#}"),
        }
    }
}

pub enum Found {
    Nothing,
    Offer(Offer),
    Ready { version: Version, news: Vec<News> },
}

pub fn look(updater: &Updater, get: bool, by_hand: bool) -> anyhow::Result<Found> {
    if let Some(found) = in_place(updater) {
        return Ok(found);
    }
    let ready = updater.ready();
    let offer = match updater.look(by_hand) {
        Ok(offer) => offer,
        Err(e) => match ready {
            Some(version) => return Ok(Found::Ready { version, news: vec![] }),
            None => return Err(e),
        },
    };
    let Some(offer) = offer else {
        return Ok(ready.map_or(Found::Nothing, |version| Found::Ready { version, news: vec![] }));
    };
    if ready.as_ref() != Some(&offer.version) {
        if !get {
            return Ok(Found::Offer(offer));
        }
        murdock_core::trace::timed("update: get the new version", || {
            let mut last = None;
            updater.prepare(&offer, |got, whole| {
                let percent = got * 100 / whole.max(1);
                if last.replace(percent) != Some(percent) {
                    // After the last byte it is unpacked, checked and tried.
                    let line = match got < whole {
                        true => format!("Getting {} · {percent} %", offer.version),
                        false => format!("Checking {}", offer.version),
                    };
                    saying(|s| (s.line, s.ready, s.got) = (Some(line), false, Some((got, whole))));
                }
            })
        })?;
    }
    Ok(Found::Ready { version: offer.version, news: offer.news })
}

pub fn in_place(updater: &Updater) -> Option<Found> {
    let version = updater.installed()?;
    (version > *updater.running()).then(|| Found::Ready { version, news: vec![] })
}

static SAYS: Mutex<Says> = Mutex::new(Says { line: None, ready: false, got: None, news: vec![] });

#[derive(Clone, Default, PartialEq)]
pub struct Says {
    pub line: Option<String>,
    pub ready: bool,
    /// The bytes that have come and all there are, while a version is fetched.
    pub got: Option<(u64, u64)>,
    pub news: Vec<News>,
}

fn saying(to: impl FnOnce(&mut Says)) {
    to(&mut SAYS.lock().unwrap_or_else(|e| e.into_inner()));
}

pub fn say(line: impl Into<String>) {
    saying(|s| (s.line, s.ready, s.got) = (Some(line.into()), false, None));
}

pub fn say_found(line: String, ready: bool, news: &[News]) {
    saying(|s| *s = Says { line: Some(line), ready, got: None, news: news.to_vec() });
}

pub fn says() -> Says {
    SAYS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
