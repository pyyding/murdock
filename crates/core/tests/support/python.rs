//! The Python a test's own script is started with.

use std::path::PathBuf;
use std::process::{Command, Stdio};

/// The first on `PATH` that runs with nothing around it and a home that is not the person's. A version manager's
/// `python3` (mise's) runs only in the home it was set up in.
pub fn python() -> PathBuf {
    let home = tempfile::tempdir().unwrap();
    let runs = |python: &PathBuf| {
        let mut alone = Command::new(python);
        alone.env_clear().env("HOME", home.path()).current_dir(home.path()).args(["-c", ""]);
        alone.stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    };
    let path = std::env::var_os("PATH").unwrap();
    let found = std::env::split_paths(&path).map(|dir| dir.join("python3")).find(runs);
    found.expect("a python3 on PATH that runs in any home")
}
