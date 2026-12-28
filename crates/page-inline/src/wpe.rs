//! The part of WPE WebKit 2.54 this program calls, opened when it starts. No Rust binding exists for it,
//! and one that linked it would keep the program from starting where it is not installed. The names are
//! C's; objects are plain pointers.

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::sync::OnceLock;

pub type Ptr = *mut c_void;
pub type Str = *const c_char;
pub const NONE: Ptr = std::ptr::null_mut();

/// The first version whose off-screen display this program knows, and the library's name.
pub const NEEDS: (u32, u32) = (2, 54);
const LIBRARY: &CStr = c"libWPEWebKit-2.0.so.1";

pub const POINTER_DOWN: c_uint = 1;
pub const POINTER_UP: c_uint = 2;
pub const POINTER_MOVE: c_uint = 3;
pub const POINTER_LEAVE: c_uint = 5;
pub const KEY_DOWN: c_uint = 7;
pub const KEY_UP: c_uint = 8;
pub const FROM_MOUSE: c_uint = 0;
pub const FROM_KEYBOARD: c_uint = 2;
pub const FROM_TOUCHPAD: c_uint = 4;
pub const BUTTON1_HELD: c_uint = 1 << 8;
pub const ACTIVE: c_uint = 1 << 2;
pub const LOAD_COMMITTED: c_int = 2;
pub const DECIDE_NAVIGATION: c_int = 0;
pub const DECIDE_RESPONSE: c_int = 2;
pub const OVER_MEMORY: c_int = 1;
pub const DARK: &CStr = c"/wpe-platform/dark-mode";
/// A setting the program makes, over what the platform says.
pub const BY_THE_PROGRAM: c_uint = 1;
/// Something to read, an error, or the other end gone.
pub const SOURCE_ANY: c_uint = 1 | 8 | 16;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Damage {
    pub x: c_int,
    pub y: c_int,
    pub w: c_int,
    pub h: c_int,
}

#[repr(C)]
pub struct Failure {
    pub domain: u32,
    pub code: c_int,
    pub message: Str,
}

#[repr(C)]
#[derive(Default)]
pub struct About {
    kind: usize,
    name: usize,
    class: c_uint,
    instance: c_uint,
}

/// Where a class keeps its own functions: after GObject's, in the order of WPE's headers.
const FUNCTIONS: usize = 136;
pub const DISPLAY_CONNECT: usize = 0;
pub const DISPLAY_CREATE_VIEW: usize = 1;
pub const DISPLAY_EGL: usize = 2;
pub const DISPLAY_DRM: usize = 8;
pub const DISPLAY_EXPLICIT_SYNC: usize = 9;
pub const DISPLAY_INPUT_METHOD: usize = 10;
pub const DISPLAY_TOPLEVEL: usize = 11;
pub const VIEW_RENDER: usize = 1;
pub const VIEW_CURSOR_NAME: usize = 4;
pub const VIEW_CURSOR_BYTES: usize = 5;
pub const INPUT_PREEDIT: usize = 0;
pub const INPUT_FOCUS_IN: usize = 2;
pub const INPUT_FOCUS_OUT: usize = 3;
pub const INPUT_CARET: usize = 4;
/// How many functions each class has in 2.54, its spare places included: a build with another count has
/// another layout, and is not touched.
pub const DISPLAY_FUNCTIONS: usize = 13 + 32;
pub const VIEW_FUNCTIONS: usize = 9 + 32;
pub const INPUT_FUNCTIONS: usize = 7 + 8;

/// A table of C functions looked up by name when the program starts.
macro_rules! functions {
    ($table:ident: $($name:ident: fn($($arg:ty),* $(; $dots:tt)?) $(-> $ret:ty)?;)*) => {
        #[allow(non_snake_case)]
        pub struct $table { $(pub $name: unsafe extern "C" fn($($arg),* $(, $dots)?) $(-> $ret)?,)* }

        impl $table {
            /// Every function, or the first that is not there.
            ///
            /// # Safety
            /// What `find` returns for a name has the type the table gives it.
            pub unsafe fn from(find: impl Fn(Str) -> Ptr) -> Result<$table, String> {
                Ok($table { $($name: {
                    let at = find(concat!(stringify!($name), "\0").as_ptr().cast());
                    if at.is_null() {
                        return Err(format!("{} is not in it", stringify!($name)));
                    }
                    // SAFETY: the caller's promise.
                    unsafe { std::mem::transmute::<Ptr, unsafe extern "C" fn($($arg),* $(, $dots)?) $(-> $ret)?>(at) }
                },)* })
            }
        }
    };
}
pub(crate) use functions;

