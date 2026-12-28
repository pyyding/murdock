//! A copy of the app a test starts, given the person's screen, never reaches it: a compositor of
//! theirs, played here by a socket that only listens, hears nothing, and the window does not open.
#![cfg(target_os = "linux")]

use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixListener;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn the_app_a_test_starts_keeps_off_the_persons_screen() {
    let uid = std::fs::metadata("/proc/self").unwrap().uid();
    let Ok(theirs) = tempfile::Builder::new().prefix("own-screen").tempdir_in(format!("/run/user/{uid}"))
    else {
        eprintln!("no runtime folder of the account's to play a compositor in");
        return;
    };
    let compositor = theirs.path().join("wayland-1");
    let listening = UnixListener::bind(&compositor).unwrap();
    listening.set_nonblocking(true).unwrap();
    let x = (4000..5000).find(|n| !std::path::Path::new(&format!("/tmp/.X{n}-lock")).exists()).unwrap();
    let home = tempfile::tempdir().unwrap();

    let mut app = Command::new(env!("CARGO_BIN_EXE_murdock"))
        .env("HOME", home.path())
        .env("XDG_RUNTIME_DIR", theirs.path())
        .env("WAYLAND_DISPLAY", "wayland-1")
        .env("WAYLAND_SOCKET", "9")
        .env("DISPLAY", format!(":{x}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while app.try_wait().unwrap().is_none() && start.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = app.kill();
    let out = app.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);

    assert!(listening.accept().is_err(), "the app reached the compositor: {said}");
    assert_eq!(out.status.code(), Some(1), "{said}");
    for taken in ["WAYLAND_DISPLAY=wayland-1", "WAYLAND_SOCKET=9", &format!("DISPLAY=:{x}")] {
        assert!(said.contains(taken), "{taken} was kept: {said}");
    }
}

#[test]
fn a_made_up_run_with_no_screen_says_so_and_hands_nothing_to_the_persons_session() {
    let home = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_murdock"))
            .args(args)
            .env("HOME", home.path())
            .env("XDG_RUNTIME_DIR", home.path())
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let window = run(&[]);
    let said = String::from_utf8_lossy(&window.stderr);
    assert!(window.status.code() == Some(1) && said.contains("Xvfb of its own"), "{said}");

    // systemd-run and gio would start it in the person's session, with their home and screen.
    let link = format!("{}settings", murdock_core::brand::LINK);
    let open = run(&["open", &link]);
    let said = String::from_utf8_lossy(&open.stderr);
    assert!(!open.status.success() && said.contains("no window of this made-up run"), "{said}");
}
