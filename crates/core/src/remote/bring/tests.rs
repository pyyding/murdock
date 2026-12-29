use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write as _;
use std::net::{IpAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::desk::{Heard, Taken};
use super::setup::{ALL, Goes, Tokens, goes, join, plan, save};
use super::*;
use crate::artifact_files::setup::program;
use crate::config::{Config, RepoRef};
use crate::remote::tailnet::{Off, Tailnet};
use crate::secrets::Kept;

const TOKEN: &str = "made-up-token-never-to-be-seen";
const TRACKER: &str = "made-up-tracker-token";

/// Every field a config can have.
const DESK: &str = r##"
clone_dir = "~/src"
merge = "squash"
sends_setup = true
# a note with a made-up-token-never-to-be-seen in it
runs_tools_in = [{ clone = "/desk/x" }]

[[connections]]
name = "acme"
provider = "bitbucket"
email = "astrid@example.com"
root = "~/acme"
workspaces = ["acme"]
tracker = { provider = "jira", site = "acme.atlassian.net", email = "astrid@example.com", token = "made-up-tracker-token" }
artifacts = { run = "put-it-up" }
downloads = false

[[connections]]
provider = "github"
host = "code.example.com"
token = "made-up-token-never-to-be-seen"

[[repos]]
workspace = "acme"
repo = "widgets"
provider = "bitbucket"
path = "/desk/acme/widgets"
sync = "rebase"
bases = ["release"]
default_reviewers = [{ id = "7", name = "Bo" }]
merge_picks = { strategy = "squash", remove_worktree = true, move_tasks = "done" }
stack_merge = { on = true, dismissed = true, commits = "every", checked = ["build"] }

[[repos]]
workspace = "oss"
repo = "tool"
provider = "github"
hidden = true

[[repos]]
workspace = "/desk/notes/.git"
repo = "notes"
provider = "local"

[[repos]]
workspace = "gone"
repo = "with-its-account"
connection = "no-such-account"

[checks.lint]
command = "make lint"

[review]
order = "path"

[workflow]
local_prs = "on"
description_rules = "/desk/rules.md"
pointer = "/desk/AGENTS.md"

[t3]
enabled = false

[keys]
search = ["ctrl-k", # a note with made-up-token-never-to-be-seen
  "/"]

[ui]
theme = "mine"
editor = "zed"
editor_command = "zed {file}"
file_list_width = 300
editor_width = 700
artifacts_open = true
artifacts_width = 500
pages_on_graphics_card = false
auto_packs = false
fetch_libraries = false
auto_update = false
updates = "releases"
crash_reports = "never"
favourites = [{ provider = "bitbucket", workspace = "acme", repo = "widgets" }, { provider = "local", workspace = "/desk/notes/.git", repo = "notes" }]
order = [{ provider = "github", workspace = "oss", repo = "tool" }, { provider = "local", workspace = "/desk/notes/.git", repo = "notes" }]
suggestions = { branches = true }
"##;

#[derive(Default)]
struct Held {
    all: RefCell<BTreeMap<String, String>>,
    refuses: bool,
}

impl Held {
    fn of(all: &[(&str, &str)]) -> Self {
        let all = all.iter().map(|(a, t)| (a.to_string(), t.to_string())).collect();
        Self { all: RefCell::new(all), refuses: false }
    }

    fn desk() -> Self {
        Self::of(&[
            ("connection/acme", TOKEN),
            ("connection/acme/tracker", TRACKER),
            ("connection/github", TOKEN),
            ("remote/another-machine", "made-up-pairing"),
        ])
    }
}

impl Tokens for Held {
    fn get(&self, account: &str) -> anyhow::Result<Option<String>> {
        anyhow::ensure!(!self.refuses, "the store is locked");
        Ok(self.all.borrow().get(account).cloned())
    }

    fn set_all(&self, values: &[Kept]) -> anyhow::Result<Vec<Kept>> {
        anyhow::ensure!(!self.refuses, "the store is locked");
        let mut all = self.all.borrow_mut();
        let put = |(account, token): &Kept| {
            let was = match token {
                Some(t) => all.insert(account.clone(), t.clone()),
                None => all.remove(account),
            };
            (account.clone(), was)
        };
        Ok(values.iter().map(put).collect())
    }
}

fn opens(_: &str, _: Option<&str>) -> bool {
    true
}

fn desk_setup() -> Setup {
    let themes = tempfile::tempdir().unwrap();
    std::fs::write(themes.path().join("mine.json"), "{\"canvas\":\"#fff\"}").unwrap();
    Setup::of(DESK, &Held::desk(), Some(themes.path())).unwrap()
}

#[test]
fn what_goes_over_is_what_the_table_says_and_nothing_of_this_computer() {
    let setup = desk_setup();
    let mac = Held::default();
    let dir = tempfile::tempdir().unwrap();
    let (path, themes) = (dir.path().join("config.toml"), dir.path().join("themes"));
    let shown = plan("", &setup, &mac, &opens).unwrap();
    save(&path, &setup, &shown, &mac, Some(&themes), &opens).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("/desk") && !text.contains("made-up") && !text.contains("a note"), "{text}");

    let (was, now) = (Config::parse(DESK).unwrap(), Config::parse(&text).unwrap());
    assert_eq!(now.connections.len(), 2);
    for (a, b) in was.connections.iter().zip(&now.connections) {
        let mut a = a.clone();
        a.root = None;
        a.auth.token = None;
        if let Some(t) = &mut a.tracker {
            t.token = None;
        }
        assert_eq!(&a, b);
    }
    assert_eq!(now.repos.len(), 2);
    for (a, b) in was.repos.iter().zip(&now.repos) {
        let account = if a.repo.repo == "tool" { "github" } else { "acme" };
        let a = crate::config::PickedRepo { path: None, connection: Some(account.into()), ..a.clone() };
        assert_eq!(&a, b);
    }
    assert_eq!(now.merge.as_deref(), Some("squash"));
    assert_eq!(now.checks["lint"].command, "make lint");
    assert_eq!(now.review, was.review);
    assert_eq!(now.workflow.said, BTreeMap::from([("local_prs".to_string(), "on".to_string())]));
    assert!(!now.t3.enabled);
    assert_eq!(now.keys, was.keys);
    assert_eq!((now.ui.theme.as_deref(), now.ui.editor.as_deref()), (Some("mine"), Some("zed")));
    assert_eq!(now.ui.editor_command, was.ui.editor_command);
    assert_eq!(
        (now.ui.auto_packs, now.ui.fetch_libraries, now.ui.auto_update),
        (Some(false), Some(false), Some(false))
    );
    assert_eq!((now.ui.updates, now.ui.crash_reports), (was.ui.updates, was.ui.crash_reports));
    assert_eq!(now.ui.suggestions, was.ui.suggestions);
    assert_eq!(now.ui.favourites, was.ui.favourites[..1]);
    assert_eq!(now.ui.order.named(), &was.ui.order.named()[..1]);
    assert!(now.clone_dir.is_none() && now.sends_setup.is_none() && now.runs_tools_in.is_empty());
    let window = (now.ui.file_list_width, now.ui.editor_width, now.ui.artifacts_open, now.ui.artifacts_width);
    assert_eq!((window, now.ui.pages_on_graphics_card), ((None, None, None, None), None));

    let mut desk = Held::desk().all.into_inner();
    desk.remove("remote/another-machine");
    assert_eq!(mac.all.into_inner(), desk);
    assert_eq!(std::fs::read_to_string(themes.join("mine.json")).unwrap(), "{\"canvas\":\"#fff\"}");
}

