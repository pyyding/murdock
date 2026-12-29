//! Laws: what `setup apply` writes is what its plan said, after a yes to that plan; done again it
//! writes nothing; `setup clear` leaves every file as it was before, with whatever the person wrote
//! since; git sees none of it; it holds in the repositories the person picked and nowhere else; and
//! `setup share`, later and apart, is taken out again by `setup unshare` and touches nothing of theirs.
//!
//! Source: decided 2026-12-13 (a teammate sees none of it, and one step takes it out and leaves the person's own text) and
//! 2026-12-15 (only in the picked repositories, and one way to set it up); `docs/agent-setup.md`.
//! Domain: two picked checkouts, a third that is not picked, and a home of its own, with instruction
//! files that are missing, empty, with no last newline, with CRLF, that already carry our lines or an
//! older version's, or carry half of them; a config that has comments and settings of its
//! own; answers drawn from all of them; the commands run from a folder that is no repository. Held
//! apart: two runs at once (`config::edit_config`'s lock).
//! Reference: the files themselves, read before and after.
//! Production path: the binary.
//! Prove it rejects: `a_changed_word_would_be_seen`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use murdock_core::brand::{ENV_PREFIX, ID};
use murdock_core::env_var;
use proptest::prelude::*;

const OPEN: &str = "<!-- murdock:pointer -->";
const CLOSE: &str = "<!-- /murdock:pointer -->";

struct World {
    tmp: tempfile::TempDir,
}

/// A folder that is no repository, where a person may start their agent.
const ELSEWHERE: &str = "elsewhere";

struct Ran {
    out: String,
    code: i32,
}

type Files = BTreeMap<PathBuf, String>;

impl World {
    fn new(codex: Option<&str>, config: Option<&str>, team: Option<&str>) -> World {
        let w = World { tmp: tempfile::tempdir().unwrap() };
        for dir in [".codex", ".claude", "run", &format!(".config/{ID}")] {
            std::fs::create_dir_all(w.home().join(dir)).unwrap();
        }
        std::fs::create_dir_all(w.tmp.path().join(ELSEWHERE)).unwrap();
        std::fs::write(w.home().join(".gitconfig"), "[user]\nname = Me\nemail = me@example.com\n").unwrap();
        std::fs::write(w.home().join("mine.md"), "Check the names.\n").unwrap();
        if let Some(t) = codex {
            std::fs::write(w.codex(), t).unwrap();
        }
        // The two the person picked; `three` is a clone they did not.
        let picked: String = ["one", "two"]
            .map(|r| {
                format!(
                    "[[repos]]\nprovider = \"github\"\nworkspace = \"acme\"\nrepo = \"{r}\"\npath = \"{}\"\n\n",
                    w.repo(r).display()
                )
            })
            .concat();
        std::fs::write(w.config(), format!("{}{picked}", config.unwrap_or_default())).unwrap();
        for repo in ["one", "two", "three"] {
            let at = w.repo(repo);
            std::fs::create_dir_all(&at).unwrap();
            w.git(repo, &["init", "-q", "-b", "main"]);
            w.git(repo, &["remote", "add", "origin", &format!("git@github.com:acme/{repo}.git")]);
            std::fs::write(at.join("review.md"), "Look at the tests.\n").unwrap();
            if let Some(t) = team {
                std::fs::write(at.join("AGENTS.md"), t).unwrap();
            }
            w.git(repo, &["add", "."]);
            w.git(repo, &["commit", "-q", "-m", "Start"]);
        }
        w
    }

    fn home(&self) -> PathBuf {
        self.tmp.path().join("home")
    }
    fn repo(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }
    fn codex(&self) -> PathBuf {
        self.home().join(".codex/AGENTS.md")
    }
    fn config(&self) -> PathBuf {
        self.home().join(".config").join(ID).join("config.toml")
    }

