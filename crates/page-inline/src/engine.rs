//! One page in WPE WebKit, drawn off screen: its frames into the shared memory, the person's input in.
//!
//! WebKit draws the next frame once it has the last one back, and gets it back when its pixels are in
//! the memory. They go in when the app has read what was there, which it says as it shows it: so the
//! page runs at the pace of the person's screen, and one nobody sees draws nothing.

use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::{CStr, c_char, c_int, c_uint};
use std::fs::File;
use std::io::{Read as _, Write as _};
use std::os::fd::{AsRawFd as _, IntoRawFd as _};
use std::path::PathBuf;
use std::sync::OnceLock;

use murdock_page_lines::{Asked, Frame, LONGEST, Memory, OVER_MEMORY, Page, Rect, Said, Size, Turns, line};

use crate::card::{Display, Reader};
use crate::sandbox::{self, Streams};
use crate::wpe::{self, Damage, Failure, NONE, Ptr, Str, c, said, wpe};

/// WebKit multiplies a precise scroll from a mouse or a touchpad by this.
const SCROLL: f64 = 2.5;
/// How long the card may take for one frame, and for the first.
const FRAME_MS: c_uint = 2_000;
const FIRST_MS: c_uint = 8_000;
/// What a page's process may hold: past a third WebKit lets go of what it can make again, at all of it
/// the page ends. A heavy page at 2 pixels a point holds 500 MB, or 750 in a window as big as a 4K screen.
/// The process looks by itself, this often, so one that never rests is not caught.
const MEMORY_MB: c_uint = 2048;
const MEMORY_SECONDS: f64 = 2.;

static OUT: OnceLock<File> = OnceLock::new();

/// Tell the app.
pub fn say(what: &Said) {
    let text = line(what);
    let _ = match OUT.get() {
        Some(mut out) => out.write_all(text.as_bytes()),
        None => std::io::stdout().write_all(text.as_bytes()),
    };
}

/// Say why the page does not run, and end.
pub fn fail(why: &str) -> ! {
    say(&Said::Refused(why.into()));
    std::process::exit(2)
}

/// The card cannot draw it: the app starts the program again without.
fn no_card(why: &str) -> ! {
    say(&Said::NoCard(why.into()));
    std::process::exit(2)
}

/// A frame WebKit drew that is not in the memory yet.
struct Drawn {
    buffer: Ptr,
    size: (c_int, c_int),
    changed: Damage,
    /// Its pixels can be read: at once, or when the card is done.
    there: bool,
    /// What ends the program when the card never is.
    late: c_uint,
}

struct Run {
    display: Ptr,
    view: Ptr,
    toplevel: Ptr,
    clipboard: Ptr,
    memory: RefCell<Memory>,
    turns: RefCell<Turns>,
    drawn: RefCell<Option<Drawn>>,
    reader: RefCell<Option<Reader>>,
    size: Cell<(c_int, c_int)>,
    /// The last numbered input handed to the engine.
    input: Cell<u64>,
    held: Cell<c_uint>,
    stage: Cell<Stage>,
    web: Ptr,
    served: &'static Served,
    cursor: RefCell<String>,
    /// The clipboard changes by our own hand.
    pasting: Cell<bool>,
    no_import: bool,
}

/// What the page is served as. It never changes, and WebKit asks for it as often as it likes.
struct Served {
    page: Page,
    start: String,
}

/// How far the program is. Only words said before `Page` can move the page to another engine, and the
/// person's page is not in this one until then.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// An empty page is to be drawn: the whole way from WebKit's processes to the memory is tried on it.
    Empty,
    /// The engine works, and the person's page is being loaded.
    Loading,
    /// What WebKit draws is the person's page.
    Page,
}

thread_local! {
    // The engine runs on one thread and calls back there. Set once, as each thing exists.
    static RUN: OnceCell<&'static Run> = const { OnceCell::new() };
    static CARD: OnceCell<(Ptr, Ptr)> = const { OnceCell::new() };
    static VIEW: Cell<usize> = const { Cell::new(0) };
    static TYPING: Cell<Ptr> = const { Cell::new(NONE) };
    static TYPING_CLASS: Cell<usize> = const { Cell::new(0) };
    static COMPOSING: RefCell<String> = const { RefCell::new(String::new()) };
}

fn run_now() -> Option<&'static Run> {
    RUN.with(|r| r.get().copied())
}