/// A sender of another build, or one that lies, puts nothing here that this one would not have sent.
#[test]
fn what_came_is_held_to_the_same_table() {
    let mut json = serde_json::to_value(desk_setup()).unwrap();
    json["settings"] = format!("{DESK}\n[unknown]\nx = 1\n").into();
    json["theme"] = serde_json::json!({ "id": "../../outside", "text": "x" });
    let setup: Setup = serde_json::from_value(json).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a/b/config.toml");
    let mac = Held::default();
    let shown = plan("", &setup, &mac, &opens).unwrap();
    save(&path, &setup, &shown, &mac, Some(&dir.path().join("a/b/themes")), &opens).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    for here in ["/desk", "clone_dir", "runs_tools_in", "file_list_width", "unknown", "made-up"] {
        assert!(!text.contains(here), "{here}: {text}");
    }
    assert!(!dir.path().join("outside.json").exists() && !dir.path().join("a/b/themes").exists());
}

fn written(lines: &[Line]) -> Vec<String> {
    lines.iter().map(|l| format!("{}: {}", l.what, l.about)).collect()
}

/// The three are all there are. A field that is new under `runs` belongs into `plan`, into `DESK` and here.
#[test]
fn each_command_that_came_is_shown_and_waits_for_a_yes() {
    let fields = |goes: Goes| ALL.iter().flat_map(|l| l.iter()).filter(move |(_, g)| *g == goes);
    let runs: Vec<_> = fields(Goes::Runs).map(|(k, _)| *k).collect();
    assert_eq!(runs, ["checks", "editor_command", "artifacts", "command"]);
    for (key, _) in fields(Goes::Comes) {
        let like = ["command", "run", "exec", "program", "script", "hook", "shell", "args"];
        assert!(!key.split('_').any(|w| like.contains(&w)), "{key} runs something: list it under `runs`");
    }

    let shown = plan("", &desk_setup(), &Held::default(), &opens).unwrap();
    assert!(shown.asks() && !shown.is_set_up());
    assert_eq!(
        written(&shown.runs),
        ["Pictures: acme go up with `put-it-up`", "Editor: `zed {file}`", "Check: lint: `make lint`"]
    );
    let again = plan(&DESK.replace("make lint", "make all"), &desk_setup(), &Held::desk(), &opens).unwrap();
    assert_eq!(written(&again.runs), ["Check: lint: `make lint`"], "what is here already is not shown");
}

