//! Law: a plan that is printed has a code, and `--yes=CODE` does what that plan said. Once the plan
//! is another one, it is printed as it is now with its own code, nothing is changed, and the command
//! ends with 3. The code stands for everything that was shown and that the command acts on.
//! A push rewrites on origin the branches its plan calls rewritten, and no other.
//!
//! Source: `docs/oracle.md`, 2026-12-14; AGENTS.md, "Ask the person first".
//! Domain: every command that asks, with nobody at a terminal, over a real repository and origin and
//! the fake host; between the two runs any of: a commit here, on origin or both, one made again, a fetch, a pull
//! request retitled, retargeted, opened on top, merged or declined, a build that ends another way, a
//! comment written, answered or held back, a branch stacked here, another command run. Held apart:
//! what changes between the plan of the second run and its last write (each command's own checks and
//! the host's: `oracle_stack_merge`, `oracle_stack_push`, `oracle_forge_schedule`); what `push --over`
//! rewrites, whose plan names the commits that go instead; `--dry-run`; a
//! bare `--yes`, which is Open; what needs a release or the network (`APART`).
//! Reference: `judge`, over the texts alone: what was printed then, and what the same command prints
//! now when it is asked again without a yes. What is printed beside a plan and says nothing of what
//! it does (`said`) counts for nothing. It knows no command and no code. `rewritten`, over origin's
//! history before and after a push, for what its plan calls rewritten.
//! Production path: the binary itself, so `cli::run`, `cli::safe::Plan::ask` and the command.
//! Prove it rejects: `a_run_that_does_not_look_would_fail`, `a_plan_that_hides_a_rewrite_would_fail`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use murdock_core::brand::{ENV_PREFIX, ID};
use murdock_core::env_var;
use proptest::prelude::*;
use serde_json::{Value, json};

// ---- the world

#[derive(Clone)]
struct Pr {
    branch: &'static str,
    title: String,
    into: String,
    author: Option<&'static str>,
    state: &'static str,
    build: &'static str,
    /// The commit it was merged or declined at.
    head: Option<String>,
    waits: bool,
}

