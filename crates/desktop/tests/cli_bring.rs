//! `bring` between two made-up homes on this computer's own loopback, each with a made-up `tailscale`.
#![cfg(target_os = "linux")]

use std::io::{BufRead as _, BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

use murdock_core::env_var;

#[path = "support/home.rs"]
mod home;
#[path = "../../core/tests/support/program.rs"]
mod write;

use home::{git, program};

const TOKEN: &str = "made-up-token-one";

struct Computer {
    home: PathBuf,
    secrets: &'static str,
}

impl Computer {
    fn config(&self) -> PathBuf {
        self.home.join(".config").join(murdock_core::brand::ID).join("config.toml")
    }

    fn read(&self) -> String {
        std::fs::read_to_string(self.config()).unwrap_or_default()
    }

    fn run(&self, args: &[&str]) -> Command {
        let mut cmd = program(&self.home, &self.home);
        cmd.args(args)
            .env(env_var!("FORGE"), "fake")
            .env(env_var!("SECRETS"), self.secrets)
            .env(env_var!("TAILSCALE"), self.home.join("tailscale"))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }
}

struct World {
    dir: tempfile::TempDir,
    desk: Computer,
    mac: Computer,
}

/// `net` keeps two tests at once apart: each has an address of its own.
fn world(net: u8, mac: &str, mac_secrets: &'static str) -> World {
    let dir = tempfile::tempdir().unwrap();
    let make = |name: &str, config: &str, status: &str, caller: &str, secrets| {
        let home = dir.path().join(name);
        let c = Computer { home, secrets };
        std::fs::create_dir_all(c.config().parent().unwrap()).unwrap();
        std::fs::write(c.config(), config).unwrap();
        let whois =
            format!(r#"{{"Node":{{"User":1,"Name":"{caller}.tail0.ts.net."}},"UserProfile":{{"ID":1}}}}"#);
        let script =
            format!("#!/bin/sh\ncase $1 in status) echo '{status}' ;; whois) echo '{whois}' ;; esac\n");
        write::write_program(&c.home.join("tailscale"), &script);
        c
    };
    let node = |name: &str, at: &str| {
        format!(
            r#"{{"UserID":1,"DNSName":"{name}.tail0.ts.net.","OS":"linux","Online":true,"TailscaleIPs":["{at}"]}}"#
        )
    };
    let (desk_at, mac_at) = (format!("127.0.{net}.2"), format!("127.0.{net}.3"));
    let status = |me: String, peer: String| {
        format!(r#"{{"BackendState":"Running","Self":{me},"Peer":{{"k":{peer}}}}}"#)
    };
    let desk = make(
        "desk",
        "[[connections]]\nname = \"acme\"\nprovider = \"bitbucket\"\nemail = \"astrid@example.com\"\nroot = \"~/acme\"\n\
         [[repos]]\nprovider = \"bitbucket\"\nworkspace = \"acme\"\nrepo = \"widgets\"\npath = \"~/acme/widgets\"\n\
         [[repos]]\nprovider = \"bitbucket\"\nworkspace = \"acme\"\nrepo = \"gadgets\"\n[ui]\ntheme = \"paper\"\n",
        &status(node("desk", &desk_at), node("mac", &mac_at)),
        "mac",
        "file",
    );
    let tokens = desk.config().with_file_name("secrets.toml");
    std::fs::write(tokens, format!("\"connection/acme\" = \"{TOKEN}\"\n")).unwrap();
    let mac = make("mac", mac, &status(node("mac", &mac_at), node("desk", &desk_at)), "desk", mac_secrets);
    World { dir, desk, mac }
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// The new computer asks, and its number is read off its screen.
fn asks(w: &World, args: &[&str]) -> (Child, String, BufReader<std::process::ChildStdout>) {
    let mut child = w.mac.run(args).spawn().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    let number = line.split(|c: char| !c.is_ascii_digit()).find(|w| w.len() == 4).map(str::to_string);
    (child, number.unwrap_or_else(|| panic!("no number in {line:?}")), out)
}

/// Asks, and desk sends to the one that shows the number.
fn brought(w: &World, args: &[&str]) -> (Option<i32>, String) {
    let (child, number, mut out) = asks(w, args);
    let sent = w.desk.run(&["bring", "send", &number]).output().unwrap();
    assert!(sent.status.success(), "{}", said(&sent));
    let mut text = String::new();
    out.read_to_string(&mut text).unwrap();
    let ended = child.wait_with_output().unwrap();
    (ended.status.code(), text + &said(&ended))
}

fn files(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        match entry.file_type().unwrap().is_dir() {
            true => files(&entry.path(), into),
            false => into.push(entry.path()),
        }
    }
}

#[test]
fn a_new_computer_gets_it_all_after_a_yes_and_the_token_is_in_the_store_alone() {
    let w = world(11, "", "fake");
    let clone = w.mac.home.join("src/widgets");
    std::fs::create_dir_all(&clone).unwrap();
    git(&clone, &w.mac.home, &["init", "-q"]);
    git(&clone, &w.mac.home, &["remote", "add", "origin", "git@bitbucket.org:acme/widgets.git"]);

    let (code, text) = brought(&w, &["bring", "desk"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("Everything is here from desk") && text.contains("One clone was found"), "{text}");
    let config = w.mac.read();
    assert!(config.contains("src/widgets") && config.contains("theme = \"paper\""), "{config}");
    assert!(!config.contains("~/acme"), "{config}");
    assert!(!text.contains(TOKEN));

    let mut all = Vec::new();
    files(w.dir.path(), &mut all);
    let holds = |p: &&PathBuf| std::fs::read(p).unwrap().windows(TOKEN.len()).any(|b| b == TOKEN.as_bytes());
    let held: Vec<_> = all.iter().filter(holds).map(|p| p.strip_prefix(w.dir.path()).unwrap()).collect();
    assert_eq!(held.len(), 2, "{held:?}");
    assert!(held.iter().any(|p| p.starts_with("desk") && p.ends_with("secrets.toml")), "{held:?}");
    assert!(held.iter().any(|p| p.to_string_lossy().contains("made-up-keychain")), "{held:?}");
}

#[test]
fn where_something_is_set_up_the_plan_waits_for_its_code() {
    let mine = "[[connections]]\nname = \"mine\"\nprovider = \"github\"\n[ui]\ntheme = \"github-dark\"\n";
    let w = world(12, mine, "fake");
    let (code, text) = brought(&w, &["bring", "desk"]);
    assert_eq!(code, Some(3), "{text}");
    assert!(text.contains("acme on Bitbucket") && text.contains("paper, which was github-dark"), "{text}");
    assert_eq!(w.mac.read(), mine);
    let yes = text.split_whitespace().find(|w| w.starts_with("--yes=")).unwrap();
    let edited = mine.replace("github-dark", "paper");
    std::fs::write(w.mac.config(), &edited).unwrap();
    let (code, text) = brought(&w, &["bring", "desk", yes]);
    assert_eq!(code, Some(3), "that code was of another plan: {text}");
    assert_eq!(w.mac.read(), edited);
    std::fs::write(w.mac.config(), mine).unwrap();
    let (code, text) = brought(&w, &["bring", "desk", yes]);
    assert_eq!(code, Some(0), "{text}");
    let came = text.split("Everything is here").nth(1).unwrap();
    assert!(came.contains("acme on Bitbucket, with its token") && !came.contains("mine"), "{came}");
    assert!(w.mac.read().contains("\"mine\"") && w.mac.read().contains("acme"), "{}", w.mac.read());
}

#[test]
fn a_command_that_came_is_shown_and_waits_for_its_code_where_nothing_is_set_up() {
    let w = world(16, "", "fake");
    let theirs = w.desk.read() + "[checks.lint]\ncommand = \"make lint {files}\"\n";
    std::fs::write(w.desk.config(), theirs).unwrap();
    let (code, text) = brought(&w, &["bring", "desk"]);
    assert_eq!(code, Some(3), "{text}");
    assert!(text.contains("lint: `make lint {files}`") && !text.contains("set up here already"), "{text}");
    assert_eq!(w.mac.read(), "");
    let yes = text.split_whitespace().find(|w| w.starts_with("--yes=")).unwrap();
    let theirs = w.desk.read().replace("make lint", "make other");
    std::fs::write(w.desk.config(), theirs).unwrap();
    let (code, text) = brought(&w, &["bring", "desk", yes]);
    assert_eq!((code, w.mac.read()), (Some(3), String::new()), "that code was of another command: {text}");
    let yes = text.split_whitespace().find(|w| w.starts_with("--yes=")).unwrap();
    let (code, text) = brought(&w, &["bring", "desk", yes]);
    assert_eq!(code, Some(0), "{text}");
    assert!(w.mac.read().contains("make other"), "{}", w.mac.read());
}

#[test]
fn where_there_is_no_store_the_tokens_wait_for_a_yes() {
    let w = world(13, "", "file");
    let (code, text) = brought(&w, &["bring", "desk"]);
    assert_eq!(code, Some(3), "{text}");
    assert!(text.contains("no secret store"), "{text}");
    assert_eq!(w.mac.read(), "");
    assert!(!w.mac.config().with_file_name("secrets.toml").exists());
}

#[test]
fn another_number_is_a_no() {
    let w = world(14, "", "fake");
    let (child, number, _out) = asks(&w, &["bring", "desk"]);
    let other = if number == "0000" { "0001" } else { "0000" };
    let sent = w.desk.run(&["bring", "send", other]).output().unwrap();
    assert!(!sent.status.success() && said(&sent).contains("nothing was sent"), "{}", said(&sent));
    let ended = child.wait_with_output().unwrap();
    assert!(!ended.status.success() && said(&ended).contains("desk said no"), "{}", said(&ended));
    assert_eq!(w.mac.read(), "");
}

#[test]
fn turned_off_or_with_nothing_to_send_nobody_can_ask() {
    let w = world(15, "", "fake");
    let run = |c: &Computer, args: &[&str]| said(&c.run(args).output().unwrap());
    assert!(run(&w.mac, &["bring", "send", "1234"]).contains("no account is set up"));
    assert!(run(&w.desk, &["bring", "off"]).contains("no computer can ask"));
    assert!(w.desk.read().contains("sends_setup = false"));
    assert!(run(&w.desk, &["bring", "send", "1234"]).contains("turned off"));
    run(&w.desk, &["bring", "on"]);
    assert!(!w.desk.read().contains("sends_setup"));
    assert!(run(&w.mac, &["bring"]).contains("is not open there"));
    assert!(
        run(&w.desk, &["bring", "send"]).contains("NUMBER"),
        "and no yes is guessed without a person there"
    );
}