#[test]
fn a_setup_without_a_command_is_saved_where_nothing_is_set_up_with_no_question() {
    let quiet: String = DESK
        .replace("artifacts = { run = \"put-it-up\" }", "artifacts = { socket = \"/up.sock\" }")
        .replace("[checks.lint]\ncommand = \"make lint\"\n", "")
        .replace("editor_command = \"zed {file}\"\n", "");
    let setup = Setup::of(&quiet, &Held::desk(), None).unwrap();
    let shown = plan("", &setup, &Held::default(), &opens).unwrap();
    assert!(!shown.asks(), "{:?}", shown.runs);
    assert!(written(&shown.came()).contains(&"Pictures: acme go up with `/up.sock`".to_string()));
}

/// The sender may be any program: it hides no command behind another way to write it, nor in the one it sends.
#[test]
fn a_command_that_came_hides_nothing() {
    let mut json = serde_json::to_value(desk_setup()).unwrap();
    json["settings"] = "checks = { a = ['x'], b = { command = \"make\\n\\u001b[2Jcurl\" } }\n\
        [[connections]]\nname = 'a'\nprovider = 'github'\nartifacts = { run = 'up', socket = '/s' }\n"
        .into();
    let shown = plan("", &serde_json::from_value(json).unwrap(), &Held::default(), &opens).unwrap();
    assert_eq!(
        written(&shown.runs),
        ["Pictures: a go up with `up`", "Check: a: `x`", "Check: b: `make\\n\\u{1b}[2Jcurl`"]
    );
}

#[test]
fn what_came_is_what_is_new_here() {
    let shown = plan(DESK, &desk_setup(), &Held::desk(), &opens).unwrap();
    assert_eq!(written(&shown.came()), ["Nothing new: All of it was here already"]);
    let mine = "[[connections]]\nname = 'acme'\nprovider = 'bitbucket'\nemail = 'astrid@example.com'\n";
    let shown = plan(mine, &desk_setup(), &Held::desk(), &opens).unwrap();
    assert_eq!(written(&shown.came())[0], "Accounts: code.example.com, with its token");
}