pub fn run(nodes: Vec<PathBuf>, no_import: bool) -> ! {
    let Streams { from, to, memory } = sandbox::own_streams();
    let _ = OUT.set(File::from(to));
    if let Err(why) = wpe::open() {
        say(&match why {
            wpe::No::Missing(why) => Said::Missing(why),
            wpe::No::Old(version) => Said::TooOld(version),
            wpe::No::Unfit(why) => Said::Refused(why),
        });
        std::process::exit(2)
    }
    let memory = Memory::open(memory).unwrap_or_else(|e| fail(&format!("no memory for its frames: {e}")));
    let mut lines = Lines { from: File::from(from), read: Vec::new() };
    let Some(page) = lines.first() else { fail("no page was handed to it") };
    let card = nodes.first().map(|node| (node, Display::open(node).unwrap_or_else(|why| no_card(&why))));
    // SAFETY: the calls are WPE's and GLib's as their headers spell them, on objects made here that are
    // never freed: they live as long as the program.
    unsafe {
        start(page, memory, card, no_import);
        // What came right behind the page is read already, and nothing more may come.
        lines.obey();
        let lines = Box::into_raw(Box::new(lines));
        let fd = (*lines).from.as_raw_fd();
        (wpe().g_unix_fd_add_full)(0, fd, wpe::SOURCE_ANY, heard, lines.cast(), NONE);
        (wpe().g_main_loop_run)((wpe().g_main_loop_new)(NONE, 0));
    }
    std::process::exit(0)
}

/// The app's lines, taken from its pipe as they come.
struct Lines {
    from: File,
    read: Vec<u8>,
}

impl Lines {
    /// Read once. False when the app is gone.
    fn more(&mut self) -> bool {
        let had = self.read.len();
        self.read.resize(had + 64 * 1024, 0);
        let got = self.from.read(&mut self.read[had..]).unwrap_or(0);
        self.read.truncate(had + got);
        got > 0
    }

    fn next(&mut self) -> Option<Vec<u8>> {
        let end = self.read.iter().position(|b| *b == b'\n')?;
        Some(self.read.drain(..=end).collect())
    }

    fn obey(&mut self) {
        let Some(run) = run_now() else { return };
        while let Some(line) = self.next() {
            if let Ok(asked) = serde_json::from_slice(&line) {
                run.asked(asked);
            }
        }
    }

    fn first(&mut self) -> Option<Page> {
        loop {
            if let Some(line) = self.next() {
                return serde_json::from_slice(&line).ok();
            }
            if !self.more() {
                return None;
            }
        }
    }
}

extern "C" fn heard(_: c_int, _: c_uint, lines: Ptr) -> c_int {
    // SAFETY: the `Lines` leaked for this source, used nowhere else.
    let lines = unsafe { &mut *lines.cast::<Lines>() };
    if !lines.more() {
        std::process::exit(0);
    }
    lines.obey();
    1
}

