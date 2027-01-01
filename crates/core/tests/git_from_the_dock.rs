//! An app opened from Finder or the Dock has the `PATH` of no terminal. Each test here is a program of its own that
//! has that one, with a made-up login shell that knows one folder more: what git starts is in there and nowhere else.

mod support;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use murdock_core::git::{Git, Rebase, Send};
use murdock_core::{login_path, work};
use support::{sh, write_program};

const OF_THE_DOCK: &str = "/usr/bin:/bin";
const WORLD: &str = "DOCK_WORLD";

/// Says its `PATH` once `may-answer` is there.
const SHELL: &str = r#"#!/bin/sh
world=$(dirname "$0")
while [ ! -e "$world/may-answer" ]; do sleep 0.02; done
PATH=$world/theirs:$PATH
eval "$4"
"#;

const GPG: &str = r#"#!/bin/sh
cat > /dev/null
echo '[GNUPG:] SIG_CREATED ' >&2
printf -- '-----BEGIN PGP SIGNATURE-----\nmade up\n-----END PGP SIGNATURE-----\n'
"#;

const HELPER: &str = "#!/bin/sh\n[ \"$1\" != get ] || printf 'username=astrid\\npassword=made-up\\n'\n";

struct World(PathBuf);

impl World {
    /// The world of the test called `name`, in a program started as the Dock starts one. `None` outside of it, once
    /// that has passed.
    fn of(name: &str) -> Option<World> {
        if let Some(at) = std::env::var_os(WORLD) {
            return Some(World(at.into()));
        }
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().canonicalize().unwrap();
        std::fs::create_dir(at.join("theirs")).unwrap();
        for (program, text) in [
            ("shell", SHELL),
            ("theirs/their-linter", "#!/bin/sh\necho \"$PATH\" > \"$DOCK_WORLD/linted\"\n"),
            ("theirs/their-gpg", GPG),
            ("theirs/git-credential-theirs", HELPER),
        ] {
            write_program(&at.join(program), text);
        }
        let config =
            "[user]\n\tname = Astrid\n\temail = astrid@example.invalid\n[init]\n\tdefaultBranch = main\n";
        std::fs::write(at.join(".gitconfig"), config).unwrap();
        let ran = Command::new(murdock_core::brand::program().unwrap())
            .args(["--exact", name, "--nocapture"])
            .env("PATH", OF_THE_DOCK)
            .env("HOME", &at)
            .env("SHELL", at.join("shell"))
            .env("GIT_ALLOW_PROTOCOL", "file:http")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env(WORLD, &at)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&[ran.stdout, ran.stderr].concat()).into_owned();
        assert!(ran.status.success() && said.contains("1 passed"), "{said}");
        None
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn shell_answers(&self) {
        std::fs::write(self.at("may-answer"), "").unwrap();
    }

    /// A clone with a commit on `topic`, and a hook that needs a program of theirs.
    fn clone(&self) -> Git {
        sh(&self.0, &["init", "-q", "--bare", "origin.git"]);
        sh(&self.0, &["clone", "-q", "origin.git", "work"]);
        let work = self.at("work");
        for (branch, file) in [("main", "one"), ("topic", "two")] {
            sh(&work, &["checkout", "-q", "-B", branch]);
            std::fs::write(work.join(file), file).unwrap();
            sh(&work, &["add", "."]);
            sh(&work, &["commit", "-q", "-m", file]);
        }
        sh(&work, &["push", "-q", "origin", "main"]);
        write_program(&work.join(".git/hooks/pre-push"), "#!/bin/sh\nexec their-linter\n");
        Git::open(&work).unwrap()
    }
}

fn push(git: &Git) {
    let commit = git.rev_parse("topic").unwrap();
    let refused = git.upload("origin", &[Send { branch: "topic", commit, over: None }]).unwrap();
    assert!(refused.is_empty(), "{refused:?}");
}

#[test]
fn a_push_finds_what_its_hook_needs() {
    let Some(world) = World::of("a_push_finds_what_its_hook_needs") else { return };
    world.shell_answers();
    login_path::ask_login_shell();
    push(&world.clone());
    assert!(world.at("linted").exists());
}

