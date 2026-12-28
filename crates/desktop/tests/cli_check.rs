//! `check` takes a pull request number as every other target: the binary itself, in a home of its
//! own, on a fake host whose one pull request is a branch on a real origin.

use std::path::PathBuf;
use std::process::Output;

use murdock_core::brand::ID;
use murdock_core::env_var;

#[path = "support/home.rs"]
mod home;
use home::git;

/// The host's own address, so that the clone is read as the host's, over an `ssh` that goes to the
/// origin folder.
const URL: &str = "git@gitlab.com:acme/widgets.git";

struct World {
    tmp: tempfile::TempDir,
}

impl World {
    fn at(&self, path: &str) -> PathBuf {
        self.tmp.path().join(path)
    }

    /// `main`, and `feat` on it writing a line the analyser reports, both on origin; the host has
    /// `feat` open as #1, or merged into `main` with a merge commit.
    fn new(merged: bool) -> World {
        let w = World { tmp: tempfile::tempdir().unwrap() };
        let (home, work, origin) = (w.at("home"), w.at("work"), w.at("origin.git"));
        for dir in [&home.join(".config").join(ID), &work, &origin, &home.join("run")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let ssh = format!(
            "for said; do :; done\nasked=${{said%% *}}\nexec git \"${{asked#git-}}\" '{}'\n",
            origin.display()
        );
        std::fs::write(home.join("ssh"), ssh).unwrap();
        std::fs::write(
            home.join(".gitconfig"),
            format!(
                "[user]\nname = Me\nemail = me@example.com\n[core]\nsshCommand = sh {}\n[ssh]\nvariant = simple\n",
                home.join("ssh").display()
            ),
        )
        .unwrap();
        // The analyser: every line that says Redis, as `path:line:col: message`.
        let tool = home.join("mentions");
        std::fs::write(
            &tool,
            "for f; do grep -n Redis \"$f\" | sed \"s|^\\([0-9]*\\):|$f:\\1:1: |\"; done\nexit 0\n",
        )
        .unwrap();
        std::fs::write(
            home.join(".config").join(ID).join("config.toml"),
            format!(
                "[[repos]]\nprovider = \"gitlab\"\nworkspace = \"acme\"\nrepo = \"widgets\"\npath = \"{}\"\n\n\
                 [checks.mentions]\ncommand = \"sh {} {{files}}\"\n",
                work.display(),
                tool.display()
            ),
        )
        .unwrap();
        git(&origin, &home, &["init", "-q", "--bare", "-b", "main"]);
        git(&work, &home, &["init", "-q", "-b", "main"]);
        git(&work, &home, &["remote", "add", "origin", URL]);
        std::fs::write(work.join("cache.txt"), "a cache\n").unwrap();
        git(&work, &home, &["add", "-A"]);
        git(&work, &home, &["commit", "-q", "-m", "A cache"]);
        git(&work, &home, &["push", "-q", "-u", "origin", "main"]);
        git(&work, &home, &["checkout", "-q", "-b", "feat"]);
        std::fs::write(work.join("cache.txt"), "a cache\nin Redis\n").unwrap();
        git(&work, &home, &["commit", "-q", "-am", "Keep it in Redis"]);
        git(&work, &home, &["push", "-q", "-u", "origin", "feat"]);
        let head = git(&work, &home, &["rev-parse", "feat"]);
        let landed = match merged {
            true => {
                git(&work, &home, &["checkout", "-q", "main"]);
                git(&work, &home, &["merge", "-q", "--no-ff", "-m", "Merge feat", "feat"]);
                git(&work, &home, &["push", "-q", "origin", "main"]);
                format!(", \"merged_as\": \"{}\"", git(&work, &home, &["rev-parse", "main"]))
            }
            false => String::new(),
        };
        let host = format!(
            "{{\"alone\": true, \"prs\": [{{\"branch\": \"feat\", \"title\": \"Keep it in Redis\", \"into\": \"main\", \
             \"at\": \"2026-12-01T10:00:00+00:00\", \"head\": \"{head}\"{landed}}}]}}"
        );
        std::fs::write(w.at("host.json"), host).unwrap();
        w
    }

    fn run(&self, args: &[&str]) -> Output {
        home::program(&self.at("work"), &self.at("home"))
            .args(args)
            .env(env_var!("FORGE"), "fake")
            .env(env_var!("FAKE_SEED"), self.at("host.json"))
            .env(env_var!("FAKE_ORIGIN"), self.at("origin.git"))
            .output()
            .unwrap()
    }
}

/// What a check said, past its timings and the scope line, which name the target as it was given.
fn findings(out: &Output) -> Vec<String> {
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "stdout: {text}\nstderr: {}", String::from_utf8_lossy(&out.stderr));
    text.lines().skip(1).map(|l| l.split("  ·  ").take(2).collect::<Vec<_>>().join("  ·  ")).collect()
}

#[test]
fn a_pull_request_is_checked_as_its_branch_is() {
    let w = World::new(false);
    let by_branch = findings(&w.run(&["check", "main..feat"]));
    assert!(by_branch.iter().any(|l| l.contains("1 introduced")), "{by_branch:?}");
    assert_eq!(findings(&w.run(&["check", "1"])), by_branch);
}

#[test]
fn an_analyser_that_is_not_configured_is_no_clean_check() {
    let w = World::new(false);
    for json in [&[][..], &["--json"]] {
        let out = w.run(&[&["check", "main..feat", "--only", "mentoins"], json].concat());
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.code() == Some(2) && out.stdout.is_empty() && err.contains("mentions"), "{out:?}");
    }
}

/// A merged one is checked as what it landed as, the merge against its first parent: its branch
/// is in `main` by then, so the branch against `main` has nothing left.
#[test]
fn a_merged_pull_request_is_checked_as_what_it_landed_as() {
    let w = World::new(true);
    let landed = findings(&w.run(&["check", "main^1..main"]));
    assert!(landed.iter().any(|l| l.contains("1 introduced")), "{landed:?}");
    assert_eq!(findings(&w.run(&["check", "1"])), landed);
}
