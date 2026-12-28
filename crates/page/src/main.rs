//! Runs one HTML artifact in a window of its own, for the app on Linux (`app/artifact_page/`). On
//! macOS a page runs inside the app, in the system's WKWebView, and this program refuses.
//!
//! The app writes the page as one line of JSON on stdin and keeps stdin open while the page runs;
//! when it closes, the program ends. On stdout it says `ready` once the page has loaded, `refused
//! WHY` when it cannot run or stops, and `closed` when its window is closed.
//!
//! The program starts itself again, and the first one ends the page when the app is gone or it takes too
//! much memory (`murdock_page_lines::run_watched`). Without `--remote` the second one is in a network
//! namespace of its own (bubblewrap), where there is no interface but a loopback that is down, and
//! refuses to run if it finds another. A page's policy cannot leak what never leaves.

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "linux")]
fn main() {
    linux::main()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("refused a page runs inside the app here");
    std::process::exit(2)
}
