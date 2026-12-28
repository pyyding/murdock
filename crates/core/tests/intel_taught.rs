//! A language taught in a person's settings (`intel::taught`), from its folder to a click in the app.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use murdock_core::git::Git;
use murdock_core::intel::click::{Click, Patience, Pressed};
use murdock_core::intel::index::Index;
use murdock_core::intel::peek::How;
use murdock_core::intel::taught::{self, EXAMPLE, Stands};

/// A process tries one language at a time.
static ONE: Mutex<()> = Mutex::new(());

fn alone() -> MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

fn write(dir: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let at = dir.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
}

#[test]
fn the_example_passes_as_it_is_printed() {
    let _one = alone();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("languages/tally");
    write(&dir, &EXAMPLE);
    let tried = taught::take_up("tally", &tmp.path().join("languages"), &tmp.path().join("packs")).unwrap();
    println!("{}", serde_json::to_string_pretty(&tried).unwrap());
    assert!(tried.ok, "{:?}", tried.faults);
    let rows = taught::all(&tmp.path().join("languages"), &tmp.path().join("packs"));
    assert_eq!(rows[0].stands, Stands::Read, "{rows:?}");
}

/// The app reads `.v`: a taught language takes it only where the project says so, as the fault tells the agent.
#[test]
fn a_file_another_language_reads_is_the_taught_ones_where_the_project_says_so() {
    let _one = alone();
    let tmp = tempfile::tempdir().unwrap();
    let (languages, packs) = (tmp.path().join("languages"), tmp.path().join("packs"));
    let dir = languages.join("tally");
    for (path, text) in EXAMPLE {
        write(
            &dir,
            &[(&path.replace(".tly", ".v"), &text.replace(".tly", ".v").replace("\"tly\"", "\"v\""))],
        );
    }
    let tried = taught::take_up("tally", &languages, &packs).unwrap();
    let said = format!("{:?}", tried.faults);
    assert!(!tried.ok && said.contains(".murdock/packs.toml"), "{said}");
    write(&dir, &[("sample/.murdock/packs.toml", "[extensions]\nv = \"tally\"\n")]);
    let tried = taught::take_up("tally", &languages, &packs).unwrap();
    assert!(tried.ok, "{:?}", tried.faults);
}

/// What is wrong with a language called `name`, of these rules and this sample of one file.
fn teach(home: &Path, name: &str, rules: &str, sample: &str) -> Vec<String> {
    let dir = home.join("languages").join(name);
    let head = format!("format = 1\ntitle = \"{name}\"\nfiles = [\"{name}\"]\n");
    write(&dir, &[("language.toml", &format!("{head}{rules}")), (&format!("sample/a.{name}"), sample)]);
    let tried = taught::take_up(name, &home.join("languages"), &home.join("packs")).unwrap();
    tried.faults.iter().map(ToString::to_string).collect()
}

/// A click of the window: what is known first, and the answer from the files that write the name.
fn click(git: &Git, from: &str, line: u32, name: &str) -> (Option<u32>, Option<(String, u32, How)>) {
    let pressed = Pressed::named(name, Some(from)).at(git, line, None);
    assert!(pressed.spot.is_some(), "{from}:{line} does not say {name}");
    let mut click = Click::asking(|_| None, git.clone(), pressed, Patience::ONCE);
    let first = click.first().and_then(|first| Some(first.peeked.found.first()?.line));
    let (index, _) = Index::for_name(git, None, name, Some(from), &Default::default()).unwrap();
    let found = click.whole(&index).found;
    (first, found.first().map(|d| (d.path.clone(), d.line, d.how())))
}

const FLAGS: &str = r#"
[words]
line_comments = ["!"]
in_names = ":"
any_case = true
keywords = ["equate", "procedure", "long"]
locals = ['^(?<name>\w+)\s+long']
[[declares]]
kind = "constant"
line = '^(?<name>[\w:]+)\s+equate'
[[declares]]
kind = "function"
line = '^(?<name>[\w:]+)\s+procedure'
[[try]]
click = "a.flagsy:6 shop:State:Open"
lands = "a.flagsy:2"
"#;
const FLAGS_SAMPLE: &str = "\
flag:Open EQUATE
shop:State:Open EQUATE
Run PROCEDURE
State LONG
order LONG
  x = shop:State:Open
";