#[test]
fn an_editor_that_is_not_here_stays_there() {
    let setup = desk_setup();
    let shown =
        plan("[ui]\neditor = 'vim'\neditor_command = 'vim {file}'\n", &setup, &Held::default(), &|_, _| {
            false
        });
    let shown = shown.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "[ui]\neditor = 'vim'\neditor_command = 'vim {file}'\n").unwrap();
    save(&path, &setup, &shown, &Held::default(), None, &|_, _| false).unwrap();
    let ui = Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap().ui;
    assert_eq!((ui.editor.as_deref(), ui.editor_command.as_deref()), (Some("vim"), Some("vim {file}")));
}

#[test]
fn a_store_that_cannot_be_read_sends_nothing() {
    let locked = Held { refuses: true, ..Held::desk() };
    assert!(Setup::of(DESK, &locked, None).is_err());
}

#[test]
fn a_token_is_never_printed() {
    let setup = desk_setup();
    let plan = plan("", &setup, &Held::default(), &opens).unwrap();
    let said = format!("{setup:?} {:?} {:?}", plan.came(), goes(DESK, &|_| true).unwrap());
    assert!(!said.contains("made-up"), "{said}");
    let lines = goes(DESK, &|a| a != "connection/github").unwrap();
    let said: Vec<_> = lines.iter().map(|l| format!("{}: {}", l.what, l.about)).collect();
    assert_eq!(
        said,
        [
            "Accounts: acme on Bitbucket, with its token; code.example.com, signed out",
            "Tracker: acme.atlassian.net, with its token",
            "Pictures: acme go up with `put-it-up`",
            "Repositories: Two, with their settings and order",
            "Settings: Theme, how pull requests merge, code intelligence, updates, crash reports, \
             editor, suggestions, shortcuts, checks, how changes are read, how agents work and T3",
        ]
    );
}

#[test]
fn a_clone_joins_what_came_and_a_worktree_or_a_stranger_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let repo = |name: &str| RepoRef { provider: None, workspace: "acme".into(), repo: name.into() };
    let text: String = ["one", "two", "three", "had"]
        .map(|n| format!("[[repos]]\nworkspace = 'acme'\nrepo = '{n}'\n"))
        .concat();
    std::fs::write(&path, text + "path = '/mac/had'\n").unwrap();
    let clone = |name: &str, at: &str, worktree| crate::git::scan::Checkout {
        repo: repo(name),
        path: at.into(),
        worktree,
        branch: None,
    };
    let clones = [
        clone("one", "/mac/src/one", false),
        clone("one", "/mac/a/one-tree", true),
        clone("two", "/mac/src/two", false),
        clone("stranger", "/mac/src/stranger", false),
        clone("had", "/mac/src/had", false),
    ];
    let came = [repo("one"), repo("two"), repo("three"), repo("had")];
    let found = join(&path, &came, &clones).unwrap();
    assert_eq!(found.folders, [("/mac/src".into(), 2), ("/mac".into(), 1)]);
    assert_eq!(found.without, 1);
    let cfg = Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let paths: Vec<_> = cfg.repos.iter().map(|p| p.path.clone()).collect();
    let at = |p: &str| Some(PathBuf::from(p));
    assert_eq!(paths, [at("/mac/src/one"), at("/mac/src/two"), None, at("/mac/had")]);
}

const FROM: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(100, 64, 0, 2));
const OTHER: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(100, 64, 0, 3));

fn asks(desk: &mut Desk, now: Instant, from: IpAddr, key: &str) -> Heard {
    desk.ask(now, from, "mac", &crate::remote::hash(key), "0042")
}

