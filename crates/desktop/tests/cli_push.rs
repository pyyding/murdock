//! What a push prints: with no code host connected (origin is a folder, so nothing opens) the branches
//! it would send, before the yes, and on a host whom it asked. The binary itself, in a home of its own.

use std::path::{Path, PathBuf};
use std::process::Output;

use murdock_core::brand::{CLI, ID};
use murdock_core::env_var;

#[path = "support/home.rs"]
mod home;
#[path = "../../core/tests/support/program.rs"]
mod program;

struct World {
    tmp: tempfile::TempDir,
}

impl World {
    fn at(&self, path: &str) -> PathBuf {
        self.tmp.path().join(path)
    }

    fn git(&self, dir: &Path, args: &[&str]) -> String {
        home::git(dir, &self.at("home"), args)
    }

    /// A home, and a clone with no commit yet of an origin in a folder.
    fn empty() -> World {
        let w = World { tmp: tempfile::tempdir().unwrap() };
        let (home, work, origin) = (w.at("home"), w.at("work"), w.at("origin.git"));
        for dir in [&home.join(".config").join(ID), &work, &origin, &home.join("run")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(home.join(".gitconfig"), "[user]\nname = Me\nemail = me@example.com\n").unwrap();
        w.git(&origin, &["init", "-q", "--bare", "-b", "main"]);
        w.git(&work, &["init", "-q", "-b", "main"]);
        w.git(&work, &["remote", "add", "origin", origin.to_str().unwrap()]);
        w
    }

    /// `main` on an origin in a folder, and `feat-b` stacked on `feat-a` on it, both local pull
    /// requests that origin has not seen.
    fn new() -> World {
        let w = World::empty();
        let work = w.at("work");
        w.git(&work, &["commit", "-q", "--allow-empty", "-m", "one"]);
        w.git(&work, &["push", "-q", "-u", "origin", "main"]);
        for (b, on) in [("feat-a", "main"), ("feat-b", "feat-a")] {
            w.git(&work, &["checkout", "-q", "-b", b]);
            w.git(&work, &["commit", "-q", "--allow-empty", "-m", b]);
            let out = w.run(&["track", on]);
            assert!(out.status.success(), "track: {}", String::from_utf8_lossy(&out.stderr));
        }
        w
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_with(args, &[])
    }

    fn run_with(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        home::program(&self.at("work"), &self.at("home"))
            .args(args)
            .envs(env.iter().copied())
            .output()
            .unwrap()
    }

    /// Everything goes up, by the code of its plan.
    fn push_all(&self) {
        let said = words(&self.run(&["push", "--all"]));
        let code = said.rsplit_once("--yes=").expect("a code").1[..8].to_string();
        assert!(self.run(&["push", "--all", &format!("--yes={code}")]).status.success());
    }

    /// The same typed by a person, who is there to be asked.
    fn at_a_terminal(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let bin = env!("CARGO_BIN_EXE_murdock");
        let program = home::program(&self.at("work"), &self.at("home"));
        let mut cmd = std::process::Command::new("script");
        for (name, value) in program.get_envs() {
            match value {
                Some(value) => cmd.env(name, value),
                None => cmd.env_remove(name),
            };
        }
        match cfg!(target_os = "linux") {
            true => cmd.args(["-qec", &format!("{bin} {}", args.join(" ")), "/dev/null"]),
            false => cmd.args(["-q", "/dev/null", bin]).args(args),
        };
        cmd.current_dir(self.at("work")).stdin(std::process::Stdio::null());
        cmd.envs(env.iter().copied()).output().unwrap()
    }

    fn on_origin(&self) -> String {
        self.git(&self.at("work"), &["ls-remote", "--heads", "origin"])
    }
}

fn words(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

#[test]
fn artifacts_kept_here_are_listed_with_no_host() {
    let w = World::new();
    std::fs::write(w.at("work/run.csv"), "a,b").unwrap();
    assert!(w.run(&["artifact", "add", "run.csv"]).status.success());
    let out = w.run(&["artifact"]);
    assert!(out.status.success() && words(&out).contains("run.csv"), "{out:?}");
}

#[test]
fn a_push_of_everything_with_no_host_says_what_goes_and_asks() {
    let w = World::new();
    let before = w.on_origin();
    let asked = w.run(&["push", "--all"]);
    let said = words(&asked);
    assert_eq!(asked.status.code(), Some(3), "{said}");
    assert!(said.contains("Push feat-a, feat-b to origin"), "{said}");
    assert!(said.contains("No pull request is opened"), "{said}");
    assert_eq!(w.on_origin(), before, "it pushed before the yes");

    let code = said.split("--yes=").nth(1).and_then(|r| r.split_whitespace().next()).expect("a code");
    let yes = w.run(&["push", "--all", &format!("--yes={code}")]);
    assert!(yes.status.success(), "{}", String::from_utf8_lossy(&yes.stderr));
    let now = w.on_origin();
    assert!(now.contains("refs/heads/feat-a") && now.contains("refs/heads/feat-b"), "{now}");
}

#[test]
fn a_branch_is_listed_with_how_it_stands() {
    let w = World::new();
    let said = |args: &[&str]| String::from_utf8_lossy(&w.run(args).stdout).into_owned();
    let lines = said(&["branches"]);
    assert!(lines.contains("feat-a → main  local · 1 commit  →"), "{lines}");
    let all: serde_json::Value = serde_json::from_str(&said(&["branches", "--json"])).unwrap();
    let states: Vec<_> = all.as_array().unwrap().iter().map(|b| (&b["branch"], &b["state"])).collect();
    assert!(states.iter().any(|(b, says)| *b == "feat-a" && *says == "local · 1 commit"), "{states:?}");
    let here: serde_json::Value = serde_json::from_str(&said(&["status", "--json"])).unwrap();
    assert_eq!(here["state"], "local · 1 commit", "{here}");
}

/// One stack that is behind is named and keeps back no other.
#[test]
fn a_push_of_everything_leaves_the_stack_that_is_behind() {
    let w = World::new();
    let (work, origin) = (w.at("work"), w.at("origin.git"));
    w.git(&work, &["checkout", "-q", "-b", "other", "main"]);
    w.git(&work, &["commit", "-q", "--allow-empty", "-m", "other"]);
    assert!(w.run(&["track", "main"]).status.success());
    w.push_all();
    w.git(&work, &["commit", "-q", "--allow-empty", "-m", "more"]);
    let at = ["-c", "user.name=Mate", "-c", "user.email=m@example.com"];
    let made = ["commit-tree", "feat-a^{tree}", "-p", "feat-a", "-m", "theirs"];
    let theirs = w.git(&origin, &[&at[..], &made].concat());
    w.git(&origin, &["update-ref", "refs/heads/feat-a", &theirs]);
    w.git(&work, &["fetch", "-q"]);

    let says = "origin/feat-a has 1 commit feat-a here does not: theirs. Pull feat-a first";
    let said = words(&w.run(&["push", "--all"]));
    assert!(said.contains("Push other to origin") && said.contains(says), "{said}");
    let code = said.split("--yes=").nth(1).and_then(|r| r.split_whitespace().next()).expect("a code");
    let out = w.run(&["push", "--all", &format!("--yes={code}")]);
    assert!(out.status.success() && words(&out).contains(says), "{}", words(&out));
    assert_eq!(w.git(&origin, &["rev-parse", "other"]), w.git(&work, &["rev-parse", "other"]));
    assert_eq!(w.git(&origin, &["rev-parse", "feat-a"]), theirs);
}

/// A bare `--yes` is refused (`oracle_cli_yes`), and a person who is there is asked. The code of the plan is a yes to it.
#[test]
fn a_push_that_puts_something_back_waits_for_the_code_of_its_plan() {
    for (typed, from) in [
        ("push", "feat-a"),
        ("push", "feat-b"),
        ("push --all", "main"),
        ("push --over feat-a", "main"),
        ("push --over feat-a --rewrite feat-a", "main"),
    ] {
        for deleted in [false, true] {
            if deleted && typed.contains("--over") {
                continue;
            }
            let w = World::new();
            let (work, origin) = (w.at("work"), w.at("origin.git"));
            w.push_all();
            let gone = w.git(&work, &["rev-parse", "feat-a"]);
            match deleted {
                true => w.git(&origin, &["update-ref", "-d", "refs/heads/feat-a"]),
                false => w.git(&origin, &["update-ref", "refs/heads/feat-a", "feat-a^"]),
            };
            w.git(&work, &["checkout", "-q", from]);
            let was = w.on_origin();
            let says = match deleted {
                true => "Puts feat-a back on origin, where somebody deleted it".to_string(),
                false => format!("Puts {} \"feat-a\" back on feat-a, which lost it on origin", &gone[..12]),
            };
            let run = |yes: &[&str]| w.run(&typed.split(' ').chain(yes.iter().copied()).collect::<Vec<_>>());
            let mut code = String::new();
            for yes in [&[][..], &["--yes"], &["--yes=00000000"]] {
                let out = run(yes);
                let said = words(&out);
                assert_eq!(w.on_origin(), was, "{typed} {yes:?}");
                if yes == ["--yes"] {
                    assert_eq!(out.status.code(), Some(2), "{typed} from {from}: {said}");
                    let out = w.at_a_terminal(&typed.split(' ').collect::<Vec<_>>(), &[]);
                    assert!(words(&out).contains(&says) && words(&out).contains("[y/N]"), "{}", words(&out));
                    assert_eq!(w.on_origin(), was, "{typed} at a terminal");
                    continue;
                }
                assert_eq!(out.status.code(), Some(3), "{typed} from {from} {yes:?}: {said}");
                assert!(said.contains(&says) && said.contains("nothing was changed"), "{typed}: {said}");
                assert_eq!(w.on_origin(), was, "{typed} {yes:?}");
                code = said.rsplit("--yes=").next().unwrap()[..8].to_string();
            }
            let shown = run(&["--dry-run"]);
            assert!(shown.status.success() && words(&shown).contains(&says), "{}", words(&shown));
            let out = run(&[&format!("--yes={code}")]);
            assert!(out.status.success(), "{typed} from {from}: {}", words(&out));
            assert_eq!(w.git(&origin, &["rev-parse", "feat-a"]), gone, "{typed}");
            let again = words(&run(&[]));
            assert!(!again.contains(&says), "nothing is put back by it any more: {again}");
        }
    }
}

/// Whom it asked is said after as well, and why nobody.
#[test]
fn a_push_says_whom_it_asked() {
    for (fails, says) in [
        ("", "  asked Teammate One to review it\n  Someone Gone was not asked to review it: "),
        (
            "default_reviewers:1=503 down",
            "  feat-a asks nobody to review it: the default reviewers could not be read: ",
        ),
    ] {
        let w = World::new();
        w.git(&w.at("work"), &["checkout", "-q", "feat-a"]);
        let picked = format!(
            "[[repos]]\nprovider = \"bitbucket\"\nworkspace = \"acme\"\nrepo = \"widgets\"\npath = {:?}\n",
            w.at("work")
        );
        std::fs::write(w.at("home/.config").join(ID).join("config.toml"), picked).unwrap();
        let host = [
            (env_var!("FORGE"), "fake"),
            (env_var!("FAKE_SEED"), "none"),
            (env_var!("FAKE_REVIEWERS"), "Teammate One,Someone Gone"),
            (env_var!("FAKE_FAIL"), fails),
        ];
        let plan = words(&w.run_with(&["push"], &host));
        let code = plan.rsplit_once("--yes=").expect("a code").1[..8].to_string();
        let out = w.run_with(&["push", &format!("--yes={code}")], &host);
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(said.contains(says), "{said}{}", String::from_utf8_lossy(&out.stderr));
    }
}

/// On a host that merges a stack as one, a plain push that asks nothing says the link before it makes it.
#[test]
fn a_push_that_showed_no_plan_says_what_it_links() {
    let w = World::stacked(false);
    let config = w.at("home/.config").join(ID).join("config.toml");
    let github = std::fs::read_to_string(&config).unwrap().replace("\"bitbucket\"", "\"github\"");
    std::fs::write(config, github).unwrap();
    w.commit("work", "c 2", "c 2");
    let (code, said) = w.hosted(&["push"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("- Link #1, #2 and #3 as one stack\n"), "{said}");
    assert!(said.contains("\nLinked #1, #2 and #3 as one stack\n"), "{said}");
    w.commit("work", "c 3", "c 3");
    let (_, said) = w.hosted(&["push"]);
    assert!(!said.contains("as one stack"), "it is one already: {said}");
}

/// Whose output nobody reads any more, from the first word on, as `| head` leaves one. What writes does all of it and
/// writes down that it did, whichever stream it is, and what only reads ends as other programs do.
#[test]
fn a_reader_that_leaves_cuts_nothing_off() {
    const PULL: &[&str] = &["pull"];
    for (out, err) in [(true, false), (false, true), (true, true)] {
        let w = World::stacked(false);
        w.commit("mate", "more", "more");
        w.git(&w.at("mate"), &["push", "-q"]);
        w.git(&w.at("work"), &["checkout", "-q", "b"]);
        let tips = || w.git(&w.at("work"), &["for-each-ref", "refs/heads"]);
        let was = tips();
        let run = |args: &[&str]| {
            let gone = |it: bool| match it {
                true => std::process::Stdio::from(std::io::pipe().unwrap().1),
                false => std::process::Stdio::piped(),
            };
            let mut program = home::program(&w.at("work"), &w.at("home"));
            let envs = w.host_env();
            let host = envs.iter().map(|(name, value)| (*name, value.as_str()));
            program.args(args).envs(host).stdout(gone(out)).stderr(gone(err)).output().unwrap()
        };
        let branches = run(&["branches"]);
        assert_eq!(branches.status.code(), Some(if out { 141 } else { 0 }), "{}", words(&branches));
        let pulled = run(PULL);
        let said = words(&pulled);
        assert_eq!(pulled.status.code(), Some(0), "{out} {err}: {said}");
        assert!(!said.contains("panic") && !words(&branches).contains("panic"), "{said}");
        let has = |b: &str| w.git(&w.at("work"), &["log", "--format=%s", b]).contains("more");
        assert!(has("b") && !has("c"), "{out} {err}: {}", tips());
        let (_, next) = w.hosted(&["branches"]);
        assert!(!next.contains("cut off"), "{out} {err}: {next}");
        let (_, which) = w.hosted(&["undo"]);
        let id = which.split_once("undo ").and_then(|(_, id)| id.split(' ').next()).expect("the pull's");
        let (code, undone) = w.hosted(&["undo", id, "--yes"]);
        assert!(code == Some(0) && tips() == was, "{out} {err}: {undone}");
        let logs = std::process::Command::new("grep").args(["-rl", "panic", "--"]).arg(w.at("home")).output();
        assert_eq!(words(&logs.unwrap()), "", "{out} {err}");
    }
}

impl World {
    /// `a` ← `b` ← `c`, all on origin and on the fake host, and a teammate's clone. `b` has two commits.
    fn stacked(merged: bool) -> World {
        let w = World::empty();
        let (work, origin) = (w.at("work"), w.at("origin.git"));
        let picked = format!(
            "[[repos]]\nprovider = \"bitbucket\"\nworkspace = \"acme\"\nrepo = \"widgets\"\npath = {work:?}\n\
             stack_merge = {{ on = true, commits = \"one\" }}\n"
        );
        std::fs::write(w.at("home/.config").join(ID).join("config.toml"), picked).unwrap();
        w.commit("work", "main", "main 1");
        w.git(&work, &["push", "-q", "-u", "origin", "main"]);
        for (b, on, says) in
            [("a", "main", &["a 1"][..]), ("b", "a", &["b 1", "b 2"][..]), ("c", "b", &["c 1"][..])]
        {
            w.git(&work, &["checkout", "-q", "-b", b]);
            says.iter().for_each(|s| w.commit("work", s, s));
            assert!(w.run(&["track", on]).status.success());
            w.git(&work, &["push", "-q", "-u", "origin", b]);
        }
        w.git(w.tmp.path(), &["clone", "-q", "-b", "b", origin.to_str().unwrap(), "mate"]);
        w.git(&w.at("mate"), &["config", "user.name", "Mate"]);
        let head = w.git(&work, &["rev-parse", "a"]);
        if merged {
            let squashed = w.git(&origin, &["commit-tree", "a^{tree}", "-p", "main", "-m", "Merged a"]);
            w.git(&origin, &["update-ref", "refs/heads/main", &squashed]);
            w.git(&origin, &["update-ref", "-d", "refs/heads/a"]);
        }
        let pr = |branch: &str, into: &str| {
            let merged = merged && branch == "a";
            serde_json::json!({ "branch": branch, "title": branch, "into": into, "author": null,
                "state": if merged { "Merged" } else { "Open" }, "at": "2026-12-01T10:00:00+00:00",
                "head": merged.then_some(&head), "builds": [] })
        };
        let host = serde_json::json!({ "alone": true, "prs": [pr("a", "main"), pr("b", "a"), pr("c", "b")] });
        std::fs::write(w.at("host.json"), host.to_string()).unwrap();
        w
    }

    /// A commit of one file, both called `says`.
    fn commit(&self, clone: &str, file: &str, says: &str) {
        std::fs::write(self.at(clone).join(file), says).unwrap();
        self.git(&self.at(clone), &["add", "."]);
        self.git(&self.at(clone), &["commit", "-q", "-m", says]);
    }

    fn host_env(&self) -> [(&'static str, String); 4] {
        let at = |path: &str| self.at(path).to_str().unwrap().to_string();
        [
            (env_var!("FORGE"), "fake".into()),
            (env_var!("FAKE_SEED"), at("host.json")),
            (env_var!("FAKE_ORIGIN"), at("origin.git")),
            (env_var!("FAKE_KEEP"), at("keep.json")),
        ]
    }

    fn hosted(&self, args: &[&str]) -> (Option<i32>, String) {
        let host = self.host_env();
        let out = self.run_with(args, &host.each_ref().map(|(name, value)| (*name, value.as_str())));
        (out.status.code(), words(&out))
    }

    /// Bob's #98 from his fork: #1 but for `fields`.
    fn add_theirs(&self, fields: &[(&str, &str)]) {
        let (code, said) = self.hosted(&["pr", "1", "title", "edit", "Mine"]);
        assert_eq!(code, Some(0), "{said}");
        let keep = self.at("keep.json");
        let mut all: serde_json::Value = serde_json::from_slice(&std::fs::read(&keep).unwrap()).unwrap();
        let mut theirs = all["prs"].as_array().unwrap().iter().find(|p| p["id"] == 1).unwrap().clone();
        theirs["id"] = 98.into();
        theirs["author"] = "Bob".into();
        theirs["author_is_me"] = false.into();
        theirs["from_fork"] = true.into();
        for (field, value) in fields {
            theirs[*field] = (*value).into();
        }
        all["prs"].as_array_mut().unwrap().push(theirs);
        std::fs::write(&keep, all.to_string()).unwrap();
    }

    /// `hosted`, with the yes it asks for.
    fn agreed(&self, args: &[&str]) -> (Option<i32>, String) {
        let (code, said) = self.hosted(args);
        match said.rsplit_once("--yes=") {
            Some((_, yes)) if code == Some(3) => {
                self.hosted(&[args, &[&format!("--yes={}", &yes[..8])]].concat())
            }
            _ => (code, said),
        }
    }
}

/// What a command shows comes from what was last read where the host refuses the token or does not answer. How old
/// that is stands on stderr alone, and what writes or decides fails.
#[test]
fn a_host_that_does_not_answer_is_read_around_and_said_on_stderr() {
    let w = World::stacked(false);
    let at = |path: &str| w.at(path).to_str().unwrap().to_string();
    let (seed, origin, keep) = (at("host.json"), at("origin.git"), at("keep.json"));
    let run = |args: &[&str], how: &str| {
        let calls = ["list_open_prs", "get_pr", "pr_for_branch", "prs_for_branches", "comments", "builds"];
        let fails = calls.iter().flat_map(|c| (1..9).map(move |nth| format!("{c}:{nth}={how}")));
        let fails: Vec<String> = fails.collect();
        let fails = if how.is_empty() { String::new() } else { fails.join(";") };
        let host = [
            (env_var!("FORGE"), "fake"),
            (env_var!("FAKE_SEED"), &seed),
            (env_var!("FAKE_ORIGIN"), &origin),
            (env_var!("FAKE_KEEP"), &keep),
            (env_var!("FAKE_FAIL"), &fails),
        ];
        let out = w.run_with(args, &host);
        let text = |of: &[u8]| String::from_utf8_lossy(of).to_string();
        (out.status.code(), text(&out.stdout), text(&out.stderr))
    };
    let reads: [&[&str]; 7] = [
        &["branches"],
        &["prs"],
        &["prs", "--json"],
        &["diff", "1"],
        &["pr", "1", "show"],
        &["comments", "1"],
        &["comments", "1", "--json"],
    ];
    let before = reads.map(|args| {
        let (code, out, err) = run(args, "");
        assert_eq!(code, Some(0), "{args:?}: {err}");
        out
    });
    for (how, why) in [("401", "The host refused the token"), ("timeout", "The host did not answer")] {
        for (args, before) in reads.iter().zip(&before) {
            let (code, out, err) = run(args, how);
            assert_eq!(code, Some(0), "{args:?}, {how}: {err}");
            assert_eq!(&out, before, "{args:?}, {how}");
            assert!(err.starts_with("read ") && err.contains(why), "{args:?}, {how}: {err}");
        }
        for args in [&["comments", "2"][..], &["pr", "1", "description", "edit", "Other"], &["builds", "1"]] {
            let (code, _, err) = run(args, how);
            assert_ne!(code, Some(0), "{args:?}, {how}: {err}");
        }
    }
}

/// `pr N` and `builds N` ask the host two things at once. What they say, and the error they stop at, is that of the
/// first alone.
#[test]
fn what_is_asked_beside_a_pull_request_changes_no_word() {
    let w = World::stacked(false);
    let at = |path: &str| w.at(path).to_str().unwrap().to_string();
    let (seed, origin) = (at("host.json"), at("origin.git"));
    let run = |args: &[&str], more: &[(&str, &str)]| {
        let host =
            [(env_var!("FORGE"), "fake"), (env_var!("FAKE_SEED"), &seed), (env_var!("FAKE_ORIGIN"), &origin)];
        let out = w.run_with(args, &[&host, more].concat());
        let text = |of: &[u8]| String::from_utf8_lossy(of).to_string();
        (out.status.code(), text(&out.stdout), text(&out.stderr))
    };
    let failing = |args: &[&str], fails: &str| run(args, &[(env_var!("FAKE_FAIL"), fails)]);

    let (pr, builds) = (run(&["pr", "1"], &[]), run(&["builds", "1"], &[]));
    assert!(pr.0 == Some(0) && pr.1.contains("a → main") && pr.2.is_empty(), "{pr:?}");
    let none = "#1: the host has no builds for this pull request\n";
    assert_eq!(builds.1.split_once("pull request updated ").map(|b| b.0), Some(none), "{builds:?}");

    // Of one that does not exist, and where the host fails both.
    assert_eq!(run(&["pr", "999"], &[]), (Some(1), String::new(), "error: github 404: no PR #999\n".into()));
    let gone = "#999: the host has no builds for this pull request\n";
    assert_eq!(run(&["builds", "999"], &[]), (Some(0), gone.into(), String::new()));
    let both = "get_pr:1=503 the pull request;comments:1=503 the comments;builds:1=503 the builds";
    for (args, call, first) in
        [(["pr", "1"], "get_pr", "the pull request"), (["builds", "1"], "builds", "the builds")]
    {
        let why = format!("error: Bitbucket 503 (request failed) on fake://{call}: {first}\n");
        let said = (Some(1), String::new(), why);
        assert_eq!(failing(&args, both), said, "{args:?}");
    }

    // What fails beside it is not said.
    assert_eq!(failing(&["pr", "1"], "comments:1=503 down;comments:2=503 down"), pr);
    assert_eq!(failing(&["builds", "1"], "get_pr:1=503 down"), (Some(0), none.into(), String::new()));

    for (args, calls) in [(["pr", "1"], ["get_pr", "comments"]), (["builds", "1"], ["builds", "get_pr"])] {
        let slow = [(env_var!("FAKE_LATENCY"), "400"), (env_var!("LOG"), "debug")];
        let (_, _, log) = run(&args, &slow);
        let asked: Vec<_> = log
            .match_indices("fake ")
            .map(|(at, _)| &log[at..])
            .filter(|l| !l.starts_with("fake create_pr"))
            .collect();
        let at = |what: String| asked.iter().position(|l| l.starts_with(&what)).expect(&what);
        let ends = calls.map(|c| at(format!("fake {c} end")));
        assert!(
            calls.iter().all(|c| at(format!("fake {c} start")) < ends[0].min(ends[1])),
            "{args:?}: {log}"
        );
        assert_eq!(asked.len(), 4, "{args:?} asks each once: {log}");
    }
}

/// A pull request that was never tracked is tracked by its restack, unless that stops at a conflict.
#[test]
fn a_restack_that_stops_tracks_nothing() {
    let w = World::stacked(false);
    let work = w.at("work");
    let main = |file: &str| {
        w.git(&work, &["checkout", "-q", "main"]);
        w.commit("work", file, "trunk's own");
        w.git(&work, &["push", "-q", "origin", "main"]);
        w.git(&work, &["checkout", "-q", "a"]);
    };
    let tracked = || !w.hosted(&["stack"]).1.contains("a is not tracked");
    for b in ["c", "b", "a"] {
        assert!(w.run(&["untrack", b]).status.success());
    }
    main("a 1");
    assert!(!tracked());
    let (code, said) = w.hosted(&["restack", "a"]);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("nothing was changed") && !said.contains("tracked a"), "{said}");
    assert!(!tracked(), "{said}");
    w.git(&work, &["reset", "-q", "--hard", "main~1"]);
    w.commit("work", "free", "a 2");
    w.git(&work, &["push", "-q", "-f", "origin", "a"]);
    let (code, said) = w.hosted(&["restack", "a"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("tracked a on main") && tracked(), "{said}");
}

/// What a teammate does to `b` while the push of a restack runs.
#[derive(Debug, Clone, Copy)]
enum Does {
    Adds,
    Amends,
    Drops,
}

/// The stop says what to do, and that is all it takes. Whoever does not make the teammate's change here first is
/// asked about that very commit, and nothing goes before their yes.
fn the_steps_lead_out(typed: &str, does: Does) {
    let w = World::stacked(typed == "sync");
    let (work, mate, origin) = (w.at("work"), w.at("mate"), w.at("origin.git"));
    let change = |clone: &str| match does {
        Does::Adds => w.commit(clone, "theirs", "theirs 1"),
        Does::Amends => {
            std::fs::write(w.at(clone).join("b 2"), "theirs").unwrap();
            w.git(&w.at(clone), &["commit", "-q", "-a", "--amend", "--no-edit"]);
        }
        Does::Drops => drop(w.git(&w.at(clone), &["reset", "-q", "--hard", "HEAD^"])),
    };
    let dropped = w.git(&mate, &["rev-parse", "b"]);
    change("mate");
    let theirs = w.git(&mate, &["rev-parse", "b"]);
    let named = if matches!(does, Does::Drops) { &dropped[..7] } else { &theirs[..7] };

    let hook = work.join(".git/hooks/pre-push");
    let mates = format!(
        "#!/bin/sh\nunset $(git rev-parse --local-env-vars)\nexec git -C '{}' push -q -f origin b\n",
        mate.display()
    );
    program::write_program(&hook, &mates);
    w.git(&work, &["checkout", "-q", if typed == "sync" { "b" } else { "a" }]);
    let (_, said) = w.agreed(&[typed]);
    std::fs::remove_file(&hook).unwrap();
    let on_origin = |b: &str| w.git(&origin, &["rev-parse", b]);
    let stop = said.lines().find(|l| l.starts_with("stopped: ")).unwrap_or_else(|| panic!("{said}"));
    assert_eq!(on_origin("b"), theirs, "{said}");
    let steps: Vec<Vec<&str>> =
        stop.split('`').skip(1).step_by(2).map(|c| c.split(' ').skip(1).collect()).collect();
    assert!(!steps.is_empty(), "no command in: {stop}");

    let mut asked = String::new();
    for step in &steps {
        let (code, said) = w.hosted(step);
        assert_ne!(code, Some(0), "{step:?}: {said}");
        assert_eq!(on_origin("b"), theirs, "{step:?}: {said}");
        asked += &said;
    }
    assert!(asked.contains(named), "{named} is not in: {asked}");

    w.git(&work, &["checkout", "-q", "b"]);
    match does {
        Does::Adds => drop(w.git(&work, &["cherry-pick", &theirs])),
        _ => change("work"),
    }
    for step in &steps {
        let (code, said) = w.agreed(step);
        assert_eq!(code, Some(0), "{step:?}: {said}");
    }
    for b in ["b", "c"] {
        assert_eq!(on_origin(b), w.git(&work, &["rev-parse", b]), "{b}");
    }
    for typed in ["sync", "push"] {
        let (code, said) = w.agreed(&[typed]);
        assert_eq!(code, Some(0), "{typed}: {said}");
    }
}

#[test]
fn the_steps_after_a_teammate_added_a_commit_lead_out() {
    ["sync", "merge"].iter().for_each(|typed| the_steps_lead_out(typed, Does::Adds));
}

#[test]
fn the_steps_after_a_teammate_amended_a_commit_lead_out() {
    ["sync", "merge"].iter().for_each(|typed| the_steps_lead_out(typed, Does::Amends));
}

#[test]
fn the_steps_after_a_teammate_dropped_a_commit_lead_out() {
    ["sync", "merge"].iter().for_each(|typed| the_steps_lead_out(typed, Does::Drops));
}

/// Between the plan and the yes to it a teammate pushes to #2. #1 did not move, and does not land either.
#[test]
fn a_push_before_the_yes_stops_the_whole_merge_and_shows_the_plan_as_it_is_now() {
    let w = World::stacked(false);
    let (code, said) = w.hosted(&["merge", "c"]);
    let yes = |said: &str| said.rsplit_once("--yes=").map(|(_, yes)| yes[..8].to_string()).unwrap();
    assert_eq!(code, Some(3), "{said}");
    let first = yes(&said);
    w.git(&w.at("mate"), &["config", "user.email", "mate@example.com"]);
    w.commit("mate", "theirs", "theirs 1");
    w.git(&w.at("mate"), &["push", "-q", "origin", "b"]);
    let was = w.on_origin();

    let (code, said) = w.hosted(&["merge", "c", &format!("--yes={first}")]);
    assert_eq!(code, Some(3), "{said}");
    assert_ne!(yes(&said), first, "{said}");
    assert!(said.contains("is not the code of this plan, as it is now"), "{said}");
    assert!(said.contains("stops at b: the pull request head differs from this checkout"), "{said}");
    assert_eq!(w.on_origin(), was, "{said}");

    // The host named the commit; origin says whose it is, and that plan is another once more.
    let (code, said) = w.hosted(&["merge", "c", "--yes"]);
    assert!(
        code == Some(3) && said.contains("Nothing was merged: Mate pushed to b. This is the plan now:"),
        "{said}"
    );
    assert_eq!(w.on_origin(), was, "{said}");

    let (code, said) = w.hosted(&["merge", "c", "--yes"]);
    assert!(code == Some(1) && said.contains("merged #1 a → main"), "{said}");
}

/// #98 is from a branch `a` in bob's own repository, and `a` here is mine with #1. Every command that takes a
/// number does it to that one alone, or refuses and does nothing.
#[test]
fn a_number_is_that_pull_request_and_not_the_one_of_the_branch_here() {
    let w = World::stacked(false);
    let (bob, keep) = (w.at("bob"), w.at("keep.json"));
    w.git(w.tmp.path(), &["clone", "-q", w.at("origin.git").to_str().unwrap(), "bob"]);
    w.git(&bob, &["checkout", "-q", "-b", "a", "main"]);
    w.commit("bob", "bobs", "bobs");
    let head = w.git(&bob, &["rev-parse", "a"]);
    w.add_theirs(&[("title", "Bobs"), ("source_url", bob.to_str().unwrap()), ("source_commit", &head)]);
    let host = || -> serde_json::Value { serde_json::from_slice(&std::fs::read(&keep).unwrap()).unwrap() };

    let (code, said) = w.hosted(&["diff", "98"]);
    assert!(code == Some(0) && said.contains("bobs") && !said.contains("a 1"), "{said}");

    let but_theirs = |host: serde_json::Value| -> Vec<serde_json::Value> {
        host["prs"].as_array().unwrap().iter().filter(|p| p["id"] != 98).cloned().collect()
    };
    let (mine, origin) = (but_theirs(host()), w.on_origin());
    let picture = w.at("shot.png");
    std::fs::write(&picture, "png").unwrap();
    let refused: [&[&str]; 4] = [
        &["merge", "98", "--yes"],
        &["merge", "98"],
        &["pr", "98", "attach", picture.to_str().unwrap()],
        &["t3", "resolve", "98"],
    ];
    for args in refused {
        let was = host();
        let (code, said) = w.agreed(args);
        assert!(code != Some(0) && said.contains("in Bob's own repository"), "{args:?}: {said}");
        assert_eq!((host(), w.on_origin()), (was, origin.clone()), "{args:?}: {said}");
    }
    let done: [&[&str]; 9] = [
        &["pr", "98", "title", "edit", "New"],
        &["pr", "98", "description", "edit", "New words"],
        &["pr", "98", "comment", "add", "Well"],
        &["pr", "98", "approve", &head],
        &["pr", "98", "unapprove"],
        &["pr", "98", "draft", "on"],
        &["pr", "98", "reviewers", "add", "Teammate One"],
        &["pr", "98", "draft", "off"],
        &["decline", "98"],
    ];
    for args in done {
        let was = host();
        let (code, said) = w.agreed(args);
        assert_eq!(code, Some(0), "{args:?}: {said}");
        assert_ne!(host(), was, "{args:?} did nothing: {said}");
        assert_eq!((but_theirs(host()), w.on_origin()), (mine.clone(), origin.clone()), "{args:?}: {said}");
    }
    let (code, said) = w.agreed(&["merge", "1"]);
    assert_eq!(code, Some(0), "{said}");
}

/// bob's own branch is checked out here. Every push of it asks, names him and goes with the code alone. To merge his
/// takes his and says nothing of a branch to delete.
#[test]
fn a_push_of_a_strangers_branch_asks_and_a_merge_leaves_his_branch() {
    for over in [false, true] {
        let w = World::stacked(false);
        let work = w.at("work");
        w.git(&work, &["checkout", "-q", "-b", "his", "main"]);
        std::fs::write(work.join("his"), "his").unwrap();
        w.git(&work, &["add", "."]);
        w.git(&work, &["commit", "-q", "--author", "Bob <bob@example.com>", "-m", "his"]);
        let head = w.git(&work, &["rev-parse", "his"]);
        if over {
            w.git(&work, &["push", "-q", "origin", "main:his"]);
        }
        w.add_theirs(&[("source_branch", "his"), ("source_commit", &head)]);

        let (_, said) = w.hosted(&["merge", "98", "--dry-run"]);
        assert!(said.contains("#98 his") && !said.contains("elete his"), "{said}");

        let was = w.on_origin();
        let args: &[&str] = if over { &["push", "--over", "his"] } else { &["push"] };
        for yes in [None, Some("--yes")] {
            let typed: Vec<&str> = args.iter().copied().chain(yes).collect();
            let (code, said) = w.hosted(&typed);
            if yes.is_some() {
                assert!(code == Some(2) && said.contains("--yes=CODE"), "{typed:?}: {code:?} {said}");
            } else {
                assert!(code == Some(3) && said.contains("Bob's open #98"), "{typed:?}: {code:?} {said}");
                assert!(said.contains("The one commit that goes up is by Bob"), "{said}");
            }
            assert_eq!(w.on_origin(), was, "{typed:?}: {said}");
        }
        let (code, said) = w.agreed(args);
        assert_eq!(code, Some(0), "{said}");
        assert_ne!(w.on_origin(), was, "{said}");
    }
}

/// #98 is a stranger's and its commits are not here, so nothing here can merge it.
#[test]
fn a_merge_that_merges_nothing_fails_and_says_why() {
    let w = World::stacked(false);
    w.add_theirs(&[("source_branch", "his"), ("source_commit", "0123456789ab")]);
    let (code, said) = w.hosted(&["merge", "98"]);
    assert!(code == Some(1) && said.contains("nothing was merged: "), "{code:?} {said}");
}

/// The code of a merge covers the words the squash gets: a title edited after it makes it another plan.
#[test]
fn a_title_edited_after_the_plan_asks_again() {
    let w = World::stacked(false);
    let (code, said) = w.hosted(&["merge", "a"]);
    assert_eq!(code, Some(3), "{said}");
    assert!(said.contains("as \"a (pull request #1)\""), "{said}");
    let yes = format!("--yes={}", &said.rsplit("--yes=").next().unwrap()[..8]);
    let (code, edited) = w.hosted(&["pr", "1", "title", "edit", "Other words"]);
    assert_eq!(code, Some(0), "{edited}");
    let (code, said) = w.hosted(&["merge", "a", &yes]);
    assert_eq!(code, Some(3), "it merged with words nobody agreed to: {said}");
    assert!(said.contains("as \"Other words (pull request #1)\""), "{said}");
    let yes = format!("--yes={}", &said.rsplit("--yes=").next().unwrap()[..8]);
    let (code, said) = w.hosted(&["merge", "a", &yes]);
    assert_eq!(code, Some(0), "{said}");
    let landed = w.git(&w.at("origin.git"), &["log", "-1", "--format=%B", "main"]);
    assert_eq!(landed, "Other words (pull request #1)");
}

/// By its name only a local pull request is written. Words for one that is open go to the host by its number, or
/// the command says so and writes nothing.
#[test]
fn the_words_of_an_open_pull_request_reach_the_host_or_are_refused() {
    let w = World::stacked(false);
    let file = w.at("words.md");
    std::fs::write(&file, "New body").unwrap();
    let file = file.to_str().unwrap();
    w.git(&w.at("work"), &["checkout", "-q", "a"]);
    let store = || w.git(&w.at("work"), &["rev-parse", murdock_core::brand::DATA_REF]);
    let was = store();
    let refused: [&[&str]; 4] = [
        &["pr", "a", "title", "edit", "New"],
        &["pr", "a", "description", "edit", "--file", file],
        &["track", "main", "--title", "New"],
        &["track", "main", "--description-file", file],
    ];
    for args in refused {
        let (code, said) = w.hosted(args);
        assert!(
            code == Some(1) && said.contains("a is open as #1") && said.contains(" pr 1 "),
            "{args:?}: {said}"
        );
        assert_eq!(store(), was, "{args:?} wrote something: {said}");
    }
    assert_eq!(w.hosted(&["pr", "1", "title", "edit", "New"]).0, Some(0));
    assert_eq!(w.hosted(&["pr", "1", "description", "edit", "--file", file]).0, Some(0));
    for by in ["a", "1"] {
        let (_, said) = w.hosted(&["pr", by]);
        assert!(said.contains("#1 New") && said.contains("New body") && !said.contains("local PR"), "{said}");
    }
    assert_eq!(w.hosted(&["pr", "a", "title"]).1.trim(), "New");
    let (code, said) = w.hosted(&["track", "main"]);
    assert!(code == Some(0) && !said.contains("still the commits'"), "{said}");

    w.git(&w.at("work"), &["checkout", "-q", "-b", "d", "main"]);
    w.commit("work", "d", "d 1");
    let (code, said) = w.hosted(&["pr", "d", "title", "edit", "Mine"]);
    assert!(code == Some(0) && said.contains("d: title set"), "{said}");
    assert!(w.hosted(&["pr", "d"]).1.contains("Mine (local PR)"));
}

/// `pr PR description --json` once wrote `--json` over the description on the host.
#[test]
fn what_is_added_to_a_read_of_a_pull_request_writes_nothing() {
    let w = World::stacked(false);
    for part in ["title", "description"] {
        let read = || w.hosted(&["pr", "1", part]);
        assert_eq!(w.hosted(&["pr", "1", part, "edit", "As it was"]).0, Some(0));
        let (code, json) = w.hosted(&["pr", "1", part, "--json"]);
        assert!(code == Some(0) && json.contains("As it was"), "{json}");
        for more in ["-n", "--dry-run", "--yes", "--made-up", "extra", "edit", ""] {
            for args in [&["pr", "1", part, more][..], &["pr", "1", part, "edit", "New", more]] {
                let (code, said) = w.hosted(args);
                assert_eq!(code, Some(2), "{args:?}: {said}");
            }
        }
        assert_eq!(read().1.trim(), "As it was");
        let (code, said) = w.hosted(&["pr", "1", part, "edit", "--", "--json"]);
        assert_eq!((code, read().1.trim()), (Some(0), "--json"), "{said}");
    }
}

/// `d` ← `e` on `main`, neither ever pushed.
fn new_stack() -> World {
    let w = World::stacked(false);
    for (b, on) in [("d", "main"), ("e", "d")] {
        w.git(&w.at("work"), &["checkout", "-q", "-b", b, on]);
        w.commit("work", b, &format!("{b} 1"));
        assert!(w.run(&["track", on]).status.success());
    }
    w
}

#[test]
fn a_push_from_the_top_opens_the_whole_new_stack_once_it_is_agreed_to() {
    for typed in [&["push"][..], &["push", "--onto", "d"]] {
        let w = new_stack();
        let was = w.on_origin();
        let (code, said) = w.hosted(typed);
        assert_eq!(code, Some(3), "{typed:?}: {said}");
        for line in ["Push d, e to origin", "from d onto main", "from e onto d", "d 1", "e 1"] {
            assert!(said.contains(line), "{line}: {said}");
        }
        assert!(!said.contains("opens as"), "said twice: {said}");
        assert_eq!(w.on_origin(), was, "{said}");
        // `a` has a commit that this does not name.
        let work = w.at("work");
        w.git(&work, &["checkout", "-q", "a"]);
        w.commit("work", "late", "late");
        w.git(&work, &["checkout", "-q", "e"]);
        let (code, said) = w.agreed(typed);
        assert_eq!(code, Some(0), "{said}");
        assert!(said.contains("onto main") && said.contains("onto d"), "{said}");
        let left = |of: &str| of.lines().filter(|l| !l.ends_with("/d") && !l.ends_with("/e")).count();
        assert_eq!((left(&w.on_origin()), w.on_origin().lines().count()), (left(&was), left(&was) + 2));
        w.commit("work", "e2", "e 2");
        let (code, said) = w.hosted(&["push"]);
        assert_eq!(code, Some(0), "new commits on open ones ask nothing: {said}");
    }
}

/// What was typed is what is shown and run, and the branch sits there from then on.
#[test]
fn a_push_onto_another_place_goes_there_and_stays_there() {
    for has_pr in [true, false] {
        let w = World::stacked(false);
        let work = w.at("work");
        w.git(&work, &["checkout", "-q", "-b", "other", "main"]);
        w.commit("work", "other", "other 1");
        w.git(&work, &["push", "-q", "-u", "origin", "other"]);
        let branch = if has_pr { "a" } else { "d" };
        if has_pr {
            w.git(&work, &["checkout", "-q", "a"]);
        } else {
            w.git(&work, &["checkout", "-q", "-b", "d", "main"]);
            w.commit("work", "d", "d 1");
            assert!(w.run(&["track", "main"]).status.success());
        }
        let (code, said) = w.hosted(&["push", "--onto", "other"]);
        let does = if has_pr { "Point #1 at other" } else { "from d onto other" };
        assert!(code == Some(3) && said.contains(does), "{said}");
        let (code, said) = w.agreed(&["push", "--onto", "other"]);
        assert_eq!(code, Some(0), "{said}");
        w.commit("work", "more", "more");
        let (code, said) = w.hosted(&["push"]);
        assert_eq!(code, Some(0), "{branch} sits where it went: {said}");
        assert!(!said.contains("other to") && !said.contains("now targets"), "{said}");
    }
}

/// `b` has what is not pushed of `a`, whose own pull request stays as it was.
#[test]
fn a_push_that_showed_no_plan_says_what_it_takes_along() {
    let w = World::stacked(false);
    let work = w.at("work");
    w.git(&work, &["checkout", "-q", "a"]);
    w.commit("work", "late", "late");
    w.git(&work, &["checkout", "-q", "b"]);
    w.git(&work, &["rebase", "-q", "a"]);
    assert!(w.run(&["track", "a"]).status.success());
    let (code, said) = w.hosted(&["push"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("takes along 1 commit of a that is not pushed"), "{said}");
}

/// My own commit made anew is the everyday force push: it asks nothing, and says whose pull request goes into it.
#[test]
fn a_force_push_names_a_teammates_pull_request_into_the_branch() {
    let w = World::stacked(false);
    w.add_theirs(&[("source_branch", "his"), ("destination_branch", "c")]);
    let line = "  c: Bob's open #98 goes into it, and may show other commits then\n";
    w.commit("work", "more", "more");
    let (code, said) = w.hosted(&["push"]);
    assert!(code == Some(0) && !said.contains("#98"), "a plain one changes nothing of it: {said}");
    let anew = |says: &str| w.git(&w.at("work"), &["commit", "-q", "--amend", "-m", says]);
    anew("again");
    let (code, said) = w.hosted(&["push", "--dry-run"]);
    assert!(code == Some(0) && said.contains(line), "{said}");
    let (code, said) = w.hosted(&["push"]);
    assert_eq!(code, Some(0), "it asks nothing: {said}");
    assert!(said.contains(line), "{said}");
}

/// Only its first answer about several branches fails: asked again it would answer, and the push would go.
#[test]
fn a_host_that_fails_once_stops_the_push_and_is_not_asked_twice() {
    let w = new_stack();
    let was = w.on_origin();
    let at = |path: &str| w.at(path).to_str().unwrap().to_string();
    let (seed, origin, keep) = (at("host.json"), at("origin.git"), at("keep.json"));
    let run = |typed: &[&str]| {
        let host = [
            (env_var!("FORGE"), "fake"),
            (env_var!("FAKE_SEED"), &*seed),
            (env_var!("FAKE_ORIGIN"), &*origin),
            (env_var!("FAKE_KEEP"), &*keep),
            (env_var!("FAKE_FAIL"), "prs_for_branches=timeout"),
            // With one the answers are kept, as those of a real host are.
            (env_var!("FAKE_LATENCY"), "1"),
        ];
        let out = w.run_with(typed, &host);
        (out.status.code(), words(&out))
    };
    for typed in [&["push"][..], &["push", "--dry-run"], &["push", "--all"]] {
        let (code, said) = run(typed);
        assert_eq!(code, Some(1), "{typed:?}: {said}");
        assert!(said.contains("error: no answer from the host in time"), "{typed:?}: {said}");
        assert_eq!(w.on_origin(), was, "{typed:?}: {said}");
    }
    let (code, said) = run(&["local"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("d → main") && said.contains("The host did not answer"), "{said}");

    // What git alone refuses is said before what the host did not answer.
    w.git(&w.at("work"), &["checkout", "-q", "d"]);
    w.commit("work", "late", "late");
    w.git(&w.at("work"), &["checkout", "-q", "-b", "f", "e"]);
    w.commit("work", "f", "f");
    w.git(&w.at("work"), &["branch", "-q", "-D", "d"]);
    w.git(&w.at("work"), &["checkout", "-q", "e"]);
    let (code, said) = run(&["push"]);
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("e sat on d, which is gone") && !said.contains("no answer from the host"),
        "{said}"
    );
}

/// What the plan of `push --all` says stays is no error. Where nothing at all can go it is one.
#[test]
fn a_push_of_everything_ends_well_where_its_plan_said_that_a_branch_stays() {
    let w = new_stack();
    let (work, mate) = (w.at("work"), w.at("mate"));
    // A teammate's commit on `c`, which holds back its stack.
    w.git(&mate, &["checkout", "-q", "c"]);
    w.commit("mate", "theirs", "theirs");
    w.git(&mate, &["push", "-q", "origin", "c"]);
    w.git(&work, &["fetch", "-q"]);
    w.git(&work, &["checkout", "-q", "c"]);
    w.commit("work", "c2", "c 2");
    let c = w.git(&w.at("origin.git"), &["rev-parse", "c"]);
    let typed = ["push", "--all"];
    let (code, said) = w.agreed(&typed);
    assert_eq!(code, Some(0), "{typed:?}: {said}");
    assert!(said.contains("a, b, c stay: "), "{said}");
    assert!(w.on_origin().contains("refs/heads/e"), "{said}");
    assert_eq!(w.git(&w.at("origin.git"), &["rev-parse", "c"]), c);
    let (code, said) = w.agreed(&typed);
    assert!(code == Some(0), "nothing is left to do: {said}");
    for b in ["d", "e"] {
        w.git(&work, &["branch", "-q", "-D", b]);
    }
    let (code, said) = w.agreed(&typed);
    assert!(code == Some(1), "nothing can go: {said}");
}

/// Numbered as the window numbers them, whether or not the branch was sent.
#[test]
fn the_commits_of_a_local_pull_request_are_listed_oldest_first() {
    let w = World::new();
    for title in ["two", "three"] {
        w.git(&w.at("work"), &["commit", "-q", "--allow-empty", "-m", title]);
    }
    let out = w.run(&["pr", "feat-b", "commits"]);
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let titles: Vec<_> = said.lines().map(|l| l.split_whitespace().nth(2).unwrap()).collect();
    assert_eq!(titles, ["feat-b", "two", "three"], "{said}");
    assert!(said.starts_with("1  ") && said.lines().all(|l| l.ends_with("(not pushed)")), "{said}");
    let json = || -> serde_json::Value {
        serde_json::from_slice(&w.run(&["pr", "feat-b", "commits", "--json"]).stdout).unwrap()
    };
    let sent = |read: &serde_json::Value| -> Vec<bool> {
        read.as_array().unwrap().iter().map(|c| c["pushed"].as_bool().unwrap()).collect()
    };
    let read = json();
    assert_eq!(sent(&read), [false; 3], "never sent");
    w.git(&w.at("work"), &["push", "-q", "origin", "HEAD~1:refs/heads/feat-b"]);
    assert_eq!(sent(&json()), [true, true, false]);
    assert_eq!((read[2]["number"].as_u64(), read[2]["title"].as_str()), (Some(3), Some("three")));
}

/// What the steps printed lead out of: the commits of a declined pull request go on in the one on it, never
/// without the newest. And a clean-up that finds the only copy keeps it and says so.
#[test]
fn a_decline_names_the_way_to_the_newest_commits() {
    let w = World::stacked(false);
    let work = w.at("work");
    w.git(&work, &["checkout", "-q", "b"]);
    w.commit("work", "b 3", "b 3");
    w.git(&work, &["push", "-q", "origin", "b"]);
    let was = std::fs::read_to_string(w.at("keep.json")).ok();
    let (code, said) = w.hosted(&["decline", "2"]);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("#3 does not have the newest commits of #2 yet. Restack first."), "{said}");
    assert!(said.contains(&format!("`{CLI} restack c`, then push c")), "{said}");
    assert!(said.contains("decline 2 --alone`"), "{said}");
    assert_eq!(std::fs::read_to_string(w.at("keep.json")).ok(), was, "{said}");

    let (code, said) = w.hosted(&["restack", "c"]);
    assert_eq!(code, Some(0), "{said}");
    let (_, said) = w.hosted(&["decline", "2"]);
    assert!(said.contains("c has them here: push it first."), "{said}");
    w.git(&work, &["push", "-qf", "origin", "c"]);
    let (code, said) = w.agreed(&["decline", "2"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("#3 goes onto a and has its commits"), "{said}");
    assert!(said.contains("It keeps the 3 commits of #2."), "{said}");
}

/// The words are part of what is agreed to, and `pr` says them once it is declined.
#[test]
fn a_decline_says_why() {
    let w = World::stacked(false);
    let (code, said) = w.hosted(&["decline", "3", "--reason", "Not now"]);
    assert_eq!(code, Some(3), "{said}");
    assert!(said.contains("Why: Not now"), "{said}");
    let (_, other) = w.hosted(&["decline", "3", "--reason", "Never"]);
    let yes = |said: &str| said.split("--yes=").nth(1).unwrap()[..4].to_string();
    assert_ne!(yes(&said), yes(&other));
    let (code, said) = w.hosted(&["decline", "3", "--reason", "Not now", "--reason-file", "-"]);
    assert_eq!(code, Some(2), "{said}");
    assert_eq!(w.hosted(&["decline", "3", "--reason", " "]).0, Some(2));
    std::fs::write(w.at("why.md"), "Not now.\n\nSee #2.\n").unwrap();
    let (code, said) = w.agreed(&["decline", "3", "--reason-file", w.at("why.md").to_str().unwrap()]);
    assert_eq!(code, Some(0), "{said}");
    let (_, said) = w.hosted(&["pr", "3"]);
    assert!(said.contains("Declined by me: Not now.\n\nSee #2.\n"), "{said}");
}

/// The same command goes on after a stop, though the one it names is declined by then. What the host left unsaid is for
/// a person: the answer has the command, and so has the history of a run that changed a branch.
#[test]
fn a_stack_stopped_halfway_goes_on_by_the_same_command() {
    let failing = |w: &World, args: &[&str], fails: &str| {
        let at = |path: &str| w.at(path).to_str().unwrap().to_string();
        let (seed, origin, keep) = (at("host.json"), at("origin.git"), at("keep.json"));
        let host = [
            (env_var!("FORGE"), "fake"),
            (env_var!("FAKE_SEED"), &*seed),
            (env_var!("FAKE_ORIGIN"), &*origin),
            (env_var!("FAKE_KEEP"), &*keep),
            (env_var!("FAKE_FAIL"), fails),
        ];
        words(&w.run_with(args, &host))
    };
    let same = ["decline", "3", "--stack", "--delete-branches", "--yes"];
    let by_hand = " origin :refs/heads/c` deletes it there, once no pull request needs it";

    let w = World::stacked(false);
    let said = failing(&w, &same, "list_open_prs:3=timeout");
    assert!(said.contains("Declined #3, #2 and #1") && said.contains("Deleted b and a on origin"), "{said}");
    assert!(said.contains("c stays on origin: the host could not say") && said.contains(by_hand), "{said}");
    let (_, all) = w.hosted(&["undo", "--list"]);
    let (_, said) = w.hosted(&["undo", all.split_whitespace().next().unwrap()]);
    assert!(said.contains("c may still be on origin") && said.contains(by_hand), "{said}");

    let w = World::stacked(false);
    let said = failing(&w, &same, "decline:2=403 no");
    assert!(said.contains("Declined #3") && said.contains("stopped at #2"), "{said}");
    let (_, said) = w.hosted(&["decline", "3"]);
    assert!(said.contains("#3 is declined already"), "{said}");
    let (code, said) = w.hosted(&same);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("#3 is declined already. This goes on with what is open of its stack."), "{said}");
    assert!(said.contains("Declined #2 and #1"), "{said}");
}

#[test]
fn a_clean_up_says_which_commit_is_nowhere_else() {
    let w = World::stacked(false);
    w.git(&w.at("work"), &["checkout", "-q", "main"]);
    let (code, said) = w.agreed(&["decline", "3"]);
    assert_eq!(code, Some(0), "{said}");
    w.git(&w.at("work"), &["push", "-q", "origin", ":c"]);
    let (_, said) = w.hosted(&["clean-up"]);
    assert!(said.contains("1 commit on it is nowhere else"), "{said}");
    assert!(!said.contains("Delete the branch c"), "{said}");
}

/// By the numbers of their pull requests, from another branch with uncommitted work, while one of them is checked out in
/// a second worktree with some of its own: the named ones go, and nobody's files or checkout move.
#[test]
fn branches_that_are_not_checked_out_go_by_their_names() {
    let w = World::stacked(false);
    let work = w.at("work");
    for b in ["a", "b", "c"] {
        w.git(&work, &["checkout", "-q", b]);
        w.commit("work", &format!("{b} more"), &format!("{b} more"));
    }
    w.git(&work, &["checkout", "-q", "main"]);
    w.git(&work, &["worktree", "add", "-q", w.at("second").to_str().unwrap(), "c"]);
    for at in ["work", "second"] {
        std::fs::write(w.at(at).join("main"), "not committed").unwrap();
        std::fs::write(w.at(at).join("loose"), "nor this").unwrap();
    }
    let stands = || {
        ["work", "second"].map(|at| {
            let read = |file: &str| std::fs::read_to_string(w.at(at).join(file)).unwrap();
            let on = w.git(&w.at(at), &["symbolic-ref", "HEAD"]);
            (on, w.git(&w.at(at), &["status", "--porcelain"]), read("main"), read("loose"))
        })
    };
    let tip = |at: &str, b: &str| w.git(&w.at(at), &["rev-parse", b]);
    let (was, under) = (stands(), tip("origin.git", "b"));
    let (code, said) = w.hosted(&["push", "3", "a"]);
    assert_eq!(code, Some(0), "{said}");
    for b in ["a", "c"] {
        assert_eq!(tip("origin.git", b), tip("work", b), "{b}: {said}");
    }
    assert_eq!(tip("origin.git", "b"), under, "nobody named it: {said}");
    assert_eq!(stands(), was);
}

/// Several have one plan and one code, which is of those names. One that cannot go keeps back all.
#[test]
fn several_named_branches_go_together_or_not_at_all() {
    let w = World::new();
    let work = w.at("work");
    w.git(&work, &["checkout", "-q", "-b", "other", "main"]);
    w.git(&work, &["commit", "-q", "--allow-empty", "-m", "other"]);
    assert!(w.run(&["track", "main"]).status.success());
    w.git(&work, &["checkout", "-q", "main"]);
    let was = w.on_origin();
    let said = words(&w.run(&["push", "other", "feat-b", "--dry-run"]));
    assert!(said.contains("feat-a, feat-b") && said.contains("other"), "{said}");
    for (typed, says) in [
        (&["push", "other", "nowhere"][..], "no branch here is called nowhere"),
        (&["push", "other", "main"], "main is its own destination"),
        (&["push", "other", "feat-b", "--onto", "main"], "--onto"),
        (&["push", "other", "--all"], "--all"),
        (&["push", "other", "--over", "feat-a"], "--over"),
    ] {
        let out = w.run(typed);
        assert!(!out.status.success() && words(&out).contains(says), "{typed:?}: {}", words(&out));
        assert_eq!(w.on_origin(), was, "{typed:?}");
    }
    w.git(&work, &["branch", "-q", "12", "main"]);
    let said = words(&w.run(&["push", "12"]));
    assert!(said.contains("`#12` is the pull request") && w.on_origin() == was, "{said}");
    let said = words(&w.run(&["push", "other", "feat-b", "--yes=00000000"]));
    let code = said.rsplit_once("--yes=").expect("a code").1[..8].to_string();
    let less = w.run(&["push", "other", &format!("--yes={code}")]);
    assert_eq!((less.status.code(), w.on_origin()), (Some(3), was), "{}", words(&less));
    let out = w.run(&["push", "other", "feat-b", &format!("--yes={code}")]);
    assert!(out.status.success(), "{}", words(&out));
    let now = w.on_origin();
    assert!(["other", "feat-a", "feat-b"].iter().all(|b| now.contains(&format!("refs/heads/{b}"))), "{now}");
}

/// Drafts are what was asked for, however many go.
#[test]
fn a_push_of_many_as_drafts_opens_drafts() {
    for typed in [&["push", "--all", "--draft"][..], &["push", "c", "b", "--draft"]] {
        let w = World::stacked(false);
        let seed = serde_json::json!({ "alone": true, "prs": [] });
        std::fs::write(w.at("host.json"), seed.to_string()).unwrap();
        w.git(&w.at("work"), &["checkout", "-q", "main"]);
        let (code, said) = w.agreed(typed);
        assert_eq!(code, Some(0), "{said}");
        let kept: serde_json::Value =
            serde_json::from_slice(&std::fs::read(w.at("keep.json")).unwrap()).unwrap();
        let drafts: Vec<_> = kept["prs"].as_array().unwrap().iter().map(|p| &p["draft"]).collect();
        assert!(drafts.len() == 3 && drafts.iter().all(|d| **d == true), "{typed:?}: {said}\n{kept}");
    }
}

/// `git push` by itself is taken in by the next read: nothing is left to push, for the branch it was of alone.
#[test]
fn what_git_pushed_by_itself_is_read_as_pushed() {
    let w = World::stacked(false);
    let work = w.at("work");
    for b in ["a", "c"] {
        w.git(&work, &["checkout", "-q", b]);
        w.commit("work", &format!("{b} more"), &format!("{b} more"));
    }
    let state = |b: &str| {
        let (_, said) = w.hosted(&["branches", "--json"]);
        let from = said.find('[').expect("a list");
        let all: serde_json::Value = serde_json::from_str(said[from..].trim()).unwrap();
        all.as_array().unwrap().iter().find(|r| r["branch"] == b).unwrap()["state"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let before = [state("a"), state("c")];
    assert!(before.iter().all(|s| s.contains("not pushed")), "{before:?}");
    w.git(&work, &["checkout", "-q", "main"]);
    w.git(&work, &["push", "-q", "origin", "a"]);
    let after = [state("a"), state("c")];
    assert!(!after[0].contains("not pushed") && after[1] == before[1], "{after:?}");
    let (code, said) = w.hosted(&["push", "a"]);
    assert_eq!((code, said.contains("Nothing new to push to #1")), (Some(0), true), "{said}");
}
