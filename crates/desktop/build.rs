//! Stamps the build with the commit it was made from, whether tracked files differed from it, and the
//! time: which of several worktree builds is running. `core/about.rs` puts them beside the version, which
//! is core's alone. A build outside a git checkout (a source tarball) has no commit.

use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn main() {
    let commit = git(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_default();
    let edited = !commit.is_empty()
        && git(&["--no-optional-locks", "status", "--porcelain", "--untracked-files=no"])
            .is_some_and(|s| !s.is_empty());
    println!("cargo:rustc-env=BUILD_COMMIT={commit}");
    println!("cargo:rustc-env=BUILD_EDITED={}", if edited { "1" } else { "" });
    // Costs no build of its own: cargo compiles the crate again after every run of this script, whatever it says.
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    println!("cargo:rustc-env=BUILD_AT={now}");

    // Again when HEAD moves (a commit, a checkout), which its log notes, and on any source edit, since
    // an edit is what makes a build dirty. Not on the index or packed-refs: `git status`, or a
    // branch deleted in another worktree, writes those, and this whole crate was built again for it.
    if let Some(dir) = git(&["rev-parse", "--git-dir"]) {
        // Without a log (`core.logAllRefUpdates=false`) only a checkout shows. Where git keeps refs in tables
        // there is no log and HEAD never moves: a commit writes their list.
        let moves = ["logs/HEAD", "reftable/tables.list", "HEAD"].map(|f| format!("{dir}/{f}"));
        if let Some(file) = moves.iter().find(|f| std::path::Path::new(f).exists()) {
            println!("cargo:rerun-if-changed={file}");
        }
    }
    println!("cargo:rerun-if-changed=../../crates");
}