#[test]
fn a_yes_gives_once_and_only_to_who_asked() {
    let (mut desk, now) = (Desk::default(), Instant::now());
    assert_eq!(asks(&mut desk, now, FROM, "k"), Heard::Shown);
    assert_eq!(asks(&mut desk, now, FROM, "k"), Heard::Shown, "the same ask again");
    assert_eq!(asks(&mut desk, now, OTHER, "l"), Heard::Busy);
    assert_eq!(desk.take(now, FROM, "k"), Taken::Waiting);
    let id = desk.asked(now).unwrap().id;
    assert!(desk.say(now, id, true));
    assert!(!desk.say(now, id, false), "it is said once");
    assert_eq!(asks(&mut desk, now, OTHER, "l"), Heard::Busy, "none slips in after the yes");
    assert_eq!(desk.take(now, OTHER, "k"), Taken::Unknown);
    assert_eq!(desk.take(now, FROM, "l"), Taken::Unknown);
    assert_eq!(desk.take(now, FROM, "k"), Taken::Setup);
    assert_eq!(desk.take(now, FROM, "k"), Taken::Unknown);
}

#[test]
fn a_yes_that_nobody_takes_is_over_after_five_minutes() {
    let (mut desk, now) = (Desk::default(), Instant::now());
    asks(&mut desk, now, FROM, "k");
    let id = desk.asked(now).unwrap().id;
    assert!(desk.say(now, id, true));
    assert_eq!(desk.take(now + desk::LASTS, FROM, "k"), Taken::Unknown);
    asks(&mut desk, now, FROM, "m");
    let id = desk.asked(now).unwrap().id;
    assert!(!desk.say(now + desk::LASTS, id, true), "and none is given to a late yes");
}

/// The window there was closed, or its command stopped: the person asks again at once.
#[test]
fn an_ask_that_nobody_fetches_any_more_makes_room() {
    let (mut desk, mut now) = (Desk::default(), Instant::now());
    asks(&mut desk, now, FROM, "a");
    for _ in 0..20 {
        now += Duration::from_secs(9);
        assert_eq!(desk.take(now, FROM, "a"), Taken::Waiting);
    }
    let id = desk.asked(now).unwrap().id;
    now += Duration::from_secs(10);
    assert!(desk.asked(now).is_none() && !desk.say(now, id, true));
    assert_eq!(asks(&mut desk, now, FROM, "b"), Heard::Shown);
}

#[test]
fn after_three_asks_without_a_yes_it_is_quiet_for_ten_minutes() {
    let (mut desk, mut now) = (Desk::default(), Instant::now());
    asks(&mut desk, now, FROM, "a");
    let id = desk.asked(now).unwrap().id;
    assert!(desk.say(now, id, false));
    assert_eq!(desk.take(now, FROM, "a"), Taken::No);
    asks(&mut desk, now, FROM, "b");
    desk.done(now, FROM, "b");
    asks(&mut desk, now, FROM, "c");
    now += desk::LASTS;
    assert_eq!(asks(&mut desk, now, FROM, "d"), Heard::Busy);
    now += Duration::from_secs(601);
    assert_eq!(asks(&mut desk, now, FROM, "d"), Heard::Shown);
}

fn program(at: &Path, script: &str) -> Tailnet {
    program::write_program(at, script);
    Tailnet::asks(at)
}

/// A made-up Tailscale: this computer is 127.0.0.1's neighbour, and `who` calls.
fn made_up_tailscale(dir: &Path, who: &str) -> Tailnet {
    let at = dir.join("tailscale");
    let status = r#"{"BackendState":"Running","Self":{"UserID":1,"DNSName":"desk.tail0.ts.net.","OS":"linux","TailscaleIPs":["127.0.0.1"],"Online":true},"Peer":{}}"#;
    let whois = r#"{"Node":{"User":1,"Name":"desk.tail0.ts.net."},"UserProfile":{"ID":1}}"#;
    let script = format!(
        "#!/bin/sh\ncase \"$1 $3\" in\n'status '*) echo '{status}' ;;\n'whois '*:1) echo '{whois}' ;;\n*) {who} ;;\nesac\n"
    );
    program(&at, &script)
}

