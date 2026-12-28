//! How a test writes a program it then starts: here and nowhere else (`scripts/test_programs.py`).

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

/// Another process writes the file. One this process had open for writing would be open in whatever another
/// test's thread forks at that moment too, and nothing starts a file somebody writes ("Text file busy").
pub fn write_program(at: &Path, text: &str) {
    let mut child = Command::new("sh")
        .args(["-c", "cat >\"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(at)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
    assert!(child.wait().unwrap().success(), "{} was not written", at.display());
}
