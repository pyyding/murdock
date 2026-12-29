//! Law: one click on a name fetches the code of one library at most, and only where its name may be told: the person's login
//! shell is asked before that, once, and what it says counts. Where the lock file does not say whose a name is, or where a
//! library hands the name on to one that is not here, the next is fetched by one more press, and until then what is here
//! is shown. A yes holds for one owner's names, at that registry, in that project, until it is taken back. Where a setting
//! names another place, no yes tells it.
//!
//! Source: decided 2026-12-26 on the safety review of library sources ("One click fetches one library", "no
//! owner's name is told by itself"); `docs/code-intelligence.md`, "A library that is not here".
//! Domain: a project of npm whose library hands a name on through up to three, each public, of an owner like the project's
//! own, from a private place, or one that does not come; a shell that keeps all names, or says nothing new; any number of
//! presses; yeses and their taking back in any order, in two clones of one place. Held apart: which names may be told
//! (`oracle_intel_library.rs`), and how the card shows it (its own tests).
//! Reference: a walk over that list of libraries, and the owners a yes was said for in each project.
//! Production path: `click::with_library`, behind the card and `intel peek`, and `library::{allow, take_back}`.
//! Prove it rejects: `the_walk_sees_a_second_library`.

mod oracle;
mod support;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use murdock_core::git::Git;
use murdock_core::intel::click::{Fetching, Pressed, with_library};
use murdock_core::intel::deps::library::{self, Shelf, in_lock};
use murdock_core::intel::deps::{Ctx, Spec, spec};
use murdock_core::intel::exact::{self, Shell};
use murdock_core::intel::peek::{self, Peeked};
use proptest::prelude::*;
use sha2::{Digest, Sha512};
use support::tool::{put, tar_gz_of};

fn base64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn go() -> Spec {
    spec::load(None).0.into_iter().find(|s| s.file.name == "go").unwrap()
}

/// A home for the settings, the shelf and a login shell, one for all cases. The shell notes that it was asked.
fn home() -> PathBuf {
    static HOME: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let made = || {
        let home = tempfile::tempdir().unwrap().keep();
        let shell = format!(
            "#!/bin/sh\necho x >> '{0}/asked'\n[ ! -e '{0}/slow' ] || sleep 1\nfor last; do :; done\nGOPRIVATE=github.com/kept exec /bin/sh -c \"$last\"\n",
            home.display()
        );
        support::write_program(&home.join("shell"), &shell);
        // SAFETY: every test here comes by this first, and none reads the environment before.
        unsafe {
            std::env::set_var("SHELL", home.join("shell"));
            std::env::set_var("HOME", &home);
        }
        home
    };
    HOME.get_or_init(made).clone()
}

fn ctx(dir: &Path) -> Ctx {
    Ctx {
        root: dir.join("repo"),
        from_dir: dir.join("repo"),
        home: Some(dir.join("home")),
        machine: dir.join("machine"),
        env: BTreeMap::new(),
        shell: Shell::Said(BTreeMap::new()),
        cache: dir.join("cache"),
    }
}

/// How it is with one of the libraries that hand the name on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Is {
    Public,
    /// Its owner has a name like the project's.
    Own,
    Private,
    /// There is no such archive.
    Gone,
}

fn name_of(ix: usize, is: Is) -> String {
    if is == Is::Own { format!("@shop/pane{ix}") } else { format!("pane{ix}") }
}

/// What the library `ix` of `all` holds: the last declares the name, and each before it has it from the next.
fn archive(ix: usize, all: &[Is]) -> Vec<u8> {
    let text = match all.get(ix + 1) {
        Some(next) => format!("export {{ Pane }} from '{}';\n", name_of(ix + 1, *next)),
        None => "export declare class Pane {}\n".to_string(),
    };
    tar_gz_of("package/index.d.ts", &text)
}

/// A project that has the name from the first of them.
fn project(root: &Path, all: &[Is]) -> Git {
    put(root.join("package.json"), "{\n  \"name\": \"@shop/app\"\n}\n");
    put(root.join("a.ts"), format!("import {{ Pane }} from '{}';\nnew Pane();\n", name_of(0, all[0])));
    let locked = all.iter().enumerate().map(|(ix, is)| {
        let (name, host) = (name_of(ix, *is), if *is == Is::Private { "npm.corp.example" } else { "registry.npmjs.org" });
        let sum = base64(&Sha512::digest(archive(ix, all)));
        // Of this test alone, as all of them have one shelf.
        let version = version_of(root);
        format!(
            "\"node_modules/{name}\": {{\"version\": \"{version}\", \"resolved\": \"https://{host}/{name}/-/x.tgz\", \"integrity\": \"sha512-{sum}\"}}"
        )
    });
    let locked = locked.collect::<Vec<_>>().join(", ");
    put(root.join("package-lock.json"), format!("{{\"packages\": {{{locked}}}}}"));
    support::sh(root, &["init", "-q"]);
    Git::open(root).unwrap()
}