functions! { Wpe:
    g_bytes_get_data: fn(Ptr, *mut usize) -> *const u8;
    g_error_free: fn(*mut Failure);
    g_free: fn(Ptr);
    g_idle_add_full: fn(c_int, extern "C" fn(Ptr) -> c_int, Ptr, Ptr) -> c_uint;
    g_main_loop_new: fn(Ptr, c_int) -> Ptr;
    g_main_loop_run: fn(Ptr);
    g_memory_input_stream_new_from_data: fn(*const u8, isize, Ptr) -> Ptr;
    g_object_class_find_property: fn(Ptr, Str) -> Ptr;
    g_object_get: fn(Ptr, Str; ...);
    g_object_new: fn(usize, Str; ...) -> Ptr;
    g_object_ref: fn(Ptr) -> Ptr;
    g_object_set: fn(Ptr, Str; ...);
    g_object_unref: fn(Ptr);
    g_signal_connect_data: fn(Ptr, Str, Ptr, Ptr, Ptr, c_uint) -> u64;
    g_signal_emit_by_name: fn(Ptr, Str; ...);
    g_source_remove: fn(c_uint) -> c_int;
    g_strdup: fn(Str) -> *mut c_char;
    g_timeout_add: fn(c_uint, extern "C" fn(Ptr) -> c_int, Ptr) -> c_uint;
    g_type_check_instance_is_a: fn(Ptr, usize) -> c_int;
    g_type_query: fn(usize, *mut About);
    g_type_register_static: fn(usize, Str, *const Class, c_uint) -> usize;
    g_unix_fd_add_full: fn(c_int, c_int, c_uint, extern "C" fn(c_int, c_uint, Ptr) -> c_int, Ptr, Ptr) -> c_uint;

    soup_message_headers_append: fn(Ptr, Str, Str);
    soup_message_headers_new: fn(c_uint) -> Ptr;

    wpe_buffer_dma_buf_get_type: fn() -> usize;
    wpe_buffer_get_height: fn(Ptr) -> c_int;
    wpe_buffer_get_rendering_fence: fn(Ptr) -> c_int;
    wpe_buffer_get_width: fn(Ptr) -> c_int;
    wpe_buffer_import_to_egl_image: fn(Ptr, *mut *mut Failure) -> Ptr;
    wpe_buffer_shm_get_data: fn(Ptr) -> Ptr;
    wpe_buffer_shm_get_stride: fn(Ptr) -> c_uint;
    wpe_clipboard_content_new: fn() -> Ptr;
    wpe_clipboard_content_set_text: fn(Ptr, Str);
    wpe_clipboard_content_unref: fn(Ptr);
    wpe_clipboard_read_text: fn(Ptr, Str, *mut usize) -> *mut c_char;
    wpe_clipboard_set_content: fn(Ptr, Ptr);
    wpe_display_connect: fn(Ptr, *mut *mut Failure) -> c_int;
    wpe_display_get_clipboard: fn(Ptr) -> Ptr;
    wpe_display_get_egl_display: fn(Ptr, *mut *mut Failure) -> Ptr;
    wpe_display_get_type: fn() -> usize;
    wpe_display_get_settings: fn(Ptr) -> Ptr;
    wpe_drm_device_new: fn(Str, Str) -> Ptr;
    wpe_event_keyboard_new: fn(c_uint, Ptr, c_uint, u32, c_uint, c_uint, c_uint) -> Ptr;
    wpe_event_pointer_button_new: fn(c_uint, Ptr, c_uint, u32, c_uint, c_uint, f64, f64, c_uint) -> Ptr;
    wpe_event_pointer_move_new: fn(c_uint, Ptr, c_uint, u32, c_uint, f64, f64, f64, f64) -> Ptr;
    wpe_event_scroll_new: fn(Ptr, c_uint, u32, c_uint, f64, f64, c_int, c_int, f64, f64) -> Ptr;
    wpe_event_unref: fn(Ptr);
    wpe_input_method_context_get_type: fn() -> usize;
    wpe_settings_set_boolean: fn(Ptr, Str, c_int, c_uint, *mut *mut Failure) -> c_int;
    wpe_toplevel_headless_get_type: fn() -> usize;
    wpe_toplevel_resize: fn(Ptr, c_int, c_int) -> c_int;
    wpe_toplevel_scale_changed: fn(Ptr, f64);
    wpe_toplevel_state_changed: fn(Ptr, c_uint);
    wpe_view_buffer_released: fn(Ptr, Ptr);
    wpe_view_buffer_rendered: fn(Ptr, Ptr);
    wpe_view_event: fn(Ptr, Ptr);
    wpe_view_focus_in: fn(Ptr);
    wpe_view_focus_out: fn(Ptr);
    wpe_view_get_toplevel: fn(Ptr) -> Ptr;
    wpe_view_get_type: fn() -> usize;
    wpe_view_map: fn(Ptr);
    wpe_view_set_visible: fn(Ptr, c_int);

    webkit_download_cancel: fn(Ptr);
    webkit_get_major_version: fn() -> c_uint;
    webkit_get_minor_version: fn() -> c_uint;
    webkit_memory_pressure_settings_free: fn(Ptr);
    webkit_memory_pressure_settings_new: fn() -> Ptr;
    webkit_memory_pressure_settings_set_kill_threshold: fn(Ptr, f64);
    webkit_memory_pressure_settings_set_memory_limit: fn(Ptr, c_uint);
    webkit_memory_pressure_settings_set_poll_interval: fn(Ptr, f64);
    webkit_navigation_action_get_request: fn(Ptr) -> Ptr;
    webkit_navigation_policy_decision_get_navigation_action: fn(Ptr) -> Ptr;
    webkit_network_session_new_ephemeral: fn() -> Ptr;
    webkit_permission_request_deny: fn(Ptr);
    webkit_policy_decision_ignore: fn(Ptr);
    webkit_policy_decision_use: fn(Ptr);
    webkit_response_policy_decision_is_mime_type_supported: fn(Ptr) -> c_int;
    webkit_uri_request_get_uri: fn(Ptr) -> Str;
    webkit_uri_scheme_request_finish_with_response: fn(Ptr, Ptr);
    webkit_uri_scheme_response_new: fn(Ptr, i64) -> Ptr;
    webkit_uri_scheme_response_set_content_type: fn(Ptr, Str);
    webkit_uri_scheme_response_set_http_headers: fn(Ptr, Ptr);
    webkit_uri_scheme_response_set_status: fn(Ptr, c_uint, Str);
    webkit_web_context_get_type: fn() -> usize;
    webkit_web_context_register_uri_scheme: fn(Ptr, Str, extern "C" fn(Ptr, Ptr), Ptr, Ptr);
    webkit_web_view_get_settings: fn(Ptr) -> Ptr;
    webkit_web_view_get_type: fn() -> usize;
    webkit_web_view_get_wpe_view: fn(Ptr) -> Ptr;
    webkit_web_view_load_uri: fn(Ptr, Str);
}