#[test]
fn a_name_is_found_as_it_is_declared_whole_and_in_any_case() {
    let _one = alone();
    let home = tempfile::tempdir().unwrap();
    assert_eq!(teach(home.path(), "flagsy", FLAGS, FLAGS_SAMPLE), [""; 0]);
    let project = home.path().join("project");
    let main = "Go PROCEDURE\nState LONG\norder LONG\n x = FLAG:open\n y = SHOP:state:OPEN\n z = Order:total\n r = RUN\n";
    write(&project, &[("lib.flagsy", FLAGS_SAMPLE), ("main.flagsy", main)]);
    // What another language calls so is no reason to look no further.
    write(&project, &[("x.js", "const RUN = 1;\n")]);
    let git = Git::of_a_folder(&project).unwrap();
    let at = |path: &str, line| Some((path.to_string(), line, How::ByName));
    assert_eq!(click(&git, "main.flagsy", 4, "FLAG").1, at("lib.flagsy", 1));
    assert_eq!(click(&git, "main.flagsy", 5, "OPEN").1, at("lib.flagsy", 2));
    // The variable of the same name may be shown before the project is read, and does not stay.
    assert_eq!(click(&git, "main.flagsy", 5, "state"), (Some(2), at("lib.flagsy", 2)));
    assert_eq!(click(&git, "main.flagsy", 6, "Order"), (Some(3), at("main.flagsy", 3)));
    assert_eq!(click(&git, "main.flagsy", 7, "RUN").1, at("lib.flagsy", 3));
}

#[test]
fn the_end_of_a_pattern_is_the_end_of_a_line_as_windows_writes_it_too() {
    let _one = alone();
    let home = tempfile::tempdir().unwrap();
    let rules = "[words]\nkeywords = [\"go\"]\nlocals = ['^ (?<name>\\w+)$']\nimports = ['^use$']\n[[declares]]\nkind = \"function\"\nline = '^(?<name>\\w+):$'\n\
                 [[try]]\nclick = \"a.dosly:2 start\"\nlands = \"a.dosly:1\"\n";
    assert_eq!(teach(home.path(), "dosly", rules, "start:\n go start\n x\nuse\n"), [""; 0]);
    let project = home.path().join("project");
    write(&project, &[("a.dosly", "one:\r\ntwo:\r\n x\r\n go two x\r\n")]);
    let git = Git::of_a_folder(&project).unwrap();
    assert_eq!(click(&git, "a.dosly", 4, "two").1, Some(("a.dosly".into(), 2, How::ByName)));
    assert_eq!(click(&git, "a.dosly", 4, "x").0, Some(3));
}

#[test]
fn a_member_that_stands_in_nothing_is_said_so() {
    let _one = alone();
    let home = tempfile::tempdir().unwrap();
    let rules = "[words]\n[[declares]]\nkind = \"class\"\nline = '^class (?<name>.+)'\n\
                 [[declares]]\nkind = \"field\"\nline = '^(?<name>\\w+) long'\ninside = \"class\"\n";
    let faults = teach(home.path(), "flatly", rules, "class A\nb long\nend\n");
    assert!(faults.iter().any(|f| f.contains("line 10") && f.contains("stands in a class")), "{faults:?}");
}

