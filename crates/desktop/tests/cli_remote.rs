//! Another machine's answer on the command line: a machine that refuses or does not answer is a
//! failed command, so a script reading the exit code can tell.

use std::process::{Command, Stdio};

use murdock_core::env_var;

#[test]
fn a_machine_that_does_not_answer_fails_the_command() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config").join(murdock_core::brand::ID);
    std::fs::create_dir_all(config.join("machine")).unwrap();
    std::fs::write(
        config.join("machine/remotes.json"),
        r#"[{"id":"m1","name":"studio","url":"http://127.0.0.1:1","token":"t","scope":"read"}]"#,
    )
    .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_murdock"));
    for (name, _) in std::env::vars_os() {
        let name = name.to_string_lossy().into_owned();
        if name.starts_with(murdock_core::brand::ENV_PREFIX) || name.starts_with("XDG_") {
            cmd.env_remove(name);
        }
    }
    let out = cmd
        .args(["remote", "studio", "prs"])
        .current_dir(home.path())
        .env("HOME", home.path())
        .env("XDG_RUNTIME_DIR", home.path().join("run"))
        .env(env_var!("INSTANCE"), "")
        .env(env_var!("SECRETS"), "file")
        .env(env_var!("FORGE"), "fake")
        .env(env_var!("REPORTS_URL"), "http://127.0.0.1:1")
        .env(env_var!("REPORTS_KEY"), "k")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "stdout: {}\nstderr: {err}", String::from_utf8_lossy(&out.stdout));
    assert!(err.contains("studio — unavailable"), "{err}");
}
