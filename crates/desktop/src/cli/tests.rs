#[test]
fn the_command_is_the_binary() {
    assert_eq!(murdock_core::brand::CLI, env!("CARGO_BIN_NAME"));
}

#[test]
fn the_bundle_is_the_brand_s() {
    use murdock_core::brand::{BUNDLE_ID, NAME, SCHEME};
    let plist = include_str!("../../../../AppBundleInfo.plist");
    let after = |key: &str| {
        let rest = plist.split_once(&format!("<key>{key}</key>")).unwrap().1;
        rest.split_once("<string>").unwrap().1.split_once("</string>").unwrap().0.to_string()
    };
    assert_eq!(after("CFBundleIdentifier"), BUNDLE_ID);
    assert_eq!(after("CFBundleName"), NAME);
    assert_eq!(after("CFBundleExecutable"), NAME);
    assert_eq!(after("CFBundleURLSchemes"), SCHEME);
}

#[test]
fn the_phone_app_is_the_brand_s() {
    use murdock_core::brand::{BUNDLE_ID, NAME, SCHEME};
    let app: serde_json::Value =
        serde_json::from_str(include_str!("../../../../apps/mobile/app.json")).unwrap();
    let app = &app["expo"];
    let id = format!("{}.mobile", BUNDLE_ID.strip_suffix(".desktop").unwrap());
    assert_eq!(app["ios"]["bundleIdentifier"], id);
    assert_eq!(app["android"]["package"], id);
    assert_eq!(app["name"], NAME);
    assert_eq!(app["scheme"], SCHEME);
}

#[test]
fn packs_installs_only_with_yes_and_removes() {
    let tmp = std::env::temp_dir().join(murdock_core::brand::temp_name("cli-packs"));
    let into = tmp.join("packs");
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/angular");
    let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let from = src.to_str().unwrap();

    assert!(super::packs_cmd(&args(&["install", from]), &into).is_err(), "nobody at a terminal to say yes");
    assert!(!into.exists(), "nothing is written without --yes");

    super::packs_cmd(&args(&["install", from, "--yes"]), &into).unwrap();
    assert!(into.join("angular@0.9.2/parser.wasm").is_file());
    let trusted = std::fs::read_to_string(into.join("trusted.toml")).unwrap();
    assert!(trusted.contains("\"angular@0.9.2\" = "), "{trusted}");

    super::packs_cmd(&args(&["remove", "angular"]), &into).unwrap();
    assert!(!into.join("angular@0.9.2").exists());
    assert!(!std::fs::read_to_string(into.join("trusted.toml")).unwrap().contains("\"angular@0.9.2\" = "));
    assert!(super::packs_cmd(&args(&["remove", "angular"]), &into).is_err());
    let _ = std::fs::remove_dir_all(&tmp);
}

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(String::from).collect()
}

fn checked(line: &str) -> Result<Vec<String>, String> {
    let all = words(line);
    let spec = super::spec::find(&all[0]).unwrap();
    super::spec::checked(&spec.path(&all[1..]), &all[1..])
}

#[test]
fn every_command_is_described_and_runs() {
    let mut seen = std::collections::HashSet::new();
    for (_, s) in super::spec::TABLE {
        for name in s.names {
            assert!(seen.insert(*name), "`{name}` is named twice");
        }
        let n = super::COMMANDS.iter().filter(|c| c.name == s.name()).count();
        assert_eq!(n, 1, "`{}` is described and {n} commands run it", s.name());
    }
    for c in super::COMMANDS {
        assert!(super::spec::find(c.name).is_some(), "`{}` is not described", c.name);
    }
}

fn each(f: &mut dyn FnMut(&[&'static super::spec::Spec])) {
    fn walk(path: &mut Vec<&'static super::spec::Spec>, f: &mut dyn FnMut(&[&'static super::spec::Spec])) {
        f(path);
        for s in path[path.len() - 1].subs {
            path.push(s);
            walk(path, f);
            path.pop();
        }
    }
    for (_, s) in super::spec::TABLE {
        walk(&mut vec![s], f);
    }
}