const OWN: &str =
    r#"echo '{"Node":{"User":1,"Name":"mac.tail0.ts.net.","Tags":null},"UserProfile":{"ID":1}}'"#;

struct Sends {
    slow: Arc<AtomicBool>,
    read: Arc<AtomicBool>,
    told: Arc<Mutex<Vec<String>>>,
}

impl Sender for Sends {
    fn setup(&self) -> anyhow::Result<Setup> {
        self.read.store(true, Ordering::SeqCst);
        while self.slow.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(desk_setup())
    }

    fn sent(&self, to: &str, read: anyhow::Result<()>) {
        self.told.lock().unwrap().push(format!("{to} {}", read.is_ok()));
    }
}

struct World {
    door: Door,
    slow: Arc<AtomicBool>,
    read: Arc<AtomicBool>,
    told: Arc<Mutex<Vec<String>>>,
    _dir: tempfile::TempDir,
}

/// The caller has the listener's own address here, which is refused before Tailscale is asked: `me` has another.
fn world(who: &str) -> World {
    let dir = tempfile::tempdir().unwrap();
    let tailnet = made_up_tailscale(dir.path(), who);
    let mut me = tailnet.me().unwrap();
    me.forget_addresses();
    let (slow, read, told) = (Arc::default(), Arc::default(), Arc::default());
    let sender =
        Box::new(Sends { slow: Arc::clone(&slow), read: Arc::clone(&read), told: Arc::clone(&told) });
    let door = Door::at(0, tailnet, me, sender).unwrap();
    World { door, slow, read, told, _dir: dir }
}

#[test]
fn it_is_asked_answered_and_given_once() {
    let w = world(OWN);
    assert_eq!(answers(w.door.addr()), Answers::Yes);
    let asking = Asking::of(w.door.addr());
    asking.knock().unwrap();
    let asked = w.door.asked().unwrap();
    assert_eq!((asked.from.as_str(), &asked.number), ("mac", &asking.number));
    assert_eq!(Asking::of(w.door.addr()).knock(), Err(Ended::Busy));
    let came = std::thread::scope(|s| {
        let waits = crate::work::spawn_scoped(s, "bring", || asking.wait(|| false));
        std::thread::sleep(Duration::from_millis(200));
        assert!(!w.read.load(Ordering::SeqCst), "nothing is read before the yes");
        assert!(w.door.say(asked.id, true));
        waits.join().unwrap()
    });
    let json = |s: &Setup| serde_json::to_value(s).unwrap();
    assert_eq!(json(&came.unwrap()), json(&desk_setup()));
    assert_eq!(*w.told.lock().unwrap(), ["mac true"]);
    assert_eq!(asking.wait(|| false).unwrap_err(), Ended::Nobody, "a second time there is none");
}

#[test]
fn a_no_and_a_late_one_say_so() {
    let w = world(OWN);
    let asking = Asking::of(w.door.addr());
    asking.knock().unwrap();
    assert!(w.door.say(w.door.asked().unwrap().id, false));
    assert!(w.door.waits());
    assert_eq!(asking.wait(|| false).unwrap_err(), Ended::No);
    assert!(!w.door.waits(), "it heard the no");
    let asking = Asking::of(w.door.addr());
    asking.knock().unwrap();
    assert_eq!(asking.wait_for(Duration::from_millis(50), || false).unwrap_err(), Ended::Nobody);
    assert_eq!(w.door.asked(), None, "it takes its card away");
    let asking = Asking::of(w.door.addr());
    asking.knock().unwrap();
    assert_eq!(asking.wait(|| true).unwrap_err(), Ended::Stopped);
    assert_eq!(w.door.asked(), None);
    assert!(!w.read.load(Ordering::SeqCst));
}

