//! `feedback --log` names no device and not the person: the one path from this machine's own files
//! to what would be sent. The rule itself is `core/tests/oracle_reports_scrub.rs`.

use murdock_core::brand::{ENV_PREFIX, ID};
use murdock_core::env_var;
use murdock_core::remote::grants::{Grants, Scope};
use std::process::{Command, Stdio};

#[test]
fn the_log_that_is_shown_names_no_device() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let config = home.join(".config").join(ID);
    let logs = match cfg!(target_os = "macos") {
        true => home.join("Library/Logs"),
        false => home.join(".local/share"),
    }
    .join(ID);
    std::fs::create_dir_all(config.join("machine")).unwrap();
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(config.join("config.toml"), "").unwrap();
    std::fs::write(home.join(".gitconfig"), "[user]\nname = Berzq Ozolzq\n").unwrap();
    let grants = Grants::at(&config.join("machine"));
    let code = grants.issue_code(Scope::Act, 600, 1).unwrap();
    grants.redeem(&code, "Annazq’s iPhone", 2).unwrap();
    std::fs::write(
        logs.join(format!("{ID}.log")),
        "INFO remote: GET by Annazq’s iPhone (a1b2c3d4) ms=41\nINFO ui: ANNAZQ and Ozolzq wait\n",
    )
    .unwrap();

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_murdock"));
    for (name, _) in std::env::vars_os() {
        let name = name.to_string_lossy().into_owned();
        if name.starts_with(ENV_PREFIX) || name.starts_with("XDG_") || name.starts_with("GIT_") {
            cmd.env_remove(name);
        }
    }
    let out = cmd
        .args(["feedback", "It jumps", "--log"])
        .current_dir(home)
        .env("HOME", home)
        .env(env_var!("INSTANCE"), "")
        .env(env_var!("SECRETS"), "file")
        // Nobody is there, and without a yes nothing is sent.
        .env(env_var!("REPORTS_URL"), "http://127.0.0.1:1")
        .env(env_var!("REPORTS_KEY"), "k")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("INFO remote: GET by <name> (a1b2c3d4) ms=41"), "{said}");
    assert!(said.contains("INFO ui: <name> and <name> wait"), "{said}");
    assert!(!said.to_lowercase().contains("zq"), "{said}");
}
