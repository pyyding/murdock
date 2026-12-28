//! Memory the app has finished with goes back to the system. A diff, a highlight, an index or a
//! walk of a repository's front doors each take tens of megabytes for a moment on a thread of
//! the background pool, and both platforms' allocators keep what a thread freed for that thread:
//! glibc a pool per thread, up to eight per core; macOS a magazine per core.

pub fn give_back() {
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        // SAFETY: glibc's own call, safe from any thread at any time.
        unsafe { malloc_trim(0) };
    }
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        // SAFETY: a null zone is every zone, and a goal of 0 is all that can be given.
        unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
    }
}

pub fn soon() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static DUE: AtomicBool = AtomicBool::new(false);
    if DUE.swap(true, Ordering::SeqCst) {
        return;
    }
    let started = murdock_core::work::try_spawn("give back", || {
        std::thread::sleep(std::time::Duration::from_secs(2));
        DUE.store(false, Ordering::SeqCst);
        give_back();
    });
    if started.is_err() {
        DUE.store(false, Ordering::SeqCst);
    }
}

/// In the window and in the daemon alike.
pub fn sweep_while_open() {
    #[cfg(target_os = "linux")]
    small_pages();
    let started = murdock_core::work::try_spawn("let go of memory", || {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(30));
            murdock_core::intel::Lang::sweep(std::time::Duration::from_secs(90));
            give_back();
        }
    });
    if let Err(e) = started {
        tracing::warn!(target: "murdock::ui", "not letting go of memory: {e}");
    }
}

pub fn at_start() {
    #[cfg(target_os = "linux")]
    {
        const M_TRIM_THRESHOLD: i32 = -1;
        const M_MMAP_THRESHOLD: i32 = -3;
        const M_ARENA_MAX: i32 = -8;
        unsafe extern "C" {
            fn mallopt(param: i32, value: i32) -> i32;
        }
        // SAFETY: glibc's own settings, made before the threads that would use them exist.
        unsafe {
            mallopt(M_ARENA_MAX, 4);
            // Said, it stays. Left to itself it rises to the largest block ever let go, up to 32 MB, and from then
            // on a decoded screenshot is a hole in the heap once it goes. A film's frame of 1920 by 1080 is under
            // it: those come thirty a second and use the same room again.
            mallopt(M_MMAP_THRESHOLD, 8 << 20);
            // It was twice the other, and would now stay at 128 KB: a heap that shrinks and grows at every frame.
            mallopt(M_TRIM_THRESHOLD, 16 << 20);
        }
    }
}

/// Where huge pages are always on, the kernel makes one of any two megabytes with a page in use, an idle window's too, and
/// fills the holes in the heap with zeros. For what stays open alone: programs started from here have the setting as well,
/// and a compiler that `check` runs is a tenth slower with it.
#[cfg(target_os = "linux")]
fn small_pages() {
    // SAFETY: a setting of this process, with no pointer in it.
    unsafe { libc::prctl(libc::PR_SET_THP_DISABLE, 1, 0, 0, 0) };
}

pub fn resident() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
        let pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
        Some(pages * 4096)
    }
    #[cfg(target_os = "macos")]
    {
        #[repr(C)]
        #[derive(Default)]
        struct BasicInfo {
            virtual_size: u64,
            resident_size: u64,
            resident_size_max: u64,
            user_time: [i32; 2],
            system_time: [i32; 2],
            policy: i32,
            suspend_count: i32,
        }
        const MACH_TASK_BASIC_INFO: u32 = 20;
        unsafe extern "C" {
            static mach_task_self_: u32;
            fn task_info(task: u32, flavor: u32, info: *mut BasicInfo, count: *mut u32) -> i32;
        }
        let mut info = BasicInfo::default();
        let mut count = (std::mem::size_of::<BasicInfo>() / 4) as u32;
        // SAFETY: the kernel writes at most `count` words into `info`, which is that size.
        let ok = unsafe { task_info(mach_task_self_, MACH_TASK_BASIC_INFO, &mut info, &mut count) } == 0;
        ok.then_some(info.resident_size)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    None
}

fn installed() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let info = std::fs::read_to_string("/proc/meminfo").ok()?;
        let kb: u64 = info
            .lines()
            .find_map(|l| l.strip_prefix("MemTotal:"))?
            .trim()
            .trim_end_matches("kB")
            .trim()
            .parse()
            .ok()?;
        Some(kb * 1024)
    }
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn sysctlbyname(
                name: *const i8,
                out: *mut u64,
                len: *mut usize,
                new: *const u8,
                newlen: usize,
            ) -> i32;
        }
        let (mut bytes, mut len) = (0u64, std::mem::size_of::<u64>());
        // SAFETY: `hw.memsize` is one 64-bit number, written into `bytes`.
        let ok =
            unsafe { sysctlbyname(c"hw.memsize".as_ptr(), &mut bytes, &mut len, std::ptr::null(), 0) } == 0;
        ok.then_some(bytes)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    None
}

const GB: u64 = 1 << 30;

pub fn limits(installed: u64) -> (u64, u64) {
    ((installed / 8).clamp(GB, 3 * GB), (installed / 4).clamp(2 * GB, 8 * GB))
}

fn stopped_note() -> Option<std::path::PathBuf> {
    Some(crate::logging::log_path()?.with_file_name("stopped-for-memory.txt"))
}

pub fn take_stopped() -> Option<String> {
    let path = stopped_note()?;
    let text = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    tracing::warn!(target: "murdock::ui", "the last run was stopped for memory");
    Some(text.trim().to_string())
}

pub fn watch() {
    let Some(installed) = installed() else { return };
    let (soft, hard) = match std::env::var(murdock_core::env_var!("MEMORY_LIMIT_MB"))
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    {
        Some(mb) => (mb << 19, mb << 20),
        None => limits(installed),
    };
    let started = murdock_core::work::try_spawn("memory watch", move || {
        let mut over = false;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let Some(now) = resident() else { continue };
            if now < soft {
                over = false;
                continue;
            }
            if !over {
                over = true;
                tracing::warn!(target: "murdock::ui", mb = now >> 20, soft_mb = soft >> 20, hard_mb = hard >> 20, "memory high: letting go");
            }
            murdock_core::intel::Lang::sweep(std::time::Duration::ZERO);
            give_back();
            let Some(now) = resident() else { continue };
            if now >= hard {
                let text = format!(
                    "{} stopped itself: it was holding {} MB of this machine's {} MB, past its limit of {} MB.",
                    murdock_core::brand::NAME,
                    now >> 20,
                    installed >> 20,
                    hard >> 20
                );
                tracing::error!(target: "murdock::ui", "{text}");
                if let Some(path) = stopped_note() {
                    let _ = std::fs::write(path, &text);
                }
                std::process::exit(70);
            }
        }
    });
    if let Err(e) = started {
        tracing::warn!(target: "murdock::ui", "no memory watch: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limits_scale_with_the_machine_within_bounds() {
        assert_eq!(limits(16 * GB), (2 * GB, 4 * GB));
        assert_eq!(limits(4 * GB), (GB, 2 * GB));
        assert_eq!(limits(128 * GB), (3 * GB, 8 * GB));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_kernel_fills_no_holes_in_the_heap() {
        small_pages();
        // SAFETY: a question about this process, with no pointer in it.
        assert_eq!(unsafe { libc::prctl(libc::PR_GET_THP_DISABLE, 0, 0, 0, 0) }, 1);
    }

    #[test]
    fn the_app_can_read_what_it_holds() {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        assert!(resident().is_some_and(|b| b > 0));
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        assert!(installed().is_some_and(|b| b > GB / 2));
    }
}