fn version_of(root: &Path) -> String {
    let id: String = root.to_string_lossy().chars().filter(char::is_ascii_alphanumeric).collect();
    format!("1.0.0-{id}")
}

/// The library that a card's first line is of, by its place in the list.
fn shows(found: &Peeked) -> Option<usize> {
    let library = found.found.first()?.library.as_ref()?;
    library.package.strip_prefix("@shop/").unwrap_or(&library.package).strip_prefix("pane")?.parse().ok()
}

/// Clicks on the name, and then presses what the card offers as long as it offers anything. What went wrong, if any.
fn walk(all: &[Is], keeps: bool, fetch_more: bool) -> Result<(), String> {
    home();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("repo");
    let git = project(&root, all);
    let pressed = Pressed { lines: 9, ..Pressed::named("Pane", Some("a.ts")) };
    let near = || peek::near(&git, "a.ts", "Pane", None, None, 9);
    let (asked, fetched) = (Cell::new(0), RefCell::new(Vec::<usize>::new()));
    let ctx = Ctx::new(&root, "a.ts");
    let get = |ix: usize| match all[ix] {
        Is::Gone => anyhow::bail!("archive not found"),
        _ => Ok(archive(ix, all)),
    };
    let by = Fetching {
        ask_the_shell: &|| {
            asked.set(asked.get() + 1);
            // As if the shell said it.
            if keeps {
                put(root.join(".npmrc"), "registry=https://npm.corp.example/\n");
            }
        },
        fetch: &|want| {
            let one = |name: &str| (0..all.len()).find(|ix| name_of(*ix, all[*ix]) == name).unwrap();
            let ix = one(&want.package);
            let mut all = vec![ix];
            all.extend((fetch_more && ix == 0).then_some(1));
            fetched.borrow_mut().extend(&all);
            Shelf::of(&ctx).fetch(want, &|_, _, _| get(ix)).map_err(|e| format!("{e:#}"))
        },
    };
    let wrong = |what: &str, found: &Peeked| Err(format!("{what}: {all:?} keeps {keeps}\n{found:#?}"));
    // How many of them are here.
    let mut here = 0;
    let mut found = near();
    if found.wants().is_some() {
        found = with_library(&git, &pressed, found, false, &by);
    }
    let is_asked = matches!(all[0], Is::Public | Is::Gone);
    if asked.get() != usize::from(is_asked) {
        return wrong("the shell is asked before a fetch, and only then", &found);
    }
    let mut goes = is_asked && !keeps;
    let mut has_a_yes = false;
    loop {
        if fetched.borrow().len() != usize::from(goes) {
            return wrong("one click, one library", &found);
        }
        fetched.borrow_mut().clear();
        if goes && all[here] == Is::Gone {
            let failed = found.library.as_ref().and_then(|l| l.lock.as_ref()).and_then(|l| l.failed.clone());
            return if failed.is_some() { Ok(()) } else { wrong("it did not come", &found) };
        }
        here += usize::from(goes);
        if shows(&found) != here.checked_sub(1) {
            return wrong("what is here is shown", &found);
        }
        // Before anybody asked the shell, nobody knows that it keeps all.
        let is_kept = keeps && asked.get() > 0;
        let next = all.get(here);
        let is_offered = next.is_some_and(|next| *next != Is::Private && !is_kept);
        if found.offers().is_some() != is_offered || found.wants().is_some() {
            return wrong("the next is offered", &found);
        }
        if found.asks_for().is_some() != (is_offered && next == Some(&Is::Own) && !has_a_yes) {
            return wrong("a yes is asked once for an owner", &found);
        }
        if !is_offered {
            break;
        }
        if let Some(lock) = found.asks_for() {
            library::allow(&root, lock).map_err(|e| format!("{e:#}"))?;
            has_a_yes = true;
        }
        goes = !keeps;
        found = with_library(&git, &pressed, found, true, &by);
    }
    library::take_back(&exact::repository_of(&root).unwrap()).map_err(|e| format!("{e:#}"))?;
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: oracle::config().cases / 16, ..oracle::config() })]

    #[test]
    fn one_click_fetches_one_library(
        all in prop::collection::vec(prop::sample::select(vec![Is::Public, Is::Public, Is::Own, Is::Private, Is::Gone]), 1..4),
        keeps in prop::bool::weighted(0.25),
    ) {
        walk(&all, keeps, false).map_err(TestCaseError::fail)?;
    }
}

#[test]
fn the_walk_sees_a_second_library() {
    let said = walk(&[Is::Public, Is::Public], false, true).unwrap_err();
    assert!(said.starts_with("one click, one library"), "{said}");
}

