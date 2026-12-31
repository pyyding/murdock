#[macro_use]
mod printed;

mod app;
mod boot;
mod change;
mod cli;
mod clip;
mod diagram;
mod diffview;
mod editor;
mod field;
mod find;
mod frames;
use murdock_core::highlight;
mod held;
mod history;
mod icon;
mod inline;
mod instance;
mod intel;
mod keys;
mod layer;
mod logging;
mod long_line;
mod markdown;
mod memory;
mod menu;
mod moved;
mod off;
mod page;
mod peek;
mod pictures;
mod reach;
mod recent;
mod reel;
mod released;
mod remote_cli;
mod repo_page;
mod reports;
mod reveal;
mod ring;
mod rule;
mod scroll;
mod select;
mod sight;
use murdock_core::session;
use murdock_kit::{drag, hover, popup};
mod settings;
mod theme;
mod typo;
mod ui;
mod update;
mod when;
mod window_state;

use std::sync::Mutex;

use gpui::{
    App, Bounds, Menu, MenuItem, TitlebarOptions, WindowBounds, WindowOptions, actions, point, prelude::*,
    px, size,
};
use gpui_platform::application;
use murdock_core::brand;

pub use murdock_kit::menu::CloseWindow;

actions!(
    murdock,
    [
        Quit,
        About,
        CheckForUpdates,
        ReportProblem,
        SuggestIdea,
        OpenSettings,
        Hide,
        HideOthers,
        ShowAll,
        Minimize,
        WindowFullScreen,
        ReopenTab,
        Refresh,
        Back,
        GoBack,
        GoForward,
        FoldFolder,
        OpenFolder,
        Open,
        Look,
        RepoBefore,
        RepoAfter,
        NextFile,
        PrevFile,
        OpenLink,
        NextHunk,
        PrevHunk,
        NextThread,
        PrevThread,
        CommentHere,
        FocusPane,
        FocusTabs,
        StackHelp,
        Strike,
        StrikeUndo,
        StrikeRedo,
        ExpandBelow,
        ExpandAbove,
        ExpandFile,
        FileMenu,
        ShowKeys,
        FindOpen,
        SearchOpen,
        FindNext,
        FindPrev,
        FindCase,
        FindWord,
        FindRegex,
        PlayPause,
        ToggleArtifacts,
        ZoomIn,
        ZoomOut,
        ZoomFit,
        SeekBack,
        SeekForward,
        ToStart,
        CycleSpeed,
        FullScreen,
        CopyFrame,
        OpenPalette,
        SearchFiles
    ]
);

actions!(ide, [NextTab, PrevTab]);

#[derive(Clone, PartialEq, Eq, gpui::Action)]
#[action(namespace = murdock, no_json)]
pub enum GoTab {
    List,
    Tab(usize),
    Last,
}
actions!(text, [SelectAll, Copy]);

/// A key of a list, or of the code.
#[derive(Clone, PartialEq, Eq, gpui::Action)]
#[action(namespace = murdock, no_json)]
pub struct Walk(pub murdock_kit::list::Step);

/// The keys go to another line of the code.
#[derive(Clone, PartialEq, Eq, gpui::Action)]
#[action(namespace = murdock, no_json)]
pub struct WalkLine {
    pub on: bool,
    /// The lines between are picked.
    pub picks: bool,
}

/// AppKit moves the window on a press anywhere in its titlebar band unless the view under the
/// pointer says not to, and gpui's view does not say — so a tab picked up in the top row took
/// the window along.
#[cfg(target_os = "macos")]
fn keep_presses_off_the_frame() {
    use objc2::ffi::class_addMethod;
    use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};

    extern "C-unwind" fn no(_: &AnyObject, _: Sel) -> Bool {
        Bool::NO
    }
    let Some(class) = AnyClass::get(c"GPUIView") else {
        tracing::warn!("gpui's view class is not GPUIView; presses in the top row will move the window");
        return;
    };
    // SAFETY: the class is registered and the imp's signature matches the encoding it is
    // declared with (`BOOL` back, `self` and `_cmd` in), which is what `class_addMethod` asks.
    unsafe {
        let imp: Imp = std::mem::transmute(no as extern "C-unwind" fn(&AnyObject, Sel) -> Bool);
        class_addMethod(
            class as *const AnyClass as *mut AnyClass,
            Sel::register(c"mouseDownCanMoveWindow"),
            imp,
            c"c@:".as_ptr(),
        );
    }
}

#[cfg(not(target_os = "macos"))]
fn keep_presses_off_the_frame() {}

pub const BUILD: murdock_core::about::Build = murdock_core::about::Build {
    commit: env!("BUILD_COMMIT"),
    edited: !env!("BUILD_EDITED").is_empty(),
    at: env!("BUILD_AT"),
};

