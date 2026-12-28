//! `reach check` as a person runs it: the binary itself, in a home and a repository of its own, and what fails it.

use std::path::Path;
use std::process::{Command, Stdio};

use murdock_core::brand::{ENV_PREFIX, ID};
use murdock_core::env_var;

fn git(work: &Path, home: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(work)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Whether `reach …` went well, and all it said.
fn reach(work: &Path, home: &Path, args: &[&str]) -> (bool, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_murdock"));
    for (name, _) in std::env::vars_os() {
        let name = name.to_string_lossy().into_owned();
        if name.starts_with(ENV_PREFIX) || name.starts_with("XDG_") {
            cmd.env_remove(name);
        }
    }
    let out = cmd
        .arg("reach")
        .args(args)
        .current_dir(work)
        .env("HOME", home)
        .env("XDG_RUNTIME_DIR", home.join("run"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(env_var!("INSTANCE"), "")
        .env(env_var!("SECRETS"), "file")
        .env(env_var!("FORGE"), "fake")
        .env(env_var!("REPORTS_URL"), "http://127.0.0.1:1")
        .env(env_var!("REPORTS_KEY"), "k")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = |of: &[u8]| String::from_utf8_lossy(of).into_owned();
    (out.status.success(), said(&out.stdout) + &said(&out.stderr))
}

const QUERY: &str = "(call_expression\n  function: (member_expression object: (identifier) @_s (#eq? @_s \"socket\"))\n  \
     arguments: (arguments . (string) @path)) @door.listener\n";

#[test]
fn a_pack_is_accepted_when_nothing_is_missing_or_lost_or_when_the_team_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let (home, work) = (tmp.path().join("home"), tmp.path().join("work"));
    let pack = work.join(format!(".{ID}/frameworks/own"));
    for dir in [&home.join("run"), &pack] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(pack.join("framework.toml"), "format = 1\nname = \"own\"\nversion = \"1.0.0\"\n").unwrap();
    std::fs::write(pack.join("javascript.scm"), QUERY).unwrap();
    let page = "function size() {\n  return 1;\n}\nsocket.on(\"getSize\", () => size());\nbus.on(\"other\", () => size());\n";
    std::fs::write(work.join("db.js"), page).unwrap();
    git(&work, &home, &["init", "-q", "-b", "main"]);
    git(&work, &home, &["add", "-A"]);
    git(&work, &home, &["commit", "-qm", "before"]);
    std::fs::write(work.join("db.js"), page.replace("return 1", "return 2")).unwrap();
    git(&work, &home, &["commit", "-qam", "Another size"]);
    let run = |args: &[&str]| reach(&work, &home, args);
    let (own, saved) = (work.join(format!(".git/{ID}/reach")), "baseline written: ");

    // Without labels only what the packs see is checked.
    let (well, said) = run(&["check"]);
    assert!(well && said.contains("listener         1") && said.contains("no walk is checked"), "{said}");

    // A door the pack was never taught fails the first acceptance, though no baseline knows it.
    assert!(run(&["label", "HEAD", "1", "real"]).0);
    assert!(run(&["label", "HEAD", "--missed", "listener other", "db.js", "a second bus"]).0);
    for args in [&["check"][..], &["check", "--save"]] {
        let (well, said) = run(args);
        assert!(!well && said.contains("MISSING") && said.contains("listener other"), "{said}");
        assert!(!said.contains("REGRESSION") && !said.contains(saved), "{said}");
    }
    assert!(!own.join("baseline.json").exists());

    // Known, it is said and passes.
    assert!(!run(&["label", "HEAD", "--gap", "listener other", "db.js"]).0, "a gap says why");
    assert!(run(&["label", "HEAD", "--gap", "listener other", "db.js", "nobody", "uses", "it"]).0);
    let (well, said) = run(&["check", "--save"]);
    assert!(well && said.contains("KNOWN GAP") && said.contains("nobody uses it"), "{said}");
    assert!(said.contains(saved), "{said}");

    // One that does not read is not one that is not there, and saving writes it anew.
    std::fs::write(own.join("baseline.json"), "<<<<<<< HEAD\n{}").unwrap();
    let (well, said) = run(&["check"]);
    assert!(!well && said.contains("baseline.json") && !said.contains("no baseline yet"), "{said}");
    assert!(run(&["check", "--save"]).0 && run(&["check"]).0);

    // A name moved into a constant: lost from sight, and the labelled door with it, each said once.
    let hidden = page
        .replace("return 1", "return 2")
        .replace("socket.on(\"getSize\"", "const S = \"getSize\";\nsocket.on(S");
    std::fs::write(work.join("db.js"), hidden.replace("socket.on(S", "bus.on(S")).unwrap();
    let (well, said) = run(&["check"]);
    assert!(
        !well && said.contains("LOST") && said.contains("REGRESSION") && !said.contains("MISSING"),
        "{said}"
    );
    assert!(said.contains("reach label --gap 'listener getSize' db.js WHY"), "{said}");
    // Saving accepts no loss.
    let (well, said) = run(&["check", "--save"]);
    assert!(!well && said.contains("no baseline written"), "{said}");
    // The one line it gives does, and the gap is said from then on.
    assert!(run(&["label", "--gap", "listener getSize", "db.js", "read", "by", "hand"]).0);
    let (well, said) = run(&["check"]);
    assert!(well && said.contains("read by hand") && !said.contains("REGRESSION"), "{said}");
    // Also when the loss is older than what the check looks back at, and once the door is seen again.
    let (well, said) = run(&["check", "--since", "HEAD"]);
    assert!(well && said.contains("read by hand"), "{said}");
    git(&work, &home, &["commit", "-qam", "Hidden"]);
    let (well, said) = run(&["check", "--since", "HEAD"]);
    assert!(well && said.contains("read by hand") && !said.contains("seen now"), "{said}");
    git(&work, &home, &["reset", "-q", "--hard", "HEAD^"]);
    assert!(run(&["check"]).1.contains("seen now: drop it"));
    std::fs::write(work.join("db.js"), hidden.replace("socket.on(S", "bus.on(S")).unwrap();
    assert!(run(&["label", "--drop", "listener getSize", "db.js"]).0);
    assert!(!run(&["check"]).0);
}