#[test]
fn every_command_has_help_that_matches_its_usage() {
    each(&mut |path| {
        let s = path[path.len() - 1];
        let name = super::spec::called(path);
        let page = super::help::page(path);
        assert!(page.contains("Usage\n") && page.contains("Safety\n"), "{name}");
        assert!(super::spec::wants_help(s, &words("--help")), "{name}");
        let forms = s.forms.join(" ");
        for word in forms.split(|c: char| c.is_whitespace() || "[]|…".contains(c)) {
            if word.starts_with("--") && s.name() != "help" && !s.words {
                assert!(s.flag(word).is_some(), "{name}: usage has {word}, which is not a flag of it");
            }
        }
        for f in s.flags {
            let common = ["--dry-run", "--rebuild", "--branch"];
            assert!(
                f.names.iter().any(|n| forms.contains(n) || common.contains(n)),
                "{name}: {} is in no usage line",
                f.names[0]
            );
        }
        for (line, _) in s.examples {
            let all = words(line.split(" > ").next().unwrap());
            assert_eq!(super::spec::find(&all[0]).unwrap().name(), path[0].name(), "{line}");
            if !line.contains('"') {
                checked(line.split(" > ").next().unwrap()).unwrap();
            }
        }
    });
}

#[test]
fn help_does_not_wait_for_the_number_the_command_needs() {
    let pr = super::spec::find("pr").unwrap();
    for line in ["comment --help", "12 comment --help", "12 comment add -h"] {
        assert!(pr.path(&words(line)).iter().any(|s| s.name() == "comment"), "{line}");
    }
    assert_eq!(pr.path(&words("comment")).len(), 1, "without --help it is a branch's name");
}

#[test]
fn a_flag_nobody_wrote_down_never_runs() {
    assert!(checked("push --dry-rnu").unwrap_err().contains("did you mean --dry-run?"));
    assert!(checked("track --dry-run").unwrap_err().contains("no flag --dry-run"));
    assert!(checked("builds 12 --lines").unwrap_err().contains("needs N"));
    assert!(checked("push --yes=no").is_err());
    assert_eq!(checked("push --yes=1a2b3c4d --draft").unwrap(), words("--yes=1a2b3c4d --draft"));
    assert_eq!(checked("push -y=1a2b3c4d").unwrap(), words("--yes=1a2b3c4d"));
    for apart in ["push --yes 1a2b3c4d", "pr 7 comment 9 delete --yes 1a2b3c4d"] {
        assert!(checked(apart).unwrap_err().contains("--yes=1a2b3c4d"), "{apart}");
    }
    assert_eq!(checked("delete --yes old").unwrap(), words("--yes old"));
    assert_eq!(checked("push -y -n").unwrap(), words("--yes --dry-run"));
    assert_eq!(checked("prs --limit=5 is:open").unwrap(), words("--limit 5 is:open"));
    assert!(checked("machines pair --run").unwrap_err().contains("no flag --run"));
    assert_eq!(checked("pr 12 title Add --force").unwrap(), words("12 title Add --force"));
}

#[test]
fn a_code_is_taken_out_before_the_command_runs() {
    let run = |line: &str| {
        let all = words(line);
        let path = super::spec::find(&all[0]).unwrap().path(&all[1..]);
        super::spec::codes_of(path[path.len() - 1], checked(line).unwrap())
    };
    let code = vec!["1a2b3c4d".to_string()];
    assert_eq!(run("merge 7 --yes=1a2b3c4d"), (words("7"), code.clone()));
    assert_eq!(run("pr 7 approve --yes=1a2b3c4d"), (words("7 approve"), code));
    assert_eq!(
        run("pr 7 comment 9 delete -y=1a2b3c4d"),
        (words("7 comment 9 delete"), vec!["1a2b3c4d".into()])
    );
    assert_eq!(run("merge 7 --yes"), (words("7 --yes"), vec![]));
    assert_eq!(run("pr 7 title --yes 1a2b3c4d"), (words("7 title --yes 1a2b3c4d"), vec![]));
    assert_eq!(run("pr 7 title --yes=1a2b3c4d"), (words("7 title --yes=1a2b3c4d"), vec![]));
}

