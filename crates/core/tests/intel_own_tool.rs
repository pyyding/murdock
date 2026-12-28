//! What the `[tool]` of a taught language may say (`intel::exact::Row`), and what a try of it says. That it runs only by a
//! yes: `oracle_intel_own_tool.rs`.

mod support;

use std::path::{Path, PathBuf};

use murdock_core::intel::exact;
use murdock_core::intel::taught::{self, Stands, ToolClicked, Tried};
use support::tool::{FakeTool, files_of};
use support::write_program;

const TRY: &str = "[[try]]\nclick = \"use.ts:1 two\"\nlands = \"a.ts:2\"\n";
const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn languages(&self) -> PathBuf {
        taught::folder().unwrap()
    }

    fn take_up(&self, text: &str) -> Tried {
        let dir = self.languages().join("typescript");
        let sample =
            [("sample/a.ts", "const one = 1;\nconst two = 2;\n"), ("sample/use.ts", "two();\nthree();\n")];
        files_of(&dir, &[(taught::FILE, text)]);
        files_of(&dir, &sample);
        taught::take_up("typescript", &self.languages(), &self.dir.path().join("packs")).unwrap()
    }

    fn row(&self) -> Option<taught::Row> {
        taught::all(&self.languages(), &self.dir.path().join("packs")).into_iter().next()
    }
}

/// All that is wrong, with the tool's.
fn faults(tried: &Tried) -> Vec<String> {
    let its = tried.tool.iter().flat_map(|tool| &tool.faults);
    tried.faults.iter().chain(its).map(ToString::to_string).collect()
}