    fn git(&self, repo: &str, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(self.repo(repo))
            .args(args)
            .env("HOME", self.home())
            .env_remove("XDG_CONFIG_HOME")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn run(&self, repo: &str, args: &[&str]) -> Ran {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_murdock"));
        for (name, _) in std::env::vars_os() {
            let name = name.to_string_lossy().into_owned();
            if name.starts_with(ENV_PREFIX) || name.starts_with("XDG_") || name == "CODEX_HOME" {
                cmd.env_remove(name);
            }
        }
        let out = cmd
            .args(args)
            .current_dir(self.repo(repo))
            .env("HOME", self.home())
            .env_remove("CLAUDE_CONFIG_DIR")
            .env("XDG_RUNTIME_DIR", self.home().join("run"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(env_var!("INSTANCE"), "")
            .env(env_var!("SECRETS"), "file")
            .env(env_var!("FORGE"), "fake")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        Ran { out: text(&out.stdout) + &text(&out.stderr), code: out.status.code().unwrap_or(-1) }
    }

    /// The plan, then the yes to it. `None` where there was nothing to ask.
    fn yes(&self, repo: &str, args: &[&str]) -> Option<String> {
        let before = self.files();
        let asked = self.run(repo, args);
        assert_eq!(before, self.files(), "a plan changed something: {args:?}");
        if asked.code == 0 {
            return None;
        }
        assert_eq!(asked.code, 3, "{args:?}: {}", asked.out);
        let re = regex::Regex::new(r"run it again with --yes=([0-9a-f]+)").unwrap();
        let code = format!("--yes={}", &re.captures(&asked.out).expect("a code")[1]);
        let done = self.run(repo, &[args, &[&code]].concat());
        assert_eq!(done.code, 0, "{args:?}: {}", done.out);
        Some(asked.out)
    }

    /// Every file a setup could touch, by path. An empty one is none: it says as much.
    fn files(&self) -> Files {
        fn walk(dir: &Path, out: &mut Files) {
            for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = f.path();
                let name = f.file_name().to_string_lossy().into_owned();
                // Git's own, but for what a setup may write there; caches and state; the config's lock.
                if path.is_dir() {
                    let skip = ["objects", "refs", "logs", "hooks", ".cache", ".local", "Library", "run", ID];
                    if !skip.contains(&name.as_str()) || path.ends_with(format!(".config/{ID}")) {
                        walk(&path, out);
                    }
                } else if !name.ends_with(".lock") && name != "index" {
                    let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
                    if !text.trim().is_empty() {
                        out.insert(path, text);
                    }
                }
            }
        }
        let mut out = Files::new();
        walk(self.tmp.path(), &mut out);
        out
    }

    fn rules(&self, repo: &str) -> String {
        let ran = self.run(repo, &["rules"]);
        assert_eq!(ran.code, 0, "{}", ran.out);
        ran.out
    }

    fn seen_by_git(&self) -> String {
        ["one", "two", "three"].map(|r| self.git(r, &["status", "--porcelain"])).concat()
    }

    /// The person's own files, outside every repository.
    fn theirs(&self) -> Files {
        self.files().into_iter().filter(|(p, _)| p.starts_with(self.home())).collect()
    }
}

const TEXTS: [Option<&str>; 8] = [
    None,
    Some(""),
    Some("Keep it short"),
    Some("Keep it short\n"),
    Some("# Mine\r\n\r\n- Keep it short\r\n"),
    Some("# Mine\n\n- Keep it short\n\n\n"),
    Some("# Mine\n\n```\n<!-- a comment -->\n```\n"),
    Some("Ü and 日本\n\tindented"),
];

const CONFIGS: [Option<&str>; 3] = [
    None,
    Some("# mine\n[ui]\ntheme = \"paper\" # light\n\n"),
    Some("merge = \"squash\"\n\n[checks.lint]\ncommand = \"lint {files}\"\n\n"),
];

/// The last goes with no other (`off_goes_with_no_other_answer`).
const ANSWERS: [&str; 7] = [
    "descriptions=commits",
    "descriptions.rules=HOME/mine.md",
    "push=draft",
    "push=branch",
    "push=ask",
    "push=open",
    "local_prs=off",
];

fn answers(w: &World, picks: &[usize]) -> Vec<String> {
    let home = w.home().display().to_string();
    let mut out: Vec<String> = vec!["setup".into(), "apply".into(), "local_prs=on".into()];
    let off = ANSWERS.len() - 1;
    let picks: &[usize] = if picks.contains(&off) { &[off] } else { picks };
    out.extend(picks.iter().map(|i| ANSWERS[*i].replace("HOME", &home)));
    out
}

fn strs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 40, max_shrink_iters: 60, ..ProptestConfig::default() })]

    /// Set up, set up again, cleared: as it was, whatever was there.
    #[test]
    fn clear_puts_back_every_file(
        codex in 0..TEXTS.len(),
        config in 0..CONFIGS.len(),
        picks in proptest::collection::vec(0..ANSWERS.len(), 0..5),
        added in any::<bool>(),
    ) {
        let w = World::new(TEXTS[codex], CONFIGS[config], Some("# Team\n"));
        let before = w.files();
        let mut args = answers(&w, &picks);
        args.extend(["--agent", "claude", "--agent", "codex"].map(String::from));
        w.yes(ELSEWHERE, &strs(&args));
        let after = w.files();
        prop_assert_eq!(w.seen_by_git(), "", "git sees it");
        prop_assert!(w.yes(ELSEWHERE, &strs(&args)).is_none(), "a second time writes again");
        prop_assert_eq!(&after, &w.files());

        let mut expect = before;
        if added && let Ok(text) = std::fs::read_to_string(w.codex()) {
            let text = format!("{text}\nWritten since.\n");
            std::fs::write(w.codex(), &text).unwrap();
            let was = expect.get(&w.codex()).cloned().unwrap_or_default();
            let gap = if was.is_empty() || was.ends_with('\n') { "" } else { "\n" };
            expect.insert(w.codex(), format!("{was}{gap}\nWritten since.\n"));
        }
        w.yes(ELSEWHERE, &["setup", "clear"]);
        let squeezed = |f: &Files| -> Files {
            f.iter().map(|(p, t)| (p.clone(), if added && *p == w.codex() { t.split_whitespace().collect::<Vec<_>>().join(" ") } else { t.clone() })).collect()
        };
        prop_assert_eq!(squeezed(&w.files()), squeezed(&expect));
        prop_assert!(w.rules("one").contains("not set up"));
    }

    /// Saved in a repository for its team, later: taken out again, the repository is as it was, and
    /// none of the person's own files is touched either way.
    #[test]
    fn unshare_puts_back_a_teams_files(
        team in 0..TEXTS.len(),
        picks in proptest::collection::vec(0..5usize, 0..3),
        mine_first in any::<bool>(),
    ) {
        let w = World::new(None, None, TEXTS[team]);
        if mine_first {
            let mut args = answers(&w, &picks);
            args.extend(["--agent", "claude"].map(String::from));
            w.yes(ELSEWHERE, &strs(&args));
        }
        let before = w.files();
        let theirs = w.theirs();
        w.yes("one", &["setup", "share"]);
        prop_assert_eq!(&theirs, &w.theirs(), "sharing changed a file of the person's");
        prop_assert!(w.rules("one").contains(if mine_first { "(yours)" } else { "the team's" }), "{}", w.rules("one"));
        prop_assert!(w.yes("one", &["setup", "share"]).is_none());
        let dir = w.repo("one").display().to_string();
        w.yes(ELSEWHERE, &["setup", "unshare", &dir]);
        prop_assert_eq!(w.files(), before);
    }

    /// Whatever the answers, the setup holds in the repositories the person picked, and nowhere else.
    #[test]
    fn it_holds_where_it_was_picked_alone(picks in proptest::collection::vec(0..ANSWERS.len() - 1, 0..4)) {
        let w = World::new(None, None, None);
        let mut args = answers(&w, &picks);
        args.extend(["--agent", "codex"].map(String::from));
        w.yes(ELSEWHERE, &strs(&args));
        prop_assert_eq!(w.rules("one"), w.rules("two").replace("for two", "for one"));
        prop_assert!(w.rules("one").contains("(yours)"));
        prop_assert!(w.rules("three").contains("not one of the repositories"), "{}", w.rules("three"));
        let hidden = std::fs::read_to_string(w.config()).unwrap().replacen("repo = \"two\"\n", "repo = \"two\"\nhidden = true\n", 1);
        std::fs::write(w.config(), hidden).unwrap();
        prop_assert!(w.rules("two").contains("not one of the repositories"));
    }
}

