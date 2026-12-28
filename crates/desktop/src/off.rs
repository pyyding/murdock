//! The one door to gpui's background executor. A task handed to it runs on whatever thread it
//! picks: on a Mac a Grand Central Dispatch thread with 512 KiB of stack, which a walk ran out of
//! (`murdock_core::work`). `off` runs a closure through `work::task`, on a stack the app sizes;
//! clippy refuses the executor's own `spawn` everywhere else (`clippy.toml`).

use gpui::{BackgroundExecutor, Task};

pub trait Off {
    /// Run `f` off the main thread, on a thread of `murdock_core::work::WORK_STACK`.
    fn off<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static) -> Task<T>;
}

impl Off for BackgroundExecutor {
    #[allow(clippy::disallowed_methods)]
    fn off<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static) -> Task<T> {
        self.spawn(murdock_core::work::task(f))
    }
}