pub fn version() -> &'static str {
    static VERSION: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| BUILD.version());
    &VERSION
}

fn loggable(args: &[String]) -> &[String] {
    let words: Vec<&str> = args.iter().take(2).map(String::as_str).collect();
    match words.as_slice() {
        ["auth" | "bring", ..] => &args[..1],
        ["remote", "add"] => &args[..2],
        _ => args,
    }
}

fn main() {
    if let Err(e) = brand::claim() {
        eprintln!("{e:#}");
        std::process::exit(1);
    }
    // Asked while the file is still there.
    brand::program();
    memory::at_start();
    boot::start();
    logging::init();
    logging::install_panic_hook();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let said = loggable(&args);
    tracing::info!(target: "murdock", version = version(), args = ?said, "start");
    if args.is_empty() {
        released::starting();
    }
    match args.first().map(String::as_str) {
        None => run_window(),
        Some(url) if murdock_core::link::is_link(url) => {
            #[cfg(unix)]
            if send_url(url) {
                return;
            }
            released::starting();
            queue_urls(vec![url.to_string()]);
            run_window();
        }
        // The browser starts us as its native-messaging host, naming the extension that asked.
        Some(origin) if origin.starts_with("chrome-extension://") => {
            if let Err(e) = murdock_core::artifact_files::browser::run_host() {
                tracing::error!(target: "murdock::browser", "browser link: {e:#}");
                std::process::exit(1);
            }
        }
        Some(cmd) => {
            let ran = cli::run(cmd, &args[1..]);
            // Also where it failed on the way.
            murdock_core::intel::exact::stop();
            if let Err(e) = ran {
                std::process::exit(cli::safe::report(&e));
            }
        }
    }
}

static PENDING_URLS: Mutex<Vec<String>> = Mutex::new(Vec::new());
#[cfg(unix)]
static QUITTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn queue_urls(urls: Vec<String>) {
    tracing::info!(target: "murdock::ui", ?urls, "link");
    if let Ok(mut queue) = PENDING_URLS.lock() {
        queue.extend(urls);
    }
}

pub fn take_urls() -> Vec<String> {
    PENDING_URLS.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

/// GPUI receives macOS LaunchServices links itself, but only the bundle's window gets them. On
/// Linux a desktop entry starts a new process for each link, and on macOS a worktree's
/// instance has no bundle at all, so a small socket hands a link to the window already running.
#[cfg(unix)]
fn link_socket_path() -> Option<std::path::PathBuf> {
    brand::runtime_dir().or_else(brand::system_data).map(|dir| dir.join(instance::file(brand::ID, "sock")))
}

#[cfg(unix)]
pub(crate) fn send_url(url: &str) -> bool {
    link_socket_path().is_some_and(|path| send_to(&path, url))
}

/// Whether a window took `url`. Only its answer says so: the socket of one that is ending takes whatever is written
/// to it until its last thread is gone, or a program it was just starting has let go of its copy.
#[cfg(unix)]
fn send_to(path: &std::path::Path, url: &str) -> bool {
    use std::io::{ErrorKind, Read, Write};

    let asked = || {
        let mut socket = std::os::unix::net::UnixStream::connect(path)?;
        // One that is there and stands still reads it when it goes on.
        socket.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
        socket.write_all(url.as_bytes())?;
        socket.shutdown(std::net::Shutdown::Write)?;
        match socket.read(&mut [0]) {
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Ok(1),
            answer => answer,
        }
    };
    asked().is_ok_and(|answer: usize| answer > 0)
}

#[cfg(unix)]
pub(crate) fn window_is_up() -> bool {
    link_socket_path().is_some_and(|path| std::os::unix::net::UnixStream::connect(path).is_ok())
}

#[cfg(unix)]
fn start_link_listener() {
    let Some(path) = link_socket_path() else { return };
    murdock_core::work::spawn("src", move || {
        if let Err(e) = hear_links(&path, |url| {
            let open = !QUITTING.load(std::sync::atomic::Ordering::SeqCst);
            if open {
                queue_urls(vec![url]);
            }
            open
        }) {
            tracing::warn!("no links reach this window by {}: {e}", path.display());
        }
    });
}

/// Hears links at `path` for as long as it runs. Another window may have it, also one that was just closed: its
/// threads keep it open for a moment after the process looks ended. So this one waits until it is free. `takes` says
/// whether the link was taken, and its sender is answered only then.
#[cfg(unix)]
fn hear_links(path: &std::path::Path, takes: impl Fn(String) -> bool) -> std::io::Result<()> {
    use std::io::{Read, Write};

    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mine = std::fs::File::options().create(true).append(true).open(path.with_extension("lock"))?;
    match mine.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::Error(e)) => return Err(e),
        Err(std::fs::TryLockError::WouldBlock) => {
            tracing::info!(
                "another {} window hears the links: this one does once that has ended",
                brand::NAME
            );
            mine.lock()?;
        }
    }
    let _ = std::fs::remove_file(path);
    for mut stream in std::os::unix::net::UnixListener::bind(path)?.incoming().flatten() {
        let mut url = String::new();
        let read = (&stream).take(8192).read_to_string(&mut url);
        if read.is_ok() && murdock_core::link::is_link(&url) && takes(url) {
            let _ = stream.write_all(b"1");
        }
    }
    Ok(())
}