/// # Safety
/// Called once, on the thread that then runs the main loop.
unsafe fn start(page: Page, memory: Memory, card: Option<(&PathBuf, Display)>, no_import: bool) {
    let w = wpe();
    let end = std::ptr::null::<c_char>();
    // SAFETY: as `run` says.
    unsafe {
        let display = (w.g_object_new)(display_class(card.is_some()), end);
        let mut failure = std::ptr::null_mut();
        let reader = card.map(|(node, card)| {
            let node = c(&node.to_string_lossy());
            let device = (w.wpe_drm_device_new)(node.as_ptr(), node.as_ptr());
            CARD.with(|c| c.set((device, card.egl)).ok());
            if (w.wpe_display_get_egl_display)(display, &mut failure).is_null() {
                no_card(&said(failure));
            }
            card.reader().unwrap_or_else(|why| no_card(&why))
        });
        if (w.wpe_display_connect)(display, &mut failure) == 0 {
            fail(&format!("WPE WebKit gives no off-screen display: {}", said(failure)));
        }
        be_dark(display, page.dark);
        let limits = (w.webkit_memory_pressure_settings_new)();
        (w.webkit_memory_pressure_settings_set_memory_limit)(limits, MEMORY_MB);
        (w.webkit_memory_pressure_settings_set_kill_threshold)(limits, 1.);
        (w.webkit_memory_pressure_settings_set_poll_interval)(limits, MEMORY_SECONDS);
        let limited = c"memory-pressure-settings".as_ptr();
        let context = (w.g_object_new)((w.webkit_web_context_get_type)(), limited, limits, end);
        (w.webkit_memory_pressure_settings_free)(limits);
        let session = (w.webkit_network_session_new_ephemeral)();
        connect(session, c"download-started", download as Ptr);
        let scheme = c(&page.scheme);
        let served: &'static Served =
            Box::leak(Box::new(Served { start: format!("{}://page/", page.scheme), page }));
        let data = (served as *const Served).cast_mut().cast();
        (w.webkit_web_context_register_uri_scheme)(context, scheme.as_ptr(), serve, data, NONE);

        let web = (w.g_object_new)(
            (w.webkit_web_view_get_type)(),
            c"display".as_ptr(),
            display,
            c"web-context".as_ptr(),
            context,
            c"network-session".as_ptr(),
            session,
            end,
        );
        limit((w.webkit_web_view_get_settings)(web));
        (w.g_signal_connect_data)(web, c"decide-policy".as_ptr(), decide as Ptr, data, NONE, 0);
        connect(web, c"permission-request", permission as Ptr);
        connect(web, c"context-menu", yes as Ptr);
        connect(web, c"load-changed", loaded as Ptr);
        connect(web, c"load-failed", not_loaded as Ptr);
        connect(web, c"web-process-terminated", ended as Ptr);

        let view = (w.webkit_web_view_get_wpe_view)(web);
        let toplevel = (w.wpe_view_get_toplevel)(view);
        if toplevel.is_null() {
            fail("WPE WebKit gives the page no window");
        }
        let clipboard = (w.wpe_display_get_clipboard)(display);
        let on_card = reader.is_some();
        let run = Box::leak(Box::new(Run {
            display,
            view,
            toplevel,
            clipboard,
            memory: RefCell::new(memory),
            turns: RefCell::default(),
            drawn: RefCell::default(),
            reader: RefCell::new(reader),
            size: Cell::new((0, 0)),
            input: Cell::new(0),
            held: Cell::new(0),
            stage: Cell::new(Stage::Empty),
            web,
            served,
            cursor: RefCell::default(),
            pasting: Cell::new(false),
            no_import,
        }));
        RUN.with(|r| r.set(run).ok());
        connect(clipboard, c"notify::change-count", copied as Ptr);
        (w.wpe_toplevel_state_changed)(toplevel, wpe::ACTIVE);
        if on_card {
            (w.g_timeout_add)(FIRST_MS, no_first_frame, NONE);
        }
        run.size_to(served.page.size);
        (w.webkit_web_view_load_uri)(web, c(&served.start).as_ptr());
    }
}

/// # Safety
/// `object` has the signal `name`, and `to` the arguments the signal hands on.
unsafe fn connect(object: Ptr, name: &CStr, to: Ptr) {
    // SAFETY: the caller's promise.
    unsafe { (wpe().g_signal_connect_data)(object, name.as_ptr(), to, NONE, NONE, 0) };
}

/// What the page hears when it asks whether the person's window is dark.
///
/// # Safety
/// `display` is a live `WPEDisplay`.
unsafe fn be_dark(display: Ptr, dark: bool) {
    let w = wpe();
    // SAFETY: the display's own settings, and a key of WPE's that takes a yes or no.
    unsafe {
        let settings = (w.wpe_display_get_settings)(display);
        let (key, no_error) = (wpe::DARK.as_ptr(), std::ptr::null_mut());
        (w.wpe_settings_set_boolean)(settings, key, dark as c_int, wpe::BY_THE_PROGRAM, no_error);
    }
}

/// Turn off what a page here has no use for. WebRTC finds its own way past a page's policy, so a page
/// does not run with it.
///
/// # Safety
/// `settings` is a live `WebKitSettings`.
unsafe fn limit(settings: Ptr) {
    let w = wpe();
    let end = std::ptr::null::<c_char>();
    for off in [
        c"enable-webrtc",
        c"enable-media-stream",
        c"enable-developer-extras",
        c"enable-fullscreen",
        c"enable-write-console-messages-to-stdout",
        c"allow-file-access-from-file-urls",
        c"allow-universal-access-from-file-urls",
        c"javascript-can-access-clipboard",
        c"javascript-can-open-windows-automatically",
    ] {
        // SAFETY: an object's first word is its class; each of these is a yes or no where it exists.
        unsafe {
            let class = *settings.cast::<Ptr>();
            if (w.g_object_class_find_property)(class, off.as_ptr()).is_null() {
                if off == c"enable-webrtc" {
                    fail("WPE WebKit cannot say that WebRTC is off");
                }
                continue;
            }
            let mut on: c_int = 1;
            (w.g_object_set)(settings, off.as_ptr(), 0 as c_int, end);
            (w.g_object_get)(settings, off.as_ptr(), &raw mut on, end);
            if off == c"enable-webrtc" && on != 0 {
                fail("WPE WebKit would not turn WebRTC off");
            }
        }
    }
}

