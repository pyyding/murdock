//! A test program reaches no host and no person's settings, however it is started. `just test` leaves both out of what
//! it gives one, but a program run by hand from `target/` had the shell's: its pushes went to a real host with the
//! person's own key. So each takes them off itself, before its first test: this is linked into every program that has
//! this crate in it, and `every_test_program_has_the_guard` finds one that has not.

use std::path::{Path, PathBuf};

/// Of the shell that started it. `core.sshCommand` in a made-up home gives way to `GIT_SSH_COMMAND`, and the home's own
/// settings to `GIT_CONFIG_GLOBAL`.
const OFF: [&str; 9] = [
    // no folder: it is taken away.
    "HOME",
    // no folder: as is this.
    "XDG_CONFIG_HOME",
    "GIT_CONFIG",
    "GIT_SSH",
    "SSH_AUTH_SOCK",
    "SSH_ASKPASS",
    "GIT_ASKPASS",
    "DISPLAY",
    "WAYLAND_DISPLAY",
];

/// Set by a guarded test. One it starts again as a program of its own keeps the home that it was given.
const GUARDED: &str = crate::env_var!("TEST_GUARDED");

fn goes(name: &str) -> bool {
    OFF.contains(&name) || name.starts_with("GIT_CONFIG_") || name.starts_with("GIT_SSH_")
}

/// Its `ssh` refuses, and its `gitconfig` is the machine's.
fn no_host() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/no-host")
}

/// Cargo ends a test program's name with 16 letters of a hash. The app has this too when it is built beside them, and
/// keeps what a test gives it. The tests in `*_live.rs` talk to a real host and are run by hand.
fn is_a_test(program: &Path) -> bool {
    let name = program.file_stem().unwrap_or_default().to_string_lossy();
    let hash = |h: &str| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit());
    name.rsplit_once('-').is_some_and(|(of, h)| hash(h) && !of.ends_with("_live"))
}

#[expect(clippy::disallowed_methods, reason = "read as it starts, before anything can replace the file")]
extern "C" fn before_main() {
    if std::env::var_os(GUARDED).is_some() || !std::env::current_exe().is_ok_and(|exe| is_a_test(&exe)) {
        return;
    }
    let names: Vec<_> = std::env::vars_os().map(|(name, _)| name).collect();
    let was = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths([no_host()].into_iter().chain(std::env::split_paths(&was)));
    // SAFETY: nothing has run yet, so no other thread reads them.
    unsafe {
        names.iter().filter(|n| goes(&n.to_string_lossy())).for_each(|n| std::env::remove_var(n));
        path.into_iter().for_each(|path| std::env::set_var("PATH", path));
        std::env::set_var("GIT_CONFIG_SYSTEM", no_host().join("gitconfig"));
        // No `https` and no `git://`: a test's origin is a folder, or an `ssh` of its own.
        std::env::set_var("GIT_ALLOW_PROTOCOL", "file:ssh");
        std::env::set_var(crate::env_var!("UNDER_TEST"), "1");
        std::env::set_var(GUARDED, "1");
    }
}

#[used]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
#[cfg_attr(not(target_os = "macos"), unsafe(link_section = ".init_array"))]
static BEFORE_MAIN: extern "C" fn() = before_main;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shells_own_settings_are_gone_and_ssh_reaches_nobody() {
        let left: Vec<String> = std::env::vars_os().map(|(n, _)| n.to_string_lossy().into_owned()).collect();
        let left: Vec<&String> = left.iter().filter(|n| goes(n) && *n != "GIT_CONFIG_SYSTEM").collect();
        assert!(left.is_empty(), "{left:?}");
        let to = tempfile::tempdir().unwrap();
        for (url, says) in [
            ("git@gitlab.com:acme/widgets.git", "a test tried to reach a host over ssh"),
            ("ssh://git@example.invalid/acme/widgets.git", "a test tried to reach a host over ssh"),
            ("https://example.invalid/acme/widgets.git", "not allowed"),
        ] {
            let asked = std::process::Command::new("git").args(["ls-remote", url]).current_dir(&to).output();
            let said = String::from_utf8_lossy(&asked.unwrap().stderr).into_owned();
            assert!(said.contains(says), "{url}: {said}");
        }
    }

    #[test]
    fn the_app_and_a_live_test_keep_what_they_are_given() {
        let of = |name: &str| is_a_test(&Path::new("/t/debug").join(name));
        assert!(of("oracle_cli_yes-34ac717558364482") && of("murdock-4070d4d8b4182199"));
        assert!(!of(crate::brand::CLI) && !of("gitlab_live-34ac717558364482") && !of("git-remote-https"));
    }

    /// A program that names no part of this crate is linked without it, and so without the guard.
    #[test]
    fn every_test_program_has_the_guard() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut without = Vec::new();
        for of in ["core", "desktop"] {
            for file in std::fs::read_dir(crates.join(of).join("tests")).unwrap().flatten() {
                let path = file.path();
                if path.extension().is_some_and(|e| e == "rs")
                    && !std::fs::read_to_string(&path).unwrap().contains(concat!("murdock", "_core"))
                {
                    without.push(path);
                }
            }
        }
        assert!(without.is_empty(), "add `use murdock_core as _;` to {without:?}");
    }
}
