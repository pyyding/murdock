//! Reading back a frame the graphics card drew. WebKit hands over a buffer on the card; this reads the
//! part that changed into memory the processor can see, on the card's own time, and says when it is
//! there. Nothing waits for the card in between.

use std::ffi::{CStr, c_int, c_uint};
use std::os::fd::{FromRawFd as _, IntoRawFd as _, OwnedFd};
use std::path::Path;

use crate::wpe::{Damage, NONE, Ptr, Str, functions, library, said, wpe};

const PLATFORM_GBM: c_uint = 0x31D7;
const OPENGL: c_uint = 0x30A2;
const NATIVE_FENCE: c_uint = 0x3144;
const NATIVE_FENCE_FD: c_int = 0x3145;
const EGL_END: c_int = 0x3038;
const EGL_EXTENSIONS: c_int = 0x3055;
const GL_RENDERER: c_uint = 0x1F01;
const TEXTURE_2D: c_uint = 0x0DE1;
const FRAMEBUFFER: c_uint = 0x8D40;
const COLOR: c_uint = 0x8CE0;
const COMPLETE: c_uint = 0x8CD5;
const PIXELS_OUT: c_uint = 0x88EB;
const STREAM_READ: c_uint = 0x88E1;
const BGRA: c_uint = 0x80E1;
const BYTE: c_uint = 0x1401;
const MAP_READ: c_uint = 1;

functions! { Gl:
    eglBindAPI: fn(c_uint) -> c_uint;
    eglCreateContext: fn(Ptr, Ptr, Ptr, *const c_int) -> Ptr;
    eglCreateSyncKHR: fn(Ptr, c_uint, *const c_int) -> Ptr;
    eglDestroySyncKHR: fn(Ptr, Ptr) -> c_uint;
    eglDupNativeFenceFDANDROID: fn(Ptr, Ptr) -> c_int;
    eglMakeCurrent: fn(Ptr, Ptr, Ptr, Ptr) -> c_uint;
    eglQueryString: fn(Ptr, c_int) -> Str;
    eglWaitSyncKHR: fn(Ptr, Ptr, c_int) -> c_int;
    glBindBuffer: fn(c_uint, c_uint);
    glBindFramebuffer: fn(c_uint, c_uint);
    glBindTexture: fn(c_uint, c_uint);
    glBufferData: fn(c_uint, isize, Ptr, c_uint);
    glCheckFramebufferStatus: fn(c_uint) -> c_uint;
    glEGLImageTargetTexture2DOES: fn(c_uint, Ptr);
    glFlush: fn();
    glFramebufferTexture2D: fn(c_uint, c_uint, c_uint, c_uint, c_int);
    glGenBuffers: fn(c_int, *mut c_uint);
    glGenFramebuffers: fn(c_int, *mut c_uint);
    glGenTextures: fn(c_int, *mut c_uint);
    glGetError: fn() -> c_uint;
    glGetString: fn(c_uint) -> Str;
    glMapBufferRange: fn(c_uint, isize, isize, c_uint) -> *const u8;
    glReadPixels: fn(c_int, c_int, c_int, c_int, c_uint, c_uint, Ptr);
    glUnmapBuffer: fn(c_uint) -> u8;
}

/// The card's own EGL display: from its render node alone, which WebKit's stock display does not offer.
pub struct Display {
    gl: Gl,
    pub egl: Ptr,
}

type Finder = unsafe extern "C" fn(Str) -> Ptr;

impl Display {
    pub fn open(node: &Path) -> Result<Display, String> {
        let (gbm, egl) = (library(c"libgbm.so.1")?, library(c"libEGL.so.1")?);
        let file = std::fs::OpenOptions::new().read(true).write(true).open(node);
        let file = file.map_err(|e| format!("{}: {e}", node.display()))?;
        // SAFETY: the two libraries' functions as their headers spell them. The node stays open and the
        // device alive for as long as the program runs.
        unsafe {
            let find = libc::dlsym(egl, c"eglGetProcAddress".as_ptr());
            let device = libc::dlsym(gbm, c"gbm_create_device".as_ptr());
            if find.is_null() || device.is_null() {
                return Err("its EGL or GBM library is not one".into());
            }
            let find = std::mem::transmute::<Ptr, Finder>(find);
            let device = std::mem::transmute::<Ptr, unsafe extern "C" fn(c_int) -> Ptr>(device);
            let platform = find(c"eglGetPlatformDisplayEXT".as_ptr());
            if platform.is_null() {
                return Err("its EGL has no platforms".into());
            }
            let platform =
                std::mem::transmute::<Ptr, unsafe extern "C" fn(c_uint, Ptr, *const c_int) -> Ptr>(platform);
            let device = device(file.into_raw_fd());
            if device.is_null() {
                return Err("its driver gives no GBM device".into());
            }
            let display = platform(PLATFORM_GBM, device, std::ptr::null());
            if display.is_null() {
                return Err("its driver gives no display for a render node".into());
            }
            Ok(Display { gl: Gl::from(|name| find(name))?, egl: display })
        }
    }

