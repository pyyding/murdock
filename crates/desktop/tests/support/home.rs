//! The program and git, started in a made-up home that knows nothing of whoever runs the test.

use std::path::Path;
use std::process::{Command, Stdio};

use murdock_core::brand::ENV_PREFIX;
use murdock_core::env_var;

pub fn git(dir: &Path, home: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

pub fn program(dir: &Path, home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_murdock"));
    for (name, _) in std::env::vars_os() {
        let name = name.to_string_lossy().into_owned();
        if name.starts_with(ENV_PREFIX) || name.starts_with("XDG_") {
            cmd.env_remove(name);
        }
    }
    cmd.current_dir(dir)
        .env("HOME", home)
        .env("XDG_RUNTIME_DIR", home.join("run"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(env_var!("INSTANCE"), "")
        .env(env_var!("SECRETS"), "file")
        .env(env_var!("REPORTS_URL"), "http://127.0.0.1:1")
        .env(env_var!("REPORTS_KEY"), "k")
        .stdin(Stdio::null());
    cmd
}