#[test]
fn help_is_asked_for_where_a_flag_can_be() {
    let help = |line: &str| {
        let all = words(line);
        let spec = super::spec::find(&all[0]).unwrap();
        let path = spec.path(&all[1..]);
        (super::spec::wants_help(path[path.len() - 1], &all[1..]), super::spec::called(&path))
    };
    assert_eq!(help("pr 12 reviewers add --help"), (true, "murdock pr PR reviewers".into()));
    assert_eq!(help("merge setup -h"), (true, "murdock merge setup".into()));
    assert_eq!(help("remote studio push --help"), (true, "murdock remote NAME push".into()));
    assert!(!help("pr 12 title Say --help does this").0);
    assert!(!help("track --title --help").0);
    assert!(!help("create x -m -h").0);
}

#[test]
fn a_mistyped_command_is_named() {
    assert!(super::help::unknown("stauts").contains("`murdock status`"));
    assert!(super::help::unknown("claen-up").contains("`murdock clean-up`"));
    assert!(super::help::unknown("submit").contains("`murdock push`"));
    assert!(super::spec::find("submit").is_none());
    assert!(!super::help::unknown("frobnicate").contains("did you mean"));
}

#[test]
fn a_shell_completes_commands_flags_and_subcommands() {
    let says = |line: &str, current: &str| -> Vec<String> {
        super::help::candidates(&words(line), current).into_iter().map(|(w, _)| w).collect()
    };
    assert_eq!(says("", "un"), ["untrack", "undo"]);
    assert_eq!(says("pr", "con"), ["conventions"]);
    assert_eq!(says("pr 12", "app"), ["approve"]);
    assert_eq!(says("merge", "--o"), ["--one-commit"]);
    assert!(says("pr 12 approve", "").is_empty());
}

#[test]
fn the_page_in_docs_is_the_table() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/cli.md");
    let now = super::help::markdown();
    if std::env::var_os("MURDOCK_BLESS").is_some() {
        std::fs::write(&path, &now).unwrap();
    }
    let there = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        there == now,
        "docs/cli.md is behind the command table: MURDOCK_BLESS=1 cargo test -p murdock cli::"
    );
}

/// The site builds a page of this one, where a link in a help text leads nowhere.
#[test]
fn no_help_text_is_a_markdown_link() {
    let links_out = |page: &str| -> Vec<String> {
        let mut fenced = false;
        let leads_out = |line: &&str| {
            fenced ^= line.starts_with("```");
            let prose: Vec<&str> = line.split('`').step_by(2).collect();
            !fenced && prose.join("`").split("](").skip(1).any(|to| !to.starts_with('#'))
        };
        page.lines().filter(leads_out).map(str::to_string).collect()
    };
    assert_eq!(links_out("print [title](link) lines"), ["print [title](link) lines"]);
    assert!(links_out("[`diff`](#a) and `![alt](FILE)`\n```sh\nx '[a](b)'\n```").is_empty());
    let found = links_out(&super::help::markdown());
    assert!(found.is_empty(), "say it in words, or put it in backticks: {found:?}");
}

#[test]
fn a_write_tells_the_window_and_a_read_does_not() {
    let says = |cmd: &str, args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let name = super::spec::find(cmd).unwrap().name();
        super::COMMANDS.iter().find(|c| c.name == name).unwrap().writes.of(&args)
    };
    assert_eq!(says("track", &[]), Some("stack"));
    assert_eq!(says("clean-up", &["--yes"]), Some("stack"));
    for writes in [
        &["new"][..],
        &["12", "draft", "on"],
        &["12", "approve"],
        &["12", "title", "Other"],
        &["12", "description", "--file", "d.md"],
        &["12", "reviewers", "add", "Bo"],
        &["12", "comment", "add", "Yes"],
    ] {
        assert_eq!(says("pr", writes), Some("pr"), "{writes:?}");
    }
    for prints in [
        &["12"][..],
        &["12", "show", "--json"],
        &["12", "--json"],
        &["12", "checks"],
        &["12", "commits"],
        &["12", "commits", "--json"],
        &["12", "title"],
        &["12", "description"],
        &["12", "reviewers"],
        &["conventions"],
    ] {
        assert_eq!(says("pr", prints), None, "{prints:?}");
    }
    assert_eq!(says("assets", &["add", "a.png"]), Some("assets"));
    assert_eq!(says("artifact", &["storage"]), None);
    assert_eq!(says("artifact", &["add", "a.md"]), Some("artifacts"));
    assert_eq!(says("packs", &["remove", "angular"]), Some("packs"));
    assert_eq!(says("packs", &[]), None);
    assert_eq!(says("prs", &[]), None);
    assert_eq!(says("threads", &["reply", "12", "3", "Yes"]), Some("pr"));
    assert_eq!(says("artifact", &["storage", "downloads", "work", "off"]), Some("config"));
    assert_eq!(says("artifact", &["storage", "status"]), None);
}

