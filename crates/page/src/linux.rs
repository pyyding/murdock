use std::io::Write as _;
use std::sync::mpsc::{Receiver, channel};

use murdock_page_lines::{DARK, LIGHT, NO_SANDBOX, OVER_MEMORY, REMOTE, TRY};
use serde::Deserialize;

#[derive(Deserialize, Clone)]
struct Page {
    title: String,
    scheme: String,
    policy: String,
    html: String,
    /// Whether the app's window is dark.
    dark: bool,
}

pub(crate) fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let remote = args.iter().any(|a| a == REMOTE);
    let inside = args.iter().any(|a| a == sandbox::INSIDE);
    // A made-up run, even one started by hand, keeps off the person's screen. Once, out here: inside the
    // network namespace the X sockets `claim` looks for are out of sight, and what it leaves of the
    // environment is what the program inside gets.
    if !inside && let Err(e) = murdock_core::brand::claim() {
        fail(&format!("{e:#}"));
    }
    if args.iter().any(|a| a == "--check") {
        // Its libraries loaded: what a release checks.
        say("ok");
        return;
    }
    let only_try = args.iter().any(|a| a == TRY);
    if !inside {
        sandbox::enter(remote, only_try);
    }
    if !remote {
        sandbox::cut_off_or_end();
    }
    if only_try {
        say("ready");
        return;
    }
    let mut line = String::new();
    let page = match std::io::stdin().read_line(&mut line) {
        Ok(n) if n > 0 => {
            serde_json::from_str::<Page>(&line).unwrap_or_else(|e| fail(&format!("no page: {e}")))
        }
        _ => fail("no page on stdin"),
    };
    let start = format!("{}://page/", page.scheme);
    let hears = listen();
    window::run(page, start, hears);
}

mod sandbox {
    use std::io::{PipeReader, Write as _};
    use std::os::fd::AsRawFd as _;
    use std::process::Command;

    use super::{NO_SANDBOX, REMOTE, TRY, fail};

    pub(super) const INSIDE: &str = "--inside";

    /// What a window needs of `/run`: the person's own folder (the screen, sound, input methods), what NixOS
    /// keeps there, disks with the person's files, and the names of people.
    const OF_RUN: [&str; 6] = [
        "/run/user",
        "/run/opengl-driver",
        "/run/opengl-driver-32",
        "/run/current-system",
        "/run/media",
        "/run/systemd/userdb",
    ];

    /// Go on in a second process, which this one watches, and without `remote` with no network. It keeps the
    /// session's files, names and process ids: input methods, the clipboard and the desktop's services go
    /// by them. This process waits rather than becoming bubblewrap: `--die-with-parent` ends the page when
    /// the thread that started it ends, and the app's thread ends once the page shows.
    pub(super) fn enter(remote: bool, only_try: bool) -> ! {
        let me = std::fs::read_link("/proc/self/exe").unwrap_or_else(|e| fail(&format!("where am I: {e}")));
        let names;
        let mut page = if remote {
            let mut page = Command::new(me);
            page.arg(REMOTE);
            page
        } else {
            let Some(bwrap) = super::on_path("bwrap") else { fail(NO_SANDBOX) };
            let mut page = Command::new(bwrap);
            // Everything as it is, but no network, and none of the services that go to it for others: they
            // listen on a file in `/run` (systemd-resolved, nscd, avahi, the system's bus), which an empty
            // network does not cut. A name a page only mentions was looked up through them.
            page.args(["--dev-bind", "/", "/", "--unshare-net", "--die-with-parent", "--tmpfs", "/run"]);
            page.args(OF_RUN.iter().flat_map(|at| ["--dev-bind-try", at, at]));
            // Nor is the desktop's proxy service asked the way to an address, over the session's bus: a proxy
            // script looks the name up.
            page.args(["--setenv", "GIO_USE_PROXY_RESOLVER", "dummy"]);
            // Nor gvfsd for file shares, which a page opens none of: GTK waits 25 s at the start for one that
            // does not answer.
            page.args(["--setenv", "GIO_USE_VFS", "local"]);
            names = names_from_files().unwrap_or_else(|e| fail(&format!("no sandbox for the page: {e}")));
            if let Some((file, at)) = &names {
                page.args(["--ro-bind-data", &file.as_raw_fd().to_string(), at]);
            }
            page.arg("--").arg(me);
            page
        };
        if only_try {
            page.arg(TRY);
        }
        match murdock_page_lines::run_watched(page.arg(INSIDE)) {
            Ok(code) => std::process::exit(code),
            Err(why) => fail(&why),
        }
    }