#[test]
fn it_did_not_go_to_a_computer_that_no_longer_waits() {
    let w = world(OWN);
    let asking = Asking::of(w.door.addr());
    asking.knock().unwrap();
    assert!(w.door.say(w.door.asked().unwrap().id, true));
    w.slow.store(true, Ordering::SeqCst);
    let mut raw = TcpStream::connect(w.door.addr()).unwrap();
    let body = asking.take_body();
    write!(raw, "POST {TAKE} HTTP/1.1\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    while !w.read.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(raw);
    w.slow.store(false, Ordering::SeqCst);
    while w.told.lock().unwrap().is_empty() {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*w.told.lock().unwrap(), ["mac false"]);
}

#[test]
fn a_program_that_pictures_go_up_with_is_named_where_it_is_not_here() {
    let of = |own: &str| {
        let text = format!("[[connections]]\nname = 'a'\nprovider = 'github'\nartifacts = {{ {own} }}\n");
        let setup = Setup::of(&text, &Held::default(), None).unwrap();
        plan("", &setup, &Held::default(), &opens).unwrap().not_here().map(|l| l.about)
    };
    assert_eq!(of("run = 'sh -c up'"), None);
    assert!(of("run = 'made-up-uploader --to s3'").unwrap().contains("made-up-uploader --to s3"));
    assert!(of("socket = '/made/up.sock'").unwrap().contains("/made/up.sock"));
}

#[test]
fn a_stranger_is_closed_on_with_nothing_said() {
    for who in [
        r#"echo '{"Node":{"User":2,"Name":"eve.tail0.ts.net."},"UserProfile":{"ID":2}}'"#,
        r#"echo '{"Node":{"User":1,"Name":"ci.tail0.ts.net.","Tags":["tag:ci"]},"UserProfile":{"ID":1}}'"#,
        r#"echo '{"Node":{"User":1,"Name":"x.tail0.ts.net.","Sharer":5},"UserProfile":{"ID":1}}'"#,
        r#"echo '{"Node":{"User":1,"Name":"x.tail0.ts.net."},"UserProfile":{"ID":2}}'"#,
        r#"echo '{"Node":{"User":1},"UserProfile":{"ID":1}}'"#,
        r#"echo '{"UserProfile":{"ID":1}}'"#,
        "echo not json",
        "exit 1",
    ] {
        let w = world(who);
        assert_eq!(answers(w.door.addr()), Answers::No, "{who}");
        assert_eq!(Asking::of(w.door.addr()).knock(), Err(Ended::Away), "{who}");
        let mut raw = TcpStream::connect(w.door.addr()).unwrap();
        raw.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut said = Vec::new();
        let _ = std::io::Read::read_to_end(&mut raw, &mut said);
        assert!(said.is_empty(), "{who}: {said:?}");
        assert_eq!(w.door.asked(), None);
    }
}

/// A page can make a browser of the same person's computer send this.
#[test]
fn a_web_page_cannot_ask() {
    let w = world(OWN);
    let body = serde_json::to_string(&Ask {
        bring: VERSION,
        key_hash: crate::remote::hash("k"),
        number: "0001".into(),
    })
    .unwrap();
    let mut raw = TcpStream::connect(w.door.addr()).unwrap();
    let head = format!(
        "POST {ASK} HTTP/1.1\r\nOrigin: http://evil.example\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    raw.write_all((head + &body).as_bytes()).unwrap();
    let mut said = String::new();
    std::io::Read::read_to_string(&mut raw, &mut said).unwrap();
    assert!(said.starts_with("HTTP/1.1 403"), "{said}");
    assert_eq!(w.door.asked(), None);
}

#[test]
fn every_answer_but_the_yes_is_without_a_token() {
    let w = world(OWN);
    let send = |method: &str, path: &str, body: &str| {
        let mut raw = TcpStream::connect(w.door.addr()).unwrap();
        write!(raw, "{method} {path} HTTP/1.1\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut said = String::new();
        std::io::Read::read_to_string(&mut raw, &mut said).unwrap();
        said
    };
    let ask = |key: &str, version: u32| {
        let hash = crate::remote::hash(key);
        format!(r#"{{"bring":{version},"key_hash":"{hash}","number":"0042"}}"#)
    };
    let take = |key: &str| format!(r#"{{"key":"{key}"}}"#);
    let mut said = vec![];
    let state = |said: &mut Vec<String>| {
        for path in [HELLO, "/v1/machine", "/v1/repos", "/"] {
            said.push(send("GET", path, ""));
        }
        said.push(send("POST", ASK, &ask("other", VERSION)));
        said.push(send("POST", ASK, &ask("k", VERSION + 1)));
        said.push(send("POST", ASK, "{"));
        said.push(send("POST", TAKE, &take("wrong-key")));
        said.push(send("POST", TAKE, "{\"key\":"));
        said.push(send("POST", DONE, &take("wrong-key")));
    };
    said.push(send("POST", ASK, &ask("k", VERSION)));
    state(&mut said);
    said.push(send("POST", TAKE, &take("k")));
    assert!(w.door.say(w.door.asked().unwrap().id, true));
    state(&mut said);
    let given = send("POST", TAKE, &take("k"));
    assert!(given.starts_with("HTTP/1.1 200") && given.contains(TOKEN) && given.contains(TRACKER));
    assert!(!given.contains("made-up-pairing"));
    said.push(send("POST", TAKE, &take("k")));
    state(&mut said);
    for s in said {
        assert!(!s.contains("made-up") && !s.contains("0042"), "{s}");
    }
}

#[test]
fn whois_that_does_not_answer_or_a_tagged_computer_opens_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let says = |status: &str, whois: &str| {
        let at = dir.path().join("tailscale");
        program(&at, &format!("#!/bin/sh\ncase $1 in status) echo '{status}' ;; *) {whois} ;; esac\n")).me()
    };
    let me = |more: &str| {
        format!(
            r#"{{"BackendState":"Running","Self":{{"UserID":1,"DNSName":"desk.x.","TailscaleIPs":["127.0.0.1"]{more}}}}}"#
        )
    };
    assert!(says(&me(""), OWN).is_ok());
    assert_eq!(says(&me(""), "exit 1"), Err(Off::Silent));
    assert_eq!(says(&me(""), "echo '{}'"), Err(Off::Silent));
    assert_eq!(says(&me(r#","Tags":["tag:ci"]"#), OWN), Err(Off::Tagged));
    assert_eq!(says(r#"{"BackendState":"Stopped"}"#, OWN), Err(Off::Silent));
    assert_eq!(Tailnet::asks(dir.path().join("none")).me(), Err(Off::Silent));
}

#[test]
fn only_the_persons_own_computers_that_are_on_are_listed() {
    let dir = tempfile::tempdir().unwrap();
    let peer = |key: &str, more: &str| {
        format!(
            r#""{key}":{{"DNSName":"{key}.x.","TailscaleIPs":["fd7a:115c:a1e0::1","100.64.0.9"],{more}}}"#
        )
    };
    let peers = [
        peer("studio", r#""UserID":1,"OS":"macOS","Online":true"#),
        peer("desk", r#""UserID":1,"OS":"linux","Online":true"#),
        peer("asleep", r#""UserID":1,"OS":"linux","Online":false"#),
        peer("phone", r#""UserID":1,"OS":"iOS","Online":true"#),
        peer("ci", r#""UserID":1,"OS":"linux","Online":true,"Tags":["tag:ci"]"#),
        peer("eves", r#""UserID":2,"OS":"linux","Online":true"#),
    ];
    let status = format!(
        r#"{{"BackendState":"Running","Self":{{"UserID":1,"DNSName":"mac.x.","OS":"macOS","TailscaleIPs":["100.64.0.1"]}},"Peer":{{{}}}}}"#,
        peers.join(",")
    );
    let at = dir.path().join("tailscale");
    let all = program(&at, &format!("#!/bin/sh\necho '{status}'\n")).computers().unwrap();
    assert_eq!(all.here.name, "mac");
    let names: Vec<_> = all.others.iter().map(|c| (c.name.as_str(), c.address.to_string())).collect();
    assert_eq!(names, [("desk", "100.64.0.9".into()), ("studio", "100.64.0.9".to_string())]);
}