fn display_class(card: bool) -> usize {
    let w = wpe();
    // SAFETY: these take nothing and return the number of a class.
    let (display, view, typing) = unsafe {
        ((w.wpe_display_get_type)(), (w.wpe_view_get_type)(), (w.wpe_input_method_context_get_type)())
    };
    VIEW.set(wpe::subclass(
        view,
        c"PageView",
        &[
            (wpe::VIEW_RENDER, render as Ptr),
            (wpe::VIEW_CURSOR_NAME, cursor as Ptr),
            (wpe::VIEW_CURSOR_BYTES, own_cursor as Ptr),
        ],
    ));
    TYPING_CLASS.set(wpe::subclass(
        typing,
        c"PageTyping",
        &[
            (wpe::INPUT_PREEDIT, composing as Ptr),
            (wpe::INPUT_FOCUS_IN, typing_starts as Ptr),
            (wpe::INPUT_FOCUS_OUT, typing_ends as Ptr),
            (wpe::INPUT_CARET, caret as Ptr),
        ],
    ));
    let mut functions = vec![
        (wpe::DISPLAY_CONNECT, yes as Ptr),
        (wpe::DISPLAY_CREATE_VIEW, new_view as Ptr),
        (wpe::DISPLAY_INPUT_METHOD, new_typing as Ptr),
        (wpe::DISPLAY_TOPLEVEL, new_toplevel as Ptr),
    ];
    if card {
        functions.push((wpe::DISPLAY_EGL, card_egl as Ptr));
        functions.push((wpe::DISPLAY_DRM, card_device as Ptr));
        functions.push((wpe::DISPLAY_EXPLICIT_SYNC, yes as Ptr));
    }
    wpe::subclass(display, c"PageDisplay", &functions)
}

// What WebKit calls: the functions of the classes above, then the signals. Each has the arguments its
// header gives it, and each runs on the main loop's thread.

extern "C" fn yes() -> c_int {
    1
}

extern "C" fn new_view(display: Ptr) -> Ptr {
    // SAFETY: the class of `display_class`, which has this property.
    unsafe { (wpe().g_object_new)(VIEW.get(), c"display".as_ptr(), display, std::ptr::null::<c_char>()) }
}

extern "C" fn new_toplevel(display: Ptr, _views: c_uint) -> Ptr {
    let kind = wpe().wpe_toplevel_headless_get_type;
    // SAFETY: as above.
    unsafe { (wpe().g_object_new)(kind(), c"display".as_ptr(), display, std::ptr::null::<c_char>()) }
}

extern "C" fn new_typing(_display: Ptr, view: Ptr) -> Ptr {
    let end = std::ptr::null::<c_char>();
    // SAFETY: as above. WebKit keeps it as long as the page, which is as long as the program.
    let typing = unsafe { (wpe().g_object_new)(TYPING_CLASS.get(), c"view".as_ptr(), view, end) };
    TYPING.set(typing);
    typing
}

extern "C" fn card_egl(_display: Ptr, _failure: *mut *mut Failure) -> Ptr {
    CARD.with(|c| c.get().map_or(NONE, |c| c.1))
}

extern "C" fn card_device(_display: Ptr) -> Ptr {
    CARD.with(|c| c.get().map_or(NONE, |c| c.0))
}

extern "C" fn render(
    _view: Ptr,
    buffer: Ptr,
    changed: *const Damage,
    n: c_uint,
    _failure: *mut *mut Failure,
) -> c_int {
    let changed = if changed.is_null() || n == 0 {
        &[]
    } else {
        // SAFETY: WebKit's `n` rectangles, there until this returns.
        unsafe { std::slice::from_raw_parts(changed, n as usize) }
    };
    if let Some(run) = run_now() {
        run.drew(buffer, changed);
    }
    1
}

extern "C" fn cursor(_view: Ptr, name: Str) {
    // SAFETY: a NUL-terminated name, there until this returns.
    let name = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    if let Some(run) = run_now()
        && *run.cursor.borrow() != name
    {
        *run.cursor.borrow_mut() = name.clone().into_owned();
        say(&Said::Cursor(name.into_owned()));
    }
}

extern "C" fn own_cursor(view: Ptr, _: Ptr, _: c_uint, _: c_uint, _: c_uint, _: c_uint, _: c_uint) {
    // A page's own picture for a pointer is not shown.
    cursor(view, c"default".as_ptr());
}