    /// Everything a read needs, once WebKit started the display.
    pub fn reader(self) -> Result<Reader, String> {
        let Display { gl, egl } = self;
        // SAFETY: a display that is initialised; every name handed on is one GL just made.
        unsafe {
            let has = (gl.eglQueryString)(egl, EGL_EXTENSIONS);
            let has = if has.is_null() { "".into() } else { CStr::from_ptr(has).to_string_lossy() };
            for needed in ["EGL_ANDROID_native_fence_sync", "EGL_KHR_wait_sync"] {
                if !has.split(' ').any(|h| h == needed) {
                    return Err(format!("its driver has no {needed}"));
                }
            }
            let context = if (gl.eglBindAPI)(OPENGL) == 0 {
                NONE
            } else {
                (gl.eglCreateContext)(egl, NONE, NONE, std::ptr::null())
            };
            if context.is_null() || (gl.eglMakeCurrent)(egl, NONE, NONE, context) == 0 {
                return Err("its driver gives no OpenGL".into());
            }
            let name = (gl.glGetString)(GL_RENDERER);
            let name = if name.is_null() { "".into() } else { CStr::from_ptr(name).to_string_lossy() };
            let name = name.into_owned();
            let (mut pixels, mut texture, mut frame) = (0, 0, 0);
            (gl.glGenBuffers)(1, &mut pixels);
            (gl.glGenTextures)(1, &mut texture);
            (gl.glGenFramebuffers)(1, &mut frame);
            Ok(Reader { gl, egl, context, name, pixels, texture, frame, room: 0 })
        }
    }
}

pub struct Reader {
    gl: Gl,
    egl: Ptr,
    context: Ptr,
    /// The card, as its driver calls it.
    pub name: String,
    pixels: c_uint,
    texture: c_uint,
    frame: c_uint,
    room: isize,
}

impl Reader {
    fn current(&self) -> Result<(), String> {
        // SAFETY: the context and the buffer this made.
        unsafe {
            if (self.gl.eglMakeCurrent)(self.egl, NONE, NONE, self.context) == 0 {
                return Err("its context was lost".into());
            }
            (self.gl.glBindBuffer)(PIXELS_OUT, self.pixels);
        }
        Ok(())
    }

    /// Ask the card for `part` of `buffer`, once WebKit's own drawing of it is done. What comes back can
    /// be read from when the pixels are there.
    ///
    /// # Safety
    /// `buffer` is a live `WPEBufferDMABuf` at least as big as `part`, and stays one until then.
    pub unsafe fn start(&mut self, buffer: Ptr, part: Damage) -> Result<OwnedFd, String> {
        self.current()?;
        let gl = &self.gl;
        // SAFETY: as above; EGL owns the descriptors it is given, and the one it gives is ours.
        unsafe {
            let fence = (wpe().wpe_buffer_get_rendering_fence)(buffer);
            if fence >= 0 {
                let copy = libc::fcntl(fence, libc::F_DUPFD_CLOEXEC, 0);
                let sync =
                    (gl.eglCreateSyncKHR)(self.egl, NATIVE_FENCE, [NATIVE_FENCE_FD, copy, EGL_END].as_ptr());
                if copy < 0 || sync.is_null() {
                    return Err("WebKit's fence cannot be waited for".into());
                }
                let waits = (gl.eglWaitSyncKHR)(self.egl, sync, 0);
                (gl.eglDestroySyncKHR)(self.egl, sync);
                if waits != 1 {
                    return Err("WebKit's fence cannot be waited for".into());
                }
            }
            let mut failure = std::ptr::null_mut();
            let image = (wpe().wpe_buffer_import_to_egl_image)(buffer, &mut failure);
            if image.is_null() {
                return Err(format!("WebKit's frame cannot be opened: {}", said(failure)));
            }
            (gl.glBindTexture)(TEXTURE_2D, self.texture);
            (gl.glEGLImageTargetTexture2DOES)(TEXTURE_2D, image);
            (gl.glBindFramebuffer)(FRAMEBUFFER, self.frame);
            (gl.glFramebufferTexture2D)(FRAMEBUFFER, COLOR, TEXTURE_2D, self.texture, 0);
            if (gl.glCheckFramebufferStatus)(FRAMEBUFFER) != COMPLETE {
                return Err("WebKit's frame cannot be read".into());
            }
            let size = part.w as isize * part.h as isize * 4;
            if size > self.room {
                (gl.glBufferData)(PIXELS_OUT, size, NONE, STREAM_READ);
                self.room = size;
            }
            (gl.glReadPixels)(part.x, part.y, part.w, part.h, BGRA, BYTE, NONE);
            if (gl.glGetError)() != 0 {
                return Err("WebKit's frame cannot be read".into());
            }
            let done = (gl.eglCreateSyncKHR)(self.egl, NATIVE_FENCE, std::ptr::null());
            if done.is_null() {
                return Err("its driver gives no fence".into());
            }
            (gl.glFlush)();
            let fd = (gl.eglDupNativeFenceFDANDROID)(self.egl, done);
            (gl.eglDestroySyncKHR)(self.egl, done);
            if fd < 0 { Err("its driver gives no fence".into()) } else { Ok(OwnedFd::from_raw_fd(fd)) }
        }
    }

    /// The pixels of a finished `start`, rows with nothing between them.
    pub fn pixels(&self, part: Damage, read: impl FnOnce(&[u8])) -> Result<(), String> {
        self.current()?;
        let size = part.w as usize * part.h as usize * 4;
        // SAFETY: the buffer holds what `start` made room for, `size` at least, and the slice ends
        // before it is unmapped.
        unsafe {
            let at = (self.gl.glMapBufferRange)(PIXELS_OUT, 0, size as isize, MAP_READ);
            if at.is_null() {
                return Err("its pixels cannot be reached".into());
            }
            read(std::slice::from_raw_parts(at, size));
            if (self.gl.glUnmapBuffer)(PIXELS_OUT) == 0 {
                return Err("its pixels were lost".into());
            }
        }
        Ok(())
    }
}