#[test]
fn a_restack_signs() {
    let Some(world) = World::of("a_restack_signs") else { return };
    let git = world.clone();
    for (key, value) in [("commit.gpgsign", "true"), ("gpg.program", "their-gpg")] {
        sh(git.root(), &["config", key, value]);
    }
    let was = git.rev_parse("main").unwrap();
    let plain = ["-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "more"];
    sh(git.root(), &["checkout", "-q", "main"]);
    sh(git.root(), &plain);
    world.shell_answers();
    login_path::ask_login_shell();
    assert_eq!(git.rebase_onto("main", &was, "topic").unwrap(), Rebase::Done);
    assert!(sh(git.root(), &["cat-file", "commit", "topic"]).contains("made up"), "it is not signed");
}

/// The files under `root` for who gives the password, and a 401 for everybody else.
fn host(root: PathBuf) -> String {
    let hears = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", hears.local_addr().unwrap());
    work::spawn("host", move || {
        for mut stream in hears.incoming().flatten() {
            let (mut head, mut part) = (Vec::new(), [0; 1024]);
            while !head.ends_with(b"\r\n\r\n") {
                match stream.read(&mut part) {
                    Ok(n) if n > 0 => head.extend_from_slice(&part[..n]),
                    _ => break,
                }
            }
            let head = String::from_utf8_lossy(&head).into_owned();
            let path = head.split(' ').nth(1).unwrap_or("/").split('?').next().unwrap();
            let knows = head.to_lowercase().contains("authorization: basic");
            let (status, body) = match std::fs::read(root.join(path.trim_start_matches('/'))) {
                _ if !knows => ("401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"made up\"", Vec::new()),
                Ok(body) => ("200 OK", body),
                Err(_) => ("404 Not Found", Vec::new()),
            };
            let head =
                format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(&[head.as_bytes(), &body].concat());
        }
    });
    url
}

#[test]
fn a_fetch_signs_in_with_their_helper() {
    let Some(world) = World::of("a_fetch_signs_in_with_their_helper") else { return };
    let git = world.clone();
    sh(git.root(), &["push", "-q", "--no-verify", "origin", "topic"]);
    sh(git.root(), &["update-ref", "-d", "refs/remotes/origin/topic"]);
    sh(&world.at("origin.git"), &["update-server-info"]);
    sh(git.root(), &["remote", "set-url", "origin", &format!("{}/origin.git", host(world.0.clone()))]);
    sh(git.root(), &["config", "credential.helper", "theirs"]);
    world.shell_answers();
    login_path::ask_login_shell();
    git.fetch_branch("origin", "topic").unwrap();
    assert_eq!(sh(git.root(), &["rev-parse", "origin/topic"]), git.rev_parse("topic").unwrap());
}

#[test]
fn reading_goes_on_while_the_shell_is_slow_and_a_push_waits_for_it() {
    let name = "reading_goes_on_while_the_shell_is_slow_and_a_push_waits_for_it";
    let Some(world) = World::of(name) else { return };
    let git = world.clone();
    login_path::ask_login_shell();
    assert_eq!(git.subjects("main", "topic").unwrap(), ["two"]);
    assert!(!login_path::is_sure(), "it was not asked of the shell");
    let pushes = git.clone();
    let pushes = work::spawn("pushes", move || push(&pushes));
    std::thread::sleep(Duration::from_millis(300));
    assert!(!pushes.is_finished() && !world.at("linted").exists(), "it did not wait");
    world.shell_answers();
    pushes.join().unwrap();
    assert!(world.at("linted").exists());
}

#[test]
fn a_shell_that_never_answers_holds_up_one_write_and_no_other() {
    let Some(world) = World::of("a_shell_that_never_answers_holds_up_one_write_and_no_other") else { return };
    let git = world.clone();
    std::fs::remove_file(git.root().join(".git/hooks/pre-push")).unwrap();
    login_path::ask_login_shell();
    let began = Instant::now();
    push(&git);
    let first = began.elapsed();
    assert!(first < Duration::from_secs(20), "{first:?}");
    let began = Instant::now();
    git.put_remote_branch("origin", &git.rev_parse("topic").unwrap(), "again", None).unwrap();
    assert!(began.elapsed() < Duration::from_secs(4), "{:?}", began.elapsed());
}

/// The command line asks no shell: a hook finds what it finds of a git that the person starts in the same terminal.
#[test]
fn the_command_line_keeps_the_path_it_was_given() {
    let Some(world) = World::of("the_command_line_keeps_the_path_it_was_given") else { return };
    let git = world.clone();
    write_program(
        &git.root().join(".git/hooks/pre-push"),
        "#!/bin/sh\necho \"$PATH\" > \"$DOCK_WORLD/seen\"\n",
    );
    let seen = |of: &Path| std::fs::read_to_string(of).unwrap();
    push(&git);
    let ours = seen(&world.at("seen"));
    sh(git.root(), &["push", "-q", "origin", "topic:theirs"]);
    assert_eq!(ours, seen(&world.at("seen")));
}