#[test]
fn a_token_typed_after_auth_add_is_refused_without_being_said_back() {
    let args = ["github", "ghp_x"].map(String::from);
    let refused = super::repositories::auth_add(&args).expect_err("a token on the command line is refused");
    assert!(!format!("{refused:#}").contains("ghp_x"), "{refused:#}");
}

/// The browser adapter is the maintainers' own: whoever has it can use it, and nobody else is told of it.
const ABOUT_THE_BROWSER: [&str; 7] = [
    "browser install",
    "browser link",
    "browser status",
    "browser reload",
    "browser fetch",
    "browser extension",
    "browser can upload",
];

fn tells_of_the_browser(text: &str) -> Option<&'static str> {
    let text = text.to_lowercase();
    ABOUT_THE_BROWSER.into_iter().find(|w| text.contains(w))
}

#[test]
fn help_leaves_the_browser_adapter_out_and_its_commands_still_run() {
    let browser = format!("{} browser", murdock_core::brand::CLI);
    let help = [super::help::overview(), super::help::markdown(), super::help::json().to_string()];
    for page in &help {
        assert_eq!(tells_of_the_browser(page), None);
        assert!(!page.contains(&browser));
    }
    for typed in ["browsr", "brwser", "browserr"] {
        assert!(!super::help::unknown(typed).contains(&format!("{browser}`")), "{typed}");
    }
    for line in ["", "help"] {
        let offered = super::help::candidates(&words(line), "bro");
        assert!(offered.iter().all(|(w, _)| w != "browser"), "`{line}` offers it");
    }

    for line in ["browser", "browser status", "browser install DIR", "browser link", "browser reload"] {
        checked(line).unwrap();
    }
    let spec = super::spec::find("browser").unwrap();
    assert!(super::help::page(&spec.path(&words("--help"))).contains(&browser));
}

fn files_under(mut dirs: Vec<std::path::PathBuf>) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap().map(Result::unwrap) {
            match entry.file_type().unwrap() {
                t if t.is_dir() => dirs.push(entry.path()),
                t if t.is_file() => files.push(entry.path()),
                _ => {}
            }
        }
    }
    files
}

#[test]
fn nothing_a_person_or_their_agent_reads_tells_of_the_browser_adapter() {
    const MAY: [&str; 5] = [
        "crates/core/src/artifact_files/browser.rs",
        "crates/desktop/src/cli/browser.rs",
        "crates/desktop/src/cli/spec.rs",
        "crates/desktop/src/cli/tests.rs",
        "crates/desktop/src/main.rs",
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let read =
        ["crates/core/src", "crates/desktop/src", "apps/mobile/src", "docs", "release", "skills", "site/src"];
    let files = files_under(read.iter().map(|dir| root.join(dir)).collect());
    assert!(files.len() > 300, "{}", files.len());
    let mut told = Vec::new();
    for file in files {
        let name = file.strip_prefix(&root).unwrap().to_string_lossy().into_owned();
        let Some(text) = std::fs::read_to_string(&file).ok().filter(|_| !MAY.contains(&name.as_str())) else {
            continue;
        };
        for (n, line) in text.lines().enumerate().filter(|(_, l)| !l.trim_start().starts_with("//")) {
            told.extend(tells_of_the_browser(line).map(|w| format!("{name}:{}: {w}", n + 1)));
        }
    }
    assert!(told.is_empty(), "{}", told.join("\n"));
}