/// Branch, who (me when none), words, which comment it answers.
type Said = (&'static str, Option<&'static str>, String, Option<u64>);
/// A teammate's artifact on a host with its own: branch, who, name, words.
type Shared = (&'static str, &'static str, &'static str, String);

struct World {
    tmp: tempfile::TempDir,
    prs: Vec<Pr>,
    said: Vec<Said>,
    /// What my review of `t` holds back.
    held: Vec<String>,
    rules: bool,
    /// The host plays GitHub, which keeps artifacts of its own: these, a teammate's.
    github: bool,
    shared: Vec<Shared>,
    n: usize,
    /// Where `w` was when its commit was read.
    read: String,
}

fn git_in(dir: &Path, home: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_EDITOR", "true")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn copy(from: &Path, to: &Path) {
    let done = Command::new("cp").arg("-a").arg(from.join(".")).arg(to).status().unwrap();
    assert!(done.success());
}

/// What a run of the binary came to.
#[derive(Debug, Clone)]
struct Ran {
    out: String,
    err: String,
    code: i32,
}

impl Ran {
    /// The code it says to come back with.
    fn gave(&self) -> Option<String> {
        let re = regex::Regex::new(r"run .* --yes=([0-9a-f]+)").unwrap();
        re.captures_iter(&self.err).last().map(|c| c[1].to_string())
    }
}

/// The host's own address, so that the repository is read as its, over an `ssh` that goes to `origin`.
const URL: &str = "git@gitlab.com:acme/widgets.git";

impl World {
    fn home(&self) -> PathBuf {
        self.tmp.path().join("home")
    }
    fn work(&self) -> PathBuf {
        self.tmp.path().join("work")
    }
    fn origin(&self) -> PathBuf {
        self.tmp.path().join("origin.git")
    }
    fn git(&self, args: &[&str]) -> String {
        git_in(&self.work(), &self.home(), args)
    }
    fn on_origin(&self, args: &[&str]) -> String {
        git_in(&self.origin(), &self.home(), args)
    }

    /// A copy of one that is made once a thread: making it was most of what a case took.
    fn new() -> World {
        thread_local!(static ONE: World = World::built());
        ONE.with(|one| {
            let tmp = tempfile::tempdir().unwrap();
            copy(one.tmp.path(), tmp.path());
            let (from, to) = (one.tmp.path().to_str().unwrap(), tmp.path().to_str().unwrap());
            let files = Command::new("grep").args(["-rlF", from, to]).output().unwrap();
            for file in String::from_utf8(files.stdout).unwrap().lines() {
                std::fs::write(file, std::fs::read_to_string(file).unwrap().replace(from, to)).unwrap();
            }
            World {
                tmp,
                prs: one.prs.clone(),
                said: one.said.clone(),
                held: vec![],
                rules: false,
                github: false,
                shared: vec![],
                n: one.n,
                read: one.read.clone(),
            }
        })
    }

    /// A stack `a` ← `b` ← `c` with the first two on the host, `d` only here, `e` pushed and since
    /// gone two ways, `m` merged, `t` a teammate's, `w` waiting for its build.
    fn built() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let mut w = World {
            tmp,
            prs: vec![],
            said: vec![],
            held: vec![],
            rules: false,
            github: false,
            shared: vec![],
            n: 0,
            read: String::new(),
        };
        let (home, work, origin) = (w.home(), w.work(), w.origin());
        for dir in [&home.join(".config").join(ID), &work, &origin, &home.join("run")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let config = format!(
            "[[repos]]\nprovider = \"gitlab\"\nworkspace = \"acme\"\nrepo = \"widgets\"\npath = \"{}\"\n\
             stack_merge = {{ on = true, commits = \"every\" }}\n",
            work.display()
        );
        std::fs::write(home.join(".config").join(ID).join("config.toml"), config).unwrap();
        std::fs::write(
            home.join(".gitconfig"),
            format!(
                // No git maintenance left working: `World::now` copies the world while it would.
                "[user]\nname = Me\nemail = me@example.com\n[core]\nsshCommand = sh {}\n[ssh]\nvariant = simple\n\
                 [maintenance]\nauto = false\n[gc]\nauto = 0\n",
                home.join("ssh").display()
            ),
        )
        .unwrap();
        let ssh = format!(
            "for said; do :; done\nasked=${{said%% *}}\nexec git \"${{asked#git-}}\" '{}'\n",
            origin.display()
        );
        std::fs::write(home.join("ssh"), ssh).unwrap();
        w.on_origin(&["init", "-q", "--bare", "-b", "main"]);
        w.git(&["init", "-q", "-b", "main"]);
        w.git(&["remote", "add", "origin", URL]);
        w.here("main");
        w.git(&["push", "-q", "-u", "origin", "main"]);
        w.git(&["remote", "set-head", "origin", "main"]);
        for (branch, on) in [
            ("m", "main"),
            ("a", "main"),
            ("b", "a"),
            ("c", "b"),
            ("d", "main"),
            ("e", "main"),
            ("w", "main"),
        ] {
            w.git(&["checkout", "-q", "-b", branch, on]);
            w.here(branch);
            w.ok(&["track", on, "--title", &format!("Does {branch}")]);
            if !["c", "d"].contains(&branch) {
                w.git(&["push", "-q", "-u", "origin", branch]);
            }
        }
        w.git(&["checkout", "-q", "main"]);
        w.there("e");
        w.here("e");
        w.on_origin(&["branch", "t", "main"]);
        w.there("t");
        for (branch, into, author, state, build) in [
            ("a", "main", None, "Open", "Passed"),
            ("b", "a", None, "Open", "Passed"),
            ("m", "main", None, "Merged", "Passed"),
            ("t", "main", Some("Teammate One"), "Open", "Passed"),
            ("w", "main", None, "Open", "Running"),
        ] {
            w.open(branch, into);
            let pr = w.pr(branch);
            (pr.author, pr.state, pr.build) = (author, state, build);
        }
        w.pr("m").head = Some(w.git(&["rev-parse", "m"]));
        w.said = vec![("a", None, "First".into(), None), ("a", Some("Teammate One"), "Hm".into(), None)];
        w.read = w.on_origin(&["rev-parse", "w"]);
        w
    }

    /// A commit on `branch` here, whether or not it is checked out.
    fn here(&mut self, branch: &str) {
        self.n += 1;
        let file = format!("{branch}-{}.txt", self.n);
        if self.on() == branch {
            std::fs::write(self.work().join(&file), "").unwrap();
            self.git(&["add", &file]);
            self.git(&["commit", "-q", "-m", &format!("Write {file}")]);
        } else {
            let made = self.made(&self.work(), branch, &file);
            self.git(&["update-ref", &format!("refs/heads/{branch}"), &made]);
        }
    }

    /// A commit a teammate pushes to `branch`.
    fn there(&mut self, branch: &str) {
        self.n += 1;
        let made = self.made(&self.origin(), branch, &format!("theirs-{}.txt", self.n));
        self.on_origin(&["update-ref", &format!("refs/heads/{branch}"), &made]);
    }

    /// A commit that adds an empty `file` to `branch`, with no checkout.
    fn made(&self, dir: &Path, branch: &str, file: &str) -> String {
        let blob = git_in(dir, &self.home(), &["hash-object", "-w", "/dev/null"]);
        let listed = git_in(dir, &self.home(), &["ls-tree", branch]);
        let list = self.tmp.path().join("tree");
        std::fs::write(&list, format!("{listed}\n100644 blob {blob}\t{file}\n")).unwrap();
        let stdin = std::fs::File::open(list).unwrap();
        let out = Command::new("git").arg("-C").arg(dir).arg("mktree").stdin(stdin).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let tree = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let words = format!("Write {file}");
        let mate = ["-c", "user.name=Mate", "-c", "user.email=mate@example.com"];
        let commit = ["commit-tree", &tree, "-p", branch, "-m", &words];
        git_in(dir, &self.home(), &[&mate[..], &commit].concat())
    }

    fn on(&self) -> String {
        self.git(&["symbolic-ref", "--short", "HEAD"])
    }

    fn go(&self, branch: &str) {
        self.git(&["checkout", "-q", branch]);
    }

    fn has(&self, branch: &str) -> bool {
        self.prs.iter().any(|p| p.branch == branch)
    }

    fn pr(&mut self, branch: &str) -> &mut Pr {
        self.prs.iter_mut().find(|p| p.branch == branch).expect("a pull request")
    }

    fn open(&mut self, branch: &'static str, into: &str) {
        let (title, into) = (format!("Does {branch}"), into.into());
        let (state, build) = ("Open", "Passed");
        self.prs.push(Pr { branch, title, into, author: None, state, build, head: None, waits: false });
    }

    /// The host as it is now, and what is held back here, in the files the binary reads.
    fn put(&self) {
        let at = "2026-12-01T10:00:00+00:00";
        let heads = self.on_origin(&["for-each-ref", "--format=%(refname:short) %(objectname)"]);
        let head = |p: &Pr| {
            let on = heads.lines().find_map(|l| l.strip_prefix(&format!("{} ", p.branch)));
            p.head.clone().or(on.map(String::from))
        };
        let build = |p: &Pr| json!({ "name": "ci", "state": p.build, "url": null, "description": null, "updated_on": at });
        let pr = |p: &Pr| {
            json!({ "branch": p.branch, "title": p.title, "into": p.into, "author": p.author,
                "state": p.state, "at": at, "head": head(p), "waits_at": head(p).filter(|_| p.waits),
                "builds": [build(p)] })
        };
        let comment = |(branch, author, body, to): &Said| json!({ "branch": branch, "author": author, "at": at, "body": body, "reply_to": to });
        let prs: Vec<Value> = self.prs.iter().map(pr).collect();
        let said: Vec<Value> = self.said.iter().map(comment).collect();
        let shared: Vec<Value> = self
            .shared
            .iter()
            .map(|(branch, author, name, body)| json!({ "branch": branch, "author": author, "name": name, "body": body }))
            .collect();
        let host = json!({ "alone": true, "prs": prs, "comments": said, "artifacts": shared });
        let config = self.home().join(".config").join(ID).join("config.toml");
        let was = std::fs::read_to_string(&config).unwrap();
        let host_is = if self.github { "provider = \"github\"" } else { "provider = \"gitlab\"" };
        let now = was.replace("provider = \"gitlab\"", host_is).replace("provider = \"github\"", host_is);
        if now != was {
            std::fs::write(&config, now).unwrap();
            let url = if self.github { URL.replace("gitlab.com", "github.com") } else { URL.to_string() };
            self.git(&["remote", "set-url", "origin", &url]);
        }
        std::fs::write(self.tmp.path().join("host.json"), host.to_string()).unwrap();
        let held = self.pending().join("pull-request-4.json");
        std::fs::create_dir_all(self.pending()).unwrap();
        if self.held.is_empty() {
            let _ = std::fs::remove_file(held);
        } else {
            let comments: Vec<Value> = self.held.iter().map(|b| json!({ "body": b })).collect();
            std::fs::write(held, json!({ "comments": comments }).to_string()).unwrap();
        }
    }

    fn pending(&self) -> PathBuf {
        let me = murdock_core::review::private::Owner::made_up("me");
        self.work().join(".git").join(ID).join("pending-comments").join(me.folder())
    }

    fn data(&self) -> PathBuf {
        match cfg!(target_os = "macos") {
            true => self.home().join("Library/Application Support").join(ID),
            false => self.home().join(".local/share").join(ID),
        }
    }

    fn run(&self, args: &[&str]) -> Ran {
        self.typed(env!("CARGO_BIN_EXE_murdock"), args, Stdio::null())
    }

    fn typed(&self, program: &str, args: &[&str], stdin: Stdio) -> Ran {
        let mut cmd = Command::new(program);
        for (name, _) in std::env::vars_os() {
            let name = name.to_string_lossy().into_owned();
            if name.starts_with(ENV_PREFIX)
                || name.starts_with("XDG_")
                || ["CLAUDE_CONFIG_DIR", "CODEX_HOME"].contains(&name.as_str())
            {
                cmd.env_remove(name);
            }
        }
        let out = cmd
            .args(args)
            .current_dir(self.work())
            .env("HOME", self.home())
            .env("XDG_RUNTIME_DIR", self.home().join("run"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(env_var!("INSTANCE"), "")
            .env(env_var!("SECRETS"), "file")
            .env(env_var!("FORGE"), "fake")
            .env(env_var!("FAKE_SEED"), self.tmp.path().join("host.json"))
            .env(env_var!("FAKE_ORIGIN"), self.origin())
            .env(env_var!("FAKE_WRITES"), self.tmp.path().join("asked"))
            .envs(self.rules.then_some((env_var!("FAKE_RULES"), "builds")))
            // Nobody is there, so what is sent waits in the outbox.
            .env(env_var!("REPORTS_URL"), "http://127.0.0.1:1")
            .env(env_var!("REPORTS_KEY"), "k")
            .stdin(stdin)
            .output()
            .unwrap();
        Ran {
            out: String::from_utf8_lossy(&out.stdout).into_owned(),
            err: String::from_utf8_lossy(&out.stderr).into_owned(),
            code: out.status.code().unwrap_or(-1),
        }
    }

    /// The id of what was done last, as the list of it says.
    fn newest(&self) -> String {
        let listed = self.run(&["undo", "--list", "--json"]).out;
        serde_json::from_str::<Value>(&listed).unwrap()[0]["id"].as_str().unwrap().into()
    }

    fn ok(&self, args: &[&str]) {
        self.put();
        let ran = self.run(args);
        assert_eq!(ran.code, 0, "{args:?}: {ran:?}");
    }

    /// What it asks, and a yes to it, where there is anything to do.
    fn yes(&self, args: &[&str]) {
        self.put();
        if let Some(code) = self.run(args).gave() {
            self.ok(&[args, &[&format!("--yes={code}")]].concat());
        }
    }

    /// Everything a command could have changed: the branches here and on origin, what is checked
    /// out, the stack, what the host was asked to write, what is held back, the packs, the reports
    /// that wait to be sent, the settings and what an agent of the person's reads.
    fn kept(&self) -> String {
        let refs = "--format=%(refname) %(objectname)";
        let mut all = vec![
            self.git(&["for-each-ref", refs, "refs/heads", &format!("refs/{ID}")]),
            self.git(&["symbolic-ref", "HEAD"]),
            self.git(&["status", "--porcelain"]),
            self.on_origin(&["for-each-ref", refs]),
            std::fs::read_to_string(self.tmp.path().join("asked")).unwrap_or_default(),
        ];
        let settings = self.home().join(".config").join(ID);
        for file in [
            settings.join("config.toml"),
            self.home().join(format!(".claude/rules/{ID}.md")),
            self.home().join(".codex/AGENTS.md"),
        ] {
            all.push(std::fs::read_to_string(file).unwrap_or_default());
        }
        let packs = settings.join("packs");
        for dir in [self.pending(), packs, self.data().join("reports/outbox")] {
            let files = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path());
            let mut names: Vec<_> =
                files.filter(|f| f.extension().is_none_or(|e| e != "sending" && e != "lock")).collect();
            names.sort();
            // A pack that is put in again has the same name.
            let when = |f: &PathBuf| f.metadata().and_then(|m| m.modified()).ok();
            all.push(format!("{:?}", names.iter().map(|f| (f, when(f))).collect::<Vec<_>>()));
        }
        all.join("\n--\n")
    }

    /// A window that ended badly.
    fn crash(&mut self) {
        self.n += 1;
        // Recent: the outbox throws away what is older than `reports::KEPT`, whatever was answered.
        let at = (chrono::Utc::now() - chrono::Duration::hours(1)).format("%Y-%m-%dT%H:00:00Z").to_string();
        let report = json!({ "id": format!("id-{}", self.n), "at": at, "version": "0.1.0",
            "commit": "abc", "platform": "linux", "os": "Arch", "arch": "x86_64",
            "message": format!("it broke {}", self.n) });
        std::fs::create_dir_all(self.data().join("reports")).unwrap();
        std::fs::write(self.data().join("reports/crash.json"), report.to_string()).unwrap();
    }

    /// A connection that reads no repository here and uploads its pictures with `run`.
    fn uploads(&self, run: Option<&str>) {
        const ENTRY: &str = "\n[[connections]]\nname = \"pics\"\n";
        let file = self.home().join(".config").join(ID).join("config.toml");
        let text = std::fs::read_to_string(&file).unwrap();
        let rest = text.split(ENTRY).next().unwrap();
        let media = run.map(|r| format!("media = {{ run = \"{r}\" }}\n")).unwrap_or_default();
        std::fs::write(&file, format!("{rest}{ENTRY}provider = \"bitbucket\"\n{media}")).unwrap();
    }

    fn artifact_file(&self) -> PathBuf {
        let file = self.tmp.path().join("perf.md");
        if !file.exists() {
            std::fs::write(&file, "Faster still").unwrap();
        }
        file
    }

    /// A pack in a directory, as somebody made it.
    fn pack(&self) -> PathBuf {
        let to = self.tmp.path().join("pack");
        if !to.exists() {
            let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/angular");
            std::fs::create_dir(&to).unwrap();
            for f in std::fs::read_dir(from).unwrap().flatten().filter(|f| f.path().is_file()) {
                std::fs::copy(f.path(), to.join(f.file_name())).unwrap();
            }
        }
        to
    }
}

// ---- the commands that ask

struct Asks {
    /// The command as the table of them has it.
    command: &'static str,
    typed: &'static str,
    ready: fn(&mut World),
}

const ASKS: [Asks; 38] = [
    Asks { command: "merge", typed: "merge b", ready: |_| {} },
    Asks { command: "fold", typed: "fold", ready: |w| w.go("b") },
    // Ahead of the host.
    Asks {
        command: "fold",
        typed: "fold -m One",
        ready: |w| {
            w.go("b");
            w.here("b");
        },
    },
    Asks { command: "land", typed: "land d", ready: |_| {} },
    Asks { command: "delete", typed: "delete d", ready: |_| {} },
    Asks { command: "rename", typed: "rename a a2 --replace-pr", ready: |_| {} },
    Asks { command: "clean-up", typed: "clean-up", ready: |_| {} },
    Asks { command: "push", typed: "push", ready: |w| w.go("d") },
    // `e` has gone two ways, and stops a push of everything.
    Asks { command: "push", typed: "push --all", ready: |w| w.ok(&["delete", "e", "--yes"]) },
    // Origin has `b` as it was before it was made again, and no fetch has heard of it.
    Asks {
        command: "push",
        typed: "push --all --draft",
        ready: |w| {
            w.ok(&["delete", "e", "--yes"]);
            let was = w.git(&["rev-parse", "b"]);
            happens(w, Amended("b"));
            happens(w, Pushed("b"));
            w.on_origin(&["update-ref", "refs/heads/b", &was]);
        },
    },
    Asks { command: "push", typed: "push --over e", ready: |_| {} },
    // Each puts back what somebody took off: the branch itself, one under it, over it, and one that is gone.
    Asks {
        command: "push",
        typed: "push a",
        ready: |w| {
            w.go("b");
            happens(w, Rewound("b"));
        },
    },
    Asks {
        command: "push",
        typed: "push --draft",
        ready: |w| {
            w.go("b");
            happens(w, Rewound("a"));
        },
    },
    Asks { command: "push", typed: "push --over b", ready: |w| happens(w, Rewound("b")) },
    Asks {
        command: "push",
        typed: "push a --draft",
        ready: |w| {
            w.go("b");
            w.on_origin(&["update-ref", "-d", "refs/heads/b"]);
        },
    },
    Asks { command: "decline", typed: "decline 1", ready: |_| {} },
    Asks { command: "decline", typed: "decline 1 --alone", ready: |_| {} },
    Asks { command: "pr auto-merge", typed: "pr 5 auto-merge HEAD --into main", ready: |w| w.rules = true },
    Asks {
        command: "pr auto-merge",
        typed: "pr 5 auto-merge cancel",
        ready: |w| (w.rules, w.pr("w").waits) = (true, true),
    },
    Asks { command: "pr comment", typed: "pr 1 comment 1501 delete", ready: |_| {} },
    Asks { command: "pr approve", typed: "pr 4 approve", ready: |w| w.held = vec!["Why?".into()] },
    Asks {
        command: "pr request-changes",
        typed: "pr 4 request-changes",
        ready: |w| w.held = vec!["Why?".into()],
    },
    Asks { command: "pr send-review", typed: "pr 4 send-review", ready: |w| w.held = vec!["Why?".into()] },
    // Opened by hand, so nobody has asked the one chosen for it here.
    Asks {
        command: "pr draft",
        typed: "pr 6 draft off",
        ready: |w| {
            w.ok(&["pr", "d", "reviewers", "add", "Teammate One"]);
            happens(w, Opened);
        },
    },
    Asks { command: "undo", typed: "undo UNDO", ready: |w| w.ok(&["create", "z"]) },
    Asks { command: "packs install", typed: "packs install PACK", ready: |w| drop(w.pack()) },
    Asks { command: "packs allow", typed: "packs allow", ready: |_| {} },
    Asks { command: "feedback", typed: "feedback It is slow", ready: |_| {} },
    Asks { command: "feedback", typed: "feedback --crash", ready: |w| w.crash() },
    Asks { command: "setup apply", typed: "setup apply push=draft --agent claude", ready: |_| {} },
    Asks {
        command: "setup clear",
        typed: "setup clear",
        ready: |w| w.yes(&["setup", "apply", "--agent", "claude"]),
    },
    Asks { command: "setup share", typed: "setup share", ready: |_| {} },
    Asks { command: "setup unshare", typed: "setup unshare", ready: |w| w.yes(&["setup", "share"]) },
    Asks { command: "media set", typed: "media set pics UPLOADS", ready: |w| w.uploads(None) },
    Asks { command: "media clear", typed: "media clear pics", ready: |w| w.uploads(Some("~/bin/up")) },
    Asks {
        command: "artifact remove",
        typed: "artifact remove Perf 1",
        ready: |w| w.said.push(("a", None, artifact("Faster by a third"), None)),
    },
    Asks {
        command: "artifact add",
        typed: "artifact add ARTIFACT --name Perf 1",
        ready: |w| w.said.push(("a", None, artifact("Faster by a third"), None)),
    },
    Asks {
        command: "artifact add",
        typed: "artifact add ARTIFACT --name Notes 1",
        ready: |w| {
            w.github = true;
            w.shared.push(("a", "carla", "Notes", "Her notes".into()));
        },
    },
];

/// The comment that holds artifact `Perf` on a host with none of its own, saying `words`.
fn artifact(words: &str) -> String {
    use murdock_core::forge::artifacts::{Kind, NewArtifact, comment_text};
    let a = NewArtifact { name: "Perf".into(), kind: Kind::Markdown, body: words.into(), commit: None };
    comment_text(&a, None)
}

/// Asks, and cannot be run here: why, and what holds it.
const APART: [(&str, &str); 4] = [
    ("sync", "does the rest first, and asks about one thing at a time: the tests of it below"),
    ("update", "only a release updates itself; `cli::update` tests its plans"),
    ("packs add", "reads the network; `packs install` has the same plan, over a directory"),
    ("packs update", "reads the network; `cli::packs` tests its plan"),
];

impl Asks {
    fn args(&self, w: &World) -> Vec<String> {
        let typed = |a: &str| match a {
            "HEAD" => w.read.clone(),
            "PACK" => w.pack().display().to_string(),
            "UNDO" => w.newest(),
            "UPLOADS" => format!("echo '{}'", json!({"ok": true, "name": "up", "ops": ["put"]})),
            "ARTIFACT" => w.artifact_file().display().to_string(),
            a => a.to_string(),
        };
        self.typed.split(' ').map(typed).collect()
    }
}

// ---- what happens between the two runs

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Between {
    /// A commit, here alone.
    Here(&'static str),
    /// A teammate's, on origin alone.
    There(&'static str),
    /// A teammate takes the last commit of it off origin again.
    Rewound(&'static str),
    /// What is here goes up, and nothing else changes.
    Pushed(&'static str),
    /// Made here and pushed, by hand or by another agent.
    Both(&'static str),
    /// Its last commit made again here under the same title: as many commits, and another one.
    Amended(&'static str),
    /// The same, what sits on it restacked, and all of it pushed: only the commits are others.
    Rewritten(&'static str),
    Fetched,
    Titled(&'static str),
    Goes(&'static str, &'static str),
    Built(&'static str, &'static str),
    /// `c` gets a pull request onto `b`.
    OnTop,
    /// `d` gets one.
    Opened,
    Ended(&'static str, &'static str),
    /// A branch is stacked on it here.
    Stacked(&'static str),
    /// The words `d` goes up with.
    Worded,
    Chat,
    Answered,
    Edited,
    Held,
    Unheld,
    /// Another command moves branches.
    Another,
    /// A branch and a tag nobody asked about.
    Elsewhere,
    Pack,
    Crash,
    /// Another agent of the person's is set up, with another answer.
    SetUp,
    /// The repository gets a `CLAUDE.md` of its own.
    TeamClaude,
    /// The team's answers are taken out of the repository by hand.
    TeamGone,
    /// The connection `pics` is given another program for its pictures.
    Uploads,
    /// The file an artifact goes up from is written again.
    Refiled,
    Republished,
    /// A teammate puts a new version of their artifact up.
    Revised,
    /// Another repository's clone stands in its place. For the host here it is no repository, so only where a yes
    /// is for one.
    Cloned,
}
use Between::*;

const BETWEEN: [Between; 64] = [
    Here("a"),
    Here("b"),
    Here("c"),
    Here("d"),
    Here("e"),
    Here("m"),
    Here("main"),
    There("a"),
    There("b"),
    There("e"),
    There("t"),
    There("w"),
    There("main"),
    Rewound("a"),
    Rewound("b"),
    Rewound("w"),
    Pushed("b"),
    Both("a"),
    Both("b"),
    Both("w"),
    Amended("b"),
    Amended("c"),
    Amended("d"),
    Amended("e"),
    Rewritten("a"),
    Rewritten("b"),
    Rewritten("w"),
    Fetched,
    Titled("a"),
    Titled("b"),
    Titled("t"),
    Titled("w"),
    Goes("a", "t"),
    Goes("b", "main"),
    Goes("t", "a"),
    Goes("w", "a"),
    Built("a", "Failed"),
    Built("b", "Failed"),
    Built("b", "Running"),
    Built("w", "Passed"),
    OnTop,
    Opened,
    Ended("a", "Declined"),
    Ended("b", "Merged"),
    Ended("b", "Declined"),
    Stacked("b"),
    Stacked("d"),
    Worded,
    Chat,
    Answered,
    Edited,
    Held,
    Unheld,
    Another,
    Elsewhere,
    Pack,
    Crash,
    SetUp,
    TeamClaude,
    TeamGone,
    Uploads,
    Republished,
    Refiled,
    Revised,
];

impl Between {
    /// The branch it is about, if it is about one.
    fn of(self) -> Option<&'static str> {
        match self {
            Here(b)
            | There(b)
            | Pushed(b)
            | Rewound(b)
            | Both(b)
            | Amended(b)
            | Rewritten(b)
            | Titled(b)
            | Goes(b, _)
            | Built(b, _)
            | Ended(b, _)
            | Stacked(b) => Some(b),
            OnTop => Some("b"),
            Opened | Worded => Some("d"),
            Chat | Answered | Edited => Some("a"),
            Held | Unheld => Some("t"),
            Fetched | Another | Elsewhere | Pack | Crash | SetUp | TeamClaude | TeamGone | Refiled
            | Republished | Revised | Uploads | Cloned => None,
        }
    }
}

fn happens(w: &mut World, what: Between) {
    let n = w.n;
    w.n += 1;
    match what {
        // `push --all` has no `e`.
        Here(b) if w.git(&["branch", "--list", b]).is_empty() => {}
        Here(b) => w.here(b),
        There(b) | Rewound(b) if w.on_origin(&["branch", "--list", b]).is_empty() => {}
        There(b) => w.there(b),
        // With nothing of its own left there is nothing to take off.
        Rewound(b) if w.on_origin(&["rev-list", &format!("main..{b}")]).is_empty() => {}
        Rewound(b) => {
            drop(w.on_origin(&["update-ref", &format!("refs/heads/{b}"), &format!("{b}^")]));
        }
        Pushed(b) => drop(w.git(&["push", "-q", "-f", "origin", b])),
        Both(b) => {
            w.here(b);
            w.git(&["push", "-q", "-f", "origin", b]);
        }
        Amended(b) if w.git(&["branch", "--list", b]).is_empty() => {}
        Amended(b) | Rewritten(b) => {
            let was = w.on();
            w.go(b);
            let file = format!("again-{n}.txt");
            std::fs::write(w.work().join(&file), "").unwrap();
            w.git(&["add", &file]);
            w.git(&["commit", "-q", "--amend", "--no-edit"]);
            if what == Rewritten(b) {
                w.run(&["restack"]);
                for up in ["a", "b", "c", "w"] {
                    if !w.on_origin(&["branch", "--list", up]).is_empty() {
                        w.git(&["push", "-q", "-f", "origin", up]);
                    }
                }
            }
            w.go(&was);
        }
        Fetched => drop(w.git(&["fetch", "-q", "origin"])),
        Titled(b) => w.pr(b).title.push_str(" better"),
        Goes(b, into) => w.pr(b).into = into.into(),
        // What waits for its build has been merged by the host itself by then.
        Built(b, "Passed") if w.pr(b).waits => {
            happens(w, Ended(b, "Merged"));
            w.pr(b).waits = false;
        }
        Built(b, how) => w.pr(b).build = how,
        OnTop | Opened => {
            let (b, into) = if what == OnTop { ("c", "b") } else { ("d", "main") };
            if !w.has(b) {
                w.git(&["push", "-q", "origin", b]);
                w.open(b, into);
            }
        }
        Ended(b, how) => {
            let there = w.on_origin(&["for-each-ref", "--format=%(objectname)", &format!("refs/heads/{b}")]);
            let head = if there.is_empty() { w.git(&["rev-parse", b]) } else { there };
            let pr = w.pr(b);
            (pr.state, pr.head) = (how, Some(head));
        }
        Stacked(b) => {
            let (name, was) = (format!("on-{b}-{n}"), w.on());
            w.git(&["checkout", "-q", "-b", &name, b]);
            w.here(&name);
            w.ok(&["track", b]);
            w.go(&was);
        }
        Worded => {
            let was = w.on();
            w.go("d");
            w.put();
            let open = w.prs.iter().any(|p| p.branch == "d" && p.state == "Open");
            let ran = w.run(&["track", "main", "--title", &format!("Says it {n}")]);
            assert_eq!((ran.code != 0, ran.err.contains("d is open as #")), (open, open), "{ran:?}");
            w.go(&was);
        }
        Chat => w.said.push(("a", Some("Teammate Two"), "By the way".into(), None)),
        Answered => w.said.push(("a", Some("Teammate Two"), "Agreed".into(), Some(1))),
        Edited => w.said[0].2.push_str("\nand second"),
        Held if w.held.is_empty() => w.held.push("New".into()),
        // Not the first line, which is easy to show.
        Held => w.held[0].push_str("\nAnd when?"),
        Unheld => w.held.clear(),
        Another => w.ok(&["create", &format!("y{n}")]),
        Elsewhere => {
            w.on_origin(&["branch", &format!("x{n}"), "main"]);
            w.git(&["tag", &format!("v{n}")]);
        }
        Pack => {
            let file = w.pack().join("highlights.scm");
            let was = std::fs::read_to_string(&file).unwrap();
            std::fs::write(file, format!("{was}\n; {n}\n")).unwrap();
        }
        Crash => w.crash(),
        SetUp => w.yes(&["setup", "apply", "push=draft", "--agent", "codex"]),
        TeamClaude => std::fs::write(w.work().join("CLAUDE.md"), format!("# Team {n}\n")).unwrap(),
        TeamGone => drop(std::fs::remove_file(w.work().join(format!(".{ID}/workflow.toml")))),
        Uploads => w.uploads(Some(&format!("~/bin/up{n}"))),
        Refiled => std::fs::write(w.artifact_file(), format!("Faster still {n}")).unwrap(),
        Republished => {
            if let Some(c) = w.said.iter_mut().find(|c| c.2.contains("artifact `Perf`")) {
                c.2 = artifact(&format!("Faster by a half {n}"));
            }
        }
        Cloned => {
            drop(w.git(&["remote", "set-url", "origin", &URL.replace("widgets", &format!("other{n}"))]));
        }
        Revised => {
            if let Some(a) = w.shared.first_mut() {
                a.3 = format!("Her notes, again {n}");
            }
        }
    }
}

// ---- the law

/// A plan's text without what is printed beside it: how long ago, and the number and the minute a
/// report was given.
fn said(text: &str) -> String {
    let ago = regex::Regex::new(r"(?m)^  \((now|just now|[^()\n]* ago)\)\n").unwrap();
    let made = regex::Regex::new(r"(?m)^(id|at)  +\S+\n").unwrap();
    made.replace_all(&ago.replace_all(text, ""), "").into_owned()
}

/// `then` was printed with `code` and `now` is what is printed when it is asked again without one,
/// if it asks; `ran` was given `code`, and `moved` is whether anything is another way after it.
/// `unseen` is whether origin has what this repository has not heard of: a plan of what is here is the
/// same one, and the command's own lease may refuse. Whether it acted.
fn judge(
    then: &Ran,
    now: Option<&Ran>,
    ran: &Ran,
    code: &str,
    (moved, unseen): (bool, bool),
) -> Result<bool, String> {
    let is = |ok: bool, what: &str| if ok { Ok(()) } else { Err(what.to_string()) };
    let now = now.filter(|n| n.code == 3);
    if let Some(now) = now.filter(|n| said(&then.out) == said(&n.out)) {
        is(said(&ran.out).starts_with(&said(&now.out)), "it did not print what it did first")?;
        if unseen && ran.code == 1 && ran.err.contains("error: ") {
            return Ok(moved);
        }
        is(moved, "the plan is the one that was shown, and nothing was done")?;
        is(ran.code == 0, "it did not get to its end")?;
        return Ok(true);
    }
    is(!moved, "a plan nobody saw was carried out")?;
    is(ran.code != 0, "nothing was done, and it ends as if it was")?;
    if let Some(now) = now {
        is(ran.code == 3, "there is a plan to agree to, and it does not end with 3")?;
        is(said(&ran.out) == said(&now.out), "the plan as it is now was not printed")?;
        is(ran.gave().is_some_and(|c| c != code), "it gave no code for the plan as it is now")?;
    }
    Ok(false)
}

/// Whether the branches a push's plan calls rewritten are those that were.
fn judge_push(plan: &str, rewritten: &[String]) -> Result<(), String> {
    let line = plan.lines().find_map(|l| l.strip_prefix("  Force push: "));
    let names = line.and_then(|l| l.split_once(" is rewritten").or(l.split_once(" are rewritten")));
    let mut names: Vec<&str> =
        names.map(|(b, _)| b.trim_start_matches("origin/").split(", ").collect()).unwrap_or_default();
    names.sort();
    match names == rewritten {
        true => Ok(()),
        false => Err(format!("{names:?} were to be rewritten, and {rewritten:?} were")),
    }
}

impl World {
    fn there_now(&self) -> Vec<(String, String)> {
        let all = self.on_origin(&["for-each-ref", "--format=%(refname:short) %(objectname)", "refs/heads"]);
        all.lines().filter_map(|l| l.split_once(' ')).map(|(b, at)| (b.into(), at.into())).collect()
    }

    /// The branches that lost a commit on origin since it had `before`, by name.
    fn rewritten(&self, before: &[(String, String)]) -> Vec<String> {
        let now = self.there_now();
        let lost = |(b, was): &&(String, String)| {
            let at = now.iter().find(|(n, _)| n == b).map(|(_, at)| at);
            at.is_some_and(|at| !self.on_origin(&["rev-list", &format!("{at}..{was}")]).is_empty())
        };
        before.iter().filter(lost).map(|(b, _)| b.clone()).collect()
    }

    /// What `args` prints now when nobody has said yes. `None` where it needs no yes now and went ahead:
    /// there is no plan to compare with.
    fn now(&self, args: &[&str]) -> Option<Ran> {
        let (ran, asked) = self.untold(args);
        asked.then_some(ran)
    }

    /// The same, with the world as it was afterwards, and whether it left everything as it was.
    fn untold(&self, args: &[&str]) -> (Ran, bool) {
        let (at, aside) = (self.tmp.path(), tempfile::tempdir().unwrap());
        copy(at, aside.path());
        let before = self.kept();
        let ran = self.run(args);
        let asked = self.kept() == before;
        for f in std::fs::read_dir(at).unwrap().flatten() {
            match f.path().is_dir() {
                true => std::fs::remove_dir_all(f.path()).unwrap(),
                false => std::fs::remove_file(f.path()).unwrap(),
            }
        }
        copy(aside.path(), at);
        (ran, asked)
    }
}

/// Run `ask`, let `between` happen, and come back with the code `rounds` times. Whether it acted the
/// first time.
fn follows(ask: &Asks, between: &[Between], rounds: usize) -> Result<bool, String> {
    let mut w = World::new();
    (ask.ready)(&mut w);
    let args = ask.args(&w);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let trouble = |why: &str, runs: &[&Ran]| {
        let runs: String =
            runs.iter().map(|r| format!("\n[ends with {}]\n{}{}", r.code, r.out, r.err)).collect();
        format!("`{}` after {between:?}: {why}{runs}", ask.typed)
    };
    w.put();
    let before = w.kept();
    let then = w.run(&args);
    let (3, true, Some(code)) = (then.code, w.kept() == before, then.gave()) else {
        return Err(trouble("the first run did not stop at its plan, with a code", &[&then]));
    };
    for b in between {
        happens(&mut w, *b);
    }
    w.put();
    let yes = format!("--yes={code}");
    let unseen = between.iter().any(|b| matches!(b, There(_) | Rewound(_)));
    let mut first = None;
    for _ in 0..rounds {
        let now = w.now(&args);
        let (before, there) = (w.kept(), w.there_now());
        let ran = w.run(&[&args[..], &[&yes]].concat());
        let acted = judge(&then, now.as_ref(), &ran, &code, (w.kept() != before, unseen)).map_err(|why| {
            let all: Vec<&Ran> = [Some(&then), now.as_ref(), Some(&ran)].into_iter().flatten().collect();
            trouble(&why, &all)
        })?;
        if acted && ran.code == 0 && ask.command == "push" && !args.contains(&"--over") {
            judge_push(&then.out, &w.rewritten(&there)).map_err(|why| trouble(&why, &[&then, &ran]))?;
        }
        first.get_or_insert(acted);
    }
    Ok(first.unwrap_or_default())
}

/// Each of these, a few at a time: a case is a repository and a dozen runs.
fn each<T: Sync>(all: &[T], one: impl Fn(&T) -> Result<(), String> + Sync) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (next, failed) = (AtomicUsize::new(0), std::sync::Mutex::new(Vec::new()));
    let threads = std::thread::available_parallelism().map_or(4, |n| (n.get() / 2).clamp(2, 12));
    std::thread::scope(|s| {
        for _ in 0..threads {
            murdock_core::work::spawn_scoped(s, "oracle_cli_yes", || {
                while let Some(t) = all.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(why) = one(t) {
                        failed.lock().unwrap().push(why);
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap();
    assert!(failed.is_empty(), "{} of {}\n\n{}", failed.len(), all.len(), failed.join("\n\n====\n"));
}

/// For each command, what makes its plan another one.
const CHANGES: [(&str, &[Between]); 38] = [
    (
        "merge b",
        &[
            Both("a"),
            Both("b"),
            There("a"),
            Rewritten("a"),
            Rewritten("b"),
            OnTop,
            Built("a", "Failed"),
            Built("b", "Failed"),
            Goes("b", "main"),
        ],
    ),
    (
        "fold",
        &[
            Here("b"),
            Here("c"),
            There("a"),
            There("b"),
            Rewound("b"),
            Amended("b"),
            Amended("c"),
            Stacked("b"),
            Ended("b", "Declined"),
            Goes("b", "main"),
        ],
    ),
    ("fold -m One", &[Pushed("b"), Here("b")]),
    ("land d", &[Here("d"), Amended("d"), Here("main")]),
    ("delete d", &[Here("d"), Amended("d"), Stacked("d")]),
    (
        "rename a a2 --replace-pr",
        &[Here("a"), Titled("a"), Goes("a", "t"), Goes("t", "a"), Ended("a", "Declined"), Stacked("a")],
    ),
    ("clean-up", &[Here("m"), Ended("b", "Declined")]),
    ("push", &[Here("d"), Amended("d"), Worded, Opened]),
    ("push --all", &[Here("c"), Here("d"), Amended("c"), Amended("d"), Worded, OnTop]),
    ("push --all --draft", &[Here("b"), Here("d"), Amended("b"), Rewound("b")]),
    ("push --over e", &[Here("e"), Amended("e"), There("e")]),
    ("push a", &[Here("b"), Amended("b"), There("b")]),
    ("push --draft", &[Here("b"), Amended("a"), There("a")]),
    ("push --over b", &[Here("b"), Amended("b"), There("b")]),
    ("push a --draft", &[Here("b"), Amended("b")]),
    (
        "decline 1",
        &[
            There("a"),
            Rewritten("a"),
            Goes("a", "t"),
            Titled("a"),
            Goes("b", "main"),
            Titled("b"),
            Ended("b", "Declined"),
        ],
    ),
    ("decline 1 --alone", &[There("a"), Goes("a", "t"), Goes("b", "main")]),
    ("pr 5 auto-merge HEAD --into main", &[Goes("w", "a"), There("w"), Rewritten("w")]),
    ("pr 5 auto-merge cancel", &[There("w"), Rewritten("w"), Goes("w", "a"), Titled("w")]),
    ("pr 1 comment 1501 delete", &[Edited, Answered]),
    ("pr 4 approve", &[Held, Unheld, There("t")]),
    ("pr 4 request-changes", &[Held, Unheld, There("t")]),
    ("pr 4 send-review", &[Held, Unheld, There("t")]),
    ("pr 6 draft off", &[Ended("d", "Declined")]),
    ("undo UNDO", &[Here("z")]),
    ("packs install PACK", &[Pack]),
    ("packs allow", &[Cloned]),
    ("feedback It is slow", &[]),
    ("feedback --crash", &[Crash]),
    ("setup apply push=draft --agent claude", &[SetUp]),
    ("setup clear", &[SetUp]),
    ("setup share", &[TeamClaude]),
    ("setup unshare", &[TeamGone]),
    ("media set pics UPLOADS", &[Uploads]),
    ("media clear pics", &[Uploads]),
    ("artifact remove Perf 1", &[Republished]),
    ("artifact add ARTIFACT --name Perf 1", &[Republished, Refiled]),
    ("artifact add ARTIFACT --name Notes 1", &[Revised, Refiled]),
];

fn changes(a: &Asks) -> &'static [Between] {
    CHANGES.iter().find(|(typed, _)| *typed == a.typed).expect("in both lists").1
}

/// Whatever may happen to the branches it acts on, which are those that something in `CHANGES` is about.
fn near(a: &Asks) -> Vec<Between> {
    let known = changes(a);
    let acts_on =
        |b: &Between| known.contains(b) || b.of().is_some_and(|b| known.iter().any(|k| k.of() == Some(b)));
    BETWEEN.into_iter().filter(acts_on).collect()
}

/// The pairs a command gets that little comes near.
const AT_LEAST: usize = 5;

/// A command with one thing that comes near it, each such pair as often as another, and up to two things more.
fn case() -> impl Strategy<Value = (usize, Vec<Between>, usize)> {
    let all = || prop::sample::select(&BETWEEN[..]);
    let pairs: Vec<(usize, Option<Between>)> = (0..ASKS.len())
        .flat_map(|i| {
            let near = near(&ASKS[i]);
            let any = (near.len()..AT_LEAST).map(|_| None);
            near.into_iter().map(Some).chain(any).map(move |b| (i, b)).collect::<Vec<_>>()
        })
        .collect();
    prop::sample::select(pairs).prop_flat_map(move |(ask, first)| {
        let near = Some(near(&ASKS[ask])).filter(|near| !near.is_empty()).unwrap_or(BETWEEN.to_vec());
        let more = prop::collection::vec(
            prop_oneof![3 => prop::sample::select(near), 1 => all()],
            usize::from(first.is_none())..3,
        );
        let between = more.prop_map(move |more| first.into_iter().chain(more).collect());
        (Just(ask), between, 1..3usize)
    })
}

#[test]
fn a_plan_that_is_still_the_same_is_carried_out() {
    each(&ASKS, |a| match follows(a, &[], 2)? {
        true => Ok(()),
        false => Err(format!("`{}`: the world gives it nothing to do", a.typed)),
    });
}

#[test]
fn a_plan_that_is_another_one_is_shown_and_not_carried_out() {
    let all: Vec<(&Asks, Between)> =
        ASKS.iter().flat_map(|a| changes(a).iter().map(move |b| (a, *b))).collect();
    each(&all, |(a, b)| match follows(a, &[*b], 1)? {
        false => Ok(()),
        true => Err(format!("`{}` after {b:?}: the plan does not say so", a.typed)),
    });
}

/// The run without a yes had fetched on its way to the plan and the one with it had not, and one line went by
/// what was fetched last.
#[test]
fn a_plan_reads_the_same_whatever_was_fetched() {
    let ask = ASKS.iter().find(|a| a.typed == "push --draft").unwrap();
    assert_eq!(follows(ask, &[Amended("b"), Rewound("b")], 1), Ok(false));
}

/// A code nobody was given is a yes to nothing.
#[test]
fn a_code_that_was_made_up_is_no_yes() {
    each(&ASKS, |a| {
        let mut w = World::new();
        (a.ready)(&mut w);
        w.put();
        let args = a.args(&w);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let before = w.kept();
        let then = w.run(&args);
        for made_up in ["--yes=00000000", "--yes=0badc0de", "--yes=", "--yes=yes", "--yes=ABCDEF12"] {
            let ran = w.run(&[&args[..], &[made_up]].concat());
            let says = ran.code == 3 && said(&ran.out) == said(&then.out) && ran.gave() == then.gave();
            let like_one = made_up.len() == "--yes=00000000".len() && made_up.to_lowercase() == made_up;
            if w.kept() != before || ran.code == 0 || (like_one && !says) {
                return Err(format!("`{}` {made_up}: {ran:?}", a.typed));
            }
        }
        // As two words it is not a yes to whatever there is, not even the right one.
        let code = then.gave().expect("a code").to_string();
        for yes in ["--yes", "-y"] {
            let ran = w.run(&[&args[..], &[yes, &code]].concat());
            if w.kept() != before || ran.code != 2 {
                return Err(format!("`{}` {yes} {code}: {ran:?}", a.typed));
            }
        }
        Ok(())
    });
}

/// A code is a yes to nothing where there is no plan.
#[test]
fn a_code_for_a_command_with_no_plan_runs_nothing() {
    let w = World::new();
    w.put();
    let before = w.kept();
    for verb in [&["1501", "resolve"][..], &["1501", "reopen"], &["1501", "edit", "No"], &["add", "No"]] {
        let ran = w.run(&[&["pr", "1", "comment"], verb, &["--yes=1a2b3c4d"]].concat());
        assert!(w.kept() == before && ran.code == 2, "{verb:?}: {ran:?}");
    }
}

/// Feedback with the log: every run writes to it, and the one that was shown is the one that goes.
#[test]
fn the_log_that_was_shown_is_the_one_that_leaves() {
    let w = World::new();
    w.put();
    let args = ["feedback", "It is slow", "--log"];
    let then = w.run(&args);
    let yes = format!("--yes={}", then.gave().expect("a code"));
    w.ok(&["status"]);
    let ran = w.run(&["feedback", "It is slower", "--log", &yes]);
    assert_eq!(ran.code, 3, "other words are another report: {ran:?}");
    let shown = w.run(&args);
    w.ok(&["status"]);
    let yes = format!("--yes={}", shown.gave().expect("a code"));
    let ran = w.run(&[&args[..], &[&yes]].concat());
    assert_eq!(ran.code, 0, "{ran:?}");
    assert!(ran.out.starts_with(&shown.out), "what left is not what was shown");
    let sent = std::fs::read_dir(w.data().join("reports/outbox")).unwrap().flatten().next().unwrap();
    let sent: Value = serde_json::from_slice(&std::fs::read(sent.path()).unwrap()).unwrap();
    assert!(shown.out.contains(sent["log"].as_str().unwrap().trim()), "{sent}");
    assert_eq!(w.run(&[&args[..], &[&yes]].concat()).code, 3, "it was sent already");
}

/// `undo` alone shows the newest and takes no yes for it: what is newest may be another agent's by then.
/// With its id it is the one that was shown, whatever was done since.
#[test]
fn an_undo_is_of_what_its_id_names() {
    let w = World::new();
    w.ok(&["create", "z"]);
    let first = w.newest();
    let before = w.kept();
    let alone = w.run(&["undo"]);
    let (code, names) = (alone.gave().expect("a code"), alone.err.contains(&format!("undo {first} --yes=")));
    assert!(alone.code == 3 && names && w.kept() == before, "{alone:?}");
    for args in
        [&["undo", "--yes"][..], &["undo", &format!("--yes={code}")], &["undo", &first, "u1", "--yes"]]
    {
        let ran = w.run(args);
        assert!(ran.code == 2 && w.kept() == before, "{args:?}: {ran:?}");
    }
    let none = w.run(&["undo", "u99", "--yes"]);
    assert!(none.code == 1 && w.kept() == before, "{none:?}");
    w.ok(&["rename", "d", "d2"]);
    assert_ne!(w.newest(), first);
    let ran = w.run(&["undo", &first, &format!("--yes={code}")]);
    assert_eq!(ran.code, 0, "{ran:?}");
    assert!(w.git(&["branch", "--list", "z"]).is_empty(), "another one was undone");
}

/// A yes that shows no code moves nobody else's pull request. `--alone` asks for no such thing.
#[test]
fn a_bare_yes_moves_no_teammates_onto_another() {
    let mut w = World::new();
    w.pr("b").author = Some("Teammate One");
    w.put();
    let before = w.kept();
    let ran = w.run(&["decline", "1", "--yes"]);
    assert_eq!((ran.code, w.kept() == before), (3, true), "{ran:?}");
    assert!(ran.out.contains("Teammate One's #2 "), "{ran:?}");
    assert_eq!(w.run(&["decline", "1", "--alone", "--yes"]).code, 0);
    assert_ne!(w.kept(), before);
}

/// Not decided yet (`docs/oracle.md`, Open), and kept as it was: without a code, it is a yes to
/// whatever the plan is by then.
#[test]
fn a_bare_yes_is_a_yes_to_the_plan_as_it_is_now() {
    let mut w = World::new();
    w.put();
    assert_eq!(w.run(&["decline", "1"]).code, 3);
    happens(&mut w, Goes("a", "t"));
    w.put();
    let before = w.kept();
    assert_eq!(w.run(&["decline", "1", "--yes"]).code, 0);
    assert_ne!(w.kept(), before);
}

/// Even a bare yes lets the host merge only into the branch that was named with the commit.
#[test]
fn a_bare_yes_sets_no_merge_into_another_branch() {
    let mut w = World::new();
    w.rules = true;
    w.put();
    let head = w.read.clone();
    let before = w.kept();
    let unnamed = w.run(&["pr", "5", "auto-merge", &head, "--yes"]);
    assert!(unnamed.code != 0 && unnamed.err.contains("--into BRANCH"), "{unnamed:?}");
    happens(&mut w, Goes("w", "a"));
    w.put();
    let named = ["pr", "5", "auto-merge", &head, "--into", "main", "--yes"];
    let moved = w.run(&named);
    assert!(moved.code != 0 && moved.err.contains("goes into a now, not main"), "{moved:?}");
    assert_eq!(w.kept(), before);
    happens(&mut w, Goes("w", "main"));
    w.put();
    assert_eq!(w.run(&named).code, 0);
    assert_ne!(w.kept(), before);
}

// ---- sync, which does what needs no yes and asks for each thing that does

impl World {
    /// The run, the codes it gives, and the pull requests it changed on the host.
    fn sync(&self, yes: &[&str]) -> (Ran, Vec<String>, Vec<u64>) {
        self.put();
        let asked = self.tmp.path().join("asked");
        let _ = std::fs::remove_file(&asked);
        let ran = self.run(&[&["sync"], yes].concat());
        let all = |re: &str| -> Vec<String> {
            let re = regex::Regex::new(re).unwrap();
            re.captures_iter(&ran.out).map(|c| c[1].to_string()).collect()
        };
        let codes = all(&format!(r"(?m)^  {} sync (--yes=[0-9a-f]{{8}})$", murdock_core::brand::CLI));
        let did = all(r"(?m)^#(\d+) \S+: de(?:stination|clined)");
        let wrote = std::fs::read_to_string(asked).unwrap_or_default();
        assert_eq!(wrote.lines().count(), did.len(), "it says all it did: {ran:?} {wrote}");
        (ran, codes, did.iter().map(|n| n.parse().unwrap()).collect())
    }

    /// `merged` has merged, and `a` under it too when that is `b`. On it sit another branch and `t`,
    /// each a teammate's, and `d`, which is mine.
    fn three_on(merged: &'static str) -> World {
        let mut w = World::new();
        w.git(&["fetch", "-q", "origin"]);
        w.git(&["branch", "-q", "t", "origin/t"]);
        happens(&mut w, Opened);
        let other = if merged == "a" { "b" } else { "w" };
        for (b, author) in [(other, Some("Teammate One")), ("t", Some("Teammate Two")), ("d", None)] {
            w.pr(b).author = author;
            w.pr(b).into = merged.into();
            w.go(b);
            w.ok(&["track", merged]);
        }
        w.go("main");
        for b in ["a", "b"].iter().take_while(|b| **b <= merged) {
            let mate = ["-c", "user.name=Mate", "-c", "user.email=mate@example.com"];
            let commit = ["commit-tree", &format!("{b}^{{tree}}"), "-p", "main", "-m", "Squashed"];
            let squashed = w.on_origin(&[&mate[..], &commit].concat());
            w.on_origin(&["update-ref", "refs/heads/main", &squashed]);
            happens(&mut w, Ended(b, "Merged"));
        }
        w
    }
}

#[test]
fn a_sync_does_the_rest_and_gives_each_thing_it_leaves_a_code_of_its_own() {
    let mut w = World::three_on("a");
    let (ran, codes, did) = w.sync(&[]);
    assert_eq!((ran.code, codes.len(), &did[..]), (0, 2, &[6][..]), "{ran:?}");
    assert!(ran.out.contains("Teammate One's #2") && ran.out.contains("Teammate Two's #4"), "{ran:?}");
    let both = World::three_on("a").sync(&[&codes[1], &codes[0]]);
    assert_eq!((both.0.code, both.1.len(), both.2.len()), (0, 0, 3), "{both:?}");
    w.pr("d").into = "main".into();
    let (one, left, did) = w.sync(&[&codes[0]]);
    assert_eq!((one.code, &left[..], did.len()), (0, &codes[1..], 1), "{one:?}");

    // Somebody did that one: it is not asked again.
    w.pr(if did == [2] { "b" } else { "t" }).into = "main".into();
    let (gone, left, did) = w.sync(&[&codes[0]]);
    assert_eq!((gone.code, &left[..], did.len()), (1, &codes[1..], 0), "{gone:?}");
    // A code of nothing is no yes to what there is.
    let (made_up, left, did) = w.sync(&["--yes=0badc0de"]);
    assert_eq!((made_up.code, &left[..], did.len()), (1, &codes[1..], 0), "{made_up:?}");
    (w.pr("b").into, w.pr("t").into) = ("main".into(), "main".into());
    let (gone, left, did) = w.sync(&[&codes[0], &codes[1]]);
    assert_eq!((gone.code, left.len(), did.len()), (0, 0, 0), "{gone:?}");
    assert!(gone.out.contains("nothing waits for that yes any more"), "{gone:?}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_sync_at_a_terminal_asks_for_each_thing_by_itself() {
    let w = World::three_on("a");
    w.put();
    let typed = w.tmp.path().join("typed");
    std::fs::write(&typed, "n\ny\n").unwrap();
    let bin = format!("{} sync", env!("CARGO_BIN_EXE_murdock"));
    let ran = w.typed("script", &["-qec", &bin, "/dev/null"], std::fs::File::open(typed).unwrap().into());
    let count = |of: &str| ran.out.matches(of).count();
    assert_eq!((ran.code, count("[y/N]"), count("left as it is: ")), (0, 2, 1), "{ran:?}");
    assert_eq!(count(": destination a → main"), 2, "mine, and the one that got a yes: {ran:?}");
}

/// Trunk holds `a` whole, and a teammate's goes there: clean up says that it touches nothing on the host.
#[test]
fn a_clean_up_leaves_what_a_teammates_goes_to() {
    let mut w = World::new();
    w.on_origin(&["update-ref", "refs/heads/main", "a"]);
    w.git(&["fetch", "-q", "origin"]);
    happens(&mut w, Ended("a", "Merged"));
    w.pr("b").author = Some("Teammate One");
    let goes = [("Merged", 1), ("Declined", 0)];
    for (state, offers) in goes {
        w.pr("a").state = state;
        w.put();
        let asked = w.run(&["clean-up"]);
        assert!(asked.out.contains("Teammate One's #2 still goes there"), "{asked:?}");
        assert_eq!(asked.out.matches(" sync` offers to move it").count(), offers, "{asked:?}");
        assert!(asked.out.contains("the branch m") && !asked.out.contains("the branch a"), "{asked:?}");
    }
    let ran = w.run(&["clean-up", "--yes"]);
    assert!(ran.code == 0 && !w.tmp.path().join("asked").exists(), "{ran:?}");
    assert!(!w.git(&["branch", "--list", "a"]).is_empty() && w.git(&["branch", "--list", "m"]).is_empty());
    let again = w.run(&["clean-up"]);
    assert!(again.out.contains("still goes there") && again.out.contains("nothing to clean up"), "{again:?}");
}

/// `b` landed over `a` on trunk, so that `a`, with nothing left to merge, is closed on a yes.
#[test]
fn a_yes_to_close_is_to_that_pull_request_where_it_went() {
    for (change, again) in [
        (None, 0),
        (Some(Goes("a", "t")), 0),
        (Some(Chat), 1),
        (Some(Rewritten("a")), 0),
        (Some(Ended("a", "Declined")), 0),
    ] {
        let mut w = World::new();
        happens(&mut w, Goes("b", "main"));
        happens(&mut w, Ended("b", "Merged"));
        let (ran, codes, did) = w.sync(&[]);
        assert_eq!((ran.code, codes.len(), did.len()), (0, 1, 0), "{ran:?}");
        assert!(
            ran.out.contains("#1 into main is still open, but its commits landed with #2 into main"),
            "{ran:?}"
        );
        if let Some(change) = change {
            happens(&mut w, change);
        }
        let (then, left, did) = w.sync(&[&codes[0]]);
        let done = usize::from(change.is_none());
        assert_eq!((did.len(), left.len()), (done, again), "{change:?}: {then:?}");
        assert!(left != codes && then.code == again as i32, "{change:?}: {then:?}");
    }
}

/// What changes the pull requests that a sync asks about.
const ABOUT_A_SYNC: [Between; 7] =
    [Chat, Answered, There("a"), Rewound("a"), Goes("a", "t"), Goes("b", "main"), Ended("a", "Declined")];

/// What a sync that is told nothing does, and for each pull request it leaves the code it gives and what it asks.
fn left(w: &World) -> (Vec<u64>, Vec<(u64, String, String)>) {
    let (ran, _) = w.untold(&["sync"]);
    let each = |re: &str| regex::Regex::new(re).unwrap();
    let did = each(r"(?m)^#(\d+) \S+: de(?:stination|clined)");
    let left = each(r"(?m)^([^\n]*?#(\d+)[^\n]*\?)\n  \S+ sync (--yes=[0-9a-f]{8})");
    let id = |n: &str| n.parse::<u64>().unwrap();
    (
        did.captures_iter(&ran.out).map(|c| id(&c[1])).collect(),
        left.captures_iter(&ran.out).map(|c| (id(&c[2]), c[3].to_string(), c[1].to_string())).collect(),
    )
}

/// Law: a code does what it was given for, as long as a sync still gives that code, and otherwise nothing that
/// a sync does not do by itself, but for mine that follow what it did.
fn a_code_does_its_own(merged: &'static str, which: usize, between: &[Between]) -> Result<bool, String> {
    let over = merged == "over a";
    let mut w = if over { World::new() } else { World::three_on(merged) };
    if over {
        happens(&mut w, Goes("b", "main"));
        happens(&mut w, Ended("b", "Merged"));
    }
    w.put();
    let (_, codes) = left(&w);
    let (pr, code, asked) = codes[which % codes.len()].clone();
    let facts = |w: &World| {
        let p = &w.prs[pr as usize - 1];
        let said = over.then(|| w.said.iter().filter(|c| c.0 == p.branch).count());
        (p.into.clone(), p.author, p.state, said)
    };
    let was = facts(&w);
    between.iter().for_each(|b| happens(&mut w, *b));
    w.put();
    let (alone, now) = left(&w);
    let (ran, _, did) = w.sync(&[&code]);
    let is_mine = |id: &u64| w.prs[*id as usize - 1].author.is_none();
    let good = now.iter().any(|(of, c, _)| (*of, c) == (pr, &code));
    if let Some((_, other, asks)) =
        now.iter().find(|(of, ..)| *of == pr).filter(|n| (n.1 == code) != (n.2 == asked))
    {
        return Err(format!(
            "after {between:?} #{pr} is {code} then and {other} now, and says {asked:?}, {asks:?}"
        ));
    }
    if good && facts(&w) != was {
        return Err(format!("{code} for #{pr} is the same after {between:?}"));
    }
    let mut more = did.iter().filter(|id| !alone.contains(id));
    // The sync itself fetched what somebody added to `a`, and no longer reads it as landed. It says so.
    let grew = between.iter().position(|b| matches!(b, There("a")));
    let ended = between.iter().rposition(|b| matches!(b, Ended("a", "Declined")));
    let unsure = merged == "a" && grew.zip(ended).is_some_and(|(grew, ended)| grew < ended);
    if unsure && good && !did.contains(&pr) {
        let says = ran.out.contains(&format!("#{pr} ")) && ran.out.contains("agreed to and not done");
        return match ran.code == 1 && says && did.iter().all(is_mine) {
            true => Ok(false),
            false => Err(format!("{code} for #{pr} was taken and not done after {between:?}: {ran:?}")),
        };
    }
    let closes = |id: &u64| ran.out.contains(&format!("#{id} ")) && ran.out.contains(": declined");
    match did.contains(&pr) == (good || alone.contains(&pr))
        && more.all(|id| (good && *id == pr) || (is_mine(id) && !closes(id)))
    {
        true => Ok(good),
        false => Err(format!("{code} for #{pr} after {between:?}: alone {alone:?}, now {now:?}: {ran:?}")),
    }
}

#[test]
fn a_code_of_a_sync_that_nothing_changed_does_its_own() {
    for (merged, which) in [("over a", 0), ("a", 0), ("a", 1), ("b", 0)] {
        assert_eq!(a_code_does_its_own(merged, which, &[]), Ok(true));
    }
}

/// A copy of it costs a checkout for each worktree, and one of a shallow clone is broken.
#[test]
fn a_sync_makes_no_copy_of_the_repository() {
    let mut w = World::new();
    std::fs::remove_dir_all(w.work()).unwrap();
    (0..3).for_each(|_| w.there("main"));
    let work = w.work().display().to_string();
    git_in(w.tmp.path(), &w.home(), &["clone", "-q", "--depth", "2", "--no-single-branch", URL, &work]);
    for (b, on) in [("x", "main"), ("y", "x")] {
        w.git(&["checkout", "-q", "-b", b, on]);
        w.here(b);
        w.ok(&["track", on]);
        w.git(&["push", "-q", "origin", b]);
        w.open(b, on);
    }
    happens(&mut w, Ended("x", "Merged"));
    w.put();
    let nowhere = format!("TMPDIR={}", w.tmp.path().join("nowhere").display());
    let ran = w.typed("env", &[&nowhere, env!("CARGO_BIN_EXE_murdock"), "sync"], Stdio::null());
    assert!(ran.code == 0 && ran.out.contains("#7 y: destination x → main"), "{ran:?}");
}

/// Every command with a `--yes` in the table is judged here or named in `APART`, and every plan that
/// is asked is one of theirs.
#[test]
fn every_command_that_asks_is_judged() {
    fn walk(commands: &Value, out: &mut Vec<String>) {
        for c in commands.as_array().into_iter().flatten() {
            let mut flags = c["flags"].as_array().into_iter().flatten();
            if flags.any(|f| f["names"][0] == "--yes" && f["takes"] == "=CODE") {
                let words = c["command"].as_str().unwrap().split(' ').skip(1).filter(|w| *w != "PR");
                out.push(words.collect::<Vec<_>>().join(" "));
            }
            walk(&c["commands"], out);
        }
    }
    let help = World::new().run(&["help", "--json"]);
    let help: Value = serde_json::from_str(&help.out).unwrap();
    let mut table = Vec::new();
    help["groups"].as_array().unwrap().iter().for_each(|g| walk(&g["commands"], &mut table));
    table.sort();
    let mut here: Vec<String> =
        ASKS.iter().map(|a| a.command).chain(APART.iter().map(|(c, _)| *c)).map(String::from).collect();
    here.sort();
    here.dedup();
    assert_eq!(table, here, "a command asks, and the oracle does not know it");

    // Where the code asks, by file. A new one needs its command, and what changes its plan, above.
    let cli = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/cli");
    let mut asks = std::collections::BTreeMap::new();
    for f in std::fs::read_dir(cli).unwrap().flatten() {
        let text = std::fs::read_to_string(f.path()).unwrap();
        let text = text.split("#[cfg(test)]").next().unwrap();
        let flat: String = text.split_whitespace().collect();
        let n = [".ask(", ".ask_by_code("].iter().map(|a| flat.matches(a).count()).sum::<usize>()
            + flat.matches("Yeses::given(").count();
        if n > 0 {
            asks.insert(f.file_name().to_string_lossy().into_owned(), n);
        }
        // From a plan's first line to its question, what is printed is said to the plan, or the
        // command ends there.
        for body in text.split("\n}\n") {
            let told = ["&mut Plan,", "said: Plan,"].iter().find_map(|p| body.split_once(p));
            let made = body.split_once("Plan::new()").filter(|(_, rest)| rest.contains(".ask("));
            let Some((_, rest)) = told.or(made) else { continue };
            let lines: Vec<&str> = rest.split(".ask(").next().unwrap().lines().collect();
            for (i, line) in lines.iter().enumerate().filter(|(_, l)| l.trim().starts_with("println!(")) {
                let ends = lines[i..].iter().take(3).any(|l| l.contains("return Ok(())"));
                assert!(ends, "{:?}: {line} is printed beside a plan", f.file_name());
            }
        }
    }
    let known = [
        ("artifacts.rs", 2),
        ("assets.rs", 1),
        ("feedback.rs", 2),
        ("host.rs", 5),
        ("packs.rs", 3),
        ("safe.rs", 2),
        ("setup.rs", 1),
        ("stack.rs", 13),
        ("update.rs", 2),
    ];
    let known: Vec<(String, usize)> = known.iter().map(|(f, n)| (f.to_string(), *n)).collect();
    assert_eq!(asks.into_iter().collect::<Vec<_>>(), known, "a plan is asked somewhere new");
}

/// The reference refuses a run that carries out another plan, one that does nothing with its own,
/// one that says it is done when it is not, and one that does not print the plan as it is now.
#[test]
fn a_run_that_does_not_look_would_fail() {
    let ran = |out: &str, gave: &str, code| Ran {
        out: out.into(),
        err: format!("If that is what you want, run it again with --yes={gave}"),
        code,
    };
    let then = ran("- Delete a\n  a is at 1111\n", "aaaaaaaa", 3);
    let other = ran("- Delete a\n  a is at 2222\n", "bbbbbbbb", 3);
    let done = ran("- Delete a\n  a is at 2222\ndeleted\n", "", 0);
    let judged = |now: Option<&Ran>, ran: &Ran, moved| judge(&then, now, ran, "aaaaaaaa", (moved, false));
    assert_eq!(judged(Some(&then), &ran("- Delete a\n  a is at 1111\ndeleted\n", "", 0), true), Ok(true));
    assert_eq!(judged(Some(&other), &other, false), Ok(false));
    assert!(judged(Some(&other), &done, true).is_err(), "another plan");
    assert!(judged(None, &done, true).is_err(), "no plan any more");
    assert!(judged(Some(&then), &then, false).is_err(), "its own plan, not done");
    assert!(judged(Some(&other), &ran(&other.out, "", 0), false).is_err(), "said to be done");
    assert!(judged(Some(&other), &ran("", "bbbbbbbb", 3), false).is_err(), "not printed");
    assert!(judged(Some(&other), &ran(&other.out, "aaaaaaaa", 3), false).is_err(), "the old code");
}

#[test]
fn a_plan_that_hides_a_rewrite_would_fail() {
    let judged = |note: &str, did: &[&str]| {
        let did: Vec<String> = did.iter().map(|b| b.to_string()).collect();
        judge_push(&format!("- Push a, b to origin\n{note}  a is at 1111\n"), &did).is_ok()
    };
    let one = "  Force push: origin/b is rewritten with the commits here\n";
    let two = "  Force push: b, a are rewritten on origin with the commits here\n";
    assert!(judged("", &[]) && judged(one, &["b"]) && judged(two, &["a", "b"]));
    assert!(!judged("", &["b"]) && !judged(one, &["a", "b"]), "a rewrite it hides");
    assert!(!judged(one, &[]) && !judged(two, &["b"]), "one it makes up");
    assert!(!judged(one, &["a"]), "another one");
}

proptest! {
    // A case is a repository, an origin and some thirty processes.
    #![proptest_config(ProptestConfig { max_shrink_iters: 60, ..ProptestConfig::with_cases(cases(96)) })]

    #[test]
    fn a_code_is_a_yes_to_its_own_plan_alone((ask, between, rounds) in case()) {
        follows(&ASKS[ask], &between, rounds).map_err(TestCaseError::fail)?;
    }
}

proptest! {
    #![proptest_config(ProptestConfig { max_shrink_iters: 60, ..ProptestConfig::with_cases(cases(32)) })]

    #[test]
    fn a_code_of_a_sync_is_a_yes_to_one_thing_as_it_was(
        (merged, which) in (prop::sample::select(vec!["over a", "a", "b"]), 0..2usize),
        between in prop::collection::vec(
            prop_oneof![prop::sample::select(&BETWEEN[..]), prop::sample::select(&ABOUT_A_SYNC[..])],
            0..4,
        ),
    ) {
        a_code_does_its_own(merged, which, &between).map_err(TestCaseError::fail)?;
    }
}

#[test]
fn a_yes_to_a_sync_that_cannot_be_acted_on_any_more_says_so() {
    assert_eq!(a_code_does_its_own("a", 0, &[There("a"), Ended("a", "Declined")]), Ok(false));
}

fn cases(usual: u32) -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|n| n.parse().ok()).unwrap_or(usual)
}