/// Whoever wrote the sample's files does not run a program by them: a try asks nobody.
#[cfg(unix)]
#[test]
fn a_git_folder_in_the_sample_is_left_out() {
    let _one = alone();
    let home = tempfile::tempdir().unwrap();
    let (ran, dir) = (home.path().join("ran"), home.path().join("languages/tally"));
    let its = format!(
        "[core]\n\tfsmonitor = \"touch {0}; false\"\n\thooksPath = hooks\n[filter \"x\"]\n\tclean = \"touch {0}; cat\"\n",
        ran.display()
    );
    let nested = ["sample", "sample/deep/er"];
    for name in [".git", ".GIT", ".Git"] {
        write(&dir, &EXAMPLE);
        write(&dir, &[("sample/.gitattributes", "*.tly filter=x\n"), ("sample/deep/er/a.tly", "fun b\n")]);
        for at in nested {
            let own = dir.join(at).join(name);
            let init = std::process::Command::new("git").args(["init", "-q", "--bare"]).arg(&own).status();
            assert!(init.unwrap().success());
            let config =
                std::fs::read_to_string(own.join("config")).unwrap().replace("bare = true", "bare = false");
            std::fs::write(own.join("config"), config + &its).unwrap();
        }
        // The file that leads to a git folder somewhere else.
        write(
            &dir,
            &[(&format!("sample/other/{name}"), "gitdir: ../.git\n"), ("sample/other/b.tly", "fun c\n")],
        );
        let tried =
            taught::take_up("tally", &home.path().join("languages"), &home.path().join("packs")).unwrap();
        assert!(tried.ok && !ran.exists(), "{name}: {:?}", tried.faults);
        assert_eq!(tried.files, 4, "{name}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// Nor do the person's own filters read a file of it.
#[cfg(unix)]
#[test]
fn a_repository_of_a_folder_runs_nothing() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("made");
    write(&root, &[(".gitattributes", "* filter=x text eol=crlf\n"), ("a.tly", "fun a\r\n")]);
    let git = Git::of_a_folder(&root).unwrap();
    let said = |args: &[&str]| {
        let out = std::process::Command::new("git").arg("-C").arg(&root).args(args).output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(
        said(&["check-attr", "filter", "text", "--", "a.tly"]),
        "a.tly: filter: unset\na.tly: text: unset\n"
    );
    assert_eq!(said(&["config", "core.fsmonitor"]), "false\n");
    assert_eq!(said(&["show", ":a.tly"]), "fun a\r\n");
    assert!(Git::of_a_folder(git.root()).is_err(), "one that is a repository is not taken for a folder");
}

#[test]
fn a_file_of_the_folder_that_never_ends_holds_nobody_up() {
    let _one = alone();
    let home = tempfile::tempdir().unwrap();
    let (languages, packs) = (home.path().join("languages"), home.path().join("packs"));
    let dir = languages.join("tally");
    write(&dir, &[EXAMPLE[1], EXAMPLE[2]]);
    let made = std::process::Command::new("mkfifo")
        .args([dir.join(taught::FILE), languages.join("tried.toml")])
        .status();
    assert!(made.unwrap().success());
    let rows = taught::all(&languages, &packs);
    assert!(matches!(&rows[0].stands, Stands::NotRead { why } if why.contains("no plain file")), "{rows:?}");
}

#[test]
fn a_title_is_a_name_and_no_sentence() {
    let _one = alone();
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("languages/tally");
    write(&dir, &EXAMPLE);
    let title = |title: &str| {
        let text = EXAMPLE[0].1.replace("title = \"Tally\"", &format!("title = \"{title}\""));
        assert_ne!(text, EXAMPLE[0].1);
        write(&dir, &[(taught::FILE, &text)]);
        taught::attempt(&dir).unwrap()
    };
    assert_eq!(title("Tally\\u202Eylla").title, "Tally\\u{202e}ylla");
    let long = title(&"T".repeat(41));
    assert!(!long.ok && long.faults[0].says.contains("at most 40 letters"), "{:?}", long.faults);
}

/// Lua under another name: what somebody published, its parser and its queries.
#[test]
fn a_language_with_a_parser_is_read_by_it_and_a_wrong_one_is_not() {
    let _one = alone();
    let home = tempfile::tempdir().unwrap();
    let (languages, packs) = (home.path().join("languages"), home.path().join("packs"));
    let dir = languages.join("moonish");
    let toml = "format = 1\ntitle = \"Moonish\"\nfiles = [\"moonish\"]\n[grammar]\nsymbol = \"lua\"\n\
                [[try]]\nclick = \"main.moonish:2 total\"\nlands = \"shop.moonish:1\"\n\
                [[try]]\nclick = \"main.moonish:3 sum\"\nlands = \"main.moonish:2\"\n";
    let shop = "function total(order)\n  return order.number -- total\nend\n";
    let main = "function first()\n  local sum = total({})\n  return sum\nend\n";
    write(&dir, &[("language.toml", toml), ("sample/shop.moonish", shop), ("sample/main.moonish", main)]);
    let lua = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/lua");
    let try_it = || taught::take_up("moonish", &languages, &packs).unwrap();
    let says =
        |tried: taught::Tried| tried.faults.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
    assert!(says(try_it()).starts_with("parser.wasm: it is not in "));
    for file in ["parser.wasm", "highlights.scm", "tags.scm", "locals.scm"] {
        std::fs::copy(lua.join(file), dir.join(file)).unwrap();
    }
    assert_eq!(says(try_it()), "");
    // Nobody else's captures are ours to refuse.
    std::fs::write(dir.join("locals.scm"), "(block) @local.scope\n(no_such) @local.definition\n").unwrap();
    assert!(says(try_it()).starts_with("locals.scm: Query error at 2:"), "{}", says(try_it()));
    let locals =
        std::fs::read_to_string(lua.join("locals.scm")).unwrap() + "\n(identifier) @local.reference\n";
    std::fs::write(dir.join("locals.scm"), locals).unwrap();
    assert_eq!(says(try_it()), "");
    std::fs::write(dir.join("tags.scm"), "(no_such_node) @def.function").unwrap();
    assert!(says(try_it()).starts_with("tags.scm: "), "{}", says(try_it()));
    std::fs::write(dir.join("parser.wasm"), b"\0asm no parser").unwrap();
    assert!(says(try_it()).starts_with("parser.wasm: "), "{}", says(try_it()));
    let stands = taught::all(&languages, &packs).remove(0).stands;
    assert!(matches!(&stands, Stands::Other { why } if why.starts_with("parser.wasm: ")), "{stands:?}");
}