extern "C" fn composing(_: Ptr, text: *mut *mut c_char, lines: *mut Ptr, cursor: *mut c_uint) {
    let composing = COMPOSING.with(|c| c.borrow().clone());
    // SAFETY: WebKit's three places to write to, each of which may be null.
    unsafe {
        if !text.is_null() {
            *text = (wpe().g_strdup)(c(&composing).as_ptr());
        }
        if !lines.is_null() {
            *lines = NONE;
        }
        if !cursor.is_null() {
            *cursor = composing.encode_utf16().count() as c_uint;
        }
    }
}

extern "C" fn typing_starts(_: Ptr) {
    say(&Said::Typing(true));
}

extern "C" fn typing_ends(_: Ptr) {
    say(&Said::Typing(false));
}

extern "C" fn caret(_: Ptr, x: c_int, y: c_int, w: c_int, h: c_int) {
    let at = |n: c_int| n.max(0) as u32;
    say(&Said::Caret(Rect { x: at(x), y: at(y), w: at(w), h: at(h) }));
}

extern "C" fn serve(request: Ptr, served: Ptr) {
    let w = wpe();
    // SAFETY: the `Served` leaked in `start`; the response takes the headers, and the request the rest.
    unsafe {
        let page = &(*served.cast::<Served>()).page;
        let empty = run_now().is_none_or(|run| run.stage.get() == Stage::Empty);
        // What is drawn of the empty one can be seen for a frame: white, it flashed in a dark window.
        let html = if empty { "<meta name=color-scheme content='light dark'>" } else { page.html.as_str() };
        let size = html.len();
        let body = (w.g_memory_input_stream_new_from_data)(html.as_ptr(), size as isize, NONE);
        let answer = (w.webkit_uri_scheme_response_new)(body, size as i64);
        (w.webkit_uri_scheme_response_set_status)(answer, 200, std::ptr::null());
        (w.webkit_uri_scheme_response_set_content_type)(answer, c"text/html; charset=utf-8".as_ptr());
        let headers = (w.soup_message_headers_new)(1);
        let policy = c(&page.policy);
        (w.soup_message_headers_append)(headers, c"Content-Security-Policy".as_ptr(), policy.as_ptr());
        (w.webkit_uri_scheme_response_set_http_headers)(answer, headers);
        (w.webkit_uri_scheme_request_finish_with_response)(request, answer);
        (w.g_object_unref)(answer);
        (w.g_object_unref)(body);
    }
}

extern "C" fn download(_session: Ptr, download: Ptr, _: Ptr) {
    // SAFETY: the download the signal is about.
    unsafe { (wpe().webkit_download_cancel)(download) }
}

extern "C" fn permission(_web: Ptr, request: Ptr, _: Ptr) -> c_int {
    // SAFETY: the request the signal is about.
    unsafe { (wpe().webkit_permission_request_deny)(request) }
    1
}

/// The page stays the page: no other address, no new window, nothing but what a page shows.
extern "C" fn decide(_web: Ptr, decision: Ptr, kind: c_int, served: Ptr) -> c_int {
    let w = wpe();
    // SAFETY: the decision is of the class its kind says, and `served` is the one leaked in `start`.
    unsafe {
        let stays = match kind {
            wpe::DECIDE_NAVIGATION => {
                let action = (w.webkit_navigation_policy_decision_get_navigation_action)(decision);
                let to = (w.webkit_uri_request_get_uri)((w.webkit_navigation_action_get_request)(action));
                let ours = (*served.cast::<Served>()).start.as_bytes();
                !to.is_null() && CStr::from_ptr(to).to_bytes().starts_with(ours)
            }
            wpe::DECIDE_RESPONSE => (w.webkit_response_policy_decision_is_mime_type_supported)(decision) != 0,
            _ => false,
        };
        if stays {
            (w.webkit_policy_decision_use)(decision)
        } else {
            (w.webkit_policy_decision_ignore)(decision)
        }
    }
    1
}

extern "C" fn loaded(_web: Ptr, event: c_int, _: Ptr) {
    // Once the page's own content is what is drawn. Pictures it waits for do not keep it from showing.
    if event == wpe::LOAD_COMMITTED
        && let Some(run) = run_now()
        && run.stage.get() == Stage::Loading
    {
        run.stage.set(Stage::Page);
        run.hand_on();
    }
}