/// The new default is a yes to a plan that says so. An older setup, or one switched off, is given none by any other.
#[test]
fn a_draft_is_agreed_to_only_by_a_plan_that_says_so() {
    let unasked = |out: &str| out.contains("without asking") && out.contains("draft pull request for each");
    let agent = ["setup", "apply", "--agent", "claude"];
    // What was there, what is typed, and whether drafts then go up unasked.
    for (was, typed, goes) in [
        ("", "", true),
        ("", "push=draft", true),
        ("", "push=ask", false),
        ("", "descriptions=commits", true),
        ("", "local_prs=off", false),
        ("local_prs = \"on\"", "", false),
        ("local_prs = \"on\"", "descriptions=commits", false),
        ("local_prs = \"on\"\npush = \"ask\"", "push=draft", true),
        ("local_prs = \"on\"\npush = \"Draft\"", "", false),
        ("push = \"draft\"", "", true),
        ("local_prs = \"disabled\"\npush = \"draft\"", "", false),
        ("local_prs = \"on\"\npush = \"open\"", "", false),
        ("local_prs = \"off\"", "local_prs=on", false),
        ("local_prs = \"off\"", "local_prs=on push=draft", true),
    ] {
        let set = format!("[workflow]\n{was}\n\n");
        let w = World::new(None, (!was.is_empty()).then_some(set.as_str()), None);
        let before = w.rules("one");
        assert!(!before.contains("push --draft"), "{was}: {before}");
        let args: Vec<&str> = agent.into_iter().chain(typed.split_whitespace()).collect();
        let plan = w.yes(ELSEWHERE, &args).unwrap_or_default();
        assert_eq!(unasked(&plan), goes, "{was} {typed}: {plan}");
        assert_eq!(w.rules("one").contains("push --draft` without asking"), goes, "{was} {typed}");
    }
    let w = World::new(None, None, None);
    w.yes(ELSEWHERE, &agent);
    w.yes(ELSEWHERE, &["setup", "clear"]);
    assert!(unasked(&w.yes(ELSEWHERE, &agent).unwrap()), "after a clear it is a first setup again");
}