    /// `/etc/nsswitch.conf` with the names of machines from files alone, for a service that listens outside
    /// `/run`, and where it goes: the file itself where that is a link. Without one, glibc asks no service.
    fn names_from_files() -> std::io::Result<Option<(PipeReader, String)>> {
        let Ok(at) = std::fs::canonicalize("/etc/nsswitch.conf") else { return Ok(None) };
        let now = std::fs::read_to_string(&at)?;
        let others = now.lines().filter(|l| !l.trim_start().starts_with("hosts:"));
        let names: String = others.chain(["hosts: files"]).flat_map(|l| [l, "\n"]).collect();
        let (read, mut write) = std::io::pipe()?;
        write.write_all(names.as_bytes())?;
        // SAFETY: a plain call on a descriptor that is open: bubblewrap is to get it.
        if unsafe { libc::fcntl(read.as_raw_fd(), libc::F_SETFD, 0) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Some((read, at.to_string_lossy().into_owned())))
    }

    /// Inside, without the network: refuse if there is any way out.
    pub(super) fn cut_off_or_end() {
        if let Some(other) = interfaces().into_iter().find(|i| i != "lo") {
            fail(&format!("the page would reach the network through {other}"));
        }
    }

    /// The network interfaces this process can use.
    fn interfaces() -> Vec<String> {
        let dev = std::fs::read_to_string("/proc/self/net/dev").unwrap_or_default();
        dev.lines()
            .skip(2)
            .filter_map(|l| l.split_once(':'))
            .map(|(name, _)| name.trim().to_string())
            .collect()
    }
}

fn on_path(name: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file())
}

mod window {
    use super::*;
    use gtk::prelude::*;
    use std::cell::Cell;
    use std::rc::Rc;
    use webkit2gtk::{
        DownloadExt as _, NavigationPolicyDecisionExt as _, PermissionRequestExt as _,
        PolicyDecisionExt as _, ResponsePolicyDecisionExt as _, SettingsExt as _, URIRequestExt as _,
        URISchemeRequestExt as _, URISchemeResponseExt as _, WebContextExt as _, WebViewExt,
    };
    use webkit2gtk::{
        LoadEvent, NavigationPolicyDecision, PolicyDecisionType, ResponsePolicyDecision, URISchemeRequest,
        URISchemeResponse, WebContext, WebView,
    };