extern "C" fn not_loaded(_web: Ptr, _event: c_int, _to: Str, failure: *const Failure, _: Ptr) -> c_int {
    // A link the page may not follow fails too, and the page goes on.
    if run_now().is_none_or(|run| run.stage.get() != Stage::Page) {
        // SAFETY: the signal's error, whose message is a NUL-terminated string.
        let why = unsafe { CStr::from_ptr((*failure).message) }.to_string_lossy();
        fail(&format!("the page did not load: {why}"));
    }
    1
}

extern "C" fn ended(_web: Ptr, why: c_int, _: Ptr) {
    if run_now().is_some_and(|run| run.reader.borrow().is_some() && run.stage.get() == Stage::Empty) {
        no_card("WebKit's process ended before it drew");
    }
    fail(match why {
        wpe::OVER_MEMORY => OVER_MEMORY,
        _ => "the page's process crashed",
    })
}

extern "C" fn copied(clipboard: Ptr, _: Ptr, _: Ptr) {
    if run_now().is_none_or(|run| run.pasting.get()) {
        return;
    }
    // SAFETY: the clipboard the signal is about; the text is ours to free.
    unsafe {
        let mut size = 0;
        let text = (wpe().wpe_clipboard_read_text)(clipboard, c"text/plain".as_ptr(), &mut size);
        if !text.is_null() {
            let copied = Said::Copied(CStr::from_ptr(text).to_string_lossy().into_owned());
            (wpe().g_free)(text.cast());
            // One too long for a line stays in the page.
            if line(&copied).len() as u64 <= LONGEST {
                say(&copied);
            }
        }
    }
}

extern "C" fn no_first_frame(_: Ptr) -> c_int {
    if run_now().is_some_and(|run| run.stage.get() == Stage::Empty) {
        no_card("it drew nothing");
    }
    0
}

extern "C" fn card_is_late(_: Ptr) -> c_int {
    no_card("it did not finish a frame")
}

extern "C" fn card_is_done(fd: c_int, _: c_uint, _: Ptr) -> c_int {
    // SAFETY: the fence of `drew`, handed to this source alone.
    unsafe { libc::close(fd) };
    if let Some(run) = run_now() {
        if let Some(drawn) = run.drawn.borrow_mut().as_mut() {
            drawn.there = true;
            // SAFETY: the timer `drew` started, which ends the program when it runs.
            unsafe { (wpe().g_source_remove)(drawn.late) };
        }
        run.hand_on();
    }
    0
}

extern "C" fn hand_on_later(_: Ptr) -> c_int {
    if let Some(run) = run_now() {
        run.hand_on();
    }
    0
}

impl Run {
    /// WebKit drew into `buffer`. It is WebKit's again once `hand_on` is through with it.
    fn drew(&self, buffer: Ptr, changed: &[Damage]) {
        let w = wpe();
        // SAFETY: a live buffer, kept until `hand_on` gives it back.
        unsafe {
            let size = ((w.wpe_buffer_get_width)(buffer), (w.wpe_buffer_get_height)(buffer));
            let changed = if size == self.size.get() { around(changed, size) } else { None };
            let changed = changed.unwrap_or(Damage { x: 0, y: 0, w: size.0, h: size.1 });
            let on_card = (w.g_type_check_instance_is_a)(buffer, (w.wpe_buffer_dma_buf_get_type)()) != 0;
            (w.g_object_ref)(buffer);
            let mut drawn = Drawn { buffer, size, changed, there: !on_card, late: 0 };
            if on_card {
                if self.no_import {
                    no_card("a check asked for this");
                }
                let mut reader = self.reader.borrow_mut();
                let Some(reader) = reader.as_mut() else {
                    fail("WPE WebKit drew on a card it was not given")
                };
                let done = reader.start(buffer, changed).unwrap_or_else(|why| no_card(&why));
                drawn.late = (w.g_timeout_add)(FRAME_MS, card_is_late, NONE);
                let done = done.into_raw_fd();
                (w.g_unix_fd_add_full)(0, done, wpe::SOURCE_ANY, card_is_done, NONE, NONE);
            } else {
                if self.reader.borrow().is_some() {
                    no_card("WPE WebKit drew without it");
                }
                // Not from inside WebKit's own call.
                (w.g_idle_add_full)(0, hand_on_later, NONE, NONE);
            }
            *self.drawn.borrow_mut() = Some(drawn);
        }
    }