#[test]
fn off_goes_with_no_other_answer() {
    let w = World::new(None, None, None);
    let before = w.files();
    for (typed, says) in [
        ("local_prs=off push=draft", "push=draft would do nothing"),
        ("descriptions=commits local_prs=off", "descriptions=commits would do nothing"),
    ] {
        let ran = w.run(
            ELSEWHERE,
            &["setup", "apply", "--agent", "claude"].into_iter().chain(typed.split(' ')).collect::<Vec<_>>(),
        );
        assert!(
            ran.code == 2 && ran.out.contains(says) && ran.out.contains("nothing was changed"),
            "{}",
            ran.out
        );
        assert_eq!(before, w.files());
    }
}

/// Said by what is kept here, and only of a connection whose pictures go nowhere.
#[test]
fn the_plan_says_where_pictures_stay_on_this_computer() {
    let on = |more: &str| format!("[[connections]]\nname = \"work\"\nprovider = \"bitbucket\"\n{more}\n");
    let line = "stay on this computer for work: `";
    for (more, stays) in [("", false), ("downloads = false", true)] {
        let config = on(more);
        let w = World::new(None, Some(&config), None);
        let picked = std::fs::read_to_string(w.config())
            .unwrap()
            .replace("provider = \"github\"", "provider = \"bitbucket\"");
        std::fs::write(w.config(), picked).unwrap();
        let plan = w.run(ELSEWHERE, &["setup", "apply", "--agent", "claude"]);
        assert_eq!(plan.out.contains(line), stays, "{more}: {}", plan.out);
        assert!(!plan.out.to_lowercase().contains("extension"), "{}", plan.out);
    }
}

/// A run that stopped after any of its writes is finished by running it again.
#[test]
fn a_run_that_stopped_is_finished_by_the_next() {
    let w = World::new(TEXTS[3], CONFIGS[1], None);
    let mine = format!("descriptions.rules={}", w.home().join("mine.md").display());
    let args = &["setup", "apply", "push=draft", &mine, "--agent", "claude", "--agent", "codex"][..];
    let before = w.files();
    w.yes(ELSEWHERE, args);
    let after = w.files();
    let changed: Vec<&PathBuf> = after.keys().filter(|p| before.get(*p) != after.get(*p)).collect();
    assert!(changed.len() >= 3, "{changed:?}");
    for missing in 0..1u32 << changed.len() {
        for (i, path) in changed.iter().enumerate() {
            match (missing >> i & 1 == 1, before.get(*path)) {
                (true, None) => drop(std::fs::remove_file(path)),
                (true, Some(was)) => std::fs::write(path, was).unwrap(),
                (false, _) => std::fs::write(path, &after[*path]).unwrap(),
            }
        }
        if std::fs::read_to_string(w.config()).unwrap() == before[&w.config()] {
            assert!(w.rules("one").contains("not set up"), "half a setup gives no rules");
        }
        w.yes(ELSEWHERE, args);
        assert_eq!(w.files(), after, "{missing:b}");
    }
}

