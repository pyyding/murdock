//! The person's screen is their app's alone, as their home is (`brand`). A made-up run, one under a
//! test, on the fake host or in a home made for it, shows on an Xvfb of its own or nowhere: whatever
//! starts it, and whatever it starts in turn, since what it takes away its children never see.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static TAKEN: OnceLock<Vec<String>> = OnceLock::new();

// no folder: where a compositor's socket name is looked up; nothing is read or written there.
const RUNTIME: &str = "XDG_RUNTIME_DIR";

/// The session's display variables this run was given and may not use, as `NAME=value`.
pub fn taken() -> &'static [String] {
    TAKEN.get().map(Vec::as_slice).unwrap_or_default()
}

/// Why a made-up run has no window, or nothing when it has somewhere to show one: with no display
/// at all, the window would wait for one for good.
pub fn refusal() -> Option<String> {
    let left =
        ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|v| std::env::var_os(v).is_some_and(|v| !v.is_empty()));
    let not_given = if taken().is_empty() { String::new() } else { format!(" ({})", taken().join(", ")) };
    (cfg!(target_os = "linux") && TAKEN.get().is_some() && !left).then(|| {
        format!(
            "this run is made up (a test, the fake host or a home of its own), so it shows only on an Xvfb \
             of its own and not on the person's screen{not_given}: start it with `just up`"
        )
    })
}

/// Takes the person's own display out of this process's environment. Only `brand::claim` calls it,
/// first thing in `main`, while the process has one thread.
pub(crate) fn keep_off_theirs() {
    let given = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let theirs = theirs(given, &account_runtime(), |n| {
        let net = std::fs::read_to_string("/proc/net/unix").unwrap_or_default();
        xvfb_holds(&listening(&net, n))
    });
    let taken = theirs.iter().map(|name| format!("{name}={}", given(name).unwrap_or_default())).collect();
    for name in theirs {
        // SAFETY: no other thread runs yet to read the environment (see above).
        unsafe { std::env::remove_var(name) };
    }
    let _ = TAKEN.set(taken);
}

/// The sockets that listen for X display `number`, from `/proc/net/unix`.
fn listening(net_unix: &str, number: &str) -> Vec<String> {
    let path = format!("/tmp/.X11-unix/X{number}");
    net_unix
        .lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let (state, inode, at) = (f.get(5)?, f.get(6)?, f.get(7)?);
            (*state == "01" && at.strip_prefix('@').unwrap_or(at) == path)
                .then(|| format!("socket:[{inode}]"))
        })
        .collect()
}

/// Whether an Xvfb holds one of these sockets. Its lock file says nothing: one exits and leaves it.
fn xvfb_holds(sockets: &[String]) -> bool {
    let Ok(procs) = std::fs::read_dir("/proc") else { return false };
    procs.flatten().any(|p| {
        let dir = p.path();
        std::fs::read_link(dir.join("exe")).is_ok_and(|exe| exe.file_name().is_some_and(|n| n == "Xvfb"))
            && std::fs::read_dir(dir.join("fd")).is_ok_and(|fds| {
                fds.flatten().any(|fd| {
                    std::fs::read_link(fd.path())
                        .is_ok_and(|to| sockets.iter().any(|s| to.as_os_str() == s.as_str()))
                })
            })
    })
}

#[cfg(target_os = "linux")]
fn account_runtime() -> PathBuf {
    // SAFETY: getuid cannot fail and touches no memory.
    PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() }))
}

#[cfg(not(target_os = "linux"))]
fn account_runtime() -> PathBuf {
    PathBuf::new()
}