    /// Put the frame that waits in the memory, if it is there and the app has read the last one.
    fn hand_on(&self) {
        let stage = self.stage.get();
        let mut waits = self.drawn.borrow_mut();
        if stage == Stage::Loading || !self.turns.borrow().free() {
            return;
        }
        let Some(drawn) = waits.take_if(|d| d.there) else { return };
        drop(waits);
        let Damage { x, y, w, h } = drawn.changed;
        let side = |n: c_int| n.max(0) as u32;
        let frame = Frame {
            w: side(drawn.size.0),
            h: side(drawn.size.1),
            changed: Rect { x: side(x), y: side(y), w: side(w), h: side(h) },
            input: self.input.get(),
        };
        if let Err(why) = self.turns.borrow_mut().frame(&frame) {
            fail(&format!("the page is too big to show: {why}"));
        }
        let mut memory = self.memory.borrow_mut();
        let reader = self.reader.borrow();
        let mut put = false;
        if let Some(reader) = reader.as_ref() {
            let row = w as usize * 4;
            let read = reader.pixels(drawn.changed, |pixels| put = memory.put(&frame, pixels, row));
            if let Err(why) = read {
                no_card(&why);
            }
        } else {
            // SAFETY: a live shared-memory buffer; its bytes are there as long as it is.
            unsafe {
                let stride = (wpe().wpe_buffer_shm_get_stride)(drawn.buffer) as usize;
                let mut size = 0;
                let at = (wpe().g_bytes_get_data)((wpe().wpe_buffer_shm_get_data)(drawn.buffer), &mut size);
                let start = y as usize * stride + x as usize * 4;
                if !at.is_null() && start < size {
                    let pixels = std::slice::from_raw_parts(at.add(start), size - start);
                    put = memory.put(&frame, pixels, stride);
                }
            }
        }
        if !put {
            fail("WPE WebKit handed over a frame that is not whole");
        }
        match stage {
            Stage::Page => {
                self.size.set(drawn.size);
                say(&Said::Frame(frame));
            }
            _ => {
                // The app heard nothing of this frame: the page's first is the first.
                *self.turns.borrow_mut() = Turns::default();
                self.turns.borrow_mut().asked(self.served.page.size);
                say(&Said::Ready(reader.as_ref().map_or_else(wpe::version, |r| r.name.clone())));
                self.stage.set(Stage::Loading);
                // SAFETY: the view of `start`, and an address that ends in NUL.
                unsafe { (wpe().webkit_web_view_load_uri)(self.web, c(&self.served.start).as_ptr()) };
            }
        }
        drop((memory, reader));
        // SAFETY: the reference `drew` took goes last.
        unsafe {
            (wpe().wpe_view_buffer_rendered)(self.view, drawn.buffer);
            (wpe().wpe_view_buffer_released)(self.view, drawn.buffer);
            (wpe().g_object_unref)(drawn.buffer);
        }
    }