/// One test, as it has a home of its own.
#[test]
fn a_row_is_tried_and_what_is_wrong_with_it_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(home.join("bin")).unwrap();
    let shell =
        format!("#!/bin/sh\nfor last; do :; done\nPATH='{}/bin' exec /bin/sh -c \"$last\"\n", home.display());
    write_program(&home.join("shell"), &shell);
    // SAFETY: nothing else runs in this process yet.
    unsafe {
        std::env::set_var("SHELL", home.join("shell"));
        std::env::set_var("HOME", &home);
    }
    let fake = FakeTool::new();
    write_program(&home.join("bin/tstool"), &std::fs::read_to_string(fake.program()).unwrap());
    let home = Home { dir };
    let args = format!("args = ['{}']\n", fake.dir.path().display());
    let with = |tool: &str, tries: &str| format!("format = 1\n[tool]\n{tool}{tries}");
    let good = with(&format!("program = \"tstool\"\n{args}"), TRY);

    // Each a row that may not be used, and what is said of it.
    let part =
        |url: &str, sha: &str| format!("parts = [{{ url = \"{url}\", sha256 = \"{sha}\", bytes = 1 }}]\n");
    let fetch = |sha: &str, part: String| {
        format!("program = \"bin/t\"\n[tool.fetch.any]\nsha256 = \"{sha}\"\n{part}")
    };
    let wrong = [
        ("program = \"./tstool\"\n".into(), "by its name alone"),
        ("program = \"/usr/bin/tstool\"\n".into(), "by its name alone"),
        ("program = \"tstool --lsp\"\n".into(), "goes in `args`"),
        ("program = \"npx\"\nargs = [\"some-server\"]\n".into(), "npx runs, fetches or installs another"),
        ("program = \"sh\"\nargs = [\"-c\", \"x\"]\n".into(), "sh runs, fetches or installs another"),
        (
            "program = \"tstool\"\nneeds = { title = \"x\", program = \"npx\", args = [] }\n".into(),
            "unknown field `needs`",
        ),
        ("program = \"tstool\"\ninit = \"{\"\n".into(), "`init` is no JSON"),
        ("program = \"tstool\"\ncommand = \"x\"\n".into(), "unknown field `command`"),
        ("program = \"tstool\"\nfiles = { \"../x\" = \"\" }\n".into(), "unknown field `files`"),
        (fetch(SHA, part("http://example.org/t.tgz", SHA)), "only https is fetched"),
        (fetch(SHA, part("https://example.org/t.tgz, held to all", SHA)), "write it without spaces"),
        (fetch(SHA, part("https://example.org/t.tgz", "")), "write the sha256 of the file"),
        (fetch("later", part("https://example.org/t.tgz", SHA)), "`sha256` of a [tool.fetch…]"),
        (
            fetch(SHA, part("https://example.org/t.tgz", SHA)).replace("bin/t\"", "../t\""),
            "the path of the program in what is fetched",
        ),
    ];
    for (tool, says) in &wrong {
        let tried = home.take_up(&with(tool, TRY));
        let all = faults(&tried);
        assert!(!tried.ok && all.len() == 1 && all[0].contains(says), "{tool}: {all:?}");
        assert!(all[0].starts_with("language.toml, line "), "{all:?}");
        assert_eq!(exact::all_in(&home.languages()), [], "{tool}");
    }
    assert_eq!(fake.ran().len(), 0);

    // One that passes.
    let tried = home.take_up(&good);
    assert_eq!(faults(&tried), [""; 0]);
    let tool = tried.tool.unwrap();
    assert!(tool.ok && tool.runs.starts_with("tstool "), "{tool:?}");
    let click = ToolClicked { click: "use.ts:1 two".into(), says: Some("a.ts:2".into()), ok: true };
    assert_eq!(tool.clicks, [click]);
    let row = home.row().unwrap();
    assert!(row.is_only_a_tool && row.stands == Stands::Read, "{row:?}");
    assert_eq!(row.tool.unwrap().why, None);

    // The question shows what is set around it too.
    let env = home.take_up(&with(&format!("program = \"tstool\"\n{args}env = {{ MODE = \"fast\" }}\n"), TRY));
    assert!(env.tool.unwrap().runs.starts_with("MODE=fast tstool "));
    home.take_up(&good);

    // What was fetched for it goes with it, and nothing of a language whose name begins alike.
    let fetched = |name: &str| murdock_core::brand::data_dir().unwrap().join("tools").join(name);
    let (its, other) = (fetched("own-typescript-0123456789ab"), fetched("own-typescript-x-0123456789ab"));
    [&its, &other].iter().for_each(|at| std::fs::create_dir_all(at).unwrap());
    home.take_up(&good);
    assert_eq!((its.exists(), other.exists()), (false, true));

    // Written anew and not tried: what passed goes on, and it says so.
    std::fs::write(home.languages().join("typescript").join(taught::FILE), good.replace("tstool", "other"))
        .unwrap();
    let tool = home.row().unwrap().tool.unwrap();
    assert!(tool.runs.unwrap().starts_with("tstool "));
    assert!(tool.why.unwrap().contains("packs try typescript"));

    // Each fails in the try, and takes the row that passed with it.
    let cannot = "[[try]]\nclick = \"use.ts:2 three\"\nlands = \"a.ts:1\"\n";
    let fails: [(String, &str); 4] = [
        (good.replace("a.ts:2", "a.ts:1"), "it says a.ts:2"),
        (good.replace("\"tstool\"", "\"nowhere\""), "nowhere is not on this computer"),
        (
            format!("{good}{cannot}"),
            "it names no place. Where it cannot know this one, write `exact = false`",
        ),
        (with(&format!("program = \"tstool\"\n{args}"), ""), "nothing tries it"),
    ];
    for (text, says) in &fails {
        assert_eq!(faults(&home.take_up(&good)), [""; 0]);
        let tried = home.take_up(text);
        let all = faults(&tried);
        assert!(
            tried.tool.is_some_and(|tool| !tool.ok) && all.len() == 1 && all[0].contains(says),
            "{all:?}"
        );
        assert_eq!(exact::all_in(&home.languages()), [], "{says}");
        assert!(home.row().unwrap().tool.unwrap().why.unwrap().contains(says));
    }
    assert_eq!(faults(&home.take_up(&format!("{good}{cannot}exact = false\n"))), [""; 0]);

    // What builds a parser is the person's, wherever `PATH` leads.
    let project = home.dir.path().join("project");
    let made = std::process::Command::new("git").args(["init", "-q"]).arg(&project).status();
    assert!(made.unwrap().success());
    let of = |at: &Path| write_program(&at.join("tree-sitter"), "#!/bin/sh\n");
    let (theirs, others) = (home.dir.path().join("home/bin"), project.join("node_modules/.bin"));
    std::fs::create_dir_all(&others).unwrap();
    [&theirs, &others].into_iter().for_each(|at| of(at));
    let up: PathBuf = std::env::current_dir().unwrap().components().skip(1).map(|_| "..").collect();
    let relative = up.join(others.strip_prefix("/").unwrap());
    assert!(relative.join("tree-sitter").is_file());
    let path = std::env::join_paths([&relative, &others, &theirs]).unwrap();
    // SAFETY: nothing else runs in this process now.
    let was = std::env::var_os("PATH").unwrap();
    unsafe {
        std::env::set_var(
            "PATH",
            std::env::join_paths(std::env::split_paths(&path).chain(std::env::split_paths(&was))).unwrap(),
        )
    };
    let about = taught::about("tally", &home.languages(), Some(&project)).unwrap();
    assert_eq!(about.tree_sitter, Some(theirs.join("tree-sitter")));
    unsafe { std::env::set_var("PATH", was) };

    // Taken out, it is on no list until it is tried again.
    taught::remove("typescript", &home.languages(), &home.dir.path().join("packs")).unwrap();
    assert_eq!((exact::all_in(&home.languages()), home.row().is_none()), (Vec::new(), true));
    assert!(Path::new(&home.languages().join("typescript").join(taught::FILE)).is_file());
    assert_eq!(faults(&home.take_up(&good)), [""; 0]);
    assert_eq!(exact::all_in(&home.languages()).len(), 1);

    // Also where a part of its folder is not to be read.
    let part = home.languages().join("typescript/part");
    std::fs::create_dir(&part).unwrap();
    // not started: a folder
    let may = |mode| std::fs::set_permissions(&part, std::os::unix::fs::PermissionsExt::from_mode(mode));
    may(0o000).unwrap();
    taught::remove("typescript", &home.languages(), &home.dir.path().join("packs")).unwrap();
    let row = home.row();
    may(0o700).unwrap();
    assert!(row.is_none(), "{row:?}");
}