fn a_screen_of_its_own() {
    if let Some(why) = murdock_core::screen::refusal() {
        eprintln!("{why}");
        std::process::exit(1);
    }
}

fn run_lab() {
    a_screen_of_its_own();
    murdock_core::logfile::write_from_its_own_thread();
    theme::user::reload();
    if let Ok(cfg) = murdock_core::config::Config::load()
        && let Some(id) = std::env::var("MURDOCK_THEME").ok().or(cfg.ui.theme.clone())
    {
        theme::pick(&id);
    }
    application().with_assets(icon::Assets).run(|cx: &mut App| {
        field::init(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys(keys::bindings(&keys::read(keys::Os::current(), &Default::default()).bound));
        app::lab::open(cx);
    });
}

/// A Mac's menu bar, which draws beside each act the first key it has. ⌘H and ⌘M are the app's own to carry
/// out there: without an item they do nothing. macOS puts Enter Full Screen into View by itself.
fn menus(bound: &[keys::Bound]) -> Vec<Menu> {
    let of = |name: &str, item: MenuItem| keys::in_menu_bar(bound, name).then_some(item);
    let line = || Some(MenuItem::separator());
    let app = [
        Some(MenuItem::action(app::about::title(), About)),
        Some(MenuItem::action("Check for Updates…", CheckForUpdates)),
        reports::issues().map(|_| MenuItem::action("Report a Problem…", ReportProblem)),
        reports::issues().map(|_| MenuItem::action("Suggest an Idea…", SuggestIdea)),
        line(),
        of("settings", MenuItem::action("Settings…", OpenSettings)),
        line(),
        of("hide", MenuItem::action(format!("Hide {}", brand::NAME), Hide)),
        of("hide-others", MenuItem::action("Hide Others", HideOthers)),
        Some(MenuItem::action("Show All", ShowAll)),
        line(),
        of("quit", MenuItem::action(format!("Quit {}", brand::NAME), Quit)),
    ];
    let file = [
        of("close-tab", MenuItem::action("Close Tab / Window", CloseWindow)),
        of("reopen-tab", MenuItem::action("Reopen Closed Tab", ReopenTab)),
    ];
    let view =
        [of("refresh", MenuItem::action("Refresh", Refresh)), of("back", MenuItem::action("Back", Back))];
    vec![
        Menu::new(brand::NAME).items(app.into_iter().flatten()),
        Menu::new("File").items(file.into_iter().flatten()),
        Menu::new("View").items(view.into_iter().flatten()),
        Menu::new("Window").items(of("minimize", MenuItem::action("Minimize", Minimize))),
    ]
}

fn run_window() {
    a_screen_of_its_own();
    murdock_core::logfile::write_from_its_own_thread();
    memory::sweep_while_open();
    memory::watch();
    murdock_core::login_path::ask_login_shell();
    #[cfg(unix)]
    start_link_listener();
    theme::user::reload();
    if let Ok(cfg) = murdock_core::config::Config::load() {
        if let Some(id) = std::env::var("MURDOCK_THEME").ok().or(cfg.ui.theme.clone()) {
            theme::pick(&id);
        }
        theme::contrast::set_mode(cfg.review.contrast.unwrap_or_default());
        editor::load(&cfg.ui);
        page::load_sizes(&cfg.ui);
        app::load_suggestions(&cfg.ui.suggestions);
        settings::languages::load_auto(&cfg.ui);
        released::load_auto(&cfg.ui);
        reports::starting(&cfg);
    }
    let app = application().with_assets(icon::Assets);
    // Before the run loop: a `murdock://` link is as likely to be what starts the app as to
    // arrive at a running one, and the platform drops a URL that lands before a handler.
    app.on_open_urls(queue_urls);
    app.run(|cx: &mut App| {
        field::init(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_action(|_: &Hide, cx| cx.hide());
        cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
        cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
        let config = murdock_core::config::Config::load().unwrap_or_default().keys;
        let mut keyboard = keys::read(keys::Os::current(), &config);
        let mapper = cx.keyboard_mapper().clone();
        keys::on_this_board(&mut keyboard.bound, |c| mapper.get_key_equivalents()?.get(&c).copied());
        cx.bind_keys(keys::bindings(&keyboard.bound));
        cx.set_menus(menus(&keyboard.bound));
        app::set_shortcuts(keyboard);

        // macOS opens a `Maximized` window at the size it was given and then grows it before the person's eyes.
        let window_bounds = match cx.primary_display().filter(|_| cfg!(target_os = "macos")) {
            Some(screen) => WindowBounds::Windowed(screen.visible_bounds()),
            None => WindowBounds::Maximized(
                window_state::load().unwrap_or_else(|| Bounds::centered(None, size(px(1100.), px(720.)), cx)),
            ),
        };
        cx.on_app_quit(|cx| {
            #[cfg(unix)]
            QUITTING.store(true, std::sync::atomic::Ordering::SeqCst);
            for w in cx.windows() {
                let _ = w.update(cx, |_, window, _| window_state::save(window.window_bounds().get_bounds()));
            }
            released::quitting();
            murdock_core::intel::exact::stop();
            async {}
        })
        .detach();
        crate::boot::mark("gpui");
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(window_bounds),
                app_id: Some(instance::app_id()),
                titlebar: Some(TitlebarOptions {
                    title: Some(instance::title().into()),
                    appears_transparent: true,
                    traffic_light_position: cfg!(target_os = "macos")
                        .then(|| point(px(theme::TRAFFIC_LEFT), px((theme::STRIP_H - 14.) / 2.))),
                }),
                ..Default::default()
            },
            |window, cx| {
                let view = cx.new(|cx| app::Main::new(window, cx));
                let focus = view.read(cx).focus.clone();
                window.focus(&focus, cx);
                view
            },
        );
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            opened.await.expect("open main window");
            crate::boot::mark("window");
            keep_presses_off_the_frame();
            cx.update(|cx| cx.activate(true));
        })
        .detach();
    });
}

