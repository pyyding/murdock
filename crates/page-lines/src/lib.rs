//! What the app and the program that draws an HTML artifact off screen (`crates/page-inline`) say to
//! each other: one JSON value a line each way, and one shared memory the frames go through.
//!
//! The app trusts nothing that comes back. A line has a longest length, a message that does not parse
//! is an end, and a frame is read only where `Frame::lies_in_memory` and `Turns` allow it. The memory
//! is sealed, so the program cannot make it smaller under the app's feet.
//!
//! `run_watched` is what both page programs, that one and `crates/page`, do outside it.
#![cfg(target_os = "linux")]

mod memory;
mod turns;
mod watch;
mod words;

pub use memory::{BYTES, Memory};
pub use turns::{Bad, Turns, fitting};
pub use watch::{OVER_MEMORY, OVER_PROCESSES, run_watched};
pub use words::{Asked, Frame, LONGEST, Page, Rect, Said, Size, line, next_line};

/// The longest side of a page, in pixels.
pub const SIDE: u32 = 8192;
/// The descriptor the program finds the shared memory at.
pub const MEMORY_FD: i32 = 3;
/// Draw the page on the graphics card. Without it, on the processor.
pub const CARD: &str = "--card";
/// The page may reach the network.
pub const REMOTE: &str = "--remote";
/// Whether a page could run, with none run: the window's program puts its walls up, says so and ends.
pub const TRY: &str = "--try";
/// What the window's program is told when the app's own window turns dark, or light.
pub const DARK: &str = "dark";
pub const LIGHT: &str = "light";
/// Why no page runs where bubblewrap is missing, as both programs say it.
pub const NO_SANDBOX: &str = "bubblewrap, which keeps a page cut off, is not installed";
/// How the network is reached where a proxy stands before it. A page gets these only with the network: an
/// address may hold a password.
pub const PROXY: [&str; 8] = [
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
];