/// Nothing at all is written where one of the files cannot be.
#[test]
fn one_file_that_cannot_be_written_stops_them_all() {
    use std::os::unix::fs::PermissionsExt;
    let w = World::new(TEXTS[3], CONFIGS[1], None);
    let args = ["setup", "apply", "local_prs=on", "--agent", "claude", "--agent", "codex"];
    for dir in [w.home().join(".codex"), w.config().parent().unwrap().to_path_buf()] {
        let before = w.files();
        let asked = w.run(ELSEWHERE, &args);
        let code = asked.out.split("--yes=").nth(1).unwrap()[..8].to_string();
        // not started: a folder
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let done = w.run(ELSEWHERE, &[&args[..], &[&format!("--yes={code}")]].concat());
        // not started: a folder
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_ne!(done.code, 0, "{}", done.out);
        assert!(done.out.contains("nothing was written"), "{}", done.out);
        assert_eq!(before, w.files(), "{}", dir.display());
    }
}

/// A yes to a plan nobody has read is none, and what cannot be is refused whole.
#[test]
fn nothing_is_written_without_a_plan_and_a_yes() {
    let w = World::new(Some("# Mine\n<!-- murdock:pointer -->\nhalf\n"), None, Some("# Team\n"));
    let before = w.files();
    let team_file = w.repo("one").join("AGENTS.md").display().to_string();
    let pointer = format!("setup apply local_prs=on --pointer {team_file}");
    let rules = format!("setup apply descriptions.rules={team_file} --agent claude");
    for (args, code) in [
        ("setup", 0),
        ("rules", 0),
        ("setup apply local_prs=on --agent claude --yes", 2),
        ("setup apply local_prs=on --agent claude --yes=00000000", 3),
        ("setup apply local_prs=on", 2),
        ("setup apply local_prs=on --agent codex", 2),
        ("setup apply local_prs=on --agent other", 2),
        ("setup apply push=nightly --agent claude", 2),
        ("setup apply colour=red --agent claude", 2),
        ("setup apply descriptions.rules=no-such-file.md --agent claude", 2),
        (&pointer, 2),
        (&rules, 2),
        ("setup clear --yes", 2),
        ("setup clear", 0),
        ("setup share --yes", 2),
        ("setup share", 1),
        ("setup --share", 2),
        ("setup undo", 2),
    ] {
        let ran = w.run(ELSEWHERE, &args.split(' ').collect::<Vec<_>>());
        assert_eq!(ran.code, code, "{args}: {}", ran.out);
        assert_eq!(before, w.files(), "{args}");
    }
}

/// What the guide says to run is run as it stands there, from a folder that is no repository, and
/// ends with a plan.
#[test]
fn the_guides_own_command_shows_a_plan() {
    let w = World::new(None, None, Some("# Team\n"));
    let guide = w.run(ELSEWHERE, &["setup"]).out;
    assert!(guide.contains("/one") && guide.contains("/two") && !guide.contains("/three"), "{guide}");
    let line = guide.lines().find(|l| l.contains(" setup apply") && l.contains("--agent YOU")).unwrap();
    let typed = line.split_once("setup apply").unwrap().1.replace("YOU", "claude");
    let args: Vec<&str> = ["setup", "apply"].into_iter().chain(typed.split_whitespace()).collect();
    let plan = w.run(ELSEWHERE, &args);
    assert_eq!(plan.code, 3, "{line}");
    // The plan is the first answer's text: what it does, from where, how, and how to clear it.
    // Leave room for two source notes, the three choices and code fences.
    assert!(plan.out.lines().count() <= 14, "{}", plan.out);
    for part in [
        "rules",
        "Instructions found",
        "AGENTS.md",
        "Local pull requests",
        "without asking",
        "setup clear",
        "Settings › Agents",
        "setup share",
    ] {
        assert!(plan.out.contains(part), "{part}: {}", plan.out);
    }
}