/// A name is kept by a setting that only a new terminal has. It is asked once, and never by a look alone.
#[test]
fn the_shell_is_asked_once_and_what_it_says_counts() {
    let home = home();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    put(
        root.join("go.mod"),
        "module mine\n\nrequire (\n\tgithub.com/kept/left v1.2.3\n\tgolang.org/x/left v1.2.3\n)\n",
    );
    let sums =
        ["github.com/kept", "golang.org/x"].map(|of| format!("{of}/left v1.2.3 h1:{}\n", base64(&[7; 32])));
    put(root.join("go.sum"), sums.concat());
    let stands = |name: &str| in_lock(&Ctx::new(&root, "a.go"), &go(), name, None).unwrap();
    let times = || std::fs::read_to_string(home.join("asked")).unwrap_or_default().lines().count();
    let before = stands("github.com/kept/left");
    assert!(before.asks.is_some() && !before.may_be_told && times() == 0);
    // No link before that, also where a fetch would go by itself.
    assert!(!stands("golang.org/x/left").may_be_told);
    (0..3).for_each(|_| exact::ask_the_shell());
    assert_eq!(times(), 1);
    let kept = stands("github.com/kept/left");
    assert_eq!(kept.not_asked.as_deref(), Some("A setting here says that it is private"));
    assert!(kept.want.is_none() && stands("golang.org/x/left").may_be_told);
    // A yes to the project's tools asks it again, and what it said stands until it has answered.
    support::sh(&root, &["init", "-q"]);
    exact::allow(&root, &[]).unwrap();
    put(home.join("slow"), "");
    std::thread::scope(|s| {
        murdock_core::work::spawn_scoped(s, "shell", || exact::theirs(&root, false));
        while times() < 2 {
            assert!(stands("github.com/kept/left").want.is_none());
        }
        assert!(stands("github.com/kept/left").want.is_none() && stands("golang.org/x/left").may_be_told);
    });
}

/// Modules of two owners and of one more host, in go.mod, which says of none whose it is.
const MODULES: [(&str, &str); 4] = [
    ("github.com/one/left", "github.com/one"),
    ("github.com/one/right/v2", "github.com/one"),
    ("github.com/other/left", "github.com/other"),
    ("go.one.example/left", "go.one.example"),
];

proptest! {
    #![proptest_config(ProptestConfig { cases: oracle::config().cases / 16, ..oracle::config() })]

    /// The model: the owners a yes was said for in each project since it was last taken back there.
    #[test]
    fn a_yes_is_for_one_owner_s_names_in_one_project(
        ops in prop::collection::vec((0..2usize, prop::option::weighted(0.75, 0..MODULES.len())), 1..8),
    ) {
        home();
        let dir = tempfile::tempdir().unwrap();
        let sum = base64(&[7; 32]);
        let projects = ["a", "b"].map(|name| {
            let ctx = ctx(&dir.path().join(name));
            let all = |line: &dyn Fn(&str) -> String| MODULES.iter().map(|(m, _)| line(m)).collect::<String>();
            put(ctx.root.join("go.mod"), format!("module mine\n\nrequire (\n{})\n", all(&|m| format!("\t{m} v1.2.3\n"))));
            put(ctx.root.join("go.sum"), all(&|m| format!("{m} v1.2.3 h1:{sum}\n")));
            // Both came from one place, and each clone is its own.
            support::sh(&ctx.root, &["init", "-q"]);
            support::sh(&ctx.root, &["remote", "add", "origin", "https://host.example/shared/place.git"]);
            ctx
        });
        let go = go();
        let mut yeses: [BTreeSet<&str>; 2] = Default::default();
        for (at, op) in ops {
            let repository = exact::repository_of(&projects[at].root).unwrap();
            match op {
                Some(module) => {
                    let (module, owner) = MODULES[module];
                    let lock = in_lock(&projects[at], &go, module, None).unwrap();
                    prop_assert_eq!(lock.asks.is_none(), !yeses[at].insert(owner));
                    if let Some(asks) = &lock.asks {
                        prop_assert_eq!(&asks.names, owner);
                        library::allow(&projects[at].root, &lock).unwrap();
                    }
                }
                None => {
                    library::take_back(&repository).unwrap();
                    yeses[at].clear();
                }
            }
            for (ctx, yeses) in projects.iter().zip(&yeses) {
                for (module, owner) in MODULES {
                    let lock = in_lock(ctx, &go, module, None).unwrap();
                    prop_assert_eq!(lock.asks.is_none(), yeses.contains(owner), "{} {:?}", module, yeses);
                    prop_assert!(lock.want.is_some() && lock.may_be_told == yeses.contains(owner));
                }
                // A setting that keeps a name stands over every yes to it.
                let mut kept = ctx.clone();
                kept.env.insert("GOPRIVATE".into(), "github.com/one".into());
                let lock = in_lock(&kept, &go, MODULES[0].0, None).unwrap();
                prop_assert!(lock.want.is_none() && lock.asks.is_none() && !lock.may_be_told);
            }
        }
        for ctx in &projects {
            library::take_back(&exact::repository_of(&ctx.root).unwrap()).unwrap();
        }
        prop_assert!(library::told().iter().all(|told| !told.repository.clone.starts_with(dir.path())));
    }
}
