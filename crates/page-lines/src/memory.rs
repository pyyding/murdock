use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::ptr::NonNull;

use crate::{Frame, Rect, SIDE};

/// The most pixels one frame has: 8192 by 4320. The memory is this big, and only what is drawn is ever
/// backed by any.
pub const BYTES: usize = SIDE as usize * 4320 * 4;

/// One frame's pixels, in memory the app and the page program both map. The app makes it and seals its
/// size: a program that could cut it short would end the app at its next read.
pub struct Memory {
    at: NonNull<u8>,
    fd: OwnedFd,
}

// SAFETY: the mapping lives as long as the value, and who may write when is `Turns`' rule.
unsafe impl Send for Memory {}
// SAFETY: as above; `&self` only reads.
unsafe impl Sync for Memory {}

impl Memory {
    pub fn create() -> io::Result<Memory> {
        let flags = libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING;
        // SAFETY: a name that ends in NUL; the descriptor is checked and then owned.
        let fd = unsafe {
            let fd = libc::memfd_create(c"page-frame".as_ptr(), flags);
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            OwnedFd::from_raw_fd(fd)
        };
        let seals = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;
        // SAFETY: plain calls on a descriptor that is ours.
        unsafe {
            if libc::ftruncate(fd.as_raw_fd(), BYTES as libc::off_t) < 0
                || libc::fcntl(fd.as_raw_fd(), libc::F_ADD_SEALS, seals) < 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        Self::map(fd)
    }

    /// The program's side: the memory it was handed.
    pub fn open(fd: OwnedFd) -> io::Result<Memory> {
        // SAFETY: `stat` is written before it is read.
        let size = unsafe {
            let mut stat: libc::stat = std::mem::zeroed();
            if libc::fstat(fd.as_raw_fd(), &mut stat) < 0 {
                return Err(io::Error::last_os_error());
            }
            stat.st_size
        };
        if size != BYTES as libc::off_t {
            return Err(io::Error::other("the frame memory has another size"));
        }
        Self::map(fd)
    }

    fn map(fd: OwnedFd) -> io::Result<Memory> {
        // SAFETY: a new mapping of a descriptor at least this big; the kernel picks the place.
        let at = unsafe {
            let (both, shared) = (libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED);
            libc::mmap(std::ptr::null_mut(), BYTES, both, shared, fd.as_raw_fd(), 0)
        };
        if at == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        NonNull::new(at.cast()).map(|at| Memory { at, fd }).ok_or_else(|| io::Error::other("mapped nowhere"))
    }

    /// The changed pixels of `f`, from the first of them to the last, rows `f.stride()` apart; none of a
    /// frame that is not all in the memory.
    ///
    /// The program may write here at any time if it breaks its turn. Then these bytes change while they
    /// are copied, which shows a torn picture of its own page: nothing is decided from them, so copy them
    /// and read nothing into them.
    pub fn changed(&self, f: &Frame) -> Option<&[u8]> {
        if !f.lies_in_memory() {
            return None;
        }
        let (start, len) = f.span();
        if start.checked_add(len).is_none_or(|end| end > BYTES) {
            return None;
        }
        // SAFETY: the whole span is in the mapping by the test above, and the seals keep it at its size.
        Some(unsafe { std::slice::from_raw_parts(self.at.as_ptr().add(start), len) })
    }

    /// The program's side: put the `changed` part of a `w` by `h` picture in, its first pixel `pixels[0]`
    /// and its rows `stride` bytes apart. False when it does not fit or `pixels` is too short.
    pub fn put(&mut self, f: &Frame, pixels: &[u8], stride: usize) -> bool {
        let Rect { w, h, .. } = f.changed;
        let row = w as usize * 4;
        if !f.lies_in_memory() || stride < row || pixels.len() < (h as usize - 1) * stride + row {
            return false;
        }
        let (start, _) = f.span();
        for y in 0..h as usize {
            let (from, to) = (&pixels[y * stride..][..row], start + y * f.stride());
            if to + row > BYTES {
                return false;
            }
            // SAFETY: the row is in the mapping by the test above, and `from` is a row long.
            unsafe { std::ptr::copy_nonoverlapping(from.as_ptr(), self.at.as_ptr().add(to), row) };
        }
        true
    }
}

impl AsFd for Memory {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: the mapping `map` made, gone with the value.
        unsafe { libc::munmap(self.at.as_ptr().cast(), BYTES) };
    }
}