/// What is the person's alone stays theirs when the setup is saved for a team, and still wins for them.
#[test]
fn a_file_of_mine_is_not_made_the_teams() {
    let w = World::new(None, None, Some("# Team\n"));
    let mine = w.home().join("mine.md").display().to_string();
    let rules = format!("descriptions.rules={mine}");
    w.yes(ELSEWHERE, &["setup", "apply", &rules, "descriptions=agent", "push=open", "--agent", "claude"]);
    w.yes("one", &["setup", "share"]);
    let team = std::fs::read_to_string(w.repo("one").join(format!(".{ID}/workflow.toml"))).unwrap();
    assert!(
        team.contains("descriptions = \"agent\"") && !team.contains("mine.md") && !team.contains("push"),
        "{team}"
    );
    assert!(w.run("one", &["pr", "conventions"]).out.contains("Check the names"), "still mine");
    // Left for oneself is not left for everybody.
    let w = World::new(None, None, None);
    w.yes(ELSEWHERE, &["setup", "apply", "local_prs=off", "--agent", "claude"]);
    w.yes("one", &["setup", "share"]);
    let team = std::fs::read_to_string(w.repo("one").join(format!(".{ID}/workflow.toml"))).unwrap();
    assert!(team.contains("local_prs = \"on\""), "{team}");
}

/// A team's setup is the repository's: clearing one's own leaves it, and says so.
#[test]
fn clear_leaves_a_teams_setup() {
    let w = World::new(None, None, None);
    w.yes(ELSEWHERE, &["setup", "apply", "--agent", "claude"]);
    w.yes("one", &["setup", "share"]);
    let repo: Files = w.files().into_iter().filter(|(p, _)| p.starts_with(w.repo("one"))).collect();
    // Said before the yes, from anywhere: its rules hold there again.
    let elsewhere = w.run(ELSEWHERE, &["setup", "clear"]).out;
    assert!(elsewhere.contains("shared setup in one stays"), "{elsewhere}");
    let plan = w.yes("one", &["setup", "clear"]).unwrap();
    assert!(!plan.contains("workflow.toml") && plan.contains("stays"), "{plan}");
    let done = w.run("one", &["setup", "clear"]);
    assert!(done.out.contains("Nothing to clear") && done.out.contains("stays"), "{}", done.out);
    let now: Files = w.files().into_iter().filter(|(p, _)| p.starts_with(w.repo("one"))).collect();
    assert_eq!(repo, now);
    assert!(w.rules("one").contains("the team's"));
}

/// An agent in a folder of a repository names a file as the root's instructions do.
#[test]
fn a_file_is_found_from_the_root_too() {
    let w = World::new(None, None, None);
    std::fs::create_dir(w.repo("one/packages")).unwrap();
    std::fs::write(w.repo("one/titles.md"), "Keep titles short.\n").unwrap();
    let args = ["setup", "apply", "descriptions.rules=titles.md", "--agent", "claude"];
    assert_eq!(w.run("one/packages", &args).code, 3);
}

/// Lines of an older version are brought up to date, and the person is told that they are old.
#[test]
fn old_lines_are_said_and_mended() {
    let old = format!("# Mine\n\n{OPEN}\nRun something older.\n{CLOSE}\n\nAfter.\n");
    let w = World::new(Some(&old), None, None);
    w.yes(ELSEWHERE, &["setup", "apply", "--agent", "claude"]);
    let now = std::fs::read_to_string(w.codex()).unwrap();
    assert!(!now.contains("older") && now.contains("After.\n"), "{now}");
    std::fs::write(w.codex(), &old).unwrap();
    assert!(w.rules("one").contains("Out of date"), "{}", w.rules("one"));
    w.yes(ELSEWHERE, &["setup", "apply"]);
    assert!(!w.rules("one").contains("Out of date"));
    w.yes(ELSEWHERE, &["setup", "clear"]);
    let left = std::fs::read_to_string(w.codex()).unwrap();
    assert_eq!(left.split_whitespace().collect::<Vec<_>>(), ["#", "Mine", "After."]);
}

/// It is off in the app, so no agent is told of it.
#[test]
fn the_rules_name_no_reach() {
    let w = World::new(None, None, None);
    w.yes(ELSEWHERE, &["setup", "apply", "--agent", "claude"]);
    let says = w.rules("one").to_lowercase();
    assert!(
        says.contains("always") && !says.contains("reach (") && !says.contains("intel entrypoints"),
        "{says}"
    );
}

#[test]
fn a_changed_word_would_be_seen() {
    let w = World::new(TEXTS[3], CONFIGS[1], None);
    let before = w.files();
    std::fs::write(w.codex(), "Keep it  short\n").unwrap();
    assert_ne!(before, w.files());
}