static OPENED: OnceLock<Wpe> = OnceLock::new();

/// WPE WebKit, once `open` found it.
pub fn wpe() -> &'static Wpe {
    OPENED.get().expect("opened before anything uses it")
}

/// The library `name` and what it loads, or why not.
pub fn library(name: &CStr) -> Result<Ptr, String> {
    // SAFETY: a name that ends in NUL; the library stays loaded for the life of the process.
    unsafe {
        let library = libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL);
        if library.is_null() {
            let why = libc::dlerror();
            let why =
                if why.is_null() { "it does not load".into() } else { CStr::from_ptr(why).to_string_lossy() };
            return Err(why.into_owned());
        }
        Ok(library)
    }
}

/// The system's WPE WebKit by its version. Only once `open` has found one it knows.
pub fn version() -> String {
    // SAFETY: both take nothing and return a number.
    let (major, minor) = unsafe { ((wpe().webkit_get_major_version)(), (wpe().webkit_get_minor_version)()) };
    format!("WPE WebKit {major}.{minor}")
}

/// Why there is no WPE WebKit to draw with.
#[derive(Debug, PartialEq)]
pub enum No {
    Missing(String),
    /// Its version.
    Old(String),
    /// It is there, and does not load or is laid out another way.
    Unfit(String),
}

impl std::fmt::Display for No {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            No::Missing(why) | No::Unfit(why) => f.write_str(why),
            No::Old(version) => write!(f, "WPE WebKit {version} is too old"),
        }
    }
}

/// What the loader says when the library did not load. It names the file it could not find: another one
/// than WPE's is a part that WPE needs.
fn not_loaded(why: String) -> No {
    match why.starts_with(&*LIBRARY.to_string_lossy()) {
        true => No::Missing(why),
        false => No::Unfit(format!("WPE WebKit does not load: {why}")),
    }
}