    pub(super) fn run(page: Page, start: String, hears: Receiver<Hears>) {
        if on_path("bwrap").is_none() {
            fail(NO_SANDBOX);
        }
        gtk::init().unwrap_or_else(|e| fail(&format!("no display: {e}")));
        be_dark(page.dark);
        // Before anything starts a web process: WebKitGTK cannot turn the sandbox on after.
        let context = WebContext::new_ephemeral();
        context.set_sandbox_enabled(true);
        if !context.is_sandbox_enabled() {
            fail("the web engine would not sandbox the page");
        }
        context.connect_download_started(|_, d| d.cancel());
        let (html, policy) = (page.html, page.policy);
        context.register_uri_scheme(&page.scheme, move |req: &URISchemeRequest| {
            let body = gtk::glib::Bytes::from(html.as_bytes());
            let input = gtk::gio::MemoryInputStream::from_bytes(&body);
            let response = URISchemeResponse::new(&input, body.len() as i64);
            response.set_status(200, None);
            response.set_content_type("text/html; charset=utf-8");
            let headers = soup::MessageHeaders::new(soup::MessageHeadersType::Response);
            headers.append("Content-Security-Policy", &policy);
            response.set_http_headers(headers);
            req.finish_with_response(&response);
        });

        let view = WebView::with_context(&context);
        if let Some(s) = WebViewExt::settings(&view) {
            s.set_enable_developer_extras(false);
            s.set_javascript_can_open_windows_automatically(false);
            s.set_allow_file_access_from_file_urls(false);
            s.set_allow_universal_access_from_file_urls(false);
            s.set_enable_media_stream(false);
            s.set_enable_webrtc(false);
            s.set_enable_hyperlink_auditing(false);
            #[allow(deprecated)]
            s.set_enable_dns_prefetching(false);
            s.set_enable_write_console_messages_to_stdout(false);
        }
        let ours = start.clone();
        view.connect_decide_policy(move |_, decision, kind| {
            match kind {
                PolicyDecisionType::NavigationAction => {
                    let to = decision
                        .downcast_ref::<NavigationPolicyDecision>()
                        .and_then(|d| d.navigation_action())
                        .and_then(|a| a.request())
                        .and_then(|r| r.uri());
                    match to {
                        Some(u) if u.starts_with(&ours) => decision.use_(),
                        _ => decision.ignore(),
                    }
                }
                PolicyDecisionType::Response => match decision.downcast_ref::<ResponsePolicyDecision>() {
                    Some(d) if d.is_mime_type_supported() => decision.use_(),
                    _ => decision.ignore(),
                },
                _ => decision.ignore(),
            }
            true
        });
        view.connect_permission_request(|_, req| {
            req.deny();
            true
        });
        view.connect_context_menu(|_, _, _, _| true);
        // Ready only once the page is there, so the app never says it runs when it does not.
        let ready = Rc::new(Cell::new(false));
        view.connect_load_changed(move |_, event| {
            if event == LoadEvent::Finished && !ready.replace(true) {
                say("ready");
            }
        });
        view.connect_load_failed(|_, _, _, e| {
            say(&format!("refused the page did not load: {e}"));
            false
        });
        view.connect_web_process_terminated(|_, why| {
            let why = match why {
                webkit2gtk::WebProcessTerminationReason::ExceededMemoryLimit => OVER_MEMORY,
                webkit2gtk::WebProcessTerminationReason::Crashed => "the page's process crashed",
                _ => "the page's process was ended",
            };
            say(&format!("refused {why}"));
            gtk::main_quit();
        });

        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_title(&page.title);
        window.set_default_size(1100, 800);
        window.add(&view);
        view.load_uri(&start);
        window.show_all();
        window.connect_delete_event(|_, _| {
            say("closed");
            gtk::main_quit();
            gtk::glib::Propagation::Proceed
        });
        gtk::glib::timeout_add_local(std::time::Duration::from_millis(50), move || {
            while let Ok(heard) = hears.try_recv() {
                match heard {
                    Hears::Dark(dark) => be_dark(dark),
                    Hears::Gone => {
                        gtk::main_quit();
                        return gtk::glib::ControlFlow::Break;
                    }
                }
            }
            gtk::glib::ControlFlow::Continue
        });
        gtk::main();
    }

    /// What the page hears when it asks whether the person's window is dark. WebKitGTK goes by this setting, and
    /// by a theme whose name ends in "-dark", so the system's own theme is not used.
    fn be_dark(dark: bool) {
        if let Some(settings) = gtk::Settings::default() {
            settings.set_gtk_theme_name(Some("Adwaita"));
            settings.set_gtk_application_prefer_dark_theme(dark);
        }
    }
}

/// What the app says after the page.
enum Hears {
    Dark(bool),
    /// It closed stdin.
    Gone,
}

// The one thread here: it waits for the app to close stdin, and ends with it. The page runs in the
// web engine's own processes.
#[allow(clippy::disallowed_methods)]
fn listen() -> Receiver<Hears> {
    let (tx, rx) = channel();
    let _ = std::thread::Builder::new().name("stdin".into()).stack_size(256 * 1024).spawn(move || {
        let mut line = String::new();
        while matches!(std::io::stdin().read_line(&mut line), Ok(n) if n > 0) {
            let look = [(DARK, true), (LIGHT, false)].into_iter().find(|(word, _)| *word == line.trim());
            if let Some((_, dark)) = look {
                let _ = tx.send(Hears::Dark(dark));
            }
            line.clear();
        }
        let _ = tx.send(Hears::Gone);
    });
    rx
}

fn say(what: &str) {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{what}");
    let _ = out.flush();
}

fn fail(why: &str) -> ! {
    say(&format!("refused {why}"));
    std::process::exit(2)
}