    fn asked(&self, asked: Asked) {
        let w = wpe();
        let time = now();
        // SAFETY: the view and its toplevel live as long as the program; WPE copies what it is given,
        // and an event is let go once the view had it.
        unsafe {
            let event = |n: u64, event: Ptr| {
                self.input.set(n);
                (w.wpe_view_event)(self.view, event);
                (w.wpe_event_unref)(event);
            };
            match asked {
                Asked::Size(size) => self.size_to(size),
                Asked::Took => {
                    self.turns.borrow_mut().took();
                    self.hand_on();
                }
                Asked::Show(on) => (w.wpe_view_set_visible)(self.view, on as c_int),
                Asked::Dark(dark) => be_dark(self.display, dark),
                Asked::Focus(true) => (w.wpe_view_focus_in)(self.view),
                Asked::Focus(false) => {
                    self.held.set(0);
                    (w.wpe_view_focus_out)(self.view)
                }
                Asked::Move { n, x, y, mods } => {
                    let (kind, mods) = (wpe::POINTER_MOVE, mods | self.held.get());
                    let from = wpe::FROM_MOUSE;
                    event(n, (w.wpe_event_pointer_move_new)(kind, self.view, from, time, mods, x, y, 0., 0.));
                }
                Asked::Leave => {
                    let (kind, from) = (wpe::POINTER_LEAVE, wpe::FROM_MOUSE);
                    let n = self.input.get();
                    event(
                        n,
                        (w.wpe_event_pointer_move_new)(kind, self.view, from, time, 0, -1., -1., 0., 0.),
                    );
                }
                Asked::Press { n, down, button, clicks, x, y, mods } => {
                    let bit = wpe::BUTTON1_HELD << (button.clamp(1, 5) - 1);
                    self.held.set(if down { self.held.get() | bit } else { self.held.get() & !bit });
                    let kind = if down { wpe::POINTER_DOWN } else { wpe::POINTER_UP };
                    let clicks = if down { clicks.max(1) } else { 0 };
                    let mods = mods | self.held.get();
                    let from = wpe::FROM_MOUSE;
                    event(
                        n,
                        (w.wpe_event_pointer_button_new)(
                            kind, self.view, from, time, mods, button, x, y, clicks,
                        ),
                    );
                }
                Asked::Scroll { n, x, y, dx, dy, wheel, ended, mods } => {
                    let from = if wheel { wpe::FROM_MOUSE } else { wpe::FROM_TOUCHPAD };
                    let (dx, dy) = (dx / SCROLL, dy / SCROLL);
                    let ended = ended as c_int;
                    event(n, (w.wpe_event_scroll_new)(self.view, from, time, mods, dx, dy, 1, ended, x, y));
                }
                Asked::Key { n, down, sym, code, mods } => {
                    let kind = if down { wpe::KEY_DOWN } else { wpe::KEY_UP };
                    let from = wpe::FROM_KEYBOARD;
                    event(n, (w.wpe_event_keyboard_new)(kind, self.view, from, time, mods, code, sym));
                }
                Asked::Clip(text) => {
                    self.pasting.set(true);
                    let content = (w.wpe_clipboard_content_new)();
                    (w.wpe_clipboard_content_set_text)(content, c(&text).as_ptr());
                    (w.wpe_clipboard_set_content)(self.clipboard, content);
                    (w.wpe_clipboard_content_unref)(content);
                    self.pasting.set(false);
                }
                Asked::Composing(text) => {
                    let was = COMPOSING.with(|c| c.replace(text.clone()));
                    match (was.is_empty(), text.is_empty()) {
                        (true, true) => {}
                        (_, true) => self.typing(c"preedit-finished"),
                        (first, false) => {
                            if first {
                                self.typing(c"preedit-started");
                            }
                            self.typing(c"preedit-changed");
                        }
                    }
                }
                Asked::Typed(text) => {
                    COMPOSING.with(|c| c.borrow_mut().clear());
                    if !TYPING.get().is_null() {
                        let text = c(&text);
                        (w.g_signal_emit_by_name)(TYPING.get(), c"committed".as_ptr(), text.as_ptr());
                    }
                }
            }
        }
    }

    fn size_to(&self, size: Size) {
        let w = wpe();
        self.turns.borrow_mut().asked(size);
        // SAFETY: the view and its toplevel live as long as the program.
        unsafe {
            (w.wpe_toplevel_scale_changed)(self.toplevel, size.scale);
            (w.wpe_toplevel_resize)(self.toplevel, size.w as c_int, size.h as c_int);
            // It draws once it has a size to draw at. Nothing happens when it does already.
            (w.wpe_view_map)(self.view);
        }
    }

    fn typing(&self, signal: &CStr) {
        if !TYPING.get().is_null() {
            // SAFETY: a signal of the class that takes nothing.
            unsafe { (wpe().g_signal_emit_by_name)(TYPING.get(), signal.as_ptr()) };
        }
    }
}

/// The part of a `size` picture that holds all of `changed`; none when that is nothing in it.
fn around(changed: &[Damage], size: (c_int, c_int)) -> Option<Damage> {
    let left = changed.iter().map(|c| c.x).min()?.max(0);
    let top = changed.iter().map(|c| c.y).min()?.max(0);
    let right = changed.iter().map(|c| c.x.saturating_add(c.w)).max()?.min(size.0);
    let bottom = changed.iter().map(|c| c.y.saturating_add(c.h)).max()?.min(size.1);
    (left < right && top < bottom).then(|| Damage { x: left, y: top, w: right - left, h: bottom - top })
}

/// Milliseconds of a clock that only goes forward, as WPE's events carry them.
fn now() -> u32 {
    // SAFETY: `at` is written before it is read.
    unsafe {
        let mut at: libc::timespec = std::mem::zeroed();
        libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut at);
        (at.tv_sec as u64 * 1000 + at.tv_nsec as u64 / 1_000_000) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_changed_is_kept_inside_the_picture() {
        let at = |x, y, w, h| Damage { x, y, w, h };
        let got = around(&[at(10, 20, 5, 5), at(90, 0, 50, 10)], (100, 50)).unwrap();
        assert_eq!((got.x, got.y, got.w, got.h), (10, 0, 90, 25));
        assert!(around(&[], (100, 50)).is_none());
        assert!(around(&[at(200, 0, 10, 10)], (100, 50)).is_none());
        assert!(around(&[at(0, 0, c_int::MAX, c_int::MAX), at(9, 9, c_int::MAX, 1)], (100, 50)).is_some());
    }
}
