//! macOS asks for the login password once per keychain item a new build reads. Every token is
//! in one item, and each process reads it at most once: the real program, as a command and as
//! `serve`, against a made-up keychain that writes down what it is asked.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Duration;

use murdock_core::env_var;
use murdock_core::secrets::{ITEM, made_up};

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let home = Home { dir: tempfile::tempdir().unwrap() };
        let config = home.config();
        std::fs::create_dir_all(config.join("machine")).unwrap();
        std::fs::write(
            config.join("config.toml"),
            "[[connections]]\nname = 'work'\nprovider = 'github'\n\
             tracker = { provider = 'jira', site = 's' }\n\
             [[connections]]\nname = 'home'\nprovider = 'gitlab'\n",
        )
        .unwrap();
        std::fs::write(
            config.join("machine/remotes.json"),
            r#"[{"id":"m1","name":"studio","url":"http://127.0.0.1:1","scope":"read"}]"#,
        )
        .unwrap();
        let tokens =
            r#"{"connection/home":"h","connection/work":"w","connection/work/tracker":"j","remote/m1":"r"}"#;
        made_up::write(&home.keychain(), tokens).unwrap();
        home
    }

    fn config(&self) -> std::path::PathBuf {
        self.dir.path().join(".config").join(murdock_core::brand::ID)
    }

    fn keychain(&self) -> std::path::PathBuf {
        self.config().join("made-up-keychain")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_murdock"));
        for (name, _) in std::env::vars_os() {
            let name = name.to_string_lossy().into_owned();
            if name.starts_with(murdock_core::brand::ENV_PREFIX) || name.starts_with("XDG_") {
                cmd.env_remove(name);
            }
        }
        cmd.args(args)
            .current_dir(self.dir.path())
            .env("HOME", self.dir.path())
            .env("XDG_RUNTIME_DIR", self.dir.path().join("run"))
            .env(env_var!("INSTANCE"), "")
            .env(env_var!("SECRETS"), "fake")
            .env(env_var!("FORGE"), "fake")
            .env(env_var!("REPORTS_URL"), "http://127.0.0.1:1")
            .env(env_var!("REPORTS_KEY"), "k")
            .stdin(Stdio::null());
        cmd
    }

    /// Run a command to its end; its process id.
    fn run(&self, args: &[&str]) -> u32 {
        let child = self.command(args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let pid = child.id();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        pid
    }

    fn asked(&self, pid: u32, what: &str) -> usize {
        made_up::asked(&self.keychain()).iter().filter(|a| a.pid == pid && a.what == what).count()
    }
}

#[test]
fn every_token_is_one_item_and_each_process_reads_it_once() {
    let home = Home::new();
    let item = format!("{}--{ITEM}", murdock_core::brand::ID);
    assert_eq!(made_up::items(&home.keychain()), [item.as_str()], "four tokens, one item");

    // Commands that read every connection's token, one asking the host with each.
    for args in [&["secrets"][..], &["auth", "--json"]] {
        let pid = home.run(args);
        assert_eq!(home.asked(pid, "read"), 1, "{args:?}");
        assert_eq!(home.asked(pid, "write"), 0, "{args:?}");
    }
    // One that reads a paired machine's token, then forgets it: the save reads the item again
    // under the lock, as the same program, so nothing asks.
    let pid = home.run(&["remote", "forget", "studio"]);
    assert_eq!(home.asked(pid, "read"), 2);
    assert_eq!(home.asked(pid, "write"), 1);

    // The daemon reads no token as it starts: nothing it does before a request needs one.
    let mut serve =
        home.command(&["serve", "--port", "0"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let pid = serve.id();
    let mut first = String::new();
    BufReader::new(serve.stdout.take().unwrap()).read_line(&mut first).unwrap();
    assert!(first.contains("serving"), "{first}");
    // A moment more for a late read to show.
    std::thread::sleep(Duration::from_millis(500));
    let _ = serve.kill();
    let _ = serve.wait();
    assert_eq!(home.asked(pid, "read"), 0, "serve");
    assert_eq!(made_up::items(&home.keychain()), [item.as_str()]);

    // Deny: the command reads every connection's token twice over, and is refused once.
    made_up::deny(&home.keychain(), true);
    let pid = home.run(&["secrets"]);
    assert_eq!(home.asked(pid, "read"), 1, "a refusal is remembered");
}