/// Which display variables name the person's own screen. A compositor of theirs listens in their
/// runtime folder, and an X server that is not an Xvfb is their desktop's (or Xwayland's).
fn theirs(
    given: impl Fn(&str) -> Option<String>,
    account_runtime: &Path,
    xvfb_serves: impl Fn(&str) -> bool,
) -> Vec<&'static str> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    let mut theirs = Vec::new();
    if given("WAYLAND_SOCKET").is_some() {
        theirs.push("WAYLAND_SOCKET");
    }
    if let Some(name) = given("WAYLAND_DISPLAY") {
        let socket = match (Path::new(&name).is_absolute(), given(RUNTIME)) {
            (true, _) => Some(PathBuf::from(&name)),
            (false, Some(dir)) => Some(Path::new(&dir).join(&name)),
            (false, None) => None,
        };
        if socket.is_none_or(|s| in_folder(&s, account_runtime)) {
            theirs.push("WAYLAND_DISPLAY");
        }
    }
    if given("DISPLAY").is_some_and(|d| !x_number(&d).is_some_and(&xvfb_serves)) {
        theirs.push("DISPLAY");
    }
    theirs
}

fn in_folder(socket: &Path, folder: &Path) -> bool {
    let resolved = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let dir = socket.parent().map(resolved).unwrap_or_default();
    !folder.as_os_str().is_empty() && (socket.starts_with(folder) || dir.starts_with(resolved(folder)))
}

/// The display number of a local X display: `:N`, `:N.S` or `unix:N`.
fn x_number(display: &str) -> Option<&str> {
    let local = display.strip_prefix("unix").unwrap_or(display);
    let number = local.strip_prefix(':')?.split('.').next()?;
    (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())).then_some(number)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn theirs_in(vars: &[(&str, &str)], runtime: &Path) -> Vec<&'static str> {
        let vars: HashMap<String, String> =
            vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        theirs(|name| vars.get(name).cloned(), runtime, |n| n == "91")
    }

    #[test]
    fn a_made_up_run_keeps_nothing_of_the_persons_screen() {
        let dir = tempfile::tempdir().unwrap();
        let (runtime, mine) = (dir.path().join("run-user"), dir.path().join("mine"));
        std::fs::create_dir_all(&runtime).unwrap();
        std::fs::create_dir_all(&mine).unwrap();
        let (r, m) = (runtime.to_str().unwrap(), mine.to_str().unwrap());
        let at = |vars: &[(&str, &str)]| theirs_in(vars, &runtime);

        let desktop = [("WAYLAND_DISPLAY", "wayland-1"), (RUNTIME, r), ("DISPLAY", ":0")];
        assert_eq!(at(&desktop), ["WAYLAND_DISPLAY", "DISPLAY"]);
        assert_eq!(at(&[("WAYLAND_SOCKET", "3")]), ["WAYLAND_SOCKET"]);
        let named_whole = format!("{r}/wayland-1");
        assert_eq!(at(&[("WAYLAND_DISPLAY", &named_whole), (RUNTIME, m)]), ["WAYLAND_DISPLAY"]);
        assert_eq!(at(&[("WAYLAND_DISPLAY", "wayland-1")]), ["WAYLAND_DISPLAY"], "no runtime folder");
        for display in [":1", "localhost:91", ":x", ":", "unix:0.0"] {
            assert_eq!(at(&[("DISPLAY", display)]), ["DISPLAY"], "{display}");
        }

        assert!(at(&[("DISPLAY", ":91"), (RUNTIME, r)]).is_empty(), "its own Xvfb");
        assert!(at(&[("DISPLAY", "unix:91.0")]).is_empty());
        assert!(at(&[("WAYLAND_DISPLAY", "hangs-up"), (RUNTIME, m)]).is_empty(), "a socket of its own");
    }

    #[test]
    fn only_the_listening_socket_of_that_number_counts() {
        let net = "Num       RefCount Protocol Flags    Type St Inode Path
0000000000000000: 00000002 00000000 00010000 0001 01 534362234 /tmp/.X11-unix/X96
0000000000000000: 00000002 00000000 00010000 0001 01 534362233 @/tmp/.X11-unix/X96
0000000000000000: 00000003 00000000 00000000 0001 03 534362240 /tmp/.X11-unix/X96
0000000000000000: 00000002 00000000 00010000 0001 01 28972 /tmp/.X11-unix/X9
0000000000000000: 00000002 00000000 00010000 0001 01 28971 /tmp/.X11-unix/X96_
";
        assert_eq!(listening(net, "96"), ["socket:[534362234]", "socket:[534362233]"]);
        assert!(listening(net, "0").is_empty());
    }
}
