//! A copy of the app that a test starts without a home of its own stops before it opens anything.

use std::process::{Command, Stdio};

use murdock_core as _;

#[test]
fn the_app_started_by_a_test_refuses_the_persons_home() {
    let run = |home: Option<&std::path::Path>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_murdock"));
        cmd.arg("version").stdin(Stdio::null());
        if let Some(home) = home {
            cmd.env("HOME", home);
        }
        cmd.output().unwrap()
    };
    let made = tempfile::tempdir().unwrap();
    let given = run(Some(made.path()));
    assert!(given.status.success(), "{}", String::from_utf8_lossy(&given.stderr));

    let refused = run(None);
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(!refused.status.success() && said.contains("without a home of its own"), "{said}");
}
