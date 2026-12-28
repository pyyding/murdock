//! Draws one HTML artifact off screen, for the app on Linux to show inside its own window
//! (`app/artifact_page/`). The engine is the system's WPE WebKit, opened when the program starts: with
//! none it says so (`Said::Missing`) and the app uses `crates/page`, a window of its own, instead.
//!
//! The app hands it memory for the frames at descriptor 3 and writes the page, then what the person
//! does, as lines on stdin (`murdock-page-lines`); it answers on stdout, and ends when stdin closes.
//!
//! It starts itself again inside a sandbox (`sandbox`), and the engine runs only there.

#[cfg(target_os = "linux")]
mod card;
#[cfg(target_os = "linux")]
mod engine;
#[cfg(target_os = "linux")]
mod sandbox;
#[cfg(target_os = "linux")]
mod wpe;

#[cfg(target_os = "linux")]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--check") {
        // It starts with nothing installed, which a release checks; an install reads the rest.
        match wpe::open() {
            Ok(()) => println!("ok, draws with {}", wpe::version()),
            Err(why) => println!("ok, without an engine: {why}"),
        }
        return;
    }
    if !sandbox::inside(&args) {
        sandbox::enter(&args);
    }
    if !args.iter().any(|a| a == murdock_page_lines::REMOTE) {
        sandbox::cut_off_or_end();
    }
    engine::run(sandbox::nodes_in(&args), args.iter().any(|a| a == sandbox::NO_IMPORT));
}

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("{{\"Refused\":\"a page runs inside the app here\"}}");
    std::process::exit(2)
}
