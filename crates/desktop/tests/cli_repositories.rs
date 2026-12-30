//! From nothing to a clone with no window: connect an account, find a repository, clone it, add one
//! that is there, take one off the list. The binary itself, in a home of its own, on the fake host.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use murdock_core::brand::{ENV_PREFIX, ID};
use murdock_core::env_var;
use serde_json::Value;

struct Home(tempfile::TempDir);

struct Ran {
    out: String,
    err: String,
    code: i32,
}

impl Home {
    fn new() -> Home {
        let home = Home(tempfile::tempdir().unwrap());
        std::fs::create_dir_all(home.at("run")).unwrap();
        let origin = home.at("origin");
        home.git(&["init", "-q", "-b", "main", origin.to_str().unwrap()]);
        let who = ["-C", origin.to_str().unwrap(), "-c", "user.name=t", "-c", "user.email=t@example.com"];
        home.git(&[&who[..], &["commit", "-q", "--allow-empty", "-m", "one"]].concat());
        std::fs::write(home.at("token"), "t0ken\n").unwrap();
        home
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.path().canonicalize().unwrap().join(path)
    }

    fn git(&self, args: &[&str]) {
        let out = Command::new("git").args(args).env("HOME", self.at("")).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// A clone of `url` at `path`, as git would leave it.
    fn clone_of(&self, url: &str, path: &str) -> PathBuf {
        let at = self.at(path);
        self.git(&["clone", "-q", self.at("origin").to_str().unwrap(), at.to_str().unwrap()]);
        self.git(&["-C", at.to_str().unwrap(), "remote", "set-url", "origin", url]);
        at
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_murdock"));
        for (name, _) in std::env::vars_os() {
            let name = name.to_string_lossy().into_owned();
            if name.starts_with(ENV_PREFIX) || name.starts_with("XDG_") {
                cmd.env_remove(name);
            }
        }
        cmd.args(args)
            .current_dir(self.at(""))
            .env("HOME", self.at(""))
            .env("XDG_RUNTIME_DIR", self.at("run"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(env_var!("INSTANCE"), "")
            .env(env_var!("SECRETS"), "file")
            .env(env_var!("FORGE"), "fake")
            .env(env_var!("FAKE_ORIGIN"), self.at("origin"))
            .stdin(Stdio::null());
        cmd
    }

    fn run_with(&self, args: &[&str], env: &[(&str, &str)]) -> Ran {
        let out = self.command(args).envs(env.iter().copied()).output().unwrap();
        Ran {
            out: String::from_utf8_lossy(&out.stdout).into_owned(),
            err: String::from_utf8_lossy(&out.stderr).into_owned(),
            code: out.status.code().unwrap_or(-1),
        }
    }

    fn run(&self, args: &[&str]) -> Ran {
        self.run_with(args, &[])
    }

    fn ok(&self, args: &[&str]) -> String {
        let ran = self.run(args);
        assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.out, ran.err);
        ran.out
    }

    fn refused(&self, args: &[&str], code: i32) -> String {
        let ran = self.run(args);
        assert_eq!(ran.code, code, "{args:?}: {}{}", ran.out, ran.err);
        ran.err
    }

    fn repos(&self) -> Vec<Value> {
        serde_json::from_str(&self.ok(&["repos", "--json"])).unwrap()
    }

    fn one(&self, name: &str) -> Value {
        self.repos().into_iter().find(|r| r["name"] == name).unwrap_or_else(|| panic!("no {name}"))
    }

    fn config(&self) -> String {
        std::fs::read_to_string(self.at(".config").join(ID).join("config.toml")).unwrap_or_default()
    }

    fn connect(&self, args: &[&str]) -> String {
        let token = self.at("token");
        self.ok(&[&["auth", "add"], args, &["--token-file", token.to_str().unwrap()]].concat())
    }
}

fn is(path: &Path) -> Value {
    Value::from(path.to_str().unwrap())
}

#[test]
fn from_nothing_to_a_clone() {
    let home = Home::new();
    assert!(home.ok(&["repos"]).contains("auth add HOST"));
    assert_eq!(home.repos(), Vec::<Value>::new());
    assert!(home.refused(&["repos", "search", "api"], 1).contains("auth add HOST"));
    assert!(home.refused(&["clone", "acme/widgets"], 1).contains("auth add HOST"));

    let code = home.at("code");
    let said = home.connect(&["github"]);
    assert!(said.contains("signed in to GitHub as Ada") && said.contains("secrets.toml"), "{said}");
    assert!(!home.config().contains("t0ken"), "{}", home.config());

    let found: Vec<Value> =
        serde_json::from_str(&home.ok(&["repos", "search", "billing", "--json"])).unwrap();
    let names: Vec<&str> = found.iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["acme/billing-api", "acme/billing-web", "acme/billing-exports"]);
    assert!(found.iter().all(|r| r["state"].is_null() && r["connection"] == "github"));

    let err = home.refused(&["clone", "billing"], 1);
    assert!(err.contains("acme/billing-web") && !code.exists(), "{err}");
    let err = home.refused(&["clone", "billing-api"], 2);
    assert!(err.contains("say where to") && !code.exists(), "{err}");
    home.ok(&["clone", "billing-web", "code/billing-web"]);
    let cloned = home.ok(&["clone", "billing-api"]);
    let at = code.join("billing-api");
    assert_eq!(cloned.trim(), format!("acme/billing-api cloned into {}", at.display()));
    assert!(at.join(".git").is_dir());
    let one = home.one("acme/billing-api");
    assert_eq!((&one["state"], &one["path"]), (&Value::from("added"), &is(&at)));
    assert_eq!(one["needs"], Value::Array(vec![]));

    assert!(home.ok(&["clone", "acme/billing-api"]).contains("cloned already"));
    assert!(home.refused(&["clone", "billing-api", "elsewhere"], 1).contains("cloned already"));
    home.ok(&["clone", "github:acme/widgets", "mine/w"]);
    assert_eq!(home.one("acme/widgets")["path"], is(&home.at("mine/w")));
    assert_eq!(home.repos().len(), 3);

    // One cloned by hand, wherever it is in the home, is not cloned again.
    let own = home.clone_of("git@github.com:acme/gadgets.git", "by/hand/gadgets");
    assert!(home.ok(&["clone", "acme/gadgets"]).contains("cloned already"));
    assert_eq!(home.one("acme/gadgets")["path"], is(&own));
}

#[test]
fn a_repository_says_what_it_needs_and_what_to_type_for_it() {
    let home = Home::new();
    let lib = home.clone_of("git@gitlab.com:team/sub/lib.git", "lib");
    home.ok(&["repos", "add", "lib"]);
    let one = home.one("team/sub/lib");
    assert_eq!((&one["path"], &one["needs"][0]["what"]), (&is(&lib), &Value::from("account")));
    assert!(one["needs"][0]["run"].as_str().unwrap().ends_with("auth add gitlab"));

    home.connect(&["gitlab"]);
    assert_eq!(home.one("team/sub/lib")["needs"], Value::Array(vec![]));
    home.ok(&["repos", "add", "acme/widgets"]);
    let one = home.one("acme/widgets");
    assert_eq!(one["needs"][0]["what"], "clone");
    assert!(home.refused(&["clone", "widgets"], 2).contains("say where to"));
    home.ok(&["clone", "widgets", "w"]);
    assert_eq!(home.one("acme/widgets")["needs"], Value::Array(vec![]));

    // A second account on the host: whose the clone is, is for a person to say.
    home.connect(&["gitlab", "--name", "home"]);
    home.clone_of("git@gitlab.com:team/other.git", "other");
    home.ok(&["repos", "add", "./other"]);
    assert_eq!(home.one("team/other")["needs"][0]["what"], "connection");
    home.ok(&["repos", "add", "./other", "--connection", "home"]);
    assert_eq!(home.one("team/other")["connection"], "home");
    assert!(home.refused(&["repos", "add", "./other", "--connection", "work"], 2).contains("gitlab, home"));

    // Whoever said whose it is, it is not read with another host's token.
    home.connect(&["github"]);
    let before = home.config();
    let err = home.refused(&["repos", "add", "--connection", "github", "./other"], 1);
    assert!(err.contains("is on GitLab") && home.config() == before, "{err}");
}

#[test]
fn several_are_added_at_once_or_none_where_one_is_unclear() {
    let home = Home::new();
    home.clone_of("git@github.com:acme/lib.git", "lib");
    home.connect(&["github"]);
    let err = home.refused(&["repos", "add", "billing-api", "billing", "./lib"], 1);
    assert!(err.contains("nothing was added, because of `billing`") && err.contains("billing-web"), "{err}");
    assert_eq!(home.repos(), Vec::<Value>::new());

    let said = home.ok(&["repos", "add", "billing-api", "./lib", "acme/billing-web"]);
    let added: Vec<&str> = said.lines().filter(|l| l.starts_with("added ")).collect();
    let lib = format!("added acme/lib · {}", home.at("lib").display());
    assert_eq!(added, ["added acme/billing-api", &lib, "added acme/billing-web"]);
    let said = home.ok(&["repos", "add", "billing-api", "gadgets"]);
    assert!(said.contains("acme/billing-api is added already") && said.contains("added acme/gadgets"));
    assert_eq!(home.repos().len(), 4);
}

/// Nobody says where the clones are, and what a person keeps in Documents or a cloud is not looked through.
#[test]
fn a_picked_repository_finds_its_clone_wherever_it_is_at_home() {
    let home = Home::new();
    home.connect(&["github"]);
    let api = home.clone_of("git@github.com:acme/billing-api.git", "code/acme/billing-api");
    let widgets = home.clone_of("git@github.com:acme/widgets.git", "work/widgets");
    home.clone_of("git@github.com:acme/billing-web.git", "code/site/node_modules/billing-web");
    for shut in [".cache/billing-web", "Documents/billing-web", "Dropbox (Acme)/billing-web"] {
        home.clone_of("git@github.com:acme/billing-web.git", shut);
    }
    for name in ["acme/billing-api", "acme/widgets", "acme/billing-web"] {
        home.ok(&["repos", "add", name]);
    }
    assert_eq!(home.one("acme/billing-api")["path"], is(&api));
    assert_eq!(home.one("acme/widgets")["path"], is(&widgets));
    assert_eq!(home.one("acme/billing-web")["path"], Value::Null);

    // One that was moved is found again.
    std::fs::create_dir(home.at("elsewhere")).unwrap();
    std::fs::rename(&widgets, home.at("elsewhere/widgets")).unwrap();
    assert!(home.ok(&["clone", "acme/widgets"]).contains("cloned already, in"));
    assert_eq!(home.one("acme/widgets")["path"], is(&home.at("elsewhere/widgets")));

    // The folder a person named stays, whatever else is found.
    let mine = home.clone_of("git@github.com:acme/billing-exports.git", "zz/mine");
    home.clone_of("git@github.com:acme/billing-exports.git", "code/billing-exports");
    home.ok(&["repos", "add", "zz/mine"]);
    std::fs::rename(&mine, home.at("away")).unwrap();
    home.ok(&["repos", "add", "acme/billing-exports", "--connection", "github"]);
    assert!(home.config().contains("zz/mine"), "{}", home.config());
}

#[test]
fn of_two_accounts_a_person_says_which_and_a_clone_is_never_given_to_either() {
    let home = Home::new();
    home.connect(&["github"]);
    home.connect(&["github", "--name", "work"]);
    let code = home.at("code");
    let api = home.clone_of("git@github.com:acme/api.git", "code/api");
    let said = home.ok(&["repos", "add", "./code"]);
    assert!(said.contains("~/code join"), "{said}");
    let one = home.one("acme/api");
    assert_eq!((&one["connection"], &one["state"]), (&Value::Null, &Value::from("added")));
    assert!(one["needs"][0]["says"].as_str().unwrap().contains("github and work"), "{one}");
    home.ok(&["repos", "add", api.to_str().unwrap(), "--connection", "work"]);
    assert_eq!(home.one("acme/api")["connection"], "work");

    for refused in [&["repos", "add", "acme/widgets"][..], &["clone", "acme/widgets", "w"]] {
        let err = home.refused(refused, 2);
        assert!(err.contains("github and work each read") && err.contains("--connection"), "{err}");
    }
    home.ok(&["repos", "add", "acme/widgets", "--connection", "work"]);
    home.ok(&["clone", "widgets"]);
    let one = home.one("acme/widgets");
    assert_eq!((&one["connection"], &one["path"]), (&Value::from("work"), &is(&code.join("widgets"))));

    // The account that was said reads the clone that was there, and one of another host is none of its own.
    home.clone_of("git@github.com:acme/gadgets.git", "by/hand/gadgets");
    home.clone_of("https://github.other.dev/acme/billing-web.git", "by/hand/billing-web");
    home.ok(&["clone", "acme/gadgets", "--connection", "work"]);
    assert_eq!(home.one("acme/gadgets")["connection"], "work");
    home.ok(&["clone", "acme/billing-web", "--connection", "work"]);
    assert_eq!(home.one("acme/billing-web")["path"], is(&code.join("billing-web")));
}

#[test]
fn a_folder_says_which_clones_stay_out_and_goes_by_its_path() {
    let home = Home::new();
    home.connect(&["github"]);
    home.clone_of("git@github.com:acme/code.git", "code/code");
    home.clone_of("git@gitlab.com:team/lib.git", "code/lib");
    let said = home.ok(&["repos", "add", "./code"]);
    assert!(said.contains("~/code join") && said.contains("team/lib is not added"), "{said}");
    home.ok(&["repos", "hide", "code"]);
    assert_eq!(home.one("acme/code")["state"], "hidden");
    assert!(home.config().contains("places"), "{}", home.config());
}

#[test]
fn off_the_list_and_back_touches_no_file() {
    let home = Home::new();
    home.connect(&["github"]);
    home.clone_of("git@github.com:acme/first.git", "code/first");
    let empty = home.at("empty");
    std::fs::create_dir(&empty).unwrap();
    assert!(home.refused(&["repos", "add", "./empty"], 1).contains("empty"));
    home.refused(&["repos", "add", "./code", "--connection", "github"], 2);
    home.ok(&["repos", "add", "./code"]);
    assert_eq!(home.one("acme/first")["state"], "added", "all that is in the folder joins");
    let api = home.clone_of("git@github.com:acme/api.git", "code/api");
    assert_eq!(home.one("acme/api")["state"], "found", "in the folder since, and added by nobody");
    home.ok(&["repos", "hide", "api"]);
    assert_eq!(home.one("acme/api")["state"], "hidden");
    assert!(api.join(".git").is_dir());
    home.ok(&["repos", "unhide", "acme/api"]);

    // A worktree adds its clone, which is there when the worktree is gone.
    let main = home.clone_of("git@github.com:acme/tool.git", "tool");
    let tree = home.at("tree");
    home.git(&["-C", main.to_str().unwrap(), "worktree", "add", "-q", tree.to_str().unwrap()]);
    home.ok(&["repos", "add", "tree"]);
    assert_eq!(home.one("acme/tool")["path"], is(&main));
    assert_eq!(home.one("acme/api")["state"], "added");

    home.clone_of("git@github.com:team/api.git", "code/api2");
    let err = home.refused(&["repos", "hide", "api"], 2);
    assert!(err.contains("acme/api") && err.contains("team/api"), "{err}");
    home.ok(&["repos", "hide", "code/api2"]);
    assert_eq!(home.one("team/api")["state"], "hidden");
    assert!(home.refused(&["repos", "hide", "none"], 1).contains("no repository here"));
    assert!(home.refused(&["repos", "lst"], 2).contains("no folder lst"));

    assert!(home.ok(&["repos", "hide", "./code"]).contains("from now on"));
    home.clone_of("git@github.com:acme/late.git", "code/late");
    assert!(
        home.repos().iter().all(|r| r["name"] != "acme/late") && home.one("acme/first")["state"] == "added"
    );
}

#[test]
fn an_account_is_kept_only_when_the_host_takes_its_token() {
    let home = Home::new();
    let token = home.at("token");
    let file = ["--token-file", token.to_str().unwrap()];
    let add = |args: &[&'static str]| [&["auth", "add"], args].concat();

    let err = home.refused(&add(&["github"]), 2);
    assert!(err.contains("https://github.com/settings/tokens") && err.contains("--token-file FILE"), "{err}");
    let err = home.refused(&[&add(&["bitbucket"])[..], &file].concat(), 2);
    assert!(err.contains("--email"), "{err}");
    let no = home.run_with(&[&add(&["github"])[..], &file].concat(), &[(env_var!("FAKE_FAIL"), "probe=401")]);
    assert!(no.code == 1 && no.err.contains("nothing was saved") && home.config().is_empty(), "{}", no.err);
    assert_eq!(home.refused(&add(&["github", "t0ken"]), 2).matches("t0ken").count(), 0, "never printed back");

    home.connect(&["github", "--name", "work"]);
    let err = home.refused(&[&add(&["github"])[..], &file].concat(), 2);
    assert!(err.contains("auth add github --name work"), "{err}");
    home.refused(&[&add(&["github", "--name", ""])[..], &file].concat(), 2);
    let log = std::fs::read_to_string(home.at(".local/share").join(ID).join(format!("{ID}.log"))).unwrap();
    assert!(log.contains("start") && !log.contains("t0ken"), "a token typed as a word is not kept");

    // A workspace alone keeps the token; another token keeps the workspace.
    home.ok(&add(&["github", "--name", "work", "--workspace", "acme"]));
    home.connect(&["github", "--name", "work"]);
    let auth: Value = serde_json::from_str(&home.ok(&["auth", "--json"])).unwrap();
    assert!(auth.as_array().unwrap().len() == 1 && home.config().contains("acme"));

    assert!(home.ok(&["auth", "work"]).contains("work"));
    for mistyped in [&["auth", "wrok"][..], &["auth", "wrok", "--json"]] {
        let err = home.refused(mistyped, 2);
        assert!(err.contains("wrok") && err.contains("work"), "{err}");
    }
}

/// Run `auth add github` at a terminal, type `keys` once it asks, and say what the terminal showed.
#[cfg(unix)]
fn at_a_terminal(home: &Home, keys: &[u8]) -> (String, bool) {
    use std::io::{Read, Write};
    use std::os::fd::{FromRawFd, OwnedFd};
    let (mut ours, mut theirs) = (0, 0);
    use std::ptr::null_mut;
    assert_eq!(unsafe { libc::openpty(&mut ours, &mut theirs, null_mut(), null_mut(), null_mut()) }, 0);
    let (mut ours, theirs) = unsafe { (std::fs::File::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs)) };
    let mut child = home
        .command(&["auth", "add", "github"])
        .stdin(theirs.try_clone().unwrap())
        .stdout(theirs.try_clone().unwrap())
        .stderr(theirs)
        .spawn()
        .unwrap();
    let (mut shown, mut some) = (Vec::new(), [0; 1024]);
    let mut typed = false;
    // The terminal hangs up when the command is gone.
    while let Ok(n @ 1..) = ours.read(&mut some) {
        shown.extend(&some[..n]);
        if !typed && shown.ends_with(b"Token: ") {
            ours.write_all(keys).unwrap();
            typed = true;
        }
    }
    (String::from_utf8_lossy(&shown).into_owned(), child.wait().unwrap().success())
}

#[cfg(unix)]
#[test]
fn a_token_typed_at_a_terminal_is_never_shown_and_ctrl_c_ends_the_question() {
    let home = Home::new();
    let (shown, ok) = at_a_terminal(&home, b"\x03");
    assert!(!ok && shown.contains("nothing was changed") && home.config().is_empty(), "{shown}");
    let (shown, ok) = at_a_terminal(&home, b"t0ken\n");
    assert!(ok && shown.contains("as Ada") && !shown.contains("t0ken"), "{shown}");
}

#[test]
fn a_theme_file_that_is_listed_is_checked() {
    let home = Home::new();
    home.ok(&["theme", "new", "mine"]);
    assert!(home.ok(&["theme"]).contains("mine"));
    assert!(home.ok(&["theme", "check", "mine"]).starts_with("mine: "));
    assert!(home.refused(&["theme", "check", "gone"], 1).contains("no theme gone"));
}

#[test]
fn tags_are_listed_compared_and_named_for_a_pull_request() {
    let home = Home::new();
    let origin = home.at("origin");
    let git = |args: &[&str]| {
        let who = ["-C", origin.to_str().unwrap(), "-c", "user.name=t", "-c", "user.email=t@example.com"];
        home.git(&[&who[..], args].concat());
    };
    git(&["tag", "v1"]);
    git(&["commit", "-q", "--allow-empty", "-m", "Round down"]);
    let merged = Command::new("git").args(["rev-parse", "HEAD"]).current_dir(&origin).output().unwrap();
    let merged = String::from_utf8(merged.stdout).unwrap().trim().to_string();
    git(&["commit", "-q", "--allow-empty", "-m", "Alone"]);
    git(&["tag", "-a", "-m", "The second", "v2"]);
    let seed = home.at("seed.json");
    let pr = serde_json::json!({ "branch": "round", "title": "Round the cent down", "author": "Jonas",
        "at": "2026-11-28T10:00:00Z", "head": merged, "merged_as": merged });
    std::fs::write(&seed, serde_json::json!({ "prs": [pr] }).to_string()).unwrap();

    home.connect(&["github"]);
    home.ok(&["clone", "acme/widgets", "w"]);
    let run = |args: &[&str], code: i32| {
        let mut command = home.command(&[&["tags"], args].concat());
        let ran = command.current_dir(home.at("w")).env(env_var!("FAKE_SEED"), &seed).output().unwrap();
        let (out, err) = (String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
        assert_eq!(ran.status.code(), Some(code), "{args:?}: {out}{err}");
        out.into_owned()
    };
    let json = |args: &[&str]| serde_json::from_str::<Value>(&run(&[args, &["--json"]].concat(), 0)).unwrap();
    let names = |of: &Value| -> Vec<String> {
        of.as_array().unwrap().iter().map(|t| t["tag"].as_str().unwrap().to_string()).collect()
    };
    assert_eq!(names(&json(&[])), ["v2", "v1"]);
    assert_eq!(json(&["--all"]), json(&[]));
    assert_eq!(names(&json(&["--find", "v1"])), ["v1"]);
    assert_eq!(names(&json(&["--limit", "1"])), ["v2"]);
    let one = json(&["v2"]);
    let apart = &one["different"];
    assert_eq!((&one["message"], &apart["from"]), (&Value::from("The second"), &Value::from("v1")));
    assert_eq!(apart["prs"][0]["title"], "Round the cent down");
    assert_eq!((&apart["commits"][0]["subject"], &apart["commits_in_all"]), (&"Alone".into(), &1.into()));
    let same = json(&["v1", "--from", "main"]);
    assert_eq!(
        (&same["different"]["from_is"], &same["different"]["commits_only_there"]),
        (&"branch".into(), &2.into())
    );
    let id = apart["prs"][0]["id"].to_string();
    assert_eq!(json(&["--pr", &id]), serde_json::json!(["v2"]));
    assert!(run(&["v2"], 0).contains("Pull requests that v1 does not have (1):"));
    run(&["v3"], 1);
    for wrong in [&["v1", "--all"][..], &["--from", "v1"], &["v1", "v2"], &["--pr", "1", "--find", "a"]] {
        run(wrong, 2);
    }
}

#[test]
fn a_search_without_words_starts_with_what_was_worked_in_lately() {
    let home = Home::new();
    home.connect(&["github"]);
    let team = home.at("team.json");
    let said = r#"{"repositories": [
        {"name": "acme/newest", "changed": "2026-12-24T10:00:00Z"},
        {"name": "acme/mine", "changed": "2026-12-01T10:00:00Z", "open": 2}
    ]}"#;
    std::fs::write(&team, said).unwrap();
    let env = [(env_var!("FAKE_TEAM"), team.to_str().unwrap())];
    let ran = home.run_with(&["repos", "search"], &env);
    let rows: Vec<Vec<&str>> = ran.out.lines().take(2).map(|l| l.split_whitespace().collect()).collect();
    assert_eq!(
        rows,
        [vec!["acme/mine", "github", "2", "of", "yours", "open"], vec!["acme/newest", "github"]]
    );
    let all: Value = serde_json::from_str(&home.run_with(&["repos", "search", "--json"], &env).out).unwrap();
    assert_eq!((&all[0]["lately"], &all[1]["lately"]), (&Value::from("2 of yours open"), &Value::Null));
    let named = home.run_with(&["repos", "search", "newest"], &env).out;
    assert!(named.starts_with("acme/newest") && !named.contains("acme/mine"), "{named}");
}