#[cfg(test)]
mod tests {
    use super::loggable;

    /// macOS puts its own into the View menu.
    #[test]
    fn the_menu_bar_has_no_full_screen_of_ours_and_its_key_is_still_bound() {
        let bound = crate::keys::resolve(&Default::default());
        for menu in super::menus(&bound) {
            for item in menu.items {
                if let gpui::MenuItem::Action { name, .. } = item {
                    assert!(!name.contains("Full Screen"), "{}: {name}", menu.name);
                }
            }
        }
        let act = crate::keys::SHORTCUTS.iter().find(|s| s.name == "window-full-screen").unwrap();
        assert_eq!(act.keys.on(crate::keys::Os::Mac), ["ctrl-cmd-f"]);
    }

    #[test]
    fn a_token_or_pairing_code_typed_on_the_command_line_is_not_logged() {
        let said: Vec<String> = ["auth", "github", "ghp_secret"].map(String::from).into();
        assert_eq!(loggable(&said), ["auth"]);
        let said: Vec<String> = ["remote", "add", "http://box:7777", "ggp_pairing"].map(String::from).into();
        assert_eq!(loggable(&said), ["remote", "add"]);
        let said: Vec<String> = ["bring", "send", "4719"].map(String::from).into();
        assert_eq!(loggable(&said), ["bring"]);
        let said: Vec<String> = ["remote", "list"].map(String::from).into();
        assert_eq!(loggable(&said), said.as_slice());
        let said: Vec<String> = ["pr", "12"].map(String::from).into();
        assert_eq!(loggable(&said), said.as_slice());
    }

    #[cfg(unix)]
    #[test]
    fn a_window_opened_while_another_still_has_the_links_hears_them_once_that_has_ended() {
        use std::os::unix::fs::MetadataExt;
        use std::time::{Duration, Instant};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("links.sock");
        // What the one before it has: std's own files, as its last thread leaves them.
        let before = std::fs::File::create(path.with_extension("lock")).unwrap();
        before.lock().unwrap();
        let hears = std::os::unix::net::UnixListener::bind(&path).unwrap();

        let at = path.clone();
        let last = murdock_core::work::spawn("last", move || {
            super::send_to(&at, &murdock_core::link::sync_url("before"))
        });
        let unread = hears.accept().unwrap();

        let (said, heard) = std::sync::mpsc::channel();
        let at = path.clone();
        let socket = std::fs::metadata(&path).unwrap().ino();
        murdock_core::work::spawn("links", move || super::hear_links(&at, move |url| said.send(url).is_ok()));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(std::fs::metadata(&path).unwrap().ino(), socket, "the one before it still hears them");

        drop((unread, hears, before));
        assert!(!last.join().unwrap(), "a link that went with the one before it is not said to be sent");
        let link = murdock_core::link::sync_url("after");
        let until = Instant::now() + Duration::from_secs(30);
        while !super::send_to(&path, &link) {
            assert!(Instant::now() < until, "nobody hears links any more");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(heard.recv_timeout(Duration::from_secs(30)).unwrap(), link);
    }
}