/// Find the system's WPE WebKit and check that it is one this program knows.
pub fn open() -> Result<(), No> {
    let library = library(LIBRARY).map_err(not_loaded)?;
    // The version first: an older one lacks functions, and "too old" says more than which.
    let version = |name: &CStr| {
        // SAFETY: the three version functions take nothing and return a number.
        unsafe {
            let at = libc::dlsym(library, name.as_ptr());
            (!at.is_null()).then(|| std::mem::transmute::<Ptr, unsafe extern "C" fn() -> c_uint>(at)())
        }
    };
    let have = (
        version(c"webkit_get_major_version").unwrap_or_default(),
        version(c"webkit_get_minor_version").unwrap_or_default(),
    );
    if have < NEEDS {
        return Err(No::Old(format!("{}.{}", have.0, have.1)));
    }
    // SAFETY: `Wpe` spells each function as the headers of 2.54 do, and later ones keep them.
    let _ = OPENED.set(unsafe { Wpe::from(|name| libc::dlsym(library, name)).map_err(No::Unfit)? });
    // SAFETY: these take nothing and return the number of a class.
    let known = unsafe {
        [
            ((wpe().wpe_display_get_type)(), DISPLAY_FUNCTIONS),
            ((wpe().wpe_view_get_type)(), VIEW_FUNCTIONS),
            ((wpe().wpe_input_method_context_get_type)(), INPUT_FUNCTIONS),
        ]
    };
    if known.iter().any(|(kind, functions)| about(*kind).class as usize != FUNCTIONS + functions * 8) {
        return Err(No::Unfit(format!("WPE WebKit {}.{} is laid out another way", have.0, have.1)));
    }
    Ok(())
}

/// What GObject is told of a class (`GTypeInfo`).
#[repr(C)]
pub struct Class {
    size: u16,
    base_init: Ptr,
    base_finalize: Ptr,
    fill: extern "C" fn(Ptr, Ptr),
    finalize: Ptr,
    functions: Ptr,
    instance: u16,
    preallocated: u16,
    instance_init: Ptr,
    value_table: Ptr,
}

/// A class of `parent`, one `open` checked, with some of its functions replaced. Its objects hold
/// nothing of their own: one program draws one page, and what it knows is in `engine`.
pub fn subclass(parent: usize, name: &CStr, functions: &[(usize, Ptr)]) -> usize {
    extern "C" fn fill(class: Ptr, functions: Ptr) {
        // SAFETY: `functions` is the list leaked below, and `open` checked that the class has the room.
        unsafe {
            for (slot, function) in &*functions.cast::<Vec<(usize, Ptr)>>() {
                class.cast::<u8>().add(FUNCTIONS + slot * 8).cast::<Ptr>().write(*function);
            }
        }
    }
    let functions = Box::into_raw(Box::new(functions.to_vec()));
    let about = about(parent);
    let class = Class {
        size: about.class as u16,
        base_init: NONE,
        base_finalize: NONE,
        fill,
        finalize: NONE,
        functions: functions.cast(),
        instance: about.instance as u16,
        preallocated: 0,
        instance_init: NONE,
        value_table: NONE,
    };
    // SAFETY: GObject copies `class`, and the list it points to is never freed.
    unsafe { (wpe().g_type_register_static)(parent, name.as_ptr(), &class, 0) }
}

fn about(kind: usize) -> About {
    let mut about = About::default();
    // SAFETY: a query writes one `About`.
    unsafe { (wpe().g_type_query)(kind, &mut about) };
    about
}

/// `text` for C, up to its first NUL.
pub fn c(text: &str) -> CString {
    CString::new(text.split('\0').next().unwrap_or_default()).unwrap_or_default()
}

/// What a failure says, and free it.
///
/// # Safety
/// `failure` is null or a `GError` this takes over.
pub unsafe fn said(failure: *mut Failure) -> String {
    if failure.is_null() {
        return "no reason given".into();
    }
    // SAFETY: a live GError: its message is a NUL-terminated string.
    unsafe {
        let why = CStr::from_ptr((*failure).message).to_string_lossy().into_owned();
        (wpe().g_error_free)(failure);
        why
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_that_is_not_there_is_no_library_that_does_not_load() {
        let gone = library(c"libWPEWebKit-2.0.so.1-not-there").unwrap_err();
        assert!(matches!(not_loaded(gone.clone()), No::Missing(_)), "{gone}");
        let part = library(c"libpart-of-it.so.1").unwrap_err();
        assert!(matches!(not_loaded(part.clone()), No::Unfit(_)), "{part}");
        let cut = "/usr/lib/libWPEWebKit-2.0.so.1: file too short";
        assert!(matches!(not_loaded(cut.into()), No::Unfit(_)));
    }
}
